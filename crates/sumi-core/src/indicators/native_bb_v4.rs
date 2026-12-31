//! `Sumi Native BB v4.1` — Dual Physical Conservation Money-Demand & Share-Supply Engine.
//!
//! Pure `f64`/`i64`, `wasm32-unknown-unknown`-compatible, $O(N)$ linear-time causal flow model
//! (`100%` independent of private external Blackbox tables) joining:
//! - **`1D unadjusted`** physical turnover $Val_t = P^{\text{unadj}}_{\text{typ},t} V^{\text{unadj}}_t$ and
//!   physical share volume $Vol_t = V^{\text{unadj}}_t$ by UTC trading day (with smooth prefix-invariant
//!   fallback to `adjusted * series_quote_scale` on odd missing unadjusted days), and
//! - **`1D splits`** continuous split-adjusted price geometry ($\Delta C_t$, $\text{pos}_t$, $\tilde{r}_t$).
//!
//! Separates **Demand Money Box (`TMC`)** from **Supply Share Box (`TSC`)** via `MAD_50` co-scale
//! normalization before computing `EM_k = DM_k - DS_k` ($k \in \{3, 5, 10, 20, 50\}$) and single-layer
//! `Z50(EM_k)`, cleanly distinguishing quiet `T+2.5` supply dry-up retests from high-volume distribution crashes.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::indicators::proxy_bb::{QmvBbStatus, compute_damped_z50_series};
use crate::model::Candle;

const EPS: f64 = 1.0e-9;
/// Default institutional demand asymmetry ($\alpha_D = 1.15$).
pub const NATIVE_BB_V41_ALPHA_DEMAND: f64 = 1.15;
/// Retail FOMO exhaustion veto threshold (`mpicp_v4 >= 82.0`).
pub const NATIVE_BB_V41_FOMO_VETO_MPICP: f64 = 82.0;
pub const NATIVE_BB_V41_METHODOLOGY_VERSION: &str = "sumi_native_bb_v4.1_dual_conservation";

/// Per-bar causal evaluation of `Sumi Native BB v4.1`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeBbV41BarPoint {
    pub bar_index: usize,
    pub timestamp: i64,
    /// `true` when `Val_t, Vol_t` came from an authentic UTC-day-matched `1D unadjusted` bar.
    pub has_unadjusted_bar: bool,
    /// Physical session turnover in nominal VND ($Val_t$).
    pub physical_turnover_vnd: f64,
    /// Physical session share volume ($Vol_t$).
    pub physical_volume: f64,
    /// `T+2` relative turnover change $\Delta \widetilde{Val}_{2,t} \in [-4.0, +4.0]$.
    pub delta_val_t2: f64,
    /// `T+2` relative share-volume change $\Delta \widetilde{Vol}_{2,t} \in [-4.0, +4.0]$.
    pub delta_vol_t2: f64,
    /// 50-session median-normalized turnover ratio $\widetilde{Val}_t \in [0.0, 5.0]$.
    pub norm_val_50: f64,
    /// 50-session median-normalized volume ratio $\widetilde{Vol}_t \in [0.0, 5.0]$.
    pub norm_vol_50: f64,
    /// Raw Demand Money step $dM_t$ before `MAD_50` co-scaling.
    pub raw_dm_step: f64,
    /// Raw Supply Share step $dS_t$ before `MAD_50` co-scaling.
    pub raw_ds_step: f64,
    /// `MAD_50`-normalized Demand Money step $\widehat{dM}_t$.
    pub scaled_dm_step: f64,
    /// `MAD_50`-normalized Supply Share step $\widehat{dS}_t$.
    pub scaled_ds_step: f64,
    /// Cumulative Demand Money Box $\text{TMC}_t = \sum_{\tau \le t} \widehat{dM}_\tau$.
    pub tmc: f64,
    /// Cumulative Supply Share Box $\text{TSC}_t = \sum_{\tau \le t} \widehat{dS}_\tau$.
    pub tsc: f64,
    /// 20-bar causal moving average of `TMC`.
    pub tma20: f64,
    /// 50-bar causal moving average of `TMC`.
    pub tma50: f64,
    /// 4-phase Money-Box regime (`TienKhoe`, `TienDuyTri`, `TienBaoHoa`, `TienYeu`).
    pub bb_status: QmvBbStatus,
    pub dm_03: f64,
    pub dm_05: f64,
    pub dm_10: f64,
    pub dm_20: f64,
    pub dm_50: f64,
    pub ds_03: f64,
    pub ds_05: f64,
    pub ds_10: f64,
    pub ds_20: f64,
    pub ds_50: f64,
    /// Net Excess Money over Supply $\text{EM}_k = \text{DM}_k - \text{DS}_k$.
    pub em_03: f64,
    pub em_05: f64,
    pub em_10: f64,
    pub em_20: f64,
    pub em_50: f64,
    /// Single-layer Winsorized 50-bar `Z50` oscillator applied strictly once on `em_k` (`[0.0, 100.0]`).
    pub z50_em_03: f64,
    pub z50_em_05: f64,
    pub z50_em_10: f64,
    pub z50_em_20: f64,
    pub z50_em_50: f64,
    /// Demand–Supply Pressure Index v4.1 (`[-1.0, +1.0]`).
    pub dspi_v4: f64,
    /// Short-term crowding / FOMO percentile (`[0.0, 100.0]`).
    pub mpicp_v4: f64,
    /// `T+2.5` supply absorption turn-up in healthy `TMC >= TMA20` structure.
    pub t_plus_absorption: bool,
    /// Bullish supply dry-up (`dS < 0`, shrinking volume, resilient demand `EM03 >= 0`).
    pub supply_dryup_bull: bool,
    /// Quiet tight-range institutional accumulation (`20d` compressed span + `EM10 > 0` + subdued supply).
    pub stealth_accumulation: bool,
    /// Retail FOMO climax veto (`mpicp_v4 >= 82.0`).
    pub retail_fomo_veto: bool,
    /// Causal 20-session relative return vs `VNINDEX` in percentage points (`stock_ret20_pct - vni_ret20_pct`).
    #[serde(default)]
    pub rs20_vs_vnindex_pct: f64,
    /// Signed star rating in `[-5, +5]`.
    pub signed_stars: i8,
    /// Continuous `[0.0, 100.0]` priority score for same-day portfolio slot `Tie-Breaker` ranking.
    pub tie_breaker_priority_score: f64,
}

impl NativeBbV41BarPoint {
    /// Canonical Tier-1 Flow Context Gate (`AND` conjunction):
    /// `(TienKhoe | TienDuyTri) && em_03 >= -0.05 && !retail_fomo_veto`.
    #[inline]
    #[must_use]
    pub fn passes_tier1_flow_gate(&self) -> bool {
        matches!(
            self.bb_status,
            QmvBbStatus::TienKhoe | QmvBbStatus::TienDuyTri
        ) && self.em_03 >= -0.05
            && !self.retail_fomo_veto
    }
}

impl Default for NativeBbV41BarPoint {
    fn default() -> Self {
        Self {
            bar_index: 0,
            timestamp: 0,
            has_unadjusted_bar: false,
            physical_turnover_vnd: 0.0,
            physical_volume: 0.0,
            delta_val_t2: 0.0,
            delta_vol_t2: 0.0,
            norm_val_50: 0.0,
            norm_vol_50: 0.0,
            raw_dm_step: 0.0,
            raw_ds_step: 0.0,
            scaled_dm_step: 0.0,
            scaled_ds_step: 0.0,
            tmc: 0.0,
            tsc: 0.0,
            tma20: 0.0,
            tma50: 0.0,
            bb_status: QmvBbStatus::TienDuyTri,
            dm_03: 0.0,
            dm_05: 0.0,
            dm_10: 0.0,
            dm_20: 0.0,
            dm_50: 0.0,
            ds_03: 0.0,
            ds_05: 0.0,
            ds_10: 0.0,
            ds_20: 0.0,
            ds_50: 0.0,
            em_03: 0.0,
            em_05: 0.0,
            em_10: 0.0,
            em_20: 0.0,
            em_50: 0.0,
            z50_em_03: 50.0,
            z50_em_05: 50.0,
            z50_em_10: 50.0,
            z50_em_20: 50.0,
            z50_em_50: 50.0,
            dspi_v4: 0.0,
            mpicp_v4: 50.0,
            t_plus_absorption: false,
            supply_dryup_bull: false,
            stealth_accumulation: false,
            retail_fomo_veto: false,
            rs20_vs_vnindex_pct: 0.0,
            signed_stars: 0,
            tie_breaker_priority_score: 50.0,
        }
    }
}

/// Complete causal output of [`compute_sumi_native_bb_v41`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeBbV41Series {
    pub methodology_version: String,
    pub demand_asymmetry: f64,
    pub unadjusted_matched_bars: usize,
    pub unadjusted_coverage_pct: f64,
    pub bars: Vec<NativeBbV41BarPoint>,
}

impl Default for NativeBbV41Series {
    fn default() -> Self {
        Self {
            methodology_version: NATIVE_BB_V41_METHODOLOGY_VERSION.to_owned(),
            demand_asymmetry: NATIVE_BB_V41_ALPHA_DEMAND,
            unadjusted_matched_bars: 0,
            unadjusted_coverage_pct: 0.0,
            bars: Vec::new(),
        }
    }
}

#[inline]
fn utc_civil_day(ts: i64) -> i64 {
    let ts_sec = if ts.abs() > 100_000_000_000 {
        ts.div_euclid(1_000)
    } else {
        ts
    };
    ts_sec.div_euclid(86_400)
}

#[inline]
fn median_in_place(buf: &mut [f64]) -> f64 {
    let len = buf.len();
    if len == 0 {
        return 0.0;
    }
    let mid = len / 2;
    let (left, &mut mid_val, _) = buf.select_nth_unstable_by(mid, f64::total_cmp);
    if len % 2 == 1 {
        mid_val
    } else {
        let prev_val = left
            .iter()
            .copied()
            .max_by(f64::total_cmp)
            .unwrap_or(mid_val);
        0.5 * (prev_val + mid_val)
    }
}

#[inline]
fn causal_median_50(arr: &[f64], t: usize) -> f64 {
    let start = (t + 1).saturating_sub(50);
    let len = t + 1 - start;
    let mut buf = [0.0_f64; 50];
    buf[..len].copy_from_slice(&arr[start..=t]);
    median_in_place(&mut buf[..len])
}

#[inline]
fn causal_mad_50(arr: &[f64], t: usize, floor: f64) -> f64 {
    let start = (t + 1).saturating_sub(50);
    let len = t + 1 - start;
    let mut buf = [0.0_f64; 50];
    buf[..len].copy_from_slice(&arr[start..=t]);
    let med = median_in_place(&mut buf[..len]);
    let mut dev = [0.0_f64; 50];
    for (i, &v) in arr[start..=t].iter().enumerate() {
        dev[i] = (v - med).abs();
    }
    (1.4826 * median_in_place(&mut dev[..len])).max(floor)
}

/// Evaluates `Sumi Native BB v4.1` causally in $O(N)$ linear time (`30-Cut Bit-Exact` prefix-invariant).
#[must_use]
pub fn compute_sumi_native_bb_v41(
    adjusted_candles: &[Candle],
    raw_unadjusted_candles: Option<&[Candle]>,
) -> NativeBbV41Series {
    compute_sumi_native_bb_v41_with_benchmark(
        adjusted_candles,
        raw_unadjusted_candles,
        None,
        NATIVE_BB_V41_ALPHA_DEMAND,
    )
}

/// Evaluates `Sumi Native BB v4.1` with explicit demand asymmetry $\alpha_D$ (`1.15` default).
#[must_use]
pub fn compute_sumi_native_bb_v41_with_alpha(
    adjusted_candles: &[Candle],
    raw_unadjusted_candles: Option<&[Candle]>,
    alpha_demand: f64,
) -> NativeBbV41Series {
    compute_sumi_native_bb_v41_with_benchmark(
        adjusted_candles,
        raw_unadjusted_candles,
        None,
        alpha_demand,
    )
}

#[inline]
fn infer_causal_initial_quote_scale(candles: &[Candle]) -> f64 {
    for c in candles {
        if c.close.is_finite() && c.close > 0.0 {
            return if c.close < 500.0 { 1_000.0 } else { 1.0 };
        }
    }
    1.0
}

/// Evaluates `Sumi Native BB v4.1` with optional `VNINDEX` benchmark series for causal `RS(20)` integration
/// (`100%` `30-Cut Bit-Exact` prefix-invariant: benchmark lookups strictly query UTC days `<= day(t)`).
#[must_use]
pub fn compute_sumi_native_bb_v41_with_benchmark(
    adjusted_candles: &[Candle],
    raw_unadjusted_candles: Option<&[Candle]>,
    vnindex_candles: Option<&[Candle]>,
    alpha_demand: f64,
) -> NativeBbV41Series {
    let n = adjusted_candles.len();
    let alpha_d = if alpha_demand.is_finite() {
        alpha_demand.clamp(0.85, 1.60)
    } else {
        NATIVE_BB_V41_ALPHA_DEMAND
    };
    if n == 0 {
        return NativeBbV41Series {
            methodology_version: NATIVE_BB_V41_METHODOLOGY_VERSION.to_owned(),
            demand_asymmetry: alpha_d,
            unadjusted_matched_bars: 0,
            unadjusted_coverage_pct: 0.0,
            bars: Vec::new(),
        };
    }

    // Strictly causal initial quote scale (`first_valid_close < 500.0 => 1_000.0`, else `1.0`) — zero peek into future bars
    // (`TEST-CAUSAL-001` bit-exact under future bar poisoning) while preserving VND scale on sub-500 penny/kVND feeds.
    let fallback_quote_scale = infer_causal_initial_quote_scale(adjusted_candles);

    let mut vni_day_closes: Vec<(i64, f64)> = Vec::new();
    if let Some(vni) = vnindex_candles {
        vni_day_closes.reserve(vni.len());
        for vc in vni {
            if vc.close.is_finite() && vc.close > 0.0 {
                let d = utc_civil_day(vc.timestamp);
                if let Some(last) = vni_day_closes.last_mut()
                    && last.0 == d
                {
                    last.1 = vc.close;
                } else {
                    vni_day_closes.push((d, vc.close));
                }
            }
        }
        vni_day_closes.sort_by_key(|&(d, _)| d);
        vni_day_closes.dedup_by(|a, b| {
            if a.0 == b.0 {
                b.1 = a.1;
                true
            } else {
                false
            }
        });
    }

    let mut unadj_by_day: HashMap<i64, (f64, f64)> = HashMap::new();
    if let Some(unadj) = raw_unadjusted_candles {
        let u_scale = infer_causal_initial_quote_scale(unadj);
        unadj_by_day.reserve(unadj.len());
        for rc in unadj {
            if rc.close.is_finite() && rc.close > 0.0 && rc.volume.is_finite() && rc.volume >= 0.0 {
                let o = if rc.open.is_finite() && rc.open > 0.0 {
                    rc.open
                } else {
                    rc.close
                };
                let h = if rc.high.is_finite() {
                    rc.high.max(o).max(rc.close)
                } else {
                    rc.close
                };
                let l = if rc.low.is_finite() {
                    rc.low.min(o).min(rc.close)
                } else {
                    rc.close
                };
                let typ_vnd = ((h + l + rc.close) / 3.0).max(0.0) * u_scale;
                unadj_by_day.insert(utc_civil_day(rc.timestamp), (typ_vnd, rc.volume.max(0.0)));
            }
        }
    }

    let mut val_arr = vec![0.0_f64; n];
    let mut vol_arr = vec![0.0_f64; n];
    let mut matched_flags = vec![false; n];
    let mut unadjusted_matched_bars = 0_usize;

    for (t, c) in adjusted_candles.iter().enumerate() {
        let day = utc_civil_day(c.timestamp);
        if let Some(&(typ_vnd, u_vol)) = unadj_by_day.get(&day) {
            matched_flags[t] = true;
            unadjusted_matched_bars += 1;
            val_arr[t] = typ_vnd * u_vol;
            vol_arr[t] = u_vol;
        } else {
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
            let adj_vol = if c.volume.is_finite() && c.volume >= 0.0 {
                c.volume
            } else {
                0.0
            };
            let typ_vnd = ((high + low + close) / 3.0).max(0.0) * fallback_quote_scale;
            val_arr[t] = typ_vnd * adj_vol;
            vol_arr[t] = adj_vol;
        }
    }

    let mut delta_val2_arr = vec![0.0_f64; n];
    let mut delta_vol2_arr = vec![0.0_f64; n];
    let mut norm_val_arr = vec![0.0_f64; n];
    let mut norm_vol_arr = vec![0.0_f64; n];
    let mut raw_dm_arr = vec![0.0_f64; n];
    let mut raw_ds_arr = vec![0.0_f64; n];
    let mut scaled_dm_arr = vec![0.0_f64; n];
    let mut scaled_ds_arr = vec![0.0_f64; n];
    let mut tmc = vec![0.0_f64; n];
    let mut tsc = vec![0.0_f64; n];
    let mut tma20 = vec![0.0_f64; n];
    let mut tma50 = vec![0.0_f64; n];
    let mut r_tilde_arr = vec![0.0_f64; n];

    let mut tr_sum20 = 0.0_f64;
    let mut atr20 = 0.0_f64;
    let mut tmc_sum20 = 0.0_f64;
    let mut tmc_sum50 = 0.0_f64;

    for t in 0..n {
        let c = &adjusted_candles[t];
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
        let prev_c = if t > 0
            && adjusted_candles[t - 1].close.is_finite()
            && adjusted_candles[t - 1].close > 0.0
        {
            adjusted_candles[t - 1].close
        } else {
            open
        };

        let delta_c = close - prev_c;
        let tr_hi = high.max(prev_c);
        let tr_lo = low.min(prev_c);
        let tr = (tr_hi - tr_lo).max(0.0);
        if t < 20 {
            tr_sum20 += tr;
            atr20 = (tr_sum20 / ((t + 1) as f64)).max(close * 0.005);
        } else {
            atr20 = ((atr20 * 19.0 + tr) / 20.0).max(close * 0.005);
        }

        let hl_span = (high - low).max(0.0);
        let pos_t = if hl_span > EPS {
            ((close - low) / hl_span).clamp(0.0, 1.0)
        } else if delta_c > 0.0 {
            1.0
        } else if delta_c < 0.0 {
            0.0
        } else {
            0.5
        };
        let r_tilde = (delta_c / (atr20 + EPS)).clamp(-2.0, 2.0);
        r_tilde_arr[t] = r_tilde;

        // Causal T+2 baseline (`SMA_2(t-2..t-1)`) & 50-bar quarterly median (`Med_50(t-49..t)`)
        let (sma2_val, sma2_vol) = if t >= 2 {
            (
                0.5 * (val_arr[t - 1] + val_arr[t - 2]),
                0.5 * (vol_arr[t - 1] + vol_arr[t - 2]),
            )
        } else {
            (val_arr[0], vol_arr[0])
        };

        let med50_val = causal_median_50(&val_arr, t);
        let med50_vol = causal_median_50(&vol_arr, t);

        let d_val2 = if med50_val > EPS {
            ((val_arr[t] - sma2_val) / (med50_val + EPS)).clamp(-4.0, 4.0)
        } else {
            0.0
        };
        let d_vol2 = if med50_vol > EPS {
            ((vol_arr[t] - sma2_vol) / (med50_vol + EPS)).clamp(-4.0, 4.0)
        } else {
            0.0
        };
        let n_val = if med50_val > EPS {
            (val_arr[t] / (med50_val + EPS)).clamp(0.0, 5.0)
        } else {
            0.0
        };
        let n_vol = if med50_vol > EPS {
            (vol_arr[t] / (med50_vol + EPS)).clamp(0.0, 5.0)
        } else {
            0.0
        };

        delta_val2_arr[t] = d_val2;
        delta_vol2_arr[t] = d_vol2;
        norm_val_arr[t] = n_val;
        norm_vol_arr[t] = n_vol;

        // QMV 1/3-candle rule weights
        let w_plus = if pos_t >= 2.0 / 3.0 {
            1.0
        } else if pos_t > 1.0 / 3.0 {
            2.0 / 3.0
        } else {
            0.5
        };
        let w_minus = if pos_t <= 1.0 / 3.0 {
            1.0
        } else if pos_t < 2.0 / 3.0 {
            2.0 / 3.0
        } else {
            0.5
        };

        let up_or_high_pin = delta_c > 0.0 || (delta_c.abs() <= EPS && pos_t >= 0.67);
        let down_or_low_pin =
            !up_or_high_pin && (delta_c < 0.0 || (delta_c.abs() <= EPS && pos_t <= 0.33));

        // Demand Money Step dM_t
        let dm_t = if up_or_high_pin {
            let dry_up_bonus = if d_vol2 < 0.0 {
                0.35 * d_vol2.abs() * r_tilde.max(0.25)
            } else {
                0.0
            };
            alpha_d * w_plus * (0.55 * d_val2.max(0.0) + 0.45 * n_val + dry_up_bonus)
        } else if down_or_low_pin {
            let gamma_down = if n_vol > 1.15 || d_vol2 > 0.0 {
                1.35
            } else if n_vol <= 0.75 && d_vol2 < 0.0 {
                0.55
            } else {
                0.85
            };
            -w_minus * (0.55 * d_val2.max(0.0) + 0.45 * n_val * gamma_down)
        } else {
            0.0
        };

        // Supply Share Step dS_t (`SPEC_SUMI_V4` §5.1 Eq. 3: literal QMV 1/3 directional weight)
        let w_dir = if up_or_high_pin {
            w_plus
        } else if down_or_low_pin {
            w_minus
        } else {
            0.5
        };
        let wick_supply_skew = if tr > EPS {
            ((high - close) - (close - low)) / (tr + EPS)
        } else {
            0.0
        };
        let ds_t = w_dir * d_vol2 + 0.45 * (n_vol - 1.15).max(0.0) * wick_supply_skew;

        raw_dm_arr[t] = dm_t;
        raw_ds_arr[t] = ds_t;

        // Causal MAD_50 co-scaling before accumulating TMC and TSC
        let mad_dm = causal_mad_50(&raw_dm_arr, t, 0.05);
        let mad_ds = causal_mad_50(&raw_ds_arr, t, 0.05);
        let s_dm = (dm_t / (mad_dm + EPS)).clamp(-6.0, 6.0);
        let s_ds = (ds_t / (mad_ds + EPS)).clamp(-6.0, 6.0);
        scaled_dm_arr[t] = s_dm;
        scaled_ds_arr[t] = s_ds;

        tmc[t] = if t > 0 { tmc[t - 1] + s_dm } else { s_dm };
        tsc[t] = if t > 0 { tsc[t - 1] + s_ds } else { s_ds };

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
    }

    // Multi-horizon DM_k, DS_k, EM_k (`k in {3, 5, 10, 20, 50}`)
    let calc_horizon = |k: usize| -> (Vec<f64>, Vec<f64>, Vec<Option<f64>>) {
        let mut dm_v = Vec::with_capacity(n);
        let mut ds_v = Vec::with_capacity(n);
        let mut em_opt = Vec::with_capacity(n);
        for t in 0..n {
            let dm = if t >= k { tmc[t] - tmc[t - k] } else { tmc[t] };
            let ds = if t >= k { tsc[t] - tsc[t - k] } else { tsc[t] };
            let em = dm - ds;
            dm_v.push(dm);
            ds_v.push(ds);
            em_opt.push(if t + 1 >= k.min(3) { Some(em) } else { None });
        }
        (dm_v, ds_v, em_opt)
    };

    let (dm_03_v, ds_03_v, em_03_opt) = calc_horizon(3);
    let (dm_05_v, ds_05_v, em_05_opt) = calc_horizon(5);
    let (dm_10_v, ds_10_v, em_10_opt) = calc_horizon(10);
    let (dm_20_v, ds_20_v, em_20_opt) = calc_horizon(20);
    let (dm_50_v, ds_50_v, em_50_opt) = calc_horizon(50);

    // Single-layer damped Z50 strictly on EM_k (`0` double-Z50 stacking!)
    let z50_03 = compute_damped_z50_series(&em_03_opt, adjusted_candles, 1.8);
    let z50_05 = compute_damped_z50_series(&em_05_opt, adjusted_candles, 2.4);
    let z50_10 = compute_damped_z50_series(&em_10_opt, adjusted_candles, 3.4);
    let z50_20 = compute_damped_z50_series(&em_20_opt, adjusted_candles, 4.8);
    let z50_50 = compute_damped_z50_series(&em_50_opt, adjusted_candles, 7.5);

    let lookup_vni_close_on_or_before = |target_day: i64| -> Option<f64> {
        if vni_day_closes.is_empty() {
            return None;
        }
        let idx = vni_day_closes.partition_point(|&(d, _)| d <= target_day);
        let &(d_found, px) = vni_day_closes.get(idx.checked_sub(1)?)?;
        ((target_day - d_found) <= 7 && px > 0.0).then_some(px)
    };

    let mut bars = Vec::with_capacity(n);
    for t in 0..n {
        let bb_status = if tmc[t] >= tma20[t] && tma20[t] > tma50[t] {
            QmvBbStatus::TienKhoe
        } else if tmc[t] >= tma20[t] && tma20[t] <= tma50[t] {
            QmvBbStatus::TienDuyTri
        } else if tmc[t] < tma20[t] && tma20[t] >= tma50[t] {
            QmvBbStatus::TienBaoHoa
        } else {
            QmvBbStatus::TienYeu
        };

        let em03 = dm_03_v[t] - ds_03_v[t];
        let em05 = dm_05_v[t] - ds_05_v[t];
        let em10 = dm_10_v[t] - ds_10_v[t];
        let em20 = dm_20_v[t] - ds_20_v[t];
        let em50 = dm_50_v[t] - ds_50_v[t];

        let dspi_v4 = (0.18 * em05 + 0.08 * em20).tanh().clamp(-1.0, 1.0);
        let turnover_crowd = (20.0 * norm_val_arr[t]).clamp(0.0, 100.0);
        let mpicp_v4 =
            (0.50 * z50_05[t] + 0.30 * z50_20[t] + 0.20 * turnover_crowd).clamp(0.0, 100.0);
        let retail_fomo_veto = mpicp_v4 >= NATIVE_BB_V41_FOMO_VETO_MPICP;

        // Causal 20-session relative strength vs VNINDEX (`stock_r20_pct - vni_r20_pct`)
        let rs20_vs_vnindex_pct = if t >= 20
            && adjusted_candles[t].close.is_finite()
            && adjusted_candles[t].close > 0.0
            && adjusted_candles[t - 20].close.is_finite()
            && adjusted_candles[t - 20].close > 0.0
        {
            let cur_day = utc_civil_day(adjusted_candles[t].timestamp);
            let prev20_day = utc_civil_day(adjusted_candles[t - 20].timestamp);
            if let (Some(v_cur), Some(v_prev)) = (
                lookup_vni_close_on_or_before(cur_day),
                lookup_vni_close_on_or_before(prev20_day),
            ) {
                let stock_r20 = ((adjusted_candles[t].close - adjusted_candles[t - 20].close)
                    / adjusted_candles[t - 20].close)
                    * 100.0;
                let vni_r20 = ((v_cur - v_prev) / v_prev) * 100.0;
                (stock_r20 - vni_r20).clamp(-60.0, 60.0)
            } else {
                0.0
            }
        } else {
            0.0
        };

        // Tight 20-bar range ratio for stealth accumulation check
        let w20_start = (t + 1).saturating_sub(20);
        let mut p20_lo = f64::INFINITY;
        let mut p20_hi = f64::NEG_INFINITY;
        for cb in &adjusted_candles[w20_start..=t] {
            if cb.low.is_finite() {
                p20_lo = p20_lo.min(cb.low);
            }
            if cb.high.is_finite() {
                p20_hi = p20_hi.max(cb.high);
            }
        }
        let p20_mid = (0.5 * (p20_hi + p20_lo)).max(EPS);
        let tight_20d_span = p20_hi >= p20_lo && ((p20_hi - p20_lo) / p20_mid) <= 0.14;

        let supply_dryup_bull = t >= 5
            && norm_vol_arr[t] <= 0.80
            && delta_vol2_arr[t] < 0.0
            && ds_03_v[t] < -0.10
            && em03 >= 0.0
            && raw_dm_arr[t] >= -0.25
            && r_tilde_arr[t] >= -0.65;

        let prev_z03 = t.checked_sub(1).map_or(50.0, |i| z50_03[i]);
        let prev_z05 = t.checked_sub(1).map_or(50.0, |i| z50_05[i]);
        let low_zone_turn_up = (prev_z03 <= 35.0 && z50_03[t] >= prev_z03 + 2.0)
            || (prev_z05 <= 35.0 && z50_05[t] >= prev_z05 + 2.0);
        let t_plus_absorption = t >= 20
            && tmc[t] >= tma20[t]
            && em03 >= 0.0
            && prev_z03.min(prev_z05) <= 35.0
            && low_zone_turn_up
            && !retail_fomo_veto;

        let stealth_accumulation = t >= 20
            && tight_20d_span
            && tmc[t] >= tma20[t]
            && em10 > 0.35
            && ds_10_v[t] <= 0.15
            && !retail_fomo_veto;

        let mut stars: i8 = 0;
        if matches!(bb_status, QmvBbStatus::TienKhoe | QmvBbStatus::TienDuyTri) {
            stars += 1;
        } else {
            stars -= 1;
        }
        if bb_status == QmvBbStatus::TienKhoe {
            stars += 1;
        } else if bb_status == QmvBbStatus::TienYeu {
            stars -= 1;
        }
        if em03 >= 0.0 && em05 >= 0.0 {
            stars += 1;
        } else if em03 < 0.0 && em05 < 0.0 {
            stars -= 1;
        }
        if dspi_v4 >= 0.08 {
            stars += 1;
        } else if dspi_v4 <= -0.08 {
            stars -= 1;
        }
        if (supply_dryup_bull || stealth_accumulation || t_plus_absorption) && !retail_fomo_veto {
            stars += 1;
        } else if ds_03_v[t] > 0.60 && dm_03_v[t] < -0.40 {
            stars -= 1;
        }
        let signed_stars = stars.clamp(-5, 5);

        // Unified Physically QMV-Aligned Tie-Breaker Priority Score [0..100] (`SPEC_SUMI_V4` §5.2):
        // Strictly positive weights on Money-Box health (`TienKhoe > TienDuyTri > TienBaoHoa > TienYeu`),
        // Money-Box slope & institutional demand (`tma20 - tma50 >= 0, dm_20 >= 0`), moderate non-exhausted
        // short-term absorption (`em_03, em_05` saturating smoothly around +0.9 so blow-off spikes aren't chased),
        // genuine multi-horizon supply contraction (`-ds_03, -ds_05, -ds_10`), low-zone `Z50 <= 35` turn-up /
        // supply dry-up / stealth accumulation, and moderate causal `RS(20)` vs `VNINDEX`, paired with a
        // continuous crowding penalty on `mpicp_v4` that steepens sharply into the retail FOMO zone (`>= 74..82`).
        let status_pts = match bb_status {
            QmvBbStatus::TienKhoe => 27.0,
            QmvBbStatus::TienDuyTri => 20.0,
            QmvBbStatus::TienBaoHoa => 8.0,
            QmvBbStatus::TienYeu => 0.0,
        };
        let box_structure_pts = 13.0
            * (0.13 * (tma20[t] - tma50[t]).max(0.0)
                + 0.07 * em20.max(0.0)
                + 0.04 * em50.max(0.0)
                + 0.05 * dm_20_v[t].max(0.0))
            .tanh();
        let moderate_short_flow_pts =
            9.0 * (1.0 + (0.55 * em03.clamp(-1.8, 1.1) + 0.40 * em05.clamp(-1.8, 1.3)).tanh());
        let supply_contraction_pts = 14.0
            * (-0.38 * ds_03_v[t] - 0.22 * ds_05_v[t] - 0.10 * ds_10_v[t])
                .tanh()
                .max(-0.5);
        let inflection_bonus_pts = (if t_plus_absorption { 9.0 } else { 0.0 })
            + (if supply_dryup_bull { 8.0 } else { 0.0 })
            + (if stealth_accumulation { 8.0 } else { 0.0 });
        let rs20_pts = 12.0 * (rs20_vs_vnindex_pct.clamp(-16.0, 14.0) / 11.0).tanh();
        let fomo_penalty = if retail_fomo_veto {
            36.0
        } else if mpicp_v4 >= 75.0 {
            16.5 + 2.4 * (mpicp_v4 - 75.0)
        } else if mpicp_v4 >= 52.0 {
            (16.5 / 23.0) * (mpicp_v4 - 52.0)
        } else {
            0.0
        };
        let tie_breaker_priority_score = (status_pts
            + box_structure_pts
            + moderate_short_flow_pts
            + supply_contraction_pts
            + inflection_bonus_pts
            + rs20_pts
            - fomo_penalty)
            .clamp(0.0, 100.0);

        bars.push(NativeBbV41BarPoint {
            bar_index: t,
            timestamp: adjusted_candles[t].timestamp,
            has_unadjusted_bar: matched_flags[t],
            physical_turnover_vnd: val_arr[t],
            physical_volume: vol_arr[t],
            delta_val_t2: delta_val2_arr[t],
            delta_vol_t2: delta_vol2_arr[t],
            norm_val_50: norm_val_arr[t],
            norm_vol_50: norm_vol_arr[t],
            raw_dm_step: raw_dm_arr[t],
            raw_ds_step: raw_ds_arr[t],
            scaled_dm_step: scaled_dm_arr[t],
            scaled_ds_step: scaled_ds_arr[t],
            tmc: tmc[t],
            tsc: tsc[t],
            tma20: tma20[t],
            tma50: tma50[t],
            bb_status,
            dm_03: dm_03_v[t],
            dm_05: dm_05_v[t],
            dm_10: dm_10_v[t],
            dm_20: dm_20_v[t],
            dm_50: dm_50_v[t],
            ds_03: ds_03_v[t],
            ds_05: ds_05_v[t],
            ds_10: ds_10_v[t],
            ds_20: ds_20_v[t],
            ds_50: ds_50_v[t],
            em_03: em03,
            em_05: em05,
            em_10: em10,
            em_20: em20,
            em_50: em50,
            z50_em_03: z50_03[t],
            z50_em_05: z50_05[t],
            z50_em_10: z50_10[t],
            z50_em_20: z50_20[t],
            z50_em_50: z50_50[t],
            dspi_v4,
            mpicp_v4,
            t_plus_absorption,
            supply_dryup_bull,
            stealth_accumulation,
            retail_fomo_veto,
            rs20_vs_vnindex_pct,
            signed_stars,
            tie_breaker_priority_score,
        });
    }

    let unadjusted_coverage_pct = (100.0 * (unadjusted_matched_bars as f64)) / (n as f64);
    NativeBbV41Series {
        methodology_version: NATIVE_BB_V41_METHODOLOGY_VERSION.to_owned(),
        demand_asymmetry: alpha_d,
        unadjusted_matched_bars,
        unadjusted_coverage_pct,
        bars,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::indicators::{compute_bollinger_slices, compute_rsi_slices};

    fn mk_dual_bar(
        day_idx: usize,
        adj_px: f64,
        split_mult: f64,
        open_r: f64,
        hi_r: f64,
        lo_r: f64,
        vol: f64,
    ) -> (Candle, Candle) {
        let ts = (16_000_i64 + day_idx as i64) * 86_400;
        let adj = Candle {
            timestamp: ts,
            date_label: format!("D{day_idx:04}"),
            open: adj_px * open_r,
            high: adj_px * hi_r,
            low: adj_px * lo_r,
            close: adj_px,
            volume: vol * split_mult,
        };
        let unadj_px = adj_px * split_mult;
        let unadj = Candle {
            timestamp: ts,
            date_label: format!("D{day_idx:04}"),
            open: unadj_px * open_r,
            high: unadj_px * hi_r,
            low: unadj_px * lo_r,
            close: unadj_px,
            volume: vol,
        };
        (adj, unadj)
    }

    #[test]
    fn test_native_bb_v41_30_cut_causal_prefix_and_crash_vs_dry_pullback_separation() {
        let n = 180_usize;
        let mut adj = Vec::with_capacity(n);
        let mut unadj = Vec::with_capacity(n);
        let mut px = 12_000.0_f64;

        for i in 0..n {
            // Simulate a 3:1 stock split at bar 90 (`1D splits` stays continuous while `1D unadjusted` drops 3x nominal price & triples share count)
            let split_mult = if i < 90 { 3.0 } else { 1.0 };
            if i == 110 {
                // FPT 2026-09-22-labeled "Tiết cung tăng giá" archetype:
                // Prior 2 bars had moderate volume (`1,100,000`); bar 110 advances +2.6% closing in top 1/3 (`pos >= 0.78`)
                // on sharply contracted physical share volume (`520,000` -> `ΔVol2 < 0`).
                px *= 1.026;
                let (mut a, mut u) = mk_dual_bar(i, px, split_mult, 0.978, 1.004, 0.974, 520_000.0);
                a.date_label = "FPT-2026-09-22-SYNTH".to_owned();
                u.date_label = "FPT-2026-09-22-SYNTH".to_owned();
                adj.push(a);
                unadj.push(u);
            } else if i == 108 || i == 109 {
                px *= 1.005;
                let (a, u) = mk_dual_bar(i, px, split_mult, 0.996, 1.006, 0.992, 1_100_000.0);
                adj.push(a);
                unadj.push(u);
            } else if i == 130 {
                // Quiet T+2.5 dry-volume pullback retest (-0.9% dip on 42% of normal volume, ΔVol2 < 0)
                px *= 0.991;
                let (a, u) = mk_dual_bar(i, px, split_mult, 1.007, 1.009, 0.995, 420_000.0);
                adj.push(a);
                unadj.push(u);
            } else if i == 148 || i == 149 {
                // Crash days 1 & 2 (-4.5% each on elevated volume 1,400,000)
                px *= 0.955;
                let (a, u) = mk_dual_bar(i, px, split_mult, 1.042, 1.045, 0.998, 1_400_000.0);
                adj.push(a);
                unadj.push(u);
            } else if i == 150 {
                // Crash day 3 surging distribution panic (-6.5% closing at session low on 3,600,000 volume!)
                px *= 0.935;
                let (a, u) = mk_dual_bar(i, px, split_mult, 1.064, 1.068, 0.999, 3_600_000.0);
                adj.push(a);
                unadj.push(u);
            } else {
                let drift = 1.0 + 0.002 + ((i as f64) * 0.19).sin() * 0.011;
                px *= drift;
                let vol = 1_000_000.0 + ((i % 7) as f64) * 45_000.0;
                let (a, u) = mk_dual_bar(i, px, split_mult, 0.994, 1.010, 0.989, vol);
                adj.push(a);
                unadj.push(u);
            }
        }

        // Drop 2 odd unadjusted bars to verify prefix-invariant missing-day fallback as well
        let unadj_with_gaps: Vec<Candle> = unadj
            .iter()
            .enumerate()
            .filter_map(|(idx, c)| (!matches!(idx, 77 | 123)).then_some(c.clone()))
            .collect();

        let full = compute_sumi_native_bb_v41(&adj, Some(&unadj_with_gaps));
        assert_eq!(full.bars.len(), n);
        assert_eq!(full.unadjusted_matched_bars, n - 2);

        // (1) 30-Cut Bit-Exact Causal Prefix Invariance across 30 evenly spaced cuts
        for cut_idx in 0..30 {
            let t_cut = 20 + (cut_idx * (n - 21)) / 29;
            let max_ts = adj[t_cut].timestamp;
            let unadj_prefix: Vec<Candle> = unadj_with_gaps
                .iter()
                .filter(|b| b.timestamp <= max_ts)
                .cloned()
                .collect();
            let sub = compute_sumi_native_bb_v41(&adj[..=t_cut], Some(&unadj_prefix));
            assert_eq!(sub.bars.len(), t_cut + 1);
            for k in 0..=t_cut {
                let a = &full.bars[k];
                let b = &sub.bars[k];
                assert_eq!(
                    a.tmc.to_bits(),
                    b.tmc.to_bits(),
                    "TMC drift at k={k}, cut={t_cut}"
                );
                assert_eq!(
                    a.tsc.to_bits(),
                    b.tsc.to_bits(),
                    "TSC drift at k={k}, cut={t_cut}"
                );
                assert_eq!(
                    a.em_03.to_bits(),
                    b.em_03.to_bits(),
                    "EM03 drift at k={k}, cut={t_cut}"
                );
                assert_eq!(
                    a.tie_breaker_priority_score.to_bits(),
                    b.tie_breaker_priority_score.to_bits(),
                    "Priority score drift at k={k}, cut={t_cut}"
                );
            }
        }

        // (2) "Tiết cung tăng giá" (`FPT 2026-09-22` archetype at bar 110): `dM > 0, dS < 0, EM03 > 0`
        let tiet_cung = &full.bars[110];
        assert!(
            tiet_cung.raw_dm_step > 0.0 && tiet_cung.raw_ds_step < 0.0 && tiet_cung.em_03 > 0.0,
            "Tiết cung tăng giá must have dM > 0, dS < 0, EM03 > 0; got dM={}, dS={}, EM03={}",
            tiet_cung.raw_dm_step,
            tiet_cung.raw_ds_step,
            tiet_cung.em_03
        );

        // (3) Crash day 3 surging vol (`bar 150`) vs dry-vol retest pullback (`bar 130`): `|dM_crash| >= 5x |dM_dry|`
        let dry_pb = &full.bars[130];
        let crash_d3 = &full.bars[150];
        assert!(crash_d3.raw_dm_step < 0.0 && dry_pb.raw_dm_step < 0.0);
        assert!(
            crash_d3.raw_dm_step.abs() >= 5.0 * dry_pb.raw_dm_step.abs(),
            "Crash day 3 |dM| ({:.4}) must be >= 5x dry pullback |dM| ({:.4})",
            crash_d3.raw_dm_step.abs(),
            dry_pb.raw_dm_step.abs()
        );
    }

    fn pearson_corr(xs: &[f64], ys: &[f64]) -> f64 {
        let n = xs.len().min(ys.len());
        let mx = xs[..n].iter().sum::<f64>() / (n as f64);
        let my = ys[..n].iter().sum::<f64>() / (n as f64);
        let mut num = 0.0_f64;
        let mut dx2 = 0.0_f64;
        let mut dy2 = 0.0_f64;
        for i in 0..n {
            let dx = xs[i] - mx;
            let dy = ys[i] - my;
            num += dx * dy;
            dx2 += dx * dx;
            dy2 += dy * dy;
        }
        let den = (dx2 * dy2).sqrt();
        if den <= 1.0e-12 { 0.0 } else { num / den }
    }

    #[test]
    fn test_native_bb_v41_orthogonality_and_fomo_veto() {
        // Multi-regime 900-bar series where price oscillations and physical volume expansion/contraction vary independently,
        // followed by an extreme 10-bar retail FOMO volume+price blow-off climax at the end (`mpicp_v4 >= 82.0`).
        let n = 920_usize;
        let mut adj = Vec::with_capacity(n);
        let mut unadj = Vec::with_capacity(n);
        let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next_u = || -> f64 {
            state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^= z >> 31;
            ((z >> 11) as f64) / ((1_u64 << 53) as f64)
        };

        let mut px = 25_000.0_f64;
        for i in 0..n {
            let (ret, vol, close_pos) = if i >= 905 {
                // Extreme retail FOMO blow-off: +4.8%/day on 4.8x volume closing near highs -> MPICP_v4 >= 82
                (0.048, 4_800_000.0, 0.92)
            } else if (400..430).contains(&i) {
                // Quiet stealth accumulation shelf (< 10% span, low supply, gentle upward absorption)
                (
                    0.0025 * if i % 3 == 0 { -0.5 } else { 1.0 },
                    560_000.0,
                    0.76,
                )
            } else {
                let r = (next_u() - 0.495) * 0.048 + ((i as f64) * 0.09).sin() * 0.008;
                // Independent volume shocks decoupled from price return direction
                let v_mult = 0.35 + 2.1 * next_u();
                let pos = (0.15 + 0.75 * next_u()).clamp(0.05, 0.95);
                (r, 1_000_000.0 * v_mult, pos)
            };
            let prev_px = px;
            px = (px * (1.0 + ret)).max(5_000.0);
            let span = (px * 0.024).max((px - prev_px).abs() * 1.15);
            let low = px - close_pos * span;
            let high = low + span;
            let open = if ret >= 0.0 {
                (low + 0.25 * span).min(px)
            } else {
                (low + 0.75 * span).max(px)
            };
            let ts = (15_000_i64 + i as i64) * 86_400;
            let bar = Candle {
                timestamp: ts,
                date_label: format!("B{i:04}"),
                open,
                high,
                low,
                close: px,
                volume: vol,
            };
            adj.push(bar.clone());
            unadj.push(bar);
        }

        let nb = compute_sumi_native_bb_v41(&adj, Some(&unadj));
        let closes: Vec<f64> = adj.iter().map(|c| c.close).collect();
        let rsi14 = compute_rsi_slices(&closes, 14);
        let bb20 = compute_bollinger_slices(&closes, 20, 2.0);

        let mut em03_v = Vec::new();
        let mut dry_v = Vec::new();
        let mut stealth_v = Vec::new();
        let mut rsi_v = Vec::new();
        let mut bbz_v = Vec::new();

        for i in 60..900 {
            if let (Some(r), Some(mid), Some(up)) = (rsi14[i], bb20.middle[i], bb20.upper[i]) {
                let sd = ((up - mid) / 2.0).max(1.0e-9);
                em03_v.push(nb.bars[i].em_03);
                dry_v.push(if nb.bars[i].supply_dryup_bull {
                    1.0
                } else {
                    0.0
                });
                stealth_v.push(if nb.bars[i].stealth_accumulation {
                    1.0
                } else {
                    0.0
                });
                rsi_v.push(r);
                bbz_v.push((closes[i] - mid) / sd);
            }
        }

        for (label, series) in [
            ("em_03", &em03_v),
            ("supply_dryup_bull", &dry_v),
            ("stealth_accumulation", &stealth_v),
        ] {
            let r_rsi = pearson_corr(series, &rsi_v).abs();
            let r_bbz = pearson_corr(series, &bbz_v).abs();
            assert!(
                r_rsi < 0.40 && r_bbz < 0.40,
                "{label} must remain orthogonal |r| < 0.40 vs RSI14 ({r_rsi:.4}) and BB20_Z ({r_bbz:.4})"
            );
        }

        // Verify extreme retail FOMO blow-off (`mpicp_v4 >= 82.0`) activates `retail_fomo_veto`
        let fomo_tail = &nb.bars[906..n];
        assert!(
            fomo_tail
                .iter()
                .any(|b| b.mpicp_v4 >= 82.0 && b.retail_fomo_veto),
            "Expected mpicp_v4 >= 82.0 to activate retail_fomo_veto in FOMO climax window"
        );
        for b in &nb.bars {
            assert_eq!(
                b.retail_fomo_veto,
                b.mpicp_v4 >= NATIVE_BB_V41_FOMO_VETO_MPICP
            );
        }
    }

    #[test]
    fn test_native_bb_v41_qmv_aligned_priority_monotonicity_and_rs20_30_cut() {
        let n = 120_usize;
        let mut vni = Vec::with_capacity(n);
        let mut bull_stock = Vec::with_capacity(n);
        let mut weak_stock = Vec::with_capacity(n);

        let mut p_vni = 1_200.0_f64;
        let mut p_bull = 30_000.0_f64;
        let mut p_weak = 30_000.0_f64;

        for i in 0..n {
            let ts = (18_500_i64 + i as i64) * 86_400;
            p_vni *= 1.001;
            vni.push(Candle {
                timestamp: ts,
                date_label: format!("V{i:03}"),
                open: p_vni * 0.998,
                high: p_vni * 1.004,
                low: p_vni * 0.996,
                close: p_vni,
                volume: 500_000_000.0,
            });

            // Bull leader: steady gentle uptrend outperforming VNINDEX, closing in top 1/3 on contracted supply
            let bull_vol = if i >= 95 { 620_000.0 } else { 1_000_000.0 };
            p_bull *= if i >= 95 { 1.009 } else { 1.003 };
            bull_stock.push(Candle {
                timestamp: ts,
                date_label: format!("B{i:03}"),
                open: p_bull * 0.993,
                high: p_bull * 1.002,
                low: p_bull * 0.990,
                close: p_bull,
                volume: bull_vol,
            });

            // Weak distribution laggard: falling below VNINDEX on expanding sell volume closing in bottom 1/3
            let weak_vol = if i >= 95 { 1_750_000.0 } else { 1_000_000.0 };
            p_weak *= if i >= 95 { 0.988 } else { 0.998 };
            weak_stock.push(Candle {
                timestamp: ts,
                date_label: format!("W{i:03}"),
                open: p_weak * 1.008,
                high: p_weak * 1.010,
                low: p_weak * 0.998,
                close: p_weak,
                volume: weak_vol,
            });
        }

        let bull_bb = compute_sumi_native_bb_v41_with_benchmark(
            &bull_stock,
            Some(&bull_stock),
            Some(&vni),
            NATIVE_BB_V41_ALPHA_DEMAND,
        );
        let weak_bb = compute_sumi_native_bb_v41_with_benchmark(
            &weak_stock,
            Some(&weak_stock),
            Some(&vni),
            NATIVE_BB_V41_ALPHA_DEMAND,
        );

        // 30-Cut Bit-Exact Prefix Invariance WITH VNINDEX RS(20) benchmark
        for cut_idx in 0..30 {
            let t_cut = 25 + (cut_idx * (n - 26)) / 29;
            let sub = compute_sumi_native_bb_v41_with_benchmark(
                &bull_stock[..=t_cut],
                Some(&bull_stock[..=t_cut]),
                Some(&vni[..=t_cut]),
                NATIVE_BB_V41_ALPHA_DEMAND,
            );
            for k in 0..=t_cut {
                assert_eq!(
                    bull_bb.bars[k].rs20_vs_vnindex_pct.to_bits(),
                    sub.bars[k].rs20_vs_vnindex_pct.to_bits()
                );
                assert_eq!(
                    bull_bb.bars[k].tie_breaker_priority_score.to_bits(),
                    sub.bars[k].tie_breaker_priority_score.to_bits()
                );
            }
        }

        let b_last = bull_bb.bars.last().unwrap();
        let w_last = weak_bb.bars.last().unwrap();
        assert_eq!(b_last.bb_status, QmvBbStatus::TienKhoe);
        assert_eq!(w_last.bb_status, QmvBbStatus::TienYeu);
        assert!(b_last.rs20_vs_vnindex_pct > 5.0 && w_last.rs20_vs_vnindex_pct < -5.0);
        assert!(b_last.passes_tier1_flow_gate());
        assert!(!w_last.passes_tier1_flow_gate());
        assert!(
            b_last.tie_breaker_priority_score > w_last.tie_breaker_priority_score + 35.0,
            "QMV-aligned bull leader ({:.2}) must outscore weak distribution stock ({:.2}) by > 35 pts",
            b_last.tie_breaker_priority_score,
            w_last.tie_breaker_priority_score
        );

        // Strict AND gate checks on synthetic bar points
        let mut synth = *b_last;
        synth.bb_status = QmvBbStatus::TienYeu;
        synth.em_03 = 1.5;
        assert!(
            !synth.passes_tier1_flow_gate(),
            "TienYeu must fail strict AND gate even if em_03 > 0"
        );
        synth.bb_status = QmvBbStatus::TienKhoe;
        synth.em_03 = -0.12;
        assert!(
            !synth.passes_tier1_flow_gate(),
            "Net T+3 outflow < -0.05 must fail strict AND gate"
        );
        synth.em_03 = 0.5;
        synth.retail_fomo_veto = true;
        assert!(
            !synth.passes_tier1_flow_gate(),
            "Retail FOMO veto must fail strict AND gate"
        );
    }
}
