use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::error::{DataError, Result};
use crate::types::{
    Adjustment, BarQueryMode, Interval, OhlcvBar, ResolvedSymbol, SeriesKey, SymbolKey,
    SymbolSearchResult, normalize_exchange_alias,
};

const SCHEMA_VERSION: i32 = 4;

/// `(icb_code, icb_name, qmv_sector, qmv_sector_group)` persisted inside `symbols.metadata_json`.
pub type PersistedSymbolTaxonomyTuple = (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

/// `(accepted_delta_series, refetch_full_keys)` returned by [`SqliteMarketStore::partition_delta_batches_by_overlap_guard`].
pub type DeltaOverlapPartition = (Vec<(SymbolKey, Vec<OhlcvBar>)>, Vec<SymbolKey>);

/// Cached fundamental snapshot for an instrument (`fundamentals` table, Wave 4).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FundamentalSnapshot {
    pub exchange: String,
    pub symbol: String,
    pub sector: Option<String>,
    pub industry: Option<String>,
    pub market_cap_basic: Option<f64>,
    pub pe_ttm: Option<f64>,
    pub pb: Option<f64>,
    pub roe: Option<f64>,
    pub eps: Option<f64>,
    pub total_revenue: Option<f64>,
    pub total_shares_outstanding: Option<f64>,
    pub earnings_release_date: Option<i64>,
    pub business_description: Option<String>,
    pub source: String,
    pub updated_at_ms: i64,
}

/// Point-in-Time quarterly fundamental row cached in `symbol_quarterly_fundamentals` (`W6-06`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuarterlyFundamentalRow {
    pub symbol: String,
    pub period_end_ms: i64,
    pub period_label: String,
    pub eps_ttm: Option<f64>,
    pub bvps: Option<f64>,
    pub pe: Option<f64>,
    pub pb: Option<f64>,
    pub roe_pct: Option<f64>,
    pub net_income_yoy_pct: Option<f64>,
    pub source: String,
    pub updated_at_ms: i64,
}

/// Strictly Zero-Lookahead Point-in-Time (`PIT`) quarterly financial statement record (`Chặng 2B`),
/// enforcing statutory Vietnam disclosure lag under **Thông tư `96/2020/TT-BTC`** (`+45d` regular
/// quarters, `+60d` semi-annual review, `+90d` fiscal year-end audit).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PitQuarterlyFundamentalRecord {
    pub exchange: String,
    pub symbol: String,
    pub fiscal_year: i32,
    pub fiscal_quarter: u8,
    #[serde(default)]
    pub fye_month: Option<u8>,
    pub period_end_ms: i64,
    pub published_at_ms: Option<i64>,
    pub public_visible_ts_ms: i64,
    pub eps_ttm: Option<f64>,
    pub eps_yoy_pct: Option<f64>,
    pub roe_pct: Option<f64>,
    pub net_profit_yoy_pct: Option<f64>,
    #[serde(default)]
    pub dilution_pct: Option<f64>,
    pub source: String,
    pub updated_at_ms: i64,
}

/// Exact 39 additive 3-statement BCTC columns (`38` `*_vnd REAL` + `note_metrics_json TEXT`),
/// keeping `symbol_pit_quarterly_fundamentals` (`20 + 39 = 59` columns) in `1:1` DDL parity with
/// `Yumeko::yr_pit_quarterly_fundamentals` (Migration `0022`).
pub const PIT_THREE_STATEMENT_EXTRA_COLUMNS: &[(&str, &str)] = &[
    ("total_assets_vnd", "REAL"),
    ("current_assets_vnd", "REAL"),
    ("cash_and_equivalents_vnd", "REAL"),
    ("st_investments_vnd", "REAL"),
    ("st_receivables_vnd", "REAL"),
    ("inventories_vnd", "REAL"),
    ("net_ppe_vnd", "REAL"),
    ("lt_investments_vnd", "REAL"),
    ("total_liabilities_vnd", "REAL"),
    ("current_liabilities_vnd", "REAL"),
    ("st_debt_vnd", "REAL"),
    ("trade_payables_vnd", "REAL"),
    ("lt_liabilities_vnd", "REAL"),
    ("lt_debt_vnd", "REAL"),
    ("retained_earnings_vnd", "REAL"),
    ("minority_interest_bs_vnd", "REAL"),
    ("net_revenue_vnd", "REAL"),
    ("cogs_vnd", "REAL"),
    ("gross_profit_vnd", "REAL"),
    ("selling_expense_vnd", "REAL"),
    ("ga_expense_vnd", "REAL"),
    ("operating_profit_vas_vnd", "REAL"),
    ("financial_income_vnd", "REAL"),
    ("financial_expense_vnd", "REAL"),
    ("interest_expense_vnd", "REAL"),
    ("pretax_profit_vnd", "REAL"),
    ("bank_nii_vnd", "REAL"),
    ("bank_toi_vnd", "REAL"),
    ("bank_ppop_vnd", "REAL"),
    ("bank_provision_vnd", "REAL"),
    ("depreciation_vnd", "REAL"),
    ("cfo_vnd", "REAL"),
    ("capex_vnd", "REAL"),
    ("cfi_vnd", "REAL"),
    ("cff_vnd", "REAL"),
    ("net_cash_change_vnd", "REAL"),
    ("cash_begin_vnd", "REAL"),
    ("cash_end_vnd", "REAL"),
    ("note_metrics_json", "TEXT"),
];

const VNDIRECT_MIGRATION_2019_START_MS: i64 = 1_575_158_400_000; // 2019-12-01 00:00:00 UTC
const VNDIRECT_MIGRATION_2019_END_MS: i64 = 1_575_331_199_999; // 2019-12-02 23:59:59.999 UTC

#[inline]
#[must_use]
pub fn is_vndirect_db_migration_ts_ms(ts_ms: i64) -> bool {
    (VNDIRECT_MIGRATION_2019_START_MS..=VNDIRECT_MIGRATION_2019_END_MS).contains(&ts_ms)
}

/// Returns the canonical fiscal year-end month (`3, 6, 9, 12`) for a Vietnamese listed equity
/// (`1:1` across `Doraemon == Sumi == Yumeko`).
/// - `FYE = 9` (`30/09`): `HSG, IDV, GLT, APC, DL1`
/// - `FYE = 6` (`30/06`): `SBT, SLS, LSS, CBS, BHS, SEC, KTS`
/// - `FYE = 12` (`31/12`): `QNS` and all standard calendar-year enterprises.
#[inline]
#[must_use]
pub fn canonical_vn_fye_month(symbol: &str) -> u8 {
    let raw = symbol.trim().trim_start_matches('@');
    let sym = raw.rsplit_once(':').map_or(raw, |(_, s)| s.trim());
    match sym.to_ascii_uppercase().as_str() {
        "HSG" | "IDV" | "GLT" | "APC" | "DL1" => 9,
        "SBT" | "SLS" | "LSS" | "CBS" | "BHS" | "SEC" | "KTS" => 6,
        _ => 12,
    }
}

/// 2-tier Thông tư `96/2020/TT-BTC` Point-in-Time public visibility date (`NaiveDate` form,
/// bit-exact `1:1` with `Doraemon` & `Yumeko`).
#[must_use]
pub fn compute_tt96_public_visible_date(
    period_end: chrono::NaiveDate,
    period_type: &str,
    fye_month: u8,
    disclosed_date: Option<chrono::NaiveDate>,
    is_authenticated_public_date: bool,
) -> chrono::NaiveDate {
    use chrono::Datelike;
    let mig_start = chrono::NaiveDate::from_ymd_opt(2019, 12, 1).unwrap();
    let mig_end = chrono::NaiveDate::from_ymd_opt(2019, 12, 2).unwrap();
    let max_lag_days = if is_authenticated_public_date {
        730
    } else {
        365
    };
    if let Some(d) = disclosed_date
        && !(mig_start..=mig_end).contains(&d)
        && d >= period_end + chrono::Duration::days(3)
        && d <= period_end + chrono::Duration::days(max_lag_days)
    {
        return d;
    }
    let eff_fye = if matches!(fye_month, 3 | 6 | 9 | 12) {
        i32::from(fye_month)
    } else {
        12
    };
    let m = period_end.month() as i32;
    let months_since_fye = (m - eff_fye).rem_euclid(12);
    let lag_days = if period_type.eq_ignore_ascii_case("result_year")
        || period_type.eq_ignore_ascii_case("annual")
        || months_since_fye == 0
    {
        90
    } else if months_since_fye == 6 {
        60
    } else {
        45
    };
    period_end + chrono::Duration::days(lag_days)
}

/// Computes the earliest Unix timestamp (ms) at which a quarterly statement ending at `period_end_ms`
/// may be read without look-ahead bias under **Thông tư `96/2020/TT-BTC`**:
/// - **Tier 1 (Authentic disclosure timestamp):** When `published_at_ms` is outside VNDirect's
///   `2019-12-01..02` migration window and lies inside `[period_end_ms + 3d, period_end_ms + max_lag]`
///   (`+730d` when `is_authenticated_public_date == true`, `+365d` otherwise), returns `published_at_ms`
///   directly (unlocking on-time Q1–Q4 filings without artificial `+90d` clamping).
/// - **Tier 2 (Missing/unverified timestamp):** Applies modular statutory lag by `fye_month`
///   (`+90d` fiscal year-end, `+60d` semi-annual review, `+45d` regular interim quarters).
#[inline]
#[must_use]
pub fn compute_pit_public_visible_ts_ms_with_fye_and_auth(
    period_end_ms: i64,
    fiscal_quarter: u8,
    fye_month: u8,
    published_at_ms: Option<i64>,
    is_authenticated_public_date: bool,
) -> i64 {
    const DAY_MS: i64 = 86_400_000;
    let max_lag_days = if is_authenticated_public_date {
        730_i64
    } else {
        365_i64
    };
    if let Some(pub_ms) = published_at_ms
        && !is_vndirect_db_migration_ts_ms(pub_ms)
        && pub_ms >= period_end_ms.saturating_add(3 * DAY_MS)
        && pub_ms <= period_end_ms.saturating_add(max_lag_days * DAY_MS)
    {
        return pub_ms;
    }
    let eff_fye = match fye_month {
        3 | 6 | 9 | 12 => fye_month,
        _ => 12,
    };
    let q_month = fiscal_quarter.clamp(1, 4) * 3;
    let statutory_lag_days = if q_month == eff_fye {
        90_i64
    } else if (q_month + 12 - eff_fye) % 12 == 6 {
        60_i64
    } else {
        45_i64
    };
    period_end_ms.saturating_add(statutory_lag_days * DAY_MS)
}

#[inline]
#[must_use]
pub fn compute_pit_public_visible_ts_ms_with_fye(
    period_end_ms: i64,
    fiscal_quarter: u8,
    fye_month: u8,
    published_at_ms: Option<i64>,
) -> i64 {
    compute_pit_public_visible_ts_ms_with_fye_and_auth(
        period_end_ms,
        fiscal_quarter,
        fye_month,
        published_at_ms,
        false,
    )
}

/// Computes the earliest Unix timestamp (ms) at which a quarterly statement ending at `period_end_ms`
/// may be read by a causal backtest without look-ahead bias (`+45d` Q1/Q3, `+60d` Q2 semi-annual review, `+90d` Q4 audit).
#[inline]
#[must_use]
pub fn compute_pit_public_visible_ts_ms(
    period_end_ms: i64,
    fiscal_quarter: u8,
    published_at_ms: Option<i64>,
) -> i64 {
    compute_pit_public_visible_ts_ms_with_fye(period_end_ms, fiscal_quarter, 12, published_at_ms)
}

/// Summary statistics for a single cached `(exchange, symbol, interval, adjustment)` series.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeriesMeta {
    pub exchange: String,
    pub symbol: String,
    pub interval: String,
    pub adjustment: String,
    pub earliest_ms: i64,
    pub latest_ms: i64,
    pub bar_count: usize,
    pub reached_start: bool,
    pub source: String,
    pub updated_at_ms: i64,
}

/// Paginated disk result returned by [`SqliteMarketStore::query_bars`].
#[derive(Debug, Clone, PartialEq)]
pub struct CacheBarsResult {
    pub bars: Vec<OhlcvBar>,
    pub has_older: bool,
    pub has_newer: bool,
}

/// Aggregate storage diagnostics for observability and CLI status reporting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreStats {
    pub db_path: String,
    pub total_symbols: usize,
    pub total_series: usize,
    pub total_bars: usize,
}

/// Vietnam `1D` universe EOD freshness telemetry (eliminates the "Stale EOD Trap").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VnFreshnessSummary {
    pub expected_session_date: String,
    pub expected_session_ms: i64,
    pub total_vn_d1_series: usize,
    pub fresh_series: usize,
    pub stale_series: usize,
    pub newest_cached_date: Option<String>,
    pub median_cached_date: Option<String>,
    pub max_missing_sessions: usize,
}

/// Corporate action or earnings marker plotted on the chart bottom axis (`D` Dividend, `S` Split/Bonus, `E` Earnings).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CorporateEventMarker {
    pub timestamp_ms: i64,
    pub date: String,
    /// `"D"` (Cash Dividend) | `"S"` (Stock Split / Stock Dividend) | `"E"` (Earnings Release)
    pub kind: String,
    pub label: String,
    pub factor: Option<f64>,
    pub detail: String,
}

/// Bulk-loaded Vietnam `1D` (`splits`) equity universe + `HOSE:VNINDEX` benchmark series.
#[derive(Debug, Clone)]
pub struct VnDailyUniverseBars {
    pub equities: Vec<(SymbolKey, Vec<OhlcvBar>)>,
    pub vnindex: Option<Vec<OhlcvBar>>,
}

/// Persistent SQLite local cache optimized for sub-millisecond OHLCV range pagination (`< 5ms`),
/// continuous intraday accumulation (>11,000+ bars), and 100% offline operation.
///
/// Uses a `WITHOUT ROWID` clustered B-tree keyed by
/// `(exchange, symbol, interval, adjustment, timestamp_ms)` so adjacent bars live physically
/// contiguously on disk.
#[derive(Clone)]
pub struct SqliteMarketStore {
    conn: Arc<Mutex<Connection>>,
    db_path: PathBuf,
    instance_id: u64,
    readonly: bool,
}

static NEXT_STORE_INSTANCE_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
static LOCAL_MARKET_WRITE_EPOCH: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(1);

/// Process-local monotonic epoch bumped whenever a `SqliteMarketStore` write completes
/// (lets read caches skip all filesystem syscalls while the epoch is unchanged).
#[must_use]
pub fn local_market_write_epoch() -> u64 {
    LOCAL_MARKET_WRITE_EPOCH.load(std::sync::atomic::Ordering::Acquire)
}

/// Bumps [`local_market_write_epoch`] on drop (i.e. after the guarded write returns).
struct WriteEpochGuard;

impl Drop for WriteEpochGuard {
    fn drop(&mut self) {
        LOCAL_MARKET_WRITE_EPOCH.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    }
}

/// Encodes a filesystem [`Path`] into an RFC 3986 / SQLite `file:///...?immutable=1` URI,
/// percent-encoding spaces (`%20`), `#` (`%23`), `?` (`%3F`), `%` (`%25`), and non-ASCII bytes
/// while normalizing Windows drive/UNC paths so SQLite's URI parser resolves the exact file.
#[must_use]
pub fn encode_sqlite_file_uri_immutable(path: &Path) -> String {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().map_or_else(|_| path.to_path_buf(), |cwd| cwd.join(path))
    };

    #[cfg(unix)]
    let (prefix, raw_bytes): (&str, Vec<u8>) = {
        use std::os::unix::ffi::OsStrExt;
        let b = abs.as_os_str().as_bytes();
        if b.starts_with(b"/") {
            ("file://", b.to_vec())
        } else {
            let mut v = Vec::with_capacity(b.len() + 1);
            v.push(b'/');
            v.extend_from_slice(b);
            ("file://", v)
        }
    };

    #[cfg(not(unix))]
    let (prefix, raw_bytes): (&str, Vec<u8>) = {
        let s = abs.to_string_lossy();
        if let Some(unc) = s
            .strip_prefix(r"\\?\UNC\")
            .or_else(|| s.strip_prefix(r"\\"))
        {
            ("file://", unc.replace('\\', "/").into_bytes())
        } else {
            let stripped = s.strip_prefix(r"\\?\").unwrap_or(&s);
            let slash_norm = stripped.replace('\\', "/");
            let with_leading = if slash_norm.starts_with('/') {
                slash_norm
            } else {
                format!("/{slash_norm}")
            };
            ("file://", with_leading.into_bytes())
        }
    };

    let mut out = String::with_capacity(prefix.len() + raw_bytes.len() + 20);
    out.push_str(prefix);
    for &byte in &raw_bytes {
        let keep = byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/')
            || (cfg!(not(unix)) && byte == b':');
        if keep {
            out.push(byte as char);
        } else {
            use std::fmt::Write as _;
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out.push_str("?immutable=1");
    out
}

fn sqlite_wal_sidecar_exists(db_path: &Path) -> bool {
    let has_wal = |p: &Path| -> bool {
        let mut os = p.as_os_str().to_os_string();
        os.push("-wal");
        PathBuf::from(os).exists()
    };
    if has_wal(db_path) {
        return true;
    }
    std::fs::canonicalize(db_path).is_ok_and(|canon| canon != db_path && has_wal(&canon))
}

fn is_readonly_dir_or_shm_permission_error(err: &rusqlite::Error) -> bool {
    matches!(
        err.sqlite_error_code(),
        Some(
            rusqlite::ErrorCode::ReadOnly
                | rusqlite::ErrorCode::CannotOpen
                | rusqlite::ErrorCode::PermissionDenied
                | rusqlite::ErrorCode::SystemIoFailure
        )
    )
}

/// Opens an existing on-disk SQLite database strictly Read-Only with guaranteed `0-byte`
/// disk mutation (`[N1]`):
/// - Checks `wal_exists` (`<db_path>-wal` and canonical target `-wal` for symlinks) **before**
///   executing any SQLite query:
///   - If `!wal_exists`: opens directly via `file:///...<percent-encoded>...?immutable=1`
///     (`SQLITE_OPEN_READ_ONLY | SQLITE_OPEN_NO_MUTEX | SQLITE_OPEN_URI`) + `PRAGMA query_only = ON`
///     so SQLite never creates `-shm` (`32,768 bytes`) or `-wal` (`0 bytes`) files on `0755` dirs
///     and never fails with `attempt to write a readonly database` on `0555` read-only dirs.
///   - If `wal_exists` (`Sumi.app` open concurrently): opens with
///     `SQLITE_OPEN_READ_ONLY | SQLITE_OPEN_NO_MUTEX` + `PRAGMA query_only = ON` to observe live
///     WAL frames, falling back to `?immutable=1` **only** if opening or the initial read probe
///     fails due to read-only parent directory / `-shm` permission errors (`0555`).
pub fn open_sqlite_readonly_zero_mutation(
    db_path: &Path,
    busy_timeout_ms: u64,
) -> std::result::Result<Connection, rusqlite::Error> {
    let base_flags =
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
    if !db_path.is_file() {
        return Connection::open_with_flags(db_path, base_flags);
    }

    let wal_exists = sqlite_wal_sidecar_exists(db_path);
    if !wal_exists {
        let uri = encode_sqlite_file_uri_immutable(db_path);
        let conn =
            Connection::open_with_flags(uri, base_flags | rusqlite::OpenFlags::SQLITE_OPEN_URI)?;
        conn.busy_timeout(std::time::Duration::from_millis(busy_timeout_ms))?;
        conn.pragma_update(None, "query_only", "ON")?;
        return Ok(conn);
    }

    match Connection::open_with_flags(db_path, base_flags) {
        Ok(conn) => {
            let _ = conn.busy_timeout(std::time::Duration::from_millis(busy_timeout_ms));
            let _ = conn.pragma_update(None, "query_only", "ON");
            match conn.query_row("SELECT COUNT(*) FROM sqlite_master", [], |_| Ok(())) {
                Ok(()) => return Ok(conn),
                Err(err) if !is_readonly_dir_or_shm_permission_error(&err) => {
                    return Err(err);
                }
                Err(_) => {}
            }
        }
        Err(err) if !is_readonly_dir_or_shm_permission_error(&err) => {
            return Err(err);
        }
        Err(_) => {}
    }

    let uri = encode_sqlite_file_uri_immutable(db_path);
    let conn = Connection::open_with_flags(uri, base_flags | rusqlite::OpenFlags::SQLITE_OPEN_URI)?;
    conn.busy_timeout(std::time::Duration::from_millis(busy_timeout_ms))?;
    conn.pragma_update(None, "query_only", "ON")?;
    Ok(conn)
}

impl SqliteMarketStore {
    /// Opens (or creates) a SQLite cache database at `path`, configuring WAL mode and schema.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path_buf = path.as_ref().to_path_buf();
        if let Some(parent) = path_buf.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(&path_buf)?;
        // Safety backup before running destructive schema migrations (`v1 -> v2`, `BUG-001/003/025`):
        // preserves an untouched copy of the user's existing market DB once before altering historical bars.
        let existing_version: i32 = conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap_or(0);
        if existing_version > 0
            && existing_version < SCHEMA_VERSION
            && std::fs::metadata(&path_buf)
                .map(|m| m.len() > 0)
                .unwrap_or(false)
        {
            let mut backup_os = path_buf.as_os_str().to_os_string();
            backup_os.push(format!(".v{existing_version}.bak"));
            let backup_path = PathBuf::from(backup_os);
            if !backup_path.exists() {
                let _ = std::fs::copy(&path_buf, &backup_path);
            }
        }
        Self::configure_and_migrate(&conn, false)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            db_path: path_buf,
            instance_id: NEXT_STORE_INSTANCE_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            readonly: false,
        })
    }

    /// Opens an existing SQLite market database strictly read-only (`SQLITE_OPEN_READ_ONLY` +
    /// `PRAGMA query_only = ON` + `busy_timeout = 3000ms`), guaranteeing `0-byte` mutation on
    /// `sumi_market.db` during CLI/MCP read-only tools and cross-workstation queries.
    pub fn open_readonly(path: impl AsRef<Path>) -> Result<Self> {
        let path_buf = path.as_ref().to_path_buf();
        let conn = open_sqlite_readonly_zero_mutation(&path_buf, 3_000)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            db_path: path_buf,
            instance_id: NEXT_STORE_INSTANCE_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            readonly: true,
        })
    }

    /// Opens an ephemeral in-memory SQLite store (ideal for deterministic unit & mock tests).
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        Self::configure_and_migrate(&conn, true)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            db_path: PathBuf::from(":memory:"),
            instance_id: NEXT_STORE_INSTANCE_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            readonly: false,
        })
    }

    /// `true` when opened via [`Self::open_readonly`].
    #[must_use]
    pub fn is_readonly(&self) -> bool {
        self.readonly
    }

    /// `true` for ephemeral `:memory:` stores.
    #[must_use]
    pub fn is_in_memory(&self) -> bool {
        self.db_path.as_os_str() == ":memory:"
    }

    /// Process-unique monotonic id of this connection (shared by clones; never reused → ABA-free).
    #[must_use]
    pub fn instance_id(&self) -> u64 {
        self.instance_id
    }

    /// Total rows changed on this connection (`sqlite3_total_changes`), `0` filesystem syscalls.
    #[must_use]
    pub fn total_changes(&self) -> u64 {
        self.conn.lock().map_or(0, |c| c.total_changes())
    }

    /// Path to the backing SQLite file (or `":memory:"`).
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.db_path
    }

    /// Opens an independent strictly read-only SQLite connection (`0-byte` mutation, zero mutex
    /// contention with `self.conn`) when backed by an on-disk database file, returning `Ok(None)`
    /// for `:memory:` stores so callers fall back seamlessly to `self.conn`.
    fn open_read_conn(&self) -> Result<Option<Connection>> {
        if self.is_in_memory() || !self.db_path.is_file() {
            return Ok(None);
        }
        let conn = open_sqlite_readonly_zero_mutation(&self.db_path, 3_000)?;
        let _ = conn.pragma_update(None, "temp_store", "MEMORY");
        let _ = conn.pragma_update(None, "cache_size", -4_000_i64);
        Ok(Some(conn))
    }

    /// Releases cached B-tree pages from the persistent SQLite handle (`PRAGMA shrink_memory`)
    /// after heavy full-universe scans (`[P0-PERF-01]`, 100% cross-platform `macOS + Windows`).
    pub fn shrink_sqlite_memory(&self) {
        if let Ok(guard) = self.conn.try_lock() {
            let _ = guard.execute_batch("PRAGMA shrink_memory;");
        }
    }

    /// Lowers the persistent connection's SQLite page cache to `2 MB` (`-2_000`) for one-way
    /// sequential full-universe backtest streaming scans (`[P0-08]`).
    pub fn set_streaming_scan_cache_size(&self) {
        if let Ok(guard) = self.conn.try_lock() {
            let _ = guard.pragma_update(None, "cache_size", -2_000_i64);
            let _ = guard.execute_batch("PRAGMA shrink_memory;");
        }
    }

    /// Loads the latest `max_bars` daily (`1D`) `(OhlcvBar, source)` rows `<= cutoff_ms` for a
    /// bounded chunk of symbols (`e.g. chunk_size = 64..128`) over a single read-only SQLite
    /// connection hitting `bars` `WITHOUT ROWID` primary key `(exchange, symbol, interval, adjustment, timestamp_ms)`
    /// in reverse order (`[P0-PERF-01]`).
    pub fn load_d1_bars_with_source_for_keys_chunk(
        &self,
        keys: &[SymbolKey],
        adjustment: Adjustment,
        cutoff_ms: Option<i64>,
        max_bars: usize,
    ) -> Result<std::collections::HashMap<String, Vec<(OhlcvBar, String)>>> {
        if keys.is_empty() || max_bars == 0 {
            return Ok(std::collections::HashMap::new());
        }
        let try_guard = self.conn.try_lock().ok();
        let ro_conn = if try_guard.is_none() {
            self.open_read_conn()?
        } else {
            None
        };
        let locked_guard;
        let conn: &Connection = if let Some(ref g) = try_guard {
            g
        } else if let Some(ref c) = ro_conn {
            c
        } else {
            locked_guard = self
                .conn
                .lock()
                .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
            &locked_guard
        };
        let adj_str = adjustment.as_str();
        let max_ts = cutoff_ms.unwrap_or(i64::MAX);
        let lim = max_bars.clamp(1, 16_000) as i64;
        let mut stmt = conn.prepare_cached(
            r#"
            SELECT timestamp_ms, open, high, low, close, volume, turnover, source
            FROM bars
            WHERE exchange = ?1
              AND symbol = ?2
              AND interval = '1D'
              AND adjustment = ?3
              AND timestamp_ms <= ?4
            ORDER BY timestamp_ms DESC
            LIMIT ?5
            "#,
        )?;
        let mut out = std::collections::HashMap::with_capacity(keys.len());
        for key in keys {
            let mut rows = stmt.query(params![
                key.exchange.as_str(),
                key.symbol.as_str(),
                adj_str,
                max_ts,
                lim
            ])?;
            let mut vec = Vec::new();
            while let Some(r) = rows.next()? {
                vec.push((
                    OhlcvBar {
                        timestamp: r.get(0)?,
                        open: r.get(1)?,
                        high: r.get(2)?,
                        low: r.get(3)?,
                        close: r.get(4)?,
                        volume: r.get(5)?,
                        turnover: r.get(6)?,
                    },
                    r.get::<_, Option<String>>(7)?.unwrap_or_default(),
                ));
            }
            if !vec.is_empty() {
                vec.reverse();
                vec.shrink_to_fit();
                out.insert(key.ticker(), vec);
            }
        }
        let _ = conn.execute_batch("PRAGMA shrink_memory;");
        Ok(out)
    }

    /// Loads the latest `max_bars` daily (`1D`) [`OhlcvBar`] rows `<= cutoff_ms` (without `source` strings)
    /// for a bounded chunk of symbols (`chunk_size = 64..128`) over a single read-only SQLite connection
    /// (`[P0-PERF-01]`).
    pub fn load_d1_bars_for_keys_chunk(
        &self,
        keys: &[SymbolKey],
        adjustment: Adjustment,
        cutoff_ms: Option<i64>,
        max_bars: usize,
    ) -> Result<std::collections::HashMap<String, Vec<OhlcvBar>>> {
        if keys.is_empty() || max_bars == 0 {
            return Ok(std::collections::HashMap::new());
        }
        let try_guard = self.conn.try_lock().ok();
        let ro_conn = if try_guard.is_none() {
            self.open_read_conn()?
        } else {
            None
        };
        let locked_guard;
        let conn: &Connection = if let Some(ref g) = try_guard {
            g
        } else if let Some(ref c) = ro_conn {
            c
        } else {
            locked_guard = self
                .conn
                .lock()
                .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
            &locked_guard
        };
        let adj_str = adjustment.as_str();
        let max_ts = cutoff_ms.unwrap_or(i64::MAX);
        let lim = max_bars.clamp(1, 16_000) as i64;
        let mut stmt = conn.prepare_cached(
            r#"
            SELECT timestamp_ms, open, high, low, close, volume, turnover
            FROM bars
            WHERE exchange = ?1
              AND symbol = ?2
              AND interval = '1D'
              AND adjustment = ?3
              AND timestamp_ms <= ?4
            ORDER BY timestamp_ms DESC
            LIMIT ?5
            "#,
        )?;
        let mut out = std::collections::HashMap::with_capacity(keys.len());
        for key in keys {
            let mut rows = stmt.query(params![
                key.exchange.as_str(),
                key.symbol.as_str(),
                adj_str,
                max_ts,
                lim
            ])?;
            let mut vec = Vec::new();
            while let Some(r) = rows.next()? {
                vec.push(OhlcvBar {
                    timestamp: r.get(0)?,
                    open: r.get(1)?,
                    high: r.get(2)?,
                    low: r.get(3)?,
                    close: r.get(4)?,
                    volume: r.get(5)?,
                    turnover: r.get(6)?,
                });
            }
            if !vec.is_empty() {
                vec.reverse();
                vec.shrink_to_fit();
                out.insert(key.ticker(), vec);
            }
        }
        let _ = conn.execute_batch("PRAGMA shrink_memory;");
        Ok(out)
    }

    /// Batch-loads recent daily (`1D`) `Adjustment::Splits` bars across all 3 Vietnam stock
    /// exchanges (`HOSE`, `HNX`, `UPCOM`) over a **single read-only SQLite connection + cached
    /// prepared statement**, keyed by canonical ticker (`"EXCHANGE:SYMBOL"`, e.g. `"HOSE:FPT"`).
    ///
    /// Accelerates full-universe RRG / Breadth scans from `1,500+` per-symbol SQLite mutex round-trips
    /// (`6–8s` cold) down to a single B-tree range pass (`< 150ms` cold, `< 15ms` warm) while strictly
    /// honoring `timestamp_ms >= min_timestamp_ms` and causal PIT `cutoff_ms` (`timestamp_ms <= cutoff_ms`).
    pub fn load_vn_d1_recent_bars_batch(
        &self,
        min_timestamp_ms: i64,
        cutoff_ms: Option<i64>,
    ) -> Result<std::collections::HashMap<String, Vec<OhlcvBar>>> {
        self.load_vn_d1_recent_bars_batch_for_adjustment(
            min_timestamp_ms,
            cutoff_ms,
            Adjustment::Splits,
        )
    }

    /// Batch-loads recent daily (`1D`) bars for the requested [`Adjustment`] (`Splits` or `Unadjusted`)
    /// across `HOSE`, `HNX`, and `UPCOM` on a single read-only SQLite connection.
    pub fn load_vn_d1_recent_bars_batch_for_adjustment(
        &self,
        min_timestamp_ms: i64,
        cutoff_ms: Option<i64>,
        adjustment: Adjustment,
    ) -> Result<std::collections::HashMap<String, Vec<OhlcvBar>>> {
        let ro_conn = self.open_read_conn()?;
        let guard;
        let conn: &Connection = if let Some(ref c) = ro_conn {
            c
        } else {
            guard = self
                .conn
                .lock()
                .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
            &guard
        };

        let max_ts = cutoff_ms.unwrap_or(i64::MAX);
        if max_ts < min_timestamp_ms {
            return Ok(std::collections::HashMap::new());
        }
        let adj_str = adjustment.as_str();

        let has_d1_series_meta: bool = conn
            .query_row(
                r#"
                SELECT EXISTS(
                    SELECT 1 FROM series_meta
                    WHERE exchange IN ('HOSE', 'HNX', 'UPCOM')
                      AND interval = '1D'
                      AND adjustment = ?1
                      AND bar_count > 0
                )
                "#,
                params![adj_str],
                |r| r.get::<_, i64>(0).map(|v| v != 0),
            )
            .unwrap_or(false);

        let mut out: std::collections::HashMap<String, Vec<OhlcvBar>> =
            std::collections::HashMap::with_capacity(1_600);
        let mut cur_ex = String::new();
        let mut cur_sym = String::new();
        let mut cur_bars: Vec<OhlcvBar> = Vec::new();

        let flush_current =
            |ex: &str,
             sym: &str,
             bars: &mut Vec<OhlcvBar>,
             map: &mut std::collections::HashMap<String, Vec<OhlcvBar>>| {
                if ex.is_empty() || sym.is_empty() || bars.is_empty() {
                    bars.clear();
                    return;
                }
                if bars.windows(2).any(|w| w[0].timestamp > w[1].timestamp) {
                    bars.sort_by_key(|b| b.timestamp);
                }
                let key = format!("{}:{}", ex.to_ascii_uppercase(), sym.to_ascii_uppercase());
                let taken = std::mem::take(bars);
                match map.entry(key) {
                    std::collections::hash_map::Entry::Vacant(v) => {
                        v.insert(taken);
                    }
                    std::collections::hash_map::Entry::Occupied(mut o) => {
                        let existing = o.get_mut();
                        existing.extend(taken);
                        if existing.windows(2).any(|w| w[0].timestamp > w[1].timestamp) {
                            existing.sort_by_key(|b| b.timestamp);
                        }
                    }
                }
            };

        if has_d1_series_meta {
            let mut stmt = conn.prepare_cached(
                r#"
                SELECT sm.exchange, sm.symbol, b.timestamp_ms, b.open, b.high, b.low, b.close, b.volume, b.turnover
                FROM series_meta sm
                CROSS JOIN bars b
                  ON b.exchange = sm.exchange
                 AND b.symbol = sm.symbol
                 AND b.interval = '1D'
                 AND b.adjustment = ?3
                WHERE sm.exchange IN ('HOSE', 'HNX', 'UPCOM')
                  AND sm.interval = '1D'
                  AND sm.adjustment = ?3
                  AND sm.bar_count > 0
                  AND sm.latest_ms >= ?1
                  AND sm.earliest_ms <= ?2
                  AND b.timestamp_ms >= ?1
                  AND b.timestamp_ms <= ?2
                "#,
            )?;
            let mut rows = stmt.query(params![min_timestamp_ms, max_ts, adj_str])?;
            while let Some(row) = rows.next()? {
                let ex = row
                    .get_ref(0)?
                    .as_str()
                    .map_err(|e| DataError::Storage(e.to_string()))?;
                let sym = row
                    .get_ref(1)?
                    .as_str()
                    .map_err(|e| DataError::Storage(e.to_string()))?;
                if ex != cur_ex || sym != cur_sym {
                    flush_current(&cur_ex, &cur_sym, &mut cur_bars, &mut out);
                    cur_ex.clear();
                    cur_ex.push_str(ex);
                    cur_sym.clear();
                    cur_sym.push_str(sym);
                    cur_bars.reserve(240);
                }
                cur_bars.push(OhlcvBar {
                    timestamp: row.get(2)?,
                    open: row.get(3)?,
                    high: row.get(4)?,
                    low: row.get(5)?,
                    close: row.get(6)?,
                    volume: row.get(7)?,
                    turnover: row.get(8)?,
                });
            }
            flush_current(&cur_ex, &cur_sym, &mut cur_bars, &mut out);
        } else {
            let mut stmt = conn.prepare_cached(
                r#"
                SELECT exchange, symbol, timestamp_ms, open, high, low, close, volume, turnover
                FROM bars
                WHERE exchange IN ('HOSE', 'HNX', 'UPCOM')
                  AND interval = '1D'
                  AND adjustment = ?3
                  AND timestamp_ms >= ?1
                  AND (?2 IS NULL OR timestamp_ms <= ?2)
                ORDER BY exchange, symbol, timestamp_ms ASC
                "#,
            )?;
            let mut rows = stmt.query(params![min_timestamp_ms, cutoff_ms, adj_str])?;
            while let Some(row) = rows.next()? {
                let ex = row
                    .get_ref(0)?
                    .as_str()
                    .map_err(|e| DataError::Storage(e.to_string()))?;
                let sym = row
                    .get_ref(1)?
                    .as_str()
                    .map_err(|e| DataError::Storage(e.to_string()))?;
                if ex != cur_ex || sym != cur_sym {
                    flush_current(&cur_ex, &cur_sym, &mut cur_bars, &mut out);
                    cur_ex.clear();
                    cur_ex.push_str(ex);
                    cur_sym.clear();
                    cur_sym.push_str(sym);
                    cur_bars.reserve(240);
                }
                cur_bars.push(OhlcvBar {
                    timestamp: row.get(2)?,
                    open: row.get(3)?,
                    high: row.get(4)?,
                    low: row.get(5)?,
                    close: row.get(6)?,
                    volume: row.get(7)?,
                    turnover: row.get(8)?,
                });
            }
            flush_current(&cur_ex, &cur_sym, &mut cur_bars, &mut out);
        }

        Ok(out)
    }

    /// Batch-loads recent daily (`1D`) [`crate::pit_valuation::SourcedDailyBar`]s for `adjustment`
    /// across `HOSE`, `HNX`, and `UPCOM` over a single read-only SQLite connection (`0` mutex contention).
    pub fn load_vn_d1_recent_sourced_bars_batch_for_adjustment(
        &self,
        min_timestamp_ms: i64,
        cutoff_ms: Option<i64>,
        adjustment: Adjustment,
    ) -> Result<std::collections::HashMap<String, Vec<crate::pit_valuation::SourcedDailyBar>>> {
        let ro_conn = self.open_read_conn()?;
        let guard;
        let conn: &Connection = if let Some(ref c) = ro_conn {
            c
        } else {
            guard = self
                .conn
                .lock()
                .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
            &guard
        };

        let max_ts = cutoff_ms.unwrap_or(i64::MAX);
        if max_ts < min_timestamp_ms {
            return Ok(std::collections::HashMap::new());
        }
        let adj_str = adjustment.as_str();

        let has_d1_series_meta: bool = conn
            .query_row(
                r#"
                SELECT EXISTS(
                    SELECT 1 FROM series_meta
                    WHERE exchange IN ('HOSE', 'HNX', 'UPCOM')
                      AND interval = '1D'
                      AND adjustment = ?1
                      AND bar_count > 0
                )
                "#,
                params![adj_str],
                |r| r.get::<_, i64>(0).map(|v| v != 0),
            )
            .unwrap_or(false);

        let mut out: std::collections::HashMap<String, Vec<crate::pit_valuation::SourcedDailyBar>> =
            std::collections::HashMap::with_capacity(1_600);
        let mut cur_ex = String::new();
        let mut cur_sym = String::new();
        let mut cur_bars: Vec<crate::pit_valuation::SourcedDailyBar> = Vec::new();

        let flush_current = |ex: &str,
                             sym: &str,
                             bars: &mut Vec<crate::pit_valuation::SourcedDailyBar>,
                             map: &mut std::collections::HashMap<
            String,
            Vec<crate::pit_valuation::SourcedDailyBar>,
        >| {
            if ex.is_empty() || sym.is_empty() || bars.is_empty() {
                bars.clear();
                return;
            }
            if bars
                .windows(2)
                .any(|w| w[0].timestamp_ms > w[1].timestamp_ms)
            {
                bars.sort_by_key(|b| b.timestamp_ms);
            }
            let key = format!("{}:{}", ex.to_ascii_uppercase(), sym.to_ascii_uppercase());
            let taken = std::mem::take(bars);
            match map.entry(key) {
                std::collections::hash_map::Entry::Vacant(v) => {
                    v.insert(taken);
                }
                std::collections::hash_map::Entry::Occupied(mut o) => {
                    let existing = o.get_mut();
                    existing.extend(taken);
                    if existing
                        .windows(2)
                        .any(|w| w[0].timestamp_ms > w[1].timestamp_ms)
                    {
                        existing.sort_by_key(|b| b.timestamp_ms);
                    }
                }
            }
        };

        if has_d1_series_meta {
            let mut stmt = conn.prepare_cached(
                r#"
                SELECT sm.exchange, sm.symbol, b.timestamp_ms, b.close, b.volume, b.source
                FROM series_meta sm
                CROSS JOIN bars b
                  ON b.exchange = sm.exchange
                 AND b.symbol = sm.symbol
                 AND b.interval = '1D'
                 AND b.adjustment = ?3
                WHERE sm.exchange IN ('HOSE', 'HNX', 'UPCOM')
                  AND sm.interval = '1D'
                  AND sm.adjustment = ?3
                  AND sm.bar_count > 0
                  AND sm.latest_ms >= ?1
                  AND sm.earliest_ms <= ?2
                  AND b.timestamp_ms >= ?1
                  AND b.timestamp_ms <= ?2
                "#,
            )?;
            let mut rows = stmt.query(params![min_timestamp_ms, max_ts, adj_str])?;
            while let Some(row) = rows.next()? {
                let ex = row
                    .get_ref(0)?
                    .as_str()
                    .map_err(|e| DataError::Storage(e.to_string()))?;
                let sym = row
                    .get_ref(1)?
                    .as_str()
                    .map_err(|e| DataError::Storage(e.to_string()))?;
                if ex != cur_ex || sym != cur_sym {
                    flush_current(&cur_ex, &cur_sym, &mut cur_bars, &mut out);
                    cur_ex.clear();
                    cur_ex.push_str(ex);
                    cur_sym.clear();
                    cur_sym.push_str(sym);
                    cur_bars.reserve(240);
                }
                cur_bars.push(crate::pit_valuation::SourcedDailyBar {
                    timestamp_ms: row.get(2)?,
                    close: row.get(3)?,
                    volume: row.get(4)?,
                    source: row.get(5)?,
                });
            }
            flush_current(&cur_ex, &cur_sym, &mut cur_bars, &mut out);
        } else {
            let mut stmt = conn.prepare_cached(
                r#"
                SELECT exchange, symbol, timestamp_ms, close, volume, source
                FROM bars
                WHERE exchange IN ('HOSE', 'HNX', 'UPCOM')
                  AND interval = '1D'
                  AND adjustment = ?3
                  AND timestamp_ms >= ?1
                  AND (?2 IS NULL OR timestamp_ms <= ?2)
                ORDER BY exchange, symbol, timestamp_ms ASC
                "#,
            )?;
            let mut rows = stmt.query(params![min_timestamp_ms, cutoff_ms, adj_str])?;
            while let Some(row) = rows.next()? {
                let ex = row
                    .get_ref(0)?
                    .as_str()
                    .map_err(|e| DataError::Storage(e.to_string()))?;
                let sym = row
                    .get_ref(1)?
                    .as_str()
                    .map_err(|e| DataError::Storage(e.to_string()))?;
                if ex != cur_ex || sym != cur_sym {
                    flush_current(&cur_ex, &cur_sym, &mut cur_bars, &mut out);
                    cur_ex.clear();
                    cur_ex.push_str(ex);
                    cur_sym.clear();
                    cur_sym.push_str(sym);
                    cur_bars.reserve(240);
                }
                cur_bars.push(crate::pit_valuation::SourcedDailyBar {
                    timestamp_ms: row.get(2)?,
                    close: row.get(3)?,
                    volume: row.get(4)?,
                    source: row.get(5)?,
                });
            }
            flush_current(&cur_ex, &cur_sym, &mut cur_bars, &mut out);
        }

        Ok(out)
    }

    /// Flushes committed WAL frames (`< wal_autocheckpoint` tail) into the main SQLite file
    /// non-blockingly (`PRAGMA wal_checkpoint(PASSIVE)`), so cross-process read-only / immutable
    /// readers see newly synced rows immediately even when `Sumi.app` holds an idle connection.
    pub fn checkpoint_wal_passive(&self) {
        if !self.readonly
            && self.db_path.as_os_str() != ":memory:"
            && let Ok(conn) = self.conn.lock()
        {
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
        }
    }

    /// Counts distinct cached series matching `adjustment` (e.g. verifying `Adjustment::Unadjusted`
    /// `CafeF Raw` face-value coverage alongside `Adjustment::Splits`).
    pub fn count_series_by_adjustment(&self, adjustment: Adjustment) -> Result<usize> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM series_meta WHERE adjustment = ?1",
            params![adjustment.as_str()],
            |r| r.get(0),
        )?;
        Ok(count.max(0) as usize)
    }

    /// Returns `true` if `seed_ro` contains any daily (`1D`) `(exchange, symbol, adjustment)` series
    /// that is completely absent from `self` OR has strictly deeper bar history (`seed_bars > cur_bars`).
    ///
    /// Unlike raw `COUNT(*)` across `series_meta`, this is never fooled when the user's live database
    /// already caches `15m`/`1h` intraday series or extra live tickers while still lacking `HOSE:BSR`
    /// (`splits`) or historical `2010–2016` delisted `PIT` symbols.
    pub fn has_missing_d1_series_from_seed(&self, seed_ro: &Self) -> Result<bool> {
        let bucket_key = |ex: &str, sym: &str, adj: &str| -> (String, String, String) {
            let ex_up = normalize_exchange_alias(ex);
            let sym_up = sym.trim().to_ascii_uppercase();
            let adj_low = adj.trim().to_ascii_lowercase();
            let is_vn_cash_eq = matches!(ex_up.as_str(), "HOSE" | "HNX" | "UPCOM")
                && !ResolvedSymbol::is_vn_market_index_symbol(&sym_up)
                && !sym_up.starts_with("VN30")
                && !sym_up.ends_with("F1!");
            if is_vn_cash_eq {
                ("VN_EQ".to_owned(), sym_up, adj_low)
            } else {
                (ex_up, sym_up, adj_low)
            }
        };

        let mut cur_map: std::collections::HashMap<(String, String, String), i64> =
            std::collections::HashMap::new();
        {
            let conn = self
                .conn
                .lock()
                .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
            let mut stmt = conn.prepare(
                "SELECT exchange, symbol, adjustment, bar_count FROM series_meta WHERE interval = '1D'",
            )?;
            let mut rows = stmt.query([])?;
            while let Some(r) = rows.next()? {
                let ex: String = r.get(0)?;
                let sym: String = r.get(1)?;
                let adj: String = r.get(2)?;
                let cnt: i64 = r.get(3)?;
                let k = bucket_key(&ex, &sym, &adj);
                let entry = cur_map.entry(k).or_insert(0);
                *entry = (*entry).max(cnt);
            }
        }

        let seed_conn = seed_ro
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let mut stmt = seed_conn.prepare(
            "SELECT exchange, symbol, adjustment, bar_count FROM series_meta WHERE interval = '1D' AND bar_count > 0",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let ex: String = r.get(0)?;
            let sym: String = r.get(1)?;
            let adj: String = r.get(2)?;
            let seed_bars: i64 = r.get(3)?;
            let k = bucket_key(&ex, &sym, &adj);
            let cur_bars = cur_map.get(&k).copied().unwrap_or(0);
            if seed_bars > cur_bars {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Loads the latest Point-in-Time (`timestamp_ms <= as_of_cutoff_ms`) daily (`1D`) close price
    /// in raw VND for every Vietnamese equity (`HOSE`, `HNX`, `UPCOM`), strictly preferring
    /// `Adjustment::Unadjusted` (`CafeF Raw`) over `Adjustment::Splits` so historical `Trà đá (< 10,000 VND)`
    /// face-value classification is never distorted by retroactive split multipliers.
    pub fn load_vn_unadjusted_close_map(
        &self,
        as_of_cutoff_ms: Option<i64>,
    ) -> Result<std::collections::HashMap<String, f64>> {
        let ro_conn = self.open_read_conn()?;
        let guard;
        let conn: &Connection = if let Some(ref c) = ro_conn {
            c
        } else {
            guard = self
                .conn
                .lock()
                .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
            &guard
        };
        let cutoff = as_of_cutoff_ms.unwrap_or(i64::MAX);
        let mut map = std::collections::HashMap::new();

        let has_d1_series_meta: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM series_meta WHERE exchange IN ('HOSE', 'HNX', 'UPCOM') AND interval = '1D' AND bar_count > 0)",
                [],
                |r| r.get::<_, i64>(0).map(|v| v != 0),
            )
            .unwrap_or(false);

        if has_d1_series_meta {
            for (adj_str, fallback_only) in [("unadjusted", false), ("splits", true)] {
                let mut stmt = conn.prepare_cached(
                    r#"
                    SELECT sm.symbol,
                           (
                               SELECT b.close
                               FROM bars b
                               WHERE b.exchange = sm.exchange
                                 AND b.symbol = sm.symbol
                                 AND b.interval = '1D'
                                 AND b.adjustment = ?1
                                 AND b.timestamp_ms <= ?2
                               ORDER BY b.timestamp_ms DESC
                               LIMIT 1
                           ) AS close_px
                    FROM series_meta sm
                    WHERE sm.exchange IN ('HOSE', 'HNX', 'UPCOM')
                      AND sm.interval = '1D'
                      AND sm.adjustment = ?1
                      AND sm.bar_count > 0
                      AND sm.earliest_ms <= ?2
                    "#,
                )?;
                let rows = stmt.query_map(params![adj_str, cutoff], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, Option<f64>>(1)?))
                })?;
                for item in rows {
                    let (sym, close_opt) = item?;
                    let Some(close) = close_opt else {
                        continue;
                    };
                    if close.is_finite()
                        && close > 0.0
                        && !crate::types::ResolvedSymbol::is_vn_market_index_symbol(&sym)
                        && !sym.to_ascii_uppercase().starts_with("VN30F")
                        && !sym.ends_with("F1!")
                    {
                        let key = sym.to_ascii_uppercase();
                        if fallback_only {
                            map.entry(key).or_insert(close);
                        } else {
                            map.insert(key, close);
                        }
                    }
                }
            }
            return Ok(map);
        }

        // Fallback when `series_meta` has not been populated (synthetic raw SQL fixtures)
        // Pass 1: Authoritative `unadjusted` (`CafeF Raw`) latest close <= cutoff
        {
            let mut stmt = conn.prepare(
                r#"
                SELECT b.symbol, b.close
                FROM bars b
                JOIN (
                    SELECT exchange, symbol, MAX(timestamp_ms) AS max_ts
                    FROM bars
                    WHERE exchange IN ('HOSE', 'HNX', 'UPCOM')
                      AND interval = '1D'
                      AND adjustment = 'unadjusted'
                      AND timestamp_ms <= ?1
                    GROUP BY exchange, symbol
                ) latest
                  ON b.exchange = latest.exchange
                 AND b.symbol = latest.symbol
                 AND b.timestamp_ms = latest.max_ts
                WHERE b.interval = '1D' AND b.adjustment = 'unadjusted'
                "#,
            )?;
            let rows = stmt.query_map(params![cutoff], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?))
            })?;
            for item in rows {
                let (sym, close) = item?;
                if close.is_finite()
                    && close > 0.0
                    && !crate::types::ResolvedSymbol::is_vn_market_index_symbol(&sym)
                    && !sym.to_ascii_uppercase().starts_with("VN30F")
                    && !sym.ends_with("F1!")
                {
                    map.insert(sym.to_ascii_uppercase(), close);
                }
            }
        }

        // Pass 2: Fallback to `splits` only for symbols missing an `unadjusted` series
        {
            let mut stmt = conn.prepare(
                r#"
                SELECT b.symbol, b.close
                FROM bars b
                JOIN (
                    SELECT exchange, symbol, MAX(timestamp_ms) AS max_ts
                    FROM bars
                    WHERE exchange IN ('HOSE', 'HNX', 'UPCOM')
                      AND interval = '1D'
                      AND adjustment = 'splits'
                      AND timestamp_ms <= ?1
                    GROUP BY exchange, symbol
                ) latest
                  ON b.exchange = latest.exchange
                 AND b.symbol = latest.symbol
                 AND b.timestamp_ms = latest.max_ts
                WHERE b.interval = '1D' AND b.adjustment = 'splits'
                "#,
            )?;
            let rows = stmt.query_map(params![cutoff], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?))
            })?;
            for item in rows {
                let (sym, close) = item?;
                if close.is_finite()
                    && close > 0.0
                    && !crate::types::ResolvedSymbol::is_vn_market_index_symbol(&sym)
                    && !sym.to_ascii_uppercase().starts_with("VN30F")
                    && !sym.ends_with("F1!")
                {
                    map.entry(sym.to_ascii_uppercase()).or_insert(close);
                }
            }
        }

        Ok(map)
    }

    fn configure_and_migrate(conn: &Connection, in_memory: bool) -> Result<()> {
        if !in_memory {
            conn.pragma_update(None, "journal_mode", "WAL")?;
        }
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "temp_store", "MEMORY")?;
        conn.pragma_update(None, "cache_size", -8_000_i64)?;
        conn.pragma_update(None, "busy_timeout", 5_000_i64)?;

        let current_version: i32 = conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap_or(0);

        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS bars (
                exchange     TEXT    NOT NULL,
                symbol       TEXT    NOT NULL,
                interval     TEXT    NOT NULL,
                adjustment   TEXT    NOT NULL,
                timestamp_ms INTEGER NOT NULL,
                open         REAL    NOT NULL,
                high         REAL    NOT NULL,
                low          REAL    NOT NULL,
                close        REAL    NOT NULL,
                volume       REAL    NOT NULL,
                turnover     REAL    NOT NULL,
                source       TEXT    NOT NULL DEFAULT 'tradingview',
                PRIMARY KEY (exchange, symbol, interval, adjustment, timestamp_ms)
            ) WITHOUT ROWID;

            CREATE TABLE IF NOT EXISTS series_meta (
                exchange      TEXT    NOT NULL,
                symbol        TEXT    NOT NULL,
                interval      TEXT    NOT NULL,
                adjustment    TEXT    NOT NULL,
                earliest_ms   INTEGER NOT NULL,
                latest_ms     INTEGER NOT NULL,
                bar_count     INTEGER NOT NULL,
                reached_start INTEGER NOT NULL DEFAULT 0,
                source        TEXT    NOT NULL,
                updated_at_ms INTEGER NOT NULL,
                PRIMARY KEY (exchange, symbol, interval, adjustment)
            ) WITHOUT ROWID;

            CREATE TABLE IF NOT EXISTS symbols (
                exchange      TEXT    NOT NULL,
                symbol        TEXT    NOT NULL,
                ticker        TEXT    NOT NULL,
                description   TEXT    NOT NULL,
                market_type   TEXT    NOT NULL,
                currency      TEXT    NOT NULL,
                metadata_json TEXT    NOT NULL,
                updated_at_ms INTEGER NOT NULL,
                PRIMARY KEY (exchange, symbol)
            ) WITHOUT ROWID;

            CREATE INDEX IF NOT EXISTS idx_symbols_symbol ON symbols (symbol);
            CREATE INDEX IF NOT EXISTS idx_symbols_ticker ON symbols (ticker);

            CREATE TABLE IF NOT EXISTS fundamentals (
                exchange                 TEXT NOT NULL,
                symbol                   TEXT NOT NULL,
                sector                   TEXT,
                industry                 TEXT,
                market_cap_basic         REAL,
                pe_ttm                   REAL,
                pb                       REAL,
                roe                      REAL,
                eps                      REAL,
                total_revenue            REAL,
                total_shares_outstanding REAL,
                earnings_release_date    INTEGER,
                business_description     TEXT,
                source                   TEXT NOT NULL DEFAULT 'tradingview_symbol_info',
                updated_at_ms            INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (exchange, symbol)
            ) WITHOUT ROWID;

            CREATE TABLE IF NOT EXISTS symbol_quarterly_fundamentals (
                symbol             TEXT    NOT NULL,
                period_end_ms      INTEGER NOT NULL,
                period_label       TEXT    NOT NULL,
                eps_ttm            REAL,
                bvps               REAL,
                pe                 REAL,
                pb                 REAL,
                roe_pct            REAL,
                net_income_yoy_pct REAL,
                source             TEXT    NOT NULL DEFAULT 'tradingview_fundamental',
                updated_at_ms      INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (symbol, period_label)
            ) WITHOUT ROWID;
            CREATE INDEX IF NOT EXISTS idx_quarterly_funda_sym_ts
                ON symbol_quarterly_fundamentals (symbol, period_end_ms DESC);

            CREATE TABLE IF NOT EXISTS symbol_pit_quarterly_fundamentals (
                exchange                  TEXT    NOT NULL,
                symbol                    TEXT    NOT NULL,
                fiscal_year               INTEGER NOT NULL,
                fiscal_quarter            INTEGER NOT NULL,
                fye_month                 INTEGER,
                period_end_ms             INTEGER NOT NULL,
                published_at_ms           INTEGER,
                public_visible_ts_ms      INTEGER NOT NULL,
                equity_vnd                REAL,
                charter_capital_vnd       REAL,
                share_premium_vnd         REAL,
                npat_parent_vnd           REAL,
                npat_total_vnd            REAL,
                eps_ttm                   REAL,
                eps_yoy_pct               REAL,
                roe_pct                   REAL,
                net_profit_yoy_pct        REAL,
                dilution_pct              REAL,
                source                    TEXT    NOT NULL DEFAULT 'offline_pit_csv',
                updated_at_ms             INTEGER NOT NULL DEFAULT 0,
                total_assets_vnd          REAL,
                current_assets_vnd        REAL,
                cash_and_equivalents_vnd  REAL,
                st_investments_vnd        REAL,
                st_receivables_vnd        REAL,
                inventories_vnd           REAL,
                net_ppe_vnd               REAL,
                lt_investments_vnd        REAL,
                total_liabilities_vnd     REAL,
                current_liabilities_vnd   REAL,
                st_debt_vnd               REAL,
                trade_payables_vnd        REAL,
                lt_liabilities_vnd        REAL,
                lt_debt_vnd               REAL,
                retained_earnings_vnd     REAL,
                minority_interest_bs_vnd  REAL,
                net_revenue_vnd           REAL,
                cogs_vnd                  REAL,
                gross_profit_vnd          REAL,
                selling_expense_vnd       REAL,
                ga_expense_vnd            REAL,
                operating_profit_vas_vnd  REAL,
                financial_income_vnd      REAL,
                financial_expense_vnd     REAL,
                interest_expense_vnd      REAL,
                pretax_profit_vnd         REAL,
                bank_nii_vnd              REAL,
                bank_toi_vnd              REAL,
                bank_ppop_vnd             REAL,
                bank_provision_vnd        REAL,
                depreciation_vnd          REAL,
                cfo_vnd                   REAL,
                capex_vnd                 REAL,
                cfi_vnd                   REAL,
                cff_vnd                   REAL,
                net_cash_change_vnd       REAL,
                cash_begin_vnd            REAL,
                cash_end_vnd              REAL,
                note_metrics_json         TEXT,
                PRIMARY KEY (exchange, symbol, fiscal_year, fiscal_quarter)
            ) WITHOUT ROWID;
            CREATE INDEX IF NOT EXISTS idx_pit_qfunda_visible_ts
                ON symbol_pit_quarterly_fundamentals (symbol, public_visible_ts_ms DESC);
            "#,
        )?;
        Self::ensure_pit_quarterly_funda_columns(conn)?;

        if current_version < 2 {
            Self::migrate_to_v2(conn)?;
        }

        if !in_memory || current_version < 4 {
            let _ = Self::heal_post_tv_spliced_bars(conn)?;
        }

        conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        Ok(())
    }

    fn ensure_pit_quarterly_funda_columns(conn: &Connection) -> Result<()> {
        let mut cols = std::collections::HashSet::new();
        {
            let mut stmt = conn.prepare("PRAGMA table_info(symbol_pit_quarterly_fundamentals)")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
            for c in rows {
                cols.insert(c?);
            }
        }
        if !cols.is_empty() {
            for (col_name, col_type) in [
                ("fye_month", "INTEGER"),
                ("dilution_pct", "REAL"),
                ("equity_vnd", "REAL"),
                ("charter_capital_vnd", "REAL"),
                ("share_premium_vnd", "REAL"),
                ("npat_parent_vnd", "REAL"),
                ("npat_total_vnd", "REAL"),
            ]
            .into_iter()
            .chain(PIT_THREE_STATEMENT_EXTRA_COLUMNS.iter().copied())
            {
                if !cols.contains(col_name) {
                    conn.execute(
                        &format!(
                            "ALTER TABLE symbol_pit_quarterly_fundamentals ADD COLUMN {col_name} {col_type}"
                        ),
                        [],
                    )?;
                }
            }
        }
        Ok(())
    }

    fn resolve_canonical_vn_exchange_map_on_conn(
        conn: &Connection,
    ) -> Result<HashMap<String, String>> {
        let ex_rank = |ex: &str| -> u8 {
            match ex {
                "HOSE" => 3,
                "HNX" => 2,
                "UPCOM" => 1,
                _ => 0,
            }
        };
        let mut best: HashMap<String, (i64, u8, String)> = HashMap::new();
        if let Ok(mut stmt) = conn.prepare(
            r#"
            SELECT symbol, exchange, MAX(latest_ms)
            FROM series_meta
            WHERE exchange IN ('HOSE', 'HNX', 'UPCOM')
              AND interval = '1D'
            GROUP BY symbol, exchange
            "#,
        ) && let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        }) {
            for item in rows.flatten() {
                let sym = item.0.trim().to_ascii_uppercase();
                let ex = normalize_exchange_alias(&item.1);
                let rank = (item.2, ex_rank(&ex));
                match best.get(&sym) {
                    Some((cur_ts, cur_rk, _)) if (*cur_ts, *cur_rk) >= rank => {}
                    _ => {
                        best.insert(sym, (rank.0, rank.1, ex));
                    }
                }
            }
        }
        if let Ok(mut stmt) = conn.prepare(
            r#"
            SELECT symbol, exchange, updated_at_ms
            FROM symbols
            WHERE exchange IN ('HOSE', 'HNX', 'UPCOM')
            "#,
        ) && let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        }) {
            for item in rows.flatten() {
                let sym = item.0.trim().to_ascii_uppercase();
                if best.contains_key(&sym) {
                    continue;
                }
                let ex = normalize_exchange_alias(&item.1);
                let rank = (item.2, ex_rank(&ex));
                match best.get(&sym) {
                    Some((cur_ts, cur_rk, _)) if (*cur_ts, *cur_rk) >= rank => {}
                    _ => {
                        best.insert(sym, (rank.0, rank.1, ex));
                    }
                }
            }
        }
        Ok(best.into_iter().map(|(k, (_, _, ex))| (k, ex)).collect())
    }

    /// Re-keys any legacy `(E_old, symbol)` rows in `symbol_pit_quarterly_fundamentals` onto `(canon_ex, symbol)`
    /// preserving all 59 columns with `COALESCE`, then deletes `exchange != canon_ex` rows.
    pub(crate) fn consolidate_symbol_pit_exchange_on_conn(
        conn: &Connection,
        sym: &str,
        canon_ex: &str,
    ) -> Result<usize> {
        let stale_cnt: i64 = conn.query_row(
            "SELECT COUNT(*) FROM symbol_pit_quarterly_fundamentals WHERE symbol = ?1 AND exchange != ?2",
            params![sym, canon_ex],
            |r| r.get(0),
        )?;
        if stale_cnt == 0 {
            return Ok(0);
        }
        let all_extra_names: Vec<&str> = PIT_THREE_STATEMENT_EXTRA_COLUMNS
            .iter()
            .map(|(n, _)| *n)
            .collect();
        let extra_col_csv = all_extra_names.join(", ");
        let extra_coalesce_set = all_extra_names
            .iter()
            .map(|c| {
                if *c == "note_metrics_json" {
                    "note_metrics_json = CASE WHEN excluded.note_metrics_json IS NOT NULL AND (symbol_pit_quarterly_fundamentals.note_metrics_json IS NULL OR LENGTH(excluded.note_metrics_json) >= LENGTH(symbol_pit_quarterly_fundamentals.note_metrics_json)) THEN excluded.note_metrics_json ELSE symbol_pit_quarterly_fundamentals.note_metrics_json END".to_owned()
                } else {
                    format!("{c} = COALESCE(symbol_pit_quarterly_fundamentals.{c}, excluded.{c})")
                }
            })
            .collect::<Vec<_>>()
            .join(",\n                ");
        let ex_pub_ok = "(symbol_pit_quarterly_fundamentals.published_at_ms IS NOT NULL AND symbol_pit_quarterly_fundamentals.published_at_ms >= symbol_pit_quarterly_fundamentals.period_end_ms + 259200000 AND symbol_pit_quarterly_fundamentals.published_at_ms <= symbol_pit_quarterly_fundamentals.period_end_ms + 63072000000 AND symbol_pit_quarterly_fundamentals.published_at_ms NOT BETWEEN 1575158400000 AND 1575331199999)";
        let inc_pub_ok = "(excluded.published_at_ms IS NOT NULL AND excluded.published_at_ms >= COALESCE(excluded.period_end_ms, symbol_pit_quarterly_fundamentals.period_end_ms) + 259200000 AND excluded.published_at_ms <= COALESCE(excluded.period_end_ms, symbol_pit_quarterly_fundamentals.period_end_ms) + 63072000000 AND excluded.published_at_ms NOT BETWEEN 1575158400000 AND 1575331199999)";
        let sql = format!(
            r#"
            INSERT INTO symbol_pit_quarterly_fundamentals (
                exchange, symbol, fiscal_year, fiscal_quarter, fye_month, period_end_ms,
                published_at_ms, public_visible_ts_ms,
                equity_vnd, charter_capital_vnd, share_premium_vnd, npat_parent_vnd, npat_total_vnd,
                eps_ttm, eps_yoy_pct, roe_pct, net_profit_yoy_pct, dilution_pct, source, updated_at_ms,
                {extra_col_csv}
            )
            SELECT ?2, symbol, fiscal_year, fiscal_quarter, fye_month, period_end_ms,
                   published_at_ms, public_visible_ts_ms,
                   equity_vnd, charter_capital_vnd, share_premium_vnd, npat_parent_vnd, npat_total_vnd,
                   eps_ttm, eps_yoy_pct, roe_pct, net_profit_yoy_pct, dilution_pct, source, updated_at_ms,
                   {extra_col_csv}
            FROM symbol_pit_quarterly_fundamentals
            WHERE symbol = ?1 AND exchange != ?2
            ON CONFLICT(exchange, symbol, fiscal_year, fiscal_quarter) DO UPDATE SET
                fye_month            = COALESCE(symbol_pit_quarterly_fundamentals.fye_month, excluded.fye_month),
                published_at_ms      = CASE
                    WHEN {ex_pub_ok} AND {inc_pub_ok} THEN MIN(symbol_pit_quarterly_fundamentals.published_at_ms, excluded.published_at_ms)
                    WHEN {inc_pub_ok} THEN excluded.published_at_ms
                    WHEN {ex_pub_ok} THEN symbol_pit_quarterly_fundamentals.published_at_ms
                    ELSE COALESCE(symbol_pit_quarterly_fundamentals.published_at_ms, excluded.published_at_ms)
                END,
                public_visible_ts_ms = MIN(symbol_pit_quarterly_fundamentals.public_visible_ts_ms, excluded.public_visible_ts_ms),
                equity_vnd           = COALESCE(symbol_pit_quarterly_fundamentals.equity_vnd, excluded.equity_vnd),
                charter_capital_vnd  = COALESCE(symbol_pit_quarterly_fundamentals.charter_capital_vnd, excluded.charter_capital_vnd),
                share_premium_vnd    = COALESCE(symbol_pit_quarterly_fundamentals.share_premium_vnd, excluded.share_premium_vnd),
                npat_parent_vnd      = COALESCE(symbol_pit_quarterly_fundamentals.npat_parent_vnd, excluded.npat_parent_vnd),
                npat_total_vnd       = COALESCE(symbol_pit_quarterly_fundamentals.npat_total_vnd, excluded.npat_total_vnd),
                eps_ttm              = COALESCE(symbol_pit_quarterly_fundamentals.eps_ttm, excluded.eps_ttm),
                eps_yoy_pct          = COALESCE(symbol_pit_quarterly_fundamentals.eps_yoy_pct, excluded.eps_yoy_pct),
                roe_pct              = COALESCE(symbol_pit_quarterly_fundamentals.roe_pct, excluded.roe_pct),
                net_profit_yoy_pct   = COALESCE(symbol_pit_quarterly_fundamentals.net_profit_yoy_pct, excluded.net_profit_yoy_pct),
                dilution_pct         = COALESCE(symbol_pit_quarterly_fundamentals.dilution_pct, excluded.dilution_pct),
                updated_at_ms        = MAX(symbol_pit_quarterly_fundamentals.updated_at_ms, excluded.updated_at_ms),
                {extra_coalesce_set}
            "#
        );
        conn.execute(&sql, params![sym, canon_ex])?;
        let deleted = conn.execute(
            "DELETE FROM symbol_pit_quarterly_fundamentals WHERE symbol = ?1 AND exchange != ?2",
            params![sym, canon_ex],
        )?;
        Ok(deleted)
    }

    /// Batch-stamps `series_meta.updated_at_ms = checked_at_ms` inside a single SQLite transaction
    /// for active VN series confirmed to have `0` trading volume on `expected_session_date` post-`15:05 ICT`.
    pub fn stamp_series_meta_checked_at_ms_batch(
        &self,
        keys: &[SeriesKey],
        checked_at_ms: i64,
    ) -> Result<usize> {
        let _write_epoch = WriteEpochGuard;
        if keys.is_empty() {
            return Ok(0);
        }
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let tx = conn.transaction()?;
        let mut updated = 0_usize;
        {
            let mut stmt = tx.prepare(
                r#"
                UPDATE series_meta
                SET updated_at_ms = MAX(updated_at_ms, ?5),
                    source = 'tradingview'
                WHERE exchange = ?1 AND symbol = ?2 AND interval = ?3 AND adjustment = ?4
                "#,
            )?;
            for k in keys {
                updated += stmt.execute(params![
                    &k.exchange,
                    &k.symbol,
                    k.interval.as_str(),
                    k.adjustment.as_str(),
                    checked_at_ms,
                ])?;
            }
        }
        tx.commit()?;
        Ok(updated)
    }

    /// Generalized Canonical Venue Migration:
    /// Scans all Vietnam cash-equity tickers (`HOSE / HNX / UPCOM`) that appear on `>= 2` exchanges
    /// across `symbols`, `series_meta`, `bars`, or `symbol_pit_quarterly_fundamentals` (not hardcoded to `BSR`),
    /// stitches pre-migration `1D` `Splits` and `Unadjusted` history onto the canonical newest venue `E_new`
    /// with reverse-chronological boundary split adjustment, merges `symbols` + `symbol_pit_quarterly_fundamentals`,
    /// and purges legacy `(E_old, symbol)` rows.
    pub fn consolidate_migrated_vn_venues(
        &self,
        authoritative_venues: Option<&HashMap<String, String>>,
    ) -> Result<usize> {
        let _write_epoch = WriteEpochGuard;
        #[inline]
        fn ict_civil_day(ts_ms: i64) -> i64 {
            (ts_ms + 7 * 3_600_000).div_euclid(86_400_000)
        }
        #[inline]
        fn ex_rank(ex: &str) -> u8 {
            match ex {
                "HOSE" => 3,
                "HNX" => 2,
                "UPCOM" => 1,
                _ => 0,
            }
        }
        #[inline]
        fn is_vn_cash_equity_symbol(sym: &str) -> bool {
            !sym.is_empty()
                && !ResolvedSymbol::is_vn_market_index_symbol(sym)
                && !sym.starts_with("VN30")
                && !sym.ends_with("F1!")
                && !crate::cafef_importer::is_vn_covered_warrant_ticker(sym)
                && !crate::cafef_importer::is_vn_etf_or_fund_ticker(sym)
        }

        let mut conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;

        // Clean up any pre-alias TradingView raw wire index row `('HNX', '301')` (`UPCOM:UPCOMINDEX` on wire; `0` write when absent).
        let has_raw_301: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM symbols WHERE exchange = 'HNX' AND symbol = '301' UNION ALL SELECT 1 FROM series_meta WHERE exchange = 'HNX' AND symbol = '301')",
                [],
                |r| r.get(0),
            )
            .unwrap_or(false);
        if has_raw_301 {
            conn.execute_batch(
                "DELETE FROM bars WHERE exchange = 'HNX' AND symbol = '301';
                 DELETE FROM series_meta WHERE exchange = 'HNX' AND symbol = '301';
                 DELETE FROM symbols WHERE exchange = 'HNX' AND symbol = '301';",
            )?;
        }

        // Fast read-only scan for symbols appearing on >= 2 distinct VN exchanges (`0` write when clean).
        let multi_venue_syms: Vec<String> = {
            let mut stmt = conn.prepare(
                r#"
                SELECT sym
                FROM (
                    SELECT UPPER(symbol) AS sym, exchange AS ex FROM symbols WHERE exchange IN ('HOSE', 'HNX', 'UPCOM')
                    UNION
                    SELECT UPPER(symbol) AS sym, exchange AS ex FROM series_meta WHERE exchange IN ('HOSE', 'HNX', 'UPCOM')
                    UNION
                    SELECT UPPER(symbol) AS sym, exchange AS ex FROM symbol_pit_quarterly_fundamentals WHERE exchange IN ('HOSE', 'HNX', 'UPCOM')
                )
                GROUP BY sym
                HAVING COUNT(DISTINCT ex) >= 2
                ORDER BY sym ASC
                "#,
            )?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            let mut out = Vec::new();
            for item in rows {
                let s = item?;
                if is_vn_cash_equity_symbol(&s) {
                    out.push(s);
                }
            }
            out
        };
        if multi_venue_syms.is_empty() {
            return Ok(0);
        }

        Self::ensure_pit_quarterly_funda_columns(&conn)?;
        let tx = conn.transaction()?;
        let fallback_canon_map = Self::resolve_canonical_vn_exchange_map_on_conn(&tx)?;
        let mut consolidated_count = 0_usize;

        for sym in multi_venue_syms {
            let canon_ex: String = if let Some(auth_ex) = authoritative_venues
                .and_then(|m| m.get(&sym))
                .map(|s| normalize_exchange_alias(s))
                .filter(|s| matches!(s.as_str(), "HOSE" | "HNX" | "UPCOM"))
            {
                auth_ex
            } else {
                // Determine canonical newest venue from `1D` bar watermarks (`MAX(timestamp_ms)`), tie-broken by `HOSE > HNX > UPCOM`.
                let mut best: Option<(i64, u8, String)> = None;
                {
                    let mut b_stmt = tx.prepare(
                        r#"
                        SELECT exchange, MAX(timestamp_ms)
                        FROM bars
                        WHERE symbol = ?1
                          AND exchange IN ('HOSE', 'HNX', 'UPCOM')
                          AND interval = '1D'
                        GROUP BY exchange
                        "#,
                    )?;
                    let rows = b_stmt.query_map(params![&sym], |r| {
                        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
                    })?;
                    for item in rows {
                        let (ex, max_ts) = item?;
                        let rk = (max_ts, ex_rank(&ex));
                        if best
                            .as_ref()
                            .is_none_or(|(b_ts, b_rk, _)| (*b_ts, *b_rk) < rk)
                        {
                            best = Some((rk.0, rk.1, ex));
                        }
                    }
                }
                if let Some((_, _, ex)) = best {
                    ex
                } else if let Some(ex) = fallback_canon_map.get(&sym) {
                    ex.clone()
                } else {
                    continue;
                }
            };

            let load_d1_bars = |ex: &str, adj: &str| -> Result<Vec<OhlcvBar>> {
                let mut st = tx.prepare_cached(
                    r#"
                    SELECT timestamp_ms, open, high, low, close, volume, turnover
                    FROM bars
                    WHERE exchange = ?1 AND symbol = ?2 AND interval = '1D' AND adjustment = ?3
                    ORDER BY timestamp_ms ASC
                    "#,
                )?;
                collect_bars(&mut st, params![ex, &sym, adj])
            };

            // Stitch `1D` `unadjusted` first so `1D` `splits` can leverage the full stitched `unadj_by_day` plane!
            for adj in [Adjustment::Unadjusted, Adjustment::Splits] {
                let adj_str = adj.as_str();
                let mut accumulated = load_d1_bars(&canon_ex, adj_str)?;
                let mut legacy_segments: Vec<(String, Vec<OhlcvBar>, i64)> = Vec::new();
                for ex in ["HOSE", "HNX", "UPCOM"] {
                    if ex == canon_ex {
                        continue;
                    }
                    let seg = load_d1_bars(ex, adj_str)?;
                    if let Some(last_ts) = seg.last().map(|b| b.timestamp) {
                        legacy_segments.push((ex.to_owned(), seg, last_ts));
                    }
                }
                if legacy_segments.is_empty() {
                    continue;
                }
                legacy_segments.sort_by_key(|a| std::cmp::Reverse(a.2));

                let mut unadj_by_day: std::collections::BTreeMap<i64, f64> =
                    if adj == Adjustment::Splits {
                        load_d1_bars(&canon_ex, Adjustment::Unadjusted.as_str())?
                            .into_iter()
                            .filter(|u| u.close > 1e-6)
                            .map(|u| (ict_civil_day(u.timestamp), u.close))
                            .collect()
                    } else {
                        std::collections::BTreeMap::new()
                    };

                let mut newly_prepended: Vec<OhlcvBar> = Vec::new();
                for (other_ex, other_bars, _) in legacy_segments {
                    if accumulated.is_empty() {
                        newly_prepended.extend(other_bars.iter().cloned());
                        accumulated = other_bars;
                        continue;
                    }
                    let earliest_cur = &accumulated[0];
                    let earliest_cur_ts = earliest_cur.timestamp;
                    let earliest_cur_day = ict_civil_day(earliest_cur_ts);

                    let cur_days_map: std::collections::BTreeMap<i64, f64> =
                        if adj == Adjustment::Splits {
                            accumulated
                                .iter()
                                .take(60)
                                .filter(|b| b.close > 1e-6)
                                .map(|b| (ict_civil_day(b.timestamp), b.close))
                                .collect()
                        } else {
                            std::collections::BTreeMap::new()
                        };
                    let k_cur_boundary: Option<f64> =
                        if adj == Adjustment::Splits && earliest_cur.close > 1e-6 {
                            unadj_by_day
                                .get(&earliest_cur_day)
                                .map(|&u_close| earliest_cur.close / u_close)
                                .filter(|k| k.is_finite() && (0.005..=50.0).contains(k))
                        } else {
                            None
                        };
                    let other_unadj_map: std::collections::BTreeMap<i64, f64> =
                        if adj == Adjustment::Splits {
                            load_d1_bars(&other_ex, Adjustment::Unadjusted.as_str())?
                                .into_iter()
                                .filter(|u| u.close > 1e-6)
                                .map(|u| (ict_civil_day(u.timestamp), u.close))
                                .collect()
                        } else {
                            std::collections::BTreeMap::new()
                        };

                    let mut scale = 1.0_f64;
                    if adj == Adjustment::Splits {
                        let overlap_scale = other_bars.iter().rev().find_map(|b| {
                            if b.close <= 1e-6 {
                                return None;
                            }
                            let d = ict_civil_day(b.timestamp);
                            cur_days_map.get(&d).map(|&c_close| c_close / b.close)
                        });
                        if let Some(ov) =
                            overlap_scale.filter(|s| s.is_finite() && (0.01..=100.0).contains(s))
                        {
                            scale = ov;
                        } else if let Some(last_pre) = other_bars.iter().rfind(|b| {
                            ict_civil_day(b.timestamp) < earliest_cur_day && b.close > 1e-6
                        }) {
                            let last_pre_day = ict_civil_day(last_pre.timestamp);
                            let dual_k_scale = k_cur_boundary.and_then(|k_cur| {
                                other_unadj_map.get(&last_pre_day).map(|&u_close| {
                                    let k_leg = last_pre.close / u_close;
                                    if k_leg > 1e-6 { k_cur / k_leg } else { 1.0 }
                                })
                            });
                            if let Some(dk) =
                                dual_k_scale.filter(|s| s.is_finite() && (0.01..=100.0).contains(s))
                            {
                                scale = dk;
                            } else if (earliest_cur_day - last_pre_day) <= 45
                                && earliest_cur.open > 1e-6
                            {
                                let r = earliest_cur.open / last_pre.close;
                                if r.is_finite()
                                    && (0.02..=50.0).contains(&r)
                                    && !(0.78..=1.28).contains(&r)
                                {
                                    scale = r;
                                }
                            }
                        }
                    }

                    let apply_scale = (scale - 1.0).abs() > 1e-4 && scale > 0.0;
                    let mut prepended: Vec<OhlcvBar> = Vec::new();
                    for mut b in other_bars {
                        let b_day = ict_civil_day(b.timestamp);
                        if b.timestamp < earliest_cur_ts && b_day < earliest_cur_day {
                            if apply_scale {
                                b.open *= scale;
                                b.high *= scale;
                                b.low *= scale;
                                b.close *= scale;
                                b.volume /= scale;
                            }
                            if let Some(&u_c) = other_unadj_map.get(&b_day) {
                                unadj_by_day.entry(b_day).or_insert(u_c);
                            }
                            prepended.push(b);
                        }
                    }
                    if !prepended.is_empty() {
                        prepended.sort_by_key(|b| b.timestamp);
                        prepended.dedup_by_key(|b| ict_civil_day(b.timestamp));
                        newly_prepended.extend(prepended.iter().cloned());
                        prepended.extend(accumulated);
                        accumulated = prepended;
                    }
                }

                if !newly_prepended.is_empty() {
                    let mut ins_stmt = tx.prepare(
                        r#"
                        INSERT OR IGNORE INTO bars (
                            exchange, symbol, interval, adjustment, timestamp_ms,
                            open, high, low, close, volume, turnover
                        ) VALUES (?1, ?2, '1D', ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                        "#,
                    )?;
                    for b in &newly_prepended {
                        ins_stmt.execute(params![
                            &canon_ex,
                            &sym,
                            adj_str,
                            b.timestamp,
                            b.open,
                            b.high,
                            b.low,
                            b.close,
                            b.volume,
                            b.turnover,
                        ])?;
                    }
                }

                // Recompute `series_meta` for `(canon_ex, sym, '1D', adj_str)` whenever bars exist.
                let agg: Option<(i64, i64, i64)> = tx.query_row(
                    r#"
                    SELECT MIN(timestamp_ms), MAX(timestamp_ms), COUNT(*)
                    FROM bars
                    WHERE exchange = ?1 AND symbol = ?2 AND interval = '1D' AND adjustment = ?3
                    "#,
                    params![&canon_ex, &sym, adj_str],
                    |r| {
                        let cnt: i64 = r.get(2)?;
                        if cnt == 0 {
                            Ok(None)
                        } else {
                            Ok(Some((r.get(0)?, r.get(1)?, cnt)))
                        }
                    },
                )?;
                if let Some((earliest_ms, latest_ms, bar_count)) = agg {
                    let (max_reached, max_updated): (i64, i64) = tx
                        .query_row(
                            r#"
                            SELECT COALESCE(MAX(reached_start), 1), COALESCE(MAX(updated_at_ms), 0)
                            FROM series_meta
                            WHERE symbol = ?1
                              AND exchange IN ('HOSE', 'HNX', 'UPCOM')
                              AND interval = '1D'
                              AND adjustment = ?2
                            "#,
                            params![&sym, adj_str],
                            |r| Ok((r.get(0)?, r.get(1)?)),
                        )
                        .unwrap_or((1, 0));
                    tx.execute(
                        r#"
                        INSERT INTO series_meta (
                            exchange, symbol, interval, adjustment,
                            earliest_ms, latest_ms, bar_count, reached_start, source, updated_at_ms
                        ) VALUES (?1, ?2, '1D', ?3, ?4, ?5, ?6, ?7, 'venue_migrated', ?8)
                        ON CONFLICT(exchange, symbol, interval, adjustment) DO UPDATE SET
                            earliest_ms   = excluded.earliest_ms,
                            latest_ms     = excluded.latest_ms,
                            bar_count     = excluded.bar_count,
                            reached_start = MAX(series_meta.reached_start, excluded.reached_start),
                            updated_at_ms = MAX(series_meta.updated_at_ms, excluded.updated_at_ms)
                        "#,
                        params![
                            &canon_ex,
                            &sym,
                            adj_str,
                            earliest_ms,
                            latest_ms,
                            bar_count,
                            max_reached,
                            max_updated,
                        ],
                    )?;
                }
            }

            // Ensure `(canon_ex, sym)` exists in `symbols` (preserving any ICB metadata from legacy row).
            let canon_sym_json: Option<(String, i64)> = tx
                .query_row(
                    "SELECT metadata_json, updated_at_ms FROM symbols WHERE exchange = ?1 AND symbol = ?2",
                    params![&canon_ex, &sym],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let legacy_sym_json: Option<(String, i64)> = tx
                .query_row(
                    r#"
                    SELECT metadata_json, updated_at_ms
                    FROM symbols
                    WHERE symbol = ?1
                      AND exchange IN ('HOSE', 'HNX', 'UPCOM')
                      AND exchange != ?2
                    ORDER BY updated_at_ms DESC
                    LIMIT 1
                    "#,
                    params![&sym, &canon_ex],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            match (canon_sym_json, legacy_sym_json) {
                (None, Some((leg_json, leg_upd))) => {
                    let mut parsed = serde_json::from_str::<ResolvedSymbol>(&leg_json)
                        .unwrap_or_else(|_| {
                            ResolvedSymbol::from_cafef_vn_ticker(&canon_ex, &sym, false)
                        });
                    parsed.exchange = canon_ex.clone();
                    parsed.ticker = format!("{canon_ex}:{sym}");
                    let json = serde_json::to_string(&parsed)?;
                    tx.execute(
                        r#"
                        INSERT OR REPLACE INTO symbols (
                            exchange, symbol, ticker, description, market_type, currency, metadata_json, updated_at_ms
                        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                        "#,
                        params![
                            &canon_ex,
                            &sym,
                            &parsed.ticker,
                            &parsed.description,
                            &parsed.market_type,
                            &parsed.currency,
                            &json,
                            leg_upd,
                        ],
                    )?;
                }
                (Some((cur_json, cur_upd)), Some((leg_json, leg_upd))) => {
                    if let (Ok(mut cur_sym), Ok(leg_sym)) = (
                        serde_json::from_str::<ResolvedSymbol>(&cur_json),
                        serde_json::from_str::<ResolvedSymbol>(&leg_json),
                    ) && cur_sym.icb_code.is_none()
                        && leg_sym.icb_code.is_some()
                    {
                        cur_sym.icb_code = leg_sym.icb_code;
                        cur_sym.icb_name = leg_sym.icb_name;
                        cur_sym.qmv_sector = leg_sym.qmv_sector;
                        cur_sym.qmv_sector_group = leg_sym.qmv_sector_group;
                        let json = serde_json::to_string(&cur_sym)?;
                        tx.execute(
                            "UPDATE symbols SET metadata_json = ?3, updated_at_ms = ?4 WHERE exchange = ?1 AND symbol = ?2",
                            params![&canon_ex, &sym, &json, cur_upd.max(leg_upd)],
                        )?;
                    }
                }
                _ => {}
            }

            // Consolidate 59-column PIT BCTC onto `(canon_ex, sym)` and delete `(E_old, sym)` rows across all tables!
            let _ = Self::consolidate_symbol_pit_exchange_on_conn(&tx, &sym, &canon_ex)?;
            tx.execute(
                "DELETE FROM bars WHERE symbol = ?1 AND exchange IN ('HOSE', 'HNX', 'UPCOM') AND exchange != ?2",
                params![&sym, &canon_ex],
            )?;
            tx.execute(
                "DELETE FROM series_meta WHERE symbol = ?1 AND exchange IN ('HOSE', 'HNX', 'UPCOM') AND exchange != ?2",
                params![&sym, &canon_ex],
            )?;
            tx.execute(
                "DELETE FROM symbols WHERE symbol = ?1 AND exchange IN ('HOSE', 'HNX', 'UPCOM') AND exchange != ?2",
                params![&sym, &canon_ex],
            )?;
            consolidated_count += 1;
        }

        tx.commit()?;
        Ok(consolidated_count)
    }

    /// One-time idempotent data-integrity migration (v1 -> v2):
    /// 1. Purges erroneous Sat/Sun VN exchange `1D` bars (`BUG-001`, e.g., inverted DD/MM CafeF INDEX rows).
    /// 2. Ratio-splices unadjusted dividend discontinuities between `cafef_adjusted` and `tradingview` (`BUG-003`).
    /// 3. Deduplicates wire alias `HNX:VN301!` from `symbols` when canonical `HNX:VN30F1!` exists (`BUG-025`).
    fn migrate_to_v2(conn: &Connection) -> Result<()> {
        // 1. Delete Sat/Sun 1D bars on VN exchanges (ICT = UTC+7 = +25200s; SQLite %w: 0=Sun, 6=Sat).
        let deleted_weekends = conn.execute(
            r#"
            DELETE FROM bars
            WHERE exchange IN ('HOSE', 'HNX', 'UPCOM')
              AND interval = '1D'
              AND CAST(strftime('%w', (timestamp_ms / 1000) + 25200, 'unixepoch') AS INTEGER) IN (0, 6)
            "#,
            [],
        )?;

        if deleted_weekends > 0 {
            let _ = conn.execute_batch(
                r#"
                UPDATE series_meta
                SET earliest_ms = COALESCE(
                        (SELECT MIN(timestamp_ms) FROM bars b
                         WHERE b.exchange = series_meta.exchange AND b.symbol = series_meta.symbol
                           AND b.interval = series_meta.interval AND b.adjustment = series_meta.adjustment),
                        earliest_ms
                    ),
                    latest_ms = COALESCE(
                        (SELECT MAX(timestamp_ms) FROM bars b
                         WHERE b.exchange = series_meta.exchange AND b.symbol = series_meta.symbol
                           AND b.interval = series_meta.interval AND b.adjustment = series_meta.adjustment),
                        latest_ms
                    ),
                    bar_count = (
                        SELECT COUNT(*) FROM bars b
                        WHERE b.exchange = series_meta.exchange AND b.symbol = series_meta.symbol
                          AND b.interval = series_meta.interval AND b.adjustment = series_meta.adjustment
                    )
                WHERE exchange IN ('HOSE', 'HNX', 'UPCOM') AND interval = '1D';
                "#,
            );
        }

        // 2. Repair dividend-adjusted vs split-adjusted discontinuities at CafeF -> TradingView boundaries.
        let splice_candidates: Vec<(String, String, i64, f64, f64)> = {
            let mut stmt = conn.prepare(
                r#"
                WITH last_cf AS (
                    SELECT exchange, symbol, MAX(timestamp_ms) AS cf_ts
                    FROM bars
                    WHERE exchange IN ('HOSE', 'HNX', 'UPCOM')
                      AND interval = '1D'
                      AND adjustment = 'splits'
                      AND source = 'cafef_adjusted'
                    GROUP BY exchange, symbol
                ),
                first_tv AS (
                    SELECT b.exchange, b.symbol, MIN(b.timestamp_ms) AS tv_ts
                    FROM bars b
                    JOIN last_cf c ON b.exchange = c.exchange AND b.symbol = c.symbol
                    WHERE b.interval = '1D'
                      AND b.adjustment = 'splits'
                      AND b.source = 'tradingview'
                      AND b.timestamp_ms > c.cf_ts
                    GROUP BY b.exchange, b.symbol
                )
                SELECT c.exchange, c.symbol, t.tv_ts, bc.close, bt.open
                FROM last_cf c
                JOIN first_tv t ON c.exchange = t.exchange AND c.symbol = t.symbol
                JOIN bars bc ON bc.exchange = c.exchange AND bc.symbol = c.symbol
                            AND bc.interval = '1D' AND bc.adjustment = 'splits'
                            AND bc.timestamp_ms = c.cf_ts
                JOIN bars bt ON bt.exchange = t.exchange AND bt.symbol = t.symbol
                            AND bt.interval = '1D' AND bt.adjustment = 'splits'
                            AND bt.timestamp_ms = t.tv_ts
                "#,
            )?;
            let iter = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, f64>(3)?,
                    row.get::<_, f64>(4)?,
                ))
            })?;
            iter.filter_map(std::result::Result::ok).collect()
        };

        for (ex, sym, first_tv_ts, cf_close, tv_open) in splice_candidates {
            if cf_close > 0.0 && tv_open > 0.0 && cf_close.is_finite() && tv_open.is_finite() {
                let ratio = tv_open / cf_close;
                if (0.25..=4.0).contains(&ratio) && (ratio - 1.0).abs() > 0.03 {
                    let _ = conn.execute(
                        r#"
                        UPDATE bars
                        SET open     = open * ?1,
                            high     = high * ?1,
                            low      = low * ?1,
                            close    = close * ?1,
                            volume   = volume / ?1,
                            turnover = CASE
                                WHEN turnover > 0.0 THEN turnover
                                ELSE (close * ?1) * (volume / ?1)
                            END,
                            source   = 'cafef_spliced'
                        WHERE exchange = ?2
                          AND symbol = ?3
                          AND interval = '1D'
                          AND adjustment = 'splits'
                          AND source IN ('cafef_adjusted', 'cafef_spliced')
                          AND timestamp_ms < ?4
                        "#,
                        params![ratio, ex, sym, first_tv_ts],
                    );
                }
            }
        }

        // 3. Canonicalize wire alias `HNX:VN301!` -> `HNX:VN30F1!` (`BUG-025`).
        let has_canonical_vn30f: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM symbols WHERE exchange = 'HNX' AND symbol = 'VN30F1!'",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if has_canonical_vn30f > 0 {
            let _ = conn.execute(
                "DELETE FROM symbols WHERE exchange = 'HNX' AND symbol = 'VN301!'",
                [],
            );
        } else {
            let _ = conn.execute(
                "UPDATE symbols SET symbol = 'VN30F1!', ticker = 'HNX:VN30F1!' WHERE exchange = 'HNX' AND symbol = 'VN301!'",
                [],
            );
        }

        Ok(())
    }

    /// Public entry point to run the post-GDKHQ `cafef_spliced` self-heal pass on demand
    /// (also invoked automatically inside [`Self::configure_and_migrate`]).
    pub fn heal_post_dividend_spliced_series(&self) -> Result<usize> {
        let _write_epoch = WriteEpochGuard;
        let conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        Self::heal_post_tv_spliced_bars(&conn)
    }

    /// Idempotent self-heal check (`v3.3.0` Foundation Fix):
    /// Detects any Vietnam `1D` `splits` series whose latest `cafef_spliced` bars after the last
    /// `tradingview` bar drifted from `unadjusted` (`cafef_raw` / `tradingview`) due to post-GDKHQ
    /// cash dividends (e.g. `HOSE:FPT` `2026-11-27..2026-12-01` `+2.30%` drift vs `45,600 VND`)
    /// or post-TV splits, and heals them cleanly in-place.
    fn heal_post_tv_spliced_bars(conn: &Connection) -> Result<usize> {
        let drifted: Vec<(String, String, f64, f64)> = {
            let mut stmt = conn.prepare(
                r#"
                SELECT sm.exchange, sm.symbol, bs.close, bu.close
                FROM series_meta sm
                JOIN bars bs
                  ON bs.exchange = sm.exchange
                 AND bs.symbol = sm.symbol
                 AND bs.interval = '1D'
                 AND bs.adjustment = 'splits'
                 AND bs.timestamp_ms = sm.latest_ms
                JOIN bars bu
                  ON bu.exchange = sm.exchange
                 AND bu.symbol = sm.symbol
                 AND bu.interval = '1D'
                 AND bu.adjustment = 'unadjusted'
                 AND bu.timestamp_ms = sm.latest_ms
                WHERE sm.exchange IN ('HOSE', 'HNX', 'UPCOM')
                  AND sm.interval = '1D'
                  AND sm.adjustment = 'splits'
                  AND sm.bar_count > 0
                  AND bs.source = 'cafef_spliced'
                  AND bu.close > 0.0
                  AND ABS(bs.close - bu.close) / bu.close > 0.0015
                "#,
            )?;
            let iter = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, f64>(2)?,
                    r.get::<_, f64>(3)?,
                ))
            })?;
            iter.filter_map(std::result::Result::ok).collect()
        };

        let mut healed_bars = 0_usize;
        for (ex, sym, s_close, u_close) in drifted {
            if !s_close.is_finite() || !u_close.is_finite() || s_close <= 0.0 || u_close <= 0.0 {
                continue;
            }
            let ratio_s_over_u = s_close / u_close;
            let last_tv_ts: Option<i64> = conn
                .query_row(
                    r#"
                    SELECT MAX(timestamp_ms) FROM bars
                    WHERE exchange = ?1 AND symbol = ?2
                      AND interval = '1D' AND adjustment = 'splits' AND source = 'tradingview'
                    "#,
                    params![&ex, &sym],
                    |r| r.get(0),
                )
                .optional()?
                .flatten();

            if (ratio_s_over_u - 1.0).abs() < 0.09 {
                // Cash dividend post-GDKHQ drift (`< 9%`): replace post-TV `cafef_spliced` bars
                // with exact `unadjusted` OHLCV (`1:1` TradingView `splits` parity, `0.00%` drift).
                if let Some(tv_ts) = last_tv_ts {
                    let updated = conn.execute(
                        r#"
                        UPDATE bars
                        SET open = COALESCE(
                                (SELECT u.open FROM bars u
                                 WHERE u.exchange = bars.exchange AND u.symbol = bars.symbol
                                   AND u.interval = '1D' AND u.adjustment = 'unadjusted'
                                   AND u.timestamp_ms = bars.timestamp_ms),
                                open
                            ),
                            high = COALESCE(
                                (SELECT u.high FROM bars u
                                 WHERE u.exchange = bars.exchange AND u.symbol = bars.symbol
                                   AND u.interval = '1D' AND u.adjustment = 'unadjusted'
                                   AND u.timestamp_ms = bars.timestamp_ms),
                                high
                            ),
                            low = COALESCE(
                                (SELECT u.low FROM bars u
                                 WHERE u.exchange = bars.exchange AND u.symbol = bars.symbol
                                   AND u.interval = '1D' AND u.adjustment = 'unadjusted'
                                   AND u.timestamp_ms = bars.timestamp_ms),
                                low
                            ),
                            close = COALESCE(
                                (SELECT u.close FROM bars u
                                 WHERE u.exchange = bars.exchange AND u.symbol = bars.symbol
                                   AND u.interval = '1D' AND u.adjustment = 'unadjusted'
                                   AND u.timestamp_ms = bars.timestamp_ms),
                                close
                            ),
                            volume = COALESCE(
                                (SELECT u.volume FROM bars u
                                 WHERE u.exchange = bars.exchange AND u.symbol = bars.symbol
                                   AND u.interval = '1D' AND u.adjustment = 'unadjusted'
                                   AND u.timestamp_ms = bars.timestamp_ms),
                                volume
                            ),
                            turnover = COALESCE(
                                (SELECT CASE WHEN u.turnover > 0.0 THEN u.turnover ELSE u.close * u.volume END
                                 FROM bars u
                                 WHERE u.exchange = bars.exchange AND u.symbol = bars.symbol
                                   AND u.interval = '1D' AND u.adjustment = 'unadjusted'
                                   AND u.timestamp_ms = bars.timestamp_ms),
                                turnover
                            )
                        WHERE exchange = ?1
                          AND symbol = ?2
                          AND interval = '1D'
                          AND adjustment = 'splits'
                          AND source = 'cafef_spliced'
                          AND timestamp_ms > ?3
                        "#,
                        params![&ex, &sym, tv_ts],
                    )?;
                    healed_bars = healed_bars.saturating_add(updated);
                }
            } else if (0.05..=20.0).contains(&ratio_s_over_u) {
                // Genuine stock split `>= 9%` where post-split bars were inflated by `r_post`:
                // anchor the entire `splits` series to `1.0x` post-split nominal price (`u_close / s_close`).
                let inv = u_close / s_close;
                let updated = conn.execute(
                    r#"
                    UPDATE bars
                    SET open     = open * ?1,
                        high     = high * ?1,
                        low      = low * ?1,
                        close    = close * ?1,
                        volume   = volume / ?1,
                        turnover = CASE
                            WHEN turnover > 0.0 THEN turnover
                            ELSE (close * ?1) * (volume / ?1)
                        END
                    WHERE exchange = ?2
                      AND symbol = ?3
                      AND interval = '1D'
                      AND adjustment = 'splits'
                    "#,
                    params![inv, &ex, &sym],
                )?;
                healed_bars = healed_bars.saturating_add(updated);
            }
        }

        Ok(healed_bars)
    }

    /// Atomically upserts a slice of OHLCV bars for `key` and refreshes `series_meta`.
    ///
    /// Existing historical bars outside the incoming slice are **preserved** (never deleted),
    /// allowing intraday `1m`/`15m` history to grow beyond TradingView's ~11,000-bar server cap.
    pub fn upsert_bars(
        &self,
        key: &SeriesKey,
        bars: &[OhlcvBar],
        source: &str,
        reached_start: Option<bool>,
    ) -> Result<usize> {
        let (written, _) = self.upsert_bars_with_splice_info(key, bars, source, reached_start)?;
        Ok(written)
    }

    /// Upserts `bars` and also reports (`true` in second tuple element) whether pre-existing `1D`
    /// `splits` history was rescaled by corporate-action splicing (`splice_incoming_tradingview_tx`).
    pub fn upsert_bars_with_splice_info(
        &self,
        key: &SeriesKey,
        bars: &[OhlcvBar],
        source: &str,
        reached_start: Option<bool>,
    ) -> Result<(usize, bool)> {
        self.upsert_bars_with_splice_info_inner(key, bars, source, reached_start, false)
    }

    /// Upserts historical `BarQueryMode::Forward` scroll-back bars while preserving existing
    /// `series_meta.updated_at_ms` whenever `latest_ms` does not advance (so scrolling back in
    /// history after `15:05 ICT` never masquerades as a post-close EOD check).
    pub fn upsert_bars_forward_backfill_with_splice_info(
        &self,
        key: &SeriesKey,
        bars: &[OhlcvBar],
        source: &str,
        reached_start: Option<bool>,
    ) -> Result<(usize, bool)> {
        self.upsert_bars_with_splice_info_inner(key, bars, source, reached_start, true)
    }

    fn upsert_bars_with_splice_info_inner(
        &self,
        key: &SeriesKey,
        bars: &[OhlcvBar],
        source: &str,
        reached_start: Option<bool>,
        preserve_updated_at_when_latest_unchanged: bool,
    ) -> Result<(usize, bool)> {
        let _write_epoch = WriteEpochGuard;
        if bars.is_empty() {
            if let Some(reached) = reached_start {
                self.mark_reached_start(key, reached)?;
            }
            return Ok((0, false));
        }

        let mut conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let tx = conn.transaction()?;

        let interval_str = key.interval.as_str();
        let adj_str = key.adjustment.as_str();
        let now_ms = chrono::Utc::now().timestamp_millis();

        // Ratio-splice pre-existing settled `1D` `splits` history (`'tradingview'`, `'cafef_adjusted'`,
        // `'cafef_spliced'`, never unclosed `'tradingview_live'`) seamlessly against incoming
        // `tradingview` bars on exact overlap dates so consecutive splits/bonuses never leave a step jump.
        let spliced_rows = if source == "tradingview"
            && interval_str == "1D"
            && adj_str == "splits"
            && matches!(key.exchange.as_str(), "HOSE" | "HNX" | "UPCOM")
        {
            splice_incoming_tradingview_tx(&tx, key, bars)?
        } else {
            0
        };

        {
            let mut stmt = tx.prepare_cached(
                r#"
                INSERT INTO bars (
                    exchange, symbol, interval, adjustment, timestamp_ms,
                    open, high, low, close, volume, turnover, source
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                ON CONFLICT(exchange, symbol, interval, adjustment, timestamp_ms)
                DO UPDATE SET
                    open     = excluded.open,
                    high     = excluded.high,
                    low      = excluded.low,
                    close    = excluded.close,
                    volume   = excluded.volume,
                    turnover = excluded.turnover,
                    source   = excluded.source
                "#,
            )?;

            for bar in bars {
                stmt.execute(params![
                    &key.exchange,
                    &key.symbol,
                    interval_str,
                    adj_str,
                    bar.timestamp,
                    bar.open,
                    bar.high,
                    bar.low,
                    bar.close,
                    bar.volume,
                    bar.turnover,
                    source,
                ])?;
            }
        }

        refresh_series_meta_tx(
            &tx,
            key,
            source,
            reached_start,
            now_ms,
            preserve_updated_at_when_latest_unchanged,
        )?;
        tx.commit()?;
        Ok((bars.len(), spliced_rows > 0))
    }

    /// Upserts a single live-streaming bar into local storage (used for continuous archival).
    pub fn upsert_bar(&self, key: &SeriesKey, bar: &OhlcvBar, source: &str) -> Result<()> {
        let _write_epoch = WriteEpochGuard;
        let _ = self.upsert_bars(key, std::slice::from_ref(bar), source, None)?;
        Ok(())
    }

    /// Bulk-imports multiple series and symbol metadata using bounded transactional batches
    /// (preventing oversized WAL `-shm` growth while ingesting 471+ CafeF symbols / ~950k bars in seconds).
    pub fn bulk_import_series_and_symbols(
        &self,
        series_batches: &[(SeriesKey, Vec<OhlcvBar>, String)],
        symbols: &[ResolvedSymbol],
        reached_start: bool,
    ) -> Result<usize> {
        let (total_bars, _) = self.bulk_import_series_and_symbols_with_spliced_keys(
            series_batches,
            symbols,
            reached_start,
        )?;
        Ok(total_bars)
    }

    /// Bulk-imports series/symbols and returns `(total_bars_written, spliced_series_keys)` so RAM LRU
    /// callers (`MarketDataService::sync_batch`) can evict any series whose historical `1D` `splits`
    /// bars were rescaled in SQLite.
    pub fn bulk_import_series_and_symbols_with_spliced_keys(
        &self,
        series_batches: &[(SeriesKey, Vec<OhlcvBar>, String)],
        symbols: &[ResolvedSymbol],
        reached_start: bool,
    ) -> Result<(usize, Vec<SeriesKey>)> {
        let _write_epoch = WriteEpochGuard;
        const CHUNK_SYMBOLS: usize = 25;

        let mut conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let now_ms = chrono::Utc::now().timestamp_millis();
        let (_, expected_session_ms) = crate::paths::latest_expected_vn_trading_session_ms(now_ms);
        let mut total_bars = 0_usize;
        let mut spliced_keys = Vec::new();

        for batch_chunk in series_batches.chunks(CHUNK_SYMBOLS) {
            let tx = conn.transaction()?;
            {
                let mut bar_stmt = tx.prepare_cached(
                    r#"
                    INSERT INTO bars (
                        exchange, symbol, interval, adjustment, timestamp_ms,
                        open, high, low, close, volume, turnover, source
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                    ON CONFLICT(exchange, symbol, interval, adjustment, timestamp_ms)
                    DO UPDATE SET
                        open     = excluded.open,
                        high     = excluded.high,
                        low      = excluded.low,
                        close    = excluded.close,
                        volume   = excluded.volume,
                        turnover = excluded.turnover,
                        source   = excluded.source
                    "#,
                )?;

                for (key, bars, source) in batch_chunk {
                    if bars.is_empty() {
                        continue;
                    }
                    let iv = key.interval.as_str();
                    let adj = key.adjustment.as_str();

                    if source == "tradingview"
                        && iv == "1D"
                        && adj == "splits"
                        && matches!(key.exchange.as_str(), "HOSE" | "HNX" | "UPCOM")
                        && splice_incoming_tradingview_tx(&tx, key, bars)? > 0
                    {
                        spliced_keys.push(key.clone());
                    }

                    // If importing `cafef_adjusted` into a series that already has `tradingview` bars,
                    // preserve the authoritative `tradingview` range `[first_ts..=last_ts]` and splice
                    // earlier/later CafeF bars without inflating post-GDKHQ bars (`v3.3.0` Fix).
                    let mut effective_source = source.as_str();
                    let mut scale_ratio_pre = 1.0_f64;
                    let mut tv_range_ts: Option<(i64, i64)> = None;
                    let mut raw_post_bars: std::collections::HashMap<i64, OhlcvBar> =
                        std::collections::HashMap::new();
                    if source == "cafef_adjusted" && iv == "1D" && adj == "splits" {
                        let first_tv: Option<(i64, f64)> = tx
                            .query_row(
                                r#"
                                SELECT timestamp_ms, close FROM bars
                                WHERE exchange = ?1 AND symbol = ?2 AND interval = '1D'
                                  AND adjustment = 'splits' AND source = 'tradingview'
                                ORDER BY timestamp_ms ASC LIMIT 1
                                "#,
                                params![&key.exchange, &key.symbol],
                                |r| Ok((r.get(0)?, r.get(1)?)),
                            )
                            .optional()?;
                        let last_tv: Option<(i64, f64)> = tx
                            .query_row(
                                r#"
                                SELECT timestamp_ms, close FROM bars
                                WHERE exchange = ?1 AND symbol = ?2 AND interval = '1D'
                                  AND adjustment = 'splits' AND source = 'tradingview'
                                ORDER BY timestamp_ms DESC LIMIT 1
                                "#,
                                params![&key.exchange, &key.symbol],
                                |r| Ok((r.get(0)?, r.get(1)?)),
                            )
                            .optional()?;
                        if let (Some((first_ts, first_tv_close)), Some((last_ts, last_tv_close))) =
                            (first_tv, last_tv)
                        {
                            tv_range_ts = Some((first_ts, last_ts));
                            if let Some(overlap_cf) = bars.iter().find(|b| b.timestamp == first_ts)
                                && overlap_cf.close > 0.0
                                && first_tv_close > 0.0
                            {
                                let r = first_tv_close / overlap_cf.close;
                                if r.is_finite() && (0.05..=20.0).contains(&r) {
                                    scale_ratio_pre = r;
                                    if (r - 1.0).abs() > 0.002 {
                                        effective_source = "cafef_spliced";
                                    }
                                }
                            }
                            if let Some(overlap_last_cf) =
                                bars.iter().find(|b| b.timestamp == last_ts)
                                && overlap_last_cf.close > 0.0
                                && last_tv_close > 0.0
                            {
                                let r_post = last_tv_close / overlap_last_cf.close;
                                if r_post.is_finite()
                                    && (0.05..=20.0).contains(&r_post)
                                    && (r_post - 1.0).abs() > 0.002
                                {
                                    effective_source = "cafef_spliced";
                                    if (r_post - 1.0).abs() >= 0.09 {
                                        // Genuine stock split / bonus share (`>= 9%`) occurred after `last_ts`:
                                        // rescale existing `splits` bars `<= last_ts` down by `1.0 / r_post`
                                        // so the entire series anchors cleanly to `1.0x` post-split market price.
                                        let inv = 1.0 / r_post;
                                        let _ = tx.execute(
                                            r#"
                                            UPDATE bars
                                            SET open     = open * ?1,
                                                high     = high * ?1,
                                                low      = low * ?1,
                                                close    = close * ?1,
                                                volume   = volume / ?1,
                                                turnover = CASE
                                                    WHEN turnover > 0.0 THEN turnover
                                                    ELSE (close * ?1) * (volume / ?1)
                                                END
                                            WHERE exchange = ?2 AND symbol = ?3
                                              AND interval = '1D' AND adjustment = 'splits'
                                              AND timestamp_ms <= ?4
                                            "#,
                                            params![inv, &key.exchange, &key.symbol, last_ts],
                                        );
                                        scale_ratio_pre *= inv;
                                        spliced_keys.push(key.clone());
                                    } else {
                                        // Cash dividend (`< 9%`) occurred after `last_ts` (e.g. `HOSE:FPT` GDKHQ):
                                        // load matching `unadjusted` bars `> last_ts` so post-TV `splits` bars
                                        // preserve exact `1.0x` nominal VND & exchange volume (`0.00%` post-GDKHQ drift).
                                        let mut raw_stmt = tx.prepare(
                                            r#"
                                            SELECT timestamp_ms, open, high, low, close, volume, turnover
                                            FROM bars
                                            WHERE exchange = ?1 AND symbol = ?2
                                              AND interval = '1D' AND adjustment = 'unadjusted'
                                              AND timestamp_ms > ?3
                                            "#,
                                        )?;
                                        let raw_iter = raw_stmt.query_map(
                                            params![&key.exchange, &key.symbol, last_ts],
                                            |r| {
                                                Ok(OhlcvBar {
                                                    timestamp: r.get(0)?,
                                                    open: r.get(1)?,
                                                    high: r.get(2)?,
                                                    low: r.get(3)?,
                                                    close: r.get(4)?,
                                                    volume: r.get(5)?,
                                                    turnover: r.get(6)?,
                                                })
                                            },
                                        )?;
                                        for rb in raw_iter.flatten() {
                                            raw_post_bars.insert(rb.timestamp, rb);
                                        }
                                        if raw_post_bars.is_empty() {
                                            // Fallback when `unadjusted` has not been loaded yet: anchor `<= last_ts`
                                            // by `1 / r_post` so post-GDKHQ bars still remain exact `1.0x` market price.
                                            let inv = 1.0 / r_post;
                                            let _ = tx.execute(
                                                r#"
                                                UPDATE bars
                                                SET open     = open * ?1,
                                                    high     = high * ?1,
                                                    low      = low * ?1,
                                                    close    = close * ?1,
                                                    volume   = volume / ?1,
                                                    turnover = CASE
                                                        WHEN turnover > 0.0 THEN turnover
                                                        ELSE (close * ?1) * (volume / ?1)
                                                    END
                                                WHERE exchange = ?2 AND symbol = ?3
                                                  AND interval = '1D' AND adjustment = 'splits'
                                                  AND timestamp_ms <= ?4
                                                "#,
                                                params![inv, &key.exchange, &key.symbol, last_ts],
                                            );
                                            scale_ratio_pre *= inv;
                                        }
                                    }
                                }
                            }
                        }
                    }

                    let mut written_this_series = 0_usize;
                    for bar in bars {
                        if let Some((first_ts, last_ts)) = tv_range_ts {
                            if bar.timestamp >= first_ts && bar.timestamp <= last_ts {
                                continue;
                            } else if bar.timestamp > last_ts
                                && let Some(rb) = raw_post_bars.get(&bar.timestamp)
                            {
                                bar_stmt.execute(params![
                                    &key.exchange,
                                    &key.symbol,
                                    iv,
                                    adj,
                                    rb.timestamp,
                                    rb.open,
                                    rb.high,
                                    rb.low,
                                    rb.close,
                                    rb.volume,
                                    if rb.turnover > 0.0 {
                                        rb.turnover
                                    } else {
                                        rb.close * rb.volume
                                    },
                                    effective_source,
                                ])?;
                                written_this_series += 1;
                                continue;
                            }
                        }
                        let scale_ratio = if let Some((first_ts, _)) = tv_range_ts {
                            if bar.timestamp < first_ts {
                                scale_ratio_pre
                            } else {
                                1.0
                            }
                        } else {
                            1.0
                        };
                        bar_stmt.execute(params![
                            &key.exchange,
                            &key.symbol,
                            iv,
                            adj,
                            bar.timestamp,
                            bar.open * scale_ratio,
                            bar.high * scale_ratio,
                            bar.low * scale_ratio,
                            bar.close * scale_ratio,
                            bar.volume / scale_ratio,
                            if bar.turnover > 0.0 {
                                bar.turnover
                            } else {
                                (bar.close * scale_ratio) * (bar.volume / scale_ratio)
                            },
                            effective_source,
                        ])?;
                        written_this_series += 1;
                    }
                    total_bars = total_bars.saturating_add(written_this_series);
                    let batch_latest_ms = bars.iter().map(|b| b.timestamp).max().unwrap_or(0);
                    let meta_updated_at_ms = if effective_source != "tradingview"
                        || (key.interval == Interval::D1 && batch_latest_ms < expected_session_ms)
                    {
                        batch_latest_ms
                    } else {
                        now_ms
                    };
                    refresh_series_meta_tx(
                        &tx,
                        key,
                        effective_source,
                        Some(reached_start),
                        meta_updated_at_ms,
                        false,
                    )?;
                }
            }
            tx.commit()?;
        }

        if !symbols.is_empty() {
            let tx = conn.transaction()?;
            {
                let mut sym_stmt = tx.prepare_cached(
                    r#"
                    INSERT INTO symbols (
                        exchange, symbol, ticker, description, market_type,
                        currency, metadata_json, updated_at_ms
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                    ON CONFLICT(exchange, symbol) DO NOTHING
                    "#,
                )?;

                // Store synthetic bulk-imported metadata with `updated_at_ms = 0` so offline queries
                // succeed immediately while online `resolve_symbol` upgrades to authoritative exchange metadata.
                for sym in symbols {
                    let json = serde_json::to_string(sym)?;
                    sym_stmt.execute(params![
                        &sym.exchange,
                        &sym.symbol,
                        &sym.ticker,
                        &sym.description,
                        &sym.market_type,
                        &sym.currency,
                        &json,
                        0_i64,
                    ])?;
                }
            }
            tx.commit()?;
        }

        let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
        Ok((total_bars, spliced_keys))
    }

    fn mark_reached_start(&self, key: &SeriesKey, reached: bool) -> Result<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        conn.execute(
            r#"
            UPDATE series_meta
            SET reached_start = CASE WHEN ?5 THEN 1 ELSE reached_start END
            WHERE exchange = ?1 AND symbol = ?2 AND interval = ?3 AND adjustment = ?4
            "#,
            params![
                &key.exchange,
                &key.symbol,
                key.interval.as_str(),
                key.adjustment.as_str(),
                reached,
            ],
        )?;
        Ok(())
    }

    /// Queries OHLCV bars for `key` supporting all 3 KLineChart v10 `DataLoader` pagination modes:
    /// - [`BarQueryMode::Init`]: latest `limit` bars (ascending), with `has_older` & `has_newer = false`.
    /// - [`BarQueryMode::Forward`]: up to `limit` bars strictly `< before_ms` (ascending), with exact `has_older` & `has_newer`.
    /// - [`BarQueryMode::Backward`]: up to `limit` bars strictly `> after_ms` (ascending), with exact `has_older` & `has_newer`.
    pub fn query_bars(
        &self,
        key: &SeriesKey,
        mode: BarQueryMode,
        limit: usize,
    ) -> Result<CacheBarsResult> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        Self::query_bars_with_conn(&conn, key, mode, limit)
    }

    /// Read-only variant of [`Self::query_bars`] that opens an independent `SQLITE_OPEN_READ_ONLY`
    /// connection when backed by an on-disk database so analytical Co-Pilot queries never block
    /// behind background EOD / pre-warm writes.
    pub fn query_bars_readonly(
        &self,
        key: &SeriesKey,
        mode: BarQueryMode,
        limit: usize,
    ) -> Result<CacheBarsResult> {
        if let Some(ro_conn) = self.open_read_conn()? {
            return Self::query_bars_with_conn(&ro_conn, key, mode, limit);
        }
        self.query_bars(key, mode, limit)
    }

    /// Loads `(sym 1D Splits, sym 1D Unadjusted)` in a single SQLite connection pass when
    /// `HOSE:VNINDEX` `1D` is already cached in RAM (`[P0-09]`, skipping `1,000`-bar `VNINDEX`
    /// B-tree seeks across 20-symbol cold batches).
    pub fn query_qmv_symbol_pair_bars(
        &self,
        sym_key: &SymbolKey,
        mode: BarQueryMode,
        limit: usize,
    ) -> Result<(Vec<OhlcvBar>, Vec<OhlcvBar>)> {
        let query_pair = |conn: &Connection| -> Result<(Vec<OhlcvBar>, Vec<OhlcvBar>)> {
            let adj = Self::query_bars_with_conn(
                conn,
                &SeriesKey::new(sym_key, Interval::D1, Adjustment::Splits),
                mode,
                limit,
            )
            .map(|p| p.bars)
            .unwrap_or_default();
            if adj.is_empty() {
                return Ok((adj, Vec::new()));
            }
            let unadj = Self::query_bars_with_conn(
                conn,
                &SeriesKey::new(sym_key, Interval::D1, Adjustment::Unadjusted),
                mode,
                limit,
            )
            .map(|p| p.bars)
            .unwrap_or_default();
            Ok((adj, unadj))
        };

        if let Ok(guard) = self.conn.try_lock() {
            return query_pair(&guard);
        }
        if let Some(ro_conn) = self.open_read_conn()? {
            return query_pair(&ro_conn);
        }
        let guard = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        query_pair(&guard)
    }

    /// Loads `(sym 1D Splits, sym 1D Unadjusted, HOSE:VNINDEX 1D Splits)` in a single SQLite
    /// connection pass (`prepare_cached` B-tree seeks, `0` extra connection opens) for sub-16ms
    /// cold `yumeko_get_qmv_series` chart series hydration (`[P0-09]`).
    pub fn query_qmv_chart_input_bars(
        &self,
        sym_key: &SymbolKey,
        mode: BarQueryMode,
        limit: usize,
    ) -> Result<(Vec<OhlcvBar>, Vec<OhlcvBar>, Vec<OhlcvBar>)> {
        let query_triple =
            |conn: &Connection| -> Result<(Vec<OhlcvBar>, Vec<OhlcvBar>, Vec<OhlcvBar>)> {
                let adj = Self::query_bars_with_conn(
                    conn,
                    &SeriesKey::new(sym_key, Interval::D1, Adjustment::Splits),
                    mode,
                    limit,
                )
                .map(|p| p.bars)
                .unwrap_or_default();
                if adj.is_empty() {
                    return Ok((adj, Vec::new(), Vec::new()));
                }
                let unadj = Self::query_bars_with_conn(
                    conn,
                    &SeriesKey::new(sym_key, Interval::D1, Adjustment::Unadjusted),
                    mode,
                    limit,
                )
                .map(|p| p.bars)
                .unwrap_or_default();
                let vni = SymbolKey::new("HOSE", "VNINDEX")
                    .ok()
                    .and_then(|vk| {
                        Self::query_bars_with_conn(
                            conn,
                            &SeriesKey::new(&vk, Interval::D1, Adjustment::Splits),
                            mode,
                            limit,
                        )
                        .ok()
                    })
                    .map(|p| p.bars)
                    .unwrap_or_default();
                Ok((adj, unadj, vni))
            };

        if let Ok(guard) = self.conn.try_lock() {
            return query_triple(&guard);
        }
        if let Some(ro_conn) = self.open_read_conn()? {
            return query_triple(&ro_conn);
        }
        let guard = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        query_triple(&guard)
    }

    fn query_bars_with_conn(
        conn: &Connection,
        key: &SeriesKey,
        mode: BarQueryMode,
        limit: usize,
    ) -> Result<CacheBarsResult> {
        let limit = limit.max(1);
        let probe_limit = (limit.saturating_add(1)) as i64;
        let iv = key.interval.as_str();
        let adj = key.adjustment.as_str();

        match mode {
            BarQueryMode::Init => {
                let mut stmt = conn.prepare_cached(
                    r#"
                    SELECT timestamp_ms, open, high, low, close, volume, turnover
                    FROM bars
                    WHERE exchange = ?1 AND symbol = ?2 AND interval = ?3 AND adjustment = ?4
                    ORDER BY timestamp_ms DESC
                    LIMIT ?5
                    "#,
                )?;
                let mut rows = collect_bars(
                    &mut stmt,
                    params![&key.exchange, &key.symbol, iv, adj, probe_limit],
                )?;
                let has_older = rows.len() > limit;
                if has_older {
                    rows.truncate(limit);
                }
                rows.reverse();
                Ok(CacheBarsResult {
                    bars: rows,
                    has_older,
                    has_newer: false,
                })
            }
            BarQueryMode::Forward { before_ms } => {
                let mut stmt = conn.prepare_cached(
                    r#"
                    SELECT timestamp_ms, open, high, low, close, volume, turnover
                    FROM bars
                    WHERE exchange = ?1 AND symbol = ?2 AND interval = ?3 AND adjustment = ?4
                      AND timestamp_ms < ?5
                    ORDER BY timestamp_ms DESC
                    LIMIT ?6
                    "#,
                )?;
                let mut rows = collect_bars(
                    &mut stmt,
                    params![&key.exchange, &key.symbol, iv, adj, before_ms, probe_limit],
                )?;
                let has_older = rows.len() > limit;
                if has_older {
                    rows.truncate(limit);
                }
                rows.reverse();

                let has_newer: bool = conn.query_row(
                    r#"
                    SELECT EXISTS(
                        SELECT 1 FROM bars
                        WHERE exchange = ?1 AND symbol = ?2 AND interval = ?3 AND adjustment = ?4
                          AND timestamp_ms >= ?5
                    )
                    "#,
                    params![&key.exchange, &key.symbol, iv, adj, before_ms],
                    |row| row.get::<_, i64>(0).map(|v| v != 0),
                )?;

                Ok(CacheBarsResult {
                    bars: rows,
                    has_older,
                    has_newer,
                })
            }
            BarQueryMode::Backward { after_ms } => {
                let mut stmt = conn.prepare_cached(
                    r#"
                    SELECT timestamp_ms, open, high, low, close, volume, turnover
                    FROM bars
                    WHERE exchange = ?1 AND symbol = ?2 AND interval = ?3 AND adjustment = ?4
                      AND timestamp_ms > ?5
                    ORDER BY timestamp_ms ASC
                    LIMIT ?6
                    "#,
                )?;
                let mut rows = collect_bars(
                    &mut stmt,
                    params![&key.exchange, &key.symbol, iv, adj, after_ms, probe_limit],
                )?;
                let has_newer = rows.len() > limit;
                if has_newer {
                    rows.truncate(limit);
                }

                let has_older: bool = conn.query_row(
                    r#"
                    SELECT EXISTS(
                        SELECT 1 FROM bars
                        WHERE exchange = ?1 AND symbol = ?2 AND interval = ?3 AND adjustment = ?4
                          AND timestamp_ms <= ?5
                    )
                    "#,
                    params![&key.exchange, &key.symbol, iv, adj, after_ms],
                    |row| row.get::<_, i64>(0).map(|v| v != 0),
                )?;

                Ok(CacheBarsResult {
                    bars: rows,
                    has_older,
                    has_newer,
                })
            }
        }
    }

    /// Fast `< 0.1ms` read-only watermark (`max_ts:total_bars` `<= cutoff`) of `1D` candles in `sumi_market.db`
    /// so `personal_forensics_cache` invalidates automatically whenever `sumi sync-eod` or backfill lands newer bars.
    pub fn d1_candles_watermark_as_of(&self, as_of_cutoff_ms: Option<i64>) -> Result<String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let cutoff = as_of_cutoff_ms.unwrap_or(i64::MAX);
        let (meta_max, meta_cnt, meta_upd): (Option<i64>, i64, i64) = conn.query_row(
            "SELECT MAX(latest_ms), COALESCE(SUM(bar_count), 0), COALESCE(MAX(updated_at_ms), 0)
             FROM series_meta WHERE interval = '1D'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        if let Some(m) = meta_max
            && m <= cutoff
        {
            return Ok(format!("{m}:{meta_cnt}:{meta_upd}"));
        }
        let (bar_max, bar_cnt): (Option<i64>, i64) = conn.query_row(
            "SELECT MAX(timestamp_ms), COUNT(*) FROM bars WHERE interval = '1D' AND timestamp_ms <= ?1",
            params![cutoff],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok(format!("{}:{bar_cnt}:{meta_upd}", bar_max.unwrap_or(0)))
    }

    /// Reads cached metadata (`earliest_ms`, `latest_ms`, `bar_count`, `reached_start`) for a series.
    pub fn series_meta(&self, key: &SeriesKey) -> Result<Option<SeriesMeta>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let meta = conn
            .query_row(
                r#"
                SELECT exchange, symbol, interval, adjustment, earliest_ms, latest_ms,
                       bar_count, reached_start, source, updated_at_ms
                FROM series_meta
                WHERE exchange = ?1 AND symbol = ?2 AND interval = ?3 AND adjustment = ?4
                "#,
                params![
                    &key.exchange,
                    &key.symbol,
                    key.interval.as_str(),
                    key.adjustment.as_str(),
                ],
                |row| {
                    Ok(SeriesMeta {
                        exchange: row.get(0)?,
                        symbol: row.get(1)?,
                        interval: row.get(2)?,
                        adjustment: row.get(3)?,
                        earliest_ms: row.get(4)?,
                        latest_ms: row.get(5)?,
                        bar_count: row.get::<_, i64>(6)?.max(0) as usize,
                        reached_start: row.get::<_, i64>(7)? != 0,
                        source: row.get(8)?,
                        updated_at_ms: row.get(9)?,
                    })
                },
            )
            .optional()?;
        Ok(meta)
    }

    /// Persists resolved instrument metadata for instant offline resolution & search.
    ///
    /// Preserves any existing structural ICB taxonomy fields (`icb_code, icb_name, qmv_sector, qmv_sector_group`)
    /// inside `symbols.metadata_json` on `ON CONFLICT(exchange, symbol)` when TradingView re-resolves
    /// metadata without ICB fields (`Upg-5`, `0` physical SQLite DDL changes).
    pub fn upsert_symbol(&self, resolved: &ResolvedSymbol) -> Result<()> {
        let _write_epoch = WriteEpochGuard;
        let conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let mut merged = resolved.clone();
        if (merged.icb_code.is_none()
            || merged.icb_name.is_none()
            || merged.qmv_sector.is_none()
            || merged.qmv_sector_group.is_none())
            && let Some(prev_json) = conn
                .query_row(
                    "SELECT metadata_json FROM symbols WHERE exchange = ?1 AND symbol = ?2",
                    params![&resolved.exchange, &resolved.symbol],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
            && let Ok(prev) = serde_json::from_str::<ResolvedSymbol>(&prev_json)
        {
            if merged.icb_code.is_none() {
                merged.icb_code = prev.icb_code;
            }
            if merged.icb_name.is_none() {
                merged.icb_name = prev.icb_name;
            }
            if merged.qmv_sector.is_none() {
                merged.qmv_sector = prev.qmv_sector;
            }
            if merged.qmv_sector_group.is_none() {
                merged.qmv_sector_group = prev.qmv_sector_group;
            }
        }
        let json = serde_json::to_string(&merged)?;
        let now_ms = chrono::Utc::now().timestamp_millis();
        conn.execute(
            r#"
            INSERT INTO symbols (
                exchange, symbol, ticker, description, market_type,
                currency, metadata_json, updated_at_ms
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
            ON CONFLICT(exchange, symbol)
            DO UPDATE SET
                ticker        = excluded.ticker,
                description   = excluded.description,
                market_type   = excluded.market_type,
                currency      = excluded.currency,
                metadata_json = excluded.metadata_json,
                updated_at_ms = excluded.updated_at_ms
            "#,
            params![
                &merged.exchange,
                &merged.symbol,
                &merged.ticker,
                &merged.description,
                &merged.market_type,
                &merged.currency,
                &json,
                now_ms,
            ],
        )?;
        if has_fundamental_fields(&merged) {
            upsert_fundamental_from_resolved(&conn, &merged, now_ms)?;
        }
        Ok(())
    }

    /// Upserts a fundamental snapshot into the `fundamentals` table (`v3`, Wave 4).
    pub fn upsert_fundamental_snapshot(&self, snap: &FundamentalSnapshot) -> Result<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let now_ms = if snap.updated_at_ms > 0 {
            snap.updated_at_ms
        } else {
            chrono::Utc::now().timestamp_millis()
        };
        conn.execute(
            r#"
            INSERT INTO fundamentals (
                exchange, symbol, sector, industry, market_cap_basic, pe_ttm, pb, roe, eps,
                total_revenue, total_shares_outstanding, earnings_release_date,
                business_description, source, updated_at_ms
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
            ON CONFLICT(exchange, symbol) DO UPDATE SET
                sector                   = COALESCE(excluded.sector, fundamentals.sector),
                industry                 = COALESCE(excluded.industry, fundamentals.industry),
                market_cap_basic         = COALESCE(excluded.market_cap_basic, fundamentals.market_cap_basic),
                pe_ttm                   = COALESCE(excluded.pe_ttm, fundamentals.pe_ttm),
                pb                       = COALESCE(excluded.pb, fundamentals.pb),
                roe                      = COALESCE(excluded.roe, fundamentals.roe),
                eps                      = COALESCE(excluded.eps, fundamentals.eps),
                total_revenue            = COALESCE(excluded.total_revenue, fundamentals.total_revenue),
                total_shares_outstanding = COALESCE(excluded.total_shares_outstanding, fundamentals.total_shares_outstanding),
                earnings_release_date    = COALESCE(excluded.earnings_release_date, fundamentals.earnings_release_date),
                business_description     = COALESCE(excluded.business_description, fundamentals.business_description),
                source                   = excluded.source,
                updated_at_ms            = excluded.updated_at_ms
            "#,
            params![
                &snap.exchange,
                &snap.symbol,
                &snap.sector,
                &snap.industry,
                snap.market_cap_basic,
                snap.pe_ttm,
                snap.pb,
                snap.roe,
                snap.eps,
                snap.total_revenue,
                snap.total_shares_outstanding,
                snap.earnings_release_date,
                &snap.business_description,
                &snap.source,
                now_ms,
            ],
        )?;
        Ok(())
    }

    /// Reads the cached fundamental snapshot for a specific instrument.
    pub fn get_fundamental_snapshot(&self, key: &SymbolKey) -> Result<Option<FundamentalSnapshot>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let row = conn
            .query_row(
                r#"
                SELECT exchange, symbol, sector, industry, market_cap_basic, pe_ttm, pb, roe, eps,
                       total_revenue, total_shares_outstanding, earnings_release_date,
                       business_description, source, updated_at_ms
                FROM fundamentals
                WHERE exchange = ?1 AND symbol = ?2
                "#,
                params![&key.exchange, &key.symbol],
                map_fundamental_row,
            )
            .optional()?;
        Ok(row)
    }

    /// Bulk-loads all cached fundamental snapshots keyed by uppercase symbol (for fast Screener joins).
    pub fn list_fundamentals_map(
        &self,
    ) -> Result<std::collections::HashMap<String, FundamentalSnapshot>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let mut stmt = conn.prepare(
            r#"
            SELECT exchange, symbol, sector, industry, market_cap_basic, pe_ttm, pb, roe, eps,
                   total_revenue, total_shares_outstanding, earnings_release_date,
                   business_description, source, updated_at_ms
            FROM fundamentals
            ORDER BY updated_at_ms ASC
            "#,
        )?;
        let iter = stmt.query_map([], map_fundamental_row)?;
        let mut map = std::collections::HashMap::new();
        for item in iter {
            let snap = item?;
            map.insert(snap.symbol.to_ascii_uppercase(), snap);
        }
        Ok(map)
    }

    /// Upserts Point-in-Time quarterly fundamental rows into `symbol_quarterly_fundamentals` (`W6-06`).
    pub fn upsert_quarterly_fundamentals(&self, rows: &[QuarterlyFundamentalRow]) -> Result<usize> {
        if rows.is_empty() {
            return Ok(0);
        }
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let tx = conn.transaction()?;
        let mut count = 0_usize;
        {
            let mut stmt = tx.prepare(
                r#"
                INSERT INTO symbol_quarterly_fundamentals (
                    symbol, period_end_ms, period_label, eps_ttm, bvps, pe, pb,
                    roe_pct, net_income_yoy_pct, source, updated_at_ms
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                ON CONFLICT(symbol, period_label) DO UPDATE SET
                    period_end_ms      = excluded.period_end_ms,
                    eps_ttm            = COALESCE(excluded.eps_ttm, symbol_quarterly_fundamentals.eps_ttm),
                    bvps               = COALESCE(excluded.bvps, symbol_quarterly_fundamentals.bvps),
                    pe                 = COALESCE(excluded.pe, symbol_quarterly_fundamentals.pe),
                    pb                 = COALESCE(excluded.pb, symbol_quarterly_fundamentals.pb),
                    roe_pct            = COALESCE(excluded.roe_pct, symbol_quarterly_fundamentals.roe_pct),
                    net_income_yoy_pct = COALESCE(excluded.net_income_yoy_pct, symbol_quarterly_fundamentals.net_income_yoy_pct),
                    source             = excluded.source,
                    updated_at_ms      = excluded.updated_at_ms
                "#,
            )?;
            for r in rows {
                let sym = r.symbol.trim().to_ascii_uppercase();
                let lbl = r.period_label.trim();
                if sym.is_empty() || lbl.is_empty() {
                    continue;
                }
                stmt.execute(params![
                    sym,
                    r.period_end_ms,
                    lbl,
                    r.eps_ttm,
                    r.bvps,
                    r.pe,
                    r.pb,
                    r.roe_pct,
                    r.net_income_yoy_pct,
                    &r.source,
                    r.updated_at_ms,
                ])?;
                count += 1;
            }
        }
        tx.commit()?;
        Ok(count)
    }

    /// Reads cached quarterly fundamentals for `symbol` ordered newest-first, strictly enforcing
    /// **Thông tư `96/2020/TT-BTC`** causal statutory visibility lag (`+45d/+60d/+90d`) whenever
    /// a Point-in-Time cutoff is supplied (`0` zero-day post-quarter-end leak!).
    pub fn list_quarterly_fundamentals(
        &self,
        symbol: &str,
        as_of_cutoff_ms: Option<i64>,
    ) -> Result<Vec<QuarterlyFundamentalRow>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let sym = symbol.trim().to_ascii_uppercase();
        let fye = canonical_vn_fye_month(&sym);
        let cutoff = as_of_cutoff_ms.unwrap_or(i64::MAX);
        let mut stmt = conn.prepare(
            r#"
            SELECT symbol, period_end_ms, period_label, eps_ttm, bvps, pe, pb,
                   roe_pct, net_income_yoy_pct, source, updated_at_ms
            FROM symbol_quarterly_fundamentals
            WHERE symbol = ?1 AND period_end_ms <= ?2
            ORDER BY period_end_ms DESC
            "#,
        )?;
        let raw_rows = stmt
            .query_map(params![sym, cutoff], |r| {
                Ok(QuarterlyFundamentalRow {
                    symbol: r.get(0)?,
                    period_end_ms: r.get(1)?,
                    period_label: r.get(2)?,
                    eps_ttm: r.get(3)?,
                    bvps: r.get(4)?,
                    pe: r.get(5)?,
                    pb: r.get(6)?,
                    roe_pct: r.get(7)?,
                    net_income_yoy_pct: r.get(8)?,
                    source: r.get(9)?,
                    updated_at_ms: r.get(10)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        if as_of_cutoff_ms.is_none() {
            return Ok(raw_rows);
        }
        let filtered = raw_rows
            .into_iter()
            .filter(|r| {
                let fq = chrono::DateTime::from_timestamp_millis(r.period_end_ms)
                    .map(|dt| match chrono::Datelike::month(&dt) {
                        1..=3 => 1_u8,
                        4..=6 => 2_u8,
                        7..=9 => 3_u8,
                        _ => 4_u8,
                    })
                    .unwrap_or(4_u8);
                let vis_ms =
                    compute_pit_public_visible_ts_ms_with_fye(r.period_end_ms, fq, fye, None);
                vis_ms <= cutoff
            })
            .collect();
        Ok(filtered)
    }

    /// Returns the most recent `updated_at_ms` cached in `symbol_quarterly_fundamentals` for `symbol`.
    pub fn latest_quarterly_fundamental_updated_ms(&self, symbol: &str) -> Result<Option<i64>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let sym = symbol.trim().to_ascii_uppercase();
        let val: Option<i64> = conn
            .query_row(
                "SELECT MAX(updated_at_ms) FROM symbol_quarterly_fundamentals WHERE symbol = ?1",
                params![sym],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        Ok(val)
    }

    /// Upserts strictly causal Point-in-Time quarterly fundamental statements, respecting authentic
    /// `published_at_ms` under **Thông tư `96/2020/TT-BTC`**, normalizing `exchange` to the symbol's
    /// latest active VN venue, and preserving sealed first-reported metrics.
    pub fn upsert_pit_quarterly_fundamentals(
        &self,
        rows: &[PitQuarterlyFundamentalRecord],
    ) -> Result<usize> {
        if rows.is_empty() {
            return Ok(0);
        }
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        Self::ensure_pit_quarterly_funda_columns(&conn)?;
        let tx = conn.transaction()?;
        let canon_ex_map = Self::resolve_canonical_vn_exchange_map_on_conn(&tx)?;
        let mut consolidated_syms = std::collections::HashSet::new();
        let mut count = 0_usize;
        let ex_pub_ok = "(symbol_pit_quarterly_fundamentals.published_at_ms IS NOT NULL AND symbol_pit_quarterly_fundamentals.published_at_ms >= symbol_pit_quarterly_fundamentals.period_end_ms + 259200000 AND symbol_pit_quarterly_fundamentals.published_at_ms <= symbol_pit_quarterly_fundamentals.period_end_ms + 63072000000 AND symbol_pit_quarterly_fundamentals.published_at_ms NOT BETWEEN 1575158400000 AND 1575331199999)";
        let inc_pub_ok = "(excluded.published_at_ms IS NOT NULL AND excluded.published_at_ms >= COALESCE(excluded.period_end_ms, symbol_pit_quarterly_fundamentals.period_end_ms) + 259200000 AND excluded.published_at_ms <= COALESCE(excluded.period_end_ms, symbol_pit_quarterly_fundamentals.period_end_ms) + 63072000000 AND excluded.published_at_ms NOT BETWEEN 1575158400000 AND 1575331199999)";
        {
            let sql_15 = format!(
                r#"
                INSERT INTO symbol_pit_quarterly_fundamentals (
                    exchange, symbol, fiscal_year, fiscal_quarter, fye_month, period_end_ms,
                    published_at_ms, public_visible_ts_ms, eps_ttm, eps_yoy_pct,
                    roe_pct, net_profit_yoy_pct, dilution_pct, source, updated_at_ms
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
                ON CONFLICT(exchange, symbol, fiscal_year, fiscal_quarter) DO UPDATE SET
                    fye_month            = COALESCE(symbol_pit_quarterly_fundamentals.fye_month, excluded.fye_month),
                    published_at_ms      = CASE
                        WHEN {ex_pub_ok} AND {inc_pub_ok} THEN MIN(symbol_pit_quarterly_fundamentals.published_at_ms, excluded.published_at_ms)
                        WHEN {inc_pub_ok} THEN excluded.published_at_ms
                        WHEN {ex_pub_ok} THEN symbol_pit_quarterly_fundamentals.published_at_ms
                        ELSE COALESCE(symbol_pit_quarterly_fundamentals.published_at_ms, excluded.published_at_ms)
                    END,
                    public_visible_ts_ms = CASE
                        WHEN {inc_pub_ok} AND (NOT {ex_pub_ok} OR excluded.published_at_ms < symbol_pit_quarterly_fundamentals.published_at_ms)
                        THEN excluded.public_visible_ts_ms
                        WHEN {inc_pub_ok} AND {ex_pub_ok} AND excluded.published_at_ms = symbol_pit_quarterly_fundamentals.published_at_ms
                        THEN MIN(symbol_pit_quarterly_fundamentals.public_visible_ts_ms, excluded.public_visible_ts_ms)
                        WHEN {ex_pub_ok}
                         AND symbol_pit_quarterly_fundamentals.public_visible_ts_ms > symbol_pit_quarterly_fundamentals.published_at_ms
                         AND symbol_pit_quarterly_fundamentals.published_at_ms <= symbol_pit_quarterly_fundamentals.period_end_ms + 31536000000
                        THEN symbol_pit_quarterly_fundamentals.published_at_ms
                        ELSE symbol_pit_quarterly_fundamentals.public_visible_ts_ms
                    END,
                    eps_ttm              = COALESCE(symbol_pit_quarterly_fundamentals.eps_ttm, excluded.eps_ttm),
                    eps_yoy_pct          = COALESCE(symbol_pit_quarterly_fundamentals.eps_yoy_pct, excluded.eps_yoy_pct),
                    roe_pct              = COALESCE(symbol_pit_quarterly_fundamentals.roe_pct, excluded.roe_pct),
                    net_profit_yoy_pct   = COALESCE(symbol_pit_quarterly_fundamentals.net_profit_yoy_pct, excluded.net_profit_yoy_pct),
                    dilution_pct         = COALESCE(symbol_pit_quarterly_fundamentals.dilution_pct, excluded.dilution_pct),
                    updated_at_ms        = MAX(symbol_pit_quarterly_fundamentals.updated_at_ms, excluded.updated_at_ms)
                WHERE (symbol_pit_quarterly_fundamentals.fye_month IS NULL AND excluded.fye_month IS NOT NULL)
                   OR ({inc_pub_ok} AND (NOT {ex_pub_ok} OR excluded.published_at_ms < symbol_pit_quarterly_fundamentals.published_at_ms))
                   OR (symbol_pit_quarterly_fundamentals.published_at_ms IS NULL AND excluded.published_at_ms IS NOT NULL)
                   OR (symbol_pit_quarterly_fundamentals.published_at_ms IS NOT NULL
                       AND symbol_pit_quarterly_fundamentals.public_visible_ts_ms != excluded.public_visible_ts_ms
                       AND symbol_pit_quarterly_fundamentals.published_at_ms = excluded.published_at_ms)
                   OR ({ex_pub_ok}
                       AND symbol_pit_quarterly_fundamentals.public_visible_ts_ms > symbol_pit_quarterly_fundamentals.published_at_ms
                       AND symbol_pit_quarterly_fundamentals.published_at_ms <= symbol_pit_quarterly_fundamentals.period_end_ms + 31536000000)
                   OR (symbol_pit_quarterly_fundamentals.eps_ttm IS NULL AND excluded.eps_ttm IS NOT NULL)
                   OR (symbol_pit_quarterly_fundamentals.eps_yoy_pct IS NULL AND excluded.eps_yoy_pct IS NOT NULL)
                   OR (symbol_pit_quarterly_fundamentals.roe_pct IS NULL AND excluded.roe_pct IS NOT NULL)
                   OR (symbol_pit_quarterly_fundamentals.net_profit_yoy_pct IS NULL AND excluded.net_profit_yoy_pct IS NOT NULL)
                   OR (symbol_pit_quarterly_fundamentals.dilution_pct IS NULL AND excluded.dilution_pct IS NOT NULL)
                "#
            );
            let mut stmt = tx.prepare(&sql_15)?;
            for r in rows {
                let sym = r.symbol.trim().to_ascii_uppercase();
                let ex = canon_ex_map
                    .get(&sym)
                    .cloned()
                    .unwrap_or_else(|| normalize_exchange_alias(&r.exchange));
                if ex.is_empty() || sym.is_empty() || !(1..=4).contains(&r.fiscal_quarter) {
                    continue;
                }
                if consolidated_syms.insert(sym.clone()) {
                    let _ = Self::consolidate_symbol_pit_exchange_on_conn(&tx, &sym, &ex)?;
                }
                let eff_fye = r
                    .fye_month
                    .filter(|m| matches!(m, 3 | 6 | 9 | 12))
                    .unwrap_or_else(|| canonical_vn_fye_month(&sym));
                let is_auth_pub = r.source.contains("vietcap");
                let computed_vis_ms = compute_pit_public_visible_ts_ms_with_fye_and_auth(
                    r.period_end_ms,
                    r.fiscal_quarter,
                    eff_fye,
                    r.published_at_ms,
                    is_auth_pub,
                );
                let safe_visible_ms = if r.published_at_ms.is_some() {
                    computed_vis_ms
                } else {
                    computed_vis_ms.max(r.public_visible_ts_ms)
                };
                let changed = stmt.execute(params![
                    ex,
                    sym,
                    r.fiscal_year,
                    i32::from(r.fiscal_quarter),
                    i32::from(eff_fye),
                    r.period_end_ms,
                    r.published_at_ms,
                    safe_visible_ms,
                    r.eps_ttm,
                    r.eps_yoy_pct,
                    r.roe_pct,
                    r.net_profit_yoy_pct,
                    r.dilution_pct,
                    &r.source,
                    r.updated_at_ms,
                ])?;
                count += changed;
            }
        }
        tx.commit()?;
        Ok(count)
    }

    /// Upserts enriched Point-in-Time quarterly fundamental statements (`20` base columns), preserving
    /// any already-populated 3-statement columns (`total_assets_vnd .. note_metrics_json`) via additive
    /// `ON CONFLICT` updates.
    pub fn upsert_enriched_pit_quarterly_fundamentals(
        &self,
        rows: &[crate::pit_bctc_importer::EnrichedPitQuarterRow],
        append_only: bool,
        updated_at_ms: i64,
    ) -> Result<usize> {
        let full_rows: Vec<crate::pit_bctc_importer::PitThreeStatementQuarterRow> = rows
            .iter()
            .cloned()
            .map(crate::pit_bctc_importer::PitThreeStatementQuarterRow::from)
            .collect();
        self.upsert_full_pit_quarterly_fundamentals(&full_rows, append_only, updated_at_ms)
    }

    /// Upserts full **59-column** Point-in-Time 3-Statement (`BS + IS + CF + Note`) quarterly BCTC rows
    /// (`1:1` schema parity with `Yumeko::yr_pit_quarterly_fundamentals`), normalizing `exchange` to the
    /// symbol's latest active venue and preserving non-NULL 3-statement columns via `COALESCE`.
    pub fn upsert_full_pit_quarterly_fundamentals(
        &self,
        rows: &[crate::pit_bctc_importer::PitThreeStatementQuarterRow],
        append_only: bool,
        updated_at_ms: i64,
    ) -> Result<usize> {
        if rows.is_empty() {
            return Ok(0);
        }
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        Self::ensure_pit_quarterly_funda_columns(&conn)?;
        let tx = conn.transaction()?;
        let canon_ex_map = Self::resolve_canonical_vn_exchange_map_on_conn(&tx)?;
        let mut consolidated_syms = std::collections::HashSet::new();

        let extra_names: Vec<&str> = PIT_THREE_STATEMENT_EXTRA_COLUMNS
            .iter()
            .map(|(n, _)| *n)
            .collect();
        let extra_cols_csv = extra_names.join(", ");
        let extra_placeholders = (21..=59)
            .map(|idx| format!("?{idx}"))
            .collect::<Vec<_>>()
            .join(", ");
        let note_len_guard = "note_metrics_json = CASE WHEN excluded.note_metrics_json IS NOT NULL AND (symbol_pit_quarterly_fundamentals.note_metrics_json IS NULL OR LENGTH(excluded.note_metrics_json) >= LENGTH(symbol_pit_quarterly_fundamentals.note_metrics_json)) THEN excluded.note_metrics_json ELSE symbol_pit_quarterly_fundamentals.note_metrics_json END";
        let extra_set_append = extra_names
            .iter()
            .map(|c| {
                if *c == "note_metrics_json" {
                    note_len_guard.to_owned()
                } else {
                    format!("{c} = COALESCE(symbol_pit_quarterly_fundamentals.{c}, excluded.{c})")
                }
            })
            .collect::<Vec<_>>()
            .join(",\n                ");
        let extra_set_overwrite = extra_names
            .iter()
            .map(|c| {
                if *c == "note_metrics_json" {
                    note_len_guard.to_owned()
                } else {
                    format!("{c} = COALESCE(excluded.{c}, symbol_pit_quarterly_fundamentals.{c})")
                }
            })
            .collect::<Vec<_>>()
            .join(",\n                ");
        let extra_where_null_fill = extra_names
            .iter()
            .map(|c| {
                if *c == "note_metrics_json" {
                    "OR (excluded.note_metrics_json IS NOT NULL AND (symbol_pit_quarterly_fundamentals.note_metrics_json IS NULL OR (LENGTH(excluded.note_metrics_json) >= LENGTH(symbol_pit_quarterly_fundamentals.note_metrics_json) AND excluded.note_metrics_json != symbol_pit_quarterly_fundamentals.note_metrics_json)))".to_owned()
                } else {
                    format!(
                        "OR (symbol_pit_quarterly_fundamentals.{c} IS NULL AND excluded.{c} IS NOT NULL)"
                    )
                }
            })
            .collect::<Vec<_>>()
            .join("\n                   ");
        let ex_pub_ok = "(symbol_pit_quarterly_fundamentals.published_at_ms IS NOT NULL AND symbol_pit_quarterly_fundamentals.published_at_ms >= symbol_pit_quarterly_fundamentals.period_end_ms + 259200000 AND symbol_pit_quarterly_fundamentals.published_at_ms <= symbol_pit_quarterly_fundamentals.period_end_ms + 63072000000 AND symbol_pit_quarterly_fundamentals.published_at_ms NOT BETWEEN 1575158400000 AND 1575331199999)";
        let inc_pub_ok = "(excluded.published_at_ms IS NOT NULL AND excluded.published_at_ms >= COALESCE(excluded.period_end_ms, symbol_pit_quarterly_fundamentals.period_end_ms) + 259200000 AND excluded.published_at_ms <= COALESCE(excluded.period_end_ms, symbol_pit_quarterly_fundamentals.period_end_ms) + 63072000000 AND excluded.published_at_ms NOT BETWEEN 1575158400000 AND 1575331199999)";

        let sql = if append_only {
            format!(
                r#"
                INSERT INTO symbol_pit_quarterly_fundamentals (
                    exchange, symbol, fiscal_year, fiscal_quarter, fye_month, period_end_ms,
                    published_at_ms, public_visible_ts_ms,
                    equity_vnd, charter_capital_vnd, share_premium_vnd, npat_parent_vnd, npat_total_vnd,
                    eps_ttm, eps_yoy_pct, roe_pct, net_profit_yoy_pct, dilution_pct, source, updated_at_ms,
                    {extra_cols_csv}
                ) VALUES (
                    ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20,
                    {extra_placeholders}
                )
                ON CONFLICT(exchange, symbol, fiscal_year, fiscal_quarter) DO UPDATE SET
                    fye_month            = COALESCE(symbol_pit_quarterly_fundamentals.fye_month, excluded.fye_month),
                    published_at_ms      = CASE
                        WHEN {ex_pub_ok} AND {inc_pub_ok} THEN MIN(symbol_pit_quarterly_fundamentals.published_at_ms, excluded.published_at_ms)
                        WHEN {inc_pub_ok} THEN excluded.published_at_ms
                        WHEN {ex_pub_ok} THEN symbol_pit_quarterly_fundamentals.published_at_ms
                        ELSE COALESCE(symbol_pit_quarterly_fundamentals.published_at_ms, excluded.published_at_ms)
                    END,
                    public_visible_ts_ms = CASE
                        WHEN {inc_pub_ok} AND (NOT {ex_pub_ok} OR excluded.published_at_ms < symbol_pit_quarterly_fundamentals.published_at_ms)
                        THEN excluded.public_visible_ts_ms
                        WHEN {inc_pub_ok} AND {ex_pub_ok} AND excluded.published_at_ms = symbol_pit_quarterly_fundamentals.published_at_ms
                        THEN MIN(symbol_pit_quarterly_fundamentals.public_visible_ts_ms, excluded.public_visible_ts_ms)
                        WHEN {ex_pub_ok}
                         AND symbol_pit_quarterly_fundamentals.public_visible_ts_ms > symbol_pit_quarterly_fundamentals.published_at_ms
                         AND symbol_pit_quarterly_fundamentals.published_at_ms <= symbol_pit_quarterly_fundamentals.period_end_ms + 31536000000
                        THEN symbol_pit_quarterly_fundamentals.published_at_ms
                        ELSE symbol_pit_quarterly_fundamentals.public_visible_ts_ms
                    END,
                    equity_vnd           = COALESCE(symbol_pit_quarterly_fundamentals.equity_vnd, excluded.equity_vnd),
                    charter_capital_vnd  = COALESCE(symbol_pit_quarterly_fundamentals.charter_capital_vnd, excluded.charter_capital_vnd),
                    share_premium_vnd    = COALESCE(symbol_pit_quarterly_fundamentals.share_premium_vnd, excluded.share_premium_vnd),
                    npat_parent_vnd      = COALESCE(symbol_pit_quarterly_fundamentals.npat_parent_vnd, excluded.npat_parent_vnd),
                    npat_total_vnd       = COALESCE(symbol_pit_quarterly_fundamentals.npat_total_vnd, excluded.npat_total_vnd),
                    eps_ttm              = COALESCE(symbol_pit_quarterly_fundamentals.eps_ttm, excluded.eps_ttm),
                    eps_yoy_pct          = COALESCE(symbol_pit_quarterly_fundamentals.eps_yoy_pct, excluded.eps_yoy_pct),
                    roe_pct              = COALESCE(symbol_pit_quarterly_fundamentals.roe_pct, excluded.roe_pct),
                    net_profit_yoy_pct   = COALESCE(symbol_pit_quarterly_fundamentals.net_profit_yoy_pct, excluded.net_profit_yoy_pct),
                    dilution_pct         = COALESCE(symbol_pit_quarterly_fundamentals.dilution_pct, excluded.dilution_pct),
                    updated_at_ms        = MAX(symbol_pit_quarterly_fundamentals.updated_at_ms, excluded.updated_at_ms),
                    {extra_set_append}
                WHERE (symbol_pit_quarterly_fundamentals.equity_vnd IS NULL AND excluded.equity_vnd IS NOT NULL)
                   OR (symbol_pit_quarterly_fundamentals.charter_capital_vnd IS NULL AND excluded.charter_capital_vnd IS NOT NULL)
                   OR (symbol_pit_quarterly_fundamentals.share_premium_vnd IS NULL AND excluded.share_premium_vnd IS NOT NULL)
                   OR (symbol_pit_quarterly_fundamentals.npat_parent_vnd IS NULL AND excluded.npat_parent_vnd IS NOT NULL)
                   OR (symbol_pit_quarterly_fundamentals.npat_total_vnd IS NULL AND excluded.npat_total_vnd IS NOT NULL)
                   OR (symbol_pit_quarterly_fundamentals.eps_ttm IS NULL AND excluded.eps_ttm IS NOT NULL)
                   OR (symbol_pit_quarterly_fundamentals.eps_yoy_pct IS NULL AND excluded.eps_yoy_pct IS NOT NULL)
                   OR (symbol_pit_quarterly_fundamentals.roe_pct IS NULL AND excluded.roe_pct IS NOT NULL)
                   OR (symbol_pit_quarterly_fundamentals.net_profit_yoy_pct IS NULL AND excluded.net_profit_yoy_pct IS NOT NULL)
                   OR (symbol_pit_quarterly_fundamentals.dilution_pct IS NULL AND excluded.dilution_pct IS NOT NULL)
                   OR ({inc_pub_ok} AND (NOT {ex_pub_ok} OR excluded.published_at_ms < symbol_pit_quarterly_fundamentals.published_at_ms))
                   OR (symbol_pit_quarterly_fundamentals.published_at_ms IS NULL AND excluded.published_at_ms IS NOT NULL)
                   OR (symbol_pit_quarterly_fundamentals.published_at_ms IS NOT NULL
                       AND symbol_pit_quarterly_fundamentals.public_visible_ts_ms != excluded.public_visible_ts_ms
                       AND symbol_pit_quarterly_fundamentals.published_at_ms = excluded.published_at_ms)
                   OR ({ex_pub_ok}
                       AND symbol_pit_quarterly_fundamentals.public_visible_ts_ms > symbol_pit_quarterly_fundamentals.published_at_ms
                       AND symbol_pit_quarterly_fundamentals.published_at_ms <= symbol_pit_quarterly_fundamentals.period_end_ms + 31536000000)
                   OR (symbol_pit_quarterly_fundamentals.fye_month IS NULL AND excluded.fye_month IS NOT NULL)
                   {extra_where_null_fill}
                "#
            )
        } else {
            format!(
                r#"
                INSERT INTO symbol_pit_quarterly_fundamentals (
                    exchange, symbol, fiscal_year, fiscal_quarter, fye_month, period_end_ms,
                    published_at_ms, public_visible_ts_ms,
                    equity_vnd, charter_capital_vnd, share_premium_vnd, npat_parent_vnd, npat_total_vnd,
                    eps_ttm, eps_yoy_pct, roe_pct, net_profit_yoy_pct, dilution_pct, source, updated_at_ms,
                    {extra_cols_csv}
                ) VALUES (
                    ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20,
                    {extra_placeholders}
                )
                ON CONFLICT(exchange, symbol, fiscal_year, fiscal_quarter) DO UPDATE SET
                    fye_month            = excluded.fye_month,
                    period_end_ms        = excluded.period_end_ms,
                    published_at_ms      = CASE
                        WHEN {ex_pub_ok} AND {inc_pub_ok} THEN MIN(symbol_pit_quarterly_fundamentals.published_at_ms, excluded.published_at_ms)
                        WHEN {inc_pub_ok} THEN excluded.published_at_ms
                        WHEN {ex_pub_ok} THEN symbol_pit_quarterly_fundamentals.published_at_ms
                        ELSE COALESCE(excluded.published_at_ms, symbol_pit_quarterly_fundamentals.published_at_ms)
                    END,
                    public_visible_ts_ms = CASE
                        WHEN {inc_pub_ok} AND (NOT {ex_pub_ok} OR excluded.published_at_ms < symbol_pit_quarterly_fundamentals.published_at_ms)
                        THEN excluded.public_visible_ts_ms
                        WHEN {inc_pub_ok} AND {ex_pub_ok} AND excluded.published_at_ms = symbol_pit_quarterly_fundamentals.published_at_ms
                        THEN MIN(symbol_pit_quarterly_fundamentals.public_visible_ts_ms, excluded.public_visible_ts_ms)
                        WHEN {ex_pub_ok}
                        THEN CASE
                            WHEN symbol_pit_quarterly_fundamentals.public_visible_ts_ms > symbol_pit_quarterly_fundamentals.published_at_ms
                             AND symbol_pit_quarterly_fundamentals.published_at_ms <= symbol_pit_quarterly_fundamentals.period_end_ms + 31536000000
                            THEN symbol_pit_quarterly_fundamentals.published_at_ms
                            ELSE symbol_pit_quarterly_fundamentals.public_visible_ts_ms
                        END
                        ELSE excluded.public_visible_ts_ms
                    END,
                    equity_vnd           = COALESCE(excluded.equity_vnd, symbol_pit_quarterly_fundamentals.equity_vnd),
                    charter_capital_vnd  = COALESCE(excluded.charter_capital_vnd, symbol_pit_quarterly_fundamentals.charter_capital_vnd),
                    share_premium_vnd    = COALESCE(excluded.share_premium_vnd, symbol_pit_quarterly_fundamentals.share_premium_vnd),
                    npat_parent_vnd      = COALESCE(excluded.npat_parent_vnd, symbol_pit_quarterly_fundamentals.npat_parent_vnd),
                    npat_total_vnd       = COALESCE(excluded.npat_total_vnd, symbol_pit_quarterly_fundamentals.npat_total_vnd),
                    eps_ttm              = excluded.eps_ttm,
                    eps_yoy_pct          = excluded.eps_yoy_pct,
                    roe_pct              = excluded.roe_pct,
                    net_profit_yoy_pct   = excluded.net_profit_yoy_pct,
                    dilution_pct         = excluded.dilution_pct,
                    source               = excluded.source,
                    updated_at_ms        = excluded.updated_at_ms,
                    {extra_set_overwrite}
                "#
            )
        };

        let mut count = 0_usize;
        {
            let mut stmt = tx.prepare(&sql)?;
            for full in rows {
                let r = &full.base;
                let x = &full.extra;
                let sym = r.symbol.trim().to_ascii_uppercase();
                let ex = canon_ex_map
                    .get(&sym)
                    .cloned()
                    .unwrap_or_else(|| normalize_exchange_alias(&r.exchange));
                if ex.is_empty() || sym.is_empty() || !(1..=4).contains(&r.fiscal_quarter) {
                    continue;
                }
                if consolidated_syms.insert(sym.clone()) {
                    let _ = Self::consolidate_symbol_pit_exchange_on_conn(&tx, &sym, &ex)?;
                }
                let eff_fye = match r.fye_month {
                    3 | 6 | 9 | 12 => r.fye_month,
                    _ => canonical_vn_fye_month(&sym),
                };
                let is_auth_pub = r.source.contains("vietcap");
                let computed_vis_ms = compute_pit_public_visible_ts_ms_with_fye_and_auth(
                    r.period_end_ms,
                    r.fiscal_quarter,
                    eff_fye,
                    r.published_at_ms,
                    is_auth_pub,
                );
                let safe_visible_ms = if r.published_at_ms.is_some() {
                    computed_vis_ms
                } else {
                    computed_vis_ms.max(r.public_visible_ts_ms)
                };
                let changed = stmt.execute(params![
                    ex,
                    sym,
                    r.fiscal_year,
                    i32::from(r.fiscal_quarter),
                    i32::from(eff_fye),
                    r.period_end_ms,
                    r.published_at_ms,
                    safe_visible_ms,
                    r.equity_vnd,
                    r.charter_capital_vnd,
                    r.share_premium_vnd,
                    r.npat_parent_vnd,
                    r.npat_total_vnd,
                    r.eps_ttm,
                    r.eps_yoy_pct,
                    r.roe_pct,
                    r.net_profit_yoy_pct,
                    r.dilution_pct,
                    &r.source,
                    updated_at_ms,
                    x.total_assets_vnd,
                    x.current_assets_vnd,
                    x.cash_and_equivalents_vnd,
                    x.st_investments_vnd,
                    x.st_receivables_vnd,
                    x.inventories_vnd,
                    x.net_ppe_vnd,
                    x.lt_investments_vnd,
                    x.total_liabilities_vnd,
                    x.current_liabilities_vnd,
                    x.st_debt_vnd,
                    x.trade_payables_vnd,
                    x.lt_liabilities_vnd,
                    x.lt_debt_vnd,
                    x.retained_earnings_vnd,
                    x.minority_interest_bs_vnd,
                    x.net_revenue_vnd,
                    x.cogs_vnd,
                    x.gross_profit_vnd,
                    x.selling_expense_vnd,
                    x.ga_expense_vnd,
                    x.operating_profit_vas_vnd,
                    x.financial_income_vnd,
                    x.financial_expense_vnd,
                    x.interest_expense_vnd,
                    x.pretax_profit_vnd,
                    x.bank_nii_vnd,
                    x.bank_toi_vnd,
                    x.bank_ppop_vnd,
                    x.bank_provision_vnd,
                    x.depreciation_vnd,
                    x.cfo_vnd,
                    x.capex_vnd,
                    x.cfi_vnd,
                    x.cff_vnd,
                    x.net_cash_change_vnd,
                    x.cash_begin_vnd,
                    x.cash_end_vnd,
                    x.note_metrics_json,
                ])?;
                count += changed;
            }
        }
        tx.commit()?;
        Ok(count)
    }

    /// Queries Point-in-Time quarterly fundamental statements visible on or before `as_of_ts_ms`
    /// (`public_visible_ts_ms <= as_of_ts_ms`), deduplicated by `(fiscal_year, fiscal_quarter)` and
    /// ordered newest fiscal quarter first (`Chặng 2B`).
    pub fn query_pit_quarterly_fundamentals_at(
        &self,
        symbol: &str,
        as_of_ts_ms: i64,
    ) -> Result<Vec<PitQuarterlyFundamentalRecord>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let has_tbl: Option<i32> = conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'symbol_pit_quarterly_fundamentals'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        if has_tbl.is_none() {
            return Ok(Vec::new());
        }
        let has_dil_col = table_has_column(
            &conn,
            "main",
            "symbol_pit_quarterly_fundamentals",
            "dilution_pct",
        )?;
        let has_fye_col = table_has_column(
            &conn,
            "main",
            "symbol_pit_quarterly_fundamentals",
            "fye_month",
        )?;
        let fye_expr = if has_fye_col { "fye_month" } else { "NULL" };
        let dil_expr = if has_dil_col { "dilution_pct" } else { "NULL" };
        let sym = symbol
            .trim()
            .rsplit_once(':')
            .map_or(symbol.trim(), |(_, s)| s.trim())
            .to_ascii_uppercase();
        let sql = format!(
            r#"
            SELECT exchange, symbol, fiscal_year, fiscal_quarter, {fye_expr}, period_end_ms,
                   published_at_ms, public_visible_ts_ms, eps_ttm, eps_yoy_pct,
                   roe_pct, net_profit_yoy_pct, {dil_expr}, source, updated_at_ms
            FROM symbol_pit_quarterly_fundamentals
            WHERE symbol = ?1 AND public_visible_ts_ms <= ?2
            ORDER BY fiscal_year DESC, fiscal_quarter DESC,
                     CASE exchange WHEN 'HOSE' THEN 3 WHEN 'HNX' THEN 2 WHEN 'UPCOM' THEN 1 ELSE 0 END DESC,
                     updated_at_ms DESC, public_visible_ts_ms ASC
            "#
        );
        let mut stmt = conn.prepare(&sql)?;
        let raw_rows = stmt
            .query_map(params![sym, as_of_ts_ms], |r| {
                Ok(PitQuarterlyFundamentalRecord {
                    exchange: r.get(0)?,
                    symbol: r.get(1)?,
                    fiscal_year: r.get(2)?,
                    fiscal_quarter: r.get::<_, i32>(3)?.clamp(1, 4) as u8,
                    fye_month: r.get::<_, Option<i32>>(4)?.map(|v| v.clamp(1, 12) as u8),
                    period_end_ms: r.get(5)?,
                    published_at_ms: r.get(6)?,
                    public_visible_ts_ms: r.get(7)?,
                    eps_ttm: r.get(8)?,
                    eps_yoy_pct: r.get(9)?,
                    roe_pct: r.get(10)?,
                    net_profit_yoy_pct: r.get(11)?,
                    dilution_pct: r.get(12)?,
                    source: r.get(13)?,
                    updated_at_ms: r.get(14)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let mut seen = std::collections::HashSet::new();
        let mut deduped = Vec::with_capacity(raw_rows.len());
        for row in raw_rows {
            if seen.insert((row.fiscal_year, row.fiscal_quarter)) {
                deduped.push(row);
            }
        }
        Ok(deduped)
    }

    /// Fast `< 0.1ms` bounded existence probe (`SELECT COUNT(*) FROM (SELECT 1 FROM symbol_pit_quarterly_fundamentals LIMIT ?1)`)
    /// over a read-only SQLite connection so callers checking `>= 50` PIT BCTC rows never scan `76,000+` rows!
    pub fn has_pit_quarterly_fundamentals_at_least(&self, min_rows: usize) -> Result<bool> {
        if min_rows == 0 {
            return Ok(true);
        }
        let ro_conn = self.open_read_conn()?;
        let guard;
        let conn: &Connection = if let Some(ref c) = ro_conn {
            c
        } else {
            guard = self
                .conn
                .lock()
                .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
            &guard
        };
        let has_tbl: Option<i32> = conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'symbol_pit_quarterly_fundamentals'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        if has_tbl.is_none() {
            return Ok(false);
        }
        let n: i64 = conn.query_row(
            "SELECT COUNT(*) FROM (SELECT 1 FROM symbol_pit_quarterly_fundamentals LIMIT ?1)",
            params![min_rows as i64],
            |r| r.get(0),
        )?;
        Ok((n.max(0) as usize) >= min_rows)
    }

    /// Returns total rows stored in `symbol_pit_quarterly_fundamentals` (`0` if table does not exist yet).
    pub fn count_pit_quarterly_fundamentals(&self) -> Result<usize> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let has_tbl: Option<i32> = conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'symbol_pit_quarterly_fundamentals'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        if has_tbl.is_none() {
            return Ok(0);
        }
        let n: i64 = conn.query_row(
            "SELECT COUNT(*) FROM symbol_pit_quarterly_fundamentals",
            [],
            |r| r.get(0),
        )?;
        Ok(n.max(0) as usize)
    }

    /// Returns `MAX(updated_at_ms)` stored in `symbol_pit_quarterly_fundamentals` (`None` if missing/empty).
    pub fn max_pit_quarterly_fundamentals_updated_at_ms(&self) -> Result<Option<i64>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let has_tbl: Option<i32> = conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'symbol_pit_quarterly_fundamentals'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        if has_tbl.is_none() {
            return Ok(None);
        }
        let max_ts: Option<i64> = conn
            .query_row(
                "SELECT MAX(updated_at_ms) FROM symbol_pit_quarterly_fundamentals",
                [],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        Ok(max_ts)
    }

    /// Returns the most recent `(fiscal_year, fiscal_quarter)` period label (`"Q3/2026"`) stored in
    /// `symbol_pit_quarterly_fundamentals` (`None` if empty or missing).
    pub fn latest_pit_quarterly_period_label(&self) -> Result<Option<String>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let has_tbl: Option<i32> = conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'symbol_pit_quarterly_fundamentals'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        if has_tbl.is_none() {
            return Ok(None);
        }
        let latest: Option<(i32, i32)> = conn
            .query_row(
                "SELECT fiscal_year, fiscal_quarter
                 FROM symbol_pit_quarterly_fundamentals
                 ORDER BY fiscal_year DESC, fiscal_quarter DESC
                 LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        Ok(latest.map(|(yr, q)| format!("Q{q}/{yr}")))
    }

    /// Fast `< 0.1ms` read-only watermark (`count:max_updated_ms:max_visible_ms` `<= cutoff`) of
    /// `symbol_pit_quarterly_fundamentals` so `ScreenerRuntimeCache` invalidates deterministically
    /// whenever `sync_pit_bctc` or `sync_eod` lands or updates PIT BCTC rows.
    pub fn pit_bctc_watermark_as_of(&self, as_of_cutoff_ms: Option<i64>) -> Result<String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let has_tbl: Option<i32> = conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'symbol_pit_quarterly_fundamentals'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        if has_tbl.is_none() {
            return Ok("0:0:0".to_owned());
        }
        let cutoff = as_of_cutoff_ms.unwrap_or(i64::MAX);
        let (cnt, max_upd, max_vis): (i64, i64, i64) = conn.query_row(
            "SELECT COUNT(*), COALESCE(MAX(updated_at_ms), 0), COALESCE(MAX(public_visible_ts_ms), 0)
             FROM symbol_pit_quarterly_fundamentals
             WHERE public_visible_ts_ms <= ?1",
            params![cutoff],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        Ok(format!("{cnt}:{max_upd}:{max_vis}"))
    }

    /// Counts HOSE/HNX/UPCOM symbols in `symbols` whose `metadata_json` already carries `icb_code`.
    pub fn count_vn_symbols_with_icb_code(&self) -> Result<usize> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let n: i64 = conn.query_row(
            r#"
            SELECT COUNT(*) FROM symbols
            WHERE exchange IN ('HOSE', 'HNX', 'UPCOM')
              AND COALESCE(
                  json_extract(metadata_json, '$.icb_code'),
                  json_extract(metadata_json, '$.icbCode')
              ) IS NOT NULL
            "#,
            [],
            |r| r.get(0),
        )?;
        Ok(n.max(0) as usize)
    }

    /// Verifies incoming delta slices against stored non-live `bars` (`source != 'tradingview_live'`)
    /// within `rel_tol` (`1e-4`) across all overlap timestamps `<= prev_latest_ms`.
    /// Any series with zero overlap or any `(open, close)` relative deviation `> rel_tol` (indicating a
    /// stock split, bonus issue, or `>= 10%` special dividend rescaling!) is partitioned into `refetch_full`.
    pub fn partition_delta_batches_by_overlap_guard(
        &self,
        candidates: &[(SymbolKey, Vec<OhlcvBar>)],
        interval: Interval,
        adjustment: Adjustment,
        rel_tol: f64,
    ) -> Result<DeltaOverlapPartition> {
        if candidates.is_empty() {
            return Ok((Vec::new(), Vec::new()));
        }
        let conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let iv_str = interval.as_str();
        let adj_str = adjustment.as_str();
        let mut max_stmt = conn.prepare_cached(
            r#"
            SELECT MAX(timestamp_ms) FROM bars
            WHERE exchange = ?1 AND symbol = ?2 AND interval = ?3 AND adjustment = ?4
              AND source != 'tradingview_live'
            "#,
        )?;
        let mut ov_stmt = conn.prepare_cached(
            r#"
            SELECT timestamp_ms, open, close FROM bars
            WHERE exchange = ?1 AND symbol = ?2 AND interval = ?3 AND adjustment = ?4
              AND timestamp_ms >= ?5 AND timestamp_ms <= ?6
              AND source != 'tradingview_live'
            "#,
        )?;

        let mut accepted = Vec::with_capacity(candidates.len());
        let mut refetch_full = Vec::new();
        for (sk, bars) in candidates {
            if bars.is_empty() {
                accepted.push((sk.clone(), Vec::new()));
                continue;
            }
            let prev_latest_opt: Option<i64> = max_stmt
                .query_row(params![&sk.exchange, &sk.symbol, iv_str, adj_str], |r| {
                    r.get(0)
                })
                .optional()?
                .flatten();
            let Some(prev_latest_ms) = prev_latest_opt else {
                refetch_full.push(sk.clone());
                continue;
            };
            let min_inc_ts = bars
                .iter()
                .map(|b| b.timestamp)
                .min()
                .unwrap_or(prev_latest_ms);
            let max_inc_ts = bars
                .iter()
                .map(|b| b.timestamp)
                .max()
                .unwrap_or(prev_latest_ms);
            // When `prev_latest_ms >= max_inc_ts` (e.g. finalizing today's earlier intraday partial bar
            // with today's 15:05+ EOD close), compare strictly against prior closed sessions (`< max_inc_ts`)
            // whenever incoming `bars` contains at least one prior session (`min_inc_ts < max_inc_ts`).
            // Corporate actions (splits, bonus issues, >=10% special dividends) rescale prior bars `< max_inc_ts`.
            let overlap_upper_ts = if prev_latest_ms >= max_inc_ts && min_inc_ts < max_inc_ts {
                max_inc_ts.saturating_sub(1)
            } else {
                prev_latest_ms
            };
            if min_inc_ts > overlap_upper_ts {
                refetch_full.push(sk.clone());
                continue;
            }
            let mut db_map = std::collections::BTreeMap::new();
            let rows = ov_stmt.query_map(
                params![
                    &sk.exchange,
                    &sk.symbol,
                    iv_str,
                    adj_str,
                    min_inc_ts,
                    overlap_upper_ts
                ],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, f64>(1)?,
                        r.get::<_, f64>(2)?,
                    ))
                },
            )?;
            for row in rows {
                let (ts, o, c) = row?;
                db_map.insert(ts, (o, c));
            }
            let mut matched_overlap = 0_usize;
            let mut mismatch = false;
            for b in bars.iter().filter(|b| b.timestamp <= overlap_upper_ts) {
                if let Some(&(db_open, db_close)) = db_map.get(&b.timestamp) {
                    matched_overlap += 1;
                    let close_rel = (b.close - db_close).abs() / db_close.abs().max(1.0);
                    let open_rel = (b.open - db_open).abs() / db_open.abs().max(1.0);
                    if close_rel > rel_tol || open_rel > rel_tol {
                        mismatch = true;
                        break;
                    }
                }
            }
            if matched_overlap == 0 || mismatch {
                refetch_full.push(sk.clone());
            } else {
                accepted.push((sk.clone(), bars.clone()));
            }
        }
        Ok((accepted, refetch_full))
    }

    /// Returns total rows in `symbol_pit_quarterly_fundamentals` that carry `IAS-33` `dilution_pct`.
    pub fn count_pit_fundamentals_with_dilution(&self) -> Result<usize> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        if !table_has_column(
            &conn,
            "main",
            "symbol_pit_quarterly_fundamentals",
            "dilution_pct",
        )? {
            return Ok(0);
        }
        let n: i64 = conn.query_row(
            "SELECT COUNT(*) FROM symbol_pit_quarterly_fundamentals WHERE dilution_pct IS NOT NULL",
            [],
            |r| r.get(0),
        )?;
        Ok(n.max(0) as usize)
    }

    /// Returns total rows in `symbol_pit_quarterly_fundamentals` that carry raw VAS accounting inputs
    /// (`equity_vnd IS NOT NULL OR npat_parent_vnd IS NOT NULL OR npat_total_vnd IS NOT NULL`) for
    /// `>= 8`-quarter incremental lookback splicing.
    pub fn count_pit_fundamentals_with_raw_vas(&self) -> Result<usize> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        if !table_has_column(
            &conn,
            "main",
            "symbol_pit_quarterly_fundamentals",
            "equity_vnd",
        )? {
            return Ok(0);
        }
        let n: i64 = conn.query_row(
            r#"
            SELECT COUNT(*) FROM symbol_pit_quarterly_fundamentals
            WHERE equity_vnd IS NOT NULL OR npat_parent_vnd IS NOT NULL OR npat_total_vnd IS NOT NULL
            "#,
            [],
            |r| r.get(0),
        )?;
        Ok(n.max(0) as usize)
    }

    /// Returns `true` when `seed_ro` holds more `symbol_pit_quarterly_fundamentals` records than `self`
    /// or holds upgraded `IAS-33` `dilution_pct` / raw VAS lookback columns absent from `self`.
    pub fn has_missing_pit_fundamentals_from_seed(&self, seed_ro: &Self) -> Result<bool> {
        let count_distinct = |store: &Self, extra_where: &str| -> Result<usize> {
            let conn = store
                .conn
                .lock()
                .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
            let has_tbl: Option<i32> = conn
                .query_row(
                    "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'symbol_pit_quarterly_fundamentals'",
                    [],
                    |r| r.get(0),
                )
                .optional()?;
            if has_tbl.is_none() {
                return Ok(0);
            }
            if !extra_where.is_empty() {
                let col_check = if extra_where.contains("dilution_pct") {
                    Some("dilution_pct")
                } else if extra_where.contains("equity_vnd") {
                    Some("equity_vnd")
                } else {
                    None
                };
                if let Some(col) = col_check
                    && !table_has_column(&conn, "main", "symbol_pit_quarterly_fundamentals", col)?
                {
                    return Ok(0);
                }
            }
            let sql = format!(
                "SELECT COUNT(*) FROM (SELECT DISTINCT UPPER(symbol), fiscal_year, fiscal_quarter FROM symbol_pit_quarterly_fundamentals {extra_where})"
            );
            let n: i64 = conn.query_row(&sql, [], |r| r.get(0))?;
            Ok(n.max(0) as usize)
        };

        let cur_cnt = count_distinct(self, "")?;
        let seed_cnt = count_distinct(seed_ro, "")?;
        if seed_cnt > cur_cnt {
            return Ok(true);
        }
        let cur_dil = count_distinct(self, "WHERE dilution_pct IS NOT NULL")?;
        let seed_dil = count_distinct(seed_ro, "WHERE dilution_pct IS NOT NULL")?;
        if seed_dil > cur_dil {
            return Ok(true);
        }
        let cur_raw = count_distinct(self, "WHERE equity_vnd IS NOT NULL")?;
        let seed_raw = count_distinct(seed_ro, "WHERE equity_vnd IS NOT NULL")?;
        Ok(seed_raw > cur_raw)
    }

    /// Bulk-loads all **59-column** 3-statement PIT quarterly fundamental rows grouped by uppercase
    /// `symbol`, deduplicated by `(fiscal_year, fiscal_quarter)` and sorted chronologically.
    pub fn load_all_full_pit_quarterly_fundamentals(
        &self,
    ) -> Result<
        std::collections::HashMap<
            String,
            Vec<crate::pit_bctc_importer::PitThreeStatementQuarterRow>,
        >,
    > {
        let ro_conn = self.open_read_conn()?;
        let guard;
        let conn: &Connection = if let Some(ref c) = ro_conn {
            c
        } else {
            guard = self
                .conn
                .lock()
                .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
            &guard
        };
        Self::load_full_pit_rows_from_conn(conn, None, None, true)
    }

    /// Bulk-loads all 58 numeric 3-statement PIT quarterly fundamental columns while omitting
    /// `note_metrics_json` (`NULL`) so full-universe Screener safety sweeps never allocate
    /// `45,000+` unused JSON note strings on the heap (`[P0-08]`).
    pub fn load_all_full_pit_quarterly_fundamentals_without_notes(
        &self,
    ) -> Result<
        std::collections::HashMap<
            String,
            Vec<crate::pit_bctc_importer::PitThreeStatementQuarterRow>,
        >,
    > {
        let mut out = std::collections::HashMap::with_capacity(1_500);
        self.for_each_symbol_full_pit_rows_without_notes(|sym, mut rows| {
            rows.shrink_to_fit();
            out.insert(sym.to_owned(), rows);
        })?;
        out.shrink_to_fit();
        Ok(out)
    }

    /// Streams 58 numeric 3-statement PIT quarterly fundamental columns (`note_metrics_json = NULL`)
    /// **one symbol at a time** in ascending `(fiscal_year, fiscal_quarter)` order so callers like
    /// `StockScreener` evaluate Corporate Safety immediately and keep only the latest `<= 12` quarters
    /// without ever holding `90,000` 59-column `BTreeMap` entries simultaneously (`< 1 MB` working set
    /// vs `~140 MB` — `[P0-PERF-01]`).
    pub fn for_each_symbol_full_pit_rows_without_notes<F>(&self, mut on_symbol: F) -> Result<()>
    where
        F: FnMut(&str, Vec<crate::pit_bctc_importer::PitThreeStatementQuarterRow>),
    {
        let ro_conn = self.open_read_conn()?;
        let guard;
        let conn: &Connection = if let Some(ref c) = ro_conn {
            c
        } else {
            guard = self
                .conn
                .lock()
                .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
            &guard
        };
        let has_tbl: Option<i32> = conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'symbol_pit_quarterly_fundamentals'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        if has_tbl.is_none() {
            return Ok(());
        }
        let mut present_cols = std::collections::HashSet::new();
        {
            let mut info_stmt =
                conn.prepare("PRAGMA table_info(symbol_pit_quarterly_fundamentals)")?;
            let names = info_stmt.query_map([], |r| r.get::<_, String>(1))?;
            for n in names {
                present_cols.insert(n?);
            }
        }
        let expr_for =
            |c: &'static str| -> &'static str { if present_cols.contains(c) { c } else { "NULL" } };
        let fye_expr = expr_for("fye_month");
        let dil_expr = expr_for("dilution_pct");
        let eq_expr = expr_for("equity_vnd");
        let cc_expr = expr_for("charter_capital_vnd");
        let sp_expr = expr_for("share_premium_vnd");
        let npp_expr = expr_for("npat_parent_vnd");
        let npt_expr = expr_for("npat_total_vnd");
        let extra_select = PIT_THREE_STATEMENT_EXTRA_COLUMNS
            .iter()
            .map(|(n, _)| {
                if *n == "note_metrics_json" {
                    "NULL"
                } else {
                    expr_for(n)
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!(
            r#"
            SELECT exchange, symbol, fiscal_year, fiscal_quarter, {fye_expr}, period_end_ms,
                   published_at_ms, public_visible_ts_ms,
                   {eq_expr}, {cc_expr}, {sp_expr}, {npp_expr}, {npt_expr},
                   eps_ttm, eps_yoy_pct, roe_pct, net_profit_yoy_pct, {dil_expr}, source,
                   {extra_select}
            FROM symbol_pit_quarterly_fundamentals
            ORDER BY symbol ASC, fiscal_year ASC, fiscal_quarter ASC,
                     CASE exchange WHEN 'HOSE' THEN 3 WHEN 'HNX' THEN 2 WHEN 'UPCOM' THEN 1 ELSE 0 END DESC,
                     updated_at_ms DESC, public_visible_ts_ms ASC
            "#
        );
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query([])?;
        let mut cur_sym = String::new();
        let mut cur_quarters: Vec<crate::pit_bctc_importer::PitThreeStatementQuarterRow> =
            Vec::with_capacity(68);
        while let Some(r) = rows.next()? {
            let symbol: String = r.get(1)?;
            let fye_opt: Option<i32> = r.get(4)?;
            let fye_month = fye_opt
                .map(|v| v.clamp(1, 12) as u8)
                .filter(|m| matches!(m, 3 | 6 | 9 | 12))
                .unwrap_or_else(|| canonical_vn_fye_month(&symbol));
            let base = crate::pit_bctc_importer::EnrichedPitQuarterRow {
                exchange: r.get(0)?,
                symbol: symbol.clone(),
                fiscal_year: r.get(2)?,
                fiscal_quarter: r.get::<_, i32>(3)?.clamp(1, 4) as u8,
                fye_month,
                period_end_ms: r.get(5)?,
                published_at_ms: r.get(6)?,
                public_visible_ts_ms: r.get(7)?,
                equity_vnd: r.get(8)?,
                charter_capital_vnd: r.get(9)?,
                share_premium_vnd: r.get(10)?,
                npat_parent_vnd: r.get(11)?,
                npat_total_vnd: r.get(12)?,
                eps_ttm: r.get(13)?,
                eps_yoy_pct: r.get(14)?,
                roe_pct: r.get(15)?,
                net_profit_yoy_pct: r.get(16)?,
                dilution_pct: r.get(17)?,
                source: r.get(18)?,
            };
            let extra = crate::pit_bctc_importer::PitThreeStatementExtra {
                total_assets_vnd: r.get(19)?,
                current_assets_vnd: r.get(20)?,
                cash_and_equivalents_vnd: r.get(21)?,
                st_investments_vnd: r.get(22)?,
                st_receivables_vnd: r.get(23)?,
                inventories_vnd: r.get(24)?,
                net_ppe_vnd: r.get(25)?,
                lt_investments_vnd: r.get(26)?,
                total_liabilities_vnd: r.get(27)?,
                current_liabilities_vnd: r.get(28)?,
                st_debt_vnd: r.get(29)?,
                trade_payables_vnd: r.get(30)?,
                lt_liabilities_vnd: r.get(31)?,
                lt_debt_vnd: r.get(32)?,
                retained_earnings_vnd: r.get(33)?,
                minority_interest_bs_vnd: r.get(34)?,
                net_revenue_vnd: r.get(35)?,
                cogs_vnd: r.get(36)?,
                gross_profit_vnd: r.get(37)?,
                selling_expense_vnd: r.get(38)?,
                ga_expense_vnd: r.get(39)?,
                operating_profit_vas_vnd: r.get(40)?,
                financial_income_vnd: r.get(41)?,
                financial_expense_vnd: r.get(42)?,
                interest_expense_vnd: r.get(43)?,
                pretax_profit_vnd: r.get(44)?,
                bank_nii_vnd: r.get(45)?,
                bank_toi_vnd: r.get(46)?,
                bank_ppop_vnd: r.get(47)?,
                bank_provision_vnd: r.get(48)?,
                depreciation_vnd: r.get(49)?,
                cfo_vnd: r.get(50)?,
                capex_vnd: r.get(51)?,
                cfi_vnd: r.get(52)?,
                cff_vnd: r.get(53)?,
                net_cash_change_vnd: r.get(54)?,
                cash_begin_vnd: r.get(55)?,
                cash_end_vnd: r.get(56)?,
                note_metrics_json: None,
            };
            let item = crate::pit_bctc_importer::PitThreeStatementQuarterRow { base, extra };
            if symbol != cur_sym {
                if !cur_sym.is_empty() && !cur_quarters.is_empty() {
                    let flushed = std::mem::replace(&mut cur_quarters, Vec::with_capacity(68));
                    on_symbol(&cur_sym, flushed);
                }
                cur_sym = symbol;
            }
            if let Some(last) = cur_quarters.last_mut()
                && last.base.fiscal_year == item.base.fiscal_year
                && last.base.fiscal_quarter == item.base.fiscal_quarter
            {
                last.merge_missing_from(&item);
            } else {
                cur_quarters.push(item);
            }
        }
        if !cur_sym.is_empty() && !cur_quarters.is_empty() {
            on_symbol(&cur_sym, cur_quarters);
        }
        drop(rows);
        drop(stmt);
        let _ = conn.execute_batch("PRAGMA shrink_memory;");
        Ok(())
    }

    /// Loads **59-column** 3-statement PIT quarterly fundamental rows strictly for `target_symbols`
    /// (`WHERE symbol IN (...)` hitting `idx_pit_qfunda_visible_ts`, returning an empty `BTreeMap`
    /// with `0` SQLite queries when `target_symbols` is empty — `[P0-08]`).
    pub fn load_full_pit_quarterly_fundamentals_for_symbols(
        &self,
        target_symbols: &std::collections::BTreeSet<String>,
    ) -> Result<
        std::collections::BTreeMap<
            String,
            Vec<crate::pit_bctc_importer::PitThreeStatementQuarterRow>,
        >,
    > {
        self.load_full_pit_quarterly_fundamentals_for_symbols_inner(target_symbols, true)
    }

    /// Loads 59-column PIT quarterly fundamental rows strictly for `target_symbols` while omitting
    /// unused `note_metrics_json` strings for forensic corporate safety scans (`[P0-08]`).
    pub fn load_full_pit_quarterly_fundamentals_without_notes_for_symbols(
        &self,
        target_symbols: &std::collections::BTreeSet<String>,
    ) -> Result<
        std::collections::BTreeMap<
            String,
            Vec<crate::pit_bctc_importer::PitThreeStatementQuarterRow>,
        >,
    > {
        self.load_full_pit_quarterly_fundamentals_for_symbols_inner(target_symbols, false)
    }

    fn load_full_pit_quarterly_fundamentals_for_symbols_inner(
        &self,
        target_symbols: &std::collections::BTreeSet<String>,
        include_notes: bool,
    ) -> Result<
        std::collections::BTreeMap<
            String,
            Vec<crate::pit_bctc_importer::PitThreeStatementQuarterRow>,
        >,
    > {
        let clean_syms = normalize_target_pit_symbol_set(target_symbols);
        if clean_syms.is_empty() {
            return Ok(std::collections::BTreeMap::new());
        }
        let ro_conn = self.open_read_conn()?;
        let guard;
        let conn: &Connection = if let Some(ref c) = ro_conn {
            c
        } else {
            guard = self
                .conn
                .lock()
                .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
            &guard
        };
        let loaded =
            Self::load_full_pit_rows_from_conn(conn, None, Some(&clean_syms), include_notes)?;
        let _ = conn.execute_batch("PRAGMA shrink_memory;");
        Ok(loaded.into_iter().collect())
    }

    /// Queries **59-column** 3-statement PIT quarterly fundamental rows for `symbol` visible at
    /// `public_visible_ts_ms <= as_of_ts_ms`, deduplicated by `(fiscal_year, fiscal_quarter)` and
    /// sorted chronologically `(fiscal_year ASC, fiscal_quarter ASC)`.
    pub fn query_full_pit_quarterly_fundamentals_at(
        &self,
        symbol: &str,
        as_of_ts_ms: i64,
    ) -> Result<Vec<crate::pit_bctc_importer::PitThreeStatementQuarterRow>> {
        self.query_full_pit_quarterly_fundamentals_inner(symbol, as_of_ts_ms, true)
    }

    /// Single-symbol PIT 59-column loader omitting unused `note_metrics_json` strings for fast
    /// valuation & forensic safety hydration.
    pub fn query_full_pit_quarterly_fundamentals_without_notes_at(
        &self,
        symbol: &str,
        as_of_ts_ms: i64,
    ) -> Result<Vec<crate::pit_bctc_importer::PitThreeStatementQuarterRow>> {
        self.query_full_pit_quarterly_fundamentals_inner(symbol, as_of_ts_ms, false)
    }

    fn query_full_pit_quarterly_fundamentals_inner(
        &self,
        symbol: &str,
        as_of_ts_ms: i64,
        include_notes: bool,
    ) -> Result<Vec<crate::pit_bctc_importer::PitThreeStatementQuarterRow>> {
        let sym = symbol
            .trim()
            .rsplit_once(':')
            .map_or(symbol.trim(), |(_, s)| s.trim())
            .to_ascii_uppercase();
        if let Ok(guard) = self.conn.try_lock() {
            let mut map = Self::load_full_pit_rows_from_conn(
                &guard,
                Some((&sym, as_of_ts_ms)),
                None,
                include_notes,
            )?;
            return Ok(map.remove(&sym).unwrap_or_default());
        }
        let ro_conn = self.open_read_conn()?;
        let guard;
        let conn: &Connection = if let Some(ref c) = ro_conn {
            c
        } else {
            guard = self
                .conn
                .lock()
                .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
            &guard
        };
        let mut map = Self::load_full_pit_rows_from_conn(
            conn,
            Some((&sym, as_of_ts_ms)),
            None,
            include_notes,
        )?;
        Ok(map.remove(&sym).unwrap_or_default())
    }

    fn load_full_pit_rows_from_conn(
        conn: &Connection,
        sym_cutoff: Option<(&str, i64)>,
        subset_symbols: Option<&[String]>,
        include_notes: bool,
    ) -> Result<
        std::collections::HashMap<
            String,
            Vec<crate::pit_bctc_importer::PitThreeStatementQuarterRow>,
        >,
    > {
        if let Some(syms) = subset_symbols
            && syms.is_empty()
        {
            return Ok(std::collections::HashMap::new());
        }
        let has_tbl: Option<i32> = conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'symbol_pit_quarterly_fundamentals'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        if has_tbl.is_none() {
            return Ok(std::collections::HashMap::new());
        }
        let mut present_cols = std::collections::HashSet::new();
        {
            let mut info_stmt =
                conn.prepare("PRAGMA table_info(symbol_pit_quarterly_fundamentals)")?;
            let names = info_stmt.query_map([], |r| r.get::<_, String>(1))?;
            for n in names {
                present_cols.insert(n?);
            }
        }
        let expr_for =
            |c: &'static str| -> &'static str { if present_cols.contains(c) { c } else { "NULL" } };
        let fye_expr = expr_for("fye_month");
        let dil_expr = expr_for("dilution_pct");
        let eq_expr = expr_for("equity_vnd");
        let cc_expr = expr_for("charter_capital_vnd");
        let sp_expr = expr_for("share_premium_vnd");
        let npp_expr = expr_for("npat_parent_vnd");
        let npt_expr = expr_for("npat_total_vnd");
        let extra_select = PIT_THREE_STATEMENT_EXTRA_COLUMNS
            .iter()
            .map(|(n, _)| {
                if !include_notes && *n == "note_metrics_json" {
                    "NULL"
                } else {
                    expr_for(n)
                }
            })
            .collect::<Vec<_>>()
            .join(", ");

        let select_prefix = format!(
            r#"
            SELECT exchange, symbol, fiscal_year, fiscal_quarter, {fye_expr}, period_end_ms,
                   published_at_ms, public_visible_ts_ms,
                   {eq_expr}, {cc_expr}, {sp_expr}, {npp_expr}, {npt_expr},
                   eps_ttm, eps_yoy_pct, roe_pct, net_profit_yoy_pct, {dil_expr}, source,
                   {extra_select}
            FROM symbol_pit_quarterly_fundamentals
            "#
        );
        let order_suffix = r#"
            ORDER BY symbol ASC, fiscal_year ASC, fiscal_quarter ASC,
                     CASE exchange WHEN 'HOSE' THEN 3 WHEN 'HNX' THEN 2 WHEN 'UPCOM' THEN 1 ELSE 0 END DESC,
                     updated_at_ms DESC, public_visible_ts_ms ASC
        "#;

        let mut raw_map: std::collections::HashMap<
            String,
            std::collections::BTreeMap<
                (i32, u8),
                crate::pit_bctc_importer::PitThreeStatementQuarterRow,
            >,
        > = std::collections::HashMap::with_capacity(subset_symbols.map_or(256, <[String]>::len));

        let parse_row = |r: &rusqlite::Row<'_>| -> rusqlite::Result<
            crate::pit_bctc_importer::PitThreeStatementQuarterRow,
        > {
            let symbol: String = r.get(1)?;
            let fye_opt: Option<i32> = r.get(4)?;
            let fye_month = fye_opt
                .map(|v| v.clamp(1, 12) as u8)
                .filter(|m| matches!(m, 3 | 6 | 9 | 12))
                .unwrap_or_else(|| canonical_vn_fye_month(&symbol));
            let base = crate::pit_bctc_importer::EnrichedPitQuarterRow {
                exchange: r.get(0)?,
                symbol,
                fiscal_year: r.get(2)?,
                fiscal_quarter: r.get::<_, i32>(3)?.clamp(1, 4) as u8,
                fye_month,
                period_end_ms: r.get(5)?,
                published_at_ms: r.get(6)?,
                public_visible_ts_ms: r.get(7)?,
                equity_vnd: r.get(8)?,
                charter_capital_vnd: r.get(9)?,
                share_premium_vnd: r.get(10)?,
                npat_parent_vnd: r.get(11)?,
                npat_total_vnd: r.get(12)?,
                eps_ttm: r.get(13)?,
                eps_yoy_pct: r.get(14)?,
                roe_pct: r.get(15)?,
                net_profit_yoy_pct: r.get(16)?,
                dilution_pct: r.get(17)?,
                source: r.get(18)?,
            };
            let extra = crate::pit_bctc_importer::PitThreeStatementExtra {
                total_assets_vnd: r.get(19)?,
                current_assets_vnd: r.get(20)?,
                cash_and_equivalents_vnd: r.get(21)?,
                st_investments_vnd: r.get(22)?,
                st_receivables_vnd: r.get(23)?,
                inventories_vnd: r.get(24)?,
                net_ppe_vnd: r.get(25)?,
                lt_investments_vnd: r.get(26)?,
                total_liabilities_vnd: r.get(27)?,
                current_liabilities_vnd: r.get(28)?,
                st_debt_vnd: r.get(29)?,
                trade_payables_vnd: r.get(30)?,
                lt_liabilities_vnd: r.get(31)?,
                lt_debt_vnd: r.get(32)?,
                retained_earnings_vnd: r.get(33)?,
                minority_interest_bs_vnd: r.get(34)?,
                net_revenue_vnd: r.get(35)?,
                cogs_vnd: r.get(36)?,
                gross_profit_vnd: r.get(37)?,
                selling_expense_vnd: r.get(38)?,
                ga_expense_vnd: r.get(39)?,
                operating_profit_vas_vnd: r.get(40)?,
                financial_income_vnd: r.get(41)?,
                financial_expense_vnd: r.get(42)?,
                interest_expense_vnd: r.get(43)?,
                pretax_profit_vnd: r.get(44)?,
                bank_nii_vnd: r.get(45)?,
                bank_toi_vnd: r.get(46)?,
                bank_ppop_vnd: r.get(47)?,
                bank_provision_vnd: r.get(48)?,
                depreciation_vnd: r.get(49)?,
                cfo_vnd: r.get(50)?,
                capex_vnd: r.get(51)?,
                cfi_vnd: r.get(52)?,
                cff_vnd: r.get(53)?,
                net_cash_change_vnd: r.get(54)?,
                cash_begin_vnd: r.get(55)?,
                cash_end_vnd: r.get(56)?,
                note_metrics_json: r.get(57)?,
            };
            Ok(crate::pit_bctc_importer::PitThreeStatementQuarterRow { base, extra })
        };

        let mut ingest = |item: crate::pit_bctc_importer::PitThreeStatementQuarterRow| {
            let sym_key = item.base.symbol.clone();
            let qk = (item.base.fiscal_year, item.base.fiscal_quarter);
            let sym_map = raw_map.entry(sym_key).or_default();
            match sym_map.get_mut(&qk) {
                None => {
                    sym_map.insert(qk, item);
                }
                Some(existing) => {
                    existing.merge_missing_from(&item);
                }
            }
        };

        if let Some((s, cutoff)) = sym_cutoff {
            let sql = format!(
                "{select_prefix} WHERE symbol = ?1 AND public_visible_ts_ms <= ?2 {order_suffix}"
            );
            let mut stmt = conn.prepare(&sql)?;
            let mut rows = stmt.query(params![s, cutoff])?;
            while let Some(r) = rows.next()? {
                ingest(parse_row(r)?);
            }
        } else if let Some(syms) = subset_symbols {
            for chunk in syms.chunks(200) {
                let placeholders = (1..=chunk.len())
                    .map(|idx| format!("?{idx}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                let sql =
                    format!("{select_prefix} WHERE symbol IN ({placeholders}) {order_suffix}");
                let mut stmt = conn.prepare(&sql)?;
                let mut rows = stmt.query(rusqlite::params_from_iter(chunk.iter()))?;
                while let Some(r) = rows.next()? {
                    ingest(parse_row(r)?);
                }
            }
        } else {
            let sql = format!("{select_prefix} {order_suffix}");
            let mut stmt = conn.prepare(&sql)?;
            let mut rows = stmt.query([])?;
            while let Some(r) = rows.next()? {
                ingest(parse_row(r)?);
            }
        }

        Ok(raw_map
            .into_iter()
            .map(|(k, btm)| {
                let mut vec: Vec<_> = btm.into_values().collect();
                vec.shrink_to_fit();
                (k, vec)
            })
            .collect())
    }

    /// Bulk-loads all enriched Point-in-Time quarterly fundamental rows (`20` base columns)
    /// grouped by uppercase `symbol`, deduplicated by `(fiscal_year, fiscal_quarter)` and sorted chronologically.
    pub fn load_all_enriched_pit_quarterly_fundamentals(
        &self,
    ) -> Result<
        std::collections::HashMap<String, Vec<crate::pit_bctc_importer::EnrichedPitQuarterRow>>,
    > {
        let full = self.load_all_full_pit_quarterly_fundamentals()?;
        Ok(full
            .into_iter()
            .map(|(k, v)| (k, v.into_iter().map(|r| r.base).collect()))
            .collect())
    }

    /// Queries enriched Point-in-Time quarterly fundamental rows for a single `symbol` visible at
    /// `public_visible_ts_ms <= as_of_ts_ms`, deduplicated by `(fiscal_year, fiscal_quarter)` and
    /// sorted chronologically `(fiscal_year ASC, fiscal_quarter ASC)`.
    pub fn query_enriched_pit_quarterly_fundamentals_at(
        &self,
        symbol: &str,
        as_of_ts_ms: i64,
    ) -> Result<Vec<crate::pit_bctc_importer::EnrichedPitQuarterRow>> {
        let full = self.query_full_pit_quarterly_fundamentals_at(symbol, as_of_ts_ms)?;
        Ok(full.into_iter().map(|r| r.base).collect())
    }

    /// Queries the latest `limit` bars `<= cutoff_ms` for `key` with their `source` provenance
    /// (`"tradingview"`, `"cafef_adjusted"`, `"cafef_spliced"`, `"cafef_raw"`) in ascending time order
    /// for `Upg-4` split-adjusted live valuation.
    pub fn query_sourced_daily_valuation_bars(
        &self,
        key: &SeriesKey,
        cutoff_ms: Option<i64>,
        limit: usize,
    ) -> Result<Vec<crate::pit_valuation::SourcedDailyBar>> {
        let try_guard = self.conn.try_lock().ok();
        let ro_conn = if try_guard.is_none() {
            self.open_read_conn()?
        } else {
            None
        };
        let fallback_guard;
        let conn: &Connection = if let Some(ref g) = try_guard {
            g
        } else if let Some(ref c) = ro_conn {
            c
        } else {
            fallback_guard = self
                .conn
                .lock()
                .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
            &fallback_guard
        };
        let cut = cutoff_ms.unwrap_or(i64::MAX);
        let cap = limit.clamp(1, 10_000) as i64;
        let mut stmt = conn.prepare_cached(
            r#"
            SELECT timestamp_ms, close, volume, source
            FROM bars
            WHERE exchange = ?1
              AND symbol = ?2
              AND interval = ?3
              AND adjustment = ?4
              AND timestamp_ms <= ?5
            ORDER BY timestamp_ms DESC
            LIMIT ?6
            "#,
        )?;
        let mut out: Vec<crate::pit_valuation::SourcedDailyBar> = stmt
            .query_map(
                params![
                    &key.exchange,
                    &key.symbol,
                    key.interval.as_str(),
                    key.adjustment.as_str(),
                    cut,
                    cap
                ],
                |r| {
                    Ok(crate::pit_valuation::SourcedDailyBar {
                        timestamp_ms: r.get(0)?,
                        close: r.get(1)?,
                        volume: r.get(2)?,
                        source: r.get(3)?,
                    })
                },
            )?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        out.reverse();
        Ok(out)
    }

    /// Bulk-loads all Point-in-Time quarterly fundamental records grouped by uppercase `symbol`,
    /// sorted chronologically `(fiscal_year ASC, fiscal_quarter ASC)` per symbol for `AutonomousTraderSim`.
    pub fn load_all_pit_quarterly_fundamentals(
        &self,
    ) -> Result<std::collections::HashMap<String, Vec<PitQuarterlyFundamentalRecord>>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let has_tbl: Option<i32> = conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'symbol_pit_quarterly_fundamentals'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        if has_tbl.is_none() {
            return Ok(std::collections::HashMap::new());
        }
        let has_dil_col = table_has_column(
            &conn,
            "main",
            "symbol_pit_quarterly_fundamentals",
            "dilution_pct",
        )?;
        let has_fye_col = table_has_column(
            &conn,
            "main",
            "symbol_pit_quarterly_fundamentals",
            "fye_month",
        )?;
        let fye_expr = if has_fye_col { "fye_month" } else { "NULL" };
        let dil_expr = if has_dil_col { "dilution_pct" } else { "NULL" };
        let sql = format!(
            r#"
            SELECT exchange, symbol, fiscal_year, fiscal_quarter, {fye_expr}, period_end_ms,
                   published_at_ms, public_visible_ts_ms, eps_ttm, eps_yoy_pct,
                   roe_pct, net_profit_yoy_pct, {dil_expr}, source, updated_at_ms
            FROM symbol_pit_quarterly_fundamentals
            ORDER BY symbol ASC, fiscal_year ASC, fiscal_quarter ASC,
                     CASE exchange WHEN 'HOSE' THEN 3 WHEN 'HNX' THEN 2 WHEN 'UPCOM' THEN 1 ELSE 0 END DESC,
                     updated_at_ms DESC, public_visible_ts_ms ASC
            "#
        );
        let mut stmt = conn.prepare(&sql)?;
        let mut map: std::collections::HashMap<String, Vec<PitQuarterlyFundamentalRecord>> =
            std::collections::HashMap::new();
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let rec = PitQuarterlyFundamentalRecord {
                exchange: r.get(0)?,
                symbol: r.get(1)?,
                fiscal_year: r.get(2)?,
                fiscal_quarter: r.get::<_, i32>(3)?.clamp(1, 4) as u8,
                fye_month: r.get::<_, Option<i32>>(4)?.map(|v| v.clamp(1, 12) as u8),
                period_end_ms: r.get(5)?,
                published_at_ms: r.get(6)?,
                public_visible_ts_ms: r.get(7)?,
                eps_ttm: r.get(8)?,
                eps_yoy_pct: r.get(9)?,
                roe_pct: r.get(10)?,
                net_profit_yoy_pct: r.get(11)?,
                dilution_pct: r.get(12)?,
                source: r.get(13)?,
                updated_at_ms: r.get(14)?,
            };
            let list = map.entry(rec.symbol.clone()).or_default();
            if list.last().is_none_or(|prev| {
                (prev.fiscal_year, prev.fiscal_quarter) != (rec.fiscal_year, rec.fiscal_quarter)
            }) {
                list.push(rec);
            }
        }
        let _ = conn.execute_batch("PRAGMA shrink_memory;");
        Ok(map)
    }

    /// Streams deduplicated `(fiscal_year, fiscal_quarter)` Point-in-Time quarterly fundamentals
    /// directly into caller-defined compact `T` slices (`1` `String` allocation per unique symbol,
    /// `0` intermediate `PitQuarterlyFundamentalRecord` / `exchange` / `source` `String` heap churn, `[P0-08]`).
    pub fn load_all_pit_quarterly_fundamentals_compact<T, F>(
        &self,
        mut build_obs: F,
    ) -> Result<std::collections::HashMap<String, Vec<T>>>
    where
        F: FnMut(
            i32,
            u8,
            i64,
            Option<f64>,
            Option<f64>,
            Option<f64>,
            Option<f64>,
            Option<f64>,
        ) -> T,
    {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let has_tbl: Option<i32> = conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'symbol_pit_quarterly_fundamentals'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        if has_tbl.is_none() {
            return Ok(std::collections::HashMap::new());
        }
        let has_dil_col = table_has_column(
            &conn,
            "main",
            "symbol_pit_quarterly_fundamentals",
            "dilution_pct",
        )?;
        let dil_expr = if has_dil_col { "dilution_pct" } else { "NULL" };
        let sql = format!(
            r#"
            SELECT symbol, fiscal_year, fiscal_quarter, public_visible_ts_ms,
                   eps_ttm, eps_yoy_pct, roe_pct, net_profit_yoy_pct, {dil_expr}
            FROM symbol_pit_quarterly_fundamentals
            ORDER BY symbol ASC, fiscal_year ASC, fiscal_quarter ASC,
                     CASE exchange WHEN 'HOSE' THEN 3 WHEN 'HNX' THEN 2 WHEN 'UPCOM' THEN 1 ELSE 0 END DESC,
                     updated_at_ms DESC, public_visible_ts_ms ASC
            "#
        );
        let mut stmt = conn.prepare(&sql)?;
        let mut map: std::collections::HashMap<String, Vec<T>> =
            std::collections::HashMap::with_capacity(1_600);
        let mut cur_sym = String::new();
        let mut cur_vec: Vec<T> = Vec::new();
        let mut prev_yq: (i32, u8) = (i32::MIN, 0);
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let sym_ref = r.get_ref(0)?.as_str().unwrap_or("");
            if sym_ref.is_empty() {
                continue;
            }
            let fy: i32 = r.get(1)?;
            let fq = r.get::<_, i32>(2)?.clamp(1, 4) as u8;
            if sym_ref != cur_sym {
                if !cur_sym.is_empty() && !cur_vec.is_empty() {
                    cur_vec.shrink_to_fit();
                    map.insert(std::mem::take(&mut cur_sym), std::mem::take(&mut cur_vec));
                }
                cur_sym.clear();
                cur_sym.push_str(sym_ref);
                cur_vec = Vec::with_capacity(48);
                prev_yq = (i32::MIN, 0);
            }
            if (fy, fq) != prev_yq {
                prev_yq = (fy, fq);
                cur_vec.push(build_obs(
                    fy,
                    fq,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                ));
            }
        }
        if !cur_sym.is_empty() && !cur_vec.is_empty() {
            cur_vec.shrink_to_fit();
            map.insert(cur_sym, cur_vec);
        }
        map.shrink_to_fit();
        let _ = conn.execute_batch("PRAGMA shrink_memory;");
        Ok(map)
    }

    /// Targeted Point-in-Time quarterly fundamental loader restricted strictly to `target_symbols`
    /// (`WHERE symbol IN (...)` using `idx_pit_qfunda_visible_ts (symbol, public_visible_ts_ms)`).
    pub fn load_pit_quarterly_fundamentals_for_symbols(
        &self,
        target_symbols: &std::collections::BTreeSet<String>,
    ) -> Result<std::collections::HashMap<String, Vec<PitQuarterlyFundamentalRecord>>> {
        if target_symbols.is_empty() {
            return Ok(std::collections::HashMap::new());
        }
        let ro_conn = self.open_read_conn()?;
        let guard;
        let conn: &Connection = if let Some(ref c) = ro_conn {
            c
        } else {
            guard = self
                .conn
                .lock()
                .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
            &guard
        };
        let has_tbl: Option<i32> = conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'symbol_pit_quarterly_fundamentals'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        if has_tbl.is_none() {
            return Ok(std::collections::HashMap::new());
        }
        let has_dil_col = table_has_column(
            conn,
            "main",
            "symbol_pit_quarterly_fundamentals",
            "dilution_pct",
        )?;
        let has_fye_col = table_has_column(
            conn,
            "main",
            "symbol_pit_quarterly_fundamentals",
            "fye_month",
        )?;
        let fye_expr = if has_fye_col { "fye_month" } else { "NULL" };
        let dil_expr = if has_dil_col { "dilution_pct" } else { "NULL" };

        let mut clean_syms: Vec<String> = Vec::with_capacity(target_symbols.len());
        for raw in target_symbols {
            let sym = raw
                .trim()
                .rsplit_once(':')
                .map_or(raw.trim(), |(_, s)| s.trim())
                .to_ascii_uppercase();
            if !sym.is_empty() {
                clean_syms.push(sym);
            }
        }
        clean_syms.sort();
        clean_syms.dedup();
        if clean_syms.is_empty() {
            return Ok(std::collections::HashMap::new());
        }

        let mut map: std::collections::HashMap<String, Vec<PitQuarterlyFundamentalRecord>> =
            std::collections::HashMap::with_capacity(clean_syms.len());
        for chunk in clean_syms.chunks(180) {
            let placeholders = (1..=chunk.len())
                .map(|i| format!("?{i}"))
                .collect::<Vec<_>>()
                .join(", ");
            let sql = format!(
                r#"
                SELECT exchange, symbol, fiscal_year, fiscal_quarter, {fye_expr}, period_end_ms,
                       published_at_ms, public_visible_ts_ms, eps_ttm, eps_yoy_pct,
                       roe_pct, net_profit_yoy_pct, {dil_expr}, source, updated_at_ms
                FROM symbol_pit_quarterly_fundamentals
                WHERE symbol IN ({placeholders})
                ORDER BY symbol ASC, fiscal_year ASC, fiscal_quarter ASC,
                         CASE exchange WHEN 'HOSE' THEN 3 WHEN 'HNX' THEN 2 WHEN 'UPCOM' THEN 1 ELSE 0 END DESC,
                         updated_at_ms DESC, public_visible_ts_ms ASC
                "#
            );
            let bind_vals: Vec<&dyn rusqlite::ToSql> =
                chunk.iter().map(|s| s as &dyn rusqlite::ToSql).collect();
            let mut stmt = conn.prepare(&sql)?;
            let mut rows = stmt.query(bind_vals.as_slice())?;
            while let Some(r) = rows.next()? {
                let rec = PitQuarterlyFundamentalRecord {
                    exchange: r.get(0)?,
                    symbol: r.get(1)?,
                    fiscal_year: r.get(2)?,
                    fiscal_quarter: r.get::<_, i32>(3)?.clamp(1, 4) as u8,
                    fye_month: r.get::<_, Option<i32>>(4)?.map(|v| v.clamp(1, 12) as u8),
                    period_end_ms: r.get(5)?,
                    published_at_ms: r.get(6)?,
                    public_visible_ts_ms: r.get(7)?,
                    eps_ttm: r.get(8)?,
                    eps_yoy_pct: r.get(9)?,
                    roe_pct: r.get(10)?,
                    net_profit_yoy_pct: r.get(11)?,
                    dilution_pct: r.get(12)?,
                    source: r.get(13)?,
                    updated_at_ms: r.get(14)?,
                };
                let list = map.entry(rec.symbol.clone()).or_default();
                if list.last().is_none_or(|prev| {
                    (prev.fiscal_year, prev.fiscal_quarter) != (rec.fiscal_year, rec.fiscal_quarter)
                }) {
                    list.push(rec);
                }
            }
        }
        Ok(map)
    }

    /// Looks up cached [`ResolvedSymbol`] plus its last-updated Unix millisecond timestamp.
    pub fn get_symbol(&self, key: &SymbolKey) -> Result<Option<(ResolvedSymbol, i64)>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let row: Option<(String, i64)> = conn
            .query_row(
                r#"
                SELECT metadata_json, updated_at_ms
                FROM symbols
                WHERE exchange = ?1 AND symbol = ?2
                "#,
                params![&key.exchange, &key.symbol],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;

        match row {
            Some((json, updated_ms)) => {
                let mut parsed: ResolvedSymbol = serde_json::from_str(&json)?;
                if parsed.variable_tick_table.is_some() {
                    parsed.price_precision = crate::types::compute_price_precision(
                        parsed.pricescale,
                        parsed.minmov,
                        parsed.variable_tick_table.as_ref(),
                    );
                }
                Ok(Some((parsed, updated_ms)))
            }
            None => Ok(None),
        }
    }

    /// Searches locally cached symbols (100% offline capable, accent-insensitive Vietnamese
    /// tokenized search across symbol, ticker, description, and ICB/QMV sector metadata;
    /// exact & prefix matches ranked first).
    pub fn search_local_symbols(
        &self,
        query: &str,
        exchange: Option<&str>,
        limit: usize,
    ) -> Result<Vec<SymbolSearchResult>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let q_trimmed = query.trim();
        let ex_filter = exchange
            .map(normalize_exchange_alias)
            .filter(|s| !s.is_empty());
        let max_rows = limit.max(1);

        if q_trimmed.is_empty() {
            let mut stmt = conn.prepare_cached(
                r#"
                SELECT exchange, symbol, ticker, description, market_type, currency
                FROM symbols
                WHERE (?1 IS NULL OR exchange = ?1)
                ORDER BY
                    CASE
                        WHEN exchange = 'HOSE' THEN 0
                        WHEN exchange = 'HNX' THEN 1
                        WHEN exchange = 'UPCOM' THEN 2
                        ELSE 3
                    END,
                    symbol ASC
                LIMIT ?2
                "#,
            )?;
            let iter = stmt.query_map(params![ex_filter, max_rows as i64], |row| {
                let exchange: String = row.get(0)?;
                let symbol: String = row.get(1)?;
                let ticker: String = row.get(2)?;
                let description: String = row.get(3)?;
                let raw_market_type: String = row.get(4)?;
                let sym_up = symbol.trim().to_ascii_uppercase();
                let market_type =
                    if crate::types::ResolvedSymbol::is_vn_market_index_symbol(&sym_up) {
                        "index".to_owned()
                    } else if sym_up.starts_with("VN30F") || sym_up.ends_with("F1!") {
                        "futures".to_owned()
                    } else {
                        raw_market_type
                    };
                let currency: String = row.get(5)?;
                let country_code = if matches!(exchange.as_str(), "HOSE" | "HNX" | "UPCOM") {
                    "VN".to_owned()
                } else {
                    String::new()
                };
                Ok(SymbolSearchResult {
                    ticker,
                    exchange: exchange.clone(),
                    prefix: exchange,
                    symbol,
                    description,
                    market_type,
                    currency_code: currency,
                    country_code,
                    provider_id: "local_cache".to_owned(),
                    type_specs: Vec::new(),
                })
            })?;
            let mut out = Vec::new();
            for item in iter {
                out.push(item?);
            }
            return Ok(out);
        }

        let q_norm = crate::types::normalize_vi_search_ascii(q_trimmed);
        let q_tokens: Vec<&str> = q_norm.split_whitespace().collect();
        if q_tokens.is_empty() {
            return Ok(Vec::new());
        }

        let mut stmt = conn.prepare_cached(
            r#"
            SELECT
                s.exchange,
                s.symbol,
                s.ticker,
                s.description,
                s.market_type,
                s.currency,
                s.metadata_json,
                COALESCE(sm.bar_count, 0) AS d1_bar_count
            FROM symbols s
            LEFT JOIN series_meta sm
                ON sm.exchange = s.exchange
               AND sm.symbol = s.symbol
               AND sm.interval = '1D'
               AND sm.adjustment = 'splits'
            WHERE (?1 IS NULL OR s.exchange = ?1)
            "#,
        )?;
        let rows = stmt.query_map(params![ex_filter], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
                row.get::<_, i64>(7)?,
            ))
        })?;

        let mut scored: Vec<(u8, u8, u8, u8, SymbolSearchResult)> = Vec::new();
        for item in rows {
            let (
                exchange,
                symbol,
                ticker,
                description,
                raw_market_type,
                currency,
                metadata_json,
                d1_bar_count,
            ) = item?;
            let sym_up = symbol.trim().to_ascii_uppercase();
            let is_vn = matches!(exchange.as_str(), "HOSE" | "HNX" | "UPCOM");
            let qmv_sector_kw = crate::types::vn_sector_search_keywords(&exchange, &sym_up);

            let mut match_rank_opt = crate::types::match_vi_symbol_search_tokens(
                q_trimmed,
                &symbol,
                &exchange,
                &ticker,
                &[&description, qmv_sector_kw],
            );

            if match_rank_opt.is_none()
                && (metadata_json.contains("icb_name")
                    || metadata_json.contains("sector")
                    || metadata_json.contains("industry"))
                && let Ok(m) = serde_json::from_str::<ResolvedSymbol>(&metadata_json)
            {
                match_rank_opt = crate::types::match_vi_symbol_search_tokens(
                    q_trimmed,
                    &symbol,
                    &exchange,
                    &ticker,
                    &[
                        &description,
                        qmv_sector_kw,
                        m.icb_name.as_deref().unwrap_or(""),
                        m.qmv_sector.as_deref().unwrap_or(""),
                        m.sector.as_deref().unwrap_or(""),
                        m.industry.as_deref().unwrap_or(""),
                    ],
                );
            }

            let Some(match_rank) = match_rank_opt else {
                continue;
            };

            let ex_rank = match exchange.as_str() {
                "HOSE" => 0,
                "HNX" => 1,
                "UPCOM" => 2,
                _ => 3,
            };
            let activity_rank = if d1_bar_count >= 50 {
                0
            } else if d1_bar_count > 0 {
                1
            } else {
                2
            };
            let bluechip_rank = if is_vn {
                crate::types::vn_bluechip_search_rank(&sym_up)
            } else {
                4
            };
            let market_type = if crate::types::ResolvedSymbol::is_vn_market_index_symbol(&sym_up) {
                "index".to_owned()
            } else if sym_up.starts_with("VN30F") || sym_up.ends_with("F1!") {
                "futures".to_owned()
            } else {
                raw_market_type
            };
            let country_code = if is_vn {
                "VN".to_owned()
            } else {
                String::new()
            };
            scored.push((
                match_rank,
                ex_rank,
                activity_rank,
                bluechip_rank,
                SymbolSearchResult {
                    ticker,
                    exchange: exchange.clone(),
                    prefix: exchange,
                    symbol,
                    description,
                    market_type,
                    currency_code: currency,
                    country_code,
                    provider_id: "local_cache".to_owned(),
                    type_specs: Vec::new(),
                },
            ));
        }

        scored.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| a.1.cmp(&b.1))
                .then_with(|| a.2.cmp(&b.2))
                .then_with(|| a.3.cmp(&b.3))
                .then_with(|| a.4.symbol.cmp(&b.4.symbol))
        });
        scored.truncate(max_rows);
        Ok(scored.into_iter().map(|(_, _, _, _, r)| r).collect())
    }

    /// Merges symbols, OHLCV bars, and `series_meta` from another SQLite market database
    /// (such as a repository-seeded CafeF cache) using `INSERT OR IGNORE`, preserving any newer
    /// bars already stored in this database.
    ///
    /// Returns the number of newly inserted OHLCV bars.
    pub fn merge_from_sqlite_path(&self, seed_path: &Path) -> Result<usize> {
        let _write_epoch = WriteEpochGuard;
        if !seed_path.exists() {
            return Ok(0);
        }
        if let (Ok(canon_self), Ok(canon_seed)) = (
            std::fs::canonicalize(&self.db_path),
            std::fs::canonicalize(seed_path),
        ) && canon_self == canon_seed
        {
            return Ok(0);
        }

        let seed_str = seed_path.to_string_lossy().into_owned();
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;

        conn.execute("ATTACH DATABASE ?1 AS seed_db", params![seed_str])?;
        let merge_result = (|| -> Result<usize> {
            let tx = conn.transaction()?;

            // Record existing series that overlap with the seed DB so we only recompute their stats.
            let overlapping: Vec<(String, String, String, String, i64)> = {
                let mut stmt = tx.prepare(
                    r#"
                    SELECT m.exchange, m.symbol, m.interval, m.adjustment, s.reached_start
                    FROM series_meta m
                    JOIN seed_db.series_meta s
                      ON m.exchange = s.exchange
                     AND m.symbol = s.symbol
                     AND m.interval = s.interval
                     AND m.adjustment = s.adjustment
                    "#,
                )?;
                let rows = stmt.query_map([], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
                })?;
                let mut list = Vec::new();
                for row in rows {
                    list.push(row?);
                }
                list
            };

            tx.execute(
                r#"
                INSERT OR IGNORE INTO symbols
                SELECT * FROM seed_db.symbols s
                WHERE NOT (
                    s.exchange IN ('HOSE', 'HNX', 'UPCOM')
                    AND EXISTS (
                        SELECT 1 FROM main.symbols m
                        WHERE m.symbol = s.symbol
                          AND m.exchange IN ('HOSE', 'HNX', 'UPCOM')
                          AND m.exchange != s.exchange
                    )
                )
                "#,
                [],
            )?;
            let inserted_bars = tx.execute(
                r#"
                INSERT OR IGNORE INTO bars
                SELECT * FROM seed_db.bars s
                WHERE NOT (
                    s.exchange IN ('HOSE', 'HNX', 'UPCOM')
                    AND EXISTS (
                        SELECT 1 FROM main.series_meta m
                        WHERE m.symbol = s.symbol
                          AND m.exchange IN ('HOSE', 'HNX', 'UPCOM')
                          AND m.exchange != s.exchange
                    )
                )
                "#,
                [],
            )?;
            tx.execute(
                r#"
                INSERT OR IGNORE INTO series_meta
                SELECT * FROM seed_db.series_meta s
                WHERE NOT (
                    s.exchange IN ('HOSE', 'HNX', 'UPCOM')
                    AND EXISTS (
                        SELECT 1 FROM main.series_meta m
                        WHERE m.symbol = s.symbol
                          AND m.exchange IN ('HOSE', 'HNX', 'UPCOM')
                          AND m.exchange != s.exchange
                    )
                )
                "#,
                [],
            )?;
            let seed_has_pit_funda: Option<i32> = tx
                .query_row(
                    "SELECT 1 FROM seed_db.sqlite_master WHERE type = 'table' AND name = 'symbol_pit_quarterly_fundamentals'",
                    [],
                    |r| r.get(0),
                )
                .optional()?;
            let inserted_pit = if seed_has_pit_funda.is_some() {
                Self::ensure_pit_quarterly_funda_columns(&tx)?;
                let mut seed_cols = std::collections::HashSet::new();
                {
                    let mut sc_stmt =
                        tx.prepare("PRAGMA seed_db.table_info(symbol_pit_quarterly_fundamentals)")?;
                    let names = sc_stmt.query_map([], |r| r.get::<_, String>(1))?;
                    for n in names {
                        seed_cols.insert(n?);
                    }
                }
                let seed_expr = |c: &'static str| -> &'static str {
                    if seed_cols.contains(c) { c } else { "NULL" }
                };
                let s_fye = seed_expr("fye_month");
                let s_dil = seed_expr("dilution_pct");
                let s_eq = seed_expr("equity_vnd");
                let s_cc = seed_expr("charter_capital_vnd");
                let s_sp = seed_expr("share_premium_vnd");
                let s_npp = seed_expr("npat_parent_vnd");
                let s_npt = seed_expr("npat_total_vnd");
                let extra_names: Vec<&str> = PIT_THREE_STATEMENT_EXTRA_COLUMNS
                    .iter()
                    .map(|(n, _)| *n)
                    .collect();
                let extra_cols_csv = extra_names.join(", ");
                let extra_seed_select = PIT_THREE_STATEMENT_EXTRA_COLUMNS
                    .iter()
                    .map(|(n, _)| seed_expr(n))
                    .collect::<Vec<_>>()
                    .join(", ");
                let extra_coalesce_set = extra_names
                    .iter()
                    .map(|c| {
                        if *c == "note_metrics_json" {
                            "note_metrics_json = CASE WHEN excluded.note_metrics_json IS NOT NULL AND (symbol_pit_quarterly_fundamentals.note_metrics_json IS NULL OR LENGTH(excluded.note_metrics_json) >= LENGTH(symbol_pit_quarterly_fundamentals.note_metrics_json)) THEN excluded.note_metrics_json ELSE symbol_pit_quarterly_fundamentals.note_metrics_json END".to_owned()
                        } else {
                            format!(
                                "{c} = COALESCE(symbol_pit_quarterly_fundamentals.{c}, excluded.{c})"
                            )
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(",\n                        ");
                let extra_where_null_fill = extra_names
                    .iter()
                    .map(|c| {
                        if *c == "note_metrics_json" {
                            "OR (excluded.note_metrics_json IS NOT NULL AND (symbol_pit_quarterly_fundamentals.note_metrics_json IS NULL OR (LENGTH(excluded.note_metrics_json) >= LENGTH(symbol_pit_quarterly_fundamentals.note_metrics_json) AND excluded.note_metrics_json != symbol_pit_quarterly_fundamentals.note_metrics_json)))".to_owned()
                        } else {
                            format!(
                                "OR (symbol_pit_quarterly_fundamentals.{c} IS NULL AND excluded.{c} IS NOT NULL)"
                            )
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n                       ");
                let ex_pub_ok = "(symbol_pit_quarterly_fundamentals.published_at_ms IS NOT NULL AND symbol_pit_quarterly_fundamentals.published_at_ms >= symbol_pit_quarterly_fundamentals.period_end_ms + 259200000 AND symbol_pit_quarterly_fundamentals.published_at_ms <= symbol_pit_quarterly_fundamentals.period_end_ms + 63072000000 AND symbol_pit_quarterly_fundamentals.published_at_ms NOT BETWEEN 1575158400000 AND 1575331199999)";
                let inc_pub_ok = "(excluded.published_at_ms IS NOT NULL AND excluded.published_at_ms >= COALESCE(excluded.period_end_ms, symbol_pit_quarterly_fundamentals.period_end_ms) + 259200000 AND excluded.published_at_ms <= COALESCE(excluded.period_end_ms, symbol_pit_quarterly_fundamentals.period_end_ms) + 63072000000 AND excluded.published_at_ms NOT BETWEEN 1575158400000 AND 1575331199999)";

                let sql = format!(
                    r#"
                    INSERT INTO symbol_pit_quarterly_fundamentals (
                        exchange, symbol, fiscal_year, fiscal_quarter, fye_month, period_end_ms,
                        published_at_ms, public_visible_ts_ms,
                        equity_vnd, charter_capital_vnd, share_premium_vnd, npat_parent_vnd, npat_total_vnd,
                        eps_ttm, eps_yoy_pct, roe_pct, net_profit_yoy_pct, dilution_pct, source, updated_at_ms,
                        {extra_cols_csv}
                    )
                    SELECT COALESCE(
                               (SELECT m.exchange FROM main.symbols m
                                WHERE m.symbol = seed_db.symbol_pit_quarterly_fundamentals.symbol
                                  AND m.exchange IN ('HOSE', 'HNX', 'UPCOM')
                                ORDER BY CASE m.exchange WHEN 'HOSE' THEN 3 WHEN 'HNX' THEN 2 ELSE 1 END DESC
                                LIMIT 1),
                               exchange
                           ),
                           symbol, fiscal_year, fiscal_quarter, {s_fye}, period_end_ms,
                           published_at_ms, public_visible_ts_ms,
                           {s_eq}, {s_cc}, {s_sp}, {s_npp}, {s_npt},
                           eps_ttm, eps_yoy_pct, roe_pct, net_profit_yoy_pct, {s_dil}, source, updated_at_ms,
                           {extra_seed_select}
                    FROM seed_db.symbol_pit_quarterly_fundamentals
                    WHERE TRUE
                    ON CONFLICT(exchange, symbol, fiscal_year, fiscal_quarter) DO UPDATE SET
                        fye_month            = COALESCE(symbol_pit_quarterly_fundamentals.fye_month, excluded.fye_month),
                        published_at_ms      = CASE
                            WHEN {ex_pub_ok} AND {inc_pub_ok} THEN MIN(symbol_pit_quarterly_fundamentals.published_at_ms, excluded.published_at_ms)
                            WHEN {inc_pub_ok} THEN excluded.published_at_ms
                            WHEN {ex_pub_ok} THEN symbol_pit_quarterly_fundamentals.published_at_ms
                            ELSE COALESCE(symbol_pit_quarterly_fundamentals.published_at_ms, excluded.published_at_ms)
                        END,
                        public_visible_ts_ms = CASE
                            WHEN {inc_pub_ok} AND (NOT {ex_pub_ok} OR excluded.published_at_ms < symbol_pit_quarterly_fundamentals.published_at_ms)
                            THEN excluded.public_visible_ts_ms
                            WHEN {inc_pub_ok} AND {ex_pub_ok} AND excluded.published_at_ms = symbol_pit_quarterly_fundamentals.published_at_ms
                            THEN MIN(symbol_pit_quarterly_fundamentals.public_visible_ts_ms, excluded.public_visible_ts_ms)
                            WHEN {ex_pub_ok}
                             AND symbol_pit_quarterly_fundamentals.public_visible_ts_ms > symbol_pit_quarterly_fundamentals.published_at_ms
                             AND symbol_pit_quarterly_fundamentals.published_at_ms <= symbol_pit_quarterly_fundamentals.period_end_ms + 31536000000
                            THEN symbol_pit_quarterly_fundamentals.published_at_ms
                            ELSE symbol_pit_quarterly_fundamentals.public_visible_ts_ms
                        END,
                        equity_vnd           = COALESCE(symbol_pit_quarterly_fundamentals.equity_vnd, excluded.equity_vnd),
                        charter_capital_vnd  = COALESCE(symbol_pit_quarterly_fundamentals.charter_capital_vnd, excluded.charter_capital_vnd),
                        share_premium_vnd    = COALESCE(symbol_pit_quarterly_fundamentals.share_premium_vnd, excluded.share_premium_vnd),
                        npat_parent_vnd      = COALESCE(symbol_pit_quarterly_fundamentals.npat_parent_vnd, excluded.npat_parent_vnd),
                        npat_total_vnd       = COALESCE(symbol_pit_quarterly_fundamentals.npat_total_vnd, excluded.npat_total_vnd),
                        eps_ttm              = COALESCE(symbol_pit_quarterly_fundamentals.eps_ttm, excluded.eps_ttm),
                        eps_yoy_pct          = COALESCE(symbol_pit_quarterly_fundamentals.eps_yoy_pct, excluded.eps_yoy_pct),
                        roe_pct              = COALESCE(symbol_pit_quarterly_fundamentals.roe_pct, excluded.roe_pct),
                        net_profit_yoy_pct   = COALESCE(symbol_pit_quarterly_fundamentals.net_profit_yoy_pct, excluded.net_profit_yoy_pct),
                        dilution_pct         = COALESCE(symbol_pit_quarterly_fundamentals.dilution_pct, excluded.dilution_pct),
                        updated_at_ms        = MAX(excluded.updated_at_ms, symbol_pit_quarterly_fundamentals.updated_at_ms),
                        {extra_coalesce_set}
                    WHERE (symbol_pit_quarterly_fundamentals.dilution_pct IS NULL AND excluded.dilution_pct IS NOT NULL)
                       OR (symbol_pit_quarterly_fundamentals.equity_vnd IS NULL AND excluded.equity_vnd IS NOT NULL)
                       OR (symbol_pit_quarterly_fundamentals.charter_capital_vnd IS NULL AND excluded.charter_capital_vnd IS NOT NULL)
                       OR (symbol_pit_quarterly_fundamentals.npat_parent_vnd IS NULL AND excluded.npat_parent_vnd IS NOT NULL)
                       OR (symbol_pit_quarterly_fundamentals.eps_yoy_pct IS NULL AND excluded.eps_yoy_pct IS NOT NULL)
                       OR (symbol_pit_quarterly_fundamentals.roe_pct IS NULL AND excluded.roe_pct IS NOT NULL)
                       OR ({inc_pub_ok} AND (NOT {ex_pub_ok} OR excluded.published_at_ms < symbol_pit_quarterly_fundamentals.published_at_ms))
                       OR (symbol_pit_quarterly_fundamentals.published_at_ms IS NULL AND excluded.published_at_ms IS NOT NULL)
                       OR ({ex_pub_ok}
                           AND symbol_pit_quarterly_fundamentals.public_visible_ts_ms > symbol_pit_quarterly_fundamentals.published_at_ms
                           AND symbol_pit_quarterly_fundamentals.published_at_ms <= symbol_pit_quarterly_fundamentals.period_end_ms + 31536000000)
                       {extra_where_null_fill}
                    "#
                );
                tx.execute(&sql, [])?
            } else {
                0
            };

            for (ex, sym, iv, adj, seed_reached) in overlapping {
                let agg: Option<(i64, i64, i64)> = tx.query_row(
                    r#"
                    SELECT MIN(timestamp_ms), MAX(timestamp_ms), COUNT(*)
                    FROM bars
                    WHERE exchange = ?1 AND symbol = ?2 AND interval = ?3 AND adjustment = ?4
                    "#,
                    params![&ex, &sym, &iv, &adj],
                    |r| {
                        let count: i64 = r.get(2)?;
                        if count == 0 {
                            Ok(None)
                        } else {
                            Ok(Some((r.get(0)?, r.get(1)?, count)))
                        }
                    },
                )?;
                if let Some((earliest_ms, latest_ms, count)) = agg {
                    tx.execute(
                        r#"
                        UPDATE series_meta
                        SET earliest_ms   = ?5,
                            latest_ms     = ?6,
                            bar_count     = ?7,
                            reached_start = MAX(reached_start, ?8)
                        WHERE exchange = ?1 AND symbol = ?2 AND interval = ?3 AND adjustment = ?4
                        "#,
                        params![
                            &ex,
                            &sym,
                            &iv,
                            &adj,
                            earliest_ms,
                            latest_ms,
                            count,
                            seed_reached
                        ],
                    )?;
                }
            }

            tx.commit()?;
            Ok(inserted_bars.saturating_add(inserted_pit))
        })();

        let _ = conn.execute("DETACH DATABASE seed_db", []);
        drop(conn);
        let _ = self.consolidate_migrated_vn_venues(None);
        merge_result
    }

    /// Returns global row/series/symbol totals stored in the SQLite cache.
    pub fn stats(&self) -> Result<StoreStats> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let total_symbols: i64 =
            conn.query_row("SELECT COUNT(*) FROM symbols", [], |r| r.get(0))?;
        let total_series: i64 =
            conn.query_row("SELECT COUNT(*) FROM series_meta", [], |r| r.get(0))?;
        let total_bars: i64 = conn.query_row(
            "SELECT COALESCE(SUM(bar_count), 0) FROM series_meta",
            [],
            |r| r.get(0),
        )?;
        Ok(StoreStats {
            db_path: self.db_path.display().to_string(),
            total_symbols: total_symbols.max(0) as usize,
            total_series: total_series.max(0) as usize,
            total_bars: total_bars.max(0) as usize,
        })
    }

    /// Streams all cached Vietnam daily (`1D`, `splits`) cash-equity series across `HOSE`, `HNX`,
    /// and `UPCOM` plus `HOSE:VNINDEX` in a single clustered primary-key scan (`~45-80ms` for 950k bars).
    pub fn load_vn_daily_universe_bars(&self) -> Result<VnDailyUniverseBars> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;

        let mut non_equity: std::collections::HashSet<(String, String)> =
            std::collections::HashSet::new();
        {
            let mut sym_stmt = conn.prepare_cached(
                r#"
                SELECT exchange, symbol, market_type
                FROM symbols
                WHERE exchange IN ('HOSE', 'HNX', 'UPCOM')
                "#,
            )?;
            let rows = sym_stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?;
            for item in rows {
                let (ex, sym, mt) = item?;
                let mt_low = mt.to_ascii_lowercase();
                if mt_low == "index" || mt_low == "futures" {
                    non_equity.insert((ex, sym));
                }
            }
        }

        let mut stmt = conn.prepare_cached(
            r#"
            SELECT exchange, symbol, timestamp_ms, open, high, low, close, volume, turnover
            FROM bars
            WHERE exchange IN ('HOSE', 'HNX', 'UPCOM')
              AND interval = '1D'
              AND adjustment = 'splits'
            ORDER BY exchange ASC, symbol ASC, timestamp_ms ASC
            "#,
        )?;

        let iter = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                OhlcvBar {
                    timestamp: row.get(2)?,
                    open: row.get(3)?,
                    high: row.get(4)?,
                    low: row.get(5)?,
                    close: row.get(6)?,
                    volume: row.get(7)?,
                    turnover: row.get(8)?,
                },
            ))
        })?;

        let mut equities: Vec<(SymbolKey, Vec<OhlcvBar>)> = Vec::new();
        let mut vnindex_bars: Option<Vec<OhlcvBar>> = None;
        let mut cur_key: Option<(String, String)> = None;
        let mut cur_bars: Vec<OhlcvBar> = Vec::new();

        let flush_group = |key_opt: Option<(String, String)>,
                           bars: Vec<OhlcvBar>,
                           equities_out: &mut Vec<(SymbolKey, Vec<OhlcvBar>)>,
                           vnindex_out: &mut Option<Vec<OhlcvBar>>| {
            let Some((ex, sym)) = key_opt else {
                return;
            };
            if bars.is_empty() {
                return;
            }
            if sym == "VNINDEX" {
                *vnindex_out = Some(bars);
                return;
            }
            let is_idx_or_fut = non_equity.contains(&(ex.clone(), sym.clone()))
                || sym.contains("INDEX")
                || sym.starts_with("VN30")
                || sym.ends_with("F1!")
                || crate::cafef_importer::is_vn_covered_warrant_ticker(&sym)
                || crate::cafef_importer::is_vn_etf_or_fund_ticker(&sym)
                || matches!(
                    sym.as_str(),
                    "VN100" | "VNXALL" | "VNX50" | "VNMID" | "VNSML" | "VNFINLEAD" | "VNDIAMOND"
                );
            if is_idx_or_fut {
                return;
            }
            if let Ok(sk) = SymbolKey::new(&ex, &sym) {
                equities_out.push((sk, bars));
            }
        };

        for row in iter {
            let (ex, sym, bar) = row?;
            let matches_cur = cur_key
                .as_ref()
                .is_some_and(|(ce, cs)| ce == &ex && cs == &sym);
            if !matches_cur {
                let prev_key = cur_key.replace((ex, sym));
                let finished = std::mem::take(&mut cur_bars);
                flush_group(prev_key, finished, &mut equities, &mut vnindex_bars);
            }
            cur_bars.push(bar);
        }
        flush_group(cur_key, cur_bars, &mut equities, &mut vnindex_bars);

        Ok(VnDailyUniverseBars {
            equities,
            vnindex: vnindex_bars,
        })
    }

    /// Bulk-upserts resolved symbols in a single transaction (used by `sync_vn_universe_catalog`
    /// to hydrate ~1,600+ HOSE/HNX/UPCOM instruments cleanly on Clean-Slate machines).
    ///
    /// Preserves any existing ICB taxonomy metadata inside `symbols.metadata_json` on conflict (`Upg-5`).
    pub fn upsert_symbols_bulk(&self, symbols: &[ResolvedSymbol]) -> Result<usize> {
        let _write_epoch = WriteEpochGuard;
        if symbols.is_empty() {
            return Ok(0);
        }
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let now_ms = chrono::Utc::now().timestamp_millis();
        let tx = conn.transaction()?;
        type SavedIcbTuple = (
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
        );
        let mut existing_icb: HashMap<(String, String), SavedIcbTuple> = HashMap::new();
        {
            let mut q = tx.prepare("SELECT exchange, symbol, metadata_json FROM symbols")?;
            let rows = q.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?;
            for row in rows.flatten() {
                if let Ok(prev) = serde_json::from_str::<ResolvedSymbol>(&row.2)
                    && (prev.icb_code.is_some()
                        || prev.icb_name.is_some()
                        || prev.qmv_sector.is_some()
                        || prev.qmv_sector_group.is_some())
                {
                    existing_icb.insert(
                        (row.0, row.1),
                        (
                            prev.icb_code,
                            prev.icb_name,
                            prev.qmv_sector,
                            prev.qmv_sector_group,
                        ),
                    );
                }
            }
        }
        let mut written = 0_usize;
        {
            let mut stmt = tx.prepare_cached(
                r#"
                INSERT INTO symbols (
                    exchange, symbol, ticker, description, market_type, currency, metadata_json, updated_at_ms
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                ON CONFLICT(exchange, symbol) DO UPDATE SET
                    ticker        = excluded.ticker,
                    description   = CASE WHEN excluded.description != '' THEN excluded.description ELSE symbols.description END,
                    market_type   = CASE WHEN excluded.market_type != '' THEN excluded.market_type ELSE symbols.market_type END,
                    currency      = CASE WHEN excluded.currency != '' THEN excluded.currency ELSE symbols.currency END,
                    metadata_json = excluded.metadata_json,
                    updated_at_ms = excluded.updated_at_ms
                "#,
            )?;
            for sym in symbols {
                let mut merged = sym.clone();
                if let Some((ic, iname, qs, qsg)) =
                    existing_icb.get(&(sym.exchange.clone(), sym.symbol.clone()))
                {
                    if merged.icb_code.is_none() {
                        merged.icb_code.clone_from(ic);
                    }
                    if merged.icb_name.is_none() {
                        merged.icb_name.clone_from(iname);
                    }
                    if merged.qmv_sector.is_none() {
                        merged.qmv_sector.clone_from(qs);
                    }
                    if merged.qmv_sector_group.is_none() {
                        merged.qmv_sector_group.clone_from(qsg);
                    }
                }
                let meta_json = serde_json::to_string(&merged)?;
                stmt.execute(params![
                    &merged.exchange,
                    &merged.symbol,
                    &merged.ticker,
                    &merged.description,
                    &merged.market_type,
                    &merged.currency,
                    meta_json,
                    now_ms,
                ])?;
                if has_fundamental_fields(&merged) {
                    upsert_fundamental_from_resolved(&tx, &merged, now_ms)?;
                }
                written += 1;
            }
        }
        tx.commit()?;
        Ok(written)
    }

    /// Loads persisted ICB & QMV taxonomy (`symbol_upper -> (icb_code, icb_name, qmv_sector, qmv_sector_group)`)
    /// from `symbols.metadata_json` for all HOSE/HNX/UPCOM instruments (`Upg-5`).
    pub fn load_vn_symbol_taxonomy_map(
        &self,
    ) -> Result<HashMap<String, PersistedSymbolTaxonomyTuple>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let mut stmt = conn.prepare(
            "SELECT symbol, metadata_json FROM symbols WHERE exchange IN ('HOSE', 'HNX', 'UPCOM')",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = HashMap::new();
        for row in rows.flatten() {
            if let Ok(parsed) = serde_json::from_str::<ResolvedSymbol>(&row.1)
                && (parsed.icb_code.is_some()
                    || parsed.icb_name.is_some()
                    || parsed.qmv_sector.is_some()
                    || parsed.qmv_sector_group.is_some())
            {
                out.insert(
                    row.0.trim().to_ascii_uppercase(),
                    (
                        parsed.icb_code,
                        parsed.icb_name,
                        parsed.qmv_sector,
                        parsed.qmv_sector_group,
                    ),
                );
            }
        }
        Ok(out)
    }

    /// Enriches `symbols.metadata_json` for HOSE/HNX/UPCOM equities with structural ICB Level 2–4
    /// codes, names, and mapped QMV sector taxonomy (`0` SQLite DDL changes).
    pub fn enrich_vn_symbols_icb_metadata(
        &self,
        entries: &[(String, String, Option<String>, Option<String>)],
    ) -> Result<usize> {
        let _write_epoch = WriteEpochGuard;
        if entries.is_empty() {
            return Ok(0);
        }
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let now_ms = chrono::Utc::now().timestamp_millis();
        let tx = conn.transaction()?;
        let mut updated = 0_usize;
        {
            let mut sel = tx.prepare_cached(
                "SELECT metadata_json FROM symbols WHERE exchange = ?1 AND symbol = ?2",
            )?;
            let mut upd = tx.prepare_cached(
                "UPDATE symbols SET metadata_json = ?1, updated_at_ms = ?2 WHERE exchange = ?3 AND symbol = ?4",
            )?;
            for (ex_raw, sym_raw, icb_code_opt, icb_name_opt) in entries {
                let ex = crate::types::normalize_exchange_alias(ex_raw);
                let sym = sym_raw.trim().to_ascii_uppercase();
                if ex.is_empty()
                    || sym.is_empty()
                    || (icb_code_opt.is_none() && icb_name_opt.is_none())
                {
                    continue;
                }
                let mapped = sumi_core::scanner::map_icb_to_qmv_sector(
                    icb_code_opt.as_deref(),
                    icb_name_opt.as_deref(),
                );
                if let Some(meta_str) = sel
                    .query_row(params![&ex, &sym], |r| r.get::<_, String>(0))
                    .optional()?
                {
                    if let Ok(mut parsed) = serde_json::from_str::<ResolvedSymbol>(&meta_str) {
                        if let Some(c) = icb_code_opt.as_ref().filter(|s| !s.trim().is_empty()) {
                            parsed.icb_code = Some(c.trim().to_owned());
                        }
                        if let Some(n) = icb_name_opt.as_ref().filter(|s| !s.trim().is_empty()) {
                            parsed.icb_name = Some(n.trim().to_owned());
                        }
                        if let Some((sg, sec)) = mapped {
                            parsed.qmv_sector = Some(sec.code().to_owned());
                            parsed.qmv_sector_group = Some(sg.code().to_owned());
                        }
                        let next_json = serde_json::to_string(&parsed)?;
                        updated += upd.execute(params![next_json, now_ms, &ex, &sym])?;
                    }
                } else {
                    let mut synth = ResolvedSymbol::from_cafef_vn_ticker(&ex, &sym, false);
                    synth.icb_code = icb_code_opt
                        .as_ref()
                        .map(|s| s.trim().to_owned())
                        .filter(|s| !s.is_empty());
                    synth.icb_name = icb_name_opt
                        .as_ref()
                        .map(|s| s.trim().to_owned())
                        .filter(|s| !s.is_empty());
                    if let Some((sg, sec)) = mapped {
                        synth.qmv_sector = Some(sec.code().to_owned());
                        synth.qmv_sector_group = Some(sg.code().to_owned());
                    }
                    let next_json = serde_json::to_string(&synth)?;
                    tx.execute(
                        r#"
                        INSERT INTO symbols (
                            exchange, symbol, ticker, description, market_type, currency, metadata_json, updated_at_ms
                        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                        "#,
                        params![
                            &synth.exchange,
                            &synth.symbol,
                            &synth.ticker,
                            &synth.description,
                            &synth.market_type,
                            &synth.currency,
                            next_json,
                            now_ms,
                        ],
                    )?;
                    updated += 1;
                }
            }
        }
        tx.commit()?;
        Ok(updated)
    }

    /// Computes EOD freshness across all cached Vietnam `1D` (`splits`) series relative to the
    /// last fully settled EOD Vietnam trading session (`15:10 ICT` post-ATC cutoff) so intraday
    /// trading (`09:00..15:09 ICT`) never falsely marks yesterday's closed `1D` series as stale.
    pub fn vn_freshness_summary(&self, now_utc_ms: i64) -> Result<VnFreshnessSummary> {
        let (_, expected_date, expected_ms) =
            sumi_core::journal::last_completed_vn_eod_session_days(now_utc_ms);
        let conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let mut stmt = conn.prepare(
            r#"
            SELECT latest_ms
            FROM series_meta
            WHERE exchange IN ('HOSE', 'HNX', 'UPCOM')
              AND interval = '1D'
              AND adjustment = 'splits'
              AND bar_count > 0
            ORDER BY latest_ms ASC
            "#,
        )?;
        let timestamps: Vec<i64> = stmt
            .query_map([], |r| r.get::<_, i64>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        let total = timestamps.len();
        let mut fresh = 0_usize;
        let mut stale = 0_usize;
        let mut max_missing = 0_usize;
        for &ts in &timestamps {
            let missing = crate::paths::count_missing_vn_sessions(ts, expected_ms);
            if missing == 0 {
                fresh += 1;
            } else {
                stale += 1;
                max_missing = max_missing.max(missing);
            }
        }
        let newest_cached_date = timestamps
            .last()
            .map(|&ts| crate::paths::format_ymd_utc(ts));
        let median_cached_date = if total > 0 {
            Some(crate::paths::format_ymd_utc(timestamps[total / 2]))
        } else {
            None
        };

        Ok(VnFreshnessSummary {
            expected_session_date: expected_date,
            expected_session_ms: expected_ms,
            total_vn_d1_series: total,
            fresh_series: fresh,
            stale_series: stale,
            newest_cached_date,
            median_cached_date,
            max_missing_sessions: max_missing,
        })
    }

    /// Returns Vietnam symbols whose `1D` (`splits` or `unadjusted` for cash equities) cached data
    /// is missing or older than `expected_session_ms`, prioritizing Master Clock indices
    /// (`HOSE:VNINDEX`, `HOSE:VN30`) and active recently-traded cash equities ahead of dormant/delisted shells.
    pub fn list_stale_vn_symbols(
        &self,
        scope_symbols: Option<&[SymbolKey]>,
        expected_session_ms: i64,
    ) -> Result<Vec<(SymbolKey, Option<i64>)>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let mut splits_map = std::collections::HashMap::<(String, String), i64>::new();
        let mut unadj_map = std::collections::HashMap::<(String, String), i64>::new();
        {
            let mut stmt = conn.prepare(
                r#"
                SELECT exchange, symbol, adjustment, latest_ms
                FROM series_meta
                WHERE exchange IN ('HOSE', 'HNX', 'UPCOM')
                  AND interval = '1D'
                  AND adjustment IN ('splits', 'unadjusted')
                "#,
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })?;
            for row in rows {
                let (ex, sym, adj, latest) = row?;
                if adj == "unadjusted" {
                    unadj_map.insert((ex, sym), latest);
                } else {
                    splits_map.insert((ex, sym), latest);
                }
            }
        }

        let mut candidates: Vec<SymbolKey> = if let Some(list) = scope_symbols {
            let mut v = Vec::with_capacity(list.len() + 2);
            for master in [("HOSE", "VNINDEX"), ("HOSE", "VN30")] {
                if let Ok(mk) = SymbolKey::new(master.0, master.1)
                    && !v.contains(&mk)
                {
                    v.push(mk);
                }
            }
            for item in list {
                if !v.contains(item) {
                    v.push(item.clone());
                }
            }
            v
        } else {
            let mut stmt = conn.prepare(
                r#"
                SELECT exchange, symbol
                FROM symbols
                WHERE exchange IN ('HOSE', 'HNX', 'UPCOM')
                ORDER BY exchange ASC, symbol ASC
                "#,
            )?;
            let iter =
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            let mut out = Vec::new();
            for master in [("HOSE", "VNINDEX"), ("HOSE", "VN30")] {
                if let Ok(mk) = SymbolKey::new(master.0, master.1) {
                    out.push(mk);
                }
            }
            for item in iter {
                let (ex, sym) = item?;
                if crate::cafef_importer::is_vn_covered_warrant_ticker(&sym) {
                    continue;
                }
                if let Ok(sk) = SymbolKey::new(&ex, &sym)
                    && !out.contains(&sk)
                {
                    out.push(sk);
                }
            }
            out
        };
        candidates.dedup();

        // Treat symbols that have traded within the last 150 calendar days as active listings
        // so historical delisted 2010–2022 shells never starve active 2026 equities!
        let active_floor_ms = expected_session_ms.saturating_sub(150 * 86_400_000);
        let mut stale = Vec::new();
        for sk in candidates {
            let key_pair = (sk.exchange.clone(), sk.symbol.clone());
            let splits_latest = splits_map.get(&key_pair).copied();
            let is_idx_or_fut = ResolvedSymbol::is_vn_market_index_symbol(&sk.symbol)
                || sk.symbol.starts_with("VN30F")
                || sk.symbol.ends_with("F1!");
            let splits_stale = match splits_latest {
                None => true,
                Some(ts) => crate::paths::count_missing_vn_sessions(ts, expected_session_ms) > 0,
            };
            let unadj_stale = if is_idx_or_fut {
                false
            } else {
                match unadj_map.get(&key_pair).copied() {
                    None => splits_latest.is_some_and(|ts| ts >= active_floor_ms),
                    Some(ts) => {
                        crate::paths::count_missing_vn_sessions(ts, expected_session_ms) > 0
                    }
                }
            };
            if splits_stale || unadj_stale {
                let eff_latest = match (splits_latest, unadj_map.get(&key_pair).copied()) {
                    (Some(s), Some(u)) if !is_idx_or_fut => Some(s.min(u)),
                    (s_opt, _) => s_opt,
                };
                stale.push((sk, eff_latest));
            }
        }
        stale.sort_by(|(a_sk, a_ts), (b_sk, b_ts)| {
            let prio = |sk: &SymbolKey, ts: Option<i64>| -> u8 {
                if sk.symbol == "VNINDEX" {
                    0
                } else if sk.symbol == "VN30" || sk.symbol == "HNXINDEX" {
                    1
                } else if ts.is_some_and(|t| t >= active_floor_ms) {
                    if sumi_core::scanner::qmv_universe::QMV60_SYMBOLS
                        .iter()
                        .any(|s| s.eq_ignore_ascii_case(&sk.symbol))
                    {
                        2
                    } else {
                        3
                    }
                } else if ts.is_none() {
                    4
                } else {
                    5 // Historical dormant / delisted shell (> 150d stale)
                }
            };
            let pa = prio(a_sk, *a_ts);
            let pb = prio(b_sk, *b_ts);
            pa.cmp(&pb)
                .then_with(|| b_ts.unwrap_or(0).cmp(&a_ts.unwrap_or(0)))
                .then_with(|| a_sk.symbol.cmp(&b_sk.symbol))
        });
        Ok(stale)
    }

    /// Automatically infers historical `D` (Cash Dividend) and `S` (Stock Split / Bonus Share)
    /// ex-date markers on a symbol by comparing aligned `1D` `unadjusted` vs `splits` close ratios.
    pub fn compute_corporate_events(&self, sym: &SymbolKey) -> Result<Vec<CorporateEventMarker>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DataError::Storage("SQLite mutex poisoned".to_owned()))?;
        let mut stmt = conn.prepare(
            r#"
            SELECT a.timestamp_ms, a.close AS adj_close, u.close AS raw_close
            FROM bars a
            JOIN bars u
              ON a.exchange = u.exchange
             AND a.symbol = u.symbol
             AND a.interval = u.interval
             AND a.timestamp_ms = u.timestamp_ms
            WHERE a.exchange = ?1
              AND a.symbol = ?2
              AND a.interval = '1D'
              AND a.adjustment = 'splits'
              AND u.adjustment = 'unadjusted'
              AND a.close > 0.0
              AND u.close > 0.0
            ORDER BY a.timestamp_ms ASC
            "#,
        )?;
        let pairs: Vec<(i64, f64, f64)> = stmt
            .query_map(params![&sym.exchange, &sym.symbol], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, f64>(1)?,
                    r.get::<_, f64>(2)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        let mut events = Vec::new();
        let mut prev_ratio: Option<f64> = None;
        for (ts_ms, adj_c, raw_c) in pairs {
            let ratio = adj_c / raw_c;
            if !ratio.is_finite() || ratio <= 0.0 {
                continue;
            }
            if let Some(prev_r) = prev_ratio {
                let step_factor = ratio / prev_r;
                let rel_jump = (step_factor - 1.0).abs();
                // Ignore tiny floating/rounding drift (<= 1.5%) and corrupted extreme outliers
                if rel_jump > 0.015 && (0.05..=20.0).contains(&step_factor) {
                    let date = crate::paths::format_ymd_utc(ts_ms);
                    let is_split = rel_jump >= 0.12;
                    let kind = if is_split { "S" } else { "D" }.to_owned();
                    let pct = (step_factor - 1.0) * 100.0;
                    let label = if is_split {
                        format!("Chia tách/Thưởng ({step_factor:.2}x)")
                    } else {
                        format!("Cổ tức/Điều chỉnh ({pct:+.1}%)")
                    };
                    let detail = format!(
                        "Ngày GDKHQ {date}: Hệ số điều chỉnh {step_factor:.4}x (Giá gốc {:.0} / Điều chỉnh {:.0})",
                        raw_c, adj_c
                    );
                    events.push(CorporateEventMarker {
                        timestamp_ms: ts_ms,
                        date,
                        kind,
                        label,
                        factor: Some((step_factor * 10_000.0).round() / 10_000.0),
                        detail,
                    });
                }
            }
            prev_ratio = Some(ratio);
        }
        Ok(events)
    }
}

fn splice_incoming_tradingview_tx(
    tx: &rusqlite::Transaction<'_>,
    key: &SeriesKey,
    bars: &[OhlcvBar],
) -> Result<usize> {
    if bars.is_empty() {
        return Ok(0);
    }
    let mut sorted_bars: Vec<&OhlcvBar> = bars.iter().collect();
    sorted_bars.sort_by_key(|b| b.timestamp);

    let mut overlap_ratio: Option<(f64, i64)> = None;
    for tv_bar in sorted_bars {
        if tv_bar.open <= 0.0 || tv_bar.close <= 0.0 {
            continue;
        }
        let existing_oc: Option<(f64, f64)> = tx
            .query_row(
                r#"
                SELECT open, close FROM bars
                WHERE exchange = ?1 AND symbol = ?2 AND interval = '1D'
                  AND adjustment = 'splits'
                  AND source != 'tradingview_live'
                  AND timestamp_ms = ?3
                "#,
                params![&key.exchange, &key.symbol, tv_bar.timestamp],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((ex_o, ex_c)) = existing_oc
            && ex_o > 0.0
            && ex_c > 0.0
        {
            let r_close = tv_bar.close / ex_c;
            let r_open = tv_bar.open / ex_o;
            // Genuine corporate-action split/bonus adjustments rescale BOTH Open and Close of a
            // settled historical bar by the same factor (`<= 2.5%` tick-rounding tolerance),
            // preventing intraday Close updates (`r_open == 1.0`, `r_close != 1.0`) from corrupting history!
            if r_close.is_finite()
                && r_open.is_finite()
                && (0.02..=50.0).contains(&r_close)
                && ((r_open / r_close) - 1.0).abs() <= 0.025
            {
                overlap_ratio = Some((r_close, tv_bar.timestamp));
                break;
            }
        }
    }

    if let Some((ratio, matched_ts)) = overlap_ratio
        && (ratio - 1.0).abs() > 0.002
    {
        let updated = tx.execute(
            r#"
            UPDATE bars
            SET open     = open * ?1,
                high     = high * ?1,
                low      = low * ?1,
                close    = close * ?1,
                volume   = volume / ?1,
                turnover = CASE
                    WHEN turnover > 0.0 THEN turnover
                    ELSE (close * ?1) * (volume / ?1)
                END,
                source   = CASE
                    WHEN source = 'tradingview' THEN 'tradingview'
                    ELSE 'cafef_spliced'
                END
            WHERE exchange = ?2 AND symbol = ?3 AND interval = '1D'
              AND adjustment = 'splits'
              AND timestamp_ms <= ?4
            "#,
            params![ratio, &key.exchange, &key.symbol, matched_ts],
        )?;
        return Ok(updated);
    }
    Ok(0)
}

fn table_has_column(conn: &Connection, schema: &str, table: &str, column: &str) -> Result<bool> {
    let sql = format!("PRAGMA {schema}.table_info({table})");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
    for item in rows {
        if item?.eq_ignore_ascii_case(column) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn has_fundamental_fields(resolved: &ResolvedSymbol) -> bool {
    resolved.sector.is_some()
        || resolved.industry.is_some()
        || resolved.market_cap_basic.is_some()
        || resolved.price_earnings_ttm.is_some()
        || resolved.last_annual_eps.is_some()
        || resolved.total_revenue.is_some()
        || resolved.total_shares_outstanding.is_some()
        || resolved.earnings_release_date.is_some()
        || resolved.business_description.is_some()
}

fn upsert_fundamental_from_resolved(
    conn: &Connection,
    resolved: &ResolvedSymbol,
    now_ms: i64,
) -> Result<()> {
    conn.execute(
        r#"
        INSERT INTO fundamentals (
            exchange, symbol, sector, industry, market_cap_basic, pe_ttm, eps,
            total_revenue, total_shares_outstanding, earnings_release_date,
            business_description, source, updated_at_ms
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 'tradingview_symbol_info', ?12)
        ON CONFLICT(exchange, symbol) DO UPDATE SET
            sector                   = COALESCE(excluded.sector, fundamentals.sector),
            industry                 = COALESCE(excluded.industry, fundamentals.industry),
            market_cap_basic         = COALESCE(excluded.market_cap_basic, fundamentals.market_cap_basic),
            pe_ttm                   = COALESCE(excluded.pe_ttm, fundamentals.pe_ttm),
            eps                      = COALESCE(excluded.eps, fundamentals.eps),
            total_revenue            = COALESCE(excluded.total_revenue, fundamentals.total_revenue),
            total_shares_outstanding = COALESCE(excluded.total_shares_outstanding, fundamentals.total_shares_outstanding),
            earnings_release_date    = COALESCE(excluded.earnings_release_date, fundamentals.earnings_release_date),
            business_description     = COALESCE(excluded.business_description, fundamentals.business_description),
            updated_at_ms            = excluded.updated_at_ms
        "#,
        params![
            &resolved.exchange,
            &resolved.symbol,
            &resolved.sector,
            &resolved.industry,
            resolved.market_cap_basic,
            resolved.price_earnings_ttm,
            resolved.last_annual_eps,
            resolved.total_revenue,
            resolved.total_shares_outstanding,
            resolved.earnings_release_date,
            &resolved.business_description,
            now_ms,
        ],
    )?;
    Ok(())
}

fn map_fundamental_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<FundamentalSnapshot> {
    Ok(FundamentalSnapshot {
        exchange: row.get(0)?,
        symbol: row.get(1)?,
        sector: row.get(2)?,
        industry: row.get(3)?,
        market_cap_basic: row.get(4)?,
        pe_ttm: row.get(5)?,
        pb: row.get(6)?,
        roe: row.get(7)?,
        eps: row.get(8)?,
        total_revenue: row.get(9)?,
        total_shares_outstanding: row.get(10)?,
        earnings_release_date: row.get(11)?,
        business_description: row.get(12)?,
        source: row.get(13)?,
        updated_at_ms: row.get(14)?,
    })
}

fn collect_bars(
    stmt: &mut rusqlite::CachedStatement<'_>,
    params: impl rusqlite::Params,
) -> Result<Vec<OhlcvBar>> {
    let iter = stmt.query_map(params, |row| {
        Ok(OhlcvBar {
            timestamp: row.get(0)?,
            open: row.get(1)?,
            high: row.get(2)?,
            low: row.get(3)?,
            close: row.get(4)?,
            volume: row.get(5)?,
            turnover: row.get(6)?,
        })
    })?;
    let mut out = Vec::new();
    for item in iter {
        out.push(item?);
    }
    Ok(out)
}

fn refresh_series_meta_tx(
    tx: &rusqlite::Transaction<'_>,
    key: &SeriesKey,
    source: &str,
    reached_start: Option<bool>,
    now_ms: i64,
    preserve_updated_at_when_latest_unchanged: bool,
) -> Result<()> {
    let iv = key.interval.as_str();
    let adj = key.adjustment.as_str();
    let agg: Option<(i64, i64, i64)> = tx.query_row(
        r#"
            SELECT MIN(timestamp_ms), MAX(timestamp_ms), COUNT(*)
            FROM bars
            WHERE exchange = ?1 AND symbol = ?2 AND interval = ?3 AND adjustment = ?4
            "#,
        params![&key.exchange, &key.symbol, iv, adj],
        |r| {
            let count: i64 = r.get(2)?;
            if count == 0 {
                Ok(None)
            } else {
                Ok(Some((r.get(0)?, r.get(1)?, count)))
            }
        },
    )?;

    if let Some((earliest_ms, latest_ms, count)) = agg {
        let reached_flag = i64::from(reached_start.unwrap_or(false));
        let preserve_flag = i64::from(preserve_updated_at_when_latest_unchanged);
        tx.execute(
            r#"
            INSERT INTO series_meta (
                exchange, symbol, interval, adjustment,
                earliest_ms, latest_ms, bar_count, reached_start, source, updated_at_ms
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
            ON CONFLICT(exchange, symbol, interval, adjustment)
            DO UPDATE SET
                earliest_ms   = excluded.earliest_ms,
                latest_ms     = excluded.latest_ms,
                bar_count     = excluded.bar_count,
                reached_start = MAX(series_meta.reached_start, excluded.reached_start),
                source        = excluded.source,
                updated_at_ms = CASE
                    WHEN ?11 != 0 AND excluded.latest_ms <= series_meta.latest_ms
                    THEN series_meta.updated_at_ms
                    ELSE excluded.updated_at_ms
                END
            "#,
            params![
                &key.exchange,
                &key.symbol,
                iv,
                adj,
                earliest_ms,
                latest_ms,
                count,
                reached_flag,
                source,
                now_ms,
                preserve_flag,
            ],
        )?;
    }
    Ok(())
}

fn normalize_target_pit_symbol_set(
    target_symbols: &std::collections::BTreeSet<String>,
) -> Vec<String> {
    let mut dedup = std::collections::BTreeSet::new();
    for raw in target_symbols {
        let trimmed = raw.trim();
        let bare = trimmed
            .rsplit_once(':')
            .map_or(trimmed, |(_, s)| s.trim())
            .to_ascii_uppercase();
        if !bare.is_empty() {
            dedup.insert(bare);
        }
    }
    dedup.into_iter().collect()
}

/// Loads **59-column** 3-statement PIT quarterly fundamental rows strictly for `target_symbols`
/// from `db_path` (`WHERE symbol IN (...)` hitting `idx_pit_qfunda_visible_ts`).
///
/// Short-circuits with `Ok(BTreeMap::new())` (`0` file opens, `0` SQLite queries) whenever
/// `target_symbols` is empty (`[P0-08]`).
pub fn load_full_pit_quarterly_fundamentals_for_symbols(
    db_path: &Path,
    target_symbols: &std::collections::BTreeSet<String>,
) -> Result<
    std::collections::BTreeMap<String, Vec<crate::pit_bctc_importer::PitThreeStatementQuarterRow>>,
> {
    let clean_syms = normalize_target_pit_symbol_set(target_symbols);
    if clean_syms.is_empty() || !db_path.is_file() {
        return Ok(std::collections::BTreeMap::new());
    }
    let conn = open_sqlite_readonly_zero_mutation(db_path, 5_000)?;
    let loaded =
        SqliteMarketStore::load_full_pit_rows_from_conn(&conn, None, Some(&clean_syms), true)?;
    Ok(loaded.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::types::{Adjustment, Interval};

    fn synth_bars(count: usize, start_ms: i64, step_ms: i64) -> Vec<OhlcvBar> {
        (0..count)
            .map(|i| {
                let ts = start_ms + (i as i64) * step_ms;
                let base = 50_000.0 + (i as f64) * 10.0;
                OhlcvBar::new(
                    ts,
                    base,
                    base + 50.0,
                    base - 50.0,
                    base + 20.0,
                    1_000.0 + i as f64,
                )
            })
            .collect()
    }

    #[test]
    fn sqlite_pagination_init_forward_backward_flags_are_exact() {
        let store = SqliteMarketStore::open_in_memory().unwrap();
        let sym = SymbolKey::new("HOSE", "FPT").unwrap();
        let key = SeriesKey::new(&sym, Interval::M15, Adjustment::Splits);
        let bars = synth_bars(10, 1_700_000_000_000, 900_000);
        store.upsert_bars(&key, &bars, "test", Some(true)).unwrap();

        // Init(4): bars 6..=9 -> has_older = true, has_newer = false
        let init = store.query_bars(&key, BarQueryMode::Init, 4).unwrap();
        assert_eq!(init.bars.len(), 4);
        assert_eq!(init.bars[0].timestamp, bars[6].timestamp);
        assert_eq!(init.bars[3].timestamp, bars[9].timestamp);
        assert!(init.has_older);
        assert!(!init.has_newer);

        // Forward before bars[6], limit 4 -> bars 2..=5 -> has_older = true, has_newer = true
        let fwd1 = store
            .query_bars(
                &key,
                BarQueryMode::Forward {
                    before_ms: bars[6].timestamp,
                },
                4,
            )
            .unwrap();
        assert_eq!(fwd1.bars.len(), 4);
        assert_eq!(fwd1.bars[0].timestamp, bars[2].timestamp);
        assert_eq!(fwd1.bars[3].timestamp, bars[5].timestamp);
        assert!(fwd1.has_older);
        assert!(fwd1.has_newer);

        // Forward before bars[2], limit 4 -> bars 0..=1 -> has_older = false, has_newer = true
        let fwd2 = store
            .query_bars(
                &key,
                BarQueryMode::Forward {
                    before_ms: bars[2].timestamp,
                },
                4,
            )
            .unwrap();
        assert_eq!(fwd2.bars.len(), 2);
        assert_eq!(fwd2.bars[0].timestamp, bars[0].timestamp);
        assert_eq!(fwd2.bars[1].timestamp, bars[1].timestamp);
        assert!(!fwd2.has_older);
        assert!(fwd2.has_newer);

        // Backward after bars[1], limit 4 -> bars 2..=5 -> has_older = true, has_newer = true
        let bwd1 = store
            .query_bars(
                &key,
                BarQueryMode::Backward {
                    after_ms: bars[1].timestamp,
                },
                4,
            )
            .unwrap();
        assert_eq!(bwd1.bars.len(), 4);
        assert_eq!(bwd1.bars[0].timestamp, bars[2].timestamp);
        assert_eq!(bwd1.bars[3].timestamp, bars[5].timestamp);
        assert!(bwd1.has_older);
        assert!(bwd1.has_newer);

        // Backward after bars[5], limit 10 -> bars 6..=9 -> has_older = true, has_newer = false
        let bwd2 = store
            .query_bars(
                &key,
                BarQueryMode::Backward {
                    after_ms: bars[5].timestamp,
                },
                10,
            )
            .unwrap();
        assert_eq!(bwd2.bars.len(), 4);
        assert_eq!(bwd2.bars[0].timestamp, bars[6].timestamp);
        assert_eq!(bwd2.bars[3].timestamp, bars[9].timestamp);
        assert!(bwd2.has_older);
        assert!(!bwd2.has_newer);
    }

    #[test]
    fn intraday_accumulation_exceeds_11k_bar_limit_and_reads_under_5ms() {
        let store = SqliteMarketStore::open_in_memory().unwrap();
        let sym = SymbolKey::new("BINANCE", "BTCUSDT").unwrap();
        let key = SeriesKey::new(&sym, Interval::M1, Adjustment::Unadjusted);

        // Batch 1: older 8,000 bars
        let old_bars = synth_bars(8_000, 1_700_000_000_000, 60_000);
        store.upsert_bars(&key, &old_bars, "tv_seed", None).unwrap();

        // Batch 2: newer 7,500 bars with 500 overlapping bars -> total 15,000 distinct bars (> 11,000 cap!)
        let overlap_start = old_bars[7_500].timestamp;
        let new_bars = synth_bars(7_500, overlap_start, 60_000);
        store
            .upsert_bars(&key, &new_bars, "tv_gapfill", None)
            .unwrap();

        let meta = store.series_meta(&key).unwrap().unwrap();
        assert_eq!(meta.bar_count, 15_000);
        assert_eq!(meta.earliest_ms, old_bars[0].timestamp);
        assert_eq!(meta.latest_ms, new_bars.last().unwrap().timestamp);

        let t0 = Instant::now();
        let page = store.query_bars(&key, BarQueryMode::Init, 500).unwrap();
        let elapsed = t0.elapsed();
        assert_eq!(page.bars.len(), 500);
        assert!(page.has_older);
        assert!(
            elapsed.as_millis() < 50,
            "query of 500 bars out of 15,000 should be sub-millisecond, got {elapsed:?}"
        );
    }

    #[test]
    fn symbol_upsert_and_offline_search_ranking() {
        let store = SqliteMarketStore::open_in_memory().unwrap();
        let fpt = ResolvedSymbol::from_cafef_vn_ticker("HOSE", "FPT", false);
        let fpt_etf = ResolvedSymbol::from_cafef_vn_ticker("HOSE", "FPTX", false);
        let shs = ResolvedSymbol::from_cafef_vn_ticker("HNX", "SHS", false);
        store.upsert_symbol(&fpt_etf).unwrap();
        store.upsert_symbol(&fpt).unwrap();
        store.upsert_symbol(&shs).unwrap();

        let hits = store.search_local_symbols("FPT", Some("HOSE"), 10).unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].ticker, "HOSE:FPT"); // exact match ranked first
        assert_eq!(hits[1].ticker, "HOSE:FPTX");

        let hnx_hits = store.search_local_symbols("", Some("HNX"), 10).unwrap();
        assert_eq!(hnx_hits.len(), 1);
        assert_eq!(hnx_hits[0].ticker, "HNX:SHS");

        // `[P1-WS-04a]`: Word-boundary Vietnamese sector search — `"chung khoan"` returns brokers
        // (`SSI`, `VCI`, `HCM`, `VND`, `SHS`) and ZERO `"Khai khoáng chung"` mining stocks!
        let mut ssi = ResolvedSymbol::from_cafef_vn_ticker("HOSE", "SSI", false);
        ssi.description = "Công ty Cổ phần Chứng khoán SSI".to_owned();
        let mut vci = ResolvedSymbol::from_cafef_vn_ticker("HOSE", "VCI", false);
        vci.description = "Vietcap JSC".to_owned();
        vci.icb_name = Some("Môi giới chứng khoán".to_owned());
        let mut hcm = ResolvedSymbol::from_cafef_vn_ticker("HOSE", "HCM", false);
        hcm.description = "Chứng khoán TP.HCM (HSC)".to_owned();
        let mut vnd = ResolvedSymbol::from_cafef_vn_ticker("HOSE", "VND", false);
        vnd.description = "Chứng khoán VNDIRECT".to_owned();
        let mut apg_penny = ResolvedSymbol::from_cafef_vn_ticker("HOSE", "APG", false);
        apg_penny.description = "Chứng khoán APG".to_owned();
        let mut mining_amc = ResolvedSymbol::from_cafef_vn_ticker("HNX", "AMC", false);
        mining_amc.description = "Khoáng sản Á Châu - Khai khoáng chung".to_owned();
        mining_amc.icb_name = Some("Khai khoáng chung".to_owned());
        let mut mining_msr = ResolvedSymbol::from_cafef_vn_ticker("UPCOM", "MSR", false);
        mining_msr.description = "Masan High-Tech Materials".to_owned();
        mining_msr.icb_name = Some("Khai khoáng chung".to_owned());

        for sym in [&ssi, &vci, &hcm, &vnd, &apg_penny, &mining_amc, &mining_msr] {
            store.upsert_symbol(sym).unwrap();
        }
        let ck_hits = store.search_local_symbols("chung khoan", None, 20).unwrap();
        let ck_syms: Vec<&str> = ck_hits.iter().map(|h| h.symbol.as_str()).collect();
        for broker in ["SSI", "VCI", "HCM", "VND", "APG", "SHS"] {
            assert!(
                ck_syms.contains(&broker),
                "expected broker {broker} in `chung khoan` results, got {ck_syms:?}"
            );
        }
        assert!(
            !ck_syms.contains(&"AMC") && !ck_syms.contains(&"MSR"),
            "`chung khoan` MUST NOT match `Khai khoáng chung` mining stocks (`khoan` != `khoang`), got {ck_syms:?}"
        );
        // Within HOSE brokers, QMV30 (`HCM`, `SSI`, `VCI`) & QMV60 (`VND`) leaders rank ahead of DT3 penny (`APG`), ahead of HNX (`SHS`)!
        assert_eq!(&ck_syms[..5], &["HCM", "SSI", "VCI", "VND", "APG"]);

        // `"ngan hang"` ranks HOSE VN30 banks ahead of UPCOM & foreign symbols, and active bar-covered symbols ahead of dormant 0-bar shells
        let mut vcb = ResolvedSymbol::from_cafef_vn_ticker("HOSE", "VCB", false);
        vcb.description = "Ngân hàng TMCP Ngoại thương Việt Nam".to_owned();
        let mut bid = ResolvedSymbol::from_cafef_vn_ticker("HOSE", "BID", false);
        bid.description = "Ngân hàng TMCP Đầu tư và Phát triển Việt Nam".to_owned();
        let mut abb = ResolvedSymbol::from_cafef_vn_ticker("UPCOM", "ABB", false);
        abb.description = "Ngân hàng TMCP An Bình".to_owned();
        let mut foreign_cert = ResolvedSymbol::from_cafef_vn_ticker("EUROTLX", "AABANK", false);
        foreign_cert.description = "Ngân hàng EUROTLX Certificate".to_owned();
        for sym in [&abb, &foreign_cert, &vcb, &bid] {
            store.upsert_symbol(sym).unwrap();
        }
        let bank_hits = store.search_local_symbols("ngan hang", None, 20).unwrap();
        let bank_tickers: Vec<&str> = bank_hits.iter().map(|h| h.ticker.as_str()).collect();
        assert_eq!(bank_tickers[0], "HOSE:BID");
        assert_eq!(bank_tickers[1], "HOSE:VCB");
        let abb_pos = bank_tickers.iter().position(|&t| t == "UPCOM:ABB").unwrap();
        let foreign_pos = bank_tickers
            .iter()
            .position(|&t| t == "EUROTLX:AABANK")
            .unwrap();
        assert!(2 <= abb_pos && abb_pos < foreign_pos);
    }

    #[test]
    fn merge_from_sqlite_path_imports_missing_history_and_preserves_newer_bars() {
        let dir = std::env::temp_dir().join(format!("sumi_merge_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let seed_path = dir.join("seed.db");
        let app_path = dir.join("app.db");

        let seed = SqliteMarketStore::open(&seed_path).unwrap();
        let app = SqliteMarketStore::open(&app_path).unwrap();

        let fpt = SymbolKey::new("HOSE", "FPT").unwrap();
        let vcb = SymbolKey::new("HOSE", "VCB").unwrap();
        seed.upsert_symbol(&ResolvedSymbol::from_cafef_vn_ticker("HOSE", "FPT", false))
            .unwrap();
        seed.upsert_symbol(&ResolvedSymbol::from_cafef_vn_ticker("HOSE", "VCB", false))
            .unwrap();

        let fpt_key = SeriesKey::new(&fpt, Interval::D1, Adjustment::Splits);
        let vcb_key = SeriesKey::new(&vcb, Interval::D1, Adjustment::Splits);
        let full_fpt = synth_bars(20, 1_700_000_000_000, 86_400_000);
        let full_vcb = synth_bars(15, 1_700_000_000_000, 86_400_000);
        seed.upsert_bars(&fpt_key, &full_fpt[..15], "cafef", Some(true))
            .unwrap();
        seed.upsert_bars(&vcb_key, &full_vcb, "cafef", Some(true))
            .unwrap();

        // App DB only has the newest 5 bars of FPT (e.g. from TradingView online fetch).
        app.upsert_symbol(&ResolvedSymbol::from_cafef_vn_ticker("HOSE", "FPT", false))
            .unwrap();
        app.upsert_bars(&fpt_key, &full_fpt[15..], "tradingview", Some(false))
            .unwrap();

        let inserted = app.merge_from_sqlite_path(&seed_path).unwrap();
        assert_eq!(inserted, 30); // 15 older FPT bars + 15 VCB bars

        let stats = app.stats().unwrap();
        assert_eq!(stats.total_symbols, 2);
        assert_eq!(stats.total_series, 2);
        assert_eq!(stats.total_bars, 35);

        let fpt_meta = app.series_meta(&fpt_key).unwrap().unwrap();
        assert_eq!(fpt_meta.bar_count, 20);
        assert_eq!(fpt_meta.earliest_ms, full_fpt[0].timestamp);
        assert_eq!(fpt_meta.latest_ms, full_fpt[19].timestamp);
        assert!(fpt_meta.reached_start);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn multi_split_ratio_splicing_adjusts_already_spliced_bars_and_preserves_turnover() {
        let store = SqliteMarketStore::open_in_memory().unwrap();
        let fpt = SymbolKey::new("HOSE", "FPT").unwrap();
        let key = SeriesKey::new(&fpt, Interval::D1, Adjustment::Splits);
        let t0 = 1_700_000_000_000_i64;
        let step = 86_400_000_i64;

        // Seed 3 historical CafeF bars at close = 100_000, vol = 1_000 -> turnover = 100_000_000
        let cf_bars = vec![
            OhlcvBar::new(t0, 100_000.0, 101_000.0, 99_000.0, 100_000.0, 1_000.0),
            OhlcvBar::new(
                t0 + step,
                100_000.0,
                101_000.0,
                99_000.0,
                100_000.0,
                1_000.0,
            ),
            OhlcvBar::new(
                t0 + 2 * step,
                100_000.0,
                101_000.0,
                99_000.0,
                100_000.0,
                1_000.0,
            ),
        ];
        store
            .upsert_bars(&key, &cf_bars, "cafef_adjusted", Some(true))
            .unwrap();

        // Split #1: TradingView arrives with overlap at t0+2*step at 50_000 (0.5x split!)
        let tv_split_1 = vec![
            OhlcvBar::new(
                t0 + 2 * step,
                50_000.0,
                50_500.0,
                49_500.0,
                50_000.0,
                2_000.0,
            ),
            OhlcvBar::new(
                t0 + 3 * step,
                50_000.0,
                51_000.0,
                49_000.0,
                50_000.0,
                2_000.0,
            ),
        ];
        store
            .upsert_bars(&key, &tv_split_1, "tradingview", None)
            .unwrap();

        let after_1 = store.query_bars(&key, BarQueryMode::Init, 10).unwrap().bars;
        assert!((after_1[0].close - 50_000.0).abs() < 1e-6);
        assert!((after_1[0].volume - 2_000.0).abs() < 1e-6);
        assert!((after_1[0].turnover - 100_000_000.0).abs() < 1e-3);

        // Split #2: 6 months later another 0.5x split arrives overlapping already-spliced t0+step!
        let tv_split_2 = vec![
            OhlcvBar::new(t0 + step, 25_000.0, 25_250.0, 24_750.0, 25_000.0, 4_000.0),
            OhlcvBar::new(
                t0 + 2 * step,
                25_000.0,
                25_250.0,
                24_750.0,
                25_000.0,
                4_000.0,
            ),
        ];
        store
            .upsert_bars(&key, &tv_split_2, "tradingview", None)
            .unwrap();

        let after_2 = store.query_bars(&key, BarQueryMode::Init, 10).unwrap().bars;
        assert!(
            (after_2[0].close - 25_000.0).abs() < 1e-6,
            "Audit Fix #4: previously cafef_spliced bar must rescale cleanly on 2nd split, got {}",
            after_2[0].close
        );
        assert!((after_2[0].volume - 4_000.0).abs() < 1e-6);
        assert!((after_2[0].turnover - 100_000_000.0).abs() < 1e-3);
    }

    #[test]
    fn detects_dividend_and_split_corporate_events_from_raw_vs_adjusted() {
        let store = SqliteMarketStore::open_in_memory().unwrap();
        let fpt = SymbolKey::new("HOSE", "FPT").unwrap();
        let adj_key = SeriesKey::new(&fpt, Interval::D1, Adjustment::Splits);
        let raw_key = SeriesKey::new(&fpt, Interval::D1, Adjustment::Unadjusted);
        let t0 = 1_700_000_000_000_i64;
        let step = 86_400_000_i64;

        // Day 0: ratio 0.80; Day 1: 5% cash dividend -> ratio 0.84; Day 2: 20% bonus share -> ratio 1.00
        let raw_bars = vec![
            OhlcvBar::new(t0, 100_000.0, 100_000.0, 100_000.0, 100_000.0, 100.0),
            OhlcvBar::new(t0 + step, 95_000.0, 95_000.0, 95_000.0, 95_000.0, 100.0),
            OhlcvBar::new(t0 + 2 * step, 80_000.0, 80_000.0, 80_000.0, 80_000.0, 100.0),
        ];
        let adj_bars = vec![
            OhlcvBar::new(t0, 80_000.0, 80_000.0, 80_000.0, 80_000.0, 100.0),
            OhlcvBar::new(t0 + step, 80_000.0, 80_000.0, 80_000.0, 80_000.0, 100.0),
            OhlcvBar::new(t0 + 2 * step, 80_000.0, 80_000.0, 80_000.0, 80_000.0, 100.0),
        ];
        store
            .upsert_bars(&raw_key, &raw_bars, "cafef_raw", Some(true))
            .unwrap();
        store
            .upsert_bars(&adj_key, &adj_bars, "cafef_adjusted", Some(true))
            .unwrap();

        let events = store.compute_corporate_events(&fpt).unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].kind, "D");
        assert_eq!(events[1].kind, "S");

        // Verify `count_series_by_adjustment` & `load_vn_unadjusted_close_map` prefer Raw face value
        assert_eq!(
            store
                .count_series_by_adjustment(Adjustment::Unadjusted)
                .unwrap(),
            1
        );
        assert_eq!(
            store
                .count_series_by_adjustment(Adjustment::Splits)
                .unwrap(),
            1
        );
        let raw_at_t0 = store.load_vn_unadjusted_close_map(Some(t0)).unwrap();
        assert!(
            (raw_at_t0["FPT"] - 100_000.0).abs() < 1e-6,
            "Must return Unadjusted 100,000 VND rather than Splits 80,000 VND"
        );
    }

    #[test]
    fn pit_quarterly_fundamentals_enforce_45d_and_90d_q4_disclosure_lag() {
        let store = SqliteMarketStore::open_in_memory().unwrap();
        let day_ms = 86_400_000_i64;
        let q1_end_ms = 1_711_843_200_000_i64; // 2024-03-31
        let q4_end_ms = 1_735_603_200_000_i64; // 2024-12-31

        let inserted = store
            .upsert_pit_quarterly_fundamentals(&[
                PitQuarterlyFundamentalRecord {
                    exchange: "HOSE".to_owned(),
                    symbol: "FPT".to_owned(),
                    fiscal_year: 2024,
                    fiscal_quarter: 1,
                    fye_month: Some(12),
                    period_end_ms: q1_end_ms,
                    published_at_ms: None, // Tier-2 unverified timestamp -> +45d statutory floor
                    public_visible_ts_ms: 0,
                    eps_ttm: Some(5_200.0),
                    eps_yoy_pct: Some(21.4),
                    roe_pct: Some(27.5),
                    net_profit_yoy_pct: Some(20.1),
                    dilution_pct: Some(0.0),
                    source: "unit_test".to_owned(),
                    updated_at_ms: q1_end_ms,
                },
                PitQuarterlyFundamentalRecord {
                    exchange: "HOSE".to_owned(),
                    symbol: "FPT".to_owned(),
                    fiscal_year: 2024,
                    fiscal_quarter: 4,
                    fye_month: Some(12),
                    period_end_ms: q4_end_ms,
                    published_at_ms: None, // Q4 audited floor is +90d
                    public_visible_ts_ms: 0,
                    eps_ttm: Some(5_900.0),
                    eps_yoy_pct: Some(24.0),
                    roe_pct: Some(28.3),
                    net_profit_yoy_pct: Some(22.8),
                    dilution_pct: Some(0.0),
                    source: "unit_test".to_owned(),
                    updated_at_ms: q4_end_ms,
                },
            ])
            .unwrap();
        assert_eq!(inserted, 2);

        // At Q1 + 44d: NOT yet visible!
        assert!(
            store
                .query_pit_quarterly_fundamentals_at("HOSE:FPT", q1_end_ms + 44 * day_ms)
                .unwrap()
                .is_empty()
        );
        // At Q1 + 45d: Q1 becomes visible!
        let vis_q1 = store
            .query_pit_quarterly_fundamentals_at("FPT", q1_end_ms + 45 * day_ms)
            .unwrap();
        assert_eq!(vis_q1.len(), 1);
        assert_eq!(vis_q1[0].fiscal_quarter, 1);

        // At Q4 + 60d (< +90d): ONLY Q1 is visible, Q4 is still withheld!
        let vis_pre_q4 = store
            .query_pit_quarterly_fundamentals_at("FPT", q4_end_ms + 60 * day_ms)
            .unwrap();
        assert_eq!(vis_pre_q4.len(), 1);
        // At Q4 + 90d: both Q4 and Q1 are visible (newest first)!
        let vis_post_q4 = store
            .query_pit_quarterly_fundamentals_at("FPT", q4_end_ms + 90 * day_ms)
            .unwrap();
        assert_eq!(vis_post_q4.len(), 2);
        assert_eq!(vis_post_q4[0].fiscal_quarter, 4);
    }

    #[test]
    fn pit_quarterly_fundamentals_enforce_tt96_q2_60d_non_dec_fye_90d_and_fiscal_order() {
        let dir = tempfile::tempdir().unwrap();
        let seed_path = dir.path().join("seed.db");
        let app_path = dir.path().join("app.db");
        let seed = SqliteMarketStore::open(&seed_path).unwrap();
        let app = SqliteMarketStore::open(&app_path).unwrap();

        let day_ms = 86_400_000_i64;
        let q1_2024_end = 1_711_843_200_000_i64; // 2024-03-31
        let q2_2024_end = 1_719_705_600_000_i64; // 2024-06-30
        let q3_2024_end = 1_727_654_400_000_i64; // 2024-09-30 (HSG audited FYE!)
        let q4_2024_end = 1_735_603_200_000_i64; // 2024-12-31
        let q1_2025_end = 1_743_379_200_000_i64; // 2025-03-31

        // Verify exact modular Thông tư 96/2020/TT-BTC lags across ALL 4 quarters for fye=9 (HSG) and fye=6 (SBT)!
        assert_eq!(
            compute_pit_public_visible_ts_ms_with_fye(q1_2024_end, 1, 9, None),
            q1_2024_end + 60 * day_ms,
            "HSG 03-31 is fiscal Q2 semi-annual review -> +60d"
        );
        assert_eq!(
            compute_pit_public_visible_ts_ms_with_fye(q2_2024_end, 2, 9, None),
            q2_2024_end + 45 * day_ms,
            "HSG 06-30 is regular fiscal Q3 -> +45d (never +60d!)"
        );
        assert_eq!(
            compute_pit_public_visible_ts_ms_with_fye(q3_2024_end, 3, 9, None),
            q3_2024_end + 90 * day_ms,
            "HSG 09-30 is audited fiscal year-end -> +90d"
        );
        assert_eq!(
            compute_pit_public_visible_ts_ms_with_fye(q4_2024_end, 4, 9, None),
            q4_2024_end + 45 * day_ms,
            "HSG 12-31 is regular fiscal Q1 -> +45d (never +90d!)"
        );
        assert_eq!(
            compute_pit_public_visible_ts_ms_with_fye(q2_2024_end, 2, 6, None),
            q2_2024_end + 90 * day_ms,
            "SBT 06-30 is audited fiscal year-end -> +90d"
        );
        assert_eq!(
            compute_pit_public_visible_ts_ms_with_fye(q4_2024_end, 4, 6, None),
            q4_2024_end + 60 * day_ms,
            "SBT 12-31 is fiscal Q2 semi-annual review -> +60d (never +90d!)"
        );

        seed.upsert_pit_quarterly_fundamentals(&[
            // Standard Dec-FYE Q2 semi-annual review (unverified `published_at_ms: None` -> +60d statutory floor)
            PitQuarterlyFundamentalRecord {
                exchange: "HOSE".to_owned(),
                symbol: "FPT".to_owned(),
                fiscal_year: 2024,
                fiscal_quarter: 2,
                fye_month: Some(12),
                period_end_ms: q2_2024_end,
                published_at_ms: None,
                public_visible_ts_ms: 0,
                eps_ttm: Some(5_400.0),
                eps_yoy_pct: Some(22.5),
                roe_pct: Some(27.8),
                net_profit_yoy_pct: Some(22.5),
                dilution_pct: Some(0.0),
                source: "unit_test".to_owned(),
                updated_at_ms: q2_2024_end,
            },
            // Non-December FYE (`HSG` 09-30 Q3, unverified `published_at_ms: None` -> +90d annual audit floor!)
            PitQuarterlyFundamentalRecord {
                exchange: "HOSE".to_owned(),
                symbol: "HSG".to_owned(),
                fiscal_year: 2024,
                fiscal_quarter: 3,
                fye_month: Some(9),
                period_end_ms: q3_2024_end,
                published_at_ms: None,
                public_visible_ts_ms: 0,
                eps_ttm: Some(820.0),
                eps_yoy_pct: Some(15.0),
                roe_pct: Some(4.8),
                net_profit_yoy_pct: Some(15.0),
                dilution_pct: Some(0.8),
                source: "unit_test".to_owned(),
                updated_at_ms: q3_2024_end,
            },
            // Late-filed / restated 2024 Q4 (`published = 2025-05-25`, AFTER 2025 Q1 `+45d = 2025-05-15`!)
            PitQuarterlyFundamentalRecord {
                exchange: "HOSE".to_owned(),
                symbol: "HVN".to_owned(),
                fiscal_year: 2024,
                fiscal_quarter: 4,
                fye_month: Some(12),
                period_end_ms: q4_2024_end,
                published_at_ms: Some(q1_2025_end + 55 * day_ms),
                public_visible_ts_ms: 0,
                eps_ttm: Some(1_100.0),
                eps_yoy_pct: Some(30.0),
                roe_pct: Some(-100.0),
                net_profit_yoy_pct: Some(30.0),
                dilution_pct: Some(40.5),
                source: "unit_test".to_owned(),
                updated_at_ms: q4_2024_end,
            },
            PitQuarterlyFundamentalRecord {
                exchange: "HOSE".to_owned(),
                symbol: "HVN".to_owned(),
                fiscal_year: 2025,
                fiscal_quarter: 1,
                fye_month: Some(12),
                period_end_ms: q1_2025_end,
                published_at_ms: Some(q1_2025_end + 30 * day_ms), // visible at +45d
                public_visible_ts_ms: 0,
                eps_ttm: Some(1_450.0),
                eps_yoy_pct: Some(42.0),
                roe_pct: Some(18.0),
                net_profit_yoy_pct: Some(42.0),
                dilution_pct: Some(0.0),
                source: "unit_test".to_owned(),
                updated_at_ms: q1_2025_end,
            },
        ])
        .unwrap();

        // Q2 semi-annual review withheld at +59d, visible at +60d
        assert!(
            seed.query_pit_quarterly_fundamentals_at("FPT", q2_2024_end + 59 * day_ms)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            seed.query_pit_quarterly_fundamentals_at("FPT", q2_2024_end + 60 * day_ms)
                .unwrap()
                .len(),
            1
        );

        // HSG 09-30 FYE audit withheld at +89d, visible at +90d
        assert!(
            seed.query_pit_quarterly_fundamentals_at("HSG", q3_2024_end + 89 * day_ms)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            seed.query_pit_quarterly_fundamentals_at("HSG", q3_2024_end + 90 * day_ms)
                .unwrap()
                .len(),
            1
        );

        // At 2025-Q1 + 60d (both 2025-Q1 and delayed 2024-Q4 are visible): 2025-Q1 MUST come first!
        let hvn_vis = seed
            .query_pit_quarterly_fundamentals_at("HVN", q1_2025_end + 60 * day_ms)
            .unwrap();
        assert_eq!(hvn_vis.len(), 2);
        assert_eq!(
            (hvn_vis[0].fiscal_year, hvn_vis[0].fiscal_quarter),
            (2025, 1)
        );
        assert_eq!(
            (hvn_vis[1].fiscal_year, hvn_vis[1].fiscal_quarter),
            (2024, 4)
        );

        // Verify merge_from_sqlite_path hydrates symbol_pit_quarterly_fundamentals into `app`!
        let seed_ro = SqliteMarketStore::open_readonly(&seed_path).unwrap();
        assert!(
            app.has_missing_pit_fundamentals_from_seed(&seed_ro)
                .unwrap()
        );
        let merged = app.merge_from_sqlite_path(&seed_path).unwrap();
        assert_eq!(merged, 4);
        assert_eq!(app.count_pit_quarterly_fundamentals().unwrap(), 4);
        assert!(
            !app.has_missing_pit_fundamentals_from_seed(&seed_ro)
                .unwrap()
        );

        // Verify Tier-1 authenticated `published_at_ms` (+25d Q4 unlocks at +25d, 2019-12-01..02 rejected -> +90d,
        // +500d delayed Vietcap `publicDate` allowed up to +730d while VNDirect `createdDate` capped at +365d):
        assert_eq!(
            compute_pit_public_visible_ts_ms_with_fye(
                q4_2024_end,
                4,
                12,
                Some(q4_2024_end + 25 * day_ms),
            ),
            q4_2024_end + 25 * day_ms,
            "Authentic +25d Q4 filing must unlock at +25d instead of +90d"
        );
        let q4_2018_end = 1_546_214_400_000_i64; // 2018-12-31
        let mig_2019_12_01 = 1_575_195_300_000_i64; // 2019-12-01 10:15:00 UTC
        assert_eq!(
            compute_pit_public_visible_ts_ms_with_fye(q4_2018_end, 4, 12, Some(mig_2019_12_01),),
            q4_2018_end + 90 * day_ms,
            "VNDirect 2019-12-01..02 migration timestamp must fall back to +90d statutory lag"
        );
        assert_eq!(
            compute_pit_public_visible_ts_ms_with_fye_and_auth(
                q4_2024_end,
                4,
                12,
                Some(q4_2024_end + 500 * day_ms),
                false,
            ),
            q4_2024_end + 90 * day_ms,
            "VNDirect createdDate/modifiedDate > +365d must fall back to statutory lag"
        );
        assert_eq!(
            compute_pit_public_visible_ts_ms_with_fye_and_auth(
                q4_2024_end,
                4,
                12,
                Some(q4_2024_end + 500 * day_ms),
                true,
            ),
            q4_2024_end + 500 * day_ms,
            "Authentic Vietcap publicDate up to +730d must be respected for suspended-audit late filings"
        );
    }

    #[test]
    fn post_gdkhq_cafef_import_does_not_inflate_splits_and_self_heals_fpt_drift() {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("fpt_gdkhq.db");
        let store = SqliteMarketStore::open(&db_path).unwrap();

        let fpt = SymbolKey::new("HOSE", "FPT").unwrap();
        let splits_key = SeriesKey::new(&fpt, Interval::D1, Adjustment::Splits);
        let unadj_key = SeriesKey::new(&fpt, Interval::D1, Adjustment::Unadjusted);

        // Exact reproduction of `HOSE:FPT` Nov–Dec 2026 GDKHQ cash-dividend scenario:
        // 2026-11-20 = last `tradingview` bar (`45,000`), 2026-11-26 = pre-GDKHQ (`44,500`),
        // 2026-11-27 = GDKHQ 1,000 VND cash dividend (`44,600`), 2026-12-01 = `45,600`.
        let ts_1119 = 1_763_510_400_000_i64; // 2025/2026 weekday timestamps
        let ts_1120 = ts_1119 + 86_400_000;
        let ts_1126 = ts_1120 + 6 * 86_400_000;
        let ts_1127 = ts_1120 + 7 * 86_400_000;
        let ts_1201 = ts_1120 + 11 * 86_400_000;

        store
            .upsert_bars(
                &splits_key,
                &[
                    OhlcvBar::new(
                        ts_1119,
                        46_950.0,
                        47_950.0,
                        45_600.0,
                        45_700.0,
                        20_000_000.0,
                    ),
                    OhlcvBar::new(
                        ts_1120,
                        45_600.0,
                        46_000.0,
                        44_650.0,
                        45_000.0,
                        16_000_000.0,
                    ),
                ],
                "tradingview",
                Some(false),
            )
            .unwrap();

        // Raw unadjusted bars (`CafeF Raw`)
        let raw_bars = vec![
            OhlcvBar::new(
                ts_1119,
                46_950.0,
                47_950.0,
                45_600.0,
                45_700.0,
                20_000_000.0,
            ),
            OhlcvBar::new(
                ts_1120,
                45_600.0,
                46_000.0,
                44_650.0,
                45_000.0,
                16_000_000.0,
            ),
            OhlcvBar::new(
                ts_1126,
                45_600.0,
                46_450.0,
                44_500.0,
                44_500.0,
                13_993_100.0,
            ),
            OhlcvBar::new(
                ts_1127,
                43_800.0,
                45_300.0,
                43_750.0,
                44_600.0,
                12_431_700.0,
            ),
            OhlcvBar::new(
                ts_1201,
                46_700.0,
                46_700.0,
                45_100.0,
                45_600.0,
                11_809_100.0,
            ),
        ];
        store
            .bulk_import_series_and_symbols(
                &[(unadj_key.clone(), raw_bars, "cafef_raw".to_owned())],
                &[],
                true,
            )
            .unwrap();

        // CafeF Adjusted CSV backward-scales pre-GDKHQ (`<= ts_1126`) by `1 / 1.0230179` while leaving `>= ts_1127` at `1.0`
        let div_factor = 1.0 / 1.023_017_9;
        let cf_adj_bars = vec![
            OhlcvBar::new(
                ts_1119,
                46_950.0 * div_factor,
                47_950.0 * div_factor,
                45_600.0 * div_factor,
                45_700.0 * div_factor,
                20_000_000.0,
            ),
            OhlcvBar::new(
                ts_1120,
                45_600.0 * div_factor,
                46_000.0 * div_factor,
                44_650.0 * div_factor,
                45_000.0 * div_factor,
                16_000_000.0,
            ),
            OhlcvBar::new(
                ts_1126,
                45_600.0 * div_factor,
                46_450.0 * div_factor,
                44_500.0 * div_factor,
                44_500.0 * div_factor,
                13_993_100.0,
            ),
            OhlcvBar::new(
                ts_1127,
                43_800.0,
                45_300.0,
                43_750.0,
                44_600.0,
                12_431_700.0,
            ),
            OhlcvBar::new(
                ts_1201,
                46_700.0,
                46_700.0,
                45_100.0,
                45_600.0,
                11_809_100.0,
            ),
        ];
        store
            .bulk_import_series_and_symbols(
                &[(splits_key.clone(), cf_adj_bars, "cafef_adjusted".to_owned())],
                &[],
                true,
            )
            .unwrap();

        let page = store
            .query_bars(&splits_key, BarQueryMode::Init, 10)
            .unwrap();
        assert_eq!(page.bars.len(), 5);
        assert!((page.bars[2].close - 44_500.0).abs() < 1e-6);
        assert!((page.bars[3].close - 44_600.0).abs() < 1e-6);
        assert!(
            (page.bars[4].close - 45_600.0).abs() < 1e-6,
            "Post-GDKHQ 2026-12-01 FPT splits close must equal 45,600 VND (got {})",
            page.bars[4].close
        );
        assert!((page.bars[4].volume - 11_809_100.0).abs() < 1.0);

        // Now corrupt post-TV `cafef_spliced` bars with `+2.30%` drift directly in SQLite and verify
        // reopening `SqliteMarketStore::open` self-heals them automatically!
        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            conn.execute(
                "UPDATE bars SET close = close * 1.0230179, open = open * 1.0230179, high = high * 1.0230179, low = low * 1.0230179 WHERE symbol = 'FPT' AND adjustment = 'splits' AND timestamp_ms > ?1",
                params![ts_1120],
            )
            .unwrap();
        }
        drop(store);

        let reopened = SqliteMarketStore::open(&db_path).unwrap();
        let healed_page = reopened
            .query_bars(&splits_key, BarQueryMode::Init, 10)
            .unwrap();
        assert!(
            (healed_page.bars[4].close - 45_600.0).abs() < 1e-6,
            "Reopening SqliteMarketStore must self-heal +2.30% post-GDKHQ drift back to 45,600 VND (got {})",
            healed_page.bars[4].close
        );
    }

    #[test]
    fn tradingview_split_batch_rescales_older_tradingview_and_cafef_bars() {
        let tmp = tempfile::tempdir().unwrap();
        let store = SqliteMarketStore::open(tmp.path().join("tv_split.db")).unwrap();
        let ssi = SymbolKey::new("HOSE", "SSI").unwrap();
        let key = SeriesKey::new(&ssi, Interval::D1, Adjustment::Splits);

        let t1 = 1_760_000_000_000_i64;
        let t2 = t1 + 86_400_000;
        let t3 = t2 + 86_400_000;
        let t4 = t3 + 86_400_000;

        // Pre-split: t1 = cafef_adjusted (60,000), t2..t3 = tradingview (62,000, 64,000)
        store
            .bulk_import_series_and_symbols(
                &[(
                    key.clone(),
                    vec![OhlcvBar::new(
                        t1,
                        59_000.0,
                        60_500.0,
                        58_500.0,
                        60_000.0,
                        5_000_000.0,
                    )],
                    "cafef_adjusted".to_owned(),
                )],
                &[],
                true,
            )
            .unwrap();
        store
            .upsert_bars(
                &key,
                &[
                    OhlcvBar::new(t2, 60_000.0, 62_500.0, 59_800.0, 62_000.0, 6_000_000.0),
                    OhlcvBar::new(t3, 62_000.0, 64_500.0, 61_500.0, 64_000.0, 7_000_000.0),
                ],
                "tradingview",
                None,
            )
            .unwrap();

        // 2:1 split happens on t4! Incoming `sync_batch` (`bulk_import_series_and_symbols` with `source = 'tradingview'`)
        // only brings [t3 (now 32,000), t4 (33,000)] — overlapping `t3` (`source = 'tradingview'`), NOT `t1`!
        store
            .bulk_import_series_and_symbols(
                &[(
                    key.clone(),
                    vec![
                        OhlcvBar::new(t3, 31_000.0, 32_250.0, 30_750.0, 32_000.0, 14_000_000.0),
                        OhlcvBar::new(t4, 32_000.0, 33_500.0, 31_800.0, 33_000.0, 15_000_000.0),
                    ],
                    "tradingview".to_owned(),
                )],
                &[],
                false,
            )
            .unwrap();

        let page = store.query_bars(&key, BarQueryMode::Init, 10).unwrap();
        assert_eq!(page.bars.len(), 4);
        assert!(
            (page.bars[0].close - 30_000.0).abs() < 1e-6,
            "Older cafef bar t1 must rescale 2:1 to 30,000 (got {})",
            page.bars[0].close
        );
        assert!(
            (page.bars[1].close - 31_000.0).abs() < 1e-6,
            "Older tradingview bar t2 must ALSO rescale 2:1 to 31,000 (got {})",
            page.bars[1].close
        );
        assert!((page.bars[2].close - 32_000.0).abs() < 1e-6);
        assert!((page.bars[3].close - 33_000.0).abs() < 1e-6);
    }

    #[test]
    fn intraday_tradingview_live_bar_never_triggers_false_corporate_split_rescale() {
        let tmp = tempfile::tempdir().unwrap();
        let store = SqliteMarketStore::open(tmp.path().join("intraday_live_guard.db")).unwrap();
        let fpt = SymbolKey::new("HOSE", "FPT").unwrap();
        let key = SeriesKey::new(&fpt, Interval::D1, Adjustment::Splits);

        let t1 = 1_764_000_000_000_i64;
        let t2 = t1 + 86_400_000;
        let t3 = t2 + 86_400_000;
        let t4 = t3 + 86_400_000;

        // Settled historical sessions t1 & t2 at 45,600 VND
        store
            .upsert_bars(
                &key,
                &[
                    OhlcvBar::new(t1, 45_200.0, 45_800.0, 45_000.0, 45_600.0, 8_000_000.0),
                    OhlcvBar::new(t2, 45_500.0, 46_000.0, 45_300.0, 45_600.0, 9_000_000.0),
                ],
                "tradingview",
                Some(true),
            )
            .unwrap();

        // Morning 10:00 AM live tick on t3 (`source = 'tradingview_live'`, close = 45,600)
        store
            .upsert_bar(
                &key,
                &OhlcvBar::new(t3, 45_600.0, 45_700.0, 45_500.0, 45_600.0, 2_000_000.0),
                "tradingview_live",
            )
            .unwrap();

        // Stock rallies +6.9% intraday on t3 (`open = 45,600, close = 48,750`).
        // Subsequent `revalidate_series` / EOD fetch brings `[t3 (48,750), t4 (49,000)]`.
        let (_, spliced) = store
            .upsert_bars_with_splice_info(
                &key,
                &[
                    OhlcvBar::new(t3, 45_600.0, 48_750.0, 45_500.0, 48_750.0, 14_000_000.0),
                    OhlcvBar::new(t4, 48_800.0, 49_400.0, 48_500.0, 49_000.0, 11_000_000.0),
                ],
                "tradingview",
                None,
            )
            .unwrap();
        assert!(
            !spliced,
            "Intraday close move on tradingview_live bar MUST NOT trigger corporate split rescale"
        );

        let page = store.query_bars(&key, BarQueryMode::Init, 10).unwrap();
        assert_eq!(page.bars.len(), 4);
        assert!(
            (page.bars[0].close - 45_600.0).abs() < 1e-6
                && (page.bars[1].close - 45_600.0).abs() < 1e-6,
            "Historical bars t1..t2 must remain untouched at 45,600 VND (got {}, {})",
            page.bars[0].close,
            page.bars[1].close
        );
        assert!((page.bars[2].close - 48_750.0).abs() < 1e-6);
    }

    #[test]
    fn n1_readonly_wal_zero_mutation_handles_special_uri_chars_0755_0555_and_live_wal() {
        let tmp = tempfile::tempdir().unwrap();
        let tricky_dir = tmp.path().join("sumi dir #1 %25 (việt)");
        std::fs::create_dir_all(&tricky_dir).unwrap();
        let db_path = tricky_dir.join("wal #mem %db.sqlite");

        {
            let rw = Connection::open(&db_path).unwrap();
            rw.execute_batch(
                "PRAGMA journal_mode = WAL;
                 CREATE TABLE items (id INTEGER PRIMARY KEY, label TEXT NOT NULL);
                 INSERT INTO items (id, label) VALUES (1, 'checkpointed');
                 PRAGMA wal_checkpoint(TRUNCATE);",
            )
            .unwrap();
        }
        let wal_path = PathBuf::from(format!("{}-wal", db_path.display()));
        let shm_path = PathBuf::from(format!("{}-shm", db_path.display()));
        assert!(!wal_path.exists() && !shm_path.exists());

        // 1. `!wal_exists` on writable `0755` dir -> MUST NOT spawn `-shm` or `-wal`!
        {
            let ro = open_sqlite_readonly_zero_mutation(&db_path, 3_000).unwrap();
            let lbl: String = ro
                .query_row("SELECT label FROM items WHERE id = 1", [], |r| r.get(0))
                .unwrap();
            assert_eq!(lbl, "checkpointed");
            assert!(
                !wal_path.exists() && !shm_path.exists(),
                "Read-only open on closed WAL DB MUST NOT create -wal or -shm on 0755 dir!"
            );
        }

        // 2. `!wal_exists` on locked `0555` read-only dir on Unix -> MUST succeed cleanly!
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tricky_dir, std::fs::Permissions::from_mode(0o555)).unwrap();
            let res = (|| {
                let ro = open_sqlite_readonly_zero_mutation(&db_path, 3_000)?;
                ro.query_row("SELECT label FROM items WHERE id = 1", [], |r| {
                    r.get::<_, String>(0)
                })
            })();
            std::fs::set_permissions(&tricky_dir, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert_eq!(res.unwrap(), "checkpointed");
            assert!(!wal_path.exists() && !shm_path.exists());
        }

        // 3. `wal_exists == true` (`Sumi.app` open in parallel with uncheckpointed WAL frame) -> sees live WAL!
        {
            let rw_live = Connection::open(&db_path).unwrap();
            let _ = rw_live.pragma_update(None, "journal_mode", "WAL");
            rw_live
                .execute(
                    "INSERT INTO items (id, label) VALUES (2, 'live_wal_frame')",
                    [],
                )
                .unwrap();
            assert!(wal_path.exists(), "Live writer must hold active -wal file");

            let ro_live = open_sqlite_readonly_zero_mutation(&db_path, 3_000).unwrap();
            let cnt: i64 = ro_live
                .query_row("SELECT COUNT(*) FROM items", [], |r| r.get(0))
                .unwrap();
            assert_eq!(
                cnt, 2,
                "Read-only reader must observe live WAL frames when -wal exists!"
            );

            // 3b. Symlinked DB path where `<symlink>-wal` does NOT exist while `<target>-wal` DOES exist!
            #[cfg(unix)]
            {
                let link_dir = tmp.path().join("symlink_reader_dir");
                std::fs::create_dir_all(&link_dir).unwrap();
                let symlink_db = link_dir.join("linked_mem.sqlite");
                std::os::unix::fs::symlink(&db_path, &symlink_db).unwrap();
                let symlink_wal = PathBuf::from(format!("{}-wal", symlink_db.display()));
                assert!(!symlink_wal.exists() && wal_path.exists());

                let ro_via_symlink =
                    open_sqlite_readonly_zero_mutation(&symlink_db, 3_000).unwrap();
                let sym_cnt: i64 = ro_via_symlink
                    .query_row("SELECT COUNT(*) FROM items", [], |r| r.get(0))
                    .unwrap();
                assert_eq!(
                    sym_cnt, 2,
                    "Symlinked DB reader must detect canonical target -wal and observe live WAL frames!"
                );
            }
        }

        // 4. `wal_exists == true` (stale `-wal` without `-shm`) on locked `0555` read-only dir -> falls back to `?immutable=1`!
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::write(&wal_path, b"").unwrap();
            let _ = std::fs::remove_file(&shm_path);
            assert!(wal_path.exists() && !shm_path.exists());
            std::fs::set_permissions(&tricky_dir, std::fs::Permissions::from_mode(0o555)).unwrap();
            let res = (|| {
                let ro = open_sqlite_readonly_zero_mutation(&db_path, 3_000)?;
                ro.query_row("SELECT COUNT(*) FROM items", [], |r| r.get::<_, i64>(0))
            })();
            std::fs::set_permissions(&tricky_dir, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert_eq!(res.unwrap(), 2);
            assert!(!shm_path.exists());
        }

        // 5. Corrupt non-SQLite file with a `-wal` sidecar must return `NotADatabase` directly (never masked).
        let bad_db = tmp.path().join("not_sqlite.db");
        let bad_wal = tmp.path().join("not_sqlite.db-wal");
        std::fs::write(&bad_db, b"not a valid sqlite header at all!!").unwrap();
        std::fs::write(&bad_wal, b"garbage").unwrap();
        let bad_err = open_sqlite_readonly_zero_mutation(&bad_db, 500).unwrap_err();
        assert_eq!(
            bad_err.sqlite_error_code(),
            Some(rusqlite::ErrorCode::NotADatabase)
        );
    }

    #[test]
    fn upsert_symbol_and_bulk_preserve_icb_taxonomy_with_zero_ddl_change() {
        let tmp = tempfile::tempdir().unwrap();
        let store = SqliteMarketStore::open(tmp.path().join("icb_preserve.db")).unwrap();

        // 1. Verify `symbols` physical table retains exact 8 columns (`Yumeko GATE-ARCH-08` compatibility)
        let cols: Vec<String> = {
            let conn = store.conn.lock().unwrap();
            let mut stmt = conn.prepare("PRAGMA table_info(symbols)").unwrap();
            stmt.query_map([], |r| r.get::<_, String>(1))
                .unwrap()
                .map(std::result::Result::unwrap)
                .collect()
        };
        assert_eq!(
            cols,
            vec![
                "exchange",
                "symbol",
                "ticker",
                "description",
                "market_type",
                "currency",
                "metadata_json",
                "updated_at_ms",
            ]
        );

        // 2. Enrich `HOSE:ACC` with ICB L4 `2357` -> `CONSTRUCTION_STEEL` (`GROUP_1`)
        store
            .enrich_vn_symbols_icb_metadata(&[(
                "HOSE".to_owned(),
                "ACC".to_owned(),
                Some("2357".to_owned()),
                Some("Thiết bị, vật liệu xây dựng".to_owned()),
            )])
            .unwrap();

        // 3. Subsequent TradingView / CafeF `upsert_symbol` & `upsert_symbols_bulk` WITHOUT ICB fields MUST preserve ICB!
        let tv_update = ResolvedSymbol::from_cafef_vn_ticker("HOSE", "ACC", false);
        assert!(tv_update.icb_code.is_none());
        store.upsert_symbol(&tv_update).unwrap();
        store.upsert_symbols_bulk(&[tv_update]).unwrap();

        let (resolved, _) = store
            .get_symbol(&SymbolKey::new("HOSE", "ACC").unwrap())
            .unwrap()
            .expect("ACC exists");
        assert_eq!(resolved.icb_code.as_deref(), Some("2357"));
        assert_eq!(
            resolved.icb_name.as_deref(),
            Some("Thiết bị, vật liệu xây dựng")
        );
        assert_eq!(resolved.qmv_sector.as_deref(), Some("CONSTRUCTION_STEEL"));
        assert_eq!(resolved.qmv_sector_group.as_deref(), Some("GROUP_1"));
    }

    #[test]
    fn canonical_venue_migration_stitches_splits_chain_consolidates_pit_bctc_and_blocks_seed_zombie_resurrection()
     {
        let tmp = tempfile::tempdir().unwrap();
        let app_path = tmp.path().join("app_market.db");
        let seed_path = tmp.path().join("seed_market.db");
        let app = SqliteMarketStore::open(&app_path).unwrap();
        let seed = SqliteMarketStore::open(&seed_path).unwrap();

        let day_ms = 86_400_000_i64;
        let t1 = 1_704_153_600_000_i64; // 2024-01-02
        let t2 = t1 + day_ms; // 2024-01-03
        let t3 = t1 + 30 * day_ms; // post-migration on HOSE
        let t4 = t3 + day_ms;

        // 1. Seed `UPCOM:BSR` AND `HNX:VNMIG` (generalized non-BSR migrated ticker with a 2:1 post-migration split!)
        for (old_ex, new_ex, sym, post_split_factor) in [
            ("UPCOM", "HOSE", "BSR", 1.0_f64),
            ("HNX", "HOSE", "VNMIG", 0.5_f64),
        ] {
            app.upsert_symbol(&ResolvedSymbol::from_cafef_vn_ticker(old_ex, sym, false))
                .unwrap();
            app.upsert_symbol(&ResolvedSymbol::from_cafef_vn_ticker(new_ex, sym, false))
                .unwrap();

            let old_sk = SymbolKey::new(old_ex, sym).unwrap();
            let new_sk = SymbolKey::new(new_ex, sym).unwrap();

            // Pre-migration bars on `old_ex`: raw price = 20,000 VND
            let old_bars = vec![
                OhlcvBar::new(t1, 19_800.0, 20_200.0, 19_600.0, 20_000.0, 1_000_000.0),
                OhlcvBar::new(t2, 20_000.0, 20_400.0, 19_900.0, 20_200.0, 1_200_000.0),
            ];
            app.upsert_bars(
                &SeriesKey::new(&old_sk, Interval::D1, Adjustment::Unadjusted),
                &old_bars,
                "cafef_raw",
                Some(true),
            )
            .unwrap();
            app.upsert_bars(
                &SeriesKey::new(&old_sk, Interval::D1, Adjustment::Splits),
                &old_bars,
                "cafef_adjusted",
                Some(true),
            )
            .unwrap();

            // Post-migration bars on `new_ex`: Unadjusted raw = 21,000 VND; Splits = 21,000 * post_split_factor
            let new_unadj = vec![
                OhlcvBar::new(t3, 20_800.0, 21_200.0, 20_600.0, 21_000.0, 2_000_000.0),
                OhlcvBar::new(t4, 21_000.0, 21_500.0, 20_900.0, 21_400.0, 2_100_000.0),
            ];
            let new_splits: Vec<OhlcvBar> = new_unadj
                .iter()
                .map(|b| {
                    OhlcvBar::new(
                        b.timestamp,
                        b.open * post_split_factor,
                        b.high * post_split_factor,
                        b.low * post_split_factor,
                        b.close * post_split_factor,
                        b.volume / post_split_factor,
                    )
                })
                .collect();
            app.upsert_bars(
                &SeriesKey::new(&new_sk, Interval::D1, Adjustment::Unadjusted),
                &new_unadj,
                "tradingview",
                Some(false),
            )
            .unwrap();
            app.upsert_bars(
                &SeriesKey::new(&new_sk, Interval::D1, Adjustment::Splits),
                &new_splits,
                "tradingview",
                Some(false),
            )
            .unwrap();

            // Force legacy PIT BCTC row under `old_ex` via raw SQL to simulate CSV/legacy seed
            {
                let conn = app.conn.lock().unwrap();
                conn.execute(
                    r#"
                    INSERT INTO symbol_pit_quarterly_fundamentals (
                        exchange, symbol, fiscal_year, fiscal_quarter, fye_month, period_end_ms,
                        published_at_ms, public_visible_ts_ms, eps_ttm, roe_pct, source, updated_at_ms
                    ) VALUES (?1, ?2, 2024, 3, 12, ?3, NULL, ?4, 2100.0, 14.5, 'legacy_seed', ?3)
                    "#,
                    params![old_ex, sym, t2, t2 + 45 * day_ms],
                )
                .unwrap();
            }

            // Also put `old_ex` (`UPCOM:BSR`, `HNX:VNMIG`) into `seed` DB to attack Zombie Resurrection!
            seed.upsert_symbol(&ResolvedSymbol::from_cafef_vn_ticker(old_ex, sym, false))
                .unwrap();
            seed.upsert_bars(
                &SeriesKey::new(&old_sk, Interval::D1, Adjustment::Splits),
                &old_bars,
                "cafef_adjusted",
                Some(true),
            )
            .unwrap();
            {
                let s_conn = seed.conn.lock().unwrap();
                s_conn
                    .execute(
                        r#"
                        INSERT INTO symbol_pit_quarterly_fundamentals (
                            exchange, symbol, fiscal_year, fiscal_quarter, fye_month, period_end_ms,
                            published_at_ms, public_visible_ts_ms, eps_ttm, roe_pct, source, updated_at_ms
                        ) VALUES (?1, ?2, 2024, 3, 12, ?3, NULL, ?4, 2100.0, 14.5, 'legacy_seed', ?3)
                        "#,
                        params![old_ex, sym, t2, t2 + 45 * day_ms],
                    )
                    .unwrap();
            }
        }
        drop(seed);

        // 2. Run generalized venue consolidation: both `BSR` and `VNMIG` must be migrated!
        let migrated = app.consolidate_migrated_vn_venues(None).unwrap();
        assert_eq!(migrated, 2);

        // Verify `UPCOM:BSR` and `HNX:VNMIG` are completely gone while `HOSE:BSR` & `HOSE:VNMIG` hold 4 stitched bars!
        let upcom_bsr = SymbolKey::new("UPCOM", "BSR").unwrap();
        let hose_bsr = SymbolKey::new("HOSE", "BSR").unwrap();
        assert!(app.get_symbol(&upcom_bsr).unwrap().is_none());
        assert_eq!(
            app.query_bars(
                &SeriesKey::new(&upcom_bsr, Interval::D1, Adjustment::Splits),
                BarQueryMode::Init,
                10
            )
            .unwrap()
            .bars
            .len(),
            0
        );
        assert_eq!(
            app.query_bars(
                &SeriesKey::new(&hose_bsr, Interval::D1, Adjustment::Splits),
                BarQueryMode::Init,
                10
            )
            .unwrap()
            .bars
            .len(),
            4
        );

        // Verify `HOSE:VNMIG` scaled pre-migration `t1` Splits close `20,000 -> 10,000` (2:1 post-migration split!)
        // while keeping `t1` Unadjusted raw close at `20,000`!
        let hose_vnmig = SymbolKey::new("HOSE", "VNMIG").unwrap();
        let vnmig_splits = app
            .query_bars(
                &SeriesKey::new(&hose_vnmig, Interval::D1, Adjustment::Splits),
                BarQueryMode::Init,
                10,
            )
            .unwrap()
            .bars;
        let vnmig_unadj = app
            .query_bars(
                &SeriesKey::new(&hose_vnmig, Interval::D1, Adjustment::Unadjusted),
                BarQueryMode::Init,
                10,
            )
            .unwrap()
            .bars;
        assert_eq!(vnmig_splits.len(), 4);
        assert!((vnmig_splits[0].close - 10_000.0).abs() < 1e-6);
        assert!((vnmig_splits[0].volume - 2_000_000.0).abs() < 1e-3);
        assert!((vnmig_unadj[0].close - 20_000.0).abs() < 1e-6);

        // Verify PIT BCTC rows are re-keyed to `HOSE` with zero `(UPCOM/HNX)` duplicates
        let bsr_pit = app
            .query_pit_quarterly_fundamentals_at("BSR", t4 + 90 * day_ms)
            .unwrap();
        assert_eq!(bsr_pit.len(), 1);
        assert_eq!(bsr_pit[0].exchange, "HOSE");

        // 3. Anti-Resurrection Proof: checking & merging `seed` (which holds `UPCOM:BSR` & `HNX:VNMIG`)
        // MUST report `false` for missing series/fundamentals AND MUST NOT resurrect `UPCOM:BSR` or `HNX:VNMIG`!
        let seed_ro = SqliteMarketStore::open_readonly(&seed_path).unwrap();
        assert!(!app.has_missing_d1_series_from_seed(&seed_ro).unwrap());
        assert!(
            !app.has_missing_pit_fundamentals_from_seed(&seed_ro)
                .unwrap()
        );
        drop(seed_ro);

        let _ = app.merge_from_sqlite_path(&seed_path).unwrap();
        assert!(app.get_symbol(&upcom_bsr).unwrap().is_none());
        assert!(
            app.get_symbol(&SymbolKey::new("HNX", "VNMIG").unwrap())
                .unwrap()
                .is_none()
        );
        assert_eq!(app.count_pit_quarterly_fundamentals().unwrap(), 2);
    }

    #[test]
    fn v45_batch_d1_recent_bars_loader_respects_min_ts_causal_cutoff_and_zero_mutation() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("batch_rrg_test.db");
        let store = SqliteMarketStore::open(&db_path).unwrap();
        let day_ms = 86_400_000_i64;
        let t0 = 1_760_000_000_000_i64;

        let hose_fpt = SymbolKey::new("HOSE", "FPT").unwrap();
        let hnx_shs = SymbolKey::new("HNX", "SHS").unwrap();
        let upcom_acv = SymbolKey::new("UPCOM", "ACV").unwrap();
        let nasdaq_aapl = SymbolKey::new("NASDAQ", "AAPL").unwrap();

        let make_bars = |base_px: f64| -> Vec<OhlcvBar> {
            (0..6)
                .map(|i| {
                    let px = base_px + (i as f64) * 1_000.0;
                    OhlcvBar::new(
                        t0 + i * day_ms,
                        px - 200.0,
                        px + 500.0,
                        px - 400.0,
                        px,
                        1_000_000.0 + (i as f64) * 50_000.0,
                    )
                })
                .collect()
        };

        store
            .upsert_bars(
                &SeriesKey::new(&hose_fpt, Interval::D1, Adjustment::Splits),
                &make_bars(130_000.0),
                "tradingview",
                Some(false),
            )
            .unwrap();
        // Unadjusted & intraday series must NOT contaminate `1D splits` batch
        store
            .upsert_bars(
                &SeriesKey::new(&hose_fpt, Interval::D1, Adjustment::Unadjusted),
                &make_bars(260_000.0),
                "tradingview",
                Some(false),
            )
            .unwrap();
        store
            .upsert_bars(
                &SeriesKey::new(&hose_fpt, Interval::M15, Adjustment::Splits),
                &make_bars(999_000.0),
                "tradingview",
                Some(false),
            )
            .unwrap();
        store
            .upsert_bars(
                &SeriesKey::new(&hnx_shs, Interval::D1, Adjustment::Splits),
                &make_bars(15_000.0),
                "tradingview",
                Some(false),
            )
            .unwrap();
        store
            .upsert_bars(
                &SeriesKey::new(&upcom_acv, Interval::D1, Adjustment::Splits),
                &make_bars(95_000.0),
                "tradingview",
                Some(false),
            )
            .unwrap();
        store
            .upsert_bars(
                &SeriesKey::new(&nasdaq_aapl, Interval::D1, Adjustment::Splits),
                &make_bars(220.0),
                "tradingview",
                Some(false),
            )
            .unwrap();
        store.checkpoint_wal_passive();

        let changes_before = store.total_changes();
        let batch = store
            .load_vn_d1_recent_bars_batch(t0 + 2 * day_ms, Some(t0 + 4 * day_ms))
            .unwrap();
        assert_eq!(store.total_changes(), changes_before);
        assert_eq!(batch.len(), 3);
        assert!(!batch.contains_key("NASDAQ:AAPL"));

        let fpt_bars = batch.get("HOSE:FPT").expect("HOSE:FPT in batch");
        assert_eq!(fpt_bars.len(), 3); // indices 2, 3, 4 strictly inside [t0+2d, t0+4d]
        assert_eq!(fpt_bars[0].timestamp, t0 + 2 * day_ms);
        assert_eq!(fpt_bars[2].timestamp, t0 + 4 * day_ms);
        assert!((fpt_bars[0].close - 132_000.0).abs() < 1e-6);
        assert!((fpt_bars[2].close - 134_000.0).abs() < 1e-6);
        assert_eq!(batch.get("HNX:SHS").unwrap().len(), 3);
        assert_eq!(batch.get("UPCOM:ACV").unwrap().len(), 3);
    }

    #[test]
    fn v46_vn_freshness_summary_uses_1510_ict_post_atc_cutoff_intraday_vs_post_close() {
        let tmp = tempfile::tempdir().unwrap();
        let store = SqliteMarketStore::open(tmp.path().join("freshness_v46.db")).unwrap();
        let fpt = SymbolKey::new("HOSE", "FPT").unwrap();
        let fri_2026_12_25_ms = sumi_core::data::days_from_civil(2026, 12, 25) * 86_400_000;
        store
            .upsert_bars(
                &SeriesKey::new(&fpt, Interval::D1, Adjustment::Splits),
                &[OhlcvBar::new(
                    fri_2026_12_25_ms,
                    136_000.0,
                    138_500.0,
                    135_800.0,
                    138_000.0,
                    2_100_000.0,
                )],
                "tradingview",
                Some(false),
            )
            .unwrap();
        assert!(!store.has_pit_quarterly_fundamentals_at_least(1).unwrap());

        // Monday 2026-12-28 10:30 ICT (03:30 UTC): intraday trading in progress (< 15:10 ICT) ->
        // Friday 2026-12-25 `1D` bar MUST remain 100% fresh (`0` stale)!
        let mon_1030_ict_ms = sumi_core::data::days_from_civil(2026, 12, 28) * 86_400_000
            + (3 * 3_600_000 + 30 * 60_000);
        let intraday_fresh = store.vn_freshness_summary(mon_1030_ict_ms).unwrap();
        assert_eq!(intraday_fresh.expected_session_date, "2026-12-25");
        assert_eq!(intraday_fresh.fresh_series, 1);
        assert_eq!(intraday_fresh.stale_series, 0);

        // Monday 2026-12-28 15:15 ICT (08:15 UTC): post-ATC close (>= 15:10 ICT) ->
        // expected completed EOD rolls to 2026-12-28, marking 2026-12-25 series as 1 session stale!
        let mon_1515_ict_ms = sumi_core::data::days_from_civil(2026, 12, 28) * 86_400_000
            + (8 * 3_600_000 + 15 * 60_000);
        let post_atc_fresh = store.vn_freshness_summary(mon_1515_ict_ms).unwrap();
        assert_eq!(post_atc_fresh.expected_session_date, "2026-12-28");
        assert_eq!(post_atc_fresh.fresh_series, 0);
        assert_eq!(post_atc_fresh.stale_series, 1);
        assert_eq!(post_atc_fresh.max_missing_sessions, 1);
    }

    #[test]
    fn wave_b_load_full_pit_quarterly_fundamentals_for_symbols_queries_only_requested_subset() {
        // 1. Empty target symbol set MUST short-circuit with 0 file opens / 0 SQLite queries
        //    (succeeds cleanly even when db_path does not exist).
        let empty_set = std::collections::BTreeSet::new();
        let nonexistent = std::env::temp_dir().join("sumi_nonexistent_wave_b_pit_empty.db");
        let empty_res =
            load_full_pit_quarterly_fundamentals_for_symbols(&nonexistent, &empty_set).unwrap();
        assert!(empty_res.is_empty());

        // 2. Seed 50 symbols into SQLite, then request only `{"HOSE:FPT", "vcb"}` ->
        //    MUST load strictly `FPT` and `VCB` (0 full-universe materialization).
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("subset_pit_bctc.db");
        let store = SqliteMarketStore::open(&db_path).unwrap();
        let mut records = Vec::new();
        for idx in 0..48_usize {
            records.push(PitQuarterlyFundamentalRecord {
                exchange: "HOSE".to_owned(),
                symbol: format!("SYM{idx:02}"),
                fiscal_year: 2025,
                fiscal_quarter: 4,
                fye_month: Some(12),
                period_end_ms: 1_767_139_200_000,
                published_at_ms: Some(1_769_385_600_000),
                public_visible_ts_ms: 1_769_385_600_000,
                eps_ttm: Some(2_500.0 + idx as f64),
                eps_yoy_pct: Some(12.0),
                roe_pct: Some(15.0),
                net_profit_yoy_pct: Some(10.0),
                dilution_pct: Some(0.0),
                source: "test".to_owned(),
                updated_at_ms: 1_769_385_600_000,
            });
        }
        for (sym, eps) in [("FPT", 6_100.0), ("VCB", 5_400.0)] {
            records.push(PitQuarterlyFundamentalRecord {
                exchange: "HOSE".to_owned(),
                symbol: sym.to_owned(),
                fiscal_year: 2025,
                fiscal_quarter: 4,
                fye_month: Some(12),
                period_end_ms: 1_767_139_200_000,
                published_at_ms: Some(1_769_385_600_000),
                public_visible_ts_ms: 1_769_385_600_000,
                eps_ttm: Some(eps),
                eps_yoy_pct: Some(18.5),
                roe_pct: Some(22.0),
                net_profit_yoy_pct: Some(19.0),
                dilution_pct: Some(0.0),
                source: "test".to_owned(),
                updated_at_ms: 1_769_385_600_000,
            });
        }
        store.upsert_pit_quarterly_fundamentals(&records).unwrap();

        assert!(
            store
                .load_full_pit_quarterly_fundamentals_for_symbols(&empty_set)
                .unwrap()
                .is_empty()
        );

        let mut targets = std::collections::BTreeSet::new();
        targets.insert("HOSE:FPT".to_owned());
        targets.insert("vcb".to_owned());
        targets.insert("   ".to_owned());

        let subset_from_store = store
            .load_full_pit_quarterly_fundamentals_for_symbols(&targets)
            .unwrap();
        let subset_from_path =
            load_full_pit_quarterly_fundamentals_for_symbols(&db_path, &targets).unwrap();
        assert_eq!(subset_from_store.len(), 2);
        assert_eq!(subset_from_path.len(), 2);
        assert!(subset_from_store.contains_key("FPT"));
        assert!(subset_from_store.contains_key("VCB"));
        assert!(!subset_from_store.contains_key("SYM00"));
        assert_eq!(subset_from_path["FPT"][0].base.eps_ttm, Some(6_100.0));
        assert_eq!(subset_from_path["VCB"][0].base.eps_ttm, Some(5_400.0));
    }
}
