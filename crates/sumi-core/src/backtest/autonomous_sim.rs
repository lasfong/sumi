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
    compute_qmv_smart_money_cycle, compute_qmv_smart_money_cycle_with_htf, compute_qmv_zone_3touch,
    compute_sma_slices, effective_vn_limit_pct_at, override_blackbox_bar_with_qmv_real,
};
use crate::model::Candle;
use crate::scanner::{
    MarketExposureCeiling, PitQuarterConfig, PitQuarterlyTierSnapshot, PitQuarterlyUniverseTable,
    PitSymbolTierEntry, QmvMoneyTier, QmvPriceTier, QmvSector, QmvSectorGroup,
    resolve_vn_sector_and_group,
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

/// Strictly causal Point-in-Time quarterly fundamental observation (`Chặng 2B`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PitFundamentalObs {
    pub fiscal_year: i32,
    pub fiscal_quarter: u8,
    /// Earliest Unix timestamp (seconds) at which this statement is publicly visible (`max(published_at, period_end + statutory_lag)`).
    pub public_visible_ts: i64,
    pub eps_ttm: Option<f64>,
    pub eps_yoy_pct: Option<f64>,
    pub roe_pct: Option<f64>,
    pub net_profit_yoy_pct: Option<f64>,
    /// True `IAS-33 / VAS-30` external share dilution percentage (`0%` for bonus shares/stock dividends).
    #[serde(default)]
    pub dilution_pct: Option<f64>,
}

/// `U6` Point-in-Time (`PIT`) Quarterly `EPS / ROE YoY & Anti-Dilution` filter mode (`Chặng 2B`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PitFundamentalFilterMode {
    /// Pure price-volume (`U1..U5`, `Chặng 2A` anchor — `0` fundamental inputs).
    #[default]
    Off,
    /// Blocks unprofitable/insolvent (`EPS_TTM <= 0` or `ROE <= 0%`) and heavy external-dilution
    /// paper-issuers (`dilution_drag >= 18%` with weak `ROE < 11%`) plus collapsing `DT2` midcaps,
    /// while preserving cyclical `DT1` turnarounds (`SSI`, `HPG`).
    QualityAndAntiDilutionVeto,
    /// Combines `QualityAndAntiDilutionVeto` with `CANSLIM × QMV` rank conviction (`EPS YoY >= +18%`
    /// & `ROE >= 15%` tie-break boost when slots are scarce, contracting-earnings rank penalty, and
    /// `ADD_LO_3` unlock in `2/3` narrow divergence for non-dilutive high-ROE compounders).
    QualityVetoPlusGrowthConviction,
    /// Combines `QualityAndAntiDilutionVeto` with pure `EPS / ROE YoY` slot rank tie-breaking when
    /// multiple setups compete for scarce slots — while keeping `U3` narrow `2/3` `DT2` restrictions
    /// and `ADD_LO_3` leader thresholds 100% strict (`Chặng 5B`).
    QualityVetoPlusPureRankConviction,
    /// Strict `CANSLIM` growth gate (`ROE >= 8%..10%` and `EPS YoY >= -10%..+10%` across non-washout
    /// entries) included as an objective Walk-Forward candidate to test strict growth pruning on VN cycles.
    StrictCanSlimGrowthGate,
}

/// Lightweight Pass-1 per-symbol OHLCV input used by [`AutonomousTraderSim::build_from_two_pass_batches`]
/// to resolve the exact Point-in-Time `DT1/DT2/DT3` universe table and `U4` liquidity promotions in
/// `< 12 MB` RAM before Pass 2 builds indicator tapes (`[P0-08]`).
#[derive(Debug, Clone)]
pub struct AutonomousPitPassInput {
    pub symbol: String,
    pub adjusted_candles: Vec<Candle>,
    pub raw_unadjusted_candles: Vec<Candle>,
}

/// Per-symbol historical OHLCV + Point-in-Time quarterly fundamental input fed into [`AutonomousTraderSim`].
#[derive(Debug, Clone)]
pub struct AutonomousSymbolInput {
    pub ticker: String,
    pub symbol: String,
    pub exchange: String,
    pub venue_limit_pct: f64,
    pub adjusted_candles: Vec<Candle>,
    pub raw_unadjusted_candles: Vec<Candle>,
    pub qmv_real_by_ts: HashMap<i64, QmvRealDailyObs>,
    pub pit_fundamentals: Vec<PitFundamentalObs>,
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

const fn serde_default_partial_tp_50() -> f64 {
    0.50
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
    /// Dry-volume `SMA50` tolerance buffer (`pct`) on the core runner (e.g. `1.2` means `< 1.2%` dip below `SMA50` on `RVol < 0.78` holds if `Medio` Keylevel holds).
    pub core_sma50_dry_vol_buffer_pct: f64,
    /// Fraction of settled shares sold at `2/3` Wave partial profit-lock (`0.25..=0.50`, default `0.50` in WFO winner `CAND_A`).
    #[serde(default = "serde_default_partial_tp_50")]
    pub partial_tp_fraction: f64,
    /// `U1`: Force-liquidate delisted/suspended positions halted `> 90` calendar days regardless of `pending_exit_kind` and record `UniverseRemoval` in `closed_trades`.
    #[serde(default)]
    pub enable_u1_delist_audit: bool,
    /// `U2`: Venue-adaptive ceiling breakout cap (`±5%/±7%/±10%/±15%`) on `S4/S5` + High-Tight-Flag `Node2Reaccum` (`[16%, 32%)` above rising `SMA50`).
    #[serde(default)]
    pub enable_u2_super_stock_breakout: bool,
    /// `U3`: Strict `DT2` `RS` (`||`), anti-extended `SMA50` chase, `DT2` `2/3` narrow-regime playbook filter, and proven-leader `ADD_LO_3` in `2/3`.
    #[serde(default)]
    pub enable_u3_narrow_dt2_and_leader_lo3: bool,
    /// `U4`: Opportunity-cost conditional slot rotation when 100% full + causal intra-quarter `DT3 -> DT2` Top-50 `ADTV_20` 5-session promotion.
    #[serde(default)]
    pub enable_u4_slot_rotation_and_intraday_pit: bool,
    /// `U6`: Point-in-Time (`PIT`) Quarterly `EPS / ROE YoY` (`IAS-33 / VAS-30`) & Anti-Dilution filter mode (`Chặng 2B`).
    #[serde(default)]
    pub u6_pit_fundamental_mode: PitFundamentalFilterMode,
    /// `U7`: Causal narrow pillar-driven `Index-Breadth Divergence` defense (`VNINDEX >= SMA50` while `PIT DT1+DT2` `BBS50` / `median_rs20_pct` / `pct_beating_vni20` diverges, `Chặng 5B`).
    #[serde(default)]
    pub enable_u7_index_breadth_divergence_defense: bool,
    /// `Upg-6` (`Sumi v4.3`): Controls whether extreme washout `S2` (`QmvSafeBottomDiv`, 15y PIT CAGR `-2.28%`)
    /// can open live positions (`false` by default across all live profiles; `true` ONLY in archival `v321_*` benchmarks).
    #[serde(default)]
    pub allow_washout_s2_entries: bool,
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
            max_positions_bull: 8,
            lot_step_shares: 100.0,
            commission_bps: 15.0,
            sell_tax_bps: 10.0,
            slippage_bps: 5.0,
            max_gap_chase_pct: 1.5,
            max_initial_sl_pct: 8.5,
            min_net_pretrade_rr: 1.0,
            breakout_time_stop_bars: Some(4),
            core_sma50_dry_vol_buffer_pct: 1.2,
            partial_tp_fraction: 0.50,
            enable_u1_delist_audit: true,
            enable_u2_super_stock_breakout: true,
            enable_u3_narrow_dt2_and_leader_lo3: true,
            enable_u4_slot_rotation_and_intraday_pit: true,
            u6_pit_fundamental_mode: PitFundamentalFilterMode::QualityVetoPlusPureRankConviction,
            enable_u7_index_breadth_divergence_defense: true,
            allow_washout_s2_entries: false,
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
            partial_tp_fraction: 0.50,
            enable_u1_delist_audit: false,
            enable_u2_super_stock_breakout: false,
            enable_u3_narrow_dt2_and_leader_lo3: false,
            enable_u4_slot_rotation_and_intraday_pit: false,
            u6_pit_fundamental_mode: PitFundamentalFilterMode::Off,
            enable_u7_index_breadth_divergence_defense: false,
            allow_washout_s2_entries: true,
            ..Self::default()
        }
    }

    /// Frozen `v3.2.1+` `CAND_C` reference anchor (`+317.32%`, `MaxDD 22.90%`, `C5 +6.29%`) for progressive `U1..U6` ablation.
    #[must_use]
    pub fn v321_unified_cand_c() -> Self {
        Self {
            dialect: SimMethodologyDialect::UnifiedVnMasterServant,
            routing_mode: PlaybookRoutingMode::DynamicRegimeAndFoxDna,
            max_positions_bull: 10,
            breakout_time_stop_bars: Some(5),
            core_sma50_dry_vol_buffer_pct: 1.2,
            partial_tp_fraction: 0.50,
            enable_u1_delist_audit: false,
            enable_u2_super_stock_breakout: false,
            enable_u3_narrow_dt2_and_leader_lo3: false,
            enable_u4_slot_rotation_and_intraday_pit: false,
            u6_pit_fundamental_mode: PitFundamentalFilterMode::Off,
            enable_u7_index_breadth_divergence_defense: false,
            allow_washout_s2_entries: true,
            ..Self::default()
        }
    }
}

/// Explainable trade-by-trade Vietnamese journal record emitted by [`AutonomousTraderSim`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraderJournalEntry {
    pub seq: usize,
    #[serde(default)]
    pub campaign_id: usize,
    pub date: String,
    pub timestamp: i64,
    #[serde(default)]
    pub signal_bar_ts: Option<i64>,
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
    #[serde(default)]
    pub adj_exec_price: Option<f64>,
    #[serde(default)]
    pub raw_avg_entry_vnd: Option<f64>,
    #[serde(default)]
    pub adj_avg_entry: Option<f64>,
    #[serde(default)]
    pub raw_stop_loss_vnd: Option<f64>,
    #[serde(default)]
    pub adj_stop_loss: Option<f64>,
    #[serde(default)]
    pub raw_target_price_vnd: Option<f64>,
    #[serde(default)]
    pub adj_target_price: Option<f64>,
    #[serde(default)]
    pub adj_sma50_at_bar: Option<f64>,
    pub gross_value_vnd: f64,
    pub fee_and_tax_vnd: f64,
    pub realized_pnl_vnd: Option<f64>,
    pub realized_return_pct: Option<f64>,
    pub cash_after_vnd: f64,
    pub nav_after_vnd: f64,
    pub active_positions_after: usize,
    pub rationale_vi: String,
}

/// Step-function stop-loss ratchet milestone within an [`AutonomousCampaignRecord`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CampaignSlRatchetPoint {
    pub timestamp: i64,
    pub date: String,
    pub adj_stop_loss: f64,
    pub raw_stop_loss_vnd: f64,
    pub label: String,
}

/// Complete lifecycle summary of a single multi-tranche stock campaign (`BUY_LO_1 .. EXIT_ALL` or End-of-Period Open).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutonomousCampaignRecord {
    pub campaign_id: usize,
    pub trade_id: Option<u64>,
    pub ticker: String,
    pub cycle_code: String,
    pub playbook: String,
    pub pit_money_tier: String,
    pub nine_ball_ceiling_at_entry: String,
    pub leading_ball_at_entry: String,
    pub entry_date: String,
    pub entry_timestamp: i64,
    pub exit_date: Option<String>,
    pub exit_timestamp: Option<i64>,
    pub is_open: bool,
    pub bars_held: usize,
    pub max_tranche_reached: u8,
    pub scaled_out_partial: bool,
    pub floor_lock_delays: usize,
    pub adj_initial_entry: f64,
    pub raw_initial_entry_vnd: f64,
    pub adj_avg_entry: f64,
    pub raw_avg_entry_vnd: f64,
    pub adj_initial_sl: f64,
    pub raw_initial_sl_vnd: f64,
    pub adj_target_price: f64,
    pub raw_target_price_vnd: f64,
    pub adj_exit_or_mark_price: f64,
    pub raw_exit_or_mark_price_vnd: f64,
    pub highest_adj_since_entry: f64,
    pub campaign_cost_vnd: f64,
    pub net_pnl_vnd: f64,
    pub return_pct: f64,
    pub r_multiple: Option<f64>,
    pub exit_reason_label: String,
    pub entry_rationale_vi: String,
    pub exit_rationale_vi: Option<String>,
    pub journal_seqs: Vec<usize>,
    pub sl_ratchet_points: Vec<CampaignSlRatchetPoint>,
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

/// Actionable next-session (`T+1` morning `ATO / LO`) order or active `SL Ratchet` monitor
/// emitted at the end of [`AutonomousTraderSim::run`] (`Chặng 3A` — `"Tờ Lệnh Sáng T+1"`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArmedNextSessionOrder {
    pub priority_rank: usize,
    /// `"EXIT_ALL"` | `"RESCUE_CUT_SETTLED"` | `"PARTIAL_TP_50"` | `"T_PLUS_LOCKED_EXIT_ALERT"`
    /// | `"ADD_LO_2"` | `"ADD_LO_3"` | `"BUY_LO_1"` | `"HOLD_SL_RATCHET"`
    pub action_kind: String,
    /// `"BUY"` | `"SELL"` | `"HOLD"`
    pub side: String,
    pub campaign_id: Option<usize>,
    pub signal_date: String,
    pub signal_timestamp: i64,
    pub ticker: String,
    pub exchange: String,
    pub playbook: String,
    pub pit_money_tier: String,
    pub nine_ball_ceiling: String,
    pub leading_ball: String,
    pub tranche_label: String,
    /// `100`-share board-lot rounded order quantity (or held quantity for `HOLD_SL_RATCHET`).
    pub nominal_shares: f64,
    /// Settled (`khả dụng`) shares available to sell on `T+1` morning.
    pub settled_shares_t1: f64,
    /// Total nominal shares currently held (`0` for new `BUY_LO_1`).
    pub total_held_shares: f64,
    /// Reference / Limit order price in nominal `RAW VND` (rounded to VN exchange tick size).
    pub raw_order_price_vnd: f64,
    /// Maximum allowed `ATO` opening fill price (`<= +1.5%` above `raw_order_price_vnd`) for `BUY/ADD` orders.
    pub raw_max_ato_chase_vnd: Option<f64>,
    pub max_gap_chase_pct: f64,
    pub raw_avg_entry_vnd: Option<f64>,
    pub raw_stop_loss_vnd: f64,
    pub raw_target_price_vnd: f64,
    pub adj_order_price: f64,
    pub adj_stop_loss: f64,
    pub adj_target_price: f64,
    pub estimated_gross_vnd: f64,
    pub estimated_fee_tax_vnd: f64,
    pub risk_pct: f64,
    pub net_rr_ratio: f64,
    pub current_return_pct: Option<f64>,
    pub current_r_multiple: Option<f64>,
    pub latest_sl_ratchet_label: Option<String>,
    pub pit_quarter_label: Option<String>,
    pub pit_roe_pct: Option<f64>,
    pub pit_eps_yoy_pct: Option<f64>,
    pub pit_dilution_pct: Option<f64>,
    pub rationale_vi: String,
}

#[inline]
fn vn_tick_step_for_price(raw_vnd: f64, exchange: &str) -> f64 {
    if exchange.eq_ignore_ascii_case("HOSE") {
        if raw_vnd < 10_000.0 {
            10.0
        } else if raw_vnd < 50_000.0 {
            50.0
        } else {
            100.0
        }
    } else {
        100.0
    }
}

#[inline]
fn round_vn_tick_nearest(raw_vnd: f64, exchange: &str) -> f64 {
    if !raw_vnd.is_finite() || raw_vnd <= 0.0 {
        return 0.0;
    }
    let step = vn_tick_step_for_price(raw_vnd, exchange);
    ((raw_vnd / step).round() * step).max(step)
}

#[inline]
fn round_vn_tick_floor(raw_vnd: f64, exchange: &str) -> f64 {
    if !raw_vnd.is_finite() || raw_vnd <= 0.0 {
        return 0.0;
    }
    let step = vn_tick_step_for_price(raw_vnd, exchange);
    ((raw_vnd / step).floor() * step).max(step)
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
    #[serde(default)]
    pub available_cash_t1_vnd: f64,
    #[serde(default)]
    pub latest_nine_ball_ceiling: String,
    #[serde(default)]
    pub latest_leading_ball: String,
    #[serde(default)]
    pub latest_bbs20_pct: f64,
    #[serde(default)]
    pub latest_bbs50_pct: f64,
    #[serde(default)]
    pub latest_median_rs20_pct: f64,
    #[serde(default)]
    pub latest_index_breadth_divergence: bool,
    #[serde(default)]
    pub latest_guard_change_alert: bool,
    #[serde(default)]
    pub latest_dt3_overheat: bool,
    #[serde(default)]
    pub qmv_real_enabled: bool,
    #[serde(default)]
    pub qmv_real_symbol_count: usize,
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
    #[serde(default)]
    pub campaigns: Vec<AutonomousCampaignRecord>,
    #[serde(default)]
    pub armed_next_session_orders: Vec<ArmedNextSessionOrder>,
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
    #[serde(default = "serde_default_partial_tp_50")]
    pub partial_tp_fraction: f64,
    #[serde(default)]
    pub u6_pit_fundamental_mode: PitFundamentalFilterMode,
    #[serde(default)]
    pub enable_u7_index_breadth_divergence_defense: bool,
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

/// Single step in the progressive 6-step quantitative ablation ladder (`B0 -> U1 -> U2 -> U3 -> U4 -> U5`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AblationLadderStepRow {
    pub step_index: usize,
    pub step_id: String,
    pub label_vi: String,
    pub final_nav_vnd: f64,
    pub total_return_pct: f64,
    pub delta_return_vs_prev_pct: f64,
    pub cagr_pct: f64,
    pub max_drawdown_pct: f64,
    pub sharpe_ratio: f64,
    pub calmar_ratio: f64,
    pub profit_factor: f64,
    pub total_closed_trades: usize,
    pub c1_return_pct: f64,
    pub c1_max_dd_pct: f64,
    pub c4_return_pct: f64,
    pub c4_max_dd_pct: f64,
    pub c5_return_pct: f64,
    pub c5_alpha_pct: f64,
    pub dig_2022_buys: usize,
}

/// Complete 6-step progressive ablation audit proving causal incremental contribution of `U1..U5`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AblationLadderReport {
    pub start_date: String,
    pub end_date: String,
    pub initial_cash_vnd: f64,
    pub steps: Vec<AblationLadderStepRow>,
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

#[inline]
fn opt_to_f64(opt: Option<f64>) -> f64 {
    opt.filter(|v| !v.is_nan()).unwrap_or(f64::NAN)
}

#[inline]
fn f64_to_opt(val: f64) -> Option<f64> {
    (!val.is_nan()).then_some(val)
}

const TS_EPOCH_2000_SEC: i64 = 946_684_800;

#[inline]
fn encode_ts_off32(ts_sec: i64) -> i32 {
    (ts_sec - TS_EPOCH_2000_SEC).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

#[inline]
const fn decode_ts_off32(off: i32) -> i64 {
    TS_EPOCH_2000_SEC + (off as i64)
}

const BFLAG_HAS_SMA200: u32 = 1 << 0;
const BFLAG_CLOSE_GE_SMA200: u32 = 1 << 1;
const BFLAG_BB_SP_SPREAD_POS: u32 = 1 << 2;
const BFLAG_BB_TMC_GT_TMA20: u32 = 1 << 3;
const BFLAG_BB_TMC_GE_TMA20: u32 = 1 << 4;
const BFLAG_BB_TMA20_GE_TMA50: u32 = 1 << 5;
const BFLAG_WHITE_BID_FLOOR_LOCKED: u32 = 1 << 6;
const BFLAG_WHITE_ASK_CEILING_LOCKED: u32 = 1 << 7;
const BFLAG_VPA_KILL_GREEN: u32 = 1 << 8;
const BFLAG_RVOL5_GE_1_80: u32 = 1 << 9;
const BFLAG_RVOL5_LE_0_78: u32 = 1 << 10;
const BFLAG_RVOL5_GE_1_05: u32 = 1 << 11;
const BFLAG_VOL_CV25_GT_017: u32 = 1 << 12;
const BFLAG_CLEAN_AWAKENING_ELIGIBLE: u32 = 1 << 13;
const BFLAG_PROMOTED_DT2: u32 = 1 << 14;
const BFLAG_HAS_SMA20: u32 = 1 << 15;
const BFLAG_CLOSE_GE_SMA20: u32 = 1 << 16;
const BFLAG_CLOSE_LT_SMA20: u32 = 1 << 17;
const BFLAG_HAS_SMA50: u32 = 1 << 18;
const BFLAG_CLOSE_GE_SMA50: u32 = 1 << 19;
const BFLAG_AVG_V20_GE_15K: u32 = 1 << 20;

const EFLAG_VPA_KILL_RED: u32 = 1 << 0;
const EFLAG_VPA_SPRING: u32 = 1 << 1;
const EFLAG_VPA_GHOST_BULL: u32 = 1 << 2;
const EFLAG_ZONE_BO_BODY_2_3: u32 = 1 << 3;
const EFLAG_REG_MACD_3BOT_BULL_DIV: u32 = 1 << 4;
const EFLAG_REG_REGULAR_BULL_DIV: u32 = 1 << 5;
const EFLAG_REG_BB15_SECOND_DIP: u32 = 1 << 6;
const EFLAG_REG_ICHI_V7_BEAR_TRAP: u32 = 1 << 7;
const EFLAG_REG_HIDDEN_BULL_DIV: u32 = 1 << 8;
const EFLAG_BB_STATUS_HEALTHY: u32 = 1 << 9;
const EFLAG_BB_Z50_GE_44: u32 = 1 << 10;
const EFLAG_BB_Z50_GE_48: u32 = 1 << 11;
const EFLAG_MEDIO_DIAMOND: u32 = 1 << 12;
const EFLAG_MEDIO_NO_MANS_LAND: u32 = 1 << 13;
const EFLAG_MEDIO_FALSE_BREAK_TRAP: u32 = 1 << 14;
const EFLAG_MEDIO_LATE_PARADOX: u32 = 1 << 15;
const EFLAG_MEDIO_PULLBACK_ENDED: u32 = 1 << 16;
const EFLAG_NUKIDA_WICK_PENALTY: u32 = 1 << 17;
const EFLAG_NUKIDA_FINGER: u32 = 1 << 18;
const EFLAG_NEAR_W200: u32 = 1 << 19;
const EFLAG_LOW_LE_BB15_MID: u32 = 1 << 20;
const EFLAG_HAS_BW_PREV: u32 = 1 << 21;
const EFLAG_BW_PREV_LE_14: u32 = 1 << 22;
const EFLAG_BW_PREV_LE_11: u32 = 1 << 23;
const EFLAG_LEGACY_CYCLE_VETO: u32 = 1 << 24;
const EFLAG_LEGACY_WATERFALL_BLOCKED: u32 = 1 << 25;
const EFLAG_HAS_QMV_REAL: u32 = 1 << 26;
const EFLAG_S8_LEGACY_RETEST: u32 = 1 << 27;
const EFLAG_S8_UNIFIED_RETEST: u32 = 1 << 28;

#[derive(Debug, Clone, Copy)]
struct CompactPitQuarter {
    eps_ttm: f64,
    eps_yoy_pct: f64,
    roe_pct: f64,
    dilution_drag_pct: f64,
    roe_yoy_delta: f64,
    fy: i16,
    fq: u8,
}

impl CompactPitQuarter {
    #[inline]
    fn same_payload(&self, other: &Self) -> bool {
        self.fy == other.fy
            && self.fq == other.fq
            && self.eps_ttm.to_bits() == other.eps_ttm.to_bits()
            && self.eps_yoy_pct.to_bits() == other.eps_yoy_pct.to_bits()
            && self.roe_pct.to_bits() == other.roe_pct.to_bits()
            && self.dilution_drag_pct.to_bits() == other.dilution_drag_pct.to_bits()
            && self.roe_yoy_delta.to_bits() == other.roe_yoy_delta.to_bits()
    }
}

/// 56-byte bit-exact per-bar execution state for [`AutonomousTraderSim`] (`[P0-08]`).
#[derive(Debug, Clone, Copy)]
struct CompactSimBar {
    open: f64,
    high: f64,
    low: f64,
    close: f64,
    raw_close: f64,
    cand_idx: u32,
    flags: u32,
    /// `-1` = no visible BCTC, `-2` = stale/missing BCTC hard veto, `>= 0` = index into `pit_quarters`.
    pit_q_idx: i16,
    bb_stars: u8,
    bb_star_momentum: QmvStarMomentum,
    vpa_state: QmvVpaRegimeState,
    medio_trend: MedioTrendState,
}

impl CompactSimBar {
    #[inline]
    const fn has_flag(&self, mask: u32) -> bool {
        (self.flags & mask) != 0
    }

    #[inline]
    const fn body_top(&self) -> f64 {
        self.open.max(self.close)
    }

    #[inline]
    const fn body_bottom(&self) -> f64 {
        self.open.min(self.close)
    }

    #[inline]
    const fn pit_stale_or_missing_veto(&self) -> bool {
        self.pit_q_idx == -2
    }
}

/// Sparse indicator payload allocated strictly on bars where at least one playbook can fire (`< 4%` of bars).
#[derive(Debug, Clone, Copy)]
struct CompactCandidateExtra {
    sma20: f64,
    sma50: f64,
    sma50_prev5: f64,
    sma20_prev3: f64,
    atr14: f64,
    rvol5: f64,
    ichi_tenkan: f64,
    ichi_kijun: f64,
    ichi_top: f64,
    ichi_bot: f64,
    ichi_top_prev: f64,
    zone_sup_upper: f64,
    zone_sup_mid: f64,
    zone_res_mid: f64,
    medio_imp_kl: f64,
    medio_swing_high: f64,
    medio_borrowed_sl: f64,
    nukida_long_123bo_sl: f64,
    nukida_room_r: f64,
    bull_trap_rate_60: f64,
    eflags: u32,
    zone_support_touches: u16,
    cycle_node: QmvCycleNode,
    cycle_v321_node: QmvCycleNode,
}

impl CompactCandidateExtra {
    #[inline]
    const fn has_eflag(&self, mask: u32) -> bool {
        (self.eflags & mask) != 0
    }
}

const MFLAG_HAS_SMA20: u16 = 1 << 0;
const MFLAG_CLOSE_GE_SMA20: u16 = 1 << 1;
const MFLAG_CLOSE_LT_SMA20: u16 = 1 << 2;
const MFLAG_HAS_SMA50: u16 = 1 << 3;
const MFLAG_CLOSE_GE_SMA50: u16 = 1 << 4;
const MFLAG_HAS_SMA200: u16 = 1 << 5;
const MFLAG_CLOSE_GE_SMA200: u16 = 1 << 6;
const MFLAG_INFLOW: u16 = 1 << 7;
const MFLAG_PENNY_UNDER_10K: u16 = 1 << 8;
const MFLAG_AVG_V20_GE_15K: u16 = 1 << 9;

/// 16-byte (`10 B` in SoA) bit-exact macro-breadth bar retained for non-entry symbols (`[P0-08]`).
#[derive(Debug, Clone, Copy)]
struct CompactMacroBar {
    close: f64,
    mflags: u16,
}

impl CompactMacroBar {
    #[inline]
    fn from_sim_bar(bar: &CompactSimBar) -> Self {
        let mut mflags = 0_u16;
        if bar.has_flag(BFLAG_HAS_SMA20) {
            mflags |= MFLAG_HAS_SMA20;
            if bar.has_flag(BFLAG_CLOSE_GE_SMA20) {
                mflags |= MFLAG_CLOSE_GE_SMA20;
            }
            if bar.has_flag(BFLAG_CLOSE_LT_SMA20) {
                mflags |= MFLAG_CLOSE_LT_SMA20;
            }
        }
        if bar.has_flag(BFLAG_HAS_SMA50) {
            mflags |= MFLAG_HAS_SMA50;
            if bar.has_flag(BFLAG_CLOSE_GE_SMA50) {
                mflags |= MFLAG_CLOSE_GE_SMA50;
            }
        }
        if bar.has_flag(BFLAG_HAS_SMA200) {
            mflags |= MFLAG_HAS_SMA200;
        }
        if bar.has_flag(BFLAG_CLOSE_GE_SMA200) {
            mflags |= MFLAG_CLOSE_GE_SMA200;
        }
        if bar.has_flag(BFLAG_BB_SP_SPREAD_POS)
            || (bar.bb_stars >= 3 && matches!(bar.bb_star_momentum, QmvStarMomentum::TotHon))
        {
            mflags |= MFLAG_INFLOW;
        }
        if QmvPriceTier::from_close_price(bar.raw_close) == QmvPriceTier::PennyUnder10k {
            mflags |= MFLAG_PENNY_UNDER_10K;
        }
        if bar.has_flag(BFLAG_AVG_V20_GE_15K) {
            mflags |= MFLAG_AVG_V20_GE_15K;
        }
        Self {
            close: bar.close,
            mflags,
        }
    }

    #[inline]
    const fn has_mflag(&self, mask: u16) -> bool {
        (self.mflags & mask) != 0
    }
}

struct PagedArena<T> {
    pages: Vec<Vec<T>>,
    page_cap: usize,
}

impl<T: Copy> PagedArena<T> {
    fn with_elem_cap(page_cap: usize) -> Self {
        Self {
            pages: Vec::with_capacity(32),
            page_cap: page_cap.max(4_096),
        }
    }

    fn push_slice(&mut self, slice: &[T]) -> (u16, u32, u32) {
        if slice.is_empty() {
            return (0, 0, 0);
        }
        let need = slice.len();
        let need_new_page = match self.pages.last() {
            None => true,
            Some(last) => last.capacity().saturating_sub(last.len()) < need,
        };
        if need_new_page {
            if let Some(prev) = self.pages.last_mut() {
                prev.shrink_to_fit();
            }
            self.pages.push(Vec::with_capacity(self.page_cap.max(need)));
        }
        let page_idx = (self.pages.len() - 1) as u16;
        let page = self.pages.last_mut().expect("page allocated");
        let start = page.len() as u32;
        page.extend_from_slice(slice);
        (page_idx, start, need as u32)
    }

    fn push_mapped<U, F: FnMut(&U) -> T>(&mut self, src: &[U], mut map_fn: F) -> (u16, u32, u32) {
        if src.is_empty() {
            return (0, 0, 0);
        }
        let need = src.len();
        let need_new_page = match self.pages.last() {
            None => true,
            Some(last) => last.capacity().saturating_sub(last.len()) < need,
        };
        if need_new_page {
            if let Some(prev) = self.pages.last_mut() {
                prev.shrink_to_fit();
            }
            self.pages.push(Vec::with_capacity(self.page_cap.max(need)));
        }
        let page_idx = (self.pages.len() - 1) as u16;
        let page = self.pages.last_mut().expect("page allocated");
        let start = page.len() as u32;
        for item in src {
            page.push(map_fn(item));
        }
        (page_idx, start, need as u32)
    }

    #[inline]
    fn get_slice(&self, page_idx: u16, start: u32, len: u32) -> &[T] {
        if len == 0 {
            return &[];
        }
        let s = start as usize;
        &self.pages[page_idx as usize][s..s + len as usize]
    }

    fn finish(&mut self) {
        if let Some(last) = self.pages.last_mut() {
            last.shrink_to_fit();
        }
        self.pages.shrink_to_fit();
    }
}

struct ArenaSymbolMeta {
    ticker: String,
    symbol: String,
    venue_limit_pct: f64,
    sector_group: QmvSectorGroup,
    #[allow(dead_code)]
    sector: QmvSector,
    has_any_qmv_real: bool,
    ts_page: u16,
    ts_start: u32,
    ts_len: u32,
    bars_page: u16,
    bars_start: u32,
    bars_len: u32,
    macro_page: u16,
    macro_start: u32,
    macro_len: u32,
    extras_page: u16,
    extras_start: u32,
    extras_len: u32,
    pit_q_page: u16,
    pit_q_start: u32,
    pit_q_len: u32,
}

struct CompactSymbolTape {
    ticker: String,
    symbol: String,
    venue_limit_pct: f64,
    sector_group: QmvSectorGroup,
    #[allow(dead_code)]
    sector: QmvSector,
    has_any_qmv_real: bool,
    ts_sec: Box<[i64]>,
    bars: Box<[CompactSimBar]>,
    volumes: Box<[f64]>,
    macro_bars: Box<[CompactMacroBar]>,
    cand_extras: Box<[CompactCandidateExtra]>,
    pit_quarters: Box<[CompactPitQuarter]>,
}

#[derive(Clone, Copy)]
struct CompactSymbolTapeView<'a> {
    meta: &'a ArenaSymbolMeta,
    ts_off32: &'a [i32],
    bars: &'a [CompactSimBar],
    macro_close: &'a [f64],
    macro_flags: &'a [u16],
    cand_extras: &'a [CompactCandidateExtra],
    pit_quarters: &'a [CompactPitQuarter],
}

impl<'a> std::ops::Deref for CompactSymbolTapeView<'a> {
    type Target = ArenaSymbolMeta;

    #[inline]
    fn deref(&self) -> &Self::Target {
        self.meta
    }
}

impl<'a> CompactSymbolTapeView<'a> {
    #[inline]
    fn ts_at(&self, bi: usize) -> i64 {
        decode_ts_off32(self.ts_off32[bi])
    }

    #[inline]
    fn last_ts(&self) -> Option<i64> {
        self.ts_off32.last().copied().map(decode_ts_off32)
    }

    #[inline]
    fn bar_idx_at(&self, ts: i64) -> Option<usize> {
        self.ts_off32.binary_search(&encode_ts_off32(ts)).ok()
    }

    #[inline]
    fn partition_point_le(&self, ts: i64) -> usize {
        let key = encode_ts_off32(ts);
        self.ts_off32.partition_point(|&o| o <= key)
    }

    #[inline]
    fn pit_quarter_at(&self, bi: usize) -> Option<&'a CompactPitQuarter> {
        let q = self.bars[bi].pit_q_idx;
        if q >= 0 {
            self.pit_quarters.get(q as usize)
        } else {
            None
        }
    }

    #[inline]
    fn sma20_at(&self, bi: usize) -> Option<f64> {
        let bar = &self.bars[bi];
        if bar.cand_idx != u32::MAX {
            return f64_to_opt(self.cand_extras[bar.cand_idx as usize].sma20);
        }
        (bi >= 19 && bar.has_flag(BFLAG_HAS_SMA20))
            .then(|| self.bars[bi - 19..=bi].iter().map(|b| b.close).sum::<f64>() / 20.0)
    }

    #[inline]
    fn sma50_at(&self, bi: usize) -> Option<f64> {
        let bar = &self.bars[bi];
        if bar.cand_idx != u32::MAX {
            return f64_to_opt(self.cand_extras[bar.cand_idx as usize].sma50);
        }
        (bi >= 49 && bar.has_flag(BFLAG_HAS_SMA50))
            .then(|| self.bars[bi - 49..=bi].iter().map(|b| b.close).sum::<f64>() / 50.0)
    }
}

impl CompactSymbolTape {
    #[allow(clippy::too_many_lines)]
    fn build(
        mut inp: AutonomousSymbolInput,
        universe_has_pit_bctc: bool,
        retain_volumes: bool,
    ) -> Option<Self> {
        let sym_up = inp.symbol.trim().to_ascii_uppercase();
        if sym_up.is_empty()
            || sym_up == "E1VFVN30"
            || sym_up.starts_with("FUE")
            || sym_up.starts_with("FUC")
            || sym_up.starts_with("VFMVF")
            || sym_up.contains("INDEX")
            || sym_up.starts_with("VN30")
            || matches!(
                sym_up.as_str(),
                "VN100" | "VNXALL" | "VNX50" | "VNMID" | "VNSML" | "VNFINLEAD" | "VNDIAMOND"
            )
        {
            return None;
        }
        if inp.adjusted_candles.len() < 30 {
            return None;
        }
        let mut adj = std::mem::take(&mut inp.adjusted_candles);
        for b in &mut adj {
            b.timestamp = norm_ts_sec(b.timestamp);
        }
        adj.sort_by_key(|b| b.timestamp);
        adj.dedup_by_key(|b| b.timestamp);
        let n = adj.len();
        if n < 30 {
            return None;
        }

        let mut raw_sorted = std::mem::take(&mut inp.raw_unadjusted_candles);
        for b in &mut raw_sorted {
            b.timestamp = norm_ts_sec(b.timestamp);
        }
        raw_sorted.sort_by_key(|b| b.timestamp);
        raw_sorted.dedup_by_key(|b| b.timestamp);

        let mut ts_sec = Vec::with_capacity(n);
        let mut raw_close_aligned = Vec::with_capacity(n);
        let mut raw_high_aligned = Vec::with_capacity(n);
        let mut raw_low_aligned = Vec::with_capacity(n);

        for b in &adj {
            ts_sec.push(b.timestamp);
            if !raw_sorted.is_empty() {
                let r_pos = raw_sorted.partition_point(|r| r.timestamp <= b.timestamp);
                if r_pos > 0 && raw_sorted[r_pos - 1].timestamp == b.timestamp {
                    let rb = &raw_sorted[r_pos - 1];
                    raw_close_aligned.push(norm_vnd(rb.close));
                    raw_high_aligned.push(norm_vnd(rb.high));
                    raw_low_aligned.push(norm_vnd(rb.low));
                } else if r_pos > 0 {
                    let rc = norm_vnd(raw_sorted[r_pos - 1].close);
                    let scale = if b.close > 0.0 { rc / b.close } else { 1.0 };
                    raw_close_aligned.push(rc);
                    raw_high_aligned.push((b.high * scale).max(1.0));
                    raw_low_aligned.push((b.low * scale).max(1.0));
                } else {
                    raw_close_aligned.push(norm_vnd(b.close));
                    raw_high_aligned.push(norm_vnd(b.high));
                    raw_low_aligned.push(norm_vnd(b.low));
                }
            } else {
                raw_close_aligned.push(norm_vnd(b.close));
                raw_high_aligned.push(norm_vnd(b.high));
                raw_low_aligned.push(norm_vnd(b.low));
            }
        }
        drop(raw_sorted);

        let venue_limit_pct = inp.venue_limit_pct.max(0.07);
        let closes: Vec<f64> = adj.iter().map(|c| c.close).collect();
        let sma20 = compute_sma_slices(&closes, 20);
        let sma50 = compute_sma_slices(&closes, 50);
        let sma200 = compute_sma_slices(&closes, 200);
        let ema200 = compute_ema_slices(&closes, 200);
        let ema600 = compute_ema_slices(&closes, 600);
        let atr14 = compute_atr(&adj, 14);
        let bb15 = compute_bollinger_slices(&closes, 15, 1.5);
        let bb20 = compute_bollinger_slices(&closes, 20, 2.0);
        drop(closes);
        let bb20_bw_pct: Vec<Option<f64>> = (0..n)
            .map(|i| {
                let (u, m, l) = (bb20.upper[i]?, bb20.middle[i]?, bb20.lower[i]?);
                (m > 0.0).then_some(((u - l) / m) * 100.0)
            })
            .collect();

        let mut prior_hi15 = vec![None; n];
        let mut prior_hi20 = vec![None; n];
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
        let cycle_v321 = compute_qmv_smart_money_cycle_with_htf(&adj, false);
        let reg_div = compute_qmv_regime_ribbon_div(&adj);
        let (mut bb_series, _) =
            compute_qmv_blackbox_v2_for_symbol(Some(&inp.symbol), &adj, inp.venue_limit_pct);
        let mut has_qmv_real = vec![false; n];
        let mut has_any_qmv_real = false;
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
                    has_any_qmv_real = true;
                }
            }
        }
        drop(inp.qmv_real_by_ts);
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
        let mut bo_events: Vec<(usize, bool)> = Vec::new();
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

        let mut clean_awakening_eligible = vec![false; n];
        let mut roll_vol20 = 0.0_f64;
        for i in 0..n {
            let v_i = adj[i].volume.max(0.0);
            roll_vol20 += v_i;
            if i >= 20 {
                let old_v = adj[i - 20].volume.max(0.0);
                roll_vol20 = (roll_vol20 - old_v).max(0.0);
            }
            let win_len = (i + 1).min(20) as f64;
            let avg_v20 = roll_vol20 / win_len;
            if i >= 55
                && raw_close_aligned[i] >= 10_000.0
                && vol_cv_25[i] > 0.17
                && avg_v20 >= 25_000.0
            {
                let dormant_pump_shell = if i >= 80 {
                    let prior_slice = &adj[i.saturating_sub(140)..i - 20];
                    let prior_avg_v = prior_slice.iter().map(|b| b.volume.max(0.0)).sum::<f64>()
                        / (prior_slice.len().max(1) as f64);
                    prior_avg_v < 25_000.0 && avg_v20 >= prior_avg_v.max(1_000.0) * 8.0
                } else {
                    false
                };
                let pinned_cnt = adj[i - 19..=i]
                    .iter()
                    .filter(|b| b.close > 0.0 && (b.high - b.low).abs() <= b.close * 0.004)
                    .count();
                clean_awakening_eligible[i] = !dormant_pump_shell && pinned_cnt < 7;
            }
        }

        // Deduplicated Point-in-Time quarterly fundamental snapshots (`<= ~68` unique quarters/symbol)
        let mut pit_q_indices = vec![-1_i16; n];
        let mut pit_quarters: Vec<CompactPitQuarter> = Vec::new();
        let first_listed_ts = adj[0].timestamp;

        if !inp.pit_fundamentals.is_empty() {
            let mut sorted_funda = std::mem::take(&mut inp.pit_fundamentals);
            for f in &mut sorted_funda {
                f.public_visible_ts = norm_ts_sec(f.public_visible_ts);
            }
            sorted_funda.sort_by_key(|f| (f.fiscal_year, f.fiscal_quarter));
            sorted_funda.dedup_by_key(|f| (f.fiscal_year, f.fiscal_quarter));
            pit_quarters.reserve(sorted_funda.len());

            for (i, b) in adj.iter().enumerate() {
                let bar_ts = b.timestamp;
                let mut latest_idx: Option<usize> = None;
                for (fi, f) in sorted_funda.iter().enumerate().rev() {
                    if f.public_visible_ts <= bar_ts {
                        latest_idx = Some(fi);
                        break;
                    }
                }
                let Some(li) = latest_idx else {
                    if universe_has_pit_bctc
                        && bar_ts >= crate::fox_dna::FULL_PIT_BCTC_ERA_START_SEC
                        && bar_ts.saturating_sub(first_listed_ts) > 280 * 86_400
                    {
                        pit_q_indices[i] = -2;
                    }
                    continue;
                };
                let cur_f = &sorted_funda[li];
                let (q_end_m, q_end_d) = match cur_f.fiscal_quarter {
                    1 => (3, 31),
                    2 => (6, 30),
                    3 => (9, 30),
                    _ => (12, 31),
                };
                let period_end_sec =
                    days_from_civil(cur_f.fiscal_year, q_end_m, q_end_d).saturating_mul(86_400);
                if bar_ts > period_end_sec.saturating_add(280 * 86_400) {
                    if bar_ts >= crate::fox_dna::FULL_PIT_BCTC_ERA_START_SEC {
                        pit_q_indices[i] = -2;
                    }
                    continue;
                }
                let dilution_drag_pct = if let Some(d) = cur_f.dilution_pct {
                    d.max(0.0)
                } else if let (Some(np_g), Some(eps_g)) =
                    (cur_f.net_profit_yoy_pct, cur_f.eps_yoy_pct)
                    && eps_g > -99.5
                    && np_g < 499.9
                {
                    (((1.0 + np_g * 0.01) / (1.0 + eps_g * 0.01) - 1.0) * 100.0).max(0.0)
                } else {
                    0.0
                };
                let mut roe_yoy_delta = None;
                if let Some(cur_roe) = cur_f.roe_pct {
                    for pf in sorted_funda[..li].iter().rev() {
                        if pf.fiscal_year == cur_f.fiscal_year - 1
                            && pf.fiscal_quarter == cur_f.fiscal_quarter
                            && pf.public_visible_ts <= bar_ts
                        {
                            if let Some(prev_roe) = pf.roe_pct {
                                roe_yoy_delta = Some(cur_roe - prev_roe);
                            }
                            break;
                        }
                    }
                }
                let pq = CompactPitQuarter {
                    eps_ttm: opt_to_f64(cur_f.eps_ttm),
                    eps_yoy_pct: opt_to_f64(cur_f.eps_yoy_pct),
                    roe_pct: opt_to_f64(cur_f.roe_pct),
                    dilution_drag_pct,
                    roe_yoy_delta: opt_to_f64(roe_yoy_delta),
                    fy: cur_f.fiscal_year as i16,
                    fq: cur_f.fiscal_quarter,
                };
                let q_idx = if let Some((pos, last_pq)) = pit_quarters
                    .len()
                    .checked_sub(1)
                    .map(|p| (p, &pit_quarters[p]))
                    && last_pq.same_payload(&pq)
                {
                    pos
                } else if let Some(pos) = pit_quarters.iter().position(|x| x.same_payload(&pq)) {
                    pos
                } else {
                    let pos = pit_quarters.len();
                    pit_quarters.push(pq);
                    pos
                };
                if q_idx <= i16::MAX as usize {
                    pit_q_indices[i] = q_idx as i16;
                }
            }
        } else if universe_has_pit_bctc {
            for (i, b) in adj.iter().enumerate() {
                if b.timestamp >= crate::fox_dna::FULL_PIT_BCTC_ERA_START_SEC
                    && b.timestamp.saturating_sub(first_listed_ts) > 280 * 86_400
                {
                    pit_q_indices[i] = -2;
                }
            }
        }

        let mut bars = Vec::with_capacity(n);
        let mut cand_extras: Vec<CompactCandidateExtra> = Vec::with_capacity((n / 20).max(8));

        for i in 0..n {
            let b = &adj[i];
            let bb = &bb_series.bars[i];
            let vp = &vpa[i];
            let mp = &medio[i];
            let rvol5 = vp.rvol_sma5.unwrap_or(1.0);
            let mut flags = 0_u32;
            if let Some(s20) = sma20[i].filter(|v| !v.is_nan()) {
                flags |= BFLAG_HAS_SMA20;
                if b.close >= s20 {
                    flags |= BFLAG_CLOSE_GE_SMA20;
                }
                if b.close < s20 {
                    flags |= BFLAG_CLOSE_LT_SMA20;
                }
            }
            if let Some(s50) = sma50[i].filter(|v| !v.is_nan()) {
                flags |= BFLAG_HAS_SMA50;
                if b.close >= s50 {
                    flags |= BFLAG_CLOSE_GE_SMA50;
                }
            }
            if let Some(s200) = sma200[i] {
                flags |= BFLAG_HAS_SMA200;
                if b.close >= s200 {
                    flags |= BFLAG_CLOSE_GE_SMA200;
                }
            }
            if bb.sp_spread > 0.0 {
                flags |= BFLAG_BB_SP_SPREAD_POS;
            }
            if bb.tmc > bb.tma20 {
                flags |= BFLAG_BB_TMC_GT_TMA20;
            }
            if bb.tmc >= bb.tma20 {
                flags |= BFLAG_BB_TMC_GE_TMA20;
            }
            if bb.tma20 >= bb.tma50 {
                flags |= BFLAG_BB_TMA20_GE_TMA50;
            }
            let prev_c_floor = if i > 0 { adj[i - 1].close } else { b.open };
            if is_white_bid_floor_locked(
                b,
                prev_c_floor,
                raw_high_aligned[i],
                raw_low_aligned[i],
                raw_close_aligned[i],
                venue_limit_pct,
                rvol5,
            ) {
                flags |= BFLAG_WHITE_BID_FLOOR_LOCKED;
            }
            let prev_c_ceil = adj[i.saturating_sub(1)].close;
            if is_white_ask_ceiling_locked(
                b,
                prev_c_ceil,
                raw_high_aligned[i],
                raw_low_aligned[i],
                raw_close_aligned[i],
                venue_limit_pct,
            ) {
                flags |= BFLAG_WHITE_ASK_CEILING_LOCKED;
            }
            if vp.kill_green {
                flags |= BFLAG_VPA_KILL_GREEN;
            }
            if rvol5 >= 1.8 {
                flags |= BFLAG_RVOL5_GE_1_80;
            }
            if rvol5 <= 0.78 {
                flags |= BFLAG_RVOL5_LE_0_78;
            }
            if rvol5 >= 1.05 {
                flags |= BFLAG_RVOL5_GE_1_05;
            }
            if vol_cv_25[i] > 0.17 {
                flags |= BFLAG_VOL_CV25_GT_017;
            }
            if clean_awakening_eligible[i] {
                flags |= BFLAG_CLEAN_AWAKENING_ELIGIBLE;
            }
            if i >= 20
                && (adj[i - 20..i]
                    .iter()
                    .map(|c| c.volume.max(0.0))
                    .sum::<f64>()
                    / 20.0)
                    >= 15_000.0
            {
                flags |= BFLAG_AVG_V20_GE_15K;
            }

            let cand_eligible = i >= 55
                && vol_cv_25[i] > 0.17
                && raw_close_aligned[i] >= 10_000.0
                && sma20[i].is_some()
                && sma50[i].is_some()
                && (adj[i - 20..=i]
                    .iter()
                    .map(|c| c.volume.max(0.0))
                    .sum::<f64>()
                    / 21.0)
                    >= 20_000.0;

            let cand_idx = if cand_eligible {
                let zn = &zones[i];
                let rg = &reg_div[i];
                let np = &nukida[i];
                let prev_vp = &vpa[i - 1];
                let prev_bar = &adj[i - 1];
                let mut eflags = 0_u32;
                if vp.kill_red {
                    eflags |= EFLAG_VPA_KILL_RED;
                }
                if vp.spring {
                    eflags |= EFLAG_VPA_SPRING;
                }
                if vp.ghost_merged.is_some_and(|g| {
                    matches!(
                        g.merged_class,
                        QmvVnCandleClass::OneThirdTopBull | QmvVnCandleClass::MarubozuBull
                    )
                }) {
                    eflags |= EFLAG_VPA_GHOST_BULL;
                }
                if zn.breakout_body_2_3 {
                    eflags |= EFLAG_ZONE_BO_BODY_2_3;
                }
                if rg.macd_three_bottom_bull_div {
                    eflags |= EFLAG_REG_MACD_3BOT_BULL_DIV;
                }
                if rg.regular_bull_div {
                    eflags |= EFLAG_REG_REGULAR_BULL_DIV;
                }
                if rg.bb15_2_second_dip_buy {
                    eflags |= EFLAG_REG_BB15_SECOND_DIP;
                }
                if rg.ichimoku_v7_bear_trap_buy {
                    eflags |= EFLAG_REG_ICHI_V7_BEAR_TRAP;
                }
                if rg.hidden_bull_div {
                    eflags |= EFLAG_REG_HIDDEN_BULL_DIV;
                }
                if matches!(
                    bb.bb_status,
                    QmvBbStatus::TienKhoe | QmvBbStatus::TienDuyTri
                ) {
                    eflags |= EFLAG_BB_STATUS_HEALTHY;
                }
                if bb.z50_safe_t20 >= 44.0 {
                    eflags |= EFLAG_BB_Z50_GE_44;
                }
                if bb.z50_safe_t20 >= 48.0 {
                    eflags |= EFLAG_BB_Z50_GE_48;
                }
                if mp.diamond_confluence {
                    eflags |= EFLAG_MEDIO_DIAMOND;
                }
                if mp.in_no_mans_land {
                    eflags |= EFLAG_MEDIO_NO_MANS_LAND;
                }
                if mp.false_break_trap {
                    eflags |= EFLAG_MEDIO_FALSE_BREAK_TRAP;
                }
                if mp.late_trend_paradox_warning {
                    eflags |= EFLAG_MEDIO_LATE_PARADOX;
                }
                if mp.pullback_ended_trigger {
                    eflags |= EFLAG_MEDIO_PULLBACK_ENDED;
                }
                if np.wick_sweep_penalty {
                    eflags |= EFLAG_NUKIDA_WICK_PENALTY;
                }
                if np.is_finger_pattern {
                    eflags |= EFLAG_NUKIDA_FINGER;
                }
                if ema600[i]
                    .or(ema200[i])
                    .is_some_and(|we| b.low >= 0.78 * we && b.close <= 1.10 * we)
                {
                    eflags |= EFLAG_NEAR_W200;
                }
                if bb15.middle[i].is_some_and(|mid15| b.low <= mid15 * 1.008) {
                    eflags |= EFLAG_LOW_LE_BB15_MID;
                }
                if let Some(bw_prev) = bb20_bw_pct[i - 1] {
                    eflags |= EFLAG_HAS_BW_PREV;
                    if bw_prev <= 14.0 {
                        eflags |= EFLAG_BW_PREV_LE_14;
                    }
                    if bw_prev <= 11.0 {
                        eflags |= EFLAG_BW_PREV_LE_11;
                    }
                }
                if legacy_cycle_veto[i] {
                    eflags |= EFLAG_LEGACY_CYCLE_VETO;
                }
                if legacy_waterfall_kl_blocked[i] {
                    eflags |= EFLAG_LEGACY_WATERFALL_BLOCKED;
                }
                if has_qmv_real[i] {
                    eflags |= EFLAG_HAS_QMV_REAL;
                }
                if (i.saturating_sub(14)..i.saturating_sub(2)).any(|k| {
                    prior_hi15[k].is_some_and(|h15| {
                        adj[k].close > h15 && vpa[k].rvol_sma5.unwrap_or(0.0) >= 1.20
                    })
                }) {
                    eflags |= EFLAG_S8_LEGACY_RETEST;
                }
                let prev_dry = prev_vp.rvol_sma5.unwrap_or(1.0) <= 0.85
                    || prev_vp.vpa_state == QmvVpaRegimeState::TietCung2A2
                    || vp.spring;
                if prev_dry
                    && (i.saturating_sub(12)..i.saturating_sub(2)).any(|k| {
                        prior_hi20[k].is_some_and(|bo_lvl| {
                            adj[k].close > bo_lvl
                                && vpa[k].rvol_sma5.unwrap_or(0.0) >= 1.30
                                && (k + 1..i).all(|m| adj[m].close >= bo_lvl * 0.985)
                                && b.low.min(prev_bar.low) <= bo_lvl * 1.028
                                && b.close > bo_lvl
                        })
                    })
                {
                    eflags |= EFLAG_S8_UNIFIED_RETEST;
                }

                let nukida_long_123bo_sl = match np.active_123bo {
                    Some(pat) if pat.direction == NukidaDirection::Long => pat.stop_loss,
                    _ => f64::NAN,
                };
                let ma20_v = sma20[i].unwrap_or(b.close);
                let ma50_v = sma50[i].unwrap_or(b.close);
                let can_s2 = (eflags & EFLAG_NEAR_W200) != 0
                    && b.close > b.open
                    && (vp.kill_red || vp.spring)
                    && (eflags
                        & (EFLAG_REG_MACD_3BOT_BULL_DIV
                            | EFLAG_REG_REGULAR_BULL_DIV
                            | EFLAG_REG_BB15_SECOND_DIP))
                        != 0;
                let hard_non_s2_veto = vp.vpa_state == QmvVpaRegimeState::DistOnWayDown
                    || (matches!(
                        cycle[i].node,
                        QmvCycleNode::Node6Breakdown | QmvCycleNode::Node8MarkdownPanic
                    ) && matches!(
                        cycle_v321[i].node,
                        QmvCycleNode::Node6Breakdown | QmvCycleNode::Node8MarkdownPanic
                    ))
                    || (mp.trend == MedioTrendState::Downtrend
                        && !(b.close > ma20_v && ma20_v >= ma50_v));
                let any_playbook_possible = can_s2
                    || (!hard_non_s2_veto && {
                        let can_s10 = !nukida_long_123bo_sl.is_nan()
                            && (eflags & EFLAG_MEDIO_FALSE_BREAK_TRAP) == 0
                            && np.room_to_opp_r >= 1.25
                            && b.close >= ma50_v * 0.99
                            && (rvol5 >= 1.05 || (eflags & EFLAG_NUKIDA_FINGER) != 0);
                        let can_s3 = if let (Some(tk), Some(kj), Some(top), Some(top_p)) =
                            (ichi.tenkan[i], ichi.kijun[i], ichi_top[i], ichi_top[i - 1])
                        {
                            b.close > ma50_v
                                && ((prev_bar.close <= top_p
                                    && b.close > top
                                    && tk >= kj
                                    && rvol5 >= 1.15)
                                    || ((eflags & EFLAG_REG_ICHI_V7_BEAR_TRAP) != 0
                                        && b.close > top
                                        && b.close > b.open))
                        } else {
                            false
                        };
                        let can_s4 = b.close > ma20_v
                            && ma20_v > ma50_v
                            && b.close > b.open
                            && (flags & BFLAG_BB_TMC_GT_TMA20) != 0
                            && (eflags & EFLAG_BB_Z50_GE_48) != 0
                            && rvol5 >= 1.20;
                        let can_s5 = if b.close > ma20_v
                            && ma20_v >= ma50_v
                            && (eflags & EFLAG_HAS_BW_PREV) != 0
                            && rvol5 >= 1.30
                            && ((eflags & EFLAG_BW_PREV_LE_14) != 0
                                || prev_vp.vpa_state == QmvVpaRegimeState::TietCung2A2)
                        {
                            let hi15 = adj[i - 15..i]
                                .iter()
                                .fold(f64::NEG_INFINITY, |a, c| a.max(c.high));
                            prev_bar.close <= hi15 && b.close > hi15
                        } else {
                            false
                        };
                        let can_s8 = b.close > ma50_v
                            && b.close >= ma20_v * 0.985
                            && b.close > b.open
                            && b.close > prev_bar.close
                            && (prev_vp.vpa_state == QmvVpaRegimeState::TietCung2A2
                                || vp.spring
                                || vp.kill_red)
                            && (eflags & (EFLAG_S8_LEGACY_RETEST | EFLAG_S8_UNIFIED_RETEST)) != 0;
                        let can_s9_or_s7 = mp.trend == MedioTrendState::Uptrend
                            && (eflags & EFLAG_MEDIO_FALSE_BREAK_TRAP) == 0
                            && b.close >= ma50_v
                            && ((eflags & EFLAG_MEDIO_PULLBACK_ENDED) != 0
                                || ((eflags & EFLAG_MEDIO_DIAMOND) != 0
                                    && (vp.spring || vp.kill_red))
                                || (b.close > b.open
                                    && (((eflags & EFLAG_LOW_LE_BB15_MID) != 0
                                        && (eflags
                                            & (EFLAG_REG_HIDDEN_BULL_DIV
                                                | EFLAG_REG_BB15_SECOND_DIP))
                                            != 0)
                                        || ((eflags & EFLAG_REG_BB15_SECOND_DIP) != 0
                                            && (vp.spring
                                                || vp.kill_red
                                                || (eflags & EFLAG_REG_HIDDEN_BULL_DIV) != 0)))));
                        let can_s1 = b.close >= ma50_v * 0.97
                            && zn.support_touches <= 2
                            && zn.support_zone_upper.is_some_and(|su| b.low <= su * 1.012)
                            && (vp.spring || vp.kill_red || (eflags & EFLAG_VPA_GHOST_BULL) != 0)
                            && b.close > b.open;
                        can_s10 || can_s3 || can_s4 || can_s5 || can_s8 || can_s9_or_s7 || can_s1
                    });
                if any_playbook_possible {
                    let s20_cur = opt_to_f64(sma20[i]);
                    let s50_cur = opt_to_f64(sma50[i]);
                    let s50_p5 = sma50[i.saturating_sub(5)]
                        .filter(|v| !v.is_nan())
                        .unwrap_or(s50_cur);
                    let s20_p3 = sma20[i.saturating_sub(3)]
                        .filter(|v| !v.is_nan())
                        .unwrap_or(s20_cur);
                    let idx = cand_extras.len() as u32;
                    cand_extras.push(CompactCandidateExtra {
                        sma20: s20_cur,
                        sma50: s50_cur,
                        sma50_prev5: s50_p5,
                        sma20_prev3: s20_p3,
                        atr14: opt_to_f64(atr14[i]),
                        rvol5,
                        ichi_tenkan: opt_to_f64(ichi.tenkan[i]),
                        ichi_kijun: opt_to_f64(ichi.kijun[i]),
                        ichi_top: opt_to_f64(ichi_top[i]),
                        ichi_bot: opt_to_f64(ichi_bot[i]),
                        ichi_top_prev: opt_to_f64(ichi_top[i - 1]),
                        zone_sup_upper: opt_to_f64(zn.support_zone_upper),
                        zone_sup_mid: opt_to_f64(zn.support_zone_mid),
                        zone_res_mid: opt_to_f64(zn.resistance_zone_mid),
                        medio_imp_kl: opt_to_f64(mp.imp_keylevel),
                        medio_swing_high: opt_to_f64(mp.swing_high),
                        medio_borrowed_sl: opt_to_f64(mp.borrowed_tight_sl),
                        nukida_long_123bo_sl,
                        nukida_room_r: np.room_to_opp_r,
                        bull_trap_rate_60: bull_trap_rate_60[i],
                        eflags,
                        zone_support_touches: u16::from(zn.support_touches),
                        cycle_node: cycle[i].node,
                        cycle_v321_node: cycle_v321[i].node,
                    });
                    idx
                } else {
                    u32::MAX
                }
            } else {
                u32::MAX
            };

            bars.push(CompactSimBar {
                open: b.open,
                high: b.high,
                low: b.low,
                close: b.close,
                raw_close: raw_close_aligned[i],
                cand_idx,
                flags,
                pit_q_idx: pit_q_indices[i],
                bb_stars: bb.stars,
                bb_star_momentum: bb.star_momentum,
                vpa_state: vp.vpa_state,
                medio_trend: mp.trend,
            });
        }
        let volumes = if retain_volumes {
            adj.iter()
                .map(|b| b.volume)
                .collect::<Vec<_>>()
                .into_boxed_slice()
        } else {
            Box::new([])
        };

        let (sector_group, sector) = resolve_vn_sector_and_group(&inp.symbol);
        Some(Self {
            ticker: inp.ticker,
            symbol: sym_up,
            venue_limit_pct,
            sector_group,
            sector,
            has_any_qmv_real,
            ts_sec: ts_sec.into_boxed_slice(),
            bars: bars.into_boxed_slice(),
            volumes,
            macro_bars: Box::new([]),
            cand_extras: cand_extras.into_boxed_slice(),
            pit_quarters: pit_quarters.into_boxed_slice(),
        })
    }

    /// Lightweight macro-breadth builder for permanent-`DT3` symbols (`0` `DT1/DT2` quarters and
    /// `0` `BFLAG_PROMOTED_DT2` bars across `2010 → 2026`), skipping 11 unused entry indicators
    /// (`Ichimoku`, `Zones`, `Cycle`, `RegDiv`, `Medio`, `Nukida`, `Bollinger`, `EMA200/600`, `ATR14`, `VPA`)
    /// while preserving 100% bit-exact `CompactMacroBar` (`24 B/bar`) breadth telemetry (`[P0-08]`).
    fn build_macro_only(mut inp: AutonomousSymbolInput) -> Option<Self> {
        let sym_up = normalize_eligible_equity_symbol(&inp.symbol)?;
        if inp.adjusted_candles.len() < 30 {
            return None;
        }
        let mut adj = std::mem::take(&mut inp.adjusted_candles);
        for b in &mut adj {
            b.timestamp = norm_ts_sec(b.timestamp);
        }
        adj.sort_by_key(|b| b.timestamp);
        adj.dedup_by_key(|b| b.timestamp);
        let n = adj.len();
        if n < 30 {
            return None;
        }
        drop(inp.pit_fundamentals);

        let mut raw_sorted = std::mem::take(&mut inp.raw_unadjusted_candles);
        for b in &mut raw_sorted {
            b.timestamp = norm_ts_sec(b.timestamp);
        }
        raw_sorted.sort_by_key(|b| b.timestamp);
        raw_sorted.dedup_by_key(|b| b.timestamp);

        let mut ts_sec = Vec::with_capacity(n);
        let mut raw_close_aligned = Vec::with_capacity(n);
        for b in &adj {
            ts_sec.push(b.timestamp);
            if !raw_sorted.is_empty() {
                let r_pos = raw_sorted.partition_point(|r| r.timestamp <= b.timestamp);
                if r_pos > 0 {
                    raw_close_aligned.push(norm_vnd(raw_sorted[r_pos - 1].close));
                } else {
                    raw_close_aligned.push(norm_vnd(b.close));
                }
            } else {
                raw_close_aligned.push(norm_vnd(b.close));
            }
        }
        drop(raw_sorted);

        let venue_limit_pct = inp.venue_limit_pct.max(0.07);
        let closes: Vec<f64> = adj.iter().map(|c| c.close).collect();
        let sma20 = compute_sma_slices(&closes, 20);
        let sma50 = compute_sma_slices(&closes, 50);
        let sma200 = compute_sma_slices(&closes, 200);
        drop(closes);

        let (mut bb_series, _) =
            compute_qmv_blackbox_v2_for_symbol(Some(&inp.symbol), &adj, inp.venue_limit_pct);
        let mut has_any_qmv_real = false;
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
                    has_any_qmv_real = true;
                }
            }
        }
        drop(inp.qmv_real_by_ts);

        let mut macro_bars = Vec::with_capacity(n);
        for i in 0..n {
            let b = &adj[i];
            let bb = &bb_series.bars[i];
            let mut mflags = 0_u16;
            if let Some(s20) = sma20[i].filter(|v| !v.is_nan()) {
                mflags |= MFLAG_HAS_SMA20;
                if b.close >= s20 {
                    mflags |= MFLAG_CLOSE_GE_SMA20;
                }
                if b.close < s20 {
                    mflags |= MFLAG_CLOSE_LT_SMA20;
                }
            }
            if let Some(s50) = sma50[i].filter(|v| !v.is_nan()) {
                mflags |= MFLAG_HAS_SMA50;
                if b.close >= s50 {
                    mflags |= MFLAG_CLOSE_GE_SMA50;
                }
            }
            if let Some(s200) = sma200[i].filter(|v| !v.is_nan()) {
                mflags |= MFLAG_HAS_SMA200;
                if b.close >= s200 {
                    mflags |= MFLAG_CLOSE_GE_SMA200;
                }
            }
            if bb.sp_spread > 0.0
                || (bb.stars >= 3 && matches!(bb.star_momentum, QmvStarMomentum::TotHon))
            {
                mflags |= MFLAG_INFLOW;
            }
            if QmvPriceTier::from_close_price(raw_close_aligned[i]) == QmvPriceTier::PennyUnder10k {
                mflags |= MFLAG_PENNY_UNDER_10K;
            }
            if i >= 20
                && (adj[i - 20..i]
                    .iter()
                    .map(|c| c.volume.max(0.0))
                    .sum::<f64>()
                    / 20.0)
                    >= 15_000.0
            {
                mflags |= MFLAG_AVG_V20_GE_15K;
            }
            macro_bars.push(CompactMacroBar {
                close: b.close,
                mflags,
            });
        }

        let (sector_group, sector) = resolve_vn_sector_and_group(&inp.symbol);
        Some(Self {
            ticker: inp.ticker,
            symbol: sym_up,
            venue_limit_pct,
            sector_group,
            sector,
            has_any_qmv_real,
            ts_sec: ts_sec.into_boxed_slice(),
            bars: Box::new([]),
            volumes: Box::new([]),
            macro_bars: macro_bars.into_boxed_slice(),
            cand_extras: Box::new([]),
            pit_quarters: Box::new([]),
        })
    }
}

fn normalize_eligible_equity_symbol(raw_symbol: &str) -> Option<String> {
    let sym_up = raw_symbol.trim().to_ascii_uppercase();
    if sym_up.is_empty()
        || sym_up == "E1VFVN30"
        || sym_up.starts_with("FUE")
        || sym_up.starts_with("FUC")
        || sym_up.starts_with("VFMVF")
        || sym_up.contains("INDEX")
        || sym_up.starts_with("VN30")
        || matches!(
            sym_up.as_str(),
            "VN100" | "VNXALL" | "VNX50" | "VNMID" | "VNSML" | "VNFINLEAD" | "VNDIAMOND"
        )
    {
        return None;
    }
    Some(sym_up)
}

fn is_bo_cung_candles(bars: &[Candle]) -> bool {
    if bars.len() < 25 {
        return false;
    }
    let win = &bars[bars.len() - 25..];
    let mut vols = [0.0_f64; 25];
    for (idx, b) in win.iter().enumerate() {
        vols[idx] = if b.volume.is_finite() {
            b.volume.max(0.0)
        } else {
            0.0
        };
    }
    let mean_v = vols.iter().sum::<f64>() / 25.0;
    if mean_v <= 1.0 {
        return false;
    }
    let var_v = vols
        .iter()
        .map(|v| {
            let d = v - mean_v;
            d * d
        })
        .sum::<f64>()
        / 25.0;
    let vol_cv_20 = var_v.sqrt() / mean_v;

    let mut pegged_bars = 0usize;
    let mut long_wick_tiny_body = 0usize;
    for i in 1..win.len() {
        let prev_c = win[i - 1].close.max(1e-6);
        let curr = &win[i];
        let chg_pct = ((curr.close - prev_c).abs() / prev_c) * 100.0;
        let body_pct = ((curr.close - curr.open).abs() / prev_c) * 100.0;
        let range_pct = ((curr.high - curr.low).max(0.0) / prev_c) * 100.0;
        if chg_pct <= 0.28 {
            pegged_bars += 1;
        }
        if range_pct >= 1.6 && body_pct <= 0.25 {
            long_wick_tiny_body += 1;
        }
    }
    let denom = (win.len() - 1) as f64;
    let peg_close_ratio = pegged_bars as f64 / denom;
    let wick_peg_ratio = long_wick_tiny_body as f64 / denom;

    let cv_score = ((0.30 - vol_cv_20) / 0.22).clamp(0.0, 1.0) * 55.0;
    let peg_score = ((peg_close_ratio - 0.35) / 0.40).clamp(0.0, 1.0) * 35.0;
    let wick_score = (wick_peg_ratio / 0.35).clamp(0.0, 1.0) * 25.0;
    let score_0_100 = (cv_score + peg_score + wick_score).clamp(0.0, 100.0);
    (vol_cv_20 <= 0.16 && peg_close_ratio >= 0.45)
        || (vol_cv_20 <= 0.22 && peg_close_ratio >= 0.62)
        || score_0_100 >= 62.0
}

fn is_bo_cung_compact(bars: &[CompactSimBar], volumes: &[f64]) -> bool {
    if bars.len() < 25 || volumes.len() < bars.len() {
        return false;
    }
    let win = &bars[bars.len() - 25..];
    let v_win = &volumes[bars.len() - 25..bars.len()];
    let mut vols = [0.0_f64; 25];
    for (idx, &v) in v_win.iter().enumerate() {
        vols[idx] = if v.is_finite() { v.max(0.0) } else { 0.0 };
    }
    let mean_v = vols.iter().sum::<f64>() / 25.0;
    if mean_v <= 1.0 {
        return false;
    }
    let var_v = vols
        .iter()
        .map(|v| {
            let d = v - mean_v;
            d * d
        })
        .sum::<f64>()
        / 25.0;
    let vol_cv_20 = var_v.sqrt() / mean_v;

    let mut pegged_bars = 0usize;
    let mut long_wick_tiny_body = 0usize;
    for i in 1..win.len() {
        let prev_c = win[i - 1].close.max(1e-6);
        let curr = &win[i];
        let chg_pct = ((curr.close - prev_c).abs() / prev_c) * 100.0;
        let body_pct = ((curr.close - curr.open).abs() / prev_c) * 100.0;
        let range_pct = ((curr.high - curr.low).max(0.0) / prev_c) * 100.0;
        if chg_pct <= 0.28 {
            pegged_bars += 1;
        }
        if range_pct >= 1.6 && body_pct <= 0.25 {
            long_wick_tiny_body += 1;
        }
    }
    let denom = (win.len() - 1) as f64;
    let peg_close_ratio = pegged_bars as f64 / denom;
    let wick_peg_ratio = long_wick_tiny_body as f64 / denom;

    let cv_score = ((0.30 - vol_cv_20) / 0.22).clamp(0.0, 1.0) * 55.0;
    let peg_score = ((peg_close_ratio - 0.35) / 0.40).clamp(0.0, 1.0) * 35.0;
    let wick_score = (wick_peg_ratio / 0.35).clamp(0.0, 1.0) * 25.0;
    let score_0_100 = (cv_score + peg_score + wick_score).clamp(0.0, 100.0);
    (vol_cv_20 <= 0.16 && peg_close_ratio >= 0.45)
        || (vol_cv_20 <= 0.22 && peg_close_ratio >= 0.62)
        || score_0_100 >= 62.0
}

fn build_pit_table_from_compact_tapes(
    tapes: &[CompactSymbolTape],
    config: PitQuarterConfig,
) -> PitQuarterlyUniverseTable {
    let mut min_ts = i64::MAX;
    let mut max_ts = i64::MIN;
    for tp in tapes {
        if let Some(&first) = tp.ts_sec.first() {
            min_ts = min_ts.min(first);
        }
        if let Some(&last) = tp.ts_sec.last() {
            max_ts = max_ts.max(last);
        }
    }
    if min_ts >= max_ts || min_ts == i64::MAX {
        return PitQuarterlyUniverseTable {
            config,
            snapshots: Vec::new(),
        };
    }

    let (start_year, start_month, _) = crate::data::civil_from_days(min_ts.div_euclid(86_400));
    let (end_year, end_month, _) = crate::data::civil_from_days(max_ts.div_euclid(86_400));
    let start_q = ((start_month.saturating_sub(1)) / 3 + 1).clamp(1, 4) as u8;
    let end_q = ((end_month.saturating_sub(1)) / 3 + 1).clamp(1, 4) as u8;

    let lookback = config.lookback_sessions.max(5);
    let min_active = config.min_active_sessions.max(1).min(lookback);
    let staleness_window_secs = 95_i64 * 86_400;

    let mut snapshots = Vec::new();
    let mut cur_y = start_year;
    let mut cur_q = start_q;

    while (cur_y, cur_q) <= (end_year, end_q) {
        let q_month = u32::from((cur_q - 1) * 3 + 1);
        let q_start_ts = days_from_civil(cur_y, q_month, 1) * 86_400;
        let active_floor_ts = q_start_ts - staleness_window_secs;
        let mut raw_entries: Vec<PitSymbolTierEntry> = Vec::new();

        for tp in tapes {
            if tp.symbol.is_empty() || tp.sector_group == QmvSectorGroup::MarketIndex {
                continue;
            }
            let ts_sl = &tp.ts_sec;
            let bar_sl = &tp.bars;
            let vol_sl = &tp.volumes;
            let adj_end = ts_sl.partition_point(|&ts| ts < q_start_ts);
            if adj_end < min_active {
                continue;
            }
            let last_adj_ts = ts_sl[adj_end - 1];
            if last_adj_ts < active_floor_ts {
                continue;
            }
            let recent_active = (0..adj_end)
                .rev()
                .take(lookback)
                .filter(|&i| ts_sl[i] >= active_floor_ts && vol_sl[i] > 0.0)
                .count();
            if recent_active < min_active {
                continue;
            }

            let win_start = adj_end.saturating_sub(lookback);
            let adj_win = &bar_sl[win_start..adj_end];
            let vol_win = &vol_sl[win_start..adj_end];

            let mut turnover_sum = 0.0_f64;
            let mut vol_sum = 0.0_f64;
            let mut valid_bars = 0_usize;
            let mut last_raw_close_vnd = 0.0_f64;

            for (bar, &raw_vol) in adj_win.iter().zip(vol_win.iter()) {
                let raw_c = norm_vnd(bar.raw_close);
                let vol = if raw_vol.is_finite() && raw_vol >= 0.0 {
                    raw_vol
                } else {
                    0.0
                };
                if raw_c.is_finite() && raw_c > 0.0 {
                    turnover_sum += raw_c * vol;
                    vol_sum += vol;
                    last_raw_close_vnd = raw_c;
                    valid_bars += 1;
                }
            }
            if valid_bars < min_active || last_raw_close_vnd <= 0.0 {
                continue;
            }

            let adtv_60_vnd = turnover_sum / (valid_bars as f64);
            let avg_vol_60 = vol_sum / (valid_bars as f64);
            let dormant_pump_shell = if win_start >= 60 {
                let prior_slice = &vol_sl[win_start.saturating_sub(120)..win_start];
                let prior_avg_vol = prior_slice.iter().map(|v| v.max(0.0)).sum::<f64>()
                    / (prior_slice.len().max(1) as f64);
                prior_avg_vol < 25_000.0 && avg_vol_60 >= prior_avg_vol.max(1_000.0) * 8.0
            } else {
                false
            };
            let pinned_bars = adj_win
                .iter()
                .filter(|b| b.close > 0.0 && (b.high - b.low).abs() <= b.close * 0.004)
                .count();
            let pinned_manipulation = pinned_bars * 100 >= adj_win.len().max(1) * 35;
            let is_bo_cung = is_bo_cung_compact(&bar_sl[..adj_end], &vol_sl[..adj_end])
                || dormant_pump_shell
                || pinned_manipulation;

            raw_entries.push(PitSymbolTierEntry {
                symbol: tp.symbol.clone(),
                sector_group: tp.sector_group,
                sector: tp.sector,
                money_tier: QmvMoneyTier::Dt3,
                liquidity_rank: None,
                adtv_60_vnd,
                avg_vol_60,
                raw_close_vnd: last_raw_close_vnd,
                is_bo_cung,
            });
        }

        if !raw_entries.is_empty() {
            let mut eligible_indices: Vec<usize> = raw_entries
                .iter()
                .enumerate()
                .filter(|(_, e)| {
                    e.raw_close_vnd >= config.min_nominal_price_vnd
                        && !e.is_bo_cung
                        && e.avg_vol_60 >= config.min_avg_volume_shares
                })
                .map(|(i, _)| i)
                .collect();

            eligible_indices.sort_by(|&a, &b| {
                raw_entries[b]
                    .adtv_60_vnd
                    .total_cmp(&raw_entries[a].adtv_60_vnd)
                    .then_with(|| raw_entries[a].symbol.cmp(&raw_entries[b].symbol))
            });

            let mut dt1_symbols = Vec::new();
            let mut dt2_symbols = Vec::new();
            for (zero_rank, idx) in eligible_indices.into_iter().enumerate() {
                let rank_1based = zero_rank + 1;
                raw_entries[idx].liquidity_rank = Some(rank_1based);
                if rank_1based <= config.dt1_top_n {
                    raw_entries[idx].money_tier = QmvMoneyTier::Dt1;
                    dt1_symbols.push(raw_entries[idx].symbol.clone());
                } else if rank_1based <= config.dt2_max_rank {
                    raw_entries[idx].money_tier = QmvMoneyTier::Dt2;
                    dt2_symbols.push(raw_entries[idx].symbol.clone());
                } else {
                    raw_entries[idx].money_tier = QmvMoneyTier::Dt3;
                }
            }

            let active_symbol_count = raw_entries.len();
            let dt3_count =
                active_symbol_count.saturating_sub(dt1_symbols.len() + dt2_symbols.len());
            raw_entries.sort_by(|a, b| a.symbol.cmp(&b.symbol));

            snapshots.push(PitQuarterlyTierSnapshot {
                year: cur_y,
                quarter: cur_q,
                quarter_label: format!("{cur_y}-Q{cur_q}"),
                effective_from_ts: q_start_ts,
                active_symbol_count,
                dt1_symbols,
                dt2_symbols,
                dt3_count,
                entries: raw_entries,
            });
        }

        if cur_q == 4 {
            cur_y += 1;
            cur_q = 1;
        } else {
            cur_q += 1;
        }
    }

    PitQuarterlyUniverseTable { config, snapshots }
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
    bbs50_pct: f64,
    median_rs20_pct: f64,
    index_breadth_divergence: bool,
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
    campaign_id: usize,
    sym_idx: usize,
    playbook: String,
    pit_tier_at_entry: QmvMoneyTier,
    nine_ball_ceiling_at_entry: String,
    leading_ball_at_entry: String,
    entry_date: String,
    entry_ts: i64,
    entry_rationale_vi: String,
    tranches: Vec<PositionTrancheLot>,
    max_tranche_reached: u8,
    adj_initial_entry: f64,
    raw_initial_entry_vnd: f64,
    adj_initial_sl: f64,
    raw_initial_sl_vnd: f64,
    adj_target_price: f64,
    raw_target_price_vnd: f64,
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
    pending_signal_ts: Option<i64>,
    pending_add_tranche: Option<(u8, f64, i64, String)>, // (tranche_no, ref_adj_px, signal_ts, reason)
    journal_seqs: Vec<usize>,
    sl_ratchet_points: Vec<CampaignSlRatchetPoint>,
}

impl ActiveSimPosition {
    fn total_nominal_shares(&self) -> f64 {
        self.tranches
            .iter()
            .map(|t| t.nominal_shares)
            .fold(0.0, |acc, v| acc + v)
    }

    fn total_adj_units(&self) -> f64 {
        self.tranches
            .iter()
            .map(|t| t.adj_units)
            .fold(0.0, |acc, v| acc + v)
    }

    fn settled_nominal_shares(&self, day_idx: usize) -> f64 {
        self.tranches
            .iter()
            .filter(|t| day_idx >= t.unlock_day_idx)
            .map(|t| t.nominal_shares)
            .fold(0.0, |acc, v| acc + v)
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
    signal_bar_ts: i64,
    ref_adj_price: f64,
    adj_stop_loss: f64,
    adj_target_price: f64,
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
///
/// Stores exact-fit per-symbol `Box<[T]>` slices (`~40–180 KB` per symbol) so `xzone_malloc` / Windows
/// heap allocators reuse freed `9-Ball` / `Forensics` / `Screener` blocks in-place (`0` `+220 MB`
/// contiguous `Malloc Large` stacking across back-to-back simulations, `[P0-08]`).
pub struct AutonomousTraderSim {
    vni_candles: Vec<Candle>,
    vni_sma20: Vec<Option<f64>>,
    vni_sma50: Vec<Option<f64>>,
    vni_reg: Vec<crate::indicators::QmvRegimeDivBarPoint>,
    #[allow(dead_code)]
    vni_ts_map: HashMap<i64, usize>,
    tapes: Vec<ArenaSymbolMeta>,
    arena_ts_off32: PagedArena<i32>,
    arena_bars: PagedArena<CompactSimBar>,
    arena_macro_close: PagedArena<f64>,
    arena_macro_flags: PagedArena<u16>,
    arena_cand_extras: PagedArena<CompactCandidateExtra>,
    arena_pit_quarters: PagedArena<CompactPitQuarter>,
    pit_table: PitQuarterlyUniverseTable,
}

impl AutonomousTraderSim {
    #[inline]
    fn tape(&self, sym_idx: usize) -> CompactSymbolTapeView<'_> {
        let meta = &self.tapes[sym_idx];
        CompactSymbolTapeView {
            meta,
            ts_off32: self
                .arena_ts_off32
                .get_slice(meta.ts_page, meta.ts_start, meta.ts_len),
            bars: self
                .arena_bars
                .get_slice(meta.bars_page, meta.bars_start, meta.bars_len),
            macro_close: self.arena_macro_close.get_slice(
                meta.macro_page,
                meta.macro_start,
                meta.macro_len,
            ),
            macro_flags: self.arena_macro_flags.get_slice(
                meta.macro_page,
                meta.macro_start,
                meta.macro_len,
            ),
            cand_extras: self.arena_cand_extras.get_slice(
                meta.extras_page,
                meta.extras_start,
                meta.extras_len,
            ),
            pit_quarters: self.arena_pit_quarters.get_slice(
                meta.pit_q_page,
                meta.pit_q_start,
                meta.pit_q_len,
            ),
        }
    }

    fn push_tape_into_arenas(
        tp: CompactSymbolTape,
        arena_ts_off32: &mut PagedArena<i32>,
        arena_bars: &mut PagedArena<CompactSimBar>,
        arena_macro_close: &mut PagedArena<f64>,
        arena_macro_flags: &mut PagedArena<u16>,
        arena_cand_extras: &mut PagedArena<CompactCandidateExtra>,
        arena_pit_quarters: &mut PagedArena<CompactPitQuarter>,
    ) -> ArenaSymbolMeta {
        let (ts_page, ts_start, ts_len) =
            arena_ts_off32.push_mapped(&tp.ts_sec, |&ts| encode_ts_off32(ts));
        let (bars_page, bars_start, bars_len) = arena_bars.push_slice(&tp.bars);
        let (macro_page, macro_start, macro_len) =
            arena_macro_close.push_mapped(&tp.macro_bars, |mb| mb.close);
        let (mp_f, ms_f, _) = arena_macro_flags.push_mapped(&tp.macro_bars, |mb| mb.mflags);
        debug_assert_eq!((macro_page, macro_start), (mp_f, ms_f));
        let (extras_page, extras_start, extras_len) = arena_cand_extras.push_slice(&tp.cand_extras);
        let (pit_q_page, pit_q_start, pit_q_len) = arena_pit_quarters.push_slice(&tp.pit_quarters);

        ArenaSymbolMeta {
            ticker: tp.ticker,
            symbol: tp.symbol,
            venue_limit_pct: tp.venue_limit_pct,
            sector_group: tp.sector_group,
            sector: tp.sector,
            has_any_qmv_real: tp.has_any_qmv_real,
            ts_page,
            ts_start,
            ts_len,
            bars_page,
            bars_start,
            bars_len,
            macro_page,
            macro_start,
            macro_len,
            extras_page,
            extras_start,
            extras_len,
            pit_q_page,
            pit_q_start,
            pit_q_len,
        }
    }

    /// Builds the precomputed causal indicator tapes and Point-in-Time Quarterly `DT1/DT2/DT3` table.
    #[must_use]
    pub fn new(
        vnindex_candles: &[Candle],
        symbols: &[AutonomousSymbolInput],
        pit_cfg: PitQuarterConfig,
    ) -> Self {
        let universe_has_pit_bctc = symbols
            .iter()
            .filter(|s| !s.pit_fundamentals.is_empty())
            .count()
            >= 50;
        let mut pass1_chunks = symbols.chunks(64);
        let mut pass2_chunks = symbols.chunks(64);
        Self::build_from_two_pass_batches(
            vnindex_candles,
            pit_cfg,
            universe_has_pit_bctc,
            symbols.len(),
            || {
                Ok(pass1_chunks.next().map(|sl| {
                    sl.iter()
                        .map(|s| AutonomousPitPassInput {
                            symbol: s.symbol.clone(),
                            adjusted_candles: s.adjusted_candles.clone(),
                            raw_unadjusted_candles: s.raw_unadjusted_candles.clone(),
                        })
                        .collect()
                }))
            },
            || Ok(pass2_chunks.next().map(|sl| sl.to_vec())),
        )
        .expect("in-memory two-pass symbol batches cannot fail")
    }

    /// Two-pass `< 130 MB` streaming builder (`[P0-08]`, 100% bit-exact):
    /// - **Pass 1 (`< 12 MB` RAM):** Resolves the exact Point-in-Time Quarterly `DT1/DT2/DT3` table and
    ///   `U4` `DT3 -> DT2` intra-quarter promotions directly from OHLCV streams without retaining bars.
    /// - **Pass 2 (`Malloc Large` Contiguous Arenas):** Streams permanent-`DT3` symbols straight into
    ///   `24 B` `CompactMacroBar`s (skipping 11 unused entry indicators) and tradable symbols into
    ///   `72 B` `CompactSimBar`s + PIT-pruned `CompactCandidateExtra`s (`0` `Malloc Small` pinning).
    #[allow(clippy::too_many_lines)]
    pub fn build_from_two_pass_batches<F1, F2>(
        vnindex_candles: &[Candle],
        pit_cfg: PitQuarterConfig,
        universe_has_pit_bctc: bool,
        expected_symbols: usize,
        mut pass1_next_batch: F1,
        mut pass2_next_batch: F2,
    ) -> Result<Self, String>
    where
        F1: FnMut() -> Result<Option<Vec<AutonomousPitPassInput>>, String>,
        F2: FnMut() -> Result<Option<Vec<AutonomousSymbolInput>>, String>,
    {
        struct Pass1SymbolSlot {
            symbol: String,
            sector_group: QmvSectorGroup,
            bar_count: usize,
            first_ts: i64,
            last_ts: i64,
            q_start: u32,
            q_len: u32,
            mask_start: u32,
            adtv_start: u32,
            adtv_len: u32,
        }

        let mut vni = vnindex_candles.to_vec();
        for b in &mut vni {
            b.timestamp = norm_ts_sec(b.timestamp);
        }
        vni.sort_by_key(|b| b.timestamp);
        vni.dedup_by_key(|b| b.timestamp);

        let vni_closes: Vec<f64> = vni.iter().map(|b| b.close).collect();
        let vni_sma20 = compute_sma_slices(&vni_closes, 20);
        let vni_sma50 = compute_sma_slices(&vni_closes, 50);
        drop(vni_closes);
        let vni_reg = compute_qmv_regime_ribbon_div(&vni);
        let mut vni_ts_map = HashMap::with_capacity(vni.len());
        for (i, b) in vni.iter().enumerate() {
            vni_ts_map.insert(b.timestamp, i);
        }

        let lookback = pit_cfg.lookback_sessions.max(5);
        let min_active = pit_cfg.min_active_sessions.max(1).min(lookback);
        let staleness_window_secs = 95_i64 * 86_400;
        let vni_mask_words = vni.len().div_ceil(64);

        let cap_syms = expected_symbols.clamp(64, 2_500);
        let mut best_idx_by_sym: HashMap<String, usize> = HashMap::with_capacity(cap_syms);
        let mut slots: Vec<Pass1SymbolSlot> = Vec::with_capacity(cap_syms);
        // Store all Pass-1 slices in contiguous `Malloc Large` (`> 128 KB`, `mach_vm_allocate`) arenas
        // so dropping them before Pass 2 unmaps 100% of Pass-1 pages (`0` pinned `Malloc Small` slabs!):
        let mut p1_quarters: Vec<((i32, u8), PitSymbolTierEntry)> =
            Vec::with_capacity((cap_syms * 40).max(8_192));
        let mut p1_masks: Vec<u64> = Vec::with_capacity((cap_syms * vni_mask_words).max(32_768));
        let mut p1_adtvs: Vec<(u32, bool, f64)> = Vec::with_capacity((cap_syms * 384).max(32_768));
        let mut raw_close_aligned: Vec<f64> = Vec::with_capacity(4_500);
        let mut mask_scratch: Vec<u64> = vec![0_u64; vni_mask_words];

        while let Some(batch) = pass1_next_batch()? {
            for mut inp in batch {
                let Some(sym_up) = normalize_eligible_equity_symbol(&inp.symbol) else {
                    continue;
                };
                if inp.adjusted_candles.len() < 30 {
                    continue;
                }
                let mut adj = std::mem::take(&mut inp.adjusted_candles);
                for b in &mut adj {
                    b.timestamp = norm_ts_sec(b.timestamp);
                }
                adj.sort_by_key(|b| b.timestamp);
                adj.dedup_by_key(|b| b.timestamp);
                let n = adj.len();
                if n < 30 {
                    continue;
                }
                let first_ts = adj[0].timestamp;
                let last_ts = adj[n - 1].timestamp;

                if let Some(&pos) = best_idx_by_sym.get(&sym_up) {
                    let cur = &slots[pos];
                    if (n, last_ts) <= (cur.bar_count, cur.last_ts) {
                        continue;
                    }
                }

                let mut raw_sorted = std::mem::take(&mut inp.raw_unadjusted_candles);
                for b in &mut raw_sorted {
                    b.timestamp = norm_ts_sec(b.timestamp);
                }
                raw_sorted.sort_by_key(|b| b.timestamp);
                raw_sorted.dedup_by_key(|b| b.timestamp);

                raw_close_aligned.clear();
                if raw_close_aligned.capacity() < n {
                    raw_close_aligned.reserve(n - raw_close_aligned.len());
                }
                for b in &adj {
                    if !raw_sorted.is_empty() {
                        let r_pos = raw_sorted.partition_point(|r| r.timestamp <= b.timestamp);
                        if r_pos > 0 {
                            raw_close_aligned.push(norm_vnd(raw_sorted[r_pos - 1].close));
                        } else {
                            raw_close_aligned.push(norm_vnd(b.close));
                        }
                    } else {
                        raw_close_aligned.push(norm_vnd(b.close));
                    }
                }
                drop(raw_sorted);

                let (sector_group, sector) = resolve_vn_sector_and_group(&inp.symbol);
                let q_start = p1_quarters.len() as u32;
                if sector_group != QmvSectorGroup::MarketIndex {
                    let (sy, sm, _) = crate::data::civil_from_days(first_ts.div_euclid(86_400));
                    let (ey, em, _) = crate::data::civil_from_days(
                        last_ts
                            .saturating_add(staleness_window_secs)
                            .div_euclid(86_400),
                    );
                    let mut qy = sy;
                    let mut qq = ((sm.saturating_sub(1)) / 3 + 1).clamp(1, 4) as u8;
                    let end_qq = ((em.saturating_sub(1)) / 3 + 1).clamp(1, 4) as u8;
                    while (qy, qq) <= (ey, end_qq) {
                        let q_month = u32::from((qq - 1) * 3 + 1);
                        let q_start_ts = days_from_civil(qy, q_month, 1) * 86_400;
                        let active_floor_ts = q_start_ts - staleness_window_secs;
                        let adj_end = adj.partition_point(|b| b.timestamp < q_start_ts);
                        if adj_end >= min_active && adj[adj_end - 1].timestamp >= active_floor_ts {
                            let recent_active = (0..adj_end)
                                .rev()
                                .take(lookback)
                                .filter(|&i| {
                                    adj[i].timestamp >= active_floor_ts && adj[i].volume > 0.0
                                })
                                .count();
                            if recent_active >= min_active {
                                let win_start = adj_end.saturating_sub(lookback);
                                let mut turnover_sum = 0.0_f64;
                                let mut vol_sum = 0.0_f64;
                                let mut valid_bars = 0_usize;
                                let mut last_raw_close_vnd = 0.0_f64;
                                for idx_w in win_start..adj_end {
                                    let raw_c = norm_vnd(raw_close_aligned[idx_w]);
                                    let vol = if adj[idx_w].volume.is_finite()
                                        && adj[idx_w].volume >= 0.0
                                    {
                                        adj[idx_w].volume
                                    } else {
                                        0.0
                                    };
                                    if raw_c.is_finite() && raw_c > 0.0 {
                                        turnover_sum += raw_c * vol;
                                        vol_sum += vol;
                                        last_raw_close_vnd = raw_c;
                                        valid_bars += 1;
                                    }
                                }
                                if valid_bars >= min_active && last_raw_close_vnd > 0.0 {
                                    let adtv_60_vnd = turnover_sum / (valid_bars as f64);
                                    let avg_vol_60 = vol_sum / (valid_bars as f64);
                                    let dormant_pump_shell = if win_start >= 60 {
                                        let prior_slice =
                                            &adj[win_start.saturating_sub(120)..win_start];
                                        let prior_avg_vol = prior_slice
                                            .iter()
                                            .map(|b| b.volume.max(0.0))
                                            .sum::<f64>()
                                            / (prior_slice.len().max(1) as f64);
                                        prior_avg_vol < 25_000.0
                                            && avg_vol_60 >= prior_avg_vol.max(1_000.0) * 8.0
                                    } else {
                                        false
                                    };
                                    let adj_win = &adj[win_start..adj_end];
                                    let pinned_bars = adj_win
                                        .iter()
                                        .filter(|b| {
                                            b.close > 0.0
                                                && (b.high - b.low).abs() <= b.close * 0.004
                                        })
                                        .count();
                                    let pinned_manipulation =
                                        pinned_bars * 100 >= adj_win.len().max(1) * 35;
                                    let is_bo_cung = is_bo_cung_candles(&adj[..adj_end])
                                        || dormant_pump_shell
                                        || pinned_manipulation;
                                    p1_quarters.push((
                                        (qy, qq),
                                        PitSymbolTierEntry {
                                            symbol: sym_up.clone(),
                                            sector_group,
                                            sector,
                                            money_tier: QmvMoneyTier::Dt3,
                                            liquidity_rank: None,
                                            adtv_60_vnd,
                                            avg_vol_60,
                                            raw_close_vnd: last_raw_close_vnd,
                                            is_bo_cung,
                                        },
                                    ));
                                }
                            }
                        }
                        if qq == 4 {
                            qy += 1;
                            qq = 1;
                        } else {
                            qq += 1;
                        }
                    }
                }
                let q_len = (p1_quarters.len() as u32).saturating_sub(q_start);

                mask_scratch.fill(0);
                let adtv_start = p1_adtvs.len() as u32;
                let mut roll_turn20 = 0.0_f64;
                let mut roll_vol20 = 0.0_f64;
                for i in 0..n {
                    let mut vol_cv_gt_017 = true;
                    if i >= 25 {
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
                            vol_cv_gt_017 = (var_v.sqrt() / mean_v) > 0.17;
                        }
                    }
                    let v_i = adj[i].volume.max(0.0);
                    roll_turn20 += raw_close_aligned[i] * v_i;
                    roll_vol20 += v_i;
                    if i >= 20 {
                        let old_v = adj[i - 20].volume.max(0.0);
                        roll_turn20 = (roll_turn20 - raw_close_aligned[i - 20] * old_v).max(0.0);
                        roll_vol20 = (roll_vol20 - old_v).max(0.0);
                    }
                    let win_len = (i + 1).min(20) as f64;
                    let avg_v20 = roll_vol20 / win_len;
                    let adtv20 = roll_turn20 / win_len;

                    if let Some(&v_idx) = vni_ts_map.get(&adj[i].timestamp) {
                        mask_scratch[v_idx >> 6] |= 1_u64 << (v_idx & 63);
                        if sector_group != QmvSectorGroup::MarketIndex
                            && raw_close_aligned[i] >= 10_000.0
                            && vol_cv_gt_017
                            && adtv20 > 0.0
                        {
                            let clean_15k = if i >= 55
                                && raw_close_aligned[i] >= 15_000.0
                                && avg_v20 >= 25_000.0
                            {
                                let dormant_pump_shell = if i >= 80 {
                                    let prior_slice = &adj[i.saturating_sub(140)..i - 20];
                                    let prior_avg_v =
                                        prior_slice.iter().map(|b| b.volume.max(0.0)).sum::<f64>()
                                            / (prior_slice.len().max(1) as f64);
                                    prior_avg_v < 25_000.0
                                        && avg_v20 >= prior_avg_v.max(1_000.0) * 8.0
                                } else {
                                    false
                                };
                                let pinned_cnt = adj[i - 19..=i]
                                    .iter()
                                    .filter(|b| {
                                        b.close > 0.0 && (b.high - b.low).abs() <= b.close * 0.004
                                    })
                                    .count();
                                !dormant_pump_shell && pinned_cnt < 7
                            } else {
                                false
                            };
                            p1_adtvs.push((v_idx as u32, clean_15k, adtv20));
                        }
                    }
                }
                let adtv_len = (p1_adtvs.len() as u32).saturating_sub(adtv_start);
                let mask_start = p1_masks.len() as u32;
                p1_masks.extend_from_slice(&mask_scratch);

                let slot_val = Pass1SymbolSlot {
                    symbol: sym_up.clone(),
                    sector_group,
                    bar_count: n,
                    first_ts,
                    last_ts,
                    q_start,
                    q_len,
                    mask_start,
                    adtv_start,
                    adtv_len,
                };
                if let Some(&pos) = best_idx_by_sym.get(&sym_up) {
                    slots[pos] = slot_val;
                } else {
                    best_idx_by_sym.insert(sym_up, slots.len());
                    slots.push(slot_val);
                }
            }
        }
        drop(best_idx_by_sym);
        drop(raw_close_aligned);
        drop(mask_scratch);

        // Assemble `PitQuarterlyUniverseTable` in exact `0..slots.len()` order:
        let mut min_ts = i64::MAX;
        let mut max_ts = i64::MIN;
        for sl in &slots {
            min_ts = min_ts.min(sl.first_ts);
            max_ts = max_ts.max(sl.last_ts);
        }
        let pit_table = if min_ts >= max_ts || min_ts == i64::MAX {
            PitQuarterlyUniverseTable {
                config: pit_cfg,
                snapshots: Vec::new(),
            }
        } else {
            let (start_year, start_month, _) =
                crate::data::civil_from_days(min_ts.div_euclid(86_400));
            let (end_year, end_month, _) = crate::data::civil_from_days(max_ts.div_euclid(86_400));
            let start_q = ((start_month.saturating_sub(1)) / 3 + 1).clamp(1, 4) as u8;
            let end_q = ((end_month.saturating_sub(1)) / 3 + 1).clamp(1, 4) as u8;

            let mut snapshots = Vec::new();
            let mut cur_y = start_year;
            let mut cur_q = start_q;
            while (cur_y, cur_q) <= (end_year, end_q) {
                let q_month = u32::from((cur_q - 1) * 3 + 1);
                let q_start_ts = days_from_civil(cur_y, q_month, 1) * 86_400;
                let mut raw_entries: Vec<PitSymbolTierEntry> = Vec::new();
                for sl in &slots {
                    if sl.symbol.is_empty() || sl.sector_group == QmvSectorGroup::MarketIndex {
                        continue;
                    }
                    let q_sl = &p1_quarters[sl.q_start as usize..(sl.q_start + sl.q_len) as usize];
                    if let Ok(pos) = q_sl.binary_search_by_key(&(cur_y, cur_q), |(yq, _)| *yq) {
                        raw_entries.push(q_sl[pos].1.clone());
                    }
                }
                if !raw_entries.is_empty() {
                    let mut eligible_indices: Vec<usize> = raw_entries
                        .iter()
                        .enumerate()
                        .filter(|(_, e)| {
                            e.raw_close_vnd >= pit_cfg.min_nominal_price_vnd
                                && !e.is_bo_cung
                                && e.avg_vol_60 >= pit_cfg.min_avg_volume_shares
                        })
                        .map(|(i, _)| i)
                        .collect();
                    eligible_indices.sort_by(|&a, &b| {
                        raw_entries[b]
                            .adtv_60_vnd
                            .total_cmp(&raw_entries[a].adtv_60_vnd)
                            .then_with(|| raw_entries[a].symbol.cmp(&raw_entries[b].symbol))
                    });
                    let mut dt1_symbols = Vec::new();
                    let mut dt2_symbols = Vec::new();
                    for (zero_rank, idx) in eligible_indices.into_iter().enumerate() {
                        let rank_1based = zero_rank + 1;
                        raw_entries[idx].liquidity_rank = Some(rank_1based);
                        if rank_1based <= pit_cfg.dt1_top_n {
                            raw_entries[idx].money_tier = QmvMoneyTier::Dt1;
                            dt1_symbols.push(raw_entries[idx].symbol.clone());
                        } else if rank_1based <= pit_cfg.dt2_max_rank {
                            raw_entries[idx].money_tier = QmvMoneyTier::Dt2;
                            dt2_symbols.push(raw_entries[idx].symbol.clone());
                        } else {
                            raw_entries[idx].money_tier = QmvMoneyTier::Dt3;
                        }
                    }
                    let active_symbol_count = raw_entries.len();
                    let dt3_count =
                        active_symbol_count.saturating_sub(dt1_symbols.len() + dt2_symbols.len());
                    raw_entries.sort_by(|a, b| a.symbol.cmp(&b.symbol));
                    dt1_symbols.shrink_to_fit();
                    dt2_symbols.shrink_to_fit();
                    raw_entries.shrink_to_fit();
                    snapshots.push(PitQuarterlyTierSnapshot {
                        year: cur_y,
                        quarter: cur_q,
                        quarter_label: format!("{cur_y}-Q{cur_q}"),
                        effective_from_ts: q_start_ts,
                        active_symbol_count,
                        dt1_symbols,
                        dt2_symbols,
                        dt3_count,
                        entries: raw_entries,
                    });
                }
                if cur_q == 4 {
                    cur_y += 1;
                    cur_q = 1;
                } else {
                    cur_q += 1;
                }
            }
            PitQuarterlyUniverseTable {
                config: pit_cfg,
                snapshots,
            }
        };
        drop(p1_quarters);

        // Resolve causal `U4` `BFLAG_PROMOTED_DT2` timestamps across `vni` (`0..vni.len()`):
        let mut slot_cursors = vec![0_usize; slots.len()];
        let mut top40_streak = vec![0_usize; slots.len()];
        let mut promoted_ts_per_slot: Vec<Vec<i64>> = vec![Vec::new(); slots.len()];
        let mut session_adtvs: Vec<f64> = Vec::with_capacity(slots.len());

        for (v_idx, vb) in vni.iter().enumerate() {
            let v_u32 = v_idx as u32;
            session_adtvs.clear();
            for (s_idx, sl) in slots.iter().enumerate() {
                let adtv_sl =
                    &p1_adtvs[sl.adtv_start as usize..(sl.adtv_start + sl.adtv_len) as usize];
                let mut c = slot_cursors[s_idx];
                while c < adtv_sl.len() && adtv_sl[c].0 < v_u32 {
                    c += 1;
                }
                slot_cursors[s_idx] = c;
                if c < adtv_sl.len() && adtv_sl[c].0 == v_u32 {
                    session_adtvs.push(adtv_sl[c].2);
                }
            }
            if session_adtvs.len() < 15 {
                continue;
            }
            let rank_k = 39.min(session_adtvs.len() / 2);
            session_adtvs.select_nth_unstable_by(rank_k, |a, b| b.total_cmp(a));
            let top40_cutoff = session_adtvs[rank_k];
            let pit_snap = pit_table.snapshot_at(vb.timestamp);

            let mask_word = v_idx >> 6;
            let mask_bit = 1_u64 << (v_idx & 63);
            for (s_idx, sl) in slots.iter().enumerate() {
                if (p1_masks[sl.mask_start as usize + mask_word] & mask_bit) != 0 {
                    let adtv_sl =
                        &p1_adtvs[sl.adtv_start as usize..(sl.adtv_start + sl.adtv_len) as usize];
                    let c = slot_cursors[s_idx];
                    let hit_opt = adtv_sl.get(c).filter(|&&(vi, _, _)| vi == v_u32);
                    let pit_bo_cung = pit_snap
                        .and_then(|s| s.lookup(&sl.symbol))
                        .is_some_and(|e| e.is_bo_cung);
                    if !pit_bo_cung
                        && hit_opt
                            .is_some_and(|&(_, clean_15k, adtv)| clean_15k && adtv >= top40_cutoff)
                    {
                        top40_streak[s_idx] += 1;
                    } else {
                        top40_streak[s_idx] = 0;
                    }
                    if top40_streak[s_idx] >= 15 {
                        promoted_ts_per_slot[s_idx].push(vb.timestamp);
                    }
                }
            }
        }
        drop(slot_cursors);
        drop(top40_streak);
        drop(session_adtvs);
        drop(p1_masks);
        drop(p1_adtvs);

        // Build compact Pass-2 routing plan (`sym_up -> (slot_idx, win_n, win_last_ts, ever_dt12, prom_start, prom_len)`)
        // using a single `p1_promoted_ts` `Malloc Large` arena and immediately release all Pass-1 buffers!
        type SlotPlanEntry = (usize, usize, i64, bool, u32, u32);
        let num_slots = slots.len();
        let snaps = &pit_table.snapshots;
        let mut p1_promoted_ts: Vec<i64> = Vec::with_capacity(32_768);
        let mut slot_plan: HashMap<String, SlotPlanEntry> = HashMap::with_capacity(num_slots);
        for (s_idx, (sl, prom)) in slots.into_iter().zip(promoted_ts_per_slot).enumerate() {
            let ever_dt12 = snaps.iter().any(|s| {
                s.lookup(&sl.symbol)
                    .is_some_and(|e| matches!(e.money_tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2))
            });
            let prom_start = p1_promoted_ts.len() as u32;
            let prom_len = prom.len() as u32;
            p1_promoted_ts.extend_from_slice(&prom);
            slot_plan.insert(
                sl.symbol,
                (
                    s_idx,
                    sl.bar_count,
                    sl.last_ts,
                    ever_dt12,
                    prom_start,
                    prom_len,
                ),
            );
        }

        // Fixed-page `Malloc Large` (`> 128 KB`, `mach_vm_allocate`-backed) arenas eliminate both
        // `Malloc Small` pinning AND large-`Vec` `2x` `realloc` doubling spikes (`[P0-08]`):
        let mut arena_ts_off32 = PagedArena::<i32>::with_elem_cap(524_288);
        let mut arena_bars = PagedArena::<CompactSimBar>::with_elem_cap(32_768);
        let mut arena_macro_close = PagedArena::<f64>::with_elem_cap(262_144);
        let mut arena_macro_flags = PagedArena::<u16>::with_elem_cap(262_144);
        let mut arena_cand_extras = PagedArena::<CompactCandidateExtra>::with_elem_cap(8_192);
        let mut arena_pit_quarters = PagedArena::<CompactPitQuarter>::with_elem_cap(8_192);
        let mut placed_metas: Vec<Option<ArenaSymbolMeta>> = (0..num_slots).map(|_| None).collect();
        let mut snap_dt12_flags = vec![false; snaps.len()];

        while let Some(batch) = pass2_next_batch()? {
            for inp in batch {
                let Some(sym_up) = normalize_eligible_equity_symbol(&inp.symbol) else {
                    continue;
                };
                let Some(&(s_idx, win_n, win_last_ts, ever_dt12, prom_start, prom_len)) =
                    slot_plan.get(&sym_up)
                else {
                    continue;
                };
                if placed_metas[s_idx].is_some() {
                    continue;
                }
                let prom_ts =
                    &p1_promoted_ts[prom_start as usize..(prom_start + prom_len) as usize];

                let built_opt = if !ever_dt12 && prom_ts.is_empty() {
                    CompactSymbolTape::build_macro_only(inp)
                } else {
                    CompactSymbolTape::build(inp, universe_has_pit_bctc, false)
                };
                let Some(mut built) = built_opt else {
                    continue;
                };
                if (
                    built.ts_sec.len(),
                    built.ts_sec.last().copied().unwrap_or(0),
                ) != (win_n, win_last_ts)
                {
                    continue;
                }

                if !built.bars.is_empty() {
                    for (qi, s) in snaps.iter().enumerate() {
                        snap_dt12_flags[qi] = s.lookup(&built.symbol).is_some_and(|e| {
                            matches!(e.money_tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2)
                        });
                    }
                    for &pts in prom_ts {
                        if let Ok(bi) = built.ts_sec.binary_search(&pts) {
                            built.bars[bi].flags |= BFLAG_PROMOTED_DT2;
                        }
                    }
                    let mut kept_extras_cnt = 0_usize;
                    let mut any_tradable_bar = false;
                    let mut q_cur = 0_usize;
                    for (bi, bar) in built.bars.iter().enumerate() {
                        let ts = built.ts_sec[bi];
                        while q_cur + 1 < snaps.len() && snaps[q_cur + 1].effective_from_ts <= ts {
                            q_cur += 1;
                        }
                        let pit_dt12 = !snaps.is_empty()
                            && ts >= snaps[0].effective_from_ts
                            && snap_dt12_flags[q_cur];
                        if pit_dt12 || bar.has_flag(BFLAG_PROMOTED_DT2) {
                            any_tradable_bar = true;
                            if bar.cand_idx != u32::MAX {
                                kept_extras_cnt += 1;
                            }
                        }
                    }
                    if !any_tradable_bar || kept_extras_cnt == 0 {
                        let macro_bars: Vec<CompactMacroBar> = built
                            .bars
                            .iter()
                            .map(CompactMacroBar::from_sim_bar)
                            .collect();
                        built.macro_bars = macro_bars.into_boxed_slice();
                        built.bars = Box::new([]);
                        built.cand_extras = Box::new([]);
                        built.pit_quarters = Box::new([]);
                    } else if kept_extras_cnt < built.cand_extras.len() {
                        let mut new_extras = Vec::with_capacity(kept_extras_cnt);
                        let mut q_cur = 0_usize;
                        for (bi, bar) in built.bars.iter_mut().enumerate() {
                            let ts = built.ts_sec[bi];
                            while q_cur + 1 < snaps.len()
                                && snaps[q_cur + 1].effective_from_ts <= ts
                            {
                                q_cur += 1;
                            }
                            let pit_dt12 = !snaps.is_empty()
                                && ts >= snaps[0].effective_from_ts
                                && snap_dt12_flags[q_cur];
                            if (pit_dt12 || bar.has_flag(BFLAG_PROMOTED_DT2))
                                && bar.cand_idx != u32::MAX
                            {
                                let new_idx = new_extras.len() as u32;
                                new_extras.push(built.cand_extras[bar.cand_idx as usize]);
                                bar.cand_idx = new_idx;
                            } else {
                                bar.cand_idx = u32::MAX;
                            }
                        }
                        built.cand_extras = new_extras.into_boxed_slice();
                    }
                }

                placed_metas[s_idx] = Some(Self::push_tape_into_arenas(
                    built,
                    &mut arena_ts_off32,
                    &mut arena_bars,
                    &mut arena_macro_close,
                    &mut arena_macro_flags,
                    &mut arena_cand_extras,
                    &mut arena_pit_quarters,
                ));
            }
        }
        drop(p1_promoted_ts);
        drop(slot_plan);
        drop(snap_dt12_flags);

        let mut tapes: Vec<ArenaSymbolMeta> = placed_metas.into_iter().flatten().collect();
        tapes.shrink_to_fit();
        arena_ts_off32.finish();
        arena_bars.finish();
        arena_macro_close.finish();
        arena_macro_flags.finish();
        arena_cand_extras.finish();
        arena_pit_quarters.finish();

        Ok(Self {
            vni_candles: vni,
            vni_sma20,
            vni_sma50,
            vni_reg,
            vni_ts_map,
            tapes,
            arena_ts_off32,
            arena_bars,
            arena_macro_close,
            arena_macro_flags,
            arena_cand_extras,
            arena_pit_quarters,
            pit_table,
        })
    }

    /// Streams `AutonomousSymbolInput` in bounded batches (e.g. `64` symbols/chunk), compressing each
    /// symbol immediately into [`CompactSymbolTape`] and packing finalized slices into contiguous arenas.
    pub fn build_from_symbol_batches<F>(
        vnindex_candles: &[Candle],
        pit_cfg: PitQuarterConfig,
        universe_has_pit_bctc: bool,
        expected_symbols: usize,
        mut next_batch: F,
    ) -> Result<Self, String>
    where
        F: FnMut() -> Result<Option<Vec<AutonomousSymbolInput>>, String>,
    {
        let mut vni = vnindex_candles.to_vec();
        for b in &mut vni {
            b.timestamp = norm_ts_sec(b.timestamp);
        }
        vni.sort_by_key(|b| b.timestamp);
        vni.dedup_by_key(|b| b.timestamp);

        let vni_closes: Vec<f64> = vni.iter().map(|b| b.close).collect();
        let vni_sma20 = compute_sma_slices(&vni_closes, 20);
        let vni_sma50 = compute_sma_slices(&vni_closes, 50);
        drop(vni_closes);
        let vni_reg = compute_qmv_regime_ribbon_div(&vni);
        let mut vni_ts_map = HashMap::with_capacity(vni.len());
        for (i, b) in vni.iter().enumerate() {
            vni_ts_map.insert(b.timestamp, i);
        }

        let cap_syms = expected_symbols.min(2_500);
        let mut best_idx_by_sym: HashMap<String, usize> = HashMap::with_capacity(cap_syms);
        let mut tapes: Vec<CompactSymbolTape> = Vec::with_capacity(cap_syms);

        while let Some(batch) = next_batch()? {
            for inp in batch {
                let Some(built) = CompactSymbolTape::build(inp, universe_has_pit_bctc, true) else {
                    continue;
                };
                if let Some(&pos) = best_idx_by_sym.get(&built.symbol) {
                    let cur = &tapes[pos];
                    let cur_key = (cur.bars.len(), cur.ts_sec.last().copied().unwrap_or(0));
                    let new_key = (built.bars.len(), built.ts_sec.last().copied().unwrap_or(0));
                    if new_key > cur_key {
                        tapes[pos] = built;
                    }
                } else {
                    best_idx_by_sym.insert(built.symbol.clone(), tapes.len());
                    tapes.push(built);
                }
            }
        }
        drop(best_idx_by_sym);
        tapes.shrink_to_fit();

        let pit_table = build_pit_table_from_compact_tapes(&tapes, pit_cfg);

        // Causal intra-quarter `DT3 -> DT2` liquidity promotion (`U4`) via streaming 24 KB cursor
        // (`0` 28 MB `per_sym_adtv20` allocation while preserving 100% bit-exact rolling `roll_turn20`):
        #[inline]
        fn advance_adtv20_at(
            bars: &[CompactSimBar],
            vols: &[f64],
            cursor: &mut (usize, f64),
            target_bi: usize,
        ) -> f64 {
            while cursor.0 <= target_bi {
                let i = cursor.0;
                let v_i = vols[i].max(0.0);
                cursor.1 += bars[i].raw_close * v_i;
                if i >= 20 {
                    let old_v = vols[i - 20].max(0.0);
                    cursor.1 = (cursor.1 - bars[i - 20].raw_close * old_v).max(0.0);
                }
                cursor.0 += 1;
            }
            let win_len = (target_bi + 1).min(20) as f64;
            cursor.1 / win_len
        }

        let mut adtv_cursors: Vec<(usize, f64)> = vec![(0, 0.0); tapes.len()];
        let mut top40_streak = vec![0usize; tapes.len()];
        let mut session_adtvs: Vec<f64> = Vec::with_capacity(tapes.len());
        for vb in &vni {
            let ts = vb.timestamp;
            session_adtvs.clear();
            for (s_idx, tp) in tapes.iter().enumerate() {
                if let Ok(bi) = tp.ts_sec.binary_search(&ts)
                    && tp.sector_group != QmvSectorGroup::MarketIndex
                    && tp.bars[bi].raw_close >= 10_000.0
                    && tp.bars[bi].has_flag(BFLAG_VOL_CV25_GT_017)
                {
                    let adtv =
                        advance_adtv20_at(&tp.bars, &tp.volumes, &mut adtv_cursors[s_idx], bi);
                    if adtv > 0.0 {
                        session_adtvs.push(adtv);
                    }
                }
            }
            if session_adtvs.len() < 15 {
                continue;
            }
            let rank_k = 39.min(session_adtvs.len() / 2);
            session_adtvs.select_nth_unstable_by(rank_k, |a, b| b.total_cmp(a));
            let top40_cutoff = session_adtvs[rank_k];
            let pit_snap = pit_table.snapshot_at(ts);
            for (s_idx, tp) in tapes.iter_mut().enumerate() {
                if let Ok(bi) = tp.ts_sec.binary_search(&ts) {
                    let pit_bo_cung = pit_snap
                        .and_then(|s| s.lookup(&tp.symbol))
                        .is_some_and(|e| e.is_bo_cung);
                    if !pit_bo_cung
                        && tp.bars[bi].has_flag(BFLAG_CLEAN_AWAKENING_ELIGIBLE)
                        && tp.bars[bi].raw_close >= 15_000.0
                        && advance_adtv20_at(&tp.bars, &tp.volumes, &mut adtv_cursors[s_idx], bi)
                            >= top40_cutoff
                    {
                        top40_streak[s_idx] += 1;
                    } else {
                        top40_streak[s_idx] = 0;
                    }
                    if top40_streak[s_idx] >= 15 {
                        tp.bars[bi].flags |= BFLAG_PROMOTED_DT2;
                    }
                }
            }
        }
        drop(adtv_cursors);
        drop(top40_streak);
        drop(session_adtvs);

        // Post-PIT exact footprint compaction (`[P0-08]`, 100% bit-exact across all configs/dialects):
        // - Permanent-`DT3` symbols (`0` `DT1/DT2` quarters and `0` `BFLAG_PROMOTED_DT2` bars) can never
        //   enter `evaluate_candidate_at_close` or `ActiveSimPosition`; convert `72 B` `CompactSimBar`
        //   to `24 B` `CompactMacroBar` and release `cand_extras` + `pit_quarters`.
        // - Tradable symbols prune `cand_extras` on bars where the symbol was strictly `DT3` without
        //   `BFLAG_PROMOTED_DT2` (`evaluate_candidate_at_close` always rejects `DT3` before `cand_idx`).
        let snaps = &pit_table.snapshots;
        let mut snap_dt12_flags = vec![false; snaps.len()];
        for tp in &mut tapes {
            for (qi, s) in snaps.iter().enumerate() {
                snap_dt12_flags[qi] = s
                    .lookup(&tp.symbol)
                    .is_some_and(|e| matches!(e.money_tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2));
            }
            let mut any_tradable = false;
            let mut kept_extras_cnt = 0_usize;
            let mut q_cur = 0_usize;
            for (bi, bar) in tp.bars.iter().enumerate() {
                let ts = tp.ts_sec[bi];
                while q_cur + 1 < snaps.len() && snaps[q_cur + 1].effective_from_ts <= ts {
                    q_cur += 1;
                }
                let pit_dt12 =
                    !snaps.is_empty() && ts >= snaps[0].effective_from_ts && snap_dt12_flags[q_cur];
                if pit_dt12 || bar.has_flag(BFLAG_PROMOTED_DT2) {
                    any_tradable = true;
                    if bar.cand_idx != u32::MAX {
                        kept_extras_cnt += 1;
                    }
                }
            }
            if !any_tradable || kept_extras_cnt == 0 {
                let macro_bars: Vec<CompactMacroBar> =
                    tp.bars.iter().map(CompactMacroBar::from_sim_bar).collect();
                tp.macro_bars = macro_bars.into_boxed_slice();
                tp.bars = Box::new([]);
                tp.cand_extras = Box::new([]);
                tp.pit_quarters = Box::new([]);
            } else if kept_extras_cnt < tp.cand_extras.len() {
                let mut new_extras = Vec::with_capacity(kept_extras_cnt);
                let mut q_cur = 0_usize;
                for (bi, bar) in tp.bars.iter_mut().enumerate() {
                    let ts = tp.ts_sec[bi];
                    while q_cur + 1 < snaps.len() && snaps[q_cur + 1].effective_from_ts <= ts {
                        q_cur += 1;
                    }
                    let pit_dt12 = !snaps.is_empty()
                        && ts >= snaps[0].effective_from_ts
                        && snap_dt12_flags[q_cur];
                    if (pit_dt12 || bar.has_flag(BFLAG_PROMOTED_DT2)) && bar.cand_idx != u32::MAX {
                        let new_idx = new_extras.len() as u32;
                        new_extras.push(tp.cand_extras[bar.cand_idx as usize]);
                        bar.cand_idx = new_idx;
                    } else {
                        bar.cand_idx = u32::MAX;
                    }
                }
                tp.cand_extras = new_extras.into_boxed_slice();
            }
        }
        drop(snap_dt12_flags);

        let mut arena_ts_off32 = PagedArena::<i32>::with_elem_cap(524_288);
        let mut arena_bars = PagedArena::<CompactSimBar>::with_elem_cap(32_768);
        let mut arena_macro_close = PagedArena::<f64>::with_elem_cap(262_144);
        let mut arena_macro_flags = PagedArena::<u16>::with_elem_cap(262_144);
        let mut arena_cand_extras = PagedArena::<CompactCandidateExtra>::with_elem_cap(8_192);
        let mut arena_pit_quarters = PagedArena::<CompactPitQuarter>::with_elem_cap(8_192);
        let mut arena_metas = Vec::with_capacity(tapes.len());
        for mut tp in tapes {
            tp.volumes = Box::new([]);
            arena_metas.push(Self::push_tape_into_arenas(
                tp,
                &mut arena_ts_off32,
                &mut arena_bars,
                &mut arena_macro_close,
                &mut arena_macro_flags,
                &mut arena_cand_extras,
                &mut arena_pit_quarters,
            ));
        }
        arena_ts_off32.finish();
        arena_bars.finish();
        arena_macro_close.finish();
        arena_macro_flags.finish();
        arena_cand_extras.finish();
        arena_pit_quarters.finish();

        Ok(Self {
            vni_candles: vni,
            vni_sma20,
            vni_sma50,
            vni_reg,
            vni_ts_map,
            tapes: arena_metas,
            arena_ts_off32,
            arena_bars,
            arena_macro_close,
            arena_macro_flags,
            arena_cand_extras,
            arena_pit_quarters,
            pit_table,
        })
    }

    #[must_use]
    pub const fn pit_universe(&self) -> &PitQuarterlyUniverseTable {
        &self.pit_table
    }

    fn compute_macro_at(
        &self,
        ts_sec: i64,
        vni_idx: usize,
        is_legacy: bool,
        enable_u7: bool,
        allow_washout_s2_entries: bool,
    ) -> DailyMacroSnapshot {
        let mut above20 = 0usize;
        let mut above50 = 0usize;
        let mut above200 = 0usize;
        let mut denom20 = 0usize;
        let mut denom50 = 0usize;
        let mut denom200 = 0usize;
        let mut bbs_rs20_vals: Vec<f64> = Vec::with_capacity(96);
        let mut beating_vni20 = 0usize;

        let vni_c = self.vni_candles[vni_idx].close;
        let vni_c20 = self.vni_candles[vni_idx.saturating_sub(20)].close.max(1e-6);
        let vni_ret20_pct = ((vni_c - vni_c20) / vni_c20) * 100.0;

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

        for sym_idx in 0..self.tapes.len() {
            let tp = self.tape(sym_idx);
            let Some(bi) = tp.bar_idx_at(ts_sec) else {
                continue;
            };
            if bi < 20 {
                continue;
            }
            let tier = pit_snap
                .and_then(|s| s.lookup(&tp.symbol))
                .map_or(QmvMoneyTier::Dt3, |e| e.money_tier);

            let (
                c,
                ret1d,
                ret5d,
                prior_5d,
                avg_v20_ge_15k,
                stk_c20,
                inflow,
                below20,
                is_penny,
                mflags,
            ) = if !tp.macro_close.is_empty() {
                let c = tp.macro_close[bi];
                let mf = tp.macro_flags[bi];
                let prev_c = tp.macro_close[bi - 1].max(1e-6);
                let ret1d = ((c - prev_c) / prev_c) * 100.0;
                let c_lag5 = tp.macro_close[bi.saturating_sub(5)].max(1e-6);
                let ret5d = ((c - c_lag5) / c_lag5) * 100.0;
                let p_end = bi - 1;
                let p_start = p_end.saturating_sub(5);
                let prior_5d = if tp.macro_close[p_start] > 0.0 {
                    ((tp.macro_close[p_end] - tp.macro_close[p_start]) / tp.macro_close[p_start])
                        * 100.0
                } else {
                    0.0
                };
                (
                    c,
                    ret1d,
                    ret5d,
                    prior_5d,
                    (mf & MFLAG_AVG_V20_GE_15K) != 0,
                    tp.macro_close[bi - 20].max(1e-6),
                    (mf & MFLAG_INFLOW) != 0,
                    (mf & MFLAG_CLOSE_LT_SMA20) != 0,
                    (mf & MFLAG_PENNY_UNDER_10K) != 0,
                    mf,
                )
            } else {
                let bar = &tp.bars[bi];
                let mb = CompactMacroBar::from_sim_bar(bar);
                let c = bar.close;
                let prev_c = tp.bars[bi - 1].close.max(1e-6);
                let ret1d = ((c - prev_c) / prev_c) * 100.0;
                let c_lag5 = tp.bars[bi.saturating_sub(5)].close.max(1e-6);
                let ret5d = ((c - c_lag5) / c_lag5) * 100.0;
                let p_end = bi - 1;
                let p_start = p_end.saturating_sub(5);
                let prior_5d = if tp.bars[p_start].close > 0.0 {
                    ((tp.bars[p_end].close - tp.bars[p_start].close) / tp.bars[p_start].close)
                        * 100.0
                } else {
                    0.0
                };
                (
                    c,
                    ret1d,
                    ret5d,
                    prior_5d,
                    mb.has_mflag(MFLAG_AVG_V20_GE_15K),
                    tp.bars[bi - 20].close.max(1e-6),
                    mb.has_mflag(MFLAG_INFLOW),
                    mb.has_mflag(MFLAG_CLOSE_LT_SMA20),
                    mb.has_mflag(MFLAG_PENNY_UNDER_10K),
                    mb.mflags,
                )
            };

            let include_in_bbs = if is_legacy {
                avg_v20_ge_15k
            } else {
                matches!(tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2) && avg_v20_ge_15k
            };
            if include_in_bbs {
                let rs20_pct = ((c - stk_c20) / stk_c20) * 100.0 - vni_ret20_pct;
                bbs_rs20_vals.push(rs20_pct);
                if rs20_pct > 0.0 {
                    beating_vni20 += 1;
                }
                if (mflags & MFLAG_HAS_SMA20) != 0 {
                    denom20 += 1;
                    if (mflags & MFLAG_CLOSE_GE_SMA20) != 0 {
                        above20 += 1;
                    }
                }
                if (mflags & MFLAG_HAS_SMA50) != 0 {
                    denom50 += 1;
                    if (mflags & MFLAG_CLOSE_GE_SMA50) != 0 {
                        above50 += 1;
                    }
                }
                if (mflags & MFLAG_HAS_SMA200) != 0 {
                    denom200 += 1;
                    if (mflags & MFLAG_CLOSE_GE_SMA200) != 0 {
                        above200 += 1;
                    }
                }
            } else if !avg_v20_ge_15k && tier == QmvMoneyTier::Dt3 {
                continue;
            }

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

            if is_penny {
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

        let pct_beating_vni20 = pct(beating_vni20, bbs_rs20_vals.len());
        let median_rs20_pct = if bbs_rs20_vals.is_empty() {
            0.0
        } else {
            let mid = bbs_rs20_vals.len() / 2;
            bbs_rs20_vals.select_nth_unstable_by(mid, |a, b| a.total_cmp(b));
            bbs_rs20_vals[mid]
        };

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

        let has_breadth_sample = bbs_rs20_vals.len() >= 15;
        let index_breadth_divergence = has_breadth_sample
            && vni_uptrend
            && vni_ret20_pct >= 2.0
            && pct_beating_vni20 < 32.0
            && median_rs20_pct <= -3.0;

        let mut ceiling = if denom20 == 0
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

        if !is_legacy && enable_u7 && index_breadth_divergence {
            if ceiling == MarketExposureCeiling::FullThreeThirds {
                ceiling = MarketExposureCeiling::TwoThirds;
            } else if ceiling == MarketExposureCeiling::TwoThirds
                && bbs50 < 48.0
                && median_rs20_pct <= -4.0
            {
                ceiling = MarketExposureCeiling::OneThird;
            }
        }

        let washout_s2_open =
            allow_washout_s2_entries && !guard_change_alert && bbs20 <= 18.0 && bbs50 <= 28.0;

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
            bbs50_pct: bbs50,
            median_rs20_pct,
            index_breadth_divergence,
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
        let tp = self.tape(sym_idx);
        // Hard Domain Gate: NEVER auto-buy DT3 or Bo cung stocks!
        if !matches!(pit_tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2) {
            return None;
        }
        let bar = &tp.bars[bi];
        if bar.cand_idx == u32::MAX {
            return None;
        }
        let ext = &tp.cand_extras[bar.cand_idx as usize];
        let bar_ts = tp.ts_at(bi);
        let prev_bar = &tp.bars[bi - 1];
        let close = bar.close;
        let prev_close = prev_bar.close;
        let atr = f64_to_opt(ext.atr14).unwrap_or(close * 0.02).max(1e-6);
        let ma20 = f64_to_opt(ext.sma20)?;
        let ma50 = f64_to_opt(ext.sma50)?;
        let ma50_prev5 = f64_to_opt(ext.sma50_prev5).unwrap_or(ma50);
        let ma20_prev3 = f64_to_opt(ext.sma20_prev3).unwrap_or(ma20);
        let ma50_rising = ma50 >= ma50_prev5 * 1.001;
        let ma20_rising = ma20 >= ma20_prev3 * 1.001;

        let cy_node = if cfg.enable_u2_super_stock_breakout {
            ext.cycle_node
        } else {
            ext.cycle_v321_node
        };
        let rvol5 = ext.rvol5;
        let bb_stars = bar.bb_stars;
        let mp_trend = bar.medio_trend;
        let vpa_kill_red = ext.has_eflag(EFLAG_VPA_KILL_RED);
        let vpa_spring = ext.has_eflag(EFLAG_VPA_SPRING);

        let is_legacy = cfg.dialect == SimMethodologyDialect::LegacyV321Baseline;

        // 1. Macro CashZero check: only S2 Safe Bottom allowed during extreme washout on DT1!
        if macro_snap.ceiling == MarketExposureCeiling::CashZero {
            if !macro_snap.washout_s2_open || pit_tier != QmvMoneyTier::Dt1 {
                return None;
            }
            let hi_120 = tp.bars[bi.saturating_sub(120)..=bi]
                .iter()
                .fold(f64::NEG_INFINITY, |a, b| a.max(b.high));
            let dd_120 = if hi_120 > 0.0 {
                (hi_120 - bar.low) / hi_120
            } else {
                0.0
            };
            let near_w200 = ext.has_eflag(EFLAG_NEAR_W200);
            let div_ok = ext.has_eflag(EFLAG_REG_MACD_3BOT_BULL_DIV)
                || ext.has_eflag(EFLAG_REG_REGULAR_BULL_DIV)
                || (is_legacy && ext.has_eflag(EFLAG_REG_BB15_SECOND_DIP));
            let trig_ok = (vpa_kill_red || vpa_spring) && (is_legacy || rvol5 >= 1.15);
            let min_dd = if is_legacy { 0.18 } else { 0.25 };
            if dd_120 >= min_dd && near_w200 && div_ok && trig_ok && close > bar.open {
                let sl = (bar.low - 0.35 * atr).max(close * (1.0 - cfg.max_initial_sl_pct * 0.01));
                let one_r = (close - sl).max(close * 0.015);
                return Some(ArmedEntryCandidate {
                    sym_idx,
                    playbook: "S2",
                    pit_tier,
                    signal_bar_ts: bar_ts,
                    ref_adj_price: close,
                    adj_stop_loss: sl,
                    adj_target_price: close + 2.5 * one_r,
                    adj_one_r: one_r,
                    rank_score: 82.0 + f64::from(bb_stars) * 4.0,
                    rationale_vi: format!(
                        "Hoảng loạn cạn kiệt (BBS20={:.0}%), bắt đáy S2 trụ DT1 gần EMA200W + Phân kỳ + Nến đảo chiều",
                        macro_snap.bbs20_pct
                    ),
                });
            }
            return None;
        }

        // 2. Dialect-aware Conflict Resolution (#1..#7):
        let runup_20 = if bi >= 20 && tp.bars[bi - 20].close > 0.0 {
            (close - tp.bars[bi - 20].close) / tp.bars[bi - 20].close
        } else {
            0.0
        };
        let range = (bar.high - bar.low).max(1e-9);
        let is_xmas_climax = if is_legacy {
            runup_20 >= 0.18
                && rvol5 >= 1.70
                && (close <= bar.open || (bar.high - close) >= 0.45 * range)
        } else {
            bar.vpa_state == QmvVpaRegimeState::ChristmasTreeClimax && runup_20 >= 0.35
        };
        if is_xmas_climax
            || (!is_legacy
                && (cy_node == QmvCycleNode::Node5DistributionBox
                    || cy_node == QmvCycleNode::Node4BuyingClimax))
            || bar.vpa_state == QmvVpaRegimeState::DistOnWayDown
        {
            return None;
        }

        // Conflict #1: Node 7 post-breakdown trap vs early Stage-D structural reclaim
        let lo10 = tp.bars[bi.saturating_sub(10)..=bi]
            .iter()
            .fold(f64::INFINITY, |a, b| a.min(b.low));
        let lo30 = tp.bars[bi - 30..bi]
            .iter()
            .fold(f64::INFINITY, |a, b| a.min(b.low));
        let hi20 = tp.bars[bi - 20..bi]
            .iter()
            .fold(f64::NEG_INFINITY, |a, b| a.max(b.high));
        let legacy_strict_node7 = is_legacy
            && (ext.has_eflag(EFLAG_LEGACY_CYCLE_VETO)
                || (close > ma50 && !ma50_rising && lo10 <= lo30 * 1.12));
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
            && (close >= hi20 || mp_trend == MedioTrendState::Uptrend)
            && (bb_stars >= 3 || bar.has_flag(BFLAG_BB_TMC_GE_TMA20))
            && bar.vpa_state != QmvVpaRegimeState::StallingHighVol;

        let blocked_bear_cycle =
            matches!(
                cy_node,
                QmvCycleNode::Node6Breakdown | QmvCycleNode::Node8MarkdownPanic
            ) || (!is_legacy && cy_node == QmvCycleNode::Node7Redistrib && !early_stage_d_reclaim)
                || legacy_strict_node7;
        if blocked_bear_cycle {
            return None;
        }

        // Conflict #2: Medio Downtrend OR-veto vs Master-Servant early Stage-D override
        let mp_imp_kl = f64_to_opt(ext.medio_imp_kl);
        let mp_swing_high = f64_to_opt(ext.medio_swing_high);
        let medio_kl = mp_imp_kl.unwrap_or(ma50);
        let medio_blocking = if is_legacy {
            mp_trend == MedioTrendState::Downtrend || ext.has_eflag(EFLAG_LEGACY_WATERFALL_BLOCKED)
        } else {
            mp_trend == MedioTrendState::Downtrend
                && !(close > ma20
                    && ma20 >= ma50
                    && ma50_rising
                    && close >= medio_kl * 0.98
                    && (bb_stars >= 4 || (bar.has_flag(BFLAG_BB_TMC_GE_TMA20) && rvol5 >= 1.25)))
        };
        if medio_blocking {
            return None;
        }

        // Conflict #3: No-Man's-Land inverted `[0.38..=0.68]` in legacy vs true upper-resistance chase `[0.80..=0.98]`
        let mp_diamond = ext.has_eflag(EFLAG_MEDIO_DIAMOND);
        let eff_no_mans_land = if is_legacy {
            if let (Some(kl), Some(pk)) = (mp_imp_kl, mp_swing_high)
                && pk > kl + 1e-6
            {
                let pos = (close - kl) / (pk - kl);
                (0.38..=0.68).contains(&pos) && !mp_diamond
            } else {
                ext.has_eflag(EFLAG_MEDIO_NO_MANS_LAND)
            }
        } else {
            ext.has_eflag(EFLAG_MEDIO_NO_MANS_LAND)
        };

        // Conflict #4: Nukida `wick_sweep_penalty` falsely punishing bullish lower-wick Spring/Hammer in legacy
        let np_wick_penalty = ext.has_eflag(EFLAG_NUKIDA_WICK_PENALTY);
        let eff_wick_penalty = if is_legacy {
            let legacy_prev_wick = ((prev_bar.high - prev_bar.low) >= 2.4 * atr)
                && ((prev_bar.high - prev_bar.body_top()) >= 1.2 * atr
                    || (prev_bar.body_bottom() - prev_bar.low) >= 1.2 * atr);
            np_wick_penalty || legacy_prev_wick
        } else {
            np_wick_penalty
        };

        // Conflict #6: Offline Proxy 3-star cap on VN30/Banks vs flow confirmation (`tmc >= tma20` / `qmv_real`)
        let flow_healthy = if is_legacy && !ext.has_eflag(EFLAG_HAS_QMV_REAL) {
            bb_stars >= 4
        } else {
            bb_stars >= 3
                || ext.has_eflag(EFLAG_BB_STATUS_HEALTHY)
                || (bar.has_flag(BFLAG_BB_TMC_GE_TMA20) && ext.has_eflag(EFLAG_BB_Z50_GE_44))
        };

        let grp_idx = match tp.sector_group {
            QmvSectorGroup::Group1FinancialLeverage => 0,
            QmvSectorGroup::Group2OperatingCycle => 1,
            _ => 2,
        };
        let sector_bonus = macro_snap.group_heat[grp_idx].clamp(-10.0, 20.0) * 0.5;
        let high_shakeout_dna = ext.bull_trap_rate_60 >= 48.0;
        let fee_drag_pct =
            (cfg.commission_bps * 2.0 + cfg.sell_tax_bps + cfg.slippage_bps * 2.0) * 1e-4;

        let (vni_ret_20, vni_ret_60) = if let Some(&vi) = self.vni_ts_map.get(&bar_ts) {
            let vc = self.vni_candles[vi].close;
            let vc20 = self.vni_candles[vi.saturating_sub(20)].close.max(1e-6);
            let vc60 = self.vni_candles[vi.saturating_sub(60)].close.max(1e-6);
            ((vc - vc20) / vc20, (vc - vc60) / vc60)
        } else {
            (0.0, 0.0)
        };
        let stk_c20 = tp.bars[bi.saturating_sub(20)].close.max(1e-6);
        let stk_c60 = tp.bars[bi.saturating_sub(60)].close.max(1e-6);
        let rs_20 = ((close - stk_c20) / stk_c20) - vni_ret_20;
        let rs_60 = ((close - stk_c60) / stk_c60) - vni_ret_60;
        let hi_120 = tp.bars[bi.saturating_sub(120)..=bi]
            .iter()
            .fold(f64::NEG_INFINITY, |a, b| a.max(b.high));

        let ext50 = if ma50 > 0.0 {
            (close - ma50) / ma50
        } else {
            0.0
        };
        let eff_venue_limit = effective_vn_limit_pct_at(bar_ts, tp.venue_limit_pct);
        let is_high_tight_flag_leader = !is_legacy
            && cfg.enable_u2_super_stock_breakout
            && pit_tier == QmvMoneyTier::Dt1
            && cy_node == QmvCycleNode::Node2Reaccum
            && close >= ma20
            && ma20 >= ma50
            && ma50_rising
            && bb_stars >= 4
            && rs_20 >= 0.06
            && rs_60 >= 0.10
            && ext50 < 0.24;

        if !is_legacy {
            if macro_snap.ceiling == MarketExposureCeiling::OneThird
                && pit_tier != QmvMoneyTier::Dt1
            {
                return None;
            }
            let u7_div_active = cfg.enable_u7_index_breadth_divergence_defense
                && macro_snap.index_breadth_divergence;
            let narrow_divergence_regime =
                !macro_snap.vni_uptrend || macro_snap.bbs20_pct < 55.0 || u7_div_active;
            if close < hi_120 * 0.84 {
                return None;
            }
            if u7_div_active && rs_20 < 0.0 {
                return None;
            }
            if cfg.enable_u3_narrow_dt2_and_leader_lo3 {
                if pit_tier == QmvMoneyTier::Dt2 {
                    if rs_60 < 0.0 || rs_20 < 0.0 {
                        return None;
                    }
                    if ext50 >= 0.12 && !is_high_tight_flag_leader {
                        return None;
                    }
                } else {
                    if narrow_divergence_regime {
                        if rs_60 < 0.01 && rs_20 < 0.02 {
                            return None;
                        }
                    } else if rs_60 < -0.02 && rs_20 < 0.0 {
                        return None;
                    }
                    if ext50 >= 0.18 && !is_high_tight_flag_leader {
                        return None;
                    }
                }
            } else if narrow_divergence_regime {
                if rs_60 < 0.01 && rs_20 < 0.02 {
                    return None;
                }
            } else if rs_60 < -0.02 && rs_20 < 0.0 {
                return None;
            }
        }

        // U6 (Chặng 2B): Point-in-Time (`PIT`) Quarterly `EPS/ROE YoY` (IAS-33 / VAS-30) & Anti-Dilution
        let u6_mode = if is_legacy {
            PitFundamentalFilterMode::Off
        } else {
            cfg.u6_pit_fundamental_mode
        };
        let mut u6_rank_bonus = 0.0_f64;
        let mut u6_compounder_2_3 = false;
        if u6_mode != PitFundamentalFilterMode::Off && bar.pit_stale_or_missing_veto() {
            return None;
        }
        let pit_q_opt = tp.pit_quarter_at(bi);
        if u6_mode != PitFundamentalFilterMode::Off
            && let Some(pq) = pit_q_opt
        {
            let eps_ttm = f64_to_opt(pq.eps_ttm);
            let eps_yoy = f64_to_opt(pq.eps_yoy_pct);
            let roe = f64_to_opt(pq.roe_pct);
            let dil_drag = pq.dilution_drag_pct;
            let roe_delta = f64_to_opt(pq.roe_yoy_delta).unwrap_or(0.0);

            if eps_ttm.is_some_and(|e| e <= 0.0) || roe.is_some_and(|r| r <= 0.0) {
                return None;
            }
            let is_dt1_financial_cap_raise = pit_tier == QmvMoneyTier::Dt1
                && tp.sector_group == QmvSectorGroup::Group1FinancialLeverage;
            let dil_roe_min = if is_dt1_financial_cap_raise {
                6.0
            } else {
                11.0
            };
            if dil_drag >= 20.0
                && roe.unwrap_or(0.0) < dil_roe_min
                && eps_yoy.unwrap_or(-10.0) < 5.0
            {
                return None;
            }
            if pit_tier == QmvMoneyTier::Dt2 {
                if roe.is_some_and(|r| r < 3.5) {
                    return None;
                }
                if eps_yoy.is_some_and(|g| g <= -40.0) && roe.unwrap_or(0.0) < 10.0 {
                    return None;
                }
            }

            if u6_mode == PitFundamentalFilterMode::StrictCanSlimGrowthGate {
                if pit_tier == QmvMoneyTier::Dt2 {
                    if roe.unwrap_or(0.0) < 10.0 || eps_yoy.unwrap_or(-1.0) < 10.0 {
                        return None;
                    }
                } else if roe.unwrap_or(0.0) < 8.0 || eps_yoy.unwrap_or(0.0) < -10.0 {
                    return None;
                }
            }

            if matches!(
                u6_mode,
                PitFundamentalFilterMode::QualityVetoPlusGrowthConviction
                    | PitFundamentalFilterMode::QualityVetoPlusPureRankConviction
                    | PitFundamentalFilterMode::StrictCanSlimGrowthGate
            ) {
                let r_v = roe.unwrap_or(0.0);
                let g_v = eps_yoy.unwrap_or(0.0);
                if r_v >= 20.0 && g_v >= 25.0 && dil_drag < 10.0 && roe_delta >= -1.0 {
                    u6_rank_bonus = 14.0;
                } else if r_v >= 15.0 && g_v >= 18.0 && dil_drag < 10.0 {
                    u6_rank_bonus = 10.0;
                } else if r_v >= 12.0 && g_v >= 10.0 && dil_drag < 12.0 {
                    u6_rank_bonus = 5.0;
                } else if (eps_yoy.is_some_and(|g| g <= -25.0) && r_v < 10.0)
                    || (dil_drag >= 12.0 && r_v < 12.0)
                {
                    u6_rank_bonus = -8.0;
                }
                if u6_mode != PitFundamentalFilterMode::QualityVetoPlusPureRankConviction
                    && r_v >= 16.0
                    && g_v >= 20.0
                    && dil_drag < 8.0
                    && bb_stars >= 4
                    && ext50 < 0.12
                {
                    u6_compounder_2_3 = true;
                }
            }
        }

        let dt2_narrow_2_3_restricted = !is_legacy
            && cfg.enable_u3_narrow_dt2_and_leader_lo3
            && macro_snap.ceiling == MarketExposureCeiling::TwoThirds
            && pit_tier == QmvMoneyTier::Dt2
            && !u6_compounder_2_3;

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
            let rr_pass = if is_legacy {
                let s55 = bi.saturating_sub(55);
                let sup55 = tp.bars[s55..bi]
                    .iter()
                    .fold(f64::INFINITY, |a, b| a.min(b.low));
                let res55 = tp.bars[s55..bi]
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
            let rationale_with_pit = if u6_mode != PitFundamentalFilterMode::Off
                && let Some(pq) = pit_q_opt
            {
                let (fy, fq) = (pq.fy, pq.fq);
                let roe_txt = f64_to_opt(pq.roe_pct)
                    .map(|r| format!("ROE {r:.1}%"))
                    .unwrap_or_else(|| "ROE n/a".to_owned());
                let eps_txt = f64_to_opt(pq.eps_yoy_pct)
                    .map(|g| format!("EPS YoY {g:+.1}%"))
                    .unwrap_or_else(|| "EPS YoY n/a".to_owned());
                let dil_val = pq.dilution_drag_pct;
                format!("{reason} [PIT Q{fq}/{fy}: {roe_txt}, {eps_txt}, Dilution {dil_val:+.1}%]")
            } else {
                reason
            };
            Some(ArmedEntryCandidate {
                sym_idx,
                playbook,
                pit_tier,
                signal_bar_ts: bar_ts,
                ref_adj_price: ref_px,
                adj_stop_loss: sl,
                adj_target_price: eff_target,
                adj_one_r: (ref_px - sl).max(ref_px * 0.015),
                rank_score: base_score
                    + sector_bonus
                    + dt1_rank_bonus
                    + rs_rank_bonus
                    + u6_rank_bonus
                    + net_rr.min(4.0) * 3.0,
                rationale_vi: rationale_with_pit,
            })
        };

        let mp_false_break = ext.has_eflag(EFLAG_MEDIO_FALSE_BREAK_TRAP);
        let np_long_sl = f64_to_opt(ext.nukida_long_123bo_sl);

        // Locked single-playbook ablation modes:
        if cfg.routing_mode == PlaybookRoutingMode::StaticS10Only {
            if let Some(pat_sl) = np_long_sl
                && (mp_trend == MedioTrendState::Uptrend || early_stage_d_reclaim)
                && !mp_false_break
                && !eff_wick_penalty
                && !eff_no_mans_land
                && ext.nukida_room_r >= 1.25
                && close >= ma50 * 0.99
                && rvol5 >= 1.05
            {
                let raw_sl = pat_sl - 0.10 * atr;
                let nukida_r = (close - pat_sl).max(atr);
                let tp_px = close + nukida_r * ext.nukida_room_r.min(4.0);
                return check_rr_and_build(
                    "S10",
                    close,
                    raw_sl,
                    tp_px,
                    75.0 + f64::from(bb_stars) * 4.0,
                    format!(
                        "S10 Tam Hợp 123BO tĩnh (RVol5={rvol5:.2}x, Room={:.2}R, Stars={}★)",
                        ext.nukida_room_r, bb_stars
                    ),
                );
            }
            return None;
        }
        if cfg.routing_mode == PlaybookRoutingMode::StaticS3Only {
            if let (Some(tk), Some(kj), Some(top), Some(top_p)) = (
                f64_to_opt(ext.ichi_tenkan),
                f64_to_opt(ext.ichi_kijun),
                f64_to_opt(ext.ichi_top),
                f64_to_opt(ext.ichi_top_prev),
            ) && close > ma50
                && ((prev_close <= top_p && close > top && tk >= kj && rvol5 >= 1.15)
                    || (ext.has_eflag(EFLAG_REG_ICHI_V7_BEAR_TRAP)
                        && close > top
                        && close > bar.open))
            {
                let raw_sl = kj.min(close - 1.4 * atr);
                let eff_sl = clamp_sl_for_ref(close, raw_sl);
                let tp_px = close + (close - eff_sl).max(1.5 * atr) * 2.2;
                return check_rr_and_build(
                    "S3",
                    close,
                    raw_sl,
                    tp_px,
                    74.0 + f64::from(bb_stars) * 4.0,
                    format!("S3 Ichimoku V7 tĩnh vượt mây Kumo (RVol5={rvol5:.2}x)"),
                );
            }
            return None;
        }

        // Dynamic Multi-Skill Router (`S10, S3, S8, S5, S1, S7, S9, S4`):
        // Priority 1: S10 Tam Hợp 123BO (Medio Uptrend/Stage-D + Nukida Room-to-Left >= 1.25R)
        if let Some(pat_sl) = np_long_sl
            && (mp_trend == MedioTrendState::Uptrend || early_stage_d_reclaim)
            && !mp_false_break
            && !eff_wick_penalty
            && !eff_no_mans_land
            && ext.nukida_room_r >= 1.25
            && flow_healthy
            && close >= ma50 * 0.99
            && (rvol5 >= 1.08 || ext.has_eflag(EFLAG_NUKIDA_FINGER))
        {
            let raw_sl = pat_sl - 0.10 * atr;
            let nukida_r = (close - pat_sl).max(atr);
            let tp_px = close + nukida_r * ext.nukida_room_r.min(4.0);
            if let Some(c) = check_rr_and_build(
                "S10",
                close,
                raw_sl,
                tp_px,
                84.0 + f64::from(bb_stars) * 4.0,
                format!(
                    "Tam Hợp S10 (123BO {:.0} + Room {:.2}R + Dòng tiền {}★ + RVol5={rvol5:.2}x)",
                    bar.raw_close, ext.nukida_room_r, bb_stars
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
            !dt2_narrow_2_3_restricted
                && (matches!(
                    macro_snap.ceiling,
                    MarketExposureCeiling::TwoThirds | MarketExposureCeiling::FullThreeThirds
                ) || (pit_tier == QmvMoneyTier::Dt1
                    && macro_snap.ceiling == MarketExposureCeiling::OneThird))
        };
        if s3_macro_ok
            && let (Some(tk), Some(kj), Some(top), Some(bot), Some(top_p)) = (
                f64_to_opt(ext.ichi_tenkan),
                f64_to_opt(ext.ichi_kijun),
                f64_to_opt(ext.ichi_top),
                f64_to_opt(ext.ichi_bot),
                f64_to_opt(ext.ichi_top_prev),
            )
            && ((top - bot).abs() / close >= 0.006)
            && close > ma50
            && close > bar.open
            && flow_healthy
            && ((prev_close <= top_p && close > top && tk >= kj && rvol5 >= 1.15)
                || (ext.has_eflag(EFLAG_REG_ICHI_V7_BEAR_TRAP)
                    && ma50_rising
                    && close > top.max(kj)))
        {
            let raw_sl = kj.min(bot).min(close - 1.4 * atr);
            let eff_sl = clamp_sl_for_ref(close, raw_sl);
            let tp_px = close + (close - eff_sl).max(1.6 * atr) * 2.4;
            if let Some(c) = check_rr_and_build(
                "S3",
                close,
                raw_sl,
                tp_px,
                82.0 + f64::from(bb_stars) * 3.8,
                format!(
                    "S3 Ichimoku V7 (6-18-36) vượt mây dày Kumo, RVol5={rvol5:.2}x, {bb_stars}★"
                ),
            ) {
                return Some(c);
            }
        }

        // Priority 2B: S4 Chu Kỳ Dòng Tiền — Nền Chồng Nền Stage-D Markup (`!is_legacy`)
        let s4_node_ok = matches!(
            cy_node,
            QmvCycleNode::Node1BreakoutStageD
                | QmvCycleNode::Node2Reaccum
                | QmvCycleNode::Node3MarkupAcceleration
        ) && (cy_node != QmvCycleNode::Node2Reaccum
            || ext50 < 0.16
            || is_high_tight_flag_leader);
        let s4_dt2_narrow_ok = !dt2_narrow_2_3_restricted
            || ((ext50 < 0.08 || is_high_tight_flag_leader) && bb_stars >= 4);
        let s4_u7_breadth_div_ok = !(cfg.enable_u7_index_breadth_divergence_defense
            && macro_snap.index_breadth_divergence)
            || (bb_stars >= 4 && rs_20 >= 0.03);
        if !is_legacy
            && matches!(
                macro_snap.ceiling,
                MarketExposureCeiling::TwoThirds | MarketExposureCeiling::FullThreeThirds
            )
            && s4_node_ok
            && s4_dt2_narrow_ok
            && s4_u7_breadth_div_ok
            && close > ma20
            && ma20 > ma50
            && ma50_rising
            && close > bar.open
            && bar.has_flag(BFLAG_BB_TMC_GT_TMA20)
            && ext.has_eflag(EFLAG_BB_Z50_GE_48)
            && bi >= 11
        {
            let prior10 = &tp.bars[bi - 10..bi];
            let hi10 = prior10.iter().fold(f64::NEG_INFINITY, |a, b| a.max(b.high));
            let lo10 = prior10.iter().fold(f64::INFINITY, |a, b| a.min(b.low));
            let box10_width = if lo10 > 0.0 {
                (hi10 - lo10) / lo10
            } else {
                1.0
            };
            let close_pos_s4 = (close - bar.low) / (bar.high - bar.low).max(1e-9);
            let s4_max_bo = if cfg.enable_u2_super_stock_breakout
                && pit_tier == QmvMoneyTier::Dt1
                && box10_width <= 0.080
                && prev_close >= hi10 * 0.970
                && rvol5 >= 2.00
                && close_pos_s4 >= 0.85
                && bb_stars >= 4
            {
                1.0 + eff_venue_limit.min(0.07)
            } else {
                1.048
            };
            let max_box10 = if is_high_tight_flag_leader && ext50 >= 0.16 {
                0.085
            } else {
                0.095
            };
            if box10_width <= max_box10
                && prev_close <= hi10
                && close > hi10
                && close <= hi10 * s4_max_bo
                && rvol5 >= 1.20
                && close_pos_s4 >= 0.65
            {
                let raw_sl = lo10.max(ma20 - 0.5 * atr);
                let eff_sl = clamp_sl_for_ref(close, raw_sl);
                let tp_px = close + (close - eff_sl).max(1.5 * atr) * 2.5;
                if let Some(c) = check_rr_and_build(
                    "S4",
                    close,
                    raw_sl,
                    tp_px,
                    81.5 + f64::from(bb_stars) * 4.0,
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
            && ext.has_eflag(EFLAG_HAS_BW_PREV)
        {
            let hi15 = tp.bars[bi - 15..bi]
                .iter()
                .fold(f64::NEG_INFINITY, |a, b| a.max(b.high));
            let tight_box = ext.has_eflag(EFLAG_BW_PREV_LE_14)
                || prev_bar.vpa_state == QmvVpaRegimeState::TietCung2A2;
            let body = close - bar.open;
            let body_2_3 = ext.has_eflag(EFLAG_ZONE_BO_BODY_2_3)
                || (body > 0.0 && close > hi15 && (close - hi15) >= (2.0 / 3.0) * body);
            let close_pos = (close - bar.low) / (bar.high - bar.low).max(1e-9);
            let s5_max_bo = if cfg.enable_u2_super_stock_breakout
                && pit_tier == QmvMoneyTier::Dt1
                && ext.has_eflag(EFLAG_BW_PREV_LE_11)
                && prev_close >= hi15 * 0.970
                && rvol5 >= 2.00
                && close_pos >= 0.85
                && bb_stars >= 4
            {
                1.0 + eff_venue_limit.min(0.07)
            } else {
                1.050
            };
            if tight_box
                && prev_close <= hi15
                && close > hi15
                && close <= hi15 * s5_max_bo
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
                    83.0 + f64::from(bb_stars) * 4.0,
                    format!(
                        "Đại sóng 3/3 + FoxDNA uy tín (trap {:.0}% < 48%) -> Nổ hộp chặt S5 (RVol5={rvol5:.2}x)",
                        ext.bull_trap_rate_60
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
            && (prev_bar.vpa_state == QmvVpaRegimeState::TietCung2A2 || vpa_spring || vpa_kill_red)
            && flow_healthy
        {
            let valid_retest = if is_legacy {
                ext.has_eflag(EFLAG_S8_LEGACY_RETEST)
            } else {
                ext.has_eflag(EFLAG_S8_UNIFIED_RETEST)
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
                    80.5 + f64::from(bb_stars) * 3.8,
                    format!(
                        "S8 Vượt đỉnh giữ nền & Test cạn cung 2A-2 bật xanh (trap DNA {:.0}%)",
                        ext.bull_trap_rate_60
                    ),
                ) {
                    return Some(c);
                }
            }
        }

        // Priority 5: S9 Medio Pullback CHoCH / Diamond Confluence & S7 BB(15, 1.5) Hidden Bull Div
        if !dt2_narrow_2_3_restricted
            && matches!(
                macro_snap.ceiling,
                MarketExposureCeiling::TwoThirds | MarketExposureCeiling::FullThreeThirds
            )
            && mp_trend == MedioTrendState::Uptrend
            && (is_legacy || !ext.has_eflag(EFLAG_MEDIO_LATE_PARADOX))
            && !mp_false_break
            && !eff_no_mans_land
            && close >= ma50
            && flow_healthy
        {
            if ext.has_eflag(EFLAG_MEDIO_PULLBACK_ENDED)
                || (mp_diamond && (vpa_spring || vpa_kill_red))
            {
                let raw_sl = f64_to_opt(ext.medio_borrowed_sl).unwrap_or(bar.low - 0.4 * atr);
                let eff_sl = clamp_sl_for_ref(close, raw_sl);
                let target = match mp_swing_high {
                    Some(sh) if sh > close * 1.015 => sh,
                    _ => close + 2.2 * (close - eff_sl).max(1.5 * atr),
                };
                if let Some(c) = check_rr_and_build(
                    "S9",
                    close,
                    raw_sl,
                    target,
                    78.0 + f64::from(bb_stars) * 3.5,
                    "S9 Medio CHoCH kết thúc sóng hồi thuận Uptrend lớn".to_owned(),
                ) {
                    return Some(c);
                }
            }
            let s7_hit = if is_legacy {
                ext.has_eflag(EFLAG_LOW_LE_BB15_MID)
                    && (ext.has_eflag(EFLAG_REG_HIDDEN_BULL_DIV)
                        || ext.has_eflag(EFLAG_REG_BB15_SECOND_DIP))
                    && close > bar.open
            } else {
                ext.has_eflag(EFLAG_REG_BB15_SECOND_DIP)
                    && (vpa_spring || vpa_kill_red || ext.has_eflag(EFLAG_REG_HIDDEN_BULL_DIV))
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
                    77.0 + f64::from(bb_stars) * 3.5,
                    "S7 Kéo ngược BB(15, 1.5) + Phân kỳ ẩn tăng giá trong Uptrend".to_owned(),
                ) {
                    return Some(c);
                }
            }
        }

        // Priority 6: S1 Support 3-Touch VPA (confirmed 2nd/3rd support touch above non-falling SMA50!)
        let sup_touches = usize::from(ext.zone_support_touches);
        let s1_touch_ok = if is_legacy {
            sup_touches <= 2
        } else {
            sup_touches == 2 && ma50 >= ma50_prev5 * 0.999 && close >= ma50
        };
        if !dt2_narrow_2_3_restricted
            && close >= ma50 * 0.97
            && s1_touch_ok
            && f64_to_opt(ext.zone_sup_upper).is_some_and(|su| bar.low <= su * 1.012)
            && (vpa_spring || vpa_kill_red || ext.has_eflag(EFLAG_VPA_GHOST_BULL))
            && close > bar.open
            && flow_healthy
        {
            let sup_lo = f64_to_opt(ext.zone_sup_mid).unwrap_or(bar.low);
            let raw_sl = sup_lo.min(bar.low) - 0.40 * atr;
            let eff_sl = clamp_sl_for_ref(close, raw_sl);
            let res_hi = match f64_to_opt(ext.zone_res_mid) {
                Some(r) if r > close * 1.015 => r,
                _ => close + 2.1 * (close - eff_sl).max(1.5 * atr),
            };
            return check_rr_and_build(
                "S1",
                close,
                raw_sl,
                res_hi,
                75.0 + f64::from(bb_stars) * 3.5,
                format!("S1 Hỗ trợ chạm #{sup_touches} + VPA đảo chiều cầu hấp thụ"),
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

        let qmv_real_symbol_count = self.tapes.iter().filter(|tp| tp.has_any_qmv_real).count();
        let qmv_real_enabled = qmv_real_symbol_count > 0;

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
                available_cash_t1_vnd: cfg.initial_cash_vnd,
                latest_nine_ball_ceiling: "2/3".to_owned(),
                latest_leading_ball: "NONE".to_owned(),
                latest_bbs20_pct: 50.0,
                latest_bbs50_pct: 50.0,
                latest_median_rs20_pct: 0.0,
                latest_index_breadth_divergence: false,
                latest_guard_change_alert: false,
                latest_dt3_overheat: false,
                qmv_real_enabled,
                qmv_real_symbol_count,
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
                campaigns: Vec::new(),
                armed_next_session_orders: Vec::new(),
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
            bbs50_pct: 50.0,
            median_rs20_pct: 0.0,
            index_breadth_divergence: false,
            group_heat: [0.0; 3],
            leading_ball: "NONE",
        };

        let mut journal: Vec<TraderJournalEntry> = Vec::new();
        let mut closed_trades: Vec<BacktestTrade> = Vec::new();
        let mut campaigns: Vec<AutonomousCampaignRecord> = Vec::new();
        let mut next_campaign_id = 1usize;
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
                    let tp = self.tape(pos.sym_idx);
                    let px = match tp.bar_idx_at(day_ts) {
                        Some(bi) => tp.bars[bi].close,
                        None => {
                            let k = tp.partition_point_le(day_ts);
                            if k > 0 {
                                tp.bars[k - 1].close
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
            // A1. Execute pending exits, rescue half-cuts, partial wave TPs & >90d delisting liquidations (`U1`)
            let mut idx_p = 0;
            while idx_p < active_positions.len() {
                let sym_idx = active_positions[idx_p].sym_idx;
                let tp = self.tape(sym_idx);
                let Some(bi) = tp.bar_idx_at(day_ts) else {
                    let last_known_ts = tp.last_ts().unwrap_or(0);
                    let can_liquidate_delisted = (eff_cfg.enable_u1_delist_audit
                        || active_positions[idx_p].pending_exit_kind.is_some())
                        && day_ts > last_known_ts + 90 * 86_400;
                    if can_liquidate_delisted {
                        let last_bi = tp.bars.len() - 1;
                        let adj_px = tp.bars[last_bi].close * 0.85;
                        let raw_px = tp.bars[last_bi].raw_close * 0.85;
                        let raw_scale_last = if tp.bars[last_bi].close > 0.0 {
                            tp.bars[last_bi].raw_close / tp.bars[last_bi].close
                        } else {
                            1.0
                        };
                        let mut pos = active_positions.remove(idx_p);
                        let avg_adj_entry = pos.avg_adj_entry_price();
                        let gross_vnd = pos.total_adj_units() * adj_px;
                        let exit_comm_vnd = gross_vnd * comm_rate;
                        let exit_tax_vnd = gross_vnd * sell_tax_rate;
                        let fee_tax = exit_comm_vnd + exit_tax_vnd;
                        let rem_cost_vnd = pos.total_cost_basis_vnd();
                        let final_leg_net_pnl = (gross_vnd - fee_tax) - rem_cost_vnd;
                        let campaign_net_pnl = pos.realized_partial_net_pnl_vnd + final_leg_net_pnl;
                        let campaign_cost_vnd =
                            pos.initial_campaign_cost_vnd.max(rem_cost_vnd).max(1.0);
                        let net_proceeds = (gross_vnd - fee_tax).max(0.0);
                        if eff_cfg.enable_u1_delist_audit {
                            receivable_cash_lots.push((day_idx + settle_bars, net_proceeds));
                        } else {
                            cash_vnd += net_proceeds;
                        }
                        total_fees_and_taxes_vnd += fee_tax;
                        let ret_pct = if eff_cfg.enable_u1_delist_audit {
                            (campaign_net_pnl / campaign_cost_vnd) * 100.0
                        } else if rem_cost_vnd > 0.0 {
                            (final_leg_net_pnl / rem_cost_vnd) * 100.0
                        } else {
                            0.0
                        };
                        let one_r_vnd = (campaign_cost_vnd
                            * (pos.adj_initial_one_r / avg_adj_entry.max(1e-6)))
                        .max(1.0);
                        let r_mult = Some(campaign_net_pnl / one_r_vnd);
                        let mut bt_trade_id = None;
                        if eff_cfg.enable_u1_delist_audit {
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
                            let tid = (closed_trades.len() + 1) as u64;
                            bt_trade_id = Some(tid);
                            closed_trades.push(BacktestTrade {
                                trade_id: tid,
                                side: crate::trading::PositionSide::Long,
                                entry_bar_index: first_t.entry_day_idx,
                                exit_bar_index: day_idx,
                                entry_timestamp: first_t.entry_ts,
                                exit_timestamp: day_ts,
                                entry_price: avg_adj_entry,
                                exit_price: adj_px,
                                quantity: pos.total_adj_units(),
                                bars_held: day_idx.saturating_sub(first_t.entry_day_idx),
                                gross_pnl: pos.realized_partial_gross_pnl_vnd
                                    + (gross_vnd - rem_raw_cost),
                                entry_fee: entry_fees_vnd,
                                exit_fee: pos.realized_partial_exit_fee_vnd + exit_comm_vnd,
                                exit_tax: pos.realized_partial_exit_tax_vnd + exit_tax_vnd,
                                net_pnl: campaign_net_pnl,
                                return_pct: ret_pct,
                                r_multiple: r_mult,
                                mae_pct: 0.0,
                                mfe_pct: 0.0,
                                exit_reason: super::metrics::BacktestExitReason::UniverseRemoval,
                            });
                        }
                        let disp_sh = if raw_px > 0.0 {
                            gross_vnd / raw_px
                        } else {
                            pos.total_nominal_shares()
                        };
                        let entry_raw_scale = if pos.adj_initial_entry > 0.0 {
                            pos.raw_initial_entry_vnd / pos.adj_initial_entry
                        } else {
                            raw_scale_last
                        };
                        let eff_adj_tp = pos
                            .adj_target_price
                            .max(avg_adj_entry + pos.adj_initial_one_r * 2.0);
                        let eff_raw_tp =
                            (eff_adj_tp * entry_raw_scale).max(pos.raw_target_price_vnd);
                        let nav_now = cash_vnd
                            + sum_receivables(&receivable_cash_lots)
                            + mark_portfolio_stock_val(&active_positions, day_ts);
                        let seq = journal.len() + 1;
                        let rationale = "Mã ngừng giao dịch / hủy niêm yết quá 90 ngày -> thanh lý bắt buộc chống kẹt vốn".to_owned();
                        pos.journal_seqs.push(seq);
                        pos.sl_ratchet_points.push(CampaignSlRatchetPoint {
                            timestamp: day_ts,
                            date: day_str.clone(),
                            adj_stop_loss: pos.adj_stop_loss,
                            raw_stop_loss_vnd: (pos.adj_stop_loss * raw_scale_last).max(1.0),
                            label: "Tất toán hủy niêm yết".to_owned(),
                        });
                        journal.push(TraderJournalEntry {
                            seq,
                            campaign_id: pos.campaign_id,
                            date: day_str.clone(),
                            timestamp: day_ts,
                            signal_bar_ts: Some(last_known_ts),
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
                            adj_exec_price: Some(adj_px),
                            raw_avg_entry_vnd: Some((avg_adj_entry * raw_scale_last).max(1.0)),
                            adj_avg_entry: Some(avg_adj_entry),
                            raw_stop_loss_vnd: Some((pos.adj_stop_loss * raw_scale_last).max(1.0)),
                            adj_stop_loss: Some(pos.adj_stop_loss),
                            raw_target_price_vnd: Some((eff_adj_tp * raw_scale_last).max(1.0)),
                            adj_target_price: Some(eff_adj_tp),
                            adj_sma50_at_bar: tp.sma50_at(last_bi),
                            gross_value_vnd: gross_vnd,
                            fee_and_tax_vnd: fee_tax,
                            realized_pnl_vnd: Some(final_leg_net_pnl),
                            realized_return_pct: Some(ret_pct),
                            cash_after_vnd: cash_vnd,
                            nav_after_vnd: nav_now,
                            active_positions_after: active_positions.len(),
                            rationale_vi: rationale.clone(),
                        });
                        let first_entry_day = pos.tranches[0].entry_day_idx;
                        campaigns.push(AutonomousCampaignRecord {
                            campaign_id: pos.campaign_id,
                            trade_id: bt_trade_id,
                            ticker: tp.ticker.clone(),
                            cycle_code: cycle_code_for_ts(pos.entry_ts).to_owned(),
                            playbook: pos.playbook,
                            pit_money_tier: pos.pit_tier_at_entry.code().to_owned(),
                            nine_ball_ceiling_at_entry: pos.nine_ball_ceiling_at_entry,
                            leading_ball_at_entry: pos.leading_ball_at_entry,
                            entry_date: pos.entry_date,
                            entry_timestamp: pos.entry_ts,
                            exit_date: Some(day_str.clone()),
                            exit_timestamp: Some(day_ts),
                            is_open: false,
                            bars_held: day_idx.saturating_sub(first_entry_day),
                            max_tranche_reached: pos.max_tranche_reached,
                            scaled_out_partial: pos.scaled_out_half_wave,
                            floor_lock_delays: pos.floor_lock_delays,
                            adj_initial_entry: pos.adj_initial_entry,
                            raw_initial_entry_vnd: pos.raw_initial_entry_vnd,
                            adj_avg_entry: avg_adj_entry,
                            raw_avg_entry_vnd: (avg_adj_entry * entry_raw_scale).max(1.0),
                            adj_initial_sl: pos.adj_initial_sl,
                            raw_initial_sl_vnd: pos.raw_initial_sl_vnd,
                            adj_target_price: eff_adj_tp,
                            raw_target_price_vnd: eff_raw_tp,
                            adj_exit_or_mark_price: adj_px,
                            raw_exit_or_mark_price_vnd: raw_px,
                            highest_adj_since_entry: pos.highest_adj_since_entry,
                            campaign_cost_vnd,
                            net_pnl_vnd: campaign_net_pnl,
                            return_pct: (campaign_net_pnl / campaign_cost_vnd) * 100.0,
                            r_multiple: r_mult,
                            exit_reason_label: "UNIVERSE_REMOVAL".to_owned(),
                            entry_rationale_vi: pos.entry_rationale_vi,
                            exit_rationale_vi: Some(rationale),
                            journal_seqs: pos.journal_seqs,
                            sl_ratchet_points: pos.sl_ratchet_points,
                        });
                        continue;
                    }
                    idx_p += 1;
                    continue;
                };

                let Some(exit_kind) = active_positions[idx_p].pending_exit_kind else {
                    idx_p += 1;
                    continue;
                };

                let bar = &tp.bars[bi];
                let raw_scale_exit = if bar.close > 0.0 {
                    bar.raw_close / bar.close
                } else {
                    1.0
                };

                // White-Bid Floor-Lock realism check (pre-2013 ±5% HOSE & partial-ATO illiquid floor locks)!
                if bar.has_flag(BFLAG_WHITE_BID_FLOOR_LOCKED) {
                    active_positions[idx_p].floor_lock_delays += 1;
                    total_floor_lock_delays += 1;
                    *floor_locks_by_cycle.entry(cyc_code).or_insert(0) += 1;
                    let nav_now = cash_vnd
                        + sum_receivables(&receivable_cash_lots)
                        + mark_portfolio_stock_val(&active_positions, day_ts);
                    let cur_active_len = active_positions.len();
                    let seq = journal.len() + 1;
                    let pos_ref = &mut active_positions[idx_p];
                    let avg_adj_e = pos_ref.avg_adj_entry_price();
                    pos_ref.journal_seqs.push(seq);
                    journal.push(TraderJournalEntry {
                        seq,
                        campaign_id: pos_ref.campaign_id,
                        date: day_str.clone(),
                        timestamp: day_ts,
                        signal_bar_ts: pos_ref.pending_signal_ts,
                        cycle_code: cyc_code.to_owned(),
                        action_kind: "FLOOR_LOCK_BLOCKED".to_owned(),
                        ticker: tp.ticker.clone(),
                        playbook: pos_ref.playbook.clone(),
                        pit_money_tier: pos_ref.pit_tier_at_entry.code().to_owned(),
                        nine_ball_ceiling: last_macro.ceiling.code().to_owned(),
                        leading_ball: last_macro.leading_ball.to_owned(),
                        tranche_label: format!("Kẹt sàn ngày #{}", pos_ref.floor_lock_delays),
                        nominal_shares: pos_ref.total_nominal_shares(),
                        raw_exec_price_vnd: bar.raw_close,
                        adj_exec_price: Some(bar.close),
                        raw_avg_entry_vnd: Some((avg_adj_e * raw_scale_exit).max(1.0)),
                        adj_avg_entry: Some(avg_adj_e),
                        raw_stop_loss_vnd: Some((pos_ref.adj_stop_loss * raw_scale_exit).max(1.0)),
                        adj_stop_loss: Some(pos_ref.adj_stop_loss),
                        raw_target_price_vnd: Some(
                            (pos_ref.adj_target_price * raw_scale_exit).max(1.0),
                        ),
                        adj_target_price: Some(pos_ref.adj_target_price),
                        adj_sma50_at_bar: tp.sma50_at(bi),
                        gross_value_vnd: 0.0,
                        fee_and_tax_vnd: 0.0,
                        realized_pnl_vnd: None,
                        realized_return_pct: None,
                        cash_after_vnd: cash_vnd,
                        nav_after_vnd: nav_now,
                        active_positions_after: cur_active_len,
                        rationale_vi: format!(
                            "Khóa sàn trắng bên mua (giá {:.0}đ) — lệnh bán `{}` chưa thể khớp, treo sang phiên kế!",
                            bar.raw_close, pos_ref.pending_exit_reason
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
                let raw_exec_px = (adj_exec_px * raw_scale_exit).max(1.0);

                if exit_kind == "EXIT_ALL" && settled_sh >= total_sh - 1e-6 {
                    let mut pos = active_positions.remove(idx_p);
                    let avg_adj_entry = pos.avg_adj_entry_price();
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
                        * (pos.adj_initial_one_r / avg_adj_entry.max(1e-6)))
                    .max(1.0);
                    let r_mult = Some(campaign_net_pnl / one_r_vnd);
                    *playbook_trade_counts
                        .entry(pos.playbook.clone())
                        .or_insert(0) += 1;
                    let first_t = &pos.tranches[0];
                    let first_entry_day = first_t.entry_day_idx;
                    let first_entry_ts = first_t.entry_ts;
                    let entry_fees_vnd = pos.realized_partial_entry_fee_vnd
                        + pos.tranches.iter().map(|t| t.entry_fee_vnd).sum::<f64>();
                    let rem_raw_cost: f64 = pos
                        .tranches
                        .iter()
                        .map(|t| t.nominal_shares * t.raw_entry_price)
                        .sum();
                    let (bt_exit_reason, exit_lbl) = if pos.pending_exit_reason.contains("cắt lỗ")
                    {
                        (super::metrics::BacktestExitReason::StopLoss, "HARD_SL")
                    } else if pos.pending_exit_reason.contains("Time-Stop") {
                        (
                            super::metrics::BacktestExitReason::SetupExpiredTimeStop,
                            "TIME_STOP",
                        )
                    } else if pos.pending_exit_reason.contains("Hoán đổi ghế") {
                        (
                            super::metrics::BacktestExitReason::SignalReversal,
                            "SLOT_ROTATION",
                        )
                    } else {
                        (
                            super::metrics::BacktestExitReason::SignalExit,
                            "SIGNAL_EXIT",
                        )
                    };
                    let tid = (closed_trades.len() + 1) as u64;
                    closed_trades.push(BacktestTrade {
                        trade_id: tid,
                        side: crate::trading::PositionSide::Long,
                        entry_bar_index: first_entry_day,
                        exit_bar_index: day_idx,
                        entry_timestamp: first_entry_ts,
                        exit_timestamp: day_ts,
                        entry_price: avg_adj_entry,
                        exit_price: adj_exec_px,
                        quantity: pos.total_adj_units(),
                        bars_held: day_idx.saturating_sub(first_entry_day),
                        gross_pnl: pos.realized_partial_gross_pnl_vnd + (gross_vnd - rem_raw_cost),
                        entry_fee: entry_fees_vnd,
                        exit_fee: pos.realized_partial_exit_fee_vnd + exit_comm_vnd,
                        exit_tax: pos.realized_partial_exit_tax_vnd + exit_tax_vnd,
                        net_pnl: campaign_net_pnl,
                        return_pct: ret_pct,
                        r_multiple: r_mult,
                        mae_pct: 0.0,
                        mfe_pct: 0.0,
                        exit_reason: bt_exit_reason,
                    });
                    let exec_sh_disp = if raw_exec_px > 0.0 {
                        gross_vnd / raw_exec_px
                    } else {
                        pos.total_nominal_shares()
                    };
                    let entry_raw_scale = if pos.adj_initial_entry > 0.0 {
                        pos.raw_initial_entry_vnd / pos.adj_initial_entry
                    } else {
                        raw_scale_exit
                    };
                    let eff_adj_tp = pos
                        .adj_target_price
                        .max(avg_adj_entry + pos.adj_initial_one_r * 2.0);
                    let nav_now = cash_vnd
                        + sum_receivables(&receivable_cash_lots)
                        + mark_portfolio_stock_val(&active_positions, day_ts);
                    let seq = journal.len() + 1;
                    pos.journal_seqs.push(seq);
                    pos.sl_ratchet_points.push(CampaignSlRatchetPoint {
                        timestamp: day_ts,
                        date: day_str.clone(),
                        adj_stop_loss: pos.adj_stop_loss,
                        raw_stop_loss_vnd: (pos.adj_stop_loss * raw_scale_exit).max(1.0),
                        label: "Đóng chiến dịch".to_owned(),
                    });
                    let exit_rat = pos.pending_exit_reason.clone();
                    journal.push(TraderJournalEntry {
                        seq,
                        campaign_id: pos.campaign_id,
                        date: day_str.clone(),
                        timestamp: day_ts,
                        signal_bar_ts: pos.pending_signal_ts,
                        cycle_code: cyc_code.to_owned(),
                        action_kind: "EXIT_ALL".to_owned(),
                        ticker: tp.ticker.clone(),
                        playbook: pos.playbook.clone(),
                        pit_money_tier: pos.pit_tier_at_entry.code().to_owned(),
                        nine_ball_ceiling: last_macro.ceiling.code().to_owned(),
                        leading_ball: last_macro.leading_ball.to_owned(),
                        tranche_label: format!(
                            "Đóng toàn bộ ({exec_sh_disp:.0} CP · tiền về T+{settle_bars})"
                        ),
                        nominal_shares: exec_sh_disp,
                        raw_exec_price_vnd: raw_exec_px,
                        adj_exec_price: Some(adj_exec_px),
                        raw_avg_entry_vnd: Some((avg_adj_entry * raw_scale_exit).max(1.0)),
                        adj_avg_entry: Some(avg_adj_entry),
                        raw_stop_loss_vnd: Some((pos.adj_stop_loss * raw_scale_exit).max(1.0)),
                        adj_stop_loss: Some(pos.adj_stop_loss),
                        raw_target_price_vnd: Some((eff_adj_tp * raw_scale_exit).max(1.0)),
                        adj_target_price: Some(eff_adj_tp),
                        adj_sma50_at_bar: tp.sma50_at(bi),
                        gross_value_vnd: gross_vnd,
                        fee_and_tax_vnd: fee_tax,
                        realized_pnl_vnd: Some(final_leg_net_pnl),
                        realized_return_pct: Some(ret_pct),
                        cash_after_vnd: cash_vnd,
                        nav_after_vnd: nav_now,
                        active_positions_after: active_positions.len(),
                        rationale_vi: exit_rat.clone(),
                    });
                    campaigns.push(AutonomousCampaignRecord {
                        campaign_id: pos.campaign_id,
                        trade_id: Some(tid),
                        ticker: tp.ticker.clone(),
                        cycle_code: cycle_code_for_ts(pos.entry_ts).to_owned(),
                        playbook: pos.playbook,
                        pit_money_tier: pos.pit_tier_at_entry.code().to_owned(),
                        nine_ball_ceiling_at_entry: pos.nine_ball_ceiling_at_entry,
                        leading_ball_at_entry: pos.leading_ball_at_entry,
                        entry_date: pos.entry_date,
                        entry_timestamp: pos.entry_ts,
                        exit_date: Some(day_str.clone()),
                        exit_timestamp: Some(day_ts),
                        is_open: false,
                        bars_held: day_idx.saturating_sub(first_entry_day),
                        max_tranche_reached: pos.max_tranche_reached,
                        scaled_out_partial: pos.scaled_out_half_wave,
                        floor_lock_delays: pos.floor_lock_delays,
                        adj_initial_entry: pos.adj_initial_entry,
                        raw_initial_entry_vnd: pos.raw_initial_entry_vnd,
                        adj_avg_entry: avg_adj_entry,
                        raw_avg_entry_vnd: (avg_adj_entry * entry_raw_scale).max(1.0),
                        adj_initial_sl: pos.adj_initial_sl,
                        raw_initial_sl_vnd: pos.raw_initial_sl_vnd,
                        adj_target_price: eff_adj_tp,
                        raw_target_price_vnd: (eff_adj_tp * entry_raw_scale).max(1.0),
                        adj_exit_or_mark_price: adj_exec_px,
                        raw_exit_or_mark_price_vnd: raw_exec_px,
                        highest_adj_since_entry: pos.highest_adj_since_entry,
                        campaign_cost_vnd,
                        net_pnl_vnd: campaign_net_pnl,
                        return_pct: ret_pct,
                        r_multiple: r_mult,
                        exit_reason_label: exit_lbl.to_owned(),
                        entry_rationale_vi: pos.entry_rationale_vi,
                        exit_rationale_vi: Some(exit_rat),
                        journal_seqs: pos.journal_seqs,
                        sl_ratchet_points: pos.sl_ratchet_points,
                    });
                    continue;
                }

                // Partial exit: EITHER Rescue Cut of settled tranches while newer tranche is T+1 locked,
                // OR configurable Hybrid Profit-Lock (`25% / 30% / 50%`) at 2/3 Wave (`U5`)!
                let is_rescue = exit_kind == "EXIT_ALL" || exit_kind == "RESCUE_CUT_SETTLED";
                let tp_frac = if eff_cfg.dialect == SimMethodologyDialect::LegacyV321Baseline {
                    0.50
                } else {
                    eff_cfg.partial_tp_fraction.clamp(0.15, 0.75)
                };
                let target_sell_sh = if is_rescue {
                    settled_sh
                } else {
                    (((settled_sh * tp_frac) / lot_step).floor() * lot_step).max(lot_step)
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

                    let avg_adj_after = pos.avg_adj_entry_price();
                    let sig_ts = pos.pending_signal_ts;
                    let action_tag = if is_rescue {
                        total_rescue_half_cuts += 1;
                        // Keep EXIT_ALL queued so remaining locked tranche sells as soon as it settles!
                        pos.pending_exit_kind = Some("EXIT_ALL");
                        "RESCUE_CUT_SETTLED"
                    } else {
                        pos.scaled_out_half_wave = true;
                        if avg_adj_after > pos.adj_stop_loss + 1e-6 {
                            pos.adj_stop_loss = avg_adj_after;
                            pos.sl_ratchet_points.push(CampaignSlRatchetPoint {
                                timestamp: day_ts,
                                date: day_str.clone(),
                                adj_stop_loss: pos.adj_stop_loss,
                                raw_stop_loss_vnd: (pos.adj_stop_loss * raw_scale_exit).max(1.0),
                                label: "Khóa SL Hòa vốn sau Chốt sóng".to_owned(),
                            });
                        }
                        pos.pending_exit_kind = None;
                        pos.pending_signal_ts = None;
                        "PARTIAL_TP_50"
                    };
                    let exec_sh_disp = if raw_exec_px > 0.0 {
                        gross_vnd / raw_exec_px
                    } else {
                        target_sell_sh
                    };
                    let reason_txt = pos.pending_exit_reason.clone();
                    let pb_clone = pos.playbook.clone();
                    let tier_clone = pos.pit_tier_at_entry.code().to_owned();
                    let camp_id = pos.campaign_id;
                    let cur_sl = pos.adj_stop_loss;
                    let cur_tp = pos
                        .adj_target_price
                        .max(avg_adj_after + pos.adj_initial_one_r * 2.0);
                    let seq = journal.len() + 1;
                    pos.journal_seqs.push(seq);
                    let nav_now = cash_vnd
                        + sum_receivables(&receivable_cash_lots)
                        + mark_portfolio_stock_val(&active_positions, day_ts);
                    journal.push(TraderJournalEntry {
                        seq,
                        campaign_id: camp_id,
                        date: day_str.clone(),
                        timestamp: day_ts,
                        signal_bar_ts: sig_ts,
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
                                "Chốt {:.0}% tại 2/3 Sóng ({exec_sh_disp:.0} CP · tiền về T+{settle_bars})",
                                tp_frac * 100.0
                            )
                        },
                        nominal_shares: exec_sh_disp,
                        raw_exec_price_vnd: raw_exec_px,
                        adj_exec_price: Some(adj_exec_px),
                        raw_avg_entry_vnd: Some((avg_adj_after * raw_scale_exit).max(1.0)),
                        adj_avg_entry: Some(avg_adj_after),
                        raw_stop_loss_vnd: Some((cur_sl * raw_scale_exit).max(1.0)),
                        adj_stop_loss: Some(cur_sl),
                        raw_target_price_vnd: Some((cur_tp * raw_scale_exit).max(1.0)),
                        adj_target_price: Some(cur_tp),
                        adj_sma50_at_bar: tp.sma50_at(bi),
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
                let Some((tr_no, ref_adj_px, sig_ts, reason_vi)) = pos.pending_add_tranche.take()
                else {
                    continue;
                };
                if rem_exposure_budget_vnd < lot_step * 10_000.0 || cash_vnd < lot_step * 10_000.0 {
                    continue;
                }
                let tp = self.tape(pos.sym_idx);
                let Some(bi) = tp.bar_idx_at(day_ts) else {
                    continue;
                };
                let bar = &tp.bars[bi];
                if bar.has_flag(BFLAG_WHITE_ASK_CEILING_LOCKED) {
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
                    bar.raw_close / bar.close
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
                pos.max_tranche_reached = pos.max_tranche_reached.max(tr_no);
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
                let avg_adj_now = pos.avg_adj_entry_price();
                pos.adj_target_price = pos
                    .adj_target_price
                    .max(avg_adj_now + pos.adj_initial_one_r * 2.0);
                let seq = journal.len() + 1;
                pos.journal_seqs.push(seq);
                journal.push(TraderJournalEntry {
                    seq,
                    campaign_id: pos.campaign_id,
                    date: day_str.clone(),
                    timestamp: day_ts,
                    signal_bar_ts: Some(sig_ts),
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
                    adj_exec_price: Some(adj_fill),
                    raw_avg_entry_vnd: Some((avg_adj_now * raw_scale).max(1.0)),
                    adj_avg_entry: Some(avg_adj_now),
                    raw_stop_loss_vnd: Some((pos.adj_stop_loss * raw_scale).max(1.0)),
                    adj_stop_loss: Some(pos.adj_stop_loss),
                    raw_target_price_vnd: Some((pos.adj_target_price * raw_scale).max(1.0)),
                    adj_target_price: Some(pos.adj_target_price),
                    adj_sma50_at_bar: tp.sma50_at(bi),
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
                let tp = self.tape(cand.sym_idx);
                let Some(bi) = tp.bar_idx_at(day_ts) else {
                    continue;
                };
                let bar = &tp.bars[bi];
                if bar.has_flag(BFLAG_WHITE_ASK_CEILING_LOCKED) {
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
                    bar.raw_close / bar.close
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

                let camp_id = next_campaign_id;
                next_campaign_id += 1;
                let raw_init_sl = (cand.adj_stop_loss * raw_scale).max(1.0);
                let raw_init_tp = (cand.adj_target_price * raw_scale).max(1.0);
                let seq = journal.len() + 1;

                active_positions.push(ActiveSimPosition {
                    campaign_id: camp_id,
                    sym_idx: cand.sym_idx,
                    playbook: cand.playbook.to_owned(),
                    pit_tier_at_entry: cand.pit_tier,
                    nine_ball_ceiling_at_entry: last_macro.ceiling.code().to_owned(),
                    leading_ball_at_entry: last_macro.leading_ball.to_owned(),
                    entry_date: day_str.clone(),
                    entry_ts: day_ts,
                    entry_rationale_vi: cand.rationale_vi.clone(),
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
                    max_tranche_reached: 1,
                    adj_initial_entry: adj_fill,
                    raw_initial_entry_vnd: raw_fill,
                    adj_initial_sl: cand.adj_stop_loss,
                    raw_initial_sl_vnd: raw_init_sl,
                    adj_target_price: cand.adj_target_price,
                    raw_target_price_vnd: raw_init_tp,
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
                    pending_signal_ts: None,
                    pending_add_tranche: None,
                    journal_seqs: vec![seq],
                    sl_ratchet_points: vec![CampaignSlRatchetPoint {
                        timestamp: day_ts,
                        date: day_str.clone(),
                        adj_stop_loss: cand.adj_stop_loss,
                        raw_stop_loss_vnd: raw_init_sl,
                        label: "SL khởi điểm Lô 1".to_owned(),
                    }],
                });

                let nav_now = cash_vnd
                    + sum_receivables(&receivable_cash_lots)
                    + mark_portfolio_stock_val(&active_positions, day_ts);
                journal.push(TraderJournalEntry {
                    seq,
                    campaign_id: camp_id,
                    date: day_str.clone(),
                    timestamp: day_ts,
                    signal_bar_ts: Some(cand.signal_bar_ts),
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
                    adj_exec_price: Some(adj_fill),
                    raw_avg_entry_vnd: Some(raw_fill),
                    adj_avg_entry: Some(adj_fill),
                    raw_stop_loss_vnd: Some(raw_init_sl),
                    adj_stop_loss: Some(cand.adj_stop_loss),
                    raw_target_price_vnd: Some(raw_init_tp),
                    adj_target_price: Some(cand.adj_target_price),
                    adj_sma50_at_bar: tp.sma50_at(bi),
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

            // Evaluate Top-Down 9-Ball & BBS causally at `Close[day_idx]`
            // (including on the final session `day_idx == sim_vni_indices.len() - 1` so
            // `armed_next_session_orders` reflects live T+1 morning execution orders!)
            let is_legacy = eff_cfg.dialect == SimMethodologyDialect::LegacyV321Baseline;
            let macro_today = self.compute_macro_at(
                day_ts,
                vni_idx,
                is_legacy,
                eff_cfg.enable_u7_index_breadth_divergence_defense,
                eff_cfg.allow_washout_s2_entries,
            );
            last_macro = macro_today;

            let vni_c_today = self.vni_candles[vni_idx].close;
            let vni_c20_today = self.vni_candles[vni_idx.saturating_sub(20)].close.max(1e-6);
            let vni_ret20_today = (vni_c_today - vni_c20_today) / vni_c20_today;
            let vni_c60_today = self.vni_candles[vni_idx.saturating_sub(60)].close.max(1e-6);
            let vni_ret60_today = (vni_c_today - vni_c60_today) / vni_c60_today;

            // B1. Manage Open Positions at `Close[day_idx]` -> arm exits / trims / adds for `day_idx + 1`
            for pos in &mut active_positions {
                let tp = self.tape(pos.sym_idx);
                let Some(bi) = tp.bar_idx_at(day_ts) else {
                    continue;
                };
                let bar = &tp.bars[bi];
                let close = bar.close;
                let raw_scale_b1 = if close > 0.0 {
                    bar.raw_close / close
                } else {
                    1.0
                };
                pos.highest_adj_since_entry = pos.highest_adj_since_entry.max(bar.high);
                if let Some(last_rp) = pos.sl_ratchet_points.last()
                    && last_rp.timestamp < day_ts
                    && last_rp.adj_stop_loss > 0.0
                {
                    let prev_scale = last_rp.raw_stop_loss_vnd / last_rp.adj_stop_loss;
                    if prev_scale > 0.0 && ((raw_scale_b1 / prev_scale) - 1.0).abs() > 0.018 {
                        pos.sl_ratchet_points.push(CampaignSlRatchetPoint {
                            timestamp: day_ts,
                            date: day_str.clone(),
                            adj_stop_loss: pos.adj_stop_loss,
                            raw_stop_loss_vnd: (pos.adj_stop_loss * raw_scale_b1).max(1.0),
                            label: "Điều chỉnh GDKHQ".to_owned(),
                        });
                    }
                }

                if pos.pending_exit_kind == Some("EXIT_ALL") {
                    continue;
                }

                let avg_entry = pos.avg_adj_entry_price();
                let one_r = pos.adj_initial_one_r.max(avg_entry * 0.015);
                let runup_20 = if bi >= 20 && tp.bars[bi - 20].close > 0.0 {
                    (close - tp.bars[bi - 20].close) / tp.bars[bi - 20].close
                } else {
                    0.0
                };

                // 1) Hard Stop-Loss breach
                if close <= pos.adj_stop_loss {
                    pos.pending_exit_kind = Some("EXIT_ALL");
                    pos.pending_signal_ts = Some(day_ts);
                    pos.pending_exit_reason = format!(
                        "Chạm ngưỡng cắt lỗ cấu trúc (Close < SL, lỗ {:.1}%)",
                        ((close - avg_entry) / avg_entry) * 100.0
                    );
                    continue;
                }

                // 2) Guard-Change Red Alert when position weak/below SMA20, OR Kill-Green / ChristmasTree Climax
                let xmas_hit = if is_legacy {
                    bar.vpa_state == QmvVpaRegimeState::ChristmasTreeClimax
                } else {
                    bar.vpa_state == QmvVpaRegimeState::ChristmasTreeClimax && runup_20 >= 0.35
                };
                if (macro_today.guard_change_alert
                    && tp.sma20_at(bi).is_some_and(|m20| close < m20))
                    || xmas_hit
                    || (bar.has_flag(BFLAG_VPA_KILL_GREEN)
                        && bar.has_flag(BFLAG_RVOL5_GE_1_80)
                        && close < avg_entry * 1.04)
                {
                    pos.pending_exit_kind = Some("EXIT_ALL");
                    pos.pending_signal_ts = Some(day_ts);
                    pos.pending_exit_reason = if macro_today.guard_change_alert {
                        "Báo động đỏ 'Đổi gác' 9 Quả Bóng + gãy SMA20 -> Thoát bảo vệ tiền mặt"
                            .to_owned()
                    } else {
                        "Tín hiệu phân phối Climax / Kill Nến Xanh Vol lớn -> Thoát chủ động"
                            .to_owned()
                    };
                    continue;
                }

                // 3) Nukida Time-Stop (`T+4/T+5` stagnant breakout exit on `S5 / S10`)
                if let Some(ts_bars) = eff_cfg.breakout_time_stop_bars
                    && matches!(pos.playbook.as_str(), "S5" | "S10")
                    && !pos.scaled_out_half_wave
                {
                    let held = day_idx.saturating_sub(pos.tranches[0].entry_day_idx);
                    let mfe_r = (pos.highest_adj_since_entry - avg_entry) / one_r;
                    let cur_r = (close - avg_entry) / one_r;
                    if held >= settle_bars + ts_bars && mfe_r < 0.55 && cur_r <= 0.12 {
                        pos.pending_exit_kind = Some("EXIT_ALL");
                        pos.pending_signal_ts = Some(day_ts);
                        pos.pending_exit_reason = format!(
                            "Time-Stop Nukida (sau {held} phiên mua nổ không chạy, MFE={mfe_r:.2}R) -> Thu hồi vốn"
                        );
                        continue;
                    }
                }

                // 4) Hybrid Exit Part 1: Breakeven ratchet at `+2.6R/+18%` & Partial Profit-Lock at `2/3 Wave` (`>= +28%` in Unified)
                let wave_gain = pos.highest_adj_since_entry - avg_entry;
                if !is_legacy && wave_gain >= (2.6 * one_r).max(avg_entry * 0.18) {
                    let be_sl = avg_entry * 1.006;
                    if be_sl > pos.adj_stop_loss + 1e-6 {
                        pos.adj_stop_loss = be_sl;
                        pos.sl_ratchet_points.push(CampaignSlRatchetPoint {
                            timestamp: day_ts,
                            date: day_str.clone(),
                            adj_stop_loss: pos.adj_stop_loss,
                            raw_stop_loss_vnd: (pos.adj_stop_loss * raw_scale_b1).max(1.0),
                            label: "Dời SL Hòa vốn (+0.6%)".to_owned(),
                        });
                    }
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
                        let tp_pct = if is_legacy {
                            50.0
                        } else {
                            (eff_cfg.partial_tp_fraction.clamp(0.15, 0.75) * 100.0).round()
                        };
                        pos.pending_exit_kind = Some("PARTIAL_TP_50");
                        pos.pending_signal_ts = Some(day_ts);
                        pos.pending_exit_reason = format!(
                            "Chốt lời {tp_pct:.0}% bảo vệ thành quả tại mốc thoái lui 2/3 con sóng tăng, dời SL phần lõi về Hòa vốn"
                        );
                        continue;
                    }
                }

                // 5) Hybrid Exit Part 2: Core Trend Runner (`SMA50` 2-bar break with optional dry-vol filter)
                if bi >= 1
                    && let (Some(m50), Some(m50_prev)) = (tp.sma50_at(bi), tp.sma50_at(bi - 1))
                {
                    let prev_c = tp.bars[bi - 1].close;
                    let tol_factor = if !is_legacy
                        && eff_cfg.core_sma50_dry_vol_buffer_pct > 0.0
                        && bar.has_flag(BFLAG_RVOL5_LE_0_78)
                        && bar.medio_trend != MedioTrendState::Downtrend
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
                        pos.pending_signal_ts = Some(day_ts);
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
                    && (is_legacy
                        || eff_cfg.u6_pit_fundamental_mode == PitFundamentalFilterMode::Off
                        || !bar.pit_stale_or_missing_veto())
                    && let Some(m20) = tp.sma20_at(bi)
                    && close > m20
                    && (is_legacy || bar.medio_trend != MedioTrendState::Downtrend)
                    && close > bar.open
                    && bar.bb_star_momentum != QmvStarMomentum::KemHon
                {
                    let cur_ret_pct = ((close - avg_entry) / avg_entry) * 100.0;
                    let next_tr = (pos.tranches.len() + 1) as u8;
                    let lo2_min_ret = if is_legacy { 1.8 } else { 5.0 };
                    let lo3_min_ret = if is_legacy { 4.0 } else { 10.0 };
                    let stk_c20 = tp.bars[bi.saturating_sub(20)].close.max(1e-6);
                    let pos_rs20 = ((close - stk_c20) / stk_c20) - vni_ret20_today;
                    let pit_q_b1 = tp.pit_quarter_at(bi);
                    let u6_conviction_active = !is_legacy
                        && matches!(
                            eff_cfg.u6_pit_fundamental_mode,
                            PitFundamentalFilterMode::QualityVetoPlusGrowthConviction
                                | PitFundamentalFilterMode::StrictCanSlimGrowthGate
                        )
                        && pit_q_b1.is_some();
                    let u6_lo3_veto_2_3 = u6_conviction_active
                        && pit_q_b1.is_some_and(|pq| {
                            f64_to_opt(pq.eps_yoy_pct).is_some_and(|g| g <= -30.0)
                                && f64_to_opt(pq.roe_pct).unwrap_or(0.0) < 8.0
                        });
                    let u6_compounder_lo3_2_3 = u6_conviction_active
                        && pit_q_b1.is_some_and(|pq| {
                            f64_to_opt(pq.roe_pct).unwrap_or(0.0) >= 16.0
                                && f64_to_opt(pq.eps_yoy_pct).unwrap_or(0.0) >= 18.0
                                && pq.dilution_drag_pct < 8.0
                        })
                        && cur_ret_pct >= lo3_min_ret
                        && bar.bb_stars >= 4
                        && pos_rs20 >= 0.03;
                    let allow_lo3_leader_2_3 = !is_legacy
                        && eff_cfg.enable_u3_narrow_dt2_and_leader_lo3
                        && macro_today.ceiling == MarketExposureCeiling::TwoThirds
                        && macro_today.vni_uptrend
                        && !u6_lo3_veto_2_3
                        && ((cur_ret_pct >= 12.0 && bar.bb_stars >= 4 && pos_rs20 >= 0.05)
                            || u6_compounder_lo3_2_3);
                    let lo2_u7_breadth_div_ok = !(eff_cfg
                        .enable_u7_index_breadth_divergence_defense
                        && macro_today.index_breadth_divergence)
                        || (pos_rs20 >= 0.015 && cur_ret_pct >= 6.5);
                    if next_tr == 2
                        && cur_ret_pct >= lo2_min_ret
                        && lo2_u7_breadth_div_ok
                        && matches!(
                            macro_today.ceiling,
                            MarketExposureCeiling::TwoThirds
                                | MarketExposureCeiling::FullThreeThirds
                        )
                    {
                        pos.pending_add_tranche = Some((
                            2,
                            close,
                            day_ts,
                            format!(
                                "Lô 1 đã về tài khoản khả dụng & đang lãi đệm +{cur_ret_pct:.1}%, 9 Bóng mở {} -> Bồi Lô 2/3",
                                macro_today.ceiling.code()
                            ),
                        ));
                    } else if next_tr == 3
                        && cur_ret_pct >= lo3_min_ret
                        && (macro_today.ceiling == MarketExposureCeiling::FullThreeThirds
                            || allow_lo3_leader_2_3)
                        && (!is_legacy || bar.has_flag(BFLAG_RVOL5_GE_1_05))
                        && (is_legacy || bar.bb_stars >= 3)
                    {
                        let lo1_adj = pos.tranches[0].adj_entry_price;
                        if lo1_adj > pos.adj_stop_loss + 1e-6 {
                            pos.adj_stop_loss = lo1_adj;
                            pos.sl_ratchet_points.push(CampaignSlRatchetPoint {
                                timestamp: day_ts,
                                date: day_str.clone(),
                                adj_stop_loss: pos.adj_stop_loss,
                                raw_stop_loss_vnd: (pos.adj_stop_loss * raw_scale_b1).max(1.0),
                                label: "Nâng SL = Giá Lô 1".to_owned(),
                            });
                        }
                        let regime_note =
                            if macro_today.ceiling == MarketExposureCeiling::FullThreeThirds {
                                "Đại sóng 3/3 xác nhận".to_owned()
                            } else {
                                format!(
                                    "Pha 2/3 nhưng trụ dẫn sóng độc lập (RS20 {:+.1}%, {}★)",
                                    pos_rs20 * 100.0,
                                    bar.bb_stars
                                )
                            };
                        pos.pending_add_tranche = Some((
                            3,
                            close,
                            day_ts,
                            format!(
                                "Lô 1+2 đã khả dụng & lãi đệm +{cur_ret_pct:.1}%, {regime_note} -> Bồi đủ Lô 3/3 (nâng SL về giá Lô 1)"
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
                for sym_idx in 0..self.tapes.len() {
                    let tp = self.tape(sym_idx);
                    if tp.bars.is_empty() || active_positions.iter().any(|p| p.sym_idx == sym_idx) {
                        continue;
                    }
                    let Some(bi) = tp.bar_idx_at(day_ts) else {
                        continue;
                    };
                    let bar = &tp.bars[bi];
                    let mut pit_tier = pit_snap
                        .and_then(|s| s.lookup(&tp.symbol))
                        .map_or(QmvMoneyTier::Dt3, |e| e.money_tier);
                    if !is_legacy
                        && eff_cfg.enable_u4_slot_rotation_and_intraday_pit
                        && macro_today.ceiling == MarketExposureCeiling::FullThreeThirds
                        && pit_tier == QmvMoneyTier::Dt3
                        && bar.has_flag(BFLAG_PROMOTED_DT2)
                        && bar.bb_stars >= 4
                        && bar.has_flag(BFLAG_BB_TMC_GT_TMA20)
                        && bar.has_flag(BFLAG_BB_TMA20_GE_TMA50)
                        && tp.sma50_at(bi).is_some_and(|m50| {
                            m50 > 0.0 && bar.close >= m50 && bar.close <= m50 * 1.07
                        })
                    {
                        pit_tier = QmvMoneyTier::Dt2;
                    }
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
            } else if !is_legacy
                && eff_cfg.enable_u4_slot_rotation_and_intraday_pit
                && next_slots >= 4
                && cash_vnd >= eod_nav * 0.09
            {
                // U4: Cash-backed opportunity-cost conditional slot rotation ONLY when portfolio is 100% full,
                // settled spendable cash (`>= 9% NAV`) is ready for immediate T+0 replacement, AND a settled Lô 1/3
                // unconfirmed losing laggard (`>= 16` settled bars, `close < SMA20`, `ret <= -0.5%`, `RS20 <= -2%`)
                // can be swapped for an A+ DT1 super-stock leader (`rank >= 98`, `stars >= 4`, `+28` score edge)!
                let mut weakest: Option<(usize, f64, usize)> = None;
                for (p_i, pos) in active_positions.iter().enumerate() {
                    if pos.pending_exit_kind.is_some()
                        || pos.tranches.len() != 1
                        || pos.scaled_out_half_wave
                        || !pos.tranches.iter().all(|t| day_idx + 1 >= t.unlock_day_idx)
                    {
                        continue;
                    }
                    let held = held_bars(pos, day_idx);
                    if held < settle_bars + 16 {
                        continue;
                    }
                    let tp = self.tape(pos.sym_idx);
                    let Some(bi) = tp.bar_idx_at(day_ts) else {
                        continue;
                    };
                    let bar = &tp.bars[bi];
                    let close = bar.close;
                    let avg_e = pos.avg_adj_entry_price().max(1e-6);
                    let cur_ret_pct = ((close - avg_e) / avg_e) * 100.0;
                    if !tp.sma20_at(bi).is_some_and(|m20| close < m20)
                        || !tp.sma50_at(bi).is_some_and(|m50| close < m50)
                        || cur_ret_pct > -1.0
                    {
                        continue;
                    }
                    let stk_c20 = tp.bars[bi.saturating_sub(20)].close.max(1e-6);
                    let stk_c60 = tp.bars[bi.saturating_sub(60)].close.max(1e-6);
                    let rs20 = ((close - stk_c20) / stk_c20) - vni_ret20_today;
                    let rs60 = ((close - stk_c60) / stk_c60) - vni_ret60_today;
                    if rs20 > -0.02 {
                        continue;
                    }
                    let held_score = 65.0
                        + f64::from(bar.bb_stars) * 4.0
                        + (rs60 * 60.0 + rs20 * 40.0).clamp(-20.0, 35.0);
                    if weakest.is_none_or(|(_, ws, _)| held_score < ws) {
                        weakest = Some((p_i, held_score, held));
                    }
                }

                if let Some((weak_idx, weak_score, weak_held)) = weakest {
                    let pit_snap = self.pit_table.snapshot_at(day_ts);
                    let mut top_leaders = Vec::new();
                    for sym_idx in 0..self.tapes.len() {
                        let tp = self.tape(sym_idx);
                        if tp.bars.is_empty()
                            || active_positions.iter().any(|p| p.sym_idx == sym_idx)
                        {
                            continue;
                        }
                        let Some(bi) = tp.bar_idx_at(day_ts) else {
                            continue;
                        };
                        if tp.bars[bi].bb_stars < 4 {
                            continue;
                        }
                        let pit_tier = pit_snap
                            .and_then(|s| s.lookup(&tp.symbol))
                            .map_or(QmvMoneyTier::Dt3, |e| e.money_tier);
                        if pit_tier != QmvMoneyTier::Dt1 {
                            continue;
                        }
                        if let Some(cand) = self.evaluate_candidate_at_close(
                            sym_idx,
                            bi,
                            pit_tier,
                            &macro_today,
                            eff_cfg,
                        ) && cand.rank_score >= 98.0
                            && cand.rank_score >= weak_score + 28.0
                        {
                            top_leaders.push(cand);
                        }
                    }
                    top_leaders.sort_by(|a, b| {
                        b.rank_score.total_cmp(&a.rank_score).then_with(|| {
                            self.tapes[a.sym_idx]
                                .symbol
                                .cmp(&self.tapes[b.sym_idx].symbol)
                        })
                    });
                    if let Some(best_leader) = top_leaders.into_iter().next() {
                        let leader_ticker = self.tapes[best_leader.sym_idx].ticker.clone();
                        let leader_pb = best_leader.playbook;
                        active_positions[weak_idx].pending_exit_kind = Some("EXIT_ALL");
                        active_positions[weak_idx].pending_signal_ts = Some(day_ts);
                        active_positions[weak_idx].pending_exit_reason = format!(
                            "Hoán đổi ghế chi phí cơ hội (kín ghế, nắm {weak_held}p dưới SMA20 & RS20<0) nhường chỗ siêu cổ `{leader_ticker}` ({leader_pb})"
                        );
                        armed_new_entries = vec![best_leader];
                    } else {
                        armed_new_entries.clear();
                    }
                } else {
                    armed_new_entries.clear();
                }
            } else {
                armed_new_entries.clear();
            }
        }

        // Snapshot any open end-of-period positions into `campaigns` (`is_open = true`)
        let final_day_idx = sim_vni_indices.len().saturating_sub(1);
        let final_day_ts = self.vni_candles[*sim_vni_indices.last().unwrap()].timestamp;
        let final_day_str = format_utc_date(final_day_ts);

        // Extract `Chặng 3A` `"Tờ Lệnh Sáng T+1"` (`armed_next_session_orders`) at `Close[final_day]`
        let next_day_idx = final_day_idx + 1;
        let settle_bars_t1 = if final_day_ts >= VN_T2_CUTOVER_TS_SEC {
            2_usize
        } else {
            3_usize
        };
        let final_eff_cfg = fold_schedule
            .and_then(|s| {
                s.iter()
                    .find(|(s_ts, e_ts, _)| final_day_ts >= *s_ts && final_day_ts <= *e_ts)
                    .map(|(_, _, c)| c)
            })
            .unwrap_or(cfg);
        let max_bull_slots_t1 = final_eff_cfg.max_positions_bull.clamp(3, 12);
        let receivables_unlocking_t1: f64 = receivable_cash_lots
            .iter()
            .filter(|(u_idx, _)| next_day_idx >= *u_idx)
            .map(|(_, amt)| *amt)
            .sum();
        let available_cash_t1_vnd = cash_vnd + receivables_unlocking_t1;
        let mut sim_cash_t1 = available_cash_t1_vnd;

        let resolve_end_price_and_pit = |sym_idx: usize, fallback_adj: f64, fallback_raw: f64| {
            let tp = self.tape(sym_idx);
            let ex = tp
                .ticker
                .split_once(':')
                .map_or("HOSE", |(e, _)| e)
                .to_owned();
            let (bi_opt, ac, rc, sc) = match tp.bar_idx_at(final_day_ts) {
                Some(bi) => {
                    let ac = tp.bars[bi].close;
                    let rc = tp.bars[bi].raw_close;
                    let sc = if ac > 0.0 { rc / ac } else { 1.0 };
                    (Some(bi), ac, rc, sc)
                }
                None => {
                    let k = tp.partition_point_le(final_day_ts);
                    if k > 0 {
                        let bi = k - 1;
                        let ac = tp.bars[bi].close;
                        let rc = tp.bars[bi].raw_close;
                        let sc = if ac > 0.0 { rc / ac } else { 1.0 };
                        (Some(bi), ac, rc, sc)
                    } else {
                        (None, fallback_adj, fallback_raw, 1.0)
                    }
                }
            };
            let (pit_lbl, pit_roe, pit_eps, pit_dil, pit_tag) = if let Some(bi) = bi_opt
                && let Some(pq) = tp.pit_quarter_at(bi)
            {
                let (fy, fq) = (pq.fy, pq.fq);
                let q_lbl = format!("Q{fq}/{fy}");
                let roe = f64_to_opt(pq.roe_pct);
                let eps = f64_to_opt(pq.eps_yoy_pct);
                let dil = pq.dilution_drag_pct;
                let roe_txt = roe.map_or_else(|| "ROE n/a".to_owned(), |r| format!("ROE {r:.1}%"));
                let eps_txt =
                    eps.map_or_else(|| "EPS YoY n/a".to_owned(), |g| format!("EPS YoY {g:+.1}%"));
                let tag = format!("[PIT {q_lbl}: {roe_txt}, {eps_txt}, Dilution {dil:+.1}%]");
                (Some(q_lbl), roe, eps, Some(dil), Some(tag))
            } else {
                (None, None, None, None, None)
            };
            (ex, ac, rc, sc, pit_lbl, pit_roe, pit_eps, pit_dil, pit_tag)
        };

        let append_pit_if_missing = |reason: &str, pit_tag: &Option<String>| -> String {
            if let Some(tag) = pit_tag
                && !reason.contains("[PIT Q")
            {
                format!("{reason} {tag}")
            } else {
                reason.to_owned()
            }
        };

        let mut armed_next_session_orders: Vec<ArmedNextSessionOrder> = Vec::new();
        let mut projected_stock_val_t1 = mark_portfolio_stock_val(&active_positions, final_day_ts);
        let mut projected_active_count = active_positions.len();
        let mut projected_used_slots: f64 = active_positions
            .iter()
            .map(|p| {
                if final_eff_cfg.dialect != SimMethodologyDialect::LegacyV321Baseline
                    && p.scaled_out_half_wave
                {
                    0.5
                } else {
                    1.0
                }
            })
            .sum();

        let tp_frac_t1 = if final_eff_cfg.dialect == SimMethodologyDialect::LegacyV321Baseline {
            0.50
        } else {
            final_eff_cfg.partial_tp_fraction.clamp(0.15, 0.75)
        };

        // 1. Priority 1: Armed Exits / Partial Profit-Locks / T+ Rescue Cuts
        for pos in &active_positions {
            let Some(exit_kind) = pos.pending_exit_kind else {
                continue;
            };
            let tp = self.tape(pos.sym_idx);
            let avg_adj_e = pos.avg_adj_entry_price();
            let (ex, mark_adj, mark_raw, scale_end, pit_lbl, pit_roe, pit_eps, pit_dil, pit_tag) =
                resolve_end_price_and_pit(pos.sym_idx, avg_adj_e, pos.raw_initial_entry_vnd);
            let settled_t1 = pos.settled_nominal_shares(next_day_idx);
            let total_sh = pos.total_nominal_shares();
            let raw_exec = round_vn_tick_nearest(mark_raw * (1.0 - slip_rate), &ex);
            let raw_sl = round_vn_tick_nearest((pos.adj_stop_loss * scale_end).max(1.0), &ex);
            let eff_adj_tp = pos
                .adj_target_price
                .max(avg_adj_e + pos.adj_initial_one_r * 2.0);
            let raw_tp = round_vn_tick_nearest((eff_adj_tp * scale_end).max(1.0), &ex);
            let raw_avg_e = (avg_adj_e * scale_end).max(1.0);

            let mark_gross = pos.total_adj_units() * mark_adj;
            let rem_cost = pos.total_cost_basis_vnd();
            let open_net_pnl = pos.realized_partial_net_pnl_vnd
                + ((mark_gross - mark_gross * (comm_rate + sell_tax_rate)) - rem_cost);
            let camp_cost = pos.initial_campaign_cost_vnd.max(rem_cost).max(1.0);
            let cur_ret_pct = (open_net_pnl / camp_cost) * 100.0;
            let one_r_vnd = (camp_cost * (pos.adj_initial_one_r / avg_adj_e.max(1e-6))).max(1.0);

            let (act_code, tr_lbl, sell_sh) = if settled_t1 < lot_step {
                let earliest_unlock = pos
                    .tranches
                    .iter()
                    .map(|t| t.unlock_day_idx)
                    .min()
                    .unwrap_or(next_day_idx + 1);
                let wait_sess = earliest_unlock.saturating_sub(next_day_idx).max(1);
                (
                    "T_PLUS_LOCKED_EXIT_ALERT",
                    format!("Chờ hàng T+ về sau {wait_sess} phiên ({total_sh:.0} CP)"),
                    0.0,
                )
            } else if exit_kind == "EXIT_ALL" && settled_t1 >= total_sh - 1e-6 {
                projected_stock_val_t1 = (projected_stock_val_t1 - mark_gross).max(0.0);
                projected_active_count = projected_active_count.saturating_sub(1);
                projected_used_slots = (projected_used_slots
                    - if final_eff_cfg.dialect != SimMethodologyDialect::LegacyV321Baseline
                        && pos.scaled_out_half_wave
                    {
                        0.5
                    } else {
                        1.0
                    })
                .max(0.0);
                (
                    "EXIT_ALL",
                    format!("Bán hết ATO/LO ({total_sh:.0} CP · tiền về T+{settle_bars_t1})"),
                    total_sh,
                )
            } else if exit_kind == "EXIT_ALL" || exit_kind == "RESCUE_CUT_SETTLED" {
                let frac_sold = (settled_t1 / total_sh.max(1.0)).clamp(0.0, 1.0);
                projected_stock_val_t1 = (projected_stock_val_t1 - mark_gross * frac_sold).max(0.0);
                (
                    "RESCUE_CUT_SETTLED",
                    format!(
                        "Cắt cứu hộ lô khả dụng ({settled_t1:.0}/{total_sh:.0} CP · còn khóa T+)"
                    ),
                    settled_t1,
                )
            } else {
                let sh = (((settled_t1 * tp_frac_t1) / lot_step).floor() * lot_step)
                    .max(lot_step)
                    .min(settled_t1);
                let frac_sold = (sh / total_sh.max(1.0)).clamp(0.0, 1.0);
                projected_stock_val_t1 = (projected_stock_val_t1 - mark_gross * frac_sold).max(0.0);
                if final_eff_cfg.dialect != SimMethodologyDialect::LegacyV321Baseline
                    && !pos.scaled_out_half_wave
                {
                    projected_used_slots = (projected_used_slots - 0.5).max(0.0);
                }
                (
                    "PARTIAL_TP_50",
                    format!(
                        "Chốt {:.0}% tại 2/3 Sóng ({sh:.0} CP · nâng SL Hòa vốn)",
                        tp_frac_t1 * 100.0
                    ),
                    sh,
                )
            };

            let est_gross = sell_sh * raw_exec;
            let est_fee_tax = est_gross * (comm_rate + sell_tax_rate);
            let sig_ts = pos.pending_signal_ts.unwrap_or(final_day_ts);
            let prio = armed_next_session_orders.len() + 1;
            armed_next_session_orders.push(ArmedNextSessionOrder {
                priority_rank: prio,
                action_kind: act_code.to_owned(),
                side: "SELL".to_owned(),
                campaign_id: Some(pos.campaign_id),
                signal_date: format_utc_date(sig_ts),
                signal_timestamp: sig_ts,
                ticker: tp.ticker.clone(),
                exchange: ex,
                playbook: pos.playbook.clone(),
                pit_money_tier: pos.pit_tier_at_entry.code().to_owned(),
                nine_ball_ceiling: last_macro.ceiling.code().to_owned(),
                leading_ball: last_macro.leading_ball.to_owned(),
                tranche_label: tr_lbl,
                nominal_shares: sell_sh,
                settled_shares_t1: settled_t1,
                total_held_shares: total_sh,
                raw_order_price_vnd: raw_exec,
                raw_max_ato_chase_vnd: None,
                max_gap_chase_pct: final_eff_cfg.max_gap_chase_pct,
                raw_avg_entry_vnd: Some(raw_avg_e),
                raw_stop_loss_vnd: raw_sl,
                raw_target_price_vnd: raw_tp,
                adj_order_price: mark_adj,
                adj_stop_loss: pos.adj_stop_loss,
                adj_target_price: eff_adj_tp,
                estimated_gross_vnd: est_gross,
                estimated_fee_tax_vnd: est_fee_tax,
                risk_pct: (((raw_exec - raw_sl) / raw_exec.max(1.0)) * 100.0).max(0.0),
                net_rr_ratio: if raw_exec > raw_sl {
                    ((raw_tp - raw_exec).max(0.0)) / (raw_exec - raw_sl)
                } else {
                    0.0
                },
                current_return_pct: Some(cur_ret_pct),
                current_r_multiple: Some(open_net_pnl / one_r_vnd),
                latest_sl_ratchet_label: pos.sl_ratchet_points.last().map(|r| r.label.clone()),
                pit_quarter_label: pit_lbl,
                pit_roe_pct: pit_roe,
                pit_eps_yoy_pct: pit_eps,
                pit_dilution_pct: pit_dil,
                rationale_vi: append_pit_if_missing(&pos.pending_exit_reason, &pit_tag),
            });
        }

        // Compute T+1 morning budget for Pyramiding Adds & New Lô 1 Entries
        let final_nav_est = equity_curve
            .last()
            .map_or(cfg.initial_cash_vnd, |p| p.equity)
            .max(1.0);
        let eff_ceiling_pct_t1 = if last_macro.ceiling == MarketExposureCeiling::CashZero
            && last_macro.washout_s2_open
        {
            33.33
        } else {
            last_macro.ceiling.max_pct()
        };
        let max_invested_t1 = final_nav_est * (eff_ceiling_pct_t1 * 0.01);
        let mut rem_exposure_budget_t1 = (max_invested_t1 - projected_stock_val_t1).max(0.0);
        let legacy_slot_t1 = final_nav_est / (max_bull_slots_t1 as f64);
        let unified_slot_t1 =
            final_nav_est * (1.20 / (max_bull_slots_t1 as f64)).clamp(0.125, 0.20);
        let lo1_tranche_t1 = if final_eff_cfg.dialect == SimMethodologyDialect::LegacyV321Baseline {
            legacy_slot_t1 / 3.0
        } else if last_macro.ceiling == MarketExposureCeiling::FullThreeThirds {
            unified_slot_t1 * 0.45
        } else {
            unified_slot_t1 * 0.38
        };
        let add_tranche_t1 = if final_eff_cfg.dialect == SimMethodologyDialect::LegacyV321Baseline {
            legacy_slot_t1 / 3.0
        } else {
            unified_slot_t1 * 0.30
        };
        let fee_drag_t1 = (final_eff_cfg.commission_bps * 2.0
            + final_eff_cfg.sell_tax_bps
            + final_eff_cfg.slippage_bps * 2.0)
            * 1e-4;

        // 2. Priority 2: Armed Pyramiding Tranche Adds (`ADD_LO_2`, `ADD_LO_3`)
        for pos in &active_positions {
            if pos.pending_exit_kind.is_some() {
                continue;
            }
            let Some((tr_no, ref_adj_px, sig_ts, reason_vi)) = &pos.pending_add_tranche else {
                continue;
            };
            let tp = self.tape(pos.sym_idx);
            let avg_adj_e = pos.avg_adj_entry_price();
            let (ex, _, mark_raw, scale_end, pit_lbl, pit_roe, pit_eps, pit_dil, pit_tag) =
                resolve_end_price_and_pit(pos.sym_idx, avg_adj_e, pos.raw_initial_entry_vnd);
            let raw_ref = round_vn_tick_nearest((*ref_adj_px * scale_end).max(1_000.0), &ex);
            let raw_chase = round_vn_tick_floor(
                raw_ref * (1.0 + final_eff_cfg.max_gap_chase_pct * 0.01),
                &ex,
            )
            .max(raw_ref);
            let alloc_vnd = add_tranche_t1
                .min(rem_exposure_budget_t1)
                .min(sim_cash_t1 * 0.99);
            let nom_sh =
                ((alloc_vnd / (raw_ref * (1.0 + comm_rate))) / lot_step).floor() * lot_step;
            if nom_sh < lot_step || nom_sh * raw_ref * (1.0 + comm_rate) > sim_cash_t1 {
                continue;
            }
            let est_gross = nom_sh * raw_ref;
            let est_fee = est_gross * comm_rate;
            sim_cash_t1 -= est_gross + est_fee;
            rem_exposure_budget_t1 = (rem_exposure_budget_t1 - est_gross).max(0.0);

            let raw_sl = round_vn_tick_nearest((pos.adj_stop_loss * scale_end).max(1.0), &ex);
            let eff_adj_tp = pos
                .adj_target_price
                .max(avg_adj_e + pos.adj_initial_one_r * 2.0);
            let raw_tp = round_vn_tick_nearest((eff_adj_tp * scale_end).max(1.0), &ex);
            let settled_t1 = pos.settled_nominal_shares(next_day_idx);
            let total_sh = pos.total_nominal_shares();
            let mark_gross =
                pos.total_adj_units() * (*ref_adj_px).max(mark_raw / scale_end.max(1e-6));
            let rem_cost = pos.total_cost_basis_vnd();
            let open_net_pnl = pos.realized_partial_net_pnl_vnd
                + ((mark_gross - mark_gross * (comm_rate + sell_tax_rate)) - rem_cost);
            let camp_cost = pos.initial_campaign_cost_vnd.max(rem_cost).max(1.0);
            let one_r_vnd = (camp_cost * (pos.adj_initial_one_r / avg_adj_e.max(1e-6))).max(1.0);

            let prio = armed_next_session_orders.len() + 1;
            armed_next_session_orders.push(ArmedNextSessionOrder {
                priority_rank: prio,
                action_kind: if *tr_no == 2 {
                    "ADD_LO_2".to_owned()
                } else {
                    "ADD_LO_3".to_owned()
                },
                side: "BUY".to_owned(),
                campaign_id: Some(pos.campaign_id),
                signal_date: format_utc_date(*sig_ts),
                signal_timestamp: *sig_ts,
                ticker: tp.ticker.clone(),
                exchange: ex,
                playbook: pos.playbook.clone(),
                pit_money_tier: pos.pit_tier_at_entry.code().to_owned(),
                nine_ball_ceiling: last_macro.ceiling.code().to_owned(),
                leading_ball: last_macro.leading_ball.to_owned(),
                tranche_label: format!(
                    "Bồi Lô {tr_no}/3 ({nom_sh:.0} CP · LO ≤ {raw_chase:.0}đ · khóa T+{settle_bars_t1})"
                ),
                nominal_shares: nom_sh,
                settled_shares_t1: settled_t1,
                total_held_shares: total_sh,
                raw_order_price_vnd: raw_ref,
                raw_max_ato_chase_vnd: Some(raw_chase),
                max_gap_chase_pct: final_eff_cfg.max_gap_chase_pct,
                raw_avg_entry_vnd: Some((avg_adj_e * scale_end).max(1.0)),
                raw_stop_loss_vnd: raw_sl,
                raw_target_price_vnd: raw_tp,
                adj_order_price: *ref_adj_px,
                adj_stop_loss: pos.adj_stop_loss,
                adj_target_price: eff_adj_tp,
                estimated_gross_vnd: est_gross,
                estimated_fee_tax_vnd: est_fee,
                risk_pct: (((raw_ref - raw_sl) / raw_ref.max(1.0)) * 100.0).max(0.0),
                net_rr_ratio: {
                    let gross_risk = (raw_ref - raw_sl) + raw_ref * fee_drag_t1;
                    let net_reward = (raw_tp - raw_ref) - raw_tp * fee_drag_t1;
                    if gross_risk > 1e-6 {
                        (net_reward / gross_risk).max(0.0)
                    } else {
                        0.0
                    }
                },
                current_return_pct: Some((open_net_pnl / camp_cost) * 100.0),
                current_r_multiple: Some(open_net_pnl / one_r_vnd),
                latest_sl_ratchet_label: pos.sl_ratchet_points.last().map(|r| r.label.clone()),
                pit_quarter_label: pit_lbl,
                pit_roe_pct: pit_roe,
                pit_eps_yoy_pct: pit_eps,
                pit_dilution_pct: pit_dil,
                rationale_vi: append_pit_if_missing(reason_vi, &pit_tag),
            });
        }

        // 3. Priority 3: Armed New Lô 1 (`1/3`) Entries (`BUY_LO_1`)
        let allowed_slots_t1 = match last_macro.ceiling {
            MarketExposureCeiling::CashZero => {
                if last_macro.washout_s2_open {
                    2
                } else {
                    0
                }
            }
            MarketExposureCeiling::OneThird => (max_bull_slots_t1 / 2).max(2),
            MarketExposureCeiling::TwoThirds => ((max_bull_slots_t1 * 3) / 4).max(4),
            MarketExposureCeiling::FullThreeThirds => max_bull_slots_t1,
        };
        for cand in &armed_new_entries {
            if projected_active_count >= max_bull_slots_t1
                || projected_used_slots >= allowed_slots_t1 as f64
            {
                break;
            }
            if active_positions
                .iter()
                .any(|p| p.sym_idx == cand.sym_idx && p.pending_exit_kind != Some("EXIT_ALL"))
            {
                continue;
            }
            if rem_exposure_budget_t1 < lot_step * 10_000.0 || sim_cash_t1 < lot_step * 10_000.0 {
                break;
            }
            let tp = self.tape(cand.sym_idx);
            let (ex, _, _, scale_end, pit_lbl, pit_roe, pit_eps, pit_dil, pit_tag) =
                resolve_end_price_and_pit(cand.sym_idx, cand.ref_adj_price, cand.ref_adj_price);
            let raw_ref = round_vn_tick_nearest((cand.ref_adj_price * scale_end).max(1_000.0), &ex);
            let raw_chase = round_vn_tick_floor(
                raw_ref * (1.0 + final_eff_cfg.max_gap_chase_pct * 0.01),
                &ex,
            )
            .max(raw_ref);
            let raw_sl = round_vn_tick_nearest((cand.adj_stop_loss * scale_end).max(1.0), &ex);
            let raw_tp = round_vn_tick_nearest((cand.adj_target_price * scale_end).max(1.0), &ex);
            if raw_ref <= raw_sl * 1.005 {
                continue;
            }
            let alloc_vnd = lo1_tranche_t1
                .min(rem_exposure_budget_t1)
                .min(sim_cash_t1 * 0.99);
            let nom_sh =
                ((alloc_vnd / (raw_ref * (1.0 + comm_rate))) / lot_step).floor() * lot_step;
            if nom_sh < lot_step || nom_sh * raw_ref * (1.0 + comm_rate) > sim_cash_t1 {
                continue;
            }
            let est_gross = nom_sh * raw_ref;
            let est_fee = est_gross * comm_rate;
            sim_cash_t1 -= est_gross + est_fee;
            rem_exposure_budget_t1 = (rem_exposure_budget_t1 - est_gross).max(0.0);
            projected_active_count += 1;
            projected_used_slots += 1.0;

            let gross_risk =
                (cand.ref_adj_price - cand.adj_stop_loss) + cand.ref_adj_price * fee_drag_t1;
            let net_reward =
                (cand.adj_target_price - cand.ref_adj_price) - cand.adj_target_price * fee_drag_t1;
            let net_rr = if gross_risk > 1e-6 {
                (net_reward / gross_risk).max(0.0)
            } else {
                0.0
            };

            let prio = armed_next_session_orders.len() + 1;
            armed_next_session_orders.push(ArmedNextSessionOrder {
                priority_rank: prio,
                action_kind: "BUY_LO_1".to_owned(),
                side: "BUY".to_owned(),
                campaign_id: None,
                signal_date: format_utc_date(cand.signal_bar_ts),
                signal_timestamp: cand.signal_bar_ts,
                ticker: tp.ticker.clone(),
                exchange: ex,
                playbook: cand.playbook.to_owned(),
                pit_money_tier: cand.pit_tier.code().to_owned(),
                nine_ball_ceiling: last_macro.ceiling.code().to_owned(),
                leading_ball: last_macro.leading_ball.to_owned(),
                tranche_label: format!(
                    "Mở Lô 1/3 ({nom_sh:.0} CP · LO {raw_ref:.0}đ, Trần ATO ≤ {raw_chase:.0}đ · khóa T+{settle_bars_t1})"
                ),
                nominal_shares: nom_sh,
                settled_shares_t1: 0.0,
                total_held_shares: 0.0,
                raw_order_price_vnd: raw_ref,
                raw_max_ato_chase_vnd: Some(raw_chase),
                max_gap_chase_pct: final_eff_cfg.max_gap_chase_pct,
                raw_avg_entry_vnd: None,
                raw_stop_loss_vnd: raw_sl,
                raw_target_price_vnd: raw_tp,
                adj_order_price: cand.ref_adj_price,
                adj_stop_loss: cand.adj_stop_loss,
                adj_target_price: cand.adj_target_price,
                estimated_gross_vnd: est_gross,
                estimated_fee_tax_vnd: est_fee,
                risk_pct: (((raw_ref - raw_sl) / raw_ref.max(1.0)) * 100.0).max(0.0),
                net_rr_ratio: net_rr,
                current_return_pct: None,
                current_r_multiple: None,
                latest_sl_ratchet_label: Some("SL khởi điểm Lô 1".to_owned()),
                pit_quarter_label: pit_lbl,
                pit_roe_pct: pit_roe,
                pit_eps_yoy_pct: pit_eps,
                pit_dilution_pct: pit_dil,
                rationale_vi: append_pit_if_missing(&cand.rationale_vi, &pit_tag),
            });
        }

        // 4. Priority 4: Open-Position `SL Ratchet` Monitors (`HOLD_SL_RATCHET`)
        for pos in &active_positions {
            if pos.pending_exit_kind.is_some() || pos.pending_add_tranche.is_some() {
                continue;
            }
            let tp = self.tape(pos.sym_idx);
            let avg_adj_e = pos.avg_adj_entry_price();
            let (ex, mark_adj, mark_raw, scale_end, pit_lbl, pit_roe, pit_eps, pit_dil, pit_tag) =
                resolve_end_price_and_pit(pos.sym_idx, avg_adj_e, pos.raw_initial_entry_vnd);
            let settled_t1 = pos.settled_nominal_shares(next_day_idx);
            let total_sh = pos.total_nominal_shares();
            let raw_mark = round_vn_tick_nearest(mark_raw, &ex);
            let raw_sl = round_vn_tick_nearest((pos.adj_stop_loss * scale_end).max(1.0), &ex);
            let eff_adj_tp = pos
                .adj_target_price
                .max(avg_adj_e + pos.adj_initial_one_r * 2.0);
            let raw_tp = round_vn_tick_nearest((eff_adj_tp * scale_end).max(1.0), &ex);
            let raw_avg_e = (avg_adj_e * scale_end).max(1.0);

            let mark_gross = pos.total_adj_units() * mark_adj;
            let rem_cost = pos.total_cost_basis_vnd();
            let open_net_pnl = pos.realized_partial_net_pnl_vnd
                + ((mark_gross - mark_gross * (comm_rate + sell_tax_rate)) - rem_cost);
            let camp_cost = pos.initial_campaign_cost_vnd.max(rem_cost).max(1.0);
            let cur_ret_pct = (open_net_pnl / camp_cost) * 100.0;
            let one_r_vnd = (camp_cost * (pos.adj_initial_one_r / avg_adj_e.max(1e-6))).max(1.0);
            let ratchet_lbl = pos
                .sl_ratchet_points
                .last()
                .map_or_else(|| "SL khởi điểm".to_owned(), |r| r.label.clone());
            let hold_reason = format!(
                "Gồng lãi chiến dịch #{}: nắm {:.0} CP (khả dụng T+1: {:.0} CP, đã mở {}/3 lô{}), canh mốc chặn lãi/cắt lỗ động `{}` @ {:.0}đ",
                pos.campaign_id,
                total_sh,
                settled_t1,
                pos.max_tranche_reached,
                if pos.scaled_out_half_wave {
                    ", đã chốt sóng 50%"
                } else {
                    ""
                },
                ratchet_lbl,
                raw_sl
            );
            let prio = armed_next_session_orders.len() + 1;
            armed_next_session_orders.push(ArmedNextSessionOrder {
                priority_rank: prio,
                action_kind: "HOLD_SL_RATCHET".to_owned(),
                side: "HOLD".to_owned(),
                campaign_id: Some(pos.campaign_id),
                signal_date: final_day_str.clone(),
                signal_timestamp: final_day_ts,
                ticker: tp.ticker.clone(),
                exchange: ex,
                playbook: pos.playbook.clone(),
                pit_money_tier: pos.pit_tier_at_entry.code().to_owned(),
                nine_ball_ceiling: last_macro.ceiling.code().to_owned(),
                leading_ball: last_macro.leading_ball.to_owned(),
                tranche_label: format!(
                    "Giữ {total_sh:.0} CP ({settled_t1:.0} KD · Lô {}/3)",
                    pos.max_tranche_reached
                ),
                nominal_shares: total_sh,
                settled_shares_t1: settled_t1,
                total_held_shares: total_sh,
                raw_order_price_vnd: raw_mark,
                raw_max_ato_chase_vnd: None,
                max_gap_chase_pct: final_eff_cfg.max_gap_chase_pct,
                raw_avg_entry_vnd: Some(raw_avg_e),
                raw_stop_loss_vnd: raw_sl,
                raw_target_price_vnd: raw_tp,
                adj_order_price: mark_adj,
                adj_stop_loss: pos.adj_stop_loss,
                adj_target_price: eff_adj_tp,
                estimated_gross_vnd: mark_gross,
                estimated_fee_tax_vnd: 0.0,
                risk_pct: (((raw_mark - raw_sl) / raw_mark.max(1.0)) * 100.0).max(0.0),
                net_rr_ratio: if raw_mark > raw_sl {
                    ((raw_tp - raw_mark).max(0.0)) / (raw_mark - raw_sl)
                } else {
                    0.0
                },
                current_return_pct: Some(cur_ret_pct),
                current_r_multiple: Some(open_net_pnl / one_r_vnd),
                latest_sl_ratchet_label: Some(ratchet_lbl),
                pit_quarter_label: pit_lbl,
                pit_roe_pct: pit_roe,
                pit_eps_yoy_pct: pit_eps,
                pit_dilution_pct: pit_dil,
                rationale_vi: append_pit_if_missing(&hold_reason, &pit_tag),
            });
        }

        for pos in &active_positions {
            let tp = self.tape(pos.sym_idx);
            let (mark_adj, mark_raw, scale_end) = match tp.bar_idx_at(final_day_ts) {
                Some(bi) => {
                    let ac = tp.bars[bi].close;
                    let rc = tp.bars[bi].raw_close;
                    let sc = if ac > 0.0 { rc / ac } else { 1.0 };
                    (ac, rc, sc)
                }
                None => {
                    let k = tp.partition_point_le(final_day_ts);
                    if k > 0 {
                        let ac = tp.bars[k - 1].close;
                        let rc = tp.bars[k - 1].raw_close;
                        let sc = if ac > 0.0 { rc / ac } else { 1.0 };
                        (ac, rc, sc)
                    } else {
                        let ae = pos.avg_adj_entry_price();
                        (ae, pos.raw_initial_entry_vnd, 1.0)
                    }
                }
            };
            let avg_adj_entry = pos.avg_adj_entry_price();
            let mark_gross_vnd = pos.total_adj_units() * mark_adj;
            let est_exit_fee_tax = mark_gross_vnd * (comm_rate + sell_tax_rate);
            let rem_cost_vnd = pos.total_cost_basis_vnd();
            let open_net_pnl = pos.realized_partial_net_pnl_vnd
                + ((mark_gross_vnd - est_exit_fee_tax) - rem_cost_vnd);
            let campaign_cost_vnd = pos.initial_campaign_cost_vnd.max(rem_cost_vnd).max(1.0);
            let open_ret_pct = (open_net_pnl / campaign_cost_vnd) * 100.0;
            let one_r_vnd =
                (campaign_cost_vnd * (pos.adj_initial_one_r / avg_adj_entry.max(1e-6))).max(1.0);
            let mut ratchets = pos.sl_ratchet_points.clone();
            ratchets.push(CampaignSlRatchetPoint {
                timestamp: final_day_ts,
                date: final_day_str.clone(),
                adj_stop_loss: pos.adj_stop_loss,
                raw_stop_loss_vnd: (pos.adj_stop_loss * scale_end).max(1.0),
                label: "Đang nắm giữ cuối kỳ".to_owned(),
            });
            let entry_raw_scale = if pos.adj_initial_entry > 0.0 {
                pos.raw_initial_entry_vnd / pos.adj_initial_entry
            } else {
                scale_end
            };
            let eff_adj_tp = pos
                .adj_target_price
                .max(avg_adj_entry + pos.adj_initial_one_r * 2.0);
            let first_entry_day = pos.tranches[0].entry_day_idx;
            campaigns.push(AutonomousCampaignRecord {
                campaign_id: pos.campaign_id,
                trade_id: None,
                ticker: tp.ticker.clone(),
                cycle_code: cycle_code_for_ts(pos.entry_ts).to_owned(),
                playbook: pos.playbook.clone(),
                pit_money_tier: pos.pit_tier_at_entry.code().to_owned(),
                nine_ball_ceiling_at_entry: pos.nine_ball_ceiling_at_entry.clone(),
                leading_ball_at_entry: pos.leading_ball_at_entry.clone(),
                entry_date: pos.entry_date.clone(),
                entry_timestamp: pos.entry_ts,
                exit_date: None,
                exit_timestamp: None,
                is_open: true,
                bars_held: final_day_idx.saturating_sub(first_entry_day),
                max_tranche_reached: pos.max_tranche_reached,
                scaled_out_partial: pos.scaled_out_half_wave,
                floor_lock_delays: pos.floor_lock_delays,
                adj_initial_entry: pos.adj_initial_entry,
                raw_initial_entry_vnd: pos.raw_initial_entry_vnd,
                adj_avg_entry: avg_adj_entry,
                raw_avg_entry_vnd: (avg_adj_entry * entry_raw_scale).max(1.0),
                adj_initial_sl: pos.adj_initial_sl,
                raw_initial_sl_vnd: pos.raw_initial_sl_vnd,
                adj_target_price: eff_adj_tp,
                raw_target_price_vnd: (eff_adj_tp * entry_raw_scale).max(1.0),
                adj_exit_or_mark_price: mark_adj,
                raw_exit_or_mark_price_vnd: mark_raw,
                highest_adj_since_entry: pos.highest_adj_since_entry,
                campaign_cost_vnd,
                net_pnl_vnd: open_net_pnl,
                return_pct: open_ret_pct,
                r_multiple: Some(open_net_pnl / one_r_vnd),
                exit_reason_label: "OPEN_END_OF_PERIOD".to_owned(),
                entry_rationale_vi: pos.entry_rationale_vi.clone(),
                exit_rationale_vi: None,
                journal_seqs: pos.journal_seqs.clone(),
                sl_ratchet_points: ratchets,
            });
        }
        campaigns.sort_by_key(|c| c.campaign_id);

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
            available_cash_t1_vnd,
            latest_nine_ball_ceiling: last_macro.ceiling.code().to_owned(),
            latest_leading_ball: last_macro.leading_ball.to_owned(),
            latest_bbs20_pct: last_macro.bbs20_pct,
            latest_bbs50_pct: last_macro.bbs50_pct,
            latest_median_rs20_pct: last_macro.median_rs20_pct,
            latest_index_breadth_divergence: last_macro.index_breadth_divergence,
            latest_guard_change_alert: last_macro.guard_change_alert,
            latest_dt3_overheat: last_macro.dt3_overheat,
            qmv_real_enabled,
            qmv_real_symbol_count,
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
            campaigns,
            armed_next_session_orders,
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
                candidate_id: "CAND_G_DYN_7_TP25_TS5_BUF12".to_owned(),
                label_vi: "Điều phối Động Tập Trung · Max 7 CP · Chốt sóng 25% · Time-Stop T+5 · Đệm SMA50 1.2% (Thuần Giá–KL)".to_owned(),
                routing_mode: PlaybookRoutingMode::DynamicRegimeAndFoxDna,
                max_positions_bull: 7,
                breakout_time_stop_bars: Some(5),
                core_sma50_dry_vol_buffer_pct: 1.2,
                partial_tp_fraction: 0.25,
                u6_pit_fundamental_mode: PitFundamentalFilterMode::Off,
                enable_u7_index_breadth_divergence_defense: false,
            },
            WalkForwardCandidateSpec {
                candidate_id: "CAND_H_DYN_8_TP30_TS5_BUF12".to_owned(),
                label_vi: "Điều phối Động Cân Bằng · Max 8 CP · Chốt sóng 30% · Time-Stop T+5 · Đệm SMA50 1.2% (Thuần Giá–KL)".to_owned(),
                routing_mode: PlaybookRoutingMode::DynamicRegimeAndFoxDna,
                max_positions_bull: 8,
                breakout_time_stop_bars: Some(5),
                core_sma50_dry_vol_buffer_pct: 1.2,
                partial_tp_fraction: 0.30,
                u6_pit_fundamental_mode: PitFundamentalFilterMode::Off,
                enable_u7_index_breadth_divergence_defense: false,
            },
            WalkForwardCandidateSpec {
                candidate_id: "CAND_J_DYN_8_TP30_TS4_BUF12".to_owned(),
                label_vi: "Điều phối Động Đa Chiến Thuật · Max 8 CP · Chốt sóng 30% · Time-Stop T+4 · Đệm SMA50 1.2% (Thuần Giá–KL)".to_owned(),
                routing_mode: PlaybookRoutingMode::DynamicRegimeAndFoxDna,
                max_positions_bull: 8,
                breakout_time_stop_bars: Some(4),
                core_sma50_dry_vol_buffer_pct: 1.2,
                partial_tp_fraction: 0.30,
                u6_pit_fundamental_mode: PitFundamentalFilterMode::Off,
                enable_u7_index_breadth_divergence_defense: false,
            },
            WalkForwardCandidateSpec {
                candidate_id: "CAND_A_DYNAMIC_8_TS4_BUF12".to_owned(),
                label_vi: "Điều phối Động Đa Chiến Thuật · Max 8 CP · Chốt sóng 50% · Time-Stop T+4 · Đệm SMA50 1.2% (Thuần Giá–KL U5)".to_owned(),
                routing_mode: PlaybookRoutingMode::DynamicRegimeAndFoxDna,
                max_positions_bull: 8,
                breakout_time_stop_bars: Some(4),
                core_sma50_dry_vol_buffer_pct: 1.2,
                partial_tp_fraction: 0.50,
                u6_pit_fundamental_mode: PitFundamentalFilterMode::Off,
                enable_u7_index_breadth_divergence_defense: false,
            },
            WalkForwardCandidateSpec {
                candidate_id: "CAND_K_U6_VETO_8_TS4_BUF12".to_owned(),
                label_vi: "U6 PIT BCTC (Veto Lỗ & Pha Loãng Giấy) · Max 8 CP · Chốt 50% · TS T+4 · Đệm SMA50 1.2%".to_owned(),
                routing_mode: PlaybookRoutingMode::DynamicRegimeAndFoxDna,
                max_positions_bull: 8,
                breakout_time_stop_bars: Some(4),
                core_sma50_dry_vol_buffer_pct: 1.2,
                partial_tp_fraction: 0.50,
                u6_pit_fundamental_mode: PitFundamentalFilterMode::QualityAndAntiDilutionVeto,
                enable_u7_index_breadth_divergence_defense: false,
            },
            WalkForwardCandidateSpec {
                candidate_id: "CAND_O_U6_VETO_8_TP30_TS5_BUF12".to_owned(),
                label_vi: "U6 PIT BCTC (Veto Lỗ & Pha Loãng Giấy) · Max 8 CP · Chốt 30% · TS T+5 · Đệm SMA50 1.2%".to_owned(),
                routing_mode: PlaybookRoutingMode::DynamicRegimeAndFoxDna,
                max_positions_bull: 8,
                breakout_time_stop_bars: Some(5),
                core_sma50_dry_vol_buffer_pct: 1.2,
                partial_tp_fraction: 0.30,
                u6_pit_fundamental_mode: PitFundamentalFilterMode::QualityAndAntiDilutionVeto,
                enable_u7_index_breadth_divergence_defense: false,
            },
            WalkForwardCandidateSpec {
                candidate_id: "CAND_L_U6_CONVICTION_8_TS4_BUF12".to_owned(),
                label_vi: "U6 PIT BCTC (Veto Pha Loãng + Ưu Tiên Tăng Trưởng EPS/ROE YoY) · Max 8 CP · Chốt 50% · TS T+4".to_owned(),
                routing_mode: PlaybookRoutingMode::DynamicRegimeAndFoxDna,
                max_positions_bull: 8,
                breakout_time_stop_bars: Some(4),
                core_sma50_dry_vol_buffer_pct: 1.2,
                partial_tp_fraction: 0.50,
                u6_pit_fundamental_mode: PitFundamentalFilterMode::QualityVetoPlusGrowthConviction,
                enable_u7_index_breadth_divergence_defense: false,
            },
            WalkForwardCandidateSpec {
                candidate_id: "CAND_M_U6_CONVICTION_8_TP30_TS4_BUF12".to_owned(),
                label_vi: "U6 PIT BCTC (Veto Pha Loãng + Tăng Trưởng EPS/ROE YoY) · Max 8 CP · Chốt 30% · TS T+4".to_owned(),
                routing_mode: PlaybookRoutingMode::DynamicRegimeAndFoxDna,
                max_positions_bull: 8,
                breakout_time_stop_bars: Some(4),
                core_sma50_dry_vol_buffer_pct: 1.2,
                partial_tp_fraction: 0.30,
                u6_pit_fundamental_mode: PitFundamentalFilterMode::QualityVetoPlusGrowthConviction,
                enable_u7_index_breadth_divergence_defense: false,
            },
            WalkForwardCandidateSpec {
                candidate_id: "CAND_N_U6_STRICT_CANSLIM_8_TS4_BUF12".to_owned(),
                label_vi: "U6 PIT BCTC (Cổng Cứng CANSLIM: Chặn ROE<8..10% / EPS YoY âm) · Max 8 CP · Chốt 50% · TS T+4".to_owned(),
                routing_mode: PlaybookRoutingMode::DynamicRegimeAndFoxDna,
                max_positions_bull: 8,
                breakout_time_stop_bars: Some(4),
                core_sma50_dry_vol_buffer_pct: 1.2,
                partial_tp_fraction: 0.50,
                u6_pit_fundamental_mode: PitFundamentalFilterMode::StrictCanSlimGrowthGate,
                enable_u7_index_breadth_divergence_defense: false,
            },
            WalkForwardCandidateSpec {
                candidate_id: "CAND_P_U6_PURE_RANK_CONVICTION_8_TS4_BUF12".to_owned(),
                label_vi: "U6 PIT BCTC (Veto Pha Loãng + Ưu Tiên Xếp Hạng Ghế EPS/ROE YoY Thuần Túy) · Max 8 CP · Chốt 50% · TS T+4".to_owned(),
                routing_mode: PlaybookRoutingMode::DynamicRegimeAndFoxDna,
                max_positions_bull: 8,
                breakout_time_stop_bars: Some(4),
                core_sma50_dry_vol_buffer_pct: 1.2,
                partial_tp_fraction: 0.50,
                u6_pit_fundamental_mode: PitFundamentalFilterMode::QualityVetoPlusPureRankConviction,
                enable_u7_index_breadth_divergence_defense: false,
            },
            WalkForwardCandidateSpec {
                candidate_id: "CAND_Q_U7_BREADTH_DIV_RANK_CONVICTION_8_TS4_BUF12".to_owned(),
                label_vi: "U7 Phòng Thủ Phân Kỳ Kéo Trụ + U6 Ưu Tiên Xếp Hạng Ghế EPS/ROE YoY · Max 8 CP · Chốt 50% · TS T+4".to_owned(),
                routing_mode: PlaybookRoutingMode::DynamicRegimeAndFoxDna,
                max_positions_bull: 8,
                breakout_time_stop_bars: Some(4),
                core_sma50_dry_vol_buffer_pct: 1.2,
                partial_tp_fraction: 0.50,
                u6_pit_fundamental_mode: PitFundamentalFilterMode::QualityVetoPlusPureRankConviction,
                enable_u7_index_breadth_divergence_defense: true,
            },
            WalkForwardCandidateSpec {
                candidate_id: "CAND_I_DYN_10_TP30_TS5_BUF12".to_owned(),
                label_vi: "Điều phối Động Rộng · Max 10 CP · Chốt sóng 30% · Time-Stop T+5 · Đệm SMA50 1.2%".to_owned(),
                routing_mode: PlaybookRoutingMode::DynamicRegimeAndFoxDna,
                max_positions_bull: 10,
                breakout_time_stop_bars: Some(5),
                core_sma50_dry_vol_buffer_pct: 1.2,
                partial_tp_fraction: 0.30,
                u6_pit_fundamental_mode: PitFundamentalFilterMode::Off,
                enable_u7_index_breadth_divergence_defense: false,
            },
            WalkForwardCandidateSpec {
                candidate_id: "CAND_C_DYNAMIC_10_TS5_BUF12".to_owned(),
                label_vi: "Điều phối Động Rộng · Max 10 CP · Chốt sóng 50% · Time-Stop T+5 · Đệm SMA50 1.2%".to_owned(),
                routing_mode: PlaybookRoutingMode::DynamicRegimeAndFoxDna,
                max_positions_bull: 10,
                breakout_time_stop_bars: Some(5),
                core_sma50_dry_vol_buffer_pct: 1.2,
                partial_tp_fraction: 0.50,
                u6_pit_fundamental_mode: PitFundamentalFilterMode::Off,
                enable_u7_index_breadth_divergence_defense: false,
            },
            WalkForwardCandidateSpec {
                candidate_id: "CAND_D_DYNAMIC_8_NO_TS_NO_BUF".to_owned(),
                label_vi: "Điều phối Động · Max 8 CP · Chốt sóng 50% · Tắt Time-Stop & Tắt đệm SMA50 Vol cạn".to_owned(),
                routing_mode: PlaybookRoutingMode::DynamicRegimeAndFoxDna,
                max_positions_bull: 8,
                breakout_time_stop_bars: None,
                core_sma50_dry_vol_buffer_pct: 0.0,
                partial_tp_fraction: 0.50,
                u6_pit_fundamental_mode: PitFundamentalFilterMode::Off,
                enable_u7_index_breadth_divergence_defense: false,
            },
            WalkForwardCandidateSpec {
                candidate_id: "CAND_E_STATIC_S10_ONLY".to_owned(),
                label_vi: "Đối chứng Tĩnh (Ablation): Khóa Cứng 1 Chiến Thuật S10 (123BO) Xuyên Mọi Chu Kỳ".to_owned(),
                routing_mode: PlaybookRoutingMode::StaticS10Only,
                max_positions_bull: 6,
                breakout_time_stop_bars: Some(4),
                core_sma50_dry_vol_buffer_pct: 1.2,
                partial_tp_fraction: 0.50,
                u6_pit_fundamental_mode: PitFundamentalFilterMode::Off,
                enable_u7_index_breadth_divergence_defense: false,
            },
            WalkForwardCandidateSpec {
                candidate_id: "CAND_F_STATIC_S3_ONLY".to_owned(),
                label_vi: "Đối chứng Tĩnh (Ablation): Khóa Cứng 1 Chiến Thuật S3 (Ichimoku V7) Xuyên Mọi Chu Kỳ".to_owned(),
                routing_mode: PlaybookRoutingMode::StaticS3Only,
                max_positions_bull: 6,
                breakout_time_stop_bars: None,
                core_sma50_dry_vol_buffer_pct: 1.2,
                partial_tp_fraction: 0.50,
                u6_pit_fundamental_mode: PitFundamentalFilterMode::Off,
                enable_u7_index_breadth_divergence_defense: false,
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
            let dd_excess = (rep.max_drawdown_pct - 23.0).max(0.0) * 0.06;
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
                partial_tp_fraction: spec.partial_tp_fraction,
                u6_pit_fundamental_mode: spec.u6_pit_fundamental_mode,
                enable_u7_index_breadth_divergence_defense: spec
                    .enable_u7_index_breadth_divergence_defense,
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

    /// Runs the 7-step progressive ablation audit (`B0 -> +U1 -> +U2 -> +U3 -> +U4 -> +U5 -> +U6`)
    /// proving the exact incremental contribution and safety invariants (`DIG 2022 == 0` buys) of every upgrade.
    #[must_use]
    pub fn run_ablation_ladder(
        &self,
        initial_cash_vnd: f64,
        wfo_winning_cfg: &AutonomousSimConfig,
    ) -> AblationLadderReport {
        let b0 = AutonomousSimConfig {
            initial_cash_vnd,
            ..AutonomousSimConfig::v321_unified_cand_c()
        };
        let u1 = AutonomousSimConfig {
            enable_u1_delist_audit: true,
            ..b0.clone()
        };
        let u2 = AutonomousSimConfig {
            enable_u2_super_stock_breakout: true,
            ..u1.clone()
        };
        let u3 = AutonomousSimConfig {
            enable_u3_narrow_dt2_and_leader_lo3: true,
            ..u2.clone()
        };
        let u4 = AutonomousSimConfig {
            enable_u4_slot_rotation_and_intraday_pit: true,
            ..u3.clone()
        };
        let u5 = AutonomousSimConfig {
            initial_cash_vnd,
            u6_pit_fundamental_mode: PitFundamentalFilterMode::Off,
            enable_u7_index_breadth_divergence_defense: false,
            ..wfo_winning_cfg.clone()
        };
        let u6 = AutonomousSimConfig {
            u6_pit_fundamental_mode: PitFundamentalFilterMode::QualityAndAntiDilutionVeto,
            enable_u7_index_breadth_divergence_defense: false,
            ..u5.clone()
        };

        let mut specs = vec![
            (
                "B0_CAND_C_V321_PLUS",
                "Mốc neo CAND_C v3.2.1+ (Max 10 CP · Chốt sóng 50% · trước nâng cấp U1..U6)",
                b0,
            ),
            (
                "U1_DELIST_90D_LEDGER",
                "+U1 · Vá thanh lý hủy niêm yết >90d (HOSE:NHS) & khớp sổ closed_trades 100%",
                u1,
            ),
            (
                "U2_CEILING_BO_AND_NODE2_HTF",
                "+U2 · Mở trần động S4/S5 theo sàn & Fix Node2 cờ đuôi nheo [16%, 32%)",
                u2,
            ),
            (
                "U3_NARROW_DT2_AND_LEADER_LO3",
                "+U3 · Siết DT2 pha hẹp 2/3, chống mua đuổi & mở ADD_LO_3 trụ dẫn sóng",
                u3,
            ),
            (
                "U4_SLOT_ROTATION_AND_INTRADAY_PIT",
                "+U4 · Hoán đổi ghế có điều kiện khi kín slot & thăng hạng DT3->DT2 nội quý nhân quả",
                u4,
            ),
            (
                "U5_PRICE_VOL_CONCENTRATION_TP",
                "+U5 · Tập trung vốn & Chốt sóng thuần Giá–Khối lượng (Max 8 CP · TS T+4 · Đệm SMA50 1.2%)",
                u5,
            ),
            (
                "U6_PIT_BCTC_EPS_ROE_AND_ANTI_DILUTION",
                "+U6 · Lọc BCTC Quý PIT (IAS-33 EPS/ROE YoY, TT 96/2020 +45d/+60d/+90d & Chống Pha Loãng Giấy)",
                u6,
            ),
        ];
        if wfo_winning_cfg.enable_u7_index_breadth_divergence_defense {
            specs.push((
                "U7_INDEX_BREADTH_DIVERGENCE_DEFENSE",
                "+U7 · Phòng thủ Phân kỳ Chỉ số–Độ rộng (Kéo trụ xanh vỏ đỏ lòng) & Ưu tiên ghế EPS/ROE YoY",
                AutonomousSimConfig {
                    initial_cash_vnd,
                    ..wfo_winning_cfg.clone()
                },
            ));
        }

        let mut steps = Vec::with_capacity(specs.len());
        let mut prev_ret = 0.0_f64;
        let mut start_date = String::new();
        let mut end_date = String::new();

        for (idx, (step_id, label_vi, cfg)) in specs.into_iter().enumerate() {
            let rep = self.run(&cfg);
            if idx == 0 {
                start_date = rep.start_date.clone();
                end_date = rep.end_date.clone();
            }
            let find_cyc = |code: &str| {
                rep.cycle_scores
                    .iter()
                    .find(|c| c.cycle_code == code)
                    .map(|c| {
                        (
                            c.cycle_return_pct,
                            c.max_drawdown_pct,
                            c.alpha_vs_vnindex_pct,
                        )
                    })
                    .unwrap_or((0.0, 0.0, 0.0))
            };
            let (c1_ret, c1_dd, _) = find_cyc("C1_2010_2012");
            let (c4_ret, c4_dd, _) = find_cyc("C4_2020_2022");
            let (c5_ret, _, c5_alpha) = find_cyc("C5_2023_2026");
            let dig_2022_buys = rep
                .journal
                .iter()
                .filter(|j| {
                    j.ticker.ends_with("DIG")
                        && j.date.starts_with("2022-")
                        && j.action_kind.starts_with("BUY")
                })
                .count();
            let delta = if idx == 0 {
                0.0
            } else {
                rep.total_return_pct - prev_ret
            };
            prev_ret = rep.total_return_pct;
            steps.push(AblationLadderStepRow {
                step_index: idx,
                step_id: step_id.to_owned(),
                label_vi: label_vi.to_owned(),
                final_nav_vnd: rep.final_nav_vnd,
                total_return_pct: rep.total_return_pct,
                delta_return_vs_prev_pct: delta,
                cagr_pct: rep.cagr_pct,
                max_drawdown_pct: rep.max_drawdown_pct,
                sharpe_ratio: rep.sharpe_ratio,
                calmar_ratio: rep.calmar_ratio,
                profit_factor: rep.profit_factor,
                total_closed_trades: rep.total_closed_trades,
                c1_return_pct: c1_ret,
                c1_max_dd_pct: c1_dd,
                c4_return_pct: c4_ret,
                c4_max_dd_pct: c4_dd,
                c5_return_pct: c5_ret,
                c5_alpha_pct: c5_alpha,
                dig_2022_buys,
            });
        }

        AblationLadderReport {
            start_date,
            end_date,
            initial_cash_vnd,
            steps,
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
            pit_fundamentals: Vec::new(),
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
            pit_fundamentals: Vec::new(),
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

    #[test]
    fn u1_delisting_liquidation_and_dual_adj_raw_campaign_coordinates_hold() {
        let start_d = days_from_civil(2023, 1, 2);
        let mut vni = Vec::new();
        let mut nhs = Vec::new();
        let mut s_idx = 0usize;
        for i in 0..320 {
            let d = start_d + i;
            if crate::data::weekday_from_days(d) >= 5 {
                continue;
            }
            let vp = 1_050.0 + (s_idx as f64) * 1.4;
            vni.push(mk_candle(
                d,
                vp - 2.0,
                vp + 4.0,
                vp - 3.0,
                vp,
                550_000_000.0,
            ));

            // Stock builds tight 75-bar base, breaks out cleanly at bar 76 (triggering BUY_LO_1),
            // holds comfortably above SL with no pending exit, then halts/delists after bar 92!
            if s_idx <= 92 {
                let p = if s_idx < 75 {
                    25_000.0 + (((s_idx % 5) as f64) - 2.0) * 80.0
                } else {
                    25_600.0 + ((s_idx - 75) as f64) * 280.0
                };
                let vol = if (75..80).contains(&s_idx) {
                    3_600_000.0
                } else {
                    1_200_000.0
                };
                nhs.push(mk_candle(d, p - 100.0, p + 180.0, p - 130.0, p, vol));
            }
            s_idx += 1;
        }

        // Simulate a 2:1 stock split on bar 84 (`raw = 2x adj` prior to bar 84, `raw = 1x adj` on/after bar 84)
        // so the test exercises cross-split `RAW` vs `ADJ` campaign coordinate invariants!
        let mut nhs_raw = nhs.clone();
        for (idx, b) in nhs_raw.iter_mut().enumerate() {
            if idx < 84 {
                b.open *= 2.0;
                b.high *= 2.0;
                b.low *= 2.0;
                b.close *= 2.0;
                b.volume *= 0.5;
            }
        }

        let inputs = vec![AutonomousSymbolInput {
            ticker: "HOSE:NHS".to_owned(),
            symbol: "NHS".to_owned(),
            exchange: "HOSE".to_owned(),
            venue_limit_pct: 0.07,
            adjusted_candles: nhs,
            raw_unadjusted_candles: nhs_raw,
            qmv_real_by_ts: HashMap::new(),
            pit_fundamentals: Vec::new(),
        }];
        let sim = AutonomousTraderSim::new(&vni, &inputs, PitQuarterConfig::default());
        let rep = sim.run(&AutonomousSimConfig {
            start_ymd: (2023, 1, 2),
            end_ymd: (2024, 3, 31),
            ..AutonomousSimConfig::default()
        });

        let exit_all_cnt = rep
            .journal
            .iter()
            .filter(|j| j.action_kind == "EXIT_ALL")
            .count();
        assert_eq!(
            rep.closed_trades.len(),
            exit_all_cnt,
            "closed_trades count must match journal EXIT_ALL count 1:1 (including delisted >90d liquidation)"
        );
        if exit_all_cnt > 0 {
            assert!(
                rep.closed_trades
                    .iter()
                    .any(|t| t.exit_reason == crate::backtest::BacktestExitReason::UniverseRemoval),
                "Delisted >90d position without prior pending_exit_kind must liquidate via UniverseRemoval"
            );
        }

        for j in &rep.journal {
            assert!(j.campaign_id >= 1);
            assert!(rep.campaigns.iter().any(|c| c.campaign_id == j.campaign_id));
            assert!(j.adj_exec_price.unwrap_or(0.0) > 0.0);
            assert!(j.adj_stop_loss.unwrap_or(0.0) > 0.0);
            assert!(j.raw_stop_loss_vnd.unwrap_or(0.0) > 0.0);
            assert!(j.adj_target_price.unwrap_or(0.0) > 0.0);
            assert!(j.raw_target_price_vnd.unwrap_or(0.0) > 0.0);
            if j.action_kind != "FLOOR_LOCK_BLOCKED" {
                assert!(
                    (j.nominal_shares * j.raw_exec_price_vnd - j.gross_value_vnd).abs() < 1e-4,
                    "Accounting invariant failed on seq {}: {} * {} != {}",
                    j.seq,
                    j.nominal_shares,
                    j.raw_exec_price_vnd,
                    j.gross_value_vnd
                );
            }
        }
        for c in &rep.campaigns {
            assert!(c.adj_initial_sl < c.adj_avg_entry);
            assert!(c.adj_avg_entry < c.adj_target_price);
            assert!(c.raw_initial_sl_vnd < c.raw_avg_entry_vnd);
            assert!(c.raw_avg_entry_vnd < c.raw_target_price_vnd);
        }
    }

    #[test]
    fn u2b_high_tight_flag_reaccumulation_classifies_node2_not_node0_or_node5() {
        let base_d = days_from_civil(2024, 1, 2);
        let mut bars = Vec::new();
        // 50 bars steady base at 20,000 -> 30 bars markup to 32,000 -> 22 bars tight 3% flag at 32,200 (~+22% above rising SMA50)
        for i in 0..102 {
            let p = if i < 50 {
                20_000.0 + (i as f64) * 30.0
            } else if i < 80 {
                21_500.0 + ((i - 50) as f64) * 350.0
            } else {
                32_000.0 + (((i % 4) as f64) - 1.5) * 120.0
            };
            bars.push(mk_candle(
                base_d + i,
                p - 80.0,
                p + 140.0,
                p - 130.0,
                p,
                1_500_000.0,
            ));
        }
        let cyc = compute_qmv_smart_money_cycle(&bars);
        let last = cyc.last().unwrap();
        assert_eq!(
            last.node,
            QmvCycleNode::Node2Reaccum,
            "Tight high flag in [16%, 32%) above rising SMA20 >= SMA50 must classify as Node2Reaccum"
        );
    }

    #[test]
    fn u6_pit_bctc_vetoes_dilutive_losses_and_respects_public_visible_ts_causality() {
        let start_d = days_from_civil(2023, 1, 2);
        let mut vni = Vec::new();
        let mut stk = Vec::new();
        let mut quiet = Vec::new();
        let mut s_idx = 0usize;
        for i in 0..220 {
            let d = start_d + i;
            if crate::data::weekday_from_days(d) >= 5 {
                continue;
            }
            let vp = if s_idx < 70 {
                1_050.0 + (s_idx as f64) * 0.4
            } else {
                1_078.0 + ((s_idx - 70) as f64) * 3.2
            };
            vni.push(mk_candle(
                d,
                vp - 2.0,
                vp + 5.0,
                vp - 3.0,
                vp,
                600_000_000.0,
            ));
            let p = if s_idx < 60 {
                20_000.0 + (s_idx as f64) * 70.0
            } else if s_idx < 75 {
                24_200.0 + (((s_idx % 5) as f64) - 2.0) * 60.0
            } else {
                24_750.0 + ((s_idx - 75) as f64) * 320.0
            };
            let vol = if (75..82).contains(&s_idx) {
                4_200_000.0
            } else {
                1_300_000.0 + ((s_idx % 5) as f64) * 240_000.0
            };
            stk.push(mk_candle(d, p - 120.0, p + 80.0, p - 150.0, p, vol));
            let qp = 18_000.0 - (s_idx as f64) * 12.0;
            quiet.push(mk_candle(
                d,
                qp + 30.0,
                qp + 60.0,
                qp - 60.0,
                qp,
                600_000.0 + ((s_idx % 5) as f64) * 150_000.0,
            ));
            s_idx += 1;
        }
        let breakout_ts = stk[75].timestamp;
        let quiet_inp = AutonomousSymbolInput {
            ticker: "HOSE:QET".to_owned(),
            symbol: "QET".to_owned(),
            exchange: "HOSE".to_owned(),
            venue_limit_pct: 0.07,
            adjusted_candles: quiet.clone(),
            raw_unadjusted_candles: quiet,
            qmv_real_by_ts: HashMap::new(),
            pit_fundamentals: Vec::new(),
        };

        // 1. Visible loss/dilution BCTC (`public_visible_ts < breakout_ts`) MUST veto entry when U6 is ON,
        //    while allowing entry when U6 is OFF!
        let sim_loss_visible = AutonomousTraderSim::new(
            &vni,
            &[
                AutonomousSymbolInput {
                    ticker: "HOSE:FPT".to_owned(),
                    symbol: "FPT".to_owned(),
                    exchange: "HOSE".to_owned(),
                    venue_limit_pct: 0.07,
                    adjusted_candles: stk.clone(),
                    raw_unadjusted_candles: stk.clone(),
                    qmv_real_by_ts: HashMap::new(),
                    pit_fundamentals: vec![PitFundamentalObs {
                        fiscal_year: 2022,
                        fiscal_quarter: 4,
                        public_visible_ts: breakout_ts - 5 * 86_400,
                        eps_ttm: Some(-350.0),
                        eps_yoy_pct: Some(-120.0),
                        roe_pct: Some(-4.5),
                        net_profit_yoy_pct: Some(-40.0),
                        dilution_pct: Some(50.0),
                    }],
                },
                quiet_inp.clone(),
            ],
            PitQuarterConfig::default(),
        );
        let rep_u6_off = sim_loss_visible.run(&AutonomousSimConfig {
            start_ymd: (2023, 1, 2),
            end_ymd: (2023, 10, 31),
            u6_pit_fundamental_mode: PitFundamentalFilterMode::Off,
            ..AutonomousSimConfig::default()
        });
        let rep_u6_on = sim_loss_visible.run(&AutonomousSimConfig {
            start_ymd: (2023, 1, 2),
            end_ymd: (2023, 10, 31),
            u6_pit_fundamental_mode: PitFundamentalFilterMode::QualityVetoPlusGrowthConviction,
            ..AutonomousSimConfig::default()
        });
        assert!(
            !rep_u6_off.journal.is_empty(),
            "Price-volume breakout must trigger when U6 is Off"
        );
        assert!(
            rep_u6_on.journal.is_empty(),
            "U6 must veto breakout when TTM loss/negative ROE BCTC is already publicly visible"
        );

        // 1B. Collapsing profit + 100% external share dilution (`np_yoy = -95%`, `eps_yoy = -97.5%` ->
        //     broken naive `np - eps = 2.5%`, true `dilution_pct = 100%`!) MUST be vetoed!
        let sim_collapsing_diluter = AutonomousTraderSim::new(
            &vni,
            &[
                AutonomousSymbolInput {
                    ticker: "HOSE:FPT".to_owned(),
                    symbol: "FPT".to_owned(),
                    exchange: "HOSE".to_owned(),
                    venue_limit_pct: 0.07,
                    adjusted_candles: stk.clone(),
                    raw_unadjusted_candles: stk.clone(),
                    qmv_real_by_ts: HashMap::new(),
                    pit_fundamentals: vec![PitFundamentalObs {
                        fiscal_year: 2022,
                        fiscal_quarter: 4,
                        public_visible_ts: breakout_ts - 5 * 86_400,
                        eps_ttm: Some(250.0),
                        eps_yoy_pct: Some(-97.5),
                        roe_pct: Some(5.2),
                        net_profit_yoy_pct: Some(-95.0),
                        dilution_pct: Some(100.0),
                    }],
                },
                quiet_inp.clone(),
            ],
            PitQuarterConfig::default(),
        );
        let rep_dil_veto = sim_collapsing_diluter.run(&AutonomousSimConfig {
            start_ymd: (2023, 1, 2),
            end_ymd: (2023, 10, 31),
            u6_pit_fundamental_mode: PitFundamentalFilterMode::QualityAndAntiDilutionVeto,
            ..AutonomousSimConfig::default()
        });
        assert!(
            rep_dil_veto.journal.is_empty(),
            "100% external share dilution with collapsing profit (-95% -> -97.5% EPS) and 5.2% ROE must be vetoed!"
        );

        // 2. Zero Look-Ahead Invariant: If the loss BCTC is NOT YET publicly visible (`public_visible_ts > breakout_ts`),
        //    U6 MUST NOT peek into the future to veto the trade!
        let sim_loss_future = AutonomousTraderSim::new(
            &vni,
            &[
                AutonomousSymbolInput {
                    ticker: "HOSE:FPT".to_owned(),
                    symbol: "FPT".to_owned(),
                    exchange: "HOSE".to_owned(),
                    venue_limit_pct: 0.07,
                    adjusted_candles: stk.clone(),
                    raw_unadjusted_candles: stk.clone(),
                    qmv_real_by_ts: HashMap::new(),
                    pit_fundamentals: vec![PitFundamentalObs {
                        fiscal_year: 2023,
                        fiscal_quarter: 1,
                        public_visible_ts: stk.last().unwrap().timestamp + 30 * 86_400,
                        eps_ttm: Some(-350.0),
                        eps_yoy_pct: Some(-120.0),
                        roe_pct: Some(-4.5),
                        net_profit_yoy_pct: Some(-40.0),
                        dilution_pct: Some(50.0),
                    }],
                },
                quiet_inp.clone(),
            ],
            PitQuarterConfig::default(),
        );
        let rep_future = sim_loss_future.run(&AutonomousSimConfig {
            start_ymd: (2023, 1, 2),
            end_ymd: (2023, 10, 31),
            u6_pit_fundamental_mode: PitFundamentalFilterMode::QualityVetoPlusGrowthConviction,
            ..AutonomousSimConfig::default()
        });
        assert_eq!(
            rep_future.journal.len(),
            rep_u6_off.journal.len(),
            "Future un-disclosed BCTC must NEVER affect past entry decisions (zero look-ahead)"
        );

        // 3. Visible High-Growth Compounder BCTC (`ROE 26.5%, EPS YoY +28%`) passes U6 and records PIT tag in journal,
        //    while ETFs (`HOSE:FUEVFVND`) are strictly rejected from the cash-equity simulator!
        let sim_compounder = AutonomousTraderSim::new(
            &vni,
            &[
                AutonomousSymbolInput {
                    ticker: "HOSE:FUEVFVND".to_owned(),
                    symbol: "FUEVFVND".to_owned(),
                    exchange: "HOSE".to_owned(),
                    venue_limit_pct: 0.07,
                    adjusted_candles: stk.clone(),
                    raw_unadjusted_candles: stk.clone(),
                    qmv_real_by_ts: HashMap::new(),
                    pit_fundamentals: Vec::new(),
                },
                AutonomousSymbolInput {
                    ticker: "HOSE:FPT".to_owned(),
                    symbol: "FPT".to_owned(),
                    exchange: "HOSE".to_owned(),
                    venue_limit_pct: 0.07,
                    adjusted_candles: stk.clone(),
                    raw_unadjusted_candles: stk.clone(),
                    qmv_real_by_ts: HashMap::new(),
                    pit_fundamentals: vec![PitFundamentalObs {
                        fiscal_year: 2022,
                        fiscal_quarter: 4,
                        public_visible_ts: breakout_ts - 5 * 86_400,
                        eps_ttm: Some(5_100.0),
                        eps_yoy_pct: Some(28.0),
                        roe_pct: Some(26.5),
                        net_profit_yoy_pct: Some(28.0),
                        dilution_pct: Some(0.0),
                    }],
                },
                quiet_inp.clone(),
            ],
            PitQuarterConfig::default(),
        );
        let rep_comp = sim_compounder.run(&AutonomousSimConfig {
            start_ymd: (2023, 1, 2),
            end_ymd: (2023, 10, 31),
            u6_pit_fundamental_mode: PitFundamentalFilterMode::QualityVetoPlusGrowthConviction,
            ..AutonomousSimConfig::default()
        });
        assert!(!rep_comp.journal.is_empty());
        assert!(
            rep_comp.journal.iter().all(|j| j.ticker != "HOSE:FUEVFVND"),
            "Domestic ETFs must never be traded by the cash-equity AutonomousTraderSim"
        );
        assert!(
            rep_comp.journal[0].rationale_vi.contains("PIT Q4/2022")
                && rep_comp.journal[0].rationale_vi.contains("Dilution"),
            "Entry rationale must surface visible PIT BCTC + Dilution provenance, got: {}",
            rep_comp.journal[0].rationale_vi
        );

        // 4. Verify `Chặng 3A` `"Tờ Lệnh Sáng T+1"` (`armed_next_session_orders`) at signal close (`BUY_LO_1`)
        //    and on entry day (`HOLD_SL_RATCHET` / `ADD_LO_2`)!
        let sig_ts = rep_comp.journal[0].signal_bar_ts.expect("signal_bar_ts");
        let sig_ymd = crate::data::civil_from_days(sig_ts.div_euclid(86_400));
        let rep_t0_signal = sim_compounder.run(&AutonomousSimConfig {
            start_ymd: (2023, 1, 2),
            end_ymd: sig_ymd,
            u6_pit_fundamental_mode: PitFundamentalFilterMode::QualityVetoPlusGrowthConviction,
            ..AutonomousSimConfig::default()
        });
        let buy_ord = rep_t0_signal
            .armed_next_session_orders
            .iter()
            .find(|o| o.ticker == "HOSE:FPT" && o.action_kind == "BUY_LO_1")
            .expect("Armed BUY_LO_1 order for HOSE:FPT on signal EOD");
        assert_eq!(buy_ord.side, "BUY");
        assert!(buy_ord.nominal_shares >= 100.0 && (buy_ord.nominal_shares % 100.0).abs() < 1e-6);
        let max_chase = buy_ord.raw_max_ato_chase_vnd.expect("ATO gap ceiling");
        assert!(max_chase >= buy_ord.raw_order_price_vnd);
        assert!(max_chase <= buy_ord.raw_order_price_vnd * 1.0151);
        assert!(buy_ord.raw_stop_loss_vnd < buy_ord.raw_order_price_vnd);
        assert!(buy_ord.raw_target_price_vnd > buy_ord.raw_order_price_vnd);
        assert!(buy_ord.rationale_vi.contains("PIT Q4/2022"));
        assert!(buy_ord.rationale_vi.contains("Dilution +0.0%"));

        let entry_ymd =
            crate::data::civil_from_days(rep_comp.journal[0].timestamp.div_euclid(86_400));
        let rep_t1_open = sim_compounder.run(&AutonomousSimConfig {
            start_ymd: (2023, 1, 2),
            end_ymd: entry_ymd,
            u6_pit_fundamental_mode: PitFundamentalFilterMode::QualityVetoPlusGrowthConviction,
            ..AutonomousSimConfig::default()
        });
        assert!(
            rep_t1_open
                .armed_next_session_orders
                .iter()
                .any(|o| o.ticker == "HOSE:FPT"
                    && matches!(o.action_kind.as_str(), "HOLD_SL_RATCHET" | "ADD_LO_2")),
            "Open campaign must emit HOLD_SL_RATCHET or ADD_LO_2 in armed_next_session_orders, got {:?}",
            rep_t1_open.armed_next_session_orders
        );

        // 5. `v3.3.1` Stale / Evading BCTC Veto (`> 280` calendar days past period end):
        //    A company that filed Q1/2021 (`period_end = 2021-03-31`) and stopped filing BCTC must NOT
        //    silently slip past U6 in 2023 when `pit_has_bctc == false`!
        let stk_evade = stk.clone();
        let quiet_evade = quiet_inp.adjusted_candles.clone();
        let sim_evade = AutonomousTraderSim::new(
            &vni,
            &[
                AutonomousSymbolInput {
                    ticker: "HOSE:FPT".to_owned(),
                    symbol: "FPT".to_owned(),
                    exchange: "HOSE".to_owned(),
                    venue_limit_pct: 0.07,
                    adjusted_candles: stk_evade.clone(),
                    raw_unadjusted_candles: stk_evade,
                    qmv_real_by_ts: HashMap::new(),
                    pit_fundamentals: vec![PitFundamentalObs {
                        fiscal_year: 2021,
                        fiscal_quarter: 1,
                        public_visible_ts: days_from_civil(2021, 5, 1) * 86_400,
                        eps_ttm: Some(5_100.0),
                        eps_yoy_pct: Some(28.0),
                        roe_pct: Some(26.5),
                        net_profit_yoy_pct: Some(28.0),
                        dilution_pct: Some(0.0),
                    }],
                },
                AutonomousSymbolInput {
                    ticker: "HOSE:GAS".to_owned(),
                    symbol: "GAS".to_owned(),
                    exchange: "HOSE".to_owned(),
                    venue_limit_pct: 0.07,
                    adjusted_candles: quiet_evade.clone(),
                    raw_unadjusted_candles: quiet_evade,
                    qmv_real_by_ts: HashMap::new(),
                    pit_fundamentals: Vec::new(),
                },
            ],
            PitQuarterConfig::default(),
        );
        let rep_evade = sim_evade.run(&AutonomousSimConfig {
            start_ymd: (2023, 1, 2),
            end_ymd: (2023, 10, 31),
            u6_pit_fundamental_mode: PitFundamentalFilterMode::QualityVetoPlusPureRankConviction,
            ..AutonomousSimConfig::default()
        });
        assert!(
            rep_evade.journal.is_empty(),
            "Suspended/evading shell > 280d past last BCTC period end MUST be hard-vetoed by U6!"
        );
    }

    #[test]
    fn live_default_config_disables_washout_s2_entries_while_archival_v321_retains_it() {
        let live_cfg = AutonomousSimConfig::default();
        assert!(
            !live_cfg.allow_washout_s2_entries,
            "Live AutonomousSimConfig::default() must disable S2 washout entries by default"
        );
        assert!(
            AutonomousSimConfig::v321_baseline().allow_washout_s2_entries,
            "Archival v321_baseline benchmark must preserve historical S2 flag"
        );
        assert!(
            AutonomousSimConfig::v321_unified_cand_c().allow_washout_s2_entries,
            "Archival v321_unified_cand_c benchmark must preserve historical S2 flag"
        );
    }
}
