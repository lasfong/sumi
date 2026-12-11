//! `PA_MEDIO_KEYLEVEL_STRUCTURE` — Pure Causal $O(N)$ Implementation of Medio's 48-Lesson
//! Important Keylevel & Market Structure Doctrine (`Milestone M2`).
//!
//! Enforces:
//! - `Important Keylevel` = the exact trough that originated the highest confirmed peak (Uptrend),
//!   or the exact peak that originated the lowest confirmed trough (Downtrend).
//! - All 8 Medio Noise Filters:
//!   1. Inside-bar / Pause-box merge (`inside_pause_merged`).
//!   2. `2-Bar True Break vs False Break` (`false_break_trap` — preserves `imp_keylevel` on 1-bar fakeouts!).
//!   3. Separation of `Wave Pullback` (`Sóng hồi`) vs `Structural Pullback Trend` (`Xu hướng hồi` + `pullback_imp_keylevel` + `pullback_ended_trigger` CHoCH).
//!   4. Internal minor swing suppression inside outer structural range.
//!   5. `Filled-GAP Noise Filter` (`filled_gap_noise` — gap immediately filled back to `prev_close` never creates a fake `imp_keylevel`).
//!   6. Borrowed tighter Stop-Loss (`borrowed_tight_sl`).
//!   7. `Diamond Confluence` (`PrevPeak/Trough Flip Zone == Fibo [0.50, 0.618]`).
//!   8. `No-Man's Land` (`in_no_mans_land` mid-range prohibition).
//! - `Case 4 Late-Trend Paradox Warning` (`late_trend_paradox_warning` when `impulse_leg_count >= 3`).

use serde::{Deserialize, Serialize};

use crate::indicators::oscillators::compute_atr;
use crate::model::Candle;

/// Primary Medio Structural Trend State.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MedioTrendState {
    Uptrend,
    Downtrend,
    #[default]
    Undefined,
}

impl MedioTrendState {
    #[inline]
    #[must_use]
    pub const fn label_vi(self) -> &'static str {
        match self {
            Self::Uptrend => "Xu Hướng Tăng (Đỉnh-Đáy Cao Dần)",
            Self::Downtrend => "Xu Hướng Giảm (Đỉnh-Đáy Thấp Dần)",
            Self::Undefined => "Chưa Rõ Cấu Trúc (Sideways / Khởi Tạo)",
        }
    }
}

/// Pullback classification inside an active Medio trend (`Bài 14–19: Sóng hồi vs Xu hướng hồi`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MedioPullbackKind {
    #[default]
    None,
    /// Single-leg counter-trend retracement (`Sóng hồi đơn`).
    SimpleWavePullback,
    /// Multi-leg counter-trend pullback with its own internal `pullback_imp_keylevel` (`Xu hướng hồi`).
    StructuralPullbackTrend,
}

/// Per-bar strictly causal output of `PA_MEDIO_KEYLEVEL_STRUCTURE`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MedioStructureBarPoint {
    pub bar_index: usize,
    pub timestamp: i64,
    pub trend: MedioTrendState,
    /// Authoritative Medio `Keylevel quan trọng` (`Đáy tạo Đỉnh cao nhất` in Uptrend; `Đỉnh tạo Đáy thấp nhất` in Downtrend).
    pub imp_keylevel: Option<f64>,
    pub swing_high: Option<f64>,
    pub swing_low: Option<f64>,
    /// Broken prior Peak (in Uptrend) or Trough (in Downtrend) acting as Flip Zone.
    pub flip_zone_level: Option<f64>,
    pub fibo_50_level: Option<f64>,
    pub fibo_618_level: Option<f64>,
    pub pullback_kind: MedioPullbackKind,
    pub pullback_imp_keylevel: Option<f64>,
    /// Fires `true` on causal `CHoCH` / breakout confirming the pullback has ended back into the main trend!
    pub pullback_ended_trigger: bool,
    pub inside_pause_merged: bool,
    /// Fires `true` when bar `t-1` pierced/closed beyond structure and bar `t` snapped right back inside (`Phá vỡ giả 2 nến`).
    pub false_break_trap: bool,
    /// Fires `true` when bar opened with a GAP and immediately filled back to `prev_close` (`Nhiễu GAP lấp ngay`).
    pub filled_gap_noise: bool,
    /// `Đỉnh cũ == Fibo 0.50–0.618` high-probability confluence (`Hợp lưu Kim cương Medio`).
    pub diamond_confluence: bool,
    pub borrowed_tight_sl: Option<f64>,
    /// `true` when price floats mid-air (`35%..65%` between `imp_keylevel` and extreme) with no confluence.
    pub in_no_mans_land: bool,
    pub impulse_leg_count: u8,
    /// Fires `true` when `impulse_leg_count >= 3` (`Nghịch lý Trường hợp 4`: cảnh báo sóng tăng đã già!).
    pub late_trend_paradox_warning: bool,
    /// Causal count of distinct retest touches (`>= 3` bars apart) on the active `imp_keylevel` / `flip_zone_level` (`Quá Tam Ba Bận`).
    #[serde(default)]
    pub keylevel_touches: u8,
}

/// Evaluates `PA_MEDIO_KEYLEVEL_STRUCTURE` in a single strictly causal $O(N)$ pass (`0%` repaint).
#[must_use]
pub fn compute_pa_medio_structure(candles: &[Candle]) -> Vec<MedioStructureBarPoint> {
    let n = candles.len();
    if n == 0 {
        return Vec::new();
    }

    let atr14 = compute_atr(candles, 14);
    let mut out = Vec::with_capacity(n);

    let mut trend = MedioTrendState::Undefined;
    let mut imp_keylevel: Option<f64> = None;
    let mut active_peak: f64 = candles[0].high;
    let mut active_trough: f64 = candles[0].low;
    // Candidate origin trough since last peak (only promoted to `imp_keylevel` once a 2-bar TRUE new high forms!)
    let mut candidate_trough_since_peak: f64 = candles[0].low;
    // Candidate origin peak since last trough (only promoted to `imp_keylevel` once a 2-bar TRUE new low forms!)
    let mut candidate_peak_since_trough: f64 = candles[0].high;

    let mut flip_zone_level: Option<f64> = None;
    let mut impulse_leg_count: u8 = 0;
    let mut keylevel_touches: u8 = 0;
    let mut last_keylevel_touch_bar: Option<usize> = None;

    // 2-Bar True Break pending states (prevents 1-bar false breaks from mutating `imp_keylevel`!)
    // Tuple: `(break_bar_idx, broken_level, candidate_origin, new_extreme)`
    let mut pending_up_break: Option<(usize, f64, f64, f64)> = None;
    let mut pending_dn_break: Option<(usize, f64, f64, f64)> = None;
    let mut pending_trend_flip_dn: Option<(usize, f64)> = None;
    let mut pending_trend_flip_up: Option<(usize, f64)> = None;

    // Pullback internal structure tracking
    let mut pullback_bars: usize = 0;
    let mut pullback_imp_keylevel: Option<f64> = None;
    let mut mother_high = candles[0].high;
    let mut mother_low = candles[0].low;

    for t in 0..n {
        let c = &candles[t];
        let atr = atr14[t]
            .unwrap_or_else(|| (c.high - c.low).max(c.close.abs() * 0.012))
            .max(1.0e-9);

        let mut inside_pause_merged = false;
        let mut false_break_trap = false;
        let mut filled_gap_noise = false;
        let mut pullback_ended_trigger = false;

        if t > 0 {
            let prev = &candles[t - 1];

            // Filter 1: Inside-bar / Pause-box consolidation
            if c.high <= mother_high && c.low >= mother_low {
                inside_pause_merged = true;
            } else {
                mother_high = c.high;
                mother_low = c.low;
            }

            // Filter 5: Filled-GAP Noise Filter (`Nhảy GAP giảm/tăng rồi lấp ngược ngay về prev_close`)
            let gap_down = c.open < prev.low.min(prev.close - 0.35 * atr);
            let gap_up = c.open > prev.high.max(prev.close + 0.35 * atr);
            if (gap_down && c.close >= prev.close - 0.05 * atr)
                || (gap_up && c.close <= prev.close + 0.05 * atr)
            {
                filled_gap_noise = true;
            }
        }

        // Effective structural High/Low/Close ignoring filled-GAP spikes (`Filter 5`)
        let eff_high = if filled_gap_noise && t > 0 {
            c.close.max(candles[t - 1].high)
        } else {
            c.high
        };
        let eff_low = if filled_gap_noise && t > 0 {
            c.close.min(candles[t - 1].low)
        } else {
            c.low
        };

        // Resolve any pending 2-Bar Breakouts / Breakdowns from `t - 1` (`Filter 2: 2-Bar True vs False Break`)
        if let Some((brk_idx, old_peak, cand_trough, first_hi)) = pending_up_break
            && t == brk_idx + 1
        {
            if c.close > old_peak {
                // 2-Bar TRUE Break Up confirmed! Promote `cand_trough` to `imp_keylevel`!
                flip_zone_level = Some(old_peak);
                imp_keylevel = Some(cand_trough);
                keylevel_touches = 0;
                last_keylevel_touch_bar = None;
                active_peak = first_hi.max(eff_high);
                candidate_trough_since_peak = eff_low;
                if trend != MedioTrendState::Uptrend {
                    trend = MedioTrendState::Uptrend;
                    impulse_leg_count = 1;
                } else {
                    impulse_leg_count = impulse_leg_count.saturating_add(1);
                }
                pullback_bars = 0;
                pullback_imp_keylevel = None;
            } else {
                // Bar 2 closed back below `old_peak` -> FALSE BREAK TRAP! `imp_keylevel` stays untouched!
                false_break_trap = true;
            }
            pending_up_break = None;
        }

        if let Some((brk_idx, old_trough, cand_peak, first_lo)) = pending_dn_break
            && t == brk_idx + 1
        {
            if c.close < old_trough {
                // 2-Bar TRUE Break Down confirmed! Promote `cand_peak` to `imp_keylevel`!
                flip_zone_level = Some(old_trough);
                imp_keylevel = Some(cand_peak);
                keylevel_touches = 0;
                last_keylevel_touch_bar = None;
                active_trough = first_lo.min(eff_low);
                candidate_peak_since_trough = eff_high;
                if trend != MedioTrendState::Downtrend {
                    trend = MedioTrendState::Downtrend;
                    impulse_leg_count = 1;
                } else {
                    impulse_leg_count = impulse_leg_count.saturating_add(1);
                }
                pullback_bars = 0;
                pullback_imp_keylevel = None;
            } else {
                false_break_trap = true;
            }
            pending_dn_break = None;
        }

        // Resolve pending 2-Bar Trend Reversal across `imp_keylevel`
        if let Some((brk_idx, kl)) = pending_trend_flip_dn
            && t == brk_idx + 1
        {
            if c.close < kl {
                trend = MedioTrendState::Downtrend;
                imp_keylevel = Some(active_peak);
                keylevel_touches = 0;
                last_keylevel_touch_bar = None;
                active_trough = eff_low;
                candidate_peak_since_trough = eff_high;
                impulse_leg_count = 1;
                pullback_bars = 0;
                pullback_imp_keylevel = None;
            } else {
                false_break_trap = true;
            }
            pending_trend_flip_dn = None;
        }

        if let Some((brk_idx, kl)) = pending_trend_flip_up
            && t == brk_idx + 1
        {
            if c.close > kl {
                trend = MedioTrendState::Uptrend;
                imp_keylevel = Some(active_trough);
                keylevel_touches = 0;
                last_keylevel_touch_bar = None;
                active_peak = eff_high;
                candidate_trough_since_peak = eff_low;
                impulse_leg_count = 1;
                pullback_bars = 0;
                pullback_imp_keylevel = None;
            } else {
                false_break_trap = true;
            }
            pending_trend_flip_up = None;
        }

        // Update candidate extremes & arm 2-Bar Break checks when not filled-gap noise
        if !filled_gap_noise {
            match trend {
                MedioTrendState::Undefined => {
                    if t < 4 {
                        active_peak = active_peak.max(eff_high);
                        active_trough = active_trough.min(eff_low);
                        candidate_trough_since_peak = active_trough;
                        candidate_peak_since_trough = active_peak;
                    } else {
                        if c.close > active_peak && pending_up_break.is_none() {
                            pending_up_break =
                                Some((t, active_peak, candidate_trough_since_peak, eff_high));
                        } else if c.close < active_trough && pending_dn_break.is_none() {
                            pending_dn_break =
                                Some((t, active_trough, candidate_peak_since_trough, eff_low));
                        } else {
                            // Single-bar wick pierce without close beyond is immediate wick false-break
                            if eff_high > active_peak && c.close <= active_peak {
                                false_break_trap = true;
                            }
                            if eff_low < active_trough && c.close >= active_trough {
                                false_break_trap = true;
                            }
                        }
                        candidate_trough_since_peak = candidate_trough_since_peak.min(eff_low);
                        candidate_peak_since_trough = candidate_peak_since_trough.max(eff_high);
                    }
                }
                MedioTrendState::Uptrend => {
                    let kl = imp_keylevel.unwrap_or(active_trough);
                    if c.close < kl {
                        if pending_trend_flip_dn.is_none() {
                            pending_trend_flip_dn = Some((t, kl));
                        }
                    } else if eff_low < kl && c.close >= kl {
                        // Wick swept below Important Keylevel and closed right back above -> False Break Liquidity Sweep!
                        false_break_trap = true;
                    } else if c.close > active_peak {
                        if pending_up_break.is_none() {
                            pending_up_break =
                                Some((t, active_peak, candidate_trough_since_peak, eff_high));
                        }
                    } else {
                        if eff_high > active_peak && c.close <= active_peak {
                            false_break_trap = true;
                        }
                        if c.close < active_peak - 0.5 * atr {
                            pullback_bars = pullback_bars.saturating_add(1);
                            candidate_trough_since_peak = candidate_trough_since_peak.min(eff_low);
                            // Track internal lower-high of Structural Pullback Trend (`Xu hướng hồi`)
                            if pullback_bars >= 3 && t >= 2 && candles[t - 1].high > c.high {
                                let lh = candles[t - 1].high;
                                if lh < active_peak {
                                    pullback_imp_keylevel = Some(
                                        pullback_imp_keylevel.map_or(lh, |prev_lh| prev_lh.min(lh)),
                                    );
                                }
                            }
                        }
                        // Check CHoCH ending the pullback back into main Uptrend!
                        if let Some(pb_kl) = pullback_imp_keylevel
                            && c.close > pb_kl
                        {
                            pullback_ended_trigger = true;
                            pullback_imp_keylevel = None;
                            pullback_bars = 0;
                        }
                    }
                }
                MedioTrendState::Downtrend => {
                    // Conflict #2 Fix: If a steep waterfall left `imp_keylevel` stranded far overhead while price
                    // built a >= 25-bar base, adopt the confirmed 25-bar structural ceiling as effective reversal keylevel.
                    let raw_kl = imp_keylevel.unwrap_or(active_peak);
                    let kl = if t >= 30 && raw_kl > active_trough + 4.5 * atr {
                        let hi_25 = candles[t - 25..t]
                            .iter()
                            .fold(f64::NEG_INFINITY, |a, b| a.max(b.high));
                        if hi_25 > active_trough + 1.6 * atr && hi_25 < raw_kl {
                            hi_25
                        } else {
                            raw_kl
                        }
                    } else {
                        raw_kl
                    };
                    if c.close > kl {
                        if pending_trend_flip_up.is_none() {
                            pending_trend_flip_up = Some((t, kl));
                        }
                    } else if eff_high > kl && c.close <= kl {
                        false_break_trap = true;
                    } else if c.close < active_trough {
                        if pending_dn_break.is_none() {
                            pending_dn_break =
                                Some((t, active_trough, candidate_peak_since_trough, eff_low));
                        }
                    } else {
                        if eff_low < active_trough && c.close >= active_trough {
                            false_break_trap = true;
                        }
                        if c.close > active_trough + 0.5 * atr {
                            pullback_bars = pullback_bars.saturating_add(1);
                            candidate_peak_since_trough = candidate_peak_since_trough.max(eff_high);
                            if pullback_bars >= 3 && t >= 2 && candles[t - 1].low < c.low {
                                let hl = candles[t - 1].low;
                                if hl > active_trough {
                                    pullback_imp_keylevel = Some(
                                        pullback_imp_keylevel.map_or(hl, |prev_hl| prev_hl.max(hl)),
                                    );
                                }
                            }
                        }
                        if let Some(pb_kl) = pullback_imp_keylevel
                            && c.close < pb_kl
                        {
                            pullback_ended_trigger = true;
                            pullback_imp_keylevel = None;
                            pullback_bars = 0;
                        }
                    }
                }
            }
        }

        // Compute Fibonacci 0.50–0.618, Diamond Confluence (`Filter 7`), Borrowed Tight SL (`Filter 6`), and No-Man's Land (`Filter 8`)
        let (fibo_50_level, fibo_618_level, diamond_confluence, borrowed_tight_sl, in_no_mans_land) =
            match (trend, imp_keylevel) {
                (MedioTrendState::Uptrend, Some(kl)) if active_peak > kl + 1.0e-6 => {
                    let leg = active_peak - kl;
                    let f50 = active_peak - 0.50 * leg;
                    let f618 = active_peak - 0.618 * leg;
                    let in_fibo_pocket = c.low <= f50 + 0.35 * atr && c.close >= f618 - 0.35 * atr;
                    let flip_matches_fibo = flip_zone_level
                        .is_some_and(|fz| fz >= f618 - 0.45 * atr && fz <= f50 + 0.45 * atr);
                    let near_flip = flip_zone_level.is_some_and(|fz| {
                        (c.low - fz).abs() <= 0.45 * atr || (c.close - fz).abs() <= 0.45 * atr
                    });
                    let diamond = in_fibo_pocket && flip_matches_fibo;
                    let pos = (c.close - kl) / leg;
                    // Conflict #3 Fix: Never self-cancel `pullback_ended_trigger` (`CHoCH`) or penalize shallow `1/3`
                    // leader pullbacks; flag `in_no_mans_land` when chasing extended (`0.80..=0.98`) right below overhead peak!
                    let no_mans = !pullback_ended_trigger
                        && !diamond
                        && !in_fibo_pocket
                        && !near_flip
                        && (0.80..=0.98).contains(&pos)
                        && c.close < active_peak;
                    let tight_sl = Some(candidate_trough_since_peak.min(c.low) - 0.25 * atr);
                    (Some(f50), Some(f618), diamond, tight_sl, no_mans)
                }
                (MedioTrendState::Downtrend, Some(kl)) if kl > active_trough + 1.0e-6 => {
                    let leg = kl - active_trough;
                    let f50 = active_trough + 0.50 * leg;
                    let f618 = active_trough + 0.618 * leg;
                    let in_fibo_pocket = c.high >= f50 - 0.35 * atr && c.close <= f618 + 0.35 * atr;
                    let flip_matches_fibo = flip_zone_level
                        .is_some_and(|fz| fz >= f50 - 0.45 * atr && fz <= f618 + 0.45 * atr);
                    let near_flip = flip_zone_level.is_some_and(|fz| {
                        (c.high - fz).abs() <= 0.45 * atr || (c.close - fz).abs() <= 0.45 * atr
                    });
                    let diamond = in_fibo_pocket && flip_matches_fibo;
                    let pos = (kl - c.close) / leg;
                    let no_mans = !pullback_ended_trigger
                        && !diamond
                        && !in_fibo_pocket
                        && !near_flip
                        && (0.80..=0.98).contains(&pos)
                        && c.close > active_trough;
                    let tight_sl = Some(candidate_peak_since_trough.max(c.high) + 0.25 * atr);
                    (Some(f50), Some(f618), diamond, tight_sl, no_mans)
                }
                _ => (None, None, false, None, false),
            };

        let pullback_kind = if pullback_imp_keylevel.is_some() {
            MedioPullbackKind::StructuralPullbackTrend
        } else if pullback_bars > 0 {
            MedioPullbackKind::SimpleWavePullback
        } else {
            MedioPullbackKind::None
        };

        // Causal touch counter on active `imp_keylevel` / `flip_zone_level` (distinct touches separated by `>= 3` bars)
        let touched_active_zone = match trend {
            MedioTrendState::Uptrend => {
                let hit_kl =
                    imp_keylevel.is_some_and(|kl| c.low <= kl + 0.45 * atr && c.close >= kl);
                let hit_fz = flip_zone_level.is_some_and(|fz| {
                    c.low <= fz + 0.45 * atr && c.close >= fz - 0.15 * atr && pullback_bars > 0
                });
                hit_kl || hit_fz
            }
            MedioTrendState::Downtrend => {
                let hit_kl =
                    imp_keylevel.is_some_and(|kl| c.high >= kl - 0.45 * atr && c.close <= kl);
                let hit_fz = flip_zone_level.is_some_and(|fz| {
                    c.high >= fz - 0.45 * atr && c.close <= fz + 0.15 * atr && pullback_bars > 0
                });
                hit_kl || hit_fz
            }
            MedioTrendState::Undefined => false,
        };
        if touched_active_zone && last_keylevel_touch_bar.is_none_or(|prev| t >= prev + 3) {
            keylevel_touches = keylevel_touches.saturating_add(1);
            last_keylevel_touch_bar = Some(t);
        }

        out.push(MedioStructureBarPoint {
            bar_index: t,
            timestamp: c.timestamp,
            trend,
            imp_keylevel,
            swing_high: Some(active_peak),
            swing_low: Some(active_trough),
            flip_zone_level,
            fibo_50_level,
            fibo_618_level,
            pullback_kind,
            pullback_imp_keylevel,
            pullback_ended_trigger,
            inside_pause_merged,
            false_break_trap,
            filled_gap_noise,
            diamond_confluence,
            borrowed_tight_sl,
            in_no_mans_land,
            impulse_leg_count,
            late_trend_paradox_warning: impulse_leg_count >= 3,
            keylevel_touches,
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
            date_label: "2025-06-01".to_owned(),
            open,
            high,
            low,
            close,
            volume: 1_000_000.0,
        }
    }

    /// Mandatory Invariant #8: `TEST-PA-02-MEDIO-GAP-AND-FALSE-BREAK-FILTER`
    #[test]
    fn test_pa_02_medio_gap_and_false_break_filter() {
        let mut bars = vec![
            mk(1, 100.0, 102.0, 99.0, 101.5),
            mk(2, 101.5, 104.0, 101.0, 103.5),
            mk(3, 103.5, 105.0, 102.0, 104.5),
            mk(4, 104.5, 104.8, 101.5, 102.0), // pullback trough = 101.5
            mk(5, 102.0, 106.5, 101.8, 106.0), // break bar 1 above 105.0
            mk(6, 106.0, 108.0, 105.5, 107.5), // break bar 2 confirms Uptrend! imp_keylevel = 99.0/101.5
            mk(7, 107.5, 107.8, 104.0, 105.0), // pullback trough = 104.0
        ];
        // Bar 8: Gap down to 96.0 (piercing below imp_keylevel!) but immediately fills back to 105.2 (`>= prev_close 105.0`)!
        bars.push(mk(8, 96.0, 105.5, 95.5, 105.2));
        // Bar 9: 1-bar poke above 108.0 (`close = 108.5`)
        bars.push(mk(9, 105.2, 109.0, 105.0, 108.5));
        // Bar 10: Immediate snapback inside below 108.0 (`close = 106.2`) -> 2-Bar FALSE BREAK TRAP!
        bars.push(mk(10, 108.5, 108.6, 105.8, 106.2));

        let res = compute_pa_medio_structure(&bars);
        assert_eq!(res[5].trend, MedioTrendState::Uptrend);
        let kl_before = res[6].imp_keylevel.expect("established imp_keylevel");

        // Assert Filled-GAP Noise Filter on Bar 8 (0-based idx = 7):
        assert!(
            res[7].filled_gap_noise,
            "Bar 8 must flag filled_gap_noise = true"
        );
        assert_eq!(res[7].trend, MedioTrendState::Uptrend);
        assert_eq!(
            res[7].imp_keylevel,
            Some(kl_before),
            "Filled-GAP noise must NOT corrupt imp_keylevel"
        );

        // Assert 2-Bar False Break Filter on Bar 10 (0-based idx = 9):
        assert!(
            res[9].false_break_trap,
            "Bar 10 must flag false_break_trap = true"
        );
        assert_eq!(
            res[9].imp_keylevel,
            Some(kl_before),
            "2-bar false break must NOT shift imp_keylevel prematurely"
        );
    }
}
