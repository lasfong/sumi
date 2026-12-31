//! SQLite Persistence & Forensics/Shield Orchestrator for Personal Real Portfolio & `2021–2026`
//! Broker History (`Sumi v3.4.0` Wave 1 & Wave 2).
//!
//! Strictly adheres to `AGENTS.md`:
//! - 100% Read-Only upstream (`personal:read`, `0` writes to Doraemi or Yumeko SQLite).
//! - Idempotent local persistence in `sumi_agent_memory.sqlite` supporting both incremental sync
//!   and atomic full re-sync when `workspace.revision` changes.
//! - Enforces `PIT <= as_of` and `< 10ms` `Pre-Trade Deja-Vu Guard` evaluation.

use std::collections::{BTreeMap, BTreeSet};

use chrono::Utc;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use sumi_core::data::days_from_civil;
use sumi_core::forensics::{
    DejaVuWarningItemDto, ForensicAdvisorPolicy, ForensicAnnualNavSpan, ForensicDividendInput,
    ForensicInstrumentKind, ForensicMacroDayState, ForensicOpeningPositionInput,
    ForensicSymbolContributionInput, ForensicSymbolMarketSeries, ForensicTransactionInput,
    PersonalForensicsFullReport, PersonalMistakeCode, PreTradeCandidateInput,
    PreTradeDejaVuGuardVerdictDto, UserMistakeFingerprintDto, candle_ymd_string,
    compute_dual_plane_price_mapping, evaluate_pretrade_deja_vu_guard, parse_iso_ymd_days,
    run_personal_trade_forensics,
};
use sumi_core::fox_dna::detect_bo_cung_volume_painting;
use sumi_core::indicators::moving_averages::compute_sma_slices;
use sumi_core::indicators::pa_medio::{MedioTrendState, compute_pa_medio_structure};
use sumi_data::personal_gateway::{
    FullPersonalGatewayBundle, RealBrokerDividendRecord, RealBrokerTransactionRecord,
    RealHoldingItemDto, RealInstrumentKind, RealPortfolioWorkspaceSnapshotDto,
    query_stitched_d1_bars_readonly, resolve_and_stitch_migrated_vn_symbol,
};
use sumi_data::storage::SqliteMarketStore;
use sumi_data::types::{Adjustment, BarQueryMode, Interval, SeriesKey, SymbolKey};
use sumi_yumeko_bridge::YumekoReadOnlyBridge;

use crate::{MemoryResult, SumiAgentMemoryStore, sqlite_table_exists};

#[inline]
fn candle_ict_civil_days(ts_sec: i64) -> i64 {
    (ts_sec + 7 * 3600).div_euclid(86_400)
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreTradeGuardOverridesDto {
    pub account_equity_vnd: Option<f64>,
    pub max_position_pct: Option<f64>,
    /// `"splits"` | `"raw"` (`None` auto-detects historical `Splits` plane inputs)
    pub price_plane: Option<String>,
}

// ============================================================================
// Public DTOs for Portfolio Sync, Holding Shield & Guard
// ============================================================================

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonalPortfolioSyncSummaryDto {
    pub workspace_revision: String,
    pub as_of: String,
    pub nav_vnd: f64,
    pub cash_vnd: f64,
    pub open_holdings_count: usize,
    pub total_transactions_stored: usize,
    pub total_dividends_stored: usize,
    pub full_resync_performed: bool,
    pub pages_fetched: usize,
    pub borrowed_from_yumeko_vault: bool,
    pub backfilled_symbols: Vec<String>,
    pub synced_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RealHoldingShieldItemDto {
    pub symbol: String,
    pub canonical_ticker: String,
    pub instrument_kind: RealInstrumentKind,
    pub quantity: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sellable_qty: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked_t2_qty: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sleeve_style: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bctc_game_basket: Option<String>,
    pub avg_cost_vnd: f64,
    pub market_price_vnd: f64,
    pub market_value_vnd: f64,
    pub nav_weight_pct: f64,
    pub exceeds_max_weight_cap: bool,
    pub unrealized_pnl_vnd: f64,
    pub unrealized_pnl_pct: f64,
    pub current_close_splits: Option<f64>,
    #[serde(default)]
    pub split_factor_k: Option<f64>,
    pub stop_loss_keylevel_vnd: Option<f64>,
    pub sma20_vnd: Option<f64>,
    pub sma50_vnd: Option<f64>,
    pub dist_to_stop_loss_pct: Option<f64>,
    /// `"GIU_THEO_SONG"` | `"CHOT_50_KHOA_LAI"` | `"DOI_SL_HOA_VON"` | `"VI_PHAM_CHAN_LAI"` | `"CANH_BAO_SAT_SL"` | `"VI_PHAM_SL_CAT_1_2"`
    pub shield_stance: String,
    pub shield_note_vi: String,
    /// `"ACTION_BREACH_SL"` | `"ACTION_OVERWEIGHT_TRIM"` | `"ACTION_PROFIT_LOCK"` | `"ACTION_HOLD_OR_T2_LOCKED"`
    #[serde(default)]
    pub action_tier: String,
    #[serde(default)]
    pub action_tier_label_vi: String,
    #[serde(default)]
    pub latest_candle_date: Option<String>,
    #[serde(default)]
    pub candle_lags_vnindex: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prev_close_vnd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub day_change_pct: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub day_pnl_vnd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub day_rvol20: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RealPortfolioShieldReportDto {
    pub synced: bool,
    pub workspace_revision: Option<String>,
    pub as_of: String,
    pub nav_vnd: f64,
    pub cash_vnd: f64,
    pub cash_ratio_pct: f64,
    pub min_cash_buffer_pct: f64,
    pub max_symbol_allocation_pct: f64,
    pub cash_buffer_ok: bool,
    pub borrowed_from_yumeko_vault: bool,
    pub synced_at_ms: Option<i64>,
    pub total_transactions_2021_2026: usize,
    pub holdings: Vec<RealHoldingShieldItemDto>,
    pub urgent_alert_count: usize,
    pub summary_vi: String,
    #[serde(default)]
    pub day_pnl_total_vnd: f64,
    #[serde(default)]
    pub day_pnl_pct_nav: f64,
}

// ============================================================================
// SQLite Schema & Persistence Implementation
// ============================================================================

pub(crate) const PERSONAL_STORE_DDL: &str = "
    CREATE TABLE IF NOT EXISTS real_portfolio_workspace_state (
        id                   INTEGER PRIMARY KEY CHECK (id = 1),
        workspace_revision   TEXT NOT NULL,
        as_of                TEXT NOT NULL,
        nav_vnd              REAL NOT NULL,
        cash_vnd             REAL NOT NULL,
        market_value_vnd     REAL NOT NULL,
        opening_date         TEXT,
        opening_cash_vnd     REAL,
        borrowed_from_yumeko INTEGER NOT NULL DEFAULT 0,
        synced_at_ms         INTEGER NOT NULL,
        workspace_json       TEXT NOT NULL
    );

    CREATE TABLE IF NOT EXISTS real_broker_transactions (
        tx_uid            TEXT PRIMARY KEY,
        upstream_id       INTEGER,
        trade_date        TEXT NOT NULL,
        symbol            TEXT NOT NULL,
        canonical_ticker  TEXT NOT NULL,
        instrument_kind   TEXT NOT NULL,
        order_side        TEXT NOT NULL,
        quantity          REAL NOT NULL,
        price_vnd         REAL NOT NULL,
        gross_amount_vnd  REAL NOT NULL,
        fee_vnd           REAL NOT NULL,
        tax_pit_vnd       REAL NOT NULL,
        external_value_vnd REAL,
        synced_at_ms      INTEGER NOT NULL
    );
    CREATE INDEX IF NOT EXISTS idx_real_broker_tx_date_sym
        ON real_broker_transactions(trade_date, symbol);

    CREATE TABLE IF NOT EXISTS real_broker_dividends (
        div_uid         TEXT PRIMARY KEY,
        upstream_id     INTEGER,
        ex_or_pay_date  TEXT NOT NULL,
        symbol          TEXT NOT NULL,
        stock_shares    INTEGER NOT NULL,
        cash_vnd        REAL NOT NULL,
        synced_at_ms    INTEGER NOT NULL
    );
    CREATE INDEX IF NOT EXISTS idx_real_broker_div_date_sym
        ON real_broker_dividends(ex_or_pay_date, symbol);

    CREATE TABLE IF NOT EXISTS personal_forensics_cache (
        id                 INTEGER PRIMARY KEY CHECK (id = 1),
        workspace_revision TEXT NOT NULL,
        as_of              TEXT NOT NULL,
        tx_count           INTEGER NOT NULL,
        computed_at_ms     INTEGER NOT NULL,
        report_json        TEXT NOT NULL
    );
";

/// Schema/engine cache version tag embedded into `personal_forensics_cache` revision keys (`[N3]`).
pub const PERSONAL_FORENSICS_CACHE_ENGINE_VERSION: &str = "forensics_v4.3";

#[must_use]
fn build_forensics_cache_key_prefix(
    workspace_revision: &str,
    has_yumeko_corp_safety: bool,
) -> String {
    format!(
        "{workspace_revision}|{PERSONAL_FORENSICS_CACHE_ENGINE_VERSION}|has_yumeko_corp_safety={}",
        u8::from(has_yumeko_corp_safety)
    )
}

#[must_use]
fn build_forensics_cache_key(
    workspace_revision: &str,
    has_yumeko_corp_safety: bool,
    candles_watermark: Option<&str>,
) -> String {
    let prefix = build_forensics_cache_key_prefix(workspace_revision, has_yumeko_corp_safety);
    match candles_watermark {
        Some(wm) if !wm.is_empty() => format!("{prefix}|candles_wm={wm}"),
        _ => prefix,
    }
}

const MAX_FORENSICS_RAM_CACHE_ENTRIES: usize = 4;

type ForensicsRamCacheKey = (String, String, String, usize);
type ForensicsRamCacheMap =
    std::collections::HashMap<ForensicsRamCacheKey, std::sync::Arc<PersonalForensicsFullReport>>;

fn forensics_report_ram_cache() -> &'static std::sync::Mutex<ForensicsRamCacheMap> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<ForensicsRamCacheMap>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn forensics_single_flight_lock_for_db(db_path_str: &str) -> std::sync::Arc<std::sync::Mutex<()>> {
    type LockMap = std::collections::HashMap<String, std::sync::Arc<std::sync::Mutex<()>>>;
    static LOCKS: std::sync::OnceLock<std::sync::Mutex<LockMap>> = std::sync::OnceLock::new();
    let map_mutex = LOCKS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    let mut guard = map_mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if guard.len() >= 16 && !guard.contains_key(db_path_str) {
        guard.retain(|_, arc| std::sync::Arc::strong_count(arc) > 1);
    }
    std::sync::Arc::clone(
        guard
            .entry(db_path_str.to_owned())
            .or_insert_with(|| std::sync::Arc::new(std::sync::Mutex::new(()))),
    )
}

fn invalidate_forensics_ram_cache_for_db(db_path: &std::path::Path) {
    let key_prefix = db_path.display().to_string();
    if let Ok(mut guard) = forensics_report_ram_cache().lock() {
        guard.retain(|(p, _, _, _), _| p != &key_prefix);
    }
}

const HOLDING_SHIELD_CACHE_FILE: &str = ".holding_shield_cache_v1.json";
const HOLDING_SHIELD_CACHE_MAX_ENTRIES: usize = 4;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct HoldingShieldDiskCacheV1 {
    entries: Vec<(String, RealPortfolioShieldReportDto)>,
}

type HoldingShieldRamCacheMap =
    std::collections::HashMap<(String, String), RealPortfolioShieldReportDto>;

fn holding_shield_ram_cache() -> &'static std::sync::Mutex<HoldingShieldRamCacheMap> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<HoldingShieldRamCacheMap>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn invalidate_holding_shield_cache_for_db(db_path: &std::path::Path, brain_dir: &std::path::Path) {
    let key_prefix = db_path.display().to_string();
    if let Ok(mut guard) = holding_shield_ram_cache().lock() {
        guard.retain(|(p, _), _| p != &key_prefix);
    }
    let _ = std::fs::remove_file(brain_dir.join(HOLDING_SHIELD_CACHE_FILE));
}

fn sqlite_header_and_wal_fingerprint(path: &std::path::Path) -> String {
    use std::io::{Read, Seek, SeekFrom};

    let Ok(mut f) = std::fs::File::open(path) else {
        return "missing".to_owned();
    };
    let (len, mtime_ns) = f
        .metadata()
        .ok()
        .map(|md| {
            let mt = md
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0u128, |d| d.as_nanos());
            (md.len(), mt)
        })
        .unwrap_or((0, 0));
    let mut hdr = [0u8; 100];
    let n_hdr = f.read(&mut hdr).unwrap_or(0);
    let (chg_cnt, ver_valid) = if n_hdr >= 96 {
        (
            u32::from_be_bytes([hdr[24], hdr[25], hdr[26], hdr[27]]),
            u32::from_be_bytes([hdr[92], hdr[93], hdr[94], hdr[95]]),
        )
    } else {
        (0, 0)
    };

    let mut wal_os = path.as_os_str().to_os_string();
    wal_os.push("-wal");
    let wal_path = std::path::PathBuf::from(wal_os);
    let wal_part = if let Ok(mut wf) = std::fs::File::open(&wal_path) {
        let (wlen, wmtime) = wf
            .metadata()
            .ok()
            .map(|md| {
                let mt = md
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0u128, |d| d.as_nanos());
                (md.len(), mt)
            })
            .unwrap_or((0, 0));
        let mut tail = [0u8; 32];
        let n_tail = if wlen > 0 && wf.seek(SeekFrom::Start(wlen.saturating_sub(32))).is_ok() {
            wf.read(&mut tail).unwrap_or(0)
        } else {
            0
        };
        format!("{wlen}:{wmtime}:{}", hex::encode(&tail[..n_tail]))
    } else {
        "nowal".to_owned()
    };

    format!("{len}:{mtime_ns}:{chg_cnt}:{ver_valid}:{wal_part}")
}

#[derive(Debug, Clone)]
struct CachedPretradeSymbolTech {
    vni_gearbox_max_slots: Option<u8>,
    vnindex_below_sma50: bool,
    has_splits: bool,
    is_bo_cung: bool,
    k_prelim: f64,
    last_splits: f64,
    last_unadj: f64,
    close_splits_at_as_of: Option<f64>,
    split_k_at_as_of: f64,
    sma20_splits_at_as_of: Option<f64>,
    medio_keylevel_splits_at_as_of: Option<f64>,
    in_no_mans_land: bool,
    medio_trend: MedioTrendState,
    native_bb_state: Option<String>,
    native_bb_fomo_veto: bool,
    cycle_node: Option<u8>,
    vp60_valid: bool,
    vp60_val_price_splits: f64,
    vp60_next_hvn_above_splits: Option<f64>,
    prior_20d_high_unadj_vnd: Option<f64>,
    standalone_corp_audit: Option<sumi_yumeko_bridge::CorporateSafetyAuditDto>,
}

type PretradeTechCacheKey = (String, String, String, String);
type PretradeTechCacheMap =
    std::collections::HashMap<PretradeTechCacheKey, std::sync::Arc<CachedPretradeSymbolTech>>;

fn pretrade_symbol_tech_cache() -> &'static std::sync::Mutex<PretradeTechCacheMap> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<PretradeTechCacheMap>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// Evicts and shrinks all in-RAM personal forensics, holding-shield, and pre-trade technical
/// caches before full-market 16-year simulations (`[P0-08]`).
pub fn clear_personal_memory_ram_caches() {
    if let Ok(mut guard) = forensics_report_ram_cache().lock() {
        guard.clear();
        guard.shrink_to_fit();
    }
    if let Ok(mut guard) = holding_shield_ram_cache().lock() {
        guard.clear();
        guard.shrink_to_fit();
    }
    if let Ok(mut guard) = pretrade_symbol_tech_cache().lock() {
        guard.clear();
        guard.shrink_to_fit();
    }
}

fn resolve_market_candles_watermark_as_of(
    market_store: Option<&SqliteMarketStore>,
    as_of: &str,
) -> Option<String> {
    let st = market_store?;
    let cutoff_ms = parse_iso_ymd_days(as_of).map(|(_, _, _, d)| (d + 1) * 86_400_000 - 1);
    st.d1_candles_watermark_as_of(cutoff_ms).ok()
}

fn compute_pretrade_symbol_tech_watermark(
    st: &SqliteMarketStore,
    sym_key: &SymbolKey,
    as_of: &str,
) -> String {
    let cutoff_ms = parse_iso_ymd_days(as_of).map(|(_, _, _, d)| (d + 1) * 86_400_000 - 1);
    let base_wm = st.d1_candles_watermark_as_of(cutoff_ms).unwrap_or_default();
    let qmode = cutoff_ms.map_or(BarQueryMode::Init, |cut| BarQueryMode::Forward {
        before_ms: cut.saturating_add(1),
    });
    let tail_sig = |series: SeriesKey| -> String {
        st.query_bars(&series, qmode, 1)
            .ok()
            .and_then(|p| p.bars.last().copied())
            .map_or_else(
                || "0".to_owned(),
                |b| {
                    format!(
                        "{}:{:016x}:{:016x}",
                        b.timestamp,
                        b.close.to_bits(),
                        b.volume.to_bits()
                    )
                },
            )
    };
    let sym_s_sig = tail_sig(SeriesKey::new(sym_key, Interval::D1, Adjustment::Splits));
    let sym_u_sig = tail_sig(SeriesKey::new(
        sym_key,
        Interval::D1,
        Adjustment::Unadjusted,
    ));
    let vni_sig = ["HOSE:VNINDEX", "INDEX:VNINDEX"]
        .into_iter()
        .find_map(|cand| {
            let vni_sk = SymbolKey::parse(cand).ok()?;
            let s = tail_sig(SeriesKey::new(&vni_sk, Interval::D1, Adjustment::Splits));
            (s != "0").then_some(s)
        })
        .unwrap_or_else(|| "0".to_owned());
    let bctc_cnt = st.count_pit_quarterly_fundamentals().unwrap_or(0);
    let bctc_upd = st
        .max_pit_quarterly_fundamentals_updated_at_ms()
        .ok()
        .flatten()
        .unwrap_or(0);
    format!("{base_wm}|{sym_s_sig}|{sym_u_sig}|{vni_sig}|{bctc_cnt}:{bctc_upd}")
}

fn build_annual_nav_maps(
    ws: &RealPortfolioWorkspaceSnapshotDto,
    as_of: &str,
) -> (BTreeMap<i32, f64>, BTreeMap<i32, ForensicAnnualNavSpan>) {
    let as_of_year = parse_iso_ymd_days(as_of).map_or(2026, |(y, _, _, _)| y);
    let mut annual_nav_by_year = BTreeMap::new();
    let mut spans = BTreeMap::new();
    for row in &ws.annual_table {
        if row.year <= as_of_year {
            if let Some(y_nav) = row
                .nav_open_vnd
                .or(row.nav_end_vnd)
                .filter(|v| v.is_finite() && *v > 0.0)
            {
                annual_nav_by_year.insert(row.year, y_nav);
            }
            if row.nav_open_vnd.is_some() || row.nav_end_vnd.is_some() {
                spans.insert(
                    row.year,
                    ForensicAnnualNavSpan {
                        nav_open_vnd: row.nav_open_vnd,
                        nav_end_vnd: row.nav_end_vnd,
                    },
                );
            }
        }
    }
    (annual_nav_by_year, spans)
}

fn interpolate_workspace_nav_at_date(
    ws: &RealPortfolioWorkspaceSnapshotDto,
    date_ymd: &str,
) -> f64 {
    if date_ymd >= ws.as_of.as_str() && ws.nav_vnd > 0.0 {
        return ws.nav_vnd.max(1.0);
    }
    let (eff_nav, eff_max_sym_pct) = normalize_effective_portfolio_nav_and_cap(ws);
    let (annual_nav_by_year, annual_nav_spans_by_year) = build_annual_nav_maps(ws, date_ymd);
    if annual_nav_spans_by_year.is_empty() && annual_nav_by_year.is_empty() {
        return ws.opening_cash_vnd.unwrap_or(eff_nav).max(1.0);
    }
    let pol = ForensicAdvisorPolicy {
        reference_nav_vnd: ws.opening_cash_vnd.unwrap_or(eff_nav).max(100_000_000.0),
        max_symbol_allocation_pct: eff_max_sym_pct,
        annual_nav_by_year,
        annual_nav_spans_by_year,
        workspace_as_of: Some(ws.as_of.clone()),
        ..ForensicAdvisorPolicy::default()
    };
    pol.interpolate_nav_at_ymd(date_ymd)
}

fn normalize_effective_portfolio_nav_and_cap(ws: &RealPortfolioWorkspaceSnapshotDto) -> (f64, f64) {
    let nav = if ws.nav_vnd > 0.0 {
        ws.nav_vnd
    } else {
        ws.advisor_profile.nav_vnd.unwrap_or(500_000_000.0)
    }
    .max(1.0);
    let raw_cap = ws.advisor_profile.max_symbol_allocation_pct;
    let max_sym_pct = if raw_cap >= 24.9 {
        20.0
    } else {
        raw_cap.clamp(5.0, 100.0)
    };
    (nav, max_sym_pct)
}

fn yumeko_bridge_has_corporate_safety_rows(bridge: &YumekoReadOnlyBridge) -> bool {
    if !bridge.is_available() {
        return false;
    }
    let has_bctc_row = |conn: &rusqlite::Connection| -> bool {
        for tbl in [
            "symbol_valuation_snapshots",
            "qmv_symbol_ratios",
            "qmv_symbol_financials",
        ] {
            if sqlite_table_exists(conn, tbl).unwrap_or(false)
                && conn
                    .query_row(&format!("SELECT 1 FROM {tbl} LIMIT 1"), [], |_| Ok(true))
                    .optional()
                    .ok()
                    .flatten()
                    == Some(true)
            {
                return true;
            }
        }
        false
    };
    if bridge.sqlite_path().is_file()
        && let Ok(conn) = sumi_data::open_sqlite_readonly_zero_mutation(bridge.sqlite_path(), 2_000)
        && has_bctc_row(&conn)
    {
        return true;
    }
    if let Ok(Some(shared_conn)) = bridge.open_readonly_qmv_shared_conn()
        && has_bctc_row(&shared_conn)
    {
        return true;
    }
    false
}

fn map_instrument_kind(k: RealInstrumentKind) -> ForensicInstrumentKind {
    match k {
        RealInstrumentKind::Equity => ForensicInstrumentKind::Equity,
        RealInstrumentKind::Etf => ForensicInstrumentKind::Etf,
        RealInstrumentKind::CoveredWarrant => ForensicInstrumentKind::CoveredWarrant,
    }
}

impl SumiAgentMemoryStore {
    /// Returns `(previous_workspace_revision, latest_trade_date, total_tx_count)` for smart incremental vs full sync.
    /// Gracefully returns `(None, None, 0)` on `v3.3.1` read-only databases missing `v3.4` tables (`[B6]`).
    pub fn last_synced_personal_meta(
        &self,
    ) -> MemoryResult<(Option<String>, Option<String>, usize)> {
        let conn = self.connect_read()?;
        let rev: Option<String> = if sqlite_table_exists(&conn, "real_portfolio_workspace_state")? {
            conn.query_row(
                "SELECT workspace_revision FROM real_portfolio_workspace_state WHERE id = 1",
                [],
                |r| r.get(0),
            )
            .optional()?
        } else {
            None
        };
        let (max_dt, cnt) = if sqlite_table_exists(&conn, "real_broker_transactions")? {
            let dt: Option<String> = conn
                .query_row(
                    "SELECT MAX(trade_date) FROM real_broker_transactions",
                    [],
                    |r| r.get(0),
                )
                .optional()?
                .flatten();
            let c: i64 =
                conn.query_row("SELECT COUNT(*) FROM real_broker_transactions", [], |r| {
                    r.get(0)
                })?;
            (dt, c.max(0) as usize)
        } else {
            (None, 0)
        };
        Ok((rev, max_dt, cnt))
    }

    /// Atomically persists a synced Read-Only `FullPersonalGatewayBundle` into `sumi_agent_memory.sqlite`.
    /// Performs full table replacement inside a single SQLite transaction when `full_resync_performed == true`,
    /// or idempotent `INSERT OR REPLACE` on incremental sync.
    pub fn persist_personal_gateway_bundle(
        &self,
        bundle: &FullPersonalGatewayBundle,
    ) -> MemoryResult<PersonalPortfolioSyncSummaryDto> {
        let mut conn = self.connect()?;
        let tx = conn.transaction()?;

        let ws = &bundle.workspace;
        let ws_json = serde_json::to_string(ws)?;

        tx.execute(
            "INSERT INTO real_portfolio_workspace_state (
                id, workspace_revision, as_of, nav_vnd, cash_vnd, market_value_vnd,
                opening_date, opening_cash_vnd, borrowed_from_yumeko, synced_at_ms, workspace_json
             ) VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(id) DO UPDATE SET
                workspace_revision   = excluded.workspace_revision,
                as_of                = excluded.as_of,
                nav_vnd              = excluded.nav_vnd,
                cash_vnd             = excluded.cash_vnd,
                market_value_vnd     = excluded.market_value_vnd,
                opening_date         = excluded.opening_date,
                opening_cash_vnd     = excluded.opening_cash_vnd,
                borrowed_from_yumeko = excluded.borrowed_from_yumeko,
                synced_at_ms         = excluded.synced_at_ms,
                workspace_json       = excluded.workspace_json",
            params![
                ws.workspace_revision,
                ws.as_of,
                ws.nav_vnd,
                ws.cash_vnd,
                ws.market_value_vnd,
                ws.opening_date,
                ws.opening_cash_vnd,
                i32::from(ws.borrowed_from_yumeko),
                ws.synced_at_ms,
                ws_json,
            ],
        )?;

        if bundle.full_resync_performed {
            tx.execute("DELETE FROM real_broker_transactions", [])?;
        }

        {
            let mut stmt = tx.prepare(
                "INSERT OR REPLACE INTO real_broker_transactions (
                    tx_uid, upstream_id, trade_date, symbol, canonical_ticker, instrument_kind,
                    order_side, quantity, price_vnd, gross_amount_vnd, fee_vnd, tax_pit_vnd,
                    external_value_vnd, synced_at_ms
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            )?;
            for r in &bundle.transactions {
                stmt.execute(params![
                    r.tx_uid,
                    r.upstream_id,
                    r.trade_date,
                    r.symbol,
                    r.canonical_ticker,
                    r.instrument_kind.code(),
                    r.order_side,
                    r.quantity,
                    r.price_vnd,
                    r.gross_amount_vnd,
                    r.fee_vnd,
                    r.tax_pit_vnd,
                    r.external_value_vnd,
                    r.synced_at_ms,
                ])?;
            }
        }

        let prev_div: i64 = tx
            .query_row("SELECT COUNT(*) FROM real_broker_dividends", [], |r| {
                r.get(0)
            })
            .unwrap_or(0);

        if bundle.dividends_fetched_ok {
            tx.execute("DELETE FROM real_broker_dividends", [])?;
            let mut dstmt = tx.prepare(
                "INSERT OR REPLACE INTO real_broker_dividends (
                    div_uid, upstream_id, ex_or_pay_date, symbol, stock_shares, cash_vnd, synced_at_ms
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for d in &bundle.dividends {
                dstmt.execute(params![
                    d.div_uid,
                    d.upstream_id,
                    d.ex_or_pay_date,
                    d.symbol,
                    d.stock_shares,
                    d.cash_vnd,
                    d.synced_at_ms,
                ])?;
            }
        }

        let total_tx: i64 =
            tx.query_row("SELECT COUNT(*) FROM real_broker_transactions", [], |r| {
                r.get(0)
            })?;
        let total_div: i64 =
            tx.query_row("SELECT COUNT(*) FROM real_broker_dividends", [], |r| {
                r.get(0)
            })?;

        // `[N3]` Always purge `personal_forensics_cache` whenever full resync ran, any transactions/dividends
        // or market backfills arrived (even if upstream `workspace_revision` stayed constant), or when
        // `workspace_revision` / engine version (`forensics_v3.4.2`) no longer matches.
        let dividends_mutated =
            bundle.dividends_fetched_ok && (!bundle.dividends.is_empty() || prev_div != total_div);
        if bundle.full_resync_performed
            || !bundle.transactions.is_empty()
            || !bundle.dividends.is_empty()
            || dividends_mutated
            || !bundle.backfilled_symbols.is_empty()
        {
            tx.execute("DELETE FROM personal_forensics_cache", [])?;
        } else {
            let like_with_yumeko = format!(
                "{}%",
                build_forensics_cache_key_prefix(&ws.workspace_revision, true)
            );
            let like_without_yumeko = format!(
                "{}%",
                build_forensics_cache_key_prefix(&ws.workspace_revision, false)
            );
            tx.execute(
                "DELETE FROM personal_forensics_cache
                 WHERE workspace_revision NOT LIKE ?1 AND workspace_revision NOT LIKE ?2",
                params![like_with_yumeko, like_without_yumeko],
            )?;
        }
        tx.commit()?;
        invalidate_forensics_ram_cache_for_db(self.db_path());
        invalidate_holding_shield_cache_for_db(self.db_path(), &self.brain_dir);

        Ok(PersonalPortfolioSyncSummaryDto {
            workspace_revision: ws.workspace_revision.clone(),
            as_of: ws.as_of.clone(),
            nav_vnd: ws.nav_vnd,
            cash_vnd: ws.cash_vnd,
            open_holdings_count: ws.holdings.len(),
            total_transactions_stored: total_tx.max(0) as usize,
            total_dividends_stored: total_div.max(0) as usize,
            full_resync_performed: bundle.full_resync_performed,
            pages_fetched: bundle.pages_fetched,
            borrowed_from_yumeko_vault: ws.borrowed_from_yumeko,
            backfilled_symbols: bundle.backfilled_symbols.clone(),
            synced_at_ms: ws.synced_at_ms,
        })
    }

    pub fn load_cached_personal_portfolio(
        &self,
    ) -> MemoryResult<Option<RealPortfolioWorkspaceSnapshotDto>> {
        let conn = self.connect()?;
        if !sqlite_table_exists(&conn, "real_portfolio_workspace_state")? {
            return Ok(None);
        }
        let raw: Option<String> = conn
            .query_row(
                "SELECT workspace_json FROM real_portfolio_workspace_state WHERE id = 1",
                [],
                |r| r.get(0),
            )
            .optional()?;
        match raw {
            Some(s) => Ok(Some(serde_json::from_str(&s)?)),
            None => Ok(None),
        }
    }

    pub fn load_cached_broker_transactions(
        &self,
        from_date: Option<&str>,
        to_date: Option<&str>,
        symbol_filter: Option<&str>,
    ) -> MemoryResult<Vec<RealBrokerTransactionRecord>> {
        let conn = self.connect()?;
        if !sqlite_table_exists(&conn, "real_broker_transactions")? {
            return Ok(Vec::new());
        }
        let from_dt = from_date.unwrap_or("1970-01-01");
        let to_dt = to_date.unwrap_or("9999-12-31");
        let sym_clean = symbol_filter
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| {
                s.split(':')
                    .next_back()
                    .unwrap_or(s)
                    .trim()
                    .to_ascii_uppercase()
            });

        let mut stmt = conn.prepare(
            "SELECT tx_uid, upstream_id, trade_date, symbol, canonical_ticker, instrument_kind,
                    order_side, quantity, price_vnd, gross_amount_vnd, fee_vnd, tax_pit_vnd,
                    external_value_vnd, synced_at_ms
             FROM real_broker_transactions
             WHERE trade_date >= ?1 AND trade_date <= ?2
               AND (?3 IS NULL OR symbol = ?3 OR canonical_ticker = ?3)
             ORDER BY trade_date ASC, tx_uid ASC",
        )?;
        let rows = stmt.query_map(params![from_dt, to_dt, sym_clean], |r| {
            let kind_raw: String = r.get(5)?;
            Ok(RealBrokerTransactionRecord {
                tx_uid: r.get(0)?,
                upstream_id: r.get(1)?,
                trade_date: r.get(2)?,
                symbol: r.get(3)?,
                canonical_ticker: r.get(4)?,
                instrument_kind: RealInstrumentKind::from_code(&kind_raw),
                order_side: r.get(6)?,
                quantity: r.get(7)?,
                price_vnd: r.get(8)?,
                gross_amount_vnd: r.get(9)?,
                fee_vnd: r.get(10)?,
                tax_pit_vnd: r.get(11)?,
                external_value_vnd: r.get(12)?,
                synced_at_ms: r.get(13)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn load_cached_broker_dividends(
        &self,
        to_date: Option<&str>,
    ) -> MemoryResult<Vec<RealBrokerDividendRecord>> {
        let conn = self.connect()?;
        if !sqlite_table_exists(&conn, "real_broker_dividends")? {
            return Ok(Vec::new());
        }
        let to_dt = to_date.unwrap_or("9999-12-31");
        let mut stmt = conn.prepare(
            "SELECT div_uid, upstream_id, ex_or_pay_date, symbol, stock_shares, cash_vnd, synced_at_ms
             FROM real_broker_dividends
             WHERE ex_or_pay_date <= ?1
             ORDER BY ex_or_pay_date ASC, div_uid ASC",
        )?;
        let rows = stmt.query_map(params![to_dt], |r| {
            Ok(RealBrokerDividendRecord {
                div_uid: r.get(0)?,
                upstream_id: r.get(1)?,
                ex_or_pay_date: r.get(2)?,
                symbol: r.get(3)?,
                stock_shares: r.get(4)?,
                cash_vnd: r.get(5)?,
                synced_at_ms: r.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Evaluates the real-time `Khiên Bảo Vệ Danh Mục` (`RealPortfolioShieldReportDto`)
    /// projecting each open holding's `Engine A` average cost onto `Medio Keylevel` & `SMA20/SMA50`
    /// via the Unified Read-Only Portfolio Resolver (`0` `personal:write`, Guardrail #6 & Spec §6.2).
    pub fn evaluate_personal_holding_shield(
        &self,
        market_store: Option<&SqliteMarketStore>,
        as_of: &str,
    ) -> MemoryResult<RealPortfolioShieldReportDto> {
        let cache_key = self.build_holding_shield_cache_key(market_store, as_of)?;
        let db_key = self.db_path().display().to_string();
        if let Ok(guard) = holding_shield_ram_cache().lock()
            && let Some(hit) = guard.get(&(db_key.clone(), cache_key.clone()))
        {
            return Ok(hit.clone());
        }
        let disk_cache_path = self.brain_dir.join(HOLDING_SHIELD_CACHE_FILE);
        if let Ok(raw) = std::fs::read_to_string(&disk_cache_path)
            && let Ok(parsed) = serde_json::from_str::<HoldingShieldDiskCacheV1>(&raw)
            && let Some((_, hit)) = parsed.entries.into_iter().find(|(k, _)| k == &cache_key)
            && !(market_store.is_some()
                && hit
                    .holdings
                    .iter()
                    .any(|h| h.current_close_splits.is_some() && h.day_change_pct.is_none()))
        {
            if let Ok(mut guard) = holding_shield_ram_cache().lock() {
                if guard.len() >= 128 {
                    guard.clear();
                }
                guard.insert((db_key, cache_key), hit.clone());
            }
            return Ok(hit);
        }

        let computed = self.evaluate_personal_holding_shield_uncached(market_store, as_of)?;

        if let Ok(mut guard) = holding_shield_ram_cache().lock() {
            if guard.len() >= 128 {
                guard.clear();
            }
            guard.insert((db_key, cache_key.clone()), computed.clone());
        }
        if !self.readonly && self.brain_dir.is_dir() {
            let mut disk = std::fs::read_to_string(&disk_cache_path)
                .ok()
                .and_then(|s| serde_json::from_str::<HoldingShieldDiskCacheV1>(&s).ok())
                .unwrap_or_default();
            disk.entries.retain(|(k, _)| k != &cache_key);
            disk.entries.insert(0, (cache_key, computed.clone()));
            if disk.entries.len() > HOLDING_SHIELD_CACHE_MAX_ENTRIES {
                disk.entries.truncate(HOLDING_SHIELD_CACHE_MAX_ENTRIES);
            }
            if let Ok(serialized) = serde_json::to_string(&disk) {
                let _ = crate::write_if_changed(&disk_cache_path, &serialized);
            }
        }
        Ok(computed)
    }

    fn build_holding_shield_cache_key(
        &self,
        market_store: Option<&SqliteMarketStore>,
        as_of: &str,
    ) -> MemoryResult<String> {
        let conn = self.connect_read()?;
        let ws_stamp = if sqlite_table_exists(&conn, "real_portfolio_workspace_state")? {
            let row: Option<(String, String, i64, String)> = conn
                .query_row(
                    "SELECT workspace_revision, as_of, synced_at_ms, workspace_json
                     FROM real_portfolio_workspace_state WHERE id = 1",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()?;
            match row {
                Some((rev, dt, ts, json)) => {
                    format!("{rev}:{dt}:{ts}:{}", crate::sha256_str(&json))
                }
                None => "empty".to_owned(),
            }
        } else {
            "notbl".to_owned()
        };
        let tx_stamp = if sqlite_table_exists(&conn, "real_broker_transactions")? {
            let (cnt, qsum, gsum, max_ts, max_dt): (i64, f64, f64, i64, String) = conn.query_row(
                "SELECT COUNT(*),
                        COALESCE(SUM(quantity), 0.0),
                        COALESCE(SUM(gross_amount_vnd), 0.0),
                        COALESCE(MAX(synced_at_ms), 0),
                        COALESCE(MAX(trade_date), '')
                 FROM real_broker_transactions",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?;
            format!("{cnt}:{qsum:.4}:{gsum:.2}:{max_ts}:{max_dt}")
        } else {
            "0".to_owned()
        };
        let div_stamp = if sqlite_table_exists(&conn, "real_broker_dividends")? {
            let (cnt, ssum, csum, max_ts, max_dt): (i64, f64, f64, i64, String) = conn.query_row(
                "SELECT COUNT(*),
                        COALESCE(SUM(stock_shares), 0.0),
                        COALESCE(SUM(cash_vnd), 0.0),
                        COALESCE(MAX(synced_at_ms), 0),
                        COALESCE(MAX(ex_or_pay_date), '')
                 FROM real_broker_dividends",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?;
            format!("{cnt}:{ssum:.4}:{csum:.2}:{max_ts}:{max_dt}")
        } else {
            "0".to_owned()
        };
        let mkt_stamp = match market_store {
            Some(st) => {
                let cutoff_ms = parse_iso_ymd_days(as_of)
                    .map(|(_, _, _, d)| d.saturating_add(2).saturating_mul(86_400_000));
                let d1_wm = st.d1_candles_watermark_as_of(cutoff_ms).unwrap_or_default();
                let bctc_wm = st.pit_bctc_watermark_as_of(cutoff_ms).unwrap_or_default();
                format!("d1={d1_wm}|bctc={bctc_wm}")
            }
            None => "no_mkt".to_owned(),
        };
        let ymk_stamp = resolve_companion_yumeko_bridge_for_memory_db(self.db_path()).map_or_else(
            || "no_ymk".to_owned(),
            |b| sqlite_header_and_wal_fingerprint(b.sqlite_path()),
        );
        Ok(format!(
            "v450_shield_v2|as_of={as_of}|ws={ws_stamp}|tx={tx_stamp}|div={div_stamp}|mkt={mkt_stamp}|ymk={ymk_stamp}"
        ))
    }

    fn evaluate_personal_holding_shield_uncached(
        &self,
        market_store: Option<&SqliteMarketStore>,
        as_of: &str,
    ) -> MemoryResult<RealPortfolioShieldReportDto> {
        let (_, _, total_tx) = self.last_synced_personal_meta()?;
        let yumeko_ro_snap = resolve_companion_yumeko_bridge_for_memory_db(self.db_path())
            .and_then(|b| {
                b.read_unified_portfolio_holdings_as_of(Some(as_of))
                    .ok()
                    .flatten()
            });

        let mut yumeko_ro_meta: BTreeMap<String, (Option<String>, Option<String>)> =
            BTreeMap::new();
        if let Some((_, ref y_items)) = yumeko_ro_snap {
            for (sym, dto) in y_items {
                if dto.sleeve_style.is_some() || dto.bctc_game_basket.is_some() {
                    yumeko_ro_meta.insert(
                        sym.trim().to_ascii_uppercase(),
                        (dto.sleeve_style.clone(), dto.bctc_game_basket.clone()),
                    );
                }
            }
        }
        let y_snap_nav = yumeko_ro_snap
            .as_ref()
            .and_then(|(_, items)| items.iter().find_map(|(_, d)| d.portfolio_nav_vnd))
            .filter(|v| v.is_finite() && *v > 0.0);
        let y_snap_cash = yumeko_ro_snap
            .as_ref()
            .and_then(|(_, items)| items.iter().find_map(|(_, d)| d.portfolio_cash_vnd))
            .filter(|v| v.is_finite() && *v >= 0.0);
        let vni_latest_ymd = resolve_vnindex_latest_candle_ymd_as_of(market_store, as_of);

        let Some(ws) = self.load_cached_personal_portfolio()? else {
            if let Some((y_eff_as_of, y_items)) = yumeko_ro_snap {
                let converted = dm01_holdings_to_real_holding_items(&y_items);
                let mkt_val: f64 = converted.iter().map(|h| h.market_value_vnd.max(0.0)).sum();
                let nav = y_snap_nav.unwrap_or(mkt_val).max(1.0);
                let max_sym_pct = 20.0_f64;
                let mut shield_items = Vec::with_capacity(converted.len());
                let mut urgent_alert_count = 0usize;
                for h in &converted {
                    if h.quantity <= 0.0 {
                        continue;
                    }
                    let sym_up = h.symbol.trim().to_ascii_uppercase();
                    let ro_meta = yumeko_ro_meta.get(&sym_up);
                    let sleeve_ref = ro_meta.and_then(|(sl, _)| sl.as_deref());
                    let mut item = build_holding_shield_item_with_vni(
                        h,
                        nav,
                        max_sym_pct,
                        market_store,
                        as_of,
                        &y_eff_as_of,
                        sleeve_ref,
                        vni_latest_ymd.as_deref(),
                    );
                    if let Some((sl, bk)) = ro_meta {
                        item.sleeve_style = sl.clone();
                        item.bctc_game_basket = bk.clone();
                        if let Some(s) = sl {
                            item.shield_note_vi.push_str(&format!(
                                " [Khẩu quyết #4: rổ {s}{}]",
                                bk.as_deref().map(|b| format!(" · {b}")).unwrap_or_default()
                            ));
                        }
                    }
                    if item.bctc_game_basket.is_none() {
                        item.bctc_game_basket = Some(infer_fallback_bctc_game_basket(
                            &item.symbol,
                            item.sleeve_style.as_deref(),
                            market_store,
                            as_of,
                        ));
                    }
                    if item.action_tier == "ACTION_BREACH_SL"
                        || item.shield_stance == "CANH_BAO_SAT_SL"
                    {
                        urgent_alert_count += 1;
                    }
                    shield_items.push(item);
                }
                let orig_mkt_sum: f64 = converted
                    .iter()
                    .filter(|h| h.quantity > 0.0)
                    .map(|h| h.market_value_vnd.max(0.0))
                    .sum();
                let mkt_sum: f64 = shield_items
                    .iter()
                    .map(|i| i.market_value_vnd.max(0.0))
                    .sum();
                let delta_mkt = mkt_sum - orig_mkt_sum;
                let (eff_nav_out, eff_cash_out) = if let Some(yn) = y_snap_nav {
                    let yn_adj = (yn + delta_mkt).max(mkt_sum);
                    let yc = y_snap_cash.unwrap_or_else(|| (yn_adj - mkt_sum).max(0.0));
                    (yn_adj, yc)
                } else if let Some(yc) = y_snap_cash {
                    (mkt_sum + yc, yc)
                } else {
                    (mkt_sum.max(mkt_val), 0.0)
                };
                if (eff_nav_out - nav).abs() > 1.0 {
                    for item in &mut shield_items {
                        item.nav_weight_pct =
                            (item.market_value_vnd / eff_nav_out.max(1.0)) * 100.0;
                        item.exceeds_max_weight_cap = item.nav_weight_pct > max_sym_pct + 0.05;
                    }
                }
                let cash_ratio_pct =
                    ((eff_cash_out / eff_nav_out.max(1.0)) * 100.0).clamp(0.0, 100.0);
                let cash_buffer_ok = if y_snap_nav.is_some() || y_snap_cash.is_some() {
                    cash_ratio_pct + 0.05 >= 10.0
                } else {
                    true
                };
                sort_holding_shield_items_surgically(&mut shield_items);
                let day_pnl_total_vnd: f64 = shield_items
                    .iter()
                    .filter_map(|i| i.day_pnl_vnd)
                    .filter(|v| v.is_finite())
                    .sum();
                let prev_nav_vnd = if eff_nav_out - day_pnl_total_vnd > 1.0 {
                    eff_nav_out - day_pnl_total_vnd
                } else {
                    eff_nav_out.max(1.0)
                };
                let day_pnl_pct_nav = if eff_nav_out > 0.0 && !shield_items.is_empty() {
                    (day_pnl_total_vnd / prev_nav_vnd) * 100.0
                } else {
                    0.0
                };
                let summary_vi = format!(
                    "Khiên Danh Mục (Read-Only Yumeko <= {y_eff_as_of}): đang giữ {} mã.",
                    shield_items.len()
                );
                return Ok(RealPortfolioShieldReportDto {
                    synced: true,
                    workspace_revision: Some(format!("yumeko_ro_{y_eff_as_of}")),
                    as_of: y_eff_as_of,
                    nav_vnd: eff_nav_out,
                    cash_vnd: eff_cash_out,
                    cash_ratio_pct,
                    min_cash_buffer_pct: 10.0,
                    max_symbol_allocation_pct: max_sym_pct,
                    cash_buffer_ok,
                    borrowed_from_yumeko_vault: true,
                    synced_at_ms: None,
                    total_transactions_2021_2026: total_tx,
                    holdings: shield_items,
                    urgent_alert_count,
                    summary_vi,
                    day_pnl_total_vnd,
                    day_pnl_pct_nav,
                });
            }
            return Ok(RealPortfolioShieldReportDto {
                synced: false,
                workspace_revision: None,
                as_of: as_of.to_owned(),
                nav_vnd: 0.0,
                cash_vnd: 0.0,
                cash_ratio_pct: 100.0,
                min_cash_buffer_pct: 10.0,
                max_symbol_allocation_pct: 20.0,
                cash_buffer_ok: true,
                borrowed_from_yumeko_vault: false,
                synced_at_ms: None,
                total_transactions_2021_2026: total_tx,
                holdings: Vec::new(),
                urgent_alert_count: 0,
                summary_vi: "Chưa đồng bộ Danh mục từ Doraemi/Yumeko. Bấm `Đồng bộ Danh mục` để kết nối Read-Only lịch sử 2021–2026.".to_owned(),
                day_pnl_total_vnd: 0.0,
                day_pnl_pct_nav: 0.0,
            });
        };

        let (live_nav, max_sym_pct) = normalize_effective_portfolio_nav_and_cap(&ws);
        let min_cash_pct = ws.advisor_profile.min_cash_buffer_pct.clamp(0.0, 90.0);

        let (mut pit_effective_as_of, mut pit_holdings) = if as_of >= ws.as_of.as_str() {
            let mut live = ws.holdings.clone();
            if as_of > ws.as_of.as_str()
                || live
                    .iter()
                    .any(|h| h.sellable_qty.is_none() || h.locked_t2_qty.is_none())
            {
                let txs = self.load_cached_broker_transactions(None, Some(as_of), None)?;
                sumi_data::refresh_pit_vsd_t2_split_for_holdings(&ws, &mut live, &txs, as_of);
            }
            (ws.as_of.clone(), live)
        } else {
            let txs = self.load_cached_broker_transactions(None, Some(as_of), None)?;
            let divs = self.load_cached_broker_dividends(Some(as_of))?;
            sumi_data::reconstruct_pit_holdings_from_ledger_as_of(
                &ws,
                &txs,
                &divs,
                market_store,
                Some(as_of),
            )
        };
        let mut borrowed_from_yumeko = ws.borrowed_from_yumeko;
        let mut overrode_with_newer_yumeko = false;
        if let Some((y_eff_as_of, y_items)) = yumeko_ro_snap
            && y_eff_as_of.as_str() <= as_of
            && y_eff_as_of.as_str() > pit_effective_as_of.as_str()
        {
            pit_effective_as_of = y_eff_as_of;
            pit_holdings = dm01_holdings_to_real_holding_items(&y_items);
            borrowed_from_yumeko = true;
            overrode_with_newer_yumeko = true;
        }

        let prelim_nav = if overrode_with_newer_yumeko {
            if let Some(yn) = y_snap_nav {
                yn.max(1.0)
            } else {
                let pit_mkt_est: f64 = pit_holdings
                    .iter()
                    .map(|h| h.market_value_vnd.max(0.0))
                    .sum();
                pit_mkt_est.max(live_nav).max(1.0)
            }
        } else if as_of >= ws.as_of.as_str() {
            live_nav
        } else {
            let pit_mkt_est: f64 = pit_holdings
                .iter()
                .map(|h| h.market_value_vnd.max(0.0))
                .sum();
            interpolate_workspace_nav_at_date(&ws, as_of)
                .max(pit_mkt_est)
                .max(1.0)
        };

        let mut shield_items = Vec::with_capacity(pit_holdings.len());
        let mut urgent_alert_count = 0usize;

        for h in &pit_holdings {
            if h.quantity <= 0.0 {
                continue;
            }
            let sym_up = h.symbol.trim().to_ascii_uppercase();
            let ro_meta = yumeko_ro_meta.get(&sym_up);
            let sleeve_ref = ro_meta.and_then(|(sl, _)| sl.as_deref());
            let mut item = build_holding_shield_item_with_vni(
                h,
                prelim_nav,
                max_sym_pct,
                market_store,
                as_of,
                &pit_effective_as_of,
                sleeve_ref,
                vni_latest_ymd.as_deref(),
            );
            if let Some((sl, bk)) = ro_meta {
                item.sleeve_style = sl.clone();
                item.bctc_game_basket = bk.clone();
                if let Some(s) = sl {
                    item.shield_note_vi.push_str(&format!(
                        " [Khẩu quyết #4: rổ {s}{}]",
                        bk.as_deref().map(|b| format!(" · {b}")).unwrap_or_default()
                    ));
                }
            }
            if item.bctc_game_basket.is_none() {
                item.bctc_game_basket = Some(infer_fallback_bctc_game_basket(
                    &item.symbol,
                    item.sleeve_style.as_deref(),
                    market_store,
                    as_of,
                ));
            }
            if item.action_tier == "ACTION_BREACH_SL" || item.shield_stance == "CANH_BAO_SAT_SL" {
                urgent_alert_count += 1;
            }
            shield_items.push(item);
        }

        let orig_pit_mkt_sum: f64 = pit_holdings
            .iter()
            .filter(|h| h.quantity > 0.0)
            .map(|h| h.market_value_vnd.max(0.0))
            .sum();
        let mkt_sum: f64 = shield_items
            .iter()
            .map(|i| i.market_value_vnd.max(0.0))
            .sum();
        let delta_mkt = mkt_sum - orig_pit_mkt_sum;
        let (eff_nav_out, eff_cash_out) = if overrode_with_newer_yumeko {
            if let Some(yn) = y_snap_nav {
                let yn_adj = (yn + delta_mkt).max(mkt_sum);
                let yc = y_snap_cash.unwrap_or_else(|| (yn_adj - mkt_sum).max(0.0));
                (yn_adj, yc)
            } else if let Some(yc) = y_snap_cash {
                (mkt_sum + yc, yc)
            } else if as_of >= ws.as_of.as_str() {
                ((ws.nav_vnd + delta_mkt).max(mkt_sum), ws.cash_vnd)
            } else {
                let nav_i = prelim_nav.max(mkt_sum);
                (nav_i, (nav_i - mkt_sum).max(0.0))
            }
        } else if as_of >= ws.as_of.as_str() {
            ((ws.nav_vnd + delta_mkt).max(mkt_sum), ws.cash_vnd)
        } else {
            let nav_i = prelim_nav.max(mkt_sum);
            (nav_i, (nav_i - mkt_sum).max(0.0))
        };
        if (eff_nav_out - prelim_nav).abs() > 1.0 {
            for item in &mut shield_items {
                item.nav_weight_pct = (item.market_value_vnd / eff_nav_out.max(1.0)) * 100.0;
                item.exceeds_max_weight_cap = item.nav_weight_pct > max_sym_pct + 0.05;
            }
        }
        let cash_ratio_pct = ((eff_cash_out / eff_nav_out.max(1.0)) * 100.0).clamp(0.0, 100.0);
        let cash_buffer_ok = cash_ratio_pct + 0.05 >= min_cash_pct;

        sort_holding_shield_items_surgically(&mut shield_items);

        let summary_vi = if shield_items.is_empty() {
            format!(
                "Danh mục đang cầm 100% tiền mặt ({:.1} triệu VND) · Tổng cộng {} giao dịch lịch sử 2021–2026 đã đồng bộ.",
                eff_cash_out / 1_000_000.0,
                total_tx
            )
        } else if urgent_alert_count == 0 {
            format!(
                "Khiên Danh Mục an toàn: đang giữ {} mã (Tiền mặt {:.1}% NAV) · Tất cả đều nằm trên mốc bảo vệ cấu trúc.",
                shield_items.len(),
                cash_ratio_pct
            )
        } else {
            format!(
                "Cần chú ý {} cảnh báo trên {} mã đang giữ (Tiền mặt {:.1}% NAV) — kiểm tra ngay đường Stop-Loss Keylevel trên biểu đồ!",
                urgent_alert_count,
                shield_items.len(),
                cash_ratio_pct
            )
        };

        let day_pnl_total_vnd: f64 = shield_items
            .iter()
            .filter_map(|i| i.day_pnl_vnd)
            .filter(|v| v.is_finite())
            .sum();
        let prev_nav_vnd = if eff_nav_out - day_pnl_total_vnd > 1.0 {
            eff_nav_out - day_pnl_total_vnd
        } else {
            eff_nav_out.max(1.0)
        };
        let day_pnl_pct_nav = if eff_nav_out > 0.0 && !shield_items.is_empty() {
            (day_pnl_total_vnd / prev_nav_vnd) * 100.0
        } else {
            0.0
        };

        Ok(RealPortfolioShieldReportDto {
            synced: true,
            workspace_revision: Some(ws.workspace_revision),
            as_of: pit_effective_as_of,
            nav_vnd: eff_nav_out,
            cash_vnd: eff_cash_out,
            cash_ratio_pct,
            min_cash_buffer_pct: min_cash_pct,
            max_symbol_allocation_pct: max_sym_pct,
            cash_buffer_ok,
            borrowed_from_yumeko_vault: borrowed_from_yumeko,
            synced_at_ms: Some(ws.synced_at_ms),
            total_transactions_2021_2026: total_tx,
            holdings: shield_items,
            urgent_alert_count,
            summary_vi,
            day_pnl_total_vnd,
            day_pnl_pct_nav,
        })
    }

    /// Runs (or serves from fresh RAM / SQLite cache when `workspace_revision`, `PERSONAL_FORENSICS_CACHE_ENGINE_VERSION`,
    /// `has_yumeko_corp_safety`, `tx_count`, and `as_of` match) the full `2021–2026` Dual-Plane Personal
    /// Trade Forensics Engine strictly `PIT <= as_of`.
    pub fn compute_personal_forensics(
        &self,
        market_store: Option<&SqliteMarketStore>,
        yumeko_bridge: Option<&YumekoReadOnlyBridge>,
        as_of: &str,
        allow_cache_write: bool,
    ) -> MemoryResult<PersonalForensicsFullReport> {
        self.compute_personal_forensics_arc(market_store, yumeko_bridge, as_of, allow_cache_write)
            .map(|arc| (*arc).clone())
    }

    /// Shared `Arc` hot-path accessor for [`Self::compute_personal_forensics`], avoiding repeated
    /// JSON deserialization and `Vec<RealTradeCampaign>` deep-clones on per-keystroke Pre-Trade Guard checks.
    pub fn compute_personal_forensics_arc(
        &self,
        market_store: Option<&SqliteMarketStore>,
        yumeko_bridge: Option<&YumekoReadOnlyBridge>,
        as_of: &str,
        allow_cache_write: bool,
    ) -> MemoryResult<std::sync::Arc<PersonalForensicsFullReport>> {
        let (rev_opt, _, tx_cnt) = self.last_synced_personal_meta()?;
        let cur_rev = rev_opt.clone().unwrap_or_else(|| "empty".to_owned());
        let candles_wm_opt = resolve_market_candles_watermark_as_of(market_store, as_of);
        let prefix_with_yumeko = build_forensics_cache_key_prefix(&cur_rev, true);
        let key_with_yumeko = build_forensics_cache_key(&cur_rev, true, candles_wm_opt.as_deref());
        let db_path_str = self.db_path().display().to_string();
        let can_ram_cache = self.db_path().is_file();

        let local_pit_bctc_ready = market_store
            .and_then(|st| st.count_pit_quarterly_fundamentals().ok())
            .unwrap_or(0)
            > 0;
        let has_any_safety_source = local_pit_bctc_ready
            || yumeko_bridge.is_some_and(yumeko_bridge_has_corporate_safety_rows);
        let transient_ram_key = (!allow_cache_write && can_ram_cache).then(|| {
            (
                db_path_str.clone(),
                format!(
                    "replay_ro|{}|safety={}|wm={}",
                    cur_rev,
                    has_any_safety_source,
                    candles_wm_opt.as_deref().unwrap_or("none")
                ),
                as_of.to_owned(),
                tx_cnt,
            )
        });

        let check_cached =
            || -> MemoryResult<Option<std::sync::Arc<PersonalForensicsFullReport>>> {
                let conn = self.connect()?;
                if sqlite_table_exists(&conn, "personal_forensics_cache")? {
                    let matched_rev_yumeko: Option<String> = if candles_wm_opt.is_some() {
                        conn.query_row(
                            "SELECT workspace_revision FROM personal_forensics_cache
                         WHERE id = 1 AND workspace_revision = ?1 AND as_of = ?2 AND tx_count = ?3",
                            params![key_with_yumeko, as_of, tx_cnt as i64],
                            |r| r.get::<_, String>(0),
                        )
                        .optional()?
                    } else {
                        let like_pat = format!("{prefix_with_yumeko}%");
                        conn.query_row(
                        "SELECT workspace_revision FROM personal_forensics_cache
                         WHERE id = 1 AND workspace_revision LIKE ?1 AND as_of = ?2 AND tx_count = ?3",
                        params![like_pat, as_of, tx_cnt as i64],
                        |r| r.get::<_, String>(0),
                    )
                    .optional()?
                    };
                    if let Some(m_rev) = matched_rev_yumeko {
                        let ram_k = (db_path_str.clone(), m_rev.clone(), as_of.to_owned(), tx_cnt);
                        if can_ram_cache
                            && let Ok(guard) = forensics_report_ram_cache().lock()
                            && let Some(hit) = guard.get(&ram_k)
                        {
                            return Ok(Some(std::sync::Arc::clone(hit)));
                        }
                        let cached_json: Option<String> = conn
                        .query_row(
                            "SELECT report_json FROM personal_forensics_cache
                             WHERE id = 1 AND workspace_revision = ?1 AND as_of = ?2 AND tx_count = ?3",
                            params![m_rev, as_of, tx_cnt as i64],
                            |r| r.get::<_, String>(0),
                        )
                        .optional()?;
                        if let Some(js) = cached_json
                            && let Ok(parsed) =
                                serde_json::from_str::<PersonalForensicsFullReport>(&js)
                        {
                            let arc = std::sync::Arc::new(parsed);
                            if can_ram_cache
                                && let Ok(mut guard) = forensics_report_ram_cache().lock()
                            {
                                if guard.len() >= MAX_FORENSICS_RAM_CACHE_ENTRIES {
                                    guard.clear();
                                }
                                guard.insert(ram_k, std::sync::Arc::clone(&arc));
                            }
                            return Ok(Some(arc));
                        }
                    }

                    if !has_any_safety_source {
                        let prefix_without_yumeko =
                            build_forensics_cache_key_prefix(&cur_rev, false);
                        let key_without_yumeko =
                            build_forensics_cache_key(&cur_rev, false, candles_wm_opt.as_deref());
                        let matched_rev_no_yumeko: Option<String> = if candles_wm_opt.is_some() {
                            conn.query_row(
                            "SELECT workspace_revision FROM personal_forensics_cache
                             WHERE id = 1 AND workspace_revision = ?1 AND as_of = ?2 AND tx_count = ?3",
                            params![key_without_yumeko, as_of, tx_cnt as i64],
                            |r| r.get::<_, String>(0),
                        )
                        .optional()?
                        } else {
                            let like_pat = format!("{prefix_without_yumeko}%");
                            conn.query_row(
                            "SELECT workspace_revision FROM personal_forensics_cache
                             WHERE id = 1 AND workspace_revision LIKE ?1 AND as_of = ?2 AND tx_count = ?3",
                            params![like_pat, as_of, tx_cnt as i64],
                            |r| r.get::<_, String>(0),
                        )
                        .optional()?
                        };
                        if let Some(m_rev) = matched_rev_no_yumeko {
                            let ram_k =
                                (db_path_str.clone(), m_rev.clone(), as_of.to_owned(), tx_cnt);
                            if can_ram_cache
                                && let Ok(guard) = forensics_report_ram_cache().lock()
                                && let Some(hit) = guard.get(&ram_k)
                            {
                                return Ok(Some(std::sync::Arc::clone(hit)));
                            }
                            let cached_json: Option<String> = conn
                            .query_row(
                                "SELECT report_json FROM personal_forensics_cache
                                 WHERE id = 1 AND workspace_revision = ?1 AND as_of = ?2 AND tx_count = ?3",
                                params![m_rev, as_of, tx_cnt as i64],
                                |r| r.get::<_, String>(0),
                            )
                            .optional()?;
                            if let Some(js) = cached_json
                                && let Ok(parsed) =
                                    serde_json::from_str::<PersonalForensicsFullReport>(&js)
                            {
                                let arc = std::sync::Arc::new(parsed);
                                if can_ram_cache
                                    && let Ok(mut guard) = forensics_report_ram_cache().lock()
                                {
                                    if guard.len() >= MAX_FORENSICS_RAM_CACHE_ENTRIES {
                                        guard.clear();
                                    }
                                    guard.insert(ram_k, std::sync::Arc::clone(&arc));
                                }
                                return Ok(Some(arc));
                            }
                        }
                    }
                }
                if let Some(ref tk) = transient_ram_key
                    && let Ok(guard) = forensics_report_ram_cache().lock()
                    && let Some(hit) = guard.get(tk)
                {
                    return Ok(Some(std::sync::Arc::clone(hit)));
                }
                Ok(None)
            };

        if let Some(hit) = check_cached()? {
            return Ok(hit);
        }

        // Per-DB single-flight mutex: prevents concurrent cold-boot threads (`forensics_report` +
        // `pretrade_guard ×2`) from computing and allocating multiple BCTC/series sets in parallel (`[P0-08]`).
        let sf_lock = forensics_single_flight_lock_for_db(&db_path_str);
        let _sf_guard = sf_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(hit) = check_cached()? {
            return Ok(hit);
        }

        let ws_opt = self.load_cached_personal_portfolio()?;
        let raw_txs = self.load_cached_broker_transactions(None, Some(as_of), None)?;
        let raw_divs = self.load_cached_broker_dividends(Some(as_of))?;

        let mut openings = Vec::new();
        let mut contributions = Vec::new();
        let mut policy = ForensicAdvisorPolicy::default();

        if let Some(ws) = &ws_opt {
            let open_dt = ws
                .opening_date
                .clone()
                .unwrap_or_else(|| "2021-01-01".to_owned());
            for op in &ws.opening_positions {
                openings.push(ForensicOpeningPositionInput {
                    symbol: op.symbol.clone(),
                    canonical_ticker: op.canonical_ticker.clone(),
                    quantity: op.quantity,
                    basis_vnd: op.basis_vnd,
                    opening_date: open_dt.clone(),
                });
            }
            // Strictly `PIT <= as_of`: `ws.contributions` is cumulative up to `ws.as_of`.
            // Never pass `ws.contributions` when evaluating an earlier `as_of < ws.as_of`
            // so future 2025/2026 gains/dividends cannot leak backward into 2021..2023 campaigns!
            let mut current_holding_quantities = BTreeMap::new();
            let mut current_holding_prices_vnd = BTreeMap::new();
            if as_of >= ws.as_of.as_str() {
                for c in &ws.contributions {
                    contributions.push(ForensicSymbolContributionInput {
                        symbol: c.symbol.clone(),
                        realized_pnl_vnd: c.realized_pnl_vnd,
                        cash_dividends_vnd: c.cash_dividends_vnd,
                        broker_costs_vnd: c.broker_costs_vnd,
                        period_start: ws.period_start.clone(),
                    });
                }
                for h in &ws.holdings {
                    if h.quantity > 0.0 {
                        let sym_up = h.symbol.trim().to_ascii_uppercase();
                        current_holding_quantities.insert(sym_up.clone(), h.quantity);
                        if h.market_price_vnd > 0.0 {
                            current_holding_prices_vnd.insert(sym_up, h.market_price_vnd);
                        }
                    }
                }
            } else {
                let (_, pit_holdings) = sumi_data::reconstruct_pit_holdings_from_ledger_as_of(
                    ws,
                    &raw_txs,
                    &raw_divs,
                    market_store,
                    Some(as_of),
                );
                for h in &pit_holdings {
                    if h.quantity > 0.0 {
                        let sym_up = h.symbol.trim().to_ascii_uppercase();
                        current_holding_quantities.insert(sym_up.clone(), h.quantity);
                        if h.market_price_vnd > 0.0 {
                            current_holding_prices_vnd.insert(sym_up, h.market_price_vnd);
                        }
                    }
                }
            }
            let (annual_nav_by_year, annual_nav_spans_by_year) = build_annual_nav_maps(ws, as_of);
            let (eff_nav, eff_max_sym_pct) = normalize_effective_portfolio_nav_and_cap(ws);
            policy = ForensicAdvisorPolicy {
                reference_nav_vnd: eff_nav.max(100_000_000.0),
                max_symbol_allocation_pct: eff_max_sym_pct,
                min_cash_buffer_pct: ws.advisor_profile.min_cash_buffer_pct,
                staged_order_fraction: ws.advisor_profile.staged_order_fraction,
                averaging_down_policy: ws.advisor_profile.averaging_down_policy.clone(),
                current_holding_quantities,
                current_holding_prices_vnd,
                opening_date: ws.opening_date.clone(),
                annual_nav_by_year,
                annual_nav_spans_by_year,
                workspace_as_of: Some(ws.as_of.clone()),
            };
        }

        let forensic_txs: Vec<ForensicTransactionInput> = raw_txs
            .iter()
            .map(|t| ForensicTransactionInput {
                tx_uid: t.tx_uid.clone(),
                trade_date: t.trade_date.clone(),
                symbol: t.symbol.clone(),
                canonical_ticker: t.canonical_ticker.clone(),
                instrument_kind: map_instrument_kind(t.instrument_kind),
                order_side: t.order_side.clone(),
                quantity: t.quantity,
                price_vnd: t.price_vnd,
                gross_amount_vnd: t.gross_amount_vnd,
                fee_vnd: t.fee_vnd,
                tax_pit_vnd: t.tax_pit_vnd,
            })
            .collect();

        let forensic_divs: Vec<ForensicDividendInput> = raw_divs
            .iter()
            .map(|d| ForensicDividendInput {
                symbol: d.symbol.clone(),
                ex_or_pay_date: d.ex_or_pay_date.clone(),
                stock_shares: d.stock_shares,
                cash_vnd: d.cash_vnd,
            })
            .collect();

        // Collect unique Equity/ETF symbols actually traded or held (`<= as_of`) so Corporate Safety
        // loads strictly `WHERE symbol IN (...)` (~30-50 symbols, `< 10 MB`) instead of the entire
        // `1,500`-symbol 59-column BCTC universe (`+436.7 MB` — `[P0-08]`).
        let mut unique_syms: BTreeMap<String, String> = BTreeMap::new();
        for op in &openings {
            unique_syms
                .entry(op.symbol.to_ascii_uppercase())
                .or_insert_with(|| op.canonical_ticker.clone());
        }
        for tx in &forensic_txs {
            if tx.instrument_kind != ForensicInstrumentKind::CoveredWarrant {
                unique_syms
                    .entry(tx.symbol.to_ascii_uppercase())
                    .or_insert_with(|| tx.canonical_ticker.clone());
            }
        }
        let mut target_safety_syms: BTreeSet<String> = unique_syms.keys().cloned().collect();
        for held_sym in policy.current_holding_quantities.keys() {
            target_safety_syms.insert(held_sym.clone());
        }

        let (has_yumeko_corp_safety, corp_safety_map) = if local_pit_bctc_ready
            && let Some(st) = market_store
        {
            match sumi_yumeko_bridge::evaluate_market_store_corporate_safety_for_symbols(
                st,
                &target_safety_syms,
                Some(as_of),
            ) {
                Ok(map) => (target_safety_syms.is_empty() || !map.is_empty(), map),
                Err(_) => (false, Default::default()),
            }
        } else {
            match yumeko_bridge.filter(|b| b.is_available()) {
                Some(b) => {
                    let has_rows = yumeko_bridge_has_corporate_safety_rows(b);
                    if target_safety_syms.is_empty() {
                        (has_rows, Default::default())
                    } else {
                        match b.read_corporate_safety_for_symbols(&target_safety_syms, Some(as_of))
                        {
                            Ok(map) => (has_rows && !map.is_empty(), map),
                            Err(_) => (false, Default::default()),
                        }
                    }
                }
                None => (false, Default::default()),
            }
        };

        let mut market_series = Vec::new();
        if let Some(st) = market_store {
            for (sym, hint_canon) in &unique_syms {
                let resolved_latest = resolve_and_stitch_migrated_vn_symbol(sym, Some(st));
                let mut splits_bars = query_stitched_d1_bars_readonly(
                    st,
                    &resolved_latest,
                    Adjustment::Splits,
                    5_000,
                );
                let sym_key = if !splits_bars.is_empty() {
                    resolved_latest
                } else if let Ok(parsed_hint) = SymbolKey::parse(hint_canon) {
                    splits_bars = query_stitched_d1_bars_readonly(
                        st,
                        &parsed_hint,
                        Adjustment::Splits,
                        5_000,
                    );
                    parsed_hint
                } else {
                    resolved_latest
                };
                if splits_bars.is_empty() {
                    continue;
                }
                let unadj_bars =
                    query_stitched_d1_bars_readonly(st, &sym_key, Adjustment::Unadjusted, 5_000);

                let splits_candles: Vec<_> = splits_bars
                    .iter()
                    .map(|b| b.to_core_candle(Interval::D1))
                    .collect();
                let unadjusted_candles: Vec<_> = if unadj_bars.is_empty() {
                    splits_bars
                        .iter()
                        .map(|b| b.to_core_candle(Interval::D1))
                        .collect()
                } else {
                    unadj_bars
                        .iter()
                        .map(|b| b.to_core_candle(Interval::D1))
                        .collect()
                };
                let corp_safe = corp_safety_map.get(sym).is_none_or(|audit| {
                    !audit.data_available
                        || audit.forensic_tier == "exempt_financial"
                        || audit.allow_swing_trading
                });
                if let Some(ws) = &ws_opt
                    && policy.current_holding_quantities.contains_key(sym)
                {
                    let cutoff_days = parse_iso_ymd_days(as_of).map_or(i64::MAX, |(_, _, _, d)| d);
                    if let Some(last_s) = splits_candles
                        .iter()
                        .rfind(|c| candle_ict_civil_days(c.timestamp) <= cutoff_days)
                    {
                        let bar_dt = candle_ymd_string(last_s.timestamp);
                        if as_of < ws.as_of.as_str() || bar_dt.as_str() > ws.as_of.as_str() {
                            let ds = candle_ict_civil_days(last_s.timestamp);
                            let k = sumi_core::forensics::causal_same_day_split_factor_k(
                                &splits_candles,
                                &unadjusted_candles,
                                ds,
                            );
                            let exact_px = if !unadj_bars.is_empty() {
                                unadjusted_candles
                                    .iter()
                                    .rfind(|u| candle_ict_civil_days(u.timestamp) <= ds)
                                    .filter(|u| {
                                        u.close > 0.0 && candle_ict_civil_days(u.timestamp) == ds
                                    })
                                    .map(|u| u.close)
                            } else {
                                None
                            }
                            .unwrap_or_else(|| {
                                if k > 1e-6 {
                                    last_s.close / k
                                } else {
                                    last_s.close
                                }
                            });
                            if exact_px > 0.0 {
                                policy
                                    .current_holding_prices_vnd
                                    .insert(sym.clone(), exact_px);
                            }
                        }
                    }
                }

                market_series.push(ForensicSymbolMarketSeries {
                    symbol: sym.clone(),
                    canonical_ticker: sym_key.to_string(),
                    exchange: sym_key.exchange.clone(),
                    splits_candles,
                    unadjusted_candles,
                    corporate_safe: corp_safe,
                });
            }
        }

        let macro_by_date = build_causal_vnindex_macro_map(market_store, as_of);

        let mut report = run_personal_trade_forensics(
            as_of,
            &openings,
            &forensic_txs,
            &forensic_divs,
            &contributions,
            &market_series,
            &macro_by_date,
            &policy,
        );
        // Immediately drop intermediate OHLCV & BCTC maps before wrapping report in `Arc` (`[P0-08]`)!
        drop(market_series);
        drop(corp_safety_map);
        drop(macro_by_date);
        report.campaigns.shrink_to_fit();

        // `[N3]` Never persist a cache entry when caller omitted `yumeko_bridge` (`yumeko_bridge.is_none()`),
        // never overwrite live `personal_forensics_cache (id=1)` or `agent_lessons` during historical/Replay
        // `as_of < ws.as_of` queries, and even when `yumeko_bridge` is provided without an available Yumeko DB
        // (`has_yumeko_corp_safety == false`), NEVER overwrite an existing `has_yumeko_corp_safety=1` entry!
        let is_live_or_newer_as_of = ws_opt.as_ref().is_none_or(|ws| as_of >= ws.as_of.as_str());
        let effective_cache_write = allow_cache_write
            && is_live_or_newer_as_of
            && (local_pit_bctc_ready || yumeko_bridge.is_some());
        let report_arc = std::sync::Arc::new(report);
        if effective_cache_write
            && !self.is_readonly()
            && market_store.is_some()
            && let Ok(json_str) = serde_json::to_string(report_arc.as_ref())
            && let Ok(conn) = self.connect()
            && sqlite_table_exists(&conn, "personal_forensics_cache").unwrap_or(false)
        {
            let write_cache_key = build_forensics_cache_key(
                &cur_rev,
                has_yumeko_corp_safety,
                candles_wm_opt.as_deref(),
            );
            let protected_yumeko_like = format!("{prefix_with_yumeko}%");
            let rows_changed = conn
                .execute(
                    "INSERT INTO personal_forensics_cache (
                        id, workspace_revision, as_of, tx_count, computed_at_ms, report_json
                     ) VALUES (1, ?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT(id) DO UPDATE SET
                        workspace_revision = excluded.workspace_revision,
                        as_of              = excluded.as_of,
                        tx_count           = excluded.tx_count,
                        computed_at_ms     = excluded.computed_at_ms,
                        report_json        = excluded.report_json
                     WHERE ?6 != 0
                        OR personal_forensics_cache.workspace_revision NOT LIKE ?7",
                    params![
                        write_cache_key,
                        as_of,
                        tx_cnt as i64,
                        Utc::now().timestamp_millis(),
                        json_str,
                        i32::from(has_yumeko_corp_safety),
                        protected_yumeko_like,
                    ],
                )
                .unwrap_or(0);
            if rows_changed > 0
                && can_ram_cache
                && let Ok(mut guard) = forensics_report_ram_cache().lock()
            {
                if guard.len() >= MAX_FORENSICS_RAM_CACHE_ENTRIES {
                    guard.clear();
                }
                guard.insert(
                    (db_path_str, write_cache_key, as_of.to_owned(), tx_cnt),
                    std::sync::Arc::clone(&report_arc),
                );
            }
        } else if let Some(tk) = transient_ram_key
            && let Ok(mut guard) = forensics_report_ram_cache().lock()
        {
            if guard.len() >= MAX_FORENSICS_RAM_CACHE_ENTRIES {
                guard.clear();
            }
            guard.insert(tk, std::sync::Arc::clone(&report_arc));
        }
        if effective_cache_write
            && !self.is_readonly()
            && ws_opt.as_ref().is_some_and(|ws| as_of >= ws.as_of.as_str())
        {
            self.distill_forensic_v4_lessons(&report_arc, as_of);
        }

        if let Some(st) = market_store {
            st.shrink_sqlite_memory();
        }
        sumi_yumeko_bridge::clear_bridge_runtime_caches();
        sumi_data::release_unused_allocator_pages();

        Ok(report_arc)
    }

    /// Loads cached `UserMistakeFingerprintDto` (`< 2ms` if cached) or computes on demand.
    pub fn load_or_compute_mistake_fingerprint(
        &self,
        market_store: Option<&SqliteMarketStore>,
        yumeko_bridge: Option<&YumekoReadOnlyBridge>,
        as_of: &str,
        allow_cache_write: bool,
    ) -> MemoryResult<Option<UserMistakeFingerprintDto>> {
        let (_, _, tx_cnt) = self.last_synced_personal_meta()?;
        if tx_cnt == 0 && self.load_cached_personal_portfolio()?.is_none() {
            return Ok(None);
        }
        let rep =
            self.compute_personal_forensics(market_store, yumeko_bridge, as_of, allow_cache_write)?;
        Ok(Some(rep.fingerprint))
    }

    /// Evaluates `< 10ms` `Pre-Trade Deja-Vu Guard` for a candidate order against the user's real
    /// portfolio (`NAV`, `cash`, symbol concentration cap) and `2021–2026` mistake fingerprint!
    #[allow(clippy::too_many_arguments)]
    pub fn evaluate_pretrade_guard_for_symbol(
        &self,
        market_store: Option<&SqliteMarketStore>,
        yumeko_bridge: Option<&YumekoReadOnlyBridge>,
        raw_symbol: &str,
        side: &str,
        intended_entry_vnd: Option<f64>,
        intended_sl_vnd: Option<f64>,
        intended_tp_vnd: Option<f64>,
        intended_qty: Option<f64>,
        nine_ball_ceiling: &str,
        guard_change_alert: bool,
        as_of: &str,
        allow_cache_write: bool,
    ) -> MemoryResult<PreTradeDejaVuGuardVerdictDto> {
        self.evaluate_pretrade_guard_for_symbol_with_overrides(
            market_store,
            yumeko_bridge,
            raw_symbol,
            side,
            intended_entry_vnd,
            intended_sl_vnd,
            intended_tp_vnd,
            intended_qty,
            nine_ball_ceiling,
            guard_change_alert,
            as_of,
            allow_cache_write,
            &PreTradeGuardOverridesDto::default(),
        )
    }

    /// Extended `Pre-Trade Deja-Vu Guard` accepting custom Planner `account_equity_vnd`,
    /// `max_position_pct`, and `price_plane` (`"splits" | "raw"`) overrides (`[B8]`).
    #[allow(clippy::too_many_arguments)]
    pub fn evaluate_pretrade_guard_for_symbol_with_overrides(
        &self,
        market_store: Option<&SqliteMarketStore>,
        yumeko_bridge: Option<&YumekoReadOnlyBridge>,
        raw_symbol: &str,
        side: &str,
        intended_entry_vnd: Option<f64>,
        intended_sl_vnd: Option<f64>,
        intended_tp_vnd: Option<f64>,
        intended_qty: Option<f64>,
        nine_ball_ceiling: &str,
        guard_change_alert: bool,
        as_of: &str,
        allow_cache_write: bool,
        overrides: &PreTradeGuardOverridesDto,
    ) -> MemoryResult<PreTradeDejaVuGuardVerdictDto> {
        evaluate_pretrade_guard_with_optional_store(
            Some(self),
            market_store,
            yumeko_bridge,
            raw_symbol,
            side,
            intended_entry_vnd,
            intended_sl_vnd,
            intended_tp_vnd,
            intended_qty,
            nine_ball_ceiling,
            guard_change_alert,
            as_of,
            allow_cache_write,
            overrides,
        )
    }
}

/// Evaluates `< 10ms` `Pre-Trade Deja-Vu Guard` even when `SumiAgentMemoryStore` is `None`
/// (e.g. cold-start `SUMI_MCP_READONLY=1` with 0-byte disk writes), still scoring full technicals
/// (`SMA20`, `Keylevel`, `No-Man's-Land`, `Medio Trend`, `Bo cung`, `Corporate Safety`) from
/// `SqliteMarketStore` read-only (`[B6]` & `[B8]`).
#[allow(clippy::too_many_arguments)]
pub fn evaluate_pretrade_guard_with_optional_store(
    mem_opt: Option<&SumiAgentMemoryStore>,
    market_store: Option<&SqliteMarketStore>,
    yumeko_bridge: Option<&YumekoReadOnlyBridge>,
    raw_symbol: &str,
    side: &str,
    intended_entry_vnd: Option<f64>,
    intended_sl_vnd: Option<f64>,
    intended_tp_vnd: Option<f64>,
    intended_qty: Option<f64>,
    nine_ball_ceiling: &str,
    guard_change_alert: bool,
    as_of: &str,
    allow_cache_write: bool,
    overrides: &PreTradeGuardOverridesDto,
) -> MemoryResult<PreTradeDejaVuGuardVerdictDto> {
    let bare = raw_symbol
        .trim()
        .split(':')
        .next_back()
        .unwrap_or(raw_symbol)
        .trim()
        .to_ascii_uppercase();
    let sym_key = resolve_and_stitch_migrated_vn_symbol(&bare, market_store);

    let ws_opt = match mem_opt {
        Some(m) => m.load_cached_personal_portfolio()?,
        None => None,
    };
    let mut policy = ws_opt
        .as_ref()
        .map(|ws| {
            let (eff_nav, eff_max_sym_pct) = normalize_effective_portfolio_nav_and_cap(ws);
            ForensicAdvisorPolicy {
                reference_nav_vnd: eff_nav.max(100_000_000.0),
                max_symbol_allocation_pct: eff_max_sym_pct,
                min_cash_buffer_pct: ws.advisor_profile.min_cash_buffer_pct,
                staged_order_fraction: ws.advisor_profile.staged_order_fraction,
                averaging_down_policy: ws.advisor_profile.averaging_down_policy.clone(),
                current_holding_quantities: BTreeMap::new(),
                ..ForensicAdvisorPolicy::default()
            }
        })
        .unwrap_or_default();

    let custom_equity_override = overrides
        .account_equity_vnd
        .filter(|v| v.is_finite() && *v > 0.0);
    if let Some(eq) = custom_equity_override {
        policy.reference_nav_vnd = eq;
    }
    // Single-order slot sizes (`< 15%`, e.g. `12.5%` = `1 Full Slot`) MUST NOT overwrite the
    // `20.0%` per-symbol hard concentration cap (`max_symbol_allocation_pct`); only explicit
    // per-symbol cap overrides (`15.0%..=100.0%`) replace `policy.max_symbol_allocation_pct`.
    let custom_max_sym_override = overrides
        .max_position_pct
        .filter(|v| v.is_finite() && (15.0..=100.0).contains(v));
    if let Some(mp) = custom_max_sym_override {
        policy.max_symbol_allocation_pct = mp;
    }

    let tx_cnt = match mem_opt {
        Some(m) => m.last_synced_personal_meta()?.2,
        None => 0,
    };
    let forensics_rep_opt = if let Some(m) = mem_opt
        && (tx_cnt > 0 || ws_opt.is_some())
    {
        Some(m.compute_personal_forensics_arc(
            market_store,
            yumeko_bridge,
            as_of,
            allow_cache_write,
        )?)
    } else {
        None
    };

    // Count current-month equity/ETF non-administrative fills (`<= as_of`)
    let month_prefix = as_of.get(..7).unwrap_or("2026-12");
    let month_start = format!("{month_prefix}-01");
    let ws_open_dt = ws_opt.as_ref().and_then(|w| w.opening_date.as_deref());
    let month_fills = mem_opt
        .and_then(|m| {
            m.load_cached_broker_transactions(Some(&month_start), Some(as_of), None)
                .ok()
        })
        .map(|v| {
            let mut distinct_orders = BTreeSet::new();
            for t in &v {
                if t.instrument_kind == RealInstrumentKind::CoveredWarrant
                    || !matches!(t.order_side.as_str(), "BUY" | "SELL")
                {
                    continue;
                }
                if t.order_side == "BUY" && t.fee_vnd == 0.0 {
                    if ws_open_dt.is_some_and(|od| t.trade_date == od) {
                        continue;
                    }
                    if let Some(st) = market_store
                        && let Some((_, _, _, tx_d)) = parse_iso_ymd_days(&t.trade_date)
                    {
                        let sk = resolve_and_stitch_migrated_vn_symbol(&t.symbol, Some(st));
                        let u_bars =
                            query_stitched_d1_bars_readonly(st, &sk, Adjustment::Unadjusted, 5_000);
                        if let Some(ub) = u_bars
                            .iter()
                            .rfind(|b| candle_ict_civil_days(b.timestamp.div_euclid(1_000)) <= tx_d)
                            && ub.low > 0.0
                            && t.price_vnd > 0.0
                            && t.price_vnd < ub.low * 0.90
                        {
                            continue;
                        }
                    }
                }
                distinct_orders.insert((
                    t.trade_date.clone(),
                    t.symbol.trim().to_ascii_uppercase(),
                    t.order_side.clone(),
                ));
            }
            distinct_orders.len()
        })
        .unwrap_or(0);

    // Compute symbol technical state (`<= as_of`) & normalize `Splits -> RAW VND` if caller passed Splits-plane prices (`[B8]`)
    let mut resolved_entry_vnd = intended_entry_vnd.unwrap_or(0.0);
    let mut resolved_sl_vnd = intended_sl_vnd;
    let mut resolved_tp_vnd = intended_tp_vnd;
    let mut resolved_qty = intended_qty;
    let mut raw_unadj_px: Option<f64> = None;
    let mut close_splits_at_as_of: Option<f64> = None;
    let mut split_k_at_as_of = 1.0_f64;
    let mut dist_sma20: Option<f64> = None;
    let mut keylevel_vnd: Option<f64> = None;
    let mut in_no_mans_land = false;
    let mut medio_downtrend = false;
    let mut is_bo_cung = false;
    let mut prior_20d_high_unadj_vnd: Option<f64> = None;
    let mut slot_gearbox_max: Option<u8> = None;
    let mut vnindex_below_sma50 = false;
    let mut native_bb_state: Option<String> = None;
    let mut native_bb_fomo_veto = false;
    let mut cycle_node: Option<u8> = None;
    let mut vp60_val_vnd: Option<f64> = None;
    let mut vp60_next_hvn_vnd: Option<f64> = None;
    let mut vp60_is_open_air = false;
    let mut vp60_causal_rr: Option<f64> = None;

    let is_non_eq =
        sumi_core::forensics::is_non_equity_index_or_derivative(&bare, &sym_key.to_string());
    let is_buy_order = !side.eq_ignore_ascii_case("SELL") && !side.eq_ignore_ascii_case("SHORT");

    let mut cached_standalone_corp_audit: Option<
        Option<sumi_yumeko_bridge::CorporateSafetyAuditDto>,
    > = None;

    if let Some(st) = market_store {
        let can_cache_tech = st.path().is_file();
        let tech_cache_key = can_cache_tech.then(|| {
            let wm = compute_pretrade_symbol_tech_watermark(st, &sym_key, as_of);
            (
                st.path().display().to_string(),
                sym_key.to_string(),
                as_of.to_owned(),
                wm,
            )
        });
        let cached_tech_opt = tech_cache_key.as_ref().and_then(|tk| {
            pretrade_symbol_tech_cache()
                .lock()
                .ok()
                .and_then(|g| g.get(tk).cloned())
        });

        let tech_arc = if let Some(hit) = cached_tech_opt {
            hit
        } else {
            let cutoff_days = parse_iso_ymd_days(as_of).map_or(i64::MAX, |(_, _, _, d)| d);
            let mut vni_gearbox_max_slots: Option<u8> = None;
            let mut vni_below_sma50 = false;
            for cand_vni in ["HOSE:VNINDEX", "INDEX:VNINDEX"] {
                if let Ok(vni_sk) = SymbolKey::parse(cand_vni)
                    && let Ok(page) = st.query_bars(
                        &SeriesKey::new(&vni_sk, Interval::D1, Adjustment::Splits),
                        BarQueryMode::Init,
                        250,
                    )
                {
                    let vni_c: Vec<_> = page
                        .bars
                        .into_iter()
                        .map(|b| b.to_core_candle(Interval::D1))
                        .filter(|c| candle_ict_civil_days(c.timestamp) <= cutoff_days)
                        .collect();
                    if vni_c.len() >= 50 {
                        let gb = sumi_core::indicators::compute_causal_market_slot_gearbox(
                            Some(&vni_c),
                            None,
                        );
                        vni_gearbox_max_slots = Some(gb.max_slots);
                        vni_below_sma50 = !gb.vni_above_sma50;
                        break;
                    }
                }
            }
            let mut splits_candles: Vec<_> =
                query_stitched_d1_bars_readonly(st, &sym_key, Adjustment::Splits, 5_000)
                    .into_iter()
                    .map(|b| b.to_core_candle(Interval::D1))
                    .filter(|c| candle_ict_civil_days(c.timestamp) <= cutoff_days)
                    .collect();
            if splits_candles.len() > 600 {
                splits_candles = splits_candles.split_off(splits_candles.len() - 600);
            }
            let mut unadj_candles: Vec<_> =
                query_stitched_d1_bars_readonly(st, &sym_key, Adjustment::Unadjusted, 5_000)
                    .into_iter()
                    .map(|b| b.to_core_candle(Interval::D1))
                    .filter(|c| candle_ict_civil_days(c.timestamp) <= cutoff_days)
                    .collect();
            if unadj_candles.len() > 600 {
                unadj_candles = unadj_candles.split_off(unadj_candles.len() - 600);
            }

            let standalone_corp_audit = if is_non_eq {
                None
            } else {
                sumi_yumeko_bridge::evaluate_market_store_corporate_safety(st, &bare, Some(as_of))
                    .ok()
                    .filter(|a| a.data_available)
            };

            let built = if splits_candles.is_empty() {
                CachedPretradeSymbolTech {
                    vni_gearbox_max_slots,
                    vnindex_below_sma50: vni_below_sma50,
                    has_splits: false,
                    is_bo_cung: false,
                    k_prelim: 1.0,
                    last_splits: 0.0,
                    last_unadj: 0.0,
                    close_splits_at_as_of: None,
                    split_k_at_as_of: 1.0,
                    sma20_splits_at_as_of: None,
                    medio_keylevel_splits_at_as_of: None,
                    in_no_mans_land: false,
                    medio_trend: MedioTrendState::Undefined,
                    native_bb_state: None,
                    native_bb_fomo_veto: false,
                    cycle_node: None,
                    vp60_valid: false,
                    vp60_val_price_splits: 0.0,
                    vp60_next_hvn_above_splits: None,
                    prior_20d_high_unadj_vnd: None,
                    standalone_corp_audit,
                }
            } else {
                let t_bo_cung = if !is_non_eq && splits_candles.len() >= 30 {
                    detect_bo_cung_volume_painting(&splits_candles).0
                } else {
                    false
                };
                let last_splits = splits_candles.last().map_or(0.0, |c| c.close);
                let k_prelim = sumi_core::forensics::causal_same_day_split_factor_k(
                    &splits_candles,
                    &unadj_candles,
                    cutoff_days,
                );
                let ds = splits_candles
                    .last()
                    .map_or(cutoff_days, |s| candle_ict_civil_days(s.timestamp));
                let last_unadj = unadj_candles
                    .iter()
                    .rfind(|u| candle_ict_civil_days(u.timestamp) <= ds)
                    .filter(|u| u.close > 0.0 && candle_ict_civil_days(u.timestamp) == ds)
                    .map(|c| c.close)
                    .unwrap_or_else(|| {
                        if k_prelim > 1e-6 {
                            last_splits / k_prelim
                        } else {
                            last_splits
                        }
                    });

                let mut t_nbb_fomo = false;
                let mut t_nbb_state = None;
                let mut t_cycle_node = None;
                let mut t_vp60_valid = false;
                let mut t_vp60_val_s = 0.0;
                let mut t_vp60_hvn_s = None;
                if splits_candles.len() >= 35 {
                    let raw_opt = (!unadj_candles.is_empty()).then_some(unadj_candles.as_slice());
                    let nbb =
                        sumi_core::indicators::compute_sumi_native_bb_v41(&splits_candles, raw_opt);
                    if let Some(last_bb) = nbb.bars.last() {
                        t_nbb_fomo = last_bb.mpicp_v4
                            >= sumi_core::indicators::NATIVE_BB_V41_FOMO_VETO_MPICP;
                        t_nbb_state = Some(
                            match last_bb.bb_status {
                                sumi_core::indicators::QmvBbStatus::TienKhoe => "TienKhoe",
                                sumi_core::indicators::QmvBbStatus::TienDuyTri => "TienDuyTri",
                                sumi_core::indicators::QmvBbStatus::TienBaoHoa => "TienBaoHoa",
                                sumi_core::indicators::QmvBbStatus::TienYeu => "TienYeu",
                            }
                            .to_owned(),
                        );
                    }
                    let cyc = sumi_core::indicators::compute_qmv_smart_money_cycle(&splits_candles);
                    if let Some(last_cyc) = cyc.last() {
                        t_cycle_node = Some(last_cyc.node_number);
                    }
                    let last_idx = splits_candles.len() - 1;
                    let vp60 = sumi_core::indicators::compute_causal_rolling_vp60_at(
                        &splits_candles,
                        last_idx,
                    );
                    if vp60.valid {
                        t_vp60_valid = true;
                        t_vp60_val_s = vp60.val_price;
                        t_vp60_hvn_s = vp60.next_hvn_above;
                    }
                }

                let series = ForensicSymbolMarketSeries {
                    symbol: bare.clone(),
                    canonical_ticker: sym_key.to_string(),
                    exchange: sym_key.exchange.clone(),
                    splits_candles,
                    unadjusted_candles: if unadj_candles.is_empty() {
                        Vec::new()
                    } else {
                        unadj_candles
                    },
                    corporate_safe: true,
                };
                let dp_base = compute_dual_plane_price_mapping(&series, as_of, last_unadj, as_of);
                let mut t_prior_20d_high = None;
                if series.unadjusted_candles.len() >= 5 {
                    let end_idx = series.unadjusted_candles.len();
                    let start_idx = end_idx.saturating_sub(21);
                    let slice = if end_idx > 1 {
                        &series.unadjusted_candles[start_idx..end_idx - 1]
                    } else {
                        &series.unadjusted_candles[start_idx..end_idx]
                    };
                    let max_h = slice.iter().map(|c| c.high).fold(0.0_f64, f64::max);
                    if max_h > 0.0 {
                        t_prior_20d_high = Some(max_h);
                    }
                } else if series.splits_candles.len() >= 5 {
                    let end_idx = series.splits_candles.len();
                    let start_idx = end_idx.saturating_sub(21);
                    let slice = if end_idx > 1 {
                        &series.splits_candles[start_idx..end_idx - 1]
                    } else {
                        &series.splits_candles[start_idx..end_idx]
                    };
                    let max_h = slice.iter().map(|c| c.high).fold(0.0_f64, f64::max);
                    if max_h > 0.0 {
                        t_prior_20d_high = Some(max_h / dp_base.split_factor_k.max(1e-6));
                    }
                }

                CachedPretradeSymbolTech {
                    vni_gearbox_max_slots,
                    vnindex_below_sma50: vni_below_sma50,
                    has_splits: true,
                    is_bo_cung: t_bo_cung,
                    k_prelim,
                    last_splits,
                    last_unadj,
                    close_splits_at_as_of: dp_base.close_splits,
                    split_k_at_as_of: dp_base.split_factor_k.max(1e-6),
                    sma20_splits_at_as_of: dp_base.sma20_splits,
                    medio_keylevel_splits_at_as_of: dp_base.medio_keylevel_splits,
                    in_no_mans_land: dp_base.in_no_mans_land,
                    medio_trend: dp_base.medio_trend,
                    native_bb_state: t_nbb_state,
                    native_bb_fomo_veto: t_nbb_fomo,
                    cycle_node: t_cycle_node,
                    vp60_valid: t_vp60_valid,
                    vp60_val_price_splits: t_vp60_val_s,
                    vp60_next_hvn_above_splits: t_vp60_hvn_s,
                    prior_20d_high_unadj_vnd: t_prior_20d_high,
                    standalone_corp_audit,
                }
            };

            let arc = std::sync::Arc::new(built);
            if let Some(tk) = tech_cache_key
                && let Ok(mut guard) = pretrade_symbol_tech_cache().lock()
            {
                if guard.len() >= 128 {
                    guard.clear();
                }
                guard.insert(tk, std::sync::Arc::clone(&arc));
            }
            arc
        };

        cached_standalone_corp_audit = Some(tech_arc.standalone_corp_audit.clone());
        slot_gearbox_max = tech_arc.vni_gearbox_max_slots.map(|slots| {
            if nine_ball_ceiling.trim() == "0/3" {
                0
            } else {
                slots
            }
        });
        vnindex_below_sma50 = tech_arc.vnindex_below_sma50;

        if tech_arc.has_splits {
            is_bo_cung = tech_arc.is_bo_cung;
            let last_splits = tech_arc.last_splits;
            let k_prelim = tech_arc.k_prelim;
            let last_unadj = tech_arc.last_unadj;
            raw_unadj_px = Some(last_unadj);

            if resolved_entry_vnd <= 0.0 {
                resolved_entry_vnd = last_unadj;
            } else if (k_prelim - 1.0).abs() > 0.01 && k_prelim > 1e-6 {
                let explicit_splits = overrides
                    .price_plane
                    .as_deref()
                    .is_some_and(|p| p.trim().eq_ignore_ascii_case("splits"));
                let explicit_raw = overrides
                    .price_plane
                    .as_deref()
                    .is_some_and(|p| p.trim().eq_ignore_ascii_case("raw"));
                let auto_detected_splits = if !explicit_raw
                    && overrides.price_plane.is_none()
                    && !(0.95..=1.05).contains(&k_prelim)
                    && last_splits > 1e-6
                    && last_unadj > 1e-6
                {
                    let dist_s = ((resolved_entry_vnd - last_splits) / last_splits).abs();
                    let dist_u = ((resolved_entry_vnd - last_unadj) / last_unadj).abs();
                    dist_s <= 0.16 && dist_s * 1.8 < dist_u
                } else {
                    false
                };
                if explicit_splits || auto_detected_splits {
                    resolved_entry_vnd /= k_prelim;
                    resolved_sl_vnd = resolved_sl_vnd.map(|v| v / k_prelim);
                    resolved_tp_vnd = resolved_tp_vnd.map(|v| v / k_prelim);
                    // Preserve exact planned VND notional `(qty * k) * (entry / k) == qty * entry`
                    resolved_qty = resolved_qty.map(|q| q * k_prelim);
                }
            }

            close_splits_at_as_of = tech_arc.close_splits_at_as_of;
            split_k_at_as_of = tech_arc.split_k_at_as_of.max(1e-6);
            let entry_splits = resolved_entry_vnd * split_k_at_as_of;
            dist_sma20 = tech_arc
                .sma20_splits_at_as_of
                .filter(|&m| m > 1e-6)
                .map(|m| ((entry_splits - m) / m) * 100.0);
            let raw_kl_vnd = tech_arc
                .medio_keylevel_splits_at_as_of
                .map(|kl_s| kl_s / split_k_at_as_of);
            keylevel_vnd = if is_buy_order {
                (tech_arc.medio_trend == MedioTrendState::Uptrend)
                    .then_some(raw_kl_vnd)
                    .flatten()
                    .filter(|&kl| {
                        kl > 0.0 && (resolved_entry_vnd <= 0.0 || kl < resolved_entry_vnd)
                    })
            } else {
                raw_kl_vnd.filter(|&kl| {
                    kl > 0.0 && (resolved_entry_vnd <= 0.0 || kl > resolved_entry_vnd)
                })
            };
            in_no_mans_land = tech_arc.in_no_mans_land;
            medio_downtrend = tech_arc.medio_trend == MedioTrendState::Downtrend;
            native_bb_state = tech_arc.native_bb_state.clone();
            native_bb_fomo_veto = tech_arc.native_bb_fomo_veto;
            cycle_node = tech_arc.cycle_node;
            if tech_arc.vp60_valid {
                let k_ref = split_k_at_as_of;
                if tech_arc.vp60_val_price_splits > 0.0 {
                    vp60_val_vnd = Some(tech_arc.vp60_val_price_splits / k_ref);
                }
                if let Some(hvn_s) = tech_arc.vp60_next_hvn_above_splits {
                    let hvn_vnd = hvn_s / k_ref;
                    if resolved_entry_vnd > 0.0 && hvn_vnd <= resolved_entry_vnd {
                        vp60_next_hvn_vnd = None;
                        vp60_is_open_air = true;
                    } else {
                        vp60_next_hvn_vnd = Some(hvn_vnd);
                        let valid_user_sl = resolved_sl_vnd.filter(|&sl| {
                            sl > 0.0
                                && if is_buy_order {
                                    resolved_entry_vnd <= 0.0 || sl < resolved_entry_vnd
                                } else {
                                    resolved_entry_vnd <= 0.0 || sl > resolved_entry_vnd
                                }
                        });
                        let capped_kl_sl = keylevel_vnd.map(|kl| {
                            if is_buy_order && resolved_entry_vnd > 0.0 {
                                kl.max(resolved_entry_vnd * 0.94)
                            } else {
                                kl
                            }
                        });
                        let eff_sl_vnd = valid_user_sl
                            .or(capped_kl_sl)
                            .unwrap_or(resolved_entry_vnd * 0.94);
                        if resolved_entry_vnd > 0.0 && hvn_vnd > resolved_entry_vnd {
                            let risk_vnd = (resolved_entry_vnd - eff_sl_vnd)
                                .max(resolved_entry_vnd * 0.025)
                                .min(resolved_entry_vnd * 0.06);
                            vp60_causal_rr = Some((hvn_vnd - resolved_entry_vnd) / risk_vnd);
                        }
                    }
                } else {
                    vp60_is_open_air = true;
                }
            }
            prior_20d_high_unadj_vnd = tech_arc.prior_20d_high_unadj_vnd;
        }
    }

    // Strictly `PIT <= as_of`: only use `ws.holdings` when `as_of >= ws.as_of`; for historical
    // `as_of < ws.as_of`, derive causal open positions from `forensics_rep_opt` so future 2026
    // holdings never leak backward into historical `PIT <= as_of` pre-trade guard checks!
    let (mut current_nav, mut current_cash, existing_val, existing_unrl_pct, open_cnt) =
        if let Some(ws) = &ws_opt {
            if as_of >= ws.as_of.as_str() {
                let holding = ws
                    .holdings
                    .iter()
                    .find(|h| h.symbol.eq_ignore_ascii_case(&bare) && h.quantity > 0.0);
                let ex_val = holding.map_or(0.0, |h| h.market_value_vnd);
                let ex_unrl = holding.and_then(|h| {
                    h.unrealized_pnl_pct.or_else(|| {
                        (h.avg_cost_vnd > 0.0 && h.market_price_vnd > 0.0).then_some(
                            ((h.market_price_vnd - h.avg_cost_vnd) / h.avg_cost_vnd) * 100.0,
                        )
                    })
                });
                let cnt = ws.holdings.iter().filter(|h| h.quantity > 0.0).count();
                (ws.nav_vnd, ws.cash_vnd, ex_val, ex_unrl, cnt)
            } else {
                let hist_nav = interpolate_workspace_nav_at_date(ws, as_of).max(100_000_000.0);

                let open_camps: Vec<_> = forensics_rep_opt
                    .as_ref()
                    .map(|rep| {
                        rep.campaigns
                            .iter()
                            .filter(|c| c.status == "open")
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                let cnt = open_camps.len();
                let invested_est: f64 = open_camps
                    .iter()
                    .map(|c| (c.total_buy_cost_vnd - c.total_sell_proceeds_vnd).max(0.0))
                    .sum();
                let hist_cash = (hist_nav - invested_est).max(0.0);

                let open_sym = open_camps
                    .iter()
                    .copied()
                    .find(|c| c.symbol.eq_ignore_ascii_case(&bare));
                let (ex_val, ex_unrl) = if let Some(camp) = open_sym {
                    let rem_cost =
                        (camp.total_buy_cost_vnd - camp.total_sell_proceeds_vnd).max(0.0);
                    if let Some(cs) = close_splits_at_as_of
                        && camp.avg_entry_price_splits > 0.0
                    {
                        let u_pct = ((cs - camp.avg_entry_price_splits)
                            / camp.avg_entry_price_splits)
                            * 100.0;
                        let mv = if camp.remaining_qty_splits_equiv > 0.0 {
                            (camp.remaining_qty_splits_equiv * cs) / split_k_at_as_of
                        } else {
                            rem_cost * (1.0 + u_pct / 100.0).max(0.0)
                        };
                        (mv, Some(u_pct))
                    } else if resolved_entry_vnd > 0.0 && camp.avg_entry_price_vnd > 0.0 {
                        let u_pct = ((resolved_entry_vnd - camp.avg_entry_price_vnd)
                            / camp.avg_entry_price_vnd)
                            * 100.0;
                        (rem_cost * (1.0 + u_pct / 100.0).max(0.0), Some(u_pct))
                    } else {
                        (rem_cost, None)
                    }
                } else {
                    (0.0, None)
                };
                (hist_nav, hist_cash, ex_val, ex_unrl, cnt)
            }
        } else {
            (
                policy.reference_nav_vnd,
                policy.reference_nav_vnd,
                0.0,
                None,
                0,
            )
        };

    if let Some(eq) = custom_equity_override {
        current_nav = eq;
        if ws_opt.is_none() || current_cash <= 0.0 {
            current_cash = eq;
        }
    }

    let corp_audit_opt = if is_non_eq {
        None
    } else {
        let standalone_audit = match cached_standalone_corp_audit {
            Some(cached) => cached,
            None => market_store
                .and_then(|st| {
                    sumi_yumeko_bridge::evaluate_market_store_corporate_safety(
                        st,
                        &bare,
                        Some(as_of),
                    )
                    .ok()
                })
                .filter(|a| a.data_available),
        };
        standalone_audit.or_else(|| {
            yumeko_bridge
                .filter(|b| b.is_available())
                .and_then(|b| b.evaluate_corporate_safety_gate(&bare, Some(as_of)).ok())
        })
    };
    let beneish_manipulation_risk = !is_non_eq
        && corp_audit_opt.as_ref().is_some_and(|audit| {
            audit.data_available
                && audit.forensic_tier != "exempt_financial"
                && audit.beneish.m_score.is_some_and(|m| m > -1.78)
        });
    let corporate_safe = is_non_eq
        || corp_audit_opt.as_ref().is_none_or(|audit| {
            !audit.data_available
                || audit.forensic_tier == "exempt_financial"
                || audit.allow_swing_trading
        });

    let mut recent_winner_sold_within_3d: Option<String> = None;
    let mut recent_same_symbol_closed_within_2d: Option<String> = None;
    let mut recent_cross_symbol_heavy_loss_within_2d: Option<String> = None;
    if let (Some(rep), Some((_, _, _, cur_d))) = (&forensics_rep_opt, parse_iso_ymd_days(as_of)) {
        for c in &rep.campaigns {
            if c.is_administrative_seeded {
                continue;
            }
            if c.symbol.eq_ignore_ascii_case(&bare)
                && c.status == "closed"
                && recent_same_symbol_closed_within_2d.is_none()
                && let Some(ex_dt) = &c.exit_date
                && parse_iso_ymd_days(ex_dt)
                    .is_some_and(|(_, _, _, ed)| cur_d >= ed && cur_d - ed <= 2)
                && (c.realized_net_pnl_vnd < 0.0
                    || c.mistake_codes
                        .contains(&PersonalMistakeCode::M05DispositionEarlyExit)
                    || (c.realized_return_pct > 0.0
                        && c.realized_return_pct <= 8.5
                        && c.holding_bars <= 15))
            {
                recent_same_symbol_closed_within_2d = Some(format!(
                    "ngày {ex_dt}, PnL {:+.1}tr / {:+.1}%",
                    c.realized_net_pnl_vnd / 1_000_000.0,
                    c.realized_return_pct
                ));
            }
            if !c.symbol.eq_ignore_ascii_case(&bare)
                && c.status == "closed"
                && recent_cross_symbol_heavy_loss_within_2d.is_none()
                && let Some(ex_dt) = &c.exit_date
                && parse_iso_ymd_days(ex_dt)
                    .is_some_and(|(_, _, _, ed)| cur_d >= ed && cur_d - ed <= 2)
                && (c.realized_return_pct <= -4.5 || c.realized_net_pnl_vnd <= -15_000_000.0)
            {
                recent_cross_symbol_heavy_loss_within_2d = Some(format!(
                    "`{}` ngày {ex_dt} ({:+.1}tr / {:+.1}%)",
                    c.symbol,
                    c.realized_net_pnl_vnd / 1_000_000.0,
                    c.realized_return_pct
                ));
            }
            if !c.symbol.eq_ignore_ascii_case(&bare)
                && recent_winner_sold_within_3d.is_none()
                && (c.realized_net_pnl_vnd > 0.0 || c.realized_partial_pnl_vnd > 0.0)
            {
                for leg in &c.legs {
                    if leg.order_side == "SELL"
                        && parse_iso_ymd_days(&leg.trade_date)
                            .is_some_and(|(_, _, _, ld)| cur_d >= ld && cur_d - ld <= 3)
                    {
                        recent_winner_sold_within_3d =
                            Some(format!("{} (bán ngày {})", c.symbol, leg.trade_date));
                        break;
                    }
                }
            }
        }
    }

    let fp_opt = forensics_rep_opt.as_ref().map(|r| &r.fingerprint);

    let valid_user_sl_for_cand = resolved_sl_vnd.filter(|&sl| {
        sl > 0.0
            && if is_buy_order {
                resolved_entry_vnd <= 0.0 || sl < resolved_entry_vnd
            } else {
                resolved_entry_vnd <= 0.0 || sl > resolved_entry_vnd
            }
    });
    let capped_fallback_sl_for_cand = keylevel_vnd.map(|kl| {
        if is_buy_order && resolved_entry_vnd > 0.0 {
            kl.max(resolved_entry_vnd * 0.94)
        } else if !is_buy_order && resolved_entry_vnd > 0.0 {
            kl.min(resolved_entry_vnd * 1.06)
        } else {
            kl
        }
    });

    let cand = PreTradeCandidateInput {
        symbol: bare,
        canonical_ticker: sym_key.to_string(),
        side: side.to_owned(),
        intended_entry_price_vnd: resolved_entry_vnd,
        intended_stop_loss_vnd: valid_user_sl_for_cand.or(capped_fallback_sl_for_cand),
        intended_target_price_vnd: resolved_tp_vnd,
        intended_quantity: resolved_qty,
        current_nav_vnd: current_nav,
        current_cash_vnd: current_cash,
        existing_symbol_value_vnd: existing_val,
        existing_symbol_unrealized_pct: existing_unrl_pct,
        open_holdings_count: open_cnt,
        nine_ball_ceiling_code: nine_ball_ceiling.to_owned(),
        guard_change_alert,
        corporate_safe,
        is_bo_cung,
        raw_unadjusted_price_vnd: raw_unadj_px,
        dist_to_sma20_pct: dist_sma20,
        medio_keylevel_vnd: keylevel_vnd,
        in_no_mans_land,
        medio_downtrend,
        current_month_fill_count: month_fills,
        slot_gearbox_max,
        vnindex_below_sma50,
        native_bb_state,
        native_bb_fomo_veto,
        cycle_node,
        vp60_val_vnd,
        vp60_next_hvn_vnd,
        vp60_is_open_air,
        vp60_causal_rr,
        beneish_manipulation_risk,
        recent_winner_sold_within_3d,
        recent_same_symbol_closed_within_2d,
        recent_cross_symbol_heavy_loss_within_2d,
        has_custom_max_position_override: custom_max_sym_override.is_some(),
    };

    let mut verdict = evaluate_pretrade_deja_vu_guard(&cand, &policy, fp_opt);
    if let Some(ref rep) = forensics_rep_opt {
        verdict.matched_symbol_past_losses =
            sumi_core::forensics::extract_matched_symbol_past_losses(
                &rep.campaigns,
                &cand.symbol,
                as_of,
                3,
            );
    }

    if cand.side.trim().eq_ignore_ascii_case("BUY") {
        let sumi_dir_opt = mem_opt.and_then(|m| m.brain_dir.parent());
        let active_plan_opt = yumeko_bridge
            .and_then(|b| {
                b.read_active_weekly_scenario_plan_with_sumi_dir_as_of(Some(as_of), sumi_dir_opt)
                    .ok()
                    .flatten()
            })
            .or_else(|| {
                sumi_dir_opt
                    .map(|d| d.join("weekly_scenario_plans"))
                    .and_then(|dir| {
                        sumi_yumeko_bridge::read_weekly_scenario_plan_from_cache_dir(
                            &dir,
                            Some(as_of),
                        )
                    })
            });
        if let Some(ref plan) = active_plan_opt {
            apply_weekly_scenario_plan_fomo_guard(
                &mut verdict,
                &cand,
                plan,
                prior_20d_high_unadj_vnd,
            );
        }
    }

    Ok(verdict)
}

fn apply_weekly_scenario_plan_fomo_guard(
    verdict: &mut PreTradeDejaVuGuardVerdictDto,
    cand: &PreTradeCandidateInput,
    plan: &sumi_yumeko_bridge::WeeklyScenarioPlanV1,
    prior_20d_high_vnd: Option<f64>,
) {
    let Some(branch) = plan.active_branch() else {
        return;
    };
    let escalate_severity = |cur: &mut String, target: &str| {
        let rank = |s: &str| -> u8 {
            match s {
                "HARD_VETO" => 3,
                "HIGH_RISK_DEJA_VU" => 2,
                "CAUTION" => 1,
                _ => 0,
            }
        };
        if rank(target) > rank(cur.as_str()) {
            *cur = target.to_owned();
        }
    };

    let in_focus = branch
        .focus_symbols
        .iter()
        .find(|f| f.symbol.eq_ignore_ascii_case(&cand.symbol));
    let in_rotation = branch
        .sector_rotations
        .iter()
        .any(|r| r.rotate_to_dt1_symbol.eq_ignore_ascii_case(&cand.symbol));

    // 1. Out-of-plan FOMO ticker warning (`M02`)
    if in_focus.is_none() && !in_rotation && !branch.focus_symbols.is_empty() {
        let allowed_list: Vec<String> = branch
            .focus_symbols
            .iter()
            .map(|f| format!("@{}", f.symbol))
            .chain(
                branch
                    .sector_rotations
                    .iter()
                    .map(|r| format!("@{} (DT1 xoay ngành)", r.rotate_to_dt1_symbol)),
            )
            .collect();
        let msg = format!(
            "[Kế hoạch Tuần {} · {}] @{} nằm NGOÀI danh sách mã trọng tâm đã lập ({}). Chặn giải ngân ngẫu hứng FOMO ngoài Kế hoạch Cuối tuần!",
            plan.week_id,
            branch.badge_vi,
            cand.symbol,
            allowed_list.join(", ")
        );
        verdict.triggered_warnings.push(DejaVuWarningItemDto {
            mistake_code: PersonalMistakeCode::M02FomoChase,
            short_code: "M02".to_owned(),
            title_vi: format!(
                "FOMO Ngoài Kế Hoạch Tuần {} ({})",
                plan.week_id, branch.badge_vi
            ),
            historical_occurrences: 0,
            historical_losses: 0,
            historical_damage_vnd: 0.0,
            recent_example_symbol: None,
            recent_example_date: Some(plan.as_of.clone()),
            warning_message_vi: msg.clone(),
        });
        verdict.passed_clean = false;
        escalate_severity(
            &mut verdict.severity,
            if plan.status == "sealed" {
                "HIGH_RISK_DEJA_VU"
            } else {
                "CAUTION"
            },
        );
        verdict
            .banner_markdown_vi
            .push_str(&format!("\n- **⚠️ [M02 · Kế hoạch Tuần]**: {msg}"));
    }

    // 2. Trim-only / slot ceiling guard in active scenario (`M01`)
    let humanize_weekly_role_tag_vi = |role_tag: &str| -> &'static str {
        match role_tag.trim() {
            "trim_or_exit" | "trim" | "exit" | "reduce" => "Canh hạ / Thoát",
            "buy_on_pullback" | "second_touch_buy" | "rebalance_t0_buy" | "accumulate" => {
                "Canh mua nhịp rũ"
            }
            "hold" | "core_hold" => "Nắm giữ",
            "watch" | "observe" => "Quan sát",
            "avoid" | "stand_aside" => "Đứng ngoài",
            _ => "Theo dõi theo kế hoạch",
        }
    };
    if let Some(fs) = in_focus
        && fs.role_tag == "trim_or_exit"
    {
        let role_vi = humanize_weekly_role_tag_vi(&fs.role_tag);
        let msg = format!(
            "[Kế hoạch Tuần {} · {}] @{} đang gắn vai trò {role_vi} — không mở vị thế mua mới ngược kịch bản!",
            plan.week_id, branch.badge_vi, cand.symbol
        );
        verdict.triggered_warnings.push(DejaVuWarningItemDto {
            mistake_code: PersonalMistakeCode::M01CounterRegimeBuy,
            short_code: "M01".to_owned(),
            title_vi: format!("Mua Ngược Vai Trò Hạ Tỷ Trọng ({})", branch.badge_vi),
            historical_occurrences: 0,
            historical_losses: 0,
            historical_damage_vnd: 0.0,
            recent_example_symbol: Some(cand.symbol.clone()),
            recent_example_date: Some(plan.as_of.clone()),
            warning_message_vi: msg.clone(),
        });
        verdict.passed_clean = false;
        escalate_severity(&mut verdict.severity, "HIGH_RISK_DEJA_VU");
        verdict
            .banner_markdown_vi
            .push_str(&format!("\n- **🛑 [M01 · Kế hoạch Tuần]**: {msg}"));
    }

    // 3. Mandatory Breakout Lock in `sideway_box` / `risk_off` (`forbid_breakout_entries == true`, `M07`)
    if branch.forbid_breakout_entries && cand.intended_entry_price_vnd > 0.0 {
        let planned_buy_cap = in_focus.and_then(|fs| {
            fs.second_touch_buy_high_vnd
                .or(fs.rebalance_t0_buy_support_vnd)
                .or(fs.second_touch_buy_low_vnd)
        });
        let exceeds_planned_touch2 = planned_buy_cap
            .is_some_and(|cap| cap > 0.0 && cand.intended_entry_price_vnd > cap * 1.008);
        let chases_20d_breakout = prior_20d_high_vnd
            .is_some_and(|h20| h20 > 0.0 && cand.intended_entry_price_vnd >= h20 * 0.998);
        let chases_extended_sma20 = cand.dist_to_sma20_pct.is_some_and(|d| d >= 4.5);

        if exceeds_planned_touch2 || chases_20d_breakout || chases_extended_sma20 {
            let zone_hint = if let Some(fs) = in_focus
                && let (Some(lo), Some(hi)) =
                    (fs.second_touch_buy_low_vnd, fs.second_touch_buy_high_vnd)
            {
                format!(
                    " (vùng Mua Chạm 2 đã khóa: {lo:.0}đ – {hi:.0}đ, nhịp {})",
                    fs.tranche_fraction_label
                )
            } else if let Some(cap) = planned_buy_cap {
                format!(" (trần vùng Mua Chạm 2: <= {cap:.0}đ)")
            } else if let Some(h20) = prior_20d_high_vnd {
                format!(" (đỉnh hộp 20 phiên: {h20:.0}đ)")
            } else {
                String::new()
            };
            let msg = format!(
                "[Kế hoạch Tuần {} · {}] KHÓA CẤM MUA BREAKOUT đang bật! Giá đặt mua {:.0}đ vượt vùng hỗ trợ Lần chạm thứ 2{} — dễ dính bẫy nổ xịt T+2.5.",
                plan.week_id, branch.badge_vi, cand.intended_entry_price_vnd, zone_hint
            );
            verdict.triggered_warnings.push(DejaVuWarningItemDto {
                mistake_code: PersonalMistakeCode::M07BulltrapT25Breakout,
                short_code: "M07".to_owned(),
                title_vi: format!("Khóa Cấm Mua Breakout — {}", branch.badge_vi),
                historical_occurrences: 0,
                historical_losses: 0,
                historical_damage_vnd: 0.0,
                recent_example_symbol: Some(cand.symbol.clone()),
                recent_example_date: Some(plan.as_of.clone()),
                warning_message_vi: msg.clone(),
            });
            if verdict.recommended_wait_price_vnd.is_none() {
                verdict.recommended_wait_price_vnd = planned_buy_cap;
            }
            verdict.passed_clean = false;
            escalate_severity(&mut verdict.severity, "HIGH_RISK_DEJA_VU");
            verdict
                .banner_markdown_vi
                .push_str(&format!("\n- **🛑 [M07 · Khóa Breakout Tuần]**: {msg}"));
        }
    }
}

// ============================================================================
// Internal Shield & Causal VNINDEX Helpers
// ============================================================================

fn resolve_vnindex_latest_candle_ymd_as_of(
    market_store: Option<&SqliteMarketStore>,
    as_of: &str,
) -> Option<String> {
    resolve_vnindex_latest_candle_ymd_as_of_at_clock(
        market_store,
        as_of,
        chrono::Utc::now().timestamp_millis(),
    )
}

fn resolve_vnindex_latest_candle_ymd_as_of_at_clock(
    market_store: Option<&SqliteMarketStore>,
    as_of: &str,
    now_utc_ms: i64,
) -> Option<String> {
    let st = market_store?;
    let cutoff_days = parse_iso_ymd_days(as_of).map_or(i64::MAX, |(_, _, _, d)| d);
    let now_ict_days = now_utc_ms
        .saturating_add(7 * 3_600_000)
        .div_euclid(86_400_000);
    let (ny, nm, nd) = sumi_core::data::civil_from_days(now_ict_days);
    let today_ict_ymd = format!("{ny:04}-{nm:02}-{nd:02}");
    let (_, completed_eod_ymd, completed_eod_ms) =
        sumi_core::journal::last_completed_vn_eod_session_days(now_utc_ms);
    let completed_eod_days = completed_eod_ms.div_euclid(86_400_000);
    // Clamp live intraday VNINDEX comparisons (`<= today_ict_ymd`) to `<= last_completed_vn_eod_session_days`
    // (`15:10 ICT`) so an in-progress morning/afternoon VNINDEX bar never false-flags holdings at yesterday's EOD.
    let eff_cutoff_days = if as_of <= today_ict_ymd.as_str() {
        cutoff_days.min(completed_eod_days)
    } else {
        cutoff_days
    };
    for cand_vni in ["HOSE:VNINDEX", "INDEX:VNINDEX"] {
        if let Ok(vni_sk) = SymbolKey::parse(cand_vni)
            && let Ok(page) = st.query_bars(
                &SeriesKey::new(&vni_sk, Interval::D1, Adjustment::Splits),
                BarQueryMode::Init,
                30,
            )
        {
            if let Some(last_b) =
                page.bars.iter().rev().find(|b| {
                    candle_ict_civil_days(b.timestamp.div_euclid(1_000)) <= eff_cutoff_days
                })
            {
                return Some(candle_ymd_string(last_b.timestamp.div_euclid(1_000)));
            }
            if as_of <= today_ict_ymd.as_str()
                && page
                    .bars
                    .iter()
                    .any(|b| candle_ict_civil_days(b.timestamp.div_euclid(1_000)) <= cutoff_days)
            {
                return Some(completed_eod_ymd);
            }
        }
    }
    None
}

#[cfg(test)]
fn build_holding_shield_item(
    h: &RealHoldingItemDto,
    nav_vnd: f64,
    max_sym_pct: f64,
    market_store: Option<&SqliteMarketStore>,
    as_of: &str,
    ws_as_of: &str,
    sleeve_style: Option<&str>,
) -> RealHoldingShieldItemDto {
    let vni_dt = resolve_vnindex_latest_candle_ymd_as_of(market_store, as_of);
    build_holding_shield_item_with_vni(
        h,
        nav_vnd,
        max_sym_pct,
        market_store,
        as_of,
        ws_as_of,
        sleeve_style,
        vni_dt.as_deref(),
    )
}

#[allow(clippy::too_many_arguments)]
fn build_holding_shield_item_with_vni(
    h: &RealHoldingItemDto,
    nav_vnd: f64,
    max_sym_pct: f64,
    market_store: Option<&SqliteMarketStore>,
    as_of: &str,
    ws_as_of: &str,
    sleeve_style: Option<&str>,
    vni_latest_ymd: Option<&str>,
) -> RealHoldingShieldItemDto {
    let mut cur_px = h.market_price_vnd;
    let mut repriced_from_store = false;
    let mut close_splits_opt: Option<f64> = None;
    let mut split_factor_k_opt: Option<f64> = None;
    let mut uptrend_kl_vnd_opt: Option<f64> = None;
    let mut sma20_vnd_opt: Option<f64> = None;
    let mut sma50_vnd_opt: Option<f64> = None;
    let mut latest_candle_date: Option<String> = None;
    let mut candle_lags_vnindex = false;
    let mut prev_close_vnd_opt: Option<f64> = None;
    let mut day_change_pct_opt: Option<f64> = None;
    let mut day_pnl_vnd_opt: Option<f64> = None;
    let mut day_rvol20_opt: Option<f64> = None;

    if let Some(st) = market_store {
        let cutoff_days = parse_iso_ymd_days(as_of).map_or(i64::MAX, |(_, _, _, d)| d);
        let cutoff_end_ms = if cutoff_days == i64::MAX {
            i64::MAX
        } else {
            // End of ICT day (`UTC+7`) in Unix milliseconds (+1 day slack; filtered strictly by `candle_ict_civil_days <= cutoff_days` below)
            cutoff_days.saturating_add(2).saturating_mul(86_400_000)
        };
        let resolved_latest = resolve_and_stitch_migrated_vn_symbol(&h.symbol, Some(st));
        let has_legacy_exchange_bars = ["HOSE", "HNX", "UPCOM"].into_iter().any(|ex| {
            ex != resolved_latest.exchange
                && SymbolKey::new(ex, &resolved_latest.symbol)
                    .ok()
                    .and_then(|sk| {
                        st.series_meta(&sumi_data::SeriesKey::new(
                            &sk,
                            Interval::D1,
                            Adjustment::Splits,
                        ))
                        .ok()
                        .flatten()
                    })
                    .is_some_and(|m| m.bar_count > 0)
        });

        let query_d1_window = |sk: &SymbolKey, adj: Adjustment| -> Vec<sumi_data::OhlcvBar> {
            if has_legacy_exchange_bars {
                return query_stitched_d1_bars_readonly(st, sk, adj, 5_000);
            }
            let qmode = if cutoff_end_ms == i64::MAX {
                sumi_data::BarQueryMode::Init
            } else {
                sumi_data::BarQueryMode::Forward {
                    before_ms: cutoff_end_ms,
                }
            };
            st.query_bars(
                &sumi_data::SeriesKey::new(sk, Interval::D1, adj),
                qmode,
                420,
            )
            .map(|p| p.bars)
            .unwrap_or_default()
        };

        let mut splits_bars = query_d1_window(&resolved_latest, Adjustment::Splits);
        let sym_key = if !splits_bars.is_empty() {
            resolved_latest
        } else if let Ok(parsed_hint) = SymbolKey::parse(&h.canonical_ticker) {
            splits_bars = query_d1_window(&parsed_hint, Adjustment::Splits);
            parsed_hint
        } else {
            resolved_latest
        };
        let mut splits: Vec<_> = splits_bars
            .into_iter()
            .map(|b| b.to_core_candle(Interval::D1))
            .filter(|c| candle_ict_civil_days(c.timestamp) <= cutoff_days)
            .collect();
        if splits.len() > 400 {
            splits = splits.split_off(splits.len() - 400);
        }
        let mut unadj: Vec<_> = query_d1_window(&sym_key, Adjustment::Unadjusted)
            .into_iter()
            .map(|b| b.to_core_candle(Interval::D1))
            .filter(|c| candle_ict_civil_days(c.timestamp) <= cutoff_days)
            .collect();
        if unadj.len() > 400 {
            unadj = unadj.split_off(unadj.len() - 400);
        }

        if let Some(last_s) = splits.last() {
            close_splits_opt = Some(last_s.close);
            let k_raw =
                sumi_core::forensics::causal_same_day_split_factor_k(&splits, &unadj, cutoff_days);
            let ds = candle_ict_civil_days(last_s.timestamp);
            let same_day_u_opt = unadj
                .iter()
                .rfind(|u| candle_ict_civil_days(u.timestamp) <= ds)
                .filter(|u| u.close > 0.0 && candle_ict_civil_days(u.timestamp) == ds)
                .map(|u| u.close);
            let bar_dt = candle_ymd_string(last_s.timestamp);
            // When `Unadjusted` lags `Splits` by 1 bar (`same_day_u_opt.is_none()`) on an ex-dividend
            // or ex-split session (`ds`), `causal_same_day_split_factor_k` sees only `T-1` (`k_raw = k(T-1)`).
            // At the head of `sumi_market.db`'s `Adjustment::Splits` series (`ds >= splits_head_days`),
            // backward-adjusted `Splits` is already in `ds`'s `1.0x` nominal VND scale — so projecting
            // through `k(T-1)` would mix `T-1` (`anchor_u`, `sma50`, `kl`) with `T` (`cur_px`) on `<= 8%`
            // cash dividends or `>= 2%` intraday moves and falsely trigger `ACTION_BREACH_SL`.
            let splits_head_days = st
                .series_meta(&sumi_data::SeriesKey::new(
                    &sym_key,
                    Interval::D1,
                    Adjustment::Splits,
                ))
                .ok()
                .flatten()
                .filter(|m| m.bar_count > 0 && m.latest_ms > 0)
                .map(|m| candle_ict_civil_days(m.latest_ms.div_euclid(1_000)));
            let (ws_matches_post_event_splits, synthetic_non_unit_head) = if same_day_u_opt
                .is_none()
                && bar_dt.as_str() == ws_as_of
                && cur_px > 0.0
                && last_s.close > 0.0
                && k_raw > 1e-6
                && (k_raw - 1.0).abs() > 0.015
            {
                let projected_prev_scale = last_s.close / k_raw;
                let rel_diff_splits = (cur_px - last_s.close).abs() / last_s.close;
                let rel_diff_prev = (cur_px - projected_prev_scale).abs() / projected_prev_scale;
                (
                    rel_diff_splits + 0.015 < rel_diff_prev,
                    rel_diff_prev + 0.015 < rel_diff_splits,
                )
            } else {
                (false, false)
            };
            let k = if same_day_u_opt.is_none()
                && !synthetic_non_unit_head
                && (splits_head_days.is_some_and(|hd| ds >= hd) || ws_matches_post_event_splits)
            {
                1.0
            } else {
                k_raw
            };
            let last_u = same_day_u_opt.unwrap_or_else(|| {
                if k > 1e-6 {
                    last_s.close / k
                } else {
                    last_s.close
                }
            });
            candle_lags_vnindex = vni_latest_ymd.is_some_and(|vni_dt| bar_dt.as_str() < vni_dt);
            if cur_px <= 0.0 || (last_u > 0.0 && (as_of < ws_as_of || bar_dt.as_str() > ws_as_of)) {
                cur_px = last_u;
                repriced_from_store = true;
            }
            let rvol_tail = &splits[splits.len().saturating_sub(25)..];
            day_rvol20_opt = sumi_core::scanner::compute_causal_rvol(rvol_tail, 20)
                .last()
                .copied()
                .flatten()
                .filter(|v| v.is_finite() && *v >= 0.0);
            if last_s.close > 0.0
                && let Some(prev_s) = splits
                    .iter()
                    .rev()
                    .skip(1)
                    .find(|c| candle_ict_civil_days(c.timestamp) < ds && c.close > 0.0)
            {
                let anchor_u = if last_u > 0.0 { last_u } else { cur_px };
                let eff_today_px =
                    if bar_dt.as_str() < ws_as_of && !repriced_from_store && anchor_u > 0.0 {
                        anchor_u
                    } else if cur_px > 0.0 {
                        cur_px
                    } else {
                        anchor_u
                    };
                let prev_ref_vnd = anchor_u * (prev_s.close / last_s.close);
                if prev_ref_vnd.is_finite() && prev_ref_vnd > 0.0 && eff_today_px > 0.0 {
                    let chg_pct = ((eff_today_px - prev_ref_vnd) / prev_ref_vnd) * 100.0;
                    let day_pnl = (eff_today_px - prev_ref_vnd) * h.quantity;
                    if chg_pct.is_finite() && day_pnl.is_finite() {
                        prev_close_vnd_opt = Some(prev_ref_vnd);
                        day_change_pct_opt = Some(chg_pct);
                        day_pnl_vnd_opt = Some(day_pnl);
                    }
                }
            }
            latest_candle_date = Some(bar_dt);
            split_factor_k_opt = Some(k);
            let closes: Vec<f64> = splits.iter().map(|c| c.close).collect();
            sma20_vnd_opt = compute_sma_slices(&closes, 20)
                .last()
                .copied()
                .flatten()
                .map(|v| v / k);
            sma50_vnd_opt = compute_sma_slices(&closes, 50)
                .last()
                .copied()
                .flatten()
                .map(|v| v / k);
            let medio = compute_pa_medio_structure(&splits);
            // Polarity Guard: `Medio imp_keylevel` is ONLY a Long structural support when `m.trend == MedioTrendState::Uptrend`
            // (in `Downtrend`, `imp_keylevel` is an overhead resistance peak for Short positions!).
            uptrend_kl_vnd_opt = medio
                .last()
                .filter(|m| m.trend == MedioTrendState::Uptrend)
                .and_then(|m| m.imp_keylevel)
                .map(|kl_s| kl_s / k)
                .filter(|&kl| kl > 0.0);
        }
    }

    let eff_market_value_vnd = if repriced_from_store || h.market_value_vnd <= 0.0 {
        cur_px * h.quantity
    } else {
        h.market_value_vnd
    };
    let nav_weight_pct = (eff_market_value_vnd / nav_vnd.max(1.0)) * 100.0;
    let exceeds_max_weight_cap = nav_weight_pct > max_sym_pct + 0.05;

    let unrl_pnl_vnd = if repriced_from_store {
        (cur_px - h.avg_cost_vnd) * h.quantity
    } else {
        h.unrealized_pnl_vnd
            .unwrap_or((cur_px - h.avg_cost_vnd) * h.quantity)
    };
    let unrl_pnl_pct = if repriced_from_store {
        if h.avg_cost_vnd > 0.0 {
            ((cur_px - h.avg_cost_vnd) / h.avg_cost_vnd) * 100.0
        } else {
            0.0
        }
    } else {
        h.unrealized_pnl_pct.unwrap_or_else(|| {
            if h.avg_cost_vnd > 0.0 {
                ((cur_px - h.avg_cost_vnd) / h.avg_cost_vnd) * 100.0
            } else {
                0.0
            }
        })
    };
    let be_px = h.avg_cost_vnd * 1.006;
    let mech_sl6_px = h.avg_cost_vnd * 0.94;
    let kl_vnd_opt = if let Some(ukl) = uptrend_kl_vnd_opt {
        if unrl_pnl_pct >= 12.0 && h.avg_cost_vnd > 0.0 && cur_px > be_px {
            Some(ukl.max(be_px))
        } else {
            Some(ukl)
        }
    } else if close_splits_opt.is_some() {
        // When NOT in `Medio Uptrend`, never blindly apply `SMA50 * 0.97` above entry cost on a position
        // accumulated below `SMA50` (e.g. `MBB`: `avgCost = 15,069đ`, `SMA50 = 18,924đ`), whether in profit
        // (`cur_px > avg_cost_vnd`) or on a minor `< -6%` dip below entry (where an overhead `SMA50 * 0.97`
        // would falsely scream `VI_PHAM_SL_CAT_1_2`!), and keep `>= +12%` winners floored at `BE + 0.6%`.
        let sma50_sl_opt = sma50_vnd_opt.map(|m| m * 0.97);
        if h.avg_cost_vnd > 0.0
            && sma50_vnd_opt
                .is_none_or(|sma50| h.avg_cost_vnd < sma50 || sma50 * 0.97 >= h.avg_cost_vnd)
        {
            if cur_px > h.avg_cost_vnd {
                let base_floor = if unrl_pnl_pct >= 12.0 {
                    be_px
                } else {
                    mech_sl6_px
                };
                let floor = match sma20_vnd_opt.filter(|&m20| m20 > 0.0 && cur_px >= m20) {
                    Some(m20) => base_floor.max(m20),
                    None => base_floor,
                };
                Some(floor)
            } else {
                Some(mech_sl6_px)
            }
        } else if unrl_pnl_pct >= 12.0 && h.avg_cost_vnd > 0.0 && cur_px > be_px {
            Some(sma50_sl_opt.map_or(be_px, |s50| s50.max(be_px)))
        } else {
            sma50_sl_opt
        }
    } else {
        None
    };

    let dist_to_sl_pct = kl_vnd_opt
        .filter(|&kl| kl > 0.0 && cur_px > 0.0)
        .map(|kl| ((cur_px - kl) / kl) * 100.0);
    let has_sellable = h.sellable_qty.unwrap_or(h.quantity) > 0.0;
    let breached_mech_sl6 =
        has_sellable && h.avg_cost_vnd > 0.0 && cur_px > 0.0 && cur_px <= mech_sl6_px;
    let is_core_fundamental = sleeve_style.is_some_and(|s| s == "core_fundamental");

    let (shield_stance, mut shield_note_vi) = if !has_sellable {
        let locked_qty = h.locked_t2_qty.unwrap_or(h.quantity);
        if (dist_to_sl_pct.is_some_and(|d| d < 0.0))
            || (h.avg_cost_vnd > 0.0 && cur_px > 0.0 && cur_px <= mech_sl6_px)
        {
            (
                "GIU_THEO_SONG".to_owned(),
                format!(
                    "Toàn bộ {locked_qty:.0} CP đang chờ thanh toán bù trừ T+2.5 (khả dụng = 0) khi giá ({cur_px:.0}đ) lùi dưới mốc bảo vệ ({:.0}đ) -> Chưa thể bán cơ sở; cân nhắc rào chắn Short VN30F1M nếu thị trường gãy nền.",
                    kl_vnd_opt.unwrap_or(mech_sl6_px)
                ),
            )
        } else {
            (
                "GIU_THEO_SONG".to_owned(),
                format!(
                    "Đang chờ {locked_qty:.0} CP về tài khoản T+2.5 (khả dụng = 0){} · Tỷ trọng {:.1}% NAV.",
                    kl_vnd_opt.map_or_else(String::new, |kl| format!(" · Hỗ trợ ({kl:.0}đ)")),
                    nav_weight_pct
                ),
            )
        }
    } else if let Some(d_sl) = dist_to_sl_pct
        && d_sl < 0.0
    {
        if unrl_pnl_pct >= 0.5 {
            (
                "VI_PHAM_CHAN_LAI".to_owned(),
                format!(
                    "Giá đóng cửa ({:.0}đ, đang lãi +{unrl_pnl_pct:.1}%) đã lùi dưới mốc chặn lãi cấu trúc ({:.0}đ, {:.1}%) -> Chủ động khóa thành quả bảo vệ lãi, tránh đi tàu lượn!",
                    cur_px,
                    kl_vnd_opt.unwrap_or(0.0),
                    d_sl
                ),
            )
        } else {
            (
                "VI_PHAM_SL_CAT_1_2".to_owned(),
                format!(
                    "Giá đóng cửa ({:.0}đ) đã thủng Keylevel cắt lỗ ({:.0}đ, {:.1}%) -> Kỷ luật Cắt cứu hộ tối thiểu 1/2!",
                    cur_px,
                    kl_vnd_opt.unwrap_or(0.0),
                    d_sl
                ),
            )
        }
    } else if breached_mech_sl6 {
        (
            "VI_PHAM_SL_CAT_1_2".to_owned(),
            format!(
                "Vị thế khả dụng đã chạm ngưỡng cắt lỗ cơ học -6.0% ({unrl_pnl_pct:.1}%, giá {cur_px:.0}đ <= {mech_sl6_px:.0}đ) -> Kỷ luật Cắt cứu hộ tối thiểu 1/2 phần hàng đã về!"
            ),
        )
    } else if unrl_pnl_pct >= 24.0 {
        let core_tail = if is_core_fundamental {
            "giữ 50% Core bám SMA50 / định giá DN01"
        } else {
            "giữ 50% Core trượt theo SMA50"
        };
        let sma50_warn = if sma50_vnd_opt.is_some_and(|m50| cur_px < m50) {
            " (Cảnh báo: giá đang chớm lùi dưới SMA50 — khóa lãi ngay!)"
        } else {
            ""
        };
        (
            "CHOT_50_KHOA_LAI".to_owned(),
            format!(
                "Đệm lãi đạt +{unrl_pnl_pct:.1}% (>= +24%) -> Chốt 50% khóa lãi bỏ túi, {core_tail}.{sma50_warn}"
            ),
        )
    } else if unrl_pnl_pct >= 12.0 {
        let tight_note = if let Some(d_sl) = dist_to_sl_pct.filter(|&d| d <= 2.2) {
            format!(
                " (Đang kiểm định sát hỗ trợ {:.0}đ, đệm +{d_sl:.1}%.)",
                kl_vnd_opt.unwrap_or(be_px)
            )
        } else {
            String::new()
        };
        (
            "DOI_SL_HOA_VON".to_owned(),
            format!(
                "Đệm lãi đạt +{unrl_pnl_pct:.1}% (>= +12%) -> Dời chặn lỗ toàn bộ vị thế lên Hòa vốn BE +0.6% ({be_px:.0}đ, đủ bù phí+thuế).{tight_note}"
            ),
        )
    } else if let Some(d_sl) = dist_to_sl_pct
        && d_sl <= 2.2
    {
        (
            "CANH_BAO_SAT_SL".to_owned(),
            format!(
                "Đang áp sát mốc bảo vệ Keylevel ({:.0}đ, còn đệm +{:.1}%) -> Không mua nhồi, sẵn sàng bảo vệ vốn.",
                kl_vnd_opt.unwrap_or(0.0),
                d_sl
            ),
        )
    } else {
        (
            "GIU_THEO_SONG".to_owned(),
            format!(
                "Cấu trúc ổn định trên Keylevel{} · Tỷ trọng {:.1}% NAV.",
                kl_vnd_opt.map_or_else(String::new, |kl| format!(" ({kl:.0}đ)")),
                nav_weight_pct
            ),
        )
    };

    if exceeds_max_weight_cap {
        shield_note_vi.push_str(&format!(
            " | Vượt trần cứng {max_sym_pct:.1}% NAV ({nav_weight_pct:.1}%) — Cấm mua thêm, ưu tiên tỉa bớt về chuẩn Slot!"
        ));
    } else if nav_weight_pct > 12.55 {
        shield_note_vi.push_str(&format!(
            " | Tỷ trọng {nav_weight_pct:.1}% (> 1 Slot chuẩn 12.5%)."
        ));
    }

    if let Some(locked) = h.locked_t2_qty
        && locked > 0.0
        && matches!(
            shield_stance.as_str(),
            "VI_PHAM_SL_CAT_1_2" | "VI_PHAM_CHAN_LAI" | "CANH_BAO_SAT_SL"
        )
    {
        shield_note_vi.push_str(&format!(
            " | Kẹt T+2.5: {locked:.0} CP — cân nhắc rào chắn Short VN30F1M nếu thị trường gãy nền."
        ));
    }

    let (action_tier, action_tier_label_vi) = if has_sellable
        && matches!(
            shield_stance.as_str(),
            "VI_PHAM_SL_CAT_1_2" | "VI_PHAM_CHAN_LAI"
        ) {
        (
            "ACTION_BREACH_SL".to_owned(),
            "Tầng 1 · Ưu tiên xử lý / Đã gãy SL khả dụng".to_owned(),
        )
    } else if has_sellable && exceeds_max_weight_cap {
        (
            "ACTION_OVERWEIGHT_TRIM".to_owned(),
            format!("Tầng 2 · Quá trần >{max_sym_pct:.0}% NAV · Canh hồi hạ tỷ trọng"),
        )
    } else if has_sellable
        && matches!(
            shield_stance.as_str(),
            "DOI_SL_HOA_VON" | "CHOT_50_KHOA_LAI"
        )
    {
        (
            "ACTION_PROFIT_LOCK".to_owned(),
            "Tầng 3 · Đang khóa lãi chống tàu lượn".to_owned(),
        )
    } else if !has_sellable {
        (
            "ACTION_HOLD_OR_T2_LOCKED".to_owned(),
            "Tầng 4 · Đang chờ hàng T+2.5 về".to_owned(),
        )
    } else if shield_stance == "CANH_BAO_SAT_SL" {
        (
            "ACTION_HOLD_OR_T2_LOCKED".to_owned(),
            "Tầng 4 · Theo dõi sát mốc hỗ trợ Keylevel".to_owned(),
        )
    } else {
        (
            "ACTION_HOLD_OR_T2_LOCKED".to_owned(),
            "Tầng 4 · Giữ ổn định trên hỗ trợ".to_owned(),
        )
    };

    RealHoldingShieldItemDto {
        symbol: h.symbol.clone(),
        canonical_ticker: h.canonical_ticker.clone(),
        instrument_kind: h.instrument_kind,
        quantity: h.quantity,
        sellable_qty: h.sellable_qty,
        locked_t2_qty: h.locked_t2_qty,
        sleeve_style: None,
        bctc_game_basket: None,
        avg_cost_vnd: h.avg_cost_vnd,
        market_price_vnd: cur_px,
        market_value_vnd: eff_market_value_vnd,
        nav_weight_pct,
        exceeds_max_weight_cap,
        unrealized_pnl_vnd: unrl_pnl_vnd,
        unrealized_pnl_pct: unrl_pnl_pct,
        current_close_splits: close_splits_opt,
        split_factor_k: split_factor_k_opt,
        stop_loss_keylevel_vnd: kl_vnd_opt,
        sma20_vnd: sma20_vnd_opt,
        sma50_vnd: sma50_vnd_opt,
        dist_to_stop_loss_pct: dist_to_sl_pct,
        shield_stance,
        shield_note_vi,
        action_tier,
        action_tier_label_vi,
        latest_candle_date,
        candle_lags_vnindex,
        prev_close_vnd: prev_close_vnd_opt,
        day_change_pct: day_change_pct_opt,
        day_pnl_vnd: day_pnl_vnd_opt,
        day_rvol20: day_rvol20_opt,
    }
}

fn resolve_single_symbol_sector_fast(
    market_store: Option<&SqliteMarketStore>,
    symbol: &str,
) -> sumi_core::scanner::QmvSector {
    let sym_up = symbol
        .split(':')
        .next_back()
        .unwrap_or(symbol)
        .trim()
        .to_ascii_uppercase();
    if let Some(p) = sumi_core::scanner::lookup_qmv_profile(&sym_up) {
        return p.sector;
    }
    if let Some(st) = market_store {
        for ex in ["HOSE", "HNX", "UPCOM"] {
            if let Ok(sk) = SymbolKey::new(ex, &sym_up)
                && let Ok(Some((meta, _))) = st.get_symbol(&sk)
            {
                if let Some(sec) = meta
                    .qmv_sector
                    .as_deref()
                    .and_then(sumi_core::scanner::QmvSector::parse_str)
                {
                    return sec;
                }
                if let Some((_, sec)) = sumi_core::scanner::map_icb_to_qmv_sector(
                    meta.icb_code.as_deref(),
                    meta.icb_name.as_deref(),
                ) {
                    return sec;
                }
                break;
            }
        }
    }
    sumi_core::scanner::resolve_vn_sector_and_group(&sym_up).1
}

fn infer_fallback_bctc_game_basket(
    symbol: &str,
    sleeve_style: Option<&str>,
    market_store: Option<&SqliteMarketStore>,
    as_of: &str,
) -> String {
    let audit_opt = market_store
        .and_then(|st| {
            sumi_yumeko_bridge::evaluate_market_store_corporate_safety(st, symbol, Some(as_of)).ok()
        })
        .filter(|a| a.data_available);
    if audit_opt
        .as_ref()
        .is_some_and(|a| !a.allow_swing_trading || a.forensic_tier == "severe")
    {
        return "heavy_accrual_debt_wrap".to_owned();
    }
    let sector = resolve_single_symbol_sector_fast(market_store, symbol);
    if matches!(
        sector,
        sumi_core::scanner::QmvSector::Brokerage
            | sumi_core::scanner::QmvSector::RealEstate
            | sumi_core::scanner::QmvSector::ConstructionSteel
            | sumi_core::scanner::QmvSector::OilGasChemicals
            | sumi_core::scanner::QmvSector::OtherCyclical
    ) {
        return "cyclical_game".to_owned();
    }
    if audit_opt
        .as_ref()
        .is_some_and(|a| a.forensic_tier == "warning")
        || sleeve_style == Some("trading")
    {
        return "short_term_bctc_game".to_owned();
    }
    "good_no_game".to_owned()
}

fn holding_shield_surgical_priority_key(item: &RealHoldingShieldItemDto) -> (u8, u8) {
    let is_weak_or_cyclical_basket = item
        .bctc_game_basket
        .as_deref()
        .is_some_and(|b| !matches!(b, "good_no_game" | "core_compounder"))
        || item.sleeve_style.as_deref() == Some("trading");
    if item.action_tier == "ACTION_BREACH_SL"
        || matches!(
            item.shield_stance.as_str(),
            "VI_PHAM_SL_CAT_1_2" | "VI_PHAM_CHAN_LAI"
        )
    {
        if item.shield_stance == "VI_PHAM_SL_CAT_1_2" {
            if is_weak_or_cyclical_basket {
                // P1A: SL breach + weak/cyclical/red-flag basket (`TCX, VCI` ahead of Basket-1 core!)
                (0, u8::from(!item.exceeds_max_weight_cap))
            } else if item.exceeds_max_weight_cap {
                // P1B (sub-rank 0): Oversized Basket-1 SL breach (`VCB > 20% NAV`)
                (1, 0)
            } else {
                // P1B (sub-rank 1): Other SL breaches (`BID, VNM, FPT`)
                (1, 1)
            }
        } else {
            // P1B (sub-rank 2): Profitable position breaching structural trailing stop (`PNJ`)
            (1, 2)
        }
    } else if item.action_tier == "ACTION_OVERWEIGHT_TRIM" || item.exceeds_max_weight_cap {
        // Tier 2 (`ACTION_OVERWEIGHT_TRIM` `> 20% NAV`, non-breach): right below Tier 1
        (2, 0)
    } else if item.shield_stance == "CANH_BAO_SAT_SL" {
        // Near SL watch (`<= 2.2%` buffer)
        (2, 1 + u8::from(!is_weak_or_cyclical_basket))
    } else if matches!(
        item.shield_stance.as_str(),
        "DOI_SL_HOA_VON" | "CHOT_50_KHOA_LAI"
    ) {
        // Tier 3 (`ACTION_PROFIT_LOCK`): Profitable winners locking gains pushed to the bottom
        let sub = if item.shield_stance == "CHOT_50_KHOA_LAI" {
            1
        } else {
            2
        };
        (3, sub)
    } else {
        // Tier 4 (`ACTION_HOLD_OR_T2_LOCKED`): Normal hold / T+2.5 locked (`FPT`)
        (2, 3)
    }
}

fn sort_holding_shield_items_surgically(items: &mut [RealHoldingShieldItemDto]) {
    items.sort_by(|a, b| {
        holding_shield_surgical_priority_key(a)
            .cmp(&holding_shield_surgical_priority_key(b))
            .then_with(|| b.market_value_vnd.total_cmp(&a.market_value_vnd))
            .then_with(|| a.symbol.cmp(&b.symbol))
    });
}

fn build_causal_vnindex_macro_map(
    market_store: Option<&SqliteMarketStore>,
    as_of: &str,
) -> BTreeMap<String, ForensicMacroDayState> {
    let mut out = BTreeMap::new();
    let Some(st) = market_store else {
        return out;
    };
    let cutoff_days =
        parse_iso_ymd_days(as_of).map_or(days_from_civil(2099, 12, 31), |(_, _, _, d)| d);

    let mut vni_bars = Vec::new();
    for cand in ["HOSE:VNINDEX", "INDEX:VNINDEX"] {
        if let Ok(sk) = SymbolKey::parse(cand)
            && let Ok(page) = st.query_bars(
                &SeriesKey::new(&sk, Interval::D1, Adjustment::Splits),
                BarQueryMode::Init,
                3_000,
            )
            && page.bars.len() > vni_bars.len()
        {
            vni_bars = page.bars;
        }
    }
    if vni_bars.len() < 55 {
        return out;
    }

    let candles: Vec<_> = vni_bars
        .iter()
        .map(|b| b.to_core_candle(Interval::D1))
        .filter(|c| candle_ict_civil_days(c.timestamp) <= cutoff_days)
        .collect();
    if candles.len() < 55 {
        return out;
    }

    // `[B11]`: Compute causal stock-basket breadth (`% > SMA20`, `% > SMA50`) + `"Đổi gác"` top
    // divergence when `SqliteMarketStore` holds a multi-symbol cash-equity universe (`>= 10` stocks),
    // degrading gracefully to the fast `VNINDEX SMA20/50` regime in small unit-test databases.
    let mut breadth_by_day: std::collections::HashMap<i64, (u16, u16, u16)> =
        std::collections::HashMap::new();
    let mut candidate_tickers: Vec<String> = Vec::with_capacity(120);
    let mut seen_cand = BTreeSet::new();
    for q60 in sumi_core::scanner::QMV60_SYMBOLS {
        let tk = if q60.contains(':') {
            q60.to_owned()
        } else {
            format!(
                "{}:{q60}",
                sumi_data::types::infer_vn_exchange_for_ticker(q60, false)
            )
        };
        if seen_cand.insert(tk.clone()) {
            candidate_tickers.push(tk);
        }
    }
    if let Ok(local_syms) = st.search_local_symbols("", None, 120) {
        for s in local_syms {
            if !matches!(s.exchange.as_str(), "HOSE" | "HNX" | "UPCOM")
                || s.market_type == "index"
                || s.market_type == "futures"
                || s.symbol.starts_with("VN30F")
                || sumi_data::ResolvedSymbol::is_vn_market_index_symbol(&s.symbol)
                || sumi_data::cafef_importer::is_vn_covered_warrant_ticker(&s.symbol)
                || sumi_data::cafef_importer::is_vn_etf_or_fund_ticker(&s.symbol)
            {
                continue;
            }
            if seen_cand.insert(s.ticker.clone()) {
                candidate_tickers.push(s.ticker);
            }
        }
    }

    let mut loaded_stocks = 0usize;
    for tk in candidate_tickers {
        if loaded_stocks >= 60 {
            break;
        }
        let Ok(sk) = SymbolKey::parse(&tk) else {
            continue;
        };
        let bars = if sumi_data::personal_gateway::KNOWN_HOSE_MIGRATED_TICKERS
            .contains(&sk.symbol.as_str())
        {
            query_stitched_d1_bars_readonly(st, &sk, Adjustment::Splits, 2_200)
        } else {
            let Ok(page) = st.query_bars(
                &SeriesKey::new(&sk, Interval::D1, Adjustment::Splits),
                BarQueryMode::Init,
                2_200,
            ) else {
                continue;
            };
            page.bars
        };
        if bars.len() < 55 {
            continue;
        }
        let sc: Vec<_> = bars
            .iter()
            .map(|b| b.to_core_candle(Interval::D1))
            .filter(|c| candle_ict_civil_days(c.timestamp) <= cutoff_days)
            .collect();
        if sc.len() < 55 {
            continue;
        }
        loaded_stocks += 1;
        let s_closes: Vec<f64> = sc.iter().map(|c| c.close).collect();
        let s_m20 = compute_sma_slices(&s_closes, 20);
        let s_m50 = compute_sma_slices(&s_closes, 50);
        let mut seen_sym_day = BTreeSet::new();
        for idx in 50..sc.len() {
            let d_ict = candle_ict_civil_days(sc[idx].timestamp);
            if !seen_sym_day.insert(d_ict) {
                continue;
            }
            let Some(m20_v) = s_m20[idx] else { continue };
            let Some(m50_v) = s_m50[idx] else { continue };
            let ent = breadth_by_day.entry(d_ict).or_insert((0, 0, 0));
            ent.0 = ent.0.saturating_add(1);
            if s_closes[idx] > m20_v {
                ent.1 = ent.1.saturating_add(1);
            }
            if s_closes[idx] > m50_v {
                ent.2 = ent.2.saturating_add(1);
            }
        }
    }

    let closes: Vec<f64> = candles.iter().map(|c| c.close).collect();
    let sma20 = compute_sma_slices(&closes, 20);
    let sma50 = compute_sma_slices(&closes, 50);

    let mut used_dates = BTreeSet::new();
    for i in 50..candles.len() {
        let d_ict = candle_ict_civil_days(candles[i].timestamp);
        let dt = candle_ymd_string(candles[i].timestamp);
        let c = closes[i];
        let Some(m20) = sma20[i] else { continue };
        let Some(m50) = sma50[i] else { continue };
        let prev_m50 = sma50[i.saturating_sub(5)].unwrap_or(m50);
        let prev_c = closes[i.saturating_sub(1)];
        let day_drop_pct = if prev_c > 0.0 {
            ((c - prev_c) / prev_c) * 100.0
        } else {
            0.0
        };

        let breadth_opt = breadth_by_day
            .get(&d_ict)
            .copied()
            .filter(|(tot, _, _)| *tot >= 10);
        let prev5_day = candle_ict_civil_days(candles[i.saturating_sub(5)].timestamp);
        let prev5_breadth_pct20 = breadth_by_day
            .get(&prev5_day)
            .copied()
            .filter(|(tot, _, _)| *tot >= 10)
            .map(|(tot, a20, _)| (f64::from(a20) / f64::from(tot)) * 100.0);
        let recent_20d_high = closes[i.saturating_sub(20)..=i]
            .iter()
            .copied()
            .fold(c, f64::max);

        let (ceiling, guard_change) = if let Some((tot, a20, a50)) = breadth_opt {
            let pct20 = (f64::from(a20) / f64::from(tot)) * 100.0;
            let pct50 = (f64::from(a50) / f64::from(tot)) * 100.0;
            // `"Đổi gác"` top breadth divergence (VNINDEX propped near 20D highs by a few pillars while
            // >= 70% of the stock basket breaks below SMA20) OR heavy wide-breadth distribution break
            let top_breadth_divergence = recent_20d_high > 0.0
                && closes[i.saturating_sub(5)].max(c) >= recent_20d_high * 0.97
                && pct20 < 32.0
                && prev5_breadth_pct20.is_some_and(|p5| p5 - pct20 >= 18.0);
            let guard_alert = (day_drop_pct <= -3.2 && c < m20)
                || (day_drop_pct <= -2.6 && c < m20 && pct20 < 34.0)
                || top_breadth_divergence;
            let severe_bear = (c < m20 * 0.985 && c < m50 * 0.985 && m20 < m50 && m50 < prev_m50)
                || (c < m20 && c < m50 && pct20 < 22.0 && pct50 < 28.0);
            let ceil = if severe_bear || guard_alert {
                "0/3"
            } else if c < m50 || pct50 < 38.0 {
                "1/3"
            } else if c >= m20 && m20 >= m50 && pct20 >= 58.0 && pct50 >= 52.0 {
                "3/3"
            } else {
                "2/3"
            };
            (ceil, guard_alert)
        } else {
            // Fast VNINDEX SMA20/50 fallback when DB has < 10 cash equities
            let guard_alert = day_drop_pct <= -3.2 && c < m20;
            let severe_bear = c < m20 * 0.985 && c < m50 * 0.985 && m20 < m50 && m50 < prev_m50;
            let ceil = if severe_bear || guard_alert {
                "0/3"
            } else if c < m50 {
                "1/3"
            } else if c >= m20 && m20 >= m50 {
                "3/3"
            } else {
                "2/3"
            };
            (ceil, guard_alert)
        };

        if used_dates.insert(dt.clone()) {
            let pct20_opt =
                breadth_opt.map(|(tot, a20, _)| (f64::from(a20) / f64::from(tot)) * 100.0);
            let pct50_opt =
                breadth_opt.map(|(tot, _, a50)| (f64::from(a50) / f64::from(tot)) * 100.0);
            let gearbox = sumi_core::indicators::compute_causal_market_slot_gearbox(
                Some(&candles[..=i]),
                pct50_opt,
            );
            let eff_b20 = pct20_opt.unwrap_or(if c >= m20 { 58.0 } else { 32.0 });
            let eff_b50 =
                gearbox
                    .pit_breadth_above_sma50_pct
                    .unwrap_or(if c >= m50 { 56.0 } else { 34.0 });
            let slope_5d = prev5_breadth_pct20.map_or(0.0, |p5| eff_b20 - p5);
            let u7_div = recent_20d_high > 0.0
                && closes[i.saturating_sub(5)].max(c) >= recent_20d_high * 0.97
                && eff_b20 < 38.0
                && slope_5d <= -12.0;
            let sentiment = if guard_change {
                sumi_core::scanner::qmv_breadth::MarketSentimentState::PostDistributionBullTrap
            } else if eff_b20 < 18.0 && eff_b50 < 24.0 {
                sumi_core::scanner::qmv_breadth::MarketSentimentState::ExtremePanicWashout
            } else if c < m50 {
                sumi_core::scanner::qmv_breadth::MarketSentimentState::BearishContraction
            } else if eff_b20 >= 78.0 {
                sumi_core::scanner::qmv_breadth::MarketSentimentState::OverheatedSaturation
            } else if eff_b50 >= 55.0 {
                sumi_core::scanner::qmv_breadth::MarketSentimentState::BroadExpansion
            } else {
                sumi_core::scanner::qmv_breadth::MarketSentimentState::HealthyAccumulation
            };
            let tac =
                sumi_core::scanner::tactical_phase::classify_market_tactical_phase_from_inputs(
                    sumi_core::scanner::tactical_phase::TacticalMacroInputs {
                        gearbox,
                        bbs20_pct: eff_b20,
                        bbs50_pct: eff_b50,
                        bbs200_pct: eff_b50,
                        bbs20_slope_5d: slope_5d,
                        dt1_inflow_pct: eff_b20,
                        sentiment,
                        index_breadth_divergence: u7_div,
                        guard_change_red_alert: guard_change,
                        post_distribution_bull_trap: guard_change && c >= m50,
                    },
                );
            let eff_slots = if guard_change || ceiling == "0/3" {
                0
            } else {
                gearbox.max_slots
            };
            out.insert(
                dt,
                ForensicMacroDayState {
                    exposure_ceiling_code: ceiling.to_owned(),
                    guard_change_alert: guard_change,
                    vnindex_downtrend: c < m50 && m20 < m50,
                    slot_gearbox_max: Some(eff_slots),
                    tactical_phase_num: Some(tac.phase_number),
                },
            );
        }
    }

    out
}

fn resolve_companion_yumeko_bridge_for_memory_db(
    memory_db_path: &std::path::Path,
) -> Option<YumekoReadOnlyBridge> {
    let p_norm = memory_db_path.to_string_lossy().replace('\\', "/");
    let is_temp = memory_db_path.starts_with(std::env::temp_dir())
        || p_norm.contains("/tmp/")
        || p_norm.contains("/var/folders/")
        || p_norm.to_ascii_lowercase().contains("/appdata/local/temp/");
    if is_temp {
        // 1. Prefer sibling `yumeko-app.sqlite` inside the same TempDir when present
        if let Some(parent) = memory_db_path.parent() {
            for dir in [Some(parent), parent.parent()].into_iter().flatten() {
                let sib = dir.join("yumeko-app.sqlite");
                if sib.is_file() {
                    return Some(YumekoReadOnlyBridge::new(sib, None));
                }
            }
        }
        // 2. Strict TempDir isolation: never touch `~/.local/share/yumeko` unless explicitly overridden
        if std::env::var_os("YUMEKO_DATA_DIR").is_none()
            && std::env::var_os("YUMEKO_SQLITE_PATH").is_none()
            && std::env::var_os("YUMEKO_APP_SQLITE").is_none()
        {
            return None;
        }
    }
    Some(YumekoReadOnlyBridge::discover_default())
}

impl SumiAgentMemoryStore {
    /// Distills quantitative `forensic_v4_*` lessons into `agent_lessons` via `record_lesson()`
    /// (passing all 4 `FinancialSkillsGuard::validate` filters, each with a distinct `pattern_tag`
    /// so `search_pit_session_history` lineage deduplication never drops lessons).
    fn distill_forensic_v4_lessons(&self, report: &PersonalForensicsFullReport, as_of: &str) {
        if report.campaigns.is_empty() {
            return;
        }
        if let Ok(conn) = self.connect() {
            let _ = conn.execute(
                "DELETE FROM agent_lessons WHERE lesson_id LIKE 'forensic_v4_%'",
                [],
            );
        }
        let clamp_dt = |d: &str| -> String {
            if d <= as_of {
                d.to_owned()
            } else {
                as_of.to_owned()
            }
        };

        let push_lesson = |lesson_id: String,
                           symbol: Option<String>,
                           pattern_tag: &str,
                           created_date: String,
                           resolved_date: String,
                           markdown: String| {
            let rec = crate::AgentLessonRecord {
                lesson_id,
                decision_id: None,
                symbol,
                pattern_tag: pattern_tag.to_owned(),
                created_date: clamp_dt(&created_date),
                resolved_date: clamp_dt(&resolved_date),
                lesson_markdown: markdown,
                status: "approved".to_owned(),
            };
            let _ = self.record_lesson(&rec);
        };

        // 1. Portfolio-level top mistake buckets (distinct `pattern_tag` per mistake code)
        for bucket in report.fingerprint.top_mistakes.iter().take(6) {
            let tag = match bucket.mistake_code {
                PersonalMistakeCode::M01CounterRegimeBuy => "forensic_v4_m01_gearbox",
                PersonalMistakeCode::M02FomoChase => "forensic_v4_m02_vp60_hvn",
                PersonalMistakeCode::M03AveragingDownLoser => "forensic_v4_m03_averaging_down",
                PersonalMistakeCode::M04BagholdingNoSl => "forensic_v4_m04_sl6_t5",
                PersonalMistakeCode::M05DispositionEarlyExit => "forensic_v4_m05_early_exit",
                PersonalMistakeCode::M06PrematureFallingKnife => "forensic_v4_m06_quarantine_node7",
                PersonalMistakeCode::M07BulltrapT25Breakout => "forensic_v4_m07_breakout_base",
                PersonalMistakeCode::M08PennyBoCungCorpRisk => "forensic_v4_m08_forensic_bctc",
                PersonalMistakeCode::M09OversizedSingleBet => "forensic_v4_m09_slot_cap",
                PersonalMistakeCode::M10OvertradingChurn => "forensic_v4_m10_churn_revenge",
            };
            let ev_dt = bucket
                .most_recent_date
                .as_deref()
                .unwrap_or(as_of)
                .to_owned();
            let ex_sym = bucket.most_recent_symbol.as_deref().unwrap_or("danh mục");
            let rule_note = match bucket.mistake_code {
                PersonalMistakeCode::M09OversizedSingleBet => {
                    "Kỷ luật Sumi v4.3.1: Giới hạn quy mô 1 Slot chuẩn ở mức 12.5% và trần cứng đơn lẻ 20.0% tính trên tổng giá trị ròng."
                }
                PersonalMistakeCode::M03AveragingDownLoser => {
                    "Kỷ luật Sumi v4.3.1: Tuyệt đối cấm cưa chân bàn vị thế âm hoặc lấy tiền chốt mã khỏe trên SMA50 đem nuôi mã yếu dưới SMA50."
                }
                PersonalMistakeCode::M04BagholdingNoSl => {
                    "Kỷ luật Sumi v4.3.1: Chặn lỗ cơ học -6.0% trên phần khả dụng, kiểm tra Time-Stop T+5 và dời hòa vốn +0.6% ngay khi lãi nổi chạm +12.0%."
                }
                PersonalMistakeCode::M02FomoChase => {
                    "Kỷ luật Sumi v4.3.1: Tránh rướn giá khi Tiền Bão Hòa xa SMA20 hoặc sát dưới tường cung VP60 HVN có tỷ lệ lợi nhuận trên rủi ro dưới 1.2."
                }
                PersonalMistakeCode::M01CounterRegimeBuy => {
                    "Kỷ luật Sumi v4.3.1: Khi Đồng hồ Hộp số Vốn khóa 0 Slot (Pha 5 hoặc VNINDEX dưới SMA50), đứng ngoài bảo toàn tiền mặt."
                }
                PersonalMistakeCode::M06PrematureFallingKnife => {
                    "Kỷ luật Sumi v4.3.1: Không bắt đáy sớm trong Nút 6-7 tái phân phối hoặc dưới biên VP60 VAL khi cấu trúc chưa xác nhận đảo chiều."
                }
                PersonalMistakeCode::M10OvertradingChurn => {
                    "Kỷ luật Sumi v4.3.1: Giới hạn tối đa 10 lần khớp lệnh chất lượng mỗi tháng và nghỉ tĩnh tâm 48 giờ sau khi đóng chiến dịch thua lỗ."
                }
                _ => "Kỷ luật Sumi v4.3.1: Tuân thủ trọn vẹn danh sách kiểm tra trước giao dịch.",
            };
            let md = format!(
                "Gương soi thực chứng {} ({}): Ghi nhận {} chiến dịch vi phạm ({} chiến dịch âm, tổng học phí -{:.2} triệu VND, ví dụ gần nhất tại mã {}). {}",
                bucket.short_code,
                bucket.title_vi,
                bucket.campaign_count,
                bucket.losing_count,
                bucket.financial_damage_vnd / 1_000_000.0,
                ex_sym,
                rule_note
            );
            push_lesson(
                format!(
                    "forensic_v4_bucket_{}",
                    bucket.short_code.to_ascii_lowercase()
                ),
                None,
                tag,
                ev_dt.clone(),
                ev_dt,
                md,
            );
        }

        // 2. Round-trip giveback aggregate lesson (`>= +12%` True Causal MFE turned negative)
        let round_trips: Vec<_> = report
            .campaigns
            .iter()
            .filter(|c| !c.is_administrative_seeded && c.is_round_trip_giveback)
            .collect();
        if !round_trips.is_empty() {
            let latest_dt = round_trips
                .iter()
                .map(|c| {
                    if c.status == "open" || c.exit_date.is_none() {
                        as_of
                    } else {
                        c.exit_date.as_deref().unwrap_or(as_of)
                    }
                })
                .max()
                .unwrap_or(as_of)
                .to_owned();
            let names: Vec<String> = round_trips
                .iter()
                .take(5)
                .map(|c| {
                    if c.status == "open" || c.exit_date.is_none() {
                        format!(
                            "{} (đỉnh lãi nổi +{:.1}tr -> đang nắm giữ {:.1}tr tính đến {})",
                            c.symbol,
                            c.peak_unrealized_pnl_vnd / 1_000_000.0,
                            c.realized_net_pnl_vnd / 1_000_000.0,
                            as_of
                        )
                    } else {
                        format!(
                            "{} (đỉnh lãi nổi +{:.1}tr -> kết thúc {:.1}tr)",
                            c.symbol,
                            c.peak_unrealized_pnl_vnd / 1_000_000.0,
                            c.realized_net_pnl_vnd / 1_000_000.0
                        )
                    }
                })
                .collect();
            let md = format!(
                "Hồ sơ đi tàu lượn chuyển lãi thành lỗ ({} chiến dịch): {}. Quy tắc bắt buộc Sumi v4.3.1: Khi đệm lãi nổi chạm +12.0% phải dời chặn lỗ lên Hòa vốn +0.6%, và khi chạm +24.0% thu 50% lợi nhuận về tiền mặt.",
                round_trips.len(),
                names.join("; ")
            );
            push_lesson(
                "forensic_v4_portfolio_round_trip_giveback".to_owned(),
                None,
                "forensic_v4_m04_round_trip",
                latest_dt.clone(),
                latest_dt,
                md,
            );
        }

        // 3. "Cắt hoa tưới cỏ dại" aggregate lesson
        let cut_flowers: Vec<_> = report
            .campaigns
            .iter()
            .filter(|c| !c.is_administrative_seeded && c.is_cut_flowers_water_weeds)
            .collect();
        if !cut_flowers.is_empty() {
            let latest_dt = cut_flowers
                .iter()
                .map(|c| c.entry_date.as_str())
                .max()
                .unwrap_or(as_of)
                .to_owned();
            let syms: Vec<&str> = cut_flowers
                .iter()
                .take(5)
                .map(|c| c.symbol.as_str())
                .collect();
            let md = format!(
                "Cảnh báo hành vi Cắt hoa tưới cỏ dại ({} chiến dịch: {}): Đóng sớm mã khỏe đang sinh lời trên SMA50 rồi trong 3 ngày chuyển vốn sang bồi thêm vị thế yếu dưới SMA50. Phải giữ phần lõi mã dẫn dắt và dừng hẳn việc nuôi mã gãy nền.",
                cut_flowers.len(),
                syms.join(", ")
            );
            push_lesson(
                "forensic_v4_portfolio_cut_flowers".to_owned(),
                None,
                "forensic_v4_m03_cut_flowers",
                latest_dt.clone(),
                latest_dt,
                md,
            );
        }

        // 4a. Per-symbol lessons for top `3` `is_lucky_quarantine_win` sorted DESCENDING by `realized_net_pnl_vnd`
        // so large lucky wins (e.g. `HDC +35.94tr`) are never truncated by ascending loss sorting!
        let mut seen_sym_tags = BTreeSet::new();
        let mut lucky_candidates: Vec<_> = report
            .campaigns
            .iter()
            .filter(|c| !c.is_administrative_seeded && c.is_lucky_quarantine_win)
            .collect();
        lucky_candidates.sort_by(|a, b| b.realized_net_pnl_vnd.total_cmp(&a.realized_net_pnl_vnd));
        for c in lucky_candidates.into_iter().take(3) {
            let canon = if c.canonical_ticker.contains(':') {
                c.canonical_ticker.to_ascii_uppercase()
            } else {
                format!("HOSE:{}", c.symbol.to_ascii_uppercase())
            };
            let ptag = "forensic_v4_symbol_lucky_quarantine";
            let dedup_k = format!("{canon}:{ptag}");
            if !seen_sym_tags.insert(dedup_k) {
                continue;
            }
            let is_open_camp = c.status == "open" || c.exit_date.is_none();
            let span_lbl = if is_open_camp {
                format!("mở ngày {}, đang nắm giữ tính đến {}", c.entry_date, as_of)
            } else {
                format!("mở ngày {}", c.entry_date)
            };
            let md = format!(
                "Cách ly thống kê Nukida tại {} ({span_lbl}): Chiến dịch lãi +{:.2} triệu VND nhưng điểm vào nằm trong vùng Nút 6-7 tái phân phối / dưới biên VP60 VAL. Đây là kết quả may mắn sai quy tắc, tuyệt đối không dùng làm mẫu hình chuẩn để lặp lại.",
                canon,
                c.realized_net_pnl_vnd / 1_000_000.0
            );
            let res_dt = if is_open_camp {
                as_of.to_owned()
            } else {
                c.exit_date.as_deref().unwrap_or(as_of).to_owned()
            };
            push_lesson(
                format!(
                    "forensic_v4_sym_{}_lucky_quarantine",
                    c.symbol.to_ascii_lowercase()
                ),
                Some(canon),
                ptag,
                c.entry_date.clone(),
                res_dt,
                md,
            );
        }

        // 4b. Per-symbol lessons for top losing / round-trip giveback campaigns (`symbol = Some("HOSE:VCI")`)
        let mut sym_candidates: Vec<_> = report
            .campaigns
            .iter()
            .filter(|c| {
                !c.is_administrative_seeded
                    && !c.is_lucky_quarantine_win
                    && (c.is_round_trip_giveback
                        || c.realized_net_pnl_vnd <= -15_000_000.0
                        || (c.status == "open" && c.open_unrealized_pnl_vnd <= -15_000_000.0))
            })
            .collect();
        sym_candidates.sort_by(|a, b| {
            b.is_round_trip_giveback
                .cmp(&a.is_round_trip_giveback)
                .then_with(|| a.realized_net_pnl_vnd.total_cmp(&b.realized_net_pnl_vnd))
        });

        for c in sym_candidates.into_iter().take(10) {
            let canon = if c.canonical_ticker.contains(':') {
                c.canonical_ticker.to_ascii_uppercase()
            } else {
                format!("HOSE:{}", c.symbol.to_ascii_uppercase())
            };
            let is_open_camp = c.status == "open" || c.exit_date.is_none();
            let (ptag, md) = if c.is_round_trip_giveback {
                if is_open_camp {
                    (
                        "forensic_v4_symbol_round_trip",
                        format!(
                            "Vết xe đổ tàu lượn tại {} (mở ngày {}, đang nắm giữ tính đến {}): Chiến dịch từng đạt lãi nổi nhân quả +{:.1}% (+{:.2} triệu VND) nhưng không dời điểm bảo vệ hòa vốn +0.6% ở mốc +12%, hiện lô đang giữ ghi nhận {:.2} triệu VND (tổng ròng {:.2} triệu VND).",
                            canon,
                            c.entry_date,
                            as_of,
                            c.mfe_pct,
                            c.peak_unrealized_pnl_vnd / 1_000_000.0,
                            c.open_unrealized_pnl_vnd / 1_000_000.0,
                            c.realized_net_pnl_vnd / 1_000_000.0
                        ),
                    )
                } else {
                    (
                        "forensic_v4_symbol_round_trip",
                        format!(
                            "Vết xe đổ tàu lượn tại {} ({} -> {}): Chiến dịch từng đạt lãi nổi nhân quả +{:.1}% (+{:.2} triệu VND) nhưng không dời điểm bảo vệ hòa vốn +0.6% ở mốc +12%, dẫn tới đảo chiều lỗ ròng {:.2} triệu VND.",
                            canon,
                            c.entry_date,
                            c.exit_date.as_deref().unwrap_or(as_of),
                            c.mfe_pct,
                            c.peak_unrealized_pnl_vnd / 1_000_000.0,
                            c.realized_net_pnl_vnd / 1_000_000.0
                        ),
                    )
                }
            } else {
                let codes: Vec<&str> = c.mistake_codes.iter().map(|m| m.short_code()).collect();
                let code_str = if codes.is_empty() {
                    "quản trị rủi ro".to_owned()
                } else {
                    codes.join(", ")
                };
                if is_open_camp {
                    let open_pnl_clause = if c.realized_partial_pnl_vnd.abs() > 1_000.0
                        || c.cash_dividends_vnd > 1_000.0
                    {
                        format!(
                            "Đã chốt từng phần {:+.2} triệu VND (cổ tức tiền mặt +{:.2} triệu VND), riêng lô còn nắm giữ đang âm tạm tính {:.2} triệu VND (tổng ròng {:+.2} triệu VND)",
                            c.realized_partial_pnl_vnd / 1_000_000.0,
                            c.cash_dividends_vnd / 1_000_000.0,
                            c.open_unrealized_pnl_vnd / 1_000_000.0,
                            c.realized_net_pnl_vnd / 1_000_000.0
                        )
                    } else {
                        format!(
                            "Lô đang nắm giữ âm tạm tính {:.2} triệu VND ({:.1}%)",
                            c.open_unrealized_pnl_vnd.min(c.realized_net_pnl_vnd) / 1_000_000.0,
                            c.realized_return_pct
                        )
                    };
                    (
                        "forensic_v4_symbol_loss_mirror",
                        format!(
                            "Tiền sử thua lỗ tại {} (mở ngày {}, đang nắm giữ tính đến {}): {}, ghi nhận lỗi {}. Kiểm tra kỹ cấu trúc Keylevel, tường cung VP60 HVN và kỷ luật chặn lỗ -6.0% trước khi mở vị thế mới.",
                            canon, c.entry_date, as_of, open_pnl_clause, code_str
                        ),
                    )
                } else {
                    (
                        "forensic_v4_symbol_loss_mirror",
                        format!(
                            "Tiền sử thua lỗ tại {} (mở ngày {}, đóng ngày {}): Lỗ ròng {:.2} triệu VND ({:.1}%), ghi nhận lỗi {}. Kiểm tra kỹ cấu trúc Keylevel, tường cung VP60 HVN và kỷ luật chặn lỗ -6.0% trước khi mở vị thế mới.",
                            canon,
                            c.entry_date,
                            c.exit_date.as_deref().unwrap_or(as_of),
                            c.realized_net_pnl_vnd / 1_000_000.0,
                            c.realized_return_pct,
                            code_str
                        ),
                    )
                }
            };
            let dedup_k = format!("{canon}:{ptag}");
            if !seen_sym_tags.insert(dedup_k) {
                continue;
            }
            let res_dt = if is_open_camp {
                as_of.to_owned()
            } else {
                c.exit_date.as_deref().unwrap_or(as_of).to_owned()
            };
            push_lesson(
                format!(
                    "forensic_v4_sym_{}_{}",
                    c.symbol.to_ascii_lowercase(),
                    ptag.strip_prefix("forensic_v4_symbol_").unwrap_or(ptag)
                ),
                Some(canon),
                ptag,
                c.entry_date.clone(),
                res_dt,
                md,
            );
        }
    }
}

fn dm01_holdings_to_real_holding_items(
    items: &[(String, sumi_yumeko_bridge::Dm01HoldingDto)],
) -> Vec<sumi_data::RealHoldingItemDto> {
    items
        .iter()
        .filter(|(_, h)| h.quantity > 1e-6)
        .map(|(sym, h)| {
            let sym_up = sym.trim().to_ascii_uppercase();
            let cost_basis_vnd = h.quantity * h.avg_cost_vnd;
            sumi_data::RealHoldingItemDto {
                symbol: sym_up.clone(),
                canonical_ticker: format!("HOSE:{sym_up}"),
                instrument_kind: sumi_data::classify_vn_personal_instrument(&sym_up),
                state: "yumeko_ro_snapshot".to_owned(),
                quantity: h.quantity,
                sellable_qty: h.sellable_qty,
                locked_t2_qty: h.locked_t2_qty,
                avg_cost_vnd: h.avg_cost_vnd,
                cost_basis_vnd,
                market_price_vnd: h.current_price_vnd,
                market_value_vnd: h.current_value_vnd,
                unrealized_pnl_vnd: Some(h.unrealized_pnl_vnd),
                unrealized_pnl_pct: Some(h.unrealized_pnl_pct),
                realized_pnl_vnd: None,
                nav_weight_pct: Some(h.weight_pct),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sumi_data::personal_gateway::AdvisorProfileSyncDto;
    use sumi_data::types::OhlcvBar;

    fn sample_workspace(rev: &str) -> RealPortfolioWorkspaceSnapshotDto {
        RealPortfolioWorkspaceSnapshotDto {
            workspace_revision: rev.to_owned(),
            as_of: "2026-06-01".to_owned(),
            nav_vnd: 500_000_000.0,
            cash_vnd: 500_000_000.0,
            market_value_vnd: 0.0,
            opening_date: Some("2025-01-01".to_owned()),
            opening_cash_vnd: Some(500_000_000.0),
            performance_start: Some("2025-01-02".to_owned()),
            period_start: Some("2025-01-02".to_owned()),
            opening_positions: Vec::new(),
            holdings: Vec::new(),
            annual_table: Vec::new(),
            contributions: Vec::new(),
            advisor_profile: AdvisorProfileSyncDto::default(),
            synced_at_ms: 1_765_000_000_000,
            borrowed_from_yumeko: false,
        }
    }

    #[test]
    fn n3_forensics_cache_never_blocks_or_overwrites_yumeko_m08_corporate_safety() {
        let tmp = tempfile::tempdir().unwrap();
        let mem = SumiAgentMemoryStore::open(&tmp.path().join("brain"), None).unwrap();
        let mkt = SqliteMarketStore::open(tmp.path().join("market.db")).unwrap();

        // Seed 65 daily bars for `HOSE:COOK` ending before `2026-06-01`
        let cook_key = SymbolKey::new("HOSE", "COOK").unwrap();
        let start_day = days_from_civil(2026, 2, 1);
        let bars: Vec<OhlcvBar> = (0..65)
            .map(|i| {
                let ts_ms = (start_day + i) * 86_400_000;
                let px = 20_000.0 - (i as f64) * 50.0 + ((i % 5) as f64) * 180.0;
                let vol = 400_000.0 + ((i * 137) % 13) as f64 * 140_000.0;
                OhlcvBar::new(ts_ms, px + 100.0, px + 450.0, px - 350.0, px, vol)
            })
            .collect();
        for adj in [Adjustment::Splits, Adjustment::Unadjusted] {
            mkt.upsert_bars(
                &SeriesKey::new(&cook_key, Interval::D1, adj),
                &bars,
                "seed",
                Some(true),
            )
            .unwrap();
        }
        let buy_dt = candle_ymd_string((start_day + 30) * 86_400);
        let sell_dt = candle_ymd_string((start_day + 45) * 86_400);

        mem.persist_personal_gateway_bundle(&FullPersonalGatewayBundle {
            workspace: sample_workspace("rev_n3_m08"),
            transactions: vec![
                RealBrokerTransactionRecord {
                    tx_uid: "cook_buy".to_owned(),
                    upstream_id: Some(1),
                    trade_date: buy_dt,
                    symbol: "COOK".to_owned(),
                    canonical_ticker: "HOSE:COOK".to_owned(),
                    instrument_kind: RealInstrumentKind::Equity,
                    order_side: "BUY".to_owned(),
                    quantity: 5_000.0,
                    price_vnd: 18_500.0,
                    gross_amount_vnd: 92_500_000.0,
                    fee_vnd: 138_750.0,
                    tax_pit_vnd: 0.0,
                    external_value_vnd: None,
                    synced_at_ms: 1_765_000_000_000,
                },
                RealBrokerTransactionRecord {
                    tx_uid: "cook_sell".to_owned(),
                    upstream_id: Some(2),
                    trade_date: sell_dt,
                    symbol: "COOK".to_owned(),
                    canonical_ticker: "HOSE:COOK".to_owned(),
                    instrument_kind: RealInstrumentKind::Equity,
                    order_side: "SELL".to_owned(),
                    quantity: 5_000.0,
                    price_vnd: 17_750.0,
                    gross_amount_vnd: 88_750_000.0,
                    fee_vnd: 133_125.0,
                    tax_pit_vnd: 88_750.0,
                    external_value_vnd: None,
                    synced_at_ms: 1_765_000_000_000,
                },
            ],
            dividends: Vec::new(),
            dividends_fetched_ok: true,
            full_resync_performed: true,
            pages_fetched: 1,
            backfilled_symbols: Vec::new(),
        })
        .unwrap();

        // Build an absent Yumeko bridge, an initially empty Yumeko SQLite (0 BCTC rows), and then populate `COOK` unsafe BCTC rows!
        let absent_bridge = YumekoReadOnlyBridge::new(tmp.path().join("missing.sqlite"), None);
        let yumeko_db = tmp.path().join("yumeko-app.sqlite");
        {
            let rw = rusqlite::Connection::open(&yumeko_db).unwrap();
            rw.execute_batch(
                "CREATE TABLE symbol_valuation_snapshots (
                    symbol TEXT NOT NULL,
                    period TEXT NOT NULL,
                    content_date TEXT,
                    source_family TEXT NOT NULL,
                    pe REAL, pb REAL, ps REAL, ev_ebitda REAL,
                    eps REAL, bvps REAL, roe REAL, roa REAL, debt_to_equity REAL,
                    metrics_json TEXT
                );",
            )
            .unwrap();
        }
        let live_bridge = YumekoReadOnlyBridge::new(yumeko_db.clone(), None);

        // 1a. Compute WITHOUT Yumeko DB (`absent_bridge`): caches `has_yumeko_corp_safety=0` (no `M08`)
        let rep_no_yumeko = mem
            .compute_personal_forensics(Some(&mkt), Some(&absent_bridge), "2026-06-01", true)
            .unwrap();
        assert!(
            !rep_no_yumeko.campaigns[0]
                .mistake_codes
                .iter()
                .any(|m| m.short_code() == "M08")
        );

        // 1b. Compute WITH an existing but 0-row `yumeko-app.sqlite`: MUST NOT mark `has_yumeko_corp_safety=1`!
        let rep_empty_yumeko = mem
            .compute_personal_forensics(Some(&mkt), Some(&live_bridge), "2026-06-01", true)
            .unwrap();
        assert!(
            !rep_empty_yumeko.campaigns[0]
                .mistake_codes
                .iter()
                .any(|m| m.short_code() == "M08")
        );

        // Populate `COOK` unsafe BCTC rows into `yumeko-app.sqlite`
        {
            let rw = rusqlite::Connection::open(&yumeko_db).unwrap();
            rw.execute(
                "INSERT INTO symbol_valuation_snapshots VALUES ('COOK','2025','2026-02-01','dn01',-5.0,-0.5,0.8,99.0,-1800,-1200,-22.0,-8.0,4.5,?1)",
                params![r#"{"revenue":1200,"receivables":1100,"gross_profit":120,"total_assets":5000,"current_assets":900,"ppe":300,"net_income":-450,"ocf":-1800,"equity":-600}"#],
            )
            .unwrap();
            rw.execute(
                "INSERT INTO symbol_valuation_snapshots VALUES ('COOK','2024','2025-02-01','dn01',-6.0,0.2,0.9,50.0,-900,800,-15.0,-5.0,3.2,?1)",
                params![r#"{"revenue":1000,"receivables":350,"gross_profit":200,"total_assets":4800,"current_assets":1500,"ppe":600,"net_income":-200,"ocf":-150,"equity":400}"#],
            )
            .unwrap();
        }

        // 2. Compute WITH populated `live_bridge`: `has_yumeko_corp_safety=0` MUST NOT block `has_yumeko_corp_safety=1`!
        let rep_with_yumeko = mem
            .compute_personal_forensics(Some(&mkt), Some(&live_bridge), "2026-06-01", true)
            .unwrap();
        assert!(
            rep_with_yumeko.campaigns[0]
                .mistake_codes
                .iter()
                .any(|m| m.short_code() == "M08"),
            "Yumeko BCTC unsafe COOK campaign MUST be tagged M08 even after prior no-Yumeko / empty-Yumeko runs!"
        );

        let expected_wm = resolve_market_candles_watermark_as_of(Some(&mkt), "2026-06-01");
        assert!(expected_wm.is_some());
        let expected_yumeko_key =
            build_forensics_cache_key("rev_n3_m08", true, expected_wm.as_deref());
        let cached_rev_after_yumeko: String = mem
            .connect()
            .unwrap()
            .query_row(
                "SELECT workspace_revision FROM personal_forensics_cache WHERE id = 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(cached_rev_after_yumeko, expected_yumeko_key);

        // 2b. Unbridged + no-market-store call (`None, None`) MUST hit the prefix-matched protected cache!
        let rep_no_store_no_bridge = mem
            .compute_personal_forensics(None, None, "2026-06-01", false)
            .unwrap();
        assert!(
            rep_no_store_no_bridge.campaigns[0]
                .mistake_codes
                .iter()
                .any(|m| m.short_code() == "M08"),
            "Prefix fallback when market_store.is_none() must preserve cached M08 report!"
        );

        // 3. Subsequent calls with `None` or `absent_bridge` (`allow_cache_write = true`) MUST BOTH preserve
        // `has_yumeko_corp_safety=1` in SQLite AND serve the cached `M08`-enriched report consistently!
        let rep_via_none = mem
            .compute_personal_forensics(Some(&mkt), None, "2026-06-01", true)
            .unwrap();
        assert!(
            rep_via_none.campaigns[0]
                .mistake_codes
                .iter()
                .any(|m| m.short_code() == "M08"),
            "Unbridged call must serve already-cached has_yumeko_corp_safety=1 report preserving M08!"
        );
        let rep_via_absent = mem
            .compute_personal_forensics(Some(&mkt), Some(&absent_bridge), "2026-06-01", true)
            .unwrap();
        assert!(
            rep_via_absent.campaigns[0]
                .mistake_codes
                .iter()
                .any(|m| m.short_code() == "M08"),
            "Unavailable-bridge call must serve already-cached has_yumeko_corp_safety=1 report preserving M08!"
        );

        let cached_rev_preserved: String = mem
            .connect()
            .unwrap()
            .query_row(
                "SELECT workspace_revision FROM personal_forensics_cache WHERE id = 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            cached_rev_preserved, expected_yumeko_key,
            "Unbridged / unavailable-bridge calls MUST NEVER overwrite a Yumeko-backed forensics cache row!"
        );

        // 4. Subsequent `live_bridge` read (`allow_cache_write = false`) hits protected `has_yumeko_corp_safety=1` cache with `M08` intact!
        let rep_cached = mem
            .compute_personal_forensics(Some(&mkt), Some(&live_bridge), "2026-06-01", false)
            .unwrap();
        assert!(
            rep_cached.campaigns[0]
                .mistake_codes
                .iter()
                .any(|m| m.short_code() == "M08")
        );
    }

    #[test]
    fn n3_persist_personal_gateway_bundle_purges_forensics_cache_on_resync_tx_div_or_backfill_even_same_revision()
     {
        let tmp = tempfile::tempdir().unwrap();
        let mem = SumiAgentMemoryStore::open(&tmp.path().join("brain"), None).unwrap();
        let mkt = SqliteMarketStore::open(tmp.path().join("market.db")).unwrap();
        let absent_bridge = YumekoReadOnlyBridge::new(tmp.path().join("missing.sqlite"), None);

        let cache_count = || -> i64 {
            mem.connect()
                .unwrap()
                .query_row("SELECT COUNT(*) FROM personal_forensics_cache", [], |r| {
                    r.get(0)
                })
                .unwrap()
        };
        let warm_cache = || {
            let _ = mem
                .compute_personal_forensics(Some(&mkt), Some(&absent_bridge), "2026-06-01", true)
                .unwrap();
            assert_eq!(cache_count(), 1);
        };

        // Initial persist + warm cache
        mem.persist_personal_gateway_bundle(&FullPersonalGatewayBundle {
            workspace: sample_workspace("rev_const"),
            transactions: Vec::new(),
            dividends: Vec::new(),
            dividends_fetched_ok: true,
            full_resync_performed: true,
            pages_fetched: 1,
            backfilled_symbols: Vec::new(),
        })
        .unwrap();
        warm_cache();

        // 0. True no-op incremental sync on same `rev_const` -> preserves cache!
        mem.persist_personal_gateway_bundle(&FullPersonalGatewayBundle {
            workspace: sample_workspace("rev_const"),
            transactions: Vec::new(),
            dividends: Vec::new(),
            dividends_fetched_ok: false,
            full_resync_performed: false,
            pages_fetched: 0,
            backfilled_symbols: Vec::new(),
        })
        .unwrap();
        assert_eq!(cache_count(), 1);

        // 1. `backfilled_symbols` non-empty on same `rev_const` -> MUST delete cache!
        mem.persist_personal_gateway_bundle(&FullPersonalGatewayBundle {
            workspace: sample_workspace("rev_const"),
            transactions: Vec::new(),
            dividends: Vec::new(),
            dividends_fetched_ok: false,
            full_resync_performed: false,
            pages_fetched: 0,
            backfilled_symbols: vec!["HOSE:BSR".to_owned()],
        })
        .unwrap();
        assert_eq!(cache_count(), 0);
        warm_cache();

        // 2. `transactions` non-empty on same `rev_const` -> MUST delete cache!
        mem.persist_personal_gateway_bundle(&FullPersonalGatewayBundle {
            workspace: sample_workspace("rev_const"),
            transactions: vec![RealBrokerTransactionRecord {
                tx_uid: "tx1".to_owned(),
                upstream_id: Some(10),
                trade_date: "2026-05-10".to_owned(),
                symbol: "FPT".to_owned(),
                canonical_ticker: "HOSE:FPT".to_owned(),
                instrument_kind: RealInstrumentKind::Equity,
                order_side: "BUY".to_owned(),
                quantity: 100.0,
                price_vnd: 130_000.0,
                gross_amount_vnd: 13_000_000.0,
                fee_vnd: 19_500.0,
                tax_pit_vnd: 0.0,
                external_value_vnd: None,
                synced_at_ms: 1_765_000_000_000,
            }],
            dividends: Vec::new(),
            dividends_fetched_ok: false,
            full_resync_performed: false,
            pages_fetched: 1,
            backfilled_symbols: Vec::new(),
        })
        .unwrap();
        assert_eq!(cache_count(), 0);
        warm_cache();

        // 3. `dividends` non-empty on same `rev_const` -> MUST delete cache!
        mem.persist_personal_gateway_bundle(&FullPersonalGatewayBundle {
            workspace: sample_workspace("rev_const"),
            transactions: Vec::new(),
            dividends: vec![RealBrokerDividendRecord {
                div_uid: "div1".to_owned(),
                upstream_id: Some(20),
                ex_or_pay_date: "2026-05-15".to_owned(),
                symbol: "FPT".to_owned(),
                stock_shares: 0,
                cash_vnd: 100_000.0,
                synced_at_ms: 1_765_000_000_000,
            }],
            dividends_fetched_ok: true,
            full_resync_performed: false,
            pages_fetched: 0,
            backfilled_symbols: Vec::new(),
        })
        .unwrap();
        assert_eq!(cache_count(), 0);
        warm_cache();

        // 4. `full_resync_performed == true` on same `rev_const` -> MUST delete cache!
        mem.persist_personal_gateway_bundle(&FullPersonalGatewayBundle {
            workspace: sample_workspace("rev_const"),
            transactions: Vec::new(),
            dividends: Vec::new(),
            dividends_fetched_ok: false,
            full_resync_performed: true,
            pages_fetched: 1,
            backfilled_symbols: Vec::new(),
        })
        .unwrap();
        assert_eq!(cache_count(), 0);
        warm_cache();

        // 5. `workspace_revision` changed (`rev_next != rev_const`) -> MUST delete cache!
        mem.persist_personal_gateway_bundle(&FullPersonalGatewayBundle {
            workspace: sample_workspace("rev_next"),
            transactions: Vec::new(),
            dividends: Vec::new(),
            dividends_fetched_ok: false,
            full_resync_performed: false,
            pages_fetched: 0,
            backfilled_symbols: Vec::new(),
        })
        .unwrap();
        assert_eq!(cache_count(), 0);
    }

    #[test]
    fn pit_holding_shield_reconstructs_historical_wac_without_leaking_future_ws_holdings() {
        let tmp = tempfile::tempdir().unwrap();
        let mem = SumiAgentMemoryStore::open(&tmp.path().join("agent_brain"), None).unwrap();

        // Workspace synced at `2026-12-15` holds `MWG` (bought in 2026) and ZERO `FPT` (sold in 2025),
        // while in `2024-06-15` the trader actually held `FPT` (`1,000` bought in `2024-02-01` @ `100,000`
        // + `150` stock dividend shares on `2024-06-01` = `1,150` shares, WAC = `100_000_000 / 1_150`)!
        let ws = RealPortfolioWorkspaceSnapshotDto {
            workspace_revision: "rev_pit_shield".to_owned(),
            as_of: "2026-12-15".to_owned(),
            nav_vnd: 500_000_000.0,
            cash_vnd: 250_000_000.0,
            market_value_vnd: 250_000_000.0,
            opening_date: Some("2021-01-01".to_owned()),
            opening_cash_vnd: Some(200_000_000.0),
            performance_start: Some("2021-01-01".to_owned()),
            period_start: Some("2021-01-01".to_owned()),
            opening_positions: Vec::new(),
            holdings: vec![sumi_data::RealHoldingItemDto {
                symbol: "MWG".to_owned(),
                canonical_ticker: "HOSE:MWG".to_owned(),
                instrument_kind: RealInstrumentKind::Equity,
                state: "live".to_owned(),
                quantity: 4_000.0,
                sellable_qty: Some(4_000.0),
                locked_t2_qty: Some(0.0),
                avg_cost_vnd: 62_500.0,
                cost_basis_vnd: 250_000_000.0,
                market_price_vnd: 62_500.0,
                market_value_vnd: 250_000_000.0,
                unrealized_pnl_vnd: Some(0.0),
                unrealized_pnl_pct: Some(0.0),
                realized_pnl_vnd: Some(0.0),
                nav_weight_pct: Some(50.0),
            }],
            annual_table: Vec::new(),
            contributions: Vec::new(),
            advisor_profile: AdvisorProfileSyncDto::default(),
            synced_at_ms: 1_765_000_000_000,
            borrowed_from_yumeko: false,
        };
        mem.persist_personal_gateway_bundle(&FullPersonalGatewayBundle {
            workspace: ws,
            transactions: vec![
                RealBrokerTransactionRecord {
                    tx_uid: "tx_fpt_buy_2024".to_owned(),
                    upstream_id: Some(1),
                    trade_date: "2024-02-01".to_owned(),
                    symbol: "FPT".to_owned(),
                    canonical_ticker: "HOSE:FPT".to_owned(),
                    instrument_kind: RealInstrumentKind::Equity,
                    order_side: "BUY".to_owned(),
                    quantity: 1_000.0,
                    price_vnd: 100_000.0,
                    gross_amount_vnd: 100_000_000.0,
                    fee_vnd: 0.0,
                    tax_pit_vnd: 0.0,
                    external_value_vnd: None,
                    synced_at_ms: 1_765_000_000_000,
                },
                RealBrokerTransactionRecord {
                    tx_uid: "tx_fpt_sell_2025".to_owned(),
                    upstream_id: Some(2),
                    trade_date: "2025-03-10".to_owned(),
                    symbol: "FPT".to_owned(),
                    canonical_ticker: "HOSE:FPT".to_owned(),
                    instrument_kind: RealInstrumentKind::Equity,
                    order_side: "SELL".to_owned(),
                    quantity: 1_150.0,
                    price_vnd: 140_000.0,
                    gross_amount_vnd: 161_000_000.0,
                    fee_vnd: 0.0,
                    tax_pit_vnd: 0.0,
                    external_value_vnd: None,
                    synced_at_ms: 1_765_000_000_000,
                },
                RealBrokerTransactionRecord {
                    tx_uid: "tx_mwg_buy_2026".to_owned(),
                    upstream_id: Some(3),
                    trade_date: "2026-08-01".to_owned(),
                    symbol: "MWG".to_owned(),
                    canonical_ticker: "HOSE:MWG".to_owned(),
                    instrument_kind: RealInstrumentKind::Equity,
                    order_side: "BUY".to_owned(),
                    quantity: 4_000.0,
                    price_vnd: 62_500.0,
                    gross_amount_vnd: 250_000_000.0,
                    fee_vnd: 0.0,
                    tax_pit_vnd: 0.0,
                    external_value_vnd: None,
                    synced_at_ms: 1_765_000_000_000,
                },
            ],
            dividends: vec![RealBrokerDividendRecord {
                div_uid: "div_fpt_2024".to_owned(),
                upstream_id: Some(10),
                ex_or_pay_date: "2024-06-01".to_owned(),
                symbol: "FPT".to_owned(),
                stock_shares: 150,
                cash_vnd: 0.0,
                synced_at_ms: 1_765_000_000_000,
            }],
            dividends_fetched_ok: true,
            full_resync_performed: true,
            pages_fetched: 1,
            backfilled_symbols: Vec::new(),
        })
        .unwrap();

        // Historical `as_of = 2024-06-15 < ws.as_of` MUST show ONLY `FPT` (`1,150` shares) and NEVER leak `MWG`!
        let hist_shield = mem
            .evaluate_personal_holding_shield(None, "2024-06-15")
            .unwrap();
        assert_eq!(hist_shield.holdings.len(), 1);
        assert_eq!(hist_shield.holdings[0].symbol, "FPT");
        assert!((hist_shield.holdings[0].quantity - 1_150.0).abs() < 1e-6);
        assert!(
            (hist_shield.holdings[0].avg_cost_vnd - (100_000_000.0 / 1_150.0)).abs() < 1.0,
            "Stock dividend must dilute WAC proportionally"
        );

        // Live `as_of = 2026-12-15 >= ws.as_of` uses `ws.holdings` directly (`MWG` `4,000` shares)
        let live_shield = mem
            .evaluate_personal_holding_shield(None, "2026-12-15")
            .unwrap();
        assert_eq!(live_shield.holdings.len(), 1);
        assert_eq!(live_shield.holdings[0].symbol, "MWG");
        assert!((live_shield.holdings[0].quantity - 4_000.0).abs() < 1e-6);

        // Offline fresher Yumeko `personal_portfolio_snapshots` (`2026-12-16 > 2026-12-15`) with `ExactDecimalString`
        let sib_yumeko = tmp.path().join("yumeko-app.sqlite");
        {
            let yc = rusqlite::Connection::open(&sib_yumeko).unwrap();
            yc.execute_batch(
                "CREATE TABLE personal_portfolio_snapshots (
                    requested_as_of TEXT NOT NULL, effective_as_of TEXT NOT NULL,
                    portfolio_json TEXT NOT NULL, snapshot_sha256 TEXT NOT NULL, stored_at TEXT NOT NULL
                );",
            )
            .unwrap();
            let pjson = r#"{"audited_holdings":[{"symbol":"VCB","quantity":"2000","avg_cost":"66600.00","current_price":"92500.00","current_value":"185000000.00"}]}"#;
            yc.execute(
                "INSERT INTO personal_portfolio_snapshots VALUES ('2026-12-16', '2026-12-16', ?1, 'sha', '2026-12-16T09:00:00Z')",
                rusqlite::params![pjson],
            )
            .unwrap();
        }
        let fresher_shield = mem
            .evaluate_personal_holding_shield(None, "2026-12-16")
            .unwrap();
        assert!(fresher_shield.borrowed_from_yumeko_vault);
        assert_eq!(fresher_shield.holdings.len(), 1);
        assert_eq!(fresher_shield.holdings[0].symbol, "VCB");
        assert!((fresher_shield.holdings[0].avg_cost_vnd - 66_600.0).abs() < 1e-6);
    }

    #[test]
    fn pretrade_guard_blocks_fomo_out_of_weekly_plan_and_sideway_breakout_entries() {
        let tmp = tempfile::tempdir().unwrap();
        let brain_dir = tmp.path().join("agent_brain");
        let mem = SumiAgentMemoryStore::open(&brain_dir, None).unwrap();

        let mk_branch =
            |code: &str, badge: &str, forbid_bo: bool| sumi_yumeko_bridge::WeeklyScenarioBranchV1 {
                scenario_code: code.to_owned(),
                badge_vi: badge.to_owned(),
                vnindex_trigger_vi: "VNINDEX 1240-1275".to_owned(),
                vnindex_floor: Some(1_240.0),
                vnindex_ceiling: Some(1_275.0),
                tm_ts_mbz_trigger_vi: "MB20 45".to_owned(),
                max_equity_exposure_pct: 50.0,
                max_slots: 3,
                forbid_breakout_entries: forbid_bo,
                focus_symbols: vec![sumi_yumeko_bridge::WeeklyFocusSymbolPlanV1 {
                    symbol: "FPT".to_owned(),
                    sector: "Công nghệ".to_owned(),
                    money_tier: "DT1".to_owned(),
                    role_tag: "second_touch_buy".to_owned(),
                    second_touch_buy_low_vnd: Some(98_000.0),
                    second_touch_buy_high_vnd: Some(100_000.0),
                    stop_loss_vnd: Some(94_500.0),
                    tranche_fraction_label: "1/3".to_owned(),
                    tranche_fraction: 0.3333,
                    raw_consensus_tp_vnd: Some(130_000.0),
                    haircut_tp_minus_one_third_vnd: Some(120_000.0),
                    rebalance_t0_buy_support_vnd: Some(98_500.0),
                    rebalance_t0_sell_resist_vnd: Some(106_000.0),
                    rebalance_t0_note_vi: "Đảo T+0".to_owned(),
                }],
                sector_rotations: vec![sumi_yumeko_bridge::WeeklySectorRotationPairV1 {
                    trim_from_sector: "Thép".to_owned(),
                    trim_from_symbol: Some("HSG".to_owned()),
                    rotate_to_sector: "Công nghệ".to_owned(),
                    rotate_to_dt1_symbol: "FPT".to_owned(),
                    tranche_label: "Dịch ngồi 1/3".to_owned(),
                    rationale_vi: "Xoay sang DT1".to_owned(),
                }],
                vn30f1m_t2_hedge: sumi_yumeko_bridge::WeeklyVn30f1mHedgePlanV1 {
                    locked_t2_notional_vnd: 0.0,
                    portfolio_beta: 1.0,
                    vn30f1m_ref_points: 1_350.0,
                    hedge_coverage_ratio_min: 0.30,
                    hedge_coverage_ratio_max: 0.50,
                    recommended_short_contracts_min: 0,
                    recommended_short_contracts_max: 0,
                    trigger_and_unwind_rule_vi: "0đ".to_owned(),
                },
                action_playbook_vi: "Cấm mua BO".to_owned(),
            };

        let mut plan = sumi_yumeko_bridge::WeeklyScenarioPlanV1 {
            schema_version: sumi_yumeko_bridge::WEEKLY_SCENARIO_PLAN_SCHEMA_V1.to_owned(),
            week_id: "2026-W51".to_owned(),
            as_of: "2026-12-18".to_owned(),
            status: "sealed".to_owned(),
            active_scenario_code: "sideway_box".to_owned(),
            title_vi: "Kế hoạch 2026-W51".to_owned(),
            gate_summary_vi: "Sideway".to_owned(),
            scenarios: vec![
                mk_branch("bull", "🟢 Thuận lợi (Bull)", false),
                mk_branch("sideway_box", "🟡 Đi ngang Phân hóa (Sideway Box)", true),
                mk_branch("risk_off", "🔴 Phòng thủ Đổi gác (Risk-Off)", true),
            ],
            prior_week_adherence: None,
            source_device_id: "macos-test".to_owned(),
            updated_at_utc: "2026-12-18T10:00:00Z".to_owned(),
            sealed_at_utc: Some("2026-12-18T10:00:00Z".to_owned()),
            plan_sha256: String::new(),
        };
        plan.plan_sha256 = plan.compute_canonical_plan_sha256().unwrap();
        plan.verify_sha256().unwrap();

        let plans_dir = tmp.path().join("weekly_scenario_plans");
        std::fs::create_dir_all(&plans_dir).unwrap();
        std::fs::write(
            plans_dir.join("2026-W51.json"),
            serde_json::to_string_pretty(&plan).unwrap(),
        )
        .unwrap();

        // 1. Out-of-plan ticker (@DIG) -> triggers M02 FOMO warning in `triggered_warnings`
        let fomo_verdict = mem
            .evaluate_pretrade_guard_for_symbol(
                None,
                None,
                "HOSE:DIG",
                "BUY",
                Some(22_000.0),
                Some(20_500.0),
                Some(26_000.0),
                Some(1_000.0),
                "2/3",
                false,
                "2026-12-19",
                false,
            )
            .unwrap();
        assert!(!fomo_verdict.passed_clean);
        assert!(
            fomo_verdict
                .triggered_warnings
                .iter()
                .any(|w| w.short_code == "M02" && w.warning_message_vi.contains("NGOÀI danh sách")),
            "expected out-of-plan M02 FOMO warning, got: {:?}",
            fomo_verdict.triggered_warnings
        );

        // 2. In-plan ticker (@FPT) chasing Breakout at 105,500 (> 100,000 2nd-touch cap) in Sideway Box -> triggers M07 Breakout Lock!
        let bo_verdict = mem
            .evaluate_pretrade_guard_for_symbol(
                None,
                None,
                "HOSE:FPT",
                "BUY",
                Some(105_500.0),
                Some(98_000.0),
                Some(120_000.0),
                Some(500.0),
                "2/3",
                false,
                "2026-12-19",
                false,
            )
            .unwrap();
        assert!(!bo_verdict.passed_clean);
        assert_eq!(bo_verdict.recommended_wait_price_vnd, Some(100_000.0));
        assert!(
            bo_verdict
                .triggered_warnings
                .iter()
                .any(|w| w.short_code == "M07"
                    && w.warning_message_vi.contains("KHÓA CẤM MUA BREAKOUT")),
            "expected M07 breakout lock warning, got: {:?}",
            bo_verdict.triggered_warnings
        );

        // 3. In-plan ticker (@FPT) at 2nd-touch zone (99,000 <= 100,000) -> 0 Weekly Plan FOMO warnings!
        let touch2_verdict = mem
            .evaluate_pretrade_guard_for_symbol(
                None,
                None,
                "HOSE:FPT",
                "BUY",
                Some(99_000.0),
                Some(94_500.0),
                Some(120_000.0),
                Some(500.0),
                "2/3",
                false,
                "2026-12-19",
                false,
            )
            .unwrap();
        assert!(
            !touch2_verdict
                .triggered_warnings
                .iter()
                .any(|w| w.warning_message_vi.contains("[Kế hoạch Tuần")),
            "2nd-touch entry inside plan must not emit Weekly Plan FOMO warnings: {:?}",
            touch2_verdict.triggered_warnings
        );

        // 4. Strict PIT gate: querying 2026-12-15 (< plan.as_of 2026-12-18) must NOT leak future weekly plan!
        let pit_verdict = mem
            .evaluate_pretrade_guard_for_symbol(
                None,
                None,
                "HOSE:DIG",
                "BUY",
                Some(22_000.0),
                Some(20_500.0),
                Some(26_000.0),
                Some(1_000.0),
                "2/3",
                false,
                "2026-12-15",
                false,
            )
            .unwrap();
        assert!(
            !pit_verdict
                .triggered_warnings
                .iter()
                .any(|w| w.warning_message_vi.contains("[Kế hoạch Tuần")),
            "PIT gate must not apply future 2026-12-18 weekly plan on 2026-12-15!"
        );
    }

    #[test]
    fn forensics_v43_shield_tiers_guarded_lessons_recall_and_replay_isolation() {
        let tmp = tempfile::tempdir().unwrap();
        let mem = SumiAgentMemoryStore::open(&tmp.path().join("brain"), None).unwrap();
        let mkt = SqliteMarketStore::open(tmp.path().join("market.db")).unwrap();
        let absent_bridge = YumekoReadOnlyBridge::new(tmp.path().join("missing.sqlite"), None);

        // Seed 75 bars of HOSE:VCI so a buy at day 20 rallies +18% (> +12% round-trip threshold) and crashes to -10% at day 55
        let vci_key = SymbolKey::new("HOSE", "VCI").unwrap();
        let start_day = days_from_civil(2026, 1, 5);
        let bars: Vec<OhlcvBar> = (0..75)
            .map(|i| {
                let ts_ms = (start_day + i) * 86_400_000;
                let px = if i < 20 {
                    30_000.0
                } else if i <= 35 {
                    30_000.0 + ((i - 20) as f64) * 400.0 // reaches 36_000 (+20% MFE!)
                } else {
                    36_000.0 - ((i - 35) as f64) * 450.0 // drops below 27_000 (-10%)
                };
                OhlcvBar::new(ts_ms, px, px + 300.0, px - 300.0, px, 1_500_000.0)
            })
            .collect();
        for adj in [Adjustment::Splits, Adjustment::Unadjusted] {
            mkt.upsert_bars(
                &SeriesKey::new(&vci_key, Interval::D1, adj),
                &bars,
                "seed",
                Some(true),
            )
            .unwrap();
        }
        let buy_dt = candle_ymd_string((start_day + 20) * 86_400);
        let sell_dt = candle_ymd_string((start_day + 55) * 86_400);

        // Legacy advisor_profile (`nav_vnd = 1B`, `max_symbol_allocation_pct = 25%`) MUST normalize to actual `ws.nav_vnd = 500M` & `20%`!
        let mut ws = sample_workspace("rev_v43_test");
        ws.as_of = "2026-06-01".to_owned();
        ws.nav_vnd = 500_000_000.0;
        ws.cash_vnd = 150_000_000.0;
        ws.advisor_profile.nav_vnd = Some(1_000_000_000.0);
        ws.advisor_profile.max_symbol_allocation_pct = 25.0;
        ws.holdings = vec![
            RealHoldingItemDto {
                symbol: "VCB".to_owned(),
                canonical_ticker: "HOSE:VCB".to_owned(),
                instrument_kind: RealInstrumentKind::Equity,
                state: "live".to_owned(),
                quantity: 1_200.0,
                sellable_qty: Some(1_200.0),
                locked_t2_qty: Some(0.0),
                avg_cost_vnd: 72_000.0,
                cost_basis_vnd: 86_400_000.0,
                market_price_vnd: 86_400.0, // +20.0% (>= +12% -> DOI_SL_HOA_VON) and 103.68M / 500M = 20.74% (> 20% cap!)
                market_value_vnd: 103_680_000.0,
                unrealized_pnl_vnd: Some(17_280_000.0),
                unrealized_pnl_pct: Some(20.0),
                realized_pnl_vnd: None,
                nav_weight_pct: Some(10.368), // stale 1B denominator from legacy profile
            },
            RealHoldingItemDto {
                symbol: "FPT".to_owned(),
                canonical_ticker: "HOSE:FPT".to_owned(),
                instrument_kind: RealInstrumentKind::Equity,
                state: "live".to_owned(),
                quantity: 500.0,
                sellable_qty: Some(500.0),
                locked_t2_qty: Some(0.0),
                avg_cost_vnd: 100_000.0,
                cost_basis_vnd: 50_000_000.0,
                market_price_vnd: 126_000.0, // +26.0% (>= +24% -> CHOT_50_KHOA_LAI)
                market_value_vnd: 63_000_000.0,
                unrealized_pnl_vnd: Some(13_000_000.0),
                unrealized_pnl_pct: Some(26.0),
                realized_pnl_vnd: None,
                nav_weight_pct: None,
            },
            RealHoldingItemDto {
                symbol: "SSI".to_owned(),
                canonical_ticker: "HOSE:SSI".to_owned(),
                instrument_kind: RealInstrumentKind::Equity,
                state: "live".to_owned(),
                quantity: 1_000.0,
                sellable_qty: Some(1_000.0),
                locked_t2_qty: Some(0.0),
                avg_cost_vnd: 30_000.0,
                cost_basis_vnd: 30_000_000.0,
                market_price_vnd: 27_900.0, // -7.0% (<= -6.0% mech SL on sellable_qty -> VI_PHAM_SL_CAT_1_2)
                market_value_vnd: 27_900_000.0,
                unrealized_pnl_vnd: Some(-2_100_000.0),
                unrealized_pnl_pct: Some(-7.0),
                realized_pnl_vnd: None,
                nav_weight_pct: None,
            },
        ];

        mem.persist_personal_gateway_bundle(&FullPersonalGatewayBundle {
            workspace: ws,
            transactions: vec![
                RealBrokerTransactionRecord {
                    tx_uid: "vci_buy_1".to_owned(),
                    upstream_id: Some(10),
                    trade_date: buy_dt,
                    symbol: "VCI".to_owned(),
                    canonical_ticker: "HOSE:VCI".to_owned(),
                    instrument_kind: RealInstrumentKind::Equity,
                    order_side: "BUY".to_owned(),
                    quantity: 4_000.0,
                    price_vnd: 30_000.0, // 120M = 24% of 500M (> 20% M09!)
                    gross_amount_vnd: 120_000_000.0,
                    fee_vnd: 180_000.0,
                    tax_pit_vnd: 0.0,
                    external_value_vnd: None,
                    synced_at_ms: 1_765_000_000_000,
                },
                RealBrokerTransactionRecord {
                    tx_uid: "vci_sell_1".to_owned(),
                    upstream_id: Some(11),
                    trade_date: sell_dt,
                    symbol: "VCI".to_owned(),
                    canonical_ticker: "HOSE:VCI".to_owned(),
                    instrument_kind: RealInstrumentKind::Equity,
                    order_side: "SELL".to_owned(),
                    quantity: 4_000.0,
                    price_vnd: 26_500.0,
                    gross_amount_vnd: 106_000_000.0,
                    fee_vnd: 159_000.0,
                    tax_pit_vnd: 106_000.0,
                    external_value_vnd: None,
                    synced_at_ms: 1_765_000_000_000,
                },
            ],
            dividends: Vec::new(),
            dividends_fetched_ok: true,
            full_resync_performed: true,
            pages_fetched: 1,
            backfilled_symbols: Vec::new(),
        })
        .unwrap();

        // 1. Shield check: +12%, +24%, -6% mech SL, and 20.0% normalized cap on actual 500M NAV!
        let shield = mem
            .evaluate_personal_holding_shield(Some(&mkt), "2026-06-01")
            .unwrap();
        assert!((shield.max_symbol_allocation_pct - 20.0).abs() < 1e-6);
        let vcb = shield.holdings.iter().find(|h| h.symbol == "VCB").unwrap();
        assert_eq!(vcb.shield_stance, "DOI_SL_HOA_VON");
        assert!(vcb.shield_note_vi.contains("BE +0.6%"));
        assert!(vcb.exceeds_max_weight_cap);
        assert!((vcb.nav_weight_pct - 20.736).abs() < 0.05);

        let fpt = shield.holdings.iter().find(|h| h.symbol == "FPT").unwrap();
        assert_eq!(fpt.shield_stance, "CHOT_50_KHOA_LAI");

        let ssi = shield.holdings.iter().find(|h| h.symbol == "SSI").unwrap();
        assert_eq!(ssi.shield_stance, "VI_PHAM_SL_CAT_1_2");

        // 2. Forensics & guarded lesson distillation check
        let rep = mem
            .compute_personal_forensics(Some(&mkt), Some(&absent_bridge), "2026-06-01", true)
            .unwrap();
        assert!(rep.campaigns[0].is_round_trip_giveback);

        // Both `"HOSE:VCI"` and bare `"VCI"` MUST recall the VCI round-trip lesson + portfolio lessons!
        let recall_full = mem
            .recall_pit_memory(Some("HOSE:VCI"), "2026-06-01", 20)
            .unwrap();
        let recall_bare = mem
            .recall_pit_memory(Some("VCI"), "2026-06-01", 20)
            .unwrap();
        assert!(
            recall_full
                .lessons
                .iter()
                .any(|l| l.symbol.as_deref() == Some("HOSE:VCI")),
            "recall_pit_memory(HOSE:VCI) must match HOSE:VCI lesson!"
        );
        assert!(
            recall_bare
                .lessons
                .iter()
                .any(|l| l.symbol.as_deref() == Some("HOSE:VCI")),
            "recall_pit_memory(VCI) must match HOSE:VCI lesson!"
        );

        // FTS5 `search_pit_session_history` must find >= 2 distinct portfolio lessons (0 lineage_key dedup loss!)
        let fts_hits = mem
            .search_pit_session_history("Kỷ luật Sumi", "2026-06-01", 10)
            .unwrap();
        assert!(
            fts_hits.len() >= 2,
            "Distinct pattern_tags must prevent lineage_key deduplication in search_pit_session_history, got {}",
            fts_hits.len()
        );

        // 3. Pre-Trade Guard must attach `matched_symbol_past_losses` (`<= 3ms`)
        let guard = mem
            .evaluate_pretrade_guard_for_symbol(
                Some(&mkt),
                Some(&absent_bridge),
                "HOSE:VCI",
                "BUY",
                Some(27_000.0),
                Some(25_500.0),
                Some(31_000.0),
                Some(1_000.0),
                "2/3",
                false,
                "2026-06-01",
                false,
            )
            .unwrap();
        assert_eq!(guard.matched_symbol_past_losses.len(), 1);
        assert!(guard.matched_symbol_past_losses[0].is_round_trip_giveback);

        // 4. Replay / historical query (`as_of = "2025-06-01" < ws.as_of`) even with `allow_cache_write = true`
        // MUST NOT overwrite `personal_forensics_cache (id=1)` (`as_of = "2026-06-01"`)!
        let _ = mem
            .compute_personal_forensics(Some(&mkt), Some(&absent_bridge), "2025-06-01", true)
            .unwrap();
        let cached_as_of: String = mem
            .connect()
            .unwrap()
            .query_row(
                "SELECT as_of FROM personal_forensics_cache WHERE id = 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            cached_as_of, "2026-06-01",
            "Historical/Replay query must NEVER overwrite live personal_forensics_cache!"
        );
    }

    #[test]
    fn goi_a1_nav_interpolation_m06_only_lucky_win_and_revenge_precision() {
        use sumi_data::personal_gateway::RealAnnualPerformanceRowDto;

        let tmp = tempfile::tempdir().unwrap();
        let mem = SumiAgentMemoryStore::open(&tmp.path().join("brain"), None).unwrap();
        let mkt = SqliteMarketStore::open(tmp.path().join("market.db")).unwrap();
        let absent_bridge = YumekoReadOnlyBridge::new(tmp.path().join("missing.sqlite"), None);

        // 1. Verify linear intra-year NAV interpolation across -1.27B withdrawal (`2.28B` Jan 1 -> `803M` Dec 11)
        let mut ws = sample_workspace("rev_goi_a1");
        ws.as_of = "2026-12-11".to_owned();
        ws.opening_date = Some("2021-06-21".to_owned());
        ws.nav_vnd = 803_000_000.0;
        ws.cash_vnd = 200_000_000.0;
        ws.annual_table = vec![RealAnnualPerformanceRowDto {
            year: 2026,
            state: "active".to_owned(),
            nav_open_vnd: Some(2_280_000_000.0),
            nav_end_vnd: Some(803_000_000.0),
            external_flow_vnd: -1_270_000_000.0,
            pnl_vnd: None,
            realized_pnl_vnd: None,
            cash_dividends_vnd: None,
            broker_costs_vnd: None,
            twr_pct: None,
            mwr_pct: None,
            benchmark_pct: None,
            excess_pp: None,
        }];
        let nav_jan = interpolate_workspace_nav_at_date(&ws, "2026-01-02");
        let nav_mid = interpolate_workspace_nav_at_date(&ws, "2026-06-22");
        let nav_dec = interpolate_workspace_nav_at_date(&ws, "2026-12-10");
        assert!(nav_jan > 2_250_000_000.0, "Jan NAV={nav_jan}");
        assert!(
            (1_450_000_000.0..=1_650_000_000.0).contains(&nav_mid),
            "Mid-year interpolated NAV={nav_mid}"
        );
        assert!(
            (800_000_000.0..=820_000_000.0).contains(&nav_dec),
            "Dec interpolated NAV={nav_dec}"
        );

        // 2. Seed uptrend STB (profitable oversized M09 winner — MUST NOT be tagged `is_lucky_quarantine_win`!),
        //    downtrend HDC (profitable M06 falling-knife winner — MUST be tagged `is_lucky_quarantine_win` and distilled!),
        //    and heavy loser DGC (closed 2026-12-09 with -20M -> triggers cross-symbol <48h revenge M10 on 2026-12-10!).
        let start_day = days_from_civil(2026, 9, 1);
        for (sym, slope) in [("STB", 250.0_f64), ("HDC", -350.0_f64), ("DGC", 0.0_f64)] {
            let sk = SymbolKey::new("HOSE", sym).unwrap();
            let bars: Vec<OhlcvBar> = (0..85)
                .map(|i| {
                    let ts_ms = (start_day + i) * 86_400_000;
                    let base = if sym == "HDC" && i >= 65 {
                        24_000.0 + ((i - 65) as f64) * 900.0
                    } else {
                        45_000.0 + (i as f64) * slope
                    };
                    let px = base.max(15_000.0);
                    OhlcvBar::new(ts_ms, px, px + 300.0, px - 300.0, px, 1_200_000.0)
                })
                .collect();
            for adj in [Adjustment::Splits, Adjustment::Unadjusted] {
                mkt.upsert_bars(
                    &SeriesKey::new(&sk, Interval::D1, adj),
                    &bars,
                    "seed",
                    Some(true),
                )
                .unwrap();
            }
        }
        let dt_stb_buy = candle_ymd_string((start_day + 55) * 86_400);
        let dt_stb_sell = candle_ymd_string((start_day + 70) * 86_400);
        let dt_hdc_buy = candle_ymd_string((start_day + 60) * 86_400); // deep downtrend below SMA20 < SMA50 -> M06!
        let dt_hdc_sell = candle_ymd_string((start_day + 78) * 86_400); // bounce -> +36M lucky win!
        let dt_dgc_buy = candle_ymd_string((start_day + 62) * 86_400);
        let dt_dgc_sell = candle_ymd_string((start_day + 80) * 86_400);
        let dt_guard_next_day = candle_ymd_string((start_day + 81) * 86_400);

        mem.persist_personal_gateway_bundle(&FullPersonalGatewayBundle {
            workspace: ws,
            transactions: vec![
                // STB: oversized (>20% of interpolated ~1.05B NAV) profitable winner -> M09, NOT lucky_quarantine_win!
                RealBrokerTransactionRecord {
                    tx_uid: "stb_b".to_owned(),
                    upstream_id: Some(1),
                    trade_date: dt_stb_buy,
                    symbol: "STB".to_owned(),
                    canonical_ticker: "HOSE:STB".to_owned(),
                    instrument_kind: RealInstrumentKind::Equity,
                    order_side: "BUY".to_owned(),
                    quantity: 6_000.0,
                    price_vnd: 58_000.0,
                    gross_amount_vnd: 348_000_000.0,
                    fee_vnd: 300_000.0,
                    tax_pit_vnd: 0.0,
                    external_value_vnd: None,
                    synced_at_ms: 1_765_000_000_000,
                },
                RealBrokerTransactionRecord {
                    tx_uid: "stb_s".to_owned(),
                    upstream_id: Some(2),
                    trade_date: dt_stb_sell,
                    symbol: "STB".to_owned(),
                    canonical_ticker: "HOSE:STB".to_owned(),
                    instrument_kind: RealInstrumentKind::Equity,
                    order_side: "SELL".to_owned(),
                    quantity: 6_000.0,
                    price_vnd: 63_000.0,
                    gross_amount_vnd: 378_000_000.0,
                    fee_vnd: 300_000.0,
                    tax_pit_vnd: 378_000.0,
                    external_value_vnd: None,
                    synced_at_ms: 1_765_000_000_000,
                },
                // HDC: M06 falling knife that won +35.9M -> MUST be `is_lucky_quarantine_win`!
                RealBrokerTransactionRecord {
                    tx_uid: "hdc_b".to_owned(),
                    upstream_id: Some(3),
                    trade_date: dt_hdc_buy,
                    symbol: "HDC".to_owned(),
                    canonical_ticker: "HOSE:HDC".to_owned(),
                    instrument_kind: RealInstrumentKind::Equity,
                    order_side: "BUY".to_owned(),
                    quantity: 4_000.0,
                    price_vnd: 24_000.0,
                    gross_amount_vnd: 96_000_000.0,
                    fee_vnd: 144_000.0,
                    tax_pit_vnd: 0.0,
                    external_value_vnd: None,
                    synced_at_ms: 1_765_000_000_000,
                },
                RealBrokerTransactionRecord {
                    tx_uid: "hdc_s".to_owned(),
                    upstream_id: Some(4),
                    trade_date: dt_hdc_sell,
                    symbol: "HDC".to_owned(),
                    canonical_ticker: "HOSE:HDC".to_owned(),
                    instrument_kind: RealInstrumentKind::Equity,
                    order_side: "SELL".to_owned(),
                    quantity: 4_000.0,
                    price_vnd: 33_200.0,
                    gross_amount_vnd: 132_800_000.0,
                    fee_vnd: 199_200.0,
                    tax_pit_vnd: 132_800.0,
                    external_value_vnd: None,
                    synced_at_ms: 1_765_000_000_000,
                },
                // DGC: heavy loss (-20M) closed 1 day before `dt_guard_next_day`
                RealBrokerTransactionRecord {
                    tx_uid: "dgc_b".to_owned(),
                    upstream_id: Some(5),
                    trade_date: dt_dgc_buy,
                    symbol: "DGC".to_owned(),
                    canonical_ticker: "HOSE:DGC".to_owned(),
                    instrument_kind: RealInstrumentKind::Equity,
                    order_side: "BUY".to_owned(),
                    quantity: 2_000.0,
                    price_vnd: 45_000.0,
                    gross_amount_vnd: 90_000_000.0,
                    fee_vnd: 135_000.0,
                    tax_pit_vnd: 0.0,
                    external_value_vnd: None,
                    synced_at_ms: 1_765_000_000_000,
                },
                RealBrokerTransactionRecord {
                    tx_uid: "dgc_s".to_owned(),
                    upstream_id: Some(6),
                    trade_date: dt_dgc_sell,
                    symbol: "DGC".to_owned(),
                    canonical_ticker: "HOSE:DGC".to_owned(),
                    instrument_kind: RealInstrumentKind::Equity,
                    order_side: "SELL".to_owned(),
                    quantity: 2_000.0,
                    price_vnd: 34_500.0,
                    gross_amount_vnd: 69_000_000.0,
                    fee_vnd: 103_500.0,
                    tax_pit_vnd: 69_000.0,
                    external_value_vnd: None,
                    synced_at_ms: 1_765_000_000_000,
                },
            ],
            dividends: Vec::new(),
            dividends_fetched_ok: true,
            full_resync_performed: true,
            pages_fetched: 1,
            backfilled_symbols: Vec::new(),
        })
        .unwrap();

        let rep = mem
            .compute_personal_forensics(Some(&mkt), Some(&absent_bridge), "2026-12-11", true)
            .unwrap();
        let stb = rep.campaigns.iter().find(|c| c.symbol == "STB").unwrap();
        assert!(
            !stb.is_lucky_quarantine_win,
            "STB M09 winner MUST NOT be tagged lucky_quarantine_win!"
        );
        let hdc = rep.campaigns.iter().find(|c| c.symbol == "HDC").unwrap();
        assert!(
            hdc.is_lucky_quarantine_win,
            "HDC M06 winner MUST be tagged lucky_quarantine_win!"
        );

        let hdc_recall = mem
            .recall_pit_memory(Some("HDC"), "2026-12-11", 20)
            .unwrap();
        assert!(
            hdc_recall
                .lessons
                .iter()
                .any(|l| l.pattern_tag == "forensic_v4_symbol_lucky_quarantine"
                    && l.symbol.as_deref() == Some("HOSE:HDC")),
            "HDC lucky quarantine lesson must be distilled cleanly!"
        );

        // Cross-symbol <48h revenge check (`STB` buy 1 day after `DGC` -21M loss) + no duplicate `ngày` on same-symbol (`DGC`)
        let cross_guard = mem
            .evaluate_pretrade_guard_for_symbol(
                Some(&mkt),
                Some(&absent_bridge),
                "HOSE:STB",
                "BUY",
                Some(62_000.0),
                Some(59_000.0),
                Some(70_000.0),
                Some(500.0),
                "2/3",
                false,
                &dt_guard_next_day,
                false,
            )
            .unwrap();
        let m10_cross = cross_guard
            .triggered_warnings
            .iter()
            .find(|w| w.short_code == "M10")
            .expect("Cross-symbol <48h revenge after -21M loss must trigger M10!");
        assert!(m10_cross.warning_message_vi.contains("DGC"));

        let same_guard = mem
            .evaluate_pretrade_guard_for_symbol(
                Some(&mkt),
                Some(&absent_bridge),
                "HOSE:DGC",
                "BUY",
                Some(35_000.0),
                Some(33_000.0),
                Some(40_000.0),
                Some(500.0),
                "2/3",
                false,
                &dt_guard_next_day,
                false,
            )
            .unwrap();
        let m10_same = same_guard
            .triggered_warnings
            .iter()
            .find(|w| w.short_code == "M10")
            .expect("Same-symbol <48h re-entry must trigger M10!");
        assert!(
            !m10_same.warning_message_vi.contains("ngày `DGC"),
            "Must not duplicate symbol/ngày in M10 warning: {}",
            m10_same.warning_message_vi
        );
    }

    #[test]
    fn shield_downtrend_mbb_polarity_trailing_profit_lock_p1a_p3_sort_and_open_air_guard() {
        let tmp = tempfile::tempdir().unwrap();
        let mem = SumiAgentMemoryStore::open(&tmp.path().join("brain"), None).unwrap();
        let mkt = SqliteMarketStore::open(tmp.path().join("market.db")).unwrap();

        let start_day = days_from_civil(2026, 9, 1);
        // 1. Seed HOSE:MBB mirroring live Dec 2026 structure: Medio Downtrend (`imp_keylevel = 20,000`),
        //    `cur_px = 17,500 < SMA20 (~18,450) < SMA50 (~18,950)`, while `avgCost = 15,069` (`+16.13%` profitable!)
        let mbb_sk = SymbolKey::new("HOSE", "MBB").unwrap();
        let mbb_bars: Vec<OhlcvBar> = (0..75)
            .map(|i| {
                let ts_ms = (start_day + i) * 86_400_000;
                let px = match i {
                    0..=35 => 18_800.0 + ((i % 7) as f64) * 90.0, // base around 19,070
                    36..=45 => 20_200.0 - ((i - 36) as f64) * 160.0, // pullback to 18,760
                    46..=56 => 18_760.0 + ((i - 46) as f64) * 124.0, // lower peak = 20,000 (`imp_keylevel`!)
                    57..=72 => 20_000.0 - ((i - 56) as f64) * 165.0, // true 2-bar break below 18,760 -> `Downtrend` (`imp_keylevel = 20,000`), drops to 17,360
                    _ => 17_500.0, // closes at 17,500 (`< SMA20` & `< SMA50`, `Downtrend imp_keylevel = 20,000`)
                };
                OhlcvBar::new(ts_ms, px, px + 120.0, px - 120.0, px, 2_000_000.0)
            })
            .collect();
        for adj in [Adjustment::Splits, Adjustment::Unadjusted] {
            mkt.upsert_bars(
                &SeriesKey::new(&mbb_sk, Interval::D1, adj),
                &mbb_bars,
                "seed",
                Some(true),
            )
            .unwrap();
        }

        // 2. Seed HOSE:PNJ in Medio Uptrend (`14,000 -> 20,500`, establishing higher trough `imp_keylevel = 18,800`,
        //    then 1-bar dip to `18,100`: `m.trend` is STILL `Uptrend`, `d_sl < 0`, while position bought at `15,000` is `+20.7%` profitable!)
        let pnj_sk = SymbolKey::new("HOSE", "PNJ").unwrap();
        let pnj_bars: Vec<OhlcvBar> = (0..75)
            .map(|i| {
                let ts_ms = (start_day + i) * 86_400_000;
                let px = match i {
                    0..=35 => 14_500.0 + (i as f64) * 130.0, // rises to 19,050
                    36..=44 => 19_050.0 - ((i - 35) as f64) * 35.0, // pullback trough ~18,735
                    45..=73 => 18_735.0 + ((i - 44) as f64) * 65.0, // true 2-bar break above 19,050 -> `Uptrend` with `imp_keylevel ~ 18,585`
                    _ => 18_100.0, // single-bar break below `imp_keylevel` while `m.trend == Uptrend`!
                };
                OhlcvBar::new(ts_ms, px, px + 150.0, px - 150.0, px, 1_500_000.0)
            })
            .collect();
        for adj in [Adjustment::Splits, Adjustment::Unadjusted] {
            mkt.upsert_bars(
                &SeriesKey::new(&pnj_sk, Interval::D1, adj),
                &pnj_bars,
                "seed",
                Some(true),
            )
            .unwrap();
        }

        let as_of = candle_ymd_string((start_day + 74) * 86_400);
        let mut ws = sample_workspace("rev_mbb_shield_fix");
        ws.as_of = as_of.clone();
        ws.nav_vnd = 800_000_000.0;
        ws.cash_vnd = 80_000_000.0;
        ws.holdings = vec![
            // Profitable MBB (+16.13%) in Medio Downtrend (`avgCost = 15,069 < SMA50`) -> MUST be `DOI_SL_HOA_VON` (`P3`, bottom!)
            RealHoldingItemDto {
                symbol: "MBB".to_owned(),
                canonical_ticker: "HOSE:MBB".to_owned(),
                instrument_kind: RealInstrumentKind::Equity,
                state: "live".to_owned(),
                quantity: 845.0,
                sellable_qty: Some(845.0),
                locked_t2_qty: Some(0.0),
                avg_cost_vnd: 15_069.0,
                cost_basis_vnd: 12_733_305.0,
                market_price_vnd: 17_500.0,
                market_value_vnd: 14_787_500.0,
                unrealized_pnl_vnd: Some(2_054_195.0),
                unrealized_pnl_pct: Some(16.13),
                realized_pnl_vnd: None,
                nav_weight_pct: Some(1.85),
            },
            // Core bank VCB underwater -15% (`good_no_game`, 120M = 15% <= 20% cap) -> `P1B`
            RealHoldingItemDto {
                symbol: "VCB".to_owned(),
                canonical_ticker: "HOSE:VCB".to_owned(),
                instrument_kind: RealInstrumentKind::Equity,
                state: "live".to_owned(),
                quantity: 2_500.0,
                sellable_qty: Some(2_500.0),
                locked_t2_qty: Some(0.0),
                avg_cost_vnd: 56_000.0,
                cost_basis_vnd: 140_000_000.0,
                market_price_vnd: 47_600.0,
                market_value_vnd: 119_000_000.0,
                unrealized_pnl_vnd: Some(-21_000_000.0),
                unrealized_pnl_pct: Some(-15.0),
                realized_pnl_vnd: None,
                nav_weight_pct: Some(14.88),
            },
            // Cyclical brokerage VCI underwater -16% (`cyclical_game`, 49.5M) -> `P1A` (MUST rank ahead of bigger 119M VCB!)
            RealHoldingItemDto {
                symbol: "VCI".to_owned(),
                canonical_ticker: "HOSE:VCI".to_owned(),
                instrument_kind: RealInstrumentKind::Equity,
                state: "live".to_owned(),
                quantity: 3_000.0,
                sellable_qty: Some(3_000.0),
                locked_t2_qty: Some(0.0),
                avg_cost_vnd: 19_640.0,
                cost_basis_vnd: 58_920_000.0,
                market_price_vnd: 16_500.0,
                market_value_vnd: 49_500_000.0,
                unrealized_pnl_vnd: Some(-9_420_000.0),
                unrealized_pnl_pct: Some(-15.99),
                realized_pnl_vnd: None,
                nav_weight_pct: Some(6.19),
            },
            // Profitable PNJ (+20.67%) breaking Uptrend trailing Keylevel -> MUST be `VI_PHAM_CHAN_LAI` (`P1B` sub-rank 1, zero "Cắt cứu hộ"!)
            RealHoldingItemDto {
                symbol: "PNJ".to_owned(),
                canonical_ticker: "HOSE:PNJ".to_owned(),
                instrument_kind: RealInstrumentKind::Equity,
                state: "live".to_owned(),
                quantity: 2_000.0,
                sellable_qty: Some(2_000.0),
                locked_t2_qty: Some(0.0),
                avg_cost_vnd: 15_000.0,
                cost_basis_vnd: 30_000_000.0,
                market_price_vnd: 18_100.0,
                market_value_vnd: 36_200_000.0,
                unrealized_pnl_vnd: Some(6_200_000.0),
                unrealized_pnl_pct: Some(20.67),
                realized_pnl_vnd: None,
                nav_weight_pct: Some(4.53),
            },
            // Normal hold FPT (+4.0%) -> `GIU_THEO_SONG` (`P2`)
            RealHoldingItemDto {
                symbol: "FPT".to_owned(),
                canonical_ticker: "HOSE:FPT".to_owned(),
                instrument_kind: RealInstrumentKind::Equity,
                state: "live".to_owned(),
                quantity: 500.0,
                sellable_qty: Some(500.0),
                locked_t2_qty: Some(0.0),
                avg_cost_vnd: 100_000.0,
                cost_basis_vnd: 50_000_000.0,
                market_price_vnd: 104_000.0,
                market_value_vnd: 52_000_000.0,
                unrealized_pnl_vnd: Some(2_000_000.0),
                unrealized_pnl_pct: Some(4.0),
                realized_pnl_vnd: None,
                nav_weight_pct: Some(6.5),
            },
        ];

        mem.persist_personal_gateway_bundle(&FullPersonalGatewayBundle {
            workspace: ws,
            transactions: Vec::new(),
            dividends: Vec::new(),
            dividends_fetched_ok: true,
            full_resync_performed: true,
            pages_fetched: 1,
            backfilled_symbols: Vec::new(),
        })
        .unwrap();

        let shield = mem
            .evaluate_personal_holding_shield(Some(&mkt), &as_of)
            .unwrap();
        let mbb = shield.holdings.iter().find(|h| h.symbol == "MBB").unwrap();
        assert_eq!(
            mbb.shield_stance, "DOI_SL_HOA_VON",
            "MBB (+16.13%) in Medio Downtrend below SMA50 must NEVER emit false SL cut: {:?}",
            mbb
        );
        assert!(
            (mbb.stop_loss_keylevel_vnd.unwrap() - 15_069.0 * 1.006).abs() < 1.0,
            "MBB stop_loss_keylevel_vnd must anchor at BE +0.6% (~15,159đ), got {:?}",
            mbb.stop_loss_keylevel_vnd
        );
        assert!(!mbb.shield_note_vi.contains("Cắt cứu hộ"));

        let pnj = shield.holdings.iter().find(|h| h.symbol == "PNJ").unwrap();
        assert_eq!(
            pnj.shield_stance, "VI_PHAM_CHAN_LAI",
            "Profitable position breaking Uptrend trailing keylevel must emit VI_PHAM_CHAN_LAI: {:?}",
            pnj
        );
        assert!(!pnj.shield_note_vi.contains("Cắt cứu hộ"));

        // Verify 4-tier surgical sort order: P1A (`VCI`) -> P1B (`VCB`, `PNJ`) -> P2 (`FPT`) -> P3 (`MBB`)!
        let ordered_syms: Vec<&str> = shield.holdings.iter().map(|h| h.symbol.as_str()).collect();
        assert_eq!(
            ordered_syms,
            vec!["VCI", "VCB", "PNJ", "FPT", "MBB"],
            "Holdings must follow surgical priority P1A -> P1B -> P2 -> P3"
        );

        // Regression guard (Bug S1):
        // (a) A minor `-0.46%` dip (`avgCost = 17,580 > cur_px = 17,500`) on a bottom-fished holding still below
        //     overhead `SMA50 (~18,950)` must anchor SL at `mech_sl6_px` (`~16,525đ`) and emit `GIU_THEO_SONG`
        //     (NEVER jumping SL up to overhead `SMA50 * 0.97 ~ 18,380đ` and falsely screaming `VI_PHAM_SL_CAT_1_2`!).
        // (b) A `+16%` winner when `avgCost >= SMA50` (`SMA50 * 0.97 < avgCost`) must still floor SL at `BE + 0.6%`!
        let mbb_minor_dip = build_holding_shield_item(
            &RealHoldingItemDto {
                symbol: "MBB".to_owned(),
                canonical_ticker: "HOSE:MBB".to_owned(),
                instrument_kind: RealInstrumentKind::Equity,
                state: "live".to_owned(),
                quantity: 845.0,
                sellable_qty: Some(845.0),
                locked_t2_qty: Some(0.0),
                avg_cost_vnd: 17_580.0,
                cost_basis_vnd: 14_855_100.0,
                market_price_vnd: 17_500.0,
                market_value_vnd: 14_787_500.0,
                unrealized_pnl_vnd: Some(-67_600.0),
                unrealized_pnl_pct: Some(-0.46),
                realized_pnl_vnd: None,
                nav_weight_pct: Some(1.85),
            },
            800_000_000.0,
            20.0,
            Some(&mkt),
            &as_of,
            &as_of,
            None,
        );
        assert_eq!(
            mbb_minor_dip.shield_stance, "GIU_THEO_SONG",
            "Minor -0.46% dip below entry while avgCost < SMA50 must NOT trigger overhead SMA50*0.97 SL cut: {:?}",
            mbb_minor_dip
        );
        assert!(
            (mbb_minor_dip.stop_loss_keylevel_vnd.unwrap() - 17_580.0 * 0.94).abs() < 1.0,
            "Minor dip below entry while avgCost < SMA50 must anchor SL at -6% mechanical floor, got {:?}",
            mbb_minor_dip.stop_loss_keylevel_vnd
        );

        let acb_sk = SymbolKey::new("HOSE", "ACB").unwrap();
        let acb_bars: Vec<OhlcvBar> = (0..75)
            .map(|i| {
                let ts_ms = (start_day + i) * 86_400_000;
                let px = if i == 74 { 21_500.0 } else { 18_350.0 };
                OhlcvBar::new(ts_ms, px, px + 40.0, px - 40.0, px, 1_000_000.0)
            })
            .collect();
        for adj in [Adjustment::Splits, Adjustment::Unadjusted] {
            mkt.upsert_bars(
                &SeriesKey::new(&acb_sk, Interval::D1, adj),
                &acb_bars,
                "seed",
                Some(true),
            )
            .unwrap();
        }
        let acb_above_sma50_winner = build_holding_shield_item(
            &RealHoldingItemDto {
                symbol: "ACB".to_owned(),
                canonical_ticker: "HOSE:ACB".to_owned(),
                instrument_kind: RealInstrumentKind::Equity,
                state: "live".to_owned(),
                quantity: 1_000.0,
                sellable_qty: Some(1_000.0),
                locked_t2_qty: Some(0.0),
                avg_cost_vnd: 18_500.0,
                cost_basis_vnd: 18_500_000.0,
                market_price_vnd: 21_500.0,
                market_value_vnd: 21_500_000.0,
                unrealized_pnl_vnd: Some(3_000_000.0),
                unrealized_pnl_pct: Some(16.22),
                realized_pnl_vnd: None,
                nav_weight_pct: Some(2.69),
            },
            800_000_000.0,
            20.0,
            Some(&mkt),
            &as_of,
            &as_of,
            None,
        );
        assert_eq!(acb_above_sma50_winner.shield_stance, "DOI_SL_HOA_VON");
        assert!(
            acb_above_sma50_winner.stop_loss_keylevel_vnd.unwrap() >= 18_500.0 * 1.006 - 0.5,
            ">= +12% winner with avgCost >= SMA50 must floor stop_loss_keylevel_vnd at BE + 0.6%, got {:?}",
            acb_above_sma50_winner.stop_loss_keylevel_vnd
        );

        // Verify Pre-Trade Deja-Vu Guard Open Air exemption (`+5.5% < dist_to_sma20 <= +8.5%` when `vp60_is_open_air`)
        // vs `> +8.5%` FOMO trigger, and overhead keylevel filter (`wait_px < entry_px`)!
        let open_air_ok = evaluate_pretrade_deja_vu_guard(
            &PreTradeCandidateInput {
                symbol: "GMD".to_owned(),
                canonical_ticker: "HOSE:GMD".to_owned(),
                side: "BUY".to_owned(),
                intended_entry_price_vnd: 68_000.0,
                dist_to_sma20_pct: Some(7.2),
                vp60_is_open_air: true,
                vp60_next_hvn_vnd: None,
                medio_keylevel_vnd: Some(72_000.0), // overhead level must NOT become wait_px!
                ..PreTradeCandidateInput::default()
            },
            &ForensicAdvisorPolicy::default(),
            None,
        );
        assert!(
            !open_air_ok
                .triggered_warnings
                .iter()
                .any(|w| w.short_code == "M02"),
            "Open Air breakout (+7.2% <= +8.5% SMA20) must be exempt from M02!"
        );
        assert_eq!(open_air_ok.recommended_wait_price_vnd, None);

        let open_air_overextended = evaluate_pretrade_deja_vu_guard(
            &PreTradeCandidateInput {
                symbol: "GMD".to_owned(),
                canonical_ticker: "HOSE:GMD".to_owned(),
                side: "BUY".to_owned(),
                intended_entry_price_vnd: 72_000.0,
                dist_to_sma20_pct: Some(9.1),
                vp60_is_open_air: true,
                vp60_next_hvn_vnd: None,
                ..PreTradeCandidateInput::default()
            },
            &ForensicAdvisorPolicy::default(),
            None,
        );
        assert!(
            open_air_overextended
                .triggered_warnings
                .iter()
                .any(|w| w.short_code == "M02"),
            "Open Air > +8.5% SMA20 must still trigger M02!"
        );
    }

    #[test]
    fn v432_borrowed_yumeko_nav_cash_sync_4tier_shield_t2_lock_stale_candle_and_pit_open_lessons() {
        let tmp = tempfile::tempdir().unwrap();
        let brain_dir = tmp.path().join("agent_brain");
        let mem = SumiAgentMemoryStore::open(&brain_dir, None).unwrap();
        let mkt = SqliteMarketStore::open(tmp.path().join("market.db")).unwrap();

        // Seed VNINDEX up to `2026-12-23`, while SSI lags at `2026-12-18`
        let vni_sk = SymbolKey::new("HOSE", "VNINDEX").unwrap();
        let ssi_sk = SymbolKey::new("HOSE", "SSI").unwrap();
        let start_d = days_from_civil(2026, 10, 15);
        let d_1218 = days_from_civil(2026, 12, 18);
        let d_1223 = days_from_civil(2026, 12, 23);

        let vni_bars: Vec<OhlcvBar> = (start_d..=d_1223)
            .map(|d| {
                OhlcvBar::new(
                    d * 86_400_000,
                    1_250.0,
                    1_258.0,
                    1_246.0,
                    1_255.0,
                    500_000_000.0,
                )
            })
            .collect();
        let ssi_bars: Vec<OhlcvBar> = (start_d..=d_1218)
            .map(|d| {
                OhlcvBar::new(
                    d * 86_400_000,
                    26_000.0,
                    26_400.0,
                    25_800.0,
                    26_100.0,
                    2_000_000.0,
                )
            })
            .collect();
        for adj in [Adjustment::Splits, Adjustment::Unadjusted] {
            mkt.upsert_bars(
                &SeriesKey::new(&vni_sk, Interval::D1, adj),
                &vni_bars,
                "seed",
                Some(true),
            )
            .unwrap();
            mkt.upsert_bars(
                &SeriesKey::new(&ssi_sk, Interval::D1, adj),
                &ssi_bars,
                "seed",
                Some(true),
            )
            .unwrap();
        }

        // Seed older Sumi workspace (`2026-12-15`, stale NAV = `795.91M`, stale cash = `82.72M`)
        let mut stale_ws = sample_workspace("rev_v432_stale");
        stale_ws.as_of = "2026-12-15".to_owned();
        stale_ws.nav_vnd = 795_910_000.0;
        stale_ws.cash_vnd = 82_720_000.0;
        mem.persist_personal_gateway_bundle(&FullPersonalGatewayBundle {
            workspace: stale_ws,
            transactions: Vec::new(),
            dividends: Vec::new(),
            dividends_fetched_ok: true,
            full_resync_performed: true,
            pages_fetched: 1,
            backfilled_symbols: Vec::new(),
        })
        .unwrap();

        // Seed fresher sibling `yumeko-app.sqlite` (`2026-12-23`, NAV = `787.39M`, cash = `74.20M`)
        // including:
        // - `VCB`: 159.21M = `20.22% NAV` (> 20% cap -> `ACTION_OVERWEIGHT_TRIM`)
        // - `SSI`: lagging candle `2026-12-18 < 2026-12-23` + `sellable_qty = 0` (`locked_t2_qty = 4000`) underwater -10% -> `ACTION_HOLD_OR_T2_LOCKED` (NO equity cut!)
        // - `MBB`: +18% profit -> `ACTION_PROFIT_LOCK`
        let sib_yumeko = tmp.path().join("yumeko-app.sqlite");
        {
            let yc = rusqlite::Connection::open(&sib_yumeko).unwrap();
            yc.execute_batch(
                "CREATE TABLE personal_portfolio_snapshots (
                    owner_id TEXT NOT NULL,
                    requested_as_of TEXT NOT NULL,
                    effective_as_of TEXT NOT NULL,
                    endpoints_json TEXT NOT NULL,
                    portfolio_json TEXT NOT NULL,
                    snapshot_sha256 TEXT NOT NULL,
                    stored_at TEXT NOT NULL
                );",
            )
            .unwrap();
            let pval = serde_json::json!({
                "summary": {
                    "portfolio_snapshot": {
                        "nav": "787390000.00",
                        "cash_balance": "74200000.00"
                    }
                },
                "audited_holdings": [
                    {
                        "symbol": "VCB",
                        "quantity": "2000",
                        "sellable_qty": "2000",
                        "locked_t2_qty": "0",
                        "avg_cost": "66600.00",
                        "current_price": "79605.00",
                        "current_value": "159210000.00"
                    },
                    {
                        "symbol": "SSI",
                        "quantity": "4000",
                        "sellable_qty": "0",
                        "locked_t2_qty": "4000",
                        "avg_cost": "29000.00",
                        "current_price": "26100.00",
                        "current_value": "104400000.00"
                    },
                    {
                        "symbol": "MBB",
                        "quantity": "5000",
                        "sellable_qty": "5000",
                        "locked_t2_qty": "0",
                        "avg_cost": "20000.00",
                        "current_price": "23600.00",
                        "current_value": "118000000.00"
                    }
                ]
            });
            yc.execute(
                "INSERT INTO personal_portfolio_snapshots VALUES ('o1', '2026-12-23', '2026-12-23', '{}', ?1, 'sha', '2026-12-23T09:05:00Z')",
                rusqlite::params![serde_json::to_string(&pval).unwrap()],
            )
            .unwrap();
        }

        let shield = mem
            .evaluate_personal_holding_shield(Some(&mkt), "2026-12-23")
            .unwrap();
        assert!(shield.borrowed_from_yumeko_vault);
        assert!(
            (shield.nav_vnd - 787_390_000.0).abs() < 1.0,
            "borrowed_from_yumeko MUST sync exact NAV (787.39M), got {}",
            shield.nav_vnd
        );
        assert!(
            (shield.cash_vnd - 74_200_000.0).abs() < 1.0,
            "borrowed_from_yumeko MUST sync exact Cash (74.20M), got {}",
            shield.cash_vnd
        );

        let vcb = shield.holdings.iter().find(|h| h.symbol == "VCB").unwrap();
        assert!(
            (vcb.nav_weight_pct - 20.22).abs() < 0.02,
            "VCB weight must reflect 20.22% of 787.39M, got {}",
            vcb.nav_weight_pct
        );
        assert!(vcb.exceeds_max_weight_cap);
        assert_eq!(vcb.action_tier, "ACTION_OVERWEIGHT_TRIM");

        let ssi = shield.holdings.iter().find(|h| h.symbol == "SSI").unwrap();
        assert_eq!(ssi.action_tier, "ACTION_HOLD_OR_T2_LOCKED");
        assert_ne!(
            ssi.shield_stance, "VI_PHAM_SL_CAT_1_2",
            "T+2.5 locked holding (sellable_qty == 0) must NEVER emit impossible equity SL cut!"
        );
        assert!(ssi.shield_note_vi.contains("VN30F1M"));
        assert_eq!(ssi.latest_candle_date.as_deref(), Some("2026-12-18"));
        assert!(
            ssi.candle_lags_vnindex,
            "SSI at 2026-12-18 must flag candle_lags_vnindex against VNINDEX 2026-12-23"
        );
        assert_eq!(
            shield.urgent_alert_count, 0,
            "No sellable Tier-1 breach exists, so urgent_alert_count must remain 0"
        );

        let mbb = shield.holdings.iter().find(|h| h.symbol == "MBB").unwrap();
        assert_eq!(mbb.action_tier, "ACTION_PROFIT_LOCK");

        // Verify `distill_forensic_v4_lessons` for an `open` campaign:
        // - never says `"đóng ngày"`, says `"đang nắm giữ tính đến 2026-12-23"`
        // - stamps `resolved_date == "2026-12-23"` so historical PIT query `2024-06-01` sees 0 backward leak!
        let mut fake_rep = mem
            .compute_personal_forensics(None, None, "2026-12-23", false)
            .unwrap();
        fake_rep.campaigns = vec![sumi_core::forensics::RealTradeCampaign {
            campaign_id: "open_fpt_2022".to_owned(),
            symbol: "FPT".to_owned(),
            canonical_ticker: "HOSE:FPT".to_owned(),
            status: "open".to_owned(),
            entry_date: "2022-07-19".to_owned(),
            exit_date: None,
            realized_partial_pnl_vnd: 193_500_000.0,
            cash_dividends_vnd: 4_800_000.0,
            open_unrealized_pnl_vnd: -26_400_000.0,
            realized_net_pnl_vnd: 171_900_000.0,
            mistake_codes: vec![PersonalMistakeCode::M04BagholdingNoSl],
            ..sumi_core::forensics::RealTradeCampaign::default()
        }];
        mem.distill_forensic_v4_lessons(&fake_rep, "2026-12-23");
        let past_recall = mem
            .recall_pit_memory(Some("HOSE:FPT"), "2024-06-01", 10)
            .unwrap();
        assert!(
            past_recall
                .lessons
                .iter()
                .all(|l| l.lesson_id != "forensic_v4_sym_fpt_loss_mirror"),
            "Open campaign MTM lesson from 2026-12-23 MUST NOT leak backward into 2024-06-01 PIT recall!"
        );
        let live_recall = mem
            .recall_pit_memory(Some("HOSE:FPT"), "2026-12-23", 10)
            .unwrap();
        let fpt_les = live_recall
            .lessons
            .iter()
            .find(|l| l.lesson_id == "forensic_v4_sym_fpt_loss_mirror")
            .expect("Open FPT lesson must pass FinancialSkillsGuard and recall at as_of");
        assert_eq!(fpt_les.resolved_date, "2026-12-23");
        assert!(
            fpt_les
                .lesson_markdown
                .contains("đang nắm giữ tính đến 2026-12-23")
        );
        assert!(!fpt_les.lesson_markdown.contains("đóng ngày"));

        // Verify `evaluate_pretrade_guard_for_symbol_with_overrides` on `HNX:VN30F1!` at `1,345.0`
        // and invalid polarity user SL (`sl >= entry`) + `entry >= hvn` open-air symmetry:
        let fut_guard = mem
            .evaluate_pretrade_guard_for_symbol_with_overrides(
                Some(&mkt),
                None,
                "HNX:VN30F1!",
                "BUY",
                Some(1_345.0),
                Some(1_360.0), // invalid polarity SL >= entry on BUY must be ignored cleanly
                Some(1_375.0),
                Some(2.0),
                "2/3",
                false,
                "2026-12-23",
                false,
                &PreTradeGuardOverridesDto::default(),
            )
            .unwrap();
        assert!(
            !fut_guard
                .triggered_warnings
                .iter()
                .any(|w| w.short_code == "M08"),
            "VN30F1! in personal_store pretrade guard must never fire M08!"
        );

        // Verify `open_fast_if_initialized` + warm `Pre-Trade Deja-Vu Guard` executes in `< 10ms`
        // while accurately reacting to keystroke changes (`entry`, `sl`, `tp`, `qty`):
        let fpt_sk = SymbolKey::new("HOSE", "FPT").unwrap();
        let fpt_bars: Vec<OhlcvBar> = (start_d..=d_1223)
            .enumerate()
            .map(|(idx, d)| {
                let px = 115_000.0 + (idx as f64) * 350.0;
                let vol = 1_400_000.0 + ((idx * 137) % 19) as f64 * 185_000.0;
                OhlcvBar::new(d * 86_400_000, px - 200.0, px + 400.0, px - 300.0, px, vol)
            })
            .collect();
        for adj in [Adjustment::Splits, Adjustment::Unadjusted] {
            mkt.upsert_bars(
                &SeriesKey::new(&fpt_sk, Interval::D1, adj),
                &fpt_bars,
                "seed",
                Some(true),
            )
            .unwrap();
        }
        // Cold warm-up call #1
        let _cold = mem
            .evaluate_pretrade_guard_for_symbol_with_overrides(
                Some(&mkt),
                None,
                "HOSE:FPT",
                "BUY",
                Some(134_000.0),
                Some(127_000.0),
                Some(148_000.0),
                Some(500.0),
                "2/3",
                false,
                "2026-12-23",
                true,
                &PreTradeGuardOverridesDto::default(),
            )
            .unwrap();

        // Warm per-keystroke call #2 via `open_fast_if_initialized` MUST finish `< 10ms`
        let hot_t0 = std::time::Instant::now();
        let fast_mem = SumiAgentMemoryStore::open_fast_if_initialized(&brain_dir).unwrap();
        let warm = fast_mem
            .evaluate_pretrade_guard_for_symbol_with_overrides(
                Some(&mkt),
                None,
                "HOSE:FPT",
                "BUY",
                Some(135_000.0),
                Some(128_500.0),
                Some(150_000.0),
                Some(600.0),
                "2/3",
                false,
                "2026-12-23",
                true,
                &PreTradeGuardOverridesDto::default(),
            )
            .unwrap();
        let hot_elapsed = hot_t0.elapsed();
        assert!(
            hot_elapsed.as_millis() < 10,
            "Warm Pre-Trade Deja-Vu Guard hot path must run < 10ms, took {:?}",
            hot_elapsed
        );
        assert_eq!(warm.symbol, "FPT");
        assert!(
            !warm
                .triggered_warnings
                .iter()
                .any(|w| w.short_code == "M08"),
            "FPT at 138k should not trigger M08 penny warning before same-day EOD update"
        );

        // Same-day `15:05 EOD` in-place `1D` bar close update (same `timestamp_ms`, same `bar_count`!)
        // MUST immediately invalidate `pretrade_symbol_tech_cache`:
        let wm_before_same_day_eod =
            compute_pretrade_symbol_tech_watermark(&mkt, &fpt_sk, "2026-12-23");
        let mut crashed_eod_bar = *fpt_bars.last().unwrap();
        crashed_eod_bar.close = 8_200.0;
        crashed_eod_bar.low = 8_100.0;
        for adj in [Adjustment::Splits, Adjustment::Unadjusted] {
            mkt.upsert_bars(
                &SeriesKey::new(&fpt_sk, Interval::D1, adj),
                &[crashed_eod_bar],
                "eod_1505",
                Some(false),
            )
            .unwrap();
        }
        let wm_after_same_day_eod =
            compute_pretrade_symbol_tech_watermark(&mkt, &fpt_sk, "2026-12-23");
        assert_ne!(
            wm_after_same_day_eod, wm_before_same_day_eod,
            "In-place same-day 15:05 EOD close update MUST invalidate pretrade_symbol_tech_cache watermark!"
        );
        let after_same_day_eod = fast_mem
            .evaluate_pretrade_guard_for_symbol_with_overrides(
                Some(&mkt),
                None,
                "HOSE:FPT",
                "BUY",
                None,
                None,
                None,
                Some(600.0),
                "2/3",
                false,
                "2026-12-23",
                true,
                &PreTradeGuardOverridesDto::default(),
            )
            .unwrap();
        assert!(
            after_same_day_eod
                .triggered_warnings
                .iter()
                .any(|w| w.short_code == "M08"),
            "Same-day EOD unadjusted close drop < 10,000đ MUST bust stale tech cache and fire M08!"
        );

        // Upserting `symbol_pit_quarterly_fundamentals` (`sync-pit-bctc`, `0` change to `1D` bars)
        // MUST also immediately invalidate `compute_pretrade_symbol_tech_watermark`:
        mkt.upsert_pit_quarterly_fundamentals(&[sumi_data::PitQuarterlyFundamentalRecord {
            exchange: "HOSE".to_owned(),
            symbol: "FPT".to_owned(),
            fiscal_year: 2026,
            fiscal_quarter: 3,
            fye_month: Some(12),
            period_end_ms: days_from_civil(2026, 9, 30) * 86_400_000,
            published_at_ms: Some(days_from_civil(2026, 10, 22) * 86_400_000),
            public_visible_ts_ms: days_from_civil(2026, 10, 22) * 86_400_000,
            eps_ttm: Some(5_200.0),
            eps_yoy_pct: Some(21.5),
            roe_pct: Some(27.8),
            net_profit_yoy_pct: Some(22.0),
            dilution_pct: Some(0.5),
            source: "test_bctc".to_owned(),
            updated_at_ms: 1_766_500_000_000,
        }])
        .unwrap();
        let wm_after_bctc = compute_pretrade_symbol_tech_watermark(&mkt, &fpt_sk, "2026-12-23");
        assert_ne!(
            wm_after_bctc, wm_after_same_day_eod,
            "sync-pit-bctc upsert MUST invalidate pretrade_symbol_tech_cache watermark!"
        );
    }

    #[test]
    fn v433_cold_process_holding_shield_disk_cache_hits_and_invalidates_on_eod() {
        let tmp = tempfile::tempdir().unwrap();
        let brain_dir = tmp.path().join("agent_brain");
        let mem = SumiAgentMemoryStore::open(&brain_dir, None).unwrap();
        let mkt = SqliteMarketStore::open_in_memory().unwrap();

        let fpt_sk = SymbolKey::new("HOSE", "FPT").unwrap();
        let d_1222 = days_from_civil(2026, 12, 22);
        let d_1223 = days_from_civil(2026, 12, 23);
        let seed_bars = vec![
            OhlcvBar::new(
                d_1222 * 86_400_000,
                129_000.0,
                131_000.0,
                128_500.0,
                130_000.0,
                1_500_000.0,
            ),
            OhlcvBar::new(
                d_1223 * 86_400_000,
                130_000.0,
                133_000.0,
                129_500.0,
                132_000.0,
                1_700_000.0,
            ),
        ];
        for adj in [Adjustment::Splits, Adjustment::Unadjusted] {
            mkt.upsert_bars(
                &SeriesKey::new(&fpt_sk, Interval::D1, adj),
                &seed_bars,
                "seed",
                Some(true),
            )
            .unwrap();
        }

        let mut ws = sample_workspace("rev_v433_1");
        ws.as_of = "2026-12-22".to_owned();
        ws.nav_vnd = 230_000_000.0;
        ws.cash_vnd = 100_000_000.0;
        ws.market_value_vnd = 130_000_000.0;
        ws.holdings = vec![RealHoldingItemDto {
            symbol: "FPT".to_owned(),
            canonical_ticker: "HOSE:FPT".to_owned(),
            instrument_kind: sumi_data::classify_vn_personal_instrument("FPT"),
            state: "open".to_owned(),
            quantity: 1_000.0,
            sellable_qty: Some(1_000.0),
            locked_t2_qty: Some(0.0),
            avg_cost_vnd: 120_000.0,
            cost_basis_vnd: 120_000_000.0,
            market_price_vnd: 130_000.0,
            market_value_vnd: 130_000_000.0,
            unrealized_pnl_vnd: Some(10_000_000.0),
            unrealized_pnl_pct: Some(8.333_333),
            realized_pnl_vnd: None,
            nav_weight_pct: Some(56.52),
        }];
        mem.persist_personal_gateway_bundle(&FullPersonalGatewayBundle {
            workspace: ws,
            transactions: Vec::new(),
            dividends: Vec::new(),
            dividends_fetched_ok: true,
            full_resync_performed: true,
            pages_fetched: 1,
            backfilled_symbols: Vec::new(),
        })
        .unwrap();

        let first = mem
            .evaluate_personal_holding_shield(Some(&mkt), "2026-12-23")
            .unwrap();
        assert!((first.holdings[0].market_price_vnd - 132_000.0).abs() < 1e-6);
        assert!(brain_dir.join(HOLDING_SHIELD_CACHE_FILE).is_file());

        // Simulate a cold OS process restart by evicting both RAM caches:
        SumiAgentMemoryStore::evict_process_ram_caches_for_dir(&brain_dir);
        holding_shield_ram_cache().lock().unwrap().clear();

        let t0 = std::time::Instant::now();
        let cold_mem = SumiAgentMemoryStore::open_fast_if_initialized(&brain_dir).unwrap();
        let cached = cold_mem
            .evaluate_personal_holding_shield(Some(&mkt), "2026-12-23")
            .unwrap();
        let elapsed = t0.elapsed();
        assert!(
            elapsed.as_millis() < 25,
            "Cold-process open_fast + holding_shield disk cache hit must finish < 25ms, took {:?}",
            elapsed
        );
        assert_eq!(
            cached.holdings[0].market_price_vnd,
            first.holdings[0].market_price_vnd
        );

        // New 1D bar (or same-day EOD close update) MUST automatically invalidate the cache:
        std::thread::sleep(std::time::Duration::from_millis(2));
        let eod_bar = OhlcvBar::new(
            d_1223 * 86_400_000,
            130_000.0,
            141_000.0,
            129_500.0,
            140_000.0,
            2_100_000.0,
        );
        for adj in [Adjustment::Splits, Adjustment::Unadjusted] {
            mkt.upsert_bars(
                &SeriesKey::new(&fpt_sk, Interval::D1, adj),
                &[eod_bar],
                "eod_1505",
                Some(false),
            )
            .unwrap();
        }
        let refreshed = cold_mem
            .evaluate_personal_holding_shield(Some(&mkt), "2026-12-23")
            .unwrap();
        assert!(
            (refreshed.holdings[0].market_price_vnd - 140_000.0).abs() < 1e-6,
            "Same-day EOD bar update must bust holding_shield cache and reprice FPT to 140,000đ, got {}",
            refreshed.holdings[0].market_price_vnd
        );
    }

    #[test]
    fn v45_holding_shield_intraday_delta_prevents_fake_ex_dividend_crash_and_self_heals_cache() {
        let dir = tempfile::tempdir().unwrap();
        let brain_dir = dir.path().join("agent_brain");
        let mkt_path = dir.path().join("market_v45_gdkhq.db");
        let mem = SumiAgentMemoryStore::open(&brain_dir, None).unwrap();
        let mkt = SqliteMarketStore::open(&mkt_path).unwrap();

        let fpt_sk = SymbolKey::new("HOSE", "FPT").unwrap();
        let mbb_sk = SymbolKey::new("HOSE", "MBB").unwrap();
        let d_base = sumi_core::data::days_from_civil(2026, 11, 20);
        // 21 warmup sessions (indices 0..=20) + index 21 (2026-12-21, GDKHQ 20% stock dividend on MBB)
        let mut fpt_bars = Vec::new();
        let mut mbb_splits = Vec::new();
        let mut mbb_unadj = Vec::new();
        for i in 0..=20_i64 {
            let ts = (d_base + i) * 86_400_000;
            // FPT steady 100,000 VND, volume 1,000,000
            fpt_bars.push(OhlcvBar::new(
                ts,
                99_500.0,
                100_500.0,
                99_000.0,
                100_000.0,
                1_000_000.0,
            ));
            // MBB pre-split raw = 30,000 VND; split-adjusted (1.2x on day 21) = 25,000
            mbb_unadj.push(OhlcvBar::new(
                ts,
                29_800.0,
                30_200.0,
                29_500.0,
                30_000.0,
                2_000_000.0,
            ));
            mbb_splits.push(OhlcvBar::new(
                ts,
                24_833.333_333,
                25_166.666_667,
                24_583.333_333,
                25_000.0,
                2_400_000.0,
            ));
        }
        // Day 21 (`2026-12-11` civil):
        // - FPT rises +3.0% (100,000 -> 103,000 VND) on 2.5x volume (2,500,000 vs 1,000,000)
        // - MBB has 20% stock dividend GDKHQ: reference drops 30,000 -> 25,000 VND, closes at 25,500 VND (+2.00%, 1.5x RVol)
        let d_gdkhq = d_base + 21;
        let ts_gdkhq = d_gdkhq * 86_400_000;
        let (yr, mo, dy) = sumi_core::data::civil_from_days(d_gdkhq);
        let as_of_gdkhq = format!("{yr:04}-{mo:02}-{dy:02}");
        fpt_bars.push(OhlcvBar::new(
            ts_gdkhq,
            100_500.0,
            103_500.0,
            100_000.0,
            103_000.0,
            2_500_000.0,
        ));
        mbb_unadj.push(OhlcvBar::new(
            ts_gdkhq,
            25_100.0,
            25_600.0,
            25_000.0,
            25_500.0,
            3_600_000.0,
        ));
        mbb_splits.push(OhlcvBar::new(
            ts_gdkhq,
            25_100.0,
            25_600.0,
            25_000.0,
            25_500.0,
            3_600_000.0,
        ));

        for adj in [Adjustment::Splits, Adjustment::Unadjusted] {
            mkt.upsert_bars(
                &SeriesKey::new(&fpt_sk, Interval::D1, adj),
                &fpt_bars,
                "cafef",
                Some(false),
            )
            .unwrap();
        }
        mkt.upsert_bars(
            &SeriesKey::new(&mbb_sk, Interval::D1, Adjustment::Splits),
            &mbb_splits,
            "tradingview",
            Some(false),
        )
        .unwrap();
        mkt.upsert_bars(
            &SeriesKey::new(&mbb_sk, Interval::D1, Adjustment::Unadjusted),
            &mbb_unadj,
            "tradingview",
            Some(false),
        )
        .unwrap();

        let mut ws = sample_workspace("rev_v45_gdkhq");
        ws.as_of = as_of_gdkhq.clone();
        ws.cash_vnd = 47_500_000.0;
        // FPT: 1,000 shares @ 103,000 = 103,000,000; MBB: 2,000 post-split shares @ 25,500 = 51,000,000
        // Total market value = 154,000,000; NAV = 201,500,000 (yesterday NAV = 197,500,000, day PnL = +4,000,000)
        ws.market_value_vnd = 154_000_000.0;
        ws.nav_vnd = 201_500_000.0;
        ws.holdings = vec![
            RealHoldingItemDto {
                symbol: "FPT".to_owned(),
                canonical_ticker: "HOSE:FPT".to_owned(),
                instrument_kind: RealInstrumentKind::Equity,
                state: "open".to_owned(),
                quantity: 1_000.0,
                sellable_qty: Some(1_000.0),
                locked_t2_qty: Some(0.0),
                avg_cost_vnd: 95_000.0,
                cost_basis_vnd: 95_000_000.0,
                market_price_vnd: 103_000.0,
                market_value_vnd: 103_000_000.0,
                unrealized_pnl_vnd: Some(8_000_000.0),
                unrealized_pnl_pct: Some(8.421),
                realized_pnl_vnd: None,
                nav_weight_pct: None,
            },
            RealHoldingItemDto {
                symbol: "MBB".to_owned(),
                canonical_ticker: "HOSE:MBB".to_owned(),
                instrument_kind: RealInstrumentKind::Equity,
                state: "open".to_owned(),
                quantity: 2_000.0,
                sellable_qty: Some(2_000.0),
                locked_t2_qty: Some(0.0),
                avg_cost_vnd: 24_000.0,
                cost_basis_vnd: 48_000_000.0,
                market_price_vnd: 25_500.0,
                market_value_vnd: 51_000_000.0,
                unrealized_pnl_vnd: Some(3_000_000.0),
                unrealized_pnl_pct: Some(6.25),
                realized_pnl_vnd: None,
                nav_weight_pct: None,
            },
        ];
        mem.persist_personal_gateway_bundle(&FullPersonalGatewayBundle {
            workspace: ws,
            transactions: Vec::new(),
            dividends: Vec::new(),
            dividends_fetched_ok: true,
            full_resync_performed: true,
            pages_fetched: 1,
            backfilled_symbols: Vec::new(),
        })
        .unwrap();

        let shield = mem
            .evaluate_personal_holding_shield(Some(&mkt), &as_of_gdkhq)
            .unwrap();
        let fpt = shield
            .holdings
            .iter()
            .find(|h| h.symbol == "FPT")
            .expect("FPT holding");
        let mbb = shield
            .holdings
            .iter()
            .find(|h| h.symbol == "MBB")
            .expect("MBB holding");

        assert!((fpt.prev_close_vnd.unwrap() - 100_000.0).abs() < 1e-4);
        assert!((fpt.day_change_pct.unwrap() - 3.0).abs() < 1e-4);
        assert!((fpt.day_pnl_vnd.unwrap() - 3_000_000.0).abs() < 1e-2);
        assert!((fpt.day_rvol20.unwrap() - 2.5).abs() < 1e-4);

        // Ex-dividend / ex-split guard: MBB MUST report +2.0% vs 25,000 VND GDKHQ reference (NEVER -15.0% vs 30,000 VND!)
        assert!((mbb.prev_close_vnd.unwrap() - 25_000.0).abs() < 1e-4);
        assert!((mbb.day_change_pct.unwrap() - 2.0).abs() < 1e-4);
        assert!((mbb.day_pnl_vnd.unwrap() - 1_000_000.0).abs() < 1e-2);
        assert!((mbb.day_rvol20.unwrap() - 1.5).abs() < 1e-4);

        // Portfolio aggregate day PnL = +3.0M + +1.0M = +4.0M VND (+2.0253% vs 197.5M start-of-day NAV)
        assert!((shield.day_pnl_total_vnd - 4_000_000.0).abs() < 1e-2);
        let expected_nav_pct = (4_000_000.0 / 197_500_000.0) * 100.0;
        assert!((shield.day_pnl_pct_nav - expected_nav_pct).abs() < 1e-4);

        // Simulate a legacy disk cache entry missing `day_change_pct` under the current cache key -> MUST self-heal!
        let cache_key = mem
            .build_holding_shield_cache_key(Some(&mkt), &as_of_gdkhq)
            .unwrap();
        let mut degraded = shield.clone();
        degraded.holdings[0].day_change_pct = None;
        degraded.holdings[0].prev_close_vnd = None;
        let legacy_disk = HoldingShieldDiskCacheV1 {
            entries: vec![(cache_key, degraded)],
        };
        std::fs::write(
            brain_dir.join(HOLDING_SHIELD_CACHE_FILE),
            serde_json::to_string(&legacy_disk).unwrap(),
        )
        .unwrap();
        holding_shield_ram_cache().lock().unwrap().clear();

        let healed = mem
            .evaluate_personal_holding_shield(Some(&mkt), &as_of_gdkhq)
            .unwrap();
        assert!(healed.holdings.iter().all(|h| h.day_change_pct.is_some()));
    }

    #[test]
    fn v45_holding_shield_unadjusted_1bar_lag_on_cash_dividend_and_intraday_split_never_mixes_scales()
     {
        let dir = tempfile::tempdir().unwrap();
        let brain_dir = dir.path().join("agent_brain");
        let mkt_path = dir.path().join("market_v45_u_lag_gdkhq.db");
        let mem = SumiAgentMemoryStore::open(&brain_dir, None).unwrap();
        let mkt = SqliteMarketStore::open(&mkt_path).unwrap();

        // 1) ACB: 5% cash dividend (`<= 8%`: 30,000 -> GDKHQ ref 28,500 -> close 28,800 = +1.0526%),
        //    where `Splits` updated to Day T while `Unadjusted` lags at Day T-1 (30,000).
        // 2) MBB: 20% stock split (30,000 -> GDKHQ ref 25,000 -> morning `Splits` bar 25,500 ->
        //    afternoon live portfolio price 26,500 = +6.00%, `>= 2%` intraday drift from `last_s`),
        //    where `Unadjusted` ALSO lags at Day T-1 (30,000).
        let acb_sk = SymbolKey::new("HOSE", "ACB").unwrap();
        let mbb_sk = SymbolKey::new("HOSE", "MBB").unwrap();
        let d_base = sumi_core::data::days_from_civil(2026, 10, 1);
        let mut acb_splits = Vec::new();
        let mut acb_unadj = Vec::new();
        let mut mbb_splits = Vec::new();
        let mut mbb_unadj = Vec::new();

        for i in 0..=55_i64 {
            let ts = (d_base + i) * 86_400_000;
            acb_unadj.push(OhlcvBar::new(
                ts,
                29_800.0,
                30_200.0,
                29_600.0,
                30_000.0,
                1_500_000.0,
            ));
            acb_splits.push(OhlcvBar::new(
                ts,
                28_310.0,
                28_690.0,
                28_120.0,
                28_500.0,
                1_500_000.0,
            ));
            mbb_unadj.push(OhlcvBar::new(
                ts,
                29_700.0,
                30_300.0,
                29_500.0,
                30_000.0,
                2_000_000.0,
            ));
            mbb_splits.push(OhlcvBar::new(
                ts,
                24_750.0,
                25_250.0,
                24_583.333_333,
                25_000.0,
                2_400_000.0,
            ));
        }

        let d_t = d_base + 56;
        let ts_t = d_t * 86_400_000;
        let (yr, mo, dy) = sumi_core::data::civil_from_days(d_t);
        let as_of_t = format!("{yr:04}-{mo:02}-{dy:02}");
        // Only `Splits` receives Day T; `Unadjusted` intentionally lags at T-1!
        acb_splits.push(OhlcvBar::new(
            ts_t,
            28_550.0,
            28_900.0,
            28_450.0,
            28_800.0,
            1_800_000.0,
        ));
        mbb_splits.push(OhlcvBar::new(
            ts_t,
            25_100.0,
            25_700.0,
            25_000.0,
            25_500.0,
            3_000_000.0,
        ));

        mkt.upsert_bars(
            &SeriesKey::new(&acb_sk, Interval::D1, Adjustment::Splits),
            &acb_splits,
            "tradingview",
            Some(false),
        )
        .unwrap();
        mkt.upsert_bars(
            &SeriesKey::new(&acb_sk, Interval::D1, Adjustment::Unadjusted),
            &acb_unadj,
            "tradingview",
            Some(false),
        )
        .unwrap();
        mkt.upsert_bars(
            &SeriesKey::new(&mbb_sk, Interval::D1, Adjustment::Splits),
            &mbb_splits,
            "tradingview",
            Some(false),
        )
        .unwrap();
        mkt.upsert_bars(
            &SeriesKey::new(&mbb_sk, Interval::D1, Adjustment::Unadjusted),
            &mbb_unadj,
            "tradingview",
            Some(false),
        )
        .unwrap();

        let mut ws = sample_workspace("rev_v45_u_lag");
        ws.as_of = as_of_t.clone();
        ws.cash_vnd = 50_000_000.0;
        ws.market_value_vnd = 28_800_000.0 + 53_000_000.0;
        ws.nav_vnd = 50_000_000.0 + ws.market_value_vnd;
        ws.holdings = vec![
            RealHoldingItemDto {
                symbol: "ACB".to_owned(),
                canonical_ticker: "HOSE:ACB".to_owned(),
                instrument_kind: RealInstrumentKind::Equity,
                state: "open".to_owned(),
                quantity: 1_000.0,
                sellable_qty: Some(1_000.0),
                locked_t2_qty: Some(0.0),
                avg_cost_vnd: 27_000.0,
                cost_basis_vnd: 27_000_000.0,
                market_price_vnd: 28_800.0,
                market_value_vnd: 28_800_000.0,
                unrealized_pnl_vnd: Some(1_800_000.0),
                unrealized_pnl_pct: Some(6.6667),
                realized_pnl_vnd: None,
                nav_weight_pct: None,
            },
            RealHoldingItemDto {
                symbol: "MBB".to_owned(),
                canonical_ticker: "HOSE:MBB".to_owned(),
                instrument_kind: RealInstrumentKind::Equity,
                state: "open".to_owned(),
                quantity: 2_000.0,
                sellable_qty: Some(2_000.0),
                locked_t2_qty: Some(0.0),
                avg_cost_vnd: 24_500.0,
                cost_basis_vnd: 49_000_000.0,
                market_price_vnd: 26_500.0, // afternoon live price (+3.92% above morning `last_s = 25,500`)
                market_value_vnd: 53_000_000.0,
                unrealized_pnl_vnd: Some(4_000_000.0),
                unrealized_pnl_pct: Some(8.1633),
                realized_pnl_vnd: None,
                nav_weight_pct: None,
            },
        ];
        mem.persist_personal_gateway_bundle(&FullPersonalGatewayBundle {
            workspace: ws,
            transactions: Vec::new(),
            dividends: Vec::new(),
            dividends_fetched_ok: true,
            full_resync_performed: true,
            pages_fetched: 1,
            backfilled_symbols: Vec::new(),
        })
        .unwrap();

        let shield = mem
            .evaluate_personal_holding_shield(Some(&mkt), &as_of_t)
            .unwrap();
        let acb = shield
            .holdings
            .iter()
            .find(|h| h.symbol == "ACB")
            .expect("ACB holding");
        let mbb = shield
            .holdings
            .iter()
            .find(|h| h.symbol == "MBB")
            .expect("MBB holding");

        // ACB 5% cash dividend: ref = 28,500 -> 28,800 (+1.0526%, +300,000 VND), NEVER -4.00% vs 30,000!
        assert_eq!(acb.split_factor_k, Some(1.0));
        assert!((acb.prev_close_vnd.unwrap() - 28_500.0).abs() < 1e-4);
        let expected_acb_pct = ((28_800.0 - 28_500.0) / 28_500.0) * 100.0;
        assert!((acb.day_change_pct.unwrap() - expected_acb_pct).abs() < 1e-4);
        assert!((acb.day_pnl_vnd.unwrap() - 300_000.0).abs() < 1e-2);
        assert_ne!(acb.action_tier, "ACTION_BREACH_SL");

        // MBB 20% stock split + afternoon live price 26,500: ref = 25,000 -> 26,500 (+6.00%, +3,000,000 VND),
        // `split_factor_k = 1.0`, and `sma50_vnd` / `stop_loss_keylevel_vnd` stay in post-split `~25k` scale!
        assert_eq!(mbb.split_factor_k, Some(1.0));
        assert!((mbb.prev_close_vnd.unwrap() - 25_000.0).abs() < 1e-4);
        assert!((mbb.day_change_pct.unwrap() - 6.0).abs() < 1e-4);
        assert!((mbb.day_pnl_vnd.unwrap() - 3_000_000.0).abs() < 1e-2);
        assert!(mbb.sma50_vnd.unwrap() < 26_000.0);
        assert_ne!(mbb.action_tier, "ACTION_BREACH_SL");
    }

    #[test]
    fn v46_pretrade_guard_preserves_20pct_symbol_cap_when_12_5pct_slot_passed_and_clamps_intraday_vni()
     {
        let tmp = tempfile::tempdir().unwrap();
        let mem = SumiAgentMemoryStore::open(tmp.path(), None).unwrap();
        let mkt = SqliteMarketStore::open(tmp.path().join("mkt_v46.db")).unwrap();

        // 1. Passing single-order slot `max_position_pct: Some(12.5)` MUST preserve `max_symbol_allocation_pct == 20.0`!
        let mut ws = sample_workspace("rev_v46_cap");
        ws.as_of = "2026-12-25".to_owned();
        ws.nav_vnd = 800_000_000.0;
        ws.cash_vnd = 200_000_000.0;
        ws.advisor_profile.max_symbol_allocation_pct = 20.0;
        ws.holdings = vec![RealHoldingItemDto {
            symbol: "FPT".to_owned(),
            canonical_ticker: "HOSE:FPT".to_owned(),
            instrument_kind: RealInstrumentKind::Equity,
            state: "open".to_owned(),
            quantity: 1_000.0,
            sellable_qty: Some(1_000.0),
            locked_t2_qty: Some(0.0),
            avg_cost_vnd: 95_000.0,
            cost_basis_vnd: 95_000_000.0,
            market_price_vnd: 100_000.0,
            market_value_vnd: 100_000_000.0, // 12.5% of 800M NAV
            unrealized_pnl_vnd: Some(5_000_000.0),
            unrealized_pnl_pct: Some(5.26),
            realized_pnl_vnd: None,
            nav_weight_pct: Some(12.5),
        }];
        mem.persist_personal_gateway_bundle(&FullPersonalGatewayBundle {
            workspace: ws,
            transactions: Vec::new(),
            dividends: Vec::new(),
            dividends_fetched_ok: true,
            full_resync_performed: true,
            pages_fetched: 1,
            backfilled_symbols: Vec::new(),
        })
        .unwrap();

        // Adding 500 shares @ 100k (+50M -> 150M / 800M = 18.75% <= 20% hard cap, > 12.5% single slot):
        let v_within_20 = mem
            .evaluate_pretrade_guard_for_symbol_with_overrides(
                Some(&mkt),
                None,
                "HOSE:FPT",
                "BUY",
                Some(100_000.0),
                Some(94_500.0),
                Some(115_000.0),
                Some(500.0),
                "2/3",
                false,
                "2026-12-25",
                false,
                &PreTradeGuardOverridesDto {
                    account_equity_vnd: None,
                    max_position_pct: Some(12.5),
                    price_plane: Some("raw".to_owned()),
                },
            )
            .unwrap();
        assert!(
            (v_within_20.max_symbol_allocation_pct - 20.0).abs() < 1e-6,
            "max_symbol_allocation_pct must remain 20.0% (never overwritten by 12.5% slot!), got {}",
            v_within_20.max_symbol_allocation_pct
        );
        assert_ne!(
            v_within_20.severity, "HARD_VETO",
            "18.75% projected weight <= 20% cap must NOT trigger HARD_VETO!"
        );

        // Adding 800 shares @ 100k (+80M -> 180M / 800M = 22.5% > 20% hard cap) MUST trigger HARD_VETO!
        let v_over_20 = mem
            .evaluate_pretrade_guard_for_symbol_with_overrides(
                Some(&mkt),
                None,
                "HOSE:FPT",
                "BUY",
                Some(100_000.0),
                Some(94_500.0),
                Some(115_000.0),
                Some(800.0),
                "2/3",
                false,
                "2026-12-25",
                false,
                &PreTradeGuardOverridesDto {
                    account_equity_vnd: None,
                    max_position_pct: Some(12.5),
                    price_plane: Some("raw".to_owned()),
                },
            )
            .unwrap();
        assert_eq!(v_over_20.severity, "HARD_VETO");

        // 2. Intraday `10:30 ICT` vs post-ATC `15:15 ICT` VNINDEX clamping for `candle_lags_vnindex`:
        let vni_sk = SymbolKey::new("HOSE", "VNINDEX").unwrap();
        let fri_ms = sumi_core::data::days_from_civil(2026, 12, 25) * 86_400_000;
        let mon_ms = sumi_core::data::days_from_civil(2026, 12, 28) * 86_400_000;
        mkt.upsert_bars(
            &SeriesKey::new(&vni_sk, Interval::D1, Adjustment::Splits),
            &[
                OhlcvBar::new(fri_ms, 1265.0, 1276.0, 1263.0, 1275.0, 650_000_000.0),
                OhlcvBar::new(mon_ms, 1275.0, 1280.0, 1274.0, 1278.0, 210_000_000.0),
            ],
            "tradingview_live",
            Some(false),
        )
        .unwrap();
        let mon_1030_ict_ms = mon_ms + 3 * 3_600_000 + 30 * 60_000;
        let mon_1515_ict_ms = mon_ms + 8 * 3_600_000 + 15 * 60_000;
        assert_eq!(
            resolve_vnindex_latest_candle_ymd_as_of_at_clock(
                Some(&mkt),
                "2026-12-28",
                mon_1030_ict_ms
            )
            .as_deref(),
            Some("2026-12-25"),
            "Before 15:10 ICT, live Monday VNINDEX bar must clamp to Friday's completed EOD!"
        );
        assert_eq!(
            resolve_vnindex_latest_candle_ymd_as_of_at_clock(
                Some(&mkt),
                "2026-12-28",
                mon_1515_ict_ms
            )
            .as_deref(),
            Some("2026-12-28"),
            "After 15:10 ICT, Monday VNINDEX bar becomes the completed EOD benchmark!"
        );
    }
}
