//! `QMV_ZONE_3TOUCH` — Panic-Wick Clipped Support/Resistance Zones, `Touch #1/#2/#3` Counter,
//! 3-Slope Consolidation Boxes, `2/3` Breakout Body Rule, and Causal `R:R` (`Milestone M2`).
//!
//! Pure `f64`/`i64`, `wasm32-unknown-unknown`-compatible, single-pass $O(N)$ causal engine.

use serde::{Deserialize, Serialize};

use crate::indicators::oscillators::compute_atr;
use crate::model::Candle;

/// QMV 3-Slope Box Pattern (`Hộp xu hướng dốc lên / dốc xuống / đi ngang`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QmvBoxSlopeKind {
    /// Hộp dốc lên sau nhịp tăng = Cảnh báo suy yếu cầu / Bearish Rising Wedge.
    SlopeUpBearish,
    /// Hộp dốc xuống nhẹ trong Uptrend = Bull Flag tích lũy lành mạnh.
    SlopeDownBullish,
    /// Hộp ngang chạm lần `1–2` = Tiếp diễn xu hướng.
    FlatCont12,
    /// Hộp ngang chạm lần `>= 3` = Cảnh báo phá vỡ / Đảo chiều tại biên chạm thứ 3!
    FlatRev3,
    #[default]
    None,
}

impl QmvBoxSlopeKind {
    #[inline]
    #[must_use]
    pub const fn label_vi(self) -> &'static str {
        match self {
            Self::SlopeUpBearish => "Hộp Dốc Lên (Suy Yếu Cầu — Cảnh Giác Gãy)",
            Self::SlopeDownBullish => "Hộp Cờ Dốc Xuống (Rũ Lành Mạnh)",
            Self::FlatCont12 => "Hộp Ngang Chạm #1–#2 (Tiếp Diễn)",
            Self::FlatRev3 => "Hộp Ngang Chạm #3+ (Quá Tam Ba Bận)",
            Self::None => "Chưa Hình Thành Hộp",
        }
    }
}

/// Per-bar causal output of `QMV_ZONE_3TOUCH`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QmvZoneBarPoint {
    pub bar_index: usize,
    pub timestamp: i64,
    pub clipped_high: f64,
    pub clipped_low: f64,
    pub support_zone_mid: Option<f64>,
    pub support_zone_upper: Option<f64>,
    pub resistance_zone_mid: Option<f64>,
    pub resistance_zone_lower: Option<f64>,
    pub support_touches: u8,
    pub resistance_touches: u8,
    pub third_touch_alert: bool,
    /// `true` when rolling 22-bar (`~1 Month`) high matches rolling 66-bar (`~1 Quarter`) high.
    pub month_eq_quarter_high: bool,
    pub box_slope: QmvBoxSlopeKind,
    /// `true` when `>= 2/3` of the bullish candle body closes decisively above `resistance_zone_mid`.
    pub breakout_body_2_3: bool,
    /// QMV `2/3` parabolic wave profit-lock level (`wave_low + 2/3 * (wave_high - wave_low)`).
    pub parabolic_2_3_stop: Option<f64>,
    /// Strictly causal reward-to-risk `(resistance - close) / (close - support)` at bar `t`.
    pub causal_rr_ratio: Option<f64>,
}

/// Clips panic outlier wicks (`> 1.8 * ATR14`) back toward the candle body so panic needles never
/// distort structural QMV horizontal zones.
#[inline]
#[must_use]
pub fn clip_panic_wicks(bar: &Candle, atr: f64) -> (f64, f64) {
    let body_hi = bar.open.max(bar.close);
    let body_lo = bar.open.min(bar.close);
    let safe_atr = atr.max(1.0e-9);
    let max_wick = 1.65 * safe_atr;
    let clipped_hi = bar.high.min(body_hi + max_wick);
    let clipped_lo = bar.low.max(body_lo - max_wick);
    (clipped_lo, clipped_hi)
}

/// Evaluates `QMV_ZONE_3TOUCH` causally across `candles` in $O(N)$ time (`60`-bar rolling structural window).
#[must_use]
pub fn compute_qmv_zone_3touch(candles: &[Candle]) -> Vec<QmvZoneBarPoint> {
    let n = candles.len();
    if n == 0 {
        return Vec::new();
    }

    let atr14 = compute_atr(candles, 14);
    let mut clipped_lo_arr = vec![0.0_f64; n];
    let mut clipped_hi_arr = vec![0.0_f64; n];
    for t in 0..n {
        let atr = atr14[t].unwrap_or_else(|| (candles[t].high - candles[t].low).max(1.0e-6));
        let (clo, chi) = clip_panic_wicks(&candles[t], atr);
        clipped_lo_arr[t] = clo;
        clipped_hi_arr[t] = chi;
    }

    let mut out = Vec::with_capacity(n);
    const WIN: usize = 55;

    for t in 0..n {
        let c = &candles[t];
        let atr = atr14[t].unwrap_or_else(|| (c.high - c.low).max(c.close.abs() * 0.015));
        let band_half = (0.45 * atr).max(c.close.abs() * 0.004);

        if t < 10 {
            out.push(QmvZoneBarPoint {
                bar_index: t,
                timestamp: c.timestamp,
                clipped_high: clipped_hi_arr[t],
                clipped_low: clipped_lo_arr[t],
                ..QmvZoneBarPoint::default()
            });
            continue;
        }

        let w_start = t.saturating_sub(WIN);
        // Prior structural zone bounds (`w_start .. t`, excluding bar `t` for clean breakout detection!)
        let mut sup_lo = f64::INFINITY;
        let mut res_hi = f64::NEG_INFINITY;
        for k in w_start..t {
            sup_lo = sup_lo.min(clipped_lo_arr[k]);
            res_hi = res_hi.max(clipped_hi_arr[k]);
        }

        let sup_upper = sup_lo + band_half;
        let res_lower = (res_hi - band_half).max(sup_lo);

        // Count distinct causal touches separated by `>= 3` bars over `w_start..=t`
        let mut sup_touches = 0_u8;
        let mut res_touches = 0_u8;
        let mut last_sup_idx: Option<usize> = None;
        let mut last_res_idx: Option<usize> = None;

        for (k, bar_k) in candles.iter().enumerate().take(t + 1).skip(w_start) {
            if bar_k.low <= sup_upper && last_sup_idx.is_none_or(|prev| k >= prev + 3) {
                sup_touches = sup_touches.saturating_add(1);
                last_sup_idx = Some(k);
            }
            if bar_k.high >= res_lower && last_res_idx.is_none_or(|prev| k >= prev + 3) {
                res_touches = res_touches.saturating_add(1);
                last_res_idx = Some(k);
            }
        }

        let third_touch_alert =
            (c.low <= sup_upper && sup_touches >= 3) || (c.high >= res_lower && res_touches >= 3);

        // MonthHigh (22d) == QuarterHigh (66d) macro resistance confluence
        let m_start = (t + 1).saturating_sub(22);
        let q_start = (t + 1).saturating_sub(66);
        let hi_22 = candles[m_start..=t]
            .iter()
            .fold(f64::NEG_INFINITY, |a, b| a.max(b.high));
        let hi_66 = candles[q_start..=t]
            .iter()
            .fold(f64::NEG_INFINITY, |a, b| a.max(b.high));
        let month_eq_quarter_high =
            t >= 44 && hi_66 > 0.0 && ((hi_66 - hi_22).abs() / hi_66) <= 0.0035;

        // 20-bar box slope classification
        let b_start = t.saturating_sub(19);
        let mid_idx = (b_start + t) / 2;
        let first_half_hi = candles[b_start..=mid_idx]
            .iter()
            .fold(f64::NEG_INFINITY, |a, b| a.max(b.high));
        let second_half_hi = candles[mid_idx..=t]
            .iter()
            .fold(f64::NEG_INFINITY, |a, b| a.max(b.high));
        let first_half_lo = candles[b_start..=mid_idx]
            .iter()
            .fold(f64::INFINITY, |a, b| a.min(b.low));
        let second_half_lo = candles[mid_idx..=t]
            .iter()
            .fold(f64::INFINITY, |a, b| a.min(b.low));

        let box_height = (res_hi - sup_lo).max(1.0e-9);
        let is_compact_box = box_height <= 5.5 * atr;
        let box_slope = if !is_compact_box {
            QmvBoxSlopeKind::None
        } else if second_half_hi > first_half_hi + 0.35 * atr
            && second_half_lo > first_half_lo + 0.35 * atr
        {
            QmvBoxSlopeKind::SlopeUpBearish
        } else if second_half_hi < first_half_hi - 0.35 * atr
            && second_half_lo < first_half_lo - 0.35 * atr
        {
            QmvBoxSlopeKind::SlopeDownBullish
        } else if sup_touches >= 3 || res_touches >= 3 {
            QmvBoxSlopeKind::FlatRev3
        } else {
            QmvBoxSlopeKind::FlatCont12
        };

        // QMV Breakout Rule: >= 2/3 of bullish candle body closes decisively outside resistance!
        let body = c.close - c.open;
        let breakout_body_2_3 =
            body > 0.0 && c.close > res_hi && (c.close - res_hi) >= (2.0 / 3.0) * body;

        // QMV Parabolic 2/3 Wave Stop (`sup_lo + 2/3 * (wave_hi - sup_lo)`)
        let wave_hi = res_hi.max(c.high);
        let parabolic_2_3_stop =
            (wave_hi > sup_lo + 2.0 * atr).then_some(sup_lo + (2.0 / 3.0) * (wave_hi - sup_lo));

        // Conflict #5 Fix: Anchor risk to recent 20-bar box floor when trending higher inside the
        // 55-bar envelope, and project box-height breakout target once price enters the upper band.
        let recent_sup_20 = first_half_lo.min(second_half_lo);
        let active_sup = if recent_sup_20 > sup_lo && c.close > recent_sup_20 + 0.5 * atr {
            recent_sup_20
        } else {
            sup_lo
        };
        let proj_height = (res_hi - active_sup).max(2.0 * atr);
        let (eff_target, eff_stop) = if c.close >= res_lower {
            (res_hi + proj_height, active_sup.min(c.low - 0.5 * atr))
        } else {
            (res_hi, active_sup)
        };
        let risk = c.close - eff_stop;
        let reward = eff_target - c.close;
        let causal_rr_ratio = if risk > 1.0e-6 && reward >= 0.0 {
            Some((reward / risk).clamp(0.0, 25.0))
        } else {
            Some(0.0)
        };

        out.push(QmvZoneBarPoint {
            bar_index: t,
            timestamp: c.timestamp,
            clipped_high: clipped_hi_arr[t],
            clipped_low: clipped_lo_arr[t],
            support_zone_mid: Some(sup_lo),
            support_zone_upper: Some(sup_upper),
            resistance_zone_mid: Some(res_hi),
            resistance_zone_lower: Some(res_lower),
            support_touches: sup_touches,
            resistance_touches: res_touches,
            third_touch_alert,
            month_eq_quarter_high,
            box_slope,
            breakout_body_2_3,
            parabolic_2_3_stop,
            causal_rr_ratio,
        });
    }

    out
}
