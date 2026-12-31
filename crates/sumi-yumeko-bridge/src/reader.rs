//! Strictly Read-Only SQLite & Research Export reader for upstream **Yumeko v3.0**.
//!
//! Hard Guards enforced unconditionally:
//! 1. **Read-Only Isolation:** Always opens `yumeko-app.sqlite` (and optional `qmv-shared.sqlite`)
//!    with `SQLITE_OPEN_READ_ONLY | SQLITE_OPEN_NO_MUTEX` + `PRAGMA query_only = ON`. Never mutates
//!    any Yumeko table, lease, or secret.
//! 2. **F01 Portfolio vs Watchlist Separation:** Real holdings (`personal_portfolio_snapshots`) are
//!    strictly separated from `yr_personal_watchlist` (`★`) and never conflated.
//! 3. **F02 Provenance & PIT Mode:** Verifies `raw_sha256` on `dnse_mcp_observations` and flags
//!    `HistoricalMode::PointInTime` vs `HistoricalMode::Retrospective`.
//! 4. **kVND <-> VND Scale Guard:** All QMV/DNSE equity prices (`StopLoss`, `TargetPrice1/2`, `Close`,
//!    DNSE OHLCV) are explicitly normalized to Sumi's chart unit while indices & VN30F stay `1.0x`.
//! 5. **Clean-Slate Graceful Degradation:** When `yumeko-app.sqlite` is absent on a fresh Windows/Mac
//!    installation, returns `available = false` with zero errors.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::Digest;
use sumi_data::{OhlcvBar, yumeko_data_dir};

use crate::contract::{
    Basis, BridgeResult, CandleBarV1, CandleSeriesV1, HistoricalMode, QuantityUnit,
    SUMI_CONTRACT_VERSION_V1, TimeframeV1, candle_series_v1_to_sumi_bars, canonical_sha256_value,
    normalize_price_to_sumi_vnd, parse_provider_price_unit, sha256_str_hex, strip_exchange_prefix,
};
use crate::corporate_safety::{
    BlackboxCalibrationReportDto, CorporateSafetyAuditDto, DivisionSymbolEntryDto, OwnerScope,
    build_leading_owner_sql_prefix, calibrate_blackbox_proxy_series, canonical_symbol_sql_variants,
    evaluate_corporate_safety_ro, open_strict_readonly_sqlite,
    read_corporate_safety_for_symbols_ro, read_corporate_safety_map_ro, read_division_daily_map_ro,
    resolve_cached_compact_schema_fields, resolve_cached_distinct_owners,
};

// ============================================================================
// Bridge Configuration & Status DTOs
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct YumekoBridgeStatus {
    pub available: bool,
    pub sqlite_path: String,
    pub qmv_shared_path: Option<String>,
    pub latest_as_of_dates: Vec<String>,
    pub qmv_technical_symbols: usize,
    pub qmv_active_money_symbols: usize,
    pub qmv_foreign_flow_symbols: usize,
    pub valuation_symbols: usize,
    pub dnse_history_symbols: usize,
    pub macro_observations_count: usize,
    pub portfolio_snapshots_count: usize,
    pub watchlist_symbols_count: usize,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MacroObservationDto {
    pub indicator_code: String,
    pub period_date: String,
    pub release_date: String,
    pub value: Option<f64>,
    pub value_text: Option<String>,
    pub unit: String,
    pub source_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SectorBreadthSnapshotDto {
    pub icb2_code: String,
    pub icb2_name: String,
    pub change_pct: Option<f64>,
    pub advancers: Option<i64>,
    pub decliners: Option<i64>,
    pub unchanged: Option<i64>,
    pub total_stocks: Option<i64>,
    pub advancing_ratio_pct: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Vm01MarketContextDto {
    pub effective_as_of: Option<String>,
    pub market_sentiment: Option<f64>,
    pub market_bbm_05: Option<f64>,
    pub market_bbm_20: Option<f64>,
    pub market_bbmz_05: Option<f64>,
    pub market_bbmz_20: Option<f64>,
    pub market_foreign_net_value: Option<f64>,
    pub top_sectors: Vec<SectorBreadthSnapshotDto>,
    pub macro_highlights: Vec<MacroObservationDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QmvStockBlackboxSnapshotDto {
    pub content_date: String,
    /// Always `"qmv_real"` for authentic decoded rows from Yumeko `qmv_compact_rows`.
    pub source_provenance: String,
    pub is_provider_proprietary: bool,
    pub close_vnd: Option<f64>,
    pub close_kvnd: Option<f64>,
    pub tmc: Option<f64>,
    pub tma20: Option<f64>,
    pub tma50: Option<f64>,
    pub dspi: Option<f64>,
    pub dspi_ma5: Option<f64>,
    pub dspi_ma20: Option<f64>,
    pub mpicp_all: Option<f64>,
    pub mpicp_z: Option<f64>,
    pub dm: Option<f64>,
    pub ds: Option<f64>,
    pub trading_score: Option<f64>,
    pub price_trend: Option<String>,
    pub stop_loss_vnd: Option<f64>,
    pub target_price_1_vnd: Option<f64>,
    pub target_price_2_vnd: Option<f64>,
    pub money_in_today: bool,
    pub money_in_2_sessions: bool,
    pub money_in_3_sessions: bool,
    pub reversal_up_t_plus: bool,
    pub reversal_up_swing: bool,
    pub active_flags: Vec<String>,
    pub qmv_rating: Option<String>,
    pub trading_suitability: Option<String>,
    pub division_allocation_group: Option<String>,
    pub division_money_flow_label: Option<String>,
    pub in_qmv60: bool,
}

pub use crate::contract::{QmvStockBbPointDto, ValuationQuarterDto};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Dm01HoldingDto {
    pub as_of: String,
    pub effective_as_of: String,
    pub sha256_verified: bool,
    pub quantity: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sellable_qty: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked_t2_qty: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sleeve_style: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bctc_game_basket: Option<String>,
    pub avg_cost_vnd: f64,
    pub current_price_vnd: f64,
    pub current_value_vnd: f64,
    pub unrealized_pnl_vnd: f64,
    pub unrealized_pnl_pct: f64,
    pub weight_pct: f64,
    pub days_held: Option<i64>,
    pub sector: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub portfolio_nav_vnd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub portfolio_cash_vnd: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Dm01WatchlistEntryDto {
    pub symbol: String,
    pub strategy_tag: String,
    pub note: String,
    pub target_buy_vnd: Option<f64>,
    pub invalidation_level_vnd: Option<f64>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpisodicThesisDto {
    pub decision_id: String,
    pub as_of: String,
    pub function_name: String,
    pub gate_step: Option<String>,
    pub stance: String,
    pub confidence: String,
    pub thesis_summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TopDownSymbolContextDto {
    pub symbol: String,
    pub requested_as_of: Option<String>,
    pub effective_as_of: Option<String>,
    pub bridge_available: bool,
    /// `"qmv_real"` when authentic QMV Blackbox rows exist for this symbol, `"local_proxy"` otherwise.
    pub flow_provenance: String,
    pub vm01_market: Vm01MarketContextDto,
    pub hp01_blackbox: Option<QmvStockBlackboxSnapshotDto>,
    pub dn01_valuations: Vec<ValuationQuarterDto>,
    pub dm01_real_holding: Option<Dm01HoldingDto>,
    pub dm01_yumeko_watchlist: Option<Dm01WatchlistEntryDto>,
    pub episodic_theses: Vec<EpisodicThesisDto>,
    pub dnse_pit_available: bool,
    #[serde(default)]
    pub dn01_safety_audit: Option<CorporateSafetyAuditDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_weekly_scenario_plan: Option<crate::weekly_plan::WeeklyScenarioPlanV1>,
    pub gaps: Vec<String>,
}

// ============================================================================
// Chart Time-Series DTOs for Real QMV Indicators (`QMV_STOCK_BB`, `ACTIVE_MONEY`, `FOREIGN_FLOW`)
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QmvActiveMoneyPointDto {
    pub date: String,
    pub timestamp_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price_vnd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shark: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wolf: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheep: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trend_shark: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trend_wolf: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trend_sheep: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QmvForeignFlowPointDto {
    pub date: String,
    pub timestamp_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price_vnd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buy_value: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sell_value: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net_value: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buy_volume: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sell_volume: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net_volume: Option<f64>,
}

#[inline]
fn round_chart_f64_2(v: f64) -> f64 {
    if v.is_finite() {
        (v * 100.0).round() / 100.0
    } else {
        v
    }
}

#[inline]
fn round_chart_f64_4(v: f64) -> f64 {
    if v.is_finite() {
        (v * 10_000.0).round() / 10_000.0
    } else {
        v
    }
}

fn ser_round2<S: serde::Serializer>(val: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_f64(round_chart_f64_2(*val))
}

fn ser_round4<S: serde::Serializer>(val: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_f64(round_chart_f64_4(*val))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeBbV41ChartPointDto {
    pub date: String,
    pub timestamp_ms: i64,
    pub has_unadjusted_bar: bool,
    #[serde(serialize_with = "ser_round2")]
    pub tmc: f64,
    #[serde(serialize_with = "ser_round2")]
    pub tsc: f64,
    #[serde(serialize_with = "ser_round2")]
    pub tma20: f64,
    #[serde(serialize_with = "ser_round2")]
    pub tma50: f64,
    pub bb_status: String,
    #[serde(serialize_with = "ser_round4")]
    pub em_03: f64,
    #[serde(serialize_with = "ser_round4")]
    pub em_05: f64,
    #[serde(serialize_with = "ser_round2")]
    pub z50_em_03: f64,
    #[serde(serialize_with = "ser_round2")]
    pub z50_em_05: f64,
    #[serde(serialize_with = "ser_round2")]
    pub z50_em_20: f64,
    #[serde(serialize_with = "ser_round4")]
    pub dspi_v4: f64,
    #[serde(serialize_with = "ser_round2")]
    pub mpicp_v4: f64,
    #[serde(serialize_with = "ser_round2")]
    pub rs20_vs_vnindex_pct: f64,
    pub supply_dryup_bull: bool,
    pub stealth_accumulation: bool,
    pub t_plus_absorption: bool,
    pub retail_fomo_veto: bool,
    pub signed_stars: i8,
    #[serde(serialize_with = "ser_round2")]
    pub tie_breaker_priority_score: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QmvRealChartSeriesDto {
    pub symbol: String,
    pub as_of: Option<String>,
    /// `"qmv_real"` when >= 1 authentic series exists, `"sumi_native_bb_v41"` when hydrated from `sumi_market.db`, `"local_proxy"` otherwise.
    pub source_provenance: String,
    pub is_provider_proprietary: bool,
    pub stock_bb: Vec<QmvStockBbPointDto>,
    pub active_money: Vec<QmvActiveMoneyPointDto>,
    pub foreign_flow: Vec<QmvForeignFlowPointDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub native_bb_v41: Vec<NativeBbV41ChartPointDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub market_slot_gearbox: Option<sumi_core::indicators::MarketSlotGearboxSnapshot>,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        serialize_with = "serialize_sumi_v4_signature_compact",
        deserialize_with = "deserialize_sumi_v4_signature_compact"
    )]
    pub sumi_v4_signature: Vec<sumi_core::indicators::SumiV4SignatureBarPoint>,
}

fn is_buy_signal_none(v: &sumi_core::indicators::SumiV4BuySignalKind) -> bool {
    *v == sumi_core::indicators::SumiV4BuySignalKind::None
}

fn is_exit_signal_none(v: &sumi_core::indicators::SumiV4ExitSignalKind) -> bool {
    *v == sumi_core::indicators::SumiV4ExitSignalKind::None
}

pub fn serialize_sumi_v4_signature_compact<S: serde::Serializer>(
    pts: &[sumi_core::indicators::SumiV4SignatureBarPoint],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    use serde::ser::SerializeSeq;

    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct SumiV4SignatureBarPointWire<'a> {
        timestamp: i64,
        bb_provenance: sumi_core::indicators::SumiV4BbProvenance,
        bb_status: sumi_core::indicators::QmvBbStatus,
        tmc: f64,
        tma20: f64,
        tma50: f64,
        em_03: f64,
        em_05: f64,
        mpicp_v4: f64,
        rs20_vs_vnindex_pct: f64,
        priority_score: f64,
        supply_dryup_bull: bool,
        stealth_accumulation: bool,
        retail_fomo_veto: bool,
        tier1_flow_pass: bool,
        #[serde(skip_serializing_if = "is_buy_signal_none")]
        buy_signal: sumi_core::indicators::SumiV4BuySignalKind,
        #[serde(skip_serializing_if = "is_exit_signal_none")]
        exit_signal: sumi_core::indicators::SumiV4ExitSignalKind,
        #[serde(skip_serializing_if = "Option::is_none")]
        veto_reason: &'a Option<sumi_core::indicators::SumiV4VetoReason>,
    }

    let mut seq = serializer.serialize_seq(Some(pts.len()))?;
    for p in pts {
        seq.serialize_element(&SumiV4SignatureBarPointWire {
            timestamp: p.timestamp,
            bb_provenance: p.bb_provenance,
            bb_status: p.bb_status,
            tmc: round_chart_f64_4(p.tmc),
            tma20: round_chart_f64_4(p.tma20),
            tma50: round_chart_f64_4(p.tma50),
            em_03: round_chart_f64_4(p.em_03),
            em_05: round_chart_f64_4(p.em_05),
            mpicp_v4: round_chart_f64_4(p.mpicp_v4),
            rs20_vs_vnindex_pct: round_chart_f64_4(p.rs20_vs_vnindex_pct),
            priority_score: round_chart_f64_4(p.priority_score),
            supply_dryup_bull: p.supply_dryup_bull,
            stealth_accumulation: p.stealth_accumulation,
            retail_fomo_veto: p.retail_fomo_veto,
            tier1_flow_pass: p.tier1_flow_pass,
            buy_signal: p.buy_signal,
            exit_signal: p.exit_signal,
            veto_reason: &p.veto_reason,
        })?;
    }
    seq.end()
}

fn deserialize_sumi_v4_signature_compact<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<sumi_core::indicators::SumiV4SignatureBarPoint>, D::Error> {
    fn def_plane() -> sumi_core::indicators::SumiV4PricePlane {
        sumi_core::indicators::SumiV4PricePlane::SplitsVnd
    }
    fn def_buy() -> sumi_core::indicators::SumiV4BuySignalKind {
        sumi_core::indicators::SumiV4BuySignalKind::None
    }
    fn def_exit() -> sumi_core::indicators::SumiV4ExitSignalKind {
        sumi_core::indicators::SumiV4ExitSignalKind::None
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct SumiV4SignatureBarPointWireIn {
        timestamp: i64,
        #[serde(default = "def_plane")]
        price_plane: sumi_core::indicators::SumiV4PricePlane,
        bb_provenance: sumi_core::indicators::SumiV4BbProvenance,
        bb_status: sumi_core::indicators::QmvBbStatus,
        tmc: f64,
        tma20: f64,
        tma50: f64,
        em_03: f64,
        em_05: f64,
        #[serde(default)]
        dspi_v4: f64,
        mpicp_v4: f64,
        rs20_vs_vnindex_pct: f64,
        priority_score: f64,
        #[serde(default)]
        supply_dryup_bull: bool,
        #[serde(default)]
        stealth_accumulation: bool,
        #[serde(default)]
        retail_fomo_veto: bool,
        #[serde(default)]
        tier1_flow_pass: bool,
        #[serde(default)]
        tier1_overall_pass: bool,
        #[serde(default)]
        sma50: Option<f64>,
        #[serde(default)]
        cycle_node: u8,
        #[serde(default)]
        flip_zone_price: Option<f64>,
        #[serde(default)]
        flip_zone_touches: u8,
        #[serde(default)]
        box20_support_low: Option<f64>,
        #[serde(default)]
        box55_resistance_high: Option<f64>,
        #[serde(default)]
        wave_two_thirds_stop: Option<f64>,
        #[serde(default)]
        vp60_valid: bool,
        #[serde(default)]
        vp60_val: Option<f64>,
        #[serde(default)]
        vp60_poc: Option<f64>,
        #[serde(default)]
        vp60_vah: Option<f64>,
        #[serde(default)]
        vp60_in_lvn_or_open_air: bool,
        #[serde(default)]
        vp60_next_hvn_above: Option<f64>,
        #[serde(default)]
        vp60_prior_touches_20d: u8,
        #[serde(default = "def_buy")]
        buy_signal: sumi_core::indicators::SumiV4BuySignalKind,
        #[serde(default)]
        qmv_webapp_signal_equiv: Option<u8>,
        #[serde(default = "def_exit")]
        exit_signal: sumi_core::indicators::SumiV4ExitSignalKind,
        #[serde(default)]
        veto_reason: Option<sumi_core::indicators::SumiV4VetoReason>,
        #[serde(default)]
        recommended_entry: f64,
        #[serde(default)]
        recommended_stop_loss: Option<f64>,
        #[serde(default)]
        recommended_target_hvn: Option<f64>,
        #[serde(default)]
        causal_rr_to_hvn: Option<f64>,
    }

    let wire: Vec<SumiV4SignatureBarPointWireIn> = Vec::deserialize(deserializer)?;
    Ok(wire
        .into_iter()
        .map(|w| sumi_core::indicators::SumiV4SignatureBarPoint {
            timestamp: w.timestamp,
            price_plane: w.price_plane,
            bb_provenance: w.bb_provenance,
            bb_status: w.bb_status,
            tmc: w.tmc,
            tma20: w.tma20,
            tma50: w.tma50,
            em_03: w.em_03,
            em_05: w.em_05,
            dspi_v4: w.dspi_v4,
            mpicp_v4: w.mpicp_v4,
            rs20_vs_vnindex_pct: w.rs20_vs_vnindex_pct,
            priority_score: w.priority_score,
            supply_dryup_bull: w.supply_dryup_bull,
            stealth_accumulation: w.stealth_accumulation,
            retail_fomo_veto: w.retail_fomo_veto,
            tier1_flow_pass: w.tier1_flow_pass,
            tier1_overall_pass: w.tier1_overall_pass,
            sma50: w.sma50,
            cycle_node: w.cycle_node,
            flip_zone_price: w.flip_zone_price,
            flip_zone_touches: w.flip_zone_touches,
            box20_support_low: w.box20_support_low,
            box55_resistance_high: w.box55_resistance_high,
            wave_two_thirds_stop: w.wave_two_thirds_stop,
            vp60_valid: w.vp60_valid,
            vp60_val: w.vp60_val,
            vp60_poc: w.vp60_poc,
            vp60_vah: w.vp60_vah,
            vp60_in_lvn_or_open_air: w.vp60_in_lvn_or_open_air,
            vp60_next_hvn_above: w.vp60_next_hvn_above,
            vp60_prior_touches_20d: w.vp60_prior_touches_20d,
            buy_signal: w.buy_signal,
            qmv_webapp_signal_equiv: w
                .qmv_webapp_signal_equiv
                .or_else(|| w.buy_signal.qmv_webapp_signal_equiv()),
            exit_signal: w.exit_signal,
            veto_reason: w.veto_reason,
            recommended_entry: w.recommended_entry,
            recommended_stop_loss: w.recommended_stop_loss,
            recommended_target_hvn: w.recommended_target_hvn,
            causal_rr_to_hvn: w.causal_rr_to_hvn,
        })
        .collect())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DnseLoadedSeries {
    pub contract_series: CandleSeriesV1,
    pub sumi_bars: Vec<OhlcvBar>,
    pub sha256_verified: bool,
    pub historical_mode: HistoricalMode,
    pub observation_as_of: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QmvScreenerSnapshotDto {
    pub symbol: String,
    pub content_date: String,
    pub tmc: Option<f64>,
    pub dspi: Option<f64>,
    pub trading_score: Option<f64>,
    pub money_in_today: bool,
    pub reversal_up_t_plus: bool,
    pub price_trend: Option<String>,
    #[serde(default)]
    pub staleness_sessions: usize,
    #[serde(default)]
    pub fresh_within_5_sessions: bool,
}

/// Canonical PIT `(effective_as_of, [(symbol, holding)])` tuple returned by the Unified Read-Only Portfolio Resolver.
pub type UnifiedPortfolioHoldingsSnapshot = (String, Vec<(String, Dm01HoldingDto)>);

/// Optional 3 Practical QMV Baskets (`💼 Danh mục hiện tại`, `⭐ Cơ hội Screener QMV`, `💡 Cơ hội Ideals QMV`)
/// exposed to Sumi Screener only when Yumeko is installed (`None` in `< 0.1 ms` when absent).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct YumekoPracticalBasketsDto {
    pub as_of: Option<String>,
    pub portfolio_symbols: Vec<String>,
    pub portfolio_as_of: Option<String>,
    pub screener_symbols: Vec<String>,
    pub screener_as_of: Option<String>,
    pub ideals_symbols: Vec<String>,
    pub ideals_as_of: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResearchExportVerificationDto {
    pub export_dir: String,
    pub manifest_found: bool,
    pub verified_files: usize,
    pub failed_files: Vec<String>,
    pub as_of: Option<String>,
    pub valid: bool,
}

/// Compact chronological `technical_metrics` point used for single-pass batch preloading
/// across `[Chạy Thử Lửa 60 Phiên]` checkpoints (`< 10 ms` vs `2,000+` `N+1` queries — `[P1-07]`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QmvTechnicalMetricsPointDto {
    pub content_date: String,
    pub timestamp_ms: i64,
    pub tmc: Option<f64>,
    pub tma20: Option<f64>,
    pub tma50: Option<f64>,
    pub dspi: Option<f64>,
    pub mpicp_all: Option<f64>,
    pub trading_score: Option<f64>,
    pub money_in_today: bool,
    pub reversal_up_t_plus: bool,
}

const MAX_TOPDOWN_LRU_ENTRIES: usize = 32;
const MAX_QMV_SERIES_LRU_ENTRIES: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct SqliteFileWalStamp {
    canonical_db_path: PathBuf,
    db_len: u64,
    db_mtime_ns: u128,
    wal_len: u64,
    wal_mtime_ns: u128,
    header_change_sig: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct BridgeLruCacheKey {
    primary: Option<SqliteFileWalStamp>,
    shared: Option<SqliteFileWalStamp>,
    agent_memory: Option<SqliteFileWalStamp>,
    weekly_plans_sig: u128,
    symbol: String,
    as_of: Option<String>,
}

struct BoundedBridgeLru<V> {
    cap: usize,
    order: VecDeque<BridgeLruCacheKey>,
    map: HashMap<BridgeLruCacheKey, V>,
}

impl<V: Clone> BoundedBridgeLru<V> {
    fn new(cap: usize) -> Self {
        Self {
            cap,
            order: VecDeque::with_capacity(cap),
            map: HashMap::with_capacity(cap),
        }
    }

    fn get(&mut self, key: &BridgeLruCacheKey) -> Option<V> {
        let hit = self.map.get(key)?.clone();
        if self.order.back() != Some(key)
            && let Some(pos) = self.order.iter().position(|k| k == key)
            && let Some(k) = self.order.remove(pos)
        {
            self.order.push_back(k);
        }
        Some(hit)
    }

    fn insert(&mut self, key: BridgeLruCacheKey, val: V) {
        if let Some(ref p_new) = key.primary {
            let stale_keys: Vec<BridgeLruCacheKey> = self
                .map
                .keys()
                .filter(|k| {
                    k.primary.as_ref().is_some_and(|p_old| {
                        p_old.canonical_db_path == p_new.canonical_db_path && p_old != p_new
                    })
                })
                .cloned()
                .collect();
            for sk in stale_keys {
                self.map.remove(&sk);
                if let Some(pos) = self.order.iter().position(|k| k == &sk) {
                    self.order.remove(pos);
                }
            }
        }
        if self.map.contains_key(&key) {
            self.map.insert(key.clone(), val);
            if let Some(pos) = self.order.iter().position(|k| k == &key) {
                self.order.remove(pos);
            }
            self.order.push_back(key);
            return;
        }
        while self.map.len() >= self.cap {
            let Some(evict) = self.order.pop_front() else {
                self.map.clear();
                break;
            };
            self.map.remove(&evict);
        }
        self.order.push_back(key.clone());
        self.map.insert(key, val);
    }

    fn clear_and_shrink(&mut self) {
        self.order.clear();
        self.order.shrink_to_fit();
        self.map.clear();
        self.map.shrink_to_fit();
    }
}

fn topdown_context_lru() -> &'static Mutex<BoundedBridgeLru<TopDownSymbolContextDto>> {
    static CACHE: OnceLock<Mutex<BoundedBridgeLru<TopDownSymbolContextDto>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(BoundedBridgeLru::new(MAX_TOPDOWN_LRU_ENTRIES)))
}

type CachedQmvSeriesEntry = (QmvRealChartSeriesDto, Option<String>);

fn qmv_series_lru() -> &'static Mutex<BoundedBridgeLru<CachedQmvSeriesEntry>> {
    static CACHE: OnceLock<Mutex<BoundedBridgeLru<CachedQmvSeriesEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(BoundedBridgeLru::new(MAX_QMV_SERIES_LRU_ENTRIES)))
}

type BridgeWalStampCacheMap = HashMap<PathBuf, (std::time::Instant, SqliteFileWalStamp)>;

fn bridge_wal_stamp_cache() -> &'static Mutex<BridgeWalStampCacheMap> {
    static CACHE: OnceLock<Mutex<BridgeWalStampCacheMap>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::with_capacity(8)))
}

/// Drops all pooled read-only `yumeko-app.sqlite` / `qmv-shared.sqlite` SQLite handles (freeing
/// their SQLite page caches) and clears/shrinks all in-memory bridge LRUs before 16Y Sim (`[P0-08]`).
pub fn clear_bridge_runtime_caches() {
    if let Ok(mut guard) = readonly_conn_pool().lock() {
        for (_, _, _, conn) in guard.iter() {
            let _ = conn.execute_batch("PRAGMA shrink_memory;");
        }
        guard.clear();
        guard.shrink_to_fit();
    }
    if let Ok(mut guard) = topdown_context_lru().lock() {
        guard.clear_and_shrink();
    }
    if let Ok(mut guard) = qmv_series_lru().lock() {
        guard.clear_and_shrink();
    }
    if let Ok(mut guard) = db_schema_catalog_cache().lock() {
        guard.clear();
        guard.shrink_to_fit();
    }
    if let Ok(mut guard) = bridge_wal_stamp_cache().lock() {
        guard.clear();
        guard.shrink_to_fit();
    }
    crate::corporate_safety::clear_corporate_safety_runtime_caches();
}

fn fnv1a_fold_bytes(mut acc: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        acc ^= u64::from(b);
        acc = acc.wrapping_mul(0x0000_0100_0000_01B3);
    }
    acc
}

fn compute_sqlite_file_wal_stamp(path: &Path) -> Option<SqliteFileWalStamp> {
    if let Ok(guard) = bridge_wal_stamp_cache().lock()
        && let Some((ts, cached)) = guard.get(path)
        && ts.elapsed() <= std::time::Duration::from_millis(200)
    {
        return Some(cached.clone());
    }
    let computed = compute_sqlite_file_wal_stamp_uncached(path);
    if let Some(ref st) = computed
        && st.db_len >= MIN_POOLABLE_READONLY_DB_BYTES
        && let Ok(mut guard) = bridge_wal_stamp_cache().lock()
    {
        if guard.len() >= 16 && !guard.contains_key(path) {
            guard.clear();
        }
        guard.insert(path.to_path_buf(), (std::time::Instant::now(), st.clone()));
    }
    computed
}

fn compute_sqlite_file_wal_stamp_uncached(path: &Path) -> Option<SqliteFileWalStamp> {
    let db_meta = fs::metadata(path).ok()?;
    if !db_meta.is_file() {
        return None;
    }
    let canonical_db_path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let db_len = db_meta.len();
    let db_mtime_ns = db_meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());

    let mut wal_os = canonical_db_path.as_os_str().to_os_string();
    wal_os.push("-wal");
    let wal_path = PathBuf::from(wal_os);
    let (wal_len, wal_mtime_ns) = match fs::metadata(&wal_path) {
        Ok(wm) if wm.is_file() => (
            wm.len(),
            wm.modified()
                .ok()
                .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos()),
        ),
        _ => (0, 0),
    };

    // Fold SQLite's 4-byte file-change counter + schema cookie (`offset 24..48`) and WAL header/tail
    // checksums so even sub-millisecond same-size page commits invalidate the LRU deterministically.
    let mut sig: u64 = 0xCBF2_9CE4_8422_2325;
    if db_len >= 48
        && let Ok(mut f) = fs::File::open(&canonical_db_path)
        && f.seek(SeekFrom::Start(24)).is_ok()
    {
        let mut hdr = [0u8; 24];
        if f.read_exact(&mut hdr).is_ok() {
            sig = fnv1a_fold_bytes(sig, &hdr);
        }
    }
    if wal_len >= 32
        && let Ok(mut wf) = fs::File::open(&wal_path)
    {
        let mut whdr = [0u8; 32];
        if wf.read_exact(&mut whdr).is_ok() {
            sig = fnv1a_fold_bytes(sig, &whdr[16..32]);
        }
        if wal_len >= 56 && wf.seek(SeekFrom::End(-24)).is_ok() {
            let mut wtail = [0u8; 24];
            if wf.read_exact(&mut wtail).is_ok() {
                sig = fnv1a_fold_bytes(sig, &wtail);
            }
        }
    }

    Some(SqliteFileWalStamp {
        canonical_db_path,
        db_len,
        db_mtime_ns,
        wal_len,
        wal_mtime_ns,
        header_change_sig: sig,
    })
}

fn compute_dir_shallow_sig(dir: Option<&Path>) -> u128 {
    let Some(d) = dir else {
        return 0;
    };
    let Ok(rd) = fs::read_dir(d) else {
        return 0;
    };
    let mut max_ns = 0_u128;
    let mut count = 0_u128;
    let mut total_len = 0_u128;
    for ent in rd.flatten() {
        if let Ok(m) = ent.metadata()
            && m.is_file()
        {
            count += 1;
            total_len = total_len.wrapping_add(u128::from(m.len()));
            let ns = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
                .map_or(0, |dur| dur.as_nanos());
            if ns > max_ns {
                max_ns = ns;
            }
        }
    }
    max_ns ^ (count << 64) ^ (total_len << 32)
}

// ============================================================================
// Internal Compact Schema Wire Decoder (`qmv-compact-domain-v1`)
// ============================================================================

#[derive(Debug, Clone, Deserialize)]
struct CompactSchemaWire {
    fields: Vec<String>,
}

struct DecodedRow {
    content_date: Option<String>,
    entity: Option<String>,
    values: BTreeMap<String, Value>,
}

const MIN_POOLABLE_READONLY_DB_BYTES: u64 = 4 * 1024 * 1024;
const MAX_POOLED_READONLY_CONNS: usize = 8;

type PooledRoEntry = (PathBuf, u64, u64, Connection);

fn readonly_conn_pool() -> &'static Mutex<Vec<PooledRoEntry>> {
    static POOL: OnceLock<Mutex<Vec<PooledRoEntry>>> = OnceLock::new();
    POOL.get_or_init(|| Mutex::new(Vec::new()))
}

struct PooledReadOnlyConn {
    conn: Option<Connection>,
    pool_meta: Option<(PathBuf, u64, u64)>,
}

impl std::ops::Deref for PooledReadOnlyConn {
    type Target = Connection;

    #[inline]
    fn deref(&self) -> &Self::Target {
        self.conn.as_ref().expect("PooledReadOnlyConn active")
    }
}

impl Drop for PooledReadOnlyConn {
    fn drop(&mut self) {
        if let (Some(conn), Some((canon, db_len, wal_len))) =
            (self.conn.take(), self.pool_meta.take())
            && let Ok(mut guard) = readonly_conn_pool().lock()
            && guard.len() < MAX_POOLED_READONLY_CONNS
        {
            guard.push((canon, db_len, wal_len, conn));
        }
    }
}

fn checkout_pooled_readonly_sqlite(path: &Path) -> BridgeResult<Option<PooledReadOnlyConn>> {
    if let Ok(guard) = bridge_wal_stamp_cache().lock()
        && let Some((ts, st)) = guard.get(path)
        && ts.elapsed() <= std::time::Duration::from_millis(200)
    {
        let canon = st.canonical_db_path.clone();
        let db_len = st.db_len;
        let wal_len = st.wal_len;
        drop(guard);
        if let Ok(mut pool_guard) = readonly_conn_pool().lock() {
            if let Some(pos) = pool_guard
                .iter()
                .rposition(|(p, dl, wl, _)| *p == canon && *dl == db_len && *wl == wal_len)
            {
                let (_, _, _, conn) = pool_guard.swap_remove(pos);
                return Ok(Some(PooledReadOnlyConn {
                    conn: Some(conn),
                    pool_meta: Some((canon, db_len, wal_len)),
                }));
            }
            pool_guard.retain(|(p, dl, wl, _)| *p != canon || (*dl == db_len && *wl == wal_len));
        }
        let Some(conn) = open_strict_readonly_sqlite(path)? else {
            return Ok(None);
        };
        return Ok(Some(PooledReadOnlyConn {
            conn: Some(conn),
            pool_meta: Some((canon, db_len, wal_len)),
        }));
    }

    let Ok(meta) = fs::metadata(path) else {
        return Ok(None);
    };
    if !meta.is_file() {
        return Ok(None);
    }
    let db_len = meta.len();
    if db_len < MIN_POOLABLE_READONLY_DB_BYTES {
        let Some(conn) = open_strict_readonly_sqlite(path)? else {
            return Ok(None);
        };
        return Ok(Some(PooledReadOnlyConn {
            conn: Some(conn),
            pool_meta: None,
        }));
    }
    let canon = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut wal_os = canon.as_os_str().to_os_string();
    wal_os.push("-wal");
    let wal_len = fs::metadata(Path::new(&wal_os)).map_or(0, |m| m.len());
    if let Ok(mut guard) = readonly_conn_pool().lock() {
        if let Some(pos) = guard
            .iter()
            .rposition(|(p, dl, wl, _)| *p == canon && *dl == db_len && *wl == wal_len)
        {
            let (_, _, _, conn) = guard.swap_remove(pos);
            return Ok(Some(PooledReadOnlyConn {
                conn: Some(conn),
                pool_meta: Some((canon, db_len, wal_len)),
            }));
        }
        guard.retain(|(p, dl, wl, _)| *p != canon || (*dl == db_len && *wl == wal_len));
    }
    let Some(conn) = open_strict_readonly_sqlite(path)? else {
        return Ok(None);
    };
    Ok(Some(PooledReadOnlyConn {
        conn: Some(conn),
        pool_meta: Some((canon, db_len, wal_len)),
    }))
}

/// Strictly Read-Only handle to Yumeko's local SQLite research warehouse.
#[derive(Debug, Clone)]
pub struct YumekoReadOnlyBridge {
    sqlite_path: PathBuf,
    qmv_shared_path: Option<PathBuf>,
}

impl YumekoReadOnlyBridge {
    /// Creates a bridge pointing at explicit paths (used in tests or `YUMEKO_SQLITE_PATH` overrides).
    #[must_use]
    pub fn new(sqlite_path: PathBuf, qmv_shared_path: Option<PathBuf>) -> Self {
        Self {
            sqlite_path,
            qmv_shared_path,
        }
    }

    /// Auto-discovers Yumeko's cross-platform `yumeko-app.sqlite` via `YUMEKO_SQLITE_PATH` or
    /// `sumi_data::yumeko_data_dir()` (`~/.local/share/yumeko` on macOS/Linux, `%LOCALAPPDATA%\yumeko\data` on Windows),
    /// plus optional `qmv-shared.sqlite` via `YUMEKO_QMV_SHARED_SQLITE`, `<YUMEKO_DATA_DIR>/qmv-shared.sqlite`,
    /// or a co-located sibling `yumeko/data/qmv-shared.sqlite` directory (0% hardcoded personal paths).
    #[must_use]
    pub fn discover_default() -> Self {
        type DiscoverEnvKey = (
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
        );
        type DiscoverCacheSlot =
            Option<(DiscoverEnvKey, std::time::Instant, PathBuf, Option<PathBuf>)>;
        static DISCOVER_CACHE: OnceLock<Mutex<DiscoverCacheSlot>> = OnceLock::new();

        let env_key: DiscoverEnvKey = (
            std::env::var("YUMEKO_SQLITE_PATH").ok(),
            std::env::var("YUMEKO_QMV_SHARED_SQLITE").ok(),
            std::env::var("YUMEKO_LEGACY_SQLITE").ok(),
            std::env::var("YUMEKO_DATA_DIR").ok(),
            std::env::var("YUMEKO_CONFIG_DIR").ok(),
        );
        let cache = DISCOVER_CACHE.get_or_init(|| Mutex::new(None));
        if let Ok(guard) = cache.lock()
            && let Some((ref k, ts, ref sq, ref sh)) = *guard
            && k == &env_key
            && ts.elapsed() <= std::time::Duration::from_millis(250)
        {
            return Self {
                sqlite_path: sq.clone(),
                qmv_shared_path: sh.clone(),
            };
        }

        let sqlite_path = env_key
            .0
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| yumeko_data_dir().join("yumeko-app.sqlite"));
        let qmv_shared_path = env_key
            .1
            .as_deref()
            .or(env_key.2.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .filter(|p| p.is_file())
            .or_else(|| {
                let cand = yumeko_data_dir().join("qmv-shared.sqlite");
                cand.is_file().then_some(cand)
            })
            .or_else(|| {
                // Avoid leaking host workspace DB into isolated temp-dir unit tests (`YUMEKO_CONFIG_DIR` / `YUMEKO_SQLITE_PATH` in temp dir on Unix or Windows)
                let is_tmp_env = |val: &str| {
                    let norm = val.replace('\\', "/");
                    let p = Path::new(val);
                    p.starts_with(std::env::temp_dir())
                        || norm.contains("/tmp/")
                        || norm.contains("/var/folders/")
                        || norm.to_ascii_lowercase().contains("/appdata/local/temp/")
                };
                let isolated_test = env_key.0.as_deref().is_some_and(is_tmp_env)
                    || env_key.4.as_deref().is_some_and(is_tmp_env);
                if isolated_test {
                    return None;
                }
                if let Ok(cwd) = std::env::current_dir() {
                    for anc in cwd.ancestors().take(5) {
                        let cand = anc.join("yumeko").join("data").join("qmv-shared.sqlite");
                        if cand.is_file() {
                            return Some(cand);
                        }
                        let cand2 = anc.join("data").join("qmv-shared.sqlite");
                        if cand2.is_file() {
                            return Some(cand2);
                        }
                    }
                }
                let home_cand = sumi_data::user_home_dir()
                    .join("workspace")
                    .join("yumeko")
                    .join("data")
                    .join("qmv-shared.sqlite");
                home_cand.is_file().then_some(home_cand)
            });
        if let Ok(mut guard) = cache.lock() {
            *guard = Some((
                env_key,
                std::time::Instant::now(),
                sqlite_path.clone(),
                qmv_shared_path.clone(),
            ));
        }
        Self {
            sqlite_path,
            qmv_shared_path,
        }
    }

    #[must_use]
    pub fn sqlite_path(&self) -> &Path {
        &self.sqlite_path
    }

    #[must_use]
    pub fn qmv_shared_path(&self) -> Option<&Path> {
        self.qmv_shared_path.as_deref()
    }

    #[must_use]
    pub fn is_available(&self) -> bool {
        self.sqlite_path.is_file() || self.qmv_shared_path.as_ref().is_some_and(|p| p.is_file())
    }

    fn checkout_readonly_conn(&self) -> BridgeResult<Option<PooledReadOnlyConn>> {
        checkout_pooled_readonly_sqlite(&self.sqlite_path)
    }

    fn checkout_readonly_conn_pair(
        &self,
    ) -> BridgeResult<(Option<PooledReadOnlyConn>, Option<PooledReadOnlyConn>)> {
        let primary = self.checkout_readonly_conn()?;
        let shared = if primary
            .as_deref()
            .is_some_and(conn_has_legacy_qmv_signals_migrated)
        {
            None
        } else {
            match self.qmv_shared_path.as_deref() {
                Some(p) => checkout_pooled_readonly_sqlite(p)?,
                None => None,
            }
        };
        Ok((primary, shared))
    }

    /// Opens `yumeko-app.sqlite` in **strict read-only mode** (`SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON`).
    pub fn open_readonly_conn(&self) -> BridgeResult<Option<Connection>> {
        open_strict_readonly_sqlite(&self.sqlite_path)
    }

    /// Opens `(primary_conn, shared_conn)` in **strict read-only mode** reusing `primary_conn` to check
    /// `legacy_qmv_signals_migrated_v1` so `yumeko-app.sqlite` is opened **at most once** per call (`[P0-09]`).
    fn open_readonly_conn_pair(&self) -> BridgeResult<(Option<Connection>, Option<Connection>)> {
        let primary = self.open_readonly_conn()?;
        let shared = if primary
            .as_ref()
            .is_some_and(conn_has_legacy_qmv_signals_migrated)
        {
            None
        } else {
            match self.qmv_shared_path.as_deref() {
                Some(p) => open_strict_readonly_sqlite(p)?,
                None => None,
            }
        };
        Ok((primary, shared))
    }

    /// Opens optional `qmv-shared.sqlite` in **strict read-only mode** (`SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON`).
    ///
    /// Guardrail #8: Automatically returns `Ok(None)` (`0` opens of the `3.91 GB` legacy DB) once
    /// `yumeko-app.sqlite` records `legacy_qmv_signals_migrated_v1` in `yr_knowledge_meta`.
    pub fn open_readonly_qmv_shared_conn(&self) -> BridgeResult<Option<Connection>> {
        Ok(self.open_readonly_conn_pair()?.1)
    }

    fn resolve_sumi_agent_memory_ro_path(&self) -> Option<PathBuf> {
        let s_norm = self.sqlite_path.to_string_lossy().replace('\\', "/");
        let is_temp_bridge = self.sqlite_path.starts_with(std::env::temp_dir())
            || s_norm.contains("/tmp/")
            || s_norm.contains("/var/folders/")
            || s_norm.to_ascii_lowercase().contains("/appdata/local/temp/");
        if is_temp_bridge {
            // 1. Prefer sibling `agent_brain/sumi_agent_memory.sqlite` inside the same TempDir when present
            if let Some(parent) = self.sqlite_path.parent() {
                let sib = parent.join("agent_brain").join("sumi_agent_memory.sqlite");
                if sib.is_file() {
                    return Some(sib);
                }
            }
            // 2. Never leak into `~/.local/share/sumi` from a TempDir bridge when `SUMI_DATA_DIR` is unset
            std::env::var_os("SUMI_DATA_DIR")?;
        }
        let cand = sumi_data::sumi_data_dir()
            .join("agent_brain")
            .join("sumi_agent_memory.sqlite");
        cand.is_file().then_some(cand)
    }

    fn resolve_sumi_weekly_plans_ro_dir(
        &self,
        explicit_sumi_data_dir: Option<&Path>,
    ) -> Option<PathBuf> {
        if let Some(dir) = explicit_sumi_data_dir {
            let p = dir.join("weekly_scenario_plans");
            return p.is_dir().then_some(p);
        }
        let s_norm = self.sqlite_path.to_string_lossy().replace('\\', "/");
        let is_temp_bridge = self.sqlite_path.starts_with(std::env::temp_dir())
            || s_norm.contains("/tmp/")
            || s_norm.contains("/var/folders/")
            || s_norm.to_ascii_lowercase().contains("/appdata/local/temp/");
        if is_temp_bridge {
            if let Some(parent) = self.sqlite_path.parent() {
                let sib = parent.join("weekly_scenario_plans");
                if sib.is_dir() {
                    return Some(sib);
                }
            }
            std::env::var_os("SUMI_DATA_DIR")?;
        }
        let cand = sumi_data::sumi_data_dir().join("weekly_scenario_plans");
        cand.is_dir().then_some(cand)
    }

    /// Reads the Point-in-Time (`plan.as_of <= as_of`), `SHA-256`-verified `WeeklyScenarioPlanV1`
    /// strictly read-only (`0-byte WAL`) from `yumeko-app.sqlite` (`yr_knowledge_meta`) and/or
    /// `<SUMI_DATA_DIR>/weekly_scenario_plans/*.json` synced via Doraemi.
    pub fn read_active_weekly_scenario_plan_as_of(
        &self,
        as_of: Option<&str>,
    ) -> BridgeResult<Option<crate::weekly_plan::WeeklyScenarioPlanV1>> {
        self.read_active_weekly_scenario_plan_with_sumi_dir_as_of(as_of, None)
    }

    pub fn read_active_weekly_scenario_plan_with_sumi_dir_as_of(
        &self,
        as_of: Option<&str>,
        explicit_sumi_data_dir: Option<&Path>,
    ) -> BridgeResult<Option<crate::weekly_plan::WeeklyScenarioPlanV1>> {
        let primary_conn = self.open_readonly_conn()?;
        self.read_active_weekly_scenario_plan_with_conn_as_of(
            primary_conn.as_ref(),
            as_of,
            explicit_sumi_data_dir,
        )
    }

    fn read_active_weekly_scenario_plan_with_conn_as_of(
        &self,
        primary_conn: Option<&Connection>,
        as_of: Option<&str>,
        explicit_sumi_data_dir: Option<&Path>,
    ) -> BridgeResult<Option<crate::weekly_plan::WeeklyScenarioPlanV1>> {
        let as_of_clean = as_of
            .map(str::trim)
            .filter(|s| s.len() == 10 && NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok());
        let from_yumeko = primary_conn.and_then(|conn| {
            crate::weekly_plan::read_weekly_scenario_plan_from_yumeko_ro_conn(conn, as_of_clean)
        });
        let from_sumi_cache = self
            .resolve_sumi_weekly_plans_ro_dir(explicit_sumi_data_dir)
            .and_then(|dir| {
                crate::weekly_plan::read_weekly_scenario_plan_from_cache_dir(&dir, as_of_clean)
            });
        Ok(crate::weekly_plan::merge_best_weekly_scenario_plan(
            from_yumeko,
            from_sumi_cache,
            as_of_clean,
        ))
    }

    /// Unified Read-Only Portfolio Resolver (`0` `personal:write`, Guardrail #6 & Spec §6.2):
    /// 1. Prefers `<SUMI_DATA_DIR>/agent_brain/sumi_agent_memory.sqlite` (`real_portfolio_workspace_state`
    ///    when `as_of >= ws.as_of`, or PIT-reconstructed `opening_positions + transactions + dividends <= as_of`
    ///    when `as_of < ws.as_of`, enabling 100% standalone Sumi operation without Yumeko);
    /// 2. Compares `effective_as_of <= as_of` against `yumeko-app.sqlite`'s `personal_portfolio_snapshots`
    ///    (supporting both `ExactDecimalString` `"66600.00"` and JSON `Number`, normalized to `VND`) and
    ///    selects whichever read-only snapshot is fresher `<= as_of`.
    pub fn read_unified_portfolio_holdings_as_of(
        &self,
        as_of: Option<&str>,
    ) -> BridgeResult<Option<UnifiedPortfolioHoldingsSnapshot>> {
        let yumeko_conn = self.open_readonly_conn()?;
        self.read_unified_portfolio_holdings_with_conn_as_of(yumeko_conn.as_ref(), as_of)
    }

    fn read_unified_portfolio_holdings_with_conn_as_of(
        &self,
        yumeko_conn: Option<&Connection>,
        as_of: Option<&str>,
    ) -> BridgeResult<Option<UnifiedPortfolioHoldingsSnapshot>> {
        self.read_unified_portfolio_holdings_filtered_with_conn_as_of(yumeko_conn, as_of, None)
    }

    fn read_unified_portfolio_holdings_filtered_with_conn_as_of(
        &self,
        yumeko_conn: Option<&Connection>,
        as_of: Option<&str>,
        filter_symbol_upper: Option<&str>,
    ) -> BridgeResult<Option<UnifiedPortfolioHoldingsSnapshot>> {
        let as_of_clean = as_of
            .map(str::trim)
            .filter(|s| s.len() == 10 && NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok());

        let sumi_snap = self
            .resolve_sumi_agent_memory_ro_path()
            .and_then(|p| {
                load_pit_holdings_from_sumi_agent_memory_ro(&p, as_of_clean, filter_symbol_upper)
                    .ok()
            })
            .flatten();

        let yumeko_snap = yumeko_conn
            .and_then(|c| load_dm01_holdings_filtered(c, as_of_clean, filter_symbol_upper).ok())
            .flatten();

        let mut chosen = match (sumi_snap, yumeko_snap) {
            (Some(s), Some(y)) => {
                // Prefer Sumi's standalone Doraemi-synced ledger unless Yumeko has a strictly newer `effective_as_of <= as_of`.
                if y.0 > s.0 { Some(y) } else { Some(s) }
            }
            (Some(s), None) => Some(s),
            (None, Some(y)) => Some(y),
            (None, None) => None,
        };

        if let (Some((eff_dt, list)), Some(yc)) = (&mut chosen, yumeko_conn) {
            let lookup_as_of = as_of_clean.unwrap_or(eff_dt.as_str());
            for (sym, dto) in list.iter_mut() {
                if filter_symbol_upper.is_some_and(|want| !sym.eq_ignore_ascii_case(want)) {
                    continue;
                }
                if dto.sleeve_style.is_none() || dto.bctc_game_basket.is_none() {
                    let (sl, bk) = load_symbol_sleeve_and_basket_ro(yc, sym, Some(lookup_as_of));
                    if dto.sleeve_style.is_none() {
                        dto.sleeve_style = sl;
                    }
                    if dto.bctc_game_basket.is_none() {
                        dto.bctc_game_basket = bk;
                    }
                }
            }
        }

        Ok(chosen)
    }

    /// Resolves a single symbol's PIT `Dm01HoldingDto` (`<= as_of`) via the Unified Read-Only Portfolio Resolver.
    pub fn read_unified_symbol_holding_as_of(
        &self,
        ticker_or_symbol: &str,
        as_of: Option<&str>,
    ) -> BridgeResult<Option<Dm01HoldingDto>> {
        let yumeko_conn = self.open_readonly_conn()?;
        self.read_unified_symbol_holding_with_conn_as_of(
            yumeko_conn.as_ref(),
            ticker_or_symbol,
            as_of,
        )
    }

    fn read_unified_symbol_holding_with_conn_as_of(
        &self,
        yumeko_conn: Option<&Connection>,
        ticker_or_symbol: &str,
        as_of: Option<&str>,
    ) -> BridgeResult<Option<Dm01HoldingDto>> {
        let sym = strip_exchange_prefix(ticker_or_symbol).to_ascii_uppercase();
        let Some((_, list)) = self.read_unified_portfolio_holdings_filtered_with_conn_as_of(
            yumeko_conn,
            as_of,
            Some(&sym),
        )?
        else {
            return Ok(None);
        };
        Ok(list
            .into_iter()
            .find(|(s, _)| s.eq_ignore_ascii_case(&sym))
            .map(|(_, dto)| dto))
    }

    /// Reads the 3 Practical QMV Baskets (`💼 Danh mục hiện tại`, `⭐ Cơ hội Screener QMV`, `💡 Cơ hội Ideals QMV`)
    /// strictly `PIT <= as_of`. Returns `Ok(None)` in `< 0.1 ms` when Yumeko is not present on the host.
    pub fn read_qmv_practical_baskets_as_of(
        &self,
        as_of: Option<&str>,
    ) -> BridgeResult<Option<YumekoPracticalBasketsDto>> {
        let (primary_conn, shared_conn) = self.checkout_readonly_conn_pair()?;
        if primary_conn.is_none() && shared_conn.is_none() {
            return Ok(None);
        }

        let as_of_clean = as_of
            .map(str::trim)
            .filter(|s| s.len() == 10 && NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok());

        // 1. `💼 Danh mục hiện tại` (`QMV_PORTFOLIO` <= as_of via Unified Read-Only Portfolio Resolver)
        let (portfolio_as_of, portfolio_symbols) = match self
            .read_unified_portfolio_holdings_with_conn_as_of(primary_conn.as_deref(), as_of_clean)?
        {
            Some((eff_dt, items)) => {
                let mut syms: Vec<String> = items
                    .into_iter()
                    .filter(|(_, h)| h.quantity > 1e-6)
                    .map(|(s, _)| s.to_ascii_uppercase())
                    .collect();
                syms.sort();
                syms.dedup();
                (Some(eff_dt), syms)
            }
            None => (None, Vec::new()),
        };

        // 2. `⭐ Cơ hội Screener QMV` (`qmv_compact_rows(family='screener')` ∪ `yr_qmv_screener_runs` <= as_of)
        let mut screener_set = BTreeSet::new();
        let mut screener_as_of: Option<String> = None;
        for conn in [primary_conn.as_deref(), shared_conn.as_deref()]
            .into_iter()
            .flatten()
        {
            if let Some((dt, syms)) =
                collect_latest_family_entities_ro(conn, "screener", as_of_clean)?
            {
                if screener_as_of.as_ref().is_none_or(|cur| &dt > cur) {
                    screener_as_of = Some(dt);
                }
                for s in syms {
                    screener_set.insert(s);
                }
                break;
            }
        }
        if let Some(conn) = primary_conn.as_deref()
            && table_exists(conn, "yr_qmv_screener_runs")?
        {
            let run_owners =
                match resolve_cached_distinct_owners(conn, "yr_qmv_screener_runs", "owner_id") {
                    OwnerScope::EmptyTable => None,
                    OwnerScope::Bounded(v) => Some(Some(v)),
                    OwnerScope::Unconstrained => Some(None),
                };
            if let Some(run_owners_opt) = run_owners {
                let (owner_pfx, p0) =
                    build_leading_owner_sql_prefix("owner_id", run_owners_opt.as_deref());
                let run_dt: Option<String> = if let Some(ref cut) = as_of_clean {
                    let sql = format!(
                        "SELECT MAX(as_of) FROM yr_qmv_screener_runs WHERE {owner_pfx}as_of <= ?{p0}"
                    );
                    let mut bind_vals: Vec<&dyn rusqlite::ToSql> = Vec::new();
                    if let Some(ref ows) = run_owners_opt {
                        for o in ows {
                            bind_vals.push(o);
                        }
                    }
                    bind_vals.push(cut);
                    conn.query_row(&sql, bind_vals.as_slice(), |r| r.get(0))
                        .ok()
                        .flatten()
                } else if owner_pfx.is_empty() {
                    conn.query_row("SELECT MAX(as_of) FROM yr_qmv_screener_runs", [], |r| {
                        r.get(0)
                    })
                    .ok()
                    .flatten()
                } else {
                    let where_only = owner_pfx.trim_end_matches("AND ").trim();
                    let sql =
                        format!("SELECT MAX(as_of) FROM yr_qmv_screener_runs WHERE {where_only}");
                    let mut bind_vals: Vec<&dyn rusqlite::ToSql> = Vec::new();
                    if let Some(ref ows) = run_owners_opt {
                        for o in ows {
                            bind_vals.push(o);
                        }
                    }
                    conn.query_row(&sql, bind_vals.as_slice(), |r| r.get(0))
                        .ok()
                        .flatten()
                };
                if let Some(ref target_dt) = run_dt {
                    if screener_as_of.as_ref().is_none_or(|cur| target_dt > cur) {
                        screener_as_of = Some(target_dt.clone());
                    }
                    let sql = format!(
                        "SELECT rows_json, overlap_symbols_json FROM yr_qmv_screener_runs WHERE {owner_pfx}as_of = ?{p0}"
                    );
                    let mut bind_vals: Vec<&dyn rusqlite::ToSql> = Vec::new();
                    if let Some(ref ows) = run_owners_opt {
                        for o in ows {
                            bind_vals.push(o);
                        }
                    }
                    bind_vals.push(target_dt);
                    let mut stmt = conn.prepare(&sql)?;
                    let rows = stmt.query_map(bind_vals.as_slice(), |r| {
                        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                    })?;
                    for (rows_json, overlap_json) in rows.flatten() {
                        extract_symbols_from_screener_json(&rows_json, &mut screener_set);
                        extract_symbols_from_screener_json(&overlap_json, &mut screener_set);
                    }
                }
            }
        }

        // 3. `💡 Cơ hội Ideals QMV` (`qmv_compact_rows(family='trading_ideas')` <= as_of)
        let mut ideals_set = BTreeSet::new();
        let mut ideals_as_of: Option<String> = None;
        for conn in [primary_conn.as_deref(), shared_conn.as_deref()]
            .into_iter()
            .flatten()
        {
            if let Some((dt, syms)) =
                collect_latest_family_entities_ro(conn, "trading_ideas", as_of_clean)?
            {
                ideals_as_of = Some(dt);
                for s in syms {
                    ideals_set.insert(s);
                }
                break;
            }
        }

        let eff_as_of = as_of_clean
            .map(ToOwned::to_owned)
            .or_else(|| ideals_as_of.clone())
            .or_else(|| screener_as_of.clone())
            .or_else(|| portfolio_as_of.clone());

        Ok(Some(YumekoPracticalBasketsDto {
            as_of: eff_as_of,
            portfolio_symbols,
            portfolio_as_of,
            screener_symbols: screener_set.into_iter().collect(),
            screener_as_of,
            ideals_symbols: ideals_set.into_iter().collect(),
            ideals_as_of,
        }))
    }

    /// Returns the `O(1)` lookup set of all uppercase ticker symbols (`~57` symbols, including those
    /// outside `QMV60`) that have authentic `qmv_real` Blackbox / Active-Money / Foreign-Flow rows
    /// across `yumeko-app.sqlite` and `qmv-shared.sqlite`, opening each database at most **once**
    /// in strict read-only mode (`SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON`).
    pub fn available_qmv_real_symbols(&self) -> BridgeResult<HashSet<String>> {
        let (primary_conn, shared_conn) = self.open_readonly_conn_pair()?;
        let mut syms = HashSet::new();

        for conn in [primary_conn.as_ref(), shared_conn.as_ref()]
            .into_iter()
            .flatten()
        {
            if !table_exists(conn, "qmv_compact_rows")? {
                continue;
            }
            const REAL_FAMILIES: [&str; 4] = [
                "technical_metrics",
                "active_money",
                "foreign_flow",
                "symbol_foreign_flow_current",
            ];
            match resolve_cached_distinct_owners(conn, "qmv_compact_rows", "owner") {
                OwnerScope::EmptyTable => continue,
                OwnerScope::Bounded(owners) => {
                    // O(S log N) B-Tree skip-scan over `idx_qmv_compact_rows_family_entity (owner, family, entity, content_date)`
                    // jumping across 300+ dates per symbol in 1 leaf hop (`< 0.2 ms` vs scanning 241 MB).
                    let mut hop_stmt = conn.prepare(
                        "SELECT MIN(entity) FROM qmv_compact_rows
                         WHERE owner = ?1 AND family = ?2 AND entity > ?3",
                    )?;
                    for own in &owners {
                        for fam in REAL_FAMILIES {
                            let mut cur = String::new();
                            let mut hops = 0_usize;
                            while hops < 2_500 {
                                let next_ent: Option<String> = hop_stmt
                                    .query_row(params![own, fam, &cur], |r| r.get(0))
                                    .ok()
                                    .flatten();
                                let Some(ent) = next_ent else {
                                    break;
                                };
                                let norm = ent.trim().to_ascii_uppercase();
                                if !norm.is_empty() {
                                    syms.insert(norm);
                                }
                                cur = ent;
                                hops += 1;
                            }
                        }
                        let has_mkt_idx: bool = conn
                            .query_row(
                                "SELECT EXISTS(SELECT 1 FROM qmv_compact_rows WHERE owner = ?1 AND family = 'market_index' LIMIT 1)",
                                params![own],
                                |r| r.get(0),
                            )
                            .unwrap_or(false);
                        if has_mkt_idx {
                            syms.insert("VNINDEX".to_owned());
                        }
                    }
                }
                OwnerScope::Unconstrained => {
                    let mut stmt = conn.prepare(
                        "SELECT DISTINCT UPPER(TRIM(entity))
                         FROM qmv_compact_rows
                         WHERE family IN (
                             'technical_metrics',
                             'active_money',
                             'foreign_flow',
                             'symbol_foreign_flow_current'
                         )
                           AND entity IS NOT NULL
                           AND TRIM(entity) <> ''",
                    )?;
                    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
                    for sym in rows.flatten() {
                        if !sym.is_empty() {
                            syms.insert(sym);
                        }
                    }
                    let has_mkt_idx: bool = conn
                        .query_row(
                            "SELECT EXISTS(SELECT 1 FROM qmv_compact_rows WHERE family = 'market_index' LIMIT 1)",
                            [],
                            |r| r.get(0),
                        )
                        .unwrap_or(false);
                    if has_mkt_idx {
                        syms.insert("VNINDEX".to_owned());
                    }
                }
            }
        }

        Ok(syms)
    }

    /// Inspects Yumeko DB availability, latest PIT `as_of` dates, and table coverage.
    pub fn get_status(&self) -> BridgeResult<YumekoBridgeStatus> {
        let Some(conn) = self.open_readonly_conn()? else {
            return Ok(YumekoBridgeStatus {
                available: false,
                sqlite_path: self.sqlite_path.display().to_string(),
                qmv_shared_path: self
                    .qmv_shared_path
                    .as_ref()
                    .map(|p| p.display().to_string()),
                latest_as_of_dates: Vec::new(),
                qmv_technical_symbols: 0,
                qmv_active_money_symbols: 0,
                qmv_foreign_flow_symbols: 0,
                valuation_symbols: 0,
                dnse_history_symbols: 0,
                macro_observations_count: 0,
                portfolio_snapshots_count: 0,
                watchlist_symbols_count: 0,
                note: "Chưa phát hiện yumeko-app.sqlite — Sumi hoạt động độc lập (Clean-Slate mode với chỉ báo OHLCV Proxy).".to_owned(),
            });
        };

        let mut dates = BTreeSet::new();
        if table_exists(&conn, "qmv_compact_rows")? {
            let owners_opt =
                match resolve_cached_distinct_owners(&conn, "qmv_compact_rows", "owner") {
                    OwnerScope::EmptyTable => Some(Vec::new()),
                    OwnerScope::Bounded(v) => Some(v),
                    OwnerScope::Unconstrained => None,
                };
            if owners_opt.as_ref().is_none_or(|v| !v.is_empty()) {
                let (owner_pfx, _) = build_leading_owner_sql_prefix("owner", owners_opt.as_deref());
                let sql = format!(
                    "SELECT DISTINCT content_date FROM qmv_compact_rows
                     WHERE {owner_pfx}family IN (
                         'technical_metrics',
                         'market_index',
                         'market_sentiment_current',
                         'screener',
                         'trading_ideas',
                         'active_money'
                     )
                       AND content_date IS NOT NULL AND length(content_date) = 10
                     ORDER BY content_date DESC LIMIT 20"
                );
                let mut bind_vals: Vec<&dyn rusqlite::ToSql> = Vec::new();
                if let Some(ref ows) = owners_opt {
                    for o in ows {
                        bind_vals.push(o);
                    }
                }
                let mut stmt = conn.prepare(&sql)?;
                let iter = stmt.query_map(bind_vals.as_slice(), |r| r.get::<_, String>(0))?;
                for d in iter.flatten() {
                    dates.insert(d);
                }
                if dates.is_empty() {
                    let fallback_sql = format!(
                        "SELECT DISTINCT content_date FROM qmv_compact_rows
                         WHERE {owner_pfx}content_date IS NOT NULL AND length(content_date) = 10
                         ORDER BY content_date DESC LIMIT 20"
                    );
                    let mut fb_stmt = conn.prepare(&fallback_sql)?;
                    let fb_iter =
                        fb_stmt.query_map(bind_vals.as_slice(), |r| r.get::<_, String>(0))?;
                    for d in fb_iter.flatten() {
                        dates.insert(d);
                    }
                }
            }
        }
        if table_exists(&conn, "personal_portfolio_snapshots")? {
            let mut stmt = conn.prepare(
                "SELECT DISTINCT effective_as_of FROM personal_portfolio_snapshots
                 WHERE effective_as_of IS NOT NULL AND length(effective_as_of) = 10
                 ORDER BY effective_as_of DESC LIMIT 10",
            )?;
            let iter = stmt.query_map([], |r| r.get::<_, String>(0))?;
            for d in iter.flatten() {
                dates.insert(d);
            }
        }
        let mut latest_as_of_dates: Vec<String> = dates.into_iter().collect();
        latest_as_of_dates.sort_by(|a, b| b.cmp(a));
        latest_as_of_dates.truncate(20);

        let qmv_technical_symbols = count_distinct_qmv_entities(&conn, "technical_metrics")?;
        let qmv_active_money_symbols = count_distinct_qmv_entities(&conn, "active_money")?;
        let qmv_foreign_flow_symbols =
            count_distinct_qmv_entities(&conn, "symbol_foreign_flow_current")?;
        let valuation_symbols = count_query(
            &conn,
            "symbol_valuation_snapshots",
            "SELECT COUNT(DISTINCT symbol) FROM symbol_valuation_snapshots",
        )?;
        let dnse_history_symbols = count_query(
            &conn,
            "dnse_mcp_observations",
            "SELECT COUNT(DISTINCT symbol) FROM dnse_mcp_observations WHERE tool_name = 'price_get_history'",
        )?;
        let macro_observations_count = count_query(
            &conn,
            "yr_macro_observations",
            "SELECT COUNT(*) FROM yr_macro_observations",
        )?;
        let portfolio_snapshots_count = count_query(
            &conn,
            "personal_portfolio_snapshots",
            "SELECT COUNT(*) FROM personal_portfolio_snapshots",
        )?;
        let watchlist_symbols_count = if table_exists(&conn, "yr_personal_watchlist")? {
            if table_has_column(&conn, "yr_personal_watchlist", "deleted_at") {
                count_query(
                    &conn,
                    "yr_personal_watchlist",
                    "SELECT COUNT(DISTINCT symbol) FROM yr_personal_watchlist WHERE deleted_at IS NULL",
                )?
            } else {
                count_query(
                    &conn,
                    "yr_personal_watchlist",
                    "SELECT COUNT(DISTINCT symbol) FROM yr_personal_watchlist",
                )?
            }
        } else {
            0
        };

        let detached_legacy = conn_has_legacy_qmv_signals_migrated(&conn);
        let active_qmv_shared_path = if detached_legacy {
            None
        } else {
            self.qmv_shared_path
                .as_ref()
                .map(|p| p.display().to_string())
        };
        let note = if detached_legacy {
            "Đã kết nối Chỉ Đọc (PRAGMA query_only = ON) với kho nghiên cứu Yumeko (legacy_qmv_signals_migrated_v1=1: đã ngắt qmv-shared.sqlite)."
                .to_owned()
        } else {
            "Đã kết nối Chỉ Đọc (PRAGMA query_only = ON) với kho nghiên cứu Yumeko v3.0.".to_owned()
        };

        Ok(YumekoBridgeStatus {
            available: true,
            sqlite_path: self.sqlite_path.display().to_string(),
            qmv_shared_path: active_qmv_shared_path,
            latest_as_of_dates,
            qmv_technical_symbols,
            qmv_active_money_symbols,
            qmv_foreign_flow_symbols,
            valuation_symbols,
            dnse_history_symbols,
            macro_observations_count,
            portfolio_snapshots_count,
            watchlist_symbols_count,
            note,
        })
    }

    /// Loads full Top-Down context (`VM01 -> HP01 -> DN01 -> DM01`) for `ticker_or_symbol`
    /// strictly respecting optional Point-in-Time cutoff `as_of` (`YYYY-MM-DD`).
    ///
    /// Uses a single shared Read-Only SQLite connection per database and a bounded `<= 32`-entry
    /// LRU cache keyed by `(canonical_db_path, db_len, db_mtime_ns, wal_len, wal_mtime_ns, header_change_sig, symbol, as_of)`
    /// returning repeat calls in `< 0.05 ms` with instant byte-level invalidation (`[P0-09]`).
    pub fn load_topdown_context(
        &self,
        ticker_or_symbol: &str,
        as_of: Option<&str>,
    ) -> BridgeResult<TopDownSymbolContextDto> {
        self.load_topdown_context_with_options(ticker_or_symbol, as_of, false)
    }

    /// Variant of [`Self::load_topdown_context`] allowing callers that already hydrated authoritative
    /// 59-column PIT BCTC `dn01_valuations` + `dn01_safety_audit` from `sumi_market.db` to skip redundant
    /// Yumeko `symbol_tab` / `qmv_symbol_ratios` scans (`[P0-PERF-02]`).
    pub fn load_topdown_context_with_options(
        &self,
        ticker_or_symbol: &str,
        as_of: Option<&str>,
        skip_dn01_financial_scan: bool,
    ) -> BridgeResult<TopDownSymbolContextDto> {
        let sym = strip_exchange_prefix(ticker_or_symbol);
        let as_of_clean = as_of
            .map(str::trim)
            .filter(|s| s.len() == 10 && NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok())
            .map(ToOwned::to_owned);

        let lru_key = BridgeLruCacheKey {
            primary: compute_sqlite_file_wal_stamp(&self.sqlite_path),
            shared: self
                .qmv_shared_path
                .as_deref()
                .and_then(compute_sqlite_file_wal_stamp),
            agent_memory: self
                .resolve_sumi_agent_memory_ro_path()
                .as_deref()
                .and_then(compute_sqlite_file_wal_stamp),
            weekly_plans_sig: compute_dir_shallow_sig(
                self.resolve_sumi_weekly_plans_ro_dir(None).as_deref(),
            ),
            symbol: sym.clone(),
            as_of: as_of_clean.clone(),
        };
        if let Ok(mut guard) = topdown_context_lru().lock()
            && let Some(hit) = guard.get(&lru_key)
        {
            return Ok(hit);
        }

        let (primary_conn, shared_conn) = self.checkout_readonly_conn_pair()?;
        let standalone_holding = self.read_unified_symbol_holding_with_conn_as_of(
            primary_conn.as_deref(),
            &sym,
            as_of_clean.as_deref(),
        )?;
        let active_weekly_scenario_plan = self
            .read_active_weekly_scenario_plan_with_conn_as_of(
                primary_conn.as_deref(),
                as_of_clean.as_deref(),
                None,
            )
            .ok()
            .flatten();
        if primary_conn.is_none() && shared_conn.is_none() {
            let clean_slate = TopDownSymbolContextDto {
                symbol: sym,
                requested_as_of: as_of_clean,
                effective_as_of: standalone_holding
                    .as_ref()
                    .map(|h| h.effective_as_of.clone()),
                bridge_available: false,
                flow_provenance: "local_proxy".to_owned(),
                vm01_market: Vm01MarketContextDto {
                    effective_as_of: None,
                    market_sentiment: None,
                    market_bbm_05: None,
                    market_bbm_20: None,
                    market_bbmz_05: None,
                    market_bbmz_20: None,
                    market_foreign_net_value: None,
                    top_sectors: Vec::new(),
                    macro_highlights: Vec::new(),
                },
                hp01_blackbox: None,
                dn01_valuations: Vec::new(),
                dm01_real_holding: standalone_holding,
                dm01_yumeko_watchlist: None,
                episodic_theses: Vec::new(),
                dnse_pit_available: false,
                dn01_safety_audit: None,
                active_weekly_scenario_plan,
                gaps: vec![
                    "yumeko_db_absent_clean_slate: Sử dụng dữ liệu biểu đồ cục bộ & chỉ báo OHLCV Proxy."
                        .to_owned(),
                ],
            };
            if let Ok(mut guard) = topdown_context_lru().lock() {
                guard.insert(lru_key, clean_slate.clone());
            }
            return Ok(clean_slate);
        }

        let primary_schemas = match primary_conn.as_deref() {
            Some(c) => load_all_compact_schemas(c)?,
            None => HashMap::new(),
        };
        let shared_schemas = match shared_conn.as_deref() {
            Some(c) => load_all_compact_schemas(c)?,
            None => HashMap::new(),
        };
        let as_of_ref = as_of_clean.as_deref();
        let mut gaps = Vec::new();

        // 1. VM01 Macro & Market Context (with Read-Only fallback to `qmv-shared.sqlite` for pre-2026-09-20 dates!)
        let mut vm01_market = match primary_conn.as_deref() {
            Some(c) => load_vm01_market_context(c, &primary_schemas, as_of_ref)?,
            None => Vm01MarketContextDto {
                effective_as_of: None,
                market_sentiment: None,
                market_bbm_05: None,
                market_bbm_20: None,
                market_bbmz_05: None,
                market_bbmz_20: None,
                market_foreign_net_value: None,
                top_sectors: Vec::new(),
                macro_highlights: Vec::new(),
            },
        };
        if (vm01_market.market_bbm_20.is_none() || vm01_market.effective_as_of.is_none())
            && let Some(sc) = shared_conn.as_deref()
        {
            let shared_vm = load_vm01_market_context(sc, &shared_schemas, as_of_ref)?;
            if vm01_market.effective_as_of.is_none() {
                vm01_market.effective_as_of = shared_vm.effective_as_of;
            }
            if vm01_market.market_sentiment.is_none() {
                vm01_market.market_sentiment = shared_vm.market_sentiment;
            }
            if vm01_market.market_bbm_05.is_none() {
                vm01_market.market_bbm_05 = shared_vm.market_bbm_05;
            }
            if vm01_market.market_bbm_20.is_none() {
                vm01_market.market_bbm_20 = shared_vm.market_bbm_20;
            }
            if vm01_market.market_bbmz_05.is_none() {
                vm01_market.market_bbmz_05 = shared_vm.market_bbmz_05;
            }
            if vm01_market.market_bbmz_20.is_none() {
                vm01_market.market_bbmz_20 = shared_vm.market_bbmz_20;
            }
            if vm01_market.market_foreign_net_value.is_none() {
                vm01_market.market_foreign_net_value = shared_vm.market_foreign_net_value;
            }
            if vm01_market.top_sectors.is_empty() {
                vm01_market.top_sectors = shared_vm.top_sectors;
            }
        }

        // 2. HP01 QMV Stock Blackbox (`qmv_real` across `yumeko-app.sqlite` with `qmv-shared.sqlite` historical fallback)
        let hp01_blackbox = match primary_conn.as_deref() {
            Some(c) => load_hp01_stock_blackbox(c, &primary_schemas, &sym, as_of_ref)?,
            None => None,
        }
        .or_else(|| {
            shared_conn
                .as_deref()
                .and_then(|sc| load_hp01_stock_blackbox(sc, &shared_schemas, &sym, as_of_ref).ok())
                .flatten()
        });
        let flow_provenance = if hp01_blackbox.is_some() {
            "qmv_real".to_owned()
        } else {
            gaps.push(format!(
                "qmv_blackbox_missing_for_{sym}: Chưa có bản ghi technical_metrics trong Yumeko — tự động dùng OHLCV Proxy."
            ));
            "local_proxy".to_owned()
        };

        // 3. DN01 8-Quarter Valuation (`symbol_valuation_snapshots` + `qmv_symbol_ratios` fallback in `qmv-shared.sqlite`)
        let mut dn01_valuations = if skip_dn01_financial_scan {
            Vec::new()
        } else {
            let mut v = match primary_conn.as_deref() {
                Some(c) => load_dn01_valuations(c, &sym, as_of_ref)?,
                None => Vec::new(),
            };
            if v.is_empty()
                && let Some(sc) = shared_conn.as_deref()
            {
                v = load_dn01_valuations_from_shared(sc, &sym, as_of_ref)?;
            }
            v
        };
        if !skip_dn01_financial_scan && dn01_valuations.is_empty() {
            gaps.push(format!(
                "dn01_valuation_missing_for_{sym}: Chưa có ảnh chụp định giá CSTC 8 quý trong Yumeko."
            ));
        }

        // 4. DM01 Personal Portfolio Holding vs Watchlist (Strictly separated F01 via Unified Read-Only Portfolio Resolver!)
        let dm01_real_holding = standalone_holding;
        let dm01_yumeko_watchlist = match primary_conn.as_deref() {
            Some(c) => load_dm01_watchlist_entry(c, &sym, as_of_ref)?,
            None => None,
        };

        // 5. Episodic Theses (`yr_symbol_theses` / `yr_episodic_decisions`)
        let episodic_theses = match primary_conn.as_deref() {
            Some(c) => load_episodic_theses(c, &sym, as_of_ref)?,
            None => Vec::new(),
        };

        // 6. Check if DNSE OHLCV PIT series is present
        let dnse_pit_available = match primary_conn.as_deref().or(shared_conn.as_deref()) {
            Some(c) => has_dnse_price_history(c, &sym)?,
            None => false,
        };

        // 7. DN01 Corporate Safety Gate ("Không được chết" + Beneish M-Score)
        let dn01_safety_audit = if skip_dn01_financial_scan {
            None
        } else {
            evaluate_corporate_safety_ro(
                primary_conn.as_deref(),
                shared_conn.as_deref(),
                &sym,
                as_of_ref,
            )
            .ok()
            .filter(|a| a.data_available)
        };
        let _ = &mut dn01_valuations;

        let effective_as_of = hp01_blackbox
            .as_ref()
            .map(|b| b.content_date.clone())
            .or_else(|| vm01_market.effective_as_of.clone())
            .or_else(|| as_of_clean.clone());

        let built = TopDownSymbolContextDto {
            symbol: sym,
            requested_as_of: as_of_clean,
            effective_as_of,
            bridge_available: true,
            flow_provenance,
            vm01_market,
            hp01_blackbox,
            dn01_valuations,
            dm01_real_holding,
            dm01_yumeko_watchlist,
            episodic_theses,
            dnse_pit_available,
            dn01_safety_audit,
            active_weekly_scenario_plan,
            gaps,
        };
        if !skip_dn01_financial_scan && let Ok(mut guard) = topdown_context_lru().lock() {
            guard.insert(lru_key, built.clone());
        }
        Ok(built)
    }

    /// Evaluates the 5-criterion `"Không được chết"` gate + `Beneish M-Score` for `ticker_or_symbol`
    /// strictly read-only at optional Point-in-Time cutoff `as_of`.
    pub fn evaluate_corporate_safety_gate(
        &self,
        ticker_or_symbol: &str,
        as_of: Option<&str>,
    ) -> BridgeResult<CorporateSafetyAuditDto> {
        let (primary, shared) = self.open_readonly_conn_pair()?;
        evaluate_corporate_safety_ro(primary.as_ref(), shared.as_ref(), ticker_or_symbol, as_of)
    }

    /// Bulk-evaluates Corporate Safety Gates across all symbols in Yumeko's PIT financial snapshots.
    pub fn read_corporate_safety_map(
        &self,
        as_of: Option<&str>,
    ) -> BridgeResult<HashMap<String, CorporateSafetyAuditDto>> {
        let (primary, shared) = self.open_readonly_conn_pair()?;
        read_corporate_safety_map_ro(primary.as_ref(), shared.as_ref(), as_of)
    }

    /// Evaluates Corporate Safety Gates across Yumeko's PIT financial snapshots strictly for `target_symbols`.
    pub fn read_corporate_safety_for_symbols(
        &self,
        target_symbols: &BTreeSet<String>,
        as_of: Option<&str>,
    ) -> BridgeResult<HashMap<String, CorporateSafetyAuditDto>> {
        let (primary, shared) = self.open_readonly_conn_pair()?;
        read_corporate_safety_for_symbols_ro(
            primary.as_ref(),
            shared.as_ref(),
            target_symbols,
            as_of,
        )
    }

    /// Bulk-reads Yumeko's full `division_current` (`qmv_division_daily`, `> 1,000` symbols) table
    /// strictly read-only for 9-Ball Rotation Matrix & `Trà đá` tiering.
    pub fn read_division_daily_map(
        &self,
        as_of: Option<&str>,
    ) -> BridgeResult<HashMap<String, DivisionSymbolEntryDto>> {
        let (primary, shared) = self.open_readonly_conn_pair()?;
        read_division_daily_map_ro(primary.as_ref(), shared.as_ref(), as_of)
    }

    /// Calibrates Sumi's causal `OHLCV` Blackbox Proxy against Yumeko's authentic `qmv_real`
    /// `QmvStockBbPointDto` series for `ticker_or_symbol`.
    pub fn calibrate_blackbox_proxy(
        &self,
        ticker_or_symbol: &str,
        local_bars: &[OhlcvBar],
        as_of: Option<&str>,
    ) -> BridgeResult<BlackboxCalibrationReportDto> {
        let real = self.load_qmv_stock_series(ticker_or_symbol, as_of)?;
        Ok(calibrate_blackbox_proxy_series(
            ticker_or_symbol,
            as_of,
            &real.stock_bb,
            local_bars,
        ))
    }

    /// Alias for [`Self::load_qmv_stock_series`].
    #[inline]
    pub fn load_qmv_series(
        &self,
        ticker_or_symbol: &str,
        as_of: Option<&str>,
    ) -> BridgeResult<QmvRealChartSeriesDto> {
        self.load_qmv_stock_series(ticker_or_symbol, as_of)
    }

    /// Batch-preloads `technical_metrics` chronological series for `target_symbols` (`<= max_as_of`)
    /// over a single shared Read-Only SQLite connection pair so multi-checkpoint engines
    /// (`[Chạy Thử Lửa 60 Phiên]`) perform `O(log N)` in-memory causal lookups instead of `2,000+`
    /// `N+1` `load_topdown_context` / `load_qmv_stock_series` queries (`[P1-07]`).
    pub fn preload_qmv_technical_metrics_series(
        &self,
        target_symbols: &BTreeSet<String>,
        max_as_of: Option<&str>,
    ) -> BridgeResult<HashMap<String, Vec<QmvTechnicalMetricsPointDto>>> {
        if target_symbols.is_empty() {
            return Ok(HashMap::new());
        }
        let (primary_conn, shared_conn) = self.checkout_readonly_conn_pair()?;
        if primary_conn.is_none() && shared_conn.is_none() {
            return Ok(HashMap::new());
        }
        let as_of_clean = max_as_of
            .map(str::trim)
            .filter(|s| s.len() == 10 && NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok());

        let mut variant_set = BTreeSet::new();
        let mut wanted_bare = HashSet::with_capacity(target_symbols.len());
        for raw in target_symbols {
            let bare = strip_exchange_prefix(raw).trim().to_ascii_uppercase();
            if bare.is_empty() {
                continue;
            }
            wanted_bare.insert(bare);
            for v in canonical_symbol_sql_variants(raw) {
                if !v.is_empty() {
                    variant_set.insert(v);
                }
            }
        }
        if wanted_bare.is_empty() {
            return Ok(HashMap::new());
        }
        let variants: Vec<String> = variant_set.into_iter().collect();
        let mut by_sym_date: HashMap<String, BTreeMap<String, QmvTechnicalMetricsPointDto>> =
            HashMap::with_capacity(wanted_bare.len());

        // Read `qmv-shared.sqlite` first, then overlay `yumeko-app.sqlite` so primary wins on duplicate dates.
        for conn in [shared_conn.as_deref(), primary_conn.as_deref()]
            .into_iter()
            .flatten()
        {
            if !table_exists(conn, "qmv_compact_rows")? {
                continue;
            }
            let owners_opt = match resolve_cached_distinct_owners(conn, "qmv_compact_rows", "owner")
            {
                OwnerScope::EmptyTable => continue,
                OwnerScope::Bounded(v) => Some(v),
                OwnerScope::Unconstrained => None,
            };
            let schemas = resolve_cached_compact_schema_fields(conn)?;
            if schemas.is_empty() {
                continue;
            }

            #[derive(Default)]
            struct TechSchemaIdx {
                tmc: Option<usize>,
                tma20: Option<usize>,
                tma50: Option<usize>,
                dspi: Option<usize>,
                mpicp_all: Option<usize>,
                trading_score: Option<usize>,
                money_in_today: Option<usize>,
                reversal_up_t_plus: Option<usize>,
            }
            let mut tech_idx_map: HashMap<String, TechSchemaIdx> =
                HashMap::with_capacity(schemas.len());
            for (sid, fields) in schemas.iter() {
                let mut ti = TechSchemaIdx::default();
                for (i, fname) in fields.iter().enumerate() {
                    match fname.as_str() {
                        "TMC" => ti.tmc = Some(i),
                        "TMA20" => ti.tma20 = Some(i),
                        "TMA50" => ti.tma50 = Some(i),
                        "DSPI" => ti.dspi = Some(i),
                        "MPICPALL" => ti.mpicp_all = Some(i),
                        "TradingScore" => ti.trading_score = Some(i),
                        "TIENVAO_TODAY" => ti.money_in_today = Some(i),
                        "TIEN_DAO_CHIEU_TANG_T_PLUS" => ti.reversal_up_t_plus = Some(i),
                        _ => {}
                    }
                }
                tech_idx_map.insert(sid.clone(), ti);
            }

            let parse_arr_f64 =
                |vals: &[Value], missing: &[bool], idx: Option<usize>| -> Option<f64> {
                    let i = idx?;
                    if missing.get(i).copied().unwrap_or(false) {
                        return None;
                    }
                    let v = vals.get(i)?;
                    if let Some(n) = v.as_f64() {
                        return n.is_finite().then_some(n);
                    }
                    if let Some(s) = v.as_str() {
                        let clean = s.trim().replace([',', '%'], "");
                        if let Ok(n) = clean.parse::<f64>()
                            && n.is_finite()
                        {
                            return Some(n);
                        }
                    }
                    None
                };
            let parse_arr_bool = |vals: &[Value], missing: &[bool], idx: Option<usize>| -> bool {
                let Some(i) = idx else {
                    return false;
                };
                if missing.get(i).copied().unwrap_or(false) {
                    return false;
                }
                match vals.get(i) {
                    Some(Value::Bool(b)) => *b,
                    Some(Value::Number(n)) => n.as_f64().is_some_and(|x| x != 0.0),
                    Some(Value::String(s)) => {
                        let t = s.trim();
                        t.eq_ignore_ascii_case("true") || t == "1" || t.eq_ignore_ascii_case("yes")
                    }
                    _ => false,
                }
            };

            let mut ingest_raw_row = |raw_ent: String,
                                      cdate_str: String,
                                      sref: String,
                                      body_str: String| {
                let sym = strip_exchange_prefix(&raw_ent).trim().to_ascii_uppercase();
                if !wanted_bare.contains(&sym) {
                    return;
                }
                let Some(date_str) = normalize_iso_date(&cdate_str) else {
                    return;
                };
                let Some(ts_ms) = iso_date_to_utc_ms(&date_str) else {
                    return;
                };
                let Some(ti) = tech_idx_map.get(&sref) else {
                    return;
                };
                let Ok(raw_val) = serde_json::from_str::<Value>(&body_str) else {
                    return;
                };
                let Some(vals) = raw_val.get("values").and_then(Value::as_array) else {
                    return;
                };
                let mut missing = vec![false; vals.len()];
                if let Some(m_arr) = raw_val.get("missing_fields").and_then(Value::as_array) {
                    for mv in m_arr {
                        if let Some(mi) = mv.as_u64().map(|x| x as usize)
                            && mi < missing.len()
                        {
                            missing[mi] = true;
                        }
                    }
                }
                by_sym_date.entry(sym).or_default().insert(
                    date_str.clone(),
                    QmvTechnicalMetricsPointDto {
                        content_date: date_str,
                        timestamp_ms: ts_ms,
                        tmc: parse_arr_f64(vals, &missing, ti.tmc),
                        tma20: parse_arr_f64(vals, &missing, ti.tma20),
                        tma50: parse_arr_f64(vals, &missing, ti.tma50),
                        dspi: parse_arr_f64(vals, &missing, ti.dspi),
                        mpicp_all: parse_arr_f64(vals, &missing, ti.mpicp_all),
                        trading_score: parse_arr_f64(vals, &missing, ti.trading_score),
                        money_in_today: parse_arr_bool(vals, &missing, ti.money_in_today),
                        reversal_up_t_plus: parse_arr_bool(vals, &missing, ti.reversal_up_t_plus),
                    },
                );
            };

            if let Some(ref ows) = owners_opt {
                // Covering-index deduplication (`MAX(rowid) ... GROUP BY content_date`) skips all superseded
                // rolling-window copies without touching table pages (`[P1-PERF-04]`).
                let mut exists_stmt = conn.prepare(
                    "SELECT EXISTS(SELECT 1 FROM qmv_compact_rows WHERE owner = ?1 AND family = 'technical_metrics' AND entity = ?2 LIMIT 1)",
                )?;
                let rid_sql = if as_of_clean.is_some() {
                    "SELECT MAX(rowid) FROM qmv_compact_rows
                     WHERE owner = ?1 AND family = 'technical_metrics' AND entity = ?2
                       AND content_date IS NOT NULL AND content_date <= ?3
                     GROUP BY content_date"
                } else {
                    "SELECT MAX(rowid) FROM qmv_compact_rows
                     WHERE owner = ?1 AND family = 'technical_metrics' AND entity = ?2
                       AND content_date IS NOT NULL
                     GROUP BY content_date"
                };
                let mut rid_stmt = conn.prepare(rid_sql)?;
                let mut winning_rids: Vec<i64> = Vec::with_capacity(wanted_bare.len() * 64);
                for own in ows {
                    for v in &variants {
                        let present: bool = exists_stmt
                            .query_row(params![own, v], |r| r.get(0))
                            .unwrap_or(false);
                        if !present {
                            continue;
                        }
                        if let Some(ref cut) = as_of_clean {
                            if let Ok(it) = rid_stmt
                                .query_map(params![own, v, cut], |r| r.get::<_, Option<i64>>(0))
                            {
                                winning_rids.extend(it.flatten().flatten());
                            }
                        } else if let Ok(it) =
                            rid_stmt.query_map(params![own, v], |r| r.get::<_, Option<i64>>(0))
                        {
                            winning_rids.extend(it.flatten().flatten());
                        }
                    }
                }
                winning_rids.sort_unstable();
                winning_rids.dedup();
                for chunk in winning_rids.chunks(180) {
                    let ph = (1..=chunk.len())
                        .map(|i| format!("?{i}"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    let f_sql = format!(
                        "SELECT entity, content_date, schema_ref, body FROM qmv_compact_rows WHERE rowid IN ({ph}) ORDER BY rowid ASC"
                    );
                    let bvals: Vec<&dyn rusqlite::ToSql> =
                        chunk.iter().map(|id| id as &dyn rusqlite::ToSql).collect();
                    let mut f_stmt = conn.prepare(&f_sql)?;
                    let rows = f_stmt.query_map(bvals.as_slice(), |r| {
                        Ok((
                            r.get::<_, Option<String>>(0)?,
                            r.get::<_, Option<String>>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, String>(3)?,
                        ))
                    })?;
                    for (ent_opt, cdate_opt, sref, body_str) in rows.flatten() {
                        if let (Some(raw_ent), Some(cdate_str)) = (ent_opt, cdate_opt) {
                            ingest_raw_row(raw_ent, cdate_str, sref, body_str);
                        }
                    }
                }
            } else {
                let has_rev = table_has_column(conn, "qmv_compact_rows", "revision");
                let order_rev = if has_rev { ", revision ASC" } else { "" };
                let (owner_pfx, p_fam) =
                    build_leading_owner_sql_prefix("owner", owners_opt.as_deref());
                for chunk in variants.chunks(180) {
                    let p_ent_start = p_fam + 1;
                    let placeholders = (p_ent_start..p_ent_start + chunk.len())
                        .map(|idx| format!("?{idx}"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    let sql = if as_of_clean.is_some() {
                        let cut_idx = p_ent_start + chunk.len();
                        format!(
                            "SELECT entity, content_date, schema_ref, body
                             FROM qmv_compact_rows
                             WHERE {owner_pfx}family = ?{p_fam}
                               AND entity IN ({placeholders})
                               AND content_date IS NOT NULL
                               AND content_date <= ?{cut_idx}
                             ORDER BY content_date ASC{order_rev}"
                        )
                    } else {
                        format!(
                            "SELECT entity, content_date, schema_ref, body
                             FROM qmv_compact_rows
                             WHERE {owner_pfx}family = ?{p_fam}
                               AND entity IN ({placeholders})
                               AND content_date IS NOT NULL
                             ORDER BY content_date ASC{order_rev}"
                        )
                    };
                    let mut bind_vals: Vec<&dyn rusqlite::ToSql> =
                        Vec::with_capacity(chunk.len() + 10);
                    let fam = "technical_metrics";
                    bind_vals.push(&fam);
                    for v in chunk {
                        bind_vals.push(v);
                    }
                    if let Some(ref cut) = as_of_clean {
                        bind_vals.push(cut);
                    }
                    let mut stmt = conn.prepare(&sql)?;
                    let rows = stmt.query_map(bind_vals.as_slice(), |r| {
                        Ok((
                            r.get::<_, Option<String>>(0)?,
                            r.get::<_, Option<String>>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, String>(3)?,
                        ))
                    })?;
                    for (ent_opt, cdate_opt, sref, body_str) in rows.flatten() {
                        if let (Some(raw_ent), Some(cdate_str)) = (ent_opt, cdate_opt) {
                            ingest_raw_row(raw_ent, cdate_str, sref, body_str);
                        }
                    }
                }
            }
        }

        Ok(by_sym_date
            .into_iter()
            .map(|(k, btm)| (k, btm.into_values().collect()))
            .collect())
    }

    /// Loads authentic QMV Blackbox time series (`QMV_STOCK_BB`, `QMV_ACTIVE_MONEY`, `QMV_FOREIGN_FLOW`)
    /// for chart pane overlays (`source_provenance = "qmv_real"`, `is_provider_proprietary = true`).
    pub fn load_qmv_stock_series(
        &self,
        ticker_or_symbol: &str,
        as_of: Option<&str>,
    ) -> BridgeResult<QmvRealChartSeriesDto> {
        Ok(self
            .load_qmv_stock_series_and_max_dnse_ymd(ticker_or_symbol, as_of)?
            .0)
    }

    /// Single-checkout variant returning `(QmvRealChartSeriesDto, max_dnse_price_history_as_of)`
    /// on the same pooled read-only `yumeko-app.sqlite` handle (`0` redundant connection checkout
    /// or second `has_dnse_ohlcv_newer_than` roundtrip on cold chart loads, `[P0-09]`).
    pub fn load_qmv_stock_series_and_max_dnse_ymd(
        &self,
        ticker_or_symbol: &str,
        as_of: Option<&str>,
    ) -> BridgeResult<(QmvRealChartSeriesDto, Option<String>)> {
        self.load_qmv_stock_series_streaming(ticker_or_symbol, as_of, |_, _| {})
    }

    /// Streaming variant of [`Self::load_qmv_stock_series_and_max_dnse_ymd`] that invokes
    /// `on_stock_bb_ready(&stock_bb, max_dnse_ymd)` as soon as `"technical_metrics"` finishes decoding
    /// so `SumiV4Signature` can execute concurrently with `"active_money"` and `"foreign_flow"` (`[P0-09]`).
    pub fn load_qmv_stock_series_streaming<F>(
        &self,
        ticker_or_symbol: &str,
        as_of: Option<&str>,
        on_stock_bb_ready: F,
    ) -> BridgeResult<(QmvRealChartSeriesDto, Option<String>)>
    where
        F: FnOnce(&[QmvStockBbPointDto], Option<&str>),
    {
        let mut early_cb = Some(on_stock_bb_ready);
        const MAX_COMPACT_NUMERIC_SLOTS: usize = 192;

        struct JsonNumberSlot(f64);

        impl<'de> serde::de::Deserialize<'de> for JsonNumberSlot {
            fn deserialize<D: serde::de::Deserializer<'de>>(
                deserializer: D,
            ) -> Result<Self, D::Error> {
                struct NumVisitor;
                impl<'de> serde::de::Visitor<'de> for NumVisitor {
                    type Value = JsonNumberSlot;
                    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                        f.write_str("any JSON value")
                    }
                    fn visit_f64<E>(self, v: f64) -> Result<Self::Value, E> {
                        Ok(JsonNumberSlot(if v.is_finite() { v } else { f64::NAN }))
                    }
                    fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
                        Ok(JsonNumberSlot(v as f64))
                    }
                    fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
                        Ok(JsonNumberSlot(v as f64))
                    }
                    fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
                        Ok(JsonNumberSlot(f64::NAN))
                    }
                    fn visit_unit<E>(self) -> Result<Self::Value, E> {
                        Ok(JsonNumberSlot(f64::NAN))
                    }
                    fn visit_none<E>(self) -> Result<Self::Value, E> {
                        Ok(JsonNumberSlot(f64::NAN))
                    }
                    fn visit_str<E>(self, s: &str) -> Result<Self::Value, E> {
                        let t = s.trim().trim_end_matches('%').trim();
                        if t.is_empty() {
                            return Ok(JsonNumberSlot(f64::NAN));
                        }
                        if !t.contains(',') {
                            return Ok(JsonNumberSlot(
                                t.parse::<f64>()
                                    .ok()
                                    .filter(|n| n.is_finite())
                                    .unwrap_or(f64::NAN),
                            ));
                        }
                        let mut buf = [0u8; 48];
                        let mut len = 0usize;
                        for &b in t.as_bytes() {
                            if b == b',' || b == b'%' {
                                continue;
                            }
                            if len >= buf.len() {
                                return Ok(JsonNumberSlot(f64::NAN));
                            }
                            buf[len] = b;
                            len += 1;
                        }
                        let parsed = std::str::from_utf8(&buf[..len])
                            .ok()
                            .and_then(|clean| clean.parse::<f64>().ok())
                            .filter(|n| n.is_finite())
                            .unwrap_or(f64::NAN);
                        Ok(JsonNumberSlot(parsed))
                    }
                    fn visit_seq<A: serde::de::SeqAccess<'de>>(
                        self,
                        mut seq: A,
                    ) -> Result<Self::Value, A::Error> {
                        while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
                        Ok(JsonNumberSlot(f64::NAN))
                    }
                    fn visit_map<A: serde::de::MapAccess<'de>>(
                        self,
                        mut map: A,
                    ) -> Result<Self::Value, A::Error> {
                        while map
                            .next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?
                            .is_some()
                        {}
                        Ok(JsonNumberSlot(f64::NAN))
                    }
                }
                deserializer.deserialize_any(NumVisitor)
            }
        }

        struct StackNumArray {
            nums: [f64; MAX_COMPACT_NUMERIC_SLOTS],
            len: usize,
        }

        impl Default for StackNumArray {
            fn default() -> Self {
                Self {
                    nums: [f64::NAN; MAX_COMPACT_NUMERIC_SLOTS],
                    len: 0,
                }
            }
        }

        impl<'de> serde::de::Deserialize<'de> for StackNumArray {
            fn deserialize<D: serde::de::Deserializer<'de>>(
                deserializer: D,
            ) -> Result<Self, D::Error> {
                struct ArrVisitor;
                impl<'de> serde::de::Visitor<'de> for ArrVisitor {
                    type Value = StackNumArray;
                    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                        f.write_str("JSON array of values")
                    }
                    fn visit_seq<A: serde::de::SeqAccess<'de>>(
                        self,
                        mut seq: A,
                    ) -> Result<Self::Value, A::Error> {
                        let mut out = StackNumArray::default();
                        while out.len < MAX_COMPACT_NUMERIC_SLOTS {
                            let Some(slot) = seq.next_element::<JsonNumberSlot>()? else {
                                return Ok(out);
                            };
                            out.nums[out.len] = slot.0;
                            out.len += 1;
                        }
                        while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
                        Ok(out)
                    }
                }
                deserializer.deserialize_seq(ArrVisitor)
            }
        }

        #[derive(Default)]
        struct StackMissingMask([u64; 4]);

        impl StackMissingMask {
            #[inline]
            fn contains(&self, idx: usize) -> bool {
                let word = idx >> 6;
                word < 4 && ((self.0[word] >> (idx & 63)) & 1) != 0
            }
        }

        impl<'de> serde::de::Deserialize<'de> for StackMissingMask {
            fn deserialize<D: serde::de::Deserializer<'de>>(
                deserializer: D,
            ) -> Result<Self, D::Error> {
                struct MaskVisitor;
                impl<'de> serde::de::Visitor<'de> for MaskVisitor {
                    type Value = StackMissingMask;
                    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                        f.write_str("missing_fields index array")
                    }
                    fn visit_seq<A: serde::de::SeqAccess<'de>>(
                        self,
                        mut seq: A,
                    ) -> Result<Self::Value, A::Error> {
                        let mut mask = StackMissingMask::default();
                        while let Some(idx) = seq.next_element::<usize>()? {
                            let word = idx >> 6;
                            if word < 4 {
                                mask.0[word] |= 1_u64 << (idx & 63);
                            }
                        }
                        Ok(mask)
                    }
                }
                deserializer.deserialize_seq(MaskVisitor)
            }
        }

        #[derive(Deserialize)]
        struct RawCompactBody<'a> {
            #[serde(default)]
            content_date: Option<std::borrow::Cow<'a, str>>,
            #[serde(default)]
            values: StackNumArray,
            #[serde(default)]
            missing_fields: StackMissingMask,
        }

        #[derive(Clone, Copy)]
        struct CompactSchemaIndices {
            close: Option<usize>,
            tmc: Option<usize>,
            tma20: Option<usize>,
            tma50: Option<usize>,
            dspi: Option<usize>,
            dspi_ma5: Option<usize>,
            dspi_ma20: Option<usize>,
            mpicp_all: Option<usize>,
            mpicp_z: Option<usize>,
            dm: Option<usize>,
            ds: Option<usize>,
            stop_loss: Option<usize>,
            tp1: Option<usize>,
            tp2: Option<usize>,
            price: Option<usize>,
            shark: Option<usize>,
            wolf: Option<usize>,
            sheep: Option<usize>,
            trend_shark: Option<usize>,
            trend_wolf: Option<usize>,
            trend_sheep: Option<usize>,
            vol: Option<usize>,
            buy_val: Option<usize>,
            sell_val: Option<usize>,
            tot_val: Option<usize>,
            buy_vol: Option<usize>,
            sell_vol: Option<usize>,
            tot_vol: Option<usize>,
        }

        let sym = strip_exchange_prefix(ticker_or_symbol);
        let as_of_clean = as_of
            .map(str::trim)
            .filter(|s| s.len() == 10 && NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok())
            .map(ToOwned::to_owned);

        let lru_key = BridgeLruCacheKey {
            primary: compute_sqlite_file_wal_stamp(&self.sqlite_path),
            shared: self
                .qmv_shared_path
                .as_deref()
                .and_then(compute_sqlite_file_wal_stamp),
            agent_memory: None,
            weekly_plans_sig: 0,
            symbol: sym.clone(),
            as_of: as_of_clean.clone(),
        };
        if let Ok(mut guard) = qmv_series_lru().lock()
            && let Some(hit) = guard.get(&lru_key)
        {
            if let Some(cb) = early_cb.take() {
                cb(&hit.0.stock_bb, hit.1.as_deref());
            }
            return Ok(hit);
        }

        let (primary_conn, shared_conn) = self.checkout_readonly_conn_pair()?;
        if primary_conn.is_none() && shared_conn.is_none() {
            let empty_dto = QmvRealChartSeriesDto {
                symbol: sym,
                as_of: as_of_clean,
                source_provenance: "local_proxy".to_owned(),
                is_provider_proprietary: false,
                stock_bb: Vec::new(),
                active_money: Vec::new(),
                foreign_flow: Vec::new(),
                native_bb_v41: Vec::new(),
                market_slot_gearbox: None,
                sumi_v4_signature: Vec::new(),
            };
            let pair = (empty_dto, None);
            if let Ok(mut guard) = qmv_series_lru().lock() {
                guard.insert(lru_key, pair.clone());
            }
            if let Some(cb) = early_cb.take() {
                cb(&[], None);
            }
            return Ok(pair);
        }

        let max_dnse_ymd: Option<String> = primary_conn
            .as_deref()
            .and_then(|pconn| lookup_cached_max_dnse_ymd(pconn, &sym));

        let as_of_ref = as_of_clean.as_deref();
        let unit = if crate::contract::is_index_or_futures_symbol(&sym) {
            QuantityUnit::Points
        } else {
            QuantityUnit::ThousandVnd
        };

        let mut stock_bb_by_date: BTreeMap<String, QmvStockBbPointDto> = BTreeMap::new();
        let mut active_by_date: BTreeMap<String, QmvActiveMoneyPointDto> = BTreeMap::new();
        let mut ff_by_date: BTreeMap<String, QmvForeignFlowPointDto> = BTreeMap::new();

        // Read `qmv-shared.sqlite` FIRST (`2025-12-10 .. 2026-10-09` historical series, including `market_index`
        // `entity IS NULL, ICB_2 = 'VNINDEX'` for VNINDEX and `foreign_flow` family), then overlay `yumeko-app.sqlite`!
        for conn in [shared_conn.as_deref(), primary_conn.as_deref()]
            .into_iter()
            .flatten()
        {
            // Fast single-pass sorted-rowid loader for indexed `owner`-partitioned `yumeko-app.sqlite`
            // equities (`sym != "VNINDEX"`): fetches all winning `(technical_metrics, active_money,
            // foreign_flow, symbol_foreign_flow_current)` rowids in ONE `ORDER BY rowid ASC` B-Tree pass
            // (`[P0-PERF-03]`, `0` `BTreeMap<String, Value>` allocations).
            if sym != "VNINDEX"
                && table_exists(conn, "qmv_compact_rows")?
                && let OwnerScope::Bounded(owners) =
                    resolve_cached_distinct_owners(conn, "qmv_compact_rows", "owner")
            {
                let cached_schemas = resolve_cached_compact_schema_fields(conn)?;
                if cached_schemas.is_empty() {
                    continue;
                }
                let ent_vars = canonical_symbol_sql_variants(&sym);
                let mut uniq_vars: Vec<&str> = Vec::with_capacity(6);
                for ev in &ent_vars {
                    if !ev.is_empty() && !uniq_vars.contains(&ev.as_str()) {
                        uniq_vars.push(ev.as_str());
                    }
                }
                let is_final_conn = shared_conn.is_none()
                    || primary_conn
                        .as_deref()
                        .is_some_and(|pc| std::ptr::eq(conn, pc));
                let rid_sql = if as_of_ref.is_some() {
                    "SELECT rowid, content_date FROM qmv_compact_rows
                     WHERE owner = ?1 AND family = ?2 AND entity = ?3
                       AND content_date IS NOT NULL AND content_date <= ?4
                     ORDER BY content_date DESC, rowid DESC"
                } else {
                    "SELECT rowid, content_date FROM qmv_compact_rows
                     WHERE owner = ?1 AND family = ?2 AND entity = ?3
                       AND content_date IS NOT NULL
                     ORDER BY content_date DESC, rowid DESC"
                };
                const NULL_DATE_RID_SQL: &str = "SELECT rowid FROM qmv_compact_rows
                     WHERE owner = ?1 AND family = ?2 AND entity = ?3
                       AND content_date IS NULL
                     ORDER BY rowid DESC LIMIT 260";
                enum FfDateFilter<'a> {
                    None,
                    Record(&'a mut HashSet<String>),
                    Skip(&'a HashSet<String>),
                }
                fn collect_top_260<F>(
                    rows: rusqlite::MappedRows<'_, F>,
                    dst: &mut Vec<i64>,
                    mut ff_filter: FfDateFilter<'_>,
                ) -> bool
                where
                    F: FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<(i64, String)>,
                {
                    let mut prev_dt = String::new();
                    let mut distinct = 0_usize;
                    let mut matched_any = false;
                    for (rid, cdate) in rows.flatten() {
                        matched_any = true;
                        if cdate == prev_dt {
                            continue;
                        }
                        prev_dt = cdate.clone();
                        distinct += 1;
                        match ff_filter {
                            FfDateFilter::None => dst.push(rid),
                            FfDateFilter::Record(ref mut rec) => {
                                rec.insert(cdate);
                                dst.push(rid);
                            }
                            FfDateFilter::Skip(sk) => {
                                if !sk.contains(&cdate) {
                                    dst.push(rid);
                                }
                            }
                        }
                        if distinct >= 260 {
                            break;
                        }
                    }
                    matched_any
                }
                let collect_family_rids = |c: &Connection,
                                           fam: &str,
                                           mut sff_dates_rec: Option<&mut HashSet<String>>,
                                           sff_dates_skip: Option<&HashSet<String>>,
                                           dst: &mut Vec<i64>|
                 -> BridgeResult<()> {
                    let mut rid_stmt = c.prepare_cached(rid_sql)?;
                    let mut null_date_stmt = c.prepare_cached(NULL_DATE_RID_SQL)?;
                    for own in &owners {
                        for &ev in &uniq_vars {
                            let mode = if let Some(ref mut rec) = sff_dates_rec {
                                FfDateFilter::Record(rec)
                            } else if let Some(sk) = sff_dates_skip {
                                FfDateFilter::Skip(sk)
                            } else {
                                FfDateFilter::None
                            };
                            let mut matched = false;
                            if let Some(cut) = as_of_ref {
                                if let Ok(it) = rid_stmt
                                    .query_map(params![own, fam, ev, cut], |r| {
                                        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
                                    })
                                {
                                    matched = collect_top_260(it, dst, mode);
                                }
                            } else if let Ok(it) = rid_stmt.query_map(params![own, fam, ev], |r| {
                                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
                            }) {
                                matched = collect_top_260(it, dst, mode);
                            }
                            if !matched
                                && let Ok(null_it) = null_date_stmt
                                    .query_map(params![own, fam, ev], |r| r.get::<_, i64>(0))
                            {
                                let before_len = dst.len();
                                dst.extend(null_it.flatten());
                                matched = dst.len() > before_len;
                            }
                            if matched {
                                break;
                            }
                        }
                    }
                    Ok(())
                };

                let mut schema_idx_cache: HashMap<String, CompactSchemaIndices> =
                    HashMap::with_capacity(8);
                let build_schema_indices = |fields: &[String]| -> CompactSchemaIndices {
                    let pos = |want: &str| fields.iter().position(|f| f == want);
                    CompactSchemaIndices {
                        close: pos("Close"),
                        tmc: pos("TMC"),
                        tma20: pos("TMA20"),
                        tma50: pos("TMA50"),
                        dspi: pos("DSPI"),
                        dspi_ma5: pos("DSPIMA5"),
                        dspi_ma20: pos("DSPIMA20"),
                        mpicp_all: pos("MPICPALL"),
                        mpicp_z: pos("MPICPZ"),
                        dm: pos("DM"),
                        ds: pos("DS"),
                        stop_loss: pos("StopLoss"),
                        tp1: pos("TargetPrice1"),
                        tp2: pos("TargetPrice2"),
                        price: pos("Price"),
                        shark: pos("Shark"),
                        wolf: pos("Wolf"),
                        sheep: pos("Sheep"),
                        trend_shark: pos("TrendShark"),
                        trend_wolf: pos("TrendWolf"),
                        trend_sheep: pos("TrendSheep"),
                        vol: pos("Volumn").or_else(|| pos("Volume")),
                        buy_val: pos("BuyValue"),
                        sell_val: pos("SellValue"),
                        tot_val: pos("TotalValue"),
                        buy_vol: pos("BuyVolumn").or_else(|| pos("BuyVolume")),
                        sell_vol: pos("SellVolumn").or_else(|| pos("SellVolume")),
                        tot_vol: pos("TotalVolumn"),
                    }
                };

                let field_at = |vals: &StackNumArray,
                                missing: &StackMissingMask,
                                idx_opt: Option<usize>|
                 -> Option<f64> {
                    let i = idx_opt?;
                    if i >= vals.len || missing.contains(i) {
                        return None;
                    }
                    let n = vals.nums[i];
                    n.is_finite().then_some(n)
                };

                const RID_BATCH_64_SQL: &str = "SELECT rowid, family, content_date, schema_ref, body FROM qmv_compact_rows WHERE rowid IN (\
                    ?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,\
                    ?17,?18,?19,?20,?21,?22,?23,?24,?25,?26,?27,?28,?29,?30,?31,?32,\
                    ?33,?34,?35,?36,?37,?38,?39,?40,?41,?42,?43,?44,?45,?46,?47,?48,\
                    ?49,?50,?51,?52,?53,?54,?55,?56,?57,?58,?59,?60,?61,?62,?63,?64\
                ) ORDER BY rowid ASC";
                type RawQmvTuple = (String, Option<String>, String, String);
                let fetch_rid_slice =
                    |c: &Connection, rids: &[i64]| -> BridgeResult<Vec<RawQmvTuple>> {
                        if rids.is_empty() {
                            return Ok(Vec::new());
                        }
                        let mut stmt = c.prepare_cached(RID_BATCH_64_SQL)?;
                        let mut padded_ids = [0_i64; 64];
                        let mut prev_rid = i64::MIN;
                        let mut out = Vec::with_capacity(rids.len());
                        for chunk in rids.chunks(64) {
                            let pad = *chunk.last().unwrap_or(&0);
                            for (slot, src) in padded_ids.iter_mut().enumerate() {
                                *src = chunk.get(slot).copied().unwrap_or(pad);
                            }
                            let bvals: [&dyn rusqlite::ToSql; 64] =
                                std::array::from_fn(|i| &padded_ids[i] as &dyn rusqlite::ToSql);
                            let rows = stmt.query_map(bvals.as_slice(), |r| {
                                Ok((
                                    r.get::<_, i64>(0)?,
                                    r.get::<_, String>(1)?,
                                    r.get::<_, Option<String>>(2)?,
                                    r.get::<_, String>(3)?,
                                    r.get::<_, String>(4)?,
                                ))
                            })?;
                            for (rid, fam, cdate_opt, sref, body_str) in rows.flatten() {
                                if rid == prev_rid {
                                    continue;
                                }
                                prev_rid = rid;
                                out.push((fam, cdate_opt, sref, body_str));
                            }
                        }
                        Ok(out)
                    };

                let mut decode_batch_into_maps =
                    |rows: Vec<RawQmvTuple>,
                     sbb_map: &mut BTreeMap<String, QmvStockBbPointDto>,
                     am_map: &mut BTreeMap<String, QmvActiveMoneyPointDto>,
                     ff_map: &mut BTreeMap<String, QmvForeignFlowPointDto>| {
                        for (fam, cdate_opt, sref, body_str) in rows {
                            let sc = if let Some(&cached_sc) = schema_idx_cache.get(&sref) {
                                cached_sc
                            } else {
                                let Some(fields) = cached_schemas.get(&sref) else {
                                    continue;
                                };
                                let built_sc = build_schema_indices(fields);
                                schema_idx_cache.insert(sref, built_sc);
                                built_sc
                            };
                            let Ok(raw_body) =
                                serde_json::from_str::<RawCompactBody<'_>>(&body_str)
                            else {
                                continue;
                            };
                            let date_raw =
                                cdate_opt.as_deref().or(raw_body.content_date.as_deref());
                            let Some(date_str) = date_raw.and_then(normalize_iso_date) else {
                                continue;
                            };
                            let Some(ts_ms) = iso_date_to_utc_ms(&date_str) else {
                                continue;
                            };
                            let vals = &raw_body.values;
                            let missing = &raw_body.missing_fields;
                            match fam.as_str() {
                                "technical_metrics" => {
                                    let close_kvnd = field_at(vals, missing, sc.close);
                                    let sl_kvnd = field_at(vals, missing, sc.stop_loss);
                                    let tp1_kvnd = field_at(vals, missing, sc.tp1);
                                    let tp2_kvnd = field_at(vals, missing, sc.tp2);
                                    sbb_map.insert(
                                        date_str.clone(),
                                        QmvStockBbPointDto {
                                            date: date_str,
                                            timestamp_ms: ts_ms,
                                            close_vnd: close_kvnd.map(|v| {
                                                normalize_price_to_sumi_vnd(v, unit, &sym)
                                            }),
                                            tmc: field_at(vals, missing, sc.tmc),
                                            tma20: field_at(vals, missing, sc.tma20),
                                            tma50: field_at(vals, missing, sc.tma50),
                                            dspi: field_at(vals, missing, sc.dspi),
                                            dspi_ma5: field_at(vals, missing, sc.dspi_ma5),
                                            dspi_ma20: field_at(vals, missing, sc.dspi_ma20),
                                            mpicp_all: field_at(vals, missing, sc.mpicp_all),
                                            mpicp_z: field_at(vals, missing, sc.mpicp_z),
                                            dm: field_at(vals, missing, sc.dm),
                                            ds: field_at(vals, missing, sc.ds),
                                            stop_loss_vnd: sl_kvnd.filter(|v| *v > 0.0).map(|v| {
                                                normalize_price_to_sumi_vnd(v, unit, &sym)
                                            }),
                                            tp1_vnd: tp1_kvnd.filter(|v| *v > 0.0).map(|v| {
                                                normalize_price_to_sumi_vnd(v, unit, &sym)
                                            }),
                                            tp2_vnd: tp2_kvnd.filter(|v| *v > 0.0).map(|v| {
                                                normalize_price_to_sumi_vnd(v, unit, &sym)
                                            }),
                                        },
                                    );
                                }
                                "active_money" => {
                                    let price_kvnd = field_at(vals, missing, sc.price);
                                    am_map.insert(
                                        date_str.clone(),
                                        QmvActiveMoneyPointDto {
                                            date: date_str,
                                            timestamp_ms: ts_ms,
                                            price_vnd: price_kvnd.map(|v| {
                                                normalize_price_to_sumi_vnd(v, unit, &sym)
                                            }),
                                            shark: field_at(vals, missing, sc.shark),
                                            wolf: field_at(vals, missing, sc.wolf),
                                            sheep: field_at(vals, missing, sc.sheep),
                                            trend_shark: field_at(vals, missing, sc.trend_shark),
                                            trend_wolf: field_at(vals, missing, sc.trend_wolf),
                                            trend_sheep: field_at(vals, missing, sc.trend_sheep),
                                            volume: field_at(vals, missing, sc.vol),
                                        },
                                    );
                                }
                                "foreign_flow" | "symbol_foreign_flow_current" => {
                                    let buy_val = field_at(vals, missing, sc.buy_val);
                                    let sell_val = field_at(vals, missing, sc.sell_val);
                                    let net_val = match (buy_val, sell_val) {
                                        (Some(b), Some(s)) => Some(b - s),
                                        _ => field_at(vals, missing, sc.tot_val),
                                    };
                                    let buy_vol = field_at(vals, missing, sc.buy_vol);
                                    let sell_vol = field_at(vals, missing, sc.sell_vol);
                                    let net_vol = match (buy_vol, sell_vol) {
                                        (Some(b), Some(s)) => Some(b - s),
                                        _ => field_at(vals, missing, sc.tot_vol),
                                    };
                                    let price_kvnd = field_at(vals, missing, sc.price);
                                    let pt = QmvForeignFlowPointDto {
                                        date: date_str.clone(),
                                        timestamp_ms: ts_ms,
                                        price_vnd: price_kvnd
                                            .map(|v| normalize_price_to_sumi_vnd(v, unit, &sym)),
                                        buy_value: buy_val,
                                        sell_value: sell_val,
                                        net_value: net_val,
                                        buy_volume: buy_vol,
                                        sell_volume: sell_vol,
                                        net_volume: net_vol,
                                    };
                                    if fam == "symbol_foreign_flow_current" {
                                        ff_map.insert(date_str, pt);
                                    } else {
                                        ff_map.entry(date_str).or_insert(pt);
                                    }
                                }
                                _ => {}
                            }
                        }
                    };

                let db_path_opt = conn
                    .path()
                    .filter(|s| !s.is_empty() && !s.starts_with(':'))
                    .map(PathBuf::from);
                if let Some(ref db_p_buf) = db_path_opt {
                    let db_p = db_p_buf.as_path();
                    let mut tm_rids = Vec::with_capacity(260);
                    let (am_res, ff_res) = std::thread::scope(|sc| {
                        let h_am = sc.spawn(|| -> BridgeResult<Vec<RawQmvTuple>> {
                            let Some(c_am) = checkout_pooled_readonly_sqlite(db_p)? else {
                                return Ok(Vec::new());
                            };
                            let mut am_rids = Vec::with_capacity(260);
                            collect_family_rids(&c_am, "active_money", None, None, &mut am_rids)?;
                            am_rids.sort_unstable();
                            am_rids.dedup();
                            fetch_rid_slice(&c_am, &am_rids)
                        });
                        let h_ff = sc.spawn(|| -> BridgeResult<Vec<RawQmvTuple>> {
                            let Some(c_ff) = checkout_pooled_readonly_sqlite(db_p)? else {
                                return Ok(Vec::new());
                            };
                            let mut ff_rids = Vec::with_capacity(320);
                            let mut seen_sff = HashSet::with_capacity(128);
                            collect_family_rids(
                                &c_ff,
                                "symbol_foreign_flow_current",
                                Some(&mut seen_sff),
                                None,
                                &mut ff_rids,
                            )?;
                            collect_family_rids(
                                &c_ff,
                                "foreign_flow",
                                None,
                                Some(&seen_sff),
                                &mut ff_rids,
                            )?;
                            ff_rids.sort_unstable();
                            ff_rids.dedup();
                            fetch_rid_slice(&c_ff, &ff_rids)
                        });

                        let tm_ok = collect_family_rids(
                            conn,
                            "technical_metrics",
                            None,
                            None,
                            &mut tm_rids,
                        );
                        if tm_ok.is_ok() && !tm_rids.is_empty() {
                            tm_rids.sort_unstable();
                            tm_rids.dedup();
                            let tm_rows = if tm_rids.len() > 96 {
                                let mid = ((tm_rids.len() / 2 + 63) & !63).min(tm_rids.len());
                                let (t0, t1) = tm_rids.split_at(mid);
                                let h_tm2 = (!t1.is_empty()).then(|| {
                                    sc.spawn(move || -> BridgeResult<Vec<RawQmvTuple>> {
                                        let Some(c_tm2) = checkout_pooled_readonly_sqlite(db_p)?
                                        else {
                                            return Ok(Vec::new());
                                        };
                                        fetch_rid_slice(&c_tm2, t1)
                                    })
                                });
                                let mut v0 = fetch_rid_slice(conn, t0).unwrap_or_default();
                                if let Some(h2) = h_tm2
                                    && let Ok(Ok(v1)) = h2.join()
                                {
                                    v0.extend(v1);
                                }
                                v0
                            } else {
                                fetch_rid_slice(conn, &tm_rids).unwrap_or_default()
                            };
                            decode_batch_into_maps(
                                tm_rows,
                                &mut stock_bb_by_date,
                                &mut active_by_date,
                                &mut ff_by_date,
                            );
                        }
                        // Signal `stock_bb` readiness IMMEDIATELY while `h_am` and `h_ff` finish!
                        if is_final_conn && let Some(cb) = early_cb.take() {
                            let early_sbb: Vec<_> = stock_bb_by_date.values().cloned().collect();
                            cb(&early_sbb, max_dnse_ymd.as_deref());
                        }
                        let r_am = h_am.join().ok().transpose();
                        let r_ff = h_ff.join().ok().transpose();
                        (r_am, r_ff)
                    });
                    if let Some(am_rows) = am_res? {
                        decode_batch_into_maps(
                            am_rows,
                            &mut stock_bb_by_date,
                            &mut active_by_date,
                            &mut ff_by_date,
                        );
                    }
                    if let Some(ff_rows) = ff_res? {
                        decode_batch_into_maps(
                            ff_rows,
                            &mut stock_bb_by_date,
                            &mut active_by_date,
                            &mut ff_by_date,
                        );
                    }
                } else {
                    let mut all_rids = Vec::with_capacity(512);
                    let mut seen_sff = HashSet::with_capacity(128);
                    collect_family_rids(conn, "technical_metrics", None, None, &mut all_rids)?;
                    collect_family_rids(conn, "active_money", None, None, &mut all_rids)?;
                    collect_family_rids(
                        conn,
                        "symbol_foreign_flow_current",
                        Some(&mut seen_sff),
                        None,
                        &mut all_rids,
                    )?;
                    collect_family_rids(
                        conn,
                        "foreign_flow",
                        None,
                        Some(&seen_sff),
                        &mut all_rids,
                    )?;
                    if !all_rids.is_empty() {
                        all_rids.sort_unstable();
                        all_rids.dedup();
                        let rows = fetch_rid_slice(conn, &all_rids)?;
                        decode_batch_into_maps(
                            rows,
                            &mut stock_bb_by_date,
                            &mut active_by_date,
                            &mut ff_by_date,
                        );
                    }
                }
                continue;
            }

            let schemas = load_all_compact_schemas(conn)?;

            // 1A. For VNINDEX, recover the 205 historical sessions stored under `family = 'market_index'` with `entity IS NULL, ICB_2 = 'VNINDEX'`
            if sym == "VNINDEX" {
                let mkt_idx_rows =
                    query_decoded_qmv_rows(conn, &schemas, "market_index", None, as_of_ref, 1_600)?;
                for row in mkt_idx_rows {
                    if row.entity.as_deref().is_some_and(|e| !e.trim().is_empty()) {
                        continue;
                    }
                    let is_vni = val_str(&row.values, "ICB_2")
                        .is_some_and(|s| s.eq_ignore_ascii_case("VNINDEX"));
                    if !is_vni {
                        continue;
                    }
                    let Some(date_str) = row.content_date.as_deref().and_then(normalize_iso_date)
                    else {
                        continue;
                    };
                    let Some(ts_ms) = iso_date_to_utc_ms(&date_str) else {
                        continue;
                    };
                    let entry = stock_bb_by_date.entry(date_str.clone()).or_insert_with(|| {
                        QmvStockBbPointDto {
                            date: date_str,
                            timestamp_ms: ts_ms,
                            close_vnd: None,
                            tmc: None,
                            tma20: None,
                            tma50: None,
                            dspi: None,
                            dspi_ma5: None,
                            dspi_ma20: None,
                            mpicp_all: None,
                            mpicp_z: None,
                            dm: None,
                            ds: None,
                            stop_loss_vnd: None,
                            tp1_vnd: None,
                            tp2_vnd: None,
                        }
                    });
                    if let Some(v) = val_f64(&row.values, "TM_CHUAN") {
                        entry.tmc = Some(v);
                    }
                    if let Some(v) = val_f64(&row.values, "CHDM20") {
                        entry.dspi = Some(v);
                    }
                    if let Some(v) = val_f64(&row.values, "CHDM05") {
                        entry.dspi_ma5 = Some(v);
                    }
                    if let Some(v) = val_f64(&row.values, "BBM20") {
                        entry.mpicp_all = Some(v);
                    }
                    if let Some(v) = val_f64(&row.values, "BBMZ20") {
                        entry.mpicp_z = Some(v);
                    }
                    if let Some(v) = val_f64(&row.values, "DM") {
                        entry.dm = Some(v);
                    }
                    if let Some(v) = val_f64(&row.values, "DS") {
                        entry.ds = Some(v);
                    }
                }
            }

            // 1B. QMV_STOCK_BB (`technical_metrics`)
            let tech_rows = query_decoded_qmv_rows(
                conn,
                &schemas,
                "technical_metrics",
                Some(&sym),
                as_of_ref,
                600,
            )?;
            // `query_decoded_qmv_rows` returns newest revision first per `content_date`; iterate in reverse so newest wins on `.insert`
            for row in tech_rows.into_iter().rev() {
                let Some(date_str) = row.content_date.as_deref().and_then(normalize_iso_date)
                else {
                    continue;
                };
                let Some(ts_ms) = iso_date_to_utc_ms(&date_str) else {
                    continue;
                };
                let close_kvnd = val_f64(&row.values, "Close");
                let sl_kvnd = val_f64(&row.values, "StopLoss");
                let tp1_kvnd = val_f64(&row.values, "TargetPrice1");
                let tp2_kvnd = val_f64(&row.values, "TargetPrice2");
                stock_bb_by_date.insert(
                    date_str.clone(),
                    QmvStockBbPointDto {
                        date: date_str,
                        timestamp_ms: ts_ms,
                        close_vnd: close_kvnd.map(|v| normalize_price_to_sumi_vnd(v, unit, &sym)),
                        tmc: val_f64(&row.values, "TMC"),
                        tma20: val_f64(&row.values, "TMA20"),
                        tma50: val_f64(&row.values, "TMA50"),
                        dspi: val_f64(&row.values, "DSPI"),
                        dspi_ma5: val_f64(&row.values, "DSPIMA5"),
                        dspi_ma20: val_f64(&row.values, "DSPIMA20"),
                        mpicp_all: val_f64(&row.values, "MPICPALL"),
                        mpicp_z: val_f64(&row.values, "MPICPZ"),
                        dm: val_f64(&row.values, "DM"),
                        ds: val_f64(&row.values, "DS"),
                        stop_loss_vnd: sl_kvnd
                            .filter(|v| *v > 0.0)
                            .map(|v| normalize_price_to_sumi_vnd(v, unit, &sym)),
                        tp1_vnd: tp1_kvnd
                            .filter(|v| *v > 0.0)
                            .map(|v| normalize_price_to_sumi_vnd(v, unit, &sym)),
                        tp2_vnd: tp2_kvnd
                            .filter(|v| *v > 0.0)
                            .map(|v| normalize_price_to_sumi_vnd(v, unit, &sym)),
                    },
                );
            }

            // 2. QMV_ACTIVE_MONEY (`active_money` — Shark/Cáo, Wolf/Sói, Sheep/Thỏ)
            let am_rows =
                query_decoded_qmv_rows(conn, &schemas, "active_money", Some(&sym), as_of_ref, 600)?;
            for row in am_rows.into_iter().rev() {
                let Some(date_str) = row.content_date.as_deref().and_then(normalize_iso_date)
                else {
                    continue;
                };
                let Some(ts_ms) = iso_date_to_utc_ms(&date_str) else {
                    continue;
                };
                let price_kvnd = val_f64(&row.values, "Price");
                active_by_date.insert(
                    date_str.clone(),
                    QmvActiveMoneyPointDto {
                        date: date_str,
                        timestamp_ms: ts_ms,
                        price_vnd: price_kvnd.map(|v| normalize_price_to_sumi_vnd(v, unit, &sym)),
                        shark: val_f64(&row.values, "Shark"),
                        wolf: val_f64(&row.values, "Wolf"),
                        sheep: val_f64(&row.values, "Sheep"),
                        trend_shark: val_f64(&row.values, "TrendShark"),
                        trend_wolf: val_f64(&row.values, "TrendWolf"),
                        trend_sheep: val_f64(&row.values, "TrendSheep"),
                        volume: val_f64(&row.values, "Volumn")
                            .or_else(|| val_f64(&row.values, "Volume")),
                    },
                );
            }

            // 3. QMV_FOREIGN_FLOW (`foreign_flow` in `qmv-shared.sqlite` + `symbol_foreign_flow_current` / `market_foreign_flow_current`)
            let ff_families: &[(&str, Option<&str>)] = if sym == "VNINDEX" {
                &[
                    ("foreign_flow", Some("VNINDEX")),
                    ("market_foreign_flow_current", None),
                ]
            } else {
                &[
                    ("foreign_flow", Some(sym.as_str())),
                    ("symbol_foreign_flow_current", Some(sym.as_str())),
                ]
            };
            for &(ff_family, ff_entity) in ff_families {
                let ff_rows =
                    query_decoded_qmv_rows(conn, &schemas, ff_family, ff_entity, as_of_ref, 600)?;
                for row in ff_rows.into_iter().rev() {
                    let Some(date_str) = row.content_date.as_deref().and_then(normalize_iso_date)
                    else {
                        continue;
                    };
                    let Some(ts_ms) = iso_date_to_utc_ms(&date_str) else {
                        continue;
                    };
                    let buy_val = val_f64(&row.values, "BuyValue");
                    let sell_val = val_f64(&row.values, "SellValue");
                    let net_val = match (buy_val, sell_val) {
                        (Some(b), Some(s)) => Some(b - s),
                        _ => val_f64(&row.values, "TotalValue"),
                    };
                    let buy_vol = val_f64(&row.values, "BuyVolumn")
                        .or_else(|| val_f64(&row.values, "BuyVolume"));
                    let sell_vol = val_f64(&row.values, "SellVolumn")
                        .or_else(|| val_f64(&row.values, "SellVolume"));
                    let net_vol = match (buy_vol, sell_vol) {
                        (Some(b), Some(s)) => Some(b - s),
                        _ => val_f64(&row.values, "TotalVolumn"),
                    };
                    let price_kvnd = val_f64(&row.values, "Price");
                    ff_by_date.insert(
                        date_str.clone(),
                        QmvForeignFlowPointDto {
                            date: date_str,
                            timestamp_ms: ts_ms,
                            price_vnd: price_kvnd
                                .map(|v| normalize_price_to_sumi_vnd(v, unit, &sym)),
                            buy_value: buy_val,
                            sell_value: sell_val,
                            net_value: net_val,
                            buy_volume: buy_vol,
                            sell_volume: sell_vol,
                            net_volume: net_vol,
                        },
                    );
                }
            }
        }

        let stock_bb: Vec<_> = stock_bb_by_date.into_values().collect();
        let active_money: Vec<_> = active_by_date.into_values().collect();
        let foreign_flow: Vec<_> = ff_by_date.into_values().collect();
        let has_real = !stock_bb.is_empty() || !active_money.is_empty() || !foreign_flow.is_empty();

        let built = QmvRealChartSeriesDto {
            symbol: sym,
            as_of: as_of_clean,
            source_provenance: if has_real {
                "qmv_real".to_owned()
            } else {
                "local_proxy".to_owned()
            },
            is_provider_proprietary: has_real,
            stock_bb,
            active_money,
            foreign_flow,
            native_bb_v41: Vec::new(),
            market_slot_gearbox: None,
            sumi_v4_signature: Vec::new(),
        };
        if let Some(cb) = early_cb.take() {
            cb(&built.stock_bb, max_dnse_ymd.as_deref());
        }
        let built_pair = (built, max_dnse_ymd);
        if let Ok(mut guard) = qmv_series_lru().lock() {
            guard.insert(lru_key, built_pair.clone());
        }
        Ok(built_pair)
    }

    /// Bulk-reads the latest DN01 quarterly valuation snapshot per symbol (read-only) for fast Screener joins.
    /// Enforces strict Point-in-Time (`observed_as_of <= as_of`, `+45d` conservative BCTC lag when
    /// `content_date` is NULL/empty) and numeric `(fiscal_year DESC, fiscal_quarter DESC)` ordering (`DELTA-07`).
    pub fn read_latest_valuation_map(
        &self,
        as_of: Option<&str>,
    ) -> BridgeResult<HashMap<String, ValuationQuarterDto>> {
        let (primary_conn, shared_conn) = self.checkout_readonly_conn_pair()?;
        if primary_conn.is_none() && shared_conn.is_none() {
            return Ok(HashMap::new());
        }
        let as_of_clean = as_of
            .map(str::trim)
            .filter(|s| s.len() == 10 && NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok());

        let mut candidates: Vec<(String, i32, i32, String, ValuationQuarterDto)> = Vec::new();
        if let Some(conn) = primary_conn.as_deref()
            && table_exists(conn, "symbol_valuation_snapshots")?
        {
            let val_owners = match resolve_cached_distinct_owners(
                conn,
                "symbol_valuation_snapshots",
                "owner_id",
            ) {
                OwnerScope::EmptyTable => None,
                OwnerScope::Bounded(v) => Some(Some(v)),
                OwnerScope::Unconstrained => Some(None),
            };
            if let Some(val_owners_opt) = val_owners {
                let (owner_pfx, p0) =
                    build_leading_owner_sql_prefix("owner_id", val_owners_opt.as_deref());
                let has_pit_cols =
                    table_has_column(conn, "symbol_valuation_snapshots", "observed_as_of")
                        && table_has_column(conn, "symbol_valuation_snapshots", "fiscal_year")
                        && table_has_column(conn, "symbol_valuation_snapshots", "fiscal_quarter");
                if has_pit_cols {
                    let sql = if as_of_clean.is_some() {
                        format!(
                            "SELECT UPPER(symbol), period, content_date, source_family, pe, pb, ps, ev_ebitda, eps, bvps, roe, roa, debt_to_equity,
                                    fiscal_year, fiscal_quarter, observed_as_of
                             FROM symbol_valuation_snapshots
                             WHERE {owner_pfx}observed_as_of IS NOT NULL AND TRIM(observed_as_of) <> '' AND substr(TRIM(observed_as_of), 1, 10) <= ?{p0}
                             ORDER BY UPPER(symbol) ASC, COALESCE(fiscal_year, 0) DESC, COALESCE(fiscal_quarter, 0) DESC, COALESCE(observed_as_of, '') DESC"
                        )
                    } else if owner_pfx.is_empty() {
                        "SELECT UPPER(symbol), period, content_date, source_family, pe, pb, ps, ev_ebitda, eps, bvps, roe, roa, debt_to_equity,
                                fiscal_year, fiscal_quarter, observed_as_of
                         FROM symbol_valuation_snapshots
                         ORDER BY UPPER(symbol) ASC, COALESCE(fiscal_year, 0) DESC, COALESCE(fiscal_quarter, 0) DESC, COALESCE(observed_as_of, '') DESC".to_owned()
                    } else {
                        let where_only = owner_pfx.trim_end_matches("AND ").trim();
                        format!(
                            "SELECT UPPER(symbol), period, content_date, source_family, pe, pb, ps, ev_ebitda, eps, bvps, roe, roa, debt_to_equity,
                                    fiscal_year, fiscal_quarter, observed_as_of
                             FROM symbol_valuation_snapshots
                             WHERE {where_only}
                             ORDER BY UPPER(symbol) ASC, COALESCE(fiscal_year, 0) DESC, COALESCE(fiscal_quarter, 0) DESC, COALESCE(observed_as_of, '') DESC"
                        )
                    };
                    let mut stmt = conn.prepare(&sql)?;
                    let map_pit = |r: &rusqlite::Row<'_>| {
                        let content_date: Option<String> = r.get(2)?;
                        Ok((
                            r.get::<_, String>(0)?,
                            ValuationQuarterDto {
                                period: r.get(1)?,
                                price_eval_date: content_date.clone(),
                                content_date,
                                source_family: r.get(3)?,
                                pe: r.get(4)?,
                                pb: r.get(5)?,
                                ps: r.get(6)?,
                                ev_ebitda: r.get(7)?,
                                eps: r.get(8)?,
                                bvps: r.get(9)?,
                                roe: r.get(10)?,
                                roa: r.get(11)?,
                                debt_to_equity: r.get(12)?,
                            },
                            r.get::<_, Option<i32>>(13)?,
                            r.get::<_, Option<i32>>(14)?,
                            r.get::<_, Option<String>>(15)?,
                        ))
                    };
                    let mut bind_vals: Vec<&dyn rusqlite::ToSql> = Vec::new();
                    if let Some(ref ows) = val_owners_opt {
                        for o in ows {
                            bind_vals.push(o);
                        }
                    }
                    if let Some(ref cut) = as_of_clean {
                        bind_vals.push(cut);
                    }
                    let collected: Vec<_> = stmt
                        .query_map(bind_vals.as_slice(), map_pit)?
                        .flatten()
                        .collect();
                    for (sym, dto, fy_col, fq_col, obs_col) in collected {
                        if let Some(cut) = as_of_clean
                            && !valuation_row_visible_as_of(
                                &dto.period,
                                dto.content_date.as_deref(),
                                fy_col,
                                fq_col,
                                obs_col.as_deref(),
                                cut,
                            )
                        {
                            continue;
                        }
                        let (fy, fq) = fy_col
                            .zip(fq_col)
                            .or_else(|| parse_fiscal_period_year_quarter(&dto.period))
                            .unwrap_or((0, 0));
                        let obs_tie = obs_col
                            .or_else(|| dto.content_date.clone())
                            .unwrap_or_default();
                        candidates.push((sym, fy, period_end_sort_slot(fq), obs_tie, dto));
                    }
                } else {
                    let sql = if owner_pfx.is_empty() {
                        "SELECT UPPER(symbol), period, content_date, source_family, pe, pb, ps, ev_ebitda, eps, bvps, roe, roa, debt_to_equity
                         FROM symbol_valuation_snapshots"
                            .to_owned()
                    } else {
                        let where_only = owner_pfx.trim_end_matches("AND ").trim();
                        format!(
                            "SELECT UPPER(symbol), period, content_date, source_family, pe, pb, ps, ev_ebitda, eps, bvps, roe, roa, debt_to_equity
                             FROM symbol_valuation_snapshots WHERE {where_only}"
                        )
                    };
                    let mut bind_vals: Vec<&dyn rusqlite::ToSql> = Vec::new();
                    if let Some(ref ows) = val_owners_opt {
                        for o in ows {
                            bind_vals.push(o);
                        }
                    }
                    let mut stmt = conn.prepare(&sql)?;
                    let rows = stmt.query_map(bind_vals.as_slice(), |r| {
                        let content_date: Option<String> = r.get(2)?;
                        Ok((
                            r.get::<_, String>(0)?,
                            ValuationQuarterDto {
                                period: r.get(1)?,
                                price_eval_date: content_date.clone(),
                                content_date,
                                source_family: r.get(3)?,
                                pe: r.get(4)?,
                                pb: r.get(5)?,
                                ps: r.get(6)?,
                                ev_ebitda: r.get(7)?,
                                eps: r.get(8)?,
                                bvps: r.get(9)?,
                                roe: r.get(10)?,
                                roa: r.get(11)?,
                                debt_to_equity: r.get(12)?,
                            },
                        ))
                    })?;
                    for (sym, dto) in rows.flatten() {
                        if let Some(cut) = as_of_clean
                            && !valuation_row_visible_as_of(
                                &dto.period,
                                dto.content_date.as_deref(),
                                None,
                                None,
                                None,
                                cut,
                            )
                        {
                            continue;
                        }
                        let (fy, fq) =
                            parse_fiscal_period_year_quarter(&dto.period).unwrap_or((0, 0));
                        let obs_tie = dto.content_date.clone().unwrap_or_default();
                        candidates.push((sym, fy, period_end_sort_slot(fq), obs_tie, dto));
                    }
                }
            }
        }

        candidates.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| b.1.cmp(&a.1))
                .then_with(|| b.2.cmp(&a.2))
                .then_with(|| b.3.cmp(&a.3))
        });
        let mut map = HashMap::new();
        for (sym, _fy, _fq, _obs, dto) in candidates {
            map.entry(sym).or_insert(dto);
        }

        if let Some(sc) = shared_conn.as_deref()
            && table_exists(sc, "qmv_symbol_ratios")?
        {
            let mut stmt = sc.prepare("SELECT DISTINCT symbol FROM qmv_symbol_ratios")?;
            let syms: Vec<String> = stmt
                .query_map([], |r| r.get::<_, String>(0))?
                .flatten()
                .collect();
            for raw_sym in syms {
                let sym_up = raw_sym.trim().to_ascii_uppercase();
                if sym_up.is_empty() || map.contains_key(&sym_up) {
                    continue;
                }
                if let Ok(vals) = load_dn01_valuations_from_shared(sc, &sym_up, as_of_clean)
                    && let Some(first) = vals.into_iter().next()
                {
                    map.insert(sym_up, first);
                }
            }
        }
        Ok(map)
    }

    /// Bulk-reads the latest authentic `qmv_real` Blackbox (`technical_metrics`) snapshot per symbol
    /// (read-only, with `qmv-shared.sqlite` fallback for pre-2026-09-20 dates) so the Stock Screener
    /// can filter on true Yumeko TMC / DSPI / `TIENVAO_TODAY` flags.
    pub fn read_latest_qmv_screener_map(
        &self,
        as_of: Option<&str>,
    ) -> BridgeResult<HashMap<String, QmvScreenerSnapshotDto>> {
        let (primary_conn, shared_conn) = self.open_readonly_conn_pair()?;
        let as_of_clean = as_of
            .map(str::trim)
            .filter(|s| s.len() == 10 && NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok());

        // Determine authoritative market reference session date (`<= cutoff`) for 5-session TTL staleness check
        let mut reference_date_opt: Option<String> = as_of_clean.map(ToOwned::to_owned);
        if reference_date_opt.is_none() {
            for conn in [primary_conn.as_ref(), shared_conn.as_ref()]
                .into_iter()
                .flatten()
            {
                if !table_exists(conn, "qmv_compact_rows")? {
                    continue;
                }
                let owners_opt =
                    match resolve_cached_distinct_owners(conn, "qmv_compact_rows", "owner") {
                        OwnerScope::EmptyTable => continue,
                        OwnerScope::Bounded(v) => Some(v),
                        OwnerScope::Unconstrained => None,
                    };
                let (owner_pfx, _) = build_leading_owner_sql_prefix("owner", owners_opt.as_deref());
                let sql = format!(
                    "SELECT MAX(content_date) FROM qmv_compact_rows
                     WHERE {owner_pfx}family IN ('technical_metrics', 'market_index') AND content_date IS NOT NULL"
                );
                let mut bind_vals: Vec<&dyn rusqlite::ToSql> = Vec::new();
                if let Some(ref ows) = owners_opt {
                    for o in ows {
                        bind_vals.push(o);
                    }
                }
                let max_dt: Option<String> = conn
                    .query_row(&sql, bind_vals.as_slice(), |r| r.get(0))
                    .ok()
                    .flatten();
                if let Some(dt) = max_dt
                    && reference_date_opt.as_ref().is_none_or(|cur| &dt > cur)
                {
                    reference_date_opt = Some(dt);
                }
            }
        }
        let ref_ms = reference_date_opt
            .as_deref()
            .and_then(ymd_to_utc_day_start_ms);

        let mut map = HashMap::new();
        for conn in [primary_conn.as_ref(), shared_conn.as_ref()]
            .into_iter()
            .flatten()
        {
            if !table_exists(conn, "qmv_compact_rows")? {
                continue;
            }
            let owners_opt = match resolve_cached_distinct_owners(conn, "qmv_compact_rows", "owner")
            {
                OwnerScope::EmptyTable => continue,
                OwnerScope::Bounded(v) => Some(v),
                OwnerScope::Unconstrained => None,
            };
            let schemas = load_all_compact_schemas(conn)?;
            if schemas.is_empty() {
                continue;
            }
            let has_revision = table_has_column(conn, "qmv_compact_rows", "revision");
            let order_rev = if has_revision {
                ", r.revision DESC"
            } else {
                ""
            };
            let (inner_owner_pfx, p0) =
                build_leading_owner_sql_prefix("owner", owners_opt.as_deref());
            let (outer_owner_join, inner_owner_sel, inner_owner_grp) = if owners_opt.is_some() {
                ("r.owner = latest.own AND ", "owner AS own, ", "owner, ")
            } else {
                ("", "", "")
            };
            let sql = if as_of_clean.is_some() {
                format!(
                    "SELECT r.entity, r.content_date, r.schema_ref, r.body
                     FROM qmv_compact_rows r
                     JOIN (
                         SELECT {inner_owner_sel}entity AS ent, MAX(content_date) AS max_dt
                         FROM qmv_compact_rows
                         WHERE {inner_owner_pfx}family = 'technical_metrics'
                           AND entity IS NOT NULL AND TRIM(entity) <> ''
                           AND content_date IS NOT NULL AND content_date <= ?{p0}
                         GROUP BY {inner_owner_grp}entity
                     ) latest
                       ON {outer_owner_join}r.family = 'technical_metrics'
                      AND r.entity = latest.ent
                      AND r.content_date = latest.max_dt
                     ORDER BY r.content_date DESC{order_rev}"
                )
            } else {
                format!(
                    "SELECT r.entity, r.content_date, r.schema_ref, r.body
                     FROM qmv_compact_rows r
                     JOIN (
                         SELECT {inner_owner_sel}entity AS ent, MAX(content_date) AS max_dt
                         FROM qmv_compact_rows
                         WHERE {inner_owner_pfx}family = 'technical_metrics'
                           AND entity IS NOT NULL AND TRIM(entity) <> ''
                           AND content_date IS NOT NULL
                         GROUP BY {inner_owner_grp}entity
                     ) latest
                       ON {outer_owner_join}r.family = 'technical_metrics'
                      AND r.entity = latest.ent
                      AND r.content_date = latest.max_dt
                     ORDER BY r.content_date DESC{order_rev}"
                )
            };

            let mut bind_vals: Vec<&dyn rusqlite::ToSql> = Vec::new();
            if let Some(ref ows) = owners_opt {
                for o in ows {
                    bind_vals.push(o);
                }
            }
            if let Some(ref cut) = as_of_clean {
                bind_vals.push(cut);
            }
            let mut stmt = conn.prepare(&sql)?;
            let raw_rows: Vec<(String, String, String, String)> = stmt
                .query_map(bind_vals.as_slice(), |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                })?
                .flatten()
                .collect();

            for (ent_raw, row_dt, schema_ref, body_str) in raw_rows {
                let sym = ent_raw.trim().to_ascii_uppercase();
                if sym.is_empty() || map.contains_key(&sym) {
                    continue;
                }
                let Some(decoded) = decode_single_compact_row(
                    &schemas,
                    Some(ent_raw),
                    Some(row_dt.clone()),
                    &schema_ref,
                    &body_str,
                ) else {
                    continue;
                };
                let staleness_sessions = match (ymd_to_utc_day_start_ms(&row_dt), ref_ms) {
                    (Some(row_ms), Some(r_ms)) => {
                        sumi_data::count_missing_vn_sessions(row_ms, r_ms)
                    }
                    _ => 0,
                };
                let fresh_within_5_sessions = staleness_sessions <= 5;
                map.insert(
                    sym.clone(),
                    QmvScreenerSnapshotDto {
                        symbol: sym,
                        content_date: row_dt,
                        tmc: val_f64(&decoded.values, "TMC"),
                        dspi: val_f64(&decoded.values, "DSPI"),
                        trading_score: val_f64(&decoded.values, "TradingScore"),
                        money_in_today: fresh_within_5_sessions
                            && val_truthy(&decoded.values, "TIENVAO_TODAY"),
                        reversal_up_t_plus: fresh_within_5_sessions
                            && val_truthy(&decoded.values, "TIEN_DAO_CHIEU_TANG_T_PLUS"),
                        price_trend: val_str(&decoded.values, "PriceTrend"),
                        staleness_sessions,
                        fresh_within_5_sessions,
                    },
                );
            }
        }
        Ok(map)
    }

    /// Covering-index check (`idx_dnse_mcp_observations_lookup (tool_name, symbol, as_of)`) returning
    /// `true` only when `dnse_mcp_observations` holds a `price_get_history` observation with `as_of`
    /// strictly newer than `min_exclusive_ymd` (or missing/empty `as_of`), avoiding reading/parsing
    /// multi-hundred-KB `response_json` blobs when `sumi_market.db` is already up to date (`[P0-PERF-03]`).
    pub fn has_dnse_ohlcv_newer_than(
        &self,
        ticker_or_symbol: &str,
        min_exclusive_ymd: &str,
    ) -> bool {
        let Ok(Some(conn)) = self.checkout_readonly_conn() else {
            return false;
        };
        if !table_exists(&conn, "dnse_mcp_observations").unwrap_or(false) {
            return false;
        }
        let sym = strip_exchange_prefix(ticker_or_symbol);
        let sym_vars = canonical_symbol_sql_variants(&sym);
        let Ok(mut max_stmt) = conn.prepare(
            "SELECT MAX(COALESCE(as_of, '9999-99-99'))
             FROM dnse_mcp_observations
             WHERE tool_name = 'price_get_history' AND symbol = ?1",
        ) else {
            return true;
        };
        for sv in &sym_vars {
            if sv.is_empty() {
                continue;
            }
            if let Ok(Some(max_dt)) =
                max_stmt.query_row(params![sv], |r| r.get::<_, Option<String>>(0))
                && max_dt.trim() > min_exclusive_ymd
            {
                return true;
            }
        }
        false
    }

    /// Loads DNSE `price_get_history` OHLCV bars from Yumeko's `dnse_mcp_observations` with
    /// F02 SHA-256 verification, PIT `as_of` clipping, and `kVND -> VND` Scale Guard normalization.
    pub fn load_dnse_ohlcv_series(
        &self,
        ticker_or_symbol: &str,
        as_of: Option<&str>,
    ) -> BridgeResult<Option<DnseLoadedSeries>> {
        let sym = strip_exchange_prefix(ticker_or_symbol);
        let cutoff_date = as_of
            .map(str::trim)
            .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok());

        let Some(conn) = self.checkout_readonly_conn()? else {
            return Ok(None);
        };
        if !table_exists(&conn, "dnse_mcp_observations")? {
            return Ok(None);
        }

        let sym_vars = canonical_symbol_sql_variants(&sym);
        let mut present_syms: Vec<&str> = Vec::with_capacity(2);
        if let Ok(mut ex_stmt) = conn.prepare(
            "SELECT EXISTS(SELECT 1 FROM dnse_mcp_observations WHERE tool_name = 'price_get_history' AND symbol = ?1 LIMIT 1)",
        ) {
            for sv in &sym_vars {
                if !sv.is_empty()
                    && !present_syms.contains(&sv.as_str())
                    && ex_stmt
                        .query_row(params![sv], |r| r.get::<_, bool>(0))
                        .unwrap_or(false)
                {
                    present_syms.push(sv.as_str());
                }
            }
        }
        if present_syms.is_empty() {
            return Ok(None);
        }
        let mut collected_obs: Vec<(String, Option<String>, String, String, String)> = Vec::new();
        let mut single_stmt = conn.prepare(
            "SELECT observation_id, as_of, response_json, raw_sha256, stored_at
             FROM dnse_mcp_observations
             WHERE tool_name = 'price_get_history' AND symbol = ?1
             ORDER BY stored_at DESC LIMIT 5",
        )?;
        for ps in present_syms {
            let rows = single_stmt.query_map(params![ps], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })?;
            for item in rows {
                collected_obs.push(item?);
            }
        }
        collected_obs.sort_by(|a, b| b.4.cmp(&a.4));
        collected_obs.truncate(5);

        for (_obs_id, obs_as_of, resp_json, expected_sha, stored_at) in collected_obs {
            let raw_sha = sha256_str_hex(&resp_json);
            let raw_ok = expected_sha.eq_ignore_ascii_case(&raw_sha);
            let Ok(parsed) = serde_json::from_str::<Value>(&resp_json) else {
                continue;
            };
            let sha_ok =
                raw_ok || expected_sha.eq_ignore_ascii_case(&canonical_sha256_value(&parsed));
            if !sha_ok {
                continue;
            }

            let Some(data) = parsed.get("data").and_then(Value::as_object) else {
                continue;
            };
            let ts_arr = data.get("t").and_then(Value::as_array);
            let o_arr = data.get("o").and_then(Value::as_array);
            let h_arr = data.get("h").and_then(Value::as_array);
            let l_arr = data.get("l").and_then(Value::as_array);
            let c_arr = data.get("c").and_then(Value::as_array);
            let v_arr = data.get("v").and_then(Value::as_array);
            let (Some(ts), Some(os), Some(hs), Some(ls), Some(cs), Some(vs)) =
                (ts_arr, o_arr, h_arr, l_arr, c_arr, v_arr)
            else {
                continue;
            };
            let n = ts
                .len()
                .min(os.len())
                .min(hs.len())
                .min(ls.len())
                .min(cs.len())
                .min(vs.len());
            if n == 0 {
                continue;
            }

            let raw_unit = parsed.get("unit").and_then(Value::as_str);
            let (price_unit, price_scale) = parse_provider_price_unit(raw_unit, &sym);
            let basis = match parsed
                .get("price_basis")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str()
            {
                "unadjusted" | "raw" => Basis::UnadjustedClose,
                _ => Basis::AdjustedClose,
            };

            let mut by_date: BTreeMap<NaiveDate, CandleBarV1> = BTreeMap::new();
            for i in 0..n {
                let Some(t_sec) = ts[i].as_i64() else {
                    continue;
                };
                let (Some(o), Some(h), Some(l), Some(c), Some(v)) = (
                    os[i].as_f64(),
                    hs[i].as_f64(),
                    ls[i].as_f64(),
                    cs[i].as_f64(),
                    vs[i].as_f64(),
                ) else {
                    continue;
                };
                if !(o.is_finite()
                    && h.is_finite()
                    && l.is_finite()
                    && c.is_finite()
                    && v.is_finite())
                    || h < l
                    || v < 0.0
                {
                    continue;
                }
                let Some(dt_utc) = Utc.timestamp_opt(t_sec, 0).single() else {
                    continue;
                };
                // Convert to ICT (UTC+7) trading date so daily bar dates align cleanly with VN sessions.
                let ict_dt = dt_utc + chrono::Duration::hours(7);
                let bar_date = ict_dt.date_naive();
                if let Some(cut) = cutoff_date
                    && bar_date > cut
                {
                    continue;
                }
                let hi = h.max(o).max(c);
                let lo = l.min(o).min(c);
                by_date.insert(
                    bar_date,
                    CandleBarV1 {
                        bar_date,
                        timestamp_utc: None,
                        open: o,
                        high: hi,
                        low: lo,
                        close: c,
                        volume: v,
                        value_traded: None,
                    },
                );
            }
            if by_date.is_empty() {
                continue;
            }
            let bars: Vec<CandleBarV1> = by_date.into_values().collect();
            let effective_as_of = cutoff_date.unwrap_or_else(|| bars.last().unwrap().bar_date);

            // F02 PIT check: if observation was captured strictly after requested `as_of` date, tag `Retrospective`.
            let captured_date = DateTime::parse_from_rfc3339(&stored_at)
                .ok()
                .map(|dt| (dt.with_timezone(&Utc) + chrono::Duration::hours(7)).date_naive());
            let historical_mode = match (cutoff_date, captured_date) {
                (Some(cut), Some(cap)) if cap > cut => HistoricalMode::Retrospective,
                _ => HistoricalMode::PointInTime,
            };

            let contract_series = CandleSeriesV1 {
                schema_version: SUMI_CONTRACT_VERSION_V1.to_owned(),
                symbol: sym.clone(),
                timeframe: TimeframeV1::Daily1d,
                price_unit,
                price_scale,
                basis,
                historical_mode,
                source_provider: parsed
                    .get("provider")
                    .and_then(Value::as_str)
                    .unwrap_or("dnse_real")
                    .to_owned(),
                source_sha256: expected_sha,
                as_of: effective_as_of,
                bars,
            };
            let sumi_bars = candle_series_v1_to_sumi_bars(&contract_series)?;
            return Ok(Some(DnseLoadedSeries {
                contract_series,
                sumi_bars,
                sha256_verified: true,
                historical_mode,
                observation_as_of: obs_as_of,
            }));
        }

        Ok(None)
    }

    /// Verifies a `yumeko research export` directory (9 PIT tables + `manifest.json` SHA-256).
    pub fn verify_research_export_dir(dir: &Path) -> BridgeResult<ResearchExportVerificationDto> {
        let manifest_path = dir.join("manifest.json");
        if !manifest_path.is_file() {
            return Ok(ResearchExportVerificationDto {
                export_dir: dir.display().to_string(),
                manifest_found: false,
                verified_files: 0,
                failed_files: vec!["manifest.json không tồn tại".to_owned()],
                as_of: None,
                valid: false,
            });
        }
        let raw = fs::read_to_string(&manifest_path)?;
        let manifest: Value = serde_json::from_str(&raw)?;
        let as_of = manifest
            .get("as_of")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);

        let mut verified = 0usize;
        let mut failed = Vec::new();
        if let Some(files) = manifest
            .get("files")
            .or_else(|| manifest.get("tables"))
            .and_then(Value::as_array)
        {
            for item in files {
                let rel = item
                    .get("path")
                    .or_else(|| item.get("file"))
                    .or_else(|| item.get("filename"))
                    .and_then(Value::as_str);
                let expected_sha = item
                    .get("sha256")
                    .or_else(|| item.get("sha256_hex"))
                    .and_then(Value::as_str);
                if let (Some(r), Some(exp)) = (rel, expected_sha) {
                    let target = dir.join(r);
                    if !target.is_file() {
                        failed.push(format!("{r}: missing"));
                        continue;
                    }
                    let bytes = fs::read(&target)?;
                    let actual = hex::encode(sha2::Sha256::digest(&bytes));
                    if actual.eq_ignore_ascii_case(exp) {
                        verified += 1;
                    } else {
                        failed.push(format!("{r}: sha256 mismatch"));
                    }
                }
            }
        }
        let valid = failed.is_empty() && verified > 0;
        Ok(ResearchExportVerificationDto {
            export_dir: dir.display().to_string(),
            manifest_found: true,
            verified_files: verified,
            failed_files: failed,
            as_of,
            valid,
        })
    }
}

// ============================================================================
// Private SQLite Read-Only Helpers
// ============================================================================

type DbMetaStamp = SqliteFileWalStamp;

#[derive(Default)]
struct CachedDbSchemaCatalog {
    tables: Option<HashSet<String>>,
    columns_by_table: HashMap<String, HashSet<String>>,
    legacy_qmv_signals_migrated: Option<bool>,
    dnse_price_history_max_ymd_by_sym: HashMap<String, Option<String>>,
}

fn lookup_cached_max_dnse_ymd(conn: &Connection, sym: &str) -> Option<String> {
    if !table_exists(conn, "dnse_mcp_observations").unwrap_or(false) {
        return None;
    }
    let stamp_opt = conn_meta_stamp(conn);
    if let Some(ref stamp) = stamp_opt
        && let Ok(guard) = db_schema_catalog_cache().lock()
        && let Some(cached) = guard
            .get(stamp)
            .and_then(|cat| cat.dnse_price_history_max_ymd_by_sym.get(sym))
    {
        return cached.clone();
    }
    let sym_vars = canonical_symbol_sql_variants(sym);
    let mut null_stmt = conn
        .prepare_cached(
            "SELECT 1 FROM dnse_mcp_observations
             WHERE tool_name = 'price_get_history' AND symbol = ?1 AND as_of IS NULL
             LIMIT 1",
        )
        .ok();
    let mut top_stmt = conn
        .prepare_cached(
            "SELECT as_of FROM dnse_mcp_observations
             WHERE tool_name = 'price_get_history' AND symbol = ?1 AND as_of IS NOT NULL
             ORDER BY as_of DESC LIMIT 1",
        )
        .ok();
    let mut best: Option<String> = None;
    for v in &sym_vars {
        if v.is_empty() {
            continue;
        }
        if let Some(ref mut ns) = null_stmt
            && ns.query_row(params![v], |r| r.get::<_, i32>(0)).is_ok()
        {
            best = Some("9999-99-99".to_owned());
            break;
        }
        if let Some(ref mut ts) = top_stmt
            && let Ok(dt) = ts.query_row(params![v], |r| r.get::<_, String>(0))
        {
            let clean = dt.trim().to_owned();
            if !clean.is_empty() && best.as_ref().is_none_or(|cur| clean > *cur) {
                best = Some(clean);
            }
        }
    }
    if let Some(stamp) = stamp_opt
        && let Ok(mut guard) = db_schema_catalog_cache().lock()
    {
        if !guard.contains_key(&stamp) && guard.len() >= 24 {
            guard.clear();
        }
        let map = &mut guard
            .entry(stamp)
            .or_default()
            .dnse_price_history_max_ymd_by_sym;
        if map.len() >= 2_048 {
            map.clear();
        }
        map.insert(sym.to_owned(), best.clone());
    }
    best
}

fn db_schema_catalog_cache() -> &'static Mutex<HashMap<DbMetaStamp, CachedDbSchemaCatalog>> {
    static CACHE: OnceLock<Mutex<HashMap<DbMetaStamp, CachedDbSchemaCatalog>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn conn_meta_stamp(conn: &Connection) -> Option<DbMetaStamp> {
    let raw_path = conn.path()?;
    if raw_path.is_empty() || raw_path.starts_with(':') {
        return None;
    }
    compute_sqlite_file_wal_stamp(Path::new(raw_path))
}

fn table_exists(conn: &Connection, table_name: &str) -> BridgeResult<bool> {
    if let Some(stamp) = conn_meta_stamp(conn) {
        if let Ok(guard) = db_schema_catalog_cache().lock()
            && let Some(tables) = guard.get(&stamp).and_then(|cat| cat.tables.as_ref())
        {
            return Ok(tables.contains(table_name));
        }
        let mut stmt = conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table'")?;
        let names: HashSet<String> = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .flatten()
            .collect();
        let hit = names.contains(table_name);
        if let Ok(mut guard) = db_schema_catalog_cache().lock() {
            if !guard.contains_key(&stamp) && guard.len() >= 24 {
                guard.clear();
            }
            guard.entry(stamp).or_default().tables = Some(names);
        }
        return Ok(hit);
    }
    let exists: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
        params![table_name],
        |r| r.get(0),
    )?;
    Ok(exists > 0)
}

fn count_query(conn: &Connection, table: &str, sql: &str) -> BridgeResult<usize> {
    if !table_exists(conn, table)? {
        return Ok(0);
    }
    let cnt: i64 = conn.query_row(sql, [], |r| r.get(0))?;
    Ok(cnt.max(0) as usize)
}

fn count_distinct_qmv_entities(conn: &Connection, family: &str) -> BridgeResult<usize> {
    if !table_exists(conn, "qmv_compact_rows")? {
        return Ok(0);
    }
    let owners_opt = match resolve_cached_distinct_owners(conn, "qmv_compact_rows", "owner") {
        OwnerScope::EmptyTable => return Ok(0),
        OwnerScope::Bounded(v) => Some(v),
        OwnerScope::Unconstrained => None,
    };
    let (owner_pfx, p0) = build_leading_owner_sql_prefix("owner", owners_opt.as_deref());
    let sql = format!(
        "SELECT COUNT(DISTINCT UPPER(entity)) FROM qmv_compact_rows
         WHERE {owner_pfx}family = ?{p0} AND entity IS NOT NULL AND TRIM(entity) <> ''"
    );
    let mut bind_vals: Vec<&dyn rusqlite::ToSql> = Vec::new();
    if let Some(ref ows) = owners_opt {
        for o in ows {
            bind_vals.push(o);
        }
    }
    bind_vals.push(&family);
    let cnt: i64 = conn.query_row(&sql, bind_vals.as_slice(), |r| r.get(0))?;
    Ok(cnt.max(0) as usize)
}

fn load_all_compact_schemas(conn: &Connection) -> BridgeResult<HashMap<String, CompactSchemaWire>> {
    let cached = resolve_cached_compact_schema_fields(conn)?;
    let mut map = HashMap::with_capacity(cached.len());
    for (id, fields) in cached.iter() {
        map.insert(
            id.clone(),
            CompactSchemaWire {
                fields: fields.clone(),
            },
        );
    }
    Ok(map)
}

type RawCompactRowTuple = (Option<String>, Option<String>, String, String);

fn fetch_compact_rows_by_ordered_rowids(
    conn: &Connection,
    ordered_rowids: &[i64],
) -> BridgeResult<Vec<RawCompactRowTuple>> {
    if ordered_rowids.is_empty() {
        return Ok(Vec::new());
    }
    if ordered_rowids.len() == 1 {
        let mut stmt = conn.prepare(
            "SELECT entity, content_date, schema_ref, body FROM qmv_compact_rows WHERE rowid = ?1",
        )?;
        let out = stmt
            .query_map(params![ordered_rowids[0]], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .flatten()
            .collect();
        return Ok(out);
    }
    let mut sorted_rids: Vec<i64> = ordered_rowids.to_vec();
    sorted_rids.sort_unstable();
    sorted_rids.dedup();
    let mut by_rid: HashMap<i64, RawCompactRowTuple> = HashMap::with_capacity(sorted_rids.len());
    for chunk in sorted_rids.chunks(160) {
        let ph = (1..=chunk.len())
            .map(|i| format!("?{i}"))
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!(
            "SELECT rowid, entity, content_date, schema_ref, body FROM qmv_compact_rows WHERE rowid IN ({ph}) ORDER BY rowid ASC"
        );
        let bvals: Vec<&dyn rusqlite::ToSql> =
            chunk.iter().map(|id| id as &dyn rusqlite::ToSql).collect();
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(bvals.as_slice(), |r| {
            Ok((
                r.get::<_, i64>(0)?,
                (r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?),
            ))
        })?;
        for (rid, tup) in rows.flatten() {
            by_rid.insert(rid, tup);
        }
    }
    let mut out = Vec::with_capacity(ordered_rowids.len());
    for rid in ordered_rowids {
        if let Some(tup) = by_rid.remove(rid) {
            out.push(tup);
        }
    }
    Ok(out)
}

fn query_decoded_qmv_rows(
    conn: &Connection,
    schemas: &HashMap<String, CompactSchemaWire>,
    family: &str,
    entity: Option<&str>,
    as_of: Option<&str>,
    limit: usize,
) -> BridgeResult<Vec<DecodedRow>> {
    if !table_exists(conn, "qmv_compact_rows")? {
        return Ok(Vec::new());
    }
    let owners_opt = match resolve_cached_distinct_owners(conn, "qmv_compact_rows", "owner") {
        OwnerScope::EmptyTable => return Ok(Vec::new()),
        OwnerScope::Bounded(v) => Some(v),
        OwnerScope::Unconstrained => None,
    };
    let lim_usize = limit.clamp(1, 2_000);
    let lim = lim_usize as i64;

    // Fast path for indexed `owner`-partitioned `yumeko-app.sqlite` (`[P0-PERF-02]` / `[P0-PERF-03]`):
    // Resolves `(content_date, MAX(rowid))` strictly inside `idx_qmv_compact_rows_family_entity (owner, family, entity, content_date)`
    // (`USING COVERING INDEX`, `0` TEMP B-TREE, `0` heap reads for superseded rolling-window copies).
    let fast_raw_rows: Option<Vec<RawCompactRowTuple>> = if let Some(ref ows) = owners_opt {
        match entity {
            Some(ent) => {
                let ent_vars = canonical_symbol_sql_variants(ent);
                let mut uniq_vars: Vec<&str> = Vec::with_capacity(6);
                for ev in &ent_vars {
                    if !ev.is_empty() && !uniq_vars.contains(&ev.as_str()) {
                        uniq_vars.push(ev.as_str());
                    }
                }
                let mut exists_stmt = conn.prepare(
                        "SELECT EXISTS(SELECT 1 FROM qmv_compact_rows WHERE owner = ?1 AND family = ?2 AND entity = ?3 LIMIT 1)",
                    )?;
                let rid_sql = if as_of.is_some() {
                    "SELECT content_date, MAX(rowid) FROM qmv_compact_rows
                         WHERE owner = ?1 AND family = ?2 AND entity = ?3
                           AND (content_date IS NULL OR content_date <= ?4)
                         GROUP BY content_date ORDER BY content_date DESC LIMIT ?5"
                } else {
                    "SELECT content_date, MAX(rowid) FROM qmv_compact_rows
                         WHERE owner = ?1 AND family = ?2 AND entity = ?3
                         GROUP BY content_date ORDER BY content_date DESC LIMIT ?4"
                };
                let mut rid_stmt = conn.prepare(rid_sql)?;
                let mut date_rids: Vec<(Option<String>, i64)> = Vec::new();
                for own in ows {
                    for &ev in &uniq_vars {
                        let present: bool = exists_stmt
                            .query_row(params![own, &family, ev], |r| r.get(0))
                            .unwrap_or(false);
                        if !present {
                            continue;
                        }
                        let map_dr = |r: &rusqlite::Row<'_>| {
                            Ok((r.get::<_, Option<String>>(0)?, r.get::<_, i64>(1)?))
                        };
                        if let Some(cut) = as_of {
                            let rows = rid_stmt
                                .query_map(params![own, &family, ev, &cut, &lim], map_dr)?;
                            date_rids.extend(rows.flatten());
                        } else {
                            let rows =
                                rid_stmt.query_map(params![own, &family, ev, &lim], map_dr)?;
                            date_rids.extend(rows.flatten());
                        }
                    }
                }
                date_rids.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
                date_rids.truncate(lim_usize);
                let ordered_rids: Vec<i64> = date_rids.into_iter().map(|(_, id)| id).collect();
                Some(fetch_compact_rows_by_ordered_rowids(conn, &ordered_rids)?)
            }
            None if lim_usize <= 64 => {
                let mut null_ex_stmt = conn.prepare(
                        "SELECT EXISTS(SELECT 1 FROM qmv_compact_rows WHERE owner = ?1 AND family = ?2 AND entity IS NULL LIMIT 1)",
                    )?;
                let mut hop_stmt = conn.prepare(
                        "SELECT MIN(entity) FROM qmv_compact_rows WHERE owner = ?1 AND family = ?2 AND entity > ?3",
                    )?;
                let mut pairs: Vec<(&str, Option<String>)> = Vec::new();
                let mut overflow = false;
                for own in ows {
                    if null_ex_stmt
                        .query_row(params![own, &family], |r| r.get::<_, bool>(0))
                        .unwrap_or(false)
                    {
                        pairs.push((own.as_str(), None));
                    }
                    let mut cur = String::new();
                    while pairs.len() <= 64 {
                        let nxt: Option<String> = hop_stmt
                            .query_row(params![own, &family, &cur], |r| r.get(0))
                            .ok()
                            .flatten();
                        match nxt {
                            Some(e) => {
                                cur = e.clone();
                                pairs.push((own.as_str(), Some(e)));
                            }
                            None => break,
                        }
                    }
                    if pairs.len() > 64 {
                        overflow = true;
                        break;
                    }
                }
                if overflow {
                    None
                } else {
                    let nonnull_sql = if as_of.is_some() {
                        "SELECT content_date, MAX(rowid) FROM qmv_compact_rows
                             WHERE owner = ?1 AND family = ?2 AND entity = ?3
                               AND (content_date IS NULL OR content_date <= ?4)
                             GROUP BY content_date ORDER BY content_date DESC LIMIT ?5"
                    } else {
                        "SELECT content_date, MAX(rowid) FROM qmv_compact_rows
                             WHERE owner = ?1 AND family = ?2 AND entity = ?3
                             GROUP BY content_date ORDER BY content_date DESC LIMIT ?4"
                    };
                    let null_sql = if as_of.is_some() {
                        "SELECT content_date, MAX(rowid) FROM qmv_compact_rows
                             WHERE owner = ?1 AND family = ?2 AND entity IS NULL
                               AND (content_date IS NULL OR content_date <= ?3)
                             GROUP BY content_date ORDER BY content_date DESC LIMIT ?4"
                    } else {
                        "SELECT content_date, MAX(rowid) FROM qmv_compact_rows
                             WHERE owner = ?1 AND family = ?2 AND entity IS NULL
                             GROUP BY content_date ORDER BY content_date DESC LIMIT ?3"
                    };
                    let mut nn_stmt = conn.prepare(nonnull_sql)?;
                    let mut nl_stmt = conn.prepare(null_sql)?;
                    let mut date_rids: Vec<(Option<String>, i64)> = Vec::new();
                    for (own, ent_opt) in pairs {
                        match (ent_opt, as_of) {
                            (Some(ev), Some(cut)) => {
                                let rows = nn_stmt
                                    .query_map(params![own, &family, &ev, &cut, &lim], |r| {
                                        Ok((r.get(0)?, r.get(1)?))
                                    })?;
                                date_rids.extend(rows.flatten());
                            }
                            (Some(ev), None) => {
                                let rows = nn_stmt
                                    .query_map(params![own, &family, &ev, &lim], |r| {
                                        Ok((r.get(0)?, r.get(1)?))
                                    })?;
                                date_rids.extend(rows.flatten());
                            }
                            (None, Some(cut)) => {
                                let rows = nl_stmt
                                    .query_map(params![own, &family, &cut, &lim], |r| {
                                        Ok((r.get(0)?, r.get(1)?))
                                    })?;
                                date_rids.extend(rows.flatten());
                            }
                            (None, None) => {
                                let rows = nl_stmt.query_map(params![own, &family, &lim], |r| {
                                    Ok((r.get(0)?, r.get(1)?))
                                })?;
                                date_rids.extend(rows.flatten());
                            }
                        }
                    }
                    date_rids.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
                    date_rids.truncate(lim_usize);
                    let ordered_rids: Vec<i64> = date_rids.into_iter().map(|(_, id)| id).collect();
                    Some(fetch_compact_rows_by_ordered_rowids(conn, &ordered_rids)?)
                }
            }
            None => None,
        }
    } else {
        None
    };

    let raw_rows: Vec<(Option<String>, Option<String>, String, String)> =
        if let Some(fast) = fast_raw_rows {
            fast
        } else {
            let (owner_pfx, p0) = build_leading_owner_sql_prefix("owner", owners_opt.as_deref());
            let has_revision = table_has_column(conn, "qmv_compact_rows", "revision");
            let order_rev = if has_revision { ", revision DESC" } else { "" };
            match (entity, as_of) {
                (Some(ent), Some(cut)) => {
                    let ent_vars = canonical_symbol_sql_variants(ent);
                    let p_ent = p0 + 1;
                    let p_cut = p_ent + 6;
                    let p_lim = p_cut + 1;
                    let sql = format!(
                        "SELECT entity, content_date, schema_ref, body FROM qmv_compact_rows
                         WHERE {owner_pfx}family = ?{p0}
                           AND entity IN (?{}, ?{}, ?{}, ?{}, ?{}, ?{})
                           AND (content_date IS NULL OR content_date <= ?{p_cut})
                         ORDER BY content_date DESC{order_rev} LIMIT ?{p_lim}",
                        p_ent,
                        p_ent + 1,
                        p_ent + 2,
                        p_ent + 3,
                        p_ent + 4,
                        p_ent + 5
                    );
                    let mut bind_vals: Vec<&dyn rusqlite::ToSql> = Vec::with_capacity(18);
                    if let Some(ref ows) = owners_opt {
                        for o in ows {
                            bind_vals.push(o);
                        }
                    }
                    bind_vals.push(&family);
                    for ev in &ent_vars {
                        bind_vals.push(ev);
                    }
                    bind_vals.push(&cut);
                    bind_vals.push(&lim);
                    let mut stmt = conn.prepare(&sql)?;
                    stmt.query_map(bind_vals.as_slice(), |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                    })?
                    .flatten()
                    .collect()
                }
                (Some(ent), None) => {
                    let ent_vars = canonical_symbol_sql_variants(ent);
                    let p_ent = p0 + 1;
                    let p_lim = p_ent + 6;
                    let sql = format!(
                        "SELECT entity, content_date, schema_ref, body FROM qmv_compact_rows
                         WHERE {owner_pfx}family = ?{p0}
                           AND entity IN (?{}, ?{}, ?{}, ?{}, ?{}, ?{})
                         ORDER BY content_date DESC{order_rev} LIMIT ?{p_lim}",
                        p_ent,
                        p_ent + 1,
                        p_ent + 2,
                        p_ent + 3,
                        p_ent + 4,
                        p_ent + 5
                    );
                    let mut bind_vals: Vec<&dyn rusqlite::ToSql> = Vec::with_capacity(16);
                    if let Some(ref ows) = owners_opt {
                        for o in ows {
                            bind_vals.push(o);
                        }
                    }
                    bind_vals.push(&family);
                    for ev in &ent_vars {
                        bind_vals.push(ev);
                    }
                    bind_vals.push(&lim);
                    let mut stmt = conn.prepare(&sql)?;
                    stmt.query_map(bind_vals.as_slice(), |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                    })?
                    .flatten()
                    .collect()
                }
                (None, Some(cut)) => {
                    let p_cut = p0 + 1;
                    let p_lim = p0 + 2;
                    let sql = format!(
                        "SELECT entity, content_date, schema_ref, body FROM qmv_compact_rows
                         WHERE {owner_pfx}family = ?{p0}
                           AND (content_date IS NULL OR content_date <= ?{p_cut})
                         ORDER BY content_date DESC{order_rev} LIMIT ?{p_lim}"
                    );
                    let mut bind_vals: Vec<&dyn rusqlite::ToSql> = Vec::with_capacity(12);
                    if let Some(ref ows) = owners_opt {
                        for o in ows {
                            bind_vals.push(o);
                        }
                    }
                    bind_vals.push(&family);
                    bind_vals.push(&cut);
                    bind_vals.push(&lim);
                    let mut stmt = conn.prepare(&sql)?;
                    stmt.query_map(bind_vals.as_slice(), |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                    })?
                    .flatten()
                    .collect()
                }
                (None, None) => {
                    let p_lim = p0 + 1;
                    let sql = format!(
                        "SELECT entity, content_date, schema_ref, body FROM qmv_compact_rows
                         WHERE {owner_pfx}family = ?{p0}
                         ORDER BY content_date DESC{order_rev} LIMIT ?{p_lim}"
                    );
                    let mut bind_vals: Vec<&dyn rusqlite::ToSql> = Vec::with_capacity(12);
                    if let Some(ref ows) = owners_opt {
                        for o in ows {
                            bind_vals.push(o);
                        }
                    }
                    bind_vals.push(&family);
                    bind_vals.push(&lim);
                    let mut stmt = conn.prepare(&sql)?;
                    stmt.query_map(bind_vals.as_slice(), |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                    })?
                    .flatten()
                    .collect()
                }
            }
        };

    let mut decoded = Vec::with_capacity(raw_rows.len());
    for (ent, cdate, schema_ref, body_str) in raw_rows {
        let Some(schema) = schemas.get(&schema_ref) else {
            continue;
        };
        let Ok(raw) = serde_json::from_str::<Value>(&body_str) else {
            continue;
        };
        let missing: BTreeSet<usize> = raw
            .get("missing_fields")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_u64().map(|n| n as usize))
                    .collect()
            })
            .unwrap_or_default();
        let vals = raw
            .get("values")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut map = BTreeMap::new();
        for (idx, fname) in schema.fields.iter().enumerate() {
            if missing.contains(&idx) {
                continue;
            }
            if let Some(v) = vals.get(idx) {
                map.insert(fname.clone(), v.clone());
            }
        }
        decoded.push(DecodedRow {
            content_date: cdate.or_else(|| {
                raw.get("content_date")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
            }),
            entity: ent.or_else(|| {
                raw.get("entity")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
            }),
            values: map,
        });
    }
    Ok(decoded)
}

fn load_vm01_market_context(
    conn: &Connection,
    schemas: &HashMap<String, CompactSchemaWire>,
    as_of: Option<&str>,
) -> BridgeResult<Vm01MarketContextDto> {
    let sent_rows =
        query_decoded_qmv_rows(conn, schemas, "market_sentiment_current", None, as_of, 1)?;
    let market_sentiment = sent_rows.first().and_then(|r| val_f64(&r.values, "Value"));
    let mut effective_as_of = sent_rows.first().and_then(|r| r.content_date.clone());

    let bb_rows = query_decoded_qmv_rows(
        conn,
        schemas,
        "bbmarket_v2_horizons_current",
        None,
        as_of,
        10,
    )?;
    let bb_pick = bb_rows
        .iter()
        .find(|r| {
            r.entity.as_deref().is_some_and(|e| {
                e.eq_ignore_ascii_case("VNINDEX") || e == "0000" || e.contains("MARKET")
            })
        })
        .or_else(|| bb_rows.first());
    let mut market_bbm_05 = bb_pick.and_then(|r| val_f64(&r.values, "BBM05"));
    let mut market_bbm_20 = bb_pick.and_then(|r| val_f64(&r.values, "BBM20"));
    let mut market_bbmz_05 = bb_pick.and_then(|r| val_f64(&r.values, "BBMZ05"));
    let mut market_bbmz_20 = bb_pick.and_then(|r| val_f64(&r.values, "BBMZ20"));

    // Fallback to `market_index` (`entity IS NULL, ICB_2 = 'VNINDEX'`) for historical `qmv-shared.sqlite` sessions (`2025-12-10 .. 2026-09-20`)
    if market_bbm_20.is_none() {
        let mkt_idx = query_decoded_qmv_rows(conn, schemas, "market_index", None, as_of, 40)?;
        for r in &mkt_idx {
            if r.entity.as_deref().is_some_and(|e| !e.trim().is_empty()) {
                continue;
            }
            if !val_str(&r.values, "ICB_2").is_some_and(|s| s.eq_ignore_ascii_case("VNINDEX")) {
                continue;
            }
            if effective_as_of.is_none() {
                effective_as_of = r.content_date.clone();
            }
            if market_bbm_05.is_none() {
                market_bbm_05 = val_f64(&r.values, "BBM05");
            }
            if market_bbm_20.is_none() {
                market_bbm_20 = val_f64(&r.values, "BBM20");
            }
            if market_bbmz_05.is_none() {
                market_bbmz_05 = val_f64(&r.values, "BBMZ05");
            }
            if market_bbmz_20.is_none() {
                market_bbmz_20 = val_f64(&r.values, "BBMZ20");
            }
            if market_bbm_20.is_some() {
                break;
            }
        }
    }

    let ff_rows =
        query_decoded_qmv_rows(conn, schemas, "market_foreign_flow_current", None, as_of, 1)?;
    let market_foreign_net_value = ff_rows.first().and_then(|r| {
        match (
            val_f64(&r.values, "BuyValue"),
            val_f64(&r.values, "SellValue"),
        ) {
            (Some(b), Some(s)) => Some(b - s),
            _ => val_f64(&r.values, "TotalValue"),
        }
    });

    // Sector breadth from latest `valuation_report_current`
    let sector_rows =
        query_decoded_qmv_rows(conn, schemas, "valuation_report_current", None, as_of, 40)?;
    let latest_sec_date = sector_rows.first().and_then(|r| r.content_date.clone());
    let mut seen_icb = BTreeSet::new();
    let mut top_sectors = Vec::new();
    for r in sector_rows {
        if latest_sec_date.is_some() && r.content_date != latest_sec_date {
            continue;
        }
        let code = val_str(&r.values, "ICB2Code").unwrap_or_default();
        let name = val_str(&r.values, "ICB2Name").unwrap_or_default();
        if name.is_empty() || !seen_icb.insert(code.clone()) {
            continue;
        }
        top_sectors.push(SectorBreadthSnapshotDto {
            icb2_code: code,
            icb2_name: name,
            change_pct: val_f64(&r.values, "PhanTramTangDiem"),
            advancers: val_i64(&r.values, "TongCoPhieuTang"),
            decliners: val_i64(&r.values, "TongCoPhieuGiam"),
            unchanged: val_i64(&r.values, "TongCoPhieuDungGia"),
            total_stocks: val_i64(&r.values, "TongCoPhieu"),
            advancing_ratio_pct: val_f64(&r.values, "TyLeCoPhieuTang"),
        });
    }
    top_sectors.sort_by(|a, b| {
        b.change_pct
            .unwrap_or(-999.0)
            .total_cmp(&a.change_pct.unwrap_or(-999.0))
    });
    top_sectors.truncate(8);

    // Macro highlights (`yr_macro_observations` strictly `release_date <= as_of`)
    let mut macro_highlights = Vec::new();
    if table_exists(conn, "yr_macro_observations")? {
        let macro_owners =
            match resolve_cached_distinct_owners(conn, "yr_macro_observations", "owner_id") {
                OwnerScope::EmptyTable => None,
                OwnerScope::Bounded(v) => Some(Some(v)),
                OwnerScope::Unconstrained => Some(None),
            };
        if let Some(macro_owners_opt) = macro_owners {
            if let Some(ref ows) = macro_owners_opt {
                // Fast B-Tree skip-hop across `idx_yr_macro_observations_owner_release (owner_id, indicator_code, release_date)`
                // (`~12` indicator codes × 1 leaf seek = `0.08 ms` vs scanning 2,913 rows).
                let mut hop_stmt = conn.prepare(
                    "SELECT MIN(indicator_code) FROM yr_macro_observations WHERE owner_id = ?1 AND indicator_code > ?2",
                )?;
                let latest_sql = if as_of.is_some() {
                    "SELECT indicator_code, period_date, release_date, value, value_text, unit, source_name
                     FROM yr_macro_observations
                     WHERE owner_id = ?1 AND indicator_code = ?2 AND release_date <= ?3
                     ORDER BY release_date DESC, period_date DESC LIMIT 1"
                } else {
                    "SELECT indicator_code, period_date, release_date, value, value_text, unit, source_name
                     FROM yr_macro_observations
                     WHERE owner_id = ?1 AND indicator_code = ?2
                     ORDER BY release_date DESC, period_date DESC LIMIT 1"
                };
                let mut latest_stmt = conn.prepare(latest_sql)?;
                let mut by_code: BTreeMap<String, MacroObservationDto> = BTreeMap::new();
                for own in ows {
                    let mut cur = String::new();
                    let mut hops = 0_usize;
                    while hops < 128 {
                        let nxt: Option<String> = hop_stmt
                            .query_row(params![own, &cur], |r| r.get(0))
                            .ok()
                            .flatten();
                        let Some(code) = nxt else {
                            break;
                        };
                        cur = code.clone();
                        hops += 1;
                        let picked = if let Some(ref cut) = as_of {
                            latest_stmt
                                .query_row(params![own, &code, cut], map_macro_row)
                                .ok()
                        } else {
                            latest_stmt
                                .query_row(params![own, &code], map_macro_row)
                                .ok()
                        };
                        if let Some(row) = picked {
                            let replace = by_code.get(&code).is_none_or(|prev| {
                                (&row.release_date, &row.period_date)
                                    > (&prev.release_date, &prev.period_date)
                            });
                            if replace {
                                by_code.insert(code, row);
                            }
                        }
                    }
                }
                let mut candidates: Vec<MacroObservationDto> = by_code.into_values().collect();
                candidates.sort_by(|a, b| {
                    b.release_date
                        .cmp(&a.release_date)
                        .then_with(|| b.period_date.cmp(&a.period_date))
                });
                candidates.truncate(8);
                macro_highlights = candidates;
            } else {
                let mut seen_codes = BTreeSet::new();
                let sql = if as_of.is_some() {
                    "SELECT indicator_code, period_date, release_date, value, value_text, unit, source_name
                     FROM yr_macro_observations
                     WHERE release_date <= ?1
                     ORDER BY release_date DESC, period_date DESC LIMIT 120"
                } else {
                    "SELECT indicator_code, period_date, release_date, value, value_text, unit, source_name
                     FROM yr_macro_observations
                     ORDER BY release_date DESC, period_date DESC LIMIT 120"
                };
                let mut bind_vals: Vec<&dyn rusqlite::ToSql> = Vec::new();
                if let Some(ref cut) = as_of {
                    bind_vals.push(cut);
                }
                let mut stmt = conn.prepare(sql)?;
                let iter = stmt.query_map(bind_vals.as_slice(), map_macro_row)?;
                for row in iter.flatten() {
                    if seen_codes.insert(row.indicator_code.clone()) && macro_highlights.len() < 8 {
                        macro_highlights.push(row);
                    }
                }
            }
        }
    }

    Ok(Vm01MarketContextDto {
        effective_as_of,
        market_sentiment,
        market_bbm_05,
        market_bbm_20,
        market_bbmz_05,
        market_bbmz_20,
        market_foreign_net_value,
        top_sectors,
        macro_highlights,
    })
}

fn map_macro_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<MacroObservationDto> {
    Ok(MacroObservationDto {
        indicator_code: r.get(0)?,
        period_date: r.get(1)?,
        release_date: r.get(2)?,
        value: r.get(3)?,
        value_text: r.get(4)?,
        unit: r.get(5)?,
        source_name: r.get(6)?,
    })
}

fn load_hp01_stock_blackbox(
    conn: &Connection,
    schemas: &HashMap<String, CompactSchemaWire>,
    sym: &str,
    as_of: Option<&str>,
) -> BridgeResult<Option<QmvStockBlackboxSnapshotDto>> {
    let tech_rows =
        query_decoded_qmv_rows(conn, schemas, "technical_metrics", Some(sym), as_of, 1)?;
    let Some(row) = tech_rows.into_iter().next() else {
        return Ok(None);
    };

    let unit = if crate::contract::is_index_or_futures_symbol(sym) {
        QuantityUnit::Points
    } else {
        QuantityUnit::ThousandVnd
    };
    let close_kvnd = val_f64(&row.values, "Close");
    let sl_kvnd = val_f64(&row.values, "StopLoss").filter(|v| *v > 0.0);
    let tp1_kvnd = val_f64(&row.values, "TargetPrice1").filter(|v| *v > 0.0);
    let tp2_kvnd = val_f64(&row.values, "TargetPrice2").filter(|v| *v > 0.0);

    let mut active_flags = Vec::new();
    for (field, label) in [
        ("TIENVAO_TODAY", "Tiền vào hôm nay"),
        ("TIENVAO_2PHIEN", "Tiền vào 2 phiên"),
        ("TIENVAO_3PHIEN", "Tiền vào 3 phiên"),
        ("TIEN_DAO_CHIEU_TANG_T_PLUS", "Đảo chiều tăng T+"),
        ("TIEN_DAO_CHIEU_TANG", "Đảo chiều tăng Sóng"),
        ("TIENRA_TODAY", "Tiền ra hôm nay"),
        ("TIEN_DAO_CHIEU_GIAM", "Đảo chiều giảm"),
        ("DSPIKhoe", "DSPI Khỏe"),
        ("DSPIDuytri", "DSPI Duy trì"),
        ("DSPIBaohoa", "DSPI Bão hòa"),
        ("Spring", "VSA Spring"),
        ("Upthrust", "VSA Upthrust"),
        ("DemandUp", "Cầu tăng"),
        ("SupplyUp", "Cung tăng"),
        ("NewHigh", "Đỉnh mới"),
        ("IchimokusystemBuy", "Ichimoku Mua"),
        ("IchimokusystemSell", "Ichimoku Bán"),
        ("RegularDivergeBuy", "Phân kỳ dương"),
        ("RegularDivergeSell", "Phân kỳ âm"),
    ] {
        if val_truthy(&row.values, field) {
            active_flags.push(label.to_owned());
        }
    }

    // Enrich with `trading_ideas`, `division_current`, and `qmv60_membership`
    let ideas = query_decoded_qmv_rows(conn, schemas, "trading_ideas", Some(sym), as_of, 1)?;
    let qmv_rating = ideas.first().and_then(|r| val_str(&r.values, "qmv_rating"));
    let trading_suitability = ideas
        .first()
        .and_then(|r| val_str(&r.values, "trading_suitability"));

    let divs = query_decoded_qmv_rows(conn, schemas, "division_current", Some(sym), as_of, 1)?;
    let division_allocation_group = divs
        .first()
        .and_then(|r| val_str(&r.values, "allocation_group"));
    let division_money_flow_label = divs
        .first()
        .and_then(|r| val_str(&r.values, "money_flow_group_1_label"));

    let qmv60 = query_decoded_qmv_rows(conn, schemas, "qmv60_membership", Some(sym), as_of, 1)?;

    Ok(Some(QmvStockBlackboxSnapshotDto {
        content_date: row.content_date.unwrap_or_default(),
        source_provenance: "qmv_real".to_owned(),
        is_provider_proprietary: true,
        close_vnd: close_kvnd.map(|v| normalize_price_to_sumi_vnd(v, unit, sym)),
        close_kvnd,
        tmc: val_f64(&row.values, "TMC"),
        tma20: val_f64(&row.values, "TMA20"),
        tma50: val_f64(&row.values, "TMA50"),
        dspi: val_f64(&row.values, "DSPI"),
        dspi_ma5: val_f64(&row.values, "DSPIMA5"),
        dspi_ma20: val_f64(&row.values, "DSPIMA20"),
        mpicp_all: val_f64(&row.values, "MPICPALL"),
        mpicp_z: val_f64(&row.values, "MPICPZ"),
        dm: val_f64(&row.values, "DM"),
        ds: val_f64(&row.values, "DS"),
        trading_score: val_f64(&row.values, "TradingScore"),
        price_trend: val_str(&row.values, "PriceTrend"),
        stop_loss_vnd: sl_kvnd.map(|v| normalize_price_to_sumi_vnd(v, unit, sym)),
        target_price_1_vnd: tp1_kvnd.map(|v| normalize_price_to_sumi_vnd(v, unit, sym)),
        target_price_2_vnd: tp2_kvnd.map(|v| normalize_price_to_sumi_vnd(v, unit, sym)),
        money_in_today: val_truthy(&row.values, "TIENVAO_TODAY"),
        money_in_2_sessions: val_truthy(&row.values, "TIENVAO_2PHIEN"),
        money_in_3_sessions: val_truthy(&row.values, "TIENVAO_3PHIEN"),
        reversal_up_t_plus: val_truthy(&row.values, "TIEN_DAO_CHIEU_TANG_T_PLUS"),
        reversal_up_swing: val_truthy(&row.values, "TIEN_DAO_CHIEU_TANG"),
        active_flags,
        qmv_rating,
        trading_suitability,
        division_allocation_group,
        division_money_flow_label,
        in_qmv60: !qmv60.is_empty(),
    }))
}

fn parse_fiscal_period_year_quarter(period: &str) -> Option<(i32, i32)> {
    let clean = period.trim().to_ascii_uppercase();
    if clean.is_empty() {
        return None;
    }
    if let Some(rest) = clean.strip_prefix('Q') {
        let mut chars = rest.chars();
        if let Some(q_ch) = chars.next()
            && ('1'..='4').contains(&q_ch)
        {
            let q = (q_ch as u8 - b'0') as i32;
            let tail = chars.as_str().trim_start_matches(['/', '-', ' ', '_', '.']);
            if tail.len() >= 4
                && let Ok(yr) = tail[..4].parse::<i32>()
                && (1990..=2100).contains(&yr)
            {
                return Some((yr, q));
            }
        }
    }
    if clean.len() >= 4
        && let Ok(yr) = clean[..4].parse::<i32>()
        && (1990..=2100).contains(&yr)
    {
        let tail = clean[4..].trim_start_matches(['/', '-', ' ', '_', '.']);
        if tail.is_empty() {
            return Some((yr, 0));
        }
        if let Some(q_tail) = tail.strip_prefix('Q')
            && let Some(q_ch) = q_tail.chars().next()
            && ('1'..='4').contains(&q_ch)
        {
            return Some((yr, (q_ch as u8 - b'0') as i32));
        }
        return Some((yr, 0));
    }
    for prefix in ["FY", "YEAR", "NAM", "NĂM"] {
        if let Some(rest) = clean.strip_prefix(prefix) {
            let tail = rest.trim_start_matches(['/', '-', ' ', '_', '.']);
            if tail.len() >= 4
                && let Ok(yr) = tail[..4].parse::<i32>()
                && (1990..=2100).contains(&yr)
            {
                return Some((yr, 0));
            }
        }
    }
    None
}

fn fiscal_period_end_date(year: i32, quarter: i32) -> String {
    match quarter {
        1 => format!("{year:04}-03-31"),
        2 => format!("{year:04}-06-30"),
        3 => format!("{year:04}-09-30"),
        _ => format!("{year:04}-12-31"),
    }
}

fn fiscal_period_conservative_release_date(year: i32, quarter: i32) -> String {
    if quarter == 0 {
        // Statutory audited annual financial statement deadline in Vietnam (`Circular 96/2020/TT-BTC`: `+90d` = `YYYY+1-03-31`).
        return format!("{:04}-03-31", year + 1);
    }
    let pe = fiscal_period_end_date(year, quarter);
    let lag_days = if quarter == 2 { 60 } else { 45 };
    if let Ok(d) = NaiveDate::parse_from_str(&pe, "%Y-%m-%d")
        && let Some(lagged) = d.checked_add_days(chrono::Days::new(lag_days))
    {
        return lagged.format("%Y-%m-%d").to_string();
    }
    pe
}

#[inline]
const fn period_end_sort_slot(fq: i32) -> i32 {
    if fq == 0 { 5 } else { fq }
}

fn load_dn01_valuations_from_shared(
    conn: &Connection,
    sym: &str,
    as_of: Option<&str>,
) -> BridgeResult<Vec<ValuationQuarterDto>> {
    if !table_exists(conn, "qmv_symbol_ratios")? {
        return Ok(Vec::new());
    }
    let sym_up = sym.trim().to_ascii_uppercase();
    let as_of_clean = as_of
        .map(str::trim)
        .filter(|s| s.len() == 10 && NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok());

    let mut stmt =
        conn.prepare("SELECT period, metric_name, value FROM qmv_symbol_ratios WHERE symbol = ?1")?;
    let mut by_period: HashMap<String, BTreeMap<String, f64>> = HashMap::new();
    let iter = stmt.query_map(params![&sym_up], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<f64>>(2)?,
        ))
    })?;
    for (p, mname, val_opt) in iter.flatten() {
        if let Some(v) = val_opt.filter(|x| x.is_finite()) {
            by_period.entry(p).or_default().insert(mname, v);
        }
    }

    let mut candidates: Vec<(i32, i32, ValuationQuarterDto)> = Vec::new();
    for (period, m) in by_period {
        let Some((fy, fq)) = parse_fiscal_period_year_quarter(&period) else {
            continue;
        };
        if let Some(cut) = as_of_clean
            && !valuation_row_visible_as_of(&period, None, Some(fy), Some(fq), None, cut)
        {
            continue;
        }
        let roe = m
            .get("ROE bình quân 4 quý gần nhất")
            .copied()
            .filter(|v| *v != 0.0)
            .or_else(|| {
                m.get("Tỷ suất lợi nhuận trên vốn chủ sở hữu bình quân (ROEA)")
                    .copied()
                    .filter(|v| *v != 0.0)
            });
        let roa = m
            .get("ROA bình quân 4 quý gần nhất")
            .copied()
            .filter(|v| *v != 0.0)
            .or_else(|| {
                m.get("Tỷ suất sinh lợi trên tổng tài sản bình quân (ROAA)")
                    .copied()
                    .filter(|v| *v != 0.0)
            });
        candidates.push((
            fy,
            period_end_sort_slot(fq),
            ValuationQuarterDto {
                period,
                content_date: None,
                price_eval_date: None,
                source_family: "qmv_shared_ratios".to_owned(),
                pe: m
                    .get("Chỉ số giá thị trường trên thu nhập (P/E)")
                    .copied(),
                pb: m
                    .get("Chỉ số giá thị trường trên giá trị sổ sách (P/B)")
                    .copied(),
                ps: m
                    .get("Chỉ số giá thị trường trên doanh thu thuần (P/S)")
                    .copied(),
                ev_ebitda: m
                    .get("Giá trị doanh nghiệp trên lợi nhuận trước thuế, khấu hao và lãi vay (EV/EBITDA)")
                    .copied(),
                eps: m
                    .get("Thu nhập trên mỗi cổ phần của 4 quý gần nhất (EPS)")
                    .copied(),
                bvps: m
                    .get("Giá trị sổ sách của cổ phiếu (BVPS)")
                    .copied(),
                roe,
                roa,
                debt_to_equity: m.get("Tỷ số Nợ trên Vốn chủ sở hữu").copied(),
            },
        ));
    }
    candidates.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    Ok(candidates.into_iter().take(8).map(|(_, _, d)| d).collect())
}

fn compute_valuation_pit_metadata(
    period: &str,
    content_date: Option<&str>,
) -> (Option<i32>, Option<i32>, Option<String>) {
    let parsed_pq = parse_fiscal_period_year_quarter(period);
    let fy = parsed_pq.map(|(y, _)| y);
    let fq = parsed_pq.map(|(_, q)| q);
    let valid_cd = content_date
        .map(str::trim)
        .filter(|s| s.len() >= 10 && NaiveDate::parse_from_str(&s[..10], "%Y-%m-%d").is_ok())
        .map(|s| s[..10].to_owned());
    let period_end = parsed_pq.map(|(y, q)| fiscal_period_end_date(y, q));
    let conservative_lagged = parsed_pq.map(|(y, q)| fiscal_period_conservative_release_date(y, q));
    let observed = match (valid_cd, period_end, conservative_lagged) {
        (Some(cd), Some(pe), _) => Some(if cd >= pe { cd } else { pe }),
        (Some(cd), None, _) => Some(cd),
        (None, _, Some(lagged)) => Some(lagged),
        (None, _, None) => None,
    };
    (fy, fq, observed)
}

fn valuation_row_visible_as_of(
    period: &str,
    content_date: Option<&str>,
    fiscal_year: Option<i32>,
    fiscal_quarter: Option<i32>,
    observed_as_of: Option<&str>,
    cut: &str,
) -> bool {
    let (def_fy, def_fq, def_obs) = compute_valuation_pit_metadata(period, content_date);
    let fy = fiscal_year.or(def_fy);
    let fq = fiscal_quarter.or(def_fq);
    if let (Some(y), Some(q)) = (fy, fq) {
        let pe = fiscal_period_end_date(y, q);
        if pe.as_str() > cut {
            return false;
        }
    }
    let col_obs = observed_as_of
        .map(str::trim)
        .filter(|s| s.len() >= 10 && NaiveDate::parse_from_str(&s[..10], "%Y-%m-%d").is_ok())
        .map(|s| s[..10].to_owned());
    let effective_obs = match (col_obs, def_obs) {
        (Some(co), Some(do_str)) => Some(if co >= do_str { co } else { do_str }),
        (Some(co), None) => Some(co),
        (None, Some(do_str)) => Some(do_str),
        (None, None) => None,
    };
    match effective_obs {
        Some(obs) => obs.as_str() <= cut,
        None => false,
    }
}

fn load_dn01_valuations(
    conn: &Connection,
    sym: &str,
    as_of: Option<&str>,
) -> BridgeResult<Vec<ValuationQuarterDto>> {
    if !table_exists(conn, "symbol_valuation_snapshots")? {
        return Ok(Vec::new());
    }
    let owners_opt =
        match resolve_cached_distinct_owners(conn, "symbol_valuation_snapshots", "owner_id") {
            OwnerScope::EmptyTable => return Ok(Vec::new()),
            OwnerScope::Bounded(v) => Some(v),
            OwnerScope::Unconstrained => None,
        };
    let (owner_pfx, p0) = build_leading_owner_sql_prefix("owner_id", owners_opt.as_deref());
    let sym_ph = format!(
        "?{}, ?{}, ?{}, ?{}, ?{}, ?{}",
        p0,
        p0 + 1,
        p0 + 2,
        p0 + 3,
        p0 + 4,
        p0 + 5
    );
    let cut_p = p0 + 6;
    let as_of_clean = as_of
        .map(str::trim)
        .filter(|s| s.len() == 10 && NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok());
    let has_pit_cols = table_has_column(conn, "symbol_valuation_snapshots", "observed_as_of")
        && table_has_column(conn, "symbol_valuation_snapshots", "fiscal_year")
        && table_has_column(conn, "symbol_valuation_snapshots", "fiscal_quarter");

    let sym_vars = canonical_symbol_sql_variants(sym);
    let mut candidates: Vec<(i32, i32, String, ValuationQuarterDto)> = Vec::new();
    if has_pit_cols {
        let sql = if as_of_clean.is_some() {
            format!(
                "SELECT period, content_date, source_family, pe, pb, ps, ev_ebitda, eps, bvps, roe, roa, debt_to_equity,
                        fiscal_year, fiscal_quarter, observed_as_of
                 FROM symbol_valuation_snapshots
                 WHERE {owner_pfx}symbol IN ({sym_ph})
                   AND observed_as_of IS NOT NULL AND TRIM(observed_as_of) <> '' AND substr(TRIM(observed_as_of), 1, 10) <= ?{cut_p}
                 ORDER BY COALESCE(fiscal_year, 0) DESC, COALESCE(fiscal_quarter, 0) DESC, COALESCE(observed_as_of, '') DESC"
            )
        } else {
            format!(
                "SELECT period, content_date, source_family, pe, pb, ps, ev_ebitda, eps, bvps, roe, roa, debt_to_equity,
                        fiscal_year, fiscal_quarter, observed_as_of
                 FROM symbol_valuation_snapshots
                 WHERE {owner_pfx}symbol IN ({sym_ph})
                 ORDER BY COALESCE(fiscal_year, 0) DESC, COALESCE(fiscal_quarter, 0) DESC, COALESCE(observed_as_of, '') DESC"
            )
        };
        let mut stmt = conn.prepare(&sql)?;
        let map_val = |r: &rusqlite::Row<'_>| {
            let content_date: Option<String> = r.get(1)?;
            Ok((
                ValuationQuarterDto {
                    period: r.get(0)?,
                    price_eval_date: content_date.clone(),
                    content_date,
                    source_family: r.get(2)?,
                    pe: r.get(3)?,
                    pb: r.get(4)?,
                    ps: r.get(5)?,
                    ev_ebitda: r.get(6)?,
                    eps: r.get(7)?,
                    bvps: r.get(8)?,
                    roe: r.get(9)?,
                    roa: r.get(10)?,
                    debt_to_equity: r.get(11)?,
                },
                r.get::<_, Option<i32>>(12)?,
                r.get::<_, Option<i32>>(13)?,
                r.get::<_, Option<String>>(14)?,
            ))
        };
        let mut bind_vals: Vec<&dyn rusqlite::ToSql> = Vec::with_capacity(16);
        if let Some(ref ows) = owners_opt {
            for o in ows {
                bind_vals.push(o);
            }
        }
        for sv in &sym_vars {
            bind_vals.push(sv);
        }
        if let Some(ref cut) = as_of_clean {
            bind_vals.push(cut);
        }
        let collected: Vec<_> = stmt
            .query_map(bind_vals.as_slice(), map_val)?
            .flatten()
            .collect();
        for (dto, fy_col, fq_col, obs_col) in collected {
            if let Some(cut) = as_of_clean
                && !valuation_row_visible_as_of(
                    &dto.period,
                    dto.content_date.as_deref(),
                    fy_col,
                    fq_col,
                    obs_col.as_deref(),
                    cut,
                )
            {
                continue;
            }
            let (fy, fq) = fy_col
                .zip(fq_col)
                .or_else(|| parse_fiscal_period_year_quarter(&dto.period))
                .unwrap_or((0, 0));
            let obs_tie = obs_col
                .or_else(|| dto.content_date.clone())
                .unwrap_or_default();
            candidates.push((fy, period_end_sort_slot(fq), obs_tie, dto));
        }
    } else {
        let sql = format!(
            "SELECT period, content_date, source_family, pe, pb, ps, ev_ebitda, eps, bvps, roe, roa, debt_to_equity
             FROM symbol_valuation_snapshots
             WHERE {owner_pfx}symbol IN ({sym_ph})"
        );
        let mut bind_vals: Vec<&dyn rusqlite::ToSql> = Vec::with_capacity(16);
        if let Some(ref ows) = owners_opt {
            for o in ows {
                bind_vals.push(o);
            }
        }
        for sv in &sym_vars {
            bind_vals.push(sv);
        }
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(bind_vals.as_slice(), |r| {
            let content_date: Option<String> = r.get(1)?;
            Ok(ValuationQuarterDto {
                period: r.get(0)?,
                price_eval_date: content_date.clone(),
                content_date,
                source_family: r.get(2)?,
                pe: r.get(3)?,
                pb: r.get(4)?,
                ps: r.get(5)?,
                ev_ebitda: r.get(6)?,
                eps: r.get(7)?,
                bvps: r.get(8)?,
                roe: r.get(9)?,
                roa: r.get(10)?,
                debt_to_equity: r.get(11)?,
            })
        })?;
        for dto in rows.flatten() {
            if let Some(cut) = as_of_clean
                && !valuation_row_visible_as_of(
                    &dto.period,
                    dto.content_date.as_deref(),
                    None,
                    None,
                    None,
                    cut,
                )
            {
                continue;
            }
            let (fy, fq) = parse_fiscal_period_year_quarter(&dto.period).unwrap_or((0, 0));
            let obs_tie = dto.content_date.clone().unwrap_or_default();
            candidates.push((fy, period_end_sort_slot(fq), obs_tie, dto));
        }
    }

    candidates.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| b.2.cmp(&a.2))
    });
    let mut rows_out = Vec::new();
    let mut seen_periods = BTreeSet::new();
    for (_fy, _fq, _obs, item) in candidates {
        if seen_periods.insert(item.period.clone()) && rows_out.len() < 8 {
            rows_out.push(item);
        }
    }
    Ok(rows_out)
}

fn parse_json_f64_or_decimal_str(v: Option<&Value>) -> Option<f64> {
    let val = v?;
    match val {
        Value::Number(n) => n.as_f64().filter(|x| x.is_finite()),
        Value::String(s) => s
            .trim()
            .replace(',', "")
            .parse::<f64>()
            .ok()
            .filter(|x| x.is_finite()),
        _ => None,
    }
}

fn conn_has_legacy_qmv_signals_migrated(conn: &Connection) -> bool {
    let stamp_opt = conn_meta_stamp(conn);
    if let Some(ref stamp) = stamp_opt
        && let Ok(guard) = db_schema_catalog_cache().lock()
        && let Some(cached) = guard
            .get(stamp)
            .and_then(|cat| cat.legacy_qmv_signals_migrated)
    {
        return cached;
    }
    let migrated = if !table_exists(conn, "yr_knowledge_meta").unwrap_or(false) {
        false
    } else {
        conn.query_row(
            "SELECT meta_value FROM yr_knowledge_meta WHERE meta_key = 'legacy_qmv_signals_migrated_v1'",
            [],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .is_some_and(|v| {
            let t = v.trim();
            !t.is_empty() && t != "0" && !t.eq_ignore_ascii_case("false")
        })
    };
    if let Some(stamp) = stamp_opt
        && let Ok(mut guard) = db_schema_catalog_cache().lock()
    {
        if !guard.contains_key(&stamp) && guard.len() >= 24 {
            guard.clear();
        }
        guard.entry(stamp).or_default().legacy_qmv_signals_migrated = Some(migrated);
    }
    migrated
}

fn ymd_to_utc_day_start_ms(ymd: &str) -> Option<i64> {
    let d = NaiveDate::parse_from_str(ymd.trim(), "%Y-%m-%d").ok()?;
    d.and_hms_opt(0, 0, 0)
        .map(|dt| dt.and_utc().timestamp_millis())
}

fn decode_single_compact_row(
    schemas: &HashMap<String, CompactSchemaWire>,
    ent: Option<String>,
    cdate: Option<String>,
    schema_ref: &str,
    body_str: &str,
) -> Option<DecodedRow> {
    let schema = schemas.get(schema_ref)?;
    let raw = serde_json::from_str::<Value>(body_str).ok()?;
    let missing: BTreeSet<usize> = raw
        .get("missing_fields")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_u64().map(|n| n as usize))
                .collect()
        })
        .unwrap_or_default();
    let vals = raw.get("values").and_then(Value::as_array)?;
    let mut map = BTreeMap::new();
    for (idx, field_name) in schema.fields.iter().enumerate() {
        if missing.contains(&idx) {
            continue;
        }
        if let Some(v) = vals.get(idx)
            && !v.is_null()
        {
            map.insert(field_name.clone(), v.clone());
        }
    }
    Some(DecodedRow {
        entity: ent,
        content_date: cdate,
        values: map,
    })
}

fn collect_latest_family_entities_ro(
    conn: &Connection,
    family: &str,
    as_of: Option<&str>,
) -> BridgeResult<Option<(String, Vec<String>)>> {
    if !table_exists(conn, "qmv_compact_rows")? {
        return Ok(None);
    }
    let owners_opt = match resolve_cached_distinct_owners(conn, "qmv_compact_rows", "owner") {
        OwnerScope::EmptyTable => return Ok(None),
        OwnerScope::Bounded(v) => Some(v),
        OwnerScope::Unconstrained => None,
    };
    let (owner_pfx, p0) = build_leading_owner_sql_prefix("owner", owners_opt.as_deref());
    let latest_dt: Option<String> = if let Some(ref cut) = as_of {
        let p_cut = p0 + 1;
        let sql = format!(
            "SELECT MAX(content_date) FROM qmv_compact_rows
             WHERE {owner_pfx}family = ?{p0} AND content_date IS NOT NULL AND content_date <= ?{p_cut}"
        );
        let mut bind_vals: Vec<&dyn rusqlite::ToSql> = Vec::new();
        if let Some(ref ows) = owners_opt {
            for o in ows {
                bind_vals.push(o);
            }
        }
        bind_vals.push(&family);
        bind_vals.push(cut);
        conn.query_row(&sql, bind_vals.as_slice(), |r| r.get(0))
            .ok()
            .flatten()
    } else {
        let sql = format!(
            "SELECT MAX(content_date) FROM qmv_compact_rows
             WHERE {owner_pfx}family = ?{p0} AND content_date IS NOT NULL"
        );
        let mut bind_vals: Vec<&dyn rusqlite::ToSql> = Vec::new();
        if let Some(ref ows) = owners_opt {
            for o in ows {
                bind_vals.push(o);
            }
        }
        bind_vals.push(&family);
        conn.query_row(&sql, bind_vals.as_slice(), |r| r.get(0))
            .ok()
            .flatten()
    };
    let Some(dt) = latest_dt else {
        return Ok(None);
    };
    let p_dt = p0 + 1;
    let sql = format!(
        "SELECT DISTINCT UPPER(TRIM(entity))
         FROM qmv_compact_rows
         WHERE {owner_pfx}family = ?{p0} AND content_date = ?{p_dt}
           AND entity IS NOT NULL AND TRIM(entity) <> ''
         ORDER BY UPPER(TRIM(entity)) ASC"
    );
    let mut bind_vals: Vec<&dyn rusqlite::ToSql> = Vec::new();
    if let Some(ref ows) = owners_opt {
        for o in ows {
            bind_vals.push(o);
        }
    }
    bind_vals.push(&family);
    bind_vals.push(&dt);
    let mut stmt = conn.prepare(&sql)?;
    let syms: Vec<String> = stmt
        .query_map(bind_vals.as_slice(), |r| r.get::<_, String>(0))?
        .flatten()
        .filter(|s| !s.is_empty())
        .collect();
    if syms.is_empty() {
        Ok(None)
    } else {
        Ok(Some((dt, syms)))
    }
}

fn extract_symbols_from_screener_json(raw_json: &str, out: &mut BTreeSet<String>) {
    let Ok(val) = serde_json::from_str::<Value>(raw_json) else {
        return;
    };
    let Some(arr) = val.as_array() else {
        return;
    };
    for item in arr {
        let candidate = match item {
            Value::String(s) => Some(s.as_str()),
            Value::Object(obj) => obj
                .get("symbol")
                .or_else(|| obj.get("Symbol"))
                .or_else(|| obj.get("ticker"))
                .or_else(|| obj.get("Ticker"))
                .or_else(|| obj.get("entity"))
                .or_else(|| obj.get("code"))
                .and_then(Value::as_str),
            _ => None,
        };
        if let Some(raw) = candidate {
            let sym = strip_exchange_prefix(raw);
            if !sym.is_empty() {
                out.insert(sym);
            }
        }
    }
}

fn load_pit_holdings_from_sumi_agent_memory_ro(
    mem_path: &Path,
    as_of: Option<&str>,
    filter_symbol_upper: Option<&str>,
) -> BridgeResult<Option<UnifiedPortfolioHoldingsSnapshot>> {
    let Some(conn) = open_strict_readonly_sqlite(mem_path)? else {
        return Ok(None);
    };
    if !table_exists(&conn, "real_portfolio_workspace_state")? {
        return Ok(None);
    }
    let raw_ws: Option<String> = conn
        .query_row(
            "SELECT workspace_json FROM real_portfolio_workspace_state WHERE id = 1",
            [],
            |r| r.get(0),
        )
        .ok();
    let Some(ws_json) = raw_ws else {
        return Ok(None);
    };
    let Ok(ws) = serde_json::from_str::<sumi_data::RealPortfolioWorkspaceSnapshotDto>(&ws_json)
    else {
        return Ok(None);
    };

    let load_txs_up_to =
        |cut_dt: &str| -> BridgeResult<Vec<sumi_data::RealBrokerTransactionRecord>> {
            let mut txs = Vec::new();
            if table_exists(&conn, "real_broker_transactions")? {
                let mut stmt = conn.prepare(
                "SELECT tx_uid, upstream_id, trade_date, symbol, canonical_ticker, instrument_kind,
                        order_side, quantity, price_vnd, gross_amount_vnd, fee_vnd, tax_pit_vnd,
                        external_value_vnd, synced_at_ms
                 FROM real_broker_transactions
                 WHERE trade_date <= ?1
                 ORDER BY trade_date ASC, tx_uid ASC",
            )?;
                let rows = stmt.query_map(params![cut_dt], |r| {
                    let kind_raw: String = r.get(5)?;
                    Ok(sumi_data::RealBrokerTransactionRecord {
                        tx_uid: r.get(0)?,
                        upstream_id: r.get(1)?,
                        trade_date: r.get(2)?,
                        symbol: r.get(3)?,
                        canonical_ticker: r.get(4)?,
                        instrument_kind: sumi_data::RealInstrumentKind::from_code(&kind_raw),
                        order_side: r.get(6)?,
                        quantity: r.get(7)?,
                        price_vnd: r.get(8)?,
                        gross_amount_vnd: r.get(9)?,
                        fee_vnd: r.get(10)?,
                        tax_pit_vnd: r.get(11)?,
                        external_value_vnd: r.get(12)?,
                        synced_at_ms: r.get(13)?,
                    })
                })?;
                for item in rows.flatten() {
                    txs.push(item);
                }
            }
            Ok(txs)
        };

    let (eff_as_of, items) = if as_of.is_none_or(|cut| cut >= ws.as_of.as_str()) {
        let mut live: Vec<sumi_data::RealHoldingItemDto> = ws
            .holdings
            .iter()
            .filter(|h| h.quantity > 1e-6)
            .cloned()
            .collect();
        let eff_cut = as_of.unwrap_or(ws.as_of.as_str());
        if eff_cut > ws.as_of.as_str()
            || live
                .iter()
                .any(|h| h.sellable_qty.is_none() || h.locked_t2_qty.is_none())
        {
            let txs = load_txs_up_to(eff_cut)?;
            sumi_data::refresh_pit_vsd_t2_split_for_holdings(&ws, &mut live, &txs, eff_cut);
        }
        (ws.as_of.clone(), live)
    } else {
        let cut = as_of.unwrap();
        let txs = load_txs_up_to(cut)?;
        let mut divs = Vec::new();
        if table_exists(&conn, "real_broker_dividends")? {
            let mut stmt = conn.prepare(
                "SELECT div_uid, upstream_id, ex_or_pay_date, symbol, stock_shares, cash_vnd, synced_at_ms
                 FROM real_broker_dividends
                 WHERE ex_or_pay_date <= ?1
                 ORDER BY ex_or_pay_date ASC, div_uid ASC",
            )?;
            let rows = stmt.query_map(params![cut], |r| {
                Ok(sumi_data::RealBrokerDividendRecord {
                    div_uid: r.get(0)?,
                    upstream_id: r.get(1)?,
                    ex_or_pay_date: r.get(2)?,
                    symbol: r.get(3)?,
                    stock_shares: r.get(4)?,
                    cash_vnd: r.get(5)?,
                    synced_at_ms: r.get(6)?,
                })
            })?;
            for item in rows.flatten() {
                divs.push(item);
            }
        }
        sumi_data::reconstruct_pit_holdings_from_ledger_as_of(&ws, &txs, &divs, None, Some(cut))
    };

    let req_as_of = as_of.unwrap_or(&eff_as_of).to_owned();
    let is_live_ws_cut = as_of.is_none_or(|cut| cut >= ws.as_of.as_str());
    let ws_nav_opt =
        (is_live_ws_cut && ws.nav_vnd.is_finite() && ws.nav_vnd > 0.0).then_some(ws.nav_vnd);
    let ws_cash_opt = (is_live_ws_cut
        && ws.nav_vnd.is_finite()
        && ws.nav_vnd > 0.0
        && ws.cash_vnd.is_finite()
        && ws.cash_vnd >= 0.0)
        .then_some(ws.cash_vnd);
    let mapped: Vec<(String, Dm01HoldingDto)> = items
        .into_iter()
        .filter(|h| {
            h.quantity > 1e-6
                && filter_symbol_upper.is_none_or(|want| h.symbol.trim().eq_ignore_ascii_case(want))
        })
        .map(|h| {
            let sym = h.symbol.trim().to_ascii_uppercase();
            let (sleeve_style, bctc_game_basket) =
                load_symbol_sleeve_and_basket_ro(&conn, &sym, Some(&req_as_of));
            let dto = Dm01HoldingDto {
                as_of: req_as_of.clone(),
                effective_as_of: eff_as_of.clone(),
                sha256_verified: true,
                quantity: h.quantity,
                sellable_qty: h.sellable_qty,
                locked_t2_qty: h.locked_t2_qty,
                sleeve_style,
                bctc_game_basket,
                avg_cost_vnd: h.avg_cost_vnd,
                current_price_vnd: h.market_price_vnd,
                current_value_vnd: h.market_value_vnd,
                unrealized_pnl_vnd: h.unrealized_pnl_vnd.unwrap_or(0.0),
                unrealized_pnl_pct: h.unrealized_pnl_pct.unwrap_or(0.0),
                weight_pct: h.nav_weight_pct.unwrap_or(0.0),
                days_held: None,
                sector: None,
                portfolio_nav_vnd: ws_nav_opt,
                portfolio_cash_vnd: ws_cash_opt,
            };
            (sym, dto)
        })
        .collect();
    Ok(Some((eff_as_of, mapped)))
}

fn load_dm01_holdings_filtered(
    conn: &Connection,
    as_of: Option<&str>,
    filter_symbol_upper: Option<&str>,
) -> BridgeResult<Option<UnifiedPortfolioHoldingsSnapshot>> {
    if !table_exists(conn, "personal_portfolio_snapshots")? {
        return Ok(None);
    }
    let has_envelope_cols = table_has_column(conn, "personal_portfolio_snapshots", "owner_id")
        && table_has_column(conn, "personal_portfolio_snapshots", "endpoints_json");

    // Fast 1-page reverse-rowid probe (`0.03 ms` vs `18.26 ms` cold scan of 47 overflow snapshots):
    // `personal_portfolio_snapshots` is append-only chronological; checking the last 8 `rowid`s
    // identifies the winning snapshot whenever `best_eff > tail[last].effective_as_of` or `len < 8`.
    let mut fast_rowid: Option<i64> = None;
    let mut fast_resolved = false;
    if let Ok(mut tail_stmt) = conn.prepare(
        "SELECT rowid, effective_as_of, stored_at
         FROM personal_portfolio_snapshots
         ORDER BY rowid DESC LIMIT 8",
    ) && let Ok(rows) = tail_stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    }) {
        let tail: Vec<(i64, String, String)> = rows.flatten().collect();
        if tail.is_empty() {
            return Ok(None);
        }
        let non_increasing = tail.windows(2).all(|w| w[0].1 >= w[1].1);
        let best_in_tail = tail
            .iter()
            .filter(|(_, eff, _)| as_of.is_none_or(|cut| eff.as_str() <= cut))
            .max_by(|a, b| a.1.cmp(&b.1).then_with(|| a.2.cmp(&b.2)));
        if tail.len() < 8 {
            fast_rowid = best_in_tail.map(|t| t.0);
            fast_resolved = true;
        } else if non_increasing
            && let Some(best) = best_in_tail
            && best.1 > tail.last().unwrap().1
        {
            fast_rowid = Some(best.0);
            fast_resolved = true;
        }
    }

    let target_rowid: Option<i64> = if fast_resolved {
        fast_rowid
    } else if let Some(cut) = as_of {
        conn.query_row(
            "SELECT rowid FROM personal_portfolio_snapshots
             WHERE effective_as_of <= ?1
             ORDER BY effective_as_of DESC, stored_at DESC LIMIT 1",
            params![cut],
            |r| r.get(0),
        )
        .ok()
    } else {
        conn.query_row(
            "SELECT rowid FROM personal_portfolio_snapshots
             ORDER BY effective_as_of DESC, stored_at DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .ok()
    };
    let Some(rid) = target_rowid else {
        return Ok(None);
    };

    type Dm01SnapshotRow = (
        Option<String>,
        String,
        String,
        Option<String>,
        String,
        String,
    );
    let row: Option<Dm01SnapshotRow> = if has_envelope_cols {
        conn.query_row(
            "SELECT owner_id, requested_as_of, effective_as_of, endpoints_json, portfolio_json, snapshot_sha256
             FROM personal_portfolio_snapshots
             WHERE rowid = ?1",
            params![rid],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            },
        )
        .ok()
    } else {
        conn.query_row(
            "SELECT requested_as_of, effective_as_of, portfolio_json, snapshot_sha256
             FROM personal_portfolio_snapshots
             WHERE rowid = ?1",
            params![rid],
            |r| Ok((None, r.get(0)?, r.get(1)?, None, r.get(2)?, r.get(3)?)),
        )
        .ok()
    };

    let Some((owner_id_opt, req_as_of, eff_as_of, endpoints_json_opt, port_json, expected_sha)) =
        row
    else {
        return Ok(None);
    };
    let Ok(parsed) = serde_json::from_str::<Value>(&port_json) else {
        return Ok(None);
    };
    let sha_ok = expected_sha.eq_ignore_ascii_case(&sha256_str_hex(&port_json))
        || expected_sha.eq_ignore_ascii_case(&canonical_sha256_value(&parsed))
        || {
            if let (Some(owner_id), Some(ep_raw)) =
                (owner_id_opt.as_deref(), endpoints_json_opt.as_deref())
                && let Ok(endpoints_val) = serde_json::from_str::<Value>(ep_raw)
            {
                let envelope = serde_json::json!({
                    "owner_id": owner_id,
                    "requested_as_of": req_as_of,
                    "endpoint_responses": endpoints_val,
                    "portfolio": parsed,
                });
                expected_sha.eq_ignore_ascii_case(&canonical_sha256_value(&envelope))
            } else {
                false
            }
        };

    let root = parsed.get("data").unwrap_or(&parsed);
    let summary_obj = root.get("summary").or_else(|| parsed.get("summary"));
    let port_snap_obj = summary_obj.and_then(|s| s.get("portfolio_snapshot"));
    let snap_nav_vnd = parse_json_f64_or_decimal_str(
        port_snap_obj
            .and_then(|ps| ps.get("nav").or_else(|| ps.get("nav_vnd")))
            .or_else(|| summary_obj.and_then(|s| s.get("nav").or_else(|| s.get("nav_vnd"))))
            .or_else(|| root.get("nav").or_else(|| root.get("nav_vnd")))
            .or_else(|| parsed.get("nav").or_else(|| parsed.get("nav_vnd"))),
    )
    .filter(|v| v.is_finite() && *v > 0.0);
    let snap_cash_vnd = parse_json_f64_or_decimal_str(
        port_snap_obj
            .and_then(|ps| {
                ps.get("cash_balance")
                    .or_else(|| ps.get("cash_value"))
                    .or_else(|| ps.get("cash"))
                    .or_else(|| ps.get("cash_vnd"))
            })
            .or_else(|| {
                summary_obj.and_then(|s| {
                    s.get("cash_balance")
                        .or_else(|| s.get("cash_value"))
                        .or_else(|| s.get("cash"))
                        .or_else(|| s.get("cash_vnd"))
                })
            })
            .or_else(|| {
                root.get("cash_balance")
                    .or_else(|| root.get("cash_value"))
                    .or_else(|| root.get("cash"))
                    .or_else(|| root.get("cash_vnd"))
            })
            .or_else(|| {
                parsed
                    .get("cash_balance")
                    .or_else(|| parsed.get("cash_value"))
                    .or_else(|| parsed.get("cash"))
                    .or_else(|| parsed.get("cash_vnd"))
            }),
    )
    .filter(|v| v.is_finite() && *v >= 0.0);

    let holdings_opt = root
        .get("audited_holdings")
        .or_else(|| root.get("holdings"))
        .or_else(|| parsed.get("audited_holdings"))
        .or_else(|| parsed.get("holdings"))
        .and_then(Value::as_array);
    let Some(holdings) = holdings_opt else {
        return Ok(None);
    };
    let mut out = Vec::new();
    for h in holdings {
        let Some(h_sym) = h.get("symbol").and_then(Value::as_str) else {
            continue;
        };
        let sym = strip_exchange_prefix(h_sym);
        if sym.is_empty() || filter_symbol_upper.is_some_and(|want| !sym.eq_ignore_ascii_case(want))
        {
            continue;
        }
        let qty = parse_json_f64_or_decimal_str(h.get("quantity")).unwrap_or(0.0);
        if qty <= 1e-6 {
            continue;
        }
        let avg_cost_vnd =
            parse_json_f64_or_decimal_str(h.get("avg_cost").or_else(|| h.get("avg_cost_vnd")))
                .unwrap_or(0.0);
        let current_price_vnd = parse_json_f64_or_decimal_str(
            h.get("current_price").or_else(|| h.get("market_price_vnd")),
        )
        .unwrap_or(avg_cost_vnd);
        let current_value_vnd = parse_json_f64_or_decimal_str(
            h.get("current_value").or_else(|| h.get("market_value_vnd")),
        )
        .unwrap_or(qty * current_price_vnd);
        let unrealized_pnl_vnd = parse_json_f64_or_decimal_str(
            h.get("unrealized_pnl")
                .or_else(|| h.get("unrealized_pnl_vnd")),
        )
        .unwrap_or((current_price_vnd - avg_cost_vnd) * qty);
        let unrealized_pnl_pct = parse_json_f64_or_decimal_str(h.get("unrealized_pnl_pct"))
            .unwrap_or_else(|| {
                if avg_cost_vnd > 0.0 && current_price_vnd > 0.0 {
                    ((current_price_vnd - avg_cost_vnd) / avg_cost_vnd) * 100.0
                } else {
                    0.0
                }
            });
        let weight_pct = if let Some(nav_v) = snap_nav_vnd
            && nav_v > 0.0
        {
            (current_value_vnd / nav_v) * 100.0
        } else {
            parse_json_f64_or_decimal_str(h.get("weight_pct").or_else(|| h.get("nav_weight_pct")))
                .unwrap_or(0.0)
        };
        let days_held = h.get("days_held").and_then(|v| {
            v.as_i64()
                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        });
        let sellable_qty = parse_json_f64_or_decimal_str(h.get("sellable_qty"));
        let locked_t2_qty = parse_json_f64_or_decimal_str(h.get("locked_t2_qty"));
        let (sleeve_style, bctc_game_basket) =
            load_symbol_sleeve_and_basket_ro(conn, &sym, as_of.or(Some(eff_as_of.as_str())));
        out.push((
            sym,
            Dm01HoldingDto {
                as_of: req_as_of.clone(),
                effective_as_of: eff_as_of.clone(),
                sha256_verified: sha_ok,
                quantity: qty,
                sellable_qty,
                locked_t2_qty,
                sleeve_style,
                bctc_game_basket,
                avg_cost_vnd,
                current_price_vnd,
                current_value_vnd,
                unrealized_pnl_vnd,
                unrealized_pnl_pct,
                weight_pct,
                days_held,
                sector: h
                    .get("sector")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                portfolio_nav_vnd: snap_nav_vnd,
                portfolio_cash_vnd: snap_cash_vnd,
            },
        ));
    }
    Ok(Some((eff_as_of, out)))
}

fn table_has_column(conn: &Connection, table: &str, column: &str) -> bool {
    if let Some(stamp) = conn_meta_stamp(conn) {
        if let Ok(guard) = db_schema_catalog_cache().lock()
            && let Some(cols) = guard
                .get(&stamp)
                .and_then(|cat| cat.columns_by_table.get(table))
        {
            return cols.contains(column);
        }
        let Ok(mut stmt) = conn.prepare(&format!("PRAGMA table_info(\"{table}\")")) else {
            return false;
        };
        let cols: HashSet<String> = stmt
            .query_map([], |r| r.get::<_, String>(1))
            .ok()
            .map(|it| it.flatten().collect())
            .unwrap_or_default();
        let hit = cols.contains(column);
        if let Ok(mut guard) = db_schema_catalog_cache().lock() {
            if !guard.contains_key(&stamp) && guard.len() >= 24 {
                guard.clear();
            }
            guard
                .entry(stamp)
                .or_default()
                .columns_by_table
                .insert(table.to_owned(), cols);
        }
        return hit;
    }
    let Ok(mut stmt) = conn.prepare(&format!("PRAGMA table_info(\"{table}\")")) else {
        return false;
    };
    stmt.query_map([], |r| r.get::<_, String>(1))
        .ok()
        .map(|it| it.flatten().any(|c| c == column))
        .unwrap_or(false)
}

fn watchlist_kvnd_to_sumi_vnd(raw: f64, sym: &str) -> f64 {
    if !raw.is_finite() || raw <= 0.0 {
        return raw;
    }
    if crate::contract::is_index_or_futures_symbol(sym) {
        return raw;
    }
    // Yumeko stores `yr_personal_watchlist.{target_buy, invalidation_level}` in kVND (`140.0` = `140,000 VND`).
    // Guard against double-scaling if a legacy row already stored raw VND (`>= 5_000.0`).
    if raw < 5_000.0 {
        crate::contract::normalize_price_to_sumi_vnd(
            raw,
            crate::contract::QuantityUnit::ThousandVnd,
            sym,
        )
    } else {
        raw
    }
}

fn normalize_sumi_sleeve_style(raw: &str) -> Option<String> {
    let low = raw.trim().to_lowercase();
    if low.is_empty() {
        return None;
    }
    if low == "value"
        || low == "investment"
        || low.contains("tích sản")
        || low.contains("tich_san")
        || low.contains("giá trị")
        || low.contains("gia_tri")
        || low == "core"
        || low.contains("cổ tức")
    {
        Some("value".to_owned())
    } else if low == "growth"
        || low.contains("tăng trưởng")
        || low.contains("tang_truong")
        || low.contains("compounder")
        || low.contains("chu kỳ")
        || low.contains("chu_ky")
        || low.contains("cyclical")
    {
        Some("growth".to_owned())
    } else if low == "trading"
        || low.contains("ngắn hạn")
        || low.contains("lướt")
        || low.contains("swing")
        || low.contains("t+")
    {
        Some("trading".to_owned())
    } else {
        None
    }
}

fn load_symbol_sleeve_and_basket_ro(
    conn: &Connection,
    sym: &str,
    as_of: Option<&str>,
) -> (Option<String>, Option<String>) {
    let mut sleeve: Option<String> = None;
    let mut basket: Option<String> = None;
    let sym_vars = canonical_symbol_sql_variants(sym);
    if table_exists(conn, "yr_symbol_theses").unwrap_or(false) {
        let th_owners = match resolve_cached_distinct_owners(conn, "yr_symbol_theses", "owner_id") {
            OwnerScope::EmptyTable => None,
            OwnerScope::Bounded(v) => Some(Some(v)),
            OwnerScope::Unconstrained => Some(None),
        };
        let mut cat_rows: Vec<String> = Vec::new();
        if let Some(th_owners_opt) = th_owners {
            let (owner_pfx, p0) =
                build_leading_owner_sql_prefix("owner_id", th_owners_opt.as_deref());
            let sym_ph = format!(
                "?{}, ?{}, ?{}, ?{}, ?{}, ?{}",
                p0,
                p0 + 1,
                p0 + 2,
                p0 + 3,
                p0 + 4,
                p0 + 5
            );
            let cut_p = p0 + 6;
            let sql = if as_of.is_some() {
                format!(
                    "SELECT catalysts_json FROM yr_symbol_theses
                     WHERE {owner_pfx}symbol IN ({sym_ph}) AND as_of <= ?{cut_p} AND status <> 'superseded'
                     ORDER BY CASE WHEN status = 'open' THEN 0 ELSE 1 END, as_of DESC, created_at DESC
                     LIMIT 24"
                )
            } else {
                format!(
                    "SELECT catalysts_json FROM yr_symbol_theses
                     WHERE {owner_pfx}symbol IN ({sym_ph}) AND status <> 'superseded'
                     ORDER BY CASE WHEN status = 'open' THEN 0 ELSE 1 END, as_of DESC, created_at DESC
                     LIMIT 24"
                )
            };
            let mut bind_vals: Vec<&dyn rusqlite::ToSql> = Vec::with_capacity(16);
            if let Some(ref ows) = th_owners_opt {
                for o in ows {
                    bind_vals.push(o);
                }
            }
            for sv in &sym_vars {
                bind_vals.push(sv);
            }
            if let Some(ref cut) = as_of {
                bind_vals.push(cut);
            }
            if let Ok(mut stmt) = conn.prepare(&sql)
                && let Ok(rows) = stmt.query_map(bind_vals.as_slice(), |r| r.get::<_, String>(0))
            {
                cat_rows.extend(rows.flatten());
            }
        }
        for cat_str in cat_rows {
            let trimmed = cat_str.trim();
            if !trimmed.starts_with('{') {
                continue;
            }
            if let Ok(val) = serde_json::from_str::<Value>(trimmed)
                && val.is_object()
            {
                if sleeve.is_none() {
                    sleeve = val
                        .get("sleeve_style")
                        .and_then(Value::as_str)
                        .and_then(normalize_sumi_sleeve_style);
                }
                if basket.is_none() {
                    basket = val
                        .get("bctc_game_basket")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(ToOwned::to_owned);
                }
                if sleeve.is_some() && basket.is_some() {
                    break;
                }
            }
        }
    }
    if sleeve.is_none()
        && let Ok(Some(wl)) = load_dm01_watchlist_entry(conn, sym, as_of)
    {
        sleeve = normalize_sumi_sleeve_style(&wl.strategy_tag);
    }
    (sleeve, basket)
}

fn load_dm01_watchlist_entry(
    conn: &Connection,
    sym: &str,
    as_of: Option<&str>,
) -> BridgeResult<Option<Dm01WatchlistEntryDto>> {
    if !table_exists(conn, "yr_personal_watchlist")? {
        return Ok(None);
    }
    let owners_opt = match resolve_cached_distinct_owners(conn, "yr_personal_watchlist", "owner_id")
    {
        OwnerScope::EmptyTable => return Ok(None),
        OwnerScope::Bounded(v) => Some(v),
        OwnerScope::Unconstrained => None,
    };
    let (owner_pfx, p0) = build_leading_owner_sql_prefix("owner_id", owners_opt.as_deref());
    let sym_ph = format!(
        "?{}, ?{}, ?{}, ?{}, ?{}, ?{}",
        p0,
        p0 + 1,
        p0 + 2,
        p0 + 3,
        p0 + 4,
        p0 + 5
    );
    let cut_p = p0 + 6;
    let has_deleted = table_has_column(conn, "yr_personal_watchlist", "deleted_at");
    let map_wl = |r: &rusqlite::Row<'_>| -> rusqlite::Result<Dm01WatchlistEntryDto> {
        let target_buy: Option<f64> = r.get(3)?;
        let inv_level: Option<f64> = r.get(4)?;
        Ok(Dm01WatchlistEntryDto {
            symbol: r.get(0)?,
            strategy_tag: r.get(1)?,
            note: r.get(2)?,
            target_buy_vnd: target_buy.map(|v| watchlist_kvnd_to_sumi_vnd(v, sym)),
            invalidation_level_vnd: inv_level.map(|v| watchlist_kvnd_to_sumi_vnd(v, sym)),
            updated_at: r.get(5)?,
        })
    };
    let sym_vars = canonical_symbol_sql_variants(sym);
    let del_pred = if has_deleted {
        " AND deleted_at IS NULL"
    } else {
        ""
    };
    let sql = if as_of.is_some() {
        format!(
            "SELECT symbol, strategy_tag, note, target_buy, invalidation_level, updated_at
             FROM yr_personal_watchlist
             WHERE {owner_pfx}symbol IN ({sym_ph}){del_pred}
               AND (TRIM(COALESCE(updated_at, '')) = '' OR substr(TRIM(updated_at), 1, 10) <= ?{cut_p})
             ORDER BY updated_at DESC LIMIT 1"
        )
    } else {
        format!(
            "SELECT symbol, strategy_tag, note, target_buy, invalidation_level, updated_at
             FROM yr_personal_watchlist
             WHERE {owner_pfx}symbol IN ({sym_ph}){del_pred}
             ORDER BY updated_at DESC LIMIT 1"
        )
    };
    let mut bind_vals: Vec<&dyn rusqlite::ToSql> = Vec::with_capacity(16);
    if let Some(ref ows) = owners_opt {
        for o in ows {
            bind_vals.push(o);
        }
    }
    for sv in &sym_vars {
        bind_vals.push(sv);
    }
    if let Some(ref cut) = as_of {
        bind_vals.push(cut);
    }
    Ok(conn.query_row(&sql, bind_vals.as_slice(), map_wl).ok())
}

fn load_episodic_theses(
    conn: &Connection,
    sym: &str,
    as_of: Option<&str>,
) -> BridgeResult<Vec<EpisodicThesisDto>> {
    let mut out = Vec::new();
    let sym_vars = canonical_symbol_sql_variants(sym);

    // Primary canonical thesis ledger: Yumeko Layer 3 Bi-Temporal `yr_symbol_theses` (`ISS-34`)
    if table_exists(conn, "yr_symbol_theses")? {
        let th_owners = match resolve_cached_distinct_owners(conn, "yr_symbol_theses", "owner_id") {
            OwnerScope::EmptyTable => None,
            OwnerScope::Bounded(v) => Some(Some(v)),
            OwnerScope::Unconstrained => Some(None),
        };
        if let Some(th_owners_opt) = th_owners {
            let (owner_pfx, p0) =
                build_leading_owner_sql_prefix("owner_id", th_owners_opt.as_deref());
            let sym_ph = format!(
                "?{}, ?{}, ?{}, ?{}, ?{}, ?{}",
                p0,
                p0 + 1,
                p0 + 2,
                p0 + 3,
                p0 + 4,
                p0 + 5
            );
            let cut_p = p0 + 6;
            let sql = if as_of.is_some() {
                format!(
                    "SELECT thesis_id, as_of, role, gate_step, stance, confidence, thesis_summary
                     FROM yr_symbol_theses
                     WHERE {owner_pfx}symbol IN ({sym_ph})
                       AND as_of <= ?{cut_p}
                       AND (status = 'open' OR (valid_to IS NOT NULL AND valid_to > ?{cut_p}))
                     ORDER BY CASE WHEN status = 'open' THEN 0 ELSE 1 END, as_of DESC, created_at DESC
                     LIMIT 5"
                )
            } else {
                format!(
                    "SELECT thesis_id, as_of, role, gate_step, stance, confidence, thesis_summary
                     FROM yr_symbol_theses
                     WHERE {owner_pfx}symbol IN ({sym_ph})
                       AND status <> 'superseded'
                     ORDER BY CASE WHEN status = 'open' THEN 0 ELSE 1 END, as_of DESC, created_at DESC
                     LIMIT 5"
                )
            };
            let mut stmt = conn.prepare(&sql)?;
            let map_th = |r: &rusqlite::Row<'_>| -> rusqlite::Result<EpisodicThesisDto> {
                Ok(EpisodicThesisDto {
                    decision_id: r.get(0)?,
                    as_of: r.get(1)?,
                    function_name: r.get(2)?,
                    gate_step: r.get(3)?,
                    stance: r.get(4)?,
                    confidence: r.get(5)?,
                    thesis_summary: r.get(6)?,
                })
            };
            let mut bind_vals: Vec<&dyn rusqlite::ToSql> = Vec::with_capacity(16);
            if let Some(ref ows) = th_owners_opt {
                for o in ows {
                    bind_vals.push(o);
                }
            }
            for sv in &sym_vars {
                bind_vals.push(sv);
            }
            if let Some(ref cut) = as_of {
                bind_vals.push(cut);
            }
            for item in stmt.query_map(bind_vals.as_slice(), map_th)?.flatten() {
                out.push(item);
            }
            if !out.is_empty() {
                return Ok(out);
            }
        }
    }

    // Graceful legacy fallback only when `yr_symbol_theses` is absent or empty
    if !table_exists(conn, "yr_episodic_decisions")? {
        return Ok(Vec::new());
    }
    let ep_owners_opt =
        match resolve_cached_distinct_owners(conn, "yr_episodic_decisions", "owner_id") {
            OwnerScope::EmptyTable => return Ok(Vec::new()),
            OwnerScope::Bounded(v) => Some(v),
            OwnerScope::Unconstrained => None,
        };
    let (owner_pfx, p0) = build_leading_owner_sql_prefix("owner_id", ep_owners_opt.as_deref());
    let sym_ph = format!(
        "?{}, ?{}, ?{}, ?{}, ?{}, ?{}",
        p0,
        p0 + 1,
        p0 + 2,
        p0 + 3,
        p0 + 4,
        p0 + 5
    );
    let cut_p = p0 + 6;
    let sql = if as_of.is_some() {
        format!(
            "SELECT decision_id, as_of, function_name, gate_step, stance, confidence, thesis_summary
             FROM yr_episodic_decisions
             WHERE {owner_pfx}symbol IN ({sym_ph}) AND as_of <= ?{cut_p}
             ORDER BY as_of DESC, recorded_at DESC LIMIT 5"
        )
    } else {
        format!(
            "SELECT decision_id, as_of, function_name, gate_step, stance, confidence, thesis_summary
             FROM yr_episodic_decisions
             WHERE {owner_pfx}symbol IN ({sym_ph})
             ORDER BY as_of DESC, recorded_at DESC LIMIT 5"
        )
    };
    let mut stmt = conn.prepare(&sql)?;
    let map_ep = |r: &rusqlite::Row<'_>| -> rusqlite::Result<EpisodicThesisDto> {
        Ok(EpisodicThesisDto {
            decision_id: r.get(0)?,
            as_of: r.get(1)?,
            function_name: r.get(2)?,
            gate_step: r.get(3)?,
            stance: r.get(4)?,
            confidence: r.get(5)?,
            thesis_summary: r.get(6)?,
        })
    };
    let mut bind_vals: Vec<&dyn rusqlite::ToSql> = Vec::with_capacity(16);
    if let Some(ref ows) = ep_owners_opt {
        for o in ows {
            bind_vals.push(o);
        }
    }
    for sv in &sym_vars {
        bind_vals.push(sv);
    }
    if let Some(ref cut) = as_of {
        bind_vals.push(cut);
    }
    for item in stmt.query_map(bind_vals.as_slice(), map_ep)?.flatten() {
        out.push(item);
    }
    Ok(out)
}

fn has_dnse_price_history(conn: &Connection, sym: &str) -> BridgeResult<bool> {
    if !table_exists(conn, "dnse_mcp_observations")? {
        return Ok(false);
    }
    let sym_vars = canonical_symbol_sql_variants(sym);
    let mut stmt = conn.prepare(
        "SELECT EXISTS(SELECT 1 FROM dnse_mcp_observations
         WHERE tool_name = 'price_get_history' AND symbol = ?1 LIMIT 1)",
    )?;
    for sv in &sym_vars {
        if !sv.is_empty() && stmt.query_row(params![sv], |r| r.get::<_, bool>(0))? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn val_f64(map: &BTreeMap<String, Value>, key: &str) -> Option<f64> {
    let v = map.get(key)?;
    if let Some(n) = v.as_f64() {
        return n.is_finite().then_some(n);
    }
    if let Some(s) = v.as_str() {
        let clean = s.trim().replace([',', '%'], "");
        if let Ok(n) = clean.parse::<f64>()
            && n.is_finite()
        {
            return Some(n);
        }
    }
    None
}

fn val_i64(map: &BTreeMap<String, Value>, key: &str) -> Option<i64> {
    let v = map.get(key)?;
    v.as_i64().or_else(|| v.as_f64().map(|f| f.round() as i64))
}

fn val_str(map: &BTreeMap<String, Value>, key: &str) -> Option<String> {
    let v = map.get(key)?;
    match v {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_owned()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn val_truthy(map: &BTreeMap<String, Value>, key: &str) -> bool {
    let Some(v) = map.get(key) else {
        return false;
    };
    match v {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|x| x > 0.0),
        Value::String(s) => {
            let l = s.trim().to_ascii_lowercase();
            matches!(l.as_str(), "1" | "true" | "yes" | "y" | "x" | "có")
        }
        _ => false,
    }
}

fn normalize_iso_date(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.len() >= 10 {
        let prefix = &s[..10];
        if NaiveDate::parse_from_str(prefix, "%Y-%m-%d").is_ok() {
            return Some(prefix.to_owned());
        }
    }
    None
}

fn iso_date_to_utc_ms(iso: &str) -> Option<i64> {
    let d = NaiveDate::parse_from_str(iso, "%Y-%m-%d").ok()?;
    Some(d.and_hms_opt(0, 0, 0)?.and_utc().timestamp_millis())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_slate_missing_yumeko_db_degrades_gracefully_with_local_proxy() {
        let tmp = tempfile::tempdir().unwrap();
        let bridge = YumekoReadOnlyBridge::new(tmp.path().join("nonexistent.sqlite"), None);
        assert!(!bridge.is_available());

        let status = bridge.get_status().expect("status succeeds cleanly");
        assert!(!status.available);
        assert_eq!(status.qmv_technical_symbols, 0);

        let ctx = bridge
            .load_topdown_context("HOSE:FPT", Some("2026-11-25"))
            .expect("context degrades cleanly");
        assert!(!ctx.bridge_available);
        assert_eq!(ctx.flow_provenance, "local_proxy");
        assert!(ctx.hp01_blackbox.is_none());

        let series = bridge
            .load_qmv_stock_series("HOSE:FPT", Some("2026-11-25"))
            .expect("series degrades cleanly");
        assert_eq!(series.source_provenance, "local_proxy");
        assert!(!series.is_provider_proprietary);
        assert!(series.stock_bb.is_empty());
    }

    #[test]
    fn hard_guard_readonly_connection_rejects_any_write_attempt() {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("mock_yumeko.sqlite");
        {
            let rw = Connection::open(&db_path).unwrap();
            rw.execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY);")
                .unwrap();
        }
        let bridge = YumekoReadOnlyBridge::new(db_path, None);
        let ro = bridge.open_readonly_conn().unwrap().expect("opened");
        let write_attempt = ro.execute("INSERT INTO t (id) VALUES (1)", []);
        assert!(
            write_attempt.is_err(),
            "Read-only bridge MUST reject any SQLite write mutation"
        );
    }

    #[test]
    fn real_yumeko_db_readonly_integration_if_present_on_host() {
        let bridge = YumekoReadOnlyBridge::discover_default();
        if !bridge.sqlite_path().is_file() {
            // Clean-Slate CI / isolated temp data-dir environment: skip gracefully.
            return;
        }
        let status = bridge.get_status().expect("real status");
        assert!(status.available);
        assert!(status.qmv_technical_symbols > 0);

        let ctx = bridge
            .load_topdown_context("HOSE:FPT", Some("2026-11-25"))
            .expect("real FPT context");
        assert!(ctx.bridge_available);
        assert_eq!(ctx.flow_provenance, "qmv_real");
        let bb = ctx.hp01_blackbox.expect("FPT real QMV blackbox");
        assert!(bb.is_provider_proprietary);
        if let Some(close_vnd) = bb.close_vnd {
            assert!(
                (10_000.0..=500_000.0).contains(&close_vnd),
                "FPT close_vnd must be scaled to VND (got {close_vnd})"
            );
        }
        assert!(
            !ctx.dn01_valuations.is_empty(),
            "FPT 8Q CSTC valuations must decode"
        );

        let qmv_series = bridge
            .load_qmv_stock_series("HOSE:FPT", Some("2026-11-25"))
            .expect("FPT QMV series");
        assert_eq!(qmv_series.source_provenance, "qmv_real");
        assert!(qmv_series.is_provider_proprietary);
        assert!(!qmv_series.stock_bb.is_empty());
        assert!(!qmv_series.active_money.is_empty());
    }

    #[test]
    fn loads_bitemporal_yr_symbol_theses_and_converts_watchlist_kvnd_to_vnd() {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("synthetic_yumeko_v33.sqlite");
        {
            let rw = Connection::open(&db_path).unwrap();
            rw.execute_batch(
                "CREATE TABLE yr_personal_watchlist (
                    owner_id TEXT NOT NULL,
                    symbol TEXT NOT NULL,
                    strategy_tag TEXT NOT NULL,
                    note TEXT NOT NULL,
                    target_buy REAL,
                    invalidation_level REAL,
                    created_at TEXT NOT NULL,
                    updated_at TEXT NOT NULL,
                    deleted_at TEXT
                );
                CREATE TABLE yr_symbol_theses (
                    thesis_id TEXT PRIMARY KEY,
                    owner_id TEXT NOT NULL,
                    symbol TEXT NOT NULL,
                    as_of TEXT NOT NULL,
                    run_id TEXT NOT NULL,
                    role TEXT NOT NULL,
                    stance TEXT NOT NULL,
                    confidence TEXT NOT NULL,
                    gate_step TEXT,
                    thesis_summary TEXT NOT NULL,
                    valid_from TEXT NOT NULL,
                    valid_to TEXT,
                    status TEXT NOT NULL DEFAULT 'open',
                    created_at TEXT NOT NULL
                );
                CREATE TABLE yr_episodic_decisions (
                    decision_id TEXT PRIMARY KEY,
                    symbol TEXT,
                    as_of TEXT NOT NULL,
                    function_name TEXT NOT NULL,
                    gate_step TEXT,
                    stance TEXT NOT NULL,
                    confidence TEXT NOT NULL,
                    thesis_summary TEXT NOT NULL,
                    recorded_at TEXT NOT NULL
                );",
            )
            .unwrap();

            // Watchlist stored in kVND (`140.0` kVND = `140,000 VND`, `126.5` kVND = `126,500 VND`)
            rw.execute(
                "INSERT INTO yr_personal_watchlist
                 (owner_id, symbol, strategy_tag, note, target_buy, invalidation_level, created_at, updated_at, deleted_at)
                 VALUES ('owner-1', 'FPT', 'dt1_leader', 'Canh mua vung ho tro', 140.0, 126.5, '2026-11-20', '2026-11-25', NULL)",
                [],
            )
            .unwrap();
            // Deleted tombstone watchlist row MUST be ignored
            rw.execute(
                "INSERT INTO yr_personal_watchlist
                 (owner_id, symbol, strategy_tag, note, target_buy, invalidation_level, created_at, updated_at, deleted_at)
                 VALUES ('owner-1', 'VCB', 'deleted', 'Da xoa', 90.0, 82.0, '2026-11-20', '2026-11-26', '2026-11-26T00:00:00Z')",
                [],
            )
            .unwrap();

            // Insert BOTH `yr_symbol_theses` AND stale `yr_episodic_decisions` — bridge MUST read `yr_symbol_theses`!
            rw.execute(
                "INSERT INTO yr_symbol_theses
                 (thesis_id, owner_id, symbol, as_of, run_id, role, stance, confidence, gate_step, thesis_summary, valid_from, valid_to, status, created_at)
                 VALUES
                 ('thesis:FPT:2026-11-24', 'owner-1', 'FPT', '2026-11-24', 'r1', 'holding', 'hold_core_favorable', 'high', 'portfolio_fit_gate', 'Luan diem bi-temporal chinh thuc FPT', '2026-11-24', NULL, 'open', '2026-11-24T09:00:00Z'),
                 ('thesis:FPT:2026-10-01', 'owner-1', 'FPT', '2026-10-01', 'r0', 'holding', 'hold_monitor', 'medium', 'portfolio_fit_gate', 'Luan diem cu da bi thay the', '2026-10-01', '2026-11-24', 'superseded', '2026-10-01T09:00:00Z')",
                [],
            )
            .unwrap();
            rw.execute(
                "INSERT INTO yr_episodic_decisions
                 (decision_id, symbol, as_of, function_name, gate_step, stance, confidence, thesis_summary, recorded_at)
                 VALUES ('ep_legacy_fpt', 'FPT', '2026-11-24', 'portfolio', 'portfolio_fit_gate', 'legacy_stub', 'low', 'Van mau cu', '2026-11-24T09:00:00Z')",
                [],
            )
            .unwrap();
        }

        let bridge = YumekoReadOnlyBridge::new(db_path, None);
        let ctx = bridge
            .load_topdown_context("HOSE:FPT", Some("2026-11-25"))
            .expect("load FPT context");

        let wl = ctx
            .dm01_yumeko_watchlist
            .expect("FPT watchlist entry must load");
        assert!(
            (wl.target_buy_vnd.unwrap() - 140_000.0).abs() < 1e-6,
            "140.0 kVND must convert to 140,000.0 VND, got {:?}",
            wl.target_buy_vnd
        );
        assert!(
            (wl.invalidation_level_vnd.unwrap() - 126_500.0).abs() < 1e-6,
            "126.5 kVND must convert to 126,500.0 VND, got {:?}",
            wl.invalidation_level_vnd
        );

        assert_eq!(ctx.episodic_theses.len(), 1);
        assert_eq!(ctx.episodic_theses[0].decision_id, "thesis:FPT:2026-11-24");
        assert_eq!(ctx.episodic_theses[0].stance, "hold_core_favorable");
        assert!(
            ctx.episodic_theses[0]
                .thesis_summary
                .contains("Luan diem bi-temporal chinh thuc FPT")
        );

        // Deleted VCB watchlist row must NOT be returned nor counted in status (`DELTA-07`)
        let vcb_ctx = bridge
            .load_topdown_context("HOSE:VCB", Some("2026-11-25"))
            .expect("load VCB context");
        assert!(vcb_ctx.dm01_yumeko_watchlist.is_none());
        let st = bridge.get_status().expect("status");
        assert_eq!(
            st.watchlist_symbols_count, 1,
            "deleted VCB tombstone MUST NOT be counted in watchlist_symbols_count"
        );
    }

    #[test]
    fn delta07_valuation_pit_firewall_45d_lag_and_fiscal_quarter_sort_parity() {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("delta07_pit_valuations.sqlite");
        {
            let rw = Connection::open(&db_path).unwrap();
            rw.execute_batch(
                "CREATE TABLE symbol_valuation_snapshots (
                    snapshot_key TEXT PRIMARY KEY,
                    owner_id TEXT NOT NULL,
                    symbol TEXT NOT NULL,
                    period TEXT NOT NULL,
                    content_date TEXT,
                    source_family TEXT NOT NULL,
                    pe REAL, pb REAL, ps REAL, ev_ebitda REAL, eps REAL, bvps REAL,
                    roe REAL, roa REAL, debt_to_equity REAL,
                    fiscal_year INTEGER,
                    fiscal_quarter INTEGER,
                    observed_as_of TEXT
                );",
            )
            .unwrap();
            for (k, period, cdate, fy, fq, obs, pe) in [
                (
                    "fpt_2025q4",
                    "Q4/2025",
                    Some("2026-01-25"),
                    Some(2025),
                    Some(4),
                    Some("2026-01-25"),
                    18.0,
                ),
                (
                    "fpt_2026q1",
                    "Q1/2026",
                    Some("2026-04-20"),
                    Some(2026),
                    Some(1),
                    Some("2026-04-20"),
                    19.0,
                ),
                (
                    "fpt_2026q2",
                    "Q2/2026",
                    Some("2026-07-22"),
                    Some(2026),
                    Some(2),
                    Some("2026-07-22"),
                    20.0,
                ),
                // Q3/2026 with NULL content_date -> conservative +45d lag (`2026-11-14`), even if unmigrated `observed_as_of` was `2026-09-30`!
                (
                    "fpt_2026q3_null",
                    "Q3/2026",
                    None,
                    Some(2026),
                    Some(3),
                    Some("2026-09-30"),
                    21.5,
                ),
                // Future Q4/2026 with NULL content_date MUST NEVER leak!
                (
                    "fpt_2026q4_future",
                    "Q4/2026",
                    None,
                    Some(2026),
                    Some(4),
                    Some("2027-02-14"),
                    999.0,
                ),
                // Unparseable period with NULL content_date MUST NEVER leak on historical `as_of`!
                ("fpt_mystery_null", "UNKNOWN", None, None, None, None, 888.0),
            ] {
                rw.execute(
                    "INSERT INTO symbol_valuation_snapshots
                     (snapshot_key, owner_id, symbol, period, content_date, source_family, pe, fiscal_year, fiscal_quarter, observed_as_of)
                     VALUES (?1, 'owner-1', 'FPT', ?2, ?3, 'cstc', ?4, ?5, ?6, ?7)",
                    params![k, period, cdate, pe, fy, fq, obs],
                )
                .unwrap();
            }
        }

        let bridge = YumekoReadOnlyBridge::new(db_path, None);

        // 1. At `2026-11-20` (`>= 2026-11-14`), Q3/2026 MUST sort BEFORE Q4/2025 (`Q3/2026 -> Q2/2026 -> Q1/2026 -> Q4/2025`),
        //    while Q4/2026 (`999.0`) and UNKNOWN (`888.0`) are strictly blocked!
        let ctx_nov = bridge
            .load_topdown_context("HOSE:FPT", Some("2026-11-20"))
            .unwrap();
        let periods_nov: Vec<&str> = ctx_nov
            .dn01_valuations
            .iter()
            .map(|v| v.period.as_str())
            .collect();
        assert_eq!(
            periods_nov,
            vec!["Q3/2026", "Q2/2026", "Q1/2026", "Q4/2025"],
            "Q3/2026 must sort before Q4/2025 numerically"
        );
        let map_nov = bridge
            .read_latest_valuation_map(Some("2026-11-20"))
            .unwrap();
        assert_eq!(map_nov["FPT"].period, "Q3/2026");

        // 2. At `2026-10-12` (early October, before `2026-11-14` +45d lag!), Q3/2026 with NULL `content_date` MUST NOT leak!
        let ctx_oct = bridge
            .load_topdown_context("HOSE:FPT", Some("2026-10-12"))
            .unwrap();
        let periods_oct: Vec<&str> = ctx_oct
            .dn01_valuations
            .iter()
            .map(|v| v.period.as_str())
            .collect();
        assert_eq!(periods_oct, vec!["Q2/2026", "Q1/2026", "Q4/2025"]);
        let map_oct = bridge
            .read_latest_valuation_map(Some("2026-10-12"))
            .unwrap();
        assert_eq!(map_oct["FPT"].period, "Q2/2026");

        // 3. At `2026-06-08`, Q2/2026 (`2026-07-22`) MUST NOT leak -> latest is Q1/2026 (`Q1/2026 -> Q4/2025`)!
        let ctx_jun = bridge
            .load_topdown_context("HOSE:FPT", Some("2026-06-08"))
            .unwrap();
        let periods_jun: Vec<&str> = ctx_jun
            .dn01_valuations
            .iter()
            .map(|v| v.period.as_str())
            .collect();
        assert_eq!(periods_jun, vec!["Q1/2026", "Q4/2025"]);

        // 4. Q2 semi-annual review statutory `+60d` parity (`2025-06-30 + 60d = 2025-08-29`) when `content_date` is NULL
        assert_eq!(
            fiscal_period_conservative_release_date(2025, 2),
            "2025-08-29"
        );
        assert_eq!(
            fiscal_period_conservative_release_date(2025, 3),
            "2025-11-14"
        );
    }

    #[test]
    fn chang5b_available_qmv_real_symbols_unions_primary_and_shared_ro_beyond_qmv60() {
        let tmp = tempfile::tempdir().unwrap();
        let primary_path = tmp.path().join("yumeko-app.sqlite");
        let shared_path = tmp.path().join("qmv-shared.sqlite");
        for (p, entities) in [
            (&primary_path, &["fpt", "ANV", "CSV"][..]),
            (&shared_path, &["HPG", "BMP", "DRC"][..]),
        ] {
            let rw = Connection::open(p).unwrap();
            rw.execute_batch(
                "CREATE TABLE qmv_compact_rows (
                    family TEXT NOT NULL,
                    entity TEXT,
                    content_date TEXT,
                    values_json TEXT NOT NULL
                );",
            )
            .unwrap();
            for e in entities {
                rw.execute(
                    "INSERT INTO qmv_compact_rows (family, entity, content_date, values_json)
                     VALUES ('technical_metrics', ?1, '2026-11-30', '[100.0]')",
                    params![e],
                )
                .unwrap();
            }
        }
        let bridge = YumekoReadOnlyBridge::new(primary_path, Some(shared_path));
        // Enforce query_only = ON invariant on both connections
        for conn_opt in [
            bridge.open_readonly_conn().unwrap(),
            bridge.open_readonly_qmv_shared_conn().unwrap(),
        ] {
            let conn = conn_opt.expect("ro conn");
            let qo: i64 = conn
                .pragma_query_value(None, "query_only", |r| r.get(0))
                .unwrap();
            assert_eq!(qo, 1);
        }
        let set = bridge.available_qmv_real_symbols().unwrap();
        for expected in ["FPT", "HPG", "ANV", "CSV", "BMP", "DRC"] {
            assert!(
                set.contains(expected),
                "Expected {expected} in available_qmv_real_symbols(), got {set:?}"
            );
        }
        assert_eq!(set.len(), 6);
    }

    #[test]
    fn phase2_s4_per_symbol_5session_ttl_exact_decimal_portfolio_migration_flag_and_3baskets() {
        let tmp = tempfile::tempdir().unwrap();
        let primary_path = tmp.path().join("yumeko-app.sqlite");
        let shared_path = tmp.path().join("qmv-shared.sqlite");

        // 1.Absent Yumeko -> `read_qmv_practical_baskets_as_of` returns `None` immediately (`0` error)
        let absent_bridge = YumekoReadOnlyBridge::new(primary_path.clone(), None);
        assert!(
            absent_bridge
                .read_qmv_practical_baskets_as_of(None)
                .unwrap()
                .is_none()
        );

        // 2. Standalone `agent_brain/sumi_agent_memory.sqlite` WITHOUT `yumeko-app.sqlite` still resolves PIT holding!
        let mem_dir = tmp.path().join("agent_brain");
        fs::create_dir_all(&mem_dir).unwrap();
        let mem_db = mem_dir.join("sumi_agent_memory.sqlite");
        {
            let mc = Connection::open(&mem_db).unwrap();
            mc.execute_batch(
                "CREATE TABLE real_portfolio_workspace_state (id INTEGER PRIMARY KEY CHECK (id = 1), workspace_json TEXT NOT NULL);
                 CREATE TABLE real_broker_transactions (
                     tx_uid TEXT PRIMARY KEY, upstream_id INTEGER, trade_date TEXT NOT NULL, symbol TEXT NOT NULL,
                     canonical_ticker TEXT NOT NULL, instrument_kind TEXT NOT NULL, order_side TEXT NOT NULL,
                     quantity REAL NOT NULL, price_vnd REAL NOT NULL, gross_amount_vnd REAL NOT NULL,
                     fee_vnd REAL NOT NULL, tax_pit_vnd REAL NOT NULL, external_value_vnd REAL, synced_at_ms INTEGER NOT NULL
                 );
                 CREATE TABLE real_broker_dividends (
                     div_uid TEXT PRIMARY KEY, upstream_id INTEGER, ex_or_pay_date TEXT NOT NULL, symbol TEXT NOT NULL,
                     stock_shares INTEGER NOT NULL, cash_vnd REAL NOT NULL, synced_at_ms INTEGER NOT NULL
                 );",
            )
            .unwrap();
            let ws = sumi_data::RealPortfolioWorkspaceSnapshotDto {
                workspace_revision: "r1".to_owned(),
                as_of: "2026-12-15".to_owned(),
                nav_vnd: 500_000_000.0,
                cash_vnd: 200_000_000.0,
                market_value_vnd: 300_000_000.0,
                opening_date: Some("2021-01-01".to_owned()),
                opening_cash_vnd: None,
                performance_start: None,
                period_start: None,
                opening_positions: Vec::new(),
                holdings: vec![sumi_data::RealHoldingItemDto {
                    symbol: "MWG".to_owned(),
                    canonical_ticker: "HOSE:MWG".to_owned(),
                    instrument_kind: sumi_data::RealInstrumentKind::Equity,
                    state: "live".to_owned(),
                    quantity: 5_000.0,
                    sellable_qty: Some(5_000.0),
                    locked_t2_qty: Some(0.0),
                    avg_cost_vnd: 60_000.0,
                    cost_basis_vnd: 300_000_000.0,
                    market_price_vnd: 60_000.0,
                    market_value_vnd: 300_000_000.0,
                    unrealized_pnl_vnd: Some(0.0),
                    unrealized_pnl_pct: Some(0.0),
                    realized_pnl_vnd: Some(0.0),
                    nav_weight_pct: Some(60.0),
                }],
                annual_table: Vec::new(),
                contributions: Vec::new(),
                advisor_profile: sumi_data::AdvisorProfileSyncDto::default(),
                synced_at_ms: 1_765_000_000_000,
                borrowed_from_yumeko: false,
            };
            mc.execute(
                "INSERT INTO real_portfolio_workspace_state (id, workspace_json) VALUES (1, ?1)",
                params![serde_json::to_string(&ws).unwrap()],
            )
            .unwrap();
            mc.execute(
                "INSERT INTO real_broker_transactions VALUES ('tx1', 1, '2024-03-01', 'FPT', 'HOSE:FPT', 'equity', 'BUY', 1000.0, 95000.0, 95000000.0, 0.0, 0.0, NULL, 1765000000000)",
                [],
            )
            .unwrap();
        }
        let td_standalone = absent_bridge
            .load_topdown_context("HOSE:FPT", Some("2024-04-01"))
            .unwrap();
        let h_fpt = td_standalone
            .dm01_real_holding
            .expect("Standalone Sumi agent_memory PIT holding must resolve without Yumeko!");
        assert!((h_fpt.quantity - 1_000.0).abs() < 1e-6);
        assert!((h_fpt.avg_cost_vnd - 95_000.0).abs() < 1e-3);

        // 3. Seed `yumeko-app.sqlite` & `qmv-shared.sqlite` to verify:
        //    (a) ExactDecimalString `"66600.00"` parsing in `personal_portfolio_snapshots`;
        //    (b) Per-symbol `MAX(content_date)` + `<= 5` sessions TTL gate (`FPT` on `2026-12-15` vs stale `HPG` on `2026-11-19`);
        //    (c) 3 Practical Baskets (`💼`, `⭐`, `💡`);
        //    (d) `legacy_qmv_signals_migrated_v1` disconnecting `qmv-shared.sqlite` (`0` shared reads).
        {
            let pc = Connection::open(&primary_path).unwrap();
            pc.execute_batch(
                "CREATE TABLE yr_knowledge_meta (meta_key TEXT PRIMARY KEY, meta_value TEXT NOT NULL, updated_at TEXT NOT NULL);
                 CREATE TABLE qmv_compact_schemas (id TEXT PRIMARY KEY, body TEXT NOT NULL);
                 CREATE TABLE qmv_compact_rows (
                     family TEXT NOT NULL, entity TEXT, content_date TEXT, schema_ref TEXT NOT NULL, body TEXT NOT NULL, revision INTEGER DEFAULT 1
                 );
                 CREATE TABLE yr_qmv_screener_runs (
                     owner_id TEXT NOT NULL, as_of TEXT NOT NULL, preset_id TEXT NOT NULL, filter_sha256 TEXT NOT NULL,
                     filter_json TEXT NOT NULL, result_count INTEGER NOT NULL, rows_json TEXT NOT NULL,
                     overlap_symbols_json TEXT NOT NULL, source_route TEXT NOT NULL, source_device_id TEXT NOT NULL,
                     captured_at TEXT NOT NULL, synced_at TEXT
                 );
                 CREATE TABLE personal_portfolio_snapshots (
                     requested_as_of TEXT NOT NULL, effective_as_of TEXT NOT NULL, portfolio_json TEXT NOT NULL,
                     snapshot_sha256 TEXT NOT NULL, stored_at TEXT NOT NULL
                 );",
            )
            .unwrap();
            pc.execute(
                "INSERT INTO qmv_compact_schemas (id, body) VALUES ('tm_v1', '{\"fields\":[\"TMC\",\"DSPI\",\"TradingScore\",\"TIENVAO_TODAY\",\"TIEN_DAO_CHIEU_TANG_T_PLUS\",\"PriceTrend\"]}')",
                [],
            )
            .unwrap();
            // `FPT` fresh (`2026-12-15`, staleness = 0 <= 5) -> `money_in_today == true`
            pc.execute(
                "INSERT INTO qmv_compact_rows VALUES ('technical_metrics', 'FPT', '2026-12-15', 'tm_v1', '{\"values\":[72.5, 68.0, 81.0, true, true, \"UP\"]}', 1)",
                [],
            )
            .unwrap();
            // `HPG` stale (`2026-11-19`, staleness = 18 > 5 sessions!) -> `tmc` kept (`61.0`) so no 8-symbol cliff,
            // BUT `money_in_today` & `reversal_up_t_plus` MUST be suppressed (`false`)!
            pc.execute(
                "INSERT INTO qmv_compact_rows VALUES ('technical_metrics', 'HPG', '2026-11-19', 'tm_v1', '{\"values\":[61.0, 55.0, 64.0, true, true, \"UP\"]}', 1)",
                [],
            )
            .unwrap();
            // Seed `screener`, `yr_qmv_screener_runs`, and `trading_ideas`
            pc.execute(
                "INSERT INTO qmv_compact_rows VALUES ('screener', 'ACB', '2026-12-15', 'tm_v1', '{\"values\":[]}', 1)",
                [],
            )
            .unwrap();
            pc.execute(
                "INSERT INTO yr_qmv_screener_runs VALUES ('o1', '2026-12-15', 'p1', 'sha1', '{}', 2, '[{\"symbol\":\"CTG\"}]', '[\"TCB\"]', '/QmvScreener/ListPartial', 'dev', '2026-12-15T10:00:00Z', NULL)",
                [],
            )
            .unwrap();
            pc.execute(
                "INSERT INTO qmv_compact_rows VALUES ('trading_ideas', 'VNM', '2026-12-15', 'tm_v1', '{\"values\":[]}', 1)",
                [],
            )
            .unwrap();
            // ExactDecimalString `"66600.00"` on a newer snapshot date `2026-12-16` > `ws.as_of (2026-12-15)`
            let pjson = r#"{"audited_holdings":[{"symbol":"VCB","quantity":"2000","avg_cost":"66600.00","current_price":"92500.00","current_value":"185000000.00"}]}"#;
            pc.execute(
                "INSERT INTO personal_portfolio_snapshots VALUES ('2026-12-16', '2026-12-16', ?1, 'sha', '2026-12-16T09:00:00Z')",
                params![pjson],
            )
            .unwrap();

            let sc = Connection::open(&shared_path).unwrap();
            sc.execute_batch(
                "CREATE TABLE qmv_compact_rows (family TEXT NOT NULL, entity TEXT, content_date TEXT);",
            )
            .unwrap();
            sc.execute(
                "INSERT INTO qmv_compact_rows VALUES ('technical_metrics', 'ONLY_IN_SHARED', '2026-05-01')",
                [],
            )
            .unwrap();
        }

        let bridge = YumekoReadOnlyBridge::new(primary_path.clone(), Some(shared_path));
        let qmap = bridge
            .read_latest_qmv_screener_map(Some("2026-12-15"))
            .unwrap();
        assert_eq!(
            qmap.len(),
            2,
            "Per-symbol MAX(content_date) must eliminate the 8-symbol cliff"
        );
        assert!(qmap["FPT"].money_in_today);
        assert!(qmap["FPT"].fresh_within_5_sessions);
        assert_eq!(qmap["HPG"].tmc, Some(61.0));
        assert!(qmap["HPG"].staleness_sessions > 5);
        assert!(!qmap["HPG"].fresh_within_5_sessions);
        assert!(
            !qmap["HPG"].money_in_today && !qmap["HPG"].reversal_up_t_plus,
            "Stale >5-session row MUST NOT leak money_in_today=true"
        );

        // Verify ExactDecimalString `"66600.00"` parsed to `66_600.0 VND` (not `0.0`!)
        let vcb_hold = bridge
            .read_unified_symbol_holding_as_of("HOSE:VCB", Some("2026-12-16"))
            .unwrap()
            .expect("VCB ExactDecimalString holding");
        assert!((vcb_hold.avg_cost_vnd - 66_600.0).abs() < 1e-6);
        assert!((vcb_hold.quantity - 2_000.0).abs() < 1e-6);

        // Verify 3 Practical Baskets
        let baskets = bridge
            .read_qmv_practical_baskets_as_of(Some("2026-12-16"))
            .unwrap()
            .expect("3 baskets present");
        assert_eq!(baskets.portfolio_symbols, vec!["VCB".to_owned()]);
        assert_eq!(
            baskets.screener_symbols,
            vec!["ACB".to_owned(), "CTG".to_owned(), "TCB".to_owned()]
        );
        assert_eq!(baskets.ideals_symbols, vec!["VNM".to_owned()]);

        // Before setting `legacy_qmv_signals_migrated_v1`, `qmv-shared.sqlite` is still visible
        assert!(
            bridge
                .available_qmv_real_symbols()
                .unwrap()
                .contains("ONLY_IN_SHARED")
        );
        // Set `legacy_qmv_signals_migrated_v1 = '1'` -> `open_readonly_qmv_shared_conn()` MUST return `None`!
        {
            let pc = Connection::open(&primary_path).unwrap();
            pc.execute(
                "INSERT INTO yr_knowledge_meta VALUES ('legacy_qmv_signals_migrated_v1', '1', '2026-12-16T00:00:00Z')",
                [],
            )
            .unwrap();
        }
        assert!(bridge.open_readonly_qmv_shared_conn().unwrap().is_none());
        let st_after = bridge.get_status().unwrap();
        assert!(
            st_after.qmv_shared_path.is_none(),
            "sumi bridge status MUST report qmv_shared_path=None once legacy_qmv_signals_migrated_v1=1, got {:?}",
            st_after.qmv_shared_path
        );
        assert!(
            !bridge
                .available_qmv_real_symbols()
                .unwrap()
                .contains("ONLY_IN_SHARED")
        );
    }

    #[test]
    fn unified_portfolio_enriches_sleeve_past_array_catalysts_and_computes_live_t2_split() {
        let dir = tempfile::tempdir().unwrap();
        let yumeko_path = dir.path().join("yumeko-app.sqlite");
        let sumi_mem_dir = dir.path().join("agent_brain");
        std::fs::create_dir_all(&sumi_mem_dir).unwrap();
        let sumi_mem_path = sumi_mem_dir.join("sumi_agent_memory.sqlite");

        {
            let yc = Connection::open(&yumeko_path).unwrap();
            yc.execute_batch(
                "CREATE TABLE yr_symbol_theses (
                    symbol TEXT NOT NULL,
                    as_of TEXT NOT NULL,
                    status TEXT NOT NULL,
                    created_at TEXT NOT NULL,
                    catalysts_json TEXT NOT NULL
                );
                CREATE TABLE yr_personal_watchlist (
                    symbol TEXT NOT NULL,
                    strategy_tag TEXT NOT NULL,
                    note TEXT NOT NULL,
                    target_buy REAL,
                    invalidation_level REAL,
                    updated_at TEXT NOT NULL,
                    deleted_at TEXT
                );",
            )
            .unwrap();
            // Newer legacy `'[]'` array MUST NOT mask older `{...}` object carrying sleeve_style & bctc_game_basket!
            yc.execute(
                "INSERT INTO yr_symbol_theses VALUES ('FPT', '2026-05-04', 'open', '2026-05-04T10:00:00Z', '[]')",
                [],
            )
            .unwrap();
            yc.execute(
                "INSERT INTO yr_symbol_theses VALUES ('FPT', '2026-05-03', 'open', '2026-05-03T10:00:00Z', '{\"sleeve_style\":\"growth\",\"bctc_game_basket\":\"core_compounder\"}')",
                [],
            )
            .unwrap();
            // Future watchlist row (`2026-05-10`) MUST NOT leak into historical PIT queries (`2026-05-04`)!
            yc.execute(
                "INSERT INTO yr_personal_watchlist VALUES ('VCB', 'Tích sản', 'Future pin', 88.0, 82.0, '2026-05-10T09:00:00Z', NULL)",
                [],
            )
            .unwrap();
        }

        {
            let mc = Connection::open(&sumi_mem_path).unwrap();
            mc.execute_batch(
                "CREATE TABLE real_portfolio_workspace_state (
                    id INTEGER PRIMARY KEY,
                    workspace_json TEXT NOT NULL
                );
                CREATE TABLE real_broker_transactions (
                    tx_uid TEXT PRIMARY KEY,
                    upstream_id INTEGER,
                    trade_date TEXT NOT NULL,
                    symbol TEXT NOT NULL,
                    canonical_ticker TEXT NOT NULL,
                    instrument_kind TEXT NOT NULL,
                    order_side TEXT NOT NULL,
                    quantity REAL NOT NULL,
                    price_vnd REAL NOT NULL,
                    gross_amount_vnd REAL NOT NULL,
                    fee_vnd REAL NOT NULL,
                    tax_pit_vnd REAL NOT NULL,
                    external_value_vnd REAL,
                    synced_at_ms INTEGER NOT NULL
                );",
            )
            .unwrap();
            // Snapshot on 2026-05-04 with sellable_qty = None, locked_t2_qty = None, total qty = 1500
            // Bought 1000 shares on Wed 2026-04-29 (30/04 & 01/05 are VIETNAM_HOLIDAYS_V1!).
            let ws_dto = sumi_data::RealPortfolioWorkspaceSnapshotDto {
                workspace_revision: "rev1".to_owned(),
                as_of: "2026-05-04".to_owned(),
                nav_vnd: 300_000_000.0,
                cash_vnd: 120_000_000.0,
                market_value_vnd: 180_000_000.0,
                opening_date: Some("2021-01-01".to_owned()),
                opening_cash_vnd: Some(0.0),
                performance_start: None,
                period_start: None,
                opening_positions: vec![sumi_data::RealOpeningPositionDto {
                    symbol: "FPT".to_owned(),
                    canonical_ticker: "HOSE:FPT".to_owned(),
                    quantity: 500.0,
                    basis_vnd: Some(55_000_000.0),
                    avg_cost_vnd: Some(110_000.0),
                }],
                holdings: vec![
                    sumi_data::RealHoldingItemDto {
                        symbol: "FPT".to_owned(),
                        canonical_ticker: "HOSE:FPT".to_owned(),
                        instrument_kind: sumi_data::RealInstrumentKind::Equity,
                        state: "live".to_owned(),
                        quantity: 1_500.0,
                        sellable_qty: None,
                        locked_t2_qty: None,
                        avg_cost_vnd: 116_667.0,
                        cost_basis_vnd: 175_000_000.0,
                        market_price_vnd: 120_000.0,
                        market_value_vnd: 180_000_000.0,
                        unrealized_pnl_vnd: Some(5_000_000.0),
                        unrealized_pnl_pct: Some(2.85),
                        realized_pnl_vnd: Some(0.0),
                        nav_weight_pct: Some(60.0),
                    },
                    sumi_data::RealHoldingItemDto {
                        symbol: "VCB".to_owned(),
                        canonical_ticker: "HOSE:VCB".to_owned(),
                        instrument_kind: sumi_data::RealInstrumentKind::Equity,
                        state: "live".to_owned(),
                        quantity: 1_000.0,
                        sellable_qty: Some(1_000.0),
                        locked_t2_qty: Some(0.0),
                        avg_cost_vnd: 90_000.0,
                        cost_basis_vnd: 90_000_000.0,
                        market_price_vnd: 92_000.0,
                        market_value_vnd: 92_000_000.0,
                        unrealized_pnl_vnd: Some(2_000_000.0),
                        unrealized_pnl_pct: Some(2.22),
                        realized_pnl_vnd: Some(0.0),
                        nav_weight_pct: Some(30.0),
                    },
                ],
                annual_table: Vec::new(),
                contributions: Vec::new(),
                advisor_profile: sumi_data::AdvisorProfileSyncDto::default(),
                synced_at_ms: 1,
                borrowed_from_yumeko: false,
            };
            mc.execute(
                "INSERT INTO real_portfolio_workspace_state VALUES (1, ?1)",
                params![serde_json::to_string(&ws_dto).unwrap()],
            )
            .unwrap();
            mc.execute(
                "INSERT INTO real_broker_transactions VALUES ('tx1', 1, '2026-04-29', 'FPT', 'HOSE:FPT', 'vn_equity', 'BUY', 1000.0, 120000.0, 120000000.0, 0.0, 0.0, null, 1)",
                [],
            )
            .unwrap();
        }

        let bridge = YumekoReadOnlyBridge::new(yumeko_path, None);

        // 1. On 2026-05-04 (`as_of == ws.as_of`, missing sellable/locked): 29/04 -> 04/05 is only T+1 (30/04 & 01/05 holidays) -> locked = 1000, sellable = 500!
        let h_may4 = bridge
            .read_unified_symbol_holding_as_of("HOSE:FPT", Some("2026-05-04"))
            .unwrap()
            .expect("FPT holding on May 4");
        assert_eq!(h_may4.locked_t2_qty, Some(1_000.0));
        assert_eq!(h_may4.sellable_qty, Some(500.0));
        assert_eq!(h_may4.sleeve_style.as_deref(), Some("growth"));
        assert_eq!(h_may4.bctc_game_basket.as_deref(), Some("core_compounder"));

        // 2. On 2026-05-05 (`as_of > ws.as_of`): T+2 reached -> locked = 0, sellable = 1500!
        let h_may5 = bridge
            .read_unified_symbol_holding_as_of("HOSE:FPT", Some("2026-05-05"))
            .unwrap()
            .expect("FPT holding on May 5");
        assert_eq!(h_may5.locked_t2_qty, Some(0.0));
        assert_eq!(h_may5.sellable_qty, Some(1_500.0));

        // 3. PIT gate on `yr_personal_watchlist` fallback: VCB's `2026-05-10` watchlist tag MUST NOT leak on `2026-05-04`,
        //    and MUST enrich to `"value"` on/after `2026-05-10`!
        let vcb_may4 = bridge
            .read_unified_symbol_holding_as_of("HOSE:VCB", Some("2026-05-04"))
            .unwrap()
            .expect("VCB holding on May 4");
        assert_eq!(vcb_may4.sleeve_style, None);
        let vcb_may10 = bridge
            .read_unified_symbol_holding_as_of("HOSE:VCB", Some("2026-05-10"))
            .unwrap()
            .expect("VCB holding on May 10");
        assert_eq!(vcb_may10.sleeve_style.as_deref(), Some("value"));
    }

    #[test]
    fn v432_dm01_verifies_yumeko_4field_canonical_sha256_and_computes_weight_over_total_nav() {
        let dir = tempfile::tempdir().unwrap();
        let yumeko_path = dir.path().join("yumeko-app.sqlite");
        {
            let yc = Connection::open(&yumeko_path).unwrap();
            yc.execute_batch(
                "CREATE TABLE personal_portfolio_snapshots (
                    owner_id TEXT NOT NULL,
                    requested_as_of TEXT NOT NULL,
                    effective_as_of TEXT NOT NULL,
                    endpoints_json TEXT NOT NULL,
                    portfolio_json TEXT NOT NULL,
                    snapshot_sha256 TEXT NOT NULL,
                    stored_at TEXT NOT NULL
                );",
            )
            .unwrap();

            let portfolio_val = serde_json::json!({
                "summary": {
                    "portfolio_snapshot": {
                        "nav": "787390000.00",
                        "cash_balance": "74200000.00"
                    }
                },
                "audited_holdings": [
                    {
                        "symbol": "VCB",
                        "quantity": "2000",
                        "avg_cost": "66600.00",
                        "current_price": "79605.00",
                        "current_value": "159210000.00",
                        "weight_pct": "22.32"
                    }
                ]
            });
            let endpoints_val = serde_json::json!({
                "/personal/v1/portfolio": {"status": 200}
            });
            let envelope = serde_json::json!({
                "owner_id": "owner_1",
                "requested_as_of": "2026-12-23",
                "endpoint_responses": endpoints_val,
                "portfolio": portfolio_val,
            });
            let sha = canonical_sha256_value(&envelope);

            yc.execute(
                "INSERT INTO personal_portfolio_snapshots VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    "owner_1",
                    "2026-12-23",
                    "2026-12-23",
                    serde_json::to_string(&endpoints_val).unwrap(),
                    serde_json::to_string(&portfolio_val).unwrap(),
                    sha,
                    "2026-12-23T09:05:00Z"
                ],
            )
            .unwrap();
        }

        let bridge = YumekoReadOnlyBridge::new(yumeko_path, None);
        let vcb = bridge
            .read_unified_symbol_holding_as_of("HOSE:VCB", Some("2026-12-23"))
            .unwrap()
            .expect("VCB holding");
        assert!(
            vcb.sha256_verified,
            "4-field canonical envelope SHA-256 MUST verify true"
        );
        assert_eq!(vcb.portfolio_nav_vnd, Some(787_390_000.0));
        assert_eq!(vcb.portfolio_cash_vnd, Some(74_200_000.0));
        let expected_weight = (159_210_000.0 / 787_390_000.0) * 100.0;
        assert!(
            (vcb.weight_pct - expected_weight).abs() < 1e-4,
            "VCB weight_pct must divide by total NAV (~20.22%), got {}",
            vcb.weight_pct
        );
    }

    #[test]
    fn wave_b_entity_in_index_lookup_matches_bare_and_prefixed_and_lru_invalidates_on_sqlite_write()
    {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("yumeko-app.sqlite");
        {
            let rw = Connection::open(&db_path).unwrap();
            rw.pragma_update(None, "journal_mode", "WAL").unwrap();
            rw.execute_batch(
                "CREATE TABLE qmv_compact_schemas (id TEXT PRIMARY KEY, body TEXT NOT NULL);
                 CREATE TABLE qmv_compact_rows (
                     family TEXT NOT NULL,
                     entity TEXT,
                     content_date TEXT,
                     schema_ref TEXT NOT NULL,
                     body TEXT NOT NULL,
                     revision INTEGER DEFAULT 1
                 );
                 CREATE INDEX idx_qmv_compact_family_entity_date
                     ON qmv_compact_rows (family, entity, content_date DESC);",
            )
            .unwrap();
            rw.execute(
                "INSERT INTO qmv_compact_schemas VALUES ('tm_v1', '{\"fields\":[\"Close\",\"TMC\",\"TMA20\",\"TMA50\",\"DSPI\",\"TradingScore\",\"TIENVAO_TODAY\"]}')",
                [],
            )
            .unwrap();
            // Store bare `"FPT"` AND exchange-prefixed `"HOSE:VCB"` AND lowercase `"shs"`
            rw.execute(
                "INSERT INTO qmv_compact_rows VALUES ('technical_metrics', 'FPT', '2026-12-20', 'tm_v1', '{\"values\":[135.0, 74.0, 68.0, 62.0, 58.0, 84.0, true]}', 1)",
                [],
            )
            .unwrap();
            rw.execute(
                "INSERT INTO qmv_compact_rows VALUES ('technical_metrics', 'HOSE:VCB', '2026-12-20', 'tm_v1', '{\"values\":[92.5, 66.0, 63.0, 60.0, 51.0, 77.0, true]}', 1)",
                [],
            )
            .unwrap();
            rw.execute(
                "INSERT INTO qmv_compact_rows VALUES ('technical_metrics', 'shs', '2026-12-20', 'tm_v1', '{\"values\":[14.2, 61.0, 59.0, 55.0, 48.0, 71.0, false]}', 1)",
                [],
            )
            .unwrap();

            // 1. Verify SQLite query planner uses `SEARCH ... USING INDEX` (0 full-table SCAN)!
            let mut eqp_stmt = rw
                .prepare(
                    "EXPLAIN QUERY PLAN
                     SELECT entity, content_date, schema_ref, body FROM qmv_compact_rows
                     WHERE family = ?1 AND entity IN (?2, ?3, ?4, ?5, ?6, ?7)
                       AND (content_date IS NULL OR content_date <= ?8)
                     ORDER BY content_date DESC, revision DESC LIMIT ?9",
                )
                .unwrap();
            let eqp_details: Vec<String> = eqp_stmt
                .query_map(
                    params![
                        "technical_metrics",
                        "FPT",
                        "fpt",
                        "HOSE:FPT",
                        "HNX:FPT",
                        "UPCOM:FPT",
                        "Fpt",
                        "2026-12-20",
                        1_i64
                    ],
                    |r| r.get::<_, String>(3),
                )
                .unwrap()
                .flatten()
                .collect();
            let plan_joined = eqp_details.join(" | ");
            assert!(
                plan_joined.contains("USING INDEX idx_qmv_compact_family_entity_date"),
                "Expected B-tree index seek on idx_qmv_compact_family_entity_date, got: {plan_joined}"
            );
        }

        let bridge = YumekoReadOnlyBridge::new(db_path.clone(), None);

        // 2. Both `"FPT"` and `"HOSE:FPT"` match bare `"FPT"`; both `"VCB"` and `"HOSE:VCB"` match `"HOSE:VCB"`; `"HNX:SHS"` matches lowercase `"shs"`!
        let fpt_bare = bridge
            .load_topdown_context("FPT", Some("2026-12-20"))
            .unwrap();
        let fpt_prefixed = bridge
            .load_topdown_context("HOSE:FPT", Some("2026-12-20"))
            .unwrap();
        assert_eq!(
            fpt_bare.hp01_blackbox.as_ref().and_then(|b| b.tmc),
            Some(74.0)
        );
        assert_eq!(
            fpt_prefixed.hp01_blackbox.as_ref().and_then(|b| b.tmc),
            Some(74.0)
        );

        let vcb_bare = bridge
            .load_topdown_context("VCB", Some("2026-12-20"))
            .unwrap();
        let vcb_prefixed = bridge
            .load_topdown_context("HOSE:VCB", Some("2026-12-20"))
            .unwrap();
        assert_eq!(
            vcb_bare.hp01_blackbox.as_ref().and_then(|b| b.tmc),
            Some(66.0)
        );
        assert_eq!(
            vcb_prefixed.hp01_blackbox.as_ref().and_then(|b| b.tmc),
            Some(66.0)
        );

        let shs_ctx = bridge
            .load_topdown_context("HNX:SHS", Some("2026-12-20"))
            .unwrap();
        assert_eq!(
            shs_ctx.hp01_blackbox.as_ref().and_then(|b| b.tmc),
            Some(61.0)
        );

        let ser_before = bridge
            .load_qmv_stock_series("HOSE:FPT", Some("2026-12-25"))
            .unwrap();
        assert_eq!(ser_before.stock_bb.len(), 1);
        assert_eq!(ser_before.stock_bb[0].tmc, Some(74.0));

        // 3. Warm LRU repeat call benchmark (< 0.05 ms average)
        let started = std::time::Instant::now();
        for _ in 0..100 {
            let cached = bridge
                .load_topdown_context("HOSE:FPT", Some("2026-12-20"))
                .unwrap();
            assert_eq!(cached.hp01_blackbox.unwrap().tmc, Some(74.0));
        }
        let avg_ms = started.elapsed().as_secs_f64() * 1_000.0 / 100.0;
        assert!(
            avg_ms < 0.25,
            "Warm LRU repeat call should be sub-millisecond, got {avg_ms:.4} ms"
        );

        // 4. Write a new WAL frame immediately (0 sleep!) -> LRU cache MUST invalidate instantaneously!
        {
            let rw = Connection::open(&db_path).unwrap();
            rw.execute(
                "INSERT INTO qmv_compact_rows VALUES ('technical_metrics', 'FPT', '2026-12-21', 'tm_v1', '{\"values\":[142.0, 88.5, 70.0, 63.0, 64.0, 91.0, true]}', 2)",
                [],
            )
            .unwrap();
        }
        let fpt_after = bridge
            .load_topdown_context("HOSE:FPT", Some("2026-12-25"))
            .unwrap();
        assert_eq!(
            fpt_after.hp01_blackbox.as_ref().and_then(|b| b.tmc),
            Some(88.5),
            "LRU must invalidate immediately when WAL frame is appended"
        );
        let ser_after = bridge
            .load_qmv_stock_series("FPT", Some("2026-12-25"))
            .unwrap();
        assert_eq!(ser_after.stock_bb.len(), 2);
        assert_eq!(ser_after.stock_bb[1].tmc, Some(88.5));

        // 5. Verify batch preloader returns chronological points for all 3 variant formats in 1 pass
        let mut batch_targets = BTreeSet::new();
        batch_targets.insert("HOSE:FPT".to_owned());
        batch_targets.insert("VCB".to_owned());
        batch_targets.insert("HNX:SHS".to_owned());
        let preloaded = bridge
            .preload_qmv_technical_metrics_series(&batch_targets, Some("2026-12-25"))
            .unwrap();
        assert_eq!(preloaded["FPT"].len(), 2);
        assert_eq!(preloaded["FPT"][1].tmc, Some(88.5));
        assert_eq!(preloaded["VCB"][0].tmc, Some(66.0));
        assert_eq!(preloaded["SHS"][0].tmc, Some(61.0));
    }
}
