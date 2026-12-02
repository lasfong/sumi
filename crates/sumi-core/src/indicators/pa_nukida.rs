//! `PA_NUKIDA_123BO_ENGINE` — Pure Causal $O(1)$-per-bar (`O(N)` total) Implementation of
//! Nukida's 26-Lesson `123BO`, Bull/Bear vs Buy/Sell Zones, 13 Internal/External Factors, and
//! Stale/Runaway `1.5R` Limit Order Lifecycle (`Milestone M2`).

use serde::{Deserialize, Serialize};

use crate::indicators::moving_averages::compute_sma_slices;
use crate::indicators::oscillators::compute_atr;
use crate::model::Candle;

/// Setup direction (`Long` for equities/futures/crypto; `Short` for `VN30F1M`/crypto).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NukidaDirection {
    #[default]
    Long,
    Short,
}

/// Three canonical Nukida entry execution modes (`Bài 10–13`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NukidaEntryMode {
    /// Early anticipation inside Point 3 rejection candle.
    EarlyPoint3,
    /// Standard Market entry on Breakout bar close beyond Horizontal Touch Line.
    #[default]
    CloseBreakout,
    /// Pending Limit order resting at Horizontal Touch Line waiting for post-BO pullback retest.
    RetestLimit,
}

/// Lifecycle of a Nukida Retest Limit order placed at `touch_line` (`TEST-PA-03`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NukidaLimitOrderState {
    #[default]
    None,
    WorkingPending,
    FilledOnRetest,
    /// Price ran `>= 1.5R` away from `touch_line` BEFORE touching back -> auto-cancelled (`Huỷ lệnh Limit lỡ tàu >= 1.5R`)!
    CancelledRunaway,
    /// Exceeded `max_wait_bars` without filling -> auto-cancelled (`Quá hạn nến`).
    CancelledStale,
}

/// Single confirmed causal swing pivot stored inside the fixed-capacity [`CausalSwingBuffer`].
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NukidaSwingPivot {
    pub bar_index: usize,
    pub is_high: bool,
    pub extreme_price: f64,
    pub body_edge_price: f64,
}

/// Constant-capacity $O(1)$ ring buffer holding the most recent `16` confirmed causal swings.
#[derive(Debug, Clone, Default)]
pub struct CausalSwingBuffer {
    buf: [NukidaSwingPivot; 16],
    len: usize,
}

impl CausalSwingBuffer {
    pub fn push(&mut self, piv: NukidaSwingPivot) {
        if self.len < 16 {
            self.buf[self.len] = piv;
            self.len += 1;
        } else {
            self.buf.copy_within(1..16, 0);
            self.buf[15] = piv;
        }
    }

    #[inline]
    #[must_use]
    pub fn as_slice(&self) -> &[NukidaSwingPivot] {
        &self.buf[..self.len]
    }
}

/// Validated Nukida `1 - 1' - 2 - 3 - Touch Line - BO` geometric setup.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Nukida123BoPattern {
    pub direction: NukidaDirection,
    pub p1_idx: usize,
    pub p1_price: f64,
    pub p1_prime_idx: usize,
    pub p1_prime_price: f64,
    pub p2_idx: usize,
    pub p2_price: f64,
    pub p3_idx: usize,
    pub p3_price: f64,
    pub touch_line: f64,
    pub stop_loss: f64,
    pub one_r: f64,
    pub retrace_ratio_p3: f64,
    pub peak_diff_ratio_12: f64,
}

/// Strictly validates the mathematical Nukida `123BO` geometry (`TEST-PA-03-NUKIDA-123BO-GEOMETRY-AND-STALE-LIMIT`):
/// 1. Peak/trough alignment: `|P1 - P2| / |P1 - P1'| <= 0.20`.
/// 2. No bar in `(p1_prime_idx .. breakout_idx)` closed strictly beyond `P1`.
/// 3. Point 3 retracement depth: `0.50 <= depth_p3 / |P1 - P1'| <= 1.00` (must pull back `>= 50%` of `1->1'` and NEVER breach `P1'`).
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn validate_nukida_123bo_geometry(
    candles: &[Candle],
    direction: NukidaDirection,
    p1_idx: usize,
    p1_price: f64,
    p1_prime_idx: usize,
    p1_prime_price: f64,
    p2_idx: usize,
    p2_price: f64,
    p3_idx: usize,
    p3_price: f64,
    breakout_idx: usize,
) -> Option<Nukida123BoPattern> {
    if !(p1_idx < p1_prime_idx && p1_prime_idx < p2_idx && p2_idx < p3_idx && p3_idx < breakout_idx)
        || breakout_idx >= candles.len()
    {
        return None;
    }

    match direction {
        NukidaDirection::Long => {
            let leg_1_1p = p1_price - p1_prime_price;
            if leg_1_1p <= 1.0e-9 {
                return None;
            }
            let peak_diff_ratio = (p1_price - p2_price).abs() / leg_1_1p;
            if peak_diff_ratio > 0.20 + 1.0e-9 {
                return None;
            }
            // No bar between `1'` and `breakout_idx - 1` may close strictly above `P1`!
            for b in &candles[p1_prime_idx..breakout_idx] {
                if b.close > p1_price + 1.0e-9 {
                    return None;
                }
            }
            // Point 3 retracement depth measured from neckline `max(P1, P2)` (or `P1`) down toward `P1'`:
            // Must retrace at least `50%` of `leg_1_1p` (`p3_price <= p1_price - 0.50 * leg_1_1p`)
            // and NEVER violate `P1'` (`p3_price >= p1_prime_price`)!
            let depth_from_p1 = p1_price - p3_price;
            let retrace_ratio = depth_from_p1 / leg_1_1p;
            if !(0.50 - 1.0e-9..=1.00 + 1.0e-9).contains(&retrace_ratio) {
                return None;
            }
            let touch_line = candles[p1_idx]
                .body_top()
                .max(candles[p2_idx].body_top())
                .max(p1_price.min(p2_price));
            if candles[breakout_idx].close <= touch_line {
                return None;
            }
            let stop_loss = p3_price;
            let one_r = (touch_line - stop_loss).max(1.0e-9);
            Some(Nukida123BoPattern {
                direction,
                p1_idx,
                p1_price,
                p1_prime_idx,
                p1_prime_price,
                p2_idx,
                p2_price,
                p3_idx,
                p3_price,
                touch_line,
                stop_loss,
                one_r,
                retrace_ratio_p3: retrace_ratio,
                peak_diff_ratio_12: peak_diff_ratio,
            })
        }
        NukidaDirection::Short => {
            let leg_1_1p = p1_prime_price - p1_price;
            if leg_1_1p <= 1.0e-9 {
                return None;
            }
            let peak_diff_ratio = (p1_price - p2_price).abs() / leg_1_1p;
            if peak_diff_ratio > 0.20 + 1.0e-9 {
                return None;
            }
            for b in &candles[p1_prime_idx..breakout_idx] {
                if b.close < p1_price - 1.0e-9 {
                    return None;
                }
            }
            let depth_from_p1 = p3_price - p1_price;
            let retrace_ratio = depth_from_p1 / leg_1_1p;
            if !(0.50 - 1.0e-9..=1.00 + 1.0e-9).contains(&retrace_ratio) {
                return None;
            }
            let touch_line = candles[p1_idx]
                .body_bottom()
                .min(candles[p2_idx].body_bottom())
                .min(p1_price.max(p2_price));
            if candles[breakout_idx].close >= touch_line {
                return None;
            }
            let stop_loss = p3_price;
            let one_r = (stop_loss - touch_line).max(1.0e-9);
            Some(Nukida123BoPattern {
                direction,
                p1_idx,
                p1_price,
                p1_prime_idx,
                p1_prime_price,
                p2_idx,
                p2_price,
                p3_idx,
                p3_price,
                touch_line,
                stop_loss,
                one_r,
                retrace_ratio_p3: retrace_ratio,
                peak_diff_ratio_12: peak_diff_ratio,
            })
        }
    }
}

/// Evaluates the causal bar-by-bar lifecycle of a pending Retest Limit order at `touch_line` (`TEST-PA-03`).
#[must_use]
pub fn step_nukida_pending_limit(
    direction: NukidaDirection,
    touch_line: f64,
    one_r: f64,
    bars_waited: usize,
    max_wait_bars: usize,
    bar: &Candle,
) -> NukidaLimitOrderState {
    if bars_waited > max_wait_bars {
        return NukidaLimitOrderState::CancelledStale;
    }
    match direction {
        NukidaDirection::Long => {
            // Check if price already ran away >= 1.5R without touching `touch_line`!
            let touched = bar.low <= touch_line + 1.0e-9;
            if !touched && bar.high >= touch_line + 1.5 * one_r - 1.0e-9 {
                return NukidaLimitOrderState::CancelledRunaway;
            }
            if touched {
                return NukidaLimitOrderState::FilledOnRetest;
            }
        }
        NukidaDirection::Short => {
            let touched = bar.high >= touch_line - 1.0e-9;
            if !touched && bar.low <= touch_line - 1.5 * one_r + 1.0e-9 {
                return NukidaLimitOrderState::CancelledRunaway;
            }
            if touched {
                return NukidaLimitOrderState::FilledOnRetest;
            }
        }
    }
    if bars_waited == max_wait_bars {
        NukidaLimitOrderState::CancelledStale
    } else {
        NukidaLimitOrderState::WorkingPending
    }
}

/// Per-bar output of `PA_NUKIDA_123BO_ENGINE`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Nukida123BoBarPoint {
    pub bar_index: usize,
    pub timestamp: i64,
    pub bull_zone_support: Option<f64>,
    pub bear_zone_resistance: Option<f64>,
    pub actionable_buy_zone: bool,
    pub actionable_sell_zone: bool,
    pub active_123bo: Option<Nukida123BoPattern>,
    pub nested_123bo: bool,
    /// Negative filter: chaotic long wick sweeping across the Touch Line (`Quét râu dài làm xấu mô hình — trừ điểm`).
    pub wick_sweep_penalty: bool,
    /// Positive Nukida `Bài 20/22/24` setup: `"Mô hình Ngón Tay / Tòa Tháp"` (`Finger Pattern`) —
    /// sharp extreme spire reversing violently into a guiding wave followed by tucked `123BO` fingers.
    /// Boosts win probability and is the SOLE counter-trend reversal setup permitted in `S10 / S11`
    /// when `room_to_opp_r >= 2.5`.
    pub is_finger_pattern: bool,
    /// `true` when `is_finger_pattern && room_to_opp_r >= 2.5 && !wick_sweep_penalty`.
    pub counter_trend_finger_allowed: bool,
    /// 7 Nukida Internal Factor bits (`[0..6]`: symmetric 1-2, deep 3 in 50-75%, compact duration, strong BO body, no chaotic wick sweep, nested, tight SL).
    pub internal_factor_bits: u16,
    /// 6 Nukida External Factor bits (`[0..5]`: aligned HTF/MA50 trend OR positive Finger Pattern, Buy/Sell zone support, Room-to-Left >= 2R, VPA Vol >= 1.2x SMA5, non-climax leg, clean approach).
    pub external_factor_bits: u16,
    pub vpa_sma5_confirmed: bool,
    pub room_to_opp_r: f64,
    pub win_prob_est: f64,
    pub recommended_entry_mode: NukidaEntryMode,
    pub limit_order_state: NukidaLimitOrderState,
    #[serde(default)]
    pub pending_retest_touch_line: Option<f64>,
    #[serde(default)]
    pub pending_retest_stop_loss: Option<f64>,
}

/// Detects authentic Nukida `"Mô hình Ngón Tay / Tòa Tháp"` (`Finger Pattern`, Chương 8 Bài 20/22/24):
/// Before `pat.p1_idx`, price spiked sharply to an extreme tower/spire tip (`>= 2.0 * atr`),
/// immediately reversed violently creating a strong guiding wave into `P1`, and the subsequent
/// `123BO` structure tucked tightly inside the spire (`P1'` stays strictly inside the spire tip
/// with compact risk `one_r <= 2.5 * atr`).
fn detect_nukida_finger_pattern(candles: &[Candle], pat: &Nukida123BoPattern, atr: f64) -> bool {
    if pat.p1_idx < 3 || atr <= 1.0e-9 || pat.one_r > 2.6 * atr {
        return false;
    }
    let lookback_start = pat.p1_idx.saturating_sub(14);
    match pat.direction {
        NukidaDirection::Long => {
            // Inverted Spire / Tower Bottom before P1 -> violent upward reversal wave into P1 -> tucked higher 123BO
            let mut spire_idx = lookback_start;
            let mut spire_low = f64::INFINITY;
            for (idx, bar) in candles
                .iter()
                .enumerate()
                .take(pat.p1_idx)
                .skip(lookback_start)
            {
                if bar.low < spire_low {
                    spire_low = bar.low;
                    spire_idx = idx;
                }
            }
            if !spire_low.is_finite() || spire_idx >= pat.p1_idx {
                return false;
            }
            let guiding_height = pat.p1_price - spire_low;
            let bars_from_spire = pat.p1_idx.saturating_sub(spire_idx);
            if guiding_height < 2.0 * atr || bars_from_spire == 0 || bars_from_spire > 8 {
                return false;
            }
            // Confirm sharp downward approach into the spire tip (tower shape) before reversing up!
            let pre_spire_start = spire_idx.saturating_sub(10);
            let pre_spire_hi = candles[pre_spire_start..=spire_idx]
                .iter()
                .fold(f64::NEG_INFINITY, |a, b| a.max(b.high));
            let approach_drop = pre_spire_hi - spire_low;
            let slope_per_bar = guiding_height / (bars_from_spire as f64);
            // Subsequent 123BO fingers must tuck strictly ABOVE the spire tip (`P1' > spire_low`)
            // and `P3` must stay tucked higher than `spire_low + 0.15 * guiding_height`
            approach_drop >= 1.6 * atr
                && slope_per_bar >= 0.45 * atr
                && pat.p1_prime_price > spire_low + 0.10 * guiding_height
                && pat.p3_price > spire_low + 0.15 * guiding_height
        }
        NukidaDirection::Short => {
            // Tower Spire Top before P1 -> violent downward reversal wave into P1 -> tucked lower 123BO
            let mut spire_idx = lookback_start;
            let mut spire_high = f64::NEG_INFINITY;
            for (idx, bar) in candles
                .iter()
                .enumerate()
                .take(pat.p1_idx)
                .skip(lookback_start)
            {
                if bar.high > spire_high {
                    spire_high = bar.high;
                    spire_idx = idx;
                }
            }
            if !spire_high.is_finite() || spire_idx >= pat.p1_idx {
                return false;
            }
            let guiding_height = spire_high - pat.p1_price;
            let bars_from_spire = pat.p1_idx.saturating_sub(spire_idx);
            if guiding_height < 2.0 * atr || bars_from_spire == 0 || bars_from_spire > 8 {
                return false;
            }
            let pre_spire_start = spire_idx.saturating_sub(10);
            let pre_spire_lo = candles[pre_spire_start..=spire_idx]
                .iter()
                .fold(f64::INFINITY, |a, b| a.min(b.low));
            let approach_surge = spire_high - pre_spire_lo;
            let slope_per_bar = guiding_height / (bars_from_spire as f64);
            approach_surge >= 1.6 * atr
                && slope_per_bar >= 0.45 * atr
                && pat.p1_prime_price < spire_high - 0.10 * guiding_height
                && pat.p3_price < spire_high - 0.15 * guiding_height
        }
    }
}

#[derive(Clone, Copy)]
struct ActivePendingLimit {
    direction: NukidaDirection,
    touch_line: f64,
    stop_loss: f64,
    one_r: f64,
    created_bar: usize,
}

/// Evaluates `PA_NUKIDA_123BO_ENGINE` in $O(1)$ per bar ($O(N)$ total) with zero future look-ahead.
#[must_use]
pub fn compute_pa_nukida_123bo(candles: &[Candle]) -> Vec<Nukida123BoBarPoint> {
    let n = candles.len();
    if n == 0 {
        return Vec::new();
    }

    let closes: Vec<f64> = candles.iter().map(|c| c.close).collect();
    let sma50 = compute_sma_slices(&closes, 50);
    let atr14 = compute_atr(candles, 14);
    let mut vol_sum5 = 0.0_f64;
    let mut swing_buf = CausalSwingBuffer::default();
    let mut pending_limit: Option<ActivePendingLimit> = None;
    let mut recent_bo_bar: Option<usize> = None;

    let mut out = Vec::with_capacity(n);

    for t in 0..n {
        let c = &candles[t];
        let v = if c.volume.is_finite() && c.volume >= 0.0 {
            c.volume
        } else {
            0.0
        };
        vol_sum5 += v;
        if t >= 5 {
            let old_v = candles[t - 5].volume;
            if old_v.is_finite() && old_v >= 0.0 {
                vol_sum5 = (vol_sum5 - old_v).max(0.0);
            }
        }
        let vol_sma5 = (t >= 4).then_some((vol_sum5 / 5.0).max(1.0e-9));
        let vpa_sma5_confirmed = vol_sma5.is_some_and(|sma| v >= 1.20 * sma);
        let atr = atr14[t]
            .unwrap_or_else(|| (c.high - c.low).max(c.close.abs() * 0.012))
            .max(1.0e-9);

        // Confirm causal fractal swing at `p = t - 1` (`left = 1, right = 1` local extremum)
        if t >= 2 {
            let p = t - 1;
            let cp = &candles[p];
            if cp.high >= candles[p - 1].high && cp.high > c.high {
                swing_buf.push(NukidaSwingPivot {
                    bar_index: p,
                    is_high: true,
                    extreme_price: cp.high,
                    body_edge_price: cp.body_top(),
                });
            }
            if cp.low <= candles[p - 1].low && cp.low < c.low {
                swing_buf.push(NukidaSwingPivot {
                    bar_index: p,
                    is_high: false,
                    extreme_price: cp.low,
                    body_edge_price: cp.body_bottom(),
                });
            }
        }

        // Rolling 40-bar Bull/Bear Zone (`Vùng Bò / Vùng Gấu`) vs Actionable Buy/Sell Zone
        let z_start = t.saturating_sub(40);
        let mut bull_sup = f64::INFINITY;
        let mut bear_res = f64::NEG_INFINITY;
        for b in &candles[z_start..t.max(1)] {
            bull_sup = bull_sup.min(b.low);
            bear_res = bear_res.max(b.high);
        }
        let ma50 = sma50[t].unwrap_or(c.close);
        let actionable_buy_zone =
            bull_sup.is_finite() && (c.low <= bull_sup + 1.5 * atr || c.close >= ma50);
        let actionable_sell_zone =
            bear_res.is_finite() && (c.high >= bear_res - 1.5 * atr || c.close <= ma50);

        // Conflict #4 Fix: Direction-aware chaotic wick-sweep filter (`Bài 09`).
        // Never penalize a bullish lower-wick `Spring / Hammer` shakeout before a Long `123BO`!
        let prev_upper_bear_sweep = t >= 2
            && ((candles[t - 1].high - candles[t - 1].low) >= 2.4 * atr)
            && ((candles[t - 1].high - candles[t - 1].body_top()) >= 1.35 * atr)
            && candles[t - 1].close <= candles[t - 1].open;
        let prev_lower_bull_sweep = t >= 2
            && ((candles[t - 1].high - candles[t - 1].low) >= 2.4 * atr)
            && ((candles[t - 1].body_bottom() - candles[t - 1].low) >= 1.35 * atr)
            && candles[t - 1].close >= candles[t - 1].open;
        let mut wick_sweep_penalty = false;

        // Update any active pending Retest Limit order BEFORE checking new breakouts
        let mut limit_order_state = NukidaLimitOrderState::None;
        if let Some(lim) = pending_limit {
            let st = step_nukida_pending_limit(
                lim.direction,
                lim.touch_line,
                lim.one_r,
                t.saturating_sub(lim.created_bar),
                8,
                c,
            );
            limit_order_state = st;
            if matches!(
                st,
                NukidaLimitOrderState::FilledOnRetest
                    | NukidaLimitOrderState::CancelledRunaway
                    | NukidaLimitOrderState::CancelledStale
            ) {
                pending_limit = None;
            }
        }

        // O(1) scan over bounded 16-pivot `CausalSwingBuffer` for newest valid Long or Short `123BO`
        let pivs = swing_buf.as_slice();
        let mut found: Option<Nukida123BoPattern> = None;
        if pivs.len() >= 4 {
            let m = pivs.len();
            for i3 in (3..m).rev() {
                let p3 = pivs[i3];
                let p2 = pivs[i3 - 1];
                let p1p = pivs[i3 - 2];
                let p1 = pivs[i3 - 3];
                if p1.is_high && !p1p.is_high && p2.is_high && !p3.is_high {
                    if let Some(pat) = validate_nukida_123bo_geometry(
                        candles,
                        NukidaDirection::Long,
                        p1.bar_index,
                        p1.extreme_price,
                        p1p.bar_index,
                        p1p.extreme_price,
                        p2.bar_index,
                        p2.extreme_price,
                        p3.bar_index,
                        p3.extreme_price,
                        t,
                    ) {
                        // Fire only on fresh breakout (`candles[t-1].close <= touch_line`)
                        if t > 0 && candles[t - 1].close <= pat.touch_line {
                            found = Some(pat);
                            break;
                        }
                    }
                } else if !p1.is_high
                    && p1p.is_high
                    && !p2.is_high
                    && p3.is_high
                    && let Some(pat) = validate_nukida_123bo_geometry(
                        candles,
                        NukidaDirection::Short,
                        p1.bar_index,
                        p1.extreme_price,
                        p1p.bar_index,
                        p1p.extreme_price,
                        p2.bar_index,
                        p2.extreme_price,
                        p3.bar_index,
                        p3.extreme_price,
                        t,
                    )
                    && t > 0
                    && candles[t - 1].close >= pat.touch_line
                {
                    found = Some(pat);
                    break;
                }
            }
        }

        let mut internal_factor_bits = 0_u16;
        let mut external_factor_bits = 0_u16;
        let mut room_to_opp_r = 0.0_f64;
        let mut win_prob_est = 0.0_f64;
        let mut nested_123bo = false;
        let mut is_finger_pattern = false;
        let mut counter_trend_finger_allowed = false;
        let mut recommended_entry_mode = NukidaEntryMode::CloseBreakout;

        if let Some(pat) = found {
            nested_123bo = recent_bo_bar.is_some_and(|prev_bo| t <= prev_bo + 15);
            recent_bo_bar = Some(t);

            // Check chaotic long wick sweep through Horizontal Touch Line (`Bài 09`) -> penalty!
            let leg_depth = (pat.p1_price - pat.p1_prime_price).abs().max(1.0e-9);
            let touch_wick_sweep = candles[pat.p1_idx..t]
                .iter()
                .any(|bar| match pat.direction {
                    NukidaDirection::Long => {
                        bar.high > pat.touch_line + 0.25 * leg_depth && bar.close <= pat.touch_line
                    }
                    NukidaDirection::Short => {
                        bar.low < pat.touch_line - 0.25 * leg_depth && bar.close >= pat.touch_line
                    }
                });
            let dir_prev_sweep = match pat.direction {
                NukidaDirection::Long => prev_upper_bear_sweep,
                NukidaDirection::Short => prev_lower_bull_sweep,
            };
            if touch_wick_sweep || dir_prev_sweep {
                wick_sweep_penalty = true;
            }

            // Detect authentic positive Nukida `"Mô hình Ngón Tay / Tòa Tháp"` (`Bài 20/22/24`)
            is_finger_pattern = detect_nukida_finger_pattern(candles, &pat, atr);

            // 7 Internal Factors
            if pat.peak_diff_ratio_12 <= 0.10 {
                internal_factor_bits |= 1 << 0;
            }
            if (0.50..=0.78).contains(&pat.retrace_ratio_p3) {
                internal_factor_bits |= 1 << 1;
            }
            if t.saturating_sub(pat.p1_idx) <= 28 {
                internal_factor_bits |= 1 << 2;
            }
            let body = (c.close - c.open).abs();
            let rng = (c.high - c.low).max(1.0e-9);
            if body / rng >= 0.55 {
                internal_factor_bits |= 1 << 3;
            }
            if !wick_sweep_penalty {
                internal_factor_bits |= 1 << 4;
            }
            if nested_123bo {
                internal_factor_bits |= 1 << 5;
            }
            if pat.one_r <= 2.2 * atr {
                internal_factor_bits |= 1 << 6;
            }

            // Room-to-Left R (`Khoảng trống về vùng cản đối diện`)
            let opp_dist = match pat.direction {
                NukidaDirection::Long => {
                    if bear_res > c.close {
                        bear_res - c.close
                    } else {
                        3.5 * pat.one_r
                    }
                }
                NukidaDirection::Short => {
                    if c.close > bull_sup {
                        c.close - bull_sup
                    } else {
                        3.5 * pat.one_r
                    }
                }
            };
            room_to_opp_r = (opp_dist / pat.one_r).clamp(0.0, 12.0);

            // 6 External Factors (13 total with 7 Internal)
            let aligned_ma50 = match pat.direction {
                NukidaDirection::Long => c.close >= ma50,
                NukidaDirection::Short => c.close <= ma50,
            };
            if aligned_ma50 || is_finger_pattern {
                external_factor_bits |= 1 << 0;
            }
            if (pat.direction == NukidaDirection::Long && actionable_buy_zone)
                || (pat.direction == NukidaDirection::Short && actionable_sell_zone)
            {
                external_factor_bits |= 1 << 1;
            }
            if room_to_opp_r >= 2.0 {
                external_factor_bits |= 1 << 2;
            }
            if vpa_sma5_confirmed {
                external_factor_bits |= 1 << 3;
            }
            if (c.close - ma50).abs() / ma50.max(1.0e-9) <= 0.16 {
                external_factor_bits |= 1 << 4;
            }
            if body <= 2.2 * atr {
                external_factor_bits |= 1 << 5;
            }

            let total_factors =
                (internal_factor_bits.count_ones() + external_factor_bits.count_ones()) as f64;
            let finger_bonus = if is_finger_pattern { 8.0 } else { 0.0 };
            let sweep_pen = if wick_sweep_penalty { 8.0 } else { 0.0 };
            win_prob_est =
                (32.0 + total_factors * 4.2 + finger_bonus - sweep_pen).clamp(20.0, 92.0);
            counter_trend_finger_allowed =
                is_finger_pattern && room_to_opp_r >= 2.5 && !wick_sweep_penalty;

            // If BO candle over-extended (`> 1.6 * ATR`), prefer RetestLimit at `touch_line`!
            if body > 1.6 * atr {
                recommended_entry_mode = NukidaEntryMode::RetestLimit;
            } else {
                recommended_entry_mode = NukidaEntryMode::CloseBreakout;
            }

            pending_limit = Some(ActivePendingLimit {
                direction: pat.direction,
                touch_line: pat.touch_line,
                stop_loss: pat.stop_loss,
                one_r: pat.one_r,
                created_bar: t,
            });
            limit_order_state = NukidaLimitOrderState::WorkingPending;
        }

        let (pending_retest_touch_line, pending_retest_stop_loss) =
            if limit_order_state == NukidaLimitOrderState::WorkingPending {
                pending_limit
                    .map(|l| (Some(l.touch_line), Some(l.stop_loss)))
                    .unwrap_or((None, None))
            } else {
                (None, None)
            };

        out.push(Nukida123BoBarPoint {
            bar_index: t,
            timestamp: c.timestamp,
            bull_zone_support: bull_sup.is_finite().then_some(bull_sup),
            bear_zone_resistance: bear_res.is_finite().then_some(bear_res),
            actionable_buy_zone,
            actionable_sell_zone,
            active_123bo: found,
            nested_123bo,
            wick_sweep_penalty,
            is_finger_pattern,
            counter_trend_finger_allowed,
            internal_factor_bits,
            external_factor_bits,
            vpa_sma5_confirmed,
            room_to_opp_r,
            win_prob_est,
            recommended_entry_mode,
            limit_order_state,
            pending_retest_touch_line,
            pending_retest_stop_loss,
        });
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(ts: i64, open: f64, high: f64, low: f64, close: f64) -> Candle {
        Candle {
            timestamp: ts,
            date_label: "2025-07-01".to_owned(),
            open,
            high,
            low,
            close,
            volume: 1_200_000.0,
        }
    }

    /// Mandatory Invariant #9: `TEST-PA-03-NUKIDA-123BO-GEOMETRY-AND-STALE-LIMIT`
    #[test]
    fn test_pa_03_nukida_123bo_geometry_and_stale_limit() {
        let base_bars = vec![
            mk(0, 95.0, 100.0, 94.0, 99.0),  // P1 = 100.0
            mk(1, 99.0, 99.2, 90.0, 91.0),   // P1' = 90.0 (height = 10.0)
            mk(2, 91.0, 99.5, 91.0, 99.0),   // P2 = 99.5 (|100 - 99.5| / 10 = 5% <= 20%)
            mk(3, 99.0, 99.0, 93.5, 94.0), // Valid P3 = 93.5 (retrace = 6.5 / 10 = 65% in [50%, 100%])
            mk(4, 94.0, 102.0, 94.0, 101.5), // Valid BO above 100.0!
        ];

        // 1. Valid 123BO accepted
        let ok_pat = validate_nukida_123bo_geometry(
            &base_bars,
            NukidaDirection::Long,
            0,
            100.0,
            1,
            90.0,
            2,
            99.5,
            3,
            93.5,
            4,
        );
        assert!(ok_pat.is_some(), "Valid 65% P3 123BO must be accepted");

        // 2. Reject shallow Point 3 (`P3 = 96.5` -> `35% < 50%` of `1->1'`)
        let shallow_p3 = validate_nukida_123bo_geometry(
            &base_bars,
            NukidaDirection::Long,
            0,
            100.0,
            1,
            90.0,
            2,
            99.5,
            3,
            96.5,
            4,
        );
        assert!(
            shallow_p3.is_none(),
            "Shallow P3 (<50%) must be 100% rejected"
        );

        // 3. Reject deep Point 3 violating Point 1' (`P3 = 89.0` -> `110% > 100%`)
        let violated_p1p = validate_nukida_123bo_geometry(
            &base_bars,
            NukidaDirection::Long,
            0,
            100.0,
            1,
            90.0,
            2,
            99.5,
            3,
            89.0,
            4,
        );
        assert!(
            violated_p1p.is_none(),
            "P3 below P1' (>100%) must be 100% rejected"
        );

        // 4. Reject if Point 2 already closed strictly above Point 1 (`close[2] = 100.5 > 100.0`)
        let mut broken_p2_bars = base_bars.clone();
        broken_p2_bars[2].close = 100.5;
        broken_p2_bars[2].high = 101.0;
        let broken_p2 = validate_nukida_123bo_geometry(
            &broken_p2_bars,
            NukidaDirection::Long,
            0,
            100.0,
            1,
            90.0,
            2,
            101.0,
            3,
            93.5,
            4,
        );
        assert!(
            broken_p2.is_none(),
            "Bar closing above P1 prior to BO must be 100% rejected"
        );

        // 5. Pending Limit at `touch_line = 100.0` (`1R = 6.5` -> `1.5R = 109.75`) auto-cancels on runaway!
        let pat = ok_pat.unwrap();
        let runaway_bar = mk(5, 102.0, 111.0, 101.5, 110.5); // low = 101.5 (> 100.0), high = 111.0 (>= 100 + 1.5*6.5)
        let st = step_nukida_pending_limit(
            NukidaDirection::Long,
            pat.touch_line,
            pat.one_r,
            1,
            8,
            &runaway_bar,
        );
        assert_eq!(st, NukidaLimitOrderState::CancelledRunaway);

        // 6. Stale Limit expires after `max_wait_bars`
        let quiet_bar = mk(6, 102.0, 103.0, 101.2, 102.5);
        let st_stale = step_nukida_pending_limit(
            NukidaDirection::Long,
            pat.touch_line,
            pat.one_r,
            9,
            8,
            &quiet_bar,
        );
        assert_eq!(st_stale, NukidaLimitOrderState::CancelledStale);
    }
}
