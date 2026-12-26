//! Wave 3 Quantitative Analytics, Volume Structure, Market Breadth/RRG, Trade Planner,
//! Synthetic DOM Ladder, Journal Analytics, and Replay Session Debrief Tauri Commands.
//!
//! Unlocks the complete `sumi-core` engine suite (`vwap`, `volume_profile`, `market_profile`,
//! `patterns`, `breadth`, `planner`, `ledger`, `ladder`, `coaching`) for the React UI.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};
use sumi_core::backtest::PitFundamentalObs;
use sumi_core::data::Timeframe;
use sumi_core::fox_dna::{apply_live_cand_q_gates_to_diagnosis, infer_live_equity_money_tier};
use sumi_core::indicators::{
    CandlestickPatternKind, MarketProfileConfig, VolumeProfileConfig, compute_anchored_vwap,
    compute_atr, compute_candlestick_patterns_and_scores, compute_session_market_profiles,
    compute_volume_profile,
};
use sumi_core::journal::{
    ChecklistState, JournalAnalytics, JournalEntry, JournalEntrySource, JournalEntryStatus,
    MistakeTag, NukidaEntryTriggerKind, NukidaFactorAuditRecord, NukidaQuarantineStatsReport,
    SetupTag, TradeJournalStore, TradePlanInput, TrancheOrderTicket, VnPriceUnit,
    add_vn_trading_days, compute_nukida_quarantined_journal_stats, compute_qmv_tranche_tickets,
    compute_trade_plan,
};
use sumi_core::model::Candle;
use sumi_core::scanner::breadth::{
    BreadthFeedInput, MarketBreadthSnapshot, RrgQuadrant, compute_market_breadth_and_rrg,
};
use sumi_core::scanner::{
    MarketExposureCeiling, NineBallRotationReport, PitUniverseFeedInput, QmvMarketBreadthBbReport,
    QmvMoneyTier, QmvSector, QmvSectorGroup, QmvUniverseSymbolFeed,
    compute_qmv_topdown_radar_with_vnindex, lookup_qmv_profile, resolve_live_pit_dt1_dt2_tiers,
};
use sumi_core::trading::{
    DomLadderConfig, DomLadderSnapshot, OrderStatus, PositionSide, PracticeDecisionLog,
    SessionDebriefReport, compute_causal_dom_ladder,
};
use sumi_data::{Adjustment, BarQueryMode, Interval, OhlcvBar, SeriesKey, SymbolKey};
use tauri::State;

use crate::commands::broker::{ensure_broker_synced, infer_venue_for_ticker};
use crate::error::{DesktopError, DesktopResult};
use crate::state::AppState;

// ============================================================================
// 1. Market Breadth, 4-Quadrant RRG & 11-Sector QMV Heatmap
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SectorHeatmapTileDto {
    pub ticker: String,
    pub symbol: String,
    pub sector_code: String,
    pub sector_label: String,
    pub last_close: f64,
    pub change_pct: f64,
    pub traded_value: f64,
    pub buy_flow_ratio_pct: f64,
    pub rs_ratio: f64,
    pub rs_momentum: f64,
    pub quadrant: RrgQuadrant,
    pub in_qmv30: bool,
    pub in_qmv60: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SectorHeatmapGroupDto {
    pub sector_code: String,
    pub sector_label: String,
    pub sector_group_label: String,
    pub stock_count: usize,
    pub advancers: usize,
    pub decliners: usize,
    pub unchanged: usize,
    pub avg_change_pct: f64,
    pub weighted_change_pct: f64,
    pub total_traded_value: f64,
    pub avg_buy_flow_pct: f64,
    pub stocks: Vec<SectorHeatmapTileDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketBreadthRrgResponse {
    pub scope: String,
    pub as_of_date: Option<String>,
    pub replay_locked: bool,
    pub snapshot: MarketBreadthSnapshot,
    pub sectors: Vec<SectorHeatmapGroupDto>,
    pub market_breadth_bb: Option<QmvMarketBreadthBbReport>,
    pub nine_ball_rotation: Option<NineBallRotationReport>,
    pub elapsed_ms: u64,
}

fn sector_group_for(sec: QmvSector) -> QmvSectorGroup {
    match sec {
        QmvSector::Banking
        | QmvSector::Brokerage
        | QmvSector::RealEstate
        | QmvSector::ConstructionSteel => QmvSectorGroup::Group1FinancialLeverage,
        QmvSector::UtilitiesDefensive => QmvSectorGroup::Group3Defensive,
        QmvSector::MarketIndex => QmvSectorGroup::MarketIndex,
        _ => QmvSectorGroup::Group2OperatingCycle,
    }
}

fn resolve_replay_frontier_close_secs(interval: Interval, open_ts: i64) -> i64 {
    if interval.is_intraday() {
        let span_secs = interval
            .to_core_timeframe()
            .map_or(60_i64, |tf| tf.seconds().max(1))
            .saturating_sub(1);
        open_ts.saturating_add(span_secs)
    } else if interval == Interval::W1 {
        (open_ts.div_euclid(86_400) + 7)
            .saturating_mul(86_400)
            .saturating_sub(1)
    } else if interval == Interval::MN1 {
        chrono::DateTime::from_timestamp(open_ts, 0)
            .and_then(|dt| {
                let (ny, nm) = if dt.month() == 12 {
                    (dt.year() + 1, 1)
                } else {
                    (dt.year(), dt.month() + 1)
                };
                NaiveDate::from_ymd_opt(ny, nm, 1)
            })
            .and_then(|next_m1| next_m1.and_hms_opt(0, 0, 0))
            .map(|ndt| ndt.and_utc().timestamp().saturating_sub(1))
            .unwrap_or_else(|| {
                (open_ts.div_euclid(86_400) + 30)
                    .saturating_mul(86_400)
                    .saturating_sub(1)
            })
    } else {
        (open_ts.div_euclid(86_400) + 1)
            .saturating_mul(86_400)
            .saturating_sub(1)
    }
}

/// Evaluates causal Market Breadth, 4-Quadrant RRG (vs `HOSE:VNINDEX`), and 11-Sector QMV Heatmap.
/// Strictly honors active Bar Replay cutoff OR Yumeko PIT `as_of_date` (`DEF-001` zero future leak).
#[tauri::command]
pub async fn get_market_breadth_and_rrg(
    state: State<'_, AppState>,
    as_of_date: Option<String>,
    scope: Option<String>,
) -> DesktopResult<MarketBreadthRrgResponse> {
    let started = std::time::Instant::now();
    let scope_upper = scope
        .as_deref()
        .map(|s| s.trim().to_ascii_uppercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "ALL_VN".to_owned());

    // Resolve causal cutoff in seconds: active Replay cutoff + PIT `as_of_date` (`min` when both exist).
    let replay_cutoff_secs: Option<i64> = {
        let rg = state.replay.lock().await;
        rg.as_ref().and_then(|rt| {
            rt.controller
                .is_active()
                .then(|| {
                    rt.controller
                        .cutoff_timestamp(&rt.base_candles)
                        .map(|open_ts| resolve_replay_frontier_close_secs(rt.interval, open_ts))
                })
                .flatten()
        })
    };
    let replay_locked = replay_cutoff_secs.is_some();

    let pit_cutoff_secs = as_of_date
        .as_deref()
        .and_then(|s| NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok())
        .and_then(|d| d.and_hms_opt(23, 59, 59))
        .map(|dt| dt.and_utc().timestamp());
    let effective_cutoff_secs = match (replay_cutoff_secs, pit_cutoff_secs) {
        (Some(r), Some(p)) => Some(r.min(p)),
        (r, p) => r.or(p),
    };

    let store = state.market_store.clone();
    let tier_cache = Arc::clone(&state.pit_tier_cache);
    let scope_clone = scope_upper.clone();
    let as_of_clone = as_of_date.clone();

    tokio::task::spawn_blocking(move || {
        compute_market_breadth_rrg_inner(
            &store,
            &tier_cache,
            scope_clone,
            as_of_clone,
            effective_cutoff_secs,
            replay_locked,
            started,
        )
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[derive(Clone)]
struct RrgOwnedFeed {
    ticker: String,
    symbol: String,
    exchange: String,
    sector_group: QmvSectorGroup,
    money_tier: QmvMoneyTier,
    raw_px: Option<f64>,
    candles: Vec<Candle>,
}

struct CachedRrgUniverseBase {
    bench_candles: Vec<Candle>,
    owned_all: Vec<RrgOwnedFeed>,
    market_breadth_bb: QmvMarketBreadthBbReport,
    nine_ball_rotation: NineBallRotationReport,
}

type RrgUniverseCacheKey = (String, String, Option<i64>);
type RrgUniverseCacheMap =
    std::collections::HashMap<RrgUniverseCacheKey, std::sync::Arc<CachedRrgUniverseBase>>;
type RrgResponseCacheKey = (String, String, Option<i64>, String);
type RrgResponseCacheMap = std::collections::HashMap<RrgResponseCacheKey, MarketBreadthRrgResponse>;

fn rrg_universe_base_cache() -> &'static std::sync::Mutex<RrgUniverseCacheMap> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<RrgUniverseCacheMap>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn rrg_response_cache() -> &'static std::sync::Mutex<RrgResponseCacheMap> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<RrgResponseCacheMap>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// Single-flight mutex coalescing cold `CachedRrgUniverseBase` builds between background
/// `prewarm_rrg_cache_readonly` (`+2.2s`) and concurrent `get_market_breadth_and_rrg` UI tab opens.
fn rrg_cold_build_single_flight_lock() -> &'static std::sync::Mutex<()> {
    static LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| std::sync::Mutex::new(()))
}

static LAST_SEEN_RRG_CACHE_EPOCH: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

fn sync_rrg_caches_to_current_epoch() {
    let cur = crate::state::current_rrg_cache_epoch();
    let prev = LAST_SEEN_RRG_CACHE_EPOCH.swap(cur, std::sync::atomic::Ordering::SeqCst);
    if prev != cur {
        if let Ok(mut guard) = rrg_universe_base_cache().lock() {
            guard.clear();
        }
        if let Ok(mut guard) = rrg_response_cache().lock() {
            guard.clear();
        }
    }
}

/// Invalidates in-RAM RRG universe base and per-scope response caches whenever `1D` market
/// candles are updated (`sync_universe_eod`, `refresh_priority_symbols_eod_cmd`, `import_cafef_dir`).
pub fn invalidate_rrg_caches() {
    let cur = crate::state::bump_rrg_cache_epoch();
    LAST_SEEN_RRG_CACHE_EPOCH.store(cur, std::sync::atomic::Ordering::SeqCst);
    if let Ok(mut guard) = rrg_universe_base_cache().lock() {
        guard.clear();
    }
    if let Ok(mut guard) = rrg_response_cache().lock() {
        guard.clear();
    }
}

/// Strictly Read-Only (`0` network calls, `0-byte` SQLite writes) background RRG & Sector Breadth
/// pre-warm launched `2.2s` after app startup so opening `Bản Đồ Ngành RRG` (`PIT_DT1_DT2` & `ALL_VN`)
/// resolves instantaneously in `< 50ms`. Skips immediately if Replay / Blind Dojo is active.
pub async fn prewarm_rrg_cache_readonly(app_handle: tauri::AppHandle) {
    use tauri::Manager;
    let Some(state) = app_handle.try_state::<AppState>() else {
        return;
    };
    let replay_or_blind = {
        let rg = state.replay.lock().await;
        rg.as_ref().is_some_and(|rt| rt.controller.is_active())
    } || std::env::var("SUMI_BLIND_LOCK")
        .ok()
        .is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes"));
    if replay_or_blind {
        return;
    }

    let store = state.market_store.clone();
    let tier_cache = Arc::clone(&state.pit_tier_cache);
    let _ = tokio::task::spawn_blocking(move || {
        let has_seeded_universe = store
            .stats()
            .map(|s| s.total_symbols >= 20)
            .unwrap_or(false);
        if !has_seeded_universe {
            return;
        }
        for scope in ["PIT_DT1_DT2", "ALL_VN"] {
            let t0 = std::time::Instant::now();
            let _ = compute_market_breadth_rrg_inner(
                &store,
                &tier_cache,
                scope.to_owned(),
                None,
                None,
                false,
                t0,
            );
        }
    })
    .await;
}

fn compute_market_breadth_rrg_inner(
    store: &sumi_data::SqliteMarketStore,
    tier_cache: &sumi_data::PitUniverseTierCache,
    scope_clone: String,
    as_of_clone: Option<String>,
    effective_cutoff_secs: Option<i64>,
    replay_locked: bool,
    started: std::time::Instant,
) -> DesktopResult<MarketBreadthRrgResponse> {
    // Snap any mid-day intraday frontier (`Day D < 23:59:59Z`) down to the latest completed `1D`
    // EOD frontier (`Day D-1 23:59:59Z`) so `query_bars`, `load_vn_unadjusted_close_map`,
    // `PitUniverseTierCache`, `compute_qmv_topdown_radar_with_vnindex` (`causal_slice`), and
    // `compute_market_breadth_and_rrg` (`causal_closed_prefix_len`) all evaluate the exact same
    // completed daily session without leaking Day D's end-of-day close during morning Replay (`DEF-001`).
    let d1_eod_cutoff_secs = effective_cutoff_secs.map(|fc| {
        let completed_days = fc.saturating_add(1).div_euclid(86_400) - 1;
        completed_days.saturating_mul(86_400).saturating_add(86_399)
    });
    let cutoff_ms_opt = d1_eod_cutoff_secs.map(|s| s.saturating_mul(1_000));
    sync_rrg_caches_to_current_epoch();
    let can_cache = store.path().is_file();
    let d1_wm = if can_cache {
        sumi_cli::agent_tools::compute_d1_candles_watermark(store, cutoff_ms_opt)
    } else {
        store
            .d1_candles_watermark_as_of(cutoff_ms_opt)
            .unwrap_or_default()
    };
    let db_path_str = store.path().display().to_string();
    let resp_key = (
        db_path_str.clone(),
        d1_wm.clone(),
        d1_eod_cutoff_secs,
        scope_clone.clone(),
    );
    if can_cache
        && let Ok(guard) = rrg_response_cache().lock()
        && let Some(hit) = guard.get(&resp_key)
    {
        let mut resp = hit.clone();
        resp.as_of_date = as_of_clone;
        resp.replay_locked = replay_locked;
        resp.elapsed_ms = started.elapsed().as_millis() as u64;
        return Ok(resp);
    }

    let base_key = (db_path_str, d1_wm.clone(), d1_eod_cutoff_secs);
    let cached_base_opt = if can_cache {
        rrg_universe_base_cache()
            .lock()
            .ok()
            .and_then(|g| g.get(&base_key).cloned())
    } else {
        None
    };

    let base_arc = if let Some(hit) = cached_base_opt {
        hit
    } else {
        let _single_flight = rrg_cold_build_single_flight_lock()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        sync_rrg_caches_to_current_epoch();
        if can_cache
            && let Ok(guard) = rrg_response_cache().lock()
            && let Some(hit) = guard.get(&resp_key)
        {
            let mut resp = hit.clone();
            resp.as_of_date = as_of_clone;
            resp.replay_locked = replay_locked;
            resp.elapsed_ms = started.elapsed().as_millis() as u64;
            return Ok(resp);
        }
        if can_cache
            && let Ok(guard) = rrg_universe_base_cache().lock()
            && let Some(hit) = guard.get(&base_key).cloned()
        {
            hit
        } else {
            let bar_query_mode =
                cutoff_ms_opt.map_or(BarQueryMode::Init, |cut| BarQueryMode::Forward {
                    before_ms: cut.saturating_add(1),
                });
            let wm_latest_ms = d1_wm
                .split(':')
                .next()
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(0);
            let anchor_ms = match (cutoff_ms_opt, (wm_latest_ms > 0).then_some(wm_latest_ms)) {
                (Some(c), Some(w)) => c.min(w),
                (Some(c), None) => c,
                (None, Some(w)) => w,
                (None, None) => 0,
            };
            // `560` calendar days (`~380` VN trading sessions) covers `320` benchmark bars and `220` equity bars.
            let min_batch_ts_ms = if anchor_ms > 0 {
                anchor_ms.saturating_sub(560 * 86_400_000)
            } else {
                0
            };
            let mut d1_splits_batch =
                store.load_vn_d1_recent_bars_batch(min_batch_ts_ms, cutoff_ms_opt)?;

            let bench_sym = SymbolKey::new("HOSE", "VNINDEX")?;
            let bench_bars = match d1_splits_batch.remove("HOSE:VNINDEX") {
                Some(b) if b.len() >= 320 || min_batch_ts_ms == 0 => b,
                Some(b)
                    if store
                        .series_meta(&SeriesKey::new(
                            &bench_sym,
                            Interval::D1,
                            Adjustment::Splits,
                        ))
                        .ok()
                        .flatten()
                        .is_some_and(|m| m.earliest_ms >= min_batch_ts_ms) =>
                {
                    b
                }
                _ => store
                    .query_bars_readonly(
                        &SeriesKey::new(&bench_sym, Interval::D1, Adjustment::Splits),
                        bar_query_mode,
                        320,
                    )
                    .map(|p| p.bars)
                    .unwrap_or_default(),
            };
            let bench_slice = if bench_bars.len() > 320 {
                &bench_bars[bench_bars.len() - 320..]
            } else {
                bench_bars.as_slice()
            };
            let bench_candles: Vec<Candle> = bench_slice
                .iter()
                .map(|b| b.to_core_candle(Interval::D1))
                .collect();

            // Load full 3-exchange VN universe (`ex_filter = None`) once over the single-connection
            // batch map so `ALL_VN`, `HOSE`, `HNX`, `UPCOM`, `PIT_DT1_DT2`, and `QMV30/60` all share
            // a single `CachedRrgUniverseBase` (`6–8s -> < 150ms` cold, `< 15ms` warm).
            let symbols = store.search_local_symbols("", None, 2_500)?;
            let unadj_map = store
                .load_vn_unadjusted_close_map(cutoff_ms_opt)
                .unwrap_or_default();

            let mut owned_all = Vec::with_capacity(symbols.len().min(1_800));
            for s in symbols {
                if !matches!(s.exchange.as_str(), "HOSE" | "HNX" | "UPCOM")
                    || s.market_type == "index"
                    || s.symbol.ends_with("F1!")
                    || s.symbol.starts_with("VN30F")
                    || sumi_data::cafef_importer::is_vn_covered_warrant_ticker(&s.symbol)
                    || sumi_data::cafef_importer::is_vn_etf_or_fund_ticker(&s.symbol)
                {
                    continue;
                }
                let Ok(key) = SymbolKey::parse(&s.ticker) else {
                    continue;
                };
                let tk_key = key.ticker();
                let raw_bars = match d1_splits_batch.remove(&tk_key) {
                    Some(b) if b.len() >= 220 || min_batch_ts_ms == 0 => b,
                    Some(b)
                        if store
                            .series_meta(&SeriesKey::new(&key, Interval::D1, Adjustment::Splits))
                            .ok()
                            .flatten()
                            .is_some_and(|m| m.earliest_ms >= min_batch_ts_ms) =>
                    {
                        b
                    }
                    _ => match store.query_bars_readonly(
                        &SeriesKey::new(&key, Interval::D1, Adjustment::Splits),
                        bar_query_mode,
                        220,
                    ) {
                        Ok(p) => p.bars,
                        Err(_) => continue,
                    },
                };
                let bar_slice = if raw_bars.len() > 220 {
                    &raw_bars[raw_bars.len() - 220..]
                } else {
                    raw_bars.as_slice()
                };
                if bar_slice.len() < 30 {
                    continue;
                }
                let sym_up = s.symbol.to_ascii_uppercase();
                let prof = lookup_qmv_profile(&sym_up);
                let (sg, _) = tier_cache.resolve_symbol_sector(Some(store), &sym_up, None);
                let mut mt = prof.map_or(QmvMoneyTier::Dt3, |p| p.money_tier);
                let raw_px = unadj_map
                    .get(&s.ticker)
                    .or_else(|| unadj_map.get(&sym_up))
                    .copied();
                if raw_px.is_some_and(|p| p > 0.0 && p < 10_000.0)
                    && matches!(mt, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2)
                {
                    mt = QmvMoneyTier::Dt3;
                }
                let candles: Vec<Candle> = bar_slice
                    .iter()
                    .map(|b| b.to_core_candle(Interval::D1))
                    .collect();
                owned_all.push(RrgOwnedFeed {
                    ticker: s.ticker,
                    symbol: s.symbol,
                    exchange: s.exchange,
                    sector_group: sg,
                    money_tier: mt,
                    raw_px,
                    candles,
                });
            }

            if owned_all.len() >= 100 {
                let raw_anchors: Vec<Vec<Candle>> = owned_all
                    .iter()
                    .map(|f| match (f.raw_px, f.candles.last()) {
                        (Some(rpx), Some(last_c)) if rpx > 0.0 => vec![Candle {
                            open: rpx,
                            high: rpx,
                            low: rpx,
                            close: rpx,
                            ..last_c.clone()
                        }],
                        _ => Vec::new(),
                    })
                    .collect();
                let pit_inputs: Vec<PitUniverseFeedInput<'_>> = owned_all
                    .iter()
                    .zip(raw_anchors.iter())
                    .map(|(f, ra)| PitUniverseFeedInput {
                        symbol: &f.symbol,
                        adjusted_candles: &f.candles,
                        raw_unadjusted_candles: (!ra.is_empty()).then_some(ra.as_slice()),
                    })
                    .collect();
                let dyn_tiers_cached = tier_cache.resolve_live_tiers_at(store, d1_eod_cutoff_secs);
                let dyn_tiers_owned = if dyn_tiers_cached.is_none() {
                    Some(resolve_live_pit_dt1_dt2_tiers(
                        &pit_inputs,
                        d1_eod_cutoff_secs,
                    ))
                } else {
                    None
                };
                let dyn_tiers_ref = dyn_tiers_cached
                    .as_deref()
                    .or(dyn_tiers_owned.as_ref())
                    .unwrap();
                for f in &mut owned_all {
                    if let Some(&(t, _)) = dyn_tiers_ref.get(&f.symbol.to_ascii_uppercase()) {
                        f.money_tier = t;
                    }
                    if f.raw_px.is_some_and(|p| p > 0.0 && p < 10_000.0)
                        && matches!(f.money_tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2)
                    {
                        f.money_tier = QmvMoneyTier::Dt3;
                    }
                }
            }

            let radar_feeds: Vec<QmvUniverseSymbolFeed<'_>> = owned_all
                .iter()
                .map(|f| QmvUniverseSymbolFeed {
                    symbol: &f.symbol,
                    sector_group: f.sector_group,
                    money_tier: f.money_tier,
                    candles: &f.candles,
                    raw_unadjusted_close: f.raw_px,
                })
                .collect();
            let (market_breadth_bb, nine_ball_rotation) = compute_qmv_topdown_radar_with_vnindex(
                &radar_feeds,
                (!bench_candles.is_empty()).then_some(bench_candles.as_slice()),
                d1_eod_cutoff_secs,
            );
            drop(radar_feeds);

            let arc = std::sync::Arc::new(CachedRrgUniverseBase {
                bench_candles,
                owned_all,
                market_breadth_bb,
                nine_ball_rotation,
            });
            if can_cache && let Ok(mut guard) = rrg_universe_base_cache().lock() {
                if guard.len() >= 8 {
                    guard.clear();
                }
                guard.insert(base_key, std::sync::Arc::clone(&arc));
            }
            arc
        }
    };

    let owned: Vec<&RrgOwnedFeed> = base_arc
        .owned_all
        .iter()
        .filter(|f| {
            let prof = lookup_qmv_profile(&f.symbol);
            match scope_clone.as_str() {
                "HOSE" | "HNX" | "UPCOM" => f.exchange.eq_ignore_ascii_case(&scope_clone),
                "PIT_DT1_DT2" => matches!(f.money_tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2),
                "PIT_DT1" | "DT1" => f.money_tier == QmvMoneyTier::Dt1,
                "DT2" => f.money_tier == QmvMoneyTier::Dt2,
                "DT3" => f.money_tier == QmvMoneyTier::Dt3,
                "QMV30" => prof.is_some_and(|p| p.in_qmv30),
                "QMV60" => prof.is_some_and(|p| p.in_qmv60),
                _ => true,
            }
        })
        .collect();

    let feeds: Vec<BreadthFeedInput<'_>> = owned
        .iter()
        .map(|f| BreadthFeedInput {
            instrument_id: &f.ticker,
            symbol: &f.symbol,
            preset_label: &f.exchange,
            timeframe: Timeframe::D1,
            candles: &f.candles,
            exclude_incomplete_tail: false,
        })
        .collect();

    let snapshot = compute_market_breadth_and_rrg(
        &feeds,
        &base_arc.bench_candles,
        Timeframe::D1,
        "VNINDEX",
        d1_eod_cutoff_secs,
    );

    // Aggregate 11 QMV Sectors Heatmap from causal breadth rotations using dynamic ICB L2–L4 taxonomy
    let mut by_sector: BTreeMap<String, (QmvSector, Vec<SectorHeatmapTileDto>)> = BTreeMap::new();
    for rot in &snapshot.rotations {
        let prof = lookup_qmv_profile(&rot.symbol);
        let (_, sec) = tier_cache.resolve_symbol_sector(Some(store), &rot.symbol, None);
        let code = sec.code().to_owned();
        let tile = SectorHeatmapTileDto {
            ticker: rot.instrument_id.clone(),
            symbol: rot.symbol.clone(),
            sector_code: code.clone(),
            sector_label: sec.label_vi().to_owned(),
            last_close: rot.last_close,
            change_pct: rot.return_1bar_pct,
            traded_value: rot.traded_value,
            buy_flow_ratio_pct: rot.buy_flow_ratio_pct,
            rs_ratio: rot.rs_ratio,
            rs_momentum: rot.rs_momentum,
            quadrant: rot.quadrant,
            in_qmv30: prof.is_some_and(|p| p.in_qmv30),
            in_qmv60: prof.is_some_and(|p| p.in_qmv60),
        };
        by_sector
            .entry(code)
            .or_insert_with(|| (sec, Vec::new()))
            .1
            .push(tile);
    }

    let mut sectors: Vec<SectorHeatmapGroupDto> = by_sector
        .into_iter()
        .map(|(code, (sec, mut tiles))| {
            tiles.sort_by(|a, b| {
                b.traded_value
                    .partial_cmp(&a.traded_value)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let stock_count = tiles.len();
            let advancers = tiles.iter().filter(|t| t.change_pct > 0.05).count();
            let decliners = tiles.iter().filter(|t| t.change_pct < -0.05).count();
            let unchanged = stock_count.saturating_sub(advancers + decliners);
            let total_val: f64 = tiles.iter().map(|t| t.traded_value.max(0.0)).sum();
            let avg_change = if stock_count > 0 {
                tiles.iter().map(|t| t.change_pct).sum::<f64>() / stock_count as f64
            } else {
                0.0
            };
            let weighted_change = if total_val > 1.0 {
                tiles
                    .iter()
                    .map(|t| t.change_pct * t.traded_value.max(0.0))
                    .sum::<f64>()
                    / total_val
            } else {
                avg_change
            };
            let avg_flow = if stock_count > 0 {
                tiles.iter().map(|t| t.buy_flow_ratio_pct).sum::<f64>() / stock_count as f64
            } else {
                50.0
            };
            SectorHeatmapGroupDto {
                sector_code: code,
                sector_label: sec.label_vi().to_owned(),
                sector_group_label: sector_group_for(sec).label_vi().to_owned(),
                stock_count,
                advancers,
                decliners,
                unchanged,
                avg_change_pct: avg_change,
                weighted_change_pct: weighted_change,
                total_traded_value: total_val,
                avg_buy_flow_pct: avg_flow,
                stocks: tiles,
            }
        })
        .collect();

    sectors.sort_by(|a, b| {
        b.total_traded_value
            .partial_cmp(&a.total_traded_value)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let response = MarketBreadthRrgResponse {
        scope: scope_clone,
        as_of_date: as_of_clone,
        replay_locked,
        snapshot,
        sectors,
        market_breadth_bb: Some(base_arc.market_breadth_bb.clone()),
        nine_ball_rotation: Some(base_arc.nine_ball_rotation.clone()),
        elapsed_ms: started.elapsed().as_millis() as u64,
    };
    if can_cache && let Ok(mut guard) = rrg_response_cache().lock() {
        if guard.len() >= 16 {
            guard.clear();
        }
        guard.insert(resp_key, response.clone());
    }
    Ok(response)
}

// ============================================================================
// 2. Volume Structure (VRVP/FRVP, TPO Market Profile, AVWAP, 12 Patterns)
// ============================================================================

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VolumeProfileBinDto {
    pub price_low: f64,
    pub price_high: f64,
    pub price_mid: f64,
    pub buy_volume: f64,
    pub sell_volume: f64,
    pub total_volume: f64,
    pub in_value_area: bool,
    pub is_poc: bool,
    pub is_hvn: bool,
    pub is_lvn: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VolumeProfileDto {
    pub range_low: f64,
    pub range_high: f64,
    pub poc_price: f64,
    pub vah_price: f64,
    pub val_price: f64,
    pub total_volume: f64,
    pub total_buy_volume: f64,
    pub total_sell_volume: f64,
    pub net_delta: f64,
    pub uses_tpo_fallback: bool,
    pub bins: Vec<VolumeProfileBinDto>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TpoSessionDto {
    pub start_timestamp_ms: i64,
    pub end_timestamp_ms: i64,
    pub poc_price: f64,
    pub vah_price: f64,
    pub val_price: f64,
    pub ib_high: f64,
    pub ib_low: f64,
    pub is_naked_poc: bool,
    pub naked_poc_end_timestamp_ms: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PatternHitDto {
    pub timestamp_ms: i64,
    pub price: f64,
    pub badge: String,
    pub name: String,
    pub is_bullish: bool,
    pub candle_score: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AvwapPointDto {
    pub timestamp_ms: i64,
    pub vwap: f64,
    pub upper1: f64,
    pub lower1: f64,
    pub upper2: f64,
    pub lower2: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VolumeStructureResponse {
    pub ticker: String,
    pub interval: String,
    pub volume_profile: Option<VolumeProfileDto>,
    pub tpo_sessions: Vec<TpoSessionDto>,
    pub avwap: Vec<AvwapPointDto>,
    pub pattern_hits: Vec<PatternHitDto>,
}

/// Pure computation helper for Volume Profile (`VRVP`/`FRVP`), Session TPO, Anchored VWAP,
/// and 12 Japanese Candlestick Patterns — shared across live tickers, Blind Drill (`"MÃ ẨN #XXXX"`),
/// and synthetic ratio/spread expressions (`W6-03` & `W6-05`).
pub(crate) fn compute_volume_structure_from_bars(
    norm_ticker: String,
    iv: Interval,
    bars: &[OhlcvBar],
    row_count: usize,
    start_timestamp_ms: Option<i64>,
    end_timestamp_ms: Option<i64>,
    anchor_timestamp_ms: Option<i64>,
) -> VolumeStructureResponse {
    let tf = iv.to_core_timeframe().unwrap_or(Timeframe::D1);
    let iv_str = iv.as_str().to_owned();
    let candles: Vec<Candle> = bars.iter().map(|b| b.to_core_candle(iv)).collect();
    if candles.is_empty() {
        return VolumeStructureResponse {
            ticker: norm_ticker,
            interval: iv_str,
            volume_profile: None,
            tpo_sessions: Vec::new(),
            avwap: Vec::new(),
            pattern_hits: Vec::new(),
        };
    }

    let vp_slice: Vec<Candle> = candles
        .iter()
        .filter(|c| {
            let ts_ms = c.timestamp * 1_000;
            start_timestamp_ms.is_none_or(|s| ts_ms >= s)
                && end_timestamp_ms.is_none_or(|e| ts_ms <= e)
        })
        .cloned()
        .collect();
    let vp_input = if vp_slice.is_empty() {
        &candles[..]
    } else {
        &vp_slice[..]
    };

    let volume_profile = compute_volume_profile(
        vp_input,
        VolumeProfileConfig {
            row_count,
            value_area_pct: 0.70,
        },
    )
    .map(|vp| VolumeProfileDto {
        range_low: vp.range_low,
        range_high: vp.range_high,
        poc_price: vp.poc_price,
        vah_price: vp.vah_price,
        val_price: vp.val_price,
        total_volume: vp.total_volume,
        total_buy_volume: vp.total_buy_volume,
        total_sell_volume: vp.total_sell_volume,
        net_delta: vp.net_delta,
        uses_tpo_fallback: vp.uses_tpo_fallback,
        bins: vp
            .bins
            .into_iter()
            .map(|b| VolumeProfileBinDto {
                price_low: b.price_low,
                price_high: b.price_high,
                price_mid: b.price_mid,
                buy_volume: b.buy_volume,
                sell_volume: b.sell_volume,
                total_volume: b.total_volume,
                in_value_area: b.in_value_area,
                is_poc: b.is_poc,
                is_hvn: b.is_hvn,
                is_lvn: b.is_lvn,
            })
            .collect(),
    });

    let tpo_cfg = MarketProfileConfig {
        utc_offset_seconds: 7 * 3_600,
        num_bins: 24,
        max_sessions: 12,
        ..MarketProfileConfig::default()
    };
    let tpo_out = compute_session_market_profiles(&candles, tf, tpo_cfg);
    let tpo_sessions: Vec<TpoSessionDto> = tpo_out
        .profiles
        .into_iter()
        .map(|p| TpoSessionDto {
            start_timestamp_ms: candles[p.start_index.min(candles.len() - 1)].timestamp * 1_000,
            end_timestamp_ms: candles[p.end_index.min(candles.len() - 1)].timestamp * 1_000,
            poc_price: p.poc_price,
            vah_price: p.vah_price,
            val_price: p.val_price,
            ib_high: p.ib_high,
            ib_low: p.ib_low,
            is_naked_poc: p.naked_poc_mitigated_index.is_none(),
            naked_poc_end_timestamp_ms: candles[p.naked_poc_end_index.min(candles.len() - 1)]
                .timestamp
                * 1_000,
        })
        .collect();

    let mut avwap = Vec::new();
    if let Some(anchor_ms) = anchor_timestamp_ms {
        let anchor_sec = anchor_ms / 1_000;
        let anchor_idx = candles
            .iter()
            .position(|c| c.timestamp >= anchor_sec)
            .unwrap_or(candles.len().saturating_sub(1));
        let bands = compute_anchored_vwap(&candles, anchor_idx, 1.0, 2.0);
        for (i, bar) in candles.iter().enumerate().skip(anchor_idx) {
            if let Some(v) = bands.vwap[i] {
                avwap.push(AvwapPointDto {
                    timestamp_ms: bar.timestamp * 1_000,
                    vwap: v,
                    upper1: bands.upper_1[i].unwrap_or(v),
                    lower1: bands.lower_1[i].unwrap_or(v),
                    upper2: bands.upper_2[i].unwrap_or(v),
                    lower2: bands.lower_2[i].unwrap_or(v),
                });
            }
        }
    }

    let atr_14 = compute_atr(&candles, 14);
    let (_geoms, pat_bars) = compute_candlestick_patterns_and_scores(&candles, &atr_14);
    let start_p = candles.len().saturating_sub(120);
    let mut pattern_hits = Vec::new();
    for i in start_p..candles.len() {
        let mask = pat_bars[i].active_mask;
        if mask == 0 {
            continue;
        }
        for kind in CandlestickPatternKind::ALL {
            if (mask & kind.bit()) != 0 {
                pattern_hits.push(PatternHitDto {
                    timestamp_ms: candles[i].timestamp * 1_000,
                    price: if kind.is_bullish() {
                        candles[i].low
                    } else {
                        candles[i].high
                    },
                    badge: kind.short_badge().to_owned(),
                    name: kind.short_snake_name().to_owned(),
                    is_bullish: kind.is_bullish(),
                    candle_score: pat_bars[i].candle_score,
                });
            }
        }
    }

    VolumeStructureResponse {
        ticker: norm_ticker,
        interval: iv_str,
        volume_profile,
        tpo_sessions,
        avwap,
        pattern_hits,
    }
}

/// Computes `sumi-core` Volume Profile (`VRVP`/`FRVP`), Session TPO Market Profile,
/// Anchored VWAP (`±1σ/2σ`), and 12 Japanese Candlestick Patterns causally.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn compute_volume_structure(
    state: State<'_, AppState>,
    ticker: String,
    interval: String,
    rows: Option<usize>,
    start_timestamp_ms: Option<i64>,
    end_timestamp_ms: Option<i64>,
    anchor_timestamp_ms: Option<i64>,
) -> DesktopResult<VolumeStructureResponse> {
    let iv: Interval = interval.parse()?;
    let row_count = rows.unwrap_or(32).clamp(8, 120);

    // 1. Check active Bar Replay (including unrevealed True Blind Drill `"MÃ ẨN #XXXX"`, `W6-03`) BEFORE `SymbolKey::parse`!
    let blind_or_replay: Option<(String, Vec<OhlcvBar>)> = {
        let rg = state.replay.lock().await;
        rg.as_ref().and_then(|rt| {
            if !rt.controller.is_active() {
                return None;
            }
            if let Some(ref bd) = rt.blind_drill
                && bd.enabled
                && !bd.revealed
                && (bd.alias_code == ticker || rt.ticker.eq_ignore_ascii_case(&ticker))
            {
                let bars =
                    crate::commands::replay::materialize_replay_bars(rt, iv, &state.market_store);
                return Some((bd.alias_code.clone(), bars));
            }
            if rt.ticker.eq_ignore_ascii_case(ticker.trim()) {
                let bars =
                    crate::commands::replay::materialize_replay_bars(rt, iv, &state.market_store);
                return Some((rt.ticker.clone(), bars));
            }
            None
        })
    };

    if let Some((norm_ticker, bars)) = blind_or_replay {
        return tokio::task::spawn_blocking(move || {
            Ok(compute_volume_structure_from_bars(
                norm_ticker,
                iv,
                &bars,
                row_count,
                start_timestamp_ms,
                end_timestamp_ms,
                anchor_timestamp_ms,
            ))
        })
        .await
        .map_err(|e| DesktopError::Internal(e.to_string()))?;
    }

    // 2. Support synthetic ratio/spread expressions (`HOSE:SSI / HOSE:VNINDEX`, `(HOSE:FPT + HOSE:MWG) / 2`, `W6-05`)
    if sumi_data::is_synthetic_expression(&ticker) {
        let parsed = sumi_data::parse_expression(&ticker)?;
        let norm_ticker = parsed.canonical.clone();
        let bars = crate::commands::market::load_expression_bars(
            &state,
            &parsed,
            iv,
            Adjustment::Splits,
            600,
            None,
        )
        .await?;
        return tokio::task::spawn_blocking(move || {
            Ok(compute_volume_structure_from_bars(
                norm_ticker,
                iv,
                &bars,
                row_count,
                start_timestamp_ms,
                end_timestamp_ms,
                anchor_timestamp_ms,
            ))
        })
        .await
        .map_err(|e| DesktopError::Internal(e.to_string()))?;
    }

    // 3. Standard cached symbol path
    let sym = SymbolKey::parse(&ticker)?;
    let store = state.market_store.clone();
    let norm_ticker = sym.ticker();

    tokio::task::spawn_blocking(move || {
        let bars = store
            .query_bars(
                &SeriesKey::new(&sym, iv, Adjustment::Splits),
                BarQueryMode::Init,
                600,
            )
            .map(|p| p.bars)
            .unwrap_or_default();
        Ok(compute_volume_structure_from_bars(
            norm_ticker,
            iv,
            &bars,
            row_count,
            start_timestamp_ms,
            end_timestamp_ms,
            anchor_timestamp_ms,
        ))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

// ============================================================================
// 3. Trade Planner (`sumi_core::journal::compute_trade_plan`)
// ============================================================================

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TradePlanRequestDto {
    pub ticker: String,
    pub side: String,
    pub account_equity: f64,
    pub available_cash: f64,
    pub risk_pct: f64,
    pub max_position_pct: Option<f64>,
    pub entry_price: f64,
    pub stop_loss: f64,
    pub target_price: f64,
    pub reference_price: Option<f64>,
    pub commission_bps: Option<f64>,
    pub tax_sell_bps: Option<f64>,
    pub slippage_bps: Option<f64>,
    /// Optional explicit entry timestamp (ms) for accurate historical T+2/T+3 settlement (`W6-04`).
    #[serde(default)]
    pub entry_timestamp_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TradePlanResponseDto {
    pub ticker: String,
    pub venue: String,
    pub side: String,
    pub snapped_entry: f64,
    pub snapped_stop: f64,
    pub snapped_target: f64,
    pub breakeven_price: f64,
    pub max_risk_amount: f64,
    pub planned_quantity: f64,
    pub position_notional: f64,
    pub margin_required: f64,
    pub planned_risk_amount: f64,
    pub planned_risk_pct_actual: f64,
    pub estimated_net_profit: f64,
    pub estimated_round_trip_friction: f64,
    pub gross_r_multiple: f64,
    pub net_r_multiple: f64,
    pub required_win_rate_pct: f64,
    pub settlement_timestamp_ms: Option<i64>,
    pub t3_review_timestamp_ms: Option<i64>,
    pub rr_gate_passed: bool,
    pub breakeven_1r_trigger_price: f64,
    pub runaway_1_5r_cancel_price: f64,
    pub tranche_tickets: Vec<TrancheOrderTicket>,
    pub affordable: bool,
    pub warnings: Vec<String>,
}

pub(crate) fn compute_trade_plan_inner(
    input: TradePlanRequestDto,
    replay_cutoff_secs: Option<i64>,
    is_blind_drill_masked: bool,
) -> DesktopResult<TradePlanResponseDto> {
    let trimmed_ticker = input.ticker.trim();
    let is_masked_blind = is_blind_drill_masked || trimmed_ticker.starts_with("MÃ ẨN");
    let venue = if is_masked_blind {
        // Match `reset_replay_broker_for_blind_drill` (`0.01` decimal tick, `1` share lot on 100.00-normalized scale)
        sumi_core::journal::ExchangeVenue::UsEquities
    } else {
        infer_venue_for_ticker(trimmed_ticker)
    };
    let side = if input.side.trim().eq_ignore_ascii_case("short")
        || input.side.trim().eq_ignore_ascii_case("sell")
    {
        PositionSide::Short
    } else {
        PositionSide::Long
    };
    let is_vn30f = venue == sumi_core::journal::ExchangeVenue::Vn30Futures;
    let price_unit = if is_masked_blind {
        VnPriceUnit::Auto
    } else if is_vn30f {
        VnPriceUnit::ThousandVnd
    } else if venue.is_vn_cash_equity() {
        VnPriceUnit::RawVnd
    } else {
        VnPriceUnit::Auto
    };

    // Never leak real historical dates via `settlement_timestamp_ms` while Blind Drill is unrevealed (`M-01`)!
    let effective_entry_secs = if is_masked_blind {
        None
    } else {
        Some(
            input
                .entry_timestamp_ms
                .map(|ms| ms.div_euclid(1_000))
                .or(replay_cutoff_secs)
                .unwrap_or_else(|| chrono::Utc::now().timestamp()),
        )
    };

    let default_comm_bps = if is_masked_blind {
        15.0
    } else {
        venue.default_commission_bps()
    };
    let default_tax_bps = if is_masked_blind {
        10.0
    } else {
        venue.default_tax_sell_bps()
    };

    let core_in = TradePlanInput {
        venue,
        price_unit,
        side,
        account_equity: input.account_equity,
        available_cash: input.available_cash,
        leverage: 1.0,
        contract_multiplier: if is_vn30f { 100_000.0 } else { 1.0 },
        initial_margin_pct: venue.default_initial_margin_pct(),
        max_position_pct: input.max_position_pct.unwrap_or(100.0),
        risk_pct: input.risk_pct,
        entry_price: input.entry_price,
        stop_loss: input.stop_loss,
        target_price: input.target_price,
        reference_price: if is_masked_blind {
            None
        } else {
            input.reference_price
        },
        commission_bps: input.commission_bps.unwrap_or(default_comm_bps),
        tax_sell_bps: input.tax_sell_bps.unwrap_or(default_tax_bps),
        slippage_bps: input.slippage_bps.unwrap_or(2.0),
        snap_to_ticks: true,
        entry_timestamp: effective_entry_secs,
    };

    let plan = compute_trade_plan(&core_in)
        .map_err(|e| DesktopError::Validation(e.message().to_owned()))?;

    let tranche_tickets = compute_qmv_tranche_tickets(&plan);
    let risk_pts = (plan.snapped_entry - plan.snapped_stop).abs();
    let breakeven_1r_trigger_price = plan.snapped_entry + plan.side.sign() * risk_pts;
    let runaway_1_5r_cancel_price = plan.snapped_entry + plan.side.sign() * 1.5 * risk_pts;
    let t3_review_timestamp_ms = if is_masked_blind || !venue.is_vn_cash_equity() {
        None
    } else {
        effective_entry_secs.map(|ts| add_vn_trading_days(ts, 3) * 1_000)
    };

    Ok(TradePlanResponseDto {
        ticker: if is_masked_blind {
            trimmed_ticker.to_owned()
        } else {
            trimmed_ticker.to_ascii_uppercase()
        },
        venue: if is_masked_blind {
            "BLIND".to_owned()
        } else {
            venue.short_label().to_owned()
        },
        side: match plan.side {
            PositionSide::Long => "LONG".to_owned(),
            PositionSide::Short => "SHORT".to_owned(),
        },
        snapped_entry: plan.snapped_entry,
        snapped_stop: plan.snapped_stop,
        snapped_target: plan.snapped_target,
        breakeven_price: plan.breakeven_price,
        max_risk_amount: plan.max_risk_amount,
        planned_quantity: plan.planned_quantity,
        position_notional: plan.position_notional,
        margin_required: plan.margin_required,
        planned_risk_amount: plan.planned_risk_amount,
        planned_risk_pct_actual: plan.planned_risk_pct_actual,
        estimated_net_profit: plan.estimated_net_profit,
        estimated_round_trip_friction: plan.estimated_round_trip_friction,
        gross_r_multiple: plan.gross_r_multiple,
        net_r_multiple: plan.net_r_multiple,
        required_win_rate_pct: plan.required_win_rate_pct,
        settlement_timestamp_ms: if is_masked_blind {
            None
        } else {
            plan.settlement_timestamp.map(|s| s * 1_000)
        },
        t3_review_timestamp_ms,
        rr_gate_passed: plan.net_r_multiple > 1.0,
        breakeven_1r_trigger_price,
        runaway_1_5r_cancel_price,
        tranche_tickets,
        affordable: plan.affordable,
        warnings: plan
            .warnings
            .into_iter()
            .map(|w| w.description_for_venue(plan.venue))
            .collect(),
    })
}

#[tauri::command]
pub async fn compute_trade_plan_cmd(
    state: State<'_, AppState>,
    input: TradePlanRequestDto,
) -> DesktopResult<TradePlanResponseDto> {
    let req_ticker = input.ticker.trim().to_owned();
    let (replay_cutoff_secs, is_blind_masked) = {
        let rg = state.replay.lock().await;
        match rg.as_ref() {
            Some(rt) if rt.controller.is_active() => {
                let masked = rt.blind_drill.as_ref().is_some_and(|b| {
                    b.enabled
                        && !b.revealed
                        && (b.alias_code == req_ticker
                            || rt.ticker.eq_ignore_ascii_case(&req_ticker))
                });
                if masked {
                    (None, true)
                } else {
                    let idx = rt
                        .controller
                        .base_cursor_index
                        .min(rt.base_bars.len().saturating_sub(1));
                    let ts_ms = rt
                        .raw_base_bars
                        .as_ref()
                        .and_then(|raw| raw.get(idx))
                        .or_else(|| rt.base_bars.get(idx))
                        .map(|b| b.timestamp);
                    (ts_ms.map(|ms| ms.div_euclid(1_000)), false)
                }
            }
            _ => (None, false),
        }
    };
    compute_trade_plan_inner(input, replay_cutoff_secs, is_blind_masked)
}

// ============================================================================
// 4. Synthetic DOM Ladder (`OHLCV_SYNTH_DOM_PROXY`)
// ============================================================================

#[tauri::command]
pub async fn compute_dom_ladder_cmd(
    state: State<'_, AppState>,
    ticker: String,
    interval: String,
    half_rows: Option<usize>,
    lookback_bars: Option<usize>,
) -> DesktopResult<DomLadderSnapshot> {
    let replay_linked = ensure_broker_synced(&state, &ticker, &interval).await?;
    let broker = if replay_linked {
        state.replay_broker.lock().await
    } else {
        state.broker.lock().await
    };
    let idx = broker
        .cursor_index
        .min(broker.base_candles.len().saturating_sub(1));
    let cutoff_ts = broker.base_candles.get(idx).map(|c| c.timestamp);
    let venue = broker.session.config.venue;
    let vn_unit = if venue == sumi_core::journal::ExchangeVenue::Vn30Futures {
        VnPriceUnit::ThousandVnd
    } else if venue.is_vn_cash_equity() {
        VnPriceUnit::RawVnd
    } else {
        VnPriceUnit::Auto
    };
    let cfg = DomLadderConfig {
        venue,
        vn_unit,
        half_rows: half_rows.unwrap_or(8).clamp(4, 20),
        lookback_bars: lookback_bars.unwrap_or(100).clamp(10, 300),
        center_price_override: None,
        reference_price_override: None,
    };
    let pending: Vec<_> = broker
        .session
        .orders()
        .iter()
        .filter(|o| matches!(o.status, OrderStatus::Pending))
        .cloned()
        .collect();
    compute_causal_dom_ladder(
        &broker.base_candles,
        &cfg,
        &pending,
        broker.session.open_position(),
        cutoff_ts,
    )
    .map_err(|e| DesktopError::Validation(format!("Không thể tạo DOM Ladder: {e:?}")))
}

// ============================================================================
// 5. Structured Trade Journal Analytics & Replay Session Debrief
// ============================================================================

fn parse_setup_tag(raw: &str) -> SetupTag {
    match raw.trim().to_ascii_lowercase().as_str() {
        "trendpullback" | "pullback" => SetupTag::TrendPullback,
        "squeezebreakout" | "squeeze bo" | "breakout" => SetupTag::SqueezeBreakout,
        "meanreversion" | "mean rev" => SetupTag::MeanReversion,
        "supportbounce" | "s/r bounce" | "support" => SetupTag::SupportBounce,
        "momentumcontinuation" | "momentum" => SetupTag::MomentumContinuation,
        "liquiditysweep" | "liq sweep" => SetupTag::LiquiditySweep,
        _ => SetupTag::Untagged,
    }
}

fn parse_mistake_tag(raw: &str) -> MistakeTag {
    match raw.trim().to_ascii_lowercase().as_str() {
        "fomochase" | "fomo chase" | "fomo" => MistakeTag::FomoChase,
        "movedstoploss" | "moved stop" => MistakeTag::MovedStopLoss,
        "earlyexit" | "early exit" => MistakeTag::EarlyExit,
        "oversizedrisk" | "oversized" => MistakeTag::OversizedRisk,
        "countertrendimpulse" | "counter-trend" => MistakeTag::CounterTrendImpulse,
        "ignoreddailyband" | "band / t+2 violation" => MistakeTag::IgnoredDailyBand,
        "skippedchecklist" | "no checklist" => MistakeTag::SkippedChecklist,
        _ => MistakeTag::None,
    }
}

fn parse_checklist(val: Option<&serde_json::Value>, has_sl: bool) -> ChecklistState {
    val.and_then(|v| serde_json::from_value::<ChecklistState>(v.clone()).ok())
        .unwrap_or_else(|| ChecklistState::automated_import_default(has_sl))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JournalEquityPointDto {
    pub trade_index: usize,
    pub timestamp_ms: i64,
    pub cumulative_pnl: f64,
    pub trade_pnl: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JournalAnalyticsResponseDto {
    pub ticker: String,
    pub analytics: JournalAnalytics,
    pub equity_points: Vec<JournalEquityPointDto>,
    pub nukida_stats: NukidaQuarantineStatsReport,
    pub nukida_audits: Vec<NukidaFactorAuditRecord>,
}

fn hydrate_journal_entries(
    state: &AppState,
    broker: &crate::state::PaperBrokerRuntime,
) -> (TradeJournalStore, Vec<JournalEntry>) {
    let anns: HashMap<u64, crate::workspace_db::JournalAnnotationRecord> = state
        .workspace
        .list_journal_annotations(&broker.ticker)
        .unwrap_or_default()
        .into_iter()
        .map(|a| (a.trade_id, a))
        .collect();

    let mut store = TradeJournalStore::new();
    let venue = broker.session.config.venue;
    for tr in broker.session.closed_trades() {
        let ann = anns.get(&tr.trade_id);
        let setup = ann.map_or(SetupTag::Untagged, |a| parse_setup_tag(&a.setup_tag));
        let mistake = ann.map_or(MistakeTag::None, |a| parse_mistake_tag(&a.mistake_tag));
        let checklist = parse_checklist(
            ann.and_then(|a| a.checklist_json.as_ref()),
            tr.had_initial_sl_at_open,
        );
        let notes = ann.map_or_else(String::new, |a| a.note.clone());
        let entry = JournalEntry {
            id: tr.trade_id.max(1),
            source: JournalEntrySource::PaperTrade {
                symbol: broker.ticker.clone(),
                trade_id: tr.trade_id,
                entry_timestamp: tr.entry_timestamp,
            },
            status: JournalEntryStatus::Closed,
            symbol: broker.ticker.clone(),
            venue,
            side: tr.side,
            created_at_timestamp: tr.entry_timestamp,
            entry_timestamp: tr.entry_timestamp,
            exit_timestamp: Some(tr.exit_timestamp),
            planned_entry: Some(tr.entry_price),
            planned_stop: tr.initial_stop_loss,
            planned_target: None,
            planned_quantity: Some(tr.quantity),
            planned_net_r: None,
            executed_entry: Some(tr.entry_price),
            executed_exit: Some(tr.exit_price),
            executed_quantity: Some(tr.quantity),
            gross_pnl: tr.gross_pnl,
            fees_and_taxes: tr.total_fees,
            net_pnl: tr.net_pnl,
            realized_r: tr.r_multiple,
            setup,
            mistake,
            conviction: 3,
            checklist,
            notes,
        };
        store.entries.push(entry);
    }
    store.sanitize_deserialized();
    let entries = store.entries.clone();
    (store, entries)
}

#[tauri::command]
pub async fn broker_get_journal_analytics(
    state: State<'_, AppState>,
    ticker: String,
    interval: String,
) -> DesktopResult<JournalAnalyticsResponseDto> {
    let replay_linked = ensure_broker_synced(&state, &ticker, &interval).await?;
    let broker = if replay_linked {
        state.replay_broker.lock().await
    } else {
        state.broker.lock().await
    };
    let idx = broker
        .cursor_index
        .min(broker.base_candles.len().saturating_sub(1));
    let cutoff = replay_linked
        .then(|| broker.base_candles.get(idx).map(|c| c.timestamp))
        .flatten();
    let (store, _) = hydrate_journal_entries(&state, &broker);
    let analytics = store.compute_analytics(cutoff);

    let mut cum = 0.0_f64;
    let equity_points: Vec<JournalEquityPointDto> = broker
        .session
        .closed_trades()
        .iter()
        .enumerate()
        .map(|(i, tr)| {
            cum += tr.net_pnl;
            JournalEquityPointDto {
                trade_index: i + 1,
                timestamp_ms: tr.exit_timestamp * 1_000,
                cumulative_pnl: cum,
                trade_pnl: tr.net_pnl,
            }
        })
        .collect();

    Ok(JournalAnalyticsResponseDto {
        ticker: broker.ticker.clone(),
        analytics,
        equity_points,
        nukida_stats: {
            // Merge persisted Nukida audits with un-audited closed trades (defaulting to non-quarantined)
            let saved_map: HashMap<u64, NukidaFactorAuditRecord> = state
                .workspace
                .list_nukida_audits(&broker.ticker)
                .unwrap_or_default()
                .into_iter()
                .map(|r| (r.trade_id, r))
                .collect();
            let anns: HashMap<u64, crate::workspace_db::JournalAnnotationRecord> = state
                .workspace
                .list_journal_annotations(&broker.ticker)
                .unwrap_or_default()
                .into_iter()
                .map(|a| (a.trade_id, a))
                .collect();
            let merged: Vec<NukidaFactorAuditRecord> = broker
                .session
                .closed_trades()
                .iter()
                .map(|tr| {
                    if let Some(mut s) = saved_map.get(&tr.trade_id).cloned() {
                        s.net_pnl = tr.net_pnl;
                        s.realized_r = tr.r_multiple.unwrap_or(s.realized_r);
                        s
                    } else {
                        let mistake_q = anns
                            .get(&tr.trade_id)
                            .is_some_and(|a| !a.mistake_tag.is_empty() && a.mistake_tag != "None");
                        let est_r = tr.r_multiple.unwrap_or(tr.return_pct / 4.0);
                        NukidaFactorAuditRecord {
                            trade_id: tr.trade_id,
                            ticker: broker.ticker.clone(),
                            entry_trigger: NukidaEntryTriggerKind::MarketClose,
                            internal_factors_mask: 0b0000_1111,
                            external_factors_mask: 0b0000_0111,
                            mfe_max_r_before_sl: est_r.max(0.0).clamp(0.0, 10.0),
                            realized_r: est_r,
                            net_pnl: tr.net_pnl,
                            is_rule_violation_quarantined: mistake_q,
                            violation_reason: String::new(),
                            updated_at_ms: 0,
                        }
                    }
                })
                .collect();
            compute_nukida_quarantined_journal_stats(&merged)
        },
        nukida_audits: state
            .workspace
            .list_nukida_audits(&broker.ticker)
            .unwrap_or_default(),
    })
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpsertNukidaAuditInputDto {
    pub ticker: String,
    pub trade_id: u64,
    pub entry_trigger: Option<String>,
    pub internal_factors_mask: Option<u8>,
    pub external_factors_mask: Option<u8>,
    pub mfe_max_r_before_sl: Option<f64>,
    pub realized_r: Option<f64>,
    pub net_pnl: Option<f64>,
    pub is_rule_violation_quarantined: bool,
    pub violation_reason: Option<String>,
}

#[tauri::command]
pub async fn upsert_nukida_journal_audit_cmd(
    state: State<'_, AppState>,
    input: UpsertNukidaAuditInputDto,
) -> DesktopResult<NukidaFactorAuditRecord> {
    let entry_trigger = match input
        .entry_trigger
        .as_deref()
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("early") => NukidaEntryTriggerKind::Early,
        Some("limit" | "limit_retest" | "limitretest") => NukidaEntryTriggerKind::LimitRetest,
        _ => NukidaEntryTriggerKind::MarketClose,
    };
    let rec = NukidaFactorAuditRecord {
        trade_id: input.trade_id,
        ticker: input.ticker,
        entry_trigger,
        internal_factors_mask: input.internal_factors_mask.unwrap_or(0),
        external_factors_mask: input.external_factors_mask.unwrap_or(0),
        mfe_max_r_before_sl: input.mfe_max_r_before_sl.unwrap_or(0.0),
        realized_r: input.realized_r.unwrap_or(0.0),
        net_pnl: input.net_pnl.unwrap_or(0.0),
        is_rule_violation_quarantined: input.is_rule_violation_quarantined,
        violation_reason: input.violation_reason.unwrap_or_default(),
        updated_at_ms: 0,
    };
    state.workspace.upsert_nukida_audit(rec)
}

#[tauri::command]
pub async fn evaluate_dojo_scorecard_cmd(
    state: State<'_, AppState>,
    ticker: String,
    interval: String,
) -> DesktopResult<sumi_core::dojo::DojoDisciplineScorecard> {
    let replay_linked = ensure_broker_synced(&state, &ticker, &interval).await?;
    let broker = if replay_linked {
        state.replay_broker.lock().await
    } else {
        state.broker.lock().await
    };
    let idx = broker
        .cursor_index
        .min(broker.base_candles.len().saturating_sub(1));
    Ok(sumi_core::dojo::evaluate_dojo_discipline_score(
        &broker.base_candles,
        idx,
        broker.session.config.initial_cash,
        broker.session.closed_trades(),
        broker.session.open_position(),
    ))
}

#[tauri::command]
pub async fn list_dojo_themes_cmd() -> DesktopResult<Vec<sumi_core::dojo::DojoScenarioThemeMetaDto>>
{
    Ok(sumi_core::dojo::DojoScenarioTheme::ALL
        .iter()
        .map(|t| t.meta())
        .collect())
}

#[tauri::command]
pub async fn save_dojo_static_sample_cmd(
    state: State<'_, AppState>,
    alias_or_ticker: String,
    cursor_bar_index: usize,
    pattern_tag: String,
    entry_mode: String,
    estimated_rr: f64,
    note: Option<String>,
) -> DesktopResult<sumi_core::dojo::DojoStaticSampleTag> {
    let now_ms = chrono::Utc::now().timestamp_millis();
    let sample = sumi_core::dojo::DojoStaticSampleTag {
        id: format!("dojo_smp_{now_ms}"),
        alias_or_ticker: alias_or_ticker.trim().to_owned(),
        cursor_bar_index,
        pattern_tag,
        entry_mode,
        estimated_rr: estimated_rr.clamp(0.0, 20.0),
        note: note.unwrap_or_default(),
        created_at_ms: now_ms,
    };
    state.workspace.save_dojo_static_sample(&sample)?;
    Ok(sample)
}

#[tauri::command]
pub async fn list_dojo_static_samples_cmd(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> DesktopResult<Vec<sumi_core::dojo::DojoStaticSampleTag>> {
    state
        .workspace
        .list_dojo_static_samples(limit.unwrap_or(100))
}

#[tauri::command]
pub async fn compute_replay_debrief_cmd(
    state: State<'_, AppState>,
    ticker: String,
    interval: String,
) -> DesktopResult<SessionDebriefReport> {
    let replay_linked = ensure_broker_synced(&state, &ticker, &interval).await?;
    let broker = if replay_linked {
        state.replay_broker.lock().await
    } else {
        state.broker.lock().await
    };
    let idx = broker
        .cursor_index
        .min(broker.base_candles.len().saturating_sub(1));
    let mark_price = broker.base_candles.get(idx).map_or(0.0, |c| c.close);
    let cutoff = replay_linked
        .then(|| broker.base_candles.get(idx).map(|c| c.timestamp))
        .flatten();
    let tf = broker.interval.to_core_timeframe().unwrap_or(Timeframe::D1);
    let (_, entries) = hydrate_journal_entries(&state, &broker);
    let decision_log = PracticeDecisionLog::new();
    Ok(SessionDebriefReport::build(
        &broker.ticker,
        tf,
        &broker.session,
        mark_price,
        &entries,
        &decision_log,
        replay_linked,
        idx,
        cutoff,
    ))
}

// ============================================================================
// 6. Unified QMV × Medio × Nukida Chart Co-Pilot & Fox DNA (`Milestone M2`)
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QmvPaCopilotResponseDto {
    pub ticker: String,
    pub interval: String,
    pub blind_masked: bool,
    pub replay_locked: bool,
    #[serde(default)]
    pub stale_sessions_behind_vnindex: usize,
    #[serde(default)]
    pub blackbox_provenance: String,
    #[serde(default)]
    pub blackbox_warning_vi: Option<String>,
    #[serde(default)]
    pub tactical_phase: Option<sumi_core::scanner::MarketTacticalPhaseSnapshotV1>,
    #[serde(default)]
    pub corporate_safety: Option<sumi_yumeko_bridge::CorporateSafetyAuditDto>,
    #[serde(default)]
    pub minority_leakage_pct: Option<f64>,
    pub diagnosis: Option<sumi_core::fox_dna::QmvPaUnifiedDiagnosis>,
}

/// Computes the Unified `QMV × Medio × Nukida` Diagnosis + `Fox DNA` strictly causally (`<= cutoff`).
/// When `True Blind Replay Drill` is unrevealed, runs exclusively on the normalized blind bars
/// (`vnindex = None`, `unadjusted_close = None`) with zero ticker, date, or fundamental spoiler!
#[tauri::command]
pub async fn compute_qmv_pa_copilot_cmd(
    state: State<'_, AppState>,
    ticker: String,
    interval: String,
    as_of_date: Option<String>,
) -> DesktopResult<QmvPaCopilotResponseDto> {
    let iv: Interval = interval.parse()?;

    // 1. Active Bar Replay / Blind Drill causal guard BEFORE `SymbolKey::parse`
    let replay_hit: Option<(String, bool, Vec<OhlcvBar>)> = {
        let rg = state.replay.lock().await;
        rg.as_ref().and_then(|rt| {
            if !rt.controller.is_active() {
                return None;
            }
            if let Some(ref bd) = rt.blind_drill
                && bd.enabled
                && !bd.revealed
                && (bd.alias_code == ticker || rt.ticker.eq_ignore_ascii_case(&ticker))
            {
                let bars =
                    crate::commands::replay::materialize_replay_bars(rt, iv, &state.market_store);
                return Some((bd.alias_code.clone(), true, bars));
            }
            if rt.ticker.eq_ignore_ascii_case(ticker.trim()) {
                let bars =
                    crate::commands::replay::materialize_replay_bars(rt, iv, &state.market_store);
                return Some((rt.ticker.clone(), false, bars));
            }
            None
        })
    };

    if let Some((disp_ticker, blind_masked, bars)) = replay_hit {
        let iv_str = iv.as_str().to_owned();
        let store = state.market_store.clone();
        let tier_cache = Arc::clone(&state.pit_tier_cache);
        return tokio::task::spawn_blocking(move || {
            let candles: Vec<Candle> = bars.iter().map(|b| b.to_core_candle(iv)).collect();
            let vni_candles: Option<Vec<Candle>> = if blind_masked {
                None
            } else {
                let vni_sym = SymbolKey::new("HOSE", "VNINDEX").ok();
                let cutoff_ms = bars.last().map(|b| b.timestamp);
                vni_sym.and_then(|vk| {
                    let mode = match cutoff_ms {
                        Some(cut) => BarQueryMode::Forward {
                            before_ms: cut.saturating_add(1),
                        },
                        None => BarQueryMode::Init,
                    };
                    store
                        .query_bars(&SeriesKey::new(&vk, iv, Adjustment::Splits), mode, 400)
                        .ok()
                        .map(|p| p.bars.iter().map(|b| b.to_core_candle(iv)).collect())
                })
            };
            let venue_limit = if blind_masked {
                0.0
            } else if disp_ticker.starts_with("HNX:VN30F") {
                0.07
            } else if disp_ticker.starts_with("HNX:") {
                0.10
            } else if disp_ticker.starts_with("UPCOM:") {
                0.15
            } else if disp_ticker.starts_with("HOSE:") {
                0.07
            } else {
                0.0
            };
            let is_replay_t0 = !blind_masked
                && (disp_ticker.contains("VN30F")
                    || disp_ticker.contains("VN100F")
                    || disp_ticker.starts_with("BINANCE:")
                    || disp_ticker.starts_with("OKX:")
                    || disp_ticker.starts_with("BYBIT:"));
            let rep_unadj_candles: Option<Vec<Candle>> = if blind_masked {
                None
            } else {
                SymbolKey::parse(&disp_ticker)
                    .ok()
                    .and_then(|rk| {
                        let cut_ms = bars.last().map(|b| b.timestamp);
                        let mode = match cut_ms {
                            Some(cut) => BarQueryMode::Forward {
                                before_ms: cut.saturating_add(1),
                            },
                            None => BarQueryMode::Init,
                        };
                        store
                            .query_bars(
                                &SeriesKey::new(&rk, Interval::D1, Adjustment::Unadjusted),
                                mode,
                                400,
                            )
                            .ok()
                    })
                    .map(|p| {
                        p.bars
                            .iter()
                            .map(|b| b.to_core_candle(Interval::D1))
                            .collect()
                    })
                    .filter(|v: &Vec<Candle>| !v.is_empty())
            };
            let rep_cut_sec = bars.last().map(|b| b.timestamp.div_euclid(1_000));
            let rep_raw_last = rep_unadj_candles
                .as_ref()
                .and_then(|v| v.last().map(|c| c.close));
            let (rep_known_tier, rep_known_sector) = if blind_masked || is_replay_t0 {
                (None, None)
            } else {
                let (pt, _) = tier_cache.resolve_pit_tier_fast(
                    Some(&store),
                    &disp_ticker,
                    rep_cut_sec,
                    rep_raw_last,
                    None,
                );
                let (_, sec) = tier_cache.resolve_symbol_sector(Some(&store), &disp_ticker, None);
                (Some(pt), Some(sec))
            };
            let mut diagnosis = sumi_core::fox_dna::evaluate_qmv_pa_unified_diagnosis_with_taxonomy(
                (!blind_masked).then_some(disp_ticker.as_str()),
                &candles,
                rep_unadj_candles.as_deref(),
                vni_candles.as_deref(),
                rep_raw_last,
                venue_limit,
                rep_known_tier,
                rep_known_sector,
                is_replay_t0,
            );
            let mut rep_tactical_phase = None;
            let mut rep_corporate_safety = None;
            let mut rep_minority_leakage_pct = None;
            if !blind_masked
                && !is_replay_t0
                && let Ok(rep_sym) = SymbolKey::parse(&disp_ticker)
                && matches!(rep_sym.exchange.as_str(), "HOSE" | "HNX" | "UPCOM")
                && !sumi_yumeko_bridge::is_index_or_futures_symbol(&rep_sym.symbol)
                && let Some(diag) = diagnosis.as_mut()
            {
                let cut_ms = bars.last().map_or(i64::MAX / 4, |b| b.timestamp);
                // Prevent intraday (`15m`/`1h`) Bar Replay before 15:00 ICT (`08:00 UTC`) from
                // peeking at the unclosed same-day EOD `1D` bar!
                let d1_before_ms = if iv == Interval::D1 {
                    cut_ms.saturating_add(1)
                } else {
                    let day_start_ms = cut_ms.div_euclid(86_400_000) * 86_400_000;
                    if cut_ms >= day_start_ms + 8 * 3_600_000 {
                        cut_ms.saturating_add(1)
                    } else {
                        day_start_ms
                    }
                };
                let d1_mode = BarQueryMode::Forward {
                    before_ms: d1_before_ms,
                };
                let d1_candles: Vec<Candle> = if iv == Interval::D1 {
                    candles.clone()
                } else {
                    store
                        .query_bars(
                            &SeriesKey::new(&rep_sym, Interval::D1, Adjustment::Splits),
                            d1_mode,
                            260,
                        )
                        .map(|p| {
                            p.bars
                                .iter()
                                .map(|b| b.to_core_candle(Interval::D1))
                                .collect()
                        })
                        .unwrap_or_default()
                };
                let d1_vni_candles: Option<Vec<Candle>> = SymbolKey::new("HOSE", "VNINDEX")
                    .ok()
                    .and_then(|vk| {
                        store
                            .query_bars(
                                &SeriesKey::new(&vk, Interval::D1, Adjustment::Splits),
                                d1_mode,
                                260,
                            )
                            .ok()
                    })
                    .map(|p| {
                        p.bars
                            .iter()
                            .map(|b| b.to_core_candle(Interval::D1))
                            .collect()
                    })
                    .filter(|v: &Vec<Candle>| v.len() >= 25);
                let rep_unadj = store
                    .query_bars(
                        &SeriesKey::new(&rep_sym, Interval::D1, Adjustment::Unadjusted),
                        d1_mode,
                        1,
                    )
                    .ok()
                    .and_then(|p| p.bars.last().map(|b| b.close));
                let pit_rows = store
                    .query_enriched_pit_quarterly_fundamentals_at(&rep_sym.symbol, cut_ms)
                    .unwrap_or_default();
                let pit_refs: Vec<&sumi_data::EnrichedPitQuarterRow> = pit_rows.iter().collect();
                let (local_leakage, _) =
                    sumi_data::compute_clamped_ttm_minority_leakage_pct(&pit_refs);
                let pit_obs: Vec<PitFundamentalObs> = pit_rows
                    .into_iter()
                    .map(|r| PitFundamentalObs {
                        fiscal_year: r.fiscal_year,
                        fiscal_quarter: r.fiscal_quarter,
                        public_visible_ts: r.public_visible_ts_ms.div_euclid(1_000),
                        eps_ttm: r.eps_ttm,
                        eps_yoy_pct: r.eps_yoy_pct,
                        roe_pct: r.roe_pct,
                        net_profit_yoy_pct: r.net_profit_yoy_pct,
                        dilution_pct: r.dilution_pct,
                    })
                    .collect();
                let rep_ymd = sumi_data::format_ymd_utc(d1_before_ms.saturating_sub(1));
                rep_corporate_safety = sumi_yumeko_bridge::evaluate_market_store_corporate_safety(
                    &store,
                    &rep_sym.symbol,
                    Some(&rep_ymd),
                )
                .ok();
                rep_minority_leakage_pct = rep_corporate_safety
                    .as_ref()
                    .and_then(|s| s.minority_leakage_pct)
                    .or(local_leakage);
                if let Some(ref mut cs) = rep_corporate_safety
                    && cs.minority_leakage_pct.is_none()
                {
                    cs.minority_leakage_pct = local_leakage;
                }
                let pit_populated = store
                    .has_pit_quarterly_fundamentals_at_least(50)
                    .unwrap_or(false);
                let ((nb_code, _, _, vni_up, bbs20, idx_breadth_div), tp_opt) =
                    sumi_cli::agent_tools::evaluate_live_nine_ball_and_tactical_phase(
                        Some(&store),
                        Some(&rep_ymd),
                    );
                rep_tactical_phase = tp_opt;
                let ceil_enum = match nb_code.as_str() {
                    "0/3" => Some(MarketExposureCeiling::CashZero),
                    "1/3" => Some(MarketExposureCeiling::OneThird),
                    "2/3" => Some(MarketExposureCeiling::TwoThirds),
                    "3/3" => Some(MarketExposureCeiling::FullThreeThirds),
                    _ => None,
                };
                if !d1_candles.is_empty() {
                    let known = tier_cache
                        .resolve_pit_tier_fast(
                            Some(&store),
                            &rep_sym.symbol,
                            Some(d1_before_ms.saturating_sub(1).div_euclid(1_000)),
                            rep_unadj,
                            None,
                        )
                        .0;
                    let eff_tier =
                        infer_live_equity_money_tier(Some(known), &d1_candles, rep_unadj);
                    apply_live_cand_q_gates_to_diagnosis(
                        diag,
                        &rep_sym.symbol,
                        &d1_candles,
                        d1_vni_candles.as_deref(),
                        &pit_obs,
                        eff_tier,
                        ceil_enum,
                        vni_up,
                        bbs20,
                        idx_breadth_div,
                        pit_populated,
                        is_replay_t0,
                    );
                }
            }
            let prov = if blind_masked {
                "blind_normalized".to_owned()
            } else {
                "sumi_native_bb_v41".to_owned()
            };
            let warn_vi = if blind_masked {
                None
            } else {
                diagnosis
                    .as_ref()
                    .and_then(|d| d.blackbox_proxy_reliability.warning_vi())
                    .map(ToOwned::to_owned)
            };
            Ok(QmvPaCopilotResponseDto {
                ticker: disp_ticker,
                interval: iv_str,
                blind_masked,
                replay_locked: true,
                stale_sessions_behind_vnindex: 0,
                blackbox_provenance: prov,
                blackbox_warning_vi: warn_vi,
                tactical_phase: if blind_masked {
                    None
                } else {
                    rep_tactical_phase
                },
                corporate_safety: if blind_masked {
                    None
                } else {
                    rep_corporate_safety
                },
                minority_leakage_pct: if blind_masked {
                    None
                } else {
                    rep_minority_leakage_pct
                },
                diagnosis,
            })
        })
        .await
        .map_err(|e| DesktopError::Internal(e.to_string()))?;
    }

    // 2. Synthetic formula expressions
    if sumi_data::is_synthetic_expression(&ticker) {
        let parsed = sumi_data::parse_expression(&ticker)?;
        let bars = crate::commands::market::load_expression_bars(
            &state,
            &parsed,
            iv,
            Adjustment::Splits,
            400,
            None,
        )
        .await?;
        let candles: Vec<Candle> = bars.iter().map(|b| b.to_core_candle(iv)).collect();
        let diagnosis =
            sumi_core::fox_dna::evaluate_qmv_pa_unified_diagnosis(&candles, None, None, 0.0);
        return Ok(QmvPaCopilotResponseDto {
            ticker: parsed.canonical,
            interval: iv.as_str().to_owned(),
            blind_masked: false,
            replay_locked: false,
            stale_sessions_behind_vnindex: 0,
            blackbox_provenance: "sumi_native_bb_v41".to_owned(),
            blackbox_warning_vi: None,
            tactical_phase: None,
            corporate_safety: None,
            minority_leakage_pct: None,
            diagnosis,
        });
    }

    // 3. Standard symbol path (honoring optional `as_of_date` PIT lock)
    let sym = SymbolKey::parse(&ticker)?;
    let store = state.market_store.clone();
    let tier_cache = Arc::clone(&state.pit_tier_cache);
    let norm_ticker = sym.ticker();
    let iv_str = iv.as_str().to_owned();
    let cutoff_ms = as_of_date
        .as_deref()
        .map(str::trim)
        .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
        .and_then(|d| d.and_hms_opt(23, 59, 59))
        .map(|dt| dt.and_utc().timestamp_millis());

    tokio::task::spawn_blocking(move || {
        let mode = match cutoff_ms {
            Some(cut) => BarQueryMode::Forward {
                before_ms: cut.saturating_add(1),
            },
            None => BarQueryMode::Init,
        };
        let std_blind_locked = std::env::var("SUMI_BLIND_LOCK")
            .ok()
            .is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes"));
        let pit_as_of = as_of_date
            .as_deref()
            .map(str::trim)
            .filter(|s| s.len() == 10 && NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok());
        let bridge_opt =
            (!std_blind_locked).then(sumi_yumeko_bridge::YumekoReadOnlyBridge::discover_default);

        let mut bars = store
            .query_bars_readonly(&SeriesKey::new(&sym, iv, Adjustment::Splits), mode, 1_000)
            .map(|p| p.bars)
            .unwrap_or_default();

        // BUG-V32-009: Align `1D` bar source 1:1 with `market::get_bars` (including verified `dnse_real`
        // fresh/PIT bars from `YumekoReadOnlyBridge`) so Canvas TS and Rust Co-Pilot always evaluate
        // the exact same 1,000-bar sequence (zero 1-bar discrepancy on `HOSE:VCB`, etc.)!
        if iv == Interval::D1
            && let Some(ref bridge) = bridge_opt
            && let Ok(Some(dnse)) = bridge.load_dnse_ohlcv_series(&norm_ticker, pit_as_of)
            && !dnse.sumi_bars.is_empty()
        {
            if pit_as_of.is_some() {
                let first_dnse_ts = dnse.sumi_bars.first().unwrap().timestamp;
                let mut stitched: Vec<OhlcvBar> = bars
                    .into_iter()
                    .filter(|b| b.timestamp < first_dnse_ts)
                    .collect();
                stitched.extend(dnse.sumi_bars);
                if let Some(cut) = cutoff_ms {
                    stitched.retain(|b| b.timestamp <= cut);
                }
                let start = stitched.len().saturating_sub(1_000);
                bars = stitched[start..].to_vec();
            } else if let Some(last_dnse) = dnse.sumi_bars.last()
                && bars
                    .last()
                    .is_none_or(|b| last_dnse.timestamp > b.timestamp)
            {
                let last_local = bars.last().map_or(i64::MIN, |b| b.timestamp);
                bars.extend(
                    dnse.sumi_bars
                        .into_iter()
                        .filter(|b| b.timestamp > last_local),
                );
                let start = bars.len().saturating_sub(1_000);
                if start > 0 {
                    bars.drain(..start);
                }
            }
        }
        let candles: Vec<Candle> = bars.iter().map(|b| b.to_core_candle(iv)).collect();

        let vni_candles: Option<Vec<Candle>> = SymbolKey::new("HOSE", "VNINDEX")
            .ok()
            .and_then(|vk| {
                store
                    .query_bars_readonly(&SeriesKey::new(&vk, iv, Adjustment::Splits), mode, 1_000)
                    .ok()
                    .map(|p| p.bars.iter().map(|b| b.to_core_candle(iv)).collect())
            })
            .filter(|v: &Vec<Candle>| v.len() >= 25);

        let unadj_candles: Vec<Candle> = store
            .query_bars_readonly(
                &SeriesKey::new(&sym, Interval::D1, Adjustment::Unadjusted),
                mode,
                1_000,
            )
            .ok()
            .map(|p| {
                p.bars
                    .iter()
                    .filter(|b| cutoff_ms.is_none_or(|cut| b.timestamp <= cut))
                    .map(|b| b.to_core_candle(Interval::D1))
                    .collect()
            })
            .unwrap_or_default();
        let unadj_close = unadj_candles.last().map(|b| b.close);

        let is_deriv_t0 = sym.symbol.starts_with("VN30F")
            || sym.symbol.ends_with("F1!")
            || matches!(
                sym.exchange.as_str(),
                "BINANCE" | "BYBIT" | "OKX" | "CRYPTO"
            );
        let venue_limit = match sym.exchange.as_str() {
            "HOSE" => 0.07,
            "HNX" if sym.symbol.starts_with("VN30F") => 0.07,
            "HNX" => 0.10,
            "UPCOM" => 0.15,
            _ => 0.0,
        };
        let cut_sec_opt = cutoff_ms.map(|ms| ms.div_euclid(1_000));
        let (known_tier, known_sector) = if is_deriv_t0 || std_blind_locked {
            (None, None)
        } else {
            let (pt, _) = tier_cache.resolve_pit_tier_fast(
                Some(&store),
                &sym.symbol,
                cut_sec_opt,
                unadj_close,
                None,
            );
            let (_, sec) = tier_cache.resolve_symbol_sector(Some(&store), &sym.symbol, None);
            (Some(pt), Some(sec))
        };

        let mut diagnosis = sumi_core::fox_dna::evaluate_qmv_pa_unified_diagnosis_with_taxonomy(
            (!std_blind_locked).then_some(sym.symbol.as_str()),
            &candles,
            if std_blind_locked || unadj_candles.is_empty() {
                None
            } else {
                Some(unadj_candles.as_slice())
            },
            if std_blind_locked {
                None
            } else {
                vni_candles.as_deref()
            },
            if std_blind_locked { None } else { unadj_close },
            if std_blind_locked { 0.0 } else { venue_limit },
            known_tier,
            known_sector,
            is_deriv_t0,
        );

        // Compute Zero Stale-Bar Lag vs `HOSE:VNINDEX` on VN equities (`v3.2.1` Audit §1.1 & §5.1.1)
        let stale_sessions_behind_vnindex = if !is_deriv_t0
            && matches!(sym.exchange.as_str(), "HOSE" | "HNX" | "UPCOM")
            && sym.symbol != "VNINDEX"
            && let (Some(last_sym), Some(vni)) = (candles.last(), vni_candles.as_deref())
        {
            let sym_day = last_sym.timestamp.div_euclid(86_400);
            vni.iter()
                .filter(|b| b.timestamp.div_euclid(86_400) > sym_day)
                .count()
        } else {
            0
        };

        let mut blackbox_provenance = "sumi_native_bb_v41".to_owned();
        let mut blackbox_warning_vi: Option<String> = None;
        let mut tactical_phase = None;
        let mut corporate_safety = None;
        let mut minority_leakage_pct = None;

        // Upgrade `qmv_blackbox` to authentic Yumeko `qmv_real` whenever available, then apply
        // Chặng 3B Single-Brain `CAND_K` Gates (`U6 PIT BCTC IAS-33` + `U3 RS / Anti-Chase`)!
        if std_blind_locked {
            blackbox_provenance = "blind_normalized".to_owned();
        } else if !is_deriv_t0 {
            if let Some(ref bridge) = bridge_opt
                && bridge.is_available()
                && let Ok(td) = bridge.load_topdown_context(&sym.symbol, pit_as_of)
                && let (Some(real_bb), Some(diag)) = (td.hp01_blackbox, diagnosis.as_mut())
            {
                sumi_core::indicators::override_blackbox_bar_with_qmv_real(
                    &mut diag.qmv_blackbox,
                    real_bb.tmc,
                    real_bb.tma20,
                    real_bb.tma50,
                    real_bb.dspi,
                    real_bb.mpicp_all,
                    real_bb.trading_score,
                    real_bb.money_in_today,
                    real_bb.reversal_up_t_plus,
                );
                blackbox_provenance = "qmv_real".to_owned();
                blackbox_warning_vi = None;
                sumi_core::fox_dna::recompute_diagnosis_after_blackbox_override(
                    diag,
                    &candles,
                    true,
                    is_deriv_t0,
                    true,
                );
            }

            if matches!(sym.exchange.as_str(), "HOSE" | "HNX" | "UPCOM")
                && !sumi_yumeko_bridge::is_index_or_futures_symbol(&sym.symbol)
                && let Some(diag) = diagnosis.as_mut()
            {
                corporate_safety = sumi_yumeko_bridge::evaluate_market_store_corporate_safety(
                    &store,
                    &sym.symbol,
                    pit_as_of,
                )
                .ok();
                let eff_cut_ms = cutoff_ms
                    .or_else(|| bars.last().map(|b| b.timestamp))
                    .unwrap_or(i64::MAX / 4);
                let pit_rows = store
                    .query_enriched_pit_quarterly_fundamentals_at(&sym.symbol, eff_cut_ms)
                    .unwrap_or_default();
                let pit_refs: Vec<&sumi_data::EnrichedPitQuarterRow> = pit_rows.iter().collect();
                let (local_leakage, _) =
                    sumi_data::compute_clamped_ttm_minority_leakage_pct(&pit_refs);
                minority_leakage_pct = corporate_safety
                    .as_ref()
                    .and_then(|s| s.minority_leakage_pct)
                    .or(local_leakage);
                if let Some(ref mut cs) = corporate_safety
                    && cs.minority_leakage_pct.is_none()
                {
                    cs.minority_leakage_pct = local_leakage;
                }
                let pit_obs: Vec<PitFundamentalObs> = pit_rows
                    .into_iter()
                    .map(|r| PitFundamentalObs {
                        fiscal_year: r.fiscal_year,
                        fiscal_quarter: r.fiscal_quarter,
                        public_visible_ts: r.public_visible_ts_ms.div_euclid(1_000),
                        eps_ttm: r.eps_ttm,
                        eps_yoy_pct: r.eps_yoy_pct,
                        roe_pct: r.roe_pct,
                        net_profit_yoy_pct: r.net_profit_yoy_pct,
                        dilution_pct: r.dilution_pct,
                    })
                    .collect();
                let d1_candles: Vec<Candle> = if iv == Interval::D1 {
                    candles.clone()
                } else {
                    store
                        .query_bars_readonly(
                            &SeriesKey::new(&sym, Interval::D1, Adjustment::Splits),
                            mode,
                            420,
                        )
                        .map(|p| p.bars.iter().map(|b| b.to_core_candle(Interval::D1)).collect())
                        .unwrap_or_default()
                };
                let d1_vni_candles: Option<Vec<Candle>> = if iv == Interval::D1 {
                    vni_candles.clone()
                } else {
                    SymbolKey::new("HOSE", "VNINDEX")
                        .ok()
                        .and_then(|vk| {
                            store
                                .query_bars_readonly(
                                    &SeriesKey::new(&vk, Interval::D1, Adjustment::Splits),
                                    mode,
                                    420,
                                )
                                .ok()
                        })
                        .map(|p| p.bars.iter().map(|b| b.to_core_candle(Interval::D1)).collect())
                        .filter(|v: &Vec<Candle>| v.len() >= 25)
                };
                let pit_populated = store
                    .has_pit_quarterly_fundamentals_at_least(50)
                    .unwrap_or(false);
                let ((nb_code, _, _, vni_up, bbs20, idx_breadth_div), tp_opt) =
                    sumi_cli::agent_tools::evaluate_live_nine_ball_and_tactical_phase(
                        Some(&store),
                        pit_as_of,
                    );
                tactical_phase = tp_opt;
                let ceil_enum = match nb_code.as_str() {
                    "0/3" => Some(MarketExposureCeiling::CashZero),
                    "1/3" => Some(MarketExposureCeiling::OneThird),
                    "2/3" => Some(MarketExposureCeiling::TwoThirds),
                    "3/3" => Some(MarketExposureCeiling::FullThreeThirds),
                    _ => None,
                };
                if !d1_candles.is_empty() {
                    let eff_tier =
                        infer_live_equity_money_tier(known_tier, &d1_candles, unadj_close);
                    apply_live_cand_q_gates_to_diagnosis(
                        diag,
                        &sym.symbol,
                        &d1_candles,
                        d1_vni_candles.as_deref(),
                        &pit_obs,
                        eff_tier,
                        ceil_enum,
                        vni_up,
                        bbs20,
                        idx_breadth_div,
                        pit_populated,
                        is_deriv_t0,
                    );
                }
            }
        } else {
            let pit_as_of = as_of_date
                .as_deref()
                .map(str::trim)
                .filter(|s| s.len() == 10 && NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok());
            tactical_phase = sumi_cli::agent_tools::evaluate_live_nine_ball_and_tactical_phase(
                Some(&store),
                pit_as_of,
            )
            .1;
        }

        if stale_sessions_behind_vnindex > 1
            && let Some(diag) = diagnosis.as_mut()
        {
            diag.fox_advocate_warnings.insert(
                0,
                format!(
                    "⚠ ĐỘ TRỄ DỮ LIỆU NẾN ({stale_sessions_behind_vnindex} phiên): Nến mới nhất của mã đang trễ {stale_sessions_behind_vnindex} phiên so với HOSE:VNINDEX — hãy bấm Đồng bộ EOD trước khi giải ngân!"
                ),
            );
        }

        Ok(QmvPaCopilotResponseDto {
            ticker: if std_blind_locked {
                "BLIND:LOCKED".to_owned()
            } else {
                norm_ticker
            },
            interval: iv_str,
            blind_masked: std_blind_locked,
            replay_locked: cutoff_ms.is_some(),
            stale_sessions_behind_vnindex: if std_blind_locked {
                0
            } else {
                stale_sessions_behind_vnindex
            },
            blackbox_provenance,
            blackbox_warning_vi,
            tactical_phase: if std_blind_locked {
                None
            } else {
                tactical_phase
            },
            corporate_safety: if std_blind_locked {
                None
            } else {
                corporate_safety
            },
            minority_leakage_pct: if std_blind_locked {
                None
            } else {
                minority_leakage_pct
            },
            diagnosis,
        })
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trade_plan_computes_hose_board_lot_and_net_rr() {
        // Use a historical Replay date (2024-03-15) to verify settlement_timestamp_ms tracks entry_timestamp_ms
        let hist_ms = 1_710_460_800_000_i64; // 2024-03-15T00:00:00Z
        let res = compute_trade_plan_inner(
            TradePlanRequestDto {
                ticker: "HOSE:FPT".to_owned(),
                side: "LONG".to_owned(),
                account_equity: 500_000_000.0,
                available_cash: 500_000_000.0,
                risk_pct: 1.0,
                max_position_pct: Some(50.0),
                entry_price: 130_000.0,
                stop_loss: 124_000.0,
                target_price: 145_000.0,
                reference_price: Some(129_500.0),
                commission_bps: None,
                tax_sell_bps: None,
                slippage_bps: Some(2.0),
                entry_timestamp_ms: Some(hist_ms),
            },
            None,
            false,
        )
        .unwrap();

        assert_eq!(res.venue, "HOSE");
        assert!(res.planned_quantity >= 100.0);
        assert_eq!((res.planned_quantity as i64) % 100, 0);
        assert!(res.net_r_multiple > 1.8 && res.net_r_multiple < 2.6);
        assert!(res.planned_risk_amount <= 5_000_000.0 + 1.0);
        if let Some(settle_ms) = res.settlement_timestamp_ms {
            assert!(
                settle_ms >= hist_ms && settle_ms <= hist_ms + 7 * 86_400_000,
                "Settlement must align with historical entry date, got {settle_ms}"
            );
        }
    }

    #[test]
    fn wave6_volume_structure_runs_on_blind_alias_and_synthetic_bars() {
        let base_ms = 946_857_600_000_i64;
        let bars: Vec<OhlcvBar> = (0..40_i64)
            .map(|i| {
                let p = 98.0 + (i as f64) * 0.15;
                OhlcvBar::new(
                    base_ms + i * 86_400_000,
                    p - 0.5,
                    p + 1.0,
                    p - 1.0,
                    p,
                    250_000.0,
                )
            })
            .collect();
        let res = compute_volume_structure_from_bars(
            "MÃ ẨN #4242".to_owned(),
            Interval::D1,
            &bars,
            24,
            None,
            None,
            Some(bars[5].timestamp),
        );
        assert_eq!(res.ticker, "MÃ ẨN #4242");
        let vp = res
            .volume_profile
            .expect("volume profile computed on Blind Drill alias");
        assert!(vp.poc_price > 95.0 && vp.poc_price < 110.0);
        assert!(
            !res.avwap.is_empty(),
            "AVWAP computed cleanly on Blind Drill alias"
        );
    }

    #[test]
    fn wave6_1_trade_plan_blind_drill_preserves_decimal_ticks_and_hides_settlement_date() {
        let leaked_hist_secs = 1_668_556_800_i64; // 2022-11-16T00:00:00Z
        let res = compute_trade_plan_inner(
            TradePlanRequestDto {
                ticker: "MÃ ẨN #4242".to_owned(),
                side: "LONG".to_owned(),
                account_equity: 100_000.0,
                available_cash: 100_000.0,
                risk_pct: 1.0,
                max_position_pct: Some(50.0),
                entry_price: 100.25,
                stop_loss: 97.53,
                target_price: 106.80,
                reference_price: Some(100.00),
                commission_bps: None,
                tax_sell_bps: None,
                slippage_bps: Some(2.0),
                entry_timestamp_ms: None,
            },
            Some(leaked_hist_secs),
            true,
        )
        .unwrap();

        assert_eq!(res.venue, "BLIND");
        assert_eq!(res.ticker, "MÃ ẨN #4242");
        assert!(
            (res.snapped_entry - 100.25).abs() < 1e-6,
            "Blind drill must preserve 0.01 decimal tick instead of snapping to 10 VND: got {}",
            res.snapped_entry
        );
        assert!(
            (res.snapped_stop - 97.53).abs() < 1e-6,
            "Blind drill stop must preserve 0.01 decimal tick: got {}",
            res.snapped_stop
        );
        assert!(
            res.planned_quantity > 100.0 && (res.planned_quantity % 100.0).abs() > 0.5,
            "Blind drill must size to 1-share increments instead of 100-share HOSE board lot: got {}",
            res.planned_quantity
        );
        assert!(
            res.settlement_timestamp_ms.is_none(),
            "Blind drill must never leak historical settlement_timestamp_ms while unrevealed"
        );
    }

    #[test]
    fn v431_rrg_queries_causal_forward_window_when_replay_or_as_of_rewinds_past_220_bars() {
        let store = sumi_data::SqliteMarketStore::open_in_memory().unwrap();
        let tier_cache = sumi_data::PitUniverseTierCache::new();

        store
            .upsert_symbol(&sumi_data::ResolvedSymbol::from_cafef_vn_ticker(
                "HOSE", "VNINDEX", true,
            ))
            .unwrap();
        store
            .upsert_symbol(&sumi_data::ResolvedSymbol::from_cafef_vn_ticker(
                "HOSE", "FPT", false,
            ))
            .unwrap();
        store
            .upsert_symbol(&sumi_data::ResolvedSymbol::from_cafef_vn_ticker(
                "HOSE", "HPG", false,
            ))
            .unwrap();

        // Seed 420 daily bars (`bar[0] .. bar[419]`): a cutoff at `bar[140]` lies `279` bars behind
        // the latest tail (`> 220` equity limit and near `320` VNINDEX limit), where `BarQueryMode::Init`
        // previously returned 0 historical bars `<= cutoff`.
        let base_ms = 1_704_067_200_000_i64; // 2024-01-01T00:00:00Z
        let mk_series = |base_px: f64, slope: f64| -> Vec<OhlcvBar> {
            (0..420_i64)
                .map(|i| {
                    let px = base_px + (i as f64) * slope;
                    OhlcvBar::new(
                        base_ms + i * 86_400_000,
                        px - 100.0,
                        px + 250.0,
                        px - 200.0,
                        px,
                        1_500_000.0 + (i as f64) * 5_000.0,
                    )
                })
                .collect()
        };

        let vni_bars = mk_series(1_150.0, 0.45);
        let fpt_bars = mk_series(85_000.0, 140.0);
        let hpg_bars = mk_series(26_000.0, 22.0);

        store
            .upsert_bars(
                &SeriesKey::new(
                    &SymbolKey::new("HOSE", "VNINDEX").unwrap(),
                    Interval::D1,
                    Adjustment::Splits,
                ),
                &vni_bars,
                "tradingview",
                None,
            )
            .unwrap();
        for (sym, bars) in [("FPT", &fpt_bars), ("HPG", &hpg_bars)] {
            let sk = SymbolKey::new("HOSE", sym).unwrap();
            store
                .upsert_bars(
                    &SeriesKey::new(&sk, Interval::D1, Adjustment::Splits),
                    bars,
                    "tradingview",
                    None,
                )
                .unwrap();
            store
                .upsert_bars(
                    &SeriesKey::new(&sk, Interval::D1, Adjustment::Unadjusted),
                    bars,
                    "tradingview",
                    None,
                )
                .unwrap();
        }

        let hist_idx = 140_usize; // 279 bars before tail (`419 - 140 = 279 > 220`)!
        let open_secs = vni_bars[hist_idx].timestamp / 1_000;
        let eod_cutoff_secs = (open_secs.div_euclid(86_400) + 1) * 86_400 - 1;
        let res = compute_market_breadth_rrg_inner(
            &store,
            &tier_cache,
            "ALL_VN".to_owned(),
            Some("2024-05-20".to_owned()),
            Some(eod_cutoff_secs),
            true,
            std::time::Instant::now(),
        )
        .unwrap();

        assert!(res.replay_locked);
        assert_eq!(res.snapshot.rotations.len(), 2);
        assert!(
            !res.sectors.is_empty(),
            "Sector heatmap must populate during deep historical Replay (>220 bars back)"
        );
        let fpt_rot = res
            .snapshot
            .rotations
            .iter()
            .find(|r| r.symbol == "FPT")
            .expect("FPT rotation present at historical cutoff");
        assert!(
            (fpt_rot.last_close - fpt_bars[hist_idx].close).abs() < 1e-6,
            "1D Replay / PIT EOD cutoff must anchor to exact bar[140] ({}), got {}",
            fpt_bars[hist_idx].close,
            fpt_rot.last_close
        );

        // Mid-day intraday Replay (`03:59:59 UTC` on day 140) must preserve DEF-001 across ALL 1D
        // consumers (`snapshot`, `market_breadth_bb`, `nine_ball_rotation`, `unadj_map`) by anchoring
        // strictly to completed day 139 — even if day 140's EOD unadjusted close crashes to 1,000 VND!
        store
            .upsert_bars(
                &SeriesKey::new(
                    &SymbolKey::new("HOSE", "FPT").unwrap(),
                    Interval::D1,
                    Adjustment::Unadjusted,
                ),
                &[OhlcvBar::new(
                    fpt_bars[hist_idx].timestamp,
                    1_000.0,
                    1_000.0,
                    1_000.0,
                    1_000.0,
                    1_500_000.0,
                )],
                "tradingview",
                None,
            )
            .unwrap();
        let intraday_cutoff_secs = open_secs + 4 * 3_600 - 1;
        let res_intraday = compute_market_breadth_rrg_inner(
            &store,
            &tier_cache,
            "PIT_DT1".to_owned(),
            None,
            Some(intraday_cutoff_secs),
            true,
            std::time::Instant::now(),
        )
        .unwrap();
        let fpt_intraday = res_intraday
            .snapshot
            .rotations
            .iter()
            .find(|r| r.symbol == "FPT")
            .expect("FPT must remain DT1 and not leak day 140 EOD <10k raw_px crash during morning Replay");
        assert!(
            (fpt_intraday.last_close - fpt_bars[hist_idx - 1].close).abs() < 1e-6,
            "Intraday Replay before 1D close must anchor to completed bar[139] ({}), got {}",
            fpt_bars[hist_idx - 1].close,
            fpt_intraday.last_close
        );
        assert_eq!(
            res_intraday
                .market_breadth_bb
                .as_ref()
                .and_then(|bb| bb.evaluated_timestamp),
            Some(vni_bars[hist_idx - 1].timestamp / 1_000),
            "market_breadth_bb must also anchor to completed bar[139], never leaking bar[140] EOD during intraday Replay"
        );

        // Weekly (`1W`) Replay starting Monday `02:00:00Z` covers through Sunday `23:59:59Z` (including Friday `1D`, excluding next Monday `1D`)!
        let mon_02_utc = (vni_bars[140].timestamp / 1_000) + 7_200; // 2024-05-20T02:00:00Z (Monday)
        let w1_close_secs = resolve_replay_frontier_close_secs(Interval::W1, mon_02_utc);
        let res_w1 = compute_market_breadth_rrg_inner(
            &store,
            &tier_cache,
            "ALL_VN".to_owned(),
            None,
            Some(w1_close_secs),
            true,
            std::time::Instant::now(),
        )
        .unwrap();
        let fpt_w1 = res_w1
            .snapshot
            .rotations
            .iter()
            .find(|r| r.symbol == "FPT")
            .unwrap();
        assert!(
            (fpt_w1.last_close - fpt_bars[146].close).abs() < 1e-6,
            "1W Replay on week starting bar[140] must include completed week through bar[146] without leaking bar[147]"
        );
    }

    #[test]
    fn v432_rrg_shared_universe_cache_filters_hose_hnx_upcom_and_maps_icb_l2_l4_sectors() {
        let tmp = tempfile::tempdir().unwrap();
        let store = sumi_data::SqliteMarketStore::open(tmp.path().join("rrg_cache.db")).unwrap();
        let tier_cache = sumi_data::PitUniverseTierCache::new();

        let base_ms = 1_760_000_000_000_i64;
        let mk_bars = |base_px: f64, step: f64| -> Vec<OhlcvBar> {
            (0..60_i64)
                .map(|i| {
                    let px = base_px + (i as f64) * step;
                    OhlcvBar::new(
                        base_ms + i * 86_400_000,
                        px - step,
                        px + step * 2.0,
                        px - step * 1.5,
                        px,
                        800_000.0,
                    )
                })
                .collect()
        };

        // Seed VNINDEX + 1 HOSE (`NEWBANK` with ICB `8355` Ngân hàng outside static `QMV_SYMBOL_PROFILES`),
        // 1 HNX (`SHS`), and 1 UPCOM (`ACV`)
        let vni_sym = sumi_data::ResolvedSymbol::from_cafef_vn_ticker("HOSE", "VNINDEX", true);
        let mut hose_bank =
            sumi_data::ResolvedSymbol::from_cafef_vn_ticker("HOSE", "NEWBANK", false);
        hose_bank.icb_code = Some("8355".to_owned());
        hose_bank.icb_name = Some("Ngân hàng".to_owned());
        let hnx_sym = sumi_data::ResolvedSymbol::from_cafef_vn_ticker("HNX", "SHS", false);
        let upcom_sym = sumi_data::ResolvedSymbol::from_cafef_vn_ticker("UPCOM", "ACV", false);

        for (sym, bars) in [
            (vni_sym, mk_bars(1_220.0, 2.0)),
            (hose_bank, mk_bars(32_000.0, 180.0)),
            (hnx_sym, mk_bars(18_000.0, 90.0)),
            (upcom_sym, mk_bars(95_000.0, 350.0)),
        ] {
            let sk = SymbolKey::parse(&sym.ticker).unwrap();
            store.upsert_symbol(&sym).unwrap();
            store
                .upsert_bars(
                    &SeriesKey::new(&sk, Interval::D1, Adjustment::Splits),
                    &bars,
                    "test",
                    Some(true),
                )
                .unwrap();
        }

        let all_res = compute_market_breadth_rrg_inner(
            &store,
            &tier_cache,
            "ALL_VN".to_owned(),
            None,
            None,
            false,
            std::time::Instant::now(),
        )
        .unwrap();
        assert_eq!(all_res.snapshot.rotations.len(), 3);
        // `NEWBANK` (unknown to static profile, persisted ICB `8355`) MUST map to `BANKING` sector heatmap!
        assert!(
            all_res.sectors.iter().any(|g| {
                g.sector_code == QmvSector::Banking.code()
                    && g.stocks.iter().any(|t| t.symbol == "NEWBANK")
            }),
            "ICB L4 8355 symbol outside QMV_SYMBOL_PROFILES must map to Banking in RRG heatmap"
        );

        for (ex, expected_sym) in [("HOSE", "NEWBANK"), ("HNX", "SHS"), ("UPCOM", "ACV")] {
            let t0 = std::time::Instant::now();
            let ex_res = compute_market_breadth_rrg_inner(
                &store,
                &tier_cache,
                ex.to_owned(),
                None,
                None,
                false,
                t0,
            )
            .unwrap();
            assert!(
                t0.elapsed().as_millis() < 15,
                "Warm RRG scope `{ex}` from CachedRrgUniverseBase must run < 15ms"
            );
            assert_eq!(
                ex_res.snapshot.rotations.len(),
                1,
                "Exchange scope `{ex}` must strictly filter to 1 symbol, got {:?}",
                ex_res
                    .snapshot
                    .rotations
                    .iter()
                    .map(|r| &r.instrument_id)
                    .collect::<Vec<_>>()
            );
            assert_eq!(ex_res.snapshot.rotations[0].symbol, expected_sym);
        }

        invalidate_rrg_caches();
        let t_cold = std::time::Instant::now();
        let cold_pit = compute_market_breadth_rrg_inner(
            &store,
            &tier_cache,
            "PIT_DT1_DT2".to_owned(),
            None,
            None,
            false,
            t_cold,
        )
        .unwrap();
        assert_eq!(cold_pit.scope, "PIT_DT1_DT2");

        let t_warm = std::time::Instant::now();
        let warm_pit = compute_market_breadth_rrg_inner(
            &store,
            &tier_cache,
            "PIT_DT1_DT2".to_owned(),
            None,
            None,
            false,
            t_warm,
        )
        .unwrap();
        assert!(
            t_warm.elapsed().as_millis() < 50,
            "Warm PIT_DT1_DT2 RRG response must resolve < 50ms"
        );
        assert_eq!(warm_pit.scope, "PIT_DT1_DT2");

        // Downward epoch invalidation from `state` / `market` clears cached entries on next read without cyclic imports
        assert!(!rrg_response_cache().lock().unwrap().is_empty());
        crate::state::bump_rrg_cache_epoch();
        sync_rrg_caches_to_current_epoch();
        assert!(rrg_response_cache().lock().unwrap().is_empty());
        assert!(rrg_universe_base_cache().lock().unwrap().is_empty());
    }
}
