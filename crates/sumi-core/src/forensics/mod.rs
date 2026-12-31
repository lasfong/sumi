//! `2021–2026` Zero-Journaling Personal Trade Forensics Engine, Dual-Plane Corporate-Action
//! Mapper (`k(T) = Close_splits(T) / Close_unadjusted(T)`), 10 Behavioural Mistake Detectors
//! (`M01..M10`, strictly `PIT <= as_of`), `USER_MISTAKE_FINGERPRINT` & `< 10ms` `Pre-Trade Deja-Vu Guard`
//! (`Sumi v3.4.0` Wave 2).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::data::{civil_from_days, days_from_civil};
use crate::fox_dna::detect_bo_cung_volume_painting;
use crate::indicators::moving_averages::compute_sma_slices;
use crate::indicators::native_bb_v4::{NativeBbV41Series, compute_sumi_native_bb_v41};
use crate::indicators::oscillators::compute_atr;
use crate::indicators::pa_medio::{MedioTrendState, compute_pa_medio_structure};
use crate::indicators::pa_nukida::compute_pa_nukida_123bo;
use crate::indicators::proxy_bb::QmvBbStatus;
use crate::indicators::qmv_cycle::{QmvCycleBarPoint, QmvCycleNode, compute_qmv_smart_money_cycle};
use crate::indicators::volume_profile::compute_causal_rolling_vp60_at;
use crate::journal::{
    NukidaEntryTriggerKind, NukidaFactorAuditRecord, NukidaQuarantineStatsReport,
    compute_nukida_quarantined_journal_stats,
};
use crate::model::Candle;
use crate::trading::{ClosedTrade, FillReason, PositionSide};

// ============================================================================
// 10 Canonical Behavioural Mistake Codes (`M01..M10`)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PersonalMistakeCode {
    #[serde(rename = "M01_COUNTER_REGIME_BUY")]
    M01CounterRegimeBuy,
    #[serde(rename = "M02_FOMO_CHASE")]
    M02FomoChase,
    #[serde(rename = "M03_AVERAGING_DOWN_LOSER")]
    M03AveragingDownLoser,
    #[serde(rename = "M04_BAGHOLDING_NO_SL")]
    M04BagholdingNoSl,
    #[serde(rename = "M05_DISPOSITION_EARLY_EXIT")]
    M05DispositionEarlyExit,
    #[serde(rename = "M06_PREMATURE_FALLING_KNIFE")]
    M06PrematureFallingKnife,
    #[serde(rename = "M07_BULLTRAP_T25_BREAKOUT")]
    M07BulltrapT25Breakout,
    #[serde(rename = "M08_PENNY_BOCUNG_CORP_RISK")]
    M08PennyBoCungCorpRisk,
    #[serde(rename = "M09_OVERSIZED_SINGLE_BET")]
    M09OversizedSingleBet,
    #[serde(rename = "M10_OVERTRADING_CHURN")]
    M10OvertradingChurn,
}

impl PersonalMistakeCode {
    pub const ALL: [Self; 10] = [
        Self::M01CounterRegimeBuy,
        Self::M02FomoChase,
        Self::M03AveragingDownLoser,
        Self::M04BagholdingNoSl,
        Self::M05DispositionEarlyExit,
        Self::M06PrematureFallingKnife,
        Self::M07BulltrapT25Breakout,
        Self::M08PennyBoCungCorpRisk,
        Self::M09OversizedSingleBet,
        Self::M10OvertradingChurn,
    ];

    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::M01CounterRegimeBuy => "M01_COUNTER_REGIME_BUY",
            Self::M02FomoChase => "M02_FOMO_CHASE",
            Self::M03AveragingDownLoser => "M03_AVERAGING_DOWN_LOSER",
            Self::M04BagholdingNoSl => "M04_BAGHOLDING_NO_SL",
            Self::M05DispositionEarlyExit => "M05_DISPOSITION_EARLY_EXIT",
            Self::M06PrematureFallingKnife => "M06_PREMATURE_FALLING_KNIFE",
            Self::M07BulltrapT25Breakout => "M07_BULLTRAP_T25_BREAKOUT",
            Self::M08PennyBoCungCorpRisk => "M08_PENNY_BOCUNG_CORP_RISK",
            Self::M09OversizedSingleBet => "M09_OVERSIZED_SINGLE_BET",
            Self::M10OvertradingChurn => "M10_OVERTRADING_CHURN",
        }
    }

    #[must_use]
    pub const fn short_code(self) -> &'static str {
        match self {
            Self::M01CounterRegimeBuy => "M01",
            Self::M02FomoChase => "M02",
            Self::M03AveragingDownLoser => "M03",
            Self::M04BagholdingNoSl => "M04",
            Self::M05DispositionEarlyExit => "M05",
            Self::M06PrematureFallingKnife => "M06",
            Self::M07BulltrapT25Breakout => "M07",
            Self::M08PennyBoCungCorpRisk => "M08",
            Self::M09OversizedSingleBet => "M09",
            Self::M10OvertradingChurn => "M10",
        }
    }

    #[must_use]
    pub const fn title_vi(self) -> &'static str {
        match self {
            Self::M01CounterRegimeBuy => "Mua Ngược Bão Vĩ Mô (Hộp Số 0 Slot · 9 Bóng 0/3)",
            Self::M02FomoChase => "Đua Lệnh FOMO · Kéo Giãn Dưới Cản VP60 HVN",
            Self::M03AveragingDownLoser => {
                "Cưa Chân Bàn & Cắt Hoa Tưới Cỏ Dại (Bình Quân Giá Xuống)"
            }
            Self::M04BagholdingNoSl => "Gồng Lỗ Quá SL -6% / Time-Stop T+5 / Đi Tàu Lượn >= +12%",
            Self::M05DispositionEarlyExit => "Chốt Non Cảm Tính (Bán Sớm Mất Siêu Sóng >= +20%)",
            Self::M06PrematureFallingKnife => "Bắt Dao Rơi Sớm (Nút 6–7–8 / Thủng Đáy VP60 VAL)",
            Self::M07BulltrapT25Breakout => {
                "Dính Bẫy Nổ Xịt T+2.5 (Breakout Râu Trên Dài Dưới Cản)"
            }
            Self::M08PennyBoCungCorpRisk => "Đánh Hàng Trà Đá < 10k / Bo Cung / Rủi Ro Pháp Y BCTC",
            Self::M09OversizedSingleBet => "Đi Vốn Quá Tay (Vượt 1 Slot 12.5% / Trần Cứng 20% NAV)",
            Self::M10OvertradingChurn => {
                "Quay Vòng Quá Dày / Giao Dịch Trả Thù (Lệnh 11+/Tháng · < 48h)"
            }
        }
    }

    #[must_use]
    pub const fn coaching_remedy_vi(self) -> &'static str {
        match self {
            Self::M01CounterRegimeBuy => {
                "Kiểm tra Đồng hồ Hộp số Vốn (0/2/4/6 Slot) & 9 Quả Bóng lúc 08:40; khi báo 0 Slot hoặc Đổi gác, khóa tay giữ tiền mặt."
            }
            Self::M02FomoChase => {
                "Bật Lớp phủ Rolling VP60: không mua khi sát cản HVN (Causal R:R < 1.2) hoặc MPICP >= 82; đặt lệnh chờ LO tại kệ Flip-Zone / POC."
            }
            Self::M03AveragingDownLoser => {
                "Chỉ bồi Lô 2/3 khi Lô 1 đang xanh >= +2.5% và hàng T+2 đã về; cấm bình quân giá xuống và cấm lấy tiền bán mã khỏe nhồi mã lỗ."
            }
            Self::M04BagholdingNoSl => {
                "Cắt cơ học tại SL -6.0% sau T+2.5, thoát Time-Stop T+5 nếu chưa chạm +4% mà đỏ dưới giá vốn, và khóa BE +0.6% ngay khi lãi >= +12%."
            }
            Self::M05DispositionEarlyExit => {
                "Tại +12% dời chặn lên Hòa vốn BE +0.6%; chạm +24% chốt cứng 50% khóa lãi bỏ túi, giữ 50% Core trượt bám SMA50 ăn trọn đại sóng."
            }
            Self::M06PrematureFallingKnife => {
                "Chỉ giải ngân ở Nút 0..3 trên SMA50 khi có CHoCH / M2-M3 xác nhận (cấm bắt đáy S2 thực chiến và cấm nhân bản lệnh thắng ăn may ở Nút 7)."
            }
            Self::M07BulltrapT25Breakout => {
                "Tránh mua cây nổ Vol sát ngay kháng cự lớn hoặc có râu trên dài > 1/3 thân nến; ưu tiên mua Lần chạm thứ 2 tại nền Tiết cung 2A-2."
            }
            Self::M08PennyBoCungCorpRisk => {
                "Chỉ tập trung rổ dẫn dắt DT1/DT2 thị giá >= 10,000đ đạt an toàn Pháp y BCTC 59 cột (Beneish M-Score <= -1.78)."
            }
            Self::M09OversizedSingleBet => {
                "Giới hạn 1 Full Slot chuẩn ở mức 12.5% và trần cứng tuyệt đối ở mức 20.0% tổng tài sản ròng, chuẩn lô chẵn 100 CP."
            }
            Self::M10OvertradingChurn => {
                "Bật Chế Độ Tĩnh Tâm 09:00–14:45; giới hạn <= 10 lệnh/tháng và nghỉ tối thiểu 48h sau khi cắt lỗ hoặc vừa đóng một chiến dịch."
            }
        }
    }

    /// True if this mistake represents an entry/holding rule violation that quarantines the trade
    /// under Nukida's `"Vào sai quy tắc"` separation law (`M05` is an exit optimization leak on an
    /// otherwise valid trend trade, whereas `M01..M04` and `M06..M10` are discipline violations).
    #[must_use]
    pub const fn is_nukida_entry_or_risk_quarantine(self) -> bool {
        !matches!(self, Self::M05DispositionEarlyExit)
    }
}

// ============================================================================
// Pure-Rust Forensics Inputs & Outputs
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForensicInstrumentKind {
    Equity,
    Etf,
    CoveredWarrant,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForensicOpeningPositionInput {
    pub symbol: String,
    pub canonical_ticker: String,
    pub quantity: f64,
    pub basis_vnd: Option<f64>,
    pub opening_date: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForensicTransactionInput {
    pub tx_uid: String,
    pub trade_date: String,
    pub symbol: String,
    pub canonical_ticker: String,
    pub instrument_kind: ForensicInstrumentKind,
    /// `"BUY"` | `"SELL"` | `"TRANSFER_IN"` | `"TRANSFER_OUT"`
    pub order_side: String,
    pub quantity: f64,
    pub price_vnd: f64,
    pub gross_amount_vnd: f64,
    pub fee_vnd: f64,
    pub tax_pit_vnd: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForensicDividendInput {
    pub symbol: String,
    pub ex_or_pay_date: String,
    pub stock_shares: i64,
    pub cash_vnd: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForensicSymbolContributionInput {
    pub symbol: String,
    pub realized_pnl_vnd: Option<f64>,
    pub cash_dividends_vnd: Option<f64>,
    pub broker_costs_vnd: Option<f64>,
    #[serde(default)]
    pub period_start: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForensicSymbolMarketSeries {
    pub symbol: String,
    pub canonical_ticker: String,
    /// `"HOSE"` | `"HNX"` | `"UPCOM"`
    pub exchange: String,
    pub splits_candles: Vec<Candle>,
    pub unadjusted_candles: Vec<Candle>,
    pub corporate_safe: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForensicMacroDayState {
    pub exposure_ceiling_code: String,
    pub guard_change_alert: bool,
    pub vnindex_downtrend: bool,
    #[serde(default)]
    pub slot_gearbox_max: Option<u8>,
    #[serde(default)]
    pub tactical_phase_num: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForensicAnnualNavSpan {
    pub nav_open_vnd: Option<f64>,
    pub nav_end_vnd: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForensicAdvisorPolicy {
    pub reference_nav_vnd: f64,
    pub max_symbol_allocation_pct: f64,
    pub min_cash_buffer_pct: f64,
    pub staged_order_fraction: f64,
    pub averaging_down_policy: String,
    #[serde(default)]
    pub current_holding_quantities: BTreeMap<String, f64>,
    #[serde(default)]
    pub current_holding_prices_vnd: BTreeMap<String, f64>,
    #[serde(default)]
    pub opening_date: Option<String>,
    #[serde(default)]
    pub annual_nav_by_year: BTreeMap<i32, f64>,
    #[serde(default)]
    pub annual_nav_spans_by_year: BTreeMap<i32, ForensicAnnualNavSpan>,
    #[serde(default)]
    pub workspace_as_of: Option<String>,
}

impl Default for ForensicAdvisorPolicy {
    fn default() -> Self {
        Self {
            reference_nav_vnd: 500_000_000.0,
            max_symbol_allocation_pct: 20.0,
            min_cash_buffer_pct: 10.0,
            staged_order_fraction: 1.0 / 3.0,
            averaging_down_policy: "disabled".to_owned(),
            current_holding_quantities: BTreeMap::new(),
            current_holding_prices_vnd: BTreeMap::new(),
            opening_date: None,
            annual_nav_by_year: BTreeMap::new(),
            annual_nav_spans_by_year: BTreeMap::new(),
            workspace_as_of: None,
        }
    }
}

impl ForensicAdvisorPolicy {
    /// Linearly interpolates `NAV(date_ymd)` between `nav_open_vnd` (`Jan 1`) and `nav_end_vnd`
    /// (`Dec 31`, or `workspace_as_of` when inside the active year) so large intra-year capital
    /// deposits/withdrawals (e.g. `-1.27B VND` withdrawal in 2026) reflect the true capital base.
    #[must_use]
    pub fn interpolate_nav_at_ymd(&self, date_ymd: &str) -> f64 {
        let fallback = self.reference_nav_vnd.max(100_000_000.0);
        let Some((yr, _, _, d_cur)) = parse_iso_ymd_days(date_ymd) else {
            return fallback;
        };
        if let Some(span) = self.annual_nav_spans_by_year.get(&yr) {
            let open_opt = span.nav_open_vnd.filter(|v| v.is_finite() && *v > 0.0);
            let end_opt = span.nav_end_vnd.filter(|v| v.is_finite() && *v > 0.0);
            match (open_opt, end_opt) {
                (Some(open), Some(end)) => {
                    let d_jan1 = days_from_civil(yr, 1, 1);
                    let d_end = self
                        .workspace_as_of
                        .as_deref()
                        .and_then(parse_iso_ymd_days)
                        .filter(|(wy, _, _, wd)| *wy == yr && *wd > d_jan1)
                        .map_or_else(|| days_from_civil(yr, 12, 31), |(_, _, _, wd)| wd);
                    let frac =
                        ((d_cur - d_jan1) as f64 / (d_end - d_jan1).max(1) as f64).clamp(0.0, 1.0);
                    return (open + (end - open) * frac).max(100_000_000.0);
                }
                (Some(open), None) => return open.max(100_000_000.0),
                (None, Some(end)) => return end.max(100_000_000.0),
                (None, None) => {}
            }
        }
        if let Some((_, prev_span)) = self.annual_nav_spans_by_year.range(..yr).next_back()
            && let Some(prev_v) = prev_span
                .nav_end_vnd
                .or(prev_span.nav_open_vnd)
                .filter(|v| v.is_finite() && *v > 0.0)
        {
            return prev_v.max(100_000_000.0);
        }
        self.annual_nav_by_year
            .get(&yr)
            .copied()
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(fallback)
            .max(100_000_000.0)
    }
}

/// Dual-plane price projection at trade date $T$:
/// $$k(T) = \frac{\text{Close}_{\text{splits}}(T)}{\text{Close}_{\text{unadjusted}}(T)}, \quad \text{Price}_{\text{splits}}(T) = \text{Price}_{\text{vnd}}(T) \times k(T)$$
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DualPlanePricePoint {
    pub trade_date: String,
    pub bar_index_splits: Option<usize>,
    pub bar_timestamp_sec: Option<i64>,
    pub close_splits: Option<f64>,
    pub close_unadjusted: Option<f64>,
    pub split_factor_k: f64,
    pub price_vnd: f64,
    pub price_splits: f64,
    pub sma20_splits: Option<f64>,
    pub sma50_splits: Option<f64>,
    pub dist_to_sma20_pct: Option<f64>,
    pub medio_keylevel_splits: Option<f64>,
    pub dist_to_keylevel_pct: Option<f64>,
    pub nukida_touch_line_splits: Option<f64>,
    pub ceiling_price_vnd: Option<f64>,
    pub dist_to_ceiling_pct: Option<f64>,
    pub in_no_mans_land: bool,
    pub medio_trend: MedioTrendState,
    pub causal_rr_est: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RealCampaignLegDto {
    pub tx_uid: String,
    pub trade_date: String,
    pub timestamp_ms: i64,
    pub order_side: String,
    pub quantity: f64,
    pub price_vnd: f64,
    pub price_splits: f64,
    pub split_factor_k: f64,
    pub gross_amount_vnd: f64,
    pub fee_vnd: f64,
    pub tax_pit_vnd: f64,
    pub dist_to_sma20_pct: Option<f64>,
    pub medio_keylevel_splits: Option<f64>,
    pub mistake_codes: Vec<PersonalMistakeCode>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RealTradeCampaign {
    pub campaign_id: String,
    pub symbol: String,
    pub canonical_ticker: String,
    pub instrument_kind: ForensicInstrumentKind,
    /// `"closed"` | `"open"`
    pub status: String,
    pub seeded_from_opening: bool,
    pub entry_date: String,
    pub exit_date: Option<String>,
    pub entry_timestamp_ms: i64,
    pub exit_timestamp_ms: Option<i64>,
    pub holding_bars: usize,
    pub total_buy_qty_nominal: f64,
    pub total_sell_qty_nominal: f64,
    pub remaining_qty_splits_equiv: f64,
    pub avg_entry_price_vnd: f64,
    pub avg_entry_price_splits: f64,
    pub avg_exit_price_vnd: Option<f64>,
    pub avg_exit_price_splits: Option<f64>,
    pub total_buy_cost_vnd: f64,
    pub total_sell_proceeds_vnd: f64,
    pub cash_dividends_vnd: f64,
    pub total_fee_tax_vnd: f64,
    pub realized_net_pnl_vnd: f64,
    pub realized_return_pct: f64,
    pub mae_pct: f64,
    pub mfe_pct: f64,
    pub mfe_r: f64,
    pub realized_r: f64,
    pub post_exit_20d_mfe_pct: Option<f64>,
    pub post_exit_40d_mfe_pct: Option<f64>,
    /// Exact `YYYY-MM-DD` date (`<= as_of`) when post-exit `+20%` rally resolved (`PIT` gate for `M05`).
    pub post_exit_resolved_date: Option<String>,
    pub entry_medio_keylevel_splits: Option<f64>,
    pub entry_nukida_touch_splits: Option<f64>,
    pub entry_sma20_splits: Option<f64>,
    pub entry_sma50_splits: Option<f64>,
    pub mistake_codes: Vec<PersonalMistakeCode>,
    pub is_quarantined_rule_violation: bool,
    pub summary_note_vi: String,
    pub legs: Vec<RealCampaignLegDto>,
    #[serde(default)]
    pub realized_partial_pnl_vnd: f64,
    #[serde(default)]
    pub open_unrealized_pnl_vnd: f64,
    #[serde(default)]
    pub remaining_qty_nominal: f64,
    #[serde(default)]
    pub remaining_wac_vnd: f64,
    #[serde(default)]
    pub peak_unrealized_pnl_vnd: f64,
    #[serde(default)]
    pub is_round_trip_giveback: bool,
    #[serde(default)]
    pub is_time_stop_t5_violation: bool,
    #[serde(default)]
    pub is_cut_flowers_water_weeds: bool,
    #[serde(default)]
    pub is_lucky_quarantine_win: bool,
    #[serde(default)]
    pub is_administrative_seeded: bool,
}

impl Default for RealTradeCampaign {
    fn default() -> Self {
        Self {
            campaign_id: String::new(),
            symbol: String::new(),
            canonical_ticker: String::new(),
            instrument_kind: ForensicInstrumentKind::Equity,
            status: "closed".to_owned(),
            seeded_from_opening: false,
            entry_date: String::new(),
            exit_date: None,
            entry_timestamp_ms: 0,
            exit_timestamp_ms: None,
            holding_bars: 0,
            total_buy_qty_nominal: 0.0,
            total_sell_qty_nominal: 0.0,
            remaining_qty_splits_equiv: 0.0,
            avg_entry_price_vnd: 0.0,
            avg_entry_price_splits: 0.0,
            avg_exit_price_vnd: None,
            avg_exit_price_splits: None,
            total_buy_cost_vnd: 0.0,
            total_sell_proceeds_vnd: 0.0,
            cash_dividends_vnd: 0.0,
            total_fee_tax_vnd: 0.0,
            realized_net_pnl_vnd: 0.0,
            realized_return_pct: 0.0,
            mae_pct: 0.0,
            mfe_pct: 0.0,
            mfe_r: 0.0,
            realized_r: 0.0,
            post_exit_20d_mfe_pct: None,
            post_exit_40d_mfe_pct: None,
            post_exit_resolved_date: None,
            entry_medio_keylevel_splits: None,
            entry_nukida_touch_splits: None,
            entry_sma20_splits: None,
            entry_sma50_splits: None,
            mistake_codes: Vec::new(),
            is_quarantined_rule_violation: false,
            summary_note_vi: String::new(),
            legs: Vec::new(),
            realized_partial_pnl_vnd: 0.0,
            open_unrealized_pnl_vnd: 0.0,
            remaining_qty_nominal: 0.0,
            remaining_wac_vnd: 0.0,
            peak_unrealized_pnl_vnd: 0.0,
            is_round_trip_giveback: false,
            is_time_stop_t5_violation: false,
            is_cut_flowers_water_weeds: false,
            is_lucky_quarantine_win: false,
            is_administrative_seeded: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MistakeSummaryBucketDto {
    pub mistake_code: PersonalMistakeCode,
    pub short_code: String,
    pub title_vi: String,
    pub campaign_count: usize,
    pub losing_count: usize,
    pub loss_rate_pct: f64,
    /// Direct realized VND losses on campaigns with this mistake (or missed upside VND for `M05`).
    pub financial_damage_vnd: f64,
    pub most_recent_symbol: Option<String>,
    pub most_recent_date: Option<String>,
    pub coaching_remedy_vi: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnnualDisciplineBreakdownDto {
    pub year: i32,
    pub campaign_count: usize,
    pub compliant_campaign_count: usize,
    pub quarantined_campaign_count: usize,
    pub compliance_rate_pct: f64,
    pub realized_net_pnl_vnd: f64,
    pub valid_method_pnl_vnd: f64,
    pub discipline_leak_cost_vnd: f64,
    pub fee_and_tax_drag_vnd: f64,
    pub top_mistake_code: Option<PersonalMistakeCode>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserMistakeFingerprintDto {
    pub as_of: String,
    pub total_equity_campaigns: usize,
    pub closed_campaigns_count: usize,
    pub open_campaigns_count: usize,
    pub cw_campaigns_excluded: usize,
    pub cw_realized_pnl_vnd: f64,
    pub total_realized_net_pnl_vnd: f64,
    pub total_discipline_leak_vnd: f64,
    pub total_missed_upside_m05_vnd: f64,
    pub total_fee_and_tax_vnd: f64,
    pub overall_compliance_rate_pct: f64,
    pub nukida_quarantine_stats: NukidaQuarantineStatsReport,
    pub top_mistakes: Vec<MistakeSummaryBucketDto>,
    pub annual_breakdown: Vec<AnnualDisciplineBreakdownDto>,
    pub improvement_trend_vi: String,
}

/// Single cause bucket inside [`SixGapAttributionDto`] (`Mũi C2` — `6-Gap Replay`, all units in raw `VND`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SixGapBucketDto {
    pub gap_id: String,
    pub short_code: String,
    pub title_vi: String,
    /// Signed impact in raw `VND` (`Real - System Benchmark`; negative = leakage/drag, positive = sizing outperformance).
    pub impact_vnd: f64,
    /// Absolute percentage share (`0.0..=100.0%`) of `sum(|G1|..|G6|)`.
    pub share_of_total_gap_pct: f64,
    pub affected_campaigns: usize,
    pub note_vi: String,
}

/// 6-bucket causal reconciliation between `2021–2026` Real Equity Campaigns and the disciplined
/// `1/3 – 1/3 – 1/3` System Reference of equal starting capital (`Mũi C2`, strictly raw `VND`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SixGapAttributionDto {
    pub period_label: String,
    pub reference_initial_capital_vnd: f64,
    pub real_realized_net_pnl_vnd: f64,
    pub system_disciplined_benchmark_pnl_vnd: f64,
    /// Exact reconciliation identity: `real_realized_net_pnl_vnd - system_disciplined_benchmark_pnl_vnd == sum(buckets.impact_vnd)`.
    pub total_gap_real_minus_system_vnd: f64,
    pub buckets: Vec<SixGapBucketDto>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonalForensicsFullReport {
    pub as_of: String,
    pub fingerprint: UserMistakeFingerprintDto,
    pub campaigns: Vec<RealTradeCampaign>,
    #[serde(default)]
    pub six_gap_attribution: Option<SixGapAttributionDto>,
}

// ============================================================================
// Calendar & Dual-Plane Helpers (`0` external crate dependencies)
// ============================================================================

#[must_use]
pub fn parse_iso_ymd_days(ymd: &str) -> Option<(i32, u32, u32, i64)> {
    let t = ymd.trim();
    if t.len() < 10 {
        return None;
    }
    let bytes = t.as_bytes();
    if bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let y: i32 = t[0..4].parse().ok()?;
    let m: u32 = t[5..7].parse().ok()?;
    let d: u32 = t[8..10].parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let days = days_from_civil(y, m, d);
    // Roundtrip check rejects invalid dates like `2025-02-29`
    if civil_from_days(days) != (y, m, d) {
        return None;
    }
    Some((y, m, d, days))
}

#[inline]
fn candle_civil_days(ts: i64) -> i64 {
    let sec = if ts.abs() > 100_000_000_000 {
        ts.div_euclid(1_000)
    } else {
        ts
    };
    // Shift `+7h` so Vietnam session timestamps (`00:00 UTC` or `02:00 UTC` or `08:00 UTC`) map to exact ICT civil date
    (sec + 7 * 3600).div_euclid(86_400)
}

#[inline]
#[must_use]
pub fn candle_ymd_string(ts: i64) -> String {
    let (y, m, d) = civil_from_days(candle_civil_days(ts));
    format!("{y:04}-{m:02}-{d:02}")
}

#[inline]
fn candle_timestamp_ms(ts: i64) -> i64 {
    if ts.abs() > 100_000_000_000 {
        ts
    } else {
        ts.saturating_mul(1_000)
    }
}

fn find_causal_bar_at_or_before(candles: &[Candle], target_days: i64) -> Option<usize> {
    if candles.is_empty() {
        return None;
    }
    let mut lo = 0usize;
    let mut hi = candles.len();
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if candle_civil_days(candles[mid].timestamp) <= target_days {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    if lo == 0 { None } else { Some(lo - 1) }
}

fn snap_vn_ceiling_price(ref_price: f64, exchange: &str) -> f64 {
    let pct = match exchange.to_ascii_uppercase().as_str() {
        "UPCOM" => 0.15,
        "HNX" => 0.10,
        _ => 0.07,
    };
    let raw_ceil = ref_price * (1.0 + pct);
    let tick = if exchange.eq_ignore_ascii_case("HOSE") {
        if raw_ceil < 10_000.0 {
            10.0
        } else if raw_ceil < 50_000.0 {
            50.0
        } else {
            100.0
        }
    } else {
        100.0
    };
    (raw_ceil / tick).floor() * tick
}

/// Computes causal split ratio `k(day_u) = Close_splits(day_u) / Close_unadj(day_u)` anchored
/// strictly to the exact same civil day `day_u <= target_days` so `Unadjusted` tail lag never
/// fabricates a phantom corporate-action ratio.
#[must_use]
pub fn causal_same_day_split_factor_k(
    splits: &[Candle],
    unadjusted: &[Candle],
    target_days: i64,
) -> f64 {
    let Some(idx_u) = find_causal_bar_at_or_before(unadjusted, target_days) else {
        return 1.0;
    };
    let cu = unadjusted[idx_u].close;
    if cu <= 1e-6 {
        return 1.0;
    }
    let day_u = candle_civil_days(unadjusted[idx_u].timestamp);
    let Some(idx_s_u) = find_causal_bar_at_or_before(splits, day_u) else {
        return 1.0;
    };
    let cs = splits[idx_s_u].close;
    if cs <= 1e-6 {
        return 1.0;
    }
    let ratio = cs / cu;
    if ratio.is_finite() && (0.01..=20.0).contains(&ratio) {
        ratio
    } else {
        1.0
    }
}

struct PrecomputedSymbolIndicators {
    splits: Vec<Candle>,
    unadjusted: Vec<Candle>,
    exchange: String,
    corporate_safe: bool,
    sma20: Vec<Option<f64>>,
    sma50: Vec<Option<f64>>,
    vol_sma20: Vec<Option<f64>>,
    atr14: Vec<Option<f64>>,
    medio: Vec<crate::indicators::pa_medio::MedioStructureBarPoint>,
    nukida: Vec<crate::indicators::pa_nukida::Nukida123BoBarPoint>,
    native_bb: NativeBbV41Series,
    cycle: Vec<QmvCycleBarPoint>,
}

impl PrecomputedSymbolIndicators {
    fn build(series: &ForensicSymbolMarketSeries, cutoff_days: i64) -> Self {
        let splits: Vec<Candle> = series
            .splits_candles
            .iter()
            .filter(|c| candle_civil_days(c.timestamp) <= cutoff_days)
            .cloned()
            .collect();
        let unadjusted: Vec<Candle> = series
            .unadjusted_candles
            .iter()
            .filter(|c| candle_civil_days(c.timestamp) <= cutoff_days)
            .cloned()
            .collect();
        let closes: Vec<f64> = splits.iter().map(|c| c.close).collect();
        let vols: Vec<f64> = splits.iter().map(|c| c.volume).collect();
        let sma20 = compute_sma_slices(&closes, 20);
        let sma50 = compute_sma_slices(&closes, 50);
        let vol_sma20 = compute_sma_slices(&vols, 20);
        let atr14 = compute_atr(&splits, 14);
        let medio = compute_pa_medio_structure(&splits);
        let nukida = compute_pa_nukida_123bo(&splits);
        let native_bb = compute_sumi_native_bb_v41(
            &splits,
            (!unadjusted.is_empty()).then_some(unadjusted.as_slice()),
        );
        let cycle = compute_qmv_smart_money_cycle(&splits);
        Self {
            splits,
            unadjusted,
            exchange: series.exchange.clone(),
            corporate_safe: series.corporate_safe,
            sma20,
            sma50,
            vol_sma20,
            atr14,
            medio,
            nukida,
            native_bb,
            cycle,
        }
    }

    fn dual_plane_at(&self, trade_date: &str, price_vnd: f64) -> DualPlanePricePoint {
        let target_days = parse_iso_ymd_days(trade_date).map_or(i64::MAX, |(_, _, _, d)| d);
        let idx_s = find_causal_bar_at_or_before(&self.splits, target_days);
        let idx_u = find_causal_bar_at_or_before(&self.unadjusted, target_days);

        let close_splits = idx_s.map(|i| self.splits[i].close).filter(|&v| v > 0.0);
        let close_unadj = idx_u.map(|i| self.unadjusted[i].close).filter(|&v| v > 0.0);

        let k = causal_same_day_split_factor_k(&self.splits, &self.unadjusted, target_days);
        let price_splits = price_vnd * k;

        let sma20_s = idx_s.and_then(|i| self.sma20.get(i).copied().flatten());
        let sma50_s = idx_s.and_then(|i| self.sma50.get(i).copied().flatten());
        let dist_sma20 = sma20_s
            .filter(|&m| m > 1e-6)
            .map(|m| ((price_splits - m) / m) * 100.0);

        let medio_pt = idx_s.and_then(|i| self.medio.get(i));
        let keylevel_s = medio_pt.and_then(|m| m.imp_keylevel);
        let dist_kl = keylevel_s
            .filter(|&kl| kl > 1e-6)
            .map(|kl| ((price_splits - kl) / kl) * 100.0);
        let touch_s = idx_s
            .and_then(|i| self.nukida.get(i))
            .and_then(|n| n.active_123bo.map(|b| b.touch_line));

        let prev_unadj = idx_u.and_then(|i| {
            if i > 0 {
                Some(self.unadjusted[i - 1].close)
            } else {
                None
            }
        });
        let ceiling_vnd = prev_unadj
            .filter(|&p| p > 0.0)
            .map(|p| snap_vn_ceiling_price(p, &self.exchange));
        let dist_ceil = ceiling_vnd
            .filter(|&c| c > 0.0)
            .map(|c| ((c - price_vnd) / c) * 100.0);

        let causal_rr = idx_s.map(|i| {
            let recent_high = if i > 0 {
                let lookback_start = i.saturating_sub(40);
                self.splits[lookback_start..i]
                    .iter()
                    .map(|b| b.high)
                    .fold(0.0_f64, f64::max)
            } else {
                self.splits[0].high
            };
            let sl_ref = keylevel_s
                .or(sma20_s.map(|m| m * 0.97))
                .unwrap_or(price_splits * 0.94);
            let risk = (price_splits - sl_ref).max(price_splits * 0.015);
            if recent_high > price_splits * 1.005 {
                (recent_high - price_splits) / risk
            } else {
                // Breaking out to new 40-bar high -> unconstrained room-to-left >= 2.0R
                2.2
            }
        });

        DualPlanePricePoint {
            trade_date: trade_date.to_owned(),
            bar_index_splits: idx_s,
            bar_timestamp_sec: idx_s.map(|i| {
                let ts = self.splits[i].timestamp;
                if ts.abs() > 100_000_000_000 {
                    ts.div_euclid(1_000)
                } else {
                    ts
                }
            }),
            close_splits,
            close_unadjusted: close_unadj,
            split_factor_k: k,
            price_vnd,
            price_splits,
            sma20_splits: sma20_s,
            sma50_splits: sma50_s,
            dist_to_sma20_pct: dist_sma20,
            medio_keylevel_splits: keylevel_s,
            dist_to_keylevel_pct: dist_kl,
            nukida_touch_line_splits: touch_s,
            ceiling_price_vnd: ceiling_vnd,
            dist_to_ceiling_pct: dist_ceil,
            in_no_mans_land: medio_pt.is_some_and(|m| m.in_no_mans_land),
            medio_trend: medio_pt.map_or(MedioTrendState::Undefined, |m| m.trend),
            causal_rr_est: causal_rr,
        }
    }
}

/// Public standalone Dual-Plane helper for tests, MCP tools, and UI overlays.
#[must_use]
pub fn compute_dual_plane_price_mapping(
    series: &ForensicSymbolMarketSeries,
    trade_date: &str,
    price_vnd: f64,
    as_of: &str,
) -> DualPlanePricePoint {
    let cut_days = parse_iso_ymd_days(as_of).map_or(i64::MAX, |(_, _, _, d)| d);
    let pre = PrecomputedSymbolIndicators::build(series, cut_days);
    pre.dual_plane_at(trade_date, price_vnd)
}

// ============================================================================
// Main Forensics Analyzer (`2021..2026`, strictly `PIT <= as_of`)
// ============================================================================

#[allow(clippy::too_many_arguments)]
pub fn run_personal_trade_forensics(
    as_of: &str,
    opening_positions: &[ForensicOpeningPositionInput],
    transactions: &[ForensicTransactionInput],
    dividends: &[ForensicDividendInput],
    contributions: &[ForensicSymbolContributionInput],
    market_series: &[ForensicSymbolMarketSeries],
    macro_by_date: &BTreeMap<String, ForensicMacroDayState>,
    policy: &ForensicAdvisorPolicy,
) -> PersonalForensicsFullReport {
    let (_, _, _, cutoff_days) = parse_iso_ymd_days(as_of).unwrap_or((2099, 12, 31, i64::MAX / 2));

    // Index raw `ForensicSymbolMarketSeries` by symbol and build/drop heavy `PrecomputedSymbolIndicators`
    // (`Medio + Nukida + NativeBB + Cycle`, `~3.2 MB`/symbol) ONE symbol at a time (`3.2 MB` peak
    // instead of `110 × 3.2 MB = 350 MB` simultaneous `Malloc Small` slabs, `[P0-08]`)!
    let mut raw_series_map: BTreeMap<String, &ForensicSymbolMarketSeries> = BTreeMap::new();
    for ms in market_series {
        let sym = ms.symbol.trim().to_ascii_uppercase();
        raw_series_map.insert(sym, ms);
    }

    // Filter transactions & dividends strictly `<= as_of` (`PIT` wall!)
    let mut pit_txs: Vec<&ForensicTransactionInput> = transactions
        .iter()
        .filter(|t| parse_iso_ymd_days(&t.trade_date).is_some_and(|(_, _, _, d)| d <= cutoff_days))
        .collect();
    pit_txs.sort_by(|a, b| {
        a.trade_date
            .cmp(&b.trade_date)
            .then_with(|| a.tx_uid.cmp(&b.tx_uid))
    });

    let pit_divs: Vec<&ForensicDividendInput> = dividends
        .iter()
        .filter(|d| {
            parse_iso_ymd_days(&d.ex_or_pay_date).is_some_and(|(_, _, _, days)| days <= cutoff_days)
        })
        .collect();

    let mut contrib_map: BTreeMap<String, &ForensicSymbolContributionInput> = BTreeMap::new();
    for c in contributions {
        contrib_map.insert(c.symbol.trim().to_ascii_uppercase(), c);
    }

    // Causal per-month fill ordinal (`tx_uid` -> 1-based ordinal fill within `YYYY-MM` across portfolio,
    // skipping Covered Warrants and `fee == 0` administrative opening/rights lots so the first 10 quality
    // fills of an active month are NEVER guilt-by-association tainted by `M10`!).
    let is_admin_buy_tx = |tx: &ForensicTransactionInput| -> bool {
        if tx.order_side != "BUY" || tx.fee_vnd > 0.0 {
            return false;
        }
        if policy.opening_date.as_deref() == Some(tx.trade_date.as_str()) {
            return true;
        }
        let sym_up = tx.symbol.trim().to_ascii_uppercase();
        if let Some(ms) = raw_series_map.get(&sym_up)
            && let Some((_, _, _, tx_d)) = parse_iso_ymd_days(&tx.trade_date)
        {
            let unadj = causal_candles_up_to(&ms.unadjusted_candles, cutoff_days);
            if let Some(iu) = find_causal_bar_at_or_before(&unadj, tx_d) {
                let bar_u = &unadj[iu];
                if (tx_d - candle_civil_days(bar_u.timestamp)).abs() <= 5
                    && bar_u.low > 0.0
                    && tx.price_vnd > 0.0
                    && tx.price_vnd < bar_u.low * 0.90
                {
                    return true;
                }
            }
        }
        false
    };

    // Deduplicate intra-day broker partial execution slices of the same `(trade_date, symbol, order_side)`
    // order so 1 order split into 2-3 matched lots on HOSE counts as 1 causal trade decision in the month.
    let mut running_month_ords: BTreeMap<String, usize> = BTreeMap::new();
    let mut seen_order_ord: BTreeMap<(String, String, String), usize> = BTreeMap::new();
    let mut ordinal_fill_by_tx_uid: BTreeMap<String, usize> = BTreeMap::new();
    for tx in &pit_txs {
        if tx.instrument_kind == ForensicInstrumentKind::CoveredWarrant || is_admin_buy_tx(tx) {
            continue;
        }
        if matches!(tx.order_side.as_str(), "BUY" | "SELL")
            && let Some(ym) = tx.trade_date.get(..7)
        {
            let order_key = (
                tx.trade_date.clone(),
                tx.symbol.trim().to_ascii_uppercase(),
                tx.order_side.clone(),
            );
            let ord = if let Some(&existing) = seen_order_ord.get(&order_key) {
                existing
            } else {
                let cnt = running_month_ords.entry(ym.to_owned()).or_insert(0);
                *cnt += 1;
                seen_order_ord.insert(order_key, *cnt);
                *cnt
            };
            ordinal_fill_by_tx_uid.insert(tx.tx_uid.clone(), ord);
        }
    }

    // Separate Covered Warrants (`CW`) from core Equity/ETF sample
    let mut cw_campaigns_excluded = 0usize;
    let mut cw_realized_pnl_vnd = 0.0_f64;
    {
        let mut cw_by_sym: BTreeMap<String, (f64, f64)> = BTreeMap::new();
        for tx in &pit_txs {
            if tx.instrument_kind != ForensicInstrumentKind::CoveredWarrant {
                continue;
            }
            let entry = cw_by_sym.entry(tx.symbol.clone()).or_insert((0.0, 0.0));
            if tx.order_side == "BUY" || tx.order_side == "TRANSFER_IN" {
                entry.0 += tx.gross_amount_vnd + tx.fee_vnd;
            } else {
                entry.1 += (tx.gross_amount_vnd - tx.fee_vnd - tx.tax_pit_vnd).max(0.0);
            }
        }
        for (_sym, (buy_v, sell_v)) in cw_by_sym {
            cw_campaigns_excluded += 1;
            if sell_v > 0.0 {
                cw_realized_pnl_vnd += sell_v - buy_v;
            }
        }
    }

    // Group Equity & ETF events by symbol
    let mut symbols_set: BTreeSet<String> = BTreeSet::new();
    for op in opening_positions {
        if parse_iso_ymd_days(&op.opening_date).is_some_and(|(_, _, _, d)| d <= cutoff_days) {
            symbols_set.insert(op.symbol.trim().to_ascii_uppercase());
        }
    }
    for tx in &pit_txs {
        if tx.instrument_kind != ForensicInstrumentKind::CoveredWarrant {
            symbols_set.insert(tx.symbol.trim().to_ascii_uppercase());
        }
    }

    #[derive(Debug, Clone, Copy, Default)]
    struct OpenPartialSixGapMeta {
        compliant_partial_pnl_vnd: f64,
        quarantined_partial_loss_abs_vnd: f64,
        realized_sell_fees_tax_vnd: f64,
        weighted_comp_ratio_num: f64,
        weighted_comp_ratio_den: f64,
    }

    #[derive(Debug, Clone)]
    struct HealthyWinnerSellEvent {
        sell_days: i64,
        symbol: String,
    }

    let mut campaigns: Vec<RealTradeCampaign> = Vec::new();
    let mut vsd_lag_protected_campaigns: BTreeSet<String> = BTreeSet::new();
    let mut open_partial_meta_by_cid: BTreeMap<String, OpenPartialSixGapMeta> = BTreeMap::new();
    let mut healthy_winner_sells: Vec<HealthyWinnerSellEvent> = Vec::new();
    let mut underwater_below_sma50_addon_buys: BTreeSet<String> = BTreeSet::new();
    let mut admin_buy_tx_uids: BTreeSet<String> = BTreeSet::new();
    let default_ref_nav = policy.reference_nav_vnd.max(100_000_000.0);

    for sym in symbols_set {
        let sym_txs: Vec<&&ForensicTransactionInput> = pit_txs
            .iter()
            .filter(|t| {
                t.instrument_kind != ForensicInstrumentKind::CoveredWarrant
                    && t.symbol.eq_ignore_ascii_case(&sym)
            })
            .collect();
        let mut sym_divs: Vec<&ForensicDividendInput> = pit_divs
            .iter()
            .copied()
            .filter(|d| d.symbol.eq_ignore_ascii_case(&sym))
            .collect();
        sym_divs.sort_by(|a, b| a.ex_or_pay_date.cmp(&b.ex_or_pay_date));
        let current_live_holding_qty = policy
            .current_holding_quantities
            .get(&sym)
            .copied()
            .unwrap_or(0.0);
        let open_seed = opening_positions.iter().find(|op| {
            op.symbol.eq_ignore_ascii_case(&sym)
                && op.quantity > 0.0
                && parse_iso_ymd_days(&op.opening_date).is_some_and(|(_, _, _, d)| d <= cutoff_days)
        });
        if sym_txs.is_empty() && open_seed.is_none() {
            continue;
        }
        let built_pre = raw_series_map
            .get(&sym)
            .map(|ms| PrecomputedSymbolIndicators::build(ms, cutoff_days));
        let pre_opt = built_pre.as_ref();

        let canon_ticker = sym_txs
            .first()
            .map(|t| t.canonical_ticker.clone())
            .or_else(|| open_seed.map(|o| o.canonical_ticker.clone()))
            .unwrap_or_else(|| format!("HOSE:{sym}"));
        let inst_kind = sym_txs
            .first()
            .map_or(ForensicInstrumentKind::Equity, |t| t.instrument_kind);

        // Active campaign accumulator (`nominal_shares_held` & `running_nominal_qty` track true nominal shares + `stock_shares`)
        struct ActiveCamp {
            seeded_from_opening: bool,
            is_administrative_seeded: bool,
            has_non_admin_buy: bool,
            entry_date: String,
            entry_ts_ms: i64,
            entry_bar_idx: Option<usize>,
            nominal_shares_held: f64,
            total_received_nominal_shares: f64,
            bonus_shares_applied: f64,
            qty_splits_equiv: f64,
            running_qty_splits_live: f64,
            running_wac_splits_live: f64,
            /// `(civil_days, is_buy, eq_qty_splits, price_splits)` — ONLY `open_seed + BUY/SELL`, never `stock_shares`!
            splits_events: Vec<(i64, bool, f64, f64)>,
            running_nominal_qty: f64,
            running_cost_basis_vnd: f64,
            realized_partial_pnl_vnd: f64,
            compliant_buy_cost_vnd: f64,
            total_tracked_buy_cost_vnd: f64,
            open_partial_meta: OpenPartialSixGapMeta,
            buy_qty_nominal: f64,
            sell_qty_nominal: f64,
            buy_cost_vnd: f64,
            buy_splits_weighted_sum: f64,
            buy_splits_equiv_total: f64,
            sell_proceeds_vnd: f64,
            sell_splits_weighted_sum: f64,
            sell_splits_equiv_total: f64,
            fees_tax_vnd: f64,
            entry_dp: DualPlanePricePoint,
            mistakes: BTreeSet<PersonalMistakeCode>,
            legs: Vec<RealCampaignLegDto>,
        }

        // Per-symbol consumed dividend sets so a `ForensicDividendInput` claimed by Campaign #1
        // (including via VSD bonus-share lag) is never double-counted into a subsequent Campaign #2!
        let mut sym_consumed_stock_divs: BTreeSet<usize> = BTreeSet::new();
        let mut sym_consumed_cash_divs: BTreeSet<usize> = BTreeSet::new();

        let apply_pending_stock_dividends =
            |cur: &mut ActiveCamp, up_to_date: &str, consumed: &mut BTreeSet<usize>| {
                for (di, d) in sym_divs.iter().enumerate() {
                    if d.stock_shares > 0
                        && d.ex_or_pay_date.as_str() >= cur.entry_date.as_str()
                        && d.ex_or_pay_date.as_str() <= up_to_date
                        && consumed.insert(di)
                    {
                        let bonus = d.stock_shares as f64;
                        cur.nominal_shares_held += bonus;
                        if cur.running_nominal_qty > 1e-6 {
                            cur.running_nominal_qty += bonus;
                        }
                        cur.total_received_nominal_shares += bonus;
                        cur.bonus_shares_applied += bonus;
                    }
                }
            };

        let mut active: Option<ActiveCamp> = None;
        let mut sym_camp_seq = 0usize;

        if let Some(seed) = open_seed {
            let avg_vnd = seed
                .basis_vnd
                .filter(|&b| b > 0.0)
                .map_or(20_000.0, |b| b / seed.quantity);
            let dp = match pre_opt {
                Some(pre) => pre.dual_plane_at(&seed.opening_date, avg_vnd),
                None => DualPlanePricePoint {
                    trade_date: seed.opening_date.clone(),
                    bar_index_splits: None,
                    bar_timestamp_sec: None,
                    close_splits: None,
                    close_unadjusted: None,
                    split_factor_k: 1.0,
                    price_vnd: avg_vnd,
                    price_splits: avg_vnd,
                    sma20_splits: None,
                    sma50_splits: None,
                    dist_to_sma20_pct: None,
                    medio_keylevel_splits: None,
                    dist_to_keylevel_pct: None,
                    nukida_touch_line_splits: None,
                    ceiling_price_vnd: None,
                    dist_to_ceiling_pct: None,
                    in_no_mans_land: false,
                    medio_trend: MedioTrendState::Undefined,
                    causal_rr_est: None,
                },
            };
            let eq_qty = (seed.quantity / dp.split_factor_k.max(1e-6)).max(1e-6);
            let seed_days = parse_iso_ymd_days(&seed.opening_date).map_or(18_628, |(_, _, _, d)| d);
            let ts_ms = seed_days * 86_400_000;
            let cost = seed.basis_vnd.unwrap_or(avg_vnd * seed.quantity);
            let price_s = dp.price_splits;
            let mut seeded = ActiveCamp {
                seeded_from_opening: true,
                is_administrative_seeded: true,
                has_non_admin_buy: false,
                entry_date: seed.opening_date.clone(),
                entry_ts_ms: ts_ms,
                entry_bar_idx: dp.bar_index_splits,
                nominal_shares_held: seed.quantity,
                total_received_nominal_shares: seed.quantity,
                bonus_shares_applied: 0.0,
                qty_splits_equiv: eq_qty,
                running_qty_splits_live: eq_qty,
                running_wac_splits_live: price_s,
                splits_events: vec![(seed_days, true, eq_qty, price_s)],
                running_nominal_qty: seed.quantity,
                running_cost_basis_vnd: cost,
                realized_partial_pnl_vnd: 0.0,
                compliant_buy_cost_vnd: cost,
                total_tracked_buy_cost_vnd: cost,
                open_partial_meta: OpenPartialSixGapMeta::default(),
                buy_qty_nominal: seed.quantity,
                sell_qty_nominal: 0.0,
                buy_cost_vnd: cost,
                buy_splits_weighted_sum: price_s * eq_qty,
                buy_splits_equiv_total: eq_qty,
                sell_proceeds_vnd: 0.0,
                sell_splits_weighted_sum: 0.0,
                sell_splits_equiv_total: 0.0,
                fees_tax_vnd: 0.0,
                entry_dp: dp,
                mistakes: BTreeSet::new(),
                legs: Vec::new(),
            };
            apply_pending_stock_dividends(
                &mut seeded,
                &seed.opening_date,
                &mut sym_consumed_stock_divs,
            );
            active = Some(seeded);
        }

        let finalize_campaign = |mut camp: ActiveCamp,
                                 seq: usize,
                                 exit_date_opt: Option<String>,
                                 exit_ts_opt: Option<i64>,
                                 exit_bar_opt: Option<usize>,
                                 consumed_stock_divs: &mut BTreeSet<usize>,
                                 consumed_cash_divs: &mut BTreeSet<usize>|
         -> (RealTradeCampaign, bool, OpenPartialSixGapMeta) {
            let status = if exit_date_opt.is_some() {
                "closed".to_owned()
            } else {
                "open".to_owned()
            };
            let avg_entry_vnd = if camp.buy_qty_nominal > 0.0 {
                camp.buy_cost_vnd / camp.buy_qty_nominal
            } else {
                camp.entry_dp.price_vnd
            };
            let avg_entry_splits = if camp.buy_splits_equiv_total > 0.0 {
                camp.buy_splits_weighted_sum / camp.buy_splits_equiv_total
            } else {
                camp.entry_dp.price_splits
            };
            let avg_exit_vnd = (camp.sell_qty_nominal > 0.0)
                .then_some(camp.sell_proceeds_vnd / camp.sell_qty_nominal);
            let avg_exit_splits = (camp.sell_splits_equiv_total > 0.0)
                .then_some(camp.sell_splits_weighted_sum / camp.sell_splits_equiv_total);

            // Cash dividends received during `[entry_date ..= exit_or_as_of]` (claimed at most once per symbol)
            let end_dt_ref = exit_date_opt.as_deref().unwrap_or(as_of);
            let mut cash_divs = 0.0_f64;
            for (di, d) in sym_divs.iter().enumerate() {
                if d.cash_vnd > 0.0
                    && d.ex_or_pay_date.as_str() >= camp.entry_date.as_str()
                    && d.ex_or_pay_date.as_str() <= end_dt_ref
                    && consumed_cash_divs.insert(di)
                {
                    cash_divs += d.cash_vnd;
                }
            }

            // Compute True Causal Running-WAC MAE / MFE / Peak Unrealized VND / Holding Bars / M04 / M05 / M07
            // strictly on causal `Splits` plane (`<= as_of`, `0` stock-dividend double-count, `0` double-divide by `k`).
            let mut mae_pct = 0.0_f64;
            let mut mfe_pct = 0.0_f64;
            let mut peak_unrealized_pnl_vnd = 0.0_f64;
            let mut mfe_first_5_bars_pct = 0.0_f64;
            let mut close_at_t5_below_wac = false;
            let mut holding_bars = 1usize;
            let mut post_20d_mfe: Option<f64> = None;
            let mut post_40d_mfe: Option<f64> = None;
            let mut post_resolved_dt: Option<String> = None;
            let mut mistakes = camp.mistakes.clone();

            camp.splits_events
                .sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));
            let entry_days_val = parse_iso_ymd_days(&camp.entry_date).map_or(0, |(_, _, _, d)| d);
            let lock_bars = if entry_days_val < days_from_civil(2022, 8, 29) {
                3usize
            } else {
                2usize
            };

            if let (Some(pre), Some(s_idx)) = (pre_opt, camp.entry_bar_idx)
                && !pre.splits.is_empty()
                && s_idx < pre.splits.len()
            {
                let e_idx = exit_bar_opt
                    .unwrap_or_else(|| pre.splits.len().saturating_sub(1))
                    .min(pre.splits.len().saturating_sub(1))
                    .max(s_idx);
                holding_bars = (e_idx - s_idx) + 1;
                if avg_entry_splits > 1e-6 {
                    let mut ev_cursor = 0usize;
                    let mut running_qty_splits = 0.0_f64;
                    let mut running_wac_splits = camp.entry_dp.price_splits.max(avg_entry_splits);
                    let mut broke_sl6_or_structure_after_t25 = false;

                    for bar_i in s_idx..=e_idx {
                        let b = &pre.splits[bar_i];
                        let b_day = candle_civil_days(b.timestamp);
                        while ev_cursor < camp.splits_events.len()
                            && camp.splits_events[ev_cursor].0 <= b_day
                        {
                            let (_, is_b, eq_q, px_s) = camp.splits_events[ev_cursor];
                            if is_b {
                                let new_q = running_qty_splits + eq_q;
                                if new_q > 1e-6 {
                                    running_wac_splits = if running_qty_splits > 1e-6 {
                                        (running_wac_splits * running_qty_splits + px_s * eq_q)
                                            / new_q
                                    } else {
                                        px_s
                                    };
                                }
                                running_qty_splits = new_q;
                            } else {
                                running_qty_splits = (running_qty_splits - eq_q).max(0.0);
                            }
                            ev_cursor += 1;
                        }

                        if running_qty_splits > 1e-6 && running_wac_splits > 1e-6 {
                            let bar_mfe =
                                ((b.high - running_wac_splits) / running_wac_splits) * 100.0;
                            let bar_mae =
                                ((b.low - running_wac_splits) / running_wac_splits) * 100.0;
                            let bar_close_ret =
                                ((b.close - running_wac_splits) / running_wac_splits) * 100.0;
                            let bar_peak_unrl_vnd =
                                (b.high - running_wac_splits) * running_qty_splits;

                            if bar_mfe > mfe_pct {
                                mfe_pct = bar_mfe;
                            }
                            if bar_mae < mae_pct {
                                mae_pct = bar_mae;
                            }
                            if bar_peak_unrl_vnd > peak_unrealized_pnl_vnd {
                                peak_unrealized_pnl_vnd = bar_peak_unrl_vnd;
                            }
                            if bar_i <= s_idx + 5 && bar_mfe > mfe_first_5_bars_pct {
                                mfe_first_5_bars_pct = bar_mfe;
                            }
                            if bar_i == s_idx + 5 && b.close < running_wac_splits {
                                close_at_t5_below_wac = true;
                            }

                            if bar_i >= s_idx + lock_bars {
                                let kl = pre.medio.get(bar_i).and_then(|m| m.imp_keylevel);
                                let m50 = pre.sma50.get(bar_i).copied().flatten();
                                let below_kl = kl.is_none_or(|k| b.close < k);
                                let below_m50 = m50.is_some_and(|m| b.close < m);
                                if (below_kl && below_m50)
                                    || (bar_close_ret <= -6.0 && (below_kl || below_m50))
                                {
                                    broke_sl6_or_structure_after_t25 = true;
                                }
                            }
                        }
                    }

                    // `M04_BAGHOLDING_NO_SL`: Held past T+2.5 through `-6.0%` / Keylevel / SMA50 breach to `<= -8.0%`
                    if holding_bars > lock_bars
                        && broke_sl6_or_structure_after_t25
                        && mae_pct <= -8.0
                    {
                        mistakes.insert(PersonalMistakeCode::M04BagholdingNoSl);
                    }

                    // `M07_BULLTRAP_T25_BREAKOUT`: Bought spike with upper wick >= 35% of bar range, underwater < -4% within T+5
                    let entry_b = &pre.splits[s_idx];
                    let rng = (entry_b.high - entry_b.low).max(1e-6);
                    let upper_wick = entry_b.high - entry_b.close.max(entry_b.open);
                    let vol20 = pre
                        .vol_sma20
                        .get(s_idx)
                        .copied()
                        .flatten()
                        .unwrap_or(entry_b.volume);
                    let first_entry_s = camp.entry_dp.price_splits.max(avg_entry_splits);
                    if !camp.seeded_from_opening
                        && !camp.is_administrative_seeded
                        && entry_b.volume >= vol20 * 1.35
                        && (upper_wick / rng) >= 0.35
                    {
                        let t5_end = (s_idx + 5).min(e_idx);
                        let min_close_t5 = pre.splits[s_idx..=t5_end]
                            .iter()
                            .map(|b| b.close)
                            .fold(first_entry_s, f64::min);
                        if ((min_close_t5 - first_entry_s) / first_entry_s) * 100.0 <= -4.0 {
                            mistakes.insert(PersonalMistakeCode::M07BulltrapT25Breakout);
                        }
                    }
                }

                // Post-Exit 20D/40D MFE & strict `PIT <= as_of` `M05_DISPOSITION_EARLY_EXIT`
                if let (Some(ex_idx), Some(ex_px_s)) = (exit_bar_opt, avg_exit_splits)
                    && ex_px_s > 1e-6
                    && ex_idx + 1 < pre.splits.len()
                {
                    let end20 = (ex_idx + 20).min(pre.splits.len() - 1);
                    let end40 = (ex_idx + 40).min(pre.splits.len() - 1);
                    let max20 = pre.splits[(ex_idx + 1)..=end20]
                        .iter()
                        .map(|b| b.high)
                        .fold(ex_px_s, f64::max);
                    let max40 = pre.splits[(ex_idx + 1)..=end40]
                        .iter()
                        .map(|b| b.high)
                        .fold(ex_px_s, f64::max);
                    post_20d_mfe = Some(((max20 - ex_px_s) / ex_px_s) * 100.0);
                    post_40d_mfe = Some(((max40 - ex_px_s) / ex_px_s) * 100.0);

                    let gain_at_exit_pct = if avg_entry_splits > 1e-6 {
                        ((ex_px_s - avg_entry_splits) / avg_entry_splits) * 100.0
                    } else {
                        0.0
                    };
                    let exit_above_sma20 = pre
                        .sma20
                        .get(ex_idx)
                        .copied()
                        .flatten()
                        .is_some_and(|m20| pre.splits[ex_idx].close >= m20 * 0.99);
                    let exit_uptrend = pre
                        .medio
                        .get(ex_idx)
                        .is_none_or(|m| m.trend != MedioTrendState::Downtrend);

                    if (1.5..=8.5).contains(&gain_at_exit_pct)
                        && holding_bars <= 15
                        && exit_above_sma20
                        && exit_uptrend
                    {
                        for fut_b in &pre.splits[(ex_idx + 1)..=end40] {
                            if ((fut_b.high - ex_px_s) / ex_px_s) >= 0.20 {
                                let res_ymd = candle_ymd_string(fut_b.timestamp);
                                if res_ymd.as_str() <= as_of {
                                    post_resolved_dt = Some(res_ymd);
                                    mistakes.insert(PersonalMistakeCode::M05DispositionEarlyExit);
                                }
                                break;
                            }
                        }
                    }
                }
            }

            // Realized Net P&L, 3-Layer Open Nominal-WAC P&L & Return %:
            let mut vsd_lag_protected = false;
            let is_closed = status == "closed";
            let (
                realized_net_pnl_vnd,
                realized_return_pct,
                realized_partial_pnl_vnd,
                open_unrealized_pnl_vnd,
                remaining_qty_nominal,
                remaining_wac_vnd,
            ) = if is_closed {
                let raw_cash_pnl =
                    camp.sell_proceeds_vnd + cash_divs - camp.buy_cost_vnd - camp.fees_tax_vnd;
                let splits_ret_pct = match (avg_exit_splits, avg_entry_splits > 1e-6) {
                    (Some(exs), true) => ((exs - avg_entry_splits) / avg_entry_splits) * 100.0,
                    _ => {
                        if camp.buy_cost_vnd > 0.0 {
                            (raw_cash_pnl / camp.buy_cost_vnd) * 100.0
                        } else {
                            0.0
                        }
                    }
                };
                let exit_days_opt = exit_date_opt
                    .as_deref()
                    .and_then(parse_iso_ymd_days)
                    .map(|(_, _, _, d)| d);
                let mut late_vsd_bonus_shares = 0.0_f64;
                for (di, d) in sym_divs.iter().enumerate() {
                    if d.stock_shares > 0
                        && !consumed_stock_divs.contains(&di)
                        && d.ex_or_pay_date.as_str() >= camp.entry_date.as_str()
                        && exit_days_opt.is_none_or(|ex_d| {
                            parse_iso_ymd_days(&d.ex_or_pay_date)
                                .is_some_and(|(_, _, _, div_d)| div_d <= ex_d + 90)
                        })
                    {
                        consumed_stock_divs.insert(di);
                        late_vsd_bonus_shares += d.stock_shares as f64;
                    }
                }
                let known_stock_bonus_shares = camp.bonus_shares_applied + late_vsd_bonus_shares;
                let unliquidated_known_bonus = (camp.buy_qty_nominal + known_stock_bonus_shares
                    - camp.sell_qty_nominal)
                    .max(0.0);

                let k_exit_est = match (avg_exit_splits, avg_exit_vnd) {
                    (Some(exs), Some(exv)) if exv > 1e-6 => exs / exv,
                    _ => camp.entry_dp.split_factor_k,
                };
                let split_jump = k_exit_est / camp.entry_dp.split_factor_k.max(1e-6);
                let expected_cash_div_factor = if camp.buy_cost_vnd > 1.0 {
                    1.0 + (cash_divs / camp.buy_cost_vnd).max(0.0)
                } else {
                    1.0
                };

                let pnl_vnd = if unliquidated_known_bonus > 1e-3
                    && camp.sell_qty_nominal + 1e-3 >= camp.buy_qty_nominal
                {
                    vsd_lag_protected = true;
                    raw_cash_pnl + unliquidated_known_bonus * avg_exit_vnd.unwrap_or(0.0)
                } else if known_stock_bonus_shares <= 1e-3
                    && split_jump > expected_cash_div_factor * 1.10
                    && camp.sell_qty_nominal <= camp.buy_qty_nominal * 1.02
                {
                    vsd_lag_protected = true;
                    let extra_unadjusted_cash = if expected_cash_div_factor > 1.001 {
                        0.0
                    } else {
                        cash_divs
                    };
                    camp.buy_cost_vnd * (splits_ret_pct / 100.0) + extra_unadjusted_cash
                        - camp.fees_tax_vnd
                } else {
                    raw_cash_pnl
                };
                let ret_pct = if camp.buy_cost_vnd > 0.0 {
                    (pnl_vnd / camp.buy_cost_vnd) * 100.0
                } else {
                    splits_ret_pct
                };
                (pnl_vnd, ret_pct, pnl_vnd - cash_divs, 0.0, 0.0, 0.0)
            } else {
                // Open campaign as of `as_of`: exact Engine-A Nominal Moving-Average-Cost 3-layer decomposition
                let rem_qty = camp.running_nominal_qty.max(0.0);
                let rem_wac = if rem_qty > 1e-6 {
                    camp.running_cost_basis_vnd / rem_qty
                } else {
                    avg_entry_vnd
                };
                let cur_price_vnd = policy
                    .current_holding_prices_vnd
                    .get(&sym)
                    .copied()
                    .filter(|&px| px > 0.0)
                    .or_else(|| {
                        let pre = pre_opt?;
                        let last_s = pre.splits.last()?;
                        let last_day = candle_civil_days(last_s.timestamp);
                        let k_last =
                            causal_same_day_split_factor_k(&pre.splits, &pre.unadjusted, last_day);
                        Some(last_s.close / k_last.max(1e-6))
                    })
                    .unwrap_or(rem_wac);
                let open_unrl_vnd = if rem_qty > 1e-6 {
                    (cur_price_vnd - rem_wac) * rem_qty
                } else {
                    0.0
                };
                let partial_rz_vnd = camp.realized_partial_pnl_vnd;
                let total_econ_pnl_vnd = partial_rz_vnd + cash_divs + open_unrl_vnd;
                let ret_pct = if camp.buy_cost_vnd > 0.0 {
                    (total_econ_pnl_vnd / camp.buy_cost_vnd) * 100.0
                } else if rem_wac > 1e-6 {
                    ((cur_price_vnd - rem_wac) / rem_wac) * 100.0
                } else {
                    0.0
                };
                (
                    total_econ_pnl_vnd,
                    ret_pct,
                    partial_rz_vnd,
                    open_unrl_vnd,
                    rem_qty,
                    rem_wac,
                )
            };

            let is_time_stop_t5_violation = !camp.seeded_from_opening
                && !camp.is_administrative_seeded
                && holding_bars > 5
                && mfe_first_5_bars_pct < 4.0
                && close_at_t5_below_wac
                && realized_net_pnl_vnd < 0.0;
            if is_time_stop_t5_violation {
                mistakes.insert(PersonalMistakeCode::M04BagholdingNoSl);
            }

            let is_round_trip_giveback = mfe_pct >= 12.0 && realized_net_pnl_vnd < 0.0;
            if is_round_trip_giveback {
                mistakes.insert(PersonalMistakeCode::M04BagholdingNoSl);
            }

            let one_r_pct = camp
                .entry_dp
                .medio_keylevel_splits
                .filter(|&kl| kl > 0.0 && kl < avg_entry_splits)
                .map(|kl| (((avg_entry_splits - kl) / avg_entry_splits) * 100.0).clamp(3.0, 10.0))
                .unwrap_or(7.0);
            let mfe_r = (mfe_pct.max(0.0) / one_r_pct).clamp(0.0, 10.0);
            let realized_r = (realized_return_pct / one_r_pct).clamp(-5.0, 10.0);

            let mistake_vec: Vec<PersonalMistakeCode> = mistakes.into_iter().collect();
            let is_quarantined = mistake_vec
                .iter()
                .any(|m| m.is_nukida_entry_or_risk_quarantine());
            let is_lucky_quarantine_win = is_closed
                && realized_net_pnl_vnd > 0.0
                && mistake_vec.contains(&PersonalMistakeCode::M06PrematureFallingKnife);
            let is_admin_only_seed = camp.is_administrative_seeded && !camp.has_non_admin_buy;
            let summary_note_vi = if mistake_vec.is_empty() {
                format!(
                    "Chiến dịch {sym} ({}) tuân thủ chuẩn kỷ luật Tam Hợp ({:+.1}%).",
                    camp.entry_date, realized_return_pct
                )
            } else {
                let labels: Vec<&str> = mistake_vec.iter().map(|m| m.title_vi()).collect();
                format!(
                    "Chiến dịch {sym} ({}) phát hiện {} lỗi: {}.",
                    camp.entry_date,
                    mistake_vec.len(),
                    labels.join(" · ")
                )
            };

            (
                RealTradeCampaign {
                    campaign_id: format!("camp_{sym}_{}_{seq}", camp.entry_date.replace('-', "")),
                    symbol: sym.clone(),
                    canonical_ticker: canon_ticker.clone(),
                    instrument_kind: inst_kind,
                    status,
                    seeded_from_opening: camp.seeded_from_opening,
                    entry_date: camp.entry_date,
                    exit_date: exit_date_opt,
                    entry_timestamp_ms: camp.entry_ts_ms,
                    exit_timestamp_ms: exit_ts_opt,
                    holding_bars,
                    total_buy_qty_nominal: camp.buy_qty_nominal,
                    total_sell_qty_nominal: camp.sell_qty_nominal,
                    remaining_qty_splits_equiv: if is_closed {
                        0.0
                    } else {
                        camp.qty_splits_equiv.max(0.0)
                    },
                    avg_entry_price_vnd: avg_entry_vnd,
                    avg_entry_price_splits: avg_entry_splits,
                    avg_exit_price_vnd: avg_exit_vnd,
                    avg_exit_price_splits: avg_exit_splits,
                    total_buy_cost_vnd: camp.buy_cost_vnd,
                    total_sell_proceeds_vnd: camp.sell_proceeds_vnd,
                    cash_dividends_vnd: cash_divs,
                    total_fee_tax_vnd: camp.fees_tax_vnd,
                    realized_net_pnl_vnd,
                    realized_return_pct,
                    mae_pct,
                    mfe_pct,
                    mfe_r,
                    realized_r,
                    post_exit_20d_mfe_pct: post_20d_mfe,
                    post_exit_40d_mfe_pct: post_40d_mfe,
                    post_exit_resolved_date: post_resolved_dt,
                    entry_medio_keylevel_splits: camp.entry_dp.medio_keylevel_splits,
                    entry_nukida_touch_splits: camp.entry_dp.nukida_touch_line_splits,
                    entry_sma20_splits: camp.entry_dp.sma20_splits,
                    entry_sma50_splits: camp.entry_dp.sma50_splits,
                    mistake_codes: mistake_vec,
                    is_quarantined_rule_violation: is_quarantined,
                    summary_note_vi,
                    legs: camp.legs,
                    realized_partial_pnl_vnd,
                    open_unrealized_pnl_vnd,
                    remaining_qty_nominal,
                    remaining_wac_vnd,
                    peak_unrealized_pnl_vnd,
                    is_round_trip_giveback,
                    is_time_stop_t5_violation,
                    is_cut_flowers_water_weeds: false,
                    is_lucky_quarantine_win,
                    is_administrative_seeded: is_admin_only_seed,
                },
                vsd_lag_protected,
                camp.open_partial_meta,
            )
        };

        for (tx_idx, tx) in sym_txs.iter().enumerate() {
            if let Some(ref mut cur) = active {
                apply_pending_stock_dividends(cur, &tx.trade_date, &mut sym_consumed_stock_divs);
            }
            let dp = match pre_opt {
                Some(pre) => pre.dual_plane_at(&tx.trade_date, tx.price_vnd),
                None => DualPlanePricePoint {
                    trade_date: tx.trade_date.clone(),
                    bar_index_splits: None,
                    bar_timestamp_sec: None,
                    close_splits: None,
                    close_unadjusted: None,
                    split_factor_k: 1.0,
                    price_vnd: tx.price_vnd,
                    price_splits: tx.price_vnd,
                    sma20_splits: None,
                    sma50_splits: None,
                    dist_to_sma20_pct: None,
                    medio_keylevel_splits: None,
                    dist_to_keylevel_pct: None,
                    nukida_touch_line_splits: None,
                    ceiling_price_vnd: None,
                    dist_to_ceiling_pct: None,
                    in_no_mans_land: false,
                    medio_trend: MedioTrendState::Undefined,
                    causal_rr_est: None,
                },
            };
            let (_tx_year, _, _, tx_days) =
                parse_iso_ymd_days(&tx.trade_date).unwrap_or((2026, 1, 1, 0));
            let tx_ts_ms = dp
                .bar_timestamp_sec
                .map(candle_timestamp_ms)
                .unwrap_or(tx_days * 86_400_000);
            let eq_qty = (tx.quantity / dp.split_factor_k.max(1e-6)).max(1e-6);

            let is_buy = matches!(tx.order_side.as_str(), "BUY" | "TRANSFER_IN");
            if is_buy {
                let is_opening_transfer = tx.order_side == "BUY"
                    && tx.fee_vnd == 0.0
                    && policy.opening_date.as_deref() == Some(tx.trade_date.as_str());
                let is_admin_lot = is_opening_transfer || is_admin_buy_tx(tx);
                if is_admin_lot {
                    admin_buy_tx_uids.insert(tx.tx_uid.clone());
                }

                let mut leg_mistakes: BTreeSet<PersonalMistakeCode> = BTreeSet::new();
                if tx.order_side == "BUY" && !is_admin_lot {
                    // `M01_COUNTER_REGIME_BUY`: Buying when Slot Gearbox == 0 (Phase 5 / VNI < SMA50), 9-Ball is 0/3, or Red Guard Change
                    if let Some(mac) = macro_by_date.get(&tx.trade_date)
                        && (mac.slot_gearbox_max == Some(0)
                            || mac.tactical_phase_num == Some(5)
                            || mac.exposure_ceiling_code == "0/3"
                            || mac.guard_change_alert)
                    {
                        leg_mistakes.insert(PersonalMistakeCode::M01CounterRegimeBuy);
                    }

                    // `M02_FOMO_CHASE`: Near ceiling, extended, Native BB v4.1 FOMO Veto / extended TienBaoHoa,
                    // 3-bar >= 2.0*ATR14 exhaustion into HVN, OR directly under Causal Rolling VP60 `nextHVN` (`Causal R:R < 1.2`).
                    // When `vp.valid && vp.next_hvn_above.is_none()` (Open Air breakout above 60d VAH/HVNs),
                    // never penalize fresh Stage-D / Markup breakouts unless genuinely overextended (`> +8.5%` SMA20 or `> +18%` SMA50).
                    let near_ceil = dp.dist_to_ceiling_pct.is_some_and(|dc| dc <= 1.5);
                    let ext_sma20 = dp.dist_to_sma20_pct.is_some_and(|ds| ds > 5.5);
                    let extreme_ext = dp.dist_to_sma20_pct.is_some_and(|ds| ds > 8.5)
                        || dp.sma50_splits.is_some_and(|m50| {
                            m50 > 1e-6 && ((dp.price_splits - m50) / m50) * 100.0 > 18.0
                        });
                    let poor_rr = dp.causal_rr_est.is_some_and(|rr| rr <= 1.0);
                    let vp_opt = pre_opt
                        .zip(dp.bar_index_splits)
                        .map(|(p, bi)| compute_causal_rolling_vp60_at(&p.splits, bi));
                    let vp_is_open_air = vp_opt
                        .as_ref()
                        .is_some_and(|vp| vp.valid && vp.next_hvn_above.is_none());

                    let mut m02_hit = (near_ceil
                        && dp.dist_to_sma20_pct.is_some_and(|ds| ds > 4.0))
                        || extreme_ext
                        || (ext_sma20 && (dp.in_no_mans_land || (!vp_is_open_air && poor_rr)));

                    if let (Some(pre), Some(bi)) = (pre_opt, dp.bar_index_splits) {
                        let atr = pre
                            .atr14
                            .get(bi)
                            .copied()
                            .flatten()
                            .unwrap_or(dp.price_splits * 0.025)
                            .max(1e-6);
                        if let Some(bb) = pre.native_bb.bars.get(bi) {
                            // Refinement #1: `TienBaoHoa` triggers M02 ONLY when chasing extended (`> +4%` above SMA20 or No-Man's Land),
                            // never penalizing quiet 2nd-touch `2A-2` supply dry-up pullbacks at Flip-Zone / POC!
                            if bb.retail_fomo_veto
                                || (bb.bb_status == QmvBbStatus::TienBaoHoa
                                    && (dp.dist_to_sma20_pct.is_some_and(|ds| ds > 4.0)
                                        || dp.in_no_mans_land))
                            {
                                m02_hit = true;
                            }
                        }
                        if bi >= 3
                            && (dp.price_splits - pre.splits[bi - 3].close) >= 2.0 * atr
                            && dp.dist_to_sma20_pct.is_some_and(|ds| ds > 3.5)
                            && (!vp_is_open_air
                                && vp_opt.as_ref().is_none_or(|vp| {
                                    !vp.valid
                                        || vp
                                            .next_hvn_above
                                            .is_some_and(|hvn| hvn <= dp.price_splits + 0.85 * atr)
                                }))
                        {
                            m02_hit = true;
                        }
                        if let Some(ref vp) = vp_opt
                            && vp.valid
                            && let Some(hvn) = vp.next_hvn_above
                            && hvn > dp.price_splits
                        {
                            let flip_z = pre
                                .medio
                                .get(bi)
                                .and_then(|m| m.flip_zone_level)
                                .filter(|&fz| fz > 0.0 && fz < dp.price_splits);
                            let val_z = (vp.val_price > 0.0 && vp.val_price < dp.price_splits)
                                .then_some(vp.val_price);
                            let stop_anchor =
                                flip_z.or(val_z).unwrap_or(pre.splits[bi].low) - 0.5 * atr;
                            let risk = (dp.price_splits - stop_anchor)
                                .max(0.8 * atr)
                                .min(dp.price_splits * 0.06);
                            if ((hvn - dp.price_splits) / risk) < 1.2 {
                                m02_hit = true;
                            }
                        }
                    }
                    if m02_hit {
                        leg_mistakes.insert(PersonalMistakeCode::M02FomoChase);
                    }

                    // `M03_AVERAGING_DOWN_LOSER`: Adding to an open losing position `<= -4%` below SMA20 / SMA50 / Keylevel
                    if let Some(ref cur) = active {
                        let cur_avg_s = if cur.running_wac_splits_live > 1e-6 {
                            cur.running_wac_splits_live
                        } else {
                            cur.buy_splits_weighted_sum / cur.buy_splits_equiv_total.max(1e-6)
                        };
                        let cur_ret_pct = if cur_avg_s > 1e-6 {
                            ((dp.price_splits - cur_avg_s) / cur_avg_s) * 100.0
                        } else {
                            0.0
                        };
                        if cur_ret_pct < -2.0
                            && dp.sma50_splits.is_some_and(|m50| dp.price_splits < m50)
                        {
                            underwater_below_sma50_addon_buys.insert(tx.tx_uid.clone());
                        }
                        if policy.averaging_down_policy != "allowed_with_review" {
                            let below_support =
                                dp.sma20_splits.is_some_and(|m20| dp.price_splits < m20)
                                    || dp.sma50_splits.is_some_and(|m50| dp.price_splits < m50)
                                    || dp
                                        .medio_keylevel_splits
                                        .is_some_and(|kl| dp.price_splits < kl);
                            if cur_ret_pct <= -4.0 && below_support {
                                leg_mistakes.insert(PersonalMistakeCode::M03AveragingDownLoser);
                            }
                        }
                    }

                    // `M06_PREMATURE_FALLING_KNIFE`: Buying in confirmed Downtrend, below `VP60 VAL * 0.985` under SMA50,
                    // OR inside `Node 6–8` (`Breakdown / Redistrib / Markdown`) without Medio `CHoCH`
                    let has_choch = pre_opt
                        .zip(dp.bar_index_splits)
                        .and_then(|(p, i)| p.medio.get(i))
                        .is_some_and(|m| m.pullback_ended_trigger);
                    let mut m06_hit = false;
                    if let (Some(m20), Some(m50)) = (dp.sma20_splits, dp.sma50_splits)
                        && dp.price_splits < m20
                        && m20 < m50
                        && dp.medio_trend == MedioTrendState::Downtrend
                        && !has_choch
                    {
                        m06_hit = true;
                    }
                    if !has_choch {
                        if dp.sma50_splits.is_some_and(|m50| dp.price_splits < m50)
                            && vp_opt.as_ref().is_some_and(|vp| {
                                vp.valid
                                    && vp.val_price > 0.0
                                    && dp.price_splits < vp.val_price * 0.985
                            })
                        {
                            m06_hit = true;
                        }
                        if let (Some(pre), Some(bi)) = (pre_opt, dp.bar_index_splits)
                            && pre.cycle.get(bi).is_some_and(|cy| {
                                matches!(
                                    cy.node,
                                    QmvCycleNode::Node6Breakdown
                                        | QmvCycleNode::Node7Redistrib
                                        | QmvCycleNode::Node8MarkdownPanic
                                )
                            })
                        {
                            m06_hit = true;
                        }
                    }
                    if m06_hit {
                        leg_mistakes.insert(PersonalMistakeCode::M06PrematureFallingKnife);
                    }

                    // `M08_PENNY_BOCUNG_CORP_RISK`: Raw unadjusted price `< 10,000đ` OR Bo cung OR Corporate unsafe
                    let raw_px_check = dp.close_unadjusted.unwrap_or(tx.price_vnd);
                    let is_bo_cung = pre_opt.zip(dp.bar_index_splits).is_some_and(|(p, i)| {
                        i >= 30 && detect_bo_cung_volume_painting(&p.splits[..=i]).0
                    });
                    let corp_unsafe = pre_opt.is_some_and(|p| !p.corporate_safe);
                    if (inst_kind == ForensicInstrumentKind::Equity
                        && raw_px_check > 0.0
                        && raw_px_check < 10_000.0)
                        || is_bo_cung
                        || corp_unsafe
                    {
                        leg_mistakes.insert(PersonalMistakeCode::M08PennyBoCungCorpRisk);
                    }

                    // `M09_OVERSIZED_SINGLE_BET`: Dynamic interpolated `NAV(trade_date)` hard cap (`20% NAV`) on active deployed cost basis or 1-shot `> 85%` of cap
                    let nav_at_t = if !policy.annual_nav_spans_by_year.is_empty()
                        || !policy.annual_nav_by_year.is_empty()
                    {
                        policy.interpolate_nav_at_ymd(&tx.trade_date)
                    } else {
                        default_ref_nav
                    };
                    let max_alloc_at_t = nav_at_t * (policy.max_symbol_allocation_pct / 100.0);
                    let existing_active_cost =
                        active.as_ref().map_or(0.0, |c| c.running_cost_basis_vnd);
                    if existing_active_cost + tx.gross_amount_vnd > max_alloc_at_t * 1.02
                        || (active.is_none() && tx.gross_amount_vnd > max_alloc_at_t * 0.85)
                    {
                        leg_mistakes.insert(PersonalMistakeCode::M09OversizedSingleBet);
                    }

                    // `M10_OVERTRADING_CHURN`: Causal ordinal fill `11+` in the month (`ordinal > 10`); `< 48h` revenge evaluated in Pass 2
                    let ord_in_month = ordinal_fill_by_tx_uid.get(&tx.tx_uid).copied().unwrap_or(0);
                    if ord_in_month > 10 {
                        leg_mistakes.insert(PersonalMistakeCode::M10OvertradingChurn);
                    }
                }

                let leg_total_cost = tx.gross_amount_vnd + tx.fee_vnd + tx.tax_pit_vnd;
                let leg_is_clean = is_admin_lot
                    || leg_mistakes
                        .iter()
                        .all(|m| !m.is_nukida_entry_or_risk_quarantine());
                let leg_vec: Vec<PersonalMistakeCode> = leg_mistakes.iter().copied().collect();
                let leg_dto = RealCampaignLegDto {
                    tx_uid: tx.tx_uid.clone(),
                    trade_date: tx.trade_date.clone(),
                    timestamp_ms: tx_ts_ms,
                    order_side: tx.order_side.clone(),
                    quantity: tx.quantity,
                    price_vnd: tx.price_vnd,
                    price_splits: dp.price_splits,
                    split_factor_k: dp.split_factor_k,
                    gross_amount_vnd: tx.gross_amount_vnd,
                    fee_vnd: tx.fee_vnd,
                    tax_pit_vnd: tx.tax_pit_vnd,
                    dist_to_sma20_pct: dp.dist_to_sma20_pct,
                    medio_keylevel_splits: dp.medio_keylevel_splits,
                    mistake_codes: leg_vec,
                };

                if let Some(ref mut cur) = active {
                    if !is_admin_lot {
                        cur.has_non_admin_buy = true;
                    }
                    let new_q_s = cur.running_qty_splits_live + eq_qty;
                    if new_q_s > 1e-6 {
                        cur.running_wac_splits_live = if cur.running_qty_splits_live > 1e-6 {
                            (cur.running_wac_splits_live * cur.running_qty_splits_live
                                + dp.price_splits * eq_qty)
                                / new_q_s
                        } else {
                            dp.price_splits
                        };
                    }
                    cur.running_qty_splits_live = new_q_s;
                    cur.splits_events
                        .push((tx_days, true, eq_qty, dp.price_splits));
                    cur.running_nominal_qty += tx.quantity;
                    cur.running_cost_basis_vnd += leg_total_cost;
                    cur.total_tracked_buy_cost_vnd += leg_total_cost;
                    if leg_is_clean {
                        cur.compliant_buy_cost_vnd += leg_total_cost;
                    }
                    cur.nominal_shares_held += tx.quantity;
                    cur.total_received_nominal_shares += tx.quantity;
                    cur.qty_splits_equiv += eq_qty;
                    cur.buy_qty_nominal += tx.quantity;
                    cur.buy_cost_vnd += tx.gross_amount_vnd;
                    cur.buy_splits_weighted_sum += dp.price_splits * eq_qty;
                    cur.buy_splits_equiv_total += eq_qty;
                    cur.fees_tax_vnd += tx.fee_vnd + tx.tax_pit_vnd;
                    cur.mistakes.extend(leg_mistakes);
                    cur.legs.push(leg_dto);
                } else {
                    let mut mset = BTreeSet::new();
                    mset.extend(leg_mistakes);
                    let price_s = dp.price_splits;
                    let mut new_camp = ActiveCamp {
                        seeded_from_opening: is_opening_transfer,
                        is_administrative_seeded: is_admin_lot,
                        has_non_admin_buy: !is_admin_lot,
                        entry_date: tx.trade_date.clone(),
                        entry_ts_ms: tx_ts_ms,
                        entry_bar_idx: dp.bar_index_splits,
                        nominal_shares_held: tx.quantity,
                        total_received_nominal_shares: tx.quantity,
                        bonus_shares_applied: 0.0,
                        qty_splits_equiv: eq_qty,
                        running_qty_splits_live: eq_qty,
                        running_wac_splits_live: price_s,
                        splits_events: vec![(tx_days, true, eq_qty, price_s)],
                        running_nominal_qty: tx.quantity,
                        running_cost_basis_vnd: leg_total_cost,
                        realized_partial_pnl_vnd: 0.0,
                        compliant_buy_cost_vnd: if leg_is_clean { leg_total_cost } else { 0.0 },
                        total_tracked_buy_cost_vnd: leg_total_cost,
                        open_partial_meta: OpenPartialSixGapMeta::default(),
                        buy_qty_nominal: tx.quantity,
                        sell_qty_nominal: 0.0,
                        buy_cost_vnd: tx.gross_amount_vnd,
                        buy_splits_weighted_sum: price_s * eq_qty,
                        buy_splits_equiv_total: eq_qty,
                        sell_proceeds_vnd: 0.0,
                        sell_splits_weighted_sum: 0.0,
                        sell_splits_equiv_total: 0.0,
                        fees_tax_vnd: tx.fee_vnd + tx.tax_pit_vnd,
                        entry_dp: dp,
                        mistakes: mset,
                        legs: vec![leg_dto],
                    };
                    apply_pending_stock_dividends(
                        &mut new_camp,
                        &tx.trade_date,
                        &mut sym_consumed_stock_divs,
                    );
                    active = Some(new_camp);
                }
            } else if let Some(mut cur) = active.take() {
                // `SELL` or `TRANSFER_OUT`
                if tx.order_side == "SELL" && cur.running_wac_splits_live > 1e-6 {
                    let sell_gain_pct = ((dp.price_splits - cur.running_wac_splits_live)
                        / cur.running_wac_splits_live)
                        * 100.0;
                    let healthy_above_sma50 = dp.sma50_splits.is_some_and(|m50| {
                        dp.close_splits.unwrap_or(dp.price_splits) >= m50 || dp.price_splits >= m50
                    });
                    if sell_gain_pct >= 3.0 && healthy_above_sma50 {
                        healthy_winner_sells.push(HealthyWinnerSellEvent {
                            sell_days: tx_days,
                            symbol: sym.clone(),
                        });
                    }
                }

                let wac_before = if cur.running_nominal_qty > 1e-6 {
                    cur.running_cost_basis_vnd / cur.running_nominal_qty
                } else {
                    0.0
                };
                let matched_qty = tx.quantity.min(cur.running_nominal_qty);
                let cost_relieved = wac_before * matched_qty;
                let leg_net_proceeds = tx.gross_amount_vnd - tx.fee_vnd - tx.tax_pit_vnd;
                let leg_rz_pnl = leg_net_proceeds - cost_relieved;
                cur.realized_partial_pnl_vnd += leg_rz_pnl;
                let comp_ratio = if cur.total_tracked_buy_cost_vnd > 1.0 {
                    (cur.compliant_buy_cost_vnd / cur.total_tracked_buy_cost_vnd).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                cur.open_partial_meta.compliant_partial_pnl_vnd += leg_rz_pnl * comp_ratio;
                if leg_rz_pnl < 0.0 {
                    cur.open_partial_meta.quarantined_partial_loss_abs_vnd +=
                        (-leg_rz_pnl) * (1.0 - comp_ratio);
                }
                cur.open_partial_meta.realized_sell_fees_tax_vnd += tx.fee_vnd + tx.tax_pit_vnd;
                cur.open_partial_meta.weighted_comp_ratio_num += cost_relieved * comp_ratio;
                cur.open_partial_meta.weighted_comp_ratio_den += cost_relieved;
                cur.running_nominal_qty = (cur.running_nominal_qty - matched_qty).max(0.0);
                cur.running_cost_basis_vnd = (cur.running_cost_basis_vnd - cost_relieved).max(0.0);

                cur.running_qty_splits_live = (cur.running_qty_splits_live - eq_qty).max(0.0);
                cur.splits_events
                    .push((tx_days, false, eq_qty, dp.price_splits));

                cur.nominal_shares_held = (cur.nominal_shares_held - tx.quantity).max(0.0);
                cur.qty_splits_equiv -= eq_qty;
                cur.sell_qty_nominal += tx.quantity;
                cur.sell_proceeds_vnd += tx.gross_amount_vnd;
                cur.sell_splits_weighted_sum += dp.price_splits * eq_qty;
                cur.sell_splits_equiv_total += eq_qty;
                cur.fees_tax_vnd += tx.fee_vnd + tx.tax_pit_vnd;
                cur.legs.push(RealCampaignLegDto {
                    tx_uid: tx.tx_uid.clone(),
                    trade_date: tx.trade_date.clone(),
                    timestamp_ms: tx_ts_ms,
                    order_side: tx.order_side.clone(),
                    quantity: tx.quantity,
                    price_vnd: tx.price_vnd,
                    price_splits: dp.price_splits,
                    split_factor_k: dp.split_factor_k,
                    gross_amount_vnd: tx.gross_amount_vnd,
                    fee_vnd: tx.fee_vnd,
                    tax_pit_vnd: tx.tax_pit_vnd,
                    dist_to_sma20_pct: dp.dist_to_sma20_pct,
                    medio_keylevel_splits: dp.medio_keylevel_splits,
                    mistake_codes: Vec::new(),
                });

                // Check across the entire remaining causal suffix `sym_txs[(tx_idx + 1)..]` whether
                // future sells liquidate shares carried over from `cur` (either `cur.nominal_shares_held`
                // or a pending stock dividend belonging to `cur`, even if an add-on `BUY` occurs in between!).
                let future_txs_consume_carried_shares = {
                    let mut standalone_fut_bal = 0.0_f64;
                    let mut sim_consumed_divs = sym_consumed_stock_divs.clone();
                    let mut consumes_carried = false;
                    for ftx in &sym_txs[(tx_idx + 1)..] {
                        if standalone_fut_bal > 1e-3 {
                            for (di, d) in sym_divs.iter().enumerate() {
                                if d.stock_shares > 0
                                    && !sim_consumed_divs.contains(&di)
                                    && d.ex_or_pay_date.as_str() > tx.trade_date.as_str()
                                    && d.ex_or_pay_date.as_str() <= ftx.trade_date.as_str()
                                {
                                    sim_consumed_divs.insert(di);
                                    standalone_fut_bal += d.stock_shares as f64;
                                }
                            }
                        }
                        if matches!(ftx.order_side.as_str(), "BUY" | "TRANSFER_IN") {
                            standalone_fut_bal += ftx.quantity;
                        } else {
                            standalone_fut_bal -= ftx.quantity;
                            if standalone_fut_bal < -1e-3 {
                                consumes_carried = true;
                                break;
                            }
                        }
                    }
                    consumes_carried
                };

                let nominal_rem_ratio =
                    cur.nominal_shares_held / cur.total_received_nominal_shares.max(1.0);
                let closed_by_nominal =
                    cur.nominal_shares_held <= 1e-3 || nominal_rem_ratio <= 0.01;
                let closed_by_vsd_lag = cur.sell_qty_nominal + 1e-3 >= cur.buy_qty_nominal
                    && current_live_holding_qty + 1e-3 < cur.nominal_shares_held.max(1.0) * 0.5;

                if !future_txs_consume_carried_shares && (closed_by_nominal || closed_by_vsd_lag) {
                    sym_camp_seq += 1;
                    let (closed, vsd_protected, _) = finalize_campaign(
                        cur,
                        sym_camp_seq,
                        Some(tx.trade_date.clone()),
                        Some(tx_ts_ms),
                        dp.bar_index_splits,
                        &mut sym_consumed_stock_divs,
                        &mut sym_consumed_cash_divs,
                    );
                    if vsd_protected {
                        vsd_lag_protected_campaigns.insert(closed.campaign_id.clone());
                    }
                    campaigns.push(closed);
                } else {
                    active = Some(cur);
                }
            }
        }

        if let Some(mut open_cur) = active.take() {
            apply_pending_stock_dividends(&mut open_cur, as_of, &mut sym_consumed_stock_divs);
            sym_camp_seq += 1;
            let (open_camp, _, open_meta) = finalize_campaign(
                open_cur,
                sym_camp_seq,
                None,
                None,
                None,
                &mut sym_consumed_stock_divs,
                &mut sym_consumed_cash_divs,
            );
            open_partial_meta_by_cid.insert(open_camp.campaign_id.clone(), open_meta);
            campaigns.push(open_camp);
        }
    }

    // Reconcile per-symbol closed realized P&L against Doraemon Engine A `contributions.rows`
    // ONLY when `period_start` is valid (`camp.entry_date >= period_start`), the symbol has
    // exactly 1 closed campaign and 0 open campaigns, AND the campaign did NOT close under
    // VSD bonus-share settlement lag (where Engine A lacks unsettled VSD shares and would
    // re-introduce a fake -30% phantom loss!) (`[B2]` × `[B3]`).
    let mut closed_count_by_sym: BTreeMap<String, usize> = BTreeMap::new();
    let mut open_count_by_sym: BTreeMap<String, usize> = BTreeMap::new();
    for c in &campaigns {
        if c.status == "closed" {
            *closed_count_by_sym.entry(c.symbol.clone()).or_insert(0) += 1;
        } else {
            *open_count_by_sym.entry(c.symbol.clone()).or_insert(0) += 1;
        }
    }
    for camp in &mut campaigns {
        if camp.status == "closed"
            && !vsd_lag_protected_campaigns.contains(&camp.campaign_id)
            && let Some(c_row) = contrib_map.get(&camp.symbol)
            && let Some(ref p_start) = c_row.period_start
            && parse_iso_ymd_days(p_start).is_some()
            && camp.entry_date.as_str() >= p_start.as_str()
            && let Some(engine_a_rz) = c_row.realized_pnl_vnd
            && closed_count_by_sym.get(&camp.symbol).copied() == Some(1)
            && open_count_by_sym.get(&camp.symbol).copied().unwrap_or(0) == 0
        {
            // Doraemon `broker_costs` (`engine_a.rs:2391-2400, 2464`) is a signed `pnl_delta`
            // (costs are negative, fee rebates are positive).
            let net_engine_a = engine_a_rz
                + c_row.cash_dividends_vnd.unwrap_or(0.0)
                + c_row.broker_costs_vnd.unwrap_or(0.0);
            if net_engine_a.is_finite() {
                camp.realized_net_pnl_vnd = net_engine_a;
                camp.realized_partial_pnl_vnd = net_engine_a - camp.cash_dividends_vnd;
                if camp.total_buy_cost_vnd > 0.0 {
                    camp.realized_return_pct = (net_engine_a / camp.total_buy_cost_vnd) * 100.0;
                    let one_r_pct = camp
                        .entry_medio_keylevel_splits
                        .filter(|&kl| kl > 0.0 && kl < camp.avg_entry_price_splits)
                        .map(|kl| {
                            (((camp.avg_entry_price_splits - kl) / camp.avg_entry_price_splits)
                                * 100.0)
                                .clamp(3.0, 10.0)
                        })
                        .unwrap_or(7.0);
                    camp.realized_r = (camp.realized_return_pct / one_r_pct).clamp(-5.0, 10.0);
                }
                camp.is_lucky_quarantine_win = camp.status == "closed"
                    && camp.realized_net_pnl_vnd > 0.0
                    && camp
                        .mistake_codes
                        .contains(&PersonalMistakeCode::M06PrematureFallingKnife);
            }
        }
    }

    let attach_pass2_mistake =
        |camp: &mut RealTradeCampaign, leg_idx: Option<usize>, code: PersonalMistakeCode| {
            if let Some(li) = leg_idx
                && let Some(leg) = camp.legs.get_mut(li)
                && !leg.mistake_codes.contains(&code)
            {
                leg.mistake_codes.push(code);
                leg.mistake_codes.sort();
            }
            if !camp.mistake_codes.contains(&code) {
                camp.mistake_codes.push(code);
                camp.mistake_codes.sort();
                camp.is_quarantined_rule_violation = camp
                    .mistake_codes
                    .iter()
                    .any(|m| m.is_nukida_entry_or_risk_quarantine());
                camp.is_lucky_quarantine_win = camp.status == "closed"
                    && camp.realized_net_pnl_vnd > 0.0
                    && camp
                        .mistake_codes
                        .contains(&PersonalMistakeCode::M06PrematureFallingKnife);
                let labels: Vec<&str> = camp.mistake_codes.iter().map(|m| m.title_vi()).collect();
                camp.summary_note_vi = format!(
                    "Chiến dịch {} ({}) phát hiện {} lỗi: {}.",
                    camp.symbol,
                    camp.entry_date,
                    camp.mistake_codes.len(),
                    labels.join(" · ")
                );
            }
        };

    // Note: Historical `M01` is reserved strictly for buying when the Gearbox is locked `0 Slot`
    // (`Phase 5` / `9-Ball 0/3` / `guard_change_alert`); raw concurrent-symbol headcount cap is
    // enforced only in `Pre-Trade Deja-Vu Guard` for prospective new entries so legacy opening seeds,
    // ETFs, core holdings (`MBB/FPT`) and pending-dividend fractional lots never inflate historical `M01`.

    // Pass 2b: Portfolio-wide "Cắt hoa tưới cỏ dại" (`M03_AVERAGING_DOWN_LOSER` + `is_cut_flowers_water_weeds`).
    if !healthy_winner_sells.is_empty() && !underwater_below_sma50_addon_buys.is_empty() {
        for camp in &mut campaigns {
            let mut hit_leg_indices = Vec::new();
            for (li, leg) in camp.legs.iter().enumerate() {
                if !underwater_below_sma50_addon_buys.contains(&leg.tx_uid) {
                    continue;
                }
                let Some((_, _, _, buy_days)) = parse_iso_ymd_days(&leg.trade_date) else {
                    continue;
                };
                if healthy_winner_sells.iter().any(|ev| {
                    !ev.symbol.eq_ignore_ascii_case(&camp.symbol)
                        && ev.sell_days <= buy_days
                        && buy_days <= ev.sell_days + 3
                }) {
                    hit_leg_indices.push(li);
                }
            }
            if !hit_leg_indices.is_empty() {
                camp.is_cut_flowers_water_weeds = true;
                for li in hit_leg_indices {
                    attach_pass2_mistake(
                        camp,
                        Some(li),
                        PersonalMistakeCode::M03AveragingDownLoser,
                    );
                }
            }
        }
    }

    // Pass 2c (`[B4]` + `< 48h` same-symbol & cross-symbol revenge trade):
    let mut global_big_loss_days: BTreeMap<i64, Vec<(String, String)>> = BTreeMap::new();
    let mut same_sym_impulsive_exits: BTreeMap<String, Vec<(i64, String)>> = BTreeMap::new();
    for c in &campaigns {
        if c.status == "closed"
            && let Some(ref ex_dt) = c.exit_date
            && let Some((_, _, _, ex_days)) = parse_iso_ymd_days(ex_dt)
        {
            if c.realized_return_pct <= -4.5 || c.realized_net_pnl_vnd <= -15_000_000.0 {
                global_big_loss_days
                    .entry(ex_days)
                    .or_default()
                    .push((c.symbol.clone(), c.campaign_id.clone()));
            }
            if c.realized_net_pnl_vnd < 0.0
                || c.mistake_codes
                    .contains(&PersonalMistakeCode::M05DispositionEarlyExit)
                || (c.realized_return_pct > 0.0
                    && c.realized_return_pct <= 8.5
                    && c.holding_bars <= 15)
            {
                same_sym_impulsive_exits
                    .entry(c.symbol.clone())
                    .or_default()
                    .push((ex_days, c.campaign_id.clone()));
            }
        }
    }
    if !global_big_loss_days.is_empty() || !same_sym_impulsive_exits.is_empty() {
        for camp in &mut campaigns {
            let mut revenge_legs = Vec::new();
            for (li, leg) in camp.legs.iter().enumerate() {
                if leg.order_side != "BUY" || admin_buy_tx_uids.contains(&leg.tx_uid) {
                    continue;
                }
                let Some((_, _, _, tx_days)) = parse_iso_ymd_days(&leg.trade_date) else {
                    continue;
                };
                let cross_48h_revenge = [tx_days - 2, tx_days - 1].into_iter().any(|d_prev| {
                    global_big_loss_days.get(&d_prev).is_some_and(|losses| {
                        losses.iter().any(|(_, cid)| cid != &camp.campaign_id)
                    })
                });
                let same_day_cross_revenge =
                    global_big_loss_days.get(&tx_days).is_some_and(|losses| {
                        losses.iter().any(|(lsym, cid)| {
                            cid != &camp.campaign_id && !lsym.eq_ignore_ascii_case(&camp.symbol)
                        })
                    });
                let same_sym_48h_reentry =
                    same_sym_impulsive_exits
                        .get(&camp.symbol)
                        .is_some_and(|exits| {
                            exits.iter().any(|(ex_d, cid)| {
                                cid != &camp.campaign_id && tx_days > *ex_d && tx_days <= *ex_d + 2
                            })
                        });
                if cross_48h_revenge || same_day_cross_revenge || same_sym_48h_reentry {
                    revenge_legs.push(li);
                }
            }
            for li in revenge_legs {
                attach_pass2_mistake(camp, Some(li), PersonalMistakeCode::M10OvertradingChurn);
            }
        }
    }

    campaigns.sort_by(|a, b| {
        b.entry_date
            .cmp(&a.entry_date)
            .then_with(|| a.symbol.cmp(&b.symbol))
    });

    // Build Nukida Quarantine Stats Report (`compute_nukida_quarantined_journal_stats`)
    let mut nukida_records = Vec::with_capacity(campaigns.len());
    for (i, c) in campaigns.iter().enumerate() {
        if c.status != "closed" {
            continue;
        }
        let reason = c
            .mistake_codes
            .iter()
            .map(|m| m.code())
            .collect::<Vec<_>>()
            .join(",");
        nukida_records.push(NukidaFactorAuditRecord {
            trade_id: (i + 1) as u64,
            ticker: c.canonical_ticker.clone(),
            entry_trigger: NukidaEntryTriggerKind::MarketClose,
            internal_factors_mask: if c.is_quarantined_rule_violation {
                0b000_0011
            } else {
                0b001_1111
            },
            external_factors_mask: if c.is_quarantined_rule_violation {
                0b00_0001
            } else {
                0b00_1111
            },
            mfe_max_r_before_sl: c.mfe_r,
            realized_r: c.realized_r,
            net_pnl: c.realized_net_pnl_vnd,
            is_rule_violation_quarantined: c.is_quarantined_rule_violation,
            violation_reason: reason,
            updated_at_ms: c.exit_timestamp_ms.unwrap_or(c.entry_timestamp_ms),
        });
    }
    let nukida_quarantine_stats = compute_nukida_quarantined_journal_stats(&nukida_records);

    // Aggregate per-mistake buckets (`M01..M10`)
    let mut mistake_buckets: Vec<MistakeSummaryBucketDto> = Vec::new();
    let mut total_missed_upside_m05_vnd = 0.0_f64;

    for code in PersonalMistakeCode::ALL {
        let matched: Vec<&RealTradeCampaign> = campaigns
            .iter()
            .filter(|c| c.mistake_codes.contains(&code))
            .collect();
        if matched.is_empty() {
            continue;
        }
        let mut losing_cnt = 0usize;
        let mut damage_vnd = 0.0_f64;
        for c in &matched {
            if code == PersonalMistakeCode::M05DispositionEarlyExit {
                let missed_pct = c.post_exit_40d_mfe_pct.unwrap_or(20.0).max(0.0);
                let missed_vnd = c.total_buy_cost_vnd * (missed_pct / 100.0) * 0.5;
                damage_vnd += missed_vnd;
                total_missed_upside_m05_vnd += missed_vnd;
                losing_cnt += 1;
            } else if c.realized_net_pnl_vnd < 0.0 {
                losing_cnt += 1;
                damage_vnd += c.realized_net_pnl_vnd.abs();
            }
        }
        let latest = matched.first().copied();
        mistake_buckets.push(MistakeSummaryBucketDto {
            mistake_code: code,
            short_code: code.short_code().to_owned(),
            title_vi: code.title_vi().to_owned(),
            campaign_count: matched.len(),
            losing_count: losing_cnt,
            loss_rate_pct: (losing_cnt as f64 / matched.len() as f64) * 100.0,
            financial_damage_vnd: damage_vnd,
            most_recent_symbol: latest.map(|c| c.symbol.clone()),
            most_recent_date: latest.map(|c| {
                if code == PersonalMistakeCode::M05DispositionEarlyExit {
                    c.exit_date.clone().unwrap_or_else(|| c.entry_date.clone())
                } else {
                    c.entry_date.clone()
                }
            }),
            coaching_remedy_vi: code.coaching_remedy_vi().to_owned(),
        });
    }
    mistake_buckets.sort_by(|a, b| {
        b.financial_damage_vnd
            .total_cmp(&a.financial_damage_vnd)
            .then_with(|| b.campaign_count.cmp(&a.campaign_count))
    });

    // Annual `2021..2026` discipline breakdown
    let as_of_year = parse_iso_ymd_days(as_of).map_or(2026, |(y, _, _, _)| y);
    let mut annual_breakdown = Vec::new();
    for yr in 2021..=as_of_year.clamp(2021, 2035) {
        let yr_prefix = format!("{yr:04}");
        let yr_camps: Vec<&RealTradeCampaign> = campaigns
            .iter()
            .filter(|c| {
                let ref_dt = c.exit_date.as_deref().unwrap_or(&c.entry_date);
                ref_dt.starts_with(&yr_prefix)
            })
            .collect();
        let camp_cnt = yr_camps.len();
        let quar_cnt = yr_camps
            .iter()
            .filter(|c| c.is_quarantined_rule_violation)
            .count();
        let comp_cnt = camp_cnt.saturating_sub(quar_cnt);
        let comp_rate = if camp_cnt > 0 {
            (comp_cnt as f64 / camp_cnt as f64) * 100.0
        } else {
            100.0
        };
        let mut rz_pnl = 0.0_f64;
        let mut valid_pnl = 0.0_f64;
        let mut leak_vnd = 0.0_f64;
        let mut fee_tax = 0.0_f64;
        let mut code_freq: BTreeMap<PersonalMistakeCode, (usize, f64)> = BTreeMap::new();

        for c in &yr_camps {
            fee_tax += c.total_fee_tax_vnd;
            if c.status == "closed" {
                rz_pnl += c.realized_net_pnl_vnd;
                if c.is_quarantined_rule_violation {
                    if c.realized_net_pnl_vnd < 0.0 {
                        leak_vnd += c.realized_net_pnl_vnd.abs();
                    }
                } else {
                    valid_pnl += c.realized_net_pnl_vnd;
                }
            }
            for &mc in &c.mistake_codes {
                let ent = code_freq.entry(mc).or_insert((0, 0.0));
                ent.0 += 1;
                if c.realized_net_pnl_vnd < 0.0 {
                    ent.1 += c.realized_net_pnl_vnd.abs();
                }
            }
        }
        let top_mc = code_freq
            .into_iter()
            .max_by(|a, b| a.1.1.total_cmp(&b.1.1).then_with(|| a.1.0.cmp(&b.1.0)))
            .map(|(k, _)| k);

        annual_breakdown.push(AnnualDisciplineBreakdownDto {
            year: yr,
            campaign_count: camp_cnt,
            compliant_campaign_count: comp_cnt,
            quarantined_campaign_count: quar_cnt,
            compliance_rate_pct: comp_rate,
            realized_net_pnl_vnd: rz_pnl,
            valid_method_pnl_vnd: valid_pnl,
            discipline_leak_cost_vnd: leak_vnd,
            fee_and_tax_drag_vnd: fee_tax,
            top_mistake_code: top_mc,
        });
    }

    let closed_cnt = campaigns.iter().filter(|c| c.status == "closed").count();
    let open_cnt = campaigns.len().saturating_sub(closed_cnt);
    let closed_rz_pnl: f64 = campaigns
        .iter()
        .filter(|c| c.status == "closed")
        .map(|c| c.realized_net_pnl_vnd)
        .sum();
    let open_partial_rz_pnl: f64 = campaigns
        .iter()
        .filter(|c| c.status == "open" && c.total_sell_qty_nominal > 0.0)
        .map(|c| c.realized_partial_pnl_vnd + c.cash_dividends_vnd)
        .sum();
    let total_rz_pnl = closed_rz_pnl + open_partial_rz_pnl;
    let total_fee_tax: f64 = campaigns.iter().map(|c| c.total_fee_tax_vnd).sum();
    let eval_campaigns: Vec<&RealTradeCampaign> = campaigns
        .iter()
        .filter(|c| !c.is_administrative_seeded)
        .collect();
    let compliant_total = eval_campaigns
        .iter()
        .filter(|c| !c.is_quarantined_rule_violation)
        .count();
    let overall_comp_pct = if eval_campaigns.is_empty() {
        100.0
    } else {
        (compliant_total as f64 / eval_campaigns.len() as f64) * 100.0
    };

    let improvement_trend_vi = {
        let active_yrs: Vec<&AnnualDisciplineBreakdownDto> = annual_breakdown
            .iter()
            .filter(|y| y.campaign_count > 0)
            .collect();
        if active_yrs.len() >= 2 {
            let first = active_yrs.first().unwrap();
            let last = active_yrs.last().unwrap();
            format!(
                "Tỷ lệ tuân thủ quy tắc cải thiện từ {:.0}% (năm {}) lên {:.0}% (năm {}); tổng học phí rò rỉ kỷ luật {:.1} triệu VND.",
                first.compliance_rate_pct,
                first.year,
                last.compliance_rate_pct,
                last.year,
                nukida_quarantine_stats.discipline_leak_cost_abs / 1_000_000.0
            )
        } else if let Some(top1) = mistake_buckets.first() {
            format!(
                "Tật cần ưu tiên sửa số 1: `{}` ({} chiến dịch · thiệt hại {:.1} triệu VND).",
                top1.title_vi,
                top1.campaign_count,
                top1.financial_damage_vnd / 1_000_000.0
            )
        } else {
            "Chưa ghi nhận vi phạm kỷ luật trọng yếu trong mẫu giao dịch hiện tại.".to_owned()
        }
    };

    let open_partial_meta_tuples: BTreeMap<String, (f64, f64, f64, f64, f64)> =
        open_partial_meta_by_cid
            .into_iter()
            .map(|(k, m)| {
                (
                    k,
                    (
                        m.compliant_partial_pnl_vnd,
                        m.quarantined_partial_loss_abs_vnd,
                        m.realized_sell_fees_tax_vnd,
                        m.weighted_comp_ratio_num,
                        m.weighted_comp_ratio_den,
                    ),
                )
            })
            .collect();

    let six_gap_attribution = Some(compute_six_gap_attribution(
        &campaigns,
        &open_partial_meta_tuples,
        &raw_series_map,
        cutoff_days,
        policy,
        total_rz_pnl,
        nukida_quarantine_stats.discipline_leak_cost_abs,
        total_missed_upside_m05_vnd,
        as_of_year.clamp(2021, 2035),
    ));

    let fingerprint = UserMistakeFingerprintDto {
        as_of: as_of.to_owned(),
        total_equity_campaigns: campaigns.len(),
        closed_campaigns_count: closed_cnt,
        open_campaigns_count: open_cnt,
        cw_campaigns_excluded,
        cw_realized_pnl_vnd,
        total_realized_net_pnl_vnd: total_rz_pnl,
        total_discipline_leak_vnd: nukida_quarantine_stats.discipline_leak_cost_abs,
        total_missed_upside_m05_vnd,
        total_fee_and_tax_vnd: total_fee_tax,
        overall_compliance_rate_pct: overall_comp_pct,
        nukida_quarantine_stats,
        top_mistakes: mistake_buckets,
        annual_breakdown,
        improvement_trend_vi,
    };

    PersonalForensicsFullReport {
        as_of: as_of.to_owned(),
        fingerprint,
        campaigns,
        six_gap_attribution,
    }
}

/// Decomposes the exact `VND` delta between `2021–2026` Real Realized Equity P&L (including
/// realized partial profit-taking + cash dividends on multi-year `open` campaigns) and the
/// frictionless disciplined `1/3 – 1/3 – 1/3` System Reference into 6 causal buckets (`G1..G6`).
fn causal_candles_up_to(candles: &[Candle], cutoff_days: i64) -> std::borrow::Cow<'_, [Candle]> {
    let is_sorted = candles
        .windows(2)
        .all(|w| candle_civil_days(w[0].timestamp) <= candle_civil_days(w[1].timestamp));
    if is_sorted {
        let end = candles.partition_point(|c| candle_civil_days(c.timestamp) <= cutoff_days);
        std::borrow::Cow::Borrowed(&candles[..end])
    } else {
        std::borrow::Cow::Owned(
            candles
                .iter()
                .filter(|c| candle_civil_days(c.timestamp) <= cutoff_days)
                .cloned()
                .collect(),
        )
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn compute_six_gap_attribution(
    campaigns: &[RealTradeCampaign],
    open_partial_meta: &BTreeMap<String, (f64, f64, f64, f64, f64)>,
    raw_series_map: &BTreeMap<String, &ForensicSymbolMarketSeries>,
    cutoff_days: i64,
    policy: &ForensicAdvisorPolicy,
    real_realized_net_pnl_vnd: f64,
    quarantined_leak_abs_vnd: f64,
    missed_upside_m05_abs_vnd: f64,
    end_year: i32,
) -> SixGapAttributionDto {
    let close_unadj_at = |ms: &ForensicSymbolMarketSeries, trade_date: &str| -> Option<f64> {
        let target_days = parse_iso_ymd_days(trade_date).map_or(i64::MAX, |(_, _, _, d)| d);
        let unadj = causal_candles_up_to(&ms.unadjusted_candles, cutoff_days);
        find_causal_bar_at_or_before(&unadj, target_days)
            .map(|i| unadj[i].close)
            .filter(|&px| px > 1.0)
    };
    let ref_nav = policy.reference_nav_vnd.max(100_000_000.0);
    let max_alloc_vnd = ref_nav * (policy.max_symbol_allocation_pct / 100.0);
    let base_tranche_vnd =
        (max_alloc_vnd * policy.staged_order_fraction.clamp(0.15, 1.0)).max(10_000_000.0);

    let closed_camps: Vec<&RealTradeCampaign> =
        campaigns.iter().filter(|c| c.status == "closed").collect();
    let open_partial_camps: Vec<&RealTradeCampaign> = campaigns
        .iter()
        .filter(|c| c.status == "open" && c.total_sell_qty_nominal > 0.0)
        .collect();

    // G1: Quarantined Entry & Stop-Loss Violations (`M01..M04, M06..M10`)
    let mut g1_affected = closed_camps
        .iter()
        .filter(|c| c.is_quarantined_rule_violation && c.realized_net_pnl_vnd < 0.0)
        .count();
    let mut extra_open_quarantined_leak_abs = 0.0_f64;

    // G2: Disposition Early-Exit Missed Upside (`M05`)
    let g2_affected = campaigns
        .iter()
        .filter(|c| {
            c.mistake_codes
                .contains(&PersonalMistakeCode::M05DispositionEarlyExit)
        })
        .count();
    let g2_impact_vnd = -missed_upside_m05_abs_vnd.max(0.0);

    // G3 (Fees, Tax & Execution Slippage), G4 (T+2.5 Settlement & Limit-Lock Drag),
    // G5 (100-Share Board-Lot & Split Residuals), and Disciplined System Benchmark P&L
    let mut g3_fee_tax_plus_slip_abs = 0.0_f64;
    let mut g3_affected = 0_usize;
    let mut g4_t25_floor_drag_abs = 0.0_f64;
    let mut g4_affected = 0_usize;
    let mut g5_lot_split_drag_abs = 0.0_f64;
    let mut g5_affected = 0_usize;
    let mut g6_affected = 0_usize;
    let mut system_benchmark_pnl_vnd = 0.0_f64;

    // VSD settlement cutover `2022-08-29` (`T+3` before, `T+2` on/after)
    let cutover_2022_08_29 = days_from_civil(2022, 8, 29);

    for c in &closed_camps {
        // 1. G3: Direct fees + PIT sell tax + causal execution slippage vs session close reference
        let mut camp_slip_vnd = 0.0_f64;
        let ms_opt = raw_series_map.get(&c.symbol).copied();
        for leg in &c.legs {
            if let Some(ms) = ms_opt
                && let Some(close_ref) = close_unadj_at(ms, &leg.trade_date)
            {
                let raw_adverse = if leg.order_side == "BUY" {
                    (leg.price_vnd - close_ref).max(0.0) * leg.quantity * 0.25
                } else if leg.order_side == "SELL" {
                    (close_ref - leg.price_vnd).max(0.0) * leg.quantity * 0.25
                } else {
                    0.0
                };
                camp_slip_vnd += raw_adverse.min(leg.gross_amount_vnd * 0.012);
            }
        }
        let camp_g3_abs = c.total_fee_tax_vnd.max(0.0) + camp_slip_vnd;
        if camp_g3_abs > 1.0 {
            g3_fee_tax_plus_slip_abs += camp_g3_abs;
            g3_affected += 1;
        }

        // 2. G4: T+2.5 settlement lockup & floor-lock drag on compliant campaigns
        let mut camp_g4_abs = 0.0_f64;
        if !c.is_quarantined_rule_violation
            && c.realized_net_pnl_vnd < 0.0
            && let Some(ms) = ms_opt
            && let Some((_, _, _, entry_days)) = parse_iso_ymd_days(&c.entry_date)
        {
            let splits = causal_candles_up_to(&ms.splits_candles, cutoff_days);
            if let Some(e_idx) = find_causal_bar_at_or_before(&splits, entry_days) {
                let lock_bars = if entry_days < cutover_2022_08_29 {
                    3_usize
                } else {
                    2_usize
                };
                let unlock_idx = (e_idx + lock_bars).min(splits.len().saturating_sub(1));
                let stop_splits = c
                    .entry_medio_keylevel_splits
                    .filter(|&kl| kl > 0.0 && kl < c.avg_entry_price_splits)
                    .unwrap_or(c.avg_entry_price_splits * 0.94);
                let broke_during_t25 = (e_idx + 1..=unlock_idx)
                    .any(|k| splits.get(k).is_some_and(|b| b.close < stop_splits));
                let lim_pct = match ms.exchange.as_str() {
                    "UPCOM" => 0.14,
                    "HNX" => 0.095,
                    _ => 0.067,
                };
                let hit_floor_lock = (e_idx + 1..=unlock_idx + 1).any(|k| {
                    k > 0
                        && splits
                            .get(k)
                            .zip(splits.get(k - 1))
                            .is_some_and(|(cur, prev)| {
                                prev.close > 0.0
                                    && (cur.close - prev.close) / prev.close <= -lim_pct
                                    && (cur.close - cur.low).abs() <= prev.close * 0.002
                            })
                });
                if broke_during_t25 || hit_floor_lock {
                    let unlock_px = splits[unlock_idx].close;
                    if unlock_px < stop_splits && c.avg_entry_price_splits > 1.0 {
                        let extra_ratio =
                            ((stop_splits - unlock_px) / c.avg_entry_price_splits).clamp(0.0, 0.25);
                        camp_g4_abs =
                            (c.total_buy_cost_vnd * extra_ratio).min(c.realized_net_pnl_vnd.abs());
                        if camp_g4_abs > 1.0 {
                            g4_t25_floor_drag_abs += camp_g4_abs;
                            g4_affected += 1;
                        }
                    }
                }
            }
        }

        // 3. G5: 100-share board-lot uninvested cash drag + odd-lot split/stock-dividend residuals
        let mut camp_g5_abs = 0.0_f64;
        if c.avg_entry_price_vnd > 1.0 {
            let ideal_shares = base_tranche_vnd / c.avg_entry_price_vnd;
            let rounded_shares = (ideal_shares / 100.0).floor() * 100.0;
            let uninvested_lot_cash = ((ideal_shares - rounded_shares).max(0.0)
                * c.avg_entry_price_vnd)
                .min(99.0 * c.avg_entry_price_vnd);
            if c.realized_return_pct > 0.0 {
                camp_g5_abs += uninvested_lot_cash * (c.realized_return_pct / 100.0);
            }
            let odd_rem = c.total_sell_qty_nominal.rem_euclid(100.0);
            let split_shifted = c.legs.iter().any(|l| {
                (l.split_factor_k - 1.0).abs() > 0.02 || l.quantity.rem_euclid(100.0) > 0.5
            });
            if odd_rem > 0.5 || split_shifted {
                let eff_odd_qty = if odd_rem > 0.5 { odd_rem } else { 50.0 };
                camp_g5_abs +=
                    eff_odd_qty * c.avg_exit_price_vnd.unwrap_or(c.avg_entry_price_vnd) * 0.018;
            }
            if camp_g5_abs > 1.0 {
                g5_lot_split_drag_abs += camp_g5_abs;
                g5_affected += 1;
            }
        }

        // 4. Disciplined Frictionless `1/3 – 1/3 – 1/3` System Reference P&L on compliant setups
        //    (quarantined rule-violation campaigns are vetoed => `0 VND` in System Benchmark)
        if !c.is_quarantined_rule_violation {
            let camp_m05_vnd = if c
                .mistake_codes
                .contains(&PersonalMistakeCode::M05DispositionEarlyExit)
            {
                let missed_pct = c.post_exit_40d_mfe_pct.unwrap_or(20.0).max(0.0);
                c.total_buy_cost_vnd * (missed_pct / 100.0) * 0.5
            } else {
                0.0
            };
            let ideal_at_actual_size =
                c.realized_net_pnl_vnd + camp_g3_abs + camp_g4_abs + camp_g5_abs + camp_m05_vnd;
            let tranches_unlocked = if c.mfe_pct >= 6.0 {
                3.0
            } else if c.mfe_pct >= 2.5 {
                2.0
            } else {
                1.0
            };
            let target_model_cost = (base_tranche_vnd * tranches_unlocked).min(max_alloc_vnd);
            let size_ratio = if c.total_buy_cost_vnd > 1.0 {
                (target_model_cost / c.total_buy_cost_vnd).clamp(0.25, 4.0)
            } else {
                1.0
            };
            if (size_ratio - 1.0).abs() > 0.08 {
                g6_affected += 1;
            }
            system_benchmark_pnl_vnd += ideal_at_actual_size * size_ratio;
        } else if c.realized_net_pnl_vnd > 0.0 {
            g6_affected += 1;
        }
    }

    // Symmetrically include realized partial sales + cash dividends from multi-year `open` campaigns
    // (`MBB`, `FPT`, `BID`, `VCB`) using causal pre-sale leg compliance (Refinement #2: a late 2026
    // add-on buy never retroactively erases 2023–2024 compliant partial profit-taking from System Benchmark!).
    for c in &open_partial_camps {
        let (comp_partial_pnl, quar_partial_loss_abs, sell_fees_tax, comp_num, comp_den) =
            open_partial_meta
                .get(&c.campaign_id)
                .copied()
                .unwrap_or_else(|| {
                    if !c.is_quarantined_rule_violation {
                        (c.realized_partial_pnl_vnd, 0.0, 0.0, 1.0, 1.0)
                    } else {
                        (0.0, (-c.realized_partial_pnl_vnd).max(0.0), 0.0, 0.0, 1.0)
                    }
                });
        let mut sell_slip_vnd = 0.0_f64;
        if let Some(&ms) = raw_series_map.get(&c.symbol) {
            for leg in &c.legs {
                if leg.order_side == "SELL"
                    && let Some(close_ref) = close_unadj_at(ms, &leg.trade_date)
                {
                    let raw_adverse = (close_ref - leg.price_vnd).max(0.0) * leg.quantity * 0.25;
                    sell_slip_vnd += raw_adverse.min(leg.gross_amount_vnd * 0.012);
                }
            }
        }
        let open_g3_abs = sell_fees_tax.max(0.0) + sell_slip_vnd;
        if open_g3_abs > 1.0 {
            g3_fee_tax_plus_slip_abs += open_g3_abs;
            g3_affected += 1;
        }
        if quar_partial_loss_abs > 1.0 {
            extra_open_quarantined_leak_abs += quar_partial_loss_abs;
            g1_affected += 1;
        }
        let avg_comp_ratio = if comp_den > 1.0 {
            (comp_num / comp_den).clamp(0.0, 1.0)
        } else if !c.is_quarantined_rule_violation {
            1.0
        } else {
            0.0
        };
        if avg_comp_ratio > 0.01 {
            let compliant_open_ideal =
                comp_partial_pnl + (c.cash_dividends_vnd + open_g3_abs) * avg_comp_ratio;
            if compliant_open_ideal > 0.0 {
                let tranches_unlocked = if c.mfe_pct >= 6.0 {
                    3.0
                } else if c.mfe_pct >= 2.5 {
                    2.0
                } else {
                    1.0
                };
                let target_model_cost = (base_tranche_vnd * tranches_unlocked).min(max_alloc_vnd);
                let sold_cost_basis = (c.total_buy_cost_vnd
                    - c.remaining_qty_nominal * c.remaining_wac_vnd)
                    .max(base_tranche_vnd);
                let size_ratio = (target_model_cost / sold_cost_basis).clamp(0.25, 4.0);
                if (size_ratio - 1.0).abs() > 0.08 {
                    g6_affected += 1;
                }
                system_benchmark_pnl_vnd += compliant_open_ideal * size_ratio;
            }
        } else if c.realized_partial_pnl_vnd + c.cash_dividends_vnd > 0.0 {
            g6_affected += 1;
        }
    }

    let g1_impact_vnd = -(quarantined_leak_abs_vnd.max(0.0) + extra_open_quarantined_leak_abs);
    let g3_impact_vnd = -g3_fee_tax_plus_slip_abs;
    let g4_impact_vnd = -g4_t25_floor_drag_abs;
    let g5_impact_vnd = -g5_lot_split_drag_abs;
    let total_gap_vnd = real_realized_net_pnl_vnd - system_benchmark_pnl_vnd;
    let g6_impact_vnd = total_gap_vnd
        - (g1_impact_vnd + g2_impact_vnd + g3_impact_vnd + g4_impact_vnd + g5_impact_vnd);

    let raw_impacts = [
        g1_impact_vnd,
        g2_impact_vnd,
        g3_impact_vnd,
        g4_impact_vnd,
        g5_impact_vnd,
        g6_impact_vnd,
    ];
    let abs_total: f64 = raw_impacts.iter().map(|v| v.abs()).sum();
    let share_pct = |v: f64| -> f64 {
        if abs_total > 1.0e-6 {
            (v.abs() / abs_total) * 100.0
        } else {
            0.0
        }
    };

    let buckets = vec![
        SixGapBucketDto {
            gap_id: "G1_DISCIPLINE_QUARANTINE".to_owned(),
            short_code: "G1".to_owned(),
            title_vi: "Rò rỉ Kỷ luật Vào lệnh & Cắt lỗ (Quarantined M01..M04, M06..M10)".to_owned(),
            impact_vnd: g1_impact_vnd,
            share_of_total_gap_pct: share_pct(g1_impact_vnd),
            affected_campaigns: g1_affected,
            note_vi: "Tổng thiệt hại từ các chiến dịch vi phạm quy tắc gốc đã bị cách ly theo Điều 8 Hiến pháp.".to_owned(),
        },
        SixGapBucketDto {
            gap_id: "G2_M05_EARLY_EXIT".to_owned(),
            short_code: "G2".to_owned(),
            title_vi: "Rò rỉ Điểm Chốt lời Sớm (M05 Disposition Early Exit)".to_owned(),
            impact_vnd: g2_impact_vnd,
            share_of_total_gap_pct: share_pct(g2_impact_vnd),
            affected_campaigns: g2_affected,
            note_vi: "Phần lợi nhuận bỏ lỡ do bán non cảm tính trên các lệnh đúng xu hướng so với quy tắc nuôi sóng 50% theo SMA20/SMA50.".to_owned(),
        },
        SixGapBucketDto {
            gap_id: "G3_FEES_TAX_SLIPPAGE".to_owned(),
            short_code: "G3".to_owned(),
            title_vi: "Ma sát Phí, Thuế & Trượt giá Khớp lệnh (Fees, Tax & Execution Slippage)".to_owned(),
            impact_vnd: g3_impact_vnd,
            share_of_total_gap_pct: share_pct(g3_impact_vnd),
            affected_campaigns: g3_affected,
            note_vi: "Tổng phí mua 0.15%, thuế+phí bán 0.25% và chênh lệch giá khớp thực tế so với giá đóng cửa tham chiếu.".to_owned(),
        },
        SixGapBucketDto {
            gap_id: "G4_T25_SETTLEMENT_LIMIT_LOCK".to_owned(),
            short_code: "G4".to_owned(),
            title_vi: "Độ trễ Thanh toán T+2.5 & Tắc Thanh khoản Trần/Sàn (Settlement & Limit-Lock Drag)".to_owned(),
            impact_vnd: g4_impact_vnd,
            share_of_total_gap_pct: share_pct(g4_impact_vnd),
            affected_campaigns: g4_affected,
            note_vi: "Thiệt hại phát sinh trên các phiên gãy hỗ trợ khi hàng chưa về tài khoản hoặc phiên khóa sàn trắng bên mua.".to_owned(),
        },
        SixGapBucketDto {
            gap_id: "G5_BOARD_LOT_SPLIT_RESIDUALS".to_owned(),
            short_code: "G5".to_owned(),
            title_vi: "Làm tròn Lô chẵn 100 CP & Nhiễu Chia tách/Cổ tức (Board-Lot & Split Residuals)".to_owned(),
            impact_vnd: g5_impact_vnd,
            share_of_total_gap_pct: share_pct(g5_impact_vnd),
            affected_campaigns: g5_affected,
            note_vi: "Phần vốn lẻ không chia hết cho lô 100 CP và chiết khấu cổ phiếu lẻ sau chia tách / cổ tức.".to_owned(),
        },
        SixGapBucketDto {
            gap_id: "G6_SIZING_CASH_UTILIZATION".to_owned(),
            short_code: "G6".to_owned(),
            title_vi: "Khác biệt Phân bổ Vốn & Tỷ trọng Tiền mặt (Sizing & Cash Utilization Delta)".to_owned(),
            impact_vnd: g6_impact_vnd,
            share_of_total_gap_pct: share_pct(g6_impact_vnd),
            affected_campaigns: g6_affected,
            note_vi: "Phần chênh lệch còn lại do đi vốn thực tế khác tỷ trọng chuẩn 1/3 – 1/3 – 1/3 của mô hình.".to_owned(),
        },
    ];

    SixGapAttributionDto {
        period_label: format!("2021–{end_year}"),
        reference_initial_capital_vnd: ref_nav,
        real_realized_net_pnl_vnd,
        system_disciplined_benchmark_pnl_vnd: system_benchmark_pnl_vnd,
        total_gap_real_minus_system_vnd: total_gap_vnd,
        buckets,
    }
}

/// Converts closed `RealTradeCampaign`s into `ClosedTrade`s + `quarantined_ids` for head-to-head
/// comparison in `sumi_compare_with_user` and `Human vs. Sumi Agent Arena`.
#[must_use]
pub fn campaigns_to_arena_closed_trades(
    campaigns: &[RealTradeCampaign],
    symbol_filter: Option<&str>,
) -> (Vec<ClosedTrade>, BTreeSet<u64>) {
    let sym_clean = symbol_filter
        .map(|s| {
            s.trim()
                .split(':')
                .next_back()
                .unwrap_or(s)
                .trim()
                .to_ascii_uppercase()
        })
        .filter(|s| !s.is_empty());

    let mut trades = Vec::new();
    let mut quarantined = BTreeSet::new();

    for (idx, c) in campaigns.iter().enumerate() {
        if c.status != "closed" {
            continue;
        }
        if let Some(ref sf) = sym_clean
            && !c.symbol.eq_ignore_ascii_case(sf)
        {
            continue;
        }
        let tid = (idx + 1) as u64;
        if c.is_quarantined_rule_violation {
            quarantined.insert(tid);
        }
        let entry_sec = c.entry_timestamp_ms.div_euclid(1_000);
        let exit_sec = c
            .exit_timestamp_ms
            .unwrap_or(c.entry_timestamp_ms)
            .div_euclid(1_000);
        let qty = c.total_buy_qty_nominal.max(100.0);
        let exit_px = c
            .avg_exit_price_vnd
            .unwrap_or(c.avg_entry_price_vnd * (1.0 + c.realized_return_pct / 100.0));

        let entry_k = c
            .legs
            .first()
            .map(|l| l.split_factor_k)
            .filter(|&k| k > 1e-6)
            .unwrap_or_else(|| {
                if c.avg_entry_price_vnd > 1e-6 && c.avg_entry_price_splits > 1e-6 {
                    (c.avg_entry_price_splits / c.avg_entry_price_vnd).clamp(0.05, 20.0)
                } else {
                    1.0
                }
            });
        let initial_sl_vnd = c
            .entry_medio_keylevel_splits
            .filter(|&kl_s| kl_s > 0.0 && kl_s < c.avg_entry_price_splits)
            .map(|kl_s| kl_s / entry_k);

        trades.push(ClosedTrade {
            trade_id: tid,
            side: PositionSide::Long,
            quantity: qty,
            entry_price: c.avg_entry_price_vnd,
            exit_price: exit_px,
            entry_base_index: 0,
            exit_base_index: c.holding_bars,
            entry_timestamp: entry_sec,
            exit_timestamp: exit_sec,
            exit_reason: FillReason::ManualFlatten,
            initial_stop_loss: initial_sl_vnd,
            had_initial_sl_at_open: initial_sl_vnd.is_some(),
            gross_pnl: c.realized_net_pnl_vnd + c.total_fee_tax_vnd,
            total_fees: c.total_fee_tax_vnd,
            net_pnl: c.realized_net_pnl_vnd,
            return_pct: c.realized_return_pct,
            r_multiple: Some(c.realized_r),
        });
    }

    trades.sort_by_key(|t| t.entry_timestamp);
    (trades, quarantined)
}

// ============================================================================
// `< 10ms` Pre-Trade Deja-Vu Guard (`PreTradeDejaVuGuard`)
// ============================================================================

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreTradeCandidateInput {
    pub symbol: String,
    pub canonical_ticker: String,
    pub side: String,
    pub intended_entry_price_vnd: f64,
    pub intended_stop_loss_vnd: Option<f64>,
    pub intended_target_price_vnd: Option<f64>,
    pub intended_quantity: Option<f64>,
    pub current_nav_vnd: f64,
    pub current_cash_vnd: f64,
    pub existing_symbol_value_vnd: f64,
    pub existing_symbol_unrealized_pct: Option<f64>,
    pub open_holdings_count: usize,
    pub nine_ball_ceiling_code: String,
    pub guard_change_alert: bool,
    pub corporate_safe: bool,
    pub is_bo_cung: bool,
    pub raw_unadjusted_price_vnd: Option<f64>,
    pub dist_to_sma20_pct: Option<f64>,
    pub medio_keylevel_vnd: Option<f64>,
    pub in_no_mans_land: bool,
    pub medio_downtrend: bool,
    pub current_month_fill_count: usize,
    #[serde(default)]
    pub slot_gearbox_max: Option<u8>,
    #[serde(default)]
    pub vnindex_below_sma50: bool,
    #[serde(default)]
    pub native_bb_state: Option<String>,
    #[serde(default)]
    pub native_bb_fomo_veto: bool,
    #[serde(default)]
    pub cycle_node: Option<u8>,
    #[serde(default)]
    pub vp60_val_vnd: Option<f64>,
    #[serde(default)]
    pub vp60_next_hvn_vnd: Option<f64>,
    #[serde(default)]
    pub vp60_is_open_air: bool,
    #[serde(default)]
    pub vp60_causal_rr: Option<f64>,
    #[serde(default)]
    pub beneish_manipulation_risk: bool,
    #[serde(default)]
    pub recent_winner_sold_within_3d: Option<String>,
    #[serde(default)]
    pub recent_same_symbol_closed_within_2d: Option<String>,
    #[serde(default)]
    pub recent_cross_symbol_heavy_loss_within_2d: Option<String>,
    #[serde(default)]
    pub has_custom_max_position_override: bool,
}

impl Default for PreTradeCandidateInput {
    fn default() -> Self {
        Self {
            symbol: String::new(),
            canonical_ticker: String::new(),
            side: "BUY".to_owned(),
            intended_entry_price_vnd: 0.0,
            intended_stop_loss_vnd: None,
            intended_target_price_vnd: None,
            intended_quantity: None,
            current_nav_vnd: 500_000_000.0,
            current_cash_vnd: 250_000_000.0,
            existing_symbol_value_vnd: 0.0,
            existing_symbol_unrealized_pct: None,
            open_holdings_count: 0,
            nine_ball_ceiling_code: "2/3".to_owned(),
            guard_change_alert: false,
            corporate_safe: true,
            is_bo_cung: false,
            raw_unadjusted_price_vnd: None,
            dist_to_sma20_pct: None,
            medio_keylevel_vnd: None,
            in_no_mans_land: false,
            medio_downtrend: false,
            current_month_fill_count: 0,
            slot_gearbox_max: None,
            vnindex_below_sma50: false,
            native_bb_state: None,
            native_bb_fomo_veto: false,
            cycle_node: None,
            vp60_val_vnd: None,
            vp60_next_hvn_vnd: None,
            vp60_is_open_air: false,
            vp60_causal_rr: None,
            beneish_manipulation_risk: false,
            recent_winner_sold_within_3d: None,
            recent_same_symbol_closed_within_2d: None,
            recent_cross_symbol_heavy_loss_within_2d: None,
            has_custom_max_position_override: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchedSymbolPastLossDto {
    pub campaign_id: String,
    pub symbol: String,
    pub status: String,
    pub entry_date: String,
    pub exit_date: Option<String>,
    pub realized_net_pnl_vnd: f64,
    pub realized_return_pct: f64,
    pub mae_pct: f64,
    pub mfe_pct: f64,
    pub peak_unrealized_pnl_vnd: f64,
    pub is_round_trip_giveback: bool,
    pub mistake_codes: Vec<String>,
    #[serde(default)]
    pub realized_partial_pnl_vnd: f64,
    #[serde(default)]
    pub cash_dividends_vnd: f64,
    #[serde(default)]
    pub open_unrealized_pnl_vnd: f64,
    #[serde(default)]
    pub open_unrealized_return_pct: f64,
}

/// Pure leaf predicate detecting non-cash-equity derivatives (`VN30F*`, `VN301*`, `VN100F*`, `*F1!`),
/// market indices (`VNINDEX`, `VN30`, `HNXINDEX`, `UPCOMINDEX`), and FX/Crypto pairs so `[M08]` penny
/// (`< 10,000đ`), bo-cung, and corporate BCTC checks never misclassify index points (`~1,350`).
#[must_use]
pub fn is_non_equity_index_or_derivative(symbol: &str, canonical_ticker: &str) -> bool {
    let raw_canon = canonical_ticker.trim().to_ascii_uppercase();
    let raw_sym = symbol.trim().to_ascii_uppercase();
    let (ex_opt, bare_from_canon) = match raw_canon.split_once(':') {
        Some((ex, s)) => (Some(ex.trim()), s.trim()),
        None => (None, raw_canon.as_str()),
    };
    let (sym_ex_opt, bare_from_sym) = match raw_sym.split_once(':') {
        Some((ex, s)) => (Some(ex.trim()), s.trim()),
        None => (None, raw_sym.as_str()),
    };
    let eff_ex = ex_opt.or(sym_ex_opt).unwrap_or("");
    if matches!(
        eff_ex,
        "INDEX"
            | "CRYPTO"
            | "BINANCE"
            | "OKX"
            | "BYBIT"
            | "COINBASE"
            | "KRAKEN"
            | "FX"
            | "FOREX"
            | "OANDA"
            | "TVC"
    ) {
        return true;
    }
    let bare = if !bare_from_sym.is_empty() {
        bare_from_sym
    } else {
        bare_from_canon
    };
    bare.starts_with("VN30F")
        || bare.starts_with("VN301")
        || bare.starts_with("VN100F")
        || bare.starts_with("GB05F")
        || bare.starts_with("GB10F")
        || bare.ends_with("F1!")
        || bare.ends_with("F2!")
        || bare.ends_with("USDT")
        || matches!(
            bare,
            "VNINDEX"
                | "VN-INDEX"
                | "VN30"
                | "VN30-INDEX"
                | "VN30INDEX"
                | "VN100"
                | "VNXALL"
                | "VNX50"
                | "VNMID"
                | "VNSML"
                | "HNXINDEX"
                | "HNX-INDEX"
                | "HNX30"
                | "UPCOMINDEX"
                | "UPCOM-INDEX"
        )
}

/// Pure leaf predicate detecting Vietnam `VN30F` / `VN100F` / `GB*F` `T+0` derivatives contracts
/// (`HNX:VN30F1!`, `VN30F1M`, `VN301!`, `*F1!`, `*F2!`), which remain eligible for two-way `S11`
/// and `HP6` portfolio hedging when cash equities are locked under a `0-Slot` Phase-5 freeze.
#[must_use]
pub fn is_vn30_futures_symbol(symbol: &str, canonical_ticker: &str) -> bool {
    let raw_canon = canonical_ticker.trim().to_ascii_uppercase();
    let raw_sym = symbol.trim().to_ascii_uppercase();
    let bare_from_canon = match raw_canon.split_once(':') {
        Some((_, s)) => s.trim(),
        None => raw_canon.as_str(),
    };
    let bare_from_sym = match raw_sym.split_once(':') {
        Some((_, s)) => s.trim(),
        None => raw_sym.as_str(),
    };
    let bare = if !bare_from_sym.is_empty() {
        bare_from_sym
    } else {
        bare_from_canon
    };
    bare.starts_with("VN30F")
        || bare.starts_with("VN301")
        || bare.starts_with("VN100F")
        || bare.starts_with("GB05F")
        || bare.starts_with("GB10F")
        || bare.ends_with("F1!")
        || bare.ends_with("F2!")
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DejaVuWarningItemDto {
    pub mistake_code: PersonalMistakeCode,
    pub short_code: String,
    pub title_vi: String,
    pub historical_occurrences: usize,
    pub historical_losses: usize,
    pub historical_damage_vnd: f64,
    pub recent_example_symbol: Option<String>,
    pub recent_example_date: Option<String>,
    pub warning_message_vi: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreTradeDejaVuGuardVerdictDto {
    pub symbol: String,
    /// `"CLEAR"` | `"CAUTION"` | `"HIGH_RISK_DEJA_VU"` | `"HARD_VETO"`
    pub severity: String,
    pub passed_clean: bool,
    pub current_symbol_weight_pct: f64,
    pub projected_symbol_weight_pct: f64,
    pub max_symbol_allocation_pct: f64,
    pub open_holdings_count: usize,
    pub nine_ball_max_holdings: usize,
    pub recommended_wait_price_vnd: Option<f64>,
    pub triggered_warnings: Vec<DejaVuWarningItemDto>,
    pub banner_markdown_vi: String,
    #[serde(default)]
    pub matched_symbol_past_losses: Vec<MatchedSymbolPastLossDto>,
}

/// Filters strictly `PIT <= as_of` up to `limit` historical losing or round-trip giveback campaigns
/// on the exact `symbol` (`< 0.1ms` in RAM, `0` LLM calls).
#[must_use]
pub fn extract_matched_symbol_past_losses(
    campaigns: &[RealTradeCampaign],
    symbol: &str,
    as_of: &str,
    limit: usize,
) -> Vec<MatchedSymbolPastLossDto> {
    if limit == 0 {
        return Vec::new();
    }
    let bare = symbol
        .trim()
        .split(':')
        .next_back()
        .unwrap_or(symbol)
        .trim()
        .to_ascii_uppercase();
    if bare.is_empty() {
        return Vec::new();
    }
    let mut matched: Vec<&RealTradeCampaign> = campaigns
        .iter()
        .filter(|c| {
            !c.is_administrative_seeded
                && c.symbol.eq_ignore_ascii_case(&bare)
                && c.entry_date.as_str() <= as_of
                && (c.realized_net_pnl_vnd < -100_000.0
                    || c.is_round_trip_giveback
                    || (c.status == "open" && c.open_unrealized_pnl_vnd < -100_000.0))
        })
        .collect();
    matched.sort_by(|a, b| {
        b.is_round_trip_giveback
            .cmp(&a.is_round_trip_giveback)
            .then_with(|| a.realized_net_pnl_vnd.total_cmp(&b.realized_net_pnl_vnd))
            .then_with(|| b.entry_date.cmp(&a.entry_date))
    });
    matched
        .into_iter()
        .take(limit)
        .map(|c| {
            let rem_cost = c.remaining_qty_nominal * c.remaining_wac_vnd;
            let fallback_cost = (c.total_buy_cost_vnd - c.total_sell_proceeds_vnd).max(0.0);
            let open_unrealized_return_pct = if c.status == "open" {
                if rem_cost > 1.0 {
                    (c.open_unrealized_pnl_vnd / rem_cost) * 100.0
                } else if fallback_cost > 1.0 {
                    (c.open_unrealized_pnl_vnd / fallback_cost) * 100.0
                } else {
                    c.realized_return_pct
                }
            } else {
                0.0
            };
            MatchedSymbolPastLossDto {
                campaign_id: c.campaign_id.clone(),
                symbol: c.symbol.clone(),
                status: c.status.clone(),
                entry_date: c.entry_date.clone(),
                exit_date: c
                    .exit_date
                    .as_ref()
                    .filter(|d| d.as_str() <= as_of)
                    .cloned(),
                realized_net_pnl_vnd: c.realized_net_pnl_vnd,
                realized_return_pct: c.realized_return_pct,
                mae_pct: c.mae_pct,
                mfe_pct: c.mfe_pct,
                peak_unrealized_pnl_vnd: c.peak_unrealized_pnl_vnd,
                is_round_trip_giveback: c.is_round_trip_giveback,
                mistake_codes: c
                    .mistake_codes
                    .iter()
                    .map(|m| m.short_code().to_owned())
                    .collect(),
                realized_partial_pnl_vnd: c.realized_partial_pnl_vnd,
                cash_dividends_vnd: c.cash_dividends_vnd,
                open_unrealized_pnl_vnd: c.open_unrealized_pnl_vnd,
                open_unrealized_return_pct,
            }
        })
        .collect()
}

fn max_holdings_for_ceiling(ceiling_code: &str) -> usize {
    match ceiling_code.trim() {
        "0/3" => 0,
        "1/3" => 5,
        "2/3" => 7,
        "3/3" => 10,
        _ => 7,
    }
}

/// Evaluates `< 10ms` in-memory `Pre-Trade Deja-Vu Guard` cross-referencing a candidate order
/// + real portfolio concentration against the user's `2021–2026` `UserMistakeFingerprintDto`.
#[must_use]
pub fn evaluate_pretrade_deja_vu_guard(
    cand: &PreTradeCandidateInput,
    policy: &ForensicAdvisorPolicy,
    fingerprint: Option<&UserMistakeFingerprintDto>,
) -> PreTradeDejaVuGuardVerdictDto {
    let nav = if cand.current_nav_vnd > 0.0 {
        cand.current_nav_vnd
    } else {
        policy.reference_nav_vnd.max(1.0)
    };
    let max_pos_pct = policy.max_symbol_allocation_pct.clamp(5.0, 100.0);
    let is_vn30_futures = is_vn30_futures_symbol(&cand.symbol, &cand.canonical_ticker);
    let cur_weight_pct = (cand.existing_symbol_value_vnd / nav) * 100.0;
    let order_val_vnd = cand.intended_quantity.filter(|&q| q > 0.0).map_or_else(
        || {
            if is_vn30_futures {
                0.0
            } else {
                nav * (max_pos_pct / 300.0)
            }
        },
        |q| {
            let px = cand.intended_entry_price_vnd.max(0.0);
            if is_vn30_futures && px > 0.0 && px < 10_000.0 {
                // VSD VN30F initial margin (`100,000 VND/pt × 17%`)
                q * px * 100_000.0 * 0.17
            } else {
                q * px
            }
        },
    );
    let proj_weight_pct = ((cand.existing_symbol_value_vnd + order_val_vnd) / nav) * 100.0;
    let eff_slot_max = if is_vn30_futures {
        max_holdings_for_ceiling(&cand.nine_ball_ceiling_code)
            .max(cand.open_holdings_count)
            .max(6)
    } else if cand.guard_change_alert || cand.slot_gearbox_max == Some(0) {
        0
    } else if let Some(gs) = cand.slot_gearbox_max {
        usize::from(gs)
    } else {
        max_holdings_for_ceiling(&cand.nine_ball_ceiling_code)
    };
    let nine_ball_max = eff_slot_max;

    let lookup_hist = |code: PersonalMistakeCode| -> Option<&MistakeSummaryBucketDto> {
        fingerprint?
            .top_mistakes
            .iter()
            .find(|b| b.mistake_code == code)
    };

    let fmt_hist_clause = |code: PersonalMistakeCode| -> String {
        if let Some(b) = lookup_hist(code) {
            let ex = match (&b.most_recent_symbol, &b.most_recent_date) {
                (Some(s), Some(d)) => format!(" (gần nhất: `{s}` ngày `{d}`)"),
                _ => String::new(),
            };
            format!(
                "Trong giai đoạn 2021–2026, bạn từng vào **{} lệnh** kiểu `{}` này, thua **{}/{}** lệnh với học phí **-{:.1} triệu VND**{ex}.",
                b.campaign_count,
                code.short_code(),
                b.losing_count,
                b.campaign_count,
                b.financial_damage_vnd / 1_000_000.0
            )
        } else {
            format!(
                "Quy tắc bảo vệ kỷ luật `{}` ({}).",
                code.short_code(),
                code.title_vi()
            )
        }
    };

    let mut warnings: Vec<DejaVuWarningItemDto> = Vec::new();
    let mut hard_veto = false;
    let is_buy =
        !cand.side.eq_ignore_ascii_case("SELL") && !cand.side.eq_ignore_ascii_case("SHORT");

    if is_buy {
        // 1. Macro `0 Slot` Gearbox / `VNINDEX < SMA50` / `0/3` / Guard Change (`M01` — cash equities only;
        //    `VN30F` `T+0` futures remain eligible for two-way `S11` / `HP6` hedging in Phase 5!)
        let gearbox_locked = cand.slot_gearbox_max == Some(0) || cand.vnindex_below_sma50;
        if !is_vn30_futures
            && (gearbox_locked || cand.nine_ball_ceiling_code == "0/3" || cand.guard_change_alert)
        {
            hard_veto = true;
            let b = lookup_hist(PersonalMistakeCode::M01CounterRegimeBuy);
            let regime_reason = if cand.slot_gearbox_max == Some(0) {
                "Đồng hồ Hộp số Vốn đang khóa `0 Slot`"
            } else if cand.vnindex_below_sma50 {
                "`VNINDEX < SMA50`"
            } else {
                "9 Quả Bóng đang báo `0/3`"
            };
            warnings.push(DejaVuWarningItemDto {
                mistake_code: PersonalMistakeCode::M01CounterRegimeBuy,
                short_code: "M01".to_owned(),
                title_vi: PersonalMistakeCode::M01CounterRegimeBuy
                    .title_vi()
                    .to_owned(),
                historical_occurrences: b.map_or(0, |x| x.campaign_count),
                historical_losses: b.map_or(0, |x| x.losing_count),
                historical_damage_vnd: b.map_or(0.0, |x| x.financial_damage_vnd),
                recent_example_symbol: b.and_then(|x| x.most_recent_symbol.clone()),
                recent_example_date: b.and_then(|x| x.most_recent_date.clone()),
                warning_message_vi: format!(
                    "{regime_reason}{} — Cấm mở mua mới ngược bão vĩ mô! {}",
                    if cand.guard_change_alert {
                        " (BÁO ĐỘNG ĐỎ ĐỔI GÁC)"
                    } else {
                        ""
                    },
                    fmt_hist_clause(PersonalMistakeCode::M01CounterRegimeBuy)
                ),
            });
        }

        // 2. FOMO extended `> +5.5%` above SMA20 (`> +8.5%` when `vp60_is_open_air && vp60_next_hvn_vnd.is_none()`,
        //    1:1 with historical forensics), No-Man's-Land, Native BB FOMO Veto, OR overhead `VP60 nextHVN` (`Causal R:R < 1.2`) (`M02`)
        let causal_rr = match (cand.intended_stop_loss_vnd, cand.intended_target_price_vnd) {
            (Some(sl), Some(tp)) if cand.intended_entry_price_vnd > sl => {
                let r = (cand.intended_entry_price_vnd - sl).max(1.0);
                Some((tp - cand.intended_entry_price_vnd) / r)
            }
            _ => None,
        };
        let hvn_wall_blocked = cand.vp60_causal_rr.is_some_and(|rr| rr < 1.2);
        let open_air_exempt = cand.vp60_is_open_air && cand.vp60_next_hvn_vnd.is_none();
        let sma20_fomo_thresh = if open_air_exempt { 8.5 } else { 5.5 };
        let saturated_chase = cand
            .native_bb_state
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case("TienBaoHoa"))
            && (cand.dist_to_sma20_pct.is_some_and(|d| d > 4.0) || cand.in_no_mans_land);
        if cand
            .dist_to_sma20_pct
            .is_some_and(|d| d > sma20_fomo_thresh)
            || cand.in_no_mans_land
            || causal_rr.is_some_and(|rr| rr <= 1.0)
            || cand.native_bb_fomo_veto
            || hvn_wall_blocked
            || saturated_chase
        {
            let b = lookup_hist(PersonalMistakeCode::M02FomoChase);
            let mut detail_parts = Vec::new();
            if let Some(d) = cand.dist_to_sma20_pct.filter(|&d| d > 4.0) {
                detail_parts.push(format!("xa SMA20 +{d:.1}%"));
            } else if cand.in_no_mans_land {
                detail_parts.push("vùng Lưng chừng".to_owned());
            }
            if cand.native_bb_fomo_veto {
                detail_parts.push("Retail FOMO Veto (MPICP >= 82)".to_owned());
            } else if saturated_chase {
                detail_parts.push("Tiền Bão Hòa kéo rướn".to_owned());
            }
            if let (true, Some(rr)) = (hvn_wall_blocked, cand.vp60_causal_rr) {
                if let Some(hvn) = cand.vp60_next_hvn_vnd {
                    detail_parts.push(format!(
                        "sát dưới cản VP60 HVN {hvn:.0}đ (Causal R:R = {rr:.2} < 1.2)"
                    ));
                } else {
                    detail_parts.push(format!("sát cản VP60 HVN (Causal R:R = {rr:.2} < 1.2)"));
                }
            } else if causal_rr.is_some_and(|rr| rr <= 1.0) {
                detail_parts.push("R:R <= 1.0".to_owned());
            }
            let dist_txt = if detail_parts.is_empty() {
                "vùng mua rướn".to_owned()
            } else {
                detail_parts.join(" · ")
            };
            warnings.push(DejaVuWarningItemDto {
                mistake_code: PersonalMistakeCode::M02FomoChase,
                short_code: "M02".to_owned(),
                title_vi: PersonalMistakeCode::M02FomoChase.title_vi().to_owned(),
                historical_occurrences: b.map_or(0, |x| x.campaign_count),
                historical_losses: b.map_or(0, |x| x.losing_count),
                historical_damage_vnd: b.map_or(0.0, |x| x.financial_damage_vnd),
                recent_example_symbol: b.and_then(|x| x.most_recent_symbol.clone()),
                recent_example_date: b.and_then(|x| x.most_recent_date.clone()),
                warning_message_vi: format!(
                    "Mã `{}` hiện đang ở trạng thái: {}. {}",
                    cand.symbol,
                    dist_txt,
                    fmt_hist_clause(PersonalMistakeCode::M02FomoChase)
                ),
            });
        }

        // 3. Averaging down a losing real holding OR "Cắt hoa tưới cỏ dại" (`M03`)
        let is_averaging_down = cand.existing_symbol_value_vnd > 0.0
            && cand
                .existing_symbol_unrealized_pct
                .is_some_and(|u| u <= -4.0)
            && policy.averaging_down_policy != "allowed_with_review";
        let is_cut_flowers = cand.existing_symbol_value_vnd > 0.0
            && cand
                .existing_symbol_unrealized_pct
                .is_some_and(|u| u < -2.0)
            && cand.recent_winner_sold_within_3d.is_some();
        if is_averaging_down || is_cut_flowers {
            hard_veto = true;
            let b = lookup_hist(PersonalMistakeCode::M03AveragingDownLoser);
            let cut_clause = cand
                .recent_winner_sold_within_3d
                .as_deref()
                .map(|w| format!(" Đặc biệt: bạn vừa bán chốt lời `{w}` trong 3 ngày qua — CẤM lấy tiền bán mã khỏe sang nhồi mã đang lỗ (Cắt hoa tưới cỏ dại)!"))
                .unwrap_or_default();
            warnings.push(DejaVuWarningItemDto {
                mistake_code: PersonalMistakeCode::M03AveragingDownLoser,
                short_code: "M03".to_owned(),
                title_vi: PersonalMistakeCode::M03AveragingDownLoser.title_vi().to_owned(),
                historical_occurrences: b.map_or(0, |x| x.campaign_count),
                historical_losses: b.map_or(0, |x| x.losing_count),
                historical_damage_vnd: b.map_or(0.0, |x| x.financial_damage_vnd),
                recent_example_symbol: b.and_then(|x| x.most_recent_symbol.clone()),
                recent_example_date: b.and_then(|x| x.most_recent_date.clone()),
                warning_message_vi: format!(
                    "Vị thế đang nắm `{}` của bạn đang lỗ `{:.1}%` — Cấm nhồi bình quân giá xuống (Cưa chân bàn)!{cut_clause} {}",
                    cand.symbol,
                    cand.existing_symbol_unrealized_pct.unwrap_or(0.0),
                    fmt_hist_clause(PersonalMistakeCode::M03AveragingDownLoser)
                ),
            });
        }

        // 4. Premature falling knife in Downtrend / `Node 6–8` / below `VP60 VAL` (`M06`)
        let in_node_6_8 = cand.cycle_node.is_some_and(|n| (6..=8).contains(&n));
        let below_vp60_val = cand.vp60_val_vnd.is_some_and(|val| {
            val > 0.0
                && cand.intended_entry_price_vnd > 0.0
                && cand.intended_entry_price_vnd < val * 0.985
                && (cand.medio_downtrend || in_node_6_8)
        });
        if cand.medio_downtrend || in_node_6_8 || below_vp60_val {
            let b = lookup_hist(PersonalMistakeCode::M06PrematureFallingKnife);
            let node_lbl = cand
                .cycle_node
                .map(|n| format!("Nút {n}"))
                .unwrap_or_else(|| "Hộp 6–7–8".to_owned());
            warnings.push(DejaVuWarningItemDto {
                mistake_code: PersonalMistakeCode::M06PrematureFallingKnife,
                short_code: "M06".to_owned(),
                title_vi: PersonalMistakeCode::M06PrematureFallingKnife
                    .title_vi()
                    .to_owned(),
                historical_occurrences: b.map_or(0, |x| x.campaign_count),
                historical_losses: b.map_or(0, |x| x.losing_count),
                historical_damage_vnd: b.map_or(0.0, |x| x.financial_damage_vnd),
                recent_example_symbol: b.and_then(|x| x.most_recent_symbol.clone()),
                recent_example_date: b.and_then(|x| x.most_recent_date.clone()),
                warning_message_vi: format!(
                    "Cấu trúc `{}` đang là Downtrend ({node_lbl}) chưa có nền CHoCH xác nhận (cấm nhân bản lệnh thắng ăn may ở Nút 7)! {}",
                    cand.symbol,
                    fmt_hist_clause(PersonalMistakeCode::M06PrematureFallingKnife)
                ),
            });
        }

        // 5. Penny `< 10,000đ` / Bo cung / Corporate & 59-col Beneish Forensic risk (`M08`)
        if !is_non_equity_index_or_derivative(&cand.symbol, &cand.canonical_ticker) {
            let raw_px = cand
                .raw_unadjusted_price_vnd
                .unwrap_or(cand.intended_entry_price_vnd);
            let corp_bad = !cand.corporate_safe || cand.beneish_manipulation_risk;
            if corp_bad || cand.is_bo_cung || (raw_px > 0.0 && raw_px < 10_000.0) {
                if corp_bad || cand.is_bo_cung {
                    hard_veto = true;
                }
                let b = lookup_hist(PersonalMistakeCode::M08PennyBoCungCorpRisk);
                warnings.push(DejaVuWarningItemDto {
                    mistake_code: PersonalMistakeCode::M08PennyBoCungCorpRisk,
                    short_code: "M08".to_owned(),
                    title_vi: PersonalMistakeCode::M08PennyBoCungCorpRisk
                        .title_vi()
                        .to_owned(),
                    historical_occurrences: b.map_or(0, |x| x.campaign_count),
                    historical_losses: b.map_or(0, |x| x.losing_count),
                    historical_damage_vnd: b.map_or(0.0, |x| x.financial_damage_vnd),
                    recent_example_symbol: b.and_then(|x| x.most_recent_symbol.clone()),
                    recent_example_date: b.and_then(|x| x.most_recent_date.clone()),
                    warning_message_vi: format!(
                        "Mã `{}` phạm bộ lọc chất lượng (Thị giá {:.0}đ · Bo cung={} · An toàn BCTC={}{}). {}",
                        cand.symbol,
                        raw_px,
                        cand.is_bo_cung,
                        !corp_bad,
                        if cand.beneish_manipulation_risk {
                            " · Cảnh báo Beneish M-Score > -1.78"
                        } else {
                            ""
                        },
                        fmt_hist_clause(PersonalMistakeCode::M08PennyBoCungCorpRisk)
                    ),
                });
            }
        }

        // 6. 2-Tier Allocation Cap (`12.5% NAV` 1-Slot reminder vs `20.0% NAV` Hard Cap, preserving `[B8]` custom override) & Slot count (`M09`)
        let exceeds_hard_cap = proj_weight_pct > max_pos_pct + 0.1;
        let exceeds_standard_slot =
            !cand.has_custom_max_position_override && proj_weight_pct > 12.55 && !exceeds_hard_cap;
        let exceeds_slot_count = !is_vn30_futures
            && cand.existing_symbol_value_vnd <= 0.0
            && cand.open_holdings_count >= nine_ball_max
            && nine_ball_max > 0;
        if exceeds_hard_cap || exceeds_standard_slot || exceeds_slot_count {
            if exceeds_hard_cap && !cand.has_custom_max_position_override {
                hard_veto = true;
            }
            let b = lookup_hist(PersonalMistakeCode::M09OversizedSingleBet);
            let slot_clause = if exceeds_slot_count {
                format!(
                    " Ngoài ra danh mục đang cầm **{} mã** (chạm trần tối đa {} Slot).",
                    cand.open_holdings_count, nine_ball_max
                )
            } else {
                String::new()
            };
            let tier_lbl = if exceeds_hard_cap {
                format!("vượt trần cứng **{max_pos_pct:.0}% NAV**")
            } else if exceeds_standard_slot {
                format!(
                    "vượt quy mô 1 Full Slot chuẩn **12.5% NAV** (trần cứng {max_pos_pct:.0}% NAV)"
                )
            } else {
                format!("trần cho phép **{max_pos_pct:.0}% NAV**")
            };
            warnings.push(DejaVuWarningItemDto {
                mistake_code: PersonalMistakeCode::M09OversizedSingleBet,
                short_code: "M09".to_owned(),
                title_vi: PersonalMistakeCode::M09OversizedSingleBet.title_vi().to_owned(),
                historical_occurrences: b.map_or(0, |x| x.campaign_count),
                historical_losses: b.map_or(0, |x| x.losing_count),
                historical_damage_vnd: b.map_or(0.0, |x| x.financial_damage_vnd),
                recent_example_symbol: b.and_then(|x| x.most_recent_symbol.clone()),
                recent_example_date: b.and_then(|x| x.most_recent_date.clone()),
                warning_message_vi: format!(
                    "Tỷ trọng dự kiến của `{}` là **{proj_weight_pct:.1}% NAV** (hiện tại {cur_weight_pct:.1}% · {tier_lbl}).{slot_clause} {}",
                    cand.symbol,
                    fmt_hist_clause(PersonalMistakeCode::M09OversizedSingleBet)
                ),
            });
        }

        // 7. Monthly churn `11+` fills (`current_month_fill_count >= 10`) OR `< 48h` same-symbol / cross-symbol revenge (`M10`)
        if cand.current_month_fill_count >= 10
            || cand.recent_same_symbol_closed_within_2d.is_some()
            || cand.recent_cross_symbol_heavy_loss_within_2d.is_some()
        {
            let b = lookup_hist(PersonalMistakeCode::M10OvertradingChurn);
            let reason_txt = if let Some(ref same_info) = cand.recent_same_symbol_closed_within_2d {
                format!(
                    "Bạn vừa tất toán chính mã `{}` ({same_info}) trong < 48h — khóa chống giao dịch trả thù / FOMO mua lại!",
                    cand.symbol
                )
            } else if let Some(ref cross_info) = cand.recent_cross_symbol_heavy_loss_within_2d {
                format!(
                    "Bạn vừa cắt lỗ nặng mã {cross_info} trong < 48h — khóa tĩnh tâm chống giao dịch trả thù gỡ gạc!"
                )
            } else {
                format!(
                    "Tháng này bạn đã khớp **{} lệnh** (lệnh này là lệnh thứ `{}`, vượt chuẩn tĩnh tâm <= 10 lệnh/tháng).",
                    cand.current_month_fill_count,
                    cand.current_month_fill_count + 1
                )
            };
            warnings.push(DejaVuWarningItemDto {
                mistake_code: PersonalMistakeCode::M10OvertradingChurn,
                short_code: "M10".to_owned(),
                title_vi: PersonalMistakeCode::M10OvertradingChurn
                    .title_vi()
                    .to_owned(),
                historical_occurrences: b.map_or(0, |x| x.campaign_count),
                historical_losses: b.map_or(0, |x| x.losing_count),
                historical_damage_vnd: b.map_or(0.0, |x| x.financial_damage_vnd),
                recent_example_symbol: b.and_then(|x| x.most_recent_symbol.clone()),
                recent_example_date: b.and_then(|x| x.most_recent_date.clone()),
                warning_message_vi: format!(
                    "{reason_txt} {}",
                    fmt_hist_clause(PersonalMistakeCode::M10OvertradingChurn)
                ),
            });
        }
    }

    let severity = if hard_veto {
        "HARD_VETO"
    } else if warnings.iter().any(|w| w.historical_occurrences >= 2) || warnings.len() >= 2 {
        "HIGH_RISK_DEJA_VU"
    } else if !warnings.is_empty() {
        "CAUTION"
    } else {
        "CLEAR"
    };

    let valid_buy_support = |px: f64| -> bool {
        px > 0.0
            && (!is_buy
                || cand.intended_entry_price_vnd <= 0.0
                || px < cand.intended_entry_price_vnd)
    };
    let wait_px = cand
        .medio_keylevel_vnd
        .filter(|&kl| valid_buy_support(kl))
        .or_else(|| cand.vp60_val_vnd.filter(|&v| valid_buy_support(v)));
    let banner_markdown_vi = if warnings.is_empty() {
        format!(
            "✅ **Gác Cổng Ký Ức (`Pre-Trade Deja-Vu Guard`):** Kịch bản `{}` đạt chuẩn tỷ trọng (`{proj_weight_pct:.1}% <= {max_pos_pct:.0}% NAV`) và không trùng với các tật xấu lịch sử 2021–2026 của bạn.",
            cand.symbol
        )
    } else {
        let bullets: Vec<String> = warnings
            .iter()
            .map(|w| {
                format!(
                    "- **[{} · {}]:** {}",
                    w.short_code, w.title_vi, w.warning_message_vi
                )
            })
            .collect();
        let rec_tail = if let Some(kl) = wait_px {
            format!(
                "\n- **Khuyến nghị hành động:** Chưa mua vội giá hiện tại — đặt lịch canh chờ phản ứng tại Keylevel **`{kl:.0}đ`**!"
            )
        } else {
            "\n- **Khuyến nghị hành động:** Tạm dừng bấm lệnh, kiểm tra lại Checklist 3 bước trước khi giải ngân!".to_owned()
        };
        format!(
            "⚠️ **NHẮC NHỞ TỪ LỊCH SỬ CỦA BẠN (2021–2026) — `{}`:**\n{}{}",
            severity,
            bullets.join("\n"),
            rec_tail
        )
    };

    PreTradeDejaVuGuardVerdictDto {
        symbol: cand.symbol.clone(),
        severity: severity.to_owned(),
        passed_clean: warnings.is_empty(),
        current_symbol_weight_pct: cur_weight_pct,
        projected_symbol_weight_pct: proj_weight_pct,
        max_symbol_allocation_pct: max_pos_pct,
        open_holdings_count: cand.open_holdings_count,
        nine_ball_max_holdings: nine_ball_max,
        recommended_wait_price_vnd: wait_px,
        triggered_warnings: warnings,
        banner_markdown_vi,
        matched_symbol_past_losses: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_hpg_2021_dual_plane_fixture() -> ForensicSymbolMarketSeries {
        // Simulates HPG across a massive 2021 corporate action (35% stock bonus + 500đ cash -> ~2.6097x cumulative factor by 2026):
        // Pre-GDKHQ (`bar 0..35`, May 2021): Unadjusted ~64,000..66,600đ, Splits ~24,520..25,520đ (`k ≈ 0.383183`).
        // Post-GDKHQ (`bar 36..95`, June–Aug 2021): Unadjusted drops to ~49,500..58,000đ while Splits rises smoothly ~25,800..30,200đ!
        let start_days = days_from_civil(2021, 4, 1);
        let mut splits = Vec::new();
        let mut unadj = Vec::new();
        for i in 0..100usize {
            let ts = (start_days + i as i64) * 86_400;
            let split_close = 23_800.0 + (i as f64) * 48.0;
            let k_inv = if i < 36 { 2.60972 } else { 1.92 };
            let raw_close = (split_close * k_inv).round();
            splits.push(Candle {
                timestamp: ts,
                date_label: candle_ymd_string(ts),
                open: split_close - 120.0,
                high: split_close + 220.0,
                low: split_close - 180.0,
                close: split_close,
                volume: 15_000_000.0,
            });
            unadj.push(Candle {
                timestamp: ts,
                date_label: candle_ymd_string(ts),
                open: raw_close - 300.0,
                high: raw_close + 500.0,
                low: raw_close - 400.0,
                close: raw_close,
                volume: 15_000_000.0,
            });
        }
        ForensicSymbolMarketSeries {
            symbol: "HPG".to_owned(),
            canonical_ticker: "HOSE:HPG".to_owned(),
            exchange: "HOSE".to_owned(),
            splits_candles: splits,
            unadjusted_candles: unadj,
            corporate_safe: true,
        }
    }

    #[test]
    fn dual_plane_hpg_2021_pre_gdkhq_buy_never_triggers_false_fomo_or_false_bagholding() {
        let hpg_series = build_hpg_2021_dual_plane_fixture();
        // Bar 34 is `2021-05-05` (`Close_splits = 25,432`, `Close_unadjusted = 66,370`, `SMA20_splits ≈ 24,976`).
        // User buys 1,000 HPG at raw `66,000đ` on `2021-05-05` and sells after GDKHQ on `2021-06-15` (bar 75) at raw `52,600đ`.
        let dp =
            compute_dual_plane_price_mapping(&hpg_series, "2021-05-05", 66_000.0, "2026-12-06");
        assert!(
            (dp.split_factor_k - (1.0 / 2.60972)).abs() < 0.002,
            "k(T) must equal Close_splits / Close_unadjusted: got {}",
            dp.split_factor_k
        );
        assert!(
            dp.dist_to_sma20_pct.unwrap().abs() < 3.0,
            "Projected Price_splits must sit within < 3% of SMA20_splits (not +165%!): got {:?}",
            dp.dist_to_sma20_pct
        );

        let txs = vec![
            ForensicTransactionInput {
                tx_uid: "tx_hpg_buy".to_owned(),
                trade_date: "2021-05-05".to_owned(),
                symbol: "HPG".to_owned(),
                canonical_ticker: "HOSE:HPG".to_owned(),
                instrument_kind: ForensicInstrumentKind::Equity,
                order_side: "BUY".to_owned(),
                quantity: 1_000.0,
                price_vnd: 66_000.0,
                gross_amount_vnd: 66_000_000.0,
                fee_vnd: 99_000.0,
                tax_pit_vnd: 0.0,
            },
            ForensicTransactionInput {
                tx_uid: "tx_hpg_sell".to_owned(),
                trade_date: "2021-06-15".to_owned(),
                symbol: "HPG".to_owned(),
                canonical_ticker: "HOSE:HPG".to_owned(),
                instrument_kind: ForensicInstrumentKind::Equity,
                order_side: "SELL".to_owned(),
                quantity: 1_000.0,
                price_vnd: 52_600.0,
                gross_amount_vnd: 52_600_000.0,
                fee_vnd: 78_900.0,
                tax_pit_vnd: 52_600.0,
            },
        ];

        let rep = run_personal_trade_forensics(
            "2026-12-06",
            &[],
            &txs,
            &[],
            &[],
            &[hpg_series],
            &BTreeMap::new(),
            &ForensicAdvisorPolicy::default(),
        );
        assert_eq!(rep.campaigns.len(), 1);
        let camp = &rep.campaigns[0];
        assert!(
            !camp
                .mistake_codes
                .contains(&PersonalMistakeCode::M02FomoChase),
            "Pre-split HPG 2021 buy MUST NOT trigger false M02_FOMO!"
        );
        assert!(
            !camp
                .mistake_codes
                .contains(&PersonalMistakeCode::M04BagholdingNoSl),
            "GDKHQ raw price adjustment MUST NOT trigger false M04_BAGHOLDING! mae_pct={}",
            camp.mae_pct
        );
        assert!(
            camp.realized_net_pnl_vnd > 0.0,
            "VSD bonus-share lag guard must recognize positive split-adjusted gain (+7.8%): got {}",
            camp.realized_net_pnl_vnd
        );
    }

    #[test]
    fn pit_wall_blocks_m05_disposition_early_exit_until_post_exit_resolved_date() {
        // Stock rallies steadily +1.2% per day after exit on day 30, crossing +20% post-exit around day 47.
        let start_days = days_from_civil(2024, 1, 1);
        let mut candles = Vec::new();
        for i in 0..80usize {
            let ts = (start_days + i as i64) * 86_400;
            let base = if i <= 30 {
                20_000.0 + (i as f64) * 90.0
            } else {
                22_700.0 * (1.012_f64).powi((i - 30) as i32)
            };
            candles.push(Candle {
                timestamp: ts,
                date_label: candle_ymd_string(ts),
                open: base * 0.995,
                high: base * 1.01,
                low: base * 0.99,
                close: base,
                volume: 2_000_000.0,
            });
        }
        let series = ForensicSymbolMarketSeries {
            symbol: "FPT".to_owned(),
            canonical_ticker: "HOSE:FPT".to_owned(),
            exchange: "HOSE".to_owned(),
            splits_candles: candles.clone(),
            unadjusted_candles: candles,
            corporate_safe: true,
        };
        let entry_dt = candle_ymd_string((start_days + 25) * 86_400);
        let exit_dt = candle_ymd_string((start_days + 30) * 86_400);
        let before_resolve_as_of = candle_ymd_string((start_days + 35) * 86_400);
        let after_resolve_as_of = candle_ymd_string((start_days + 65) * 86_400);

        let txs = vec![
            ForensicTransactionInput {
                tx_uid: "t1".to_owned(),
                trade_date: entry_dt,
                symbol: "FPT".to_owned(),
                canonical_ticker: "HOSE:FPT".to_owned(),
                instrument_kind: ForensicInstrumentKind::Equity,
                order_side: "BUY".to_owned(),
                quantity: 1_000.0,
                price_vnd: 22_000.0,
                gross_amount_vnd: 22_000_000.0,
                fee_vnd: 33_000.0,
                tax_pit_vnd: 0.0,
            },
            ForensicTransactionInput {
                tx_uid: "t2".to_owned(),
                trade_date: exit_dt,
                symbol: "FPT".to_owned(),
                canonical_ticker: "HOSE:FPT".to_owned(),
                instrument_kind: ForensicInstrumentKind::Equity,
                order_side: "SELL".to_owned(),
                quantity: 1_000.0,
                price_vnd: 22_700.0,
                gross_amount_vnd: 22_700_000.0,
                fee_vnd: 34_000.0,
                tax_pit_vnd: 22_700.0,
            },
        ];

        // 1. At `before_resolve_as_of` (only +5 days after exit, before +20% rally happened): M05 MUST BE HIDDEN!
        let rep_early = run_personal_trade_forensics(
            &before_resolve_as_of,
            &[],
            &txs,
            &[],
            &[],
            std::slice::from_ref(&series),
            &BTreeMap::new(),
            &ForensicAdvisorPolicy::default(),
        );
        assert!(
            !rep_early.campaigns[0]
                .mistake_codes
                .contains(&PersonalMistakeCode::M05DispositionEarlyExit),
            "PIT violation: M05 MUST NOT appear before post_exit_resolved_date!"
        );

        // 2. At `after_resolve_as_of` (`post_exit_resolved_date <= as_of`): M05 surfaces cleanly!
        let rep_later = run_personal_trade_forensics(
            &after_resolve_as_of,
            &[],
            &txs,
            &[],
            &[],
            &[series],
            &BTreeMap::new(),
            &ForensicAdvisorPolicy::default(),
        );
        assert!(
            rep_later.campaigns[0]
                .mistake_codes
                .contains(&PersonalMistakeCode::M05DispositionEarlyExit),
            "Once post_exit_resolved_date <= as_of, M05 must be detected!"
        );
        assert!(
            rep_later.campaigns[0]
                .post_exit_resolved_date
                .as_deref()
                .unwrap()
                <= after_resolve_as_of.as_str()
        );
    }

    #[test]
    fn pretrade_deja_vu_guard_enforces_20pct_nav_cap_and_cites_historical_fomo_leak() {
        let fake_fp = UserMistakeFingerprintDto {
            as_of: "2026-12-06".to_owned(),
            total_equity_campaigns: 40,
            closed_campaigns_count: 38,
            open_campaigns_count: 2,
            cw_campaigns_excluded: 1,
            cw_realized_pnl_vnd: -2_000_000.0,
            total_realized_net_pnl_vnd: 50_000_000.0,
            total_discipline_leak_vnd: 142_500_000.0,
            total_missed_upside_m05_vnd: 25_000_000.0,
            total_fee_and_tax_vnd: 8_000_000.0,
            overall_compliance_rate_pct: 65.0,
            nukida_quarantine_stats: NukidaQuarantineStatsReport::default(),
            top_mistakes: vec![MistakeSummaryBucketDto {
                mistake_code: PersonalMistakeCode::M02FomoChase,
                short_code: "M02".to_owned(),
                title_vi: PersonalMistakeCode::M02FomoChase.title_vi().to_owned(),
                campaign_count: 34,
                losing_count: 25,
                loss_rate_pct: 73.5,
                financial_damage_vnd: 142_500_000.0,
                most_recent_symbol: Some("SSI".to_owned()),
                most_recent_date: Some("2025-09-18".to_owned()),
                coaching_remedy_vi: PersonalMistakeCode::M02FomoChase
                    .coaching_remedy_vi()
                    .to_owned(),
            }],
            annual_breakdown: Vec::new(),
            improvement_trend_vi: String::new(),
        };

        let cand = PreTradeCandidateInput {
            symbol: "SSI".to_owned(),
            canonical_ticker: "HOSE:SSI".to_owned(),
            side: "BUY".to_owned(),
            intended_entry_price_vnd: 29_500.0,
            intended_stop_loss_vnd: Some(27_500.0),
            intended_target_price_vnd: Some(31_000.0),
            intended_quantity: Some(10_000.0), // 295M on 1B NAV = 29.5% > 20% NAV cap!
            current_nav_vnd: 1_000_000_000.0,
            current_cash_vnd: 400_000_000.0,
            existing_symbol_value_vnd: 0.0,
            existing_symbol_unrealized_pct: None,
            open_holdings_count: 4,
            nine_ball_ceiling_code: "2/3".to_owned(),
            guard_change_alert: false,
            corporate_safe: true,
            is_bo_cung: false,
            raw_unadjusted_price_vnd: Some(29_500.0),
            dist_to_sma20_pct: Some(8.4),
            medio_keylevel_vnd: Some(26_800.0),
            in_no_mans_land: true,
            medio_downtrend: false,
            current_month_fill_count: 4,
            ..PreTradeCandidateInput::default()
        };

        let t0 = std::time::Instant::now();
        let verdict = evaluate_pretrade_deja_vu_guard(
            &cand,
            &ForensicAdvisorPolicy::default(),
            Some(&fake_fp),
        );
        assert!(
            t0.elapsed().as_millis() < 10,
            "Guard must complete in < 10ms!"
        );
        assert_eq!(verdict.severity, "HARD_VETO");
        assert!(!verdict.passed_clean);
        assert!(
            verdict
                .triggered_warnings
                .iter()
                .any(|w| w.mistake_code == PersonalMistakeCode::M02FomoChase)
        );
        assert!(
            verdict
                .triggered_warnings
                .iter()
                .any(|w| w.mistake_code == PersonalMistakeCode::M09OversizedSingleBet)
        );
        assert!(verdict.banner_markdown_vi.contains("34 lệnh"));
        assert!(verdict.banner_markdown_vi.contains("142.5 triệu VND"));
        assert_eq!(verdict.recommended_wait_price_vnd, Some(26_800.0));
    }

    #[test]
    fn contributions_skip_partial_open_campaigns_and_arena_sl_converts_to_vnd_plane() {
        let mut splits = Vec::new();
        let mut unadj = Vec::new();
        let start_days = days_from_civil(2021, 1, 4);
        for i in 0..160_i64 {
            let ts = (start_days + i) * 86_400;
            // Simulate 2:1 split at bar 100: splits = 30k..45k, unadjusted pre-split = 60k..90k (`k = 0.5`)
            let s_close = 30_000.0 + (i as f64) * 80.0;
            let u_close = if i < 100 { s_close * 2.0 } else { s_close };
            splits.push(Candle {
                timestamp: ts,
                date_label: candle_ymd_string(ts),
                open: s_close - 200.0,
                high: s_close + 400.0,
                low: s_close - 400.0,
                close: s_close,
                volume: 2_500_000.0,
            });
            unadj.push(Candle {
                timestamp: ts,
                date_label: candle_ymd_string(ts),
                open: u_close - 400.0,
                high: u_close + 800.0,
                low: u_close - 800.0,
                close: u_close,
                volume: 2_500_000.0,
            });
        }
        let series = vec![ForensicSymbolMarketSeries {
            symbol: "HPG".to_owned(),
            canonical_ticker: "HOSE:HPG".to_owned(),
            exchange: "HOSE".to_owned(),
            splits_candles: splits.clone(),
            unadjusted_candles: unadj.clone(),
            corporate_safe: true,
        }];
        let d_buy1 = candle_ymd_string(splits[60].timestamp);
        let d_sell1 = candle_ymd_string(splits[80].timestamp);
        let d_buy2 = candle_ymd_string(splits[120].timestamp);
        let as_of = candle_ymd_string(splits[150].timestamp);

        let txs = vec![
            ForensicTransactionInput {
                tx_uid: "tx1".to_owned(),
                trade_date: d_buy1,
                symbol: "HPG".to_owned(),
                canonical_ticker: "HOSE:HPG".to_owned(),
                instrument_kind: ForensicInstrumentKind::Equity,
                order_side: "BUY".to_owned(),
                quantity: 1_000.0,
                price_vnd: unadj[60].close,
                gross_amount_vnd: unadj[60].close * 1_000.0,
                fee_vnd: 0.0,
                tax_pit_vnd: 0.0,
            },
            ForensicTransactionInput {
                tx_uid: "tx2".to_owned(),
                trade_date: d_sell1,
                symbol: "HPG".to_owned(),
                canonical_ticker: "HOSE:HPG".to_owned(),
                instrument_kind: ForensicInstrumentKind::Equity,
                order_side: "SELL".to_owned(),
                quantity: 1_000.0,
                price_vnd: unadj[60].close - 4_000.0, // -4M VND loss on closed campaign #1
                gross_amount_vnd: (unadj[60].close - 4_000.0) * 1_000.0,
                fee_vnd: 0.0,
                tax_pit_vnd: 0.0,
            },
            ForensicTransactionInput {
                tx_uid: "tx3".to_owned(),
                trade_date: d_buy2,
                symbol: "HPG".to_owned(),
                canonical_ticker: "HOSE:HPG".to_owned(),
                instrument_kind: ForensicInstrumentKind::Equity,
                order_side: "BUY".to_owned(),
                quantity: 2_000.0, // Open campaign #2 on same symbol
                price_vnd: unadj[120].close,
                gross_amount_vnd: unadj[120].close * 2_000.0,
                fee_vnd: 0.0,
                tax_pit_vnd: 0.0,
            },
        ];
        // Suppose symbol-wide `contributions` has +50M from partial trim/dividends on open campaign #2:
        let contribs = vec![ForensicSymbolContributionInput {
            symbol: "HPG".to_owned(),
            realized_pnl_vnd: Some(50_000_000.0),
            cash_dividends_vnd: Some(5_000_000.0),
            broker_costs_vnd: Some(0.0),
            period_start: Some("2021-01-01".to_owned()),
        }];

        let rep = run_personal_trade_forensics(
            &as_of,
            &[],
            &txs,
            &[],
            &contribs,
            &series,
            &BTreeMap::new(),
            &ForensicAdvisorPolicy::default(),
        );
        let closed_camp = rep
            .campaigns
            .iter()
            .find(|c| c.status == "closed")
            .expect("closed campaign #1");
        assert!(
            (closed_camp.realized_net_pnl_vnd - (-4_000_000.0)).abs() < 1.0,
            "Closed campaign #1 must NOT be overwritten by +55M symbol contribution while campaign #2 is open! Got {}",
            closed_camp.realized_net_pnl_vnd
        );

        let (arena_trades, _) = campaigns_to_arena_closed_trades(&rep.campaigns, Some("HPG"));
        assert_eq!(arena_trades.len(), 1);
        if let (Some(sl_vnd), Some(kl_splits)) = (
            arena_trades[0].initial_stop_loss,
            closed_camp.entry_medio_keylevel_splits,
        ) {
            let entry_k = closed_camp.legs.first().map_or(1.0, |l| l.split_factor_k);
            let expected_vnd = kl_splits / entry_k;
            assert!(
                (sl_vnd - expected_vnd).abs() < 1e-3,
                "Arena ClosedTrade.initial_stop_loss must be converted from Splits ({kl_splits}) to VND ({expected_vnd}), got {sl_vnd}"
            );
        }
    }

    #[test]
    fn b2_ytd_truncated_contributions_do_not_wipe_2024_pnl_and_signed_broker_costs_reconcile_cleanly()
     {
        let txs = vec![
            ForensicTransactionInput {
                tx_uid: "vnm_b".to_owned(),
                trade_date: "2024-06-10".to_owned(),
                symbol: "VNM".to_owned(),
                canonical_ticker: "HOSE:VNM".to_owned(),
                instrument_kind: ForensicInstrumentKind::Equity,
                order_side: "BUY".to_owned(),
                quantity: 1_000.0,
                price_vnd: 65_000.0,
                gross_amount_vnd: 65_000_000.0,
                fee_vnd: 97_500.0,
                tax_pit_vnd: 0.0,
            },
            ForensicTransactionInput {
                tx_uid: "vnm_s".to_owned(),
                trade_date: "2024-09-10".to_owned(),
                symbol: "VNM".to_owned(),
                canonical_ticker: "HOSE:VNM".to_owned(),
                instrument_kind: ForensicInstrumentKind::Equity,
                order_side: "SELL".to_owned(),
                quantity: 1_000.0,
                price_vnd: 75_000.0,
                gross_amount_vnd: 75_000_000.0,
                fee_vnd: 112_500.0,
                tax_pit_vnd: 75_000.0,
            },
        ];

        // 1. YTD 2026 truncated contribution (`period_start = "2026-01-01"`, `realized_pnl = 0`) MUST NOT overwrite 2024 campaign!
        let ytd_contribs = vec![ForensicSymbolContributionInput {
            symbol: "VNM".to_owned(),
            realized_pnl_vnd: Some(0.0),
            cash_dividends_vnd: Some(1_500_000.0),
            broker_costs_vnd: Some(0.0),
            period_start: Some("2026-01-01".to_owned()),
        }];
        let rep_ytd = run_personal_trade_forensics(
            "2026-12-06",
            &[],
            &txs,
            &[],
            &ytd_contribs,
            &[],
            &BTreeMap::new(),
            &ForensicAdvisorPolicy::default(),
        );
        let expected_2024_pnl = 10_000_000.0 - (97_500.0 + 112_500.0 + 75_000.0);
        assert!(
            (rep_ytd.campaigns[0].realized_net_pnl_vnd - expected_2024_pnl).abs() < 1.0,
            "YTD 2026 contribution must NOT wipe 2024 closed P&L! Got {}",
            rep_ytd.campaigns[0].realized_net_pnl_vnd
        );

        // 2. Full `preset=all` contribution (`period_start = "2021-01-01"`) with signed negative `broker_costs` & positive rebate
        let full_contribs_neg = vec![ForensicSymbolContributionInput {
            symbol: "VNM".to_owned(),
            realized_pnl_vnd: Some(10_000_000.0),
            cash_dividends_vnd: Some(2_000_000.0),
            broker_costs_vnd: Some(-285_000.0),
            period_start: Some("2021-01-01".to_owned()),
        }];
        let rep_full = run_personal_trade_forensics(
            "2026-12-06",
            &[],
            &txs,
            &[],
            &full_contribs_neg,
            &[],
            &BTreeMap::new(),
            &ForensicAdvisorPolicy::default(),
        );
        assert!(
            (rep_full.campaigns[0].realized_net_pnl_vnd - 11_715_000.0).abs() < 1.0,
            "Signed negative broker_costs must reconcile to 10M + 2M - 285k = 11,715,000, got {}",
            rep_full.campaigns[0].realized_net_pnl_vnd
        );

        let full_contribs_rebate = vec![ForensicSymbolContributionInput {
            symbol: "VNM".to_owned(),
            realized_pnl_vnd: Some(10_000_000.0),
            cash_dividends_vnd: Some(0.0),
            broker_costs_vnd: Some(50_000.0),
            period_start: Some("2021-01-01".to_owned()),
        }];
        let rep_rebate = run_personal_trade_forensics(
            "2026-12-06",
            &[],
            &txs,
            &[],
            &full_contribs_rebate,
            &[],
            &BTreeMap::new(),
            &ForensicAdvisorPolicy::default(),
        );
        assert!(
            (rep_rebate.campaigns[0].realized_net_pnl_vnd - 10_050_000.0).abs() < 1.0,
            "Positive broker_costs fee rebate must add +50k (not subtract -50k!), got {}",
            rep_rebate.campaigns[0].realized_net_pnl_vnd
        );
    }

    #[test]
    fn b3_nominal_shares_close_cash_dividend_stock_bonus_and_vsd_lag_cleanly() {
        // (a) Buy 1,000 shares before 8% CASH dividend (`stock_shares = 0`, CafeF `split_factor_k` jumps 1.08),
        // sell 1,000 shares after GDKHQ -> MUST close 100% with exact real cash P&L!
        let start_days = days_from_civil(2024, 5, 1);
        let mut splits_a = Vec::new();
        let mut unadj_a = Vec::new();
        for i in 0..40_i64 {
            let ts = (start_days + i) * 86_400;
            // Pre-GDKHQ (`i < 15`): Raw = 27,000, Splits = 25,000 (`k = 1 / 1.08 = 0.925926`).
            // Post-GDKHQ (`i >= 15`): Raw = 25,800, Splits = 25,800 (`k = 1.0`, `split_jump = 1.08`).
            let (s_c, u_c) = if i < 15 {
                (25_000.0, 27_000.0)
            } else {
                (25_800.0, 25_800.0)
            };
            splits_a.push(Candle {
                timestamp: ts,
                date_label: candle_ymd_string(ts),
                open: s_c,
                high: s_c + 200.0,
                low: s_c - 200.0,
                close: s_c,
                volume: 2_000_000.0,
            });
            unadj_a.push(Candle {
                timestamp: ts,
                date_label: candle_ymd_string(ts),
                open: u_c,
                high: u_c + 200.0,
                low: u_c - 200.0,
                close: u_c,
                volume: 2_000_000.0,
            });
        }
        let series_a = vec![ForensicSymbolMarketSeries {
            symbol: "REE".to_owned(),
            canonical_ticker: "HOSE:REE".to_owned(),
            exchange: "HOSE".to_owned(),
            splits_candles: splits_a.clone(),
            unadjusted_candles: unadj_a,
            corporate_safe: true,
        }];
        let dt_buy_a = candle_ymd_string(splits_a[10].timestamp);
        let dt_div_a = candle_ymd_string(splits_a[15].timestamp);
        let dt_sell_a = candle_ymd_string(splits_a[22].timestamp);

        let rep_a = run_personal_trade_forensics(
            "2026-12-06",
            &[],
            &[
                ForensicTransactionInput {
                    tx_uid: "a1".to_owned(),
                    trade_date: dt_buy_a,
                    symbol: "REE".to_owned(),
                    canonical_ticker: "HOSE:REE".to_owned(),
                    instrument_kind: ForensicInstrumentKind::Equity,
                    order_side: "BUY".to_owned(),
                    quantity: 1_000.0,
                    price_vnd: 27_000.0,
                    gross_amount_vnd: 27_000_000.0,
                    fee_vnd: 40_500.0,
                    tax_pit_vnd: 0.0,
                },
                ForensicTransactionInput {
                    tx_uid: "a2".to_owned(),
                    trade_date: dt_sell_a,
                    symbol: "REE".to_owned(),
                    canonical_ticker: "HOSE:REE".to_owned(),
                    instrument_kind: ForensicInstrumentKind::Equity,
                    order_side: "SELL".to_owned(),
                    quantity: 1_000.0,
                    price_vnd: 25_800.0,
                    gross_amount_vnd: 25_800_000.0,
                    fee_vnd: 38_700.0,
                    tax_pit_vnd: 25_800.0,
                },
            ],
            &[ForensicDividendInput {
                symbol: "REE".to_owned(),
                ex_or_pay_date: dt_div_a,
                stock_shares: 0,
                cash_vnd: 2_160_000.0,
            }],
            &[],
            &series_a,
            &BTreeMap::new(),
            &ForensicAdvisorPolicy::default(),
        );
        assert_eq!(rep_a.fingerprint.closed_campaigns_count, 1);
        assert_eq!(rep_a.fingerprint.open_campaigns_count, 0);
        assert_eq!(rep_a.campaigns[0].status, "closed");
        // Exact cash P&L: 25,800,000 + 2,160,000 - 27,000,000 - (40,500 + 38,700 + 25,800 = 105,000) = +855,000
        assert!(
            (rep_a.campaigns[0].realized_net_pnl_vnd - 855_000.0).abs() < 1.0,
            "Case (a) 8% cash dividend must close cleanly with exact +855,000 VND, got {}",
            rep_a.campaigns[0].realized_net_pnl_vnd
        );

        // (b) Buy 1,000 shares, receive 350 `stock_shares`, sell full 1,350 shares -> closed 100% cleanly!
        let hpg_series = build_hpg_2021_dual_plane_fixture();
        let rep_b = run_personal_trade_forensics(
            "2026-12-06",
            &[],
            &[
                ForensicTransactionInput {
                    tx_uid: "b1".to_owned(),
                    trade_date: "2021-05-05".to_owned(),
                    symbol: "HPG".to_owned(),
                    canonical_ticker: "HOSE:HPG".to_owned(),
                    instrument_kind: ForensicInstrumentKind::Equity,
                    order_side: "BUY".to_owned(),
                    quantity: 1_000.0,
                    price_vnd: 66_000.0,
                    gross_amount_vnd: 66_000_000.0,
                    fee_vnd: 0.0,
                    tax_pit_vnd: 0.0,
                },
                ForensicTransactionInput {
                    tx_uid: "b2".to_owned(),
                    trade_date: "2021-06-15".to_owned(),
                    symbol: "HPG".to_owned(),
                    canonical_ticker: "HOSE:HPG".to_owned(),
                    instrument_kind: ForensicInstrumentKind::Equity,
                    order_side: "SELL".to_owned(),
                    quantity: 1_000.0,
                    price_vnd: 52_600.0,
                    gross_amount_vnd: 52_600_000.0,
                    fee_vnd: 0.0,
                    tax_pit_vnd: 0.0,
                },
                ForensicTransactionInput {
                    tx_uid: "b3".to_owned(),
                    trade_date: "2021-06-25".to_owned(),
                    symbol: "HPG".to_owned(),
                    canonical_ticker: "HOSE:HPG".to_owned(),
                    instrument_kind: ForensicInstrumentKind::Equity,
                    order_side: "SELL".to_owned(),
                    quantity: 350.0,
                    price_vnd: 53_000.0,
                    gross_amount_vnd: 18_550_000.0,
                    fee_vnd: 0.0,
                    tax_pit_vnd: 0.0,
                },
            ],
            &[ForensicDividendInput {
                symbol: "HPG".to_owned(),
                ex_or_pay_date: "2021-06-01".to_owned(),
                stock_shares: 350,
                cash_vnd: 500_000.0,
            }],
            &[],
            std::slice::from_ref(&hpg_series),
            &BTreeMap::new(),
            &ForensicAdvisorPolicy::default(),
        );
        assert_eq!(rep_b.fingerprint.closed_campaigns_count, 1);
        assert_eq!(rep_b.fingerprint.open_campaigns_count, 0);
        assert_eq!(rep_b.campaigns[0].total_sell_qty_nominal, 1_350.0);
        // 52,600,000 + 18,550,000 + 500,000 - 66,000,000 = +5,650,000
        assert!((rep_b.campaigns[0].realized_net_pnl_vnd - 5_650_000.0).abs() < 1.0);

        // (c) Buy 1,000 shares across 35% stock bonus GDKHQ, sell 1,000 original shares when 350 bonus shares
        // have NOT settled yet -> MUST close (`closed_campaigns_count == 1`) with positive economic P&L (NO fake -20% loss)!
        let rep_c = run_personal_trade_forensics(
            "2026-12-06",
            &[],
            &[
                ForensicTransactionInput {
                    tx_uid: "c1".to_owned(),
                    trade_date: "2021-05-05".to_owned(),
                    symbol: "HPG".to_owned(),
                    canonical_ticker: "HOSE:HPG".to_owned(),
                    instrument_kind: ForensicInstrumentKind::Equity,
                    order_side: "BUY".to_owned(),
                    quantity: 1_000.0,
                    price_vnd: 66_000.0,
                    gross_amount_vnd: 66_000_000.0,
                    fee_vnd: 99_000.0,
                    tax_pit_vnd: 0.0,
                },
                ForensicTransactionInput {
                    tx_uid: "c2".to_owned(),
                    trade_date: "2021-06-15".to_owned(),
                    symbol: "HPG".to_owned(),
                    canonical_ticker: "HOSE:HPG".to_owned(),
                    instrument_kind: ForensicInstrumentKind::Equity,
                    order_side: "SELL".to_owned(),
                    quantity: 1_000.0,
                    price_vnd: 52_600.0,
                    gross_amount_vnd: 52_600_000.0,
                    fee_vnd: 78_900.0,
                    tax_pit_vnd: 52_600.0,
                },
            ],
            &[ForensicDividendInput {
                symbol: "HPG".to_owned(),
                ex_or_pay_date: "2021-06-01".to_owned(),
                stock_shares: 350,
                cash_vnd: 0.0,
            }],
            &[],
            &[hpg_series],
            &BTreeMap::new(),
            &ForensicAdvisorPolicy::default(),
        );
        assert_eq!(rep_c.fingerprint.closed_campaigns_count, 1);
        assert_eq!(rep_c.fingerprint.open_campaigns_count, 0);
        assert_eq!(rep_c.campaigns[0].status, "closed");
        assert!(
            rep_c.campaigns[0].realized_net_pnl_vnd > 4_000_000.0,
            "Case (c) VSD bonus-share lag must close and avoid fake loss! Got {}",
            rep_c.campaigns[0].realized_net_pnl_vnd
        );
    }

    #[test]
    fn b4_cross_symbol_revenge_buy_flags_m10_on_acb_day_after_vnm_7pct_stop_loss() {
        // Alphabetically "ACB" < "VNM", which broke single-pass symbol iteration in v3.4.0!
        // Cut VNM at -7% on 2025-04-10 (day T), revenge buy ACB on 2025-04-11 (day T+1) -> ACB MUST carry M10!
        let txs = vec![
            ForensicTransactionInput {
                tx_uid: "vnm_1".to_owned(),
                trade_date: "2025-04-01".to_owned(),
                symbol: "VNM".to_owned(),
                canonical_ticker: "HOSE:VNM".to_owned(),
                instrument_kind: ForensicInstrumentKind::Equity,
                order_side: "BUY".to_owned(),
                quantity: 1_000.0,
                price_vnd: 60_000.0,
                gross_amount_vnd: 60_000_000.0,
                fee_vnd: 0.0,
                tax_pit_vnd: 0.0,
            },
            ForensicTransactionInput {
                tx_uid: "vnm_2".to_owned(),
                trade_date: "2025-04-10".to_owned(),
                symbol: "VNM".to_owned(),
                canonical_ticker: "HOSE:VNM".to_owned(),
                instrument_kind: ForensicInstrumentKind::Equity,
                order_side: "SELL".to_owned(),
                quantity: 1_000.0,
                price_vnd: 55_800.0, // -7.0% realized loss on day T
                gross_amount_vnd: 55_800_000.0,
                fee_vnd: 0.0,
                tax_pit_vnd: 0.0,
            },
            ForensicTransactionInput {
                tx_uid: "acb_1".to_owned(),
                trade_date: "2025-04-11".to_owned(), // Revenge buy on day T+1
                symbol: "ACB".to_owned(),
                canonical_ticker: "HOSE:ACB".to_owned(),
                instrument_kind: ForensicInstrumentKind::Equity,
                order_side: "BUY".to_owned(),
                quantity: 2_000.0,
                price_vnd: 25_000.0,
                gross_amount_vnd: 50_000_000.0,
                fee_vnd: 0.0,
                tax_pit_vnd: 0.0,
            },
        ];

        let rep = run_personal_trade_forensics(
            "2026-12-06",
            &[],
            &txs,
            &[],
            &[],
            &[],
            &BTreeMap::new(),
            &ForensicAdvisorPolicy::default(),
        );
        let acb = rep.campaigns.iter().find(|c| c.symbol == "ACB").unwrap();
        assert!(
            acb.mistake_codes
                .contains(&PersonalMistakeCode::M10OvertradingChurn),
            "ACB bought on T+1 after VNM -7% loss on T MUST be flagged with M10OvertradingChurn! Got: {:?}",
            acb.mistake_codes
        );
        assert!(acb.is_quarantined_rule_violation);
        assert!(
            acb.legs[0]
                .mistake_codes
                .contains(&PersonalMistakeCode::M10OvertradingChurn)
        );
        assert!(
            rep.fingerprint
                .top_mistakes
                .iter()
                .any(|b| b.mistake_code == PersonalMistakeCode::M10OvertradingChurn)
        );
    }

    #[test]
    fn b2_and_b3_partial_bonus_sales_multi_leg_add_ons_and_engine_a_vsd_lag_protection_stay_exact()
    {
        let hpg_series = build_hpg_2021_dual_plane_fixture();

        // 1. Partial pre-settlement sale + add-on BUY before full liquidation:
        //    Buy 1,000 -> Bonus 350 -> Sell 1,000 (holding 350!) -> Buy 500 (holding 850!) -> Sell 850 -> 1 unified closed campaign!
        let rep_multi = run_personal_trade_forensics(
            "2026-12-06",
            &[],
            &[
                ForensicTransactionInput {
                    tx_uid: "m1".to_owned(),
                    trade_date: "2021-05-05".to_owned(),
                    symbol: "HPG".to_owned(),
                    canonical_ticker: "HOSE:HPG".to_owned(),
                    instrument_kind: ForensicInstrumentKind::Equity,
                    order_side: "BUY".to_owned(),
                    quantity: 1_000.0,
                    price_vnd: 66_000.0,
                    gross_amount_vnd: 66_000_000.0,
                    fee_vnd: 0.0,
                    tax_pit_vnd: 0.0,
                },
                ForensicTransactionInput {
                    tx_uid: "m2".to_owned(),
                    trade_date: "2021-06-10".to_owned(),
                    symbol: "HPG".to_owned(),
                    canonical_ticker: "HOSE:HPG".to_owned(),
                    instrument_kind: ForensicInstrumentKind::Equity,
                    order_side: "SELL".to_owned(),
                    quantity: 1_000.0,
                    price_vnd: 52_600.0,
                    gross_amount_vnd: 52_600_000.0,
                    fee_vnd: 0.0,
                    tax_pit_vnd: 0.0,
                },
                ForensicTransactionInput {
                    tx_uid: "m3".to_owned(),
                    trade_date: "2021-06-15".to_owned(),
                    symbol: "HPG".to_owned(),
                    canonical_ticker: "HOSE:HPG".to_owned(),
                    instrument_kind: ForensicInstrumentKind::Equity,
                    order_side: "BUY".to_owned(),
                    quantity: 500.0,
                    price_vnd: 52_000.0,
                    gross_amount_vnd: 26_000_000.0,
                    fee_vnd: 0.0,
                    tax_pit_vnd: 0.0,
                },
                ForensicTransactionInput {
                    tx_uid: "m4".to_owned(),
                    trade_date: "2021-06-25".to_owned(),
                    symbol: "HPG".to_owned(),
                    canonical_ticker: "HOSE:HPG".to_owned(),
                    instrument_kind: ForensicInstrumentKind::Equity,
                    order_side: "SELL".to_owned(),
                    quantity: 850.0,
                    price_vnd: 54_000.0,
                    gross_amount_vnd: 45_900_000.0,
                    fee_vnd: 0.0,
                    tax_pit_vnd: 0.0,
                },
            ],
            &[ForensicDividendInput {
                symbol: "HPG".to_owned(),
                ex_or_pay_date: "2021-06-01".to_owned(),
                stock_shares: 350,
                cash_vnd: 0.0,
            }],
            &[],
            std::slice::from_ref(&hpg_series),
            &BTreeMap::new(),
            &ForensicAdvisorPolicy::default(),
        );
        assert_eq!(
            rep_multi.campaigns.len(),
            1,
            "Selling 1,000 of 1,350 followed by BUY 500 -> SELL 850 MUST NOT premature-close into 2 campaigns!"
        );
        assert_eq!(rep_multi.campaigns[0].status, "closed");
        assert_eq!(rep_multi.campaigns[0].total_buy_qty_nominal, 1_500.0);
        assert_eq!(rep_multi.campaigns[0].total_sell_qty_nominal, 1_850.0);
        // Exact cash P&L: (52.6M + 45.9M) - (66.0M + 26.0M) = +6.5M
        assert!((rep_multi.campaigns[0].realized_net_pnl_vnd - 6_500_000.0).abs() < 1.0);

        // 2. Partial pre-settlement sale (600 of 1,000), then 350 bonus shares arrive, then sell 750 -> 1 closed campaign!
        let rep_partial = run_personal_trade_forensics(
            "2026-12-06",
            &[],
            &[
                ForensicTransactionInput {
                    tx_uid: "p1".to_owned(),
                    trade_date: "2021-05-05".to_owned(),
                    symbol: "HPG".to_owned(),
                    canonical_ticker: "HOSE:HPG".to_owned(),
                    instrument_kind: ForensicInstrumentKind::Equity,
                    order_side: "BUY".to_owned(),
                    quantity: 1_000.0,
                    price_vnd: 66_000.0,
                    gross_amount_vnd: 66_000_000.0,
                    fee_vnd: 0.0,
                    tax_pit_vnd: 0.0,
                },
                ForensicTransactionInput {
                    tx_uid: "p2".to_owned(),
                    trade_date: "2021-05-15".to_owned(),
                    symbol: "HPG".to_owned(),
                    canonical_ticker: "HOSE:HPG".to_owned(),
                    instrument_kind: ForensicInstrumentKind::Equity,
                    order_side: "SELL".to_owned(),
                    quantity: 600.0,
                    price_vnd: 67_000.0,
                    gross_amount_vnd: 40_200_000.0,
                    fee_vnd: 0.0,
                    tax_pit_vnd: 0.0,
                },
                ForensicTransactionInput {
                    tx_uid: "p3".to_owned(),
                    trade_date: "2021-06-20".to_owned(),
                    symbol: "HPG".to_owned(),
                    canonical_ticker: "HOSE:HPG".to_owned(),
                    instrument_kind: ForensicInstrumentKind::Equity,
                    order_side: "SELL".to_owned(),
                    quantity: 750.0,
                    price_vnd: 52_000.0,
                    gross_amount_vnd: 39_000_000.0,
                    fee_vnd: 0.0,
                    tax_pit_vnd: 0.0,
                },
            ],
            &[ForensicDividendInput {
                symbol: "HPG".to_owned(),
                ex_or_pay_date: "2021-06-01".to_owned(),
                stock_shares: 350,
                cash_vnd: 0.0,
            }],
            &[],
            std::slice::from_ref(&hpg_series),
            &BTreeMap::new(),
            &ForensicAdvisorPolicy::default(),
        );
        assert_eq!(rep_partial.campaigns.len(), 1);
        assert_eq!(rep_partial.campaigns[0].status, "closed");
        assert!((rep_partial.campaigns[0].realized_net_pnl_vnd - 13_200_000.0).abs() < 1.0);

        // 3. [B2 × B3]: VSD bonus-lag campaign WITH non-empty Engine A `contributions` (which reports unadjusted -13.4M loss
        //    because unsettled VSD shares aren't in Engine A yet) MUST NOT be overwritten to -13.4M phantom loss!
        let rep_vsd_with_contrib = run_personal_trade_forensics(
            "2026-12-06",
            &[],
            &[
                ForensicTransactionInput {
                    tx_uid: "v1".to_owned(),
                    trade_date: "2021-05-05".to_owned(),
                    symbol: "HPG".to_owned(),
                    canonical_ticker: "HOSE:HPG".to_owned(),
                    instrument_kind: ForensicInstrumentKind::Equity,
                    order_side: "BUY".to_owned(),
                    quantity: 1_000.0,
                    price_vnd: 66_000.0,
                    gross_amount_vnd: 66_000_000.0,
                    fee_vnd: 0.0,
                    tax_pit_vnd: 0.0,
                },
                ForensicTransactionInput {
                    tx_uid: "v2".to_owned(),
                    trade_date: "2021-06-15".to_owned(),
                    symbol: "HPG".to_owned(),
                    canonical_ticker: "HOSE:HPG".to_owned(),
                    instrument_kind: ForensicInstrumentKind::Equity,
                    order_side: "SELL".to_owned(),
                    quantity: 1_000.0,
                    price_vnd: 52_600.0,
                    gross_amount_vnd: 52_600_000.0,
                    fee_vnd: 0.0,
                    tax_pit_vnd: 0.0,
                },
            ],
            &[ForensicDividendInput {
                symbol: "HPG".to_owned(),
                ex_or_pay_date: "2021-07-05".to_owned(), // VSD late settlement record after June 15 sell
                stock_shares: 350,
                cash_vnd: 0.0,
            }],
            &[ForensicSymbolContributionInput {
                symbol: "HPG".to_owned(),
                realized_pnl_vnd: Some(-13_400_000.0),
                cash_dividends_vnd: Some(0.0),
                broker_costs_vnd: Some(0.0),
                period_start: Some("2021-01-01".to_owned()),
            }],
            &[hpg_series],
            &BTreeMap::new(),
            &ForensicAdvisorPolicy::default(),
        );
        assert_eq!(rep_vsd_with_contrib.campaigns.len(), 1);
        assert_eq!(rep_vsd_with_contrib.campaigns[0].status, "closed");
        assert!(
            rep_vsd_with_contrib.campaigns[0].realized_net_pnl_vnd > 4_000_000.0,
            "Engine A contributions must NOT overwrite VSD-lag-protected P&L back to -13.4M phantom loss! Got {}",
            rep_vsd_with_contrib.campaigns[0].realized_net_pnl_vnd
        );

        let gap = rep_vsd_with_contrib
            .six_gap_attribution
            .as_ref()
            .expect("six_gap_attribution populated");
        assert_eq!(gap.buckets.len(), 6);
        assert_eq!(gap.buckets[0].short_code, "G1");
        assert_eq!(gap.buckets[5].short_code, "G6");
        let sum_impacts: f64 = gap.buckets.iter().map(|b| b.impact_vnd).sum();
        assert!(
            (sum_impacts - gap.total_gap_real_minus_system_vnd).abs() < 1.0e-3,
            "6-Gap buckets ({sum_impacts}) must reconcile bit-accurately to total_gap ({})",
            gap.total_gap_real_minus_system_vnd
        );
        let sum_shares: f64 = gap.buckets.iter().map(|b| b.share_of_total_gap_pct).sum();
        if gap.buckets.iter().any(|b| b.impact_vnd.abs() > 1.0) {
            assert!(
                (sum_shares - 100.0).abs() < 1.0e-6,
                "6-Gap contribution shares must sum to 100.0%, got {sum_shares}"
            );
        }
    }

    #[test]
    fn forensics_v43_true_causal_running_wac_mfe_eliminates_retroactive_illusion_and_catches_round_trip()
     {
        let start_days = days_from_civil(2025, 5, 1);
        let mut splits_bid = Vec::new();
        let mut unadj_bid = Vec::new();
        // BID scenario: buy small lot 1 at peak 50,000, then price drops relentlessly to 30,000 while user averages down heavily.
        // Old retroactive MFE compared day-0 High (51,000) against final WAC (~35,000) -> fake +45% MFE!
        // True Causal Running-WAC MFE must only see day-0 +2.0% (`(51,000 - 50,000) / 50,000`), NEVER >= +12%!
        for i in 0..40_i64 {
            let ts = (start_days + i) * 86_400;
            let px = (50_000.0 - (i as f64) * 500.0).max(28_000.0);
            splits_bid.push(Candle {
                timestamp: ts,
                date_label: candle_ymd_string(ts),
                open: px + 200.0,
                high: px + 1_000.0,
                low: px - 600.0,
                close: px,
                volume: 3_000_000.0,
            });
            // Simulate Unadjusted tail lag (stops at bar 30 while Splits runs to bar 39): k(day_u) must stay 1.0000!
            if i <= 30 {
                unadj_bid.push(splits_bid.last().unwrap().clone());
            }
        }
        let k_tail = causal_same_day_split_factor_k(
            &splits_bid,
            &unadj_bid,
            candle_civil_days(splits_bid[39].timestamp),
        );
        assert!(
            (k_tail - 1.0).abs() < 1e-9,
            "Same-day k(day_u) must ignore 9-bar Unadjusted tail lag and stay 1.0, got {k_tail}"
        );

        let dt0 = candle_ymd_string(splits_bid[0].timestamp);
        let dt20 = candle_ymd_string(splits_bid[20].timestamp);
        let dt35 = candle_ymd_string(splits_bid[35].timestamp);
        let as_of = candle_ymd_string(splits_bid[39].timestamp);

        let rep_bid = run_personal_trade_forensics(
            &as_of,
            &[],
            &[
                ForensicTransactionInput {
                    tx_uid: "bid_1".to_owned(),
                    trade_date: dt0.clone(),
                    symbol: "BID".to_owned(),
                    canonical_ticker: "HOSE:BID".to_owned(),
                    instrument_kind: ForensicInstrumentKind::Equity,
                    order_side: "BUY".to_owned(),
                    quantity: 200.0,
                    price_vnd: 50_000.0,
                    gross_amount_vnd: 10_000_000.0,
                    fee_vnd: 15_000.0,
                    tax_pit_vnd: 0.0,
                },
                ForensicTransactionInput {
                    tx_uid: "bid_2".to_owned(),
                    trade_date: dt20,
                    symbol: "BID".to_owned(),
                    canonical_ticker: "HOSE:BID".to_owned(),
                    instrument_kind: ForensicInstrumentKind::Equity,
                    order_side: "BUY".to_owned(),
                    quantity: 2_000.0,
                    price_vnd: 40_000.0,
                    gross_amount_vnd: 80_000_000.0,
                    fee_vnd: 120_000.0,
                    tax_pit_vnd: 0.0,
                },
                ForensicTransactionInput {
                    tx_uid: "bid_3".to_owned(),
                    trade_date: dt35.clone(),
                    symbol: "BID".to_owned(),
                    canonical_ticker: "HOSE:BID".to_owned(),
                    instrument_kind: ForensicInstrumentKind::Equity,
                    order_side: "BUY".to_owned(),
                    quantity: 3_000.0,
                    price_vnd: 32_500.0,
                    gross_amount_vnd: 97_500_000.0,
                    fee_vnd: 146_250.0,
                    tax_pit_vnd: 0.0,
                },
            ],
            &[],
            &[],
            &[ForensicSymbolMarketSeries {
                symbol: "BID".to_owned(),
                canonical_ticker: "HOSE:BID".to_owned(),
                exchange: "HOSE".to_owned(),
                splits_candles: splits_bid,
                unadjusted_candles: unadj_bid,
                corporate_safe: true,
            }],
            &BTreeMap::new(),
            &ForensicAdvisorPolicy::default(),
        );
        let bid_c = &rep_bid.campaigns[0];
        assert!(
            bid_c.mfe_pct < 5.0,
            "True Causal Running-WAC MFE must eliminate +45% retroactive illusion on BID! Got {}%",
            bid_c.mfe_pct
        );
        assert!(!bid_c.is_round_trip_giveback);

        // Now test VCI-style round-trip giveback WITH 2:1 split (`k = 0.5`) to verify `peak_unrealized_pnl_vnd` is NOT multiplied by `1/k`!
        let mut splits_vci = Vec::new();
        let mut unadj_vci = Vec::new();
        for i in 0..30_i64 {
            let ts = (start_days + i) * 86_400;
            // Pre-split (`i < 20`, `k = 0.5`): raw entry 40,000 -> rallies to raw 50,000 (+25% = +10,000/sh on 1,000 sh = +10,000,000 VND!),
            // then crashes after 2:1 split (`i >= 20`, `k = 1.0`) to 16,000 (-20% = -8,000,000 VND).
            let s_px = if i <= 10 {
                20_000.0 + (i as f64) * 500.0 // reaches 25,000 splits (= 50,000 raw) at i=10
            } else {
                25_000.0 - ((i - 10) as f64) * 500.0 // falls to 15,500 splits at i=29
            };
            let k_inv = if i < 20 { 2.0 } else { 1.0 };
            splits_vci.push(Candle {
                timestamp: ts,
                date_label: candle_ymd_string(ts),
                open: s_px,
                high: s_px,
                low: s_px,
                close: s_px,
                volume: 4_000_000.0,
            });
            unadj_vci.push(Candle {
                timestamp: ts,
                date_label: candle_ymd_string(ts),
                open: s_px * k_inv,
                high: s_px * k_inv,
                low: s_px * k_inv,
                close: s_px * k_inv,
                volume: 4_000_000.0,
            });
        }
        let dt_vci_buy = candle_ymd_string(splits_vci[0].timestamp);
        let dt_vci_div = candle_ymd_string(splits_vci[20].timestamp);
        let dt_vci_sell = candle_ymd_string(splits_vci[28].timestamp);
        let rep_vci = run_personal_trade_forensics(
            &as_of,
            &[],
            &[
                ForensicTransactionInput {
                    tx_uid: "vci_b".to_owned(),
                    trade_date: dt_vci_buy,
                    symbol: "VCI".to_owned(),
                    canonical_ticker: "HOSE:VCI".to_owned(),
                    instrument_kind: ForensicInstrumentKind::Equity,
                    order_side: "BUY".to_owned(),
                    quantity: 1_000.0,
                    price_vnd: 40_000.0,
                    gross_amount_vnd: 40_000_000.0,
                    fee_vnd: 0.0,
                    tax_pit_vnd: 0.0,
                },
                ForensicTransactionInput {
                    tx_uid: "vci_s".to_owned(),
                    trade_date: dt_vci_sell,
                    symbol: "VCI".to_owned(),
                    canonical_ticker: "HOSE:VCI".to_owned(),
                    instrument_kind: ForensicInstrumentKind::Equity,
                    order_side: "SELL".to_owned(),
                    quantity: 2_000.0,
                    price_vnd: 16_000.0,
                    gross_amount_vnd: 32_000_000.0,
                    fee_vnd: 0.0,
                    tax_pit_vnd: 0.0,
                },
            ],
            &[ForensicDividendInput {
                symbol: "VCI".to_owned(),
                ex_or_pay_date: dt_vci_div,
                stock_shares: 1_000,
                cash_vnd: 0.0,
            }],
            &[],
            &[ForensicSymbolMarketSeries {
                symbol: "VCI".to_owned(),
                canonical_ticker: "HOSE:VCI".to_owned(),
                exchange: "HOSE".to_owned(),
                splits_candles: splits_vci,
                unadjusted_candles: unadj_vci,
                corporate_safe: true,
            }],
            &BTreeMap::new(),
            &ForensicAdvisorPolicy::default(),
        );
        let vci_c = &rep_vci.campaigns[0];
        assert!(vci_c.is_round_trip_giveback);
        assert!(
            (vci_c.mfe_pct - 25.0).abs() < 0.01,
            "Expected +25.0% causal MFE without double-counting 1,000 bonus shares, got {}",
            vci_c.mfe_pct
        );
        assert!(
            (vci_c.peak_unrealized_pnl_vnd - 10_000_000.0).abs() < 1.0,
            "Expected exact +10,000,000 VND peak unrealized profit (not 2x from double-dividing k!), got {}",
            vci_c.peak_unrealized_pnl_vnd
        );
        let past = extract_matched_symbol_past_losses(&rep_vci.campaigns, "HOSE:VCI", &as_of, 3);
        assert_eq!(past.len(), 1);
        assert!(past[0].is_round_trip_giveback);
    }

    #[test]
    fn forensics_v43_open_partial_profit_3layer_pnl_six_gap_admin_lots_and_cut_flowers() {
        // Multi-year open MBB-like campaign:
        // - Opening transfer on `2021-06-21` (`fee == 0`) -> administrative seed (`0` entry mistake!)
        // - Compliant add-on buy 1,000 @ 20,000 (`20,000,000` + `30,000` fee)
        // - Partial profit-taking sell 1,200 @ 30,000 (`36,000,000` - `90,000` fee/tax) while above SMA50!
        // - Within 2 days (`Pass 2b`), user buys into underwater losing stock `VCB` below SMA50 -> flags `is_cut_flowers_water_weeds`!
        let start_days = days_from_civil(2021, 6, 1);
        let mut mbb_candles = Vec::new();
        let mut vcb_candles = Vec::new();
        for i in 0..90_i64 {
            let ts = (start_days + i) * 86_400;
            let m_px = 18_000.0 + (i as f64) * 160.0; // steady uptrend above SMA50
            let v_px = 60_000.0 - (i as f64) * 250.0; // steady downtrend below SMA50
            mbb_candles.push(Candle {
                timestamp: ts,
                date_label: candle_ymd_string(ts),
                open: m_px,
                high: m_px + 200.0,
                low: m_px - 100.0,
                close: m_px,
                volume: 5_000_000.0,
            });
            vcb_candles.push(Candle {
                timestamp: ts,
                date_label: candle_ymd_string(ts),
                open: v_px,
                high: v_px + 200.0,
                low: v_px - 300.0,
                close: v_px,
                volume: 2_000_000.0,
            });
        }
        let dt_open = candle_ymd_string(mbb_candles[20].timestamp); // 2021-06-21
        let dt_mbb_buy = candle_ymd_string(mbb_candles[30].timestamp);
        let dt_vcb_buy1 = candle_ymd_string(vcb_candles[55].timestamp);
        let dt_mbb_sell = candle_ymd_string(mbb_candles[70].timestamp);
        let dt_vcb_buy2 = candle_ymd_string(vcb_candles[72].timestamp); // +2 days after MBB profitable sell!
        let dt_mbb_rights = candle_ymd_string(mbb_candles[75].timestamp); // rights issue @ 10,000 (< Low * 0.90, fee=0)
        let as_of = candle_ymd_string(mbb_candles[85].timestamp);

        let mut policy = ForensicAdvisorPolicy {
            opening_date: Some(dt_open.clone()),
            ..ForensicAdvisorPolicy::default()
        };
        policy
            .current_holding_prices_vnd
            .insert("MBB".to_owned(), 32_000.0);
        policy
            .current_holding_prices_vnd
            .insert("VCB".to_owned(), 38_000.0);

        // Even if macro on `dt_open` and `dt_mbb_rights` is locked `0 Slot`, administrative lots MUST NOT get M01!
        let mut macro_map = BTreeMap::new();
        macro_map.insert(
            dt_open.clone(),
            ForensicMacroDayState {
                exposure_ceiling_code: "0/3".to_owned(),
                guard_change_alert: true,
                vnindex_downtrend: true,
                slot_gearbox_max: Some(0),
                tactical_phase_num: Some(5),
            },
        );
        macro_map.insert(
            dt_mbb_rights.clone(),
            ForensicMacroDayState {
                exposure_ceiling_code: "0/3".to_owned(),
                guard_change_alert: true,
                vnindex_downtrend: true,
                slot_gearbox_max: Some(0),
                tactical_phase_num: Some(5),
            },
        );

        let rep = run_personal_trade_forensics(
            &as_of,
            &[],
            &[
                ForensicTransactionInput {
                    tx_uid: "mbb_seed_tx".to_owned(),
                    trade_date: dt_open,
                    symbol: "MBB".to_owned(),
                    canonical_ticker: "HOSE:MBB".to_owned(),
                    instrument_kind: ForensicInstrumentKind::Equity,
                    order_side: "BUY".to_owned(),
                    quantity: 1_000.0,
                    price_vnd: 18_000.0,
                    gross_amount_vnd: 18_000_000.0,
                    fee_vnd: 0.0,
                    tax_pit_vnd: 0.0,
                },
                ForensicTransactionInput {
                    tx_uid: "mbb_b1".to_owned(),
                    trade_date: dt_mbb_buy,
                    symbol: "MBB".to_owned(),
                    canonical_ticker: "HOSE:MBB".to_owned(),
                    instrument_kind: ForensicInstrumentKind::Equity,
                    order_side: "BUY".to_owned(),
                    quantity: 1_000.0,
                    price_vnd: 22_000.0,
                    gross_amount_vnd: 22_000_000.0,
                    fee_vnd: 33_000.0,
                    tax_pit_vnd: 0.0,
                },
                ForensicTransactionInput {
                    tx_uid: "vcb_b1".to_owned(),
                    trade_date: dt_vcb_buy1,
                    symbol: "VCB".to_owned(),
                    canonical_ticker: "HOSE:VCB".to_owned(),
                    instrument_kind: ForensicInstrumentKind::Equity,
                    order_side: "BUY".to_owned(),
                    quantity: 500.0,
                    price_vnd: 46_000.0,
                    gross_amount_vnd: 23_000_000.0,
                    fee_vnd: 34_500.0,
                    tax_pit_vnd: 0.0,
                },
                ForensicTransactionInput {
                    tx_uid: "mbb_s1".to_owned(),
                    trade_date: dt_mbb_sell.clone(),
                    symbol: "MBB".to_owned(),
                    canonical_ticker: "HOSE:MBB".to_owned(),
                    instrument_kind: ForensicInstrumentKind::Equity,
                    order_side: "SELL".to_owned(),
                    quantity: 1_200.0,
                    price_vnd: 30_000.0,
                    gross_amount_vnd: 36_000_000.0,
                    fee_vnd: 54_000.0,
                    tax_pit_vnd: 36_000.0,
                },
                ForensicTransactionInput {
                    tx_uid: "vcb_b2_weeds".to_owned(),
                    trade_date: dt_vcb_buy2,
                    symbol: "VCB".to_owned(),
                    canonical_ticker: "HOSE:VCB".to_owned(),
                    instrument_kind: ForensicInstrumentKind::Equity,
                    order_side: "BUY".to_owned(),
                    quantity: 500.0,
                    price_vnd: 42_000.0,
                    gross_amount_vnd: 21_000_000.0,
                    fee_vnd: 31_500.0,
                    tax_pit_vnd: 0.0,
                },
                ForensicTransactionInput {
                    tx_uid: "mbb_pht".to_owned(),
                    trade_date: dt_mbb_rights,
                    symbol: "MBB".to_owned(),
                    canonical_ticker: "HOSE:MBB".to_owned(),
                    instrument_kind: ForensicInstrumentKind::Equity,
                    order_side: "BUY".to_owned(),
                    quantity: 200.0,
                    price_vnd: 10_000.0, // < Low_unadj (~30,000) * 0.90 -> rights issue!
                    gross_amount_vnd: 2_000_000.0,
                    fee_vnd: 0.0,
                    tax_pit_vnd: 0.0,
                },
            ],
            &[ForensicDividendInput {
                symbol: "MBB".to_owned(),
                ex_or_pay_date: dt_mbb_sell,
                stock_shares: 0,
                cash_vnd: 1_500_000.0,
            }],
            &[],
            &[
                ForensicSymbolMarketSeries {
                    symbol: "MBB".to_owned(),
                    canonical_ticker: "HOSE:MBB".to_owned(),
                    exchange: "HOSE".to_owned(),
                    splits_candles: mbb_candles.clone(),
                    unadjusted_candles: mbb_candles,
                    corporate_safe: true,
                },
                ForensicSymbolMarketSeries {
                    symbol: "VCB".to_owned(),
                    canonical_ticker: "HOSE:VCB".to_owned(),
                    exchange: "HOSE".to_owned(),
                    splits_candles: vcb_candles.clone(),
                    unadjusted_candles: vcb_candles,
                    corporate_safe: true,
                },
            ],
            &macro_map,
            &policy,
        );

        let mbb = rep.campaigns.iter().find(|c| c.symbol == "MBB").unwrap();
        assert!(mbb.seeded_from_opening);
        assert!(
            !mbb.mistake_codes
                .contains(&PersonalMistakeCode::M01CounterRegimeBuy),
            "Opening transfer + PHT rights issue (`fee == 0`) MUST be exempt from M01! Got {:?}",
            mbb.mistake_codes
        );
        assert_eq!(mbb.remaining_qty_nominal, 1_000.0); // 1000 + 1000 - 1200 + 200
        // Exact Engine A accounting identity:
        // sell_proceeds (36M) + cash_divs (1.5M) + cur_px (32k) * rem_qty (1000) - buy_cost (18M + 22M + 2M) - fees (33k + 90k) = 69.5M - 42.123M = +27,377,000 VND!
        let exact_expected = 36_000_000.0 + 1_500_000.0 + 32_000_000.0 - 42_000_000.0 - 123_000.0;
        assert!(
            (mbb.realized_net_pnl_vnd - exact_expected).abs() < 1e-3,
            "3-layer open PnL ({}) must equal exact cashflow identity ({exact_expected})!",
            mbb.realized_net_pnl_vnd
        );
        assert!(
            ((mbb.realized_partial_pnl_vnd + mbb.cash_dividends_vnd + mbb.open_unrealized_pnl_vnd)
                - exact_expected)
                .abs()
                < 1e-3
        );

        let vcb = rep.campaigns.iter().find(|c| c.symbol == "VCB").unwrap();
        assert!(
            vcb.is_cut_flowers_water_weeds,
            "VCB add-on buy 2 days after MBB winner trim MUST flag `is_cut_flowers_water_weeds`!"
        );
        assert!(
            vcb.mistake_codes
                .contains(&PersonalMistakeCode::M03AveragingDownLoser)
        );

        let gap = rep.six_gap_attribution.as_ref().unwrap();
        assert!(
            (gap.real_realized_net_pnl_vnd
                - (mbb.realized_partial_pnl_vnd + mbb.cash_dividends_vnd))
                .abs()
                < 1e-3
        );
        assert!(
            gap.system_disciplined_benchmark_pnl_vnd > 10_000_000.0,
            "Open partial profits on MBB must enter System Benchmark!"
        );
        let sum_impacts: f64 = gap.buckets.iter().map(|b| b.impact_vnd).sum();
        assert!((sum_impacts - gap.total_gap_real_minus_system_vnd).abs() < 1e-3);
    }

    #[test]
    fn v432_vn30f_exempt_from_m08_penny_and_open_campaign_matched_loss_exposes_3layer_pnl() {
        // 1. Derivatives (`HNX:VN30F1!` at 1,345.0) and Indices (`HOSE:VNINDEX` at 1,265.0) must NEVER emit `[M08]`
        let vn30f_verdict = evaluate_pretrade_deja_vu_guard(
            &PreTradeCandidateInput {
                symbol: "VN30F1!".to_owned(),
                canonical_ticker: "HNX:VN30F1!".to_owned(),
                side: "BUY".to_owned(),
                intended_entry_price_vnd: 1_345.0,
                raw_unadjusted_price_vnd: Some(1_345.0),
                corporate_safe: false,
                is_bo_cung: true,
                ..PreTradeCandidateInput::default()
            },
            &ForensicAdvisorPolicy::default(),
            None,
        );
        assert!(
            !vn30f_verdict
                .triggered_warnings
                .iter()
                .any(|w| w.short_code == "M08"),
            "HNX:VN30F1! at 1345.0 points must NEVER trigger M08 penny/BCTC warning!"
        );

        // Cash equity penny `< 10,000đ` MUST still trigger `[M08]`
        let penny_verdict = evaluate_pretrade_deja_vu_guard(
            &PreTradeCandidateInput {
                symbol: "HAG".to_owned(),
                canonical_ticker: "HOSE:HAG".to_owned(),
                side: "BUY".to_owned(),
                intended_entry_price_vnd: 8_500.0,
                raw_unadjusted_price_vnd: Some(8_500.0),
                ..PreTradeCandidateInput::default()
            },
            &ForensicAdvisorPolicy::default(),
            None,
        );
        assert!(
            penny_verdict
                .triggered_warnings
                .iter()
                .any(|w| w.short_code == "M08"),
            "Cash equity < 10,000đ must still trigger M08!"
        );

        // 2. Open campaign (`FPT`: `+193.5M` partial realized, `+4.8M` cash dividend, `-26.4M` open lot)
        let camps = vec![RealTradeCampaign {
            campaign_id: "camp_fpt_open".to_owned(),
            symbol: "FPT".to_owned(),
            canonical_ticker: "HOSE:FPT".to_owned(),
            status: "open".to_owned(),
            entry_date: "2022-07-19".to_owned(),
            exit_date: None,
            realized_partial_pnl_vnd: 193_500_000.0,
            cash_dividends_vnd: 4_800_000.0,
            open_unrealized_pnl_vnd: -26_400_000.0,
            realized_net_pnl_vnd: 171_900_000.0,
            remaining_qty_nominal: 1_000.0,
            remaining_wac_vnd: 132_000.0,
            ..RealTradeCampaign::default()
        }];
        let matched = extract_matched_symbol_past_losses(&camps, "HOSE:FPT", "2026-12-23", 3);
        assert_eq!(matched.len(), 1);
        let m = &matched[0];
        assert_eq!(m.status, "open");
        assert_eq!(m.exit_date, None);
        assert!((m.realized_partial_pnl_vnd - 193_500_000.0).abs() < 1e-3);
        assert!((m.cash_dividends_vnd - 4_800_000.0).abs() < 1e-3);
        assert!((m.open_unrealized_pnl_vnd - (-26_400_000.0)).abs() < 1e-3);
        assert!((m.open_unrealized_return_pct - (-20.0)).abs() < 1e-3);
    }

    #[test]
    fn v46_vn30f_t0_exempt_from_phase5_cash_equity_zero_slot_m01_veto() {
        let phase5_vn30f = evaluate_pretrade_deja_vu_guard(
            &PreTradeCandidateInput {
                symbol: "VN30F1!".to_owned(),
                canonical_ticker: "HNX:VN30F1!".to_owned(),
                side: "BUY".to_owned(),
                intended_entry_price_vnd: 1_676.0,
                intended_stop_loss_vnd: Some(1_664.0),
                intended_target_price_vnd: Some(1_700.0),
                intended_quantity: Some(2.0),
                current_nav_vnd: 757_850_000.0,
                current_cash_vnd: 74_203_067.0,
                open_holdings_count: 7,
                nine_ball_ceiling_code: "0/3".to_owned(),
                slot_gearbox_max: Some(0),
                vnindex_below_sma50: true,
                guard_change_alert: true,
                ..PreTradeCandidateInput::default()
            },
            &ForensicAdvisorPolicy::default(),
            None,
        );
        assert_ne!(
            phase5_vn30f.severity, "HARD_VETO",
            "VN30F1! T+0 must NOT be blocked by cash-equity 0-Slot M01 HARD_VETO in Phase 5!"
        );
        assert!(
            !phase5_vn30f
                .triggered_warnings
                .iter()
                .any(|w| w.short_code == "M01" || w.short_code == "M09"),
            "VN30F1! 2 HĐ (~7.5% NAV margin) must not emit M01 or Giữ 7/0 mã M09: {:?}",
            phase5_vn30f.triggered_warnings
        );
        assert!(
            phase5_vn30f.nine_ball_max_holdings >= 7,
            "VN30F1! must never report nine_ball_max_holdings == 0 (`Giữ 7/0 mã`), got {}",
            phase5_vn30f.nine_ball_max_holdings
        );
        assert!(
            (phase5_vn30f.projected_symbol_weight_pct - 7.52).abs() < 0.15,
            "VN30F1! 2 HĐ at 1,676 pts (17% VSD margin) should project ~7.52% of 757.85M NAV, got {}",
            phase5_vn30f.projected_symbol_weight_pct
        );

        // Cash equity under the same Phase 5 `0-Slot` regime MUST still emit `[M01]` `HARD_VETO`!
        let phase5_equity = evaluate_pretrade_deja_vu_guard(
            &PreTradeCandidateInput {
                symbol: "SSI".to_owned(),
                canonical_ticker: "HOSE:SSI".to_owned(),
                side: "BUY".to_owned(),
                intended_entry_price_vnd: 26_000.0,
                intended_quantity: Some(2_000.0),
                current_nav_vnd: 757_850_000.0,
                open_holdings_count: 7,
                nine_ball_ceiling_code: "0/3".to_owned(),
                slot_gearbox_max: Some(0),
                vnindex_below_sma50: true,
                ..PreTradeCandidateInput::default()
            },
            &ForensicAdvisorPolicy::default(),
            None,
        );
        assert_eq!(phase5_equity.severity, "HARD_VETO");
        assert_eq!(phase5_equity.nine_ball_max_holdings, 0);
        assert!(
            phase5_equity
                .triggered_warnings
                .iter()
                .any(|w| w.short_code == "M01")
        );
    }
}
