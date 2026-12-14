//! Pure `f64`, `wasm32-unknown-unknown`-compatible Multi-Horizon Money Flow Blackbox (`ProxyBB`)
//! Engine (`Milestone R18 / Wave 17` — `B4`).
//!
//! Implements the `bb_v1_ohlcv_proxy` rolling true-range order-imbalance proxy across `6` horizons
//! (`T03`, `T05`, `T10`, `T20`, `T50`, `T200`) strictly enforcing:
//! - `AT01`: Bounds `oib_raw in [-1.0, +1.0]`, `bb_value in [0.0, 100.0]`.
//! - `AT05`: Zero rolling trading value yields `bb_value = None` (never silently `50.0`!).
//! - `AT06` / `AT07`: Strictly causal rolling `[t + 1 - H ..= t]` window with future invariance.
//! - `AT08`: Warmup `t + 1 < H` yields `is_warmup = true` and `bb_value = None`.
//! - `AT15`: True-range span `max(H, prev_C) - min(L, prev_C)` with scale-relative flat-bar `0.0` pressure.
//! - `AT18`: Causal `BBDirection` (`±1e-7` hysteresis vs prior valid score) and `BBRegime` (`50.0 ± 1e-7`).

use serde::{Deserialize, Serialize};

use crate::model::Candle;

use super::ReferenceLevel;

/// Canonical methodology tag emitted for OHLCV-derived Money Flow Blackbox series (`AT13`).
pub const PROXY_BB_METHODOLOGY_VERSION: &str = "bb_v1_ohlcv_proxy";

/// Reference guides for [`OscillatorPaneId::ProxyBb`] (`[30, 50, 70]`).
pub const PROXY_BB_REFERENCE_LEVELS: [ReferenceLevel; 3] = [
    ReferenceLevel {
        value: 30.0,
        label: "30",
    },
    ReferenceLevel {
        value: 50.0,
        label: "50",
    },
    ReferenceLevel {
        value: 70.0,
        label: "70",
    },
];

/// Fixed bounds hint for `ProxyBB` (`[0, 100]`).
pub const PROXY_BB_FIXED_BOUNDS_HINT: (f64, f64) = (0.0, 100.0);

/// Canonical `6` rolling horizons of Money Flow `ProxyBB`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum BBHorizon {
    T03,
    T05,
    T10,
    #[default]
    T20,
    T50,
    T200,
}

impl BBHorizon {
    pub const ALL: [Self; 6] = [
        Self::T03,
        Self::T05,
        Self::T10,
        Self::T20,
        Self::T50,
        Self::T200,
    ];

    #[inline]
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::T03 => 0,
            Self::T05 => 1,
            Self::T10 => 2,
            Self::T20 => 3,
            Self::T50 => 4,
            Self::T200 => 5,
        }
    }

    #[inline]
    #[must_use]
    pub const fn lookback_bars(self) -> usize {
        match self {
            Self::T03 => 3,
            Self::T05 => 5,
            Self::T10 => 10,
            Self::T20 => 20,
            Self::T50 => 50,
            Self::T200 => 200,
        }
    }

    #[inline]
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::T03 => "T03",
            Self::T05 => "T05",
            Self::T10 => "T10",
            Self::T20 => "T20",
            Self::T50 => "T50",
            Self::T200 => "T200",
        }
    }

    #[must_use]
    pub fn from_lookback(bars: usize) -> Self {
        match bars {
            0..=3 => Self::T03,
            4..=5 => Self::T05,
            6..=10 => Self::T10,
            11..=20 => Self::T20,
            21..=50 => Self::T50,
            _ => Self::T200,
        }
    }

    #[must_use]
    pub fn parse_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "T03" | "3" => Some(Self::T03),
            "T05" | "5" => Some(Self::T05),
            "T10" | "10" => Some(Self::T10),
            "T20" | "20" => Some(Self::T20),
            "T50" | "50" => Some(Self::T50),
            "T200" | "200" => Some(Self::T200),
            _ => None,
        }
    }
}

/// Bar-over-bar directional trajectory of a `ProxyBB` horizon score (`AT18`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum BBDirection {
    Rising,
    Falling,
    Flat,
    #[default]
    Unknown,
}

impl BBDirection {
    #[inline]
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Rising => "RISING",
            Self::Falling => "FALLING",
            Self::Flat => "FLAT",
            Self::Unknown => "UNKNOWN",
        }
    }

    #[inline]
    #[must_use]
    pub const fn arrow(self) -> &'static str {
        match self {
            Self::Rising => "↑",
            Self::Falling => "↓",
            Self::Flat => "→",
            Self::Unknown => "·",
        }
    }
}

/// Equilibrium regime around `50.0` (`Positive > 50`, `Negative < 50`, `Neutral == 50`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum BBRegime {
    Positive,
    Negative,
    Neutral,
    #[default]
    Unknown,
}

impl BBRegime {
    #[inline]
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Positive => "POSITIVE",
            Self::Negative => "NEGATIVE",
            Self::Neutral => "NEUTRAL",
            Self::Unknown => "UNKNOWN",
        }
    }
}

/// Single-bar single-horizon evaluation of `ProxyBB` (`0` heap allocations).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct ProxyBBHorizonPoint {
    pub horizon: BBHorizon,
    /// Rolling `ProxyBB` score in `[0.0, 100.0]`, or `None` during warmup (`AT08`), zero liquidity (`AT05`), or invalid bar data.
    pub bb_value: Option<f64>,
    /// Normalized order-imbalance proxy in `[-1.0, +1.0]`, or `None` when `bb_value` is `None`.
    pub oib_raw: Option<f64>,
    pub raw_numerator: f64,
    pub raw_denominator: f64,
    pub is_warmup: bool,
    pub is_zero_activity: bool,
    pub is_invalid: bool,
    pub direction: BBDirection,
    pub regime: BBRegime,
    pub regime_run_length: u32,
}

/// Complete 6-horizon `ProxyBB` evaluation on one bar `t`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ProxyBBBarPoint {
    pub bar_index: usize,
    pub timestamp: i64,
    pub daily_pressure: f64,
    pub daily_buy_value: f64,
    pub daily_sell_value: f64,
    pub daily_trading_value: f64,
    pub is_bar_valid: bool,
    pub horizons: [ProxyBBHorizonPoint; 6],
}

impl ProxyBBBarPoint {
    #[inline]
    #[must_use]
    pub const fn horizon(&self, h: BBHorizon) -> ProxyBBHorizonPoint {
        self.horizons[h.index()]
    }
}

/// Decomposed single-bar `OHLCV_PROXY` values (`buy_value`, `sell_value`, `trading_value`, `pressure`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DecomposedBarFlow {
    pub buy_value: f64,
    pub sell_value: f64,
    pub trading_value: f64,
    pub signed_pressure: f64,
    pub pressure: f64,
    pub is_valid: bool,
}

/// Decomposes a single [`Candle`] into active `buy_value` and `sell_value` under `OHLCV_PROXY`
/// (`buy + sell == trading_value`, `buy - sell == pressure * trading_value`, `AT15`).
#[inline]
#[must_use]
pub fn decompose_bar_ohlcv_proxy(bar: &Candle, prev_close: Option<f64>) -> DecomposedBarFlow {
    let valid_ohlcv = bar.open.is_finite()
        && bar.high.is_finite()
        && bar.low.is_finite()
        && bar.close.is_finite()
        && bar.volume.is_finite()
        && bar.high >= bar.low
        && bar.volume >= 0.0;
    if !valid_ohlcv {
        return DecomposedBarFlow {
            buy_value: 0.0,
            sell_value: 0.0,
            trading_value: 0.0,
            signed_pressure: 0.0,
            pressure: 0.0,
            is_valid: false,
        };
    }

    let (true_high, true_low) = match prev_close.filter(|p| p.is_finite()) {
        Some(pc) => (bar.high.max(pc), bar.low.min(pc)),
        None => (bar.high, bar.low),
    };
    let tr_span = true_high - true_low;
    let scale_eps = 1.0e-12 * (true_high.abs() + true_low.abs()).max(1.0e-30);
    let pressure = if tr_span <= scale_eps {
        0.0
    } else {
        ((2.0 * bar.close - true_high - true_low) / tr_span).clamp(-1.0, 1.0)
    };

    let tp = ((bar.high + bar.low + bar.close) / 3.0).max(0.0);
    let trading_value = if bar.volume > 0.0 && tp > 0.0 {
        let v = tp * bar.volume;
        if v.is_finite() { v } else { 0.0 }
    } else {
        0.0
    };
    if !(tp * bar.volume).is_finite() && bar.volume > 0.0 {
        return DecomposedBarFlow {
            buy_value: 0.0,
            sell_value: 0.0,
            trading_value: 0.0,
            signed_pressure: 0.0,
            pressure: 0.0,
            is_valid: false,
        };
    }

    let buy_value = 0.5 * (1.0 + pressure) * trading_value;
    let sell_value = 0.5 * (1.0 - pressure) * trading_value;
    let signed_pressure = pressure * trading_value;

    DecomposedBarFlow {
        buy_value,
        sell_value,
        trading_value,
        signed_pressure,
        pressure,
        is_valid: true,
    }
}

/// Reference guides for QMV normalized Money-Flow Cycle Proxy (`[20, 30, 50, 70, 80]`).
pub const PROXY_BB_QMV_REFERENCE_LEVELS: [ReferenceLevel; 5] = [
    ReferenceLevel {
        value: 20.0,
        label: "20",
    },
    ReferenceLevel {
        value: 30.0,
        label: "30",
    },
    ReferenceLevel {
        value: 50.0,
        label: "50",
    },
    ReferenceLevel {
        value: 70.0,
        label: "70",
    },
    ReferenceLevel {
        value: 80.0,
        label: "80",
    },
];

/// Complete multi-horizon `ProxyBB` output cached in [`super::IndicatorCache`] and consumed by UI / Scanner.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProxyBBSeriesOutput {
    pub points: Vec<ProxyBBBarPoint>,
    pub t05_values: Vec<Option<f64>>,
    pub t20_values: Vec<Option<f64>>,
    pub t50_values: Vec<Option<f64>>,
    /// Strictly causal 50-bar min-max normalized (`Z-50`) `[0.0, 100.0]` scores per horizon (`OHLCV Proxy`),
    /// mapping local cycle troughs/peaks into QMV's `20–30` (Duy trì) and `70–80` (Bão hòa) zones.
    pub z50_horizons: Vec<[Option<f64>; 6]>,
    /// Live `Recalibrated BB v3` series (`recal_dspi_v3`, `recal_bb20_v3`, `recal_hybrid_pullback_v3`)
    /// matching Tier-1 Audit Section `6.2`.
    pub recal_v3: Vec<RecalibratedBbV3Point>,
    /// `AT05`-gated `recal_bb05_v3` (`None` on warmup `t < 4` or zero-activity windows) feeding `ProxyBB(T05)` pane.
    pub recal_bb05_values: Vec<Option<f64>>,
    /// `AT05`-gated `recal_bb20_v3` (`None` on warmup `t < 19` or zero-activity windows) feeding `ProxyBB(T20)` pane & `KT01`.
    pub recal_bb20_values: Vec<Option<f64>>,
    /// `AT05`-gated `recal_bb50_v3` (`None` on warmup `t < 49` or zero-activity windows) feeding `ProxyBB(T50)` pane.
    pub recal_bb50_values: Vec<Option<f64>>,
}

impl ProxyBBSeriesOutput {
    #[inline]
    #[must_use]
    pub fn z50_at(&self, bar_index: usize, horizon: BBHorizon) -> Option<f64> {
        self.z50_horizons
            .get(bar_index)
            .and_then(|arr| arr[horizon.index()])
    }

    #[inline]
    #[must_use]
    pub fn recal_v3_at(&self, bar_index: usize) -> Option<&RecalibratedBbV3Point> {
        self.recal_v3.get(bar_index)
    }

    #[inline]
    #[must_use]
    pub fn recal_bb20_at(&self, bar_index: usize) -> Option<f64> {
        self.recal_bb20_values.get(bar_index).copied().flatten()
    }

    #[inline]
    #[must_use]
    pub fn recal_dspi_at(&self, bar_index: usize) -> Option<f64> {
        let h20 = self.points.get(bar_index)?.horizon(BBHorizon::T20);
        if h20.is_invalid || h20.is_zero_activity {
            return None;
        }
        self.recal_v3.get(bar_index).map(|p| p.recal_dspi_v3)
    }

    #[inline]
    #[must_use]
    pub fn recal_hybrid_pullback_at(&self, bar_index: usize) -> bool {
        self.recal_v3
            .get(bar_index)
            .is_some_and(|p| p.recal_hybrid_pullback_v3)
    }
}

/// Computes all `6` horizons (`T03, T05, T10, T20, T50, T200`) across `candles` in $O(N)$ linear time
/// with `zero_val_run` + periodic exact resummation so `AT05` zero-liquidity windows never suffer
/// floating-point cancellation drift even across `100,000+` bars.
#[must_use]
pub fn compute_proxy_bb_series(candles: &[Candle]) -> ProxyBBSeriesOutput {
    let n = candles.len();
    if n == 0 {
        return ProxyBBSeriesOutput::default();
    }

    let mut decomposed = Vec::with_capacity(n);
    let mut prev_valid_close: Option<f64> = None;
    for c in candles {
        let dec = decompose_bar_ohlcv_proxy(c, prev_valid_close);
        if dec.is_valid {
            prev_valid_close = Some(c.close);
        } else {
            prev_valid_close = None;
        }
        decomposed.push(dec);
    }

    #[derive(Clone, Copy, Default)]
    struct HorizonRollingState {
        sp_sum: f64,
        val_sum: f64,
        zero_val_run: usize,
        invalid_count: usize,
        prev_score: Option<f64>,
        prev_regime: BBRegime,
        run_len: u32,
    }

    let mut states = [HorizonRollingState::default(); 6];
    let mut points = Vec::with_capacity(n);
    let mut t05_values = Vec::with_capacity(n);
    let mut t20_values = Vec::with_capacity(n);
    let mut t50_values = Vec::with_capacity(n);

    for t in 0..n {
        let dec = decomposed[t];
        let mut h_pts = [ProxyBBHorizonPoint::default(); 6];

        for h in BBHorizon::ALL {
            let hi = h.index();
            let lookback = h.lookback_bars();
            let st = &mut states[hi];

            if dec.is_valid {
                st.sp_sum += dec.signed_pressure;
                st.val_sum += dec.trading_value;
                if dec.trading_value <= 0.0 {
                    st.zero_val_run = st.zero_val_run.saturating_add(1);
                } else {
                    st.zero_val_run = 0;
                }
            } else {
                st.invalid_count += 1;
                st.zero_val_run = 0;
            }

            if t >= lookback {
                let old = decomposed[t - lookback];
                if old.is_valid {
                    st.sp_sum -= old.signed_pressure;
                    st.val_sum -= old.trading_value;
                } else {
                    st.invalid_count = st.invalid_count.saturating_sub(1);
                }
            }

            if t + 1 < lookback {
                h_pts[hi] = ProxyBBHorizonPoint {
                    horizon: h,
                    bb_value: None,
                    oib_raw: None,
                    raw_numerator: 0.0,
                    raw_denominator: 0.0,
                    is_warmup: true,
                    is_zero_activity: false,
                    is_invalid: false,
                    direction: BBDirection::Unknown,
                    regime: BBRegime::Unknown,
                    regime_run_length: 0,
                };
                continue;
            }

            if st.invalid_count > 0 {
                st.prev_score = None;
                st.prev_regime = BBRegime::Unknown;
                st.run_len = 0;
                h_pts[hi] = ProxyBBHorizonPoint {
                    horizon: h,
                    bb_value: None,
                    oib_raw: None,
                    raw_numerator: 0.0,
                    raw_denominator: 0.0,
                    is_warmup: false,
                    is_zero_activity: false,
                    is_invalid: true,
                    direction: BBDirection::Unknown,
                    regime: BBRegime::Unknown,
                    regime_run_length: 0,
                };
                continue;
            }

            // Periodic exact resummation prevents drift on 100k+ bars (`H <= 200`, amortized < 1 op/bar).
            if st.zero_val_run >= lookback {
                st.sp_sum = 0.0;
                st.val_sum = 0.0;
            } else if t.is_multiple_of(256) || st.val_sum < 0.0 {
                let win = &decomposed[t + 1 - lookback..=t];
                st.sp_sum = win.iter().map(|d| d.signed_pressure).sum();
                st.val_sum = win.iter().map(|d| d.trading_value).sum();
            }

            // AT05: Zero activity yields `bb_value = None` (never silently 50.0!).
            if st.val_sum <= 0.0 {
                st.prev_score = None;
                st.prev_regime = BBRegime::Neutral;
                st.run_len = 0;
                h_pts[hi] = ProxyBBHorizonPoint {
                    horizon: h,
                    bb_value: None,
                    oib_raw: None,
                    raw_numerator: st.sp_sum,
                    raw_denominator: 0.0,
                    is_warmup: false,
                    is_zero_activity: true,
                    is_invalid: false,
                    direction: BBDirection::Unknown,
                    regime: BBRegime::Neutral,
                    regime_run_length: 0,
                };
                continue;
            }

            let oib_raw = (st.sp_sum / st.val_sum).clamp(-1.0, 1.0);
            let bb_val = (50.0 * (1.0 + oib_raw)).clamp(0.0, 100.0);

            let direction = match st.prev_score {
                None => BBDirection::Unknown,
                Some(prev) if bb_val > prev + 1.0e-7 => BBDirection::Rising,
                Some(prev) if bb_val < prev - 1.0e-7 => BBDirection::Falling,
                Some(_) => BBDirection::Flat,
            };
            let regime = if bb_val > 50.0 + 1.0e-7 {
                BBRegime::Positive
            } else if bb_val < 50.0 - 1.0e-7 {
                BBRegime::Negative
            } else {
                BBRegime::Neutral
            };
            let run_len = if regime == st.prev_regime {
                st.run_len.saturating_add(1)
            } else {
                1
            };

            st.prev_score = Some(bb_val);
            st.prev_regime = regime;
            st.run_len = run_len;

            h_pts[hi] = ProxyBBHorizonPoint {
                horizon: h,
                bb_value: Some(bb_val),
                oib_raw: Some(oib_raw),
                raw_numerator: st.sp_sum,
                raw_denominator: st.val_sum,
                is_warmup: false,
                is_zero_activity: false,
                is_invalid: false,
                direction,
                regime,
                regime_run_length: run_len,
            };
        }

        t05_values.push(h_pts[BBHorizon::T05.index()].bb_value);
        t20_values.push(h_pts[BBHorizon::T20.index()].bb_value);
        t50_values.push(h_pts[BBHorizon::T50.index()].bb_value);
        points.push(ProxyBBBarPoint {
            bar_index: t,
            timestamp: candles[t].timestamp,
            daily_pressure: dec.pressure,
            daily_buy_value: dec.buy_value,
            daily_sell_value: dec.sell_value,
            daily_trading_value: dec.trading_value,
            is_bar_valid: dec.is_valid,
            horizons: h_pts,
        });
    }

    let recal_v3 = compute_recalibrated_bb_v3(candles, None).points;
    let mut recal_h_series: [Vec<Option<f64>>; 6] = std::array::from_fn(|_| Vec::with_capacity(n));
    for h in BBHorizon::ALL {
        let hi = h.index();
        let lookback = h.lookback_bars();
        let mut f_sum = 0.0_f64;
        let mut vw_sum = 0.0_f64;
        for (t, pt) in points.iter().enumerate() {
            if let Some(r3) = recal_v3.get(t) {
                f_sum += r3.asymmetric_flow;
                vw_sum += r3.continuous_turnover * r3.liquidity_weight;
            }
            if t >= lookback
                && let Some(old_r3) = recal_v3.get(t - lookback)
            {
                f_sum -= old_r3.asymmetric_flow;
                vw_sum = (vw_sum - old_r3.continuous_turnover * old_r3.liquidity_weight).max(0.0);
            }
            let hp = pt.horizons[hi];
            if hp.is_warmup || hp.is_invalid || hp.is_zero_activity || vw_sum <= 1.0e-9 {
                recal_h_series[hi].push(None);
            } else {
                let bb_k = (50.0 * (1.0 + f_sum / (vw_sum + 1.0e-9))).clamp(0.0, 100.0);
                recal_h_series[hi].push(Some(bb_k));
            }
        }
    }

    let mut z50_horizons = Vec::with_capacity(n);
    const Z50_WINDOW: usize = 50;
    const Z50_MIN_VALID: usize = 15;
    for t in 0..n {
        let win_start = (t + 1).saturating_sub(Z50_WINDOW);
        let mut row = [None; 6];
        for h in BBHorizon::ALL {
            let hi = h.index();
            let Some(curr) = recal_h_series[hi][t] else {
                continue;
            };
            let mut lo = f64::INFINITY;
            let mut hi_v = f64::NEG_INFINITY;
            let mut cnt = 0usize;
            for v_opt in &recal_h_series[hi][win_start..=t] {
                if let Some(v) = v_opt.filter(|x| x.is_finite()) {
                    lo = lo.min(v);
                    hi_v = hi_v.max(v);
                    cnt += 1;
                }
            }
            if cnt >= Z50_MIN_VALID && hi_v >= lo {
                let span = hi_v - lo;
                let z = if span <= 1.0e-9 {
                    curr.clamp(0.0, 100.0)
                } else {
                    (100.0 * (curr - lo) / span).clamp(0.0, 100.0)
                };
                row[hi] = Some(z);
            }
        }
        z50_horizons.push(row);
    }

    let recal_bb05_values = recal_h_series[BBHorizon::T05.index()].clone();
    let recal_bb20_values = recal_h_series[BBHorizon::T20.index()].clone();
    let recal_bb50_values = recal_h_series[BBHorizon::T50.index()].clone();

    ProxyBBSeriesOutput {
        points,
        t05_values,
        t20_values,
        t50_values,
        z50_horizons,
        recal_v3,
        recal_bb05_values,
        recal_bb20_values,
        recal_bb50_values,
    }
}

// ─── QMV Blackbox Proxy v2 (`QMV_BLACKBOX_PROXY` — Milestone M2) ─────────────

/// Four-phase QMV Money-Flow status (`TMC` vs `TMA20` vs `TMA50`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QmvBbStatus {
    /// `TMC >= TMA20` while `TMA20 <= TMA50`: Dòng tiền duy trì gom hàng ở đáy/tái tích lũy.
    TienDuyTri,
    /// `TMC > TMA20 > TMA50`: Dòng tiền khỏe xác nhận đẩy giá.
    TienKhoe,
    /// `TMC <= TMA20` while `TMA20 >= TMA50`: Dòng tiền bão hòa / suy yếu trên vùng đỉnh.
    TienBaoHoa,
    /// `TMC < TMA20 < TMA50`: Dòng tiền yếu / thoát hàng.
    #[default]
    TienYeu,
}

impl QmvBbStatus {
    #[inline]
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::TienKhoe => "TienKhoe",
            Self::TienDuyTri => "TienDuyTri",
            Self::TienBaoHoa => "TienBaoHoa",
            Self::TienYeu => "TienYeu",
        }
    }

    #[inline]
    #[must_use]
    pub const fn label_vi(self) -> &'static str {
        match self {
            Self::TienDuyTri => "Tiền Duy Trì",
            Self::TienKhoe => "Tiền Khỏe",
            Self::TienBaoHoa => "Tiền Bão Hòa",
            Self::TienYeu => "Tiền Yếu",
        }
    }
}

/// Momentum modifier attached to QMV `0..=5★` stock rating.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QmvStarMomentum {
    TotHon,
    #[default]
    OnDinh,
    KemHon,
}

impl QmvStarMomentum {
    #[inline]
    #[must_use]
    pub const fn label_vi(self) -> &'static str {
        match self {
            Self::TotHon => "Tốt hơn",
            Self::OnDinh => "Ổn định",
            Self::KemHon => "Kém hơn",
        }
    }
}

/// QMV Bullish Action Signals (`Tín hiệu Mua 1..4`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QmvBullSignal {
    Signal1EarlyBottomTurn,
    Signal2TPlusConfirm,
    Signal3SwingMarkup,
    Signal4FullConfluence,
}

/// QMV Bearish Action Signals (`Tín hiệu Bán 1..3` — QMV strictly has NO Bearish Signal 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QmvBearSignal {
    Bear1SaturationWarning,
    Bear2SupportBreak,
    Bear3FullDistributionExit,
}

/// Single-bar evaluation of `QMV_BLACKBOX_PROXY` v2 (`TMC/TMA20/TMA50`, `DSPI`, `MPICP`, `Z50_Safe`, `0–5★`).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QmvBlackboxBarV2 {
    pub bar_index: usize,
    pub timestamp: i64,
    pub tmc: f64,
    pub tma20: f64,
    pub tma50: f64,
    pub bb_status: QmvBbStatus,
    /// Asymmetric spread `SP = TM_norm - TS_norm` in `[-100.0, +100.0]`.
    pub sp_spread: f64,
    /// Demand-Supply Pressure Index `DSPI` in `[-1.0, +1.0]`.
    pub dspi: f64,
    /// Medium-term Institutional Participation `MPICP` in `[0.0, 100.0]`.
    pub mpicp: f64,
    /// Damped 50-bar normalized `T+` cycle (`[0.0, 100.0]`) immune to Dead-Amplitude & High-Anchor traps.
    pub z50_safe_t05: f64,
    /// Damped 50-bar normalized `Swing` cycle (`[0.0, 100.0]`).
    pub z50_safe_t20: f64,
    /// `true` iff `Z50_Safe` genuinely turns upward out of `[15..38]` with active volume/amplitude (`Uốn lên T+`).
    pub uon_len_t_plus: bool,
    pub stars: u8,
    pub star_momentum: QmvStarMomentum,
    pub bull_signal: Option<QmvBullSignal>,
    pub bear_signal: Option<QmvBearSignal>,
    #[serde(default, skip_serializing)]
    pub has_co_scaled_qmv_real_tma: bool,
    #[serde(default, skip_serializing)]
    pub has_qmv_real_mpicp: bool,
}

/// Complete causal `QMV_BLACKBOX_PROXY` v2 series output (`O(N)`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QmvBlackboxSeriesV2 {
    pub demand_asymmetry: f64,
    pub bars: Vec<QmvBlackboxBarV2>,
}

/// Computes damped 50-bar min-max normalization (`Z50_Safe`) solving both:
/// 1. **Dead-Amplitude Trap (`TEST-QMV-Z50-DEAD-SPAN`):** When 50-bar raw range `hi - lo` or price
///    amplitude is dead (`raw_span < min_effective_span` or `price_rel_range < 0.03`), blends toward
///    equilibrium `50.0` using `effective_span = raw_span.max(min_effective_span)` so tiny `[0.001..0.003]`
///    ticks NEVER blow up to `Z50 = 100.0`!
/// 2. **High-Anchor Trap:** Caps outlier single-bar spikes using mean + `2.2 * std` upper/lower anchors
///    so one historical climax bar 45 sessions ago cannot pin genuine recoveries near `0`.
#[must_use]
pub fn compute_damped_z50_series(
    raw_values: &[Option<f64>],
    candles: &[Candle],
    min_effective_span: f64,
) -> Vec<f64> {
    let n = raw_values.len().min(candles.len());
    let mut out = Vec::with_capacity(n);
    const WIN: usize = 50;
    let span_floor = min_effective_span.max(12.0);

    for t in 0..n {
        let Some(curr) = raw_values[t].filter(|v| v.is_finite()) else {
            out.push(50.0);
            continue;
        };
        let w_start = (t + 1).saturating_sub(WIN);
        let mut sum = 0.0_f64;
        let mut sq_sum = 0.0_f64;
        let mut cnt = 0_usize;
        let mut min_v = f64::INFINITY;
        let mut max_v = f64::NEG_INFINITY;
        let mut p_lo = f64::INFINITY;
        let mut p_hi = f64::NEG_INFINITY;

        for k in w_start..=t {
            if let Some(v) = raw_values[k].filter(|x| x.is_finite()) {
                sum += v;
                sq_sum += v * v;
                cnt += 1;
                min_v = min_v.min(v);
                max_v = max_v.max(v);
            }
            let c = &candles[k];
            if c.low.is_finite() && c.high.is_finite() {
                p_lo = p_lo.min(c.low);
                p_hi = p_hi.max(c.high);
            }
        }

        if cnt < 5 || !min_v.is_finite() || !max_v.is_finite() {
            out.push(50.0);
            continue;
        }

        let mean = sum / (cnt as f64);
        let var = (sq_sum / (cnt as f64) - mean * mean).max(0.0);
        let std_dev = var.sqrt();

        // High-Anchor / Low-Anchor Winsorized bounds prevent a single 1-day anomaly from distorting 50 bars
        let anchored_hi = if std_dev > 1.0e-6 {
            max_v.min(mean + 2.25 * std_dev).max(mean + 0.5 * std_dev)
        } else {
            max_v
        };
        let anchored_lo = if std_dev > 1.0e-6 {
            min_v.max(mean - 2.25 * std_dev).min(mean - 0.5 * std_dev)
        } else {
            min_v
        };

        let raw_span = (anchored_hi - anchored_lo).max(0.0);
        let eff_span = raw_span.max(span_floor);
        let mid = 0.5 * (anchored_hi + anchored_lo);
        let z_damped = (50.0 + 100.0 * (curr - mid) / eff_span).clamp(0.0, 100.0);

        // Additional price-deadness attenuation when 50-bar price range is `< 3.0%` of midpoint price
        let p_mid = (0.5 * (p_hi + p_lo)).max(1.0e-9);
        let price_rel_span = if p_hi >= p_lo && p_lo.is_finite() {
            (p_hi - p_lo) / p_mid
        } else {
            0.0
        };
        let activity_weight =
            (price_rel_span / 0.035).clamp(0.0, 1.0) * (raw_span / span_floor).clamp(0.0, 1.0);
        let z_safe = 50.0 + activity_weight * (z_damped - 50.0);
        out.push(z_safe.clamp(0.0, 100.0));
    }

    out
}

/// Evaluates `QMV_BLACKBOX_PROXY` v2 causally in $O(N)$ linear time.
#[must_use]
pub fn compute_qmv_blackbox_v2(candles: &[Candle], demand_asymmetry: f64) -> QmvBlackboxSeriesV2 {
    let n = candles.len();
    let alpha_cfg = if demand_asymmetry.is_finite() {
        demand_asymmetry.clamp(0.85, 1.60)
    } else {
        1.15
    };
    if n == 0 {
        return QmvBlackboxSeriesV2 {
            demand_asymmetry: alpha_cfg,
            bars: Vec::new(),
        };
    }

    let base_v1 = compute_proxy_bb_series(candles);
    let mut recal_t05_values = Vec::with_capacity(n);
    {
        let mut f_sum5 = 0.0_f64;
        let mut vw_sum5 = 0.0_f64;
        for (t, pt) in base_v1.points.iter().enumerate() {
            if let Some(r3) = base_v1.recal_v3.get(t) {
                f_sum5 += r3.asymmetric_flow;
                vw_sum5 += r3.continuous_turnover * r3.liquidity_weight;
            }
            if t >= 5
                && let Some(old_r3) = base_v1.recal_v3.get(t - 5)
            {
                f_sum5 -= old_r3.asymmetric_flow;
                vw_sum5 = (vw_sum5 - old_r3.continuous_turnover * old_r3.liquidity_weight).max(0.0);
            }
            let h05 = pt.horizons[BBHorizon::T05.index()];
            if h05.is_warmup || h05.is_invalid || h05.is_zero_activity || vw_sum5 <= 1.0e-9 {
                recal_t05_values.push(None);
            } else {
                recal_t05_values.push(Some(
                    (50.0 * (1.0 + f_sum5 / (vw_sum5 + 1.0e-9))).clamp(0.0, 100.0),
                ));
            }
        }
    }
    let z50_safe_t05 = compute_damped_z50_series(&recal_t05_values, candles, 14.0);
    let z50_safe_t20 = compute_damped_z50_series(&base_v1.recal_bb20_values, candles, 12.0);

    // Upgrade `QMV_BLACKBOX_PROXY` Rust engine to `Recalibrated BB v3` (`CLV*`, rolling 20-bar median omega,
    // `gamma_sell = 1.15` + dead-amplitude damping), matching `qmvPaUnifiedIndicators.ts` 1-to-1.
    let alpha_scale = alpha_cfg / 1.15;
    let mut tmc = vec![0.0_f64; n];
    let mut tma20 = vec![0.0_f64; n];
    let mut tma50 = vec![0.0_f64; n];
    let mut dspi_arr = vec![0.0_f64; n];
    let mut tmc_sum20 = 0.0_f64;
    let mut tmc_sum50 = 0.0_f64;

    for t in 0..n {
        if t > 0
            && let Some(r3) = base_v1.recal_v3.get(t)
        {
            let vwt = r3.continuous_turnover * r3.liquidity_weight;
            let flow_adj = if r3.asymmetric_flow >= 0.0 {
                r3.asymmetric_flow * alpha_scale
            } else {
                r3.asymmetric_flow
            };
            let norm_step = if vwt > 1.0e-9 {
                (flow_adj / vwt) * r3.liquidity_weight * 10.0
            } else {
                0.0
            };
            tmc[t] = tmc[t - 1] + norm_step;
        }

        tmc_sum20 += tmc[t];
        tmc_sum50 += tmc[t];
        if t >= 20 {
            tmc_sum20 -= tmc[t - 20];
        }
        if t >= 50 {
            tmc_sum50 -= tmc[t - 50];
        }
        tma20[t] = tmc_sum20 / ((t + 1).min(20) as f64);
        tma50[t] = tmc_sum50 / ((t + 1).min(50) as f64);

        let w_start = (t + 1).saturating_sub(50);
        let mut p_lo = f64::INFINITY;
        let mut p_hi = f64::NEG_INFINITY;
        for c_bar in &candles[w_start..=t] {
            if c_bar.low.is_finite() {
                p_lo = p_lo.min(c_bar.low);
            }
            if c_bar.high.is_finite() {
                p_hi = p_hi.max(c_bar.high);
            }
        }
        let p_mid = (0.5 * (p_hi + p_lo)).max(1.0e-9);
        let act_weight = if p_hi >= p_lo && p_lo.is_finite() {
            (((p_hi - p_lo) / p_mid) / 0.035).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let raw_dspi_v3 = base_v1.recal_v3.get(t).map_or(0.0, |r3| r3.recal_dspi_v3);
        let scaled_dspi = if raw_dspi_v3 >= 0.0 {
            raw_dspi_v3 * alpha_scale
        } else {
            raw_dspi_v3
        };
        dspi_arr[t] = (act_weight * scaled_dspi).clamp(-1.0, 1.0);
    }

    let mut bars = Vec::with_capacity(n);
    for t in 0..n {
        let bb_status = if tmc[t] > tma20[t] && tma20[t] > tma50[t] {
            QmvBbStatus::TienKhoe
        } else if tmc[t] >= tma20[t] && tma20[t] <= tma50[t] {
            QmvBbStatus::TienDuyTri
        } else if tmc[t] <= tma20[t] && tma20[t] >= tma50[t] {
            QmvBbStatus::TienBaoHoa
        } else {
            QmvBbStatus::TienYeu
        };

        let dspi = dspi_arr[t];
        let sp_spread = (dspi * 100.0).clamp(-100.0, 100.0);
        let mpicp = (0.55 * z50_safe_t20[t] + 0.45 * (50.0 + 0.5 * sp_spread)).clamp(0.0, 100.0);

        let prev_z05 = t.checked_sub(1).map_or(50.0, |i| z50_safe_t05[i]);
        let prev2_z05 = t.checked_sub(2).map_or(50.0, |i| z50_safe_t05[i]);
        let uon_len_t_plus = t >= 20
            && prev_z05 <= 38.0
            && prev_z05 <= prev2_z05 + 0.5
            && z50_safe_t05[t] >= prev_z05 + 3.5
            && z50_safe_t05[t] < 65.0
            && dspi > -0.35;

        // 0..=5★ QMV rating + Momentum (`Tốt hơn / Ổn định / Kém hơn`)
        let mut raw_stars = 0_i32;
        if matches!(bb_status, QmvBbStatus::TienDuyTri | QmvBbStatus::TienKhoe) {
            raw_stars += 1;
        }
        if bb_status == QmvBbStatus::TienKhoe {
            raw_stars += 1;
        }
        if dspi > 0.05 {
            raw_stars += 1;
        }
        if mpicp >= 52.0 {
            raw_stars += 1;
        }
        if z50_safe_t20[t] >= 45.0 && z50_safe_t05[t] <= 82.0 {
            raw_stars += 1;
        }
        let stars = raw_stars.clamp(0, 5) as u8;

        let prev_dspi = t.checked_sub(3).map_or(dspi, |i| dspi_arr[i]);
        let star_momentum = if dspi >= prev_dspi + 0.06 && z50_safe_t05[t] >= prev_z05 {
            QmvStarMomentum::TotHon
        } else if dspi <= prev_dspi - 0.06 && z50_safe_t05[t] <= prev_z05 {
            QmvStarMomentum::KemHon
        } else {
            QmvStarMomentum::OnDinh
        };

        let bull_signal = if stars >= 5 && uon_len_t_plus {
            Some(QmvBullSignal::Signal4FullConfluence)
        } else if bb_status == QmvBbStatus::TienKhoe
            && t >= 1
            && tmc[t - 1] <= tma20[t - 1]
            && dspi > 0.10
        {
            Some(QmvBullSignal::Signal3SwingMarkup)
        } else if uon_len_t_plus
            && matches!(bb_status, QmvBbStatus::TienDuyTri | QmvBbStatus::TienKhoe)
        {
            Some(QmvBullSignal::Signal2TPlusConfirm)
        } else if uon_len_t_plus {
            Some(QmvBullSignal::Signal1EarlyBottomTurn)
        } else {
            None
        };

        let bear_signal = if bb_status == QmvBbStatus::TienYeu
            && t >= 1
            && tmc[t - 1] >= tma50[t - 1]
            && dspi < -0.15
        {
            Some(QmvBearSignal::Bear3FullDistributionExit)
        } else if bb_status == QmvBbStatus::TienBaoHoa
            && t >= 1
            && tmc[t - 1] > tma20[t - 1]
            && dspi < 0.0
        {
            Some(QmvBearSignal::Bear2SupportBreak)
        } else if prev_z05 >= 78.0 && z50_safe_t05[t] <= prev_z05 - 4.0 {
            Some(QmvBearSignal::Bear1SaturationWarning)
        } else {
            None
        };

        bars.push(QmvBlackboxBarV2 {
            bar_index: t,
            timestamp: candles[t].timestamp,
            tmc: tmc[t],
            tma20: tma20[t],
            tma50: tma50[t],
            bb_status,
            sp_spread,
            dspi,
            mpicp,
            z50_safe_t05: z50_safe_t05[t],
            z50_safe_t20: z50_safe_t20[t],
            uon_len_t_plus,
            stars,
            star_momentum,
            bull_signal,
            bear_signal,
            has_co_scaled_qmv_real_tma: false,
            has_qmv_real_mpicp: false,
        });
    }

    QmvBlackboxSeriesV2 {
        demand_asymmetry: alpha_cfg,
        bars,
    }
}

/// Empirical reliability tier of `QMV_BLACKBOX_PROXY` vs authentic Yumeko `QMV Blackbox` (`v3.2.1` Audit).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QmvProxyReliabilityTier {
    /// Retail/Tech, Brokerage, Real Estate, Steel, Utilities (`r_cal = 0.68..0.97`, `80–100%` star match).
    HighCalibrated,
    #[default]
    StandardCalibrated,
    /// `UPCOM` daily `VWAP` reference pricing distorts `Close vs Open/PrevClose` active flow (`r = -0.65..-0.26`).
    DistortedUpcomVwap,
    /// `VN30` index-regulating pillar banks/conglomerates suffer `14:45 ATC` thin-lot markdowns.
    DistortedAtcPillar,
}

impl QmvProxyReliabilityTier {
    #[inline]
    #[must_use]
    pub const fn requires_haircut_without_yumeko(self) -> bool {
        matches!(self, Self::DistortedUpcomVwap | Self::DistortedAtcPillar)
    }

    #[inline]
    #[must_use]
    pub const fn provenance_code_when_proxy(self) -> &'static str {
        if self.requires_haircut_without_yumeko() {
            "local_proxy_haircut_50pct"
        } else {
            "local_proxy"
        }
    }

    #[inline]
    #[must_use]
    pub const fn warning_vi(self) -> Option<&'static str> {
        match self {
            Self::DistortedUpcomVwap => Some(
                "Cảnh báo Proxy UPCOM (Giảm tín nhiệm 50%): Sàn UPCOM tính giá tham chiếu theo bình quân gia quyền (VWAP) làm nhiễu dòng tiền OHLCV — bắt buộc đối chiếu Hộp Đen QMV Thật từ Yumeko!",
            ),
            Self::DistortedAtcPillar => Some(
                "Cảnh báo Proxy Trụ/Ngân hàng (Giảm tín nhiệm 50%): Nhóm trụ điều tiết chỉ số hay bị đè giá ATC phút 14:45 làm trễ sao Proxy — cần bật Yumeko để đọc QMV Thật!",
            ),
            Self::HighCalibrated | Self::StandardCalibrated => None,
        }
    }
}

/// Resolves the empirically calibrated sector `demand_asymmetry (α)` and [`QmvProxyReliabilityTier`]
/// from `symbol_opt` and `venue_limit_pct` (`16_SUMI_EMPIRICAL_TRUST_AND_REGIME_REPORT.md` §1.2 & §5.1).
#[must_use]
pub fn calibrated_proxy_alpha_for_symbol(
    symbol_opt: Option<&str>,
    venue_limit_pct: f64,
) -> (f64, QmvProxyReliabilityTier) {
    use crate::scanner::{QmvSector, lookup_qmv_profile};

    let raw = symbol_opt.unwrap_or("").trim().to_ascii_uppercase();
    let is_upcom_prefix = raw.starts_with("UPCOM:");
    let sym = raw.split(':').next_back().unwrap_or(&raw);

    let known_upcom = matches!(
        sym,
        "ACV" | "MCH" | "HNG" | "VEA" | "BSR" | "QNS" | "VGI" | "OIL" | "FOX" | "MSR" | "VGT"
    );
    if is_upcom_prefix || venue_limit_pct >= 0.14 || known_upcom {
        return (1.05, QmvProxyReliabilityTier::DistortedUpcomVwap);
    }

    let is_atc_index_pillar = matches!(
        sym,
        "BID"
            | "VCB"
            | "CTG"
            | "MBB"
            | "MSB"
            | "VPB"
            | "TCB"
            | "ACB"
            | "STB"
            | "HDB"
            | "VIB"
            | "TPB"
            | "LPB"
            | "SHB"
            | "MSN"
            | "VIC"
            | "VHM"
            | "VRE"
            | "SAB"
            | "BVH"
    );
    if is_atc_index_pillar {
        return (1.15, QmvProxyReliabilityTier::DistortedAtcPillar);
    }

    if let Some(prof) = (!sym.is_empty()).then(|| lookup_qmv_profile(sym)).flatten() {
        return match prof.sector {
            QmvSector::Banking => (1.15, QmvProxyReliabilityTier::DistortedAtcPillar),
            QmvSector::Brokerage | QmvSector::UtilitiesDefensive => {
                (1.30, QmvProxyReliabilityTier::HighCalibrated)
            }
            QmvSector::Retail
            | QmvSector::TechnologyTelecom
            | QmvSector::ConstructionSteel
            | QmvSector::RealEstate => (1.08, QmvProxyReliabilityTier::HighCalibrated),
            QmvSector::IndustrialLogistics
            | QmvSector::OilGasChemicals
            | QmvSector::ConsumerFnb => (1.15, QmvProxyReliabilityTier::HighCalibrated),
            QmvSector::OtherCyclical | QmvSector::MarketIndex => {
                (1.15, QmvProxyReliabilityTier::StandardCalibrated)
            }
        };
    }

    (1.15, QmvProxyReliabilityTier::StandardCalibrated)
}

/// Evaluates `QMV_BLACKBOX_PROXY` v2 with sector-calibrated `α` and automatic `50%` confidence
/// haircut (`max 3★`, suppressing standalone proxy buy signals) on `UPCOM` and `ATC` index pillars
/// when authentic `Yumeko` `qmv_real` data is unavailable.
#[must_use]
pub fn compute_qmv_blackbox_v2_for_symbol(
    symbol_opt: Option<&str>,
    candles: &[Candle],
    venue_limit_pct: f64,
) -> (QmvBlackboxSeriesV2, QmvProxyReliabilityTier) {
    let (alpha, reliability) = calibrated_proxy_alpha_for_symbol(symbol_opt, venue_limit_pct);
    let mut series = compute_qmv_blackbox_v2(candles, alpha);
    if reliability.requires_haircut_without_yumeko() {
        for b in &mut series.bars {
            b.stars = ((f64::from(b.stars) * 0.5).ceil() as u8).min(3);
            if matches!(b.bull_signal, Some(QmvBullSignal::Signal4FullConfluence)) {
                b.bull_signal = Some(QmvBullSignal::Signal2TPlusConfirm);
            }
        }
    }
    (series, reliability)
}

/// Upgrades a `QmvBlackboxBarV2` point in-place using authentic `qmv_real` metrics read from
/// `YumekoReadOnlyBridge` (`tmc`, `tma20`, `tma50`, `dspi`, `mpicp`, `trading_score`), eliminating
/// `local_proxy` distortion whenever Yumeko's database is present.
#[allow(clippy::too_many_arguments)]
pub fn override_blackbox_bar_with_qmv_real(
    bar: &mut QmvBlackboxBarV2,
    tmc: Option<f64>,
    tma20: Option<f64>,
    tma50: Option<f64>,
    dspi: Option<f64>,
    mpicp_all: Option<f64>,
    trading_score: Option<f64>,
    money_in_today: bool,
    reversal_up_t_plus: bool,
) {
    let co_scaled = match (
        tmc.filter(|x| x.is_finite()),
        tma20.filter(|x| x.is_finite()),
        tma50.filter(|x| x.is_finite()),
    ) {
        (Some(v_tmc), Some(v_t20), Some(v_t50)) => Some((v_tmc, v_t20, v_t50)),
        _ => None,
    };
    if let Some((v_tmc, v_t20, v_t50)) = co_scaled {
        bar.has_co_scaled_qmv_real_tma = true;
        bar.tmc = v_tmc;
        bar.tma20 = v_t20;
        bar.tma50 = v_t50;
        bar.bb_status = if bar.tmc > bar.tma20 && bar.tma20 > bar.tma50 {
            QmvBbStatus::TienKhoe
        } else if bar.tmc >= bar.tma20 && bar.tma20 <= bar.tma50 {
            QmvBbStatus::TienDuyTri
        } else if bar.tmc <= bar.tma20 && bar.tma20 >= bar.tma50 {
            QmvBbStatus::TienBaoHoa
        } else {
            QmvBbStatus::TienYeu
        };
    } else {
        if let Some(v) = tmc.filter(|x| x.is_finite()) {
            bar.tmc = v;
        }
        if let Some(v) = tma20.filter(|x| x.is_finite()) {
            bar.tma20 = v;
        }
        if let Some(v) = tma50.filter(|x| x.is_finite()) {
            bar.tma50 = v;
        }
    }
    if let Some(d) = dspi.filter(|x| x.is_finite()) {
        // Yumeko DSPI can be in `[-100, 100]` or `[-1, 1]`; normalize cleanly
        let norm_d = if d.abs() > 1.5 { d / 100.0 } else { d }.clamp(-1.0, 1.0);
        bar.dspi = norm_d;
        bar.sp_spread = (norm_d * 100.0).clamp(-100.0, 100.0);
    }
    if let Some(m) = mpicp_all.filter(|x| x.is_finite()) {
        bar.mpicp = m.clamp(0.0, 100.0);
        bar.has_qmv_real_mpicp = true;
    }
    if reversal_up_t_plus {
        bar.uon_len_t_plus = true;
    }
    if let Some(sc) = trading_score.filter(|x| x.is_finite()) {
        // Yumeko `trading_score` is either `0..=5` stars or `0..=100` composite
        let stars = if sc <= 5.5 {
            sc.round().clamp(0.0, 5.0) as u8
        } else {
            ((sc / 20.0).round()).clamp(0.0, 5.0) as u8
        };
        bar.stars = stars;
    } else {
        let mut s = 0_u8;
        if matches!(
            bar.bb_status,
            QmvBbStatus::TienDuyTri | QmvBbStatus::TienKhoe
        ) {
            s += 1;
        }
        if bar.bb_status == QmvBbStatus::TienKhoe {
            s += 1;
        }
        if bar.dspi > 0.05 || money_in_today {
            s += 1;
        }
        if bar.mpicp >= 52.0 {
            s += 1;
        }
        if bar.z50_safe_t20 >= 45.0 {
            s += 1;
        }
        bar.stars = s.min(5);
    }
    if money_in_today && bar.dspi > 0.0 {
        bar.star_momentum = QmvStarMomentum::TotHon;
    }
}

/// Single-bar evaluation of `Recalibrated Impact-Damped Asymmetric Flow & Hybrid Pullback v3`
/// (`TIER3.RECAL_HYBRID_PULLBACK_V3` — Section 6.2 of `02_DORAEMON_AND_SUBSTITUTE_DATA_AUDIT.md`).
///
/// Provenance note: Derived strictly from daily `1D` `OHLCV` (plus optional real exchange turnover
/// when `|turnover - C*Vol| > 1e-3 * C*Vol`); never claim this represents intraday active tick Shark flow.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecalibratedBbV3Point {
    pub bar_index: usize,
    pub timestamp: i64,
    /// Continuous typical-price or real turnover $V_t$.
    pub continuous_turnover: f64,
    /// True-Range Body-Weighted CLV $\text{CLV}^\star_t \in [-1, +1]$.
    pub clv_star: f64,
    /// Thin-liquidity damping weight $\omega_t \in [0.35, 1.80]$.
    pub liquidity_weight: f64,
    /// Liquidity-damped asymmetric flow $F_t$ ($\gamma_{\text{sell}} = 1.15$).
    pub asymmetric_flow: f64,
    /// $\text{DSPI}^{(v3)}_t \in [-1.0, +1.0]$.
    pub recal_dspi_v3: f64,
    /// $\text{BB20}^{(v3)}_t \in [0.0, 100.0]$.
    pub recal_bb20_v3: f64,
    /// `TIER3.RECAL_HYBRID_PULLBACK_V3` causal entry signal (`EMA20 > EMA50` + flow + quiet pullback or controlled pocket pivot).
    pub recal_hybrid_pullback_v3: bool,
}

/// Complete causal series output for `compute_recalibrated_bb_v3`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecalibratedBbV3Series {
    pub methodology_version: String,
    pub points: Vec<RecalibratedBbV3Point>,
}

/// Computes `Recalibrated Impact-Damped Asymmetric Flow & Hybrid Pullback v3` (`recal_dspi_v3`,
/// `recal_bb20_v3`, and `recal_hybrid_pullback_v3`) matching Section `6.2` of the Tier-1 Audit 1-to-1.
#[must_use]
pub fn compute_recalibrated_bb_v3(
    candles: &[Candle],
    turnovers: Option<&[f64]>,
) -> RecalibratedBbV3Series {
    const EPS: f64 = 1.0e-9;
    const GAMMA_SELL: f64 = 1.15;
    let n = candles.len();
    if n == 0 {
        return RecalibratedBbV3Series {
            methodology_version: "recal_bb_v3_ohlcv".to_owned(),
            points: Vec::new(),
        };
    }

    let mut v_arr = vec![0.0_f64; n];
    let mut f_arr = vec![0.0_f64; n];
    let mut vw_arr = vec![0.0_f64; n];
    let mut ema_f = 0.0_f64;
    let mut ema_vw = 0.0_f64;
    let mut ema20 = candles[0].close.max(0.0);
    let mut ema50 = ema20;
    let mut vol_sum20 = 0.0_f64;
    let mut f_sum20 = 0.0_f64;
    let mut vw_sum20 = 0.0_f64;
    let alpha10 = 2.0 / 11.0;
    let alpha20 = 2.0 / 21.0;
    let alpha50 = 2.0 / 51.0;

    let mut points = Vec::with_capacity(n);
    let mut med_buf = [0.0_f64; 20];

    for t in 0..n {
        let c = &candles[t];
        let vol = if c.volume.is_finite() && c.volume >= 0.0 {
            c.volume
        } else {
            0.0
        };
        let close = if c.close.is_finite() && c.close > 0.0 {
            c.close
        } else {
            0.0
        };
        let open = if c.open.is_finite() && c.open > 0.0 {
            c.open
        } else {
            close
        };
        let high = if c.high.is_finite() {
            c.high.max(open).max(close)
        } else {
            close
        };
        let low = if c.low.is_finite() {
            c.low.min(open).min(close)
        } else {
            close
        };

        // Step 1: Continuous Typical-Price Turnover (rejects synthetic `turnover == close * volume`)
        let c_vol = close * vol;
        let raw_to = turnovers
            .and_then(|ts| ts.get(t).copied())
            .filter(|v| v.is_finite() && *v > 0.0);
        let vt = match raw_to {
            Some(to_val) if (to_val - c_vol).abs() > 1.0e-3 * c_vol => to_val,
            _ => ((high + low + 2.0 * close) * 0.25).max(0.0) * vol,
        };
        v_arr[t] = vt;

        // Step 2: True-Range Body-Weighted CLV
        let prev_c = if t > 0 && candles[t - 1].close.is_finite() && candles[t - 1].close > 0.0 {
            candles[t - 1].close
        } else {
            open
        };
        let tr_hi = high.max(prev_c);
        let tr_lo = low.min(prev_c);
        let tr = (tr_hi - tr_lo).max(0.0);
        let clv_star = if tr <= EPS {
            0.0
        } else {
            (0.65 * ((2.0 * close - tr_hi - tr_lo) / (tr + EPS))
                + 0.35 * ((close - open) / (tr + EPS)))
                .clamp(-1.0, 1.0)
        };

        // Step 3: Liquidity-Damped Asymmetric DSPI_v3 & BB20_v3
        let start20 = (t + 1).saturating_sub(20);
        let win_len = t + 1 - start20;
        for (k, &val) in v_arr[start20..=t].iter().enumerate() {
            med_buf[k] = val;
        }
        let slice_med = &mut med_buf[..win_len];
        slice_med.sort_by(|a, b| a.total_cmp(b));
        let med20_v = if win_len % 2 == 1 {
            slice_med[win_len / 2]
        } else {
            0.5 * (slice_med[win_len / 2 - 1] + slice_med[win_len / 2])
        };

        let omega = if vt <= EPS && med20_v <= EPS {
            0.35
        } else {
            (vt / (med20_v + EPS)).max(0.0).sqrt().clamp(0.35, 1.80)
        };
        let asym = if clv_star >= 0.0 { 1.00 } else { GAMMA_SELL };
        let ft = vt * omega * clv_star * asym;
        let vwt = vt * omega;
        f_arr[t] = ft;
        vw_arr[t] = vwt;

        if t == 0 {
            ema_f = ft;
            ema_vw = vwt;
            ema20 = close;
            ema50 = close;
        } else {
            ema_f = alpha10 * ft + (1.0 - alpha10) * ema_f;
            ema_vw = alpha10 * vwt + (1.0 - alpha10) * ema_vw;
            ema20 = alpha20 * close + (1.0 - alpha20) * ema20;
            ema50 = alpha50 * close + (1.0 - alpha50) * ema50;
        }

        f_sum20 += ft;
        vw_sum20 += vwt;
        vol_sum20 += vol;
        if t >= 20 {
            f_sum20 -= f_arr[t - 20];
            vw_sum20 = (vw_sum20 - vw_arr[t - 20]).max(0.0);
            let old_vol = if candles[t - 20].volume.is_finite() {
                candles[t - 20].volume.max(0.0)
            } else {
                0.0
            };
            vol_sum20 = (vol_sum20 - old_vol).max(0.0);
        }

        let dspi_v3 = if ema_vw <= EPS {
            0.0
        } else {
            (ema_f / (ema_vw + EPS)).clamp(-1.0, 1.0)
        };
        let bb20_v3 = if vw_sum20 <= EPS {
            50.0
        } else {
            (50.0 * (1.0 + (f_sum20 / (vw_sum20 + EPS)))).clamp(0.0, 100.0)
        };

        // Step 4: TIER3.RECAL_HYBRID_PULLBACK_V3
        let vol_ma20 = vol_sum20 / (win_len as f64);
        let rvol20 = if vol_ma20 > EPS { vol / vol_ma20 } else { 0.0 };
        let hl_span = (high - low).max(0.0);
        let clv01 = if hl_span > EPS {
            ((close - low) / (hl_span + EPS)).clamp(0.0, 1.0)
        } else {
            0.5
        };
        let ret_1d = if prev_c > EPS {
            (close - prev_c) / prev_c
        } else {
            0.0
        };
        let quiet_pullback = rvol20 <= 0.85 && close >= 0.995 * open;
        let controlled_pocket_pivot = rvol20 >= 1.15 && clv01 >= 0.65 && ret_1d <= 0.035;
        let hybrid_pullback_v3 = t >= 20
            && ema20 > ema50
            && dspi_v3 >= 0.12
            && bb20_v3 >= 53.0
            && close >= 0.99 * ema50
            && close <= 1.045 * ema20
            && (quiet_pullback || controlled_pocket_pivot);

        points.push(RecalibratedBbV3Point {
            bar_index: t,
            timestamp: c.timestamp,
            continuous_turnover: vt,
            clv_star,
            liquidity_weight: omega,
            asymmetric_flow: ft,
            recal_dspi_v3: dspi_v3,
            recal_bb20_v3: bb20_v3,
            recal_hybrid_pullback_v3: hybrid_pullback_v3,
        });
    }

    RecalibratedBbV3Series {
        methodology_version: "recal_bb_v3_ohlcv".to_owned(),
        points,
    }
}

#[cfg(test)]
mod qmv_bb_v2_tests {
    use super::*;

    #[test]
    fn test_recalibrated_bb_v3_invariants_and_hybrid_pullback() {
        let mut candles = Vec::with_capacity(80);
        let mut synthetic_turnovers = Vec::with_capacity(80);
        for i in 0..80_usize {
            let base = 40_000.0 + (i as f64) * 260.0;
            let is_pullback = i == 79;
            let open = if is_pullback {
                base - 300.0
            } else {
                base - 120.0
            };
            let close = if is_pullback {
                base - 280.0
            } else {
                base + 240.0
            };
            let high = close + 180.0;
            let low = open - 120.0;
            let volume = if is_pullback { 650_000.0 } else { 1_000_000.0 };
            candles.push(Candle {
                timestamp: 1_700_000_000 + (i as i64) * 86_400,
                date_label: format!("2026-01-{:02}", (i % 28) + 1),
                open,
                high,
                low,
                close,
                volume,
            });
            // Simulate CafeF `turnover == close * volume` (must fall back cleanly to typical-price turnover!)
            synthetic_turnovers.push(close * volume);
        }
        let series = compute_recalibrated_bb_v3(&candles, Some(&synthetic_turnovers));
        assert_eq!(series.points.len(), 80);
        for pt in &series.points {
            assert!((-1.0..=1.0).contains(&pt.clv_star));
            assert!((0.35..=1.80).contains(&pt.liquidity_weight));
            assert!((-1.0..=1.0).contains(&pt.recal_dspi_v3));
            assert!((0.0..=100.0).contains(&pt.recal_bb20_v3));
        }
        let last = series.points.last().unwrap();
        assert!(last.recal_dspi_v3 >= 0.12);
        assert!(last.recal_bb20_v3 >= 53.0);
        assert!(
            last.recal_hybrid_pullback_v3,
            "Steady uptrend followed by quiet pullback must fire recal_hybrid_pullback_v3"
        );
    }

    /// Mandatory Invariant #3: `TEST-QMV-Z50-DEAD-SPAN`
    #[test]
    fn test_qmv_z50_dead_span() {
        // 60 illiquid dead-range sessions oscillating microscopically by `[0.001 .. 0.003]` around 10.000
        let candles: Vec<Candle> = (0..60_usize)
            .map(|i| {
                let micro = 0.001 + ((i % 3) as f64) * 0.001;
                Candle {
                    timestamp: 1_700_000_000 + (i as i64) * 86_400,
                    date_label: format!("2025-01-{:02}", (i % 28) + 1),
                    open: 10.000,
                    high: 10.000 + micro,
                    low: 10.000 - 0.001,
                    close: 10.000 + micro,
                    volume: 500.0,
                }
            })
            .collect();

        let bb_v2 = compute_qmv_blackbox_v2(&candles, 1.15);
        assert_eq!(bb_v2.bars.len(), 60);
        for pt in &bb_v2.bars[20..] {
            assert!(
                pt.z50_safe_t05 < 60.0,
                "Dead-span bar {} blew up to Z50_Safe = {}",
                pt.bar_index,
                pt.z50_safe_t05
            );
            assert!(
                !pt.uon_len_t_plus,
                "Dead-span bar {} falsely fired uon_len_t_plus!",
                pt.bar_index
            );
        }
    }
}
