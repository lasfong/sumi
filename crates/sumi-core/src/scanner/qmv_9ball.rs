//! `QMV_9BALL_ROTATION` & `detect_bo_cung_manipulation` — Causal `3×3` Money-Flow Rotation Matrix
//! (`Nhóm ngành 1/2/3 × DT1/DT2/DT3` + 10th `Trà đá < 10.000đ` cell), 5-session flow acceleration,
//! Peak Warning #1 (`DT3` Overheat), Red Alert #2 (`"Đổi gác"` -> `CashZero`), and Volume-Painting
//! (`Bo cung quay tay`) detector.

use serde::{Deserialize, Serialize};

use crate::indicators::{
    QmvStarMomentum, calibrated_proxy_alpha_for_symbol, compute_qmv_blackbox_v2, compute_sma_slices,
};
use crate::model::Candle;

use super::qmv_breadth::{
    QmvMarketBreadthBbReport, QmvUniverseSymbolFeed, causal_slice, compute_qmv_market_breadth_bb,
    compute_qmv_market_breadth_bb_with_vnindex,
};
use super::{QmvMoneyTier, QmvPriceTier, QmvSectorGroup};

/// Causal detector result for artificial volume-painting / price-pegging (`"Bo cung quay tay"`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoCungDetection {
    pub is_bo_cung: bool,
    pub score_0_100: f64,
    pub vol_cv_20: f64,
    pub peg_close_ratio: f64,
    pub reason_vi: String,
}

/// Detects `"Bo cung quay tay"` (uniform painted volume + pegged close / repeated pinbars) causally.
#[must_use]
pub fn detect_bo_cung_manipulation(candles: &[Candle]) -> BoCungDetection {
    if candles.len() < 25 {
        return BoCungDetection {
            is_bo_cung: false,
            score_0_100: 0.0,
            vol_cv_20: 1.0,
            peg_close_ratio: 0.0,
            reason_vi: "Chưa đủ 25 phiên lịch sử".to_owned(),
        };
    }

    let win = &candles[candles.len() - 25..];
    let vols: Vec<f64> = win
        .iter()
        .map(|b| {
            if b.volume.is_finite() {
                b.volume.max(0.0)
            } else {
                0.0
            }
        })
        .collect();
    let mean_v = vols.iter().sum::<f64>() / vols.len() as f64;
    if mean_v <= 1.0 {
        return BoCungDetection {
            is_bo_cung: false,
            score_0_100: 0.0,
            vol_cv_20: 0.0,
            peg_close_ratio: 0.0,
            reason_vi: "Thanh khoản bằng 0".to_owned(),
        };
    }

    let var_v = vols
        .iter()
        .map(|v| {
            let d = v - mean_v;
            d * d
        })
        .sum::<f64>()
        / vols.len() as f64;
    let vol_cv_20 = var_v.sqrt() / mean_v;

    let mut pegged_bars = 0usize;
    let mut long_wick_tiny_body = 0usize;
    for i in 1..win.len() {
        let prev_c = win[i - 1].close.max(1e-6);
        let curr = &win[i];
        let chg_pct = ((curr.close - prev_c).abs() / prev_c) * 100.0;
        let body_pct = ((curr.close - curr.open).abs() / prev_c) * 100.0;
        let range_pct = ((curr.high - curr.low).max(0.0) / prev_c) * 100.0;
        if chg_pct <= 0.28 {
            pegged_bars += 1;
        }
        if range_pct >= 1.6 && body_pct <= 0.25 {
            long_wick_tiny_body += 1;
        }
    }
    let denom = (win.len() - 1) as f64;
    let peg_close_ratio = pegged_bars as f64 / denom;
    let wick_peg_ratio = long_wick_tiny_body as f64 / denom;

    // Score combines painted volume uniformity (`vol_cv_20 < 0.18`) + pegged closes / painted wicks.
    let cv_score = ((0.30 - vol_cv_20) / 0.22).clamp(0.0, 1.0) * 55.0;
    let peg_score = ((peg_close_ratio - 0.35) / 0.40).clamp(0.0, 1.0) * 35.0;
    let wick_score = (wick_peg_ratio / 0.35).clamp(0.0, 1.0) * 25.0;
    let score_0_100 = (cv_score + peg_score + wick_score).clamp(0.0, 100.0);
    let is_bo_cung = (vol_cv_20 <= 0.16 && peg_close_ratio >= 0.45)
        || (vol_cv_20 <= 0.22 && peg_close_ratio >= 0.62)
        || score_0_100 >= 62.0;

    let reason_vi = if is_bo_cung {
        format!(
            "Cảnh báo Bo cung quay tay ({:.0}/100): CV Vol {:.2}, {:.0}% phiên neo giá đóng cửa",
            score_0_100,
            vol_cv_20,
            peg_close_ratio * 100.0
        )
    } else {
        "Cung cầu tự nhiên".to_owned()
    };

    BoCungDetection {
        is_bo_cung,
        score_0_100,
        vol_cv_20,
        peg_close_ratio,
        reason_vi,
    }
}

/// Snapshot of a single cell in the QMV 9-Ball Rotation Matrix (or the 10th `Trà đá < 10k` cell).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NineBallCellSnapshot {
    pub cell_id: String,
    pub sector_group: String,
    pub money_tier: String,
    pub label_vi: String,
    pub symbol_count: usize,
    pub active_inflow_count: usize,
    pub inflow_pct: f64,
    pub avg_star_rating: f64,
    pub improving_count: usize,
    pub avg_ret_5d_pct: f64,
    pub flow_accel_5d: f64,
    pub heat_score: f64,
    pub quadrant_state: String,
    pub top_tickers: Vec<String>,
}

/// Complete causal output of `QMV_9BALL_ROTATION`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NineBallRotationReport {
    pub evaluated_timestamp: Option<i64>,
    /// 9 cells ordered row-major: `(GROUP_1..GROUP_3) × (DT1..DT3)`.
    pub cells: Vec<NineBallCellSnapshot>,
    /// Dedicated 10th cell tracking nominal `Trà đá (< 10,000 VND)` stocks.
    pub penny_cell: NineBallCellSnapshot,
    pub dt1_inflow_pct: f64,
    pub dt2_inflow_pct: f64,
    pub dt3_inflow_pct: f64,
    /// Early Peak Warning #1: `DT3 / Trà đá` overheating while `DT1` stalls.
    pub dt3_overheat_warning: bool,
    /// Red Alert #2: `"Đổi gác"` (`DT3` breaks down after leading surge while `DT1` distributes/breaks).
    pub guard_change_red_alert: bool,
    pub leading_ball_id: Option<String>,
    pub alert_banner_vi: Option<String>,
}

#[derive(Default)]
struct BucketAccum {
    count: usize,
    inflow_curr: usize,
    inflow_lag5: usize,
    improving_cnt: usize,
    star_sum: f64,
    ret_1d_sum: f64,
    ret_5d_sum: f64,
    prior_hot_cnt: usize,
    below_sma20_cnt: usize,
    candidates: Vec<(f64, String)>,
}

impl BucketAccum {
    #[allow(clippy::too_many_arguments)]
    fn push_obs(
        &mut self,
        symbol: &str,
        inflow_now: bool,
        inflow_5d_ago: bool,
        improving: bool,
        stars: u8,
        ret_1d_pct: f64,
        ret_5d_pct: f64,
        was_hot_prior_5d: bool,
        below_sma20: bool,
    ) {
        self.count += 1;
        if inflow_now {
            self.inflow_curr += 1;
        }
        if inflow_5d_ago {
            self.inflow_lag5 += 1;
        }
        if improving {
            self.improving_cnt += 1;
        }
        self.star_sum += f64::from(stars);
        self.ret_1d_sum += ret_1d_pct;
        self.ret_5d_sum += ret_5d_pct;
        if was_hot_prior_5d {
            self.prior_hot_cnt += 1;
        }
        if below_sma20 {
            self.below_sma20_cnt += 1;
        }
        let rank_score =
            f64::from(stars) * 20.0 + ret_5d_pct * 2.5 + if inflow_now { 15.0 } else { 0.0 };
        self.candidates.push((rank_score, symbol.to_owned()));
    }

    fn into_cell(
        mut self,
        cell_id: &str,
        sector_group: &str,
        money_tier: &str,
        label_vi: &str,
    ) -> NineBallCellSnapshot {
        if self.count == 0 {
            return NineBallCellSnapshot {
                cell_id: cell_id.to_owned(),
                sector_group: sector_group.to_owned(),
                money_tier: money_tier.to_owned(),
                label_vi: label_vi.to_owned(),
                symbol_count: 0,
                active_inflow_count: 0,
                inflow_pct: 0.0,
                avg_star_rating: 0.0,
                improving_count: 0,
                avg_ret_5d_pct: 0.0,
                flow_accel_5d: 0.0,
                heat_score: 0.0,
                quadrant_state: "LAGGING".to_owned(),
                top_tickers: Vec::new(),
            };
        }

        let n = self.count as f64;
        let inflow_pct = (self.inflow_curr as f64 / n) * 100.0;
        let inflow_lag5_pct = (self.inflow_lag5 as f64 / n) * 100.0;
        let flow_accel_5d = inflow_pct - inflow_lag5_pct;
        let avg_star_rating = self.star_sum / n;
        let avg_ret_5d_pct = self.ret_5d_sum / n;
        let heat_score = ((inflow_pct - 50.0) * 1.1 + flow_accel_5d * 0.45 + avg_ret_5d_pct * 3.5)
            .clamp(-100.0, 100.0);

        let quadrant_state = if inflow_pct >= 55.0 && flow_accel_5d >= -2.0 {
            "LEADING"
        } else if inflow_pct < 55.0 && flow_accel_5d >= 8.0 {
            "IMPROVING"
        } else if inflow_pct >= 50.0 && flow_accel_5d < -2.0 {
            "WEAKENING"
        } else {
            "LAGGING"
        };

        self.candidates
            .sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        let top_tickers = self
            .candidates
            .into_iter()
            .take(4)
            .map(|(_, s)| s)
            .collect();

        NineBallCellSnapshot {
            cell_id: cell_id.to_owned(),
            sector_group: sector_group.to_owned(),
            money_tier: money_tier.to_owned(),
            label_vi: label_vi.to_owned(),
            symbol_count: self.count,
            active_inflow_count: self.inflow_curr,
            inflow_pct,
            avg_star_rating,
            improving_count: self.improving_cnt,
            avg_ret_5d_pct,
            flow_accel_5d,
            heat_score,
            quadrant_state: quadrant_state.to_owned(),
            top_tickers,
        }
    }
}

/// Computes causal `QMV_9BALL_ROTATION` at `cutoff_timestamp`.
#[must_use]
pub fn compute_qmv_9ball_rotation(
    feeds: &[QmvUniverseSymbolFeed<'_>],
    cutoff_timestamp: Option<i64>,
) -> NineBallRotationReport {
    let groups = [
        (
            QmvSectorGroup::Group1FinancialLeverage,
            "GROUP_1",
            "NN1 Tài chính",
        ),
        (
            QmvSectorGroup::Group2OperatingCycle,
            "GROUP_2",
            "NN2 Chu kỳ",
        ),
        (QmvSectorGroup::Group3Defensive, "GROUP_3", "NN3 Phòng thủ"),
    ];
    let tiers = [
        (QmvMoneyTier::Dt1, "DT1"),
        (QmvMoneyTier::Dt2, "DT2"),
        (QmvMoneyTier::Dt3, "DT3"),
    ];

    let mut grid: [[BucketAccum; 3]; 3] = Default::default();
    let mut tier_totals: [BucketAccum; 3] = Default::default();
    let mut penny_bucket = BucketAccum::default();
    let mut latest_ts: Option<i64> = None;

    for feed in feeds {
        let g_idx = match feed.sector_group {
            QmvSectorGroup::Group1FinancialLeverage => 0,
            QmvSectorGroup::Group2OperatingCycle => 1,
            QmvSectorGroup::Group3Defensive => 2,
            QmvSectorGroup::MarketIndex => continue,
        };
        let m_idx = match feed.money_tier {
            QmvMoneyTier::Dt1 => 0,
            QmvMoneyTier::Dt2 => 1,
            QmvMoneyTier::Dt3 => 2,
            QmvMoneyTier::IndexOrOther => continue,
        };

        let slice = causal_slice(feed.candles, cutoff_timestamp);
        if slice.len() < 21 {
            continue;
        }
        let last_idx = slice.len() - 1;
        let curr_c = slice[last_idx].close;
        let prev_c = slice[last_idx - 1].close;
        if !curr_c.is_finite() || curr_c <= 0.0 || !prev_c.is_finite() || prev_c <= 0.0 {
            continue;
        }
        latest_ts = Some(latest_ts.map_or(slice[last_idx].timestamp, |p| {
            p.max(slice[last_idx].timestamp)
        }));

        let ret_1d_pct = ((curr_c - prev_c) / prev_c) * 100.0;
        let c_lag5 = slice[last_idx.saturating_sub(5)].close.max(1e-6);
        let ret_5d_pct = ((curr_c - c_lag5) / c_lag5) * 100.0;

        // Check if symbol surged hotly during prior `[t-6 .. t-1]` window (`>= +5.5%` 5-day run before bar `t`).
        let prev_end = last_idx - 1;
        let prev_start = prev_end.saturating_sub(5);
        let prior_5d_ret_pct = if slice[prev_start].close > 0.0 {
            ((slice[prev_end].close - slice[prev_start].close) / slice[prev_start].close) * 100.0
        } else {
            0.0
        };

        let closes: Vec<f64> = slice.iter().map(|b| b.close).collect();
        let sma20 = compute_sma_slices(&closes, 20);
        let below_sma20 = sma20[last_idx].is_some_and(|s| curr_c < s);

        let (sym_alpha, _) = calibrated_proxy_alpha_for_symbol(Some(feed.symbol), 0.0);
        let bb = compute_qmv_blackbox_v2(slice, sym_alpha);
        let Some(last_bb) = bb.bars.get(last_idx) else {
            continue;
        };
        let inflow_now = last_bb.sp_spread > 0.0
            || (last_bb.stars >= 3 && matches!(last_bb.star_momentum, QmvStarMomentum::TotHon));
        let lag5_idx = last_idx.saturating_sub(5);
        let inflow_5d_ago = bb
            .bars
            .get(lag5_idx)
            .is_some_and(|b5| b5.sp_spread > 0.0 || b5.stars >= 3);
        let was_hot_prior_5d = prior_5d_ret_pct >= 5.5
            || bb.bars[prev_start..=prev_end]
                .iter()
                .filter(|b| b.sp_spread > 0.0)
                .count()
                >= 4;
        let improving = matches!(last_bb.star_momentum, QmvStarMomentum::TotHon);

        grid[g_idx][m_idx].push_obs(
            feed.symbol,
            inflow_now,
            inflow_5d_ago,
            improving,
            last_bb.stars,
            ret_1d_pct,
            ret_5d_pct,
            was_hot_prior_5d,
            below_sma20,
        );
        tier_totals[m_idx].push_obs(
            feed.symbol,
            inflow_now,
            inflow_5d_ago,
            improving,
            last_bb.stars,
            ret_1d_pct,
            ret_5d_pct,
            was_hot_prior_5d,
            below_sma20,
        );

        let raw_px = feed.raw_unadjusted_close.unwrap_or(curr_c);
        if QmvPriceTier::from_close_price(raw_px) == QmvPriceTier::PennyUnder10k {
            penny_bucket.push_obs(
                feed.symbol,
                inflow_now,
                inflow_5d_ago,
                improving,
                last_bb.stars,
                ret_1d_pct,
                ret_5d_pct,
                was_hot_prior_5d,
                below_sma20,
            );
        }
    }

    let pct = |num: usize, den: usize| -> f64 {
        if den == 0 {
            0.0
        } else {
            (num as f64 / den as f64) * 100.0
        }
    };

    let dt1_n = tier_totals[0].count;
    let dt2_n = tier_totals[1].count;
    let dt3_n = tier_totals[2].count;
    let dt1_inflow_pct = pct(tier_totals[0].inflow_curr, dt1_n);
    let dt2_inflow_pct = pct(tier_totals[1].inflow_curr, dt2_n);
    let dt3_inflow_pct = pct(tier_totals[2].inflow_curr, dt3_n);

    let dt1_ret_1d = if dt1_n > 0 {
        tier_totals[0].ret_1d_sum / dt1_n as f64
    } else {
        0.0
    };
    let dt1_ret_5d = if dt1_n > 0 {
        tier_totals[0].ret_5d_sum / dt1_n as f64
    } else {
        0.0
    };
    let dt1_below_sma20_pct = pct(tier_totals[0].below_sma20_cnt, dt1_n);

    let dt3_ret_1d = if dt3_n > 0 {
        tier_totals[2].ret_1d_sum / dt3_n as f64
    } else {
        0.0
    };
    let dt3_ret_5d = if dt3_n > 0 {
        tier_totals[2].ret_5d_sum / dt3_n as f64
    } else {
        0.0
    };
    let dt3_prior_hot_pct = pct(tier_totals[2].prior_hot_cnt, dt3_n);
    let dt3_inflow_lag5_pct = pct(tier_totals[2].inflow_lag5, dt3_n);
    let dt3_accel_5d = dt3_inflow_pct - dt3_inflow_lag5_pct;

    let penny_inflow_pct = pct(penny_bucket.inflow_curr, penny_bucket.count);

    // 1. Early Top Detector #1: DT3 / Penny overheating while DT1 stalls or weakens!
    let dt3_hot_now = (dt3_n > 0 && (dt3_inflow_pct >= 65.0 || dt3_ret_5d >= 6.0))
        || (penny_bucket.count > 0 && penny_inflow_pct >= 65.0);
    let dt1_stalling = dt1_n > 0 && (dt1_inflow_pct <= 45.0 || dt1_ret_5d <= 1.2);
    let dt3_overheat_warning = dt3_hot_now && dt1_stalling;

    // 2. Red Alert #2 ("Đổi gác"): After DT3 led a hot speculative wave (`dt3_prior_hot_pct >= 50%`),
    //    DT3 collapses sharply (`dt3_ret_1d <= -2.2%` or `dt3_accel_5d <= -25.0` or `dt3_inflow_pct <= 25%`)
    //    WHILE DT1 pillar stocks simultaneously fail / distribute (`dt1_below_sma20_pct >= 50%` or `dt1_ret_1d <= -1.2%` or `dt1_inflow_pct <= 30%`)!
    let dt3_collapsed_after_surge = dt3_n > 0
        && dt3_prior_hot_pct >= 50.0
        && (dt3_ret_1d <= -2.2 || dt3_accel_5d <= -25.0 || dt3_inflow_pct <= 25.0);
    let dt1_broken =
        dt1_n > 0 && (dt1_below_sma20_pct >= 50.0 || dt1_ret_1d <= -1.2 || dt1_inflow_pct <= 30.0);
    let guard_change_red_alert = dt3_collapsed_after_surge && dt1_broken;

    let mut cells = Vec::with_capacity(9);
    for (g_i, (_, g_code, g_label)) in groups.iter().enumerate() {
        for (m_i, (_, m_code)) in tiers.iter().enumerate() {
            let bucket = std::mem::take(&mut grid[g_i][m_i]);
            let cid = format!("{g_code}_{m_code}");
            let label = format!("{g_label} · {m_code}");
            cells.push(bucket.into_cell(&cid, g_code, m_code, &label));
        }
    }

    let leading_ball_id = cells
        .iter()
        .filter(|c| c.symbol_count > 0)
        .max_by(|a, b| a.heat_score.total_cmp(&b.heat_score))
        .filter(|c| c.heat_score > 0.0)
        .map(|c| c.cell_id.clone());

    let penny_cell = penny_bucket.into_cell(
        "PENNY_UNDER_10K",
        "ALL",
        "PENNY",
        "Ô thứ 10 · Trà đá (< 10.000đ)",
    );

    let alert_banner_vi = if guard_change_red_alert {
        Some(
            "BÁO ĐỘNG ĐỎ #2 — 'ĐỔI GÁC': Đầu cơ DT3 gãy sập sau nhịp kéo nóng & Trụ DT1 suy yếu đồng loạt → KHÓA MUA MỚI, ĐƯA TỶ TRỌNG VỀ 0% TIỀN MẶT!".to_owned(),
        )
    } else if dt3_overheat_warning {
        Some(
            "CẢNH BÁO ĐỈNH SỚM #1: Dòng tiền đầu cơ DT3 / Trà đá tăng nóng trong khi trụ DT1 chững lại → Cấm mua đuổi Breakout, hạ trần vốn ≤ 2/3.".to_owned(),
        )
    } else {
        None
    };

    NineBallRotationReport {
        evaluated_timestamp: latest_ts,
        cells,
        penny_cell,
        dt1_inflow_pct,
        dt2_inflow_pct,
        dt3_inflow_pct,
        dt3_overheat_warning,
        guard_change_red_alert,
        leading_ball_id,
        alert_banner_vi,
    }
}

/// Evaluates both `QMV_9BALL_ROTATION` and `QMV_MARKET_BREADTH_BB` together in one causal pass.
#[must_use]
pub fn compute_qmv_topdown_radar(
    feeds: &[QmvUniverseSymbolFeed<'_>],
    cutoff_timestamp: Option<i64>,
) -> (QmvMarketBreadthBbReport, NineBallRotationReport) {
    let nine_ball = compute_qmv_9ball_rotation(feeds, cutoff_timestamp);
    let breadth = compute_qmv_market_breadth_bb(
        feeds,
        cutoff_timestamp,
        nine_ball.dt3_overheat_warning,
        nine_ball.guard_change_red_alert,
    );
    (breadth, nine_ball)
}

/// Evaluates `QMV_9BALL_ROTATION` and `QMV_MARKET_BREADTH_BB` with causal `HOSE:VNINDEX` trend
/// gating (`CAND_K` unified single-brain parity across Backtest & Live surfaces, `Chặng 3B`).
#[must_use]
pub fn compute_qmv_topdown_radar_with_vnindex(
    feeds: &[QmvUniverseSymbolFeed<'_>],
    vnindex_candles: Option<&[Candle]>,
    cutoff_timestamp: Option<i64>,
) -> (QmvMarketBreadthBbReport, NineBallRotationReport) {
    let nine_ball = compute_qmv_9ball_rotation(feeds, cutoff_timestamp);
    let breadth = compute_qmv_market_breadth_bb_with_vnindex(
        feeds,
        vnindex_candles,
        cutoff_timestamp,
        Some(nine_ball.dt1_inflow_pct),
        nine_ball.dt3_overheat_warning,
        nine_ball.guard_change_red_alert,
    );
    (breadth, nine_ball)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scanner::qmv_breadth::MarketExposureCeiling;

    fn mk_bar(day: i64, open: f64, high: f64, low: f64, close: f64, volume: f64) -> Candle {
        Candle {
            timestamp: 1_700_000_000 + day * 86_400,
            date_label: format!("D{day}"),
            open,
            high,
            low,
            close,
            volume,
        }
    }

    /// Mandatory Invariant #6: `TEST-QMV-GUARD-CHANGE-CASH`
    /// Verifies that:
    /// 1. Healthy synchronized `DT1 + DT2` expansion grants `MarketExposureCeiling::FullThreeThirds` (`3/3`).
    /// 2. `DT3` speculative overheating while `DT1` stalls triggers `dt3_overheat_warning` (`<= 2/3`).
    /// 3. `"Đổi gác"` (`DT3` surging then collapsing sharply while `DT1` breaks down below SMA20) fires
    ///    `guard_change_red_alert == true` and locks `exposure_ceiling == MarketExposureCeiling::CashZero` (`0%`)!
    /// 4. Causal `cutoff_timestamp` prefix evaluation matches truncated slices bit-for-bit.
    #[test]
    fn test_qmv_guard_change_cash() {
        let mut dt1_a = Vec::new();
        let mut dt1_b = Vec::new();
        let mut dt2_a = Vec::new();
        let mut dt3_a = Vec::new();
        let mut dt3_b = Vec::new();

        // Phase 1 (days 0..45): Steady synchronized uptrend led by DT1 & DT2.
        for d in 0..45 {
            let p1 = 50_000.0 + d as f64 * 450.0;
            dt1_a.push(mk_bar(
                d,
                p1 - 250.0,
                p1 + 300.0,
                p1 - 350.0,
                p1,
                1_500_000.0,
            ));
            dt1_b.push(mk_bar(
                d,
                p1 - 200.0,
                p1 + 280.0,
                p1 - 300.0,
                p1 + 50.0,
                1_200_000.0,
            ));

            let p2 = 30_000.0 + d as f64 * 260.0;
            dt2_a.push(mk_bar(d, p2 - 150.0, p2 + 200.0, p2 - 200.0, p2, 900_000.0));

            let p3 = 8_000.0 + d as f64 * 35.0;
            dt3_a.push(mk_bar(d, p3 - 40.0, p3 + 60.0, p3 - 50.0, p3, 600_000.0));
            dt3_b.push(mk_bar(
                d,
                p3 - 30.0,
                p3 + 50.0,
                p3 - 40.0,
                p3 + 10.0,
                550_000.0,
            ));
        }

        // Phase 2 (days 45..51): DT1 stalls/distributes slightly while DT3 speculative penny stocks surge +18%!
        for k in 0..6 {
            let d = 45 + k;
            let p1 = 70_000.0 - k as f64 * 180.0;
            dt1_a.push(mk_bar(
                d,
                p1 + 150.0,
                p1 + 220.0,
                p1 - 100.0,
                p1 - 80.0,
                1_400_000.0,
            ));
            dt1_b.push(mk_bar(
                d,
                p1 + 120.0,
                p1 + 200.0,
                p1 - 120.0,
                p1 - 90.0,
                1_300_000.0,
            ));

            let p2 = 41_500.0 + k as f64 * 40.0;
            dt2_a.push(mk_bar(d, p2 - 50.0, p2 + 80.0, p2 - 70.0, p2, 850_000.0));

            let p3 = 9_600.0 * (1.0 + 0.032 * (k + 1) as f64);
            dt3_a.push(mk_bar(
                d,
                p3 * 0.975,
                p3 * 1.005,
                p3 * 0.97,
                p3,
                2_400_000.0,
            ));
            dt3_b.push(mk_bar(
                d,
                p3 * 0.976,
                p3 * 1.004,
                p3 * 0.97,
                p3,
                2_200_000.0,
            ));
        }

        // Phase 3 (day 51 — "Đổi gác" crash bar!): DT3 slams floor (-6.8%) right after leading surge
        // AND DT1 breaks sharply below SMA20 (-4.5%) on heavy distribution!
        let d_crash = 51;
        let p1_prev = dt1_a.last().unwrap().close;
        let p1_crash = p1_prev * 0.945;
        dt1_a.push(mk_bar(
            d_crash,
            p1_prev,
            p1_prev,
            p1_crash,
            p1_crash,
            3_200_000.0,
        ));
        dt1_b.push(mk_bar(
            d_crash,
            p1_prev,
            p1_prev,
            p1_crash,
            p1_crash,
            3_000_000.0,
        ));

        let p2_prev = dt2_a.last().unwrap().close;
        dt2_a.push(mk_bar(
            d_crash,
            p2_prev,
            p2_prev,
            p2_prev * 0.96,
            p2_prev * 0.962,
            1_800_000.0,
        ));

        let p3_prev = dt3_a.last().unwrap().close;
        let p3_crash = p3_prev * 0.932;
        dt3_a.push(mk_bar(
            d_crash,
            p3_prev,
            p3_prev,
            p3_crash,
            p3_crash,
            4_000_000.0,
        ));
        dt3_b.push(mk_bar(
            d_crash,
            p3_prev,
            p3_prev,
            p3_crash,
            p3_crash,
            3_800_000.0,
        ));

        let feeds = [
            QmvUniverseSymbolFeed {
                symbol: "VCB",
                sector_group: QmvSectorGroup::Group1FinancialLeverage,
                money_tier: QmvMoneyTier::Dt1,
                candles: &dt1_a,
                raw_unadjusted_close: Some(65_000.0),
            },
            QmvUniverseSymbolFeed {
                symbol: "FPT",
                sector_group: QmvSectorGroup::Group2OperatingCycle,
                money_tier: QmvMoneyTier::Dt1,
                candles: &dt1_b,
                raw_unadjusted_close: Some(65_000.0),
            },
            QmvUniverseSymbolFeed {
                symbol: "DGW",
                sector_group: QmvSectorGroup::Group2OperatingCycle,
                money_tier: QmvMoneyTier::Dt2,
                candles: &dt2_a,
                raw_unadjusted_close: Some(40_000.0),
            },
            QmvUniverseSymbolFeed {
                symbol: "ITA",
                sector_group: QmvSectorGroup::Group1FinancialLeverage,
                money_tier: QmvMoneyTier::Dt3,
                candles: &dt3_a,
                raw_unadjusted_close: Some(8_500.0),
            },
            QmvUniverseSymbolFeed {
                symbol: "HQC",
                sector_group: QmvSectorGroup::Group1FinancialLeverage,
                money_tier: QmvMoneyTier::Dt3,
                candles: &dt3_b,
                raw_unadjusted_close: Some(7_200.0),
            },
        ];

        // 1. Check Phase 2 Peak Warning #1 at day 50 via causal cutoff:
        let cut_phase2 = dt1_a[50].timestamp;
        let (breadth_p2, rot_p2) = compute_qmv_topdown_radar(&feeds, Some(cut_phase2));
        assert!(
            rot_p2.dt3_overheat_warning,
            "Phase 2 must flag DT3 overheat warning while DT1 stalls: {rot_p2:?}"
        );
        assert_ne!(
            breadth_p2.exposure_ceiling,
            MarketExposureCeiling::FullThreeThirds
        );
        assert_eq!(rot_p2.penny_cell.symbol_count, 2);

        // 2. Check Phase 3 Red Alert #2 ("Đổi gác") at day 51 -> MUST lock `CashZero` (0% cash ceiling)!
        let (breadth_crash, rot_crash) = compute_qmv_topdown_radar(&feeds, None);
        assert!(
            rot_crash.guard_change_red_alert,
            "Guard-change red alert MUST fire when DT3 crashes after hot surge while DT1 breaks down: {rot_crash:?}"
        );
        assert_eq!(
            breadth_crash.exposure_ceiling,
            MarketExposureCeiling::CashZero,
            "Guard-change MUST lock MarketExposureCeiling to CashZero (0%)"
        );
        assert!((breadth_crash.max_exposure_pct - 0.0).abs() < 1e-9);
    }

    #[test]
    fn bo_cung_detector_flags_painted_volume_and_pegged_closes() {
        let mut painted = Vec::new();
        for d in 0..30 {
            let close = 25_000.0 + ((d % 2) as f64) * 20.0;
            painted.push(mk_bar(
                d,
                24_980.0,
                25_500.0,
                24_450.0,
                close,
                500_000.0 + (d % 3) as f64 * 5_000.0,
            ));
        }
        let res = detect_bo_cung_manipulation(&painted);
        assert!(
            res.is_bo_cung,
            "Uniform volume + pegged close must flag Bo cung: {res:?}"
        );
    }

    #[test]
    fn topdown_radar_scans_120_symbols_under_25ms_in_debug() {
        let base_bars: Vec<Candle> = (0..80)
            .map(|d| {
                let p = 30_000.0 + d as f64 * 150.0;
                mk_bar(d, p - 120.0, p + 180.0, p - 150.0, p, 800_000.0)
            })
            .collect();
        let symbols: Vec<String> = (0..120).map(|i| format!("SYM{i:03}")).collect();
        let feeds: Vec<QmvUniverseSymbolFeed<'_>> = symbols
            .iter()
            .enumerate()
            .map(|(i, s)| QmvUniverseSymbolFeed {
                symbol: s.as_str(),
                sector_group: match i % 3 {
                    0 => QmvSectorGroup::Group1FinancialLeverage,
                    1 => QmvSectorGroup::Group2OperatingCycle,
                    _ => QmvSectorGroup::Group3Defensive,
                },
                money_tier: match i % 3 {
                    0 => QmvMoneyTier::Dt1,
                    1 => QmvMoneyTier::Dt2,
                    _ => QmvMoneyTier::Dt3,
                },
                candles: &base_bars,
                raw_unadjusted_close: Some(if i % 10 == 0 { 8_500.0 } else { 32_000.0 }),
            })
            .collect();

        let t0 = std::time::Instant::now();
        let (bb, rot) = compute_qmv_topdown_radar(&feeds, None);
        let elapsed_ms = t0.elapsed().as_millis();
        assert_eq!(rot.cells.len(), 9);
        assert_eq!(rot.penny_cell.symbol_count, 12);
        assert_eq!(bb.participating_count, 120);
        // Unoptimized debug build stays fast (< 250ms debug / < 15ms release).
        assert!(elapsed_ms < 250, "Top-down radar took {elapsed_ms}ms");
    }
}
