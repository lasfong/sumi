//! Read-only Corporate Safety Gate (`"Không được chết"` 5 Criteria + `Beneish M-Score`),
//! Full `qmv_division_daily` (`> 1,000` symbols) Decoder, and `QMV Blackbox Proxy Calibration`
//! (`Milestone M1`).
//!
//! Strictly enforces `SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON` + `PRAGMA trusted_schema = OFF`
//! on every Yumeko SQLite handle (`yumeko-app.sqlite` and optional `qmv-shared.sqlite`).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

use chrono::{Datelike, Duration, NaiveDate};
use rusqlite::{Connection, OpenFlags, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sumi_core::model::Candle;
use sumi_core::scanner::qmv_universe::{QmvMoneyTier, QmvSectorGroup, lookup_qmv_profile};
use sumi_data::{Interval, OhlcvBar};

use crate::contract::{
    BridgeResult, QuantityUnit, is_index_or_futures_symbol, normalize_price_to_sumi_vnd,
    strip_exchange_prefix,
};
use crate::reader::QmvStockBbPointDto;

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

/// Combined Point-in-Time Corporate Safety & Accounting Integrity Gate (`DN01`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CorporateSafetyAuditDto {
    pub symbol: String,
    pub as_of: Option<String>,
    pub data_available: bool,
    pub periods_evaluated: usize,
    pub anti_delisting: AntiDelistingGateDto,
    pub beneish: BeneishMScoreDto,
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
    /// `"GROUP_1"` (`NN1`), `"GROUP_2"` (`NN2`), or `"GROUP_3"` (`NN3`).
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

/// Opens any SQLite database file strictly read-only (`SQLITE_OPEN_READ_ONLY | SQLITE_OPEN_NO_MUTEX`
/// + `PRAGMA query_only = ON` + `PRAGMA trusted_schema = OFF`).
pub fn open_strict_readonly_sqlite(path: &Path) -> BridgeResult<Option<Connection>> {
    if !path.is_file() {
        return Ok(None);
    }
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.pragma_update(None, "query_only", "ON")?;
    let _ = conn.pragma_update(None, "trusted_schema", "OFF");
    let _ = conn.pragma_update(None, "busy_timeout", 3_000_i64);
    Ok(Some(conn))
}

/// Single-period normalized financial inputs used to compute the 8-factor Beneish `M-Score`.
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
    pub gross_profit: Option<f64>,
    pub total_assets: Option<f64>,
    pub current_assets: Option<f64>,
    pub cash_and_equivalents: Option<f64>,
    pub current_liabilities: Option<f64>,
    pub ppe_and_current_assets: Option<f64>,
    pub depreciation: Option<f64>,
    pub sga_expense: Option<f64>,
    pub total_debt: Option<f64>,
    pub net_income: Option<f64>,
    pub operating_cash_flow: Option<f64>,
    pub cfo_to_operating_profit_x: Option<f64>,
    pub retained_earnings: Option<f64>,
    pub paid_in_capital: Option<f64>,
    pub book_equity: Option<f64>,
    pub audit_or_restriction_flag: bool,
}

/// Computes the 8-factor Beneish `M-Score` (`t` = current period, `prev` = prior comparable period).
#[must_use]
pub fn compute_beneish_m_score_pair(
    curr: &PeriodFinancialInput,
    prev: &PeriodFinancialInput,
) -> BeneishMScoreDto {
    let eps = 1.0e-9;
    let mut red_flags = Vec::new();
    let mut observed_factors = 0_usize;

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
            let gm_t = gp_t / rev_t;
            let gm_p = gp_p / rev_p;
            Some((gm_p / gm_t.max(0.02)).clamp(0.2, 4.0))
        }
        _ => None,
    };

    // 3. AQI = [1 - (CA_t + PPE_t)/TA_t] / [1 - (CA_{t-1} + PPE_{t-1})/TA_{t-1}]
    let aqi = match (
        curr.ppe_and_current_assets,
        curr.total_assets,
        prev.ppe_and_current_assets,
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

    // 5. DEPI = DepRate_{t-1} / DepRate_t
    let depi = match (
        curr.depreciation,
        curr.ppe_and_current_assets,
        prev.depreciation,
        prev.ppe_and_current_assets,
    ) {
        (Some(d_t), Some(p_t), Some(d_p), Some(p_p))
            if d_t > 0.0 && p_t > eps && d_p > 0.0 && p_p > eps =>
        {
            observed_factors += 1;
            let rate_t = d_t / (d_t + p_t);
            let rate_p = d_p / (d_p + p_p);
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
            Some(((sga_t / rev_t) / (sga_p / rev_p)).clamp(0.3, 3.5))
        }
        _ => None,
    };

    // 7. LVGI = Leverage_t / Leverage_{t-1}
    // QMV stores `debt_to_equity` in percentage points (`150.0` = `150%` = `1.50x`);
    // divide `de_pct / 100.0` before computing `lev = (de / 100) / (1 + de / 100)`.
    let lvgi = match (
        curr.total_debt,
        curr.total_assets,
        prev.total_debt,
        prev.total_assets,
    ) {
        (Some(d_t), Some(ta_t), Some(d_p), Some(ta_p)) if ta_t > eps && ta_p > eps && d_p > eps => {
            observed_factors += 1;
            Some(((d_t / ta_t) / (d_p / ta_p)).clamp(0.3, 3.5))
        }
        _ => match (curr.debt_to_equity, prev.debt_to_equity) {
            (Some(de_t), Some(de_p)) if de_t >= 0.0 && de_p > eps => {
                observed_factors += 1;
                let de_r_t = de_t / 100.0;
                let de_r_p = de_p / 100.0;
                let lev_t = de_r_t / (1.0 + de_r_t);
                let lev_p = de_r_p / (1.0 + de_r_p);
                Some((lev_t / lev_p.max(1.0e-4)).clamp(0.3, 3.5))
            }
            _ => None,
        },
    };

    // 8. TATA = (NetIncome_t - OperatingCashFlow_t) / TotalAssets_t,
    // with Beneish (1999) non-cash working capital accrual fallback `((ΔCA - ΔCash) - ΔCL - Dep_t) / TA_t`
    // when single-quarter cashflow statements are unavailable (`9/9 == 0.0` in Q2..Q4).
    let tata = match (curr.net_income, curr.operating_cash_flow, curr.total_assets) {
        (Some(ni), Some(ocf), Some(ta)) if ta.abs() > eps => {
            observed_factors += 1;
            let v = ((ni - ocf) / ta).clamp(-0.5, 0.5);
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
                let d_cl = cl_t - cl_p;
                let dep = curr.depreciation.unwrap_or(0.0);
                let v = (((d_ca - d_cash) - d_cl - dep) / ta).clamp(-0.5, 0.5);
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

fn evaluate_inputs_to_audit(
    symbol: &str,
    as_of: Option<&str>,
    periods_desc: &[PeriodFinancialInput],
) -> CorporateSafetyAuditDto {
    if periods_desc.is_empty() {
        return CorporateSafetyAuditDto {
            symbol: symbol.to_owned(),
            as_of: as_of.map(ToOwned::to_owned),
            data_available: false,
            periods_evaluated: 0,
            anti_delisting: AntiDelistingGateDto::default(),
            beneish: BeneishMScoreDto::default(),
            allow_investing: true,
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

    // Beneish M-Score: compare latest annual vs prior annual, or latest quarter vs YoY same quarter (or prior quarter)
    let beneish = if annual_rows.len() >= 2 {
        compute_beneish_m_score_pair(annual_rows[0], annual_rows[1])
    } else if quarter_rows.len() >= 5 {
        let cur = quarter_rows[0];
        let yoy = quarter_rows
            .iter()
            .skip(1)
            .find(|p| {
                p.fiscal_quarter == cur.fiscal_quarter && p.fiscal_year + 1 == cur.fiscal_year
            })
            .copied()
            .unwrap_or(quarter_rows[1]);
        compute_beneish_m_score_pair(cur, yoy)
    } else if periods_desc.len() >= 2 {
        compute_beneish_m_score_pair(&periods_desc[0], &periods_desc[1])
    } else {
        BeneishMScoreDto::default()
    };

    let manip_risk = beneish.zone == BeneishZone::ManipulationRisk;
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
        // QMV DN01 doctrine: ManipulationRisk (> -1.78) is strictly rejected for Investing,
        // while short-term T+ Swing is allowed ONLY if "Không được chết" passes!
        allow_investing: passed_anti_delisting && !manip_risk,
        allow_swing_trading: passed_anti_delisting,
        allow_penny_speculation: passed_anti_delisting,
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
    inp.ppe_and_current_assets = inp.ppe_and_current_assets.or_else(|| {
        let ca = pick_json_num(&obj, &["current_assets", "CurrentAssets", "TaiSanNganHan"]);
        let ppe = pick_json_num(
            &obj,
            &["ppe", "fixed_assets", "FixedAssets", "TaiSanCoDinh"],
        );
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

/// Computes the minimum statutory public disclosure date on the Vietnam stock market (`Circular 96/2020/TT-BTC`)
/// for a given fiscal `period` (`Quarter end + 45 days`, `Annual audited YYYY+1-03-31` `+90 days`), preventing future
/// financial statement lookahead even when `symbol_valuation_snapshots.content_date` is `NULL` (`BUG-V32-007`).
#[must_use]
pub fn min_statutory_publication_date_for_period(period: &str) -> Option<NaiveDate> {
    let (fy, fq) = parse_period_yq(period);
    if !(1990..=2100).contains(&fy) {
        return None;
    }
    match fq {
        1 => NaiveDate::from_ymd_opt(fy, 3, 31).map(|d| d + Duration::days(45)),
        2 => NaiveDate::from_ymd_opt(fy, 6, 30).map(|d| d + Duration::days(45)),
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
    if dst.receivables.is_none() {
        dst.receivables = src.receivables;
    }
    if dst.gross_profit.is_none() {
        dst.gross_profit = src.gross_profit;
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
    if dst.current_liabilities.is_none() {
        dst.current_liabilities = src.current_liabilities;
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
    if dst.net_income.is_none() {
        dst.net_income = src.net_income;
    }
    if dst.operating_cash_flow.is_none() {
        dst.operating_cash_flow = src.operating_cash_flow;
    }
    if dst.cfo_to_operating_profit_x.is_none() {
        dst.cfo_to_operating_profit_x = src.cfo_to_operating_profit_x;
    }
    if dst.retained_earnings.is_none() {
        dst.retained_earnings = src.retained_earnings;
    }
    if dst.paid_in_capital.is_none() {
        dst.paid_in_capital = src.paid_in_capital;
    }
    if dst.book_equity.is_none() {
        dst.book_equity = src.book_equity;
    }
    dst.audit_or_restriction_flag |= src.audit_or_restriction_flag;
}

fn load_symbol_financial_inputs_ro(
    primary_conn: Option<&Connection>,
    shared_conn: Option<&Connection>,
    symbol: &str,
    as_of: Option<&str>,
) -> BridgeResult<Vec<PeriodFinancialInput>> {
    let sym = strip_exchange_prefix(symbol).to_ascii_uppercase();
    let as_of_date = as_of
        .map(str::trim)
        .filter(|s| s.len() == 10)
        .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok());
    let as_of_clean = as_of.map(str::trim).filter(|_| as_of_date.is_some());

    let mut by_period: BTreeMap<(i32, i32, String), PeriodFinancialInput> = BTreeMap::new();

    for conn in [shared_conn, primary_conn].into_iter().flatten() {
        // 1. Load from `symbol_valuation_snapshots` (with `roea` fallback when `roe == 0.0` and `+90d` annual PIT)
        if table_exists_ro(conn, "symbol_valuation_snapshots")? {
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
            let sql = if as_of_clean.is_some() {
                format!(
                    "SELECT period, eps, bvps, {roe_expr}, roa, debt_to_equity, {metrics_expr}, content_date
                     FROM symbol_valuation_snapshots
                     WHERE UPPER(symbol) = ?1 AND (content_date IS NULL OR TRIM(content_date) = '' OR substr(TRIM(content_date), 1, 10) <= ?2)
                     ORDER BY period DESC LIMIT 120"
                )
            } else {
                format!(
                    "SELECT period, eps, bvps, {roe_expr}, roa, debt_to_equity, {metrics_expr}, content_date
                     FROM symbol_valuation_snapshots
                     WHERE UPPER(symbol) = ?1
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
            let collected: Vec<(PeriodFinancialInput, Option<String>)> =
                if let Some(cut) = as_of_clean {
                    stmt.query_map(params![&sym, cut], map_fn)?
                        .flatten()
                        .collect()
                } else {
                    stmt.query_map(params![&sym], map_fn)?.flatten().collect()
                };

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
                        None if row.fiscal_year > cut_dt.year() || row.fiscal_year == 0 => continue,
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
                    receivables: m.get("Các khoản phải thu ngắn hạn").copied(),
                    gross_profit: m
                        .get("Lợi nhuận gộp về bán hàng và cung cấp dịch vụ")
                        .copied()
                        .or_else(|| m.get("Lợi nhuận gộp của hoạt động kinh doanh").copied()),
                    total_assets: m.get("Tổng cộng tài sản").copied(),
                    current_assets: ca,
                    cash_and_equivalents: cash,
                    current_liabilities: m.get("Nợ ngắn hạn").copied(),
                    ppe_and_current_assets: match (ca, ppe) {
                        (Some(a), Some(b)) => Some(a + b),
                        _ => None,
                    },
                    depreciation: None,
                    sga_expense: sga,
                    total_debt: m.get("Nợ phải trả").copied(),
                    net_income: m
                        .get("Lợi nhuận sau thuế của cổ đông Công ty mẹ")
                        .copied()
                        .or_else(|| {
                            m.get("Lợi nhuận sau thuế của cổ đông của Ngân hàng mẹ")
                                .copied()
                        })
                        .or_else(|| m.get("Lợi nhuận sau thuế thu nhập doanh nghiệp").copied())
                        .or_else(|| m.get("Lợi nhuận sau thuế").copied()),
                    operating_cash_flow: None,
                    cfo_to_operating_profit_x: None,
                    retained_earnings: m.get("Lợi nhuận sau thuế chưa phân phối").copied(),
                    paid_in_capital: m.get("Vốn đầu tư của chủ sở hữu").copied(),
                    book_equity: m.get("Vốn chủ sở hữu").copied(),
                    audit_or_restriction_flag: false,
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
                if entry.cfo_to_operating_profit_x.is_none() {
                    entry.cfo_to_operating_profit_x = cfo_to_op_x;
                }
                if entry.operating_cash_flow.is_none()
                    && let (Some(pct), Some(ta)) = (ocf_over_ta_pct, entry.total_assets)
                {
                    entry.operating_cash_flow = Some((pct / 100.0) * ta);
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

/// Evaluates Point-in-Time `"Không được chết"` + `Beneish M-Score` for one symbol across read-only connections.
pub fn evaluate_corporate_safety_ro(
    primary_conn: Option<&Connection>,
    shared_conn: Option<&Connection>,
    ticker_or_symbol: &str,
    as_of: Option<&str>,
) -> BridgeResult<CorporateSafetyAuditDto> {
    let sym = strip_exchange_prefix(ticker_or_symbol);
    let inputs = load_symbol_financial_inputs_ro(primary_conn, shared_conn, &sym, as_of)?;
    Ok(evaluate_inputs_to_audit(&sym, as_of, &inputs))
}

/// Bulk-evaluates Corporate Safety Gates across all symbols present in `symbol_valuation_snapshots`,
/// `qmv_symbol_ratios`, and `qmv_symbol_financials` (recovering the 25 historical BCTC symbols in `qmv-shared.sqlite`).
pub fn read_corporate_safety_map_ro(
    primary_conn: Option<&Connection>,
    shared_conn: Option<&Connection>,
    as_of: Option<&str>,
) -> BridgeResult<HashMap<String, CorporateSafetyAuditDto>> {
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
    }
    let mut out = HashMap::with_capacity(symbols.len());
    for sym in symbols {
        let audit = evaluate_corporate_safety_ro(primary_conn, shared_conn, &sym, as_of)?;
        out.insert(sym, audit);
    }
    Ok(out)
}

/// Normalizes a raw Vietnamese/English QMV division group label into `"GROUP_1" | "GROUP_2" | "GROUP_3"`.
/// Prefers curated canonical `qmv_universe::lookup_qmv_profile` sector-group mapping when known.
fn normalize_division_sector_group(raw: &str, symbol: &str) -> String {
    if let Some(prof) = lookup_qmv_profile(symbol) {
        return match prof.sector_group {
            QmvSectorGroup::Group1FinancialLeverage => "GROUP_1".to_owned(),
            QmvSectorGroup::Group3Defensive => "GROUP_3".to_owned(),
            _ => "GROUP_2".to_owned(),
        };
    }
    let u = raw.trim().to_ascii_uppercase();
    if u.contains('1')
        || u.contains("BANK")
        || u.contains("NGÂN HÀNG")
        || u.contains("CHỨNG")
        || u.contains("BẤT ĐỘNG SẢN")
        || u.contains("BĐS")
        || u.contains("TÀI CHÍNH")
    {
        return "GROUP_1".to_owned();
    }
    if u.contains('3')
        || u.contains("PHÒNG THỦ")
        || u.contains("ĐIỆN")
        || u.contains("NƯỚC")
        || u.contains("Y TẾ")
        || u.contains("DƯỢC")
        || u.contains("BẢO HIỂM")
    {
        return "GROUP_3".to_owned();
    }
    if u.contains('2')
        || u.contains("SẢN XUẤT")
        || u.contains("BÁN LẺ")
        || u.contains("THÉP")
        || u.contains("DẦU KHÍ")
        || u.contains("HÓA CHẤT")
    {
        return "GROUP_2".to_owned();
    }
    "GROUP_2".to_owned()
}

/// Normalizes a raw QMV division money-tier label into `"DT1" | "DT2" | "DT3"`.
/// Enforces QMV institutional taxonomy: `< 10,000 VND` (`Trà đá`) is ALWAYS `DT3`; known VN equities
/// follow curated `qmv_universe::lookup_qmv_profile` institutional tier before dynamic flow tags.
fn normalize_division_money_tier(raw: &str, close_vnd: Option<f64>, symbol: &str) -> String {
    if close_vnd.is_some_and(|c| c > 0.0 && c < 10_000.0) {
        return "DT3".to_owned();
    }
    if let Some(prof) = lookup_qmv_profile(symbol) {
        return match prof.money_tier {
            QmvMoneyTier::Dt1 => "DT1".to_owned(),
            QmvMoneyTier::Dt2 => "DT2".to_owned(),
            QmvMoneyTier::Dt3 => "DT3".to_owned(),
            QmvMoneyTier::IndexOrOther => "DT2".to_owned(),
        };
    }
    let u = raw.trim().to_ascii_uppercase();
    if u.contains("DT1") || u == "1" || u.contains("NHÓM 1") || u.contains("BLUECHIP") {
        return "DT1".to_owned();
    }
    if u.contains("DT3")
        || u == "3"
        || u.contains("NHÓM 3")
        || u.contains("PENNY")
        || u.contains("TRÀ ĐÁ")
    {
        return "DT3".to_owned();
    }
    if u.contains("DT2") || u == "2" || u.contains("NHÓM 2") || u.contains("MIDCAP") {
        return "DT2".to_owned();
    }
    "DT2".to_owned()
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

        let mut schemas: HashMap<String, Vec<String>> = HashMap::new();
        {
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
        if schemas.is_empty() {
            continue;
        }

        type RawCompactRow = (Option<String>, Option<String>, String, String);
        let mut raw_batches: Vec<RawCompactRow> = Vec::new();

        // 1. Load fallback/base rows where `content_date IS NULL` (restores all 1,799 symbols in `qmv-shared.sqlite`, including `HPG`!)
        {
            let mut null_stmt = conn.prepare(
                "SELECT entity, content_date, schema_ref, body
                 FROM qmv_compact_rows
                 WHERE family = 'division_current'
                   AND (content_date IS NULL OR TRIM(content_date) = '')
                 ORDER BY revision DESC",
            )?;
            let rows = null_stmt.query_map([], |r| {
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
        let dated_rows: Vec<RawCompactRow> = if let Some(cut) = as_of_clean {
            let mut stmt = conn.prepare(
                "SELECT entity, content_date, schema_ref, body
                 FROM qmv_compact_rows
                 WHERE family = 'division_current'
                   AND content_date IS NOT NULL
                   AND TRIM(content_date) <> ''
                   AND substr(TRIM(content_date), 1, 10) <= ?1
                 ORDER BY content_date DESC, revision DESC",
            )?;
            let rows = stmt.query_map(params![cut], |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?;
            rows.flatten().collect()
        } else {
            let mut stmt = conn.prepare(
                "SELECT entity, content_date, schema_ref, body
                 FROM qmv_compact_rows
                 WHERE family = 'division_current'
                   AND content_date IS NOT NULL
                   AND TRIM(content_date) <> ''
                 ORDER BY content_date DESC, revision DESC",
            )?;
            let rows = stmt.query_map([], |r| {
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

            let raw_sec = [
                "industry_group_1_label",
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
            let cap_tier = ["market_cap_tier", "cap_group", "VonHoa"]
                .iter()
                .find_map(|k| kv.get(*k).and_then(Value::as_str))
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());

            let sector_group_code = normalize_division_sector_group(raw_sec, &sym);
            let money_tier_code = normalize_division_money_tier(raw_tier, close_vnd, &sym);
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
                            &["pct_change", "change_percent_num", "ChangePercent", "col_4"],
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

        // 3. Statutory annual (`+90d` -> `YYYY+1-03-31`) & quarterly (`+45d`) publication lags aligned 1-to-1 with `reader.rs` & `yumeko`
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
            NaiveDate::from_ymd_opt(2025, 8, 14)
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
}
