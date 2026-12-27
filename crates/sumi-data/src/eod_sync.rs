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
    let _ = store.consolidate_migrated_vn_venues(None);
    let _ = store.heal_post_dividend_spliced_series();
    Ok((merged_rows, pit_upserted))
}

/// Computes the exact `15:10:00 ICT` (`08:10:00 UTC`) post-close Unix millisecond cutoff
/// for the Vietnam trading session day represented by `target_session_ms` (`1:1` with `VnSessionClock`).
#[must_use]
pub fn vn_session_close_1505_ict_ms(target_session_ms: i64) -> i64 {
    let ict_day = (target_session_ms + 7 * 3_600_000).div_euclid(86_400_000);
    ict_day.saturating_mul(86_400_000) + (8 * 3_600 + 10 * 60) * 1_000
}

/// Determines whether `sumi sync-eod` / `"Đồng Bộ Chốt Phiên 15:05"` should automatically trigger
/// an incremental online `PIT BCTC` check today (`Clean-Slate < 5,000 rows`, `Circular 96/2020/TT-BTC`
/// disclosure windows, or `> 14` days since last update, at most once per ICT civil day).
#[must_use]
pub fn should_auto_sync_seasonal_pit_bctc(store: &SqliteMarketStore, now_utc_ms: i64) -> bool {
    let existing_rows = store.count_pit_quarterly_fundamentals().unwrap_or(0);
    if existing_rows < 5_000 {
        return true;
    }
    let ict_ms = now_utc_ms.saturating_add(7 * 3_600_000);
    let ict_day = ict_ms.div_euclid(86_400_000);
    let today_00_ict_utc_ms = ict_day.saturating_mul(86_400_000) - 7 * 3_600_000;
    let max_updated = store
        .max_pit_quarterly_fundamentals_updated_at_ms()
        .ok()
        .flatten();
    if max_updated.is_some_and(|ts| ts >= today_00_ict_utc_ms) {
        return false;
    }
    let in_circular96_season = chrono::DateTime::from_timestamp_millis(ict_ms)
        .map(|dt| {
            let m = dt.month();
            let d = dt.day();
            (m == 1 && d >= 15)
                || m == 2
                || m == 3
                || (m == 4 && (d <= 5 || d >= 15))
                || (m == 5 && d <= 10)
                || (m == 7 && d >= 15)
                || m == 8
                || (m == 10 && d >= 15)
                || (m == 11 && d <= 10)
        })
        .unwrap_or(false);
    let stale_gt_14d = max_updated.is_none_or(|ts| now_utc_ms.saturating_sub(ts) > 14 * 86_400_000);
    in_circular96_season || stale_gt_14d
}

fn resolve_scope_equity_candidates(
    store: &SqliteMarketStore,
    scope_upper: &str,
    explicit_tickers: Option<&[String]>,
) -> Result<Vec<SymbolKey>> {
    let raw_list: Vec<SymbolKey> = match scope_upper {
        "WATCHLIST" | "EXPLICIT" => explicit_tickers
            .unwrap_or_default()
            .iter()
            .filter_map(|t| {
                let trimmed = t.trim();
                if trimmed.is_empty() || trimmed.starts_with("###") {
                    return None;
                }
                SymbolKey::parse(trimmed).ok().or_else(|| {
                    (!trimmed.contains(':'))
                        .then(|| {
                            SymbolKey::new(infer_vn_exchange_for_ticker(trimmed, false), trimmed)
                                .ok()
                        })
                        .flatten()
                })
            })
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
        let allow_explicit_etf = matches!(scope_upper, "WATCHLIST" | "EXPLICIT");
        if ResolvedSymbol::is_vn_market_index_symbol(&sym_up)
            || sym_up.starts_with("VN30")
            || sym_up.ends_with("F1!")
            || is_vn_covered_warrant_ticker(&sym_up)
            || (!allow_explicit_etf && is_vn_etf_or_fund_ticker(&sym_up))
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
    on_progress: F,
) -> Result<EodSyncReport>
where
    P: MarketDataProvider + 'static,
    F: FnMut(EodSyncProgress) + Send,
{
    run_vn_eod_sync_pipeline_at_ms(
        service,
        cfg,
        chrono::Utc::now().timestamp_millis(),
        on_progress,
    )
    .await
}

/// Backoff for wake-from-sleep Wi-Fi/DNS association (`2s -> 4s -> 8s`; `0` in unit tests).
fn wake_backoff(attempt: usize) -> std::time::Duration {
    if cfg!(test) {
        std::time::Duration::ZERO
    } else {
        std::time::Duration::from_secs(2_u64 << attempt.min(2))
    }
}

fn chunk_is_all_transport_failure(batch: &crate::types::BatchBarsResult) -> bool {
    batch.successful.is_empty()
        && !batch.failed.is_empty()
        && batch
            .failed
            .iter()
            .all(|(_, msg)| crate::error::is_transport_failure_text(msg))
}

async fn run_vn_eod_sync_pipeline_at_ms<P, F>(
    service: &MarketDataService<P>,
    cfg: &EodSyncConfig,
    now_ms: i64,
    mut on_progress: F,
) -> Result<EodSyncReport>
where
    P: MarketDataProvider + 'static,
    F: FnMut(EodSyncProgress) + Send,
{
    if service.policy().offline_mode {
        return Err(DataError::Offline(
            "Không thể đồng bộ chốt phiên EOD 15:10 khi đang bật chế độ Offline.".to_owned(),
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

    let (expected_session_date, expected_session_ms) =
        latest_expected_vn_trading_session_ms(now_ms);
    let expected_close_1505_ict_ms = vn_session_close_1505_ict_ms(expected_session_ms);
    let expected_post_close_ready = now_ms >= expected_close_1505_ict_ms;

    // 1. Master Clock First: `HOSE:VNINDEX`, `HOSE:VN30`, `HNX:HNXINDEX`, `UPCOM:UPCOMINDEX`, `HNX:VN30F1!`
    //    (`Adjustment::Splits`, plus symmetric `Adjustment::Unadjusted` mirror for `HNX:VN30F1!`).
    //    Any master index with `< 1,000` cached `1D Splits` bars (`!reached_start`) is deep-backfilled (`4,500` bars, 2012–2026).
    let master_indices: Vec<SymbolKey> = [
        ("HOSE", "VNINDEX"),
        ("HOSE", "VN30"),
        ("HNX", "HNXINDEX"),
        ("UPCOM", "UPCOMINDEX"),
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

    let store = service.store().clone();
    let (
        deep_master_indices,
        delta_master_indices,
        full_shallow_master_indices,
        vnindex_already_finalized,
    ) = tokio::task::spawn_blocking({
        let st = store.clone();
        let all_idx = master_indices.clone();
        move || {
            let mut deep = Vec::new();
            let mut delta = Vec::new();
            let mut full_shallow = Vec::new();
            let mut vnindex_finalized = false;
            for sk in all_idx {
                let meta = st
                    .series_meta(&SeriesKey::new(&sk, Interval::D1, Adjustment::Splits))
                    .ok()
                    .flatten();
                let vn30f_unadj_ok = if sk.symbol.eq_ignore_ascii_case("VN30F1!") {
                    st.series_meta(&SeriesKey::new(&sk, Interval::D1, Adjustment::Unadjusted))
                        .ok()
                        .flatten()
                        .is_some_and(|u| u.latest_ms == expected_session_ms)
                } else {
                    true
                };
                match meta {
                    None => deep.push(sk),
                    Some(m) if m.bar_count < 1_000 && !m.reached_start => deep.push(sk),
                    Some(m)
                        if expected_post_close_ready
                            && m.latest_ms == expected_session_ms
                            && m.updated_at_ms >= expected_close_1505_ict_ms
                            && m.source == "tradingview"
                            && vn30f_unadj_ok =>
                    {
                        // Already finalized post-15:05 ICT for `expected_session_ms` -> 0 WS calls!
                        if sk.symbol == "VNINDEX" {
                            vnindex_finalized = true;
                        }
                    }
                    Some(m)
                        if m.bar_count >= 1_000
                            && count_missing_vn_sessions(m.latest_ms, expected_session_ms) <= 5 =>
                    {
                        delta.push(sk);
                    }
                    Some(_) => full_shallow.push(sk),
                }
            }
            (deep, delta, full_shallow, vnindex_finalized)
        }
    })
    .await
    .unwrap_or_else(|_| (master_indices.clone(), Vec::new(), Vec::new(), false));

    let mut master_batch = crate::types::BatchBarsResult {
        successful: Vec::new(),
        failed: Vec::new(),
        elapsed_ms: 0,
    };
    let mut pending_delta = delta_master_indices;
    let mut pending_full_shallow = full_shallow_master_indices;
    let mut pending_deep = deep_master_indices;
    if !pending_delta.is_empty() || !pending_full_shallow.is_empty() || !pending_deep.is_empty() {
        for attempt in 0..3_usize {
            master_batch.failed.clear();
            if !pending_delta.is_empty() {
                let b = service
                    .sync_delta_batch_with_overlap_guard(
                        &pending_delta,
                        Interval::D1,
                        Adjustment::Splits,
                        10,
                        num_bars.max(300),
                    )
                    .await;
                master_batch.successful.extend(b.successful);
                master_batch.failed.extend(b.failed);
                master_batch.elapsed_ms += b.elapsed_ms;
            }
            if !pending_full_shallow.is_empty() {
                let b = service
                    .sync_batch(
                        &pending_full_shallow,
                        Interval::D1,
                        Adjustment::Splits,
                        num_bars,
                    )
                    .await;
                master_batch.successful.extend(b.successful);
                master_batch.failed.extend(b.failed);
                master_batch.elapsed_ms += b.elapsed_ms;
            }
            if !pending_deep.is_empty() {
                let deep_bars = 4_500_usize.max(num_bars);
                let b = service
                    .sync_batch(&pending_deep, Interval::D1, Adjustment::Splits, deep_bars)
                    .await;
                master_batch.successful.extend(b.successful);
                master_batch.failed.extend(b.failed);
                master_batch.elapsed_ms += b.elapsed_ms;
            }
            let vnindex_ok = vnindex_already_finalized
                || master_batch
                    .successful
                    .iter()
                    .any(|(k, b)| k.symbol == "VNINDEX" && !b.is_empty());
            let only_transport = !master_batch.failed.is_empty()
                && master_batch
                    .failed
                    .iter()
                    .all(|(_, m)| crate::error::is_transport_failure_text(m));
            if vnindex_ok || !only_transport || attempt == 2 {
                break;
            }
            let done: std::collections::HashSet<String> = master_batch
                .successful
                .iter()
                .map(|(k, _)| k.ticker())
                .collect();
            pending_delta.retain(|k| !done.contains(&k.ticker()));
            pending_full_shallow.retain(|k| !done.contains(&k.ticker()));
            pending_deep.retain(|k| !done.contains(&k.ticker()));
            tokio::time::sleep(wake_backoff(attempt)).await;
        }
    }
    let master_clock_synced = vnindex_already_finalized
        || master_batch
            .successful
            .iter()
            .any(|(k, b)| k.symbol == "VNINDEX" && !b.is_empty());
    if !master_clock_synced && !master_batch.failed.is_empty() {
        return Err(DataError::Offline(
            "master_clock unreachable after 3 retries".into(),
        ));
    }
    if expected_post_close_ready && !master_batch.successful.is_empty() {
        let master_stamp_keys: Vec<SeriesKey> = master_batch
            .successful
            .iter()
            .filter(|(_, b)| {
                b.last()
                    .is_some_and(|bar| bar.timestamp >= expected_session_ms)
            })
            .map(|(k, _)| SeriesKey::new(k, Interval::D1, Adjustment::Splits))
            .collect();
        if !master_stamp_keys.is_empty() {
            let st_m = store.clone();
            let _ = tokio::task::spawn_blocking(move || {
                st_m.stamp_series_meta_checked_at_ms_batch(&master_stamp_keys, now_ms)
            })
            .await;
        }
    }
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
    } else if eff_scope == "EXPLICIT" {
        false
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
                let auth_venues: std::collections::HashMap<String, String> = discovered
                    .iter()
                    .filter(|s| matches!(s.exchange.as_str(), "HOSE" | "HNX" | "UPCOM"))
                    .map(|s| (s.symbol.to_ascii_uppercase(), s.exchange.clone()))
                    .collect();
                let st_cat = store.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = st_cat.upsert_symbols_bulk(&discovered);
                    let _ = st_cat.consolidate_migrated_vn_venues(Some(&auth_venues));
                })
                .await;
            }
            Ok(_) => {}
            Err(err) => {
                tracing::warn!(error = %err, "optional VN universe catalog refresh skipped during EOD sync");
            }
        }
    } else {
        let st_mig = store.clone();
        let _ =
            tokio::task::spawn_blocking(move || st_mig.consolidate_migrated_vn_venues(None)).await;
    }

    // 1C. Self-heal VNDirect `/v4/industry_classification` L2–L4 ICB taxonomy whenever catalog refreshes
    //     or fewer than 1,000 local VN symbols carry `icb_code` (`0` network egress on mock providers).
    let need_icb_heal = if need_catalog_refresh {
        true
    } else if eff_scope == "EXPLICIT" {
        false
    } else {
        let st_icb_cnt = store.clone();
        tokio::task::spawn_blocking(move || {
            st_icb_cnt.count_vn_symbols_with_icb_code().unwrap_or(0) < 1_000
        })
        .await
        .unwrap_or(false)
    };
    if need_icb_heal
        && let Ok(Some(icb_map)) = service.provider().fetch_vn_icb_classification_map().await
        && !icb_map.is_empty()
    {
        let st_icb = store.clone();
        let _ = tokio::task::spawn_blocking(move || {
            if let Ok(local_rows) = st_icb.search_local_symbols("", None, 5_000) {
                let mut updates = Vec::new();
                for h in local_rows {
                    if !matches!(h.exchange.as_str(), "HOSE" | "HNX" | "UPCOM") {
                        continue;
                    }
                    let sym = h.symbol.trim().to_ascii_uppercase();
                    if let Some((code, name)) = icb_map.get(&sym) {
                        updates.push((
                            h.exchange,
                            sym,
                            Some(code.clone()),
                            (!name.is_empty()).then(|| name.clone()),
                        ));
                    }
                }
                if !updates.is_empty() {
                    let _ = st_icb.enrich_vn_symbols_icb_metadata(&updates);
                }
            }
        })
        .await;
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
    let target_close_1505_ict_ms = vn_session_close_1505_ict_ms(target_session_ms);
    let post_close_1505_ready = now_ms >= target_close_1505_ict_ms;

    // 2. Plan stale `Adjustment::Splits` and `Adjustment::Unadjusted` targets across active VN cash equities
    struct PlannedEodTargets {
        candidate_equities: usize,
        stale_splits: Vec<SymbolKey>,
        stale_unadj: Vec<SymbolKey>,
        splits_meta_by_sym: std::collections::HashMap<String, (i64, usize, usize)>,
        unadj_meta_by_sym: std::collections::HashMap<String, (i64, usize, usize)>,
        desynced_splits_syms: std::collections::HashSet<String>,
        desynced_unadj_syms: std::collections::HashSet<String>,
    }
    let scope_for_plan = eff_scope.clone();
    let explicit_clone = cfg.explicit_tickers.clone();
    let PlannedEodTargets {
        candidate_equities,
        mut stale_splits,
        mut stale_unadj,
        splits_meta_by_sym,
        unadj_meta_by_sym,
        desynced_splits_syms,
        desynced_unadj_syms,
    } = tokio::task::spawn_blocking({
        let st = store.clone();
        move || -> Result<PlannedEodTargets> {
            let cands =
                resolve_scope_equity_candidates(&st, &scope_for_plan, explicit_clone.as_deref())?;
            let active_floor_ms = target_session_ms.saturating_sub(150 * 86_400_000);
            let is_explicit_watchlist = matches!(
                scope_for_plan.as_str(),
                "WATCHLIST" | "EXPLICIT" | "QMV30" | "QMV60"
            );

            struct RankedEq {
                sk: SymbolKey,
                prio: u8,
                latest_ms: i64,
                need_splits: bool,
                need_unadj: bool,
                s_lags_u: bool,
                u_lags_s: bool,
                splits_info: Option<(i64, usize, usize)>,
                unadj_info: Option<(i64, usize, usize)>,
            }
            let mut ranked = Vec::with_capacity(cands.len());
            for sk in cands {
                let s_meta_full =
                    st.series_meta(&SeriesKey::new(&sk, Interval::D1, Adjustment::Splits))?;
                let u_meta_full =
                    st.series_meta(&SeriesKey::new(&sk, Interval::D1, Adjustment::Unadjusted))?;
                let s_meta = s_meta_full.as_ref().map(|m| m.latest_ms);
                let u_meta = u_meta_full.as_ref().map(|m| m.latest_ms);
                let is_newly_discovered_catalog_sym = s_meta.is_none() && u_meta.is_none();
                let is_active = is_explicit_watchlist
                    || is_newly_discovered_catalog_sym
                    || s_meta.is_some_and(|t| t >= active_floor_ms)
                    || u_meta.is_some_and(|t| t >= active_floor_ms);
                if !is_active {
                    // Skip long-delisted 2010–2022 shells (`> 150d` dormant) during live EOD sync!
                    continue;
                }
                let s_missing = s_meta.map(|ts| count_missing_vn_sessions(ts, target_session_ms));
                let u_missing = u_meta.map(|ts| count_missing_vn_sessions(ts, target_session_ms));
                let s_lags_u = u_meta.is_some_and(|u| s_meta.is_none_or(|s| s < u));
                let u_lags_s = s_meta.is_some_and(|s| u_meta.is_none_or(|u| u < s));

                let s_already_checked_0vol = !s_lags_u
                    && post_close_1505_ready
                    && s_missing.is_some_and(|m| m >= 1)
                    && s_meta_full.as_ref().is_some_and(|m| {
                        m.source == "tradingview" && m.updated_at_ms >= target_close_1505_ict_ms
                    });
                let u_already_checked_0vol = !u_lags_s
                    && post_close_1505_ready
                    && u_missing.is_some_and(|m| m >= 1)
                    && u_meta_full.as_ref().is_some_and(|m| {
                        m.source == "tradingview" && m.updated_at_ms >= target_close_1505_ict_ms
                    });

                let s_intraday_unfinalized = (post_close_1505_ready
                    && s_missing == Some(0)
                    && s_meta_full.as_ref().is_some_and(|m| {
                        m.latest_ms == target_session_ms
                            && ((m.updated_at_ms >= target_session_ms
                                && m.updated_at_ms < target_close_1505_ict_ms)
                                || m.source == "tradingview_live")
                    }))
                    || (!post_close_1505_ready
                        && scope_for_plan == "EXPLICIT"
                        && s_missing == Some(0)
                        && s_meta_full
                            .as_ref()
                            .is_some_and(|m| m.updated_at_ms < now_ms.saturating_sub(60_000)));
                let u_intraday_unfinalized = (post_close_1505_ready
                    && u_missing == Some(0)
                    && u_meta_full.as_ref().is_some_and(|m| {
                        m.latest_ms == target_session_ms
                            && ((m.updated_at_ms >= target_session_ms
                                && m.updated_at_ms < target_close_1505_ict_ms)
                                || m.source == "tradingview_live")
                    }))
                    || (!post_close_1505_ready
                        && scope_for_plan == "EXPLICIT"
                        && u_missing == Some(0)
                        && u_meta_full
                            .as_ref()
                            .is_some_and(|m| m.updated_at_ms < now_ms.saturating_sub(60_000)));

                let need_splits = s_lags_u
                    || match s_missing {
                        None => true,
                        Some(m) => (m > 0 && !s_already_checked_0vol) || s_intraday_unfinalized,
                    };
                let need_unadj = u_lags_s
                    || match u_missing {
                        None => true,
                        Some(m) => (m > 0 && !u_already_checked_0vol) || u_intraday_unfinalized,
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
                let splits_info = match (&s_meta_full, s_missing) {
                    (Some(m), Some(miss))
                        if m.latest_ms > 0 && (miss >= 1 || s_intraday_unfinalized || s_lags_u) =>
                    {
                        Some((m.latest_ms, m.bar_count, miss.max(usize::from(s_lags_u))))
                    }
                    _ => None,
                };
                let unadj_info = match (&u_meta_full, u_missing) {
                    (Some(m), Some(miss))
                        if m.latest_ms > 0 && (miss >= 1 || u_intraday_unfinalized || u_lags_s) =>
                    {
                        Some((m.latest_ms, m.bar_count, miss.max(usize::from(u_lags_s))))
                    }
                    _ => None,
                };
                ranked.push(RankedEq {
                    sk,
                    prio,
                    latest_ms,
                    need_splits,
                    need_unadj,
                    s_lags_u,
                    u_lags_s,
                    splits_info,
                    unadj_info,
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
            let mut s_info_map = std::collections::HashMap::new();
            let mut u_info_map = std::collections::HashMap::new();
            let mut desynced_s = std::collections::HashSet::new();
            let mut desynced_u = std::collections::HashSet::new();
            for r in ranked {
                if r.s_lags_u {
                    desynced_s.insert(r.sk.symbol.clone());
                }
                if r.u_lags_s {
                    desynced_u.insert(r.sk.symbol.clone());
                }
                if r.need_splits {
                    if let Some(info) = r.splits_info {
                        s_info_map.insert(r.sk.symbol.clone(), info);
                    }
                    s_out.push(r.sk.clone());
                }
                if r.need_unadj {
                    if let Some(info) = r.unadj_info {
                        u_info_map.insert(r.sk.symbol.clone(), info);
                    }
                    u_out.push(r.sk);
                }
            }
            Ok(PlannedEodTargets {
                candidate_equities: total_active,
                stale_splits: s_out,
                stale_unadj: u_out,
                splits_meta_by_sym: s_info_map,
                unadj_meta_by_sym: u_info_map,
                desynced_splits_syms: desynced_s,
                desynced_unadj_syms: desynced_u,
            })
        }
    })
    .await
    .map_err(|e| DataError::Storage(format!("join error planning EOD targets: {e}")))??;

    // 2B. Post-`15:05 ICT` 1-POST HTTP Preflight (`vietnam/scan` `["name","close","volume","time"]`, ~150ms)
    //     with mandatory `>= 50` active-on-`target_session_ms` CDN quorum guard:
    //     - Eliminates WS handshakes across ALL dormant stocks (`missing >= 1`) whenever `scan_day_utc_ms <= cached_latest_ms`,
    //       OR `missing == 1` with `volume == 0 / null`.
    //     - Also skips delisted / non-TradingView shells absent from `vietnam/scan` when `is_complete_catalog` is `true`.
    //     - Falls back to `fetch_vn_zero_volume_symbols_preflight` (`missing == 1` only) when a mock provider
    //       returns `Ok(None)` from `fetch_vn_scan_activity_preflight`.
    let is_explicit_watchlist_scope = matches!(
        eff_scope.as_str(),
        "WATCHLIST" | "EXPLICIT" | "QMV30" | "QMV60"
    );
    if post_close_1505_ready && (!stale_splits.is_empty() || !stale_unadj.is_empty()) {
        let mut preflight_res = service.provider().fetch_vn_scan_activity_preflight().await;
        for attempt in 0..2_usize {
            if preflight_res.is_ok() {
                break;
            }
            tokio::time::sleep(wake_backoff(attempt)).await;
            preflight_res = service.provider().fetch_vn_scan_activity_preflight().await;
        }
        match preflight_res {
            Ok(Some(snap)) => {
                let active_on_target_count = snap.active_on_target_count(target_session_ms);
                if active_on_target_count < 50 {
                    tracing::debug!(
                        active_on_target_count,
                        target_session_ms,
                        "vietnam/scan CDN not yet rolled over to target_session_ms; skipping preflight"
                    );
                } else {
                    let mut stamp_keys = Vec::new();
                    stale_splits.retain(|sk| {
                        if desynced_splits_syms.contains(&sk.symbol) {
                            return true;
                        }
                        if let Some(entry) = snap.latest_by_symbol.get(&sk.symbol) {
                            if let Some(&(cached_latest_ms, _, missing)) =
                                splits_meta_by_sym.get(&sk.symbol)
                                && cached_latest_ms > 0
                            {
                                let no_newer_bar = missing >= 1
                                    && entry
                                        .bar_day_utc_ms
                                        .is_some_and(|scan_ms| scan_ms <= cached_latest_ms);
                                let one_sess_zero_vol = missing == 1
                                    && entry.volume.is_none_or(|v| !v.is_finite() || v <= 0.0);
                                if no_newer_bar || one_sess_zero_vol {
                                    stamp_keys.push(SeriesKey::new(
                                        sk,
                                        Interval::D1,
                                        Adjustment::Splits,
                                    ));
                                    return false;
                                }
                            }
                        } else if snap.is_complete_catalog && !is_explicit_watchlist_scope {
                            if splits_meta_by_sym
                                .get(&sk.symbol)
                                .is_some_and(|&(cached_latest_ms, _, _)| cached_latest_ms > 0)
                            {
                                stamp_keys.push(SeriesKey::new(
                                    sk,
                                    Interval::D1,
                                    Adjustment::Splits,
                                ));
                            }
                            return false;
                        }
                        true
                    });
                    stale_unadj.retain(|sk| {
                        if desynced_unadj_syms.contains(&sk.symbol) {
                            return true;
                        }
                        if let Some(entry) = snap.latest_by_symbol.get(&sk.symbol) {
                            if let Some(&(cached_latest_ms, _, missing)) =
                                unadj_meta_by_sym.get(&sk.symbol)
                                && cached_latest_ms > 0
                            {
                                let no_newer_bar = missing >= 1
                                    && entry
                                        .bar_day_utc_ms
                                        .is_some_and(|scan_ms| scan_ms <= cached_latest_ms);
                                let one_sess_zero_vol = missing == 1
                                    && entry.volume.is_none_or(|v| !v.is_finite() || v <= 0.0);
                                if no_newer_bar || one_sess_zero_vol {
                                    stamp_keys.push(SeriesKey::new(
                                        sk,
                                        Interval::D1,
                                        Adjustment::Unadjusted,
                                    ));
                                    return false;
                                }
                            }
                        } else if snap.is_complete_catalog && !is_explicit_watchlist_scope {
                            if unadj_meta_by_sym
                                .get(&sk.symbol)
                                .is_some_and(|&(cached_latest_ms, _, _)| cached_latest_ms > 0)
                            {
                                stamp_keys.push(SeriesKey::new(
                                    sk,
                                    Interval::D1,
                                    Adjustment::Unadjusted,
                                ));
                            }
                            return false;
                        }
                        true
                    });
                    if !stamp_keys.is_empty() {
                        let st_stamp = store.clone();
                        let _ = tokio::task::spawn_blocking(move || {
                            st_stamp.stamp_series_meta_checked_at_ms_batch(&stamp_keys, now_ms)
                        })
                        .await;
                        service.invalidate_ram_cache();
                    }
                }
            }
            Ok(None) => {
                let has_one_sess = splits_meta_by_sym.values().any(|&(_, _, miss)| miss == 1)
                    || unadj_meta_by_sym.values().any(|&(_, _, miss)| miss == 1);
                if has_one_sess
                    && let Ok(Some(zero_vol_syms)) = service
                        .provider()
                        .fetch_vn_zero_volume_symbols_preflight()
                        .await
                    && !zero_vol_syms.is_empty()
                {
                    let mut stamp_keys = Vec::new();
                    stale_splits.retain(|sk| {
                        if desynced_splits_syms.contains(&sk.symbol) {
                            return true;
                        }
                        if splits_meta_by_sym
                            .get(&sk.symbol)
                            .is_some_and(|&(_, _, miss)| miss == 1)
                            && zero_vol_syms.contains(&sk.symbol)
                        {
                            stamp_keys.push(SeriesKey::new(sk, Interval::D1, Adjustment::Splits));
                            false
                        } else {
                            true
                        }
                    });
                    stale_unadj.retain(|sk| {
                        if desynced_unadj_syms.contains(&sk.symbol) {
                            return true;
                        }
                        if unadj_meta_by_sym
                            .get(&sk.symbol)
                            .is_some_and(|&(_, _, miss)| miss == 1)
                            && zero_vol_syms.contains(&sk.symbol)
                        {
                            stamp_keys.push(SeriesKey::new(
                                sk,
                                Interval::D1,
                                Adjustment::Unadjusted,
                            ));
                            false
                        } else {
                            true
                        }
                    });
                    if !stamp_keys.is_empty() {
                        let st_stamp = store.clone();
                        let _ = tokio::task::spawn_blocking(move || {
                            st_stamp.stamp_series_meta_checked_at_ms_batch(&stamp_keys, now_ms)
                        })
                        .await;
                        service.invalidate_ram_cache();
                    }
                }
            }
            Err(err) => {
                tracing::debug!(
                    error = %err,
                    "vietnam/scan preflight skipped non-fatally; proceeding with standard WS sync"
                );
            }
        }
    }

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

    // 3A. Batch-sync `Adjustment::Splits` (`10`-bar overlap-guarded delta fast-path + full backfill)
    let mut post_close_synced_keys: Vec<SeriesKey> = Vec::new();
    let mut consecutive_transport_failed_chunks = 0_usize;
    let (delta_splits, full_splits): (Vec<SymbolKey>, Vec<SymbolKey>) =
        stale_splits.into_iter().partition(|sk| {
            splits_meta_by_sym
                .get(&sk.symbol)
                .is_some_and(|&(_, bar_count, missing)| bar_count >= 200 && missing <= 5)
        });
    for (is_delta, group) in [(true, &delta_splits), (false, &full_splits)] {
        for chunk in group.chunks(chunk_size) {
            let cur_tk = chunk.first().map_or_else(String::new, SymbolKey::ticker);
            let mut batch = if is_delta {
                service
                    .sync_delta_batch_with_overlap_guard(
                        chunk,
                        Interval::D1,
                        Adjustment::Splits,
                        10,
                        num_bars.max(300),
                    )
                    .await
            } else {
                service
                    .sync_batch(chunk, Interval::D1, Adjustment::Splits, num_bars)
                    .await
            };
            if chunk_is_all_transport_failure(&batch) {
                tokio::time::sleep(if cfg!(test) {
                    std::time::Duration::ZERO
                } else {
                    std::time::Duration::from_secs(3)
                })
                .await;
                batch = if is_delta {
                    service
                        .sync_delta_batch_with_overlap_guard(
                            chunk,
                            Interval::D1,
                            Adjustment::Splits,
                            10,
                            num_bars.max(300),
                        )
                        .await
                } else {
                    service
                        .sync_batch(chunk, Interval::D1, Adjustment::Splits, num_bars)
                        .await
                };
            }
            if chunk_is_all_transport_failure(&batch) {
                consecutive_transport_failed_chunks += 1;
                if consecutive_transport_failed_chunks >= 2 {
                    return Err(DataError::Offline(
                        "EOD sync aborted: 2 consecutive chunks failed with only transport errors"
                            .into(),
                    ));
                }
            } else {
                consecutive_transport_failed_chunks = 0;
            }
            for (sk, bars) in &batch.successful {
                if !bars.is_empty() {
                    splits_synced_symbols += 1;
                    splits_bars_written += bars.len();
                    touched_symbols.insert(sk.ticker());
                    if post_close_1505_ready {
                        post_close_synced_keys.push(SeriesKey::new(
                            sk,
                            Interval::D1,
                            Adjustment::Splits,
                        ));
                    }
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
    }

    // 3B. Batch-sync `Adjustment::Unadjusted` (`RAW VND` parity, `10`-bar overlap-guarded delta + full backfill)
    let (delta_unadj, full_unadj): (Vec<SymbolKey>, Vec<SymbolKey>) =
        stale_unadj.into_iter().partition(|sk| {
            unadj_meta_by_sym
                .get(&sk.symbol)
                .is_some_and(|&(_, bar_count, missing)| bar_count >= 200 && missing <= 5)
        });
    for (is_delta, group) in [(true, &delta_unadj), (false, &full_unadj)] {
        for chunk in group.chunks(chunk_size) {
            let cur_tk = chunk.first().map_or_else(String::new, SymbolKey::ticker);
            let mut batch = if is_delta {
                service
                    .sync_delta_batch_with_overlap_guard(
                        chunk,
                        Interval::D1,
                        Adjustment::Unadjusted,
                        10,
                        num_bars.max(300),
                    )
                    .await
            } else {
                service
                    .sync_batch(chunk, Interval::D1, Adjustment::Unadjusted, num_bars)
                    .await
            };
            if chunk_is_all_transport_failure(&batch) {
                tokio::time::sleep(if cfg!(test) {
                    std::time::Duration::ZERO
                } else {
                    std::time::Duration::from_secs(3)
                })
                .await;
                batch = if is_delta {
                    service
                        .sync_delta_batch_with_overlap_guard(
                            chunk,
                            Interval::D1,
                            Adjustment::Unadjusted,
                            10,
                            num_bars.max(300),
                        )
                        .await
                } else {
                    service
                        .sync_batch(chunk, Interval::D1, Adjustment::Unadjusted, num_bars)
                        .await
                };
            }
            if chunk_is_all_transport_failure(&batch) {
                consecutive_transport_failed_chunks += 1;
                if consecutive_transport_failed_chunks >= 2 {
                    return Err(DataError::Offline(
                        "EOD sync aborted: 2 consecutive chunks failed with only transport errors"
                            .into(),
                    ));
                }
            } else {
                consecutive_transport_failed_chunks = 0;
            }
            for (sk, bars) in &batch.successful {
                if !bars.is_empty() {
                    unadjusted_synced_symbols += 1;
                    unadjusted_bars_written += bars.len();
                    touched_symbols.insert(sk.ticker());
                    if post_close_1505_ready {
                        post_close_synced_keys.push(SeriesKey::new(
                            sk,
                            Interval::D1,
                            Adjustment::Unadjusted,
                        ));
                    }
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
    }
    if !post_close_synced_keys.is_empty() {
        let stamp_ts = now_ms.max(chrono::Utc::now().timestamp_millis());
        let st_fin = store.clone();
        let _ = tokio::task::spawn_blocking(move || {
            st_fin.stamp_series_meta_checked_at_ms_batch(&post_close_synced_keys, stamp_ts)
        })
        .await;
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
            let is_clean_slate_bctc = total_pit_before_online < 5_000;
            let bctc_cfg = PitBctcSyncConfig {
                from_year: if is_clean_slate_bctc {
                    2018
                } else {
                    (cur_year - 1).max(2024)
                },
                to_year: cur_year,
                out_csv_path: stage_csv,
                enable_targeted_gap_fill: true,
                max_gap_fill_symbols: if is_clean_slate_bctc { 240 } else { 90 },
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

    let _ = tokio::task::spawn_blocking({
        let st = store.clone();
        move || st.checkpoint_wal_passive()
    })
    .await;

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

    #[tokio::test]
    async fn eod_sync_zero_volume_preflight_respects_1505_ict_guard_and_offline_fallback() {
        struct ZeroVolMockProvider {
            calls: Mutex<Vec<(Vec<String>, Adjustment, usize)>>,
            latest_ts_ms: i64,
            preflight_mode: Mutex<Option<std::result::Result<Vec<String>, &'static str>>>,
        }

        #[async_trait]
        impl MarketDataProvider for ZeroVolMockProvider {
            async fn search_symbols(
                &self,
                _q: &str,
                _ex: Option<&str>,
                _lim: usize,
            ) -> Result<Vec<SymbolSearchResult>> {
                Ok(Vec::new())
            }

            async fn resolve_symbol(&self, symbol: &SymbolKey) -> Result<ResolvedSymbol> {
                Ok(ResolvedSymbol::from_cafef_vn_ticker(
                    &symbol.exchange,
                    &symbol.symbol,
                    symbol.symbol == "VNINDEX"
                        || symbol.symbol == "VN30"
                        || symbol.symbol == "HNXINDEX"
                        || symbol.symbol == "UPCOMINDEX",
                ))
            }

            async fn fetch_history(
                &self,
                _series: &SeriesKey,
                _num_bars: usize,
                _from_ms: Option<i64>,
            ) -> Result<HistoryFetchOutput> {
                Err(DataError::Offline("unused".to_owned()))
            }

            async fn fetch_history_batch(
                &self,
                symbols: &[SymbolKey],
                _interval: Interval,
                adjustment: Adjustment,
                num_bars: usize,
            ) -> BatchBarsResult {
                self.calls.lock().unwrap().push((
                    symbols.iter().map(SymbolKey::ticker).collect(),
                    adjustment,
                    num_bars,
                ));
                let successful = symbols
                    .iter()
                    .map(|sk| {
                        // Simulate real TradingView behavior: 0-volume stock `VCA` produces NO new bar today!
                        let ts = if sk.symbol == "VCA" {
                            self.latest_ts_ms - 86_400_000
                        } else {
                            self.latest_ts_ms
                        };
                        (
                            sk.clone(),
                            vec![OhlcvBar::new(
                                ts, 15_000.0, 15_200.0, 14_900.0, 15_000.0, 10_000.0,
                            )],
                        )
                    })
                    .collect();
                BatchBarsResult {
                    successful,
                    failed: Vec::new(),
                    elapsed_ms: 2,
                }
            }

            async fn subscribe_bars(&self, _key: SeriesKey) -> Result<BarSubscription> {
                Err(DataError::Offline("unused".to_owned()))
            }

            async fn subscribe_quotes(
                &self,
                _symbols: Vec<SymbolKey>,
            ) -> Result<QuoteSubscription> {
                Err(DataError::Offline("unused".to_owned()))
            }

            async fn fetch_vn_zero_volume_symbols_preflight(
                &self,
            ) -> Result<Option<std::collections::HashSet<String>>> {
                match self.preflight_mode.lock().unwrap().clone() {
                    None => Ok(None),
                    Some(Ok(list)) => Ok(Some(list.into_iter().collect())),
                    Some(Err(msg)) => Err(DataError::Provider(msg.to_owned())),
                }
            }
        }

        let tmp = tempfile::tempdir().unwrap();
        let store = SqliteMarketStore::open(tmp.path().join("eod_0vol_guard.db")).unwrap();

        // Pick a Wednesday session (`2026-12-16`):
        // - `prev_session_ms` = Tuesday `2026-12-15 00:00:00 UTC` (missing == 1 session)
        // - `two_sessions_ago_ms` = Monday `2026-12-14 00:00:00 UTC` (missing == 2 sessions)
        let wed_day_start_ms = sumi_core::data::days_from_civil(2026, 12, 16) * 86_400_000;
        let tue_day_start_ms = wed_day_start_ms - 86_400_000;
        let mon_day_start_ms = wed_day_start_ms - 2 * 86_400_000;
        let close_1505_ms = vn_session_close_1505_ict_ms(wed_day_start_ms);
        let morning_1030_ict_ms = close_1505_ms - (4 * 3_600_000 + 35 * 60_000);
        let post_close_1525_ict_ms = close_1505_ms + 20 * 60_000;
        let post_close_1600_ict_ms = close_1505_ms + 55 * 60_000;

        // Seed `VNINDEX` with >= 1,000 bars so shallow master clock path is exercised alongside deep `VN30` (`10` bars)!
        let vni_sk = SymbolKey::new("HOSE", "VNINDEX").unwrap();
        let vni_bars: Vec<OhlcvBar> = (0..1_050_i64)
            .map(|i| {
                let ts = tue_day_start_ms - (1_049 - i) * 86_400_000;
                OhlcvBar::new(ts, 1_250.0, 1_260.0, 1_240.0, 1_255.0, 500_000_000.0)
            })
            .collect();
        let vn30_sk = SymbolKey::new("HOSE", "VN30").unwrap();
        let vn30_short = vec![OhlcvBar::new(
            tue_day_start_ms,
            1_320.0,
            1_330.0,
            1_315.0,
            1_325.0,
            200_000_000.0,
        )];

        // `HOSE:VCA` is 1 session behind (`tue`) and `0-volume` today;
        // `UPCOM:TWO` is 2 sessions behind (`mon`) and `0-volume` today (MUST NOT be skipped because missing == 2!).
        let vca_sk = SymbolKey::new("HOSE", "VCA").unwrap();
        let two_sk = SymbolKey::new("UPCOM", "TWO").unwrap();
        store
            .bulk_import_series_and_symbols(
                &[
                    (
                        SeriesKey::new(&vni_sk, Interval::D1, Adjustment::Splits),
                        vni_bars,
                        "tradingview".to_owned(),
                    ),
                    (
                        SeriesKey::new(&vn30_sk, Interval::D1, Adjustment::Splits),
                        vn30_short,
                        "tradingview".to_owned(),
                    ),
                    (
                        SeriesKey::new(&vca_sk, Interval::D1, Adjustment::Splits),
                        vec![OhlcvBar::new(
                            tue_day_start_ms,
                            15_000.0,
                            15_200.0,
                            14_900.0,
                            15_000.0,
                            1_000.0,
                        )],
                        "tradingview".to_owned(),
                    ),
                    (
                        SeriesKey::new(&vca_sk, Interval::D1, Adjustment::Unadjusted),
                        vec![OhlcvBar::new(
                            tue_day_start_ms,
                            15_000.0,
                            15_200.0,
                            14_900.0,
                            15_000.0,
                            1_000.0,
                        )],
                        "tradingview".to_owned(),
                    ),
                    (
                        SeriesKey::new(&two_sk, Interval::D1, Adjustment::Splits),
                        vec![OhlcvBar::new(
                            mon_day_start_ms,
                            12_000.0,
                            12_200.0,
                            11_900.0,
                            12_000.0,
                            1_000.0,
                        )],
                        "tradingview".to_owned(),
                    ),
                    (
                        SeriesKey::new(&two_sk, Interval::D1, Adjustment::Unadjusted),
                        vec![OhlcvBar::new(
                            mon_day_start_ms,
                            12_000.0,
                            12_200.0,
                            11_900.0,
                            12_000.0,
                            1_000.0,
                        )],
                        "tradingview".to_owned(),
                    ),
                ],
                &[
                    ResolvedSymbol::from_cafef_vn_ticker("HOSE", "VNINDEX", true),
                    ResolvedSymbol::from_cafef_vn_ticker("HOSE", "VN30", true),
                    ResolvedSymbol::from_cafef_vn_ticker("HOSE", "VCA", false),
                    ResolvedSymbol::from_cafef_vn_ticker("UPCOM", "TWO", false),
                ],
                false,
            )
            .unwrap();
        // Force `VCA` `updated_at_ms` back to Tuesday so it looks freshly synced as of yesterday close
        store
            .stamp_series_meta_checked_at_ms_batch(
                &[
                    SeriesKey::new(&vca_sk, Interval::D1, Adjustment::Splits),
                    SeriesKey::new(&vca_sk, Interval::D1, Adjustment::Unadjusted),
                ],
                tue_day_start_ms + 9 * 3_600_000,
            )
            .unwrap();

        let provider = Arc::new(ZeroVolMockProvider {
            calls: Mutex::new(Vec::new()),
            latest_ts_ms: wed_day_start_ms,
            preflight_mode: Mutex::new(Some(Ok(vec!["VCA".to_owned(), "TWO".to_owned()]))),
        });
        let svc =
            MarketDataService::new(Arc::clone(&provider), store.clone(), CachePolicy::default());
        let cfg = EodSyncConfig {
            include_pit_bctc_check: false,
            ..EodSyncConfig::default()
        };

        // Case 1: Morning `10:30 ICT` (`now_ms < 15:05 ICT`): MUST NOT skip `VCA` (also verifies deep 4_500 backfill on VN30 & UPCOMINDEX)!
        let _ = run_vn_eod_sync_pipeline_at_ms(&svc, &cfg, morning_1030_ict_ms, |_| {})
            .await
            .unwrap();
        {
            let calls = provider.calls.lock().unwrap();
            assert!(
                calls
                    .iter()
                    .any(|(syms, _, n)| syms.contains(&"HOSE:VN30".to_owned())
                        && syms.contains(&"UPCOM:UPCOMINDEX".to_owned())
                        && *n >= 4_500),
                "HOSE:VN30 (<1000 bars) and UPCOM:UPCOMINDEX (0 bars) must deep-backfill 4500 bars: {calls:?}"
            );
            assert!(
                calls
                    .iter()
                    .any(|(syms, adj, _)| syms.contains(&"HOSE:VCA".to_owned())
                        && *adj == Adjustment::Splits),
                "Morning run (< 15:05 ICT) must NEVER skip VCA via 0-volume stamp"
            );
        }

        // Re-reset `TWO` back to Monday (`missing == 2`) for post-close test
        {
            let conn = store.clone();
            drop(conn);
        }
        // Reset `VCA` `updated_at_ms` < `close_1505_ms` (note: `VCA` still has `latest_ms == tue_day_start_ms` -> `missing == 1`)
        let tmp2 = tempfile::tempdir().unwrap();
        let store2 = SqliteMarketStore::open(tmp2.path().join("eod_0vol_postclose.db")).unwrap();
        store2
            .bulk_import_series_and_symbols(
                &[
                    (
                        SeriesKey::new(&vni_sk, Interval::D1, Adjustment::Splits),
                        vec![OhlcvBar::new(
                            wed_day_start_ms,
                            1_255.0,
                            1_265.0,
                            1_250.0,
                            1_260.0,
                            500_000_000.0,
                        )],
                        "tradingview".to_owned(),
                    ),
                    (
                        SeriesKey::new(&vca_sk, Interval::D1, Adjustment::Splits),
                        vec![OhlcvBar::new(
                            tue_day_start_ms,
                            15_000.0,
                            15_200.0,
                            14_900.0,
                            15_000.0,
                            1_000.0,
                        )],
                        "tradingview".to_owned(),
                    ),
                    (
                        SeriesKey::new(&vca_sk, Interval::D1, Adjustment::Unadjusted),
                        vec![OhlcvBar::new(
                            tue_day_start_ms,
                            15_000.0,
                            15_200.0,
                            14_900.0,
                            15_000.0,
                            1_000.0,
                        )],
                        "tradingview".to_owned(),
                    ),
                    (
                        SeriesKey::new(&two_sk, Interval::D1, Adjustment::Splits),
                        vec![OhlcvBar::new(
                            mon_day_start_ms,
                            12_000.0,
                            12_200.0,
                            11_900.0,
                            12_000.0,
                            1_000.0,
                        )],
                        "tradingview".to_owned(),
                    ),
                    (
                        SeriesKey::new(&two_sk, Interval::D1, Adjustment::Unadjusted),
                        vec![OhlcvBar::new(
                            mon_day_start_ms,
                            12_000.0,
                            12_200.0,
                            11_900.0,
                            12_000.0,
                            1_000.0,
                        )],
                        "tradingview".to_owned(),
                    ),
                ],
                &[
                    ResolvedSymbol::from_cafef_vn_ticker("HOSE", "VNINDEX", true),
                    ResolvedSymbol::from_cafef_vn_ticker("HOSE", "VCA", false),
                    ResolvedSymbol::from_cafef_vn_ticker("UPCOM", "TWO", false),
                ],
                true,
            )
            .unwrap();
        // Set initial `updated_at_ms` of `VCA` & `TWO` in `store2` via raw SQLite back to Tuesday!
        {
            let c = rusqlite::Connection::open(tmp2.path().join("eod_0vol_postclose.db")).unwrap();
            c.execute(
                "UPDATE series_meta SET updated_at_ms = ?1 WHERE symbol IN ('VCA', 'TWO')",
                rusqlite::params![tue_day_start_ms + 9 * 3_600_000],
            )
            .unwrap();
        }

        provider.calls.lock().unwrap().clear();
        let svc2 = MarketDataService::new(
            Arc::clone(&provider),
            store2.clone(),
            CachePolicy::default(),
        );

        // Case 2: Post-close `15:25 ICT` (`>= 15:05 ICT`): `VCA` (`missing == 1`, `0-volume`) MUST skip WS & stamp `updated_at_ms`,
        // while `TWO` (`missing == 2`) MUST still be synced via WS!
        let _ = run_vn_eod_sync_pipeline_at_ms(&svc2, &cfg, post_close_1525_ict_ms, |_| {})
            .await
            .unwrap();
        {
            let calls = provider.calls.lock().unwrap();
            assert!(
                !calls
                    .iter()
                    .any(|(syms, _, _)| syms.contains(&"HOSE:VCA".to_owned())),
                "Post-close 15:25 ICT must skip 0-volume VCA (`0` WS calls): {calls:?}"
            );
            assert!(
                calls
                    .iter()
                    .any(|(syms, _, _)| syms.contains(&"UPCOM:TWO".to_owned())),
                "Symbol missing >= 2 sessions (`UPCOM:TWO`) must NEVER be skipped by 0-volume preflight"
            );
        }
        let vca_meta = store2
            .series_meta(&SeriesKey::new(&vca_sk, Interval::D1, Adjustment::Splits))
            .unwrap()
            .unwrap();
        assert_eq!(vca_meta.updated_at_ms, post_close_1525_ict_ms);

        // Case 3: Repeat run at `16:00 ICT` even with offline preflight failure (`Err`): `VCA` stays skipped via stamped `updated_at_ms >= 15:05 ICT`
        // AND preflight error does not fail the pipeline!
        *provider.preflight_mode.lock().unwrap() = Some(Err("simulated network outage"));
        provider.calls.lock().unwrap().clear();
        let rep3 = run_vn_eod_sync_pipeline_at_ms(&svc2, &cfg, post_close_1600_ict_ms, |_| {})
            .await
            .unwrap();
        assert!(rep3.master_clock_synced);
        {
            let calls = provider.calls.lock().unwrap();
            assert!(
                !calls
                    .iter()
                    .any(|(syms, _, _)| syms.contains(&"HOSE:VCA".to_owned())),
                "Repeat run at 16:00 ICT must skip VCA immediately via updated_at_ms >= 15:05 ICT"
            );
        }
    }

    #[tokio::test]
    async fn eod_sync_scan_time_quorum_skips_multi_session_dormant_and_10bar_overlap_refetches_300_on_split()
     {
        use crate::provider::{VnScanPreflightEntry, VnScanPreflightSnapshot};

        struct DeltaAndQuorumMockProvider {
            calls: Mutex<Vec<(Vec<String>, Adjustment, usize)>>,
            target_ts_ms: i64,
            snap: Mutex<Option<VnScanPreflightSnapshot>>,
            split_rescale_sym: &'static str,
        }

        #[async_trait]
        impl MarketDataProvider for DeltaAndQuorumMockProvider {
            async fn search_symbols(
                &self,
                _q: &str,
                _ex: Option<&str>,
                _lim: usize,
            ) -> Result<Vec<SymbolSearchResult>> {
                Ok(Vec::new())
            }

            async fn resolve_symbol(&self, symbol: &SymbolKey) -> Result<ResolvedSymbol> {
                Ok(ResolvedSymbol::from_cafef_vn_ticker(
                    &symbol.exchange,
                    &symbol.symbol,
                    symbol.symbol == "VNINDEX",
                ))
            }

            async fn fetch_history(
                &self,
                _series: &SeriesKey,
                _num_bars: usize,
                _from_ms: Option<i64>,
            ) -> Result<HistoryFetchOutput> {
                Err(DataError::Offline("unused".to_owned()))
            }

            async fn fetch_history_batch(
                &self,
                symbols: &[SymbolKey],
                _interval: Interval,
                adjustment: Adjustment,
                num_bars: usize,
            ) -> BatchBarsResult {
                self.calls.lock().unwrap().push((
                    symbols.iter().map(SymbolKey::ticker).collect(),
                    adjustment,
                    num_bars,
                ));
                let successful = symbols
                    .iter()
                    .map(|sk| {
                        let factor = if adjustment == Adjustment::Splits
                            && sk.symbol == self.split_rescale_sym
                        {
                            // 2-for-1 stock split rescales historical Splits bars by 0.5x!
                            0.5
                        } else {
                            1.0
                        };
                        let count = num_bars.min(300) as i64;
                        let bars = (0..count)
                            .map(|i| {
                                let ts = self.target_ts_ms - (count - 1 - i) * 86_400_000;
                                let px = 40_000.0 * factor;
                                OhlcvBar::new(ts, px, px + 200.0, px - 200.0, px, 100_000.0)
                            })
                            .collect();
                        (sk.clone(), bars)
                    })
                    .collect();
                BatchBarsResult {
                    successful,
                    failed: Vec::new(),
                    elapsed_ms: 2,
                }
            }

            async fn subscribe_bars(&self, _key: SeriesKey) -> Result<BarSubscription> {
                Err(DataError::Offline("unused".to_owned()))
            }

            async fn subscribe_quotes(
                &self,
                _symbols: Vec<SymbolKey>,
            ) -> Result<QuoteSubscription> {
                Err(DataError::Offline("unused".to_owned()))
            }

            async fn fetch_vn_scan_activity_preflight(
                &self,
            ) -> Result<Option<VnScanPreflightSnapshot>> {
                Ok(self.snap.lock().unwrap().clone())
            }
        }

        let tmp = tempfile::tempdir().unwrap();
        let store = SqliteMarketStore::open(tmp.path().join("eod_delta_quorum.db")).unwrap();

        let wed_ms = sumi_core::data::days_from_civil(2026, 12, 16) * 86_400_000;
        let tue_ms = wed_ms - 86_400_000;
        let fri_prev_ms = wed_ms - 5 * 86_400_000;
        let post_close_ms = vn_session_close_1505_ict_ms(wed_ms) + 25 * 60_000;

        let mk_hist = |end_ms: i64, n: i64, px: f64| -> Vec<OhlcvBar> {
            (0..n)
                .map(|i| {
                    let ts = end_ms - (n - 1 - i) * 86_400_000;
                    OhlcvBar::new(ts, px, px + 200.0, px - 200.0, px, 100_000.0)
                })
                .collect()
        };

        let vni_sk = SymbolKey::new("HOSE", "VNINDEX").unwrap();
        let fpt_sk = SymbolKey::new("HOSE", "FPT").unwrap(); // Normal 220-bar active stock -> 10-bar delta ONLY
        let ssi_sk = SymbolKey::new("HOSE", "SSI").unwrap(); // 2-for-1 split -> 10-bar delta detects >1e-4 mismatch -> 300-bar full refetch!
        let drm_sk = SymbolKey::new("UPCOM", "DRM").unwrap(); // Dormant for 3 sessions (`scan_ms == fri_prev_ms <= cached_latest_ms`) -> 0 WS calls!
        let lag_sk = SymbolKey::new("UPCOM", "LAG").unwrap(); // Local at fri_prev_ms, traded Tuesday (`scan_ms == tue_ms > fri_prev_ms`) -> MUST NOT skip!

        store
            .bulk_import_series_and_symbols(
                &[
                    (
                        SeriesKey::new(&vni_sk, Interval::D1, Adjustment::Splits),
                        mk_hist(tue_ms, 1_050, 1_260.0),
                        "tradingview".to_owned(),
                    ),
                    (
                        SeriesKey::new(&fpt_sk, Interval::D1, Adjustment::Splits),
                        mk_hist(tue_ms, 220, 40_000.0),
                        "tradingview".to_owned(),
                    ),
                    (
                        SeriesKey::new(&fpt_sk, Interval::D1, Adjustment::Unadjusted),
                        mk_hist(tue_ms, 220, 40_000.0),
                        "tradingview".to_owned(),
                    ),
                    (
                        SeriesKey::new(&ssi_sk, Interval::D1, Adjustment::Splits),
                        mk_hist(tue_ms, 220, 40_000.0),
                        "tradingview".to_owned(),
                    ),
                    (
                        SeriesKey::new(&ssi_sk, Interval::D1, Adjustment::Unadjusted),
                        mk_hist(tue_ms, 220, 40_000.0),
                        "tradingview".to_owned(),
                    ),
                    (
                        SeriesKey::new(&drm_sk, Interval::D1, Adjustment::Splits),
                        mk_hist(fri_prev_ms, 220, 40_000.0),
                        "tradingview".to_owned(),
                    ),
                    (
                        SeriesKey::new(&drm_sk, Interval::D1, Adjustment::Unadjusted),
                        mk_hist(fri_prev_ms, 220, 40_000.0),
                        "tradingview".to_owned(),
                    ),
                    (
                        SeriesKey::new(&lag_sk, Interval::D1, Adjustment::Splits),
                        mk_hist(fri_prev_ms, 220, 40_000.0),
                        "tradingview".to_owned(),
                    ),
                    (
                        SeriesKey::new(&lag_sk, Interval::D1, Adjustment::Unadjusted),
                        mk_hist(fri_prev_ms, 220, 40_000.0),
                        "tradingview".to_owned(),
                    ),
                ],
                &[
                    ResolvedSymbol::from_cafef_vn_ticker("HOSE", "VNINDEX", true),
                    ResolvedSymbol::from_cafef_vn_ticker("HOSE", "FPT", false),
                    ResolvedSymbol::from_cafef_vn_ticker("HOSE", "SSI", false),
                    ResolvedSymbol::from_cafef_vn_ticker("UPCOM", "DRM", false),
                    ResolvedSymbol::from_cafef_vn_ticker("UPCOM", "LAG", false),
                ],
                true,
            )
            .unwrap();
        {
            let c = rusqlite::Connection::open(tmp.path().join("eod_delta_quorum.db")).unwrap();
            c.execute(
                "UPDATE series_meta SET updated_at_ms = ?1",
                rusqlite::params![tue_ms + 9 * 3_600_000],
            )
            .unwrap();
        }

        // Build snapshot with >= 50 active symbols at `wed_ms` so CDN quorum guard passes
        let mut latest_by_symbol = std::collections::HashMap::new();
        for idx in 0..55 {
            latest_by_symbol.insert(
                format!("Q{idx:02}"),
                VnScanPreflightEntry {
                    bar_day_utc_ms: Some(wed_ms),
                    volume: Some(150_000.0),
                },
            );
        }
        latest_by_symbol.insert(
            "FPT".to_owned(),
            VnScanPreflightEntry {
                bar_day_utc_ms: Some(wed_ms),
                volume: Some(2_500_000.0),
            },
        );
        latest_by_symbol.insert(
            "SSI".to_owned(),
            VnScanPreflightEntry {
                bar_day_utc_ms: Some(wed_ms),
                volume: Some(5_000_000.0),
            },
        );
        latest_by_symbol.insert(
            "DRM".to_owned(),
            VnScanPreflightEntry {
                bar_day_utc_ms: Some(fri_prev_ms),
                volume: Some(800.0),
            },
        );
        latest_by_symbol.insert(
            "LAG".to_owned(),
            VnScanPreflightEntry {
                bar_day_utc_ms: Some(tue_ms),
                volume: None,
            },
        );

        let provider = Arc::new(DeltaAndQuorumMockProvider {
            calls: Mutex::new(Vec::new()),
            target_ts_ms: wed_ms,
            snap: Mutex::new(Some(VnScanPreflightSnapshot {
                latest_by_symbol,
                is_complete_catalog: true,
            })),
            split_rescale_sym: "SSI",
        });
        let svc =
            MarketDataService::new(Arc::clone(&provider), store.clone(), CachePolicy::default());
        let cfg = EodSyncConfig {
            include_pit_bctc_check: false,
            ..EodSyncConfig::default()
        };

        let _ = run_vn_eod_sync_pipeline_at_ms(&svc, &cfg, post_close_ms, |_| {})
            .await
            .unwrap();
        {
            let calls = provider.calls.lock().unwrap();
            // 1. Multi-session dormant `DRM` (`scan_ms <= cached_latest_ms`) skipped completely (`0` WS calls)
            assert!(
                !calls
                    .iter()
                    .any(|(syms, _, _)| syms.contains(&"UPCOM:DRM".to_owned())),
                "Dormant UPCOM:DRM with scan_ms <= cached_latest_ms must be skipped: {calls:?}"
            );
            // 2. `LAG` (`scan_ms == tue_ms > fri_prev_ms`) MUST NOT be skipped!
            assert!(
                calls
                    .iter()
                    .any(|(syms, _, _)| syms.contains(&"UPCOM:LAG".to_owned())),
                "UPCOM:LAG with scan_ms > cached_latest_ms must be fetched via WS: {calls:?}"
            );
            // 3. `FPT` used ONLY the 10-bar delta fast-path (no 300-bar fallback!)
            assert!(
                calls.iter().any(|(syms, adj, n)| {
                    syms.contains(&"HOSE:FPT".to_owned()) && *adj == Adjustment::Splits && *n == 10
                }),
                "HOSE:FPT must fetch 10-bar delta: {calls:?}"
            );
            assert!(
                !calls.iter().any(|(syms, adj, n)| {
                    syms.contains(&"HOSE:FPT".to_owned()) && *adj == Adjustment::Splits && *n >= 200
                }),
                "HOSE:FPT with matching overlap must NEVER fall back to 300-bar refetch: {calls:?}"
            );
            // 4. `SSI` (`0.5x` split rescaling on `Splits`) detected overlap mismatch > 1e-4 and auto-refetched 300 bars!
            assert!(
                calls.iter().any(|(syms, adj, n)| {
                    syms.contains(&"HOSE:SSI".to_owned()) && *adj == Adjustment::Splits && *n == 300
                }),
                "HOSE:SSI split rescaling must trigger 300-bar full refetch: {calls:?}"
            );
        }

        // 5. Immediate second EOD sync click at `16:10 ICT`: 0 stale equities (`DRM` stayed stamped >= 15:05 ICT!)
        provider.calls.lock().unwrap().clear();
        let rep2 = run_vn_eod_sync_pipeline_at_ms(&svc, &cfg, post_close_ms + 30 * 60_000, |_| {})
            .await
            .unwrap();
        assert_eq!(rep2.splits_synced_symbols, 0);
        assert_eq!(rep2.unadjusted_synced_symbols, 0);

        // 6. Verify Circular-96 seasonal auto-sync helper
        let dec17_ms = sumi_core::data::days_from_civil(2026, 12, 17) * 86_400_000 + 8 * 3_600_000;
        // Empty table -> stale (>14d / None) -> true
        assert!(should_auto_sync_seasonal_pit_bctc(&store, dec17_ms));

        // 7. Intraday-viewed equity (`10:30 ICT` partial bar `38_000.0` at `wed_ms`) MUST be finalized at `15:30 ICT`
        //    via `10`-bar delta (`0` spurious `300`-bar refetch!) and then skipped (`0` WS calls) on repeat click:
        let intraday_1030_ms = wed_ms + 3 * 3_600_000 + 30 * 60_000; // 10:30 ICT (03:30 UTC)
        let mut fpt_intraday_bars = mk_hist(tue_ms, 220, 40_000.0);
        fpt_intraday_bars.push(OhlcvBar::new(
            wed_ms, 38_100.0, 38_500.0, 37_900.0, 38_000.0, 40_000.0,
        ));
        store
            .upsert_bars(
                &SeriesKey::new(&fpt_sk, Interval::D1, Adjustment::Splits),
                &fpt_intraday_bars,
                "tradingview",
                None,
            )
            .unwrap();
        store
            .upsert_bars(
                &SeriesKey::new(&fpt_sk, Interval::D1, Adjustment::Unadjusted),
                &fpt_intraday_bars,
                "tradingview",
                None,
            )
            .unwrap();
        {
            let c = rusqlite::Connection::open(tmp.path().join("eod_delta_quorum.db")).unwrap();
            c.execute(
                "UPDATE series_meta SET updated_at_ms = ?1 WHERE symbol = 'FPT'",
                rusqlite::params![intraday_1030_ms],
            )
            .unwrap();
        }
        svc.invalidate_ram_cache();
        provider.calls.lock().unwrap().clear();
        let rep_fin = run_vn_eod_sync_pipeline_at_ms(&svc, &cfg, post_close_ms, |_| {})
            .await
            .unwrap();
        assert_eq!(rep_fin.splits_synced_symbols, 1);
        assert_eq!(rep_fin.unadjusted_synced_symbols, 1);
        {
            let calls = provider.calls.lock().unwrap();
            assert!(
                calls.iter().any(|(syms, adj, n)| {
                    syms.contains(&"HOSE:FPT".to_owned()) && *adj == Adjustment::Splits && *n == 10
                }),
                "Intraday-viewed HOSE:FPT must refresh via 10-bar delta at 15:30 ICT: {calls:?}"
            );
            assert!(
                !calls.iter().any(|(syms, adj, n)| {
                    syms.contains(&"HOSE:FPT".to_owned()) && *adj == Adjustment::Splits && *n >= 200
                }),
                "Intraday-viewed HOSE:FPT must NOT trigger spurious 300-bar refetch when prior days match: {calls:?}"
            );
        }
        let finalized_fpt_last = store
            .query_bars(
                &SeriesKey::new(&fpt_sk, Interval::D1, Adjustment::Splits),
                crate::types::BarQueryMode::Init,
                2,
            )
            .unwrap()
            .bars
            .last()
            .copied()
            .unwrap();
        assert!(
            (finalized_fpt_last.close - 40_000.0).abs() < 1e-6,
            "Post-close EOD sync must replace 10:30 ICT 38_000 partial close with 40_000 ATC close"
        );
        provider.calls.lock().unwrap().clear();
        let rep_after_fin =
            run_vn_eod_sync_pipeline_at_ms(&svc, &cfg, post_close_ms + 30 * 60_000, |_| {})
                .await
                .unwrap();
        assert_eq!(rep_after_fin.splits_synced_symbols, 0);
        assert_eq!(rep_after_fin.unadjusted_synced_symbols, 0);
    }

    #[tokio::test]
    async fn explicit_scope_priority_mini_sync_heals_mbb_unadjusted_lag_without_scanning_universe()
    {
        let dir = tempfile::tempdir().unwrap();
        let store = SqliteMarketStore::open(dir.path().join("sumi_market.db")).unwrap();

        // Thursday 2026-12-24 00:00 UTC (with Wed 2026-12-23 as prior session)
        let thu_ms = chrono::NaiveDate::from_ymd_opt(2026, 12, 24)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis();
        let wed_ms = thu_ms - 86_400_000;
        let post_close_ms = vn_session_close_1505_ict_ms(thu_ms) + 60_000;

        // Seed 3 symbols in store: MBB (Splits at 24/12, Unadjusted stuck at 23/12 even with post-close stamp!),
        // VNM (both Splits & Unadjusted stuck at 23/12), and SSI (outside explicit list — must NOT be fetched!).
        let mbb = SymbolKey::new("HOSE", "MBB").unwrap();
        let vnm = SymbolKey::new("HOSE", "VNM").unwrap();
        let ssi = SymbolKey::new("HOSE", "SSI").unwrap();

        let mbb_s = SeriesKey::new(&mbb, Interval::D1, Adjustment::Splits);
        let mbb_u = SeriesKey::new(&mbb, Interval::D1, Adjustment::Unadjusted);
        let vnm_s = SeriesKey::new(&vnm, Interval::D1, Adjustment::Splits);
        let vnm_u = SeriesKey::new(&vnm, Interval::D1, Adjustment::Unadjusted);
        let ssi_s = SeriesKey::new(&ssi, Interval::D1, Adjustment::Splits);

        let mut seed_batches = Vec::new();
        let mut seed_syms = Vec::new();
        for (sk, adj_key, ts) in [
            (&mbb, &mbb_s, thu_ms),
            (&mbb, &mbb_u, wed_ms),
            (&vnm, &vnm_s, wed_ms),
            (&vnm, &vnm_u, wed_ms),
            (&ssi, &ssi_s, wed_ms),
        ] {
            seed_syms.push(ResolvedSymbol::from_cafef_vn_ticker(
                &sk.exchange,
                &sk.symbol,
                false,
            ));
            seed_batches.push((
                adj_key.clone(),
                vec![OhlcvBar::new(
                    ts,
                    25_000.0,
                    25_500.0,
                    24_800.0,
                    25_200.0,
                    1_500_000.0,
                )],
                "tradingview".to_owned(),
            ));
        }
        store
            .bulk_import_series_and_symbols(&seed_batches, &seed_syms, true)
            .unwrap();
        let wed_post_close_ms = vn_session_close_1505_ict_ms(wed_ms) + 60_000;
        store
            .stamp_series_meta_checked_at_ms_batch(
                &[vnm_s.clone(), vnm_u.clone(), ssi_s.clone()],
                wed_post_close_ms,
            )
            .unwrap();
        // Even if MBB Unadjusted had a stale post-close checked timestamp on Thursday, `s_meta > u_meta` must still heal it!
        store
            .stamp_series_meta_checked_at_ms_batch(&[mbb_s.clone(), mbb_u.clone()], post_close_ms)
            .unwrap();

        let provider = Arc::new(MockEodProvider {
            calls: Mutex::new(Vec::new()),
            latest_ts_ms: thu_ms,
        });
        let service =
            MarketDataService::new(provider.clone(), store.clone(), CachePolicy::default());

        let rep = run_vn_eod_sync_pipeline_at_ms(
            &service,
            &EodSyncConfig {
                scope: "EXPLICIT".to_owned(),
                explicit_tickers: Some(vec![
                    "HOSE:VNINDEX".to_owned(),
                    "HNX:VN30F1!".to_owned(),
                    "HOSE:MBB".to_owned(),
                    "VNM".to_owned(),
                ]),
                max_symbols: 45,
                num_bars: 200,
                batch_chunk_size: 24,
                include_pit_bctc_check: false,
                sync_pit_bctc_online: false,
                refresh_universe_catalog: false,
            },
            post_close_ms,
            |_| {},
        )
        .await
        .unwrap();

        assert_eq!(rep.candidate_equities, 2);
        assert_eq!(
            rep.splits_synced_symbols, 1,
            "only VNM needed Splits; MBB Splits was already fresh"
        );
        assert_eq!(
            rep.unadjusted_synced_symbols, 2,
            "both MBB and VNM Unadjusted must sync to 24/12"
        );
        assert_eq!(
            store.series_meta(&mbb_u).unwrap().unwrap().latest_ms,
            thu_ms
        );
        assert_eq!(
            store.series_meta(&vnm_s).unwrap().unwrap().latest_ms,
            thu_ms
        );
        assert_eq!(
            store.series_meta(&vnm_u).unwrap().unwrap().latest_ms,
            thu_ms
        );
        assert_eq!(
            store.series_meta(&ssi_s).unwrap().unwrap().latest_ms,
            wed_ms,
            "non-priority SSI must remain untouched during EXPLICIT priority mini-sync"
        );

        // If a live WebSocket tick (`source = "tradingview_live"`) overwrote `VNM` `1D Splits` after 15:05 ICT,
        // post-close `EXPLICIT` sync MUST re-finalize it to authoritative `"tradingview"` EOD!
        store
            .upsert_bars(
                &vnm_s,
                &[OhlcvBar::new(
                    thu_ms,
                    25_000.0,
                    25_600.0,
                    24_800.0,
                    25_400.0,
                    1_550_000.0,
                )],
                "tradingview_live",
                None,
            )
            .unwrap();
        assert_eq!(
            store.series_meta(&vnm_s).unwrap().unwrap().source,
            "tradingview_live"
        );
        let rep_finalize_live = run_vn_eod_sync_pipeline_at_ms(
            &service,
            &EodSyncConfig {
                scope: "EXPLICIT".to_owned(),
                explicit_tickers: Some(vec!["HOSE:VNINDEX".to_owned(), "HOSE:VNM".to_owned()]),
                max_symbols: 45,
                num_bars: 200,
                batch_chunk_size: 24,
                include_pit_bctc_check: false,
                sync_pit_bctc_online: false,
                refresh_universe_catalog: false,
            },
            post_close_ms + 30_000,
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(rep_finalize_live.splits_synced_symbols, 1);
        assert_eq!(
            store.series_meta(&vnm_s).unwrap().unwrap().source,
            "tradingview"
        );
    }
}

#[cfg(test)]
mod wake_resilience_tests {
    use super::*;

    #[test]
    fn transport_chunk_detection_excludes_symbol_not_found() {
        let mk = |msg: &str| crate::types::BatchBarsResult {
            successful: Vec::new(),
            failed: vec![(SymbolKey::new("UPCOM", "BPW").unwrap(), msg.to_owned())],
            elapsed_ms: 0,
        };
        assert!(chunk_is_all_transport_failure(&mk(
            "websocket connection reset"
        )));
        assert!(!chunk_is_all_transport_failure(&mk(
            "symbol not found: UPCOM:BPW"
        )));
        assert_eq!(wake_backoff(0), std::time::Duration::ZERO);
    }

    #[tokio::test]
    async fn finding01_master_clock_short_circuits_post_close_and_forward_backfill_preserves_updated_at()
     {
        use crate::cache_service::{CachePolicy, MarketDataService};
        use crate::provider::{BarSubscription, MarketDataProvider, QuoteSubscription};
        use crate::types::{BatchBarsResult, HistoryFetchOutput, OhlcvBar, SymbolSearchResult};
        use async_trait::async_trait;
        use std::sync::{Arc, Mutex};

        struct CountingProvider {
            calls: Mutex<Vec<Vec<String>>>,
        }

        #[async_trait]
        impl MarketDataProvider for CountingProvider {
            async fn search_symbols(
                &self,
                _q: &str,
                _ex: Option<&str>,
                _lim: usize,
            ) -> Result<Vec<SymbolSearchResult>> {
                Ok(Vec::new())
            }
            async fn resolve_symbol(&self, symbol: &SymbolKey) -> Result<ResolvedSymbol> {
                Ok(ResolvedSymbol::from_cafef_vn_ticker(
                    &symbol.exchange,
                    &symbol.symbol,
                    false,
                ))
            }
            async fn fetch_history(
                &self,
                _key: &SeriesKey,
                _count: usize,
                _from_ms: Option<i64>,
            ) -> Result<HistoryFetchOutput> {
                Err(DataError::Offline("unused".into()))
            }
            async fn fetch_history_batch(
                &self,
                symbols: &[SymbolKey],
                _interval: Interval,
                _adjustment: Adjustment,
                _num_bars: usize,
            ) -> BatchBarsResult {
                self.calls
                    .lock()
                    .unwrap()
                    .push(symbols.iter().map(SymbolKey::ticker).collect());
                BatchBarsResult {
                    successful: Vec::new(),
                    failed: Vec::new(),
                    elapsed_ms: 0,
                }
            }
            async fn subscribe_bars(&self, _key: SeriesKey) -> Result<BarSubscription> {
                Err(DataError::Offline("unused".into()))
            }
            async fn subscribe_quotes(
                &self,
                _symbols: Vec<SymbolKey>,
            ) -> Result<QuoteSubscription> {
                Err(DataError::Offline("unused".into()))
            }
        }

        let tmp = tempfile::tempdir().unwrap();
        let store = SqliteMarketStore::open(tmp.path().join("finding01.db")).unwrap();

        let wed_ms = sumi_core::data::days_from_civil(2026, 12, 16) * 86_400_000;
        let close_1505_ms = vn_session_close_1505_ict_ms(wed_ms);
        let post_close_ms = close_1505_ms + 30 * 60_000;

        // 1. Seed all 5 master indices finalized at `wed_ms` + `updated_at_ms >= close_1505_ms`
        let mut batches = Vec::new();
        let mut syms = Vec::new();
        for (ex, sym) in [
            ("HOSE", "VNINDEX"),
            ("HOSE", "VN30"),
            ("HNX", "HNXINDEX"),
            ("UPCOM", "UPCOMINDEX"),
            ("HNX", "VN30F1!"),
        ] {
            let sk = SymbolKey::new(ex, sym).unwrap();
            syms.push(ResolvedSymbol::from_cafef_vn_ticker(ex, sym, true));
            let bar = vec![OhlcvBar::new(
                wed_ms,
                1200.0,
                1210.0,
                1190.0,
                1205.0,
                1_000_000.0,
            )];
            batches.push((
                SeriesKey::new(&sk, Interval::D1, Adjustment::Splits),
                bar.clone(),
                "tradingview".to_owned(),
            ));
            if sym == "VN30F1!" {
                batches.push((
                    SeriesKey::new(&sk, Interval::D1, Adjustment::Unadjusted),
                    bar,
                    "tradingview".to_owned(),
                ));
            }
        }
        store
            .bulk_import_series_and_symbols(&batches, &syms, true)
            .unwrap();
        let all_keys: Vec<SeriesKey> = batches.iter().map(|(k, _, _)| k.clone()).collect();
        store
            .stamp_series_meta_checked_at_ms_batch(&all_keys, post_close_ms)
            .unwrap();

        let provider = Arc::new(CountingProvider {
            calls: Mutex::new(Vec::new()),
        });
        let svc =
            MarketDataService::new(Arc::clone(&provider), store.clone(), CachePolicy::default());
        let rep = run_vn_eod_sync_pipeline_at_ms(
            &svc,
            &EodSyncConfig {
                include_pit_bctc_check: false,
                ..EodSyncConfig::default()
            },
            post_close_ms + 60_000,
            |_| {},
        )
        .await
        .unwrap();
        assert!(rep.master_clock_synced);
        assert!(
            provider.calls.lock().unwrap().is_empty(),
            "Post-close finalized master_clock must short-circuit with 0 WS calls!"
        );

        // 2. Forward backfill with older bars MUST preserve `updated_at_ms` when `latest_ms` does not advance
        let fpt_sk = SymbolKey::new("HOSE", "FPT").unwrap();
        let fpt_key = SeriesKey::new(&fpt_sk, Interval::D1, Adjustment::Splits);
        let tue_ms = wed_ms - 86_400_000;
        let mon_ms = wed_ms - 2 * 86_400_000;
        store
            .bulk_import_series_and_symbols(
                &[(
                    fpt_key.clone(),
                    vec![OhlcvBar::new(
                        tue_ms,
                        90_000.0,
                        91_000.0,
                        89_000.0,
                        90_500.0,
                        1_000_000.0,
                    )],
                    "cafef_adjusted".to_owned(),
                )],
                &[ResolvedSymbol::from_cafef_vn_ticker("HOSE", "FPT", false)],
                false,
            )
            .unwrap();
        let m_before = store.series_meta(&fpt_key).unwrap().unwrap();
        assert_eq!(m_before.updated_at_ms, tue_ms);
        store
            .upsert_bars_forward_backfill_with_splice_info(
                &fpt_key,
                &[OhlcvBar::new(
                    mon_ms, 89_000.0, 90_000.0, 88_000.0, 89_500.0, 900_000.0,
                )],
                "tradingview",
                Some(true),
            )
            .unwrap();
        let m_after = store.series_meta(&fpt_key).unwrap().unwrap();
        assert_eq!(
            m_after.updated_at_ms, tue_ms,
            "Forward backfill with older-only bars must preserve updated_at_ms"
        );
        // Empty forward backfill setting reached_start must also preserve updated_at_ms
        store
            .upsert_bars_forward_backfill_with_splice_info(&fpt_key, &[], "tradingview", Some(true))
            .unwrap();
        assert_eq!(
            store.series_meta(&fpt_key).unwrap().unwrap().updated_at_ms,
            tue_ms
        );
    }

    #[test]
    fn vn_eod_finalization_cutoff_matches_1510_ict_session_clock() {
        let day_utc_ms = sumi_core::data::days_from_civil(2026, 12, 24) * 86_400_000;
        let cutoff_ms = vn_session_close_1505_ict_ms(day_utc_ms);
        assert_eq!(
            cutoff_ms - day_utc_ms,
            (8 * 3_600 + 10 * 60) * 1_000,
            "EOD finalization cutoff must be 15:10:00 ICT (08:10:00 UTC) to match VnSessionClock 1:1"
        );
    }
}
