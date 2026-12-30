use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sumi_core::scanner::qmv_universe::{
    QMV_DT1_SUMI_SYMBOLS, QMV30_SYMBOLS, QMV60_SYMBOLS, YUMEKO_CORE10_SYMBOLS,
};

use crate::error::{DesktopError, DesktopResult};

const WORKSPACE_SCHEMA_VERSION: i32 = 8;
const QMV_WORKSTATION_MIGRATION_KEY: &str = "qmv_workstation_v1_migrated";
const QMV_WORKSTATION_V46_TEMPLATES_MIGRATION_KEY: &str = "qmv_workstation_v46_templates_migrated";
pub const WORKSPACE_SETTINGS_FIELD_TS_KV_KEY: &str = "workspace_settings_field_ts_v1";

fn qmv_prefixed_ticker(symbol: &str) -> String {
    match symbol {
        "IDC" | "MBS" | "PVS" | "SHS" | "HNXINDEX" | "VN30F1!" => format!("HNX:{symbol}"),
        "BSR" | "DDV" | "STH" | "VGI" => format!("UPCOM:{symbol}"),
        _ => format!("HOSE:{symbol}"),
    }
}

fn default_alert_kind() -> String {
    "price".to_owned()
}

fn default_sound_enabled() -> bool {
    true
}

fn default_alert_frequency() -> String {
    "once".to_owned()
}

#[inline]
pub(crate) fn is_ephemeral_blind_ticker(ticker: &str) -> bool {
    let upper = ticker.trim().to_ascii_uppercase();
    upper.starts_with("MÃ ẨN #") || upper.starts_with("MA AN #")
}

/// Exact `1:1` inverse of Blind Drill price normalization (`masked_price = real_price * price_scale`),
/// guarded so non-finite or non-positive `price_scale` never produces `NaN`/`Infinity` (`[P1-11]`).
#[inline]
#[must_use]
pub(crate) fn inverse_blind_price(masked_price: f64, price_scale: f64) -> f64 {
    if masked_price.is_finite() && price_scale.is_finite() && price_scale > 1e-12 {
        masked_price / price_scale
    } else {
        masked_price
    }
}

/// Exact `1:1` inverse of Blind Drill epoch shift (`masked_ts_ms = real_ts_ms.saturating_sub(time_shift_ms)`
/// in `scale_and_shift_ohlcv_bars`, so `real_ts_ms = masked_ts_ms.saturating_add(time_shift_ms)`).
#[inline]
#[must_use]
pub(crate) fn inverse_blind_timestamp_ms(masked_ts_ms: i64, time_shift_ms: i64) -> i64 {
    masked_ts_ms.saturating_add(time_shift_ms)
}

/// Transforms a `SavedDrawingRecord` drawn on `MÃ ẨN #XXXX` into the unmasked coordinate system of
/// `real_ticker`, rescaling price-pane coordinates (`value`/`price`), shifting timestamps across all
/// panes, preserving raw-string `extendData` on `simpleAnnotation` / `simpleTag`, and stamping
/// `drawnAdjustment` (`"splits"`) on object `extendData` (`[P1-11]`).
#[must_use]
pub(crate) fn inverse_map_blind_drawing_record(
    src: &SavedDrawingRecord,
    real_ticker: &str,
    price_scale: f64,
    volume_scale: f64,
    time_shift_ms: i64,
    drawn_adjustment: &str,
) -> SavedDrawingRecord {
    let pane_trimmed = src.pane_id.trim();
    let is_price_pane =
        pane_trimmed.is_empty() || pane_trimmed == "candle_pane" || pane_trimmed == "main";
    let is_volume_pane = !is_price_pane && pane_trimmed.to_ascii_lowercase().contains("vol");
    let effective_y_scale = if is_price_pane {
        price_scale
    } else if is_volume_pane {
        volume_scale
    } else {
        1.0
    };

    let points = match &src.points {
        Value::Array(arr) => Value::Array(
            arr.iter()
                .map(|pt_val| {
                    let Some(obj) = pt_val.as_object() else {
                        return pt_val.clone();
                    };
                    let mut next_pt = obj.clone();
                    if let Some(ts_val) = obj.get("timestamp") {
                        if let Some(ts_i64) = ts_val.as_i64() {
                            next_pt.insert(
                                "timestamp".to_owned(),
                                Value::from(inverse_blind_timestamp_ms(ts_i64, time_shift_ms)),
                            );
                        } else if let Some(ts_f64) = ts_val.as_f64()
                            && ts_f64.is_finite()
                        {
                            let shifted = ts_f64 + (time_shift_ms as f64);
                            if let Some(num) = serde_json::Number::from_f64(shifted) {
                                next_pt.insert("timestamp".to_owned(), Value::Number(num));
                            }
                        }
                    }
                    if effective_y_scale.is_finite()
                        && effective_y_scale > 1e-12
                        && (effective_y_scale - 1.0).abs() > 1e-15
                    {
                        for price_key in ["value", "price"] {
                            if let Some(v) = obj.get(price_key).and_then(Value::as_f64)
                                && v.is_finite()
                            {
                                let unscaled = inverse_blind_price(v, effective_y_scale);
                                if let Some(num) = serde_json::Number::from_f64(unscaled) {
                                    next_pt.insert(price_key.to_owned(), Value::Number(num));
                                }
                            }
                        }
                    }
                    Value::Object(next_pt)
                })
                .collect(),
        ),
        other => other.clone(),
    };

    let styles = src.styles.as_ref().map(|st| {
        let Some(obj) = st.as_object() else {
            return st.clone();
        };
        let mut next_st = obj.clone();
        if is_price_pane && price_scale.is_finite() && price_scale > 1e-12 {
            for k in [
                "price",
                "stopPrice",
                "targetPrice",
                "entryPrice",
                "triggerPrice",
            ] {
                if let Some(v) = obj.get(k).and_then(Value::as_f64)
                    && v.is_finite()
                    && let Some(num) =
                        serde_json::Number::from_f64(inverse_blind_price(v, price_scale))
                {
                    next_st.insert(k.to_owned(), Value::Number(num));
                }
            }
        }
        Value::Object(next_st)
    });

    let is_raw_text_overlay = matches!(src.name.as_str(), "simpleAnnotation" | "simpleTag")
        || matches!(src.extend_data, Some(Value::String(_)));
    let extend_data = if is_raw_text_overlay {
        src.extend_data.clone()
    } else {
        let mut ext_map = match &src.extend_data {
            Some(Value::Object(m)) => m.clone(),
            _ => serde_json::Map::new(),
        };
        if is_price_pane && price_scale.is_finite() && price_scale > 1e-12 {
            for k in [
                "price",
                "stopPrice",
                "targetPrice",
                "entryPrice",
                "triggerPrice",
                "lowPrice",
                "highPrice",
                "stopLoss",
                "takeProfit",
            ] {
                if let Some(v) = ext_map.get(k).and_then(Value::as_f64)
                    && v.is_finite()
                    && let Some(num) =
                        serde_json::Number::from_f64(inverse_blind_price(v, price_scale))
                {
                    ext_map.insert(k.to_owned(), Value::Number(num));
                }
            }
        }
        for ts_k in ["timestamp", "timestampMs", "startTimestamp", "endTimestamp"] {
            if let Some(ts_i64) = ext_map.get(ts_k).and_then(Value::as_i64) {
                ext_map.insert(
                    ts_k.to_owned(),
                    Value::from(inverse_blind_timestamp_ms(ts_i64, time_shift_ms)),
                );
            } else if let Some(ts_f64) = ext_map.get(ts_k).and_then(Value::as_f64)
                && ts_f64.is_finite()
                && let Some(num) = serde_json::Number::from_f64(ts_f64 + (time_shift_ms as f64))
            {
                ext_map.insert(ts_k.to_owned(), Value::Number(num));
            }
        }
        if !drawn_adjustment.trim().is_empty() {
            ext_map.insert(
                "drawnAdjustment".to_owned(),
                Value::String(drawn_adjustment.trim().to_owned()),
            );
        }
        Some(Value::Object(ext_map))
    };

    SavedDrawingRecord {
        id: src.id.clone(),
        ticker: real_ticker.trim().to_ascii_uppercase(),
        name: src.name.clone(),
        pane_id: src.pane_id.clone(),
        group_id: src.group_id.clone(),
        points,
        styles,
        extend_data,
        lock: src.lock,
        visible: src.visible,
        mode: src.mode.clone(),
        updated_at_ms: src.updated_at_ms,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedDrawingRecord {
    pub id: String,
    pub ticker: String,
    pub name: String,
    pub pane_id: String,
    pub group_id: String,
    pub points: Value,
    pub styles: Option<Value>,
    pub extend_data: Option<Value>,
    pub lock: bool,
    pub visible: bool,
    pub mode: String,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedIndicatorSpec {
    pub id: String,
    pub name: String,
    pub pane_id: String,
    pub is_main: bool,
    pub calc_params: Vec<f64>,
    pub visible: bool,
    pub styles: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collapsed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pane_height_px: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedScreenRecord {
    pub id: String,
    pub name: String,
    pub filter_json: Value,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SymbolFlagRecord {
    pub ticker: String,
    pub color: String,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedLayoutRecord {
    pub id: String,
    pub name: String,
    pub layout_json: Value,
    pub updated_at_ms: i64,
}

fn deserialize_removed_tickers_flex<'de, D>(
    deserializer: D,
) -> Result<std::collections::BTreeMap<String, i64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let opt = Option::<Value>::deserialize(deserializer)?;
    let mut out = std::collections::BTreeMap::new();
    match opt {
        None | Some(Value::Null) => {}
        Some(Value::Object(map)) => {
            for (k, v) in map {
                let norm = normalize_watchlist_item(&k);
                if norm.is_empty() {
                    continue;
                }
                let ts = v
                    .as_i64()
                    .or_else(|| v.as_f64().map(|f| f as i64))
                    .unwrap_or(1);
                if ts > 0 {
                    out.insert(norm, ts);
                }
            }
        }
        Some(Value::Array(arr)) => {
            for v in arr {
                if let Some(s) = v.as_str() {
                    let norm = normalize_watchlist_item(s);
                    if !norm.is_empty() {
                        out.insert(norm, i64::MAX / 4);
                    }
                }
            }
        }
        Some(_) => {}
    }
    Ok(out)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchlistGroup {
    pub id: String,
    pub name: String,
    pub tickers: Vec<String>,
    pub sort_order: i32,
    #[serde(default)]
    pub updated_at_ms: i64,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub item_added_at_ms: std::collections::BTreeMap<String, i64>,
    #[serde(
        default,
        alias = "removedTickersMap",
        deserialize_with = "deserialize_removed_tickers_flex",
        skip_serializing_if = "std::collections::BTreeMap::is_empty"
    )]
    pub removed_tickers: std::collections::BTreeMap<String, i64>,
}

/// Normalizes a watchlist entry: preserves Unicode casing for `###SECTION:...` headers,
/// and uppercases regular ticker / expression items (`W6-02`).
#[must_use]
pub fn normalize_watchlist_item(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with("###") {
        trimmed.to_owned()
    } else {
        trimmed.to_ascii_uppercase()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PriceAlertRecord {
    pub id: String,
    pub ticker: String,
    /// `"price"` (default) | `"drawing"` (trendline/ray/horizontal) | `"indicator"` (RSI/MACD/EMA/Signal)
    #[serde(default = "default_alert_kind")]
    pub alert_kind: String,
    /// `"cross_above"` | `"cross_below"` | `"cross_any"` | indicator-specific condition
    pub condition: String,
    pub target_price: f64,
    #[serde(default)]
    pub interval: Option<String>,
    #[serde(default)]
    pub params_json: Option<Value>,
    #[serde(default = "default_sound_enabled")]
    pub sound_enabled: bool,
    pub message: String,
    /// `"armed"` | `"triggered"` | `"paused"`
    pub status: String,
    /// `"once"` (default) | `"once_per_bar_close"`
    #[serde(default = "default_alert_frequency")]
    pub frequency: String,
    #[serde(default)]
    pub cooldown_bars: i32,
    #[serde(default)]
    pub last_fired_bar_ts: Option<i64>,
    pub created_at_ms: i64,
    pub triggered_at_ms: Option<i64>,
    #[serde(default)]
    pub updated_at_ms: i64,
}

impl PriceAlertRecord {
    /// Effective causal modification timestamp (`[P0-10a]`), falling back cleanly to
    /// `triggered_at_ms.unwrap_or(created_at_ms)` for pre-Wave-D legacy records (`updated_at_ms <= 0`).
    #[must_use]
    pub fn effective_updated_at_ms(&self) -> i64 {
        if self.updated_at_ms > 0 {
            self.updated_at_ms
        } else {
            self.triggered_at_ms.unwrap_or(self.created_at_ms)
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlertTriggerLogRecord {
    pub id: String,
    pub alert_id: String,
    pub ticker: String,
    pub alert_kind: String,
    pub condition: String,
    pub trigger_price: f64,
    pub bar_timestamp_ms: i64,
    pub triggered_at_ms: i64,
    pub message: String,
    pub delivered_channels: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndicatorTemplateRecord {
    pub id: String,
    pub name: String,
    pub description: String,
    pub indicators: Vec<SavedIndicatorSpec>,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedReplaySessionRecord {
    pub id: String,
    pub name: String,
    pub ticker: String,
    pub base_interval: String,
    pub tracked_intervals: Vec<String>,
    pub cursor_timestamp_ms: i64,
    pub speed_multiplier: f64,
    pub blind_mode: bool,
    pub broker_snapshot_json: Option<Value>,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JournalAnnotationRecord {
    pub trade_id: u64,
    pub ticker: String,
    pub setup_tag: String,
    pub mistake_tag: String,
    pub note: String,
    #[serde(default)]
    pub checklist_json: Option<Value>,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncTombstoneRecord {
    pub entity_kind: String,
    pub entity_key: String,
    pub deleted_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KvRecord {
    pub key: String,
    pub value: Value,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaneIndicatorsRecord {
    pub slot_id: String,
    pub indicators: Vec<SavedIndicatorSpec>,
    pub updated_at_ms: i64,
}

#[derive(Clone)]
pub struct WorkspaceStore {
    conn: Arc<Mutex<Connection>>,
    db_path: PathBuf,
}

impl WorkspaceStore {
    pub fn open(path: impl AsRef<Path>) -> DesktopResult<Self> {
        let path_buf = path.as_ref().to_path_buf();
        if let Some(parent) = path_buf.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(&path_buf)?;
        Self::configure_and_migrate(&conn, false)?;
        let store = Self {
            conn: Arc::new(Mutex::new(conn)),
            db_path: path_buf,
        };
        store.seed_default_watchlists()?;
        store.migrate_qmv_workstation_v1()?;
        store.migrate_qmv_workstation_v46_templates()?;
        Ok(store)
    }

    pub fn open_in_memory() -> DesktopResult<Self> {
        let conn = Connection::open_in_memory()?;
        Self::configure_and_migrate(&conn, true)?;
        let store = Self {
            conn: Arc::new(Mutex::new(conn)),
            db_path: PathBuf::from(":memory:"),
        };
        store.seed_default_watchlists()?;
        store.migrate_qmv_workstation_v1()?;
        store.migrate_qmv_workstation_v46_templates()?;
        Ok(store)
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.db_path
    }

    /// Flushes committed WAL frames into `sumi_workspace.db` non-blockingly (`PRAGMA wal_checkpoint(PASSIVE)`).
    pub fn checkpoint_wal_passive(&self) {
        if self.db_path.as_os_str() == ":memory:" {
            return;
        }
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
        }
    }

    /// Reads `(watchlists_count, drawings_count, layouts_count, alerts_count)` in a single `< 0.1 ms`
    /// SQLite B-tree count query so `create_full_local_backup_snapshot` never serializes a redundant
    /// `SumiWorkspaceBundleV1` JSON blob after `sqlite_backup_atomic` (`[P2-10]`).
    pub fn inspect_backup_counts(&self) -> DesktopResult<(usize, usize, usize, usize)> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let (wl, dr, ly, al): (i64, i64, i64, i64) = conn.query_row(
            "SELECT
                (SELECT COUNT(*) FROM watchlists),
                (SELECT COUNT(*) FROM drawings),
                (SELECT COUNT(*) FROM chart_layouts),
                (SELECT COUNT(*) FROM price_alerts)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        Ok((
            wl.max(0) as usize,
            dr.max(0) as usize,
            ly.max(0) as usize,
            al.max(0) as usize,
        ))
    }

    /// Atomically restores `self` in-place from a verified SQLite snapshot (`sumi_workspace.sqlite.bak`)
    /// using SQLite's Online Backup API (`rusqlite::backup::Backup`), preserving the live
    /// `Arc<Mutex<Connection>>` file handle across macOS & Windows NTFS with `0` file-lock errors.
    pub fn restore_from_sqlite_backup(&self, backup_db_path: &Path) -> DesktopResult<()> {
        if !backup_db_path.is_file() {
            return Err(DesktopError::Validation(format!(
                "Không tìm thấy tệp sao lưu workspace: {}",
                backup_db_path.display()
            )));
        }
        let src_conn = sumi_data::open_sqlite_readonly_zero_mutation(backup_db_path, 5_000)?;
        let integrity: String = src_conn
            .pragma_query_value(None, "integrity_check", |r| r.get(0))
            .map_err(|e| DesktopError::Validation(format!("Lỗi đọc tệp sao lưu SQLite: {e}")))?;
        if !integrity.eq_ignore_ascii_case("ok") {
            return Err(DesktopError::Validation(format!(
                "Tệp sao lưu workspace không vượt qua kiểm tra toàn vẹn SQLite ({integrity})"
            )));
        }
        let mut dst_conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        {
            let backup = rusqlite::backup::Backup::new(&src_conn, &mut dst_conn)?;
            backup.run_to_completion(2048, std::time::Duration::from_millis(1), None)?;
        }
        Self::configure_and_migrate(&dst_conn, self.db_path.as_os_str() == ":memory:")?;
        if self.db_path.as_os_str() != ":memory:" {
            let _ = dst_conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
        }
        Ok(())
    }

    fn configure_and_migrate(conn: &Connection, in_memory: bool) -> DesktopResult<()> {
        if !in_memory {
            conn.pragma_update(None, "journal_mode", "WAL")?;
        }
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "busy_timeout", 5_000_i64)?;

        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS kv_store (
                key           TEXT PRIMARY KEY,
                value_json    TEXT NOT NULL,
                updated_at_ms INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS chart_layouts (
                id            TEXT PRIMARY KEY,
                name          TEXT NOT NULL,
                layout_json   TEXT NOT NULL,
                updated_at_ms INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS drawings (
                id               TEXT NOT NULL,
                ticker           TEXT NOT NULL,
                name             TEXT NOT NULL,
                pane_id          TEXT NOT NULL,
                group_id         TEXT NOT NULL,
                points_json      TEXT NOT NULL,
                styles_json      TEXT,
                extend_data_json TEXT,
                locked           INTEGER NOT NULL DEFAULT 0,
                visible          INTEGER NOT NULL DEFAULT 1,
                mode             TEXT NOT NULL DEFAULT 'normal',
                updated_at_ms    INTEGER NOT NULL,
                PRIMARY KEY (ticker, id)
            );
            CREATE INDEX IF NOT EXISTS idx_drawings_ticker ON drawings (ticker);

            CREATE TABLE IF NOT EXISTS pane_indicators (
                slot_id         TEXT PRIMARY KEY,
                indicators_json TEXT NOT NULL,
                updated_at_ms   INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS watchlists (
                id            TEXT PRIMARY KEY,
                name          TEXT NOT NULL,
                sort_order    INTEGER NOT NULL DEFAULT 0,
                updated_at_ms INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS watchlist_items (
                watchlist_id TEXT NOT NULL,
                ticker       TEXT NOT NULL,
                sort_order   INTEGER NOT NULL DEFAULT 0,
                added_at_ms  INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (watchlist_id, ticker),
                FOREIGN KEY (watchlist_id) REFERENCES watchlists(id) ON DELETE CASCADE
            );

            CREATE TABLE IF NOT EXISTS price_alerts (
                id              TEXT PRIMARY KEY,
                ticker          TEXT NOT NULL,
                alert_kind      TEXT NOT NULL DEFAULT 'price',
                condition       TEXT NOT NULL,
                target_price    REAL NOT NULL,
                interval        TEXT,
                params_json     TEXT,
                sound_enabled   INTEGER NOT NULL DEFAULT 1,
                message         TEXT NOT NULL,
                status          TEXT NOT NULL DEFAULT 'armed',
                created_at_ms   INTEGER NOT NULL,
                triggered_at_ms INTEGER,
                updated_at_ms   INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_alerts_ticker ON price_alerts (ticker);

            CREATE TABLE IF NOT EXISTS journal_annotations (
                trade_id      INTEGER NOT NULL,
                ticker        TEXT NOT NULL,
                setup_tag     TEXT NOT NULL DEFAULT '',
                mistake_tag   TEXT NOT NULL DEFAULT '',
                note          TEXT NOT NULL DEFAULT '',
                updated_at_ms INTEGER NOT NULL,
                PRIMARY KEY (ticker, trade_id)
            );

            CREATE TABLE IF NOT EXISTS indicator_templates (
                id              TEXT PRIMARY KEY,
                name            TEXT NOT NULL,
                description     TEXT NOT NULL DEFAULT '',
                indicators_json TEXT NOT NULL,
                updated_at_ms   INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS replay_sessions (
                id                   TEXT PRIMARY KEY,
                name                 TEXT NOT NULL,
                ticker               TEXT NOT NULL,
                base_interval        TEXT NOT NULL,
                tracked_intervals    TEXT NOT NULL,
                cursor_timestamp_ms  INTEGER NOT NULL,
                speed_multiplier     REAL NOT NULL DEFAULT 1.0,
                blind_mode           INTEGER NOT NULL DEFAULT 1,
                broker_snapshot_json TEXT,
                updated_at_ms        INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS sync_tombstones (
                entity_kind   TEXT NOT NULL,
                entity_key    TEXT NOT NULL,
                deleted_at_ms INTEGER NOT NULL,
                PRIMARY KEY (entity_kind, entity_key)
            );

            CREATE TABLE IF NOT EXISTS alert_trigger_log (
                id                 TEXT PRIMARY KEY,
                alert_id           TEXT NOT NULL,
                ticker             TEXT NOT NULL,
                alert_kind         TEXT NOT NULL,
                condition          TEXT NOT NULL,
                trigger_price      REAL NOT NULL,
                bar_timestamp_ms   INTEGER NOT NULL,
                triggered_at_ms    INTEGER NOT NULL,
                message            TEXT NOT NULL,
                delivered_channels TEXT NOT NULL DEFAULT 'in_app'
            );
            CREATE INDEX IF NOT EXISTS idx_alert_log_ts ON alert_trigger_log(triggered_at_ms DESC);

            CREATE TABLE IF NOT EXISTS saved_screens (
                id            TEXT PRIMARY KEY,
                name          TEXT NOT NULL,
                filter_json   TEXT NOT NULL,
                updated_at_ms INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS symbol_flags (
                ticker        TEXT PRIMARY KEY,
                color         TEXT NOT NULL,
                updated_at_ms INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS nukida_journal_audits (
                ticker                         TEXT NOT NULL,
                trade_id                       INTEGER NOT NULL,
                entry_trigger                  TEXT NOT NULL DEFAULT 'market_close',
                internal_factors_mask          INTEGER NOT NULL DEFAULT 0,
                external_factors_mask          INTEGER NOT NULL DEFAULT 0,
                mfe_max_r_before_sl            REAL NOT NULL DEFAULT 0.0,
                realized_r                     REAL NOT NULL DEFAULT 0.0,
                net_pnl                        REAL NOT NULL DEFAULT 0.0,
                is_rule_violation_quarantined  INTEGER NOT NULL DEFAULT 0,
                violation_reason               TEXT NOT NULL DEFAULT '',
                updated_at_ms                  INTEGER NOT NULL,
                PRIMARY KEY (ticker, trade_id)
            );

            CREATE TABLE IF NOT EXISTS dojo_static_samples (
                id                TEXT PRIMARY KEY,
                alias_or_ticker   TEXT NOT NULL,
                cursor_bar_index  INTEGER NOT NULL,
                pattern_tag       TEXT NOT NULL,
                entry_mode        TEXT NOT NULL,
                estimated_rr      REAL NOT NULL,
                note              TEXT NOT NULL DEFAULT '',
                created_at_ms     INTEGER NOT NULL
            );
            "#,
        )?;

        // Idempotent additive columns for existing v1–v8 tables
        for ddl in [
            "ALTER TABLE price_alerts ADD COLUMN alert_kind TEXT NOT NULL DEFAULT 'price'",
            "ALTER TABLE price_alerts ADD COLUMN interval TEXT",
            "ALTER TABLE price_alerts ADD COLUMN params_json TEXT",
            "ALTER TABLE price_alerts ADD COLUMN sound_enabled INTEGER NOT NULL DEFAULT 1",
            "ALTER TABLE price_alerts ADD COLUMN frequency TEXT NOT NULL DEFAULT 'once'",
            "ALTER TABLE price_alerts ADD COLUMN cooldown_bars INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE price_alerts ADD COLUMN last_fired_bar_ts INTEGER",
            "ALTER TABLE price_alerts ADD COLUMN updated_at_ms INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE journal_annotations ADD COLUMN checklist_json TEXT",
            "ALTER TABLE watchlists ADD COLUMN updated_at_ms INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE watchlist_items ADD COLUMN added_at_ms INTEGER NOT NULL DEFAULT 0",
        ] {
            let _ = conn.execute(ddl, []);
        }
        let _ = conn.execute(
            "UPDATE price_alerts SET updated_at_ms = COALESCE(triggered_at_ms, created_at_ms) WHERE updated_at_ms <= 0",
            [],
        );
        let _ = conn.execute(
            "UPDATE watchlist_items SET added_at_ms = 1 WHERE added_at_ms <= 0",
            [],
        );

        conn.pragma_update(None, "user_version", WORKSPACE_SCHEMA_VERSION)?;
        Ok(())
    }

    fn default_qmv_watchlists() -> Vec<(&'static str, &'static str, i32, Vec<String>)> {
        let qmv30: Vec<String> = QMV30_SYMBOLS
            .iter()
            .map(|s| qmv_prefixed_ticker(s))
            .collect();
        let qmv60: Vec<String> = QMV60_SYMBOLS
            .iter()
            .map(|s| qmv_prefixed_ticker(s))
            .collect();
        let core10: Vec<String> = YUMEKO_CORE10_SYMBOLS
            .iter()
            .map(|s| qmv_prefixed_ticker(s))
            .collect();
        let dt1: Vec<String> = QMV_DT1_SUMI_SYMBOLS
            .iter()
            .map(|s| qmv_prefixed_ticker(s))
            .collect();
        let indices = vec![
            "HOSE:VNINDEX".to_owned(),
            "HOSE:VN30".to_owned(),
            "HNX:HNXINDEX".to_owned(),
            "HOSE:VNXALL".to_owned(),
            "HNX:VN30F1!".to_owned(),
        ];

        vec![
            ("wl_qmv30", "QMV30 — 30 Cổ Phiếu Trụ Cột", 0, qmv30),
            ("wl_qmv60", "QMV60 — Rổ Theo Dõi Trọng Điểm", 1, qmv60),
            (
                "wl_yumeko_core",
                "Danh Mục Tham Chiếu Yumeko Core 10",
                2,
                core10,
            ),
            ("wl_qmv_dt1", "Dòng Tiền Loại 1 (DT1 — Tạo Lập)", 3, dt1),
            (
                "wl_vn_indices",
                "Chỉ Số & Rào Chắn Thị Trường VN",
                4,
                indices,
            ),
        ]
    }

    fn seed_default_watchlists(&self) -> DesktopResult<()> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let count: i64 = conn.query_row("SELECT COUNT(*) FROM watchlists", [], |r| r.get(0))?;
        if count > 0 {
            return Ok(());
        }

        let defaults = Self::default_qmv_watchlists();
        let tx = conn.transaction()?;
        for (id, name, sort_order, tickers) in defaults {
            tx.execute(
                "INSERT INTO watchlists (id, name, sort_order) VALUES (?1, ?2, ?3)",
                params![id, name, sort_order],
            )?;
            for (idx, ticker) in tickers.iter().enumerate() {
                tx.execute(
                    "INSERT INTO watchlist_items (watchlist_id, ticker, sort_order, added_at_ms) VALUES (?1, ?2, ?3, 1)",
                    params![id, ticker, idx as i32],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn get_kv(&self, key: &str) -> DesktopResult<Option<Value>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let raw: Option<String> = conn
            .query_row(
                "SELECT value_json FROM kv_store WHERE key = ?1",
                params![key],
                |r| r.get(0),
            )
            .optional()?;
        match raw {
            Some(json) => Ok(Some(serde_json::from_str(&json)?)),
            None => Ok(None),
        }
    }

    pub fn set_kv(&self, key: &str, value: &Value) -> DesktopResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let prev_row: Option<(String, i64)> = conn
            .query_row(
                "SELECT value_json, updated_at_ms FROM kv_store WHERE key = ?1",
                params![key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let prev_ts = prev_row.as_ref().map_or(0, |(_, ts)| *ts);
        let now_ms = chrono::Utc::now()
            .timestamp_millis()
            .max(prev_ts.saturating_add(1));

        if key == "workspace_settings"
            && let Some(new_obj) = value.as_object()
        {
            let prev_settings_val = prev_row
                .as_ref()
                .and_then(|(raw, _)| serde_json::from_str::<Value>(raw).ok());
            let prev_settings_obj = prev_settings_val.as_ref().and_then(Value::as_object);
            let existing_field_ts_val: Option<Value> = conn
                .query_row(
                    "SELECT value_json FROM kv_store WHERE key = ?1",
                    params![WORKSPACE_SETTINGS_FIELD_TS_KV_KEY],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
                .and_then(|raw| serde_json::from_str::<Value>(&raw).ok());
            let mut field_ts_map = existing_field_ts_val
                .and_then(|v| match v {
                    Value::Object(m) => Some(m),
                    _ => None,
                })
                .unwrap_or_default();
            if let Some(inline_map) = new_obj
                .get("settingsFieldUpdatedAtMs")
                .and_then(Value::as_object)
            {
                for (k, v) in inline_map {
                    if let Some(ts) = v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)) {
                        let cur = field_ts_map.get(k).and_then(Value::as_i64).unwrap_or(0);
                        if ts > cur {
                            field_ts_map.insert(k.clone(), Value::Number(ts.into()));
                        }
                    }
                }
            }
            for (fld_k, fld_v) in new_obj {
                if matches!(
                    fld_k.as_str(),
                    "settingsFieldUpdatedAtMs"
                        | "symbolPlanNotes"
                        | "symbolPlanNoteTombstones"
                        | "settingsVersion"
                ) {
                    continue;
                }
                match prev_settings_obj {
                    Some(prev_obj) => {
                        if prev_obj.get(fld_k) != Some(fld_v) {
                            field_ts_map.insert(fld_k.clone(), Value::Number(now_ms.into()));
                        } else if !field_ts_map.contains_key(fld_k) {
                            let init_ts = if fld_v.is_null() {
                                0_i64
                            } else {
                                prev_ts.max(1)
                            };
                            field_ts_map.insert(fld_k.clone(), Value::Number(init_ts.into()));
                        }
                    }
                    None => {
                        if !field_ts_map.contains_key(fld_k) {
                            let init_ts = if fld_v.is_null() { 0_i64 } else { now_ms };
                            field_ts_map.insert(fld_k.clone(), Value::Number(init_ts.into()));
                        }
                    }
                }
            }
            let ts_json = serde_json::to_string(&Value::Object(field_ts_map))?;
            conn.execute(
                r#"
                INSERT INTO kv_store (key, value_json, updated_at_ms)
                VALUES (?1, ?2, ?3)
                ON CONFLICT(key) DO UPDATE SET
                    value_json = excluded.value_json,
                    updated_at_ms = excluded.updated_at_ms
                "#,
                params![WORKSPACE_SETTINGS_FIELD_TS_KV_KEY, ts_json, now_ms],
            )?;
        }

        let json = serde_json::to_string(value)?;
        conn.execute(
            r#"
            INSERT INTO kv_store (key, value_json, updated_at_ms)
            VALUES (?1, ?2, ?3)
            ON CONFLICT(key) DO UPDATE SET
                value_json = excluded.value_json,
                updated_at_ms = excluded.updated_at_ms
            "#,
            params![key, json, now_ms],
        )?;
        Ok(())
    }

    // ─── Drawings ────────────────────────────────────────────────────────────

    pub fn list_drawings(&self, ticker: &str) -> DesktopResult<Vec<SavedDrawingRecord>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let normalized = ticker.trim().to_ascii_uppercase();
        let mut stmt = conn.prepare(
            r#"
            SELECT id, ticker, name, pane_id, group_id, points_json, styles_json,
                   extend_data_json, locked, visible, mode, updated_at_ms
            FROM drawings
            WHERE ticker = ?1
            ORDER BY updated_at_ms ASC, id ASC
            "#,
        )?;
        let iter = stmt.query_map(params![normalized], |row| {
            let points_raw: String = row.get(5)?;
            let styles_raw: Option<String> = row.get(6)?;
            let extend_raw: Option<String> = row.get(7)?;
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                points_raw,
                styles_raw,
                extend_raw,
                row.get::<_, i64>(8)? != 0,
                row.get::<_, i64>(9)? != 0,
                row.get::<_, String>(10)?,
                row.get::<_, i64>(11)?,
            ))
        })?;
        let mut out = Vec::new();
        for item in iter {
            let (
                id,
                ticker_val,
                name,
                pane_id,
                group_id,
                points_raw,
                styles_raw,
                extend_raw,
                lock,
                visible,
                mode,
                updated_at_ms,
            ) = item?;
            let points: Value = serde_json::from_str(&points_raw)?;
            let styles = match styles_raw {
                Some(s) => Some(serde_json::from_str(&s)?),
                None => None,
            };
            let extend_data = match extend_raw {
                Some(s) => Some(serde_json::from_str(&s)?),
                None => None,
            };
            out.push(SavedDrawingRecord {
                id,
                ticker: ticker_val,
                name,
                pane_id,
                group_id,
                points,
                styles,
                extend_data,
                lock,
                visible,
                mode,
                updated_at_ms,
            });
        }
        Ok(out)
    }

    pub fn upsert_drawing(&self, mut record: SavedDrawingRecord) -> DesktopResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        record.ticker = record.ticker.trim().to_ascii_uppercase();
        if record.updated_at_ms <= 0 {
            let tomb_key = format!("{}::{}", record.ticker, record.id);
            record.updated_at_ms = Self::next_causal_ts_locked(&conn, "drawing", &tomb_key);
        }
        let points_json = serde_json::to_string(&record.points)?;
        let styles_json = record
            .styles
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?;
        let extend_json = record
            .extend_data
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?;
        conn.execute(
            r#"
            INSERT INTO drawings (
                id, ticker, name, pane_id, group_id, points_json, styles_json,
                extend_data_json, locked, visible, mode, updated_at_ms
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
            ON CONFLICT(ticker, id) DO UPDATE SET
                name = excluded.name,
                pane_id = excluded.pane_id,
                group_id = excluded.group_id,
                points_json = excluded.points_json,
                styles_json = excluded.styles_json,
                extend_data_json = excluded.extend_data_json,
                locked = excluded.locked,
                visible = excluded.visible,
                mode = excluded.mode,
                updated_at_ms = excluded.updated_at_ms
            "#,
            params![
                record.id,
                record.ticker,
                record.name,
                record.pane_id,
                record.group_id,
                points_json,
                styles_json,
                extend_json,
                i64::from(record.lock),
                i64::from(record.visible),
                record.mode,
                record.updated_at_ms,
            ],
        )?;
        Ok(())
    }

    pub fn delete_drawing(&self, ticker: &str, id: &str) -> DesktopResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let normalized = ticker.trim().to_ascii_uppercase();
        let now_ms = chrono::Utc::now().timestamp_millis();
        conn.execute(
            "DELETE FROM drawings WHERE ticker = ?1 AND id = ?2",
            params![&normalized, id],
        )?;
        if !is_ephemeral_blind_ticker(&normalized) {
            let _ = conn.execute(
                r#"
                INSERT INTO sync_tombstones (entity_kind, entity_key, deleted_at_ms)
                VALUES ('drawing', ?1, ?2)
                ON CONFLICT(entity_kind, entity_key) DO UPDATE SET deleted_at_ms = MAX(deleted_at_ms, excluded.deleted_at_ms)
                "#,
                params![format!("{normalized}::{id}"), now_ms],
            );
        }
        Ok(())
    }

    pub fn clear_drawings(&self, ticker: &str) -> DesktopResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let normalized = ticker.trim().to_ascii_uppercase();
        let now_ms = chrono::Utc::now().timestamp_millis();
        let ids: Vec<String> = {
            let mut stmt = conn.prepare("SELECT id FROM drawings WHERE ticker = ?1")?;
            stmt.query_map(params![&normalized], |r| r.get(0))?
                .filter_map(Result::ok)
                .collect()
        };
        conn.execute(
            "DELETE FROM drawings WHERE ticker = ?1",
            params![&normalized],
        )?;
        if !is_ephemeral_blind_ticker(&normalized) {
            for id in ids {
                let _ = conn.execute(
                    r#"
                    INSERT INTO sync_tombstones (entity_kind, entity_key, deleted_at_ms)
                    VALUES ('drawing', ?1, ?2)
                    ON CONFLICT(entity_kind, entity_key) DO UPDATE SET deleted_at_ms = MAX(deleted_at_ms, excluded.deleted_at_ms)
                    "#,
                    params![format!("{normalized}::{id}"), now_ms],
                );
            }
        }
        Ok(())
    }

    /// Directly deletes any ephemeral `MÃ ẨN #XXXX` drawing rows without creating `sync_tombstones` (`[P1-11]`).
    pub fn purge_ephemeral_blind_drawings(&self) -> DesktopResult<usize> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let deleted = conn.execute(
            "DELETE FROM drawings WHERE ticker LIKE 'MÃ ẨN #%' OR ticker LIKE 'MA AN #%'",
            [],
        )?;
        let _ = conn.execute(
            "DELETE FROM sync_tombstones WHERE entity_kind = 'drawing' AND (entity_key LIKE 'MÃ ẨN #%::%' OR entity_key LIKE 'MA AN #%::%')",
            [],
        );
        Ok(deleted)
    }

    /// Atomically inverse-maps all `SavedDrawingRecord`s drawn during a Blind Dojo session (`blind_ticker`,
    /// e.g. `"MÃ ẨN #9304"`) onto `real_ticker` (e.g. `"HOSE:FPT"`), assigning collision-free IDs so
    /// pre-existing drawings on `real_ticker` are never overwritten, stamping `drawnAdjustment`, and
    /// deleting all `MÃ ẨN #XXXX` rows directly without creating garbage `sync_tombstones` (`[P1-11]`).
    pub fn migrate_blind_drill_drawings_on_reveal(
        &self,
        blind_ticker: &str,
        real_ticker: &str,
        price_scale: f64,
        volume_scale: f64,
        time_shift_ms: i64,
        drawn_adjustment: &str,
    ) -> DesktopResult<Vec<SavedDrawingRecord>> {
        let blind_norm = blind_ticker.trim().to_ascii_uppercase();
        let real_norm = real_ticker.trim().to_ascii_uppercase();
        if blind_norm.is_empty() || real_norm.is_empty() || blind_norm == real_norm {
            return Ok(Vec::new());
        }

        let mut conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let tx = conn.transaction()?;

        let blind_records: Vec<SavedDrawingRecord> = {
            let mut stmt = tx.prepare(
                r#"
                SELECT id, ticker, name, pane_id, group_id, points_json, styles_json,
                       extend_data_json, locked, visible, mode, updated_at_ms
                FROM drawings
                WHERE ticker = ?1
                ORDER BY updated_at_ms ASC, id ASC
                "#,
            )?;
            let iter = stmt.query_map(params![&blind_norm], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, Option<String>>(7)?,
                    row.get::<_, i64>(8)? != 0,
                    row.get::<_, i64>(9)? != 0,
                    row.get::<_, String>(10)?,
                    row.get::<_, i64>(11)?,
                ))
            })?;
            let mut rows = Vec::new();
            for item in iter {
                let (
                    id,
                    ticker_val,
                    name,
                    pane_id,
                    group_id,
                    points_raw,
                    styles_raw,
                    extend_raw,
                    lock,
                    visible,
                    mode,
                    updated_at_ms,
                ) = item?;
                rows.push(SavedDrawingRecord {
                    id,
                    ticker: ticker_val,
                    name,
                    pane_id,
                    group_id,
                    points: serde_json::from_str(&points_raw)?,
                    styles: styles_raw
                        .as_deref()
                        .map(serde_json::from_str)
                        .transpose()?,
                    extend_data: extend_raw
                        .as_deref()
                        .map(serde_json::from_str)
                        .transpose()?,
                    lock,
                    visible,
                    mode,
                    updated_at_ms,
                });
            }
            rows
        };

        let mut existing_ids: std::collections::HashSet<String> = {
            let mut stmt = tx.prepare("SELECT id FROM drawings WHERE ticker = ?1")?;
            let rows = stmt.query_map(params![&real_norm], |r| r.get::<_, String>(0))?;
            rows.filter_map(Result::ok).collect()
        };

        let alias_digits: String = blind_norm.chars().filter(char::is_ascii_digit).collect();
        let alias_tag = if alias_digits.is_empty() {
            "blind"
        } else {
            alias_digits.as_str()
        };

        let mut migrated = Vec::with_capacity(blind_records.len());
        for (idx, src) in blind_records.iter().enumerate() {
            let mut transformed = inverse_map_blind_drawing_record(
                src,
                &real_norm,
                price_scale,
                volume_scale,
                time_shift_ms,
                drawn_adjustment,
            );

            // Guarantee collision-free `id` so sequential KLineChart IDs (`overlay_1`, `overlay_2`, ...)
            // drawn during Blind Dojo never overwrite pre-existing drawings on `real_ticker`.
            let base_id = if existing_ids.contains(&src.id) || src.id.starts_with("overlay_") {
                format!("dojo_{alias_tag}_{idx}_{}", src.id)
            } else {
                src.id.clone()
            };
            let mut candidate_id = base_id.clone();
            let mut suffix = 1_usize;
            while existing_ids.contains(&candidate_id) {
                candidate_id = format!("{base_id}_{suffix}");
                suffix += 1;
            }
            existing_ids.insert(candidate_id.clone());
            transformed.id = candidate_id;
            let tomb_key = format!("{real_norm}::{}", transformed.id);
            transformed.updated_at_ms = Self::next_causal_ts_locked(&tx, "drawing", &tomb_key);

            let points_json = serde_json::to_string(&transformed.points)?;
            let styles_json = transformed
                .styles
                .as_ref()
                .map(serde_json::to_string)
                .transpose()?;
            let extend_json = transformed
                .extend_data
                .as_ref()
                .map(serde_json::to_string)
                .transpose()?;
            tx.execute(
                r#"
                INSERT INTO drawings (
                    id, ticker, name, pane_id, group_id, points_json, styles_json,
                    extend_data_json, locked, visible, mode, updated_at_ms
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                ON CONFLICT(ticker, id) DO UPDATE SET
                    name = excluded.name,
                    pane_id = excluded.pane_id,
                    group_id = excluded.group_id,
                    points_json = excluded.points_json,
                    styles_json = excluded.styles_json,
                    extend_data_json = excluded.extend_data_json,
                    locked = excluded.locked,
                    visible = excluded.visible,
                    mode = excluded.mode,
                    updated_at_ms = excluded.updated_at_ms
                "#,
                params![
                    transformed.id,
                    transformed.ticker,
                    transformed.name,
                    transformed.pane_id,
                    transformed.group_id,
                    points_json,
                    styles_json,
                    extend_json,
                    i64::from(transformed.lock),
                    i64::from(transformed.visible),
                    transformed.mode,
                    transformed.updated_at_ms,
                ],
            )?;
            migrated.push(transformed);
        }

        // Purge `blind_norm` and any lingering `MÃ ẨN #%` orphan rows directly WITHOUT writing `sync_tombstones`.
        tx.execute(
            "DELETE FROM drawings WHERE ticker = ?1 OR ticker LIKE 'MÃ ẨN #%' OR ticker LIKE 'MA AN #%'",
            params![&blind_norm],
        )?;
        let blind_tomb_pattern = format!("{blind_norm}::%");
        let _ = tx.execute(
            "DELETE FROM sync_tombstones WHERE entity_kind = 'drawing' AND (entity_key LIKE ?1 OR entity_key LIKE 'MÃ ẨN #%::%' OR entity_key LIKE 'MA AN #%::%')",
            params![blind_tomb_pattern],
        );

        tx.commit()?;
        Ok(migrated)
    }

    // ─── Indicators per Pane Slot ────────────────────────────────────────────

    pub fn get_pane_indicators(&self, slot_id: &str) -> DesktopResult<Vec<SavedIndicatorSpec>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let raw: Option<String> = conn
            .query_row(
                "SELECT indicators_json FROM pane_indicators WHERE slot_id = ?1",
                params![slot_id],
                |r| r.get(0),
            )
            .optional()?;
        match raw {
            Some(json) => Ok(serde_json::from_str(&json)?),
            None => Ok(Vec::new()),
        }
    }

    pub fn save_pane_indicators(
        &self,
        slot_id: &str,
        indicators: &[SavedIndicatorSpec],
    ) -> DesktopResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let json = serde_json::to_string(indicators)?;
        let now_ms = chrono::Utc::now().timestamp_millis();
        conn.execute(
            r#"
            INSERT INTO pane_indicators (slot_id, indicators_json, updated_at_ms)
            VALUES (?1, ?2, ?3)
            ON CONFLICT(slot_id) DO UPDATE SET
                indicators_json = excluded.indicators_json,
                updated_at_ms = excluded.updated_at_ms
            "#,
            params![slot_id, json, now_ms],
        )?;
        Ok(())
    }

    // ─── Layouts ─────────────────────────────────────────────────────────────

    pub fn list_layouts(&self) -> DesktopResult<Vec<SavedLayoutRecord>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let mut stmt = conn.prepare(
            "SELECT id, name, layout_json, updated_at_ms FROM chart_layouts ORDER BY updated_at_ms DESC",
        )?;
        let iter = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })?;
        let mut out = Vec::new();
        for item in iter {
            let (id, name, raw, updated_at_ms) = item?;
            out.push(SavedLayoutRecord {
                id,
                name,
                layout_json: serde_json::from_str(&raw)?,
                updated_at_ms,
            });
        }
        Ok(out)
    }

    pub fn save_layout(
        &self,
        id: &str,
        name: &str,
        layout_json: &Value,
    ) -> DesktopResult<SavedLayoutRecord> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let now_ms = Self::next_causal_ts_locked(&conn, "layout", id);
        let raw = serde_json::to_string(layout_json)?;
        conn.execute(
            r#"
            INSERT INTO chart_layouts (id, name, layout_json, updated_at_ms)
            VALUES (?1, ?2, ?3, ?4)
            ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                layout_json = excluded.layout_json,
                updated_at_ms = excluded.updated_at_ms
            "#,
            params![id, name, raw, now_ms],
        )?;
        Ok(SavedLayoutRecord {
            id: id.to_owned(),
            name: name.to_owned(),
            layout_json: layout_json.clone(),
            updated_at_ms: now_ms,
        })
    }

    pub fn delete_layout(&self, id: &str) -> DesktopResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let now_ms = chrono::Utc::now().timestamp_millis();
        conn.execute("DELETE FROM chart_layouts WHERE id = ?1", params![id])?;
        let _ = conn.execute(
            r#"
            INSERT INTO sync_tombstones (entity_kind, entity_key, deleted_at_ms)
            VALUES ('layout', ?1, ?2)
            ON CONFLICT(entity_kind, entity_key) DO UPDATE SET deleted_at_ms = MAX(deleted_at_ms, excluded.deleted_at_ms)
            "#,
            params![id, now_ms],
        );
        Ok(())
    }

    // ─── Watchlists ──────────────────────────────────────────────────────────

    pub fn list_watchlists(&self) -> DesktopResult<Vec<WatchlistGroup>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let mut stmt = conn.prepare(
            "SELECT id, name, sort_order, updated_at_ms FROM watchlists ORDER BY sort_order ASC, name ASC",
        )?;
        let groups: Vec<(String, String, i32, i64)> = stmt
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?
            .collect::<Result<_, _>>()?;

        let mut item_stmt = conn.prepare(
            "SELECT ticker, added_at_ms FROM watchlist_items WHERE watchlist_id = ?1 ORDER BY sort_order ASC, ticker ASC",
        )?;
        let mut tomb_stmt = conn.prepare(
            "SELECT entity_key, deleted_at_ms FROM sync_tombstones WHERE entity_kind = 'watchlist_item' AND entity_key LIKE ?1",
        )?;
        let mut out = Vec::with_capacity(groups.len());
        for (id, name, sort_order, updated_at_ms) in groups {
            let pairs: Vec<(String, i64)> = item_stmt
                .query_map(params![&id], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<_, _>>()?;
            let mut tickers = Vec::with_capacity(pairs.len());
            let mut item_added_at_ms = std::collections::BTreeMap::new();
            for (tk, added_ts) in pairs {
                if added_ts > 0 {
                    item_added_at_ms.insert(tk.clone(), added_ts);
                }
                tickers.push(tk);
            }
            let prefix = format!("{id}::");
            let mut removed_tickers = std::collections::BTreeMap::new();
            let tomb_rows: Vec<(String, i64)> = tomb_stmt
                .query_map(params![format!("{prefix}%")], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?
                .collect::<Result<_, _>>()?;
            for (ek, del_ts) in tomb_rows {
                if let Some(rest) = ek.strip_prefix(&prefix) {
                    let norm = normalize_watchlist_item(rest);
                    if !norm.is_empty() && del_ts > 0 {
                        removed_tickers.insert(norm, del_ts);
                    }
                }
            }
            out.push(WatchlistGroup {
                id,
                name,
                tickers,
                sort_order,
                updated_at_ms,
                item_added_at_ms,
                removed_tickers,
            });
        }
        Ok(out)
    }

    pub fn create_watchlist(&self, id: &str, name: &str) -> DesktopResult<WatchlistGroup> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let now_ms = Self::next_causal_ts_locked(&conn, "watchlist", id);
        let next_order: i32 = conn.query_row(
            "SELECT COALESCE(MAX(sort_order) + 1, 0) FROM watchlists",
            [],
            |r| r.get(0),
        )?;
        conn.execute(
            "INSERT INTO watchlists (id, name, sort_order, updated_at_ms) VALUES (?1, ?2, ?3, ?4)",
            params![id, name, next_order, now_ms],
        )?;
        Ok(WatchlistGroup {
            id: id.to_owned(),
            name: name.to_owned(),
            tickers: Vec::new(),
            sort_order: next_order,
            updated_at_ms: now_ms,
            item_added_at_ms: std::collections::BTreeMap::new(),
            removed_tickers: std::collections::BTreeMap::new(),
        })
    }

    pub fn delete_watchlist(&self, id: &str) -> DesktopResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let now_ms = chrono::Utc::now().timestamp_millis();
        conn.execute("DELETE FROM watchlists WHERE id = ?1", params![id])?;
        let _ = conn.execute(
            r#"
            INSERT INTO sync_tombstones (entity_kind, entity_key, deleted_at_ms)
            VALUES ('watchlist', ?1, ?2)
            ON CONFLICT(entity_kind, entity_key) DO UPDATE SET deleted_at_ms = MAX(deleted_at_ms, excluded.deleted_at_ms)
            "#,
            params![id, now_ms],
        );
        Ok(())
    }

    pub fn add_watchlist_symbol(&self, watchlist_id: &str, ticker: &str) -> DesktopResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let normalized = normalize_watchlist_item(ticker);
        let tomb_key = format!("{watchlist_id}::{normalized}");
        let prev_wl_ts: i64 = conn
            .query_row(
                "SELECT updated_at_ms FROM watchlists WHERE id = ?1",
                params![watchlist_id],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(0);
        let now_ms = Self::next_causal_ts_locked(&conn, "watchlist_item", &tomb_key)
            .max(prev_wl_ts.saturating_add(1));
        let next_order: i32 = conn.query_row(
            "SELECT COALESCE(MAX(sort_order) + 1, 0) FROM watchlist_items WHERE watchlist_id = ?1",
            params![watchlist_id],
            |r| r.get(0),
        )?;
        conn.execute(
            r#"
            INSERT INTO watchlist_items (watchlist_id, ticker, sort_order, added_at_ms)
            VALUES (?1, ?2, ?3, ?4)
            ON CONFLICT(watchlist_id, ticker) DO UPDATE SET
                added_at_ms = MAX(watchlist_items.added_at_ms, excluded.added_at_ms)
            "#,
            params![watchlist_id, &normalized, next_order, now_ms],
        )?;
        let _ = conn.execute(
            "DELETE FROM sync_tombstones WHERE entity_kind = 'watchlist_item' AND entity_key = ?1 AND deleted_at_ms < ?2",
            params![&tomb_key, now_ms],
        );
        conn.execute(
            "UPDATE watchlists SET updated_at_ms = MAX(updated_at_ms, ?2) WHERE id = ?1",
            params![watchlist_id, now_ms],
        )?;
        Ok(())
    }

    pub fn remove_watchlist_symbol(&self, watchlist_id: &str, ticker: &str) -> DesktopResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let normalized = normalize_watchlist_item(ticker);
        let prev_wl_ts: i64 = conn
            .query_row(
                "SELECT updated_at_ms FROM watchlists WHERE id = ?1",
                params![watchlist_id],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(0);
        let prev_item_ts: i64 = conn
            .query_row(
                "SELECT added_at_ms FROM watchlist_items WHERE watchlist_id = ?1 AND ticker = ?2",
                params![watchlist_id, &normalized],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(0);
        let now_ms = chrono::Utc::now()
            .timestamp_millis()
            .max(prev_wl_ts.saturating_add(1))
            .max(prev_item_ts.saturating_add(1));
        conn.execute(
            "DELETE FROM watchlist_items WHERE watchlist_id = ?1 AND ticker = ?2",
            params![watchlist_id, &normalized],
        )?;
        if !is_ephemeral_blind_ticker(&normalized) {
            let _ = conn.execute(
                r#"
                INSERT INTO sync_tombstones (entity_kind, entity_key, deleted_at_ms)
                VALUES ('watchlist_item', ?1, ?2)
                ON CONFLICT(entity_kind, entity_key) DO UPDATE SET
                    deleted_at_ms = MAX(deleted_at_ms, excluded.deleted_at_ms)
                "#,
                params![format!("{watchlist_id}::{normalized}"), now_ms],
            );
        }
        conn.execute(
            "UPDATE watchlists SET updated_at_ms = MAX(updated_at_ms, ?2) WHERE id = ?1",
            params![watchlist_id, now_ms],
        )?;
        Ok(())
    }

    pub fn rename_watchlist(&self, id: &str, name: &str) -> DesktopResult<()> {
        let clean = name.trim();
        if clean.is_empty() {
            return Err(DesktopError::Validation(
                "Tên danh mục theo dõi không được để trống".to_owned(),
            ));
        }
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let now_ms = chrono::Utc::now().timestamp_millis();
        conn.execute(
            "UPDATE watchlists SET name = ?2, updated_at_ms = MAX(updated_at_ms + 1, ?3) WHERE id = ?1",
            params![id, clean, now_ms],
        )?;
        Ok(())
    }

    pub fn reorder_watchlist_symbols(
        &self,
        watchlist_id: &str,
        tickers: &[String],
    ) -> DesktopResult<()> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let tx = conn.transaction()?;
        let prev_wl_ts: i64 = tx
            .query_row(
                "SELECT updated_at_ms FROM watchlists WHERE id = ?1",
                params![watchlist_id],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(0);
        let prev_items: std::collections::HashMap<String, i64> = {
            let mut stmt = tx.prepare(
                "SELECT ticker, added_at_ms FROM watchlist_items WHERE watchlist_id = ?1",
            )?;
            let rows = stmt.query_map(params![watchlist_id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
            })?;
            rows.filter_map(Result::ok).collect()
        };
        let max_prev_item_ts = prev_items.values().copied().max().unwrap_or(0);
        let now_ms = chrono::Utc::now()
            .timestamp_millis()
            .max(prev_wl_ts.saturating_add(1))
            .max(max_prev_item_ts.saturating_add(1));

        tx.execute(
            "DELETE FROM watchlist_items WHERE watchlist_id = ?1",
            params![watchlist_id],
        )?;
        let mut kept = std::collections::HashSet::new();
        for (idx, raw) in tickers.iter().enumerate() {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            let normalized = normalize_watchlist_item(trimmed);
            let item_ts = prev_items
                .get(&normalized)
                .copied()
                .filter(|&t| t > 0)
                .unwrap_or(now_ms);
            tx.execute(
                "INSERT OR IGNORE INTO watchlist_items (watchlist_id, ticker, sort_order, added_at_ms) VALUES (?1, ?2, ?3, ?4)",
                params![watchlist_id, &normalized, idx as i32, item_ts],
            )?;
            kept.insert(normalized);
        }
        for old_tk in prev_items.keys() {
            if !kept.contains(old_tk) && !is_ephemeral_blind_ticker(old_tk) {
                let _ = tx.execute(
                    r#"
                    INSERT INTO sync_tombstones (entity_kind, entity_key, deleted_at_ms)
                    VALUES ('watchlist_item', ?1, ?2)
                    ON CONFLICT(entity_kind, entity_key) DO UPDATE SET
                        deleted_at_ms = MAX(deleted_at_ms, excluded.deleted_at_ms)
                    "#,
                    params![format!("{watchlist_id}::{old_tk}"), now_ms],
                );
            }
        }
        tx.execute(
            "UPDATE watchlists SET updated_at_ms = MAX(updated_at_ms, ?2) WHERE id = ?1",
            params![watchlist_id, now_ms],
        )?;
        tx.commit()?;
        Ok(())
    }

    // ─── Symbol Color Flags (Wave 5, v7) ─────────────────────────────────────

    pub fn list_symbol_flags(&self) -> DesktopResult<Vec<SymbolFlagRecord>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let mut stmt = conn
            .prepare("SELECT ticker, color, updated_at_ms FROM symbol_flags ORDER BY ticker ASC")?;
        let rows = stmt
            .query_map([], |r| {
                Ok(SymbolFlagRecord {
                    ticker: r.get(0)?,
                    color: r.get(1)?,
                    updated_at_ms: r.get(2)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn set_symbol_flag(&self, ticker: &str, color: &str) -> DesktopResult<SymbolFlagRecord> {
        let norm_ticker = ticker.trim().to_ascii_uppercase();
        let norm_color = color.trim().to_ascii_lowercase();
        if norm_ticker.is_empty() || norm_color.is_empty() {
            return Err(DesktopError::Validation(
                "Mã chứng khoán và màu cờ đánh dấu không được để trống".to_owned(),
            ));
        }
        let updated_at_ms = {
            let conn = self.conn.lock().map_err(|_| {
                DesktopError::Internal("workspace sqlite mutex poisoned".to_owned())
            })?;
            Self::next_causal_ts_locked(&conn, "symbol_flag", &norm_ticker)
        };
        let rec = SymbolFlagRecord {
            ticker: norm_ticker,
            color: norm_color,
            updated_at_ms,
        };
        self.set_symbol_flag_with_ts(&rec)?;
        Ok(rec)
    }

    pub fn set_symbol_flag_with_ts(&self, rec: &SymbolFlagRecord) -> DesktopResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        conn.execute(
            r#"
            INSERT INTO symbol_flags (ticker, color, updated_at_ms)
            VALUES (?1, ?2, ?3)
            ON CONFLICT(ticker) DO UPDATE SET
                color = excluded.color,
                updated_at_ms = excluded.updated_at_ms
            WHERE excluded.updated_at_ms >= symbol_flags.updated_at_ms
            "#,
            params![&rec.ticker, &rec.color, rec.updated_at_ms],
        )?;
        Ok(())
    }

    pub fn clear_symbol_flag(&self, ticker: &str) -> DesktopResult<()> {
        let norm_ticker = ticker.trim().to_ascii_uppercase();
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let now_ms = chrono::Utc::now().timestamp_millis();
        conn.execute(
            "DELETE FROM symbol_flags WHERE ticker = ?1",
            params![&norm_ticker],
        )?;
        conn.execute(
            r#"
            INSERT INTO sync_tombstones (entity_kind, entity_key, deleted_at_ms)
            VALUES ('symbol_flag', ?1, ?2)
            ON CONFLICT(entity_kind, entity_key) DO UPDATE SET
                deleted_at_ms = MAX(deleted_at_ms, excluded.deleted_at_ms)
            "#,
            params![&norm_ticker, now_ms],
        )?;
        Ok(())
    }

    fn next_causal_ts_locked(conn: &Connection, entity_kind: &str, entity_key: &str) -> i64 {
        let now_ms = chrono::Utc::now().timestamp_millis();
        let tomb_ms: Option<i64> = conn
            .query_row(
                "SELECT deleted_at_ms FROM sync_tombstones WHERE entity_kind = ?1 AND entity_key = ?2",
                params![entity_kind, entity_key],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten();
        match tomb_ms {
            Some(del_ms) if now_ms <= del_ms => del_ms + 1,
            _ => now_ms,
        }
    }

    /// Deletes a stale local entity when `updated_at_ms <= deleted_at_ms` during bidirectional sync
    /// WITHOUT re-stamping `sync_tombstones.deleted_at_ms = now_ms` (`M-02`), so `Delete -> Recreate`
    /// sequences on the same key never get clobbered on subsequent peer syncs.
    pub fn apply_sync_tombstone_delete(
        &self,
        entity_kind: &str,
        entity_key: &str,
        deleted_at_ms: i64,
    ) -> DesktopResult<usize> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let deleted = match entity_kind {
            "drawing" => match entity_key.split_once("::") {
                Some((ticker, id)) => conn.execute(
                    "DELETE FROM drawings WHERE ticker = ?1 AND id = ?2 AND updated_at_ms <= ?3",
                    params![ticker.trim().to_ascii_uppercase(), id, deleted_at_ms],
                )?,
                None => 0,
            },
            "layout" => conn.execute(
                "DELETE FROM chart_layouts WHERE id = ?1 AND updated_at_ms <= ?2",
                params![entity_key, deleted_at_ms],
            )?,
            "watchlist" => {
                let n = conn.execute(
                    "DELETE FROM watchlists WHERE id = ?1 AND updated_at_ms <= ?2",
                    params![entity_key, deleted_at_ms],
                )?;
                if n > 0 {
                    let _ = conn.execute(
                        "DELETE FROM watchlist_items WHERE watchlist_id = ?1",
                        params![entity_key],
                    );
                }
                n
            }
            "watchlist_item" => match entity_key.split_once("::") {
                Some((wl_id, raw_tk)) => conn.execute(
                    "DELETE FROM watchlist_items WHERE watchlist_id = ?1 AND ticker = ?2 AND added_at_ms <= ?3",
                    params![wl_id, normalize_watchlist_item(raw_tk), deleted_at_ms],
                )?,
                None => 0,
            },
            "alert" => conn.execute(
                "DELETE FROM price_alerts WHERE id = ?1 AND CASE WHEN updated_at_ms > 0 THEN updated_at_ms ELSE COALESCE(triggered_at_ms, created_at_ms) END <= ?2",
                params![entity_key, deleted_at_ms],
            )?,
            "indicator_template" => conn.execute(
                "DELETE FROM indicator_templates WHERE id = ?1 AND updated_at_ms <= ?2",
                params![entity_key, deleted_at_ms],
            )?,
            "replay_session" => conn.execute(
                "DELETE FROM replay_sessions WHERE id = ?1 AND updated_at_ms <= ?2",
                params![entity_key, deleted_at_ms],
            )?,
            "saved_screen" => conn.execute(
                "DELETE FROM saved_screens WHERE id = ?1 AND updated_at_ms <= ?2",
                params![entity_key, deleted_at_ms],
            )?,
            "symbol_flag" => conn.execute(
                "DELETE FROM symbol_flags WHERE ticker = ?1 AND updated_at_ms <= ?2",
                params![entity_key.trim().to_ascii_uppercase(), deleted_at_ms],
            )?,
            _ => 0,
        };
        Ok(deleted)
    }

    // ─── Price / Drawing / Indicator Alerts ──────────────────────────────────

    pub fn list_alerts(&self) -> DesktopResult<Vec<PriceAlertRecord>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let mut stmt = conn.prepare(
            r#"
            SELECT id, ticker, alert_kind, condition, target_price, interval, params_json,
                   sound_enabled, message, status, frequency, cooldown_bars, last_fired_bar_ts,
                   created_at_ms, triggered_at_ms, updated_at_ms
            FROM price_alerts
            ORDER BY created_at_ms DESC
            "#,
        )?;
        let rows = stmt
            .query_map([], |r| {
                let params_raw: Option<String> = r.get(6)?;
                let params_json = params_raw.and_then(|s| serde_json::from_str::<Value>(&s).ok());
                let created_at_ms: i64 = r.get(13)?;
                let triggered_at_ms: Option<i64> = r.get(14)?;
                let raw_upd: i64 = r.get::<_, Option<i64>>(15)?.unwrap_or(0);
                let updated_at_ms = if raw_upd > 0 {
                    raw_upd
                } else {
                    triggered_at_ms.unwrap_or(created_at_ms)
                };
                Ok(PriceAlertRecord {
                    id: r.get(0)?,
                    ticker: r.get(1)?,
                    alert_kind: r
                        .get::<_, Option<String>>(2)?
                        .unwrap_or_else(default_alert_kind),
                    condition: r.get(3)?,
                    target_price: r.get(4)?,
                    interval: r.get(5)?,
                    params_json,
                    sound_enabled: r.get::<_, Option<i64>>(7)?.unwrap_or(1) != 0,
                    message: r.get(8)?,
                    status: r.get(9)?,
                    frequency: r
                        .get::<_, Option<String>>(10)?
                        .unwrap_or_else(default_alert_frequency),
                    cooldown_bars: r.get::<_, Option<i32>>(11)?.unwrap_or(0),
                    last_fired_bar_ts: r.get(12)?,
                    created_at_ms,
                    triggered_at_ms,
                    updated_at_ms,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn upsert_alert(&self, alert: &PriceAlertRecord) -> DesktopResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let params_str = alert
            .params_json
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?;
        let kind = if alert.alert_kind.trim().is_empty() {
            "price"
        } else {
            alert.alert_kind.trim()
        };
        let freq = if alert.frequency.trim().is_empty() {
            "once"
        } else {
            alert.frequency.trim()
        };
        let prev_updated_at_ms: Option<i64> = conn
            .query_row(
                "SELECT CASE WHEN updated_at_ms > 0 THEN updated_at_ms ELSE COALESCE(triggered_at_ms, created_at_ms) END FROM price_alerts WHERE id = ?1",
                params![&alert.id],
                |r| r.get(0),
            )
            .optional()?;
        let now_ms = Self::next_causal_ts_locked(&conn, "alert", &alert.id);
        let eff_updated_at_ms = match prev_updated_at_ms {
            Some(prev) => now_ms.max(prev.saturating_add(1)).max(alert.updated_at_ms),
            None => {
                if alert.updated_at_ms > 0 {
                    alert.updated_at_ms.max(alert.created_at_ms)
                } else {
                    now_ms.max(alert.effective_updated_at_ms())
                }
            }
        };
        conn.execute(
            r#"
            INSERT INTO price_alerts (
                id, ticker, alert_kind, condition, target_price, interval, params_json,
                sound_enabled, message, status, frequency, cooldown_bars, last_fired_bar_ts,
                created_at_ms, triggered_at_ms, updated_at_ms
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
            ON CONFLICT(id) DO UPDATE SET
                alert_kind = excluded.alert_kind,
                condition = excluded.condition,
                target_price = excluded.target_price,
                interval = excluded.interval,
                params_json = excluded.params_json,
                sound_enabled = excluded.sound_enabled,
                message = excluded.message,
                status = excluded.status,
                frequency = excluded.frequency,
                cooldown_bars = excluded.cooldown_bars,
                last_fired_bar_ts = excluded.last_fired_bar_ts,
                triggered_at_ms = excluded.triggered_at_ms,
                updated_at_ms = excluded.updated_at_ms
            "#,
            params![
                alert.id,
                alert.ticker.trim().to_ascii_uppercase(),
                kind,
                alert.condition,
                alert.target_price,
                alert.interval,
                params_str,
                i64::from(alert.sound_enabled),
                alert.message,
                alert.status,
                freq,
                alert.cooldown_bars.clamp(0, 500),
                alert.last_fired_bar_ts,
                alert.created_at_ms,
                alert.triggered_at_ms,
                eff_updated_at_ms,
            ],
        )?;
        Ok(())
    }

    /// Upserts a remote synced `PriceAlertRecord` preserving its exact `effective_updated_at_ms()`
    /// and enforcing strict `>` LWW (`excluded.updated_at_ms > local_effective_updated_at_ms`) so
    /// stale peer snapshots (`T1 == T1`) NEVER overwrite local price/status edits (`[P0-10a]`).
    pub fn upsert_alert_from_sync(&self, alert: &PriceAlertRecord) -> DesktopResult<bool> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let params_str = alert
            .params_json
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?;
        let kind = if alert.alert_kind.trim().is_empty() {
            "price"
        } else {
            alert.alert_kind.trim()
        };
        let freq = if alert.frequency.trim().is_empty() {
            "once"
        } else {
            alert.frequency.trim()
        };
        let eff_updated_at_ms = alert.effective_updated_at_ms();
        let affected = conn.execute(
            r#"
            INSERT INTO price_alerts (
                id, ticker, alert_kind, condition, target_price, interval, params_json,
                sound_enabled, message, status, frequency, cooldown_bars, last_fired_bar_ts,
                created_at_ms, triggered_at_ms, updated_at_ms
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
            ON CONFLICT(id) DO UPDATE SET
                alert_kind = excluded.alert_kind,
                condition = excluded.condition,
                target_price = excluded.target_price,
                interval = excluded.interval,
                params_json = excluded.params_json,
                sound_enabled = excluded.sound_enabled,
                message = excluded.message,
                status = excluded.status,
                frequency = excluded.frequency,
                cooldown_bars = excluded.cooldown_bars,
                last_fired_bar_ts = excluded.last_fired_bar_ts,
                triggered_at_ms = excluded.triggered_at_ms,
                updated_at_ms = excluded.updated_at_ms
            WHERE excluded.updated_at_ms > CASE
                WHEN price_alerts.updated_at_ms > 0 THEN price_alerts.updated_at_ms
                ELSE COALESCE(price_alerts.triggered_at_ms, price_alerts.created_at_ms)
            END
            "#,
            params![
                alert.id,
                alert.ticker.trim().to_ascii_uppercase(),
                kind,
                alert.condition,
                alert.target_price,
                alert.interval,
                params_str,
                i64::from(alert.sound_enabled),
                alert.message,
                alert.status,
                freq,
                alert.cooldown_bars.clamp(0, 500),
                alert.last_fired_bar_ts,
                alert.created_at_ms,
                alert.triggered_at_ms,
                eff_updated_at_ms,
            ],
        )?;
        Ok(affected > 0)
    }

    pub fn set_alert_status(
        &self,
        id: &str,
        status: &str,
        triggered_at_ms: Option<i64>,
    ) -> DesktopResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let prev_updated_at_ms: i64 = conn
            .query_row(
                "SELECT CASE WHEN updated_at_ms > 0 THEN updated_at_ms ELSE COALESCE(triggered_at_ms, created_at_ms) END FROM price_alerts WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(0);
        let now_ms = chrono::Utc::now().timestamp_millis();
        let next_updated_at_ms = now_ms
            .max(prev_updated_at_ms.saturating_add(1))
            .max(triggered_at_ms.unwrap_or(0));
        conn.execute(
            "UPDATE price_alerts SET status = ?2, triggered_at_ms = COALESCE(?3, triggered_at_ms), updated_at_ms = ?4 WHERE id = ?1",
            params![id, status, triggered_at_ms, next_updated_at_ms],
        )?;
        Ok(())
    }

    pub fn record_alert_fire(
        &self,
        alert: &PriceAlertRecord,
        next_status: &str,
        bar_timestamp_ms: i64,
        trigger_price: f64,
        delivered_channels: &str,
    ) -> DesktopResult<AlertTriggerLogRecord> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let prev_updated_at_ms: i64 = conn
            .query_row(
                "SELECT CASE WHEN updated_at_ms > 0 THEN updated_at_ms ELSE COALESCE(triggered_at_ms, created_at_ms) END FROM price_alerts WHERE id = ?1",
                params![&alert.id],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or_else(|| alert.effective_updated_at_ms());
        let now_ms = chrono::Utc::now().timestamp_millis();
        let next_updated_at_ms = now_ms
            .max(prev_updated_at_ms.saturating_add(1))
            .max(alert.effective_updated_at_ms().saturating_add(1));
        conn.execute(
            "UPDATE price_alerts SET status = ?2, triggered_at_ms = ?3, last_fired_bar_ts = ?4, updated_at_ms = ?5 WHERE id = ?1",
            params![
                &alert.id,
                next_status,
                now_ms,
                bar_timestamp_ms,
                next_updated_at_ms
            ],
        )?;
        let log = AlertTriggerLogRecord {
            id: format!("alog_{}_{}", now_ms, uuid::Uuid::new_v4().simple()),
            alert_id: alert.id.clone(),
            ticker: alert.ticker.clone(),
            alert_kind: alert.alert_kind.clone(),
            condition: alert.condition.clone(),
            trigger_price,
            bar_timestamp_ms,
            triggered_at_ms: now_ms,
            message: alert.message.clone(),
            delivered_channels: delivered_channels.to_owned(),
        };
        conn.execute(
            r#"
            INSERT INTO alert_trigger_log (
                id, alert_id, ticker, alert_kind, condition, trigger_price,
                bar_timestamp_ms, triggered_at_ms, message, delivered_channels
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
            "#,
            params![
                &log.id,
                &log.alert_id,
                &log.ticker,
                &log.alert_kind,
                &log.condition,
                log.trigger_price,
                log.bar_timestamp_ms,
                log.triggered_at_ms,
                &log.message,
                &log.delivered_channels,
            ],
        )?;
        // Keep bounded history (500 latest log rows)
        let _ = conn.execute(
            "DELETE FROM alert_trigger_log WHERE id NOT IN (SELECT id FROM alert_trigger_log ORDER BY triggered_at_ms DESC LIMIT 500)",
            [],
        );
        Ok(log)
    }

    pub fn list_alert_trigger_logs(
        &self,
        limit: usize,
    ) -> DesktopResult<Vec<AlertTriggerLogRecord>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let mut stmt = conn.prepare(
            r#"
            SELECT id, alert_id, ticker, alert_kind, condition, trigger_price,
                   bar_timestamp_ms, triggered_at_ms, message, delivered_channels
            FROM alert_trigger_log
            ORDER BY triggered_at_ms DESC
            LIMIT ?1
            "#,
        )?;
        let rows = stmt
            .query_map(params![limit.clamp(1, 500) as i64], |r| {
                Ok(AlertTriggerLogRecord {
                    id: r.get(0)?,
                    alert_id: r.get(1)?,
                    ticker: r.get(2)?,
                    alert_kind: r.get(3)?,
                    condition: r.get(4)?,
                    trigger_price: r.get(5)?,
                    bar_timestamp_ms: r.get(6)?,
                    triggered_at_ms: r.get(7)?,
                    message: r.get(8)?,
                    delivered_channels: r.get(9)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn clear_alert_trigger_logs(&self) -> DesktopResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        conn.execute("DELETE FROM alert_trigger_log", [])?;
        Ok(())
    }

    pub fn delete_alert(&self, id: &str) -> DesktopResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let now_ms = chrono::Utc::now().timestamp_millis();
        conn.execute("DELETE FROM price_alerts WHERE id = ?1", params![id])?;
        let _ = conn.execute(
            r#"
            INSERT INTO sync_tombstones (entity_kind, entity_key, deleted_at_ms)
            VALUES ('alert', ?1, ?2)
            ON CONFLICT(entity_kind, entity_key) DO UPDATE SET deleted_at_ms = MAX(deleted_at_ms, excluded.deleted_at_ms)
            "#,
            params![id, now_ms],
        );
        Ok(())
    }

    // ─── Trade Journal Annotations ───────────────────────────────────────────

    pub fn list_journal_annotations(
        &self,
        ticker: &str,
    ) -> DesktopResult<Vec<JournalAnnotationRecord>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let normalized = ticker.trim().to_ascii_uppercase();
        let mut stmt = conn.prepare(
            r#"
            SELECT trade_id, ticker, setup_tag, mistake_tag, note, checklist_json, updated_at_ms
            FROM journal_annotations
            WHERE ticker = ?1
            ORDER BY trade_id DESC
            "#,
        )?;
        let rows = stmt
            .query_map(params![normalized], |r| {
                let ck_raw: Option<String> = r.get(5)?;
                Ok(JournalAnnotationRecord {
                    trade_id: r.get::<_, i64>(0)?.max(0) as u64,
                    ticker: r.get(1)?,
                    setup_tag: r.get(2)?,
                    mistake_tag: r.get(3)?,
                    note: r.get(4)?,
                    checklist_json: ck_raw.and_then(|s| serde_json::from_str::<Value>(&s).ok()),
                    updated_at_ms: r.get(6)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn upsert_journal_annotation(
        &self,
        ticker: &str,
        trade_id: u64,
        setup_tag: &str,
        mistake_tag: &str,
        note: &str,
    ) -> DesktopResult<JournalAnnotationRecord> {
        self.upsert_journal_annotation_full(ticker, trade_id, setup_tag, mistake_tag, note, None)
    }

    pub fn upsert_journal_annotation_full(
        &self,
        ticker: &str,
        trade_id: u64,
        setup_tag: &str,
        mistake_tag: &str,
        note: &str,
        checklist_json: Option<Value>,
    ) -> DesktopResult<JournalAnnotationRecord> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let normalized = ticker.trim().to_ascii_uppercase();
        let now_ms = chrono::Utc::now().timestamp_millis();
        let ck_str = checklist_json
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?;
        conn.execute(
            r#"
            INSERT INTO journal_annotations (trade_id, ticker, setup_tag, mistake_tag, note, checklist_json, updated_at_ms)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            ON CONFLICT(ticker, trade_id) DO UPDATE SET
                setup_tag = excluded.setup_tag,
                mistake_tag = excluded.mistake_tag,
                note = excluded.note,
                checklist_json = COALESCE(excluded.checklist_json, journal_annotations.checklist_json),
                updated_at_ms = excluded.updated_at_ms
            "#,
            params![trade_id as i64, &normalized, setup_tag, mistake_tag, note, ck_str, now_ms],
        )?;
        Ok(JournalAnnotationRecord {
            trade_id,
            ticker: normalized,
            setup_tag: setup_tag.to_owned(),
            mistake_tag: mistake_tag.to_owned(),
            note: note.to_owned(),
            checklist_json,
            updated_at_ms: now_ms,
        })
    }

    /// Purges all persisted journal annotations and Nukida rule-violation audits for `ticker`
    /// when resetting the Paper Broker account (`BUG-V32-018`), keeping `PaperBroker Journal`
    /// and `Twin-Track Arena` quarantined trade counts 100% synchronized.
    pub fn clear_broker_journal_state_for_ticker(&self, ticker: &str) -> DesktopResult<()> {
        let normalized = ticker.trim().to_ascii_uppercase();
        if normalized.is_empty() {
            return Ok(());
        }
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        conn.execute(
            "DELETE FROM journal_annotations WHERE UPPER(ticker) = ?1",
            params![&normalized],
        )?;
        conn.execute(
            "DELETE FROM nukida_journal_audits WHERE UPPER(ticker) = ?1",
            params![&normalized],
        )?;
        Ok(())
    }

    pub fn upsert_nukida_audit(
        &self,
        raw: sumi_core::journal::NukidaFactorAuditRecord,
    ) -> DesktopResult<sumi_core::journal::NukidaFactorAuditRecord> {
        let mut rec = raw.sanitized();
        rec.ticker = rec.ticker.trim().to_ascii_uppercase();
        rec.updated_at_ms = chrono::Utc::now().timestamp_millis();
        let trig_str = match rec.entry_trigger {
            sumi_core::journal::NukidaEntryTriggerKind::Early => "early",
            sumi_core::journal::NukidaEntryTriggerKind::MarketClose => "market_close",
            sumi_core::journal::NukidaEntryTriggerKind::LimitRetest => "limit_retest",
        };
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        conn.execute(
            r#"
            INSERT INTO nukida_journal_audits (
                ticker, trade_id, entry_trigger, internal_factors_mask, external_factors_mask,
                mfe_max_r_before_sl, realized_r, net_pnl, is_rule_violation_quarantined,
                violation_reason, updated_at_ms
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
            ON CONFLICT(ticker, trade_id) DO UPDATE SET
                entry_trigger = excluded.entry_trigger,
                internal_factors_mask = excluded.internal_factors_mask,
                external_factors_mask = excluded.external_factors_mask,
                mfe_max_r_before_sl = excluded.mfe_max_r_before_sl,
                realized_r = excluded.realized_r,
                net_pnl = excluded.net_pnl,
                is_rule_violation_quarantined = excluded.is_rule_violation_quarantined,
                violation_reason = excluded.violation_reason,
                updated_at_ms = excluded.updated_at_ms
            "#,
            params![
                &rec.ticker,
                rec.trade_id as i64,
                trig_str,
                i64::from(rec.internal_factors_mask),
                i64::from(rec.external_factors_mask),
                rec.mfe_max_r_before_sl,
                rec.realized_r,
                rec.net_pnl,
                i64::from(rec.is_rule_violation_quarantined),
                &rec.violation_reason,
                rec.updated_at_ms,
            ],
        )?;
        Ok(rec)
    }

    pub fn list_nukida_audits(
        &self,
        ticker: &str,
    ) -> DesktopResult<Vec<sumi_core::journal::NukidaFactorAuditRecord>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let norm = ticker.trim().to_ascii_uppercase();
        let mut stmt = conn.prepare(
            r#"
            SELECT trade_id, ticker, entry_trigger, internal_factors_mask, external_factors_mask,
                   mfe_max_r_before_sl, realized_r, net_pnl, is_rule_violation_quarantined,
                   violation_reason, updated_at_ms
            FROM nukida_journal_audits
            WHERE ticker = ?1
            ORDER BY trade_id ASC
            "#,
        )?;
        let rows = stmt
            .query_map(params![norm], |r| {
                let trig_raw: String = r.get(2)?;
                let entry_trigger = match trig_raw.as_str() {
                    "early" => sumi_core::journal::NukidaEntryTriggerKind::Early,
                    "limit_retest" => sumi_core::journal::NukidaEntryTriggerKind::LimitRetest,
                    _ => sumi_core::journal::NukidaEntryTriggerKind::MarketClose,
                };
                Ok(sumi_core::journal::NukidaFactorAuditRecord {
                    trade_id: r.get::<_, i64>(0)?.max(0) as u64,
                    ticker: r.get(1)?,
                    entry_trigger,
                    internal_factors_mask: (r.get::<_, i64>(3)? & 0x7F) as u8,
                    external_factors_mask: (r.get::<_, i64>(4)? & 0x3F) as u8,
                    mfe_max_r_before_sl: r.get(5)?,
                    realized_r: r.get(6)?,
                    net_pnl: r.get(7)?,
                    is_rule_violation_quarantined: r.get::<_, i64>(8)? != 0,
                    violation_reason: r.get(9)?,
                    updated_at_ms: r.get(10)?,
                }
                .sanitized())
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn list_all_nukida_audits(
        &self,
        limit: usize,
    ) -> DesktopResult<Vec<sumi_core::journal::NukidaFactorAuditRecord>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let mut stmt = conn.prepare(
            r#"
            SELECT trade_id, ticker, entry_trigger, internal_factors_mask, external_factors_mask,
                   mfe_max_r_before_sl, realized_r, net_pnl, is_rule_violation_quarantined,
                   violation_reason, updated_at_ms
            FROM nukida_journal_audits
            ORDER BY updated_at_ms DESC, ticker ASC, trade_id ASC
            LIMIT ?1
            "#,
        )?;
        let mut rows = stmt
            .query_map(params![limit.clamp(1, 500) as i64], |r| {
                let trig_raw: String = r.get(2)?;
                let entry_trigger = match trig_raw.as_str() {
                    "early" => sumi_core::journal::NukidaEntryTriggerKind::Early,
                    "limit_retest" => sumi_core::journal::NukidaEntryTriggerKind::LimitRetest,
                    _ => sumi_core::journal::NukidaEntryTriggerKind::MarketClose,
                };
                Ok(sumi_core::journal::NukidaFactorAuditRecord {
                    trade_id: r.get::<_, i64>(0)?.max(0) as u64,
                    ticker: r.get(1)?,
                    entry_trigger,
                    internal_factors_mask: (r.get::<_, i64>(3)? & 0x7F) as u8,
                    external_factors_mask: (r.get::<_, i64>(4)? & 0x3F) as u8,
                    mfe_max_r_before_sl: r.get(5)?,
                    realized_r: r.get(6)?,
                    net_pnl: r.get(7)?,
                    is_rule_violation_quarantined: r.get::<_, i64>(8)? != 0,
                    violation_reason: r.get(9)?,
                    updated_at_ms: r.get(10)?,
                }
                .sanitized())
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows.retain(|rec| !is_ephemeral_blind_ticker(&rec.ticker));
        rows.sort_by(|a, b| {
            a.ticker
                .cmp(&b.ticker)
                .then_with(|| a.trade_id.cmp(&b.trade_id))
        });
        Ok(rows)
    }

    pub fn upsert_nukida_audit_with_ts(
        &self,
        raw: &sumi_core::journal::NukidaFactorAuditRecord,
    ) -> DesktopResult<bool> {
        let mut rec = raw.clone().sanitized();
        rec.ticker = rec.ticker.trim().to_ascii_uppercase();
        if rec.ticker.is_empty() || is_ephemeral_blind_ticker(&rec.ticker) {
            return Ok(false);
        }
        let trig_str = match rec.entry_trigger {
            sumi_core::journal::NukidaEntryTriggerKind::Early => "early",
            sumi_core::journal::NukidaEntryTriggerKind::MarketClose => "market_close",
            sumi_core::journal::NukidaEntryTriggerKind::LimitRetest => "limit_retest",
        };
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let affected = conn.execute(
            r#"
            INSERT INTO nukida_journal_audits (
                ticker, trade_id, entry_trigger, internal_factors_mask, external_factors_mask,
                mfe_max_r_before_sl, realized_r, net_pnl, is_rule_violation_quarantined,
                violation_reason, updated_at_ms
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
            ON CONFLICT(ticker, trade_id) DO UPDATE SET
                entry_trigger = excluded.entry_trigger,
                internal_factors_mask = excluded.internal_factors_mask,
                external_factors_mask = excluded.external_factors_mask,
                mfe_max_r_before_sl = excluded.mfe_max_r_before_sl,
                realized_r = excluded.realized_r,
                net_pnl = excluded.net_pnl,
                is_rule_violation_quarantined = excluded.is_rule_violation_quarantined,
                violation_reason = excluded.violation_reason,
                updated_at_ms = excluded.updated_at_ms
            WHERE excluded.updated_at_ms > nukida_journal_audits.updated_at_ms
            "#,
            params![
                &rec.ticker,
                rec.trade_id as i64,
                trig_str,
                i64::from(rec.internal_factors_mask),
                i64::from(rec.external_factors_mask),
                rec.mfe_max_r_before_sl,
                rec.realized_r,
                rec.net_pnl,
                i64::from(rec.is_rule_violation_quarantined),
                &rec.violation_reason,
                rec.updated_at_ms,
            ],
        )?;
        Ok(affected > 0)
    }

    pub fn upsert_dojo_static_sample_from_sync(
        &self,
        sample: &sumi_core::dojo::DojoStaticSampleTag,
    ) -> DesktopResult<bool> {
        if sample.id.trim().is_empty() {
            return Ok(false);
        }
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let affected = conn.execute(
            r#"
            INSERT INTO dojo_static_samples (
                id, alias_or_ticker, cursor_bar_index, pattern_tag, entry_mode, estimated_rr, note, created_at_ms
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
            ON CONFLICT(id) DO UPDATE SET
                alias_or_ticker = excluded.alias_or_ticker,
                cursor_bar_index = excluded.cursor_bar_index,
                pattern_tag = excluded.pattern_tag,
                entry_mode = excluded.entry_mode,
                estimated_rr = excluded.estimated_rr,
                note = excluded.note,
                created_at_ms = excluded.created_at_ms
            WHERE excluded.created_at_ms >= dojo_static_samples.created_at_ms
            "#,
            params![
                sample.id.trim(),
                &sample.alias_or_ticker,
                sample.cursor_bar_index as i64,
                &sample.pattern_tag,
                &sample.entry_mode,
                sample.estimated_rr,
                &sample.note,
                sample.created_at_ms,
            ],
        )?;
        Ok(affected > 0)
    }

    pub fn save_dojo_static_sample(
        &self,
        sample: &sumi_core::dojo::DojoStaticSampleTag,
    ) -> DesktopResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        conn.execute(
            r#"
            INSERT INTO dojo_static_samples (
                id, alias_or_ticker, cursor_bar_index, pattern_tag, entry_mode, estimated_rr, note, created_at_ms
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
            ON CONFLICT(id) DO UPDATE SET
                pattern_tag = excluded.pattern_tag,
                entry_mode = excluded.entry_mode,
                estimated_rr = excluded.estimated_rr,
                note = excluded.note
            "#,
            params![
                &sample.id,
                &sample.alias_or_ticker,
                sample.cursor_bar_index as i64,
                &sample.pattern_tag,
                &sample.entry_mode,
                sample.estimated_rr,
                &sample.note,
                sample.created_at_ms,
            ],
        )?;
        Ok(())
    }

    pub fn list_dojo_static_samples(
        &self,
        limit: usize,
    ) -> DesktopResult<Vec<sumi_core::dojo::DojoStaticSampleTag>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let mut stmt = conn.prepare(
            r#"
            SELECT id, alias_or_ticker, cursor_bar_index, pattern_tag, entry_mode, estimated_rr, note, created_at_ms
            FROM dojo_static_samples
            ORDER BY created_at_ms DESC
            LIMIT ?1
            "#,
        )?;
        let rows = stmt
            .query_map(params![limit.clamp(1, 500) as i64], |r| {
                Ok(sumi_core::dojo::DojoStaticSampleTag {
                    id: r.get(0)?,
                    alias_or_ticker: r.get(1)?,
                    cursor_bar_index: r.get::<_, i64>(2)?.max(0) as usize,
                    pattern_tag: r.get(3)?,
                    entry_mode: r.get(4)?,
                    estimated_rr: r.get(5)?,
                    note: r.get(6)?,
                    created_at_ms: r.get(7)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    // ─── Indicator Templates (User-Saved Custom Templates; V4.6 Built-In Presets Live in `[Mẫu v4 ▾]`) ──

    fn legacy_v22_seeded_indicator_templates() -> Vec<IndicatorTemplateRecord> {
        let spec = |id: &str, name: &str, pane_id: &str, is_main: bool, calc_params: Vec<f64>| {
            SavedIndicatorSpec {
                id: id.to_owned(),
                name: name.to_owned(),
                pane_id: pane_id.to_owned(),
                is_main,
                calc_params,
                visible: true,
                styles: None,
                collapsed: None,
                pane_height_px: None,
            }
        };
        vec![
            IndicatorTemplateRecord {
                id: "tpl_qmv_core_kt01".to_owned(),
                name: "1. QMV Cốt Lõi — Giá Lượng & Xu Hướng (KT01)".to_owned(),
                description:
                    "MA (20, 50, 100, 200) + Bollinger (20, 2) + Khối lượng (MA5, MA20) + RSI (14)"
                        .to_owned(),
                indicators: vec![
                    spec("tpl_ma_kt01", "MA", "candle_pane", true, vec![20.0, 50.0, 100.0, 200.0]),
                    spec("tpl_boll_kt01", "BOLL", "candle_pane", true, vec![20.0, 2.0]),
                    spec("tpl_vol_kt01", "VOL", "pane_vol", false, vec![5.0, 20.0]),
                    spec("tpl_rsi_kt01", "RSI", "pane_rsi", false, vec![14.0]),
                ],
                updated_at_ms: 0,
            },
            IndicatorTemplateRecord {
                id: "tpl_qmv_ichimoku_v7".to_owned(),
                name: "2. QMV Ichimoku V7 & Phân Kỳ".to_owned(),
                description:
                    "Mây Ichimoku chuẩn QMV V7 (6, 18, 36, 18) + MA (50, 200) + VOL (5, 20) + CCI (14) + MACD (12, 26, 9)"
                        .to_owned(),
                indicators: vec![
                    spec("tpl_ichi_v7", "ICHIMOKU", "candle_pane", true, vec![6.0, 18.0, 36.0, 18.0]),
                    spec("tpl_ma_v7", "MA", "candle_pane", true, vec![50.0, 200.0]),
                    spec("tpl_vol_v7", "VOL", "pane_vol", false, vec![5.0, 20.0]),
                    spec("tpl_cci_v7", "CCI", "pane_cci", false, vec![14.0]),
                    spec("tpl_macd_v7", "MACD", "pane_macd", false, vec![12.0, 26.0, 9.0]),
                ],
                updated_at_ms: 0,
            },
            IndicatorTemplateRecord {
                id: "tpl_qmv_flow_cycle".to_owned(),
                name: "3. QMV Chu Kỳ Dòng Tiền T+ / Sóng (OHLCV Proxy)".to_owned(),
                description:
                    "MA (20, 50) + VOL (5, 20) + Chu kỳ Dòng tiền QMV Proxy (3, 5, 10, 20) + Sức mạnh RS vs VNINDEX"
                        .to_owned(),
                indicators: vec![
                    spec("tpl_ma_flow", "MA", "candle_pane", true, vec![20.0, 50.0]),
                    spec("tpl_vol_flow", "VOL", "pane_vol", false, vec![5.0, 20.0]),
                    spec("tpl_qmv_flow", "QMV_FLOW", "pane_qmv_flow", false, vec![3.0, 5.0, 10.0, 20.0]),
                    spec("tpl_rs_vnindex", "RS_VNINDEX", "pane_rs", false, vec![20.0]),
                ],
                updated_at_ms: 0,
            },
            IndicatorTemplateRecord {
                id: "tpl_qmv_safe_bottom".to_owned(),
                name: "4. QMV Bắt Đáy An Toàn & Tái Cân Bằng (DT1/DT2)".to_owned(),
                description:
                    "Bollinger (20, 2) + MA (20, 50, 200) + VOL (5, 20) + RSI (14) + MACD (12, 26, 9) tìm phân kỳ đáy"
                        .to_owned(),
                indicators: vec![
                    spec("tpl_boll_bot", "BOLL", "candle_pane", true, vec![20.0, 2.0]),
                    spec("tpl_ma_bot", "MA", "candle_pane", true, vec![20.0, 50.0, 200.0]),
                    spec("tpl_vol_bot", "VOL", "pane_vol", false, vec![5.0, 20.0]),
                    spec("tpl_rsi_bot", "RSI", "pane_rsi", false, vec![14.0]),
                    spec("tpl_macd_bot", "MACD", "pane_macd", false, vec![12.0, 26.0, 9.0]),
                ],
                updated_at_ms: 0,
            },
        ]
    }

    fn is_unmodified_legacy_v22_template(existing: &IndicatorTemplateRecord) -> bool {
        Self::legacy_v22_seeded_indicator_templates()
            .iter()
            .any(|legacy| {
                legacy.id == existing.id
                    && legacy.name == existing.name
                    && legacy.indicators.len() == existing.indicators.len()
                    && legacy
                        .indicators
                        .iter()
                        .zip(existing.indicators.iter())
                        .all(|(a, b)| {
                            a.id == b.id
                                && a.name == b.name
                                && a.pane_id == b.pane_id
                                && a.is_main == b.is_main
                                && a.calc_params == b.calc_params
                        })
            })
    }

    /// One-time non-destructive upgrade for existing desktop workspaces so legacy non-QMV
    /// default watchlists (`wl_crypto`, `wl_global`, `wl_vn30`) and pre-QMV templates
    /// (`tpl_vn30f_scalp`, etc.) are cleaned up while preserving user custom records.
    fn migrate_qmv_workstation_v1(&self) -> DesktopResult<()> {
        if self.get_kv(QMV_WORKSTATION_MIGRATION_KEY)?.is_some() {
            return Ok(());
        }

        {
            let mut conn = self.conn.lock().map_err(|_| {
                DesktopError::Internal("workspace sqlite mutex poisoned".to_owned())
            })?;
            let tx = conn.transaction()?;
            tx.execute(
                "DELETE FROM watchlists WHERE id IN ('wl_crypto', 'wl_global', 'wl_vn30')",
                [],
            )?;
            for (id, name, sort_order, tickers) in Self::default_qmv_watchlists() {
                tx.execute(
                    r#"
                    INSERT INTO watchlists (id, name, sort_order)
                    VALUES (?1, ?2, ?3)
                    ON CONFLICT(id) DO UPDATE SET
                        name = excluded.name,
                        sort_order = excluded.sort_order
                    "#,
                    params![id, name, sort_order],
                )?;
                tx.execute(
                    "DELETE FROM watchlist_items WHERE watchlist_id = ?1",
                    params![id],
                )?;
                for (idx, ticker) in tickers.iter().enumerate() {
                    tx.execute(
                        "INSERT INTO watchlist_items (watchlist_id, ticker, sort_order, added_at_ms) VALUES (?1, ?2, ?3, 1)",
                        params![id, ticker, idx as i32],
                    )?;
                }
            }

            tx.execute(
                "DELETE FROM indicator_templates WHERE id IN ('tpl_vn_price_action', 'tpl_ichimoku_pro', 'tpl_vn30f_scalp')",
                [],
            )?;
            tx.commit()?;
        }

        self.set_kv(QMV_WORKSTATION_MIGRATION_KEY, &serde_json::json!(true))?;
        Ok(())
    }

    /// One-time idempotent `Sumi v4.6` migration removing unmodified legacy v2.2 seeded templates
    /// (`tpl_qmv_core_kt01`, `tpl_qmv_ichimoku_v7`, `tpl_qmv_flow_cycle`, `tpl_qmv_safe_bottom`)
    /// so deprecated `S2` bottom-fishing presets never masquerade under `"Mẫu cá nhân đã lưu"`,
    /// while preserving any user-created or user-customized template untouched.
    fn migrate_qmv_workstation_v46_templates(&self) -> DesktopResult<()> {
        if self
            .get_kv(QMV_WORKSTATION_V46_TEMPLATES_MIGRATION_KEY)?
            .is_some()
        {
            return Ok(());
        }

        let current_templates = self.list_indicator_templates()?;
        let to_remove: Vec<(String, i64)> = current_templates
            .into_iter()
            .filter(Self::is_unmodified_legacy_v22_template)
            .map(|t| (t.id, t.updated_at_ms))
            .collect();

        if !to_remove.is_empty() {
            let now_ms = chrono::Utc::now().timestamp_millis();
            let mut conn = self.conn.lock().map_err(|_| {
                DesktopError::Internal("workspace sqlite mutex poisoned".to_owned())
            })?;
            let tx = conn.transaction()?;
            for (tpl_id, prev_ts) in to_remove {
                tx.execute(
                    "DELETE FROM indicator_templates WHERE id = ?1",
                    params![tpl_id],
                )?;
                let tomb_ts = now_ms.max(prev_ts.saturating_add(1));
                let _ = tx.execute(
                    r#"
                    INSERT INTO sync_tombstones (entity_kind, entity_key, deleted_at_ms)
                    VALUES ('indicator_template', ?1, ?2)
                    ON CONFLICT(entity_kind, entity_key) DO UPDATE SET deleted_at_ms = MAX(deleted_at_ms, excluded.deleted_at_ms)
                    "#,
                    params![tpl_id, tomb_ts],
                );
            }
            tx.commit()?;
        }

        self.set_kv(
            QMV_WORKSTATION_V46_TEMPLATES_MIGRATION_KEY,
            &serde_json::json!(true),
        )?;
        Ok(())
    }

    pub fn list_indicator_templates(&self) -> DesktopResult<Vec<IndicatorTemplateRecord>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let mut stmt = conn.prepare(
            "SELECT id, name, description, indicators_json, updated_at_ms FROM indicator_templates ORDER BY updated_at_ms DESC, name ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                let raw: String = r.get(3)?;
                let indicators: Vec<SavedIndicatorSpec> =
                    serde_json::from_str(&raw).unwrap_or_default();
                Ok(IndicatorTemplateRecord {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    description: r.get(2)?,
                    indicators,
                    updated_at_ms: r.get(4)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn save_indicator_template(
        &self,
        tpl: &IndicatorTemplateRecord,
    ) -> DesktopResult<IndicatorTemplateRecord> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let now_ms = Self::next_causal_ts_locked(&conn, "indicator_template", &tpl.id);
        let json_str = serde_json::to_string(&tpl.indicators)?;
        conn.execute(
            r#"
            INSERT INTO indicator_templates (id, name, description, indicators_json, updated_at_ms)
            VALUES (?1, ?2, ?3, ?4, ?5)
            ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                description = excluded.description,
                indicators_json = excluded.indicators_json,
                updated_at_ms = excluded.updated_at_ms
            "#,
            params![tpl.id, tpl.name, tpl.description, json_str, now_ms],
        )?;
        let mut saved = tpl.clone();
        saved.updated_at_ms = now_ms;
        Ok(saved)
    }

    pub fn delete_indicator_template(&self, id: &str) -> DesktopResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let now_ms = chrono::Utc::now().timestamp_millis();
        conn.execute("DELETE FROM indicator_templates WHERE id = ?1", params![id])?;
        let _ = conn.execute(
            r#"
            INSERT INTO sync_tombstones (entity_kind, entity_key, deleted_at_ms)
            VALUES ('indicator_template', ?1, ?2)
            ON CONFLICT(entity_kind, entity_key) DO UPDATE SET deleted_at_ms = MAX(deleted_at_ms, excluded.deleted_at_ms)
            "#,
            params![id, now_ms],
        );
        Ok(())
    }

    // ─── Saved Bar Replay Sessions (v2.2) ────────────────────────────────────

    pub fn list_replay_sessions(&self) -> DesktopResult<Vec<SavedReplaySessionRecord>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let mut stmt = conn.prepare(
            r#"
            SELECT id, name, ticker, base_interval, tracked_intervals, cursor_timestamp_ms,
                   speed_multiplier, blind_mode, broker_snapshot_json, updated_at_ms
            FROM replay_sessions
            ORDER BY updated_at_ms DESC
            "#,
        )?;
        let rows = stmt
            .query_map([], |r| {
                let ivs_raw: String = r.get(4)?;
                let tracked_intervals: Vec<String> =
                    serde_json::from_str(&ivs_raw).unwrap_or_default();
                let broker_raw: Option<String> = r.get(8)?;
                let broker_snapshot_json =
                    broker_raw.and_then(|s| serde_json::from_str::<Value>(&s).ok());
                Ok(SavedReplaySessionRecord {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    ticker: r.get(2)?,
                    base_interval: r.get(3)?,
                    tracked_intervals,
                    cursor_timestamp_ms: r.get(5)?,
                    speed_multiplier: r.get(6)?,
                    blind_mode: r.get::<_, i64>(7)? != 0,
                    broker_snapshot_json,
                    updated_at_ms: r.get(9)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn get_replay_session(&self, id: &str) -> DesktopResult<Option<SavedReplaySessionRecord>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let row = conn
            .query_row(
                r#"
                SELECT id, name, ticker, base_interval, tracked_intervals, cursor_timestamp_ms,
                       speed_multiplier, blind_mode, broker_snapshot_json, updated_at_ms
                FROM replay_sessions
                WHERE id = ?1
                "#,
                params![id],
                |r| {
                    let ivs_raw: String = r.get(4)?;
                    let tracked_intervals: Vec<String> =
                        serde_json::from_str(&ivs_raw).unwrap_or_default();
                    let broker_raw: Option<String> = r.get(8)?;
                    let broker_snapshot_json =
                        broker_raw.and_then(|s| serde_json::from_str::<Value>(&s).ok());
                    Ok(SavedReplaySessionRecord {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        ticker: r.get(2)?,
                        base_interval: r.get(3)?,
                        tracked_intervals,
                        cursor_timestamp_ms: r.get(5)?,
                        speed_multiplier: r.get(6)?,
                        blind_mode: r.get::<_, i64>(7)? != 0,
                        broker_snapshot_json,
                        updated_at_ms: r.get(9)?,
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    pub fn save_replay_session(
        &self,
        session: &SavedReplaySessionRecord,
    ) -> DesktopResult<SavedReplaySessionRecord> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let now_ms = Self::next_causal_ts_locked(&conn, "replay_session", &session.id);
        let ivs_json = serde_json::to_string(&session.tracked_intervals)?;
        let broker_str = session
            .broker_snapshot_json
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?;
        conn.execute(
            r#"
            INSERT INTO replay_sessions (
                id, name, ticker, base_interval, tracked_intervals, cursor_timestamp_ms,
                speed_multiplier, blind_mode, broker_snapshot_json, updated_at_ms
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
            ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                ticker = excluded.ticker,
                base_interval = excluded.base_interval,
                tracked_intervals = excluded.tracked_intervals,
                cursor_timestamp_ms = excluded.cursor_timestamp_ms,
                speed_multiplier = excluded.speed_multiplier,
                blind_mode = excluded.blind_mode,
                broker_snapshot_json = excluded.broker_snapshot_json,
                updated_at_ms = excluded.updated_at_ms
            "#,
            params![
                session.id,
                session.name,
                session.ticker.trim().to_ascii_uppercase(),
                session.base_interval,
                ivs_json,
                session.cursor_timestamp_ms,
                session.speed_multiplier,
                i64::from(session.blind_mode),
                broker_str,
                now_ms,
            ],
        )?;
        let mut saved = session.clone();
        saved.updated_at_ms = now_ms;
        Ok(saved)
    }

    pub fn delete_replay_session(&self, id: &str) -> DesktopResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let now_ms = chrono::Utc::now().timestamp_millis();
        conn.execute("DELETE FROM replay_sessions WHERE id = ?1", params![id])?;
        let _ = conn.execute(
            r#"
            INSERT INTO sync_tombstones (entity_kind, entity_key, deleted_at_ms)
            VALUES ('replay_session', ?1, ?2)
            ON CONFLICT(entity_kind, entity_key) DO UPDATE SET deleted_at_ms = MAX(deleted_at_ms, excluded.deleted_at_ms)
            "#,
            params![id, now_ms],
        );
        Ok(())
    }

    // ─── Cross-Device Workspace Sync Helpers (v3.0) ──────────────────────────

    pub fn list_all_kv(&self) -> DesktopResult<Vec<KvRecord>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let mut stmt =
            conn.prepare("SELECT key, value_json, updated_at_ms FROM kv_store ORDER BY key ASC")?;
        let rows = stmt
            .query_map([], |r| {
                let raw: String = r.get(1)?;
                let value: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
                Ok(KvRecord {
                    key: r.get(0)?,
                    value,
                    updated_at_ms: r.get(2)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn set_kv_with_ts(
        &self,
        key: &str,
        value: &Value,
        updated_at_ms: i64,
    ) -> DesktopResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let json = serde_json::to_string(value)?;
        conn.execute(
            r#"
            INSERT INTO kv_store (key, value_json, updated_at_ms)
            VALUES (?1, ?2, ?3)
            ON CONFLICT(key) DO UPDATE SET
                value_json = excluded.value_json,
                updated_at_ms = excluded.updated_at_ms
            WHERE excluded.updated_at_ms >= kv_store.updated_at_ms
            "#,
            params![key, json, updated_at_ms],
        )?;
        Ok(())
    }

    pub fn list_all_drawings(&self) -> DesktopResult<Vec<SavedDrawingRecord>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let mut stmt = conn.prepare(
            r#"
            SELECT id, ticker, name, pane_id, group_id, points_json, styles_json,
                   extend_data_json, locked, visible, mode, updated_at_ms
            FROM drawings
            ORDER BY ticker ASC, id ASC
            "#,
        )?;
        let iter = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<String>>(7)?,
                row.get::<_, i64>(8)? != 0,
                row.get::<_, i64>(9)? != 0,
                row.get::<_, String>(10)?,
                row.get::<_, i64>(11)?,
            ))
        })?;
        let mut out = Vec::new();
        for item in iter {
            let (
                id,
                ticker,
                name,
                pane_id,
                group_id,
                points_raw,
                styles_raw,
                extend_raw,
                lock,
                visible,
                mode,
                updated_at_ms,
            ) = item?;
            out.push(SavedDrawingRecord {
                id,
                ticker,
                name,
                pane_id,
                group_id,
                points: serde_json::from_str(&points_raw)?,
                styles: styles_raw
                    .as_deref()
                    .map(serde_json::from_str)
                    .transpose()?,
                extend_data: extend_raw
                    .as_deref()
                    .map(serde_json::from_str)
                    .transpose()?,
                lock,
                visible,
                mode,
                updated_at_ms,
            });
        }
        Ok(out)
    }

    pub fn list_all_pane_indicators(&self) -> DesktopResult<Vec<PaneIndicatorsRecord>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let mut stmt = conn.prepare(
            "SELECT slot_id, indicators_json, updated_at_ms FROM pane_indicators ORDER BY slot_id ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                let raw: String = r.get(1)?;
                let indicators: Vec<SavedIndicatorSpec> =
                    serde_json::from_str(&raw).unwrap_or_default();
                Ok(PaneIndicatorsRecord {
                    slot_id: r.get(0)?,
                    indicators,
                    updated_at_ms: r.get(2)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn save_pane_indicators_with_ts(
        &self,
        slot_id: &str,
        indicators: &[SavedIndicatorSpec],
        updated_at_ms: i64,
    ) -> DesktopResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let json = serde_json::to_string(indicators)?;
        conn.execute(
            r#"
            INSERT INTO pane_indicators (slot_id, indicators_json, updated_at_ms)
            VALUES (?1, ?2, ?3)
            ON CONFLICT(slot_id) DO UPDATE SET
                indicators_json = excluded.indicators_json,
                updated_at_ms = excluded.updated_at_ms
            WHERE excluded.updated_at_ms >= pane_indicators.updated_at_ms
            "#,
            params![slot_id, json, updated_at_ms],
        )?;
        Ok(())
    }

    pub fn list_all_journal_annotations(&self) -> DesktopResult<Vec<JournalAnnotationRecord>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let mut stmt = conn.prepare(
            r#"
            SELECT trade_id, ticker, setup_tag, mistake_tag, note, checklist_json, updated_at_ms
            FROM journal_annotations
            ORDER BY ticker ASC, trade_id ASC
            "#,
        )?;
        let rows = stmt
            .query_map([], |r| {
                let ck_raw: Option<String> = r.get(5)?;
                Ok(JournalAnnotationRecord {
                    trade_id: r.get::<_, i64>(0)?.max(0) as u64,
                    ticker: r.get(1)?,
                    setup_tag: r.get(2)?,
                    mistake_tag: r.get(3)?,
                    note: r.get(4)?,
                    checklist_json: ck_raw.and_then(|s| serde_json::from_str::<Value>(&s).ok()),
                    updated_at_ms: r.get(6)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn upsert_journal_annotation_with_ts(
        &self,
        rec: &JournalAnnotationRecord,
    ) -> DesktopResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let normalized = rec.ticker.trim().to_ascii_uppercase();
        let ck_str = rec
            .checklist_json
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?;
        conn.execute(
            r#"
            INSERT INTO journal_annotations (trade_id, ticker, setup_tag, mistake_tag, note, checklist_json, updated_at_ms)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            ON CONFLICT(ticker, trade_id) DO UPDATE SET
                setup_tag = excluded.setup_tag,
                mistake_tag = excluded.mistake_tag,
                note = excluded.note,
                checklist_json = excluded.checklist_json,
                updated_at_ms = excluded.updated_at_ms
            WHERE excluded.updated_at_ms >= journal_annotations.updated_at_ms
            "#,
            params![
                rec.trade_id as i64,
                normalized,
                &rec.setup_tag,
                &rec.mistake_tag,
                &rec.note,
                ck_str,
                rec.updated_at_ms,
            ],
        )?;
        Ok(())
    }

    /// LWW-guarded full watchlist upsert preserving Unicode `###SECTION:...` casing (`W6-02`).
    /// Returns `Ok(true)` if inserted/updated, or `Ok(false)` if local `updated_at_ms` is strictly newer.
    pub fn upsert_watchlist_full(
        &self,
        group: &WatchlistGroup,
        updated_at_ms: i64,
    ) -> DesktopResult<bool> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let tx = conn.transaction()?;
        let local_ts: Option<i64> = tx
            .query_row(
                "SELECT updated_at_ms FROM watchlists WHERE id = ?1",
                params![&group.id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(lt) = local_ts
            && updated_at_ms < lt
        {
            return Ok(false);
        }
        tx.execute(
            r#"
            INSERT INTO watchlists (id, name, sort_order, updated_at_ms)
            VALUES (?1, ?2, ?3, ?4)
            ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                sort_order = excluded.sort_order,
                updated_at_ms = excluded.updated_at_ms
            WHERE excluded.updated_at_ms >= watchlists.updated_at_ms
            "#,
            params![&group.id, &group.name, group.sort_order, updated_at_ms],
        )?;
        tx.execute(
            "DELETE FROM watchlist_items WHERE watchlist_id = ?1",
            params![&group.id],
        )?;
        for (idx, ticker) in group.tickers.iter().enumerate() {
            let trimmed = ticker.trim();
            if trimmed.is_empty() {
                continue;
            }
            let normalized = normalize_watchlist_item(trimmed);
            let item_ts = group
                .item_added_at_ms
                .get(&normalized)
                .copied()
                .filter(|&t| t > 0)
                .unwrap_or_else(|| updated_at_ms.max(1));
            tx.execute(
                "INSERT OR IGNORE INTO watchlist_items (watchlist_id, ticker, sort_order, added_at_ms) VALUES (?1, ?2, ?3, ?4)",
                params![&group.id, normalized, idx as i32, item_ts],
            )?;
        }
        for (removed_tk, del_ts) in &group.removed_tickers {
            let norm = normalize_watchlist_item(removed_tk);
            if !norm.is_empty() && *del_ts > 0 && !is_ephemeral_blind_ticker(&norm) {
                let _ = tx.execute(
                    r#"
                    INSERT INTO sync_tombstones (entity_kind, entity_key, deleted_at_ms)
                    VALUES ('watchlist_item', ?1, ?2)
                    ON CONFLICT(entity_kind, entity_key) DO UPDATE SET
                        deleted_at_ms = MAX(deleted_at_ms, excluded.deleted_at_ms)
                    "#,
                    params![format!("{}::{norm}", group.id), del_ts],
                );
            }
        }
        tx.commit()?;
        Ok(true)
    }

    /// Writes a fine-grained merged `WatchlistGroup` unconditionally (`[P1-15]` Wave D) so
    /// concurrent offline ticker additions across `Mac <-> Windows PC` converge to the exact union.
    pub fn upsert_watchlist_merged(&self, group: &WatchlistGroup) -> DesktopResult<()> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let tx = conn.transaction()?;
        tx.execute(
            r#"
            INSERT INTO watchlists (id, name, sort_order, updated_at_ms)
            VALUES (?1, ?2, ?3, ?4)
            ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                sort_order = excluded.sort_order,
                updated_at_ms = MAX(watchlists.updated_at_ms, excluded.updated_at_ms)
            "#,
            params![
                &group.id,
                &group.name,
                group.sort_order,
                group.updated_at_ms
            ],
        )?;
        tx.execute(
            "DELETE FROM watchlist_items WHERE watchlist_id = ?1",
            params![&group.id],
        )?;
        for (idx, ticker) in group.tickers.iter().enumerate() {
            let trimmed = ticker.trim();
            if trimmed.is_empty() {
                continue;
            }
            let normalized = normalize_watchlist_item(trimmed);
            let item_ts = group
                .item_added_at_ms
                .get(&normalized)
                .copied()
                .filter(|&t| t > 0)
                .unwrap_or_else(|| group.updated_at_ms.max(1));
            tx.execute(
                "INSERT OR IGNORE INTO watchlist_items (watchlist_id, ticker, sort_order, added_at_ms) VALUES (?1, ?2, ?3, ?4)",
                params![&group.id, normalized, idx as i32, item_ts],
            )?;
        }
        for (removed_tk, del_ts) in &group.removed_tickers {
            let norm = normalize_watchlist_item(removed_tk);
            if !norm.is_empty() && *del_ts > 0 && !is_ephemeral_blind_ticker(&norm) {
                let _ = tx.execute(
                    r#"
                    INSERT INTO sync_tombstones (entity_kind, entity_key, deleted_at_ms)
                    VALUES ('watchlist_item', ?1, ?2)
                    ON CONFLICT(entity_kind, entity_key) DO UPDATE SET
                        deleted_at_ms = MAX(deleted_at_ms, excluded.deleted_at_ms)
                    "#,
                    params![format!("{}::{norm}", group.id), del_ts],
                );
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn list_tombstones(&self) -> DesktopResult<Vec<SyncTombstoneRecord>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let mut stmt = conn.prepare(
            "SELECT entity_kind, entity_key, deleted_at_ms FROM sync_tombstones ORDER BY entity_kind ASC, entity_key ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(SyncTombstoneRecord {
                    entity_kind: r.get(0)?,
                    entity_key: r.get(1)?,
                    deleted_at_ms: r.get(2)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn upsert_tombstone(&self, rec: &SyncTombstoneRecord) -> DesktopResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        conn.execute(
            r#"
            INSERT INTO sync_tombstones (entity_kind, entity_key, deleted_at_ms)
            VALUES (?1, ?2, ?3)
            ON CONFLICT(entity_kind, entity_key) DO UPDATE SET
                deleted_at_ms = MAX(deleted_at_ms, excluded.deleted_at_ms)
            "#,
            params![&rec.entity_kind, &rec.entity_key, rec.deleted_at_ms],
        )?;
        Ok(())
    }

    pub fn save_layout_with_ts(&self, rec: &SavedLayoutRecord) -> DesktopResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let raw = serde_json::to_string(&rec.layout_json)?;
        conn.execute(
            r#"
            INSERT INTO chart_layouts (id, name, layout_json, updated_at_ms)
            VALUES (?1, ?2, ?3, ?4)
            ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                layout_json = excluded.layout_json,
                updated_at_ms = excluded.updated_at_ms
            WHERE excluded.updated_at_ms >= chart_layouts.updated_at_ms
            "#,
            params![&rec.id, &rec.name, raw, rec.updated_at_ms],
        )?;
        Ok(())
    }

    pub fn save_indicator_template_with_ts(
        &self,
        tpl: &IndicatorTemplateRecord,
    ) -> DesktopResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let json_str = serde_json::to_string(&tpl.indicators)?;
        conn.execute(
            r#"
            INSERT INTO indicator_templates (id, name, description, indicators_json, updated_at_ms)
            VALUES (?1, ?2, ?3, ?4, ?5)
            ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                description = excluded.description,
                indicators_json = excluded.indicators_json,
                updated_at_ms = excluded.updated_at_ms
            WHERE excluded.updated_at_ms >= indicator_templates.updated_at_ms
            "#,
            params![
                &tpl.id,
                &tpl.name,
                &tpl.description,
                json_str,
                tpl.updated_at_ms
            ],
        )?;
        Ok(())
    }

    pub fn save_replay_session_with_ts(
        &self,
        session: &SavedReplaySessionRecord,
    ) -> DesktopResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let ivs_json = serde_json::to_string(&session.tracked_intervals)?;
        let broker_str = session
            .broker_snapshot_json
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?;
        conn.execute(
            r#"
            INSERT INTO replay_sessions (
                id, name, ticker, base_interval, tracked_intervals, cursor_timestamp_ms,
                speed_multiplier, blind_mode, broker_snapshot_json, updated_at_ms
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
            ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                ticker = excluded.ticker,
                base_interval = excluded.base_interval,
                tracked_intervals = excluded.tracked_intervals,
                cursor_timestamp_ms = excluded.cursor_timestamp_ms,
                speed_multiplier = excluded.speed_multiplier,
                blind_mode = excluded.blind_mode,
                broker_snapshot_json = excluded.broker_snapshot_json,
                updated_at_ms = excluded.updated_at_ms
            WHERE excluded.updated_at_ms >= replay_sessions.updated_at_ms
            "#,
            params![
                &session.id,
                &session.name,
                session.ticker.trim().to_ascii_uppercase(),
                &session.base_interval,
                ivs_json,
                session.cursor_timestamp_ms,
                session.speed_multiplier,
                i64::from(session.blind_mode),
                broker_str,
                session.updated_at_ms,
            ],
        )?;
        Ok(())
    }

    pub fn list_saved_screens(&self) -> DesktopResult<Vec<SavedScreenRecord>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let mut stmt = conn.prepare(
            "SELECT id, name, filter_json, updated_at_ms FROM saved_screens ORDER BY updated_at_ms DESC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                let raw: String = r.get(2)?;
                Ok(SavedScreenRecord {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    filter_json: serde_json::from_str(&raw).unwrap_or(Value::Null),
                    updated_at_ms: r.get(3)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn save_screen(
        &self,
        id: &str,
        name: &str,
        filter_json: &Value,
    ) -> DesktopResult<SavedScreenRecord> {
        let clean_id = id.trim().to_owned();
        let now_ms = {
            let conn = self.conn.lock().map_err(|_| {
                DesktopError::Internal("workspace sqlite mutex poisoned".to_owned())
            })?;
            Self::next_causal_ts_locked(&conn, "saved_screen", &clean_id)
        };
        let rec = SavedScreenRecord {
            id: clean_id,
            name: name.trim().to_owned(),
            filter_json: filter_json.clone(),
            updated_at_ms: now_ms,
        };
        self.save_screen_with_ts(&rec)?;
        Ok(rec)
    }

    pub fn save_screen_with_ts(&self, rec: &SavedScreenRecord) -> DesktopResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let raw = serde_json::to_string(&rec.filter_json)?;
        conn.execute(
            r#"
            INSERT INTO saved_screens (id, name, filter_json, updated_at_ms)
            VALUES (?1, ?2, ?3, ?4)
            ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                filter_json = excluded.filter_json,
                updated_at_ms = excluded.updated_at_ms
            WHERE excluded.updated_at_ms >= saved_screens.updated_at_ms
            "#,
            params![&rec.id, &rec.name, raw, rec.updated_at_ms],
        )?;
        Ok(())
    }

    pub fn delete_screen(&self, id: &str) -> DesktopResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| DesktopError::Internal("workspace sqlite mutex poisoned".to_owned()))?;
        let now_ms = chrono::Utc::now().timestamp_millis();
        conn.execute("DELETE FROM saved_screens WHERE id = ?1", params![id])?;
        conn.execute(
            r#"
            INSERT INTO sync_tombstones (entity_kind, entity_key, deleted_at_ms)
            VALUES ('saved_screen', ?1, ?2)
            ON CONFLICT(entity_kind, entity_key) DO UPDATE SET
                deleted_at_ms = MAX(deleted_at_ms, excluded.deleted_at_ms)
            "#,
            params![id, now_ms],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn workspace_store_crud_drawings_indicators_watchlists_alerts() {
        let store = WorkspaceStore::open_in_memory().unwrap();

        // Default QMV watchlists seeded automatically
        let lists = store.list_watchlists().unwrap();
        assert_eq!(lists.len(), 5);
        assert_eq!(lists[0].id, "wl_qmv30");
        assert_eq!(lists[0].tickers.len(), 30);
        assert!(lists[0].tickers.contains(&"HOSE:FPT".to_owned()));
        assert!(lists[0].tickers.contains(&"UPCOM:BSR".to_owned()));
        assert!(lists[0].tickers.contains(&"HNX:IDC".to_owned()));
        assert_eq!(lists[1].id, "wl_qmv60");
        assert_eq!(lists[1].tickers.len(), 60);

        // Drawings roundtrip
        store
            .upsert_drawing(SavedDrawingRecord {
                id: "ov_1".to_owned(),
                ticker: "hose:fpt".to_owned(),
                name: "longPosition".to_owned(),
                pane_id: "candle_pane".to_owned(),
                group_id: "drawing".to_owned(),
                points: json!([{"timestamp": 1700000000000_i64, "value": 95000.0}]),
                styles: Some(json!({"line": {"color": "#089981"}})),
                extend_data: Some(json!({"rr": 2.5})),
                lock: false,
                visible: true,
                mode: "weak_magnet".to_owned(),
                updated_at_ms: 0,
            })
            .unwrap();
        let drawings = store.list_drawings("HOSE:FPT").unwrap();
        assert_eq!(drawings.len(), 1);
        assert_eq!(drawings[0].name, "longPosition");

        // Indicators per pane
        store
            .save_pane_indicators(
                "pane-0",
                &[SavedIndicatorSpec {
                    id: "ind_1".to_owned(),
                    name: "ICHIMOKU".to_owned(),
                    pane_id: "candle_pane".to_owned(),
                    is_main: true,
                    calc_params: vec![9.0, 26.0, 52.0],
                    visible: true,
                    styles: None,
                    collapsed: None,
                    pane_height_px: None,
                }],
            )
            .unwrap();
        let inds = store.get_pane_indicators("pane-0").unwrap();
        assert_eq!(inds.len(), 1);
        assert_eq!(inds[0].name, "ICHIMOKU");

        // Alerts (price + drawing + indicator)
        store
            .upsert_alert(&PriceAlertRecord {
                id: "al_1".to_owned(),
                ticker: "HOSE:FPT".to_owned(),
                alert_kind: "price".to_owned(),
                condition: "cross_above".to_owned(),
                target_price: 135_000.0,
                interval: Some("1D".to_owned()),
                params_json: None,
                sound_enabled: true,
                message: "FPT breakout".to_owned(),
                status: "armed".to_owned(),
                frequency: "once".to_owned(),
                cooldown_bars: 0,
                last_fired_bar_ts: None,
                created_at_ms: 1_700_000_000_000,
                triggered_at_ms: None,
                updated_at_ms: 0,
            })
            .unwrap();
        assert_eq!(store.list_alerts().unwrap().len(), 1);

        // Indicator templates: V4.6 clean boot does NOT seed legacy v2.2 `tpl_qmv_safe_bottom` S2 templates,
        // and running `qmv_workstation_v46_templates_migrated` idempotently purges unmodified legacy v2.2
        // templates while preserving user-saved custom templates!
        assert!(store.list_indicator_templates().unwrap().is_empty());
        assert_eq!(
            store
                .get_kv(QMV_WORKSTATION_V46_TEMPLATES_MIGRATION_KEY)
                .unwrap(),
            Some(json!(true))
        );
        store
            .save_indicator_template(&IndicatorTemplateRecord {
                id: "tpl_custom".to_owned(),
                name: "My Custom Setup".to_owned(),
                description: "EMA + RSI".to_owned(),
                indicators: inds.clone(),
                updated_at_ms: 0,
            })
            .unwrap();
        // Simulate upgrading an existing pre-v4.6 workspace DB containing the 4 unmodified legacy templates + 1 custom template:
        for legacy in WorkspaceStore::legacy_v22_seeded_indicator_templates() {
            store.save_indicator_template(&legacy).unwrap();
        }
        assert_eq!(store.list_indicator_templates().unwrap().len(), 5);
        {
            let conn = store.conn.lock().unwrap();
            conn.execute(
                "DELETE FROM kv_store WHERE key = ?1",
                params![QMV_WORKSTATION_V46_TEMPLATES_MIGRATION_KEY],
            )
            .unwrap();
        }
        store.migrate_qmv_workstation_v46_templates().unwrap();
        let post_mig = store.list_indicator_templates().unwrap();
        assert_eq!(post_mig.len(), 1);
        assert_eq!(post_mig[0].id, "tpl_custom");
        store.delete_indicator_template("tpl_custom").unwrap();
        assert!(store.list_indicator_templates().unwrap().is_empty());

        // Saved Replay Sessions roundtrip
        store
            .save_replay_session(&SavedReplaySessionRecord {
                id: "rep_1".to_owned(),
                name: "FPT 1h+4h Q3/2026".to_owned(),
                ticker: "HOSE:FPT".to_owned(),
                base_interval: "1h".to_owned(),
                tracked_intervals: vec!["1h".to_owned(), "4h".to_owned()],
                cursor_timestamp_ms: 1_790_000_000_000,
                speed_multiplier: 2.0,
                blind_mode: true,
                broker_snapshot_json: Some(json!({"initial_cash": 500_000_000.0})),
                updated_at_ms: 0,
            })
            .unwrap();
        assert_eq!(store.list_replay_sessions().unwrap().len(), 1);
        assert!(store.get_replay_session("rep_1").unwrap().is_some());
        store.delete_replay_session("rep_1").unwrap();
        assert!(store.list_replay_sessions().unwrap().is_empty());

        // Saved Screener Presets (v6, Wave 4) roundtrip + tombstone
        let scr = store
            .save_screen(
                "scr_1",
                "QMV30 Breakout",
                &json!({"exchangeFilter": "QMV30", "maxPe": 15}),
            )
            .unwrap();
        assert_eq!(scr.name, "QMV30 Breakout");
        assert_eq!(store.list_saved_screens().unwrap().len(), 1);
        store.delete_screen("scr_1").unwrap();
        assert!(store.list_saved_screens().unwrap().is_empty());
        assert!(
            store
                .list_tombstones()
                .unwrap()
                .iter()
                .any(|t| t.entity_kind == "saved_screen" && t.entity_key == "scr_1")
        );

        // Wave 5 Watchlist Pro (v7): rename, reorder (including ###SECTION headers), symbol flags + tombstone
        store
            .rename_watchlist("wl_qmv30", "QMV30 Core Pro")
            .unwrap();
        let renamed = store.list_watchlists().unwrap();
        assert_eq!(renamed[0].name, "QMV30 Core Pro");

        store
            .reorder_watchlist_symbols(
                "wl_qmv30",
                &[
                    "###SECTION:NGÂN HÀNG".to_owned(),
                    "HOSE:VCB".to_owned(),
                    "HOSE:FPT".to_owned(),
                ],
            )
            .unwrap();
        let reordered = store.list_watchlists().unwrap();
        assert_eq!(
            reordered[0].tickers,
            vec!["###SECTION:NGÂN HÀNG", "HOSE:VCB", "HOSE:FPT"]
        );

        let flag = store.set_symbol_flag("hose:fpt", "green").unwrap();
        assert_eq!(flag.ticker, "HOSE:FPT");
        assert_eq!(flag.color, "green");
        assert_eq!(store.list_symbol_flags().unwrap().len(), 1);
        store.clear_symbol_flag("HOSE:FPT").unwrap();
        assert!(store.list_symbol_flags().unwrap().is_empty());
        assert!(
            store
                .list_tombstones()
                .unwrap()
                .iter()
                .any(|t| t.entity_kind == "symbol_flag" && t.entity_key == "HOSE:FPT")
        );
    }

    #[test]
    fn blind_drill_reveal_migrates_drawings_1_to_1_preserves_existing_ids_and_writes_zero_tombstones()
     {
        let store = WorkspaceStore::open_in_memory().unwrap();

        // 1. Pre-existing drawing `overlay_1` on `HOSE:FPT` MUST never be overwritten!
        store
            .upsert_drawing(SavedDrawingRecord {
                id: "overlay_1".to_owned(),
                ticker: "HOSE:FPT".to_owned(),
                name: "horizontalStraightLine".to_owned(),
                pane_id: "candle_pane".to_owned(),
                group_id: "user_drawings".to_owned(),
                points: json!([{ "timestamp": 1_700_000_000_000_i64, "dataIndex": 10, "value": 95_000.0 }]),
                styles: None,
                extend_data: None,
                lock: false,
                visible: true,
                mode: "weak_magnet".to_owned(),
                updated_at_ms: 100,
            })
            .unwrap();

        // 2. Forward Blind Drill mapping: `real_cut_close = 50,808.0` -> `price_scale = 100.0 / 50_808.0`,
        //    `real_ts = 1_686_096_000_000` (`2023-06-07`), `time_shift_ms = 738_892_800_000`
        let real_cut_close = 50_808.0_f64;
        let price_scale = 100.0 / real_cut_close;
        let time_shift_ms = 738_892_800_000_i64;
        let real_ts_a = 1_685_491_200_000_i64;
        let real_ts_b = 1_686_096_000_000_i64;
        let masked_ts_a = real_ts_a - time_shift_ms;
        let masked_ts_b = real_ts_b - time_shift_ms;

        // Drawing A: Horizontal Ray at `98.17` (`98.17 / price_scale = 49,878.2136`) with colliding `id = "overlay_1"`
        store
            .upsert_drawing(SavedDrawingRecord {
                id: "overlay_1".to_owned(),
                ticker: "MÃ ẨN #9304".to_owned(),
                name: "horizontalRayLine".to_owned(),
                pane_id: "candle_pane".to_owned(),
                group_id: "user_drawings".to_owned(),
                points: json!([{ "timestamp": masked_ts_a, "dataIndex": 80, "value": 98.17 }]),
                styles: Some(json!({ "line": { "color": "#2962FF", "size": 2 } })),
                extend_data: Some(json!({ "visibleTimeframes": "all" })),
                lock: false,
                visible: true,
                mode: "weak_magnet".to_owned(),
                updated_at_ms: 200,
            })
            .unwrap();

        // Drawing B: Long Position R:R Box (`Entry 100.00`, `TP 115.00`, `SL 94.00`) + `simpleAnnotation` + `pane_rsi`
        store
            .upsert_drawing(SavedDrawingRecord {
                id: "overlay_2".to_owned(),
                ticker: "MÃ ẨN #9304".to_owned(),
                name: "longPosition".to_owned(),
                pane_id: "candle_pane".to_owned(),
                group_id: "user_drawings".to_owned(),
                points: json!([
                    { "timestamp": masked_ts_b, "dataIndex": 85, "value": 100.00 },
                    { "timestamp": masked_ts_b + 5 * 86_400_000, "dataIndex": 90, "value": 115.00 },
                    { "timestamp": masked_ts_b + 5 * 86_400_000, "dataIndex": 90, "value": 94.00 }
                ]),
                styles: None,
                extend_data: Some(
                    json!({ "entryPrice": 100.0, "stopPrice": 94.0, "targetPrice": 115.0 }),
                ),
                lock: false,
                visible: true,
                mode: "normal".to_owned(),
                updated_at_ms: 210,
            })
            .unwrap();
        store
            .upsert_drawing(SavedDrawingRecord {
                id: "note_1".to_owned(),
                ticker: "MÃ ẨN #9304".to_owned(),
                name: "simpleAnnotation".to_owned(),
                pane_id: "candle_pane".to_owned(),
                group_id: "user_drawings".to_owned(),
                points: json!([{ "timestamp": masked_ts_b, "dataIndex": 85, "value": 101.0 }]),
                styles: None,
                extend_data: Some(Value::String("Pocket Pivot chuẩn QMV".to_owned())),
                lock: false,
                visible: true,
                mode: "normal".to_owned(),
                updated_at_ms: 215,
            })
            .unwrap();
        store
            .upsert_drawing(SavedDrawingRecord {
                id: "rsi_line".to_owned(),
                ticker: "MÃ ẨN #9304".to_owned(),
                name: "horizontalStraightLine".to_owned(),
                pane_id: "pane_rsi".to_owned(),
                group_id: "user_drawings".to_owned(),
                points: json!([{ "timestamp": masked_ts_b, "dataIndex": 85, "value": 70.0 }]),
                styles: None,
                extend_data: None,
                lock: false,
                visible: true,
                mode: "normal".to_owned(),
                updated_at_ms: 220,
            })
            .unwrap();

        // Guard test for invalid `price_scale` (`0.0`, `-2.0`, `NaN`, `INFINITY`)
        for bad in [0.0, -2.0, f64::NAN, f64::INFINITY] {
            assert!((inverse_blind_price(100.0, bad) - 100.0).abs() < 1e-12);
        }

        let migrated = store
            .migrate_blind_drill_drawings_on_reveal(
                "MÃ ẨN #9304",
                "HOSE:FPT",
                price_scale,
                1.0,
                time_shift_ms,
                "splits",
            )
            .unwrap();
        assert_eq!(migrated.len(), 4);

        // Orphan `MÃ ẨN #9304` rows MUST be completely deleted with `0` tombstones!
        assert!(store.list_drawings("MÃ ẨN #9304").unwrap().is_empty());
        assert!(
            !store
                .list_tombstones()
                .unwrap()
                .iter()
                .any(|t| t.entity_key.contains("MÃ ẨN")),
            "Blind Drill drawing cleanup must NEVER write ephemeral tombstones"
        );

        let fpt_drawings = store.list_drawings("HOSE:FPT").unwrap();
        assert_eq!(
            fpt_drawings.len(),
            5,
            "1 pre-existing + 4 migrated Blind Dojo drawings"
        );

        // Pre-existing `overlay_1` on `HOSE:FPT` stays intact at `95,000`
        let orig = fpt_drawings.iter().find(|d| d.id == "overlay_1").unwrap();
        assert!((orig.points[0]["value"].as_f64().unwrap() - 95_000.0).abs() < 1e-6);

        // Migrated ray line got non-colliding ID `dojo_9304_0_overlay_1`, exact timestamp & VND price, and `drawnAdjustment = "splits"`
        let ray = fpt_drawings
            .iter()
            .find(|d| d.name == "horizontalRayLine")
            .unwrap();
        assert_ne!(ray.id, "overlay_1");
        assert_eq!(ray.points[0]["timestamp"].as_i64(), Some(real_ts_a));
        assert!((ray.points[0]["value"].as_f64().unwrap() - (98.17 / price_scale)).abs() < 1e-6);
        assert_eq!(
            ray.extend_data.as_ref().unwrap()["drawnAdjustment"].as_str(),
            Some("splits")
        );
        assert_eq!(
            ray.extend_data.as_ref().unwrap()["visibleTimeframes"].as_str(),
            Some("all")
        );

        // Migrated R:R box rescaled all 3 points + extendData price fields
        let rr = fpt_drawings
            .iter()
            .find(|d| d.name == "longPosition")
            .unwrap();
        assert_eq!(rr.points[0]["timestamp"].as_i64(), Some(real_ts_b));
        assert!((rr.points[0]["value"].as_f64().unwrap() - real_cut_close).abs() < 1e-6);
        assert!((rr.points[1]["value"].as_f64().unwrap() - (115.0 / price_scale)).abs() < 1e-6);
        assert!((rr.points[2]["value"].as_f64().unwrap() - (94.0 / price_scale)).abs() < 1e-6);
        assert!(
            (rr.extend_data.as_ref().unwrap()["stopPrice"]
                .as_f64()
                .unwrap()
                - (94.0 / price_scale))
                .abs()
                < 1e-6
        );

        // `simpleAnnotation` kept raw string `extendData` (no `[object Object]` regression!)
        let note = fpt_drawings
            .iter()
            .find(|d| d.name == "simpleAnnotation")
            .unwrap();
        assert_eq!(
            note.extend_data.as_ref().and_then(Value::as_str),
            Some("Pocket Pivot chuẩn QMV")
        );

        // `pane_rsi` shifted timestamp to `real_ts_b` while keeping oscillator `value == 70.0` untouched
        let rsi = fpt_drawings
            .iter()
            .find(|d| d.pane_id == "pane_rsi")
            .unwrap();
        assert_eq!(rsi.points[0]["timestamp"].as_i64(), Some(real_ts_b));
        assert!((rsi.points[0]["value"].as_f64().unwrap() - 70.0).abs() < 1e-9);
    }
}
