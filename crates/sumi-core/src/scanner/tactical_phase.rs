//! `MarketTacticalPhaseSnapshotV1` — Deterministic 5-Phase Vietnam Market Tactical Map (`Sumi v4.3 Upg-6`).
//!
//! Synthesizes [`MarketSlotGearboxSnapshot`], [`QmvMarketBreadthBbReport`], and [`NineBallRotationReport`]
//! into an actionable 5-Phase tactical regime without modifying `sumi_v4_signature.rs` (`Gate 7` sealed).

use serde::{Deserialize, Serialize};

use crate::indicators::{MarketSlotGearboxSnapshot, SUMI_V4_SLOT_NAV_PCT};

use super::qmv_9ball::NineBallRotationReport;
use super::qmv_breadth::{MarketSentimentState, QmvMarketBreadthBbReport};

/// Canonical 5-Phase Causal Market Tactical Classification (`Sumi v4.3 Upg-6`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarketTacticalPhaseKind {
    /// `Pha 1` (`0 -> 2 Slot`): Phục hồi sớm rời vùng hoảng loạn `EXTREME_PANIC_WASHOUT` với xung lực `DT1 >= 65%`.
    Phase1EarlyRecovery,
    /// `Pha 2` (`4 Slot`): Mở rộng chọn lọc trên `PIT DT1 + DT2` (+ mã thăng hạng nóng `U4`) vượt `U6 PIT BCTC`.
    Phase2SelectiveExpansion,
    /// `Pha 3` (`6 Slot`): Đại sóng đồng thuận (`M2 + M3` song kiếm, trần mở mới `1` mã #1/ngày, nuôi `50% Core` bám `SMA50`).
    Phase3BroadBull,
    /// `Pha 4` (`0..2 Slot`): Đi ngang kéo trụ phân hóa kiểu `2025–2026` (`U7 index_breadth_divergence` hoặc `pit_breadth < 53%`).
    Phase4NarrowPillarSideway,
    /// `Pha 5` (`0 Slot` Cơ sở): Phân phối đỉnh / `"Đổi gác"` / Downtrend dưới `SMA50` — ưu tiên thoát chủ động & `S11 SHORT (T+0)`.
    Phase5DistributionDowntrend,
}

impl MarketTacticalPhaseKind {
    #[inline]
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Phase1EarlyRecovery => "phase1_early_recovery",
            Self::Phase2SelectiveExpansion => "phase2_selective_expansion",
            Self::Phase3BroadBull => "phase3_broad_bull",
            Self::Phase4NarrowPillarSideway => "phase4_narrow_pillar_sideway",
            Self::Phase5DistributionDowntrend => "phase5_distribution_downtrend",
        }
    }

    #[inline]
    #[must_use]
    pub const fn phase_number(self) -> u8 {
        match self {
            Self::Phase1EarlyRecovery => 1,
            Self::Phase2SelectiveExpansion => 2,
            Self::Phase3BroadBull => 3,
            Self::Phase4NarrowPillarSideway => 4,
            Self::Phase5DistributionDowntrend => 5,
        }
    }

    #[inline]
    #[must_use]
    pub const fn label_vi(self) -> &'static str {
        match self {
            Self::Phase1EarlyRecovery => "Pha 1 · Phục Hồi Sớm Rời Đáy (0→2 Slot)",
            Self::Phase2SelectiveExpansion => "Pha 2 · Mở Rộng Chọn Lọc (4 Slot)",
            Self::Phase3BroadBull => "Pha 3 · Đại Sóng Đồng Thuận (6 Slot)",
            Self::Phase4NarrowPillarSideway => "Pha 4 · Đi Ngang Kéo Trụ Phân Hóa (0..2 Slot)",
            Self::Phase5DistributionDowntrend => "Pha 5 · Phân Phối / Downtrend (0 Slot Cơ Sở)",
        }
    }
}

/// Complete deterministic tactical snapshot produced for Screener, Co-Pilot, `"Tờ Lệnh Sáng T+1"`, and MCP.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketTacticalPhaseSnapshotV1 {
    pub phase: MarketTacticalPhaseKind,
    pub phase_code: String,
    pub phase_number: u8,
    pub phase_label_vi: String,
    pub gearbox_max_slots: u8,
    pub recommended_max_slots: u8,
    pub slot_nav_pct: f64,
    pub vni_above_sma50: bool,
    pub pit_breadth_above_sma50_pct: f64,
    pub dt1_inflow_pct: f64,
    pub index_breadth_divergence: bool,
    pub guard_change_red_alert: bool,
    pub post_distribution_bull_trap: bool,
    /// When `true` (`Phase 4`), Screener & `"Tờ Lệnh Sáng T+1"` default to filtering out weak stocks with `RS20 < 0%`.
    pub lock_weak_rs20_default: bool,
    /// `"SHORT_T0"` | `"LONG_T0"` | `"SELECTIVE_T0"`
    pub derivatives_s11_stance: String,
    pub priority_playbooks: Vec<String>,
    pub tactical_guidance_vi: String,
    pub tactical_guardrails_vi: Vec<String>,
}

/// Core macro parameters used to deterministically classify the 5-Phase Tactical Map.
#[derive(Debug, Clone, Copy)]
pub struct TacticalMacroInputs {
    pub gearbox: MarketSlotGearboxSnapshot,
    pub bbs20_pct: f64,
    pub bbs50_pct: f64,
    pub bbs200_pct: f64,
    pub bbs20_slope_5d: f64,
    pub dt1_inflow_pct: f64,
    pub sentiment: MarketSentimentState,
    pub index_breadth_divergence: bool,
    pub guard_change_red_alert: bool,
    pub post_distribution_bull_trap: bool,
}

/// Classifies the current Vietnam market regime into one of the 5 causal tactical phases
/// from `(MarketSlotGearboxSnapshot, &QmvMarketBreadthBbReport, &NineBallRotationReport)`.
#[must_use]
pub fn classify_market_tactical_phase(
    gearbox: MarketSlotGearboxSnapshot,
    breadth: &QmvMarketBreadthBbReport,
    nine_ball: &NineBallRotationReport,
) -> MarketTacticalPhaseSnapshotV1 {
    classify_market_tactical_phase_from_inputs(TacticalMacroInputs {
        gearbox,
        bbs20_pct: breadth.bbs20_pct,
        bbs50_pct: breadth.bbs50_pct,
        bbs200_pct: breadth.bbs200_pct,
        bbs20_slope_5d: breadth.bbs20_slope_5d,
        dt1_inflow_pct: nine_ball.dt1_inflow_pct,
        sentiment: breadth.sentiment,
        index_breadth_divergence: breadth.index_breadth_divergence,
        guard_change_red_alert: nine_ball.guard_change_red_alert || breadth.guard_change_red_alert,
        post_distribution_bull_trap: breadth.post_distribution_bull_trap,
    })
}

/// Pure macro-input classifier shared between full Top-Down Radar (`Screener` / `MCP` / `Co-Pilot`)
/// and `"Tờ Lệnh Sáng T+1"` (`AutonomousTraderSim` macro summaries).
#[must_use]
pub fn classify_market_tactical_phase_from_inputs(
    inp: TacticalMacroInputs,
) -> MarketTacticalPhaseSnapshotV1 {
    let gearbox = inp.gearbox;
    let pit_breadth = gearbox
        .pit_breadth_above_sma50_pct
        .unwrap_or(inp.bbs50_pct)
        .clamp(0.0, 100.0);
    let dt1_inflow = inp.dt1_inflow_pct.clamp(0.0, 100.0);
    let guard_alert = inp.guard_change_red_alert;
    let bull_trap = inp.post_distribution_bull_trap;
    let u7_div = inp.index_breadth_divergence;

    // Leaving washout / bottoming zone with decisive institutional DT1 inflow (>= 65%)
    let early_recovery_below_sma50 = !guard_alert
        && !bull_trap
        && !gearbox.vni_above_sma50
        && dt1_inflow >= 65.0
        && inp.bbs200_pct < 80.0;
    let early_recovery_above_sma50 = !guard_alert
        && !bull_trap
        && !u7_div
        && gearbox.vni_above_sma50
        && pit_breadth < 53.0
        && dt1_inflow >= 65.0
        && (inp.sentiment == MarketSentimentState::ExtremePanicWashout
            || inp.bbs50_pct < 48.0
            || inp.bbs20_slope_5d > 0.0);

    let (
        phase,
        recommended_max_slots,
        lock_weak_rs20_default,
        derivatives_s11_stance,
        priority_playbooks,
        tactical_guidance_vi,
        tactical_guardrails_vi,
    ) = if guard_alert || bull_trap || (!gearbox.vni_above_sma50 && !early_recovery_below_sma50) {
        let reason_tag = if guard_alert {
            "Báo động Đỏ 9 Bóng ĐỔI GÁC (DT3 gãy sau sóng nóng + DT1 suy yếu)"
        } else if bull_trap {
            "Bẫy Phân Phối Đỉnh (BBS200 neo cao ≥80% nhưng BBS20 & dòng tiền DT1 sụt gãy)"
        } else {
            "VNINDEX dưới SMA50 và chưa có xung lực tiền lớn DT1 ≥ 65%"
        };
        (
            MarketTacticalPhaseKind::Phase5DistributionDowntrend,
            0_u8,
            false,
            "SHORT_T0".to_owned(),
            vec!["DEFENSE_CASH_0_SLOT".to_owned(), "S11_VN30F1_SHORT".to_owned()],
            format!(
                "{reason_tag} → Khóa mở mua mới Cơ sở 0-Slot (100% phòng thủ), ưu tiên thoát chủ động & đánh S11 VN30F1! SHORT (T+0)."
            ),
            vec![
                "Khóa cứng mở mua mới cổ phiếu cơ sở (0-Slot), tuyệt đối không bắt đáy S2 trong thực chiến.".to_owned(),
                "Ưu tiên hạ tỷ trọng / siết SL Ratchet danh mục đang nắm và chuyển sang canh S11 VN30F1! SHORT (T+0).".to_owned(),
            ],
        )
    } else if early_recovery_below_sma50 || early_recovery_above_sma50 {
        let rec_slots = if gearbox.vni_above_sma50 {
            gearbox.max_slots.min(2)
        } else {
            0
        };
        let s11_stance = if gearbox.vni_above_sma50 {
            "SELECTIVE_T0"
        } else {
            "LONG_T0"
        };
        let guidance = if gearbox.vni_above_sma50 {
            format!(
                "Rời vùng hoảng loạn với DT1 Inflow {:.0}% (≥65%) và VNINDEX đã vượt SMA50 → Mở tối đa {} Slot ưu tiên M3 Flip-Zone Retest + QMV S8 trên trụ PIT DT1 (Ngân hàng, Chứng khoán, Thép).",
                dt1_inflow, rec_slots
            )
        } else {
            format!(
                "Xung lực hồi sớm DT1 Inflow {:.0}% (≥65%) khi VNINDEX còn dưới SMA50 → Giữ Cơ sở 0-Slot chờ xác nhận vượt SMA50; chỉ đánh nhịp S11 VN30F1! LONG (T+0).",
                dt1_inflow
            )
        };
        (
            MarketTacticalPhaseKind::Phase1EarlyRecovery,
            rec_slots,
            false,
            s11_stance.to_owned(),
            vec![
                "SUMI_V4_M3".to_owned(),
                "S8".to_owned(),
                "S11_VN30F1_LONG".to_owned(),
            ],
            guidance,
            vec![
                "Chỉ giải ngân trên rổ PIT DT1 dẫn sóng (Ngân hàng, Chứng khoán, Thép) khi VNINDEX nằm trên SMA50.".to_owned(),
                "Bắt buộc kiểm tra Causal R:R ≥ 1.2 trước tường cản kẹp hàng HVN 60d.".to_owned(),
            ],
        )
    } else if u7_div || pit_breadth < 53.0 {
        let rec_slots = gearbox.max_slots.min(2);
        let div_tag = if u7_div {
            "Cổng U7 Kéo Trụ Xanh Vỏ Đỏ Lòng kích hoạt"
        } else {
            "Độ rộng PIT ≥ SMA50 còn hẹp (< 53%)"
        };
        (
            MarketTacticalPhaseKind::Phase4NarrowPillarSideway,
            rec_slots,
            true,
            "SELECTIVE_T0".to_owned(),
            vec!["SUMI_V4_M3".to_owned(), "S8".to_owned()],
            format!(
                "{div_tag} (Độ rộng {:.0}%) → Giới hạn 0..{} Slot, mặc định khóa mã yếu RS20 < 0%, ưu tiên M3 Retest tiết cung thay vì đuổi Breakout M2.",
                pit_breadth, rec_slots
            ),
            vec![
                "Mặc định bật khóa chiến thuật loại bỏ mã tụt lại sau chỉ số (RS20 < 0%).".to_owned(),
                "Ưu tiên điểm mua M3 Flip-Zone Retest thay vì đuổi M2 trên các mã có tỷ lệ xịt Breakout T+3 ≥ 55%.".to_owned(),
                "Tuân thủ Time-Stop ≥ T+5 nếu hàng về không chạy và kiểm tra huy hiệu 🟢 QMV Gốc (Yumeko) trên trụ Ngân hàng.".to_owned(),
            ],
        )
    } else if gearbox.max_slots >= 6 {
        (
            MarketTacticalPhaseKind::Phase3BroadBull,
            6_u8,
            false,
            "SELECTIVE_T0".to_owned(),
            vec![
                "SUMI_V4_M2".to_owned(),
                "SUMI_V4_M3".to_owned(),
                "S8".to_owned(),
            ],
            format!(
                "Đại sóng đồng thuận (Độ rộng PIT ≥ SMA50 {:.0}% ≥ 62%, RV20 thấp) → Mở đủ 6 Slot (75% NAV), song kiếm M2 (Breakout ≥2/3 thân, RVOL ≥ 1.25 vào LVN) + M3 Retest.",
                pit_breadth
            ),
            vec![
                "Trần mở mới tối đa 1 mã có điểm ưu tiên dòng tiền (priority_score) số 1 mỗi ngày để tránh dàn trải cùng phiên.".to_owned(),
                "Chốt 50% bảo vệ lãi ở mốc 2/3 sóng và nuôi 50% Core Runner bám sát SMA50.".to_owned(),
            ],
        )
    } else {
        let rec_slots = gearbox.max_slots.min(4);
        (
            MarketTacticalPhaseKind::Phase2SelectiveExpansion,
            rec_slots,
            false,
            "SELECTIVE_T0".to_owned(),
            vec!["SUMI_V4_M3".to_owned(), "S8".to_owned()],
            format!(
                "Mở rộng chọn lọc ({} Slot · Độ rộng PIT ≥ SMA50 {:.0}%) → Ưu tiên 80% vốn cho M3 Flip-Zone Retest + QMV S8 trên PIT DT1/DT2 (+ mã thăng hạng U4) vượt cổng U6 PIT BCTC.",
                rec_slots, pit_breadth
            ),
            vec![
                "Tập trung 80% giải ngân vào điểm mua M3 Flip-Zone Retest tiết cung 2A-2 & QMV S8 trên PIT DT1/DT2 (+ U4).".to_owned(),
                "Bắt buộc vượt cổng chất lượng lợi nhuận U6 PIT BCTC và kiểm tra cảnh báo pháp y CĐTS / Dechow F.".to_owned(),
            ],
        )
    };

    MarketTacticalPhaseSnapshotV1 {
        phase,
        phase_code: phase.code().to_owned(),
        phase_number: phase.phase_number(),
        phase_label_vi: phase.label_vi().to_owned(),
        gearbox_max_slots: gearbox.max_slots,
        recommended_max_slots,
        slot_nav_pct: if gearbox.slot_nav_pct > 0.0 {
            gearbox.slot_nav_pct
        } else {
            SUMI_V4_SLOT_NAV_PCT
        },
        vni_above_sma50: gearbox.vni_above_sma50,
        pit_breadth_above_sma50_pct: pit_breadth,
        dt1_inflow_pct: dt1_inflow,
        index_breadth_divergence: u7_div,
        guard_change_red_alert: guard_alert,
        post_distribution_bull_trap: bull_trap,
        lock_weak_rs20_default,
        derivatives_s11_stance,
        priority_playbooks,
        tactical_guidance_vi,
        tactical_guardrails_vi,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_gearbox(
        max_slots: u8,
        vni_above_sma20: bool,
        vni_above_sma50: bool,
        pit_breadth: f64,
        rv20: f64,
    ) -> MarketSlotGearboxSnapshot {
        MarketSlotGearboxSnapshot {
            max_slots,
            slot_nav_pct: 12.5,
            max_equity_exposure_pct: f64::from(max_slots) * 12.5,
            vni_above_sma20,
            vni_above_sma50,
            vnindex_rv20_pct: Some(rv20),
            pit_breadth_above_sma50_pct: Some(pit_breadth),
            breadth_is_estimated: false,
        }
    }

    #[test]
    fn phase5_triggers_on_downtrend_without_dt1_thrust_or_guard_change_or_bull_trap() {
        let p_down = classify_market_tactical_phase_from_inputs(TacticalMacroInputs {
            gearbox: mk_gearbox(0, false, false, 28.0, 22.0),
            bbs20_pct: 22.0,
            bbs50_pct: 28.0,
            bbs200_pct: 40.0,
            bbs20_slope_5d: -4.0,
            dt1_inflow_pct: 35.0,
            sentiment: MarketSentimentState::BearishContraction,
            index_breadth_divergence: false,
            guard_change_red_alert: false,
            post_distribution_bull_trap: false,
        });
        assert_eq!(
            p_down.phase,
            MarketTacticalPhaseKind::Phase5DistributionDowntrend
        );
        assert_eq!(p_down.recommended_max_slots, 0);
        assert_eq!(p_down.derivatives_s11_stance, "SHORT_T0");

        let p_guard = classify_market_tactical_phase_from_inputs(TacticalMacroInputs {
            gearbox: mk_gearbox(4, true, true, 58.0, 14.0),
            bbs20_pct: 52.0,
            bbs50_pct: 58.0,
            bbs200_pct: 70.0,
            bbs20_slope_5d: -6.0,
            dt1_inflow_pct: 25.0,
            sentiment: MarketSentimentState::BearishContraction,
            index_breadth_divergence: false,
            guard_change_red_alert: true,
            post_distribution_bull_trap: false,
        });
        assert_eq!(
            p_guard.phase,
            MarketTacticalPhaseKind::Phase5DistributionDowntrend
        );
        assert_eq!(p_guard.recommended_max_slots, 0);
    }

    #[test]
    fn phase1_early_recovery_keeps_0_slot_below_sma50_and_opens_2_slots_above_sma50() {
        let below = classify_market_tactical_phase_from_inputs(TacticalMacroInputs {
            gearbox: mk_gearbox(0, true, false, 34.0, 18.0),
            bbs20_pct: 42.0,
            bbs50_pct: 34.0,
            bbs200_pct: 38.0,
            bbs20_slope_5d: 8.5,
            dt1_inflow_pct: 70.0,
            sentiment: MarketSentimentState::ExtremePanicWashout,
            index_breadth_divergence: false,
            guard_change_red_alert: false,
            post_distribution_bull_trap: false,
        });
        assert_eq!(below.phase, MarketTacticalPhaseKind::Phase1EarlyRecovery);
        assert_eq!(below.recommended_max_slots, 0);
        assert_eq!(below.derivatives_s11_stance, "LONG_T0");

        let above = classify_market_tactical_phase_from_inputs(TacticalMacroInputs {
            gearbox: mk_gearbox(2, true, true, 46.0, 15.0),
            bbs20_pct: 55.0,
            bbs50_pct: 46.0,
            bbs200_pct: 48.0,
            bbs20_slope_5d: 6.0,
            dt1_inflow_pct: 68.0,
            sentiment: MarketSentimentState::HealthyAccumulation,
            index_breadth_divergence: false,
            guard_change_red_alert: false,
            post_distribution_bull_trap: false,
        });
        assert_eq!(above.phase, MarketTacticalPhaseKind::Phase1EarlyRecovery);
        assert_eq!(above.recommended_max_slots, 2);
        assert!(!above.lock_weak_rs20_default);
    }

    #[test]
    fn phase4_narrow_pillar_sideway_enables_weak_rs20_lock_by_default() {
        let p4 = classify_market_tactical_phase_from_inputs(TacticalMacroInputs {
            gearbox: mk_gearbox(2, true, true, 50.0, 13.0),
            bbs20_pct: 45.0,
            bbs50_pct: 50.0,
            bbs200_pct: 56.0,
            bbs20_slope_5d: -1.0,
            dt1_inflow_pct: 68.0, // Even if mega-cap DT1 has inflow, U7 divergence forces Phase 4!
            sentiment: MarketSentimentState::HealthyAccumulation,
            index_breadth_divergence: true,
            guard_change_red_alert: false,
            post_distribution_bull_trap: false,
        });
        assert_eq!(p4.phase, MarketTacticalPhaseKind::Phase4NarrowPillarSideway);
        assert_eq!(p4.recommended_max_slots, 2);
        assert!(p4.lock_weak_rs20_default);
    }

    #[test]
    fn phase2_selective_expansion_and_phase3_broad_bull_match_4_and_6_slot_gears() {
        let p2 = classify_market_tactical_phase_from_inputs(TacticalMacroInputs {
            gearbox: mk_gearbox(4, true, true, 57.5, 13.5),
            bbs20_pct: 60.0,
            bbs50_pct: 57.5,
            bbs200_pct: 61.0,
            bbs20_slope_5d: 2.0,
            dt1_inflow_pct: 55.0,
            sentiment: MarketSentimentState::HealthyAccumulation,
            index_breadth_divergence: false,
            guard_change_red_alert: false,
            post_distribution_bull_trap: false,
        });
        assert_eq!(p2.phase, MarketTacticalPhaseKind::Phase2SelectiveExpansion);
        assert_eq!(p2.recommended_max_slots, 4);
        assert!(!p2.lock_weak_rs20_default);

        let p3 = classify_market_tactical_phase_from_inputs(TacticalMacroInputs {
            gearbox: mk_gearbox(6, true, true, 68.0, 11.2),
            bbs20_pct: 72.0,
            bbs50_pct: 68.0,
            bbs200_pct: 70.0,
            bbs20_slope_5d: 3.0,
            dt1_inflow_pct: 64.0,
            sentiment: MarketSentimentState::BroadExpansion,
            index_breadth_divergence: false,
            guard_change_red_alert: false,
            post_distribution_bull_trap: false,
        });
        assert_eq!(p3.phase, MarketTacticalPhaseKind::Phase3BroadBull);
        assert_eq!(p3.recommended_max_slots, 6);
        assert!(!p3.lock_weak_rs20_default);
    }

    #[test]
    fn boundary_transitions_at_53pct_pit_breadth_and_65pct_dt1_inflow_stay_deterministic() {
        // 1. Below SMA50: `dt1_inflow == 64.99%` -> Phase 5 (`0 Slot`, `SHORT_T0`);
        //    `dt1_inflow == 65.00%` -> Phase 1 (`0 Slot`, `LONG_T0`)!
        let p5_edge = classify_market_tactical_phase_from_inputs(TacticalMacroInputs {
            gearbox: mk_gearbox(0, true, false, 36.0, 17.0),
            bbs20_pct: 40.0,
            bbs50_pct: 36.0,
            bbs200_pct: 42.0,
            bbs20_slope_5d: 5.0,
            dt1_inflow_pct: 64.99,
            sentiment: MarketSentimentState::ExtremePanicWashout,
            index_breadth_divergence: false,
            guard_change_red_alert: false,
            post_distribution_bull_trap: false,
        });
        assert_eq!(
            p5_edge.phase,
            MarketTacticalPhaseKind::Phase5DistributionDowntrend
        );
        assert_eq!(p5_edge.derivatives_s11_stance, "SHORT_T0");

        let p1_edge = classify_market_tactical_phase_from_inputs(TacticalMacroInputs {
            dt1_inflow_pct: 65.0,
            ..TacticalMacroInputs {
                gearbox: mk_gearbox(0, true, false, 36.0, 17.0),
                bbs20_pct: 40.0,
                bbs50_pct: 36.0,
                bbs200_pct: 42.0,
                bbs20_slope_5d: 5.0,
                dt1_inflow_pct: 65.0,
                sentiment: MarketSentimentState::ExtremePanicWashout,
                index_breadth_divergence: false,
                guard_change_red_alert: false,
                post_distribution_bull_trap: false,
            }
        });
        assert_eq!(p1_edge.phase, MarketTacticalPhaseKind::Phase1EarlyRecovery);
        assert_eq!(p1_edge.recommended_max_slots, 0);
        assert_eq!(p1_edge.derivatives_s11_stance, "LONG_T0");

        // 2. Above SMA50 (`dt1_inflow == 55% < 65%`, `!u7_div`):
        //    `pit_breadth == 52.99%` -> Phase 4 (`lock_weak_rs20_default == true`);
        //    `pit_breadth == 53.00%` (`4 Slot` gear) -> Phase 2 (`lock_weak_rs20_default == false`)!
        let p4_edge = classify_market_tactical_phase_from_inputs(TacticalMacroInputs {
            gearbox: mk_gearbox(2, true, true, 52.99, 14.0),
            bbs20_pct: 54.0,
            bbs50_pct: 52.99,
            bbs200_pct: 58.0,
            bbs20_slope_5d: 1.0,
            dt1_inflow_pct: 55.0,
            sentiment: MarketSentimentState::HealthyAccumulation,
            index_breadth_divergence: false,
            guard_change_red_alert: false,
            post_distribution_bull_trap: false,
        });
        assert_eq!(
            p4_edge.phase,
            MarketTacticalPhaseKind::Phase4NarrowPillarSideway
        );
        assert!(p4_edge.lock_weak_rs20_default);

        let p2_edge = classify_market_tactical_phase_from_inputs(TacticalMacroInputs {
            gearbox: mk_gearbox(4, true, true, 53.0, 14.0),
            bbs20_pct: 55.0,
            bbs50_pct: 53.0,
            bbs200_pct: 58.0,
            bbs20_slope_5d: 1.0,
            dt1_inflow_pct: 55.0,
            sentiment: MarketSentimentState::HealthyAccumulation,
            index_breadth_divergence: false,
            guard_change_red_alert: false,
            post_distribution_bull_trap: false,
        });
        assert_eq!(
            p2_edge.phase,
            MarketTacticalPhaseKind::Phase2SelectiveExpansion
        );
        assert_eq!(p2_edge.recommended_max_slots, 4);
        assert!(!p2_edge.lock_weak_rs20_default);
    }
}
