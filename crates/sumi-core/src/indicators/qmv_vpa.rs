//! `QMV_MERGED_VPA` — Causal Adaptive 2–3 Bar Ghost Candle Merger, `SMA(Vol, 5)`, and `T+3`
//! Volume Price Analysis State Machine (`Milestone M2`).
//!
//! Pure `f64`/`i64`, `wasm32-unknown-unknown`-compatible, single-pass $O(N)$ causal implementation.

use serde::{Deserialize, Serialize};

use crate::indicators::oscillators::compute_atr;
use crate::indicators::patterns::{QmvVnCandleClass, classify_qmv_vn_candle};
use crate::model::Candle;

/// Causal `T+3` Volume-Price Regime state per QMV VPA Doctrine (`Bài giảng VPA & Dòng tiền`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QmvVpaRegimeState {
    /// `Tiết cung -> Nổ Vol` trên vùng giá cao sau nhịp kéo dài = Đỉnh `"Cây thông Noel"`.
    ChristmasTreeClimax,
    /// `Tiết cung 2A-2`: Biên hẹp + `Vol < 0.70 * SMA(Vol, 5)` lành mạnh trong nền/nhịp test.
    TietCung2A2,
    /// `Đạp ga không chạy` (`Effort without Result`): `Vol >= 1.5 * SMA(Vol, 5)` nhưng thân hẹp / râu trên dài.
    StallingHighVol,
    /// `Rũ bỏ Pha D` (`5–10%` từ đỉnh gần nhất, cạn cung hoặc rút chân).
    ShakeoutStageD,
    /// `Phân phối trên đường xuống` (đỉnh thấp dần kèm nến đỏ biên rộng Vol cao).
    DistOnWayDown,
    /// `Cạn cung sau giảm sâu` (`Vol < 0.55 * SMA(Vol, 5)` liên tiếp).
    CanCungExhaust,
    /// `Hấp thụ cầu khỏe` (`Vol >= 1.25 * SMA(Vol, 5)` kèm đóng cửa `1/3` trên).
    HealthyAbsorption,
    #[default]
    Neutral,
}

impl QmvVpaRegimeState {
    #[inline]
    #[must_use]
    pub const fn label_vi(self) -> &'static str {
        match self {
            Self::ChristmasTreeClimax => "Cảnh Báo Đỉnh Cây Thông Noel (Tiết Cung → Nổ Vol Đỉnh)",
            Self::TietCung2A2 => "Tiết Cung 2A-2 Lành Mạnh (Nền Chặt Vol Thấp)",
            Self::StallingHighVol => "Đạp Ga Không Chạy (Vol To Giá Đứng / Râu Xả)",
            Self::ShakeoutStageD => "Rũ Bỏ Pha D (5–10% Cạn Cung / Rút Chân)",
            Self::DistOnWayDown => "Phân Phối Trên Đường Xuống (Bẫy Bắt Đáy)",
            Self::CanCungExhaust => "Cạn Cung Kiệt Lực Bán",
            Self::HealthyAbsorption => "Cầu Chủ Động Hấp Thụ Khỏe",
            Self::Neutral => "Trung Tính",
        }
    }
}

/// Adaptive 2–3 bar Ghost Merged Candle synthesized ONLY when price tests a structural special zone.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GhostMergedCandle {
    pub span_bars: u8,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub avg_volume: f64,
    pub merged_class: QmvVnCandleClass,
}

/// Per-bar causal evaluation of `QMV_MERGED_VPA`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QmvVpaBarPoint {
    pub bar_index: usize,
    pub timestamp: i64,
    pub vol_sma5: Option<f64>,
    pub rvol_sma5: Option<f64>,
    pub at_special_zone: bool,
    pub ghost_merged: Option<GhostMergedCandle>,
    pub vpa_state: QmvVpaRegimeState,
    pub spring: bool,
    pub upthrust: bool,
    /// Upthrust within prior `1..=3` bars whose high was decisively closed above at bar `t` (`Phủ định Upthrust`).
    pub upthrust_negated_3bar: bool,
    /// Strong bullish candle engulfing/closing above a prior high-volume red bar (`Kill Nến Đỏ`).
    pub kill_red: bool,
    /// Strong bearish candle closing below a prior high-volume green breakout bar (`Kill Nến Xanh`).
    pub kill_green: bool,
}

/// Returns the historically effective Vietnam daily price limit fraction at `timestamp` (seconds or ms),
/// accounting for the SSC `2008-03-27 → 2013-01-14` narrowed limit regime (`HOSE ±5%`, `HNX ±7%`, `UPCOM ±10%`)
/// before limits widened to `±7% / ±10% / ±15%` on `2013-01-15`.
#[inline]
#[must_use]
pub fn effective_vn_limit_pct_at(timestamp: i64, venue_limit_pct: f64) -> f64 {
    if venue_limit_pct <= 0.0 {
        return 0.0;
    }
    let ts_sec = if timestamp > 100_000_000_000 {
        timestamp.div_euclid(1_000)
    } else {
        timestamp
    };
    if (1_206_576_000..1_358_208_000).contains(&ts_sec) {
        if venue_limit_pct <= 0.075 {
            0.05
        } else if venue_limit_pct <= 0.11 {
            0.07
        } else {
            0.10
        }
    } else {
        venue_limit_pct
    }
}

/// Evaluates `QMV_MERGED_VPA` across `candles` in $O(N)$ causal time (`venue_limit_pct` default `0.07`).
#[must_use]
pub fn compute_qmv_merged_vpa(candles: &[Candle], venue_limit_pct: f64) -> Vec<QmvVpaBarPoint> {
    let n = candles.len();
    if n == 0 {
        return Vec::new();
    }

    let atr14 = compute_atr(candles, 14);
    let mut out = Vec::with_capacity(n);
    let mut vol_sum5 = 0.0_f64;
    let mut last_upthrust_bar: Option<(usize, f64)> = None;
    let mut last_sig_red: Option<(usize, f64)> = None; // (bar_idx, red_open)
    let mut last_sig_green: Option<(usize, f64)> = None; // (bar_idx, green_open)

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
        let rvol_sma5 = vol_sma5.map(|sma| v / sma);
        let atr = atr14[t].unwrap_or_else(|| (c.high - c.low).max(c.close.abs() * 0.015));

        // Causal 20-bar prior rolling high/low (`[t-20 .. t-1]`) to identify Special Support/Resistance Zones
        let mut prior_hi20 = f64::NEG_INFINITY;
        let mut prior_lo20 = f64::INFINITY;
        if t >= 3 {
            let s = t.saturating_sub(20);
            for prev in &candles[s..t] {
                prior_hi20 = prior_hi20.max(prev.high);
                prior_lo20 = prior_lo20.min(prev.low);
            }
        }

        let near_resistance = prior_hi20.is_finite() && (c.high - prior_hi20).abs() <= 1.25 * atr;
        let near_support = prior_lo20.is_finite() && (c.low - prior_lo20).abs() <= 1.25 * atr;
        let at_special_zone = near_resistance || near_support;

        // Synthesize 2–3 bar Ghost Merged Candle strictly inside special zones
        let mut ghost_merged = None;
        if at_special_zone && t >= 1 {
            // Try 2-bar merge `[t-1..=t]` first, then 3-bar `[t-2..=t]` if 2-bar is mid-neutral
            for span in [2_usize, 3_usize] {
                if t + 1 < span {
                    continue;
                }
                let slice = &candles[t + 1 - span..=t];
                let m_open = slice[0].open;
                let m_close = slice[span - 1].close;
                let m_high = slice.iter().fold(f64::NEG_INFINITY, |a, b| a.max(b.high));
                let m_low = slice.iter().fold(f64::INFINITY, |a, b| a.min(b.low));
                let m_vol = slice.iter().map(|b| b.volume.max(0.0)).sum::<f64>() / (span as f64);
                let synth = Candle {
                    timestamp: c.timestamp,
                    date_label: String::new(),
                    open: m_open,
                    high: m_high,
                    low: m_low,
                    close: m_close,
                    volume: m_vol,
                };
                let ref_p = (t >= span).then(|| candles[t - span].close);
                let eval = classify_qmv_vn_candle(&synth, ref_p, venue_limit_pct, vol_sma5);
                if matches!(
                    eval.class,
                    QmvVnCandleClass::OneThirdTopBull
                        | QmvVnCandleClass::OneThirdBottomBear
                        | QmvVnCandleClass::MarubozuBull
                        | QmvVnCandleClass::MarubozuBear
                ) {
                    ghost_merged = Some(GhostMergedCandle {
                        span_bars: span as u8,
                        open: m_open,
                        high: m_high,
                        low: m_low,
                        close: m_close,
                        avg_volume: m_vol,
                        merged_class: eval.class,
                    });
                    break;
                }
            }
        }

        let single_eval = classify_qmv_vn_candle(
            c,
            t.checked_sub(1).map(|i| candles[i].close),
            venue_limit_pct,
            vol_sma5,
        );
        let eff_class = ghost_merged.map_or(single_eval.class, |g| g.merged_class);

        // Spring: pierces/tests 20-bar support and rejects into top 1/3 (single or 2–3 bar merged!)
        let spring = prior_lo20.is_finite()
            && (c.low <= prior_lo20 * 1.005
                || ghost_merged.is_some_and(|g| g.low <= prior_lo20 * 1.005))
            && c.close >= prior_lo20
            && matches!(
                eff_class,
                QmvVnCandleClass::OneThirdTopBull
                    | QmvVnCandleClass::MarubozuBull
                    | QmvVnCandleClass::SolidBullCeiling
            );

        // Upthrust: pierces/tests 20-bar high and rejects into bottom 1/3
        let upthrust = prior_hi20.is_finite()
            && (c.high >= prior_hi20 * 0.995
                || ghost_merged.is_some_and(|g| g.high >= prior_hi20 * 0.995))
            && c.close <= prior_hi20 * 1.005
            && matches!(
                eff_class,
                QmvVnCandleClass::OneThirdBottomBear
                    | QmvVnCandleClass::MarubozuBear
                    | QmvVnCandleClass::SolidBearFloor
            );

        let mut upthrust_negated_3bar = false;
        if let Some((ut_idx, ut_high)) = last_upthrust_bar {
            if t > ut_idx && t - ut_idx <= 3 && c.close > ut_high {
                upthrust_negated_3bar = true;
                last_upthrust_bar = None;
            } else if t - ut_idx > 3 {
                last_upthrust_bar = None;
            }
        }
        if upthrust {
            last_upthrust_bar = Some((t, c.high));
        }

        // Kill Red / Kill Green (`<= 5` bars memory)
        let rv = rvol_sma5.unwrap_or(1.0);
        let kill_red = last_sig_red
            .is_some_and(|(idx, r_open)| t > idx && t - idx <= 5 && c.close > r_open && rv >= 1.0);
        if kill_red {
            last_sig_red = None;
        }
        let kill_green = last_sig_green
            .is_some_and(|(idx, g_open)| t > idx && t - idx <= 5 && c.close < g_open && rv >= 1.0);
        if kill_green {
            last_sig_green = None;
        }

        if c.close < c.open && (c.open - c.close) >= 0.60 * atr && rv >= 1.15 {
            last_sig_red = Some((t, c.open));
        }
        if c.close > c.open && (c.close - c.open) >= 0.60 * atr && rv >= 1.15 {
            last_sig_green = Some((t, c.open));
        }

        // Causal T+3 VPA Regime State Machine
        let runup_20 = if t >= 20 && candles[t - 20].close > 0.0 {
            (c.close - candles[t - 20].close) / candles[t - 20].close
        } else {
            0.0
        };
        let prior_tiet_cung = t >= 2
            && vol_sma5.is_some_and(|sma| {
                candles[t - 1].volume <= 0.78 * sma || candles[t - 2].volume <= 0.78 * sma
            });
        let drawdown_from_hi20 = if prior_hi20.is_finite() && prior_hi20 > 0.0 {
            (prior_hi20 - c.low) / prior_hi20
        } else {
            0.0
        };
        let body = (c.close - c.open).abs();
        let range = (c.high - c.low).max(1.0e-9);
        let ret_1d = if t >= 1 && candles[t - 1].close > 0.0 {
            (c.close - candles[t - 1].close) / candles[t - 1].close
        } else {
            0.0
        };
        let eff_limit_pct = effective_vn_limit_pct_at(c.timestamp, venue_limit_pct);
        let floor_thresh = if eff_limit_pct > 0.0 {
            -(eff_limit_pct - 0.005).max(0.043)
        } else {
            -0.064
        };
        // Case Study 3 & Pre-2013 ±5% Fix (`OGC/STB 08/2012`, `DIG 2022-01-18`, `NVL 11/2022`):
        // White-bid floor-locked bars (`O == H == L == C` at floor, or gap-to-floor pinned at Low on
        // collapsed RVol <= 0.30) MUST NEVER be mislabeled as healthy `TietCung2A2`!
        let pinned_at_floor_low = c.close <= c.low + c.close.abs() * 0.0015
            && ((c.high - c.low).abs() <= c.close.abs() * 0.0025 || rv <= 0.30);
        let is_floor_locked_illiquid = t >= 1 && ret_1d <= floor_thresh && pinned_at_floor_low;

        // Bottleneck #7 Fix: Raise `ChristmasTreeClimax` parabolic runup threshold from `+18%/20d` to
        // `>= +35%/20d` so normal bluechip bull-wave pauses are never prematurely trimmed as climax tops.
        let vpa_state = if is_floor_locked_illiquid {
            QmvVpaRegimeState::DistOnWayDown
        } else if runup_20 >= 0.35
            && prior_tiet_cung
            && rv >= 1.75
            && (c.close <= c.open || (c.high - c.close) >= 0.45 * range)
        {
            QmvVpaRegimeState::ChristmasTreeClimax
        } else if rv >= 1.50 && (body <= 0.32 * atr || (c.high - c.close) >= 0.55 * range) {
            QmvVpaRegimeState::StallingHighVol
        } else if t >= 10
            && c.close < candles[t - 10].close
            && c.close < c.open
            && body >= 0.70 * atr
            && rv >= 1.25
        {
            QmvVpaRegimeState::DistOnWayDown
        } else if (0.045..=0.115).contains(&drawdown_from_hi20)
            && runup_20 > -0.02
            && ret_1d > -0.045
            && (rv <= 0.75 || spring)
        {
            QmvVpaRegimeState::ShakeoutStageD
        } else if rv <= 0.72 && range <= 0.85 * atr && runup_20 >= -0.04 && ret_1d >= -0.028 {
            QmvVpaRegimeState::TietCung2A2
        } else if rv <= 0.58
            && ret_1d >= -0.04
            && t >= 1
            && vol_sma5.is_some_and(|sma| candles[t - 1].volume <= 0.65 * sma)
        {
            QmvVpaRegimeState::CanCungExhaust
        } else if rv >= 1.25 && c.close > c.open && (c.close - c.low) >= 0.66 * range {
            QmvVpaRegimeState::HealthyAbsorption
        } else {
            QmvVpaRegimeState::Neutral
        };

        out.push(QmvVpaBarPoint {
            bar_index: t,
            timestamp: c.timestamp,
            vol_sma5,
            rvol_sma5,
            at_special_zone,
            ghost_merged,
            vpa_state,
            spring,
            upthrust,
            upthrust_negated_3bar,
            kill_red,
            kill_green,
        });
    }

    out
}
