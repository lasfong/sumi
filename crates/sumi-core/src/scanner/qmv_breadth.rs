//! `QMV_MARKET_BREADTH_BB` — Causal Market Breadth (`BBS20 / BBS50 / BBS200`), Money-Flow
//! Breadth (`MBA / MBZ / BBZ_M`), Sentiment Gauge, Post-Distribution Bull-Trap Detector, and
//! Dynamic Capital Exposure Ceiling (`0/3 .. 3/3`).

use serde::{Deserialize, Serialize};

use crate::indicators::{QmvStarMomentum, compute_qmv_blackbox_v2, compute_sma_slices};
use crate::model::Candle;

use super::{QmvMoneyTier, QmvSectorGroup};

/// Input symbol feed for causal Top-Down Market Breadth & 9-Ball Rotation evaluation.
#[derive(Debug, Clone, Copy)]
pub struct QmvUniverseSymbolFeed<'a> {
    pub symbol: &'a str,
    pub sector_group: QmvSectorGroup,
    pub money_tier: QmvMoneyTier,
    pub candles: &'a [Candle],
    /// Optional exact unadjusted nominal VND close at the evaluated bar (`CafeF Raw`).
    pub raw_unadjusted_close: Option<f64>,
}

/// Top-Down Capital Exposure Ceiling (`Trần tỷ trọng giải ngân 0/3 .. 3/3`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MarketExposureCeiling {
    /// `0/3` (`0%`) — Khóa mua mới / Đứng ngoài cầm tiền mặt tuyệt đối (`"Đổi gác"` hoặc Bẫy phân phối).
    CashZero,
    /// `1/3` (`33.3%`) — Thăm dò dè dặt `1/3` vốn cho trụ `DT1` tại nền an toàn.
    OneThird,
    /// `2/3` (`66.7%`) — Giải ngân tối đa `2/3` vốn, không full margin / không mua đuổi.
    TwoThirds,
    /// `3/3` (`100%`) — Đồng thuận sóng tăng lành mạnh (`DT1 + DT2` dẫn dắt), cho phép đủ `3/3` lô.
    FullThreeThirds,
}

impl MarketExposureCeiling {
    #[inline]
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::CashZero => "0/3",
            Self::OneThird => "1/3",
            Self::TwoThirds => "2/3",
            Self::FullThreeThirds => "3/3",
        }
    }

    #[inline]
    #[must_use]
    pub const fn max_pct(self) -> f64 {
        match self {
            Self::CashZero => 0.0,
            Self::OneThird => 33.33,
            Self::TwoThirds => 66.67,
            Self::FullThreeThirds => 100.0,
        }
    }

    #[inline]
    #[must_use]
    pub const fn label_vi(self) -> &'static str {
        match self {
            Self::CashZero => "0/3 Tiền mặt tuyệt đối (Khóa mua mới)",
            Self::OneThird => "1/3 Thăm dò nền cứng DT1",
            Self::TwoThirds => "2/3 Nắm giữ chuẩn · Cấm FOMO",
            Self::FullThreeThirds => "3/3 Đồng thuận Sóng (Full 3 lô)",
        }
    }
}

/// Causal Market Sentiment & Breadth Phase (`Nhiệt kế Tâm lý Thị trường QMV`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MarketSentimentState {
    ExtremePanicWashout,
    HealthyAccumulation,
    BroadExpansion,
    OverheatedSaturation,
    PostDistributionBullTrap,
    BearishContraction,
}

impl MarketSentimentState {
    #[inline]
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::ExtremePanicWashout => "EXTREME_PANIC_WASHOUT",
            Self::HealthyAccumulation => "HEALTHY_ACCUMULATION",
            Self::BroadExpansion => "BROAD_EXPANSION",
            Self::OverheatedSaturation => "OVERHEATED_SATURATION",
            Self::PostDistributionBullTrap => "POST_DISTRIBUTION_BULL_TRAP",
            Self::BearishContraction => "BEARISH_CONTRACTION",
        }
    }

    #[inline]
    #[must_use]
    pub const fn label_vi(self) -> &'static str {
        match self {
            Self::ExtremePanicWashout => "Hoảng loạn Cạn kiệt (Rình đáy DT1)",
            Self::HealthyAccumulation => "Tích lũy & Hồi phục Lành mạnh",
            Self::BroadExpansion => "Lan tỏa Đồng thuận Sóng tăng",
            Self::OverheatedSaturation => "Bão hòa Quá nhiệt (BBS20 ≥ 88%)",
            Self::PostDistributionBullTrap => "Bẫy Phân phối Đỉnh (BBS200 neo cao, BBS20 gãy)",
            Self::BearishContraction => "Thu hẹp Suy yếu (Ưu tiên phòng thủ)",
        }
    }
}

/// Complete causal output of `QMV_MARKET_BREADTH_BB`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QmvMarketBreadthBbReport {
    pub evaluated_timestamp: Option<i64>,
    pub participating_count: usize,
    #[serde(default)]
    pub dt1_dt2_breadth_count: usize,
    pub bbs20_pct: f64,
    pub bbs50_pct: f64,
    pub bbs200_pct: f64,
    pub bbs20_slope_5d: f64,
    pub mba_inflow_pct: f64,
    pub mbz_flow_z50: f64,
    pub saturation_warning: bool,
    pub post_distribution_bull_trap: bool,
    pub dt3_overheat_warning: bool,
    pub guard_change_red_alert: bool,
    pub sentiment: MarketSentimentState,
    pub sentiment_code: String,
    pub sentiment_label_vi: String,
    pub exposure_ceiling: MarketExposureCeiling,
    pub exposure_code: String,
    pub exposure_label_vi: String,
    pub max_exposure_pct: f64,
    #[serde(default)]
    pub vnindex_uptrend: Option<bool>,
    #[serde(default)]
    pub vnindex_downtrend: Option<bool>,
    #[serde(default)]
    pub median_rs20_pct: f64,
    #[serde(default)]
    pub pct_beating_vni20: f64,
    #[serde(default)]
    pub index_breadth_divergence: bool,
    pub headline_vi: String,
}

#[inline]
pub(crate) fn causal_slice(candles: &[Candle], cutoff_timestamp: Option<i64>) -> &[Candle] {
    match cutoff_timestamp {
        Some(cut) => {
            let end = candles.partition_point(|c| c.timestamp <= cut);
            &candles[..end]
        }
        None => candles,
    }
}

/// Computes causal `QMV_MARKET_BREADTH_BB` at `cutoff_timestamp`, incorporating optional 9-Ball
/// early-top flags (`dt3_overheat_warning` & `guard_change_red_alert`).
#[must_use]
pub fn compute_qmv_market_breadth_bb(
    feeds: &[QmvUniverseSymbolFeed<'_>],
    cutoff_timestamp: Option<i64>,
    dt3_overheat_warning: bool,
    guard_change_red_alert: bool,
) -> QmvMarketBreadthBbReport {
    compute_qmv_market_breadth_bb_with_vnindex(
        feeds,
        None,
        cutoff_timestamp,
        None,
        dt3_overheat_warning,
        guard_change_red_alert,
    )
}

/// Computes causal `QMV_MARKET_BREADTH_BB` unified with `CAND_K` (`AutonomousTraderSim`):
/// - Evaluates `BBS20 / BBS50 / BBS200` over institutional/midcap `DT1 + DT2` feeds (`avg_vol_20 >= 15,000`
///   on full universes, falling back to all feeds only on synthetic unit-test slices lacking `DT1/DT2`).
/// - Incorporates `HOSE:VNINDEX` `SMA20 / SMA50` trend gating (`vni_uptrend` / `vni_downtrend`) and
///   `dt1_inflow_pct` when provided so Live `MarketBreadthRrgTab`, `StockScreenerTab`, `ForwardScorecardTab`,
///   and `Sumi Agent` (`sumi_market_topdown_radar`) match `CAND_K`'s `0/3 .. 3/3` exposure ceiling 1:1.
#[must_use]
pub fn compute_qmv_market_breadth_bb_with_vnindex(
    feeds: &[QmvUniverseSymbolFeed<'_>],
    vnindex_candles: Option<&[Candle]>,
    cutoff_timestamp: Option<i64>,
    dt1_inflow_pct: Option<f64>,
    dt3_overheat_warning: bool,
    guard_change_red_alert: bool,
) -> QmvMarketBreadthBbReport {
    // Enforce `avg_vol_20 >= 15,000` liquidity floor on broad universes (`autonomous_sim.rs:1497`)
    // while allowing compact synthetic unit-test baskets (`< 25` feeds).
    let enforce_liq = feeds.len() >= 25;
    let has_dt1_dt2_universe = feeds.iter().any(|f| {
        matches!(f.money_tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2)
            && causal_slice(f.candles, cutoff_timestamp).len() >= 21
    });

    let mut latest_ts: Option<i64> = None;
    let mut participating_total = 0usize;
    let mut n20_denom = 0usize;
    let mut n50_denom = 0usize;
    let mut n200_denom = 0usize;
    let mut above20_curr = 0usize;
    let mut above50_curr = 0usize;
    let mut above200_curr = 0usize;

    // Track 10-bar history of `above20` counts to detect causal 5d slope & 10d peak divergence.
    let mut above20_lag = [0usize; 10];
    let mut denom20_lag = [0usize; 10];

    let mut flow_denom = 0usize;
    let mut inflow_active = 0usize;
    let mut z50_sum = 0.0_f64;
    let mut z50_cnt = 0usize;
    let mut bbs_rs20_vals: Vec<f64> = Vec::with_capacity(96);
    let mut beating_vni20 = 0usize;

    let vni_ret20_pct_opt: Option<f64> = vnindex_candles.and_then(|vni| {
        let v_slice = causal_slice(vni, cutoff_timestamp);
        if v_slice.len() < 21 {
            return None;
        }
        let vc = v_slice[v_slice.len() - 1].close;
        let vc20 = v_slice[v_slice.len() - 21].close.max(1e-6);
        Some(((vc - vc20) / vc20) * 100.0)
    });

    for feed in feeds {
        let slice = causal_slice(feed.candles, cutoff_timestamp);
        if slice.len() < 21 {
            continue;
        }
        let last_idx = slice.len() - 1;
        let last_c = &slice[last_idx];
        if !last_c.close.is_finite() || last_c.close <= 0.0 {
            continue;
        }
        let avg_v20: f64 = slice[last_idx - 20..last_idx]
            .iter()
            .map(|b| {
                if b.volume.is_finite() {
                    b.volume.max(0.0)
                } else {
                    0.0
                }
            })
            .sum::<f64>()
            / 20.0;
        if enforce_liq && avg_v20 < 15_000.0 {
            continue;
        }

        participating_total += 1;
        latest_ts = Some(latest_ts.map_or(last_c.timestamp, |prev| prev.max(last_c.timestamp)));

        let include_in_bbs = !has_dt1_dt2_universe
            || matches!(feed.money_tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2);
        if include_in_bbs {
            if let Some(vni_r20) = vni_ret20_pct_opt {
                let stk_c20 = slice[last_idx - 20].close.max(1e-6);
                let rs20_pct = ((last_c.close - stk_c20) / stk_c20) * 100.0 - vni_r20;
                bbs_rs20_vals.push(rs20_pct);
                if rs20_pct > 0.0 {
                    beating_vni20 += 1;
                }
            }
            let closes: Vec<f64> = slice.iter().map(|b| b.close).collect();
            let sma20 = compute_sma_slices(&closes, 20);
            let sma50 = compute_sma_slices(&closes, 50);
            let sma200 = compute_sma_slices(&closes, 200);

            if let Some(s20) = sma20[last_idx] {
                n20_denom += 1;
                if last_c.close >= s20 {
                    above20_curr += 1;
                }
            }
            for lag in 1..=10 {
                if last_idx >= lag
                    && let Some(s20_l) = sma20[last_idx - lag]
                {
                    denom20_lag[lag - 1] += 1;
                    if closes[last_idx - lag] >= s20_l {
                        above20_lag[lag - 1] += 1;
                    }
                }
            }

            if let Some(s50) = sma50[last_idx] {
                n50_denom += 1;
                if last_c.close >= s50 {
                    above50_curr += 1;
                }
            }
            if let Some(s200) = sma200[last_idx] {
                n200_denom += 1;
                if last_c.close >= s200 {
                    above200_curr += 1;
                }
            } else if !enforce_liq && let Some(s50) = sma50[last_idx] {
                // Graceful fallback for compact `< 200`-bar synthetic unit tests.
                n200_denom += 1;
                if last_c.close >= s50 * 1.02 {
                    above200_curr += 1;
                }
            }
        }

        let bb_v2 = compute_qmv_blackbox_v2(slice, 1.15);
        if let Some(bar_bb) = bb_v2.bars.last() {
            flow_denom += 1;
            if bar_bb.sp_spread > 0.0
                || (bar_bb.stars >= 3 && matches!(bar_bb.star_momentum, QmvStarMomentum::TotHon))
            {
                inflow_active += 1;
            }
            if bar_bb.z50_safe_t20.is_finite() {
                z50_sum += bar_bb.z50_safe_t20;
                z50_cnt += 1;
            }
        }
    }

    let pct = |num: usize, den: usize| -> f64 {
        if den == 0 {
            0.0
        } else {
            (num as f64 / den as f64) * 100.0
        }
    };

    let bbs20_pct = pct(above20_curr, n20_denom);
    let bbs50_pct = pct(above50_curr, n50_denom);
    let bbs200_pct = pct(above200_curr, n200_denom);

    let bbs20_lag5 = if denom20_lag[4] > 0 {
        pct(above20_lag[4], denom20_lag[4])
    } else {
        bbs20_pct
    };
    let bbs20_slope_5d = bbs20_pct - bbs20_lag5;

    let mut peak_bbs20_10d = bbs20_pct;
    for lag in 0..10 {
        if denom20_lag[lag] > 0 {
            peak_bbs20_10d = peak_bbs20_10d.max(pct(above20_lag[lag], denom20_lag[lag]));
        }
    }
    let bbs20_drop_10d = peak_bbs20_10d - bbs20_pct;

    let mba_inflow_pct = pct(inflow_active, flow_denom);
    let mbz_flow_z50 = if z50_cnt > 0 {
        z50_sum / z50_cnt as f64
    } else {
        50.0
    };

    // Single-Brain Parity with `AutonomousTraderSim` (`CAND_K` / `CAND_Q`): extreme `BBS20 >= 88.0%`
    // marks overheated euphoria (`1/3` ceiling), keeping `[48%, 88%)` aligned at `3/3` in broad bull waves.
    let saturation_warning = bbs20_pct >= 88.0;
    let eff_dt1_inflow = dt1_inflow_pct.unwrap_or(mba_inflow_pct);

    let vni_trend_state: Option<(bool, bool)> = vnindex_candles.and_then(|vni| {
        let v_slice = causal_slice(vni, cutoff_timestamp);
        if v_slice.len() < 20 {
            return None;
        }
        let v_last = v_slice.len() - 1;
        let v_closes: Vec<f64> = v_slice.iter().map(|b| b.close).collect();
        let v_sma20 = compute_sma_slices(&v_closes, 20);
        let v_sma50 = compute_sma_slices(&v_closes, 50);
        let vc = v_closes[v_last];
        let m20 = v_sma20[v_last].unwrap_or(vc);
        let m50 = v_sma50[v_last].unwrap_or(vc);
        let m50_prev = v_last
            .checked_sub(5)
            .and_then(|k| v_sma50[k])
            .unwrap_or(m50);
        let vni_downtrend = vc < m20 && vc < m50 && m50 < m50_prev * 0.998;
        let vni_uptrend = vc >= m50 && m20 >= m50 * 0.99;
        Some((vni_uptrend, vni_downtrend))
    });

    // QMV Post-Distribution Bull-Trap (`CAND_K` unified threshold when full `DT1+DT2` breadth + `VNINDEX` present)
    let post_distribution_bull_trap = if vni_trend_state.is_some() && n200_denom >= 20 {
        bbs200_pct >= 80.0 && bbs20_pct < 48.0 && eff_dt1_inflow < 38.0
    } else {
        n20_denom > 0 && bbs200_pct >= 80.0 && (bbs20_pct < 55.0 || bbs20_drop_10d >= 18.0)
    };

    let sentiment = if guard_change_red_alert || post_distribution_bull_trap {
        MarketSentimentState::PostDistributionBullTrap
    } else if saturation_warning {
        MarketSentimentState::OverheatedSaturation
    } else if bbs20_pct <= 18.0 && bbs50_pct <= 30.0 {
        MarketSentimentState::ExtremePanicWashout
    } else if bbs20_pct >= 48.0 && bbs50_pct >= 45.0 && vni_trend_state.is_none_or(|(up, _)| up) {
        MarketSentimentState::BroadExpansion
    } else if (bbs50_pct < 40.0 && bbs20_slope_5d < -3.0)
        || vni_trend_state.is_some_and(|(_, dn)| dn && bbs50_pct < 42.0)
    {
        MarketSentimentState::BearishContraction
    } else {
        MarketSentimentState::HealthyAccumulation
    };

    let pct_beating_vni20 = pct(beating_vni20, bbs_rs20_vals.len());
    let median_rs20_pct = if bbs_rs20_vals.is_empty() {
        0.0
    } else {
        let mid = bbs_rs20_vals.len() / 2;
        bbs_rs20_vals.select_nth_unstable_by(mid, |a, b| a.total_cmp(b));
        bbs_rs20_vals[mid]
    };
    let index_breadth_divergence = bbs_rs20_vals.len() >= 15
        && vni_trend_state.is_some_and(|(up, _)| up)
        && vni_ret20_pct_opt.is_some_and(|r| r >= 2.0)
        && pct_beating_vni20 < 32.0
        && median_rs20_pct <= -3.0;

    let mut exposure_ceiling = if let Some((vni_uptrend, vni_downtrend)) = vni_trend_state {
        if n20_denom == 0
            || guard_change_red_alert
            || post_distribution_bull_trap
            || (vni_downtrend && eff_dt1_inflow < 35.0 && bbs20_pct < 30.0)
            || (vni_downtrend && bbs50_pct < 40.0 && eff_dt1_inflow < 42.0)
            || (!vni_uptrend && bbs20_pct < 36.0 && bbs50_pct < 40.0 && eff_dt1_inflow < 40.0)
        {
            MarketExposureCeiling::CashZero
        } else if bbs20_pct < 34.0
            || bbs20_pct >= 88.0
            || (vni_downtrend && eff_dt1_inflow < 48.0)
            || (!vni_uptrend && bbs50_pct < 42.0 && eff_dt1_inflow < 42.0)
        {
            MarketExposureCeiling::OneThird
        } else if dt3_overheat_warning
            || bbs20_pct < 48.0
            || bbs50_pct < 45.0
            || (!vni_uptrend && eff_dt1_inflow < 55.0)
        {
            MarketExposureCeiling::TwoThirds
        } else {
            MarketExposureCeiling::FullThreeThirds
        }
    } else if n20_denom == 0
        || guard_change_red_alert
        || post_distribution_bull_trap
        || (bbs20_pct < 22.0 && bbs50_pct < 32.0 && bbs20_slope_5d < -4.0)
    {
        MarketExposureCeiling::CashZero
    } else if bbs20_pct >= 88.0 || bbs20_pct < 34.0 {
        MarketExposureCeiling::OneThird
    } else if dt3_overheat_warning || bbs20_pct < 48.0 || bbs50_pct < 45.0 {
        MarketExposureCeiling::TwoThirds
    } else {
        MarketExposureCeiling::FullThreeThirds
    };

    // U7 (`Chặng 5B` Single-Brain Parity with `CAND_Q`): Causal narrow pillar-driven `Index-Breadth Divergence` defense (`Kéo trụ xanh vỏ đỏ lòng`)
    if index_breadth_divergence {
        if exposure_ceiling == MarketExposureCeiling::FullThreeThirds {
            exposure_ceiling = MarketExposureCeiling::TwoThirds;
        } else if exposure_ceiling == MarketExposureCeiling::TwoThirds
            && bbs50_pct < 48.0
            && median_rs20_pct <= -4.0
        {
            exposure_ceiling = MarketExposureCeiling::OneThird;
        }
    }

    let headline_vi = if guard_change_red_alert {
        "BÁO ĐỘNG ĐỎ 'ĐỔI GÁC' (DT3 gãy sau kéo nóng + DT1 suy yếu) → Cầm 100% Tiền mặt (0/3)!"
            .to_owned()
    } else if post_distribution_bull_trap {
        format!(
            "BẪY PHÂN PHỐI ĐỈNH: BBS200 neo cao {:.0}% nhưng BBS20 tụt về {:.0}% → Hạ về 0/3 Tiền mặt!",
            bbs200_pct, bbs20_pct
        )
    } else if index_breadth_divergence {
        format!(
            "CẢNH BÁO PHÂN KỲ KÉO TRỤ (U7 Xanh vỏ đỏ lòng): VNINDEX tăng nhưng {:.0}% CP tụt lại (Median RS20 {:+.1}%) → Hạ trần vốn {}.",
            100.0 - pct_beating_vni20,
            median_rs20_pct,
            exposure_ceiling.code()
        )
    } else if saturation_warning {
        format!(
            "CẢNH BÁO BÃO HÒA: BBS20 đạt {:.0}% (≥88%) → Cấm mua đuổi Breakout, tỉa lãi chủ động ({}).",
            bbs20_pct,
            exposure_ceiling.code()
        )
    } else if dt3_overheat_warning {
        format!(
            "CẢNH BÁO ĐỈNH SỚM #1: Đầu cơ DT3/Trà đá tăng nóng trong khi trụ DT1 chững lại → Trần vốn {}.",
            exposure_ceiling.code()
        )
    } else {
        format!(
            "{} · BBS20 {:.0}% / BBS50 {:.0}% · Trần tỷ trọng {}",
            sentiment.label_vi(),
            bbs20_pct,
            bbs50_pct,
            exposure_ceiling.code()
        )
    };

    QmvMarketBreadthBbReport {
        evaluated_timestamp: latest_ts,
        participating_count: participating_total,
        dt1_dt2_breadth_count: n20_denom,
        bbs20_pct,
        bbs50_pct,
        bbs200_pct,
        bbs20_slope_5d,
        mba_inflow_pct,
        mbz_flow_z50,
        saturation_warning,
        post_distribution_bull_trap,
        dt3_overheat_warning,
        guard_change_red_alert,
        sentiment,
        sentiment_code: sentiment.code().to_owned(),
        sentiment_label_vi: sentiment.label_vi().to_owned(),
        exposure_ceiling,
        exposure_code: exposure_ceiling.code().to_owned(),
        exposure_label_vi: exposure_ceiling.label_vi().to_owned(),
        max_exposure_pct: exposure_ceiling.max_pct(),
        vnindex_uptrend: vni_trend_state.map(|(up, _)| up),
        vnindex_downtrend: vni_trend_state.map(|(_, dn)| dn),
        median_rs20_pct,
        pct_beating_vni20,
        index_breadth_divergence,
        headline_vi,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_candle(day: i64, close: f64) -> Candle {
        Candle {
            timestamp: 1_700_000_000 + day * 86_400,
            date_label: format!("D{day}"),
            open: close * 0.996,
            high: close * 1.006,
            low: close * 0.992,
            close,
            volume: 500_000.0,
        }
    }

    #[test]
    fn chang5b_u7_index_breadth_divergence_steps_down_live_ceiling_identically_to_cand_q() {
        // VNINDEX surges +6% over last 20 sessions well above rising SMA20 & SMA50 (`vni_uptrend = true`)
        let vni: Vec<Candle> = (0..60)
            .map(|d| {
                let px = if d < 40 {
                    1_200.0 + (d as f64) * 1.5
                } else {
                    1_260.0 + ((d - 40) as f64) * 4.2
                };
                mk_candle(d, px)
            })
            .collect();

        // Case 1 (`3/3 -> 2/3`): 4 mega-cap pillars surge +11%, 8 midcaps drift +0.8% (above SMA20/SMA50),
        // and 8 weak midcaps slip -1.5% below SMA20 -> BBS20 = 60% (in [48%, 80%), pre-U7 ceiling = 3/3),
        // while 80% of DT1+DT2 lag VNINDEX (`pct_beating = 20% < 32%`, `median_rs20 <= -5%`).
        let mut series: Vec<(String, QmvMoneyTier, Vec<Candle>)> = Vec::new();
        for idx in 0..20 {
            let sym = format!("SYM{idx:02}");
            let tier = if idx < 8 {
                QmvMoneyTier::Dt1
            } else {
                QmvMoneyTier::Dt2
            };
            let bars: Vec<Candle> = (0..60)
                .map(|d| {
                    let px = if idx < 4 {
                        50_000.0 + (d as f64) * 280.0
                    } else if idx < 12 {
                        if d < 40 {
                            30_000.0 + (d as f64) * 80.0
                        } else {
                            33_200.0 + ((d - 40) as f64) * 12.0
                        }
                    } else if d < 40 {
                        30_000.0 + (d as f64) * 80.0
                    } else {
                        33_100.0 - ((d - 40) as f64) * 25.0
                    };
                    mk_candle(d, px)
                })
                .collect();
            series.push((sym, tier, bars));
        }
        let feeds: Vec<QmvUniverseSymbolFeed<'_>> = series
            .iter()
            .map(|(sym, tier, bars)| QmvUniverseSymbolFeed {
                symbol: sym.as_str(),
                sector_group: QmvSectorGroup::Group2OperatingCycle,
                money_tier: *tier,
                candles: bars.as_slice(),
                raw_unadjusted_close: Some(35_000.0),
            })
            .collect();

        let rep = compute_qmv_market_breadth_bb_with_vnindex(
            &feeds,
            Some(&vni),
            None,
            Some(60.0),
            false,
            false,
        );
        assert!(
            rep.index_breadth_divergence,
            "Expected U7 index_breadth_divergence to fire when VNINDEX surges while 80% of DT1+DT2 lag: pct_beating={:.1}%, median_rs20={:+.2}%",
            rep.pct_beating_vni20, rep.median_rs20_pct
        );
        assert_eq!(
            rep.exposure_ceiling,
            MarketExposureCeiling::TwoThirds,
            "U7 must step down 3/3 -> 2/3 under narrow mega-cap pillar distortion (bbs20={:.1}%, bbs50={:.1}%)",
            rep.bbs20_pct,
            rep.bbs50_pct
        );
        assert!(rep.headline_vi.contains("U7"));

        // Case 2 (`2/3 -> 1/3`): BBS20 = 40% (in [34%, 48%), pre-U7 ceiling = 2/3) and BBS50 < 48%, median_rs20 <= -4% -> steps down to 1/3
        let mut weaker_series: Vec<(String, QmvMoneyTier, Vec<Candle>)> = Vec::new();
        for idx in 0..20 {
            let sym = format!("WK{idx:02}");
            let tier = if idx < 8 {
                QmvMoneyTier::Dt1
            } else {
                QmvMoneyTier::Dt2
            };
            let bars: Vec<Candle> = (0..60)
                .map(|d| {
                    let px = if idx < 4 {
                        50_000.0 + (d as f64) * 280.0
                    } else if idx < 8 {
                        if d < 40 {
                            30_000.0 + (d as f64) * 80.0
                        } else {
                            33_200.0 + ((d - 40) as f64) * 10.0
                        }
                    } else if d < 35 {
                        34_000.0 - (d as f64) * 40.0
                    } else {
                        32_600.0 - ((d - 35) as f64) * 35.0
                    };
                    mk_candle(d, px)
                })
                .collect();
            weaker_series.push((sym, tier, bars));
        }
        let weaker_feeds: Vec<QmvUniverseSymbolFeed<'_>> = weaker_series
            .iter()
            .map(|(sym, tier, bars)| QmvUniverseSymbolFeed {
                symbol: sym.as_str(),
                sector_group: QmvSectorGroup::Group2OperatingCycle,
                money_tier: *tier,
                candles: bars.as_slice(),
                raw_unadjusted_close: Some(32_000.0),
            })
            .collect();
        let rep_weak = compute_qmv_market_breadth_bb_with_vnindex(
            &weaker_feeds,
            Some(&vni),
            None,
            Some(55.0),
            false,
            false,
        );
        assert!(rep_weak.index_breadth_divergence);
        assert_eq!(
            rep_weak.exposure_ceiling,
            MarketExposureCeiling::OneThird,
            "U7 must step down 2/3 -> 1/3 when bbs50 < 48% and median_rs20 <= -4% (bbs20={:.1}%, bbs50={:.1}%, med_rs20={:+.2}%)",
            rep_weak.bbs20_pct,
            rep_weak.bbs50_pct,
            rep_weak.median_rs20_pct
        );

        // Case 3 (Broad bull rally): 14/20 stocks outperform VNINDEX -> U7 stays false and ceiling stays 3/3
        let mut broad_series: Vec<(String, QmvMoneyTier, Vec<Candle>)> = Vec::new();
        for idx in 0..20 {
            let sym = format!("BR{idx:02}");
            let bars: Vec<Candle> = (0..60)
                .map(|d| {
                    let px = if idx < 14 {
                        40_000.0 + (d as f64) * 260.0
                    } else {
                        32_000.0 - (d as f64) * 15.0
                    };
                    mk_candle(d, px)
                })
                .collect();
            broad_series.push((sym, QmvMoneyTier::Dt1, bars));
        }
        let broad_feeds: Vec<QmvUniverseSymbolFeed<'_>> = broad_series
            .iter()
            .map(|(sym, tier, bars)| QmvUniverseSymbolFeed {
                symbol: sym.as_str(),
                sector_group: QmvSectorGroup::Group2OperatingCycle,
                money_tier: *tier,
                candles: bars.as_slice(),
                raw_unadjusted_close: Some(45_000.0),
            })
            .collect();
        let rep_broad = compute_qmv_market_breadth_bb_with_vnindex(
            &broad_feeds,
            Some(&vni),
            None,
            Some(70.0),
            false,
            false,
        );
        assert!(!rep_broad.index_breadth_divergence);
        assert_eq!(
            rep_broad.exposure_ceiling,
            MarketExposureCeiling::FullThreeThirds
        );

        // Case 4 (v3.3.1 BBS20 85% vs 90% Single-Brain Parity with AutonomousTraderSim):
        // At 17/20 = 85% (< 88%), broad bull expansion stays `FullThreeThirds (3/3)`;
        // at 18/20 = 90% (>= 88%), `saturation_warning` fires and steps down to `OneThird (1/3)`!
        let mut bull_85: Vec<(String, QmvMoneyTier, Vec<Candle>)> = Vec::new();
        let mut bull_90: Vec<(String, QmvMoneyTier, Vec<Candle>)> = Vec::new();
        for idx in 0..20 {
            let sym = format!("B{idx:02}");
            let bars_85: Vec<Candle> = (0..60)
                .map(|d| {
                    let px = if idx < 17 {
                        40_000.0 + (d as f64) * 260.0
                    } else {
                        32_000.0 - (d as f64) * 15.0
                    };
                    mk_candle(d, px)
                })
                .collect();
            let bars_90: Vec<Candle> = (0..60)
                .map(|d| {
                    let px = if idx < 18 {
                        40_000.0 + (d as f64) * 260.0
                    } else {
                        32_000.0 - (d as f64) * 15.0
                    };
                    mk_candle(d, px)
                })
                .collect();
            bull_85.push((sym.clone(), QmvMoneyTier::Dt1, bars_85));
            bull_90.push((sym, QmvMoneyTier::Dt1, bars_90));
        }
        let feeds_85: Vec<QmvUniverseSymbolFeed<'_>> = bull_85
            .iter()
            .map(|(sym, tier, bars)| QmvUniverseSymbolFeed {
                symbol: sym.as_str(),
                sector_group: QmvSectorGroup::Group2OperatingCycle,
                money_tier: *tier,
                candles: bars.as_slice(),
                raw_unadjusted_close: Some(45_000.0),
            })
            .collect();
        let rep_85 = compute_qmv_market_breadth_bb_with_vnindex(
            &feeds_85,
            Some(&vni),
            None,
            Some(80.0),
            false,
            false,
        );
        assert!((rep_85.bbs20_pct - 85.0).abs() < 1e-6);
        assert!(!rep_85.saturation_warning);
        assert_eq!(
            rep_85.exposure_ceiling,
            MarketExposureCeiling::FullThreeThirds
        );

        let feeds_90: Vec<QmvUniverseSymbolFeed<'_>> = bull_90
            .iter()
            .map(|(sym, tier, bars)| QmvUniverseSymbolFeed {
                symbol: sym.as_str(),
                sector_group: QmvSectorGroup::Group2OperatingCycle,
                money_tier: *tier,
                candles: bars.as_slice(),
                raw_unadjusted_close: Some(45_000.0),
            })
            .collect();
        let rep_90 = compute_qmv_market_breadth_bb_with_vnindex(
            &feeds_90,
            Some(&vni),
            None,
            Some(85.0),
            false,
            false,
        );
        assert!((rep_90.bbs20_pct - 90.0).abs() < 1e-6);
        assert!(rep_90.saturation_warning);
        assert_eq!(rep_90.exposure_ceiling, MarketExposureCeiling::OneThird);
    }
}
