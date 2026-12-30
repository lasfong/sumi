//! `Upg-4` (`Sumi v4.3`) — Strictly Causal Point-in-Time (`PIT <= t_ms`) Split-Adjusted Live
//! Valuation (`Live P/E, P/B, Market Cap Bn VND`) & Clamped `TTM Minority Leakage` Engine.
//!
//! Solves post-quarter corporate-action valuation without look-ahead bias (`0%` future `charter_capital`
//! or future candle reads) across both:
//! - **Branch A (`tradingview` `200`-bar window):** TradingView `Splits` adjusts solely for stock
//!   splits / stock dividends (`0%` cash-dividend distortion), so `|S_raw - 1.0| >= 0.015` directly
//!   captures every stock split / bonus / ESOP (`>= 1.5%`) while ignoring tick rounding noise.
//! - **Branch B (`cafef_*` historical window `2010–2025`):** Causally walks transitions `(k_q, k_t]`
//!   with `|step_k - 1.0| >= 0.045`, distinguishing genuine VSD physical share splits (via either
//!   volume-adjustment step parity `< 3%` OR exact VSD rational split table `±0.45%` excluding
//!   round-VND high-yield cash dividends such as `VEA 1.1620`, `NET 1.1093`, `MSH 1.1307`,
//!   `SJD 1.1291`, `ALC 1.4901`, `1.1473`, `1.1029`, `1.1020`, `1.1010`).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::pit_bctc_importer::EnrichedPitQuarterRow;

/// Minimal daily (`1D`) bar representation retaining `source` provenance (`"tradingview"`,
/// `"cafef_adjusted"`, `"cafef_spliced"`, `"cafef_raw"`) for Branch A vs. Branch B classification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourcedDailyBar {
    pub timestamp_ms: i64,
    pub close: f64,
    pub volume: f64,
    pub source: String,
}

/// Complete Point-in-Time split-adjusted live valuation & minority-leakage output at `t_ms`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PitLiveValuationSnapshot {
    pub quarter_label: String,
    pub fiscal_year: i32,
    pub fiscal_quarter: u8,
    pub period_end_ms: i64,
    pub public_visible_ts_ms: i64,
    /// Nominal unadjusted share price `P_raw(t)` in `VND/CP`.
    pub raw_close_vnd: f64,
    /// Post-quarter effective stock-split factor `S_post,eff(q -> t)` (`1.0` when no post-`q` share split).
    pub post_split_factor: f64,
    /// Estimated split-adjusted shares outstanding at `t_ms` (`CharterCapital_q / 10,000 * S_post,eff`).
    pub shares_outstanding: Option<f64>,
    /// Live market capitalization in **billion VND (`Tỷ VND = VND / 1e9`)**.
    pub market_cap_bn: Option<f64>,
    /// Live split-adjusted `P/E` in `(0.0, 500.0]` (`None` when `EPS_TTM <= 1.0 VND` or `> 500x`).
    pub pe: Option<f64>,
    /// Live split-adjusted `P/B` in `(0.0, 100.0]` (`None` when `Equity <= 1e6 VND` or `> 100x`).
    pub pb: Option<f64>,
    /// `ROE %` from the active PIT quarter `q`.
    pub roe_pct: Option<f64>,
    /// Clamped `[0.0, 100.0]` 4-quarter TTM (or single-quarter fallback) minority interest leakage `%`.
    pub minority_leakage_pct: Option<f64>,
    /// `"normal"` (`< 30%`), `"watch"` (`>= 30%`), `"severe"` (`>= 50%`), or `"unavailable"`.
    pub minority_leakage_tier: &'static str,
    /// Raised when `equity <= 0 || eps_ttm <= 0 || raw_pe < 1.8 || raw_pe > 120.0 || raw_pb < 0.20`.
    pub valuation_anomaly_flag: bool,
}

/// Standard VSD rational stock-split / stock-dividend / reverse-split ratios (`Upg-4` Branch B).
const VSD_RATIONAL_SPLIT_RATIOS: [f64; 27] = [
    // Forward splits / bonus shares / stock dividends (`5%` .. `200%`)
    1.05,
    1.06,
    1.07,
    1.08,
    1.10,
    1.12,
    1.15,
    1.20,
    1.25,
    1.30,
    4.0 / 3.0, // 1.3333333 (3:1 bonus)
    1.35,
    1.40,
    1.50,
    1.60,
    1.80,
    2.00,
    2.50,
    3.00,
    // Reverse splits (`gộp CP 0.50..0.90`)
    0.50,
    0.60,
    2.0 / 3.0,
    0.70,
    0.75,
    0.80,
    0.85,
    0.90,
];

#[derive(Debug, Clone, Copy)]
struct PairedDay<'a> {
    timestamp_ms: i64,
    s_close: f64,
    s_vol: f64,
    s_source: &'a str,
    u_close: f64,
    u_vol: f64,
}

fn match_vsd_rational_split_ratio(step_k: f64) -> Option<f64> {
    let mut best: Option<(f64, f64)> = None;
    for ratio in VSD_RATIONAL_SPLIT_RATIOS {
        let rel_err = ((step_k - ratio) / ratio).abs();
        if rel_err <= 0.0045 && best.is_none_or(|(_, b_err)| rel_err < b_err) {
            best = Some((ratio, rel_err));
        }
    }
    best.map(|(r, _)| r)
}

fn is_characteristic_round_cash_dividend(
    pairs: &[PairedDay<'_>],
    k: usize,
    step_k: f64,
    matched_ratio: f64,
) -> bool {
    if step_k <= 1.0 {
        return false;
    }
    let prev = pairs[k - 1];
    let curr = pairs[k];
    let u_prev = prev.u_close;
    if !u_prev.is_finite() || u_prev <= 0.0 {
        return false;
    }

    let d_implied = u_prev * (1.0 - 1.0 / step_k);
    if !d_implied.is_finite() || d_implied <= 0.0 {
        return false;
    }

    // 1. Odd ratio deviating beyond CafeF 0.1-VND (`0.0001 kVND`) price quantization from an exact
    //    VSD split ratio whose implied dividend lands on a round `50 / 100 / 500 VND` cash payout
    //    (e.g. `BMP 6,500 VND -> 1.04954`, `HPA 1,800 VND -> 1.06975`, `VMD 2,000 VND -> 1.15035`,
    //    `BMC 650 VND -> 1.06952`, `PPC 450 VND -> 1.05430`, `1.1473`, `1.1029`, `1.1020`, `1.1010`).
    let rel_dev_from_exact = ((step_k - matched_ratio) / matched_ratio).abs();
    let max_cafef_quant_err = (1.5 / u_prev).clamp(0.00006, 0.00018);
    let nearest_100 = (d_implied / 100.0).round() * 100.0;
    let nearest_50 = (d_implied / 50.0).round() * 50.0;
    let is_near_round_cash_vnd = (nearest_100 >= 300.0 && (d_implied - nearest_100).abs() <= 35.0)
        || (nearest_50 >= 300.0 && (d_implied - nearest_50).abs() <= 12.0);
    if rel_dev_from_exact > max_cafef_quant_err && is_near_round_cash_vnd {
        return true;
    }

    // 2. Low-priced (`<= 12,000 VND`) exact ratio collision on `{1.10, 1.15, 1.20}` where the raw
    //    drop `u_{k-1} - u_k` (or `D_implied`) is `{500, 1000, 1500, 2000} VND` without causal
    //    post-ex-date share-count liquidity expansion (`<= k_t`).
    let is_ambiguous_even_ratio = (matched_ratio - 1.10).abs() < 1e-6
        || (matched_ratio - 1.15).abs() < 1e-6
        || (matched_ratio - 1.20).abs() < 1e-6;
    if u_prev <= 12_000.0 && is_ambiguous_even_ratio {
        let raw_drop = u_prev - curr.u_close;
        let matches_cash_step = [500.0, 1_000.0, 1_500.0, 2_000.0]
            .iter()
            .any(|&d| (raw_drop - d).abs() <= 50.0 || (d_implied - d).abs() <= 35.0);
        if matches_cash_step {
            let pre_start = k.saturating_sub(20);
            let pre_slice = &pairs[pre_start..k];
            let post_end = (k + 20).min(pairs.len());
            let post_slice = &pairs[k..post_end];
            let pre_vol = if pre_slice.is_empty() {
                0.0
            } else {
                pre_slice.iter().map(|p| p.u_vol.max(0.0)).sum::<f64>() / (pre_slice.len() as f64)
            };
            let post_vol = if post_slice.is_empty() {
                0.0
            } else {
                post_slice.iter().map(|p| p.u_vol.max(0.0)).sum::<f64>() / (post_slice.len() as f64)
            };
            let has_liquidity_expansion =
                pre_vol > 0.0 && post_vol >= pre_vol * matched_ratio * 1.12;
            if !has_liquidity_expansion {
                return true;
            }
        }
    }

    false
}

fn compute_post_quarter_split_factor(pairs: &[PairedDay<'_>], period_end_ms: i64) -> f64 {
    if pairs.len() < 2 {
        return 1.0;
    }
    let anchor_limit_ms = period_end_ms.saturating_add(86_399_999);
    // If all available paired bars start after `period_end_ms` (e.g. newly listed IPO or bounded window),
    // `pairs[0]` is already strictly post-quarter (`> period_end_ms`), so every split in `(0, k_t]` is post-`q`.
    let k_q = pairs
        .iter()
        .rposition(|p| p.timestamp_ms <= anchor_limit_ms)
        .unwrap_or(0);
    let k_t = pairs.len() - 1;
    if k_q >= k_t {
        return 1.0;
    }

    let p_q = pairs[k_q];
    let p_t = pairs[k_t];
    let r_q = p_q.u_close / p_q.s_close;
    let r_t = p_t.u_close / p_t.s_close;
    if !r_q.is_finite() || !r_t.is_finite() || r_q <= 0.0 || r_t <= 0.0 {
        return 1.0;
    }
    let s_raw = r_q / r_t;

    // Branch A: Both anchor bars lie inside the clean TradingView `Splits` window (`0%` cash-dividend drift).
    if p_q.s_source.starts_with("tradingview") && p_t.s_source.starts_with("tradingview") {
        if (s_raw - 1.0).abs() < 0.015 {
            return 1.0;
        }
        return s_raw.clamp(0.1, 20.0);
    }

    // Branch B: Historical `cafef_*` (or mixed `cafef_* -> tradingview`) causal step-by-step walk.
    let mut s_acc = 1.0_f64;
    for k in (k_q + 1)..=k_t {
        let prev = pairs[k - 1];
        let curr = pairs[k];
        let r_prev = prev.u_close / prev.s_close;
        let r_curr = curr.u_close / curr.s_close;
        if !r_prev.is_finite() || !r_curr.is_finite() || r_prev <= 0.0 || r_curr <= 0.0 {
            continue;
        }
        let step_k = r_prev / r_curr;
        if prev.s_source.starts_with("tradingview") && curr.s_source.starts_with("tradingview") {
            if (step_k - 1.0).abs() >= 0.015 {
                s_acc *= step_k;
            }
            continue;
        }
        if (step_k - 1.0).abs() < 0.045 {
            continue;
        }

        // Physical VSD Split Evidence #1: `Splits / Unadjusted` volume multiplier steps by `step_k` (`< 3%`).
        let vol_evidence =
            if prev.s_vol > 0.0 && prev.u_vol > 0.0 && curr.s_vol > 0.0 && curr.u_vol > 0.0 {
                let vol_r_prev = prev.s_vol / prev.u_vol;
                let vol_r_curr = curr.s_vol / curr.u_vol;
                let vol_step = vol_r_prev / vol_r_curr;
                let direct_prev_match = ((vol_r_prev - step_k) / step_k).abs() < 0.03
                    && (vol_r_prev - 1.0).abs() >= 0.035;
                let rel_step_match = ((vol_step - step_k) / step_k).abs() < 0.03;
                rel_step_match || direct_prev_match
            } else {
                false
            };

        if vol_evidence {
            let factor = match_vsd_rational_split_ratio(step_k).unwrap_or(step_k);
            s_acc *= factor;
            continue;
        }

        // Physical VSD Split Evidence #2: Pure CafeF (`s.volume == u.volume`) matching VSD rational
        // split table (`±0.45%`) while rejecting round-VND high-yield cash dividends.
        let is_pure_cafef_vol =
            prev.u_vol <= 0.0 || ((prev.s_vol - prev.u_vol).abs() / prev.u_vol) < 0.02;
        if is_pure_cafef_vol
            && let Some(matched_ratio) = match_vsd_rational_split_ratio(step_k)
            && !is_characteristic_round_cash_dividend(pairs, k, step_k, matched_ratio)
        {
            s_acc *= matched_ratio;
        }
    }

    if (s_acc - 1.0).abs() < 0.015 {
        1.0
    } else {
        s_acc.clamp(0.1, 20.0)
    }
}

/// Computes clamped `[0.0, 100.0]` TTM Minority Interest Leakage `%` ending at `latest_idx`
/// across `visible_sorted` PIT quarters (`public_visible_ts_ms <= t_ms`).
#[must_use]
pub fn compute_clamped_ttm_minority_leakage_pct(
    visible_sorted: &[&EnrichedPitQuarterRow],
) -> (Option<f64>, &'static str) {
    let Some(&q) = visible_sorted.last() else {
        return (None, "unavailable");
    };

    // Prefer exact 4 consecutive fiscal quarters ending at `q` when all 4 carry both parent & total NPAT.
    let pair_sum: Option<(f64, f64)> = if visible_sorted.len() >= 4 {
        let tail4 = &visible_sorted[visible_sorted.len() - 4..];
        let q_idx_first = tail4[0].fiscal_year * 4 + i32::from(tail4[0].fiscal_quarter);
        let q_idx_last = q.fiscal_year * 4 + i32::from(q.fiscal_quarter);
        let contiguous_4q = (q_idx_last - q_idx_first) == 3
            && tail4.windows(2).all(|w| {
                let a = w[0].fiscal_year * 4 + i32::from(w[0].fiscal_quarter);
                let b = w[1].fiscal_year * 4 + i32::from(w[1].fiscal_quarter);
                b > a
            });
        if contiguous_4q
            && tail4
                .iter()
                .all(|r| r.npat_parent_vnd.is_some() && r.npat_total_vnd.is_some())
        {
            let p_sum: f64 = tail4.iter().filter_map(|r| r.npat_parent_vnd).sum();
            let t_sum: f64 = tail4.iter().filter_map(|r| r.npat_total_vnd).sum();
            Some((p_sum, t_sum))
        } else {
            q.npat_parent_vnd.zip(q.npat_total_vnd)
        }
    } else {
        q.npat_parent_vnd.zip(q.npat_total_vnd)
    };

    let Some((ttm_parent, ttm_total)) = pair_sum else {
        return (None, "unavailable");
    };
    if !ttm_parent.is_finite() || !ttm_total.is_finite() || ttm_total <= 5.0e8 {
        return (None, "unavailable");
    }

    let pct = if ttm_parent >= ttm_total {
        0.0
    } else if ttm_parent <= 0.0 {
        100.0
    } else {
        ((1.0 - ttm_parent / ttm_total) * 100.0).clamp(0.0, 100.0)
    };
    let tier = if pct >= 50.0 {
        "severe"
    } else if pct >= 30.0 {
        "watch"
    } else {
        "normal"
    };
    (Some(pct), tier)
}

/// Evaluates `Upg-4` strictly causal Point-in-Time (`<= t_ms`) Split-Adjusted Live `P/E`, `P/B`,
/// `MarketCapBn` (`Tỷ VND`), `TTM MinorityLeakagePct` (`[0, 100]`), and `valuation_anomaly_flag`.
#[must_use]
pub fn compute_pit_split_adjusted_live_valuation(
    pit_quarters: &[EnrichedPitQuarterRow],
    splits_bars: &[SourcedDailyBar],
    unadj_bars: &[SourcedDailyBar],
    t_ms: i64,
) -> Option<PitLiveValuationSnapshot> {
    // Step 1: Filter `public_visible_ts_ms <= t_ms` (`0%` look-ahead) and sort chronologically.
    let mut visible: Vec<&EnrichedPitQuarterRow> = pit_quarters
        .iter()
        .filter(|r| r.public_visible_ts_ms <= t_ms)
        .collect();
    if visible.is_empty() {
        return None;
    }
    visible.sort_by(|a, b| {
        a.fiscal_year
            .cmp(&b.fiscal_year)
            .then_with(|| a.fiscal_quarter.cmp(&b.fiscal_quarter))
            .then_with(|| a.public_visible_ts_ms.cmp(&b.public_visible_ts_ms))
    });
    // Deduplicate identical `(fiscal_year, fiscal_quarter)` keeping the latest visible revision `<= t_ms`.
    let mut dedup_visible: Vec<&EnrichedPitQuarterRow> = Vec::with_capacity(visible.len());
    for row in visible {
        if let Some(last) = dedup_visible.last_mut()
            && last.fiscal_year == row.fiscal_year
            && last.fiscal_quarter == row.fiscal_quarter
        {
            *last = row;
        } else {
            dedup_visible.push(row);
        }
    }
    let q = *dedup_visible.last()?;

    // Step 2: Pair `1D` `Splits` and `Unadjusted` bars with identical `timestamp_ms <= t_ms`.
    let mut unadj_by_ts: HashMap<i64, &SourcedDailyBar> = HashMap::with_capacity(unadj_bars.len());
    let mut latest_unadj: Option<&SourcedDailyBar> = None;
    for ub in unadj_bars {
        if ub.timestamp_ms <= t_ms && ub.close.is_finite() && ub.close > 0.0 {
            unadj_by_ts.insert(ub.timestamp_ms, ub);
            if latest_unadj.is_none_or(|prev| ub.timestamp_ms >= prev.timestamp_ms) {
                latest_unadj = Some(ub);
            }
        }
    }

    let mut valid_splits: Vec<&SourcedDailyBar> = splits_bars
        .iter()
        .filter(|sb| sb.timestamp_ms <= t_ms && sb.close.is_finite() && sb.close > 0.0)
        .collect();
    valid_splits.sort_by_key(|b| b.timestamp_ms);
    let latest_splits = valid_splits.last().copied();

    let mut pairs: Vec<PairedDay<'_>> = Vec::with_capacity(valid_splits.len());
    for sb in &valid_splits {
        if let Some(ub) = unadj_by_ts.get(&sb.timestamp_ms) {
            pairs.push(PairedDay {
                timestamp_ms: sb.timestamp_ms,
                s_close: sb.close,
                s_vol: sb.volume,
                s_source: sb.source.as_str(),
                u_close: ub.close,
                u_vol: ub.volume,
            });
        }
    }

    let post_split_factor = compute_post_quarter_split_factor(&pairs, q.period_end_ms);

    // Step 3: Resolve nominal market price `P_raw(t)` (`u_t`, or `s_t * (u_{k_t} / s_{k_t})` while `Upg-2` syncs).
    let raw_close_vnd = match (latest_unadj, latest_splits, pairs.last()) {
        (Some(ut), Some(st), _) if ut.timestamp_ms >= st.timestamp_ms => ut.close,
        (_, Some(st), Some(kt)) if kt.s_close > 0.0 => st.close * (kt.u_close / kt.s_close),
        (Some(ut), None, _) => ut.close,
        (None, Some(st), _) => st.close,
        (Some(ut), Some(_), None) => ut.close,
        _ => return None,
    };
    if !raw_close_vnd.is_finite() || raw_close_vnd <= 0.0 {
        return None;
    }

    let shares_outstanding = q
        .charter_capital_vnd
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|cc| (cc / 10_000.0) * post_split_factor);

    let market_cap_vnd = shares_outstanding.map(|sh| raw_close_vnd * sh);
    let market_cap_bn = market_cap_vnd
        .map(|mc| mc / 1.0e9)
        .filter(|v| v.is_finite() && *v > 0.0);

    let raw_pb = match (market_cap_vnd, q.equity_vnd) {
        (Some(mc), Some(eq)) if eq.is_finite() && eq > 1.0e6 => Some(mc / eq),
        _ => None,
    };
    let pb = raw_pb.filter(|v| v.is_finite() && *v > 0.0 && *v <= 100.0);

    let raw_pe = q
        .eps_ttm
        .filter(|eps| eps.is_finite() && *eps > 1.0)
        .map(|eps| (raw_close_vnd * post_split_factor) / eps);
    let pe = raw_pe.filter(|v| v.is_finite() && *v > 0.0 && *v <= 500.0);

    let (minority_leakage_pct, minority_leakage_tier) =
        compute_clamped_ttm_minority_leakage_pct(&dedup_visible);

    let equity_non_positive = q.equity_vnd.is_none_or(|eq| !eq.is_finite() || eq <= 0.0);
    let eps_non_positive = q.eps_ttm.is_none_or(|eps| !eps.is_finite() || eps <= 0.0);
    let pe_extreme = raw_pe.is_some_and(|v| !v.is_finite() || !(1.8..=120.0).contains(&v));
    let pb_extreme = raw_pb.is_some_and(|v| !v.is_finite() || v < 0.20);
    let valuation_anomaly_flag =
        equity_non_positive || eps_non_positive || pe_extreme || pb_extreme;

    Some(PitLiveValuationSnapshot {
        quarter_label: format!("Q{}/{}", q.fiscal_quarter, q.fiscal_year),
        fiscal_year: q.fiscal_year,
        fiscal_quarter: q.fiscal_quarter,
        period_end_ms: q.period_end_ms,
        public_visible_ts_ms: q.public_visible_ts_ms,
        raw_close_vnd,
        post_split_factor,
        shares_outstanding,
        market_cap_bn,
        pe,
        pb,
        roe_pct: q.roe_pct.filter(|v| v.is_finite()),
        minority_leakage_pct,
        minority_leakage_tier,
        valuation_anomaly_flag,
    })
}

/// Evaluates [`compute_pit_split_adjusted_live_valuation`] across multiple `eval_timestamps_ms`
/// sharing a single `O(N)` `Splits × Unadjusted` pairing pass (`O(log N)` binary-search slice per
/// evaluation timestamp, preserving 100% bit-exact parity with per-timestamp evaluation).
#[must_use]
pub fn compute_pit_split_adjusted_live_valuations_batch(
    pit_quarters: &[EnrichedPitQuarterRow],
    splits_bars: &[SourcedDailyBar],
    unadj_bars: &[SourcedDailyBar],
    eval_timestamps_ms: &[i64],
) -> Vec<Option<PitLiveValuationSnapshot>> {
    if eval_timestamps_ms.is_empty() {
        return Vec::new();
    }
    if pit_quarters.is_empty() {
        return vec![None; eval_timestamps_ms.len()];
    }

    let mut sorted_quarters: Vec<&EnrichedPitQuarterRow> = pit_quarters.iter().collect();
    sorted_quarters.sort_by(|a, b| {
        a.fiscal_year
            .cmp(&b.fiscal_year)
            .then_with(|| a.fiscal_quarter.cmp(&b.fiscal_quarter))
            .then_with(|| a.public_visible_ts_ms.cmp(&b.public_visible_ts_ms))
    });

    let mut unadj_by_ts: HashMap<i64, &SourcedDailyBar> = HashMap::with_capacity(unadj_bars.len());
    let mut valid_unadj: Vec<&SourcedDailyBar> = Vec::with_capacity(unadj_bars.len());
    for ub in unadj_bars {
        if ub.close.is_finite() && ub.close > 0.0 {
            unadj_by_ts.insert(ub.timestamp_ms, ub);
            valid_unadj.push(ub);
        }
    }
    valid_unadj.sort_by_key(|b| b.timestamp_ms);

    let mut valid_splits: Vec<&SourcedDailyBar> = splits_bars
        .iter()
        .filter(|sb| sb.close.is_finite() && sb.close > 0.0)
        .collect();
    valid_splits.sort_by_key(|b| b.timestamp_ms);

    let mut all_pairs: Vec<PairedDay<'_>> = Vec::with_capacity(valid_splits.len());
    for sb in &valid_splits {
        if let Some(ub) = unadj_by_ts.get(&sb.timestamp_ms) {
            all_pairs.push(PairedDay {
                timestamp_ms: sb.timestamp_ms,
                s_close: sb.close,
                s_vol: sb.volume,
                s_source: sb.source.as_str(),
                u_close: ub.close,
                u_vol: ub.volume,
            });
        }
    }

    let mut dedup_visible: Vec<&EnrichedPitQuarterRow> = Vec::with_capacity(sorted_quarters.len());
    let mut out = Vec::with_capacity(eval_timestamps_ms.len());

    for &t_ms in eval_timestamps_ms {
        dedup_visible.clear();
        for &row in &sorted_quarters {
            if row.public_visible_ts_ms > t_ms {
                continue;
            }
            if let Some(last) = dedup_visible.last_mut()
                && last.fiscal_year == row.fiscal_year
                && last.fiscal_quarter == row.fiscal_quarter
            {
                *last = row;
            } else {
                dedup_visible.push(row);
            }
        }
        let Some(&q) = dedup_visible.last() else {
            out.push(None);
            continue;
        };

        let u_end = valid_unadj.partition_point(|b| b.timestamp_ms <= t_ms);
        let latest_unadj = u_end.checked_sub(1).map(|i| valid_unadj[i]);
        let s_end = valid_splits.partition_point(|b| b.timestamp_ms <= t_ms);
        let latest_splits = s_end.checked_sub(1).map(|i| valid_splits[i]);
        let p_end = all_pairs.partition_point(|p| p.timestamp_ms <= t_ms);
        let pairs = &all_pairs[..p_end];

        let post_split_factor = compute_post_quarter_split_factor(pairs, q.period_end_ms);
        let raw_close_vnd = match (latest_unadj, latest_splits, pairs.last()) {
            (Some(ut), Some(st), _) if ut.timestamp_ms >= st.timestamp_ms => ut.close,
            (_, Some(st), Some(kt)) if kt.s_close > 0.0 => st.close * (kt.u_close / kt.s_close),
            (Some(ut), None, _) => ut.close,
            (None, Some(st), _) => st.close,
            (Some(ut), Some(_), None) => ut.close,
            _ => {
                out.push(None);
                continue;
            }
        };
        if !raw_close_vnd.is_finite() || raw_close_vnd <= 0.0 {
            out.push(None);
            continue;
        }

        let shares_outstanding = q
            .charter_capital_vnd
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|cc| (cc / 10_000.0) * post_split_factor);
        let market_cap_vnd = shares_outstanding.map(|sh| raw_close_vnd * sh);
        let market_cap_bn = market_cap_vnd
            .map(|mc| mc / 1.0e9)
            .filter(|v| v.is_finite() && *v > 0.0);
        let raw_pb = match (market_cap_vnd, q.equity_vnd) {
            (Some(mc), Some(eq)) if eq.is_finite() && eq > 1.0e6 => Some(mc / eq),
            _ => None,
        };
        let pb = raw_pb.filter(|v| v.is_finite() && *v > 0.0 && *v <= 100.0);
        let raw_pe = q
            .eps_ttm
            .filter(|eps| eps.is_finite() && *eps > 1.0)
            .map(|eps| (raw_close_vnd * post_split_factor) / eps);
        let pe = raw_pe.filter(|v| v.is_finite() && *v > 0.0 && *v <= 500.0);
        let (minority_leakage_pct, minority_leakage_tier) =
            compute_clamped_ttm_minority_leakage_pct(&dedup_visible);
        let equity_non_positive = q.equity_vnd.is_none_or(|eq| !eq.is_finite() || eq <= 0.0);
        let eps_non_positive = q.eps_ttm.is_none_or(|eps| !eps.is_finite() || eps <= 0.0);
        let pe_extreme = raw_pe.is_some_and(|v| !v.is_finite() || !(1.8..=120.0).contains(&v));
        let pb_extreme = raw_pb.is_some_and(|v| !v.is_finite() || v < 0.20);
        let valuation_anomaly_flag =
            equity_non_positive || eps_non_positive || pe_extreme || pb_extreme;

        out.push(Some(PitLiveValuationSnapshot {
            quarter_label: format!("Q{}/{}", q.fiscal_quarter, q.fiscal_year),
            fiscal_year: q.fiscal_year,
            fiscal_quarter: q.fiscal_quarter,
            period_end_ms: q.period_end_ms,
            public_visible_ts_ms: q.public_visible_ts_ms,
            raw_close_vnd,
            post_split_factor,
            shares_outstanding,
            market_cap_bn,
            pe,
            pb,
            roe_pct: q.roe_pct.filter(|v| v.is_finite()),
            minority_leakage_pct,
            minority_leakage_tier,
            valuation_anomaly_flag,
        }));
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[allow(clippy::too_many_arguments)]
    fn mk_quarter(
        year: i32,
        quarter: u8,
        period_end_ms: i64,
        visible_lag_days: i64,
        charter_capital_vnd: f64,
        equity_vnd: f64,
        eps_ttm: f64,
        npat_parent_vnd: f64,
        npat_total_vnd: f64,
    ) -> EnrichedPitQuarterRow {
        EnrichedPitQuarterRow {
            exchange: "HOSE".to_owned(),
            symbol: "TST".to_owned(),
            fiscal_year: year,
            fiscal_quarter: quarter,
            fye_month: 12,
            period_end_ms,
            published_at_ms: Some(period_end_ms + visible_lag_days * 86_400_000),
            public_visible_ts_ms: period_end_ms + visible_lag_days * 86_400_000,
            equity_vnd: Some(equity_vnd),
            charter_capital_vnd: Some(charter_capital_vnd),
            share_premium_vnd: Some(0.0),
            npat_parent_vnd: Some(npat_parent_vnd),
            npat_total_vnd: Some(npat_total_vnd),
            eps_ttm: Some(eps_ttm),
            eps_yoy_pct: Some(18.0),
            roe_pct: Some(20.0),
            net_profit_yoy_pct: Some(18.0),
            dilution_pct: Some(0.0),
            source: "vndirect_finfo_v4".to_owned(),
        }
    }

    fn mk_bar(ts_ms: i64, close: f64, volume: f64, source: &str) -> SourcedDailyBar {
        SourcedDailyBar {
            timestamp_ms: ts_ms,
            close,
            volume,
            source: source.to_owned(),
        }
    }

    #[test]
    fn branch_a_tradingview_captures_tcb_150_and_5pct_stock_split_without_cash_dividend_noise() {
        let q_end = 1_711_843_200_000_i64; // 2024-03-31
        let t_split = q_end + 50 * 86_400_000;
        let t_now = q_end + 65 * 86_400_000;

        // Pre-split charter capital: 35,225 Bn VND (3.5225B shares), EPS_TTM = 6,000 VND/pre-split share,
        // Equity = 135,000 Bn VND. Post 1.50x split (2 -> 3 shares), raw close drops 48,000 -> 32,000 VND.
        let q = mk_quarter(
            2024,
            1,
            q_end,
            30,
            35_225_000_000_000.0,
            135_000_000_000_000.0,
            6_000.0,
            5_200_000_000_000.0,
            5_250_000_000_000.0,
        );

        let splits = vec![
            mk_bar(q_end, 32_000.0, 15_000_000.0, "tradingview"),
            mk_bar(t_split - 86_400_000, 32_000.0, 15_000_000.0, "tradingview"),
            mk_bar(t_split, 32_000.0, 15_000_000.0, "tradingview"),
            mk_bar(t_now, 32_000.0, 15_000_000.0, "tradingview"),
        ];
        let unadj = vec![
            mk_bar(q_end, 48_000.0, 10_000_000.0, "tradingview"),
            mk_bar(t_split - 86_400_000, 48_000.0, 10_000_000.0, "tradingview"),
            mk_bar(t_split, 32_000.0, 15_000_000.0, "tradingview"),
            mk_bar(t_now, 32_000.0, 15_000_000.0, "tradingview"),
        ];

        let val = compute_pit_split_adjusted_live_valuation(
            std::slice::from_ref(&q),
            &splits,
            &unadj,
            t_now,
        )
        .expect("TCB valuation");
        assert!((val.post_split_factor - 1.50).abs() < 1e-6);
        // True P/E = (32,000 * 1.50) / 6,000 = 8.0x (NOT unadjusted 32,000 / 6,000 = 5.33x!)
        assert!((val.pe.unwrap() - 8.0).abs() < 1e-6);
        // True MarketCap = 32,000 * (3.5225e9 * 1.50) / 1e9 = 169,080 Bn VND
        assert!((val.market_cap_bn.unwrap() - 169_080.0).abs() < 1e-3);
        assert!(!val.valuation_anomaly_flag);

        // 5% small bonus share / ESOP (`S_raw = 1.05 >= 1.015`) is also captured on Branch A
        let splits_5pct = vec![
            mk_bar(q_end, 40_000.0, 1_050_000.0, "tradingview"),
            mk_bar(t_now, 40_000.0, 1_050_000.0, "tradingview"),
        ];
        let unadj_5pct = vec![
            mk_bar(q_end, 42_000.0, 1_000_000.0, "tradingview"),
            mk_bar(t_now, 40_000.0, 1_050_000.0, "tradingview"),
        ];
        let val_5pct = compute_pit_split_adjusted_live_valuation(
            std::slice::from_ref(&q),
            &splits_5pct,
            &unadj_5pct,
            t_now,
        )
        .unwrap();
        assert!((val_5pct.post_split_factor - 1.05).abs() < 1e-6);

        // Sub-1.5% noise (`1.008`) on Branch A snaps cleanly to `1.0`
        let unadj_noise = vec![
            mk_bar(q_end, 40_320.0, 1_000_000.0, "tradingview"),
            mk_bar(t_now, 40_000.0, 1_000_000.0, "tradingview"),
        ];
        let val_noise =
            compute_pit_split_adjusted_live_valuation(&[q], &splits_5pct, &unadj_noise, t_now)
                .unwrap();
        assert!((val_noise.post_split_factor - 1.0).abs() < 1e-9);
    }

    #[test]
    fn branch_b_cafef_rejects_high_yield_cash_dividends_vea_net_msh_and_captures_true_vsd_splits() {
        let q_end = 1_688_083_200_000_i64; // 2023-06-30
        let ex_day = q_end + 55 * 86_400_000;
        let t_now = q_end + 70 * 86_400_000;
        let q = mk_quarter(
            2023,
            2,
            q_end,
            45,
            13_288_000_000_000.0,
            25_000_000_000_000.0,
            4_700.0,
            1_600_000_000_000.0,
            1_620_000_000_000.0,
        );

        // High-yield >= 10% cash dividends on pure CafeF (`s.volume == u.volume`) MUST stay `1.0`!
        let cash_div_cases = [
            ("VEA", 43_000.0, 1.1620),
            ("NET", 56_000.0, 1.1093),
            ("MSH", 43_300.0, 1.1307),
            ("SJD", 17_500.0, 1.1291),
            ("ALC", 15_200.0, 1.4901),
            ("NEAR_115_CASH_5K", 39_000.0, 1.1473),
            ("NEAR_110_CASH_3K5", 37_500.0, 1.1029),
            ("NEAR_110_CASH_2K5", 27_000.0, 1.1020),
            ("NEAR_110_CASH_5K", 54_500.0, 1.1010),
        ];

        for (label, raw_pre, step) in cash_div_cases {
            let adj_pre = raw_pre / step;
            let raw_post = adj_pre;
            let splits = vec![
                mk_bar(q_end, adj_pre, 800_000.0, "cafef_adjusted"),
                mk_bar(ex_day - 86_400_000, adj_pre, 800_000.0, "cafef_adjusted"),
                mk_bar(ex_day, raw_post, 800_000.0, "cafef_adjusted"),
                mk_bar(t_now, raw_post, 800_000.0, "cafef_adjusted"),
            ];
            let unadj = vec![
                mk_bar(q_end, raw_pre, 800_000.0, "cafef_raw"),
                mk_bar(ex_day - 86_400_000, raw_pre, 800_000.0, "cafef_raw"),
                mk_bar(ex_day, raw_post, 800_000.0, "cafef_raw"),
                mk_bar(t_now, raw_post, 800_000.0, "cafef_raw"),
            ];
            let snap = compute_pit_split_adjusted_live_valuation(
                std::slice::from_ref(&q),
                &splits,
                &unadj,
                t_now,
            )
            .unwrap();
            assert!(
                (snap.post_split_factor - 1.0).abs() < 1e-9,
                "Cash dividend case {label} (step={step}) must NOT be mistaken for a stock split, got {}",
                snap.post_split_factor
            );
        }

        // Low-priced <= 12,000 VND stock paying 1,000 VND cash (`11,000 -> 10,000`, `step = 1.1000`, flat vol) -> `1.0`
        let splits_low = vec![
            mk_bar(q_end, 10_000.0, 300_000.0, "cafef_adjusted"),
            mk_bar(ex_day - 86_400_000, 10_000.0, 300_000.0, "cafef_adjusted"),
            mk_bar(ex_day, 10_000.0, 300_000.0, "cafef_adjusted"),
            mk_bar(t_now, 10_000.0, 300_000.0, "cafef_adjusted"),
        ];
        let unadj_low = vec![
            mk_bar(q_end, 11_000.0, 300_000.0, "cafef_raw"),
            mk_bar(ex_day - 86_400_000, 11_000.0, 300_000.0, "cafef_raw"),
            mk_bar(ex_day, 10_000.0, 300_000.0, "cafef_raw"),
            mk_bar(t_now, 10_000.0, 300_000.0, "cafef_raw"),
        ];
        let snap_low = compute_pit_split_adjusted_live_valuation(
            std::slice::from_ref(&q),
            &splits_low,
            &unadj_low,
            t_now,
        )
        .unwrap();
        assert!((snap_low.post_split_factor - 1.0).abs() < 1e-9);

        // Genuine TCB `1.5000` stock split on pure CafeF (`45,000 -> 30,000`) -> `1.50`!
        let splits_tcb = vec![
            mk_bar(q_end, 30_000.0, 5_000_000.0, "cafef_adjusted"),
            mk_bar(ex_day - 86_400_000, 30_000.0, 5_000_000.0, "cafef_adjusted"),
            mk_bar(ex_day, 30_000.0, 5_000_000.0, "cafef_adjusted"),
            mk_bar(t_now, 30_000.0, 5_000_000.0, "cafef_adjusted"),
        ];
        let unadj_tcb = vec![
            mk_bar(q_end, 45_000.0, 5_000_000.0, "cafef_raw"),
            mk_bar(ex_day - 86_400_000, 45_000.0, 5_000_000.0, "cafef_raw"),
            mk_bar(ex_day, 30_000.0, 5_000_000.0, "cafef_raw"),
            mk_bar(t_now, 30_000.0, 5_000_000.0, "cafef_raw"),
        ];
        let snap_tcb =
            compute_pit_split_adjusted_live_valuation(&[q], &splits_tcb, &unadj_tcb, t_now)
                .unwrap();
        assert!((snap_tcb.post_split_factor - 1.50).abs() < 1e-6);
    }

    #[test]
    fn minority_leakage_clamps_negative_and_parent_loss_boundaries_and_enforces_pit_firewall() {
        let base = 1_704_067_200_000_i64; // 2024-01-01
        let q_ts = |q_idx: i64| base + q_idx * 90 * 86_400_000;

        // 1. Minority absorbed losses (`ttm_parent >= ttm_total`) -> clamped to `0.0%` (never negative!)
        let q_neg_min: Vec<EnrichedPitQuarterRow> = (1..=4_u8)
            .map(|fq| {
                mk_quarter(
                    2024,
                    fq,
                    q_ts(i64::from(fq)),
                    45,
                    1_000_000_000_000.0,
                    2_500_000_000_000.0,
                    2_500.0,
                    120_000_000_000.0, // parent = 120B
                    100_000_000_000.0, // total = 100B (minority lost -20B)
                )
            })
            .collect();
        let t_eval = q_ts(4) + 95 * 86_400_000;
        let bars_s = vec![mk_bar(t_eval, 25_000.0, 500_000.0, "tradingview")];
        let bars_u = vec![mk_bar(t_eval, 25_000.0, 500_000.0, "tradingview")];
        let snap0 = compute_pit_split_adjusted_live_valuation(&q_neg_min, &bars_s, &bars_u, t_eval)
            .unwrap();
        assert_eq!(snap0.minority_leakage_pct, Some(0.0));
        assert_eq!(snap0.minority_leakage_tier, "normal");

        // 2. Consolidated profit positive (`ttm_total = 400B`) while parent lost money (`ttm_parent = -50B`) -> `100.0%`!
        let q_parent_loss: Vec<EnrichedPitQuarterRow> = (1..=4_u8)
            .map(|fq| {
                mk_quarter(
                    2024,
                    fq,
                    q_ts(i64::from(fq)),
                    45,
                    1_000_000_000_000.0,
                    2_500_000_000_000.0,
                    -500.0,
                    -12_500_000_000.0,
                    100_000_000_000.0,
                )
            })
            .collect();
        let snap100 =
            compute_pit_split_adjusted_live_valuation(&q_parent_loss, &bars_s, &bars_u, t_eval)
                .unwrap();
        assert_eq!(snap100.minority_leakage_pct, Some(100.0));
        assert_eq!(snap100.minority_leakage_tier, "severe");
        assert!(snap100.valuation_anomaly_flag);

        // 3. 35% minority leakage -> `"watch"`, and strict PIT firewall ignores Q4 before `public_visible_ts_ms`!
        let mut q_pit = vec![
            mk_quarter(
                2024,
                3,
                q_ts(3),
                45,
                1_000_000_000_000.0,
                2_000_000_000_000.0,
                2_000.0,
                65_000_000_000.0,
                100_000_000_000.0,
            ),
            // Q4 doubles charter capital & EPS, but `public_visible_ts_ms` is `q_ts(4) + 90d`!
            mk_quarter(
                2024,
                4,
                q_ts(4),
                90,
                2_000_000_000_000.0,
                4_000_000_000_000.0,
                5_000.0,
                200_000_000_000.0,
                200_000_000_000.0,
            ),
        ];
        let t_before_q4_disclosure = q_pit[1].public_visible_ts_ms - 1;
        let bs_pit = vec![mk_bar(
            t_before_q4_disclosure,
            20_000.0,
            500_000.0,
            "tradingview",
        )];
        let snap_pit = compute_pit_split_adjusted_live_valuation(
            &q_pit,
            &bs_pit,
            &bs_pit,
            t_before_q4_disclosure,
        )
        .unwrap();
        assert_eq!(snap_pit.quarter_label, "Q3/2024");
        assert!((snap_pit.pe.unwrap() - 10.0).abs() < 1e-6); // 20,000 / 2,000 = 10x (0% Q4 leak!)
        assert!((snap_pit.minority_leakage_pct.unwrap() - 35.0).abs() < 1e-6);
        assert_eq!(snap_pit.minority_leakage_tier, "watch");

        // 1 ms AFTER Q4 disclosure -> Q4 becomes active cleanly
        q_pit[1].npat_parent_vnd = Some(180_000_000_000.0);
        let t_at_q4 = q_pit[1].public_visible_ts_ms;
        let bs_q4 = vec![mk_bar(t_at_q4, 20_000.0, 500_000.0, "tradingview")];
        let snap_after =
            compute_pit_split_adjusted_live_valuation(&q_pit, &bs_q4, &bs_q4, t_at_q4).unwrap();
        assert_eq!(snap_after.quarter_label, "Q4/2024");
        assert!((snap_after.pe.unwrap() - 4.0).abs() < 1e-6);
    }

    #[test]
    fn mixed_cafef_to_tradingview_boundary_and_real_50vnd_cash_dividend_collisions_stay_exact() {
        let q_end = 1_790_726_400_000_i64; // 2026-09-30
        let t1 = q_end + 15 * 86_400_000;
        let t2 = q_end + 30 * 86_400_000;
        let t3 = q_end + 45 * 86_400_000;
        let t_now = q_end + 60 * 86_400_000;
        let q = mk_quarter(
            2026,
            3,
            q_end,
            20,
            10_000_000_000_000.0,
            22_000_000_000_000.0,
            4_000.0,
            1_000_000_000_000.0,
            1_050_000_000_000.0,
        );

        // 1. Real sumi_market.db near-VSD-ratio cash dividends (`BMP 6,500`, `BMC 650`, `HPA 1,800`,
        //    `PPC 450`, `VMD 2,000`, `PNG 1,000`) MUST resolve to `1.0`!
        let near_ratio_cash_cases = [
            ("BMP_6500", 137_800.0, 131_295.8, 130_500.0),
            ("BMC_650", 10_000.0, 9_350.0, 9_300.0),
            ("HPA_1800", 27_600.0, 25_800.5, 25_850.0),
            ("PPC_450", 8_730.0, 8_280.4, 8_240.0),
            ("VMD_2000", 15_300.0, 13_300.3, 13_500.0),
            ("PNG_1000", 17_600.0, 16_600.3, 23_200.0),
        ];
        for (name, u_pre, s_pre, post_px) in near_ratio_cash_cases {
            let sp = vec![
                mk_bar(q_end, s_pre, 400_000.0, "cafef_adjusted"),
                mk_bar(t_now, post_px, 400_000.0, "cafef_adjusted"),
            ];
            let un = vec![
                mk_bar(q_end, u_pre, 400_000.0, "cafef_raw"),
                mk_bar(t_now, post_px, 400_000.0, "cafef_raw"),
            ];
            let snap = compute_pit_split_adjusted_live_valuation(
                std::slice::from_ref(&q),
                &sp,
                &un,
                t_now,
            )
            .unwrap();
            assert!(
                (snap.post_split_factor - 1.0).abs() < 1e-9,
                "Near-ratio cash dividend {name} must stay 1.0, got {}",
                snap.post_split_factor
            );
        }

        // Real CafeF 0.1-VND quantized true VSD splits (`SIP 1.10`, `HDB 1.30`, `DHT 1.10`) MUST be captured!
        for (name, u_pre, s_pre, post_px, expected) in [
            ("SIP_110", 49_500.0, 45_000.5, 43_750.0, 1.10),
            ("HDB_130", 28_000.0, 21_537.6, 22_400.0, 1.30),
            ("DHT_110", 56_000.0, 50_909.6, 51_900.0, 1.10),
        ] {
            let sp = vec![
                mk_bar(q_end, s_pre, 900_000.0, "cafef_adjusted"),
                mk_bar(t_now, post_px, 900_000.0, "cafef_adjusted"),
            ];
            let un = vec![
                mk_bar(q_end, u_pre, 900_000.0, "cafef_raw"),
                mk_bar(t_now, post_px, 900_000.0, "cafef_raw"),
            ];
            let snap = compute_pit_split_adjusted_live_valuation(
                std::slice::from_ref(&q),
                &sp,
                &un,
                t_now,
            )
            .unwrap();
            assert!(
                (snap.post_split_factor - expected).abs() < 1e-6,
                "True VSD split {name} must resolve to {expected}, got {}",
                snap.post_split_factor
            );
        }

        // 2. Mixed-source `cafef_adjusted -> tradingview` in the SAME quarter:
        //    - At `t1` (`cafef_adjusted`): `1.1620` high-yield cash dividend (`43,000 -> 37,005`) -> ignored (`1.0x`)
        //    - At `t2` (`tradingview` starts): clean splice (`u/s = 1.03` pre-ESOP)
        //    - At `t3` (`tradingview -> tradingview`): `3%` ESOP stock issue (`1.03x`, `< 4.5%`!) -> captured (`1.03x`)!
        let mixed_splits = vec![
            mk_bar(
                q_end,
                (43_000.0 / 1.1620) / 1.03,
                500_000.0,
                "cafef_adjusted",
            ),
            mk_bar(t1, 37_005.0 / 1.03, 500_000.0, "cafef_adjusted"),
            mk_bar(t2, 37_005.0 / 1.03, 515_000.0, "tradingview"),
            mk_bar(t3, 36_000.0, 515_000.0, "tradingview"),
            mk_bar(t_now, 36_000.0, 515_000.0, "tradingview"),
        ];
        let mixed_unadj = vec![
            mk_bar(q_end, 43_000.0, 500_000.0, "cafef_raw"),
            mk_bar(t1, 37_005.0, 500_000.0, "cafef_raw"),
            mk_bar(t2, 37_005.0, 500_000.0, "tradingview"),
            mk_bar(t3, 36_000.0, 515_000.0, "tradingview"),
            mk_bar(t_now, 36_000.0, 515_000.0, "tradingview"),
        ];
        let snap_mixed =
            compute_pit_split_adjusted_live_valuation(&[q], &mixed_splits, &mixed_unadj, t_now)
                .unwrap();
        assert!(
            (snap_mixed.post_split_factor - 1.03).abs() < 1e-6,
            "Mixed cafef_adjusted -> tradingview must ignore 16.2% cash dividend and capture 3% TV stock issue, got {}",
            snap_mixed.post_split_factor
        );
    }

    #[test]
    fn first_day_of_new_quarter_ex_split_dates_are_strictly_post_quarter_without_double_counting_period_end()
     {
        // Exact calendar UTC timestamps:
        // - Q1/2024 ends 2024-03-31 (Sunday, 1_711_843_200_000), ex-date 2024-04-01 (Monday, 01/04) [1.50x]
        // - Q3/2020 ends 2020-09-30 (Wednesday, 1_601_424_000_000), HDB ex-date 2020-10-01 (01/10) [1.30x]
        // - Q2/2022 ends 2022-06-30 (Thursday, 1_656_547_200_000), DGW ex-date 2022-07-01 (01/07) [1.80x]
        // - Q2/2024 ends 2024-06-30 (Sunday, 1_719_705_600_000), CSV ex-date 2024-07-01 (01/07) [2.50x]
        let cases = [
            (
                "Q1_0104_150x",
                2024,
                1_u8,
                1_711_843_200_000_i64, // 2024-03-31T00:00:00Z (Sunday)
                1_711_670_400_000_i64, // 2024-03-29T00:00:00Z (Friday pre-split bar)
                1_711_929_600_000_i64, // 2024-04-01T00:00:00Z (Monday 01/04 ex-date)
                1.50_f64,
                60_000.0_f64,
            ),
            (
                "HDB_Q3_2020_0110_130x",
                2020,
                3_u8,
                1_601_424_000_000_i64, // 2020-09-30T00:00:00Z
                1_601_424_000_000_i64, // 2020-09-30T00:00:00Z (pre-split bar on period_end)
                1_601_510_400_000_i64, // 2020-10-01T00:00:00Z (01/10 ex-date)
                1.30_f64,
                26_000.0_f64,
            ),
            (
                "DGW_Q2_2022_0107_180x",
                2022,
                2_u8,
                1_656_547_200_000_i64, // 2022-06-30T00:00:00Z
                1_656_547_200_000_i64, // 2022-06-30T00:00:00Z
                1_656_633_600_000_i64, // 2022-07-01T00:00:00Z (01/07 ex-date)
                1.80_f64,
                108_000.0_f64,
            ),
            (
                "CSV_Q2_2024_0107_250x",
                2024,
                2_u8,
                1_719_705_600_000_i64, // 2024-06-30T00:00:00Z (Sunday)
                1_719_532_800_000_i64, // 2024-06-28T00:00:00Z (Friday pre-split bar)
                1_719_792_000_000_i64, // 2024-07-01T00:00:00Z (Monday 01/07 ex-date)
                2.50_f64,
                100_000.0_f64,
            ),
        ];

        for (label, fy, fq, period_end_ms, last_q_bar_ms, first_new_q_ms, ratio, u_pre) in cases {
            let lag_days = if fq == 2 { 60 } else { 45 };
            let t_eval = period_end_ms + (lag_days + 5) * 86_400_000;
            let q = mk_quarter(
                fy,
                fq,
                period_end_ms,
                lag_days,
                1_000_000_000_000.0, // 100M pre-split shares at 10k par
                2_000_000_000_000.0, // BVPS pre-split = 20,000 VND
                4_000.0,             // EPS TTM pre-split = 4,000 VND
                400_000_000_000.0,
                400_000_000_000.0,
            );
            let post_px = u_pre / ratio;

            // (a) Historical CafeF 00:00:00.000 UTC bar timestamps (`first_new_q_ms == period_end_ms + 86_400_000`)
            let sp_cafef = vec![
                mk_bar(last_q_bar_ms, post_px, 1_000_000.0, "cafef_adjusted"),
                mk_bar(first_new_q_ms, post_px, 1_000_000.0, "cafef_adjusted"),
                mk_bar(t_eval, post_px, 1_000_000.0, "cafef_adjusted"),
            ];
            let un_cafef = vec![
                mk_bar(last_q_bar_ms, u_pre, 1_000_000.0, "cafef_raw"),
                mk_bar(first_new_q_ms, post_px, 1_000_000.0, "cafef_raw"),
                mk_bar(t_eval, post_px, 1_000_000.0, "cafef_raw"),
            ];
            let snap_cafef = compute_pit_split_adjusted_live_valuation(
                std::slice::from_ref(&q),
                &sp_cafef,
                &un_cafef,
                t_eval,
            )
            .unwrap();
            assert!(
                (snap_cafef.post_split_factor - ratio).abs() < 1e-6,
                "{label} (CafeF 00:00 UTC) must capture {ratio}x split on day 1 of new quarter, got {}",
                snap_cafef.post_split_factor
            );
            let expected_pe = post_px / (4_000.0 / ratio);
            assert!((snap_cafef.pe.unwrap() - expected_pe).abs() < 1e-6);

            // (b) TradingView 02:00:00 UTC (`+7_200_000 ms`) bar timestamps
            let sp_tv = vec![
                mk_bar(
                    last_q_bar_ms + 7_200_000,
                    post_px,
                    1_000_000.0 * ratio,
                    "tradingview",
                ),
                mk_bar(
                    first_new_q_ms + 7_200_000,
                    post_px,
                    1_000_000.0 * ratio,
                    "tradingview",
                ),
                mk_bar(
                    t_eval + 7_200_000,
                    post_px,
                    1_000_000.0 * ratio,
                    "tradingview",
                ),
            ];
            let un_tv = vec![
                mk_bar(last_q_bar_ms + 7_200_000, u_pre, 1_000_000.0, "tradingview"),
                mk_bar(
                    first_new_q_ms + 7_200_000,
                    post_px,
                    1_000_000.0 * ratio,
                    "tradingview",
                ),
                mk_bar(
                    t_eval + 7_200_000,
                    post_px,
                    1_000_000.0 * ratio,
                    "tradingview",
                ),
            ];
            let snap_tv = compute_pit_split_adjusted_live_valuation(
                std::slice::from_ref(&q),
                &sp_tv,
                &un_tv,
                t_eval + 7_200_000,
            )
            .unwrap();
            assert!(
                (snap_tv.post_split_factor - ratio).abs() < 1e-6,
                "{label} (TradingView 02:00 UTC) must capture {ratio}x split, got {}",
                snap_tv.post_split_factor
            );
        }

        // (c) Boundary control: if ex-split occurred ON `period_end` itself (`2020-09-30T02:00:00Z <= 23:59:59.999Z`),
        //     Q3 charter capital already reflects the post-split share count -> `post_split_factor` MUST stay `1.0`!
        let q_end = 1_601_424_000_000_i64;
        let t_eval = q_end + 50 * 86_400_000;
        let q_already_split = mk_quarter(
            2020,
            3,
            q_end,
            45,
            1_300_000_000_000.0,
            2_600_000_000_000.0,
            3_000.0,
            390_000_000_000.0,
            390_000_000_000.0,
        );
        let sp_same_day = vec![
            mk_bar(
                q_end - 86_400_000 + 7_200_000,
                20_000.0,
                1_300_000.0,
                "tradingview",
            ),
            mk_bar(q_end + 7_200_000, 20_000.0, 1_300_000.0, "tradingview"),
            mk_bar(t_eval + 7_200_000, 20_000.0, 1_300_000.0, "tradingview"),
        ];
        let un_same_day = vec![
            mk_bar(
                q_end - 86_400_000 + 7_200_000,
                26_000.0,
                1_000_000.0,
                "tradingview",
            ),
            mk_bar(q_end + 7_200_000, 20_000.0, 1_300_000.0, "tradingview"),
            mk_bar(t_eval + 7_200_000, 20_000.0, 1_300_000.0, "tradingview"),
        ];
        let snap_same_day = compute_pit_split_adjusted_live_valuation(
            &[q_already_split],
            &sp_same_day,
            &un_same_day,
            t_eval + 7_200_000,
        )
        .unwrap();
        assert!(
            (snap_same_day.post_split_factor - 1.0).abs() < 1e-9,
            "Split effective on period_end itself (<= 23:59:59.999 UTC) must not double-count, got {}",
            snap_same_day.post_split_factor
        );
    }
}
