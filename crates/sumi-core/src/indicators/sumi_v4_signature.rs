//! `Sumi v4.2` Dual-Purpose Signature Engine (`Zero-Config` KLineChart v10 + `Sumi Agent` MCP).
//!
//! Unifies QMV `HP4-4` Price-Action Buy Points (`Watch M1` ↔ QMV Signal 1/2, `Trigger M2 Breakout LVN` ↔ QMV Signal 4,
//! `Trigger M3 Flip-Zone Retest 2A-2` ↔ QMV Signal 3), `Sumi Native BB v4.1` (`1D splits + 1D unadjusted + VNINDEX`),
//! `Causal Rolling Volume Profile 60d` (`[t-60..t-1]`, `32` bins, `70%` CME VA), `Medio 2-Bar Confirmed Flip-Zone`,
//! and the 4-Gear `MarketSlotGearboxSnapshot` (`0 / 2 / 4 / 6 Slot × 12.5% NAV`) in a single `wasm32`-clean module.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::fox_dna::compute_causal_stock_dna_series;
use crate::indicators::moving_averages::compute_sma_slices;
use crate::indicators::native_bb_v4::{
    NATIVE_BB_V41_ALPHA_DEMAND, NativeBbV41Series, compute_sumi_native_bb_v41_with_benchmark,
};
use crate::indicators::oscillators::compute_atr;
use crate::indicators::pa_medio::{MedioStructureBarPoint, compute_pa_medio_structure};
use crate::indicators::patterns::CandleGeometry;
use crate::indicators::proxy_bb::QmvBbStatus;
use crate::indicators::qmv_cycle::{QmvCycleBarPoint, QmvCycleNode, compute_qmv_smart_money_cycle};
use crate::indicators::qmv_regime_div::{QmvRegimeDivBarPoint, compute_qmv_regime_ribbon_div};
use crate::indicators::qmv_vpa::{QmvVpaBarPoint, QmvVpaRegimeState, compute_qmv_merged_vpa};
use crate::indicators::qmv_zones::{QmvZoneBarPoint, clip_panic_wicks, compute_qmv_zone_3touch};
use crate::indicators::volume_profile::{
    CausalRollingVp60Point, compute_causal_rolling_vp60_at, compute_causal_rolling_vp60_series,
};
use crate::model::Candle;

/// Canonical `Sumi v4` supply dry-up prior `RVOL_SMA5` ceiling (`Gate 7` locked parameter).
pub const SUMI_V4_DRY_RVOL_MAX: f64 = 0.75;
/// Canonical `Sumi v4` `2/3`-body breakout `RVOL_SMA5` floor (`Gate 7` locked parameter).
pub const SUMI_V4_BO_RVOL_MIN: f64 = 1.25;
/// Canonical `Sumi v4` minimum causal Reward-to-Risk ratio to nearest overhead 60d `HVN > Close * 1.015`.
pub const SUMI_V4_MIN_CAUSAL_RR_TO_HVN: f64 = 1.20;
/// Canonical per-slot portfolio allocation (`12.5% NAV`).
pub const SUMI_V4_SLOT_NAV_PCT: f64 = 12.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SumiV4BbProvenance {
    QmvReal,
    SumiNativeBbV41,
    BlindNormalized,
}

impl SumiV4BbProvenance {
    #[inline]
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::QmvReal => "qmv_real",
            Self::SumiNativeBbV41 => "sumi_native_bb_v41",
            Self::BlindNormalized => "blind_normalized",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SumiV4PricePlane {
    SplitsVnd,
    UnadjustedVnd,
    #[serde(rename = "blind_100", alias = "blind100")]
    Blind100,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SumiV4BuySignalKind {
    None,
    /// Tham chiếu nền hỗ trợ hộp 20d (QMV HP4-4 Điểm mua 1 / Webapp Signal 1–2): chỉ quan sát / thăm dò <= 1/3 có DN01, KHÔNG nổ lệnh tự động Full-Slot.
    WatchM1Support,
    /// Điểm mua số 2 chuẩn hóa (QMV HP4-4 Điểm mua 2 / Webapp Signal 4): Breakout >= 2/3 thân + RVOL_SMA5 >= 1.25 mở vào VP60 LVN / Open Air.
    TriggerM2BreakoutLvn,
    /// Điểm mua số 3 chuẩn hóa (QMV HP4-4 Điểm mua 3 / Webapp Signal 3): Retest Medio 2-Bar Flip-Zone chạm 1..=2 trên kệ VP60 + Tiết cung 2A-2 + Cầu xanh.
    TriggerM3FlipRetest,
}

impl SumiV4BuySignalKind {
    #[inline]
    #[must_use]
    pub const fn qmv_webapp_signal_equiv(self) -> Option<u8> {
        match self {
            Self::None => None,
            Self::WatchM1Support => Some(2),
            Self::TriggerM2BreakoutLvn => Some(4),
            Self::TriggerM3FlipRetest => Some(3),
        }
    }

    #[inline]
    #[must_use]
    pub const fn is_actionable_entry(self) -> bool {
        matches!(self, Self::TriggerM2BreakoutLvn | Self::TriggerM3FlipRetest)
    }

    #[inline]
    #[must_use]
    pub const fn screener_code(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::WatchM1Support => "watch_m1_support",
            Self::TriggerM2BreakoutLvn => "m2_breakout_lvn",
            Self::TriggerM3FlipRetest => "m3_flip_retest",
        }
    }

    #[inline]
    #[must_use]
    pub const fn badge_vi(self) -> &'static str {
        match self {
            Self::None => "",
            Self::WatchM1Support => "Nền M1 (Quan sát)",
            Self::TriggerM2BreakoutLvn => "M2 · Vượt Cản LVN",
            Self::TriggerM3FlipRetest => "M3 · Retest Tiết Cung",
        }
    }

    #[inline]
    #[must_use]
    pub const fn label_with_qmv_equiv_vi(self) -> &'static str {
        match self {
            Self::None => "Chưa có điểm mua M2 / M3",
            Self::WatchM1Support => {
                "Vùng Nền Tham Chiếu M1 · Đáy Hộp 20d (Quan sát · Tương ứng QMV Signal 1–2)"
            }
            Self::TriggerM2BreakoutLvn => {
                "M2 · Vượt Cản LVN (Breakout ≥2/3 thân + RVOL≥1.25 · Tương ứng QMV Signal 4)"
            }
            Self::TriggerM3FlipRetest => {
                "M3 · Retest Tiết Cung (Medio Flip-Zone ≤2 chạm + 2A-2 · Tương ứng QMV Signal 3)"
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SumiV4ExitSignalKind {
    None,
    ChristmasTreeClimax,
    ExtendedStallingHighVol,
    ConsensusBearDivOutflow,
    VnindexBearDefense,
    BrokenSma50OrNode67,
}

impl SumiV4ExitSignalKind {
    #[inline]
    #[must_use]
    pub const fn badge_vi(self) -> &'static str {
        match self {
            Self::None => "",
            Self::ChristmasTreeClimax => "🎄 Climax",
            Self::ExtendedStallingHighVol => "⚠ Đạp Ga Kẹt",
            Self::ConsensusBearDivOutflow => "⚠ PK+Tiền Ra",
            Self::VnindexBearDefense => "⚠ VNI Gãy",
            Self::BrokenSma50OrNode67 => "✕ Gãy Nền",
        }
    }

    #[inline]
    #[must_use]
    pub const fn label_vi(self) -> &'static str {
        match self {
            Self::None => "Không có cảnh báo thoát",
            Self::ChristmasTreeClimax => "Cảnh báo Cây Thông Noel (Climax phân phối đỉnh)",
            Self::ExtendedStallingHighVol => {
                "Cảnh báo Kéo xa SMA50 ≥+20% bị chững nến đỏ Vol lớn (Stalling / Kill Green)"
            }
            Self::ConsensusBearDivOutflow => {
                "Phân kỳ Âm đồng thuận ≥2/3 (3 phiên) đi kèm Tiền rút (EM05 < 0)"
            }
            Self::VnindexBearDefense => "Phòng thủ thị trường chung: VNINDEX gãy SMA50 + nến đỏ",
            Self::BrokenSma50OrNode67 => "Gãy cấu trúc SMA50 hoặc rơi vào Hộp 6–7 (Tái phân phối)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SumiV4VetoReason {
    BoCungManipulated,
    VnindexBelowSma50,
    BelowSma50OrBearCycle,
    WeakFlowOrOutflow,
    RetailFomoMpicp82,
    ThirdTouchWeakened,
    ThreeDayExhaustionNearHvn,
    CausalRrBelow12,
}

impl SumiV4VetoReason {
    #[inline]
    #[must_use]
    pub const fn label_vi(self) -> &'static str {
        match self {
            Self::BoCungManipulated => "Khóa Bo cung / Quay tay khối lượng",
            Self::VnindexBelowSma50 => "Khóa thị trường chung: VNINDEX dưới SMA50",
            Self::BelowSma50OrBearCycle => "Khóa xu hướng: Giá dưới SMA50 hoặc Nút chu kỳ 4..8",
            Self::WeakFlowOrOutflow => "Khóa Bước 1: Dòng tiền yếu / Bão hòa hoặc EM03 < -0.05",
            Self::RetailFomoMpicp82 => "Khóa FOMO nhỏ lẻ: MPICP v4 ≥ 82",
            Self::ThirdTouchWeakened => "Cảnh báo Chạm ≥3 suy yếu (Quá tam ba bận)",
            Self::ThreeDayExhaustionNearHvn => "Khóa mua đuổi: Kéo nóng 3 phiên ≥2.0 ATR sát HVN",
            Self::CausalRrBelow12 => "Khóa R:R nhân quả < 1.2 trước tường cản HVN 60d",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketSlotGearboxSnapshot {
    pub max_slots: u8,
    pub slot_nav_pct: f64,
    pub max_equity_exposure_pct: f64,
    pub vni_above_sma20: bool,
    pub vni_above_sma50: bool,
    pub vnindex_rv20_pct: Option<f64>,
    pub pit_breadth_above_sma50_pct: Option<f64>,
    pub breadth_is_estimated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QmvRealDayOverride {
    pub tmc: Option<f64>,
    pub tma20: Option<f64>,
    pub tma50: Option<f64>,
    pub dspi: Option<f64>,
    pub mpicp_all: Option<f64>,
}

impl QmvRealDayOverride {
    /// Returns a co-scaled `(tmc, tma20, tma50)` triplet iff all three authentic QMV Money-Box
    /// curves are finite (preventing scale mixing between `qmv_real.tmc` and `NativeBbV41.tma20`).
    #[inline]
    #[must_use]
    pub fn co_scaled_triplet(self) -> Option<(f64, f64, f64)> {
        match (
            self.tmc.filter(|x| x.is_finite()),
            self.tma20.filter(|x| x.is_finite()),
            self.tma50.filter(|x| x.is_finite()),
        ) {
            (Some(v_tmc), Some(v_t20), Some(v_t50)) => Some((v_tmc, v_t20, v_t50)),
            _ => None,
        }
    }
}

#[inline]
#[must_use]
pub fn classify_co_scaled_qmv_bb_status(tmc: f64, tma20: f64, tma50: f64) -> QmvBbStatus {
    if tmc > tma20 && tma20 > tma50 {
        QmvBbStatus::TienKhoe
    } else if tmc >= tma20 && tma20 <= tma50 {
        QmvBbStatus::TienDuyTri
    } else if tmc <= tma20 && tma20 >= tma50 {
        QmvBbStatus::TienBaoHoa
    } else {
        QmvBbStatus::TienYeu
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SumiV4SignatureBarPoint {
    pub timestamp: i64,
    pub price_plane: SumiV4PricePlane,
    // Bước 1: Dòng tiền & Hộp số Thị trường
    pub bb_provenance: SumiV4BbProvenance,
    pub bb_status: QmvBbStatus,
    pub tmc: f64,
    pub tma20: f64,
    pub tma50: f64,
    pub em_03: f64,
    pub em_05: f64,
    pub dspi_v4: f64,
    pub mpicp_v4: f64,
    pub rs20_vs_vnindex_pct: f64,
    pub priority_score: f64,
    pub supply_dryup_bull: bool,
    pub stealth_accumulation: bool,
    pub retail_fomo_veto: bool,
    pub tier1_flow_pass: bool,
    pub tier1_overall_pass: bool,
    // Bước 2: Cấu trúc Giá – Khối lượng Khách quan (cùng mặt phẳng price_plane với chuỗi Candle đầu vào)
    pub sma50: Option<f64>,
    pub cycle_node: u8,
    pub flip_zone_price: Option<f64>,
    pub flip_zone_touches: u8,
    pub box20_support_low: Option<f64>,
    pub box55_resistance_high: Option<f64>,
    pub wave_two_thirds_stop: Option<f64>,
    pub vp60_valid: bool,
    pub vp60_val: Option<f64>,
    pub vp60_poc: Option<f64>,
    pub vp60_vah: Option<f64>,
    pub vp60_in_lvn_or_open_air: bool,
    pub vp60_next_hvn_above: Option<f64>,
    pub vp60_prior_touches_20d: u8,
    // Phán quyết Chuẩn hóa M1 / M2 / M3, Cảnh báo Thoát & Thước R:R Nhân quả
    pub buy_signal: SumiV4BuySignalKind,
    pub qmv_webapp_signal_equiv: Option<u8>,
    pub exit_signal: SumiV4ExitSignalKind,
    pub veto_reason: Option<SumiV4VetoReason>,
    pub recommended_entry: f64,
    pub recommended_stop_loss: Option<f64>,
    pub recommended_target_hvn: Option<f64>,
    pub causal_rr_to_hvn: Option<f64>,
}

#[inline]
#[must_use]
pub fn utc_civil_day_any_ts(ts: i64) -> i64 {
    let ts_sec = if ts.abs() > 100_000_000_000 {
        ts.div_euclid(1_000)
    } else {
        ts
    };
    ts_sec.div_euclid(86_400)
}

/// Evaluates the causal 4-Gear Market Slot Gearbox (`0 / 2 / 4 / 6 × 12.5% NAV`) from `HOSE:VNINDEX`
/// (`Close vs SMA20 & SMA50`, 20-session annualized `RV20`) and optional `PIT DT1+DT2 % >= SMA50`.
///
/// Marks `breadth_is_estimated = true` whenever `pit_breadth_above_sma50_pct.is_none()` and infers an
/// explicit trend-consistent breadth proxy from `VNINDEX` slope/extension so `6 Slot (75% NAV)` is not
/// silently trapped behind a hidden `55%` constant when PIT universe breadth is omitted.
#[must_use]
pub fn compute_causal_market_slot_gearbox(
    vnindex_candles: Option<&[Candle]>,
    pit_breadth_above_sma50_pct: Option<f64>,
) -> MarketSlotGearboxSnapshot {
    let clean_breadth = pit_breadth_above_sma50_pct.filter(|b| b.is_finite());
    let breadth_is_estimated = clean_breadth.is_none();

    let Some(vni) = vnindex_candles.filter(|cs| cs.len() >= 21) else {
        let eff_b = clean_breadth.unwrap_or(55.0);
        let max_slots: u8 = if eff_b < 44.0 {
            0
        } else if eff_b < 53.0 {
            2
        } else if eff_b < 62.0 {
            4
        } else {
            6
        };
        return MarketSlotGearboxSnapshot {
            max_slots,
            slot_nav_pct: SUMI_V4_SLOT_NAV_PCT,
            max_equity_exposure_pct: f64::from(max_slots) * SUMI_V4_SLOT_NAV_PCT,
            vni_above_sma20: max_slots > 0,
            vni_above_sma50: max_slots > 0,
            vnindex_rv20_pct: None,
            pit_breadth_above_sma50_pct: clean_breadth,
            breadth_is_estimated,
        };
    };

    let n = vni.len();
    let last_c = vni[n - 1].close;
    let sma20 = vni[n - 20..].iter().map(|c| c.close).sum::<f64>() / 20.0;
    let sma50_opt = (n >= 50).then(|| vni[n - 50..].iter().map(|c| c.close).sum::<f64>() / 50.0);
    let vni_above_sma20 = last_c >= sma20;
    let vni_above_sma50 = sma50_opt.is_none_or(|m50| last_c >= m50);

    let mut rets = [0.0_f64; 20];
    let mut valid_rets = 0usize;
    for (slot, k) in ((n - 20)..n).enumerate() {
        let p0 = vni[k - 1].close;
        let p1 = vni[k].close;
        if p0.is_finite() && p0 > 0.0 && p1.is_finite() && p1 > 0.0 {
            rets[slot] = (p1 / p0).ln();
            valid_rets += 1;
        }
    }
    let vnindex_rv20_pct = if valid_rets >= 15 {
        let mean = rets.iter().sum::<f64>() / 20.0;
        let var = rets
            .iter()
            .map(|r| {
                let d = *r - mean;
                d * d
            })
            .sum::<f64>()
            / 19.0;
        Some(var.max(0.0).sqrt() * 252.0_f64.sqrt() * 100.0)
    } else {
        None
    };

    let rv = vnindex_rv20_pct.unwrap_or(14.0);
    let eff_breadth = clean_breadth.unwrap_or_else(|| {
        if !vni_above_sma50 || !vni_above_sma20 {
            40.0
        } else if sma50_opt.is_some_and(|m50| sma20 > m50 && last_c >= m50 * 1.015) && rv <= 12.5 {
            64.0
        } else {
            56.0
        }
    });

    let max_slots: u8 = if !vni_above_sma50 || !vni_above_sma20 || rv > 20.5 || eff_breadth < 44.0 {
        0
    } else if rv > 16.5 || eff_breadth < 53.0 {
        2
    } else if rv > 12.5 || eff_breadth < 62.0 {
        4
    } else {
        6
    };

    MarketSlotGearboxSnapshot {
        max_slots,
        slot_nav_pct: SUMI_V4_SLOT_NAV_PCT,
        max_equity_exposure_pct: f64::from(max_slots) * SUMI_V4_SLOT_NAV_PCT,
        vni_above_sma20,
        vni_above_sma50,
        vnindex_rv20_pct,
        pit_breadth_above_sma50_pct: clean_breadth,
        breadth_is_estimated,
    }
}

/// Formats a concise Vietnamese diagnostic explanation for [`MarketSlotGearboxSnapshot`].
#[must_use]
pub fn format_market_slot_gearbox_reason_vi(snap: &MarketSlotGearboxSnapshot) -> String {
    let breadth_tag = match snap.pit_breadth_above_sma50_pct {
        Some(b) => format!("Độ rộng ≥SMA50 {b:.0}%"),
        None => "Độ rộng ước lượng từ VNINDEX".to_owned(),
    };
    if snap.vnindex_rv20_pct.is_none() && !snap.breadth_is_estimated {
        return format!(
            "Chế độ độc lập ({} Slot × {:.1}% NAV) · {}",
            snap.max_slots, snap.slot_nav_pct, breadth_tag
        );
    }
    let rv = snap.vnindex_rv20_pct.unwrap_or(14.0);
    match snap.max_slots {
        0 => {
            let mut lock_reasons = Vec::new();
            if !snap.vni_above_sma50 {
                lock_reasons.push("VNINDEX dưới SMA50".to_owned());
            } else if !snap.vni_above_sma20 {
                lock_reasons.push("VNINDEX dưới SMA20".to_owned());
            }
            if rv > 20.5 {
                lock_reasons.push(format!("RV20 cao ({rv:.1}% > 20.5%)"));
            }
            if let Some(b) = snap.pit_breadth_above_sma50_pct
                && b < 44.0
            {
                lock_reasons.push(format!("Độ rộng ≥SMA50 yếu ({b:.0}% < 44%)"));
            }
            if lock_reasons.is_empty() {
                lock_reasons.push("Chưa đồng thuận xu hướng thị trường".to_owned());
            }
            format!(
                "Khóa mở mới (0 Slot): {} · Ưu tiên giữ tiền mặt & quản trị vị thế sẵn có",
                lock_reasons.join(" · ")
            )
        }
        2 => format!(
            "Thận trọng chọn lọc (2 Slot = 25% NAV): VNINDEX trên SMA20–50 · RV20 {rv:.1}% · {breadth_tag}"
        ),
        4 => format!(
            "Thuận xu hướng chuẩn (4 Slot = 50% NAV): VNINDEX trên SMA20–50 · RV20 {rv:.1}% · {breadth_tag}"
        ),
        _ => format!(
            "Sóng khỏe toàn diện (6 Slot = 75% NAV): VNINDEX trên SMA20–50 · RV20 {rv:.1}% ≤ 12.5% · {breadth_tag}"
        ),
    }
}

fn build_causal_vni_sma50_day_map(vni_causal: Option<&[Candle]>) -> BTreeMap<i64, (bool, bool)> {
    let mut vni_map = BTreeMap::new();
    let Some(vni) = vni_causal.filter(|v| !v.is_empty()) else {
        return vni_map;
    };
    let vni_closes: Vec<f64> = vni.iter().map(|c| c.close).collect();
    let vni_sma50 = compute_sma_slices(&vni_closes, 50);
    for (idx, c) in vni.iter().enumerate() {
        let day = utc_civil_day_any_ts(c.timestamp);
        let above_m50 = vni_sma50[idx].is_none_or(|m50| c.close >= m50);
        let bear_bd = if let Some(m50) = vni_sma50[idx] {
            let prev_below =
                idx > 0 && vni_sma50[idx - 1].is_some_and(|m50_p| vni[idx - 1].close < m50_p);
            (c.close < m50 && prev_below) || (c.close < m50 * 0.985 && c.close < c.open)
        } else {
            false
        };
        vni_map.insert(day, (above_m50, bear_bd));
    }
    vni_map
}

fn compute_rvol_sma5_series(candles: &[Candle]) -> Vec<f64> {
    let n = candles.len();
    let mut rvol5 = vec![1.0_f64; n];
    for t in 4..n {
        let sum5: f64 = candles[t - 4..=t]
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
            let v = if candles[t].volume.is_finite() {
                candles[t].volume.max(0.0)
            } else {
                0.0
            };
            rvol5[t] = v / (sum5 / 5.0);
        }
    }
    rvol5
}

fn compute_clipped_low_series(candles: &[Candle], atr14: &[Option<f64>]) -> Vec<f64> {
    candles
        .iter()
        .enumerate()
        .map(|(t, bar)| {
            let atr = atr14
                .get(t)
                .copied()
                .flatten()
                .unwrap_or_else(|| (bar.high - bar.low).max(1.0e-6));
            clip_panic_wicks(bar, atr).0
        })
        .collect()
}

#[inline]
fn causal_box20_support_and_touches(
    candles: &[Candle],
    clipped_lows: &[f64],
    t: usize,
    atr: f64,
) -> (Option<f64>, u8) {
    if t < 20 {
        return (None, 0);
    }
    let w_start = t - 20;
    let mut box20_low = f64::INFINITY;
    for &clo in &clipped_lows[w_start..t] {
        if clo.is_finite() {
            box20_low = box20_low.min(clo);
        }
    }
    if !box20_low.is_finite() {
        return (None, 0);
    }
    let tol = (0.45 * atr).max(candles[t].close.abs() * 0.004);
    let mut touches = 0_u8;
    let mut last_touch_idx: Option<usize> = None;
    for (k, b) in candles.iter().enumerate().take(t + 1).skip(w_start) {
        if b.low <= box20_low + tol && last_touch_idx.is_none_or(|p| k >= p + 3) {
            touches = touches.saturating_add(1);
            last_touch_idx = Some(k);
        }
    }
    (Some(box20_low), touches)
}

#[allow(clippy::too_many_arguments)]
fn eval_signature_bar_at(
    candles: &[Candle],
    t: usize,
    price_plane: SumiV4PricePlane,
    sma50_arr: &[Option<f64>],
    atr14_arr: &[Option<f64>],
    rvol5_arr: &[f64],
    clipped_lows: &[f64],
    pa_medio: &[MedioStructureBarPoint],
    qmv_zones: &[QmvZoneBarPoint],
    qmv_vpa: &[QmvVpaBarPoint],
    qmv_cycle: &[QmvCycleBarPoint],
    qmv_regime_div: &[QmvRegimeDivBarPoint],
    native_bb: &NativeBbV41Series,
    is_bo_cung: bool,
    vp: CausalRollingVp60Point,
    vni_map: &BTreeMap<i64, (bool, bool)>,
    qmv_real_by_day: Option<&HashMap<i64, QmvRealDayOverride>>,
) -> SumiV4SignatureBarPoint {
    let c = &candles[t];
    let prev_close = if t > 0 { candles[t - 1].close } else { c.open };
    let day = utc_civil_day_any_ts(c.timestamp);

    let bb = native_bb.bars.get(t).copied().unwrap_or_default();
    let real_override = if price_plane == SumiV4PricePlane::Blind100 {
        None
    } else {
        qmv_real_by_day.and_then(|m| m.get(&day)).copied()
    };
    let co_scaled_real = real_override.and_then(QmvRealDayOverride::co_scaled_triplet);
    let bb_provenance = if price_plane == SumiV4PricePlane::Blind100 {
        SumiV4BbProvenance::BlindNormalized
    } else if co_scaled_real.is_some() {
        SumiV4BbProvenance::QmvReal
    } else {
        SumiV4BbProvenance::SumiNativeBbV41
    };

    let (tmc, tma20, tma50, eff_bb_status) = if let Some((r_tmc, r_t20, r_t50)) = co_scaled_real {
        (
            r_tmc,
            r_t20,
            r_t50,
            classify_co_scaled_qmv_bb_status(r_tmc, r_t20, r_t50),
        )
    } else {
        (bb.tmc, bb.tma20, bb.tma50, bb.bb_status)
    };
    let eff_dspi_v4 = if co_scaled_real.is_some()
        && let Some(d) = real_override.and_then(|r| r.dspi).filter(|x| x.is_finite())
    {
        if d.abs() > 1.5 { d / 100.0 } else { d }.clamp(-1.0, 1.0)
    } else {
        bb.dspi_v4
    };
    let eff_mpicp_v4 = if co_scaled_real.is_some()
        && let Some(m) = real_override
            .and_then(|r| r.mpicp_all)
            .filter(|x| x.is_finite())
    {
        m.clamp(0.0, 100.0)
    } else {
        bb.mpicp_v4
    };
    let eff_retail_fomo_veto = bb.retail_fomo_veto || eff_mpicp_v4 >= 82.0;

    let sma50 = sma50_arr.get(t).copied().flatten();
    let m50_ok = sma50.is_some_and(|m50| c.close >= m50 * 0.995);
    let cy = qmv_cycle.get(t).copied().unwrap_or_default();
    let cycle_ok = matches!(
        cy.node,
        QmvCycleNode::Node0Accumulation
            | QmvCycleNode::Node1BreakoutStageD
            | QmvCycleNode::Node2Reaccum
            | QmvCycleNode::Node3MarkupAcceleration
    );
    let (vni_above_sma50, vni_bear_breakdown) = if price_plane == SumiV4PricePlane::Blind100 {
        (true, false)
    } else {
        vni_map
            .get(&day)
            .copied()
            .or_else(|| vni_map.range(..=day).next_back().map(|(_, &st)| st))
            .unwrap_or((true, false))
    };

    let tier1_flow_pass = if co_scaled_real.is_some() {
        matches!(
            eff_bb_status,
            QmvBbStatus::TienKhoe | QmvBbStatus::TienDuyTri
        ) && bb.em_03 >= -0.05
            && !eff_retail_fomo_veto
    } else {
        bb.passes_tier1_flow_gate()
    };
    let tier1_overall_pass =
        !is_bo_cung && vni_above_sma50 && m50_ok && cycle_ok && tier1_flow_pass;

    let atr = atr14_arr
        .get(t)
        .copied()
        .flatten()
        .unwrap_or_else(|| (c.high - c.low).max(c.close.abs() * 0.015))
        .max(1.0e-9);
    let rvol5 = rvol5_arr.get(t).copied().unwrap_or(1.0);
    let rvol5_prev = if t > 0 {
        rvol5_arr.get(t - 1).copied().unwrap_or(1.0)
    } else {
        1.0
    };

    let mp = pa_medio.get(t);
    let zone = qmv_zones.get(t).copied().unwrap_or_default();
    let vpa = qmv_vpa.get(t).copied().unwrap_or_default();
    let prev_vpa = if t > 0 {
        qmv_vpa.get(t - 1).copied().unwrap_or_default()
    } else {
        vpa
    };

    let flip_zone_price = mp.and_then(|m| m.flip_zone_level);
    let flip_zone_touches = mp.map_or(0, |m| {
        if m.flip_zone_level.is_some() {
            m.keylevel_touches
        } else {
            0
        }
    });
    let (box20_support_low, box20_touches) =
        causal_box20_support_and_touches(candles, clipped_lows, t, atr);
    let box55_resistance_high = zone.resistance_zone_mid;
    let wave_two_thirds_stop = zone.parabolic_2_3_stop;

    let stop_anchor = flip_zone_price.or(zone.support_zone_mid).unwrap_or(c.low) - 0.5 * atr;
    let risk = (c.close - stop_anchor).max(0.8 * atr);
    let recommended_stop_loss = (c.close > 0.0).then_some((c.close - risk).max(0.0));
    let recommended_target_hvn = vp.next_hvn_above;
    let causal_rr_to_hvn = vp.next_hvn_above.map(|hvn| (hvn - c.close).max(0.0) / risk);

    // M3: Retest Medio 2-Bar Confirmed Flip-Zone (`1..=2` touches, dead `qmv_sup_touch` removed!)
    let medio_flip_touch = mp.is_some_and(|m| {
        (1..=2).contains(&m.keylevel_touches)
            && m.flip_zone_level
                .is_some_and(|fz| c.low <= fz + 0.40 * atr && c.close >= fz * 0.995)
    });
    let vp_shelf_support = !vp.valid
        || (vp.prior_vah_poc_touches_20d <= 2
            && c.close >= vp.val_price * 0.985
            && c.low <= vp.vah_price.max(vp.poc_price) + 0.70 * atr);
    let dry_supply = prev_vpa.vpa_state == QmvVpaRegimeState::TietCung2A2
        || vpa.vpa_state == QmvVpaRegimeState::TietCung2A2
        || bb.supply_dryup_bull
        || rvol5_prev <= SUMI_V4_DRY_RVOL_MAX;
    let geom = CandleGeometry::from_candle(c);
    let demand_return = vpa.vpa_state == QmvVpaRegimeState::HealthyAbsorption
        || vpa.spring
        || vpa.kill_red
        || (geom.close_location >= 0.65 && rvol5 >= 1.05);

    let m3_structure_ready = t >= 55
        && m50_ok
        && cycle_ok
        && medio_flip_touch
        && vp_shelf_support
        && dry_supply
        && demand_return
        && c.close > c.open
        && c.close > prev_close;

    // M2: Breakout >= 2/3 body (`RVOL_SMA5 >= 1.25`) opening into Rolling VP60 LVN / Open Air
    let raw_bo_2_3 = zone.breakout_body_2_3;
    let m2_structure_ready = t >= 55
        && m50_ok
        && cycle_ok
        && raw_bo_2_3
        && rvol5 >= SUMI_V4_BO_RVOL_MIN
        && vp.in_lvn_or_open_air
        && c.close > c.open;

    let mut veto_exhaustion_3day = false;
    if t >= 3 {
        let three_up = c.close > prev_close
            && prev_close > candles[t - 2].close
            && candles[t - 2].close > candles[t - 3].close;
        let run_span = c.high - candles[t - 3].close.min(candles[t - 2].low);
        let near_hvn = vp
            .next_hvn_above
            .is_some_and(|hvn| hvn <= c.close + 0.85 * atr);
        if three_up && run_span >= 2.0 * atr && near_hvn && !raw_bo_2_3 {
            veto_exhaustion_3day = true;
        }
    }
    let veto_causal_rr =
        t >= 55 && causal_rr_to_hvn.is_some_and(|rr| rr < SUMI_V4_MIN_CAUSAL_RR_TO_HVN);
    let veto_3day_or_rr = veto_exhaustion_3day || veto_causal_rr;

    let third_touch_weakened =
        flip_zone_touches >= 3 && flip_zone_price.is_some_and(|fz| c.low <= fz + 0.40 * atr);

    // M1 Watch Reference (`20d` horizontal box floor Touch #2..=#3 — never triggers Full-Slot auto-buy!)
    let watch_m1_ready = !is_bo_cung
        && t >= 20
        && !matches!(
            cy.node,
            QmvCycleNode::Node6Breakdown
                | QmvCycleNode::Node7Redistrib
                | QmvCycleNode::Node8MarkdownPanic
        )
        && (2..=3).contains(&box20_touches)
        && box20_support_low.is_some_and(|b20| {
            c.low <= b20 + 0.45 * atr && c.close >= b20 * 0.99 && c.close >= c.open
        });

    let buy_signal = if tier1_overall_pass && !veto_3day_or_rr && m2_structure_ready {
        SumiV4BuySignalKind::TriggerM2BreakoutLvn
    } else if tier1_overall_pass && !veto_3day_or_rr && m3_structure_ready {
        SumiV4BuySignalKind::TriggerM3FlipRetest
    } else if watch_m1_ready {
        SumiV4BuySignalKind::WatchM1Support
    } else {
        SumiV4BuySignalKind::None
    };

    let veto_reason = if buy_signal.is_actionable_entry() {
        None
    } else if is_bo_cung {
        Some(SumiV4VetoReason::BoCungManipulated)
    } else if !vni_above_sma50 {
        Some(SumiV4VetoReason::VnindexBelowSma50)
    } else if sma50.is_some() && (!m50_ok || !cycle_ok) {
        Some(SumiV4VetoReason::BelowSma50OrBearCycle)
    } else if eff_retail_fomo_veto {
        Some(SumiV4VetoReason::RetailFomoMpicp82)
    } else if !tier1_flow_pass {
        Some(SumiV4VetoReason::WeakFlowOrOutflow)
    } else if veto_exhaustion_3day {
        Some(SumiV4VetoReason::ThreeDayExhaustionNearHvn)
    } else if veto_causal_rr {
        Some(SumiV4VetoReason::CausalRrBelow12)
    } else if third_touch_weakened {
        Some(SumiV4VetoReason::ThirdTouchWeakened)
    } else {
        None
    };

    // Structural & Top-Warning Exit Evaluation (1:1 with `engine.rs:5948-5972`)
    let box67_breakdown = matches!(
        cy.node,
        QmvCycleNode::Node6Breakdown | QmvCycleNode::Node7Redistrib
    );
    let vni_bear_defense = vni_bear_breakdown && c.close < c.open;
    let xmas_climax = vpa.vpa_state == QmvVpaRegimeState::ChristmasTreeClimax;
    let extended_stalling = sma50.is_some_and(|m50| {
        c.close >= m50 * 1.20
            && (vpa.vpa_state == QmvVpaRegimeState::StallingHighVol || vpa.kill_green)
            && c.close < c.open
    });
    let recent_2of3_bear_div = (t.saturating_sub(2)..=t).any(|k| {
        qmv_regime_div
            .get(k)
            .is_some_and(|r| r.majority_2of3_regular_bear_div)
    });
    let consensus_div_outflow = recent_2of3_bear_div && bb.em_05 < 0.0;
    let m50_broken = sma50.is_some_and(|m50| {
        let m50_prev = if t > 0 {
            sma50_arr.get(t - 1).copied().flatten().unwrap_or(m50)
        } else {
            m50
        };
        (c.close < m50 && prev_close < m50_prev) || (c.close < m50 * 0.975 && c.close < c.open)
    });

    let exit_signal = if t < 55 {
        SumiV4ExitSignalKind::None
    } else if xmas_climax {
        SumiV4ExitSignalKind::ChristmasTreeClimax
    } else if extended_stalling {
        SumiV4ExitSignalKind::ExtendedStallingHighVol
    } else if consensus_div_outflow {
        SumiV4ExitSignalKind::ConsensusBearDivOutflow
    } else if vni_bear_defense {
        SumiV4ExitSignalKind::VnindexBearDefense
    } else if box67_breakdown || m50_broken {
        SumiV4ExitSignalKind::BrokenSma50OrNode67
    } else {
        SumiV4ExitSignalKind::None
    };

    SumiV4SignatureBarPoint {
        timestamp: c.timestamp,
        price_plane,
        bb_provenance,
        bb_status: eff_bb_status,
        tmc,
        tma20,
        tma50,
        em_03: bb.em_03,
        em_05: bb.em_05,
        dspi_v4: eff_dspi_v4,
        mpicp_v4: eff_mpicp_v4,
        rs20_vs_vnindex_pct: bb.rs20_vs_vnindex_pct,
        priority_score: bb.tie_breaker_priority_score.clamp(0.0, 100.0),
        supply_dryup_bull: bb.supply_dryup_bull,
        stealth_accumulation: bb.stealth_accumulation,
        retail_fomo_veto: eff_retail_fomo_veto,
        tier1_flow_pass,
        tier1_overall_pass,
        sma50,
        cycle_node: cy.node_number,
        flip_zone_price,
        flip_zone_touches,
        box20_support_low,
        box55_resistance_high,
        wave_two_thirds_stop,
        vp60_valid: vp.valid,
        vp60_val: vp.valid.then_some(vp.val_price),
        vp60_poc: vp.valid.then_some(vp.poc_price),
        vp60_vah: vp.valid.then_some(vp.vah_price),
        vp60_in_lvn_or_open_air: vp.in_lvn_or_open_air,
        vp60_next_hvn_above: vp.next_hvn_above,
        vp60_prior_touches_20d: vp.prior_vah_poc_touches_20d,
        buy_signal,
        qmv_webapp_signal_equiv: buy_signal.qmv_webapp_signal_equiv(),
        exit_signal,
        veto_reason,
        recommended_entry: c.close,
        recommended_stop_loss,
        recommended_target_hvn,
        causal_rr_to_hvn,
    }
}

/// Evaluates [`SumiV4SignatureBarPoint`] across `candles` reusing precomputed foundational indicator slices
/// (`30-Cut Bit-Exact` prefix-invariant: slices `raw_unadjusted_candles` & `vnindex_candles` strictly `<= last_day`).
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn compute_sumi_v4_signature_from_precomputed(
    symbol: Option<&str>,
    candles: &[Candle],
    raw_unadjusted_candles: Option<&[Candle]>,
    vnindex_candles: Option<&[Candle]>,
    price_plane: SumiV4PricePlane,
    pa_medio: &[MedioStructureBarPoint],
    qmv_zones: &[QmvZoneBarPoint],
    qmv_vpa: &[QmvVpaBarPoint],
    qmv_cycle: &[QmvCycleBarPoint],
    qmv_regime_div: &[QmvRegimeDivBarPoint],
    atr14: &[Option<f64>],
    qmv_real_by_day: Option<&HashMap<i64, QmvRealDayOverride>>,
) -> Vec<SumiV4SignatureBarPoint> {
    let n = candles.len();
    if n == 0 {
        return Vec::new();
    }

    let last_day = utc_civil_day_any_ts(candles[n - 1].timestamp);
    let (unadj_causal, vni_causal) = if price_plane == SumiV4PricePlane::Blind100 {
        (None, None)
    } else {
        let u = raw_unadjusted_candles.map(|s| {
            let end = s.partition_point(|c| utc_civil_day_any_ts(c.timestamp) <= last_day);
            &s[..end]
        });
        let v = vnindex_candles.map(|s| {
            let end = s.partition_point(|c| utc_civil_day_any_ts(c.timestamp) <= last_day);
            &s[..end]
        });
        (u, v)
    };

    let closes: Vec<f64> = candles.iter().map(|c| c.close).collect();
    let sma50 = compute_sma_slices(&closes, 50);
    let rvol5 = compute_rvol_sma5_series(candles);
    let clipped_lows = compute_clipped_low_series(candles, atr14);
    let rolling_vp60 = compute_causal_rolling_vp60_series(candles);
    let native_bb = compute_sumi_native_bb_v41_with_benchmark(
        candles,
        unadj_causal,
        vni_causal,
        NATIVE_BB_V41_ALPHA_DEMAND,
    );
    let stock_dna = compute_causal_stock_dna_series(
        if price_plane == SumiV4PricePlane::Blind100 {
            None
        } else {
            symbol
        },
        candles,
        vni_causal,
    );
    let vni_map = build_causal_vni_sma50_day_map(vni_causal);

    let mut out = Vec::with_capacity(n);
    for t in 0..n {
        let is_bo_cung = stock_dna.get(t).is_some_and(|d| d.is_bo_cung);
        let vp = rolling_vp60.get(t).copied().unwrap_or_default();
        out.push(eval_signature_bar_at(
            candles,
            t,
            price_plane,
            &sma50,
            atr14,
            &rvol5,
            &clipped_lows,
            pa_medio,
            qmv_zones,
            qmv_vpa,
            qmv_cycle,
            qmv_regime_div,
            &native_bb,
            is_bo_cung,
            vp,
            &vni_map,
            qmv_real_by_day,
        ));
    }
    out
}

/// Fast $O(N + 60)$ evaluator returning only the latest bar's [`SumiV4SignatureBarPoint`], bit-for-bit
/// identical to `compute_sumi_v4_signature_series(...).last()` while avoiding `N - 1` historical VP60 windows.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn compute_sumi_v4_signature_last_bar_from_precomputed(
    symbol: Option<&str>,
    candles: &[Candle],
    raw_unadjusted_candles: Option<&[Candle]>,
    vnindex_candles: Option<&[Candle]>,
    price_plane: SumiV4PricePlane,
    pa_medio: &[MedioStructureBarPoint],
    qmv_zones: &[QmvZoneBarPoint],
    qmv_vpa: &[QmvVpaBarPoint],
    qmv_cycle: &[QmvCycleBarPoint],
    qmv_regime_div: &[QmvRegimeDivBarPoint],
    atr14: &[Option<f64>],
    native_bb_override: Option<&NativeBbV41Series>,
    is_bo_cung_override: Option<bool>,
    qmv_real_by_day: Option<&HashMap<i64, QmvRealDayOverride>>,
) -> Option<SumiV4SignatureBarPoint> {
    let n = candles.len();
    if n == 0 {
        return None;
    }
    let last_idx = n - 1;
    let last_day = utc_civil_day_any_ts(candles[last_idx].timestamp);
    let (unadj_causal, vni_causal) = if price_plane == SumiV4PricePlane::Blind100 {
        (None, None)
    } else {
        let u = raw_unadjusted_candles.map(|s| {
            let end = s.partition_point(|c| utc_civil_day_any_ts(c.timestamp) <= last_day);
            &s[..end]
        });
        let v = vnindex_candles.map(|s| {
            let end = s.partition_point(|c| utc_civil_day_any_ts(c.timestamp) <= last_day);
            &s[..end]
        });
        (u, v)
    };

    let closes: Vec<f64> = candles.iter().map(|c| c.close).collect();
    let sma50 = compute_sma_slices(&closes, 50);
    let rvol5 = compute_rvol_sma5_series(candles);
    let clipped_lows = compute_clipped_low_series(candles, atr14);
    let vp_last = compute_causal_rolling_vp60_at(candles, last_idx);
    let owned_bb;
    let native_bb = if let Some(nb) = native_bb_override {
        nb
    } else {
        owned_bb = compute_sumi_native_bb_v41_with_benchmark(
            candles,
            unadj_causal,
            vni_causal,
            NATIVE_BB_V41_ALPHA_DEMAND,
        );
        &owned_bb
    };
    let is_bo_cung = is_bo_cung_override.unwrap_or_else(|| {
        compute_causal_stock_dna_series(
            if price_plane == SumiV4PricePlane::Blind100 {
                None
            } else {
                symbol
            },
            candles,
            vni_causal,
        )
        .get(last_idx)
        .is_some_and(|d| d.is_bo_cung)
    });
    let vni_map = build_causal_vni_sma50_day_map(vni_causal);

    Some(eval_signature_bar_at(
        candles,
        last_idx,
        price_plane,
        &sma50,
        atr14,
        &rvol5,
        &clipped_lows,
        pa_medio,
        qmv_zones,
        qmv_vpa,
        qmv_cycle,
        qmv_regime_div,
        native_bb,
        is_bo_cung,
        vp_last,
        &vni_map,
        qmv_real_by_day,
    ))
}

/// Evaluates the full causal [`SumiV4SignatureBarPoint`] series in $O(N)$ linear time (`30-Cut Bit-Exact` prefix-invariant).
#[must_use]
pub fn compute_sumi_v4_signature_series(
    symbol: Option<&str>,
    candles: &[Candle],
    raw_unadjusted_candles: Option<&[Candle]>,
    vnindex_candles: Option<&[Candle]>,
    price_plane: SumiV4PricePlane,
    venue_limit_pct: f64,
    qmv_real_by_day: Option<&HashMap<i64, QmvRealDayOverride>>,
) -> Vec<SumiV4SignatureBarPoint> {
    if candles.is_empty() {
        return Vec::new();
    }
    let eff_limit = if price_plane == SumiV4PricePlane::Blind100 || venue_limit_pct <= 0.0 {
        0.07
    } else {
        venue_limit_pct
    };
    let atr14 = compute_atr(candles, 14);
    let pa_medio = compute_pa_medio_structure(candles);
    let qmv_zones = compute_qmv_zone_3touch(candles);
    let qmv_vpa = compute_qmv_merged_vpa(candles, eff_limit);
    let qmv_cycle = compute_qmv_smart_money_cycle(candles);
    let qmv_regime_div = compute_qmv_regime_ribbon_div(candles);

    compute_sumi_v4_signature_from_precomputed(
        symbol,
        candles,
        raw_unadjusted_candles,
        vnindex_candles,
        price_plane,
        &pa_medio,
        &qmv_zones,
        &qmv_vpa,
        &qmv_cycle,
        &qmv_regime_div,
        &atr14,
        qmv_real_by_day,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_synthetic_vn_series(n: usize) -> (Vec<Candle>, Vec<Candle>, Vec<Candle>) {
        let mut adj = Vec::with_capacity(n);
        let mut unadj = Vec::with_capacity(n);
        let mut vni = Vec::with_capacity(n);
        let base_day = 18_500_i64;
        for i in 0..n {
            let ts = (base_day + i as i64) * 86_400;
            let v_close = 1_150.0 + (i as f64) * 1.4 + ((i as f64) * 0.19).sin() * 6.5;
            vni.push(Candle {
                timestamp: ts,
                date_label: format!("V{i:03}"),
                open: v_close - 2.0,
                high: v_close + 4.5,
                low: v_close - 4.0,
                close: v_close,
                volume: 650_000_000.0,
            });

            let wave = ((i as f64) * 0.27).sin() * 650.0;
            let close = if (40..65).contains(&i) {
                24_000.0 + ((i % 5) as f64 - 2.0) * 140.0
            } else if i == 65 {
                25_850.0
            } else if (66..=69).contains(&i) {
                24_700.0 + ((i - 66) as f64) * 90.0
            } else {
                21_000.0 + (i as f64) * 65.0 + wave
            };
            let open = if i == 65 || i == 69 {
                close - 750.0
            } else {
                close - ((i % 3) as f64 - 1.0) * 180.0
            };
            let high = open.max(close) + 240.0;
            let low = open.min(close) - 220.0;
            let vol = if i == 65 {
                3_600_000.0
            } else if i == 67 || i == 68 {
                420_000.0
            } else {
                1_350_000.0 + ((i % 7) as f64) * 180_000.0
            };
            adj.push(Candle {
                timestamp: ts,
                date_label: format!("S{i:03}"),
                open,
                high,
                low,
                close,
                volume: vol,
            });
            // Simulate a 2:1 split at bar 85 so raw unadjusted price scale differs before bar 85
            let split_mult = if i < 85 { 2.0 } else { 1.0 };
            unadj.push(Candle {
                timestamp: ts,
                date_label: format!("U{i:03}"),
                open: open * split_mult,
                high: high * split_mult,
                low: low * split_mult,
                close: close * split_mult,
                volume: vol / split_mult,
            });
        }
        (adj, unadj, vni)
    }

    #[test]
    fn test_sumi_v4_signature_30_cut_bit_exact_prefix_invariance_and_fast_last_bar_parity() {
        let n = 140_usize;
        let (adj, mut unadj, mut vni) = build_synthetic_vn_series(n);
        let full = compute_sumi_v4_signature_series(
            Some("HOSE:FPT"),
            &adj,
            Some(&unadj),
            Some(&vni),
            SumiV4PricePlane::SplitsVnd,
            0.07,
            None,
        );
        assert_eq!(full.len(), n);

        // Poison future unadjusted & VNINDEX tail bars and cut across 30 prefix checkpoints
        for cut in 0..30_usize {
            let k = 20 + (cut * (n - 21)) / 29;
            let mut poisoned_unadj = unadj.clone();
            let mut poisoned_vni = vni.clone();
            for b in &mut poisoned_unadj[(k + 1)..] {
                b.close = 0.05; // Attempt to flip series_quote_scale (< 500) via future bars!
                b.volume = 999_999_999.0;
            }
            for b in &mut poisoned_vni[(k + 1)..] {
                b.close = 10.0;
            }
            let prefix = compute_sumi_v4_signature_series(
                Some("HOSE:FPT"),
                &adj[..=k],
                Some(&poisoned_unadj),
                Some(&poisoned_vni),
                SumiV4PricePlane::SplitsVnd,
                0.07,
                None,
            );
            assert_eq!(prefix.len(), k + 1);
            assert_eq!(
                prefix[k], full[k],
                "30-Cut Bit-Exact Prefix Invariance failed at cut index k={k}"
            );

            // Fast last-bar evaluator must match `full[k]` bit-for-bit!
            let atr = compute_atr(&adj[..=k], 14);
            let mp = compute_pa_medio_structure(&adj[..=k]);
            let zn = compute_qmv_zone_3touch(&adj[..=k]);
            let vp = compute_qmv_merged_vpa(&adj[..=k], 0.07);
            let cy = compute_qmv_smart_money_cycle(&adj[..=k]);
            let rd = compute_qmv_regime_ribbon_div(&adj[..=k]);
            let fast_last = compute_sumi_v4_signature_last_bar_from_precomputed(
                Some("HOSE:FPT"),
                &adj[..=k],
                Some(&poisoned_unadj),
                Some(&poisoned_vni),
                SumiV4PricePlane::SplitsVnd,
                &mp,
                &zn,
                &vp,
                &cy,
                &rd,
                &atr,
                None,
                None,
                None,
            )
            .expect("fast last bar");
            assert_eq!(
                fast_last, full[k],
                "Fast last-bar evaluator diverged from full series at k={k}"
            );
        }

        // JSON Serialize + Deserialize round-trip check (zero `&'static str` lifetime issues)
        let json_str = serde_json::to_string(&full[70]).expect("serialize SumiV4SignatureBarPoint");
        let roundtrip: SumiV4SignatureBarPoint =
            serde_json::from_str(&json_str).expect("deserialize SumiV4SignatureBarPoint");
        assert_eq!(roundtrip, full[70]);

        // Blind100 mode must never leak VNINDEX RS20 or qmv_real provenance
        unadj.clear();
        vni.last_mut().unwrap().close = 50.0;
        let mut fake_real = HashMap::new();
        fake_real.insert(
            utc_civil_day_any_ts(adj[n - 1].timestamp),
            QmvRealDayOverride {
                tmc: Some(999.0),
                tma20: Some(888.0),
                tma50: Some(777.0),
                dspi: Some(55.0),
                mpicp_all: Some(40.0),
            },
        );
        let blind_series = compute_sumi_v4_signature_series(
            Some("HOSE:FPT"),
            &adj,
            None,
            Some(&vni),
            SumiV4PricePlane::Blind100,
            0.07,
            Some(&fake_real),
        );
        let last_blind = blind_series.last().unwrap();
        assert_eq!(
            last_blind.bb_provenance,
            SumiV4BbProvenance::BlindNormalized
        );
        assert_eq!(last_blind.rs20_vs_vnindex_pct, 0.0);
        assert!((last_blind.tmc - 999.0).abs() > 1.0);
    }

    #[test]
    fn test_buy_signal_qmv_webapp_mapping_and_four_gear_slot_gearbox() {
        assert_eq!(SumiV4BuySignalKind::None.qmv_webapp_signal_equiv(), None);
        assert_eq!(
            SumiV4BuySignalKind::WatchM1Support.qmv_webapp_signal_equiv(),
            Some(2)
        );
        assert_eq!(
            SumiV4BuySignalKind::TriggerM2BreakoutLvn.qmv_webapp_signal_equiv(),
            Some(4)
        );
        assert_eq!(
            SumiV4BuySignalKind::TriggerM3FlipRetest.qmv_webapp_signal_equiv(),
            Some(3)
        );
        assert!(!SumiV4BuySignalKind::WatchM1Support.is_actionable_entry());
        assert!(SumiV4BuySignalKind::TriggerM2BreakoutLvn.is_actionable_entry());
        assert!(SumiV4BuySignalKind::TriggerM3FlipRetest.is_actionable_entry());

        let base_ts = 1_710_000_000_i64;
        let vni_bull: Vec<Candle> = (0..60_i64)
            .map(|i| {
                let c = 1_200.0 + (i as f64) * 3.0;
                Candle {
                    timestamp: base_ts + i * 86_400,
                    date_label: String::new(),
                    open: c - 1.5,
                    high: c + 3.0,
                    low: c - 2.5,
                    close: c,
                    volume: 700_000_000.0,
                }
            })
            .collect();

        let g6 = compute_causal_market_slot_gearbox(Some(&vni_bull), Some(68.0));
        assert_eq!(g6.max_slots, 6);
        assert_eq!(g6.max_equity_exposure_pct, 75.0);
        assert!(!g6.breadth_is_estimated);

        let g4 = compute_causal_market_slot_gearbox(Some(&vni_bull), Some(58.0));
        assert_eq!(g4.max_slots, 4);
        assert_eq!(g4.max_equity_exposure_pct, 50.0);

        let g2 = compute_causal_market_slot_gearbox(Some(&vni_bull), Some(48.0));
        assert_eq!(g2.max_slots, 2);
        assert_eq!(g2.max_equity_exposure_pct, 25.0);

        let g0 = compute_causal_market_slot_gearbox(Some(&vni_bull), Some(39.0));
        assert_eq!(g0.max_slots, 0);
        assert_eq!(g0.max_equity_exposure_pct, 0.0);

        // Missing PIT breadth marks `breadth_is_estimated = true` and unlocks 6 slots on clean low-vol uptrend
        let g_est = compute_causal_market_slot_gearbox(Some(&vni_bull), None);
        assert!(g_est.breadth_is_estimated);
        assert_eq!(g_est.pit_breadth_above_sma50_pct, None);
        assert_eq!(g_est.max_slots, 6);
    }

    #[test]
    fn test_qmv_real_co_scaled_triplet_prevents_scale_mixing_and_syncs_bb_status() {
        let (adj, unadj, vni) = build_synthetic_vn_series(90);
        let base = compute_sumi_v4_signature_series(
            Some("HOSE:FPT"),
            &adj,
            Some(&unadj),
            Some(&vni),
            SumiV4PricePlane::SplitsVnd,
            0.07,
            None,
        );
        let last_day = utc_civil_day_any_ts(adj.last().unwrap().timestamp);

        // Partial override (tmc only, missing tma20/tma50) must preserve NativeBbV41 co-scaled curves
        let mut partial = HashMap::new();
        partial.insert(
            last_day,
            QmvRealDayOverride {
                tmc: Some(12.5),
                tma20: None,
                tma50: None,
                dspi: Some(25.0),
                mpicp_all: None,
            },
        );
        let with_partial = compute_sumi_v4_signature_series(
            Some("HOSE:FPT"),
            &adj,
            Some(&unadj),
            Some(&vni),
            SumiV4PricePlane::SplitsVnd,
            0.07,
            Some(&partial),
        );
        assert_eq!(
            with_partial.last().unwrap().bb_provenance,
            SumiV4BbProvenance::SumiNativeBbV41
        );
        assert_eq!(with_partial.last().unwrap().tmc, base.last().unwrap().tmc);
        assert_eq!(
            with_partial.last().unwrap().tma20,
            base.last().unwrap().tma20
        );

        // Complete co-scaled override updates provenance, curves, bb_status, and FOMO veto together
        let mut full_bear = HashMap::new();
        full_bear.insert(
            last_day,
            QmvRealDayOverride {
                tmc: Some(32.0),
                tma20: Some(48.0),
                tma50: Some(55.0),
                dspi: Some(-40.0),
                mpicp_all: Some(85.0),
            },
        );
        let with_full = compute_sumi_v4_signature_series(
            Some("HOSE:FPT"),
            &adj,
            Some(&unadj),
            Some(&vni),
            SumiV4PricePlane::SplitsVnd,
            0.07,
            Some(&full_bear),
        );
        let pt = with_full.last().unwrap();
        assert_eq!(pt.bb_provenance, SumiV4BbProvenance::QmvReal);
        assert_eq!(pt.bb_status, QmvBbStatus::TienYeu);
        assert_eq!(pt.tmc, 32.0);
        assert_eq!(pt.tma20, 48.0);
        assert_eq!(pt.tma50, 55.0);
        assert!(pt.retail_fomo_veto);
        assert!(!pt.tier1_flow_pass);
    }
}
