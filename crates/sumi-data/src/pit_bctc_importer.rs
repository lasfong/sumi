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
    PitQuarterlyFundamentalRecord, SqliteMarketStore, canonical_vn_fye_month,
    compute_pit_public_visible_ts_ms_with_fye,
};
use crate::types::{ResolvedSymbol, normalize_exchange_alias};

const DAY_MS: i64 = 86_400_000;
const VNDIRECT_MIGRATION_2019_START_MS: i64 = 1_575_158_400_000; // 2019-12-01 00:00:00 UTC
const VNDIRECT_MIGRATION_2019_END_MS: i64 = 1_575_331_199_000; // 2019-12-02 23:59:59 UTC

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
            max_gap_fill_symbols: 180,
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
                merged.published_at_ms = merged.published_at_ms.or(inc.published_at_ms);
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
                // First-reported / append-only lock: NEVER overwrite sealed non-NULL metrics or visibility lag!
                // If `sealed` lacked `published_at_ms` and a late filing timestamp arrives, advance `public_visible_ts_ms`
                // monotonically so `public_visible_ts_ms >= published_at_ms` always holds.
                let had_sealed_pub_ms = sealed.published_at_ms.is_some();
                row.exchange = sealed.exchange.clone();
                row.fye_month = sealed.fye_month;
                row.period_end_ms = sealed.period_end_ms;
                row.published_at_ms = sealed.published_at_ms.or(row.published_at_ms);
                row.public_visible_ts_ms = if had_sealed_pub_ms {
                    sealed.public_visible_ts_ms
                } else {
                    sealed.public_visible_ts_ms.max(row.public_visible_ts_ms)
                };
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
                let had_pub_ms = ex.published_at_ms.is_some();
                ex.published_at_ms = ex.published_at_ms.or(inc.published_at_ms);
                if !had_pub_ms {
                    ex.public_visible_ts_ms = ex.public_visible_ts_ms.max(inc.public_visible_ts_ms);
                }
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

#[derive(Debug, Clone, Default)]
struct RawStatementCell {
    exchange: String,
    symbol: String,
    fiscal_year: i32,
    fiscal_quarter: u8,
    fye_month: u8,
    period_end_ms: i64,
    published_at_ms: Option<i64>,
    bs_priority: u8,
    is_priority: u8,
    equity_vnd: Option<f64>,
    charter_capital_vnd: Option<f64>,
    share_premium_vnd: Option<f64>,
    npat_parent_vnd: Option<f64>,
    npat_total_vnd: Option<f64>,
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

/// Classifies a VNDirect `modelType` into `(is_balance_sheet, priority)` (`0` = reject!).
///
/// Rejects analyst forecast models (`33, 34`), highlights (`20, 120, 221, 420`), and notes (`4, 92`).
#[inline]
fn vndirect_model_priority(model_type: i32, item_code: i32) -> Option<(bool, u8)> {
    match (model_type, item_code) {
        // Primary VAS Balance Sheet templates: Corporate (1), Securities (89, 201), Bank (101), Insurance (411)
        (1 | 89 | 201 | 101 | 411, 14000 | 14110 | 14120) => Some((true, 2)),
        // Secondary Web Balance Sheet templates
        (11 | 111, 14000 | 14110 | 14120) => Some((true, 1)),
        // Primary VAS Income Statement templates: Corporate (2), Securities (90, 202), Bank (102), Insurance (412)
        (2 | 90 | 202 | 102 | 412, 23000 | 23003) => Some((false, 2)),
        // Secondary Web Income Statement templates
        (12 | 112, 23000 | 23003) => Some((false, 1)),
        _ => None,
    }
}

/// Extracts a genuine Point-in-Time disclosure timestamp from VNDirect `createdDate` / `modifiedDate`,
/// filtering out VNDirect's `2019-12-01` historical DB migration timestamp and multi-year historical backfills.
#[inline]
fn sanitize_vndirect_published_ms(
    period_end_ms: i64,
    created_date: Option<&str>,
    modified_date: Option<&str>,
) -> Option<i64> {
    let created_ms = created_date.and_then(parse_date_prefix_ms);
    let modified_ms = modified_date.and_then(parse_date_prefix_ms);

    if let Some(c_ms) = created_ms {
        let is_migration_2019 =
            (VNDIRECT_MIGRATION_2019_START_MS..=VNDIRECT_MIGRATION_2019_END_MS).contains(&c_ms);
        if !is_migration_2019
            && c_ms > period_end_ms
            && c_ms <= period_end_ms.saturating_add(365 * DAY_MS)
        {
            return Some(c_ms);
        }
    }
    if let Some(m_ms) = modified_ms {
        let is_migration_2019 =
            (VNDIRECT_MIGRATION_2019_START_MS..=VNDIRECT_MIGRATION_2019_END_MS).contains(&m_ms);
        if !is_migration_2019
            && m_ms > period_end_ms
            && m_ms <= period_end_ms.saturating_add(180 * DAY_MS)
        {
            return Some(m_ms);
        }
    }
    None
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
        let floor_vis = compute_pit_public_visible_ts_ms_with_fye(
            rows[i].period_end_ms,
            rows[i].fiscal_quarter,
            eff_fye,
            rows[i].published_at_ms,
        );
        rows[i].public_visible_ts_ms = if rows[i].published_at_ms.is_some() {
            floor_vis
        } else {
            floor_vis.max(rows[i].public_visible_ts_ms)
        };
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
    total_pages: usize,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VndFinancialStatementRowDto {
    code: String,
    item_code: f64,
    model_type: f64,
    numeric_value: Option<f64>,
    fiscal_date: String,
    created_date: Option<String>,
    modified_date: Option<String>,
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
        let mut req = client.get(url);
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
        parse_pit_bctc_csv_grouped(&cfg.out_csv_path).unwrap_or_default()
    } else {
        BTreeMap::new()
    };
    let mut existing_sqlite_by_sym = store
        .load_all_enriched_pit_quarterly_fundamentals()
        .unwrap_or_default();
    if !existing_out_csv_by_sym.is_empty() {
        for (sym, csv_rows) in &existing_out_csv_by_sym {
            let entry = existing_sqlite_by_sym.entry(sym.clone()).or_default();
            let known_q: HashSet<(i32, u8)> = entry
                .iter()
                .map(|r| (r.fiscal_year, r.fiscal_quarter))
                .collect();
            for cr in csv_rows {
                if !known_q.contains(&(cr.fiscal_year, cr.fiscal_quarter)) {
                    entry.push(cr.clone());
                }
            }
            entry.sort_by_key(|r| (r.fiscal_year, r.fiscal_quarter));
        }
    }
    let sqlite_lookback_ready_syms = existing_sqlite_by_sym
        .values()
        .filter(|rows| {
            rows.iter()
                .filter(|r| {
                    r.fiscal_year < cfg.from_year
                        && (r.equity_vnd.is_some()
                            || r.npat_parent_vnd.is_some()
                            || r.npat_total_vnd.is_some())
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

    // 1. Build `symbol -> exchange` map from local SqliteMarketStore + VNDirect `/v4/stocks`
    let mut sym_to_ex: HashMap<String, String> = HashMap::new();
    let mut local_equities: HashSet<String> = HashSet::new();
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

    if let Ok(stocks_page) = get_json_with_retry::<VndFinfoPageDto<VndStockMetaDto>>(
        &client,
        "https://api-finfo.vndirect.com.vn/v4/stocks?q=type:STOCK&size=5000",
        None,
        3,
    )
    .await
    {
        let mut icb_updates: Vec<(String, String, Option<String>, Option<String>)> = Vec::new();
        for s in stocks_page.data {
            let sym = s.code.trim().to_ascii_uppercase();
            if is_etf_or_non_equity_code(&sym) {
                continue;
            }
            if let Some(fl) = s.floor {
                let ex = normalize_exchange_alias(&fl);
                if matches!(ex.as_str(), "HOSE" | "HNX" | "UPCOM") {
                    if s.icb_code.as_ref().is_some_and(|c| !c.trim().is_empty())
                        || s.icb_name.as_ref().is_some_and(|n| !n.trim().is_empty())
                    {
                        icb_updates.push((ex.clone(), sym.clone(), s.icb_code, s.icb_name));
                    }
                    sym_to_ex.entry(sym).or_insert(ex);
                }
            }
        }
        if !icb_updates.is_empty() {
            let _ = store.enrich_vn_symbols_icb_metadata(&icb_updates);
        }
    }

    // 2. Detect non-December fiscal year-end symbols from VNDirect `reportType:ANNUAL` + canonical VN calendar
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
            if let Some((_, q, _)) = parse_fiscal_year_quarter(&r.fiscal_date) {
                let m = q * 3;
                if matches!(m, 3 | 6 | 9) {
                    fye_by_sym.insert(sym, m);
                }
            }
        }
    }

    // 3. Bulk-fetch all quarterly slices (`fetch_from_year..=to_year`, 4 quarters/year) from VNDirect Finfo v4
    let mut quarter_tasks = Vec::new();
    for yr in fetch_from_year..=cfg.to_year {
        for q in 1..=4_u8 {
            quarter_tasks.push((yr, q));
        }
    }

    info!(
        fetch_from_year,
        from_year = cfg.from_year,
        to_year = cfg.to_year,
        sqlite_lookback_ready_syms,
        quarters = quarter_tasks.len(),
        "fetching VNDirect Finfo v4 bulk quarterly BCTC slices"
    );

    let mut cells: BTreeMap<(String, i32, u8), RawStatementCell> = BTreeMap::new();
    let chunk_sz = cfg.concurrency.clamp(1, 8);
    for chunk in quarter_tasks.chunks(chunk_sz) {
        let mut handles = Vec::with_capacity(chunk.len());
        for &(yr, q) in chunk {
            let cli = client.clone();
            handles.push(tokio::spawn(async move {
                let (sy, sm, sd) = quarter_start_ymd(yr, q);
                let (ey, em, ed) = quarter_end_ymd(yr, q);
                let mut all_rows = Vec::new();
                let mut page = 1_usize;
                loop {
                    let url = format!(
                        "https://api-finfo.vndirect.com.vn/v4/financial_statements?q=reportType:QUARTER~fiscalDate:gte:{sy:04}-{sm:02}-{sd:02}~fiscalDate:lte:{ey:04}-{em:02}-{ed:02}~itemCode:14000,14110,14120,23000,23003&size=10000&page={page}"
                    );
                    let parsed: VndFinfoPageDto<VndFinancialStatementRowDto> =
                        get_json_with_retry(&cli, &url, None, 3).await?;
                    let total_pages = parsed.total_pages.max(1);
                    all_rows.extend(parsed.data);
                    if page >= total_pages {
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
                let Some(val) = r.numeric_value.filter(|v| v.is_finite()) else {
                    continue;
                };
                let sym = r.code.trim().to_ascii_uppercase();
                if is_etf_or_non_equity_code(&sym) {
                    continue;
                }
                let item_code = r.item_code.round() as i32;
                let model_type = r.model_type.round() as i32;
                let Some((is_bs, prio)) = vndirect_model_priority(model_type, item_code) else {
                    continue;
                };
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
                let fye = fye_by_sym
                    .get(&sym)
                    .copied()
                    .unwrap_or_else(|| canonical_vn_fye_month(&sym));
                let pub_ms = sanitize_vndirect_published_ms(
                    period_end_ms,
                    r.created_date.as_deref(),
                    r.modified_date.as_deref(),
                );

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
                            bs_priority: 0,
                            is_priority: 0,
                            equity_vnd: None,
                            charter_capital_vnd: None,
                            share_premium_vnd: None,
                            npat_parent_vnd: None,
                            npat_total_vnd: None,
                            source: "vndirect_finfo_v4".to_owned(),
                        });
                entry.period_end_ms = entry.period_end_ms.max(period_end_ms);
                if let Some(pm) = pub_ms {
                    entry.published_at_ms =
                        Some(entry.published_at_ms.map_or(pm, |cur| cur.min(pm)));
                }

                if is_bs && prio >= entry.bs_priority {
                    if prio > entry.bs_priority {
                        entry.bs_priority = prio;
                    }
                    match item_code {
                        14000 => entry.equity_vnd = Some(val),
                        14110 => entry.charter_capital_vnd = Some(val),
                        14120 => entry.share_premium_vnd = Some(val),
                        _ => {}
                    }
                } else if !is_bs && prio >= entry.is_priority {
                    if prio > entry.is_priority {
                        entry.is_priority = prio;
                    }
                    match item_code {
                        23000 => entry.npat_parent_vnd = Some(val),
                        23003 => entry.npat_total_vnd = Some(val),
                        _ => {}
                    }
                }
            }
        }
    }

    // 4. Targeted Vietcap IQ + CafeF `FinanceReport.ashx` gap-fill & disclosure date enrichment
    if cfg.enable_targeted_gap_fill && !local_equities.is_empty() {
        let mut q_cnt_by_sym: HashMap<String, usize> = HashMap::new();
        for (sym, _, _) in cells.keys() {
            *q_cnt_by_sym.entry(sym.clone()).or_default() += 1;
        }
        let mut gap_candidates: Vec<String> = local_equities
            .iter()
            .filter(|s| q_cnt_by_sym.get(*s).copied().unwrap_or(0) < 12)
            .cloned()
            .collect();
        gap_candidates.sort();
        // Also ensure canonical non-Dec FYE & major active leaders get Vietcap IQ `publicDate` enrichment
        for extra in [
            "HSG", "SBT", "GLT", "IDV", "FPT", "SSI", "VCB", "HPG", "MWG", "DGC", "PNJ", "TCB",
            "MBB", "ACB", "STB", "VND", "HVN", "DIG", "DXG", "NVL",
        ] {
            let s = extra.to_owned();
            if local_equities.contains(&s) && !gap_candidates.contains(&s) {
                gap_candidates.push(s);
            }
        }
        gap_candidates.truncate(cfg.max_gap_fill_symbols);

        info!(
            candidates = gap_candidates.len(),
            "running targeted Vietcap IQ & CafeF FinanceReport.ashx gap-fill and disclosure enrichment"
        );

        for chunk in gap_candidates.chunks(cfg.concurrency.clamp(1, 6)) {
            let mut handles = Vec::with_capacity(chunk.len());
            for sym in chunk {
                let cli = client.clone();
                let s = sym.clone();
                let need_cafef = q_cnt_by_sym.get(&s).copied().unwrap_or(0) == 0;
                let end_yr = cfg.to_year.max(2026);
                handles.push(tokio::spawn(async move {
                    let bs_url = format!(
                        "https://iq.vietcap.com.vn/api/iq-insight-service/v1/company/{s}/financial-statement?section=BALANCE_SHEET"
                    );
                    let is_url = format!(
                        "https://iq.vietcap.com.vn/api/iq-insight-service/v1/company/{s}/financial-statement?section=INCOME_STATEMENT"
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
                    (s, vcap_bs, vcap_is, cafef_is, cafef_bs)
                }));
            }

            for h in handles {
                let Ok((sym, vcap_bs, vcap_is, cafef_is, cafef_bs)) = h.await else {
                    continue;
                };
                let ex = sym_to_ex
                    .get(&sym)
                    .cloned()
                    .unwrap_or_else(|| "UPCOM".to_owned());
                let fye = fye_by_sym
                    .get(&sym)
                    .copied()
                    .unwrap_or_else(|| canonical_vn_fye_month(&sym));

                let mut apply_vietcap_map =
                    |quarters: Vec<serde_json::Map<String, serde_json::Value>>, is_bs: bool| {
                        for qm in quarters {
                            let Some(fy) = qm
                                .get("yearReport")
                                .and_then(serde_json::Value::as_i64)
                                .map(|v| v as i32)
                            else {
                                continue;
                            };
                            let Some(fq) = qm
                                .get("lengthReport")
                                .and_then(serde_json::Value::as_i64)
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
                                    pm > period_end_ms
                                        && pm <= period_end_ms.saturating_add(365 * DAY_MS)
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
                                    bs_priority: 0,
                                    is_priority: 0,
                                    equity_vnd: None,
                                    charter_capital_vnd: None,
                                    share_premium_vnd: None,
                                    npat_parent_vnd: None,
                                    npat_total_vnd: None,
                                    source: "vietcap_iq".to_owned(),
                                }
                            });
                            if let Some(pm) = pub_ms {
                                entry.published_at_ms =
                                    Some(entry.published_at_ms.map_or(pm, |cur| cur.min(pm)));
                            }
                            let get_f64 = |k: &str| -> Option<f64> {
                                qm.get(k)
                                    .and_then(serde_json::Value::as_f64)
                                    .filter(|v| v.is_finite() && v.abs() > 0.0)
                            };
                            if is_bs {
                                if entry.equity_vnd.is_none() {
                                    entry.equity_vnd =
                                        get_f64("bsa79").or_else(|| get_f64("bsa78"));
                                }
                                if entry.charter_capital_vnd.is_none() {
                                    entry.charter_capital_vnd =
                                        get_f64("bsa175").or_else(|| get_f64("bsa80"));
                                }
                                if entry.share_premium_vnd.is_none() {
                                    entry.share_premium_vnd = get_f64("bsa81");
                                }
                            } else {
                                if entry.npat_parent_vnd.is_none() {
                                    entry.npat_parent_vnd = get_f64("isa22");
                                }
                                if entry.npat_total_vnd.is_none() {
                                    entry.npat_total_vnd = get_f64("isa20");
                                }
                            }
                        }
                    };

                if let Some(vbs) = vcap_bs.and_then(|e| e.data) {
                    apply_vietcap_map(vbs.quarters, true);
                }
                if let Some(vis) = vcap_is.and_then(|e| e.data) {
                    apply_vietcap_map(vis.quarters, false);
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
                                published_at_ms: None,
                                bs_priority: 0,
                                is_priority: 0,
                                equity_vnd: None,
                                charter_capital_vnd: None,
                                share_premium_vnd: None,
                                npat_parent_vnd: None,
                                npat_total_vnd: None,
                                source: "cafef_financereport".to_owned(),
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
                                published_at_ms: None,
                                bs_priority: 0,
                                is_priority: 0,
                                equity_vnd: None,
                                charter_capital_vnd: None,
                                share_premium_vnd: None,
                                npat_parent_vnd: None,
                                npat_total_vnd: None,
                                source: "cafef_financereport".to_owned(),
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

    // 5. Group by symbol, compute IAS-33 / VAS-30 PIT metrics, and enforce Thông tư 96/2020/TT-BTC lags
    let mut grouped: BTreeMap<String, Vec<EnrichedPitQuarterRow>> = BTreeMap::new();
    for (_, c) in cells {
        if c.equity_vnd.is_none() && c.npat_parent_vnd.is_none() && c.npat_total_vnd.is_none() {
            continue;
        }
        let pub_vis_ms = compute_pit_public_visible_ts_ms_with_fye(
            c.period_end_ms,
            c.fiscal_quarter,
            c.fye_month,
            c.published_at_ms,
        );
        grouped
            .entry(c.symbol.clone())
            .or_default()
            .push(EnrichedPitQuarterRow {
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
            });
    }

    let all_enriched = splice_and_enrich_incremental_pit_bctc(
        &existing_sqlite_by_sym,
        grouped,
        MIN_SQLITE_LOOKBACK_QUARTERS,
        cfg.from_year,
        cfg.to_year,
    );

    // 6. Freeze immutable CSV + `manifest.json` (`SHA-256`) and hydrate `store` strictly append-only (`first-reported`),
    //    preserving all prior historical years when `cfg.out_csv_path` already exists on disk!
    let manifest = if existing_out_csv_by_sym.is_empty() {
        write_pit_bctc_csv_and_manifest(
            &cfg.out_csv_path,
            &all_enriched,
            [cfg.from_year, cfg.to_year],
        )?
    } else {
        let (merged_csv_rows, merged_span) = merge_append_only_pit_csv_rows(
            existing_out_csv_by_sym,
            &all_enriched,
            [cfg.from_year, cfg.to_year],
        );
        write_pit_bctc_csv_and_manifest(&cfg.out_csv_path, &merged_csv_rows, merged_span)?
    };
    let now_ms = Utc::now().timestamp_millis();
    let upserted = store.upsert_enriched_pit_quarterly_fundamentals(&all_enriched, true, now_ms)?;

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

fn parse_pit_bctc_csv_grouped(
    csv_path: &Path,
) -> Result<BTreeMap<String, Vec<EnrichedPitQuarterRow>>> {
    let file = std::fs::File::open(csv_path)?;
    let reader = BufReader::with_capacity(256 * 1024, file);
    let mut lines = reader.lines();
    let Some(header_res) = lines.next() else {
        return Err(DataError::Storage("Empty PIT BCTC CSV file".to_owned()));
    };
    let header_line = header_res?;
    let headers: Vec<String> = header_line
        .trim_start_matches('\u{feff}')
        .split(',')
        .map(|s| s.trim().to_ascii_lowercase())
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
    let idx_vis_ms = col_idx(&["public_visible_ts_ms"]);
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

    let mut grouped: BTreeMap<String, Vec<EnrichedPitQuarterRow>> = BTreeMap::new();

    for line_res in lines {
        let line = line_res?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let cols: Vec<&str> = trimmed.split(',').map(str::trim).collect();
        let get_str = |idx_opt: Option<usize>| -> Option<&str> {
            idx_opt
                .and_then(|i| cols.get(i).copied())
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
        let fye = get_str(idx_fye)
            .and_then(|s| s.parse::<u8>().ok())
            .filter(|m| matches!(m, 3 | 6 | 9 | 12))
            .unwrap_or_else(|| canonical_vn_fye_month(&sym));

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
        let public_visible_ts_ms =
            compute_pit_public_visible_ts_ms_with_fye(period_end_ms, fq, fye, published_at_ms)
                .max(get_i64(idx_vis_ms).unwrap_or(0));

        grouped
            .entry(sym.clone())
            .or_default()
            .push(EnrichedPitQuarterRow {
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
                source: get_str(idx_src).unwrap_or("offline_pit_csv").to_owned(),
            });
    }
    Ok(grouped)
}

/// Imports an offline Point-in-Time BCTC CSV (`--csv <path>`) into `store`, verifying a co-located
/// `manifest.json` (`SHA-256`) when present and recomputing missing `IAS-33 / VAS-30` metrics if
/// raw VAS statement columns (`equity_vnd, charter_capital_vnd, npat_parent_vnd`) are supplied.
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

    // Verify co-located `manifest.json` SHA-256 when matching `csv_file_name`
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

    let grouped = parse_pit_bctc_csv_grouped(csv_path)?;

    let mut final_rows = Vec::new();
    for (_, sym_rows) in grouped {
        let has_raw_accounting = sym_rows.iter().any(|r| {
            r.equity_vnd.is_some() || r.npat_parent_vnd.is_some() || r.npat_total_vnd.is_some()
        });
        let already_computed = sym_rows
            .iter()
            .any(|r| r.eps_yoy_pct.is_some() || r.roe_pct.is_some());
        if has_raw_accounting && !already_computed {
            final_rows.extend(compute_ias33_pit_metrics_for_symbol(sym_rows));
        } else {
            final_rows.extend(sym_rows);
        }
    }

    let now_ms = Utc::now().timestamp_millis();
    let mut syms = HashSet::new();
    let mut with_eps_yoy = 0_usize;
    let mut with_roe = 0_usize;
    let mut source_breakdown: BTreeMap<String, usize> = BTreeMap::new();
    for r in &final_rows {
        syms.insert(r.symbol.as_str());
        if r.eps_yoy_pct.is_some() {
            with_eps_yoy += 1;
        }
        if r.roe_pct.is_some() {
            with_roe += 1;
        }
        *source_breakdown.entry(r.source.clone()).or_default() += 1;
    }

    let upserted = store.upsert_enriched_pit_quarterly_fundamentals(&final_rows, true, now_ms)?;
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

/// Recomputes all `IAS-33 / VAS-30` PIT metrics and **Thông tư `96/2020/TT-BTC`** statutory
/// disclosure lags deterministically from the raw VAS statement columns inside an existing
/// frozen CSV, rewrites the CSV + `manifest.json` (`SHA-256`) atomically, and hydrates `store`.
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
    let file = std::fs::File::open(csv_path)?;
    let reader = BufReader::with_capacity(256 * 1024, file);
    let mut lines = reader.lines();
    let Some(header_res) = lines.next() else {
        return Err(DataError::Storage("Empty PIT BCTC CSV file".to_owned()));
    };
    let header_line = header_res?;
    let headers: Vec<String> = header_line
        .trim_start_matches('\u{feff}')
        .split(',')
        .map(|s| s.trim().to_ascii_lowercase())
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
    let idx_src = col_idx(&["source"]);

    let mut min_yr = i32::MAX;
    let mut max_yr = i32::MIN;
    let mut grouped: BTreeMap<String, Vec<EnrichedPitQuarterRow>> = BTreeMap::new();

    for line_res in lines {
        let line = line_res?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let cols: Vec<&str> = trimmed.split(',').map(str::trim).collect();
        let get_str = |idx_opt: Option<usize>| -> Option<&str> {
            idx_opt
                .and_then(|i| cols.get(i).copied())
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
        if sym.is_empty() || is_etf_or_non_equity_code(&sym) {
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
        min_yr = min_yr.min(fy);
        max_yr = max_yr.max(fy);
        let fye = get_str(idx_fye)
            .and_then(|s| s.parse::<u8>().ok())
            .filter(|m| matches!(m, 3 | 6 | 9 | 12))
            .unwrap_or_else(|| canonical_vn_fye_month(&sym));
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
        let public_visible_ts_ms =
            compute_pit_public_visible_ts_ms_with_fye(period_end_ms, fq, fye, published_at_ms);

        grouped
            .entry(sym.clone())
            .or_default()
            .push(EnrichedPitQuarterRow {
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
                eps_ttm: None,
                eps_yoy_pct: None,
                roe_pct: None,
                net_profit_yoy_pct: None,
                dilution_pct: None,
                source: get_str(idx_src).unwrap_or("vndirect_finfo_v4").to_owned(),
            });
    }

    let mut all_enriched = Vec::new();
    for (_, sym_rows) in grouped {
        all_enriched.extend(compute_ias33_pit_metrics_for_symbol(sym_rows));
    }
    all_enriched.sort_by(|a, b| {
        a.exchange
            .cmp(&b.exchange)
            .then_with(|| a.symbol.cmp(&b.symbol))
            .then_with(|| a.fiscal_year.cmp(&b.fiscal_year))
            .then_with(|| a.fiscal_quarter.cmp(&b.fiscal_quarter))
    });

    let year_span = if min_yr <= max_yr {
        [min_yr, max_yr]
    } else {
        [2005, 2026]
    };
    let manifest = write_pit_bctc_csv_and_manifest(csv_path, &all_enriched, year_span)?;
    let now_ms = Utc::now().timestamp_millis();
    let upserted =
        store.upsert_enriched_pit_quarterly_fundamentals(&all_enriched, false, now_ms)?;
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
}
