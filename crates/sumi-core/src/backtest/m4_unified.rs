//! Milestone M4 Unified Quantitative Engines:
//! 1. [`SixPartInventorySimulator`] (`Đảo Kho 6 Phần: 4/6..5/6 Core + 1/6..2/6 Rotating` vs `Buy & Hold`)
//! 2. [`TwoWayDerivativesEngine`] (`S11` Multi-Timeframe Causal `Medio HTF × Nukida 123BO LTF` `T+0` `Long/Short` for `VN30F1M` & Crypto)
//! 3. [`compute_mfe_optimal_r_table`] (`Nukida` Empirical `Max R (MFE)` Distribution & `Optimal Fixed R` Selector)
//! 4. [`run_qmv_pa_ablation_study`] (Controlled 5-Variant Rule-Removal Ablation Study)

use serde::{Deserialize, Serialize};

use crate::data::Timeframe;
use crate::indicators::{
    MedioTrendState, NukidaDirection, NukidaLimitOrderState, compute_pa_medio_structure,
    compute_pa_nukida_123bo, compute_qmv_blackbox_v2, compute_qmv_zone_3touch,
    step_nukida_pending_limit,
};
use crate::model::Candle;
use crate::trading::PositionSide;

use super::engine::{BacktestRunOptions, run_backtest_with_options};
use super::metrics::{
    BacktestEquityPoint, BacktestExitReason, BacktestTearsheet, BacktestTrade, compute_tearsheet,
};
use super::strategy::BacktestConfig;

// ============================================================================
// 1. Six-Part Inventory Rotation Simulator (`Đảo Kho 6 Phần QMV`)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SixPartInventoryConfig {
    pub initial_shares: f64,
    /// Core untouched inventory parts out of 6 (`4` = `4/6` core + `2/6` rotating; `5` = `5/6` core + `1/6` rotating).
    pub core_parts_of_6: u8,
    pub lot_step: f64,
    pub commission_bps: f64,
    pub tax_sell_bps: f64,
    pub slippage_bps: f64,
    pub z50_sell_zone: f64,
    pub z50_buyback_zone: f64,
    pub enforce_t2_settlement: bool,
    /// `v3.2.1` Regime Gate (`§5.1.7`): pauses resistance trimming during strong `Close > SMA50 && SMA20 >= SMA50`
    /// bull waves so secular compounders keep `6/6` inventory instead of selling `2/6` early and buying back higher.
    #[serde(default = "default_true_flag")]
    pub pause_rotation_in_bull_regime: bool,
}

const fn default_true_flag() -> bool {
    true
}

impl Default for SixPartInventoryConfig {
    fn default() -> Self {
        Self {
            initial_shares: 6_000.0,
            core_parts_of_6: 4,
            lot_step: 100.0,
            commission_bps: 15.0,
            tax_sell_bps: 10.0,
            slippage_bps: 3.0,
            z50_sell_zone: 72.0,
            z50_buyback_zone: 34.0,
            enforce_t2_settlement: true,
            pause_rotation_in_bull_regime: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SixPartRotationEvent {
    pub bar_index: usize,
    pub timestamp: i64,
    /// `"SELL_ROTATE"` | `"COVER_PULLBACK"` | `"COVER_BREAKOUT"`
    pub action: String,
    pub shares: f64,
    pub exec_price: f64,
    pub fee_and_tax: f64,
    pub pocket_cash_after: f64,
    pub total_shares_after: f64,
    pub note_vi: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SixPartInventoryReport {
    pub initial_shares: f64,
    pub core_shares: f64,
    pub rotating_shares: f64,
    pub initial_stock_value: f64,
    pub final_total_value: f64,
    pub buy_and_hold_final_value: f64,
    pub alpha_vs_buy_hold_pct: f64,
    pub net_pocket_cash_generated: f64,
    pub effective_cost_basis_reduction_pct: f64,
    pub final_shares_held: f64,
    pub completed_rotations: usize,
    pub max_drawdown_pct: f64,
    pub buy_hold_max_drawdown_pct: f64,
    pub events: Vec<SixPartRotationEvent>,
    pub equity_curve: Vec<BacktestEquityPoint>,
}

/// Simulates QMV's 6-Part Inventory Rotation (`4/6..5/6` Core + `1/6..2/6` Rotating) causally vs `Buy & Hold`.
#[must_use]
pub fn run_six_part_inventory_sim(
    candles: &[Candle],
    cfg: SixPartInventoryConfig,
) -> SixPartInventoryReport {
    if candles.len() < 5 {
        return SixPartInventoryReport {
            initial_shares: cfg.initial_shares,
            core_shares: cfg.initial_shares,
            rotating_shares: 0.0,
            initial_stock_value: 0.0,
            final_total_value: 0.0,
            buy_and_hold_final_value: 0.0,
            alpha_vs_buy_hold_pct: 0.0,
            net_pocket_cash_generated: 0.0,
            effective_cost_basis_reduction_pct: 0.0,
            final_shares_held: cfg.initial_shares,
            completed_rotations: 0,
            max_drawdown_pct: 0.0,
            buy_hold_max_drawdown_pct: 0.0,
            events: Vec::new(),
            equity_curve: Vec::new(),
        };
    }

    let core_parts = cfg.core_parts_of_6.clamp(4, 5) as f64;
    let lot = if cfg.lot_step >= 1.0 {
        cfg.lot_step
    } else {
        1.0
    };
    let total_sh = ((cfg.initial_shares.max(lot * 6.0)) / lot).floor() * lot;
    let mut rot_sh = (((total_sh * (6.0 - core_parts) / 6.0) / lot).floor() * lot).max(lot);
    if rot_sh >= total_sh {
        rot_sh = lot;
    }
    let core_sh = (total_sh - rot_sh).max(0.0);

    let first_px = candles[0].close.max(1e-6);
    let initial_val = total_sh * first_px;

    let bb_v2 = compute_qmv_blackbox_v2(candles, 1.15);
    let zones = compute_qmv_zone_3touch(candles);
    let medio = compute_pa_medio_structure(candles);

    let mut held_rot_sh = rot_sh;
    let mut pocket_cash = 0.0_f64;
    let mut last_sold_px: Option<f64> = None;
    let mut rot_unlock_bar: usize = 0;
    let mut last_action_bar: usize = 0;
    let mut pending_action: Option<&'static str> = None;
    let mut completed_rotations = 0usize;
    let mut events = Vec::new();
    let mut equity_curve = Vec::with_capacity(candles.len());

    let mut peak_eq = initial_val;
    let mut max_dd_pct = 0.0_f64;
    let mut bh_peak = initial_val;
    let mut bh_max_dd_pct = 0.0_f64;

    let slip = cfg.slippage_bps.max(0.0) * 1e-4;
    let comm = cfg.commission_bps.max(0.0) * 1e-4;
    let tax = cfg.tax_sell_bps.max(0.0) * 1e-4;

    for i in 0..candles.len() {
        let c = &candles[i];
        // Execute pending rotation order from `Close[i-1]` at `Open[i]`!
        if let Some(act) = pending_action.take()
            && c.open.is_finite()
            && c.open > 0.0
        {
            match act {
                "SELL_ROTATE" if held_rot_sh > 0.0 && i >= rot_unlock_bar => {
                    let exec_px = c.open * (1.0 - slip);
                    let gross = held_rot_sh * exec_px;
                    let fee = gross * (comm + tax);
                    pocket_cash += gross - fee;
                    last_sold_px = Some(exec_px);
                    let sold_qty = held_rot_sh;
                    held_rot_sh = 0.0;
                    last_action_bar = i;
                    events.push(SixPartRotationEvent {
                        bar_index: i,
                        timestamp: c.timestamp,
                        action: "SELL_ROTATE".to_owned(),
                        shares: sold_qty,
                        exec_price: exec_px,
                        fee_and_tax: fee,
                        pocket_cash_after: pocket_cash,
                        total_shares_after: core_sh,
                        note_vi: "Bán lướt 1–2/6 kho tại vùng Bão hòa / Kháng cự".to_owned(),
                    });
                }
                "COVER_PULLBACK" | "COVER_BREAKOUT" if held_rot_sh == 0.0 => {
                    let exec_px = c.open * (1.0 + slip);
                    let cost = rot_sh * exec_px;
                    let fee = cost * comm;
                    pocket_cash -= cost + fee;
                    held_rot_sh = rot_sh;
                    completed_rotations += 1;
                    last_action_bar = i;
                    let hold_req = if cfg.enforce_t2_settlement {
                        if c.timestamp < 1_661_731_200 { 3 } else { 2 }
                    } else {
                        0
                    };
                    rot_unlock_bar = i + hold_req;
                    events.push(SixPartRotationEvent {
                        bar_index: i,
                        timestamp: c.timestamp,
                        action: act.to_owned(),
                        shares: rot_sh,
                        exec_price: exec_px,
                        fee_and_tax: fee,
                        pocket_cash_after: pocket_cash,
                        total_shares_after: core_sh + held_rot_sh,
                        note_vi: if act == "COVER_PULLBACK" {
                            "Cover lại đủ cổ phiếu tại Hỗ trợ / Cạn cung (hạ giá vốn)".to_owned()
                        } else {
                            "Cover bắt buộc khi Vượt cản thành công (bảo toàn đủ kho)".to_owned()
                        },
                    });
                }
                _ => {}
            }
        }

        let cur_sh = core_sh + held_rot_sh;
        let eq = (cur_sh * c.close + pocket_cash).max(0.0);
        peak_eq = peak_eq.max(eq);
        let dd_abs = (peak_eq - eq).max(0.0);
        let uw_pct = if peak_eq > 0.0 {
            -((dd_abs / peak_eq) * 100.0)
        } else {
            0.0
        };
        max_dd_pct = max_dd_pct.max(-uw_pct);

        let bh_eq = total_sh * c.close;
        bh_peak = bh_peak.max(bh_eq);
        if bh_peak > 0.0 && bh_eq < bh_peak {
            bh_max_dd_pct = bh_max_dd_pct.max(((bh_peak - bh_eq) / bh_peak) * 100.0);
        }

        equity_curve.push(BacktestEquityPoint {
            bar_index: i,
            timestamp: c.timestamp,
            equity: eq,
            cash: pocket_cash,
            drawdown_abs: dd_abs,
            underwater_pct: uw_pct,
            position_qty: cur_sh,
        });

        // Evaluate causal signal at `Close[i]` for `Open[i+1]` with Medio/MA20 Trend Filter & Swing Cooldown (`BUG-V32-021`):
        if i + 1 < candles.len() && i >= 20 && i >= last_action_bar.saturating_add(10) {
            let sma10: f64 = candles[i + 1 - 10..=i].iter().map(|b| b.close).sum::<f64>() / 10.0;
            let sma20: f64 = candles[i + 1 - 20..=i].iter().map(|b| b.close).sum::<f64>() / 20.0;
            let sma50_opt: Option<f64> = (i >= 49)
                .then(|| candles[i + 1 - 50..=i].iter().map(|b| b.close).sum::<f64>() / 50.0);
            let z05 = bb_v2.bars.get(i).map_or(50.0, |b| b.z50_safe_t05);
            let zp = zones.get(i);
            let m_trend = medio.get(i).map_or(MedioTrendState::Undefined, |m| m.trend);
            let range = (c.high - c.low).max(1e-9);
            let upper_wick_ratio = (c.high - c.close.max(c.open)).max(0.0) / range;
            let stall_or_red = c.close < c.open || upper_wick_ratio >= 0.45;
            let accelerating_uptrend = m_trend == MedioTrendState::Uptrend && c.close >= sma20;
            let bull_regime_locked = cfg.pause_rotation_in_bull_regime
                && sma50_opt.is_some_and(|m50| c.close > m50 && sma20 >= m50 * 0.99);

            if held_rot_sh > 0.0 && i + 1 >= rot_unlock_bar && !accelerating_uptrend {
                let near_res = zp
                    .and_then(|z| z.resistance_zone_lower)
                    .is_some_and(|r| c.high >= r * 0.995 && stall_or_red);
                let defensive_trend_break = m_trend == MedioTrendState::Downtrend
                    && c.close < sma20
                    && sma10 < sma20
                    && c.close < c.open;
                let range_resistance_trim =
                    !bull_regime_locked && stall_or_red && z05 >= cfg.z50_sell_zone && near_res;
                if defensive_trend_break || range_resistance_trim {
                    pending_action = Some("SELL_ROTATE");
                }
            } else if held_rot_sh == 0.0
                && let Some(sold_px) = last_sold_px
            {
                let discount_stabilized = c.close <= sold_px * 0.955
                    && c.close >= c.open
                    && (z05 <= cfg.z50_buyback_zone
                        || m_trend == MedioTrendState::Uptrend
                        || (c.close > sma10 && sma10 >= sma20));
                let medio_uptrend_reclaim = m_trend == MedioTrendState::Uptrend
                    && c.close > sma20
                    && sma10 >= sma20
                    && c.close > c.open;
                if discount_stabilized {
                    pending_action = Some("COVER_PULLBACK");
                } else if medio_uptrend_reclaim {
                    pending_action = Some("COVER_BREAKOUT");
                }
            }
        }
    }

    let last_px = candles.last().map_or(first_px, |c| c.close);
    let final_shares = core_sh + held_rot_sh;
    // Mark any uncovered rotating tranche at final market price so share comparison is apples-to-apples
    let final_total_value = final_shares * last_px + pocket_cash;
    let buy_and_hold_final_value = total_sh * last_px;
    let alpha_vs_buy_hold_pct = if initial_val > 0.0 {
        ((final_total_value - buy_and_hold_final_value) / initial_val) * 100.0
    } else {
        0.0
    };
    let effective_cost_basis_reduction_pct = if initial_val > 0.0 {
        (pocket_cash / initial_val) * 100.0
    } else {
        0.0
    };

    SixPartInventoryReport {
        initial_shares: total_sh,
        core_shares: core_sh,
        rotating_shares: rot_sh,
        initial_stock_value: initial_val,
        final_total_value,
        buy_and_hold_final_value,
        alpha_vs_buy_hold_pct,
        net_pocket_cash_generated: pocket_cash,
        effective_cost_basis_reduction_pct,
        final_shares_held: final_shares,
        completed_rotations,
        max_drawdown_pct: max_dd_pct,
        buy_hold_max_drawdown_pct: bh_max_dd_pct,
        events,
        equity_curve,
    }
}

// ============================================================================
// 2. Two-Way Derivatives Engine (`S11` VN30F1M & Crypto T+0 Long/Short)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TwoWayDerivativesConfig {
    pub initial_nav: f64,
    /// Risk per trade as `%` of current NAV (`1.0..=2.0%`).
    pub risk_pct_per_trade: f64,
    /// Contract point multiplier (`100_000.0` VND/pt for `HNX:VN30F1!`, `1.0` for Crypto).
    pub contract_multiplier: f64,
    /// Minimum price tick (`0.1` for `VN30F1!`).
    pub tick_size: f64,
    /// Round-turn or per-side fee per contract in quote currency.
    pub fee_per_contract: f64,
    pub slippage_points: f64,
    /// Psychological daily loss circuit breaker in `R` (`2.0` -> stops trading for the day at `-2.0R`).
    pub daily_loss_limit_r: f64,
    /// Moves protective Stop-Loss to `entry_price` once unrealized profit reaches `+1.0R`.
    pub auto_breakeven_at_1r: bool,
    /// Uses Retest Limit at `touch_line` and auto-cancels if price runs `>= 1.5R` away without filling.
    pub use_retest_limit_with_1_5r_cancel: bool,
    pub target_rr: f64,
    /// Opt-in Dial (`Mũi A`, default `false`): allows `S11` counter-trend reversal on causal Liquidity Sweep + `123BO` with `Room >= 1.5R` without waiting for lagging `HTF Medio` flip.
    #[serde(default)]
    pub s11_relax_htf_bias_on_sweep: bool,
}

impl Default for TwoWayDerivativesConfig {
    fn default() -> Self {
        Self {
            initial_nav: 500_000_000.0,
            risk_pct_per_trade: 1.0,
            contract_multiplier: 100_000.0,
            tick_size: 0.1,
            fee_per_contract: 5_000.0,
            slippage_points: 0.1,
            daily_loss_limit_r: 2.0,
            auto_breakeven_at_1r: true,
            use_retest_limit_with_1_5r_cancel: false,
            target_rr: 2.5,
            s11_relax_htf_bias_on_sweep: false,
        }
    }
}

/// Strictly causal $O(1)$ detector for a Liquidity Sweep of nearest prior swing high/low
/// followed by a confirmed Nukida `123BO` breakout at `breakout_idx` (`Mũi A Dial 3`).
pub(crate) fn detect_causal_liquidity_sweep_before_123bo(
    candles: &[Candle],
    bo: &crate::indicators::Nukida123BoPattern,
    breakout_idx: usize,
) -> bool {
    if breakout_idx >= candles.len() || bo.p1_idx >= breakout_idx || bo.p1_prime_idx >= breakout_idx
    {
        return false;
    }
    let struct_start = bo.p1_idx.saturating_sub(8);
    let prior_end = struct_start;
    let prior_start = prior_end.saturating_sub(35);
    match bo.direction {
        NukidaDirection::Long => {
            let recent_trough = candles[struct_start..=bo.p1_prime_idx]
                .iter()
                .map(|c| c.low)
                .fold(f64::INFINITY, f64::min);
            let external_sweep = if prior_start < prior_end {
                let prior_swing_low = candles[prior_start..prior_end]
                    .iter()
                    .map(|c| c.low)
                    .fold(f64::INFINITY, f64::min);
                prior_swing_low.is_finite()
                    && recent_trough < prior_swing_low
                    && candles[breakout_idx].close > prior_swing_low
            } else {
                false
            };
            let internal_sweep = if struct_start < bo.p1_idx {
                let pre_p1_low = candles[struct_start..bo.p1_idx]
                    .iter()
                    .map(|c| c.low)
                    .fold(f64::INFINITY, f64::min);
                pre_p1_low.is_finite()
                    && bo.p1_prime_price < pre_p1_low
                    && candles[bo.p1_prime_idx].close >= pre_p1_low
            } else {
                false
            };
            external_sweep || internal_sweep
        }
        NukidaDirection::Short => {
            let recent_peak = candles[struct_start..=bo.p1_prime_idx]
                .iter()
                .map(|c| c.high)
                .fold(f64::NEG_INFINITY, f64::max);
            let external_sweep = if prior_start < prior_end {
                let prior_swing_high = candles[prior_start..prior_end]
                    .iter()
                    .map(|c| c.high)
                    .fold(f64::NEG_INFINITY, f64::max);
                prior_swing_high.is_finite()
                    && recent_peak > prior_swing_high
                    && candles[breakout_idx].close < prior_swing_high
            } else {
                false
            };
            let internal_sweep = if struct_start < bo.p1_idx {
                let pre_p1_high = candles[struct_start..bo.p1_idx]
                    .iter()
                    .map(|c| c.high)
                    .fold(f64::NEG_INFINITY, f64::max);
                pre_p1_high.is_finite()
                    && bo.p1_prime_price > pre_p1_high
                    && candles[bo.p1_prime_idx].close <= pre_p1_high
            } else {
                false
            };
            external_sweep || internal_sweep
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TwoWayDerivativesReport {
    pub tearsheet: BacktestTearsheet,
    pub trades: Vec<BacktestTrade>,
    pub equity_curve: Vec<BacktestEquityPoint>,
    pub long_trades: usize,
    pub short_trades: usize,
    pub breakeven_shifts: usize,
    pub cancelled_runaway_limits: usize,
    pub circuit_breaker_days: usize,
}

#[inline]
fn round_to_tick(px: f64, tick: f64) -> f64 {
    if tick <= 1e-9 || !px.is_finite() {
        px
    } else {
        (px / tick).round() * tick
    }
}

/// Executes `S11` Pure Medio HTF Keylevel × Nukida LTF `123BO` Two-Way `T+0` (`Long & Short`),
/// enforcing strictly causal closed-HTF bar alignment (`htf_close_ts <= ltf_close_ts`).
#[must_use]
pub fn run_two_way_derivatives_s11(
    ltf_candles: &[Candle],
    ltf_tf: Timeframe,
    htf_candles: &[Candle],
    htf_tf: Timeframe,
    cfg: TwoWayDerivativesConfig,
) -> TwoWayDerivativesReport {
    let nav0 = cfg.initial_nav.max(1_000.0);
    if ltf_candles.len() < 25 || htf_candles.len() < 10 {
        return TwoWayDerivativesReport {
            tearsheet: BacktestTearsheet::empty(nav0),
            trades: Vec::new(),
            equity_curve: Vec::new(),
            long_trades: 0,
            short_trades: 0,
            breakeven_shifts: 0,
            cancelled_runaway_limits: 0,
            circuit_breaker_days: 0,
        };
    }

    let htf_medio = compute_pa_medio_structure(htf_candles);
    let ltf_nukida = compute_pa_nukida_123bo(ltf_candles);
    let ltf_is_daily_swing = ltf_tf.seconds() >= 86_400 && ltf_candles.len() >= 120;
    let ltf_medio = if ltf_is_daily_swing {
        compute_pa_medio_structure(ltf_candles)
    } else {
        Vec::new()
    };
    let htf_span = htf_tf.seconds().max(60) - 1;
    let ltf_span = ltf_tf.seconds().max(60) - 1;
    let mult = cfg.contract_multiplier.max(1.0);
    let tick = cfg.tick_size.max(0.0);

    #[derive(Clone, Copy)]
    struct OpenDerivPos {
        side: PositionSide,
        contracts: f64,
        entry_bar: usize,
        entry_ts: i64,
        entry_px: f64,
        stop_px: f64,
        tp_px: f64,
        one_r_pts: f64,
        entry_fee: f64,
        moved_be: bool,
        mae_pct: f64,
        mfe_pct: f64,
    }

    #[derive(Clone, Copy)]
    struct WorkingLimit {
        dir: NukidaDirection,
        touch_line: f64,
        stop_loss: f64,
        one_r: f64,
        created_bar: usize,
    }

    let mut cash = nav0;
    let mut peak_eq = nav0;
    let mut pos: Option<OpenDerivPos> = None;
    let mut pending_mkt: Option<(NukidaDirection, f64, f64)> = None;
    let mut working_lim: Option<WorkingLimit> = None;

    let mut trades = Vec::new();
    let mut equity_curve = Vec::with_capacity(ltf_candles.len());
    let mut next_id = 1_u64;
    let mut long_trades = 0usize;
    let mut short_trades = 0usize;
    let mut breakeven_shifts = 0usize;
    let mut cancelled_runaway_limits = 0usize;
    let mut circuit_breaker_days = 0usize;

    let mut cur_ict_day: Option<i64> = None;
    let mut daily_r_accum = 0.0_f64;
    let mut day_halted = false;

    for i in 0..ltf_candles.len() {
        let bar = &ltf_candles[i];
        let ict_day = (bar.timestamp + 7 * 3600).div_euclid(86_400);
        if cur_ict_day != Some(ict_day) {
            cur_ict_day = Some(ict_day);
            daily_r_accum = 0.0;
            day_halted = false;
        }

        // 1. Fill pending next-open Market order if flat and not halted:
        if let Some((dir, sl_raw, one_r)) = pending_mkt.take()
            && pos.is_none()
            && !day_halted
            && bar.open.is_finite()
            && bar.open > 0.0
        {
            let side = match dir {
                NukidaDirection::Long => PositionSide::Long,
                NukidaDirection::Short => PositionSide::Short,
            };
            let exec_px = round_to_tick(bar.open + side.sign() * cfg.slippage_points, tick);
            let eff_r = (exec_px - sl_raw).abs().max(one_r).max(tick.max(1e-4));
            let risk_vnd = cash * (cfg.risk_pct_per_trade.clamp(0.2, 5.0) * 0.01);
            let contracts = (risk_vnd / (eff_r * mult)).floor().max(1.0);
            let fee_in = contracts * cfg.fee_per_contract;
            if fee_in < cash {
                cash -= fee_in;
                let stop_px = round_to_tick(exec_px - side.sign() * eff_r, tick);
                let tp_px =
                    round_to_tick(exec_px + side.sign() * cfg.target_rr.max(1.2) * eff_r, tick);
                pos = Some(OpenDerivPos {
                    side,
                    contracts,
                    entry_bar: i,
                    entry_ts: bar.timestamp,
                    entry_px: exec_px,
                    stop_px,
                    tp_px,
                    one_r_pts: eff_r,
                    entry_fee: fee_in,
                    moved_be: false,
                    mae_pct: 0.0,
                    mfe_pct: 0.0,
                });
            }
        }

        // 2. Step pending Retest Limit order (with >= 1.5R runaway auto-cancel!):
        if let Some(lim) = working_lim
            && pos.is_none()
            && !day_halted
        {
            let st = step_nukida_pending_limit(
                lim.dir,
                lim.touch_line,
                lim.one_r,
                i.saturating_sub(lim.created_bar),
                12,
                bar,
            );
            match st {
                NukidaLimitOrderState::CancelledRunaway => {
                    cancelled_runaway_limits += 1;
                    working_lim = None;
                }
                NukidaLimitOrderState::CancelledStale => {
                    working_lim = None;
                }
                NukidaLimitOrderState::FilledOnRetest => {
                    working_lim = None;
                    let side = match lim.dir {
                        NukidaDirection::Long => PositionSide::Long,
                        NukidaDirection::Short => PositionSide::Short,
                    };
                    let exec_px = round_to_tick(lim.touch_line, tick);
                    let eff_r = lim.one_r.max(tick.max(1e-4));
                    let risk_vnd = cash * (cfg.risk_pct_per_trade.clamp(0.2, 5.0) * 0.01);
                    let contracts = (risk_vnd / (eff_r * mult)).floor().max(1.0);
                    let fee_in = contracts * cfg.fee_per_contract;
                    if fee_in < cash {
                        cash -= fee_in;
                        pos = Some(OpenDerivPos {
                            side,
                            contracts,
                            entry_bar: i,
                            entry_ts: bar.timestamp,
                            entry_px: exec_px,
                            stop_px: round_to_tick(lim.stop_loss, tick),
                            tp_px: round_to_tick(
                                exec_px + side.sign() * cfg.target_rr.max(1.2) * eff_r,
                                tick,
                            ),
                            one_r_pts: eff_r,
                            entry_fee: fee_in,
                            moved_be: false,
                            mae_pct: 0.0,
                            mfe_pct: 0.0,
                        });
                    }
                }
                _ => {}
            }
        }

        // 3. Evaluate intrabar SL / TP & Auto-Breakeven at +1.0R:
        if let Some(mut p) = pos.take() {
            let fav_px = match p.side {
                PositionSide::Long => bar.high,
                PositionSide::Short => bar.low,
            };
            let adv_px = match p.side {
                PositionSide::Long => bar.low,
                PositionSide::Short => bar.high,
            };
            let mfe_rel = p.side.sign() * ((fav_px - p.entry_px) / p.entry_px.max(1e-6)) * 100.0;
            let mae_rel = p.side.sign() * ((adv_px - p.entry_px) / p.entry_px.max(1e-6)) * 100.0;
            p.mfe_pct = p.mfe_pct.max(mfe_rel.max(0.0));
            p.mae_pct = p.mae_pct.min(mae_rel.min(0.0));

            let sl_hit = match p.side {
                PositionSide::Long => bar.low <= p.stop_px,
                PositionSide::Short => bar.high >= p.stop_px,
            };
            let tp_hit = match p.side {
                PositionSide::Long => bar.high >= p.tp_px,
                PositionSide::Short => bar.low <= p.tp_px,
            };

            if sl_hit || tp_hit {
                // Pessimistic SL-before-TP on dual-touch bars
                let (exit_px, reason) = if sl_hit {
                    (
                        round_to_tick(p.stop_px - p.side.sign() * cfg.slippage_points, tick),
                        if p.moved_be {
                            BacktestExitReason::TrailingStop
                        } else {
                            BacktestExitReason::StopLoss
                        },
                    )
                } else {
                    (p.tp_px, BacktestExitReason::TakeProfit)
                };
                let fee_out = p.contracts * cfg.fee_per_contract;
                let gross = p.side.sign() * (exit_px - p.entry_px) * p.contracts * mult;
                let net = gross - p.entry_fee - fee_out;
                cash = (cash + gross - fee_out).max(0.0);
                let one_r_vnd = (p.one_r_pts * p.contracts * mult).max(1e-6);
                let r_mult = net / one_r_vnd;
                daily_r_accum += r_mult;
                if !day_halted && daily_r_accum <= -cfg.daily_loss_limit_r.abs() {
                    day_halted = true;
                    circuit_breaker_days += 1;
                }
                match p.side {
                    PositionSide::Long => long_trades += 1,
                    PositionSide::Short => short_trades += 1,
                }
                let notional = (p.entry_px * p.contracts * mult).max(1e-6);
                trades.push(BacktestTrade {
                    trade_id: next_id,
                    side: p.side,
                    quantity: p.contracts,
                    entry_bar_index: p.entry_bar,
                    exit_bar_index: i,
                    entry_timestamp: p.entry_ts,
                    exit_timestamp: bar.timestamp,
                    entry_price: p.entry_px,
                    exit_price: exit_px,
                    bars_held: i.saturating_sub(p.entry_bar),
                    gross_pnl: gross,
                    entry_fee: p.entry_fee,
                    exit_fee: fee_out,
                    exit_tax: 0.0,
                    net_pnl: net,
                    return_pct: (net / notional) * 100.0,
                    r_multiple: Some(r_mult),
                    mae_pct: p.mae_pct,
                    mfe_pct: p.mfe_pct,
                    exit_reason: reason,
                });
                next_id += 1;
            } else {
                // Post-bar Auto-Breakeven once favorable excursion >= +1.0R!
                if cfg.auto_breakeven_at_1r && !p.moved_be {
                    let reached_1r = match p.side {
                        PositionSide::Long => bar.high >= p.entry_px + p.one_r_pts,
                        PositionSide::Short => bar.low <= p.entry_px - p.one_r_pts,
                    };
                    if reached_1r {
                        p.stop_px = p.entry_px;
                        p.moved_be = true;
                        breakeven_shifts += 1;
                    }
                }
                pos = Some(p);
            }
        }

        // 4. Mark-to-market equity point:
        let unreal = pos.map_or(0.0, |p| {
            p.side.sign() * (bar.close - p.entry_px) * p.contracts * mult
        });
        let eq = (cash + unreal).max(0.0);
        peak_eq = peak_eq.max(eq);
        let dd_abs = (peak_eq - eq).max(0.0);
        let uw_pct = if peak_eq > 0.0 {
            -((dd_abs / peak_eq) * 100.0)
        } else {
            0.0
        };
        equity_curve.push(BacktestEquityPoint {
            bar_index: i,
            timestamp: bar.timestamp,
            equity: eq,
            cash,
            drawdown_abs: dd_abs,
            underwater_pct: uw_pct,
            position_qty: pos.map_or(0.0, |p| p.side.sign() * p.contracts),
        });

        // 5. Evaluate strictly causal HTF Medio × LTF Nukida 123BO at `Close[i]`:
        if i + 1 < ltf_candles.len() && pos.is_none() && !day_halted {
            let ltf_close_ts = bar.timestamp.saturating_add(ltf_span);
            // Find last CLOSED HTF bar (`htf.timestamp + htf_span <= ltf_close_ts`) — zero lookahead!
            let closed_htf_cnt = htf_candles
                .partition_point(|hc| hc.timestamp.saturating_add(htf_span) <= ltf_close_ts);
            if closed_htf_cnt > 0 || ltf_is_daily_swing {
                let h_pt_opt = closed_htf_cnt
                    .checked_sub(1)
                    .and_then(|idx| htf_medio.get(idx));
                let h_trend = h_pt_opt
                    .map(|h| h.trend)
                    .filter(|t| *t != MedioTrendState::Undefined)
                    .or_else(|| ltf_medio.get(i).map(|m| m.trend))
                    .unwrap_or(MedioTrendState::Undefined);
                let h_in_no_mans_land = h_pt_opt.is_some_and(|h| h.in_no_mans_land);
                let n_pt = &ltf_nukida[i];
                let mut triggered = false;

                if let Some(bo) = n_pt.active_123bo
                    && !n_pt.wick_sweep_penalty
                {
                    let aligned = matches!(
                        (h_trend, bo.direction),
                        (MedioTrendState::Uptrend, NukidaDirection::Long)
                            | (MedioTrendState::Downtrend, NukidaDirection::Short)
                    );
                    let min_room = if ltf_is_daily_swing { 1.0 } else { 1.2 };
                    let trend_entry_ok = aligned
                        && (!h_in_no_mans_land || ltf_is_daily_swing)
                        && n_pt.room_to_opp_r >= min_room;
                    // Nukida Bài 20/22/24: Finger Pattern (`Mô hình Ngón Tay / Tòa Tháp`) is the
                    // sole counter-trend reversal setup permitted when Room-to-Left >= 2.5R!
                    let finger_counter_trend_ok =
                        n_pt.is_finger_pattern && n_pt.room_to_opp_r >= 2.5;
                    let sweep_counter_trend_ok = cfg.s11_relax_htf_bias_on_sweep
                        && n_pt.room_to_opp_r >= 1.5
                        && detect_causal_liquidity_sweep_before_123bo(ltf_candles, &bo, i);
                    if trend_entry_ok || finger_counter_trend_ok || sweep_counter_trend_ok {
                        triggered = true;
                        if cfg.use_retest_limit_with_1_5r_cancel {
                            working_lim = Some(WorkingLimit {
                                dir: bo.direction,
                                touch_line: bo.touch_line,
                                stop_loss: bo.stop_loss,
                                one_r: bo.one_r,
                                created_bar: i,
                            });
                        } else {
                            pending_mkt = Some((bo.direction, bo.stop_loss, bo.one_r));
                        }
                    }
                }

                // Daily (`1D+1W`) causal Medio Keylevel CHoCH / 2-Bar BOS fallback (`BUG-V32-019`)
                if !triggered
                    && ltf_is_daily_swing
                    && i >= 20
                    && let Some(lm) = ltf_medio.get(i)
                {
                    let prev_trend = ltf_medio[i - 1].trend;
                    let fresh_flip =
                        lm.trend != prev_trend && lm.trend != MedioTrendState::Undefined;
                    let choch_or_diamond = lm.pullback_ended_trigger || lm.diamond_confluence;
                    let htf_compatible = h_trend == MedioTrendState::Undefined
                        || h_trend == lm.trend
                        || (cfg.s11_relax_htf_bias_on_sweep
                            && fresh_flip
                            && (ltf_medio[i - 1].false_break_trap || lm.false_break_trap));
                    if (fresh_flip || choch_or_diamond) && htf_compatible && !lm.in_no_mans_land {
                        let atr10: f64 = ltf_candles[i + 1 - 10..=i]
                            .iter()
                            .map(|c| (c.high - c.low).max(tick.max(0.1)))
                            .sum::<f64>()
                            / 10.0;
                        let raw_dist = lm
                            .imp_keylevel
                            .map_or(atr10 * 1.4, |kl| (bar.close - kl).abs());
                        let one_r = raw_dist.clamp(atr10 * 0.85, atr10 * 2.2);
                        match lm.trend {
                            MedioTrendState::Uptrend if bar.close > bar.open => {
                                let sl = (bar.close - one_r).max(tick.max(0.1));
                                pending_mkt = Some((NukidaDirection::Long, sl, one_r));
                            }
                            MedioTrendState::Downtrend if bar.close < bar.open => {
                                let sl = bar.close + one_r;
                                pending_mkt = Some((NukidaDirection::Short, sl, one_r));
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
    }

    let open_fee = pos.map_or(0.0, |p| p.entry_fee);
    let tearsheet = compute_tearsheet(nav0, cash, ltf_tf, &equity_curve, &trades, open_fee);

    TwoWayDerivativesReport {
        tearsheet,
        trades,
        equity_curve,
        long_trades,
        short_trades,
        breakeven_shifts,
        cancelled_runaway_limits,
        circuit_breaker_days,
    }
}

// ============================================================================
// 3. Nukida Empirical `Max R (MFE)` Optimal Fixed R Distribution Table
// ============================================================================

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MfeTargetRowDto {
    pub target_r: f64,
    pub hit_count: usize,
    pub hit_rate_pct: f64,
    pub expected_net_r: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MfeOptimalRReport {
    pub sample_size: usize,
    pub optimal_target_r: f64,
    pub max_expected_net_r: f64,
    pub median_mfe_r: f64,
    pub rows: Vec<MfeTargetRowDto>,
}

/// Computes Nukida's `Max R (MFE)` distribution (capped at `10.0R`) and selects the `Optimal Fixed R` target.
#[must_use]
pub fn compute_mfe_optimal_r_table(
    trades: &[BacktestTrade],
    fallback_unit_risk_pct: f64,
) -> MfeOptimalRReport {
    let unit_pct = fallback_unit_risk_pct.abs().max(1.5);
    let mut mfe_rs: Vec<f64> = trades
        .iter()
        .map(|t| {
            let inferred_1r_pct = match (t.r_multiple, t.return_pct.abs() > 0.05) {
                (Some(rm), true) if rm.abs() > 0.05 => (t.return_pct / rm).abs().clamp(0.5, 25.0),
                _ => unit_pct,
            };
            (t.mfe_pct.max(0.0) / inferred_1r_pct).clamp(0.0, 10.0)
        })
        .collect();
    mfe_rs.sort_by(|a, b| a.total_cmp(b));

    let n = mfe_rs.len();
    let median_mfe_r = if n == 0 { 0.0 } else { mfe_rs[n / 2] };
    let candidates = [1.5_f64, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0];
    let mut rows = Vec::with_capacity(candidates.len());
    let mut best_r = 2.0;
    let mut best_exp = f64::NEG_INFINITY;

    for &target_r in &candidates {
        let hit_count = mfe_rs.iter().filter(|&&r| r + 1e-9 >= target_r).count();
        let hit_prob = if n == 0 {
            0.0
        } else {
            hit_count as f64 / n as f64
        };
        let expected_net_r = if n == 0 {
            0.0
        } else {
            hit_prob * target_r - (1.0 - hit_prob) * 1.0
        };
        if expected_net_r > best_exp {
            best_exp = expected_net_r;
            best_r = target_r;
        }
        rows.push(MfeTargetRowDto {
            target_r,
            hit_count,
            hit_rate_pct: hit_prob * 100.0,
            expected_net_r,
        });
    }

    MfeOptimalRReport {
        sample_size: n,
        optimal_target_r: best_r,
        max_expected_net_r: if best_exp.is_finite() { best_exp } else { 0.0 },
        median_mfe_r,
        rows,
    }
}

// ============================================================================
// 4. QMV × PA Rule-Removal Ablation Study
// ============================================================================

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AblationVariantRowDto {
    pub variant_id: String,
    pub label_vi: String,
    pub total_return_pct: f64,
    pub max_drawdown_pct: f64,
    pub sharpe_ratio: Option<f64>,
    pub profit_factor: Option<f64>,
    pub win_rate_pct: f64,
    pub num_trades: usize,
    pub delta_return_vs_full_pct: f64,
    #[serde(default)]
    pub delta_return_vs_prev_pct: f64,
    #[serde(default)]
    pub delta_pf_vs_prev: Option<f64>,
    #[serde(default)]
    pub delta_sharpe_vs_prev: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AblationStudyReport {
    pub symbol: String,
    pub preset_label: String,
    pub variants: Vec<AblationVariantRowDto>,
    #[serde(default)]
    pub stack_steps: Vec<AblationVariantRowDto>,
}

/// Runs both the 5-way Leave-One-Out Ablation (`variants`) and 6-step Sequential Rule-Stacking
/// (`stack_steps`) across QMV × Medio × Nukida risk, filter, and experimental Dial layers (`Mũi A`).
#[must_use]
pub fn run_qmv_pa_ablation_study(
    symbol: &str,
    timeframe: Timeframe,
    candles: &[Candle],
    base_cfg: &BacktestConfig,
) -> AblationStudyReport {
    let mut full_cfg = base_cfg.clone();
    full_cfg.params.ablation_stack_stage = 0;
    full_cfg.params.qmv_use_vnindex_gate = true;
    full_cfg.params.v4_use_vp_rr_and_exhaustion_veto = true;
    if full_cfg.preset != super::strategy::StrategyPresetKind::SumiV4PaFlipzoneVp {
        full_cfg.risk.min_pretrade_rr = full_cfg.risk.min_pretrade_rr.or(Some(1.0));
        full_cfg.risk.medio_keylevel_trailing = true;
    }
    full_cfg.risk.qmv_wave_trailing_2_3 = true;
    full_cfg.risk.setup_time_stop_bars = full_cfg.risk.setup_time_stop_bars.or(Some(4));

    let mut no_vnindex = full_cfg.clone();
    no_vnindex.params.qmv_use_vnindex_gate = false;
    no_vnindex.benchmark_non_downtrend_days = None;

    let mut no_rr_gate = full_cfg.clone();
    no_rr_gate.risk.min_pretrade_rr = None;
    no_rr_gate.params.v4_use_vp_rr_and_exhaustion_veto = false;

    let mut no_hybrid_trail = full_cfg.clone();
    no_hybrid_trail.risk.qmv_wave_trailing_2_3 = false;
    no_hybrid_trail.risk.medio_keylevel_trailing = false;

    let mut no_time_stop = full_cfg.clone();
    no_time_stop.risk.setup_time_stop_bars = None;

    let specs = [
        (
            "FULL",
            "Hệ thống Hợp nhất Đầy đủ (Baseline)",
            full_cfg.clone(),
        ),
        (
            "NO_VNINDEX_GATE",
            "Tắt Cổng Thị trường Chung VNINDEX",
            no_vnindex,
        ),
        ("NO_RR_GATE", "Tắt Cổng Tiền kiểm R:R > 1.0", no_rr_gate),
        (
            "NO_HYBRID_TRAIL",
            "Tắt Chặn lãi Lai (Medio Keylevel + 2/3 Sóng)",
            no_hybrid_trail,
        ),
        (
            "NO_TIME_STOP",
            "Tắt Cắt lỗ Thời gian T+4 (Setup Time-Stop)",
            no_time_stop,
        ),
    ];

    let mut raw_runs = Vec::with_capacity(specs.len());
    for (vid, lbl, cfg) in specs {
        let res = run_backtest_with_options(
            symbol.to_owned(),
            timeframe,
            candles,
            &cfg,
            BacktestRunOptions::default(),
        );
        raw_runs.push((vid, lbl, res.tearsheet));
    }

    let full_ret = raw_runs.first().map_or(0.0, |(_, _, t)| t.total_return_pct);
    let full_pf = raw_runs.first().and_then(|(_, _, t)| t.profit_factor);
    let full_sharpe = raw_runs.first().and_then(|(_, _, t)| t.sharpe_ratio);
    let variants = raw_runs
        .into_iter()
        .map(|(vid, lbl, ts)| {
            let d_ret = ts.total_return_pct - full_ret;
            AblationVariantRowDto {
                variant_id: vid.to_owned(),
                label_vi: lbl.to_owned(),
                total_return_pct: ts.total_return_pct,
                max_drawdown_pct: ts.max_drawdown_pct,
                sharpe_ratio: ts.sharpe_ratio,
                profit_factor: ts.profit_factor,
                win_rate_pct: ts.win_rate_pct,
                num_trades: ts.num_trades,
                delta_return_vs_full_pct: d_ret,
                delta_return_vs_prev_pct: d_ret,
                delta_pf_vs_prev: ts.profit_factor.zip(full_pf).map(|(c, f)| c - f),
                delta_sharpe_vs_prev: ts.sharpe_ratio.zip(full_sharpe).map(|(c, f)| c - f),
            }
        })
        .collect();

    // Sequential 6-step Rule-Stacking (`Bước 1` Naked Core Trigger -> `Bước 6` + Experimental Dials)
    let mut naked_base = base_cfg.clone();
    naked_base.params.qmv_use_vnindex_gate = false;
    naked_base.benchmark_non_downtrend_days = None;
    naked_base.params.enforce_max_2_zone_touches = false;
    naked_base.params.skip_after_3bar_directional_run = false;
    naked_base.params.s11_relax_htf_bias_on_sweep = false;
    naked_base.params.v4_use_vp_rr_and_exhaustion_veto = false;
    naked_base.risk.min_pretrade_rr = None;
    naked_base.risk.qmv_wave_trailing_2_3 = false;
    naked_base.risk.medio_keylevel_trailing = false;
    naked_base.risk.setup_time_stop_bars = None;

    let mut step1_core = naked_base.clone();
    step1_core.params.ablation_stack_stage = 1;

    let mut step2_struct = naked_base.clone();
    step2_struct.params.ablation_stack_stage = 2;

    let mut step3_flow = naked_base.clone();
    step3_flow.params.ablation_stack_stage = 0;

    let mut step4_market = step3_flow.clone();
    step4_market.params.qmv_use_vnindex_gate = true;
    step4_market.benchmark_non_downtrend_days = base_cfg.benchmark_non_downtrend_days.clone();

    let mut step5_baseline = full_cfg.clone();
    step5_baseline.params.enforce_max_2_zone_touches = false;
    step5_baseline.params.skip_after_3bar_directional_run = false;
    step5_baseline.params.s11_relax_htf_bias_on_sweep = false;

    let mut step6_dials = step5_baseline.clone();
    step6_dials.params.enforce_max_2_zone_touches = true;
    step6_dials.params.skip_after_3bar_directional_run = true;
    step6_dials.params.s11_relax_htf_bias_on_sweep = true;

    let stack_specs = [
        (
            "STACK_1_CORE_TRIGGER",
            "B1 · Tín hiệu kích hoạt gốc (Naked Core Trigger)",
            step1_core,
        ),
        (
            "STACK_2_STRUCTURE_ZONE",
            "B2 · + Bộ lọc Cấu trúc & Vùng giá (Zone / Keylevel)",
            step2_struct,
        ),
        (
            "STACK_3_VPA_FLOW",
            "B3 · + Xác nhận Dòng tiền / Khối lượng VPA",
            step3_flow,
        ),
        (
            "STACK_4_MARKET_GATE",
            "B4 · + Cổng Thị trường Chung (VNINDEX / HTF Bias)",
            step4_market,
        ),
        (
            "STACK_5_FULL_BASELINE",
            "B5 · + Quản trị Thoát lệnh (R:R > 1.0 + Hybrid Trail + T+4 = Baseline)",
            step5_baseline,
        ),
        (
            "STACK_6_EXP_DIALS",
            "B6 · + Công tắc Thử nghiệm Mới (Quá Tam Ba Bận + Chống Đuổi 3 Phiên + Sweep S11)",
            step6_dials,
        ),
    ];

    let mut stack_runs = Vec::with_capacity(stack_specs.len());
    for (vid, lbl, cfg) in stack_specs {
        let res = run_backtest_with_options(
            symbol.to_owned(),
            timeframe,
            candles,
            &cfg,
            BacktestRunOptions::default(),
        );
        stack_runs.push((vid, lbl, res.tearsheet));
    }

    let step5_ret = stack_runs
        .get(4)
        .map_or(full_ret, |(_, _, ts)| ts.total_return_pct);
    let mut stack_steps = Vec::with_capacity(stack_runs.len());
    let mut prev_ts: Option<BacktestTearsheet> = None;
    for (vid, lbl, ts) in stack_runs {
        let (d_prev_ret, d_prev_pf, d_prev_sharpe) = match prev_ts.as_ref() {
            Some(prev) => (
                ts.total_return_pct - prev.total_return_pct,
                ts.profit_factor.zip(prev.profit_factor).map(|(c, p)| c - p),
                ts.sharpe_ratio.zip(prev.sharpe_ratio).map(|(c, p)| c - p),
            ),
            None => (0.0, None, None),
        };
        stack_steps.push(AblationVariantRowDto {
            variant_id: vid.to_owned(),
            label_vi: lbl.to_owned(),
            total_return_pct: ts.total_return_pct,
            max_drawdown_pct: ts.max_drawdown_pct,
            sharpe_ratio: ts.sharpe_ratio,
            profit_factor: ts.profit_factor,
            win_rate_pct: ts.win_rate_pct,
            num_trades: ts.num_trades,
            delta_return_vs_full_pct: ts.total_return_pct - step5_ret,
            delta_return_vs_prev_pct: d_prev_ret,
            delta_pf_vs_prev: d_prev_pf,
            delta_sharpe_vs_prev: d_prev_sharpe,
        });
        prev_ts = Some(ts);
    }

    AblationStudyReport {
        symbol: symbol.to_owned(),
        preset_label: base_cfg.preset.full_label().to_owned(),
        variants,
        stack_steps,
    }
}
