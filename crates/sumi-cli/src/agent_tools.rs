//! 19 Bounded (`< 6 KB`) `Sumi Agent` Quantitative & Personal Coach MCP Tools (`24` total MCP tools
//! with the `5` legacy `KT01` workstation tools) + Autonomous Dojo Sparring &
//! `Human vs. Sumi Agent` Twin-Track Arena (`Milestones M6 & M7`).
//!
//! Shared deterministically between `sumi mcp` (`crates/sumi-cli/src/mcp.rs`) and Tauri Desktop
//! (`crates/sumi-desktop/src/commands/agent.rs`).

use std::collections::HashSet;
use std::path::Path;

use chrono::{Datelike, NaiveDate, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sumi_agent_acp::{AgentActionChipDto, OfflineAdvisorContext};
use sumi_agent_memory::{
    AgentDecisionRecord, AgentLessonRecord, AgentSettledOutcomeRecord, SumiAgentMemoryStore,
    WfoValidationInput, default_agent_brain_dir,
};
use sumi_core::backtest::{
    AutonomousSimConfig, AutonomousSymbolInput, AutonomousTraderSim, BacktestConfig,
    BacktestRunOptions, PitFundamentalObs, QmvRealDailyObs, SixPartInventoryConfig,
    StrategyPresetKind, TwoWayDerivativesConfig, WalkForwardConfig, compute_mfe_optimal_r_table,
    run_backtest_with_options, run_qmv_pa_ablation_study, run_six_part_inventory_sim,
    run_two_way_derivatives_s11, run_walk_forward_validation,
};
use sumi_core::data::{Timeframe, aggregate_ohlcv};
use sumi_core::dojo::{
    DojoDisciplineScorecard, DojoScenarioTheme, evaluate_dojo_discipline_score,
    find_dojo_scenario_cuts,
};
use sumi_core::fox_dna::{
    apply_live_cand_q_gates_to_diagnosis, compute_fox_dna_profile_with_taxonomy,
    evaluate_live_u6_pit_bctc_gate_with_context, evaluate_qmv_pa_unified_diagnosis_with_taxonomy,
    infer_live_equity_money_tier,
};
use sumi_core::journal::{
    ExchangeVenue, NukidaEntryTriggerKind, NukidaFactorAuditRecord, TradePlanInput, VnPriceUnit,
    compute_nukida_quarantined_journal_stats, compute_qmv_tranche_tickets, compute_trade_plan,
};
use sumi_core::model::Candle;
use sumi_core::scanner::qmv_breadth::QmvUniverseSymbolFeed;
use sumi_core::scanner::{
    MarketExposureCeiling, PitQuarterConfig, PitQuarterlyUniverseTable, PitUniverseFeedInput,
    QmvMoneyTier, QmvSector, QmvSectorGroup, compute_qmv_topdown_radar_with_vnindex,
    detect_bo_cung_manipulation, lookup_qmv_profile, resolve_live_pit_dt1_dt2_tiers,
    resolve_vn_sector_and_group,
};
use sumi_core::trading::{ClosedTrade, FillReason, PositionSide};
use sumi_data::{
    Adjustment, BarQueryMode, Interval, OhlcvBar, SeriesKey, SqliteMarketStore, SymbolKey,
    infer_vn_exchange_for_ticker,
};
use sumi_yumeko_bridge::{
    YumekoReadOnlyBridge, evaluate_market_store_corporate_safety, vn_as_of_end_of_day_ms,
};
use uuid::Uuid;

use crate::default_market_db_path;

/// Strict `< 6 KB` (`6,000` bytes) wire budget for every `Sumi Agent` MCP tool payload.
pub const MAX_AGENT_MCP_BYTES: usize = 6_000;

#[inline]
fn is_blind_lock_active() -> bool {
    std::env::var("SUMI_BLIND_LOCK")
        .ok()
        .is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes"))
}

// ============================================================================
// Shared Helpers
// ============================================================================

pub fn parse_symbol_key_flexible(raw: &str) -> Result<SymbolKey, String> {
    let trimmed = raw.trim().to_ascii_uppercase();
    if trimmed.is_empty() {
        return Err("Thiếu tham số `symbol` / `ticker`".to_owned());
    }
    if trimmed.contains(':') {
        SymbolKey::parse(&trimmed).map_err(|e| e.to_string())
    } else if trimmed.starts_with("VN30F") {
        SymbolKey::new("HNX", "VN30F1!").map_err(|e| e.to_string())
    } else {
        let is_idx = matches!(
            trimmed.as_str(),
            "VNINDEX" | "VN30" | "HNXINDEX" | "HNX30" | "UPCOMINDEX" | "VNXALL"
        );
        let ex = infer_vn_exchange_for_ticker(&trimmed, is_idx);
        SymbolKey::new(ex, &trimmed).map_err(|e| e.to_string())
    }
}

pub fn parse_preset_flexible(raw: &str) -> StrategyPresetKind {
    match raw.trim().to_ascii_lowercase().as_str() {
        "sumi_v4"
        | "m2_m3"
        | "sumi_v4_m2_m3"
        | "sumi_v4_pa_vp_vpa"
        | "cand_v4_1_pa_flipzone_vp"
        | "sumiv4paflipzonevp" => StrategyPresetKind::SumiV4PaFlipzoneVp,
        "s1" | "qmv_s1" | "qmvsupportvpa" => StrategyPresetKind::QmvSupportVpa,
        "s2" | "qmv_s2" | "qmvsafebottomdiv" => StrategyPresetKind::QmvSafeBottomDiv,
        "s3" | "qmv_s3" | "qmvichimokuv7" => StrategyPresetKind::QmvIchimokuV7,
        "s4" | "qmv_s4" | "qmvdualcycleflow" => StrategyPresetKind::QmvDualCycleFlow,
        "s5" | "qmv_s5" | "qmvcongestionbreakout" => StrategyPresetKind::QmvCongestionBreakout,
        "s6" | "qmv_s6" | "qmvmultigateconfluence" => StrategyPresetKind::QmvMultiGateConfluence,
        "s7" | "qmv_s7" | "qmvtrendpullbackbb15" => StrategyPresetKind::QmvTrendPullbackBb15,
        "s8" | "qmv_s8" | "qmvbreakoutretest2a2" => StrategyPresetKind::QmvBreakoutRetest2A2,
        "s9" | "pa_s9" | "pamediopullbackchoch" => StrategyPresetKind::PaMedioPullbackChoch,
        "s10" | "unified_s10" | "tam_hop" | "unifiedtamhop123bo" => {
            StrategyPresetKind::UnifiedTamHop123Bo
        }
        "s11" | "pa_s11" | "patwowayderivatives" => StrategyPresetKind::PaTwoWayDerivatives,
        "sma_ema" | "smaematrendcross" => StrategyPresetKind::SmaEmaTrendCross,
        "rsi" | "rsimeanreversion" => StrategyPresetKind::RsiMeanReversion,
        "macd" | "macdmomentum" => StrategyPresetKind::MacdMomentum,
        "bb_squeeze" | "bollingersqueezebreakout" => StrategyPresetKind::BollingerSqueezeBreakout,
        "donchian_atr" | "donchianatrbreakout" => StrategyPresetKind::DonchianAtrBreakout,
        _ => StrategyPresetKind::SumiV4PaFlipzoneVp,
    }
}

pub fn playbook_short_code(p: StrategyPresetKind) -> &'static str {
    match p {
        StrategyPresetKind::SumiV4PaFlipzoneVp => "SUMI_V4",
        StrategyPresetKind::QmvSupportVpa => "S1",
        StrategyPresetKind::QmvSafeBottomDiv => "S2",
        StrategyPresetKind::QmvIchimokuV7 => "S3",
        StrategyPresetKind::QmvDualCycleFlow => "S4",
        StrategyPresetKind::QmvCongestionBreakout => "S5",
        StrategyPresetKind::QmvMultiGateConfluence => "S6",
        StrategyPresetKind::QmvTrendPullbackBb15 => "S7",
        StrategyPresetKind::QmvBreakoutRetest2A2 => "S8",
        StrategyPresetKind::PaMedioPullbackChoch => "S9",
        StrategyPresetKind::UnifiedTamHop123Bo => "S10",
        StrategyPresetKind::PaTwoWayDerivatives => "S11",
        other => other.short_label(),
    }
}

pub fn venue_for_symbol(sym: &SymbolKey) -> (ExchangeVenue, f64, bool) {
    let up = sym.symbol.to_ascii_uppercase();
    if up.starts_with("VN30F") || up.ends_with("F1!") {
        (ExchangeVenue::Vn30Futures, 0.07, true)
    } else if matches!(
        sym.exchange.as_str(),
        "BINANCE" | "BYBIT" | "OKX" | "CRYPTO"
    ) || up.ends_with("USDT")
    {
        (ExchangeVenue::CryptoSpotPerp, 0.0, true)
    } else if sym.exchange == "HNX" {
        (ExchangeVenue::Hnx, 0.10, false)
    } else if sym.exchange == "UPCOM" {
        (ExchangeVenue::Upcom, 0.15, false)
    } else {
        (ExchangeVenue::Hose, 0.07, false)
    }
}

fn open_market_store(override_path: Option<&Path>) -> Option<SqliteMarketStore> {
    let path = override_path
        .map(Path::to_path_buf)
        .unwrap_or_else(default_market_db_path);
    path.is_file()
        .then(|| SqliteMarketStore::open_readonly(&path).ok())
        .flatten()
}

pub fn load_causal_candles(
    store: Option<&SqliteMarketStore>,
    sym: &SymbolKey,
    interval_str: &str,
    as_of: Option<&str>,
    max_bars: usize,
) -> (Vec<Candle>, Option<f64>) {
    let iv = interval_str.parse::<Interval>().unwrap_or(Interval::D1);
    let cutoff_ms = as_of.and_then(vn_as_of_end_of_day_ms);
    let query_mode = match cutoff_ms {
        Some(cut) => BarQueryMode::Forward {
            before_ms: cut.saturating_add(1),
        },
        None => BarQueryMode::Init,
    };

    let target_fetch = max_bars.max(200);
    let mut bars: Vec<OhlcvBar> = store
        .and_then(|st| {
            let mut primary = st
                .query_bars(
                    &SeriesKey::new(sym, iv, Adjustment::Splits),
                    query_mode,
                    target_fetch,
                )
                .ok()
                .map(|p| p.bars)
                .unwrap_or_default();
            if iv == Interval::D1
                && primary.len() < target_fetch
                && matches!(sym.exchange.as_str(), "HOSE" | "HNX" | "UPCOM")
                && !sumi_data::ResolvedSymbol::is_vn_market_index_symbol(&sym.symbol)
                && !sym.symbol.starts_with("VN30F")
                && (primary.len() < 120
                    || sumi_data::personal_gateway::KNOWN_HOSE_MIGRATED_TICKERS
                        .contains(&sym.symbol.as_str()))
            {
                let mut stitched =
                    sumi_data::query_stitched_d1_bars_readonly(st, sym, Adjustment::Splits, 5_000);
                if let Some(cut) = cutoff_ms {
                    stitched.retain(|b| b.timestamp <= cut);
                }
                if stitched.len() > primary.len() {
                    primary = stitched;
                }
            }
            (!primary.is_empty()).then_some(primary)
        })
        .unwrap_or_default();

    if bars.is_empty()
        && iv == Interval::W1
        && let Some(st) = store
        && let Ok(d1) = st.query_bars(
            &SeriesKey::new(sym, Interval::D1, Adjustment::Splits),
            query_mode,
            1_500,
        )
    {
        let d1_c: Vec<Candle> = d1
            .bars
            .iter()
            .filter(|b| cutoff_ms.is_none_or(|cut| b.timestamp <= cut))
            .map(|b| b.to_core_candle(Interval::D1))
            .collect();
        if let Ok(w1_c) = aggregate_ohlcv(&d1_c, Timeframe::D1, Timeframe::W1) {
            return (w1_c, None);
        }
    }

    if let Some(cut) = cutoff_ms {
        bars.retain(|b| b.timestamp <= cut);
    }
    if bars.len() > max_bars {
        bars = bars.split_off(bars.len() - max_bars);
    }

    let unadj_close = store.and_then(|st| {
        st.query_bars(
            &SeriesKey::new(sym, Interval::D1, Adjustment::Unadjusted),
            query_mode,
            5,
        )
        .ok()
        .and_then(|p| {
            p.bars
                .into_iter()
                .rfind(|b| cutoff_ms.is_none_or(|cut| b.timestamp <= cut))
                .map(|b| b.close)
        })
    });

    let candles = bars.iter().map(|b| b.to_core_candle(iv)).collect();
    (candles, unadj_close)
}

fn load_causal_unadjusted_d1_from_store(
    store: Option<&SqliteMarketStore>,
    sym: &SymbolKey,
    as_of: Option<&str>,
    max_timestamp_sec: Option<i64>,
    max_bars: usize,
) -> Option<std::sync::Arc<Vec<Candle>>> {
    let st = store?;
    let cutoff_ms = as_of.and_then(vn_as_of_end_of_day_ms);
    let query_mode = match cutoff_ms {
        Some(cut) => BarQueryMode::Forward {
            before_ms: cut.saturating_add(1),
        },
        None => BarQueryMode::Init,
    };
    let mut bars = st
        .query_bars(
            &SeriesKey::new(sym, Interval::D1, Adjustment::Unadjusted),
            query_mode,
            max_bars.max(8_000),
        )
        .ok()?
        .bars;
    if let Some(cut) = cutoff_ms {
        bars.retain(|b| b.timestamp <= cut);
    }
    if bars.len() > max_bars {
        bars = bars.split_off(bars.len() - max_bars);
    }
    let candles: Vec<Candle> = bars
        .iter()
        .map(|b| b.to_core_candle(Interval::D1))
        .filter(|c| max_timestamp_sec.is_none_or(|mx| c.timestamp <= mx))
        .collect();
    (!candles.is_empty()).then(|| std::sync::Arc::new(candles))
}

fn load_causal_vnindex_d1_from_store(
    store: Option<&SqliteMarketStore>,
    as_of: Option<&str>,
    max_timestamp_sec: Option<i64>,
) -> Option<std::sync::Arc<Vec<Candle>>> {
    let st = store?;
    let vni_sym = SymbolKey::new("HOSE", "VNINDEX").ok()?;
    let (mut vni, _) = load_causal_candles(Some(st), &vni_sym, "1D", as_of, 8_000);
    if let Some(mx) = max_timestamp_sec {
        vni.retain(|c| c.timestamp <= mx);
    }
    (!vni.is_empty()).then(|| std::sync::Arc::new(vni))
}

pub fn attach_vn_daily_context_from_store(
    store: Option<&SqliteMarketStore>,
    sym: &SymbolKey,
    tf: Timeframe,
    candles: &[Candle],
    as_of: Option<&str>,
    cfg: &mut BacktestConfig,
) {
    if !cfg.enforce_vn_microstructure {
        return;
    }
    let max_ts = candles.last().map(|c| c.timestamp);
    cfg.benchmark_non_downtrend_days = load_vnindex_non_downtrend_days_from_store(store, as_of);
    if tf == Timeframe::D1 {
        cfg.benchmark_candles = load_causal_vnindex_d1_from_store(store, as_of, max_ts);
        cfg.raw_unadjusted_candles =
            load_causal_unadjusted_d1_from_store(store, sym, as_of, max_ts, 8_000);
    }
}

/// Computes causal `HOSE:VNINDEX` non-downtrend UTC day indices (`timestamp.div_euclid(86_400)`)
/// matching `sumi-desktop/src/commands/backtest.rs` (`v3.2.1` Fix #1 in `agent_tools.rs`).
pub fn load_vnindex_non_downtrend_days_from_store(
    store: Option<&SqliteMarketStore>,
    as_of: Option<&str>,
) -> Option<std::sync::Arc<std::collections::BTreeSet<i64>>> {
    let st = store?;
    let vni_sym = SymbolKey::new("HOSE", "VNINDEX").ok()?;
    let (vni_candles, _) = load_causal_candles(Some(st), &vni_sym, "1D", as_of, 4_000);
    if vni_candles.len() < 60 {
        return None;
    }
    let regimes = sumi_core::scanner::compute_regime_series(&vni_candles);
    let mut set = std::collections::BTreeSet::new();
    for (c, reg) in vni_candles.iter().zip(regimes) {
        if reg != sumi_core::scanner::MarketRegime::Downtrend
            && reg != sumi_core::scanner::MarketRegime::InsufficientHistory
        {
            set.insert(c.timestamp.div_euclid(86_400));
        }
    }
    Some(std::sync::Arc::new(set))
}

type NineBallSnapTuple = (
    String,
    bool,
    String,
    Option<bool>,
    Option<f64>,
    Option<bool>,
);
type NineBallAndTacticalEntry = (
    NineBallSnapTuple,
    Option<sumi_core::scanner::MarketTacticalPhaseSnapshotV1>,
);
type NineBallCacheKey = (String, String, String);
type NineBallCacheMap = std::collections::HashMap<NineBallCacheKey, NineBallAndTacticalEntry>;

const NINE_BALL_DISK_CACHE_FILE: &str = ".nine_ball_snapshot_cache_v1.json";
const NINE_BALL_DISK_CACHE_MAX_ENTRIES: usize = 6;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct NineBallDiskCacheV1 {
    entries: Vec<((String, String), NineBallAndTacticalEntry)>,
}

fn live_nine_ball_cache() -> &'static std::sync::Mutex<NineBallCacheMap> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<NineBallCacheMap>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// Clears and shrinks the in-RAM `9-Ball` + `MarketTacticalPhase` snapshot cache (`[P0-08]`).
pub fn clear_live_nine_ball_ram_cache() {
    if let Ok(mut guard) = live_nine_ball_cache().lock() {
        guard.clear();
        guard.shrink_to_fit();
    }
}

fn resolve_nine_ball_disk_cache_path(st: &SqliteMarketStore) -> Option<std::path::PathBuf> {
    let parent = st.path().parent()?;
    let bd = parent.join("agent_brain");
    bd.is_dir().then(|| bd.join(NINE_BALL_DISK_CACHE_FILE))
}

/// Fast `< 0.1ms` D1-only candles watermark combining `series_meta` `1D` (`MAX(latest_ms):SUM(bar_count)`)
/// with `HOSE:VNINDEX` `1D` tail `(last_ts, last_close_bits, last_vol_bits, len)`.
/// Immune to intraday `1m/5m/15m/1h` `-wal` writes while immediately invalidating on any new `1D` bar
/// or same-day `15:05 EOD` close/volume update.
#[must_use]
pub fn compute_d1_candles_watermark(
    st: &SqliteMarketStore,
    as_of_cutoff_ms: Option<i64>,
) -> String {
    let base_wm = st
        .d1_candles_watermark_as_of(as_of_cutoff_ms)
        .unwrap_or_else(|_| "0:0".to_owned());
    let qmode = match as_of_cutoff_ms {
        Some(cut) => BarQueryMode::Forward {
            before_ms: cut.saturating_add(1),
        },
        None => BarQueryMode::Init,
    };
    let mut vni_sig = String::new();
    for cand in ["HOSE:VNINDEX", "INDEX:VNINDEX"] {
        if let Ok(sk) = SymbolKey::parse(cand)
            && let Ok(page) = st.query_bars(
                &SeriesKey::new(&sk, Interval::D1, Adjustment::Splits),
                qmode,
                5,
            )
            && let Some(last_b) = page.bars.last()
        {
            vni_sig = format!(
                "{}:{:016x}:{:016x}:{}",
                last_b.timestamp,
                last_b.close.to_bits(),
                last_b.volume.to_bits(),
                page.bars.len()
            );
            break;
        }
    }
    format!("{base_wm}|{vni_sig}")
}

/// Evaluates causal `QMV 9-Ball` Exposure Ceiling (`0/3..3/3`), `"Đổi gác"` alert, sentiment,
/// `HOSE:VNINDEX` trend state (`vnindex_uptrend`), and `BBS20` (`bbs20_pct`) over the unified
/// `PIT DT1 + DT2` cash-equity universe.
#[must_use]
pub fn evaluate_live_nine_ball_snapshot(
    store: Option<&SqliteMarketStore>,
    as_of: Option<&str>,
) -> (String, bool, String, Option<bool>, Option<f64>) {
    let (c, g, s, u, b, _) = evaluate_live_nine_ball_snapshot_v2(store, as_of);
    (c, g, s, u, b)
}

/// `v3.3.1` extended causal `9-Ball` snapshot returning `(ceiling_code, guard_change_alert,
/// sentiment_code, vnindex_uptrend, bbs20_pct, index_breadth_divergence)` for 100% `CAND_Q`
/// (`U3 + U6 + U7 + BBS20 88%`) Single-Brain parity across `Copilot`, `MCP`, `KT01`, and `Backtest`.
#[must_use]
pub fn evaluate_live_nine_ball_snapshot_v2(
    store: Option<&SqliteMarketStore>,
    as_of: Option<&str>,
) -> NineBallSnapTuple {
    evaluate_live_nine_ball_and_tactical_phase(store, as_of).0
}

/// Fast `< 0.2ms`, `0-MB` read-only lookup returning a cached `MarketTacticalPhaseSnapshotV1` from
/// `live_nine_ball_cache` or `.nine_ball_snapshot_cache_v1.json` without triggering a full-universe
/// 1,537-symbol cold rebuild (`[P0-08]`).
#[must_use]
pub fn peek_cached_nine_ball_tactical_phase(
    store: Option<&SqliteMarketStore>,
    as_of: Option<&str>,
) -> Option<sumi_core::scanner::MarketTacticalPhaseSnapshotV1> {
    let st = store?;
    if !st.path().is_file() {
        return None;
    }
    let as_of_clean = as_of.map(str::trim).filter(|s| !s.is_empty());
    let cutoff_ms = as_of_clean.and_then(vn_as_of_end_of_day_ms);
    let d1_wm = compute_d1_candles_watermark(st, cutoff_ms);
    let wm_head_ms = d1_wm
        .split(':')
        .next()
        .and_then(|s| s.parse::<i64>().ok())
        .filter(|&v| v > 0);
    let wm_latest_ymd = wm_head_ms.map(|ms| format_ts_sec_ymd(ms.div_euclid(1_000)));
    let as_of_key = match (as_of_clean, wm_latest_ymd.as_deref()) {
        (Some(req_ymd), Some(wm_ymd)) if req_ymd >= wm_ymd => "LATEST".to_owned(),
        (Some(req_ymd), _) => req_ymd.to_owned(),
        (None, _) => "LATEST".to_owned(),
    };
    let disk_key = (d1_wm.clone(), as_of_key.clone());
    let cache_key = (
        st.path().display().to_string(),
        d1_wm.clone(),
        as_of_key.clone(),
    );
    if let Ok(guard) = live_nine_ball_cache().lock()
        && let Some(hit) = guard.get(&cache_key)
    {
        return hit.1.clone();
    }
    let disk_cache_path = resolve_nine_ball_disk_cache_path(st)?;
    let raw = std::fs::read_to_string(disk_cache_path).ok()?;
    let parsed = serde_json::from_str::<NineBallDiskCacheV1>(&raw).ok()?;
    parsed
        .entries
        .into_iter()
        .find(|(k, _)| {
            k == &disk_key
                || (as_of_key == "LATEST"
                    && k.0 == d1_wm
                    && wm_latest_ymd
                        .as_deref()
                        .is_some_and(|wm_ymd| k.1 == "LATEST" || k.1.as_str() >= wm_ymd))
        })
        .and_then(|(_, hit)| hit.1)
}

/// `v4.3` cached evaluation returning both the 6-tuple `NineBallSnapTuple` and the causal
/// 5-Phase `MarketTacticalPhaseSnapshotV1` from a single pass over `sumi_market.db`.
#[must_use]
pub fn evaluate_live_nine_ball_and_tactical_phase(
    store: Option<&SqliteMarketStore>,
    as_of: Option<&str>,
) -> (
    NineBallSnapTuple,
    Option<sumi_core::scanner::MarketTacticalPhaseSnapshotV1>,
) {
    let Some(st) = store else {
        return (
            (
                "2/3".to_owned(),
                false,
                "NEUTRAL".to_owned(),
                None,
                None,
                None,
            ),
            None,
        );
    };
    let as_of_clean = as_of.map(str::trim).filter(|s| !s.is_empty());
    let cutoff_ms = as_of_clean.and_then(vn_as_of_end_of_day_ms);
    let can_cache = st.path().is_file();
    let d1_wm = if can_cache {
        compute_d1_candles_watermark(st, cutoff_ms)
    } else {
        String::new()
    };
    let wm_head_ms = d1_wm
        .split(':')
        .next()
        .and_then(|s| s.parse::<i64>().ok())
        .filter(|&v| v > 0);
    let wm_latest_ymd = wm_head_ms.map(|ms| format_ts_sec_ymd(ms.div_euclid(1_000)));
    // Normalize weekend/holiday/morning wall-clock `as_of` dates (`req_ymd >= wm_ymd`) to `"LATEST"`
    // because `sumi_market.db` contains zero `1D` bars newer than `wm_ymd`, preventing ~19s cold-boot
    // disk cache misses on Saturdays, Sundays, holidays, and pre-15:10 weekday mornings!
    let as_of_key = match (as_of_clean, wm_latest_ymd.as_deref()) {
        (Some(req_ymd), Some(wm_ymd)) if req_ymd >= wm_ymd => "LATEST".to_owned(),
        (Some(req_ymd), _) => req_ymd.to_owned(),
        (None, _) => "LATEST".to_owned(),
    };
    let disk_key = (d1_wm.clone(), as_of_key.clone());
    let cache_key = (
        st.path().display().to_string(),
        d1_wm.clone(),
        as_of_key.clone(),
    );
    if can_cache
        && let Ok(guard) = live_nine_ball_cache().lock()
        && let Some(hit) = guard.get(&cache_key)
    {
        return hit.clone();
    }
    let disk_cache_path = if can_cache {
        resolve_nine_ball_disk_cache_path(st)
    } else {
        None
    };
    if let Some(ref p) = disk_cache_path
        && let Ok(raw) = std::fs::read_to_string(p)
        && let Ok(parsed) = serde_json::from_str::<NineBallDiskCacheV1>(&raw)
        && let Some((_, hit)) = parsed.entries.into_iter().find(|(k, _)| {
            k == &disk_key
                || (as_of_key == "LATEST"
                    && k.0 == d1_wm
                    && wm_latest_ymd
                        .as_deref()
                        .is_some_and(|wm_ymd| k.1 == "LATEST" || k.1.as_str() >= wm_ymd))
        })
    {
        if let Ok(mut guard) = live_nine_ball_cache().lock() {
            if guard.len() >= 16 {
                guard.clear();
            }
            guard.insert(cache_key, hit.clone());
        }
        return hit;
    }

    static NINE_BALL_COMPUTE_MUTEX: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _compute_guard = NINE_BALL_COMPUTE_MUTEX
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if can_cache
        && let Ok(guard) = live_nine_ball_cache().lock()
        && let Some(hit) = guard.get(&cache_key)
    {
        return hit.clone();
    }

    let cutoff_sec = cutoff_ms.map(|ms| ms.div_euclid(1_000));
    let query_mode = match cutoff_ms {
        Some(cut) => BarQueryMode::Forward {
            before_ms: cut.saturating_add(1),
        },
        None => BarQueryMode::Init,
    };
    let use_historical_pit = as_of_clean.is_some_and(|d| d < "2026-01-01");

    // Resolve `PitUniverseTierCache` FIRST (streaming 32-symbol chunks) so surviving PIT tier
    // caches sit at the bottom of the heap instead of above `1,537` temporary `QuickSym` vectors (`[P0-08]`)!
    let pre_dyn_tiers =
        sumi_data::PitUniverseTierCache::global().resolve_live_tiers_at(st, cutoff_sec);
    st.shrink_sqlite_memory();
    sumi_data::release_unused_allocator_pages();

    let unadj_map = st
        .load_vn_unadjusted_close_map(cutoff_ms)
        .unwrap_or_default();

    let mut eligible_syms = Vec::with_capacity(1_600);
    for s in st.search_local_symbols("", None, 2_500).unwrap_or_default() {
        if !matches!(s.exchange.as_str(), "HOSE" | "HNX" | "UPCOM")
            || s.market_type == "index"
            || s.market_type == "futures"
            || s.symbol.starts_with("VN30F")
            || s.symbol.ends_with("F1!")
            || sumi_data::cafef_importer::is_vn_covered_warrant_ticker(&s.symbol)
            || sumi_data::cafef_importer::is_vn_etf_or_fund_ticker(&s.symbol)
        {
            continue;
        }
        if let Ok(key) = SymbolKey::parse(&s.ticker) {
            eligible_syms.push((key, s.ticker, s.symbol));
        }
    }

    struct QuickSym {
        symbol: String,
        group: QmvSectorGroup,
        tier: QmvMoneyTier,
        raw_px: Option<f64>,
        candles: Vec<Candle>,
        raw_candles: Vec<Candle>,
    }
    let need_fallback_raw_candles = pre_dyn_tiers.is_none();
    let mut owned = Vec::with_capacity(eligible_syms.len().min(1_600));
    let mut chunk_keys = Vec::with_capacity(32);
    for chunk in eligible_syms.chunks(32) {
        chunk_keys.clear();
        for (k, _, _) in chunk {
            chunk_keys.push(k.clone());
        }
        let mut splits_chunk = st
            .load_d1_bars_for_keys_chunk(&chunk_keys, Adjustment::Splits, cutoff_ms, 240)
            .unwrap_or_default();
        let mut unadj_chunk = if use_historical_pit && need_fallback_raw_candles {
            st.load_d1_bars_for_keys_chunk(&chunk_keys, Adjustment::Unadjusted, cutoff_ms, 120)
                .unwrap_or_default()
        } else {
            std::collections::HashMap::new()
        };

        for (key, ticker, symbol) in chunk {
            let tk_key = key.ticker();
            let Some(bars) = splits_chunk.remove(&tk_key) else {
                continue;
            };
            if bars.len() < 25 {
                continue;
            }
            let sym_up = symbol.to_ascii_uppercase();
            let prof = lookup_qmv_profile(&sym_up);
            let (fallback_grp, _) = resolve_vn_sector_and_group(&sym_up);
            let grp = prof
                .map(|p| sector_group_for_qmv(p.sector))
                .unwrap_or(fallback_grp);
            let mut candles: Vec<Candle> = bars
                .iter()
                .map(sumi_data::OhlcvBar::to_core_candle_unlabeled)
                .collect();
            candles.shrink_to_fit();

            let mut raw_candles: Vec<Candle> = if use_historical_pit && need_fallback_raw_candles {
                unadj_chunk
                    .remove(&tk_key)
                    .unwrap_or_default()
                    .iter()
                    .map(sumi_data::OhlcvBar::to_core_candle_unlabeled)
                    .collect()
            } else {
                Vec::new()
            };
            let raw_px = unadj_map
                .get(ticker)
                .or_else(|| unadj_map.get(&sym_up))
                .copied()
                .or_else(|| raw_candles.last().map(|b| b.close));
            if need_fallback_raw_candles
                && raw_candles.is_empty()
                && let (Some(rpx), Some(last_c)) = (raw_px, candles.last())
                && rpx > 0.0
            {
                raw_candles.push(Candle {
                    open: rpx,
                    high: rpx,
                    low: rpx,
                    close: rpx,
                    ..last_c.clone()
                });
            }
            raw_candles.shrink_to_fit();

            let mut eff_tier = prof.map_or(QmvMoneyTier::Dt3, |p| p.money_tier);
            if raw_px.is_some_and(|rpx| rpx > 0.0 && rpx < 10_000.0)
                && matches!(eff_tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2)
            {
                eff_tier = QmvMoneyTier::Dt3;
            }
            owned.push(QuickSym {
                symbol: symbol.clone(),
                group: grp,
                tier: eff_tier,
                raw_px,
                candles,
                raw_candles,
            });
        }
        drop(splits_chunk);
        drop(unadj_chunk);
        st.shrink_sqlite_memory();
        sumi_data::release_unused_allocator_pages();
    }
    drop(eligible_syms);
    drop(unadj_map);
    st.shrink_sqlite_memory();
    sumi_data::release_unused_allocator_pages();
    if owned.len() < 15 {
        return (
            (
                "2/3".to_owned(),
                false,
                "SPARSE_DB".to_owned(),
                None,
                None,
                None,
            ),
            None,
        );
    }
    if let Some(dyn_tiers) = pre_dyn_tiers {
        for o in &mut owned {
            if let Some(&(t, _)) = dyn_tiers.get(&o.symbol.to_ascii_uppercase()) {
                o.tier = t;
            } else if use_historical_pit {
                o.tier = QmvMoneyTier::Dt3;
            }
            if o.raw_px.is_some_and(|p| p > 0.0 && p < 10_000.0)
                && matches!(o.tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2)
            {
                o.tier = QmvMoneyTier::Dt3;
            }
        }
    } else if use_historical_pit && let Some(cut_s) = cutoff_sec {
        let pit_feeds: Vec<PitUniverseFeedInput<'_>> = owned
            .iter()
            .map(|o| PitUniverseFeedInput {
                symbol: &o.symbol,
                adjusted_candles: &o.candles,
                raw_unadjusted_candles: (!o.raw_candles.is_empty())
                    .then_some(o.raw_candles.as_slice()),
            })
            .collect();
        let pit_tbl = PitQuarterlyUniverseTable::build(&pit_feeds, PitQuarterConfig::default());
        for o in &mut owned {
            o.tier = pit_tbl.tier_at(&o.symbol, cut_s);
            if o.raw_px.is_some_and(|p| p > 0.0 && p < 10_000.0)
                && matches!(o.tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2)
            {
                o.tier = QmvMoneyTier::Dt3;
            }
        }
    } else if owned.len() >= 100 {
        let pit_feeds: Vec<PitUniverseFeedInput<'_>> = owned
            .iter()
            .map(|o| PitUniverseFeedInput {
                symbol: &o.symbol,
                adjusted_candles: &o.candles,
                raw_unadjusted_candles: (!o.raw_candles.is_empty())
                    .then_some(o.raw_candles.as_slice()),
            })
            .collect();
        let dyn_tiers = resolve_live_pit_dt1_dt2_tiers(&pit_feeds, cutoff_sec);
        for o in &mut owned {
            if let Some(&(t, _)) = dyn_tiers.get(&o.symbol.to_ascii_uppercase()) {
                o.tier = t;
            }
            if o.raw_px.is_some_and(|p| p > 0.0 && p < 10_000.0)
                && matches!(o.tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2)
            {
                o.tier = QmvMoneyTier::Dt3;
            }
        }
    }
    let vni_candles: Vec<Candle> = SymbolKey::new("HOSE", "VNINDEX")
        .ok()
        .and_then(|vk| {
            st.query_bars(
                &SeriesKey::new(&vk, Interval::D1, Adjustment::Splits),
                query_mode,
                240,
            )
            .ok()
        })
        .map(|p| {
            p.bars
                .iter()
                .map(|b| b.to_core_candle(Interval::D1))
                .collect()
        })
        .unwrap_or_default();
    let feeds: Vec<QmvUniverseSymbolFeed<'_>> = owned
        .iter()
        .map(|o| QmvUniverseSymbolFeed {
            symbol: &o.symbol,
            sector_group: o.group,
            money_tier: o.tier,
            raw_unadjusted_close: o.raw_px,
            candles: &o.candles,
        })
        .collect();
    let (breadth, nine_ball) = compute_qmv_topdown_radar_with_vnindex(
        &feeds,
        (!vni_candles.is_empty()).then_some(vni_candles.as_slice()),
        cutoff_sec,
    );
    let mut pit_dt12_total = 0usize;
    let mut pit_dt12_above_sma50 = 0usize;
    for o in &owned {
        if matches!(o.tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2) && o.candles.len() >= 50 {
            pit_dt12_total += 1;
            let sma50 = o.candles[o.candles.len() - 50..]
                .iter()
                .map(|c| c.close)
                .sum::<f64>()
                / 50.0;
            if o.candles.last().is_some_and(|c| c.close >= sma50) {
                pit_dt12_above_sma50 += 1;
            }
        }
    }
    let pit_breadth_sma50_pct = if pit_dt12_total > 0 {
        Some((pit_dt12_above_sma50 as f64 / pit_dt12_total as f64) * 100.0)
    } else {
        Some(breadth.bbs50_pct)
    };
    let gearbox = sumi_core::indicators::compute_causal_market_slot_gearbox(
        (!vni_candles.is_empty()).then_some(vni_candles.as_slice()),
        pit_breadth_sma50_pct,
    );
    let tactical =
        sumi_core::scanner::classify_market_tactical_phase(gearbox, &breadth, &nine_ball);
    drop(feeds);
    drop(owned);
    drop(vni_candles);
    st.shrink_sqlite_memory();
    sumi_data::release_unused_allocator_pages();
    let out = (
        (
            breadth.exposure_ceiling.code().to_owned(),
            nine_ball.guard_change_red_alert,
            breadth.sentiment.code().to_owned(),
            breadth.vnindex_uptrend,
            Some(breadth.bbs20_pct),
            Some(breadth.index_breadth_divergence),
        ),
        Some(tactical),
    );
    if can_cache && let Ok(mut guard) = live_nine_ball_cache().lock() {
        if guard.len() >= 16 {
            guard.clear();
        }
        guard.insert(cache_key, out.clone());
    }
    if !st.is_readonly()
        && !is_mcp_readonly_mode()
        && !disk_key.0.is_empty()
        && let Some(ref p) = disk_cache_path
    {
        let mut disk = std::fs::read_to_string(p)
            .ok()
            .and_then(|s| serde_json::from_str::<NineBallDiskCacheV1>(&s).ok())
            .unwrap_or_default();
        disk.entries.retain(|(k, _)| k != &disk_key);
        disk.entries.insert(0, (disk_key, out.clone()));
        if disk.entries.len() > NINE_BALL_DISK_CACHE_MAX_ENTRIES {
            disk.entries.truncate(NINE_BALL_DISK_CACHE_MAX_ENTRIES);
        }
        if let Ok(serialized) = serde_json::to_string(&disk) {
            let should_write = std::fs::read(p)
                .map(|existing| existing != serialized.as_bytes())
                .unwrap_or(true);
            if should_write {
                let _ = std::fs::write(p, serialized);
            }
        }
    }
    out
}

/// Evaluates fast causal `QMV 9-Ball` Exposure Ceiling (`0/3..3/3`) & `"Đổi gác"` alert across the
/// unified `PIT DT1 + DT2` universe so `Sumi Agent` never advises single-stock buys in macro `0/3` regimes.
pub fn evaluate_fast_nine_ball_ceiling(
    store: Option<&SqliteMarketStore>,
    as_of: Option<&str>,
) -> (String, bool, String) {
    let (ceil_code, guard_alert, sent_code, _, _) = evaluate_live_nine_ball_snapshot(store, as_of);
    (ceil_code, guard_alert, sent_code)
}

fn format_ts_sec_ymd(ts_sec: i64) -> String {
    Utc.timestamp_opt(ts_sec, 0).single().map_or_else(
        || "1970-01-01".to_owned(),
        |d| d.format("%Y-%m-%d").to_string(),
    )
}

/// Enforces the `< 6 KB` (`<= 6_000` UTF-8 bytes) contract on every `Sumi Agent` MCP response.
#[must_use]
pub fn enforce_6kb_budget(mut val: Value) -> Value {
    if serde_json::to_string(&val).map(|s| s.len()).unwrap_or(0) <= MAX_AGENT_MCP_BYTES {
        return val;
    }
    // Deterministically trim array fields inside the top-level object until `<= MAX_AGENT_MCP_BYTES`
    if let Some(obj) = val.as_object_mut() {
        for pass_cap in [10usize, 6, 4, 2] {
            for (_k, v) in obj.iter_mut() {
                if let Some(arr) = v.as_array_mut()
                    && arr.len() > pass_cap
                {
                    arr.truncate(pass_cap);
                }
            }
            if serde_json::to_string(&json!(obj))
                .map(|s| s.len())
                .unwrap_or(0)
                <= MAX_AGENT_MCP_BYTES
            {
                return Value::Object(obj.clone());
            }
        }
    }
    let raw = serde_json::to_string(&val).unwrap_or_default();
    let clipped: String = raw.chars().take(4_800).collect();
    json!({
        "truncatedTo6KbBudget": true,
        "summaryPreview": clipped,
    })
}

fn sector_group_for_qmv(sec: QmvSector) -> QmvSectorGroup {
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

// ============================================================================
// Build OfflineAdvisorContext + Unified 6-Step Diagnosis
// ============================================================================

pub fn build_advisor_context_and_diagnosis(
    ticker_raw: &str,
    interval_str: &str,
    as_of: Option<&str>,
    blind_alias: Option<&str>,
    market_db_override: Option<&Path>,
) -> Result<(Value, OfflineAdvisorContext), String> {
    let sym = parse_symbol_key_flexible(ticker_raw)?;
    let store = open_market_store(market_db_override);
    let (mut candles, unadj_close) =
        load_causal_candles(store.as_ref(), &sym, interval_str, as_of, 1_000);
    if candles.len() < 15 {
        return Err(format!(
            "Không đủ nến lịch sử ({}) cho `{}` trên khung `{interval_str}`",
            candles.len(),
            sym.ticker()
        ));
    }
    let (_, limit_pct, is_deriv_t0) = venue_for_symbol(&sym);
    let blind_mode = blind_alias.is_some();
    if blind_mode {
        let base_p = candles
            .first()
            .map(|c| if c.open > 0.0 { c.open } else { c.close })
            .unwrap_or(100.0)
            .max(1.0e-9);
        let scale = 100.0 / base_p;
        for (idx, c) in candles.iter_mut().enumerate() {
            c.open *= scale;
            c.high *= scale;
            c.low *= scale;
            c.close *= scale;
            c.date_label = format!("B{idx:04}");
        }
    }
    let bench_candles = if blind_mode {
        Vec::new()
    } else {
        let bench_sym = SymbolKey::new("HOSE", "VNINDEX").unwrap();
        load_causal_candles(store.as_ref(), &bench_sym, "1D", as_of, 1_000).0
    };

    let blind_masked = blind_mode || is_blind_lock_active();
    let tier_cache = sumi_data::PitUniverseTierCache::global();
    let diag_cut_sec = as_of
        .and_then(vn_as_of_end_of_day_ms)
        .map(|ms| ms.div_euclid(1_000));
    let (known_tier, known_sector) = if blind_masked || is_deriv_t0 {
        (None, None)
    } else {
        let (pt, _) = tier_cache.resolve_pit_tier_fast(
            store.as_ref(),
            &sym.symbol,
            diag_cut_sec,
            unadj_close,
            None,
        );
        let (_, sec) = tier_cache.resolve_symbol_sector(store.as_ref(), &sym.symbol, None);
        (Some(pt), Some(sec))
    };

    let raw_unadj_d1 = if !blind_mode && !is_deriv_t0 && interval_str.eq_ignore_ascii_case("1D") {
        load_causal_unadjusted_d1_from_store(
            store.as_ref(),
            &sym,
            as_of,
            candles.last().map(|c| c.timestamp),
            1_500,
        )
    } else {
        None
    };

    let mut diag = evaluate_qmv_pa_unified_diagnosis_with_taxonomy(
        (!blind_masked).then_some(sym.symbol.as_str()),
        &candles,
        raw_unadj_d1.as_deref().map(Vec::as_slice),
        (!bench_candles.is_empty()).then_some(bench_candles.as_slice()),
        if blind_mode { None } else { unadj_close },
        if blind_mode { 0.0 } else { limit_pct },
        known_tier,
        known_sector,
        is_deriv_t0,
    )
    .ok_or_else(|| "Không thể tính chẩn đoán hợp nhất QMV/PA".to_owned())?;

    let display_symbol = blind_alias
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| sym.ticker());
    let as_of_label = if blind_mode {
        format!("Thanh #{}", candles.len())
    } else {
        as_of
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| format_ts_sec_ymd(candles.last().unwrap().timestamp))
    };

    // Corporate safety, Beneish M-Score & Authentic Yumeko `qmv_real` Blackbox upgrade (masked in `blind_mode`!)
    let mut blackbox_provenance = if blind_mode {
        "blind_normalized".to_owned()
    } else if !is_deriv_t0 && diag.sumi_v4_signature.is_some() {
        "sumi_native_bb_v41".to_owned()
    } else {
        diag.blackbox_proxy_reliability
            .provenance_code_when_proxy()
            .to_owned()
    };
    let (corp_safe, beneish_lbl) = if blind_mode || is_deriv_t0 {
        (true, "N/A".to_owned())
    } else {
        let bridge = YumekoReadOnlyBridge::discover_default();
        if bridge.is_available()
            && let Ok(td) = bridge.load_topdown_context(&sym.symbol, as_of)
            && let Some(real_bb) = td.hp01_blackbox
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
            sumi_core::fox_dna::recompute_diagnosis_after_blackbox_override(
                &mut diag,
                &candles,
                !blind_mode,
                is_deriv_t0,
                true,
            );
        }
        if let Some(ref st) = store {
            match evaluate_market_store_corporate_safety(st, &sym.symbol, as_of) {
                Ok(aud) => {
                    let beneish_txt = if aud.forensic_tier == "exempt_financial" {
                        "Miễn trừ nhóm Tài chính/Ngân hàng".to_owned()
                    } else if !aud.data_available
                        || aud.forensic_tier == "insufficient_data"
                        || aud.beneish.zone == sumi_yumeko_bridge::BeneishZone::InsufficientData
                    {
                        "Chưa đủ BCTC 3 bảng".to_owned()
                    } else {
                        let zone_vi = match aud.beneish.zone {
                            sumi_yumeko_bridge::BeneishZone::Safe => "Vùng xanh · An toàn",
                            sumi_yumeko_bridge::BeneishZone::GreyWatch => "Vùng xám · Theo dõi",
                            sumi_yumeko_bridge::BeneishZone::ManipulationRisk => {
                                "Vùng đỏ · Cảnh báo rủi ro"
                            }
                            sumi_yumeko_bridge::BeneishZone::InsufficientData => {
                                "Chưa đủ BCTC 3 bảng"
                            }
                        };
                        match aud.beneish.m_score {
                            Some(v) => format!("{zone_vi} ({v:.2})"),
                            None => zone_vi.to_owned(),
                        }
                    };
                    (aud.anti_delisting.passed, beneish_txt)
                }
                Err(_) => (true, "Chưa đủ BCTC 3 bảng".to_owned()),
            }
        } else {
            (true, "Chưa đủ BCTC 3 bảng".to_owned())
        }
    };

    // Mandatory `9-Ball Exposure Ceiling` + Single-Brain `U6 PIT BCTC & U3/U7 RS` Gate Injection
    let (
        nine_ball_code,
        guard_change_alert,
        nine_ball_sentiment,
        vni_uptrend,
        bbs20_pct,
        index_breadth_divergence,
    ) = if blind_mode {
        (
            "BLIND_MASKED".to_owned(),
            false,
            "BLIND_MASKED".to_owned(),
            None,
            None,
            None,
        )
    } else {
        evaluate_live_nine_ball_snapshot_v2(store.as_ref(), as_of)
    };
    if !blind_mode && !is_deriv_t0 && sym.exchange != "INDEX" {
        let cutoff_ms = as_of
            .and_then(vn_as_of_end_of_day_ms)
            .unwrap_or_else(|| candles.last().unwrap().timestamp.saturating_mul(1_000));
        let pit_universe_populated = store.as_ref().is_some_and(|st| {
            st.has_pit_quarterly_fundamentals_at_least(50)
                .unwrap_or(false)
        });
        let pit_obs: Vec<PitFundamentalObs> = store
            .as_ref()
            .and_then(|st| {
                st.query_pit_quarterly_fundamentals_at(&sym.symbol, cutoff_ms)
                    .ok()
            })
            .unwrap_or_default()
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
        let ceil_enum = match nine_ball_code.as_str() {
            "0/3" => Some(MarketExposureCeiling::CashZero),
            "1/3" => Some(MarketExposureCeiling::OneThird),
            "2/3" => Some(MarketExposureCeiling::TwoThirds),
            "3/3" => Some(MarketExposureCeiling::FullThreeThirds),
            _ => None,
        };
        let (d1_candles, d1_unadj_close) = if interval_str.eq_ignore_ascii_case("1D") {
            (candles.clone(), unadj_close)
        } else {
            load_causal_candles(store.as_ref(), &sym, "1D", as_of, 420)
        };
        if !d1_candles.is_empty() {
            let eff_tier = infer_live_equity_money_tier(
                known_tier,
                &d1_candles,
                d1_unadj_close.or(unadj_close),
            );
            apply_live_cand_q_gates_to_diagnosis(
                &mut diag,
                &sym.symbol,
                &d1_candles,
                (!bench_candles.is_empty()).then_some(bench_candles.as_slice()),
                &pit_obs,
                eff_tier,
                ceil_enum,
                vni_uptrend,
                bbs20_pct,
                index_breadth_divergence,
                pit_universe_populated,
                is_deriv_t0,
            );
        }
    }
    let humanize_macro_sentiment_vi = |code: &str| -> String {
        match code.trim() {
            "EXTREME_PANIC_WASHOUT" => "Rũ bỏ hoảng loạn tột độ".to_owned(),
            "HEALTHY_ACCUMULATION" => "Tích lũy & Hồi phục lành mạnh".to_owned(),
            "BROAD_EXPANSION" => "Lan tỏa đồng thuận sóng tăng".to_owned(),
            "OVERHEATED_SATURATION" => "Bão hòa quá nhiệt".to_owned(),
            "POST_DISTRIBUTION_BULL_TRAP" => "Bẫy phân phối đỉnh".to_owned(),
            "BEARISH_CONTRACTION" => "Thu hẹp suy yếu".to_owned(),
            "BLIND_MASKED" => "Khóa ẩn danh Thi Mù".to_owned(),
            other => other.to_owned(),
        }
    };
    let nine_ball_sentiment_vi = humanize_macro_sentiment_vi(&nine_ball_sentiment);
    if !blind_mode
        && !is_deriv_t0
        && (nine_ball_code == "0/3" || guard_change_alert)
        && diag.action_stance != "AVOID"
    {
        diag.action_stance = "STAND_ASIDE_OR_REDUCE".to_owned();
        diag.action_label_vi =
            "Đứng Ngoài 100% Tiền Mặt · Nhiệt Kế 9 Quả Bóng Khóa 0/3 / Báo Động Đổi Gác".to_owned();
        diag.fox_advocate_warnings.insert(
            0,
            format!(
                "CỔNG VĨ MÔ 9 QUẢ BÓNG KHÓA CỨNG ({nine_ball_code} · {nine_ball_sentiment_vi}): Tuyệt đối không mở mua cổ phiếu cơ sở khi thị trường chung khóa trần 0/3 hoặc Đổi gác!"
            ),
        );
    }

    let last_px = diag.last_close;
    let vetoed_stand_aside = matches!(
        diag.action_stance.as_str(),
        "STAND_ASIDE_OR_REDUCE" | "AVOID" | "DEFENSIVE_TRIM"
    ) || (!corp_safe && !blind_mode && !is_deriv_t0);
    let rec_side = if is_deriv_t0
        && matches!(
            diag.action_stance.as_str(),
            "SHORT_TRIGGER_S11" | "WATCH_SHORT_S11"
        ) {
        "SHORT".to_owned()
    } else if vetoed_stand_aside {
        "STAND_ASIDE".to_owned()
    } else if diag.action_stance == "WAIT_AT_KEYLEVEL" {
        "WAIT_LIMIT".to_owned()
    } else {
        "LONG".to_owned()
    };

    let swing_r = diag.fox_dna.optimal_fixed_r.clamp(1.5, 2.2);
    let (entry_px, sl_px, tp1_px, tp2_px) = if is_deriv_t0
        && let Some(bo) = diag.pa_nukida.active_123bo
    {
        let one_r = bo.one_r.max(last_px * 0.015).min(last_px * 0.075);
        if rec_side == "SHORT" {
            (
                bo.touch_line,
                bo.stop_loss.min(bo.touch_line * 1.075),
                (bo.touch_line - swing_r * one_r).max(0.1),
                (bo.touch_line - (swing_r + 1.0) * one_r).max(0.1),
            )
        } else {
            (
                bo.touch_line,
                bo.stop_loss.max(bo.touch_line * 0.925),
                bo.touch_line + swing_r * one_r,
                bo.touch_line + (swing_r + 1.0) * one_r,
            )
        }
    } else if !is_deriv_t0 && let Some(ref sig) = diag.sumi_v4_signature {
        let uptrend_kl = (diag.pa_medio.trend == sumi_core::indicators::MedioTrendState::Uptrend)
            .then_some(diag.pa_medio.imp_keylevel)
            .flatten()
            .filter(|&k| k > 0.0 && k < last_px);
        let fz = sig
            .flip_zone_price
            .filter(|&p| p > 0.0 && p < last_px)
            .or(uptrend_kl)
            .unwrap_or(last_px * 0.96);
        let entry_ref = if sig.buy_signal.is_actionable_entry() && sig.recommended_entry > 0.0 {
            sig.recommended_entry
        } else if rec_side == "WAIT_LIMIT" && fz < last_px && fz > last_px * 0.90 {
            fz
        } else if sig.recommended_entry > 0.0 {
            sig.recommended_entry
        } else {
            last_px
        };
        let raw_sl = sig
            .recommended_stop_loss
            .unwrap_or_else(|| (fz * 0.985).min(entry_ref * 0.955));
        let eff_sl = if raw_sl < entry_ref && raw_sl >= entry_ref * 0.90 {
            raw_sl
        } else {
            (entry_ref * 0.95).clamp(entry_ref * 0.92, entry_ref * 0.98)
        };
        let r = (entry_ref - eff_sl).max(entry_ref * 0.015);
        let tp1 = sig
            .recommended_target_hvn
            .filter(|&h| h > entry_ref + 0.5 * r)
            .unwrap_or(entry_ref + swing_r * r);
        let tp2 = (tp1 + r).max(entry_ref + (swing_r + 1.0) * r);
        (entry_ref, eff_sl, tp1, tp2)
    } else if rec_side == "SHORT" {
        let kl = (diag.pa_medio.trend == sumi_core::indicators::MedioTrendState::Downtrend)
            .then_some(diag.pa_medio.imp_keylevel)
            .flatten()
            .filter(|&k| k > last_px)
            .unwrap_or(last_px * 1.035);
        let sl = kl.max(last_px * 1.02).min(last_px * 1.075);
        let r = (sl - last_px).max(last_px * 0.01);
        (
            last_px,
            sl,
            (last_px - swing_r * r).max(0.1),
            (last_px - (swing_r + 1.0) * r).max(0.1),
        )
    } else {
        let kl = (diag.pa_medio.trend == sumi_core::indicators::MedioTrendState::Uptrend)
            .then_some(diag.pa_medio.imp_keylevel)
            .flatten()
            .filter(|&k| k > 0.0 && k < last_px)
            .unwrap_or(last_px * 0.96);
        // Bottleneck #6 Fix: Guarantee `eff_sl < entry_ref` even when `WAIT_LIMIT` places `entry_ref = kl` in `[0.90, 0.9065] * last_px`!
        let entry_ref = if rec_side == "WAIT_LIMIT" && kl < last_px && kl > last_px * 0.90 {
            kl
        } else {
            last_px
        };
        let eff_sl = if entry_ref < last_px {
            (entry_ref * 0.95).clamp(entry_ref * 0.925, entry_ref * 0.975)
        } else {
            kl.min(entry_ref * 0.965).max(entry_ref * 0.925)
        };
        let r = (entry_ref - eff_sl).max(entry_ref * 0.015);
        (
            entry_ref,
            eff_sl,
            entry_ref + swing_r * r,
            entry_ref + (swing_r + 1.0) * r,
        )
    };

    let risk_dist = (entry_px - sl_px).abs().max(1e-6);
    let causal_rr = ((tp1_px - entry_px).abs() / risk_dist).max(0.1);
    let rec_pb = if is_deriv_t0 {
        "S11".to_owned()
    } else if vetoed_stand_aside {
        "DEFENSE_S8".to_owned()
    } else {
        diag.fox_dna
            .recommended_playbooks
            .first()
            .cloned()
            .unwrap_or_else(|| "SUMI_V4".to_owned())
    };

    let nukida_summary = diag.pa_nukida.active_123bo.map(|bo| {
        let finger_lbl = if diag.pa_nukida.is_finger_pattern {
            " · 🖐 Ngón Tay (+)"
        } else {
            ""
        };
        format!(
            "{:?} 123BO{} · Touch {:.2} · SL {:.2} · Room {:.1}R",
            bo.direction, finger_lbl, bo.touch_line, bo.stop_loss, diag.pa_nukida.room_to_opp_r
        )
    });
    let advisor_trigger_summary = if is_deriv_t0 {
        nukida_summary.clone()
    } else {
        diag.sumi_v4_signature.as_ref().map(|sig| {
            format!(
                "{} · Ưu tiên {:.0}/100{}",
                sig.buy_signal.label_with_qmv_equiv_vi(),
                sig.priority_score,
                if sig.vp60_valid && sig.vp60_next_hvn_above.is_none() {
                    " · Thoáng cản (Open Air)"
                } else {
                    ""
                }
            )
        })
    };

    let exp_label = if blind_mode {
        "Khóa Ẩn Danh Phòng Thi Mù".to_owned()
    } else {
        format!("{nine_ball_code} ({nine_ball_sentiment_vi})")
    };

    let star_mom_vi = match diag.qmv_blackbox.star_momentum {
        sumi_core::indicators::QmvStarMomentum::TotHon => "Khỏe hơn TT",
        sumi_core::indicators::QmvStarMomentum::OnDinh => "Ngang bằng TT",
        sumi_core::indicators::QmvStarMomentum::KemHon => "Kém hơn TT",
    };

    let ctx = OfflineAdvisorContext {
        display_symbol: display_symbol.clone(),
        interval: interval_str.to_owned(),
        as_of_label: as_of_label.clone(),
        blind_drill_unrevealed: blind_mode,
        is_derivatives_t0: is_deriv_t0,
        exposure_ceiling_label: exp_label,
        guard_change_cash_alert: guard_change_alert,
        corporate_safe: corp_safe,
        beneish_label: beneish_lbl.clone(),
        fox_tier_label: diag.fox_dna.behavioral_label_vi.clone(),
        optimal_fixed_r: swing_r,
        cycle_node_label: format!("{:?}", diag.qmv_cycle.node),
        blackbox_stars: diag.qmv_blackbox.stars,
        blackbox_momentum: star_mom_vi.to_owned(),
        vpa_state_label: diag.qmv_vpa.vpa_state.label_vi().to_owned(),
        medio_trend_label: format!("{:?}", diag.pa_medio.trend),
        medio_keylevel: if is_deriv_t0 {
            diag.pa_medio.imp_keylevel
        } else {
            let uptrend_kl = (diag.pa_medio.trend
                == sumi_core::indicators::MedioTrendState::Uptrend)
                .then_some(diag.pa_medio.imp_keylevel)
                .flatten()
                .filter(|&k| k > 0.0 && k < last_px);
            diag.sumi_v4_signature
                .as_ref()
                .and_then(|s| s.flip_zone_price)
                .filter(|&p| p > 0.0 && p < last_px)
                .or(uptrend_kl)
        },
        medio_diamond: diag.pa_medio.diamond_confluence,
        medio_no_mans_land: diag.pa_medio.in_no_mans_land,
        medio_paradox_th4: diag.pa_medio.late_trend_paradox_warning,
        nukida_active_summary: advisor_trigger_summary,
        nukida_touch_line: if is_deriv_t0 {
            diag.pa_nukida.active_123bo.map(|b| b.touch_line)
        } else {
            diag.sumi_v4_signature
                .as_ref()
                .and_then(|s| s.flip_zone_price.or(s.vp60_vah))
        },
        nukida_score_pct: if is_deriv_t0 {
            ((diag.pa_nukida.internal_factor_bits.count_ones()
                + diag.pa_nukida.external_factor_bits.count_ones()) as f64
                / 13.0)
                * 100.0
        } else {
            diag.sumi_v4_signature
                .as_ref()
                .map_or(50.0, |s| s.priority_score)
        },
        recommended_playbook: rec_pb.clone(),
        recommended_side: rec_side.clone(),
        entry_price: entry_px,
        stop_loss: sl_px,
        target_tp1: tp1_px,
        target_tp2: tp2_px,
        causal_rr,
    };

    let compact_json = json!({
        "advisoryOnly": true,
        "symbol": display_symbol,
        "interval": interval_str,
        "asOf": as_of_label,
        "lastClose": last_px,
        "nineBallCeiling": nine_ball_code,
        "guardChangeAlert": guard_change_alert,
        "blackboxProvenance": blackbox_provenance,
        "actionStance": diag.action_stance,
        "actionLabelVi": diag.action_label_vi,
        "corporateSafe": corp_safe,
        "beneishStatus": beneish_lbl,
        "qmv": {
            "cycleNode": diag.qmv_cycle.node,
            "blackboxStars": diag.qmv_blackbox.stars,
            "starMomentum": diag.qmv_blackbox.star_momentum,
            "z50SafeT05": diag.qmv_blackbox.z50_safe_t05,
            "z50SafeT20": diag.qmv_blackbox.z50_safe_t20,
            "vpaState": diag.qmv_vpa.vpa_state.label_vi(),
            "spring": diag.qmv_vpa.spring,
            "killRed": diag.qmv_vpa.kill_red,
            "killGreen": diag.qmv_vpa.kill_green,
            "marketMode": diag.qmv_regime_div.mode.label_vi(),
            "bb15Dip2Buy": diag.qmv_regime_div.bb15_2_second_dip_buy,
            "ichiBearTrapBuy": diag.qmv_regime_div.ichimoku_v7_bear_trap_buy,
            "zoneCausalRr": diag.qmv_zones.causal_rr_ratio,
        },
        "paMedio": {
            "trend": diag.pa_medio.trend,
            "impKeylevel": diag.pa_medio.imp_keylevel,
            "pullbackEndedTrigger": diag.pa_medio.pullback_ended_trigger,
            "diamondConfluence": diag.pa_medio.diamond_confluence,
            "inNoMansLand": diag.pa_medio.in_no_mans_land,
            "falseBreakTrap": diag.pa_medio.false_break_trap,
            "lateTrendParadox": diag.pa_medio.late_trend_paradox_warning,
        },
        "paNukida": {
            "active123Bo": nukida_summary,
            "winProbEst": diag.pa_nukida.win_prob_est,
            "roomToOppR": diag.pa_nukida.room_to_opp_r,
            "isFingerPattern": diag.pa_nukida.is_finger_pattern,
            "wickSweepPenalty": diag.pa_nukida.wick_sweep_penalty,
            "counterTrendFingerAllowed": diag.pa_nukida.counter_trend_finger_allowed,
        },
        "sumiV4Signature": diag.sumi_v4_signature,
        "recommendedSetup": {
            "playbook": rec_pb,
            "side": rec_side,
            "entry": entry_px,
            "stopLoss": sl_px,
            "tp1": tp1_px,
            "tp2": tp2_px,
            "causalRr": causal_rr,
        },
        "foxAdvocateWarnings": diag.fox_advocate_warnings,
    });

    Ok((enforce_6kb_budget(compact_json), ctx))
}

// ============================================================================
// Autonomous Dojo Sparring & Twin-Track Arena (`Milestone M7`)
// ============================================================================

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DojoSparringEpisodeDto {
    pub episode_index: usize,
    pub alias_code: String,
    pub real_ticker: String,
    pub theme: String,
    pub cut_date: String,
    pub playbook_used: String,
    pub trade_count: usize,
    pub net_r_multiple: f64,
    pub discipline_score_100: u8,
    pub grade: String,
    pub generated_lesson_id: Option<String>,
    pub summary_vi: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutonomousDojoSparringReport {
    pub scenarios_requested: usize,
    pub scenarios_completed: usize,
    pub avg_discipline_score: f64,
    pub win_episodes: usize,
    pub total_net_r: f64,
    pub lessons_recorded: usize,
    pub episodes: Vec<DojoSparringEpisodeDto>,
}

/// Runs `Sumi Agent` autonomously through `scenario_count` blind historical Dojo episodes
/// (`candles[..=t]` strictly causal at every bar!), scoring `R-Multiple` & `0–100` discipline
/// and writing `Lesson Candidate`s into `SumiAgentMemoryStore` whenever discipline `< 80` or `R < -1.0`.
pub fn run_autonomous_dojo_sparring(
    ticker_filter: Option<&str>,
    theme_slug: Option<&str>,
    scenario_count: usize,
    market_db_override: Option<&Path>,
    data_dir_override: Option<&Path>,
) -> Result<AutonomousDojoSparringReport, String> {
    let store = open_market_store(market_db_override)
        .ok_or_else(|| "Không mở được sumi_market.db để chạy Dojo Sparring".to_owned())?;
    let theme = DojoScenarioTheme::from_slug(theme_slug.unwrap_or("unified_tam_hop_123bo"));
    let count = scenario_count.clamp(1, 15);

    let candidates: Vec<String> = if let Some(tk) = ticker_filter.filter(|s| !s.trim().is_empty()) {
        vec![parse_symbol_key_flexible(tk)?.ticker()]
    } else {
        let local = store
            .search_local_symbols("", Some("HOSE"), 80)
            .unwrap_or_default();
        if local.is_empty() {
            vec!["HOSE:FPT".to_owned()]
        } else {
            local
                .into_iter()
                .filter(|s| s.market_type != "index")
                .take(12)
                .map(|s| s.ticker)
                .collect()
        }
    };

    let readonly_mode = is_mcp_readonly_mode();
    let mem_dir = default_agent_brain_dir(data_dir_override);
    let mem_opt = if readonly_mode {
        None
    } else {
        Some(SumiAgentMemoryStore::open(&mem_dir, None).map_err(|e| e.to_string())?)
    };

    let mut episodes = Vec::new();
    let mut lessons_recorded = 0usize;

    'outer: for (sym_i, tk) in candidates.iter().enumerate() {
        let Ok(sym) = SymbolKey::parse(tk) else {
            continue;
        };
        let (candles, _) = load_causal_candles(Some(&store), &sym, "1D", None, 900);
        if candles.len() < 160 {
            continue;
        }
        let mut cuts = find_dojo_scenario_cuts(&candles, theme);
        if cuts.is_empty() {
            cuts = find_dojo_scenario_cuts(&candles, DojoScenarioTheme::AllRandom);
        }

        let step_stride = (cuts.len() / count.max(1)).max(1);
        for &cut_idx in cuts.iter().step_by(step_stride) {
            if episodes.len() >= count {
                break 'outer;
            }
            let forward_end = (cut_idx + 40).min(candles.len() - 1);
            if forward_end <= cut_idx + 5 {
                continue;
            }

            // Simulate strictly on the Dojo window `[0 ..= forward_end]` starting trades only `>= cut_idx`
            let window = &candles[..=forward_end];
            let mut bt_cfg = BacktestConfig::for_qmv_playbook(
                StrategyPresetKind::SumiV4PaFlipzoneVp,
                500_000_000.0,
            );
            attach_vn_daily_context_from_store(
                Some(&store),
                &sym,
                Timeframe::D1,
                window,
                None,
                &mut bt_cfg,
            );

            let bt_res = run_backtest_with_options(
                sym.ticker(),
                Timeframe::D1,
                window,
                &bt_cfg,
                BacktestRunOptions::default(),
            );

            let active_bt_trades: Vec<_> = bt_res
                .trades
                .iter()
                .filter(|t| t.entry_bar_index >= cut_idx)
                .collect();

            // Filter trades opened inside `[cut_idx ..= forward_end]` (strictly after scenario cut!)
            let dojo_trades: Vec<ClosedTrade> = active_bt_trades
                .iter()
                .map(|t| {
                    let mapped_reason = match t.exit_reason {
                        sumi_core::backtest::BacktestExitReason::StopLoss
                        | sumi_core::backtest::BacktestExitReason::TrailingStop
                        | sumi_core::backtest::BacktestExitReason::PartialSupportRescue => {
                            FillReason::StopLossExit
                        }
                        sumi_core::backtest::BacktestExitReason::TakeProfit => {
                            FillReason::TakeProfitExit
                        }
                        _ => FillReason::ManualFlatten,
                    };
                    let sl_pct = bt_cfg.risk.stop_loss_pct.unwrap_or(8.0) * 0.01;
                    ClosedTrade {
                        trade_id: t.trade_id,
                        side: t.side,
                        quantity: t.quantity,
                        entry_price: t.entry_price,
                        exit_price: t.exit_price,
                        entry_base_index: t.entry_bar_index,
                        exit_base_index: t.exit_bar_index,
                        entry_timestamp: t.entry_timestamp,
                        exit_timestamp: t.exit_timestamp,
                        exit_reason: mapped_reason,
                        initial_stop_loss: Some(t.entry_price * (1.0 - sl_pct)),
                        had_initial_sl_at_open: true,
                        gross_pnl: t.gross_pnl,
                        total_fees: t.entry_fee + t.exit_fee + t.exit_tax,
                        net_pnl: t.net_pnl,
                        return_pct: t.return_pct,
                        r_multiple: t.r_multiple,
                    }
                })
                .collect();

            let scorecard: DojoDisciplineScorecard = evaluate_dojo_discipline_score(
                window,
                forward_end,
                500_000_000.0,
                &dojo_trades,
                None,
            );
            let net_r: f64 = dojo_trades.iter().filter_map(|t| t.r_multiple).sum();
            let cut_date = format_ts_sec_ymd(window[cut_idx].timestamp);
            let resolved_date = format_ts_sec_ymd(window[forward_end].timestamp);
            let now_ms = Utc::now().timestamp_millis();

            let dec_id = format!("dojo_dec_{}_{}", sym.symbol, cut_idx);
            if let Some(ref mem) = mem_opt {
                let _ = mem.record_decision(&AgentDecisionRecord {
                    decision_id: dec_id.clone(),
                    actor: "sumi_agent".to_owned(),
                    symbol: sym.ticker(),
                    interval: "1D".to_owned(),
                    decision_date: cut_date.clone(),
                    strategy_id: "SUMI_V4".to_owned(),
                    stance: if dojo_trades.is_empty() {
                        "WATCH".to_owned()
                    } else {
                        "LONG".to_owned()
                    },
                    entry_price: dojo_trades.first().map(|t| t.entry_price),
                    stop_loss: dojo_trades.first().and_then(|t| t.initial_stop_loss),
                    target_price: dojo_trades.first().map(|t| t.exit_price),
                    thesis_summary: format!(
                        "Autonomous Dojo episode ({}) trên {}",
                        theme.slug(),
                        sym.ticker()
                    ),
                    fox_advocate: "Kiểm soát chặt SL & Time-Stop T+4".to_owned(),
                    created_at_ms: now_ms,
                });
                let _ = mem.record_settled_outcome(&AgentSettledOutcomeRecord {
                    outcome_id: format!("dojo_out_{}_{}", sym.symbol, cut_idx),
                    decision_id: dec_id.clone(),
                    horizon_tag: "DOJO_END".to_owned(),
                    resolved_date: resolved_date.clone(),
                    realized_r: net_r,
                    max_favorable_r: net_r.max(0.0),
                    max_adverse_r: net_r.min(0.0),
                    discipline_score: f64::from(scorecard.total_score_100),
                    outcome_note: format!(
                        "{} lệnh · {:.2}R · Kỷ luật {}/100 ({})",
                        dojo_trades.len(),
                        net_r,
                        scorecard.total_score_100,
                        scorecard.grade
                    ),
                });
            }

            let generated_lesson_id = if scorecard.total_score_100 < 80 || net_r < -1.0 {
                let lid = format!("les_dojo_{}_{}", sym.symbol, cut_idx);
                // FIX-07: Authentic diagnostic post-mortem from actual indicator states at entry/exit & scorecard violations!
                let medio_series = sumi_core::indicators::compute_pa_medio_structure(window);
                let nukida_series = sumi_core::indicators::compute_pa_nukida_123bo(window);
                let vpa_series = sumi_core::indicators::compute_qmv_merged_vpa(window, 0.07);
                let cycle_series = sumi_core::indicators::compute_qmv_smart_money_cycle(window);
                let bb_v2 = sumi_core::indicators::compute_qmv_blackbox_v2(window, 1.15);

                let mut root_causes: Vec<String> = Vec::new();
                let mut trade_diagnostics: Vec<String> = Vec::new();

                for v in &scorecard.violations_vi {
                    root_causes.push(format!("Vi phạm kỷ luật chấm điểm: {v}"));
                }

                // Diagnose the worst realized trade(s) in this episode at exact `entry_bar` & `exit_bar`
                let mut sorted_bt = active_bt_trades.clone();
                sorted_bt.sort_by(|a, b| a.return_pct.total_cmp(&b.return_pct));
                for t in sorted_bt.into_iter().take(2) {
                    let e_idx = t.entry_bar_index.min(window.len() - 1);
                    let x_idx = t.exit_bar_index.min(window.len() - 1);
                    let sig_idx = e_idx.saturating_sub(1);
                    let cy_e = cycle_series.get(sig_idx);
                    let md_e = medio_series.get(sig_idx);
                    let nk_e = nukida_series.get(sig_idx);
                    let vpa_e = vpa_series.get(sig_idx);
                    let vpa_x = vpa_series.get(x_idx);
                    let bb_e = bb_v2.bars.get(sig_idx);

                    let e_date = format_ts_sec_ymd(t.entry_timestamp);
                    let x_date = format_ts_sec_ymd(t.exit_timestamp);
                    trade_diagnostics.push(format!(
                        "- Lệnh `#{}` (`{e_date}` → `{x_date}`, giữ `{}p`, thoát `{:?}`): Lãi/lỗ `{:+.2}%` (`{:+.2}R`), `MAE {:.2}%` / `MFE +{:.2}%` | Tín hiệu vào: Chu kỳ `{:?}`, Medio `{:?}` (NoMan=`{}`, TH4=`{}`), Blackbox `{}★` (`Z50_Safe={:.1}`), VPA `{:?}` (`RVOL5={:.2}x`), Nukida `Room={:.1}R` (WickSweep=`{}`). Thoát khi VPA `{:?}`.",
                        t.trade_id,
                        t.bars_held,
                        t.exit_reason,
                        t.return_pct,
                        t.r_multiple.unwrap_or(0.0),
                        t.mae_pct,
                        t.mfe_pct,
                        cy_e.map(|c| c.node),
                        md_e.map(|m| m.trend),
                        md_e.is_some_and(|m| m.in_no_mans_land),
                        md_e.is_some_and(|m| m.late_trend_paradox_warning),
                        bb_e.map_or(0, |b| b.stars),
                        bb_e.map_or(50.0, |b| b.z50_safe_t05),
                        vpa_e.map(|v| v.vpa_state),
                        vpa_e.and_then(|v| v.rvol_sma5).unwrap_or(0.0),
                        nk_e.map_or(0.0, |n| n.room_to_opp_r),
                        nk_e.is_some_and(|n| n.wick_sweep_penalty),
                        vpa_x.map(|v| v.vpa_state),
                    ));

                    if md_e.is_some_and(|m| m.in_no_mans_land) {
                        root_causes.push(format!(
                            "Lệnh #{}: Vào tại vùng lưng chừng `No-Man's Land` của Medio -> cần đợi hồi về `Fibo 0.5–0.618` hoặc `impKeylevel`.",
                            t.trade_id
                        ));
                    }
                    if md_e.is_some_and(|m| m.late_trend_paradox_warning) {
                        root_causes.push(format!(
                            "Lệnh #{}: Bỏ qua cảnh báo `Nghịch lý TH4 (>= 3 nhịp đẩy)` nên dính nhịp xả cuối sóng.",
                            t.trade_id
                        ));
                    }
                    if nk_e.is_some_and(|n| n.wick_sweep_penalty) {
                        root_causes.push(format!(
                            "Lệnh #{}: Phớt lờ cờ `wick_sweep_penalty` (quét râu xấu qua Đường Chạm Nukida).",
                            t.trade_id
                        ));
                    }
                    if vpa_e.and_then(|v| v.rvol_sma5).unwrap_or(0.0) < 1.10 {
                        root_causes.push(format!(
                            "Lệnh #{}: Khối lượng kích hoạt yếu (`RVOL5 = {:.2}x < 1.15x SMA5`) thiếu cầu chủ động xác nhận.",
                            t.trade_id,
                            vpa_e.and_then(|v| v.rvol_sma5).unwrap_or(0.0)
                        ));
                    }
                    if t.exit_reason
                        == sumi_core::backtest::BacktestExitReason::SetupExpiredTimeStop
                    {
                        root_causes.push(format!(
                            "Lệnh #{}: Bị kích hoạt `SetupExpiredTimeStop` (giá lình xình sau `T+4`, `MFE = +{:.2}%`) -> cần lọc chặt `TietCung2A2` trước khi nổ.",
                            t.trade_id, t.mfe_pct
                        ));
                    }
                    if t.mfe_pct >= 5.0 && t.return_pct < 0.0 {
                        root_causes.push(format!(
                            "Lệnh #{}: Từng có lãi nổi `MFE +{:.2}%` nhưng để quay đầu thành lỗ `{:.2}%` -> cần kích hoạt chặn hòa vốn / `Cut 1/2` sớm hơn khi mất động lượng.",
                            t.trade_id, t.mfe_pct, t.return_pct
                        ));
                    }
                }

                if root_causes.is_empty() {
                    let cy_cut = cycle_series.get(cut_idx).map(|c| c.node);
                    let md_cut = medio_series.get(cut_idx).map(|m| m.trend);
                    root_causes.push(format!(
                        "Điểm kỷ luật chi tiết [SL/RR={}/20, Cấu trúc={}/20, VPA={}/20, Đi vốn={}/20, Thoát lệnh={}/20] tại bối cảnh Chu kỳ `{:?}` / Medio `{:?}` — cần siết chặt trụ có điểm thấp nhất.",
                        scorecard.sl_and_rr_gate_score_20,
                        scorecard.structure_keylevel_score_20,
                        scorecard.vpa_flow_timing_score_20,
                        scorecard.lot_and_t2_sizing_score_20,
                        scorecard.exit_execution_score_20,
                        cy_cut,
                        md_cut,
                    ));
                }

                let diag_block = if trade_diagnostics.is_empty() {
                    format!(
                        "- Không có lệnh mở trong cửa sổ `{cut_date} → {resolved_date}` (đứng ngoài bảo toàn vốn; Chu kỳ tại mốc cắt `{:?}`).",
                        cycle_series.get(cut_idx).map(|c| c.node)
                    )
                } else {
                    trade_diagnostics.join("\n")
                };
                let cause_block = root_causes
                    .iter()
                    .enumerate()
                    .map(|(idx, c)| format!("{}. {c}", idx + 1))
                    .collect::<Vec<_>>()
                    .join("\n");

                let lesson_md = format!(
                    "### Kiểm Điểm Thực Nghiệm Dojo ({}) · `{cut_date}` → `{resolved_date}`\n\
                     - **Kết quả:** `{} lệnh` | Ròng **`{:+.2}R`** | Kỷ luật **`{}/100 ({})`** (`SL/RR {}/20 · Cấu trúc {}/20 · VPA {}/20 · Đi vốn {}/20 · Thoát {}/20`)\n\
                     - **Giải phẫu giao dịch thực tế:**\n{diag_block}\n\
                     - **Chẩn đoán nguyên nhân gốc & Khắc phục:**\n{cause_block}",
                    sym.ticker(),
                    dojo_trades.len(),
                    net_r,
                    scorecard.total_score_100,
                    scorecard.grade,
                    scorecard.sl_and_rr_gate_score_20,
                    scorecard.structure_keylevel_score_20,
                    scorecard.vpa_flow_timing_score_20,
                    scorecard.lot_and_t2_sizing_score_20,
                    scorecard.exit_execution_score_20,
                );
                if let Some(ref mem) = mem_opt {
                    let _ = mem.record_lesson(&AgentLessonRecord {
                        lesson_id: lid.clone(),
                        decision_id: Some(dec_id),
                        symbol: Some(sym.ticker()),
                        pattern_tag: theme.slug().to_owned(),
                        created_date: cut_date.clone(),
                        resolved_date,
                        lesson_markdown: lesson_md,
                        status: "candidate".to_owned(),
                    });
                    lessons_recorded += 1;
                    Some(lid)
                } else {
                    None
                }
            } else {
                None
            };

            let ep_idx = episodes.len() + 1;
            episodes.push(DojoSparringEpisodeDto {
                episode_index: ep_idx,
                alias_code: format!("MÃ ẨN #{:02}", sym_i * 10 + ep_idx),
                real_ticker: sym.ticker(),
                theme: theme.slug().to_owned(),
                cut_date,
                playbook_used: "SUMI_V4 (Flip-Zone × VP60)".to_owned(),
                trade_count: dojo_trades.len(),
                net_r_multiple: net_r,
                discipline_score_100: scorecard.total_score_100,
                grade: scorecard.grade,
                generated_lesson_id,
                summary_vi: if dojo_trades.is_empty() {
                    "Đứng ngoài bảo toàn vốn khi chưa đủ hội tụ R:R > 1.0".to_owned()
                } else {
                    format!(
                        "Khớp {} lệnh · Ròng {:+.2}R · Kỷ luật {}",
                        dojo_trades.len(),
                        net_r,
                        scorecard.total_score_100
                    )
                },
            });
        }
    }

    let n_done = episodes.len();
    let avg_disc = if n_done > 0 {
        episodes
            .iter()
            .map(|e| f64::from(e.discipline_score_100))
            .sum::<f64>()
            / n_done as f64
    } else {
        0.0
    };
    let wins = episodes.iter().filter(|e| e.net_r_multiple > 0.0).count();
    let total_r: f64 = episodes.iter().map(|e| e.net_r_multiple).sum();

    Ok(AutonomousDojoSparringReport {
        scenarios_requested: count,
        scenarios_completed: n_done,
        avg_discipline_score: avg_disc,
        win_episodes: wins,
        total_net_r: total_r,
        lessons_recorded,
        episodes,
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArenaTradeMarkerDto {
    pub actor: String,
    pub side: String,
    pub entry_timestamp: i64,
    pub entry_price: f64,
    pub exit_timestamp: i64,
    pub exit_price: f64,
    pub net_pnl: f64,
    pub r_multiple: f64,
    pub quarantined: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArenaSideMetricsDto {
    pub label: String,
    pub total_return_pct: f64,
    pub max_drawdown_pct: f64,
    pub win_rate_pct: f64,
    pub profit_factor: Option<f64>,
    pub trade_count: usize,
    pub quarantined_rule_violations: usize,
    pub discipline_leak_vnd: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HumanVsAgentArenaReport {
    pub symbol: String,
    pub interval: String,
    pub comparison_mode: String,
    pub human: ArenaSideMetricsDto,
    pub sumi_agent: ArenaSideMetricsDto,
    pub winner: String,
    pub verdict_vi: String,
    pub human_markers: Vec<ArenaTradeMarkerDto>,
    pub agent_markers: Vec<ArenaTradeMarkerDto>,
    #[serde(default)]
    pub user_trades_count_for_symbol: usize,
    #[serde(default)]
    pub trade_markers: Vec<ArenaTradeMarkerDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub portfolio_reference_human: Option<ArenaSideMetricsDto>,
    #[serde(default)]
    pub coaching_insight: String,
}

#[derive(Debug, Clone, Default)]
pub struct ArenaPortfolioReferenceInput {
    pub portfolio_closed_trades: Vec<ClosedTrade>,
    pub portfolio_quarantined_ids: HashSet<u64>,
    pub base_capital_vnd: f64,
    pub trade_source_mode: Option<String>,
}

/// Computes peak-to-trough percentage drawdown along the cumulative closed-campaign capital curve.
pub fn compute_closed_trades_max_drawdown_pct(
    trades: &[ClosedTrade],
    base_capital_vnd: f64,
) -> f64 {
    if trades.is_empty() {
        return 0.0;
    }
    let mut ordered: Vec<&ClosedTrade> = trades.iter().collect();
    ordered.sort_by(|a, b| {
        a.exit_timestamp
            .cmp(&b.exit_timestamp)
            .then_with(|| a.entry_timestamp.cmp(&b.entry_timestamp))
            .then_with(|| a.trade_id.cmp(&b.trade_id))
    });
    let base = if base_capital_vnd.is_finite() && base_capital_vnd > 1.0 {
        base_capital_vnd
    } else {
        500_000_000.0
    };
    let mut equity = base;
    let mut peak = base;
    let mut max_dd_pct = 0.0_f64;
    for t in ordered {
        if !t.net_pnl.is_finite() {
            continue;
        }
        equity += t.net_pnl;
        if equity > peak {
            peak = equity;
        }
        if peak > 0.0 {
            let dd = (((peak - equity) / peak) * 100.0).clamp(0.0, 100.0);
            if dd > max_dd_pct {
                max_dd_pct = dd;
            }
        }
    }
    (max_dd_pct * 100.0).round() / 100.0
}

fn build_arena_side_from_closed_trades(
    label: String,
    sym_ticker: &str,
    trades: &[ClosedTrade],
    quarantined_trade_ids: &HashSet<u64>,
    base_capital_vnd: f64,
    include_markers: bool,
) -> (ArenaSideMetricsDto, Vec<ArenaTradeMarkerDto>) {
    let records: Vec<NukidaFactorAuditRecord> = trades
        .iter()
        .map(|t| NukidaFactorAuditRecord {
            trade_id: t.trade_id,
            ticker: sym_ticker.to_owned(),
            entry_trigger: NukidaEntryTriggerKind::MarketClose,
            internal_factors_mask: 0b0001_1111,
            external_factors_mask: 0b0000_0111,
            mfe_max_r_before_sl: t.r_multiple.unwrap_or(1.0).clamp(0.0, 10.0),
            realized_r: t.r_multiple.unwrap_or(0.0),
            net_pnl: t.net_pnl,
            is_rule_violation_quarantined: quarantined_trade_ids.contains(&t.trade_id)
                || !t.had_initial_sl_at_open,
            violation_reason: String::new(),
            updated_at_ms: 0,
        })
        .collect();
    let nukida_rep = compute_nukida_quarantined_journal_stats(&records);
    let base = if base_capital_vnd.is_finite() && base_capital_vnd > 1.0 {
        base_capital_vnd
    } else {
        500_000_000.0
    };
    let max_dd_pct = compute_closed_trades_max_drawdown_pct(trades, base);
    let markers = if include_markers {
        trades
            .iter()
            .rev()
            .take(10)
            .map(|t| ArenaTradeMarkerDto {
                actor: "human".to_owned(),
                side: format!("{:?}", t.side),
                entry_timestamp: t.entry_timestamp,
                entry_price: t.entry_price,
                exit_timestamp: t.exit_timestamp,
                exit_price: t.exit_price,
                net_pnl: t.net_pnl,
                r_multiple: t.r_multiple.unwrap_or(0.0),
                quarantined: quarantined_trade_ids.contains(&t.trade_id)
                    || !t.had_initial_sl_at_open,
            })
            .collect()
    } else {
        Vec::new()
    };
    (
        ArenaSideMetricsDto {
            label,
            total_return_pct: (nukida_rep.valid_net_pnl / base) * 100.0,
            max_drawdown_pct: max_dd_pct,
            win_rate_pct: nukida_rep.valid_win_rate_pct,
            profit_factor: nukida_rep.valid_profit_factor,
            trade_count: nukida_rep.valid_trade_count,
            quarantined_rule_violations: nukida_rep.quarantined_trade_count,
            discipline_leak_vnd: nukida_rep.discipline_leak_cost_abs,
        },
        markers,
    )
}

/// Reads persisted `paper_broker` closed trades for `sym` from `<data_dir>/sumi_workspace.db`
/// strictly Read-Only (`SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON`, `0-byte write`).
pub fn load_readonly_paper_broker_closed_trades_for_symbol(
    data_dir_override: Option<&Path>,
    sym: &SymbolKey,
    interval_str: &str,
    candles: &[Candle],
    as_of: Option<&str>,
) -> (Vec<ClosedTrade>, HashSet<u64>) {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct ReadonlyPersistedBrokerSnap {
        #[serde(default)]
        interval: String,
        config: sumi_core::trading::AccountConfig,
        session_start_base_index: usize,
        commands: Vec<sumi_core::trading::RecordedCommand>,
    }

    if candles.is_empty() {
        return (Vec::new(), HashSet::new());
    }
    let data_dir = data_dir_override
        .map(Path::to_path_buf)
        .unwrap_or_else(sumi_data::sumi_data_dir);
    let ws_db = data_dir.join("sumi_workspace.db");
    if !ws_db.is_file() {
        return (Vec::new(), HashSet::new());
    }
    let Ok(conn) = sumi_data::open_sqlite_readonly_zero_mutation(&ws_db, 3_000) else {
        return (Vec::new(), HashSet::new());
    };

    let norm_ticker = sym.ticker();
    let scoped_key = format!("paper_broker:{norm_ticker}:{interval_str}");
    let legacy_key = format!("paper_broker:{norm_ticker}");

    let raw_json: Option<String> = conn
        .query_row(
            "SELECT value_json FROM kv_store WHERE key = ?1",
            rusqlite::params![scoped_key],
            |r| r.get(0),
        )
        .ok()
        .or_else(|| {
            conn.query_row(
                "SELECT value_json FROM kv_store WHERE key = ?1",
                rusqlite::params![legacy_key],
                |r| r.get(0),
            )
            .ok()
        });
    let Some(json_str) = raw_json else {
        return (Vec::new(), HashSet::new());
    };
    let Ok(snap) = serde_json::from_str::<ReadonlyPersistedBrokerSnap>(&json_str) else {
        return (Vec::new(), HashSet::new());
    };
    if !snap.interval.is_empty() && !snap.interval.eq_ignore_ascii_case(interval_str) {
        return (Vec::new(), HashSet::new());
    }

    let (venue, _, _) = venue_for_symbol(sym);
    let iv = interval_str.parse::<Interval>().unwrap_or(Interval::D1);
    let mut cfg = snap.config;
    cfg.venue = venue;
    cfg.base_timeframe_secs = (iv.duration_ms() / 1_000).max(1);
    cfg.sanitize();

    let mut session = sumi_core::trading::TradingSession::new(cfg);
    let cursor_idx = candles.len().saturating_sub(1);
    session.restore_session(
        cfg,
        snap.session_start_base_index.min(cursor_idx),
        snap.commands,
        candles,
        cursor_idx,
    );

    let cutoff_sec = as_of
        .and_then(vn_as_of_end_of_day_ms)
        .map(|ms| ms.div_euclid(1_000));
    let trades: Vec<ClosedTrade> = session
        .closed_trades()
        .iter()
        .filter(|t| cutoff_sec.is_none_or(|cut| t.exit_timestamp <= cut))
        .cloned()
        .collect();

    let mut quarantined = HashSet::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT trade_id FROM nukida_journal_audits WHERE ticker = ?1 AND is_rule_violation_quarantined != 0",
    ) && let Ok(rows) = stmt.query_map(rusqlite::params![norm_ticker.to_ascii_uppercase()], |r| {
        r.get::<_, i64>(0)
    }) {
        for tid in rows.flatten() {
            if tid >= 0 {
                quarantined.insert(tid as u64);
            }
        }
    }

    (trades, quarantined)
}

/// Runs the `Bạn vs. Sumi Agent` Co-Benchmark & Twin-Track Arena (`Milestone M7`):
/// Compares either User's chosen Playbook OR User's actual Paper/Dojo ClosedTrades (isolating
/// `"Vào sai quy tắc"` quarantined trades per Nukida's law!) directly against `Sumi Agent` under
/// identical capital (`500M VND`), fees (`0.15%`), sell tax (`0.10%`), and `T+2` settlement.
#[allow(clippy::too_many_arguments)]
pub fn run_human_vs_agent_arena(
    ticker_raw: &str,
    interval_str: &str,
    user_playbook_opt: Option<&str>,
    agent_playbook_opt: Option<&str>,
    user_closed_trades: &[ClosedTrade],
    quarantined_trade_ids: &HashSet<u64>,
    as_of: Option<&str>,
    market_db_override: Option<&Path>,
) -> Result<HumanVsAgentArenaReport, String> {
    run_human_vs_agent_arena_with_portfolio_ref(
        ticker_raw,
        interval_str,
        user_playbook_opt,
        agent_playbook_opt,
        user_closed_trades,
        quarantined_trade_ids,
        None,
        as_of,
        market_db_override,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn run_human_vs_agent_arena_with_portfolio_ref(
    ticker_raw: &str,
    interval_str: &str,
    user_playbook_opt: Option<&str>,
    agent_playbook_opt: Option<&str>,
    user_closed_trades: &[ClosedTrade],
    quarantined_trade_ids: &HashSet<u64>,
    portfolio_ref: Option<&ArenaPortfolioReferenceInput>,
    as_of: Option<&str>,
    market_db_override: Option<&Path>,
) -> Result<HumanVsAgentArenaReport, String> {
    let sym = parse_symbol_key_flexible(ticker_raw)?;
    let store = open_market_store(market_db_override)
        .ok_or_else(|| "Không mở được sumi_market.db cho Đấu trường Arena".to_owned())?;
    let bar_depth = if user_closed_trades.is_empty()
        && portfolio_ref.is_none_or(|p| p.portfolio_closed_trades.is_empty())
    {
        600
    } else {
        1_600
    };
    let (candles, _) = load_causal_candles(Some(&store), &sym, interval_str, as_of, bar_depth);
    if candles.len() < 30 {
        return Err("Cần tối thiểu 30 cây nến để chạy Đấu trường Bạn vs. Sumi Agent".to_owned());
    }
    let tf = interval_str
        .parse::<Interval>()
        .ok()
        .and_then(Interval::to_core_timeframe)
        .unwrap_or(Timeframe::D1);

    let agent_preset = parse_preset_flexible(agent_playbook_opt.unwrap_or("SUMI_V4"));
    let mut agent_cfg = BacktestConfig::for_qmv_playbook(agent_preset, 500_000_000.0);
    if agent_preset != StrategyPresetKind::SumiV4PaFlipzoneVp {
        agent_cfg.risk.min_pretrade_rr = Some(1.05);
        agent_cfg.risk.setup_time_stop_bars = Some(4);
    }
    attach_vn_daily_context_from_store(Some(&store), &sym, tf, &candles, as_of, &mut agent_cfg);

    let agent_run = run_backtest_with_options(
        sym.ticker(),
        tf,
        &candles,
        &agent_cfg,
        BacktestRunOptions::default(),
    );

    let agent_markers: Vec<ArenaTradeMarkerDto> = agent_run
        .trades
        .iter()
        .rev()
        .take(10)
        .map(|t| ArenaTradeMarkerDto {
            actor: "sumi_agent".to_owned(),
            side: format!("{:?}", t.side),
            entry_timestamp: t.entry_timestamp,
            entry_price: t.entry_price,
            exit_timestamp: t.exit_timestamp,
            exit_price: t.exit_price,
            net_pnl: t.net_pnl,
            r_multiple: t.r_multiple.unwrap_or(0.0),
            quarantined: false,
        })
        .collect();

    let agent_side = ArenaSideMetricsDto {
        label: format!("Sumi Agent ({})", playbook_short_code(agent_preset)),
        total_return_pct: agent_run.tearsheet.total_return_pct,
        max_drawdown_pct: agent_run.tearsheet.max_drawdown_pct,
        win_rate_pct: agent_run.tearsheet.win_rate_pct,
        profit_factor: agent_run.tearsheet.profit_factor,
        trade_count: agent_run.tearsheet.num_trades,
        quarantined_rule_violations: 0,
        discipline_leak_vnd: 0.0,
    };

    let portfolio_reference_human = portfolio_ref
        .filter(|p| !p.portfolio_closed_trades.is_empty())
        .map(|p| {
            build_arena_side_from_closed_trades(
                "Tham chiếu Toàn danh mục (0 lệnh trên mã này)".to_owned(),
                "PORTFOLIO",
                &p.portfolio_closed_trades,
                &p.portfolio_quarantined_ids,
                p.base_capital_vnd,
                false,
            )
            .0
        });

    let (
        comparison_mode,
        human_side,
        human_markers,
        trade_markers,
        user_trades_count_for_symbol,
        coaching_insight,
    ) = if !user_closed_trades.is_empty() {
        let user_cnt = user_closed_trades.len();
        let src_mode = portfolio_ref
            .and_then(|p| p.trade_source_mode.as_deref())
            .unwrap_or("twin_dojo_journal");
        let base_cap = portfolio_ref
            .map(|p| p.base_capital_vnd)
            .filter(|&v| v > 1.0)
            .unwrap_or(500_000_000.0);
        let label = if src_mode == "paper_broker_symbol_duel" {
            format!("Chủ hệ thống (Paper Broker trên {})", sym.symbol)
        } else {
            "Chủ hệ thống (Lệnh hợp lệ đã tách Sai quy tắc)".to_owned()
        };
        let (h_side, markers) = build_arena_side_from_closed_trades(
            label,
            &sym.ticker(),
            user_closed_trades,
            quarantined_trade_ids,
            base_cap,
            true,
        );
        let insight = if src_mode == "paper_broker_symbol_duel" {
            format!(
                "Mã {} chưa có lịch sử khớp lệnh đã đóng trong real_broker_transactions — Đấu trường đang so sánh trực tiếp trên {} lệnh Paper Broker của đúng mã {} (MaxDD {:.2}%).",
                sym.ticker(),
                user_cnt,
                sym.ticker(),
                h_side.max_drawdown_pct
            )
        } else {
            format!(
                "Đối chiếu trực tiếp {} lệnh/chiến dịch đã đóng trên mã {} (MaxDD {:.2}%, cách ly {} lệnh sai quy tắc, học phí rò rỉ {:.0} VND).",
                user_cnt,
                sym.ticker(),
                h_side.max_drawdown_pct,
                h_side.quarantined_rule_violations,
                h_side.discipline_leak_vnd
            )
        };
        (
            src_mode.to_owned(),
            h_side,
            markers.clone(),
            markers,
            user_cnt,
            insight,
        )
    } else if let Some(ref pref) = portfolio_reference_human {
        let insight = format!(
            "Mã {} chưa từng có lịch sử khớp lệnh đã đóng hay lệnh Paper Broker (user_trades_count_for_symbol = 0, trade_markers = []). Không lấy lệnh của mã khác gắn lên đồ thị {}; số liệu bên trái là thống kê tham chiếu toàn danh mục ({} lệnh hợp lệ, {} lệnh cách ly, MaxDD {:.2}%, học phí rò rỉ {:.0} VND).",
            sym.ticker(),
            sym.ticker(),
            pref.trade_count,
            pref.quarantined_rule_violations,
            pref.max_drawdown_pct,
            pref.discipline_leak_vnd
        );
        (
            "portfolio_reference_no_symbol_trades".to_owned(),
            pref.clone(),
            Vec::new(),
            Vec::new(),
            0,
            insight,
        )
    } else {
        let user_preset = parse_preset_flexible(user_playbook_opt.unwrap_or("S4"));
        let mut user_cfg = BacktestConfig::for_qmv_playbook(user_preset, 500_000_000.0);
        if user_preset != StrategyPresetKind::SumiV4PaFlipzoneVp {
            user_cfg.risk.min_pretrade_rr = Some(1.05);
            user_cfg.risk.setup_time_stop_bars = Some(4);
        }
        attach_vn_daily_context_from_store(Some(&store), &sym, tf, &candles, as_of, &mut user_cfg);
        let user_run = run_backtest_with_options(
            sym.ticker(),
            tf,
            &candles,
            &user_cfg,
            BacktestRunOptions::default(),
        );
        let markers: Vec<ArenaTradeMarkerDto> = user_run
            .trades
            .iter()
            .rev()
            .take(10)
            .map(|t| ArenaTradeMarkerDto {
                actor: "human".to_owned(),
                side: format!("{:?}", t.side),
                entry_timestamp: t.entry_timestamp,
                entry_price: t.entry_price,
                exit_timestamp: t.exit_timestamp,
                exit_price: t.exit_price,
                net_pnl: t.net_pnl,
                r_multiple: t.r_multiple.unwrap_or(0.0),
                quarantined: false,
            })
            .collect();
        let h_side = ArenaSideMetricsDto {
            label: format!(
                "Chiến lược Người dùng ({})",
                playbook_short_code(user_preset)
            ),
            total_return_pct: user_run.tearsheet.total_return_pct,
            max_drawdown_pct: user_run.tearsheet.max_drawdown_pct,
            win_rate_pct: user_run.tearsheet.win_rate_pct,
            profit_factor: user_run.tearsheet.profit_factor,
            trade_count: user_run.tearsheet.num_trades,
            quarantined_rule_violations: 0,
            discipline_leak_vnd: 0.0,
        };
        let insight = format!(
            "Chưa có lịch sử khớp lệnh hoặc Paper trên {} — đang so găng mô phỏng chiến lược {} vs Sumi Agent ({}).",
            sym.ticker(),
            playbook_short_code(user_preset),
            playbook_short_code(agent_preset)
        );
        (
            "strategy_benchmark_duel".to_owned(),
            h_side,
            markers,
            Vec::new(),
            0,
            insight,
        )
    };

    let (winner, verdict_vi) = if comparison_mode == "portfolio_reference_no_symbol_trades" {
        (
            "portfolio_reference".to_owned(),
            format!(
                "📊 {} chưa có lịch sử khớp lệnh/Paper (0 lệnh trên mã này). Tham chiếu toàn danh mục: {:+.2}% (MaxDD {:.2}%) | Sumi Agent trên {}: {:+.2}% (MaxDD {:.1}%).",
                sym.ticker(),
                human_side.total_return_pct,
                human_side.max_drawdown_pct,
                sym.ticker(),
                agent_side.total_return_pct,
                agent_side.max_drawdown_pct
            ),
        )
    } else if human_side.total_return_pct > agent_side.total_return_pct + 0.25 {
        (
            "human".to_owned(),
            format!(
                "🏆 Bạn dẫn trước Sumi Agent ({:+.2}% vs {:+.2}%)! Có thể đúc kết thiết lập của bạn qua cổng WFO 5-Fold.",
                human_side.total_return_pct, agent_side.total_return_pct
            ),
        )
    } else if agent_side.total_return_pct > human_side.total_return_pct + 0.25 {
        (
            "sumi_agent".to_owned(),
            format!(
                "🤖 Sumi Agent dẫn trước ({:+.2}% vs {:+.2}%, MaxDD {:.1}%) nhờ lọc chặt cổng R:R > 1.0 & chặn lãi Keylevel Medio.",
                agent_side.total_return_pct,
                human_side.total_return_pct,
                agent_side.max_drawdown_pct
            ),
        )
    } else {
        (
            "draw".to_owned(),
            "🤝 Hai bên ngang sức sát nút dưới cùng điều kiện phí 0.15%, thuế 0.10% và khóa T+2."
                .to_owned(),
        )
    };

    Ok(HumanVsAgentArenaReport {
        symbol: sym.ticker(),
        interval: interval_str.to_owned(),
        comparison_mode,
        human: human_side,
        sumi_agent: agent_side,
        winner,
        verdict_vi,
        human_markers,
        agent_markers,
        user_trades_count_for_symbol,
        trade_markers,
        portfolio_reference_human,
        coaching_insight,
    })
}

// ============================================================================
// Dispatcher for All 19 `Sumi Agent` MCP Tools (`< 6 KB` Enforced)
// ============================================================================

pub fn dispatch_agent_mcp_tool(
    name: &str,
    args: &Value,
    market_db_override: Option<&Path>,
    data_dir_override: Option<&Path>,
) -> Result<Value, String> {
    let raw_out = match name {
        "sumi_market_topdown_radar" => {
            let as_of = args.get("as_of").and_then(Value::as_str);
            let store = open_market_store(market_db_override)
                .ok_or_else(|| "Không mở được sumi_market.db".to_owned())?;
            let cutoff_sec = as_of
                .and_then(vn_as_of_end_of_day_ms)
                .map(|ms| ms.div_euclid(1_000));
            let cutoff_ms = as_of.and_then(vn_as_of_end_of_day_ms);
            let unadj_map = store
                .load_vn_unadjusted_close_map(cutoff_ms)
                .unwrap_or_default();
            let yumeko_div_map = {
                let bridge = YumekoReadOnlyBridge::discover_default();
                if bridge.is_available() {
                    bridge.read_division_daily_map(as_of).unwrap_or_default()
                } else {
                    std::collections::HashMap::new()
                }
            };

            struct OwnedSym {
                symbol: String,
                group: QmvSectorGroup,
                tier: QmvMoneyTier,
                raw_px: Option<f64>,
                candles: Vec<Candle>,
                raw_candles: Vec<Candle>,
            }
            let radar_qmode = match cutoff_ms {
                Some(cut) => BarQueryMode::Forward {
                    before_ms: cut.saturating_add(1),
                },
                None => BarQueryMode::Init,
            };
            let use_historical_pit = as_of
                .map(str::trim)
                .is_some_and(|s| s.len() == 10 && s < "2025-01-01");
            let mut owned = Vec::new();
            for s in store
                .search_local_symbols("", None, 2_500)
                .unwrap_or_default()
            {
                if !matches!(s.exchange.as_str(), "HOSE" | "HNX" | "UPCOM")
                    || s.market_type == "index"
                    || s.symbol.starts_with("VN30F")
                    || sumi_data::cafef_importer::is_vn_covered_warrant_ticker(&s.symbol)
                    || sumi_data::cafef_importer::is_vn_etf_or_fund_ticker(&s.symbol)
                {
                    continue;
                }
                let Ok(key) = SymbolKey::parse(&s.ticker) else {
                    continue;
                };
                let Ok(page) = store.query_bars(
                    &SeriesKey::new(&key, Interval::D1, Adjustment::Splits),
                    radar_qmode,
                    240,
                ) else {
                    continue;
                };
                if page.bars.len() < 25 {
                    continue;
                }
                let raw_candles: Vec<Candle> = if use_historical_pit {
                    store
                        .query_bars(
                            &SeriesKey::new(&key, Interval::D1, Adjustment::Unadjusted),
                            radar_qmode,
                            120,
                        )
                        .map(|p| {
                            p.bars
                                .iter()
                                .map(|b| b.to_core_candle(Interval::D1))
                                .collect()
                        })
                        .unwrap_or_default()
                } else {
                    Vec::new()
                };
                let sym_up = s.symbol.to_ascii_uppercase();
                let prof = lookup_qmv_profile(&sym_up);
                let div_opt = yumeko_div_map.get(&sym_up);
                let div_hint = div_opt.map(|d| {
                    (
                        d.qmv_sector_code.as_deref(),
                        d.icb_code.as_deref(),
                        d.icb_name.as_deref(),
                    )
                });
                let (grp, _) = sumi_data::PitUniverseTierCache::global().resolve_symbol_sector(
                    Some(&store),
                    &sym_up,
                    div_hint,
                );
                let raw_px = unadj_map
                    .get(&s.ticker)
                    .or_else(|| unadj_map.get(&sym_up))
                    .copied()
                    .or_else(|| raw_candles.last().map(|b| b.close))
                    .or_else(|| div_opt.and_then(|d| d.close_vnd));
                let last_split_px = page.bars.last().map(|b| b.close).unwrap_or(0.0);
                let eff_px = raw_px.unwrap_or(last_split_px);
                let mut tier = prof
                    .map(|p| p.money_tier)
                    .or_else(|| div_opt.and_then(|d| QmvMoneyTier::parse_str(&d.money_tier_code)))
                    .unwrap_or(QmvMoneyTier::Dt3);
                if eff_px > 0.0
                    && eff_px < 10_000.0
                    && matches!(tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2)
                {
                    tier = QmvMoneyTier::Dt3;
                }
                let candles: Vec<Candle> = page
                    .bars
                    .iter()
                    .map(|b| b.to_core_candle(Interval::D1))
                    .collect();
                let mut raw_candles_eff = raw_candles;
                if raw_candles_eff.is_empty()
                    && let (Some(rpx), Some(last_c)) = (raw_px, candles.last())
                    && rpx > 0.0
                {
                    raw_candles_eff.push(Candle {
                        open: rpx,
                        high: rpx,
                        low: rpx,
                        close: rpx,
                        ..last_c.clone()
                    });
                }
                owned.push(OwnedSym {
                    symbol: s.symbol,
                    group: grp,
                    tier,
                    raw_px,
                    candles,
                    raw_candles: raw_candles_eff,
                });
            }
            let tier_cache = sumi_data::PitUniverseTierCache::global();
            if let Some(dyn_tiers) = tier_cache.resolve_live_tiers_at(&store, cutoff_sec) {
                for o in &mut owned {
                    if let Some(&(t, _)) = dyn_tiers.get(&o.symbol.to_ascii_uppercase()) {
                        o.tier = t;
                    } else if use_historical_pit {
                        o.tier = QmvMoneyTier::Dt3;
                    }
                    if o.raw_px.is_some_and(|p| p > 0.0 && p < 10_000.0)
                        && matches!(o.tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2)
                    {
                        o.tier = QmvMoneyTier::Dt3;
                    }
                }
            } else if use_historical_pit && let Some(cut_s) = cutoff_sec {
                let pit_feeds: Vec<PitUniverseFeedInput<'_>> = owned
                    .iter()
                    .map(|o| PitUniverseFeedInput {
                        symbol: &o.symbol,
                        adjusted_candles: &o.candles,
                        raw_unadjusted_candles: (!o.raw_candles.is_empty())
                            .then_some(o.raw_candles.as_slice()),
                    })
                    .collect();
                let pit_tbl =
                    PitQuarterlyUniverseTable::build(&pit_feeds, PitQuarterConfig::default());
                for o in &mut owned {
                    o.tier = pit_tbl.tier_at(&o.symbol, cut_s);
                    if o.raw_px.is_some_and(|p| p > 0.0 && p < 10_000.0)
                        && matches!(o.tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2)
                    {
                        o.tier = QmvMoneyTier::Dt3;
                    }
                }
            } else if owned.len() >= 100 {
                let pit_feeds: Vec<PitUniverseFeedInput<'_>> = owned
                    .iter()
                    .map(|o| PitUniverseFeedInput {
                        symbol: &o.symbol,
                        adjusted_candles: &o.candles,
                        raw_unadjusted_candles: (!o.raw_candles.is_empty())
                            .then_some(o.raw_candles.as_slice()),
                    })
                    .collect();
                let dyn_tiers = resolve_live_pit_dt1_dt2_tiers(&pit_feeds, cutoff_sec);
                for o in &mut owned {
                    if let Some(&(t, _)) = dyn_tiers.get(&o.symbol.to_ascii_uppercase()) {
                        o.tier = t;
                    }
                    if o.raw_px.is_some_and(|p| p > 0.0 && p < 10_000.0)
                        && matches!(o.tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2)
                    {
                        o.tier = QmvMoneyTier::Dt3;
                    }
                }
            }
            let vni_candles: Vec<Candle> = SymbolKey::new("HOSE", "VNINDEX")
                .ok()
                .and_then(|vk| {
                    store
                        .query_bars(
                            &SeriesKey::new(&vk, Interval::D1, Adjustment::Splits),
                            radar_qmode,
                            240,
                        )
                        .ok()
                })
                .map(|p| {
                    p.bars
                        .iter()
                        .map(|b| b.to_core_candle(Interval::D1))
                        .collect()
                })
                .unwrap_or_default();
            let feeds: Vec<QmvUniverseSymbolFeed<'_>> = owned
                .iter()
                .map(|o| QmvUniverseSymbolFeed {
                    symbol: &o.symbol,
                    sector_group: o.group,
                    money_tier: o.tier,
                    raw_unadjusted_close: o.raw_px,
                    candles: &o.candles,
                })
                .collect();
            let (breadth, nine_ball) = compute_qmv_topdown_radar_with_vnindex(
                &feeds,
                (!vni_candles.is_empty()).then_some(vni_candles.as_slice()),
                cutoff_sec,
            );
            let mut pit_dt12_total = 0usize;
            let mut pit_dt12_above_sma50 = 0usize;
            for o in &owned {
                if matches!(o.tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2) && o.candles.len() >= 50
                {
                    pit_dt12_total += 1;
                    let sma50 = o.candles[o.candles.len() - 50..]
                        .iter()
                        .map(|c| c.close)
                        .sum::<f64>()
                        / 50.0;
                    if o.candles.last().is_some_and(|c| c.close >= sma50) {
                        pit_dt12_above_sma50 += 1;
                    }
                }
            }
            let pit_breadth_sma50_pct = if pit_dt12_total > 0 {
                Some((pit_dt12_above_sma50 as f64 / pit_dt12_total as f64) * 100.0)
            } else if !owned.is_empty() {
                Some(breadth.bbs50_pct)
            } else {
                None
            };
            let market_slot_gearbox = sumi_core::indicators::compute_causal_market_slot_gearbox(
                (!vni_candles.is_empty()).then_some(vni_candles.as_slice()),
                pit_breadth_sma50_pct,
            );
            let tactical_phase = sumi_core::scanner::classify_market_tactical_phase(
                market_slot_gearbox,
                &breadth,
                &nine_ball,
            );
            json!({
                "advisoryOnly": true,
                "asOf": as_of,
                "exposureCeiling": breadth.exposure_ceiling,
                "sentiment": breadth.sentiment,
                "participatingCount": breadth.participating_count,
                "dt1Dt2BreadthCount": breadth.dt1_dt2_breadth_count,
                "vnindexUptrend": breadth.vnindex_uptrend,
                "bbs20Pct": breadth.bbs20_pct,
                "bbs50Pct": breadth.bbs50_pct,
                "bbs200Pct": breadth.bbs200_pct,
                "marketSlotGearbox": market_slot_gearbox,
                "tacticalPhase": tactical_phase,
                "leadingBallId": nine_ball.leading_ball_id,
                "dt3OverheatWarning": nine_ball.dt3_overheat_warning,
                "guardChangeRedAlert": nine_ball.guard_change_red_alert,
                "alertBannerVi": nine_ball.alert_banner_vi,
                "pennyCellInflowPct": nine_ball.penny_cell.inflow_pct,
                "cells": nine_ball.cells.iter().map(|c| json!({
                    "cellId": c.cell_id,
                    "inflowPct": c.inflow_pct,
                    "accel5dPct": c.flow_accel_5d,
                    "topLeaders": c.top_tickers,
                })).collect::<Vec<_>>(),
            })
        }

        "sumi_symbol_6step_diagnosis" => {
            let sym = args
                .get("symbol")
                .or_else(|| args.get("ticker"))
                .and_then(Value::as_str)
                .ok_or_else(|| "Thiếu tham số `symbol`".to_owned())?;
            let iv = args.get("interval").and_then(Value::as_str).unwrap_or("1D");
            let as_of = args.get("as_of").and_then(Value::as_str);
            let blind = args.get("blind_alias").and_then(Value::as_str);
            let (diag_val, _) =
                build_advisor_context_and_diagnosis(sym, iv, as_of, blind, market_db_override)?;
            diag_val
        }

        "sumi_symbol_fox_dna" => {
            let sym_raw = args
                .get("symbol")
                .or_else(|| args.get("ticker"))
                .and_then(Value::as_str)
                .ok_or_else(|| "Thiếu tham số `symbol`".to_owned())?;
            let as_of = args.get("as_of").and_then(Value::as_str);
            let sym = parse_symbol_key_flexible(sym_raw)?;
            let store = open_market_store(market_db_override);
            let (candles, unadj) = load_causal_candles(store.as_ref(), &sym, "1D", as_of, 1_000);
            let bench_sym = SymbolKey::new("HOSE", "VNINDEX").unwrap();
            let (bench, _) = load_causal_candles(store.as_ref(), &bench_sym, "1D", as_of, 1_000);
            let (_, limit_pct, is_deriv_t0) = venue_for_symbol(&sym);
            let blind_locked = is_blind_lock_active();
            let tier_cache = sumi_data::PitUniverseTierCache::global();
            let fox_cut_sec = as_of
                .and_then(vn_as_of_end_of_day_ms)
                .map(|ms| ms.div_euclid(1_000));
            let (known_tier, known_sector) = if is_deriv_t0 || blind_locked {
                (None, None)
            } else {
                let bridge = YumekoReadOnlyBridge::discover_default();
                let div_entry = bridge
                    .is_available()
                    .then(|| bridge.read_division_daily_map(as_of).ok())
                    .flatten()
                    .and_then(|mut m| m.remove(&sym.symbol.to_ascii_uppercase()));
                let div_tier = div_entry
                    .as_ref()
                    .and_then(|d| QmvMoneyTier::parse_str(&d.money_tier_code));
                let div_hint = div_entry.as_ref().map(|d| {
                    (
                        d.qmv_sector_code.as_deref(),
                        d.icb_code.as_deref(),
                        d.icb_name.as_deref(),
                    )
                });
                let (pt, _) = tier_cache.resolve_pit_tier_fast(
                    store.as_ref(),
                    &sym.symbol,
                    fox_cut_sec,
                    unadj,
                    div_tier,
                );
                let (_, sec) =
                    tier_cache.resolve_symbol_sector(store.as_ref(), &sym.symbol, div_hint);
                (Some(pt), Some(sec))
            };
            let dna = compute_fox_dna_profile_with_taxonomy(
                (!blind_locked).then_some(sym.symbol.as_str()),
                &candles,
                (!bench.is_empty()).then_some(bench.as_slice()),
                unadj,
                limit_pct,
                known_tier,
                known_sector,
            );
            let bo_cung = detect_bo_cung_manipulation(&candles);
            json!({
                "symbol": sym.ticker(),
                "asOf": as_of,
                "foxDna": dna,
                "boCungAudit": bo_cung,
            })
        }

        "sumi_screener_scan" => {
            let as_of = args.get("as_of").and_then(Value::as_str);
            let ball_filter = args
                .get("ball_filter")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_ascii_uppercase();
            let preset_or_rules = args
                .get("preset_or_rules")
                .and_then(Value::as_str)
                .unwrap_or("sumi_v4")
                .trim();
            let rule_norm = preset_or_rules.to_ascii_lowercase();
            let explicit_catalog_ids: Vec<usize> = preset_or_rules
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .filter_map(|tok| {
                    let norm_tok = if tok.eq_ignore_ascii_case("sumi_v4.tier1_flow_gate_pass") {
                        "sumi_v4.tier1_flow_gate"
                    } else {
                        tok
                    };
                    sumi_core::scanner::SIGNAL_CATALOG.iter().position(|e| {
                        e.id.eq_ignore_ascii_case(norm_tok)
                            || e.ast_alias.eq_ignore_ascii_case(norm_tok)
                    })
                })
                .collect();
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .map_or(12, |n| (n as usize).clamp(1, 15));
            let store = open_market_store(market_db_override)
                .ok_or_else(|| "Không mở được sumi_market.db".to_owned())?;

            let bridge = YumekoReadOnlyBridge::discover_default();
            let yumeko_qmv_map = if bridge.is_available() {
                bridge
                    .read_latest_qmv_screener_map(as_of)
                    .unwrap_or_default()
            } else {
                std::collections::HashMap::new()
            };
            let vni_sym = SymbolKey::new("HOSE", "VNINDEX").unwrap();
            let (vni_candles, _) = load_causal_candles(Some(&store), &vni_sym, "1D", as_of, 160);
            let (vni_r20, vni_r60) = if vni_candles.len() >= 22 {
                let n = vni_candles.len();
                let vc = vni_candles[n - 1].close;
                let vc20 = vni_candles[n.saturating_sub(21)].close.max(1e-6);
                let vc60 = vni_candles[n.saturating_sub(61)].close.max(1e-6);
                ((vc - vc20) / vc20, (vc - vc60) / vc60)
            } else {
                (0.0, 0.0)
            };

            struct RawCand {
                ticker: String,
                symbol: String,
                exchange: String,
                candles: Vec<Candle>,
                raw_candles: Vec<Candle>,
                unadj: Option<f64>,
            }
            let scan_cut_ms = as_of.and_then(vn_as_of_end_of_day_ms);
            let scan_qmode = match scan_cut_ms {
                Some(cut) => BarQueryMode::Forward {
                    before_ms: cut.saturating_add(1),
                },
                None => BarQueryMode::Init,
            };
            let all_pit_enriched = store
                .load_all_enriched_pit_quarterly_fundamentals()
                .unwrap_or_default();
            let mut raw_cands = Vec::new();
            for s in store
                .search_local_symbols("", None, 2_500)
                .unwrap_or_default()
            {
                if !matches!(s.exchange.as_str(), "HOSE" | "HNX" | "UPCOM")
                    || s.market_type == "index"
                    || s.symbol.starts_with("VN30F")
                    || sumi_data::cafef_importer::is_vn_covered_warrant_ticker(&s.symbol)
                    || sumi_data::cafef_importer::is_vn_etf_or_fund_ticker(&s.symbol)
                {
                    continue;
                }
                let Ok(key) = SymbolKey::parse(&s.ticker) else {
                    continue;
                };
                let (candles, unadj) = load_causal_candles(Some(&store), &key, "1D", as_of, 140);
                if candles.len() < 60 {
                    continue;
                }
                let raw_candles: Vec<Candle> = store
                    .query_bars(
                        &SeriesKey::new(&key, Interval::D1, Adjustment::Unadjusted),
                        scan_qmode,
                        80,
                    )
                    .map(|p| {
                        p.bars
                            .iter()
                            .map(|b| b.to_core_candle(Interval::D1))
                            .collect()
                    })
                    .unwrap_or_default();
                raw_cands.push(RawCand {
                    ticker: s.ticker,
                    symbol: s.symbol,
                    exchange: s.exchange,
                    candles,
                    raw_candles,
                    unadj,
                });
            }

            let scan_cut_sec = scan_cut_ms.map(|ms| ms.div_euclid(1_000));
            let tier_cache = sumi_data::PitUniverseTierCache::global();
            let cached_live_tiers = tier_cache.resolve_live_tiers_at(&store, scan_cut_sec);
            let fallback_live_tiers = if cached_live_tiers.is_none() {
                let pit_feeds: Vec<PitUniverseFeedInput<'_>> = raw_cands
                    .iter()
                    .map(|rc| PitUniverseFeedInput {
                        symbol: &rc.symbol,
                        adjusted_candles: &rc.candles,
                        raw_unadjusted_candles: (!rc.raw_candles.is_empty())
                            .then_some(rc.raw_candles.as_slice()),
                    })
                    .collect();
                Some(resolve_live_pit_dt1_dt2_tiers(&pit_feeds, scan_cut_sec))
            } else {
                None
            };
            let live_tiers_ref = cached_live_tiers
                .as_deref()
                .or(fallback_live_tiers.as_ref())
                .unwrap();

            let mut hits = Vec::new();
            for rc in &raw_cands {
                let last_ts = rc.candles.last().map_or(0, |b| b.timestamp);
                let sym_up = rc.symbol.to_ascii_uppercase();
                let mut eff_tier = live_tiers_ref
                    .get(&sym_up)
                    .map_or(QmvMoneyTier::Dt3, |(t, _)| *t);
                if eff_tier == QmvMoneyTier::Dt3
                    && raw_cands.len() < 50
                    && as_of.is_none()
                    && let Some(p) = lookup_qmv_profile(&rc.symbol)
                    && matches!(p.money_tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2)
                    && rc.unadj.unwrap_or(rc.candles.last().unwrap().close) >= 10_000.0
                {
                    eff_tier = p.money_tier;
                }
                if rc.unadj.is_some_and(|p| p > 0.0 && p < 10_000.0) {
                    eff_tier = QmvMoneyTier::Dt3;
                }
                let (grp, eff_sector) =
                    tier_cache.resolve_symbol_sector(Some(&store), &rc.symbol, None);
                if !ball_filter.is_empty() {
                    let tier_str = eff_tier.code();
                    if !ball_filter.contains(tier_str) && !ball_filter.contains(grp.code()) {
                        continue;
                    }
                } else if !matches!(eff_tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2) {
                    continue;
                }
                if detect_bo_cung_manipulation(&rc.candles).is_bo_cung {
                    continue;
                }
                let lim_pct = match rc.exchange.as_str() {
                    "UPCOM" => 0.15,
                    "HNX" => 0.10,
                    _ => 0.07,
                };
                if let Some(mut diag) = evaluate_qmv_pa_unified_diagnosis_with_taxonomy(
                    Some(&rc.symbol),
                    &rc.candles,
                    (!rc.raw_candles.is_empty()).then_some(rc.raw_candles.as_slice()),
                    (!vni_candles.is_empty()).then_some(vni_candles.as_slice()),
                    rc.unadj,
                    lim_pct,
                    Some(eff_tier),
                    Some(eff_sector),
                    false,
                ) {
                    if let Some(real_q) = yumeko_qmv_map.get(&rc.symbol.to_ascii_uppercase())
                        && real_q.fresh_within_5_sessions
                    {
                        sumi_core::indicators::override_blackbox_bar_with_qmv_real(
                            &mut diag.qmv_blackbox,
                            real_q.tmc,
                            None,
                            None,
                            real_q.dspi,
                            None,
                            real_q.trading_score,
                            real_q.money_in_today,
                            real_q.reversal_up_t_plus,
                        );
                        sumi_core::fox_dna::recompute_diagnosis_after_blackbox_override(
                            &mut diag,
                            &rc.candles,
                            true,
                            false,
                            true,
                        );
                    }
                    let n_c = rc.candles.len();
                    let c_now = rc.candles[n_c - 1].close;
                    let c20 = rc.candles[n_c.saturating_sub(21)].close.max(1e-6);
                    let c60 = rc.candles[n_c.saturating_sub(61)].close.max(1e-6);
                    let rs20 = ((c_now - c20) / c20) - vni_r20;
                    let rs60 = ((c_now - c60) / c60) - vni_r60;
                    let vetoed = matches!(
                        diag.action_stance.as_str(),
                        "STAND_ASIDE_OR_REDUCE" | "AVOID" | "DEFENSIVE_TRIM"
                    );
                    let sig_opt = diag.sumi_v4_signature.as_ref();
                    let rule_matched = if !explicit_catalog_ids.is_empty() {
                        let last_i = rc.candles.len() - 1;
                        let mut lazy_mat: Option<sumi_core::scanner::PrecomputedCatalogMatrix> =
                            None;
                        explicit_catalog_ids.iter().all(|&cid| {
                            let entry = &sumi_core::scanner::SIGNAL_CATALOG[cid];
                            if entry.id.starts_with("sumi_v4.") {
                                if rc.candles.len() < entry.warmup_bars {
                                    return false;
                                }
                                let Some(s) = sig_opt else {
                                    return false;
                                };
                                return match entry.id {
                                    "sumi_v4.tier1_flow_gate" => s.tier1_overall_pass,
                                    "sumi_v4.native_bb_supply_dryup" => s.supply_dryup_bull,
                                    "sumi_v4.native_bb_stealth_accum" => s.stealth_accumulation,
                                    "sumi_v4.m2_breakout_2_3_lvn" => {
                                        s.buy_signal
                                            == sumi_core::indicators::SumiV4BuySignalKind::TriggerM2BreakoutLvn
                                    }
                                    "sumi_v4.m3_flipzone_retest_2a2" => {
                                        s.buy_signal
                                            == sumi_core::indicators::SumiV4BuySignalKind::TriggerM3FlipRetest
                                    }
                                    "sumi_v4.retail_fomo_veto_82" => s.retail_fomo_veto,
                                    _ => false,
                                };
                            }
                            let mat = lazy_mat.get_or_insert_with(|| {
                                sumi_core::scanner::PrecomputedCatalogMatrix::compute(&rc.candles)
                            });
                            mat.point_at(cid, last_i)
                                .is_some_and(|p| p.quality.is_valid() && p.bool_value == Some(true))
                        })
                    } else {
                        match rule_norm.as_str() {
                            "m2" | "breakout_lvn" => sig_opt.is_some_and(|s| {
                                s.buy_signal
                                    == sumi_core::indicators::SumiV4BuySignalKind::TriggerM2BreakoutLvn
                            }),
                            "m3" | "flip_retest" => sig_opt.is_some_and(|s| {
                                s.buy_signal
                                    == sumi_core::indicators::SumiV4BuySignalKind::TriggerM3FlipRetest
                            }),
                            "m1" | "watch_m1" => sig_opt.is_some_and(|s| {
                                s.buy_signal
                                    == sumi_core::indicators::SumiV4BuySignalKind::WatchM1Support
                            }),
                            "m2_m3" | "actionable" => {
                                sig_opt.is_some_and(|s| s.buy_signal.is_actionable_entry())
                            }
                            "tier1" | "flow" => sig_opt.is_some_and(|s| s.tier1_overall_pass),
                            "dryup" | "2a2" => {
                                sig_opt.is_some_and(|s| s.supply_dryup_bull && s.tier1_overall_pass)
                            }
                            "stealth" => sig_opt
                                .is_some_and(|s| s.stealth_accumulation && s.tier1_overall_pass),
                            _ => {
                                !vetoed
                                    && sig_opt.is_some_and(|s| {
                                        s.buy_signal.is_actionable_entry()
                                            || (s.tier1_overall_pass
                                                && (s.buy_signal
                                                    == sumi_core::indicators::SumiV4BuySignalKind::WatchM1Support
                                                    || diag.pa_medio.pullback_ended_trigger
                                                    || diag.qmv_blackbox.stars >= 3))
                                    })
                                    && (rs60 >= -0.02 || rs20 >= 0.0)
                            }
                        }
                    };
                    if rule_matched {
                        let dt1_bonus = if eff_tier == QmvMoneyTier::Dt1 {
                            10.0
                        } else {
                            0.0
                        };
                        let rs_bonus = (rs60 * 50.0 + rs20 * 35.0).clamp(-10.0, 30.0);
                        let trigger_bonus = sig_opt.map_or(0.0, |s| {
                            if s.buy_signal.is_actionable_entry() {
                                35.0
                            } else if s.tier1_overall_pass {
                                12.0
                            } else {
                                0.0
                            }
                        });
                        let prio = sig_opt.map_or(50.0, |s| s.priority_score);
                        let score = trigger_bonus
                            + prio * 0.55
                            + f64::from(diag.qmv_blackbox.stars) * 6.0
                            + dt1_bonus
                            + rs_bonus;
                        let eval_ts_ms =
                            scan_cut_ms.unwrap_or_else(|| last_ts.saturating_mul(1_000));
                        let sym_up = rc.symbol.to_ascii_uppercase();
                        let pit_val = SymbolKey::parse(&rc.ticker)
                            .ok()
                            .zip(all_pit_enriched.get(&sym_up))
                            .and_then(|(sk, q_rows)| {
                                let sp_b = store
                                    .query_sourced_daily_valuation_bars(
                                        &SeriesKey::new(&sk, Interval::D1, Adjustment::Splits),
                                        Some(eval_ts_ms),
                                        260,
                                    )
                                    .unwrap_or_default();
                                let un_b = store
                                    .query_sourced_daily_valuation_bars(
                                        &SeriesKey::new(&sk, Interval::D1, Adjustment::Unadjusted),
                                        Some(eval_ts_ms),
                                        260,
                                    )
                                    .unwrap_or_default();
                                sumi_data::compute_pit_split_adjusted_live_valuation(
                                    q_rows, &sp_b, &un_b, eval_ts_ms,
                                )
                            });
                        let round1 = |v: f64| (v * 10.0).round() / 10.0;
                        let round2 = |v: f64| (v * 100.0).round() / 100.0;
                        let mut cand_map = serde_json::Map::new();
                        cand_map.insert("ticker".to_owned(), json!(rc.ticker));
                        cand_map.insert("tier".to_owned(), json!(eff_tier.code()));
                        cand_map.insert("close".to_owned(), json!(round2(diag.last_close)));
                        cand_map.insert("stars".to_owned(), json!(diag.qmv_blackbox.stars));
                        cand_map.insert("rs60Pct".to_owned(), json!(round1(rs60 * 100.0)));
                        cand_map.insert("stance".to_owned(), json!(diag.action_stance));
                        if let Some(bs) = sig_opt.map(|s| s.buy_signal) {
                            cand_map.insert("buySignal".to_owned(), json!(bs));
                        }
                        if let Some(eq) = sig_opt.and_then(|s| s.qmv_webapp_signal_equiv) {
                            cand_map.insert("qmvSignalEquiv".to_owned(), json!(eq));
                        }
                        cand_map.insert("priorityScore".to_owned(), json!(round1(prio)));
                        if let Some(fz) = sig_opt.and_then(|s| s.flip_zone_price) {
                            cand_map.insert("flipZone".to_owned(), json!(round2(fz)));
                        }
                        if let Some(th) = sig_opt.and_then(|s| s.recommended_target_hvn) {
                            cand_map.insert("targetHvn".to_owned(), json!(round2(th)));
                        }
                        if let Some(rr) = sig_opt.and_then(|s| s.causal_rr_to_hvn) {
                            cand_map.insert("causalRr".to_owned(), json!(round2(rr)));
                        }
                        if let Some(kl) = diag.pa_medio.imp_keylevel {
                            cand_map.insert("medioKeylevel".to_owned(), json!(round2(kl)));
                        }
                        cand_map.insert(
                            "optimalR".to_owned(),
                            json!(round2(diag.fox_dna.optimal_fixed_r)),
                        );
                        if let Some(ref pv) = pit_val {
                            if let Some(pe) = pv.pe {
                                cand_map.insert("pe".to_owned(), json!(round1(pe)));
                            }
                            if let Some(pb) = pv.pb {
                                cand_map.insert("pb".to_owned(), json!(round2(pb)));
                            }
                            if let Some(mc) = pv.market_cap_bn {
                                cand_map.insert("marketCapBn".to_owned(), json!(round1(mc)));
                            }
                            if let Some(ml) = pv.minority_leakage_pct {
                                cand_map.insert("minorityLeakagePct".to_owned(), json!(round1(ml)));
                            }
                            if pv.valuation_anomaly_flag {
                                cand_map.insert("valuationAnomalyFlag".to_owned(), json!(true));
                            }
                        }
                        hits.push((score, Value::Object(cand_map)));
                    }
                }
            }
            hits.sort_by(|a, b| b.0.total_cmp(&a.0));
            let total_matched_count = hits.len();
            let top: Vec<Value> = hits.into_iter().take(limit).map(|(_, v)| v).collect();
            let mut out = json!({
                "asOf": as_of,
                "ballFilter": ball_filter,
                "presetOrRules": preset_or_rules,
                "totalMatchedCount": total_matched_count,
                "returnedCount": top.len(),
                "matchedCount": top.len(),
                "candidates": top,
            });
            // Bound inner JSON string to <= 5,100 bytes so JSON-RPC 2.0 `\"` escaping (+750..850 B)
            // always remains <= 5,950 <= 6,144 bytes without silent truncation!
            while serde_json::to_string(&out).map_or(0, |s| s.len()) > 5_100 {
                if let Some(arr) = out.get_mut("candidates").and_then(Value::as_array_mut)
                    && arr.len() > 1
                {
                    arr.pop();
                    let new_len = arr.len();
                    out["returnedCount"] = json!(new_len);
                    out["matchedCount"] = json!(new_len);
                    continue;
                }
                break;
            }
            out
        }

        "sumi_strategy_fit_ranker" => {
            let sym_raw = args
                .get("symbol")
                .or_else(|| args.get("ticker"))
                .and_then(Value::as_str)
                .ok_or_else(|| "Thiếu tham số `symbol`".to_owned())?;
            let iv = args.get("interval").and_then(Value::as_str).unwrap_or("1D");
            let as_of = args.get("as_of").and_then(Value::as_str);
            let lookback = args
                .get("lookback_bars")
                .and_then(Value::as_u64)
                .map_or(2_500_usize, |n| (n as usize).clamp(300, 4_000));
            let sym = parse_symbol_key_flexible(sym_raw)?;
            let store = open_market_store(market_db_override)
                .ok_or_else(|| "Không mở được sumi_market.db".to_owned())?;
            let (candles, _) = load_causal_candles(Some(&store), &sym, iv, as_of, lookback);
            if candles.len() < 30 {
                return Err("Cần >= 30 nến để xếp hạng 11 Playbook S1..S11".to_owned());
            }
            let tf = iv
                .parse::<Interval>()
                .ok()
                .and_then(Interval::to_core_timeframe)
                .unwrap_or(Timeframe::D1);
            let (_, _, is_deriv_t0) = venue_for_symbol(&sym);
            let vnindex_ok_days = if is_deriv_t0 {
                None
            } else {
                load_vnindex_non_downtrend_days_from_store(Some(&store), as_of)
            };

            let vnindex_d1 = if is_deriv_t0 || tf != Timeframe::D1 {
                None
            } else {
                load_causal_vnindex_d1_from_store(
                    Some(&store),
                    as_of,
                    candles.last().map(|c| c.timestamp),
                )
            };
            let raw_unadj_d1 = if is_deriv_t0 || tf != Timeframe::D1 {
                None
            } else {
                load_causal_unadjusted_d1_from_store(
                    Some(&store),
                    &sym,
                    as_of,
                    candles.last().map(|c| c.timestamp),
                    8_000,
                )
            };

            let mut ranked = Vec::new();
            for pb in StrategyPresetKind::QMV_PLAYBOOKS {
                let mut cfg = BacktestConfig::for_qmv_playbook(pb, 500_000_000.0);
                cfg.benchmark_non_downtrend_days = vnindex_ok_days.clone();
                cfg.benchmark_candles = vnindex_d1.clone();
                cfg.raw_unadjusted_candles = raw_unadj_d1.clone();
                if is_deriv_t0 {
                    cfg.lot_step = 1.0;
                    cfg.tax_sell_bps = 0.0;
                    cfg.risk.min_holding_bars = 0;
                    cfg.enforce_vn_microstructure = false;
                    if pb == StrategyPresetKind::PaTwoWayDerivatives {
                        cfg.direction_mode = sumi_core::backtest::StrategyDirectionMode::LongShort;
                    }
                }
                let res = run_backtest_with_options(
                    sym.ticker(),
                    tf,
                    &candles,
                    &cfg,
                    BacktestRunOptions::default(),
                );
                let mfe = compute_mfe_optimal_r_table(&res.trades, 4.0);
                let pf_clean = res
                    .tearsheet
                    .profit_factor
                    .filter(|v| v.is_finite())
                    .map(|v| (v * 100.0).round() / 100.0);
                let pf_bonus = pf_clean.unwrap_or(0.0).min(4.0) * 12.0;
                let score = res.tearsheet.total_return_pct - res.tearsheet.max_drawdown_pct * 0.4
                    + pf_bonus
                    + res.tearsheet.win_rate_pct * 0.15;
                let is_deprecated = pb.is_deprecated_for_live_capital();
                let mut row_obj = serde_json::Map::new();
                row_obj.insert("playbook".to_owned(), json!(playbook_short_code(pb)));
                row_obj.insert("label".to_owned(), json!(pb.short_label()));
                row_obj.insert(
                    "returnPct".to_owned(),
                    json!((res.tearsheet.total_return_pct * 100.0).round() / 100.0),
                );
                row_obj.insert(
                    "maxDdPct".to_owned(),
                    json!((res.tearsheet.max_drawdown_pct * 100.0).round() / 100.0),
                );
                row_obj.insert(
                    "winRatePct".to_owned(),
                    json!((res.tearsheet.win_rate_pct * 10.0).round() / 10.0),
                );
                row_obj.insert("profitFactor".to_owned(), json!(pf_clean));
                row_obj.insert("trades".to_owned(), json!(res.tearsheet.num_trades));
                row_obj.insert("optimalFixedR".to_owned(), json!(mfe.optimal_target_r));
                if is_deprecated {
                    row_obj.insert("deprecatedForLiveCapital".to_owned(), json!(true));
                }
                ranked.push((score, Value::Object(row_obj)));
            }
            ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
            let rows: Vec<Value> = ranked.into_iter().map(|(_, v)| v).collect();
            let best_live_playbook = rows
                .iter()
                .find(|r| {
                    !r.get("deprecatedForLiveCapital")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                })
                .or_else(|| rows.first())
                .and_then(|r| r.get("playbook"))
                .cloned();
            json!({
                "symbol": sym.ticker(),
                "interval": iv,
                "asOf": as_of,
                "barsEvaluated": candles.len(),
                "bestPlaybook": best_live_playbook,
                "rankings": rows,
            })
        }

        "sumi_propose_trade_plan_overlay" => {
            let sym_raw = args
                .get("symbol")
                .or_else(|| args.get("ticker"))
                .and_then(Value::as_str)
                .ok_or_else(|| "Thiếu tham số `symbol`".to_owned())?;
            let sym = parse_symbol_key_flexible(sym_raw)?;
            let (venue, venue_limit_pct, is_deriv_t0) = venue_for_symbol(&sym);
            let strategy_id = args
                .get("strategy_id")
                .and_then(Value::as_str)
                .unwrap_or(if is_deriv_t0 { "S11" } else { "SUMI_V4" });
            let side_str = args
                .get("side")
                .and_then(Value::as_str)
                .unwrap_or("LONG")
                .to_ascii_uppercase();
            let side = if side_str == "SHORT" && is_deriv_t0 {
                PositionSide::Short
            } else {
                PositionSide::Long
            };

            let store = open_market_store(market_db_override);
            let is_sumi_v4 = strategy_id.eq_ignore_ascii_case("SUMI_V4") && !is_deriv_t0;
            let (candles, _) = load_causal_candles(
                store.as_ref(),
                &sym,
                "1D",
                None,
                if is_sumi_v4 { 400 } else { 120 },
            );
            // SUMI_V4 overlay anchors (Flip-Zone / VP60 HVN) work across both 200-bar Clean-Slate
            // EOD databases (`>= 65` bars) and full 400+ bar historical CafeF databases.
            let v4_sig = if is_sumi_v4 && candles.len() >= 65 {
                let vni_candles = SymbolKey::parse("HOSE:VNINDEX")
                    .ok()
                    .map(|vni_key| {
                        load_causal_candles(
                            store.as_ref(),
                            &vni_key,
                            "1D",
                            None,
                            candles.len().max(260),
                        )
                        .0
                    })
                    .unwrap_or_default();
                sumi_core::fox_dna::evaluate_qmv_pa_unified_diagnosis_for_symbol(
                    Some(sym_raw),
                    &candles,
                    (!vni_candles.is_empty()).then_some(vni_candles.as_slice()),
                    None,
                    venue_limit_pct,
                    None,
                    false,
                )
                .and_then(|d| d.sumi_v4_signature)
            } else {
                None
            };
            let fallback_px = candles.last().map_or(50_000.0, |c| c.close);
            let entry = args
                .get("entry_price")
                .or_else(|| args.get("entry_zone"))
                .and_then(Value::as_f64)
                .unwrap_or(fallback_px);
            let sl = args
                .get("stop_loss")
                .or_else(|| args.get("sl"))
                .and_then(Value::as_f64)
                .unwrap_or_else(|| {
                    if side == PositionSide::Short {
                        entry * 1.02
                    } else if let Some(fz) = v4_sig
                        .as_ref()
                        .and_then(|s| s.flip_zone_price)
                        .map(|p| p * 0.985)
                        .filter(|p| *p < entry)
                    {
                        // Flip-Zone anchor, never wider than -6% from entry.
                        fz.max(entry * 0.94)
                    } else if is_sumi_v4 {
                        entry * 0.94
                    } else {
                        entry * 0.95
                    }
                });
            let tp1 = args.get("tp1").and_then(Value::as_f64).unwrap_or_else(|| {
                let r = (entry - sl).abs();
                if let Some(hvn) = v4_sig
                    .as_ref()
                    .and_then(|s| s.vp60_next_hvn_above)
                    .filter(|h| *h > entry && side == PositionSide::Long)
                {
                    return hvn;
                }
                if side == PositionSide::Short {
                    (entry - 2.0 * r).max(0.1)
                } else {
                    entry + 2.0 * r
                }
            });
            let equity = args
                .get("account_equity")
                .and_then(Value::as_f64)
                .unwrap_or(500_000_000.0);

            let plan_in = TradePlanInput {
                venue,
                side,
                account_equity: equity,
                available_cash: equity,
                risk_pct: 1.2,
                // SUMI_V4: exactly one Full Slot (12.5% NAV); legacy playbooks keep 25%.
                max_position_pct: if is_sumi_v4 { 12.5 } else { 25.0 },
                entry_price: entry,
                stop_loss: sl,
                target_price: tp1,
                reference_price: Some(entry),
                price_unit: VnPriceUnit::Auto,
                snap_to_ticks: true,
                leverage: 1.0,
                initial_margin_pct: venue.default_initial_margin_pct(),
                contract_multiplier: venue.default_contract_multiplier(VnPriceUnit::Auto, equity),
                commission_bps: 15.0,
                tax_sell_bps: if venue.is_vn_cash_equity() { 10.0 } else { 0.0 },
                slippage_bps: 3.0,
                entry_timestamp: candles.last().map(|c| c.timestamp),
            };
            let plan = compute_trade_plan(&plan_in).map_err(|e| format!("{e:?}"))?;
            let tranches = if is_sumi_v4 {
                let qty = if venue.is_vn_cash_equity() {
                    (plan.planned_quantity / 100.0).floor().max(0.0) * 100.0
                } else {
                    plan.planned_quantity.floor().max(0.0)
                };
                if qty > 0.0 {
                    vec![sumi_core::journal::TrancheOrderTicket {
                        tranche_index: 1,
                        label_vi: "1 Full Slot · Sumi v4 (12.5% NAV · Lô 100)".to_owned(),
                        order_type: "LO".to_owned(),
                        quantity: qty,
                        trigger_price: plan.snapped_entry,
                        stop_loss: plan.snapped_stop,
                        take_profit: plan.snapped_target,
                        role_note_vi: "Giải ngân 1 Full Slot (12.5% NAV) tại M2 (Vượt Cản LVN) hoặc M3 (Retest Flip-Zone Tiết Cung), SL cứng dưới Flip-Zone / -6% và trần ATO <= +1.5%."
                            .to_owned(),
                    }]
                } else {
                    Vec::new()
                }
            } else {
                compute_qmv_tranche_tickets(&plan)
            };
            let chip = AgentActionChipDto {
                chip_id: "mcp_draw_chip".to_owned(),
                kind: "draw_setup_on_chart".to_owned(),
                label_vi: format!(
                    "📐 Vẽ Kịch Bản {} ({}) Lên Biểu Đồ",
                    strategy_id,
                    sym.ticker()
                ),
                ticker: sym.ticker(),
                interval: "1D".to_owned(),
                playbook_id: strategy_id.to_owned(),
                side: side_str,
                medio_keylevel: Some(plan.snapped_stop),
                nukida_touch_line: Some(plan.snapped_entry),
                entry_price: plan.snapped_entry,
                stop_loss: plan.snapped_stop,
                target_tp1: plan.snapped_target,
                target_tp2: args.get("tp2").and_then(Value::as_f64),
            };
            json!({
                "advisoryOnly": true,
                "symbol": sym.ticker(),
                "rrGatePassed": plan.net_r_multiple >= if is_sumi_v4 { 1.2 } else { 1.0 + f64::EPSILON },
                "sumiV4Overlay": is_sumi_v4 && v4_sig.is_some(),
                "maxPositionPct": if is_sumi_v4 { 12.5 } else { 25.0 },
                "netRMultiple": plan.net_r_multiple,
                "plannedQuantity": plan.planned_quantity,
                "trancheTickets": tranches,
                "actionChip": chip,
            })
        }

        "sumi_backtest_run" => {
            let sym_raw = args
                .get("symbol")
                .or_else(|| args.get("ticker"))
                .and_then(Value::as_str)
                .unwrap_or("HOSE:FPT");
            let pb_str = args
                .get("playbook")
                .or_else(|| args.get("playbook_or_rules"))
                .and_then(Value::as_str)
                .unwrap_or("SUMI_V4");
            let iv = args.get("interval").and_then(Value::as_str).unwrap_or("1D");
            let six_part = args
                .get("six_part_inventory")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let sym = parse_symbol_key_flexible(sym_raw)?;
            let store = open_market_store(market_db_override)
                .ok_or_else(|| "Không mở được sumi_market.db".to_owned())?;
            let (candles, _) = load_causal_candles(Some(&store), &sym, iv, None, 1_200);
            if candles.len() < 25 {
                return Err("Không đủ dữ liệu nến để chạy Backtest".to_owned());
            }

            if six_part {
                let rep = run_six_part_inventory_sim(&candles, SixPartInventoryConfig::default());
                json!({
                    "mode": "six_part_inventory",
                    "symbol": sym.ticker(),
                    "alphaVsBuyHoldPct": rep.alpha_vs_buy_hold_pct,
                    "completedRotations": rep.completed_rotations,
                    "effectiveCostBasisReductionPct": rep.effective_cost_basis_reduction_pct,
                    "maxDrawdownPct": rep.max_drawdown_pct,
                    "buyHoldMaxDrawdownPct": rep.buy_hold_max_drawdown_pct,
                })
            } else if pb_str.eq_ignore_ascii_case("S11") || sym.symbol.starts_with("VN30F") {
                let htf = aggregate_ohlcv(&candles, Timeframe::D1, Timeframe::W1)
                    .unwrap_or_else(|_| candles.clone());
                let rep = run_two_way_derivatives_s11(
                    &candles,
                    Timeframe::D1,
                    &htf,
                    Timeframe::W1,
                    TwoWayDerivativesConfig::default(),
                );
                json!({
                    "mode": "two_way_s11_t0",
                    "symbol": sym.ticker(),
                    "returnPct": rep.tearsheet.total_return_pct,
                    "maxDdPct": rep.tearsheet.max_drawdown_pct,
                    "longTrades": rep.long_trades,
                    "shortTrades": rep.short_trades,
                    "breakevenShifts": rep.breakeven_shifts,
                    "cancelledRunawayLimits": rep.cancelled_runaway_limits,
                })
            } else {
                let preset = parse_preset_flexible(pb_str);
                let mut cfg = BacktestConfig::for_qmv_playbook(preset, 500_000_000.0);
                attach_vn_daily_context_from_store(
                    Some(&store),
                    &sym,
                    Timeframe::D1,
                    &candles,
                    None,
                    &mut cfg,
                );
                let res = run_backtest_with_options(
                    sym.ticker(),
                    Timeframe::D1,
                    &candles,
                    &cfg,
                    BacktestRunOptions::default(),
                );
                let mfe = compute_mfe_optimal_r_table(&res.trades, 4.0);
                let mut worst: Vec<_> = res.trades.iter().collect();
                worst.sort_by(|a, b| a.return_pct.total_cmp(&b.return_pct));
                json!({
                    "mode": "t2_multi_tranche",
                    "symbol": sym.ticker(),
                    "playbook": playbook_short_code(preset),
                    "totalReturnPct": res.tearsheet.total_return_pct,
                    "maxDrawdownPct": res.tearsheet.max_drawdown_pct,
                    "winRatePct": res.tearsheet.win_rate_pct,
                    "profitFactor": res.tearsheet.profit_factor,
                    "numTrades": res.tearsheet.num_trades,
                    "optimalFixedR": mfe.optimal_target_r,
                    "medianMfeR": mfe.median_mfe_r,
                    "worstTrades": worst.into_iter().take(4).map(|t| json!({
                        "entryDate": format_ts_sec_ymd(t.entry_timestamp),
                        "returnPct": t.return_pct,
                        "reason": format!("{:?}", t.exit_reason),
                    })).collect::<Vec<_>>(),
                })
            }
        }

        "sumi_wfo_and_ablation" => {
            let sym_raw = args
                .get("symbol")
                .or_else(|| args.get("ticker"))
                .and_then(Value::as_str)
                .unwrap_or("HOSE:FPT");
            let pb_str = args
                .get("playbook")
                .and_then(Value::as_str)
                .unwrap_or("SUMI_V4");
            let folds = args
                .get("folds")
                .and_then(Value::as_u64)
                .map_or(5, |n| (n as usize).clamp(3, 8));
            let sym = parse_symbol_key_flexible(sym_raw)?;
            let store = open_market_store(market_db_override)
                .ok_or_else(|| "Không mở được sumi_market.db".to_owned())?;
            let (candles, _) = load_causal_candles(Some(&store), &sym, "1D", None, 1_500);
            if candles.len() < 120 {
                return Err("Cần >= 120 nến để chạy Walk-Forward 5-Fold & Ablation".to_owned());
            }

            let preset = parse_preset_flexible(pb_str);
            let mut cfg = BacktestConfig::for_qmv_playbook(preset, 500_000_000.0);
            attach_vn_daily_context_from_store(
                Some(&store),
                &sym,
                Timeframe::D1,
                &candles,
                None,
                &mut cfg,
            );
            let wf = run_walk_forward_validation(
                sym.ticker(),
                Timeframe::D1,
                &candles,
                &cfg,
                WalkForwardConfig {
                    fold_count: folds,
                    ..WalkForwardConfig::default()
                },
                BacktestRunOptions::default(),
            );
            let ablation = run_qmv_pa_ablation_study(&sym.ticker(), Timeframe::D1, &candles, &cfg);

            let readonly_mode = is_mcp_readonly_mode();
            let persist_run = args
                .get("persist_run")
                .and_then(Value::as_bool)
                .unwrap_or(false)
                && !readonly_mode;

            let wfe_val = wf.wfe_pct.unwrap_or(0.0);
            let pf_val = wf.stitched_oos_tearsheet.profit_factor.unwrap_or(0.0);
            let sample_trades = wf.stitched_oos_tearsheet.num_trades;
            let hypothesis_title = format!(
                "WFO {folds}-Fold {} trên {}",
                playbook_short_code(preset),
                sym.ticker()
            );
            let evidence_json_str = json!({
                "verdict": wf.verdict.label(),
                "profitableFolds": wf.profitable_folds,
            })
            .to_string();

            let plateau_pct = wf.plateau.profitable_variants_pct;
            let (wfo_run_id, passed_gate) = if persist_run {
                let mem_dir = default_agent_brain_dir(data_dir_override);
                let mem = SumiAgentMemoryStore::open(&mem_dir, None).map_err(|e| e.to_string())?;
                let wfo_rec = mem
                    .register_wfo_validation_run(WfoValidationInput {
                        wfo_run_id: None,
                        hypothesis_title,
                        playbook_id: playbook_short_code(preset).to_owned(),
                        sample_trades,
                        folds,
                        wfe_pct: wfe_val,
                        oos_profit_factor: pf_val,
                        oos_max_dd_pct: wf.stitched_oos_tearsheet.max_drawdown_pct,
                        plateau_profitable_pct: plateau_pct,
                        evidence_json: evidence_json_str,
                        created_at_ms: Utc::now().timestamp_millis(),
                    })
                    .map_err(|e| e.to_string())?;
                (Value::String(wfo_rec.wfo_run_id), wfo_rec.passed_gate)
            } else {
                let constitution_ok =
                    sumi_agent_memory::check_constitution_compliance(&hypothesis_title).is_ok()
                        && sumi_agent_memory::check_constitution_compliance(&evidence_json_str)
                            .is_ok();
                let passed = constitution_ok
                    && folds >= 5
                    && sample_trades >= 30
                    && wfe_val.is_finite()
                    && wfe_val >= 50.0
                    && pf_val.is_finite()
                    && pf_val >= 1.05
                    && plateau_pct.is_finite()
                    && plateau_pct >= 65.0;
                (Value::Null, passed)
            };

            json!({
                "wfoRunId": wfo_run_id,
                "persisted": persist_run,
                "passedSkillPromotionGate": passed_gate,
                "verdict": wf.verdict.label(),
                "folds": folds,
                "profitableFolds": wf.profitable_folds,
                "wfePct": wfe_val,
                "plateauProfitablePct": plateau_pct,
                "returnDegradationPct": wf.return_degradation_pct,
                "oosTrades": sample_trades,
                "oosReturnPct": wf.stitched_oos_tearsheet.total_return_pct,
                "oosProfitFactor": pf_val,
                "ablationVariants": ablation.variants,
            })
        }

        "sumi_compare_with_user" => {
            let sym_raw = args
                .get("symbol")
                .or_else(|| args.get("ticker"))
                .and_then(Value::as_str)
                .unwrap_or("HOSE:FPT");
            let user_pb = args.get("user_playbook").and_then(Value::as_str);
            let agent_pb = args.get("agent_playbook").and_then(Value::as_str);
            let as_of = args.get("as_of").and_then(Value::as_str);
            let use_real_history = args
                .get("use_real_history")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let readonly_mode = is_mcp_readonly_mode();
            let target_sym = if sym_raw.trim().eq_ignore_ascii_case("ALL") {
                "HOSE:FPT"
            } else {
                sym_raw
            };
            let parsed_target_sym = parse_symbol_key_flexible(target_sym)?;

            let mut symbol_trades = Vec::new();
            let mut symbol_quarantine = HashSet::new();
            let mut portfolio_ref = ArenaPortfolioReferenceInput {
                base_capital_vnd: 500_000_000.0,
                ..ArenaPortfolioReferenceInput::default()
            };

            let st = open_market_store(market_db_override);
            if use_real_history {
                let mem_dir = default_agent_brain_dir(data_dir_override);
                let mem_opt = if readonly_mode {
                    SumiAgentMemoryStore::open_existing_readonly(&mem_dir)
                        .ok()
                        .flatten()
                } else if mem_dir.join("sumi_agent_memory.sqlite").is_file() {
                    SumiAgentMemoryStore::open(&mem_dir, None).ok()
                } else {
                    None
                };
                if let Some(mem) = mem_opt {
                    let eff_as_of = as_of.map(str::to_owned).unwrap_or_else(|| {
                        sumi_agent_memory::utc_ms_to_ict_datetime(Utc::now().timestamp_millis())
                            .date_naive()
                            .format("%Y-%m-%d")
                            .to_string()
                    });
                    if let Ok(Some(ws)) = mem.load_cached_personal_portfolio()
                        && ws.nav_vnd > 1.0
                    {
                        portfolio_ref.base_capital_vnd = ws.nav_vnd;
                    }
                    let bridge = YumekoReadOnlyBridge::discover_default();
                    if let Ok(rep) = mem.compute_personal_forensics(
                        st.as_ref(),
                        Some(&bridge),
                        &eff_as_of,
                        !readonly_mode,
                    ) {
                        let (all_trs, all_q) =
                            sumi_core::forensics::campaigns_to_arena_closed_trades(
                                &rep.campaigns,
                                None,
                            );
                        portfolio_ref.portfolio_closed_trades = all_trs;
                        portfolio_ref.portfolio_quarantined_ids = all_q.into_iter().collect();

                        let bare = sym_raw.split(':').next_back().unwrap_or(sym_raw).trim();
                        if !bare.eq_ignore_ascii_case("ALL") {
                            let (trs, q_btree) =
                                sumi_core::forensics::campaigns_to_arena_closed_trades(
                                    &rep.campaigns,
                                    Some(bare),
                                );
                            symbol_trades = trs;
                            symbol_quarantine = q_btree.into_iter().collect();
                        }
                    }
                }
            }

            // [B9(a)]: If target symbol has 0 real closed campaigns, check read-only `paper_broker` closed trades for that exact symbol!
            if symbol_trades.is_empty() && !sym_raw.trim().eq_ignore_ascii_case("ALL") {
                let (candles, _) =
                    load_causal_candles(st.as_ref(), &parsed_target_sym, "1D", as_of, 1_600);
                let (paper_trs, paper_q) = load_readonly_paper_broker_closed_trades_for_symbol(
                    data_dir_override,
                    &parsed_target_sym,
                    "1D",
                    &candles,
                    as_of,
                );
                if !paper_trs.is_empty() {
                    symbol_trades = paper_trs;
                    symbol_quarantine = paper_q;
                    portfolio_ref.trade_source_mode = Some("paper_broker_symbol_duel".to_owned());
                }
            }

            let arena = run_human_vs_agent_arena_with_portfolio_ref(
                target_sym,
                "1D",
                user_pb,
                agent_pb,
                &symbol_trades,
                &symbol_quarantine,
                Some(&portfolio_ref),
                as_of,
                market_db_override,
            )?;
            serde_json::to_value(arena).map_err(|e| e.to_string())?
        }

        "sumi_dojo_step_session" => {
            let sym_raw = args.get("symbol").and_then(Value::as_str);
            let theme = args
                .get("theme")
                .and_then(Value::as_str)
                .or(Some("unified_tam_hop_123bo"));
            let count = args
                .get("autonomous_scenarios")
                .and_then(Value::as_u64)
                .map_or(3, |n| n as usize);
            let rep = run_autonomous_dojo_sparring(
                sym_raw,
                theme,
                count,
                market_db_override,
                data_dir_override,
            )?;
            serde_json::to_value(rep).map_err(|e| e.to_string())?
        }

        "sumi_knowledge_search" => {
            let query = args
                .get("query")
                .and_then(Value::as_str)
                .ok_or_else(|| "Thiếu tham số `query`".to_owned())?;
            let module = args
                .get("module")
                .or_else(|| args.get("module_tag"))
                .and_then(Value::as_str);
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .map_or(5, |n| (n as usize).clamp(1, 8));
            let readonly_mode = is_mcp_readonly_mode();
            let mem_dir = default_agent_brain_dir(data_dir_override);

            if module.is_some_and(|m| m.trim().eq_ignore_ascii_case("session")) {
                let blind_lock_active = std::env::var("SUMI_BLIND_LOCK")
                    .ok()
                    .is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes"));
                if blind_lock_active {
                    return Err(
                        "BLIND_DRILL_LOCK: `sumi_knowledge_search(module='session')` bị khóa khi SUMI_BLIND_LOCK=1 để chống lộ danh tính mã gốc từ lịch sử chat/luận điểm."
                            .to_owned(),
                    );
                }
                let default_as_of = (Utc::now() + chrono::Duration::hours(7))
                    .format("%Y-%m-%d")
                    .to_string();
                let as_of = match args
                    .get("as_of")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    Some(explicit) => {
                        if explicit.len() != 10
                            || chrono::NaiveDate::parse_from_str(explicit, "%Y-%m-%d").is_err()
                        {
                            return Err(format!(
                                "VALIDATION_ERROR: Tham số `as_of` của `sumi_knowledge_search(module='session')` bắt buộc định dạng chuẩn YYYY-MM-DD (nhận `{explicit}`)."
                            ));
                        }
                        explicit
                    }
                    None => default_as_of.as_str(),
                };
                let mut hits = if readonly_mode {
                    if let Some(mem) = open_personal_memory_store(&mem_dir, true)? {
                        mem.search_pit_session_history(query, as_of, limit)
                            .map_err(|e| e.to_string())?
                    } else {
                        Vec::new()
                    }
                } else {
                    let mem =
                        SumiAgentMemoryStore::open(&mem_dir, None).map_err(|e| e.to_string())?;
                    mem.search_pit_session_history(query, as_of, limit)
                        .map_err(|e| e.to_string())?
                };
                while hits.len() > 1 {
                    let candidate = json!({
                        "query": query,
                        "module": "session",
                        "asOf": as_of,
                        "hitCount": hits.len(),
                        "hits": hits,
                    });
                    if serde_json::to_string(&candidate)
                        .map(|s| s.len() <= 4_096)
                        .unwrap_or(true)
                    {
                        break;
                    }
                    hits.pop();
                }
                return Ok(json!({
                    "query": query,
                    "module": "session",
                    "asOf": as_of,
                    "hitCount": hits.len(),
                    "hits": hits,
                }));
            }

            let hits = if readonly_mode {
                if let Some(mem) = open_personal_memory_store(&mem_dir, true)? {
                    mem.search_knowledge(query, module, limit)
                        .map_err(|e| e.to_string())?
                } else {
                    sumi_agent_memory::search_embedded_knowledge_in_memory(query, module, limit)
                }
            } else {
                let mem = SumiAgentMemoryStore::open(&mem_dir, None).map_err(|e| e.to_string())?;
                mem.search_knowledge(query, module, limit)
                    .map_err(|e| e.to_string())?
            };
            json!({
                "query": query,
                "hitCount": hits.len(),
                "hits": hits,
            })
        }

        "sumi_skill_view" => {
            let readonly_mode = is_mcp_readonly_mode();
            let mem_dir = default_agent_brain_dir(data_dir_override);
            let mem_opt = open_personal_memory_store(&mem_dir, readonly_mode)?;
            if let Some(sname) = args
                .get("skill_name")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
            {
                let mut view = if let Some(ref mem) = mem_opt {
                    mem.view_skill(sname).or_else(|_| {
                        sumi_agent_memory::view_embedded_or_learned_skill_readonly(
                            Some(&mem_dir),
                            sname,
                        )
                    })
                } else {
                    sumi_agent_memory::view_embedded_or_learned_skill_readonly(
                        Some(&mem_dir),
                        sname,
                    )
                }
                .map_err(|e| e.to_string())?;
                // Keep MCP JSON payload cleanly valid AND <= MAX_AGENT_MCP_BYTES while full SKILL.md stays on disk!
                let mut serialized = serde_json::to_string(&view).unwrap_or_default();
                if serialized.len() > MAX_AGENT_MCP_BYTES - 128 {
                    let mut budget = 4_600_usize.min(view.markdown.len());
                    while budget > 0 && !view.markdown.is_char_boundary(budget) {
                        budget -= 1;
                    }
                    let cut = view.markdown[..budget].rfind('\n').unwrap_or(budget);
                    view.markdown.truncate(cut);
                    view.markdown.push_str(
                        "\n\n... *(đã cắt gọn trong giới hạn 6 KB của MCP — xem toàn văn trên đĩa tại Skills WFO)*",
                    );
                    serialized = serde_json::to_string(&view).unwrap_or_default();
                    if serialized.len() > MAX_AGENT_MCP_BYTES - 64 {
                        let mut b2 = 3_600_usize.min(view.markdown.len());
                        while b2 > 0 && !view.markdown.is_char_boundary(b2) {
                            b2 -= 1;
                        }
                        view.markdown.truncate(b2);
                    }
                }
                serde_json::to_value(view).map_err(|e| e.to_string())?
            } else {
                let list = if let Some(ref mem) = mem_opt {
                    mem.list_skills_compact().unwrap_or_else(|_| {
                        sumi_agent_memory::list_embedded_skills_compact_readonly(Some(&mem_dir))
                    })
                } else {
                    sumi_agent_memory::list_embedded_skills_compact_readonly(Some(&mem_dir))
                };
                json!({ "skills": list })
            }
        }

        "sumi_memory_recall_and_record" => {
            let readonly_mode = is_mcp_readonly_mode();
            let action = args
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("recall");
            let as_of = args
                .get("as_of")
                .and_then(Value::as_str)
                .unwrap_or("2099-12-31");
            let symbol = args.get("symbol").and_then(Value::as_str);
            let mem_dir = default_agent_brain_dir(data_dir_override);

            match action {
                "record_decision" => {
                    if readonly_mode {
                        return Ok(json!({
                            "advisoryOnly": true,
                            "persisted": false,
                            "readonlyBlocked": true,
                            "action": action,
                            "asOf": as_of,
                            "note": "SUMI_MCP_READONLY=1 đang bật: từ chối ghi quyết định giao dịch lên đĩa (0-byte write)."
                        }));
                    }
                    let mem =
                        SumiAgentMemoryStore::open(&mem_dir, None).map_err(|e| e.to_string())?;
                    let sym = symbol.unwrap_or("HOSE:VNINDEX");
                    let dec = AgentDecisionRecord {
                        decision_id: format!("dec_{}", Uuid::new_v4().simple()),
                        actor: "sumi_agent".to_owned(),
                        symbol: sym.to_owned(),
                        interval: args
                            .get("interval")
                            .and_then(Value::as_str)
                            .unwrap_or("1D")
                            .to_owned(),
                        decision_date: as_of.to_owned(),
                        strategy_id: args
                            .get("strategy_id")
                            .and_then(Value::as_str)
                            .unwrap_or("SUMI_V4")
                            .to_owned(),
                        stance: args
                            .get("stance")
                            .and_then(Value::as_str)
                            .unwrap_or("WATCH")
                            .to_owned(),
                        entry_price: args.get("entry_price").and_then(Value::as_f64),
                        stop_loss: args.get("stop_loss").and_then(Value::as_f64),
                        target_price: args.get("target_price").and_then(Value::as_f64),
                        thesis_summary: args
                            .get("thesis_summary")
                            .and_then(Value::as_str)
                            .unwrap_or("Luận điểm Phễu 2 Bước Sumi v4 (M2/M3)")
                            .to_owned(),
                        fox_advocate: args
                            .get("fox_advocate")
                            .and_then(Value::as_str)
                            .unwrap_or("Kiểm soát SL chặt")
                            .to_owned(),
                        created_at_ms: Utc::now().timestamp_millis(),
                    };
                    mem.record_decision(&dec).map_err(|e| e.to_string())?;
                    json!({ "recordedDecisionId": dec.decision_id, "asOf": as_of })
                }
                _ => {
                    if let Some(mem) = open_personal_memory_store(&mem_dir, readonly_mode)? {
                        let recall = mem
                            .recall_pit_memory(symbol, as_of, 10)
                            .map_err(|e| e.to_string())?;
                        serde_json::to_value(recall).map_err(|e| e.to_string())?
                    } else {
                        json!({
                            "asOf": as_of,
                            "symbolFilter": symbol,
                            "decisions": [],
                            "settledOutcomes": [],
                            "lessons": []
                        })
                    }
                }
            }
        }

        "sumi_skill_propose_evolution" => {
            if is_mcp_readonly_mode() {
                return Ok(json!({
                    "advisoryOnly": true,
                    "persisted": false,
                    "readonlyBlocked": true,
                    "skillName": args.get("skill_name").and_then(Value::as_str),
                    "note": "SUMI_MCP_READONLY=1 đang bật: từ chối ghi đề xuất kỹ năng mới lên đĩa (0-byte write)."
                }));
            }
            let skill_name = args
                .get("skill_name")
                .and_then(Value::as_str)
                .ok_or_else(|| "Thiếu `skill_name`".to_owned())?;
            let wfo_run_id = args
                .get("wfo_run_id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Thiếu `wfo_run_id`".to_owned())?;
            let patch_md = args
                .get("patch_markdown")
                .and_then(Value::as_str)
                .ok_or_else(|| "Thiếu `patch_markdown`".to_owned())?;
            let mem_dir = default_agent_brain_dir(data_dir_override);
            let mem = SumiAgentMemoryStore::open(&mem_dir, None).map_err(|e| e.to_string())?;
            let prop = mem
                .propose_skill_evolution(
                    skill_name,
                    wfo_run_id,
                    patch_md,
                    Utc::now().timestamp_millis(),
                )
                .map_err(|e| e.to_string())?;
            serde_json::to_value(prop).map_err(|e| e.to_string())?
        }

        "sumi_pit_bctc_and_armed_orders" => {
            if std::env::var("SUMI_BLIND_LOCK")
                .ok()
                .is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes"))
            {
                return Err(
                    "BLIND_DRILL_LOCK: sumi_pit_bctc_and_armed_orders bị khóa khi SUMI_BLIND_LOCK=1 để chống lộ danh tính mã gốc & ngày tháng."
                        .to_owned(),
                );
            }
            let store = open_market_store(market_db_override)
                .ok_or_else(|| "Không mở được sumi_market.db".to_owned())?;
            if !is_mcp_readonly_mode() {
                let _ = sumi_data::maybe_auto_hydrate_bundled_pit_bctc(&store);
            }
            let as_of = args
                .get("as_of")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty());
            let max_orders = args
                .get("max_orders")
                .and_then(Value::as_i64)
                .map_or(6, |n| n.clamp(0, 8) as usize);
            let sym_arg = args
                .get("symbol")
                .or_else(|| args.get("ticker"))
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("HOSE:FPT");
            let use_qmv_real_opt = args.get("use_yumeko_qmv_real").and_then(Value::as_bool);
            let want_qmv_real = crate::resolve_use_yumeko_qmv_real(use_qmv_real_opt);

            let cutoff_ms = as_of.and_then(vn_as_of_end_of_day_ms);
            let qmode = match cutoff_ms {
                Some(cut) => BarQueryMode::Forward {
                    before_ms: cut.saturating_add(1),
                },
                None => BarQueryMode::Init,
            };
            let vni_key = SymbolKey::new("HOSE", "VNINDEX").map_err(|e| e.to_string())?;
            let vni_bars = store
                .query_bars(
                    &SeriesKey::new(&vni_key, Interval::D1, Adjustment::Splits),
                    qmode,
                    420,
                )
                .map(|p| p.bars)
                .unwrap_or_default();
            let effective_cut_ms = cutoff_ms
                .or_else(|| vni_bars.last().map(|b| b.timestamp))
                .unwrap_or_else(|| Utc::now().timestamp_millis());
            let effective_ymd = vni_bars
                .last()
                .map(|b| format_ts_sec_ymd(b.timestamp.div_euclid(1_000)))
                .or_else(|| as_of.map(str::to_owned))
                .unwrap_or_else(|| {
                    sumi_agent_memory::utc_ms_to_ict_datetime(Utc::now().timestamp_millis())
                        .date_naive()
                        .format("%Y-%m-%d")
                        .to_string()
                });
            let vni_day_opt = vni_bars.last().map(|b| b.timestamp.div_euclid(86_400_000));
            let vni_candles: Vec<Candle> = vni_bars
                .iter()
                .map(|b| b.to_core_candle(Interval::D1))
                .collect();

            // 1. Evaluate requested symbol's causal PIT BCTC (`IAS-33 / VAS-30`, Circular 96/2020 `+45d/+60d/+90d`) & U6 Gate
            let target_sym = parse_symbol_key_flexible(sym_arg)?;
            let pit_universe_populated = store
                .has_pit_quarterly_fundamentals_at_least(50)
                .unwrap_or(false);
            let pit_rows = store
                .query_pit_quarterly_fundamentals_at(&target_sym.symbol, effective_cut_ms)
                .unwrap_or_default();
            let pit_obs_sym: Vec<PitFundamentalObs> = pit_rows
                .iter()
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
            let (sym_candles, _) = load_causal_candles(Some(&store), &target_sym, "1D", as_of, 420);
            let sym_listed_span_sec = sym_candles
                .first()
                .zip(sym_candles.last())
                .map(|(f, l)| l.timestamp.saturating_sub(f.timestamp));
            let sym_raw_px = store
                .query_bars(
                    &SeriesKey::new(&target_sym, Interval::D1, Adjustment::Unadjusted),
                    qmode,
                    1,
                )
                .ok()
                .and_then(|p| p.bars.last().map(|b| b.close));
            let tier_cache = sumi_data::PitUniverseTierCache::global();
            let (cached_tier, _) = tier_cache.resolve_pit_tier_fast(
                Some(&store),
                &target_sym.symbol,
                as_of.map(|_| effective_cut_ms.div_euclid(1_000)),
                sym_raw_px,
                None,
            );
            let eff_sym_tier =
                infer_live_equity_money_tier(Some(cached_tier), &sym_candles, sym_raw_px);
            let (sym_sg, _) =
                tier_cache.resolve_symbol_sector(Some(&store), &target_sym.symbol, None);
            let u6_gate = evaluate_live_u6_pit_bctc_gate_with_context(
                &pit_obs_sym,
                effective_cut_ms.div_euclid(1_000),
                eff_sym_tier,
                sym_sg,
                pit_universe_populated,
                sym_listed_span_sec,
            );
            let enriched_pit_sym = store
                .query_enriched_pit_quarterly_fundamentals_at(&target_sym.symbol, effective_cut_ms)
                .unwrap_or_default();
            let sym_splits_sourced = store
                .query_sourced_daily_valuation_bars(
                    &SeriesKey::new(&target_sym, Interval::D1, Adjustment::Splits),
                    Some(effective_cut_ms),
                    260,
                )
                .unwrap_or_default();
            let sym_unadj_sourced = store
                .query_sourced_daily_valuation_bars(
                    &SeriesKey::new(&target_sym, Interval::D1, Adjustment::Unadjusted),
                    Some(effective_cut_ms),
                    260,
                )
                .unwrap_or_default();
            let live_valuation_json = sumi_data::compute_pit_split_adjusted_live_valuation(
                &enriched_pit_sym,
                &sym_splits_sourced,
                &sym_unadj_sourced,
                effective_cut_ms,
            )
            .map(|lv| {
                let r1 = |v: f64| (v * 10.0).round() / 10.0;
                let r2 = |v: f64| (v * 100.0).round() / 100.0;
                let r4 = |v: f64| (v * 10_000.0).round() / 10_000.0;
                json!({
                    "quarter": lv.quarter_label,
                    "rawCloseVnd": lv.raw_close_vnd.round(),
                    "postSplitFactor": r4(lv.post_split_factor),
                    "pe": lv.pe.map(r1),
                    "pb": lv.pb.map(r2),
                    "marketCapBn": lv.market_cap_bn.map(r1),
                    "minorityLeakagePct": lv.minority_leakage_pct.map(r1),
                    "minorityLeakageTier": lv.minority_leakage_tier,
                    "valuationAnomalyFlag": lv.valuation_anomaly_flag,
                })
            });

            let recent_quarters: Vec<Value> = pit_rows
                .iter()
                .rev()
                .take(4)
                .map(|q| {
                    json!({
                        "quarter": format!("Q{}/{}", q.fiscal_quarter, q.fiscal_year),
                        "publicVisibleDate": format_ts_sec_ymd(q.public_visible_ts_ms.div_euclid(1_000)),
                        "epsTtm": q.eps_ttm,
                        "epsYoyPct": q.eps_yoy_pct,
                        "roePct": q.roe_pct,
                        "netProfitYoyPct": q.net_profit_yoy_pct,
                        "dilutionPct": q.dilution_pct,
                    })
                })
                .collect();

            // 2. Compute causal `Tờ Lệnh Sáng T+1` (`armedNextSessionOrders`) across full `DT1 + DT2 + DT3` universe
            //    (`v3.3.1` parity fix: retain `DT3` tapes + `420`-bar `SMA200` depth so `"0/3 Đổi gác"` & `dt3_overheat` work 100%!)
            let mut armed_orders_json: Vec<Value> = Vec::new();
            let mut nine_ball_ceiling = "2/3".to_owned();
            let mut guard_change_alert = false;
            let mut dt3_overheat = false;
            let mut leading_ball = "NONE".to_owned();
            let mut bbs20_pct = 50.0_f64;
            let mut bbs50_pct = 50.0_f64;
            let mut median_rs20_pct = 0.0_f64;
            let mut index_breadth_divergence = false;
            let mut qmv_real_enabled = false;
            let mut qmv_real_symbol_count = 0usize;
            let mut available_cash_t1_vnd = 1_000_000_000.0_f64;

            if !vni_candles.is_empty()
                && let Ok(end_d) = NaiveDate::parse_from_str(&effective_ymd, "%Y-%m-%d")
            {
                let bridge = YumekoReadOnlyBridge::discover_default();
                let bridge_ok = want_qmv_real && bridge.is_available();
                let qmv_real_syms = if bridge_ok {
                    bridge.available_qmv_real_symbols().unwrap_or_default()
                } else {
                    HashSet::new()
                };
                let all_pit_map = store
                    .load_all_pit_quarterly_fundamentals()
                    .unwrap_or_default();

                struct CandLoaded {
                    ticker: String,
                    symbol: String,
                    exchange: String,
                    candles: Vec<Candle>,
                    raw_candles: Vec<Candle>,
                }
                let mut pool: Vec<CandLoaded> = Vec::new();
                for s in store
                    .search_local_symbols("", None, 2_500)
                    .unwrap_or_default()
                {
                    if !matches!(s.exchange.as_str(), "HOSE" | "HNX" | "UPCOM")
                        || s.market_type == "index"
                        || s.market_type == "futures"
                        || s.symbol.starts_with("VN30F")
                        || sumi_data::ResolvedSymbol::is_vn_market_index_symbol(&s.symbol)
                        || sumi_data::cafef_importer::is_vn_covered_warrant_ticker(&s.symbol)
                        || sumi_data::cafef_importer::is_vn_etf_or_fund_ticker(&s.symbol)
                    {
                        continue;
                    }
                    let Ok(key) = SymbolKey::parse(&s.ticker) else {
                        continue;
                    };
                    let Ok(page) = store.query_bars(
                        &SeriesKey::new(&key, Interval::D1, Adjustment::Splits),
                        qmode,
                        420,
                    ) else {
                        continue;
                    };
                    if page.bars.len() < 40 {
                        continue;
                    }
                    if let Some(vd) = vni_day_opt {
                        let last_d = page.bars.last().unwrap().timestamp.div_euclid(86_400_000);
                        if vd.saturating_sub(last_d) > 5 {
                            continue;
                        }
                    }
                    let raw_bars = store
                        .query_bars(
                            &SeriesKey::new(&key, Interval::D1, Adjustment::Unadjusted),
                            qmode,
                            420,
                        )
                        .map(|p| p.bars)
                        .unwrap_or_default();
                    pool.push(CandLoaded {
                        ticker: s.ticker,
                        symbol: s.symbol,
                        exchange: s.exchange,
                        candles: page
                            .bars
                            .iter()
                            .map(|b| b.to_core_candle(Interval::D1))
                            .collect(),
                        raw_candles: raw_bars
                            .iter()
                            .map(|b| b.to_core_candle(Interval::D1))
                            .collect(),
                    });
                }
                let mut sim_inputs = Vec::with_capacity(pool.len());
                for c in pool {
                    let sym_up = c.symbol.to_ascii_uppercase();
                    let mut qmv_real_by_ts = std::collections::HashMap::new();
                    if bridge_ok
                        && qmv_real_syms.contains(&sym_up)
                        && let Ok(q_ser) = bridge.load_qmv_stock_series(&sym_up, None)
                        && q_ser.source_provenance == "qmv_real"
                    {
                        for pt in q_ser.stock_bb {
                            if pt.timestamp_ms > effective_cut_ms {
                                continue;
                            }
                            let ts_sec = pt.timestamp_ms.div_euclid(1_000);
                            let stars_est = match (pt.tmc, pt.tma20, pt.tma50, pt.dspi) {
                                (Some(tmc), Some(t20), Some(t50), dspi_opt) => {
                                    let mut sc = 0.0_f64;
                                    if tmc > t20 {
                                        sc += 2.0;
                                    }
                                    if tmc > t50 {
                                        sc += 1.5;
                                    }
                                    if t20 >= t50 {
                                        sc += 1.0;
                                    }
                                    if dspi_opt.unwrap_or(0.0) > 0.0 {
                                        sc += 0.5;
                                    }
                                    Some(sc.clamp(0.0, 5.0))
                                }
                                _ => None,
                            };
                            qmv_real_by_ts.insert(
                                ts_sec,
                                QmvRealDailyObs {
                                    tmc: pt.tmc,
                                    tma20: pt.tma20,
                                    tma50: pt.tma50,
                                    dspi: pt.dspi,
                                    mpicp_all: pt.mpicp_all,
                                    trading_score: stars_est,
                                    money_in_today: pt
                                        .tmc
                                        .zip(pt.tma20)
                                        .is_some_and(|(tmc, t20)| tmc > t20),
                                    reversal_up_t_plus: pt.dspi.is_some_and(|d| d > 0.0),
                                },
                            );
                        }
                    }
                    let pit_fundamentals: Vec<PitFundamentalObs> = all_pit_map
                        .get(&sym_up)
                        .map(|rows| {
                            rows.iter()
                                .filter(|r| r.public_visible_ts_ms <= effective_cut_ms)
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
                                .collect()
                        })
                        .unwrap_or_default();
                    let venue_limit_pct = match c.exchange.as_str() {
                        "UPCOM" => 0.15,
                        "HNX" => 0.10,
                        _ => 0.07,
                    };
                    let raw_c = if c.raw_candles.is_empty() {
                        c.candles.clone()
                    } else {
                        c.raw_candles
                    };
                    sim_inputs.push(AutonomousSymbolInput {
                        ticker: c.ticker,
                        symbol: c.symbol,
                        exchange: c.exchange,
                        venue_limit_pct,
                        adjusted_candles: c.candles,
                        raw_unadjusted_candles: raw_c,
                        qmv_real_by_ts,
                        pit_fundamentals,
                    });
                }
                if !sim_inputs.is_empty() {
                    let start_ts = vni_candles[vni_candles.len().saturating_sub(130)].timestamp;
                    let start_d =
                        NaiveDate::parse_from_str(&format_ts_sec_ymd(start_ts), "%Y-%m-%d")
                            .unwrap_or(end_d);
                    let sim = AutonomousTraderSim::new(
                        &vni_candles,
                        &sim_inputs,
                        PitQuarterConfig::default(),
                    );
                    let rep = sim.run(&AutonomousSimConfig {
                        start_ymd: (start_d.year(), start_d.month(), start_d.day()),
                        end_ymd: (end_d.year(), end_d.month(), end_d.day()),
                        ..AutonomousSimConfig::default()
                    });
                    nine_ball_ceiling = rep.latest_nine_ball_ceiling;
                    guard_change_alert = rep.latest_guard_change_alert;
                    dt3_overheat = rep.latest_dt3_overheat;
                    leading_ball = rep.latest_leading_ball;
                    bbs20_pct = rep.latest_bbs20_pct;
                    bbs50_pct = rep.latest_bbs50_pct;
                    median_rs20_pct = rep.latest_median_rs20_pct;
                    index_breadth_divergence = rep.latest_index_breadth_divergence;
                    qmv_real_enabled = rep.qmv_real_enabled;
                    qmv_real_symbol_count = rep.qmv_real_symbol_count;
                    available_cash_t1_vnd = rep.available_cash_t1_vnd;
                    for ord in rep.armed_next_session_orders.into_iter().take(max_orders) {
                        let rat_short = if ord.rationale_vi.len() > 140 {
                            let mut cut = 136;
                            while cut > 0 && !ord.rationale_vi.is_char_boundary(cut) {
                                cut -= 1;
                            }
                            format!("{}…", &ord.rationale_vi[..cut])
                        } else {
                            ord.rationale_vi
                        };
                        armed_orders_json.push(json!({
                            "priorityRank": ord.priority_rank,
                            "actionKind": ord.action_kind,
                            "side": ord.side,
                            "ticker": ord.ticker,
                            "playbook": ord.playbook,
                            "pitMoneyTier": ord.pit_money_tier,
                            "nominalShares": ord.nominal_shares,
                            "settledSharesT1": ord.settled_shares_t1,
                            "rawOrderPriceVnd": ord.raw_order_price_vnd,
                            "rawMaxAtoChaseVnd": ord.raw_max_ato_chase_vnd,
                            "rawStopLossVnd": ord.raw_stop_loss_vnd,
                            "rawTargetPriceVnd": ord.raw_target_price_vnd,
                            "pitQuarter": ord.pit_quarter_label,
                            "pitRoePct": ord.pit_roe_pct,
                            "pitEpsYoyPct": ord.pit_eps_yoy_pct,
                            "pitDilutionPct": ord.pit_dilution_pct,
                            "rationaleVi": rat_short,
                        }));
                    }
                }
            }

            let mut u6_gate_val = serde_json::to_value(&u6_gate).unwrap_or_else(|_| json!({}));
            if let Some(obj) = u6_gate_val.as_object_mut() {
                obj.insert("passed".to_owned(), json!(u6_gate.u6_passed));
            }
            let mut out = json!({
                "asOf": effective_ymd,
                "symbolPitBctc": {
                    "ticker": target_sym.ticker(),
                    "effectiveMoneyTier": eff_sym_tier.code(),
                    "u6Gate": u6_gate_val,
                    "liveValuation": live_valuation_json,
                    "recentQuarters": recent_quarters,
                },
                "macroRegime": {
                    "nineBallCeiling": nine_ball_ceiling,
                    "guardChangeAlert": guard_change_alert,
                    "dt3Overheat": dt3_overheat,
                    "leadingBall": leading_ball,
                    "bbs20Pct": (bbs20_pct * 100.0).round() / 100.0,
                    "bbs50Pct": (bbs50_pct * 100.0).round() / 100.0,
                    "medianRs20Pct": (median_rs20_pct * 100.0).round() / 100.0,
                    "indexBreadthDivergence": index_breadth_divergence,
                    "qmvRealEnabled": qmv_real_enabled,
                    "qmvRealSymbolCount": qmv_real_symbol_count,
                    "availableCashT1Vnd": available_cash_t1_vnd.round(),
                },
                "armedNextSessionOrders": armed_orders_json,
            });
            // Bound inner payload to <= 3,600 bytes (~4,150 B << 6,144 B full JSON-RPC envelope)
            // so `liveValuation` never drops any of the 4 `recentQuarters`!
            while serde_json::to_string(&out).map_or(0, |s| s.len()) > 3_600 {
                if let Some(arr) = out
                    .get_mut("armedNextSessionOrders")
                    .and_then(Value::as_array_mut)
                    && !arr.is_empty()
                {
                    arr.pop();
                    continue;
                }
                if let Some(q_arr) = out
                    .pointer_mut("/symbolPitBctc/recentQuarters")
                    .and_then(Value::as_array_mut)
                    && q_arr.len() > 1
                {
                    q_arr.pop();
                    continue;
                }
                break;
            }
            out
        }

        "sumi_user_real_portfolio" => {
            ensure_personal_tool_not_blind_locked("sumi_user_real_portfolio")?;
            let readonly_mode = is_mcp_readonly_mode();
            let as_of = args
                .get("as_of")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    sumi_agent_memory::utc_ms_to_ict_datetime(Utc::now().timestamp_millis())
                        .date_naive()
                        .format("%Y-%m-%d")
                        .to_string()
                });
            let mem_dir = default_agent_brain_dir(data_dir_override);
            let mem_opt = open_personal_memory_store(&mem_dir, readonly_mode)?;
            let st = open_market_store(market_db_override);

            let Some(mem) = mem_opt else {
                return Ok(json!({
                    "advisoryOnly": true,
                    "synced": false,
                    "asOf": as_of,
                    "holdings": [],
                    "summaryVi": "Chưa có dữ liệu Danh mục cục bộ (0-byte Read-Only). Chạy `sumi sync-portfolio` hoặc bấm Đồng bộ trong giao diện Hôm Nay."
                }));
            };

            let shield = mem
                .evaluate_personal_holding_shield(st.as_ref(), &as_of)
                .map_err(|e| e.to_string())?;
            let annual_compact: Vec<Value> = mem
                .load_cached_personal_portfolio()
                .ok()
                .flatten()
                .map(|ws| {
                    ws.annual_table
                        .into_iter()
                        .take(8)
                        .map(|r| {
                            json!({
                                "year": r.year,
                                "navEndVnd": r.nav_end_vnd,
                                "pnlVnd": r.pnl_vnd,
                                "realizedPnlVnd": r.realized_pnl_vnd,
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();

            let holdings_compact: Vec<Value> = shield
                .holdings
                .iter()
                .map(|h| {
                    let mut obj = serde_json::Map::new();
                    obj.insert("symbol".to_owned(), json!(h.symbol));
                    obj.insert("quantity".to_owned(), json!(h.quantity.round()));
                    if let Some(sq) = h.sellable_qty {
                        obj.insert("sellableQty".to_owned(), json!(sq.round()));
                    }
                    if let Some(lq) = h.locked_t2_qty.filter(|&q| q > 0.0) {
                        obj.insert("lockedT2Qty".to_owned(), json!(lq.round()));
                    }
                    if let Some(ref sl) = h.sleeve_style {
                        obj.insert("sleeveStyle".to_owned(), json!(sl));
                    }
                    if let Some(ref bk) = h.bctc_game_basket {
                        obj.insert("bctcGameBasket".to_owned(), json!(bk));
                    }
                    obj.insert("avgCostVnd".to_owned(), json!(h.avg_cost_vnd.round()));
                    obj.insert(
                        "marketPriceVnd".to_owned(),
                        json!(h.market_price_vnd.round()),
                    );
                    obj.insert(
                        "marketValueVnd".to_owned(),
                        json!(h.market_value_vnd.round()),
                    );
                    obj.insert(
                        "navWeightPct".to_owned(),
                        json!((h.nav_weight_pct * 100.0).round() / 100.0),
                    );
                    obj.insert(
                        "exceedsMaxWeightCap".to_owned(),
                        json!(h.exceeds_max_weight_cap),
                    );
                    obj.insert(
                        "unrealizedPnlVnd".to_owned(),
                        json!(h.unrealized_pnl_vnd.round()),
                    );
                    obj.insert(
                        "unrealizedPnlPct".to_owned(),
                        json!((h.unrealized_pnl_pct * 100.0).round() / 100.0),
                    );
                    obj.insert(
                        "stopLossKeylevelVnd".to_owned(),
                        json!(h.stop_loss_keylevel_vnd.map(f64::round)),
                    );
                    obj.insert("sma50Vnd".to_owned(), json!(h.sma50_vnd.map(f64::round)));
                    if !h.action_tier.is_empty() {
                        obj.insert("actionTier".to_owned(), json!(h.action_tier));
                    }
                    if h.candle_lags_vnindex {
                        obj.insert("candleLagsVnindex".to_owned(), json!(true));
                        if let Some(ref dt) = h.latest_candle_date {
                            obj.insert("latestCandleDate".to_owned(), json!(dt));
                        }
                    }
                    obj.insert("shieldStance".to_owned(), json!(h.shield_stance));
                    obj.insert(
                        "shieldNoteVi".to_owned(),
                        json!(truncate_utf8_bytes_clean(&h.shield_note_vi, 220)),
                    );
                    Value::Object(obj)
                })
                .collect();

            let mut out = json!({
                "advisoryOnly": true,
                "synced": shield.synced,
                "asOf": shield.as_of,
                "navVnd": shield.nav_vnd.round(),
                "cashVnd": shield.cash_vnd.round(),
                "cashRatioPct": (shield.cash_ratio_pct * 100.0).round() / 100.0,
                "cashBufferOk": shield.cash_buffer_ok,
                "maxSymbolAllocationPct": shield.max_symbol_allocation_pct,
                "borrowedFromYumekoVault": shield.borrowed_from_yumeko_vault,
                "totalTransactions2021To2026": shield.total_transactions_2021_2026,
                "urgentAlertCount": shield.urgent_alert_count,
                "holdingsCount": shield.holdings.len(),
                "summaryVi": shield.summary_vi,
                "holdings": holdings_compact,
                "annualTable": annual_compact,
            });
            shrink_inner_mcp_json(&mut out, "holdings", 4_700);
            out
        }

        "sumi_user_trade_history_forensics" => {
            ensure_personal_tool_not_blind_locked("sumi_user_trade_history_forensics")?;
            let readonly_mode = is_mcp_readonly_mode();
            let as_of = args
                .get("as_of")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    sumi_agent_memory::utc_ms_to_ict_datetime(Utc::now().timestamp_millis())
                        .date_naive()
                        .format("%Y-%m-%d")
                        .to_string()
                });
            let year_filter = args.get("year").and_then(Value::as_i64).map(|y| y as i32);
            let sym_filter = args
                .get("symbol")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.split(':').next_back().unwrap_or(s).to_ascii_uppercase());
            let mistake_filter = args
                .get("mistake_code")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.to_ascii_uppercase());
            let max_campaigns = args
                .get("limit")
                .and_then(Value::as_u64)
                .map_or(5, |n| (n as usize).clamp(1, 8));

            let mem_dir = default_agent_brain_dir(data_dir_override);
            let Some(mem) = open_personal_memory_store(&mem_dir, readonly_mode)? else {
                return Ok(json!({
                    "advisoryOnly": true,
                    "asOf": as_of,
                    "totalEquityCampaigns": 0,
                    "topMistakes": [],
                    "campaigns": [],
                    "note": "Chưa đồng bộ lịch sử khớp lệnh 2021–2026."
                }));
            };

            let st = open_market_store(market_db_override);
            let bridge = YumekoReadOnlyBridge::discover_default();
            let rep = mem
                .compute_personal_forensics(st.as_ref(), Some(&bridge), &as_of, !readonly_mode)
                .map_err(|e| e.to_string())?;

            let filtered_camps: Vec<Value> = rep
                .campaigns
                .iter()
                .filter(|c| {
                    year_filter.is_none_or(|yr| {
                        c.entry_date
                            .get(..4)
                            .and_then(|s| s.parse::<i32>().ok())
                            .is_some_and(|cy| cy == yr)
                    }) && sym_filter.as_ref().is_none_or(|sf| c.symbol == *sf)
                        && mistake_filter.as_ref().is_none_or(|mf| {
                            c.mistake_codes
                                .iter()
                                .any(|k| k.code() == mf || k.short_code() == mf)
                        })
                })
                .take(max_campaigns)
                .map(|c| {
                    let codes: Vec<&str> = c.mistake_codes.iter().map(|k| k.short_code()).collect();
                    json!({
                        "campaignId": c.campaign_id,
                        "symbol": c.symbol,
                        "status": c.status,
                        "entryDate": c.entry_date,
                        "exitDate": c.exit_date,
                        "avgEntryPriceVnd": c.avg_entry_price_vnd.round(),
                        "avgEntryPriceSplits": (c.avg_entry_price_splits * 10.0).round() / 10.0,
                        "realizedNetPnlVnd": c.realized_net_pnl_vnd.round(),
                        "realizedPartialPnlVnd": c.realized_partial_pnl_vnd.round(),
                        "openUnrealizedPnlVnd": c.open_unrealized_pnl_vnd.round(),
                        "realizedReturnPct": (c.realized_return_pct * 100.0).round() / 100.0,
                        "maePct": (c.mae_pct * 100.0).round() / 100.0,
                        "mfePct": (c.mfe_pct * 100.0).round() / 100.0,
                        "peakUnrealizedPnlVnd": c.peak_unrealized_pnl_vnd.round(),
                        "postExit40dMfePct": c.post_exit_40d_mfe_pct.map(|v| (v * 100.0).round() / 100.0),
                        "isRoundTripGiveback": c.is_round_trip_giveback,
                        "isCutFlowersWaterWeeds": c.is_cut_flowers_water_weeds,
                        "isLuckyQuarantineWin": c.is_lucky_quarantine_win,
                        "mistakeCodes": codes,
                        "quarantined": c.is_quarantined_rule_violation,
                    })
                })
                .collect();

            let fp = &rep.fingerprint;
            let top_compact: Vec<Value> = fp
                .top_mistakes
                .iter()
                .take(5)
                .map(|b| {
                    json!({
                        "code": b.mistake_code.code(),
                        "shortCode": b.short_code,
                        "titleVi": b.title_vi,
                        "count": b.campaign_count,
                        "losses": b.losing_count,
                        "damageVnd": b.financial_damage_vnd.round(),
                        "recentSymbol": b.most_recent_symbol,
                        "recentDate": b.most_recent_date,
                    })
                })
                .collect();
            let annual_compact: Vec<Value> = fp
                .annual_breakdown
                .iter()
                .map(|a| {
                    json!({
                        "year": a.year,
                        "campaignCount": a.campaign_count,
                        "compliantCampaignCount": a.compliant_campaign_count,
                        "quarantinedCampaignCount": a.quarantined_campaign_count,
                        "complianceRatePct": (a.compliance_rate_pct * 100.0).round() / 100.0,
                        "realizedNetPnlVnd": a.realized_net_pnl_vnd.round(),
                        "validMethodPnlVnd": a.valid_method_pnl_vnd.round(),
                        "disciplineLeakCostVnd": a.discipline_leak_cost_vnd.round(),
                        "feeAndTaxDragVnd": a.fee_and_tax_drag_vnd.round(),
                        "topMistakeCode": a.top_mistake_code,
                    })
                })
                .collect();

            let mut out = json!({
                "advisoryOnly": true,
                "asOf": fp.as_of,
                "totalEquityCampaigns": fp.total_equity_campaigns,
                "cwCampaignsExcluded": fp.cw_campaigns_excluded,
                "complianceRatePct": (fp.overall_compliance_rate_pct * 100.0).round() / 100.0,
                "totalRealizedNetPnlVnd": fp.total_realized_net_pnl_vnd.round(),
                "totalDisciplineLeakVnd": fp.total_discipline_leak_vnd.round(),
                "totalMissedUpsideM05Vnd": fp.total_missed_upside_m05_vnd.round(),
                "improvementTrendVi": fp.improvement_trend_vi,
                "topMistakes": top_compact,
                "annualBreakdown": annual_compact,
                "campaigns": filtered_camps,
            });
            shrink_inner_mcp_json(&mut out, "campaigns", 4_700);
            out
        }

        "sumi_pretrade_mistake_guard" => {
            ensure_personal_tool_not_blind_locked("sumi_pretrade_mistake_guard")?;
            let readonly_mode = is_mcp_readonly_mode();
            let sym_raw = args
                .get("symbol")
                .or_else(|| args.get("ticker"))
                .and_then(Value::as_str)
                .ok_or_else(|| "Thiếu tham số bắt buộc `symbol`".to_owned())?;
            let side = args.get("side").and_then(Value::as_str).unwrap_or("BUY");
            let entry_vnd = args.get("entry_price").and_then(Value::as_f64);
            let sl_vnd = args.get("stop_loss").and_then(Value::as_f64);
            let tp_vnd = args.get("target_price").and_then(Value::as_f64);
            let qty = args.get("quantity").and_then(Value::as_f64);
            let explicit_ceiling = args
                .get("nine_ball_ceiling")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let explicit_guard_alert = args.get("guard_change_alert").and_then(Value::as_bool);
            let as_of = args
                .get("as_of")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    sumi_agent_memory::utc_ms_to_ict_datetime(Utc::now().timestamp_millis())
                        .date_naive()
                        .format("%Y-%m-%d")
                        .to_string()
                });

            let mem_dir = default_agent_brain_dir(data_dir_override);
            let st = open_market_store(market_db_override);
            let (live_ceiling, live_guard_alert, _) =
                if explicit_ceiling.is_none() || explicit_guard_alert.is_none() {
                    evaluate_fast_nine_ball_ceiling(st.as_ref(), Some(&as_of))
                } else {
                    ("2/3".to_owned(), false, String::new())
                };
            let ceiling = explicit_ceiling.unwrap_or(live_ceiling.as_str());
            let guard_alert = explicit_guard_alert.unwrap_or(live_guard_alert);
            let bridge = YumekoReadOnlyBridge::discover_default();

            let overrides = sumi_agent_memory::PreTradeGuardOverridesDto {
                account_equity_vnd: args
                    .get("account_equity_vnd")
                    .or_else(|| args.get("accountEquityVnd"))
                    .or_else(|| args.get("account_equity"))
                    .and_then(Value::as_f64),
                max_position_pct: args
                    .get("max_position_pct")
                    .or_else(|| args.get("maxPositionPct"))
                    .and_then(Value::as_f64),
                price_plane: args
                    .get("price_plane")
                    .or_else(|| args.get("pricePlane"))
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            };
            let mem_opt = open_personal_memory_store(&mem_dir, readonly_mode)?;
            let verdict = sumi_agent_memory::evaluate_pretrade_guard_with_optional_store(
                mem_opt.as_ref(),
                st.as_ref(),
                Some(&bridge),
                sym_raw,
                side,
                entry_vnd,
                sl_vnd,
                tp_vnd,
                qty,
                ceiling,
                guard_alert,
                &as_of,
                !readonly_mode,
                &overrides,
            )
            .map_err(|e| e.to_string())?;

            let compact_past_losses: Vec<Value> = verdict
                .matched_symbol_past_losses
                .iter()
                .take(3)
                .map(|m| {
                    let mut obj = serde_json::Map::new();
                    obj.insert("campaignId".to_owned(), json!(m.campaign_id));
                    obj.insert("symbol".to_owned(), json!(m.symbol));
                    obj.insert("status".to_owned(), json!(m.status));
                    obj.insert("entryDate".to_owned(), json!(m.entry_date));
                    obj.insert("exitDate".to_owned(), json!(m.exit_date));
                    obj.insert(
                        "realizedNetPnlVnd".to_owned(),
                        json!(m.realized_net_pnl_vnd.round()),
                    );
                    obj.insert(
                        "realizedReturnPct".to_owned(),
                        json!((m.realized_return_pct * 100.0).round() / 100.0),
                    );
                    if m.status == "open" {
                        obj.insert(
                            "realizedPartialPnlVnd".to_owned(),
                            json!(m.realized_partial_pnl_vnd.round()),
                        );
                        obj.insert(
                            "cashDividendsVnd".to_owned(),
                            json!(m.cash_dividends_vnd.round()),
                        );
                        obj.insert(
                            "openUnrealizedPnlVnd".to_owned(),
                            json!(m.open_unrealized_pnl_vnd.round()),
                        );
                        obj.insert(
                            "openUnrealizedReturnPct".to_owned(),
                            json!((m.open_unrealized_return_pct * 100.0).round() / 100.0),
                        );
                    }
                    obj.insert(
                        "mfePct".to_owned(),
                        json!((m.mfe_pct * 100.0).round() / 100.0),
                    );
                    obj.insert(
                        "peakUnrealizedPnlVnd".to_owned(),
                        json!(m.peak_unrealized_pnl_vnd.round()),
                    );
                    obj.insert(
                        "isRoundTripGiveback".to_owned(),
                        json!(m.is_round_trip_giveback),
                    );
                    obj.insert("mistakeCodes".to_owned(), json!(m.mistake_codes));
                    Value::Object(obj)
                })
                .collect();

            let mut out = json!({
                "advisoryOnly": true,
                "asOf": as_of,
                "symbol": verdict.symbol,
                "severity": verdict.severity,
                "passedClean": verdict.passed_clean,
                "currentSymbolWeightPct": (verdict.current_symbol_weight_pct * 100.0).round() / 100.0,
                "projectedSymbolWeightPct": (verdict.projected_symbol_weight_pct * 100.0).round() / 100.0,
                "maxSymbolAllocationPct": verdict.max_symbol_allocation_pct,
                "openHoldingsCount": verdict.open_holdings_count,
                "nineBallMaxHoldings": verdict.nine_ball_max_holdings,
                "recommendedWaitPriceVnd": verdict.recommended_wait_price_vnd.map(f64::round),
                "triggeredWarnings": verdict.triggered_warnings,
                "matchedSymbolPastLosses": compact_past_losses,
                "bannerMarkdownVi": truncate_utf8_bytes_clean(&verdict.banner_markdown_vi, 1_400),
            });
            shrink_pretrade_guard_mcp_json(&mut out, 3_600);
            out
        }

        "sumi_routine_and_checklist" => {
            ensure_personal_tool_not_blind_locked("sumi_routine_and_checklist")?;
            let readonly_mode = is_mcp_readonly_mode();
            let action = args
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("status");
            let now_ms = args
                .get("now_utc_ms")
                .and_then(Value::as_i64)
                .unwrap_or_else(|| Utc::now().timestamp_millis());
            let explicit_ceiling = args
                .get("nine_ball_ceiling")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let explicit_guard_alert = args.get("guard_change_alert").and_then(Value::as_bool);

            let is_mutating = matches!(
                action,
                "complete_step"
                    | "checkin_5s"
                    | "add_reminder"
                    | "dismiss_reminder"
                    | "update_prefs"
            );
            if readonly_mode && is_mutating {
                return Ok(json!({
                    "advisoryOnly": true,
                    "persisted": false,
                    "readonlyBlocked": true,
                    "action": action,
                    "note": "SUMI_MCP_READONLY=1 đang bật: bỏ qua thao tác ghi lịch/checklist lên đĩa (0-byte write)."
                }));
            }

            let mem_dir = default_agent_brain_dir(data_dir_override);
            let Some(mem) = open_personal_memory_store(&mem_dir, readonly_mode)? else {
                let dt_ict = sumi_agent_memory::utc_ms_to_ict_datetime(now_ms);
                return Ok(json!({
                    "advisoryOnly": true,
                    "tradingDate": dt_ict.date_naive().format("%Y-%m-%d").to_string(),
                    "currentStreakDays": 0,
                    "pendingReminders": [],
                    "note": "Chưa khởi tạo kho bộ nhớ cá nhân (0-byte Read-Only)."
                }));
            };

            match action {
                "complete_step" | "checkin_5s" => {
                    let step = args.get("step").and_then(Value::as_str).unwrap_or(
                        if action == "checkin_5s" {
                            "checkin_5s"
                        } else {
                            "step2"
                        },
                    );
                    let choice = args.get("choice").and_then(Value::as_str);
                    let date_opt = args.get("trading_date").and_then(Value::as_str);
                    let prefs = mem
                        .record_companion_checklist_action(date_opt, step, choice, None, now_ms)
                        .map_err(|e| e.to_string())?;
                    json!({
                        "advisoryOnly": true,
                        "persisted": true,
                        "action": action,
                        "step": step,
                        "prefs": prefs,
                    })
                }
                "add_reminder" => {
                    let prompt = args
                        .get("prompt")
                        .or_else(|| args.get("title"))
                        .and_then(Value::as_str)
                        .ok_or_else(|| "Thiếu tham số `prompt` để đặt lịch nhắc".to_owned())?;
                    let sym = args.get("symbol").and_then(Value::as_str);
                    let when = args.get("when_ict").and_then(Value::as_str);
                    let rem = mem
                        .parse_and_schedule_natural_reminder(prompt, sym, when, now_ms)
                        .map_err(|e| e.to_string())?;
                    json!({
                        "advisoryOnly": true,
                        "persisted": true,
                        "scheduledReminder": rem,
                    })
                }
                "dismiss_reminder" => {
                    let rem_id = args
                        .get("reminder_id")
                        .and_then(Value::as_str)
                        .ok_or_else(|| "Thiếu `reminder_id`".to_owned())?;
                    let ok = mem
                        .dismiss_companion_reminder(rem_id, now_ms)
                        .map_err(|e| e.to_string())?;
                    json!({ "advisoryOnly": true, "dismissed": ok, "reminderId": rem_id })
                }
                "update_prefs" => {
                    let calm = args.get("calm_mode_intraday").and_then(Value::as_bool);
                    let macos = args
                        .get("macos_notifications_enabled")
                        .and_then(Value::as_bool);
                    let tg = args
                        .get("telegram_notifications_enabled")
                        .and_then(Value::as_bool);
                    let prefs = mem
                        .update_companion_routine_prefs(calm, macos, tg, now_ms)
                        .map_err(|e| e.to_string())?;
                    json!({ "advisoryOnly": true, "persisted": true, "prefs": prefs })
                }
                _ => {
                    let st = open_market_store(market_db_override);
                    let as_of = sumi_agent_memory::utc_ms_to_ict_datetime(now_ms)
                        .date_naive()
                        .format("%Y-%m-%d")
                        .to_string();
                    let (live_ceiling, live_guard_alert, _) =
                        if explicit_ceiling.is_none() || explicit_guard_alert.is_none() {
                            evaluate_fast_nine_ball_ceiling(st.as_ref(), Some(&as_of))
                        } else {
                            ("2/3".to_owned(), false, String::new())
                        };
                    let eff_ceiling = explicit_ceiling.unwrap_or(live_ceiling.as_str());
                    let eff_guard_alert = explicit_guard_alert.unwrap_or(live_guard_alert);
                    let shield_alerts = mem
                        .evaluate_personal_holding_shield(st.as_ref(), &as_of)
                        .map_or(0, |s| s.urgent_alert_count);
                    let bridge = YumekoReadOnlyBridge::discover_default();
                    let rep_opt = mem
                        .compute_personal_forensics(
                            st.as_ref(),
                            Some(&bridge),
                            &as_of,
                            !readonly_mode,
                        )
                        .ok();
                    let top_hint = rep_opt
                        .as_ref()
                        .and_then(|r| r.fingerprint.top_mistakes.first())
                        .map(|b| (b.short_code.as_str(), b.title_vi.as_str()));
                    let camps = rep_opt.as_ref().map_or(&[][..], |r| r.campaigns.as_slice());
                    let status = mem
                        .evaluate_companion_routine_status(
                            now_ms,
                            eff_ceiling,
                            eff_guard_alert,
                            shield_alerts,
                            top_hint,
                            camps,
                            readonly_mode,
                        )
                        .map_err(|e| e.to_string())?;
                    let mut out = serde_json::to_value(status).map_err(|e| e.to_string())?;
                    if let Some(obj) = out.as_object_mut() {
                        obj.insert("advisoryOnly".to_owned(), json!(true));
                    }
                    shrink_inner_mcp_json(&mut out, "pendingReminders", 2_400);
                    out
                }
            }
        }

        other => return Err(format!("Unknown Sumi Agent MCP tool: {other}")),
    };

    Ok(enforce_6kb_budget(raw_out))
}

#[cfg(test)]
thread_local! {
    static TEST_MCP_READONLY_OVERRIDE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(crate) fn with_test_mcp_readonly_mode<R>(readonly: bool, f: impl FnOnce() -> R) -> R {
    struct ResetGuard(Option<bool>);
    impl Drop for ResetGuard {
        fn drop(&mut self) {
            TEST_MCP_READONLY_OVERRIDE.with(|c| c.set(self.0));
        }
    }
    let prev = TEST_MCP_READONLY_OVERRIDE.with(|c| {
        let p = c.get();
        c.set(Some(readonly));
        p
    });
    let _guard = ResetGuard(prev);
    f()
}

pub(crate) fn is_mcp_readonly_mode() -> bool {
    #[cfg(test)]
    if let Some(ov) = TEST_MCP_READONLY_OVERRIDE.with(std::cell::Cell::get) {
        return ov;
    }
    std::env::var("SUMI_MCP_READONLY")
        .ok()
        .is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes"))
}

fn ensure_personal_tool_not_blind_locked(tool_name: &str) -> Result<(), String> {
    if std::env::var("SUMI_BLIND_LOCK")
        .ok()
        .is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes"))
    {
        return Err(format!(
            "BLIND_DRILL_LOCK: Công cụ `{tool_name}` chứa dữ liệu định danh cá nhân nên bị khóa kín 100% khi SUMI_BLIND_LOCK=1."
        ));
    }
    Ok(())
}

fn open_personal_memory_store(
    mem_dir: &Path,
    readonly_mode: bool,
) -> Result<Option<SumiAgentMemoryStore>, String> {
    if readonly_mode {
        SumiAgentMemoryStore::open_existing_readonly(mem_dir).map_err(|e| e.to_string())
    } else {
        SumiAgentMemoryStore::open(mem_dir, None)
            .map(Some)
            .map_err(|e| e.to_string())
    }
}

fn truncate_utf8_bytes_clean(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_owned();
    }
    let target = max_bytes.saturating_sub(3);
    let mut cut = 0usize;
    for (idx, ch) in s.char_indices() {
        if idx + ch.len_utf8() > target {
            break;
        }
        cut = idx + ch.len_utf8();
    }
    format!("{}...", s[..cut].trim_end())
}

fn shrink_pretrade_guard_mcp_json(v: &mut Value, max_bytes: usize) {
    while serde_json::to_string(v).map_or(0, |s| s.len()) > max_bytes {
        if v.get("triggeredWarnings")
            .and_then(Value::as_array)
            .is_some_and(|a| a.len() > 2)
            && let Some(arr) = v.get_mut("triggeredWarnings").and_then(Value::as_array_mut)
        {
            arr.pop();
            continue;
        }
        if v.get("matchedSymbolPastLosses")
            .and_then(Value::as_array)
            .is_some_and(|a| a.len() > 1)
            && let Some(arr) = v
                .get_mut("matchedSymbolPastLosses")
                .and_then(Value::as_array_mut)
        {
            arr.pop();
            continue;
        }
        if let Some(cur_banner) = v
            .get("bannerMarkdownVi")
            .and_then(Value::as_str)
            .filter(|b| b.len() > 420)
            .map(|b| truncate_utf8_bytes_clean(b, (b.len() * 3) / 4))
        {
            v["bannerMarkdownVi"] = Value::String(cur_banner);
            continue;
        }
        if v.get("triggeredWarnings")
            .and_then(Value::as_array)
            .is_some_and(|a| a.len() > 1)
            && let Some(arr) = v.get_mut("triggeredWarnings").and_then(Value::as_array_mut)
        {
            arr.pop();
            continue;
        }
        break;
    }
}

fn exceeds_mcp_budget(v: &Value, max_inner_bytes: usize) -> bool {
    let Ok(s) = serde_json::to_string(v) else {
        return false;
    };
    let escaped_extra = s.bytes().filter(|&b| b == b'"' || b == b'\\').count();
    s.len() > max_inner_bytes || (s.len() + escaped_extra + 140) > 5_900
}

fn shrink_inner_mcp_json(v: &mut Value, array_key: &str, max_bytes: usize) {
    while exceeds_mcp_budget(v, max_bytes) {
        if v.get("annualTable")
            .and_then(Value::as_array)
            .is_some_and(|a| a.len() > 2)
            && let Some(ann) = v.get_mut("annualTable").and_then(Value::as_array_mut)
        {
            ann.remove(0);
            continue;
        }
        if v.get("annualBreakdown")
            .and_then(Value::as_array)
            .is_some_and(|a| a.len() > 2)
            && let Some(ann) = v.get_mut("annualBreakdown").and_then(Value::as_array_mut)
        {
            ann.remove(0);
            continue;
        }
        if let Some(arr) = v.get_mut(array_key).and_then(Value::as_array_mut)
            && arr.len() > 1
        {
            arr.pop();
            continue;
        }
        if let Some(ann) = v.get_mut("annualTable").and_then(Value::as_array_mut)
            && !ann.is_empty()
        {
            ann.pop();
            continue;
        }
        if let Some(ann) = v.get_mut("annualBreakdown").and_then(Value::as_array_mut)
            && !ann.is_empty()
        {
            ann.pop();
            continue;
        }
        if let Some(arr) = v.get_mut(array_key).and_then(Value::as_array_mut)
            && !arr.is_empty()
        {
            arr.pop();
            continue;
        }
        break;
    }
}

#[cfg(test)]
mod v432_cache_tests {
    use super::*;
    use sumi_data::{OhlcvBar, ResolvedSymbol};

    #[test]
    fn v432_d1_candles_watermark_ignores_intraday_wal_and_invalidates_on_d1_update() {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("sumi_market.db");
        let st = SqliteMarketStore::open(&db_path).unwrap();

        let vni_sk = SymbolKey::new("HOSE", "VNINDEX").unwrap();
        let fpt_sk = SymbolKey::new("HOSE", "FPT").unwrap();
        st.upsert_symbol(&ResolvedSymbol::from_cafef_vn_ticker(
            "HOSE", "VNINDEX", true,
        ))
        .unwrap();
        st.upsert_symbol(&ResolvedSymbol::from_cafef_vn_ticker("HOSE", "FPT", false))
            .unwrap();

        let base_ms = 1_760_000_000_000_i64;
        let vni_d1: Vec<OhlcvBar> = (0..65_i64)
            .map(|i| {
                let c = 1_240.0 + (i as f64) * 1.5;
                OhlcvBar::new(
                    base_ms + i * 86_400_000,
                    c - 2.0,
                    c + 3.0,
                    c - 3.0,
                    c,
                    600_000_000.0,
                )
            })
            .collect();
        let fpt_d1: Vec<OhlcvBar> = (0..65_i64)
            .map(|i| {
                let c = 120_000.0 + (i as f64) * 300.0;
                OhlcvBar::new(
                    base_ms + i * 86_400_000,
                    c - 200.0,
                    c + 400.0,
                    c - 300.0,
                    c,
                    1_500_000.0,
                )
            })
            .collect();
        st.upsert_bars(
            &SeriesKey::new(&vni_sk, Interval::D1, Adjustment::Splits),
            &vni_d1,
            "test",
            Some(true),
        )
        .unwrap();
        st.upsert_bars(
            &SeriesKey::new(&fpt_sk, Interval::D1, Adjustment::Splits),
            &fpt_d1,
            "test",
            Some(true),
        )
        .unwrap();

        let wm_initial = compute_d1_candles_watermark(&st, None);
        let snap1 = evaluate_live_nine_ball_and_tactical_phase(Some(&st), None);

        // 1. Appending `1h` and `15m` intraday bars touches `-wal` mtime, MUST NOT alter `wm_initial`!
        let intraday_bars: Vec<OhlcvBar> = (0..5_i64)
            .map(|i| {
                OhlcvBar::new(
                    base_ms + 64 * 86_400_000 + i * 3_600_000,
                    138_000.0,
                    138_500.0,
                    137_800.0,
                    138_200.0,
                    120_000.0,
                )
            })
            .collect();
        st.upsert_bars(
            &SeriesKey::new(&fpt_sk, Interval::H1, Adjustment::Splits),
            &intraday_bars,
            "ws_live",
            Some(false),
        )
        .unwrap();
        let wm_after_intraday = compute_d1_candles_watermark(&st, None);
        assert_eq!(
            wm_after_intraday, wm_initial,
            "Intraday 1h/15m writes into -wal MUST NOT bust D1 9-Ball cache watermark!"
        );
        let t0 = std::time::Instant::now();
        let snap2 = evaluate_live_nine_ball_and_tactical_phase(Some(&st), None);
        assert!(t0.elapsed().as_millis() < 25);
        assert_eq!(snap1.0, snap2.0);

        // 2. Updating same-day `15:05 EOD` close on `HOSE:VNINDEX` `1D` MUST immediately change watermark!
        let mut last_vni = *vni_d1.last().unwrap();
        last_vni.close += 8.5;
        st.upsert_bars(
            &SeriesKey::new(&vni_sk, Interval::D1, Adjustment::Splits),
            &[last_vni],
            "eod_1505",
            Some(false),
        )
        .unwrap();
        let wm_after_same_day_eod = compute_d1_candles_watermark(&st, None);
        assert_ne!(
            wm_after_same_day_eod, wm_initial,
            "Same-day 15:05 EOD close update on HOSE:VNINDEX 1D MUST invalidate D1 watermark!"
        );

        // 3. Appending a new `1D` bar on any stock MUST also change watermark!
        let next_fpt = OhlcvBar::new(
            base_ms + 65 * 86_400_000,
            140_000.0,
            141_500.0,
            139_500.0,
            141_000.0,
            1_800_000.0,
        );
        st.upsert_bars(
            &SeriesKey::new(&fpt_sk, Interval::D1, Adjustment::Splits),
            &[next_fpt],
            "eod_next",
            Some(false),
        )
        .unwrap();
        let wm_after_new_d1 = compute_d1_candles_watermark(&st, None);
        assert_ne!(wm_after_new_d1, wm_after_same_day_eod);

        // 4. Cold-process simulation: once `>= 15` equities are seeded and `<parent>/agent_brain` exists,
        // `.nine_ball_snapshot_cache_v1.json` persists across process restarts (RAM cache eviction) and hits in < 15ms!
        let sample_eq_bars: Vec<OhlcvBar> = (0..65_i64)
            .map(|i| {
                let c = 30_000.0 + (i as f64) * 150.0;
                OhlcvBar::new(
                    base_ms + i * 86_400_000,
                    c - 100.0,
                    c + 200.0,
                    c - 200.0,
                    c,
                    900_000.0,
                )
            })
            .collect();
        for sym in [
            "VCB", "TCB", "ACB", "MBB", "BID", "CTG", "HPG", "SSI", "VND", "MWG", "GAS", "REE",
            "PNJ", "DGC", "GMD",
        ] {
            let sk = SymbolKey::new("HOSE", sym).unwrap();
            st.upsert_symbol(&ResolvedSymbol::from_cafef_vn_ticker("HOSE", sym, false))
                .unwrap();
            st.upsert_bars(
                &SeriesKey::new(&sk, Interval::D1, Adjustment::Splits),
                &sample_eq_bars,
                "seed",
                Some(true),
            )
            .unwrap();
        }
        let brain_dir = tmp.path().join("agent_brain");
        std::fs::create_dir_all(&brain_dir).unwrap();
        if let Ok(mut g) = live_nine_ball_cache().lock() {
            g.clear();
        }
        let seeded_snap = evaluate_live_nine_ball_and_tactical_phase(Some(&st), None);
        assert_ne!(seeded_snap.0.2, "SPARSE_DB");
        assert!(brain_dir.join(NINE_BALL_DISK_CACHE_FILE).is_file());

        // Evict in-RAM cache to simulate a brand-new cold OS process start!
        if let Ok(mut g) = live_nine_ball_cache().lock() {
            g.clear();
        }
        let t_cold = std::time::Instant::now();
        let cold_hit = evaluate_live_nine_ball_and_tactical_phase(Some(&st), None);
        assert!(
            t_cold.elapsed().as_secs_f64() * 1000.0 < 15.0,
            "Cold-process 9-Ball disk cache hit must complete in < 15ms!"
        );
        assert_eq!(cold_hit, seeded_snap);
    }
}
