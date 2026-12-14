//! `Chặng 4A` — Unified End-of-Day (`15:05 ICT`) Synchronization Pipeline (`sumi sync-eod` &
//! `"Đồng Bộ Chốt Phiên 15:05"`).
//!
//! Guarantees:
//! 1. **Master Clock First:** Synchronizes `HOSE:VNINDEX`, `HOSE:VN30`, and `HNX:HNXINDEX` first so
//!    `HOSE:VNINDEX` establishes the authoritative latest Vietnam exchange trading session (`target_session_ms`),
//!    handling Tết / public holidays cleanly without false stale flags.
//! 2. **Dual-Adjustment Parity (`Splits` + `Unadjusted`):** Synchronizes active Vietnam cash equities
//!    across **both** [`Adjustment::Splits`] (for causal indicators & corporate-action splicing) AND
//!    [`Adjustment::Unadjusted`] (for `RAW VND` `"Tờ Lệnh Sáng T+1"` pricing, `PIT DT1/DT2` `ADTV`, and
//!    `< 10,000 VND` penny `DT3` demotion), overcoming the legacy `< 60` `Splits`-only limitation.
//! 3. **Post-GDKHQ Self-Heal & Incremental `PIT BCTC` Check:** Runs [`SqliteMarketStore::heal_post_dividend_spliced_series`]
//!    and ensures `symbol_pit_quarterly_fundamentals` is hydrated (with optional online incremental
//!    VNDirect/Vietcap current-year refresh).

use std::path::{Path, PathBuf};
use std::time::Instant;

use chrono::Datelike;
use serde::{Deserialize, Serialize};

use crate::cache_service::MarketDataService;
use crate::cafef_importer::{is_vn_covered_warrant_ticker, is_vn_etf_or_fund_ticker};
use crate::error::{DataError, Result};
use crate::paths::{
    count_missing_vn_sessions, format_ymd_utc, latest_expected_vn_trading_session_ms,
};
use crate::pit_bctc_importer::{
    DEFAULT_PIT_BCTC_CSV_FILENAME, PitBctcSyncConfig, import_pit_bctc_csv_to_store,
    sync_pit_bctc_online,
};
use crate::provider::MarketDataProvider;
use crate::storage::SqliteMarketStore;
use crate::types::{
    Adjustment, Interval, ResolvedSymbol, SeriesKey, SymbolKey, infer_vn_exchange_for_ticker,
};

/// Configuration for [`run_vn_eod_sync_pipeline`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EodSyncConfig {
    /// `"ALL_VN"` | `"QMV60"` | `"QMV30"` | `"PIT_DT1_DT2"` | `"HOSE"` | `"HNX"` | `"UPCOM"` | `"WATCHLIST"`
    pub scope: String,
    /// Optional explicit tickers when `scope == "WATCHLIST"`.
    pub explicit_tickers: Option<Vec<String>>,
    /// Maximum active equities to synchronize (default `1,500`, covering the full active VN cash universe).
    pub max_symbols: usize,
    /// Historical bars per series fetched during EOD sync (default `200` for overlap corporate-action splicing & PIT valuation).
    pub num_bars: usize,
    /// Batch size per concurrent TradingView fetch chunk (default `24`).
    pub batch_chunk_size: usize,
    /// Verify local `PIT BCTC` table hydration from bundled CSV if missing.
    pub include_pit_bctc_check: bool,
    /// Also query upstream VNDirect/Vietcap for newly disclosed quarterly statements in `[cur_year - 1, cur_year]`.
    pub sync_pit_bctc_online: bool,
    /// Refresh the full listed Vietnam catalog (`list_vn_universe_symbols`) before resolving active equities.
    #[serde(default)]
    pub refresh_universe_catalog: bool,
}

impl Default for EodSyncConfig {
    fn default() -> Self {
        Self {
            scope: "ALL_VN".to_owned(),
            explicit_tickers: None,
            max_symbols: 1_500,
            num_bars: 200,
            batch_chunk_size: 24,
            include_pit_bctc_check: true,
            sync_pit_bctc_online: false,
            refresh_universe_catalog: false,
        }
    }
}

/// Real-time streaming progress event emitted by [`run_vn_eod_sync_pipeline`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EodSyncProgress {
    pub scope: String,
    pub phase: String,
    pub completed: usize,
    pub total: usize,
    pub current_ticker: String,
    pub updated_symbols: usize,
    pub updated_bars: usize,
    pub failed_symbols: usize,
    pub vnindex_latest_date: Option<String>,
    pub pit_bctc_rows_upserted: usize,
    pub done: bool,
}

/// Final telemetry summary returned by [`run_vn_eod_sync_pipeline`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EodSyncReport {
    pub scope: String,
    pub expected_session_date: String,
    pub vnindex_latest_date: Option<String>,
    pub vn30_latest_date: Option<String>,
    pub master_clock_synced: bool,
    pub candidate_equities: usize,
    pub splits_synced_symbols: usize,
    pub splits_bars_written: usize,
    pub unadjusted_synced_symbols: usize,
    pub unadjusted_bars_written: usize,
    pub failed_symbols: usize,
    pub healed_post_dividend_bars: usize,
    pub pit_bctc_rows_upserted: usize,
    pub total_pit_bctc_rows: usize,
    pub elapsed_ms: u64,
}

/// Discovers the canonical bundled `vn_pit_quarterly_bctc_2005_2026.csv` path across workspace,
/// macOS `.app/Contents/Resources/bctc/`, and Windows `seed\bctc\` locations.
#[must_use]
pub fn discover_bundled_pit_bctc_csv() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("SUMI_PIT_BCTC_CSV")
        && !explicit.trim().is_empty()
    {
        let p = PathBuf::from(explicit.trim());
        if p.is_file() {
            return Some(p);
        }
    }

    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        candidates.push(exe_dir.join("bctc").join(DEFAULT_PIT_BCTC_CSV_FILENAME));
        candidates.push(
            exe_dir
                .join("seed")
                .join("bctc")
                .join(DEFAULT_PIT_BCTC_CSV_FILENAME),
        );
        if let Some(contents_dir) = exe_dir.parent() {
            candidates.push(
                contents_dir
                    .join("Resources")
                    .join("bctc")
                    .join(DEFAULT_PIT_BCTC_CSV_FILENAME),
            );
        }
    }

    if let Ok(cwd) = std::env::current_dir() {
        let mut cur: Option<&Path> = Some(cwd.as_path());
        for _ in 0..5 {
            let Some(dir) = cur else { break };
            candidates.push(
                dir.join("data/raw/bctc")
                    .join(DEFAULT_PIT_BCTC_CSV_FILENAME),
            );
            cur = dir.parent();
        }
    }

    if let Some(ws_root) = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
    {
        candidates.push(
            ws_root
                .join("data/raw/bctc")
                .join(DEFAULT_PIT_BCTC_CSV_FILENAME),
        );
    }

    candidates.into_iter().find(|p| p.is_file())
}

/// Hydrates `symbol_pit_quarterly_fundamentals` from bundled `vn_pit_quarterly_bctc_2005_2026.csv`
/// whenever the target `SqliteMarketStore` has zero PIT rows, lacks `IAS-33` `dilution_pct`, or
/// lacks raw VAS lookback columns (`equity_vnd, charter_capital_vnd, npat_parent_vnd`).
pub fn maybe_auto_hydrate_bundled_pit_bctc(store: &SqliteMarketStore) -> Result<usize> {
    let existing = store.count_pit_quarterly_fundamentals().unwrap_or(0);
    let with_dil = store.count_pit_fundamentals_with_dilution().unwrap_or(0);
    let with_raw_vas = store.count_pit_fundamentals_with_raw_vas().unwrap_or(0);
    if existing >= 1_000 && with_dil > 0 && with_raw_vas > 0 {
        return Ok(0);
    }
    let Some(csv_path) = discover_bundled_pit_bctc_csv() else {
        return Ok(0);
    };
    let summary = import_pit_bctc_csv_to_store(&csv_path, store)?;
    Ok(summary.db_rows_upserted)
}

/// Idempotently upgrades `store` (`SCHEMA_VERSION = 4`), merges any missing `1D` series (such as
/// `HOSE:BSR splits` or delisted `PIT` equities) from `seed_db_path`, hydrates `76,674+` `PIT BCTC`
/// quarters (with `IAS-33` + raw VAS lookback columns) from `pit_csv_path` / bundled CSV, and runs
/// post-GDKHQ self-healing.
pub fn upgrade_and_seed_market_store(
    store: &SqliteMarketStore,
    seed_db_path: Option<&Path>,
    pit_csv_path: Option<&Path>,
) -> Result<(usize, usize)> {
    let mut merged_rows = 0_usize;
    if let Some(seed_p) = seed_db_path
        && seed_p.is_file()
        && seed_p != store.path()
    {
        let should_merge = SqliteMarketStore::open_readonly(seed_p)
            .ok()
            .is_some_and(|seed_ro| {
                store
                    .has_missing_d1_series_from_seed(&seed_ro)
                    .unwrap_or(false)
                    || store
                        .has_missing_pit_fundamentals_from_seed(&seed_ro)
                        .unwrap_or(false)
            });
        if should_merge {
            merged_rows = store.merge_from_sqlite_path(seed_p)?;
        }
    }
    let pit_upserted = if let Some(csv_p) = pit_csv_path.filter(|p| p.is_file()) {
        let existing = store.count_pit_quarterly_fundamentals().unwrap_or(0);
        let with_dil = store.count_pit_fundamentals_with_dilution().unwrap_or(0);
        let with_raw_vas = store.count_pit_fundamentals_with_raw_vas().unwrap_or(0);
        if existing < 1_000 || with_dil == 0 || with_raw_vas == 0 {
            import_pit_bctc_csv_to_store(csv_p, store)?.db_rows_upserted
        } else {
            0
        }
    } else {
        maybe_auto_hydrate_bundled_pit_bctc(store)?
    };
    let _ = store.heal_post_dividend_spliced_series();
    Ok((merged_rows, pit_upserted))
}

fn resolve_scope_equity_candidates(
    store: &SqliteMarketStore,
    scope_upper: &str,
    explicit_tickers: Option<&[String]>,
) -> Result<Vec<SymbolKey>> {
    let raw_list: Vec<SymbolKey> = match scope_upper {
        "WATCHLIST" => explicit_tickers
            .unwrap_or_default()
            .iter()
            .filter_map(|t| SymbolKey::parse(t).ok())
            .collect(),
        "QMV30" => sumi_core::scanner::qmv_universe::QMV30_SYMBOLS
            .iter()
            .filter_map(|s| SymbolKey::new(infer_vn_exchange_for_ticker(s, false), s).ok())
            .collect(),
        "QMV60" => sumi_core::scanner::qmv_universe::QMV60_SYMBOLS
            .iter()
            .filter_map(|s| SymbolKey::new(infer_vn_exchange_for_ticker(s, false), s).ok())
            .collect(),
        "PIT_DT1_DT2" | "DT1_DT2" | "PIT_DT1" => {
            let universe = store.load_vn_daily_universe_bars()?;
            let unadj_map = store.load_vn_unadjusted_close_map(None).unwrap_or_default();
            struct OwnedInput {
                sk: SymbolKey,
                candles: Vec<sumi_core::model::Candle>,
                raw_anchor: Vec<sumi_core::model::Candle>,
            }
            let mut owned_inputs = Vec::with_capacity(universe.equities.len());
            for (sk, bars) in universe.equities {
                if bars.len() < 25 {
                    continue;
                }
                let candles: Vec<sumi_core::model::Candle> = bars
                    .iter()
                    .map(|b| b.to_core_candle(Interval::D1))
                    .collect();
                let raw_px = unadj_map
                    .get(&sk.ticker())
                    .or_else(|| unadj_map.get(&sk.symbol.to_ascii_uppercase()))
                    .copied();
                let raw_anchor = match (raw_px, candles.last()) {
                    (Some(rpx), Some(last_c)) if rpx > 0.0 => vec![sumi_core::model::Candle {
                        open: rpx,
                        high: rpx,
                        low: rpx,
                        close: rpx,
                        ..last_c.clone()
                    }],
                    _ => Vec::new(),
                };
                owned_inputs.push(OwnedInput {
                    sk,
                    candles,
                    raw_anchor,
                });
            }
            let feeds: Vec<sumi_core::scanner::PitUniverseFeedInput<'_>> = owned_inputs
                .iter()
                .map(|o| sumi_core::scanner::PitUniverseFeedInput {
                    symbol: o.sk.symbol.as_str(),
                    adjusted_candles: o.candles.as_slice(),
                    raw_unadjusted_candles: (!o.raw_anchor.is_empty())
                        .then_some(o.raw_anchor.as_slice()),
                })
                .collect();
            let dyn_tiers = sumi_core::scanner::resolve_live_pit_dt1_dt2_tiers(&feeds, None);
            let dt1_only = scope_upper == "PIT_DT1";
            let has_quarter_snap = dyn_tiers.values().any(|&(mt, _)| {
                matches!(
                    mt,
                    sumi_core::scanner::QmvMoneyTier::Dt1 | sumi_core::scanner::QmvMoneyTier::Dt2
                )
            });
            owned_inputs
                .into_iter()
                .filter(|o| {
                    let sym_up = o.sk.symbol.to_ascii_uppercase();
                    let mt = if has_quarter_snap {
                        dyn_tiers
                            .get(&sym_up)
                            .map_or(sumi_core::scanner::QmvMoneyTier::Dt3, |&(t, _)| t)
                    } else {
                        let known =
                            sumi_core::scanner::lookup_qmv_profile(&sym_up).map(|p| p.money_tier);
                        let rpx = o.raw_anchor.last().map(|c| c.close);
                        sumi_core::fox_dna::infer_live_equity_money_tier(known, &o.candles, rpx)
                    };
                    if dt1_only {
                        mt == sumi_core::scanner::QmvMoneyTier::Dt1
                    } else {
                        matches!(
                            mt,
                            sumi_core::scanner::QmvMoneyTier::Dt1
                                | sumi_core::scanner::QmvMoneyTier::Dt2
                        )
                    }
                })
                .map(|o| o.sk)
                .collect()
        }
        "HOSE" | "HNX" | "UPCOM" => store
            .search_local_symbols("", Some(scope_upper), 2_500)?
            .into_iter()
            .filter_map(|h| SymbolKey::parse(&h.ticker).ok())
            .collect(),
        _ => store
            .search_local_symbols("", None, 3_000)?
            .into_iter()
            .filter(|h| matches!(h.exchange.as_str(), "HOSE" | "HNX" | "UPCOM"))
            .filter_map(|h| SymbolKey::parse(&h.ticker).ok())
            .collect(),
    };

    let mut seen = std::collections::HashSet::with_capacity(raw_list.len());
    let mut out = Vec::with_capacity(raw_list.len());
    for sk in raw_list {
        if !matches!(sk.exchange.as_str(), "HOSE" | "HNX" | "UPCOM") {
            continue;
        }
        let sym_up = sk.symbol.to_ascii_uppercase();
        if ResolvedSymbol::is_vn_market_index_symbol(&sym_up)
            || sym_up.starts_with("VN30")
            || sym_up.ends_with("F1!")
            || is_vn_covered_warrant_ticker(&sym_up)
            || is_vn_etf_or_fund_ticker(&sym_up)
        {
            continue;
        }
        let norm = SymbolKey {
            exchange: sk.exchange,
            symbol: sym_up,
        };
        if seen.insert((norm.exchange.clone(), norm.symbol.clone())) {
            out.push(norm);
        }
    }
    Ok(out)
}

/// Runs the full `Chặng 4A` End-of-Day (`15:05 ICT`) synchronization pipeline across Master Clock
/// indices (`HOSE:VNINDEX`, `HOSE:VN30`), active VN cash equities (`Splits` + `Unadjusted`), and
/// optional incremental `PIT BCTC` hydration.
pub async fn run_vn_eod_sync_pipeline<P, F>(
    service: &MarketDataService<P>,
    cfg: &EodSyncConfig,
    mut on_progress: F,
) -> Result<EodSyncReport>
where
    P: MarketDataProvider + 'static,
    F: FnMut(EodSyncProgress) + Send,
{
    if service.policy().offline_mode {
        return Err(DataError::Offline(
            "Không thể đồng bộ chốt phiên EOD 15:05 khi đang bật chế độ Offline.".to_owned(),
        ));
    }

    let started = Instant::now();
    let scope_upper = cfg.scope.trim().to_ascii_uppercase();
    let eff_scope = if scope_upper.is_empty() {
        "ALL_VN".to_owned()
    } else {
        scope_upper
    };
    let num_bars = cfg.num_bars.clamp(10, 600);
    let chunk_size = cfg.batch_chunk_size.clamp(1, 60);
    let max_symbols = cfg.max_symbols.clamp(1, 2_500);

    let now_ms = chrono::Utc::now().timestamp_millis();
    let (expected_session_date, expected_session_ms) =
        latest_expected_vn_trading_session_ms(now_ms);

    // 1. Master Clock First: `HOSE:VNINDEX`, `HOSE:VN30`, `HNX:HNXINDEX`, `HNX:VN30F1!` (`Adjustment::Splits`,
    //    plus symmetric `Adjustment::Unadjusted` mirror for `HNX:VN30F1!`).
    let master_indices: Vec<SymbolKey> = [
        ("HOSE", "VNINDEX"),
        ("HOSE", "VN30"),
        ("HNX", "HNXINDEX"),
        ("HNX", "VN30F1!"),
    ]
    .into_iter()
    .filter_map(|(ex, sym)| SymbolKey::new(ex, sym).ok())
    .collect();

    on_progress(EodSyncProgress {
        scope: eff_scope.clone(),
        phase: "master_clock".to_owned(),
        completed: 0,
        total: master_indices.len(),
        current_ticker: "HOSE:VNINDEX".to_owned(),
        updated_symbols: 0,
        updated_bars: 0,
        failed_symbols: 0,
        vnindex_latest_date: None,
        pit_bctc_rows_upserted: 0,
        done: false,
    });

    let master_batch = service
        .sync_batch(&master_indices, Interval::D1, Adjustment::Splits, num_bars)
        .await;
    let master_clock_synced = master_batch
        .successful
        .iter()
        .any(|(k, b)| k.symbol == "VNINDEX" && !b.is_empty());

    let store = service.store().clone();
    if let Some((vn30f_key, vn30f_bars)) = master_batch
        .successful
        .iter()
        .find(|(k, b)| k.symbol.eq_ignore_ascii_case("VN30F1!") && !b.is_empty())
    {
        let unadj_vn30f_key = SeriesKey::new(vn30f_key, Interval::D1, Adjustment::Unadjusted);
        let bars_clone = vn30f_bars.clone();
        let st_mirror = store.clone();
        let uk_clone = unadj_vn30f_key.clone();
        let _ = tokio::task::spawn_blocking(move || {
            st_mirror.upsert_bars(&uk_clone, &bars_clone, "tradingview", None)
        })
        .await;
        service
            .ram_cache()
            .merge_bars(&unadj_vn30f_key, vn30f_bars, None);
    }

    // 1B. Refresh Vietnam listed symbol catalog when explicitly requested or when local VN symbols < 1,100
    let need_catalog_refresh = if cfg.refresh_universe_catalog {
        true
    } else {
        tokio::task::spawn_blocking({
            let st = store.clone();
            move || {
                st.search_local_symbols("", None, 3_000)
                    .map(|rows| {
                        rows.iter()
                            .filter(|h| matches!(h.exchange.as_str(), "HOSE" | "HNX" | "UPCOM"))
                            .count()
                            < 1_100
                    })
                    .unwrap_or(false)
            }
        })
        .await
        .unwrap_or(false)
    };
    if need_catalog_refresh {
        match service.provider().list_vn_universe_symbols().await {
            Ok(discovered) if !discovered.is_empty() => {
                let st_cat = store.clone();
                let _ =
                    tokio::task::spawn_blocking(move || st_cat.upsert_symbols_bulk(&discovered))
                        .await;
            }
            Ok(_) => {}
            Err(err) => {
                tracing::warn!(error = %err, "optional VN universe catalog refresh skipped during EOD sync");
            }
        }
    }
    let (vni_latest_ms, vn30_latest_ms) = tokio::task::spawn_blocking({
        let st = store.clone();
        move || {
            let vni = SymbolKey::new("HOSE", "VNINDEX")
                .ok()
                .and_then(|k| {
                    st.series_meta(&SeriesKey::new(&k, Interval::D1, Adjustment::Splits))
                        .ok()
                        .flatten()
                })
                .map(|m| m.latest_ms);
            let vn30 = SymbolKey::new("HOSE", "VN30")
                .ok()
                .and_then(|k| {
                    st.series_meta(&SeriesKey::new(&k, Interval::D1, Adjustment::Splits))
                        .ok()
                        .flatten()
                })
                .map(|m| m.latest_ms);
            (vni, vn30)
        }
    })
    .await
    .map_err(|e| DataError::Storage(format!("join error reading VNINDEX meta: {e}")))?;

    let vnindex_latest_date = vni_latest_ms.map(format_ymd_utc);
    let vn30_latest_date = vn30_latest_ms.map(format_ymd_utc);

    // Use `HOSE:VNINDEX` freshly synced latest timestamp as the authoritative VN exchange session watermark
    // whenever `master_clock_synced` succeeded (eliminating false stale loops on VN public holidays!).
    let target_session_ms = if master_clock_synced {
        vni_latest_ms.unwrap_or(expected_session_ms)
    } else {
        vni_latest_ms.map_or(expected_session_ms, |v| v.max(expected_session_ms))
    };

    // 2. Plan stale `Adjustment::Splits` and `Adjustment::Unadjusted` targets across active VN cash equities
    let scope_for_plan = eff_scope.clone();
    let explicit_clone = cfg.explicit_tickers.clone();
    let (candidate_equities, stale_splits, stale_unadj) = tokio::task::spawn_blocking({
        let st = store.clone();
        move || -> Result<(usize, Vec<SymbolKey>, Vec<SymbolKey>)> {
            let cands =
                resolve_scope_equity_candidates(&st, &scope_for_plan, explicit_clone.as_deref())?;
            let active_floor_ms = target_session_ms.saturating_sub(150 * 86_400_000);
            let is_explicit_watchlist = scope_for_plan == "WATCHLIST"
                || scope_for_plan == "QMV30"
                || scope_for_plan == "QMV60";

            struct RankedEq {
                sk: SymbolKey,
                prio: u8,
                latest_ms: i64,
                need_splits: bool,
                need_unadj: bool,
            }
            let mut ranked = Vec::with_capacity(cands.len());
            for sk in cands {
                let s_meta = st
                    .series_meta(&SeriesKey::new(&sk, Interval::D1, Adjustment::Splits))?
                    .map(|m| m.latest_ms);
                let u_meta = st
                    .series_meta(&SeriesKey::new(&sk, Interval::D1, Adjustment::Unadjusted))?
                    .map(|m| m.latest_ms);
                let is_newly_discovered_catalog_sym = s_meta.is_none() && u_meta.is_none();
                let is_active = is_explicit_watchlist
                    || is_newly_discovered_catalog_sym
                    || s_meta.is_some_and(|t| t >= active_floor_ms)
                    || u_meta.is_some_and(|t| t >= active_floor_ms);
                if !is_active {
                    // Skip long-delisted 2010–2022 shells (`> 150d` dormant) during live EOD sync!
                    continue;
                }
                let need_splits = match s_meta {
                    None => true,
                    Some(ts) => count_missing_vn_sessions(ts, target_session_ms) > 0,
                };
                let need_unadj = match u_meta {
                    None => true,
                    Some(ts) => count_missing_vn_sessions(ts, target_session_ms) > 0,
                };
                let in_qmv60 = sumi_core::scanner::qmv_universe::QMV60_SYMBOLS
                    .iter()
                    .any(|q| q.eq_ignore_ascii_case(&sk.symbol));
                let prio = if in_qmv60 {
                    0
                } else if is_newly_discovered_catalog_sym {
                    2
                } else {
                    1
                };
                let latest_ms = s_meta.or(u_meta).unwrap_or(0);
                ranked.push(RankedEq {
                    sk,
                    prio,
                    latest_ms,
                    need_splits,
                    need_unadj,
                });
            }
            ranked.sort_by(|a, b| {
                a.prio
                    .cmp(&b.prio)
                    .then_with(|| b.latest_ms.cmp(&a.latest_ms))
                    .then_with(|| a.sk.symbol.cmp(&b.sk.symbol))
            });
            let total_active = ranked.len();
            ranked.truncate(max_symbols);

            let mut s_out = Vec::new();
            let mut u_out = Vec::new();
            for r in ranked {
                if r.need_splits {
                    s_out.push(r.sk.clone());
                }
                if r.need_unadj {
                    u_out.push(r.sk);
                }
            }
            Ok((total_active, s_out, u_out))
        }
    })
    .await
    .map_err(|e| DataError::Storage(format!("join error planning EOD targets: {e}")))??;

    let total_steps = master_indices.len() + stale_splits.len() + stale_unadj.len();
    let mut completed = master_indices.len();
    let mut splits_synced_symbols = 0_usize;
    let mut splits_bars_written: usize = master_batch.successful.iter().map(|(_, b)| b.len()).sum();
    let mut unadjusted_synced_symbols = 0_usize;
    let mut unadjusted_bars_written = 0_usize;
    let mut failed_set = std::collections::HashSet::<String>::new();
    for (fk, _) in &master_batch.failed {
        failed_set.insert(fk.ticker());
    }
    let mut touched_symbols = std::collections::HashSet::<String>::new();
    for (sk, b) in &master_batch.successful {
        if !b.is_empty() {
            touched_symbols.insert(sk.ticker());
        }
    }

    // 3A. Batch-sync `Adjustment::Splits`
    for chunk in stale_splits.chunks(chunk_size) {
        let cur_tk = chunk.first().map_or_else(String::new, SymbolKey::ticker);
        let batch = service
            .sync_batch(chunk, Interval::D1, Adjustment::Splits, num_bars)
            .await;
        for (sk, bars) in &batch.successful {
            if !bars.is_empty() {
                splits_synced_symbols += 1;
                splits_bars_written += bars.len();
                touched_symbols.insert(sk.ticker());
            }
        }
        for (fk, _) in &batch.failed {
            failed_set.insert(fk.ticker());
        }
        completed += chunk.len();
        on_progress(EodSyncProgress {
            scope: eff_scope.clone(),
            phase: "equities_splits".to_owned(),
            completed,
            total: total_steps,
            current_ticker: cur_tk,
            updated_symbols: touched_symbols.len(),
            updated_bars: splits_bars_written + unadjusted_bars_written,
            failed_symbols: failed_set.len(),
            vnindex_latest_date: vnindex_latest_date.clone(),
            pit_bctc_rows_upserted: 0,
            done: false,
        });
    }

    // 3B. Batch-sync `Adjustment::Unadjusted` (`RAW VND` parity!)
    for chunk in stale_unadj.chunks(chunk_size) {
        let cur_tk = chunk.first().map_or_else(String::new, SymbolKey::ticker);
        let batch = service
            .sync_batch(chunk, Interval::D1, Adjustment::Unadjusted, num_bars)
            .await;
        for (sk, bars) in &batch.successful {
            if !bars.is_empty() {
                unadjusted_synced_symbols += 1;
                unadjusted_bars_written += bars.len();
                touched_symbols.insert(sk.ticker());
            }
        }
        for (fk, _) in &batch.failed {
            failed_set.insert(fk.ticker());
        }
        completed += chunk.len();
        on_progress(EodSyncProgress {
            scope: eff_scope.clone(),
            phase: "equities_unadjusted".to_owned(),
            completed,
            total: total_steps,
            current_ticker: cur_tk,
            updated_symbols: touched_symbols.len(),
            updated_bars: splits_bars_written + unadjusted_bars_written,
            failed_symbols: failed_set.len(),
            vnindex_latest_date: vnindex_latest_date.clone(),
            pit_bctc_rows_upserted: 0,
            done: false,
        });
    }

    // 4. Self-heal post-dividend check + optional `PIT BCTC` check
    let mut pit_bctc_rows_upserted = 0_usize;
    let include_bctc = cfg.include_pit_bctc_check;
    let online_bctc = cfg.sync_pit_bctc_online;
    let (healed_post_dividend_bars, hydrated_offline, total_pit_before_online) =
        tokio::task::spawn_blocking({
            let st = store.clone();
            move || -> Result<(usize, usize, usize)> {
                let healed = st.heal_post_dividend_spliced_series().unwrap_or(0);
                let hyd = if include_bctc {
                    maybe_auto_hydrate_bundled_pit_bctc(&st).unwrap_or(0)
                } else {
                    0
                };
                let cnt = st.count_pit_quarterly_fundamentals().unwrap_or(0);
                Ok((healed, hyd, cnt))
            }
        })
        .await
        .map_err(|e| DataError::Storage(format!("join error in EOD finalize: {e}")))??;
    pit_bctc_rows_upserted += hydrated_offline;
    if healed_post_dividend_bars > 0 {
        service.invalidate_ram_cache();
    }

    let mut total_pit_bctc_rows = total_pit_before_online;
    if online_bctc {
        on_progress(EodSyncProgress {
            scope: eff_scope.clone(),
            phase: "pit_bctc".to_owned(),
            completed,
            total: total_steps,
            current_ticker: "PIT_BCTC".to_owned(),
            updated_symbols: touched_symbols.len(),
            updated_bars: splits_bars_written + unadjusted_bars_written,
            failed_symbols: failed_set.len(),
            vnindex_latest_date: vnindex_latest_date.clone(),
            pit_bctc_rows_upserted,
            done: false,
        });
        let cur_year = chrono::Utc::now().year().max(2026);
        let stage_dir = std::env::temp_dir().join(format!(
            "sumi_pit_bctc_inc_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        if std::fs::create_dir_all(&stage_dir).is_ok() {
            let stage_csv = stage_dir.join("pit_bctc_incremental.csv");
            let bctc_cfg = PitBctcSyncConfig {
                from_year: (cur_year - 1).max(2024),
                to_year: cur_year,
                out_csv_path: stage_csv,
                enable_targeted_gap_fill: false,
                max_gap_fill_symbols: 30,
                concurrency: 6,
            };
            match sync_pit_bctc_online(&store, &bctc_cfg).await {
                Ok(sum) => {
                    pit_bctc_rows_upserted += sum.db_rows_upserted;
                }
                Err(err) => {
                    tracing::warn!(error = %err, "incremental online PIT BCTC sync failed during EOD pipeline");
                }
            }
            let _ = std::fs::remove_dir_all(&stage_dir);
        }
        total_pit_bctc_rows = tokio::task::spawn_blocking({
            let st = store.clone();
            move || st.count_pit_quarterly_fundamentals().unwrap_or(0)
        })
        .await
        .unwrap_or(total_pit_before_online);
    }

    on_progress(EodSyncProgress {
        scope: eff_scope.clone(),
        phase: "done".to_owned(),
        completed: total_steps,
        total: total_steps,
        current_ticker: String::new(),
        updated_symbols: touched_symbols.len(),
        updated_bars: splits_bars_written + unadjusted_bars_written,
        failed_symbols: failed_set.len(),
        vnindex_latest_date: vnindex_latest_date.clone(),
        pit_bctc_rows_upserted,
        done: true,
    });

    Ok(EodSyncReport {
        scope: eff_scope,
        expected_session_date,
        vnindex_latest_date,
        vn30_latest_date,
        master_clock_synced,
        candidate_equities,
        splits_synced_symbols,
        splits_bars_written,
        unadjusted_synced_symbols,
        unadjusted_bars_written,
        failed_symbols: failed_set.len(),
        healed_post_dividend_bars,
        pit_bctc_rows_upserted,
        total_pit_bctc_rows,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;

    use super::*;
    use crate::cache_service::CachePolicy;
    use crate::provider::{BarSubscription, QuoteSubscription};
    use crate::types::{BatchBarsResult, HistoryFetchOutput, OhlcvBar, SymbolSearchResult};

    struct MockEodProvider {
        calls: Mutex<Vec<(Vec<String>, Adjustment)>>,
        latest_ts_ms: i64,
    }

    #[async_trait]
    impl MarketDataProvider for MockEodProvider {
        async fn search_symbols(
            &self,
            _query: &str,
            _exchange: Option<&str>,
            _limit: usize,
        ) -> Result<Vec<SymbolSearchResult>> {
            Ok(Vec::new())
        }

        async fn resolve_symbol(&self, symbol: &SymbolKey) -> Result<ResolvedSymbol> {
            Ok(ResolvedSymbol::from_cafef_vn_ticker(
                &symbol.exchange,
                &symbol.symbol,
                symbol.symbol == "VNINDEX" || symbol.symbol == "VN30",
            ))
        }

        async fn fetch_history(
            &self,
            _key: &SeriesKey,
            _count: usize,
            _from_ms: Option<i64>,
        ) -> Result<HistoryFetchOutput> {
            Err(DataError::Offline("unused in batch test".to_owned()))
        }

        async fn fetch_history_batch(
            &self,
            symbols: &[SymbolKey],
            _interval: Interval,
            adjustment: Adjustment,
            _num_bars: usize,
        ) -> BatchBarsResult {
            self.calls
                .lock()
                .unwrap()
                .push((symbols.iter().map(SymbolKey::ticker).collect(), adjustment));
            let prev_ts = self.latest_ts_ms - 86_400_000;
            let successful = symbols
                .iter()
                .map(|sk| {
                    let px = if sk.symbol == "VNINDEX" {
                        1_320.0
                    } else if sk.symbol == "VN30" {
                        1_400.0
                    } else {
                        46_000.0
                    };
                    (
                        sk.clone(),
                        vec![
                            OhlcvBar::new(
                                prev_ts,
                                px - 100.0,
                                px,
                                px - 200.0,
                                px - 50.0,
                                1_000_000.0,
                            ),
                            OhlcvBar::new(
                                self.latest_ts_ms,
                                px,
                                px + 100.0,
                                px - 50.0,
                                px + 50.0,
                                1_200_000.0,
                            ),
                        ],
                    )
                })
                .collect();
            BatchBarsResult {
                successful,
                failed: Vec::new(),
                elapsed_ms: 5,
            }
        }

        async fn subscribe_bars(&self, _key: SeriesKey) -> Result<BarSubscription> {
            Err(DataError::Offline("unused".to_owned()))
        }

        async fn subscribe_quotes(&self, _symbols: Vec<SymbolKey>) -> Result<QuoteSubscription> {
            Err(DataError::Offline("unused".to_owned()))
        }
    }

    #[tokio::test]
    async fn eod_sync_pipeline_syncs_master_clock_first_and_overcomes_60_symbol_splits_only_cap() {
        let tmp = tempfile::tempdir().unwrap();
        let store = SqliteMarketStore::open(tmp.path().join("eod_test.db")).unwrap();

        let now_ms = chrono::Utc::now().timestamp_millis();
        let (_, expected_ms) = latest_expected_vn_trading_session_ms(now_ms);
        let prev_session_ms = expected_ms - 4 * 86_400_000; // 4 days behind expected session
        let dead_2012_ms = 1_340_000_000_000_i64; // 2012 delisted shell

        // Seed 75 active HOSE stocks (`> 60`!) + 10 dead 2012 shells
        let mut seed_batches = Vec::new();
        let mut seed_syms = Vec::new();
        for idx in 0..75 {
            let sym = format!("A{idx:02}");
            let sk = SymbolKey::new("HOSE", &sym).unwrap();
            seed_syms.push(ResolvedSymbol::from_cafef_vn_ticker("HOSE", &sym, false));
            seed_batches.push((
                SeriesKey::new(&sk, Interval::D1, Adjustment::Splits),
                vec![OhlcvBar::new(
                    prev_session_ms,
                    30_000.0,
                    31_000.0,
                    29_500.0,
                    30_500.0,
                    500_000.0,
                )],
                "tradingview".to_owned(),
            ));
        }
        for idx in 0..10 {
            let sym = format!("D{idx:02}");
            let sk = SymbolKey::new("HOSE", &sym).unwrap();
            seed_syms.push(ResolvedSymbol::from_cafef_vn_ticker("HOSE", &sym, false));
            seed_batches.push((
                SeriesKey::new(&sk, Interval::D1, Adjustment::Splits),
                vec![OhlcvBar::new(
                    dead_2012_ms,
                    5_000.0,
                    5_100.0,
                    4_900.0,
                    5_000.0,
                    50_000.0,
                )],
                "cafef_adjusted".to_owned(),
            ));
        }
        store
            .bulk_import_series_and_symbols(&seed_batches, &seed_syms, true)
            .unwrap();

        let provider = Arc::new(MockEodProvider {
            calls: Mutex::new(Vec::new()),
            latest_ts_ms: expected_ms,
        });
        let svc =
            MarketDataService::new(Arc::clone(&provider), store.clone(), CachePolicy::default());

        let mut progress_phases = Vec::new();
        let rep = run_vn_eod_sync_pipeline(
            &svc,
            &EodSyncConfig {
                scope: "ALL_VN".to_owned(),
                explicit_tickers: None,
                max_symbols: 1_500,
                num_bars: 60,
                batch_chunk_size: 25,
                include_pit_bctc_check: false,
                sync_pit_bctc_online: false,
                refresh_universe_catalog: false,
            },
            |p| progress_phases.push(p.phase),
        )
        .await
        .unwrap();

        assert!(rep.master_clock_synced);
        // All 75 active stocks synced across BOTH `Splits` AND `Unadjusted` (overcoming `< 60` & `Splits`-only),
        // while the 10 dead 2012 shells were skipped!
        assert_eq!(rep.candidate_equities, 75);
        assert_eq!(rep.splits_synced_symbols, 75);
        assert_eq!(rep.unadjusted_synced_symbols, 75);

        let calls = provider.calls.lock().unwrap();
        assert!(
            calls[0].0.contains(&"HOSE:VNINDEX".to_owned()),
            "First batch MUST sync Master Clock HOSE:VNINDEX, got {:?}",
            calls[0]
        );
        assert_eq!(
            progress_phases.first().map(String::as_str),
            Some("master_clock")
        );
        assert_eq!(progress_phases.last().map(String::as_str), Some("done"));
    }

    #[tokio::test]
    async fn eod_sync_pit_dt1_dt2_scope_filters_out_penny_dt3_stocks() {
        let tmp = tempfile::tempdir().unwrap();
        let store = SqliteMarketStore::open(tmp.path().join("eod_pit_scope.db")).unwrap();

        let now_ms = chrono::Utc::now().timestamp_millis();
        let (_, expected_ms) = latest_expected_vn_trading_session_ms(now_ms);
        let prev_ms = expected_ms - 5 * 86_400_000;

        // Seed 95 bars of liquid 45,000 VND stock `FPT` (DT1) + 95 bars of 4,200 VND penny `ITA` (DT3)
        let mut batches = Vec::new();
        let mut syms = Vec::new();
        for (sym, px) in [("FPT", 45_000.0), ("ITA", 4_200.0)] {
            let sk = SymbolKey::new("HOSE", sym).unwrap();
            syms.push(ResolvedSymbol::from_cafef_vn_ticker("HOSE", sym, false));
            let bars: Vec<OhlcvBar> = (0..95_i64)
                .map(|i| {
                    let ts = prev_ms - (94 - i) * 86_400_000;
                    let vol = 2_000_000.0 * (0.65 + ((i % 5) as f64) * 0.22);
                    let p = px * (1.0 + ((i % 7) as f64 - 3.0) * 0.008);
                    OhlcvBar::new(ts, p * 0.995, p * 1.015, p * 0.985, p, vol)
                })
                .collect();
            batches.push((
                SeriesKey::new(&sk, Interval::D1, Adjustment::Splits),
                bars.clone(),
                "tradingview".to_owned(),
            ));
            batches.push((
                SeriesKey::new(&sk, Interval::D1, Adjustment::Unadjusted),
                bars,
                "tradingview".to_owned(),
            ));
        }
        store
            .bulk_import_series_and_symbols(&batches, &syms, true)
            .unwrap();

        let provider = Arc::new(MockEodProvider {
            calls: Mutex::new(Vec::new()),
            latest_ts_ms: expected_ms,
        });
        let svc = MarketDataService::new(provider, store, CachePolicy::default());
        let rep = run_vn_eod_sync_pipeline(
            &svc,
            &EodSyncConfig {
                scope: "PIT_DT1_DT2".to_owned(),
                explicit_tickers: None,
                max_symbols: 1_500,
                num_bars: 40,
                batch_chunk_size: 20,
                include_pit_bctc_check: false,
                sync_pit_bctc_online: false,
                refresh_universe_catalog: false,
            },
            |_| {},
        )
        .await
        .unwrap();

        assert_eq!(
            rep.candidate_equities, 1,
            "PIT_DT1_DT2 scope must include >= 10,000 VND FPT and exclude 4,200 VND penny ITA"
        );
        assert_eq!(rep.splits_synced_symbols, 1);
        assert_eq!(rep.unadjusted_synced_symbols, 1);
    }

    #[tokio::test]
    async fn eod_sync_defaults_to_1500_symbols_200_bars_and_mirrors_vn30f1_unadjusted() {
        let def = EodSyncConfig::default();
        assert_eq!(def.max_symbols, 1_500);
        assert_eq!(def.num_bars, 200);
        assert!(!def.refresh_universe_catalog);

        let tmp = tempfile::tempdir().unwrap();
        let store = SqliteMarketStore::open(tmp.path().join("eod_vn30f1.db")).unwrap();
        let now_ms = chrono::Utc::now().timestamp_millis();
        let (_, expected_ms) = latest_expected_vn_trading_session_ms(now_ms);
        let provider = Arc::new(MockEodProvider {
            calls: Mutex::new(Vec::new()),
            latest_ts_ms: expected_ms,
        });
        let svc =
            MarketDataService::new(Arc::clone(&provider), store.clone(), CachePolicy::default());
        let rep = run_vn_eod_sync_pipeline(
            &svc,
            &EodSyncConfig {
                include_pit_bctc_check: false,
                ..EodSyncConfig::default()
            },
            |_| {},
        )
        .await
        .unwrap();
        assert!(rep.master_clock_synced);

        let vn30f = SymbolKey::new("HNX", "VN30F1!").unwrap();
        let splits_bars = store
            .query_bars(
                &SeriesKey::new(&vn30f, Interval::D1, Adjustment::Splits),
                crate::types::BarQueryMode::Init,
                10,
            )
            .unwrap()
            .bars;
        let unadj_bars = store
            .query_bars(
                &SeriesKey::new(&vn30f, Interval::D1, Adjustment::Unadjusted),
                crate::types::BarQueryMode::Init,
                10,
            )
            .unwrap()
            .bars;
        assert_eq!(splits_bars.len(), 2);
        assert_eq!(
            splits_bars, unadj_bars,
            "HNX:VN30F1! must mirror Splits bars symmetrically to Unadjusted"
        );
    }

    #[tokio::test]
    async fn eod_sync_refresh_catalog_hydrates_newly_discovered_ipo_symbols_without_prior_meta() {
        struct CatalogMockProvider {
            inner: MockEodProvider,
            catalog: Vec<ResolvedSymbol>,
        }

        #[async_trait]
        impl MarketDataProvider for CatalogMockProvider {
            async fn search_symbols(
                &self,
                q: &str,
                ex: Option<&str>,
                lim: usize,
            ) -> Result<Vec<SymbolSearchResult>> {
                self.inner.search_symbols(q, ex, lim).await
            }

            async fn resolve_symbol(&self, symbol: &SymbolKey) -> Result<ResolvedSymbol> {
                self.inner.resolve_symbol(symbol).await
            }

            async fn fetch_history(
                &self,
                series: &SeriesKey,
                num_bars: usize,
                from_ms: Option<i64>,
            ) -> Result<HistoryFetchOutput> {
                self.inner.fetch_history(series, num_bars, from_ms).await
            }

            async fn fetch_history_batch(
                &self,
                symbols: &[SymbolKey],
                interval: Interval,
                adjustment: Adjustment,
                num_bars: usize,
            ) -> BatchBarsResult {
                self.inner
                    .fetch_history_batch(symbols, interval, adjustment, num_bars)
                    .await
            }

            async fn subscribe_bars(&self, key: SeriesKey) -> Result<BarSubscription> {
                self.inner.subscribe_bars(key).await
            }

            async fn subscribe_quotes(&self, symbols: Vec<SymbolKey>) -> Result<QuoteSubscription> {
                self.inner.subscribe_quotes(symbols).await
            }

            async fn list_vn_universe_symbols(&self) -> Result<Vec<ResolvedSymbol>> {
                Ok(self.catalog.clone())
            }
        }

        let tmp = tempfile::tempdir().unwrap();
        let store = SqliteMarketStore::open(tmp.path().join("eod_refresh_cat.db")).unwrap();
        let now_ms = chrono::Utc::now().timestamp_millis();
        let (_, expected_ms) = latest_expected_vn_trading_session_ms(now_ms);

        // Seed 1 dead 2012 shell (`D99`) so we prove dead shells stay skipped while newly discovered IPOs sync!
        let dead_sk = SymbolKey::new("HOSE", "D99").unwrap();
        store
            .bulk_import_series_and_symbols(
                &[(
                    SeriesKey::new(&dead_sk, Interval::D1, Adjustment::Splits),
                    vec![OhlcvBar::new(
                        1_340_000_000_000,
                        5_000.0,
                        5_100.0,
                        4_900.0,
                        5_000.0,
                        20_000.0,
                    )],
                    "cafef_adjusted".to_owned(),
                )],
                &[ResolvedSymbol::from_cafef_vn_ticker("HOSE", "D99", false)],
                true,
            )
            .unwrap();

        let provider = Arc::new(CatalogMockProvider {
            inner: MockEodProvider {
                calls: Mutex::new(Vec::new()),
                latest_ts_ms: expected_ms,
            },
            catalog: vec![
                ResolvedSymbol::from_cafef_vn_ticker("HOSE", "NAB", false),
                ResolvedSymbol::from_cafef_vn_ticker("HOSE", "MCM", false),
                ResolvedSymbol::from_cafef_vn_ticker("HOSE", "FUEVFVND", false), // ETF -> must stay excluded!
            ],
        });
        let svc = MarketDataService::new(provider, store.clone(), CachePolicy::default());
        let rep = run_vn_eod_sync_pipeline(
            &svc,
            &EodSyncConfig {
                include_pit_bctc_check: false,
                refresh_universe_catalog: true,
                ..EodSyncConfig::default()
            },
            |_| {},
        )
        .await
        .unwrap();

        assert_eq!(
            rep.candidate_equities, 2,
            "NAB and MCM must be synced while D99 and ETF are excluded"
        );
        assert_eq!(rep.splits_synced_symbols, 2);
        assert_eq!(rep.unadjusted_synced_symbols, 2);
        let nab = SymbolKey::new("HOSE", "NAB").unwrap();
        assert!(
            store
                .series_meta(&SeriesKey::new(&nab, Interval::D1, Adjustment::Unadjusted))
                .unwrap()
                .is_some()
        );
    }
}
