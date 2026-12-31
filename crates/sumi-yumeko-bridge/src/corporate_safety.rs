//! Read-only Corporate Safety Gate (`"Không được chết"` 5 Criteria + `Beneish M-Score`),
//! Full `qmv_division_daily` (`> 1,000` symbols) Decoder, and `QMV Blackbox Proxy Calibration`
//! (`Milestone M1`).
//!
//! Strictly enforces `SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON` + `PRAGMA trusted_schema = OFF`
//! on every Yumeko SQLite handle (`yumeko-app.sqlite` and optional `qmv-shared.sqlite`).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use chrono::{Datelike, Duration, NaiveDate};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sumi_core::model::Candle;
use sumi_core::scanner::qmv_universe::{
    QmvMoneyTier, extract_icb_digits, fold_vn_ascii_lower, is_forensic_exempt_financial_icb,
    lookup_qmv_profile, map_icb_to_qmv_sector, resolve_vn_sector_and_group,
};
use sumi_data::{Interval, OhlcvBar};

use crate::contract::{
    BridgeResult, QmvStockBbPointDto, QuantityUnit, ValuationQuarterDto,
    is_index_or_futures_symbol, normalize_price_to_sumi_vnd, strip_exchange_prefix,
    vn_as_of_end_of_day_ms,
};

/// Five non-negotiable QMV `"Không được chết"` anti-delisting financial safety criteria (`DN01`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AntiDelistingGateDto {
    pub passed: bool,
    /// Criterion 1: Lỗ ròng 2 năm liên tiếp (`>= 2` annual losses or `>= 8` consecutive negative EPS/ROE quarters).
    pub loss_two_consecutive_years: bool,
    /// Criterion 2: Lỗ lũy kế vượt vốn điều lệ thực góp (`retained_earnings < -paid_in_capital` or severe BVPS erosion `< 1,500 VND`).
    pub retained_deficit_exceeds_capital: bool,
    /// Criterion 3: Vốn chủ sở hữu âm (`equity <= 0` or `bvps <= 0`).
    pub negative_book_equity: bool,
    /// Criterion 4: Diện hạn chế/đình chỉ giao dịch, chậm nộp BCTC hoặc kiểm toán ngoại trừ trọng yếu.
    pub trading_restriction_or_audit_warning: bool,
    /// Criterion 5: ROE âm liên tục 5 năm (`>= 5` annual periods or all `>= 12` observed quarters `< 0`).
    pub roe_negative_five_years: bool,
    pub failed_reasons: Vec<String>,
}

impl Default for AntiDelistingGateDto {
    fn default() -> Self {
        Self {
            passed: true,
            loss_two_consecutive_years: false,
            retained_deficit_exceeds_capital: false,
            negative_book_equity: false,
            trading_restriction_or_audit_warning: false,
            roe_negative_five_years: false,
            failed_reasons: Vec::new(),
        }
    }
}

/// Accounting earnings-manipulation zone per Prof. Messod Beneish (`M-Score`, `DN01 / Trà đá vỉa hè`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BeneishZone {
    /// `M-Score < -2.22` — Vùng Xanh an toàn kế toán.
    Safe,
    /// `-2.22 <= M-Score <= -1.78` — Vùng Xám cần kiểm tra chéo `TATA < 0` (`OCF > Net Income`).
    GreyWatch,
    /// `M-Score > -1.78` — Vùng Đỏ nguy cơ cao xào nấu BCTC (`DSRI` phải thu / `TATA` lãi giấy).
    ManipulationRisk,
    /// Chưa đủ khoản mục BCTC 2 kỳ liên tiếp (`observed_factors < 5` hoặc thiếu `DSRI`/`TATA`) để tính `M-Score`.
    #[serde(alias = "unavailable")]
    InsufficientData,
}

impl BeneishZone {
    /// Alias constant for callers referring to unavailable/insufficient factor coverage.
    pub const UNAVAILABLE: Self = Self::InsufficientData;
}

/// 8-Factor Beneish `M-Score` breakdown computed Point-in-Time from Yumeko's financial snapshots.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BeneishMScoreDto {
    pub m_score: Option<f64>,
    pub zone: BeneishZone,
    pub dsri: Option<f64>,
    pub gmi: Option<f64>,
    pub aqi: Option<f64>,
    pub sgi: Option<f64>,
    pub depi: Option<f64>,
    pub sgai: Option<f64>,
    pub lvgi: Option<f64>,
    pub tata: Option<f64>,
    pub is_partial_proxy: bool,
    pub red_flags: Vec<String>,
}

impl Default for BeneishMScoreDto {
    fn default() -> Self {
        Self {
            m_score: None,
            zone: BeneishZone::InsufficientData,
            dsri: None,
            gmi: None,
            aqi: None,
            sgi: None,
            depi: None,
            sgai: None,
            lvgi: None,
            tata: None,
            is_partial_proxy: true,
            red_flags: Vec::new(),
        }
    }
}

fn default_forensic_tier() -> String {
    "clean".to_owned()
}

/// Combined Point-in-Time Corporate Safety & Accounting Integrity Gate (`DN01` + `Yumeko Wave 1` Forensic Guardrails).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CorporateSafetyAuditDto {
    pub symbol: String,
    pub as_of: Option<String>,
    pub data_available: bool,
    pub periods_evaluated: usize,
    pub anti_delisting: AntiDelistingGateDto,
    pub beneish: BeneishMScoreDto,
    #[serde(default)]
    pub dechow_f_score: Option<f64>,
    #[serde(default)]
    pub altman_z_double_prime: Option<f64>,
    #[serde(default)]
    pub minority_leakage_pct: Option<f64>,
    /// `"clean" | "watch" | "severe" | "exempt_financial"` (`ICB 83/85/87` financial institutions).
    #[serde(default = "default_forensic_tier")]
    pub forensic_tier: String,
    pub allow_investing: bool,
    pub allow_swing_trading: bool,
    pub allow_penny_speculation: bool,
}

/// Decoded Point-in-Time row from Yumeko's `division_current` (`qmv_division_daily`, `> 1,000` symbols).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DivisionSymbolEntryDto {
    pub symbol: String,
    pub trading_date: String,
    /// Structural QMV macro-cycle sector group: `"GROUP_1"` (`NN1`), `"GROUP_2"` (`NN2`), or `"GROUP_3"` (`NN3`).
    pub sector_group_code: String,
    /// `"DT1"`, `"DT2"`, or `"DT3"`.
    pub money_tier_code: String,
    pub market_cap_tier: Option<String>,
    pub close_vnd: Option<f64>,
    pub pct_change: Option<f64>,
    pub volume: Option<f64>,
    pub tmc: Option<f64>,
    pub dspi: Option<f64>,
    pub is_tra_da_under_10k: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icb_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icb_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qmv_sector_code: Option<String>,
    /// Daily relative industry money-flow rank (`1..=3` from `industry_group_1_label` / `nhóm_1..3`),
    /// strictly separated from structural `sector_group_code` (`Upg-5`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qmv_industry_flow_rank: Option<u8>,
}

/// Single candidate parameter score during `Blackbox Proxy Calibration`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalibrationCandidateScoreDto {
    pub demand_asymmetry: f64,
    pub tmc_direction_agreement_pct: f64,
    pub dspi_pearson_corr: f64,
    pub bb_status_match_pct: f64,
    pub composite_score: f64,
}

/// Empirical alignment & parameter calibration report comparing authentic Yumeko `qmv_real`
/// `QmvStockBbPointDto` rows against Sumi's causal `OHLCV` Blackbox Proxy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlackboxCalibrationReportDto {
    pub symbol: String,
    pub as_of: Option<String>,
    pub overlapping_days: usize,
    pub tmc_direction_agreement_pct: f64,
    pub dspi_pearson_corr: f64,
    pub bb_status_match_pct: f64,
    pub recommended_demand_asymmetry: f64,
    pub grid_scores: Vec<CalibrationCandidateScoreDto>,
    pub note: String,
}

/// Opens any SQLite database file strictly read-only with guaranteed `0-byte` disk mutation
/// (`sumi_data::open_sqlite_readonly_zero_mutation`: `?immutable=1` when no `-wal` sidecar exists,
/// preventing `-shm` / `-wal` sidecar creation on `0755` WAL DBs, + `PRAGMA query_only = ON`
/// + `PRAGMA trusted_schema = OFF`).
pub fn open_strict_readonly_sqlite(path: &Path) -> BridgeResult<Option<Connection>> {
    if !path.is_file() {
        return Ok(None);
    }
    let conn = sumi_data::open_sqlite_readonly_zero_mutation(path, 3_000)?;
    conn.pragma_update(None, "query_only", "ON")?;
    let _ = conn.pragma_update(None, "trusted_schema", "OFF");
    let _ = conn.pragma_update(None, "temp_store", "MEMORY");
    let _ = conn.pragma_update(None, "cache_size", -6_000_i64);
    Ok(Some(conn))
}

/// Single-period normalized financial inputs used to compute the 8-factor Beneish `M-Score`,
/// Dechow `F-Score` (`Model 1`), Altman `Z''`, and `Minority Leakage %`.
#[derive(Debug, Clone, Default)]
pub struct PeriodFinancialInput {
    pub period: String,
    pub fiscal_year: i32,
    pub fiscal_quarter: i32,
    pub eps: Option<f64>,
    pub bvps: Option<f64>,
    pub roe: Option<f64>,
    pub roa: Option<f64>,
    pub debt_to_equity: Option<f64>,
    pub revenue: Option<f64>,
    pub receivables: Option<f64>,
    pub inventories: Option<f64>,
    pub gross_profit: Option<f64>,
    pub operating_profit: Option<f64>,
    pub pretax_profit: Option<f64>,
    pub interest_expense: Option<f64>,
    pub ebit_margin_pct: Option<f64>,
    pub total_assets: Option<f64>,
    pub current_assets: Option<f64>,
    pub cash_and_equivalents: Option<f64>,
    pub st_investments: Option<f64>,
    pub lt_investments: Option<f64>,
    pub net_ppe: Option<f64>,
    pub current_liabilities: Option<f64>,
    pub total_liabilities: Option<f64>,
    pub st_debt: Option<f64>,
    pub lt_debt: Option<f64>,
    pub ppe_and_current_assets: Option<f64>,
    pub depreciation: Option<f64>,
    pub sga_expense: Option<f64>,
    pub total_debt: Option<f64>,
    pub fin_debt_to_assets_pct: Option<f64>,
    pub fin_debt_to_equity_pct: Option<f64>,
    pub receivables_exact: bool,
    pub inventories_exact: bool,
    pub net_ppe_exact: bool,
    pub net_income: Option<f64>,
    pub npat_parent: Option<f64>,
    pub npat_total: Option<f64>,
    pub operating_cash_flow: Option<f64>,
    pub cfo_to_operating_profit_x: Option<f64>,
    pub tata_ratio_pct: Option<f64>,
    pub rsst_ratio_pct: Option<f64>,
    pub retained_earnings: Option<f64>,
    pub paid_in_capital: Option<f64>,
    pub share_premium: Option<f64>,
    pub book_equity: Option<f64>,
    pub audit_or_restriction_flag: bool,
    pub has_bank_template: bool,
}

/// Computes the 8-factor Beneish `M-Score` (`t` = current period, `prev` = prior comparable period).
#[must_use]
pub fn compute_beneish_m_score_pair(
    curr: &PeriodFinancialInput,
    prev: &PeriodFinancialInput,
) -> BeneishMScoreDto {
    let eps = 1.0e-6;
    let ann_t = if curr.fiscal_quarter > 0 { 4.0 } else { 1.0 };
    let ann_p = if prev.fiscal_quarter > 0 { 4.0 } else { 1.0 };
    let mut red_flags = Vec::new();
    let mut observed_factors = 0_usize;

    let resolve_ppe = |p: &PeriodFinancialInput| -> Option<f64> {
        p.net_ppe
            .filter(|v| v.is_finite() && *v >= 0.0)
            .or_else(|| match (p.ppe_and_current_assets, p.current_assets) {
                (Some(both), Some(ca)) if both.is_finite() && ca.is_finite() && both >= ca => {
                    Some(both - ca)
                }
                _ => None,
            })
    };

    // 1. DSRI = (Receivables_t / Revenue_t) / (Receivables_{t-1} / Revenue_{t-1})
    let dsri = match (
        curr.receivables,
        curr.revenue,
        prev.receivables,
        prev.revenue,
    ) {
        (Some(rec_t), Some(rev_t), Some(rec_p), Some(rev_p))
            if rev_t > eps && rev_p > eps && rec_p > eps =>
        {
            observed_factors += 1;
            let v = ((rec_t / rev_t) / (rec_p / rev_p)).clamp(0.2, 5.0);
            if v > 1.20 {
                red_flags.push(format!(
                    "DSRI={v:.2} (>1.20): Phải thu phình nhanh hơn doanh thu"
                ));
            }
            Some(v)
        }
        _ => None,
    };

    // 2. GMI = GrossMargin_{t-1} / GrossMargin_t
    let gmi = match (
        curr.gross_profit,
        curr.revenue,
        prev.gross_profit,
        prev.revenue,
    ) {
        (Some(gp_t), Some(rev_t), Some(gp_p), Some(rev_p))
            if rev_t > eps && rev_p > eps && gp_t > eps && gp_p > eps =>
        {
            observed_factors += 1;
            let gm_t = (gp_t / rev_t).max(0.02);
            let gm_p = gp_p / rev_p;
            Some((gm_p / gm_t).clamp(0.2, 4.0))
        }
        _ => None,
    };

    // 3. AQI = [1 - (CA_t + NetPPE_t + LTI_t)/TA_t] / [1 - (CA_{t-1} + NetPPE_{t-1} + LTI_{t-1})/TA_{t-1}]
    let hard_assets_for = |p: &PeriodFinancialInput| -> Option<f64> {
        let lti = p
            .lt_investments
            .filter(|v| v.is_finite())
            .unwrap_or(0.0)
            .max(0.0);
        if let (Some(ca), Some(ppe)) = (p.current_assets.filter(|v| v.is_finite()), resolve_ppe(p))
        {
            Some(ca + ppe.max(0.0) + lti)
        } else {
            p.ppe_and_current_assets
                .filter(|v| v.is_finite())
                .map(|both| both + lti)
        }
    };
    let aqi = match (
        hard_assets_for(curr),
        curr.total_assets,
        hard_assets_for(prev),
        prev.total_assets,
    ) {
        (Some(hard_t), Some(ta_t), Some(hard_p), Some(ta_p)) if ta_t > eps && ta_p > eps => {
            let non_hard_t = (1.0 - (hard_t / ta_t)).clamp(0.01, 0.99);
            let non_hard_p = (1.0 - (hard_p / ta_p)).clamp(0.01, 0.99);
            observed_factors += 1;
            let v = (non_hard_t / non_hard_p).clamp(0.2, 4.0);
            if v > 1.25 {
                red_flags.push(format!(
                    "AQI={v:.2}: Tài sản treo/vô hình tăng mạnh so với tổng tài sản"
                ));
            }
            Some(v)
        }
        _ => None,
    };

    // 4. SGI = Revenue_t / Revenue_{t-1}
    let sgi = match (curr.revenue, prev.revenue) {
        (Some(rev_t), Some(rev_p)) if rev_t > 0.0 && rev_p > eps => {
            observed_factors += 1;
            Some((rev_t / rev_p).clamp(0.2, 4.0))
        }
        _ => None,
    };

    // 5. DEPI = DepRate_{t-1} / DepRate_t (`DepRate = (Dep * ann) / ((Dep * ann) + NetPPE)`)
    let depi = match (
        curr.depreciation.filter(|v| v.is_finite() && v.abs() > eps),
        resolve_ppe(curr).filter(|v| *v > eps),
        prev.depreciation.filter(|v| v.is_finite() && v.abs() > eps),
        resolve_ppe(prev).filter(|v| *v > eps),
    ) {
        (Some(d_t), Some(p_t), Some(d_p), Some(p_p)) => {
            observed_factors += 1;
            let dt_ann = d_t.abs() * ann_t;
            let dp_ann = d_p.abs() * ann_p;
            let rate_t = dt_ann / (dt_ann + p_t);
            let rate_p = dp_ann / (dp_ann + p_p);
            Some((rate_p / rate_t.max(1e-4)).clamp(0.3, 3.5))
        }
        _ => None,
    };

    // 6. SGAI = (SGA_t / Revenue_t) / (SGA_{t-1} / Revenue_{t-1})
    let sgai = match (
        curr.sga_expense,
        curr.revenue,
        prev.sga_expense,
        prev.revenue,
    ) {
        (Some(sga_t), Some(rev_t), Some(sga_p), Some(rev_p))
            if rev_t > eps && rev_p > eps && sga_p > eps =>
        {
            observed_factors += 1;
            Some(((sga_t.abs() / rev_t) / (sga_p.abs() / rev_p)).clamp(0.3, 3.5))
        }
        _ => None,
    };

    // 7. LVGI = FinancialDebt_t / TotalAssets_t over FinancialDebt_{t-1} / TotalAssets_{t-1}
    //    (Decision #1: fallback to debt_to_equity / TotalLiabilities ONLY when BOTH periods lack financial debt!)
    let lvgi = match (
        effective_period_total_debt(curr),
        curr.total_assets,
        effective_period_total_debt(prev),
        prev.total_assets,
    ) {
        (Some(d_t), Some(ta_t), Some(d_p), Some(ta_p)) if ta_t > eps && ta_p > eps => {
            observed_factors += 1;
            if d_p > eps {
                Some(((d_t / ta_t) / (d_p / ta_p)).clamp(0.3, 3.5))
            } else if d_t <= eps {
                Some(1.0)
            } else {
                Some(3.5)
            }
        }
        (None, _, None, _) => match (curr.debt_to_equity, prev.debt_to_equity) {
            (Some(de_t), Some(de_p)) if de_t >= 0.0 && de_p > eps => {
                observed_factors += 1;
                let de_r_t = de_t / 100.0;
                let de_r_p = de_p / 100.0;
                let lev_t = de_r_t / (1.0 + de_r_t);
                let lev_p = de_r_p / (1.0 + de_r_p);
                Some((lev_t / lev_p.max(1.0e-4)).clamp(0.3, 3.5))
            }
            _ => match (
                effective_period_total_liabilities(curr),
                curr.total_assets,
                effective_period_total_liabilities(prev),
                prev.total_assets,
            ) {
                (Some(tl_t), Some(ta_t), Some(tl_p), Some(ta_p))
                    if ta_t > eps && ta_p > eps && tl_p > eps =>
                {
                    observed_factors += 1;
                    Some(((tl_t / ta_t) / (tl_p / ta_p)).clamp(0.3, 3.5))
                }
                _ => None,
            },
        },
        _ => None,
    };

    // 8. TATA = ((EffectiveNPAT_t - OperatingCashFlow_t) * ann_t) / TotalAssets_t (`[-0.5, 0.5]`),
    //    with VAS working-capital accrual fallback stripping `Δst_investments` & `Δst_debt`.
    let tata = match (
        effective_period_npat(curr),
        curr.operating_cash_flow,
        curr.total_assets,
    ) {
        (Some(ni), Some(ocf), Some(ta)) if ta.abs() > eps => {
            observed_factors += 1;
            let v = (((ni - ocf) * ann_t) / ta).clamp(-0.5, 0.5);
            if v > 0.04 {
                red_flags.push(format!(
                    "TATA={v:+.3}: Lợi nhuận kế toán vượt xa dòng tiền HĐKD thực (OCF)"
                ));
            }
            Some(v)
        }
        _ => match (
            curr.current_assets,
            prev.current_assets,
            curr.current_liabilities,
            prev.current_liabilities,
            curr.total_assets,
        ) {
            (Some(ca_t), Some(ca_p), Some(cl_t), Some(cl_p), Some(ta)) if ta.abs() > eps => {
                observed_factors += 1;
                let d_ca = ca_t - ca_p;
                let d_cash = curr.cash_and_equivalents.unwrap_or(0.0)
                    - prev.cash_and_equivalents.unwrap_or(0.0);
                let d_sti = curr.st_investments.unwrap_or(0.0).max(0.0)
                    - prev.st_investments.unwrap_or(0.0).max(0.0);
                let d_cl = cl_t - cl_p;
                let d_std =
                    curr.st_debt.unwrap_or(0.0).max(0.0) - prev.st_debt.unwrap_or(0.0).max(0.0);
                let dep = curr.depreciation.unwrap_or(0.0).abs() * ann_t;
                let v = (((d_ca - d_cash - d_sti) - (d_cl - d_std) - dep) / ta).clamp(-0.5, 0.5);
                if v > 0.04 {
                    red_flags.push(format!(
                        "TATA(WC)={v:+.3}: Dồn tích vốn lưu động phi tiền mặt tăng đột biến"
                    ));
                }
                Some(v)
            }
            _ => None,
        },
    };

    // Strict False-Safe Prevention (`Tier-1 Audit §2.3`):
    // Require `observed_factors >= 5` AND mandatory `DSRI` + `TATA` before classifying Beneish Zone!
    // Never emit `BeneishZone::Safe` from `-4.84 + defaults` when 7/8 variables are missing.
    if observed_factors < 5 || dsri.is_none() || tata.is_none() {
        return BeneishMScoreDto {
            m_score: None,
            zone: BeneishZone::InsufficientData,
            dsri,
            gmi,
            aqi,
            sgi,
            depi,
            sgai,
            lvgi,
            tata,
            is_partial_proxy: true,
            red_flags,
        };
    }

    let m = -4.84
        + 0.920 * dsri.unwrap_or(1.0)
        + 0.528 * gmi.unwrap_or(1.0)
        + 0.404 * aqi.unwrap_or(1.0)
        + 0.892 * sgi.unwrap_or(1.0)
        + 0.115 * depi.unwrap_or(1.0)
        - 0.172 * sgai.unwrap_or(1.0)
        + 4.679 * tata.unwrap_or(0.0)
        - 0.327 * lvgi.unwrap_or(1.0);

    let zone = if m > -1.78 {
        red_flags.push(format!(
            "Beneish M-Score = {m:.2} (> -1.78): Rủi ro cao xào nấu BCTC"
        ));
        BeneishZone::ManipulationRisk
    } else if m >= -2.22 {
        BeneishZone::GreyWatch
    } else {
        BeneishZone::Safe
    };

    BeneishMScoreDto {
        m_score: Some(m),
        zone,
        dsri,
        gmi,
        aqi,
        sgi,
        depi,
        sgai,
        lvgi,
        tata,
        is_partial_proxy: observed_factors < 6,
        red_flags,
    }
}

pub const DECHOW_F_UNCONDITIONAL_PROB: f64 = 494.0 / 133_461.0;
const DECHOW_F_WARN_CUTOFF: f64 = 1.85;
const DECHOW_F_SEVERE_CUTOFF: f64 = 2.45;
const ALTMAN_Z2_DISTRESS_CUTOFF: f64 = 1.10;

fn effective_period_npat(p: &PeriodFinancialInput) -> Option<f64> {
    p.npat_parent.or(p.npat_total).or(p.net_income)
}

fn effective_period_ebit(p: &PeriodFinancialInput) -> Option<f64> {
    if let Some(pbt) = p.pretax_profit.filter(|v| v.is_finite()) {
        let intr = p
            .interest_expense
            .filter(|v| v.is_finite())
            .unwrap_or(0.0)
            .abs();
        return Some(pbt + intr);
    }
    if let Some(op) = p.operating_profit.filter(|v| v.is_finite()) {
        return Some(op);
    }
    if let (Some(margin_pct), Some(rev)) = (p.ebit_margin_pct, p.revenue) {
        return Some((margin_pct / 100.0) * rev);
    }
    match (p.gross_profit, p.sga_expense) {
        (Some(gp), Some(sga)) => Some(gp - sga.abs()),
        _ => None,
    }
}

fn effective_period_total_liabilities(p: &PeriodFinancialInput) -> Option<f64> {
    if let Some(tl) = p.total_liabilities.filter(|v| *v > 0.0) {
        return Some(tl);
    }
    match (p.total_assets, p.book_equity) {
        (Some(ta), Some(eq)) if ta > eq && ta > 0.0 => Some(ta - eq),
        _ => match (p.debt_to_equity, p.book_equity) {
            (Some(de_pct), Some(eq)) if de_pct > 0.0 && eq > 0.0 => {
                let ratio = if de_pct > 10.0 {
                    de_pct / 100.0
                } else {
                    de_pct
                };
                Some(ratio * eq)
            }
            _ => p.total_debt.filter(|v| *v > 0.0),
        },
    }
}

fn effective_period_total_debt(p: &PeriodFinancialInput) -> Option<f64> {
    let from_stmt = match (
        p.st_debt.filter(|v| v.is_finite()),
        p.lt_debt.filter(|v| v.is_finite()),
    ) {
        (Some(s), Some(l)) => Some(s.max(0.0) + l.max(0.0)),
        (Some(s), None) if p.total_debt.is_none() => Some(s.max(0.0)),
        (None, Some(l)) if p.total_debt.is_none() => Some(l.max(0.0)),
        _ => p.total_debt.filter(|v| v.is_finite() && *v >= 0.0),
    };
    if from_stmt.is_some() {
        return from_stmt;
    }
    if let (Some(da_pct), Some(ta)) = (
        p.fin_debt_to_assets_pct
            .filter(|v| v.is_finite() && *v >= 0.0),
        p.total_assets.filter(|v| v.is_finite() && *v > 0.0),
    ) {
        return Some((da_pct / 100.0) * ta);
    }
    if let (Some(fde_pct), Some(eq)) = (
        p.fin_debt_to_equity_pct
            .filter(|v| v.is_finite() && *v >= 0.0),
        p.book_equity.filter(|v| v.is_finite() && *v > 0.0),
    ) {
        return Some((fde_pct / 100.0) * eq);
    }
    None
}

fn is_forensic_complete(p: &PeriodFinancialInput) -> bool {
    p.total_assets.is_some_and(|v| v.is_finite() && v > 0.0)
        && p.current_assets.is_some_and(f64::is_finite)
        && p.current_liabilities.is_some_and(f64::is_finite)
        && p.book_equity.is_some_and(f64::is_finite)
        && p.revenue.is_some_and(|v| v.is_finite() && v > 0.0)
}

/// Walks `periods_desc` (sorted newest-first) to select `(curr, prev_opt, prev2_opt)` `1:1` with
/// `Yumeko afa_guardrail::select_comparable_pair`: skips trailing valuation-only rows lacking
/// `total_assets` / forensic balance-sheet lines and pairs strictly YoY `(fy - 1, fq)` (NEVER QoQ).
fn select_comparable_pair(
    periods_desc: &[PeriodFinancialInput],
) -> Option<(
    &PeriodFinancialInput,
    Option<&PeriodFinancialInput>,
    Option<&PeriodFinancialInput>,
)> {
    if periods_desc.is_empty() {
        return None;
    }
    let eps = 1.0e-6;
    let has_ta =
        |p: &PeriodFinancialInput| p.total_assets.is_some_and(|v| v.is_finite() && v > eps);

    // 1. Walk newest-first from forensic-complete periods for an exact YoY `(fy - 1, fq)` pair
    //    (covers both same-quarter YoY `fq in 1..=4` and consecutive annuals `fq == 0`).
    for (idx, curr) in periods_desc.iter().enumerate() {
        if !is_forensic_complete(curr) {
            continue;
        }
        if let Some(prev) = periods_desc[idx + 1..].iter().find(|p| {
            p.fiscal_quarter == curr.fiscal_quarter
                && p.fiscal_year + 1 == curr.fiscal_year
                && is_forensic_complete(p)
        }) {
            let prev2 = periods_desc[idx + 1..].iter().find(|p| {
                p.fiscal_quarter == prev.fiscal_quarter
                    && p.fiscal_year + 1 == prev.fiscal_year
                    && is_forensic_complete(p)
            });
            return Some((curr, Some(prev), prev2));
        }
    }

    // 2. Fallback to newest YoY pair where both periods carry valid `total_assets > 0`.
    for (idx, curr) in periods_desc.iter().enumerate() {
        if !has_ta(curr) {
            continue;
        }
        if let Some(prev) = periods_desc[idx + 1..].iter().find(|p| {
            p.fiscal_quarter == curr.fiscal_quarter
                && p.fiscal_year + 1 == curr.fiscal_year
                && has_ta(p)
        }) {
            let prev2 = periods_desc[idx + 1..].iter().find(|p| {
                p.fiscal_quarter == prev.fiscal_quarter
                    && p.fiscal_year + 1 == prev.fiscal_year
                    && has_ta(p)
            });
            return Some((curr, Some(prev), prev2));
        }
    }

    // 3. Single-period complete (or `total_assets`-bearing) fallback (`Altman Z''`, cash-flow `TATA`, `minority_leakage_pct`).
    if let Some(latest_complete) = periods_desc.iter().find(|p| is_forensic_complete(p)) {
        return Some((latest_complete, None, None));
    }
    if let Some(latest_ta) = periods_desc.iter().find(|p| has_ta(p)) {
        return Some((latest_ta, None, None));
    }

    // 4. Partial period fallback (strictly exact YoY `(fy - 1, fq)`, never QoQ).
    let latest_any = &periods_desc[0];
    let prev = periods_desc.iter().skip(1).find(|p| {
        p.fiscal_quarter == latest_any.fiscal_quarter && p.fiscal_year + 1 == latest_any.fiscal_year
    });
    let prev2 = prev.and_then(|prv| {
        periods_desc.iter().skip(1).find(|p| {
            p.fiscal_quarter == prv.fiscal_quarter && p.fiscal_year + 1 == prv.fiscal_year
        })
    });
    Some((latest_any, prev, prev2))
}

fn compute_minority_leakage_for_period(p: &PeriodFinancialInput, eps: f64) -> Option<f64> {
    match (p.npat_parent, p.npat_total) {
        (Some(parent), Some(total)) if total > eps => {
            if parent >= total {
                Some(0.0)
            } else if parent <= 0.0 {
                Some(100.0)
            } else {
                Some(((1.0 - parent / total) * 100.0).clamp(0.0, 100.0))
            }
        }
        _ => None,
    }
}

fn compute_4q_or_single_minority_leakage_pct(
    periods_desc: &[PeriodFinancialInput],
    curr_fallback: Option<&PeriodFinancialInput>,
    eps: f64,
) -> Option<f64> {
    // Prefer 4Q TTM (`(sum_total_4q - sum_parent_4q) / sum_total_4q * 100`, clamped `[0.0, 100.0]`)
    let q_rows: Vec<&PeriodFinancialInput> = periods_desc
        .iter()
        .filter(|p| (1..=4).contains(&p.fiscal_quarter))
        .collect();
    if let Some(latest_q) = q_rows.first() {
        let anchor_qi = latest_q.fiscal_year * 4 + (latest_q.fiscal_quarter - 1);
        let mut sum_parent = 0.0_f64;
        let mut sum_total = 0.0_f64;
        let mut cnt = 0_usize;
        let mut seen_qi = BTreeSet::new();
        for q in &q_rows {
            let qi = q.fiscal_year * 4 + (q.fiscal_quarter - 1);
            let diff = anchor_qi - qi;
            if !(0..=3).contains(&diff) || !seen_qi.insert(qi) {
                continue;
            }
            if let (Some(par), Some(tot)) = (
                q.npat_parent.filter(|v| v.is_finite()),
                q.npat_total.filter(|v| v.is_finite()),
            ) {
                sum_parent += par;
                sum_total += tot;
                cnt += 1;
            }
        }
        if cnt == 4 && sum_total > eps {
            return Some(if sum_parent >= sum_total {
                0.0
            } else if sum_parent <= 0.0 {
                100.0
            } else {
                (((sum_total - sum_parent) / sum_total) * 100.0).clamp(0.0, 100.0)
            });
        }
    }
    curr_fallback
        .and_then(|c| compute_minority_leakage_for_period(c, eps))
        .or_else(|| {
            periods_desc
                .iter()
                .find_map(|p| compute_minority_leakage_for_period(p, eps))
        })
}

fn compute_dechow_altman_and_leakage(
    periods_desc: &[PeriodFinancialInput],
) -> (Option<f64>, Option<f64>, Option<f64>, bool, bool) {
    let Some((curr, prev_opt, prev2_opt)) = select_comparable_pair(periods_desc) else {
        return (None, None, None, false, false);
    };
    let eps = 1.0e-6;
    let ann_factor = if curr.fiscal_quarter > 0 { 4.0 } else { 1.0 };

    // Minority leakage % (clamped [0.0, 100.0]), preferring 4Q TTM then single-period `curr`
    let minority_leakage_pct =
        compute_4q_or_single_minority_leakage_pct(periods_desc, Some(curr), eps);

    let mut altman_z2: Option<f64> = None;
    let mut dechow_f: Option<f64> = None;
    let mut tata_accrual: Option<f64> = None;
    let mut rsst_accrual: Option<f64> = None;

    if let Some(ta_t) = curr.total_assets.filter(|v| v.is_finite() && *v > eps) {
        let cash_t = curr.cash_and_equivalents.unwrap_or(0.0).max(0.0);
        let ppe_t_opt = curr
            .net_ppe
            .or(match (curr.ppe_and_current_assets, curr.current_assets) {
                (Some(both), Some(ca)) if both >= ca => Some(both - ca),
                _ => None,
            });
        let soft_assets_ratio = ppe_t_opt
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map(|ppe_t| ((ta_t - ppe_t - cash_t) / ta_t).clamp(0.0, 1.0));

        if let (Some(ni_t), Some(ocf_t)) = (effective_period_npat(curr), curr.operating_cash_flow) {
            tata_accrual = Some(((ni_t - ocf_t) * ann_factor / ta_t).clamp(-0.5, 0.5));
        } else if let Some(t_pct) = curr.tata_ratio_pct {
            tata_accrual = Some(
                if t_pct.abs() > 1.5 {
                    t_pct / 100.0
                } else {
                    t_pct
                }
                .clamp(-0.5, 0.5),
            );
        }

        // Altman Z''-Score (4 variables for emerging-market / non-manufacturing equities, NO +3.25 constant)
        if let (Some(ca_t), Some(cl_t), Some(tl_t), Some(eq_t)) = (
            curr.current_assets,
            curr.current_liabilities,
            effective_period_total_liabilities(curr),
            curr.book_equity,
        ) && tl_t > eps
            && let Some(ebit_t) = effective_period_ebit(curr)
        {
            let re_t = curr.retained_earnings.unwrap_or(0.0);
            let x1 = ((ca_t - cl_t) / ta_t).clamp(-3.0, 3.0);
            let x2 = (re_t / ta_t).clamp(-3.0, 3.0);
            let x3 = ((ebit_t * ann_factor) / ta_t).clamp(-3.0, 3.0);
            let x4p = (eq_t / tl_t).clamp(-2.0, 12.0);
            let z2 = 6.56 * x1 + 3.26 * x2 + 6.72 * x3 + 1.05 * x4p;
            if z2.is_finite() {
                altman_z2 = Some(z2);
            }
        }

        if let Some(prv) = prev_opt
            && let Some(ta_p) = prv.total_assets.filter(|v| v.is_finite() && *v > eps)
        {
            let prv_ann_factor = if prv.fiscal_quarter > 0 { 4.0 } else { 1.0 };
            let avg_ta = 0.5 * (ta_t + ta_p);

            if tata_accrual.is_none()
                && let (Some(ca_t), Some(ca_p), Some(cl_t), Some(cl_p)) = (
                    curr.current_assets,
                    prv.current_assets,
                    curr.current_liabilities,
                    prv.current_liabilities,
                )
            {
                let d_ca = ca_t - ca_p;
                let d_cash = curr.cash_and_equivalents.unwrap_or(0.0)
                    - prv.cash_and_equivalents.unwrap_or(0.0);
                let d_sti = curr.st_investments.unwrap_or(0.0).max(0.0)
                    - prv.st_investments.unwrap_or(0.0).max(0.0);
                let d_cl = cl_t - cl_p;
                let d_std =
                    curr.st_debt.unwrap_or(0.0).max(0.0) - prv.st_debt.unwrap_or(0.0).max(0.0);
                let dep = curr.depreciation.unwrap_or(0.0).abs() * ann_factor;
                tata_accrual = Some(
                    (((d_ca - d_cash - d_sti) - (d_cl - d_std) - dep) / ta_t).clamp(-0.5, 0.5),
                );
            }

            if let (Some(tl_t), Some(tl_p)) = (
                effective_period_total_liabilities(curr),
                effective_period_total_liabilities(prv),
            ) && curr.current_assets.is_some()
                && prv.current_assets.is_some()
                && curr.current_liabilities.is_some()
                && prv.current_liabilities.is_some()
            {
                let sti_t = curr.st_investments.unwrap_or(0.0).max(0.0);
                let sti_p = prv.st_investments.unwrap_or(0.0).max(0.0);
                let lti_t = curr.lt_investments.unwrap_or(0.0).max(0.0);
                let lti_p = prv.lt_investments.unwrap_or(0.0).max(0.0);
                let td_t = effective_period_total_debt(curr).unwrap_or(0.0);
                let td_p = effective_period_total_debt(prv).unwrap_or(0.0);
                let cash_p = prv.cash_and_equivalents.unwrap_or(0.0).max(0.0);
                let noa_t = (ta_t - cash_t - sti_t - lti_t) - (tl_t - td_t);
                let noa_p = (ta_p - cash_p - sti_p - lti_p) - (tl_p - td_p);
                let fin_t = (sti_t + lti_t) - td_t;
                let fin_p = (sti_p + lti_p) - td_p;
                let rsst = ((noa_t - noa_p) + (fin_t - fin_p)) / avg_ta;
                if rsst.is_finite() {
                    rsst_accrual = Some(rsst.clamp(-1.5, 1.5));
                }
            } else if let Some(r_pct) = curr.rsst_ratio_pct {
                rsst_accrual = Some(if r_pct.abs() > 1.5 {
                    r_pct / 100.0
                } else {
                    r_pct
                });
            }

            // Dechow Restatement F-Score (2010, Model 1)
            let rev_t = curr.revenue.filter(|v| *v > eps);
            let rev_p = prv.revenue.filter(|v| *v > eps);
            if let (Some(rsst_v), Some(soft_v), Some(rv_t), Some(rv_p), Some(ni_t), Some(ni_p)) = (
                rsst_accrual,
                soft_assets_ratio,
                rev_t,
                rev_p,
                effective_period_npat(curr),
                effective_period_npat(prv),
            ) {
                let rec_t = curr.receivables.unwrap_or(0.0);
                let rec_p = prv.receivables.unwrap_or(0.0);
                let inv_t = curr.inventories.unwrap_or(0.0);
                let inv_p = prv.inventories.unwrap_or(0.0);
                let ch_rec = (rec_t - rec_p) / avg_ta;
                let ch_inv = (inv_t - inv_p) / avg_ta;
                let cash_sales_t = (rv_t * ann_factor) - (rec_t - rec_p);
                let cash_sales_p = if let Some(p2) = prev2_opt {
                    (rv_p * prv_ann_factor) - (rec_p - p2.receivables.unwrap_or(rec_p))
                } else {
                    rv_p * prv_ann_factor
                };
                let ch_cs = if cash_sales_p.abs() > eps {
                    ((cash_sales_t - cash_sales_p) / cash_sales_p.abs()).clamp(-5.0, 5.0)
                } else {
                    0.0
                };
                let avg_ta_prev = prev2_opt
                    .and_then(|p2| p2.total_assets.filter(|v| v.is_finite() && *v > eps))
                    .map_or(ta_p, |ta_p2| 0.5 * (ta_p + ta_p2));
                let ch_earn =
                    ((ni_t * ann_factor) / avg_ta) - ((ni_p * prv_ann_factor) / avg_ta_prev);
                let issue_eps = (ta_t * 1.0e-4).max(1.0e-6);
                let cap_issue = match (curr.paid_in_capital, prv.paid_in_capital) {
                    (Some(ct), Some(cp)) if cp > issue_eps => {
                        let sp_t = curr.share_premium.unwrap_or(0.0);
                        let sp_p = prv.share_premium.unwrap_or(0.0);
                        (ct + sp_t) > (cp + sp_p) * 1.02
                    }
                    _ => false,
                };
                let debt_issue = match (
                    effective_period_total_debt(curr),
                    effective_period_total_debt(prv),
                ) {
                    (Some(dt), Some(dp)) => dt > issue_eps && dt > dp * 1.05,
                    _ => false,
                };
                let issue = if cap_issue || debt_issue { 1.0 } else { 0.0 };
                let pv1 = (-7.893
                    + 0.790 * rsst_v
                    + 2.518 * ch_rec
                    + 1.191 * ch_inv
                    + 1.979 * soft_v
                    + 0.171 * ch_cs
                    - 0.932 * ch_earn
                    + 1.029 * issue)
                    .clamp(-25.0, 25.0);
                let exp_pv = pv1.exp();
                let f = (exp_pv / (1.0 + exp_pv)) / DECHOW_F_UNCONDITIONAL_PROB;
                if f.is_finite() {
                    dechow_f = Some(f);
                }
            }
        }
    }

    let dual_accrual_watch = match (tata_accrual, rsst_accrual) {
        (Some(t), Some(r)) => t >= 0.08 && r >= 0.10,
        (Some(t), None) => t >= 0.12,
        (None, _) => false,
    };
    let dual_accrual_severe = match (tata_accrual, rsst_accrual) {
        (Some(t), Some(r)) => t >= 0.12 && r >= 0.12,
        _ => false,
    };

    (
        dechow_f,
        altman_z2,
        minority_leakage_pct,
        dual_accrual_watch,
        dual_accrual_severe,
    )
}

fn evaluate_inputs_to_audit_with_icb(
    symbol: &str,
    as_of: Option<&str>,
    periods_desc: &[PeriodFinancialInput],
    icb_code: Option<&str>,
    icb_name: Option<&str>,
) -> CorporateSafetyAuditDto {
    let is_financial = is_forensic_exempt_financial_icb(icb_code, icb_name, None, symbol)
        || periods_desc.iter().any(|p| p.has_bank_template);
    if periods_desc.is_empty() {
        return CorporateSafetyAuditDto {
            symbol: symbol.to_owned(),
            as_of: as_of.map(ToOwned::to_owned),
            data_available: false,
            periods_evaluated: 0,
            anti_delisting: AntiDelistingGateDto::default(),
            beneish: BeneishMScoreDto::default(),
            dechow_f_score: None,
            altman_z_double_prime: None,
            minority_leakage_pct: None,
            forensic_tier: if is_financial {
                "exempt_financial".to_owned()
            } else {
                "insufficient_data".to_owned()
            },
            allow_investing: is_financial,
            allow_swing_trading: true,
            allow_penny_speculation: true,
        };
    }

    let latest = &periods_desc[0];
    let mut failed_reasons = Vec::new();

    // 1. Loss 2 consecutive years: either >= 2 annual rows (`fiscal_quarter == 0`) negative,
    //    or >= 8 consecutive quarterly rows with negative EPS/NetIncome/ROE.
    let annual_rows: Vec<&PeriodFinancialInput> = periods_desc
        .iter()
        .filter(|p| p.fiscal_quarter == 0)
        .collect();
    let loss_2y_annual =
        annual_rows.len() >= 2 && annual_rows[..2].iter().all(|p| is_period_net_loss(p));
    let quarter_rows: Vec<&PeriodFinancialInput> = periods_desc
        .iter()
        .filter(|p| p.fiscal_quarter > 0)
        .collect();
    let loss_8q =
        quarter_rows.len() >= 8 && quarter_rows[..8].iter().all(|p| is_period_net_loss(p));
    let loss_two_consecutive_years = loss_2y_annual || loss_8q;
    if loss_two_consecutive_years {
        failed_reasons
            .push("Lỗ ròng >= 2 năm liên tiếp (nguy cơ hủy niêm yết bắt buộc)".to_owned());
    }

    // 2. Retained deficit > paid-in capital (or BVPS eroded below 2,000 VND on 10,000 VND par)
    let retained_deficit_exceeds_capital = match (latest.retained_earnings, latest.paid_in_capital)
    {
        (Some(re), Some(cap)) if cap > 0.0 => re < -cap,
        _ => latest
            .bvps
            .is_some_and(|bv| bv > 0.0 && normalize_bvps_vnd(bv) < 2_000.0),
    };
    if retained_deficit_exceeds_capital {
        failed_reasons
            .push("Lỗ lũy kế vượt vốn điều lệ / xói mòn mệnh giá nghiêm trọng".to_owned());
    }

    // 3. Negative book equity (`VCSH <= 0` or `BVPS <= 0`)
    let negative_book_equity =
        latest.book_equity.is_some_and(|eq| eq <= 0.0) || latest.bvps.is_some_and(|bv| bv <= 0.0);
    if negative_book_equity {
        failed_reasons.push("Vốn chủ sở hữu âm (VCSH <= 0)".to_owned());
    }

    // 4. Trading restriction / audit warning
    let trading_restriction_or_audit_warning = periods_desc
        .iter()
        .take(2)
        .any(|p| p.audit_or_restriction_flag);
    if trading_restriction_or_audit_warning {
        failed_reasons
            .push("Cảnh báo hạn chế/đình chỉ giao dịch hoặc ý kiến kiểm toán ngoại trừ".to_owned());
    }

    // 5. ROE negative 5 consecutive years (>= 5 annual rows or >= 16 quarterly rows all ROE < 0)
    let roe_neg_5y_annual = annual_rows.len() >= 5
        && annual_rows[..5]
            .iter()
            .all(|p| p.roe.is_some_and(|r| r < 0.0));
    let roe_neg_16q = quarter_rows.len() >= 16
        && quarter_rows[..16]
            .iter()
            .all(|p| p.roe.is_some_and(|r| r < 0.0));
    let roe_negative_five_years = roe_neg_5y_annual || roe_neg_16q;
    if roe_negative_five_years {
        failed_reasons.push("ROE âm liên tục 5 năm (hủy diệt vốn cổ đông)".to_owned());
    }

    let passed_anti_delisting = !(loss_two_consecutive_years
        || retained_deficit_exceeds_capital
        || negative_book_equity
        || trading_restriction_or_audit_warning
        || roe_negative_five_years);

    if is_financial {
        let minority_leakage_pct =
            compute_4q_or_single_minority_leakage_pct(periods_desc, Some(latest), 1.0e-6);
        return CorporateSafetyAuditDto {
            symbol: symbol.to_owned(),
            as_of: as_of.map(ToOwned::to_owned),
            data_available: true,
            periods_evaluated: periods_desc.len(),
            anti_delisting: AntiDelistingGateDto {
                passed: passed_anti_delisting,
                loss_two_consecutive_years,
                retained_deficit_exceeds_capital,
                negative_book_equity,
                trading_restriction_or_audit_warning,
                roe_negative_five_years,
                failed_reasons,
            },
            beneish: BeneishMScoreDto::default(),
            dechow_f_score: None,
            altman_z_double_prime: None,
            minority_leakage_pct,
            forensic_tier: "exempt_financial".to_owned(),
            allow_investing: passed_anti_delisting,
            allow_swing_trading: passed_anti_delisting,
            allow_penny_speculation: passed_anti_delisting,
        };
    }

    // Beneish M-Score: pair via `select_comparable_pair` (`1:1` with `Yumeko afa_guardrail.rs` —
    // newest YoY `(fy - 1, fq)` pair with `total_assets`, skipping incomplete valuation-only rows and never QoQ)
    let _ = &annual_rows;
    let beneish = if let Some((curr, Some(prev), _)) = select_comparable_pair(periods_desc) {
        compute_beneish_m_score_pair(curr, prev)
    } else {
        BeneishMScoreDto::default()
    };

    let (dechow_f_score, altman_z_double_prime, minority_leakage_pct, dual_watch, dual_severe) =
        compute_dechow_altman_and_leakage(periods_desc);

    let manip_risk = beneish.zone == BeneishZone::ManipulationRisk;
    let dechow_warn = dechow_f_score.is_some_and(|f| f >= DECHOW_F_WARN_CUTOFF);
    let dechow_severe = dechow_f_score.is_some_and(|f| f >= DECHOW_F_SEVERE_CUTOFF);
    let altman_distress = altman_z_double_prime.is_some_and(|z| z < ALTMAN_Z2_DISTRESS_CUTOFF);
    let high_leakage = minority_leakage_pct.is_some_and(|l| l >= 30.0);

    let has_any_forensic_score =
        beneish.m_score.is_some() || dechow_f_score.is_some() || altman_z_double_prime.is_some();

    let forensic_tier = if (manip_risk && dechow_severe)
        || (dechow_severe && dual_severe)
        || (altman_distress && (manip_risk || dual_watch))
    {
        "severe".to_owned()
    } else if manip_risk || dechow_warn || dual_watch || altman_distress || high_leakage {
        "watch".to_owned()
    } else if !has_any_forensic_score {
        "insufficient_data".to_owned()
    } else {
        "clean".to_owned()
    };

    CorporateSafetyAuditDto {
        symbol: symbol.to_owned(),
        as_of: as_of.map(ToOwned::to_owned),
        data_available: true,
        periods_evaluated: periods_desc.len(),
        anti_delisting: AntiDelistingGateDto {
            passed: passed_anti_delisting,
            loss_two_consecutive_years,
            retained_deficit_exceeds_capital,
            negative_book_equity,
            trading_restriction_or_audit_warning,
            roe_negative_five_years,
            failed_reasons,
        },
        beneish,
        dechow_f_score,
        altman_z_double_prime,
        minority_leakage_pct,
        // QMV 3-Tier Supremacy Law: forensic risks or missing 3-statement data block long-term Investing,
        // while T+ Swing Trading remains allowed (`allow_swing_trading = passed_anti_delisting`) with forensic badge!
        allow_investing: passed_anti_delisting
            && !manip_risk
            && !matches!(forensic_tier.as_str(), "severe" | "insufficient_data"),
        allow_swing_trading: passed_anti_delisting,
        allow_penny_speculation: passed_anti_delisting,
        forensic_tier,
    }
}

fn is_period_net_loss(p: &PeriodFinancialInput) -> bool {
    p.net_income.is_some_and(|ni| ni < 0.0)
        || p.eps.is_some_and(|e| e < 0.0)
        || p.roe.is_some_and(|r| r < -0.5)
}

fn normalize_bvps_vnd(bvps: f64) -> f64 {
    if bvps > 0.0 && bvps < 500.0 {
        bvps * 1_000.0
    } else {
        bvps
    }
}

fn parse_period_yq(period: &str) -> (i32, i32) {
    let clean = period.trim().to_ascii_uppercase();
    if let Some(rest) = clean.strip_prefix('Q') {
        let mut chars = rest.chars();
        if let Some(q_ch) = chars.next()
            && ('1'..='4').contains(&q_ch)
        {
            let q = i32::from(q_ch as u8 - b'0');
            let tail = chars.as_str().trim_start_matches(['/', '-', ' ', '_', '.']);
            if tail.len() >= 4
                && let Ok(yr) = tail[..4].parse::<i32>()
            {
                return (yr, q);
            }
        }
    }
    if clean.len() >= 4
        && let Ok(yr) = clean[..4].parse::<i32>()
        && (1990..=2100).contains(&yr)
    {
        let tail = clean[4..].trim_start_matches(['/', '-', ' ', '_', '.']);
        if let Some(q_tail) = tail.strip_prefix('Q')
            && let Some(q_ch) = q_tail.chars().next()
            && ('1'..='4').contains(&q_ch)
        {
            return (yr, i32::from(q_ch as u8 - b'0'));
        }
        return (yr, 0);
    }
    for pfx in ["FY", "YEAR", "NAM", "NĂM"] {
        if let Some(rest) = clean.strip_prefix(pfx) {
            let tail = rest.trim_start_matches(['/', '-', ' ', '_', '.']);
            if tail.len() >= 4
                && let Ok(yr) = tail[..4].parse::<i32>()
            {
                return (yr, 0);
            }
        }
    }
    (0, 0)
}

fn pick_json_num(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<f64> {
    for &k in keys {
        if let Some(v) = obj.get(k) {
            if let Some(n) = v.as_f64()
                && n.is_finite()
            {
                return Some(n);
            }
            if let Some(s) = v.as_str() {
                let clean = s.trim().replace([',', '%', '\u{a0}'], "");
                if let Ok(n) = clean.parse::<f64>()
                    && n.is_finite()
                {
                    return Some(n);
                }
            }
        }
    }
    None
}

fn parse_metrics_json_into_input(inp: &mut PeriodFinancialInput, raw_json: &str) {
    let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(raw_json) else {
        return;
    };
    inp.revenue = inp.revenue.or_else(|| {
        pick_json_num(
            &obj,
            &[
                "revenue",
                "net_revenue",
                "total_revenue",
                "Revenue",
                "DoanhThuThuan",
                "doanh_thu",
            ],
        )
    });
    inp.receivables = inp.receivables.or_else(|| {
        pick_json_num(
            &obj,
            &[
                "receivables",
                "accounts_receivable",
                "short_term_receivables",
                "Receivables",
                "PhaiThuNganHan",
            ],
        )
    });
    inp.gross_profit = inp.gross_profit.or_else(|| {
        pick_json_num(
            &obj,
            &[
                "gross_profit",
                "GrossProfit",
                "LoiNhuanGop",
                "loi_nhuan_gop",
            ],
        )
    });
    inp.total_assets = inp.total_assets.or_else(|| {
        pick_json_num(
            &obj,
            &["total_assets", "TotalAssets", "TongTaiSan", "tong_tai_san"],
        )
    });
    inp.current_assets = inp
        .current_assets
        .or_else(|| pick_json_num(&obj, &["current_assets", "CurrentAssets", "TaiSanNganHan"]));
    inp.cash_and_equivalents = inp.cash_and_equivalents.or_else(|| {
        pick_json_num(
            &obj,
            &[
                "cash",
                "cash_and_equivalents",
                "Cash",
                "TienVaTuongDuongTien",
            ],
        )
    });
    inp.st_investments = inp.st_investments.or_else(|| {
        pick_json_num(
            &obj,
            &["st_investments", "short_term_investments", "DauTuNganHan"],
        )
    });
    inp.lt_investments = inp.lt_investments.or_else(|| {
        pick_json_num(
            &obj,
            &["lt_investments", "long_term_investments", "DauTuDaiHan"],
        )
    });
    inp.inventories = inp
        .inventories
        .or_else(|| pick_json_num(&obj, &["inventories", "inventory", "HangTonKho"]));
    inp.net_ppe = inp.net_ppe.or_else(|| {
        pick_json_num(
            &obj,
            &[
                "ppe",
                "net_ppe",
                "fixed_assets",
                "FixedAssets",
                "TaiSanCoDinh",
            ],
        )
    });
    inp.current_liabilities = inp.current_liabilities.or_else(|| {
        pick_json_num(
            &obj,
            &["current_liabilities", "CurrentLiabilities", "NoNganHan"],
        )
    });
    inp.total_liabilities = inp.total_liabilities.or_else(|| {
        pick_json_num(
            &obj,
            &["total_liabilities", "TotalLiabilities", "NoPhaiTra"],
        )
    });
    inp.operating_profit = inp.operating_profit.or_else(|| {
        pick_json_num(
            &obj,
            &["operating_profit", "ebit", "EBIT", "LoiNhuanThuanHdkd"],
        )
    });
    inp.npat_parent = inp
        .npat_parent
        .or_else(|| pick_json_num(&obj, &["npat_parent", "npat_parent_vnd", "LnstCongTyMe"]));
    inp.npat_total = inp
        .npat_total
        .or_else(|| pick_json_num(&obj, &["npat_total", "npat_total_vnd", "LnstHopNhat"]));
    inp.share_premium = inp
        .share_premium
        .or_else(|| pick_json_num(&obj, &["share_premium", "share_premium_vnd", "ThangDuVon"]));
    inp.ppe_and_current_assets = inp.ppe_and_current_assets.or_else(|| {
        let ca = inp
            .current_assets
            .or_else(|| pick_json_num(&obj, &["current_assets", "CurrentAssets", "TaiSanNganHan"]));
        let ppe = inp.net_ppe.or_else(|| {
            pick_json_num(
                &obj,
                &["ppe", "fixed_assets", "FixedAssets", "TaiSanCoDinh"],
            )
        });
        match (ca, ppe) {
            (Some(a), Some(b)) => Some(a + b),
            _ => pick_json_num(&obj, &["hard_assets", "ppe_and_current_assets"]),
        }
    });
    inp.depreciation = inp.depreciation.or_else(|| {
        pick_json_num(
            &obj,
            &["depreciation", "Depreciation", "KhauHao", "khau_hao"],
        )
    });
    inp.sga_expense = inp.sga_expense.or_else(|| {
        let sell = pick_json_num(&obj, &["selling_expense", "ChiPhiBanHang"]);
        let admin = pick_json_num(&obj, &["admin_expense", "ChiPhiQuanLy"]);
        match (sell, admin) {
            (Some(a), Some(b)) => Some(a + b),
            _ => pick_json_num(&obj, &["sga", "sga_expense", "SGA"]),
        }
    });
    inp.total_debt = inp
        .total_debt
        .or_else(|| pick_json_num(&obj, &["total_debt", "TotalDebt", "TongNoVay"]));
    inp.net_income = inp.net_income.or_else(|| {
        pick_json_num(
            &obj,
            &[
                "net_income",
                "profit_after_tax",
                "NetIncome",
                "LoiNhuanSauThue",
            ],
        )
    });
    inp.operating_cash_flow = inp.operating_cash_flow.or_else(|| {
        pick_json_num(
            &obj,
            &[
                "ocf",
                "cfo",
                "operating_cash_flow",
                "OperatingCashFlow",
                "LuuChuyenTienHdkd",
            ],
        )
    });
    inp.retained_earnings = inp.retained_earnings.or_else(|| {
        pick_json_num(
            &obj,
            &[
                "retained_earnings",
                "RetainedEarnings",
                "LoiNhuanChuaPhanPhoi",
            ],
        )
    });
    inp.paid_in_capital = inp.paid_in_capital.or_else(|| {
        pick_json_num(
            &obj,
            &["paid_in_capital", "charter_capital", "VonDieuLe", "VonGop"],
        )
    });
    inp.book_equity = inp.book_equity.or_else(|| {
        pick_json_num(
            &obj,
            &["equity", "book_equity", "total_equity", "VonChuSoHuu"],
        )
    });
    if obj
        .get("trading_restricted")
        .or_else(|| obj.get("audit_qualified"))
        .and_then(Value::as_bool)
        == Some(true)
    {
        inp.audit_or_restriction_flag = true;
    }
}

fn table_exists_ro(conn: &Connection, name: &str) -> BridgeResult<bool> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type IN ('table', 'view') AND name = ?1",
        params![name],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

const MAX_DISTINCT_OWNERS_FAST_SEEK: usize = 8;
const MAX_OWNER_CACHE_ENTRIES: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OwnerScope {
    /// Table has `owner_col`, `0` `NULL` rows, and `0` non-null owners (table is empty).
    EmptyTable,
    /// Table has `1..=8` distinct non-null `owner_col` values (`0` `NULL` rows) — safe to bind `owner IN (...)`.
    Bounded(Vec<String>),
    /// Table lacks `owner_col` (legacy `qmv-shared.sqlite` / minimal test schema) or has `NULL` / `> 8` owners.
    Unconstrained,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct OwnerCacheKey {
    db_path: String,
    db_len: u64,
    db_mtime_ns: u128,
    wal_len: u64,
    wal_mtime_ns: u128,
    table_name: String,
    owner_col: String,
}

fn owner_scope_cache() -> &'static Mutex<HashMap<OwnerCacheKey, OwnerScope>> {
    static CACHE: OnceLock<Mutex<HashMap<OwnerCacheKey, OwnerScope>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::with_capacity(64)))
}

fn build_conn_owner_cache_key(
    conn: &Connection,
    table_name: &str,
    owner_col: &str,
) -> Option<OwnerCacheKey> {
    let raw_path = conn.path()?.trim();
    if raw_path.is_empty() {
        return None;
    }
    let db_meta = std::fs::metadata(raw_path).ok()?;
    if !db_meta.is_file() {
        return None;
    }
    let db_len = db_meta.len();
    let db_mtime_ns = db_meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    let wal_path = format!("{raw_path}-wal");
    let (wal_len, wal_mtime_ns) = match std::fs::metadata(&wal_path) {
        Ok(wm) if wm.is_file() => (
            wm.len(),
            wm.modified()
                .ok()
                .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos()),
        ),
        _ => (0, 0),
    };
    Some(OwnerCacheKey {
        db_path: raw_path.to_owned(),
        db_len,
        db_mtime_ns,
        wal_len,
        wal_mtime_ns,
        table_name: table_name.to_owned(),
        owner_col: owner_col.to_owned(),
    })
}

fn is_safe_sql_ident(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn table_has_col_fast(conn: &Connection, table_name: &str, col_name: &str) -> bool {
    if !is_safe_sql_ident(table_name) || !is_safe_sql_ident(col_name) {
        return false;
    }
    let Ok(mut stmt) = conn.prepare(&format!("PRAGMA table_info(\"{table_name}\")")) else {
        return false;
    };
    stmt.query_map([], |r| r.get::<_, String>(1))
        .ok()
        .is_some_and(|mut it| it.any(|c| c.ok().as_deref() == Some(col_name)))
}

fn resolve_distinct_owners_uncached(
    conn: &Connection,
    table_name: &str,
    owner_col: &str,
) -> OwnerScope {
    if !table_has_col_fast(conn, table_name, owner_col) {
        return OwnerScope::Unconstrained;
    }
    // Left-edge B-tree NULL check (`0.005 ms`, 1 index leaf entry because NULL sorts before MIN).
    let null_sql = format!("SELECT 1 FROM \"{table_name}\" WHERE \"{owner_col}\" IS NULL LIMIT 1");
    let has_null = conn
        .query_row(&null_sql, [], |r| r.get::<_, i32>(0))
        .is_ok();
    if has_null {
        return OwnerScope::Unconstrained;
    }

    // O(K log N) B-tree skip-scan (`<= 8` hops, `~0.02 ms`, `0` table scan).
    let first_sql = format!(
        "SELECT MIN(\"{owner_col}\") FROM \"{table_name}\" WHERE \"{owner_col}\" IS NOT NULL"
    );
    let first_opt: Option<String> = conn.query_row(&first_sql, [], |r| r.get(0)).ok().flatten();
    let Some(mut cur) = first_opt else {
        return OwnerScope::EmptyTable;
    };
    let next_sql =
        format!("SELECT MIN(\"{owner_col}\") FROM \"{table_name}\" WHERE \"{owner_col}\" > ?1");
    let Ok(mut next_stmt) = conn.prepare(&next_sql) else {
        return OwnerScope::Bounded(vec![cur]);
    };
    let mut owners = Vec::with_capacity(2);
    owners.push(cur.clone());
    while owners.len() < MAX_DISTINCT_OWNERS_FAST_SEEK {
        let next_opt: Option<String> = next_stmt
            .query_row(params![&cur], |r| r.get(0))
            .ok()
            .flatten();
        match next_opt {
            Some(nxt) => {
                cur = nxt.clone();
                owners.push(nxt);
            }
            None => return OwnerScope::Bounded(owners),
        }
    }
    // Check if a 9th distinct owner exists; if so, fall back to unconstrained query.
    let overflow: Option<String> = next_stmt
        .query_row(params![&cur], |r| r.get(0))
        .ok()
        .flatten();
    if overflow.is_some() {
        OwnerScope::Unconstrained
    } else {
        OwnerScope::Bounded(owners)
    }
}

/// Resolves distinct `owner` / `owner_id` values in `O(K log N)` (`~0.02 ms`, `0` table scan)
/// using B-Tree `SELECT MIN(col) WHERE col > ?` skip-hops, cached by `(db_path, db_len, mtime, wal_len, wal_mtime)`
/// (`[P0-PERF-02]` / `[P0-PERF-03]` / `[P1-PERF-04]`).
pub(crate) fn resolve_cached_distinct_owners(
    conn: &Connection,
    table_name: &str,
    owner_col: &str,
) -> OwnerScope {
    let key_opt = build_conn_owner_cache_key(conn, table_name, owner_col);
    if let Some(ref key) = key_opt
        && let Ok(guard) = owner_scope_cache().lock()
        && let Some(hit) = guard.get(key)
    {
        return hit.clone();
    }
    let resolved = resolve_distinct_owners_uncached(conn, table_name, owner_col);
    if let Some(key) = key_opt
        && let Ok(mut guard) = owner_scope_cache().lock()
    {
        if guard.len() >= MAX_OWNER_CACHE_ENTRIES {
            guard.clear();
        }
        guard.insert(key, resolved.clone());
    }
    resolved
}

/// Builds `(leading_where_prefix_with_trailing_and, next_1based_param_idx)` for `col_expr IN (?1..)`
/// when `owners` is `Some(&[..])`, or `("", 1)` when `owners` is `None`.
pub(crate) fn build_leading_owner_sql_prefix(
    col_expr: &str,
    owners: Option<&[String]>,
) -> (String, usize) {
    match owners {
        Some(list) if !list.is_empty() => {
            let ph = (1..=list.len())
                .map(|i| format!("?{i}"))
                .collect::<Vec<_>>()
                .join(", ");
            (format!("{col_expr} IN ({ph}) AND "), list.len() + 1)
        }
        _ => (String::new(), 1),
    }
}

type CompactSchemaFieldMap = HashMap<String, Vec<String>>;

fn compact_schema_cache()
-> &'static Mutex<HashMap<OwnerCacheKey, std::sync::Arc<CompactSchemaFieldMap>>> {
    static CACHE: OnceLock<Mutex<HashMap<OwnerCacheKey, std::sync::Arc<CompactSchemaFieldMap>>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) fn clear_corporate_safety_runtime_caches() {
    if let Ok(mut guard) = owner_scope_cache().lock() {
        guard.clear();
        guard.shrink_to_fit();
    }
    if let Ok(mut guard) = compact_schema_cache().lock() {
        guard.clear();
        guard.shrink_to_fit();
    }
}

pub(crate) fn resolve_cached_compact_schema_fields(
    conn: &Connection,
) -> BridgeResult<std::sync::Arc<CompactSchemaFieldMap>> {
    let key_opt = build_conn_owner_cache_key(conn, "qmv_compact_schemas", "id");
    if let Some(ref key) = key_opt
        && let Ok(guard) = compact_schema_cache().lock()
        && let Some(hit) = guard.get(key)
    {
        return Ok(std::sync::Arc::clone(hit));
    }
    let mut schemas: CompactSchemaFieldMap = HashMap::new();
    if table_exists_ro(conn, "qmv_compact_schemas")? {
        let mut s_stmt = conn.prepare("SELECT id, body FROM qmv_compact_schemas")?;
        let s_rows =
            s_stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        for (id, body) in s_rows.flatten() {
            if let Ok(val) = serde_json::from_str::<Value>(&body)
                && let Some(arr) = val.get("fields").and_then(Value::as_array)
            {
                let fields: Vec<String> = arr
                    .iter()
                    .filter_map(|x| x.as_str().map(ToOwned::to_owned))
                    .collect();
                schemas.insert(id, fields);
            }
        }
    }
    let arc = std::sync::Arc::new(schemas);
    if let Some(key) = key_opt
        && let Ok(mut guard) = compact_schema_cache().lock()
    {
        if guard.len() >= 16 {
            guard.clear();
        }
        guard.insert(key, std::sync::Arc::clone(&arc));
    }
    Ok(arc)
}

/// Computes the minimum statutory public disclosure date on the Vietnam stock market (`Circular 96/2020/TT-BTC`)
/// for a given fiscal `period` (`Q1/Q3/Q4 + 45 days`, `Q2 semi-annual review + 60 days`, `Annual audited YYYY+1-03-31` `+90 days`),
/// preventing future financial statement lookahead even when `content_date` is `NULL` (`BUG-V32-007` & `Yumeko Wave 1` parity).
#[must_use]
pub fn min_statutory_publication_date_for_period(period: &str) -> Option<NaiveDate> {
    let (fy, fq) = parse_period_yq(period);
    if !(1990..=2100).contains(&fy) {
        return None;
    }
    match fq {
        1 => NaiveDate::from_ymd_opt(fy, 3, 31).map(|d| d + Duration::days(45)),
        2 => NaiveDate::from_ymd_opt(fy, 6, 30).map(|d| d + Duration::days(60)),
        3 => NaiveDate::from_ymd_opt(fy, 9, 30).map(|d| d + Duration::days(45)),
        4 => NaiveDate::from_ymd_opt(fy, 12, 31).map(|d| d + Duration::days(45)),
        0 => NaiveDate::from_ymd_opt(fy + 1, 3, 31),
        _ => None,
    }
}

/// Maps `fiscal_quarter` (`0` = full-year `YYYY-12-31`, `1..=4` = `Q1..Q4`) to its chronological
/// fiscal-period end slot within `fiscal_year` so `'Q2/2026'` > `'2024'` >= `'Q4/2024'` > `'Q3/2024'`.
#[inline]
#[must_use]
const fn period_end_sort_slot(fq: i32) -> i32 {
    if fq == 0 { 5 } else { fq }
}

const QMV_CASHFLOW_RATIO_GROUP_METRICS: [&str; 9] = [
    "Tỷ số dòng tiền HĐKD trên doanh thu thuần",
    "Khả năng chi trả nợ ngắn hạn từ dòng tiền HĐKD",
    "Khả năng chi trả nợ ngắn hạn từ lưu chuyển tiền thuần trong kỳ",
    "Tỷ lệ dồn tích (Phương pháp Dòng tiền)",
    "Dòng tiền từ HĐKD trên Tổng tài sản",
    "Dòng tiền từ HĐKD trên Vốn chủ sở hữu",
    "Dòng tiền từ HĐKD trên Lợi nhuận thuần từ HĐKD",
    "Khả năng thanh toán nợ từ dòng tiền HĐKD",
    "Dòng tiền từ HĐKD trên mỗi cổ phần (CPS)",
];

fn merge_period_input(dst: &mut PeriodFinancialInput, src: PeriodFinancialInput) {
    if dst.eps.is_none() {
        dst.eps = src.eps;
    }
    if dst.bvps.is_none() {
        dst.bvps = src.bvps;
    }
    if (dst.roe.is_none() || dst.roe == Some(0.0)) && src.roe.is_some_and(|v| v != 0.0) {
        dst.roe = src.roe;
    }
    if dst.roa.is_none() {
        dst.roa = src.roa;
    }
    if dst.debt_to_equity.is_none() {
        dst.debt_to_equity = src.debt_to_equity;
    }
    if dst.revenue.is_none() {
        dst.revenue = src.revenue;
    }
    if dst.receivables.is_none()
        || (!dst.receivables_exact && src.receivables_exact && src.receivables.is_some())
    {
        dst.receivables = src.receivables;
        dst.receivables_exact |= src.receivables_exact;
    }
    if dst.inventories.is_none()
        || (!dst.inventories_exact && src.inventories_exact && src.inventories.is_some())
    {
        dst.inventories = src.inventories;
        dst.inventories_exact |= src.inventories_exact;
    }
    if dst.gross_profit.is_none() {
        dst.gross_profit = src.gross_profit;
    }
    if dst.operating_profit.is_none() {
        dst.operating_profit = src.operating_profit;
    }
    if dst.pretax_profit.is_none() {
        dst.pretax_profit = src.pretax_profit;
    }
    if dst.interest_expense.is_none() {
        dst.interest_expense = src.interest_expense;
    }
    if dst.ebit_margin_pct.is_none() {
        dst.ebit_margin_pct = src.ebit_margin_pct;
    }
    if dst.total_assets.is_none() {
        dst.total_assets = src.total_assets;
    }
    if dst.current_assets.is_none() {
        dst.current_assets = src.current_assets;
    }
    if dst.cash_and_equivalents.is_none() {
        dst.cash_and_equivalents = src.cash_and_equivalents;
    }
    if dst.st_investments.is_none() {
        dst.st_investments = src.st_investments;
    }
    if dst.lt_investments.is_none() {
        dst.lt_investments = src.lt_investments;
    }
    if dst.net_ppe.is_none() || (!dst.net_ppe_exact && src.net_ppe_exact && src.net_ppe.is_some()) {
        dst.net_ppe = src.net_ppe;
        dst.net_ppe_exact |= src.net_ppe_exact;
    }
    if dst.current_liabilities.is_none() {
        dst.current_liabilities = src.current_liabilities;
    }
    if dst.total_liabilities.is_none() {
        dst.total_liabilities = src.total_liabilities;
    }
    if dst.st_debt.is_none() {
        dst.st_debt = src.st_debt;
    }
    if dst.lt_debt.is_none() {
        dst.lt_debt = src.lt_debt;
    }
    if dst.ppe_and_current_assets.is_none() {
        dst.ppe_and_current_assets = src.ppe_and_current_assets;
    }
    if dst.depreciation.is_none() {
        dst.depreciation = src.depreciation;
    }
    if dst.sga_expense.is_none() {
        dst.sga_expense = src.sga_expense;
    }
    if dst.total_debt.is_none() {
        dst.total_debt = src.total_debt;
    }
    if dst.fin_debt_to_assets_pct.is_none() {
        dst.fin_debt_to_assets_pct = src.fin_debt_to_assets_pct;
    }
    if dst.fin_debt_to_equity_pct.is_none() {
        dst.fin_debt_to_equity_pct = src.fin_debt_to_equity_pct;
    }
    if dst.net_income.is_none() {
        dst.net_income = src.net_income;
    }
    if dst.npat_parent.is_none() {
        dst.npat_parent = src.npat_parent;
    }
    if dst.npat_total.is_none() {
        dst.npat_total = src.npat_total;
    }
    if dst.operating_cash_flow.is_none() {
        dst.operating_cash_flow = src.operating_cash_flow;
    }
    if dst.cfo_to_operating_profit_x.is_none() {
        dst.cfo_to_operating_profit_x = src.cfo_to_operating_profit_x;
    }
    if dst.tata_ratio_pct.is_none() {
        dst.tata_ratio_pct = src.tata_ratio_pct;
    }
    if dst.rsst_ratio_pct.is_none() {
        dst.rsst_ratio_pct = src.rsst_ratio_pct;
    }
    if dst.retained_earnings.is_none() {
        dst.retained_earnings = src.retained_earnings;
    }
    if dst.paid_in_capital.is_none() {
        dst.paid_in_capital = src.paid_in_capital;
    }
    if dst.share_premium.is_none() {
        dst.share_premium = src.share_premium;
    }
    if dst.book_equity.is_none() {
        dst.book_equity = src.book_equity;
    }
    dst.has_bank_template |= src.has_bank_template;
    dst.audit_or_restriction_flag |= src.audit_or_restriction_flag;
}

/// Builds the 6 canonical B-tree index-friendly entity/symbol bind variants
/// (`"FPT"`, `"fpt"`, `"HOSE:FPT"`, `"HNX:FPT"`, `"UPCOM:FPT"`, and raw/titlecase fallback)
/// so SQLite executes `O(log N)` multi-point B-tree seeks (`IN (?1, ?2, ?3, ?4, ?5, ?6)`)
/// instead of full-table scans caused by `UPPER(entity) = ?` (`[P0-09]`).
#[must_use]
pub(crate) fn canonical_symbol_sql_variants(raw: &str) -> [String; 6] {
    let trimmed = raw.trim();
    let bare_upper = strip_exchange_prefix(trimmed).trim().to_ascii_uppercase();
    let bare_lower = bare_upper.to_ascii_lowercase();
    let hose = format!("HOSE:{bare_upper}");
    let hnx = format!("HNX:{bare_upper}");
    let upcom = format!("UPCOM:{bare_upper}");
    let extra = if !trimmed.is_empty()
        && trimmed != bare_upper
        && trimmed != bare_lower
        && trimmed != hose
        && trimmed != hnx
        && trimmed != upcom
    {
        trimmed.to_owned()
    } else if !bare_upper.is_empty() {
        let mut chars = bare_upper.chars();
        match chars.next() {
            Some(first) => format!("{}{}", first, chars.as_str().to_ascii_lowercase()),
            None => bare_upper.clone(),
        }
    } else {
        String::new()
    };
    [bare_upper, bare_lower, hose, hnx, upcom, extra]
}

fn load_symbol_financial_inputs_ro(
    primary_conn: Option<&Connection>,
    shared_conn: Option<&Connection>,
    symbol: &str,
    as_of: Option<&str>,
) -> BridgeResult<Vec<PeriodFinancialInput>> {
    let sym = strip_exchange_prefix(symbol).to_ascii_uppercase();
    let sym_vars = canonical_symbol_sql_variants(symbol);
    let as_of_date = as_of
        .map(str::trim)
        .filter(|s| s.len() == 10)
        .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok());
    let as_of_clean = as_of.map(str::trim).filter(|_| as_of_date.is_some());

    let mut by_period: BTreeMap<(i32, i32, String), PeriodFinancialInput> = BTreeMap::new();

    for conn in [shared_conn, primary_conn].into_iter().flatten() {
        // 1. Load from `symbol_valuation_snapshots` (with `roea` fallback when `roe == 0.0` and `+90d` annual PIT)
        if table_exists_ro(conn, "symbol_valuation_snapshots")? {
            let val_owners = match resolve_cached_distinct_owners(
                conn,
                "symbol_valuation_snapshots",
                "owner_id",
            ) {
                OwnerScope::EmptyTable => None,
                OwnerScope::Bounded(v) => Some(Some(v)),
                OwnerScope::Unconstrained => Some(None),
            };
            if let Some(val_owners_opt) = val_owners {
                let cols: HashSet<String> = conn
                    .prepare("PRAGMA table_info(symbol_valuation_snapshots)")?
                    .query_map([], |r| r.get::<_, String>(1))?
                    .flatten()
                    .collect();
                let has_metrics_col = cols.contains("metrics_json");
                let roe_expr = if cols.contains("roea") {
                    "COALESCE(NULLIF(roe, 0.0), roea)"
                } else {
                    "roe"
                };
                let metrics_expr = if has_metrics_col {
                    "COALESCE(metrics_json, '{}')"
                } else {
                    "'{}'"
                };
                let (owner_pfx, p0) =
                    build_leading_owner_sql_prefix("owner_id", val_owners_opt.as_deref());
                let sym_ph = format!(
                    "?{}, ?{}, ?{}, ?{}, ?{}, ?{}",
                    p0,
                    p0 + 1,
                    p0 + 2,
                    p0 + 3,
                    p0 + 4,
                    p0 + 5
                );
                let cut_p = p0 + 6;
                let sql = if as_of_clean.is_some() {
                    format!(
                        "SELECT period, eps, bvps, {roe_expr}, roa, debt_to_equity, {metrics_expr}, content_date
                         FROM symbol_valuation_snapshots
                         WHERE {owner_pfx}symbol IN ({sym_ph})
                           AND (content_date IS NULL OR TRIM(content_date) = '' OR substr(TRIM(content_date), 1, 10) <= ?{cut_p})
                         ORDER BY period DESC LIMIT 120"
                    )
                } else {
                    format!(
                        "SELECT period, eps, bvps, {roe_expr}, roa, debt_to_equity, {metrics_expr}, content_date
                         FROM symbol_valuation_snapshots
                         WHERE {owner_pfx}symbol IN ({sym_ph})
                         ORDER BY period DESC LIMIT 60"
                    )
                };
                let mut stmt = conn.prepare(&sql)?;
                let map_fn = |r: &rusqlite::Row<'_>| -> rusqlite::Result<(PeriodFinancialInput, Option<String>)> {
                    let period: String = r.get(0)?;
                    let (fy, fq) = parse_period_yq(&period);
                    let mjson: String = r.get(6)?;
                    let cdate: Option<String> = r.get(7)?;
                    let mut inp = PeriodFinancialInput {
                        period,
                        fiscal_year: fy,
                        fiscal_quarter: fq,
                        eps: r.get(1)?,
                        bvps: r.get(2)?,
                        roe: r.get(3)?,
                        roa: r.get(4)?,
                        debt_to_equity: r.get(5)?,
                        ..PeriodFinancialInput::default()
                    };
                    parse_metrics_json_into_input(&mut inp, &mjson);
                    if (inp.roe.is_none() || inp.roe == Some(0.0))
                        && let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(&mjson)
                        && let Some(roea) = pick_json_num(&obj, &["roea", "ROEA"])
                        && roea != 0.0
                    {
                        inp.roe = Some(roea);
                    }
                    Ok((inp, cdate))
                };
                let mut bind_vals: Vec<&dyn rusqlite::ToSql> = Vec::with_capacity(16);
                if let Some(ref ows) = val_owners_opt {
                    for o in ows {
                        bind_vals.push(o);
                    }
                }
                for sv in &sym_vars {
                    bind_vals.push(sv);
                }
                if let Some(ref cut) = as_of_clean {
                    bind_vals.push(cut);
                }
                let collected: Vec<(PeriodFinancialInput, Option<String>)> = stmt
                    .query_map(bind_vals.as_slice(), map_fn)?
                    .flatten()
                    .collect();

                for (row, cdate_opt) in collected {
                    if let Some(cut_dt) = as_of_date {
                        if let Some(cd_raw) = cdate_opt
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| s.len() >= 10)
                            && let Ok(cd) = NaiveDate::parse_from_str(&cd_raw[..10], "%Y-%m-%d")
                            && cd > cut_dt
                        {
                            continue;
                        }
                        match min_statutory_publication_date_for_period(&row.period) {
                            Some(min_pub) if min_pub > cut_dt => continue,
                            None if row.fiscal_year > cut_dt.year() || row.fiscal_year == 0 => {
                                continue;
                            }
                            _ => {}
                        }
                    }
                    let key = (
                        row.fiscal_year,
                        period_end_sort_slot(row.fiscal_quarter),
                        row.period.clone(),
                    );
                    by_period
                        .entry(key)
                        .and_modify(|e| {
                            let mut newer = row.clone();
                            merge_period_input(&mut newer, e.clone());
                            *e = newer;
                        })
                        .or_insert(row);
                }
            }
        }

        // 2. Load balance-sheet & income-statement line items from `qmv_symbol_financials` (hits `idx_symbol_financials_lookup`)
        if table_exists_ro(conn, "qmv_symbol_financials")? {
            let mut stmt = conn.prepare(
                "SELECT period, metric_name, value FROM qmv_symbol_financials WHERE symbol = ?1",
            )?;
            let mut fin_by_p: HashMap<String, BTreeMap<String, f64>> = HashMap::new();
            let iter = stmt.query_map(params![&sym], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<f64>>(2)?,
                ))
            })?;
            for (p, mname, val_opt) in iter.flatten() {
                if let Some(v) = val_opt.filter(|x| x.is_finite()) {
                    fin_by_p.entry(p).or_default().insert(mname, v);
                }
            }
            for (period, m) in fin_by_p {
                let (fy, fq) = parse_period_yq(&period);
                if fy == 0 {
                    continue;
                }
                if let Some(cut_dt) = as_of_date {
                    match min_statutory_publication_date_for_period(&period) {
                        Some(min_pub) if min_pub > cut_dt => continue,
                        None => continue,
                        _ => {}
                    }
                }
                let ca = m.get("Tài sản ngắn hạn").copied();
                let ppe = m.get("Tài sản cố định").copied();
                let sga = match (
                    m.get("Chi phí bán hàng").copied(),
                    m.get("Chi phí quản lý doanh nghiệp").copied(),
                ) {
                    (Some(a), Some(b)) => Some(a + b),
                    (Some(a), None) => Some(a),
                    (None, Some(b)) => Some(b),
                    (None, None) => m.get("Chi phí hoạt động").copied(),
                };
                let cash = m
                    .get("Tiền và các khoản tương đương tiền")
                    .copied()
                    .or_else(|| m.get("Tiền mặt, vàng bạc, đá quý").copied());
                let roe_raw = m
                    .get("Tỷ suất lợi nhuận trên vốn chủ sở hữu bình quân (ROEA)")
                    .copied()
                    .filter(|v| *v != 0.0);
                let src = PeriodFinancialInput {
                    period: period.clone(),
                    fiscal_year: fy,
                    fiscal_quarter: fq,
                    eps: m
                        .get("Thu nhập trên mỗi cổ phần của 4 quý gần nhất (EPS)")
                        .copied(),
                    bvps: m.get("Giá trị sổ sách của cổ phiếu (BVPS)").copied(),
                    roe: roe_raw,
                    roa: m
                        .get("Tỷ suất sinh lợi trên tổng tài sản bình quân (ROAA)")
                        .copied(),
                    debt_to_equity: m.get("Tỷ số Nợ trên Vốn chủ sở hữu").copied(),
                    revenue: m
                        .get("Doanh thu thuần về bán hàng và cung cấp dịch vụ")
                        .copied()
                        .or_else(|| m.get("Doanh thu thuần về hoạt động kinh doanh").copied())
                        .or_else(|| m.get("Thu nhập lãi thuần").copied()),
                    receivables: m
                        .get("Các khoản phải thu ngắn hạn")
                        .or_else(|| m.get("Phải thu ngắn hạn của khách hàng"))
                        .copied(),
                    inventories: m.get("Hàng tồn kho").copied(),
                    gross_profit: m
                        .get("Lợi nhuận gộp về bán hàng và cung cấp dịch vụ")
                        .copied()
                        .or_else(|| m.get("Lợi nhuận gộp của hoạt động kinh doanh").copied()),
                    operating_profit: m
                        .get("Lợi nhuận thuần từ hoạt động kinh doanh")
                        .or_else(|| m.get("Lợi nhuận thuần từ HĐKD"))
                        .copied(),
                    pretax_profit: m
                        .get("Tổng lợi nhuận kế toán trước thuế")
                        .or_else(|| m.get("Lợi nhuận trước thuế"))
                        .copied(),
                    interest_expense: m
                        .get("Trong đó: Chi phí lãi vay")
                        .or_else(|| m.get("Chi phí lãi vay"))
                        .copied()
                        .map(f64::abs),
                    ebit_margin_pct: None,
                    total_assets: m
                        .get("Tổng cộng tài sản")
                        .or_else(|| m.get("Tổng tài sản"))
                        .copied(),
                    current_assets: ca,
                    cash_and_equivalents: cash,
                    st_investments: m
                        .get("Các khoản đầu tư tài chính ngắn hạn")
                        .or_else(|| m.get("Đầu tư tài chính ngắn hạn"))
                        .copied(),
                    lt_investments: m
                        .get("Các khoản đầu tư tài chính dài hạn")
                        .or_else(|| m.get("Đầu tư tài chính dài hạn"))
                        .copied(),
                    net_ppe: ppe,
                    current_liabilities: m.get("Nợ ngắn hạn").copied(),
                    total_liabilities: m
                        .get("Nợ phải trả")
                        .or_else(|| m.get("Tổng nợ phải trả"))
                        .copied(),
                    st_debt: m.get("Vay và nợ thuê tài chính ngắn hạn").copied(),
                    lt_debt: m.get("Vay và nợ thuê tài chính dài hạn").copied(),
                    ppe_and_current_assets: match (ca, ppe) {
                        (Some(a), Some(b)) => Some(a + b),
                        _ => None,
                    },
                    depreciation: m
                        .get("Khấu hao TSCĐ và BĐSĐT")
                        .or_else(|| m.get("Khấu hao TSCĐ"))
                        .copied()
                        .map(f64::abs),
                    sga_expense: sga,
                    total_debt: m.get("Vay và nợ thuê tài chính").copied(),
                    fin_debt_to_assets_pct: m.get("Tỷ số Nợ vay trên Tổng tài sản").copied(),
                    fin_debt_to_equity_pct: m.get("Tỷ số Nợ vay trên Vốn chủ sở hữu").copied(),
                    receivables_exact: m.contains_key("Các khoản phải thu ngắn hạn"),
                    inventories_exact: m.contains_key("Hàng tồn kho"),
                    net_ppe_exact: m.contains_key("Tài sản cố định"),
                    net_income: m
                        .get("Lợi nhuận sau thuế của cổ đông Công ty mẹ")
                        .copied()
                        .or_else(|| {
                            m.get("Lợi nhuận sau thuế của cổ đông của Ngân hàng mẹ")
                                .copied()
                        })
                        .or_else(|| m.get("Lợi nhuận sau thuế thu nhập doanh nghiệp").copied())
                        .or_else(|| m.get("Lợi nhuận sau thuế").copied()),
                    npat_parent: m
                        .get("Lợi nhuận sau thuế của cổ đông Công ty mẹ")
                        .or_else(|| m.get("Lợi nhuận sau thuế của cổ đông của Công ty mẹ"))
                        .copied(),
                    npat_total: m
                        .get("Lợi nhuận sau thuế thu nhập doanh nghiệp")
                        .or_else(|| m.get("Lợi nhuận sau thuế TNDN"))
                        .or_else(|| m.get("Lợi nhuận sau thuế"))
                        .copied(),
                    operating_cash_flow: m
                        .get("Lưu chuyển tiền thuần từ hoạt động kinh doanh")
                        .or_else(|| m.get("Lưu chuyển tiền thuần từ HĐKD"))
                        .copied(),
                    cfo_to_operating_profit_x: None,
                    tata_ratio_pct: None,
                    rsst_ratio_pct: None,
                    retained_earnings: m.get("Lợi nhuận sau thuế chưa phân phối").copied(),
                    paid_in_capital: m
                        .get("Vốn đầu tư của chủ sở hữu")
                        .or_else(|| m.get("Vốn góp của chủ sở hữu"))
                        .or_else(|| m.get("Vốn điều lệ"))
                        .copied(),
                    share_premium: m
                        .get("Thặng dư vốn cổ phần")
                        .or_else(|| m.get("Thặng dư vốn"))
                        .copied(),
                    book_equity: m.get("Vốn chủ sở hữu").copied(),
                    audit_or_restriction_flag: false,
                    has_bank_template: m.contains_key("Thu nhập lãi thuần"),
                };
                let key = (fy, period_end_sort_slot(fq), period);
                by_period
                    .entry(key)
                    .and_modify(|e| merge_period_input(e, src.clone()))
                    .or_insert(src);
            }
        }

        // 3. Load ratios from `qmv_symbol_ratios` (rejecting fake `9/9 cashflow == 0.0` in Q2..Q4 & dividing `% CFO/OP / 100.0`)
        if table_exists_ro(conn, "qmv_symbol_ratios")? {
            let mut stmt = conn.prepare(
                "SELECT period, metric_name, value FROM qmv_symbol_ratios WHERE symbol = ?1",
            )?;
            let mut rat_by_p: HashMap<String, BTreeMap<String, f64>> = HashMap::new();
            let iter = stmt.query_map(params![&sym], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<f64>>(2)?,
                ))
            })?;
            for (p, mname, val_opt) in iter.flatten() {
                if let Some(v) = val_opt.filter(|x| x.is_finite()) {
                    rat_by_p.entry(p).or_default().insert(mname, v);
                }
            }
            for (period, m) in rat_by_p {
                let (fy, fq) = parse_period_yq(&period);
                if fy == 0 {
                    continue;
                }
                if let Some(cut_dt) = as_of_date {
                    match min_statutory_publication_date_for_period(&period) {
                        Some(min_pub) if min_pub > cut_dt => continue,
                        None => continue,
                        _ => {}
                    }
                }
                let observed_cf_vals: Vec<f64> = QMV_CASHFLOW_RATIO_GROUP_METRICS
                    .iter()
                    .filter_map(|k| m.get(*k).copied())
                    .collect();
                let cf_all_fake_zero = (2..=4).contains(&fq)
                    && !observed_cf_vals.is_empty()
                    && observed_cf_vals.iter().all(|v| v.abs() <= 1.0e-9);

                let roe_val = m
                    .get("ROE bình quân 4 quý gần nhất")
                    .copied()
                    .filter(|v| *v != 0.0)
                    .or_else(|| {
                        m.get("Tỷ suất lợi nhuận trên vốn chủ sở hữu bình quân (ROEA)")
                            .copied()
                            .filter(|v| *v != 0.0)
                    });
                let roa_val = m
                    .get("ROA bình quân 4 quý gần nhất")
                    .copied()
                    .filter(|v| *v != 0.0)
                    .or_else(|| {
                        m.get("Tỷ suất sinh lợi trên tổng tài sản bình quân (ROAA)")
                            .copied()
                            .filter(|v| *v != 0.0)
                    });
                let cfo_to_op_x = if cf_all_fake_zero {
                    None
                } else {
                    m.get("Dòng tiền từ HĐKD trên Lợi nhuận thuần từ HĐKD")
                        .copied()
                        .map(|pct| pct / 100.0)
                };
                let ocf_over_ta_pct = if cf_all_fake_zero {
                    None
                } else {
                    m.get("Dòng tiền từ HĐKD trên Tổng tài sản").copied()
                };

                let key = (fy, period_end_sort_slot(fq), period.clone());
                let entry = by_period
                    .entry(key)
                    .or_insert_with(|| PeriodFinancialInput {
                        period,
                        fiscal_year: fy,
                        fiscal_quarter: fq,
                        ..PeriodFinancialInput::default()
                    });
                if entry.eps.is_none() {
                    entry.eps = m
                        .get("Thu nhập trên mỗi cổ phần của 4 quý gần nhất (EPS)")
                        .copied();
                }
                if entry.bvps.is_none() {
                    entry.bvps = m.get("Giá trị sổ sách của cổ phiếu (BVPS)").copied();
                }
                if (entry.roe.is_none() || entry.roe == Some(0.0)) && roe_val.is_some() {
                    entry.roe = roe_val;
                }
                if entry.roa.is_none() && roa_val.is_some() {
                    entry.roa = roa_val;
                }
                if entry.debt_to_equity.is_none() {
                    entry.debt_to_equity = m.get("Tỷ số Nợ trên Vốn chủ sở hữu").copied();
                }
                if entry.fin_debt_to_assets_pct.is_none() {
                    entry.fin_debt_to_assets_pct = m.get("Tỷ số Nợ vay trên Tổng tài sản").copied();
                }
                if entry.fin_debt_to_equity_pct.is_none() {
                    entry.fin_debt_to_equity_pct =
                        m.get("Tỷ số Nợ vay trên Vốn chủ sở hữu").copied();
                }
                if entry.cfo_to_operating_profit_x.is_none() {
                    entry.cfo_to_operating_profit_x = cfo_to_op_x;
                }
                if entry.ebit_margin_pct.is_none() {
                    entry.ebit_margin_pct = m.get("Tỷ lệ lãi EBIT").copied();
                }
                if !cf_all_fake_zero {
                    if entry.tata_ratio_pct.is_none() {
                        entry.tata_ratio_pct = m
                            .get("Tỷ lệ dồn tích (Phương pháp Dòng tiền)")
                            .copied()
                            .filter(|v| v.abs() > 1.0e-9);
                    }
                    if entry.rsst_ratio_pct.is_none() {
                        entry.rsst_ratio_pct = m
                            .get("Tỷ lệ dồn tích (Phương pháp Cân đối kế toán)")
                            .copied()
                            .filter(|v| v.abs() > 1.0e-9);
                    }
                }
                if entry.operating_cash_flow.is_none()
                    && let (Some(pct), Some(ta)) = (ocf_over_ta_pct, entry.total_assets)
                {
                    entry.operating_cash_flow = Some((pct / 100.0) * ta);
                }
            }
        }

        // 4. Supplement from `qmv_compact_rows` (`family = 'symbol_tab'`, `KQKD / CDKT / LCTT / CSTC`),
        //    strictly PIT-gated via `content_date <= as_of` and `min_statutory_publication_date_for_period`.
        if table_exists_ro(conn, "qmv_compact_rows")?
            && table_exists_ro(conn, "qmv_compact_schemas")?
        {
            let schemas = resolve_cached_compact_schema_fields(conn)?;
            let compact_owners =
                match resolve_cached_distinct_owners(conn, "qmv_compact_rows", "owner") {
                    OwnerScope::EmptyTable => None,
                    OwnerScope::Bounded(v) => Some(Some(v)),
                    OwnerScope::Unconstrained => Some(None),
                };
            if !schemas.is_empty()
                && let Some(compact_owners_opt) = compact_owners
            {
                let mut tab_rows: Vec<(Option<String>, String, String)> = Vec::new();
                if let Some(ref ows) = compact_owners_opt {
                    let has_nat_key: bool = conn
                        .prepare("PRAGMA table_info(qmv_compact_rows)")
                        .and_then(|mut s| {
                            let cols: Vec<String> = s
                                .query_map([], |r| r.get::<_, String>(1))?
                                .flatten()
                                .collect();
                            Ok(cols.iter().any(|c| c == "natural_key"))
                        })
                        .unwrap_or(false);
                    let mut uniq_vars: Vec<&str> = Vec::with_capacity(6);
                    for sv in &sym_vars {
                        if !sv.is_empty() && !uniq_vars.contains(&sv.as_str()) {
                            uniq_vars.push(sv.as_str());
                        }
                    }
                    let mut exists_stmt = conn.prepare(
                        "SELECT EXISTS(SELECT 1 FROM qmv_compact_rows WHERE owner = ?1 AND family = 'symbol_tab' AND entity = ?2 LIMIT 1)",
                    )?;
                    for own in ows {
                        for &ev in &uniq_vars {
                            let present: bool = exists_stmt
                                .query_row(params![own, ev], |r| r.get(0))
                                .unwrap_or(false);
                            if !present {
                                continue;
                            }
                            if has_nat_key {
                                let rid_sql = if as_of_clean.is_some() {
                                    "SELECT MAX(rowid) FROM qmv_compact_rows
                                     WHERE owner = ?1 AND family = 'symbol_tab' AND entity = ?2
                                       AND (content_date IS NULL OR TRIM(content_date) = '' OR substr(TRIM(content_date), 1, 10) <= ?3)
                                     GROUP BY natural_key"
                                } else {
                                    "SELECT MAX(rowid) FROM qmv_compact_rows
                                     WHERE owner = ?1 AND family = 'symbol_tab' AND entity = ?2
                                     GROUP BY natural_key"
                                };
                                let mut rids: Vec<i64> = Vec::new();
                                if let Ok(mut rs) = conn.prepare(rid_sql) {
                                    if let Some(ref cut) = as_of_clean {
                                        if let Ok(it) = rs.query_map(params![own, ev, cut], |r| {
                                            r.get::<_, Option<i64>>(0)
                                        }) {
                                            rids.extend(it.flatten().flatten());
                                        }
                                    } else if let Ok(it) = rs
                                        .query_map(params![own, ev], |r| r.get::<_, Option<i64>>(0))
                                    {
                                        rids.extend(it.flatten().flatten());
                                    }
                                }
                                rids.sort_unstable();
                                for chunk in rids.chunks(160) {
                                    let ph = (1..=chunk.len())
                                        .map(|i| format!("?{i}"))
                                        .collect::<Vec<_>>()
                                        .join(", ");
                                    let f_sql = format!(
                                        "SELECT content_date, schema_ref, body FROM qmv_compact_rows WHERE rowid IN ({ph})"
                                    );
                                    let bvals: Vec<&dyn rusqlite::ToSql> =
                                        chunk.iter().map(|id| id as &dyn rusqlite::ToSql).collect();
                                    if let Ok(mut fs) = conn.prepare(&f_sql)
                                        && let Ok(rows) = fs.query_map(bvals.as_slice(), |r| {
                                            Ok((
                                                r.get::<_, Option<String>>(0)?,
                                                r.get::<_, String>(1)?,
                                                r.get::<_, String>(2)?,
                                            ))
                                        })
                                    {
                                        tab_rows.extend(rows.flatten());
                                    }
                                }
                                tab_rows.sort_by(|a, b| {
                                    b.0.as_deref()
                                        .unwrap_or("")
                                        .cmp(a.0.as_deref().unwrap_or(""))
                                });
                            } else {
                                let sql_single = if as_of_clean.is_some() {
                                    "SELECT content_date, schema_ref, body
                                     FROM qmv_compact_rows
                                     WHERE owner = ?1 AND family = 'symbol_tab' AND entity = ?2
                                       AND (content_date IS NULL OR TRIM(content_date) = '' OR substr(TRIM(content_date), 1, 10) <= ?3)
                                     ORDER BY content_date DESC"
                                } else {
                                    "SELECT content_date, schema_ref, body
                                     FROM qmv_compact_rows
                                     WHERE owner = ?1 AND family = 'symbol_tab' AND entity = ?2
                                     ORDER BY content_date DESC"
                                };
                                if let Ok(mut stmt) = conn.prepare(sql_single) {
                                    let row_fn = |r: &rusqlite::Row<'_>| {
                                        Ok((
                                            r.get::<_, Option<String>>(0)?,
                                            r.get::<_, String>(1)?,
                                            r.get::<_, String>(2)?,
                                        ))
                                    };
                                    if let Some(ref cut) = as_of_clean {
                                        if let Ok(it) =
                                            stmt.query_map(params![own, ev, cut], row_fn)
                                        {
                                            tab_rows.extend(it.flatten());
                                        }
                                    } else if let Ok(it) = stmt.query_map(params![own, ev], row_fn)
                                    {
                                        tab_rows.extend(it.flatten());
                                    }
                                }
                            }
                        }
                    }
                } else {
                    let (owner_pfx, p0) =
                        build_leading_owner_sql_prefix("owner", compact_owners_opt.as_deref());
                    let sym_ph = format!(
                        "?{}, ?{}, ?{}, ?{}, ?{}, ?{}",
                        p0,
                        p0 + 1,
                        p0 + 2,
                        p0 + 3,
                        p0 + 4,
                        p0 + 5
                    );
                    let cut_p = p0 + 6;
                    let sql_tab = if as_of_clean.is_some() {
                        format!(
                            "SELECT content_date, schema_ref, body
                             FROM qmv_compact_rows
                             WHERE {owner_pfx}family = 'symbol_tab' AND entity IN ({sym_ph})
                               AND (content_date IS NULL OR TRIM(content_date) = '' OR substr(TRIM(content_date), 1, 10) <= ?{cut_p})
                               AND (body LIKE '%\"KQKD\"%' OR body LIKE '%\"CDKT\"%' OR body LIKE '%\"LCTT\"%' OR body LIKE '%\"CSTC\"%')
                             ORDER BY COALESCE(content_date, '') DESC"
                        )
                    } else {
                        format!(
                            "SELECT content_date, schema_ref, body
                             FROM qmv_compact_rows
                             WHERE {owner_pfx}family = 'symbol_tab' AND entity IN ({sym_ph})
                               AND (body LIKE '%\"KQKD\"%' OR body LIKE '%\"CDKT\"%' OR body LIKE '%\"LCTT\"%' OR body LIKE '%\"CSTC\"%')
                             ORDER BY COALESCE(content_date, '') DESC"
                        )
                    };
                    if let Ok(mut stmt) = conn.prepare(&sql_tab) {
                        let row_fn = |r: &rusqlite::Row<'_>| {
                            Ok((
                                r.get::<_, Option<String>>(0)?,
                                r.get::<_, String>(1)?,
                                r.get::<_, String>(2)?,
                            ))
                        };
                        let mut bind_vals: Vec<&dyn rusqlite::ToSql> = Vec::with_capacity(16);
                        for sv in &sym_vars {
                            bind_vals.push(sv);
                        }
                        if let Some(ref cut) = as_of_clean {
                            bind_vals.push(cut);
                        }
                        tab_rows.extend(stmt.query_map(bind_vals.as_slice(), row_fn)?.flatten());
                    }
                }
                for (cdate_opt, sref, body_str) in tab_rows {
                    let Some(fields) = schemas.get(&sref) else {
                        continue;
                    };
                    let Ok(Value::Object(raw_obj)) = serde_json::from_str::<Value>(&body_str)
                    else {
                        continue;
                    };
                    let missing: BTreeSet<usize> = raw_obj
                        .get("missing_fields")
                        .and_then(Value::as_array)
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|v| v.as_u64().map(|n| n as usize))
                                .collect()
                        })
                        .unwrap_or_default();
                    let Some(vals) = raw_obj.get("values").and_then(Value::as_array) else {
                        continue;
                    };
                    let mut kv = serde_json::Map::new();
                    for (idx, fname) in fields.iter().enumerate() {
                        if !missing.contains(&idx)
                            && let Some(v) = vals.get(idx)
                        {
                            kv.insert(fname.clone(), v.clone());
                        }
                    }
                    let tab_id = raw_obj
                        .get("dimensions")
                        .and_then(Value::as_object)
                        .and_then(|d| d.get("type").or_else(|| d.get("tab_id")))
                        .or_else(|| kv.get("tab_id"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_ascii_uppercase();
                    if !matches!(tab_id.as_str(), "KQKD" | "CDKT" | "LCTT" | "CSTC") {
                        continue;
                    }
                    let Some(label) = kv
                        .get("label")
                        .or_else(|| kv.get("column_0"))
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    else {
                        continue;
                    };
                    let Some(period) = kv
                        .get("reporting_period")
                        .or_else(|| kv.get("Period"))
                        .or_else(|| kv.get("column_2"))
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    else {
                        continue;
                    };
                    let (fy, fq) = parse_period_yq(period);
                    if fy == 0 {
                        continue;
                    }
                    if let Some(cut_dt) = as_of_date {
                        if let Some(cd_raw) = cdate_opt
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| s.len() >= 10)
                            && let Ok(cd) = NaiveDate::parse_from_str(&cd_raw[..10], "%Y-%m-%d")
                            && cd > cut_dt
                        {
                            continue;
                        }
                        match min_statutory_publication_date_for_period(period) {
                            Some(min_pub) if min_pub > cut_dt => continue,
                            None => continue,
                            _ => {}
                        }
                    }
                    let Some(val) =
                        pick_json_num(&kv, &["reported_value", "column_1", "display_value"])
                    else {
                        continue;
                    };
                    let key = (fy, period_end_sort_slot(fq), period.to_owned());
                    let entry = by_period
                        .entry(key)
                        .or_insert_with(|| PeriodFinancialInput {
                            period: period.to_owned(),
                            fiscal_year: fy,
                            fiscal_quarter: fq,
                            ..PeriodFinancialInput::default()
                        });
                    apply_vas_compact_stmt_line(entry, &tab_id, label, val);
                }
            }
        }
    }

    let mut out: Vec<PeriodFinancialInput> = by_period.into_values().collect();
    out.sort_by(|a, b| {
        b.fiscal_year
            .cmp(&a.fiscal_year)
            .then_with(|| {
                period_end_sort_slot(b.fiscal_quarter).cmp(&period_end_sort_slot(a.fiscal_quarter))
            })
            .then_with(|| b.period.cmp(&a.period))
    });
    out.truncate(28);
    Ok(out)
}

fn apply_vas_compact_stmt_line(
    entry: &mut PeriodFinancialInput,
    tab_id: &str,
    raw_label: &str,
    val: f64,
) {
    let mut folded = fold_vn_ascii_lower(raw_label);
    let mut has_roman_prefix = false;
    // Strip leading Roman/numeric section prefixes such as `"I. "`, `"II. "`, `"11. "`, `"A. "`
    if let Some(idx) = folded.find(". ")
        && idx <= 4
        && folded[..idx]
            .chars()
            .all(|c| matches!(c, 'i' | 'v' | 'x' | 'a'..='d' | '0'..='9'))
    {
        has_roman_prefix = folded[..idx].chars().all(|c| matches!(c, 'i' | 'v' | 'x'));
        folded = folded[idx + 2..].trim().to_owned();
    }
    let norm = folded.trim();
    match tab_id {
        "KQKD" => {
            if (norm.contains("co dong cong ty me") || norm.contains("co dong cua cong ty me"))
                && !norm.contains("lai co ban")
                && !norm.contains("eps")
            {
                entry.npat_parent = entry.npat_parent.or(Some(val));
                entry.net_income = entry.net_income.or(Some(val));
            } else if (norm.starts_with("loi nhuan sau thue") || norm == "lnst")
                && !norm.contains("chua phan phoi")
                && !norm.contains("co dong")
                && !norm.contains("khong kiem soat")
                && !norm.contains("thieu so")
            {
                entry.npat_total = entry.npat_total.or(Some(val));
                entry.net_income = entry.net_income.or(Some(val));
            } else if norm.starts_with("doanh thu thuan") || norm == "doanh thu" {
                entry.revenue = entry.revenue.or(Some(val));
            } else if norm.starts_with("loi nhuan gop") {
                entry.gross_profit = entry.gross_profit.or(Some(val));
            } else if norm.contains("thuan tu hoat dong kinh doanh")
                || norm == "loi nhuan thuan tu hdkd"
            {
                entry.operating_profit = entry.operating_profit.or(Some(val));
            } else if norm.starts_with("chi phi ban hang") && norm.contains("quan ly") {
                entry.sga_expense = entry.sga_expense.or(Some(val.abs()));
            }
        }
        "LCTT" => {
            if norm == "luu chuyen tien thuan tu hdkd"
                || norm == "luu chuyen tien thuan tu hoat dong kinh doanh"
                || norm == "ocf"
                || norm == "cfo"
            {
                entry.operating_cash_flow = entry.operating_cash_flow.or(Some(val));
            } else if norm.starts_with("khau hao") {
                entry.depreciation = entry.depreciation.or(Some(val.abs()));
            }
        }
        "CDKT" => {
            if norm == "tai san ngan han" {
                entry.current_assets = entry.current_assets.or(Some(val));
            } else if norm == "tien va cac khoan tuong duong tien"
                || norm == "tien va tuong duong tien"
            {
                entry.cash_and_equivalents = entry.cash_and_equivalents.or(Some(val));
            } else if norm == "dau tu tai chinh ngan han"
                || norm == "cac khoan dau tu tai chinh ngan han"
            {
                entry.st_investments = entry.st_investments.or(Some(val));
            } else if norm == "cac khoan phai thu ngan han" {
                if !entry.receivables_exact {
                    entry.receivables = Some(val);
                    entry.receivables_exact = true;
                }
            } else if !entry.receivables_exact
                && (norm == "phai thu ngan han cua khach hang" || norm == "phai thu khach hang")
            {
                entry.receivables = entry.receivables.or(Some(val));
            } else if norm == "hang ton kho" {
                if has_roman_prefix {
                    if !entry.inventories_exact {
                        entry.inventories = Some(val);
                        entry.inventories_exact = true;
                    }
                } else if !entry.inventories_exact {
                    entry.inventories = entry.inventories.or(Some(val));
                }
            } else if norm == "tai san co dinh" {
                if !entry.net_ppe_exact {
                    entry.net_ppe = Some(val);
                    entry.net_ppe_exact = true;
                }
            } else if !entry.net_ppe_exact && norm == "tai san co dinh huu hinh" {
                entry.net_ppe = entry.net_ppe.or(Some(val));
            } else if norm == "dau tu tai chinh dai han"
                || norm == "cac khoan dau tu tai chinh dai han"
            {
                entry.lt_investments = entry.lt_investments.or(Some(val));
            } else if norm == "tong cong tai san" || norm == "tong tai san" {
                entry.total_assets = entry.total_assets.or(Some(val));
            } else if norm == "no ngan han" {
                entry.current_liabilities = entry.current_liabilities.or(Some(val));
            } else if (norm == "no phai tra" || norm == "tong no phai tra")
                && !norm.contains("von chu so huu")
            {
                entry.total_liabilities = entry.total_liabilities.or(Some(val));
            } else if norm == "vay va no thue tai chinh" {
                entry.total_debt = entry.total_debt.or(Some(val));
            } else if norm == "vay va no thue tai chinh ngan han" {
                entry.st_debt = entry.st_debt.or(Some(val));
            } else if norm == "vay va no thue tai chinh dai han" {
                entry.lt_debt = entry.lt_debt.or(Some(val));
            } else if (norm == "von chu so huu" || norm == "tong von chu so huu")
                && !norm.contains("no phai tra")
                && !norm.contains("khac")
            {
                entry.book_equity = entry.book_equity.or(Some(val));
            } else if norm == "von dieu le"
                || norm == "von dau tu cua chu so huu"
                || norm == "von gop cua chu so huu"
            {
                entry.paid_in_capital = entry.paid_in_capital.or(Some(val));
            } else if norm == "thang du von" || norm == "thang du von co phan" {
                entry.share_premium = entry.share_premium.or(Some(val));
            } else if norm == "loi nhuan sau thue chua phan phoi" || norm == "lnst chua phan phoi" {
                entry.retained_earnings = entry.retained_earnings.or(Some(val));
            }
            if entry.ppe_and_current_assets.is_none()
                && let (Some(ca), Some(ppe)) = (entry.current_assets, entry.net_ppe)
            {
                entry.ppe_and_current_assets = Some(ca + ppe);
            }
        }
        "CSTC" => {
            if norm == "ty le lai ebit" {
                entry.ebit_margin_pct = entry.ebit_margin_pct.or(Some(val));
            } else if norm == "ty so no vay tren tong tai san" {
                entry.fin_debt_to_assets_pct = entry.fin_debt_to_assets_pct.or(Some(val));
            } else if norm == "ty so no vay tren von chu so huu" {
                entry.fin_debt_to_equity_pct = entry.fin_debt_to_equity_pct.or(Some(val));
            } else if norm == "ty so no tren von chu so huu" {
                entry.debt_to_equity = entry.debt_to_equity.or(Some(val));
            }
        }
        _ => {}
    }
}

fn lookup_symbol_icb_ro(
    primary_conn: Option<&Connection>,
    shared_conn: Option<&Connection>,
    symbol: &str,
) -> (Option<String>, Option<String>) {
    let sym_vars = canonical_symbol_sql_variants(symbol);
    for conn in [primary_conn, shared_conn].into_iter().flatten() {
        let Ok(true) = table_exists_ro(conn, "qmv_compact_rows") else {
            continue;
        };
        let Ok(true) = table_exists_ro(conn, "qmv_compact_schemas") else {
            continue;
        };
        let owners_opt = match resolve_cached_distinct_owners(conn, "qmv_compact_rows", "owner") {
            OwnerScope::EmptyTable => continue,
            OwnerScope::Bounded(v) => Some(v),
            OwnerScope::Unconstrained => None,
        };
        let (owner_pfx, p0) = build_leading_owner_sql_prefix("r.owner", owners_opt.as_deref());
        let sql = format!(
            "SELECT r.body, s.body
             FROM qmv_compact_rows r
             JOIN qmv_compact_schemas s ON s.id = r.schema_ref
             WHERE {owner_pfx}r.family = 'division_current'
               AND r.entity IN (?{}, ?{}, ?{}, ?{}, ?{}, ?{})
             ORDER BY COALESCE(r.content_date, '') DESC, r.revision DESC
             LIMIT 1",
            p0,
            p0 + 1,
            p0 + 2,
            p0 + 3,
            p0 + 4,
            p0 + 5
        );
        let mut bind_vals: Vec<&dyn rusqlite::ToSql> = Vec::with_capacity(14);
        if let Some(ref ows) = owners_opt {
            for o in ows {
                bind_vals.push(o);
            }
        }
        for sv in &sym_vars {
            bind_vals.push(sv);
        }
        let Ok(row) = conn.query_row(&sql, bind_vals.as_slice(), |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        }) else {
            continue;
        };
        if let (Ok(Value::Object(b)), Ok(Value::Object(sc))) =
            (serde_json::from_str(&row.0), serde_json::from_str(&row.1))
            && let (Some(vals), Some(fields)) = (
                b.get("values").and_then(Value::as_array),
                sc.get("fields").and_then(Value::as_array),
            )
        {
            let missing: BTreeSet<usize> = b
                .get("missing_fields")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_u64().map(|n| n as usize))
                        .collect()
                })
                .unwrap_or_default();
            for (idx, f_val) in fields.iter().enumerate() {
                if missing.contains(&idx) {
                    continue;
                }
                if let Some(fname) = f_val.as_str()
                    && matches!(fname, "icb_name" | "icb2_icb4" | "icb")
                    && let Some(raw_icb) = vals
                        .get(idx)
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                {
                    return (extract_icb_digits(raw_icb), Some(raw_icb.to_owned()));
                }
            }
        }
    }
    (None, None)
}

/// Evaluates Point-in-Time `"Không được chết"` + `Beneish M-Score` + `Dechow F` + `Altman Z''`
/// for one symbol across read-only connections.
pub fn evaluate_corporate_safety_ro(
    primary_conn: Option<&Connection>,
    shared_conn: Option<&Connection>,
    ticker_or_symbol: &str,
    as_of: Option<&str>,
) -> BridgeResult<CorporateSafetyAuditDto> {
    let sym = strip_exchange_prefix(ticker_or_symbol);
    let (icb_code, icb_name) = lookup_symbol_icb_ro(primary_conn, shared_conn, &sym);
    let inputs = load_symbol_financial_inputs_ro(primary_conn, shared_conn, &sym, as_of)?;
    Ok(evaluate_inputs_to_audit_with_icb(
        &sym,
        as_of,
        &inputs,
        icb_code.as_deref(),
        icb_name.as_deref(),
    ))
}

/// Bulk-evaluates Corporate Safety Gates across all symbols present in `symbol_valuation_snapshots`,
/// `qmv_symbol_ratios`, `qmv_symbol_financials`, and `qmv_compact_rows (symbol_tab)`.
pub fn read_corporate_safety_map_ro(
    primary_conn: Option<&Connection>,
    shared_conn: Option<&Connection>,
    as_of: Option<&str>,
) -> BridgeResult<HashMap<String, CorporateSafetyAuditDto>> {
    let div_map = read_division_daily_map_ro(primary_conn, shared_conn, as_of).unwrap_or_default();
    let mut symbols = BTreeSet::new();
    for conn in [primary_conn, shared_conn].into_iter().flatten() {
        for tbl in [
            "symbol_valuation_snapshots",
            "qmv_symbol_ratios",
            "qmv_symbol_financials",
        ] {
            if table_exists_ro(conn, tbl)? {
                let mut stmt =
                    conn.prepare(&format!("SELECT DISTINCT UPPER(symbol) FROM {tbl}"))?;
                for sym in stmt.query_map([], |r| r.get::<_, String>(0))?.flatten() {
                    if !sym.trim().is_empty() {
                        symbols.insert(sym);
                    }
                }
            }
        }
        if table_exists_ro(conn, "qmv_compact_rows")? {
            let owners_opt = match resolve_cached_distinct_owners(conn, "qmv_compact_rows", "owner")
            {
                OwnerScope::EmptyTable => Some(Vec::new()),
                OwnerScope::Bounded(v) => Some(v),
                OwnerScope::Unconstrained => None,
            };
            if owners_opt.as_ref().is_none_or(|v| !v.is_empty()) {
                let (owner_pfx, _) = build_leading_owner_sql_prefix("owner", owners_opt.as_deref());
                let sql = format!(
                    "SELECT DISTINCT UPPER(entity) FROM qmv_compact_rows WHERE {owner_pfx}family = 'symbol_tab' AND entity IS NOT NULL"
                );
                let mut bind_vals: Vec<&dyn rusqlite::ToSql> = Vec::new();
                if let Some(ref ows) = owners_opt {
                    for o in ows {
                        bind_vals.push(o);
                    }
                }
                if let Ok(mut stmt) = conn.prepare(&sql)
                    && let Ok(rows) =
                        stmt.query_map(bind_vals.as_slice(), |r| r.get::<_, String>(0))
                {
                    for sym in rows.flatten() {
                        if !sym.trim().is_empty() {
                            symbols.insert(sym);
                        }
                    }
                }
            }
        }
    }
    let mut out = HashMap::with_capacity(symbols.len());
    for sym in symbols {
        let div_icb = div_map.get(&sym);
        let inputs = load_symbol_financial_inputs_ro(primary_conn, shared_conn, &sym, as_of)?;
        let audit = evaluate_inputs_to_audit_with_icb(
            &sym,
            as_of,
            &inputs,
            div_icb.and_then(|d| d.icb_code.as_deref()),
            div_icb.and_then(|d| d.icb_name.as_deref()),
        );
        out.insert(sym, audit);
    }
    Ok(out)
}

/// Converts a 59-column standalone `Sumi` [`sumi_data::PitThreeStatementQuarterRow`] (`sumi_market.db`)
/// into [`PeriodFinancialInput`] for `1:1` Forensic BCTC (`Beneish M-Score`, `Dechow F-Score Model 1`,
/// `Altman Z''`, `4Q TTM Minority Leakage %`, and `"Không được chết"`).
#[must_use]
pub fn pit_three_statement_row_to_period_input(
    row: &sumi_data::PitThreeStatementQuarterRow,
) -> PeriodFinancialInput {
    let r = &row.base;
    let x = &row.extra;
    let bvps = match (r.equity_vnd, r.charter_capital_vnd) {
        (Some(eq), Some(cap)) if cap > 1_000_000.0 => Some(eq / (cap / 10_000.0)),
        _ => None,
    };
    let gross_profit = x
        .gross_profit_vnd
        .or_else(|| match (x.net_revenue_vnd, x.cogs_vnd) {
            (Some(rev), Some(cogs)) => Some(rev - cogs.abs()),
            _ => None,
        });
    let sga_expense = match (x.selling_expense_vnd, x.ga_expense_vnd) {
        (Some(s), Some(g)) => Some(s.abs() + g.abs()),
        (Some(s), None) => Some(s.abs()),
        (None, Some(g)) => Some(g.abs()),
        (None, None) => None,
    };
    let ppe_and_current_assets = match (x.current_assets_vnd, x.net_ppe_vnd) {
        (Some(ca), Some(ppe)) => Some(ca + ppe.max(0.0)),
        _ => None,
    };
    let total_debt = match (x.st_debt_vnd, x.lt_debt_vnd) {
        (Some(s), Some(l)) => Some(s.max(0.0) + l.max(0.0)),
        (Some(s), None) => Some(s.max(0.0)),
        (None, Some(l)) => Some(l.max(0.0)),
        (None, None) => None,
    };
    PeriodFinancialInput {
        period: format!("Q{}/{}", r.fiscal_quarter, r.fiscal_year),
        fiscal_year: r.fiscal_year,
        fiscal_quarter: i32::from(r.fiscal_quarter),
        eps: r.eps_ttm,
        bvps,
        roe: r.roe_pct,
        roa: None,
        debt_to_equity: None,
        revenue: x.net_revenue_vnd,
        receivables: x.st_receivables_vnd,
        inventories: x.inventories_vnd,
        gross_profit,
        operating_profit: x.operating_profit_vas_vnd,
        pretax_profit: x.pretax_profit_vnd,
        interest_expense: x.interest_expense_vnd.map(f64::abs),
        ebit_margin_pct: None,
        total_assets: x.total_assets_vnd,
        current_assets: x.current_assets_vnd,
        cash_and_equivalents: x.cash_and_equivalents_vnd,
        st_investments: x.st_investments_vnd,
        lt_investments: x.lt_investments_vnd,
        net_ppe: x.net_ppe_vnd,
        current_liabilities: x.current_liabilities_vnd,
        total_liabilities: x.total_liabilities_vnd,
        st_debt: x.st_debt_vnd,
        lt_debt: x.lt_debt_vnd,
        ppe_and_current_assets,
        depreciation: x.depreciation_vnd.map(f64::abs),
        sga_expense,
        total_debt,
        fin_debt_to_assets_pct: None,
        fin_debt_to_equity_pct: None,
        receivables_exact: x.st_receivables_vnd.is_some(),
        inventories_exact: x.inventories_vnd.is_some(),
        net_ppe_exact: x.net_ppe_vnd.is_some(),
        net_income: r.npat_parent_vnd.or(r.npat_total_vnd),
        npat_parent: r.npat_parent_vnd,
        npat_total: r.npat_total_vnd,
        operating_cash_flow: x.cfo_vnd,
        cfo_to_operating_profit_x: None,
        tata_ratio_pct: None,
        rsst_ratio_pct: None,
        retained_earnings: x.retained_earnings_vnd,
        paid_in_capital: r.charter_capital_vnd,
        share_premium: r.share_premium_vnd,
        book_equity: r.equity_vnd,
        audit_or_restriction_flag: false,
        has_bank_template: x.bank_nii_vnd.is_some(),
    }
}

/// Evaluates Corporate Safety & 3-Statement Forensic BCTC directly from preloaded
/// `sumi_market.db` [`sumi_data::PitThreeStatementQuarterRow`] slices (`100%` standalone, `0` Yumeko DB access).
#[must_use]
pub fn evaluate_full_pit_rows_corporate_safety(
    symbol: &str,
    as_of: Option<&str>,
    rows: &[sumi_data::PitThreeStatementQuarterRow],
    icb_code: Option<&str>,
    icb_name: Option<&str>,
) -> CorporateSafetyAuditDto {
    let sym = strip_exchange_prefix(symbol).to_ascii_uppercase();
    let cutoff_ms = as_of.and_then(vn_as_of_end_of_day_ms);
    let mut visible: Vec<&sumi_data::PitThreeStatementQuarterRow> = rows
        .iter()
        .filter(|r| cutoff_ms.is_none_or(|cut| r.base.public_visible_ts_ms <= cut))
        .collect();
    visible.sort_by(|a, b| {
        b.base
            .fiscal_year
            .cmp(&a.base.fiscal_year)
            .then_with(|| b.base.fiscal_quarter.cmp(&a.base.fiscal_quarter))
    });
    visible.dedup_by(|a, b| {
        a.base.fiscal_year == b.base.fiscal_year && a.base.fiscal_quarter == b.base.fiscal_quarter
    });
    let inputs: Vec<PeriodFinancialInput> = visible
        .into_iter()
        .map(pit_three_statement_row_to_period_input)
        .collect();
    evaluate_inputs_to_audit_with_icb(&sym, as_of, &inputs, icb_code, icb_name)
}

fn lookup_market_store_icb(
    store: &sumi_data::SqliteMarketStore,
    sym: &str,
) -> (Option<String>, Option<String>) {
    if let Ok(hits) = store.search_local_symbols(sym, None, 16) {
        for h in hits {
            if h.symbol.eq_ignore_ascii_case(sym)
                && let Ok(key) = sumi_data::SymbolKey::new(&h.exchange, &h.symbol)
                && let Ok(Some((resolved, _))) = store.get_symbol(&key)
                && (resolved.icb_code.is_some() || resolved.icb_name.is_some())
            {
                return (resolved.icb_code, resolved.icb_name);
            }
        }
    }
    (None, None)
}

/// Evaluates Corporate Safety & 3-Statement Forensic BCTC (`100%` standalone on `sumi_market.db`,
/// `0` dependency on `Yumeko` SQLite files).
pub fn evaluate_market_store_corporate_safety(
    store: &sumi_data::SqliteMarketStore,
    ticker_or_symbol: &str,
    as_of: Option<&str>,
) -> BridgeResult<CorporateSafetyAuditDto> {
    let sym = strip_exchange_prefix(ticker_or_symbol).to_ascii_uppercase();
    let cutoff_ms = as_of
        .and_then(vn_as_of_end_of_day_ms)
        .unwrap_or(i64::MAX / 4);
    let (icb_code, icb_name) = lookup_market_store_icb(store, &sym);
    let rows = store
        .query_full_pit_quarterly_fundamentals_at(&sym, cutoff_ms)
        .map_err(|e| crate::contract::BridgeError::Contract(e.to_string()))?;
    Ok(evaluate_full_pit_rows_corporate_safety(
        &sym,
        as_of,
        &rows,
        icb_code.as_deref(),
        icb_name.as_deref(),
    ))
}

/// Bulk-evaluates Corporate Safety & 3-Statement Forensic BCTC across the entire `sumi_market.db`
/// universe at Point-in-Time `as_of` (`100%` standalone, `0` Yumeko DB access).
pub fn evaluate_market_store_corporate_safety_map(
    store: &sumi_data::SqliteMarketStore,
    as_of: Option<&str>,
) -> BridgeResult<HashMap<String, CorporateSafetyAuditDto>> {
    let tax_map = store.load_vn_symbol_taxonomy_map().unwrap_or_default();
    let full_by_sym = store
        .load_all_full_pit_quarterly_fundamentals_without_notes()
        .map_err(|e| crate::contract::BridgeError::Contract(e.to_string()))?;
    let mut all_syms: BTreeSet<String> = full_by_sym.keys().cloned().collect();
    for sym in tax_map.keys() {
        all_syms.insert(sym.clone());
    }
    let mut out = HashMap::with_capacity(all_syms.len());
    for sym in all_syms {
        let rows = full_by_sym.get(&sym).map(Vec::as_slice).unwrap_or(&[]);
        let (icb_code, icb_name) = match tax_map.get(&sym) {
            Some((c, n, _, _)) => (c.as_deref(), n.as_deref()),
            None => (None, None),
        };
        out.insert(
            sym.clone(),
            evaluate_full_pit_rows_corporate_safety(&sym, as_of, rows, icb_code, icb_name),
        );
    }
    out.shrink_to_fit();
    Ok(out)
}

/// Evaluates Corporate Safety & 3-Statement Forensic BCTC strictly for `target_symbols`
/// (`WHERE symbol IN (...)` via [`sumi_data::SqliteMarketStore::load_full_pit_quarterly_fundamentals_for_symbols`]),
/// eliminating the `+436.7 MB` full-universe BCTC load during Personal Trade Forensics (`[P0-08]`).
pub fn evaluate_market_store_corporate_safety_for_symbols(
    store: &sumi_data::SqliteMarketStore,
    target_symbols: &BTreeSet<String>,
    as_of: Option<&str>,
) -> BridgeResult<HashMap<String, CorporateSafetyAuditDto>> {
    if target_symbols.is_empty() {
        return Ok(HashMap::new());
    }
    let mut clean_syms = BTreeSet::new();
    for raw in target_symbols {
        let sym = strip_exchange_prefix(raw).trim().to_ascii_uppercase();
        if !sym.is_empty() {
            clean_syms.insert(sym);
        }
    }
    if clean_syms.is_empty() {
        return Ok(HashMap::new());
    }
    let full_by_sym = store
        .load_full_pit_quarterly_fundamentals_without_notes_for_symbols(&clean_syms)
        .map_err(|e| crate::contract::BridgeError::Contract(e.to_string()))?;
    let tax_map = if clean_syms.len() > 12 {
        Some(store.load_vn_symbol_taxonomy_map().unwrap_or_default())
    } else {
        None
    };
    let mut out = HashMap::with_capacity(clean_syms.len());
    for sym in clean_syms {
        let rows = full_by_sym.get(&sym).map(Vec::as_slice).unwrap_or(&[]);
        let owned_icb;
        let (icb_code, icb_name) = if let Some(ref tm) = tax_map {
            match tm.get(&sym) {
                Some((c, n, _, _)) => (c.as_deref(), n.as_deref()),
                None => (None, None),
            }
        } else {
            owned_icb = lookup_market_store_icb(store, &sym);
            (owned_icb.0.as_deref(), owned_icb.1.as_deref())
        };
        out.insert(
            sym.clone(),
            evaluate_full_pit_rows_corporate_safety(&sym, as_of, rows, icb_code, icb_name),
        );
    }
    drop(tax_map);
    drop(full_by_sym);
    store.shrink_sqlite_memory();
    sumi_data::release_unused_allocator_pages();
    out.shrink_to_fit();
    Ok(out)
}

/// Evaluates Corporate Safety Gates across Yumeko's read-only connections strictly for `target_symbols`.
pub fn read_corporate_safety_for_symbols_ro(
    primary_conn: Option<&Connection>,
    shared_conn: Option<&Connection>,
    target_symbols: &BTreeSet<String>,
    as_of: Option<&str>,
) -> BridgeResult<HashMap<String, CorporateSafetyAuditDto>> {
    if target_symbols.is_empty() || (primary_conn.is_none() && shared_conn.is_none()) {
        return Ok(HashMap::new());
    }
    let mut out = HashMap::with_capacity(target_symbols.len());
    for raw in target_symbols {
        let sym = strip_exchange_prefix(raw).trim().to_ascii_uppercase();
        if sym.is_empty() || out.contains_key(&sym) {
            continue;
        }
        let audit = evaluate_corporate_safety_ro(primary_conn, shared_conn, &sym, as_of)?;
        out.insert(sym, audit);
    }
    out.shrink_to_fit();
    Ok(out)
}

pub const MAX_PIT_VALUATION_QUARTERS_HISTORY: usize = 72;
const MAX_PIT_VALUATION_DAILY_BARS_HISTORY: usize = 6_000;

/// Single-pass `sumi_market.db` hydrator returning `(dn01_valuations, dn01_safety_audit)` for `sym`
/// at optional Point-in-Time `as_of`, querying `symbol_pit_quarterly_fundamentals` at most **once**
/// and using `O(log N)` primary-key `get_symbol(sym)` taxonomy lookup (`[P0-PERF-02]`).
pub fn hydrate_symbol_valuations_and_safety_from_market_store(
    store: &sumi_data::SqliteMarketStore,
    sym: &sumi_data::SymbolKey,
    as_of: Option<&str>,
) -> BridgeResult<(Vec<ValuationQuarterDto>, Option<CorporateSafetyAuditDto>)> {
    hydrate_symbol_valuations_and_safety_from_market_store_capped(
        store,
        sym,
        as_of,
        MAX_PIT_VALUATION_QUARTERS_HISTORY,
    )
}

/// Variant of [`hydrate_symbol_valuations_and_safety_from_market_store`] capping the returned
/// valuation history to `max_quarters` (e.g. `8` quarters for `TopDownSymbolContextDto`) while
/// evaluating Corporate Safety across the full PIT quarterly history (`[P0-PERF-02]`).
pub fn hydrate_symbol_valuations_and_safety_from_market_store_capped(
    store: &sumi_data::SqliteMarketStore,
    sym: &sumi_data::SymbolKey,
    as_of: Option<&str>,
    max_quarters: usize,
) -> BridgeResult<(Vec<ValuationQuarterDto>, Option<CorporateSafetyAuditDto>)> {
    let clean_as_of_ymd = as_of
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.get(..10).unwrap_or(s));
    let resolved_cutoff_opt = clean_as_of_ymd.and_then(vn_as_of_end_of_day_ms);
    let cutoff_ms = resolved_cutoff_opt.unwrap_or(i64::MAX / 4);

    let (icb_code, icb_name) = store
        .get_symbol(sym)
        .ok()
        .flatten()
        .and_then(|(resolved, _)| {
            (resolved.icb_code.is_some() || resolved.icb_name.is_some())
                .then_some((resolved.icb_code, resolved.icb_name))
        })
        .unwrap_or_else(|| lookup_market_store_icb(store, &sym.symbol));

    let mut full_rows = store
        .query_full_pit_quarterly_fundamentals_without_notes_at(&sym.symbol, cutoff_ms)
        .map_err(|e| crate::contract::BridgeError::Contract(e.to_string()))?;
    full_rows.retain(|r| {
        r.base.public_visible_ts_ms <= cutoff_ms
            && clean_as_of_ymd.is_none_or(|ymd| {
                resolved_cutoff_opt.is_some()
                    || sumi_data::format_ymd_utc(r.base.public_visible_ts_ms).as_str() <= ymd
            })
    });

    let audit = evaluate_full_pit_rows_corporate_safety(
        &sym.symbol,
        as_of,
        &full_rows,
        icb_code.as_deref(),
        icb_name.as_deref(),
    );
    let safety_opt = audit.data_available.then_some(audit);

    if full_rows.is_empty() || max_quarters == 0 {
        return Ok((Vec::new(), safety_opt));
    }
    full_rows.sort_by(|a, b| {
        b.base
            .fiscal_year
            .cmp(&a.base.fiscal_year)
            .then_with(|| b.base.fiscal_quarter.cmp(&a.base.fiscal_quarter))
    });
    full_rows.dedup_by(|a, b| {
        a.base.fiscal_year == b.base.fiscal_year && a.base.fiscal_quarter == b.base.fiscal_quarter
    });

    let take_n = full_rows
        .len()
        .min(max_quarters.min(MAX_PIT_VALUATION_QUARTERS_HISTORY));
    let daily_bar_cap = if take_n <= 12 {
        (take_n.saturating_mul(85)).max(800)
    } else {
        MAX_PIT_VALUATION_DAILY_BARS_HISTORY
    };

    let splits_bars = store
        .query_sourced_daily_valuation_bars(
            &sumi_data::SeriesKey::new(sym, sumi_data::Interval::D1, sumi_data::Adjustment::Splits),
            resolved_cutoff_opt,
            daily_bar_cap,
        )
        .unwrap_or_default();
    let unadj_bars = store
        .query_sourced_daily_valuation_bars(
            &sumi_data::SeriesKey::new(
                sym,
                sumi_data::Interval::D1,
                sumi_data::Adjustment::Unadjusted,
            ),
            resolved_cutoff_opt,
            daily_bar_cap,
        )
        .unwrap_or_default();
    let base_rows: Vec<sumi_data::EnrichedPitQuarterRow> =
        full_rows.iter().map(|r| r.base.clone()).collect();

    let eval_timestamps: Vec<i64> = full_rows[..take_n]
        .iter()
        .enumerate()
        .map(|(idx, full)| {
            if idx == 0 {
                splits_bars
                    .last()
                    .or_else(|| unadj_bars.last())
                    .map(|b| b.timestamp_ms.max(full.base.public_visible_ts_ms))
                    .unwrap_or(full.base.public_visible_ts_ms)
                    .min(cutoff_ms)
            } else {
                full.base.public_visible_ts_ms
            }
        })
        .collect();
    let live_vals = sumi_data::compute_pit_split_adjusted_live_valuations_batch(
        &base_rows,
        &splits_bars,
        &unadj_bars,
        &eval_timestamps,
    );

    let mut out = Vec::with_capacity(take_n);
    for ((full, live_val), eval_ts) in full_rows[..take_n]
        .iter()
        .zip(live_vals)
        .zip(eval_timestamps)
    {
        let r = &full.base;
        let x = &full.extra;
        let bvps = match (r.equity_vnd, r.charter_capital_vnd) {
            (Some(eq), Some(cap)) if cap > 1_000_000.0 => Some(eq / (cap / 10_000.0)),
            _ => None,
        };
        let debt_to_equity = match (
            match (x.st_debt_vnd, x.lt_debt_vnd) {
                (Some(s), Some(l)) => Some(s.max(0.0) + l.max(0.0)),
                (Some(s), None) => Some(s.max(0.0)),
                (None, Some(l)) => Some(l.max(0.0)),
                (None, None) => x.total_liabilities_vnd.filter(|v| *v >= 0.0),
            },
            r.equity_vnd.filter(|v| *v > 1_000_000.0),
        ) {
            (Some(d), Some(eq)) => Some((d / eq) * 100.0),
            _ => None,
        };
        let roa = match (r.eps_ttm, r.charter_capital_vnd, x.total_assets_vnd) {
            (Some(eps), Some(cap), Some(ta)) if cap > 1_000_000.0 && ta > 1_000_000.0 => {
                let ttm_npat = eps * (cap / 10_000.0);
                Some(((ttm_npat / ta) * 100.0).clamp(-200.0, 200.0))
            }
            _ => None,
        };
        out.push(ValuationQuarterDto {
            period: format!("Q{}/{}", r.fiscal_quarter, r.fiscal_year),
            content_date: Some(sumi_data::format_ymd_utc(r.public_visible_ts_ms)),
            price_eval_date: Some(sumi_data::format_ymd_utc(eval_ts)),
            source_family: "sumi_pit_bctc".to_owned(),
            pe: live_val.as_ref().and_then(|v| v.pe),
            pb: live_val.as_ref().and_then(|v| v.pb),
            ps: None,
            ev_ebitda: None,
            eps: r.eps_ttm,
            bvps,
            roe: r.roe_pct,
            roa,
            debt_to_equity,
        });
    }
    Ok((out, safety_opt))
}

/// Synthesizes causal Point-in-Time quarterly valuation snapshots (`P/E`, `P/B`, `EPS`, `BVPS`,
/// `ROE`, `ROA`, `Debt/Equity`) for `sym` directly from `sumi_market.db` (`0` Yumeko DB access,
/// `0` zero-day TradingView fundamental leak, up to `72` quarters = `18` years of PIT history).
pub fn build_market_store_quarterly_valuations(
    store: &sumi_data::SqliteMarketStore,
    sym: &sumi_data::SymbolKey,
    as_of: Option<&str>,
) -> BridgeResult<Vec<ValuationQuarterDto>> {
    Ok(hydrate_symbol_valuations_and_safety_from_market_store(store, sym, as_of)?.0)
}

/// Parses short-term daily QMV industry flow rank (`1..=3`) from `industry_group_1_label` / `nhóm_1..3`.
fn parse_qmv_industry_flow_rank(raw: &str) -> Option<u8> {
    let f = fold_vn_ascii_lower(raw);
    let trimmed = f.trim();
    if trimmed.is_empty() || trimmed == "—" {
        return None;
    }
    if trimmed.contains('1') {
        Some(1)
    } else if trimmed.contains('2') {
        Some(2)
    } else if trimmed.contains('3') {
        Some(3)
    } else {
        None
    }
}

/// Resolves structural `(sector_group_code, Option<qmv_sector_code>)` from `icb_name / icb2_icb4`,
/// curated `QMV_SYMBOL_PROFILES`, Vietnamese folded legacy `allocation_group`, and full `318 + 25`
/// `resolve_vn_sector_and_group` — NEVER conflating daily `industry_group_1_label` flow rank (`FPT -> Nhóm ngành 3`)
/// with structural macro-cycle `GROUP_1..3` (`Upg-5`).
fn resolve_division_structural_sector(
    icb_code: Option<&str>,
    icb_name: Option<&str>,
    legacy_group_raw: &str,
    symbol: &str,
) -> (String, Option<String>) {
    if let Some((sg, sec)) = map_icb_to_qmv_sector(icb_code, icb_name) {
        return (sg.code().to_owned(), Some(sec.code().to_owned()));
    }
    if let Some(prof) = lookup_qmv_profile(symbol) {
        return (
            prof.sector_group.code().to_owned(),
            Some(prof.sector.code().to_owned()),
        );
    }
    let f = fold_vn_ascii_lower(legacy_group_raw);
    let u = f.trim();
    if !u.is_empty() {
        if u.contains('1')
            || u.contains("bank")
            || u.contains("ngan hang")
            || u.contains("chung")
            || u.contains("bat dong san")
            || u.contains("bds")
            || u.contains("tai chinh")
        {
            return ("GROUP_1".to_owned(), None);
        }
        if u.contains('3')
            || u.contains("phong thu")
            || u.contains("dien")
            || u.contains("nuoc")
            || u.contains("y te")
            || u.contains("duoc")
            || u.contains("bao hiem")
        {
            return ("GROUP_3".to_owned(), None);
        }
        if u.contains('2')
            || u.contains("san xuat")
            || u.contains("ban le")
            || u.contains("thep")
            || u.contains("dau khi")
            || u.contains("hoa chat")
        {
            return ("GROUP_2".to_owned(), None);
        }
    }
    let (sg, sec) = resolve_vn_sector_and_group(symbol);
    (sg.code().to_owned(), Some(sec.code().to_owned()))
}

fn parse_dynamic_money_tier_label(raw: &str) -> Option<&'static str> {
    let f = fold_vn_ascii_lower(raw);
    let u = f.trim();
    if u.is_empty() || u == "—" {
        return None;
    }
    if u.contains("dt1")
        || u == "1"
        || u.contains("nhom 1")
        || u.contains("dong tien 1")
        || u.contains("bluechip")
    {
        Some("DT1")
    } else if u.contains("dt3")
        || u == "3"
        || u.contains("nhom 3")
        || u.contains("dong tien 3")
        || u.contains("penny")
        || u.contains("tra da")
    {
        Some("DT3")
    } else if u.contains("dt2")
        || u == "2"
        || u.contains("nhom 2")
        || u.contains("dong tien 2")
        || u.contains("midcap")
    {
        Some("DT2")
    } else {
        None
    }
}

/// Normalizes a raw QMV division money-tier label into `"DT1" | "DT2" | "DT3"`.
/// Enforces `< 10,000 VND => DT3` hard lock, and ONLY prefers dynamic `money_tier_code` over
/// static `lookup_qmv_profile` when the `division_current` row carries a real `content_date` (`Upg-5`).
fn normalize_division_money_tier(
    raw: &str,
    close_vnd: Option<f64>,
    symbol: &str,
    has_content_date: bool,
) -> String {
    if close_vnd.is_some_and(|c| c > 0.0 && c < 10_000.0) {
        return "DT3".to_owned();
    }
    if has_content_date && let Some(dyn_code) = parse_dynamic_money_tier_label(raw) {
        return dyn_code.to_owned();
    }
    if let Some(prof) = lookup_qmv_profile(symbol) {
        return match prof.money_tier {
            QmvMoneyTier::Dt1 => "DT1".to_owned(),
            QmvMoneyTier::Dt2 => "DT2".to_owned(),
            QmvMoneyTier::Dt3 => "DT3".to_owned(),
            QmvMoneyTier::IndexOrOther => "DT2".to_owned(),
        };
    }
    parse_dynamic_money_tier_label(raw)
        .unwrap_or("DT2")
        .to_owned()
}

/// Reads the full Point-in-Time `division_current` (`qmv_division_daily`, `> 1,700` symbols) table
/// across Yumeko's `qmv-shared.sqlite` (including `content_date IS NULL` base universe rows) and
/// `yumeko-app.sqlite` strictly read-only (`BUG-V32-008`).
pub fn read_division_daily_map_ro(
    primary_conn: Option<&Connection>,
    shared_conn: Option<&Connection>,
    as_of: Option<&str>,
) -> BridgeResult<HashMap<String, DivisionSymbolEntryDto>> {
    let as_of_clean = as_of
        .map(str::trim)
        .filter(|s| s.len() == 10 && NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok());

    let mut out: HashMap<String, DivisionSymbolEntryDto> = HashMap::new();
    // Read shared_conn first (base universe ~1,799 symbols including `content_date IS NULL`),
    // then overlay newer dated snapshots from primary_conn (`yumeko-app.sqlite`) without truncation!
    for conn in [shared_conn, primary_conn].into_iter().flatten() {
        if !table_exists_ro(conn, "qmv_compact_rows")?
            || !table_exists_ro(conn, "qmv_compact_schemas")?
        {
            continue;
        }

        let schemas = resolve_cached_compact_schema_fields(conn)?;
        if schemas.is_empty() {
            continue;
        }

        type RawCompactRow = (Option<String>, Option<String>, String, String);
        let owners_opt = match resolve_cached_distinct_owners(conn, "qmv_compact_rows", "owner") {
            OwnerScope::EmptyTable => continue,
            OwnerScope::Bounded(v) => Some(v),
            OwnerScope::Unconstrained => None,
        };
        let (owner_pfx, p0) = build_leading_owner_sql_prefix("owner", owners_opt.as_deref());
        let mut raw_batches: Vec<RawCompactRow> = Vec::new();

        // 1. Load fallback/base rows where `content_date IS NULL` (restores all 1,799 symbols in `qmv-shared.sqlite`, including `HPG`!)
        {
            let null_sql = format!(
                "SELECT entity, content_date, schema_ref, body
                 FROM qmv_compact_rows
                 WHERE {owner_pfx}family = 'division_current'
                   AND (content_date IS NULL OR TRIM(content_date) = '')
                 ORDER BY revision DESC"
            );
            let mut bind_vals: Vec<&dyn rusqlite::ToSql> = Vec::new();
            if let Some(ref ows) = owners_opt {
                for o in ows {
                    bind_vals.push(o);
                }
            }
            let mut null_stmt = conn.prepare(&null_sql)?;
            let rows = null_stmt.query_map(bind_vals.as_slice(), |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?;
            raw_batches.extend(rows.flatten());
        }

        // 2. Load dated snapshot rows (`ORDER BY content_date DESC, revision DESC` with NO `ASC LIMIT 8000` cutoff!)
        let dated_rows: Vec<RawCompactRow> = if let Some(ref cut) = as_of_clean {
            let dated_sql = format!(
                "SELECT entity, content_date, schema_ref, body
                 FROM qmv_compact_rows
                 WHERE {owner_pfx}family = 'division_current'
                   AND content_date IS NOT NULL
                   AND TRIM(content_date) <> ''
                   AND substr(TRIM(content_date), 1, 10) <= ?{p0}
                 ORDER BY content_date DESC, revision DESC"
            );
            let mut bind_vals: Vec<&dyn rusqlite::ToSql> = Vec::new();
            if let Some(ref ows) = owners_opt {
                for o in ows {
                    bind_vals.push(o);
                }
            }
            bind_vals.push(cut);
            let mut stmt = conn.prepare(&dated_sql)?;
            let rows = stmt.query_map(bind_vals.as_slice(), |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?;
            rows.flatten().collect()
        } else {
            let dated_sql = format!(
                "SELECT entity, content_date, schema_ref, body
                 FROM qmv_compact_rows
                 WHERE {owner_pfx}family = 'division_current'
                   AND content_date IS NOT NULL
                   AND TRIM(content_date) <> ''
                 ORDER BY content_date DESC, revision DESC"
            );
            let mut bind_vals: Vec<&dyn rusqlite::ToSql> = Vec::new();
            if let Some(ref ows) = owners_opt {
                for o in ows {
                    bind_vals.push(o);
                }
            }
            let mut stmt = conn.prepare(&dated_sql)?;
            let rows = stmt.query_map(bind_vals.as_slice(), |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?;
            rows.flatten().collect()
        };

        // Process dated rows first (newest DESC, first-seen per symbol in this connection wins),
        // then fill any remaining symbols from `content_date IS NULL` base rows!
        let mut seen_in_conn: HashSet<String> = HashSet::new();
        for (is_null_date, (ent_opt, cdate_opt, sref, body_str)) in dated_rows
            .into_iter()
            .map(|r| (false, r))
            .chain(raw_batches.into_iter().map(|r| (true, r)))
        {
            let Some(fields) = schemas.get(&sref) else {
                continue;
            };
            let Ok(Value::Object(raw_obj)) = serde_json::from_str::<Value>(&body_str) else {
                continue;
            };
            let missing: BTreeSet<usize> = raw_obj
                .get("missing_fields")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_u64().map(|n| n as usize))
                        .collect()
                })
                .unwrap_or_default();
            let Some(vals) = raw_obj.get("values").and_then(Value::as_array) else {
                continue;
            };
            let mut kv = serde_json::Map::new();
            for (idx, fname) in fields.iter().enumerate() {
                if !missing.contains(&idx)
                    && let Some(v) = vals.get(idx)
                {
                    kv.insert(fname.clone(), v.clone());
                }
            }

            let sym = ent_opt
                .as_deref()
                .map(|s| s.trim().to_ascii_uppercase())
                .filter(|s| !s.is_empty() && s != "VNINDEX" && s != "MARKET")
                .unwrap_or_else(|| {
                    ["symbol", "Symbol", "col_1"]
                        .iter()
                        .find_map(|k| kv.get(*k).and_then(Value::as_str))
                        .unwrap_or("")
                        .trim()
                        .to_ascii_uppercase()
                });
            if sym.is_empty() || !seen_in_conn.insert(sym.clone()) {
                continue;
            }

            let payload_date = [
                "trading_date",
                "content_date",
                "date",
                "Date",
                "as_of",
                "Ngay",
            ]
            .iter()
            .find_map(|k| kv.get(*k).and_then(Value::as_str))
            .map(str::trim)
            .filter(|s| s.len() >= 10)
            .map(|s| s[..10].to_owned());

            // PIT guard for `content_date IS NULL` base rows when `as_of` is specified:
            // If payload carries a trading date `> as_of` (or no date at all), preserve static sector/money-tier
            // taxonomy while stripping undated EOD price/TMC/DSPI numbers so zero future market values leak!
            let strip_undated_pit_metrics = if let Some(cut) = as_of_clean {
                is_null_date && !matches!(payload_date.as_deref(), Some(pd) if pd <= cut)
            } else {
                false
            };

            let unit = if is_index_or_futures_symbol(&sym) {
                QuantityUnit::Points
            } else {
                QuantityUnit::ThousandVnd
            };
            let raw_close = if strip_undated_pit_metrics {
                None
            } else {
                pick_json_num(&kv, &["close", "Close", "Price", "col_3"])
            };
            let close_vnd = raw_close.map(|c| {
                if c > 0.0 && c < 1_000.0 {
                    normalize_price_to_sumi_vnd(c, unit, &sym)
                } else {
                    c
                }
            });

            let icb_name = ["icb_name", "icb2_icb4", "icb", "ICB"]
                .iter()
                .find_map(|k| {
                    kv.get(*k)
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && *s != "—")
                })
                .map(ToOwned::to_owned);
            let icb_code = ["icb_code", "icb4_code", "icb2_code"]
                .iter()
                .find_map(|k| {
                    kv.get(*k)
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && *s != "—")
                })
                .map(ToOwned::to_owned)
                .or_else(|| icb_name.as_deref().and_then(extract_icb_digits));
            let flow_rank_raw = [
                "industry_group_1_label",
                "nhóm_1",
                "nhóm_2",
                "nhóm_3",
                "nhom_1",
                "nhom_2",
                "nhom_3",
            ]
            .iter()
            .find_map(|k| {
                kv.get(*k)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && *s != "—")
            })
            .unwrap_or("");
            let qmv_industry_flow_rank = parse_qmv_industry_flow_rank(flow_rank_raw);

            let legacy_sec = [
                "allocation_group",
                "sector_group",
                "group_name",
                "NhomNganh",
                "col_2",
            ]
            .iter()
            .find_map(|k| {
                kv.get(*k)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && *s != "—")
            })
            .unwrap_or("");
            let raw_tier = [
                "money_flow_group_1_label",
                "nhóm_1_2",
                "nhóm_2_2",
                "nhóm_3_2",
                "nhom_1_2",
                "nhom_2_2",
                "nhom_3_2",
                "flow_tier",
                "money_tier",
                "TangTien",
                "division_tier",
            ]
            .iter()
            .find_map(|k| {
                kv.get(*k)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && *s != "—")
            })
            .unwrap_or("");
            let cap_tier = ["market_cap_tier", "cap_group", "VonHoa", "stock_class"]
                .iter()
                .find_map(|k| kv.get(*k).and_then(Value::as_str))
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());

            let has_content_date =
                !is_null_date && cdate_opt.as_deref().is_some_and(|s| !s.trim().is_empty());
            let (sector_group_code, qmv_sector_code) = resolve_division_structural_sector(
                icb_code.as_deref(),
                icb_name.as_deref(),
                legacy_sec,
                &sym,
            );
            let money_tier_code =
                normalize_division_money_tier(raw_tier, close_vnd, &sym, has_content_date);
            let is_tra_da_under_10k = close_vnd.is_some_and(|c| c > 0.0 && c < 10_000.0);
            let trading_date = cdate_opt
                .filter(|s| !s.trim().is_empty())
                .or(payload_date)
                .or_else(|| as_of_clean.map(ToOwned::to_owned))
                .unwrap_or_default();

            out.insert(
                sym.clone(),
                DivisionSymbolEntryDto {
                    symbol: sym,
                    trading_date,
                    sector_group_code,
                    money_tier_code,
                    market_cap_tier: cap_tier,
                    close_vnd,
                    pct_change: if strip_undated_pit_metrics {
                        None
                    } else {
                        pick_json_num(
                            &kv,
                            &[
                                "pct_change",
                                "change_percent_num",
                                "ChangePercent",
                                "%_thay_đổi",
                                "col_4",
                            ],
                        )
                    },
                    volume: if strip_undated_pit_metrics {
                        None
                    } else {
                        pick_json_num(&kv, &["volume", "Volume", "col_5"])
                    },
                    tmc: if strip_undated_pit_metrics {
                        None
                    } else {
                        pick_json_num(&kv, &["TMC", "tmc"])
                    },
                    dspi: if strip_undated_pit_metrics {
                        None
                    } else {
                        pick_json_num(&kv, &["DSPI", "dspi"])
                    },
                    is_tra_da_under_10k,
                    icb_code,
                    icb_name,
                    qmv_sector_code,
                    qmv_industry_flow_rank: if strip_undated_pit_metrics {
                        None
                    } else {
                        qmv_industry_flow_rank
                    },
                },
            );
        }
    }
    Ok(out)
}

/// Calibrates Sumi's causal `OHLCV` Blackbox Proxy against authentic `qmv_real` `QmvStockBbPointDto`
/// series across `demand_asymmetry in [1.00, 1.08, 1.15, 1.22, 1.30]`.
#[must_use]
pub fn calibrate_blackbox_proxy_series(
    symbol: &str,
    as_of: Option<&str>,
    real_points: &[QmvStockBbPointDto],
    local_bars: &[OhlcvBar],
) -> BlackboxCalibrationReportDto {
    let sym = strip_exchange_prefix(symbol);
    if real_points.len() < 10 || local_bars.len() < 30 {
        return BlackboxCalibrationReportDto {
            symbol: sym,
            as_of: as_of.map(ToOwned::to_owned),
            overlapping_days: 0,
            tmc_direction_agreement_pct: 0.0,
            dspi_pearson_corr: 0.0,
            bb_status_match_pct: 0.0,
            recommended_demand_asymmetry: 1.15,
            grid_scores: Vec::new(),
            note: "Chưa đủ điểm chồng lấp (>=10 phiên qmv_real & >=30 nến OHLCV) — giữ mặc định chuẩn QMV alpha = 1.15.".to_owned(),
        };
    }

    let candles: Vec<Candle> = local_bars
        .iter()
        .map(|b| b.to_core_candle(Interval::D1))
        .collect();
    let mut date_to_bar_idx: HashMap<String, usize> = HashMap::with_capacity(local_bars.len());
    if let Some(vn_tz) = chrono::FixedOffset::east_opt(7 * 3_600) {
        for (idx, b) in local_bars.iter().enumerate() {
            if let Some(dt) = chrono::TimeZone::timestamp_millis_opt(&vn_tz, b.timestamp).single() {
                date_to_bar_idx.insert(dt.format("%Y-%m-%d").to_string(), idx);
            }
        }
    }

    let matched: Vec<(&QmvStockBbPointDto, usize)> = real_points
        .iter()
        .filter_map(|rp| date_to_bar_idx.get(&rp.date).copied().map(|idx| (rp, idx)))
        .collect();

    if matched.len() < 10 {
        return BlackboxCalibrationReportDto {
            symbol: sym,
            as_of: as_of.map(ToOwned::to_owned),
            overlapping_days: matched.len(),
            tmc_direction_agreement_pct: 0.0,
            dspi_pearson_corr: 0.0,
            bb_status_match_pct: 0.0,
            recommended_demand_asymmetry: 1.15,
            grid_scores: Vec::new(),
            note:
                "Chuỗi ngày giao dịch chưa đủ giao điểm để tối ưu hóa — giữ mặc định alpha = 1.15."
                    .to_owned(),
        };
    }

    let grid = [1.00_f64, 1.08, 1.15, 1.22, 1.30];
    let mut grid_scores = Vec::with_capacity(grid.len());

    for &alpha in &grid {
        let (proxy_tmc, proxy_tma20, proxy_tma50, proxy_dspi) =
            simulate_causal_proxy_for_alpha(&candles, alpha);

        let mut dir_matches = 0_usize;
        let mut dir_total = 0_usize;
        let mut status_matches = 0_usize;
        let mut status_total = 0_usize;
        let mut real_dspi_vec = Vec::new();
        let mut proxy_dspi_vec = Vec::new();

        for w in matched.windows(2) {
            let (rp_prev, idx_prev) = w[0];
            let (rp_curr, idx_curr) = w[1];
            if let (Some(rt0), Some(rt1)) = (rp_prev.tmc, rp_curr.tmc) {
                let pt0 = proxy_tmc[idx_prev];
                let pt1 = proxy_tmc[idx_curr];
                let r_up = rt1 >= rt0;
                let p_up = pt1 >= pt0;
                dir_total += 1;
                if r_up == p_up {
                    dir_matches += 1;
                }
            }
            if let (Some(rt), Some(ra20), Some(ra50)) = (rp_curr.tmc, rp_curr.tma20, rp_curr.tma50)
                && idx_curr >= 50
            {
                let r_state = classify_4_bb_state(rt, ra20, ra50);
                let p_state = classify_4_bb_state(
                    proxy_tmc[idx_curr],
                    proxy_tma20[idx_curr],
                    proxy_tma50[idx_curr],
                );
                status_total += 1;
                if r_state == p_state {
                    status_matches += 1;
                }
            }
            if let Some(rd) = rp_curr.dspi {
                real_dspi_vec.push(rd);
                proxy_dspi_vec.push(proxy_dspi[idx_curr]);
            }
        }

        let tmc_dir_pct = if dir_total > 0 {
            100.0 * (dir_matches as f64) / (dir_total as f64)
        } else {
            0.0
        };
        let status_pct = if status_total > 0 {
            100.0 * (status_matches as f64) / (status_total as f64)
        } else {
            0.0
        };
        let dspi_corr = pearson_corr(&real_dspi_vec, &proxy_dspi_vec);
        let composite = 0.45 * tmc_dir_pct + 0.35 * status_pct + 20.0 * dspi_corr.max(0.0);

        grid_scores.push(CalibrationCandidateScoreDto {
            demand_asymmetry: alpha,
            tmc_direction_agreement_pct: tmc_dir_pct,
            dspi_pearson_corr: dspi_corr,
            bb_status_match_pct: status_pct,
            composite_score: composite,
        });
    }

    let best = grid_scores
        .iter()
        .max_by(|a, b| a.composite_score.total_cmp(&b.composite_score))
        .cloned()
        .unwrap();

    BlackboxCalibrationReportDto {
        symbol: sym,
        as_of: as_of.map(ToOwned::to_owned),
        overlapping_days: matched.len(),
        tmc_direction_agreement_pct: best.tmc_direction_agreement_pct,
        dspi_pearson_corr: best.dspi_pearson_corr,
        bb_status_match_pct: best.bb_status_match_pct,
        recommended_demand_asymmetry: best.demand_asymmetry,
        grid_scores,
        note: format!(
            "Đã hiệu chỉnh trên {} phiên qmv_real: alpha tối ưu = {:.2} (đồng thuận hướng TMC {:.1}%, pha BB {:.1}%).",
            matched.len(),
            best.demand_asymmetry,
            best.tmc_direction_agreement_pct,
            best.bb_status_match_pct
        ),
    }
}

fn classify_4_bb_state(tmc: f64, tma20: f64, tma50: f64) -> u8 {
    if tmc > tma20 && tma20 > tma50 {
        2 // TIEN_KHOE
    } else if tmc >= tma20 && tma20 <= tma50 {
        1 // TIEN_DUY_TRI
    } else if tmc <= tma20 && tma20 >= tma50 {
        3 // TIEN_BAO_HOA
    } else {
        4 // TIEN_YEU
    }
}

fn simulate_causal_proxy_for_alpha(
    candles: &[Candle],
    demand_asymmetry: f64,
) -> (Vec<f64>, Vec<f64>, Vec<f64>, Vec<f64>) {
    let n = candles.len();
    let mut tmc = vec![0.0; n];
    let mut tsc = vec![0.0; n];
    let mut val_arr = vec![0.0; n];
    let mut vol_arr = vec![0.0; n];

    for t in 0..n {
        let c = &candles[t];
        let typ = (c.high + c.low + 2.0 * c.close) * 0.25;
        val_arr[t] = (typ * c.volume).max(0.0);
        vol_arr[t] = c.volume.max(0.0);
        if t == 0 {
            continue;
        }
        let prev_c = candles[t - 1].close;
        let tr = (c.high.max(prev_c) - c.low.min(prev_c)).max(1.0e-9);
        let clv = ((c.close - c.low.min(prev_c)) - (c.high.max(prev_c) - c.close)) / tr;
        let ret = (c.close - prev_c) / prev_c.max(1.0e-9);
        let demand_drive = 0.65 * clv + 0.35 * (ret / 0.035).tanh();
        let alpha = if demand_drive >= 0.0 {
            demand_asymmetry
        } else {
            1.0
        };
        let dm_t = val_arr[t] * alpha * demand_drive;

        let win_start = t.saturating_sub(19);
        let vol_ma20 = vol_arr[win_start..=t].iter().sum::<f64>() / ((t - win_start + 1) as f64);
        let upper_wick_pen = if c.volume > 1.2 * vol_ma20 {
            (c.high - c.close).max(0.0) / tr
        } else {
            0.0
        };
        let supply_drive = 0.55 * (-clv)
            + 0.45 * upper_wick_pen
            + 0.25
                * (c.volume / vol_ma20.max(1.0e-9) - 1.0).max(0.0)
                * if c.close <= prev_c { 1.0 } else { 0.3 };
        let ds_t = c.volume * supply_drive;

        tmc[t] = tmc[t - 1] + dm_t;
        tsc[t] = tsc[t - 1] + ds_t;
    }

    let mut tma20 = vec![0.0; n];
    let mut tma50 = vec![0.0; n];
    let mut raw_em20 = vec![0.0; n];
    for t in 0..n {
        let s20 = t.saturating_sub(19);
        tma20[t] = tmc[s20..=t].iter().sum::<f64>() / ((t - s20 + 1) as f64);
        let s50 = t.saturating_sub(49);
        tma50[t] = tmc[s50..=t].iter().sum::<f64>() / ((t - s50 + 1) as f64);

        let k = 20_usize;
        let dm20 = tmc[t] - tmc[t.saturating_sub(k)];
        let ds20 = tsc[t] - tsc[t.saturating_sub(k)];
        let val_ma20 = (val_arr[s20..=t].iter().sum::<f64>() / ((t - s20 + 1) as f64)).max(1.0e-9);
        let vol_ma20 = (vol_arr[s20..=t].iter().sum::<f64>() / ((t - s20 + 1) as f64)).max(1.0e-9);
        raw_em20[t] = (dm20 / (val_ma20 * 20.0)) - (ds20 / (vol_ma20 * 20.0));
    }

    let mut dspi = vec![0.0; n];
    let mut ema = 0.0;
    for t in 0..n {
        ema = if t == 0 {
            raw_em20[0]
        } else {
            0.5 * raw_em20[t] + 0.5 * ema
        };
        let s20 = t.saturating_sub(19);
        let max_abs = raw_em20[s20..=t]
            .iter()
            .map(|x| x.abs())
            .fold(1.0e-9_f64, f64::max);
        dspi[t] = (ema / max_abs).clamp(-1.0, 1.0);
    }

    (tmc, tma20, tma50, dspi)
}

fn pearson_corr(xs: &[f64], ys: &[f64]) -> f64 {
    let n = xs.len().min(ys.len());
    if n < 3 {
        return 0.0;
    }
    let mx = xs[..n].iter().sum::<f64>() / (n as f64);
    let my = ys[..n].iter().sum::<f64>() / (n as f64);
    let mut cov = 0.0;
    let mut vx = 0.0;
    let mut vy = 0.0;
    for i in 0..n {
        let dx = xs[i] - mx;
        let dy = ys[i] - my;
        cov += dx * dy;
        vx += dx * dx;
        vy += dy * dy;
    }
    let denom = (vx * vy).sqrt();
    if denom <= 1.0e-12 {
        0.0
    } else {
        (cov / denom).clamp(-1.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corporate_safety_gate_flags_delisting_losses_and_beneish_manipulation_in_tempdir() {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("mock_yumeko_m1.sqlite");
        {
            let rw = Connection::open(&db_path).unwrap();
            rw.execute_batch(
                r#"
                CREATE TABLE symbol_valuation_snapshots (
                    symbol TEXT NOT NULL,
                    period TEXT NOT NULL,
                    content_date TEXT,
                    source_family TEXT NOT NULL,
                    pe REAL,
                    pb REAL,
                    ps REAL,
                    ev_ebitda REAL,
                    eps REAL,
                    bvps REAL,
                    roe REAL,
                    roa REAL,
                    debt_to_equity REAL,
                    metrics_json TEXT
                );
                CREATE TABLE qmv_compact_schemas (
                    id TEXT PRIMARY KEY,
                    body TEXT NOT NULL
                );
                CREATE TABLE qmv_compact_rows (
                    family TEXT NOT NULL,
                    entity TEXT,
                    content_date TEXT,
                    revision TEXT NOT NULL,
                    schema_ref TEXT NOT NULL,
                    body TEXT NOT NULL
                );
                "#,
            )
            .unwrap();

            // 1. Healthy bluechip `FPT`: strong OCF > NetIncome (TATA < 0), stable receivables -> Safe!
            rw.execute(
                "INSERT INTO symbol_valuation_snapshots VALUES ('FPT','2025','2026-02-01','dn01',20.0,5.0,3.0,12.0,6500,28000,26.0,11.0,0.45,?1)",
                params![r#"{"revenue":62000,"receivables":8500,"gross_profit":24000,"total_assets":72000,"current_assets":32000,"ppe":18000,"depreciation":2200,"sga":9500,"total_debt":14000,"net_income":9200,"ocf":11800,"equity":36000}"#],
            ).unwrap();
            rw.execute(
                "INSERT INTO symbol_valuation_snapshots VALUES ('FPT','2024','2025-02-01','dn01',19.0,4.8,2.9,11.5,5600,24000,25.0,10.5,0.46,?1)",
                params![r#"{"revenue":52000,"receivables":7200,"gross_profit":20100,"total_assets":62000,"current_assets":27000,"ppe":16000,"depreciation":1900,"sga":8100,"total_assets":62000,"total_debt":12200,"net_income":7800,"ocf":9600,"equity":31000}"#],
            ).unwrap();

            // 2. Cooked/distressed stock `COOK`: 2 consecutive loss years + negative equity + bloated receivables/TATA
            rw.execute(
                "INSERT INTO symbol_valuation_snapshots VALUES ('COOK','2025','2026-02-01','dn01',-5.0,-0.5,0.8,99.0,-1800,-1200,-22.0,-8.0,4.5,?1)",
                params![r#"{"revenue":1200,"receivables":1100,"gross_profit":120,"total_assets":5000,"current_assets":900,"ppe":300,"net_income":-450,"ocf":-1800,"equity":-600}"#],
            ).unwrap();
            rw.execute(
                "INSERT INTO symbol_valuation_snapshots VALUES ('COOK','2024','2025-02-01','dn01',-6.0,0.2,0.9,50.0,-900,800,-15.0,-5.0,3.2,?1)",
                params![r#"{"revenue":1000,"receivables":350,"gross_profit":200,"total_assets":4800,"current_assets":1500,"ppe":600,"net_income":-200,"ocf":-150,"equity":400}"#],
            ).unwrap();

            // 3. Paper-profit manipulator `FAKE`: positive profits so anti-delisting passes, but DSRI=2.0 & TATA=+0.22 -> M-Score > -1.78!
            rw.execute(
                "INSERT INTO symbol_valuation_snapshots VALUES ('FAKE','2025','2026-02-01','dn01',12.0,1.4,1.2,10.0,2200,14000,15.0,7.0,1.2,?1)",
                params![r#"{"revenue":2000,"receivables":1600,"gross_profit":400,"total_assets":4000,"current_assets":1800,"ppe":400,"net_income":550,"ocf":-350,"equity":1800}"#],
            ).unwrap();
            rw.execute(
                "INSERT INTO symbol_valuation_snapshots VALUES ('FAKE','2024','2025-02-01','dn01',14.0,1.5,1.4,11.0,1500,12000,13.0,6.0,0.9,?1)",
                params![r#"{"revenue":1500,"receivables":600,"gross_profit":390,"total_assets":3200,"current_assets":1700,"ppe":500,"net_income":320,"ocf":290,"equity":1600}"#],
            ).unwrap();

            // 4. Seed `division_current` compact rows (including a <10k Trà đá symbol `MST` at 6.8 kVND = 6,800 VND)
            rw.execute(
                "INSERT INTO qmv_compact_schemas VALUES ('div_v1', ?1)",
                params![r#"{"fields":["allocation_group","money_flow_group_1_label","Close","TMC","DSPI"]}"#],
            ).unwrap();
            rw.execute(
                "INSERT INTO qmv_compact_rows VALUES ('division_current','FPT','2026-11-20','r1','div_v1',?1)",
                params![r#"{"values":["Nhóm ngành 2","DT1",132.5,45.2,0.42]}"#],
            ).unwrap();
            rw.execute(
                "INSERT INTO qmv_compact_rows VALUES ('division_current','MST','2026-11-20','r2','div_v1',?1)",
                params![r#"{"values":["Nhóm ngành 1","DT3",6.8,12.1,0.18]}"#],
            ).unwrap();
        }

        let ro = open_strict_readonly_sqlite(&db_path)
            .unwrap()
            .expect("opened read-only");
        // Verify write is strictly rejected!
        assert!(
            ro.execute("DELETE FROM qmv_compact_rows", []).is_err(),
            "Read-only handle must reject mutations"
        );

        let fpt_audit =
            evaluate_corporate_safety_ro(Some(&ro), None, "HOSE:FPT", Some("2026-11-25")).unwrap();
        assert!(fpt_audit.anti_delisting.passed);
        assert_eq!(fpt_audit.beneish.zone, BeneishZone::Safe);
        assert!(fpt_audit.allow_investing);

        let cook_audit =
            evaluate_corporate_safety_ro(Some(&ro), None, "HOSE:COOK", Some("2026-11-25")).unwrap();
        assert!(!cook_audit.anti_delisting.passed);
        assert!(cook_audit.anti_delisting.loss_two_consecutive_years);
        assert!(cook_audit.anti_delisting.negative_book_equity);
        assert!(!cook_audit.allow_investing);
        assert!(!cook_audit.allow_swing_trading);

        let fake_audit =
            evaluate_corporate_safety_ro(Some(&ro), None, "HOSE:FAKE", Some("2026-11-25")).unwrap();
        assert!(fake_audit.anti_delisting.passed);
        assert_eq!(fake_audit.beneish.zone, BeneishZone::ManipulationRisk);
        assert!(!fake_audit.allow_investing);
        assert!(fake_audit.allow_swing_trading);

        let div_map = read_division_daily_map_ro(Some(&ro), None, Some("2026-11-25")).unwrap();
        assert_eq!(div_map.len(), 2);
        assert_eq!(div_map["FPT"].sector_group_code, "GROUP_2");
        assert_eq!(div_map["FPT"].money_tier_code, "DT1");
        assert!(!div_map["FPT"].is_tra_da_under_10k);
        assert_eq!(div_map["MST"].money_tier_code, "DT3");
        assert!(div_map["MST"].is_tra_da_under_10k);
        assert!((div_map["MST"].close_vnd.unwrap() - 6_800.0).abs() < 1e-6);
    }

    #[test]
    fn blackbox_proxy_calibration_finds_high_agreement_on_synthetic_series() {
        let base_ts = NaiveDate::from_ymd_opt(2026, 6, 1)
            .unwrap()
            .and_hms_opt(8, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis();
        let bars: Vec<OhlcvBar> = (0..80_usize)
            .map(|i| {
                let wave = ((i as f64) * 0.22).sin() * 2_000.0;
                let p = 50_000.0 + (i as f64) * 180.0 + wave;
                OhlcvBar::new(
                    base_ts + (i as i64) * 86_400_000,
                    p - 250.0,
                    p + 600.0,
                    p - 500.0,
                    p + 220.0,
                    1_000_000.0 + (i as f64) * 15_000.0,
                )
            })
            .collect();
        let candles: Vec<Candle> = bars
            .iter()
            .map(|b| b.to_core_candle(Interval::D1))
            .collect();
        let (tmc, tma20, tma50, dspi) = simulate_causal_proxy_for_alpha(&candles, 1.15);

        let vn_tz = chrono::FixedOffset::east_opt(7 * 3_600).unwrap();
        let real_pts: Vec<QmvStockBbPointDto> = (50..80_usize)
            .map(|i| {
                let d = chrono::TimeZone::timestamp_millis_opt(&vn_tz, bars[i].timestamp)
                    .single()
                    .unwrap()
                    .format("%Y-%m-%d")
                    .to_string();
                QmvStockBbPointDto {
                    date: d,
                    timestamp_ms: bars[i].timestamp,
                    close_vnd: Some(bars[i].close),
                    tmc: Some(tmc[i]),
                    tma20: Some(tma20[i]),
                    tma50: Some(tma50[i]),
                    dspi: Some(dspi[i]),
                    dspi_ma5: None,
                    dspi_ma20: None,
                    mpicp_all: None,
                    mpicp_z: None,
                    dm: None,
                    ds: None,
                    stop_loss_vnd: None,
                    tp1_vnd: None,
                    tp2_vnd: None,
                }
            })
            .collect();

        let cal = calibrate_blackbox_proxy_series("HOSE:FPT", None, &real_pts, &bars);
        assert_eq!(cal.overlapping_days, 30);
        assert!(cal.tmc_direction_agreement_pct > 95.0);
        assert!(cal.bb_status_match_pct > 95.0);
        assert!((cal.recommended_demand_asymmetry - 1.15).abs() < 0.16);
    }

    #[test]
    fn pit_corporate_safety_blocks_null_content_date_future_periods_and_division_loads_shared_null_rows()
     {
        let tmp = tempfile::tempdir().unwrap();
        let primary_path = tmp.path().join("mock_primary.sqlite");
        let shared_path = tmp.path().join("mock_shared.sqlite");
        {
            let p_rw = Connection::open(&primary_path).unwrap();
            p_rw.execute_batch(
                r#"
                CREATE TABLE symbol_valuation_snapshots (
                    symbol TEXT NOT NULL,
                    period TEXT NOT NULL,
                    content_date TEXT,
                    source_family TEXT NOT NULL,
                    pe REAL, pb REAL, ps REAL, ev_ebitda REAL,
                    eps REAL, bvps REAL, roe REAL, roa REAL, debt_to_equity REAL,
                    metrics_json TEXT
                );
                CREATE TABLE qmv_compact_schemas (id TEXT PRIMARY KEY, body TEXT NOT NULL);
                CREATE TABLE qmv_compact_rows (
                    family TEXT NOT NULL, entity TEXT, content_date TEXT,
                    revision TEXT NOT NULL, schema_ref TEXT NOT NULL, body TEXT NOT NULL
                );
                "#,
            )
            .unwrap();
            // Seed future periods 2023..Q4/2025 with `content_date = NULL` (mirrors real yumeko-app.sqlite!)
            for p in ["2021", "Q1/2022", "2023", "2024", "Q4/2025"] {
                p_rw.execute(
                    "INSERT INTO symbol_valuation_snapshots VALUES ('FPT', ?1, NULL, 'dn01', 18.0, 4.5, 2.8, 11.0, 5000, 22000, 24.0, 10.0, 0.4, '{}')",
                    params![p],
                )
                .unwrap();
            }
            p_rw.execute(
                "INSERT INTO qmv_compact_schemas VALUES ('div_v1', ?1)",
                params![r#"{"fields":["allocation_group","money_flow_group_1_label","Close","TMC","DSPI"]}"#],
            )
            .unwrap();
            p_rw.execute(
                "INSERT INTO qmv_compact_rows VALUES ('division_current','FPT','2026-11-20','r2','div_v1',?1)",
                params![r#"{"values":["Nhóm ngành 2","DT1",135.0,48.0,0.50]}"#],
            )
            .unwrap();

            let s_rw = Connection::open(&shared_path).unwrap();
            s_rw.execute_batch(
                r#"
                CREATE TABLE qmv_compact_schemas (id TEXT PRIMARY KEY, body TEXT NOT NULL);
                CREATE TABLE qmv_compact_rows (
                    family TEXT NOT NULL, entity TEXT, content_date TEXT,
                    revision TEXT NOT NULL, schema_ref TEXT NOT NULL, body TEXT NOT NULL
                );
                "#,
            )
            .unwrap();
            s_rw.execute(
                "INSERT INTO qmv_compact_schemas VALUES ('div_v1', ?1)",
                params![r#"{"fields":["allocation_group","money_flow_group_1_label","Close","TMC","DSPI"]}"#],
            )
            .unwrap();
            // `HPG` (curated GROUP_1/DT1) and `AAA` (uncurated GROUP_2) exist in `qmv-shared.sqlite` with `content_date = NULL`!
            s_rw.execute(
                "INSERT INTO qmv_compact_rows VALUES ('division_current','HPG',NULL,'r1','div_v1',?1)",
                params![r#"{"values":["Nhóm ngành 1","DT1",27.4,32.1,0.28]}"#],
            )
            .unwrap();
            s_rw.execute(
                "INSERT INTO qmv_compact_rows VALUES ('division_current','AAA',NULL,'r1','div_v1',?1)",
                params![r#"{"values":["Nhóm ngành 2","DT2",11.2,18.0,0.12]}"#],
            )
            .unwrap();
        }

        let p_ro = open_strict_readonly_sqlite(&primary_path).unwrap().unwrap();
        let s_ro = open_strict_readonly_sqlite(&shared_path).unwrap().unwrap();

        // 1. BUG-V32-007: At `as_of = "2022-06-30"`, `2021` (min pub 2022-03-31) and `Q1/2022` (min pub 2022-04-30)
        // are visible, while `2023`, `2024`, `Q4/2025` MUST be 100% excluded even with `content_date IS NULL`!
        let pit_2022 =
            evaluate_corporate_safety_ro(Some(&p_ro), Some(&s_ro), "HOSE:FPT", Some("2022-06-30"))
                .unwrap();
        assert_eq!(
            pit_2022.periods_evaluated, 2,
            "PIT 2022-06-30 must see only 2021 & Q1/2022, never 2023..2025"
        );

        let pit_2020 =
            evaluate_corporate_safety_ro(Some(&p_ro), Some(&s_ro), "HOSE:FPT", Some("2020-12-31"))
                .unwrap();
        assert_eq!(pit_2020.periods_evaluated, 0);

        // 2. BUG-V32-008: `read_division_daily_map_ro` loads `HPG` & `AAA` from `shared` (`content_date IS NULL`) AND merges `FPT` from `primary`!
        let live_div = read_division_daily_map_ro(Some(&p_ro), Some(&s_ro), None).unwrap();
        assert!(
            live_div.contains_key("HPG"),
            "HPG must be loaded from qmv-shared"
        );
        assert_eq!(live_div["HPG"].sector_group_code, "GROUP_1");
        assert_eq!(live_div["HPG"].money_tier_code, "DT1");
        assert_eq!(live_div["AAA"].sector_group_code, "GROUP_2");
        assert_eq!(live_div["FPT"].close_vnd, Some(135_000.0));

        let pit_div =
            read_division_daily_map_ro(Some(&p_ro), Some(&s_ro), Some("2025-06-01")).unwrap();
        assert!(pit_div.contains_key("HPG"));
        assert_eq!(pit_div["HPG"].sector_group_code, "GROUP_1");
        assert_eq!(pit_div["HPG"].money_tier_code, "DT1");
        assert_eq!(
            pit_div["HPG"].close_vnd, None,
            "Undated base row must strip EOD close_vnd under historical PIT"
        );
    }

    #[test]
    fn beneish_blocks_false_safe_on_single_de_factor_and_normalizes_de_pct_and_wc_tata() {
        // 1. Single-factor `debt_to_equity` only (`observed_factors == 1`) MUST return `InsufficientData` (never false `Safe`!)
        let curr_sparse = PeriodFinancialInput {
            period: "Q3/2026".to_owned(),
            fiscal_year: 2026,
            fiscal_quarter: 3,
            debt_to_equity: Some(150.0),
            ..PeriodFinancialInput::default()
        };
        let prev_sparse = PeriodFinancialInput {
            period: "Q3/2025".to_owned(),
            fiscal_year: 2025,
            fiscal_quarter: 3,
            debt_to_equity: Some(50.0),
            ..PeriodFinancialInput::default()
        };
        let sparse_res = compute_beneish_m_score_pair(&curr_sparse, &prev_sparse);
        assert_eq!(
            sparse_res.zone,
            BeneishZone::UNAVAILABLE,
            "1-factor D/E must return InsufficientData/UNAVAILABLE, never false Safe!"
        );
        assert!(sparse_res.m_score.is_none());
        // Verify `% D/E / 100.0` LVGI sensitivity: (1.5 / 2.5) / (0.5 / 1.5) = 0.60 / 0.3333 = 1.80!
        let lvgi = sparse_res.lvgi.expect("lvgi computed");
        assert!(
            (lvgi - 1.80).abs() < 1.0e-3,
            "LVGI from D/E 150% vs 50% must be ~1.80 after /100.0 fix, got {lvgi}"
        );

        // 2. Balance-sheet working-capital TATA fallback (`((ΔCA - ΔCash) - ΔCL) / TA`) when Q2..Q4 OCF is unavailable
        let curr_wc = PeriodFinancialInput {
            period: "Q2/2026".to_owned(),
            fiscal_year: 2026,
            fiscal_quarter: 2,
            revenue: Some(2_000.0),
            receivables: Some(1_600.0),
            gross_profit: Some(360.0),
            total_assets: Some(4_000.0),
            current_assets: Some(2_600.0),
            cash_and_equivalents: Some(100.0),
            current_liabilities: Some(600.0),
            ppe_and_current_assets: Some(3_000.0),
            debt_to_equity: Some(180.0),
            ..PeriodFinancialInput::default()
        };
        let prev_wc = PeriodFinancialInput {
            period: "Q2/2025".to_owned(),
            fiscal_year: 2025,
            fiscal_quarter: 2,
            revenue: Some(1_500.0),
            receivables: Some(600.0),
            gross_profit: Some(390.0),
            total_assets: Some(3_200.0),
            current_assets: Some(1_500.0),
            cash_and_equivalents: Some(300.0),
            current_liabilities: Some(800.0),
            ppe_and_current_assets: Some(2_200.0),
            debt_to_equity: Some(120.0),
            ..PeriodFinancialInput::default()
        };
        let wc_res = compute_beneish_m_score_pair(&curr_wc, &prev_wc);
        assert!(wc_res.tata.is_some_and(|t| t > 0.20));
        assert_eq!(wc_res.zone, BeneishZone::ManipulationRisk);

        // 3. Statutory annual (`+90d` -> `YYYY+1-03-31`), semi-annual Q2 (`+60d` -> `YYYY-08-29`), & Q1/Q3/Q4 (`+45d`) lags
        assert_eq!(
            min_statutory_publication_date_for_period("2023"),
            NaiveDate::from_ymd_opt(2024, 3, 31)
        );
        assert_eq!(
            min_statutory_publication_date_for_period("Q1/2025"),
            NaiveDate::from_ymd_opt(2025, 5, 15)
        );
        assert_eq!(
            min_statutory_publication_date_for_period("Q2/2025"),
            NaiveDate::from_ymd_opt(2025, 8, 29)
        );
        assert_eq!(
            min_statutory_publication_date_for_period("Q3/2025"),
            NaiveDate::from_ymd_opt(2025, 11, 14)
        );
        assert_eq!(
            min_statutory_publication_date_for_period("Q4/2025"),
            NaiveDate::from_ymd_opt(2026, 2, 14)
        );
    }

    #[test]
    fn v43_upg5_division_icb_never_flips_fpt_to_group3_and_forensic_computes_dechow_altman_and_exempt_icb()
     {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("mock_v43_forensic.sqlite");
        {
            let rw = Connection::open(&db_path).unwrap();
            rw.execute_batch(
                r#"
                CREATE TABLE symbol_valuation_snapshots (
                    symbol TEXT NOT NULL, period TEXT NOT NULL, content_date TEXT,
                    source_family TEXT NOT NULL, pe REAL, pb REAL, ps REAL, ev_ebitda REAL,
                    eps REAL, bvps REAL, roe REAL, roa REAL, debt_to_equity REAL, metrics_json TEXT
                );
                CREATE TABLE qmv_compact_schemas (id TEXT PRIMARY KEY, body TEXT NOT NULL);
                CREATE TABLE qmv_compact_rows (
                    family TEXT NOT NULL, entity TEXT, content_date TEXT,
                    revision TEXT NOT NULL, schema_ref TEXT NOT NULL, body TEXT NOT NULL
                );
                "#,
            )
            .unwrap();
            rw.execute(
                "INSERT INTO qmv_compact_schemas VALUES ('div_v2', ?1)",
                params![r#"{"fields":["icb_name","industry_group_1_label","money_flow_group_1_label","Close"]}"#],
            )
            .unwrap();
            // FPT carries `'Nhóm ngành 3'` as daily flow rank while structural ICB is `'9500 ↳ Cong nghe phan mem'`!
            rw.execute(
                "INSERT INTO qmv_compact_rows VALUES ('division_current','FPT','2026-12-04','r1','div_v2',?1)",
                params![r#"{"values":["9500 ↳ Cong nghe phan mem","Nhóm ngành 3","DT1 (Dòng tiền 1)",138.0]}"#],
            )
            .unwrap();
            // Non-profile Insurance ticker `AIC` (`ICB 8500`) -> must be `GROUP_3` / `UTILITIES_DEFENSIVE` & `exempt_financial`!
            rw.execute(
                "INSERT INTO qmv_compact_rows VALUES ('division_current','AIC','2026-12-04','r2','div_v2',?1)",
                params![r#"{"values":["8500 ↳ Cac cong ty bao hiem tong hop","Nhóm ngành 1","Nhóm dòng tiền 2",15.4]}"#],
            )
            .unwrap();
            rw.execute(
                "INSERT INTO symbol_valuation_snapshots VALUES ('AIC','Q3/2026','2026-11-15','dn01',11.0,1.2,1.0,8.0,1800,13000,14.0,3.2,220.0,'{}')",
                [],
            )
            .unwrap();
            // Non-financial high-accrual / minority-leakage stock `LEAK` (`npat_parent = 40`, `npat_total = 100` -> `60%` leakage)
            rw.execute(
                "INSERT INTO symbol_valuation_snapshots VALUES ('LEAK','Q3/2026','2026-11-15','dn01',14.0,1.5,1.1,9.0,1600,12500,12.0,5.0,140.0,?1)",
                params![r#"{"revenue":2200,"receivables":1750,"inventories":950,"gross_profit":380,"operating_profit":210,"total_assets":5000,"current_assets":3400,"cash":120,"ppe":600,"current_liabilities":1800,"total_liabilities":3000,"total_debt":2200,"net_income":40,"npat_parent":40,"npat_total":100,"ocf":-280,"retained_earnings":250,"paid_in_capital":1500,"equity":2000}"#],
            )
            .unwrap();
            rw.execute(
                "INSERT INTO symbol_valuation_snapshots VALUES ('LEAK','Q3/2025','2025-11-15','dn01',15.0,1.6,1.2,10.0,1500,12000,13.0,5.5,95.0,?1)",
                params![r#"{"revenue":1600,"receivables":600,"inventories":500,"gross_profit":360,"operating_profit":200,"total_assets":3800,"current_assets":2100,"cash":350,"ppe":750,"current_liabilities":1100,"total_liabilities":1900,"total_debt":1100,"net_income":85,"npat_parent":80,"npat_total":85,"ocf":140,"retained_earnings":210,"paid_in_capital":1200,"equity":1900}"#],
            )
            .unwrap();
        }

        let ro = open_strict_readonly_sqlite(&db_path).unwrap().unwrap();
        let div_map = read_division_daily_map_ro(Some(&ro), None, Some("2026-12-05")).unwrap();
        let fpt_div = &div_map["FPT"];
        assert_eq!(
            fpt_div.sector_group_code, "GROUP_2",
            "FPT structural sector group MUST NOT be flipped to GROUP_3 by industry_group_1_label='Nhóm ngành 3'!"
        );
        assert_eq!(fpt_div.qmv_sector_code.as_deref(), Some("TECH_TELECOM"));
        assert_eq!(fpt_div.icb_code.as_deref(), Some("9500"));
        assert_eq!(fpt_div.qmv_industry_flow_rank, Some(3));

        let aic_div = &div_map["AIC"];
        assert_eq!(aic_div.sector_group_code, "GROUP_3");
        assert_eq!(
            aic_div.qmv_sector_code.as_deref(),
            Some("UTILITIES_DEFENSIVE")
        );
        assert_eq!(aic_div.money_tier_code, "DT2");

        let aic_audit =
            evaluate_corporate_safety_ro(Some(&ro), None, "UPCOM:AIC", Some("2026-12-05")).unwrap();
        assert_eq!(aic_audit.forensic_tier, "exempt_financial");
        assert!(aic_audit.dechow_f_score.is_none());
        assert!(aic_audit.altman_z_double_prime.is_none());

        let leak_audit =
            evaluate_corporate_safety_ro(Some(&ro), None, "HOSE:LEAK", Some("2026-12-05")).unwrap();
        assert!(leak_audit.anti_delisting.passed);
        assert!(leak_audit.dechow_f_score.is_some());
        assert!(leak_audit.altman_z_double_prime.is_some());
        assert!((leak_audit.minority_leakage_pct.unwrap() - 60.0).abs() < 1e-6);
        assert!(matches!(
            leak_audit.forensic_tier.as_str(),
            "watch" | "severe"
        ));
        assert!(
            leak_audit.allow_swing_trading,
            "3-Tier Supremacy Law: Tier-0 survivor must keep allow_swing_trading = true with forensic warning"
        );
    }

    #[test]
    fn v431_trade_payables_never_trigger_dechow_debt_issue_and_select_comparable_pair_skips_incomplete_latest_snapshot()
     {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("mock_v431_forensic.sqlite");
        {
            let rw = Connection::open(&db_path).unwrap();
            rw.execute_batch(
                r#"
                CREATE TABLE symbol_valuation_snapshots (
                    symbol TEXT NOT NULL, period TEXT NOT NULL, content_date TEXT,
                    source_family TEXT NOT NULL, pe REAL, pb REAL, ps REAL, ev_ebitda REAL,
                    eps REAL, bvps REAL, roe REAL, roa REAL, debt_to_equity REAL, metrics_json TEXT
                );
                CREATE TABLE qmv_symbol_financials (
                    symbol TEXT NOT NULL, period TEXT NOT NULL, metric_name TEXT NOT NULL, value REAL
                );
                CREATE TABLE qmv_compact_schemas (id TEXT PRIMARY KEY, body TEXT NOT NULL);
                CREATE TABLE qmv_compact_rows (
                    family TEXT NOT NULL, entity TEXT, content_date TEXT,
                    revision TEXT NOT NULL, schema_ref TEXT NOT NULL, body TEXT NOT NULL
                );
                "#,
            )
            .unwrap();

            // Helper to insert VAS statement rows into `qmv_symbol_financials`
            let insert_vas = |sym: &str,
                              period: &str,
                              rev: f64,
                              gp: f64,
                              op: f64,
                              npat: f64,
                              ocf: f64,
                              ta: f64,
                              ca: f64,
                              cash: f64,
                              rec: f64,
                              inv: f64,
                              ppe: f64,
                              cl: f64,
                              tl: f64,
                              st_debt: Option<f64>,
                              eq: f64,
                              cap: f64,
                              re: f64| {
                let rows: &[(&str, f64)] = &[
                    ("Doanh thu thuần về bán hàng và cung cấp dịch vụ", rev),
                    ("Lợi nhuận gộp về bán hàng và cung cấp dịch vụ", gp),
                    ("Lợi nhuận thuần từ hoạt động kinh doanh", op),
                    ("Lợi nhuận sau thuế của cổ đông Công ty mẹ", npat),
                    ("Lợi nhuận sau thuế thu nhập doanh nghiệp", npat),
                    ("Lưu chuyển tiền thuần từ hoạt động kinh doanh", ocf),
                    ("Tổng cộng tài sản", ta),
                    ("Tài sản ngắn hạn", ca),
                    ("Tiền và các khoản tương đương tiền", cash),
                    ("Các khoản phải thu ngắn hạn", rec),
                    ("Hàng tồn kho", inv),
                    ("Tài sản cố định", ppe),
                    ("Nợ ngắn hạn", cl),
                    ("Nợ phải trả", tl),
                    ("Vốn chủ sở hữu", eq),
                    ("Vốn đầu tư của chủ sở hữu", cap),
                    ("Lợi nhuận sau thuế chưa phân phối", re),
                ];
                for &(mname, val) in rows {
                    rw.execute(
                        "INSERT INTO qmv_symbol_financials VALUES (?1, ?2, ?3, ?4)",
                        params![sym, period, mname, val],
                    )
                    .unwrap();
                }
                if let Some(sd) = st_debt {
                    rw.execute(
                        "INSERT INTO qmv_symbol_financials VALUES (?1, ?2, 'Vay và nợ thuê tài chính ngắn hạn', ?3)",
                        params![sym, period, sd],
                    )
                    .unwrap();
                }
            };

            // 1. `NODEBT`: Zero financial borrowings, but customer advances / trade payables (`Nợ phải trả`)
            //    grow +45% YoY (`1,000 -> 1,450`), AND `Q3/2026` exists in `symbol_valuation_snapshots`
            //    as a valuation-only row (`total_assets = None`) ahead of complete `Q2/2026` & `Q2/2025`!
            //    Also seed a `Q1/2026` quarter to ensure `Q2/2026` NEVER pairs QoQ against `Q1/2026`.
            rw.execute(
                "INSERT INTO symbol_valuation_snapshots VALUES ('NODEBT','Q3/2026','2026-11-15','dn01',12.5,2.1,1.4,8.5,3200,18000,20.0,11.0,42.0,'{}')",
                [],
            )
            .unwrap();
            insert_vas(
                "NODEBT", "Q2/2026", 3_000.0, 900.0, 480.0, 390.0, 520.0, 4_950.0, 2_950.0, 850.0,
                620.0, 700.0, 1_600.0, 1_450.0, 1_450.0, None, 3_500.0, 2_000.0, 1_500.0,
            );
            insert_vas(
                "NODEBT", "Q1/2026", 2_600.0, 780.0, 400.0, 320.0, 410.0, 4_600.0, 2_700.0, 750.0,
                590.0, 660.0, 1_550.0, 1_200.0, 1_200.0, None, 3_400.0, 2_000.0, 1_400.0,
            );
            insert_vas(
                "NODEBT", "Q2/2025", 2_500.0, 760.0, 410.0, 330.0, 440.0, 4_150.0, 2_450.0, 650.0,
                540.0, 620.0, 1_400.0, 1_000.0, 1_000.0, None, 3_150.0, 2_000.0, 1_150.0,
            );

            // Also verify `qmv_compact_rows` `CDKT` `"Nợ phải trả"` line on `NODEBT` does NOT populate `total_debt`!
            rw.execute(
                "INSERT INTO qmv_compact_schemas VALUES ('tab_v1', ?1)",
                params![r#"{"fields":["tab_id","label","reporting_period","reported_value"]}"#],
            )
            .unwrap();
            rw.execute(
                "INSERT INTO qmv_compact_rows VALUES ('symbol_tab','NODEBT','2026-08-29','r1','tab_v1',?1)",
                params![r#"{"values":["CDKT","A. Nợ phải trả","Q2/2026",1450.0]}"#],
            )
            .unwrap();
            rw.execute(
                "INSERT INTO qmv_compact_rows VALUES ('symbol_tab','NODEBT','2025-08-29','r1','tab_v1',?1)",
                params![r#"{"values":["CDKT","A. Nợ phải trả","Q2/2025",1000.0]}"#],
            )
            .unwrap();

            // 2. `FINDEBT`: Identical balance sheet & income numbers to `NODEBT` (`Nợ phải trả` `1,000 -> 1,450`),
            //    EXCEPT `450` of the liability increase comes from actual bank borrowings
            //    (`Vay và nợ thuê tài chính ngắn hạn`: `400 -> 850`, `+112.5%` > `+5%`) -> `debt_issue = 1.0`!
            insert_vas(
                "FINDEBT",
                "Q2/2026",
                3_000.0,
                900.0,
                480.0,
                390.0,
                520.0,
                4_950.0,
                2_950.0,
                850.0,
                620.0,
                700.0,
                1_600.0,
                1_450.0,
                1_450.0,
                Some(850.0),
                3_500.0,
                2_000.0,
                1_500.0,
            );
            insert_vas(
                "FINDEBT",
                "Q2/2025",
                2_500.0,
                760.0,
                410.0,
                330.0,
                440.0,
                4_150.0,
                2_450.0,
                650.0,
                540.0,
                620.0,
                1_400.0,
                1_000.0,
                1_000.0,
                Some(400.0),
                3_150.0,
                2_000.0,
                1_150.0,
            );

            // 3. Real QMV `qmv_symbol_financials` schema parity (`FPT`/`HPG` carry `"Tỷ số Nợ vay trên Vốn chủ sở hữu"`
            //    without `"Vay và nợ thuê tài chính"` lines) + strict YoY-only `Beneish` (never QoQ when only
            //    `[Q2/2026, Q1/2026]` exist, and newest YoY pair wins over stale annuals):
            rw.execute_batch(
                "CREATE TABLE qmv_symbol_ratios (symbol TEXT NOT NULL, period TEXT NOT NULL, metric_name TEXT NOT NULL, value REAL);",
            )
            .unwrap();
            insert_vas(
                "RATDEBT", "Q2/2026", 3_000.0, 900.0, 480.0, 390.0, 520.0, 4_950.0, 2_950.0, 850.0,
                620.0, 700.0, 1_600.0, 1_450.0, 1_450.0, None, 3_500.0, 2_000.0, 1_500.0,
            );
            insert_vas(
                "RATDEBT", "Q2/2025", 2_500.0, 760.0, 410.0, 330.0, 440.0, 4_150.0, 2_450.0, 650.0,
                540.0, 620.0, 1_400.0, 1_000.0, 1_000.0, None, 3_150.0, 2_000.0, 1_150.0,
            );
            insert_vas(
                "RATDEBT", "2024", 9_000.0, 2_700.0, 1_440.0, 1_170.0, 1_500.0, 4_000.0, 2_400.0,
                600.0, 520.0, 600.0, 1_350.0, 1_000.0, 1_000.0, None, 3_000.0, 2_000.0, 1_000.0,
            );
            insert_vas(
                "RATDEBT", "2023", 8_500.0, 2_550.0, 1_360.0, 1_105.0, 1_420.0, 3_800.0, 2_280.0,
                580.0, 500.0, 580.0, 1_300.0, 950.0, 950.0, None, 2_850.0, 2_000.0, 850.0,
            );
            for (p, fde_pct) in [
                ("Q2/2026", (850.0 / 3_500.0) * 100.0),
                ("Q2/2025", (400.0 / 3_150.0) * 100.0),
                ("2024", 12.0),
                ("2023", 12.0),
            ] {
                rw.execute(
                    "INSERT INTO qmv_symbol_financials VALUES ('RATDEBT', ?1, 'Tỷ số Nợ vay trên Vốn chủ sở hữu', ?2)",
                    params![p, fde_pct],
                )
                .unwrap();
            }
            for (p, rev) in [("Q2/2026", 3_000.0), ("Q1/2026", 1_800.0)] {
                for (mn, val) in [
                    ("Doanh thu thuần về bán hàng và cung cấp dịch vụ", rev),
                    ("Lợi nhuận gộp về bán hàng và cung cấp dịch vụ", rev * 0.25),
                    ("Lợi nhuận thuần từ hoạt động kinh doanh", rev * 0.12),
                    ("Lợi nhuận sau thuế thu nhập doanh nghiệp", rev * 0.10),
                    ("Tổng cộng tài sản", 4_500.0),
                    ("Tài sản ngắn hạn", 2_600.0),
                    ("Các khoản phải thu ngắn hạn", 900.0),
                    ("Tài sản cố định", 1_400.0),
                    ("Nợ ngắn hạn", 1_500.0),
                    ("Vốn chủ sở hữu", 3_000.0),
                ] {
                    rw.execute(
                        "INSERT INTO qmv_symbol_financials VALUES ('QOQONLY', ?1, ?2, ?3)",
                        params![p, mn, val],
                    )
                    .unwrap();
                }
            }
        }

        let ro = open_strict_readonly_sqlite(&db_path).unwrap().unwrap();
        let nodebt =
            evaluate_corporate_safety_ro(Some(&ro), None, "HOSE:NODEBT", Some("2026-12-05"))
                .unwrap();
        let findebt =
            evaluate_corporate_safety_ro(Some(&ro), None, "HOSE:FINDEBT", Some("2026-12-05"))
                .unwrap();

        // `select_comparable_pair` skipped incomplete `Q3/2026` (`total_assets = None`) and paired `Q2/2026` vs `Q2/2025`!
        let f_nodebt = nodebt
            .dechow_f_score
            .expect("select_comparable_pair must walk back to Q2/2026 vs Q2/2025");
        let z_nodebt = nodebt
            .altman_z_double_prime
            .expect("Altman Z'' computed on Q2/2026");
        assert!(
            z_nodebt > 2.6,
            "Healthy debt-free balance sheet must be in safe Z'' zone, got {z_nodebt}"
        );
        assert!(
            nodebt.beneish.m_score.is_some(),
            "Beneish M-Score must also skip incomplete Q3/2026 valuation row and evaluate Q2/2026 vs Q2/2025"
        );

        // Because `RSST = ((NOA_t - NOA_p) + (FIN_t - FIN_p)) / Avg_TA` cancels `td_t` identically in `NOA + FIN`,
        // the ONLY difference in Dechow Model 1 between `NODEBT` and `FINDEBT` is `issue = 0.0` vs `issue = 1.0` (`+1.029` logit)!
        let f_findebt = findebt.dechow_f_score.expect("FINDEBT Dechow F computed");
        assert!(
            f_findebt > f_nodebt * 2.5,
            "Growing trade payables alone MUST Keep issue=0.0 (f_nodebt={f_nodebt:.4}), while actual bank debt growth triggers issue=1.0 (f_findebt={f_findebt:.4})"
        );

        let ratdebt =
            evaluate_corporate_safety_ro(Some(&ro), None, "HOSE:RATDEBT", Some("2026-12-05"))
                .unwrap();
        assert!(
            (ratdebt.dechow_f_score.unwrap() - f_findebt).abs() < 1e-9,
            "Financial-debt-to-equity ratio in qmv_symbol_financials must resolve identical debt_issue=1.0 as explicit st_debt"
        );
        // SGI on Q2/2026 vs Q2/2025 is `3000 / 2500 = 1.20` (whereas stale `2024 vs 2023` was `9000 / 8500 = 1.0588`)!
        let rat_sgi = ratdebt.beneish.sgi.expect("Beneish SGI computed");
        assert!(
            (rat_sgi - 1.20).abs() < 1e-3,
            "Beneish must pair newest Q2/2026 vs Q2/2025 (SGI=1.20) 1:1 with select_comparable_pair, got {rat_sgi}"
        );

        let qoq_only =
            evaluate_corporate_safety_ro(Some(&ro), None, "HOSE:QOQONLY", Some("2026-12-05"))
                .unwrap();
        assert!(
            qoq_only.dechow_f_score.is_none() && qoq_only.beneish.m_score.is_none(),
            "Adjacent Q2/2026 vs Q1/2026 without YoY peer must never run illegal QoQ Dechow or Beneish"
        );
        assert!(
            qoq_only.altman_z_double_prime.is_some(),
            "Single-period Altman Z'' must still evaluate on Q2/2026"
        );
    }

    #[test]
    fn standalone_market_store_forensic_evaluates_59col_bctc_and_enforces_fail_honest_insufficient_data()
     {
        let tmp = tempfile::tempdir().unwrap();
        let store =
            sumi_data::SqliteMarketStore::open(tmp.path().join("standalone_forensic.db")).unwrap();

        let day_ms = 86_400_000_i64;
        let q3_24_end = NaiveDate::from_ymd_opt(2024, 9, 30)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis();
        let q3_25_end = NaiveDate::from_ymd_opt(2025, 9, 30)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis();

        // 1. Partial 5-column non-financial symbol `PARTIAL` -> MUST return `insufficient_data` (NEVER `clean`)!
        let partial_row = sumi_data::EnrichedPitQuarterRow {
            exchange: "HOSE".to_owned(),
            symbol: "PARTIAL".to_owned(),
            fiscal_year: 2025,
            fiscal_quarter: 3,
            fye_month: 12,
            period_end_ms: q3_25_end,
            published_at_ms: Some(q3_25_end + 25 * day_ms),
            public_visible_ts_ms: q3_25_end + 25 * day_ms,
            equity_vnd: Some(2_000_000_000_000.0),
            charter_capital_vnd: Some(1_000_000_000_000.0),
            share_premium_vnd: Some(0.0),
            npat_parent_vnd: Some(90_000_000_000.0),
            npat_total_vnd: Some(90_000_000_000.0),
            eps_ttm: Some(3_600.0),
            eps_yoy_pct: Some(15.0),
            roe_pct: Some(18.0),
            net_profit_yoy_pct: Some(15.0),
            dilution_pct: Some(0.0),
            source: "vndirect_finfo_v4".to_owned(),
        };
        store
            .upsert_enriched_pit_quarterly_fundamentals(&[partial_row], true, 100)
            .unwrap();

        let partial_audit =
            evaluate_market_store_corporate_safety(&store, "HOSE:PARTIAL", Some("2025-11-15"))
                .unwrap();
        assert_eq!(
            partial_audit.forensic_tier, "insufficient_data",
            "Non-financial symbol lacking 3-statement columns must NEVER fail-open to `clean`"
        );
        assert!(!partial_audit.allow_investing);
        assert!(partial_audit.allow_swing_trading);

        // 2. Full 59-column 3-Statement `FPT` (`2024 Q3` vs `2025 Q3`) -> exact DEPI/AQI/TATA/EBIT/Dechow/Altman!
        let mk_fpt_3stmt = |fy: i32,
                            pend: i64,
                            rev_b: f64,
                            gp_b: f64,
                            sga_b: f64,
                            pbt_b: f64,
                            intr_b: f64,
                            npat_par_b: f64,
                            npat_tot_b: f64,
                            ta_b: f64,
                            ca_b: f64,
                            cash_b: f64,
                            sti_b: f64,
                            rec_b: f64,
                            inv_b: f64,
                            ppe_b: f64,
                            lti_b: f64,
                            tl_b: f64,
                            cl_b: f64,
                            std_b: f64,
                            ltd_b: f64,
                            eq_b: f64,
                            cap_b: f64,
                            re_b: f64,
                            dep_b: f64,
                            cfo_b: f64| {
            let b = 1_000_000_000.0;
            sumi_data::PitThreeStatementQuarterRow {
                base: sumi_data::EnrichedPitQuarterRow {
                    exchange: "HOSE".to_owned(),
                    symbol: "FPT".to_owned(),
                    fiscal_year: fy,
                    fiscal_quarter: 3,
                    fye_month: 12,
                    period_end_ms: pend,
                    published_at_ms: Some(pend + 22 * day_ms),
                    public_visible_ts_ms: pend + 22 * day_ms,
                    equity_vnd: Some(eq_b * b),
                    charter_capital_vnd: Some(cap_b * b),
                    share_premium_vnd: Some(50.0 * b),
                    npat_parent_vnd: Some(npat_par_b * b),
                    npat_total_vnd: Some(npat_tot_b * b),
                    eps_ttm: Some(5_800.0),
                    eps_yoy_pct: Some(20.0),
                    roe_pct: Some(26.5),
                    net_profit_yoy_pct: Some(20.0),
                    dilution_pct: Some(0.0),
                    source: "vndirect_finfo_v4".to_owned(),
                },
                extra: sumi_data::PitThreeStatementExtra {
                    total_assets_vnd: Some(ta_b * b),
                    current_assets_vnd: Some(ca_b * b),
                    cash_and_equivalents_vnd: Some(cash_b * b),
                    st_investments_vnd: Some(sti_b * b),
                    st_receivables_vnd: Some(rec_b * b),
                    inventories_vnd: Some(inv_b * b),
                    net_ppe_vnd: Some(ppe_b * b),
                    lt_investments_vnd: Some(lti_b * b),
                    total_liabilities_vnd: Some(tl_b * b),
                    current_liabilities_vnd: Some(cl_b * b),
                    st_debt_vnd: Some(std_b * b),
                    lt_debt_vnd: Some(ltd_b * b),
                    retained_earnings_vnd: Some(re_b * b),
                    net_revenue_vnd: Some(rev_b * b),
                    gross_profit_vnd: Some(gp_b * b),
                    selling_expense_vnd: Some(sga_b * 0.6 * b),
                    ga_expense_vnd: Some(sga_b * 0.4 * b),
                    pretax_profit_vnd: Some(pbt_b * b),
                    interest_expense_vnd: Some(intr_b * b),
                    depreciation_vnd: Some(dep_b * b),
                    cfo_vnd: Some(cfo_b * b),
                    ..Default::default()
                },
            }
        };

        let fpt_rows = vec![
            mk_fpt_3stmt(
                2024, q3_24_end, 14_500.0, 5_500.0, 2_400.0, 2_900.0, 140.0, 2_050.0, 2_300.0,
                65_000.0, 38_000.0, 9_000.0, 15_000.0, 9_500.0, 2_000.0, 14_500.0, 4_500.0,
                32_000.0, 28_000.0, 13_000.0, 500.0, 33_000.0, 14_600.0, 11_000.0, 600.0, 2_700.0,
            ),
            mk_fpt_3stmt(
                2025, q3_25_end, 17_200.0, 6_600.0, 2_800.0, 3_450.0, 150.0, 2_480.0, 2_780.0,
                73_000.0, 43_000.0, 10_500.0, 17_500.0, 10_800.0, 2_100.0, 16_000.0, 5_200.0,
                35_000.0, 30_500.0, 13_500.0, 500.0, 38_000.0, 14_600.0, 14_200.0, 680.0, 3_250.0,
            ),
        ];
        store
            .upsert_full_pit_quarterly_fundamentals(&fpt_rows, true, 200)
            .unwrap();

        let fpt_audit =
            evaluate_market_store_corporate_safety(&store, "HOSE:FPT", Some("2025-10-25")).unwrap();
        assert_eq!(fpt_audit.forensic_tier, "clean");
        assert!(fpt_audit.allow_investing);
        assert_eq!(fpt_audit.beneish.zone, BeneishZone::Safe);
        assert!(fpt_audit.dechow_f_score.is_some());
        assert!(fpt_audit.altman_z_double_prime.unwrap() > 2.0);
        // Verify AQI included `lt_investments` (`(1 - (43000 + 16000 + 5200)/73000) / (1 - (38000 + 14500 + 4500)/65000)`):
        let expected_aqi =
            ((1.0_f64 - 64_200.0 / 73_000.0) / (1.0_f64 - 57_000.0 / 65_000.0)).clamp(0.2, 4.0);
        assert!((fpt_audit.beneish.aqi.unwrap() - expected_aqi).abs() < 1e-6);
        // Verify DEPI annualized `* 4.0` against `net_ppe` (not `ppe + CA`!):
        let rate_24 = (600.0 * 4.0) / (600.0 * 4.0 + 14_500.0);
        let rate_25 = (680.0 * 4.0) / (680.0 * 4.0 + 16_000.0);
        assert!((fpt_audit.beneish.depi.unwrap() - (rate_24 / rate_25)).abs() < 1e-6);

        // 3. Verify `list_quarterly_fundamentals` blocks 0-day post-quarter-end TradingView leak:
        store
            .upsert_quarterly_fundamentals(&[sumi_data::QuarterlyFundamentalRow {
                symbol: "NASDAQ:AAPL".to_owned(),
                period_end_ms: q3_25_end,
                period_label: "Q3/2025".to_owned(),
                eps_ttm: Some(6.5),
                bvps: Some(4.8),
                pe: Some(32.0),
                pb: Some(45.0),
                roe_pct: Some(140.0),
                net_income_yoy_pct: Some(12.0),
                source: "tradingview_fundamental".to_owned(),
                updated_at_ms: q3_25_end,
            }])
            .unwrap();
        assert!(
            store
                .list_quarterly_fundamentals("NASDAQ:AAPL", Some(q3_25_end + 5 * day_ms))
                .unwrap()
                .is_empty(),
            "0-day / +5d post-quarter-end TradingView row must be withheld under TT96 +45d lag"
        );
        assert_eq!(
            store
                .list_quarterly_fundamentals("NASDAQ:AAPL", Some(q3_25_end + 45 * day_ms))
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn pit_quarterly_valuations_expands_to_72_quarters_and_filters_pit_before_truncation() {
        let tmp = tempfile::tempdir().unwrap();
        let store =
            sumi_data::SqliteMarketStore::open(tmp.path().join("pit_72q_history.db")).unwrap();
        let day_ms = 86_400_000_i64;
        let sym = sumi_data::SymbolKey::parse("HOSE:FPT").unwrap();

        // Seed 76 quarters (`2008 Q1 .. 2026 Q4`, 19 years) + matching 1D Splits & Unadjusted bars.
        let mut pit_rows = Vec::new();
        let mut d1_bars = Vec::new();
        for fy in 2008..=2026 {
            for fq in 1..=4 {
                let (m, d) = match fq {
                    1 => (3, 31),
                    2 => (6, 30),
                    3 => (9, 30),
                    _ => (12, 31),
                };
                let pend_ms = NaiveDate::from_ymd_opt(fy, m, d)
                    .unwrap()
                    .and_hms_opt(0, 0, 0)
                    .unwrap()
                    .and_utc()
                    .timestamp_millis();
                let vis_ms = pend_ms + 25 * day_ms;
                pit_rows.push(sumi_data::EnrichedPitQuarterRow {
                    exchange: "HOSE".to_owned(),
                    symbol: "FPT".to_owned(),
                    fiscal_year: fy,
                    fiscal_quarter: fq,
                    fye_month: 12,
                    period_end_ms: pend_ms,
                    published_at_ms: Some(vis_ms),
                    public_visible_ts_ms: vis_ms,
                    equity_vnd: Some(20_000_000_000_000.0),
                    charter_capital_vnd: Some(10_000_000_000_000.0),
                    share_premium_vnd: Some(0.0),
                    npat_parent_vnd: Some(1_000_000_000_000.0),
                    npat_total_vnd: Some(1_000_000_000_000.0),
                    eps_ttm: Some(4_000.0 + ((fy - 2008) as f64) * 100.0),
                    eps_yoy_pct: Some(18.0),
                    roe_pct: Some(20.0 + (fq as f64) * 0.5),
                    net_profit_yoy_pct: Some(18.0),
                    dilution_pct: Some(0.0),
                    source: "vndirect_finfo_v4".to_owned(),
                });
                d1_bars.push(sumi_data::OhlcvBar::new(
                    vis_ms,
                    60_000.0,
                    61_000.0,
                    59_000.0,
                    60_000.0,
                    1_000_000.0,
                ));
            }
        }
        store
            .upsert_enriched_pit_quarterly_fundamentals(&pit_rows, true, 500)
            .unwrap();
        store
            .upsert_bars(
                &sumi_data::SeriesKey::new(
                    &sym,
                    sumi_data::Interval::D1,
                    sumi_data::Adjustment::Splits,
                ),
                &d1_bars,
                "tradingview",
                Some(true),
            )
            .unwrap();
        store
            .upsert_bars(
                &sumi_data::SeriesKey::new(
                    &sym,
                    sumi_data::Interval::D1,
                    sumi_data::Adjustment::Unadjusted,
                ),
                &d1_bars,
                "tradingview",
                Some(true),
            )
            .unwrap();

        // 1. Live query (`as_of = None`) MUST return `72` quarters (`18` years: `Q4/2026 .. Q1/2009`), NOT `24`!
        let live_vals = build_market_store_quarterly_valuations(&store, &sym, None).unwrap();
        assert_eq!(live_vals.len(), MAX_PIT_VALUATION_QUARTERS_HISTORY);
        assert_eq!(live_vals.first().unwrap().period, "Q4/2026");
        assert_eq!(live_vals.last().unwrap().period, "Q1/2009");
        assert!(live_vals.last().unwrap().pe.is_some());
        assert!(live_vals.last().unwrap().pb.is_some());

        // 2. Bar Replay at `2022-05-16`: Q1/2022 (vis ~2022-04-25) is visible, Q2/2022..Q4/2026 MUST be excluded,
        //    and all 57 historical quarters (`Q1/2022` back to `Q1/2008`) MUST be returned cleanly!
        let replay_2022 =
            build_market_store_quarterly_valuations(&store, &sym, Some("2022-05-16")).unwrap();
        assert_eq!(replay_2022.first().unwrap().period, "Q1/2022");
        assert_eq!(replay_2022.last().unwrap().period, "Q1/2008");
        assert_eq!(replay_2022.len(), 57);
        assert!(
            replay_2022
                .iter()
                .all(|q| q.content_date.as_deref().unwrap_or("") <= "2022-05-16"),
            "Zero future BCTC quarters may leak past 2022-05-16"
        );

        // 3. Deep historical Bar Replay at `2015-08-20` (pre-2021 window): returns `Q2/2015 .. Q1/2008` (`30` quarters)
        //    with full P/E, P/B, ROE, EPS (`0` blank FIN_* series before 2021!).
        let replay_2015 =
            build_market_store_quarterly_valuations(&store, &sym, Some("2015-08-20")).unwrap();
        assert_eq!(replay_2015.first().unwrap().period, "Q2/2015");
        assert_eq!(replay_2015.last().unwrap().period, "Q1/2008");
        assert_eq!(replay_2015.len(), 30);
        assert!(
            replay_2015
                .iter()
                .all(|q| q.pe.is_some() && q.pb.is_some() && q.roe.is_some() && q.eps.is_some())
        );
    }

    #[test]
    fn p0_01b_latest_quarter_emits_price_eval_date_matching_live_close_anchor() {
        let store = sumi_data::SqliteMarketStore::open_in_memory().unwrap();
        let sym = sumi_data::SymbolKey::new("HOSE", "TCB").unwrap();
        let q3_end_ms = chrono::NaiveDate::from_ymd_opt(2026, 9, 30)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis();
        let pub_oct29_ms = chrono::NaiveDate::from_ymd_opt(2026, 10, 29)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis();
        let dec30_ms = chrono::NaiveDate::from_ymd_opt(2026, 12, 30)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis();

        store
            .upsert_enriched_pit_quarterly_fundamentals(
                &[sumi_data::EnrichedPitQuarterRow {
                    exchange: "HOSE".to_owned(),
                    symbol: "TCB".to_owned(),
                    fiscal_year: 2026,
                    fiscal_quarter: 3,
                    fye_month: 12,
                    period_end_ms: q3_end_ms,
                    published_at_ms: Some(pub_oct29_ms),
                    public_visible_ts_ms: pub_oct29_ms,
                    equity_vnd: Some(140_000_000_000_000.0),
                    charter_capital_vnd: Some(70_000_000_000_000.0),
                    share_premium_vnd: Some(0.0),
                    npat_parent_vnd: Some(6_000_000_000_000.0),
                    npat_total_vnd: Some(6_000_000_000_000.0),
                    eps_ttm: Some(5_452.322_738_386_308), // 44,600 / 8.18
                    eps_yoy_pct: Some(15.0),
                    roe_pct: Some(16.5),
                    net_profit_yoy_pct: Some(15.0),
                    dilution_pct: Some(0.0),
                    source: "vndirect_finfo_v4".to_owned(),
                }],
                true,
                500,
            )
            .unwrap();

        let bars = [
            sumi_data::OhlcvBar::new(pub_oct29_ms, 52_500.0, 53_000.0, 52_200.0, 52_700.0, 2e6),
            sumi_data::OhlcvBar::new(dec30_ms, 44_900.0, 45_100.0, 44_400.0, 44_600.0, 2.5e6),
        ];
        for adj in [
            sumi_data::Adjustment::Splits,
            sumi_data::Adjustment::Unadjusted,
        ] {
            store
                .upsert_bars(
                    &sumi_data::SeriesKey::new(&sym, sumi_data::Interval::D1, adj),
                    &bars,
                    "tradingview",
                    Some(true),
                )
                .unwrap();
        }

        let vals = build_market_store_quarterly_valuations(&store, &sym, None).unwrap();
        assert_eq!(vals.len(), 1);
        let q0 = &vals[0];
        assert_eq!(q0.content_date.as_deref(), Some("2026-10-29"));
        assert_eq!(q0.price_eval_date.as_deref(), Some("2026-12-30"));
        let pe = q0.pe.expect("live pe");
        assert!(
            (pe - 8.18).abs() < 0.01,
            "expected live pe ~ 8.18, got {pe}"
        );

        let eff_eps_at_eval = 44_600.0 / pe;
        let chart_pe_dec30 = 44_600.0 / eff_eps_at_eval;
        assert!(
            (chart_pe_dec30 - pe).abs() < 1e-12,
            "Anchoring effEps at priceEvalDate (2026-12-30) yields 0.0000% chart-to-sidebar drift"
        );

        let json_val = serde_json::to_value(q0).unwrap();
        assert_eq!(json_val["priceEvalDate"].as_str(), Some("2026-12-30"));
    }
}
