use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use chrono::{Datelike, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sumi_core::backtest::PitFundamentalObs;
use sumi_core::data::Timeframe;
use sumi_core::fox_dna::{
    evaluate_live_u3_technical_gate_with_u7, evaluate_live_u6_pit_bctc_gate_with_context,
};
use sumi_core::indicators::{
    MedioTrendState, NATIVE_BB_V41_ALPHA_DEMAND, NukidaDirection, QmvBbStatus, QmvCycleNode,
    compute_pa_medio_structure, compute_pa_nukida_123bo, compute_qmv_blackbox_v2_for_symbol,
    compute_qmv_merged_vpa, compute_qmv_regime_ribbon_div, compute_qmv_smart_money_cycle,
    compute_qmv_zone_3touch, compute_sumi_native_bb_v41_with_benchmark,
    override_blackbox_bar_with_qmv_real,
};
use sumi_core::model::Candle;
use sumi_core::scanner::{
    BBHorizon, ConfluenceWeightProfile, MarketRegime, NineBallRotationReport, PitUniverseFeedInput,
    PrecomputedCatalogMatrix, QmvMarketBreadthBbReport, QmvMoneyTier, QmvPriceTier, QmvSector,
    QmvSectorGroup, QmvUniverseSymbolFeed, SIGNAL_CATALOG, SignalCategory, SignalDirection,
    SignalOutputType, catalog_entry_index, compute_qmv_topdown_radar_with_vnindex,
    detect_bo_cung_manipulation, evaluate_symbol_scan, is_qmv_screener_signal, lookup_qmv_profile,
    resolve_live_pit_dt1_dt2_tiers, resolve_vn_sector_and_group,
};
use sumi_data::{
    Adjustment, BarQueryMode, BarsRequest, EnrichedPitQuarterRow, FundamentalSnapshot, Interval,
    SeriesKey, SourcedDailyBar, SqliteMarketStore, SymbolKey,
    compute_pit_split_adjusted_live_valuation,
};
use sumi_yumeko_bridge::{
    BeneishZone, CorporateSafetyAuditDto, DivisionSymbolEntryDto, QmvScreenerSnapshotDto,
    YumekoPracticalBasketsDto, YumekoReadOnlyBridge, evaluate_full_pit_rows_corporate_safety,
};
use tauri::State;

use crate::commands::market::curated_catalog;
use crate::error::{DesktopError, DesktopResult};
use crate::state::AppState;
use crate::workspace_db::SavedScreenRecord;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignalCatalogItemDto {
    pub id: String,
    pub ast_alias: String,
    pub label_en: String,
    pub label_vi: String,
    pub description: String,
    pub category: String,
    pub category_label: String,
    pub output_type: String,
    pub status: String,
    pub warmup_bars: usize,
    pub is_qmv_core: bool,
    pub is_ohlcv_proxy: bool,
    pub qmv_role: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StockScreenerInput {
    /// `"ALL"` | `"ALL_VN"` | `"HOSE"` | `"HNX"` | `"UPCOM"` | `"QMV30"` | `"QMV60"` | `"DT1"` | `"DT2"` | `"DT3"` | `"WATCHLIST"`
    pub exchange_filter: String,
    /// Optional explicit tickers (used when `exchange_filter == "WATCHLIST"`).
    pub tickers: Option<Vec<String>>,
    /// Optional filter by a single `SIGNAL_CATALOG` entry id (legacy compatibility).
    pub signal_id: Option<String>,
    /// Multi-condition QMV Screener `AND` signal filter (`signal_ids` — all selected signals must fire!).
    #[serde(default)]
    pub signal_ids: Vec<String>,
    /// Optional QMV basket filter (`"QMV30"` | `"QMV60"` | `"CORE10"`).
    #[serde(default)]
    pub qmv_basket: Option<String>,
    /// Optional QMV sector group (`"GROUP_1"` | `"GROUP_2"` | `"GROUP_3"`).
    #[serde(default)]
    pub sector_group_filter: Option<String>,
    /// Optional QMV sector (`"BANKING"`, `"BROKERAGE"`, `"REAL_ESTATE"`, `"CONSTRUCTION_STEEL"`, ...).
    #[serde(default)]
    pub sector_filter: Option<String>,
    /// Optional QMV money tier (`"DT1"` | `"DT2"` | `"DT3"`).
    #[serde(default)]
    pub money_tier_filter: Option<String>,
    /// Optional QMV price tier (`"UNDER_10K"` | `"10K_30K"` | `"30K_50K"` | `"OVER_50K"`).
    #[serde(default)]
    pub price_tier_filter: Option<String>,
    /// Optional minimum 20-session average volume (`>= 50,000` QMV V7 liquidity gate).
    #[serde(default)]
    pub min_avg_vol_20: Option<f64>,
    /// Optional signal category filter (`"all"`, `"health"`, `"flow"`, `"divergence"`, ...).
    pub category_filter: Option<String>,
    /// Optional regime filter (`"Uptrend"`, `"Downtrend"`, `"Pullback"`, `"Recovery"`, `"SidewaysSqueeze"`, `"Neutral"`).
    pub regime_filter: Option<String>,
    /// Optional text query matching ticker or company name.
    pub search_query: Option<String>,
    /// Limit maximum scanned symbols (default 500 to cover all 475 Vietnam symbols).
    pub max_symbols: Option<usize>,
    /// Multi-condition numeric filters (v2.2): RSI min/max, RVOL min, Change% min/max, MACD sign, Health Score min.
    #[serde(default)]
    pub min_rsi: Option<f64>,
    #[serde(default)]
    pub max_rsi: Option<f64>,
    #[serde(default)]
    pub min_rvol: Option<f64>,
    #[serde(default)]
    pub min_change_pct: Option<f64>,
    #[serde(default)]
    pub max_change_pct: Option<f64>,
    /// `"positive"` | `"negative"` | `"all"`
    #[serde(default)]
    pub macd_filter: Option<String>,
    #[serde(default)]
    pub min_health_score: Option<f64>,
    /// Optional explicit opt-in to refresh up to 60 stale symbols before running the scan.
    #[serde(default)]
    pub auto_refresh_stale: Option<bool>,
    // === Wave 4: Multi-Timeframe (1W/1D/1H), Fundamental (DN01/TV) & Yumeko QMV Blackbox Filters ===
    /// Optional weekly (`1W` resampled from `1D`) regime filter (`"Uptrend"`, `"Pullback"`, `"Recovery"`, ...)
    #[serde(default)]
    pub weekly_regime_filter: Option<String>,
    /// Stage-2 funnel: evaluate `1H` timing on top `<= 25` Stage-1 survivors (`true`/`false`)
    #[serde(default)]
    pub enable_mtf_1h: Option<bool>,
    #[serde(default)]
    pub max_pe: Option<f64>,
    #[serde(default)]
    pub max_pb: Option<f64>,
    #[serde(default)]
    pub min_roe: Option<f64>,
    #[serde(default)]
    pub min_market_cap_bn: Option<f64>,
    #[serde(default)]
    pub only_money_in_today: Option<bool>,
    #[serde(default)]
    pub min_qmv_tmc: Option<f64>,
    #[serde(default)]
    pub min_qmv_dspi: Option<f64>,
    #[serde(default)]
    pub only_qmv_reversal_t_plus: Option<bool>,
    // === Milestone M3: Top-Down 9-Ball Radar, Anti-Delisting Safety, Bo Cung & Causal Replay Lock ===
    #[serde(default)]
    pub hide_bo_cung: Option<bool>,
    #[serde(default)]
    pub only_safe_anti_delisting: Option<bool>,
    #[serde(default)]
    pub as_of_timestamp_ms: Option<i64>,
    #[serde(default)]
    pub respect_replay_cursor: Option<bool>,
    // === Chặng 3B Single-Brain `CAND_K` Gates: PIT BCTC (IAS-33) & U3 RS / Anti-Chase ===
    #[serde(default)]
    pub only_u6_quality_pass: Option<bool>,
    #[serde(default)]
    pub only_u3_leader_pass: Option<bool>,
    #[serde(default)]
    pub min_eps_yoy: Option<f64>,
    #[serde(default)]
    pub max_dilution_pct: Option<f64>,
    // === Sumi v4.0 2-Step QMV Funnel Filters (`Native BB v4.1` Tier-1 & Tier-2 Quick Presets) ===
    #[serde(default)]
    pub only_tier1_flow_pass: Option<bool>,
    #[serde(default)]
    pub only_v4_flipzone_dryup: Option<bool>,
    #[serde(default)]
    pub only_native_bb_supply_dryup: Option<bool>,
    #[serde(default)]
    pub only_native_bb_stealth_accum: Option<bool>,
    #[serde(default)]
    pub only_native_bb_outflow_warn: Option<bool>,
    /// `Upg-6` (`Sumi v4.3`): Optional explicit Phase 4 weak-stock (`RS20 < 0%`) filter override.
    #[serde(default)]
    pub lock_phase4_weak_rs20: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenerRowDto {
    pub ticker: String,
    pub exchange: String,
    pub symbol: String,
    pub description: String,
    pub last_close: f64,
    pub change_pct: f64,
    pub last_volume: f64,
    pub avg_vol_20: Option<f64>,
    pub rvol_20: Option<f64>,
    pub rsi_14: Option<f64>,
    pub macd_hist: Option<f64>,
    pub atr_pct: Option<f64>,
    pub regime: String,
    pub regime_short: String,
    pub health_score: Option<f64>,
    pub bullish_signals: u8,
    pub bearish_signals: u8,
    pub matched_signals: Vec<String>,
    pub selected_signal_value: Option<String>,
    pub last_timestamp_ms: i64,
    pub qmv_sector_group: String,
    pub qmv_sector: String,
    pub qmv_sector_label: String,
    pub money_tier: String,
    pub in_qmv30: bool,
    pub in_qmv60: bool,
    pub price_tier: String,
    pub qmv_flow_z50_t05: Option<f64>,
    pub qmv_flow_z50_t20: Option<f64>,
    // Wave 4 MTF + Fundamentals + Yumeko QMV Real columns
    pub weekly_regime: String,
    pub weekly_regime_short: String,
    pub hourly_timing: Option<String>,
    pub mtf_aligned: bool,
    pub pe: Option<f64>,
    pub pb: Option<f64>,
    pub roe: Option<f64>,
    pub market_cap_bn: Option<f64>,
    pub qmv_real_tmc: Option<f64>,
    pub qmv_real_dspi: Option<f64>,
    pub qmv_real_money_in_today: bool,
    pub qmv_real_provenance: bool,
    // Milestone M3: 0-5★ Momentum, Raw Penny Price, Bo Cung & Corporate Safety
    pub star_rating: u8,
    pub star_momentum: String,
    pub is_bo_cung: bool,
    pub bo_cung_score: f64,
    pub raw_unadjusted_close: Option<f64>,
    pub is_penny_under_10k_raw: bool,
    pub safety_passed: Option<bool>,
    pub safety_summary: Option<String>,
    pub beneish_m_score: Option<f64>,
    pub beneish_manipulator_risk: bool,
    pub pa_medio_trend: String,
    pub pa_nukida_signal: Option<String>,
    // Chặng 3B Single-Brain `CAND_K`: PIT BCTC (IAS-33), U3 RS / Anti-Chase & U4 Promotion
    pub pit_quarter_label: Option<String>,
    pub pit_eps_yoy_pct: Option<f64>,
    pub pit_roe_pct: Option<f64>,
    pub pit_dilution_pct: Option<f64>,
    pub u6_quality_passed: bool,
    pub u6_veto_reason_vi: Option<String>,
    pub rs20_pct: Option<f64>,
    pub rs60_pct: Option<f64>,
    pub ext_sma50_pct: Option<f64>,
    pub u3_gate_passed: bool,
    pub u3_veto_reason_vi: Option<String>,
    pub is_u4_promoted_dt2: bool,
    // Sumi v4.0 Native BB v4.1 Tier-1 Flow & Tie-Breaker Priority (`0..100`)
    pub native_bb_status: String,
    pub native_bb_em03: f64,
    pub native_bb_priority_score: f64,
    pub native_bb_supply_dryup: bool,
    pub native_bb_stealth_accum: bool,
    pub native_bb_fomo_veto: bool,
    pub tier1_flow_gate_pass: bool,
    #[serde(default)]
    pub v4_buy_signal_kind: String,
    #[serde(default)]
    pub v4_causal_rr: Option<f64>,
    #[serde(default)]
    pub minority_leakage_pct: Option<f64>,
    #[serde(default)]
    pub valuation_anomaly_flag: bool,
    #[serde(default)]
    pub dechow_f_score: Option<f64>,
    #[serde(default)]
    pub altman_z_double_prime: Option<f64>,
    #[serde(default)]
    pub forensic_tier: Option<String>,
    #[serde(default)]
    pub in_qmv_portfolio: bool,
    #[serde(default)]
    pub in_qmv_screener: bool,
    #[serde(default)]
    pub in_qmv_ideals: bool,
    #[serde(default)]
    pub qmv_real_content_date: Option<String>,
    #[serde(default)]
    pub qmv_real_staleness_sessions: Option<usize>,
    #[serde(default)]
    pub qmv_real_fresh_5d: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StockScreenerResponse {
    pub total_catalog_signals: usize,
    pub scanned_symbols: usize,
    pub matched_symbols: usize,
    pub elapsed_ms: u64,
    pub expected_session_date: String,
    pub fresh_symbols_count: usize,
    pub stale_symbols_count: usize,
    pub median_cached_date: Option<String>,
    pub rows: Vec<ScreenerRowDto>,
    // Milestone M3 Top-Down Radar & Causal Replay Metadata
    pub market_breadth_bb: Option<QmvMarketBreadthBbReport>,
    pub nine_ball_rotation: Option<NineBallRotationReport>,
    pub bo_cung_hidden_count: usize,
    pub replay_locked: bool,
    pub blind_masked: bool,
    // Sumi v4.0 Causal 4-Gear Market Slot Gearbox (`0 / 2 / 4 / 6 × 12.5% NAV`)
    pub recommended_max_slots: usize,
    pub slot_nav_pct: f64,
    pub vnindex_rv20_pct: Option<f64>,
    pub pit_breadth_above_sma50_pct: Option<f64>,
    pub slot_gear_reason_vi: String,
    #[serde(default)]
    pub tactical_phase: Option<sumi_core::scanner::MarketTacticalPhaseSnapshotV1>,
    #[serde(default)]
    pub yumeko_baskets: Option<YumekoPracticalBasketsDto>,
}

#[tauri::command]
pub fn get_signal_catalog() -> Vec<SignalCatalogItemDto> {
    SIGNAL_CATALOG
        .iter()
        .map(|entry| SignalCatalogItemDto {
            id: entry.id.to_owned(),
            ast_alias: entry.ast_alias.to_owned(),
            label_en: entry.label_en.to_owned(),
            label_vi: entry.label_vi.to_owned(),
            description: entry.description.to_owned(),
            category: entry.category.key().to_owned(),
            category_label: entry.category.full_label().to_owned(),
            output_type: entry.output_type.short_label().to_owned(),
            status: entry.status.short_label().to_owned(),
            warmup_bars: entry.warmup_bars,
            is_qmv_core: is_qmv_screener_signal(entry.id),
            is_ohlcv_proxy: entry.is_ohlcv_proxy,
            qmv_role: entry.qmv_role().code().to_owned(),
        })
        .collect()
}

fn parse_regime_name(name: &str) -> Option<MarketRegime> {
    match name.trim().to_ascii_lowercase().as_str() {
        "uptrend" | "up" => Some(MarketRegime::Uptrend),
        "downtrend" | "dn" => Some(MarketRegime::Downtrend),
        "pullback" | "pb" => Some(MarketRegime::Pullback),
        "recovery" | "rec" => Some(MarketRegime::Recovery),
        "sidewayssqueeze" | "squeeze" | "sqz" => Some(MarketRegime::SidewaysSqueeze),
        "neutral" | "neu" => Some(MarketRegime::Neutral),
        _ => None,
    }
}

fn parse_category_key(key: &str) -> Option<SignalCategory> {
    SignalCategory::ALL_TABS
        .iter()
        .copied()
        .find(|c| c.key().eq_ignore_ascii_case(key.trim()))
        .filter(|c| *c != SignalCategory::All)
}

/// Strictly causal `1D -> 1W` resampling grouped by ISO week in Vietnam time (`UTC+7`).
fn resample_daily_to_weekly(daily: &[Candle]) -> Vec<Candle> {
    let mut weekly: Vec<Candle> = Vec::new();
    let mut current_week: Option<(i32, u32)> = None;
    for c in daily {
        let ict_secs = c.timestamp.saturating_add(7 * 3600);
        let Some(dt) = Utc.timestamp_opt(ict_secs, 0).single() else {
            continue;
        };
        let iso = dt.iso_week();
        let wk = (iso.year(), iso.week());
        if current_week == Some(wk)
            && let Some(last) = weekly.last_mut()
        {
            if c.high > last.high {
                last.high = c.high;
            }
            if c.low < last.low {
                last.low = c.low;
            }
            last.close = c.close;
            last.volume += c.volume.max(0.0);
        } else {
            current_week = Some(wk);
            weekly.push(Candle {
                timestamp: c.timestamp,
                open: c.open,
                high: c.high,
                low: c.low,
                close: c.close,
                volume: c.volume.max(0.0),
                date_label: c.date_label.clone(),
            });
        }
    }
    weekly
}

fn is_bullish_or_pullback_regime(r: MarketRegime) -> bool {
    matches!(
        r,
        MarketRegime::Uptrend | MarketRegime::Pullback | MarketRegime::Recovery
    )
}

fn classify_hourly_timing(h1_candles: &[Candle]) -> Option<String> {
    if h1_candles.len() < 30 {
        return None;
    }
    let last = h1_candles.last()?;
    let n = h1_candles.len();
    let sma20: f64 = h1_candles[n - 20..].iter().map(|c| c.close).sum::<f64>() / 20.0;
    let sma10: f64 = h1_candles[n - 10..].iter().map(|c| c.close).sum::<f64>() / 10.0;
    let prev_close = h1_candles[n - 2].close;
    if last.close >= sma20 && sma10 >= sma20 {
        Some("BULL_1H".to_owned())
    } else if last.close >= sma20 * 0.985 && last.close >= prev_close {
        Some("PULLBACK_1H".to_owned())
    } else {
        Some("BEAR_1H".to_owned())
    }
}

const SCREENER_CACHE_TTL: Duration = Duration::from_secs(1800);
const PRESERVED_BREADTH_TTL: Duration = Duration::from_secs(1800);
const MAX_CACHED_UNIVERSE_SNAPSHOTS: usize = 2;
const SCREENER_MAX_RECENT_PIT_QUARTERS: usize = 12;
const SCREENER_SYMBOL_CHUNK_SIZE: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ScreenerDataSignature {
    pub d1_candles_watermark: String,
    pub pit_bctc_watermark: String,
    pub yumeko_db_mtime: u64,
}

#[derive(Clone, Copy)]
struct CompactCatalogPoint {
    float_value: f64,
    valid: bool,
    bool_value: Option<bool>,
    direction: Option<SignalDirection>,
}

impl CompactCatalogPoint {
    #[inline]
    const fn invalid() -> Self {
        Self {
            float_value: f64::NAN,
            valid: false,
            bool_value: None,
            direction: None,
        }
    }

    #[inline]
    fn finite_float(self) -> Option<f64> {
        self.float_value.is_finite().then_some(self.float_value)
    }

    #[inline]
    fn dir_short(self) -> Option<&'static str> {
        self.direction.map(SignalDirection::short_label)
    }
}

#[derive(Clone)]
struct CachedSymbolScanEntry {
    sym_key: SymbolKey,
    search_haystack_norm: String,
    eff_sg: QmvSectorGroup,
    eff_sector: QmvSector,
    eff_mt: QmvMoneyTier,
    p_tier: QmvPriceTier,
    d1_regime: MarketRegime,
    w1_regime: MarketRegime,
    matrix_regime_label: String,
    catalog_points: Box<[CompactCatalogPoint]>,
    v4_flipzone_dryup_ready: bool,
    v4_exit_warning_ready: bool,
    qmv_real_reversal_t_plus: bool,
    base_row: ScreenerRowDto,
}

type PersistedSymbolTaxonomyTuple = (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

struct CachedScreenerAuxMaps {
    as_of_key: String,
    replay_cutoff_ms: Option<i64>,
    data_sig: ScreenerDataSignature,
    created_at: Instant,
    local_funda_map: HashMap<String, FundamentalSnapshot>,
    raw_unadj_map: HashMap<String, f64>,
    symbol_taxonomy_map: HashMap<String, PersistedSymbolTaxonomyTuple>,
    pit_bctc_map: HashMap<String, Vec<PitFundamentalObs>>,
    pit_enriched_map: HashMap<String, Vec<EnrichedPitQuarterRow>>,
    vni_candles: Vec<Candle>,
    yumeko_qmv_map: HashMap<String, QmvScreenerSnapshotDto>,
    yumeko_div_map: HashMap<String, DivisionSymbolEntryDto>,
    yumeko_baskets: Option<YumekoPracticalBasketsDto>,
    qmv_portfolio_set: HashSet<String>,
    qmv_screener_set: HashSet<String>,
    qmv_ideals_set: HashSet<String>,
    standalone_safety_map: HashMap<String, CorporateSafetyAuditDto>,
}

fn resolve_screener_symbol_taxonomy(
    sym_up: &str,
    prof_opt: Option<&sumi_core::scanner::QmvSymbolProfile>,
    persisted_tax: Option<&PersistedSymbolTaxonomyTuple>,
    div_opt: Option<&DivisionSymbolEntryDto>,
) -> (QmvSectorGroup, QmvSector) {
    if let Some(p) = prof_opt {
        return (p.sector_group, p.sector);
    }
    if let Some((icb_code, icb_name, qmv_sec, qmv_sg)) = persisted_tax {
        if let Some(sec) = qmv_sec.as_deref().and_then(QmvSector::parse_str) {
            let sg = qmv_sg
                .as_deref()
                .and_then(QmvSectorGroup::parse_str)
                .unwrap_or_else(|| sumi_data::sector_group_for_sector(sec));
            return (sg, sec);
        }
        if let Some(pair) =
            sumi_core::scanner::map_icb_to_qmv_sector(icb_code.as_deref(), icb_name.as_deref())
        {
            return pair;
        }
    }
    if let Some(d) = div_opt {
        if let Some(sec) = d.qmv_sector_code.as_deref().and_then(QmvSector::parse_str) {
            let sg = QmvSectorGroup::parse_str(&d.sector_group_code)
                .unwrap_or_else(|| sumi_data::sector_group_for_sector(sec));
            return (sg, sec);
        }
        if let Some(pair) =
            sumi_core::scanner::map_icb_to_qmv_sector(d.icb_code.as_deref(), d.icb_name.as_deref())
        {
            return pair;
        }
    }
    resolve_vn_sector_and_group(sym_up)
}

struct CachedUniverseSnapshot {
    created_at: Instant,
    data_sig: ScreenerDataSignature,
    analog_epoch: u64,
    replay_cutoff_ms: Option<i64>,
    entries: Vec<CachedSymbolScanEntry>,
    market_breadth_bb: QmvMarketBreadthBbReport,
    nine_ball_rotation: NineBallRotationReport,
    total_universe_len: usize,
    recommended_max_slots: usize,
    vnindex_rv20_pct: Option<f64>,
    pit_breadth_above_sma50_pct: Option<f64>,
    slot_gear_reason_vi: String,
    tactical_phase: Option<sumi_core::scanner::MarketTacticalPhaseSnapshotV1>,
    yumeko_baskets: Option<YumekoPracticalBasketsDto>,
}

/// Causal 4-Gear Market Slot Gearbox (`0 / 2 / 4 / 6 × 12.5% NAV`) delegating directly to
/// `sumi_core::indicators::{compute_causal_market_slot_gearbox, format_market_slot_gearbox_reason_vi}`.
#[cfg(test)]
pub(crate) fn compute_causal_market_slot_gearbox(
    vni_candles: Option<&[Candle]>,
    pit_breadth_above_sma50_pct: Option<f64>,
) -> (usize, Option<f64>, String) {
    let snap = sumi_core::indicators::compute_causal_market_slot_gearbox(
        vni_candles,
        pit_breadth_above_sma50_pct,
    );
    let reason = sumi_core::indicators::format_market_slot_gearbox_reason_vi(&snap);
    (usize::from(snap.max_slots), snap.vnindex_rv20_pct, reason)
}

pub(crate) fn cached_pit_breadth_above_sma50_pct(
    cache: &ScreenerRuntimeCache,
    replay_cutoff_ms: Option<i64>,
) -> Option<f64> {
    cache
        .universes
        .values()
        .find(|u| {
            u.replay_cutoff_ms == replay_cutoff_ms && u.created_at.elapsed() <= SCREENER_CACHE_TTL
        })
        .and_then(|u| u.pit_breadth_above_sma50_pct)
        .or_else(|| {
            cache
                .preserved_pit_breadth
                .get(&replay_cutoff_ms)
                .filter(|(ts, _)| ts.elapsed() <= PRESERVED_BREADTH_TTL)
                .map(|(_, val)| *val)
        })
}

#[derive(Default)]
pub struct ScreenerRuntimeCache {
    aux_maps: Option<Arc<CachedScreenerAuxMaps>>,
    universes: HashMap<String, Arc<CachedUniverseSnapshot>>,
    preserved_pit_breadth: HashMap<Option<i64>, (Instant, f64)>,
}

impl ScreenerRuntimeCache {
    pub fn clear(&mut self) {
        self.aux_maps = None;
        self.universes.clear();
        self.universes.shrink_to_fit();
        self.preserved_pit_breadth.clear();
        self.preserved_pit_breadth.shrink_to_fit();
    }

    /// Refreshes single-symbol screener caches after an on-demand `1D Unadjusted` tail-desync heal
    /// without wiping the market-wide `pit_breadth_above_sma50_pct` backing the `SUMI_V4_FLOW_PULSE`
    /// Slot Gearbox HUD Pill (`Upg-2`).
    pub fn invalidate_single_symbol_preserving_breadth(&mut self, _sym: &SymbolKey) {
        for u in self.universes.values() {
            if let Some(b) = u.pit_breadth_above_sma50_pct {
                self.preserved_pit_breadth
                    .insert(u.replay_cutoff_ms, (u.created_at, b));
            }
        }
        self.aux_maps = None;
        self.universes.clear();
    }
}

fn sqlite_family_mtime_ms(db_path: &std::path::Path) -> u64 {
    let mut latest = 0_u64;
    let wal_str = format!("{}-wal", db_path.display());
    for cand in [db_path, std::path::Path::new(&wal_str)] {
        if let Ok(meta) = std::fs::metadata(cand)
            && let Ok(mod_time) = meta.modified()
            && let Ok(dur) = mod_time.duration_since(SystemTime::UNIX_EPOCH)
        {
            latest = latest.max(dur.as_millis() as u64);
        }
    }
    latest
}

fn resolve_screener_phase4_weak_rs20_lock(
    override_flag: Option<bool>,
    blind_masked: bool,
    universe_entry_count: usize,
    tactical_phase: Option<&sumi_core::scanner::MarketTacticalPhaseSnapshotV1>,
) -> bool {
    if blind_masked {
        return false;
    }
    let is_phase4_default_lock =
        universe_entry_count >= 25 && tactical_phase.is_some_and(|tp| tp.lock_weak_rs20_default);
    let in_tactical_phase4 =
        tactical_phase.is_none_or(|tp| tp.phase_number == 4 || tp.lock_weak_rs20_default);
    match override_flag {
        Some(flag) => in_tactical_phase4 && flag,
        None => is_phase4_default_lock,
    }
}

fn normalize_vn_cache_scope(ex_upper: &str) -> Option<&'static str> {
    match ex_upper {
        "HOSE" => Some("HOSE"),
        "HNX" => Some("HNX"),
        "UPCOM" => Some("UPCOM"),
        "" | "ALL" | "ALL_VN" | "PIT_DT1_DT2" | "PIT_DT1" | "QMV30" | "QMV60" | "CORE10"
        | "QMV_PORTFOLIO" | "QMV_SCREENER" | "QMV_IDEALS" | "DT1" | "DT2" | "DT3" => Some("ALL_VN"),
        _ => None,
    }
}

/// Process-wide single-flight lock coalescing cold `CachedUniverseSnapshot` construction between
/// startup `prewarm_screener_cache_readonly` (`+1.5s`) and concurrent `run_stock_screener` clicks.
fn screener_single_flight_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

fn compute_screener_data_signature(
    store: &SqliteMarketStore,
    bridge: &YumekoReadOnlyBridge,
    replay_cutoff_ms: Option<i64>,
) -> ScreenerDataSignature {
    let d1_candles_watermark = store
        .d1_candles_watermark_as_of(replay_cutoff_ms)
        .unwrap_or_else(|_| format!("mtime:{}", sqlite_family_mtime_ms(store.path())));
    let pit_bctc_watermark = store
        .pit_bctc_watermark_as_of(replay_cutoff_ms)
        .unwrap_or_else(|_| "0:0:0".to_owned());
    let yumeko_db_mtime = sqlite_family_mtime_ms(bridge.sqlite_path());
    ScreenerDataSignature {
        d1_candles_watermark,
        pit_bctc_watermark,
        yumeko_db_mtime,
    }
}

fn load_or_build_aux_maps(
    cache_lock: &std::sync::RwLock<ScreenerRuntimeCache>,
    store: &SqliteMarketStore,
    bridge: &YumekoReadOnlyBridge,
    as_of_str: Option<&str>,
    replay_cutoff_ms: Option<i64>,
    data_sig: &ScreenerDataSignature,
) -> Arc<CachedScreenerAuxMaps> {
    let as_of_key = as_of_str.unwrap_or("__LATEST__").to_owned();
    if let Ok(guard) = cache_lock.read()
        && let Some(ref existing) = guard.aux_maps
        && existing.as_of_key == as_of_key
        && existing.replay_cutoff_ms == replay_cutoff_ms
        && existing.data_sig == *data_sig
        && existing.created_at.elapsed() < SCREENER_CACHE_TTL
    {
        return Arc::clone(existing);
    }

    let (
        (
            local_funda_map,
            raw_unadj_map,
            symbol_taxonomy_map,
            pit_bctc_map,
            pit_enriched_map,
            standalone_safety_map,
            vni_candles,
        ),
        yumeko_qmv_map,
        yumeko_div_map,
        yumeko_baskets,
    ) = std::thread::scope(|s| {
        let h_store = s.spawn(|| {
            let mut funda = store.list_fundamentals_map().unwrap_or_default();
            let mut unadj = store
                .load_vn_unadjusted_close_map(replay_cutoff_ms)
                .unwrap_or_default();
            let mut sym_tax = store.load_vn_symbol_taxonomy_map().unwrap_or_default();
            let mut pit_enriched: HashMap<String, Vec<EnrichedPitQuarterRow>> =
                HashMap::with_capacity(sym_tax.len().max(256));
            let mut pit_map: HashMap<String, Vec<PitFundamentalObs>> =
                HashMap::with_capacity(sym_tax.len().max(256));
            let mut safety_map: HashMap<String, CorporateSafetyAuditDto> =
                HashMap::with_capacity(sym_tax.len().max(256));

            // Stream 59-column PIT BCTC one symbol at a time (`< 1 MB` working set vs `~140 MB` full-universe
            // `BTreeMap`), evaluating Corporate Safety immediately and retaining ONLY the `<= 12` most recent
            // quarters visible `<= replay_cutoff_ms` for Screener `U6` + `FIN_PE/PB` (`[P0-PERF-01]`).
            let _ = store.for_each_symbol_full_pit_rows_without_notes(|sym_k, full_rows| {
                let (icb_code, icb_name) = match sym_tax.get(sym_k) {
                    Some((c, n, _, _)) => (c.as_deref(), n.as_deref()),
                    None => (None, None),
                };
                safety_map.insert(
                    sym_k.to_owned(),
                    evaluate_full_pit_rows_corporate_safety(
                        sym_k, as_of_str, &full_rows, icb_code, icb_name,
                    ),
                );
                let visible_end = match replay_cutoff_ms {
                    Some(cut) => full_rows
                        .iter()
                        .filter(|r| r.base.public_visible_ts_ms <= cut)
                        .count(),
                    None => full_rows.len(),
                };
                let mut obs: Vec<PitFundamentalObs> =
                    Vec::with_capacity(visible_end.min(SCREENER_MAX_RECENT_PIT_QUARTERS));
                let mut bases: Vec<EnrichedPitQuarterRow> =
                    Vec::with_capacity(visible_end.min(SCREENER_MAX_RECENT_PIT_QUARTERS));
                for r in full_rows
                    .into_iter()
                    .filter(|r| {
                        replay_cutoff_ms.is_none_or(|cut| r.base.public_visible_ts_ms <= cut)
                    })
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .take(SCREENER_MAX_RECENT_PIT_QUARTERS)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                {
                    obs.push(PitFundamentalObs {
                        fiscal_year: r.base.fiscal_year,
                        fiscal_quarter: r.base.fiscal_quarter,
                        public_visible_ts: r.base.public_visible_ts_ms.div_euclid(1_000),
                        eps_ttm: r.base.eps_ttm,
                        eps_yoy_pct: r.base.eps_yoy_pct,
                        roe_pct: r.base.roe_pct,
                        net_profit_yoy_pct: r.base.net_profit_yoy_pct,
                        dilution_pct: r.base.dilution_pct,
                    });
                    bases.push(r.base);
                }
                obs.shrink_to_fit();
                bases.shrink_to_fit();
                pit_map.insert(sym_k.to_owned(), obs);
                pit_enriched.insert(sym_k.to_owned(), bases);
            });
            funda.shrink_to_fit();
            unadj.shrink_to_fit();
            sym_tax.shrink_to_fit();
            pit_map.shrink_to_fit();
            pit_enriched.shrink_to_fit();
            safety_map.shrink_to_fit();
            for (sym_k, (icb_code, icb_name, _, _)) in &sym_tax {
                if !safety_map.contains_key(sym_k) {
                    safety_map.insert(
                        sym_k.clone(),
                        evaluate_full_pit_rows_corporate_safety(
                            sym_k,
                            as_of_str,
                            &[],
                            icb_code.as_deref(),
                            icb_name.as_deref(),
                        ),
                    );
                }
            }
            let vni_qmode = match replay_cutoff_ms {
                Some(cut) => BarQueryMode::Forward {
                    before_ms: cut.saturating_add(1),
                },
                None => BarQueryMode::Init,
            };
            let vni_cs: Vec<Candle> = SymbolKey::new("HOSE", "VNINDEX")
                .ok()
                .and_then(|vk| {
                    store
                        .query_bars(
                            &SeriesKey::new(&vk, Interval::D1, Adjustment::Splits),
                            vni_qmode,
                            260,
                        )
                        .ok()
                })
                .map(|p| {
                    p.bars
                        .into_iter()
                        .filter(|b| replay_cutoff_ms.is_none_or(|cut| b.timestamp <= cut))
                        .map(|b| b.to_core_candle_unlabeled())
                        .collect()
                })
                .unwrap_or_default();
            store.shrink_sqlite_memory();
            (
                funda,
                unadj,
                sym_tax,
                pit_map,
                pit_enriched,
                safety_map,
                vni_cs,
            )
        });
        let h_qmv = s.spawn(|| {
            bridge
                .read_latest_qmv_screener_map(as_of_str)
                .unwrap_or_default()
        });
        let h_div = s.spawn(|| {
            bridge
                .read_division_daily_map(as_of_str)
                .unwrap_or_default()
        });
        let h_baskets = s.spawn(|| {
            bridge
                .read_qmv_practical_baskets_as_of(as_of_str)
                .ok()
                .flatten()
        });
        (
            h_store.join().unwrap_or_default(),
            h_qmv.join().unwrap_or_default(),
            h_div.join().unwrap_or_default(),
            h_baskets.join().ok().flatten(),
        )
    });

    let qmv_portfolio_set: HashSet<String> = yumeko_baskets
        .as_ref()
        .map(|b| b.portfolio_symbols.iter().cloned().collect())
        .unwrap_or_default();
    let qmv_screener_set: HashSet<String> = yumeko_baskets
        .as_ref()
        .map(|b| b.screener_symbols.iter().cloned().collect())
        .unwrap_or_default();
    let qmv_ideals_set: HashSet<String> = yumeko_baskets
        .as_ref()
        .map(|b| b.ideals_symbols.iter().cloned().collect())
        .unwrap_or_default();

    let built = Arc::new(CachedScreenerAuxMaps {
        as_of_key,
        replay_cutoff_ms,
        data_sig: data_sig.clone(),
        created_at: Instant::now(),
        local_funda_map,
        raw_unadj_map,
        symbol_taxonomy_map,
        pit_bctc_map,
        pit_enriched_map,
        vni_candles,
        yumeko_qmv_map,
        yumeko_div_map,
        yumeko_baskets,
        qmv_portfolio_set,
        qmv_screener_set,
        qmv_ideals_set,
        standalone_safety_map,
    });
    if let Ok(mut guard) = cache_lock.write() {
        guard.aux_maps = Some(Arc::clone(&built));
    }
    built
}

struct UniverseSymbolSeriesItem {
    sym_key: SymbolKey,
    description: String,
    candles: Vec<Candle>,
    unadj_candles: Vec<Candle>,
    splits_sourced: Vec<SourcedDailyBar>,
    unadj_sourced: Vec<SourcedDailyBar>,
    eff_sg: QmvSectorGroup,
    eff_sector: QmvSector,
    eff_mt: QmvMoneyTier,
}

struct ScreenerMacroScanContext<'a> {
    vni_candles_opt: Option<&'a [Candle]>,
    macro_ceiling: sumi_core::scanner::MarketExposureCeiling,
    vni_uptrend: Option<bool>,
    bbs20_pct: f64,
    index_breadth_divergence: bool,
    pit_universe_populated: bool,
    u4_promoted_map: &'a HashMap<String, bool>,
}

/// Evaluates a bounded slice of `<= 128` symbols into compact scalar `CachedSymbolScanEntry` DTOs
/// (`0` `Vec<Candle>` or `SumiV4SignatureBarPoint` retained per symbol, capped to `<= 4` parallel
/// worker threads so `PrecomputedCatalogMatrix` thread-local scratch stays `< 10 MB` — `[P0-PERF-01]`).
fn scan_symbol_slice_to_entries(
    batch_items: &[UniverseSymbolSeriesItem],
    aux: Option<&CachedScreenerAuxMaps>,
    blind_masked: bool,
    replay_cutoff_ms: Option<i64>,
    mctx: &ScreenerMacroScanContext<'_>,
) -> Vec<CachedSymbolScanEntry> {
    if batch_items.is_empty() {
        return Vec::new();
    }
    let num_workers = std::thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(4)
        .min(4)
        .min(batch_items.len().max(1));
    let worker_slice_len = batch_items.len().div_ceil(num_workers).max(1);
    let profile = ConfluenceWeightProfile::Balanced;
    let vni_candles_opt = mctx.vni_candles_opt;
    let macro_ceiling = mctx.macro_ceiling;
    let vni_uptrend = mctx.vni_uptrend;
    let bbs20_pct = mctx.bbs20_pct;
    let index_breadth_divergence = mctx.index_breadth_divergence;
    let pit_universe_populated = mctx.pit_universe_populated;
    let u4_promoted_ref = mctx.u4_promoted_map;

    std::thread::scope(|s| {
        let mut handles = Vec::new();
        for chunk in batch_items.chunks(worker_slice_len) {
            handles.push(s.spawn(move || {
                let mut local = Vec::with_capacity(chunk.len());
                for item in chunk {
                    let sym_key = &item.sym_key;
                    let description = &item.description;
                    let candles = &item.candles;
                    let unadj_candles = &item.unadj_candles;
                    let eff_sg = &item.eff_sg;
                    let eff_sector = &item.eff_sector;
                    let eff_mt = &item.eff_mt;
                    let last_idx = candles.len() - 1;
                    let ticker_str = sym_key.ticker();
                    let sym_up = sym_key.symbol.to_ascii_uppercase();

                    let Some(scan_row) = evaluate_symbol_scan(
                        &ticker_str,
                        &sym_key.symbol,
                        &sym_key.exchange,
                        Timeframe::D1,
                        candles,
                        None,
                        5,
                    ) else {
                        continue;
                    };

                    let weekly_candles = resample_daily_to_weekly(candles);
                    let weekly_reg = if weekly_candles.len() >= 26 {
                        evaluate_symbol_scan(
                            &ticker_str,
                            &sym_key.symbol,
                            &sym_key.exchange,
                            Timeframe::W1,
                            &weekly_candles,
                            None,
                            5,
                        )
                        .map_or(MarketRegime::Neutral, |r| r.regime)
                    } else {
                        MarketRegime::Neutral
                    };

                    let bo_cung = detect_bo_cung_manipulation(candles);
                    let safety_opt = (!blind_masked)
                        .then(|| aux.and_then(|a| a.standalone_safety_map.get(&sym_up)))
                        .flatten();
                    let l_funda = (!blind_masked && replay_cutoff_ms.is_none())
                        .then(|| aux.and_then(|a| a.local_funda_map.get(&sym_up)))
                        .flatten();
                    let y_qmv = aux.and_then(|a| a.yumeko_qmv_map.get(&sym_up));
                    let raw_unadj_px = aux.and_then(|a| a.raw_unadj_map.get(&sym_up).copied());

                    let eval_ts_ms = replay_cutoff_ms
                        .unwrap_or_else(|| scan_row.last_timestamp.saturating_mul(1_000));
                    let pit_val = if blind_masked {
                        None
                    } else {
                        aux.and_then(|a| a.pit_enriched_map.get(&sym_up))
                            .and_then(|rows| {
                                compute_pit_split_adjusted_live_valuation(
                                    rows,
                                    &item.splits_sourced,
                                    &item.unadj_sourced,
                                    eval_ts_ms,
                                )
                            })
                    };

                    let pe = pit_val
                        .as_ref()
                        .and_then(|v| v.pe)
                        .or_else(|| l_funda.and_then(|f| f.pe_ttm))
                        .filter(|v| v.is_finite() && *v > 0.0);
                    let pb = pit_val
                        .as_ref()
                        .and_then(|v| v.pb)
                        .or_else(|| l_funda.and_then(|f| f.pb))
                        .filter(|v| v.is_finite() && *v > 0.0);
                    let roe = pit_val
                        .as_ref()
                        .and_then(|v| v.roe_pct)
                        .or_else(|| l_funda.and_then(|f| f.roe))
                        .filter(|v| v.is_finite());
                    let market_cap_bn = pit_val
                        .as_ref()
                        .and_then(|v| v.market_cap_bn)
                        .or_else(|| {
                            l_funda
                                .and_then(|f| f.market_cap_basic)
                                .filter(|v| v.is_finite() && *v > 0.0)
                                .map(|v| v / 1_000_000_000.0)
                        });
                    let minority_leakage_pct =
                        pit_val.as_ref().and_then(|v| v.minority_leakage_pct);
                    let valuation_anomaly_flag =
                        pit_val.as_ref().is_some_and(|v| v.valuation_anomaly_flag);

                    let p_tier =
                        QmvPriceTier::from_close_price(raw_unadj_px.unwrap_or(scan_row.last_close));
                    let (median_vol_20, median_vol_5, active_sessions_20) = if last_idx >= 19 {
                        let win20 = &candles[last_idx + 1 - 20..=last_idx];
                        let mut vols20 = [0.0_f64; 20];
                        let mut active_cnt = 0usize;
                        for (i, b) in win20.iter().enumerate() {
                            let v = if b.volume.is_finite() {
                                b.volume.max(0.0)
                            } else {
                                0.0
                            };
                            vols20[i] = v;
                            if v >= 5_000.0 {
                                active_cnt += 1;
                            }
                        }
                        let mut vols5 =
                            [vols20[15], vols20[16], vols20[17], vols20[18], vols20[19]];
                        vols20.sort_by(f64::total_cmp);
                        vols5.sort_by(f64::total_cmp);
                        (
                            Some((vols20[9] + vols20[10]) * 0.5),
                            Some(vols5[2]),
                            active_cnt,
                        )
                    } else {
                        (None, None, 0usize)
                    };
                    let last_bar_vol = if candles[last_idx].volume.is_finite() {
                        candles[last_idx].volume.max(0.0)
                    } else {
                        0.0
                    };
                    let tradable_liq_ok = blind_masked
                        || (median_vol_20.is_some_and(|v| v >= 50_000.0)
                            && active_sessions_20 >= 15
                            && median_vol_5.is_some_and(|v| v >= 10_000.0)
                            && last_bar_vol >= 5_000.0);
                    let avg_vol_20: Option<f64> = median_vol_20;

                    let matrix = PrecomputedCatalogMatrix::compute(candles);
                    let health_score = matrix
                        .health_score_at(last_idx, profile)
                        .ok()
                        .filter(|v| v.is_finite());
                    let (bullish_signals, bearish_signals) = matrix.counts_at(last_idx, profile);
                    let matrix_regime_label = matrix.regime_at(last_idx).full_label().to_owned();
                    let mut catalog_points: Box<[CompactCatalogPoint]> = (0..SIGNAL_CATALOG.len())
                        .map(|c_idx| {
                            if let Some(p) = matrix.point_at_with_profile(c_idx, last_idx, profile)
                            {
                                CompactCatalogPoint {
                                    float_value: p.float_value.unwrap_or(f64::NAN),
                                    valid: p.quality.is_valid(),
                                    bool_value: p.bool_value,
                                    direction: p.direction,
                                }
                            } else {
                                CompactCatalogPoint::invalid()
                            }
                        })
                        .collect();
                    drop(matrix);

                    let prof = lookup_qmv_profile(&sym_key.symbol);
                    let pbb = sumi_core::scanner::compute_proxy_bb_series(candles);
                    let qmv_flow_z50_t05 = pbb.z50_at(last_idx, BBHorizon::T05);
                    let qmv_flow_z50_t20 = pbb.z50_at(last_idx, BBHorizon::T20);
                    let venue_lim = match sym_key.exchange.as_str() {
                        "UPCOM" => 0.15,
                        "HNX" => 0.10,
                        _ => 0.07,
                    };
                    let (mut bb_v2, _) = compute_qmv_blackbox_v2_for_symbol(
                        (!blind_masked).then_some(sym_key.symbol.as_str()),
                        candles,
                        venue_lim,
                    );
                    if let (Some(real_q), Some(last_bar)) = (y_qmv, bb_v2.bars.get_mut(last_idx))
                        && real_q.fresh_within_5_sessions
                    {
                        override_blackbox_bar_with_qmv_real(
                            last_bar,
                            real_q.tmc,
                            None,
                            None,
                            real_q.dspi,
                            None,
                            real_q.trading_score,
                            real_q.money_in_today,
                            real_q.reversal_up_t_plus,
                        );
                    }
                    let last_bb_v2 = bb_v2.bars.get(last_idx);
                    let star_rating = last_bb_v2.map_or(0, |b| b.stars);
                    let star_momentum = last_bb_v2
                        .map_or("Ổn định", |b| b.star_momentum.label_vi())
                        .to_owned();

                    let medio_series = compute_pa_medio_structure(candles);
                    let medio_last = medio_series.last().copied();
                    let pa_medio_trend = match medio_last.map(|m| m.trend) {
                        Some(MedioTrendState::Uptrend) => "UP".to_owned(),
                        Some(MedioTrendState::Downtrend) => "DN".to_owned(),
                        _ => "NEU".to_owned(),
                    };
                    let nukida_last = compute_pa_nukida_123bo(candles).last().copied();
                    let pa_nukida_signal = nukida_last.and_then(|np| {
                        np.active_123bo.map(|bo| {
                            if bo.direction == NukidaDirection::Long {
                                "123BO_LONG".to_owned()
                            } else {
                                "123BO_SHORT".to_owned()
                            }
                        })
                    });

                    let (
                        safety_passed,
                        safety_summary,
                        beneish_m_score,
                        beneish_manipulator_risk,
                        dechow_f_score,
                        altman_z_double_prime,
                        forensic_tier,
                    ) = if let Some(sf) = safety_opt {
                        let eff_tier = if sf.forensic_tier == "insufficient_data"
                            && minority_leakage_pct.is_some_and(|l| l >= 30.0)
                        {
                            "watch".to_owned()
                        } else {
                            sf.forensic_tier.clone()
                        };
                        let sum = if !sf.anti_delisting.passed {
                            sf.anti_delisting
                                .failed_reasons
                                .first()
                                .cloned()
                                .unwrap_or_else(|| "Vi phạm Không được chết".to_owned())
                        } else if sf.beneish.zone == BeneishZone::ManipulationRisk {
                            "Cảnh báo M-Score > -1.78".to_owned()
                        } else if eff_tier == "severe" || eff_tier == "watch" {
                            "Theo dõi Pháp y BCTC".to_owned()
                        } else if eff_tier == "insufficient_data" {
                            "Chưa đủ BCTC 3 bảng".to_owned()
                        } else {
                            "Đạt chuẩn an toàn".to_owned()
                        };
                        (
                            Some(sf.anti_delisting.passed),
                            Some(sum),
                            sf.beneish.m_score,
                            sf.beneish.zone == BeneishZone::ManipulationRisk,
                            sf.dechow_f_score,
                            sf.altman_z_double_prime,
                            Some(eff_tier),
                        )
                    } else {
                        let fallback_tier = (!blind_masked).then(|| {
                            if sumi_core::scanner::is_forensic_exempt_financial_icb(
                                None,
                                None,
                                Some(*eff_sector),
                                &sym_up,
                            ) {
                                "exempt_financial".to_owned()
                            } else if minority_leakage_pct.is_some_and(|l| l >= 30.0) {
                                "watch".to_owned()
                            } else {
                                "insufficient_data".to_owned()
                            }
                        });
                        let fallback_summary = fallback_tier.as_deref().map(|t| match t {
                            "exempt_financial" => "Đạt chuẩn an toàn".to_owned(),
                            "watch" => "Theo dõi Pháp y BCTC".to_owned(),
                            _ => "Chưa đủ BCTC 3 bảng".to_owned(),
                        });
                        (
                            None,
                            fallback_summary,
                            None,
                            false,
                            None,
                            None,
                            fallback_tier,
                        )
                    };

                    let mtf_w_d = is_bullish_or_pullback_regime(weekly_reg)
                        && is_bullish_or_pullback_regime(scan_row.regime);

                    // Chặng 3B Single-Brain `CAND_K` Gates: Causal PIT BCTC (`U6`) & RS / Anti-Chase (`U3`)
                    let (
                        pit_quarter_label,
                        pit_eps_yoy_pct,
                        pit_roe_pct,
                        pit_dilution_pct,
                        u6_quality_passed,
                        u6_veto_reason_vi,
                    ) = if blind_masked {
                        (None, None, None, None, true, None)
                    } else {
                        let pit_slice = aux
                            .and_then(|a| a.pit_bctc_map.get(&sym_up))
                            .map(Vec::as_slice)
                            .unwrap_or(&[]);
                        let listed_span_sec = candles
                            .first()
                            .zip(candles.last())
                            .map(|(f, l)| l.timestamp.saturating_sub(f.timestamp));
                        let u6 = evaluate_live_u6_pit_bctc_gate_with_context(
                            pit_slice,
                            scan_row.last_timestamp,
                            *eff_mt,
                            *eff_sg,
                            pit_universe_populated,
                            listed_span_sec,
                        );
                        (
                            u6.quarter_label,
                            u6.eps_yoy_pct,
                            u6.roe_pct,
                            u6.dilution_pct,
                            u6.u6_passed,
                            u6.u6_veto_reason_vi,
                        )
                    };
                    let eff_roe = roe.or(pit_roe_pct);
                    let cyc_series = compute_qmv_smart_money_cycle(candles);
                    let cyc_node = cyc_series
                        .last()
                        .map_or(QmvCycleNode::Node1BreakoutStageD, |c| c.node);
                    let u3_ev = evaluate_live_u3_technical_gate_with_u7(
                        candles,
                        vni_candles_opt,
                        *eff_mt,
                        (!blind_masked).then_some(macro_ceiling),
                        vni_uptrend,
                        (!blind_masked).then_some(bbs20_pct),
                        (!blind_masked).then_some(index_breadth_divergence),
                        cyc_node,
                        star_rating,
                    );
                    let is_u4_promoted_dt2 =
                        !blind_masked && u4_promoted_ref.get(&sym_up).copied().unwrap_or(false);

                    // Sumi v4.0 Native BB v4.1 (`1D splits + 1D unadjusted + VNINDEX RS20`)
                    let unadj_opt = (!blind_masked && !unadj_candles.is_empty())
                        .then_some(unadj_candles.as_slice());
                    let native_bb_series = compute_sumi_native_bb_v41_with_benchmark(
                        candles,
                        unadj_opt,
                        (!blind_masked).then_some(vni_candles_opt).flatten(),
                        NATIVE_BB_V41_ALPHA_DEMAND,
                    );
                    let last_nbb = native_bb_series
                        .bars
                        .get(last_idx)
                        .copied()
                        .unwrap_or_default();
                    let sma50_val_opt = (candles.len() >= 50).then(|| {
                        candles[candles.len() - 50..]
                            .iter()
                            .map(|c| c.close)
                            .sum::<f64>()
                            / 50.0
                    });
                    let sma50_ok_v4 =
                        sma50_val_opt.is_some_and(|m50| candles[last_idx].close >= m50 * 0.995);
                    let bull_cycle_v4 = matches!(
                        cyc_node,
                        QmvCycleNode::Node0Accumulation
                            | QmvCycleNode::Node1BreakoutStageD
                            | QmvCycleNode::Node2Reaccum
                            | QmvCycleNode::Node3MarkupAcceleration
                    );
                    let tier1_flow_gate_pass = tradable_liq_ok
                        && !bo_cung.is_bo_cung
                        && sma50_ok_v4
                        && bull_cycle_v4
                        && last_nbb.passes_tier1_flow_gate();

                    let qmv_vpa_series = compute_qmv_merged_vpa(candles, venue_lim);
                    let qmv_zone_series = compute_qmv_zone_3touch(candles);
                    let reg_div_series = compute_qmv_regime_ribbon_div(candles);
                    let atr14_series = sumi_core::indicators::compute_atr(candles, 14);
                    let sig_plane = if blind_masked {
                        sumi_core::indicators::SumiV4PricePlane::Blind100
                    } else {
                        sumi_core::indicators::SumiV4PricePlane::SplitsVnd
                    };
                    let mut real_ov_map = HashMap::new();
                    if let Some(yq) = y_qmv
                        && yq.fresh_within_5_sessions
                        && yq.tmc.is_some()
                    {
                        real_ov_map.insert(
                            sumi_core::indicators::utc_civil_day_any_ts(
                                candles[last_idx].timestamp,
                            ),
                            sumi_core::indicators::QmvRealDayOverride {
                                tmc: yq.tmc,
                                tma20: None,
                                tma50: None,
                                dspi: yq.dspi,
                                mpicp_all: None,
                            },
                        );
                    }
                    let last_sig =
                        sumi_core::indicators::compute_sumi_v4_signature_last_bar_from_precomputed(
                            (!blind_masked).then_some(sym_key.symbol.as_str()),
                            candles,
                            unadj_opt,
                            (!blind_masked).then_some(vni_candles_opt).flatten(),
                            sig_plane,
                            &medio_series,
                            &qmv_zone_series,
                            &qmv_vpa_series,
                            &cyc_series,
                            &reg_div_series,
                            &atr14_series,
                            Some(&native_bb_series),
                            Some(bo_cung.is_bo_cung),
                            (!real_ov_map.is_empty()).then_some(&real_ov_map),
                        );
                    if let Some(ref sig) = last_sig {
                        for (c_idx, entry) in SIGNAL_CATALOG.iter().enumerate() {
                            if !entry.id.starts_with("sumi_v4.") {
                                continue;
                            }
                            if candles.len() < entry.warmup_bars {
                                catalog_points[c_idx] = CompactCatalogPoint::invalid();
                                continue;
                            }
                            let (fired, fv, dir) = match entry.id {
                                "sumi_v4.tier1_flow_gate" => (
                                    tradable_liq_ok && sig.tier1_overall_pass,
                                    if tradable_liq_ok {
                                        sig.priority_score
                                    } else {
                                        0.0
                                    },
                                    SignalDirection::Bullish,
                                ),
                                "sumi_v4.native_bb_supply_dryup" => (
                                    tradable_liq_ok && sig.supply_dryup_bull,
                                    sig.em_03,
                                    SignalDirection::Bullish,
                                ),
                                "sumi_v4.native_bb_stealth_accum" => (
                                    tradable_liq_ok && sig.stealth_accumulation,
                                    if tradable_liq_ok {
                                        sig.priority_score
                                    } else {
                                        0.0
                                    },
                                    SignalDirection::Bullish,
                                ),
                                "sumi_v4.m2_breakout_2_3_lvn" => (
                                    tradable_liq_ok
                                        && sig.buy_signal
                                            == sumi_core::indicators::SumiV4BuySignalKind::TriggerM2BreakoutLvn,
                                    sig.causal_rr_to_hvn.unwrap_or(if tradable_liq_ok {
                                        sig.priority_score
                                    } else {
                                        0.0
                                    }),
                                    SignalDirection::Bullish,
                                ),
                                "sumi_v4.m3_flipzone_retest_2a2" => (
                                    tradable_liq_ok
                                        && sig.buy_signal
                                            == sumi_core::indicators::SumiV4BuySignalKind::TriggerM3FlipRetest,
                                    sig.flip_zone_price.unwrap_or(sig.recommended_entry),
                                    SignalDirection::Bullish,
                                ),
                                _ => (
                                    sig.retail_fomo_veto,
                                    sig.mpicp_v4,
                                    SignalDirection::Bearish,
                                ),
                            };
                            catalog_points[c_idx] = CompactCatalogPoint {
                                float_value: fv,
                                valid: true,
                                bool_value: Some(fired),
                                direction: fired.then_some(dir),
                            };
                        }
                    }
                    let v4_flipzone_dryup_ready = tradable_liq_ok
                        && last_sig
                            .as_ref()
                            .is_some_and(|s| s.buy_signal.is_actionable_entry());
                    let v4_exit_warning_ready = last_sig.as_ref().is_some_and(|s| {
                        s.exit_signal != sumi_core::indicators::SumiV4ExitSignalKind::None
                    }) || (last_nbb.bb_status
                        == QmvBbStatus::TienBaoHoa
                        && last_nbb.em_03 < 0.0);
                    let v4_buy_signal_kind = if tradable_liq_ok {
                        last_sig
                            .as_ref()
                            .map_or("none", |s| s.buy_signal.screener_code())
                            .to_owned()
                    } else {
                        "none".to_owned()
                    };
                    let v4_causal_rr = last_sig.as_ref().and_then(|s| s.causal_rr_to_hvn);

                    let base_row = ScreenerRowDto {
                        ticker: ticker_str,
                        exchange: sym_key.exchange.clone(),
                        symbol: sym_key.symbol.clone(),
                        description: description.clone(),
                        last_close: scan_row.last_close,
                        change_pct: scan_row.change_pct,
                        last_volume: scan_row.last_volume,
                        avg_vol_20,
                        rvol_20: scan_row.rvol_20,
                        rsi_14: scan_row.rsi_14,
                        macd_hist: scan_row.macd_hist,
                        atr_pct: scan_row.atr_pct,
                        regime: scan_row.regime.full_label().to_owned(),
                        regime_short: scan_row.regime.short_label().to_owned(),
                        health_score,
                        bullish_signals,
                        bearish_signals,
                        matched_signals: Vec::new(),
                        selected_signal_value: None,
                        last_timestamp_ms: scan_row.last_timestamp.saturating_mul(1_000),
                        qmv_sector_group: eff_sg.code().to_owned(),
                        qmv_sector: eff_sector.code().to_owned(),
                        qmv_sector_label: if blind_masked {
                            "Ẩn ngành (Luyện mù)".to_owned()
                        } else {
                            eff_sector.label_vi().to_owned()
                        },
                        money_tier: eff_mt.code().to_owned(),
                        in_qmv30: !blind_masked && prof.is_some_and(|p| p.in_qmv30),
                        in_qmv60: !blind_masked && prof.is_some_and(|p| p.in_qmv60),
                        price_tier: p_tier.code().to_owned(),
                        qmv_flow_z50_t05,
                        qmv_flow_z50_t20,
                        weekly_regime: weekly_reg.full_label().to_owned(),
                        weekly_regime_short: weekly_reg.short_label().to_owned(),
                        hourly_timing: None,
                        mtf_aligned: mtf_w_d,
                        pe,
                        pb,
                        roe: eff_roe,
                        market_cap_bn,
                        qmv_real_tmc: y_qmv.and_then(|q| q.tmc),
                        qmv_real_dspi: y_qmv.and_then(|q| q.dspi),
                        qmv_real_money_in_today: y_qmv.is_some_and(|q| q.money_in_today),
                        qmv_real_provenance: y_qmv.is_some(),
                        star_rating,
                        star_momentum,
                        is_bo_cung: bo_cung.is_bo_cung,
                        bo_cung_score: bo_cung.score_0_100,
                        raw_unadjusted_close: raw_unadj_px,
                        is_penny_under_10k_raw: p_tier == QmvPriceTier::PennyUnder10k,
                        safety_passed,
                        safety_summary,
                        beneish_m_score,
                        beneish_manipulator_risk,
                        pa_medio_trend,
                        pa_nukida_signal,
                        pit_quarter_label,
                        pit_eps_yoy_pct,
                        pit_roe_pct,
                        pit_dilution_pct,
                        u6_quality_passed,
                        u6_veto_reason_vi,
                        rs20_pct: u3_ev.rs20_vs_vnindex_pct,
                        rs60_pct: u3_ev.rs60_vs_vnindex_pct,
                        ext_sma50_pct: u3_ev.ext_sma50_pct,
                        u3_gate_passed: u3_ev.u3_passed,
                        u3_veto_reason_vi: u3_ev.u3_veto_reason_vi,
                        is_u4_promoted_dt2,
                        native_bb_status: last_nbb.bb_status.code().to_owned(),
                        native_bb_em03: last_nbb.em_03,
                        native_bb_priority_score: if tradable_liq_ok {
                            last_nbb.tie_breaker_priority_score
                        } else {
                            0.0
                        },
                        native_bb_supply_dryup: tradable_liq_ok && last_nbb.supply_dryup_bull,
                        native_bb_stealth_accum: tradable_liq_ok && last_nbb.stealth_accumulation,
                        native_bb_fomo_veto: last_nbb.retail_fomo_veto,
                        tier1_flow_gate_pass,
                        v4_buy_signal_kind,
                        v4_causal_rr,
                        minority_leakage_pct,
                        valuation_anomaly_flag,
                        dechow_f_score,
                        altman_z_double_prime,
                        forensic_tier,
                        in_qmv_portfolio: !blind_masked
                            && aux.is_some_and(|a| a.qmv_portfolio_set.contains(&sym_up)),
                        in_qmv_screener: !blind_masked
                            && aux.is_some_and(|a| a.qmv_screener_set.contains(&sym_up)),
                        in_qmv_ideals: !blind_masked
                            && aux.is_some_and(|a| a.qmv_ideals_set.contains(&sym_up)),
                        qmv_real_content_date: (!blind_masked)
                            .then(|| y_qmv.map(|q| q.content_date.clone()))
                            .flatten(),
                        qmv_real_staleness_sessions: (!blind_masked)
                            .then(|| y_qmv.map(|q| q.staleness_sessions))
                            .flatten(),
                        qmv_real_fresh_5d: !blind_masked
                            && y_qmv.is_some_and(|q| q.fresh_within_5_sessions),
                    };

                    let mut search_haystack_norm = sumi_data::normalize_vi_search_ascii(&format!(
                        "{} {} {} {} {}",
                        sym_key.symbol,
                        base_row.ticker,
                        description,
                        eff_sector.code(),
                        base_row.qmv_sector_label,
                    ));
                    search_haystack_norm.shrink_to_fit();

                    local.push(CachedSymbolScanEntry {
                        sym_key: sym_key.clone(),
                        search_haystack_norm,
                        eff_sg: *eff_sg,
                        eff_sector: *eff_sector,
                        eff_mt: *eff_mt,
                        p_tier,
                        d1_regime: scan_row.regime,
                        w1_regime: weekly_reg,
                        matrix_regime_label,
                        catalog_points,
                        v4_flipzone_dryup_ready,
                        v4_exit_warning_ready,
                        qmv_real_reversal_t_plus: !blind_masked
                            && y_qmv.is_some_and(|q| q.reversal_up_t_plus),
                        base_row,
                    });
                }
                sumi_data::release_unused_allocator_pages();
                local
            }));
        }
        let mut all = Vec::with_capacity(batch_items.len());
        for h in handles {
            if let Ok(part) = h.join() {
                all.extend(part);
            }
        }
        all
    })
}

/// Chunked `128`-symbol universe snapshot builder (`[P0-PERF-01]`):
/// 1. Pass 1 resolves global `DT1/DT2/DT3` PIT tiers (reusing `PitUniverseTierCache::global()` in `< 0.05 ms` warm)
///    and Top-Down `9-Ball` radar over a single unlabeled `Splits` pass (`~18 MB`, dropped immediately!).
/// 2. Pass 2 scans `candidates` in **chunks of `128` symbols (`SCREENER_SYMBOL_CHUNK_SIZE = 128`)**, loading
///    `Splits + Unadjusted` bars only for those `128` symbols (`~3.8 MB`), extracting compact scalar
///    `CachedSymbolScanEntry` DTOs, and freeing each `128`-symbol chunk before advancing to the next.
fn build_universe_snapshot_chunked_from_store(
    store: &SqliteMarketStore,
    candidates: Vec<(SymbolKey, String)>,
    aux: Option<&CachedScreenerAuxMaps>,
    blind_masked: bool,
    data_sig: ScreenerDataSignature,
    analog_epoch: u64,
    replay_cutoff_ms: Option<i64>,
) -> CachedUniverseSnapshot {
    let cutoff_sec_opt = replay_cutoff_ms.map(|ms| ms.div_euclid(1_000));
    let vni_candles_opt = aux
        .map(|a| a.vni_candles.as_slice())
        .filter(|cs| !cs.is_empty());

    let cached_live_tiers = if blind_masked {
        None
    } else {
        sumi_data::PitUniverseTierCache::global().resolve_live_tiers_at(store, cutoff_sec_opt)
    };

    struct Pass1RadarItem {
        sym_key: SymbolKey,
        description: String,
        eff_sg: QmvSectorGroup,
        eff_sector: QmvSector,
        eff_mt: QmvMoneyTier,
        raw_px: Option<f64>,
        candles: Vec<Candle>,
    }

    let capped_candidates: Vec<(SymbolKey, String)> = candidates.into_iter().take(2_500).collect();
    let mut pass1_items: Vec<Pass1RadarItem> = Vec::with_capacity(capped_candidates.len());
    let mut u4_promoted_map: HashMap<String, bool> = HashMap::new();

    // Pass 1: Load ONLY `Splits` (`<= 220` unlabeled bars) in `128`-symbol chunks (`~18 MB` total, 0 `Unadjusted` / `SourcedDailyBar`)
    for cand_chunk in capped_candidates.chunks(SCREENER_SYMBOL_CHUNK_SIZE) {
        let keys_only: Vec<SymbolKey> = cand_chunk.iter().map(|(k, _)| k.clone()).collect();
        let mut splits_chunk = store
            .load_d1_bars_for_keys_chunk(&keys_only, Adjustment::Splits, replay_cutoff_ms, 220)
            .unwrap_or_default();
        for (sym_key, description) in cand_chunk {
            let tk = sym_key.ticker();
            let Some(raw_bars) = splits_chunk.remove(&tk) else {
                continue;
            };
            if raw_bars.len() < 55 {
                continue;
            }
            let candles: Vec<Candle> = raw_bars
                .iter()
                .map(sumi_data::OhlcvBar::to_core_candle_unlabeled)
                .collect();
            drop(raw_bars);
            let sym_up = sym_key.symbol.to_ascii_uppercase();
            let prof_opt = lookup_qmv_profile(&sym_up);
            let div_opt = aux.and_then(|a| a.yumeko_div_map.get(&sym_up));
            let (eff_sg, eff_sector) = resolve_screener_symbol_taxonomy(
                &sym_up,
                prof_opt,
                aux.and_then(|a| a.symbol_taxonomy_map.get(&sym_up)),
                div_opt,
            );
            let raw_px = aux.and_then(|a| {
                a.raw_unadj_map
                    .get(&tk)
                    .or_else(|| a.raw_unadj_map.get(&sym_up))
                    .copied()
            });
            let mut eff_mt = if let Some(ref lt) = cached_live_tiers
                && let Some(&(dyn_mt, promoted)) = lt.get(&sym_up)
            {
                if promoted {
                    u4_promoted_map.insert(sym_up.clone(), true);
                }
                dyn_mt
            } else {
                prof_opt
                    .map(|p| p.money_tier)
                    .or_else(|| div_opt.and_then(|d| QmvMoneyTier::parse_str(&d.money_tier_code)))
                    .unwrap_or(QmvMoneyTier::Dt3)
            };
            let px_chk = raw_px
                .or_else(|| candles.last().map(|c| c.close))
                .unwrap_or(0.0);
            if px_chk > 0.0
                && px_chk < 10_000.0
                && matches!(eff_mt, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2)
            {
                eff_mt = QmvMoneyTier::Dt3;
            }
            pass1_items.push(Pass1RadarItem {
                sym_key: sym_key.clone(),
                description: description.clone(),
                eff_sg,
                eff_sector,
                eff_mt,
                raw_px,
                candles,
            });
        }
    }

    // Fallback dynamic PIT ranking only if `PitUniverseTierCache` returned `None` (e.g. non-VN universe)
    if !blind_masked && cached_live_tiers.is_none() && pass1_items.len() >= 100 {
        let single_raw_anchors: Vec<Option<[Candle; 1]>> = pass1_items
            .iter()
            .map(|it| match (it.raw_px, it.candles.last()) {
                (Some(rpx), Some(last_c)) if rpx > 0.0 => Some([Candle {
                    timestamp: last_c.timestamp,
                    date_label: String::new(),
                    open: rpx,
                    high: rpx,
                    low: rpx,
                    close: rpx,
                    volume: last_c.volume,
                }]),
                _ => None,
            })
            .collect();
        let pit_feeds: Vec<PitUniverseFeedInput<'_>> = pass1_items
            .iter()
            .zip(single_raw_anchors.iter())
            .map(|(it, ra)| PitUniverseFeedInput {
                symbol: it.sym_key.symbol.as_str(),
                adjusted_candles: it.candles.as_slice(),
                raw_unadjusted_candles: ra.as_ref().map(|arr| &arr[..]),
            })
            .collect();
        let dyn_tiers = resolve_live_pit_dt1_dt2_tiers(&pit_feeds, cutoff_sec_opt);
        for it in &mut pass1_items {
            let sym_up = it.sym_key.symbol.to_ascii_uppercase();
            if let Some(&(dyn_mt, promoted)) = dyn_tiers.get(&sym_up) {
                it.eff_mt = dyn_mt;
                if promoted {
                    u4_promoted_map.insert(sym_up, true);
                }
            }
            if let Some(rpx) = it.raw_px
                && rpx > 0.0
                && rpx < 10_000.0
                && matches!(it.eff_mt, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2)
            {
                it.eff_mt = QmvMoneyTier::Dt3;
            }
        }
    }

    let mut pit_dt12_total = 0usize;
    let mut pit_dt12_above_sma50 = 0usize;
    for it in &pass1_items {
        let cs = &it.candles;
        if matches!(it.eff_mt, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2) && cs.len() >= 50 {
            pit_dt12_total += 1;
            let m50 = cs[cs.len() - 50..].iter().map(|c| c.close).sum::<f64>() / 50.0;
            if cs[cs.len() - 1].close >= m50 {
                pit_dt12_above_sma50 += 1;
            }
        }
    }

    let total_universe_len = pass1_items.len();
    let (market_breadth_bb, nine_ball_rotation) = {
        let radar_feeds: Vec<QmvUniverseSymbolFeed<'_>> = pass1_items
            .iter()
            .map(|it| QmvUniverseSymbolFeed {
                symbol: it.sym_key.symbol.as_str(),
                sector_group: it.eff_sg,
                money_tier: it.eff_mt,
                candles: it.candles.as_slice(),
                raw_unadjusted_close: it.raw_px,
            })
            .collect();
        compute_qmv_topdown_radar_with_vnindex(&radar_feeds, vni_candles_opt, cutoff_sec_opt)
    };

    // Strip all Pass-1 `Vec<Candle>` BEFORE starting Pass-2 `128`-symbol chunked scan!
    let eligible_metas: Vec<(SymbolKey, String, QmvSectorGroup, QmvSector, QmvMoneyTier)> =
        pass1_items
            .into_iter()
            .map(|it| {
                (
                    it.sym_key,
                    it.description,
                    it.eff_sg,
                    it.eff_sector,
                    it.eff_mt,
                )
            })
            .collect();
    store.shrink_sqlite_memory();
    sumi_data::release_unused_allocator_pages();

    let pit_breadth_above_sma50_pct = if pit_dt12_total > 0 {
        Some((pit_dt12_above_sma50 as f64 / pit_dt12_total as f64) * 100.0)
    } else {
        Some(market_breadth_bb.bbs50_pct)
    };
    let gearbox_snap = sumi_core::indicators::compute_causal_market_slot_gearbox(
        vni_candles_opt,
        pit_breadth_above_sma50_pct,
    );
    let recommended_max_slots = usize::from(gearbox_snap.max_slots);
    let vnindex_rv20_pct = gearbox_snap.vnindex_rv20_pct;
    let slot_gear_reason_vi =
        sumi_core::indicators::format_market_slot_gearbox_reason_vi(&gearbox_snap);
    let tactical_phase = (!blind_masked).then(|| {
        sumi_core::scanner::classify_market_tactical_phase(
            gearbox_snap,
            &market_breadth_bb,
            &nine_ball_rotation,
        )
    });
    let mctx = ScreenerMacroScanContext {
        vni_candles_opt,
        macro_ceiling: market_breadth_bb.exposure_ceiling,
        vni_uptrend: market_breadth_bb.vnindex_uptrend,
        bbs20_pct: market_breadth_bb.bbs20_pct,
        index_breadth_divergence: market_breadth_bb.index_breadth_divergence,
        pit_universe_populated: aux.is_some_and(|a| a.pit_bctc_map.len() >= 50),
        u4_promoted_map: &u4_promoted_map,
    };

    // Pass 2: Process in strict `128`-symbol chunks (`chunk_size = 128`), freeing `Splits + Unadjusted`
    // bars of each `128`-symbol batch immediately before loading the next batch (`[P0-PERF-01]`).
    let mut entries: Vec<CachedSymbolScanEntry> = Vec::with_capacity(eligible_metas.len());
    for meta_chunk in eligible_metas.chunks(SCREENER_SYMBOL_CHUNK_SIZE) {
        let chunk_keys: Vec<SymbolKey> = meta_chunk.iter().map(|(k, ..)| k.clone()).collect();
        let mut splits_map = store
            .load_d1_bars_with_source_for_keys_chunk(
                &chunk_keys,
                Adjustment::Splits,
                replay_cutoff_ms,
                260,
            )
            .unwrap_or_default();
        let mut unadj_map = store
            .load_d1_bars_for_keys_chunk(&chunk_keys, Adjustment::Unadjusted, replay_cutoff_ms, 260)
            .unwrap_or_default();

        let mut chunk_series: Vec<UniverseSymbolSeriesItem> = Vec::with_capacity(meta_chunk.len());
        for (sym_key, desc, eff_sg, eff_sector, eff_mt) in meta_chunk {
            let tk = sym_key.ticker();
            let Some(sp_rows) = splits_map.remove(&tk) else {
                continue;
            };
            if sp_rows.len() < 55 {
                continue;
            }
            let mut candles = Vec::with_capacity(sp_rows.len());
            let mut splits_sourced = Vec::with_capacity(sp_rows.len());
            for (bar, src) in sp_rows {
                candles.push(bar.to_core_candle_unlabeled());
                splits_sourced.push(SourcedDailyBar {
                    timestamp_ms: bar.timestamp,
                    close: bar.close,
                    volume: bar.volume,
                    source: src,
                });
            }
            let raw_rows = unadj_map.remove(&tk).unwrap_or_default();
            let mut unadj_candles = Vec::with_capacity(raw_rows.len());
            let mut unadj_sourced = Vec::with_capacity(raw_rows.len());
            for bar in raw_rows {
                unadj_candles.push(bar.to_core_candle_unlabeled());
                unadj_sourced.push(SourcedDailyBar {
                    timestamp_ms: bar.timestamp,
                    close: bar.close,
                    volume: bar.volume,
                    source: String::new(),
                });
            }
            chunk_series.push(UniverseSymbolSeriesItem {
                sym_key: sym_key.clone(),
                description: desc.clone(),
                candles,
                unadj_candles,
                splits_sourced,
                unadj_sourced,
                eff_sg: *eff_sg,
                eff_sector: *eff_sector,
                eff_mt: *eff_mt,
            });
        }
        drop(splits_map);
        drop(unadj_map);

        let chunk_entries =
            scan_symbol_slice_to_entries(&chunk_series, aux, blind_masked, replay_cutoff_ms, &mctx);
        drop(chunk_series);
        entries.extend(chunk_entries);
        store.shrink_sqlite_memory();
        sumi_data::release_unused_allocator_pages();
    }
    entries.shrink_to_fit();
    store.shrink_sqlite_memory();
    sumi_yumeko_bridge::clear_bridge_runtime_caches();
    sumi_data::release_unused_allocator_pages();

    CachedUniverseSnapshot {
        created_at: Instant::now(),
        data_sig,
        analog_epoch,
        replay_cutoff_ms,
        entries,
        market_breadth_bb,
        nine_ball_rotation,
        total_universe_len,
        recommended_max_slots,
        vnindex_rv20_pct,
        pit_breadth_above_sma50_pct,
        slot_gear_reason_vi,
        tactical_phase,
        yumeko_baskets: (!blind_masked)
            .then(|| aux.and_then(|a| a.yumeko_baskets.clone()))
            .flatten(),
    }
}

fn build_universe_snapshot(
    mut universe_series: Vec<UniverseSymbolSeriesItem>,
    aux: Option<&CachedScreenerAuxMaps>,
    blind_masked: bool,
    data_sig: ScreenerDataSignature,
    analog_epoch: u64,
    replay_cutoff_ms: Option<i64>,
) -> CachedUniverseSnapshot {
    let cutoff_sec_opt = replay_cutoff_ms.map(|ms| ms.div_euclid(1_000));
    let mut u4_promoted_map: HashMap<String, bool> = HashMap::new();
    if !blind_masked && universe_series.len() >= 100 {
        let single_fallbacks: Vec<Option<[Candle; 1]>> = universe_series
            .iter()
            .map(|item| {
                if !item.unadj_candles.is_empty() {
                    return None;
                }
                let sym_up = item.sym_key.symbol.to_ascii_uppercase();
                let raw_px = aux.and_then(|a| {
                    a.raw_unadj_map
                        .get(&item.sym_key.ticker())
                        .or_else(|| a.raw_unadj_map.get(&sym_up))
                        .copied()
                });
                match (raw_px, item.candles.last()) {
                    (Some(rpx), Some(last_c)) if rpx > 0.0 => Some([Candle {
                        timestamp: last_c.timestamp,
                        date_label: String::new(),
                        open: rpx,
                        high: rpx,
                        low: rpx,
                        close: rpx,
                        volume: last_c.volume,
                    }]),
                    _ => None,
                }
            })
            .collect();
        let pit_feeds: Vec<PitUniverseFeedInput<'_>> = universe_series
            .iter()
            .zip(single_fallbacks.iter())
            .map(|(item, fb)| PitUniverseFeedInput {
                symbol: item.sym_key.symbol.as_str(),
                adjusted_candles: item.candles.as_slice(),
                raw_unadjusted_candles: if !item.unadj_candles.is_empty() {
                    Some(item.unadj_candles.as_slice())
                } else {
                    fb.as_ref().map(|arr| &arr[..])
                },
            })
            .collect();
        let dyn_tiers = resolve_live_pit_dt1_dt2_tiers(&pit_feeds, cutoff_sec_opt);
        for item in &mut universe_series {
            let sym_up = item.sym_key.symbol.to_ascii_uppercase();
            if let Some(&(dyn_mt, promoted)) = dyn_tiers.get(&sym_up) {
                item.eff_mt = dyn_mt;
                if promoted {
                    u4_promoted_map.insert(sym_up.clone(), true);
                }
            }
            if let Some(raw_px) = aux.and_then(|a| a.raw_unadj_map.get(&sym_up).copied())
                && raw_px > 0.0
                && raw_px < 10_000.0
                && matches!(item.eff_mt, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2)
            {
                item.eff_mt = QmvMoneyTier::Dt3;
            }
        }
    }

    let vni_candles_opt = aux
        .map(|a| a.vni_candles.as_slice())
        .filter(|cs| !cs.is_empty());
    let mut pit_dt12_total = 0usize;
    let mut pit_dt12_above_sma50 = 0usize;
    for item in &universe_series {
        let cs = &item.candles;
        if matches!(item.eff_mt, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2) && cs.len() >= 50 {
            pit_dt12_total += 1;
            let m50 = cs[cs.len() - 50..].iter().map(|c| c.close).sum::<f64>() / 50.0;
            if cs[cs.len() - 1].close >= m50 {
                pit_dt12_above_sma50 += 1;
            }
        }
    }
    let radar_feeds: Vec<QmvUniverseSymbolFeed<'_>> = universe_series
        .iter()
        .map(|item| {
            let sym_up = item.sym_key.symbol.to_ascii_uppercase();
            let raw_px = aux.and_then(|a| a.raw_unadj_map.get(&sym_up).copied());
            QmvUniverseSymbolFeed {
                symbol: item.sym_key.symbol.as_str(),
                sector_group: item.eff_sg,
                money_tier: item.eff_mt,
                candles: item.candles.as_slice(),
                raw_unadjusted_close: raw_px,
            }
        })
        .collect();
    let (market_breadth_bb, nine_ball_rotation) =
        compute_qmv_topdown_radar_with_vnindex(&radar_feeds, vni_candles_opt, cutoff_sec_opt);
    let pit_breadth_above_sma50_pct = if pit_dt12_total > 0 {
        Some((pit_dt12_above_sma50 as f64 / pit_dt12_total as f64) * 100.0)
    } else {
        Some(market_breadth_bb.bbs50_pct)
    };
    let gearbox_snap = sumi_core::indicators::compute_causal_market_slot_gearbox(
        vni_candles_opt,
        pit_breadth_above_sma50_pct,
    );
    let recommended_max_slots = usize::from(gearbox_snap.max_slots);
    let vnindex_rv20_pct = gearbox_snap.vnindex_rv20_pct;
    let slot_gear_reason_vi =
        sumi_core::indicators::format_market_slot_gearbox_reason_vi(&gearbox_snap);
    let tactical_phase = (!blind_masked).then(|| {
        sumi_core::scanner::classify_market_tactical_phase(
            gearbox_snap,
            &market_breadth_bb,
            &nine_ball_rotation,
        )
    });
    let total_universe_len = radar_feeds.len();
    drop(radar_feeds);
    let mctx = ScreenerMacroScanContext {
        vni_candles_opt,
        macro_ceiling: market_breadth_bb.exposure_ceiling,
        vni_uptrend: market_breadth_bb.vnindex_uptrend,
        bbs20_pct: market_breadth_bb.bbs20_pct,
        index_breadth_divergence: market_breadth_bb.index_breadth_divergence,
        pit_universe_populated: aux.is_some_and(|a| a.pit_bctc_map.len() >= 50),
        u4_promoted_map: &u4_promoted_map,
    };

    let mut entries = Vec::with_capacity(universe_series.len());
    while !universe_series.is_empty() {
        let take_n = universe_series.len().min(SCREENER_SYMBOL_CHUNK_SIZE);
        let chunk: Vec<UniverseSymbolSeriesItem> = universe_series.drain(..take_n).collect();
        entries.extend(scan_symbol_slice_to_entries(
            &chunk,
            aux,
            blind_masked,
            replay_cutoff_ms,
            &mctx,
        ));
    }
    drop(universe_series);
    entries.shrink_to_fit();
    sumi_data::release_unused_allocator_pages();

    CachedUniverseSnapshot {
        created_at: Instant::now(),
        data_sig,
        analog_epoch,
        replay_cutoff_ms,
        entries,
        market_breadth_bb,
        nine_ball_rotation,
        total_universe_len,
        recommended_max_slots,
        vnindex_rv20_pct,
        pit_breadth_above_sma50_pct,
        slot_gear_reason_vi,
        tactical_phase,
        yumeko_baskets: (!blind_masked)
            .then(|| aux.and_then(|a| a.yumeko_baskets.clone()))
            .flatten(),
    }
}

#[tauri::command]
pub async fn run_stock_screener(
    state: State<'_, AppState>,
    input: StockScreenerInput,
) -> DesktopResult<StockScreenerResponse> {
    run_stock_screener_with_state(&state, input).await
}

pub async fn run_stock_screener_with_state(
    state: &AppState,
    input: StockScreenerInput,
) -> DesktopResult<StockScreenerResponse> {
    let store = state.market_store.clone();
    let max_symbols = input.max_symbols.unwrap_or(1_500).clamp(10, 2_500);
    let ex_upper = input.exchange_filter.trim().to_ascii_uppercase();

    let enable_mtf_1h = input.enable_mtf_1h.unwrap_or(false);
    let respect_replay = input.respect_replay_cursor.unwrap_or(true);

    // Check active Bar Replay / True Blind Replay Drill lock (`!blind.revealed` spoiler isolation!)
    let (replay_cutoff_ms, replay_locked, blind_masked_alias, blind_bars_override) = {
        let mut cutoff = input.as_of_timestamp_ms;
        let mut locked = false;
        let mut blind_alias: Option<String> = None;
        let mut blind_bars: Option<Vec<Candle>> = None;
        if respect_replay
            && let Some(rep) = state.replay.lock().await.as_ref()
            && rep.controller.is_active()
        {
            locked = true;
            let idx = rep
                .controller
                .base_cursor_index
                .min(rep.base_bars.len().saturating_sub(1));
            if let Some(ref bd) = rep.blind_drill
                && bd.enabled
                && !bd.revealed
            {
                blind_alias = Some(bd.alias_code.clone());
                let slice: Vec<Candle> = rep.base_bars[..=idx]
                    .iter()
                    .map(|b| b.to_core_candle(rep.interval))
                    .collect();
                blind_bars = Some(slice);
            } else {
                let raw_ref = rep.raw_base_bars.as_ref().unwrap_or(&rep.base_bars);
                if let Some(bar) = raw_ref.get(idx) {
                    cutoff = Some(cutoff.map_or(bar.timestamp, |c| c.min(bar.timestamp)));
                }
            }
        }
        (cutoff, locked, blind_alias, blind_bars)
    };
    let blind_masked = blind_masked_alias.is_some()
        || std::env::var("SUMI_BLIND_LOCK")
            .ok()
            .is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes"));

    let now_ms = chrono::Utc::now().timestamp_millis();
    let (expected_session_date, expected_session_ms) =
        sumi_data::latest_expected_vn_trading_session_ms(now_ms);
    let cacheable_vn_scope = if blind_masked {
        None
    } else {
        normalize_vn_cache_scope(&ex_upper)
    };
    let force_hydrate = ex_upper == "WATCHLIST";
    let want_refresh_stale = input.auto_refresh_stale.unwrap_or(false);
    let analog_epoch = state
        .analog_cache_epoch
        .load(std::sync::atomic::Ordering::Relaxed);
    let screener_cache_arc = Arc::clone(&state.screener_cache);

    // Fast path: check triple-watermark `ScreenerRuntimeCache` BEFORE querying `symbols` table!
    let prechecked_warm_snap: Option<Arc<CachedUniverseSnapshot>> = if let Some(scope_name) =
        cacheable_vn_scope
        && !force_hydrate
        && !want_refresh_stale
    {
        let st_chk = store.clone();
        let cache_chk = Arc::clone(&screener_cache_arc);
        let scope_owned = scope_name.to_owned();
        tokio::task::spawn_blocking(move || {
            let as_of_ymd_opt = replay_cutoff_ms.map(sumi_data::format_ymd_utc);
            let scope_key = format!(
                "{scope_owned}::{}",
                as_of_ymd_opt.as_deref().unwrap_or("__LATEST__")
            );
            let bridge = YumekoReadOnlyBridge::discover_default();
            let data_sig = compute_screener_data_signature(&st_chk, &bridge, replay_cutoff_ms);
            cache_chk
                .read()
                .ok()
                .and_then(|g| g.universes.get(&scope_key).cloned())
                .filter(|u| {
                    u.data_sig == data_sig
                        && u.analog_epoch == analog_epoch
                        && u.replay_cutoff_ms == replay_cutoff_ms
                        && u.created_at.elapsed() < SCREENER_CACHE_TTL
                })
        })
        .await
        .ok()
        .flatten()
    } else {
        None
    };

    let _cold_single_flight_guard =
        if prechecked_warm_snap.is_none() && cacheable_vn_scope.is_some() {
            Some(screener_single_flight_lock().lock().await)
        } else {
            None
        };

    // Gather candidate symbols only when NOT hitting a warm cached VN snapshot!
    // Re-check cache after acquiring single-flight lock so concurrent callers coalesce with pre-warm!
    let prechecked_warm_snap = if prechecked_warm_snap.is_none()
        && let Some(scope_name) = cacheable_vn_scope
        && !force_hydrate
        && !want_refresh_stale
    {
        let st_chk = store.clone();
        let cache_chk = Arc::clone(&screener_cache_arc);
        let scope_owned = scope_name.to_owned();
        tokio::task::spawn_blocking(move || {
            let as_of_ymd_opt = replay_cutoff_ms.map(sumi_data::format_ymd_utc);
            let scope_key = format!(
                "{scope_owned}::{}",
                as_of_ymd_opt.as_deref().unwrap_or("__LATEST__")
            );
            let bridge = YumekoReadOnlyBridge::discover_default();
            let data_sig = compute_screener_data_signature(&st_chk, &bridge, replay_cutoff_ms);
            cache_chk
                .read()
                .ok()
                .and_then(|g| g.universes.get(&scope_key).cloned())
                .filter(|u| {
                    u.data_sig == data_sig
                        && u.analog_epoch == analog_epoch
                        && u.replay_cutoff_ms == replay_cutoff_ms
                        && u.created_at.elapsed() < SCREENER_CACHE_TTL
                })
        })
        .await
        .ok()
        .flatten()
    } else {
        prechecked_warm_snap
    };

    let store_candidates = store.clone();
    let ex_upper_clone = ex_upper.clone();
    let q_for_sql = if cacheable_vn_scope.is_some() {
        String::new()
    } else {
        input
            .search_query
            .as_deref()
            .unwrap_or("")
            .trim()
            .to_owned()
    };
    let explicit_tickers = input.tickers.clone();
    let candidates: Vec<(SymbolKey, String)> = if blind_masked || prechecked_warm_snap.is_some() {
        Vec::new()
    } else {
        tokio::task::spawn_blocking(move || {
            if ex_upper_clone == "WATCHLIST" {
                Ok::<_, DesktopError>(
                    explicit_tickers
                        .unwrap_or_default()
                        .into_iter()
                        .filter_map(|t| SymbolKey::parse(&t).ok())
                        .map(|k| {
                            let desc = store_candidates
                                .get_symbol(&k)
                                .ok()
                                .flatten()
                                .map_or_else(|| k.symbol.clone(), |(s, _)| s.description);
                            (k, desc)
                        })
                        .collect(),
                )
            } else {
                let (ex_arg, allowed_exchanges): (Option<&str>, Option<&[&str]>) =
                    match ex_upper_clone.as_str() {
                        "HOSE" | "HNX" | "UPCOM" => (Some(ex_upper_clone.as_str()), None),
                        "CRYPTO" | "BINANCE" => (
                            None,
                            Some(&["BINANCE", "OKX", "BYBIT", "COINBASE", "KRAKEN"][..]),
                        ),
                        "US" | "NASDAQ" | "NYSE" => (None, Some(&["NASDAQ", "NYSE", "AMEX"][..])),
                        _ => (None, Some(&["HOSE", "HNX", "UPCOM"][..])),
                    };
                let sql_limit = 5000;
                let hits = store_candidates.search_local_symbols(&q_for_sql, ex_arg, sql_limit)?;
                let mut local: Vec<(SymbolKey, String)> = hits
                    .into_iter()
                    .filter(|h| {
                        if h.market_type == "index"
                            || h.market_type == "futures"
                            || h.symbol.ends_with("F1!")
                            || h.symbol.starts_with("VN30F")
                            || sumi_data::cafef_importer::is_vn_covered_warrant_ticker(&h.symbol)
                            || sumi_data::cafef_importer::is_vn_etf_or_fund_ticker(&h.symbol)
                        {
                            return false;
                        }
                        if let Some(allowed) = allowed_exchanges {
                            allowed.contains(&h.exchange.as_str())
                        } else if let Some(ex) = ex_arg {
                            h.exchange == ex
                        } else {
                            matches!(h.exchange.as_str(), "HOSE" | "HNX" | "UPCOM")
                        }
                    })
                    .filter_map(|h| SymbolKey::parse(&h.ticker).ok().map(|k| (k, h.description)))
                    .collect();

                if local.is_empty() {
                    local = curated_catalog()
                        .into_iter()
                        .filter(|h| {
                            if h.market_type == "index" || h.market_type == "futures" {
                                return false;
                            }
                            let matches_ex = if let Some(allowed) = allowed_exchanges {
                                allowed.contains(&h.exchange.as_str())
                            } else if let Some(ex) = ex_arg {
                                h.exchange == ex
                            } else {
                                matches!(h.exchange.as_str(), "HOSE" | "HNX" | "UPCOM")
                            };
                            let matches_q = q_for_sql.is_empty()
                                || sumi_data::matches_vi_search_query(
                                    &q_for_sql,
                                    &[&h.symbol, &h.ticker, &h.description],
                                );
                            matches_ex && matches_q
                        })
                        .filter_map(|h| {
                            SymbolKey::parse(&h.ticker).ok().map(|k| (k, h.description))
                        })
                        .collect();
                }
                Ok(local)
            }
        })
        .await
        .map_err(|e| DesktopError::Internal(e.to_string()))??
    };

    // Hydrate cold-start (<15 series) or explicit `auto_refresh_stale` / `WATCHLIST` only when needed
    // (skipping 475 sequential `series_meta` checks on warm seeded DBs — `BUG-V32-010`!).
    if !blind_masked
        && prechecked_warm_snap.is_none()
        && !state.is_offline()
        && !candidates.is_empty()
    {
        let already_seeded = !force_hydrate
            && !want_refresh_stale
            && store
                .stats()
                .map(|s| s.total_symbols >= 50)
                .unwrap_or(false);
        if !already_seeded {
            let store_check = store.clone();
            let candidates_check = candidates.clone();
            let (cached_count, uncached, stale_list): (usize, Vec<SymbolKey>, Vec<SymbolKey>) =
                tokio::task::spawn_blocking(move || {
                    let mut cached = 0usize;
                    let mut missing = Vec::new();
                    let mut stale = Vec::new();
                    for (k, _) in candidates_check {
                        let series = SeriesKey::new(&k, Interval::D1, Adjustment::Splits);
                        let meta = store_check.series_meta(&series).ok().flatten();
                        let has_enough = meta.as_ref().is_some_and(|m| m.bar_count >= 55);
                        if has_enough {
                            cached += 1;
                            if want_refresh_stale
                                && stale.len() < 500
                                && meta.is_some_and(|m| m.latest_ms < expected_session_ms)
                            {
                                stale.push(k);
                            }
                        } else if missing.len() < 18 {
                            missing.push(k);
                        }
                    }
                    (cached, missing, stale)
                })
                .await
                .unwrap_or_default();

            if !uncached.is_empty() && (force_hydrate || cached_count < 15) {
                let svc = state.active_market_service();
                for key in uncached {
                    let series = SeriesKey::new(&key, Interval::D1, Adjustment::Splits);
                    let _ = svc.get_bars(&BarsRequest::init(series, 220)).await;
                }
            }
            if want_refresh_stale && !stale_list.is_empty() {
                let svc = state.active_market_service();
                if let (Ok(vni), Ok(vn30)) = (
                    SymbolKey::new("HOSE", "VNINDEX"),
                    SymbolKey::new("HOSE", "VN30"),
                ) {
                    let _ = svc
                        .sync_batch(&[vni, vn30], Interval::D1, Adjustment::Splits, 120)
                        .await;
                }
                for chunk in stale_list.chunks(60) {
                    let _ = svc
                        .sync_batch(chunk, Interval::D1, Adjustment::Splits, 120)
                        .await;
                    let _ = svc
                        .sync_batch(chunk, Interval::D1, Adjustment::Unadjusted, 120)
                        .await;
                }
                let _ = store.heal_post_dividend_spliced_series();
                if let Ok(mut g) = state.screener_cache.write() {
                    g.clear();
                }
                crate::state::bump_rrg_cache_epoch();
                crate::state::bump_inspector_cache_epoch();
            }
        }
    }

    let store_stage1 = store.clone();

    // Run Stage-1 universe snapshot + fast in-RAM filter pipeline
    let mut response = tokio::task::spawn_blocking(move || {
        let started = Instant::now();
        let regime_target = input.regime_filter.as_deref().and_then(parse_regime_name);
        let weekly_regime_target = input
            .weekly_regime_filter
            .as_deref()
            .and_then(parse_regime_name);
        let category_target = input
            .category_filter
            .as_deref()
            .and_then(parse_category_key);

        let as_of_ymd_opt = replay_cutoff_ms.map(sumi_data::format_ymd_utc);
        let as_of_str = as_of_ymd_opt.as_deref();

        let bridge = YumekoReadOnlyBridge::discover_default();
        let data_sig = compute_screener_data_signature(&store_stage1, &bridge, replay_cutoff_ms);

        let universe_snap: Arc<CachedUniverseSnapshot> = if let Some(hit) = prechecked_warm_snap {
            hit
        } else if let Some(scope_name) = cacheable_vn_scope {
            let scope_key = format!("{scope_name}::{}", as_of_str.unwrap_or("__LATEST__"));
            let cached_hit = screener_cache_arc
                .read()
                .ok()
                .and_then(|g| g.universes.get(&scope_key).cloned())
                .filter(|u| {
                    u.data_sig == data_sig
                        && u.analog_epoch == analog_epoch
                        && u.replay_cutoff_ms == replay_cutoff_ms
                        && u.created_at.elapsed() < SCREENER_CACHE_TTL
                });

            if let Some(hit) = cached_hit {
                hit
            } else {
                let aux = load_or_build_aux_maps(
                    &screener_cache_arc,
                    &store_stage1,
                    &bridge,
                    as_of_str,
                    replay_cutoff_ms,
                    &data_sig,
                );
                // Scan FULL VN universe (`<= 2500`) in `128`-symbol chunks (`[P0-PERF-01]`) BEFORE
                // `max_symbols` so `QMV30`/`QMV60`/`9-Ball` never suffer alphabetical truncation (`BUG-V32-020`)!
                let built = Arc::new(build_universe_snapshot_chunked_from_store(
                    &store_stage1,
                    candidates,
                    Some(&aux),
                    false,
                    data_sig,
                    analog_epoch,
                    replay_cutoff_ms,
                ));
                drop(aux);
                sumi_data::release_unused_allocator_pages();
                if let Ok(mut g) = screener_cache_arc.write() {
                    // Release heavy BCTC/safety intermediate aux_maps once the compact `< 4 MB`
                    // `CachedUniverseSnapshot` DTO is built, and cap retained watermarks to `<= 2` (`[P0-08]`).
                    g.aux_maps = None;
                    if let Some(b) = built.pit_breadth_above_sma50_pct {
                        if g.preserved_pit_breadth.len() >= MAX_CACHED_UNIVERSE_SNAPSHOTS
                            && !g.preserved_pit_breadth.contains_key(&replay_cutoff_ms)
                        {
                            g.preserved_pit_breadth.clear();
                        }
                        g.preserved_pit_breadth
                            .insert(replay_cutoff_ms, (built.created_at, b));
                    }
                    if g.universes.len() >= MAX_CACHED_UNIVERSE_SNAPSHOTS
                        && !g.universes.contains_key(&scope_key)
                    {
                        if let Some(oldest_k) = g
                            .universes
                            .iter()
                            .min_by_key(|(_, v)| v.created_at)
                            .map(|(k, _)| k.clone())
                        {
                            g.universes.remove(&oldest_k);
                        }
                        g.universes.shrink_to_fit();
                    }
                    g.universes.insert(scope_key, Arc::clone(&built));
                }
                built
            }
        } else {
            let aux_opt = if blind_masked {
                None
            } else {
                Some(load_or_build_aux_maps(
                    &screener_cache_arc,
                    &store_stage1,
                    &bridge,
                    as_of_str,
                    replay_cutoff_ms,
                    &data_sig,
                ))
            };
            if let (Some(alias), Some(b_candles)) =
                (blind_masked_alias.as_ref(), blind_bars_override)
            {
                let mut universe_series = Vec::new();
                if b_candles.len() >= 25
                    && let Ok(sk) = SymbolKey::parse(&format!("BLIND:{alias}"))
                {
                    universe_series.push(UniverseSymbolSeriesItem {
                        sym_key: sk,
                        description: "Tình huống Luyện Mù (Đã khóa chống lộ đề)".to_owned(),
                        candles: b_candles,
                        unadj_candles: Vec::new(),
                        splits_sourced: Vec::new(),
                        unadj_sourced: Vec::new(),
                        eff_sg: QmvSectorGroup::Group2OperatingCycle,
                        eff_sector: QmvSector::OtherCyclical,
                        eff_mt: QmvMoneyTier::Dt2,
                    });
                }
                Arc::new(build_universe_snapshot(
                    universe_series,
                    aux_opt.as_deref(),
                    blind_masked,
                    data_sig,
                    analog_epoch,
                    replay_cutoff_ms,
                ))
            } else {
                let built = Arc::new(build_universe_snapshot_chunked_from_store(
                    &store_stage1,
                    candidates,
                    aux_opt.as_deref(),
                    blind_masked,
                    data_sig,
                    analog_epoch,
                    replay_cutoff_ms,
                ));
                drop(aux_opt);
                sumi_data::release_unused_allocator_pages();
                built
            }
        };

        let hide_bo_cung = input.hide_bo_cung.unwrap_or(false);
        let only_safe_anti_delisting = input.only_safe_anti_delisting.unwrap_or(false);
        let max_pe = input.max_pe.filter(|v| v.is_finite() && *v > 0.0);
        let max_pb = input.max_pb.filter(|v| v.is_finite() && *v > 0.0);
        let min_roe = input.min_roe.filter(|v| v.is_finite());
        let min_mcap_bn = input
            .min_market_cap_bn
            .filter(|v| v.is_finite() && *v > 0.0);
        let only_money_in_today = input.only_money_in_today.unwrap_or(false);
        let min_qmv_tmc = input.min_qmv_tmc.filter(|v| v.is_finite());
        let min_qmv_dspi = input.min_qmv_dspi.filter(|v| v.is_finite());
        let only_qmv_rev_t_plus = input.only_qmv_reversal_t_plus.unwrap_or(false);

        let mut required_signal_indices: Vec<usize> = Vec::new();
        if let Some(c_idx) = input
            .signal_id
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .and_then(catalog_entry_index)
        {
            required_signal_indices.push(c_idx);
        }
        for sid in &input.signal_ids {
            if let Some(c_idx) = catalog_entry_index(sid.trim())
                && !required_signal_indices.contains(&c_idx)
            {
                required_signal_indices.push(c_idx);
            }
        }

        let basket_target = input
            .qmv_basket
            .as_deref()
            .map(|s| s.trim().to_ascii_uppercase())
            .filter(|s| !s.is_empty() && s != "ALL")
            .or_else(|| {
                matches!(
                    ex_upper.as_str(),
                    "PIT_DT1_DT2"
                        | "PIT_DT1"
                        | "QMV30"
                        | "QMV60"
                        | "CORE10"
                        | "QMV_PORTFOLIO"
                        | "QMV_SCREENER"
                        | "QMV_IDEALS"
                )
                .then(|| ex_upper.clone())
            });
        let only_u6_quality = input.only_u6_quality_pass.unwrap_or(false);
        let only_u3_leader = input.only_u3_leader_pass.unwrap_or(false);
        let only_tier1_flow = input.only_tier1_flow_pass.unwrap_or(false);
        let only_v4_flipzone_dryup = input.only_v4_flipzone_dryup.unwrap_or(false);
        let only_nbb_dryup = input.only_native_bb_supply_dryup.unwrap_or(false);
        let only_nbb_stealth = input.only_native_bb_stealth_accum.unwrap_or(false);
        let only_nbb_outflow = input.only_native_bb_outflow_warn.unwrap_or(false);
        let lock_phase4_weak_rs20 = resolve_screener_phase4_weak_rs20_lock(
            input.lock_phase4_weak_rs20,
            blind_masked,
            universe_snap.entries.len(),
            universe_snap.tactical_phase.as_ref(),
        );
        let min_eps_yoy = input.min_eps_yoy.filter(|v| v.is_finite());
        let max_dilution_pct = input
            .max_dilution_pct
            .filter(|v| v.is_finite() && *v >= 0.0);
        let sector_group_target = input
            .sector_group_filter
            .as_deref()
            .and_then(QmvSectorGroup::parse_str);
        let sector_target = input
            .sector_filter
            .as_deref()
            .and_then(QmvSector::parse_str);
        let money_tier_target = input
            .money_tier_filter
            .as_deref()
            .and_then(QmvMoneyTier::parse_str)
            .or_else(|| {
                QmvMoneyTier::parse_str(&ex_upper).filter(|t| *t != QmvMoneyTier::IndexOrOther)
            });
        let price_tier_target = input
            .price_tier_filter
            .as_deref()
            .and_then(QmvPriceTier::parse_str);
        let min_avg_vol_20 = input.min_avg_vol_20.filter(|v| v.is_finite() && *v > 0.0);
        let min_rsi = input.min_rsi.filter(|v| v.is_finite());
        let max_rsi = input.max_rsi.filter(|v| v.is_finite());
        let min_rvol = input.min_rvol.filter(|v| v.is_finite());
        let min_change_pct = input.min_change_pct.filter(|v| v.is_finite());
        let max_change_pct = input.max_change_pct.filter(|v| v.is_finite());
        let min_health_score = input.min_health_score.filter(|v| v.is_finite());
        let macd_sign: Option<i8> = match input
            .macd_filter
            .as_deref()
            .map(|s| s.trim().to_ascii_lowercase())
            .as_deref()
        {
            Some("positive" | "bull" | ">0") => Some(1),
            Some("negative" | "bear" | "<0") => Some(-1),
            _ => None,
        };

        // Stage-2A: Fast symbol/basket/sector/money-tier pre-filters on cached entries
        let q_norm =
            sumi_data::normalize_vi_search_ascii(input.search_query.as_deref().unwrap_or(""));
        let q_norm_tokens: Vec<&str> = q_norm.split_whitespace().collect();
        let mut pre_filtered: Vec<&CachedSymbolScanEntry> =
            Vec::with_capacity(universe_snap.entries.len());
        for entry in &universe_snap.entries {
            if !q_norm_tokens.is_empty()
                && !q_norm_tokens
                    .iter()
                    .all(|tok| entry.search_haystack_norm.contains(tok))
            {
                continue;
            }
            let prof_opt = lookup_qmv_profile(&entry.sym_key.symbol);
            if let Some(ref b) = basket_target {
                let ok = match b.as_str() {
                    "PIT_DT1_DT2" => matches!(entry.eff_mt, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2),
                    "PIT_DT1" => entry.eff_mt == QmvMoneyTier::Dt1,
                    "QMV30" => prof_opt.is_some_and(|p| p.in_qmv30),
                    "QMV60" => prof_opt.is_some_and(|p| p.in_qmv60),
                    "CORE10" => prof_opt.is_some_and(|p| p.in_yumeko_core10),
                    "QMV_PORTFOLIO" => entry.base_row.in_qmv_portfolio,
                    "QMV_SCREENER" => entry.base_row.in_qmv_screener,
                    "QMV_IDEALS" => entry.base_row.in_qmv_ideals,
                    _ => true,
                };
                if !ok {
                    continue;
                }
            }
            if let Some(sg) = sector_group_target
                && entry.eff_sg != sg
            {
                continue;
            }
            if let Some(sec) = sector_target
                && entry.eff_sector != sec
            {
                continue;
            }
            if let Some(mt) = money_tier_target
                && entry.eff_mt != mt
            {
                continue;
            }
            pre_filtered.push(entry);
        }

        let scanned_symbols = universe_snap.total_universe_len.max(pre_filtered.len());
        let mut latest_ts_list: Vec<i64> = pre_filtered
            .iter()
            .map(|e| e.base_row.last_timestamp_ms)
            .collect();
        latest_ts_list.sort_unstable();
        let fresh_symbols_count = latest_ts_list
            .iter()
            .filter(|&&ts| ts >= expected_session_ms)
            .count();
        let stale_symbols_count = scanned_symbols.saturating_sub(fresh_symbols_count);
        let median_cached_date = latest_ts_list
            .get(latest_ts_list.len() / 2)
            .map(|&ts| sumi_data::format_ymd_utc(ts));

        // Stage-2B: Sub-millisecond signal + fundamental + safety filter pass
        let mut bo_cung_hidden_count = 0usize;
        let mut rows: Vec<ScreenerRowDto> = Vec::with_capacity(pre_filtered.len());

        for entry in pre_filtered {
            let r = &entry.base_row;
            if r.is_bo_cung && hide_bo_cung {
                bo_cung_hidden_count += 1;
                continue;
            }
            if only_safe_anti_delisting
                && (r.safety_passed == Some(false) || r.beneish_manipulator_risk)
            {
                continue;
            }
            if only_u6_quality && !r.u6_quality_passed {
                continue;
            }
            if only_u3_leader && !r.u3_gate_passed {
                continue;
            }
            if only_tier1_flow && !r.tier1_flow_gate_pass {
                continue;
            }
            if only_v4_flipzone_dryup && !entry.v4_flipzone_dryup_ready {
                continue;
            }
            if only_nbb_dryup && !r.native_bb_supply_dryup {
                continue;
            }
            if only_nbb_stealth && !r.native_bb_stealth_accum {
                continue;
            }
            if only_nbb_outflow && !entry.v4_exit_warning_ready {
                continue;
            }
            if lock_phase4_weak_rs20 && r.rs20_pct.is_some_and(|rs| rs < 0.0) {
                continue;
            }
            if let Some(lo_eps) = min_eps_yoy
                && r.pit_eps_yoy_pct.is_none_or(|v| v < lo_eps)
            {
                continue;
            }
            if let Some(cap_dil) = max_dilution_pct
                && r.pit_dilution_pct.is_some_and(|v| v > cap_dil)
            {
                continue;
            }
            if let Some(cap) = max_pe
                && r.pe.is_none_or(|v| v > cap)
            {
                continue;
            }
            if let Some(cap) = max_pb
                && r.pb.is_none_or(|v| v > cap)
            {
                continue;
            }
            if let Some(lo) = min_roe
                && r.roe.is_none_or(|v| v < lo)
            {
                continue;
            }
            if let Some(lo) = min_mcap_bn
                && r.market_cap_bn.is_none_or(|v| v < lo)
            {
                continue;
            }
            if only_money_in_today && !r.qmv_real_money_in_today {
                continue;
            }
            if only_qmv_rev_t_plus && !entry.qmv_real_reversal_t_plus {
                continue;
            }
            if let Some(lo) = min_qmv_tmc
                && r.qmv_real_tmc.is_none_or(|v| v < lo)
            {
                continue;
            }
            if let Some(lo) = min_qmv_dspi
                && r.qmv_real_dspi.is_none_or(|v| v < lo)
            {
                continue;
            }
            if let Some(target_w) = weekly_regime_target
                && entry.w1_regime != target_w
            {
                continue;
            }
            if let Some(target_pt) = price_tier_target
                && entry.p_tier != target_pt
            {
                continue;
            }
            if let Some(min_v20) = min_avg_vol_20
                && r.avg_vol_20.is_none_or(|v| v < min_v20)
            {
                continue;
            }
            if let Some(target_reg) = regime_target
                && entry.d1_regime != target_reg
            {
                continue;
            }
            if let Some(lo) = min_rsi
                && r.rsi_14.is_none_or(|v| v < lo)
            {
                continue;
            }
            if let Some(hi) = max_rsi
                && r.rsi_14.is_none_or(|v| v > hi)
            {
                continue;
            }
            if let Some(lo) = min_rvol
                && r.rvol_20.is_none_or(|v| v < lo)
            {
                continue;
            }
            if let Some(lo) = min_change_pct
                && r.change_pct < lo
            {
                continue;
            }
            if let Some(hi) = max_change_pct
                && r.change_pct > hi
            {
                continue;
            }
            if let Some(sign) = macd_sign {
                let ok = r
                    .macd_hist
                    .is_some_and(|h| if sign > 0 { h > 0.0 } else { h < 0.0 });
                if !ok {
                    continue;
                }
            }
            if let Some(lo) = min_health_score
                && r.health_score.is_none_or(|v| v < lo)
            {
                continue;
            }

            let mut selected_signal_value: Option<String> = None;
            let mut all_req_matched = true;
            for (pos, &c_idx) in required_signal_indices.iter().enumerate() {
                let cat_entry = &SIGNAL_CATALOG[c_idx];
                let pt = entry.catalog_points.get(c_idx).copied();
                let matched = match pt {
                    Some(p) if p.valid => match cat_entry.output_type {
                        SignalOutputType::Bool => {
                            if p.bool_value == Some(true) {
                                if pos == 0 {
                                    selected_signal_value =
                                        Some(p.dir_short().unwrap_or("ACTIVE").to_owned());
                                }
                                true
                            } else {
                                false
                            }
                        }
                        SignalOutputType::Float => {
                            if let Some(fv) = p.finite_float() {
                                if pos == 0 {
                                    selected_signal_value = Some(format!("{fv:.1}"));
                                }
                                true
                            } else {
                                false
                            }
                        }
                        SignalOutputType::Enum => {
                            if pos == 0 {
                                selected_signal_value = Some(entry.matrix_regime_label.clone());
                            }
                            true
                        }
                    },
                    _ => false,
                };
                if !matched {
                    all_req_matched = false;
                    break;
                }
            }
            if !all_req_matched {
                continue;
            }

            let mut matched_signals: Vec<String> = Vec::new();
            for (idx, cat_entry) in SIGNAL_CATALOG.iter().enumerate().rev() {
                if !is_qmv_screener_signal(cat_entry.id) {
                    continue;
                }
                if let Some(cat) = category_target
                    && cat_entry.category != cat
                {
                    continue;
                }
                if cat_entry.output_type != SignalOutputType::Bool {
                    continue;
                }
                if let Some(pt) = entry.catalog_points.get(idx)
                    && pt.valid
                    && pt.bool_value == Some(true)
                {
                    matched_signals.push(cat_entry.label_vi.to_owned());
                    if matched_signals.len() >= 6 {
                        break;
                    }
                }
            }

            if category_target.is_some()
                && required_signal_indices.is_empty()
                && matched_signals.is_empty()
            {
                continue;
            }

            let mut row = r.clone();
            row.matched_signals = matched_signals;
            row.selected_signal_value = selected_signal_value;
            rows.push(row);
        }

        rows.sort_by(|a, b| {
            if only_tier1_flow || only_v4_flipzone_dryup || only_nbb_stealth || only_nbb_dryup {
                return b
                    .native_bb_priority_score
                    .total_cmp(&a.native_bb_priority_score)
                    .then_with(|| {
                        b.health_score
                            .unwrap_or(-999.0)
                            .total_cmp(&a.health_score.unwrap_or(-999.0))
                    });
            }
            let ha = a.health_score.unwrap_or(-999.0);
            let hb = b.health_score.unwrap_or(-999.0);
            hb.total_cmp(&ha)
                .then_with(|| b.change_pct.total_cmp(&a.change_pct))
        });
        // Apply `max_symbols` AFTER filtering & ranking (`BUG-V32-020` fix)!
        rows.truncate(max_symbols);

        let matched_symbols = rows.len();
        Ok::<_, DesktopError>(StockScreenerResponse {
            total_catalog_signals: SIGNAL_CATALOG.len(),
            scanned_symbols,
            matched_symbols,
            elapsed_ms: started.elapsed().as_millis() as u64,
            expected_session_date,
            fresh_symbols_count,
            stale_symbols_count,
            median_cached_date,
            rows,
            market_breadth_bb: Some(universe_snap.market_breadth_bb.clone()),
            nine_ball_rotation: Some(universe_snap.nine_ball_rotation.clone()),
            bo_cung_hidden_count,
            replay_locked,
            blind_masked,
            recommended_max_slots: universe_snap.recommended_max_slots,
            slot_nav_pct: 12.5,
            vnindex_rv20_pct: universe_snap.vnindex_rv20_pct,
            pit_breadth_above_sma50_pct: universe_snap.pit_breadth_above_sma50_pct,
            slot_gear_reason_vi: universe_snap.slot_gear_reason_vi.clone(),
            tactical_phase: if blind_masked {
                None
            } else {
                universe_snap.tactical_phase.clone()
            },
            yumeko_baskets: if blind_masked {
                None
            } else {
                universe_snap.yumeko_baskets.clone()
            },
        })
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))??;

    // Stage-2 MTF Funnel (Wave 4): evaluate `1H` timing on top <= 25 Stage-1 survivors!
    if enable_mtf_1h && !response.rows.is_empty() {
        let top_n = response.rows.len().min(25);
        let top_keys: Vec<SymbolKey> = response.rows[..top_n]
            .iter()
            .filter_map(|r| SymbolKey::parse(&r.ticker).ok())
            .collect();

        // Hydrate up to 12 missing `1H` series online if online
        if !state.is_offline() {
            let store_h1_chk = store.clone();
            let keys_chk = top_keys.clone();
            let missing_h1: Vec<SymbolKey> = tokio::task::spawn_blocking(move || {
                keys_chk
                    .into_iter()
                    .filter(|k| {
                        let sk = SeriesKey::new(k, Interval::H1, Adjustment::Splits);
                        store_h1_chk
                            .series_meta(&sk)
                            .ok()
                            .flatten()
                            .is_none_or(|m| m.bar_count < 30)
                    })
                    .take(12)
                    .collect()
            })
            .await
            .unwrap_or_default();

            if !missing_h1.is_empty() {
                let svc = state.active_market_service();
                for key in missing_h1 {
                    let sk = SeriesKey::new(&key, Interval::H1, Adjustment::Splits);
                    let _ = svc.get_bars(&BarsRequest::init(sk, 120)).await;
                }
            }
        }

        let store_h1 = store.clone();
        let timing_map: HashMap<String, String> = tokio::task::spawn_blocking(move || {
            let mut out = HashMap::new();
            for key in top_keys {
                let sk = SeriesKey::new(&key, Interval::H1, Adjustment::Splits);
                if let Ok(res) = store_h1.query_bars(&sk, BarQueryMode::Init, 120)
                    && res.bars.len() >= 30
                {
                    let h1_candles: Vec<Candle> = res
                        .bars
                        .iter()
                        .map(|b| b.to_core_candle(Interval::H1))
                        .collect();
                    if let Some(label) = classify_hourly_timing(&h1_candles) {
                        out.insert(key.ticker(), label);
                    }
                }
            }
            out
        })
        .await
        .unwrap_or_default();

        for row in response.rows.iter_mut().take(top_n) {
            if let Some(h1_label) = timing_map.get(&row.ticker) {
                row.hourly_timing = Some(h1_label.clone());
                let h1_ok = h1_label == "BULL_1H" || h1_label == "PULLBACK_1H";
                row.mtf_aligned = row.mtf_aligned && h1_ok;
            }
        }
    }

    Ok(response)
}

#[tauri::command]
pub fn list_saved_screens(state: State<'_, AppState>) -> DesktopResult<Vec<SavedScreenRecord>> {
    state.workspace.list_saved_screens()
}

#[tauri::command]
pub fn save_screen(
    state: State<'_, AppState>,
    id: Option<String>,
    name: String,
    filter_json: Value,
) -> DesktopResult<SavedScreenRecord> {
    let clean_name = name.trim();
    if clean_name.is_empty() {
        return Err(DesktopError::Validation(
            "Tên bộ lọc lưu trữ không được để trống.".to_owned(),
        ));
    }
    let rec_id = id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("scr_{}", uuid::Uuid::new_v4().simple()));
    state
        .workspace
        .save_screen(&rec_id, clean_name, &filter_json)
}

#[tauri::command]
pub fn delete_screen(state: State<'_, AppState>, id: String) -> DesktopResult<()> {
    state.workspace.delete_screen(id.trim())
}

/// Strictly Read-Only (`0` network calls, `0-byte` SQLite writes) background Screener pre-warm
/// launched `1.5s` after app startup so the user's first visit to `Bộ Lọc QMV` opens in `< 100ms`.
/// Skips immediately if Replay / Blind Dojo is active or if `sumi_market.db` is not seeded yet.
pub async fn prewarm_screener_cache_readonly(app_handle: tauri::AppHandle) {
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
    let screener_cache_arc = Arc::clone(&state.screener_cache);
    let analog_epoch = state
        .analog_cache_epoch
        .load(std::sync::atomic::Ordering::Relaxed);

    let _single_flight_guard = screener_single_flight_lock().lock().await;
    let _ = tokio::task::spawn_blocking(move || {
        let has_seeded_universe = store
            .stats()
            .map(|s| s.total_symbols >= 50)
            .unwrap_or(false);
        if !has_seeded_universe {
            return;
        }
        let bridge = YumekoReadOnlyBridge::discover_default();
        let data_sig = compute_screener_data_signature(&store, &bridge, None);
        let scope_key = "ALL_VN::__LATEST__".to_owned();
        if let Ok(g) = screener_cache_arc.read()
            && let Some(existing) = g.universes.get(&scope_key)
            && existing.data_sig == data_sig
            && existing.analog_epoch == analog_epoch
            && existing.replay_cutoff_ms.is_none()
            && existing.created_at.elapsed() < SCREENER_CACHE_TTL
        {
            return;
        }

        let Ok(hits) = store.search_local_symbols("", None, 5_000) else {
            return;
        };
        let candidates: Vec<(SymbolKey, String)> = hits
            .into_iter()
            .filter(|h| {
                !(h.market_type == "index"
                    || h.market_type == "futures"
                    || h.symbol.ends_with("F1!")
                    || h.symbol.starts_with("VN30F")
                    || !matches!(h.exchange.as_str(), "HOSE" | "HNX" | "UPCOM")
                    || sumi_data::cafef_importer::is_vn_covered_warrant_ticker(&h.symbol)
                    || sumi_data::cafef_importer::is_vn_etf_or_fund_ticker(&h.symbol))
            })
            .filter_map(|h| SymbolKey::parse(&h.ticker).ok().map(|k| (k, h.description)))
            .collect();

        let aux =
            load_or_build_aux_maps(&screener_cache_arc, &store, &bridge, None, None, &data_sig);
        let built = Arc::new(build_universe_snapshot_chunked_from_store(
            &store,
            candidates,
            Some(&aux),
            false,
            data_sig,
            analog_epoch,
            None,
        ));
        drop(aux);
        sumi_data::release_unused_allocator_pages();
        if let Ok(mut g) = screener_cache_arc.write() {
            g.aux_maps = None;
            if let Some(b) = built.pit_breadth_above_sma50_pct {
                if g.preserved_pit_breadth.len() >= MAX_CACHED_UNIVERSE_SNAPSHOTS
                    && !g.preserved_pit_breadth.contains_key(&None)
                {
                    g.preserved_pit_breadth.clear();
                }
                g.preserved_pit_breadth.insert(None, (built.created_at, b));
            }
            if g.universes.len() >= MAX_CACHED_UNIVERSE_SNAPSHOTS
                && !g.universes.contains_key(&scope_key)
            {
                if let Some(oldest_k) = g
                    .universes
                    .iter()
                    .min_by_key(|(_, v)| v.created_at)
                    .map(|(k, _)| k.clone())
                {
                    g.universes.remove(&oldest_k);
                }
                g.universes.shrink_to_fit();
            }
            g.universes.insert(scope_key, built);
        }
    })
    .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signal_catalog_exposes_all_136_signals_and_qmv_pa_core_filter() {
        let items = get_signal_catalog();
        assert_eq!(items.len(), 142);
        assert!(items.iter().any(|i| !i.label_vi.is_empty()));
        assert!(
            items
                .iter()
                .any(|i| i.id == "TIER3.RECAL_HYBRID_PULLBACK_V3" && i.is_qmv_core)
        );
        assert!(
            items
                .iter()
                .any(|i| i.id == "qmv.ichimoku_v7_bullish" && i.is_qmv_core)
        );
        assert!(
            items
                .iter()
                .any(|i| i.id == "qmv.v2.blackbox_star_4plus" && i.is_qmv_core)
        );
        assert!(
            items
                .iter()
                .any(|i| i.id == "pa.nukida_123bo_bull_trigger" && i.is_qmv_core)
        );
        for v4_id in [
            "sumi_v4.tier1_flow_gate",
            "sumi_v4.native_bb_supply_dryup",
            "sumi_v4.native_bb_stealth_accum",
            "sumi_v4.m2_breakout_2_3_lvn",
            "sumi_v4.m3_flipzone_retest_2a2",
            "sumi_v4.retail_fomo_veto_82",
        ] {
            assert!(
                items.iter().any(|i| i.id == v4_id && i.is_qmv_core),
                "Expected additive Sumi v4.2 signal `{v4_id}` in catalog"
            );
        }
        assert!(
            items
                .iter()
                .any(|i| i.id == "technical.psar_flip_bull" && !i.is_qmv_core)
        );
    }

    #[test]
    fn resample_daily_to_weekly_groups_iso_weeks_causally() {
        // 10 consecutive weekdays (Mon..Fri x 2 weeks starting 2026-01-05)
        let mut daily = Vec::new();
        let base_ts = chrono::NaiveDate::from_ymd_opt(2026, 1, 5)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp();
        for w in 0..2 {
            for d in 0..5 {
                let ts = base_ts + (w * 7 + d) * 86_400;
                let base_p = 100_000.0 + (w * 10 + d) as f64 * 1_000.0;
                daily.push(Candle {
                    timestamp: ts,
                    open: base_p,
                    high: base_p + 2_000.0,
                    low: base_p - 1_000.0,
                    close: base_p + 500.0,
                    volume: 100_000.0,
                    date_label: String::new(),
                });
            }
        }
        let weekly = resample_daily_to_weekly(&daily);
        assert_eq!(weekly.len(), 2);
        assert_eq!(weekly[0].open, daily[0].open);
        assert_eq!(weekly[0].close, daily[4].close);
        assert_eq!(weekly[0].high, daily[4].high);
        assert_eq!(weekly[0].low, daily[0].low);
        assert!((weekly[0].volume - 500_000.0).abs() < 1e-6);
        assert_eq!(weekly[1].open, daily[5].open);
        assert_eq!(weekly[1].close, daily[9].close);
    }

    #[test]
    fn sumi_v4_signal_roles_and_market_slot_gearbox_four_gears() {
        let items = get_signal_catalog();
        assert_eq!(items.len(), 142);
        let valid_roles = [
            "tier1_flow_context",
            "tier2_entry_trigger",
            "tier2_exit_warning",
            "derivatives_only_s11",
            "deprecated_anti_pattern",
        ];
        for item in &items {
            assert!(
                valid_roles.contains(&item.qmv_role.as_str()),
                "Unexpected qmv_role '{}' on {}",
                item.qmv_role,
                item.id
            );
        }
        let deprecated_cnt = items
            .iter()
            .filter(|i| i.qmv_role == "deprecated_anti_pattern")
            .count();
        assert_eq!(deprecated_cnt, 13);

        // Build smooth uptrend VNINDEX (`RV20 < 12.5%`, `Close > SMA20 > SMA50`)
        let base_ts = 1_710_000_000_i64;
        let vni_bull: Vec<Candle> = (0..60_i64)
            .map(|i| {
                let c = 1_200.0 + (i as f64) * 3.0;
                Candle {
                    timestamp: base_ts + i * 86_400,
                    open: c - 1.5,
                    high: c + 3.0,
                    low: c - 2.5,
                    close: c,
                    volume: 700_000_000.0,
                    date_label: String::new(),
                }
            })
            .collect();

        let (slots_6, rv_opt, reason_6) =
            compute_causal_market_slot_gearbox(Some(&vni_bull), Some(68.0));
        assert_eq!(slots_6, 6);
        assert!(rv_opt.is_some_and(|rv| rv <= 12.5));
        assert!(reason_6.contains("6 Slot"));

        let (slots_4, _, reason_4) =
            compute_causal_market_slot_gearbox(Some(&vni_bull), Some(58.0));
        assert_eq!(slots_4, 4);
        assert!(reason_4.contains("4 Slot"));

        let (slots_2, _, reason_2) =
            compute_causal_market_slot_gearbox(Some(&vni_bull), Some(48.0));
        assert_eq!(slots_2, 2);
        assert!(reason_2.contains("2 Slot"));

        let (slots_0_breadth, _, reason_0_b) =
            compute_causal_market_slot_gearbox(Some(&vni_bull), Some(39.0));
        assert_eq!(slots_0_breadth, 0);
        assert!(reason_0_b.contains("0 Slot"));

        // Downtrend VNINDEX (`Close < SMA50`) -> 0 slots even if breadth is high
        let vni_bear: Vec<Candle> = (0..60_i64)
            .map(|i| {
                let c = 1_350.0 - (i as f64) * 3.5;
                Candle {
                    timestamp: base_ts + i * 86_400,
                    open: c + 2.0,
                    high: c + 3.0,
                    low: c - 3.0,
                    close: c,
                    volume: 700_000_000.0,
                    date_label: String::new(),
                }
            })
            .collect();
        let (slots_0_vni, _, _) = compute_causal_market_slot_gearbox(Some(&vni_bear), Some(70.0));
        assert_eq!(slots_0_vni, 0);
    }

    #[test]
    fn single_symbol_unadjusted_heal_preserves_pit_breadth_for_slot_gearbox_hud_pill() {
        let mut cache = ScreenerRuntimeCache::default();
        let snap = build_universe_snapshot(
            Vec::new(),
            None,
            false,
            ScreenerDataSignature {
                d1_candles_watermark: "100:500".to_owned(),
                pit_bctc_watermark: "10:20:30".to_owned(),
                yumeko_db_mtime: 200,
            },
            1,
            None,
        );
        let expected_breadth = snap.pit_breadth_above_sma50_pct;
        assert!(expected_breadth.is_some());
        cache
            .universes
            .insert("ALL_VN::__LATEST__".to_owned(), Arc::new(snap));

        let fpt = SymbolKey::new("HOSE", "FPT").unwrap();
        cache.invalidate_single_symbol_preserving_breadth(&fpt);
        assert!(cache.universes.is_empty());
        assert_eq!(
            cached_pit_breadth_above_sma50_pct(&cache, None),
            expected_breadth,
            "HUD Pill slot gearbox breadth must survive single-symbol Unadjusted tail-desync heal"
        );

        cache.clear();
        assert_eq!(cached_pit_breadth_above_sma50_pct(&cache, None), None);
    }

    #[test]
    fn resolve_screener_symbol_taxonomy_maps_non_profile_symbols_for_stage2a_sector_filter() {
        // `ACC` is outside `QMV_SYMBOL_PROFILES` (`lookup_qmv_profile("ACC") == None`)
        assert!(lookup_qmv_profile("ACC").is_none());
        let (sg, sec) = resolve_screener_symbol_taxonomy("ACC", None, None, None);
        assert_eq!(sg, QmvSectorGroup::Group1FinancialLeverage);
        assert_eq!(sec, QmvSector::ConstructionSteel);

        // Persisted `ResolvedSymbol` ICB L4 (`8355`) overrides unknown ticker `NEWBANK`
        let persisted = (
            Some("8355".to_owned()),
            Some("Ngân hàng".to_owned()),
            None,
            None,
        );
        let (sg_b, sec_b) =
            resolve_screener_symbol_taxonomy("NEWBANK", None, Some(&persisted), None);
        assert_eq!(sg_b, QmvSectorGroup::Group1FinancialLeverage);
        assert_eq!(sec_b, QmvSector::Banking);

        // Blind-masked universe snapshot MUST leak `None` for `tactical_phase`, `minority_leakage_pct`, and `forensic_tier`
        let blind_bars: Vec<Candle> = (0..60_i64)
            .map(|i| Candle {
                timestamp: 1_735_689_600 + i * 86_400,
                open: 100.0 + (i as f64) * 0.2,
                high: 101.0 + (i as f64) * 0.2,
                low: 99.0 + (i as f64) * 0.2,
                close: 100.5 + (i as f64) * 0.2,
                volume: 500_000.0,
                date_label: String::new(),
            })
            .collect();
        let blind_snap = build_universe_snapshot(
            vec![UniverseSymbolSeriesItem {
                sym_key: SymbolKey::parse("BLIND:DRILL_01").unwrap(),
                description: "Blind Drill".to_owned(),
                candles: blind_bars,
                unadj_candles: Vec::new(),
                splits_sourced: Vec::new(),
                unadj_sourced: Vec::new(),
                eff_sg: QmvSectorGroup::Group2OperatingCycle,
                eff_sector: QmvSector::OtherCyclical,
                eff_mt: QmvMoneyTier::Dt2,
            }],
            None,
            true,
            ScreenerDataSignature {
                d1_candles_watermark: "1:60".to_owned(),
                pit_bctc_watermark: "0:0:0".to_owned(),
                yumeko_db_mtime: 0,
            },
            1,
            None,
        );
        assert!(blind_snap.tactical_phase.is_none());
        assert_eq!(blind_snap.entries.len(), 1);
        assert!(
            blind_snap.entries[0]
                .base_row
                .minority_leakage_pct
                .is_none()
        );
        assert!(blind_snap.entries[0].base_row.forensic_tier.is_none());

        // `v4.3.1`: Stepping Bar Replay out of Phase 4 into Phase 2 must NEVER apply a stale `Some(true)` Phase-4 RS20 override!
        let mk_tp = |kind: sumi_core::scanner::MarketTacticalPhaseKind| {
            let num = kind.phase_number();
            sumi_core::scanner::MarketTacticalPhaseSnapshotV1 {
                phase: kind,
                phase_code: kind.code().to_owned(),
                phase_number: num,
                phase_label_vi: kind.label_vi().to_owned(),
                gearbox_max_slots: if num == 4 { 2 } else { 4 },
                recommended_max_slots: if num == 4 { 2 } else { 4 },
                slot_nav_pct: 12.5,
                vni_above_sma50: true,
                pit_breadth_above_sma50_pct: if num == 4 { 38.0 } else { 62.0 },
                dt1_inflow_pct: 55.0,
                index_breadth_divergence: num == 4,
                guard_change_red_alert: false,
                post_distribution_bull_trap: false,
                lock_weak_rs20_default: num == 4,
                derivatives_s11_stance: "SELECTIVE_T0".to_owned(),
                priority_playbooks: vec!["sumi_v4_pa_vp_vpa".to_owned()],
                tactical_guidance_vi: "test".to_owned(),
                tactical_guardrails_vi: Vec::new(),
            }
        };
        let tp4 = mk_tp(sumi_core::scanner::MarketTacticalPhaseKind::Phase4NarrowPillarSideway);
        let tp2 = mk_tp(sumi_core::scanner::MarketTacticalPhaseKind::Phase2SelectiveExpansion);
        assert!(resolve_screener_phase4_weak_rs20_lock(
            None,
            false,
            120,
            Some(&tp4)
        ));
        assert!(!resolve_screener_phase4_weak_rs20_lock(
            Some(false),
            false,
            120,
            Some(&tp4)
        ));
        assert!(resolve_screener_phase4_weak_rs20_lock(
            Some(true),
            false,
            120,
            Some(&tp4)
        ));
        assert!(
            !resolve_screener_phase4_weak_rs20_lock(Some(true), false, 120, Some(&tp2)),
            "Stale Some(true) override when Replay steps out of Phase 4 into Phase 2 must immediately resolve to false"
        );
        assert!(!resolve_screener_phase4_weak_rs20_lock(
            Some(true),
            true,
            120,
            Some(&tp4)
        ));
    }

    #[test]
    fn phase2_s4_screener_auto_hides_3_qmv_baskets_when_yumeko_absent_and_gates_stale_5session_ttl()
    {
        let tmp = tempfile::tempdir().unwrap();
        let store = SqliteMarketStore::open(tmp.path().join("market.db")).unwrap();
        let absent_bridge = YumekoReadOnlyBridge::new(tmp.path().join("missing.sqlite"), None);
        let cache = std::sync::RwLock::new(ScreenerRuntimeCache::default());

        let sig_absent = ScreenerDataSignature {
            d1_candles_watermark: "1:0".to_owned(),
            pit_bctc_watermark: "0:0:0".to_owned(),
            yumeko_db_mtime: 0,
        };
        let aux_absent = load_or_build_aux_maps(
            &cache,
            &store,
            &absent_bridge,
            Some("2026-12-15"),
            None,
            &sig_absent,
        );
        assert!(aux_absent.yumeko_baskets.is_none());
        assert!(aux_absent.qmv_portfolio_set.is_empty());
        assert!(aux_absent.qmv_screener_set.is_empty());
        assert!(aux_absent.qmv_ideals_set.is_empty());

        let sample_bars: Vec<Candle> = (0..65_i64)
            .map(|i| Candle {
                timestamp: 1_760_000_000 + i * 86_400,
                open: 130_000.0 + (i as f64) * 250.0,
                high: 131_500.0 + (i as f64) * 250.0,
                low: 129_200.0 + (i as f64) * 250.0,
                close: 130_800.0 + (i as f64) * 250.0,
                volume: 1_200_000.0,
                date_label: String::new(),
            })
            .collect();
        let make_series = |ticker: &str| UniverseSymbolSeriesItem {
            sym_key: SymbolKey::parse(ticker).unwrap(),
            description: ticker.to_owned(),
            candles: sample_bars.clone(),
            unadj_candles: Vec::new(),
            splits_sourced: Vec::new(),
            unadj_sourced: Vec::new(),
            eff_sg: QmvSectorGroup::Group2OperatingCycle,
            eff_sector: QmvSector::OtherCyclical,
            eff_mt: QmvMoneyTier::Dt1,
        };

        let snap_absent = build_universe_snapshot(
            vec![make_series("HOSE:FPT"), make_series("HOSE:HPG")],
            Some(&aux_absent),
            false,
            sig_absent,
            1,
            None,
        );
        assert!(snap_absent.yumeko_baskets.is_none());
        assert!(
            snap_absent
                .entries
                .iter()
                .all(|e| !e.base_row.in_qmv_portfolio
                    && !e.base_row.in_qmv_screener
                    && !e.base_row.in_qmv_ideals)
        );

        // Now populate TempDir `yumeko-app.sqlite` with 3 Practical Baskets + fresh FPT (`2026-12-15`) + stale HPG (`2026-11-19`)
        let yumeko_db = tmp.path().join("yumeko-app.sqlite");
        {
            let yc = rusqlite::Connection::open(&yumeko_db).unwrap();
            yc.execute_batch(
                "CREATE TABLE qmv_compact_schemas (id TEXT PRIMARY KEY, body TEXT NOT NULL);
                 CREATE TABLE qmv_compact_rows (
                     family TEXT NOT NULL, entity TEXT, content_date TEXT, schema_ref TEXT NOT NULL, body TEXT NOT NULL, revision INTEGER DEFAULT 1
                 );
                 CREATE TABLE personal_portfolio_snapshots (
                     requested_as_of TEXT NOT NULL, effective_as_of TEXT NOT NULL, portfolio_json TEXT NOT NULL,
                     snapshot_sha256 TEXT NOT NULL, stored_at TEXT NOT NULL
                 );",
            )
            .unwrap();
            yc.execute(
                "INSERT INTO qmv_compact_schemas VALUES ('tm_v1', '{\"fields\":[\"TMC\",\"DSPI\",\"TradingScore\",\"TIENVAO_TODAY\",\"TIEN_DAO_CHIEU_TANG_T_PLUS\",\"PriceTrend\"]}')",
                [],
            )
            .unwrap();
            yc.execute(
                "INSERT INTO qmv_compact_rows VALUES ('technical_metrics', 'FPT', '2026-12-15', 'tm_v1', '{\"values\":[74.0, 48.0, 5.0, true, true, \"UP\"]}', 1)",
                [],
            )
            .unwrap();
            yc.execute(
                "INSERT INTO qmv_compact_rows VALUES ('technical_metrics', 'HPG', '2026-11-19', 'tm_v1', '{\"values\":[62.0, 45.0, 5.0, true, true, \"UP\"]}', 1)",
                [],
            )
            .unwrap();
            yc.execute(
                "INSERT INTO qmv_compact_rows VALUES ('screener', 'FPT', '2026-12-15', 'tm_v1', '{\"values\":[]}', 1)",
                [],
            )
            .unwrap();
            yc.execute(
                "INSERT INTO qmv_compact_rows VALUES ('trading_ideas', 'HPG', '2026-12-15', 'tm_v1', '{\"values\":[]}', 1)",
                [],
            )
            .unwrap();
            let pjson = r#"{"audited_holdings":[{"symbol":"FPT","quantity":"1500","avg_cost":"118500.00"}]}"#;
            yc.execute(
                "INSERT INTO personal_portfolio_snapshots VALUES ('2026-12-15', '2026-12-15', ?1, 'sha', '2026-12-15T09:00:00Z')",
                rusqlite::params![pjson],
            )
            .unwrap();
        }

        let present_bridge = YumekoReadOnlyBridge::new(yumeko_db, None);
        cache.write().unwrap().clear();
        let sig_present = ScreenerDataSignature {
            d1_candles_watermark: "1:0".to_owned(),
            pit_bctc_watermark: "0:0:0".to_owned(),
            yumeko_db_mtime: 2,
        };
        let aux_present = load_or_build_aux_maps(
            &cache,
            &store,
            &present_bridge,
            Some("2026-12-15"),
            None,
            &sig_present,
        );
        assert!(aux_present.yumeko_baskets.is_some());
        let snap_present = build_universe_snapshot(
            vec![make_series("HOSE:FPT"), make_series("HOSE:HPG")],
            Some(&aux_present),
            false,
            sig_present,
            1,
            None,
        );
        assert!(snap_present.yumeko_baskets.is_some());
        let fpt_row = &snap_present
            .entries
            .iter()
            .find(|e| e.sym_key.symbol == "FPT")
            .unwrap()
            .base_row;
        let hpg_row = &snap_present
            .entries
            .iter()
            .find(|e| e.sym_key.symbol == "HPG")
            .unwrap()
            .base_row;
        assert!(fpt_row.in_qmv_portfolio && fpt_row.in_qmv_screener && !fpt_row.in_qmv_ideals);
        assert!(fpt_row.qmv_real_money_in_today && fpt_row.qmv_real_fresh_5d);
        assert!(!hpg_row.in_qmv_portfolio && !hpg_row.in_qmv_screener && hpg_row.in_qmv_ideals);
        assert_eq!(hpg_row.qmv_real_tmc, Some(62.0));
        assert!(!hpg_row.qmv_real_fresh_5d);
        assert!(
            !hpg_row.qmv_real_money_in_today,
            "Stale >5-session HPG MUST NOT show qmv_real_money_in_today=true"
        );
    }

    #[test]
    fn v432_median20_liquidity_gate_blocks_single_spike_zombie_stocks_from_top_bb_v41() {
        // 65 bars: 64 bars of 500 CP/day (`200-900 CP` zombie) + 1 put-through spike of `1,200,000 CP` 5 bars ago!
        // Arithmetic Mean20 = `(19 * 500 + 1_200_000) / 20 = 60,475 >= 50,000` (used to leak!),
        // whereas Median20 = `500 < 50,000` -> `tradable_liq_ok = false`!
        let zombie_bars: Vec<Candle> = (0..65_i64)
            .map(|i| {
                let vol = if i == 59 { 1_200_000.0 } else { 500.0 };
                let p = 25_000.0 + (i as f64) * 80.0;
                Candle {
                    timestamp: 1_760_000_000 + i * 86_400,
                    open: p - 50.0,
                    high: p + 120.0,
                    low: p - 100.0,
                    close: p,
                    volume: vol,
                    date_label: String::new(),
                }
            })
            .collect();
        let liquid_bars: Vec<Candle> = (0..65_i64)
            .map(|i| {
                let p = 25_000.0 + (i as f64) * 80.0;
                Candle {
                    timestamp: 1_760_000_000 + i * 86_400,
                    open: p - 50.0,
                    high: p + 120.0,
                    low: p - 100.0,
                    close: p,
                    volume: 250_000.0,
                    date_label: String::new(),
                }
            })
            .collect();

        let snap = build_universe_snapshot(
            vec![
                UniverseSymbolSeriesItem {
                    sym_key: SymbolKey::parse("HOSE:ZMB").unwrap(),
                    description: "Zombie Stock".to_owned(),
                    candles: zombie_bars,
                    unadj_candles: Vec::new(),
                    splits_sourced: Vec::new(),
                    unadj_sourced: Vec::new(),
                    eff_sg: QmvSectorGroup::Group2OperatingCycle,
                    eff_sector: QmvSector::OtherCyclical,
                    eff_mt: QmvMoneyTier::Dt3,
                },
                UniverseSymbolSeriesItem {
                    sym_key: SymbolKey::parse("HOSE:LIQ").unwrap(),
                    description: "Liquid Stock".to_owned(),
                    candles: liquid_bars,
                    unadj_candles: Vec::new(),
                    splits_sourced: Vec::new(),
                    unadj_sourced: Vec::new(),
                    eff_sg: QmvSectorGroup::Group2OperatingCycle,
                    eff_sector: QmvSector::OtherCyclical,
                    eff_mt: QmvMoneyTier::Dt1,
                },
            ],
            None,
            false,
            ScreenerDataSignature {
                d1_candles_watermark: "2:130".to_owned(),
                pit_bctc_watermark: "0:0:0".to_owned(),
                yumeko_db_mtime: 0,
            },
            2,
            None,
        );

        let zmb = snap
            .entries
            .iter()
            .find(|e| e.sym_key.symbol == "ZMB")
            .unwrap();
        assert_eq!(zmb.base_row.avg_vol_20, Some(500.0));
        assert!(!zmb.base_row.tier1_flow_gate_pass);
        assert!(!zmb.v4_flipzone_dryup_ready);
        assert!(!zmb.base_row.native_bb_supply_dryup);
        assert!(!zmb.base_row.native_bb_stealth_accum);
        assert_eq!(zmb.base_row.native_bb_priority_score, 0.0);
        for (idx, cat) in SIGNAL_CATALOG.iter().enumerate() {
            if matches!(
                cat.id,
                "sumi_v4.tier1_flow_gate"
                    | "sumi_v4.native_bb_supply_dryup"
                    | "sumi_v4.native_bb_stealth_accum"
                    | "sumi_v4.m2_breakout_2_3_lvn"
                    | "sumi_v4.m3_flipzone_retest_2a2"
            ) {
                assert_ne!(
                    zmb.catalog_points[idx].bool_value,
                    Some(true),
                    "Zombie stock MUST NOT fire {}",
                    cat.id
                );
            }
        }

        let liq = snap
            .entries
            .iter()
            .find(|e| e.sym_key.symbol == "LIQ")
            .unwrap();
        assert_eq!(liq.base_row.avg_vol_20, Some(250_000.0));
        assert!(liq.base_row.native_bb_priority_score > 0.0);
    }

    #[test]
    fn v433_triple_watermark_screener_cache_and_accent_insensitive_sector_search() {
        let tmp = tempfile::tempdir().unwrap();
        let store = SqliteMarketStore::open(tmp.path().join("market.db")).unwrap();
        let yumeko_path = tmp.path().join("yumeko.sqlite");
        let bridge = YumekoReadOnlyBridge::new(yumeko_path.clone(), None);
        let cache = std::sync::RwLock::new(ScreenerRuntimeCache::default());

        let sig0 = compute_screener_data_signature(&store, &bridge, None);
        let aux0 = load_or_build_aux_maps(&cache, &store, &bridge, None, None, &sig0);
        let aux0_hit = load_or_build_aux_maps(&cache, &store, &bridge, None, None, &sig0);
        assert!(
            Arc::ptr_eq(&aux0, &aux0_hit),
            "Matching triple watermark must hit CachedScreenerAuxMaps"
        );

        // 1. Upserting a 1D bar advances `d1_candles_watermark` -> invalidates aux_maps
        let vcb_key = SymbolKey::parse("HOSE:VCB").unwrap();
        let vcb_d1 = SeriesKey::new(&vcb_key, Interval::D1, Adjustment::Splits);
        store
            .upsert_bars(
                &vcb_d1,
                &[sumi_data::OhlcvBar::new(
                    1_760_000_000_000,
                    90_000.0,
                    91_000.0,
                    89_500.0,
                    90_500.0,
                    1_500_000.0,
                )],
                "tradingview",
                Some(false),
            )
            .unwrap();
        let sig1 = compute_screener_data_signature(&store, &bridge, None);
        assert_ne!(sig0.d1_candles_watermark, sig1.d1_candles_watermark);
        let aux1 = load_or_build_aux_maps(&cache, &store, &bridge, None, None, &sig1);
        assert!(!Arc::ptr_eq(&aux0, &aux1));

        // 2. Upserting a PIT BCTC row advances `pit_bctc_watermark` -> invalidates aux_maps
        store
            .upsert_pit_quarterly_fundamentals(&[sumi_data::PitQuarterlyFundamentalRecord {
                exchange: "HOSE".to_owned(),
                symbol: "VCB".to_owned(),
                fiscal_year: 2024,
                fiscal_quarter: 2,
                fye_month: Some(12),
                period_end_ms: 1_719_705_600_000,
                published_at_ms: None,
                public_visible_ts_ms: 0,
                eps_ttm: Some(5_200.0),
                eps_yoy_pct: Some(14.0),
                roe_pct: Some(21.5),
                net_profit_yoy_pct: Some(14.0),
                dilution_pct: Some(0.0),
                source: "test".to_owned(),
                updated_at_ms: 1_760_000_100_000,
            }])
            .unwrap();
        let sig2 = compute_screener_data_signature(&store, &bridge, None);
        assert_ne!(sig1.pit_bctc_watermark, sig2.pit_bctc_watermark);
        let aux2 = load_or_build_aux_maps(&cache, &store, &bridge, None, None, &sig2);
        assert!(!Arc::ptr_eq(&aux1, &aux2));

        // 3. Touching `yumeko.sqlite` advances `yumeko_db_mtime` -> invalidates aux_maps
        std::fs::write(&yumeko_path, b"").unwrap();
        let sig3 = compute_screener_data_signature(&store, &bridge, None);
        assert_ne!(sig2.yumeko_db_mtime, sig3.yumeko_db_mtime);
        let aux3 = load_or_build_aux_maps(&cache, &store, &bridge, None, None, &sig3);
        assert!(!Arc::ptr_eq(&aux2, &aux3));

        // 4. Verify `search_haystack_norm` matches accentless `"ngan hang"` on Banking symbols
        let sample_bars: Vec<Candle> = (0..65_i64)
            .map(|i| Candle {
                timestamp: 1_760_000_000 + i * 86_400,
                open: 90_000.0 + (i as f64) * 100.0,
                high: 91_000.0 + (i as f64) * 100.0,
                low: 89_500.0 + (i as f64) * 100.0,
                close: 90_500.0 + (i as f64) * 100.0,
                volume: 1_200_000.0,
                date_label: String::new(),
            })
            .collect();
        let snap = build_universe_snapshot(
            vec![UniverseSymbolSeriesItem {
                sym_key: vcb_key,
                description: "Vietcombank".to_owned(),
                candles: sample_bars,
                unadj_candles: Vec::new(),
                splits_sourced: Vec::new(),
                unadj_sourced: Vec::new(),
                eff_sg: QmvSectorGroup::Group1FinancialLeverage,
                eff_sector: QmvSector::Banking,
                eff_mt: QmvMoneyTier::Dt1,
            }],
            None,
            false,
            sig3,
            1,
            None,
        );
        assert_eq!(snap.entries.len(), 1);
        assert!(snap.entries[0].search_haystack_norm.contains("ngan hang"));
    }
}
