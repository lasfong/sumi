//! Strictly Read-Only SQLite & Research Export reader for upstream **Yumeko v3.0**.
//!
//! Hard Guards enforced unconditionally:
//! 1. **Read-Only Isolation:** Always opens `yumeko-app.sqlite` (and optional `qmv-shared.sqlite`)
//!    with `SQLITE_OPEN_READ_ONLY | SQLITE_OPEN_NO_MUTEX` + `PRAGMA query_only = ON`. Never mutates
//!    any Yumeko table, lease, or secret.
//! 2. **F01 Portfolio vs Watchlist Separation:** Real holdings (`personal_portfolio_snapshots`) are
//!    strictly separated from `yr_personal_watchlist` (`★`) and never conflated.
//! 3. **F02 Provenance & PIT Mode:** Verifies `raw_sha256` on `dnse_mcp_observations` and flags
//!    `HistoricalMode::PointInTime` vs `HistoricalMode::Retrospective`.
//! 4. **kVND <-> VND Scale Guard:** All QMV/DNSE equity prices (`StopLoss`, `TargetPrice1/2`, `Close`,
//!    DNSE OHLCV) are explicitly normalized to Sumi's chart unit while indices & VN30F stay `1.0x`.
//! 5. **Clean-Slate Graceful Degradation:** When `yumeko-app.sqlite` is absent on a fresh Windows/Mac
//!    installation, returns `available = false` with zero errors.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::Digest;
use sumi_data::{OhlcvBar, yumeko_data_dir};

use crate::contract::{
    Basis, BridgeResult, CandleBarV1, CandleSeriesV1, HistoricalMode, QuantityUnit,
    SUMI_CONTRACT_VERSION_V1, TimeframeV1, candle_series_v1_to_sumi_bars, canonical_sha256_value,
    normalize_price_to_sumi_vnd, parse_provider_price_unit, sha256_str_hex, strip_exchange_prefix,
};
use crate::corporate_safety::{
    BlackboxCalibrationReportDto, CorporateSafetyAuditDto, DivisionSymbolEntryDto,
    calibrate_blackbox_proxy_series, evaluate_corporate_safety_ro, open_strict_readonly_sqlite,
    read_corporate_safety_map_ro, read_division_daily_map_ro,
};

// ============================================================================
// Bridge Configuration & Status DTOs
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct YumekoBridgeStatus {
    pub available: bool,
    pub sqlite_path: String,
    pub qmv_shared_path: Option<String>,
    pub latest_as_of_dates: Vec<String>,
    pub qmv_technical_symbols: usize,
    pub qmv_active_money_symbols: usize,
    pub qmv_foreign_flow_symbols: usize,
    pub valuation_symbols: usize,
    pub dnse_history_symbols: usize,
    pub macro_observations_count: usize,
    pub portfolio_snapshots_count: usize,
    pub watchlist_symbols_count: usize,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MacroObservationDto {
    pub indicator_code: String,
    pub period_date: String,
    pub release_date: String,
    pub value: Option<f64>,
    pub value_text: Option<String>,
    pub unit: String,
    pub source_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SectorBreadthSnapshotDto {
    pub icb2_code: String,
    pub icb2_name: String,
    pub change_pct: Option<f64>,
    pub advancers: Option<i64>,
    pub decliners: Option<i64>,
    pub unchanged: Option<i64>,
    pub total_stocks: Option<i64>,
    pub advancing_ratio_pct: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Vm01MarketContextDto {
    pub effective_as_of: Option<String>,
    pub market_sentiment: Option<f64>,
    pub market_bbm_05: Option<f64>,
    pub market_bbm_20: Option<f64>,
    pub market_bbmz_05: Option<f64>,
    pub market_bbmz_20: Option<f64>,
    pub market_foreign_net_value: Option<f64>,
    pub top_sectors: Vec<SectorBreadthSnapshotDto>,
    pub macro_highlights: Vec<MacroObservationDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QmvStockBlackboxSnapshotDto {
    pub content_date: String,
    /// Always `"qmv_real"` for authentic decoded rows from Yumeko `qmv_compact_rows`.
    pub source_provenance: String,
    pub is_provider_proprietary: bool,
    pub close_vnd: Option<f64>,
    pub close_kvnd: Option<f64>,
    pub tmc: Option<f64>,
    pub tma20: Option<f64>,
    pub tma50: Option<f64>,
    pub dspi: Option<f64>,
    pub dspi_ma5: Option<f64>,
    pub dspi_ma20: Option<f64>,
    pub mpicp_all: Option<f64>,
    pub mpicp_z: Option<f64>,
    pub dm: Option<f64>,
    pub ds: Option<f64>,
    pub trading_score: Option<f64>,
    pub price_trend: Option<String>,
    pub stop_loss_vnd: Option<f64>,
    pub target_price_1_vnd: Option<f64>,
    pub target_price_2_vnd: Option<f64>,
    pub money_in_today: bool,
    pub money_in_2_sessions: bool,
    pub money_in_3_sessions: bool,
    pub reversal_up_t_plus: bool,
    pub reversal_up_swing: bool,
    pub active_flags: Vec<String>,
    pub qmv_rating: Option<String>,
    pub trading_suitability: Option<String>,
    pub division_allocation_group: Option<String>,
    pub division_money_flow_label: Option<String>,
    pub in_qmv60: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValuationQuarterDto {
    pub period: String,
    pub content_date: Option<String>,
    pub source_family: String,
    pub pe: Option<f64>,
    pub pb: Option<f64>,
    pub ps: Option<f64>,
    pub ev_ebitda: Option<f64>,
    pub eps: Option<f64>,
    pub bvps: Option<f64>,
    pub roe: Option<f64>,
    pub roa: Option<f64>,
    pub debt_to_equity: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Dm01HoldingDto {
    pub as_of: String,
    pub effective_as_of: String,
    pub sha256_verified: bool,
    pub quantity: f64,
    pub avg_cost_vnd: f64,
    pub current_price_vnd: f64,
    pub current_value_vnd: f64,
    pub unrealized_pnl_vnd: f64,
    pub unrealized_pnl_pct: f64,
    pub weight_pct: f64,
    pub days_held: Option<i64>,
    pub sector: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Dm01WatchlistEntryDto {
    pub symbol: String,
    pub strategy_tag: String,
    pub note: String,
    pub target_buy_vnd: Option<f64>,
    pub invalidation_level_vnd: Option<f64>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpisodicThesisDto {
    pub decision_id: String,
    pub as_of: String,
    pub function_name: String,
    pub gate_step: Option<String>,
    pub stance: String,
    pub confidence: String,
    pub thesis_summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TopDownSymbolContextDto {
    pub symbol: String,
    pub requested_as_of: Option<String>,
    pub effective_as_of: Option<String>,
    pub bridge_available: bool,
    /// `"qmv_real"` when authentic QMV Blackbox rows exist for this symbol, `"local_proxy"` otherwise.
    pub flow_provenance: String,
    pub vm01_market: Vm01MarketContextDto,
    pub hp01_blackbox: Option<QmvStockBlackboxSnapshotDto>,
    pub dn01_valuations: Vec<ValuationQuarterDto>,
    pub dm01_real_holding: Option<Dm01HoldingDto>,
    pub dm01_yumeko_watchlist: Option<Dm01WatchlistEntryDto>,
    pub episodic_theses: Vec<EpisodicThesisDto>,
    pub dnse_pit_available: bool,
    #[serde(default)]
    pub dn01_safety_audit: Option<CorporateSafetyAuditDto>,
    pub gaps: Vec<String>,
}

// ============================================================================
// Chart Time-Series DTOs for Real QMV Indicators (`QMV_STOCK_BB`, `ACTIVE_MONEY`, `FOREIGN_FLOW`)
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QmvStockBbPointDto {
    pub date: String,
    pub timestamp_ms: i64,
    pub close_vnd: Option<f64>,
    pub tmc: Option<f64>,
    pub tma20: Option<f64>,
    pub tma50: Option<f64>,
    pub dspi: Option<f64>,
    pub dspi_ma5: Option<f64>,
    pub dspi_ma20: Option<f64>,
    pub mpicp_all: Option<f64>,
    pub mpicp_z: Option<f64>,
    pub dm: Option<f64>,
    pub ds: Option<f64>,
    pub stop_loss_vnd: Option<f64>,
    pub tp1_vnd: Option<f64>,
    pub tp2_vnd: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QmvActiveMoneyPointDto {
    pub date: String,
    pub timestamp_ms: i64,
    pub price_vnd: Option<f64>,
    pub shark: Option<f64>,
    pub wolf: Option<f64>,
    pub sheep: Option<f64>,
    pub trend_shark: Option<f64>,
    pub trend_wolf: Option<f64>,
    pub trend_sheep: Option<f64>,
    pub volume: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QmvForeignFlowPointDto {
    pub date: String,
    pub timestamp_ms: i64,
    pub price_vnd: Option<f64>,
    pub buy_value: Option<f64>,
    pub sell_value: Option<f64>,
    pub net_value: Option<f64>,
    pub buy_volume: Option<f64>,
    pub sell_volume: Option<f64>,
    pub net_volume: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeBbV41ChartPointDto {
    pub date: String,
    pub timestamp_ms: i64,
    pub has_unadjusted_bar: bool,
    pub tmc: f64,
    pub tsc: f64,
    pub tma20: f64,
    pub tma50: f64,
    pub bb_status: String,
    pub em_03: f64,
    pub em_05: f64,
    pub z50_em_03: f64,
    pub z50_em_05: f64,
    pub z50_em_20: f64,
    pub dspi_v4: f64,
    pub mpicp_v4: f64,
    pub rs20_vs_vnindex_pct: f64,
    pub supply_dryup_bull: bool,
    pub stealth_accumulation: bool,
    pub t_plus_absorption: bool,
    pub retail_fomo_veto: bool,
    pub signed_stars: i8,
    pub tie_breaker_priority_score: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QmvRealChartSeriesDto {
    pub symbol: String,
    pub as_of: Option<String>,
    /// `"qmv_real"` when >= 1 authentic series exists, `"sumi_native_bb_v41"` when hydrated from `sumi_market.db`, `"local_proxy"` otherwise.
    pub source_provenance: String,
    pub is_provider_proprietary: bool,
    pub stock_bb: Vec<QmvStockBbPointDto>,
    pub active_money: Vec<QmvActiveMoneyPointDto>,
    pub foreign_flow: Vec<QmvForeignFlowPointDto>,
    #[serde(default)]
    pub native_bb_v41: Vec<NativeBbV41ChartPointDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub market_slot_gearbox: Option<sumi_core::indicators::MarketSlotGearboxSnapshot>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sumi_v4_signature: Vec<sumi_core::indicators::SumiV4SignatureBarPoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DnseLoadedSeries {
    pub contract_series: CandleSeriesV1,
    pub sumi_bars: Vec<OhlcvBar>,
    pub sha256_verified: bool,
    pub historical_mode: HistoricalMode,
    pub observation_as_of: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QmvScreenerSnapshotDto {
    pub symbol: String,
    pub content_date: String,
    pub tmc: Option<f64>,
    pub dspi: Option<f64>,
    pub trading_score: Option<f64>,
    pub money_in_today: bool,
    pub reversal_up_t_plus: bool,
    pub price_trend: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResearchExportVerificationDto {
    pub export_dir: String,
    pub manifest_found: bool,
    pub verified_files: usize,
    pub failed_files: Vec<String>,
    pub as_of: Option<String>,
    pub valid: bool,
}

// ============================================================================
// Internal Compact Schema Wire Decoder (`qmv-compact-domain-v1`)
// ============================================================================

#[derive(Debug, Clone, Deserialize)]
struct CompactSchemaWire {
    fields: Vec<String>,
}

struct DecodedRow {
    content_date: Option<String>,
    entity: Option<String>,
    values: BTreeMap<String, Value>,
}

/// Strictly Read-Only handle to Yumeko's local SQLite research warehouse.
#[derive(Debug, Clone)]
pub struct YumekoReadOnlyBridge {
    sqlite_path: PathBuf,
    qmv_shared_path: Option<PathBuf>,
}

impl YumekoReadOnlyBridge {
    /// Creates a bridge pointing at explicit paths (used in tests or `YUMEKO_SQLITE_PATH` overrides).
    #[must_use]
    pub fn new(sqlite_path: PathBuf, qmv_shared_path: Option<PathBuf>) -> Self {
        Self {
            sqlite_path,
            qmv_shared_path,
        }
    }

    /// Auto-discovers Yumeko's cross-platform `yumeko-app.sqlite` via `YUMEKO_SQLITE_PATH` or
    /// `sumi_data::yumeko_data_dir()` (`~/.local/share/yumeko` on macOS/Linux, `%LOCALAPPDATA%\yumeko\data` on Windows),
    /// plus optional `qmv-shared.sqlite` via `YUMEKO_QMV_SHARED_SQLITE`, `<YUMEKO_DATA_DIR>/qmv-shared.sqlite`,
    /// or a co-located sibling `yumeko/data/qmv-shared.sqlite` directory (0% hardcoded personal paths).
    #[must_use]
    pub fn discover_default() -> Self {
        let sqlite_path = std::env::var("YUMEKO_SQLITE_PATH")
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| yumeko_data_dir().join("yumeko-app.sqlite"));
        let qmv_shared_path = std::env::var("YUMEKO_QMV_SHARED_SQLITE")
            .ok()
            .or_else(|| std::env::var("YUMEKO_LEGACY_SQLITE").ok())
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .filter(|p| p.is_file())
            .or_else(|| {
                let cand = yumeko_data_dir().join("qmv-shared.sqlite");
                cand.is_file().then_some(cand)
            })
            .or_else(|| {
                // Avoid leaking host workspace DB into isolated temp-dir unit tests (`YUMEKO_CONFIG_DIR` / `YUMEKO_SQLITE_PATH` in `/tmp`)
                let isolated_test = std::env::var("YUMEKO_SQLITE_PATH")
                    .ok()
                    .is_some_and(|p| p.contains("/tmp/") || p.contains("/var/folders/"))
                    || std::env::var("YUMEKO_CONFIG_DIR")
                        .ok()
                        .is_some_and(|p| p.contains("/tmp/") || p.contains("/var/folders/"));
                if isolated_test {
                    return None;
                }
                if let Ok(cwd) = std::env::current_dir() {
                    for anc in cwd.ancestors().take(5) {
                        let cand = anc.join("yumeko").join("data").join("qmv-shared.sqlite");
                        if cand.is_file() {
                            return Some(cand);
                        }
                        let cand2 = anc.join("data").join("qmv-shared.sqlite");
                        if cand2.is_file() {
                            return Some(cand2);
                        }
                    }
                }
                let home_cand = sumi_data::user_home_dir()
                    .join("workspace")
                    .join("yumeko")
                    .join("data")
                    .join("qmv-shared.sqlite");
                home_cand.is_file().then_some(home_cand)
            });
        Self {
            sqlite_path,
            qmv_shared_path,
        }
    }

    #[must_use]
    pub fn sqlite_path(&self) -> &Path {
        &self.sqlite_path
    }

    #[must_use]
    pub fn is_available(&self) -> bool {
        self.sqlite_path.is_file() || self.qmv_shared_path.as_ref().is_some_and(|p| p.is_file())
    }

    /// Opens `yumeko-app.sqlite` in **strict read-only mode** (`SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON`).
    pub fn open_readonly_conn(&self) -> BridgeResult<Option<Connection>> {
        open_strict_readonly_sqlite(&self.sqlite_path)
    }

    /// Opens optional `qmv-shared.sqlite` in **strict read-only mode** (`SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON`).
    pub fn open_readonly_qmv_shared_conn(&self) -> BridgeResult<Option<Connection>> {
        match self.qmv_shared_path.as_deref() {
            Some(p) => open_strict_readonly_sqlite(p),
            None => Ok(None),
        }
    }

    /// Returns the `O(1)` lookup set of all uppercase ticker symbols (`~57` symbols, including those
    /// outside `QMV60`) that have authentic `qmv_real` Blackbox / Active-Money / Foreign-Flow rows
    /// across `yumeko-app.sqlite` and `qmv-shared.sqlite`, opening each database at most **once**
    /// in strict read-only mode (`SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON`).
    pub fn available_qmv_real_symbols(&self) -> BridgeResult<HashSet<String>> {
        let primary_conn = self.open_readonly_conn()?;
        let shared_conn = self.open_readonly_qmv_shared_conn()?;
        let mut syms = HashSet::new();

        for conn in [primary_conn.as_ref(), shared_conn.as_ref()]
            .into_iter()
            .flatten()
        {
            if !table_exists(conn, "qmv_compact_rows")? {
                continue;
            }
            let mut stmt = conn.prepare(
                "SELECT DISTINCT UPPER(TRIM(entity))
                 FROM qmv_compact_rows
                 WHERE family IN (
                     'technical_metrics',
                     'active_money',
                     'foreign_flow',
                     'symbol_foreign_flow_current'
                 )
                   AND entity IS NOT NULL
                   AND TRIM(entity) <> ''",
            )?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            for sym in rows.flatten() {
                if !sym.is_empty() {
                    syms.insert(sym);
                }
            }
            let has_mkt_idx: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM qmv_compact_rows WHERE family = 'market_index' LIMIT 1)",
                    [],
                    |r| r.get(0),
                )
                .unwrap_or(false);
            if has_mkt_idx {
                syms.insert("VNINDEX".to_owned());
            }
        }

        Ok(syms)
    }

    /// Inspects Yumeko DB availability, latest PIT `as_of` dates, and table coverage.
    pub fn get_status(&self) -> BridgeResult<YumekoBridgeStatus> {
        let Some(conn) = self.open_readonly_conn()? else {
            return Ok(YumekoBridgeStatus {
                available: false,
                sqlite_path: self.sqlite_path.display().to_string(),
                qmv_shared_path: self
                    .qmv_shared_path
                    .as_ref()
                    .map(|p| p.display().to_string()),
                latest_as_of_dates: Vec::new(),
                qmv_technical_symbols: 0,
                qmv_active_money_symbols: 0,
                qmv_foreign_flow_symbols: 0,
                valuation_symbols: 0,
                dnse_history_symbols: 0,
                macro_observations_count: 0,
                portfolio_snapshots_count: 0,
                watchlist_symbols_count: 0,
                note: "Chưa phát hiện yumeko-app.sqlite — Sumi hoạt động độc lập (Clean-Slate mode với chỉ báo OHLCV Proxy).".to_owned(),
            });
        };

        let mut dates = BTreeSet::new();
        if table_exists(&conn, "qmv_compact_rows")? {
            let mut stmt = conn.prepare(
                "SELECT DISTINCT content_date FROM qmv_compact_rows
                 WHERE content_date IS NOT NULL AND length(content_date) = 10
                 ORDER BY content_date DESC LIMIT 20",
            )?;
            let iter = stmt.query_map([], |r| r.get::<_, String>(0))?;
            for d in iter.flatten() {
                dates.insert(d);
            }
        }
        if table_exists(&conn, "personal_portfolio_snapshots")? {
            let mut stmt = conn.prepare(
                "SELECT DISTINCT effective_as_of FROM personal_portfolio_snapshots
                 WHERE effective_as_of IS NOT NULL AND length(effective_as_of) = 10
                 ORDER BY effective_as_of DESC LIMIT 10",
            )?;
            let iter = stmt.query_map([], |r| r.get::<_, String>(0))?;
            for d in iter.flatten() {
                dates.insert(d);
            }
        }
        let mut latest_as_of_dates: Vec<String> = dates.into_iter().collect();
        latest_as_of_dates.sort_by(|a, b| b.cmp(a));
        latest_as_of_dates.truncate(20);

        let qmv_technical_symbols = count_distinct_qmv_entities(&conn, "technical_metrics")?;
        let qmv_active_money_symbols = count_distinct_qmv_entities(&conn, "active_money")?;
        let qmv_foreign_flow_symbols =
            count_distinct_qmv_entities(&conn, "symbol_foreign_flow_current")?;
        let valuation_symbols = count_query(
            &conn,
            "symbol_valuation_snapshots",
            "SELECT COUNT(DISTINCT symbol) FROM symbol_valuation_snapshots",
        )?;
        let dnse_history_symbols = count_query(
            &conn,
            "dnse_mcp_observations",
            "SELECT COUNT(DISTINCT symbol) FROM dnse_mcp_observations WHERE tool_name = 'price_get_history'",
        )?;
        let macro_observations_count = count_query(
            &conn,
            "yr_macro_observations",
            "SELECT COUNT(*) FROM yr_macro_observations",
        )?;
        let portfolio_snapshots_count = count_query(
            &conn,
            "personal_portfolio_snapshots",
            "SELECT COUNT(*) FROM personal_portfolio_snapshots",
        )?;
        let watchlist_symbols_count = if table_exists(&conn, "yr_personal_watchlist")? {
            if table_has_column(&conn, "yr_personal_watchlist", "deleted_at") {
                count_query(
                    &conn,
                    "yr_personal_watchlist",
                    "SELECT COUNT(DISTINCT symbol) FROM yr_personal_watchlist WHERE deleted_at IS NULL",
                )?
            } else {
                count_query(
                    &conn,
                    "yr_personal_watchlist",
                    "SELECT COUNT(DISTINCT symbol) FROM yr_personal_watchlist",
                )?
            }
        } else {
            0
        };

        Ok(YumekoBridgeStatus {
            available: true,
            sqlite_path: self.sqlite_path.display().to_string(),
            qmv_shared_path: self
                .qmv_shared_path
                .as_ref()
                .map(|p| p.display().to_string()),
            latest_as_of_dates,
            qmv_technical_symbols,
            qmv_active_money_symbols,
            qmv_foreign_flow_symbols,
            valuation_symbols,
            dnse_history_symbols,
            macro_observations_count,
            portfolio_snapshots_count,
            watchlist_symbols_count,
            note: "Đã kết nối Chỉ Đọc (PRAGMA query_only = ON) với kho nghiên cứu Yumeko v3.0."
                .to_owned(),
        })
    }

    /// Loads full Top-Down context (`VM01 -> HP01 -> DN01 -> DM01`) for `ticker_or_symbol`
    /// strictly respecting optional Point-in-Time cutoff `as_of` (`YYYY-MM-DD`).
    pub fn load_topdown_context(
        &self,
        ticker_or_symbol: &str,
        as_of: Option<&str>,
    ) -> BridgeResult<TopDownSymbolContextDto> {
        let sym = strip_exchange_prefix(ticker_or_symbol);
        let as_of_clean = as_of
            .map(str::trim)
            .filter(|s| s.len() == 10 && NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok())
            .map(ToOwned::to_owned);

        let primary_conn = self.open_readonly_conn()?;
        let shared_conn = self.open_readonly_qmv_shared_conn()?;
        if primary_conn.is_none() && shared_conn.is_none() {
            return Ok(TopDownSymbolContextDto {
                symbol: sym,
                requested_as_of: as_of_clean,
                effective_as_of: None,
                bridge_available: false,
                flow_provenance: "local_proxy".to_owned(),
                vm01_market: Vm01MarketContextDto {
                    effective_as_of: None,
                    market_sentiment: None,
                    market_bbm_05: None,
                    market_bbm_20: None,
                    market_bbmz_05: None,
                    market_bbmz_20: None,
                    market_foreign_net_value: None,
                    top_sectors: Vec::new(),
                    macro_highlights: Vec::new(),
                },
                hp01_blackbox: None,
                dn01_valuations: Vec::new(),
                dm01_real_holding: None,
                dm01_yumeko_watchlist: None,
                episodic_theses: Vec::new(),
                dnse_pit_available: false,
                dn01_safety_audit: None,
                gaps: vec![
                    "yumeko_db_absent_clean_slate: Sử dụng dữ liệu biểu đồ cục bộ & chỉ báo OHLCV Proxy."
                        .to_owned(),
                ],
            });
        }

        let primary_schemas = match primary_conn.as_ref() {
            Some(c) => load_all_compact_schemas(c)?,
            None => HashMap::new(),
        };
        let shared_schemas = match shared_conn.as_ref() {
            Some(c) => load_all_compact_schemas(c)?,
            None => HashMap::new(),
        };
        let as_of_ref = as_of_clean.as_deref();
        let mut gaps = Vec::new();

        // 1. VM01 Macro & Market Context (with Read-Only fallback to `qmv-shared.sqlite` for pre-2026-09-20 dates!)
        let mut vm01_market = match primary_conn.as_ref() {
            Some(c) => load_vm01_market_context(c, &primary_schemas, as_of_ref)?,
            None => Vm01MarketContextDto {
                effective_as_of: None,
                market_sentiment: None,
                market_bbm_05: None,
                market_bbm_20: None,
                market_bbmz_05: None,
                market_bbmz_20: None,
                market_foreign_net_value: None,
                top_sectors: Vec::new(),
                macro_highlights: Vec::new(),
            },
        };
        if (vm01_market.market_bbm_20.is_none() || vm01_market.effective_as_of.is_none())
            && let Some(sc) = shared_conn.as_ref()
        {
            let shared_vm = load_vm01_market_context(sc, &shared_schemas, as_of_ref)?;
            if vm01_market.effective_as_of.is_none() {
                vm01_market.effective_as_of = shared_vm.effective_as_of;
            }
            if vm01_market.market_sentiment.is_none() {
                vm01_market.market_sentiment = shared_vm.market_sentiment;
            }
            if vm01_market.market_bbm_05.is_none() {
                vm01_market.market_bbm_05 = shared_vm.market_bbm_05;
            }
            if vm01_market.market_bbm_20.is_none() {
                vm01_market.market_bbm_20 = shared_vm.market_bbm_20;
            }
            if vm01_market.market_bbmz_05.is_none() {
                vm01_market.market_bbmz_05 = shared_vm.market_bbmz_05;
            }
            if vm01_market.market_bbmz_20.is_none() {
                vm01_market.market_bbmz_20 = shared_vm.market_bbmz_20;
            }
            if vm01_market.market_foreign_net_value.is_none() {
                vm01_market.market_foreign_net_value = shared_vm.market_foreign_net_value;
            }
            if vm01_market.top_sectors.is_empty() {
                vm01_market.top_sectors = shared_vm.top_sectors;
            }
        }

        // 2. HP01 QMV Stock Blackbox (`qmv_real` across `yumeko-app.sqlite` with `qmv-shared.sqlite` historical fallback)
        let hp01_blackbox = match primary_conn.as_ref() {
            Some(c) => load_hp01_stock_blackbox(c, &primary_schemas, &sym, as_of_ref)?,
            None => None,
        }
        .or_else(|| {
            shared_conn
                .as_ref()
                .and_then(|sc| load_hp01_stock_blackbox(sc, &shared_schemas, &sym, as_of_ref).ok())
                .flatten()
        });
        let flow_provenance = if hp01_blackbox.is_some() {
            "qmv_real".to_owned()
        } else {
            gaps.push(format!(
                "qmv_blackbox_missing_for_{sym}: Chưa có bản ghi technical_metrics trong Yumeko — tự động dùng OHLCV Proxy."
            ));
            "local_proxy".to_owned()
        };

        // 3. DN01 8-Quarter Valuation (`symbol_valuation_snapshots` + `qmv_symbol_ratios` fallback in `qmv-shared.sqlite`)
        let mut dn01_valuations = match primary_conn.as_ref() {
            Some(c) => load_dn01_valuations(c, &sym, as_of_ref)?,
            None => Vec::new(),
        };
        if dn01_valuations.is_empty()
            && let Some(sc) = shared_conn.as_ref()
        {
            dn01_valuations = load_dn01_valuations_from_shared(sc, &sym, as_of_ref)?;
        }
        if dn01_valuations.is_empty() {
            gaps.push(format!(
                "dn01_valuation_missing_for_{sym}: Chưa có ảnh chụp định giá CSTC 8 quý trong Yumeko."
            ));
        }

        // 4. DM01 Personal Portfolio Holding vs Watchlist (Strictly separated F01!)
        let dm01_real_holding = match primary_conn.as_ref() {
            Some(c) => load_dm01_real_holding(c, &sym, as_of_ref)?,
            None => None,
        };
        let dm01_yumeko_watchlist = match primary_conn.as_ref() {
            Some(c) => load_dm01_watchlist_entry(c, &sym)?,
            None => None,
        };

        // 5. Episodic Theses (`yr_symbol_theses` / `yr_episodic_decisions`)
        let episodic_theses = match primary_conn.as_ref() {
            Some(c) => load_episodic_theses(c, &sym, as_of_ref)?,
            None => Vec::new(),
        };

        // 6. Check if DNSE OHLCV PIT series is present
        let dnse_pit_available = match primary_conn.as_ref().or(shared_conn.as_ref()) {
            Some(c) => has_dnse_price_history(c, &sym)?,
            None => false,
        };

        // 7. DN01 Corporate Safety Gate ("Không được chết" + Beneish M-Score)
        let dn01_safety_audit = evaluate_corporate_safety_ro(
            primary_conn.as_ref(),
            shared_conn.as_ref(),
            &sym,
            as_of_ref,
        )
        .ok()
        .filter(|a| a.data_available);

        let effective_as_of = hp01_blackbox
            .as_ref()
            .map(|b| b.content_date.clone())
            .or_else(|| vm01_market.effective_as_of.clone())
            .or_else(|| as_of_clean.clone());

        Ok(TopDownSymbolContextDto {
            symbol: sym,
            requested_as_of: as_of_clean,
            effective_as_of,
            bridge_available: true,
            flow_provenance,
            vm01_market,
            hp01_blackbox,
            dn01_valuations,
            dm01_real_holding,
            dm01_yumeko_watchlist,
            episodic_theses,
            dnse_pit_available,
            dn01_safety_audit,
            gaps,
        })
    }

    /// Evaluates the 5-criterion `"Không được chết"` gate + `Beneish M-Score` for `ticker_or_symbol`
    /// strictly read-only at optional Point-in-Time cutoff `as_of`.
    pub fn evaluate_corporate_safety_gate(
        &self,
        ticker_or_symbol: &str,
        as_of: Option<&str>,
    ) -> BridgeResult<CorporateSafetyAuditDto> {
        let primary = self.open_readonly_conn()?;
        let shared = self.open_readonly_qmv_shared_conn()?;
        evaluate_corporate_safety_ro(primary.as_ref(), shared.as_ref(), ticker_or_symbol, as_of)
    }

    /// Bulk-evaluates Corporate Safety Gates across all symbols in Yumeko's PIT financial snapshots.
    pub fn read_corporate_safety_map(
        &self,
        as_of: Option<&str>,
    ) -> BridgeResult<HashMap<String, CorporateSafetyAuditDto>> {
        let primary = self.open_readonly_conn()?;
        let shared = self.open_readonly_qmv_shared_conn()?;
        read_corporate_safety_map_ro(primary.as_ref(), shared.as_ref(), as_of)
    }

    /// Bulk-reads Yumeko's full `division_current` (`qmv_division_daily`, `> 1,000` symbols) table
    /// strictly read-only for 9-Ball Rotation Matrix & `Trà đá` tiering.
    pub fn read_division_daily_map(
        &self,
        as_of: Option<&str>,
    ) -> BridgeResult<HashMap<String, DivisionSymbolEntryDto>> {
        let primary = self.open_readonly_conn()?;
        let shared = self.open_readonly_qmv_shared_conn()?;
        read_division_daily_map_ro(primary.as_ref(), shared.as_ref(), as_of)
    }

    /// Calibrates Sumi's causal `OHLCV` Blackbox Proxy against Yumeko's authentic `qmv_real`
    /// `QmvStockBbPointDto` series for `ticker_or_symbol`.
    pub fn calibrate_blackbox_proxy(
        &self,
        ticker_or_symbol: &str,
        local_bars: &[OhlcvBar],
        as_of: Option<&str>,
    ) -> BridgeResult<BlackboxCalibrationReportDto> {
        let real = self.load_qmv_stock_series(ticker_or_symbol, as_of)?;
        Ok(calibrate_blackbox_proxy_series(
            ticker_or_symbol,
            as_of,
            &real.stock_bb,
            local_bars,
        ))
    }

    /// Loads authentic QMV Blackbox time series (`QMV_STOCK_BB`, `QMV_ACTIVE_MONEY`, `QMV_FOREIGN_FLOW`)
    /// for chart pane overlays (`source_provenance = "qmv_real"`, `is_provider_proprietary = true`).
    pub fn load_qmv_stock_series(
        &self,
        ticker_or_symbol: &str,
        as_of: Option<&str>,
    ) -> BridgeResult<QmvRealChartSeriesDto> {
        let sym = strip_exchange_prefix(ticker_or_symbol);
        let as_of_clean = as_of
            .map(str::trim)
            .filter(|s| s.len() == 10 && NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok())
            .map(ToOwned::to_owned);

        let primary_conn = self.open_readonly_conn()?;
        let shared_conn = self.open_readonly_qmv_shared_conn()?;
        if primary_conn.is_none() && shared_conn.is_none() {
            return Ok(QmvRealChartSeriesDto {
                symbol: sym,
                as_of: as_of_clean,
                source_provenance: "local_proxy".to_owned(),
                is_provider_proprietary: false,
                stock_bb: Vec::new(),
                active_money: Vec::new(),
                foreign_flow: Vec::new(),
                native_bb_v41: Vec::new(),
                market_slot_gearbox: None,
                sumi_v4_signature: Vec::new(),
            });
        }

        let as_of_ref = as_of_clean.as_deref();
        let unit = if crate::contract::is_index_or_futures_symbol(&sym) {
            QuantityUnit::Points
        } else {
            QuantityUnit::ThousandVnd
        };

        let mut stock_bb_by_date: BTreeMap<String, QmvStockBbPointDto> = BTreeMap::new();
        let mut active_by_date: BTreeMap<String, QmvActiveMoneyPointDto> = BTreeMap::new();
        let mut ff_by_date: BTreeMap<String, QmvForeignFlowPointDto> = BTreeMap::new();

        // Read `qmv-shared.sqlite` FIRST (`2025-12-10 .. 2026-10-09` historical series, including `market_index`
        // `entity IS NULL, ICB_2 = 'VNINDEX'` for VNINDEX and `foreign_flow` family), then overlay `yumeko-app.sqlite`!
        for conn in [shared_conn.as_ref(), primary_conn.as_ref()]
            .into_iter()
            .flatten()
        {
            let schemas = load_all_compact_schemas(conn)?;

            // 1A. For VNINDEX, recover the 205 historical sessions stored under `family = 'market_index'` with `entity IS NULL, ICB_2 = 'VNINDEX'`
            if sym == "VNINDEX" {
                let mkt_idx_rows =
                    query_decoded_qmv_rows(conn, &schemas, "market_index", None, as_of_ref, 1_600)?;
                for row in mkt_idx_rows {
                    if row.entity.as_deref().is_some_and(|e| !e.trim().is_empty()) {
                        continue;
                    }
                    let is_vni = val_str(&row.values, "ICB_2")
                        .is_some_and(|s| s.eq_ignore_ascii_case("VNINDEX"));
                    if !is_vni {
                        continue;
                    }
                    let Some(date_str) = row.content_date.as_deref().and_then(normalize_iso_date)
                    else {
                        continue;
                    };
                    let Some(ts_ms) = iso_date_to_utc_ms(&date_str) else {
                        continue;
                    };
                    let entry = stock_bb_by_date.entry(date_str.clone()).or_insert_with(|| {
                        QmvStockBbPointDto {
                            date: date_str,
                            timestamp_ms: ts_ms,
                            close_vnd: None,
                            tmc: None,
                            tma20: None,
                            tma50: None,
                            dspi: None,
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
                    });
                    if let Some(v) = val_f64(&row.values, "TM_CHUAN") {
                        entry.tmc = Some(v);
                    }
                    if let Some(v) = val_f64(&row.values, "CHDM20") {
                        entry.dspi = Some(v);
                    }
                    if let Some(v) = val_f64(&row.values, "CHDM05") {
                        entry.dspi_ma5 = Some(v);
                    }
                    if let Some(v) = val_f64(&row.values, "BBM20") {
                        entry.mpicp_all = Some(v);
                    }
                    if let Some(v) = val_f64(&row.values, "BBMZ20") {
                        entry.mpicp_z = Some(v);
                    }
                    if let Some(v) = val_f64(&row.values, "DM") {
                        entry.dm = Some(v);
                    }
                    if let Some(v) = val_f64(&row.values, "DS") {
                        entry.ds = Some(v);
                    }
                }
            }

            // 1B. QMV_STOCK_BB (`technical_metrics`)
            let tech_rows = query_decoded_qmv_rows(
                conn,
                &schemas,
                "technical_metrics",
                Some(&sym),
                as_of_ref,
                600,
            )?;
            // `query_decoded_qmv_rows` returns newest revision first per `content_date`; iterate in reverse so newest wins on `.insert`
            for row in tech_rows.into_iter().rev() {
                let Some(date_str) = row.content_date.as_deref().and_then(normalize_iso_date)
                else {
                    continue;
                };
                let Some(ts_ms) = iso_date_to_utc_ms(&date_str) else {
                    continue;
                };
                let close_kvnd = val_f64(&row.values, "Close");
                let sl_kvnd = val_f64(&row.values, "StopLoss");
                let tp1_kvnd = val_f64(&row.values, "TargetPrice1");
                let tp2_kvnd = val_f64(&row.values, "TargetPrice2");
                stock_bb_by_date.insert(
                    date_str.clone(),
                    QmvStockBbPointDto {
                        date: date_str,
                        timestamp_ms: ts_ms,
                        close_vnd: close_kvnd.map(|v| normalize_price_to_sumi_vnd(v, unit, &sym)),
                        tmc: val_f64(&row.values, "TMC"),
                        tma20: val_f64(&row.values, "TMA20"),
                        tma50: val_f64(&row.values, "TMA50"),
                        dspi: val_f64(&row.values, "DSPI"),
                        dspi_ma5: val_f64(&row.values, "DSPIMA5"),
                        dspi_ma20: val_f64(&row.values, "DSPIMA20"),
                        mpicp_all: val_f64(&row.values, "MPICPALL"),
                        mpicp_z: val_f64(&row.values, "MPICPZ"),
                        dm: val_f64(&row.values, "DM"),
                        ds: val_f64(&row.values, "DS"),
                        stop_loss_vnd: sl_kvnd
                            .filter(|v| *v > 0.0)
                            .map(|v| normalize_price_to_sumi_vnd(v, unit, &sym)),
                        tp1_vnd: tp1_kvnd
                            .filter(|v| *v > 0.0)
                            .map(|v| normalize_price_to_sumi_vnd(v, unit, &sym)),
                        tp2_vnd: tp2_kvnd
                            .filter(|v| *v > 0.0)
                            .map(|v| normalize_price_to_sumi_vnd(v, unit, &sym)),
                    },
                );
            }

            // 2. QMV_ACTIVE_MONEY (`active_money` — Shark/Cáo, Wolf/Sói, Sheep/Thỏ)
            let am_rows =
                query_decoded_qmv_rows(conn, &schemas, "active_money", Some(&sym), as_of_ref, 600)?;
            for row in am_rows.into_iter().rev() {
                let Some(date_str) = row.content_date.as_deref().and_then(normalize_iso_date)
                else {
                    continue;
                };
                let Some(ts_ms) = iso_date_to_utc_ms(&date_str) else {
                    continue;
                };
                let price_kvnd = val_f64(&row.values, "Price");
                active_by_date.insert(
                    date_str.clone(),
                    QmvActiveMoneyPointDto {
                        date: date_str,
                        timestamp_ms: ts_ms,
                        price_vnd: price_kvnd.map(|v| normalize_price_to_sumi_vnd(v, unit, &sym)),
                        shark: val_f64(&row.values, "Shark"),
                        wolf: val_f64(&row.values, "Wolf"),
                        sheep: val_f64(&row.values, "Sheep"),
                        trend_shark: val_f64(&row.values, "TrendShark"),
                        trend_wolf: val_f64(&row.values, "TrendWolf"),
                        trend_sheep: val_f64(&row.values, "TrendSheep"),
                        volume: val_f64(&row.values, "Volumn")
                            .or_else(|| val_f64(&row.values, "Volume")),
                    },
                );
            }

            // 3. QMV_FOREIGN_FLOW (`foreign_flow` in `qmv-shared.sqlite` + `symbol_foreign_flow_current` / `market_foreign_flow_current`)
            let ff_families: &[(&str, Option<&str>)] = if sym == "VNINDEX" {
                &[
                    ("foreign_flow", Some("VNINDEX")),
                    ("market_foreign_flow_current", None),
                ]
            } else {
                &[
                    ("foreign_flow", Some(sym.as_str())),
                    ("symbol_foreign_flow_current", Some(sym.as_str())),
                ]
            };
            for &(ff_family, ff_entity) in ff_families {
                let ff_rows =
                    query_decoded_qmv_rows(conn, &schemas, ff_family, ff_entity, as_of_ref, 600)?;
                for row in ff_rows.into_iter().rev() {
                    let Some(date_str) = row.content_date.as_deref().and_then(normalize_iso_date)
                    else {
                        continue;
                    };
                    let Some(ts_ms) = iso_date_to_utc_ms(&date_str) else {
                        continue;
                    };
                    let buy_val = val_f64(&row.values, "BuyValue");
                    let sell_val = val_f64(&row.values, "SellValue");
                    let net_val = match (buy_val, sell_val) {
                        (Some(b), Some(s)) => Some(b - s),
                        _ => val_f64(&row.values, "TotalValue"),
                    };
                    let buy_vol = val_f64(&row.values, "BuyVolumn")
                        .or_else(|| val_f64(&row.values, "BuyVolume"));
                    let sell_vol = val_f64(&row.values, "SellVolumn")
                        .or_else(|| val_f64(&row.values, "SellVolume"));
                    let net_vol = match (buy_vol, sell_vol) {
                        (Some(b), Some(s)) => Some(b - s),
                        _ => val_f64(&row.values, "TotalVolumn"),
                    };
                    let price_kvnd = val_f64(&row.values, "Price");
                    ff_by_date.insert(
                        date_str.clone(),
                        QmvForeignFlowPointDto {
                            date: date_str,
                            timestamp_ms: ts_ms,
                            price_vnd: price_kvnd
                                .map(|v| normalize_price_to_sumi_vnd(v, unit, &sym)),
                            buy_value: buy_val,
                            sell_value: sell_val,
                            net_value: net_val,
                            buy_volume: buy_vol,
                            sell_volume: sell_vol,
                            net_volume: net_vol,
                        },
                    );
                }
            }
        }

        let stock_bb: Vec<_> = stock_bb_by_date.into_values().collect();
        let active_money: Vec<_> = active_by_date.into_values().collect();
        let foreign_flow: Vec<_> = ff_by_date.into_values().collect();
        let has_real = !stock_bb.is_empty() || !active_money.is_empty() || !foreign_flow.is_empty();

        Ok(QmvRealChartSeriesDto {
            symbol: sym,
            as_of: as_of_clean,
            source_provenance: if has_real {
                "qmv_real".to_owned()
            } else {
                "local_proxy".to_owned()
            },
            is_provider_proprietary: has_real,
            stock_bb,
            active_money,
            foreign_flow,
            native_bb_v41: Vec::new(),
            market_slot_gearbox: None,
            sumi_v4_signature: Vec::new(),
        })
    }

    /// Bulk-reads the latest DN01 quarterly valuation snapshot per symbol (read-only) for fast Screener joins.
    /// Enforces strict Point-in-Time (`observed_as_of <= as_of`, `+45d` conservative BCTC lag when
    /// `content_date` is NULL/empty) and numeric `(fiscal_year DESC, fiscal_quarter DESC)` ordering (`DELTA-07`).
    pub fn read_latest_valuation_map(
        &self,
        as_of: Option<&str>,
    ) -> BridgeResult<HashMap<String, ValuationQuarterDto>> {
        let primary_conn = self.open_readonly_conn()?;
        let shared_conn = self.open_readonly_qmv_shared_conn()?;
        if primary_conn.is_none() && shared_conn.is_none() {
            return Ok(HashMap::new());
        }
        let as_of_clean = as_of
            .map(str::trim)
            .filter(|s| s.len() == 10 && NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok());

        let mut candidates: Vec<(String, i32, i32, String, ValuationQuarterDto)> = Vec::new();
        if let Some(conn) = primary_conn.as_ref()
            && table_exists(conn, "symbol_valuation_snapshots")?
        {
            let has_pit_cols =
                table_has_column(conn, "symbol_valuation_snapshots", "observed_as_of")
                    && table_has_column(conn, "symbol_valuation_snapshots", "fiscal_year")
                    && table_has_column(conn, "symbol_valuation_snapshots", "fiscal_quarter");
            if has_pit_cols {
                let sql = if as_of_clean.is_some() {
                    "SELECT UPPER(symbol), period, content_date, source_family, pe, pb, ps, ev_ebitda, eps, bvps, roe, roa, debt_to_equity,
                            fiscal_year, fiscal_quarter, observed_as_of
                     FROM symbol_valuation_snapshots
                     WHERE observed_as_of IS NOT NULL AND TRIM(observed_as_of) <> '' AND substr(TRIM(observed_as_of), 1, 10) <= ?1
                     ORDER BY UPPER(symbol) ASC, COALESCE(fiscal_year, 0) DESC, COALESCE(fiscal_quarter, 0) DESC, COALESCE(observed_as_of, '') DESC"
                } else {
                    "SELECT UPPER(symbol), period, content_date, source_family, pe, pb, ps, ev_ebitda, eps, bvps, roe, roa, debt_to_equity,
                            fiscal_year, fiscal_quarter, observed_as_of
                     FROM symbol_valuation_snapshots
                     ORDER BY UPPER(symbol) ASC, COALESCE(fiscal_year, 0) DESC, COALESCE(fiscal_quarter, 0) DESC, COALESCE(observed_as_of, '') DESC"
                };
                let mut stmt = conn.prepare(sql)?;
                let map_pit = |r: &rusqlite::Row<'_>| {
                    Ok((
                        r.get::<_, String>(0)?,
                        ValuationQuarterDto {
                            period: r.get(1)?,
                            content_date: r.get(2)?,
                            source_family: r.get(3)?,
                            pe: r.get(4)?,
                            pb: r.get(5)?,
                            ps: r.get(6)?,
                            ev_ebitda: r.get(7)?,
                            eps: r.get(8)?,
                            bvps: r.get(9)?,
                            roe: r.get(10)?,
                            roa: r.get(11)?,
                            debt_to_equity: r.get(12)?,
                        },
                        r.get::<_, Option<i32>>(13)?,
                        r.get::<_, Option<i32>>(14)?,
                        r.get::<_, Option<String>>(15)?,
                    ))
                };
                let collected: Vec<_> = if let Some(cut) = as_of_clean {
                    stmt.query_map(params![cut], map_pit)?.flatten().collect()
                } else {
                    stmt.query_map([], map_pit)?.flatten().collect()
                };
                for (sym, dto, fy_col, fq_col, obs_col) in collected {
                    if let Some(cut) = as_of_clean
                        && !valuation_row_visible_as_of(
                            &dto.period,
                            dto.content_date.as_deref(),
                            fy_col,
                            fq_col,
                            obs_col.as_deref(),
                            cut,
                        )
                    {
                        continue;
                    }
                    let (fy, fq) = fy_col
                        .zip(fq_col)
                        .or_else(|| parse_fiscal_period_year_quarter(&dto.period))
                        .unwrap_or((0, 0));
                    let obs_tie = obs_col
                        .or_else(|| dto.content_date.clone())
                        .unwrap_or_default();
                    candidates.push((sym, fy, period_end_sort_slot(fq), obs_tie, dto));
                }
            } else {
                let mut stmt = conn.prepare(
                    "SELECT UPPER(symbol), period, content_date, source_family, pe, pb, ps, ev_ebitda, eps, bvps, roe, roa, debt_to_equity
                     FROM symbol_valuation_snapshots",
                )?;
                let rows = stmt.query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        ValuationQuarterDto {
                            period: r.get(1)?,
                            content_date: r.get(2)?,
                            source_family: r.get(3)?,
                            pe: r.get(4)?,
                            pb: r.get(5)?,
                            ps: r.get(6)?,
                            ev_ebitda: r.get(7)?,
                            eps: r.get(8)?,
                            bvps: r.get(9)?,
                            roe: r.get(10)?,
                            roa: r.get(11)?,
                            debt_to_equity: r.get(12)?,
                        },
                    ))
                })?;
                for (sym, dto) in rows.flatten() {
                    if let Some(cut) = as_of_clean
                        && !valuation_row_visible_as_of(
                            &dto.period,
                            dto.content_date.as_deref(),
                            None,
                            None,
                            None,
                            cut,
                        )
                    {
                        continue;
                    }
                    let (fy, fq) = parse_fiscal_period_year_quarter(&dto.period).unwrap_or((0, 0));
                    let obs_tie = dto.content_date.clone().unwrap_or_default();
                    candidates.push((sym, fy, period_end_sort_slot(fq), obs_tie, dto));
                }
            }
        }

        candidates.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| b.1.cmp(&a.1))
                .then_with(|| b.2.cmp(&a.2))
                .then_with(|| b.3.cmp(&a.3))
        });
        let mut map = HashMap::new();
        for (sym, _fy, _fq, _obs, dto) in candidates {
            map.entry(sym).or_insert(dto);
        }

        if let Some(sc) = shared_conn.as_ref()
            && table_exists(sc, "qmv_symbol_ratios")?
        {
            let mut stmt = sc.prepare("SELECT DISTINCT symbol FROM qmv_symbol_ratios")?;
            let syms: Vec<String> = stmt
                .query_map([], |r| r.get::<_, String>(0))?
                .flatten()
                .collect();
            for raw_sym in syms {
                let sym_up = raw_sym.trim().to_ascii_uppercase();
                if sym_up.is_empty() || map.contains_key(&sym_up) {
                    continue;
                }
                if let Ok(vals) = load_dn01_valuations_from_shared(sc, &sym_up, as_of_clean)
                    && let Some(first) = vals.into_iter().next()
                {
                    map.insert(sym_up, first);
                }
            }
        }
        Ok(map)
    }

    /// Bulk-reads the latest authentic `qmv_real` Blackbox (`technical_metrics`) snapshot per symbol
    /// (read-only, with `qmv-shared.sqlite` fallback for pre-2026-09-20 dates) so the Stock Screener
    /// can filter on true Yumeko TMC / DSPI / `TIENVAO_TODAY` flags.
    pub fn read_latest_qmv_screener_map(
        &self,
        as_of: Option<&str>,
    ) -> BridgeResult<HashMap<String, QmvScreenerSnapshotDto>> {
        let primary_conn = self.open_readonly_conn()?;
        let shared_conn = self.open_readonly_qmv_shared_conn()?;
        let as_of_clean = as_of
            .map(str::trim)
            .filter(|s| s.len() == 10 && NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok());

        for conn in [primary_conn.as_ref(), shared_conn.as_ref()]
            .into_iter()
            .flatten()
        {
            if !table_exists(conn, "qmv_compact_rows")? {
                continue;
            }
            let latest_date: Option<String> = if let Some(cut) = as_of_clean {
                conn.query_row(
                    "SELECT MAX(content_date) FROM qmv_compact_rows
                     WHERE family = 'technical_metrics' AND content_date IS NOT NULL AND content_date <= ?1",
                    params![cut],
                    |r| r.get(0),
                )
                .ok()
                .flatten()
            } else {
                conn.query_row(
                    "SELECT MAX(content_date) FROM qmv_compact_rows
                     WHERE family = 'technical_metrics' AND content_date IS NOT NULL",
                    [],
                    |r| r.get(0),
                )
                .ok()
                .flatten()
            };
            let Some(target_date) = latest_date else {
                continue;
            };
            let schemas = load_all_compact_schemas(conn)?;
            let rows = query_decoded_qmv_rows(
                conn,
                &schemas,
                "technical_metrics",
                None,
                Some(&target_date),
                2_000,
            )?;
            let mut map = HashMap::new();
            for row in rows {
                if row.content_date.as_deref() != Some(target_date.as_str()) {
                    continue;
                }
                let Some(entity) = row
                    .entity
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    continue;
                };
                let sym = entity.to_ascii_uppercase();
                map.entry(sym.clone())
                    .or_insert_with(|| QmvScreenerSnapshotDto {
                        symbol: sym,
                        content_date: target_date.clone(),
                        tmc: val_f64(&row.values, "TMC"),
                        dspi: val_f64(&row.values, "DSPI"),
                        trading_score: val_f64(&row.values, "TradingScore"),
                        money_in_today: val_truthy(&row.values, "TIENVAO_TODAY"),
                        reversal_up_t_plus: val_truthy(&row.values, "TIEN_DAO_CHIEU_TANG_T_PLUS"),
                        price_trend: val_str(&row.values, "PriceTrend"),
                    });
            }
            if !map.is_empty() {
                return Ok(map);
            }
        }
        Ok(HashMap::new())
    }

    /// Loads DNSE `price_get_history` OHLCV bars from Yumeko's `dnse_mcp_observations` with
    /// F02 SHA-256 verification, PIT `as_of` clipping, and `kVND -> VND` Scale Guard normalization.
    pub fn load_dnse_ohlcv_series(
        &self,
        ticker_or_symbol: &str,
        as_of: Option<&str>,
    ) -> BridgeResult<Option<DnseLoadedSeries>> {
        let sym = strip_exchange_prefix(ticker_or_symbol);
        let cutoff_date = as_of
            .map(str::trim)
            .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok());

        let Some(conn) = self.open_readonly_conn()? else {
            return Ok(None);
        };
        if !table_exists(&conn, "dnse_mcp_observations")? {
            return Ok(None);
        }

        let mut stmt = conn.prepare(
            "SELECT observation_id, as_of, response_json, raw_sha256, stored_at
             FROM dnse_mcp_observations
             WHERE tool_name = 'price_get_history' AND UPPER(symbol) = ?1
             ORDER BY stored_at DESC LIMIT 5",
        )?;
        let rows = stmt.query_map(params![&sym], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })?;

        for row_res in rows {
            let (_obs_id, obs_as_of, resp_json, expected_sha, stored_at) = row_res?;
            let Ok(parsed) = serde_json::from_str::<Value>(&resp_json) else {
                continue;
            };
            let canonical_sha = canonical_sha256_value(&parsed);
            let raw_sha = sha256_str_hex(&resp_json);
            let sha_ok = expected_sha.eq_ignore_ascii_case(&canonical_sha)
                || expected_sha.eq_ignore_ascii_case(&raw_sha);
            if !sha_ok {
                continue;
            }

            let Some(data) = parsed.get("data").and_then(Value::as_object) else {
                continue;
            };
            let ts_arr = data.get("t").and_then(Value::as_array);
            let o_arr = data.get("o").and_then(Value::as_array);
            let h_arr = data.get("h").and_then(Value::as_array);
            let l_arr = data.get("l").and_then(Value::as_array);
            let c_arr = data.get("c").and_then(Value::as_array);
            let v_arr = data.get("v").and_then(Value::as_array);
            let (Some(ts), Some(os), Some(hs), Some(ls), Some(cs), Some(vs)) =
                (ts_arr, o_arr, h_arr, l_arr, c_arr, v_arr)
            else {
                continue;
            };
            let n = ts
                .len()
                .min(os.len())
                .min(hs.len())
                .min(ls.len())
                .min(cs.len())
                .min(vs.len());
            if n == 0 {
                continue;
            }

            let raw_unit = parsed.get("unit").and_then(Value::as_str);
            let (price_unit, price_scale) = parse_provider_price_unit(raw_unit, &sym);
            let basis = match parsed
                .get("price_basis")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str()
            {
                "unadjusted" | "raw" => Basis::UnadjustedClose,
                _ => Basis::AdjustedClose,
            };

            let mut by_date: BTreeMap<NaiveDate, CandleBarV1> = BTreeMap::new();
            for i in 0..n {
                let Some(t_sec) = ts[i].as_i64() else {
                    continue;
                };
                let (Some(o), Some(h), Some(l), Some(c), Some(v)) = (
                    os[i].as_f64(),
                    hs[i].as_f64(),
                    ls[i].as_f64(),
                    cs[i].as_f64(),
                    vs[i].as_f64(),
                ) else {
                    continue;
                };
                if !(o.is_finite()
                    && h.is_finite()
                    && l.is_finite()
                    && c.is_finite()
                    && v.is_finite())
                    || h < l
                    || v < 0.0
                {
                    continue;
                }
                let Some(dt_utc) = Utc.timestamp_opt(t_sec, 0).single() else {
                    continue;
                };
                // Convert to ICT (UTC+7) trading date so daily bar dates align cleanly with VN sessions.
                let ict_dt = dt_utc + chrono::Duration::hours(7);
                let bar_date = ict_dt.date_naive();
                if let Some(cut) = cutoff_date
                    && bar_date > cut
                {
                    continue;
                }
                let hi = h.max(o).max(c);
                let lo = l.min(o).min(c);
                by_date.insert(
                    bar_date,
                    CandleBarV1 {
                        bar_date,
                        timestamp_utc: None,
                        open: o,
                        high: hi,
                        low: lo,
                        close: c,
                        volume: v,
                        value_traded: None,
                    },
                );
            }
            if by_date.is_empty() {
                continue;
            }
            let bars: Vec<CandleBarV1> = by_date.into_values().collect();
            let effective_as_of = cutoff_date.unwrap_or_else(|| bars.last().unwrap().bar_date);

            // F02 PIT check: if observation was captured strictly after requested `as_of` date, tag `Retrospective`.
            let captured_date = DateTime::parse_from_rfc3339(&stored_at)
                .ok()
                .map(|dt| (dt.with_timezone(&Utc) + chrono::Duration::hours(7)).date_naive());
            let historical_mode = match (cutoff_date, captured_date) {
                (Some(cut), Some(cap)) if cap > cut => HistoricalMode::Retrospective,
                _ => HistoricalMode::PointInTime,
            };

            let contract_series = CandleSeriesV1 {
                schema_version: SUMI_CONTRACT_VERSION_V1.to_owned(),
                symbol: sym.clone(),
                timeframe: TimeframeV1::Daily1d,
                price_unit,
                price_scale,
                basis,
                historical_mode,
                source_provider: parsed
                    .get("provider")
                    .and_then(Value::as_str)
                    .unwrap_or("dnse_real")
                    .to_owned(),
                source_sha256: expected_sha,
                as_of: effective_as_of,
                bars,
            };
            let sumi_bars = candle_series_v1_to_sumi_bars(&contract_series)?;
            return Ok(Some(DnseLoadedSeries {
                contract_series,
                sumi_bars,
                sha256_verified: true,
                historical_mode,
                observation_as_of: obs_as_of,
            }));
        }

        Ok(None)
    }

    /// Verifies a `yumeko research export` directory (9 PIT tables + `manifest.json` SHA-256).
    pub fn verify_research_export_dir(dir: &Path) -> BridgeResult<ResearchExportVerificationDto> {
        let manifest_path = dir.join("manifest.json");
        if !manifest_path.is_file() {
            return Ok(ResearchExportVerificationDto {
                export_dir: dir.display().to_string(),
                manifest_found: false,
                verified_files: 0,
                failed_files: vec!["manifest.json không tồn tại".to_owned()],
                as_of: None,
                valid: false,
            });
        }
        let raw = fs::read_to_string(&manifest_path)?;
        let manifest: Value = serde_json::from_str(&raw)?;
        let as_of = manifest
            .get("as_of")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);

        let mut verified = 0usize;
        let mut failed = Vec::new();
        if let Some(files) = manifest
            .get("files")
            .or_else(|| manifest.get("tables"))
            .and_then(Value::as_array)
        {
            for item in files {
                let rel = item
                    .get("path")
                    .or_else(|| item.get("file"))
                    .or_else(|| item.get("filename"))
                    .and_then(Value::as_str);
                let expected_sha = item
                    .get("sha256")
                    .or_else(|| item.get("sha256_hex"))
                    .and_then(Value::as_str);
                if let (Some(r), Some(exp)) = (rel, expected_sha) {
                    let target = dir.join(r);
                    if !target.is_file() {
                        failed.push(format!("{r}: missing"));
                        continue;
                    }
                    let bytes = fs::read(&target)?;
                    let actual = hex::encode(sha2::Sha256::digest(&bytes));
                    if actual.eq_ignore_ascii_case(exp) {
                        verified += 1;
                    } else {
                        failed.push(format!("{r}: sha256 mismatch"));
                    }
                }
            }
        }
        let valid = failed.is_empty() && verified > 0;
        Ok(ResearchExportVerificationDto {
            export_dir: dir.display().to_string(),
            manifest_found: true,
            verified_files: verified,
            failed_files: failed,
            as_of,
            valid,
        })
    }
}

// ============================================================================
// Private SQLite Read-Only Helpers
// ============================================================================

fn table_exists(conn: &Connection, table_name: &str) -> BridgeResult<bool> {
    let exists: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
        params![table_name],
        |r| r.get(0),
    )?;
    Ok(exists > 0)
}

fn count_query(conn: &Connection, table: &str, sql: &str) -> BridgeResult<usize> {
    if !table_exists(conn, table)? {
        return Ok(0);
    }
    let cnt: i64 = conn.query_row(sql, [], |r| r.get(0))?;
    Ok(cnt.max(0) as usize)
}

fn count_distinct_qmv_entities(conn: &Connection, family: &str) -> BridgeResult<usize> {
    if !table_exists(conn, "qmv_compact_rows")? {
        return Ok(0);
    }
    let cnt: i64 = conn.query_row(
        "SELECT COUNT(DISTINCT UPPER(entity)) FROM qmv_compact_rows
         WHERE family = ?1 AND entity IS NOT NULL AND TRIM(entity) <> ''",
        params![family],
        |r| r.get(0),
    )?;
    Ok(cnt.max(0) as usize)
}

fn load_all_compact_schemas(conn: &Connection) -> BridgeResult<HashMap<String, CompactSchemaWire>> {
    let mut map = HashMap::new();
    if !table_exists(conn, "qmv_compact_schemas")? {
        return Ok(map);
    }
    let mut stmt = conn.prepare("SELECT id, body FROM qmv_compact_schemas")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    for row in rows.flatten() {
        if let Ok(parsed) = serde_json::from_str::<CompactSchemaWire>(&row.1) {
            map.insert(row.0, parsed);
        }
    }
    Ok(map)
}

fn query_decoded_qmv_rows(
    conn: &Connection,
    schemas: &HashMap<String, CompactSchemaWire>,
    family: &str,
    entity: Option<&str>,
    as_of: Option<&str>,
    limit: usize,
) -> BridgeResult<Vec<DecodedRow>> {
    if !table_exists(conn, "qmv_compact_rows")? {
        return Ok(Vec::new());
    }
    let lim = limit.clamp(1, 2_000) as i64;
    let raw_rows: Vec<(Option<String>, Option<String>, String, String)> = match (entity, as_of) {
        (Some(ent), Some(cut)) => {
            let mut stmt = conn.prepare(
                "SELECT entity, content_date, schema_ref, body FROM qmv_compact_rows
                 WHERE family = ?1 AND UPPER(entity) = ?2
                   AND (content_date IS NULL OR content_date <= ?3)
                 ORDER BY content_date DESC, revision DESC LIMIT ?4",
            )?;
            let mut out = Vec::new();
            let iter = stmt
                .query_map(params![family, ent.to_ascii_uppercase(), cut, lim], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                })?;
            for item in iter.flatten() {
                out.push(item);
            }
            out
        }
        (Some(ent), None) => {
            let mut stmt = conn.prepare(
                "SELECT entity, content_date, schema_ref, body FROM qmv_compact_rows
                 WHERE family = ?1 AND UPPER(entity) = ?2
                 ORDER BY content_date DESC, revision DESC LIMIT ?3",
            )?;
            let mut out = Vec::new();
            let iter = stmt.query_map(params![family, ent.to_ascii_uppercase(), lim], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?;
            for item in iter.flatten() {
                out.push(item);
            }
            out
        }
        (None, Some(cut)) => {
            let mut stmt = conn.prepare(
                "SELECT entity, content_date, schema_ref, body FROM qmv_compact_rows
                 WHERE family = ?1
                   AND (content_date IS NULL OR content_date <= ?2)
                 ORDER BY content_date DESC, revision DESC LIMIT ?3",
            )?;
            let mut out = Vec::new();
            let iter = stmt.query_map(params![family, cut, lim], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?;
            for item in iter.flatten() {
                out.push(item);
            }
            out
        }
        (None, None) => {
            let mut stmt = conn.prepare(
                "SELECT entity, content_date, schema_ref, body FROM qmv_compact_rows
                 WHERE family = ?1
                 ORDER BY content_date DESC, revision DESC LIMIT ?2",
            )?;
            let mut out = Vec::new();
            let iter = stmt.query_map(params![family, lim], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?;
            for item in iter.flatten() {
                out.push(item);
            }
            out
        }
    };

    let mut decoded = Vec::with_capacity(raw_rows.len());
    for (ent, cdate, schema_ref, body_str) in raw_rows {
        let Some(schema) = schemas.get(&schema_ref) else {
            continue;
        };
        let Ok(raw) = serde_json::from_str::<Value>(&body_str) else {
            continue;
        };
        let missing: BTreeSet<usize> = raw
            .get("missing_fields")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_u64().map(|n| n as usize))
                    .collect()
            })
            .unwrap_or_default();
        let vals = raw
            .get("values")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut map = BTreeMap::new();
        for (idx, fname) in schema.fields.iter().enumerate() {
            if missing.contains(&idx) {
                continue;
            }
            if let Some(v) = vals.get(idx) {
                map.insert(fname.clone(), v.clone());
            }
        }
        decoded.push(DecodedRow {
            content_date: cdate.or_else(|| {
                raw.get("content_date")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
            }),
            entity: ent.or_else(|| {
                raw.get("entity")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
            }),
            values: map,
        });
    }
    Ok(decoded)
}

fn load_vm01_market_context(
    conn: &Connection,
    schemas: &HashMap<String, CompactSchemaWire>,
    as_of: Option<&str>,
) -> BridgeResult<Vm01MarketContextDto> {
    let sent_rows =
        query_decoded_qmv_rows(conn, schemas, "market_sentiment_current", None, as_of, 1)?;
    let market_sentiment = sent_rows.first().and_then(|r| val_f64(&r.values, "Value"));
    let mut effective_as_of = sent_rows.first().and_then(|r| r.content_date.clone());

    let bb_rows = query_decoded_qmv_rows(
        conn,
        schemas,
        "bbmarket_v2_horizons_current",
        None,
        as_of,
        10,
    )?;
    let bb_pick = bb_rows
        .iter()
        .find(|r| {
            r.entity.as_deref().is_some_and(|e| {
                e.eq_ignore_ascii_case("VNINDEX") || e == "0000" || e.contains("MARKET")
            })
        })
        .or_else(|| bb_rows.first());
    let mut market_bbm_05 = bb_pick.and_then(|r| val_f64(&r.values, "BBM05"));
    let mut market_bbm_20 = bb_pick.and_then(|r| val_f64(&r.values, "BBM20"));
    let mut market_bbmz_05 = bb_pick.and_then(|r| val_f64(&r.values, "BBMZ05"));
    let mut market_bbmz_20 = bb_pick.and_then(|r| val_f64(&r.values, "BBMZ20"));

    // Fallback to `market_index` (`entity IS NULL, ICB_2 = 'VNINDEX'`) for historical `qmv-shared.sqlite` sessions (`2025-12-10 .. 2026-09-20`)
    if market_bbm_20.is_none() {
        let mkt_idx = query_decoded_qmv_rows(conn, schemas, "market_index", None, as_of, 40)?;
        for r in &mkt_idx {
            if r.entity.as_deref().is_some_and(|e| !e.trim().is_empty()) {
                continue;
            }
            if !val_str(&r.values, "ICB_2").is_some_and(|s| s.eq_ignore_ascii_case("VNINDEX")) {
                continue;
            }
            if effective_as_of.is_none() {
                effective_as_of = r.content_date.clone();
            }
            if market_bbm_05.is_none() {
                market_bbm_05 = val_f64(&r.values, "BBM05");
            }
            if market_bbm_20.is_none() {
                market_bbm_20 = val_f64(&r.values, "BBM20");
            }
            if market_bbmz_05.is_none() {
                market_bbmz_05 = val_f64(&r.values, "BBMZ05");
            }
            if market_bbmz_20.is_none() {
                market_bbmz_20 = val_f64(&r.values, "BBMZ20");
            }
            if market_bbm_20.is_some() {
                break;
            }
        }
    }

    let ff_rows =
        query_decoded_qmv_rows(conn, schemas, "market_foreign_flow_current", None, as_of, 1)?;
    let market_foreign_net_value = ff_rows.first().and_then(|r| {
        match (
            val_f64(&r.values, "BuyValue"),
            val_f64(&r.values, "SellValue"),
        ) {
            (Some(b), Some(s)) => Some(b - s),
            _ => val_f64(&r.values, "TotalValue"),
        }
    });

    // Sector breadth from latest `valuation_report_current`
    let sector_rows =
        query_decoded_qmv_rows(conn, schemas, "valuation_report_current", None, as_of, 40)?;
    let latest_sec_date = sector_rows.first().and_then(|r| r.content_date.clone());
    let mut seen_icb = BTreeSet::new();
    let mut top_sectors = Vec::new();
    for r in sector_rows {
        if latest_sec_date.is_some() && r.content_date != latest_sec_date {
            continue;
        }
        let code = val_str(&r.values, "ICB2Code").unwrap_or_default();
        let name = val_str(&r.values, "ICB2Name").unwrap_or_default();
        if name.is_empty() || !seen_icb.insert(code.clone()) {
            continue;
        }
        top_sectors.push(SectorBreadthSnapshotDto {
            icb2_code: code,
            icb2_name: name,
            change_pct: val_f64(&r.values, "PhanTramTangDiem"),
            advancers: val_i64(&r.values, "TongCoPhieuTang"),
            decliners: val_i64(&r.values, "TongCoPhieuGiam"),
            unchanged: val_i64(&r.values, "TongCoPhieuDungGia"),
            total_stocks: val_i64(&r.values, "TongCoPhieu"),
            advancing_ratio_pct: val_f64(&r.values, "TyLeCoPhieuTang"),
        });
    }
    top_sectors.sort_by(|a, b| {
        b.change_pct
            .unwrap_or(-999.0)
            .total_cmp(&a.change_pct.unwrap_or(-999.0))
    });
    top_sectors.truncate(8);

    // Macro highlights (`yr_macro_observations` strictly `release_date <= as_of`)
    let mut macro_highlights = Vec::new();
    if table_exists(conn, "yr_macro_observations")? {
        let mut seen_codes = BTreeSet::new();
        let sql = if as_of.is_some() {
            "SELECT indicator_code, period_date, release_date, value, value_text, unit, source_name
             FROM yr_macro_observations
             WHERE release_date <= ?1
             ORDER BY release_date DESC, period_date DESC LIMIT 120"
        } else {
            "SELECT indicator_code, period_date, release_date, value, value_text, unit, source_name
             FROM yr_macro_observations
             ORDER BY release_date DESC, period_date DESC LIMIT 120"
        };
        let mut stmt = conn.prepare(sql)?;
        let mut push_row = |row: MacroObservationDto| {
            if seen_codes.insert(row.indicator_code.clone()) && macro_highlights.len() < 8 {
                macro_highlights.push(row);
            }
        };
        if let Some(cut) = as_of {
            let iter = stmt.query_map(params![cut], map_macro_row)?;
            for item in iter.flatten() {
                push_row(item);
            }
        } else {
            let iter = stmt.query_map([], map_macro_row)?;
            for item in iter.flatten() {
                push_row(item);
            }
        }
    }

    Ok(Vm01MarketContextDto {
        effective_as_of,
        market_sentiment,
        market_bbm_05,
        market_bbm_20,
        market_bbmz_05,
        market_bbmz_20,
        market_foreign_net_value,
        top_sectors,
        macro_highlights,
    })
}

fn map_macro_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<MacroObservationDto> {
    Ok(MacroObservationDto {
        indicator_code: r.get(0)?,
        period_date: r.get(1)?,
        release_date: r.get(2)?,
        value: r.get(3)?,
        value_text: r.get(4)?,
        unit: r.get(5)?,
        source_name: r.get(6)?,
    })
}

fn load_hp01_stock_blackbox(
    conn: &Connection,
    schemas: &HashMap<String, CompactSchemaWire>,
    sym: &str,
    as_of: Option<&str>,
) -> BridgeResult<Option<QmvStockBlackboxSnapshotDto>> {
    let tech_rows =
        query_decoded_qmv_rows(conn, schemas, "technical_metrics", Some(sym), as_of, 1)?;
    let Some(row) = tech_rows.into_iter().next() else {
        return Ok(None);
    };

    let unit = if crate::contract::is_index_or_futures_symbol(sym) {
        QuantityUnit::Points
    } else {
        QuantityUnit::ThousandVnd
    };
    let close_kvnd = val_f64(&row.values, "Close");
    let sl_kvnd = val_f64(&row.values, "StopLoss").filter(|v| *v > 0.0);
    let tp1_kvnd = val_f64(&row.values, "TargetPrice1").filter(|v| *v > 0.0);
    let tp2_kvnd = val_f64(&row.values, "TargetPrice2").filter(|v| *v > 0.0);

    let mut active_flags = Vec::new();
    for (field, label) in [
        ("TIENVAO_TODAY", "Tiền vào hôm nay"),
        ("TIENVAO_2PHIEN", "Tiền vào 2 phiên"),
        ("TIENVAO_3PHIEN", "Tiền vào 3 phiên"),
        ("TIEN_DAO_CHIEU_TANG_T_PLUS", "Đảo chiều tăng T+"),
        ("TIEN_DAO_CHIEU_TANG", "Đảo chiều tăng Sóng"),
        ("TIENRA_TODAY", "Tiền ra hôm nay"),
        ("TIEN_DAO_CHIEU_GIAM", "Đảo chiều giảm"),
        ("DSPIKhoe", "DSPI Khỏe"),
        ("DSPIDuytri", "DSPI Duy trì"),
        ("DSPIBaohoa", "DSPI Bão hòa"),
        ("Spring", "VSA Spring"),
        ("Upthrust", "VSA Upthrust"),
        ("DemandUp", "Cầu tăng"),
        ("SupplyUp", "Cung tăng"),
        ("NewHigh", "Đỉnh mới"),
        ("IchimokusystemBuy", "Ichimoku Mua"),
        ("IchimokusystemSell", "Ichimoku Bán"),
        ("RegularDivergeBuy", "Phân kỳ dương"),
        ("RegularDivergeSell", "Phân kỳ âm"),
    ] {
        if val_truthy(&row.values, field) {
            active_flags.push(label.to_owned());
        }
    }

    // Enrich with `trading_ideas`, `division_current`, and `qmv60_membership`
    let ideas = query_decoded_qmv_rows(conn, schemas, "trading_ideas", Some(sym), as_of, 1)?;
    let qmv_rating = ideas.first().and_then(|r| val_str(&r.values, "qmv_rating"));
    let trading_suitability = ideas
        .first()
        .and_then(|r| val_str(&r.values, "trading_suitability"));

    let divs = query_decoded_qmv_rows(conn, schemas, "division_current", Some(sym), as_of, 1)?;
    let division_allocation_group = divs
        .first()
        .and_then(|r| val_str(&r.values, "allocation_group"));
    let division_money_flow_label = divs
        .first()
        .and_then(|r| val_str(&r.values, "money_flow_group_1_label"));

    let qmv60 = query_decoded_qmv_rows(conn, schemas, "qmv60_membership", Some(sym), as_of, 1)?;

    Ok(Some(QmvStockBlackboxSnapshotDto {
        content_date: row.content_date.unwrap_or_default(),
        source_provenance: "qmv_real".to_owned(),
        is_provider_proprietary: true,
        close_vnd: close_kvnd.map(|v| normalize_price_to_sumi_vnd(v, unit, sym)),
        close_kvnd,
        tmc: val_f64(&row.values, "TMC"),
        tma20: val_f64(&row.values, "TMA20"),
        tma50: val_f64(&row.values, "TMA50"),
        dspi: val_f64(&row.values, "DSPI"),
        dspi_ma5: val_f64(&row.values, "DSPIMA5"),
        dspi_ma20: val_f64(&row.values, "DSPIMA20"),
        mpicp_all: val_f64(&row.values, "MPICPALL"),
        mpicp_z: val_f64(&row.values, "MPICPZ"),
        dm: val_f64(&row.values, "DM"),
        ds: val_f64(&row.values, "DS"),
        trading_score: val_f64(&row.values, "TradingScore"),
        price_trend: val_str(&row.values, "PriceTrend"),
        stop_loss_vnd: sl_kvnd.map(|v| normalize_price_to_sumi_vnd(v, unit, sym)),
        target_price_1_vnd: tp1_kvnd.map(|v| normalize_price_to_sumi_vnd(v, unit, sym)),
        target_price_2_vnd: tp2_kvnd.map(|v| normalize_price_to_sumi_vnd(v, unit, sym)),
        money_in_today: val_truthy(&row.values, "TIENVAO_TODAY"),
        money_in_2_sessions: val_truthy(&row.values, "TIENVAO_2PHIEN"),
        money_in_3_sessions: val_truthy(&row.values, "TIENVAO_3PHIEN"),
        reversal_up_t_plus: val_truthy(&row.values, "TIEN_DAO_CHIEU_TANG_T_PLUS"),
        reversal_up_swing: val_truthy(&row.values, "TIEN_DAO_CHIEU_TANG"),
        active_flags,
        qmv_rating,
        trading_suitability,
        division_allocation_group,
        division_money_flow_label,
        in_qmv60: !qmv60.is_empty(),
    }))
}

fn parse_fiscal_period_year_quarter(period: &str) -> Option<(i32, i32)> {
    let clean = period.trim().to_ascii_uppercase();
    if clean.is_empty() {
        return None;
    }
    if let Some(rest) = clean.strip_prefix('Q') {
        let mut chars = rest.chars();
        if let Some(q_ch) = chars.next()
            && ('1'..='4').contains(&q_ch)
        {
            let q = (q_ch as u8 - b'0') as i32;
            let tail = chars.as_str().trim_start_matches(['/', '-', ' ', '_', '.']);
            if tail.len() >= 4
                && let Ok(yr) = tail[..4].parse::<i32>()
                && (1990..=2100).contains(&yr)
            {
                return Some((yr, q));
            }
        }
    }
    if clean.len() >= 4
        && let Ok(yr) = clean[..4].parse::<i32>()
        && (1990..=2100).contains(&yr)
    {
        let tail = clean[4..].trim_start_matches(['/', '-', ' ', '_', '.']);
        if tail.is_empty() {
            return Some((yr, 0));
        }
        if let Some(q_tail) = tail.strip_prefix('Q')
            && let Some(q_ch) = q_tail.chars().next()
            && ('1'..='4').contains(&q_ch)
        {
            return Some((yr, (q_ch as u8 - b'0') as i32));
        }
        return Some((yr, 0));
    }
    for prefix in ["FY", "YEAR", "NAM", "NĂM"] {
        if let Some(rest) = clean.strip_prefix(prefix) {
            let tail = rest.trim_start_matches(['/', '-', ' ', '_', '.']);
            if tail.len() >= 4
                && let Ok(yr) = tail[..4].parse::<i32>()
                && (1990..=2100).contains(&yr)
            {
                return Some((yr, 0));
            }
        }
    }
    None
}

fn fiscal_period_end_date(year: i32, quarter: i32) -> String {
    match quarter {
        1 => format!("{year:04}-03-31"),
        2 => format!("{year:04}-06-30"),
        3 => format!("{year:04}-09-30"),
        _ => format!("{year:04}-12-31"),
    }
}

fn fiscal_period_conservative_release_date(year: i32, quarter: i32) -> String {
    if quarter == 0 {
        // Statutory audited annual financial statement deadline in Vietnam (`Circular 96/2020/TT-BTC`: `+90d` = `YYYY+1-03-31`).
        return format!("{:04}-03-31", year + 1);
    }
    let pe = fiscal_period_end_date(year, quarter);
    let lag_days = if quarter == 2 { 60 } else { 45 };
    if let Ok(d) = NaiveDate::parse_from_str(&pe, "%Y-%m-%d")
        && let Some(lagged) = d.checked_add_days(chrono::Days::new(lag_days))
    {
        return lagged.format("%Y-%m-%d").to_string();
    }
    pe
}

#[inline]
const fn period_end_sort_slot(fq: i32) -> i32 {
    if fq == 0 { 5 } else { fq }
}

fn load_dn01_valuations_from_shared(
    conn: &Connection,
    sym: &str,
    as_of: Option<&str>,
) -> BridgeResult<Vec<ValuationQuarterDto>> {
    if !table_exists(conn, "qmv_symbol_ratios")? {
        return Ok(Vec::new());
    }
    let sym_up = sym.trim().to_ascii_uppercase();
    let as_of_clean = as_of
        .map(str::trim)
        .filter(|s| s.len() == 10 && NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok());

    let mut stmt =
        conn.prepare("SELECT period, metric_name, value FROM qmv_symbol_ratios WHERE symbol = ?1")?;
    let mut by_period: HashMap<String, BTreeMap<String, f64>> = HashMap::new();
    let iter = stmt.query_map(params![&sym_up], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<f64>>(2)?,
        ))
    })?;
    for (p, mname, val_opt) in iter.flatten() {
        if let Some(v) = val_opt.filter(|x| x.is_finite()) {
            by_period.entry(p).or_default().insert(mname, v);
        }
    }

    let mut candidates: Vec<(i32, i32, ValuationQuarterDto)> = Vec::new();
    for (period, m) in by_period {
        let Some((fy, fq)) = parse_fiscal_period_year_quarter(&period) else {
            continue;
        };
        if let Some(cut) = as_of_clean
            && !valuation_row_visible_as_of(&period, None, Some(fy), Some(fq), None, cut)
        {
            continue;
        }
        let roe = m
            .get("ROE bình quân 4 quý gần nhất")
            .copied()
            .filter(|v| *v != 0.0)
            .or_else(|| {
                m.get("Tỷ suất lợi nhuận trên vốn chủ sở hữu bình quân (ROEA)")
                    .copied()
                    .filter(|v| *v != 0.0)
            });
        let roa = m
            .get("ROA bình quân 4 quý gần nhất")
            .copied()
            .filter(|v| *v != 0.0)
            .or_else(|| {
                m.get("Tỷ suất sinh lợi trên tổng tài sản bình quân (ROAA)")
                    .copied()
                    .filter(|v| *v != 0.0)
            });
        candidates.push((
            fy,
            period_end_sort_slot(fq),
            ValuationQuarterDto {
                period,
                content_date: None,
                source_family: "qmv_shared_ratios".to_owned(),
                pe: m
                    .get("Chỉ số giá thị trường trên thu nhập (P/E)")
                    .copied(),
                pb: m
                    .get("Chỉ số giá thị trường trên giá trị sổ sách (P/B)")
                    .copied(),
                ps: m
                    .get("Chỉ số giá thị trường trên doanh thu thuần (P/S)")
                    .copied(),
                ev_ebitda: m
                    .get("Giá trị doanh nghiệp trên lợi nhuận trước thuế, khấu hao và lãi vay (EV/EBITDA)")
                    .copied(),
                eps: m
                    .get("Thu nhập trên mỗi cổ phần của 4 quý gần nhất (EPS)")
                    .copied(),
                bvps: m
                    .get("Giá trị sổ sách của cổ phiếu (BVPS)")
                    .copied(),
                roe,
                roa,
                debt_to_equity: m.get("Tỷ số Nợ trên Vốn chủ sở hữu").copied(),
            },
        ));
    }
    candidates.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    Ok(candidates.into_iter().take(8).map(|(_, _, d)| d).collect())
}

fn compute_valuation_pit_metadata(
    period: &str,
    content_date: Option<&str>,
) -> (Option<i32>, Option<i32>, Option<String>) {
    let parsed_pq = parse_fiscal_period_year_quarter(period);
    let fy = parsed_pq.map(|(y, _)| y);
    let fq = parsed_pq.map(|(_, q)| q);
    let valid_cd = content_date
        .map(str::trim)
        .filter(|s| s.len() >= 10 && NaiveDate::parse_from_str(&s[..10], "%Y-%m-%d").is_ok())
        .map(|s| s[..10].to_owned());
    let period_end = parsed_pq.map(|(y, q)| fiscal_period_end_date(y, q));
    let conservative_lagged = parsed_pq.map(|(y, q)| fiscal_period_conservative_release_date(y, q));
    let observed = match (valid_cd, period_end, conservative_lagged) {
        (Some(cd), Some(pe), _) => Some(if cd >= pe { cd } else { pe }),
        (Some(cd), None, _) => Some(cd),
        (None, _, Some(lagged)) => Some(lagged),
        (None, _, None) => None,
    };
    (fy, fq, observed)
}

fn valuation_row_visible_as_of(
    period: &str,
    content_date: Option<&str>,
    fiscal_year: Option<i32>,
    fiscal_quarter: Option<i32>,
    observed_as_of: Option<&str>,
    cut: &str,
) -> bool {
    let (def_fy, def_fq, def_obs) = compute_valuation_pit_metadata(period, content_date);
    let fy = fiscal_year.or(def_fy);
    let fq = fiscal_quarter.or(def_fq);
    if let (Some(y), Some(q)) = (fy, fq) {
        let pe = fiscal_period_end_date(y, q);
        if pe.as_str() > cut {
            return false;
        }
    }
    let col_obs = observed_as_of
        .map(str::trim)
        .filter(|s| s.len() >= 10 && NaiveDate::parse_from_str(&s[..10], "%Y-%m-%d").is_ok())
        .map(|s| s[..10].to_owned());
    let effective_obs = match (col_obs, def_obs) {
        (Some(co), Some(do_str)) => Some(if co >= do_str { co } else { do_str }),
        (Some(co), None) => Some(co),
        (None, Some(do_str)) => Some(do_str),
        (None, None) => None,
    };
    match effective_obs {
        Some(obs) => obs.as_str() <= cut,
        None => false,
    }
}

fn load_dn01_valuations(
    conn: &Connection,
    sym: &str,
    as_of: Option<&str>,
) -> BridgeResult<Vec<ValuationQuarterDto>> {
    if !table_exists(conn, "symbol_valuation_snapshots")? {
        return Ok(Vec::new());
    }
    let as_of_clean = as_of
        .map(str::trim)
        .filter(|s| s.len() == 10 && NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok());
    let has_pit_cols = table_has_column(conn, "symbol_valuation_snapshots", "observed_as_of")
        && table_has_column(conn, "symbol_valuation_snapshots", "fiscal_year")
        && table_has_column(conn, "symbol_valuation_snapshots", "fiscal_quarter");

    let mut candidates: Vec<(i32, i32, String, ValuationQuarterDto)> = Vec::new();
    if has_pit_cols {
        let sql = if as_of_clean.is_some() {
            "SELECT period, content_date, source_family, pe, pb, ps, ev_ebitda, eps, bvps, roe, roa, debt_to_equity,
                    fiscal_year, fiscal_quarter, observed_as_of
             FROM symbol_valuation_snapshots
             WHERE UPPER(symbol) = ?1
               AND observed_as_of IS NOT NULL AND TRIM(observed_as_of) <> '' AND substr(TRIM(observed_as_of), 1, 10) <= ?2
             ORDER BY COALESCE(fiscal_year, 0) DESC, COALESCE(fiscal_quarter, 0) DESC, COALESCE(observed_as_of, '') DESC"
        } else {
            "SELECT period, content_date, source_family, pe, pb, ps, ev_ebitda, eps, bvps, roe, roa, debt_to_equity,
                    fiscal_year, fiscal_quarter, observed_as_of
             FROM symbol_valuation_snapshots
             WHERE UPPER(symbol) = ?1
             ORDER BY COALESCE(fiscal_year, 0) DESC, COALESCE(fiscal_quarter, 0) DESC, COALESCE(observed_as_of, '') DESC"
        };
        let mut stmt = conn.prepare(sql)?;
        let map_val = |r: &rusqlite::Row<'_>| {
            Ok((
                ValuationQuarterDto {
                    period: r.get(0)?,
                    content_date: r.get(1)?,
                    source_family: r.get(2)?,
                    pe: r.get(3)?,
                    pb: r.get(4)?,
                    ps: r.get(5)?,
                    ev_ebitda: r.get(6)?,
                    eps: r.get(7)?,
                    bvps: r.get(8)?,
                    roe: r.get(9)?,
                    roa: r.get(10)?,
                    debt_to_equity: r.get(11)?,
                },
                r.get::<_, Option<i32>>(12)?,
                r.get::<_, Option<i32>>(13)?,
                r.get::<_, Option<String>>(14)?,
            ))
        };
        let collected: Vec<_> = if let Some(cut) = as_of_clean {
            stmt.query_map(params![sym, cut], map_val)?
                .flatten()
                .collect()
        } else {
            stmt.query_map(params![sym], map_val)?.flatten().collect()
        };
        for (dto, fy_col, fq_col, obs_col) in collected {
            if let Some(cut) = as_of_clean
                && !valuation_row_visible_as_of(
                    &dto.period,
                    dto.content_date.as_deref(),
                    fy_col,
                    fq_col,
                    obs_col.as_deref(),
                    cut,
                )
            {
                continue;
            }
            let (fy, fq) = fy_col
                .zip(fq_col)
                .or_else(|| parse_fiscal_period_year_quarter(&dto.period))
                .unwrap_or((0, 0));
            let obs_tie = obs_col
                .or_else(|| dto.content_date.clone())
                .unwrap_or_default();
            candidates.push((fy, period_end_sort_slot(fq), obs_tie, dto));
        }
    } else {
        let mut stmt = conn.prepare(
            "SELECT period, content_date, source_family, pe, pb, ps, ev_ebitda, eps, bvps, roe, roa, debt_to_equity
             FROM symbol_valuation_snapshots
             WHERE UPPER(symbol) = ?1",
        )?;
        let rows = stmt.query_map(params![sym], |r| {
            Ok(ValuationQuarterDto {
                period: r.get(0)?,
                content_date: r.get(1)?,
                source_family: r.get(2)?,
                pe: r.get(3)?,
                pb: r.get(4)?,
                ps: r.get(5)?,
                ev_ebitda: r.get(6)?,
                eps: r.get(7)?,
                bvps: r.get(8)?,
                roe: r.get(9)?,
                roa: r.get(10)?,
                debt_to_equity: r.get(11)?,
            })
        })?;
        for dto in rows.flatten() {
            if let Some(cut) = as_of_clean
                && !valuation_row_visible_as_of(
                    &dto.period,
                    dto.content_date.as_deref(),
                    None,
                    None,
                    None,
                    cut,
                )
            {
                continue;
            }
            let (fy, fq) = parse_fiscal_period_year_quarter(&dto.period).unwrap_or((0, 0));
            let obs_tie = dto.content_date.clone().unwrap_or_default();
            candidates.push((fy, period_end_sort_slot(fq), obs_tie, dto));
        }
    }

    candidates.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| b.2.cmp(&a.2))
    });
    let mut rows_out = Vec::new();
    let mut seen_periods = BTreeSet::new();
    for (_fy, _fq, _obs, item) in candidates {
        if seen_periods.insert(item.period.clone()) && rows_out.len() < 8 {
            rows_out.push(item);
        }
    }
    Ok(rows_out)
}

fn load_dm01_real_holding(
    conn: &Connection,
    sym: &str,
    as_of: Option<&str>,
) -> BridgeResult<Option<Dm01HoldingDto>> {
    if !table_exists(conn, "personal_portfolio_snapshots")? {
        return Ok(None);
    }
    let row: Option<(String, String, String, String)> = if let Some(cut) = as_of {
        conn.query_row(
            "SELECT requested_as_of, effective_as_of, portfolio_json, snapshot_sha256
             FROM personal_portfolio_snapshots
             WHERE effective_as_of <= ?1
             ORDER BY effective_as_of DESC, stored_at DESC LIMIT 1",
            params![cut],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .ok()
    } else {
        conn.query_row(
            "SELECT requested_as_of, effective_as_of, portfolio_json, snapshot_sha256
             FROM personal_portfolio_snapshots
             ORDER BY effective_as_of DESC, stored_at DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .ok()
    };

    let Some((req_as_of, eff_as_of, port_json, expected_sha)) = row else {
        return Ok(None);
    };
    let Ok(parsed) = serde_json::from_str::<Value>(&port_json) else {
        return Ok(None);
    };
    let sha_ok = expected_sha.eq_ignore_ascii_case(&canonical_sha256_value(&parsed))
        || expected_sha.eq_ignore_ascii_case(&sha256_str_hex(&port_json));

    let Some(holdings) = parsed.get("audited_holdings").and_then(Value::as_array) else {
        return Ok(None);
    };
    for h in holdings {
        let Some(h_sym) = h.get("symbol").and_then(Value::as_str) else {
            continue;
        };
        if !h_sym.trim().eq_ignore_ascii_case(sym) {
            continue;
        }
        let qty = h.get("quantity").and_then(Value::as_f64).unwrap_or(0.0);
        if qty <= 0.0 {
            continue;
        }
        return Ok(Some(Dm01HoldingDto {
            as_of: req_as_of,
            effective_as_of: eff_as_of,
            sha256_verified: sha_ok,
            quantity: qty,
            avg_cost_vnd: h.get("avg_cost").and_then(Value::as_f64).unwrap_or(0.0),
            current_price_vnd: h
                .get("current_price")
                .and_then(Value::as_f64)
                .unwrap_or(0.0),
            current_value_vnd: h
                .get("current_value")
                .and_then(Value::as_f64)
                .unwrap_or(0.0),
            unrealized_pnl_vnd: h
                .get("unrealized_pnl")
                .and_then(Value::as_f64)
                .unwrap_or(0.0),
            unrealized_pnl_pct: h
                .get("unrealized_pnl_pct")
                .and_then(Value::as_f64)
                .unwrap_or(0.0),
            weight_pct: h.get("weight_pct").and_then(Value::as_f64).unwrap_or(0.0),
            days_held: h.get("days_held").and_then(Value::as_i64),
            sector: h
                .get("sector")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned),
        }));
    }
    Ok(None)
}

fn table_has_column(conn: &Connection, table: &str, column: &str) -> bool {
    let Ok(mut stmt) = conn.prepare(&format!("PRAGMA table_info(\"{table}\")")) else {
        return false;
    };
    stmt.query_map([], |r| r.get::<_, String>(1))
        .ok()
        .map(|it| it.flatten().any(|c| c == column))
        .unwrap_or(false)
}

fn watchlist_kvnd_to_sumi_vnd(raw: f64, sym: &str) -> f64 {
    if !raw.is_finite() || raw <= 0.0 {
        return raw;
    }
    if crate::contract::is_index_or_futures_symbol(sym) {
        return raw;
    }
    // Yumeko stores `yr_personal_watchlist.{target_buy, invalidation_level}` in kVND (`140.0` = `140,000 VND`).
    // Guard against double-scaling if a legacy row already stored raw VND (`>= 5_000.0`).
    if raw < 5_000.0 {
        crate::contract::normalize_price_to_sumi_vnd(
            raw,
            crate::contract::QuantityUnit::ThousandVnd,
            sym,
        )
    } else {
        raw
    }
}

fn load_dm01_watchlist_entry(
    conn: &Connection,
    sym: &str,
) -> BridgeResult<Option<Dm01WatchlistEntryDto>> {
    if !table_exists(conn, "yr_personal_watchlist")? {
        return Ok(None);
    }
    let has_deleted = table_has_column(conn, "yr_personal_watchlist", "deleted_at");
    let sql = if has_deleted {
        "SELECT symbol, strategy_tag, note, target_buy, invalidation_level, updated_at
         FROM yr_personal_watchlist
         WHERE UPPER(symbol) = ?1 AND deleted_at IS NULL
         ORDER BY updated_at DESC LIMIT 1"
    } else {
        "SELECT symbol, strategy_tag, note, target_buy, invalidation_level, updated_at
         FROM yr_personal_watchlist
         WHERE UPPER(symbol) = ?1
         ORDER BY updated_at DESC LIMIT 1"
    };
    let row = conn
        .query_row(sql, params![sym], |r| {
            let target_buy: Option<f64> = r.get(3)?;
            let inv_level: Option<f64> = r.get(4)?;
            Ok(Dm01WatchlistEntryDto {
                symbol: r.get(0)?,
                strategy_tag: r.get(1)?,
                note: r.get(2)?,
                target_buy_vnd: target_buy.map(|v| watchlist_kvnd_to_sumi_vnd(v, sym)),
                invalidation_level_vnd: inv_level.map(|v| watchlist_kvnd_to_sumi_vnd(v, sym)),
                updated_at: r.get(5)?,
            })
        })
        .ok();
    Ok(row)
}

fn load_episodic_theses(
    conn: &Connection,
    sym: &str,
    as_of: Option<&str>,
) -> BridgeResult<Vec<EpisodicThesisDto>> {
    let mut out = Vec::new();

    // Primary canonical thesis ledger: Yumeko Layer 3 Bi-Temporal `yr_symbol_theses` (`ISS-34`)
    if table_exists(conn, "yr_symbol_theses")? {
        let sql = if as_of.is_some() {
            "SELECT thesis_id, as_of, role, gate_step, stance, confidence, thesis_summary
             FROM yr_symbol_theses
             WHERE UPPER(symbol) = ?1
               AND as_of <= ?2
               AND (status = 'open' OR (valid_to IS NOT NULL AND valid_to > ?2))
             ORDER BY CASE WHEN status = 'open' THEN 0 ELSE 1 END, as_of DESC, created_at DESC
             LIMIT 5"
        } else {
            "SELECT thesis_id, as_of, role, gate_step, stance, confidence, thesis_summary
             FROM yr_symbol_theses
             WHERE UPPER(symbol) = ?1
               AND status <> 'superseded'
             ORDER BY CASE WHEN status = 'open' THEN 0 ELSE 1 END, as_of DESC, created_at DESC
             LIMIT 5"
        };
        let mut stmt = conn.prepare(sql)?;
        let map_th = |r: &rusqlite::Row<'_>| -> rusqlite::Result<EpisodicThesisDto> {
            Ok(EpisodicThesisDto {
                decision_id: r.get(0)?,
                as_of: r.get(1)?,
                function_name: r.get(2)?,
                gate_step: r.get(3)?,
                stance: r.get(4)?,
                confidence: r.get(5)?,
                thesis_summary: r.get(6)?,
            })
        };
        if let Some(cut) = as_of {
            for item in stmt.query_map(params![sym, cut], map_th)?.flatten() {
                out.push(item);
            }
        } else {
            for item in stmt.query_map(params![sym], map_th)?.flatten() {
                out.push(item);
            }
        }
        if !out.is_empty() {
            return Ok(out);
        }
    }

    // Graceful legacy fallback only when `yr_symbol_theses` is absent or empty
    if !table_exists(conn, "yr_episodic_decisions")? {
        return Ok(Vec::new());
    }
    let sql = if as_of.is_some() {
        "SELECT decision_id, as_of, function_name, gate_step, stance, confidence, thesis_summary
         FROM yr_episodic_decisions
         WHERE UPPER(symbol) = ?1 AND as_of <= ?2
         ORDER BY as_of DESC, recorded_at DESC LIMIT 5"
    } else {
        "SELECT decision_id, as_of, function_name, gate_step, stance, confidence, thesis_summary
         FROM yr_episodic_decisions
         WHERE UPPER(symbol) = ?1
         ORDER BY as_of DESC, recorded_at DESC LIMIT 5"
    };
    let mut stmt = conn.prepare(sql)?;
    let map_ep = |r: &rusqlite::Row<'_>| -> rusqlite::Result<EpisodicThesisDto> {
        Ok(EpisodicThesisDto {
            decision_id: r.get(0)?,
            as_of: r.get(1)?,
            function_name: r.get(2)?,
            gate_step: r.get(3)?,
            stance: r.get(4)?,
            confidence: r.get(5)?,
            thesis_summary: r.get(6)?,
        })
    };
    if let Some(cut) = as_of {
        for item in stmt.query_map(params![sym, cut], map_ep)?.flatten() {
            out.push(item);
        }
    } else {
        for item in stmt.query_map(params![sym], map_ep)?.flatten() {
            out.push(item);
        }
    }
    Ok(out)
}

fn has_dnse_price_history(conn: &Connection, sym: &str) -> BridgeResult<bool> {
    if !table_exists(conn, "dnse_mcp_observations")? {
        return Ok(false);
    }
    let cnt: i64 = conn.query_row(
        "SELECT COUNT(*) FROM dnse_mcp_observations
         WHERE tool_name = 'price_get_history' AND UPPER(symbol) = ?1",
        params![sym],
        |r| r.get(0),
    )?;
    Ok(cnt > 0)
}

fn val_f64(map: &BTreeMap<String, Value>, key: &str) -> Option<f64> {
    let v = map.get(key)?;
    if let Some(n) = v.as_f64() {
        return n.is_finite().then_some(n);
    }
    if let Some(s) = v.as_str() {
        let clean = s.trim().replace([',', '%'], "");
        if let Ok(n) = clean.parse::<f64>()
            && n.is_finite()
        {
            return Some(n);
        }
    }
    None
}

fn val_i64(map: &BTreeMap<String, Value>, key: &str) -> Option<i64> {
    let v = map.get(key)?;
    v.as_i64().or_else(|| v.as_f64().map(|f| f.round() as i64))
}

fn val_str(map: &BTreeMap<String, Value>, key: &str) -> Option<String> {
    let v = map.get(key)?;
    match v {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_owned()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn val_truthy(map: &BTreeMap<String, Value>, key: &str) -> bool {
    let Some(v) = map.get(key) else {
        return false;
    };
    match v {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|x| x > 0.0),
        Value::String(s) => {
            let l = s.trim().to_ascii_lowercase();
            matches!(l.as_str(), "1" | "true" | "yes" | "y" | "x" | "có")
        }
        _ => false,
    }
}

fn normalize_iso_date(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.len() >= 10 {
        let prefix = &s[..10];
        if NaiveDate::parse_from_str(prefix, "%Y-%m-%d").is_ok() {
            return Some(prefix.to_owned());
        }
    }
    None
}

fn iso_date_to_utc_ms(iso: &str) -> Option<i64> {
    let d = NaiveDate::parse_from_str(iso, "%Y-%m-%d").ok()?;
    Some(d.and_hms_opt(0, 0, 0)?.and_utc().timestamp_millis())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_slate_missing_yumeko_db_degrades_gracefully_with_local_proxy() {
        let tmp = tempfile::tempdir().unwrap();
        let bridge = YumekoReadOnlyBridge::new(tmp.path().join("nonexistent.sqlite"), None);
        assert!(!bridge.is_available());

        let status = bridge.get_status().expect("status succeeds cleanly");
        assert!(!status.available);
        assert_eq!(status.qmv_technical_symbols, 0);

        let ctx = bridge
            .load_topdown_context("HOSE:FPT", Some("2026-11-25"))
            .expect("context degrades cleanly");
        assert!(!ctx.bridge_available);
        assert_eq!(ctx.flow_provenance, "local_proxy");
        assert!(ctx.hp01_blackbox.is_none());

        let series = bridge
            .load_qmv_stock_series("HOSE:FPT", Some("2026-11-25"))
            .expect("series degrades cleanly");
        assert_eq!(series.source_provenance, "local_proxy");
        assert!(!series.is_provider_proprietary);
        assert!(series.stock_bb.is_empty());
    }

    #[test]
    fn hard_guard_readonly_connection_rejects_any_write_attempt() {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("mock_yumeko.sqlite");
        {
            let rw = Connection::open(&db_path).unwrap();
            rw.execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY);")
                .unwrap();
        }
        let bridge = YumekoReadOnlyBridge::new(db_path, None);
        let ro = bridge.open_readonly_conn().unwrap().expect("opened");
        let write_attempt = ro.execute("INSERT INTO t (id) VALUES (1)", []);
        assert!(
            write_attempt.is_err(),
            "Read-only bridge MUST reject any SQLite write mutation"
        );
    }

    #[test]
    fn real_yumeko_db_readonly_integration_if_present_on_host() {
        let bridge = YumekoReadOnlyBridge::discover_default();
        if !bridge.sqlite_path().is_file() {
            // Clean-Slate CI / isolated temp data-dir environment: skip gracefully.
            return;
        }
        let status = bridge.get_status().expect("real status");
        assert!(status.available);
        assert!(status.qmv_technical_symbols > 0);

        let ctx = bridge
            .load_topdown_context("HOSE:FPT", Some("2026-11-25"))
            .expect("real FPT context");
        assert!(ctx.bridge_available);
        assert_eq!(ctx.flow_provenance, "qmv_real");
        let bb = ctx.hp01_blackbox.expect("FPT real QMV blackbox");
        assert!(bb.is_provider_proprietary);
        if let Some(close_vnd) = bb.close_vnd {
            assert!(
                (10_000.0..=500_000.0).contains(&close_vnd),
                "FPT close_vnd must be scaled to VND (got {close_vnd})"
            );
        }
        assert!(
            !ctx.dn01_valuations.is_empty(),
            "FPT 8Q CSTC valuations must decode"
        );

        let qmv_series = bridge
            .load_qmv_stock_series("HOSE:FPT", Some("2026-11-25"))
            .expect("FPT QMV series");
        assert_eq!(qmv_series.source_provenance, "qmv_real");
        assert!(qmv_series.is_provider_proprietary);
        assert!(!qmv_series.stock_bb.is_empty());
        assert!(!qmv_series.active_money.is_empty());
    }

    #[test]
    fn loads_bitemporal_yr_symbol_theses_and_converts_watchlist_kvnd_to_vnd() {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("synthetic_yumeko_v33.sqlite");
        {
            let rw = Connection::open(&db_path).unwrap();
            rw.execute_batch(
                "CREATE TABLE yr_personal_watchlist (
                    owner_id TEXT NOT NULL,
                    symbol TEXT NOT NULL,
                    strategy_tag TEXT NOT NULL,
                    note TEXT NOT NULL,
                    target_buy REAL,
                    invalidation_level REAL,
                    created_at TEXT NOT NULL,
                    updated_at TEXT NOT NULL,
                    deleted_at TEXT
                );
                CREATE TABLE yr_symbol_theses (
                    thesis_id TEXT PRIMARY KEY,
                    owner_id TEXT NOT NULL,
                    symbol TEXT NOT NULL,
                    as_of TEXT NOT NULL,
                    run_id TEXT NOT NULL,
                    role TEXT NOT NULL,
                    stance TEXT NOT NULL,
                    confidence TEXT NOT NULL,
                    gate_step TEXT,
                    thesis_summary TEXT NOT NULL,
                    valid_from TEXT NOT NULL,
                    valid_to TEXT,
                    status TEXT NOT NULL DEFAULT 'open',
                    created_at TEXT NOT NULL
                );
                CREATE TABLE yr_episodic_decisions (
                    decision_id TEXT PRIMARY KEY,
                    symbol TEXT,
                    as_of TEXT NOT NULL,
                    function_name TEXT NOT NULL,
                    gate_step TEXT,
                    stance TEXT NOT NULL,
                    confidence TEXT NOT NULL,
                    thesis_summary TEXT NOT NULL,
                    recorded_at TEXT NOT NULL
                );",
            )
            .unwrap();

            // Watchlist stored in kVND (`140.0` kVND = `140,000 VND`, `126.5` kVND = `126,500 VND`)
            rw.execute(
                "INSERT INTO yr_personal_watchlist
                 (owner_id, symbol, strategy_tag, note, target_buy, invalidation_level, created_at, updated_at, deleted_at)
                 VALUES ('owner-1', 'FPT', 'dt1_leader', 'Canh mua vung ho tro', 140.0, 126.5, '2026-11-20', '2026-11-25', NULL)",
                [],
            )
            .unwrap();
            // Deleted tombstone watchlist row MUST be ignored
            rw.execute(
                "INSERT INTO yr_personal_watchlist
                 (owner_id, symbol, strategy_tag, note, target_buy, invalidation_level, created_at, updated_at, deleted_at)
                 VALUES ('owner-1', 'VCB', 'deleted', 'Da xoa', 90.0, 82.0, '2026-11-20', '2026-11-26', '2026-11-26T00:00:00Z')",
                [],
            )
            .unwrap();

            // Insert BOTH `yr_symbol_theses` AND stale `yr_episodic_decisions` — bridge MUST read `yr_symbol_theses`!
            rw.execute(
                "INSERT INTO yr_symbol_theses
                 (thesis_id, owner_id, symbol, as_of, run_id, role, stance, confidence, gate_step, thesis_summary, valid_from, valid_to, status, created_at)
                 VALUES
                 ('thesis:FPT:2026-11-24', 'owner-1', 'FPT', '2026-11-24', 'r1', 'holding', 'hold_core_favorable', 'high', 'portfolio_fit_gate', 'Luan diem bi-temporal chinh thuc FPT', '2026-11-24', NULL, 'open', '2026-11-24T09:00:00Z'),
                 ('thesis:FPT:2026-10-01', 'owner-1', 'FPT', '2026-10-01', 'r0', 'holding', 'hold_monitor', 'medium', 'portfolio_fit_gate', 'Luan diem cu da bi thay the', '2026-10-01', '2026-11-24', 'superseded', '2026-10-01T09:00:00Z')",
                [],
            )
            .unwrap();
            rw.execute(
                "INSERT INTO yr_episodic_decisions
                 (decision_id, symbol, as_of, function_name, gate_step, stance, confidence, thesis_summary, recorded_at)
                 VALUES ('ep_legacy_fpt', 'FPT', '2026-11-24', 'portfolio', 'portfolio_fit_gate', 'legacy_stub', 'low', 'Van mau cu', '2026-11-24T09:00:00Z')",
                [],
            )
            .unwrap();
        }

        let bridge = YumekoReadOnlyBridge::new(db_path, None);
        let ctx = bridge
            .load_topdown_context("HOSE:FPT", Some("2026-11-25"))
            .expect("load FPT context");

        let wl = ctx
            .dm01_yumeko_watchlist
            .expect("FPT watchlist entry must load");
        assert!(
            (wl.target_buy_vnd.unwrap() - 140_000.0).abs() < 1e-6,
            "140.0 kVND must convert to 140,000.0 VND, got {:?}",
            wl.target_buy_vnd
        );
        assert!(
            (wl.invalidation_level_vnd.unwrap() - 126_500.0).abs() < 1e-6,
            "126.5 kVND must convert to 126,500.0 VND, got {:?}",
            wl.invalidation_level_vnd
        );

        assert_eq!(ctx.episodic_theses.len(), 1);
        assert_eq!(ctx.episodic_theses[0].decision_id, "thesis:FPT:2026-11-24");
        assert_eq!(ctx.episodic_theses[0].stance, "hold_core_favorable");
        assert!(
            ctx.episodic_theses[0]
                .thesis_summary
                .contains("Luan diem bi-temporal chinh thuc FPT")
        );

        // Deleted VCB watchlist row must NOT be returned nor counted in status (`DELTA-07`)
        let vcb_ctx = bridge
            .load_topdown_context("HOSE:VCB", Some("2026-11-25"))
            .expect("load VCB context");
        assert!(vcb_ctx.dm01_yumeko_watchlist.is_none());
        let st = bridge.get_status().expect("status");
        assert_eq!(
            st.watchlist_symbols_count, 1,
            "deleted VCB tombstone MUST NOT be counted in watchlist_symbols_count"
        );
    }

    #[test]
    fn delta07_valuation_pit_firewall_45d_lag_and_fiscal_quarter_sort_parity() {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("delta07_pit_valuations.sqlite");
        {
            let rw = Connection::open(&db_path).unwrap();
            rw.execute_batch(
                "CREATE TABLE symbol_valuation_snapshots (
                    snapshot_key TEXT PRIMARY KEY,
                    owner_id TEXT NOT NULL,
                    symbol TEXT NOT NULL,
                    period TEXT NOT NULL,
                    content_date TEXT,
                    source_family TEXT NOT NULL,
                    pe REAL, pb REAL, ps REAL, ev_ebitda REAL, eps REAL, bvps REAL,
                    roe REAL, roa REAL, debt_to_equity REAL,
                    fiscal_year INTEGER,
                    fiscal_quarter INTEGER,
                    observed_as_of TEXT
                );",
            )
            .unwrap();
            for (k, period, cdate, fy, fq, obs, pe) in [
                (
                    "fpt_2025q4",
                    "Q4/2025",
                    Some("2026-01-25"),
                    Some(2025),
                    Some(4),
                    Some("2026-01-25"),
                    18.0,
                ),
                (
                    "fpt_2026q1",
                    "Q1/2026",
                    Some("2026-04-20"),
                    Some(2026),
                    Some(1),
                    Some("2026-04-20"),
                    19.0,
                ),
                (
                    "fpt_2026q2",
                    "Q2/2026",
                    Some("2026-07-22"),
                    Some(2026),
                    Some(2),
                    Some("2026-07-22"),
                    20.0,
                ),
                // Q3/2026 with NULL content_date -> conservative +45d lag (`2026-11-14`), even if unmigrated `observed_as_of` was `2026-09-30`!
                (
                    "fpt_2026q3_null",
                    "Q3/2026",
                    None,
                    Some(2026),
                    Some(3),
                    Some("2026-09-30"),
                    21.5,
                ),
                // Future Q4/2026 with NULL content_date MUST NEVER leak!
                (
                    "fpt_2026q4_future",
                    "Q4/2026",
                    None,
                    Some(2026),
                    Some(4),
                    Some("2027-02-14"),
                    999.0,
                ),
                // Unparseable period with NULL content_date MUST NEVER leak on historical `as_of`!
                ("fpt_mystery_null", "UNKNOWN", None, None, None, None, 888.0),
            ] {
                rw.execute(
                    "INSERT INTO symbol_valuation_snapshots
                     (snapshot_key, owner_id, symbol, period, content_date, source_family, pe, fiscal_year, fiscal_quarter, observed_as_of)
                     VALUES (?1, 'owner-1', 'FPT', ?2, ?3, 'cstc', ?4, ?5, ?6, ?7)",
                    params![k, period, cdate, pe, fy, fq, obs],
                )
                .unwrap();
            }
        }

        let bridge = YumekoReadOnlyBridge::new(db_path, None);

        // 1. At `2026-11-20` (`>= 2026-11-14`), Q3/2026 MUST sort BEFORE Q4/2025 (`Q3/2026 -> Q2/2026 -> Q1/2026 -> Q4/2025`),
        //    while Q4/2026 (`999.0`) and UNKNOWN (`888.0`) are strictly blocked!
        let ctx_nov = bridge
            .load_topdown_context("HOSE:FPT", Some("2026-11-20"))
            .unwrap();
        let periods_nov: Vec<&str> = ctx_nov
            .dn01_valuations
            .iter()
            .map(|v| v.period.as_str())
            .collect();
        assert_eq!(
            periods_nov,
            vec!["Q3/2026", "Q2/2026", "Q1/2026", "Q4/2025"],
            "Q3/2026 must sort before Q4/2025 numerically"
        );
        let map_nov = bridge
            .read_latest_valuation_map(Some("2026-11-20"))
            .unwrap();
        assert_eq!(map_nov["FPT"].period, "Q3/2026");

        // 2. At `2026-10-12` (early October, before `2026-11-14` +45d lag!), Q3/2026 with NULL `content_date` MUST NOT leak!
        let ctx_oct = bridge
            .load_topdown_context("HOSE:FPT", Some("2026-10-12"))
            .unwrap();
        let periods_oct: Vec<&str> = ctx_oct
            .dn01_valuations
            .iter()
            .map(|v| v.period.as_str())
            .collect();
        assert_eq!(periods_oct, vec!["Q2/2026", "Q1/2026", "Q4/2025"]);
        let map_oct = bridge
            .read_latest_valuation_map(Some("2026-10-12"))
            .unwrap();
        assert_eq!(map_oct["FPT"].period, "Q2/2026");

        // 3. At `2026-06-08`, Q2/2026 (`2026-07-22`) MUST NOT leak -> latest is Q1/2026 (`Q1/2026 -> Q4/2025`)!
        let ctx_jun = bridge
            .load_topdown_context("HOSE:FPT", Some("2026-06-08"))
            .unwrap();
        let periods_jun: Vec<&str> = ctx_jun
            .dn01_valuations
            .iter()
            .map(|v| v.period.as_str())
            .collect();
        assert_eq!(periods_jun, vec!["Q1/2026", "Q4/2025"]);

        // 4. Q2 semi-annual review statutory `+60d` parity (`2025-06-30 + 60d = 2025-08-29`) when `content_date` is NULL
        assert_eq!(
            fiscal_period_conservative_release_date(2025, 2),
            "2025-08-29"
        );
        assert_eq!(
            fiscal_period_conservative_release_date(2025, 3),
            "2025-11-14"
        );
    }

    #[test]
    fn chang5b_available_qmv_real_symbols_unions_primary_and_shared_ro_beyond_qmv60() {
        let tmp = tempfile::tempdir().unwrap();
        let primary_path = tmp.path().join("yumeko-app.sqlite");
        let shared_path = tmp.path().join("qmv-shared.sqlite");
        for (p, entities) in [
            (&primary_path, &["fpt", "ANV", "CSV"][..]),
            (&shared_path, &["HPG", "BMP", "DRC"][..]),
        ] {
            let rw = Connection::open(p).unwrap();
            rw.execute_batch(
                "CREATE TABLE qmv_compact_rows (
                    family TEXT NOT NULL,
                    entity TEXT,
                    content_date TEXT,
                    values_json TEXT NOT NULL
                );",
            )
            .unwrap();
            for e in entities {
                rw.execute(
                    "INSERT INTO qmv_compact_rows (family, entity, content_date, values_json)
                     VALUES ('technical_metrics', ?1, '2026-11-30', '[100.0]')",
                    params![e],
                )
                .unwrap();
            }
        }
        let bridge = YumekoReadOnlyBridge::new(primary_path, Some(shared_path));
        // Enforce query_only = ON invariant on both connections
        for conn_opt in [
            bridge.open_readonly_conn().unwrap(),
            bridge.open_readonly_qmv_shared_conn().unwrap(),
        ] {
            let conn = conn_opt.expect("ro conn");
            let qo: i64 = conn
                .pragma_query_value(None, "query_only", |r| r.get(0))
                .unwrap();
            assert_eq!(qo, 1);
        }
        let set = bridge.available_qmv_real_symbols().unwrap();
        for expected in ["FPT", "HPG", "ANV", "CSV", "BMP", "DRC"] {
            assert!(
                set.contains(expected),
                "Expected {expected} in available_qmv_real_symbols(), got {set:?}"
            );
        }
        assert_eq!(set.len(), 6);
    }
}
