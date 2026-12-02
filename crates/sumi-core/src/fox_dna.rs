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

use crate::data::{Timeframe, aggregate_ohlcv};
use crate::indicators::moving_averages::{compute_ema_slices, compute_sma_slices};
use crate::indicators::oscillators::{compute_atr, compute_macd_slices, compute_rsi_slices};
use crate::indicators::pa_medio::{
    MedioStructureBarPoint, MedioTrendState, compute_pa_medio_structure,
};
use crate::indicators::pa_nukida::{Nukida123BoBarPoint, NukidaDirection, compute_pa_nukida_123bo};
use crate::indicators::patterns::compute_qmv_vn_candles;
use crate::indicators::proxy_bb::{
    QmvBlackboxBarV2, QmvProxyReliabilityTier, compute_qmv_blackbox_v2_for_symbol,
};
use crate::indicators::qmv_cycle::{QmvCycleBarPoint, QmvCycleNode, compute_qmv_smart_money_cycle};
use crate::indicators::qmv_regime_div::{QmvRegimeDivBarPoint, compute_qmv_regime_ribbon_div};
use crate::indicators::qmv_vpa::{QmvVpaBarPoint, QmvVpaRegimeState, compute_qmv_merged_vpa};
use crate::indicators::qmv_zones::{QmvZoneBarPoint, compute_qmv_zone_3touch};
use crate::model::Candle;
use crate::scanner::qmv_universe::{QmvMoneyTier, lookup_qmv_profile};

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
    let qmv_prof = symbol_opt.and_then(lookup_qmv_profile);
    let resolved_tier = known_money_tier.or_else(|| qmv_prof.map(|p| p.money_tier));
    let sector_code = qmv_prof.map(|p| p.sector.code().to_owned());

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
            recommended_playbooks: vec!["S1".to_owned(), "S9".to_owned(), "S10".to_owned()],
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
    let atr14 = compute_atr(candles, 14);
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
    let vpa = compute_qmv_merged_vpa(candles, venue_limit_pct);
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

    // Best Oscillator (`RSI(14)` vs `MACD` vs `CCI(14)`)
    let rsi = compute_rsi_slices(&closes, 14);
    let macd = compute_macd_slices(&closes, 12, 26, 9);
    let mut rsi_hits = 0_usize;
    let mut macd_hits = 0_usize;
    for t in 30..n.saturating_sub(5) {
        if rsi[t].is_some_and(|r| r <= 32.0) && candles[t + 5].close > candles[t].close {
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
        "RSI(14)".to_owned()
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
                "S3".to_owned(),
                "S10".to_owned(),
                "S8".to_owned(),
                "S1".to_owned(),
                "S2".to_owned(),
            ]
        }
        FoxBehavioralClass::Dt3SpeculativeHighBeta => {
            vec!["AVOID_PENNY_DT3".to_owned()]
        }
        FoxBehavioralClass::Dt2SwingMidcap => {
            if bull_trap_t3_rate_pct >= 48.0 {
                vec![
                    "S8".to_owned(),
                    "S3".to_owned(),
                    "S10".to_owned(),
                    "S7".to_owned(),
                ]
            } else {
                vec![
                    "S10".to_owned(),
                    "S5".to_owned(),
                    "S3".to_owned(),
                    "S1".to_owned(),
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
}

/// Computes causal Weekly `EMA(200)` proximity and 120-bar drawdown for `S2` Safe Bottom validation.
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
    let mut fox_dna = compute_fox_dna_profile_for_symbol(
        symbol_opt,
        candles,
        vnindex_candles,
        unadjusted_close_vnd,
        venue_limit_pct,
        known_money_tier,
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
            fox_dna.recommended_playbooks =
                vec!["S11".to_owned(), "S9".to_owned(), "S10".to_owned()];
        }
    }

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

/// Re-evaluates `action_stance`, `action_label_vi`, and `fox_advocate_warnings` using the Unified
/// Vietnam Master–Servant Hierarchy (`QMV Macro/Cycle -> Medio Structure -> Nukida Trigger`).
///
/// Must also be called whenever `diag.qmv_blackbox` is upgraded in-place with authentic `Yumeko qmv_real`
/// (`has_qmv_real_override = true`) so `VN30` pillars and Banks immediately unlock `4★–5★` stances
/// instead of staying frozen at the `<= 3★` Proxy cap (Bottleneck #6 Fix).
pub fn recompute_diagnosis_after_blackbox_override(
    diag: &mut QmvPaUnifiedDiagnosis,
    candles: &[Candle],
    symbol_known: bool,
    is_derivatives_t0: bool,
    has_qmv_real_override: bool,
) {
    let last_px = diag.last_close;
    let qmv_vpa = diag.qmv_vpa;
    let qmv_zones = diag.qmv_zones;
    let qmv_cycle = diag.qmv_cycle;
    let qmv_regime_div = diag.qmv_regime_div;
    let qmv_blackbox = diag.qmv_blackbox;
    let pa_medio = diag.pa_medio;
    let pa_nukida = diag.pa_nukida;

    let in_bear_cycle = matches!(
        qmv_cycle.node,
        QmvCycleNode::Node6Breakdown
            | QmvCycleNode::Node7Redistrib
            | QmvCycleNode::Node8MarkdownPanic
    );
    let flow_strong = qmv_blackbox.stars >= 4
        || (!has_qmv_real_override
            && diag.blackbox_proxy_reliability == QmvProxyReliabilityTier::DistortedAtcPillar
            && qmv_blackbox.stars >= 3
            && qmv_blackbox.tmc > qmv_blackbox.tma20
            && qmv_blackbox.z50_safe_t20 >= 50.0);

    // Conflict #2 Fix (VN Master-Servant): When QMV Cycle is already in confirmed Stage-D / Markup
    // (`Node 1/2/3`) with strong institutional flow, a slightly lagging Medio `imp_keylevel` (`<= 2.5%` overhead)
    // permits an early `1/3` probe rather than a blind hard veto.
    let medio_stage_d_override = !is_derivatives_t0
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
            .is_some_and(|kl| last_px >= kl * 0.975);
    let medio_downtrend_veto =
        pa_medio.trend == MedioTrendState::Downtrend && !medio_stage_d_override;

    let is_dt3_speculative_blocked = symbol_known
        && !is_derivatives_t0
        && matches!(
            diag.fox_dna.behavioral_class,
            FoxBehavioralClass::Dt3SpeculativeHighBeta | FoxBehavioralClass::TraDaPennyUnder10k
        );
    let s2_tier_eligible = !symbol_known
        || diag.fox_dna.behavioral_class == FoxBehavioralClass::Dt1InstitutionalLeader;
    let valid_s2_bottom = s2_tier_eligible
        && is_valid_s2_safe_bottom_at_last_bar(candles, &qmv_cycle, &qmv_regime_div, &qmv_vpa);

    // Conflict #5 Fix: Setup-specific structural Reward:Risk instead of 55-bar box floor choke!
    let nukida_rr_ok = pa_nukida.active_123bo.is_some() && pa_nukida.room_to_opp_r >= 1.15;
    let choch_rr_ok = pa_medio.pullback_ended_trigger
        && pa_medio
            .borrowed_tight_sl
            .is_some_and(|sl| last_px > sl * 1.005);
    let zone_rr_ok = qmv_zones.causal_rr_ratio.unwrap_or(1.5) >= 1.0;
    let any_rr_ok = nukida_rr_ok || choch_rr_ok || zone_rr_ok;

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
        } else if !valid_s2_bottom {
            warnings.push(format!(
                "CỔNG CHẶN CỨNG (Hard Structural Veto): Đang ở {:?} / Medio {:?} và CHƯA có tổ hợp bắt đáy S2 (Weekly EMA200 + Phân kỳ 3 đáy MACD/2 đáy RSI + Kill Nến Đỏ) — CẤM MUA MỚI!",
                qmv_cycle.node, pa_medio.trend
            ));
        }
    } else if medio_stage_d_override && pa_medio.trend == MedioTrendState::Downtrend {
        warnings.push(
            "QMV Chu kỳ Pha D & Dòng tiền đã xác nhận mạnh trong khi Keylevel cũ Medio còn sát phía trên (≤2.5%) — chỉ thăm dò tối đa Lô 1 (1/3)."
                .to_owned(),
        );
    }
    if pa_medio.in_no_mans_land {
        warnings.push(
            "Giá đang kéo rướn sát cản trên (No-Man's Land Medio) — cấm mua đuổi khi xa Keylevel."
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
    if pa_nukida.wick_sweep_penalty {
        warnings.push(
            "Cảnh báo Quét Râu Dài qua Đường Chạm (Nukida Bài 09) — làm giảm xác suất mẫu hình 123BO."
                .to_owned(),
        );
    }
    if !any_rr_ok {
        warnings.push(format!(
            "Tỷ lệ R:R nhân quả hiện tại ({:.2}) < 1.0 — chưa mở vị thế mới.",
            qmv_zones.causal_rr_ratio.unwrap_or(0.0)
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
            "Hồ sơ Fox DNA: Tỷ lệ xịt Breakout T+3 cao ({:.0}%) — ưu tiên mua Retest S8 hoặc Ichimoku S3.",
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
        } else if valid_s2_bottom {
            (
                "BOTTOM_PROBE_S2_1_3",
                "Thăm Dò Đáy An Toàn S2 (1/3 · Weekly EMA200 + Phân Kỳ + Kill Nến Đỏ)",
            )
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
    } else if qmv_cycle.node == QmvCycleNode::Node5DistributionBox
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
                "Kích Hoạt Điểm Nổ Ngón Tay 123BO (Xác Suất Cao + Room-to-Left Đạt)",
            )
        } else {
            (
                "STRONG_TRIGGER",
                "Kích Hoạt Điểm Nổ Tam Hợp (123BO + VPA SMA5 + R:R Đạt)",
            )
        }
    } else if pa_medio.pullback_ended_trigger && (choch_rr_ok || zone_rr_ok) {
        (
            "BUY_PULLBACK_END",
            "Mở Lô 1/3 · Kết Thúc Sóng Hồi CHoCH Thuận Xu Hướng Medio",
        )
    } else if pa_medio.diamond_confluence && qmv_vpa.spring {
        (
            "DIAMOND_SPRING",
            "Điểm Mua Kim Cương (Đỉnh Cũ == Fibo 0.5–0.618 + Spring)",
        )
    } else if flow_strong && !pa_medio.in_no_mans_land && zone_rr_ok {
        (
            "ACCUMULATE_1_3",
            "Thăm Dò Lô 1 (1/3) · Dòng Tiền Khỏe & Nền Hỗ Trợ Đạt R:R",
        )
    } else if qmv_blackbox.bear_signal.is_some() || qmv_vpa.kill_green {
        ("DEFENSIVE_TRIM", "Hạ Tỷ Trọng / Chặn Lãi Bảo Vệ Thành Quả")
    } else {
        (
            "WAIT_AT_KEYLEVEL",
            "Kiên Nhẫn Chờ Giá Hồi Về Keylevel / Hình Thành 123BO",
        )
    };

    diag.action_stance = action_stance.to_owned();
    diag.action_label_vi = action_label_vi.to_owned();
    diag.fox_advocate_warnings = warnings;
}
