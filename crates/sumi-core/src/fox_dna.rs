//! `FoxDnaProfiler` & Unified `QMV × Medio × Nukida` 6-Step Co-Pilot Diagnosis (`Milestone M2`).
//!
//! Pure `f64`/`i64`, `wasm32-unknown-unknown`-compatible behavioral profiler computing:
//! - Behavioral Tier (`DT1`, `DT2`, `DT3`, `Trà đá < 10k`, or `Bo cung / Quay tay`).
//! - Asymmetric $\beta^+$ (upside) & $\beta^-$ (downside) vs `VNINDEX`.
//! - Empirical `T+3` True Breakout rate vs `T+3` Bull-Trap rate.
//! - Historical `Max R (MFE)` distribution -> `Optimal Fixed R` target (`Chuẩn thống kê Nukida`).
//! - Best-fitting Dynamic Support `MA` (`MA10 / MA20 / MA50`) & Oscillator (`RSI / CCI / MACD`).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::backtest::PitFundamentalObs;
use crate::data::{Timeframe, aggregate_ohlcv, days_from_civil};
use crate::indicators::moving_averages::{compute_ema_slices, compute_sma_slices};
use crate::indicators::native_bb_v4::{
    NATIVE_BB_V41_ALPHA_DEMAND, NativeBbV41Series, compute_sumi_native_bb_v41_with_benchmark,
};
use crate::indicators::oscillators::{compute_atr, compute_macd_slices, compute_rsi_slices};
use crate::indicators::pa_medio::{
    MedioStructureBarPoint, MedioTrendState, compute_pa_medio_structure,
};
use crate::indicators::pa_nukida::{Nukida123BoBarPoint, NukidaDirection, compute_pa_nukida_123bo};
use crate::indicators::patterns::{CandleGeometry, compute_qmv_vn_candles};
use crate::indicators::proxy_bb::{
    QmvBlackboxBarV2, QmvProxyReliabilityTier, compute_qmv_blackbox_v2_for_symbol,
};
use crate::indicators::qmv_cycle::{QmvCycleBarPoint, QmvCycleNode, compute_qmv_smart_money_cycle};
use crate::indicators::qmv_regime_div::{QmvRegimeDivBarPoint, compute_qmv_regime_ribbon_div};
use crate::indicators::qmv_vpa::{QmvVpaBarPoint, QmvVpaRegimeState, compute_qmv_merged_vpa};
use crate::indicators::qmv_zones::{QmvZoneBarPoint, compute_qmv_zone_3touch};
use crate::indicators::sumi_v4_signature::{
    SumiV4BbProvenance, SumiV4BuySignalKind, SumiV4ExitSignalKind, SumiV4PricePlane,
    SumiV4SignatureBarPoint, compute_sumi_v4_signature_last_bar_from_precomputed,
};
use crate::indicators::volume_profile::compute_causal_rolling_vp60_at;
use crate::model::Candle;
use crate::scanner::qmv_breadth::MarketExposureCeiling;
use crate::scanner::qmv_universe::{
    QmvMoneyTier, QmvSector, QmvSectorGroup, lookup_qmv_profile, resolve_vn_sector_and_group,
};

/// Behavioral personality archetype of an instrument (`Hồ sơ Tính nết Cáo — Fox DNA`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FoxBehavioralClass {
    Dt1InstitutionalLeader,
    #[default]
    Dt2SwingMidcap,
    Dt3SpeculativeHighBeta,
    TraDaPennyUnder10k,
    BoCungManipulated,
}

impl FoxBehavioralClass {
    #[inline]
    #[must_use]
    pub const fn label_vi(self) -> &'static str {
        match self {
            Self::Dt1InstitutionalLeader => {
                "DT1 · Cáo Tổ Chức Dẫn Dắt (Đánh Nền & Pullback MA20/50)"
            }
            Self::Dt2SwingMidcap => "DT2 · Midcap Tăng Trưởng Đúng Nhịp Sóng",
            Self::Dt3SpeculativeHighBeta => "DT3 · Đầu Cơ Beta Cao (Nhạy Đua Lệnh / Nhanh Xả)",
            Self::TraDaPennyUnder10k => "Trà Đá Vỉa Hè (< 10.000đ — Bắt Buộc Kiểm Cổng Không Chết)",
            Self::BoCungManipulated => {
                "Bo Cung / Quay Tay Thanh Khoản Đều Nhân Tạo (Cảnh Báo Tránh!)"
            }
        }
    }
}

/// Complete causal `Fox DNA` behavioral profile computed up to the last bar of `candles`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FoxDnaProfile {
    pub behavioral_class: FoxBehavioralClass,
    pub behavioral_label_vi: String,
    pub is_bo_cung_manipulated: bool,
    pub is_tra_da_under_10k: bool,
    pub volume_cv_30: f64,
    pub upside_beta: f64,
    pub downside_beta: f64,
    pub breakout_sample_count: usize,
    pub true_breakout_t3_rate_pct: f64,
    pub bull_trap_t3_rate_pct: f64,
    pub spring_win_rate_pct: f64,
    pub ato_paint_rate_pct: f64,
    pub optimal_fixed_r: f64,
    pub expected_r_at_optimal: f64,
    pub best_respecting_ma: u16,
    pub best_oscillator: String,
    pub recommended_playbooks: Vec<String>,
    #[serde(default)]
    pub sector_code: Option<String>,
    #[serde(default)]
    pub money_tier_code: Option<String>,
}

/// Normalizes a Unix timestamp (either seconds or milliseconds) into a UTC civil day index (`timestamp_sec / 86_400`).
#[inline]
fn candle_utc_civil_day(ts: i64) -> i64 {
    let ts_sec = if ts.abs() > 100_000_000_000 {
        ts.div_euclid(1_000)
    } else {
        ts
    };
    ts_sec.div_euclid(86_400)
}

/// Returns `true` when `symbol_opt` refers to a market index or T+0 derivatives/crypto contract
/// (which can have steady aggregate liquidity and must NEVER be flagged as `Bo cung / Quay tay`).
#[inline]
fn is_index_or_derivatives_symbol(symbol_opt: Option<&str>) -> bool {
    let Some(raw) = symbol_opt else {
        return false;
    };
    let upper = raw.trim().to_ascii_uppercase();
    if upper.starts_with("BINANCE:") || upper.starts_with("OKX:") || upper.starts_with("BYBIT:") {
        return true;
    }
    let sym = upper.split(':').next_back().unwrap_or(&upper);
    matches!(
        sym,
        "VNINDEX"
            | "VN30"
            | "VNXALL"
            | "VN100"
            | "VNX50"
            | "VNMID"
            | "VNSML"
            | "VNFINLEAD"
            | "VNDIAMOND"
            | "HNXINDEX"
            | "HNX30"
            | "UPCOMINDEX"
            | "UPINDEX"
            | "SPX"
            | "NDX"
            | "DJI"
            | "DXY"
    ) || sym.starts_with("VN30F")
        || sym.starts_with("VN100F")
}

/// Per-bar causal behavioral DNA snapshot (`Sumi v4` $O(N)$ rolling stock profiler).
///
/// Guaranteed `100%` free of static 2026 `lookup_qmv_profile` or `empirical_stock_dna_v1.jsonl`
/// lookahead: every field at bar `t` is computed strictly from bars `<= t`, and `bull_trap_t3_rate_pct`
/// counts only prior 20-bar breakouts `k` whose `T+3` settlement bar has already closed (`k + 3 <= t`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CausalStockDnaBarPoint {
    pub bar_index: usize,
    pub timestamp: i64,
    /// `true` when 30-bar rolling volume/wick painting (`Bo cung / Quay tay`) is detected at `<= t`.
    pub is_bo_cung: bool,
    /// 30-bar rolling volume coefficient of variation (`std / mean`).
    pub volume_cv_30: f64,
    /// 500-day rolling upside beta (`VNINDEX` daily return `> +0.05%`) aligned by UTC civil day (`<= t`).
    pub upside_beta: f64,
    /// 500-day rolling downside beta (`VNINDEX` daily return `< -0.05%`) aligned by UTC civil day (`<= t`).
    pub downside_beta: f64,
    /// Number of completed 20-bar breakouts `k` with `k + 3 <= t`.
    pub breakout_sample_count: usize,
    /// Percentage of completed 20-bar breakouts (`k + 3 <= t`) where `Close[k + 3] >= Close[k]`.
    pub true_breakout_t3_rate_pct: f64,
    /// Percentage of completed 20-bar breakouts (`k + 3 <= t`) failing below `Close[k]` at `T+3`.
    pub bull_trap_t3_rate_pct: f64,
}

impl Default for CausalStockDnaBarPoint {
    fn default() -> Self {
        Self {
            bar_index: 0,
            timestamp: 0,
            is_bo_cung: false,
            volume_cv_30: 1.0,
            upside_beta: 1.0,
            downside_beta: 1.0,
            breakout_sample_count: 0,
            true_breakout_t3_rate_pct: 50.0,
            bull_trap_t3_rate_pct: 50.0,
        }
    }
}

/// Computes `CausalStockDnaBarPoint` for every bar `0..candles.len()` in strict $O(N)$ linear time
/// (`30-Cut Bit-Exact` prefix-invariant, zero static 2026 lookup).
#[must_use]
pub fn compute_causal_stock_dna_series(
    symbol_opt: Option<&str>,
    candles: &[Candle],
    vnindex_candles: Option<&[Candle]>,
) -> Vec<CausalStockDnaBarPoint> {
    let n = candles.len();
    if n == 0 {
        return Vec::new();
    }
    let idx_or_deriv = is_index_or_derivatives_symbol(symbol_opt);

    // 1. Prefix sums for 30-bar rolling `Bo cung` volume/wick painting (`O(1)` per bar, exact prefix invariance)
    let mut p_vol = vec![0.0_f64; n + 1];
    let mut p_vol2 = vec![0.0_f64; n + 1];
    let mut p_sym = vec![0_usize; n + 1];
    let mut p_peg = vec![0_usize; n + 1];

    for t in 0..n {
        let c = &candles[t];
        let v = if c.volume.is_finite() {
            c.volume.max(0.0)
        } else {
            0.0
        };
        let rng = (c.high - c.low).max(1.0e-9);
        let body = (c.close - c.open).abs();
        let sym_wick = usize::from(
            body / rng < 0.25
                && ((c.high - c.body_top()) - (c.body_bottom() - c.low)).abs() / rng < 0.20,
        );
        let pegged = if t >= 1 {
            let prev_c = candles[t - 1].close.max(1.0e-9);
            let chg_pct = ((c.close - prev_c).abs() / prev_c) * 100.0;
            usize::from(chg_pct <= 0.28)
        } else {
            0
        };
        p_vol[t + 1] = p_vol[t] + v;
        p_vol2[t + 1] = p_vol2[t] + v * v;
        p_sym[t + 1] = p_sym[t] + sym_wick;
        p_peg[t + 1] = p_peg[t] + pegged;
    }

    // 2. Prefix sums for 500-bar rolling asymmetric Upside/Downside Beta vs VNINDEX aligned by UTC civil day
    let mut p_up_num = vec![0.0_f64; n + 1];
    let mut p_up_den = vec![0.0_f64; n + 1];
    let mut p_dn_num = vec![0.0_f64; n + 1];
    let mut p_dn_den = vec![0.0_f64; n + 1];

    if let Some(bench) = vnindex_candles.filter(|b| !b.is_empty()) {
        let mut bench_by_day: HashMap<i64, f64> = HashMap::with_capacity(bench.len());
        for b in bench {
            if b.close.is_finite() && b.close > 0.0 {
                bench_by_day.insert(candle_utc_civil_day(b.timestamp), b.close);
            }
        }
        let mut last_aligned: Option<(i64, f64, f64)> = None;
        for t in 0..n {
            let mut u_num = 0.0_f64;
            let mut u_den = 0.0_f64;
            let mut d_num = 0.0_f64;
            let mut d_den = 0.0_f64;

            let c = &candles[t];
            if c.close.is_finite() && c.close > 0.0 {
                let day = candle_utc_civil_day(c.timestamp);
                if let Some(&b_close) = bench_by_day.get(&day) {
                    if let Some((d0, s0, b0)) = last_aligned
                        && day > d0
                        && day - d0 <= 12
                        && s0 > 0.0
                        && b0 > 0.0
                    {
                        let rs = (c.close - s0) / s0;
                        let rb = (b_close - b0) / b0;
                        if rb > 0.0005 {
                            u_num = rs * rb;
                            u_den = rb * rb;
                        } else if rb < -0.0005 {
                            d_num = rs * rb;
                            d_den = rb * rb;
                        }
                    }
                    last_aligned = Some((day, c.close, b_close));
                }
            }
            p_up_num[t + 1] = p_up_num[t] + u_num;
            p_up_den[t + 1] = p_up_den[t] + u_den;
            p_dn_num[t + 1] = p_dn_num[t] + d_num;
            p_dn_den[t + 1] = p_dn_den[t] + d_den;
        }
    }

    // 3. Causal 20-bar breakout flags (`is_bo[k]` depends strictly on `candles[k-20..=k]`)
    let mut is_bo = vec![false; n];
    for k in 20..n {
        let hi20 = candles[k - 20..k]
            .iter()
            .fold(f64::NEG_INFINITY, |a, b| a.max(b.high));
        if hi20.is_finite() && candles[k].close > hi20 && candles[k - 1].close <= hi20 {
            is_bo[k] = true;
        }
    }

    let mut out = Vec::with_capacity(n);
    let mut bo_total = 0_usize;
    let mut bo_true_t3 = 0_usize;

    for t in 0..n {
        // Strictly observe breakout `k` ONLY once `k + 3 <= t` (`k = t - 3`)!
        if t >= 23 {
            let k = t - 3;
            if is_bo[k] {
                bo_total += 1;
                if candles[t].close >= candles[k].close {
                    bo_true_t3 += 1;
                }
            }
        }

        let (is_bo_cung, volume_cv_30) = if t >= 29 {
            let w0 = t - 29;
            let sum_v = p_vol[t + 1] - p_vol[w0];
            let mean = sum_v / 30.0;
            if mean <= 1.0 {
                (false, 1.0)
            } else {
                let sum_v2 = p_vol2[t + 1] - p_vol2[w0];
                let var = ((sum_v2 / 30.0) - mean * mean).max(0.0);
                let cv = var.sqrt() / mean;
                let sym_cnt = p_sym[t + 1] - p_sym[w0];
                let peg_cnt = p_peg[t + 1] - p_peg[w0 + 1];
                let bc = !idx_or_deriv
                    && (cv < 0.08
                        || (cv < 0.18 && (peg_cnt >= 10 || sym_cnt >= 6))
                        || (cv < 0.24 && sym_cnt >= 10));
                (bc, cv)
            }
        } else {
            (false, 1.0)
        };

        let beta_w0 = (t + 1).saturating_sub(500);
        let up_den = p_up_den[t + 1] - p_up_den[beta_w0];
        let dn_den = p_dn_den[t + 1] - p_dn_den[beta_w0];
        let upside_beta = if up_den > 1.0e-9 {
            ((p_up_num[t + 1] - p_up_num[beta_w0]) / up_den).clamp(0.1, 3.5)
        } else {
            1.0
        };
        let downside_beta = if dn_den > 1.0e-9 {
            ((p_dn_num[t + 1] - p_dn_num[beta_w0]) / dn_den).clamp(0.1, 3.5)
        } else {
            1.0
        };

        let true_breakout_t3_rate_pct = if bo_total > 0 {
            (100.0 * (bo_true_t3 as f64) / (bo_total as f64)).clamp(0.0, 100.0)
        } else {
            50.0
        };
        let bull_trap_t3_rate_pct = 100.0 - true_breakout_t3_rate_pct;

        out.push(CausalStockDnaBarPoint {
            bar_index: t,
            timestamp: candles[t].timestamp,
            is_bo_cung,
            volume_cv_30,
            upside_beta,
            downside_beta,
            breakout_sample_count: bo_total,
            true_breakout_t3_rate_pct,
            bull_trap_t3_rate_pct,
        });
    }

    out
}

/// Detects artificial `Bo cung / Quay tay` volume-painting (`CV_30(Volume) < 0.18` combined with
/// pegged closes or symmetric painted wicks).
#[must_use]
pub fn detect_bo_cung_volume_painting(candles: &[Candle]) -> (bool, f64) {
    let n = candles.len();
    if n < 30 {
        return (false, 1.0);
    }
    let slice = &candles[n - 30..];
    let vols: Vec<f64> = slice
        .iter()
        .map(|c| {
            if c.volume.is_finite() {
                c.volume.max(0.0)
            } else {
                0.0
            }
        })
        .collect();
    let mean = vols.iter().sum::<f64>() / 30.0;
    if mean <= 1.0 {
        return (false, 1.0);
    }
    let var = vols
        .iter()
        .map(|v| {
            let d = *v - mean;
            d * d
        })
        .sum::<f64>()
        / 30.0;
    let cv = var.sqrt() / mean;

    let symmetric_wick_bars = slice
        .iter()
        .filter(|c| {
            let rng = (c.high - c.low).max(1.0e-9);
            let body = (c.close - c.open).abs();
            body / rng < 0.25
                && ((c.high - c.body_top()) - (c.body_bottom() - c.low)).abs() / rng < 0.20
        })
        .count();

    let mut pegged_close_bars = 0_usize;
    for pair in slice.windows(2) {
        let prev_c = pair[0].close.max(1.0e-9);
        let chg_pct = ((pair[1].close - prev_c).abs() / prev_c) * 100.0;
        if chg_pct <= 0.28 {
            pegged_close_bars += 1;
        }
    }

    let is_bo_cung = cv < 0.08
        || (cv < 0.18 && (pegged_close_bars >= 10 || symmetric_wick_bars >= 6))
        || (cv < 0.24 && symmetric_wick_bars >= 10);
    (is_bo_cung, cv)
}

/// Computes `FoxDnaProfile` strictly causally over `candles` (`<= cutoff`).
#[must_use]
pub fn compute_fox_dna_profile(
    candles: &[Candle],
    vnindex_candles: Option<&[Candle]>,
    unadjusted_close_vnd: Option<f64>,
    venue_limit_pct: f64,
) -> FoxDnaProfile {
    compute_fox_dna_profile_for_symbol(
        None,
        candles,
        vnindex_candles,
        unadjusted_close_vnd,
        venue_limit_pct,
        None,
    )
}

/// Computes `FoxDnaProfile` strictly causally with optional known symbol & Yumeko `division_current`
/// money-tier taxonomy (`FIX-02`: civil-day aligned Beta + `qmv_universe`/`division_current` priority).
#[must_use]
pub fn compute_fox_dna_profile_for_symbol(
    symbol_opt: Option<&str>,
    candles: &[Candle],
    vnindex_candles: Option<&[Candle]>,
    unadjusted_close_vnd: Option<f64>,
    venue_limit_pct: f64,
    known_money_tier: Option<QmvMoneyTier>,
) -> FoxDnaProfile {
    compute_fox_dna_profile_with_taxonomy(
        symbol_opt,
        candles,
        vnindex_candles,
        unadjusted_close_vnd,
        venue_limit_pct,
        known_money_tier,
        None,
    )
}

/// Computes `FoxDnaProfile` with explicit Point-in-Time `known_money_tier` and structural `known_sector`
/// (`Upg-5b`). When `symbol_opt.is_none()` (Blind Drill / `SUMI_BLIND_LOCK=1`), `sector_code` is strictly
/// masked to `None` to prevent identity leakage.
#[must_use]
pub fn compute_fox_dna_profile_with_taxonomy(
    symbol_opt: Option<&str>,
    candles: &[Candle],
    vnindex_candles: Option<&[Candle]>,
    unadjusted_close_vnd: Option<f64>,
    venue_limit_pct: f64,
    known_money_tier: Option<QmvMoneyTier>,
    known_sector: Option<QmvSector>,
) -> FoxDnaProfile {
    compute_fox_dna_profile_inner(
        symbol_opt,
        candles,
        vnindex_candles,
        unadjusted_close_vnd,
        venue_limit_pct,
        known_money_tier,
        known_sector,
        None,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn compute_fox_dna_profile_inner(
    symbol_opt: Option<&str>,
    candles: &[Candle],
    vnindex_candles: Option<&[Candle]>,
    unadjusted_close_vnd: Option<f64>,
    venue_limit_pct: f64,
    known_money_tier: Option<QmvMoneyTier>,
    known_sector: Option<QmvSector>,
    pre_atr14: Option<&[Option<f64>]>,
    pre_vpa: Option<&[QmvVpaBarPoint]>,
) -> FoxDnaProfile {
    let qmv_prof = if known_money_tier.is_some() {
        None
    } else {
        symbol_opt.and_then(lookup_qmv_profile)
    };
    let resolved_tier = known_money_tier.or_else(|| qmv_prof.map(|p| p.money_tier));
    let sector_code = if symbol_opt.is_none() {
        None
    } else if let Some(sec) = known_sector.filter(|s| *s != QmvSector::MarketIndex) {
        Some(sec.code().to_owned())
    } else {
        qmv_prof.map(|p| p.sector.code().to_owned())
    };

    let n = candles.len();
    if n < 25 {
        let fallback_class = match resolved_tier {
            Some(QmvMoneyTier::Dt1) => FoxBehavioralClass::Dt1InstitutionalLeader,
            Some(QmvMoneyTier::Dt3) => FoxBehavioralClass::Dt3SpeculativeHighBeta,
            _ => FoxBehavioralClass::Dt2SwingMidcap,
        };
        return FoxDnaProfile {
            behavioral_class: fallback_class,
            behavioral_label_vi: fallback_class.label_vi().to_owned(),
            is_bo_cung_manipulated: false,
            is_tra_da_under_10k: false,
            volume_cv_30: 0.5,
            upside_beta: 1.0,
            downside_beta: 1.0,
            breakout_sample_count: 0,
            true_breakout_t3_rate_pct: 50.0,
            bull_trap_t3_rate_pct: 50.0,
            spring_win_rate_pct: 50.0,
            ato_paint_rate_pct: 0.0,
            optimal_fixed_r: 2.0,
            expected_r_at_optimal: 0.35,
            best_respecting_ma: 20,
            best_oscillator: "RSI(14)".to_owned(),
            recommended_playbooks: vec!["SUMI_V4".to_owned(), "S8".to_owned(), "S3".to_owned()],
            sector_code,
            money_tier_code: resolved_tier.map(|t| t.code().to_owned()),
        };
    }

    let idx_or_deriv = is_index_or_derivatives_symbol(symbol_opt)
        || resolved_tier == Some(QmvMoneyTier::IndexOrOther);
    let (raw_bo_cung, cv_30) = detect_bo_cung_volume_painting(candles);
    let is_bo_cung = !idx_or_deriv && raw_bo_cung;
    let last_close = unadjusted_close_vnd.unwrap_or(candles[n - 1].close);
    let is_tra_da =
        !idx_or_deriv && last_close > 0.0 && last_close < 10_000.0 && venue_limit_pct > 0.0;

    // Asymmetric Upside/Downside Beta vs VNINDEX strictly aligned by UTC civil trading day!
    let mut up_num = 0.0_f64;
    let mut up_den = 0.0_f64;
    let mut dn_num = 0.0_f64;
    let mut dn_den = 0.0_f64;
    if let Some(bench) = vnindex_candles.filter(|b| b.len() >= 25) {
        let mut bench_by_day: HashMap<i64, f64> = HashMap::with_capacity(bench.len());
        for b in bench {
            if b.close.is_finite() && b.close > 0.0 {
                bench_by_day.insert(candle_utc_civil_day(b.timestamp), b.close);
            }
        }
        let mut aligned: Vec<(i64, f64, f64)> = Vec::with_capacity(n.min(bench.len()));
        for c in candles {
            if !c.close.is_finite() || c.close <= 0.0 {
                continue;
            }
            let day = candle_utc_civil_day(c.timestamp);
            if let Some(&b_close) = bench_by_day.get(&day) {
                if let Some(last) = aligned.last_mut()
                    && last.0 == day
                {
                    last.1 = c.close;
                    last.2 = b_close;
                } else {
                    aligned.push((day, c.close, b_close));
                }
            }
        }
        // Use trailing up to 1,000 aligned trading days (~4-year bull-bear cycle) for robust Beta
        let start = aligned.len().saturating_sub(1_000);
        let tail = &aligned[start..];
        for pair in tail.windows(2) {
            let (d0, s0, b0) = pair[0];
            let (d1, s1, b1) = pair[1];
            if d1 <= d0 || d1 - d0 > 12 || s0 <= 0.0 || b0 <= 0.0 {
                continue;
            }
            let rs = (s1 - s0) / s0;
            let rb = (b1 - b0) / b0;
            if rb > 0.0005 {
                up_num += rs * rb;
                up_den += rb * rb;
            } else if rb < -0.0005 {
                dn_num += rs * rb;
                dn_den += rb * rb;
            }
        }
    }
    let upside_beta = if up_den > 1.0e-9 {
        (up_num / up_den).clamp(0.1, 3.5)
    } else {
        1.0
    };
    let downside_beta = if dn_den > 1.0e-9 {
        (dn_num / dn_den).clamp(0.1, 3.5)
    } else {
        1.0
    };

    // Empirical T+3 Breakout vs Bull-Trap rate & MFE distribution (`t + 3 <= n - 1` strictly causal!)
    let owned_atr14;
    let atr14: &[Option<f64>] = match pre_atr14 {
        Some(a) if a.len() >= n => &a[..n],
        _ => {
            owned_atr14 = compute_atr(candles, 14);
            &owned_atr14
        }
    };
    let mut bo_total = 0_usize;
    let mut bo_true_t3 = 0_usize;
    let mut mfe_samples: Vec<f64> = Vec::new();

    if n > 28 {
        for t in 20..(n - 8) {
            let hi20 = candles[t - 20..t]
                .iter()
                .fold(f64::NEG_INFINITY, |a, b| a.max(b.high));
            if candles[t].close > hi20 && candles[t - 1].close <= hi20 {
                bo_total += 1;
                if candles[t + 3].close >= candles[t].close {
                    bo_true_t3 += 1;
                }
                let entry = candles[t + 1].open.max(1.0e-9);
                let risk = atr14[t].unwrap_or(entry * 0.03).max(entry * 0.01);
                let sl = entry - 1.2 * risk;
                let one_r = (entry - sl).max(1.0e-9);
                let mut max_r = 0.0_f64;
                for f in &candles[t + 1..(t + 16).min(n)] {
                    if f.low <= sl {
                        break;
                    }
                    let r_now = ((f.high - entry) / one_r).clamp(0.0, 10.0);
                    max_r = max_r.max(r_now);
                }
                mfe_samples.push(max_r);
            }
        }
    }

    let true_breakout_t3_rate_pct = if bo_total > 0 {
        (100.0 * (bo_true_t3 as f64) / (bo_total as f64)).clamp(0.0, 100.0)
    } else {
        50.0
    };
    let bull_trap_t3_rate_pct = 100.0 - true_breakout_t3_rate_pct;

    // Optimal Fixed R per Nukida Lesson 24 (`Maximize R * P(MFE >= R) - (1 - P(MFE >= R))`)
    let mut optimal_fixed_r = 2.0_f64;
    let mut best_ev = -1.0_f64;
    if !mfe_samples.is_empty() {
        for cand_r in [1.5_f64, 2.0, 2.5, 3.0, 3.5, 4.0, 5.0] {
            let hits = mfe_samples.iter().filter(|&&m| m >= cand_r).count();
            let p_win = (hits as f64) / (mfe_samples.len() as f64);
            let ev = p_win * cand_r - (1.0 - p_win);
            if ev > best_ev {
                best_ev = ev;
                optimal_fixed_r = cand_r;
            }
        }
    }
    let expected_r_at_optimal = if best_ev > -0.99 { best_ev } else { 0.25 };

    // Spring win rate & ATO paint rate
    let owned_vpa;
    let vpa: &[QmvVpaBarPoint] = match pre_vpa {
        Some(v) if v.len() >= n => &v[..n],
        _ => {
            owned_vpa = compute_qmv_merged_vpa(candles, venue_limit_pct);
            &owned_vpa
        }
    };
    let vn_candles = compute_qmv_vn_candles(candles, venue_limit_pct);
    let ato_count = vn_candles.iter().filter(|e| e.ato_paint_trap).count();
    let ato_paint_rate_pct = 100.0 * (ato_count as f64) / (n as f64);

    let mut spring_cnt = 0_usize;
    let mut spring_wins = 0_usize;
    for t in 20..n.saturating_sub(3) {
        if vpa[t].spring {
            spring_cnt += 1;
            if candles[t + 3].close > candles[t].close {
                spring_wins += 1;
            }
        }
    }
    let spring_win_rate_pct = if spring_cnt > 0 {
        100.0 * (spring_wins as f64) / (spring_cnt as f64)
    } else {
        55.0
    };

    // Best Dynamic Support MA (`10` vs `20` vs `50`)
    let closes: Vec<f64> = candles.iter().map(|c| c.close).collect();
    let ma10 = compute_sma_slices(&closes, 10);
    let ma20 = compute_sma_slices(&closes, 20);
    let ma50 = compute_sma_slices(&closes, 50);
    let score_ma = |ma_arr: &[Option<f64>]| -> usize {
        let mut bounces = 0_usize;
        for t in 50..n.saturating_sub(3) {
            if let Some(m) = ma_arr[t]
                && candles[t].low <= m * 1.008
                && candles[t].close >= m
                && candles[t + 3].close > candles[t].close
            {
                bounces += 1;
            }
        }
        bounces
    };
    let s10 = score_ma(&ma10);
    let s20 = score_ma(&ma20);
    let s50 = score_ma(&ma50);
    let best_respecting_ma = if s50 >= s20 && s50 >= s10 && s50 > 0 {
        50
    } else if s10 > s20 + 2 {
        10
    } else {
        20
    };

    // Best Oscillator (`RSI(7) Pullback on SMA50` vs `MACD` vs `CCI(14)`)
    let rsi7 = compute_rsi_slices(&closes, 7);
    let macd = compute_macd_slices(&closes, 12, 26, 9);
    let mut rsi_hits = 0_usize;
    let mut macd_hits = 0_usize;
    for t in 50..n.saturating_sub(5) {
        if ma50[t].is_some_and(|m| candles[t].close >= m)
            && rsi7[t - 1].is_some_and(|r0| (45.0..=62.0).contains(&r0))
            && rsi7[t]
                .zip(rsi7[t - 1])
                .is_some_and(|(r1, r0)| r1 >= r0 + 1.5 && r1 <= 68.0)
            && candles[t + 5].close > candles[t].close
        {
            rsi_hits += 1;
        }
        if macd.histogram[t].is_some_and(|h| h > 0.0)
            && macd.histogram[t - 1].is_some_and(|h| h <= 0.0)
            && candles[t + 5].close > candles[t].close
        {
            macd_hits += 1;
        }
    }
    let best_oscillator = if macd_hits > rsi_hits + 2 {
        "MACD(12,26,9)".to_owned()
    } else if bull_trap_t3_rate_pct >= 55.0 {
        "CCI(14)+SMA5".to_owned()
    } else {
        "RSI(7) Pullback".to_owned()
    };

    let avg_turnover = candles[n - 20..]
        .iter()
        .map(|c| c.close * c.volume.max(0.0))
        .sum::<f64>()
        / 20.0;
    let behavioral_class = if is_bo_cung {
        FoxBehavioralClass::BoCungManipulated
    } else if is_tra_da {
        FoxBehavioralClass::TraDaPennyUnder10k
    } else if let Some(tier) = resolved_tier {
        match tier {
            QmvMoneyTier::Dt1 => FoxBehavioralClass::Dt1InstitutionalLeader,
            QmvMoneyTier::Dt2 => FoxBehavioralClass::Dt2SwingMidcap,
            QmvMoneyTier::Dt3 => FoxBehavioralClass::Dt3SpeculativeHighBeta,
            QmvMoneyTier::IndexOrOther => {
                if avg_turnover >= 80_000_000_000.0 && downside_beta <= 1.15 {
                    FoxBehavioralClass::Dt1InstitutionalLeader
                } else {
                    FoxBehavioralClass::Dt2SwingMidcap
                }
            }
        }
    } else if avg_turnover >= 120_000_000_000.0 {
        FoxBehavioralClass::Dt1InstitutionalLeader
    } else if avg_turnover >= 30_000_000_000.0 && bull_trap_t3_rate_pct < 68.0 {
        FoxBehavioralClass::Dt2SwingMidcap
    } else if upside_beta >= 1.35 || bull_trap_t3_rate_pct >= 58.0 {
        FoxBehavioralClass::Dt3SpeculativeHighBeta
    } else {
        FoxBehavioralClass::Dt2SwingMidcap
    };

    let money_tier_code =
        resolved_tier
            .map(|t| t.code().to_owned())
            .or_else(|| match behavioral_class {
                FoxBehavioralClass::Dt1InstitutionalLeader => Some("DT1".to_owned()),
                FoxBehavioralClass::Dt2SwingMidcap => Some("DT2".to_owned()),
                FoxBehavioralClass::Dt3SpeculativeHighBeta
                | FoxBehavioralClass::TraDaPennyUnder10k => Some("DT3".to_owned()),
                FoxBehavioralClass::BoCungManipulated => Some("BO_CUNG".to_owned()),
            });

    let recommended_playbooks = match behavioral_class {
        FoxBehavioralClass::BoCungManipulated => vec!["AVOID_BO_CUNG".to_owned()],
        FoxBehavioralClass::TraDaPennyUnder10k => vec!["AVOID_PENNY_DT3".to_owned()],
        FoxBehavioralClass::Dt1InstitutionalLeader => {
            vec![
                "SUMI_V4".to_owned(),
                "S8".to_owned(),
                "S3".to_owned(),
                "S1".to_owned(),
            ]
        }
        FoxBehavioralClass::Dt3SpeculativeHighBeta => {
            vec!["AVOID_PENNY_DT3".to_owned()]
        }
        FoxBehavioralClass::Dt2SwingMidcap => {
            if bull_trap_t3_rate_pct >= 48.0 {
                vec![
                    "SUMI_V4".to_owned(),
                    "S8".to_owned(),
                    "S3".to_owned(),
                    "S7".to_owned(),
                ]
            } else {
                vec![
                    "SUMI_V4".to_owned(),
                    "S8".to_owned(),
                    "S5".to_owned(),
                    "S3".to_owned(),
                ]
            }
        }
    };

    FoxDnaProfile {
        behavioral_class,
        behavioral_label_vi: behavioral_class.label_vi().to_owned(),
        is_bo_cung_manipulated: is_bo_cung,
        is_tra_da_under_10k: is_tra_da,
        volume_cv_30: cv_30,
        upside_beta,
        downside_beta,
        breakout_sample_count: bo_total,
        true_breakout_t3_rate_pct,
        bull_trap_t3_rate_pct,
        spring_win_rate_pct,
        ato_paint_rate_pct,
        optimal_fixed_r,
        expected_r_at_optimal,
        best_respecting_ma,
        best_oscillator,
        recommended_playbooks,
        sector_code,
        money_tier_code,
    }
}

/// Start of Vietnam's full-coverage electronic quarterly disclosure era in Sumi's PIT BCTC store
/// (`2018-07-01 00:00:00 UTC`, where real `published_date` & statutory coverage exceeds `92.5%+`).
pub const FULL_PIT_BCTC_ERA_START_SEC: i64 = 1_530_403_200;

/// Causal Point-in-Time (`PIT`) Quarterly `IAS-33 / VAS-30` Fundamental & Anti-Dilution Gate (`U6`, `Chặng 3B`),
/// shared 1:1 between `CAND_K` / `CAND_Q` (`AutonomousTraderSim`) and Live Screener / Co-Pilot / `KT01` surfaces.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LivePitBctcGateEvaluation {
    pub has_pit_bctc: bool,
    #[serde(default)]
    pub stale_or_missing_bctc_veto: bool,
    pub fiscal_year: Option<i32>,
    pub fiscal_quarter: Option<u8>,
    pub quarter_label: Option<String>,
    pub eps_ttm: Option<f64>,
    pub eps_yoy_pct: Option<f64>,
    pub roe_pct: Option<f64>,
    pub net_profit_yoy_pct: Option<f64>,
    pub dilution_pct: Option<f64>,
    pub roe_yoy_delta_pct: Option<f64>,
    pub u6_passed: bool,
    pub u6_veto_reason_vi: Option<String>,
    pub rationale_tag_vi: Option<String>,
}

/// Causal Relative-Strength (`RS20 / RS60` vs `HOSE:VNINDEX`), Anti-SMA50-Chase, Narrow-`2/3`,
/// and `U7` Index-Breadth Divergence Gate (`U3 + U7`, `Chặng 3B / 5B / v3.3.1`) shared 1:1 with `CAND_Q`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveU3TechnicalGateEvaluation {
    pub rs20_vs_vnindex_pct: Option<f64>,
    pub rs60_vs_vnindex_pct: Option<f64>,
    pub ext_sma50_pct: Option<f64>,
    pub dd_from_120d_high_pct: Option<f64>,
    pub is_high_tight_flag_leader: bool,
    pub dt2_narrow_2_3_restricted: bool,
    #[serde(default)]
    pub u7_index_breadth_divergence: bool,
    pub u3_passed: bool,
    pub u3_veto_reason_vi: Option<String>,
}

/// Two-question `Sumi v4` Co-Pilot diagnostic summary (`Tầng 1: Tiền Vào` & `Tầng 2: Bất thường Giá – Lượng`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SumiV4TwoStepSummary {
    // Question 1: Tier 1 — Does the stock have Money Inflow?
    pub native_bb_status: String,
    pub native_bb_status_label_vi: String,
    pub has_unadjusted_bar: bool,
    pub tmc: f64,
    pub tsc: f64,
    pub tma20: f64,
    pub tma50: f64,
    pub em_03: f64,
    pub em_05: f64,
    pub dspi_v4: f64,
    pub mpicp_v4: f64,
    pub rs20_vs_vnindex_pct: f64,
    pub tie_breaker_priority_score: f64,
    pub retail_fomo_veto: bool,
    pub supply_dryup_bull: bool,
    pub t_plus_absorption: bool,
    pub stealth_accumulation: bool,
    pub sma50: Option<f64>,
    pub above_sma50: bool,
    pub cycle_node_0_to_3: bool,
    pub tier1_flow_gate_pass: bool,
    pub tier1_overall_pass: bool,
    // Question 2: Tier 2 — Where is the Price–Volume anomaly?
    pub flip_zone_level: Option<f64>,
    pub flip_zone_touches: u8,
    pub third_touch_weakened: bool,
    pub vp60_valid: bool,
    pub vp60_poc: Option<f64>,
    pub vp60_vah: Option<f64>,
    pub vp60_val: Option<f64>,
    pub vp60_in_lvn_or_open_air: bool,
    pub vp60_next_hvn_above: Option<f64>,
    pub vp60_prior_touches_20d: u8,
    pub vp60_causal_rr: Option<f64>,
    pub vpa_tiet_cung_2a2: bool,
    pub vpa_breakout_2_3: bool,
    pub vpa_climax_warning: bool,
    pub leg_a_retest_ready: bool,
    pub leg_b_breakout_ready: bool,
    pub veto_3day_or_rr: bool,
}

/// Complete latest-bar snapshot across all 07 Stock-Level Indicators (`5 QMV + 2 PA`) + `Fox DNA`
/// powering the `QMV/PA Chart Co-Pilot` & `sumi_symbol_6step_diagnosis` MCP tool (`< 6 KB`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QmvPaUnifiedDiagnosis {
    pub bar_count: usize,
    pub last_close: f64,
    pub qmv_vpa: QmvVpaBarPoint,
    pub qmv_zones: QmvZoneBarPoint,
    pub qmv_cycle: QmvCycleBarPoint,
    pub qmv_regime_div: QmvRegimeDivBarPoint,
    pub qmv_blackbox: QmvBlackboxBarV2,
    pub pa_medio: MedioStructureBarPoint,
    pub pa_nukida: Nukida123BoBarPoint,
    pub fox_dna: FoxDnaProfile,
    #[serde(default)]
    pub blackbox_proxy_reliability: QmvProxyReliabilityTier,
    pub action_stance: String,
    pub action_label_vi: String,
    pub fox_advocate_warnings: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pit_bctc_gate: Option<LivePitBctcGateEvaluation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub u3_technical_gate: Option<LiveU3TechnicalGateEvaluation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sumi_v4_two_step: Option<SumiV4TwoStepSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sumi_v4_signature: Option<SumiV4SignatureBarPoint>,
}

/// Computes causal Weekly `EMA(200)` proximity and 120-bar drawdown for `S2` Safe Bottom validation.
#[allow(dead_code)]
fn is_valid_s2_safe_bottom_at_last_bar(
    candles: &[Candle],
    qmv_cycle: &QmvCycleBarPoint,
    qmv_regime_div: &QmvRegimeDivBarPoint,
    qmv_vpa: &QmvVpaBarPoint,
) -> bool {
    let n = candles.len();
    if n < 60 {
        return false;
    }
    let last = &candles[n - 1];
    let hi_120 = candles[n.saturating_sub(120)..]
        .iter()
        .fold(f64::NEG_INFINITY, |a, b| a.max(b.high));
    let drawdown_120 = if hi_120.is_finite() && hi_120 > 0.0 {
        (hi_120 - last.low) / hi_120
    } else {
        0.0
    };
    if drawdown_120 < 0.18 {
        return false;
    }

    // Prefer exact causal Weekly EMA(200) when >= 200 weekly bars exist; fallback to macro EMA proxy
    let weekly_ema200 = aggregate_ohlcv(candles, Timeframe::D1, Timeframe::W1)
        .ok()
        .and_then(|w1| {
            if w1.len() >= 200 {
                let w_closes: Vec<f64> = w1.iter().map(|c| c.close).collect();
                compute_ema_slices(&w_closes, 200).last().copied().flatten()
            } else {
                None
            }
        })
        .or(qmv_cycle.weekly_ema200_proxy);

    let near_weekly_ema200 = weekly_ema200
        .is_some_and(|e| e.is_finite() && e > 0.0 && last.low >= 0.78 * e && last.low <= 1.06 * e);
    let has_div = qmv_regime_div.macd_three_bottom_bull_div || qmv_regime_div.regular_bull_div;
    let has_candle_trigger = qmv_vpa.kill_red || qmv_vpa.spring;

    near_weekly_ema200 && has_div && has_candle_trigger
}

/// Evaluates the full Unified `QMV × Medio × Nukida` Diagnosis strictly causally on `candles` (`<= cutoff`).
#[must_use]
pub fn evaluate_qmv_pa_unified_diagnosis(
    candles: &[Candle],
    vnindex_candles: Option<&[Candle]>,
    unadjusted_close_vnd: Option<f64>,
    venue_limit_pct: f64,
) -> Option<QmvPaUnifiedDiagnosis> {
    evaluate_qmv_pa_unified_diagnosis_for_symbol(
        None,
        candles,
        vnindex_candles,
        unadjusted_close_vnd,
        venue_limit_pct,
        None,
        false,
    )
}

/// Evaluates the full Unified `QMV × Medio × Nukida` Diagnosis with optional known symbol taxonomy
/// and `T+0` derivatives flag (`FIX-01` Hard Structural Veto + `FIX-02` + `FIX-04`).
#[must_use]
pub fn evaluate_qmv_pa_unified_diagnosis_for_symbol(
    symbol_opt: Option<&str>,
    candles: &[Candle],
    vnindex_candles: Option<&[Candle]>,
    unadjusted_close_vnd: Option<f64>,
    venue_limit_pct: f64,
    known_money_tier: Option<QmvMoneyTier>,
    is_derivatives_t0: bool,
) -> Option<QmvPaUnifiedDiagnosis> {
    evaluate_qmv_pa_unified_diagnosis_with_unadjusted(
        symbol_opt,
        candles,
        None,
        vnindex_candles,
        unadjusted_close_vnd,
        venue_limit_pct,
        known_money_tier,
        is_derivatives_t0,
    )
}

/// Evaluates the full Unified `QMV × Medio × Nukida` Diagnosis + `Sumi v4` 2-Step Summary
/// joining `1D splits` (`candles`), optional `1D unadjusted` (`raw_unadjusted_candles`), and `HOSE:VNINDEX`.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn evaluate_qmv_pa_unified_diagnosis_with_unadjusted(
    symbol_opt: Option<&str>,
    candles: &[Candle],
    raw_unadjusted_candles: Option<&[Candle]>,
    vnindex_candles: Option<&[Candle]>,
    unadjusted_close_vnd: Option<f64>,
    venue_limit_pct: f64,
    known_money_tier: Option<QmvMoneyTier>,
    is_derivatives_t0: bool,
) -> Option<QmvPaUnifiedDiagnosis> {
    evaluate_qmv_pa_unified_diagnosis_with_taxonomy(
        symbol_opt,
        candles,
        raw_unadjusted_candles,
        vnindex_candles,
        unadjusted_close_vnd,
        venue_limit_pct,
        known_money_tier,
        None,
        is_derivatives_t0,
    )
}

/// Evaluates the full Unified `QMV × Medio × Nukida` Diagnosis with explicit Point-in-Time
/// `known_money_tier` and structural `known_sector` (`Upg-5b`).
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn evaluate_qmv_pa_unified_diagnosis_with_taxonomy(
    symbol_opt: Option<&str>,
    candles: &[Candle],
    raw_unadjusted_candles: Option<&[Candle]>,
    vnindex_candles: Option<&[Candle]>,
    unadjusted_close_vnd: Option<f64>,
    venue_limit_pct: f64,
    known_money_tier: Option<QmvMoneyTier>,
    known_sector: Option<QmvSector>,
    is_derivatives_t0: bool,
) -> Option<QmvPaUnifiedDiagnosis> {
    if candles.is_empty() {
        return None;
    }
    let last_idx = candles.len() - 1;
    let vpa_all = compute_qmv_merged_vpa(candles, venue_limit_pct);
    let zones_all = compute_qmv_zone_3touch(candles);
    let cycle_all = compute_qmv_smart_money_cycle(candles);
    let reg_all = compute_qmv_regime_ribbon_div(candles);
    let (bb_all, proxy_reliability) =
        compute_qmv_blackbox_v2_for_symbol(symbol_opt, candles, venue_limit_pct);
    let medio_all = compute_pa_medio_structure(candles);
    let nukida_all = compute_pa_nukida_123bo(candles);
    let atr14_all = compute_atr(candles, 14);
    let eff_unadj_close = unadjusted_close_vnd.or_else(|| {
        raw_unadjusted_candles
            .and_then(|u| u.last())
            .map(|c| c.close)
            .filter(|v| v.is_finite() && *v > 0.0)
    });
    let mut fox_dna = compute_fox_dna_profile_inner(
        symbol_opt,
        candles,
        vnindex_candles,
        eff_unadj_close,
        venue_limit_pct,
        known_money_tier,
        known_sector,
        Some(&atr14_all),
        Some(&vpa_all),
    );
    if is_derivatives_t0 {
        fox_dna.is_bo_cung_manipulated = false;
        fox_dna.is_tra_da_under_10k = false;
        if matches!(
            fox_dna.behavioral_class,
            FoxBehavioralClass::BoCungManipulated | FoxBehavioralClass::TraDaPennyUnder10k
        ) {
            fox_dna.behavioral_class = FoxBehavioralClass::Dt1InstitutionalLeader;
            fox_dna.behavioral_label_vi = fox_dna.behavioral_class.label_vi().to_owned();
            fox_dna.recommended_playbooks = vec!["S11".to_owned(), "S9".to_owned()];
        }
    }

    let inferred_plane = if symbol_opt.is_none()
        && venue_limit_pct == 0.0
        && raw_unadjusted_candles.is_none()
        && vnindex_candles.is_none()
        && candles
            .first()
            .is_some_and(|b| (b.open - 100.0).abs() < 25.0 && b.close < 1_000.0)
    {
        SumiV4PricePlane::Blind100
    } else {
        SumiV4PricePlane::SplitsVnd
    };
    let shared_nb = compute_sumi_native_bb_v41_with_benchmark(
        candles,
        raw_unadjusted_candles,
        vnindex_candles,
        NATIVE_BB_V41_ALPHA_DEMAND,
    );
    let sumi_v4_signature = if is_derivatives_t0 {
        None
    } else {
        compute_sumi_v4_signature_last_bar_from_precomputed(
            symbol_opt,
            candles,
            raw_unadjusted_candles,
            vnindex_candles,
            inferred_plane,
            &medio_all,
            &zones_all,
            &vpa_all,
            &cycle_all,
            &reg_all,
            &atr14_all,
            Some(&shared_nb),
            Some(fox_dna.is_bo_cung_manipulated),
            None,
        )
    };
    let sumi_v4_two_step = Some(build_sumi_v4_two_step_summary_with_nb(
        candles,
        &shared_nb,
        &atr14_all,
        &vpa_all,
        &zones_all[last_idx],
        &cycle_all[last_idx],
        &reg_all,
        &medio_all[last_idx],
        fox_dna.is_bo_cung_manipulated,
    ));

    let mut diag = QmvPaUnifiedDiagnosis {
        bar_count: candles.len(),
        last_close: candles[last_idx].close,
        qmv_vpa: vpa_all[last_idx],
        qmv_zones: zones_all[last_idx],
        qmv_cycle: cycle_all[last_idx],
        qmv_regime_div: reg_all[last_idx],
        qmv_blackbox: bb_all.bars[last_idx],
        pa_medio: medio_all[last_idx],
        pa_nukida: nukida_all[last_idx],
        fox_dna,
        blackbox_proxy_reliability: proxy_reliability,
        action_stance: String::new(),
        action_label_vi: String::new(),
        fox_advocate_warnings: Vec::new(),
        pit_bctc_gate: None,
        u3_technical_gate: None,
        sumi_v4_two_step,
        sumi_v4_signature,
    };
    recompute_diagnosis_after_blackbox_override(
        &mut diag,
        candles,
        symbol_opt.is_some(),
        is_derivatives_t0,
        false,
    );
    Some(diag)
}

/// Precomputed causal multi-indicator tape for a single symbol so multi-session Walk-Forward Shadow
/// Audits (`[Chạy Thử Lửa 60 Phiên]`, `[P1-PERF-04]`) evaluate any historical prefix `..end_idx`
/// without recomputing 9 indicator series on every checkpoint.
pub struct PrecomputedCausalDiagnosisTape {
    vpa_all: Vec<QmvVpaBarPoint>,
    zones_all: Vec<QmvZoneBarPoint>,
    cycle_all: Vec<QmvCycleBarPoint>,
    reg_all: Vec<QmvRegimeDivBarPoint>,
    bb_bars: Vec<QmvBlackboxBarV2>,
    proxy_reliability: QmvProxyReliabilityTier,
    medio_all: Vec<MedioStructureBarPoint>,
    nukida_all: Vec<Nukida123BoBarPoint>,
    atr14_all: Vec<Option<f64>>,
    native_bb: NativeBbV41Series,
    venue_limit_pct: f64,
}

impl PrecomputedCausalDiagnosisTape {
    #[must_use]
    pub fn build(
        symbol: &str,
        candles: &[Candle],
        raw_unadjusted_candles: Option<&[Candle]>,
        vnindex_candles: Option<&[Candle]>,
        venue_limit_pct: f64,
    ) -> Self {
        let vpa_all = compute_qmv_merged_vpa(candles, venue_limit_pct);
        let zones_all = compute_qmv_zone_3touch(candles);
        let cycle_all = compute_qmv_smart_money_cycle(candles);
        let reg_all = compute_qmv_regime_ribbon_div(candles);
        let (bb_all, proxy_reliability) =
            compute_qmv_blackbox_v2_for_symbol(Some(symbol), candles, venue_limit_pct);
        let medio_all = compute_pa_medio_structure(candles);
        let nukida_all = compute_pa_nukida_123bo(candles);
        let atr14_all = compute_atr(candles, 14);
        let native_bb = compute_sumi_native_bb_v41_with_benchmark(
            candles,
            raw_unadjusted_candles,
            vnindex_candles,
            NATIVE_BB_V41_ALPHA_DEMAND,
        );
        Self {
            vpa_all,
            zones_all,
            cycle_all,
            reg_all,
            bb_bars: bb_all.bars,
            proxy_reliability,
            medio_all,
            nukida_all,
            atr14_all,
            native_bb,
            venue_limit_pct,
        }
    }

    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn evaluate_prefix(
        &self,
        symbol: &str,
        full_candles: &[Candle],
        end_idx: usize,
        raw_prefix: Option<&[Candle]>,
        vnindex_candles: Option<&[Candle]>,
        unadjusted_close_vnd: Option<f64>,
        known_money_tier: Option<QmvMoneyTier>,
        known_sector: Option<QmvSector>,
    ) -> Option<QmvPaUnifiedDiagnosis> {
        if end_idx == 0 || end_idx > full_candles.len() {
            return None;
        }
        let candles = &full_candles[..end_idx];
        let last_idx = end_idx - 1;
        let win_start = end_idx.saturating_sub(280);
        let win_candles = &full_candles[win_start..end_idx];
        let eff_unadj_close = unadjusted_close_vnd.or_else(|| {
            raw_prefix
                .and_then(|u| u.last())
                .map(|c| c.close)
                .filter(|v| v.is_finite() && *v > 0.0)
        });
        let fox_dna = compute_fox_dna_profile_inner(
            Some(symbol),
            win_candles,
            vnindex_candles,
            eff_unadj_close,
            self.venue_limit_pct,
            known_money_tier,
            known_sector,
            Some(&self.atr14_all[win_start..end_idx]),
            Some(&self.vpa_all[win_start..end_idx]),
        );
        let sumi_v4_signature = compute_sumi_v4_signature_last_bar_from_precomputed(
            Some(symbol),
            candles,
            raw_prefix,
            vnindex_candles,
            SumiV4PricePlane::SplitsVnd,
            &self.medio_all[..end_idx],
            &self.zones_all[..end_idx],
            &self.vpa_all[..end_idx],
            &self.cycle_all[..end_idx],
            &self.reg_all[..end_idx],
            &self.atr14_all[..end_idx],
            Some(&self.native_bb),
            Some(fox_dna.is_bo_cung_manipulated),
            None,
        );
        let sumi_v4_two_step = Some(build_sumi_v4_two_step_summary_with_nb(
            candles,
            &self.native_bb,
            &self.atr14_all[..end_idx],
            &self.vpa_all[..end_idx],
            &self.zones_all[last_idx],
            &self.cycle_all[last_idx],
            &self.reg_all[..end_idx],
            &self.medio_all[last_idx],
            fox_dna.is_bo_cung_manipulated,
        ));
        let mut diag = QmvPaUnifiedDiagnosis {
            bar_count: win_candles.len(),
            last_close: candles[last_idx].close,
            qmv_vpa: self.vpa_all[last_idx],
            qmv_zones: self.zones_all[last_idx],
            qmv_cycle: self.cycle_all[last_idx],
            qmv_regime_div: self.reg_all[last_idx],
            qmv_blackbox: self.bb_bars[last_idx],
            pa_medio: self.medio_all[last_idx],
            pa_nukida: self.nukida_all[last_idx],
            fox_dna,
            blackbox_proxy_reliability: self.proxy_reliability,
            action_stance: String::new(),
            action_label_vi: String::new(),
            fox_advocate_warnings: Vec::new(),
            pit_bctc_gate: None,
            u3_technical_gate: None,
            sumi_v4_two_step,
            sumi_v4_signature,
        };
        recompute_diagnosis_after_blackbox_override(&mut diag, win_candles, true, false, false);
        Some(diag)
    }
}

#[allow(clippy::too_many_arguments)]
fn build_sumi_v4_two_step_summary_with_nb(
    candles: &[Candle],
    nb: &NativeBbV41Series,
    atr14_all: &[Option<f64>],
    vpa_all: &[QmvVpaBarPoint],
    zone: &QmvZoneBarPoint,
    cycle: &QmvCycleBarPoint,
    reg_all: &[QmvRegimeDivBarPoint],
    medio: &MedioStructureBarPoint,
    is_bo_cung: bool,
) -> SumiV4TwoStepSummary {
    let n = candles.len();
    let t = n - 1;
    let c = &candles[t];
    let bb = nb.bars.get(t).copied().unwrap_or_default();
    let closes: Vec<f64> = candles.iter().map(|b| b.close).collect();
    let sma50 = compute_sma_slices(&closes, 50).get(t).copied().flatten();
    let atr = atr14_all
        .get(t)
        .copied()
        .flatten()
        .unwrap_or_else(|| (c.high - c.low).max(c.close * 0.015))
        .max(1.0e-9);
    let above_sma50 = sma50.is_some_and(|m| c.close >= m * 0.995);
    let cycle_node_0_to_3 = matches!(
        cycle.node,
        QmvCycleNode::Node0Accumulation
            | QmvCycleNode::Node1BreakoutStageD
            | QmvCycleNode::Node2Reaccum
            | QmvCycleNode::Node3MarkupAcceleration
    );
    let tier1_flow_gate_pass = bb.passes_tier1_flow_gate();
    let tier1_overall_pass =
        tier1_flow_gate_pass && above_sma50 && cycle_node_0_to_3 && !is_bo_cung;

    let vp = compute_causal_rolling_vp60_at(candles, t);
    let vpa = vpa_all[t];
    let prev_vpa = if t > 0 { vpa_all[t - 1] } else { vpa };

    let rvol5_at = |idx: usize| -> f64 {
        if idx >= 4 {
            let sum5: f64 = candles[idx - 4..=idx]
                .iter()
                .map(|b| {
                    if b.volume.is_finite() {
                        b.volume.max(0.0)
                    } else {
                        0.0
                    }
                })
                .sum();
            if sum5 > 1.0e-9 {
                let v = if candles[idx].volume.is_finite() {
                    candles[idx].volume.max(0.0)
                } else {
                    0.0
                };
                return v / (sum5 / 5.0);
            }
        }
        1.0
    };
    let rvol5 = rvol5_at(t);
    let rvol5_prev = if t > 0 { rvol5_at(t - 1) } else { 1.0 };

    let medio_flip_touch = (1..=2).contains(&medio.keylevel_touches)
        && medio
            .flip_zone_level
            .is_some_and(|fz| c.low <= fz + 0.40 * atr && c.close >= fz * 0.995);
    let vp_shelf_support = !vp.valid
        || (vp.prior_vah_poc_touches_20d <= 2
            && c.close >= vp.val_price * 0.985
            && c.low <= vp.vah_price.max(vp.poc_price) + 0.70 * atr);
    let dry_supply = prev_vpa.vpa_state == QmvVpaRegimeState::TietCung2A2
        || vpa.vpa_state == QmvVpaRegimeState::TietCung2A2
        || bb.supply_dryup_bull
        || rvol5_prev <= 0.75;
    let geom = CandleGeometry::from_candle(c);
    let demand_return = vpa.vpa_state == QmvVpaRegimeState::HealthyAbsorption
        || vpa.spring
        || vpa.kill_red
        || (geom.close_location >= 0.65 && rvol5 >= 1.05);
    let prev_close = if t > 0 { candles[t - 1].close } else { c.open };

    let leg_a_retest_ready = t >= 55
        && above_sma50
        && cycle_node_0_to_3
        && medio_flip_touch
        && vp_shelf_support
        && dry_supply
        && demand_return
        && c.close > c.open
        && c.close > prev_close;

    let leg_b_breakout_ready = t >= 55
        && above_sma50
        && cycle_node_0_to_3
        && zone.breakout_body_2_3
        && rvol5 >= 1.25
        && vp.in_lvn_or_open_air
        && c.close > c.open;

    let stop_anchor = medio
        .flip_zone_level
        .or(zone.support_zone_mid)
        .unwrap_or(c.low)
        - 0.5 * atr;
    let risk = (c.close - stop_anchor).max(0.8 * atr);
    let vp60_causal_rr = vp.next_hvn_above.map(|hvn| (hvn - c.close).max(0.0) / risk);

    let mut veto_3day_or_rr = false;
    if t >= 3 {
        let three_up = c.close > candles[t - 1].close
            && candles[t - 1].close > candles[t - 2].close
            && candles[t - 2].close > candles[t - 3].close;
        let run_span = c.high - candles[t - 3].close.min(candles[t - 2].low);
        let near_hvn = vp
            .next_hvn_above
            .is_some_and(|hvn| hvn <= c.close + 0.85 * atr);
        if three_up && run_span >= 2.0 * atr && near_hvn && !zone.breakout_body_2_3 {
            veto_3day_or_rr = true;
        }
    }
    if vp60_causal_rr.is_some_and(|rr| rr < 1.2) {
        veto_3day_or_rr = true;
    }

    let recent_2of3_bear_div =
        (t.saturating_sub(2)..=t).any(|k| reg_all[k].majority_2of3_regular_bear_div);
    let extended_stalling = sma50.is_some_and(|m50| {
        c.close >= m50 * 1.20
            && (vpa.vpa_state == QmvVpaRegimeState::StallingHighVol || vpa.kill_green)
            && c.close < c.open
    });
    let vpa_climax_warning = vpa.vpa_state == QmvVpaRegimeState::ChristmasTreeClimax
        || extended_stalling
        || (recent_2of3_bear_div && bb.em_05 < 0.0);

    let flip_zone_level = medio.flip_zone_level;
    let flip_zone_touches = if medio.flip_zone_level.is_some() {
        medio.keylevel_touches
    } else {
        0
    };
    let third_touch_weakened = flip_zone_touches >= 3 || vp.prior_vah_poc_touches_20d >= 3;

    SumiV4TwoStepSummary {
        native_bb_status: bb.bb_status.code().to_owned(),
        native_bb_status_label_vi: bb.bb_status.label_vi().to_owned(),
        has_unadjusted_bar: bb.has_unadjusted_bar,
        tmc: bb.tmc,
        tsc: bb.tsc,
        tma20: bb.tma20,
        tma50: bb.tma50,
        em_03: bb.em_03,
        em_05: bb.em_05,
        dspi_v4: bb.dspi_v4,
        mpicp_v4: bb.mpicp_v4,
        rs20_vs_vnindex_pct: bb.rs20_vs_vnindex_pct,
        tie_breaker_priority_score: bb.tie_breaker_priority_score,
        retail_fomo_veto: bb.retail_fomo_veto,
        supply_dryup_bull: bb.supply_dryup_bull,
        t_plus_absorption: bb.t_plus_absorption,
        stealth_accumulation: bb.stealth_accumulation,
        sma50,
        above_sma50,
        cycle_node_0_to_3,
        tier1_flow_gate_pass,
        tier1_overall_pass,
        flip_zone_level,
        flip_zone_touches,
        third_touch_weakened,
        vp60_valid: vp.valid,
        vp60_poc: vp.valid.then_some(vp.poc_price),
        vp60_vah: vp.valid.then_some(vp.vah_price),
        vp60_val: vp.valid.then_some(vp.val_price),
        vp60_in_lvn_or_open_air: vp.in_lvn_or_open_air,
        vp60_next_hvn_above: vp.next_hvn_above,
        vp60_prior_touches_20d: vp.prior_vah_poc_touches_20d,
        vp60_causal_rr,
        vpa_tiet_cung_2a2: dry_supply,
        vpa_breakout_2_3: zone.breakout_body_2_3 && rvol5 >= 1.25,
        vpa_climax_warning,
        leg_a_retest_ready,
        leg_b_breakout_ready,
        veto_3day_or_rr,
    }
}

/// Re-evaluates `action_stance`, `action_label_vi`, and `fox_advocate_warnings` using the Unified
/// Vietnam Master–Servant Hierarchy (`QMV Macro/Cycle -> Medio Structure -> Nukida Trigger`).
///
/// Must also be called whenever `diag.qmv_blackbox` is upgraded in-place with authentic `Yumeko qmv_real`
/// (`has_qmv_real_override = true`) so `VN30` pillars and Banks immediately unlock `4★–5★` stances
/// instead of staying frozen at the `<= 3★` Proxy cap (Bottleneck #6 Fix).
pub fn recompute_diagnosis_after_blackbox_override(
    diag: &mut QmvPaUnifiedDiagnosis,
    _candles: &[Candle],
    symbol_known: bool,
    is_derivatives_t0: bool,
    has_qmv_real_override: bool,
) {
    if has_qmv_real_override
        && diag.qmv_blackbox.has_co_scaled_qmv_real_tma
        && let Some(ref mut sig) = diag.sumi_v4_signature
        && sig.price_plane != SumiV4PricePlane::Blind100
    {
        sig.bb_provenance = SumiV4BbProvenance::QmvReal;
        sig.tmc = diag.qmv_blackbox.tmc;
        sig.tma20 = diag.qmv_blackbox.tma20;
        sig.tma50 = diag.qmv_blackbox.tma50;
        sig.bb_status = diag.qmv_blackbox.bb_status;
        sig.dspi_v4 = diag.qmv_blackbox.dspi;
        if diag.qmv_blackbox.has_qmv_real_mpicp {
            sig.mpicp_v4 = diag.qmv_blackbox.mpicp;
        }
        sig.retail_fomo_veto = sig.retail_fomo_veto || sig.mpicp_v4 >= 82.0;
        sig.tier1_flow_pass = matches!(
            sig.bb_status,
            crate::indicators::QmvBbStatus::TienKhoe | crate::indicators::QmvBbStatus::TienDuyTri
        ) && sig.em_03 >= -0.05
            && !sig.retail_fomo_veto;
        let vni_ok =
            sig.veto_reason != Some(crate::indicators::SumiV4VetoReason::VnindexBelowSma50);
        let m50_ok = sig.sma50.is_some_and(|m| diag.last_close >= m * 0.995);
        let cy_ok = sig.cycle_node <= 3;
        sig.tier1_overall_pass = !diag.fox_dna.is_bo_cung_manipulated
            && vni_ok
            && m50_ok
            && cy_ok
            && sig.tier1_flow_pass;
    }

    let last_px = diag.last_close;
    let qmv_vpa = diag.qmv_vpa;
    let qmv_zones = diag.qmv_zones;
    let qmv_cycle = diag.qmv_cycle;
    let qmv_blackbox = diag.qmv_blackbox;
    let pa_medio = diag.pa_medio;
    let pa_nukida = diag.pa_nukida;
    let v4_sig = diag.sumi_v4_signature.clone();

    let in_bear_cycle = matches!(
        qmv_cycle.node,
        QmvCycleNode::Node6Breakdown
            | QmvCycleNode::Node7Redistrib
            | QmvCycleNode::Node8MarkdownPanic
    );
    let flow_strong = v4_sig
        .as_ref()
        .is_some_and(|s| s.tier1_flow_pass && !s.retail_fomo_veto)
        || qmv_blackbox.stars >= 4
        || (!has_qmv_real_override
            && diag.blackbox_proxy_reliability == QmvProxyReliabilityTier::DistortedAtcPillar
            && qmv_blackbox.stars >= 3
            && qmv_blackbox.tmc > qmv_blackbox.tma20
            && qmv_blackbox.z50_safe_t20 >= 50.0);

    // Conflict #2 Fix (VN Master-Servant) & Sumi v4.2 Unification:
    // On cash-equity `1D` (`!is_derivatives_t0`), an active `Sumi v4` M2/M3 trigger or Tier-1 pass
    // (`Close >= SMA50 * 0.995`, `Node 0..3`, `VNINDEX >= SMA50`, `BB v4.1 Tier-1 PASS`) must NEVER
    // be hard-vetoed by an older lagging Medio macro `Downtrend` keylevel (Medio requires 2 bars to
    // flip trend after a Box-0 / Stage-D M2 breakout).
    let v4_stage_d_or_m2_m3_override = !is_derivatives_t0
        && !in_bear_cycle
        && v4_sig
            .as_ref()
            .is_some_and(|s| s.buy_signal.is_actionable_entry() || s.tier1_overall_pass);
    let medio_stage_d_override = (!is_derivatives_t0
        && !in_bear_cycle
        && matches!(
            qmv_cycle.node,
            QmvCycleNode::Node1BreakoutStageD
                | QmvCycleNode::Node2Reaccum
                | QmvCycleNode::Node3MarkupAcceleration
        )
        && flow_strong
        && pa_medio
            .imp_keylevel
            .is_some_and(|kl| last_px >= kl * 0.975))
        || v4_stage_d_or_m2_m3_override;
    let medio_downtrend_veto =
        pa_medio.trend == MedioTrendState::Downtrend && !medio_stage_d_override;

    let is_dt3_speculative_blocked = symbol_known
        && !is_derivatives_t0
        && matches!(
            diag.fox_dna.behavioral_class,
            FoxBehavioralClass::Dt3SpeculativeHighBeta | FoxBehavioralClass::TraDaPennyUnder10k
        );

    // Conflict #5 Fix: Setup-specific structural Reward:Risk (VP60 HVN R:R >= 1.2 on cash equities, Nukida/Zone on T+0)
    let nukida_rr_ok = pa_nukida.active_123bo.is_some() && pa_nukida.room_to_opp_r >= 1.15;
    let choch_rr_ok = pa_medio.pullback_ended_trigger
        && pa_medio
            .borrowed_tight_sl
            .is_some_and(|sl| last_px > sl * 1.005);
    let zone_rr_ok = qmv_zones.causal_rr_ratio.unwrap_or(1.5) >= 1.0;
    let v4_hvn_rr_ok = v4_sig
        .as_ref()
        .is_none_or(|s| s.causal_rr_to_hvn.is_none_or(|rr| rr >= 1.2));
    let any_rr_ok = if is_derivatives_t0 {
        nukida_rr_ok || choch_rr_ok || zone_rr_ok
    } else {
        v4_hvn_rr_ok
    };

    let mut warnings = Vec::new();
    if diag.fox_dna.is_bo_cung_manipulated {
        warnings.push(format!(
            "Mã có dấu hiệu Bo cung / Quay tay (CV30 Vol = {:.2} < 0.18) — hệ thống VPA bị nhiễu.",
            diag.fox_dna.volume_cv_30
        ));
    }
    if is_dt3_speculative_blocked {
        warnings.push(
            "CỔNG CHẶN PHÂN TẦNG DT3 (v3.2.1): Cổ phiếu đầu cơ DT3 / Trà đá có kỳ vọng âm (-14.9%..-17.2% sau phí thuế) — CẤM mở lệnh mua tự động!"
                .to_owned(),
        );
    }
    if symbol_known
        && !is_derivatives_t0
        && !has_qmv_real_override
        && let Some(proxy_warn) = diag.blackbox_proxy_reliability.warning_vi()
    {
        warnings.push(proxy_warn.to_owned());
    }
    if in_bear_cycle || medio_downtrend_veto {
        if is_derivatives_t0 {
            warnings.push(format!(
                "Cấu trúc giảm ({:?} / Medio {:?}) — trên tài sản T+0 chỉ ưu tiên canh SHORT theo S11 hoặc đảo chiều Ngón Tay >= 2.5R.",
                qmv_cycle.node, pa_medio.trend
            ));
        } else {
            warnings.push(format!(
                "CỔNG CHẶN CỨNG (Hard Structural Veto): Đang ở {:?} / Medio {:?} — ngừng giải ngân thực chiến cho bắt đáy S2, CẤM MUA MỚI!",
                qmv_cycle.node, pa_medio.trend
            ));
        }
    } else if medio_stage_d_override && pa_medio.trend == MedioTrendState::Downtrend {
        warnings.push(
            "QMV Chu kỳ Pha D & Dòng tiền đã xác nhận mạnh trong khi Keylevel cũ Medio còn sát phía trên (≤2.5%) — chỉ thăm dò tối đa nửa Slot."
                .to_owned(),
        );
    }
    if !is_derivatives_t0
        && let Some(ref s) = v4_sig
        && s.retail_fomo_veto
    {
        warnings.push(format!(
            "Khóa FOMO nhỏ lẻ (Native BB v4.1 MPICP = {:.0} ≥ 82) — tuyệt đối không mua đuổi đỉnh hưng phấn!",
            s.mpicp_v4
        ));
    }
    if pa_medio.in_no_mans_land {
        warnings.push(
            "Giá đang kéo rướn sát cản trên (No-Man's Land Medio) — cấm mua đuổi khi xa Flip-Zone / Keylevel."
                .to_owned(),
        );
    }
    if pa_medio.late_trend_paradox_warning {
        warnings.push(format!(
            "Cảnh báo Nghịch lý Trường hợp 4 Medio: Xu hướng đã chạy {} nhịp đẩy — coi chừng bẫy sóng hồi cuối.",
            pa_medio.impulse_leg_count
        ));
    }
    if pa_medio.false_break_trap {
        warnings.push(
            "Vừa xuất hiện Phá vỡ giả 2 nến (False Break Medio) — giữ nguyên Keylevel cũ, tránh đua Breakout."
                .to_owned(),
        );
    }
    if is_derivatives_t0 && pa_nukida.wick_sweep_penalty {
        warnings.push(
            "Cảnh báo Quét Râu Dài qua Đường Chạm (Nukida Bài 09) — làm giảm xác suất mẫu hình 123BO (T+0 S11)."
                .to_owned(),
        );
    }
    if !any_rr_ok {
        let rr_obs = if is_derivatives_t0 {
            qmv_zones.causal_rr_ratio.unwrap_or(0.0)
        } else {
            v4_sig
                .as_ref()
                .and_then(|s| s.causal_rr_to_hvn)
                .unwrap_or(0.0)
        };
        warnings.push(format!(
            "Tỷ lệ R:R nhân quả trước tường cản HVN ({rr_obs:.2}) < 1.2 — khóa mở vị thế mua mới."
        ));
    }
    if qmv_cycle.node == QmvCycleNode::Node7Redistrib {
        warnings.push(
            "Đang ở Nút 7 (Hộp Tái Phân Phối sau gãy nền Nút 6) — tuyệt đối không nhầm với Hộp 2 Tái tích lũy!"
                .to_owned(),
        );
    }
    if diag.fox_dna.bull_trap_t3_rate_pct >= 55.0 {
        warnings.push(format!(
            "Hồ sơ Fox DNA: Tỷ lệ xịt Breakout T+3 cao ({:.0}%) — ưu tiên mua M3 Retest Flip-Zone Tiết cung (Sumi v4 / S8).",
            diag.fox_dna.bull_trap_t3_rate_pct
        ));
    }

    let (action_stance, action_label_vi) = if diag.fox_dna.is_bo_cung_manipulated {
        ("AVOID", "Đứng Ngoài · Tránh Cổ Phiếu Bo Cung")
    } else if in_bear_cycle || medio_downtrend_veto {
        if is_derivatives_t0 {
            if pa_nukida
                .active_123bo
                .is_some_and(|b| b.direction == NukidaDirection::Short)
                && !pa_nukida.wick_sweep_penalty
            {
                (
                    "SHORT_TRIGGER_S11",
                    "Kích Hoạt SHORT S11 (T+0 · Medio Downtrend + 123BO Short)",
                )
            } else if pa_nukida
                .active_123bo
                .is_some_and(|b| b.direction == NukidaDirection::Long)
                && pa_nukida.counter_trend_finger_allowed
            {
                (
                    "FINGER_REVERSAL_LONG_S11",
                    "Độc Chiêu Mô Hình Ngón Tay Đảo Chiều LONG (S11 · Room ≥ 2.5R)",
                )
            } else {
                (
                    "WATCH_SHORT_S11",
                    "Canh SHORT Theo S11 (T+0 · Dưới Keylevel Giảm Medio)",
                )
            }
        } else {
            (
                "STAND_ASIDE_OR_REDUCE",
                "Đứng Ngoài / Canh Hồi Hạ Tỷ Trọng (Tránh Bẫy Hộp 6–7–8 / Downtrend Medio)",
            )
        }
    } else if is_dt3_speculative_blocked {
        (
            "AVOID",
            "Đứng Ngoài · Chặn Cứng Tầng Đầu Cơ DT3 / Trà Đá (Chỉ Đánh DT1+DT2)",
        )
    } else if is_derivatives_t0 {
        if qmv_cycle.node == QmvCycleNode::Node5DistributionBox
            || qmv_vpa.vpa_state == QmvVpaRegimeState::ChristmasTreeClimax
        {
            (
                "DEFENSIVE_TRIM",
                "Cảnh Báo Phân Phối / Cây Thông Noel — Hạ Tỷ Trọng Bảo Vệ Lãi",
            )
        } else if pa_nukida
            .active_123bo
            .is_some_and(|b| b.direction == NukidaDirection::Long)
            && !pa_nukida.wick_sweep_penalty
            && (qmv_vpa.rvol_sma5.unwrap_or(0.0) >= 1.1 || pa_nukida.is_finger_pattern)
            && (nukida_rr_ok || zone_rr_ok)
        {
            if pa_nukida.is_finger_pattern {
                (
                    "STRONG_TRIGGER",
                    "Kích Hoạt Điểm Nổ Ngón Tay 123BO (S11 T+0 · Room-to-Left Đạt)",
                )
            } else {
                (
                    "STRONG_TRIGGER",
                    "Kích Hoạt LONG S11 (T+0 · Medio Uptrend + 123BO + VPA SMA5)",
                )
            }
        } else if pa_medio.pullback_ended_trigger && (choch_rr_ok || zone_rr_ok) {
            (
                "BUY_PULLBACK_END",
                "Kích Hoạt CHoCH Kết Thúc Sóng Hồi Thuận Xu Hướng Medio (T+0)",
            )
        } else {
            (
                "WAIT_AT_KEYLEVEL",
                "Kiên Nhẫn Chờ Giá Hồi Về Keylevel / Hình Thành 123BO (S11 T+0)",
            )
        }
    } else if qmv_cycle.node == QmvCycleNode::Node5DistributionBox
        || qmv_vpa.vpa_state == QmvVpaRegimeState::ChristmasTreeClimax
        || v4_sig.as_ref().is_some_and(|s| {
            matches!(
                s.exit_signal,
                SumiV4ExitSignalKind::ChristmasTreeClimax
                    | SumiV4ExitSignalKind::ExtendedStallingHighVol
                    | SumiV4ExitSignalKind::ConsensusBearDivOutflow
            )
        })
    {
        (
            "DEFENSIVE_TRIM",
            "Cảnh Báo Phân Phối / Cây Thông Noel / Phân Kỳ Tiền Ra — Hạ Tỷ Trọng Bảo Vệ Lãi",
        )
    } else if v4_sig
        .as_ref()
        .is_some_and(|s| s.buy_signal == SumiV4BuySignalKind::TriggerM2BreakoutLvn)
    {
        (
            "STRONG_TRIGGER",
            "Kích Hoạt Điểm Mua M2 · Vượt Cản Mở Vào LVN (Tương ứng QMV Signal 4 · 1 Slot 12.5% NAV)",
        )
    } else if v4_sig
        .as_ref()
        .is_some_and(|s| s.buy_signal == SumiV4BuySignalKind::TriggerM3FlipRetest)
    {
        (
            "STRONG_TRIGGER",
            "Kích Hoạt Điểm Mua M3 · Retest Flip-Zone Tiết Cung 2A-2 (Tương ứng QMV Signal 3 · Mở Mới / Bồi Lệnh)",
        )
    } else if v4_sig
        .as_ref()
        .is_some_and(|s| s.buy_signal == SumiV4BuySignalKind::WatchM1Support)
    {
        (
            "WAIT_AT_KEYLEVEL",
            "Quan Sát Vùng Nền Tham Chiếu M1 · Chạm Đáy Hộp 20d (Tương ứng QMV Signal 1–2 · Không Nổ Full-Slot Tự Động)",
        )
    } else if qmv_blackbox.bear_signal.is_some() || qmv_vpa.kill_green {
        (
            "DEFENSIVE_TRIM",
            "Hạ Tỷ Trọng / Chặn Lãi Bảo Vệ Thành Quả (Bảo Vệ Mốc 2/3 Sóng & SMA50)",
        )
    } else if v4_sig.as_ref().is_some_and(|s| s.tier1_overall_pass)
        && !pa_medio.in_no_mans_land
        && v4_hvn_rr_ok
    {
        (
            "WAIT_AT_KEYLEVEL",
            "Đạt Tầng 1 Tiền Vào (BB v4.1) · Kiên Nhẫn Chờ M3 Retest Flip-Zone Tiết Cung Hoặc M2 Breakout LVN",
        )
    } else {
        (
            "WAIT_AT_KEYLEVEL",
            "Kiên Nhẫn Chờ Phễu 2 Bước Sumi v4 (M2 Breakout LVN / M3 Retest Flip-Zone Tiết Cung)",
        )
    };

    diag.action_stance = action_stance.to_owned();
    diag.action_label_vi = action_label_vi.to_owned();
    diag.fox_advocate_warnings = warnings;
}

/// Evaluates `CAND_K` / `CAND_Q`'s Point-in-Time (`PIT`) Quarterly `U6 QualityAndAntiDilutionVeto`
/// strictly causally at `as_of_ts_sec` (`public_visible_ts <= as_of_ts_sec`, `<= 280d` filing freshness,
/// vetoing enterprises that stopped/evaded filing quarterly BCTC `> 280` days).
#[must_use]
pub fn evaluate_live_u6_pit_bctc_gate(
    obs: &[PitFundamentalObs],
    as_of_ts_sec: i64,
    money_tier: QmvMoneyTier,
    sector_group: QmvSectorGroup,
) -> LivePitBctcGateEvaluation {
    evaluate_live_u6_pit_bctc_gate_with_context(
        obs,
        as_of_ts_sec,
        money_tier,
        sector_group,
        !obs.is_empty(),
        None,
    )
}

/// Evaluates `CAND_Q`'s Point-in-Time (`PIT`) Quarterly `U6` Gate with full disclosure-era context:
/// 1. Hard-vetoes any enterprise that previously filed BCTC and then stopped/evaded filing for `> 280` days.
/// 2. Hard-vetoes any enterprise listed `> 280` days (`listed_span_sec > 280 * 86_400`) in the
///    full-coverage era (`>= 2018-07-01`) that has zero visible BCTC filings when `pit_universe_populated` is `true`.
#[must_use]
pub fn evaluate_live_u6_pit_bctc_gate_with_context(
    obs: &[PitFundamentalObs],
    as_of_ts_sec: i64,
    money_tier: QmvMoneyTier,
    sector_group: QmvSectorGroup,
    pit_universe_populated: bool,
    listed_span_sec: Option<i64>,
) -> LivePitBctcGateEvaluation {
    let ts_sec = if as_of_ts_sec > 100_000_000_000 {
        as_of_ts_sec.div_euclid(1_000)
    } else {
        as_of_ts_sec
    };
    let mut visible: Vec<PitFundamentalObs> = obs
        .iter()
        .copied()
        .filter(|r| {
            let vis = if r.public_visible_ts > 100_000_000_000 {
                r.public_visible_ts.div_euclid(1_000)
            } else {
                r.public_visible_ts
            };
            vis <= ts_sec
        })
        .collect();
    if visible.is_empty() {
        let missing_in_full_era = pit_universe_populated
            && ts_sec >= FULL_PIT_BCTC_ERA_START_SEC
            && listed_span_sec.unwrap_or(0) > 280 * 86_400;
        if missing_in_full_era {
            return LivePitBctcGateEvaluation {
                has_pit_bctc: false,
                stale_or_missing_bctc_veto: true,
                u6_passed: false,
                u6_veto_reason_vi: Some(
                    "CỔNG CHẶN U6 BCTC: Cổ phiếu niêm yết trên 280 ngày trong kỷ nguyên dữ liệu đầy đủ (từ 2018) nhưng không có BCTC Quý hợp lệ — CẤM MUA!"
                        .to_owned(),
                ),
                rationale_tag_vi: Some("[PIT BCTC: KHÔNG NỘP BCTC QUÝ > 280d]".to_owned()),
                ..LivePitBctcGateEvaluation::default()
            };
        }
        return LivePitBctcGateEvaluation {
            has_pit_bctc: false,
            u6_passed: true,
            ..LivePitBctcGateEvaluation::default()
        };
    }
    visible.sort_by_key(|r| (r.fiscal_year, r.fiscal_quarter, r.public_visible_ts));
    let cur_f = *visible.last().unwrap();
    let (q_end_m, q_end_d) = match cur_f.fiscal_quarter {
        1 => (3, 31),
        2 => (6, 30),
        3 => (9, 30),
        _ => (12, 31),
    };
    let period_end_sec =
        days_from_civil(cur_f.fiscal_year, q_end_m, q_end_d).saturating_mul(86_400);
    if ts_sec > period_end_sec.saturating_add(280 * 86_400) {
        if ts_sec >= FULL_PIT_BCTC_ERA_START_SEC {
            let stale_days = (ts_sec - period_end_sec).div_euclid(86_400);
            let q_lbl = format!("Q{}/{}", cur_f.fiscal_quarter, cur_f.fiscal_year);
            return LivePitBctcGateEvaluation {
                has_pit_bctc: false,
                stale_or_missing_bctc_veto: true,
                fiscal_year: Some(cur_f.fiscal_year),
                fiscal_quarter: Some(cur_f.fiscal_quarter),
                quarter_label: Some(q_lbl.clone()),
                u6_passed: false,
                u6_veto_reason_vi: Some(format!(
                    "CỔNG CHẶN U6 BCTC: Doanh nghiệp ngưng/trốn công bố BCTC Quý quá 280 ngày ({stale_days} ngày kể từ {q_lbl}) — CẤM MUA!"
                )),
                rationale_tag_vi: Some(format!("[PIT {q_lbl}: QUÁ HẠN BCTC {stale_days}d > 280d]")),
                ..LivePitBctcGateEvaluation::default()
            };
        }
        return LivePitBctcGateEvaluation {
            has_pit_bctc: false,
            u6_passed: true,
            ..LivePitBctcGateEvaluation::default()
        };
    }

    let dilution_drag = if let Some(d) = cur_f.dilution_pct {
        d.max(0.0)
    } else if let (Some(np_g), Some(eps_g)) = (cur_f.net_profit_yoy_pct, cur_f.eps_yoy_pct)
        && eps_g > -99.5
        && np_g < 499.9
    {
        (((1.0 + np_g * 0.01) / (1.0 + eps_g * 0.01) - 1.0) * 100.0).max(0.0)
    } else {
        0.0
    };

    let mut roe_yoy_delta_pct = None;
    if let Some(cur_roe) = cur_f.roe_pct {
        for pf in visible[..visible.len() - 1].iter().rev() {
            if pf.fiscal_year == cur_f.fiscal_year - 1 && pf.fiscal_quarter == cur_f.fiscal_quarter
            {
                if let Some(prev_roe) = pf.roe_pct {
                    roe_yoy_delta_pct = Some(cur_roe - prev_roe);
                }
                break;
            }
        }
    }

    let is_dt1_financial_cap_raise =
        money_tier == QmvMoneyTier::Dt1 && sector_group == QmvSectorGroup::Group1FinancialLeverage;
    let dil_roe_min = if is_dt1_financial_cap_raise {
        6.0
    } else {
        11.0
    };

    let mut u6_passed = true;
    let mut u6_veto_reason_vi = None;
    if cur_f.eps_ttm.is_some_and(|e| e <= 0.0) || cur_f.roe_pct.is_some_and(|r| r <= 0.0) {
        u6_passed = false;
        u6_veto_reason_vi = Some(
            "CỔNG CHẶN U6 BCTC: Doanh nghiệp lỗ TTM hoặc Vốn CSH âm (EPS TTM ≤ 0 hoặc ROE ≤ 0%) — CẤM MUA!"
                .to_owned(),
        );
    } else if dilution_drag >= 20.0
        && cur_f.roe_pct.unwrap_or(0.0) < dil_roe_min
        && cur_f.eps_yoy_pct.unwrap_or(-10.0) < 5.0
    {
        u6_passed = false;
        u6_veto_reason_vi = Some(format!(
            "CỔNG CHẶN U6 CHỐNG PHA LOÃNG IAS-33: Phát hành thêm giấy pha loãng {dilution_drag:.1}% (≥ 20%) kèm ROE yếu {:.1}% (< {dil_roe_min:.0}%) — CẤM MUA!",
            cur_f.roe_pct.unwrap_or(0.0)
        ));
    } else if money_tier == QmvMoneyTier::Dt2 {
        if let Some(r) = cur_f.roe_pct
            && r < 3.5
        {
            u6_passed = false;
            u6_veto_reason_vi = Some(format!(
                "CỔNG CHẶN U6 BCTC: Midcap DT2 sinh lời quá mỏng (ROE {r:.1}% < 3.5%) — CẤM MUA!"
            ));
        } else if let Some(g) = cur_f.eps_yoy_pct
            && g <= -40.0
            && cur_f.roe_pct.unwrap_or(0.0) < 10.0
        {
            u6_passed = false;
            u6_veto_reason_vi = Some(format!(
                "CỔNG CHẶN U6 BCTC: Midcap DT2 suy thoái lợi nhuận gắt (EPS YoY {g:+.1}% ≤ -40%, ROE {:.1}% < 10%) — CẤM MUA!",
                cur_f.roe_pct.unwrap_or(0.0)
            ));
        }
    }

    let q_lbl = format!("Q{}/{}", cur_f.fiscal_quarter, cur_f.fiscal_year);
    let roe_txt = cur_f
        .roe_pct
        .map_or_else(|| "n/a".to_owned(), |r| format!("{r:.1}%"));
    let eps_txt = cur_f
        .eps_yoy_pct
        .map_or_else(|| "n/a".to_owned(), |g| format!("{g:+.1}%"));
    let tag =
        format!("[PIT {q_lbl}: ROE {roe_txt}, EPS YoY {eps_txt}, Dilution {dilution_drag:+.1}%]");

    LivePitBctcGateEvaluation {
        has_pit_bctc: true,
        stale_or_missing_bctc_veto: false,
        fiscal_year: Some(cur_f.fiscal_year),
        fiscal_quarter: Some(cur_f.fiscal_quarter),
        quarter_label: Some(q_lbl),
        eps_ttm: cur_f.eps_ttm,
        eps_yoy_pct: cur_f.eps_yoy_pct,
        roe_pct: cur_f.roe_pct,
        net_profit_yoy_pct: cur_f.net_profit_yoy_pct,
        dilution_pct: Some(dilution_drag),
        roe_yoy_delta_pct,
        u6_passed,
        u6_veto_reason_vi,
        rationale_tag_vi: Some(tag),
    }
}

/// Evaluates `CAND_Q`'s `U3` Relative-Strength (`RS20 / RS60` vs `HOSE:VNINDEX`), 120d Overhead-Supply,
/// Anti-SMA50-Chase, `BBS20 >= 88%` euphoria cap, and Narrow-`2/3` `DT2` Gate strictly causally on `candles`.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn evaluate_live_u3_technical_gate(
    candles: &[Candle],
    vnindex_candles: Option<&[Candle]>,
    money_tier: QmvMoneyTier,
    macro_ceiling: Option<MarketExposureCeiling>,
    vni_uptrend: Option<bool>,
    bbs20_pct: Option<f64>,
    cycle_node: QmvCycleNode,
    stars: u8,
) -> LiveU3TechnicalGateEvaluation {
    evaluate_live_u3_technical_gate_with_u7(
        candles,
        vnindex_candles,
        money_tier,
        macro_ceiling,
        vni_uptrend,
        bbs20_pct,
        None,
        cycle_node,
        stars,
    )
}

/// Evaluates `CAND_Q`'s `U3 + U7` Technical & Breadth-Divergence Gate (`Backtest == Live == MCP` parity):
/// - Enforces `RS20 >= 0` hard block + narrow-divergence RS floor whenever `index_breadth_divergence == Some(true)` (`U7`).
/// - Enforces `BBS20 >= 88.0%` euphoria step-down to `OneThird (1/3)` (blocking `DT2` midcaps, while keeping `[80%, 88%)` aligned with `AutonomousTraderSim`).
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn evaluate_live_u3_technical_gate_with_u7(
    candles: &[Candle],
    vnindex_candles: Option<&[Candle]>,
    money_tier: QmvMoneyTier,
    macro_ceiling: Option<MarketExposureCeiling>,
    vni_uptrend: Option<bool>,
    bbs20_pct: Option<f64>,
    index_breadth_divergence: Option<bool>,
    cycle_node: QmvCycleNode,
    stars: u8,
) -> LiveU3TechnicalGateEvaluation {
    let u7_div_active = index_breadth_divergence.unwrap_or(false);
    if candles.len() < 55 {
        return LiveU3TechnicalGateEvaluation {
            u7_index_breadth_divergence: u7_div_active,
            u3_passed: true,
            ..LiveU3TechnicalGateEvaluation::default()
        };
    }
    let last_idx = candles.len() - 1;
    let close = candles[last_idx].close;
    let closes: Vec<f64> = candles.iter().map(|b| b.close).collect();
    let sma20 = compute_sma_slices(&closes, 20);
    let sma50 = compute_sma_slices(&closes, 50);
    let ma20 = sma20[last_idx].unwrap_or(close);
    let ma50 = sma50[last_idx].unwrap_or(close);
    let ma50_prev5 = sma50[last_idx.saturating_sub(5)].unwrap_or(ma50);
    let ma50_rising = ma50 >= ma50_prev5 * 1.001;

    let stk_c20 = candles[last_idx.saturating_sub(20)].close.max(1e-6);
    let stk_c60 = candles[last_idx.saturating_sub(60)].close.max(1e-6);
    let stk_ret20 = (close - stk_c20) / stk_c20;
    let stk_ret60 = (close - stk_c60) / stk_c60;

    let (vni_ret20, vni_ret60, inferred_vni_up) = if let Some(vni) = vnindex_candles
        && vni.len() >= 25
    {
        let last_ts = candles[last_idx].timestamp;
        let k = vni.partition_point(|b| b.timestamp <= last_ts);
        let vi = if k > 0 { k - 1 } else { vni.len() - 1 };
        let vc = vni[vi].close;
        let vc20 = vni[vi.saturating_sub(20)].close.max(1e-6);
        let vc60 = vni[vi.saturating_sub(60)].close.max(1e-6);
        let v_closes: Vec<f64> = vni[..=vi].iter().map(|b| b.close).collect();
        let vm20 = compute_sma_slices(&v_closes, 20)
            .last()
            .copied()
            .flatten()
            .unwrap_or(vc);
        let vm50 = compute_sma_slices(&v_closes, 50)
            .last()
            .copied()
            .flatten()
            .unwrap_or(vc);
        (
            (vc - vc20) / vc20,
            (vc - vc60) / vc60,
            Some(vc >= vm50 && vm20 >= vm50 * 0.99),
        )
    } else {
        (0.0, 0.0, None)
    };

    let rs20 = stk_ret20 - vni_ret20;
    let rs60 = stk_ret60 - vni_ret60;
    let ext50 = if ma50 > 0.0 {
        (close - ma50) / ma50
    } else {
        0.0
    };
    let hi_120 = candles[last_idx.saturating_sub(120)..=last_idx]
        .iter()
        .fold(f64::NEG_INFINITY, |a, b| a.max(b.high));
    let dd_120 = if hi_120 > 0.0 {
        ((hi_120 - close) / hi_120).max(0.0)
    } else {
        0.0
    };

    let is_high_tight_flag_leader = money_tier == QmvMoneyTier::Dt1
        && cycle_node == QmvCycleNode::Node2Reaccum
        && close >= ma20
        && ma20 >= ma50
        && ma50_rising
        && stars >= 4
        && rs20 >= 0.06
        && rs60 >= 0.10
        && ext50 < 0.24;

    let eff_vni_up = vni_uptrend.or(inferred_vni_up).unwrap_or(true);
    let bbs20_overheated_88 = bbs20_pct.is_some_and(|b| b >= 88.0);
    let eff_ceiling = match macro_ceiling {
        Some(MarketExposureCeiling::CashZero) => Some(MarketExposureCeiling::CashZero),
        Some(c) if bbs20_overheated_88 && c != MarketExposureCeiling::OneThird => {
            Some(MarketExposureCeiling::OneThird)
        }
        Some(c) => Some(c),
        None if bbs20_overheated_88 => Some(MarketExposureCeiling::OneThird),
        None => None,
    };
    let narrow_divergence = !eff_vni_up || bbs20_pct.unwrap_or(60.0) < 55.0 || u7_div_active;
    let dt2_narrow_2_3_restricted =
        eff_ceiling == Some(MarketExposureCeiling::TwoThirds) && money_tier == QmvMoneyTier::Dt2;

    let mut u3_passed = true;
    let mut u3_veto_reason_vi = None;

    if !matches!(money_tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2) {
        u3_passed = false;
        u3_veto_reason_vi = Some(
            "Cổng U3 Phân Tầng: Chỉ mở mua tự động trên cổ phiếu thanh khoản tổ chức DT1 + DT2!"
                .to_owned(),
        );
    } else if eff_ceiling == Some(MarketExposureCeiling::CashZero) {
        u3_passed = false;
        u3_veto_reason_vi = Some(
            "Cổng U3 (Trần 0/3 · 100% Tiền Mặt): Vĩ mô 9-Ball khóa 0/3 (Đổi gác / Suy yếu diện rộng) — cấm mở mới chiều Mua xu hướng trên cả DT1 & DT2!"
                .to_owned(),
        );
    } else if eff_ceiling == Some(MarketExposureCeiling::OneThird)
        && money_tier != QmvMoneyTier::Dt1
    {
        u3_passed = false;
        u3_veto_reason_vi = Some(if bbs20_overheated_88 {
            format!(
                "Cổng U3 Bão Hòa BBS20 ({:.1}% ≥ 88%): Hưng phấn quá nhiệt hạ trần 1/3 — cấm mở mới Midcap DT2!",
                bbs20_pct.unwrap_or(88.0)
            )
        } else {
            "Cổng U3 (Trần 1/3): Giai đoạn dò đáy 1/3 chỉ mở vị thế mới trên trụ DT1!".to_owned()
        });
    } else if close < hi_120 * 0.84 {
        u3_passed = false;
        u3_veto_reason_vi = Some(format!(
            "Cổng U3 (Cung treo 120p): Giá còn thấp hơn đỉnh 120 phiên {:.1}% (> 16%) — tránh kẹp cung!",
            dd_120 * 100.0
        ));
    } else if u7_div_active && rs20 < 0.0 {
        u3_passed = false;
        u3_veto_reason_vi = Some(format!(
            "Cổng U7 Phân Kỳ Kéo Trụ (Xanh vỏ đỏ lòng): Chặn mua cổ phiếu tụt hậu 20 phiên so với VNINDEX (RS20 {:+.1}% < 0%)!",
            rs20 * 100.0
        ));
    } else if money_tier == QmvMoneyTier::Dt2 {
        if rs60 < 0.0 || rs20 < 0.0 {
            u3_passed = false;
            u3_veto_reason_vi = Some(format!(
                "Cổng U3 RS (DT2): Sức mạnh tương đối yếu hơn VNINDEX (RS20 {:+.1}%, RS60 {:+.1}%)!",
                rs20 * 100.0,
                rs60 * 100.0
            ));
        } else if ext50 >= 0.12 && !is_high_tight_flag_leader {
            u3_passed = false;
            u3_veto_reason_vi = Some(format!(
                "Cổng U3 Chống Mua Đuổi (DT2): Giá kéo giãn {:+.1}% trên SMA50 (≥ +12%) — chờ tích lũy lại!",
                ext50 * 100.0
            ));
        }
    } else {
        // DT1 leader checks
        if narrow_divergence && rs60 < 0.01 && rs20 < 0.02 {
            u3_passed = false;
            u3_veto_reason_vi = Some(format!(
                "Cổng U3 RS (Phân hóa hẹp): Trụ DT1 cần RS60 ≥ +1% hoặc RS20 ≥ +2% (hiện RS20 {:+.1}%, RS60 {:+.1}%)!",
                rs20 * 100.0,
                rs60 * 100.0
            ));
        } else if !narrow_divergence && rs60 < -0.02 && rs20 < 0.0 {
            u3_passed = false;
            u3_veto_reason_vi = Some(format!(
                "Cổng U3 RS (DT1): Cổ phiếu tụt hậu so với VNINDEX (RS20 {:+.1}%, RS60 {:+.1}%)!",
                rs20 * 100.0,
                rs60 * 100.0
            ));
        } else if ext50 >= 0.18 && !is_high_tight_flag_leader {
            u3_passed = false;
            u3_veto_reason_vi = Some(format!(
                "Cổng U3 Chống Mua Đuổi (DT1): Giá kéo giãn {:+.1}% trên SMA50 (≥ +18%) — cấm FOMO!",
                ext50 * 100.0
            ));
        }
    }

    LiveU3TechnicalGateEvaluation {
        rs20_vs_vnindex_pct: Some(rs20 * 100.0),
        rs60_vs_vnindex_pct: Some(rs60 * 100.0),
        ext_sma50_pct: Some(ext50 * 100.0),
        dd_from_120d_high_pct: Some(dd_120 * 100.0),
        is_high_tight_flag_leader,
        dt2_narrow_2_3_restricted,
        u7_index_breadth_divergence: u7_div_active,
        u3_passed,
        u3_veto_reason_vi,
    }
}

/// Resolves a Vietnam cash equity's effective Point-in-Time `QmvMoneyTier` (`DT1 / DT2 / DT3`)
/// for single-symbol live surfaces (`QMV × PA Copilot`, `Sumi Agent`, `KT01`), enforcing:
/// - Hard `< 10,000 VND` unadjusted penny demotion to `DT3` (`CAND_K` invariant).
/// - Minimum `>= 15,000..20,000` 20-day average share liquidity floor.
/// - Dynamic `ADTV_20` classification (`>= 60B -> DT1`, `>= 10B -> DT2`, else `DT3`) when not in
///   static `lookup_qmv_profile` (replacing legacy `unwrap_or(Dt2)` survivorship bias).
#[must_use]
pub fn infer_live_equity_money_tier(
    known_tier: Option<QmvMoneyTier>,
    d1_candles: &[Candle],
    raw_unadjusted_close_vnd: Option<f64>,
) -> QmvMoneyTier {
    let last_close = d1_candles.last().map_or(0.0, |c| c.close);
    let norm_vnd = |px: f64| -> f64 {
        if px > 0.0 && px < 1_000.0 {
            px * 1_000.0
        } else {
            px
        }
    };
    if let Some(raw_px) = raw_unadjusted_close_vnd
        && raw_px.is_finite()
        && raw_px > 0.0
        && norm_vnd(raw_px) < 10_000.0
    {
        return QmvMoneyTier::Dt3;
    }
    let avg_vol_20 = if d1_candles.is_empty() {
        0.0
    } else {
        let win = &d1_candles[d1_candles.len().saturating_sub(20)..];
        win.iter()
            .map(|c| {
                if c.volume.is_finite() {
                    c.volume.max(0.0)
                } else {
                    0.0
                }
            })
            .sum::<f64>()
            / (win.len() as f64)
    };
    if d1_candles.len() >= 20 && avg_vol_20 < 15_000.0 {
        return QmvMoneyTier::Dt3;
    }
    if let Some(tier) = known_tier {
        return tier;
    }
    let px_for_liq = raw_unadjusted_close_vnd
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(norm_vnd)
        .unwrap_or_else(|| norm_vnd(last_close));
    if px_for_liq < 10_000.0 || avg_vol_20 < 20_000.0 {
        return QmvMoneyTier::Dt3;
    }
    let adtv_20_vnd = avg_vol_20 * px_for_liq;
    if adtv_20_vnd >= 60_000_000_000.0 {
        QmvMoneyTier::Dt1
    } else if adtv_20_vnd >= 10_000_000_000.0 || avg_vol_20 >= 400_000.0 {
        QmvMoneyTier::Dt2
    } else {
        QmvMoneyTier::Dt3
    }
}

/// Attaches `CAND_K` / `CAND_Q` `U6` (`PIT BCTC IAS-33`) & `U3` (`RS / Anti-Chase`) evaluations onto a live
/// [`QmvPaUnifiedDiagnosis`], enforcing single-brain veto parity on cash equities (`!is_derivatives_t0`).
#[allow(clippy::too_many_arguments)]
pub fn apply_live_cand_k_gates_to_diagnosis(
    diag: &mut QmvPaUnifiedDiagnosis,
    symbol: &str,
    candles: &[Candle],
    vnindex_candles: Option<&[Candle]>,
    pit_obs: &[PitFundamentalObs],
    effective_tier: QmvMoneyTier,
    macro_ceiling: Option<MarketExposureCeiling>,
    vni_uptrend: Option<bool>,
    bbs20_pct: Option<f64>,
    is_derivatives_t0: bool,
) {
    apply_live_cand_q_gates_to_diagnosis(
        diag,
        symbol,
        candles,
        vnindex_candles,
        pit_obs,
        effective_tier,
        macro_ceiling,
        vni_uptrend,
        bbs20_pct,
        None,
        !pit_obs.is_empty(),
        is_derivatives_t0,
    );
}

/// Attaches full `CAND_Q` (`U6 PIT BCTC + >280d filing guard + U3 RS/Anti-Chase + U7 Index-Breadth Divergence + BBS20 >= 88%`)
/// evaluations onto a live [`QmvPaUnifiedDiagnosis`].
#[allow(clippy::too_many_arguments)]
pub fn apply_live_cand_q_gates_to_diagnosis(
    diag: &mut QmvPaUnifiedDiagnosis,
    symbol: &str,
    candles: &[Candle],
    vnindex_candles: Option<&[Candle]>,
    pit_obs: &[PitFundamentalObs],
    effective_tier: QmvMoneyTier,
    macro_ceiling: Option<MarketExposureCeiling>,
    vni_uptrend: Option<bool>,
    bbs20_pct: Option<f64>,
    index_breadth_divergence: Option<bool>,
    pit_universe_populated: bool,
    is_derivatives_t0: bool,
) {
    if is_derivatives_t0 || candles.is_empty() {
        return;
    }
    let norm_sec = |ts: i64| -> i64 {
        if ts.abs() > 100_000_000_000 {
            ts.div_euclid(1_000)
        } else {
            ts
        }
    };
    let last_ts_sec = norm_sec(candles.last().unwrap().timestamp);
    let first_ts_sec = norm_sec(candles[0].timestamp);
    let listed_span_sec = Some(last_ts_sec.saturating_sub(first_ts_sec));
    let (sg, _) = resolve_vn_sector_and_group(symbol);
    let u6 = evaluate_live_u6_pit_bctc_gate_with_context(
        pit_obs,
        last_ts_sec,
        effective_tier,
        sg,
        pit_universe_populated,
        listed_span_sec,
    );
    let u3 = evaluate_live_u3_technical_gate_with_u7(
        candles,
        vnindex_candles,
        effective_tier,
        macro_ceiling,
        vni_uptrend,
        bbs20_pct,
        index_breadth_divergence,
        diag.qmv_cycle.node,
        diag.qmv_blackbox.stars,
    );

    let is_buy_stance = matches!(
        diag.action_stance.as_str(),
        "STRONG_TRIGGER" | "BUY_PULLBACK_END" | "DIAMOND_SPRING" | "ACCUMULATE_1_3"
    );

    if !u6.u6_passed {
        if let Some(ref reason) = u6.u6_veto_reason_vi
            && !diag.fox_advocate_warnings.contains(reason)
        {
            diag.fox_advocate_warnings.insert(0, reason.clone());
        }
        diag.action_stance = "AVOID".to_owned();
        diag.action_label_vi = if u6.stale_or_missing_bctc_veto {
            "Đứng Ngoài · Chặn Cứng Cổng U6 BCTC PIT (Ngưng / Trốn Nộp BCTC Quý Quá 280 Ngày)"
                .to_owned()
        } else {
            "Đứng Ngoài · Chặn Cứng Cổng U6 BCTC PIT (Lỗ TTM / Pha Loãng Giấy IAS-33)".to_owned()
        };
    } else if !u3.u3_passed {
        if let Some(ref reason) = u3.u3_veto_reason_vi
            && !diag.fox_advocate_warnings.contains(reason)
        {
            diag.fox_advocate_warnings.insert(0, reason.clone());
        }
        if is_buy_stance {
            if macro_ceiling == Some(MarketExposureCeiling::CashZero) {
                diag.action_stance = "STAND_ASIDE_OR_REDUCE".to_owned();
                diag.action_label_vi =
                    "Đứng Ngoài · Khóa Vĩ Mô 9-Ball 0/3 (100% Tiền Mặt — Cấm Mở Mua Xu Hướng)"
                        .to_owned();
            } else if u3.u7_index_breadth_divergence && u3.rs20_vs_vnindex_pct.unwrap_or(0.0) < 0.0
            {
                diag.action_stance = "STAND_ASIDE_OR_REDUCE".to_owned();
                diag.action_label_vi =
                    "Đứng Ngoài · Chặn Cổng U7 Phân Kỳ Kéo Trụ (RS20 < 0% Tụt Lại Sau VNINDEX)"
                        .to_owned();
            } else if u3.ext_sma50_pct.unwrap_or(0.0) >= 12.0 {
                diag.action_stance = "WAIT_AT_KEYLEVEL".to_owned();
                diag.action_label_vi =
                    "Chờ Hồi Nền · Cổng U3 Chống Mua Đuổi Kéo Giãn Trên SMA50".to_owned();
            } else {
                diag.action_stance = "STAND_ASIDE_OR_REDUCE".to_owned();
                diag.action_label_vi =
                    "Đứng Ngoài · Chưa Đạt Cổng U3 Sức Mạnh Tương Đối RS / Cung Treo 120p"
                        .to_owned();
            }
        }
    }

    diag.pit_bctc_gate = Some(u6);
    diag.u3_technical_gate = Some(u3);
}

#[cfg(test)]
mod v331_parity_tests {
    use super::*;

    fn mk_bar(day: i64, close: f64) -> Candle {
        Candle {
            timestamp: 1_700_000_000 + day * 86_400,
            date_label: format!("D{day}"),
            open: close * 0.996,
            high: close * 1.006,
            low: close * 0.992,
            close,
            volume: 1_000_000.0,
        }
    }

    #[test]
    fn v331_u6_gate_blocks_stale_bctc_over_280d_and_full_era_unfiled_shells() {
        let q1_2023_vis = days_from_civil(2023, 5, 15) * 86_400;
        let obs = vec![PitFundamentalObs {
            fiscal_year: 2023,
            fiscal_quarter: 1,
            public_visible_ts: q1_2023_vis,
            eps_ttm: Some(2_500.0),
            eps_yoy_pct: Some(15.0),
            roe_pct: Some(16.0),
            net_profit_yoy_pct: Some(15.0),
            dilution_pct: Some(0.0),
        }];

        // At +250 days after 2023-03-31 (`<= 280d`): still valid and passes U6!
        let ok_ts = days_from_civil(2023, 3, 31) * 86_400 + 250 * 86_400;
        let ev_ok = evaluate_live_u6_pit_bctc_gate(
            &obs,
            ok_ts,
            QmvMoneyTier::Dt1,
            QmvSectorGroup::Group2OperatingCycle,
        );
        assert!(ev_ok.has_pit_bctc && ev_ok.u6_passed);

        // At +285 days after 2023-03-31 (`> 280d`): company evaded BCTC -> MUST VETO (`u6_passed == false`)!
        let stale_ts = days_from_civil(2023, 3, 31) * 86_400 + 285 * 86_400;
        let ev_stale = evaluate_live_u6_pit_bctc_gate(
            &obs,
            stale_ts,
            QmvMoneyTier::Dt1,
            QmvSectorGroup::Group2OperatingCycle,
        );
        assert!(!ev_stale.has_pit_bctc);
        assert!(ev_stale.stale_or_missing_bctc_veto);
        assert!(
            !ev_stale.u6_passed,
            "Company evading BCTC > 280 days MUST fail U6, got {ev_stale:?}"
        );

        // Full-coverage era (`2024`) stock listed > 280 days with 0 BCTC filings when `pit_universe_populated == true`:
        let ts_2024 = days_from_civil(2024, 6, 1) * 86_400;
        let ev_unfiled = evaluate_live_u6_pit_bctc_gate_with_context(
            &[],
            ts_2024,
            QmvMoneyTier::Dt2,
            QmvSectorGroup::Group2OperatingCycle,
            true,
            Some(400 * 86_400),
        );
        assert!(ev_unfiled.stale_or_missing_bctc_veto);
        assert!(!ev_unfiled.u6_passed);

        // Brand-new IPO listed only 100 days (`<= 280d`) in 2024 is NOT falsely accused of BCTC evasion:
        let ev_ipo = evaluate_live_u6_pit_bctc_gate_with_context(
            &[],
            ts_2024,
            QmvMoneyTier::Dt2,
            QmvSectorGroup::Group2OperatingCycle,
            true,
            Some(100 * 86_400),
        );
        assert!(ev_ipo.u6_passed);
    }

    #[test]
    fn v331_u3_u7_and_bbs20_88_parity_between_live_and_cand_q() {
        // DT1 stock with strong 60d gain (+12% -> RS60 > +4%) that stalls over last 20d (+1% vs VNI +5% -> RS20 = -4% < 0%):
        let vni: Vec<Candle> = (0..80)
            .map(|d| {
                let px = if d < 60 {
                    1_200.0 + (d as f64) * 0.6
                } else {
                    1_236.0 + ((d - 60) as f64) * 3.2
                };
                mk_bar(d, px)
            })
            .collect();
        let stk_dt1: Vec<Candle> = (0..80)
            .map(|d| {
                let px = if d < 60 {
                    40_000.0 + (d as f64) * 100.0
                } else {
                    46_000.0 + ((d - 60) as f64) * 20.0
                };
                mk_bar(d, px)
            })
            .collect();

        // Without U7 (`index_breadth_divergence == Some(false)`): DT1 with RS60 > +1% passes U3!
        let u3_no_u7 = evaluate_live_u3_technical_gate_with_u7(
            &stk_dt1,
            Some(&vni),
            QmvMoneyTier::Dt1,
            Some(MarketExposureCeiling::TwoThirds),
            Some(true),
            Some(62.0),
            Some(false),
            QmvCycleNode::Node1BreakoutStageD,
            4,
        );
        assert!(u3_no_u7.u3_passed, "Expected pass without U7: {u3_no_u7:?}");

        // With U7 (`index_breadth_divergence == Some(true)`): RS20 < 0% MUST be hard-blocked identically to CAND_Q!
        let u3_with_u7 = evaluate_live_u3_technical_gate_with_u7(
            &stk_dt1,
            Some(&vni),
            QmvMoneyTier::Dt1,
            Some(MarketExposureCeiling::TwoThirds),
            Some(true),
            Some(62.0),
            Some(true),
            QmvCycleNode::Node1BreakoutStageD,
            4,
        );
        assert!(!u3_with_u7.u3_passed);
        assert!(u3_with_u7.u7_index_breadth_divergence);
        assert!(
            u3_with_u7
                .u3_veto_reason_vi
                .as_deref()
                .unwrap_or("")
                .contains("U7")
        );

        // BBS20 85% (< 88%) vs 90% (>= 88%) on a strong DT2 leader:
        let stk_dt2: Vec<Candle> = (0..80)
            .map(|d| mk_bar(d, 30_000.0 + (d as f64) * 140.0))
            .collect();
        let dt2_at_85 = evaluate_live_u3_technical_gate_with_u7(
            &stk_dt2,
            Some(&vni),
            QmvMoneyTier::Dt2,
            None,
            Some(true),
            Some(85.0),
            Some(false),
            QmvCycleNode::Node1BreakoutStageD,
            4,
        );
        assert!(dt2_at_85.u3_passed);

        let dt2_at_90 = evaluate_live_u3_technical_gate_with_u7(
            &stk_dt2,
            Some(&vni),
            QmvMoneyTier::Dt2,
            None,
            Some(true),
            Some(90.0),
            Some(false),
            QmvCycleNode::Node1BreakoutStageD,
            4,
        );
        assert!(!dt2_at_90.u3_passed);

        // `0/3 CashZero` ("Đổi gác" / Bearish Contraction) MUST block even DT1 trend breakouts (`Backtest == Live == MCP`)!
        let dt1_at_cash_zero = evaluate_live_u3_technical_gate_with_u7(
            &stk_dt2,
            Some(&vni),
            QmvMoneyTier::Dt1,
            Some(MarketExposureCeiling::CashZero),
            Some(true),
            Some(35.0),
            Some(false),
            QmvCycleNode::Node1BreakoutStageD,
            4,
        );
        assert!(
            !dt1_at_cash_zero.u3_passed,
            "DT1 trend buys must NEVER pass U3 when 9-Ball macro ceiling is 0/3 CashZero: {dt1_at_cash_zero:?}"
        );
        let mut diag_dt1 = evaluate_qmv_pa_unified_diagnosis_for_symbol(
            Some("HOSE:FPT"),
            &stk_dt2,
            Some(&vni),
            Some(41_000.0),
            0.07,
            Some(QmvMoneyTier::Dt1),
            false,
        )
        .expect("diagnosis");
        diag_dt1.action_stance = "STRONG_TRIGGER".to_owned();
        apply_live_cand_q_gates_to_diagnosis(
            &mut diag_dt1,
            "FPT",
            &stk_dt2,
            Some(&vni),
            &[],
            QmvMoneyTier::Dt1,
            Some(MarketExposureCeiling::CashZero),
            Some(true),
            Some(35.0),
            Some(false),
            false,
            false,
        );
        assert_eq!(diag_dt1.action_stance, "STAND_ASIDE_OR_REDUCE");
        assert!(diag_dt1.action_label_vi.contains("0/3"));
    }

    #[test]
    fn test_causal_stock_dna_series_zero_lookahead_and_no_static_2026_leak() {
        let n = 120_usize;
        let mut vni = Vec::with_capacity(n);
        let mut base_candles = Vec::with_capacity(n);
        let mut px = 20_000.0_f64;

        for i in 0..n {
            let ts = (17_000_i64 + i as i64) * 86_400;
            let v_px = 1_000.0 + (i as f64) * 2.5 + ((i as f64) * 0.2).sin() * 9.0;
            vni.push(Candle {
                timestamp: ts,
                date_label: format!("V{i:03}"),
                open: v_px * 0.997,
                high: v_px * 1.008,
                low: v_px * 0.992,
                close: v_px,
                volume: 500_000_000.0,
            });

            if i == 80 {
                px = 23_500.0;
            } else if (85..105).contains(&i) {
                // Tight 20-bar consolidation box `[23_600 .. 24_100]` so bar 105 is an unmistakable 20-bar high breakout!
                px = 23_800.0 + ((i % 4) as f64) * 50.0;
            } else if i == 105 {
                px = 26_000.0;
            } else {
                px *= 1.0 + 0.001 + ((i as f64) * 0.31).sin() * 0.012;
            }
            let vol = if i == 80 || i == 105 {
                2_200_000.0
            } else {
                850_000.0 + ((i % 9) as f64) * 70_000.0
            };
            base_candles.push(Candle {
                timestamp: ts,
                date_label: format!("S{i:03}"),
                open: px * 0.985,
                high: px * 1.012,
                low: px * 0.980,
                close: px,
                volume: vol,
            });
        }

        // Branch A: bars 106..=108 rally +12% (successful breakout at k=105)
        let mut rally_future = base_candles.clone();
        for bar in &mut rally_future[106..=110] {
            bar.close *= 1.12;
            bar.high = bar.close * 1.01;
        }
        // Branch B: bars 106..=108 crash -18% (severe T+3 bull-trap at k=105!)
        let mut crash_future = base_candles.clone();
        for bar in &mut crash_future[106..=110] {
            bar.close *= 0.82;
            bar.low = bar.close * 0.99;
        }

        let dna_rally =
            compute_causal_stock_dna_series(Some("HOSE:FPT"), &rally_future, Some(&vni));
        let dna_crash =
            compute_causal_stock_dna_series(Some("HOSE:FPT"), &crash_future, Some(&vni));

        // At `t = 105`, bars `106..=110` are strictly in the future, so the ENTIRE `CausalStockDnaBarPoint` MUST match bit-for-bit!
        assert_eq!(
            dna_rally[105], dna_crash[105],
            "Zero-lookahead violation at t=105: future bars 106..110 leaked into bar 105!"
        );
        // At `t = 105, 106, 107` (`k + 3 = 108 > t`), breakout `k = 105` MUST NOT be counted in breakout/trap stats yet!
        for t_check in [105_usize, 106, 107] {
            assert_eq!(
                dna_rally[t_check].breakout_sample_count, dna_crash[t_check].breakout_sample_count,
                "Breakout k=105 counted prematurely at t={t_check} before k+3=108!"
            );
            assert_eq!(
                dna_rally[t_check].bull_trap_t3_rate_pct.to_bits(),
                dna_crash[t_check].bull_trap_t3_rate_pct.to_bits(),
                "Bull-trap T+3 rate leaked k=105 outcome at t={t_check} before k+3=108!"
            );
        }
        // Once `t = 108` (`k + 3 <= t`), the resolved T+3 outcome is causally visible and diverges between branches!
        assert!(
            dna_crash[108].bull_trap_t3_rate_pct > dna_rally[108].bull_trap_t3_rate_pct,
            "At t=108 (k+3 <= t), crash branch trap rate ({}) must exceed rally branch ({})",
            dna_crash[108].bull_trap_t3_rate_pct,
            dna_rally[108].bull_trap_t3_rate_pct
        );

        // 30-Cut prefix bit-exactness on `compute_causal_stock_dna_series`
        for cut in 0..30 {
            let t_cut = 25 + (cut * (n - 26)) / 29;
            let sub = compute_causal_stock_dna_series(
                Some("HOSE:FPT"),
                &crash_future[..=t_cut],
                Some(&vni[..=t_cut]),
            );
            assert_eq!(
                sub[t_cut], dna_crash[t_cut],
                "DNA prefix mismatch at cut {t_cut}"
            );
        }

        // Verify zero static 2026 `lookup_qmv_profile` leak when historical PIT `known_money_tier` is supplied:
        // In static 2026 snapshot `HOSE:FPT` is `DT1` / `"TECH"`, so passing historical `Some(QmvMoneyTier::Dt2)`
        // MUST emit `"DT2"` and `None` sector_code (zero static 2026 lookup!).
        let prof_hist_dt2 = compute_fox_dna_profile_for_symbol(
            Some("HOSE:FPT"),
            &base_candles[..90],
            Some(&vni[..90]),
            Some(25_000.0),
            0.07,
            Some(QmvMoneyTier::Dt2),
        );
        assert_eq!(prof_hist_dt2.money_tier_code.as_deref(), Some("DT2"));
        assert_eq!(
            prof_hist_dt2.sector_code, None,
            "Historical PIT evaluation must NOT leak static 2026 lookup_qmv_profile sector_code"
        );

        // Upg-6 (`Sumi v4.3`): `FoxDnaProfile` never recommends deprecated live `S2` or legacy `S10`
        let prof_dt1 = compute_fox_dna_profile_with_taxonomy(
            Some("HOSE:FPT"),
            &base_candles[..90],
            Some(&vni[..90]),
            Some(95_000.0),
            0.07,
            Some(QmvMoneyTier::Dt1),
            Some(QmvSector::TechnologyTelecom),
        );
        assert!(
            !prof_dt1
                .recommended_playbooks
                .iter()
                .any(|p| p == "S2" || p == "S10")
        );
        assert_eq!(prof_dt1.sector_code.as_deref(), Some("TECH_TELECOM"));
    }
}
