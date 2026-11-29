//! `QMV_REGIME_RIBBON_DIV` — Automatic `Trending vs Sideways` Switcher, `BB(15, 2)` 2nd-Dip Buy,
//! `Ichimoku (6, 18, 36, 18)` Bear-Trap / Thin Kumo, `CCI(14) + SMA(5)` Trendline Break, and
//! Causal 4-Way & 3-Bottom `MACD` Divergence (`Milestone M2`).
//!
//! Strictly causal (`C[t] > H[lowest_bar]` / `C[t] < L[highest_bar]` pivot confirmation, zero repaint).

use serde::{Deserialize, Serialize};

use crate::indicators::bands::compute_bollinger_slices;
use crate::indicators::extended::{compute_adx, compute_cci};
use crate::indicators::ichimoku::{IchimokuConfig, compute_ichimoku};
use crate::indicators::moving_averages::{compute_ema_slices, compute_sma_slices};
use crate::indicators::oscillators::{compute_macd_slices, compute_rsi_slices};
use crate::model::Candle;

/// Automatic QMV Regime Mode (`TrendingUp / TrendingDown / SidewaysBox`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QmvMarketMode {
    TrendingUp,
    TrendingDown,
    #[default]
    SidewaysBox,
}

impl QmvMarketMode {
    #[inline]
    #[must_use]
    pub const fn label_vi(self) -> &'static str {
        match self {
            Self::TrendingUp => "Có Xu Hướng Tăng (Khóa Bán Non RSI>70)",
            Self::TrendingDown => "Có Xu Hướng Giảm (Cấm Bắt Đáy Sớm)",
            Self::SidewaysBox => "Đi Ngang Hộp (Tắt Nhiễu Giao Cắt MA)",
        }
    }
}

/// Per-bar output of `QMV_REGIME_RIBBON_DIV`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QmvRegimeDivBarPoint {
    pub bar_index: usize,
    pub timestamp: i64,
    pub mode: QmvMarketMode,
    /// `true` when `mode == TrendingUp`: prevents premature selling solely because `RSI(14) > 70`.
    pub suppress_premature_rsi_sell: bool,
    /// `true` when `mode == SidewaysBox`: disables whipsaw MA crossover signals.
    pub disable_ma_cross_noise: bool,
    pub rsi_14: Option<f64>,
    pub cci_14: Option<f64>,
    pub cci_sma5: Option<f64>,
    /// Bollinger `(15, 2.0)` 2nd dip & re-entry above lower band (`Tụt dải dưới lần 2 rút chân vào trong`).
    pub bb15_2_second_dip_buy: bool,
    /// Ichimoku V7 `(6, 18, 36, 18)` Bear-Trap reclaim above Kumo / Kijun.
    pub ichimoku_v7_bear_trap_buy: bool,
    /// Thin Kumo Twist warning (`|SpanA - SpanB| / Close < 0.8%`).
    pub ichimoku_thin_kumo_warning: bool,
    /// Causal breakout of descending resistance trendline drawn across 2 prior `RSI(14)` / `CCI(14)` peaks.
    pub osc_trendline_break_up: bool,
    pub osc_trendline_break_down: bool,
    pub regular_bull_div: bool,
    pub regular_bear_div: bool,
    pub hidden_bull_div: bool,
    pub hidden_bear_div: bool,
    pub macd_three_bottom_bull_div: bool,
}

#[derive(Clone, Copy)]
struct OscPivot {
    idx: usize,
    price_ext: f64,
    trigger_bar_bound: f64,
    rsi: f64,
    macd_hist: f64,
}

/// Evaluates `QMV_REGIME_RIBBON_DIV` causally in $O(N)$ linear time.
#[must_use]
pub fn compute_qmv_regime_ribbon_div(candles: &[Candle]) -> Vec<QmvRegimeDivBarPoint> {
    let n = candles.len();
    if n == 0 {
        return Vec::new();
    }

    let closes: Vec<f64> = candles.iter().map(|c| c.close).collect();
    let sma20 = compute_sma_slices(&closes, 20);
    let ema50 = compute_ema_slices(&closes, 50);
    let adx = compute_adx(candles, 14);
    let rsi = compute_rsi_slices(&closes, 14);
    let cci = compute_cci(candles, 14);
    let macd = compute_macd_slices(&closes, 12, 26, 9);
    let bb15 = compute_bollinger_slices(&closes, 15, 2.0);
    let ichi = compute_ichimoku(
        candles,
        IchimokuConfig {
            tenkan_period: 6,
            kijun_period: 18,
            senkou_b_period: 36,
            displacement: 18,
            show_chikou: true,
        },
    );

    let mut cci_sma5 = vec![None; n];
    let mut cci_sum5 = 0.0_f64;
    let mut cci_valid5 = 0_usize;
    for t in 0..n {
        if let Some(v) = cci[t] {
            cci_sum5 += v;
            cci_valid5 += 1;
        }
        if t >= 5
            && let Some(old) = cci[t - 5]
        {
            cci_sum5 -= old;
            cci_valid5 = cci_valid5.saturating_sub(1);
        }
        if cci_valid5 == 5 {
            cci_sma5[t] = Some(cci_sum5 / 5.0);
        }
    }

    // Fixed-size O(1) causal pivot buffers (`[OscPivot; 4]`) confirmed with `right = 2` bars
    let mut low_pivots: Vec<OscPivot> = Vec::with_capacity(4);
    let mut high_pivots: Vec<OscPivot> = Vec::with_capacity(4);
    let mut last_bb_pierce_idx: Option<usize> = None;

    let mut out = Vec::with_capacity(n);
    for t in 0..n {
        let c = &candles[t];
        let ma20 = sma20[t].unwrap_or(c.close);
        let ma50 = ema50[t].unwrap_or(c.close);
        let adx_val = adx.adx[t].unwrap_or(18.0);
        let prev_ma20 = t.checked_sub(4).and_then(|i| sma20[i]).unwrap_or(ma20);

        let mode = if adx_val >= 21.0 && c.close > ma20 && ma20 > ma50 && ma20 > prev_ma20 {
            QmvMarketMode::TrendingUp
        } else if adx_val >= 21.0 && c.close < ma20 && ma20 < ma50 && ma20 < prev_ma20 {
            QmvMarketMode::TrendingDown
        } else {
            QmvMarketMode::SidewaysBox
        };

        // Confirm causal pivot at `p = t - 2` (`left = 2`, `right = 2`)
        if t >= 4 {
            let p = t - 2;
            let cp = &candles[p];
            let is_low_piv = cp.low <= candles[p - 1].low
                && cp.low <= candles[p - 2].low
                && cp.low < candles[p + 1].low
                && cp.low <= candles[p + 2].low;
            if is_low_piv && let (Some(r), Some(mh)) = (rsi[p], macd.histogram[p]) {
                if low_pivots.len() == 4 {
                    low_pivots.remove(0);
                }
                low_pivots.push(OscPivot {
                    idx: p,
                    price_ext: cp.low,
                    trigger_bar_bound: cp.high,
                    rsi: r,
                    macd_hist: mh,
                });
            }

            let is_high_piv = cp.high >= candles[p - 1].high
                && cp.high >= candles[p - 2].high
                && cp.high > candles[p + 1].high
                && cp.high >= candles[p + 2].high;
            if is_high_piv && let (Some(r), Some(mh)) = (rsi[p], macd.histogram[p]) {
                if high_pivots.len() == 4 {
                    high_pivots.remove(0);
                }
                high_pivots.push(OscPivot {
                    idx: p,
                    price_ext: cp.high,
                    trigger_bar_bound: cp.low,
                    rsi: r,
                    macd_hist: mh,
                });
            }
        }

        // BB(15, 2.0) 2nd dip & re-entry inside lower band
        let mut bb15_2_second_dip_buy = false;
        if let Some(lo_band) = bb15.lower[t]
            && c.low <= lo_band * 1.002
            && c.close > lo_band
        {
            if let Some(prev_dip) = last_bb_pierce_idx
                && t >= prev_dip + 3
                && t <= prev_dip + 22
            {
                bb15_2_second_dip_buy = true;
            }
            last_bb_pierce_idx = Some(t);
        }

        // Ichimoku V7 (6, 18, 36, 18) Bear-Trap & Thin Kumo
        let (ichimoku_v7_bear_trap_buy, ichimoku_thin_kumo_warning) =
            match (ichi.senkou_a[t], ichi.senkou_b[t], ichi.kijun[t]) {
                (Some(sa), Some(sb), Some(kj)) => {
                    let cloud_top = sa.max(sb);
                    let cloud_bot = sa.min(sb);
                    let thin = c.close > 0.0 && ((sa - sb).abs() / c.close) < 0.008;
                    let bear_trap = t >= 2
                        && (candles[t - 1].close < cloud_bot || candles[t - 2].close < cloud_bot)
                        && c.close > cloud_top.max(kj);
                    (bear_trap, thin)
                }
                _ => (false, false),
            };

        // Oscillator Trendline Break on RSI(14) across last 2 high/low pivots
        let mut osc_trendline_break_up = false;
        if high_pivots.len() >= 2
            && let (Some(r_curr), Some(r_prev)) = (rsi[t], t.checked_sub(1).and_then(|i| rsi[i]))
        {
            let p1 = high_pivots[high_pivots.len() - 2];
            let p2 = high_pivots[high_pivots.len() - 1];
            if p2.idx > p1.idx && p2.rsi < p1.rsi {
                let slope = (p2.rsi - p1.rsi) / ((p2.idx - p1.idx) as f64);
                let tl_t = p2.rsi + slope * ((t - p2.idx) as f64);
                let tl_prev = p2.rsi + slope * ((t.saturating_sub(1) - p2.idx) as f64);
                if (15.0..=75.0).contains(&tl_t) && r_prev <= tl_prev && r_curr > tl_t + 1.0 {
                    osc_trendline_break_up = true;
                }
            }
        }

        let mut osc_trendline_break_down = false;
        if low_pivots.len() >= 2
            && let (Some(r_curr), Some(r_prev)) = (rsi[t], t.checked_sub(1).and_then(|i| rsi[i]))
        {
            let p1 = low_pivots[low_pivots.len() - 2];
            let p2 = low_pivots[low_pivots.len() - 1];
            if p2.idx > p1.idx && p2.rsi > p1.rsi {
                let slope = (p2.rsi - p1.rsi) / ((p2.idx - p1.idx) as f64);
                let tl_t = p2.rsi + slope * ((t - p2.idx) as f64);
                let tl_prev = p2.rsi + slope * ((t.saturating_sub(1) - p2.idx) as f64);
                if (25.0..=85.0).contains(&tl_t) && r_prev >= tl_prev && r_curr < tl_t - 1.0 {
                    osc_trendline_break_down = true;
                }
            }
        }

        // Strictly causal 4-Way Divergences + 3-Bottom MACD Divergence:
        // Confirmed ONLY when `C[t] > H[lowest_bar]` (bullish) or `C[t] < L[highest_bar]` (bearish)!
        let mut regular_bull_div = false;
        let mut hidden_bull_div = false;
        let mut macd_three_bottom_bull_div = false;
        if low_pivots.len() >= 2 {
            let p1 = low_pivots[low_pivots.len() - 2];
            let p2 = low_pivots[low_pivots.len() - 1];
            if t >= p2.idx + 2 && t <= p2.idx + 8 && c.close > p2.trigger_bar_bound {
                if p2.price_ext < p1.price_ext
                    && (p2.rsi > p1.rsi + 1.5 || p2.macd_hist > p1.macd_hist)
                {
                    regular_bull_div = true;
                }
                if p2.price_ext > p1.price_ext
                    && p2.rsi < p1.rsi - 1.5
                    && mode == QmvMarketMode::TrendingUp
                {
                    hidden_bull_div = true;
                }
                if low_pivots.len() >= 3 {
                    let p0 = low_pivots[low_pivots.len() - 3];
                    if p2.price_ext <= p1.price_ext
                        && p1.price_ext <= p0.price_ext
                        && p2.macd_hist > p1.macd_hist
                        && p1.macd_hist > p0.macd_hist
                    {
                        macd_three_bottom_bull_div = true;
                    }
                }
            }
        }

        let mut regular_bear_div = false;
        let mut hidden_bear_div = false;
        if high_pivots.len() >= 2 {
            let p1 = high_pivots[high_pivots.len() - 2];
            let p2 = high_pivots[high_pivots.len() - 1];
            if t >= p2.idx + 2 && t <= p2.idx + 8 && c.close < p2.trigger_bar_bound {
                if p2.price_ext > p1.price_ext
                    && (p2.rsi < p1.rsi - 1.5 || p2.macd_hist < p1.macd_hist)
                {
                    regular_bear_div = true;
                }
                if p2.price_ext < p1.price_ext
                    && p2.rsi > p1.rsi + 1.5
                    && mode == QmvMarketMode::TrendingDown
                {
                    hidden_bear_div = true;
                }
            }
        }

        out.push(QmvRegimeDivBarPoint {
            bar_index: t,
            timestamp: c.timestamp,
            mode,
            suppress_premature_rsi_sell: mode == QmvMarketMode::TrendingUp,
            disable_ma_cross_noise: mode == QmvMarketMode::SidewaysBox,
            rsi_14: rsi[t],
            cci_14: cci[t],
            cci_sma5: cci_sma5[t],
            bb15_2_second_dip_buy,
            ichimoku_v7_bear_trap_buy,
            ichimoku_thin_kumo_warning,
            osc_trendline_break_up,
            osc_trendline_break_down,
            regular_bull_div,
            regular_bear_div,
            hidden_bull_div,
            hidden_bear_div,
            macd_three_bottom_bull_div,
        });
    }

    out
}
