//! Pure-Rust Point-in-Time (`PIT`) Quarterly Financial Statement (`BCTC`) Importer & Sync Engine
//! (`2005 → 2026`, `Chặng 2B`).
//!
//! Combines:
//! 1. **VNDirect Finfo v4** (`https://api-finfo.vndirect.com.vn/v4/financial_statements`,
//!    `itemCode: 14000,14110,14120,23000,23003`) bulk quarterly slices across all 4 VAS accounting
//!    templates (Corporate `1/2`, Securities `89/90/201/202`, Bank `101/102`, Insurance `411/412`),
//!    including delisted historical symbols (`DVD, PVX, HVG, OGC, NHS, KSS...`).
//! 2. **Vietcap IQ** (`/api/iq-insight-service/v1/company/{SYM}/financial-statement`) &
//!    **CafeF `FinanceReport.ashx`** targeted gap-fill and real-world disclosure dates (`publicDate`).
//! 3. **`IAS-33 / VAS-30` Equity-Conserving `EPS YoY` & `TTM ROE`**:
//!    - Neutralizes free stock dividends / bonus shares from retained earnings or share premium
//!      (`14110` + `14120` vs `14000` & cumulative `23000`).
//!    - Penalizes genuine external share dilution (par rights offerings, private placements, ESOPs).
//!    - Eliminates negative-earnings / negative-equity false growth (`prev <= 0` or `E_t <= 0`).
//! 4. **Thông tư `96/2020/TT-BTC` Causal Disclosure Lags**:
//!    - `+45d` (`Q1`, `Q3` regular consolidated), `+60d` (`Q2` semi-annual reviewed),
//!      `+90d` (`Q4` & non-December fiscal year-end annual audit).
//! 5. **Immutable `CSV + SHA-256 manifest.json` Freeze & SQLite Hydration**.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{Datelike, NaiveDate, NaiveDateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::cafef_importer::{is_vn_covered_warrant_ticker, is_vn_etf_or_fund_ticker};
use crate::error::{DataError, Result};
use crate::paths::{sha256_file_hex, user_home_dir};
use crate::storage::{
    PIT_THREE_STATEMENT_EXTRA_COLUMNS, PitQuarterlyFundamentalRecord, SqliteMarketStore,
    canonical_vn_fye_month, compute_pit_public_visible_ts_ms_with_fye_and_auth,
    is_vndirect_db_migration_ts_ms,
};
use crate::types::{ResolvedSymbol, normalize_exchange_alias};

const DAY_MS: i64 = 86_400_000;

/// Canonical 8-Shard VNDirect Finfo v4 `itemCode` dictionary (`< 5,000` rows/request in bulk mode,
/// `1:1` identical across `Doraemon == Sumi == Yumeko`).
pub const VNDIRECT_SHARD_BS1_CODES: &[i32] =
    &[12700, 10000, 11000, 11100, 11200, 11300, 11310, 11400];
pub const VNDIRECT_SHARD_BS2_CODES: &[i32] = &[12200, 12500, 13000, 13100, 13110, 13120];
pub const VNDIRECT_SHARD_BS3A_CODES: &[i32] = &[13300, 13340, 14000, 14110];
pub const VNDIRECT_SHARD_BS3B_CODES: &[i32] = &[14120, 14200, 14240, 15000];
pub const VNDIRECT_SHARD_IS1_CODES: &[i32] = &[21001, 21000, 22100, 23100, 22110, 22200, 23110];
pub const VNDIRECT_SHARD_IS2_CODES: &[i32] = &[
    21500, 22500, 22510, 23800, 23500, 23003, 23000, 421900, 421701, 88888, 422900,
];
pub const VNDIRECT_SHARD_CF1A_CODES: &[i32] = &[22230, 22509, 32000, 32100, 610006, 600118];
pub const VNDIRECT_SHARD_CF1B_CODES: &[i32] = &[33000, 34000, 35000, 36000, 37000];

pub const VNDIRECT_BULK_SHARDS: &[&[i32]] = &[
    VNDIRECT_SHARD_BS1_CODES,
    VNDIRECT_SHARD_BS2_CODES,
    VNDIRECT_SHARD_BS3A_CODES,
    VNDIRECT_SHARD_BS3B_CODES,
    VNDIRECT_SHARD_IS1_CODES,
    VNDIRECT_SHARD_IS2_CODES,
    VNDIRECT_SHARD_CF1A_CODES,
    VNDIRECT_SHARD_CF1B_CODES,
];

/// Canonical frozen CSV filename under `data/raw/bctc/`.
pub const DEFAULT_PIT_BCTC_CSV_FILENAME: &str = "vn_pit_quarterly_bctc_2005_2026.csv";

/// Canonical SHA-256 manifest filename alongside [`DEFAULT_PIT_BCTC_CSV_FILENAME`].
pub const DEFAULT_PIT_BCTC_MANIFEST_FILENAME: &str = "manifest.json";

/// Minimum number of contiguous historical quarters (`2` full fiscal years = `8` quarters) spliced
/// from SQLite prior to `cfg.from_year` before computing `IAS-33 / VAS-30` `EPS YoY`, `TTM ROE`,
/// `ROE YoY delta`, and `External Dilution %` in [`sync_pit_bctc_online`].
pub const MIN_SQLITE_LOOKBACK_QUARTERS: usize = 8;

/// Configuration for [`sync_pit_bctc_online`].
#[derive(Debug, Clone)]
pub struct PitBctcSyncConfig {
    pub from_year: i32,
    pub to_year: i32,
    pub out_csv_path: PathBuf,
    pub enable_targeted_gap_fill: bool,
    pub max_gap_fill_symbols: usize,
    pub concurrency: usize,
}

impl Default for PitBctcSyncConfig {
    fn default() -> Self {
        Self {
            from_year: 2005,
            to_year: 2026,
            out_csv_path: PathBuf::from("data/raw/bctc").join(DEFAULT_PIT_BCTC_CSV_FILENAME),
            enable_targeted_gap_fill: true,
            max_gap_fill_symbols: 220,
            concurrency: 6,
        }
    }
}

/// Immutable SHA-256 provenance manifest written to `data/raw/bctc/manifest.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PitBctcManifestV1 {
    pub schema_version: u32,
    pub dataset_id: String,
    pub generated_at_utc: String,
    pub year_span: [i32; 2],
    pub csv_file_name: String,
    pub csv_bytes: u64,
    pub csv_sha256: String,
    pub total_records: usize,
    pub distinct_symbols: usize,
    pub records_with_eps_yoy: usize,
    pub records_with_roe: usize,
    pub statutory_lag_policy: String,
    pub accounting_policy: String,
    pub source_breakdown: BTreeMap<String, usize>,
}

/// Execution summary returned by `sumi sync-pit-bctc` (both online sync and `--csv` offline import).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PitBctcSyncSummary {
    pub mode: String,
    pub db_path: String,
    pub csv_path: String,
    pub manifest_path: Option<String>,
    pub csv_sha256: String,
    pub total_records: usize,
    pub distinct_symbols: usize,
    pub records_with_eps_yoy: usize,
    pub records_with_roe: usize,
    pub db_rows_upserted: usize,
    pub source_breakdown: BTreeMap<String, usize>,
}

/// Raw VAS quarterly Balance Sheet + Income Statement inputs + computed `IAS-33 / VAS-30` PIT metrics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnrichedPitQuarterRow {
    pub exchange: String,
    pub symbol: String,
    pub fiscal_year: i32,
    pub fiscal_quarter: u8,
    pub fye_month: u8,
    pub period_end_ms: i64,
    pub published_at_ms: Option<i64>,
    pub public_visible_ts_ms: i64,
    pub equity_vnd: Option<f64>,
    pub charter_capital_vnd: Option<f64>,
    pub share_premium_vnd: Option<f64>,
    pub npat_parent_vnd: Option<f64>,
    pub npat_total_vnd: Option<f64>,
    pub eps_ttm: Option<f64>,
    pub eps_yoy_pct: Option<f64>,
    pub roe_pct: Option<f64>,
    pub net_profit_yoy_pct: Option<f64>,
    pub dilution_pct: Option<f64>,
    pub source: String,
}

impl EnrichedPitQuarterRow {
    #[must_use]
    pub fn to_storage_record(&self, updated_at_ms: i64) -> PitQuarterlyFundamentalRecord {
        PitQuarterlyFundamentalRecord {
            exchange: self.exchange.clone(),
            symbol: self.symbol.clone(),
            fiscal_year: self.fiscal_year,
            fiscal_quarter: self.fiscal_quarter,
            fye_month: Some(self.fye_month),
            period_end_ms: self.period_end_ms,
            published_at_ms: self.published_at_ms,
            public_visible_ts_ms: self.public_visible_ts_ms,
            eps_ttm: self.eps_ttm,
            eps_yoy_pct: self.eps_yoy_pct,
            roe_pct: self.roe_pct,
            net_profit_yoy_pct: self.net_profit_yoy_pct,
            dilution_pct: self.dilution_pct,
            source: self.source.clone(),
            updated_at_ms,
        }
    }

    #[must_use]
    pub fn is_sealed_quarter(&self) -> bool {
        self.eps_ttm.is_some()
            || self.roe_pct.is_some()
            || self.eps_yoy_pct.is_some()
            || self.net_profit_yoy_pct.is_some()
            || self.equity_vnd.is_some()
            || self.npat_parent_vnd.is_some()
            || self.npat_total_vnd.is_some()
    }
}

/// Additive 39-column 3-Statement BCTC payload (`38` `*_vnd` + `note_metrics_json`), matching
/// [`PIT_THREE_STATEMENT_EXTRA_COLUMNS`] and `Yumeko::yr_pit_quarterly_fundamentals` (`59` total columns).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PitThreeStatementExtra {
    pub total_assets_vnd: Option<f64>,
    pub current_assets_vnd: Option<f64>,
    pub cash_and_equivalents_vnd: Option<f64>,
    pub st_investments_vnd: Option<f64>,
    pub st_receivables_vnd: Option<f64>,
    pub inventories_vnd: Option<f64>,
    pub net_ppe_vnd: Option<f64>,
    pub lt_investments_vnd: Option<f64>,
    pub total_liabilities_vnd: Option<f64>,
    pub current_liabilities_vnd: Option<f64>,
    pub st_debt_vnd: Option<f64>,
    pub trade_payables_vnd: Option<f64>,
    pub lt_liabilities_vnd: Option<f64>,
    pub lt_debt_vnd: Option<f64>,
    pub retained_earnings_vnd: Option<f64>,
    pub minority_interest_bs_vnd: Option<f64>,
    pub net_revenue_vnd: Option<f64>,
    pub cogs_vnd: Option<f64>,
    pub gross_profit_vnd: Option<f64>,
    pub selling_expense_vnd: Option<f64>,
    pub ga_expense_vnd: Option<f64>,
    pub operating_profit_vas_vnd: Option<f64>,
    pub financial_income_vnd: Option<f64>,
    pub financial_expense_vnd: Option<f64>,
    pub interest_expense_vnd: Option<f64>,
    pub pretax_profit_vnd: Option<f64>,
    pub bank_nii_vnd: Option<f64>,
    pub bank_toi_vnd: Option<f64>,
    pub bank_ppop_vnd: Option<f64>,
    pub bank_provision_vnd: Option<f64>,
    pub depreciation_vnd: Option<f64>,
    pub cfo_vnd: Option<f64>,
    pub capex_vnd: Option<f64>,
    pub cfi_vnd: Option<f64>,
    pub cff_vnd: Option<f64>,
    pub net_cash_change_vnd: Option<f64>,
    pub cash_begin_vnd: Option<f64>,
    pub cash_end_vnd: Option<f64>,
    pub note_metrics_json: Option<String>,
}

impl PitThreeStatementExtra {
    #[must_use]
    pub fn has_any_metric(&self) -> bool {
        self.total_assets_vnd.is_some()
            || self.current_assets_vnd.is_some()
            || self.cash_and_equivalents_vnd.is_some()
            || self.st_investments_vnd.is_some()
            || self.st_receivables_vnd.is_some()
            || self.inventories_vnd.is_some()
            || self.net_ppe_vnd.is_some()
            || self.lt_investments_vnd.is_some()
            || self.total_liabilities_vnd.is_some()
            || self.current_liabilities_vnd.is_some()
            || self.st_debt_vnd.is_some()
            || self.trade_payables_vnd.is_some()
            || self.lt_liabilities_vnd.is_some()
            || self.lt_debt_vnd.is_some()
            || self.retained_earnings_vnd.is_some()
            || self.minority_interest_bs_vnd.is_some()
            || self.net_revenue_vnd.is_some()
            || self.cogs_vnd.is_some()
            || self.gross_profit_vnd.is_some()
            || self.selling_expense_vnd.is_some()
            || self.ga_expense_vnd.is_some()
            || self.operating_profit_vas_vnd.is_some()
            || self.financial_income_vnd.is_some()
            || self.financial_expense_vnd.is_some()
            || self.interest_expense_vnd.is_some()
            || self.pretax_profit_vnd.is_some()
            || self.bank_nii_vnd.is_some()
            || self.bank_toi_vnd.is_some()
            || self.bank_ppop_vnd.is_some()
            || self.bank_provision_vnd.is_some()
            || self.depreciation_vnd.is_some()
            || self.cfo_vnd.is_some()
            || self.capex_vnd.is_some()
            || self.cfi_vnd.is_some()
            || self.cff_vnd.is_some()
            || self.net_cash_change_vnd.is_some()
            || self.cash_begin_vnd.is_some()
            || self.cash_end_vnd.is_some()
            || self.note_metrics_json.is_some()
    }

    pub fn merge_missing_from(&mut self, other: &Self) {
        macro_rules! fill {
            ($($f:ident),+ $(,)?) => {
                $(
                    if self.$f.is_none() {
                        self.$f = other.$f.clone();
                    }
                )+
            };
        }
        fill!(
            total_assets_vnd,
            current_assets_vnd,
            cash_and_equivalents_vnd,
            st_investments_vnd,
            st_receivables_vnd,
            inventories_vnd,
            net_ppe_vnd,
            lt_investments_vnd,
            total_liabilities_vnd,
            current_liabilities_vnd,
            st_debt_vnd,
            trade_payables_vnd,
            lt_liabilities_vnd,
            lt_debt_vnd,
            retained_earnings_vnd,
            minority_interest_bs_vnd,
            net_revenue_vnd,
            cogs_vnd,
            gross_profit_vnd,
            selling_expense_vnd,
            ga_expense_vnd,
            operating_profit_vas_vnd,
            financial_income_vnd,
            financial_expense_vnd,
            interest_expense_vnd,
            pretax_profit_vnd,
            bank_nii_vnd,
            bank_toi_vnd,
            bank_ppop_vnd,
            bank_provision_vnd,
            depreciation_vnd,
            cfo_vnd,
            capex_vnd,
            cfi_vnd,
            cff_vnd,
            net_cash_change_vnd,
            cash_begin_vnd,
            cash_end_vnd,
        );
        match (&self.note_metrics_json, &other.note_metrics_json) {
            (None, Some(v)) => self.note_metrics_json = Some(v.clone()),
            (Some(cur_s), Some(oth_s)) => {
                if let (
                    Ok(serde_json::Value::Object(mut cur_m)),
                    Ok(serde_json::Value::Object(oth_m)),
                ) = (
                    serde_json::from_str::<serde_json::Value>(cur_s),
                    serde_json::from_str::<serde_json::Value>(oth_s),
                ) {
                    let mut changed = false;
                    for (k, v) in oth_m {
                        if !cur_m.contains_key(&k) {
                            cur_m.insert(k, v);
                            changed = true;
                        }
                    }
                    if changed
                        && let Ok(merged_s) =
                            serde_json::to_string(&serde_json::Value::Object(cur_m))
                    {
                        self.note_metrics_json = Some(merged_s);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Full 59-column Point-in-Time 3-Statement BCTC row (`EnrichedPitQuarterRow` + [`PitThreeStatementExtra`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PitThreeStatementQuarterRow {
    pub base: EnrichedPitQuarterRow,
    pub extra: PitThreeStatementExtra,
}

impl From<EnrichedPitQuarterRow> for PitThreeStatementQuarterRow {
    fn from(base: EnrichedPitQuarterRow) -> Self {
        Self {
            base,
            extra: PitThreeStatementExtra::default(),
        }
    }
}

impl From<&EnrichedPitQuarterRow> for PitThreeStatementQuarterRow {
    fn from(base: &EnrichedPitQuarterRow) -> Self {
        Self {
            base: base.clone(),
            extra: PitThreeStatementExtra::default(),
        }
    }
}

impl PitThreeStatementQuarterRow {
    #[must_use]
    pub fn has_three_statement_metrics(&self) -> bool {
        self.extra.has_any_metric()
    }

    pub fn merge_missing_from(&mut self, other: &Self) {
        let merged_pub = merge_earliest_valid_published_ms(
            self.base.period_end_ms,
            self.base.published_at_ms,
            other.base.published_at_ms,
        );
        if merged_pub != self.base.published_at_ms {
            self.base.published_at_ms = merged_pub;
            let is_auth =
                self.base.source.contains("vietcap") || other.base.source.contains("vietcap");
            self.base.public_visible_ts_ms = compute_pit_public_visible_ts_ms_with_fye_and_auth(
                self.base.period_end_ms,
                self.base.fiscal_quarter,
                self.base.fye_month,
                self.base.published_at_ms,
                is_auth,
            );
        }
        self.base.equity_vnd = self.base.equity_vnd.or(other.base.equity_vnd);
        self.base.charter_capital_vnd = self
            .base
            .charter_capital_vnd
            .or(other.base.charter_capital_vnd);
        self.base.share_premium_vnd = self.base.share_premium_vnd.or(other.base.share_premium_vnd);
        self.base.npat_parent_vnd = self.base.npat_parent_vnd.or(other.base.npat_parent_vnd);
        self.base.npat_total_vnd = self.base.npat_total_vnd.or(other.base.npat_total_vnd);
        self.base.eps_ttm = self.base.eps_ttm.or(other.base.eps_ttm);
        self.base.eps_yoy_pct = self.base.eps_yoy_pct.or(other.base.eps_yoy_pct);
        self.base.roe_pct = self.base.roe_pct.or(other.base.roe_pct);
        self.base.net_profit_yoy_pct = self
            .base
            .net_profit_yoy_pct
            .or(other.base.net_profit_yoy_pct);
        self.base.dilution_pct = self.base.dilution_pct.or(other.base.dilution_pct);
        self.extra.merge_missing_from(&other.extra);
    }
}

/// Splices at least `min_prior_quarters` (`>= 8`) historical quarters per symbol from SQLite onto
/// newly fetched `[from_year..=to_year]` statement cells before computing `IAS-33 / VAS-30` PIT metrics,
/// while strictly enforcing **append-only / first-reported** immutability on already-sealed quarters
/// (never overwriting sealed metrics with `NULL` or post-audit restatements).
#[must_use]
pub fn splice_and_enrich_incremental_pit_bctc(
    existing_by_sym: &HashMap<String, Vec<EnrichedPitQuarterRow>>,
    mut incoming_by_sym: BTreeMap<String, Vec<EnrichedPitQuarterRow>>,
    min_prior_quarters: usize,
    from_year: i32,
    to_year: i32,
) -> Vec<EnrichedPitQuarterRow> {
    let min_prior = min_prior_quarters.max(MIN_SQLITE_LOOKBACK_QUARTERS);
    let mut all_symbols: BTreeMap<String, ()> = BTreeMap::new();
    for sym in incoming_by_sym.keys() {
        all_symbols.insert(sym.clone(), ());
    }
    for (sym, rows) in existing_by_sym {
        if rows
            .iter()
            .any(|r| r.fiscal_year >= from_year && r.fiscal_year <= to_year)
        {
            all_symbols.insert(sym.clone(), ());
        }
    }

    let mut out = Vec::new();
    for (sym, _) in all_symbols {
        let mut incoming_map: BTreeMap<(i32, u8), EnrichedPitQuarterRow> = BTreeMap::new();
        if let Some(inc_rows) = incoming_by_sym.remove(&sym) {
            for r in inc_rows {
                incoming_map.insert((r.fiscal_year, r.fiscal_quarter), r);
            }
        }

        let mut existing_prior: Vec<EnrichedPitQuarterRow> = Vec::new();
        let mut sealed_in_window: BTreeMap<(i32, u8), EnrichedPitQuarterRow> = BTreeMap::new();
        if let Some(ex_rows) = existing_by_sym.get(&sym) {
            let mut sorted_ex = ex_rows.clone();
            sorted_ex.sort_by_key(|r| (r.fiscal_year, r.fiscal_quarter));
            sorted_ex.dedup_by_key(|r| (r.fiscal_year, r.fiscal_quarter));
            for r in sorted_ex {
                if r.fiscal_year < from_year {
                    existing_prior.push(r);
                } else if r.fiscal_year <= to_year && r.is_sealed_quarter() {
                    sealed_in_window.insert((r.fiscal_year, r.fiscal_quarter), r);
                }
            }
        }

        // Retain at least `min_prior` (`>= 8`, up to `12` = 3 years) contiguous prior quarters from SQLite
        // AND include any upstream read-only lookback rows `< from_year` if SQLite had gaps.
        let keep_prior_cap = min_prior.max(12);
        let skip_n = existing_prior.len().saturating_sub(keep_prior_cap);
        let mut timeline_map: BTreeMap<(i32, u8), EnrichedPitQuarterRow> = BTreeMap::new();
        for mut pr in existing_prior.into_iter().skip(skip_n) {
            if let Some(inc) = incoming_map.get(&(pr.fiscal_year, pr.fiscal_quarter)) {
                pr.equity_vnd = pr.equity_vnd.or(inc.equity_vnd);
                pr.charter_capital_vnd = pr.charter_capital_vnd.or(inc.charter_capital_vnd);
                pr.share_premium_vnd = pr.share_premium_vnd.or(inc.share_premium_vnd);
                pr.npat_parent_vnd = pr.npat_parent_vnd.or(inc.npat_parent_vnd);
                pr.npat_total_vnd = pr.npat_total_vnd.or(inc.npat_total_vnd);
            }
            timeline_map.insert((pr.fiscal_year, pr.fiscal_quarter), pr);
        }

        // Add any upstream lookback quarters (`from_year - 2 .. from_year - 1`) that were absent in SQLite
        for (&(fy, fq), inc) in &incoming_map {
            if fy < from_year && fy >= from_year - 3 {
                timeline_map.entry((fy, fq)).or_insert_with(|| inc.clone());
            }
        }

        // Populate `[from_year..=to_year]` strictly favoring sealed first-reported SQLite records
        for (&(fy, fq), sealed) in &sealed_in_window {
            let mut merged = sealed.clone();
            if let Some(inc) = incoming_map.get(&(fy, fq)) {
                merged.equity_vnd = merged.equity_vnd.or(inc.equity_vnd);
                merged.charter_capital_vnd = merged.charter_capital_vnd.or(inc.charter_capital_vnd);
                merged.share_premium_vnd = merged.share_premium_vnd.or(inc.share_premium_vnd);
                merged.npat_parent_vnd = merged.npat_parent_vnd.or(inc.npat_parent_vnd);
                merged.npat_total_vnd = merged.npat_total_vnd.or(inc.npat_total_vnd);
                merged.published_at_ms = merge_earliest_valid_published_ms(
                    merged.period_end_ms,
                    merged.published_at_ms,
                    inc.published_at_ms,
                );
            }
            timeline_map.insert((fy, fq), merged);
        }
        for (&(fy, fq), inc) in &incoming_map {
            if fy >= from_year && fy <= to_year && !sealed_in_window.contains_key(&(fy, fq)) {
                timeline_map.insert((fy, fq), inc.clone());
            }
        }

        let recomputed = compute_ias33_pit_metrics_for_symbol(timeline_map.into_values().collect());
        for mut row in recomputed {
            if row.fiscal_year < from_year || row.fiscal_year > to_year {
                continue;
            }
            if let Some(sealed) = sealed_in_window.get(&(row.fiscal_year, row.fiscal_quarter)) {
                // First-reported / append-only lock on accounting numbers, while unlocking canonical
                // migrated-venue `exchange` and Tier-1 authentic `published_at_ms` visibility!
                if row.exchange.trim().is_empty() {
                    row.exchange = sealed.exchange.clone();
                }
                row.fye_month = sealed.fye_month;
                row.period_end_ms = sealed.period_end_ms;
                let is_auth = sealed.source.contains("vietcap") || row.source.contains("vietcap");
                row.published_at_ms = merge_earliest_valid_published_ms(
                    row.period_end_ms,
                    sealed.published_at_ms,
                    row.published_at_ms,
                );
                row.public_visible_ts_ms = compute_pit_public_visible_ts_ms_with_fye_and_auth(
                    row.period_end_ms,
                    row.fiscal_quarter,
                    row.fye_month,
                    row.published_at_ms,
                    is_auth,
                );
                row.eps_ttm = sealed.eps_ttm.or(row.eps_ttm);
                row.eps_yoy_pct = sealed.eps_yoy_pct.or(row.eps_yoy_pct);
                row.roe_pct = sealed.roe_pct.or(row.roe_pct);
                row.net_profit_yoy_pct = sealed.net_profit_yoy_pct.or(row.net_profit_yoy_pct);
                row.dilution_pct = sealed.dilution_pct.or(row.dilution_pct);
                row.source = sealed.source.clone();
            }
            out.push(row);
        }
    }

    out.sort_by(|a, b| {
        a.exchange
            .cmp(&b.exchange)
            .then_with(|| a.symbol.cmp(&b.symbol))
            .then_with(|| a.fiscal_year.cmp(&b.fiscal_year))
            .then_with(|| a.fiscal_quarter.cmp(&b.fiscal_quarter))
    });
    out
}

/// Merges incremental `window_rows` (`[from_year..=to_year]`) onto an existing frozen CSV's grouped rows
/// strictly **append-only / first-reported** so running `sumi sync-pit-bctc --from-year 2025 --to-year 2026`
/// against an existing `2005..2026` CSV NEVER truncates prior historical years (`2005..2024`) or clobbers
/// already-sealed quarters.
#[must_use]
pub fn merge_append_only_pit_csv_rows(
    existing_csv_by_sym: BTreeMap<String, Vec<EnrichedPitQuarterRow>>,
    window_rows: &[EnrichedPitQuarterRow],
    fallback_span: [i32; 2],
) -> (Vec<EnrichedPitQuarterRow>, [i32; 2]) {
    let mut merged_map: BTreeMap<(String, i32, u8), EnrichedPitQuarterRow> = BTreeMap::new();
    for (sym, rows) in existing_csv_by_sym {
        let sym_up = sym.trim().to_ascii_uppercase();
        for r in rows {
            merged_map.insert((sym_up.clone(), r.fiscal_year, r.fiscal_quarter), r);
        }
    }
    for inc in window_rows {
        let sym_up = inc.symbol.trim().to_ascii_uppercase();
        let key = (sym_up, inc.fiscal_year, inc.fiscal_quarter);
        match merged_map.get_mut(&key) {
            Some(ex) if ex.is_sealed_quarter() => {
                if !inc.exchange.trim().is_empty() {
                    ex.exchange = inc.exchange.clone();
                }
                ex.published_at_ms = merge_earliest_valid_published_ms(
                    ex.period_end_ms,
                    ex.published_at_ms,
                    inc.published_at_ms,
                );
                let is_auth = ex.source.contains("vietcap") || inc.source.contains("vietcap");
                ex.public_visible_ts_ms = compute_pit_public_visible_ts_ms_with_fye_and_auth(
                    ex.period_end_ms,
                    ex.fiscal_quarter,
                    ex.fye_month,
                    ex.published_at_ms,
                    is_auth,
                );
                ex.equity_vnd = ex.equity_vnd.or(inc.equity_vnd);
                ex.charter_capital_vnd = ex.charter_capital_vnd.or(inc.charter_capital_vnd);
                ex.share_premium_vnd = ex.share_premium_vnd.or(inc.share_premium_vnd);
                ex.npat_parent_vnd = ex.npat_parent_vnd.or(inc.npat_parent_vnd);
                ex.npat_total_vnd = ex.npat_total_vnd.or(inc.npat_total_vnd);
                ex.eps_ttm = ex.eps_ttm.or(inc.eps_ttm);
                ex.eps_yoy_pct = ex.eps_yoy_pct.or(inc.eps_yoy_pct);
                ex.roe_pct = ex.roe_pct.or(inc.roe_pct);
                ex.net_profit_yoy_pct = ex.net_profit_yoy_pct.or(inc.net_profit_yoy_pct);
                ex.dilution_pct = ex.dilution_pct.or(inc.dilution_pct);
            }
            _ => {
                merged_map.insert(key, inc.clone());
            }
        }
    }
    let mut out: Vec<EnrichedPitQuarterRow> = merged_map.into_values().collect();
    out.sort_by(|a, b| {
        a.exchange
            .cmp(&b.exchange)
            .then_with(|| a.symbol.cmp(&b.symbol))
            .then_with(|| a.fiscal_year.cmp(&b.fiscal_year))
            .then_with(|| a.fiscal_quarter.cmp(&b.fiscal_quarter))
    });
    let span = if out.is_empty() {
        fallback_span
    } else {
        let min_y = out
            .iter()
            .map(|r| r.fiscal_year)
            .min()
            .unwrap_or(fallback_span[0])
            .min(fallback_span[0]);
        let max_y = out
            .iter()
            .map(|r| r.fiscal_year)
            .max()
            .unwrap_or(fallback_span[1])
            .max(fallback_span[1]);
        [min_y, max_y]
    };
    (out, span)
}

/// Full 59-column splice & incremental enrichment preserving all 3-statement [`PitThreeStatementExtra`] fields.
#[must_use]
pub fn splice_and_enrich_incremental_full_pit_bctc(
    existing_by_sym: &HashMap<String, Vec<PitThreeStatementQuarterRow>>,
    mut incoming_by_sym: BTreeMap<String, Vec<PitThreeStatementQuarterRow>>,
    min_prior_quarters: usize,
    from_year: i32,
    to_year: i32,
) -> Vec<PitThreeStatementQuarterRow> {
    let mut base_existing: HashMap<String, Vec<EnrichedPitQuarterRow>> =
        HashMap::with_capacity(existing_by_sym.len());
    let mut extra_existing: HashMap<(String, i32, u8), PitThreeStatementExtra> = HashMap::new();
    for (sym, rows) in existing_by_sym {
        let sym_up = sym.trim().to_ascii_uppercase();
        let mut b_vec = Vec::with_capacity(rows.len());
        for r in rows {
            extra_existing
                .entry((sym_up.clone(), r.base.fiscal_year, r.base.fiscal_quarter))
                .and_modify(|e| e.merge_missing_from(&r.extra))
                .or_insert_with(|| r.extra.clone());
            b_vec.push(r.base.clone());
        }
        base_existing.insert(sym_up, b_vec);
    }

    let mut base_incoming: BTreeMap<String, Vec<EnrichedPitQuarterRow>> = BTreeMap::new();
    let mut extra_incoming: HashMap<(String, i32, u8), PitThreeStatementExtra> = HashMap::new();
    for (sym, rows) in std::mem::take(&mut incoming_by_sym) {
        let sym_up = sym.trim().to_ascii_uppercase();
        let mut b_vec = Vec::with_capacity(rows.len());
        for r in rows {
            extra_incoming
                .entry((sym_up.clone(), r.base.fiscal_year, r.base.fiscal_quarter))
                .and_modify(|e| e.merge_missing_from(&r.extra))
                .or_insert_with(|| r.extra.clone());
            b_vec.push(r.base);
        }
        base_incoming.insert(sym_up, b_vec);
    }

    let base_out = splice_and_enrich_incremental_pit_bctc(
        &base_existing,
        base_incoming,
        min_prior_quarters,
        from_year,
        to_year,
    );

    let mut combined_by_sym: BTreeMap<String, BTreeMap<(i32, u8), PitThreeStatementExtra>> =
        BTreeMap::new();
    for ((sym, fy, fq), ex) in &extra_existing {
        combined_by_sym
            .entry(sym.clone())
            .or_default()
            .insert((*fy, *fq), ex.clone());
    }
    for ((sym, fy, fq), inc_ex) in &extra_incoming {
        combined_by_sym
            .entry(sym.clone())
            .or_default()
            .entry((*fy, *fq))
            .and_modify(|e| e.merge_missing_from(inc_ex))
            .or_insert_with(|| inc_ex.clone());
    }
    for q_map in combined_by_sym.values_mut() {
        enrich_bank_ttm_nim_on_quarter_map(q_map);
    }

    base_out
        .into_iter()
        .map(|b| {
            let sym_up = b.symbol.trim().to_ascii_uppercase();
            let extra = combined_by_sym
                .get(&sym_up)
                .and_then(|m| m.get(&(b.fiscal_year, b.fiscal_quarter)))
                .cloned()
                .unwrap_or_default();
            PitThreeStatementQuarterRow { base: b, extra }
        })
        .collect()
}

/// Merges incremental 59-column `window_rows` onto an existing frozen CSV's grouped rows append-only.
#[must_use]
pub fn merge_append_only_full_pit_csv_rows(
    existing_csv_by_sym: BTreeMap<String, Vec<PitThreeStatementQuarterRow>>,
    window_rows: &[PitThreeStatementQuarterRow],
    fallback_span: [i32; 2],
) -> (Vec<PitThreeStatementQuarterRow>, [i32; 2]) {
    let mut extra_map: HashMap<(String, i32, u8), PitThreeStatementExtra> = HashMap::new();
    let mut base_existing: BTreeMap<String, Vec<EnrichedPitQuarterRow>> = BTreeMap::new();
    for (sym, rows) in existing_csv_by_sym {
        let sym_up = sym.trim().to_ascii_uppercase();
        let mut b_rows = Vec::with_capacity(rows.len());
        for r in rows {
            extra_map
                .entry((sym_up.clone(), r.base.fiscal_year, r.base.fiscal_quarter))
                .and_modify(|e| e.merge_missing_from(&r.extra))
                .or_insert_with(|| r.extra);
            b_rows.push(r.base);
        }
        base_existing.insert(sym_up, b_rows);
    }
    let mut window_bases = Vec::with_capacity(window_rows.len());
    for r in window_rows {
        let sym_up = r.base.symbol.trim().to_ascii_uppercase();
        extra_map
            .entry((sym_up, r.base.fiscal_year, r.base.fiscal_quarter))
            .and_modify(|e| e.merge_missing_from(&r.extra))
            .or_insert_with(|| r.extra.clone());
        window_bases.push(r.base.clone());
    }
    let (merged_bases, span) =
        merge_append_only_pit_csv_rows(base_existing, &window_bases, fallback_span);
    let out = merged_bases
        .into_iter()
        .map(|b| {
            let key = (
                b.symbol.trim().to_ascii_uppercase(),
                b.fiscal_year,
                b.fiscal_quarter,
            );
            let extra = extra_map.remove(&key).unwrap_or_default();
            PitThreeStatementQuarterRow { base: b, extra }
        })
        .collect();
    (out, span)
}

#[derive(Debug, Clone, Default)]
struct RawStatementCell {
    exchange: String,
    symbol: String,
    fiscal_year: i32,
    fiscal_quarter: u8,
    fye_month: u8,
    period_end_ms: i64,
    published_at_ms: Option<i64>,
    is_authenticated_public_date: bool,
    bs_priority: u8,
    is_priority: u8,
    cf_priority: u8,
    total_assets_prio: u8,
    receivables_prio: u8,
    minority_bs_prio: u8,
    revenue_prio: u8,
    interest_prio: u8,
    capex_parts: BTreeMap<i32, f64>,
    equity_vnd: Option<f64>,
    charter_capital_vnd: Option<f64>,
    share_premium_vnd: Option<f64>,
    npat_parent_vnd: Option<f64>,
    npat_total_vnd: Option<f64>,
    bank_gross_loans_bs_vnd: Option<f64>,
    bank_loan_loss_reserve_bs_vnd: Option<f64>,
    bank_customer_deposits_bs_vnd: Option<f64>,
    extra: PitThreeStatementExtra,
    source: String,
}

#[inline]
fn is_etf_or_non_equity_code(sym: &str) -> bool {
    let s = sym.trim().to_ascii_uppercase();
    if s.is_empty() || s.len() > 8 {
        return true;
    }
    if is_vn_etf_or_fund_ticker(&s) || s.starts_with("VN30F") {
        return true;
    }
    if ResolvedSymbol::is_vn_market_index_symbol(&s) || is_vn_covered_warrant_ticker(&s) {
        return true;
    }
    !s.bytes().all(|b| b.is_ascii_alphanumeric())
}

#[inline]
fn quarter_end_ymd(year: i32, quarter: u8) -> (i32, u32, u32) {
    match quarter {
        1 => (year, 3, 31),
        2 => (year, 6, 30),
        3 => (year, 9, 30),
        _ => (year, 12, 31),
    }
}

#[inline]
fn quarter_start_ymd(year: i32, quarter: u8) -> (i32, u32, u32) {
    match quarter {
        1 => (year, 1, 1),
        2 => (year, 4, 1),
        3 => (year, 7, 1),
        _ => (year, 10, 1),
    }
}

#[inline]
fn ymd_to_utc_ms(y: i32, m: u32, d: u32) -> Option<i64> {
    let nd = NaiveDate::from_ymd_opt(y, m, d)?;
    let ndt = nd.and_hms_opt(0, 0, 0)?;
    Some(Utc.from_utc_datetime(&ndt).timestamp_millis())
}

#[inline]
fn format_ms_ymd(ts_ms: i64) -> String {
    Utc.timestamp_millis_opt(ts_ms)
        .single()
        .map(|dt| dt.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

fn parse_date_prefix_ms(raw: &str) -> Option<i64> {
    let s = raw.trim();
    if s.len() < 10 {
        return None;
    }
    if let Ok(ndt) = NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S") {
        return Some(Utc.from_utc_datetime(&ndt).timestamp_millis());
    }
    let ymd = &s[..10];
    let nd = NaiveDate::parse_from_str(ymd, "%Y-%m-%d").ok()?;
    let ndt = nd.and_hms_opt(0, 0, 0)?;
    Some(Utc.from_utc_datetime(&ndt).timestamp_millis())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VndirectStatementKind {
    BalanceSheet,
    IncomeStatement,
    CashFlow,
}

/// Classifies exact `(model_type, item_code)` pairs across VNDirect Finfo v4 consolidated VAS templates
/// (`0` prefix division traps; rejects standalone parent models `5/6/7, 15/16/17, 95/96/97, 105/106/107,
/// 205/206/207, 415/416/417`, analyst forecasts `33, 34`, highlights `20, 120, 221, 420`, and notes `4, 92`).
#[inline]
#[must_use]
pub fn classify_vndirect_consolidated_item(
    model_type: i32,
    item_code: i32,
) -> Option<(VndirectStatementKind, u8, u8, bool)> {
    let (kind, model_prio) = match model_type {
        1 | 89 | 201 | 101 | 411 => (VndirectStatementKind::BalanceSheet, 2_u8),
        11 | 111 => (VndirectStatementKind::BalanceSheet, 1_u8),
        2 | 90 | 202 | 102 | 412 => (VndirectStatementKind::IncomeStatement, 2_u8),
        12 | 112 => (VndirectStatementKind::IncomeStatement, 1_u8),
        3 | 91 | 203 | 103 | 413 => (VndirectStatementKind::CashFlow, 2_u8),
        13 | 113 => (VndirectStatementKind::CashFlow, 1_u8),
        _ => return None,
    };

    let (item_prio, normalize_abs) = match (kind, item_code) {
        // Balance Sheet (Shards BS-1, BS-2, BS-3A, BS-3B)
        (
            VndirectStatementKind::BalanceSheet,
            12700 | 11000 | 11100 | 11200 | 11300 | 11400 | 12200 | 12500 | 13000 | 13100 | 13110
            | 13120 | 13300 | 13340 | 14000 | 14110 | 14120 | 14200 | 14240,
        ) => (2_u8, false),
        (VndirectStatementKind::BalanceSheet, 10000 | 11310 | 15000) => (1_u8, false),

        // Income Statement (Shards IS-1, IS-2)
        (
            VndirectStatementKind::IncomeStatement,
            21001 | 23100 | 23110 | 21500 | 23800 | 23500 | 23003 | 23000 | 421900 | 421701 | 88888,
        ) => (2_u8, false),
        (VndirectStatementKind::IncomeStatement, 21000) => (1_u8, false),
        (
            VndirectStatementKind::IncomeStatement,
            22100 | 22110 | 22200 | 22500 | 22510 | 422900,
        ) => (2_u8, true),

        // Cash Flow (Shard CF-1)
        (VndirectStatementKind::CashFlow, 32000 | 33000 | 34000 | 35000 | 36000 | 37000) => {
            (2_u8, false)
        }
        (VndirectStatementKind::CashFlow, 22230 | 32100 | 610006 | 600118) => (2_u8, true),
        (VndirectStatementKind::CashFlow, 22509) => (1_u8, true),
        _ => return None,
    };

    Some((kind, model_prio, item_prio, normalize_abs))
}

/// Returns `true` when `ts_ms` is a valid non-migration Point-in-Time disclosure timestamp
/// within `[period_end_ms + 3d, period_end_ms + 730d]`.
#[inline]
fn is_valid_non_migration_published_ms(period_end_ms: i64, ts_ms: i64) -> bool {
    let min_ms = period_end_ms.saturating_add(3 * DAY_MS);
    let max_ms = period_end_ms.saturating_add(730 * DAY_MS);
    !is_vndirect_db_migration_ts_ms(ts_ms) && ts_ms >= min_ms && ts_ms <= max_ms
}

/// Merges two candidate disclosure timestamps strictly via **`MIN`** over valid authentic
/// non-migration filing timestamps (`[+3d, +730d]`, `!is_vndirect_db_migration_ts_ms`), so a
/// `+88d` post-audit annual restatement NEVER overwrites an earlier `+24d` quarterly filing!
#[inline]
pub fn merge_earliest_valid_published_ms(
    period_end_ms: i64,
    cur: Option<i64>,
    inc: Option<i64>,
) -> Option<i64> {
    let c_ok = cur.filter(|&t| is_valid_non_migration_published_ms(period_end_ms, t));
    let i_ok = inc.filter(|&t| is_valid_non_migration_published_ms(period_end_ms, t));
    match (c_ok, i_ok) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => cur.or(inc),
    }
}

/// Extracts the earliest genuine Point-in-Time disclosure timestamp from VNDirect `publicDate` (`<= +730d`),
/// `createdDate` (`<= +365d`), and `modifiedDate` (`<= +365d`), filtering out VNDirect's `2019-12-01..02`
/// historical DB migration timestamp and `< +3d` noise.
#[inline]
fn sanitize_vndirect_published_ms(
    period_end_ms: i64,
    public_date: Option<&str>,
    created_date: Option<&str>,
    modified_date: Option<&str>,
) -> Option<(i64, bool)> {
    let min_ms = period_end_ms.saturating_add(3 * DAY_MS);
    let mut best_ms: Option<i64> = None;
    let mut any_auth = false;
    for (raw, max_days, is_auth) in [
        (public_date, 730_i64, true),
        (created_date, 365_i64, false),
        (modified_date, 365_i64, false),
    ] {
        let max_ms = period_end_ms.saturating_add(max_days * DAY_MS);
        if let Some(ts_ms) = raw.and_then(parse_date_prefix_ms)
            && !is_vndirect_db_migration_ts_ms(ts_ms)
            && ts_ms >= min_ms
            && ts_ms <= max_ms
        {
            any_auth |= is_auth;
            best_ms = Some(best_ms.map_or(ts_ms, |cur| cur.min(ts_ms)));
        }
    }
    best_ms.map(|ms| (ms, any_auth))
}

fn fiscal_year_and_quarter_for_fye_ms(period_end_ms: i64, fye_month: u8) -> Option<(i32, u8)> {
    let dt = Utc.timestamp_millis_opt(period_end_ms).single()?;
    let eff_fye = if matches!(fye_month, 3 | 6 | 9 | 12) {
        fye_month
    } else {
        12
    };
    let m = dt.month() as u8;
    let fy = if m > eff_fye {
        dt.year() + 1
    } else {
        dt.year()
    };
    let months_since_fye = (i32::from(m) - i32::from(eff_fye)).rem_euclid(12);
    let fq = match months_since_fye {
        1..=3 => 1,
        4..=6 => 2,
        7..=9 => 3,
        _ => 4,
    };
    Some((fy, fq))
}

/// Zero Double-Subtraction YTD Cash-Flow De-cumulation (`1:1` with `Doraemon` & `Yumeko`):
/// - Uses `cash_begin_vnd` (`36000`) & `cash_end_vnd` (`37000`) with `tol = max(10^7 VND, 0.005 * |cash_end(q-1)|)`.
/// - Preserves single-quarter 3M reports untouched (`|cash_begin(q) - cash_end(q-1)| <= tol`).
/// - De-cumulates YTD reports ONLY when `|cash_begin(q) - cash_begin(Q1)| <= tol && |cash_begin(q) - cash_end(q-1)| > tol`.
pub fn decumulate_ytd_cash_flows_for_symbol_rows(rows: &mut [PitThreeStatementQuarterRow]) {
    if rows.len() < 2 {
        return;
    }
    rows.sort_by_key(|r| (r.base.fiscal_year, r.base.fiscal_quarter));
    let eff_fye = rows
        .first()
        .map(|r| {
            if matches!(r.base.fye_month, 3 | 6 | 9 | 12) {
                r.base.fye_month
            } else {
                canonical_vn_fye_month(&r.base.symbol)
            }
        })
        .unwrap_or(12);

    let mut by_fy: BTreeMap<i32, BTreeMap<u8, usize>> = BTreeMap::new();
    for (idx, r) in rows.iter().enumerate() {
        let (fy, fq) = fiscal_year_and_quarter_for_fye_ms(r.base.period_end_ms, eff_fye)
            .unwrap_or((r.base.fiscal_year, r.base.fiscal_quarter));
        by_fy.entry(fy).or_default().insert(fq, idx);
    }

    #[derive(Clone, Copy, Default)]
    struct CfAcc {
        cfo: Option<f64>,
        cfi: Option<f64>,
        cff: Option<f64>,
        net_chg: Option<f64>,
        capex: Option<f64>,
        depr: Option<f64>,
    }

    let read_cf = |x: &PitThreeStatementExtra| CfAcc {
        cfo: x.cfo_vnd,
        cfi: x.cfi_vnd,
        cff: x.cff_vnd,
        net_chg: x.net_cash_change_vnd,
        capex: x.capex_vnd,
        depr: x.depreciation_vnd,
    };

    for q_map in by_fy.values() {
        let cb_q1 = q_map.get(&1).and_then(|&i1| rows[i1].extra.cash_begin_vnd);
        let mut ytd_acc = q_map
            .get(&1)
            .map(|&i1| read_cf(&rows[i1].extra))
            .unwrap_or_default();

        for fq in 2..=4_u8 {
            let (Some(&idx_q), Some(&idx_prev)) = (q_map.get(&fq), q_map.get(&(fq - 1))) else {
                ytd_acc = CfAcc::default();
                continue;
            };
            let cb_q = rows[idx_q].extra.cash_begin_vnd;
            let ce_prev = rows[idx_prev].extra.cash_end_vnd;
            let (Some(cb_val), Some(ce_prev_val)) = (cb_q, ce_prev) else {
                ytd_acc = CfAcc::default();
                continue;
            };
            let tol = (10_000_000.0_f64).max(0.005 * ce_prev_val.abs());
            let cur_cf = read_cf(&rows[idx_q].extra);

            if (cb_val - ce_prev_val).abs() <= tol {
                // Already single-quarter 3M report -> preserve 100%, update running YTD sum
                let add_opt = |a: Option<f64>, b: Option<f64>| match (a, b) {
                    (Some(x), Some(y)) => Some(x + y),
                    _ => None,
                };
                ytd_acc = CfAcc {
                    cfo: add_opt(ytd_acc.cfo, cur_cf.cfo),
                    cfi: add_opt(ytd_acc.cfi, cur_cf.cfi),
                    cff: add_opt(ytd_acc.cff, cur_cf.cff),
                    net_chg: add_opt(ytd_acc.net_chg, cur_cf.net_chg),
                    capex: add_opt(ytd_acc.capex, cur_cf.capex),
                    depr: add_opt(ytd_acc.depr, cur_cf.depr),
                };
            } else if let Some(cb1_val) = cb_q1
                && (cb_val - cb1_val).abs() <= tol
                && (cb_val - ce_prev_val).abs() > tol
            {
                // Cumulative YTD report -> CF_single(q) = CF_ytd(q) - CF_ytd(q-1)
                let ex_mut = &mut rows[idx_q].extra;
                if let (Some(cur), Some(prev)) = (cur_cf.cfo, ytd_acc.cfo) {
                    ex_mut.cfo_vnd = Some(cur - prev);
                }
                if let (Some(cur), Some(prev)) = (cur_cf.cfi, ytd_acc.cfi) {
                    ex_mut.cfi_vnd = Some(cur - prev);
                }
                if let (Some(cur), Some(prev)) = (cur_cf.cff, ytd_acc.cff) {
                    ex_mut.cff_vnd = Some(cur - prev);
                }
                if let (Some(cur), Some(prev)) = (cur_cf.net_chg, ytd_acc.net_chg) {
                    ex_mut.net_cash_change_vnd = Some(cur - prev);
                }
                if let (Some(cur), Some(prev)) = (cur_cf.capex, ytd_acc.capex) {
                    ex_mut.capex_vnd = Some((cur - prev).max(0.0));
                }
                if let (Some(cur), Some(prev)) = (cur_cf.depr, ytd_acc.depr) {
                    ex_mut.depreciation_vnd = Some((cur - prev).max(0.0));
                }
                ytd_acc = cur_cf;
            } else {
                ytd_acc = CfAcc::default();
            }
        }
    }
}

fn enrich_bank_ttm_nim_on_quarter_map(q_map: &mut BTreeMap<(i32, u8), PitThreeStatementExtra>) {
    let timeline: Vec<_> = q_map
        .iter()
        .map(|(&(fy, fq), ex)| {
            (
                (fy, fq),
                fy * 4 + (i32::from(fq) - 1),
                ex.bank_nii_vnd,
                ex.total_assets_vnd,
            )
        })
        .collect();
    for i in 0..timeline.len() {
        if timeline[i].2.is_none() {
            continue;
        }
        let cur_qi = timeline[i].1;
        let mut nii_sum = 0.0_f64;
        let mut nii_cnt = 0usize;
        let mut ta_sum = 0.0_f64;
        let mut ta_cnt = 0usize;
        for k in (0..=i).rev() {
            let diff = cur_qi - timeline[k].1;
            if diff > 4 {
                break;
            }
            if diff <= 3
                && let Some(nii) = timeline[k].2
                && nii.is_finite()
            {
                nii_sum += nii;
                nii_cnt += 1;
            }
            if let Some(ta) = timeline[k].3
                && ta.is_finite()
                && ta > 0.0
            {
                ta_sum += ta;
                ta_cnt += 1;
            }
        }
        if nii_cnt == 4 && ta_cnt >= 2 {
            let avg_ta = ta_sum / (ta_cnt as f64);
            if avg_ta > 0.0 {
                let nim_val =
                    (((nii_sum / avg_ta) * 100.0).clamp(-10.0, 25.0) * 100.0).round() / 100.0;
                if let Some(ex_mut) = q_map.get_mut(&timeline[i].0) {
                    let mut obj = ex_mut
                        .note_metrics_json
                        .as_deref()
                        .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
                        .and_then(|v| v.as_object().cloned())
                        .unwrap_or_default();
                    if !obj.contains_key("nim_pct") && !obj.contains_key("nim") {
                        obj.insert("nim".to_owned(), serde_json::json!(nim_val));
                        obj.insert("nim_pct".to_owned(), serde_json::json!(nim_val));
                        ex_mut.note_metrics_json =
                            serde_json::to_string(&serde_json::Value::Object(obj)).ok();
                    }
                }
            }
        }
    }
}

fn enrich_bank_ttm_nim_in_note_metrics(rows: &mut [PitThreeStatementQuarterRow]) {
    rows.sort_by_key(|r| (r.base.fiscal_year, r.base.fiscal_quarter));
    let mut q_map: BTreeMap<(i32, u8), PitThreeStatementExtra> = rows
        .iter()
        .map(|r| ((r.base.fiscal_year, r.base.fiscal_quarter), r.extra.clone()))
        .collect();
    enrich_bank_ttm_nim_on_quarter_map(&mut q_map);
    for r in rows.iter_mut() {
        if let Some(ex) = q_map.remove(&(r.base.fiscal_year, r.base.fiscal_quarter)) {
            r.extra = ex;
        }
    }
}

/// Safe YoY growth percentage (`[-200%, +500%]`) with strict guards against:
/// 1. Negative-by-negative division (`-10B -> -50B = +400%` bug),
/// 2. Still-losing-money false growth (`-50B -> -10B = +80%` bug),
/// 3. Negative-or-zero prior-year turnaround division (`-10B -> +0.5B`),
/// 4. Micro-base breakeven distortion (`+1 VND -> +50 VND = +4,900%`).
#[inline]
#[must_use]
pub fn safe_pit_yoy_growth_pct(prev: f64, curr: f64, positive_base_floor: f64) -> Option<f64> {
    if !prev.is_finite() || !curr.is_finite() {
        return None;
    }
    let floor = positive_base_floor.max(1e-6);
    if curr <= 0.0 {
        if prev > 0.0 {
            let pct = ((curr - prev) / prev.max(floor)) * 100.0;
            return Some(pct.clamp(-200.0, -0.01));
        }
        if prev < 0.0 && curr < prev {
            let pct = ((curr - prev) / prev.abs().max(floor)) * 100.0;
            return Some(pct.clamp(-200.0, -0.01));
        }
        return None;
    }
    // `curr > 0.0`:
    if prev <= 0.0 {
        return None;
    }
    if curr >= prev {
        let denom = prev.max(floor);
        Some((((curr - prev) / denom) * 100.0).clamp(0.0, 500.0))
    } else {
        Some((((curr - prev) / prev) * 100.0).clamp(-200.0, 0.0))
    }
}

/// Computes `IAS-33 / VAS-30` equity-conserving `EPS TTM`, `EPS YoY %`, `TTM ROE %`, `Net Profit YoY %`,
/// and `External Dilution %` across a single symbol's sorted quarterly timeline.
#[must_use]
pub fn compute_ias33_pit_metrics_for_symbol(
    mut rows: Vec<EnrichedPitQuarterRow>,
) -> Vec<EnrichedPitQuarterRow> {
    if rows.is_empty() {
        return rows;
    }
    rows.sort_by_key(|r| (r.fiscal_year, r.fiscal_quarter));
    rows.dedup_by_key(|r| (r.fiscal_year, r.fiscal_quarter));

    let n = rows.len();
    let q_indices: Vec<i32> = rows
        .iter()
        .map(|r| r.fiscal_year * 4 + (i32::from(r.fiscal_quarter) - 1))
        .collect();
    let eff_npats: Vec<Option<f64>> = rows
        .iter()
        .map(|r| r.npat_parent_vnd.or(r.npat_total_vnd))
        .collect();

    for i in 0..n {
        let cur_qi = q_indices[i];
        let eff_fye = if matches!(rows[i].fye_month, 3 | 6 | 9 | 12) {
            rows[i].fye_month
        } else {
            canonical_vn_fye_month(&rows[i].symbol)
        };
        rows[i].fye_month = eff_fye;
        let is_auth = rows[i].source.contains("vietcap");
        rows[i].public_visible_ts_ms = compute_pit_public_visible_ts_ms_with_fye_and_auth(
            rows[i].period_end_ms,
            rows[i].fiscal_quarter,
            eff_fye,
            rows[i].published_at_ms,
            is_auth,
        );
        rows[i].eps_ttm = None;
        rows[i].eps_yoy_pct = None;
        rows[i].roe_pct = None;
        rows[i].net_profit_yoy_pct = None;
        rows[i].dilution_pct = None;

        // 1. Trailing 4-quarter (`TTM`) EPS & ROE (strictly requiring 4 contiguous quarters)
        let mut ttm_sum = 0.0_f64;
        let mut ttm_cnt = 0_usize;
        let mut eq_pos_sum = 0.0_f64;
        let mut eq_pos_cnt = 0_usize;
        for k in (0..=i).rev() {
            let diff = cur_qi - q_indices[k];
            if diff > 4 {
                break;
            }
            if diff <= 3
                && let Some(np) = eff_npats[k]
                && np.is_finite()
            {
                ttm_sum += np;
                ttm_cnt += 1;
            }
            if let Some(eq) = rows[k].equity_vnd
                && eq.is_finite()
                && eq > 0.0
            {
                eq_pos_sum += eq;
                eq_pos_cnt += 1;
            }
        }

        if ttm_cnt == 4 {
            let c_t_pos = rows[i].charter_capital_vnd.filter(|&c| c > 1_000_000.0);
            if let Some(c_t) = c_t_pos {
                let shares_t = c_t / 10_000.0;
                rows[i].eps_ttm = Some(ttm_sum / shares_t);
            }
            if let Some(eq_now) = rows[i].equity_vnd {
                if eq_now <= 0.0 {
                    // Balance-sheet insolvent (`E_t <= 0`): NEVER allow `-loss / -equity` positive ROE!
                    rows[i].roe_pct = if ttm_sum <= 0.0 { Some(-100.0) } else { None };
                } else if eq_pos_cnt > 0 {
                    let avg_eq = eq_pos_sum / (eq_pos_cnt as f64);
                    // Accumulated-deficit / post-insolvency guard: when `ttm_sum > 0` on an enterprise
                    // whose Book Equity was eroded below Par Charter Capital (`avg_eq < C_t` due to
                    // accumulated losses, e.g. `VC9` or `HVN` post-recapitalization), bound the ROE
                    // denominator below by `C_t` so wiped-out equity never fabricates fake super-ROE!
                    let eff_denom = if ttm_sum > 0.0
                        && let Some(c_t) = c_t_pos
                    {
                        avg_eq.max(c_t)
                    } else {
                        avg_eq
                    };
                    if eff_denom > 1_000_000.0 {
                        rows[i].roe_pct =
                            Some(((ttm_sum / eff_denom) * 100.0).clamp(-200.0, 200.0));
                    }
                }
            }
        }

        // 2. YoY (`cur_qi - 4`) IAS-33 / VAS-30 Equity-Conserving EPS YoY & Net Profit YoY
        let target_prev_qi = cur_qi - 4;
        let prev_idx_opt = q_indices[..i].binary_search(&target_prev_qi).ok();
        let Some(prev_idx) = prev_idx_opt else {
            continue;
        };
        let (Some(npat_curr), Some(npat_prev)) = (eff_npats[i], eff_npats[prev_idx]) else {
            continue;
        };

        let eq_curr_pos = rows[i].equity_vnd.unwrap_or(0.0).max(0.0);
        let eq_prev_pos = rows[prev_idx].equity_vnd.unwrap_or(0.0).max(0.0);
        // Micro-base breakeven floor (`0.3%` quarterly = `1.2%` annualized of prior equity) prevents
        // `+1 VND -> +50 VND = +4,900%` distortion while keeping normal profits (`>= 1.2%` ROE) exact.
        let norm_profit_floor = (eq_prev_pos * 0.003).max(50_000_000.0);
        rows[i].net_profit_yoy_pct =
            safe_pit_yoy_growth_pct(npat_prev, npat_curr, norm_profit_floor);

        // Cumulative 4Q retained profit proxy across `(cur_qi - 3 ..= cur_qi)`
        let mut cum4_sum = 0.0_f64;
        let mut cum4_cnt = 0_usize;
        for k in (prev_idx + 1)..=i {
            if cur_qi - q_indices[k] <= 3
                && let Some(np) = eff_npats[k]
                && np.is_finite()
            {
                cum4_sum += np;
                cum4_cnt += 1;
            }
        }
        let est_cum_profit_4q = if cum4_cnt > 0 {
            cum4_sum * (4.0 / (cum4_cnt as f64))
        } else {
            0.0
        };

        if let (Some(c_t), Some(c_prev)) = (
            rows[i].charter_capital_vnd,
            rows[prev_idx].charter_capital_vnd,
        ) && c_t > 1_000_000.0
            && c_prev > 1_000_000.0
        {
            let (c_prev_ias33, dil_pct) = if c_t > c_prev {
                let delta_c = c_t - c_prev;
                let apic_t = rows[i].share_premium_vnd.unwrap_or(0.0).max(0.0);
                let apic_prev = rows[prev_idx].share_premium_vnd.unwrap_or(0.0).max(0.0);
                let delta_apic_pos = (apic_t - apic_prev).max(0.0);
                let delta_k = ((c_t + apic_t) - (c_prev + apic_prev)).max(0.0);
                let delta_e_ext = match (rows[i].equity_vnd, rows[prev_idx].equity_vnd) {
                    (Some(et), Some(ep)) => ((et - ep) - est_cum_profit_4q).max(0.0),
                    _ => delta_apic_pos,
                };
                let ext_inflow = delta_k.min(delta_e_ext.max(delta_apic_pos));
                let dilutive_c = delta_c.min(ext_inflow);
                let adj_c_prev = (c_t - dilutive_c).clamp(c_prev, c_t);
                let dp = (dilutive_c / c_prev) * 100.0;
                (adj_c_prev, dp)
            } else {
                (c_prev, 0.0)
            };

            rows[i].dilution_pct = Some(dil_pct);
            let shares_t = c_t / 10_000.0;
            let shares_prev_ias33 = c_prev_ias33 / 10_000.0;
            let eps_q_curr = npat_curr / shares_t;
            let eps_q_prev = npat_prev / shares_prev_ias33;
            // Exact per-share scaling of `norm_profit_floor` guarantees `eps_yoy_pct == net_profit_yoy_pct`
            // whenever `dil_pct == 0.0` (0% phantom floor gap!).
            let bvps_floor = norm_profit_floor / shares_prev_ias33.max(1.0);
            rows[i].eps_yoy_pct = safe_pit_yoy_growth_pct(eps_q_prev, eps_q_curr, bvps_floor);
        } else if eq_curr_pos > 1_000_000.0 && eq_prev_pos > 1_000_000.0 {
            // Fallback when Charter Capital (`14110`) is absent (e.g. CafeF-only gap-fill):
            let delta_e_ext = ((eq_curr_pos - eq_prev_pos) - est_cum_profit_4q).max(0.0);
            let dil_ratio = (delta_e_ext / eq_prev_pos).clamp(0.0, 3.0);
            rows[i].dilution_pct = Some(dil_ratio * 100.0);
            let adj_npat_curr = npat_curr / (1.0 + dil_ratio);
            rows[i].eps_yoy_pct =
                safe_pit_yoy_growth_pct(npat_prev, adj_npat_curr, norm_profit_floor);
        } else {
            rows[i].dilution_pct = Some(0.0);
            rows[i].eps_yoy_pct = rows[i].net_profit_yoy_pct;
        }
    }

    rows
}

// ============================================================================
// Wire DTOs for VNDirect Finfo v4, Vietcap IQ & CafeF FinanceReport.ashx
// ============================================================================

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VndFinfoPageDto<T> {
    #[serde(default)]
    data: Vec<T>,
    #[serde(default)]
    total_pages: Option<usize>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VndFinancialStatementRowDto {
    code: String,
    item_code: f64,
    model_type: f64,
    numeric_value: Option<f64>,
    fiscal_date: String,
    #[serde(default)]
    public_date: Option<String>,
    created_date: Option<String>,
    modified_date: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VndIndustryClassificationRowDto {
    #[serde(default)]
    industry_code: Option<serde_json::Value>,
    #[serde(default)]
    industry_level: Option<serde_json::Value>,
    #[serde(default)]
    vietnamese_name: Option<String>,
    #[serde(default)]
    english_name: Option<String>,
    #[serde(default)]
    code_list: Option<String>,
    #[serde(default)]
    code: Option<String>,
}

/// Canonical 27 Vietnam listed/UPCOM commercial banks receiving mandatory 4-metric Vietcap `NOTE`
/// (`casa_pct`, `npl_pct`, `llr_pct`, `nim_pct`) enrichment.
pub const CANONICAL_VN_27_COMMERCIAL_BANKS: &[&str] = &[
    "VCB", "BID", "CTG", "TCB", "MBB", "ACB", "VPB", "STB", "HDB", "VIB", "TPB", "SHB", "LPB",
    "MSB", "OCB", "EIB", "NAB", "SSB", "BVB", "KLB", "VAB", "VBB", "BAB", "NVB", "ABB", "PGB",
    "SGB",
];

fn parse_vnd_industry_classification_rows(
    rows: &[VndIndustryClassificationRowDto],
) -> HashMap<String, (String, String)> {
    let mut best_by_sym: HashMap<String, (i64, String, String)> = HashMap::new();
    for row in rows {
        let level = match row.industry_level.as_ref() {
            Some(serde_json::Value::Number(n)) => n.as_i64().or_else(|| {
                n.as_f64()
                    .filter(|x| x.is_finite())
                    .map(|x| x.round() as i64)
            }),
            Some(serde_json::Value::String(s)) => s
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|x| x.is_finite())
                .map(|x| x.round() as i64),
            _ => None,
        }
        .unwrap_or(0);
        // Anti-`8000` Trap: Level-1 `"8000"` ("Tài chính") groups Banks (`83xx`) together with
        // Real Estate (`86xx`: VIC, VHM, NVL, DIG, DXG)! Strictly enforce `industryLevel >= 2`.
        if level < 2 {
            continue;
        }
        let icb_code = match row.industry_code.as_ref() {
            Some(serde_json::Value::String(s)) => s.trim().to_owned(),
            Some(serde_json::Value::Number(n)) => {
                if let Some(i) = n.as_i64() {
                    i.to_string()
                } else if let Some(f) = n.as_f64().filter(|x| x.is_finite()) {
                    (f.round() as i64).to_string()
                } else {
                    String::new()
                }
            }
            _ => String::new(),
        };
        if icb_code.is_empty() || icb_code == "8000" {
            continue;
        }
        let icb_name = row
            .vietnamese_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                row.english_name
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or("")
            .to_owned();

        let mut row_syms: Vec<&str> = Vec::new();
        if let Some(cl) = row.code_list.as_deref() {
            for tok in cl.split(',') {
                let t = tok.trim();
                if !t.is_empty() {
                    row_syms.push(t);
                }
            }
        }
        if let Some(c) = row.code.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            row_syms.push(c);
        }

        for raw_sym in row_syms {
            let sym = raw_sym.to_ascii_uppercase();
            if is_etf_or_non_equity_code(&sym) {
                continue;
            }
            let should_replace = best_by_sym
                .get(&sym)
                .is_none_or(|(prev_lvl, _, _)| level >= *prev_lvl);
            if should_replace {
                best_by_sym.insert(sym, (level, icb_code.clone(), icb_name.clone()));
            }
        }
    }
    best_by_sym
        .into_iter()
        .map(|(sym, (_, code, name))| (sym, (code, name)))
        .collect()
}

/// Fetches VNDirect `/v4/industry_classification?size=5000`, strictly discarding Level-1 (`8000`)
/// and resolving each Vietnamese equity to its most specific Level-4 (`> L3 > L2`) ICB code and name.
pub async fn fetch_vndirect_icb_classification_map(
    client: &reqwest::Client,
) -> Result<HashMap<String, (String, String)>> {
    let page = get_json_with_retry::<VndFinfoPageDto<VndIndustryClassificationRowDto>>(
        client,
        "https://api-finfo.vndirect.com.vn/v4/industry_classification?size=5000",
        None,
        3,
    )
    .await?;
    Ok(parse_vnd_industry_classification_rows(&page.data))
}

/// Convenience wrapper creating a transient HTTP client to fetch `/v4/industry_classification`.
pub async fn fetch_vndirect_icb_classification_map_default()
-> Result<HashMap<String, (String, String)>> {
    let client = build_http_client()?;
    fetch_vndirect_icb_classification_map(&client).await
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VndStockMetaDto {
    code: String,
    floor: Option<String>,
    #[serde(
        default,
        alias = "industryCode",
        alias = "icbCodeLv4",
        alias = "icbCodeLv2",
        alias = "icb_code"
    )]
    icb_code: Option<String>,
    #[serde(
        default,
        alias = "industryName",
        alias = "icbNameVi",
        alias = "vietnameseName",
        alias = "icb_name"
    )]
    icb_name: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VietcapEnvelopeDto {
    data: Option<VietcapDataDto>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VietcapDataDto {
    #[serde(default)]
    quarters: Vec<serde_json::Map<String, serde_json::Value>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct CafeFReportEnvelopeDto {
    data: Option<CafeFReportDataDto>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct CafeFReportDataDto {
    #[serde(default)]
    value: Vec<CafeFQuarterDto>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct CafeFQuarterDto {
    year: Option<i32>,
    quater: Option<i32>,
    #[serde(default)]
    value: Vec<CafeFMetricDto>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct CafeFMetricDto {
    code: Option<String>,
    value: Option<f64>,
}

fn build_http_client() -> Result<reqwest::Client> {
    crate::ensure_rustls_crypto_provider();
    reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) SumiPitBctcSync/3.3")
        .timeout(Duration::from_secs(25))
        .connect_timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| DataError::Provider(format!("reqwest client build failed: {e}")))
}

async fn get_json_with_retry<T: serde::de::DeserializeOwned>(
    client: &reqwest::Client,
    url: &str,
    referer: Option<&str>,
    max_attempts: usize,
) -> Result<T> {
    let mut last_err = String::new();
    for attempt in 1..=max_attempts.max(1) {
        let mut req = client.get(url).header("Accept-Encoding", "identity");
        if let Some(r) = referer {
            req = req.header("Referer", r);
        }
        match req.send().await {
            Ok(resp) if resp.status().is_success() => match resp.json::<T>().await {
                Ok(parsed) => return Ok(parsed),
                Err(e) => {
                    last_err = format!("JSON decode error on {url}: {e}");
                }
            },
            Ok(resp) => {
                last_err = format!("HTTP {} on {url}", resp.status());
            }
            Err(e) => {
                last_err = format!("network error on {url}: {e}");
            }
        }
        if attempt < max_attempts {
            tokio::time::sleep(Duration::from_millis(250 * (attempt as u64))).await;
        }
    }
    Err(DataError::Provider(last_err))
}

fn parse_fiscal_year_quarter(fiscal_date: &str) -> Option<(i32, u8, i64)> {
    let ts_ms = parse_date_prefix_ms(fiscal_date)?;
    let dt = Utc.timestamp_millis_opt(ts_ms).single()?;
    let m = dt.month();
    let q = match m {
        1..=3 => 1,
        4..=6 => 2,
        7..=9 => 3,
        _ => 4,
    };
    Some((dt.year(), q, ts_ms))
}

/// Fetches `2005 → 2026` Point-in-Time quarterly financial statements from VNDirect Finfo v4 +
/// Vietcap IQ + CafeF `FinanceReport.ashx`, freezes an immutable `CSV + SHA-256 manifest.json`,
/// and hydrates `symbol_pit_quarterly_fundamentals` in `store`.
pub async fn sync_pit_bctc_online(
    store: &SqliteMarketStore,
    cfg: &PitBctcSyncConfig,
) -> Result<PitBctcSyncSummary> {
    let client = build_http_client()?;

    // 0. Ensure any existing v3.3.0 PIT rows in `store` lacking raw VAS lookback columns are enriched
    //    from bundled `vn_pit_quarterly_bctc_2005_2026.csv` before loading the `>= 8`-quarter SQLite anchor.
    if store.count_pit_quarterly_fundamentals().unwrap_or(0) >= 1_000
        && store.count_pit_fundamentals_with_raw_vas().unwrap_or(0) == 0
        && let Some(bundled_csv) = crate::eod_sync::discover_bundled_pit_bctc_csv()
    {
        let _ = import_pit_bctc_csv_to_store(&bundled_csv, store);
    }
    let existing_out_csv_by_sym = if cfg.out_csv_path.is_file() {
        parse_full_pit_bctc_csv_grouped(&cfg.out_csv_path).unwrap_or_default()
    } else {
        BTreeMap::new()
    };
    let mut existing_sqlite_by_sym = store
        .load_all_full_pit_quarterly_fundamentals()
        .unwrap_or_default();
    if !existing_out_csv_by_sym.is_empty() {
        for (sym, csv_rows) in &existing_out_csv_by_sym {
            let entry = existing_sqlite_by_sym.entry(sym.clone()).or_default();
            let mut by_q: BTreeMap<(i32, u8), usize> = entry
                .iter()
                .enumerate()
                .map(|(idx, r)| ((r.base.fiscal_year, r.base.fiscal_quarter), idx))
                .collect();
            for cr in csv_rows {
                let qk = (cr.base.fiscal_year, cr.base.fiscal_quarter);
                if let Some(&idx) = by_q.get(&qk) {
                    entry[idx].merge_missing_from(cr);
                } else {
                    by_q.insert(qk, entry.len());
                    entry.push(cr.clone());
                }
            }
            entry.sort_by_key(|r| (r.base.fiscal_year, r.base.fiscal_quarter));
        }
    }
    let sqlite_lookback_ready_syms = existing_sqlite_by_sym
        .values()
        .filter(|rows| {
            rows.iter()
                .filter(|r| {
                    r.base.fiscal_year < cfg.from_year
                        && (r.base.equity_vnd.is_some()
                            || r.base.npat_parent_vnd.is_some()
                            || r.base.npat_total_vnd.is_some())
                })
                .count()
                >= MIN_SQLITE_LOOKBACK_QUARTERS
        })
        .count();
    let fetch_from_year = if sqlite_lookback_ready_syms >= 50 || cfg.from_year <= 2006 {
        cfg.from_year
    } else {
        // Clean-slate fallback: also fetch 2 prior years (`8` quarters) as read-only lookback context
        // so `EPS YoY / ROE TTM / dilution` in `cfg.from_year` can never degrade to `NULL`!
        (cfg.from_year - 2).max(2005)
    };

    // 1. Build `symbol -> exchange` & `bank` map from local SqliteMarketStore + VNDirect `/v4/stocks`
    let mut sym_to_ex: HashMap<String, String> = HashMap::new();
    let mut local_equities: HashSet<String> = HashSet::new();
    let mut bank_symbols: HashSet<String> = HashSet::new();
    if let Ok(hits) = store.search_local_symbols("", None, 5_000) {
        for h in hits {
            let ex = normalize_exchange_alias(&h.exchange);
            let sym = h.symbol.trim().to_ascii_uppercase();
            if matches!(ex.as_str(), "HOSE" | "HNX" | "UPCOM") && !is_etf_or_non_equity_code(&sym) {
                sym_to_ex.insert(sym.clone(), ex);
                local_equities.insert(sym);
            }
        }
    }

    for &b in CANONICAL_VN_27_COMMERCIAL_BANKS {
        bank_symbols.insert(b.to_owned());
    }
    let mut stock_icb_fallback: HashMap<String, (Option<String>, Option<String>)> = HashMap::new();
    if let Ok(stocks_page) = get_json_with_retry::<VndFinfoPageDto<VndStockMetaDto>>(
        &client,
        "https://api-finfo.vndirect.com.vn/v4/stocks?q=type:STOCK~floor:HOSE,HNX,UPCOM&size=5000",
        None,
        3,
    )
    .await
    {
        for s in stocks_page.data {
            let sym = s.code.trim().to_ascii_uppercase();
            if is_etf_or_non_equity_code(&sym) {
                continue;
            }
            if s.icb_code
                .as_deref()
                .is_some_and(|c| c.trim().starts_with("83"))
            {
                bank_symbols.insert(sym.clone());
            }
            if let Some(fl) = s.floor {
                let ex = normalize_exchange_alias(&fl);
                if matches!(ex.as_str(), "HOSE" | "HNX" | "UPCOM") {
                    if s.icb_code.as_ref().is_some_and(|c| !c.trim().is_empty())
                        || s.icb_name.as_ref().is_some_and(|n| !n.trim().is_empty())
                    {
                        stock_icb_fallback.insert(sym.clone(), (s.icb_code, s.icb_name));
                    }
                    // VNDirect `/v4/stocks` is the authoritative current venue (`HOSE:BSR` overrides legacy `UPCOM:BSR`)!
                    sym_to_ex.insert(sym.clone(), ex);
                    local_equities.insert(sym);
                }
            }
        }
    }

    let icb_class_map = fetch_vndirect_icb_classification_map(&client)
        .await
        .unwrap_or_default();
    {
        let mut icb_updates: Vec<(String, String, Option<String>, Option<String>)> = Vec::new();
        for (sym, ex) in &sym_to_ex {
            if let Some((code, name)) = icb_class_map.get(sym) {
                if code.starts_with("83") {
                    bank_symbols.insert(sym.clone());
                }
                icb_updates.push((
                    ex.clone(),
                    sym.clone(),
                    Some(code.clone()),
                    (!name.is_empty()).then(|| name.clone()),
                ));
            } else if let Some((c_opt, n_opt)) = stock_icb_fallback.get(sym) {
                icb_updates.push((ex.clone(), sym.clone(), c_opt.clone(), n_opt.clone()));
            }
        }
        if !icb_updates.is_empty() {
            let _ = store.enrich_vn_symbols_icb_metadata(&icb_updates);
        }
    }

    // 2. Canonical VN FYE calendar takes absolute priority over VNDirect's normalized `YYYY-12-31` `reportType:ANNUAL`!
    let mut fye_by_sym: HashMap<String, u8> = HashMap::new();
    if let Ok(ann_page) = get_json_with_retry::<VndFinfoPageDto<VndFinancialStatementRowDto>>(
        &client,
        &format!(
            "https://api-finfo.vndirect.com.vn/v4/financial_statements?q=reportType:ANNUAL~itemCode:14000~fiscalDate:gte:{}-01-01&size=10000",
            fetch_from_year
        ),
        None,
        3,
    )
    .await
    {
        for r in ann_page.data {
            let sym = r.code.trim().to_ascii_uppercase();
            if canonical_vn_fye_month(&sym) != 12 || sym == "QNS" {
                continue;
            }
            if let Some((_, q, _)) = parse_fiscal_year_quarter(&r.fiscal_date) {
                let m = q * 3;
                if matches!(m, 3 | 6 | 9) {
                    fye_by_sym.insert(sym, m);
                }
            }
        }
    }

    // 3. Bulk-fetch all quarterly slices (`fetch_from_year..=to_year`, 4 quarters/year × 8 Shards `< 5,000` rows/request)
    let mut shard_tasks = Vec::new();
    for yr in fetch_from_year..=cfg.to_year {
        for q in 1..=4_u8 {
            for shard_codes in VNDIRECT_BULK_SHARDS {
                shard_tasks.push((yr, q, *shard_codes));
            }
        }
    }

    info!(
        fetch_from_year,
        from_year = cfg.from_year,
        to_year = cfg.to_year,
        sqlite_lookback_ready_syms,
        shard_requests = shard_tasks.len(),
        "fetching VNDirect Finfo v4 8-shard bulk quarterly 3-statement BCTC slices"
    );

    let mut cells: BTreeMap<(String, i32, u8), RawStatementCell> = BTreeMap::new();
    let chunk_sz = cfg.concurrency.clamp(1, 8);
    for chunk in shard_tasks.chunks(chunk_sz) {
        let mut handles = Vec::with_capacity(chunk.len());
        for &(yr, q, shard_codes) in chunk {
            let cli = client.clone();
            let codes_csv = shard_codes
                .iter()
                .map(i32::to_string)
                .collect::<Vec<_>>()
                .join(",");
            handles.push(tokio::spawn(async move {
                let (sy, sm, sd) = quarter_start_ymd(yr, q);
                let (ey, em, ed) = quarter_end_ymd(yr, q);
                let mut all_rows = Vec::new();
                let mut page = 1_usize;
                let mut latched_total_pages = 1_usize;
                loop {
                    let url = format!(
                        "https://api-finfo.vndirect.com.vn/v4/financial_statements?q=reportType:QUARTER~modelType:1,2,3,11,12,13,89,90,91,101,102,103,111,112,113,201,202,203,411,412,413~fiscalDate:gte:{sy:04}-{sm:02}-{sd:02}~fiscalDate:lte:{ey:04}-{em:02}-{ed:02}~itemCode:{codes_csv}&size=5000&page={page}"
                    );
                    let parsed: VndFinfoPageDto<VndFinancialStatementRowDto> =
                        get_json_with_retry(&cli, &url, None, 3).await?;
                    if page == 1 {
                        latched_total_pages = parsed.total_pages.unwrap_or(1).max(1);
                    } else if let Some(tp) = parsed.total_pages.filter(|&tp| tp > 0) {
                        latched_total_pages = tp;
                    }
                    let page_empty = parsed.data.is_empty();
                    all_rows.extend(parsed.data);
                    if page_empty || page >= latched_total_pages || page >= 3 {
                        break;
                    }
                    page += 1;
                }
                Ok::<Vec<VndFinancialStatementRowDto>, DataError>(all_rows)
            }));
        }

        for h in handles {
            let rows = h
                .await
                .map_err(|e| DataError::Provider(format!("VNDirect task join error: {e}")))??;
            for r in rows {
                let Some(raw_val) = r.numeric_value.filter(|v| v.is_finite()) else {
                    continue;
                };
                let sym = r.code.trim().to_ascii_uppercase();
                if is_etf_or_non_equity_code(&sym) {
                    continue;
                }
                let item_code = r.item_code.round() as i32;
                let model_type = r.model_type.round() as i32;
                let Some((stmt_kind, model_prio, item_prio, norm_abs)) =
                    classify_vndirect_consolidated_item(model_type, item_code)
                else {
                    continue;
                };
                let val = if norm_abs { raw_val.abs() } else { raw_val };
                let Some((fy, fq, period_end_ms)) = parse_fiscal_year_quarter(&r.fiscal_date)
                else {
                    continue;
                };
                if fy < fetch_from_year || fy > cfg.to_year {
                    continue;
                }
                let ex = sym_to_ex
                    .get(&sym)
                    .cloned()
                    .unwrap_or_else(|| "UPCOM".to_owned());
                let canon_fye = canonical_vn_fye_month(&sym);
                let fye = if canon_fye != 12 {
                    canon_fye
                } else {
                    fye_by_sym.get(&sym).copied().unwrap_or(12)
                };
                let pub_info = sanitize_vndirect_published_ms(
                    period_end_ms,
                    r.public_date.as_deref(),
                    r.created_date.as_deref(),
                    r.modified_date.as_deref(),
                );
                let pub_ms = pub_info.map(|(ms, _)| ms);
                let pub_is_auth = pub_info.is_some_and(|(_, auth)| auth);

                let entry =
                    cells
                        .entry((sym.clone(), fy, fq))
                        .or_insert_with(|| RawStatementCell {
                            exchange: ex,
                            symbol: sym,
                            fiscal_year: fy,
                            fiscal_quarter: fq,
                            fye_month: fye,
                            period_end_ms,
                            published_at_ms: pub_ms,
                            is_authenticated_public_date: pub_is_auth,
                            source: "vndirect_finfo_v4".to_owned(),
                            ..RawStatementCell::default()
                        });
                entry.period_end_ms = entry.period_end_ms.max(period_end_ms);
                entry.is_authenticated_public_date |= pub_is_auth;
                entry.published_at_ms = merge_earliest_valid_published_ms(
                    entry.period_end_ms,
                    entry.published_at_ms,
                    pub_ms,
                );
                apply_vndirect_cell_item(entry, stmt_kind, model_prio, item_prio, item_code, val);
            }
        }
    }

    // 4. Targeted Vietcap IQ (`BALANCE_SHEET`, `INCOME_STATEMENT`, `CASH_FLOW`, `NOTE`) + CafeF gap-fill
    if cfg.enable_targeted_gap_fill && !local_equities.is_empty() {
        let mut q_cnt_by_sym: HashMap<String, usize> = HashMap::new();
        let mut missing_recent_cf_syms: Vec<String> = Vec::new();
        let mut missing_recent_cf_set: HashSet<String> = HashSet::new();
        for ((sym, _, _), cell) in &cells {
            *q_cnt_by_sym.entry(sym.clone()).or_default() += 1;
            if cell.extra.bank_nii_vnd.is_some() {
                bank_symbols.insert(sym.clone());
            }
        }
        for ((sym, fy, _), cell) in &cells {
            if *fy >= cfg.to_year - 2
                && !bank_symbols.contains(sym)
                && cell.extra.total_assets_vnd.is_some()
                && cell.extra.cfo_vnd.is_none()
                && cell.extra.cash_end_vnd.is_none()
                && missing_recent_cf_set.insert(sym.clone())
            {
                missing_recent_cf_syms.push(sym.clone());
            }
        }
        missing_recent_cf_syms.sort();

        let mut gap_candidates: Vec<String> = Vec::new();
        // Priority 0: ALL `ICB 83xx` + all `27` commercial banks + `bank_nii_vnd.is_some()` credit institutions
        // (never truncated by `cfg.max_gap_fill_symbols`!) for Vietcap `BALANCE_SHEET` + `NOTE` enrichment.
        let mut priority_banks: Vec<String> = bank_symbols.iter().cloned().collect();
        priority_banks.sort();
        for s in priority_banks {
            if !gap_candidates.contains(&s) {
                gap_candidates.push(s);
            }
        }
        // Priority 1: Canonical non-Dec FYE tickers + full `QMV60` active universe
        let mut priority_leaders: Vec<String> = [
            "HSG", "SBT", "GLT", "IDV", "APC", "DL1", "SLS", "LSS", "CBS", "BHS", "SEC", "KTS",
            "DGW", "VRE", "TV2", "FPT", "SSI", "HPG", "MWG", "DGC", "PNJ", "VND", "HVN", "DIG",
            "DXG", "NVL", "BSR", "ACV", "VGI", "PVS",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        for qsym in sumi_core::scanner::qmv_universe::QMV60_SYMBOLS {
            let s = qsym.trim().to_ascii_uppercase();
            if !priority_leaders.contains(&s) {
                priority_leaders.push(s);
            }
        }
        for s in priority_leaders {
            if local_equities.contains(&s) && !gap_candidates.contains(&s) {
                gap_candidates.push(s);
            }
        }
        // Priority 2: Any non-bank equity missing Cash-Flow columns in recent quarters (`fy >= to_year - 2`, e.g. DGW/VRE/TV2 2026Q1)
        for s in missing_recent_cf_syms {
            if !gap_candidates.contains(&s) {
                gap_candidates.push(s);
            }
        }
        // Priority 3: Low-coverage UPCOM/HNX tail (`< 12` quarters)
        let mut low_cov_tail: Vec<String> = local_equities
            .iter()
            .filter(|s| q_cnt_by_sym.get(*s).copied().unwrap_or(0) < 12)
            .cloned()
            .collect();
        low_cov_tail.sort();
        for s in low_cov_tail {
            if !gap_candidates.contains(&s) {
                gap_candidates.push(s);
            }
        }
        gap_candidates.truncate(cfg.max_gap_fill_symbols.max(bank_symbols.len()));

        info!(
            candidates = gap_candidates.len(),
            banks = bank_symbols.len(),
            "running targeted Vietcap IQ 3-statement + NOTE & CafeF FinanceReport.ashx enrichment"
        );

        for chunk in gap_candidates.chunks(cfg.concurrency.clamp(1, 6)) {
            let mut handles = Vec::with_capacity(chunk.len());
            for sym in chunk {
                let cli = client.clone();
                let s = sym.clone();
                let need_cafef = q_cnt_by_sym.get(&s).copied().unwrap_or(0) == 0;
                let is_bank = bank_symbols.contains(&s);
                let end_yr = cfg.to_year.max(2026);
                handles.push(tokio::spawn(async move {
                    let bs_url = format!(
                        "https://iq.vietcap.com.vn/api/iq-insight-service/v1/company/{s}/financial-statement?section=BALANCE_SHEET"
                    );
                    let is_url = format!(
                        "https://iq.vietcap.com.vn/api/iq-insight-service/v1/company/{s}/financial-statement?section=INCOME_STATEMENT"
                    );
                    let cf_url = format!(
                        "https://iq.vietcap.com.vn/api/iq-insight-service/v1/company/{s}/financial-statement?section=CASH_FLOW"
                    );
                    let vcap_bs = get_json_with_retry::<VietcapEnvelopeDto>(
                        &cli,
                        &bs_url,
                        Some("https://trading.vietcap.com.vn/"),
                        2,
                    )
                    .await
                    .ok();
                    let vcap_is = get_json_with_retry::<VietcapEnvelopeDto>(
                        &cli,
                        &is_url,
                        Some("https://trading.vietcap.com.vn/"),
                        2,
                    )
                    .await
                    .ok();
                    let vcap_cf = get_json_with_retry::<VietcapEnvelopeDto>(
                        &cli,
                        &cf_url,
                        Some("https://trading.vietcap.com.vn/"),
                        2,
                    )
                    .await
                    .ok();
                    let vcap_note = if is_bank {
                        let note_url = format!(
                            "https://iq.vietcap.com.vn/api/iq-insight-service/v1/company/{s}/financial-statement?section=NOTE"
                        );
                        get_json_with_retry::<VietcapEnvelopeDto>(
                            &cli,
                            &note_url,
                            Some("https://trading.vietcap.com.vn/"),
                            2,
                        )
                        .await
                        .ok()
                    } else {
                        None
                    };

                    let (cafef_is, cafef_bs) = if need_cafef {
                        let cf_is_url = format!(
                            "https://cafef.vn/du-lieu/Ajax/PageNew/FinanceReport.ashx?Type=1&Symbol={s}&TotalRow=96&EndDate=4-{end_yr}&ReportType=QUY&Sort=DESC"
                        );
                        let cf_bs_url = format!(
                            "https://cafef.vn/du-lieu/Ajax/PageNew/FinanceReport.ashx?Type=2&Symbol={s}&TotalRow=96&EndDate=4-{end_yr}&ReportType=QUY&Sort=DESC"
                        );
                        (
                            get_json_with_retry::<CafeFReportEnvelopeDto>(&cli, &cf_is_url, None, 2)
                                .await
                                .ok(),
                            get_json_with_retry::<CafeFReportEnvelopeDto>(&cli, &cf_bs_url, None, 2)
                                .await
                                .ok(),
                        )
                    } else {
                        (None, None)
                    };
                    (s, vcap_bs, vcap_is, vcap_cf, vcap_note, cafef_is, cafef_bs)
                }));
            }

            for h in handles {
                let Ok((sym, vcap_bs, vcap_is, vcap_cf, vcap_note, cafef_is, cafef_bs)) = h.await
                else {
                    continue;
                };
                let ex = sym_to_ex
                    .get(&sym)
                    .cloned()
                    .unwrap_or_else(|| "UPCOM".to_owned());
                let canon_fye = canonical_vn_fye_month(&sym);
                let fye = if canon_fye != 12 {
                    canon_fye
                } else {
                    fye_by_sym.get(&sym).copied().unwrap_or(12)
                };

                let mut apply_vietcap_section =
                    |quarters: Vec<serde_json::Map<String, serde_json::Value>>, section: &str| {
                        for qm in quarters {
                            let Some(fy) = qm
                                .get("yearReport")
                                .and_then(|v| {
                                    v.as_i64().or_else(|| {
                                        v.as_f64()
                                            .filter(|x| x.is_finite())
                                            .map(|x| x.round() as i64)
                                    })
                                })
                                .map(|v| v as i32)
                            else {
                                continue;
                            };
                            let Some(fq) = qm
                                .get("lengthReport")
                                .and_then(|v| {
                                    v.as_i64().or_else(|| {
                                        v.as_f64()
                                            .filter(|x| x.is_finite())
                                            .map(|x| x.round() as i64)
                                    })
                                })
                                .filter(|&v| (1..=4).contains(&v))
                                .map(|v| v as u8)
                            else {
                                continue;
                            };
                            if fy < fetch_from_year || fy > cfg.to_year {
                                continue;
                            }
                            let (ey, em, ed) = quarter_end_ymd(fy, fq);
                            let Some(period_end_ms) = ymd_to_utc_ms(ey, em, ed) else {
                                continue;
                            };
                            let pub_ms = qm
                                .get("publicDate")
                                .and_then(serde_json::Value::as_str)
                                .and_then(parse_date_prefix_ms)
                                .filter(|&pm| {
                                    !is_vndirect_db_migration_ts_ms(pm)
                                        && pm >= period_end_ms.saturating_add(3 * DAY_MS)
                                        && pm <= period_end_ms.saturating_add(730 * DAY_MS)
                                });

                            let entry = cells.entry((sym.clone(), fy, fq)).or_insert_with(|| {
                                RawStatementCell {
                                    exchange: ex.clone(),
                                    symbol: sym.clone(),
                                    fiscal_year: fy,
                                    fiscal_quarter: fq,
                                    fye_month: fye,
                                    period_end_ms,
                                    published_at_ms: pub_ms,
                                    is_authenticated_public_date: pub_ms.is_some(),
                                    source: "vietcap_iq".to_owned(),
                                    ..RawStatementCell::default()
                                }
                            });
                            if let Some(pm) = pub_ms {
                                entry.is_authenticated_public_date = true;
                                entry.published_at_ms = merge_earliest_valid_published_ms(
                                    period_end_ms,
                                    entry.published_at_ms,
                                    Some(pm),
                                );
                                if !entry.source.contains("vietcap") {
                                    entry.source = format!("{}+vietcap_iq", entry.source);
                                }
                            }
                            apply_vietcap_quarter_fields(entry, &qm, section);
                        }
                    };

                if let Some(vbs) = vcap_bs.and_then(|e| e.data) {
                    apply_vietcap_section(vbs.quarters, "BALANCE_SHEET");
                }
                if let Some(vis) = vcap_is.and_then(|e| e.data) {
                    apply_vietcap_section(vis.quarters, "INCOME_STATEMENT");
                }
                if let Some(vcf) = vcap_cf.and_then(|e| e.data) {
                    apply_vietcap_section(vcf.quarters, "CASH_FLOW");
                }
                if let Some(vnt) = vcap_note.and_then(|e| e.data) {
                    apply_vietcap_section(vnt.quarters, "NOTE");
                }

                // CafeF `FinanceReport.ashx` fallback (units in `1,000 VND` -> multiply by `1_000.0`)
                if let Some(cf_is) = cafef_is.and_then(|e| e.data) {
                    for qd in cf_is.value {
                        let (Some(fy), Some(fq_i)) = (qd.year, qd.quater) else {
                            continue;
                        };
                        if !(1..=4).contains(&fq_i) || fy < fetch_from_year || fy > cfg.to_year {
                            continue;
                        }
                        let fq = fq_i as u8;
                        let (ey, em, ed) = quarter_end_ymd(fy, fq);
                        let Some(period_end_ms) = ymd_to_utc_ms(ey, em, ed) else {
                            continue;
                        };
                        let entry = cells.entry((sym.clone(), fy, fq)).or_insert_with(|| {
                            RawStatementCell {
                                exchange: ex.clone(),
                                symbol: sym.clone(),
                                fiscal_year: fy,
                                fiscal_quarter: fq,
                                fye_month: fye,
                                period_end_ms,
                                source: "cafef_financereport".to_owned(),
                                ..RawStatementCell::default()
                            }
                        });
                        for m in qd.value {
                            let Some(v) = m.value.filter(|x| x.is_finite()) else {
                                continue;
                            };
                            match m.code.as_deref() {
                                Some("NetIncome") if entry.npat_parent_vnd.is_none() => {
                                    entry.npat_parent_vnd = Some(v * 1_000.0);
                                }
                                Some("LNSTTNDN") if entry.npat_total_vnd.is_none() => {
                                    entry.npat_total_vnd = Some(v * 1_000.0);
                                }
                                _ => {}
                            }
                        }
                    }
                }
                if let Some(cf_bs) = cafef_bs.and_then(|e| e.data) {
                    for qd in cf_bs.value {
                        let (Some(fy), Some(fq_i)) = (qd.year, qd.quater) else {
                            continue;
                        };
                        if !(1..=4).contains(&fq_i) || fy < fetch_from_year || fy > cfg.to_year {
                            continue;
                        }
                        let fq = fq_i as u8;
                        let (ey, em, ed) = quarter_end_ymd(fy, fq);
                        let Some(period_end_ms) = ymd_to_utc_ms(ey, em, ed) else {
                            continue;
                        };
                        let entry = cells.entry((sym.clone(), fy, fq)).or_insert_with(|| {
                            RawStatementCell {
                                exchange: ex.clone(),
                                symbol: sym.clone(),
                                fiscal_year: fy,
                                fiscal_quarter: fq,
                                fye_month: fye,
                                period_end_ms,
                                source: "cafef_financereport".to_owned(),
                                ..RawStatementCell::default()
                            }
                        });
                        for m in qd.value {
                            let Some(v) = m.value.filter(|x| x.is_finite()) else {
                                continue;
                            };
                            if matches!(m.code.as_deref(), Some("TotalOwnerCapital" | "VonQui"))
                                && entry.equity_vnd.is_none()
                            {
                                entry.equity_vnd = Some(v * 1_000.0);
                            }
                        }
                    }
                }
            }
        }
    }

    // 5. Group by symbol, run Zero Double-Subtraction YTD Cash-Flow De-cumulation (`36000/37000`),
    //    compute IAS-33 / VAS-30 PIT metrics, and enforce 2-tier Thông tư 96/2020/TT-BTC visibility
    let mut grouped_full: BTreeMap<String, Vec<PitThreeStatementQuarterRow>> = BTreeMap::new();
    for (_, c) in cells {
        if c.equity_vnd.is_none()
            && c.npat_parent_vnd.is_none()
            && c.npat_total_vnd.is_none()
            && !c.extra.has_any_metric()
        {
            continue;
        }
        let is_auth = c.is_authenticated_public_date || c.source.contains("vietcap");
        let pub_vis_ms = compute_pit_public_visible_ts_ms_with_fye_and_auth(
            c.period_end_ms,
            c.fiscal_quarter,
            c.fye_month,
            c.published_at_ms,
            is_auth,
        );
        grouped_full
            .entry(c.symbol.clone())
            .or_default()
            .push(PitThreeStatementQuarterRow {
                base: EnrichedPitQuarterRow {
                    exchange: c.exchange,
                    symbol: c.symbol,
                    fiscal_year: c.fiscal_year,
                    fiscal_quarter: c.fiscal_quarter,
                    fye_month: c.fye_month,
                    period_end_ms: c.period_end_ms,
                    published_at_ms: c.published_at_ms,
                    public_visible_ts_ms: pub_vis_ms,
                    equity_vnd: c.equity_vnd,
                    charter_capital_vnd: c.charter_capital_vnd,
                    share_premium_vnd: c.share_premium_vnd,
                    npat_parent_vnd: c.npat_parent_vnd,
                    npat_total_vnd: c.npat_total_vnd,
                    eps_ttm: None,
                    eps_yoy_pct: None,
                    roe_pct: None,
                    net_profit_yoy_pct: None,
                    dilution_pct: None,
                    source: c.source,
                },
                extra: c.extra,
            });
    }

    for sym_rows in grouped_full.values_mut() {
        decumulate_ytd_cash_flows_for_symbol_rows(sym_rows);
        enrich_bank_ttm_nim_in_note_metrics(sym_rows);
    }

    let all_enriched_full = splice_and_enrich_incremental_full_pit_bctc(
        &existing_sqlite_by_sym,
        grouped_full,
        MIN_SQLITE_LOOKBACK_QUARTERS,
        cfg.from_year,
        cfg.to_year,
    );

    // 6. Freeze immutable CSV + `manifest.json` (`SHA-256`) and hydrate `store` strictly append-only (`first-reported`),
    //    preserving all prior historical years AND all 39 3-statement columns!
    let manifest = if existing_out_csv_by_sym.is_empty() {
        write_full_pit_bctc_csv_and_manifest(
            &cfg.out_csv_path,
            &all_enriched_full,
            [cfg.from_year, cfg.to_year],
        )?
    } else {
        let (merged_csv_rows, merged_span) = merge_append_only_full_pit_csv_rows(
            existing_out_csv_by_sym,
            &all_enriched_full,
            [cfg.from_year, cfg.to_year],
        );
        write_full_pit_bctc_csv_and_manifest(&cfg.out_csv_path, &merged_csv_rows, merged_span)?
    };
    let now_ms = Utc::now().timestamp_millis();
    let upserted =
        store.upsert_full_pit_quarterly_fundamentals(&all_enriched_full, true, now_ms)?;
    store.checkpoint_wal_passive();

    let manifest_path = cfg
        .out_csv_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(DEFAULT_PIT_BCTC_MANIFEST_FILENAME);

    Ok(PitBctcSyncSummary {
        mode: "online_sync_and_freeze".to_owned(),
        db_path: redact_user_home_str(&store.path().display().to_string()),
        csv_path: redact_user_home_str(&cfg.out_csv_path.display().to_string()),
        manifest_path: Some(redact_user_home_str(&manifest_path.display().to_string())),
        csv_sha256: manifest.csv_sha256,
        total_records: manifest.total_records,
        distinct_symbols: manifest.distinct_symbols,
        records_with_eps_yoy: manifest.records_with_eps_yoy,
        records_with_roe: manifest.records_with_roe,
        db_rows_upserted: upserted,
        source_breakdown: manifest.source_breakdown,
    })
}

fn apply_vndirect_cell_item(
    entry: &mut RawStatementCell,
    stmt_kind: VndirectStatementKind,
    model_prio: u8,
    item_prio: u8,
    item_code: i32,
    val: f64,
) {
    let rank = model_prio * 10 + item_prio;
    match stmt_kind {
        VndirectStatementKind::BalanceSheet => {
            if model_prio < entry.bs_priority {
                return;
            }
            if model_prio > entry.bs_priority {
                entry.bs_priority = model_prio;
            }
            match item_code {
                12700 | 10000 if rank >= entry.total_assets_prio => {
                    entry.total_assets_prio = rank;
                    entry.extra.total_assets_vnd = Some(val);
                }
                11000 => entry.extra.current_assets_vnd = Some(val),
                11100 => entry.extra.cash_and_equivalents_vnd = Some(val),
                11200 => entry.extra.st_investments_vnd = Some(val),
                11300 | 11310 if rank >= entry.receivables_prio => {
                    entry.receivables_prio = rank;
                    entry.extra.st_receivables_vnd = Some(val);
                }
                11400 => entry.extra.inventories_vnd = Some(val),
                12200 => entry.extra.net_ppe_vnd = Some(val),
                12500 => entry.extra.lt_investments_vnd = Some(val),
                13000 => entry.extra.total_liabilities_vnd = Some(val),
                13100 => entry.extra.current_liabilities_vnd = Some(val),
                13110 => entry.extra.st_debt_vnd = Some(val),
                13120 => entry.extra.trade_payables_vnd = Some(val),
                13300 => entry.extra.lt_liabilities_vnd = Some(val),
                13340 => entry.extra.lt_debt_vnd = Some(val),
                14000 => entry.equity_vnd = Some(val),
                14110 => entry.charter_capital_vnd = Some(val),
                14120 => entry.share_premium_vnd = Some(val),
                14200 => entry.extra.retained_earnings_vnd = Some(val),
                14240 | 15000 if rank >= entry.minority_bs_prio => {
                    entry.minority_bs_prio = rank;
                    entry.extra.minority_interest_bs_vnd = Some(val);
                }
                _ => {}
            }
        }
        VndirectStatementKind::IncomeStatement => {
            if model_prio < entry.is_priority {
                return;
            }
            if model_prio > entry.is_priority {
                entry.is_priority = model_prio;
            }
            match item_code {
                21001 | 21000 if rank >= entry.revenue_prio => {
                    entry.revenue_prio = rank;
                    entry.extra.net_revenue_vnd = Some(val);
                }
                22100 => entry.extra.cogs_vnd = Some(val),
                23100 => entry.extra.gross_profit_vnd = Some(val),
                22110 => entry.extra.selling_expense_vnd = Some(val),
                22200 => entry.extra.ga_expense_vnd = Some(val),
                23110 => entry.extra.operating_profit_vas_vnd = Some(val),
                21500 => entry.extra.financial_income_vnd = Some(val),
                22500 => entry.extra.financial_expense_vnd = Some(val),
                22510 if rank >= entry.interest_prio => {
                    entry.interest_prio = rank;
                    entry.extra.interest_expense_vnd = Some(val);
                }
                23800 => entry.extra.pretax_profit_vnd = Some(val),
                23003 => entry.npat_total_vnd = Some(val),
                23000 => entry.npat_parent_vnd = Some(val),
                421900 => entry.extra.bank_nii_vnd = Some(val),
                421701 => entry.extra.bank_toi_vnd = Some(val),
                88888 => entry.extra.bank_ppop_vnd = Some(val),
                422900 => entry.extra.bank_provision_vnd = Some(val),
                _ => {}
            }
        }
        VndirectStatementKind::CashFlow => {
            if model_prio < entry.cf_priority {
                return;
            }
            if model_prio > entry.cf_priority {
                entry.cf_priority = model_prio;
                entry.capex_parts.clear();
            }
            match item_code {
                22230 => entry.extra.depreciation_vnd = Some(val),
                22509 if rank >= entry.interest_prio => {
                    entry.interest_prio = rank;
                    entry.extra.interest_expense_vnd = Some(val);
                }
                32000 => entry.extra.cfo_vnd = Some(val),
                32100 | 610006 | 600118 => {
                    entry.capex_parts.insert(item_code, val);
                    entry.extra.capex_vnd = Some(entry.capex_parts.values().sum());
                }
                33000 => entry.extra.cfi_vnd = Some(val),
                34000 => entry.extra.cff_vnd = Some(val),
                35000 => entry.extra.net_cash_change_vnd = Some(val),
                36000 => entry.extra.cash_begin_vnd = Some(val),
                37000 => entry.extra.cash_end_vnd = Some(val),
                _ => {}
            }
        }
    }
}

fn apply_vietcap_quarter_fields(
    entry: &mut RawStatementCell,
    qm: &serde_json::Map<String, serde_json::Value>,
    section: &str,
) {
    let get_f64 = |k: &str| -> Option<f64> {
        qm.get(k)
            .and_then(serde_json::Value::as_f64)
            .filter(|v| v.is_finite())
    };
    let get_nonzero = |k: &str| -> Option<f64> { get_f64(k).filter(|v| v.abs() > 0.0) };
    let first_of = |keys: &[&str]| -> Option<f64> { keys.iter().find_map(|k| get_nonzero(k)) };
    let first_abs =
        |keys: &[&str]| -> Option<f64> { keys.iter().find_map(|k| get_nonzero(k)).map(f64::abs) };

    match section {
        "BALANCE_SHEET" => {
            if entry.extra.total_assets_vnd.is_none() {
                entry.extra.total_assets_vnd = first_of(&["bsa53", "bsb95"]);
            }
            if entry.extra.current_assets_vnd.is_none() {
                entry.extra.current_assets_vnd = first_of(&["bsa1"]);
            }
            if entry.extra.cash_and_equivalents_vnd.is_none() {
                entry.extra.cash_and_equivalents_vnd = first_of(&["bsa2"]);
            }
            if entry.extra.st_investments_vnd.is_none() {
                entry.extra.st_investments_vnd = first_of(&["bsa5", "bsa6"]);
            }
            if entry.extra.st_receivables_vnd.is_none() {
                entry.extra.st_receivables_vnd = first_of(&["bsa8", "bsa9"]);
            }
            if entry.extra.inventories_vnd.is_none() {
                entry.extra.inventories_vnd = first_of(&["bsa15", "bsa16"]);
            }
            if entry.extra.net_ppe_vnd.is_none() {
                entry.extra.net_ppe_vnd = first_of(&["bsa29", "bsa30"]);
            }
            if entry.extra.lt_investments_vnd.is_none() {
                entry.extra.lt_investments_vnd = first_of(&["bsa43"]);
            }
            if entry.extra.total_liabilities_vnd.is_none() {
                entry.extra.total_liabilities_vnd = first_of(&["bsa54"]);
            }
            if entry.extra.current_liabilities_vnd.is_none() {
                entry.extra.current_liabilities_vnd = first_of(&["bsa55"]);
            }
            if entry.extra.st_debt_vnd.is_none() {
                entry.extra.st_debt_vnd = first_of(&["bsa56"]);
            }
            if entry.extra.trade_payables_vnd.is_none() {
                entry.extra.trade_payables_vnd = first_of(&["bsa57"]);
            }
            if entry.extra.lt_liabilities_vnd.is_none() {
                entry.extra.lt_liabilities_vnd = first_of(&["bsa67"]);
            }
            if entry.extra.lt_debt_vnd.is_none() {
                entry.extra.lt_debt_vnd = first_of(&["bsa71"]);
            }
            if entry.equity_vnd.is_none() {
                entry.equity_vnd = first_of(&["bsa79", "bsa78", "bsb108"]);
            }
            if entry.charter_capital_vnd.is_none() {
                entry.charter_capital_vnd = first_of(&["bsa175", "bsa80"]);
            }
            if entry.share_premium_vnd.is_none() {
                entry.share_premium_vnd = first_of(&["bsa81"]);
            }
            if entry.extra.retained_earnings_vnd.is_none() {
                entry.extra.retained_earnings_vnd = first_of(&["bsa90"]);
            }
            if entry.extra.minority_interest_bs_vnd.is_none() {
                entry.extra.minority_interest_bs_vnd = first_of(&["bsa95"]);
            }
            if entry.bank_gross_loans_bs_vnd.is_none() {
                entry.bank_gross_loans_bs_vnd = first_of(&["bsb104"]);
            }
            if entry.bank_loan_loss_reserve_bs_vnd.is_none() {
                entry.bank_loan_loss_reserve_bs_vnd = first_abs(&["bsb105"]);
            }
            if entry.bank_customer_deposits_bs_vnd.is_none() {
                entry.bank_customer_deposits_bs_vnd = first_of(&["bsb113"]);
            }
        }
        "INCOME_STATEMENT" => {
            if entry.extra.net_revenue_vnd.is_none() {
                entry.extra.net_revenue_vnd = first_of(&["isa3"]);
            }
            if entry.extra.cogs_vnd.is_none() {
                entry.extra.cogs_vnd = first_abs(&["isa4"]);
            }
            if entry.extra.gross_profit_vnd.is_none() {
                entry.extra.gross_profit_vnd = first_of(&["isa5"]);
            }
            if entry.extra.financial_income_vnd.is_none() {
                entry.extra.financial_income_vnd = first_of(&["isa6"]);
            }
            if entry.extra.financial_expense_vnd.is_none() {
                entry.extra.financial_expense_vnd = first_abs(&["isa7"]);
            }
            if entry.extra.interest_expense_vnd.is_none() {
                entry.extra.interest_expense_vnd = first_abs(&["isa8"]);
            }
            if entry.extra.selling_expense_vnd.is_none() {
                entry.extra.selling_expense_vnd = first_abs(&["isa9"]);
            }
            if entry.extra.ga_expense_vnd.is_none() {
                entry.extra.ga_expense_vnd = first_abs(&["isa10"]);
            }
            if entry.extra.operating_profit_vas_vnd.is_none() {
                entry.extra.operating_profit_vas_vnd = first_of(&["isa11"]);
            }
            if entry.extra.pretax_profit_vnd.is_none() {
                entry.extra.pretax_profit_vnd = first_of(&["isa16"]);
            }
            if entry.npat_total_vnd.is_none() {
                entry.npat_total_vnd = first_of(&["isa20", "isb49"]);
            }
            if entry.npat_parent_vnd.is_none() {
                entry.npat_parent_vnd = first_of(&["isa22", "isb51"]);
            }
            if entry.extra.bank_nii_vnd.is_none() {
                entry.extra.bank_nii_vnd = first_of(&["isb27"]);
            }
            if entry.extra.bank_toi_vnd.is_none() {
                entry.extra.bank_toi_vnd = first_of(&["isb36"]);
            }
            if entry.extra.bank_ppop_vnd.is_none() {
                entry.extra.bank_ppop_vnd = first_of(&["isb39"]);
            }
            if entry.extra.bank_provision_vnd.is_none() {
                entry.extra.bank_provision_vnd = first_abs(&["isb40"]);
            }
        }
        "CASH_FLOW" => {
            if entry.extra.depreciation_vnd.is_none() {
                entry.extra.depreciation_vnd = first_abs(&["cfa2"]);
            }
            if entry.extra.interest_expense_vnd.is_none() {
                entry.extra.interest_expense_vnd = first_abs(&["cfa7"]);
            }
            if entry.extra.cfo_vnd.is_none() {
                entry.extra.cfo_vnd = first_of(&["cfa18"]);
            }
            if entry.extra.capex_vnd.is_none() {
                entry.extra.capex_vnd = first_abs(&["cfa21", "cfa22"]);
            }
            if entry.extra.cfi_vnd.is_none() {
                entry.extra.cfi_vnd = first_of(&["cfa26"]);
            }
            if entry.extra.cff_vnd.is_none() {
                entry.extra.cff_vnd = first_of(&["cfa36"]);
            }
            if entry.extra.net_cash_change_vnd.is_none() {
                entry.extra.net_cash_change_vnd = first_of(&["cfa37"]);
            }
            if entry.extra.cash_begin_vnd.is_none() {
                entry.extra.cash_begin_vnd = first_of(&["cfa38"]);
            }
            if entry.extra.cash_end_vnd.is_none() {
                entry.extra.cash_end_vnd = first_of(&["cfa40"]);
            }
        }
        "NOTE" if entry.extra.note_metrics_json.is_none() => {
            let round2 = |v: f64| (v * 100.0).round() / 100.0;
            let casa_pct =
                first_of(&["casa_pct", "casa", "casaRatio", "CASA", "noa24"]).or_else(|| {
                    let cur_dep = get_f64("nob66")?;
                    let denom = first_of(&["nob65"])
                        .or(entry.bank_customer_deposits_bs_vnd)
                        .filter(|&d| d > 0.0)?;
                    let casa_num = cur_dep.max(0.0)
                        + get_f64("nob69").unwrap_or(0.0).max(0.0)
                        + get_f64("nob70").unwrap_or(0.0).max(0.0);
                    Some(((casa_num / denom) * 100.0).clamp(0.0, 100.0))
                });
            let npl_vnd = if get_f64("nob42").is_some()
                || get_f64("nob43").is_some()
                || get_f64("nob44").is_some()
            {
                Some(
                    get_f64("nob42").unwrap_or(0.0).max(0.0)
                        + get_f64("nob43").unwrap_or(0.0).max(0.0)
                        + get_f64("nob44").unwrap_or(0.0).max(0.0),
                )
            } else {
                None
            };
            let npl_pct = first_of(&["npl_pct", "npl", "nplRatio", "badDebtPercentage", "NPL"])
                .or_else(|| {
                    let npl = npl_vnd?;
                    let loans = first_of(&["nob39"])
                        .or(entry.bank_gross_loans_bs_vnd)
                        .filter(|&l| l > 0.0)?;
                    Some(((npl / loans) * 100.0).clamp(0.0, 100.0))
                });
            let llr_pct = first_of(&["llr_pct", "llr", "loanLossReserve", "LLR"]).or_else(|| {
                let prov = entry.bank_loan_loss_reserve_bs_vnd.filter(|&p| p > 0.0)?;
                let npl = npl_vnd.filter(|&n| n > 0.0)?;
                Some(((prov / npl) * 100.0).clamp(0.0, 2_000.0))
            });
            let nim_pct = first_of(&["nim_pct", "nim", "interestMargin", "NIM"]);

            let mut note_obj = serde_json::Map::new();
            for (short_k, pct_k, val_opt) in [
                ("casa", "casa_pct", casa_pct),
                ("npl", "npl_pct", npl_pct),
                ("llr", "llr_pct", llr_pct),
                ("nim", "nim_pct", nim_pct),
            ] {
                if let Some(v) = val_opt.map(round2) {
                    note_obj.insert(short_k.to_owned(), serde_json::json!(v));
                    note_obj.insert(pct_k.to_owned(), serde_json::json!(v));
                }
            }
            if !note_obj.is_empty() {
                entry.extra.note_metrics_json =
                    serde_json::to_string(&serde_json::Value::Object(note_obj)).ok();
            }
        }
        _ => {}
    }
}

fn redact_user_home_str(raw: &str) -> String {
    let home = user_home_dir();
    let h = home.to_string_lossy();
    if !h.is_empty() && h != "." && raw.starts_with(h.as_ref()) {
        return format!("~{}", &raw[h.len()..]);
    }
    raw.to_owned()
}

fn fmt_opt_f64(v: Option<f64>, decimals: usize) -> String {
    match v {
        Some(x) if x.is_finite() => format!("{x:.decimals$}"),
        _ => String::new(),
    }
}

fn escape_csv_cell(raw: &str) -> String {
    if raw.contains(',') || raw.contains('"') || raw.contains('\n') || raw.contains('\r') {
        format!("\"{}\"", raw.replace('"', "\"\""))
    } else {
        raw.to_owned()
    }
}

fn split_csv_fields(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    let _ = chars.next();
                    cur.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cur.push(ch);
            }
        } else if ch == '"' {
            in_quotes = true;
        } else if ch == ',' {
            out.push(cur.trim().to_owned());
            cur.clear();
        } else {
            cur.push(ch);
        }
    }
    out.push(cur.trim().to_owned());
    out
}

/// Writes full 59-column 3-statement `rows` deterministically to `csv_path` and freezes a co-located `manifest.json`.
pub fn write_full_pit_bctc_csv_and_manifest(
    csv_path: &Path,
    rows: &[PitThreeStatementQuarterRow],
    year_span: [i32; 2],
) -> Result<PitBctcManifestV1> {
    let has_any_extra = rows
        .iter()
        .any(PitThreeStatementQuarterRow::has_three_statement_metrics);
    if !has_any_extra {
        let base_only: Vec<EnrichedPitQuarterRow> = rows.iter().map(|r| r.base.clone()).collect();
        return write_pit_bctc_csv_and_manifest(csv_path, &base_only, year_span);
    }

    let dir = csv_path.parent().unwrap_or_else(|| Path::new("."));
    if !dir.as_os_str().is_empty() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp_path = csv_path.with_extension("csv.tmp");
    let extra_header = PIT_THREE_STATEMENT_EXTRA_COLUMNS
        .iter()
        .map(|(n, _)| *n)
        .collect::<Vec<_>>()
        .join(",");
    {
        let f = std::fs::File::create(&tmp_path)?;
        let mut w = std::io::BufWriter::with_capacity(256 * 1024, f);
        writeln!(
            w,
            "exchange,symbol,fiscal_year,fiscal_quarter,fye_month,period_end_date,period_end_ms,published_date,published_at_ms,public_visible_date,public_visible_ts_ms,equity_vnd,charter_capital_vnd,share_premium_vnd,npat_parent_vnd,npat_total_vnd,eps_ttm,eps_yoy_pct,roe_pct,net_profit_yoy_pct,dilution_pct,source,{extra_header}"
        )?;
        for full in rows {
            let r = &full.base;
            let x = &full.extra;
            let p_end_str = format_ms_ymd(r.period_end_ms);
            let pub_str = r.published_at_ms.map(format_ms_ymd).unwrap_or_default();
            let pub_ms_str = r.published_at_ms.map(|m| m.to_string()).unwrap_or_default();
            let vis_str = format_ms_ymd(r.public_visible_ts_ms);
            let note_str = x
                .note_metrics_json
                .as_deref()
                .map(escape_csv_cell)
                .unwrap_or_default();
            writeln!(
                w,
                "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
                r.exchange,
                r.symbol,
                r.fiscal_year,
                r.fiscal_quarter,
                r.fye_month,
                p_end_str,
                r.period_end_ms,
                pub_str,
                pub_ms_str,
                vis_str,
                r.public_visible_ts_ms,
                fmt_opt_f64(r.equity_vnd, 0),
                fmt_opt_f64(r.charter_capital_vnd, 0),
                fmt_opt_f64(r.share_premium_vnd, 0),
                fmt_opt_f64(r.npat_parent_vnd, 0),
                fmt_opt_f64(r.npat_total_vnd, 0),
                fmt_opt_f64(r.eps_ttm, 4),
                fmt_opt_f64(r.eps_yoy_pct, 4),
                fmt_opt_f64(r.roe_pct, 4),
                fmt_opt_f64(r.net_profit_yoy_pct, 4),
                fmt_opt_f64(r.dilution_pct, 4),
                r.source.replace(',', "_"),
                fmt_opt_f64(x.total_assets_vnd, 0),
                fmt_opt_f64(x.current_assets_vnd, 0),
                fmt_opt_f64(x.cash_and_equivalents_vnd, 0),
                fmt_opt_f64(x.st_investments_vnd, 0),
                fmt_opt_f64(x.st_receivables_vnd, 0),
                fmt_opt_f64(x.inventories_vnd, 0),
                fmt_opt_f64(x.net_ppe_vnd, 0),
                fmt_opt_f64(x.lt_investments_vnd, 0),
                fmt_opt_f64(x.total_liabilities_vnd, 0),
                fmt_opt_f64(x.current_liabilities_vnd, 0),
                fmt_opt_f64(x.st_debt_vnd, 0),
                fmt_opt_f64(x.trade_payables_vnd, 0),
                fmt_opt_f64(x.lt_liabilities_vnd, 0),
                fmt_opt_f64(x.lt_debt_vnd, 0),
                fmt_opt_f64(x.retained_earnings_vnd, 0),
                fmt_opt_f64(x.minority_interest_bs_vnd, 0),
                fmt_opt_f64(x.net_revenue_vnd, 0),
                fmt_opt_f64(x.cogs_vnd, 0),
                fmt_opt_f64(x.gross_profit_vnd, 0),
                fmt_opt_f64(x.selling_expense_vnd, 0),
                fmt_opt_f64(x.ga_expense_vnd, 0),
                fmt_opt_f64(x.operating_profit_vas_vnd, 0),
                fmt_opt_f64(x.financial_income_vnd, 0),
                fmt_opt_f64(x.financial_expense_vnd, 0),
                fmt_opt_f64(x.interest_expense_vnd, 0),
                fmt_opt_f64(x.pretax_profit_vnd, 0),
                fmt_opt_f64(x.bank_nii_vnd, 0),
                fmt_opt_f64(x.bank_toi_vnd, 0),
                fmt_opt_f64(x.bank_ppop_vnd, 0),
                fmt_opt_f64(x.bank_provision_vnd, 0),
                fmt_opt_f64(x.depreciation_vnd, 0),
                fmt_opt_f64(x.cfo_vnd, 0),
                fmt_opt_f64(x.capex_vnd, 0),
                fmt_opt_f64(x.cfi_vnd, 0),
                fmt_opt_f64(x.cff_vnd, 0),
                fmt_opt_f64(x.net_cash_change_vnd, 0),
                fmt_opt_f64(x.cash_begin_vnd, 0),
                fmt_opt_f64(x.cash_end_vnd, 0),
                note_str,
            )?;
        }
        w.flush()?;
    }
    std::fs::rename(&tmp_path, csv_path)?;

    let csv_bytes = std::fs::metadata(csv_path)?.len();
    let csv_sha256 = sha256_file_hex(csv_path)?;

    let mut syms = HashSet::new();
    let mut with_eps_yoy = 0_usize;
    let mut with_roe = 0_usize;
    let mut source_breakdown: BTreeMap<String, usize> = BTreeMap::new();
    for full in rows {
        let r = &full.base;
        syms.insert(r.symbol.as_str());
        if r.eps_yoy_pct.is_some() {
            with_eps_yoy += 1;
        }
        if r.roe_pct.is_some() {
            with_roe += 1;
        }
        *source_breakdown.entry(r.source.clone()).or_default() += 1;
    }

    let manifest = PitBctcManifestV1 {
        schema_version: 1,
        dataset_id: "vn_pit_quarterly_bctc_2005_2026".to_owned(),
        generated_at_utc: Utc::now().to_rfc3339(),
        year_span,
        csv_file_name: csv_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(DEFAULT_PIT_BCTC_CSV_FILENAME)
            .to_owned(),
        csv_bytes,
        csv_sha256,
        total_records: rows.len(),
        distinct_symbols: syms.len(),
        records_with_eps_yoy: with_eps_yoy,
        records_with_roe: with_roe,
        statutory_lag_policy:
            "Thong tu 96/2020/TT-BTC (2-tier: Tier-1 authentic published_at [!2019-12-01..02, +3d..+365d/+730d]; Tier-2 +45d Q1/Q3, +60d Q2 review, +90d Q4 & non-Dec FYE audit)"
                .to_owned(),
        accounting_policy:
            "IAS-33 / VAS-30 equity-conserving EPS YoY & TTM ROE + 6-shard 3-Statement Forensic BCTC (YTD CF 36000/37000 de-cumulated)"
                .to_owned(),
        source_breakdown,
    };

    let manifest_path = dir.join(DEFAULT_PIT_BCTC_MANIFEST_FILENAME);
    let manifest_json = serde_json::to_string_pretty(&manifest)
        .map_err(|e| DataError::Storage(format!("manifest serialize error: {e}")))?;
    std::fs::write(&manifest_path, manifest_json)?;

    Ok(manifest)
}

/// Writes `rows` deterministically to `csv_path` and freezes a co-located `manifest.json` with `SHA-256`.
pub fn write_pit_bctc_csv_and_manifest(
    csv_path: &Path,
    rows: &[EnrichedPitQuarterRow],
    year_span: [i32; 2],
) -> Result<PitBctcManifestV1> {
    let dir = csv_path.parent().unwrap_or_else(|| Path::new("."));
    if !dir.as_os_str().is_empty() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp_path = csv_path.with_extension("csv.tmp");
    {
        let f = std::fs::File::create(&tmp_path)?;
        let mut w = std::io::BufWriter::with_capacity(256 * 1024, f);
        writeln!(
            w,
            "exchange,symbol,fiscal_year,fiscal_quarter,fye_month,period_end_date,period_end_ms,published_date,published_at_ms,public_visible_date,public_visible_ts_ms,equity_vnd,charter_capital_vnd,share_premium_vnd,npat_parent_vnd,npat_total_vnd,eps_ttm,eps_yoy_pct,roe_pct,net_profit_yoy_pct,dilution_pct,source"
        )?;
        for r in rows {
            let p_end_str = format_ms_ymd(r.period_end_ms);
            let pub_str = r.published_at_ms.map(format_ms_ymd).unwrap_or_default();
            let pub_ms_str = r.published_at_ms.map(|m| m.to_string()).unwrap_or_default();
            let vis_str = format_ms_ymd(r.public_visible_ts_ms);
            writeln!(
                w,
                "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
                r.exchange,
                r.symbol,
                r.fiscal_year,
                r.fiscal_quarter,
                r.fye_month,
                p_end_str,
                r.period_end_ms,
                pub_str,
                pub_ms_str,
                vis_str,
                r.public_visible_ts_ms,
                fmt_opt_f64(r.equity_vnd, 0),
                fmt_opt_f64(r.charter_capital_vnd, 0),
                fmt_opt_f64(r.share_premium_vnd, 0),
                fmt_opt_f64(r.npat_parent_vnd, 0),
                fmt_opt_f64(r.npat_total_vnd, 0),
                fmt_opt_f64(r.eps_ttm, 4),
                fmt_opt_f64(r.eps_yoy_pct, 4),
                fmt_opt_f64(r.roe_pct, 4),
                fmt_opt_f64(r.net_profit_yoy_pct, 4),
                fmt_opt_f64(r.dilution_pct, 4),
                r.source.replace(',', "_"),
            )?;
        }
        w.flush()?;
    }
    std::fs::rename(&tmp_path, csv_path)?;

    let csv_bytes = std::fs::metadata(csv_path)?.len();
    let csv_sha256 = sha256_file_hex(csv_path)?;

    let mut syms = HashSet::new();
    let mut with_eps_yoy = 0_usize;
    let mut with_roe = 0_usize;
    let mut source_breakdown: BTreeMap<String, usize> = BTreeMap::new();
    for r in rows {
        syms.insert(r.symbol.as_str());
        if r.eps_yoy_pct.is_some() {
            with_eps_yoy += 1;
        }
        if r.roe_pct.is_some() {
            with_roe += 1;
        }
        *source_breakdown.entry(r.source.clone()).or_default() += 1;
    }

    let manifest = PitBctcManifestV1 {
        schema_version: 1,
        dataset_id: "vn_pit_quarterly_bctc_2005_2026".to_owned(),
        generated_at_utc: Utc::now().to_rfc3339(),
        year_span,
        csv_file_name: csv_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(DEFAULT_PIT_BCTC_CSV_FILENAME)
            .to_owned(),
        csv_bytes,
        csv_sha256,
        total_records: rows.len(),
        distinct_symbols: syms.len(),
        records_with_eps_yoy: with_eps_yoy,
        records_with_roe: with_roe,
        statutory_lag_policy:
            "Thong tu 96/2020/TT-BTC (+45d Q1/Q3, +60d Q2 semi-annual review, +90d Q4 & non-Dec FYE audit)"
                .to_owned(),
        accounting_policy:
            "IAS-33 / VAS-30 equity-conserving EPS YoY & TTM ROE (stock-dividend neutral, external-dilution penalized, negative-base guarded)"
                .to_owned(),
        source_breakdown,
    };

    let manifest_path = dir.join(DEFAULT_PIT_BCTC_MANIFEST_FILENAME);
    let manifest_json = serde_json::to_string_pretty(&manifest)
        .map_err(|e| DataError::Storage(format!("manifest serialize error: {e}")))?;
    std::fs::write(&manifest_path, manifest_json)?;

    Ok(manifest)
}

fn parse_full_pit_bctc_csv_grouped(
    csv_path: &Path,
) -> Result<BTreeMap<String, Vec<PitThreeStatementQuarterRow>>> {
    let file = std::fs::File::open(csv_path)?;
    let reader = BufReader::with_capacity(256 * 1024, file);
    let mut lines = reader.lines();
    let Some(header_res) = lines.next() else {
        return Err(DataError::Storage("Empty PIT BCTC CSV file".to_owned()));
    };
    let header_line = header_res?;
    let headers: Vec<String> = split_csv_fields(header_line.trim_start_matches('\u{feff}'))
        .into_iter()
        .map(|s| s.to_ascii_lowercase())
        .collect();

    let col_idx = |names: &[&str]| -> Option<usize> {
        headers
            .iter()
            .position(|h| names.iter().any(|cand| h == cand))
    };

    let idx_ex = col_idx(&["exchange", "floor"]);
    let idx_sym = col_idx(&["symbol", "code", "ticker"])
        .ok_or_else(|| DataError::Storage("PIT BCTC CSV missing `symbol` column".to_owned()))?;
    let idx_fy = col_idx(&["fiscal_year", "year"]).ok_or_else(|| {
        DataError::Storage("PIT BCTC CSV missing `fiscal_year` column".to_owned())
    })?;
    let idx_fq = col_idx(&["fiscal_quarter", "quarter"]).ok_or_else(|| {
        DataError::Storage("PIT BCTC CSV missing `fiscal_quarter` column".to_owned())
    })?;
    let idx_fye = col_idx(&["fye_month"]);
    let idx_pend_ms = col_idx(&["period_end_ms"]);
    let idx_pend_date = col_idx(&["period_end_date", "fiscal_date"]);
    let idx_pub_ms = col_idx(&["published_at_ms"]);
    let idx_pub_date = col_idx(&["published_date", "public_date"]);
    let idx_eq = col_idx(&["equity_vnd"]);
    let idx_cc = col_idx(&["charter_capital_vnd"]);
    let idx_sp = col_idx(&["share_premium_vnd"]);
    let idx_np_par = col_idx(&["npat_parent_vnd"]);
    let idx_np_tot = col_idx(&["npat_total_vnd"]);
    let idx_eps_ttm = col_idx(&["eps_ttm"]);
    let idx_eps_yoy = col_idx(&["eps_yoy_pct"]);
    let idx_roe = col_idx(&["roe_pct"]);
    let idx_np_yoy = col_idx(&["net_profit_yoy_pct"]);
    let idx_dil = col_idx(&["dilution_pct"]);
    let idx_src = col_idx(&["source"]);

    let extra_indices: Vec<Option<usize>> = PIT_THREE_STATEMENT_EXTRA_COLUMNS
        .iter()
        .map(|(col_name, _)| col_idx(&[col_name]))
        .collect();
    let has_any_extra_header = extra_indices.iter().any(Option::is_some);

    let mut grouped: BTreeMap<String, Vec<PitThreeStatementQuarterRow>> = BTreeMap::new();

    for line_res in lines {
        let line = line_res?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let cols_owned: Vec<String>;
        let cols_ref: Vec<&str> = if trimmed.contains('"') {
            cols_owned = split_csv_fields(trimmed);
            cols_owned.iter().map(String::as_str).collect()
        } else {
            trimmed.split(',').map(str::trim).collect()
        };
        let get_str = |idx_opt: Option<usize>| -> Option<&str> {
            idx_opt
                .and_then(|i| cols_ref.get(i).copied())
                .filter(|s| !s.is_empty())
        };
        let get_f64 = |idx_opt: Option<usize>| -> Option<f64> {
            get_str(idx_opt)
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|v| v.is_finite())
        };
        let get_i64 =
            |idx_opt: Option<usize>| -> Option<i64> { get_str(idx_opt)?.parse::<i64>().ok() };

        let Some(raw_sym) = get_str(Some(idx_sym)) else {
            continue;
        };
        let (parsed_ex, sym) = match raw_sym.rsplit_once(':') {
            Some((e, s)) => (Some(e), s.trim().to_ascii_uppercase()),
            None => (None, raw_sym.to_ascii_uppercase()),
        };
        if sym.is_empty() {
            continue;
        }
        let ex = normalize_exchange_alias(get_str(idx_ex).or(parsed_ex).unwrap_or("HOSE"));
        let Some(fy) = get_str(Some(idx_fy)).and_then(|s| s.parse::<i32>().ok()) else {
            continue;
        };
        let Some(fq) = get_str(Some(idx_fq))
            .and_then(|s| s.parse::<u8>().ok())
            .filter(|q| (1..=4).contains(q))
        else {
            continue;
        };
        let canon_fye = canonical_vn_fye_month(&sym);
        let fye = if canon_fye != 12 {
            canon_fye
        } else {
            get_str(idx_fye)
                .and_then(|s| s.parse::<u8>().ok())
                .filter(|m| matches!(m, 3 | 6 | 9 | 12))
                .unwrap_or(12)
        };

        let period_end_ms = get_i64(idx_pend_ms)
            .or_else(|| get_str(idx_pend_date).and_then(parse_date_prefix_ms))
            .or_else(|| {
                let (ey, em, ed) = quarter_end_ymd(fy, fq);
                ymd_to_utc_ms(ey, em, ed)
            })
            .unwrap_or(0);
        if period_end_ms <= 0 {
            continue;
        }
        let published_at_ms =
            get_i64(idx_pub_ms).or_else(|| get_str(idx_pub_date).and_then(parse_date_prefix_ms));
        let src_str = get_str(idx_src).unwrap_or("offline_pit_csv");
        let public_visible_ts_ms = compute_pit_public_visible_ts_ms_with_fye_and_auth(
            period_end_ms,
            fq,
            fye,
            published_at_ms,
            src_str.contains("vietcap"),
        );

        let extra = if has_any_extra_header {
            PitThreeStatementExtra {
                total_assets_vnd: get_f64(extra_indices[0]),
                current_assets_vnd: get_f64(extra_indices[1]),
                cash_and_equivalents_vnd: get_f64(extra_indices[2]),
                st_investments_vnd: get_f64(extra_indices[3]),
                st_receivables_vnd: get_f64(extra_indices[4]),
                inventories_vnd: get_f64(extra_indices[5]),
                net_ppe_vnd: get_f64(extra_indices[6]),
                lt_investments_vnd: get_f64(extra_indices[7]),
                total_liabilities_vnd: get_f64(extra_indices[8]),
                current_liabilities_vnd: get_f64(extra_indices[9]),
                st_debt_vnd: get_f64(extra_indices[10]),
                trade_payables_vnd: get_f64(extra_indices[11]),
                lt_liabilities_vnd: get_f64(extra_indices[12]),
                lt_debt_vnd: get_f64(extra_indices[13]),
                retained_earnings_vnd: get_f64(extra_indices[14]),
                minority_interest_bs_vnd: get_f64(extra_indices[15]),
                net_revenue_vnd: get_f64(extra_indices[16]),
                cogs_vnd: get_f64(extra_indices[17]),
                gross_profit_vnd: get_f64(extra_indices[18]),
                selling_expense_vnd: get_f64(extra_indices[19]),
                ga_expense_vnd: get_f64(extra_indices[20]),
                operating_profit_vas_vnd: get_f64(extra_indices[21]),
                financial_income_vnd: get_f64(extra_indices[22]),
                financial_expense_vnd: get_f64(extra_indices[23]),
                interest_expense_vnd: get_f64(extra_indices[24]),
                pretax_profit_vnd: get_f64(extra_indices[25]),
                bank_nii_vnd: get_f64(extra_indices[26]),
                bank_toi_vnd: get_f64(extra_indices[27]),
                bank_ppop_vnd: get_f64(extra_indices[28]),
                bank_provision_vnd: get_f64(extra_indices[29]),
                depreciation_vnd: get_f64(extra_indices[30]),
                cfo_vnd: get_f64(extra_indices[31]),
                capex_vnd: get_f64(extra_indices[32]),
                cfi_vnd: get_f64(extra_indices[33]),
                cff_vnd: get_f64(extra_indices[34]),
                net_cash_change_vnd: get_f64(extra_indices[35]),
                cash_begin_vnd: get_f64(extra_indices[36]),
                cash_end_vnd: get_f64(extra_indices[37]),
                note_metrics_json: get_str(extra_indices[38]).map(str::to_owned),
            }
        } else {
            PitThreeStatementExtra::default()
        };

        grouped
            .entry(sym.clone())
            .or_default()
            .push(PitThreeStatementQuarterRow {
                base: EnrichedPitQuarterRow {
                    exchange: ex,
                    symbol: sym,
                    fiscal_year: fy,
                    fiscal_quarter: fq,
                    fye_month: fye,
                    period_end_ms,
                    published_at_ms,
                    public_visible_ts_ms,
                    equity_vnd: get_f64(idx_eq),
                    charter_capital_vnd: get_f64(idx_cc),
                    share_premium_vnd: get_f64(idx_sp),
                    npat_parent_vnd: get_f64(idx_np_par),
                    npat_total_vnd: get_f64(idx_np_tot),
                    eps_ttm: get_f64(idx_eps_ttm),
                    eps_yoy_pct: get_f64(idx_eps_yoy),
                    roe_pct: get_f64(idx_roe),
                    net_profit_yoy_pct: get_f64(idx_np_yoy),
                    dilution_pct: get_f64(idx_dil),
                    source: src_str.to_owned(),
                },
                extra,
            });
    }
    Ok(grouped)
}

#[cfg(test)]
fn parse_pit_bctc_csv_grouped(
    csv_path: &Path,
) -> Result<BTreeMap<String, Vec<EnrichedPitQuarterRow>>> {
    let full = parse_full_pit_bctc_csv_grouped(csv_path)?;
    Ok(full
        .into_iter()
        .map(|(k, v)| (k, v.into_iter().map(|r| r.base).collect()))
        .collect())
}

/// Imports an offline Point-in-Time BCTC CSV (`--csv <path>`, 22-column legacy or 61-column 3-statement)
/// into `store`, verifying a co-located `manifest.json` (`SHA-256`) when present and recomputing missing
/// `IAS-33 / VAS-30` metrics non-destructively via `COALESCE`.
pub fn import_pit_bctc_csv_to_store(
    csv_path: &Path,
    store: &SqliteMarketStore,
) -> Result<PitBctcSyncSummary> {
    if !csv_path.is_file() {
        return Err(DataError::Storage(format!(
            "PIT BCTC CSV file not found: {}",
            csv_path.display()
        )));
    }
    let csv_sha256 = sha256_file_hex(csv_path)?;

    let mut verified_manifest_path: Option<String> = None;
    if let Some(parent) = csv_path.parent() {
        let m_path = parent.join(DEFAULT_PIT_BCTC_MANIFEST_FILENAME);
        if m_path.is_file()
            && let Ok(bytes) = std::fs::read(&m_path)
            && let Ok(mf) = serde_json::from_slice::<PitBctcManifestV1>(&bytes)
            && Some(mf.csv_file_name.as_str()) == csv_path.file_name().and_then(|s| s.to_str())
        {
            if !mf.csv_sha256.eq_ignore_ascii_case(&csv_sha256) {
                return Err(DataError::Storage(format!(
                    "PIT BCTC CSV SHA-256 mismatch against {}: expected {}, got {}",
                    m_path.display(),
                    mf.csv_sha256,
                    csv_sha256
                )));
            }
            verified_manifest_path = Some(redact_user_home_str(&m_path.display().to_string()));
        }
    }

    let grouped = parse_full_pit_bctc_csv_grouped(csv_path)?;

    let mut final_rows: Vec<PitThreeStatementQuarterRow> = Vec::new();
    for (_, sym_rows) in grouped {
        let has_raw_accounting = sym_rows.iter().any(|r| {
            r.base.equity_vnd.is_some()
                || r.base.npat_parent_vnd.is_some()
                || r.base.npat_total_vnd.is_some()
        });
        let already_computed = sym_rows
            .iter()
            .any(|r| r.base.eps_yoy_pct.is_some() || r.base.roe_pct.is_some());
        if has_raw_accounting && !already_computed {
            let mut extra_by_q: BTreeMap<(i32, u8), PitThreeStatementExtra> = BTreeMap::new();
            let mut bases = Vec::with_capacity(sym_rows.len());
            for r in sym_rows {
                extra_by_q.insert((r.base.fiscal_year, r.base.fiscal_quarter), r.extra);
                bases.push(r.base);
            }
            for b in compute_ias33_pit_metrics_for_symbol(bases) {
                let extra = extra_by_q
                    .remove(&(b.fiscal_year, b.fiscal_quarter))
                    .unwrap_or_default();
                final_rows.push(PitThreeStatementQuarterRow { base: b, extra });
            }
        } else {
            final_rows.extend(sym_rows);
        }
    }

    let now_ms = Utc::now().timestamp_millis();
    let mut syms = HashSet::new();
    let mut with_eps_yoy = 0_usize;
    let mut with_roe = 0_usize;
    let mut source_breakdown: BTreeMap<String, usize> = BTreeMap::new();
    for full in &final_rows {
        let r = &full.base;
        syms.insert(r.symbol.as_str());
        if r.eps_yoy_pct.is_some() {
            with_eps_yoy += 1;
        }
        if r.roe_pct.is_some() {
            with_roe += 1;
        }
        *source_breakdown.entry(r.source.clone()).or_default() += 1;
    }

    let upserted = store.upsert_full_pit_quarterly_fundamentals(&final_rows, true, now_ms)?;
    if upserted > 0 {
        info!(
            csv = %csv_path.display(),
            upserted,
            symbols = syms.len(),
            "hydrated symbol_pit_quarterly_fundamentals from offline PIT BCTC CSV"
        );
    } else {
        warn!(csv = %csv_path.display(), "PIT BCTC CSV yielded 0 valid records");
    }

    Ok(PitBctcSyncSummary {
        mode: "offline_csv_import".to_owned(),
        db_path: redact_user_home_str(&store.path().display().to_string()),
        csv_path: redact_user_home_str(&csv_path.display().to_string()),
        manifest_path: verified_manifest_path,
        csv_sha256,
        total_records: final_rows.len(),
        distinct_symbols: syms.len(),
        records_with_eps_yoy: with_eps_yoy,
        records_with_roe: with_roe,
        db_rows_upserted: upserted,
        source_breakdown,
    })
}

/// Recomputes all `IAS-33 / VAS-30` PIT metrics and 2-tier **Thông tư `96/2020/TT-BTC`** visibility
/// deterministically from raw VAS statement columns inside an existing frozen CSV (preserving all
/// 39 3-statement columns when present), rewrites the CSV + `manifest.json` atomically, and hydrates `store`.
pub fn recompute_pit_bctc_csv_and_hydrate(
    csv_path: &Path,
    store: &SqliteMarketStore,
) -> Result<PitBctcSyncSummary> {
    if !csv_path.is_file() {
        return Err(DataError::Storage(format!(
            "PIT BCTC CSV file not found: {}",
            csv_path.display()
        )));
    }
    let grouped = parse_full_pit_bctc_csv_grouped(csv_path)?;
    let mut min_yr = i32::MAX;
    let mut max_yr = i32::MIN;
    let mut all_enriched_full: Vec<PitThreeStatementQuarterRow> = Vec::new();

    for (sym, mut sym_rows) in grouped {
        if sym.is_empty() || is_etf_or_non_equity_code(&sym) {
            continue;
        }
        decumulate_ytd_cash_flows_for_symbol_rows(&mut sym_rows);
        let mut extra_by_q: BTreeMap<(i32, u8), PitThreeStatementExtra> = BTreeMap::new();
        let mut bases = Vec::with_capacity(sym_rows.len());
        for mut r in sym_rows {
            min_yr = min_yr.min(r.base.fiscal_year);
            max_yr = max_yr.max(r.base.fiscal_year);
            r.base.eps_ttm = None;
            r.base.eps_yoy_pct = None;
            r.base.roe_pct = None;
            r.base.net_profit_yoy_pct = None;
            r.base.dilution_pct = None;
            extra_by_q.insert((r.base.fiscal_year, r.base.fiscal_quarter), r.extra);
            bases.push(r.base);
        }
        for b in compute_ias33_pit_metrics_for_symbol(bases) {
            let extra = extra_by_q
                .remove(&(b.fiscal_year, b.fiscal_quarter))
                .unwrap_or_default();
            all_enriched_full.push(PitThreeStatementQuarterRow { base: b, extra });
        }
    }

    all_enriched_full.sort_by(|a, b| {
        a.base
            .exchange
            .cmp(&b.base.exchange)
            .then_with(|| a.base.symbol.cmp(&b.base.symbol))
            .then_with(|| a.base.fiscal_year.cmp(&b.base.fiscal_year))
            .then_with(|| a.base.fiscal_quarter.cmp(&b.base.fiscal_quarter))
    });

    let year_span = if min_yr <= max_yr {
        [min_yr, max_yr]
    } else {
        [2005, 2026]
    };
    let manifest = write_full_pit_bctc_csv_and_manifest(csv_path, &all_enriched_full, year_span)?;
    let now_ms = Utc::now().timestamp_millis();
    let upserted =
        store.upsert_full_pit_quarterly_fundamentals(&all_enriched_full, false, now_ms)?;
    let manifest_path = csv_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(DEFAULT_PIT_BCTC_MANIFEST_FILENAME);

    Ok(PitBctcSyncSummary {
        mode: "offline_recompute_and_freeze".to_owned(),
        db_path: redact_user_home_str(&store.path().display().to_string()),
        csv_path: redact_user_home_str(&csv_path.display().to_string()),
        manifest_path: Some(redact_user_home_str(&manifest_path.display().to_string())),
        csv_sha256: manifest.csv_sha256,
        total_records: manifest.total_records,
        distinct_symbols: manifest.distinct_symbols,
        records_with_eps_yoy: manifest.records_with_eps_yoy,
        records_with_roe: manifest.records_with_roe,
        db_rows_upserted: upserted,
        source_breakdown: manifest.source_breakdown,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_raw_row(
        symbol: &str,
        fy: i32,
        fq: u8,
        equity_b: f64,
        charter_b: f64,
        apic_b: f64,
        npat_b: f64,
    ) -> EnrichedPitQuarterRow {
        let (ey, em, ed) = quarter_end_ymd(fy, fq);
        let p_ms = ymd_to_utc_ms(ey, em, ed).unwrap();
        EnrichedPitQuarterRow {
            exchange: "HOSE".to_owned(),
            symbol: symbol.to_owned(),
            fiscal_year: fy,
            fiscal_quarter: fq,
            fye_month: canonical_vn_fye_month(symbol),
            period_end_ms: p_ms,
            published_at_ms: None,
            public_visible_ts_ms: 0,
            equity_vnd: Some(equity_b * 1_000_000_000.0),
            charter_capital_vnd: Some(charter_b * 1_000_000_000.0),
            share_premium_vnd: Some(apic_b * 1_000_000_000.0),
            npat_parent_vnd: Some(npat_b * 1_000_000_000.0),
            npat_total_vnd: Some(npat_b * 1_000_000_000.0),
            eps_ttm: None,
            eps_yoy_pct: None,
            roe_pct: None,
            net_profit_yoy_pct: None,
            dilution_pct: None,
            source: "unit_test".to_owned(),
        }
    }

    #[test]
    fn ias33_stock_dividend_preserves_true_eps_growth_while_external_rights_dilution_penalizes() {
        // Case A: FPT-style 20% stock dividend out of retained earnings (`Charter 10,000B -> 12,000B`,
        // `Equity 25,000B -> 30,500B` after +8,000B cumulative profit and 2,500B cash dividend).
        // Profit grew +25% (`1,600B -> 2,000B`). Under IAS-33, EPS YoY MUST be +25.0% (0% dilution)!
        let fpt_rows = compute_ias33_pit_metrics_for_symbol(vec![
            mk_raw_row("FPT", 2023, 3, 25_000.0, 10_000.0, 50.0, 1_600.0),
            mk_raw_row("FPT", 2023, 4, 26_500.0, 10_000.0, 50.0, 1_800.0),
            mk_raw_row("FPT", 2024, 1, 28_000.0, 10_000.0, 50.0, 1_900.0),
            mk_raw_row("FPT", 2024, 2, 29_000.0, 12_000.0, 50.0, 2_100.0),
            mk_raw_row("FPT", 2024, 3, 30_500.0, 12_000.0, 50.0, 2_000.0),
        ]);
        let q3_24 = fpt_rows.last().unwrap();
        assert!(q3_24.dilution_pct.unwrap() < 1e-6);
        assert!((q3_24.net_profit_yoy_pct.unwrap() - 25.0).abs() < 1e-3);
        assert!(
            (q3_24.eps_yoy_pct.unwrap() - 25.0).abs() < 1e-3,
            "Stock dividend from retained earnings must NOT penalize IAS-33 EPS YoY, got {:?}",
            q3_24.eps_yoy_pct
        );
        assert!(q3_24.roe_pct.unwrap() > 25.0);

        // Case B: Dilutive 1:1 par-value rights issue (`Charter 5,000B -> 10,000B`, +5,000B external equity,
        // while quarterly profit only grew +20% `100B -> 120B` -> per-share EPS actually FELL -40%!).
        let dil_rows = compute_ias33_pit_metrics_for_symbol(vec![
            mk_raw_row("CEO", 2023, 3, 6_000.0, 5_000.0, 0.0, 100.0),
            mk_raw_row("CEO", 2023, 4, 6_100.0, 5_000.0, 0.0, 100.0),
            mk_raw_row("CEO", 2024, 1, 6_200.0, 5_000.0, 0.0, 100.0),
            mk_raw_row("CEO", 2024, 2, 11_300.0, 10_000.0, 0.0, 100.0),
            mk_raw_row("CEO", 2024, 3, 11_420.0, 10_000.0, 0.0, 120.0),
        ]);
        let ceo_q3 = dil_rows.last().unwrap();
        assert!((ceo_q3.dilution_pct.unwrap() - 100.0).abs() < 1e-3);
        assert!((ceo_q3.net_profit_yoy_pct.unwrap() - 20.0).abs() < 1e-3);
        assert!(
            (ceo_q3.eps_yoy_pct.unwrap() - (-40.0)).abs() < 1e-3,
            "1:1 external rights offering with only +20% profit must show -40% diluted EPS YoY, got {:?}",
            ceo_q3.eps_yoy_pct
        );
    }

    #[test]
    fn negative_earnings_and_negative_equity_never_produce_false_positive_growth_or_roe() {
        // Negative equity (`-10,000B`) + TTM loss (`-2,000B`) -> ROE must be `-100%`, NEVER `+20%`!
        // Loss `-500B -> -100B` (still losing money) -> `eps_yoy_pct` must be `None`, NEVER `+80%`!
        // Loss `-100B -> -500B` (deepening loss) -> `eps_yoy_pct` must be negative, NEVER `+400%`!
        let rows = compute_ias33_pit_metrics_for_symbol(vec![
            mk_raw_row("HVN", 2022, 3, -8_000.0, 22_000.0, 0.0, -500.0),
            mk_raw_row("HVN", 2022, 4, -8_500.0, 22_000.0, 0.0, -100.0),
            mk_raw_row("HVN", 2023, 1, -9_000.0, 22_000.0, 0.0, -400.0),
            mk_raw_row("HVN", 2023, 2, -9_500.0, 22_000.0, 0.0, -300.0),
            mk_raw_row("HVN", 2023, 3, -9_600.0, 22_000.0, 0.0, -100.0),
            mk_raw_row("HVN", 2023, 4, -10_100.0, 22_000.0, 0.0, -500.0),
        ]);
        let q3_23 = &rows[4]; // -500B -> -100B (still losing!)
        assert_eq!(q3_23.eps_yoy_pct, None);
        assert_eq!(q3_23.roe_pct, Some(-100.0));
        assert!(q3_23.eps_ttm.unwrap() < 0.0);

        let q4_23 = &rows[5]; // -100B -> -500B (deepening loss!)
        assert!(q4_23.eps_yoy_pct.unwrap() < 0.0);
        assert_eq!(q4_23.roe_pct, Some(-100.0));
    }

    #[test]
    fn csv_and_sha256_manifest_roundtrip_and_tamper_detection_work_in_isolated_tempdir() {
        let dir = tempfile::tempdir().unwrap();
        let csv_path = dir.path().join(DEFAULT_PIT_BCTC_CSV_FILENAME);
        let db_path = dir.path().join("sumi_market.db");
        let store = SqliteMarketStore::open(&db_path).unwrap();

        let enriched = compute_ias33_pit_metrics_for_symbol(vec![
            mk_raw_row("FPT", 2023, 3, 25_000.0, 10_000.0, 50.0, 1_600.0),
            mk_raw_row("FPT", 2023, 4, 26_500.0, 10_000.0, 50.0, 1_800.0),
            mk_raw_row("FPT", 2024, 1, 28_000.0, 10_000.0, 50.0, 1_900.0),
            mk_raw_row("FPT", 2024, 2, 29_000.0, 12_000.0, 50.0, 2_100.0),
            mk_raw_row("FPT", 2024, 3, 30_500.0, 12_000.0, 50.0, 2_000.0),
        ]);
        let mf = write_pit_bctc_csv_and_manifest(&csv_path, &enriched, [2023, 2024]).unwrap();
        assert_eq!(mf.total_records, 5);
        assert_eq!(mf.distinct_symbols, 1);

        let summary = import_pit_bctc_csv_to_store(&csv_path, &store).unwrap();
        assert_eq!(summary.db_rows_upserted, 5);
        assert!(summary.manifest_path.is_some());
        assert_eq!(store.count_pit_quarterly_fundamentals().unwrap(), 5);

        // Tamper with the CSV and verify `import_pit_bctc_csv_to_store` rejects the SHA-256 mismatch!
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&csv_path)
            .unwrap();
        writeln!(
            f,
            "HOSE,FPT,2024,4,12,2024-12-31,1735603200000,,,,1743379200000,,,,,,,,,,tampered"
        )
        .unwrap();
        drop(f);
        assert!(import_pit_bctc_csv_to_store(&csv_path, &store).is_err());
    }

    #[test]
    fn accumulated_deficit_never_fabricates_super_roe_and_zero_dilution_has_exact_eps_np_yoy_parity()
     {
        // 1. VC9-style accumulated deficit (`Charter = 120B`, `Equity = 11.4B` after -108.6B cumulative losses,
        //    `TTM Profit = 1.88B` -> `EPS_TTM = 156.7 VND/sh`): ROE MUST be bounded by par charter capital
        //    (`1.88 / 120 = 1.57%`), NEVER `1.88 / 6.9 = 27.3%`!
        let vc9 = compute_ias33_pit_metrics_for_symbol(vec![
            mk_raw_row("VC9", 2021, 4, 2.0, 120.0, 0.0, 0.01),
            mk_raw_row("VC9", 2022, 1, 3.0, 120.0, 0.0, 0.40),
            mk_raw_row("VC9", 2022, 2, 5.0, 120.0, 0.0, 0.45),
            mk_raw_row("VC9", 2022, 3, 8.0, 120.0, 0.0, 0.50),
            mk_raw_row("VC9", 2022, 4, 11.4, 120.0, 0.0, 0.53),
        ]);
        let vc9_q4 = vc9.last().unwrap();
        assert!(
            vc9_q4.roe_pct.unwrap() < 2.0,
            "Accumulated-deficit equity (11.4B << 120B charter) must report ~1.57% ROE on par, got {:?}",
            vc9_q4.roe_pct
        );
        // Zero dilution (`120B -> 120B` charter capital): `eps_yoy_pct` MUST equal `net_profit_yoy_pct` exactly!
        assert_eq!(vc9_q4.dilution_pct, Some(0.0));
        assert!(
            (vc9_q4.eps_yoy_pct.unwrap() - vc9_q4.net_profit_yoy_pct.unwrap()).abs() < 1e-9,
            "0% dilution company must have exact eps_yoy_pct == net_profit_yoy_pct ({:?} vs {:?})",
            vc9_q4.eps_yoy_pct,
            vc9_q4.net_profit_yoy_pct
        );

        // 2. Non-December FYE (`HSG` fye=9, `SBT` fye=6) statutory lag check across Q2 & Q4:
        let hsg = compute_ias33_pit_metrics_for_symbol(vec![
            mk_raw_row("HSG", 2024, 1, 10_800.0, 6_160.0, 150.0, 319.0),
            mk_raw_row("HSG", 2024, 2, 11_050.0, 6_160.0, 150.0, 273.0),
            mk_raw_row("HSG", 2024, 3, 10_900.0, 6_160.0, 150.0, -186.0),
            mk_raw_row("HSG", 2024, 4, 11_100.0, 6_160.0, 150.0, 165.0),
        ]);
        assert_eq!(
            hsg[0].public_visible_ts_ms - hsg[0].period_end_ms,
            60 * DAY_MS
        ); // 03-31 semi-annual
        assert_eq!(
            hsg[1].public_visible_ts_ms - hsg[1].period_end_ms,
            45 * DAY_MS
        ); // 06-30 regular Q3
        assert_eq!(
            hsg[2].public_visible_ts_ms - hsg[2].period_end_ms,
            90 * DAY_MS
        ); // 09-30 annual FYE
        assert_eq!(
            hsg[3].public_visible_ts_ms - hsg[3].period_end_ms,
            45 * DAY_MS
        ); // 12-31 regular Q1
    }

    #[test]
    fn v331_incremental_pit_bctc_splices_8_prior_sqlite_quarters_and_enforces_append_only_seal() {
        let dir = tempfile::tempdir().unwrap();
        let store = SqliteMarketStore::open(dir.path().join("sumi_v331_bctc.db")).unwrap();

        // 1. Seed 8 contiguous prior quarters (`2023 Q1 .. 2024 Q4`) + 2 sealed quarters (`2025 Q1..Q2`) into SQLite!
        let seed_rows = compute_ias33_pit_metrics_for_symbol(vec![
            mk_raw_row("FPT", 2023, 1, 22_000.0, 10_000.0, 50.0, 1_400.0),
            mk_raw_row("FPT", 2023, 2, 23_200.0, 10_000.0, 50.0, 1_500.0),
            mk_raw_row("FPT", 2023, 3, 24_500.0, 10_000.0, 50.0, 1_600.0),
            mk_raw_row("FPT", 2023, 4, 26_000.0, 10_000.0, 50.0, 1_700.0),
            mk_raw_row("FPT", 2024, 1, 27_400.0, 10_000.0, 50.0, 1_750.0),
            mk_raw_row("FPT", 2024, 2, 28_900.0, 10_000.0, 50.0, 1_875.0),
            mk_raw_row("FPT", 2024, 3, 30_500.0, 10_000.0, 50.0, 2_000.0),
            mk_raw_row("FPT", 2024, 4, 32_200.0, 10_000.0, 50.0, 2_125.0),
            // First-reported 2025 Q1 & Q2 (+20% YoY):
            mk_raw_row("FPT", 2025, 1, 33_800.0, 10_000.0, 50.0, 2_100.0),
            mk_raw_row("FPT", 2025, 2, 35_500.0, 10_000.0, 50.0, 2_250.0),
        ]);
        let sealed_q1_25_yoy = seed_rows[8].eps_yoy_pct.expect("2025 Q1 EPS YoY");
        let sealed_q2_25_yoy = seed_rows[9].eps_yoy_pct.expect("2025 Q2 EPS YoY");
        assert!((sealed_q1_25_yoy - 20.0).abs() < 1e-3);
        assert!((sealed_q2_25_yoy - 20.0).abs() < 1e-3);

        let inserted = store
            .upsert_enriched_pit_quarterly_fundamentals(&seed_rows, true, 1_750_000_000_000)
            .unwrap();
        assert_eq!(inserted, 10);

        // 2. Simulate incremental EOD sync for `[2025, 2026]` where upstream ONLY returns `2025..2026`
        //    (NO `2023..2024` rows!), attempts a post-audit restatement on `2025 Q2` (`2_250B -> 900B`!),
        //    and discloses new `2025 Q3`, `2025 Q4`, `2026 Q1`:
        let existing_sqlite = store
            .load_all_enriched_pit_quarterly_fundamentals()
            .unwrap();
        let mut incoming: BTreeMap<String, Vec<EnrichedPitQuarterRow>> = BTreeMap::new();
        incoming.insert(
            "FPT".to_owned(),
            vec![
                mk_raw_row("FPT", 2025, 1, 33_800.0, 10_000.0, 50.0, 2_100.0),
                // Hostile post-audit restatement on sealed 2025 Q2:
                mk_raw_row("FPT", 2025, 2, 34_150.0, 10_000.0, 50.0, 900.0),
                // Brand-new quarters in 2025..2026 (+25% YoY vs 2024 Q3/Q4 in SQLite!):
                mk_raw_row("FPT", 2025, 3, 37_400.0, 10_000.0, 50.0, 2_500.0),
                mk_raw_row("FPT", 2025, 4, 39_500.0, 10_000.0, 50.0, 2_656.25),
                mk_raw_row("FPT", 2026, 1, 41_800.0, 10_000.0, 50.0, 2_625.0),
            ],
        );

        let window_out = splice_and_enrich_incremental_pit_bctc(
            &existing_sqlite,
            incoming,
            MIN_SQLITE_LOOKBACK_QUARTERS,
            2025,
            2026,
        );
        assert_eq!(window_out.len(), 5);
        // Only the 3 brand-new quarters (`2025 Q3`, `2025 Q4`, `2026 Q1`) are newly inserted in SQLite!
        let newly_written = store
            .upsert_enriched_pit_quarterly_fundamentals(&window_out, true, 1_760_000_000_000)
            .unwrap();
        assert_eq!(newly_written, 3);

        let all_after = store
            .query_pit_quarterly_fundamentals_at("FPT", i64::MAX / 4)
            .unwrap();
        let find_q = |fy: i32, fq: u8| {
            all_after
                .iter()
                .find(|r| r.fiscal_year == fy && r.fiscal_quarter == fq)
                .unwrap()
        };
        // Invariant A: `2025 Q1..Q4` NEVER become NULL!
        for q in 1..=4 {
            let rec = find_q(2025, q);
            assert!(
                rec.eps_yoy_pct.is_some() && rec.roe_pct.is_some() && rec.dilution_pct.is_some(),
                "2025 Q{q} metrics must NEVER become NULL during incremental [2025, 2026] sync: {rec:?}"
            );
        }
        // Invariant B: First-reported 2025 Q2 (+20.0%) is immune to post-audit restatement AND NULL clobber!
        assert!((find_q(2025, 2).eps_yoy_pct.unwrap() - 20.0).abs() < 1e-3);
        // Invariant C: Newly appended 2025 Q3 & Q4 compute exact +25.0% YoY from 2024 Q3/Q4 spliced from SQLite!
        assert!((find_q(2025, 3).eps_yoy_pct.unwrap() - 25.0).abs() < 1e-3);
        assert!((find_q(2025, 4).eps_yoy_pct.unwrap() - 25.0).abs() < 1e-3);
        // Invariant D: Newly appended 2026 Q1 computes exact +25.0% YoY vs first-reported 2025 Q1 (2_100B -> 2_625B)!
        assert!((find_q(2026, 1).eps_yoy_pct.unwrap() - 25.0).abs() < 1e-3);

        // 3. Invariant E: Incremental CSV merge (`merge_append_only_pit_csv_rows`) NEVER wipes prior years (`2023..2024`)
        //    when `out_csv_path` already exists on disk, AND late `published_at_ms` advances `public_visible_ts_ms` monotonically!
        let csv_path = dir.path().join("vn_pit_quarterly_bctc_2005_2026.csv");
        let init_mf = write_pit_bctc_csv_and_manifest(&csv_path, &seed_rows, [2023, 2025]).unwrap();
        assert_eq!(init_mf.total_records, 10);
        let parsed_existing_csv = parse_pit_bctc_csv_grouped(&csv_path).unwrap();
        let (merged_csv, merged_span) =
            merge_append_only_pit_csv_rows(parsed_existing_csv, &window_out, [2025, 2026]);
        assert_eq!(merged_span, [2023, 2026]);
        assert_eq!(
            merged_csv.len(),
            13,
            "All 8 historical 2023..2024 quarters + 2 sealed 2025 Q1..Q2 + 3 new 2025 Q3..2026 Q1 must be preserved!"
        );
        let q2_25_csv = merged_csv
            .iter()
            .find(|r| r.fiscal_year == 2025 && r.fiscal_quarter == 2)
            .unwrap();
        assert!((q2_25_csv.eps_yoy_pct.unwrap() - 20.0).abs() < 1e-3);

        // Late filing timestamp (`+65d` > `+45d` statutory floor) on a row initially sealed with `published_at_ms = None`:
        let mut unpub_row = mk_raw_row("VCB", 2025, 1, 180_000.0, 55_000.0, 0.0, 8_500.0);
        unpub_row.published_at_ms = None;
        unpub_row.public_visible_ts_ms = unpub_row.period_end_ms + 45 * DAY_MS;
        unpub_row.eps_ttm = Some(6_000.0);
        store
            .upsert_enriched_pit_quarterly_fundamentals(
                std::slice::from_ref(&unpub_row),
                true,
                1_750_000_000_000,
            )
            .unwrap();
        let mut late_inc = unpub_row.clone();
        late_inc.published_at_ms = Some(unpub_row.period_end_ms + 65 * DAY_MS);
        late_inc.public_visible_ts_ms = unpub_row.period_end_ms + 65 * DAY_MS;
        let ex_vcb = store
            .load_all_enriched_pit_quarterly_fundamentals()
            .unwrap();
        let mut inc_vcb = BTreeMap::new();
        inc_vcb.insert("VCB".to_owned(), vec![late_inc]);
        let spliced_vcb = splice_and_enrich_incremental_pit_bctc(
            &ex_vcb,
            inc_vcb,
            MIN_SQLITE_LOOKBACK_QUARTERS,
            2025,
            2025,
        );
        let vcb_spliced_row = spliced_vcb
            .iter()
            .find(|r| r.symbol == "VCB")
            .expect("VCB row in spliced_vcb");
        assert_eq!(
            vcb_spliced_row.public_visible_ts_ms,
            unpub_row.period_end_ms + 65 * DAY_MS
        );
        store
            .upsert_enriched_pit_quarterly_fundamentals(&spliced_vcb, true, 1_760_000_000_000)
            .unwrap();
        let vcb_after = store
            .query_pit_quarterly_fundamentals_at("VCB", i64::MAX / 4)
            .unwrap();
        assert_eq!(
            vcb_after[0].public_visible_ts_ms,
            unpub_row.period_end_ms + 65 * DAY_MS,
            "SQLite ON CONFLICT must advance public_visible_ts_ms when late published_at_ms fills NULL"
        );
    }

    #[test]
    fn six_shard_vndirect_classification_ytd_cf_decumulation_and_59col_roundtrip_work() {
        assert_eq!(
            classify_vndirect_consolidated_item(3, 22230),
            Some((VndirectStatementKind::CashFlow, 2, 2, true)),
            "Depreciation 22230 on CF model 3 must be classified as CashFlow with .abs()"
        );
        assert_eq!(
            classify_vndirect_consolidated_item(3, 22509),
            Some((VndirectStatementKind::CashFlow, 2, 1, true)),
            "CF Interest 22509 must be classified as CashFlow fallback with .abs()"
        );
        assert_eq!(
            classify_vndirect_consolidated_item(102, 421900),
            Some((VndirectStatementKind::IncomeStatement, 2, 2, false)),
            "Bank NII 421900 on Bank IS model 102 must be classified"
        );
        assert_eq!(
            classify_vndirect_consolidated_item(91, 610006),
            Some((VndirectStatementKind::CashFlow, 2, 2, true)),
            "Securities CapEx 610006 on CF model 91 must be classified with .abs()"
        );
        assert!(classify_vndirect_consolidated_item(5, 14000).is_none());
        assert!(classify_vndirect_consolidated_item(1, 13200).is_none());
        assert!(classify_vndirect_consolidated_item(2, 21100).is_none());
        assert!(classify_vndirect_consolidated_item(3, 31200).is_none());

        let mut cell = RawStatementCell::default();
        apply_vndirect_cell_item(
            &mut cell,
            VndirectStatementKind::CashFlow,
            2,
            2,
            32100,
            120.0,
        );
        apply_vndirect_cell_item(
            &mut cell,
            VndirectStatementKind::CashFlow,
            2,
            2,
            610006,
            30.0,
        );
        assert_eq!(cell.extra.capex_vnd, Some(150.0));

        let mk_cf_q =
            |fq: u8, cfo: f64, capex: f64, cb: f64, ce: f64| PitThreeStatementQuarterRow {
                base: mk_raw_row("FPT", 2025, fq, 30_000.0, 12_000.0, 50.0, 2_000.0),
                extra: PitThreeStatementExtra {
                    cfo_vnd: Some(cfo),
                    capex_vnd: Some(capex),
                    cash_begin_vnd: Some(cb),
                    cash_end_vnd: Some(ce),
                    ..PitThreeStatementExtra::default()
                },
            };
        let mut single_q = vec![
            mk_cf_q(
                1,
                1_000_000_000.0,
                200_000_000.0,
                5_000_000_000.0,
                5_800_000_000.0,
            ),
            mk_cf_q(
                2,
                1_400_000_000.0,
                300_000_000.0,
                5_800_000_000.0,
                6_900_000_000.0,
            ),
        ];
        decumulate_ytd_cash_flows_for_symbol_rows(&mut single_q);
        assert_eq!(single_q[1].extra.cfo_vnd, Some(1_400_000_000.0));
        assert_eq!(single_q[1].extra.capex_vnd, Some(300_000_000.0));

        let mut ytd_q = vec![
            mk_cf_q(
                1,
                1_000_000_000.0,
                200_000_000.0,
                5_000_000_000.0,
                5_800_000_000.0,
            ),
            mk_cf_q(
                2,
                2_400_000_000.0,
                500_000_000.0,
                5_000_000_000.0,
                6_900_000_000.0,
            ),
            mk_cf_q(
                3,
                3_900_000_000.0,
                900_000_000.0,
                5_000_000_000.0,
                8_000_000_000.0,
            ),
        ];
        decumulate_ytd_cash_flows_for_symbol_rows(&mut ytd_q);
        assert_eq!(ytd_q[1].extra.cfo_vnd, Some(1_400_000_000.0));
        assert_eq!(ytd_q[1].extra.capex_vnd, Some(300_000_000.0));
        assert_eq!(ytd_q[2].extra.cfo_vnd, Some(1_500_000_000.0));
        assert_eq!(ytd_q[2].extra.capex_vnd, Some(400_000_000.0));

        let dir = tempfile::tempdir().unwrap();
        let store = SqliteMarketStore::open(dir.path().join("sumi_59col.db")).unwrap();

        let mut bsr_old = mk_raw_row("BSR", 2025, 4, 57_000.0, 31_005.0, 0.0, 2_200.0);
        bsr_old.exchange = "UPCOM".to_owned();
        bsr_old.published_at_ms = None;
        bsr_old.public_visible_ts_ms = bsr_old.period_end_ms + 90 * DAY_MS;
        store
            .upsert_enriched_pit_quarterly_fundamentals(&[bsr_old.clone()], true, 100)
            .unwrap();

        store
            .upsert_symbol(&ResolvedSymbol::from_cafef_vn_ticker("HOSE", "BSR", false))
            .unwrap();

        let mut bsr_new_base = bsr_old.clone();
        bsr_new_base.exchange = "HOSE".to_owned();
        bsr_new_base.published_at_ms = Some(bsr_old.period_end_ms + 25 * DAY_MS);
        let bsr_full = PitThreeStatementQuarterRow {
            base: bsr_new_base,
            extra: PitThreeStatementExtra {
                total_assets_vnd: Some(88_000_000_000_000.0),
                cfo_vnd: Some(4_500_000_000_000.0),
                net_revenue_vnd: Some(32_000_000_000_000.0),
                depreciation_vnd: Some(620_000_000_000.0),
                note_metrics_json: Some("{\"nim\":3.45}".to_owned()),
                ..PitThreeStatementExtra::default()
            },
        };
        store
            .upsert_full_pit_quarterly_fundamentals(&[bsr_full], true, 200)
            .unwrap();

        let legacy_csv = dir.path().join("legacy_22col.csv");
        write_pit_bctc_csv_and_manifest(&legacy_csv, &[bsr_old.clone()], [2025, 2025]).unwrap();
        import_pit_bctc_csv_to_store(&legacy_csv, &store).unwrap();

        let rows = store
            .query_full_pit_quarterly_fundamentals_at("BSR", bsr_old.period_end_ms + 30 * DAY_MS)
            .unwrap();
        assert_eq!(
            rows.len(),
            1,
            "BSR Q4 filing at +25d must be visible at +30d without duplicate UPCOM/HOSE rows"
        );
        assert_eq!(rows[0].base.exchange, "HOSE");
        assert_eq!(
            rows[0].base.public_visible_ts_ms,
            bsr_old.period_end_ms + 25 * DAY_MS
        );
        assert_eq!(rows[0].extra.total_assets_vnd, Some(88_000_000_000_000.0));
        assert_eq!(rows[0].extra.cfo_vnd, Some(4_500_000_000_000.0));
        assert_eq!(
            rows[0].extra.note_metrics_json.as_deref(),
            Some("{\"nim\":3.45}")
        );
    }

    #[test]
    fn vietcap_bank_note_nob_and_bsb_derive_casa_npl_llr_and_ttm_nim() {
        let mut cell = RawStatementCell {
            exchange: "HOSE".to_owned(),
            symbol: "VCB".to_owned(),
            fiscal_year: 2026,
            fiscal_quarter: 3,
            fye_month: 12,
            ..RawStatementCell::default()
        };
        let bs_map: serde_json::Map<String, serde_json::Value> =
            serde_json::from_value(serde_json::json!({
                "bsb95": 2_682_408_935_000_000.0,
                "bsb104": 1_816_093_286_000_000.0,
                "bsb105": -31_168_107_000_000.0,
                "bsb113": 1_650_000_000_000_000.0
            }))
            .unwrap();
        apply_vietcap_quarter_fields(&mut cell, &bs_map, "BALANCE_SHEET");

        let note_map: serde_json::Map<String, serde_json::Value> =
            serde_json::from_value(serde_json::json!({
                "nob39": 1_816_093_286_000_000.0,
                "nob42": 2_331_197_000_000.0,
                "nob43": 9_253_920_000_000.0,
                "nob44": 1_232_221_000_000.0,
                "nob65": 1_650_000_000_000_000.0,
                "nob66": 530_000_000_000_000.0,
                "nob69": 12_000_000_000_000.0,
                "nob70": 3_655_000_000_000.0
            }))
            .unwrap();
        apply_vietcap_quarter_fields(&mut cell, &note_map, "NOTE");

        let parsed: serde_json::Value =
            serde_json::from_str(cell.extra.note_metrics_json.as_deref().unwrap()).unwrap();
        assert_eq!(parsed["casa_pct"].as_f64(), Some(33.07));
        assert_eq!(parsed["npl_pct"].as_f64(), Some(0.71));
        assert_eq!(parsed["llr_pct"].as_f64(), Some(243.17));

        let mut q_map = BTreeMap::new();
        for (fq, nii, ta) in [
            (1_u8, 19_000_000_000_000.0, 2_500_000_000_000_000.0),
            (2_u8, 19_500_000_000_000.0, 2_550_000_000_000_000.0),
            (3_u8, 20_000_000_000_000.0, 2_600_000_000_000_000.0),
            (4_u8, 21_500_000_000_000.0, 2_750_000_000_000_000.0),
        ] {
            q_map.insert(
                (2025, fq),
                PitThreeStatementExtra {
                    bank_nii_vnd: Some(nii),
                    total_assets_vnd: Some(ta),
                    note_metrics_json: if fq == 4 {
                        cell.extra.note_metrics_json.clone()
                    } else {
                        None
                    },
                    ..PitThreeStatementExtra::default()
                },
            );
        }
        enrich_bank_ttm_nim_on_quarter_map(&mut q_map);
        let q4_notes: serde_json::Value =
            serde_json::from_str(q_map[&(2025, 4)].note_metrics_json.as_deref().unwrap()).unwrap();
        assert_eq!(q4_notes["casa_pct"].as_f64(), Some(33.07));
        assert_eq!(q4_notes["nim_pct"].as_f64(), Some(3.08));
    }

    #[test]
    fn vndirect_icb_classification_rejects_level1_8000_and_prefers_level4() {
        let raw_rows: Vec<VndIndustryClassificationRowDto> =
            serde_json::from_value(serde_json::json!([
                {
                    "industryCode": "8000",
                    "industryLevel": 1,
                    "vietnameseName": "Tài chính",
                    "codeList": "VCB,BVB,VHM,VIC,NVL,DIG,DXG,SSI"
                },
                {
                    "industryCode": "8600",
                    "industryLevel": "2",
                    "vietnameseName": "Bất động sản",
                    "codeList": "VHM,VIC,NVL,DIG,DXG"
                },
                {
                    "industryCode": "8633",
                    "industryLevel": 4.0,
                    "vietnameseName": "Bất động sản",
                    "codeList": "VHM,VIC,NVL,DIG,DXG"
                },
                {
                    "industryCode": "8355",
                    "industryLevel": 4,
                    "vietnameseName": "Ngân hàng",
                    "codeList": "VCB,BVB,ABB"
                }
            ]))
            .unwrap();
        let map = parse_vnd_industry_classification_rows(&raw_rows);
        for re_sym in ["VHM", "VIC", "NVL", "DIG", "DXG"] {
            assert_eq!(
                map.get(re_sym).map(|(c, _)| c.as_str()),
                Some("8633"),
                "Real estate {re_sym} must resolve to L4 8633 and never L1 8000"
            );
        }
        assert_eq!(map.get("BVB").map(|(c, _)| c.as_str()), Some("8355"));

        // Verify `"totalPages": null` deserializes cleanly on page >= 2
        let page_null: VndFinfoPageDto<VndFinancialStatementRowDto> =
            serde_json::from_value(serde_json::json!({ "totalPages": null, "data": [] })).unwrap();
        assert_eq!(page_null.total_pages, None);

        // Verify `merge_earliest_valid_published_ms` preserves +24d VNDirect filing over +88d Vietcap audit
        let q4_end = ymd_to_utc_ms(2024, 12, 31).unwrap();
        let vnd_jan24 = ymd_to_utc_ms(2025, 1, 24).unwrap();
        let vcap_mar29 = ymd_to_utc_ms(2025, 3, 29).unwrap();
        assert_eq!(
            merge_earliest_valid_published_ms(q4_end, Some(vnd_jan24), Some(vcap_mar29)),
            Some(vnd_jan24)
        );
        assert_eq!(
            merge_earliest_valid_published_ms(q4_end, Some(vcap_mar29), Some(vnd_jan24)),
            Some(vnd_jan24)
        );
    }
}
