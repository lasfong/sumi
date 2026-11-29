//! `QMV × Medio × Nukida` Blind Trading Dojo Engine (`Milestone M5–M7`).
//!
//! Provides:
//! 1. Thematic Historical Scenario Pack Discovery (`DojoScenarioTheme`) scanning real OHLCV series
//!    for textbook setups (`S1..S11`) while enforcing `>= 100` lookback bars and `>= 45` forward bars.
//! 2. Static Sample Tagging (`DojoStaticSampleTag`) for rapid 100-chart Nukida pattern recognition drills.
//! 3. Causal `0–100` Discipline Judge (`evaluate_dojo_discipline_score`) scoring any Trader or `Sumi Agent`
//!    practice session across 5 `20`-point QMV × Medio × Nukida execution pillars.

use serde::{Deserialize, Serialize};

use crate::indicators::{
    MedioTrendState, QmvVpaRegimeState, compute_pa_medio_structure, compute_pa_nukida_123bo,
    compute_qmv_blackbox_v2, compute_qmv_merged_vpa, compute_qmv_regime_ribbon_div,
};
use crate::model::Candle;
use crate::trading::{ClosedTrade, Position, PositionSide};

/// Curated Dojo Scenario Pack themes (`S1..S10` + Distribution Defense).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DojoScenarioTheme {
    #[default]
    AllRandom,
    QmvVpaSpringAccumulation,
    QmvBb15TrendPullback,
    PaMedioPullbackChoch,
    UnifiedTamHop123Bo,
    DistributionTrapDefense,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DojoScenarioThemeMetaDto {
    pub code: String,
    pub label_vi: String,
    pub playbook_focus: String,
    pub description_vi: String,
}

impl DojoScenarioTheme {
    pub const ALL: [Self; 6] = [
        Self::AllRandom,
        Self::QmvVpaSpringAccumulation,
        Self::QmvBb15TrendPullback,
        Self::PaMedioPullbackChoch,
        Self::UnifiedTamHop123Bo,
        Self::DistributionTrapDefense,
    ];

    #[must_use]
    pub fn from_slug(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "qmv_vpa_spring_accumulation" | "vpa_spring" | "s1" => Self::QmvVpaSpringAccumulation,
            "qmv_bb15_trend_pullback" | "bb15_pullback" | "s7" => Self::QmvBb15TrendPullback,
            "pa_medio_pullback_choch" | "medio_choch" | "s9" => Self::PaMedioPullbackChoch,
            "unified_tam_hop_123bo" | "tam_hop" | "s10" => Self::UnifiedTamHop123Bo,
            "distribution_trap_defense" | "trap_defense" => Self::DistributionTrapDefense,
            _ => Self::AllRandom,
        }
    }

    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::AllRandom => "all_random",
            Self::QmvVpaSpringAccumulation => "qmv_vpa_spring_accumulation",
            Self::QmvBb15TrendPullback => "qmv_bb15_trend_pullback",
            Self::PaMedioPullbackChoch => "pa_medio_pullback_choch",
            Self::UnifiedTamHop123Bo => "unified_tam_hop_123bo",
            Self::DistributionTrapDefense => "distribution_trap_defense",
        }
    }

    #[must_use]
    pub fn meta(self) -> DojoScenarioThemeMetaDto {
        let (lbl, pb, desc) = match self {
            Self::AllRandom => (
                "Ngẫu nhiên Toàn Thị Trường",
                "S1..S11",
                "Chọn ngẫu nhiên mã & giai đoạn lịch sử chuẩn hóa 100.00 không gợi ý trước chủ đề.",
            ),
            Self::QmvVpaSpringAccumulation => (
                "QMV S1/S8 — Cạn Cung, Spring & Retest Đổi Vai",
                "S1 / S8",
                "Rèn mắt đọc nến ghép VPA, cạn cung SMA5 và Spring tại vùng hỗ trợ 2–3 chạm.",
            ),
            Self::QmvBb15TrendPullback => (
                "QMV S3/S7 — Chỉnh Sóng Đẹp BB(15,2) & Ichimoku V7",
                "S3 / S7",
                "Đón nhịp tụt dải giữa BB(15,2) lần 2 hoặc vượt mây V7 (6-18-36) trong Uptrend.",
            ),
            Self::PaMedioPullbackChoch => (
                "Medio PA S9 — Đón CHoCH Kết Thúc Sóng Hồi Tại Keylevel",
                "S9",
                "Xác định Keylevel quan trọng + hợp lưu Đỉnh cũ == Fibo 0.5–0.618 và bóp cò CHoCH.",
            ),
            Self::UnifiedTamHop123Bo => (
                "Tam Hợp S10 — Medio Keylevel × VPA × Nukida 123BO",
                "S10",
                "Hội tụ đủ Cấu trúc Medio, Dòng tiền Hộp đen ≥4★ và mô hình Nukida 1-1'-2-3-BO.",
            ),
            Self::DistributionTrapDefense => (
                "Phòng Thủ Đỉnh — Cây Thông Noel, Upthrust & False Break",
                "Defense",
                "Rèn kỷ luật đứng ngoài hoặc thoát hàng khi gặp Tiết cung → Nổ Vol phân phối.",
            ),
        };
        DojoScenarioThemeMetaDto {
            code: self.slug().to_owned(),
            label_vi: lbl.to_owned(),
            playbook_focus: pb.to_owned(),
            description_vi: desc.to_owned(),
        }
    }
}

/// Scans `candles` for historical cut indices (`100 <= idx <= len - 45`) matching `theme`
/// using ONLY causal features at `idx` (`..=idx`).
#[must_use]
pub fn find_dojo_scenario_cuts(candles: &[Candle], theme: DojoScenarioTheme) -> Vec<usize> {
    if candles.len() < 155 {
        return Vec::new();
    }
    let min_cut = 100usize;
    let max_cut = candles.len() - 45;
    if theme == DojoScenarioTheme::AllRandom {
        return (min_cut..=max_cut).step_by(5).collect();
    }

    let vpa = compute_qmv_merged_vpa(candles, 0.07);
    let reg = compute_qmv_regime_ribbon_div(candles);
    let bb = compute_qmv_blackbox_v2(candles, 1.15);
    let medio = compute_pa_medio_structure(candles);
    let nukida = compute_pa_nukida_123bo(candles);

    let mut matches = Vec::new();
    for i in min_cut..=max_cut {
        let hit = match theme {
            DojoScenarioTheme::AllRandom => true,
            DojoScenarioTheme::QmvVpaSpringAccumulation => {
                vpa[i].spring
                    || vpa[i].vpa_state == QmvVpaRegimeState::HealthyAbsorption
                    || vpa[i].vpa_state == QmvVpaRegimeState::CanCungExhaust
                    || vpa[i].vpa_state == QmvVpaRegimeState::TietCung2A2
            }
            DojoScenarioTheme::QmvBb15TrendPullback => {
                reg[i].bb15_2_second_dip_buy || reg[i].ichimoku_v7_bear_trap_buy
            }
            DojoScenarioTheme::PaMedioPullbackChoch => {
                medio[i].pullback_ended_trigger || medio[i].diamond_confluence
            }
            DojoScenarioTheme::UnifiedTamHop123Bo => {
                medio[i].trend == MedioTrendState::Uptrend
                    && (nukida[i].active_123bo.is_some() || bb.bars[i].stars >= 4)
            }
            DojoScenarioTheme::DistributionTrapDefense => {
                vpa[i].upthrust
                    || vpa[i].vpa_state == QmvVpaRegimeState::ChristmasTreeClimax
                    || medio[i].false_break_trap
            }
        };
        if hit {
            // Place the initial cut 1–2 bars BEFORE or AT the setup bar so the student can spot and execute it!
            matches.push(i.saturating_sub(1).max(min_cut));
        }
    }
    matches.dedup();
    matches
}

/// Static Sample Tagging record for rapid Nukida 100-chart visual pattern recognition (`M5`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DojoStaticSampleTag {
    pub id: String,
    pub alias_or_ticker: String,
    pub cursor_bar_index: usize,
    pub pattern_tag: String,
    pub entry_mode: String,
    pub estimated_rr: f64,
    pub note: String,
    pub created_at_ms: i64,
}

/// 5-Pillar (`0–100` pts) `QMV × Medio × Nukida` Dojo Discipline Scorecard (`M5` & `M7`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DojoDisciplineScorecard {
    pub total_score_100: u8,
    /// `"S"` (`>=90`), `"A"` (`>=80`), `"B"` (`>=70`), `"C"` (`>=55`), `"F"` (`<55`)
    pub grade: String,
    pub sl_and_rr_gate_score_20: u8,
    pub structure_keylevel_score_20: u8,
    pub vpa_flow_timing_score_20: u8,
    pub lot_and_t2_sizing_score_20: u8,
    pub exit_execution_score_20: u8,
    pub evaluated_trades: usize,
    pub strengths_vi: Vec<String>,
    pub violations_vi: Vec<String>,
}

/// Evaluates a Trader's or `Sumi Agent`'s Dojo execution causally against `candles[..=cursor_idx]` (`0–100` pts).
#[must_use]
pub fn evaluate_dojo_discipline_score(
    candles: &[Candle],
    cursor_idx: usize,
    initial_equity: f64,
    closed_trades: &[ClosedTrade],
    open_position: Option<&Position>,
) -> DojoDisciplineScorecard {
    let end = cursor_idx.min(candles.len().saturating_sub(1));
    let slice = if candles.is_empty() {
        &[][..]
    } else {
        &candles[..=end]
    };

    if closed_trades.is_empty() && open_position.is_none() {
        // Check if standing aside was actually disciplined defense in a Downtrend / Trap!
        let medio = compute_pa_medio_structure(slice);
        let defensive_ok = medio
            .last()
            .is_some_and(|m| m.trend != MedioTrendState::Uptrend || m.in_no_mans_land);
        let base = if defensive_ok { 84_u8 } else { 72_u8 };
        return DojoDisciplineScorecard {
            total_score_100: base,
            grade: if base >= 80 { "A" } else { "B" }.to_owned(),
            sl_and_rr_gate_score_20: 18,
            structure_keylevel_score_20: if defensive_ok { 19 } else { 14 },
            vpa_flow_timing_score_20: 15,
            lot_and_t2_sizing_score_20: 18,
            exit_execution_score_20: 14,
            evaluated_trades: 0,
            strengths_vi: vec![if defensive_ok {
                "Kiên nhẫn đứng ngoài cầm tiền khi cấu trúc chưa thuận hoặc đang ở Lưng chừng (No-Man's Land)."
                    .to_owned()
            } else {
                "Bảo toàn 100% vốn, không vào lệnh FOMO bừa bãi.".to_owned()
            }],
            violations_vi: Vec::new(),
        };
    }

    let vpa = compute_qmv_merged_vpa(slice, 0.07);
    let bb = compute_qmv_blackbox_v2(slice, 1.15);
    let medio = compute_pa_medio_structure(slice);

    let mut sl_pts = 20_i32;
    let mut struct_pts = 20_i32;
    let mut vpa_pts = 20_i32;
    let mut size_pts = 20_i32;
    let mut exit_pts = 20_i32;
    let mut strengths = Vec::new();
    let mut violations = Vec::new();

    let total_positions = closed_trades.len() + usize::from(open_position.is_some());
    let mut sl_adherent = 0usize;

    for tr in closed_trades {
        let e_idx = tr.entry_base_index.min(slice.len().saturating_sub(1));
        if tr.had_initial_sl_at_open {
            sl_adherent += 1;
        } else {
            sl_pts -= 8;
            violations.push(format!(
                "Lệnh #{}: Mở vị thế KHÔNG đặt Cắt lỗ (SL) ban đầu — vi phạm Hiến pháp QMV × Nukida.",
                tr.trade_id
            ));
        }

        // Check risk sizing <= 2.5% of initial equity
        if let Some(sl) = tr.initial_stop_loss
            && initial_equity > 0.0
        {
            let risk_amt = (tr.entry_price - sl).abs() * tr.quantity;
            let risk_pct = (risk_amt / initial_equity) * 100.0;
            if risk_pct > 2.6 {
                size_pts -= 6;
                violations.push(format!(
                    "Lệnh #{}: Rủi ro {:.1}% NAV vượt trần an toàn 2.0–2.5% mỗi lệnh.",
                    tr.trade_id, risk_pct
                ));
            }
        }

        if let Some(m) = medio.get(e_idx) {
            let counter = (tr.side == PositionSide::Long && m.trend == MedioTrendState::Downtrend)
                || (tr.side == PositionSide::Short && m.trend == MedioTrendState::Uptrend);
            if counter {
                struct_pts -= 7;
                violations.push(format!(
                    "Lệnh #{}: Đánh ngược xu hướng cấu trúc Keylevel Medio hiện hành.",
                    tr.trade_id
                ));
            }
            if m.in_no_mans_land {
                struct_pts -= 5;
                violations.push(format!(
                    "Lệnh #{}: Mua đuổi tại vùng Lưng chừng (No-Man's Land) xa Keylevel bảo vệ.",
                    tr.trade_id
                ));
            }
        }

        if let Some(vp) = vpa.get(e_idx)
            && tr.side == PositionSide::Long
            && (vp.upthrust || vp.vpa_state == QmvVpaRegimeState::ChristmasTreeClimax)
        {
            vpa_pts -= 8;
            violations.push(format!(
                "Lệnh #{}: Mua đúng nến Upthrust / Cảnh báo Cây thông Noel (Nổ Vol không tăng giá).",
                tr.trade_id
            ));
        } else if let Some(b_pt) = bb.bars.get(e_idx)
            && tr.side == PositionSide::Long
            && b_pt.stars >= 3
        {
            strengths.push(format!(
                "Lệnh #{}: Vào lệnh đồng thuận dòng tiền Hộp đen ({}★).",
                tr.trade_id, b_pt.stars
            ));
        }

        if let Some(rm) = tr.r_multiple
            && rm < -1.35
        {
            exit_pts -= 7;
            violations.push(format!(
                "Lệnh #{}: Để lỗ trượt tới {:.2}R (gồng lỗ / dời SL rộng hơn kế hoạch).",
                tr.trade_id, rm
            ));
        }
    }

    if let Some(op) = open_position {
        if op.had_initial_sl_at_open || op.stop_loss.is_some() {
            sl_adherent += 1;
        } else {
            sl_pts -= 8;
            violations.push("Vị thế đang mở chưa cài đặt mức Cắt lỗ (SL) bảo vệ.".to_owned());
        }
    }

    if sl_adherent == total_positions && total_positions > 0 {
        strengths.push(format!(
            "Tuân thủ 100% kỷ luật đặt Cắt lỗ ngay khi mở lệnh ({sl_adherent}/{total_positions})."
        ));
    }
    if violations.is_empty() {
        strengths.push(
            "Thực thi chuẩn xác kỷ luật QMV × Medio × Nukida, không phát sinh lỗi FOMO.".to_owned(),
        );
    }
    strengths.truncate(4);
    violations.truncate(5);

    let s1 = sl_pts.clamp(0, 20) as u8;
    let s2 = struct_pts.clamp(0, 20) as u8;
    let s3 = vpa_pts.clamp(0, 20) as u8;
    let s4 = size_pts.clamp(0, 20) as u8;
    let s5 = exit_pts.clamp(0, 20) as u8;
    let total = s1 + s2 + s3 + s4 + s5;
    let grade = match total {
        90..=100 => "S",
        80..=89 => "A",
        70..=79 => "B",
        55..=69 => "C",
        _ => "F",
    }
    .to_owned();

    DojoDisciplineScorecard {
        total_score_100: total,
        grade,
        sl_and_rr_gate_score_20: s1,
        structure_keylevel_score_20: s2,
        vpa_flow_timing_score_20: s3,
        lot_and_t2_sizing_score_20: s4,
        exit_execution_score_20: s5,
        evaluated_trades: total_positions,
        strengths_vi: strengths,
        violations_vi: violations,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trading::FillReason;

    #[test]
    fn dojo_discipline_judge_penalizes_missing_sl_and_rewards_clean_execution() {
        let candles: Vec<Candle> = (0..180)
            .map(|i| {
                let p = 100.0 + (i as f64) * 0.35;
                Candle {
                    timestamp: 946_857_600 + (i as i64) * 86_400,
                    date_label: format!("D{i:03}"),
                    open: p - 0.2,
                    high: p + 0.8,
                    low: p - 0.6,
                    close: p + 0.25,
                    volume: 100_000.0 + (i % 5) as f64 * 15_000.0,
                }
            })
            .collect();

        let clean_trade = ClosedTrade {
            trade_id: 1,
            side: PositionSide::Long,
            quantity: 100.0,
            entry_price: 140.0,
            exit_price: 148.0,
            entry_base_index: 120,
            exit_base_index: 135,
            entry_timestamp: candles[120].timestamp,
            exit_timestamp: candles[135].timestamp,
            exit_reason: FillReason::TakeProfitExit,
            initial_stop_loss: Some(137.0),
            had_initial_sl_at_open: true,
            gross_pnl: 800.0,
            total_fees: 20.0,
            net_pnl: 780.0,
            return_pct: 5.57,
            r_multiple: Some(2.6),
        };
        let clean_score = evaluate_dojo_discipline_score(
            &candles,
            140,
            100_000.0,
            std::slice::from_ref(&clean_trade),
            None,
        );
        assert!(clean_score.total_score_100 >= 85);

        let mut reckless = clean_trade;
        reckless.had_initial_sl_at_open = false;
        reckless.initial_stop_loss = None;
        reckless.r_multiple = Some(-2.4);
        let bad_score = evaluate_dojo_discipline_score(&candles, 140, 100_000.0, &[reckless], None);
        assert!(bad_score.total_score_100 < clean_score.total_score_100);
        assert!(!bad_score.violations_vi.is_empty());
    }
}
