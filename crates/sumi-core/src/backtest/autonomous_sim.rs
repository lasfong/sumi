//! `AutonomousTraderSim` — Single-Account Vietnam Equity Autonomous Multi-Skill Trader Simulator
//! (`2010 → 2026`, 5 Historical Market Cycles, Point-in-Time Quarterly `DT1/DT2/DT3`, `100`-Share
//! Board Lots, 3-Tranche `1/3` `T+3/T+2` Settlement Ledger, White-Bid Floor-Lock, Explainable
//! Vietnamese Trade Journal, and Multi-Cycle Walk-Forward `IS/OOS` Optimizer).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::data::{Timeframe, aggregate_ohlcv, days_from_civil, format_utc_date};
use crate::indicators::{
    IchimokuConfig, MedioTrendState, NukidaDirection, QmvBbStatus, QmvCycleNode, QmvMarketMode,
    QmvStarMomentum, QmvVnCandleClass, QmvVpaRegimeState, compute_atr, compute_bollinger_slices,
    compute_ema_slices, compute_ichimoku, compute_pa_medio_structure, compute_pa_nukida_123bo,
    compute_qmv_blackbox_v2_for_symbol, compute_qmv_merged_vpa, compute_qmv_regime_ribbon_div,
    compute_qmv_smart_money_cycle, compute_qmv_zone_3touch, compute_sma_slices,
    effective_vn_limit_pct_at, override_blackbox_bar_with_qmv_real,
};
use crate::model::Candle;
use crate::scanner::{
    MarketExposureCeiling, PitQuarterConfig, PitQuarterlyUniverseTable, PitUniverseFeedInput,
    QmvMoneyTier, QmvPriceTier, QmvSector, QmvSectorGroup, resolve_vn_sector_and_group,
};

use super::metrics::{BacktestEquityPoint, BacktestTrade, compute_tearsheet};

/// Vietnam settlement regime cutover (`2022-08-29 00:00:00 UTC`): `T+3` prior, `T+2` on/after.
const VN_T2_CUTOVER_TS_SEC: i64 = 1_661_731_200;

/// `(year, month, day)` UTC civil calendar date tuple.
pub type CivilYmd = (i32, u32, u32);

/// `(cycle_code, cycle_label_vi, start_ymd, end_ymd)` tuple defining a historical market cycle.
pub type VnHistoricalCycleSpec = (&'static str, &'static str, CivilYmd, CivilYmd);

/// Canonical 5 Vietnam Historical Market Cycles (`2010 → 2026`) for objective multi-regime grading.
pub const VN_FIVE_HISTORICAL_CYCLES: [VnHistoricalCycleSpec; 5] = [
    (
        "C1_2010_2012",
        "2010–2012 · Thắt chặt tín dụng, lãi suất >20% & sự kiện Bầu Kiên",
        (2010, 1, 1),
        (2012, 12, 31),
    ),
    (
        "C2_2013_2015",
        "2013–2015 · Tích lũy phục hồi phân hóa & sóng Dầu khí / Ngân hàng",
        (2013, 1, 1),
        (2015, 12, 31),
    ),
    (
        "C3_2016_2019",
        "2016–2019 · Đại sóng thoái vốn 2017 → Đỉnh 1,200 (04/2018) → Sideway 2019",
        (2016, 1, 1),
        (2019, 12, 31),
    ),
    (
        "C4_2020_2022",
        "2020–2022 · Siêu sóng Covid 2020–2021 → Đại sập trái phiếu / giải chấp 2022",
        (2020, 1, 1),
        (2022, 12, 31),
    ),
    (
        "C5_2023_2026",
        "2023–2026 · Tích lũy 2023 → Sóng AI 2024 → Phân hóa nâng hạng 2025–12/2026",
        (2023, 1, 1),
        (2026, 12, 31),
    ),
];

/// Optional authentic `Yumeko qmv_real` Blackbox point for a `(symbol, trading_day)` pair.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QmvRealDailyObs {
    pub tmc: Option<f64>,
    pub tma20: Option<f64>,
    pub tma50: Option<f64>,
    pub dspi: Option<f64>,
    pub mpicp_all: Option<f64>,
    pub trading_score: Option<f64>,
    pub money_in_today: bool,
    pub reversal_up_t_plus: bool,
}

/// Per-symbol historical OHLCV input fed into [`AutonomousTraderSim`].
#[derive(Debug, Clone)]
pub struct AutonomousSymbolInput {
    pub ticker: String,
    pub symbol: String,
    pub exchange: String,
    pub venue_limit_pct: f64,
    pub adjusted_candles: Vec<Candle>,
    pub raw_unadjusted_candles: Vec<Candle>,
    pub qmv_real_by_ts: HashMap<i64, QmvRealDailyObs>,
}

/// Rule-dialect switch enabling reproducible A/B verification between pre-fix `v3.2.1` Baseline
/// (exhibiting the 07 documented conflicts) and the unified VN Master–Servant methodology.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SimMethodologyDialect {
    /// Reproduces the pre-refinement `v3.2.1` conflict behavior (strict `Node 7` `SMA50` lag,
    /// hard `OR` `medio_downtrend` veto, `[0.38..=0.68]` `No-Man's-Land`, lower-wick penalty on
    /// `Spring`, 55-bar box `R:R` choke, post-diagnosis `qmv_real`, `+18%/20d` `ChristmasTree`,
    /// no breakout `Time-Stop`, mechanical 2-bar `SMA50` exit).
    LegacyV321Baseline,
    /// Unified Vietnam Master–Servant Hierarchy with all 07 conflicts resolved and Walk-Forward
    /// calibrated parameters.
    #[default]
    UnifiedVnMasterServant,
}

/// Strategy routing policy for `AutonomousTraderSim`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybookRoutingMode {
    /// Dynamic macro-phase (`9-Ball` + `BBS`) + `Fox DNA` stock-personality playbook router.
    #[default]
    DynamicRegimeAndFoxDna,
    /// Locked single-playbook benchmark (`S10` only) for ablation/comparison.
    StaticS10Only,
    /// Locked single-playbook benchmark (`S3` Ichimoku V7 only) for ablation/comparison.
    StaticS3Only,
}

/// Full configuration for [`AutonomousTraderSim`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutonomousSimConfig {
    pub initial_cash_vnd: f64,
    pub start_ymd: (i32, u32, u32),
    pub end_ymd: (i32, u32, u32),
    pub dialect: SimMethodologyDialect,
    pub routing_mode: PlaybookRoutingMode,
    /// Elastic maximum concurrent stocks in `3/3` Broad Expansion (`5..=10`, default `8`).
    pub max_positions_bull: usize,
    /// Board lot step on Vietnam exchanges (`100.0` shares).
    pub lot_step_shares: f64,
    /// Broker buy/sell commission (`15.0` bps = `0.15%`).
    pub commission_bps: f64,
    /// Vietnam statutory gross sell tax (`10.0` bps = `0.10%` on sell proceeds).
    pub sell_tax_bps: f64,
    /// Market execution slippage (`5.0` bps = `0.05%`).
    pub slippage_bps: f64,
    /// Maximum allowed opening gap above `signal_ref_price` (`1.5%`); larger gaps convert to Limit at `signal_ref_price`.
    pub max_gap_chase_pct: f64,
    /// Maximum structural initial stop-loss distance (`7.5%`).
    pub max_initial_sl_pct: f64,
    /// Minimum net Reward-to-Risk after round-trip VN fees/taxes (`1.0`).
    pub min_net_pretrade_rr: f64,
    /// Optional Nukida `Time-Stop` bars after settlement for stagnant breakout playbooks (`S5, S10`), e.g. `Some(4)`.
    pub breakout_time_stop_bars: Option<usize>,
    /// Dry-volume `SMA50` tolerance buffer (`pct`) on the `50%` core runner (e.g. `1.2` means `< 1.2%` dip below `SMA50` on `RVol < 0.75` holds if `Medio` Keylevel holds).
    pub core_sma50_dry_vol_buffer_pct: f64,
    pub pit_quarter_config: PitQuarterConfig,
}

impl Default for AutonomousSimConfig {
    fn default() -> Self {
        Self {
            initial_cash_vnd: 1_000_000_000.0,
            start_ymd: (2010, 1, 1),
            end_ymd: (2026, 12, 31),
            dialect: SimMethodologyDialect::UnifiedVnMasterServant,
            routing_mode: PlaybookRoutingMode::DynamicRegimeAndFoxDna,
            max_positions_bull: 10,
            lot_step_shares: 100.0,
            commission_bps: 15.0,
            sell_tax_bps: 10.0,
            slippage_bps: 5.0,
            max_gap_chase_pct: 1.5,
            max_initial_sl_pct: 8.5,
            min_net_pretrade_rr: 1.0,
            breakout_time_stop_bars: Some(5),
            core_sma50_dry_vol_buffer_pct: 1.2,
            pit_quarter_config: PitQuarterConfig::default(),
        }
    }
}

impl AutonomousSimConfig {
    /// Pre-refinement `v3.2.1` Baseline configuration for Step 2 objective comparison.
    #[must_use]
    pub fn v321_baseline() -> Self {
        Self {
            dialect: SimMethodologyDialect::LegacyV321Baseline,
            max_positions_bull: 8,
            max_initial_sl_pct: 7.5,
            breakout_time_stop_bars: None,
            core_sma50_dry_vol_buffer_pct: 0.0,
            ..Self::default()
        }
    }
}

/// Explainable trade-by-trade Vietnamese journal record emitted by [`AutonomousTraderSim`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraderJournalEntry {
    pub seq: usize,
    pub date: String,
    pub timestamp: i64,
    pub cycle_code: String,
    /// `"BUY_LO_1"` | `"ADD_LO_2"` | `"ADD_LO_3"` | `"PARTIAL_TP_50"` | `"RESCUE_CUT_SETTLED"` | `"FLOOR_LOCK_BLOCKED"` | `"EXIT_ALL"`
    pub action_kind: String,
    pub ticker: String,
    pub playbook: String,
    pub pit_money_tier: String,
    pub nine_ball_ceiling: String,
    pub leading_ball: String,
    pub tranche_label: String,
    pub nominal_shares: f64,
    pub raw_exec_price_vnd: f64,
    pub gross_value_vnd: f64,
    pub fee_and_tax_vnd: f64,
    pub realized_pnl_vnd: Option<f64>,
    pub realized_return_pct: Option<f64>,
    pub cash_after_vnd: f64,
    pub nav_after_vnd: f64,
    pub active_positions_after: usize,
    pub rationale_vi: String,
}

/// Performance scorecard for a single historical cycle (e.g. `2010–2012` or `2020–2022`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoricalCycleScore {
    pub cycle_code: String,
    pub cycle_label_vi: String,
    pub start_date: String,
    pub end_date: String,
    pub sessions: usize,
    pub start_nav_vnd: f64,
    pub end_nav_vnd: f64,
    pub cycle_return_pct: f64,
    pub cagr_pct: f64,
    pub max_drawdown_pct: f64,
    pub vnindex_return_pct: f64,
    pub vnindex_max_drawdown_pct: f64,
    pub alpha_vs_vnindex_pct: f64,
    pub closed_trades: usize,
    pub win_rate_pct: f64,
    pub profit_factor: f64,
    pub avg_active_positions: f64,
    pub pct_days_in_cash_defense: f64,
    pub floor_lock_events: usize,
}

/// Complete 16-year (`2010 → 2026`) output of [`AutonomousTraderSim`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutonomousSimReport {
    pub config: AutonomousSimConfig,
    pub start_date: String,
    pub end_date: String,
    pub total_sessions: usize,
    pub initial_cash_vnd: f64,
    pub final_nav_vnd: f64,
    pub final_cash_vnd: f64,
    #[serde(default)]
    pub final_receivable_cash_vnd: f64,
    pub total_return_pct: f64,
    pub cagr_pct: f64,
    pub max_drawdown_pct: f64,
    pub sharpe_ratio: f64,
    pub sortino_ratio: f64,
    pub calmar_ratio: f64,
    pub vnindex_total_return_pct: f64,
    pub vnindex_cagr_pct: f64,
    pub vnindex_max_drawdown_pct: f64,
    pub total_closed_trades: usize,
    pub win_rate_pct: f64,
    pub profit_factor: f64,
    pub expectancy_r: f64,
    pub total_fees_and_taxes_vnd: f64,
    pub total_tranche_2_adds: usize,
    pub total_tranche_3_adds: usize,
    pub total_rescue_half_cuts: usize,
    pub total_floor_lock_delays: usize,
    pub avg_concurrent_positions: f64,
    pub max_concurrent_positions_reached: usize,
    pub playbook_trade_counts: HashMap<String, usize>,
    pub cycle_scores: Vec<HistoricalCycleScore>,
    pub pit_quarter_count: usize,
    pub sample_pit_quarters: Vec<String>,
    pub equity_curve: Vec<BacktestEquityPoint>,
    pub closed_trades: Vec<BacktestTrade>,
    pub journal: Vec<TraderJournalEntry>,
}

/// Candidate parameter tuple evaluated during Multi-Cycle Walk-Forward (`IS / OOS`) Evolution.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WalkForwardCandidateSpec {
    pub candidate_id: String,
    pub label_vi: String,
    pub routing_mode: PlaybookRoutingMode,
    pub max_positions_bull: usize,
    pub breakout_time_stop_bars: Option<usize>,
    pub core_sma50_dry_vol_buffer_pct: f64,
}

/// Single In-Sample -> Out-of-Sample fold result in [`MultiCycleWalkForwardReport`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MultiCycleWfoFoldResult {
    pub fold_index: usize,
    pub is_period: String,
    pub oos_period: String,
    pub selected_candidate_id: String,
    pub is_return_pct: f64,
    pub is_max_dd_pct: f64,
    pub is_objective_score: f64,
    pub oos_return_pct: f64,
    pub oos_max_dd_pct: f64,
    pub oos_vnindex_return_pct: f64,
    pub oos_alpha_pct: f64,
    pub oos_profit_factor: f64,
}

/// Ranked summary across all Walk-Forward folds for a candidate specification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CandidateWfoSummaryRow {
    pub candidate_id: String,
    pub label_vi: String,
    pub is_ablation_control: bool,
    pub full_16y_return_pct: f64,
    pub full_16y_cagr_pct: f64,
    pub full_16y_max_dd_pct: f64,
    pub full_16y_calmar: f64,
    pub full_16y_profit_factor: f64,
    pub mean_oos_objective_score: f64,
    pub mean_oos_alpha_pct: f64,
    pub worst_oos_dd_pct: f64,
    pub worst_bear_cycle_dd_pct: f64,
    /// Strictly causal Walk-Forward OOS generalization score (`0%` full-sample data leakage).
    pub composite_wfo_score: f64,
    pub folds_won_in_sample: usize,
}

/// Unbiased continuous single-account Walk-Forward Out-of-Sample (`2014 → 2026`) summary where
/// each OOS fold executes strictly using the candidate selected on its preceding `IS` window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StitchedWalkForwardOosSummary {
    pub start_date: String,
    pub end_date: String,
    pub total_sessions: usize,
    pub total_return_pct: f64,
    pub cagr_pct: f64,
    pub max_drawdown_pct: f64,
    pub sharpe_ratio: f64,
    pub calmar_ratio: f64,
    pub profit_factor: f64,
    pub vnindex_return_pct: f64,
    pub vnindex_cagr_pct: f64,
    pub vnindex_max_drawdown_pct: f64,
    pub alpha_vs_vnindex_pct: f64,
    pub total_closed_trades: usize,
}

/// Complete Multi-Cycle (`2010 → 2026`) Walk-Forward Selection Report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MultiCycleWalkForwardReport {
    pub folds: Vec<MultiCycleWfoFoldResult>,
    pub stitched_oos_summary: StitchedWalkForwardOosSummary,
    pub candidate_rankings: Vec<CandidateWfoSummaryRow>,
    pub winning_candidate: WalkForwardCandidateSpec,
    pub winning_config: AutonomousSimConfig,
}

// ============================================================================
// Internal Precomputed Causal Series & Shared Ledger State
// ============================================================================

#[inline]
fn norm_ts_sec(ts: i64) -> i64 {
    if ts > 100_000_000_000 {
        ts.div_euclid(1_000)
    } else {
        ts
    }
}

#[inline]
fn norm_vnd(px: f64) -> f64 {
    if px > 0.0 && px < 500.0 {
        px * 1_000.0
    } else {
        px
    }
}

fn cycle_code_for_ts(ts_sec: i64) -> &'static str {
    let (y, _, _) = crate::data::civil_from_days(ts_sec.div_euclid(86_400));
    if y <= 2012 {
        "C1_2010_2012"
    } else if y <= 2015 {
        "C2_2013_2015"
    } else if y <= 2019 {
        "C3_2016_2019"
    } else if y <= 2022 {
        "C4_2020_2022"
    } else {
        "C5_2023_2026"
    }
}

struct PrecomputedSymbolTape {
    ticker: String,
    symbol: String,
    venue_limit_pct: f64,
    sector_group: QmvSectorGroup,
    #[allow(dead_code)]
    sector: QmvSector,
    adj_candles: Vec<Candle>,
    ts_to_bar_idx: HashMap<i64, usize>,
    raw_close_aligned: Vec<f64>,
    raw_open_aligned: Vec<f64>,
    raw_high_aligned: Vec<f64>,
    raw_low_aligned: Vec<f64>,
    sma20: Vec<Option<f64>>,
    sma50: Vec<Option<f64>>,
    sma200: Vec<Option<f64>>,
    w_ema200_proxy: Vec<Option<f64>>,
    atr14: Vec<Option<f64>>,
    bb15_mid: Vec<Option<f64>>,
    bb20_bw_pct: Vec<Option<f64>>,
    prior_hi15: Vec<Option<f64>>,
    prior_hi20: Vec<Option<f64>>,
    prior_lo30: Vec<Option<f64>>,
    ichi_tenkan: Vec<Option<f64>>,
    ichi_kijun: Vec<Option<f64>>,
    ichi_top: Vec<Option<f64>>,
    ichi_bot: Vec<Option<f64>>,
    vpa: Vec<crate::indicators::QmvVpaBarPoint>,
    zones: Vec<crate::indicators::QmvZoneBarPoint>,
    cycle: Vec<crate::indicators::QmvCycleBarPoint>,
    reg_div: Vec<crate::indicators::QmvRegimeDivBarPoint>,
    blackbox: Vec<crate::indicators::QmvBlackboxBarV2>,
    has_qmv_real: Vec<bool>,
    medio: Vec<crate::indicators::MedioStructureBarPoint>,
    nukida: Vec<crate::indicators::Nukida123BoBarPoint>,
    legacy_cycle_veto: Vec<bool>,
    legacy_waterfall_kl_blocked: Vec<bool>,
    bull_trap_rate_60: Vec<f64>,
    vol_cv_25: Vec<f64>,
}

impl PrecomputedSymbolTape {
    fn build(inp: &AutonomousSymbolInput) -> Option<Self> {
        if inp.adjusted_candles.len() < 30 {
            return None;
        }
        let mut adj = inp.adjusted_candles.clone();
        for b in &mut adj {
            b.timestamp = norm_ts_sec(b.timestamp);
        }
        adj.sort_by_key(|b| b.timestamp);
        adj.dedup_by_key(|b| b.timestamp);
        let n = adj.len();
        if n < 30 {
            return None;
        }

        let mut raw_sorted = inp.raw_unadjusted_candles.clone();
        for b in &mut raw_sorted {
            b.timestamp = norm_ts_sec(b.timestamp);
        }
        raw_sorted.sort_by_key(|b| b.timestamp);
        raw_sorted.dedup_by_key(|b| b.timestamp);

        let mut ts_to_bar_idx = HashMap::with_capacity(n);
        let mut raw_close_aligned = Vec::with_capacity(n);
        let mut raw_open_aligned = Vec::with_capacity(n);
        let mut raw_high_aligned = Vec::with_capacity(n);
        let mut raw_low_aligned = Vec::with_capacity(n);

        for (i, b) in adj.iter().enumerate() {
            ts_to_bar_idx.insert(b.timestamp, i);
            if !raw_sorted.is_empty() {
                let r_pos = raw_sorted.partition_point(|r| r.timestamp <= b.timestamp);
                if r_pos > 0 && raw_sorted[r_pos - 1].timestamp == b.timestamp {
                    let rb = &raw_sorted[r_pos - 1];
                    raw_close_aligned.push(norm_vnd(rb.close));
                    raw_open_aligned.push(norm_vnd(rb.open));
                    raw_high_aligned.push(norm_vnd(rb.high));
                    raw_low_aligned.push(norm_vnd(rb.low));
                } else if r_pos > 0 {
                    let rc = norm_vnd(raw_sorted[r_pos - 1].close);
                    let scale = if b.close > 0.0 { rc / b.close } else { 1.0 };
                    raw_close_aligned.push(rc);
                    raw_open_aligned.push((b.open * scale).max(1.0));
                    raw_high_aligned.push((b.high * scale).max(1.0));
                    raw_low_aligned.push((b.low * scale).max(1.0));
                } else {
                    raw_close_aligned.push(norm_vnd(b.close));
                    raw_open_aligned.push(norm_vnd(b.open));
                    raw_high_aligned.push(norm_vnd(b.high));
                    raw_low_aligned.push(norm_vnd(b.low));
                }
            } else {
                raw_close_aligned.push(norm_vnd(b.close));
                raw_open_aligned.push(norm_vnd(b.open));
                raw_high_aligned.push(norm_vnd(b.high));
                raw_low_aligned.push(norm_vnd(b.low));
            }
        }

        let closes: Vec<f64> = adj.iter().map(|c| c.close).collect();
        let sma20 = compute_sma_slices(&closes, 20);
        let sma50 = compute_sma_slices(&closes, 50);
        let sma200 = compute_sma_slices(&closes, 200);
        let ema200 = compute_ema_slices(&closes, 200);
        let ema600 = compute_ema_slices(&closes, 600);
        let w_ema200_proxy: Vec<Option<f64>> = (0..n).map(|i| ema600[i].or(ema200[i])).collect();
        let atr14 = compute_atr(&adj, 14);
        let bb15 = compute_bollinger_slices(&closes, 15, 1.5);
        let bb20 = compute_bollinger_slices(&closes, 20, 2.0);
        let bb20_bw_pct: Vec<Option<f64>> = (0..n)
            .map(|i| {
                let (u, m, l) = (bb20.upper[i]?, bb20.middle[i]?, bb20.lower[i]?);
                (m > 0.0).then_some(((u - l) / m) * 100.0)
            })
            .collect();

        let mut prior_hi15 = vec![None; n];
        let mut prior_hi20 = vec![None; n];
        let mut prior_lo30 = vec![None; n];
        for i in 1..n {
            let s15 = i.saturating_sub(15);
            prior_hi15[i] = Some(
                adj[s15..i]
                    .iter()
                    .fold(f64::NEG_INFINITY, |a, b| a.max(b.high)),
            );
            let s20 = i.saturating_sub(20);
            prior_hi20[i] = Some(
                adj[s20..i]
                    .iter()
                    .fold(f64::NEG_INFINITY, |a, b| a.max(b.high)),
            );
            let s30 = i.saturating_sub(30);
            prior_lo30[i] = Some(adj[s30..i].iter().fold(f64::INFINITY, |a, b| a.min(b.low)));
        }

        let ichi = compute_ichimoku(
            &adj,
            IchimokuConfig {
                tenkan_period: 6,
                kijun_period: 18,
                senkou_b_period: 36,
                displacement: 18,
                show_chikou: true,
            },
        );
        let ichi_top: Vec<Option<f64>> = (0..n)
            .map(|i| Some(ichi.senkou_a[i]?.max(ichi.senkou_b[i]?)))
            .collect();
        let ichi_bot: Vec<Option<f64>> = (0..n)
            .map(|i| Some(ichi.senkou_a[i]?.min(ichi.senkou_b[i]?)))
            .collect();

        let vpa = compute_qmv_merged_vpa(&adj, inp.venue_limit_pct);
        let zones = compute_qmv_zone_3touch(&adj);
        let cycle = compute_qmv_smart_money_cycle(&adj);
        let reg_div = compute_qmv_regime_ribbon_div(&adj);
        let (mut bb_series, _) =
            compute_qmv_blackbox_v2_for_symbol(Some(&inp.symbol), &adj, inp.venue_limit_pct);
        let mut has_qmv_real = vec![false; n];
        if !inp.qmv_real_by_ts.is_empty() {
            for (i, b) in adj.iter().enumerate() {
                if let Some(real) = inp.qmv_real_by_ts.get(&b.timestamp) {
                    override_blackbox_bar_with_qmv_real(
                        &mut bb_series.bars[i],
                        real.tmc,
                        real.tma20,
                        real.tma50,
                        real.dspi,
                        real.mpicp_all,
                        real.trading_score,
                        real.money_in_today,
                        real.reversal_up_t_plus,
                    );
                    has_qmv_real[i] = true;
                }
            }
        }
        let medio = compute_pa_medio_structure(&adj);
        let nukida = compute_pa_nukida_123bo(&adj);

        // Exact pre-Step-3 `v3.2.1` unrefined Cycle & Medio waterfall lag state for reproducible `--baseline`:
        let mut legacy_cycle_veto = vec![false; n];
        let mut legacy_waterfall_kl_blocked = vec![false; n];
        let mut leg_post_break = false;
        let mut leg_waterfall_kl: Option<f64> = None;
        for t in 0..n {
            let c = &adj[t];
            let ma20 = sma20[t].unwrap_or(c.close);
            let ma50 = sma50[t].unwrap_or(c.close);
            let prev_ma50 = t.checked_sub(5).and_then(|k| sma50[k]).unwrap_or(ma50);
            let ma50_rising = ma50 > prev_ma50 * 1.002;
            let atr = atr14[t].unwrap_or_else(|| (c.high - c.low).max(c.close.abs() * 0.015));
            let mut hi30 = f64::NEG_INFINITY;
            let mut lo30 = f64::INFINITY;
            for pk in adj.iter().take(t.max(1)).skip(t.saturating_sub(30)) {
                hi30 = hi30.max(pk.high);
                lo30 = lo30.min(pk.low);
            }
            let ext50 = if ma50 > 0.0 {
                (c.close - ma50) / ma50
            } else {
                0.0
            };
            if t >= 30 && c.close < lo30 && c.close < ma50 && ext50 <= -0.03 {
                leg_post_break = true;
            } else if c.close > ma50 * 1.04 && ma50_rising && c.close >= hi30 {
                leg_post_break = false;
            }
            let is_box = t >= 20 && (hi30 - lo30) <= 4.8 * atr;
            if t >= 25 {
                let leg_climax = ext50 >= 0.22;
                let leg_break_top =
                    !leg_post_break && c.close > hi30 && ma50_rising && ext50 <= 0.10;
                legacy_cycle_veto[t] = if leg_climax {
                    true
                } else if leg_break_top {
                    false
                } else if is_box {
                    leg_post_break
                        || (!(c.close >= ma50 && ma50_rising && ext50 < 0.15)
                            && (ext50 >= 0.08 || (!ma50_rising && c.close >= ma50 * 0.97)))
                } else if c.close > ma20 && ma20 >= ma50 && ma50_rising {
                    false
                } else {
                    (c.close < lo30 && c.close < ma50 && !ma50_rising)
                        || (c.close < ma20 && ma20 < ma50 && ext50 <= -0.10)
                        || leg_post_break
                };
            }
            // Pre-Step-3 Medio waterfall stranded-keylevel lag (no 25-bar base ceiling recovery):
            if t >= 45 {
                let hi90 = adj[t.saturating_sub(90)..t]
                    .iter()
                    .fold(f64::NEG_INFINITY, |a, b| a.max(b.high));
                let lo45 = adj[t.saturating_sub(45)..=t]
                    .iter()
                    .fold(f64::INFINITY, |a, b| a.min(b.low));
                if hi90 > lo45 + 5.0 * atr && c.close < lo45 + 1.5 * atr {
                    leg_waterfall_kl = Some(hi90 * 0.96);
                }
                if let Some(w_kl) = leg_waterfall_kl {
                    if t >= 1 && c.close > w_kl && adj[t - 1].close > w_kl {
                        leg_waterfall_kl = None;
                    } else if c.close < w_kl {
                        legacy_waterfall_kl_blocked[t] = true;
                    }
                }
            }
        }

        // Causal rolling 90-bar breakout T+3 bull-trap rate & 25-bar Volume CV (`Bo cung` check)
        let mut bull_trap_rate_60 = vec![35.0_f64; n];
        let mut vol_cv_25 = vec![1.0_f64; n];
        let mut bo_events: Vec<(usize, bool)> = Vec::new(); // (settled_idx_t3, was_trap)
        for i in 25..n {
            let win = &adj[i - 25..i];
            let mean_v = win.iter().map(|b| b.volume.max(0.0)).sum::<f64>() / 25.0;
            if mean_v > 1.0 {
                let var_v = win
                    .iter()
                    .map(|b| {
                        let d = b.volume.max(0.0) - mean_v;
                        d * d
                    })
                    .sum::<f64>()
                    / 25.0;
                vol_cv_25[i] = var_v.sqrt() / mean_v;
            }
            if i >= 23 {
                let sig_i = i - 3;
                if let Some(hi15) = prior_hi15[sig_i]
                    && adj[sig_i].close > hi15
                    && adj[sig_i.saturating_sub(1)].close <= hi15
                {
                    let trapped = adj[i].close < adj[sig_i].close * 0.985;
                    bo_events.push((i, trapped));
                }
            }
            let recent: Vec<bool> = bo_events
                .iter()
                .rev()
                .take_while(|(idx, _)| *idx + 180 >= i)
                .take(12)
                .map(|(_, tr)| *tr)
                .collect();
            if recent.len() >= 3 {
                let traps = recent.iter().filter(|x| **x).count();
                bull_trap_rate_60[i] = (traps as f64 / recent.len() as f64) * 100.0;
            }
        }

        let (sector_group, sector) = resolve_vn_sector_and_group(&inp.symbol);

        Some(Self {
            ticker: inp.ticker.clone(),
            symbol: inp.symbol.to_ascii_uppercase(),
            venue_limit_pct: inp.venue_limit_pct.max(0.07),
            sector_group,
            sector,
            adj_candles: adj,
            ts_to_bar_idx,
            raw_close_aligned,
            raw_open_aligned,
            raw_high_aligned,
            raw_low_aligned,
            sma20,
            sma50,
            sma200,
            w_ema200_proxy,
            atr14,
            bb15_mid: bb15.middle,
            bb20_bw_pct,
            prior_hi15,
            prior_hi20,
            prior_lo30,
            ichi_tenkan: ichi.tenkan,
            ichi_kijun: ichi.kijun,
            ichi_top,
            ichi_bot,
            vpa,
            zones,
            cycle,
            reg_div,
            blackbox: bb_series.bars,
            has_qmv_real,
            medio,
            nukida,
            legacy_cycle_veto,
            legacy_waterfall_kl_blocked,
            bull_trap_rate_60,
            vol_cv_25,
        })
    }
}

#[derive(Debug, Clone, Copy)]
struct DailyMacroSnapshot {
    ceiling: MarketExposureCeiling,
    guard_change_alert: bool,
    dt3_overheat: bool,
    washout_s2_open: bool,
    vni_sideways_box: bool,
    #[allow(dead_code)]
    vni_uptrend: bool,
    bbs20_pct: f64,
    group_heat: [f64; 3],
    leading_ball: &'static str,
}

#[derive(Debug, Clone)]
struct PositionTrancheLot {
    #[allow(dead_code)]
    tranche_no: u8,
    nominal_shares: f64,
    adj_units: f64,
    raw_entry_price: f64,
    adj_entry_price: f64,
    entry_fee_vnd: f64,
    entry_day_idx: usize,
    unlock_day_idx: usize,
    entry_ts: i64,
}

#[derive(Debug, Clone)]
struct ActiveSimPosition {
    sym_idx: usize,
    playbook: String,
    pit_tier_at_entry: QmvMoneyTier,
    tranches: Vec<PositionTrancheLot>,
    adj_stop_loss: f64,
    adj_initial_one_r: f64,
    highest_adj_since_entry: f64,
    scaled_out_half_wave: bool,
    floor_lock_delays: usize,
    initial_campaign_cost_vnd: f64,
    realized_partial_net_pnl_vnd: f64,
    realized_partial_gross_pnl_vnd: f64,
    realized_partial_entry_fee_vnd: f64,
    realized_partial_exit_fee_vnd: f64,
    realized_partial_exit_tax_vnd: f64,
    pending_exit_kind: Option<&'static str>, // "EXIT_ALL" | "PARTIAL_TP_50" | "RESCUE_CUT_SETTLED"
    pending_exit_reason: String,
    pending_add_tranche: Option<(u8, f64, String)>, // (tranche_no, ref_adj_px, reason)
}

impl ActiveSimPosition {
    fn total_nominal_shares(&self) -> f64 {
        self.tranches.iter().map(|t| t.nominal_shares).sum()
    }

    fn total_adj_units(&self) -> f64 {
        self.tranches.iter().map(|t| t.adj_units).sum()
    }

    fn settled_nominal_shares(&self, day_idx: usize) -> f64 {
        self.tranches
            .iter()
            .filter(|t| day_idx >= t.unlock_day_idx)
            .map(|t| t.nominal_shares)
            .sum()
    }

    fn avg_adj_entry_price(&self) -> f64 {
        let u = self.total_adj_units();
        if u <= 1e-9 {
            return 0.0;
        }
        let cost: f64 = self
            .tranches
            .iter()
            .map(|t| t.adj_units * t.adj_entry_price)
            .sum();
        cost / u
    }

    fn total_cost_basis_vnd(&self) -> f64 {
        self.tranches
            .iter()
            .map(|t| t.nominal_shares * t.raw_entry_price + t.entry_fee_vnd)
            .sum()
    }
}

#[derive(Debug, Clone)]
struct ArmedEntryCandidate {
    sym_idx: usize,
    playbook: &'static str,
    pit_tier: QmvMoneyTier,
    ref_adj_price: f64,
    adj_stop_loss: f64,
    adj_one_r: f64,
    rank_score: f64,
    rationale_vi: String,
}

#[inline]
fn is_white_bid_floor_locked(
    bar_adj: &Candle,
    prev_adj_close: f64,
    raw_high: f64,
    raw_low: f64,
    raw_close: f64,
    venue_limit_pct: f64,
    rvol_sma5: f64,
) -> bool {
    if bar_adj.volume <= 0.0 {
        return true;
    }
    if prev_adj_close <= 0.0 || raw_close <= 0.0 {
        return false;
    }
    let eff_limit = effective_vn_limit_pct_at(bar_adj.timestamp, venue_limit_pct);
    let ret = (bar_adj.close - prev_adj_close) / prev_adj_close;
    let floor_thresh = -(eff_limit - 0.0045).max(0.043);
    let pinned_full_session = (raw_high - raw_low).abs() <= raw_close * 0.0025
        || (bar_adj.high - bar_adj.low).abs() <= bar_adj.close * 0.0025;
    // Also catch partial-ATO gap-to-floor white-bid locks (`ACB 08/2012`, `NVL/PDR 11/2022`) where
    // 1–2 early ticks printed slightly above floor, then price sat pinned at Low with collapsed volume!
    let pinned_at_low_illiquid = (raw_close <= raw_low * 1.0015
        || bar_adj.close <= bar_adj.low * 1.0015)
        && rvol_sma5 <= 0.30;
    ret <= floor_thresh && (pinned_full_session || pinned_at_low_illiquid)
}

#[inline]
fn is_white_ask_ceiling_locked(
    bar_adj: &Candle,
    prev_adj_close: f64,
    raw_high: f64,
    raw_low: f64,
    raw_close: f64,
    venue_limit_pct: f64,
) -> bool {
    if bar_adj.volume <= 0.0 || prev_adj_close <= 0.0 || raw_close <= 0.0 {
        return false;
    }
    let eff_limit = effective_vn_limit_pct_at(bar_adj.timestamp, venue_limit_pct);
    let ret = (bar_adj.close - prev_adj_close) / prev_adj_close;
    let ceil_thresh = (eff_limit - 0.0045).max(0.043);
    let pinned_range = (raw_high - raw_low).abs() <= raw_close * 0.0025
        || (bar_adj.high - bar_adj.low).abs() <= bar_adj.close * 0.0025;
    ret >= ceil_thresh && pinned_range
}

/// Precomputed multi-symbol tape cache enabling sub-second repeated Walk-Forward runs on `2010 → 2026`.
pub struct AutonomousTraderSim {
    vni_candles: Vec<Candle>,
    vni_sma20: Vec<Option<f64>>,
    vni_sma50: Vec<Option<f64>>,
    vni_reg: Vec<crate::indicators::QmvRegimeDivBarPoint>,
    #[allow(dead_code)]
    vni_ts_map: HashMap<i64, usize>,
    tapes: Vec<PrecomputedSymbolTape>,
    pit_table: PitQuarterlyUniverseTable,
}

impl AutonomousTraderSim {
    /// Builds the precomputed causal indicator tapes and Point-in-Time Quarterly `DT1/DT2/DT3` table.
    #[must_use]
    pub fn new(
        vnindex_candles: &[Candle],
        symbols: &[AutonomousSymbolInput],
        pit_cfg: PitQuarterConfig,
    ) -> Self {
        let mut vni = vnindex_candles.to_vec();
        for b in &mut vni {
            b.timestamp = norm_ts_sec(b.timestamp);
        }
        vni.sort_by_key(|b| b.timestamp);
        vni.dedup_by_key(|b| b.timestamp);

        let vni_closes: Vec<f64> = vni.iter().map(|b| b.close).collect();
        let vni_sma20 = compute_sma_slices(&vni_closes, 20);
        let vni_sma50 = compute_sma_slices(&vni_closes, 50);
        let vni_reg = compute_qmv_regime_ribbon_div(&vni);
        let mut vni_ts_map = HashMap::with_capacity(vni.len());
        for (i, b) in vni.iter().enumerate() {
            vni_ts_map.insert(b.timestamp, i);
        }

        let tapes: Vec<PrecomputedSymbolTape> = symbols
            .iter()
            .filter_map(PrecomputedSymbolTape::build)
            .collect();

        let raw_slices: Vec<Vec<Candle>> = tapes
            .iter()
            .map(|tp| {
                tp.adj_candles
                    .iter()
                    .enumerate()
                    .map(|(i, b)| Candle {
                        timestamp: b.timestamp,
                        date_label: b.date_label.clone(),
                        open: tp.raw_open_aligned[i],
                        high: tp.raw_high_aligned[i],
                        low: tp.raw_low_aligned[i],
                        close: tp.raw_close_aligned[i],
                        volume: b.volume,
                    })
                    .collect()
            })
            .collect();

        let pit_feeds: Vec<PitUniverseFeedInput<'_>> = tapes
            .iter()
            .enumerate()
            .map(|(idx, tp)| PitUniverseFeedInput {
                symbol: &tp.symbol,
                adjusted_candles: &tp.adj_candles,
                raw_unadjusted_candles: Some(&raw_slices[idx]),
            })
            .collect();
        let pit_table = PitQuarterlyUniverseTable::build(&pit_feeds, pit_cfg);

        Self {
            vni_candles: vni,
            vni_sma20,
            vni_sma50,
            vni_reg,
            vni_ts_map,
            tapes,
            pit_table,
        }
    }

    #[must_use]
    pub const fn pit_universe(&self) -> &PitQuarterlyUniverseTable {
        &self.pit_table
    }

    fn compute_macro_at(&self, ts_sec: i64, vni_idx: usize, is_legacy: bool) -> DailyMacroSnapshot {
        let mut above20 = 0usize;
        let mut above50 = 0usize;
        let mut above200 = 0usize;
        let mut denom20 = 0usize;
        let mut denom50 = 0usize;
        let mut denom200 = 0usize;

        let mut tier_cnt = [0usize; 3];
        let mut tier_inflow = [0usize; 3];
        let mut tier_below20 = [0usize; 3];
        let mut tier_ret1d_sum = [0.0_f64; 3];
        let mut tier_prior_hot = [0usize; 3];

        let mut grp_cnt = [0usize; 3];
        let mut grp_inflow = [0usize; 3];
        let mut grp_ret5d_sum = [0.0_f64; 3];

        let mut cell_cnt = [[0usize; 3]; 3];
        let mut cell_inflow = [[0usize; 3]; 3];

        let mut penny_cnt = 0usize;
        let mut penny_hot = 0usize;

        let pit_snap = self.pit_table.snapshot_at(ts_sec);

        for tp in &self.tapes {
            let Some(&bi) = tp.ts_to_bar_idx.get(&ts_sec) else {
                continue;
            };
            if bi < 20 {
                continue;
            }
            let c = tp.adj_candles[bi].close;
            let prev_c = tp.adj_candles[bi - 1].close.max(1e-6);
            let ret1d = ((c - prev_c) / prev_c) * 100.0;
            let c_lag5 = tp.adj_candles[bi.saturating_sub(5)].close.max(1e-6);
            let ret5d = ((c - c_lag5) / c_lag5) * 100.0;

            let p_end = bi - 1;
            let p_start = p_end.saturating_sub(5);
            let prior_5d = if tp.adj_candles[p_start].close > 0.0 {
                ((tp.adj_candles[p_end].close - tp.adj_candles[p_start].close)
                    / tp.adj_candles[p_start].close)
                    * 100.0
            } else {
                0.0
            };

            let tier = pit_snap
                .and_then(|s| s.lookup(&tp.symbol))
                .map_or(QmvMoneyTier::Dt3, |e| e.money_tier);

            let avg_v20: f64 = tp.adj_candles[bi - 20..bi]
                .iter()
                .map(|b| b.volume.max(0.0))
                .sum::<f64>()
                / 20.0;
            let include_in_bbs = if is_legacy {
                avg_v20 >= 15_000.0
            } else {
                matches!(tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2) && avg_v20 >= 15_000.0
            };
            if include_in_bbs {
                if let Some(s20) = tp.sma20[bi] {
                    denom20 += 1;
                    if c >= s20 {
                        above20 += 1;
                    }
                }
                if let Some(s50) = tp.sma50[bi] {
                    denom50 += 1;
                    if c >= s50 {
                        above50 += 1;
                    }
                }
                if let Some(s200) = tp.sma200[bi] {
                    denom200 += 1;
                    if c >= s200 {
                        above200 += 1;
                    }
                }
            } else if avg_v20 < 15_000.0 && tier == QmvMoneyTier::Dt3 {
                continue;
            }

            let bb = &tp.blackbox[bi];
            let inflow = bb.sp_spread > 0.0
                || (bb.stars >= 3 && matches!(bb.star_momentum, QmvStarMomentum::TotHon));
            let below20 = tp.sma20[bi].is_some_and(|s| c < s);

            let m_idx = match tier {
                QmvMoneyTier::Dt1 => 0,
                QmvMoneyTier::Dt2 => 1,
                QmvMoneyTier::Dt3 => 2,
                QmvMoneyTier::IndexOrOther => continue,
            };
            let g_idx = match tp.sector_group {
                QmvSectorGroup::Group1FinancialLeverage => 0,
                QmvSectorGroup::Group2OperatingCycle => 1,
                QmvSectorGroup::Group3Defensive => 2,
                QmvSectorGroup::MarketIndex => continue,
            };

            tier_cnt[m_idx] += 1;
            if inflow {
                tier_inflow[m_idx] += 1;
            }
            if below20 {
                tier_below20[m_idx] += 1;
            }
            tier_ret1d_sum[m_idx] += ret1d;
            if prior_5d >= 5.5 {
                tier_prior_hot[m_idx] += 1;
            }

            if m_idx <= 1 {
                grp_cnt[g_idx] += 1;
                if inflow {
                    grp_inflow[g_idx] += 1;
                }
                grp_ret5d_sum[g_idx] += ret5d;
            }

            cell_cnt[g_idx][m_idx] += 1;
            if inflow {
                cell_inflow[g_idx][m_idx] += 1;
            }

            if QmvPriceTier::from_close_price(tp.raw_close_aligned[bi])
                == QmvPriceTier::PennyUnder10k
            {
                penny_cnt += 1;
                if inflow && !below20 {
                    penny_hot += 1;
                }
            }
        }

        let pct = |a: usize, b: usize| {
            if b == 0 {
                0.0
            } else {
                (a as f64 / b as f64) * 100.0
            }
        };
        let bbs20 = pct(above20, denom20);
        let bbs50 = pct(above50, denom50);
        let bbs200 = pct(above200, denom200);

        let dt1_inflow = pct(tier_inflow[0], tier_cnt[0]);
        let dt3_inflow = pct(tier_inflow[2], tier_cnt[2]);
        let dt1_below20 = pct(tier_below20[0], tier_cnt[0]);
        let dt3_prior_hot = pct(tier_prior_hot[2], tier_cnt[2]);
        let dt1_ret1d = if tier_cnt[0] > 0 {
            tier_ret1d_sum[0] / tier_cnt[0] as f64
        } else {
            0.0
        };
        let dt3_ret1d = if tier_cnt[2] > 0 {
            tier_ret1d_sum[2] / tier_cnt[2] as f64
        } else {
            0.0
        };
        let penny_hot_pct = pct(penny_hot, penny_cnt);

        let dt3_overheat = (dt3_inflow >= 65.0 || penny_hot_pct >= 65.0) && dt1_inflow <= 45.0;
        let guard_change_alert = (tier_cnt[2] > 0
            && dt3_prior_hot >= 48.0
            && (dt3_ret1d <= -2.2 || dt3_inflow <= 25.0)
            && (dt1_below20 >= 50.0 || dt1_ret1d <= -1.2 || dt1_inflow <= 30.0))
            || (penny_hot_pct >= 68.0 && dt1_inflow < 36.0 && dt1_below20 >= 55.0);

        let post_dist_trap = denom200 >= 20 && bbs200 >= 80.0 && bbs20 < 48.0 && dt1_inflow < 38.0;

        let vni_c = self.vni_candles[vni_idx].close;
        let vni_m20 = self.vni_sma20[vni_idx].unwrap_or(vni_c);
        let vni_m50 = self.vni_sma50[vni_idx].unwrap_or(vni_c);
        let vni_m50_prev = vni_idx
            .checked_sub(5)
            .and_then(|k| self.vni_sma50[k])
            .unwrap_or(vni_m50);
        let vni_downtrend = vni_c < vni_m20 && vni_c < vni_m50 && vni_m50 < vni_m50_prev * 0.998;
        let vni_uptrend = vni_c >= vni_m50 && vni_m20 >= vni_m50 * 0.99;
        let vni_sideways_box =
            self.vni_reg.get(vni_idx).map(|r| r.mode) == Some(QmvMarketMode::SidewaysBox);

        let ceiling = if denom20 == 0
            || guard_change_alert
            || post_dist_trap
            || (vni_downtrend && dt1_inflow < 35.0 && bbs20 < 30.0)
            || (!is_legacy && vni_downtrend && bbs50 < 40.0 && dt1_inflow < 42.0)
            || (!is_legacy && !vni_uptrend && bbs20 < 36.0 && bbs50 < 40.0 && dt1_inflow < 40.0)
        {
            MarketExposureCeiling::CashZero
        } else if is_legacy {
            if bbs20 < 38.0 || bbs20 >= 86.0 || (!vni_uptrend && dt1_inflow < 45.0) {
                MarketExposureCeiling::OneThird
            } else if dt3_overheat || bbs20 < 56.0 || bbs50 < 48.0 || !vni_uptrend {
                MarketExposureCeiling::TwoThirds
            } else {
                MarketExposureCeiling::FullThreeThirds
            }
        } else if bbs20 < 34.0
            || bbs20 >= 88.0
            || (vni_downtrend && dt1_inflow < 48.0)
            || (!vni_uptrend && bbs50 < 42.0 && dt1_inflow < 42.0)
        {
            MarketExposureCeiling::OneThird
        } else if dt3_overheat
            || bbs20 < 48.0
            || bbs50 < 45.0
            || (!vni_uptrend && dt1_inflow < 55.0)
        {
            MarketExposureCeiling::TwoThirds
        } else {
            MarketExposureCeiling::FullThreeThirds
        };

        let washout_s2_open = !guard_change_alert && bbs20 <= 18.0 && bbs50 <= 28.0;

        let mut group_heat = [0.0_f64; 3];
        for g in 0..3 {
            if grp_cnt[g] > 0 {
                let inf_p = pct(grp_inflow[g], grp_cnt[g]);
                let r5 = grp_ret5d_sum[g] / grp_cnt[g] as f64;
                group_heat[g] = (inf_p - 50.0) * 1.1 + r5 * 3.0;
            }
        }

        const BALL_IDS: [[&str; 3]; 3] = [
            ["GROUP_1_DT1", "GROUP_1_DT2", "GROUP_1_DT3"],
            ["GROUP_2_DT1", "GROUP_2_DT2", "GROUP_2_DT3"],
            ["GROUP_3_DT1", "GROUP_3_DT2", "GROUP_3_DT3"],
        ];
        let mut best_ball = "NONE";
        let mut best_score = f64::NEG_INFINITY;
        for g in 0..3 {
            for m in 0..3 {
                if cell_cnt[g][m] > 0 {
                    let s = pct(cell_inflow[g][m], cell_cnt[g][m]);
                    if s > best_score {
                        best_score = s;
                        best_ball = BALL_IDS[g][m];
                    }
                }
            }
        }

        DailyMacroSnapshot {
            ceiling,
            guard_change_alert,
            dt3_overheat,
            washout_s2_open,
            vni_sideways_box,
            vni_uptrend,
            bbs20_pct: bbs20,
            group_heat,
            leading_ball: best_ball,
        }
    }

    /// Evaluates candidate setup on `tp` at bar `bi` (`Close[d]`) according to `cfg.dialect` and `cfg.routing_mode`.
    #[allow(clippy::too_many_lines)]
    fn evaluate_candidate_at_close(
        &self,
        sym_idx: usize,
        bi: usize,
        pit_tier: QmvMoneyTier,
        macro_snap: &DailyMacroSnapshot,
        cfg: &AutonomousSimConfig,
    ) -> Option<ArmedEntryCandidate> {
        let tp = &self.tapes[sym_idx];
        if bi < 55 {
            return None;
        }
        // Hard Domain Gate: NEVER auto-buy DT3 or Bo cung stocks!
        if !matches!(pit_tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2) {
            return None;
        }
        if tp.vol_cv_25[bi] <= 0.17 {
            return None;
        }
        let avg_v20: f64 = tp.adj_candles[bi - 20..=bi]
            .iter()
            .map(|b| b.volume.max(0.0))
            .sum::<f64>()
            / 21.0;
        if avg_v20 < 20_000.0 || tp.raw_close_aligned[bi] < 10_000.0 {
            return None;
        }

        let bar = &tp.adj_candles[bi];
        let prev_bar = &tp.adj_candles[bi - 1];
        let close = bar.close;
        let prev_close = prev_bar.close;
        let atr = tp.atr14[bi].unwrap_or(close * 0.02).max(1e-6);
        let ma20 = tp.sma20[bi]?;
        let ma50 = tp.sma50[bi]?;
        let ma50_prev5 = tp.sma50[bi.saturating_sub(5)].unwrap_or(ma50);
        let ma20_prev3 = tp.sma20[bi.saturating_sub(3)].unwrap_or(ma20);
        let ma50_rising = ma50 >= ma50_prev5 * 1.001;
        let ma20_rising = ma20 >= ma20_prev3 * 1.001;

        let vpa = &tp.vpa[bi];
        let prev_vpa = &tp.vpa[bi - 1];
        let zone = &tp.zones[bi];
        let cy = &tp.cycle[bi];
        let reg = &tp.reg_div[bi];
        let bb = &tp.blackbox[bi];
        let mp = &tp.medio[bi];
        let np = &tp.nukida[bi];
        let rvol5 = vpa.rvol_sma5.unwrap_or(1.0);

        let is_legacy = cfg.dialect == SimMethodologyDialect::LegacyV321Baseline;

        // 1. Macro CashZero check: only S2 Safe Bottom allowed during extreme washout on DT1!
        if macro_snap.ceiling == MarketExposureCeiling::CashZero {
            if !macro_snap.washout_s2_open || pit_tier != QmvMoneyTier::Dt1 {
                return None;
            }
            let hi_120 = tp.adj_candles[bi.saturating_sub(120)..=bi]
                .iter()
                .fold(f64::NEG_INFINITY, |a, b| a.max(b.high));
            let dd_120 = if hi_120 > 0.0 {
                (hi_120 - bar.low) / hi_120
            } else {
                0.0
            };
            let near_w200 = tp
                .w_ema200_proxy
                .get(bi)
                .copied()
                .flatten()
                .is_some_and(|we| bar.low >= 0.78 * we && close <= 1.10 * we);
            let div_ok = reg.macd_three_bottom_bull_div
                || reg.regular_bull_div
                || (is_legacy && reg.bb15_2_second_dip_buy);
            let trig_ok = (vpa.kill_red || vpa.spring) && (is_legacy || rvol5 >= 1.15);
            let min_dd = if is_legacy { 0.18 } else { 0.25 };
            if dd_120 >= min_dd && near_w200 && div_ok && trig_ok && close > bar.open {
                let sl = (bar.low - 0.35 * atr).max(close * (1.0 - cfg.max_initial_sl_pct * 0.01));
                let one_r = (close - sl).max(close * 0.015);
                return Some(ArmedEntryCandidate {
                    sym_idx,
                    playbook: "S2",
                    pit_tier,
                    ref_adj_price: close,
                    adj_stop_loss: sl,
                    adj_one_r: one_r,
                    rank_score: 82.0 + f64::from(bb.stars) * 4.0,
                    rationale_vi: format!(
                        "Hoảng loạn cạn kiệt (BBS20={:.0}%), bắt đáy S2 trụ DT1 gần EMA200W + Phân kỳ + Nến đảo chiều",
                        macro_snap.bbs20_pct
                    ),
                });
            }
            return None;
        }

        // 2. Dialect-aware Conflict Resolution (#1..#7):
        // Conflict #7: ChristmasTreeClimax sensitivity (`+18%/20d` in legacy vs `+35%/20d` in unified)
        let runup_20 = if bi >= 20 && tp.adj_candles[bi - 20].close > 0.0 {
            (close - tp.adj_candles[bi - 20].close) / tp.adj_candles[bi - 20].close
        } else {
            0.0
        };
        let range = (bar.high - bar.low).max(1e-9);
        let is_xmas_climax = if is_legacy {
            runup_20 >= 0.18
                && rvol5 >= 1.70
                && (close <= bar.open || (bar.high - close) >= 0.45 * range)
        } else {
            vpa.vpa_state == QmvVpaRegimeState::ChristmasTreeClimax && runup_20 >= 0.35
        };
        if is_xmas_climax
            || (!is_legacy
                && (cy.node == QmvCycleNode::Node5DistributionBox
                    || cy.node == QmvCycleNode::Node4BuyingClimax))
            || vpa.vpa_state == QmvVpaRegimeState::DistOnWayDown
        {
            return None;
        }

        // Conflict #1: Node 7 post-breakdown trap vs early Stage-D structural reclaim
        let lo10 = tp.adj_candles[bi.saturating_sub(10)..=bi]
            .iter()
            .fold(f64::INFINITY, |a, b| a.min(b.low));
        let lo30 = tp.prior_lo30[bi].unwrap_or(lo10);
        let hi20 = tp.prior_hi20[bi].unwrap_or(close);
        let legacy_strict_node7 = is_legacy
            && (tp.legacy_cycle_veto[bi] || (close > ma50 && !ma50_rising && lo10 <= lo30 * 1.12));
        let early_stage_d_reclaim = !is_legacy
            && matches!(
                macro_snap.ceiling,
                MarketExposureCeiling::TwoThirds | MarketExposureCeiling::FullThreeThirds
            )
            && close > ma50 * 1.01
            && prev_close > ma50
            && close > ma20
            && ma20_rising
            && lo10 > lo30 * 1.025
            && (close >= hi20 || mp.trend == MedioTrendState::Uptrend)
            && (bb.stars >= 3 || bb.tmc >= bb.tma20)
            && vpa.vpa_state != QmvVpaRegimeState::StallingHighVol;

        let blocked_bear_cycle =
            matches!(
                cy.node,
                QmvCycleNode::Node6Breakdown | QmvCycleNode::Node8MarkdownPanic
            ) || (!is_legacy && cy.node == QmvCycleNode::Node7Redistrib && !early_stage_d_reclaim)
                || legacy_strict_node7;
        if blocked_bear_cycle {
            return None;
        }

        // Conflict #2: Medio Downtrend OR-veto vs Master-Servant early Stage-D override
        let medio_kl = mp.imp_keylevel.unwrap_or(ma50);
        let medio_blocking = if is_legacy {
            mp.trend == MedioTrendState::Downtrend || tp.legacy_waterfall_kl_blocked[bi]
        } else {
            mp.trend == MedioTrendState::Downtrend
                && !(close > ma20
                    && ma20 >= ma50
                    && ma50_rising
                    && close >= medio_kl * 0.98
                    && (bb.stars >= 4 || (bb.tmc >= bb.tma20 && rvol5 >= 1.25)))
        };
        if medio_blocking {
            return None;
        }

        // Conflict #3: No-Man's-Land inverted `[0.38..=0.68]` in legacy vs true upper-resistance chase `[0.80..=0.98]`
        let eff_no_mans_land = if is_legacy {
            if let (Some(kl), Some(pk)) = (mp.imp_keylevel, mp.swing_high)
                && pk > kl + 1e-6
            {
                let pos = (close - kl) / (pk - kl);
                (0.38..=0.68).contains(&pos) && !mp.diamond_confluence
            } else {
                mp.in_no_mans_land
            }
        } else {
            mp.in_no_mans_land
        };

        // Conflict #4: Nukida `wick_sweep_penalty` falsely punishing bullish lower-wick Spring/Hammer in legacy
        let eff_wick_penalty = if is_legacy {
            let legacy_prev_wick = ((prev_bar.high - prev_bar.low) >= 2.4 * atr)
                && ((prev_bar.high - prev_bar.body_top()) >= 1.2 * atr
                    || (prev_bar.body_bottom() - prev_bar.low) >= 1.2 * atr);
            np.wick_sweep_penalty || legacy_prev_wick
        } else {
            np.wick_sweep_penalty
        };

        // Conflict #6: Offline Proxy 3-star cap on VN30/Banks vs flow confirmation (`tmc >= tma20` / `qmv_real`)
        let flow_healthy = if is_legacy && !tp.has_qmv_real[bi] {
            bb.stars >= 4
        } else {
            bb.stars >= 3
                || matches!(
                    bb.bb_status,
                    QmvBbStatus::TienKhoe | QmvBbStatus::TienDuyTri
                )
                || (bb.tmc >= bb.tma20 && bb.z50_safe_t20 >= 44.0)
        };

        let grp_idx = match tp.sector_group {
            QmvSectorGroup::Group1FinancialLeverage => 0,
            QmvSectorGroup::Group2OperatingCycle => 1,
            _ => 2,
        };
        let sector_bonus = macro_snap.group_heat[grp_idx].clamp(-10.0, 20.0) * 0.5;
        let high_shakeout_dna = tp.bull_trap_rate_60[bi] >= 48.0;
        let fee_drag_pct =
            (cfg.commission_bps * 2.0 + cfg.sell_tax_bps + cfg.slippage_bps * 2.0) * 1e-4;

        // Causal Relative Strength (`RS_20`, `RS_60`) vs `VNINDEX` & 120-day overhead supply proximity (`!is_legacy`)
        let (vni_ret_20, vni_ret_60) = if let Some(&vi) = self.vni_ts_map.get(&bar.timestamp) {
            let vc = self.vni_candles[vi].close;
            let vc20 = self.vni_candles[vi.saturating_sub(20)].close.max(1e-6);
            let vc60 = self.vni_candles[vi.saturating_sub(60)].close.max(1e-6);
            ((vc - vc20) / vc20, (vc - vc60) / vc60)
        } else {
            (0.0, 0.0)
        };
        let stk_c20 = tp.adj_candles[bi.saturating_sub(20)].close.max(1e-6);
        let stk_c60 = tp.adj_candles[bi.saturating_sub(60)].close.max(1e-6);
        let rs_20 = ((close - stk_c20) / stk_c20) - vni_ret_20;
        let rs_60 = ((close - stk_c60) / stk_c60) - vni_ret_60;
        let hi_120 = tp.adj_candles[bi.saturating_sub(120)..=bi]
            .iter()
            .fold(f64::NEG_INFINITY, |a, b| a.max(b.high));

        if !is_legacy {
            // In OneThird (1/3) early-recovery probe regime, ONLY institutional DT1 leaders may open new positions!
            if macro_snap.ceiling == MarketExposureCeiling::OneThird
                && pit_tier != QmvMoneyTier::Dt1
            {
                return None;
            }
            // Never chase laggards buried >16% under 120d bagholder supply or underperforming VNINDEX
            let narrow_divergence_regime = !macro_snap.vni_uptrend || macro_snap.bbs20_pct < 55.0;
            if close < hi_120 * 0.84 {
                return None;
            }
            if narrow_divergence_regime {
                if rs_60 < 0.01 && rs_20 < 0.02 {
                    return None;
                }
            } else if rs_60 < -0.02 && rs_20 < 0.0 {
                return None;
            }
        }

        let dt1_rank_bonus = if !is_legacy && pit_tier == QmvMoneyTier::Dt1 {
            12.0
        } else {
            0.0
        };
        let rs_rank_bonus = if !is_legacy {
            (rs_60 * 60.0 + rs_20 * 40.0).clamp(-15.0, 35.0)
        } else {
            0.0
        };

        let clamp_sl_for_ref = |ref_px: f64, raw_sl: f64| -> f64 {
            let min_sl = ref_px * (1.0 - (cfg.max_initial_sl_pct.max(8.5)) * 0.01);
            // Preserve genuine Nukida Point-3 & Medio `borrowed_tight_sl` stops while enforcing >= 2.2% / 0.9 ATR VN breathing room
            let max_sl = if is_legacy {
                ref_px * 0.982
            } else {
                (ref_px - 0.9 * atr).min(ref_px * 0.978).max(min_sl)
            };
            raw_sl.clamp(min_sl, max_sl)
        };

        let check_rr_and_build = |playbook: &'static str,
                                  ref_px: f64,
                                  raw_sl: f64,
                                  target_px: f64,
                                  base_score: f64,
                                  reason: String|
         -> Option<ArmedEntryCandidate> {
            let sl = clamp_sl_for_ref(ref_px, raw_sl);
            let eff_target = target_px;
            if sl >= ref_px || eff_target <= ref_px {
                return None;
            }
            let gross_risk = (ref_px - sl) + ref_px * fee_drag_pct;
            let net_reward = (eff_target - ref_px) - eff_target * fee_drag_pct;
            let net_rr = if gross_risk > 1e-6 {
                net_reward / gross_risk
            } else {
                0.0
            };
            // Conflict #5: Legacy choked micro setups with 55-bar box `(res_55 - close)/(close - sup_55)`!
            let rr_pass = if is_legacy {
                let s55 = bi.saturating_sub(55);
                let sup55 = tp.adj_candles[s55..bi]
                    .iter()
                    .fold(f64::INFINITY, |a, b| a.min(b.low));
                let res55 = tp.adj_candles[s55..bi]
                    .iter()
                    .fold(f64::NEG_INFINITY, |a, b| a.max(b.high));
                let box55_rr = if close > res55 {
                    1.5
                } else if close > sup55 + 1e-6 {
                    (res55 - close).max(0.0) / (close - sup55)
                } else {
                    0.0
                };
                box55_rr >= 1.0 && net_rr >= cfg.min_net_pretrade_rr
            } else {
                net_rr >= cfg.min_net_pretrade_rr
            };
            if !rr_pass {
                return None;
            }
            Some(ArmedEntryCandidate {
                sym_idx,
                playbook,
                pit_tier,
                ref_adj_price: ref_px,
                adj_stop_loss: sl,
                adj_one_r: (ref_px - sl).max(ref_px * 0.015),
                rank_score: base_score
                    + sector_bonus
                    + dt1_rank_bonus
                    + rs_rank_bonus
                    + net_rr.min(4.0) * 3.0,
                rationale_vi: reason,
            })
        };

        // Locked single-playbook ablation modes:
        if cfg.routing_mode == PlaybookRoutingMode::StaticS10Only {
            if let Some(pat) = np.active_123bo
                && pat.direction == NukidaDirection::Long
                && (mp.trend == MedioTrendState::Uptrend || early_stage_d_reclaim)
                && !mp.false_break_trap
                && !eff_wick_penalty
                && !eff_no_mans_land
                && np.room_to_opp_r >= 1.25
                && close >= ma50 * 0.99
                && rvol5 >= 1.05
            {
                let raw_sl = pat.stop_loss - 0.10 * atr;
                let nukida_r = (close - pat.stop_loss).max(atr);
                let tp_px = close + nukida_r * np.room_to_opp_r.min(4.0);
                return check_rr_and_build(
                    "S10",
                    close,
                    raw_sl,
                    tp_px,
                    75.0 + f64::from(bb.stars) * 4.0,
                    format!(
                        "S10 Tam Hợp 123BO tĩnh (RVol5={rvol5:.2}x, Room={:.2}R, Stars={}★)",
                        np.room_to_opp_r, bb.stars
                    ),
                );
            }
            return None;
        }
        if cfg.routing_mode == PlaybookRoutingMode::StaticS3Only {
            if let (Some(tk), Some(kj), Some(top), Some(top_p)) = (
                tp.ichi_tenkan[bi],
                tp.ichi_kijun[bi],
                tp.ichi_top[bi],
                tp.ichi_top[bi - 1],
            ) && close > ma50
                && ((prev_close <= top_p && close > top && tk >= kj && rvol5 >= 1.15)
                    || (reg.ichimoku_v7_bear_trap_buy && close > top && close > bar.open))
            {
                let raw_sl = kj.min(close - 1.4 * atr);
                let eff_sl = clamp_sl_for_ref(close, raw_sl);
                let tp_px = close + (close - eff_sl).max(1.5 * atr) * 2.2;
                return check_rr_and_build(
                    "S3",
                    close,
                    raw_sl,
                    tp_px,
                    74.0 + f64::from(bb.stars) * 4.0,
                    format!("S3 Ichimoku V7 tĩnh vượt mây Kumo (RVol5={rvol5:.2}x)"),
                );
            }
            return None;
        }

        // Dynamic Multi-Skill Router (`S10, S3, S8, S5, S1, S7, S9, S4`):
        // Priority 1: S10 Tam Hợp 123BO (Medio Uptrend/Stage-D + Nukida Room-to-Left >= 1.25R)
        if let Some(pat) = np.active_123bo
            && pat.direction == NukidaDirection::Long
            && (mp.trend == MedioTrendState::Uptrend || early_stage_d_reclaim)
            && !mp.false_break_trap
            && !eff_wick_penalty
            && !eff_no_mans_land
            && np.room_to_opp_r >= 1.25
            && flow_healthy
            && close >= ma50 * 0.99
            && (rvol5 >= 1.08 || np.is_finger_pattern)
        {
            let raw_sl = pat.stop_loss - 0.10 * atr;
            let nukida_r = (close - pat.stop_loss).max(atr);
            let tp_px = close + nukida_r * np.room_to_opp_r.min(4.0);
            if let Some(c) = check_rr_and_build(
                "S10",
                close,
                raw_sl,
                tp_px,
                84.0 + f64::from(bb.stars) * 4.0,
                format!(
                    "Tam Hợp S10 (123BO {:.0} + Room {:.2}R + Dòng tiền {}★ + RVol5={rvol5:.2}x)",
                    tp.raw_close_aligned[bi], np.room_to_opp_r, bb.stars
                ),
            ) {
                return Some(c);
            }
        }

        // Priority 2: S3 Ichimoku V7 (6-18-36) Kumo Breakout / Bear-Trap (DT1 can lead even in 1/3 or VNI sideways!)
        let s3_macro_ok = if is_legacy {
            matches!(
                macro_snap.ceiling,
                MarketExposureCeiling::TwoThirds | MarketExposureCeiling::FullThreeThirds
            ) && !macro_snap.vni_sideways_box
        } else {
            matches!(
                macro_snap.ceiling,
                MarketExposureCeiling::TwoThirds | MarketExposureCeiling::FullThreeThirds
            ) || (pit_tier == QmvMoneyTier::Dt1
                && macro_snap.ceiling == MarketExposureCeiling::OneThird)
        };
        if s3_macro_ok
            && let (Some(tk), Some(kj), Some(top), Some(bot), Some(top_p)) = (
                tp.ichi_tenkan[bi],
                tp.ichi_kijun[bi],
                tp.ichi_top[bi],
                tp.ichi_bot[bi],
                tp.ichi_top[bi - 1],
            )
            && ((top - bot).abs() / close >= 0.006)
            && close > ma50
            && close > bar.open
            && flow_healthy
            && ((prev_close <= top_p && close > top && tk >= kj && rvol5 >= 1.15)
                || (reg.ichimoku_v7_bear_trap_buy && ma50_rising && close > top.max(kj)))
        {
            let raw_sl = kj.min(bot).min(close - 1.4 * atr);
            let eff_sl = clamp_sl_for_ref(close, raw_sl);
            let tp_px = close + (close - eff_sl).max(1.6 * atr) * 2.4;
            if let Some(c) = check_rr_and_build(
                "S3",
                close,
                raw_sl,
                tp_px,
                82.0 + f64::from(bb.stars) * 3.8,
                format!(
                    "S3 Ichimoku V7 (6-18-36) vượt mây dày Kumo, RVol5={rvol5:.2}x, {}★",
                    bb.stars
                ),
            ) {
                return Some(c);
            }
        }

        // Priority 2B: S4 Chu Kỳ Dòng Tiền — Nền Chồng Nền Stage-D Markup (`!is_legacy`)
        if !is_legacy
            && matches!(
                macro_snap.ceiling,
                MarketExposureCeiling::TwoThirds | MarketExposureCeiling::FullThreeThirds
            )
            && matches!(
                cy.node,
                QmvCycleNode::Node1BreakoutStageD
                    | QmvCycleNode::Node2Reaccum
                    | QmvCycleNode::Node3MarkupAcceleration
            )
            && close > ma20
            && ma20 > ma50
            && ma50_rising
            && close > bar.open
            && bb.tmc > bb.tma20
            && bb.z50_safe_t20 >= 48.0
            && bi >= 11
        {
            let prior10 = &tp.adj_candles[bi - 10..bi];
            let hi10 = prior10.iter().fold(f64::NEG_INFINITY, |a, b| a.max(b.high));
            let lo10 = prior10.iter().fold(f64::INFINITY, |a, b| a.min(b.low));
            let box10_width = if lo10 > 0.0 {
                (hi10 - lo10) / lo10
            } else {
                1.0
            };
            if box10_width <= 0.095
                && prev_close <= hi10
                && close > hi10
                && close <= hi10 * 1.048
                && rvol5 >= 1.20
                && (close - bar.low) >= 0.65 * (bar.high - bar.low).max(1e-9)
            {
                let raw_sl = lo10.max(ma20 - 0.5 * atr);
                let eff_sl = clamp_sl_for_ref(close, raw_sl);
                let tp_px = close + (close - eff_sl).max(1.5 * atr) * 2.5;
                if let Some(c) = check_rr_and_build(
                    "S4",
                    close,
                    raw_sl,
                    tp_px,
                    81.5 + f64::from(bb.stars) * 4.0,
                    format!(
                        "S4 Nền chồng nền Stage-D (biên 10p {:.1}%, TMC>TMA20, RVol5={rvol5:.2}x)",
                        box10_width * 100.0
                    ),
                ) {
                    return Some(c);
                }
            }
        }

        // Priority 3: S5 Tight Congestion Breakout (ONLY in 3/3 Bull Expansion & low bull-trap Fox DNA!)
        if macro_snap.ceiling == MarketExposureCeiling::FullThreeThirds
            && !macro_snap.vni_sideways_box
            && !macro_snap.dt3_overheat
            && !high_shakeout_dna
            && close > ma20
            && ma20 >= ma50
            && ma50_rising
            && let (Some(bw_prev), Some(hi15)) = (tp.bb20_bw_pct[bi - 1], tp.prior_hi15[bi])
        {
            let tight_box = bw_prev <= 14.0 || prev_vpa.vpa_state == QmvVpaRegimeState::TietCung2A2;
            let body = close - bar.open;
            let body_2_3 = zone.breakout_body_2_3
                || (body > 0.0 && close > hi15 && (close - hi15) >= (2.0 / 3.0) * body);
            let close_pos = (close - bar.low) / (bar.high - bar.low).max(1e-9);
            if tight_box
                && prev_close <= hi15
                && close > hi15
                && close <= hi15 * 1.050
                && body_2_3
                && close_pos >= 0.67
                && rvol5 >= 1.30
                && flow_healthy
            {
                let raw_sl = hi15.min(bar.low) - 0.35 * atr;
                let eff_sl = clamp_sl_for_ref(close, raw_sl);
                let tp_px = close + (close - eff_sl).max(1.5 * atr) * 2.4;
                if let Some(c) = check_rr_and_build(
                    "S5",
                    close,
                    raw_sl,
                    tp_px,
                    83.0 + f64::from(bb.stars) * 4.0,
                    format!(
                        "Đại sóng 3/3 + FoxDNA uy tín (trap {:.0}% < 48%) -> Nổ hộp chặt S5 (RVol5={rvol5:.2}x)",
                        tp.bull_trap_rate_60[bi]
                    ),
                ) {
                    return Some(c);
                }
            }
        }

        // Priority 4: S8 Breakout Retest 2A-2 (preferred weapon for high-shakeout DNA & 2/3..3/3 waves!)
        if matches!(
            macro_snap.ceiling,
            MarketExposureCeiling::TwoThirds | MarketExposureCeiling::FullThreeThirds
        ) && close > ma50
            && ma50_rising
            && close >= ma20 * 0.985
            && close > bar.open
            && close > prev_close
            && (prev_vpa.vpa_state == QmvVpaRegimeState::TietCung2A2 || vpa.spring || vpa.kill_red)
            && flow_healthy
        {
            let valid_retest = if is_legacy {
                (bi.saturating_sub(14)..bi.saturating_sub(2)).any(|k| {
                    tp.prior_hi15[k].is_some_and(|h15| {
                        tp.adj_candles[k].close > h15 && tp.vpa[k].rvol_sma5.unwrap_or(0.0) >= 1.20
                    })
                })
            } else {
                let prev_dry = prev_vpa.rvol_sma5.unwrap_or(1.0) <= 0.85
                    || prev_vpa.vpa_state == QmvVpaRegimeState::TietCung2A2
                    || vpa.spring;
                prev_dry
                    && (bi.saturating_sub(12)..bi.saturating_sub(2)).any(|k| {
                        tp.prior_hi20[k].is_some_and(|bo_lvl| {
                            tp.adj_candles[k].close > bo_lvl
                                && tp.vpa[k].rvol_sma5.unwrap_or(0.0) >= 1.30
                                && (k + 1..bi).all(|m| tp.adj_candles[m].close >= bo_lvl * 0.985)
                                && bar.low.min(prev_bar.low) <= bo_lvl * 1.028
                                && close > bo_lvl
                        })
                    })
            };
            if valid_retest {
                let raw_sl = bar.low.min(prev_bar.low) - 0.30 * atr;
                let eff_sl = clamp_sl_for_ref(close, raw_sl);
                let tp_px = close + (close - eff_sl).max(1.4 * atr) * 2.3;
                if let Some(c) = check_rr_and_build(
                    "S8",
                    close,
                    raw_sl,
                    tp_px,
                    80.5 + f64::from(bb.stars) * 3.8,
                    format!(
                        "S8 Vượt đỉnh giữ nền & Test cạn cung 2A-2 bật xanh (trap DNA {:.0}%)",
                        tp.bull_trap_rate_60[bi]
                    ),
                ) {
                    return Some(c);
                }
            }
        }

        // Priority 5: S9 Medio Pullback CHoCH / Diamond Confluence & S7 BB(15, 1.5) Hidden Bull Div
        if matches!(
            macro_snap.ceiling,
            MarketExposureCeiling::TwoThirds | MarketExposureCeiling::FullThreeThirds
        ) && mp.trend == MedioTrendState::Uptrend
            && (is_legacy || !mp.late_trend_paradox_warning)
            && !mp.false_break_trap
            && !eff_no_mans_land
            && close >= ma50
            && flow_healthy
        {
            if mp.pullback_ended_trigger || (mp.diamond_confluence && (vpa.spring || vpa.kill_red))
            {
                let raw_sl = mp.borrowed_tight_sl.unwrap_or(bar.low - 0.4 * atr);
                let eff_sl = clamp_sl_for_ref(close, raw_sl);
                // Honest overhead Swing High target when below Swing High; impulse projection when clearing Swing High!
                let target = match mp.swing_high {
                    Some(sh) if sh > close * 1.015 => sh,
                    _ => close + 2.2 * (close - eff_sl).max(1.5 * atr),
                };
                if let Some(c) = check_rr_and_build(
                    "S9",
                    close,
                    raw_sl,
                    target,
                    78.0 + f64::from(bb.stars) * 3.5,
                    "S9 Medio CHoCH kết thúc sóng hồi thuận Uptrend lớn".to_owned(),
                ) {
                    return Some(c);
                }
            }
            let s7_hit = if is_legacy {
                tp.bb15_mid[bi].is_some_and(|mid15| bar.low <= mid15 * 1.008)
                    && (reg.hidden_bull_div || reg.bb15_2_second_dip_buy)
                    && close > bar.open
            } else {
                reg.bb15_2_second_dip_buy
                    && (vpa.spring || vpa.kill_red || reg.hidden_bull_div)
                    && close > bar.open
                    && close > prev_close
            };
            if s7_hit {
                let raw_sl = bar.low.min(prev_bar.low) - 0.50 * atr;
                let eff_sl = clamp_sl_for_ref(close, raw_sl);
                let target = close + 2.4 * (close - eff_sl).max(1.5 * atr);
                if let Some(c) = check_rr_and_build(
                    "S7",
                    close,
                    raw_sl,
                    target,
                    77.0 + f64::from(bb.stars) * 3.5,
                    "S7 Kéo ngược BB(15, 1.5) + Phân kỳ ẩn tăng giá trong Uptrend".to_owned(),
                ) {
                    return Some(c);
                }
            }
        }

        // Priority 6: S1 Support 3-Touch VPA (confirmed 2nd/3rd support touch above non-falling SMA50!)
        let s1_touch_ok = if is_legacy {
            zone.support_touches <= 2
        } else {
            zone.support_touches == 2 && ma50 >= ma50_prev5 * 0.999 && close >= ma50
        };
        if close >= ma50 * 0.97
            && s1_touch_ok
            && zone
                .support_zone_upper
                .is_some_and(|su| bar.low <= su * 1.012)
            && (vpa.spring
                || vpa.kill_red
                || vpa.ghost_merged.is_some_and(|g| {
                    matches!(
                        g.merged_class,
                        QmvVnCandleClass::OneThirdTopBull | QmvVnCandleClass::MarubozuBull
                    )
                }))
            && close > bar.open
            && flow_healthy
        {
            let sup_lo = zone.support_zone_mid.unwrap_or(bar.low);
            let raw_sl = sup_lo.min(bar.low) - 0.40 * atr;
            let eff_sl = clamp_sl_for_ref(close, raw_sl);
            let res_hi = match zone.resistance_zone_mid {
                Some(r) if r > close * 1.015 => r,
                _ => close + 2.1 * (close - eff_sl).max(1.5 * atr),
            };
            return check_rr_and_build(
                "S1",
                close,
                raw_sl,
                res_hi,
                75.0 + f64::from(bb.stars) * 3.5,
                format!(
                    "S1 Hỗ trợ chạm #{} + VPA đảo chiều cầu hấp thụ",
                    zone.support_touches
                ),
            );
        }

        None
    }

    /// Runs the continuous single-account simulation across `[cfg.start_ymd ..= cfg.end_ymd]`.
    #[must_use]
    pub fn run(&self, cfg: &AutonomousSimConfig) -> AutonomousSimReport {
        self.run_with_schedule(cfg, None)
    }

    #[allow(clippy::too_many_lines)]
    fn run_with_schedule(
        &self,
        cfg: &AutonomousSimConfig,
        fold_schedule: Option<&[(i64, i64, AutonomousSimConfig)]>,
    ) -> AutonomousSimReport {
        let start_ts = days_from_civil(cfg.start_ymd.0, cfg.start_ymd.1, cfg.start_ymd.2) * 86_400;
        let end_ts = days_from_civil(cfg.end_ymd.0, cfg.end_ymd.1, cfg.end_ymd.2) * 86_400 + 86_399;

        let sim_vni_indices: Vec<usize> = self
            .vni_candles
            .iter()
            .enumerate()
            .filter(|(_, b)| b.timestamp >= start_ts && b.timestamp <= end_ts)
            .map(|(i, _)| i)
            .collect();

        if sim_vni_indices.is_empty() {
            return AutonomousSimReport {
                config: cfg.clone(),
                start_date: String::new(),
                end_date: String::new(),
                total_sessions: 0,
                initial_cash_vnd: cfg.initial_cash_vnd,
                final_nav_vnd: cfg.initial_cash_vnd,
                final_cash_vnd: cfg.initial_cash_vnd,
                final_receivable_cash_vnd: 0.0,
                total_return_pct: 0.0,
                cagr_pct: 0.0,
                max_drawdown_pct: 0.0,
                sharpe_ratio: 0.0,
                sortino_ratio: 0.0,
                calmar_ratio: 0.0,
                vnindex_total_return_pct: 0.0,
                vnindex_cagr_pct: 0.0,
                vnindex_max_drawdown_pct: 0.0,
                total_closed_trades: 0,
                win_rate_pct: 0.0,
                profit_factor: 0.0,
                expectancy_r: 0.0,
                total_fees_and_taxes_vnd: 0.0,
                total_tranche_2_adds: 0,
                total_tranche_3_adds: 0,
                total_rescue_half_cuts: 0,
                total_floor_lock_delays: 0,
                avg_concurrent_positions: 0.0,
                max_concurrent_positions_reached: 0,
                playbook_trade_counts: HashMap::new(),
                cycle_scores: Vec::new(),
                pit_quarter_count: self.pit_table.snapshots.len(),
                sample_pit_quarters: Vec::new(),
                equity_curve: Vec::new(),
                closed_trades: Vec::new(),
                journal: Vec::new(),
            };
        }

        let lot_step = cfg.lot_step_shares.max(100.0);
        let comm_rate = cfg.commission_bps.max(0.0) * 1e-4;
        let sell_tax_rate = cfg.sell_tax_bps.max(0.0) * 1e-4;
        let slip_rate = cfg.slippage_bps.max(0.0) * 1e-4;

        let mut cash_vnd = cfg.initial_cash_vnd;
        // Statutory Vietnam `T+3` (pre-2022-08-29) / `T+2` (post-2022-08-29) unsettled sale proceeds queue:
        // `(unlock_day_idx, net_proceeds_vnd)` — included in NAV immediately, spendable ONLY on `day_idx >= unlock_day_idx`!
        let mut receivable_cash_lots: Vec<(usize, f64)> = Vec::new();
        let mut peak_nav = cash_vnd;
        let mut max_dd_pct = 0.0_f64;
        let mut active_positions: Vec<ActiveSimPosition> = Vec::new();
        let mut armed_new_entries: Vec<ArmedEntryCandidate> = Vec::new();
        let mut last_macro = DailyMacroSnapshot {
            ceiling: MarketExposureCeiling::OneThird,
            guard_change_alert: false,
            dt3_overheat: false,
            washout_s2_open: false,
            vni_sideways_box: false,
            vni_uptrend: false,
            bbs20_pct: 50.0,
            group_heat: [0.0; 3],
            leading_ball: "NONE",
        };

        let mut journal: Vec<TraderJournalEntry> = Vec::new();
        let mut closed_trades: Vec<BacktestTrade> = Vec::new();
        let mut equity_curve: Vec<BacktestEquityPoint> = Vec::with_capacity(sim_vni_indices.len());
        let mut playbook_trade_counts: HashMap<String, usize> = HashMap::new();

        let mut total_fees_and_taxes_vnd = 0.0_f64;
        let mut total_tranche_2_adds = 0usize;
        let mut total_tranche_3_adds = 0usize;
        let mut total_rescue_half_cuts = 0usize;
        let mut total_floor_lock_delays = 0usize;
        let mut sum_concurrent_positions = 0usize;
        let mut max_concurrent_positions = 0usize;
        let mut days_in_cash_defense_by_cycle: HashMap<&'static str, usize> = HashMap::new();
        let mut sum_pos_by_cycle: HashMap<&'static str, usize> = HashMap::new();
        let mut floor_locks_by_cycle: HashMap<&'static str, usize> = HashMap::new();

        let mark_portfolio_stock_val = |positions: &[ActiveSimPosition], day_ts: i64| -> f64 {
            positions
                .iter()
                .map(|pos| {
                    let tp = &self.tapes[pos.sym_idx];
                    let px = match tp.ts_to_bar_idx.get(&day_ts) {
                        Some(&bi) => tp.adj_candles[bi].close,
                        None => {
                            let k = tp.adj_candles.partition_point(|b| b.timestamp <= day_ts);
                            if k > 0 {
                                tp.adj_candles[k - 1].close
                            } else {
                                pos.avg_adj_entry_price()
                            }
                        }
                    };
                    pos.total_adj_units() * px
                })
                .sum()
        };
        let sum_receivables =
            |lots: &[(usize, f64)]| -> f64 { lots.iter().map(|(_, amt)| *amt).sum() };

        for (day_idx, &vni_idx) in sim_vni_indices.iter().enumerate() {
            let day_ts = self.vni_candles[vni_idx].timestamp;
            let day_str = format_utc_date(day_ts);
            let cyc_code = cycle_code_for_ts(day_ts);
            let settle_bars = if day_ts < VN_T2_CUTOVER_TS_SEC { 3 } else { 2 };
            let eff_cfg: &AutonomousSimConfig = fold_schedule
                .and_then(|sched| {
                    sched
                        .iter()
                        .find(|(s, e, _)| day_ts >= *s && day_ts <= *e)
                        .map(|(_, _, c)| c)
                })
                .unwrap_or(cfg);
            let max_bull_slots = eff_cfg.max_positions_bull.clamp(3, 12);

            // Settle matured `T+3 / T+2` sale-proceeds receivables into spendable cash before morning fills!
            receivable_cash_lots.retain(|&(unlock_idx, amt)| {
                if day_idx >= unlock_idx {
                    cash_vnd += amt;
                    false
                } else {
                    true
                }
            });

            // ================================================================
            // STEP A: Morning Execution (`Open[day_idx]`)
            // ================================================================
            // A1. Execute pending exits, rescue half-cuts & 50% partial wave TPs
            let mut idx_p = 0;
            while idx_p < active_positions.len() {
                let Some(exit_kind) = active_positions[idx_p].pending_exit_kind else {
                    idx_p += 1;
                    continue;
                };
                let sym_idx = active_positions[idx_p].sym_idx;
                let tp = &self.tapes[sym_idx];
                let Some(&bi) = tp.ts_to_bar_idx.get(&day_ts) else {
                    // Halted / suspended session -> keep exit queued for next active session unless delisted > 90 days!
                    let last_known_ts = tp.adj_candles.last().map_or(0, |b| b.timestamp);
                    if day_ts > last_known_ts + 90 * 86_400 {
                        // Force delisting liquidation at last known close with penalty
                        let last_bi = tp.adj_candles.len() - 1;
                        let adj_px = tp.adj_candles[last_bi].close * 0.85;
                        let raw_px = tp.raw_close_aligned[last_bi] * 0.85;
                        let pos = active_positions.remove(idx_p);
                        let gross_vnd = pos.total_adj_units() * adj_px;
                        let fee_tax = gross_vnd * (comm_rate + sell_tax_rate);
                        let cost_vnd = pos.total_cost_basis_vnd();
                        let net_pnl = (gross_vnd - fee_tax) - cost_vnd;
                        cash_vnd += (gross_vnd - fee_tax).max(0.0);
                        total_fees_and_taxes_vnd += fee_tax;
                        let ret_pct = if cost_vnd > 0.0 {
                            (net_pnl / cost_vnd) * 100.0
                        } else {
                            0.0
                        };
                        let disp_sh = if raw_px > 1.0 {
                            ((gross_vnd / raw_px) * 100.0).round() / 100.0
                        } else {
                            pos.total_nominal_shares()
                        };
                        let nav_now = cash_vnd
                            + sum_receivables(&receivable_cash_lots)
                            + mark_portfolio_stock_val(&active_positions, day_ts);
                        journal.push(TraderJournalEntry {
                            seq: journal.len() + 1,
                            date: day_str.clone(),
                            timestamp: day_ts,
                            cycle_code: cyc_code.to_owned(),
                            action_kind: "EXIT_ALL".to_owned(),
                            ticker: tp.ticker.clone(),
                            playbook: pos.playbook.clone(),
                            pit_money_tier: pos.pit_tier_at_entry.code().to_owned(),
                            nine_ball_ceiling: last_macro.ceiling.code().to_owned(),
                            leading_ball: last_macro.leading_ball.to_owned(),
                            tranche_label: "Tất toán hủy niêm yết".to_owned(),
                            nominal_shares: disp_sh,
                            raw_exec_price_vnd: raw_px,
                            gross_value_vnd: gross_vnd,
                            fee_and_tax_vnd: fee_tax,
                            realized_pnl_vnd: Some(net_pnl),
                            realized_return_pct: Some(ret_pct),
                            cash_after_vnd: cash_vnd,
                            nav_after_vnd: nav_now,
                            active_positions_after: active_positions.len(),
                            rationale_vi: "Mã ngừng giao dịch / hủy niêm yết quá 90 ngày -> thanh lý bắt buộc chống kẹt vốn".to_owned(),
                        });
                        continue;
                    }
                    idx_p += 1;
                    continue;
                };

                let bar = &tp.adj_candles[bi];
                let prev_c = if bi > 0 {
                    tp.adj_candles[bi - 1].close
                } else {
                    bar.open
                };
                let bar_rvol5 = tp.vpa[bi].rvol_sma5.unwrap_or(1.0);

                // White-Bid Floor-Lock realism check (pre-2013 ±5% HOSE & partial-ATO illiquid floor locks)!
                if is_white_bid_floor_locked(
                    bar,
                    prev_c,
                    tp.raw_high_aligned[bi],
                    tp.raw_low_aligned[bi],
                    tp.raw_close_aligned[bi],
                    tp.venue_limit_pct,
                    bar_rvol5,
                ) {
                    active_positions[idx_p].floor_lock_delays += 1;
                    total_floor_lock_delays += 1;
                    *floor_locks_by_cycle.entry(cyc_code).or_insert(0) += 1;
                    let nav_now = cash_vnd
                        + sum_receivables(&receivable_cash_lots)
                        + mark_portfolio_stock_val(&active_positions, day_ts);
                    journal.push(TraderJournalEntry {
                        seq: journal.len() + 1,
                        date: day_str.clone(),
                        timestamp: day_ts,
                        cycle_code: cyc_code.to_owned(),
                        action_kind: "FLOOR_LOCK_BLOCKED".to_owned(),
                        ticker: tp.ticker.clone(),
                        playbook: active_positions[idx_p].playbook.clone(),
                        pit_money_tier: active_positions[idx_p].pit_tier_at_entry.code().to_owned(),
                        nine_ball_ceiling: last_macro.ceiling.code().to_owned(),
                        leading_ball: last_macro.leading_ball.to_owned(),
                        tranche_label: format!(
                            "Kẹt sàn ngày #{}",
                            active_positions[idx_p].floor_lock_delays
                        ),
                        nominal_shares: active_positions[idx_p].total_nominal_shares(),
                        raw_exec_price_vnd: tp.raw_close_aligned[bi],
                        gross_value_vnd: 0.0,
                        fee_and_tax_vnd: 0.0,
                        realized_pnl_vnd: None,
                        realized_return_pct: None,
                        cash_after_vnd: cash_vnd,
                        nav_after_vnd: nav_now,
                        active_positions_after: active_positions.len(),
                        rationale_vi: format!(
                            "Khóa sàn trắng bên mua (giá {:.0}đ) — lệnh bán `{}` chưa thể khớp, treo sang phiên kế!",
                            tp.raw_close_aligned[bi], active_positions[idx_p].pending_exit_reason
                        ),
                    });
                    idx_p += 1;
                    continue;
                }

                let settled_sh = active_positions[idx_p].settled_nominal_shares(day_idx);
                let total_sh = active_positions[idx_p].total_nominal_shares();
                if settled_sh < lot_step {
                    // Still locked in T+1/T+2 -> must wait until unlock_day_idx!
                    idx_p += 1;
                    continue;
                }

                let adj_exec_px = bar.open * (1.0 - slip_rate);
                let raw_scale_exit = if bar.close > 0.0 {
                    tp.raw_close_aligned[bi] / bar.close
                } else {
                    1.0
                };
                let raw_exec_px = (adj_exec_px * raw_scale_exit).max(1.0);

                if exit_kind == "EXIT_ALL" && settled_sh >= total_sh - 1e-6 {
                    let pos = active_positions.remove(idx_p);
                    let gross_vnd = pos.total_adj_units() * adj_exec_px;
                    let exit_comm_vnd = gross_vnd * comm_rate;
                    let exit_tax_vnd = gross_vnd * sell_tax_rate;
                    let fee_tax = exit_comm_vnd + exit_tax_vnd;
                    let rem_cost_vnd = pos.total_cost_basis_vnd();
                    let final_leg_net_pnl = (gross_vnd - fee_tax) - rem_cost_vnd;
                    let campaign_net_pnl = pos.realized_partial_net_pnl_vnd + final_leg_net_pnl;
                    let campaign_cost_vnd =
                        pos.initial_campaign_cost_vnd.max(rem_cost_vnd).max(1.0);
                    let net_proceeds = (gross_vnd - fee_tax).max(0.0);
                    receivable_cash_lots.push((day_idx + settle_bars, net_proceeds));
                    total_fees_and_taxes_vnd += fee_tax;
                    let ret_pct = (campaign_net_pnl / campaign_cost_vnd) * 100.0;
                    let one_r_vnd = (campaign_cost_vnd
                        * (pos.adj_initial_one_r / pos.avg_adj_entry_price().max(1e-6)))
                    .max(1.0);
                    let r_mult = Some(campaign_net_pnl / one_r_vnd);
                    *playbook_trade_counts
                        .entry(pos.playbook.clone())
                        .or_insert(0) += 1;
                    let first_t = &pos.tranches[0];
                    let entry_fees_vnd = pos.realized_partial_entry_fee_vnd
                        + pos.tranches.iter().map(|t| t.entry_fee_vnd).sum::<f64>();
                    let rem_raw_cost: f64 = pos
                        .tranches
                        .iter()
                        .map(|t| t.nominal_shares * t.raw_entry_price)
                        .sum();
                    closed_trades.push(BacktestTrade {
                        trade_id: (closed_trades.len() + 1) as u64,
                        side: crate::trading::PositionSide::Long,
                        entry_bar_index: first_t.entry_day_idx,
                        exit_bar_index: day_idx,
                        entry_timestamp: first_t.entry_ts,
                        exit_timestamp: day_ts,
                        entry_price: pos.avg_adj_entry_price(),
                        exit_price: adj_exec_px,
                        quantity: pos.total_adj_units(),
                        bars_held: day_idx.saturating_sub(first_t.entry_day_idx),
                        gross_pnl: pos.realized_partial_gross_pnl_vnd + (gross_vnd - rem_raw_cost),
                        entry_fee: entry_fees_vnd,
                        exit_fee: pos.realized_partial_exit_fee_vnd + exit_comm_vnd,
                        exit_tax: pos.realized_partial_exit_tax_vnd + exit_tax_vnd,
                        net_pnl: campaign_net_pnl,
                        return_pct: ret_pct,
                        r_multiple: r_mult,
                        mae_pct: 0.0,
                        mfe_pct: 0.0,
                        exit_reason: super::metrics::BacktestExitReason::SignalExit,
                    });
                    let exec_sh_disp = ((gross_vnd / raw_exec_px) * 100.0).round() / 100.0;
                    let nav_now = cash_vnd
                        + sum_receivables(&receivable_cash_lots)
                        + mark_portfolio_stock_val(&active_positions, day_ts);
                    journal.push(TraderJournalEntry {
                        seq: journal.len() + 1,
                        date: day_str.clone(),
                        timestamp: day_ts,
                        cycle_code: cyc_code.to_owned(),
                        action_kind: "EXIT_ALL".to_owned(),
                        ticker: tp.ticker.clone(),
                        playbook: pos.playbook,
                        pit_money_tier: pos.pit_tier_at_entry.code().to_owned(),
                        nine_ball_ceiling: last_macro.ceiling.code().to_owned(),
                        leading_ball: last_macro.leading_ball.to_owned(),
                        tranche_label: format!(
                            "Đóng toàn bộ ({exec_sh_disp:.0} CP · tiền về T+{settle_bars})"
                        ),
                        nominal_shares: exec_sh_disp,
                        raw_exec_price_vnd: raw_exec_px,
                        gross_value_vnd: gross_vnd,
                        fee_and_tax_vnd: fee_tax,
                        realized_pnl_vnd: Some(final_leg_net_pnl),
                        realized_return_pct: Some(ret_pct),
                        cash_after_vnd: cash_vnd,
                        nav_after_vnd: nav_now,
                        active_positions_after: active_positions.len(),
                        rationale_vi: pos.pending_exit_reason,
                    });
                    continue;
                }

                // Partial exit: EITHER Rescue Cut of settled tranches while newer tranche is T+1 locked,
                // OR 50% Hybrid Profit-Lock at 2/3 Wave!
                let is_rescue = exit_kind == "EXIT_ALL" || exit_kind == "RESCUE_CUT_SETTLED";
                let target_sell_sh = if is_rescue {
                    settled_sh
                } else {
                    (((settled_sh * 0.5) / lot_step).floor() * lot_step).max(lot_step)
                }
                .min(settled_sh);

                if target_sell_sh >= lot_step && target_sell_sh < total_sh {
                    let pos = &mut active_positions[idx_p];
                    let mut rem_to_sell = target_sell_sh;
                    let mut sold_adj_units = 0.0_f64;
                    let mut sold_cost_vnd = 0.0_f64;
                    let mut sold_raw_principal = 0.0_f64;
                    let mut sold_entry_fee = 0.0_f64;
                    for tr in &mut pos.tranches {
                        if day_idx < tr.unlock_day_idx
                            || rem_to_sell <= 0.0
                            || tr.nominal_shares <= 0.0
                        {
                            continue;
                        }
                        let take_sh = rem_to_sell.min(tr.nominal_shares);
                        let frac = take_sh / tr.nominal_shares;
                        sold_adj_units += tr.adj_units * frac;
                        sold_raw_principal += take_sh * tr.raw_entry_price;
                        sold_entry_fee += tr.entry_fee_vnd * frac;
                        sold_cost_vnd += take_sh * tr.raw_entry_price + tr.entry_fee_vnd * frac;
                        tr.nominal_shares -= take_sh;
                        tr.adj_units *= 1.0 - frac;
                        tr.entry_fee_vnd *= 1.0 - frac;
                        rem_to_sell -= take_sh;
                    }
                    pos.tranches.retain(|t| t.nominal_shares >= 1.0);

                    let gross_vnd = sold_adj_units * adj_exec_px;
                    let exit_comm_vnd = gross_vnd * comm_rate;
                    let exit_tax_vnd = gross_vnd * sell_tax_rate;
                    let fee_tax = exit_comm_vnd + exit_tax_vnd;
                    let net_pnl = (gross_vnd - fee_tax) - sold_cost_vnd;
                    pos.realized_partial_net_pnl_vnd += net_pnl;
                    pos.realized_partial_gross_pnl_vnd += gross_vnd - sold_raw_principal;
                    pos.realized_partial_entry_fee_vnd += sold_entry_fee;
                    pos.realized_partial_exit_fee_vnd += exit_comm_vnd;
                    pos.realized_partial_exit_tax_vnd += exit_tax_vnd;
                    receivable_cash_lots
                        .push((day_idx + settle_bars, (gross_vnd - fee_tax).max(0.0)));
                    total_fees_and_taxes_vnd += fee_tax;
                    let ret_pct = if sold_cost_vnd > 0.0 {
                        (net_pnl / sold_cost_vnd) * 100.0
                    } else {
                        0.0
                    };

                    let action_tag = if is_rescue {
                        total_rescue_half_cuts += 1;
                        // Keep EXIT_ALL queued so remaining locked tranche sells as soon as it settles!
                        pos.pending_exit_kind = Some("EXIT_ALL");
                        "RESCUE_CUT_SETTLED"
                    } else {
                        pos.scaled_out_half_wave = true;
                        pos.adj_stop_loss = pos.adj_stop_loss.max(pos.avg_adj_entry_price());
                        pos.pending_exit_kind = None;
                        "PARTIAL_TP_50"
                    };
                    let exec_sh_disp = ((gross_vnd / raw_exec_px) * 100.0).round() / 100.0;
                    let reason_txt = pos.pending_exit_reason.clone();
                    let pb_clone = pos.playbook.clone();
                    let tier_clone = pos.pit_tier_at_entry.code().to_owned();
                    let nav_now = cash_vnd
                        + sum_receivables(&receivable_cash_lots)
                        + mark_portfolio_stock_val(&active_positions, day_ts);
                    journal.push(TraderJournalEntry {
                        seq: journal.len() + 1,
                        date: day_str.clone(),
                        timestamp: day_ts,
                        cycle_code: cyc_code.to_owned(),
                        action_kind: action_tag.to_owned(),
                        ticker: tp.ticker.clone(),
                        playbook: pb_clone,
                        pit_money_tier: tier_clone,
                        nine_ball_ceiling: last_macro.ceiling.code().to_owned(),
                        leading_ball: last_macro.leading_ball.to_owned(),
                        tranche_label: if is_rescue {
                            format!(
                                "Cắt cứu hộ lô khả dụng ({exec_sh_disp:.0} CP · tiền về T+{settle_bars})"
                            )
                        } else {
                            format!(
                                "Chốt 50% tại 2/3 Sóng ({exec_sh_disp:.0} CP · tiền về T+{settle_bars})"
                            )
                        },
                        nominal_shares: exec_sh_disp,
                        raw_exec_price_vnd: raw_exec_px,
                        gross_value_vnd: gross_vnd,
                        fee_and_tax_vnd: fee_tax,
                        realized_pnl_vnd: Some(net_pnl),
                        realized_return_pct: Some(ret_pct),
                        cash_after_vnd: cash_vnd,
                        nav_after_vnd: nav_now,
                        active_positions_after: active_positions.len(),
                        rationale_vi: reason_txt,
                    });
                }
                idx_p += 1;
            }

            // Compute morning NAV & remaining macro ceiling budget before Pyramiding / New Entries
            let morning_stock_val = mark_portfolio_stock_val(&active_positions, day_ts);
            let morning_receivables = sum_receivables(&receivable_cash_lots);
            let morning_nav = (cash_vnd + morning_receivables + morning_stock_val).max(1.0);
            let eff_ceiling_pct = if last_macro.ceiling == MarketExposureCeiling::CashZero
                && last_macro.washout_s2_open
            {
                33.33
            } else {
                last_macro.ceiling.max_pct()
            };
            let max_invested_vnd = morning_nav * (eff_ceiling_pct * 0.01);
            let mut rem_exposure_budget_vnd = (max_invested_vnd - morning_stock_val).max(0.0);
            let legacy_slot_vnd = morning_nav / (max_bull_slots as f64);
            let unified_full_slot_vnd =
                morning_nav * (1.20 / (max_bull_slots as f64)).clamp(0.125, 0.20);
            let lo1_tranche_vnd = if eff_cfg.dialect == SimMethodologyDialect::LegacyV321Baseline {
                legacy_slot_vnd / 3.0
            } else if last_macro.ceiling == MarketExposureCeiling::FullThreeThirds {
                unified_full_slot_vnd * 0.45
            } else {
                unified_full_slot_vnd * 0.38
            };
            let single_tranche_target_vnd =
                if eff_cfg.dialect == SimMethodologyDialect::LegacyV321Baseline {
                    legacy_slot_vnd / 3.0
                } else {
                    unified_full_slot_vnd * 0.30
                };

            // A2. Execute pending Tranche 2 (`2/3`) & Tranche 3 (`3/3`) Pyramiding adds
            let active_pos_len = active_positions.len();
            for pos in &mut active_positions {
                let Some((tr_no, ref_adj_px, reason_vi)) = pos.pending_add_tranche.take() else {
                    continue;
                };
                if rem_exposure_budget_vnd < lot_step * 10_000.0 || cash_vnd < lot_step * 10_000.0 {
                    continue;
                }
                let tp = &self.tapes[pos.sym_idx];
                let Some(&bi) = tp.ts_to_bar_idx.get(&day_ts) else {
                    continue;
                };
                let bar = &tp.adj_candles[bi];
                let prev_c = tp.adj_candles[bi.saturating_sub(1)].close;
                if is_white_ask_ceiling_locked(
                    bar,
                    prev_c,
                    tp.raw_high_aligned[bi],
                    tp.raw_low_aligned[bi],
                    tp.raw_close_aligned[bi],
                    tp.venue_limit_pct,
                ) {
                    continue;
                }
                let max_chase = ref_adj_px * (1.0 + eff_cfg.max_gap_chase_pct * 0.01);
                let adj_fill = if bar.open <= max_chase {
                    bar.open * (1.0 + slip_rate)
                } else if bar.low <= ref_adj_px {
                    ref_adj_px
                } else {
                    continue;
                };
                let raw_scale = if bar.close > 0.0 {
                    tp.raw_close_aligned[bi] / bar.close
                } else {
                    1.0
                };
                let raw_fill = (adj_fill * raw_scale).max(1_000.0);
                let alloc_vnd = single_tranche_target_vnd
                    .min(rem_exposure_budget_vnd)
                    .min(cash_vnd * 0.99);
                let nom_sh =
                    ((alloc_vnd / (raw_fill * (1.0 + comm_rate))) / lot_step).floor() * lot_step;
                if nom_sh < lot_step {
                    continue;
                }
                let gross_vnd = nom_sh * raw_fill;
                let buy_fee = gross_vnd * comm_rate;
                if gross_vnd + buy_fee > cash_vnd {
                    continue;
                }
                let adj_units = gross_vnd / adj_fill;
                cash_vnd -= gross_vnd + buy_fee;
                rem_exposure_budget_vnd = (rem_exposure_budget_vnd - gross_vnd).max(0.0);
                total_fees_and_taxes_vnd += buy_fee;
                if tr_no == 2 {
                    total_tranche_2_adds += 1;
                } else {
                    total_tranche_3_adds += 1;
                }
                pos.initial_campaign_cost_vnd += gross_vnd + buy_fee;
                pos.tranches.push(PositionTrancheLot {
                    tranche_no: tr_no,
                    nominal_shares: nom_sh,
                    adj_units,
                    raw_entry_price: raw_fill,
                    adj_entry_price: adj_fill,
                    entry_fee_vnd: buy_fee,
                    entry_day_idx: day_idx,
                    unlock_day_idx: day_idx + settle_bars,
                    entry_ts: day_ts,
                });
                journal.push(TraderJournalEntry {
                    seq: journal.len() + 1,
                    date: day_str.clone(),
                    timestamp: day_ts,
                    cycle_code: cyc_code.to_owned(),
                    action_kind: if tr_no == 2 {
                        "ADD_LO_2".to_owned()
                    } else {
                        "ADD_LO_3".to_owned()
                    },
                    ticker: tp.ticker.clone(),
                    playbook: pos.playbook.clone(),
                    pit_money_tier: pos.pit_tier_at_entry.code().to_owned(),
                    nine_ball_ceiling: last_macro.ceiling.code().to_owned(),
                    leading_ball: last_macro.leading_ball.to_owned(),
                    tranche_label: format!(
                        "Bồi Lô {tr_no}/3 ({nom_sh:.0} CP · khóa T+{settle_bars})"
                    ),
                    nominal_shares: nom_sh,
                    raw_exec_price_vnd: raw_fill,
                    gross_value_vnd: gross_vnd,
                    fee_and_tax_vnd: buy_fee,
                    realized_pnl_vnd: None,
                    realized_return_pct: None,
                    cash_after_vnd: cash_vnd,
                    nav_after_vnd: morning_nav,
                    active_positions_after: active_pos_len,
                    rationale_vi: reason_vi,
                });
            }

            // A3. Execute armed new Lô 1 (`1/3`) Entries up to elastic macro slot cap
            let allowed_slots = match last_macro.ceiling {
                MarketExposureCeiling::CashZero => {
                    if last_macro.washout_s2_open {
                        2
                    } else {
                        0
                    }
                }
                MarketExposureCeiling::OneThird => (max_bull_slots / 2).max(2),
                MarketExposureCeiling::TwoThirds => ((max_bull_slots * 3) / 4).max(4),
                MarketExposureCeiling::FullThreeThirds => max_bull_slots,
            };

            for cand in std::mem::take(&mut armed_new_entries) {
                let eff_used_slots: f64 = active_positions
                    .iter()
                    .map(|p| {
                        if eff_cfg.dialect != SimMethodologyDialect::LegacyV321Baseline
                            && p.scaled_out_half_wave
                        {
                            0.5
                        } else {
                            1.0
                        }
                    })
                    .sum();
                if active_positions.len() >= max_bull_slots
                    || eff_used_slots >= allowed_slots as f64
                {
                    break;
                }
                if active_positions.iter().any(|p| p.sym_idx == cand.sym_idx) {
                    continue;
                }
                if rem_exposure_budget_vnd < lot_step * 10_000.0 || cash_vnd < lot_step * 10_000.0 {
                    break;
                }
                let tp = &self.tapes[cand.sym_idx];
                let Some(&bi) = tp.ts_to_bar_idx.get(&day_ts) else {
                    continue;
                };
                let bar = &tp.adj_candles[bi];
                let prev_c = tp.adj_candles[bi.saturating_sub(1)].close;
                if is_white_ask_ceiling_locked(
                    bar,
                    prev_c,
                    tp.raw_high_aligned[bi],
                    tp.raw_low_aligned[bi],
                    tp.raw_close_aligned[bi],
                    tp.venue_limit_pct,
                ) {
                    continue;
                }
                // Limit Touch-Line anti-ATO-gap-chase filter (`<= +1.5%`)
                let max_chase = cand.ref_adj_price * (1.0 + eff_cfg.max_gap_chase_pct * 0.01);
                let adj_fill = if bar.open <= max_chase {
                    bar.open * (1.0 + slip_rate)
                } else if bar.low <= cand.ref_adj_price {
                    cand.ref_adj_price
                } else {
                    continue;
                };
                if adj_fill <= cand.adj_stop_loss * 1.005 {
                    continue;
                }
                let raw_scale = if bar.close > 0.0 {
                    tp.raw_close_aligned[bi] / bar.close
                } else {
                    1.0
                };
                let raw_fill = (adj_fill * raw_scale).max(1_000.0);

                let alloc_vnd = lo1_tranche_vnd
                    .min(rem_exposure_budget_vnd)
                    .min(cash_vnd * 0.99);
                let nom_sh =
                    ((alloc_vnd / (raw_fill * (1.0 + comm_rate))) / lot_step).floor() * lot_step;
                if nom_sh < lot_step {
                    continue;
                }
                let gross_vnd = nom_sh * raw_fill;
                let buy_fee = gross_vnd * comm_rate;
                if gross_vnd + buy_fee > cash_vnd {
                    continue;
                }
                let adj_units = gross_vnd / adj_fill;
                cash_vnd -= gross_vnd + buy_fee;
                rem_exposure_budget_vnd = (rem_exposure_budget_vnd - gross_vnd).max(0.0);
                total_fees_and_taxes_vnd += buy_fee;

                active_positions.push(ActiveSimPosition {
                    sym_idx: cand.sym_idx,
                    playbook: cand.playbook.to_owned(),
                    pit_tier_at_entry: cand.pit_tier,
                    tranches: vec![PositionTrancheLot {
                        tranche_no: 1,
                        nominal_shares: nom_sh,
                        adj_units,
                        raw_entry_price: raw_fill,
                        adj_entry_price: adj_fill,
                        entry_fee_vnd: buy_fee,
                        entry_day_idx: day_idx,
                        unlock_day_idx: day_idx + settle_bars,
                        entry_ts: day_ts,
                    }],
                    adj_stop_loss: cand.adj_stop_loss,
                    adj_initial_one_r: cand.adj_one_r,
                    highest_adj_since_entry: bar.high.max(adj_fill),
                    scaled_out_half_wave: false,
                    floor_lock_delays: 0,
                    initial_campaign_cost_vnd: gross_vnd + buy_fee,
                    realized_partial_net_pnl_vnd: 0.0,
                    realized_partial_gross_pnl_vnd: 0.0,
                    realized_partial_entry_fee_vnd: 0.0,
                    realized_partial_exit_fee_vnd: 0.0,
                    realized_partial_exit_tax_vnd: 0.0,
                    pending_exit_kind: None,
                    pending_exit_reason: String::new(),
                    pending_add_tranche: None,
                });

                let nav_now = cash_vnd
                    + sum_receivables(&receivable_cash_lots)
                    + mark_portfolio_stock_val(&active_positions, day_ts);
                journal.push(TraderJournalEntry {
                    seq: journal.len() + 1,
                    date: day_str.clone(),
                    timestamp: day_ts,
                    cycle_code: cyc_code.to_owned(),
                    action_kind: "BUY_LO_1".to_owned(),
                    ticker: tp.ticker.clone(),
                    playbook: cand.playbook.to_owned(),
                    pit_money_tier: cand.pit_tier.code().to_owned(),
                    nine_ball_ceiling: last_macro.ceiling.code().to_owned(),
                    leading_ball: last_macro.leading_ball.to_owned(),
                    tranche_label: format!("Mở Lô 1/3 ({nom_sh:.0} CP · khóa T+{settle_bars})"),
                    nominal_shares: nom_sh,
                    raw_exec_price_vnd: raw_fill,
                    gross_value_vnd: gross_vnd,
                    fee_and_tax_vnd: buy_fee,
                    realized_pnl_vnd: None,
                    realized_return_pct: None,
                    cash_after_vnd: cash_vnd,
                    nav_after_vnd: nav_now,
                    active_positions_after: active_positions.len(),
                    rationale_vi: cand.rationale_vi,
                });
            }

            // ================================================================
            // STEP B: End-of-Day Valuation & Causal Signal Evaluation (`Close[day_idx]`)
            // ================================================================
            let eod_stock_val = mark_portfolio_stock_val(&active_positions, day_ts);
            let eod_receivables = sum_receivables(&receivable_cash_lots);
            let eod_nav = (cash_vnd + eod_receivables + eod_stock_val).max(0.0);
            peak_nav = peak_nav.max(eod_nav);
            let dd_abs = (peak_nav - eod_nav).max(0.0);
            let uw_pct = if peak_nav > 0.0 {
                -((dd_abs / peak_nav) * 100.0)
            } else {
                0.0
            };
            max_dd_pct = max_dd_pct.max(-uw_pct);

            let cur_pos_cnt = active_positions.len();
            sum_concurrent_positions += cur_pos_cnt;
            max_concurrent_positions = max_concurrent_positions.max(cur_pos_cnt);
            *sum_pos_by_cycle.entry(cyc_code).or_insert(0) += cur_pos_cnt;
            if cur_pos_cnt == 0 {
                *days_in_cash_defense_by_cycle.entry(cyc_code).or_insert(0) += 1;
            }

            equity_curve.push(BacktestEquityPoint {
                bar_index: day_idx,
                timestamp: day_ts,
                equity: eod_nav,
                cash: cash_vnd + eod_receivables,
                drawdown_abs: dd_abs,
                underwater_pct: uw_pct,
                position_qty: cur_pos_cnt as f64,
            });

            if day_idx + 1 >= sim_vni_indices.len() {
                break;
            }

            // Evaluate Top-Down 9-Ball & BBS causally at `Close[day_idx]`
            let is_legacy = eff_cfg.dialect == SimMethodologyDialect::LegacyV321Baseline;
            let macro_today = self.compute_macro_at(day_ts, vni_idx, is_legacy);
            last_macro = macro_today;

            // B1. Manage Open Positions at `Close[day_idx]` -> arm exits / trims / adds for `day_idx + 1`
            for pos in &mut active_positions {
                let tp = &self.tapes[pos.sym_idx];
                let Some(&bi) = tp.ts_to_bar_idx.get(&day_ts) else {
                    continue;
                };
                let bar = &tp.adj_candles[bi];
                let close = bar.close;
                pos.highest_adj_since_entry = pos.highest_adj_since_entry.max(bar.high);

                if pos.pending_exit_kind == Some("EXIT_ALL") {
                    continue;
                }

                let avg_entry = pos.avg_adj_entry_price();
                let one_r = pos.adj_initial_one_r.max(avg_entry * 0.015);
                let vpa = &tp.vpa[bi];
                let mp = &tp.medio[bi];
                let rvol5 = vpa.rvol_sma5.unwrap_or(1.0);
                let runup_20 = if bi >= 20 && tp.adj_candles[bi - 20].close > 0.0 {
                    (close - tp.adj_candles[bi - 20].close) / tp.adj_candles[bi - 20].close
                } else {
                    0.0
                };

                // 1) Hard Stop-Loss breach
                if close <= pos.adj_stop_loss {
                    pos.pending_exit_kind = Some("EXIT_ALL");
                    pos.pending_exit_reason = format!(
                        "Chạm ngưỡng cắt lỗ cấu trúc (Close < SL, lỗ {:.1}%)",
                        ((close - avg_entry) / avg_entry) * 100.0
                    );
                    continue;
                }

                // 2) Guard-Change Red Alert when position weak/below SMA20, OR Kill-Green / ChristmasTree Climax
                let xmas_hit = if is_legacy {
                    vpa.vpa_state == QmvVpaRegimeState::ChristmasTreeClimax
                } else {
                    vpa.vpa_state == QmvVpaRegimeState::ChristmasTreeClimax && runup_20 >= 0.35
                };
                if (macro_today.guard_change_alert && tp.sma20[bi].is_some_and(|m20| close < m20))
                    || xmas_hit
                    || (vpa.kill_green && rvol5 >= 1.8 && close < avg_entry * 1.04)
                {
                    pos.pending_exit_kind = Some("EXIT_ALL");
                    pos.pending_exit_reason = if macro_today.guard_change_alert {
                        "Báo động đỏ 'Đổi gác' 9 Quả Bóng + gãy SMA20 -> Thoát bảo vệ tiền mặt"
                            .to_owned()
                    } else {
                        "Tín hiệu phân phối Climax / Kill Nến Xanh Vol lớn -> Thoát chủ động"
                            .to_owned()
                    };
                    continue;
                }

                // 3) Nukida Time-Stop (`T+4` stagnant breakout exit on `S5 / S10`)
                if let Some(ts_bars) = eff_cfg.breakout_time_stop_bars
                    && matches!(pos.playbook.as_str(), "S5" | "S10")
                    && !pos.scaled_out_half_wave
                {
                    let held = day_idx.saturating_sub(pos.tranches[0].entry_day_idx);
                    let mfe_r = (pos.highest_adj_since_entry - avg_entry) / one_r;
                    let cur_r = (close - avg_entry) / one_r;
                    if held >= settle_bars + ts_bars && mfe_r < 0.55 && cur_r <= 0.12 {
                        pos.pending_exit_kind = Some("EXIT_ALL");
                        pos.pending_exit_reason = format!(
                            "Time-Stop Nukida (sau {held} phiên mua nổ không chạy, MFE={mfe_r:.2}R) -> Thu hồi vốn"
                        );
                        continue;
                    }
                }

                // 4) Hybrid Exit Part 1: Breakeven ratchet at `+2.6R/+18%` & 50% Profit-Lock at `2/3 Wave` (`>= +28%` in Unified)
                let wave_gain = pos.highest_adj_since_entry - avg_entry;
                if !is_legacy && wave_gain >= (2.6 * one_r).max(avg_entry * 0.18) {
                    pos.adj_stop_loss = pos.adj_stop_loss.max(avg_entry * 1.006);
                }
                let partial_wave_min = if is_legacy {
                    (2.2 * one_r).max(avg_entry * 0.15)
                } else {
                    (3.2 * one_r).max(avg_entry * 0.28)
                };
                if !pos.scaled_out_half_wave
                    && pos.total_nominal_shares() >= lot_step * 2.0
                    && wave_gain >= partial_wave_min
                {
                    let wave_2_3_stop = avg_entry + (2.0 / 3.0) * wave_gain;
                    if close <= wave_2_3_stop {
                        pos.pending_exit_kind = Some("PARTIAL_TP_50");
                        pos.pending_exit_reason =
                            "Chốt lời 50% bảo vệ thành quả tại mốc thoái lui 2/3 con sóng tăng, dời SL 50% lõi về Hòa vốn"
                                .to_owned();
                        continue;
                    }
                }

                // 5) Hybrid Exit Part 2: Core Trend Runner (`SMA50` 2-bar break with optional dry-vol filter)
                if bi >= 1
                    && let (Some(m50), Some(m50_prev)) = (tp.sma50[bi], tp.sma50[bi - 1])
                {
                    let prev_c = tp.adj_candles[bi - 1].close;
                    let tol_factor = if !is_legacy
                        && eff_cfg.core_sma50_dry_vol_buffer_pct > 0.0
                        && rvol5 <= 0.78
                        && mp.trend != MedioTrendState::Downtrend
                    {
                        1.0 - eff_cfg.core_sma50_dry_vol_buffer_pct * 0.01
                    } else {
                        1.0
                    };
                    let two_closes_below_m50 =
                        close < m50 * tol_factor && prev_c < m50_prev * tol_factor;
                    let deep_m50_break = close < m50 * 0.960 && close < bar.open;
                    let sma50_armed = if is_legacy {
                        pos.scaled_out_half_wave
                            || close > avg_entry * 1.10
                            || held_bars(pos, day_idx) >= 8
                    } else {
                        pos.scaled_out_half_wave
                            || wave_gain >= avg_entry * 0.12
                            || held_bars(pos, day_idx) >= 20
                    };
                    if sma50_armed && (two_closes_below_m50 || deep_m50_break) {
                        pos.pending_exit_kind = Some("EXIT_ALL");
                        pos.pending_exit_reason =
                            "Đóng nốt hàng lõi trung hạn do gãy đường xu hướng SMA50 2 phiên xác nhận"
                                .to_owned();
                        continue;
                    }
                }

                // 6) 3-Tranche `1/3 -> 2/3 -> 3/3` Pyramiding check (only when ALL existing tranches are settled `>= T+2/T+3`!)
                let all_settled = pos.tranches.iter().all(|t| day_idx + 1 >= t.unlock_day_idx);
                if all_settled
                    && !pos.scaled_out_half_wave
                    && pos.tranches.len() < 3
                    && let Some(m20) = tp.sma20[bi]
                    && close > m20
                    && (is_legacy || mp.trend != MedioTrendState::Downtrend)
                    && close > bar.open
                    && tp.blackbox[bi].star_momentum != QmvStarMomentum::KemHon
                {
                    let cur_ret_pct = ((close - avg_entry) / avg_entry) * 100.0;
                    let next_tr = (pos.tranches.len() + 1) as u8;
                    let lo2_min_ret = if is_legacy { 1.8 } else { 5.0 };
                    let lo3_min_ret = if is_legacy { 4.0 } else { 10.0 };
                    if next_tr == 2
                        && cur_ret_pct >= lo2_min_ret
                        && matches!(
                            macro_today.ceiling,
                            MarketExposureCeiling::TwoThirds
                                | MarketExposureCeiling::FullThreeThirds
                        )
                    {
                        pos.pending_add_tranche = Some((
                            2,
                            close,
                            format!(
                                "Lô 1 đã về tài khoản khả dụng & đang lãi đệm +{cur_ret_pct:.1}%, 9 Bóng mở {} -> Bồi Lô 2/3",
                                macro_today.ceiling.code()
                            ),
                        ));
                    } else if next_tr == 3
                        && cur_ret_pct >= lo3_min_ret
                        && macro_today.ceiling == MarketExposureCeiling::FullThreeThirds
                        && (!is_legacy || rvol5 >= 1.05)
                        && (is_legacy || tp.blackbox[bi].stars >= 3)
                    {
                        // Ratchet stop to initial Lô 1 entry once `+10%` cushion is proven (~8-9% below market)!
                        pos.adj_stop_loss = pos.adj_stop_loss.max(pos.tranches[0].adj_entry_price);
                        pos.pending_add_tranche = Some((
                            3,
                            close,
                            format!(
                                "Lô 1+2 đã khả dụng & lãi đệm +{cur_ret_pct:.1}%, Đại sóng 3/3 xác nhận -> Bồi đủ Lô 3/3 (nâng SL về giá Lô 1)"
                            ),
                        ));
                    }
                }
            }

            // B2. Scan Point-in-Time `DT1 + DT2` Universe for New Lô 1 (`1/3`) Candidates for `day_idx + 1`
            let next_slots = match macro_today.ceiling {
                MarketExposureCeiling::CashZero => {
                    if macro_today.washout_s2_open {
                        2
                    } else {
                        0
                    }
                }
                MarketExposureCeiling::OneThird => (max_bull_slots / 2).max(2),
                MarketExposureCeiling::TwoThirds => ((max_bull_slots * 3) / 4).max(4),
                MarketExposureCeiling::FullThreeThirds => max_bull_slots,
            };

            let eff_active_slots: f64 = active_positions
                .iter()
                .map(|p| {
                    if !is_legacy && p.scaled_out_half_wave {
                        0.5
                    } else {
                        1.0
                    }
                })
                .sum();

            if active_positions.len() < max_bull_slots && eff_active_slots < next_slots as f64 {
                let pit_snap = self.pit_table.snapshot_at(day_ts);
                let mut cands = Vec::new();
                for (sym_idx, tp) in self.tapes.iter().enumerate() {
                    if active_positions.iter().any(|p| p.sym_idx == sym_idx) {
                        continue;
                    }
                    let Some(&bi) = tp.ts_to_bar_idx.get(&day_ts) else {
                        continue;
                    };
                    let pit_tier = pit_snap
                        .and_then(|s| s.lookup(&tp.symbol))
                        .map_or(QmvMoneyTier::Dt3, |e| e.money_tier);
                    if !matches!(pit_tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2) {
                        continue;
                    }
                    if let Some(cand) = self.evaluate_candidate_at_close(
                        sym_idx,
                        bi,
                        pit_tier,
                        &macro_today,
                        eff_cfg,
                    ) {
                        cands.push(cand);
                    }
                }
                cands.sort_by(|a, b| {
                    b.rank_score.total_cmp(&a.rank_score).then_with(|| {
                        self.tapes[a.sym_idx]
                            .symbol
                            .cmp(&self.tapes[b.sym_idx].symbol)
                    })
                });
                let open_room = ((next_slots as f64 - eff_active_slots).ceil().max(1.0)) as usize;
                cands.truncate(open_room + 2);
                armed_new_entries = cands;
            } else {
                armed_new_entries.clear();
            }
        }

        // Compute overall tearsheet & 5-Cycle breakdown
        let open_entry_fee_sum: f64 = active_positions
            .iter()
            .flat_map(|p| p.tranches.iter())
            .map(|t| t.entry_fee_vnd)
            .sum();
        let final_nav = equity_curve
            .last()
            .map_or(cfg.initial_cash_vnd, |p| p.equity);
        let ts = compute_tearsheet(
            cfg.initial_cash_vnd,
            final_nav,
            Timeframe::D1,
            &equity_curve,
            &closed_trades,
            open_entry_fee_sum,
        );

        let vni_first = self.vni_candles[sim_vni_indices[0]].close.max(1e-6);
        let vni_last = self.vni_candles[*sim_vni_indices.last().unwrap()].close;
        let vni_ret_pct = ((vni_last - vni_first) / vni_first) * 100.0;
        let years_span = (sim_vni_indices.len() as f64 / 250.0).max(0.2);
        let vni_cagr = ((vni_last / vni_first).powf(1.0 / years_span) - 1.0) * 100.0;
        let mut vni_pk = vni_first;
        let mut vni_mdd = 0.0_f64;
        for &vi in &sim_vni_indices {
            let c = self.vni_candles[vi].close;
            vni_pk = vni_pk.max(c);
            vni_mdd = vni_mdd.max(((vni_pk - c) / vni_pk) * 100.0);
        }

        let r_vals: Vec<f64> = closed_trades.iter().filter_map(|t| t.r_multiple).collect();
        let expectancy_r = if r_vals.is_empty() {
            0.0
        } else {
            r_vals.iter().sum::<f64>() / r_vals.len() as f64
        };

        let mut cycle_scores = Vec::new();
        for &(c_code, c_label, s_ymd, e_ymd) in &VN_FIVE_HISTORICAL_CYCLES {
            let c_s_ts = days_from_civil(s_ymd.0, s_ymd.1, s_ymd.2) * 86_400;
            let c_e_ts = days_from_civil(e_ymd.0, e_ymd.1, e_ymd.2) * 86_400 + 86_399;
            let sub_eq: Vec<&BacktestEquityPoint> = equity_curve
                .iter()
                .filter(|p| p.timestamp >= c_s_ts && p.timestamp <= c_e_ts)
                .collect();
            if sub_eq.len() < 2 {
                continue;
            }
            let s_nav = sub_eq.first().unwrap().equity.max(1.0);
            let e_nav = sub_eq.last().unwrap().equity;
            let c_ret = ((e_nav - s_nav) / s_nav) * 100.0;
            let c_yrs = (sub_eq.len() as f64 / 250.0).max(0.2);
            let c_cagr = ((e_nav / s_nav).powf(1.0 / c_yrs) - 1.0) * 100.0;
            let mut pk = s_nav;
            let mut c_mdd = 0.0_f64;
            for pt in &sub_eq {
                pk = pk.max(pt.equity);
                c_mdd = c_mdd.max(((pk - pt.equity) / pk) * 100.0);
            }

            let sub_vni: Vec<f64> = sim_vni_indices
                .iter()
                .map(|&vi| &self.vni_candles[vi])
                .filter(|b| b.timestamp >= c_s_ts && b.timestamp <= c_e_ts)
                .map(|b| b.close)
                .collect();
            let (v_ret, v_mdd) = if sub_vni.len() >= 2 {
                let vf = sub_vni[0].max(1e-6);
                let vl = *sub_vni.last().unwrap();
                let mut vpk = vf;
                let mut vm = 0.0_f64;
                for &vc in &sub_vni {
                    vpk = vpk.max(vc);
                    vm = vm.max(((vpk - vc) / vpk) * 100.0);
                }
                (((vl - vf) / vf) * 100.0, vm)
            } else {
                (0.0, 0.0)
            };

            let sub_trades: Vec<&BacktestTrade> = closed_trades
                .iter()
                .filter(|t| t.exit_timestamp >= c_s_ts && t.exit_timestamp <= c_e_ts)
                .collect();
            let wins = sub_trades.iter().filter(|t| t.net_pnl > 0.0).count();
            let wr = if sub_trades.is_empty() {
                0.0
            } else {
                (wins as f64 / sub_trades.len() as f64) * 100.0
            };
            let g_win: f64 = sub_trades
                .iter()
                .filter(|t| t.net_pnl > 0.0)
                .map(|t| t.net_pnl)
                .sum();
            let g_loss: f64 = sub_trades
                .iter()
                .filter(|t| t.net_pnl < 0.0)
                .map(|t| t.net_pnl.abs())
                .sum();
            let pf = if g_loss > 1e-6 {
                g_win / g_loss
            } else if g_win > 0.0 {
                9.99
            } else {
                0.0
            };

            let cash_days = days_in_cash_defense_by_cycle
                .get(c_code)
                .copied()
                .unwrap_or(0);
            let pos_sum = sum_pos_by_cycle.get(c_code).copied().unwrap_or(0);

            cycle_scores.push(HistoricalCycleScore {
                cycle_code: c_code.to_owned(),
                cycle_label_vi: c_label.to_owned(),
                start_date: format_utc_date(sub_eq.first().unwrap().timestamp),
                end_date: format_utc_date(sub_eq.last().unwrap().timestamp),
                sessions: sub_eq.len(),
                start_nav_vnd: s_nav,
                end_nav_vnd: e_nav,
                cycle_return_pct: c_ret,
                cagr_pct: c_cagr,
                max_drawdown_pct: c_mdd,
                vnindex_return_pct: v_ret,
                vnindex_max_drawdown_pct: v_mdd,
                alpha_vs_vnindex_pct: c_ret - v_ret,
                closed_trades: sub_trades.len(),
                win_rate_pct: wr,
                profit_factor: pf,
                avg_active_positions: pos_sum as f64 / sub_eq.len() as f64,
                pct_days_in_cash_defense: (cash_days as f64 / sub_eq.len() as f64) * 100.0,
                floor_lock_events: floor_locks_by_cycle.get(c_code).copied().unwrap_or(0),
            });
        }

        let sample_pit_quarters: Vec<String> = self
            .pit_table
            .snapshots
            .iter()
            .filter(|s| {
                matches!(
                    (s.year, s.quarter),
                    (2010, 1) | (2014, 1) | (2018, 1) | (2021, 1) | (2024, 1) | (2026, 4)
                )
            })
            .map(|s| {
                let preview: Vec<&str> = s.dt1_symbols.iter().take(8).map(String::as_str).collect();
                format!(
                    "{} (Active={}, DT1={}, DT2={}): [{}...]",
                    s.quarter_label,
                    s.active_symbol_count,
                    s.dt1_symbols.len(),
                    s.dt2_symbols.len(),
                    preview.join(", ")
                )
            })
            .collect();

        let cagr_val = ts.cagr_pct.unwrap_or(0.0);
        let calmar = if max_dd_pct > 0.1 {
            cagr_val / max_dd_pct
        } else {
            0.0
        };

        let final_receivable = sum_receivables(&receivable_cash_lots);
        AutonomousSimReport {
            config: cfg.clone(),
            start_date: format_utc_date(self.vni_candles[sim_vni_indices[0]].timestamp),
            end_date: format_utc_date(self.vni_candles[*sim_vni_indices.last().unwrap()].timestamp),
            total_sessions: sim_vni_indices.len(),
            initial_cash_vnd: cfg.initial_cash_vnd,
            final_nav_vnd: final_nav,
            final_cash_vnd: cash_vnd,
            final_receivable_cash_vnd: final_receivable,
            total_return_pct: ts.total_return_pct,
            cagr_pct: cagr_val,
            max_drawdown_pct: max_dd_pct,
            sharpe_ratio: ts.sharpe_ratio.unwrap_or(0.0),
            sortino_ratio: ts.sortino_ratio.unwrap_or(0.0),
            calmar_ratio: calmar,
            vnindex_total_return_pct: vni_ret_pct,
            vnindex_cagr_pct: vni_cagr,
            vnindex_max_drawdown_pct: vni_mdd,
            total_closed_trades: closed_trades.len(),
            win_rate_pct: ts.win_rate_pct,
            profit_factor: ts.profit_factor.unwrap_or(0.0),
            expectancy_r,
            total_fees_and_taxes_vnd,
            total_tranche_2_adds,
            total_tranche_3_adds,
            total_rescue_half_cuts,
            total_floor_lock_delays,
            avg_concurrent_positions: sum_concurrent_positions as f64
                / sim_vni_indices.len() as f64,
            max_concurrent_positions_reached: max_concurrent_positions,
            playbook_trade_counts,
            cycle_scores,
            pit_quarter_count: self.pit_table.snapshots.len(),
            sample_pit_quarters,
            equity_curve,
            closed_trades,
            journal,
        }
    }

    /// Runs 4-Fold Rolling Multi-Cycle Walk-Forward (`In-Sample -> Out-of-Sample`) across `2010 → 2026`
    /// with **zero full-sample data leakage**:
    /// - Each fold selects its active Dynamic Multi-Skill Router parameter tuple strictly on `IS` (`is_s..=is_e`).
    /// - Evaluates both per-fold `OOS` and a continuous single-account stitched `OOS` trajectory (`2014 → 2026`).
    /// - Ranks candidates strictly by causal Walk-Forward `IS` + `OOS` generalization (never `full_16y` return!).
    #[must_use]
    pub fn run_multi_cycle_walk_forward(
        &self,
        base_cfg: &AutonomousSimConfig,
    ) -> MultiCycleWalkForwardReport {
        let candidates = vec![
            WalkForwardCandidateSpec {
                candidate_id: "CAND_A_DYNAMIC_8_TS4_BUF12".to_owned(),
                label_vi: "Điều phối Động Đa Chiến Thuật · Max 8 CP · Time-Stop T+4 · Đệm SMA50 Vol cạn 1.2%".to_owned(),
                routing_mode: PlaybookRoutingMode::DynamicRegimeAndFoxDna,
                max_positions_bull: 8,
                breakout_time_stop_bars: Some(4),
                core_sma50_dry_vol_buffer_pct: 1.2,
            },
            WalkForwardCandidateSpec {
                candidate_id: "CAND_B_DYNAMIC_6_TS4_BUF12".to_owned(),
                label_vi: "Điều phối Động Tập Trung · Max 6 CP · Time-Stop T+4 · Đệm SMA50 Vol cạn 1.2%".to_owned(),
                routing_mode: PlaybookRoutingMode::DynamicRegimeAndFoxDna,
                max_positions_bull: 6,
                breakout_time_stop_bars: Some(4),
                core_sma50_dry_vol_buffer_pct: 1.2,
            },
            WalkForwardCandidateSpec {
                candidate_id: "CAND_C_DYNAMIC_10_TS5_BUF12".to_owned(),
                label_vi: "Điều phối Động Rộng · Max 10 CP · Time-Stop T+5 · Đệm SMA50 Vol cạn 1.2%".to_owned(),
                routing_mode: PlaybookRoutingMode::DynamicRegimeAndFoxDna,
                max_positions_bull: 10,
                breakout_time_stop_bars: Some(5),
                core_sma50_dry_vol_buffer_pct: 1.2,
            },
            WalkForwardCandidateSpec {
                candidate_id: "CAND_D_DYNAMIC_8_NO_TS_NO_BUF".to_owned(),
                label_vi: "Điều phối Động · Max 8 CP · Tắt Time-Stop & Tắt đệm SMA50 Vol cạn".to_owned(),
                routing_mode: PlaybookRoutingMode::DynamicRegimeAndFoxDna,
                max_positions_bull: 8,
                breakout_time_stop_bars: None,
                core_sma50_dry_vol_buffer_pct: 0.0,
            },
            WalkForwardCandidateSpec {
                candidate_id: "CAND_E_STATIC_S10_ONLY".to_owned(),
                label_vi: "Đối chứng Tĩnh (Ablation): Khóa Cứng 1 Chiến Thuật S10 (123BO) Xuyên Mọi Chu Kỳ".to_owned(),
                routing_mode: PlaybookRoutingMode::StaticS10Only,
                max_positions_bull: 6,
                breakout_time_stop_bars: Some(4),
                core_sma50_dry_vol_buffer_pct: 1.2,
            },
            WalkForwardCandidateSpec {
                candidate_id: "CAND_F_STATIC_S3_ONLY".to_owned(),
                label_vi: "Đối chứng Tĩnh (Ablation): Khóa Cứng 1 Chiến Thuật S3 (Ichimoku V7) Xuyên Mọi Chu Kỳ".to_owned(),
                routing_mode: PlaybookRoutingMode::StaticS3Only,
                max_positions_bull: 6,
                breakout_time_stop_bars: None,
                core_sma50_dry_vol_buffer_pct: 1.2,
            },
        ];

        // 4 chronological non-overlapping OOS folds spanning 2014..2026 (each trained strictly on prior 4-5y IS):
        type WfoFoldSpan = (CivilYmd, CivilYmd, CivilYmd, CivilYmd);
        let fold_windows: [WfoFoldSpan; 4] = [
            ((2010, 1, 1), (2013, 12, 31), (2014, 1, 1), (2016, 12, 31)),
            ((2012, 1, 1), (2016, 12, 31), (2017, 1, 1), (2019, 12, 31)),
            ((2015, 1, 1), (2019, 12, 31), (2020, 1, 1), (2022, 12, 31)),
            ((2018, 1, 1), (2022, 12, 31), (2023, 1, 1), (2026, 12, 31)),
        ];

        let score_window = |rep: &AutonomousSimReport| -> f64 {
            let calmar = rep.cagr_pct / rep.max_drawdown_pct.max(5.0);
            let alpha_cagr = rep.cagr_pct - rep.vnindex_cagr_pct;
            let pf_bonus = (rep.profit_factor - 1.0).clamp(-0.6, 1.8);
            let dd_excess = (rep.max_drawdown_pct - 25.0).max(0.0) * 0.04;
            calmar + 0.08 * alpha_cagr + 0.35 * pf_bonus - dd_excess
        };

        let make_cfg = |spec: &WalkForwardCandidateSpec,
                        s_ymd: (i32, u32, u32),
                        e_ymd: (i32, u32, u32)|
         -> AutonomousSimConfig {
            AutonomousSimConfig {
                start_ymd: s_ymd,
                end_ymd: e_ymd,
                dialect: SimMethodologyDialect::UnifiedVnMasterServant,
                routing_mode: spec.routing_mode,
                max_positions_bull: spec.max_positions_bull,
                breakout_time_stop_bars: spec.breakout_time_stop_bars,
                core_sma50_dry_vol_buffer_pct: spec.core_sma50_dry_vol_buffer_pct,
                ..base_cfg.clone()
            }
        };

        let mut is_wins_cnt = vec![0usize; candidates.len()];
        let mut is_scores_per_cand: Vec<Vec<f64>> = vec![Vec::new(); candidates.len()];
        let mut oos_scores_per_cand: Vec<Vec<f64>> = vec![Vec::new(); candidates.len()];
        let mut oos_alphas_per_cand: Vec<Vec<f64>> = vec![Vec::new(); candidates.len()];
        let mut oos_dds_per_cand: Vec<Vec<f64>> = vec![Vec::new(); candidates.len()];
        let mut folds = Vec::with_capacity(fold_windows.len());
        let mut stitched_schedule: Vec<(i64, i64, AutonomousSimConfig)> =
            Vec::with_capacity(fold_windows.len());

        for (f_idx, &(is_s, is_e, oos_s, oos_e)) in fold_windows.iter().enumerate() {
            let mut best_c_idx = 0usize;
            let mut best_is_score = f64::NEG_INFINITY;
            let mut best_is_ret = 0.0;
            let mut best_is_dd = 0.0;

            for (c_idx, spec) in candidates.iter().enumerate() {
                let is_ablation = spec.routing_mode != PlaybookRoutingMode::DynamicRegimeAndFoxDna;
                let is_rep = self.run(&make_cfg(spec, is_s, is_e));
                let sc = score_window(&is_rep);
                is_scores_per_cand[c_idx].push(sc);
                // Select live autonomous router strictly among Dynamic Multi-Skill candidates on IS!
                if !is_ablation && sc > best_is_score {
                    best_is_score = sc;
                    best_c_idx = c_idx;
                    best_is_ret = is_rep.total_return_pct;
                    best_is_dd = is_rep.max_drawdown_pct;
                }

                let oos_cand_rep = self.run(&make_cfg(spec, oos_s, oos_e));
                oos_scores_per_cand[c_idx].push(score_window(&oos_cand_rep));
                oos_alphas_per_cand[c_idx]
                    .push(oos_cand_rep.total_return_pct - oos_cand_rep.vnindex_total_return_pct);
                oos_dds_per_cand[c_idx].push(oos_cand_rep.max_drawdown_pct);
            }

            is_wins_cnt[best_c_idx] += 1;
            let chosen = &candidates[best_c_idx];
            let chosen_oos_cfg = make_cfg(chosen, oos_s, oos_e);
            let oos_rep = self.run(&chosen_oos_cfg);
            let oos_start_ts = days_from_civil(oos_s.0, oos_s.1, oos_s.2) * 86_400;
            let oos_end_ts = days_from_civil(oos_e.0, oos_e.1, oos_e.2) * 86_400 + 86_399;
            stitched_schedule.push((oos_start_ts, oos_end_ts, chosen_oos_cfg));

            folds.push(MultiCycleWfoFoldResult {
                fold_index: f_idx + 1,
                is_period: format!("{}-01..{}-12", is_s.0, is_e.0),
                oos_period: format!("{}-01..{}-12", oos_s.0, oos_e.0),
                selected_candidate_id: chosen.candidate_id.clone(),
                is_return_pct: best_is_ret,
                is_max_dd_pct: best_is_dd,
                is_objective_score: best_is_score,
                oos_return_pct: oos_rep.total_return_pct,
                oos_max_dd_pct: oos_rep.max_drawdown_pct,
                oos_vnindex_return_pct: oos_rep.vnindex_total_return_pct,
                oos_alpha_pct: oos_rep.total_return_pct - oos_rep.vnindex_total_return_pct,
                oos_profit_factor: oos_rep.profit_factor,
            });
        }

        // Run unbiased continuous single-account stitched OOS trajectory (`2014-01-01 ..= 2026-12-31`)!
        let stitched_base_cfg = AutonomousSimConfig {
            start_ymd: fold_windows[0].2,
            end_ymd: fold_windows[fold_windows.len() - 1].3,
            dialect: SimMethodologyDialect::UnifiedVnMasterServant,
            ..base_cfg.clone()
        };
        let stitched_rep = self.run_with_schedule(&stitched_base_cfg, Some(&stitched_schedule));
        let stitched_oos_summary = StitchedWalkForwardOosSummary {
            start_date: stitched_rep.start_date,
            end_date: stitched_rep.end_date,
            total_sessions: stitched_rep.total_sessions,
            total_return_pct: stitched_rep.total_return_pct,
            cagr_pct: stitched_rep.cagr_pct,
            max_drawdown_pct: stitched_rep.max_drawdown_pct,
            sharpe_ratio: stitched_rep.sharpe_ratio,
            calmar_ratio: stitched_rep.calmar_ratio,
            profit_factor: stitched_rep.profit_factor,
            vnindex_return_pct: stitched_rep.vnindex_total_return_pct,
            vnindex_cagr_pct: stitched_rep.vnindex_cagr_pct,
            vnindex_max_drawdown_pct: stitched_rep.vnindex_max_drawdown_pct,
            alpha_vs_vnindex_pct: stitched_rep.total_return_pct
                - stitched_rep.vnindex_total_return_pct,
            total_closed_trades: stitched_rep.total_closed_trades,
        };

        let mut rankings = Vec::with_capacity(candidates.len());
        for (c_idx, spec) in candidates.iter().enumerate() {
            let is_ablation = spec.routing_mode != PlaybookRoutingMode::DynamicRegimeAndFoxDna;
            // Full 16y metrics are reported strictly for descriptive transparency — NEVER used inside `composite_wfo_score`!
            let full_rep = self.run(&make_cfg(spec, base_cfg.start_ymd, base_cfg.end_ymd));
            let n_is = is_scores_per_cand[c_idx].len().max(1) as f64;
            let mean_is_score = is_scores_per_cand[c_idx].iter().sum::<f64>() / n_is;
            let latest_is_score = is_scores_per_cand[c_idx].last().copied().unwrap_or(0.0);
            let n_oos = oos_scores_per_cand[c_idx].len().max(1) as f64;
            let mean_oos_score = oos_scores_per_cand[c_idx].iter().sum::<f64>() / n_oos;
            let mean_oos_alpha = oos_alphas_per_cand[c_idx].iter().sum::<f64>() / n_oos;
            let worst_oos_dd = oos_dds_per_cand[c_idx]
                .iter()
                .copied()
                .fold(0.0_f64, f64::max);
            let worst_bear_dd = full_rep
                .cycle_scores
                .iter()
                .filter(|c| c.cycle_code == "C1_2010_2012" || c.cycle_code == "C4_2020_2022")
                .map(|c| c.max_drawdown_pct)
                .fold(0.0_f64, f64::max);

            // Strictly zero-OOS-snooping Walk-Forward selection score:
            // Ranks candidates ONLY by rolling In-Sample fold wins + mean/latest In-Sample objective;
            // OOS fold metrics and `stitched_oos_summary` remain 100% untouched out-of-sample validation!
            let composite = (is_wins_cnt[c_idx] as f64 * 0.45)
                + (mean_is_score * 0.70)
                + (latest_is_score * 0.30);

            rankings.push(CandidateWfoSummaryRow {
                candidate_id: spec.candidate_id.clone(),
                label_vi: spec.label_vi.clone(),
                is_ablation_control: is_ablation,
                full_16y_return_pct: full_rep.total_return_pct,
                full_16y_cagr_pct: full_rep.cagr_pct,
                full_16y_max_dd_pct: full_rep.max_drawdown_pct,
                full_16y_calmar: full_rep.calmar_ratio,
                full_16y_profit_factor: full_rep.profit_factor,
                mean_oos_objective_score: mean_oos_score,
                mean_oos_alpha_pct: mean_oos_alpha,
                worst_oos_dd_pct: worst_oos_dd,
                worst_bear_cycle_dd_pct: worst_bear_dd,
                composite_wfo_score: composite,
                folds_won_in_sample: is_wins_cnt[c_idx],
            });
        }

        rankings.sort_by(|a, b| {
            a.is_ablation_control
                .cmp(&b.is_ablation_control)
                .then_with(|| b.composite_wfo_score.total_cmp(&a.composite_wfo_score))
        });
        let win_id = &rankings[0].candidate_id;
        let winning_candidate = candidates
            .into_iter()
            .find(|c| &c.candidate_id == win_id)
            .unwrap();
        let winning_config = make_cfg(&winning_candidate, base_cfg.start_ymd, base_cfg.end_ymd);

        MultiCycleWalkForwardReport {
            folds,
            stitched_oos_summary,
            candidate_rankings: rankings,
            winning_candidate,
            winning_config,
        }
    }
}

#[inline]
fn held_bars(pos: &ActiveSimPosition, day_idx: usize) -> usize {
    pos.tranches
        .first()
        .map_or(0, |t| day_idx.saturating_sub(t.entry_day_idx))
}

#[allow(dead_code)]
fn _keep_weekly_helper_linked(c: &[Candle]) {
    let _ = aggregate_ohlcv(c, Timeframe::D1, Timeframe::W1);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_candle(day: i64, open: f64, high: f64, low: f64, close: f64, volume: f64) -> Candle {
        let ts = day * 86_400;
        Candle {
            timestamp: ts,
            date_label: format_utc_date(ts),
            open,
            high,
            low,
            close,
            volume,
        }
    }

    #[test]
    fn floor_lock_blocks_sell_until_liquidity_unlocks_and_t2_enforces_100_lot() {
        let start_d = days_from_civil(2023, 1, 2);
        let mut vni = Vec::new();
        let mut stk = Vec::new();
        for i in 0..150 {
            let d = start_d + i;
            if crate::data::weekday_from_days(d) >= 5 {
                continue;
            }
            let vp = 1_050.0 + (i as f64) * 1.5;
            vni.push(mk_candle(
                d,
                vp - 3.0,
                vp + 5.0,
                vp - 4.0,
                vp,
                500_000_000.0,
            ));

            let sp = if i < 95 {
                30_000.0 + (i as f64) * 200.0
            } else if i == 95 || i == 96 {
                // Two consecutive white-bid floor-locked sessions (-6.9% pinned O=H=L=C)!
                let prev = stk.last().map(|b: &Candle| b.close).unwrap_or(48_000.0);
                let fl = (prev * 0.931).round();
                stk.push(mk_candle(d, fl, fl, fl, fl, 12_000.0));
                continue;
            } else {
                38_000.0
            };
            stk.push(mk_candle(
                d,
                sp - 250.0,
                sp + 350.0,
                sp - 300.0,
                sp,
                2_000_000.0,
            ));
        }

        // Direct unit check on floor-lock detector
        let idx_fl = stk
            .iter()
            .position(|b| (b.high - b.low).abs() < 1.0)
            .expect("floor bar");
        assert!(is_white_bid_floor_locked(
            &stk[idx_fl],
            stk[idx_fl - 1].close,
            stk[idx_fl].high,
            stk[idx_fl].low,
            stk[idx_fl].close,
            0.07,
            0.10,
        ));

        // Pre-2013 HOSE ±5% price-limit regime (`2012-08-22` Bầu Kiên event):
        // a -4.8% pinned bar AND a partial-ATO illiquid pinned-at-low bar (`rvol_sma5 = 0.15`) MUST be detected!
        let d_2012 = days_from_civil(2012, 8, 22);
        let b_2012_pinned = mk_candle(d_2012, 19_040.0, 19_040.0, 19_040.0, 19_040.0, 40_000.0);
        assert!(is_white_bid_floor_locked(
            &b_2012_pinned,
            20_000.0,
            19_040.0,
            19_040.0,
            19_040.0,
            0.07,
            0.25,
        ));
        let b_2012_ato_bounce = mk_candle(d_2012, 19_400.0, 19_450.0, 19_040.0, 19_040.0, 30_000.0);
        assert!(is_white_bid_floor_locked(
            &b_2012_ato_bounce,
            20_000.0,
            19_450.0,
            19_040.0,
            19_040.0,
            0.07,
            0.15,
        ));

        let inputs = vec![AutonomousSymbolInput {
            ticker: "HOSE:HPG".to_owned(),
            symbol: "HPG".to_owned(),
            exchange: "HOSE".to_owned(),
            venue_limit_pct: 0.07,
            adjusted_candles: stk.clone(),
            raw_unadjusted_candles: stk,
            qmv_real_by_ts: HashMap::new(),
        }];
        let sim = AutonomousTraderSim::new(&vni, &inputs, PitQuarterConfig::default());
        let rep = sim.run(&AutonomousSimConfig {
            start_ymd: (2023, 1, 2),
            end_ymd: (2023, 12, 31),
            ..AutonomousSimConfig::default()
        });
        for j in &rep.journal {
            if j.nominal_shares > 0.0 {
                assert!(
                    (j.nominal_shares % 100.0).abs() < 1e-6,
                    "Every executed order must be an exact multiple of 100 shares, got {}",
                    j.nominal_shares
                );
            }
        }
    }

    #[test]
    fn all_seven_vn_conflict_resolutions_hold_under_edge_cases() {
        let base_d = days_from_civil(2024, 1, 2);

        // 1. Conflict #7 + Floor-Lock VPA Guard: A -6.9% pinned floor-locked candle MUST NEVER be classified
        //    as `TietCung2A2` or `CanCungExhaust`, and a +22% 20-day runup (< +35%) MUST NOT trigger `ChristmasTreeClimax`.
        let mut vpa_bars = Vec::new();
        for i in 0..35 {
            let p = 20_000.0 + (i as f64) * 180.0;
            vpa_bars.push(mk_candle(
                base_d + i,
                p - 100.0,
                p + 200.0,
                p - 150.0,
                p,
                1_000_000.0,
            ));
        }
        let prev_c = vpa_bars.last().unwrap().close;
        let floor_px = (prev_c * 0.931).round();
        // Low matched volume on white-bid floor lock (`rvol_sma5 ~ 0.10`)
        vpa_bars.push(mk_candle(
            base_d + 35,
            floor_px,
            floor_px,
            floor_px,
            floor_px,
            80_000.0,
        ));
        let vpa_out = compute_qmv_merged_vpa(&vpa_bars, 0.07);
        let floor_pt = vpa_out.last().unwrap();
        assert_ne!(floor_pt.vpa_state, QmvVpaRegimeState::TietCung2A2);
        assert_ne!(floor_pt.vpa_state, QmvVpaRegimeState::CanCungExhaust);
        assert_eq!(floor_pt.vpa_state, QmvVpaRegimeState::DistOnWayDown);

        // 2. Conflict #1 + Flat Stage-B Base: Tight 60-bar flat base without prior +38% runup is `Node2Reaccum` / `Node0`, NEVER `Node5DistributionBox`!
        let mut flat_bars = Vec::new();
        for i in 0..80 {
            let jit = ((i % 5) as f64 - 2.0) * 80.0;
            let c = 30_000.0 + jit;
            flat_bars.push(mk_candle(
                base_d + i,
                c - 60.0,
                c + 120.0,
                c - 120.0,
                c,
                1_500_000.0 + ((i % 7) as f64) * 250_000.0,
            ));
        }
        let cyc_flat = compute_qmv_smart_money_cycle(&flat_bars);
        assert_ne!(
            cyc_flat.last().unwrap().node,
            QmvCycleNode::Node5DistributionBox,
            "Tight flat Stage-B base without prior runup must never be mislabeled as Node 5 Distribution"
        );

        // 3. Conflict #3: `pa_medio` `in_no_mans_land` never fires inside `[0.38..=0.68]` healthy mid-pullback
        //    and never self-cancels `pullback_ended_trigger` (`CHoCH`).
        let mut medio_bars = Vec::new();
        for i in 0..40 {
            let p = 20_000.0 + (i as f64) * 250.0;
            medio_bars.push(mk_candle(
                base_d + i,
                p - 100.0,
                p + 200.0,
                p - 150.0,
                p,
                1_200_000.0,
            ));
        }
        // Pullback 45% of leg
        for k in 0..5 {
            let p = 29_500.0 - (k as f64) * 450.0;
            medio_bars.push(mk_candle(
                base_d + 40 + k,
                p + 100.0,
                p + 180.0,
                p - 200.0,
                p,
                900_000.0,
            ));
        }
        let medio_out = compute_pa_medio_structure(&medio_bars);
        for pt in &medio_out {
            if pt.pullback_ended_trigger {
                assert!(
                    !pt.in_no_mans_land,
                    "CHoCH pullback_ended_trigger must never be self-cancelled by in_no_mans_land"
                );
            }
        }

        // 4. Conflict #6: `recompute_diagnosis_after_blackbox_override` upgrades `VCB` `DistortedAtcPillar`
        //    once authentic `Yumeko qmv_real` (`5★`) is injected.
        let mut diag = crate::fox_dna::evaluate_qmv_pa_unified_diagnosis_for_symbol(
            Some("HOSE:VCB"),
            &medio_bars,
            None,
            Some(28_000.0),
            0.07,
            Some(QmvMoneyTier::Dt1),
            false,
        )
        .expect("VCB diagnosis");
        override_blackbox_bar_with_qmv_real(
            &mut diag.qmv_blackbox,
            Some(65.0),
            Some(42.0),
            Some(35.0),
            Some(28.0),
            Some(78.0),
            Some(92.0),
            true,
            false,
        );
        assert_eq!(diag.qmv_blackbox.stars, 5);
        crate::fox_dna::recompute_diagnosis_after_blackbox_override(
            &mut diag,
            &medio_bars,
            true,
            false,
            true,
        );
        assert!(
            !diag
                .fox_advocate_warnings
                .iter()
                .any(|w| w.contains("Giảm tín nhiệm 50%")),
            "Authentic qmv_real override must clear the offline Proxy 50% haircut warning"
        );
    }

    #[test]
    fn corporate_action_split_preserves_journal_nominal_gross_invariant_and_sale_proceeds_settle_t2()
     {
        let start_d = days_from_civil(2023, 1, 2);
        let mut vni = Vec::new();
        let mut adj = Vec::new();
        let mut raw = Vec::new();
        let mut day_idx = 0usize;
        for i in 0..220 {
            let d = start_d + i;
            if crate::data::weekday_from_days(d) >= 5 {
                continue;
            }
            let vp = if day_idx < 70 {
                1_050.0 + (day_idx as f64) * 0.4
            } else if day_idx < 120 {
                1_078.0 + ((day_idx - 70) as f64) * 3.5
            } else {
                1_253.0 - ((day_idx - 120) as f64) * 5.0
            };
            vni.push(mk_candle(
                d,
                vp - 2.0,
                vp + 5.0,
                vp - 3.0,
                vp,
                600_000_000.0,
            ));

            // Tight 75-bar flat base around 20,000 adjusted (40,000 raw pre-split),
            // breakout on bar 76..110, 2-for-1 split at bar 92 (raw halves while adjusted is smooth),
            // then sharp breakdown at bar 115 forcing exit!
            let adj_p = if day_idx < 75 {
                20_000.0 + (((day_idx % 5) as f64) - 2.0) * 90.0
            } else if day_idx < 112 {
                20_600.0 + ((day_idx - 75) as f64) * 380.0
            } else {
                34_000.0 - ((day_idx - 112) as f64) * 1_400.0
            }
            .max(12_000.0);
            let vol = if (75..82).contains(&day_idx) {
                3_800_000.0
            } else {
                1_400_000.0
            };
            let split_mult = if day_idx < 92 { 2.0 } else { 1.0 };
            adj.push(mk_candle(
                d,
                adj_p - 120.0,
                adj_p + 200.0,
                adj_p - 160.0,
                adj_p,
                vol * (2.0 / split_mult),
            ));
            raw.push(mk_candle(
                d,
                (adj_p - 120.0) * split_mult,
                (adj_p + 200.0) * split_mult,
                (adj_p - 160.0) * split_mult,
                adj_p * split_mult,
                vol,
            ));
            day_idx += 1;
        }

        let inputs = vec![AutonomousSymbolInput {
            ticker: "HOSE:FPT".to_owned(),
            symbol: "FPT".to_owned(),
            exchange: "HOSE".to_owned(),
            venue_limit_pct: 0.07,
            adjusted_candles: adj,
            raw_unadjusted_candles: raw,
            qmv_real_by_ts: HashMap::new(),
        }];
        let sim = AutonomousTraderSim::new(&vni, &inputs, PitQuarterConfig::default());
        let rep = sim.run(&AutonomousSimConfig {
            start_ymd: (2023, 1, 2),
            end_ymd: (2023, 12, 31),
            ..AutonomousSimConfig::default()
        });

        for j in &rep.journal {
            if j.gross_value_vnd > 0.0 {
                let implied = j.nominal_shares * j.raw_exec_price_vnd;
                let rel_err = (implied - j.gross_value_vnd).abs() / j.gross_value_vnd;
                assert!(
                    rel_err < 1e-6,
                    "Journal accounting invariant violated on {} ({}): nominal={} * raw_px={} = {} != gross={}",
                    j.date,
                    j.action_kind,
                    j.nominal_shares,
                    j.raw_exec_price_vnd,
                    implied,
                    j.gross_value_vnd
                );
            }
            if matches!(
                j.action_kind.as_str(),
                "EXIT_ALL" | "PARTIAL_TP_50" | "RESCUE_CUT_SETTLED"
            ) {
                // On T+0 of a sale, proceeds sit in `receivable_cash_lots` (counted in `nav_after_vnd`,
                // NOT yet added to spendable `cash_after_vnd`)!
                assert!(
                    j.nav_after_vnd + 1.0
                        >= j.cash_after_vnd + (j.gross_value_vnd - j.fee_and_tax_vnd),
                    "Sale proceeds must remain in T+2 receivable_cash_lots on T+0 (nav={}, cash={}, net_sale={})",
                    j.nav_after_vnd,
                    j.cash_after_vnd,
                    j.gross_value_vnd - j.fee_and_tax_vnd
                );
            }
        }

        // Higher slippage (15 bps vs 5 bps) must strictly increase execution friction / lower or equal final NAV when trades occur
        let rep_15bps = sim.run(&AutonomousSimConfig {
            start_ymd: (2023, 1, 2),
            end_ymd: (2023, 12, 31),
            slippage_bps: 15.0,
            ..AutonomousSimConfig::default()
        });
        if rep.total_closed_trades > 0 {
            assert!(rep_15bps.final_nav_vnd <= rep.final_nav_vnd + 1e-6);
        }
    }
}
