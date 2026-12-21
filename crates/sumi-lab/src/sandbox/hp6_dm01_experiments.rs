//! Experimental `SandboxHypothesis` Plugins for `HP6` Prior-Month Extreme Volatility Filter
//! (`hp6_high_vol_day_filter`) and `DM01T4` 3-Bar Resistance Stall Partial Trim
//! (`dm01_resistance_stall_trim`).
//!
//! Invariants:
//! 1. Zero changes to `crates/sumi-core` (`0` diff on Gate 7 sealed core SHA-256).
//! 2. When `(active_rule_mask & 0b01) == 0`, both plugins emit the pure `SUMI_V4_PA_VP_VPA`
//!    (`CandV41PaFlipzoneVpPlugin` `0b111`, `&[0.75, 1.25]`) baseline signal stream (`funnel.rs:3198`).
//! 3. 100% `Gate 0` (`30-Random-Cut Bit-Exact` causal prefix invariance).

use sumi_core::data::Timeframe;
use sumi_core::indicators::CandleGeometry;
use sumi_core::model::Candle;
use sumi_core::scanner::PrecomputedCatalogMatrix;

use super::v4_minimalist::{CachedV4SymbolContext, eval_cand_v4_1_bar, get_cached_v4_context};
use super::{SandboxBarSignal, SandboxHypothesis, SandboxSignalSeries};

const BASELINE_DRY_RVOL_MAX: f64 = 0.75;
const BASELINE_BO_RVOL_MIN: f64 = 1.25;

#[inline]
fn eval_pure_sumi_v4_baseline_bar(
    ctx: &CachedV4SymbolContext,
    candles: &[Candle],
    t: usize,
) -> SandboxBarSignal {
    eval_cand_v4_1_bar(
        ctx,
        candles,
        t,
        true,
        true,
        true,
        BASELINE_DRY_RVOL_MAX,
        BASELINE_BO_RVOL_MIN,
    )
}

// ============================================================================
// PLUGIN 1: `hp6_high_vol_day_filter`
// (`exp_hp6_prior_month_5pct_vol_filter`: Veto entries when prior 20 sessions
//  contain `> max_high_vol_days_20d` extreme daily moves `|Close_k / Close_{k-1} - 1| > threshold%`)
// ============================================================================

pub struct Hp6HighVolDayFilterPlugin;

impl SandboxHypothesis for Hp6HighVolDayFilterPlugin {
    fn plugin_id(&self) -> &'static str {
        "hp6_high_vol_day_filter"
    }

    fn description_vi(&self) -> &'static str {
        "HP6 #001: Bộ lọc phạt cổ phiếu có mật độ phiên biến động cực đoan (> 4.5%..5.5%/ngày) trong 20 phiên liền trước trên nền Sumi v4"
    }

    fn rule_components(&self) -> &[&'static str] {
        &["R1_HP6_PRIOR_20D_HIGH_VOL_DAY_VETO"]
    }

    fn dial_names(&self) -> &[&'static str] {
        &["daily_abs_return_threshold_pct", "max_high_vol_days_20d"]
    }

    fn evaluate_series(
        &self,
        symbol: &str,
        timeframe: Timeframe,
        candles: &[Candle],
        shared_catalog: Option<&PrecomputedCatalogMatrix>,
        active_rule_mask: u64,
        dials: &[f64],
    ) -> SandboxSignalSeries {
        self.evaluate_series_with_unadjusted(
            symbol,
            timeframe,
            candles,
            None,
            None,
            shared_catalog,
            active_rule_mask,
            dials,
        )
    }

    fn evaluate_series_with_unadjusted(
        &self,
        symbol: &str,
        _timeframe: Timeframe,
        candles: &[Candle],
        raw_unadjusted_candles: Option<&[Candle]>,
        vnindex_candles: Option<&[Candle]>,
        _shared_catalog: Option<&PrecomputedCatalogMatrix>,
        active_rule_mask: u64,
        dials: &[f64],
    ) -> SandboxSignalSeries {
        let n = candles.len();
        if n == 0 {
            return SandboxSignalSeries::default();
        }
        let ctx = get_cached_v4_context(symbol, candles, raw_unadjusted_candles, vnindex_candles);
        let filter_active = (active_rule_mask & 0b01) != 0;
        let threshold_pct = dials.first().copied().unwrap_or(5.0).max(0.5);
        let max_high_vol_days = dials.get(1).copied().unwrap_or(4.0).round().max(0.0) as usize;

        let mut bars = Vec::with_capacity(n);
        for t in 0..n {
            let mut sig = eval_pure_sumi_v4_baseline_bar(&ctx, candles, t);
            if filter_active && sig.long_entry && max_high_vol_days < 20 && t >= 21 {
                let mut high_vol_count = 0_usize;
                // Strictly causal prior-20-session window `[t - 20 .. t]` (`k in (t-20)..=t-1`),
                // measuring loose base / distribution volatility prior to trigger day `t`.
                for k in (t - 20)..t {
                    let prev_c = candles[k - 1].close;
                    let cur_c = candles[k].close;
                    if prev_c.is_finite() && prev_c > 1.0e-9 && cur_c.is_finite() {
                        let abs_ret_pct = ((cur_c / prev_c) - 1.0).abs() * 100.0;
                        if abs_ret_pct > threshold_pct {
                            high_vol_count += 1;
                        }
                    }
                }
                if high_vol_count > max_high_vol_days {
                    sig.long_entry = false;
                }
            }
            bars.push(sig);
        }

        SandboxSignalSeries { bars }
    }
}

// ============================================================================
// PLUGIN 2: `dm01_resistance_stall_trim`
// (`exp_dm01_3bar_resistance_stall_trim`: 1-time partial trim of `1/3` or `1/2`
//  at `Open[t + 1]` when an in-profit position stalls for `3..4` consecutive
//  sessions beneath causal Rolling VP60 HVN / QMV resistance / 60d swing high)
// ============================================================================

pub struct Dm01ResistanceStallTrimPlugin;

#[inline]
fn detect_causal_resistance_stall(
    ctx: &CachedV4SymbolContext,
    candles: &[Candle],
    t: usize,
    stall_bars_req: usize,
) -> bool {
    if !(2..50).contains(&stall_bars_req) || t < 60 || t <= stall_bars_req {
        return false;
    }
    let atr = ctx.atr14[t]
        .unwrap_or_else(|| (candles[t].high - candles[t].low).max(candles[t].close * 0.015))
        .max(1.0e-9);
    let win_start = t + 1 - stall_bars_req;
    let anchor_idx = win_start - 1;

    let mut win_high = 0.0_f64;
    for b in &candles[win_start..=t] {
        if b.high.is_finite() {
            win_high = win_high.max(b.high);
        }
    }
    if win_high <= 0.0 {
        return false;
    }

    // Collect strictly causal overhead resistance anchors known at/before the stall window:
    // 1) Rolling VP60 overhead HVN / VAH (`[anchor_idx - 60 .. anchor_idx - 1]`)
    // 2) QMV 3-Touch Resistance Zone midpoint
    // 3) Prior 60-session structural swing high before `win_start`
    let mut candidate_levels = [0.0_f64; 5];
    let mut n_cand = 0_usize;
    let vp_anc = ctx.rolling_vp60[anchor_idx];
    if vp_anc.valid {
        if let Some(hvn) = vp_anc.next_hvn_above.filter(|v| v.is_finite() && *v > 0.0) {
            candidate_levels[n_cand] = hvn;
            n_cand += 1;
        }
        if vp_anc.vah_price.is_finite() && vp_anc.vah_price > 0.0 {
            candidate_levels[n_cand] = vp_anc.vah_price;
            n_cand += 1;
        }
    }
    if let Some(rmid) = ctx.qmv_zones[anchor_idx]
        .resistance_zone_mid
        .or(ctx.qmv_zones[t].resistance_zone_mid)
        .filter(|v| v.is_finite() && *v > 0.0)
    {
        candidate_levels[n_cand] = rmid;
        n_cand += 1;
    }
    let swing_lookback_start = anchor_idx.saturating_sub(60);
    let prior_60_high = candles[swing_lookback_start..=anchor_idx]
        .iter()
        .map(|b| if b.high.is_finite() { b.high } else { 0.0 })
        .fold(0.0_f64, f64::max);
    if prior_60_high > 0.0 {
        candidate_levels[n_cand] = prior_60_high;
        n_cand += 1;
    }

    for &res_lvl in &candidate_levels[..n_cand] {
        // Window must have reached into the resistance supply zone (`win_high >= res_lvl - 0.90 * ATR`)
        // without having already cleared well above it prior to the stall.
        if win_high < res_lvl - 0.90 * atr || candles[anchor_idx].close > res_lvl + 0.55 * atr {
            continue;
        }

        let mut all_failed_breakout = true;
        let mut touch_or_hover_bars = 0_usize;
        let mut rejection_or_narrow_bars = 0_usize;

        for (k, bk) in candles.iter().enumerate().take(t + 1).skip(win_start) {
            if ctx.qmv_zones[k].breakout_body_2_3 || bk.close > res_lvl + 0.30 * atr {
                all_failed_breakout = false;
                break;
            }
            if bk.high >= res_lvl - 1.05 * atr || bk.close >= res_lvl - 1.15 * atr {
                touch_or_hover_bars += 1;
            }
            let geom = CandleGeometry::from_candle(bk);
            let body = (bk.close - bk.open).abs();
            let has_upper_wick_rejection =
                geom.upper_wick_ratio >= 0.30 || geom.close_location <= 0.55;
            let has_narrow_stall_body = body <= 0.80 * atr;
            if has_upper_wick_rejection || has_narrow_stall_body {
                rejection_or_narrow_bars += 1;
            }
        }

        if all_failed_breakout
            && touch_or_hover_bars >= stall_bars_req.saturating_sub(1).max(2)
            && rejection_or_narrow_bars >= 2
            && candles[t].close <= win_high
        {
            return true;
        }
    }

    false
}

impl SandboxHypothesis for Dm01ResistanceStallTrimPlugin {
    fn plugin_id(&self) -> &'static str {
        "dm01_resistance_stall_trim"
    }

    fn description_vi(&self) -> &'static str {
        "DM01T4 #002: Tỉa chủ động 1 lần (1/3 hoặc 1/2 vị thế tại Open[t+1]) sau 3–4 phiên chững đà dưới kháng cự HVN / Đỉnh hộp khi đang có lãi"
    }

    fn rule_components(&self) -> &[&'static str] {
        &["R1_DM01_3BAR_RESISTANCE_STALL_PARTIAL_TRIM"]
    }

    fn dial_names(&self) -> &[&'static str] {
        &[
            "stall_bars_at_resistance",
            "partial_trim_fraction",
            "min_unrealized_gain_pct",
        ]
    }

    fn evaluate_series(
        &self,
        symbol: &str,
        timeframe: Timeframe,
        candles: &[Candle],
        shared_catalog: Option<&PrecomputedCatalogMatrix>,
        active_rule_mask: u64,
        dials: &[f64],
    ) -> SandboxSignalSeries {
        self.evaluate_series_with_unadjusted(
            symbol,
            timeframe,
            candles,
            None,
            None,
            shared_catalog,
            active_rule_mask,
            dials,
        )
    }

    fn evaluate_series_with_unadjusted(
        &self,
        symbol: &str,
        _timeframe: Timeframe,
        candles: &[Candle],
        raw_unadjusted_candles: Option<&[Candle]>,
        vnindex_candles: Option<&[Candle]>,
        _shared_catalog: Option<&PrecomputedCatalogMatrix>,
        active_rule_mask: u64,
        dials: &[f64],
    ) -> SandboxSignalSeries {
        let n = candles.len();
        if n == 0 {
            return SandboxSignalSeries::default();
        }
        let ctx = get_cached_v4_context(symbol, candles, raw_unadjusted_candles, vnindex_candles);
        let trim_rule_active = (active_rule_mask & 0b01) != 0;
        let stall_bars_req = dials.first().copied().unwrap_or(3.0).round().max(0.0) as usize;
        let partial_trim_fraction = dials.get(1).copied().unwrap_or(0.33).clamp(0.10, 0.90);
        let min_unrealized_gain_pct = dials.get(2).copied().unwrap_or(12.0).max(0.0);

        let mut bars = Vec::with_capacity(n);
        for t in 0..n {
            let mut sig = eval_pure_sumi_v4_baseline_bar(&ctx, candles, t);
            if trim_rule_active
                && (2..50).contains(&stall_bars_req)
                && !sig.long_exit
                && detect_causal_resistance_stall(&ctx, candles, t, stall_bars_req)
            {
                sig.partial_exit_fraction = partial_trim_fraction;
                sig.partial_exit_min_gain_pct = min_unrealized_gain_pct;
            }
            bars.push(sig);
        }

        SandboxSignalSeries { bars }
    }
}
