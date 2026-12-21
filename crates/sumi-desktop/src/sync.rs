//! Cross-Device Workspace Sync Engine (`Mac <-> Windows PC <-> Linux`, Wave 1).
//!
//! Architecture (Decision #1):
//! 1. **Tier 1 (Immediate, 0 server dependency):** Deterministic, canonical-JSON `SHA-256`-verified
//!    `SumiWorkspaceBundleV1` (`.sumi.json`) with bidirectional per-record Last-Write-Wins (LWW) +
//!    Tombstone merge against any user-selected Cloud Sync Folder (`iCloud Drive`, `OneDrive`,
//!    `Dropbox`, `Syncthing`, `Git`), protected by a 5-copy rotating `.pre_sync.bak` backup!
//! 2. **Tier 2 (Pre-Wired Future Cloud Sync):** `DoraemiSyncTransport` implementing RFC 7636
//!    OAuth 2.1 + PKCE (`S256`) and `/sync/v1/{status,push,pull}` wire compatibility (targets
//!    `entity_kind = "sumi_workspace_bundle"` once `DORAEMI_MIGRATION_0006_PROPOSAL.sql` is applied).
//!
//! Security invariant: Secrets (`alerts_secrets.json`, OAuth tokens, Telegram tokens) are NEVER
//! embedded in `SumiWorkspaceBundleV1`.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, TimeDelta, Utc};
use reqwest::StatusCode;
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use sumi_agent_memory::{
    CompanionRoutineSyncPayloadV1, ForwardShadowEntryDto, SumiAgentMemoryStore,
    default_agent_brain_dir, verify_forward_entry_integrity,
};
use sumi_data::{
    open_url_in_system_browser, sha256_bytes_hex, sqlite_backup_atomic, sumi_config_dir,
    sumi_data_dir, write_private_file_0600, yumeko_config_dir,
};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use uuid::Uuid;

use crate::error::{DesktopError, DesktopResult};
use crate::vault::{read_vault_json_readonly, write_vault_json};
use crate::workspace_db::{
    IndicatorTemplateRecord, JournalAnnotationRecord, KvRecord, PaneIndicatorsRecord,
    PriceAlertRecord, SavedDrawingRecord, SavedLayoutRecord, SavedReplaySessionRecord,
    SavedScreenRecord, SymbolFlagRecord, SyncTombstoneRecord, WatchlistGroup, WorkspaceStore,
};

pub const SUMI_WORKSPACE_BUNDLE_SCHEMA_V1: &str = "sumi_workspace_bundle_v1";
pub const DEFAULT_SYNC_FILENAME: &str = "sumi_workspace_sync.sumi.json";
const MAX_PRE_SYNC_BACKUPS: usize = 5;

/// Persistent sync preferences stored in `~/.config/sumi/sync_config.json` (or `%APPDATA%\sumi\`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncConfig {
    pub device_id: String,
    #[serde(default)]
    pub sync_folder: Option<String>,
    #[serde(default)]
    pub auto_sync_on_launch: bool,
    #[serde(default)]
    pub last_synced_at_ms: Option<i64>,
    #[serde(default)]
    pub last_synced_sha256: Option<String>,
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            device_id: default_device_id(),
            sync_folder: None,
            auto_sync_on_launch: false,
            last_synced_at_ms: None,
            last_synced_sha256: None,
        }
    }
}

#[must_use]
pub fn default_device_id() -> String {
    let os = std::env::consts::OS;
    let host = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "workstation".to_owned());
    let clean: String = host
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .take(32)
        .collect();
    format!("{os}-{clean}")
}

pub fn load_sync_config(config_dir: &Path) -> SyncConfig {
    let path = config_dir.join("sync_config.json");
    if let Ok(raw) = fs::read_to_string(&path)
        && let Ok(parsed) = serde_json::from_str::<SyncConfig>(&raw)
    {
        return parsed;
    }
    SyncConfig::default()
}

pub fn save_sync_config(config_dir: &Path, cfg: &SyncConfig) -> DesktopResult<()> {
    let path = config_dir.join("sync_config.json");
    let bytes = serde_json::to_vec_pretty(cfg)?;
    write_private_file_0600(&path, &bytes)?;
    Ok(())
}

/// Canonical JSON serializer (recursive sorted object keys) guaranteeing cross-platform
/// bit-identical `SHA-256` across macOS, Windows, and Linux.
fn canonicalize_json(val: &Value) -> Value {
    match val {
        Value::Object(map) => {
            let mut sorted = BTreeMap::new();
            for (k, v) in map {
                sorted.insert(k.clone(), canonicalize_json(v));
            }
            let mut out = serde_json::Map::new();
            for (k, v) in sorted {
                out.insert(k, v);
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(canonicalize_json).collect()),
        other => other.clone(),
    }
}

pub fn canonical_sha256_value(val: &Value) -> DesktopResult<String> {
    let canon = canonicalize_json(val);
    let bytes = serde_json::to_vec(&canon)?;
    Ok(sha256_bytes_hex(&bytes))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SumiWorkspacePayloadV1 {
    pub kv_entries: Vec<KvRecord>,
    pub watchlists: Vec<WatchlistGroup>,
    pub layouts: Vec<SavedLayoutRecord>,
    pub pane_indicators: Vec<PaneIndicatorsRecord>,
    pub indicator_templates: Vec<IndicatorTemplateRecord>,
    pub drawings: Vec<SavedDrawingRecord>,
    pub alerts: Vec<PriceAlertRecord>,
    pub journal_annotations: Vec<JournalAnnotationRecord>,
    pub replay_sessions: Vec<SavedReplaySessionRecord>,
    #[serde(default)]
    pub saved_screens: Vec<SavedScreenRecord>,
    #[serde(default)]
    pub symbol_flags: Vec<SymbolFlagRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forward_shadow_scorecard: Vec<ForwardShadowEntryDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub companion_routine_sync: Option<CompanionRoutineSyncPayloadV1>,
    pub tombstones: Vec<SyncTombstoneRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SumiWorkspaceBundleV1 {
    pub schema_version: String,
    pub device_id: String,
    pub exported_at_ms: i64,
    pub payload_sha256: String,
    pub payload: SumiWorkspacePayloadV1,
}

fn is_secret_kv_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    lower.contains("secret")
        || lower.contains("token")
        || lower.contains("password")
        || lower.contains("credential")
        || lower.contains("api_key")
        || lower.contains("cookie")
        || lower.contains("oauth")
}

impl SumiWorkspaceBundleV1 {
    pub fn build_from_store(store: &WorkspaceStore, device_id: &str) -> DesktopResult<Self> {
        // Filter out any secret/ephemeral keys so credentials never enter sync bundles.
        let kv_entries: Vec<KvRecord> = store
            .list_all_kv()?
            .into_iter()
            .filter(|kv| !is_secret_kv_key(&kv.key))
            .collect();

        let mut forward_shadow_scorecard = Vec::new();
        let mut companion_routine_sync = None;
        if let Some(data_dir) = store.path().parent() {
            let brain_dir = default_agent_brain_dir(Some(data_dir));
            if brain_dir.join("sumi_agent_memory.sqlite").is_file()
                && let Ok(mem) = SumiAgentMemoryStore::open(&brain_dir, None)
            {
                if let Ok(entries) = mem.export_forward_shadow_scorecard_for_sync() {
                    forward_shadow_scorecard = entries;
                }
                if let Ok(rt) = mem.export_companion_routine_sync_payload()
                    && (!rt.recent_checklists.is_empty()
                        || !rt.reminders.is_empty()
                        || rt.prefs.as_ref().is_some_and(|p| p.updated_at_ms > 0))
                {
                    companion_routine_sync = Some(rt);
                }
            }
        }

        let payload = SumiWorkspacePayloadV1 {
            kv_entries,
            watchlists: store.list_watchlists()?,
            layouts: store.list_layouts()?,
            pane_indicators: store.list_all_pane_indicators()?,
            indicator_templates: store.list_indicator_templates()?,
            drawings: store.list_all_drawings()?,
            alerts: store.list_alerts()?,
            journal_annotations: store.list_all_journal_annotations()?,
            replay_sessions: store.list_replay_sessions()?,
            saved_screens: store.list_saved_screens()?,
            symbol_flags: store.list_symbol_flags()?,
            forward_shadow_scorecard,
            companion_routine_sync,
            tombstones: store.list_tombstones()?,
        };
        let payload_val = serde_json::to_value(&payload)?;
        let payload_sha256 = canonical_sha256_value(&payload_val)?;
        Ok(Self {
            schema_version: SUMI_WORKSPACE_BUNDLE_SCHEMA_V1.to_owned(),
            device_id: device_id.to_owned(),
            exported_at_ms: Utc::now().timestamp_millis(),
            payload_sha256,
            payload,
        })
    }

    /// Fail-closed SHA-256 verification (both bundle envelope AND per-entry Forward Shadow Scorecard SHA-256)
    /// before touching any local SQLite state.
    pub fn verify_integrity(&self) -> DesktopResult<()> {
        if self.schema_version != SUMI_WORKSPACE_BUNDLE_SCHEMA_V1 {
            return Err(DesktopError::Validation(format!(
                "Phiên bản gói đồng bộ không hợp lệ: {}",
                self.schema_version
            )));
        }
        let expected = self.payload_sha256.trim().to_ascii_lowercase();
        let payload_val = serde_json::to_value(&self.payload)?;
        let computed = canonical_sha256_value(&payload_val)?;
        if computed != expected {
            let mut matched_explicit_empty = false;
            if self.payload.forward_shadow_scorecard.is_empty()
                && let Value::Object(mut map) = payload_val
            {
                map.insert(
                    "forwardShadowScorecard".to_owned(),
                    Value::Array(Vec::new()),
                );
                if let Ok(alt_sha) = canonical_sha256_value(&Value::Object(map))
                    && alt_sha == expected
                {
                    matched_explicit_empty = true;
                }
            }
            if !matched_explicit_empty {
                return Err(DesktopError::Validation(format!(
                    "Lỗi kiểm chứng toàn vẹn SHA-256 gói đồng bộ (mong đợi {}, thực tế {computed})",
                    self.payload_sha256
                )));
            }
        }
        for entry in &self.payload.forward_shadow_scorecard {
            if !verify_forward_entry_integrity(entry) {
                return Err(DesktopError::Validation(format!(
                    "Lỗi kiểm chứng toàn vẹn SHA-256 bản ghi Sổ Tiền Kiểm ({})",
                    entry.entry_id
                )));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceMergeReport {
    pub bundle_sha256: String,
    pub source_device_id: String,
    pub backup_path: Option<String>,
    pub merged_kv: usize,
    pub merged_watchlists: usize,
    pub merged_layouts: usize,
    pub merged_pane_indicators: usize,
    pub merged_templates: usize,
    pub merged_drawings: usize,
    pub merged_alerts: usize,
    pub merged_journal: usize,
    pub merged_replay_sessions: usize,
    #[serde(default)]
    pub merged_saved_screens: usize,
    #[serde(default)]
    pub merged_symbol_flags: usize,
    #[serde(default)]
    pub merged_forward_scorecard: usize,
    #[serde(default)]
    pub merged_companion_routine: usize,
    pub applied_tombstones: usize,
}

/// Rotates pre-sync backups in `<data_dir>/backups/`, keeping at most `MAX_PRE_SYNC_BACKUPS` (5) copies.
pub fn create_rotating_pre_sync_backup(
    workspace: &WorkspaceStore,
    data_dir: &Path,
) -> DesktopResult<Option<PathBuf>> {
    let src = workspace.path();
    if !src.is_file() {
        return Ok(None);
    }
    let backup_dir = data_dir.join("backups");
    fs::create_dir_all(&backup_dir)?;
    let ts = Utc::now().format("%Y%m%d_%H%M%S_%3f");
    let dst = backup_dir.join(format!("sumi_workspace_{ts}.pre_sync.bak"));
    sqlite_backup_atomic(src, &dst)?;

    // Prune oldest backups beyond MAX_PRE_SYNC_BACKUPS
    let mut entries: Vec<(std::time::SystemTime, PathBuf)> = fs::read_dir(&backup_dir)?
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let name = p.file_name()?.to_str()?;
            if !name.ends_with(".pre_sync.bak") {
                return None;
            }
            let modified = e.metadata().ok()?.modified().ok()?;
            Some((modified, p))
        })
        .collect();
    entries.sort_by_key(|a| std::cmp::Reverse(a.0));
    for (_, old_path) in entries.into_iter().skip(MAX_PRE_SYNC_BACKUPS) {
        let _ = fs::remove_file(old_path);
    }
    Ok(Some(dst))
}

/// Merges an incoming verified `SumiWorkspaceBundleV1` into `workspace` using per-record
/// Last-Write-Wins (LWW) + Tombstone deletion semantics (deletions never resurrect!).
pub fn merge_bundle_into_store(
    workspace: &WorkspaceStore,
    bundle: &SumiWorkspaceBundleV1,
    data_dir: &Path,
) -> DesktopResult<WorkspaceMergeReport> {
    bundle.verify_integrity()?;
    let backup_path = create_rotating_pre_sync_backup(workspace, data_dir)?;

    let mut report = WorkspaceMergeReport {
        bundle_sha256: bundle.payload_sha256.clone(),
        source_device_id: bundle.device_id.clone(),
        backup_path: backup_path.map(|p| p.display().to_string()),
        ..WorkspaceMergeReport::default()
    };

    // 1. Merge tombstones first (taking max deleted_at_ms per entity)
    let mut tomb_map: HashMap<(String, String), i64> = HashMap::new();
    for t in workspace.list_tombstones()? {
        tomb_map.insert((t.entity_kind, t.entity_key), t.deleted_at_ms);
    }
    for t in &bundle.payload.tombstones {
        workspace.upsert_tombstone(t)?;
        let entry = tomb_map
            .entry((t.entity_kind.clone(), t.entity_key.clone()))
            .or_insert(0);
        if t.deleted_at_ms > *entry {
            *entry = t.deleted_at_ms;
        }
    }

    let is_tombstoned = |kind: &str, key: &str, record_ts: i64| -> bool {
        tomb_map
            .get(&(kind.to_owned(), key.to_owned()))
            .is_some_and(|&del_ts| del_ts >= record_ts)
    };

    // Apply incoming tombstones to delete stale local records cleanly WITHOUT re-stamping
    // `sync_tombstones.deleted_at_ms = now_ms` (`M-02`), so `Delete -> Recreate` sequences
    // on the same key preserve their original tombstone timestamp and never clobber newer recreations.
    for ((kind, key), del_ts) in &tomb_map {
        if kind == "watchlist" {
            let recreated_newer_in_bundle = bundle
                .payload
                .watchlists
                .iter()
                .any(|w| w.id == *key && w.updated_at_ms > *del_ts);
            if recreated_newer_in_bundle {
                continue;
            }
        }
        let deleted = workspace.apply_sync_tombstone_delete(kind, key, *del_ts)?;
        if deleted > 0 {
            report.applied_tombstones += deleted;
        }
    }

    // 2. Merge KV entries (excluding secrets)
    for kv in &bundle.payload.kv_entries {
        if is_secret_kv_key(&kv.key) {
            continue;
        }
        workspace.set_kv_with_ts(&kv.key, &kv.value, kv.updated_at_ms)?;
        report.merged_kv += 1;
    }

    // 3. Merge Watchlists (strict per-watchlist LWW using `wl.updated_at_ms`, NEVER `bundle.exported_at_ms`!)
    let existing_watchlists: HashMap<String, i64> = workspace
        .list_watchlists()?
        .into_iter()
        .map(|w| (w.id, w.updated_at_ms))
        .collect();
    for wl in &bundle.payload.watchlists {
        if is_tombstoned("watchlist", &wl.id, wl.updated_at_ms) {
            continue;
        }
        let local_ts = existing_watchlists.get(&wl.id).copied();
        if local_ts.is_none_or(|lt| wl.updated_at_ms >= lt)
            && workspace.upsert_watchlist_full(wl, wl.updated_at_ms)?
        {
            report.merged_watchlists += 1;
        }
    }

    // 4. Merge Layouts
    for lay in &bundle.payload.layouts {
        if is_tombstoned("layout", &lay.id, lay.updated_at_ms) {
            continue;
        }
        workspace.save_layout_with_ts(lay)?;
        report.merged_layouts += 1;
    }

    // 5. Merge Pane Indicators
    for pi in &bundle.payload.pane_indicators {
        workspace.save_pane_indicators_with_ts(&pi.slot_id, &pi.indicators, pi.updated_at_ms)?;
        report.merged_pane_indicators += 1;
    }

    // 6. Merge Indicator Templates
    for tpl in &bundle.payload.indicator_templates {
        if is_tombstoned("indicator_template", &tpl.id, tpl.updated_at_ms) {
            continue;
        }
        workspace.save_indicator_template_with_ts(tpl)?;
        report.merged_templates += 1;
    }

    // 7. Merge Drawings (LWW per `(ticker, id)`)
    let existing_drawings: HashMap<(String, String), i64> = workspace
        .list_all_drawings()?
        .into_iter()
        .map(|d| ((d.ticker, d.id), d.updated_at_ms))
        .collect();
    for d in &bundle.payload.drawings {
        let t_key = format!("{}::{}", d.ticker.trim().to_ascii_uppercase(), d.id);
        if is_tombstoned("drawing", &t_key, d.updated_at_ms) {
            continue;
        }
        let local_ts = existing_drawings
            .get(&(d.ticker.trim().to_ascii_uppercase(), d.id.clone()))
            .copied()
            .unwrap_or(i64::MIN);
        if d.updated_at_ms >= local_ts {
            workspace.upsert_drawing(d.clone())?;
            report.merged_drawings += 1;
        }
    }

    // 8. Merge Alerts
    let existing_alerts: HashMap<String, i64> = workspace
        .list_alerts()?
        .into_iter()
        .map(|a| (a.id, a.triggered_at_ms.unwrap_or(a.created_at_ms)))
        .collect();
    for a in &bundle.payload.alerts {
        let a_ts = a.triggered_at_ms.unwrap_or(a.created_at_ms);
        if is_tombstoned("alert", &a.id, a_ts) {
            continue;
        }
        let local_ts = existing_alerts.get(&a.id).copied().unwrap_or(i64::MIN);
        if a_ts >= local_ts {
            workspace.upsert_alert(a)?;
            report.merged_alerts += 1;
        }
    }

    // 9. Merge Journal Annotations
    for j in &bundle.payload.journal_annotations {
        workspace.upsert_journal_annotation_with_ts(j)?;
        report.merged_journal += 1;
    }

    // 10. Merge Replay Sessions
    for r in &bundle.payload.replay_sessions {
        if is_tombstoned("replay_session", &r.id, r.updated_at_ms) {
            continue;
        }
        workspace.save_replay_session_with_ts(r)?;
        report.merged_replay_sessions += 1;
    }

    // 11. Merge Saved Screener Presets (Wave 4)
    for sc in &bundle.payload.saved_screens {
        if is_tombstoned("saved_screen", &sc.id, sc.updated_at_ms) {
            continue;
        }
        workspace.save_screen_with_ts(sc)?;
        report.merged_saved_screens += 1;
    }

    // 12. Merge Symbol Color Flags (Wave 5)
    for fl in &bundle.payload.symbol_flags {
        if is_tombstoned("symbol_flag", &fl.ticker, fl.updated_at_ms) {
            continue;
        }
        workspace.set_symbol_flag_with_ts(fl)?;
        report.merged_symbol_flags += 1;
    }

    // 13. Merge Immutable SHA-256 Forward Shadow Scorecard (`Chặng 4B`, 60-Session Burn-In Ledger)
    if !bundle.payload.forward_shadow_scorecard.is_empty() {
        let brain_dir = default_agent_brain_dir(Some(data_dir));
        let mem = SumiAgentMemoryStore::open(&brain_dir, None)
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        report.merged_forward_scorecard = mem
            .merge_forward_shadow_entries_immutable(&bundle.payload.forward_shadow_scorecard)
            .map_err(|e| DesktopError::Validation(e.to_string()))?;
    }

    // 14. Merge Lightweight Companion Routine Sync (`Sumi v3.4.0` Wave 3 — 0 raw broker transactions)
    if let Some(routine_sync) = &bundle.payload.companion_routine_sync {
        let brain_dir = default_agent_brain_dir(Some(data_dir));
        let mem = SumiAgentMemoryStore::open(&brain_dir, None)
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        report.merged_companion_routine = mem
            .merge_companion_routine_sync_payload(routine_sync)
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
    }

    if workspace.list_watchlists()?.is_empty() {
        let _ = workspace.create_watchlist("wl_default", "Danh mục mặc định");
    }

    Ok(report)
}

/// Atomic file write (`tmp -> sync_all -> rename`) so iCloud / OneDrive / Dropbox never observe a half-written JSON.
pub fn write_bundle_atomic(path: &Path, bundle: &SumiWorkspaceBundleV1) -> DesktopResult<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!(
        "sumi.tmp.{}",
        Utc::now().timestamp_nanos_opt().unwrap_or(0)
    ));
    let bytes = serde_json::to_vec_pretty(bundle)?;
    {
        let mut f = fs::File::create(&tmp)?;
        std::io::Write::write_all(&mut f, &bytes)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

pub fn read_bundle_verified(path: &Path) -> DesktopResult<SumiWorkspaceBundleV1> {
    let raw = fs::read_to_string(path)?;
    let bundle: SumiWorkspaceBundleV1 = serde_json::from_str(&raw)?;
    bundle.verify_integrity()?;
    Ok(bundle)
}

/// Abstract bidirectional sync transport (implemented by `LocalFolderSyncTransport` today
/// and pre-wired for `DoraemiSyncTransport` once Migration 0006 is applied).
pub trait SyncTransport {
    fn transport_name(&self) -> &'static str;
    fn read_remote_bundle(&self) -> DesktopResult<Option<SumiWorkspaceBundleV1>>;
    fn write_remote_bundle(&self, bundle: &SumiWorkspaceBundleV1) -> DesktopResult<String>;
}

/// Immediate zero-server Cloud Folder transport (`iCloud Drive`, `OneDrive`, `Dropbox`, `Syncthing`, `Git`).
pub struct LocalFolderSyncTransport {
    pub folder: PathBuf,
}

impl LocalFolderSyncTransport {
    #[must_use]
    pub fn bundle_path(&self) -> PathBuf {
        self.folder.join(DEFAULT_SYNC_FILENAME)
    }
}

impl SyncTransport for LocalFolderSyncTransport {
    fn transport_name(&self) -> &'static str {
        "local_cloud_folder"
    }

    fn read_remote_bundle(&self) -> DesktopResult<Option<SumiWorkspaceBundleV1>> {
        let p = self.bundle_path();
        if !p.is_file() {
            return Ok(None);
        }
        Ok(Some(read_bundle_verified(&p)?))
    }

    fn write_remote_bundle(&self, bundle: &SumiWorkspaceBundleV1) -> DesktopResult<String> {
        let p = self.bundle_path();
        write_bundle_atomic(&p, bundle)?;
        Ok(p.display().to_string())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BidirectionalFolderSyncResult {
    pub bundle_path: String,
    pub pulled_and_merged: bool,
    pub merge_report: Option<WorkspaceMergeReport>,
    pub pushed_sha256: String,
    pub synced_at_ms: i64,
}

/// Performs full bidirectional sync (`Pull -> Verify SHA-256 -> Backup -> LWW Merge -> Export -> Atomic Push`)
/// against `folder` and updates `sync_config.json`.
pub fn sync_bidirectional_folder(
    workspace: &WorkspaceStore,
    data_dir: &Path,
    config_dir: &Path,
    folder: &Path,
) -> DesktopResult<BidirectionalFolderSyncResult> {
    let mut cfg = load_sync_config(config_dir);
    let transport = LocalFolderSyncTransport {
        folder: folder.to_path_buf(),
    };

    let mut merge_report = None;
    let mut pulled_and_merged = false;
    if let Some(remote_bundle) = transport.read_remote_bundle()? {
        merge_report = Some(merge_bundle_into_store(
            workspace,
            &remote_bundle,
            data_dir,
        )?);
        pulled_and_merged = true;
    }

    let merged_local = SumiWorkspaceBundleV1::build_from_store(workspace, &cfg.device_id)?;
    let bundle_path = transport.write_remote_bundle(&merged_local)?;
    let now_ms = Utc::now().timestamp_millis();

    cfg.sync_folder = Some(folder.display().to_string());
    cfg.last_synced_at_ms = Some(now_ms);
    cfg.last_synced_sha256 = Some(merged_local.payload_sha256.clone());
    save_sync_config(config_dir, &cfg)?;

    Ok(BidirectionalFolderSyncResult {
        bundle_path,
        pulled_and_merged,
        merge_report,
        pushed_sha256: merged_local.payload_sha256,
        synced_at_ms: now_ms,
    })
}

/// Runs bidirectional Cloud Folder sync automatically on application startup when
/// `sync_config.json` has `auto_sync_on_launch = true` and a valid mounted folder (`W6-02`).
/// Never crashes startup if the cloud drive is temporarily unavailable.
pub fn maybe_run_auto_sync_on_launch(
    workspace: &WorkspaceStore,
    data_dir: &Path,
    config_dir: &Path,
) -> Option<BidirectionalFolderSyncResult> {
    let cfg = load_sync_config(config_dir);
    if !cfg.auto_sync_on_launch {
        return None;
    }
    let folder_str = cfg.sync_folder.as_deref()?.trim();
    if folder_str.is_empty() {
        return None;
    }
    let folder = PathBuf::from(folder_str);
    if !folder.is_dir() {
        tracing::warn!(
            folder = %folder.display(),
            "auto_sync_on_launch skipped: cloud sync folder is currently unavailable"
        );
        return None;
    }
    match sync_bidirectional_folder(workspace, data_dir, config_dir, &folder) {
        Ok(res) => {
            tracing::info!(
                bundle = %res.bundle_path,
                pulled = res.pulled_and_merged,
                sha256 = %res.pushed_sha256,
                "auto_sync_on_launch completed cleanly"
            );
            Some(res)
        }
        Err(err) => {
            tracing::warn!(
                folder = %folder.display(),
                error = %err,
                "auto_sync_on_launch failed (non-fatal)"
            );
            None
        }
    }
}

// ============================================================================
// Tier 2 Active Cloud Transport: Doraemi OAuth 2.1 + PKCE (`S256`) `/sync/v1`
// with 0-Login Shared `VaultEnvelopeV1` (`Yumeko <-> Sumi`) & Auto-Refresh
// ============================================================================

pub const DORAEMI_SUMI_WORKSPACE_ENTITY_KIND: &str = "sumi_workspace_bundle";
pub const DORAEMI_SUMI_KT01_VERDICT_ENTITY_KIND: &str = "sumi_kt01_verdict";
pub const DORAEMI_WEEKLY_SCENARIO_PLAN_ENTITY_KIND: &str = "weekly_scenario_plan";
pub const DORAEMI_VAULT_AAD: &str = "doraemi_sync";
pub const DORAEMI_DEFAULT_BASE_URL: &str = "https://ai.hieupb.io.vn";
pub const DORAEMI_SUMI_OAUTH_SCOPES: &[&str] = &[
    "market:read",
    "knowledge:read",
    "research:read",
    "research:write",
    "reports:read",
    "reports:write",
    "portfolio:read",
    "personal:read",
    "sync:rw",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PkcePair {
    pub code_verifier: String,
    pub code_challenge: String,
    pub state: String,
}

/// Generates RFC 7636 S256 PKCE verifier, challenge, and OAuth state matching Yumeko's Doraemi flow.
#[must_use]
pub fn generate_doraemi_pkce_pair() -> PkcePair {
    let raw = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let code_verifier = URL_SAFE_NO_PAD.encode(raw.as_bytes());
    let mut hasher = Sha256::new();
    hasher.update(code_verifier.as_bytes());
    let code_challenge = URL_SAFE_NO_PAD.encode(hasher.finalize());
    let state = Uuid::new_v4().simple().to_string();
    PkcePair {
        code_verifier,
        code_challenge,
        state,
    }
}

fn default_doraemi_auth_mode() -> String {
    "oauth_pkce".to_owned()
}

/// Binary/schema-compatible with `yumeko-source-doraemi::DoraemiSyncCredentials` so Sumi can
/// decrypt, borrow, and safely rotate tokens in Yumeko's shared `VaultEnvelopeV1` without
/// losing any Yumeko fields (`client_id`, `scope`, `auth_mode`, `device_id`, `updated_at`).
#[derive(Clone, Serialize, Deserialize)]
pub struct DoraemiSyncCredentials {
    pub base_url: String,
    #[serde(default)]
    pub access_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    #[serde(default = "default_doraemi_auth_mode")]
    pub auth_mode: String,
    #[serde(default)]
    pub device_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub granted_scopes: Vec<String>,
}

impl DoraemiSyncCredentials {
    /// Returns deduplicated lowercase effective OAuth scopes combining `scope.split_whitespace()`
    /// (Yumeko's space-delimited format) with `granted_scopes`.
    #[must_use]
    pub fn effective_scopes(&self) -> Vec<String> {
        let mut out = std::collections::BTreeSet::new();
        if let Some(ref raw_s) = self.scope {
            for tok in raw_s.split(|c: char| c.is_whitespace() || c == ',') {
                let norm = tok.trim().to_ascii_lowercase();
                if !norm.is_empty() {
                    out.insert(norm);
                }
            }
        }
        for g in &self.granted_scopes {
            for tok in g.split(|c: char| c.is_whitespace() || c == ',') {
                let norm = tok.trim().to_ascii_lowercase();
                if !norm.is_empty() {
                    out.insert(norm);
                }
            }
        }
        out.into_iter().collect()
    }

    #[must_use]
    pub fn has_all_scopes(&self, required: &[&str]) -> bool {
        if required.is_empty() {
            return true;
        }
        let eff = self.effective_scopes();
        if eff.iter().any(|s| s == "*") {
            return true;
        }
        required.iter().all(|req| {
            let target = req.trim().to_ascii_lowercase();
            eff.iter().any(|g| g == &target)
        })
    }
}

impl std::fmt::Debug for DoraemiSyncCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DoraemiSyncCredentials")
            .field("base_url", &self.base_url)
            .field("device_id", &self.device_id)
            .field("auth_mode", &self.auth_mode)
            .field("client_id", &self.client_id.as_ref().map(|_| "[REDACTED]"))
            .field("access_token", &"[REDACTED]")
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("expires_at", &self.expires_at)
            .field("scope", &self.scope)
            .finish()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoraemiTransportStatusDto {
    pub configured: bool,
    pub source_file: Option<String>,
    pub base_url: Option<String>,
    pub migration_0006_required_note: String,
    pub ready_for_cloud_push: bool,
    #[serde(default)]
    pub borrowed_from_yumeko: bool,
    #[serde(default)]
    pub vault_encrypted: bool,
    #[serde(default)]
    pub has_refresh_token: bool,
    #[serde(default)]
    pub auth_mode: Option<String>,
    #[serde(default)]
    pub expires_at: Option<String>,
    #[serde(default)]
    pub granted_scopes: Vec<String>,
    #[serde(default)]
    pub has_portfolio_read: bool,
    #[serde(default)]
    pub has_personal_read: bool,
    #[serde(default)]
    pub personal_scope_upgrade_required: bool,
}

#[derive(Debug, Clone)]
pub struct ResolvedDoraemiSession {
    pub creds: DoraemiSyncCredentials,
    pub source_path: PathBuf,
    pub borrowed_from_yumeko: bool,
    pub vault_encrypted: bool,
}

fn access_token_strictly_expired(creds: &DoraemiSyncCredentials) -> bool {
    if creds.access_token.trim().is_empty() {
        return true;
    }
    if let Some(ref exp_raw) = creds.expires_at {
        match parse_rfc3339_utc(exp_raw) {
            Some(exp) => exp <= Utc::now(),
            None => true,
        }
    } else {
        false
    }
}

fn credentials_have_active_auth(creds: &DoraemiSyncCredentials) -> bool {
    let has_url = !creds.base_url.trim().is_empty();
    let has_at_usable =
        !creds.access_token.trim().is_empty() && !access_token_strictly_expired(creds);
    let has_rt = creds
        .refresh_token
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());
    has_url && (has_at_usable || has_rt) && creds.auth_mode.trim() != "logged_out"
}

fn parse_rfc3339_utc(raw: &str) -> Option<DateTime<Utc>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    DateTime::parse_from_rfc3339(trimmed)
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
}

fn normalize_doraemi_base_url(raw: &str) -> DesktopResult<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    let stripped = trimmed
        .strip_suffix("/mcp")
        .or_else(|| trimmed.strip_suffix("/sync/v1"))
        .unwrap_or(trimmed)
        .trim_end_matches('/');
    if !(stripped.starts_with("http://") || stripped.starts_with("https://")) {
        return Err(DesktopError::Validation(
            "URL Doraemi phải bắt đầu bằng http:// hoặc https://".to_owned(),
        ));
    }
    Ok(stripped.to_owned())
}

/// Resolves Doraemi credentials checking:
/// 1. Explicit env override `DORAEMI_SYNC_CREDENTIALS_PATH` (if set and no explicit paths given)
/// 2. Sumi standalone vault (`<SUMI_CONFIG_DIR>/doraemi_sync.json`) if active and fresh
/// 3. Shared Yumeko `VaultEnvelopeV1` (`<YUMEKO_CONFIG_DIR>/doraemi_sync.json`, 0-Login!) —
///    automatically preferred when Sumi's standalone session is expired/stale while Yumeko's
///    shared vault holds a newer or non-expired live session.
pub fn resolve_doraemi_session_with_paths(
    sumi_path: &Path,
    yumeko_path: &Path,
) -> Option<ResolvedDoraemiSession> {
    resolve_doraemi_session_with_paths_requiring_scopes(sumi_path, yumeko_path, &[])
}

/// Scope-aware Doraemi session resolver (`Sumi v3.4.0` Wave 1):
/// Prevents `Session Shadowing` by automatically borrowing Yumeko's `0-Login VaultEnvelopeV1`
/// session when Sumi's standalone vault holds an older session lacking `required_scopes`
/// (e.g. `&["personal:read"]`).
#[must_use]
pub fn resolve_doraemi_session_with_paths_requiring_scopes(
    sumi_path: &Path,
    yumeko_path: &Path,
    required_scopes: &[&str],
) -> Option<ResolvedDoraemiSession> {
    let sumi_session = if sumi_path.is_file() {
        read_vault_json_readonly::<DoraemiSyncCredentials>(sumi_path, DORAEMI_VAULT_AAD)
            .ok()
            .filter(|(creds, _)| credentials_have_active_auth(creds))
            .map(|(creds, vault_encrypted)| ResolvedDoraemiSession {
                creds,
                source_path: sumi_path.to_path_buf(),
                borrowed_from_yumeko: false,
                vault_encrypted,
            })
    } else {
        None
    };

    let yumeko_session = if yumeko_path != sumi_path && yumeko_path.is_file() {
        read_vault_json_readonly::<DoraemiSyncCredentials>(yumeko_path, DORAEMI_VAULT_AAD)
            .ok()
            .filter(|(creds, _)| credentials_have_active_auth(creds))
            .map(|(creds, vault_encrypted)| ResolvedDoraemiSession {
                creds,
                source_path: yumeko_path.to_path_buf(),
                borrowed_from_yumeko: true,
                vault_encrypted,
            })
    } else {
        None
    };

    match (sumi_session, yumeko_session) {
        (Some(sumi_s), Some(yk_s)) => {
            let sumi_scope_ok = sumi_s.creds.has_all_scopes(required_scopes);
            let yk_scope_ok = yk_s.creds.has_all_scopes(required_scopes);
            if !sumi_scope_ok && yk_scope_ok {
                return Some(yk_s);
            }
            if sumi_scope_ok && !yk_scope_ok {
                return Some(sumi_s);
            }
            if !sumi_scope_ok && !yk_scope_ok && !required_scopes.is_empty() {
                return None;
            }
            let sumi_needs = token_needs_refresh(&sumi_s.creds);
            let yk_needs = token_needs_refresh(&yk_s.creds);
            if sumi_needs && !yk_needs {
                return Some(yk_s);
            }
            if sumi_needs {
                let sumi_upd = sumi_s
                    .creds
                    .updated_at
                    .as_deref()
                    .and_then(parse_rfc3339_utc);
                let yk_upd = yk_s.creds.updated_at.as_deref().and_then(parse_rfc3339_utc);
                if let (Some(su), Some(yu)) = (sumi_upd, yk_upd)
                    && yu > su
                {
                    return Some(yk_s);
                }
            }
            Some(sumi_s)
        }
        (Some(sumi_s), None) => sumi_s
            .creds
            .has_all_scopes(required_scopes)
            .then_some(sumi_s),
        (None, Some(yk_s)) => yk_s.creds.has_all_scopes(required_scopes).then_some(yk_s),
        (None, None) => None,
    }
}

#[must_use]
pub fn resolve_doraemi_session_requiring_scopes(
    required_scopes: &[&str],
) -> Option<ResolvedDoraemiSession> {
    let (sumi_p, yumeko_p) = default_credential_paths();
    resolve_doraemi_session_with_paths_requiring_scopes(&sumi_p, &yumeko_p, required_scopes)
}

fn default_credential_paths() -> (PathBuf, PathBuf) {
    if let Ok(custom) = std::env::var("DORAEMI_SYNC_CREDENTIALS_PATH")
        && !custom.trim().is_empty()
    {
        let p = PathBuf::from(custom.trim());
        return (p.clone(), p);
    }
    (
        sumi_config_dir().join("doraemi_sync.json"),
        yumeko_config_dir().join("doraemi_sync.json"),
    )
}

/// Inspects local Doraemi OAuth 2.1 credentials (0 network calls, zero secret disclosure),
/// decrypting `VaultEnvelopeV1` (`yumeko_vault_v: 1`, `AES-256-GCM`, `ciphertext_b64`, macOS `0600`
/// + Windows `DPAPI`) as well as legacy plaintext JSON.
#[must_use]
pub fn inspect_doraemi_transport_status_with_paths(
    sumi_path: &Path,
    yumeko_path: &Path,
) -> DoraemiTransportStatusDto {
    if let Some(session) = resolve_doraemi_session_with_paths(sumi_path, yumeko_path) {
        let personal_scoped = resolve_doraemi_session_with_paths_requiring_scopes(
            sumi_path,
            yumeko_path,
            &["personal:read"],
        );
        let eff_session = personal_scoped.unwrap_or(session);
        let granted_scopes = eff_session.creds.effective_scopes();
        let has_portfolio_read = eff_session.creds.has_all_scopes(&["portfolio:read"]);
        let has_personal_read = eff_session.creds.has_all_scopes(&["personal:read"]);
        let personal_scope_upgrade_required = !has_personal_read;
        let has_rt = eff_session
            .creds
            .refresh_token
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());
        let note = if eff_session.borrowed_from_yumeko {
            if has_personal_read {
                "Đã tự động mượn phiên Google SSO từ Kho Phiên Chung Yumeko (VaultEnvelopeV1 AES-256-GCM · 0-Login · có personal:read). Sẵn sàng đồng bộ Danh mục thật 2021–2026 & /sync/v1.".to_owned()
            } else {
                "Đã mượn phiên từ Kho Phiên Chung Yumeko nhưng chưa có quyền chỉ đọc personal:read. Bấm Nâng cấp OAuth 1 chạm bên dưới để đồng bộ Danh mục thật 2021–2026.".to_owned()
            }
        } else if has_personal_read {
            "Đã đăng nhập Doraemi OAuth 2.1 độc lập (vn.qmv.sumi.desktop · có personal:read). Sẵn sàng đồng bộ Danh mục thật 2021–2026 & /sync/v1.".to_owned()
        } else {
            "Phiên Sumi OAuth 2.1 hiện chưa có quyền chỉ đọc personal:read. Bấm Nâng cấp OAuth 1 chạm để đồng bộ Danh mục thật 2021–2026.".to_owned()
        };
        return DoraemiTransportStatusDto {
            configured: true,
            source_file: Some(eff_session.source_path.display().to_string()),
            base_url: Some(eff_session.creds.base_url),
            migration_0006_required_note: note,
            ready_for_cloud_push: true,
            borrowed_from_yumeko: eff_session.borrowed_from_yumeko,
            vault_encrypted: eff_session.vault_encrypted,
            has_refresh_token: has_rt,
            auth_mode: Some(eff_session.creds.auth_mode),
            expires_at: eff_session.creds.expires_at,
            granted_scopes,
            has_portfolio_read,
            has_personal_read,
            personal_scope_upgrade_required,
        };
    }

    DoraemiTransportStatusDto {
        configured: false,
        source_file: None,
        base_url: None,
        migration_0006_required_note: "Chưa tìm thấy phiên Google SSO trong Kho Phiên Chung Yumeko hoặc Sumi. Hãy đăng nhập 1 lần trên Yumeko.app (0-Login) hoặc bấm Đăng nhập Google SSO bên dưới.".to_owned(),
        ready_for_cloud_push: false,
        borrowed_from_yumeko: false,
        vault_encrypted: false,
        has_refresh_token: false,
        auth_mode: None,
        expires_at: None,
        granted_scopes: Vec::new(),
        has_portfolio_read: false,
        has_personal_read: false,
        personal_scope_upgrade_required: false,
    }
}

#[must_use]
pub fn inspect_doraemi_transport_status() -> DoraemiTransportStatusDto {
    let (sumi_path, yumeko_path) = default_credential_paths();
    inspect_doraemi_transport_status_with_paths(&sumi_path, &yumeko_path)
}

fn doraemi_refresh_mutex() -> &'static tokio::sync::Mutex<()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

fn token_needs_refresh(creds: &DoraemiSyncCredentials) -> bool {
    let has_rt = creds
        .refresh_token
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());
    if !has_rt {
        return false;
    }
    if creds.access_token.trim().is_empty() {
        return true;
    }
    if let Some(ref exp_raw) = creds.expires_at {
        match parse_rfc3339_utc(exp_raw) {
            Some(exp) => (exp - TimeDelta::seconds(60)) <= Utc::now(),
            None => true,
        }
    } else {
        false
    }
}

const REFRESH_FILE_LOCK_WAIT_TIMEOUT: Duration = Duration::from_secs(16);
const REFRESH_FILE_LOCK_SAFETY_CEILING: Duration = Duration::from_secs(45);

struct RefreshFileLockGuard {
    lock_path: PathBuf,
    owner_pid: u32,
}

impl RefreshFileLockGuard {
    async fn acquire(cred_path: &Path) -> DesktopResult<Self> {
        Self::acquire_with_timeout(cred_path, REFRESH_FILE_LOCK_WAIT_TIMEOUT).await
    }

    async fn acquire_with_timeout(cred_path: &Path, timeout: Duration) -> DesktopResult<Self> {
        let lock_path = cred_path.with_extension("json.refresh.lock");
        if let Some(parent) = lock_path.parent()
            && !parent.as_os_str().is_empty()
        {
            let _ = fs::create_dir_all(parent);
        }
        let self_pid = std::process::id();
        let deadline = tokio::time::Instant::now() + timeout;

        loop {
            if let Ok(meta) = fs::metadata(&lock_path) {
                let age = meta
                    .modified()
                    .ok()
                    .and_then(|m| m.elapsed().ok())
                    .unwrap_or_default();
                let lock_pid = fs::read_to_string(&lock_path)
                    .ok()
                    .and_then(|raw| raw.trim().parse::<u32>().ok());
                let should_evict = match lock_pid {
                    Some(pid) => {
                        !crate::deeplink::is_pid_alive(pid)
                            || age > REFRESH_FILE_LOCK_SAFETY_CEILING
                    }
                    None => age > Duration::from_secs(5),
                };
                if should_evict {
                    let _ = fs::remove_file(&lock_path);
                }
            }

            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&lock_path)
            {
                Ok(mut f) => {
                    let _ = std::io::Write::write_all(&mut f, format!("{self_pid}").as_bytes());
                    let _ = f.sync_all();
                    return Ok(Self {
                        lock_path,
                        owner_pid: self_pid,
                    });
                }
                Err(_) => {
                    if tokio::time::Instant::now() >= deadline {
                        return Err(DesktopError::Internal(
                            "Khóa làm mới phiên Doraemi đang bận bởi tiến trình song sinh quá 16 giây (fail-closed chống refresh_token replay). Vui lòng thử lại sau giây lát."
                                .to_owned(),
                        ));
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            }
        }
    }
}

impl Drop for RefreshFileLockGuard {
    fn drop(&mut self) {
        let can_remove = match fs::read_to_string(&self.lock_path) {
            Ok(raw) => raw
                .trim()
                .parse::<u32>()
                .map_or(true, |pid| pid == self.owner_pid),
            Err(_) => true,
        };
        if can_remove {
            let _ = fs::remove_file(&self.lock_path);
        }
    }
}

#[derive(Debug)]
struct OAuthRefreshFailure {
    http_status: Option<u16>,
    error: DesktopError,
}

impl OAuthRefreshFailure {
    fn is_revoked_or_unusable_grant(&self) -> bool {
        matches!(self.http_status, Some(400 | 401 | 403))
            || matches!(self.error, DesktopError::Validation(_))
    }
}

async fn perform_oauth_refresh_locked(
    session: &ResolvedDoraemiSession,
) -> Result<ResolvedDoraemiSession, OAuthRefreshFailure> {
    let rt = session
        .creds
        .refresh_token
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| OAuthRefreshFailure {
            http_status: None,
            error: DesktopError::Validation(
                "Phiên OAuth Doraemi đã hết hạn và thiếu refresh_token. Vui lòng đăng nhập lại."
                    .to_owned(),
            ),
        })?;
    let cid = session
        .creds
        .client_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| OAuthRefreshFailure {
            http_status: None,
            error: DesktopError::Validation(
                "Thiếu client_id để tự làm mới phiên Doraemi. Vui lòng đăng nhập lại.".to_owned(),
            ),
        })?;

    let base_url = normalize_doraemi_base_url(&session.creds.base_url).map_err(|error| {
        OAuthRefreshFailure {
            http_status: None,
            error,
        }
    })?;
    let token_url = format!("{base_url}/oauth/token");
    let form_body = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("grant_type", "refresh_token")
        .append_pair("client_id", cid)
        .append_pair("refresh_token", rt)
        .finish();

    sumi_data::ensure_rustls_crypto_provider();
    let mut builder = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none());
    if base_url.starts_with("http://127.0.0.1")
        || base_url.starts_with("http://localhost")
        || base_url.starts_with("http://[::1]")
    {
        builder = builder.no_proxy();
    }
    let http = builder.build().map_err(|e| OAuthRefreshFailure {
        http_status: None,
        error: DesktopError::Internal(e.to_string()),
    })?;

    let resp = http
        .post(&token_url)
        .header(
            CONTENT_TYPE,
            HeaderValue::from_static("application/x-www-form-urlencoded"),
        )
        .header(ACCEPT, HeaderValue::from_static("application/json"))
        .body(form_body)
        .send()
        .await
        .map_err(|e| OAuthRefreshFailure {
            http_status: None,
            error: DesktopError::Internal(format!("doraemi_oauth_refresh_network_error: {e}")),
        })?;

    let status = resp.status();
    let body = resp.text().await.map_err(|e| OAuthRefreshFailure {
        http_status: Some(status.as_u16()),
        error: DesktopError::Internal(e.to_string()),
    })?;
    if !status.is_success() {
        // Cross-process rotation recovery (`MED-02`): if sibling `Yumeko.app` just rotated a
        // single-use refresh token into the shared vault file, adopt the fresh token cleanly!
        if let Ok((reloaded, enc)) = read_vault_json_readonly::<DoraemiSyncCredentials>(
            &session.source_path,
            DORAEMI_VAULT_AAD,
        ) && reloaded.access_token.trim() != session.creds.access_token.trim()
            && !reloaded.access_token.trim().is_empty()
            && !token_needs_refresh(&reloaded)
        {
            return Ok(ResolvedDoraemiSession {
                creds: reloaded,
                source_path: session.source_path.clone(),
                borrowed_from_yumeko: session.borrowed_from_yumeko,
                vault_encrypted: enc,
            });
        }
        return Err(OAuthRefreshFailure {
            http_status: Some(status.as_u16()),
            error: DesktopError::Internal(format!(
                "Tự làm mới phiên Doraemi thất bại (HTTP {}). Vui lòng đăng nhập lại trên Yumeko hoặc Sumi.",
                status.as_u16()
            )),
        });
    }
    let tok_json: Value = serde_json::from_str(&body).map_err(|e| OAuthRefreshFailure {
        http_status: Some(status.as_u16()),
        error: DesktopError::from(e),
    })?;
    let new_at = tok_json
        .get("access_token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .ok_or_else(|| OAuthRefreshFailure {
            http_status: Some(status.as_u16()),
            error: DesktopError::Internal("refresh_response_missing_access_token".to_owned()),
        })?;
    let new_rt = tok_json
        .get("refresh_token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| session.creds.refresh_token.clone());
    let expires_in = tok_json
        .get("expires_in")
        .and_then(Value::as_i64)
        .unwrap_or(900)
        .max(30);
    let expires_at = Some((Utc::now() + TimeDelta::seconds(expires_in)).to_rfc3339());
    let new_scope = tok_json
        .get("scope")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| session.creds.scope.clone());
    let preserved_auth_mode = if session.creds.auth_mode.trim().is_empty() {
        "oauth_pkce".to_owned()
    } else {
        session.creds.auth_mode.clone()
    };

    let updated = DoraemiSyncCredentials {
        base_url,
        access_token: new_at,
        refresh_token: new_rt,
        client_id: session.creds.client_id.clone(),
        expires_at,
        scope: new_scope,
        auth_mode: preserved_auth_mode,
        device_id: if session.creds.device_id.trim().is_empty() {
            default_device_id()
        } else {
            session.creds.device_id.clone()
        },
        updated_at: Some(Utc::now().to_rfc3339()),
        granted_scopes: session.creds.granted_scopes.clone(),
    };

    // Atomically re-seal as VaultEnvelopeV1 (`0600`) so both Yumeko and Sumi share the rotated token
    write_vault_json(&session.source_path, DORAEMI_VAULT_AAD, &updated).map_err(|error| {
        OAuthRefreshFailure {
            http_status: None,
            error: DesktopError::from(error),
        }
    })?;
    Ok(ResolvedDoraemiSession {
        creds: updated,
        source_path: session.source_path.clone(),
        borrowed_from_yumeko: session.borrowed_from_yumeko,
        vault_encrypted: true,
    })
}

async fn refresh_single_vault_session_locked(
    target_path: &Path,
    borrowed_from_yumeko: bool,
    fallback_initial: ResolvedDoraemiSession,
    force_refresh: bool,
    failed_access_token: Option<&str>,
) -> Result<ResolvedDoraemiSession, OAuthRefreshFailure> {
    let _file_lock = RefreshFileLockGuard::acquire(target_path)
        .await
        .map_err(|error| OAuthRefreshFailure {
            http_status: None,
            error,
        })?;

    // Anti-replay disk re-read BEFORE calling `/oauth/token`: if sibling `Yumeko.app` (or a concurrent
    // worker) already rotated a fresh `access_token` different from `failed_access_token`, adopt it!
    let latest =
        match read_vault_json_readonly::<DoraemiSyncCredentials>(target_path, DORAEMI_VAULT_AAD) {
            Ok((reloaded_creds, vault_encrypted))
                if credentials_have_active_auth(&reloaded_creds) =>
            {
                ResolvedDoraemiSession {
                    creds: reloaded_creds,
                    source_path: target_path.to_path_buf(),
                    borrowed_from_yumeko,
                    vault_encrypted,
                }
            }
            _ => fallback_initial,
        };

    if !latest.creds.access_token.trim().is_empty() && !token_needs_refresh(&latest.creds) {
        if !force_refresh {
            return Ok(latest);
        }
        if let Some(failed_tok) = failed_access_token.map(str::trim).filter(|s| !s.is_empty())
            && latest.creds.access_token.trim() != failed_tok
        {
            return Ok(latest);
        }
    }

    perform_oauth_refresh_locked(&latest).await
}

/// Resolves active Doraemi credentials (preferring Sumi standalone, falling back 0-login to
/// Yumeko's shared `VaultEnvelopeV1`) and auto-refreshes if `expires_at` is within `< 60s`.
pub async fn ensure_fresh_doraemi_session(
    explicit_paths: Option<(&Path, &Path)>,
    force_refresh: bool,
) -> DesktopResult<ResolvedDoraemiSession> {
    ensure_fresh_doraemi_session_with_failed_token(explicit_paths, force_refresh, None).await
}

pub async fn ensure_fresh_doraemi_session_requiring_scopes(
    explicit_paths: Option<(&Path, &Path)>,
    required_scopes: &[&str],
    force_refresh: bool,
) -> DesktopResult<ResolvedDoraemiSession> {
    ensure_fresh_doraemi_session_requiring_scopes_with_failed_token(
        explicit_paths,
        required_scopes,
        force_refresh,
        None,
    )
    .await
}

pub async fn ensure_fresh_doraemi_session_with_failed_token(
    explicit_paths: Option<(&Path, &Path)>,
    force_refresh: bool,
    failed_access_token: Option<&str>,
) -> DesktopResult<ResolvedDoraemiSession> {
    ensure_fresh_doraemi_session_requiring_scopes_with_failed_token(
        explicit_paths,
        &[],
        force_refresh,
        failed_access_token,
    )
    .await
}

pub async fn ensure_fresh_doraemi_session_requiring_scopes_with_failed_token(
    explicit_paths: Option<(&Path, &Path)>,
    required_scopes: &[&str],
    force_refresh: bool,
    failed_access_token: Option<&str>,
) -> DesktopResult<ResolvedDoraemiSession> {
    let (def_sumi, def_yumeko) = default_credential_paths();
    let (sumi_p, yumeko_p) = explicit_paths.unwrap_or((&def_sumi, &def_yumeko));

    let initial = resolve_doraemi_session_with_paths_requiring_scopes(
        sumi_p,
        yumeko_p,
        required_scopes,
    )
    .ok_or_else(|| {
        if !required_scopes.is_empty()
            && resolve_doraemi_session_with_paths(sumi_p, yumeko_p).is_some()
        {
            DesktopError::Validation(format!(
                "SCOPE_REQUIRED: Phiên Doraemi hiện tại thiếu quyền chỉ đọc ({}). Vui lòng bấm Nâng Cấp Quyền OAuth 1 chạm trong Sumi.",
                required_scopes.join(", ")
            ))
        } else {
            DesktopError::Validation(
                "Chưa có phiên đăng nhập Doraemi. Hãy đăng nhập 1 lần trên Yumeko.app (0-Login) hoặc bấm Đăng nhập Google SSO ngay trong Sumi.".to_owned(),
            )
        }
    })?;

    if !force_refresh && !token_needs_refresh(&initial.creds) {
        return Ok(initial);
    }

    let eff_failed_tok = failed_access_token
        .map(ToOwned::to_owned)
        .or_else(|| force_refresh.then(|| initial.creds.access_token.clone()));

    let _guard = doraemi_refresh_mutex().lock().await;
    let target_path = initial.source_path.clone();
    let is_borrowed = initial.borrowed_from_yumeko;

    match refresh_single_vault_session_locked(
        &target_path,
        is_borrowed,
        initial,
        force_refresh,
        eff_failed_tok.as_deref(),
    )
    .await
    {
        Ok(refreshed) => Ok(refreshed),
        Err(primary_fail) => {
            // If standalone `sumi_p` is expired or revoked (`400`/`401`) while shared Yumeko vault
            // `~/.config/yumeko/doraemi_sync.json` has an active session, fall back seamlessly!
            if !is_borrowed
                && sumi_p != yumeko_p
                && primary_fail.is_revoked_or_unusable_grant()
                && yumeko_p.is_file()
                && let Ok((yk_creds, yk_enc)) =
                    read_vault_json_readonly::<DoraemiSyncCredentials>(yumeko_p, DORAEMI_VAULT_AAD)
                && credentials_have_active_auth(&yk_creds)
                && yk_creds.has_all_scopes(required_scopes)
            {
                let yk_initial = ResolvedDoraemiSession {
                    creds: yk_creds,
                    source_path: yumeko_p.to_path_buf(),
                    borrowed_from_yumeko: true,
                    vault_encrypted: yk_enc,
                };
                let yk_res = if !token_needs_refresh(&yk_initial.creds) {
                    Ok(yk_initial)
                } else {
                    refresh_single_vault_session_locked(yumeko_p, true, yk_initial, false, None)
                        .await
                };
                if let Ok(adopted_yumeko) = yk_res {
                    let _ = fs::remove_file(sumi_p);
                    return Ok(adopted_yumeko);
                }
            }
            Err(primary_fail.error)
        }
    }
}

/// Active async HTTP client for Doraemi `/sync/v1/{status,push,pull}` (`rustls-tls`, zero redirects).
#[derive(Clone)]
pub struct DoraemiSyncTransport {
    base_url: String,
    bearer_token: String,
    http: reqwest::Client,
}

impl DoraemiSyncTransport {
    pub fn new(base_url: &str, bearer_token: &str, timeout: Duration) -> DesktopResult<Self> {
        let normalized = normalize_doraemi_base_url(base_url)?;
        let token = bearer_token.trim().to_owned();
        if token.is_empty() {
            return Err(DesktopError::Validation(
                "Thiếu Bearer token Doraemi OAuth 2.1".to_owned(),
            ));
        }
        sumi_data::ensure_rustls_crypto_provider();
        let mut builder = reqwest::Client::builder()
            .timeout(timeout)
            .redirect(reqwest::redirect::Policy::none());
        if normalized.starts_with("http://127.0.0.1")
            || normalized.starts_with("http://localhost")
            || normalized.starts_with("http://[::1]")
        {
            builder = builder.no_proxy();
        }
        let http = builder
            .build()
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        Ok(Self {
            base_url: normalized,
            bearer_token: token,
            http,
        })
    }

    fn auth_headers(&self) -> DesktopResult<HeaderMap> {
        let mut h = HeaderMap::new();
        h.insert(ACCEPT, HeaderValue::from_static("application/json"));
        h.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        let val =
            HeaderValue::from_str(&format!("Bearer {}", self.bearer_token)).map_err(|_| {
                DesktopError::Validation("Bearer token chứa ký tự không hợp lệ".to_owned())
            })?;
        h.insert(AUTHORIZATION, val);
        Ok(h)
    }

    /// Probes `GET /sync/v1/status` on Doraemi to inspect remote head revision.
    pub async fn probe_status(&self) -> DesktopResult<Value> {
        let url = format!("{}/sync/v1/status", self.base_url);
        let resp = self
            .http
            .get(&url)
            .headers(self.auth_headers()?)
            .send()
            .await
            .map_err(|e| DesktopError::Internal(format!("doraemi_sync_status_error: {e}")))?;
        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        if !status.is_success() {
            return Err(DesktopError::Internal(format!(
                "Doraemi /sync/v1/status HTTP {}: {}",
                status.as_u16(),
                text.chars().take(200).collect::<String>()
            )));
        }
        Ok(serde_json::from_str(&text)?)
    }

    async fn push_items_raw(
        &self,
        device_id: &str,
        items: Vec<Value>,
    ) -> Result<Value, (Option<StatusCode>, DesktopError)> {
        let url = format!("{}/sync/v1/push", self.base_url);
        let body = serde_json::json!({
            "device_id": device_id,
            "items": items,
        });
        let headers = self.auth_headers().map_err(|e| (None, e))?;
        let resp = self
            .http
            .post(&url)
            .headers(headers)
            .json(&body)
            .send()
            .await
            .map_err(|e| {
                (
                    None,
                    DesktopError::Internal(format!("doraemi_sync_push_error: {e}")),
                )
            })?;
        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| (Some(status), DesktopError::Internal(e.to_string())))?;
        if !status.is_success() {
            return Err((
                Some(status),
                DesktopError::Internal(format!(
                    "Doraemi /sync/v1/push HTTP {}: {}",
                    status.as_u16(),
                    text.chars().take(240).collect::<String>()
                )),
            ));
        }
        serde_json::from_str(&text).map_err(|e| (Some(status), DesktopError::from(e)))
    }

    /// Pushes a verified `SumiWorkspaceBundleV1` as `entity_kind = "sumi_workspace_bundle"`.
    pub async fn push_workspace_bundle(
        &self,
        device_id: &str,
        bundle: &SumiWorkspaceBundleV1,
    ) -> DesktopResult<Value> {
        bundle.verify_integrity()?;
        let payload_json = serde_json::to_value(bundle)?;
        let payload_sha256 = canonical_sha256_value(&payload_json)?;
        let item = serde_json::json!({
            "entity_kind": DORAEMI_SUMI_WORKSPACE_ENTITY_KIND,
            "entity_key": "workspace:default",
            "as_of": Utc::now().format("%Y-%m-%d").to_string(),
            "payload_json": payload_json,
            "payload_sha256": payload_sha256,
        });
        self.push_items_raw(device_id, vec![item])
            .await
            .map_err(|(_, e)| e)
    }

    /// Pushes a `KT01GateVerdictV1` JSON document as `entity_kind = "sumi_kt01_verdict"`.
    pub async fn push_kt01_verdict(
        &self,
        device_id: &str,
        entity_key: &str,
        as_of: &str,
        verdict_json: &Value,
    ) -> DesktopResult<Value> {
        let payload_sha256 = canonical_sha256_value(verdict_json)?;
        let item = serde_json::json!({
            "entity_kind": DORAEMI_SUMI_KT01_VERDICT_ENTITY_KIND,
            "entity_key": entity_key,
            "as_of": as_of,
            "payload_json": verdict_json,
            "payload_sha256": payload_sha256,
        });
        self.push_items_raw(device_id, vec![item])
            .await
            .map_err(|(_, e)| e)
    }

    async fn pull_workspace_bundles_raw(
        &self,
        since_seq: i64,
    ) -> Result<Value, (Option<StatusCode>, DesktopError)> {
        self.pull_by_entity_kind_raw(since_seq, 20, DORAEMI_SUMI_WORKSPACE_ENTITY_KIND)
            .await
    }

    async fn pull_weekly_scenario_plans_raw(
        &self,
        since_seq: i64,
    ) -> Result<Value, (Option<StatusCode>, DesktopError)> {
        self.pull_by_entity_kind_raw(since_seq, 30, DORAEMI_WEEKLY_SCENARIO_PLAN_ENTITY_KIND)
            .await
    }

    async fn pull_by_entity_kind_raw(
        &self,
        since_seq: i64,
        limit: usize,
        entity_kind: &str,
    ) -> Result<Value, (Option<StatusCode>, DesktopError)> {
        let mut parsed = url::Url::parse(&format!("{}/sync/v1/pull", self.base_url))
            .map_err(|e| (None, DesktopError::Validation(e.to_string())))?;
        parsed
            .query_pairs_mut()
            .append_pair("since_seq", &since_seq.max(0).to_string())
            .append_pair("limit", &limit.max(1).to_string())
            .append_pair("entity_kind", entity_kind);
        let headers = self.auth_headers().map_err(|e| (None, e))?;
        let resp = self
            .http
            .get(parsed)
            .headers(headers)
            .send()
            .await
            .map_err(|e| {
                (
                    None,
                    DesktopError::Internal(format!("doraemi_sync_pull_error: {e}")),
                )
            })?;
        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| (Some(status), DesktopError::Internal(e.to_string())))?;
        if !status.is_success() {
            return Err((
                Some(status),
                DesktopError::Internal(format!(
                    "Doraemi /sync/v1/pull HTTP {}: {}",
                    status.as_u16(),
                    text.chars().take(240).collect::<String>()
                )),
            ));
        }
        serde_json::from_str(&text).map_err(|e| (Some(status), DesktopError::from(e)))
    }

    /// Pulls `entity_kind = "sumi_workspace_bundle"` items from Doraemi `/sync/v1/pull`.
    pub async fn pull_workspace_bundles(&self, since_seq: i64) -> DesktopResult<Value> {
        self.pull_workspace_bundles_raw(since_seq)
            .await
            .map_err(|(_, e)| e)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoraemiCloudPushResultDto {
    pub ok: bool,
    pub base_url: String,
    pub borrowed_from_yumeko: bool,
    pub head_revision_seq: i64,
    pub inserted: usize,
    pub updated: usize,
    pub skipped_identical: usize,
    pub verdicts_pushed: usize,
    pub pushed_sha256: String,
    pub synced_at_ms: i64,
    #[serde(default)]
    pub pulled_and_merged_before_push: bool,
    #[serde(default)]
    pub merge_report: Option<WorkspaceMergeReport>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoraemiCloudPullResultDto {
    pub ok: bool,
    pub base_url: String,
    pub borrowed_from_yumeko: bool,
    pub head_revision_seq: i64,
    pub pulled_items: usize,
    pub merged: bool,
    pub merge_report: Option<WorkspaceMergeReport>,
    pub synced_at_ms: i64,
}

fn collect_recent_kt01_verdict_sync_items(data_dir: &Path, limit: usize) -> Vec<Value> {
    let root = data_dir.join("kt01_verdicts");
    if !root.is_dir() {
        return Vec::new();
    }
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    if let Ok(days) = fs::read_dir(&root) {
        for day_ent in days.flatten() {
            let dp = day_ent.path();
            if !dp.is_dir() {
                continue;
            }
            let day_str = day_ent.file_name().to_string_lossy().to_string();
            if let Ok(ents) = fs::read_dir(&dp) {
                for fe in ents.flatten() {
                    let p = fe.path();
                    if p.extension().and_then(|e| e.to_str()) != Some("json") {
                        continue;
                    }
                    let Some(fname) = p.file_name().and_then(|n| n.to_str()) else {
                        continue;
                    };
                    if fname.eq_ignore_ascii_case("manifest.json")
                        || fname.starts_with('.')
                        || fname.contains(".tmp.")
                    {
                        continue;
                    }
                    files.push((day_str.clone(), p));
                }
            }
        }
    }
    files.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    let mut out = Vec::new();
    for (day, p) in files.into_iter().take(limit) {
        let Ok(raw) = fs::read_to_string(&p) else {
            continue;
        };
        let Ok(val) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        if !val.is_object() {
            continue;
        }
        let Some(sym) = val
            .get("symbol")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("UNKNOWN"))
            .map(str::to_ascii_uppercase)
        else {
            continue;
        };
        if val
            .get("verdict")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .is_none()
        {
            continue;
        }
        let as_of = val
            .get("as_of")
            .or_else(|| val.get("asOf"))
            .and_then(Value::as_str)
            .filter(|s| s.len() == 10)
            .unwrap_or(&day)
            .to_owned();
        if let Ok(sha) = canonical_sha256_value(&val) {
            out.push(serde_json::json!({
                "entity_kind": DORAEMI_SUMI_KT01_VERDICT_ENTITY_KIND,
                "entity_key": format!("{as_of}:{sym}"),
                "as_of": as_of,
                "payload_json": val,
                "payload_sha256": sha,
            }));
        }
    }
    out
}

fn extract_latest_verified_remote_bundle(
    pull_resp: &Value,
) -> DesktopResult<Option<SumiWorkspaceBundleV1>> {
    let items = pull_resp
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut latest_bundle: Option<SumiWorkspaceBundleV1> = None;
    let mut latest_seq = -1_i64;
    for item in &items {
        if item.get("entity_kind").and_then(Value::as_str)
            != Some(DORAEMI_SUMI_WORKSPACE_ENTITY_KIND)
        {
            continue;
        }
        let seq = item
            .get("revision_seq")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        if seq < latest_seq {
            continue;
        }
        let Some(payload_val) = item.get("payload_json") else {
            continue;
        };
        if let Some(expected_sha) = item.get("payload_sha256").and_then(Value::as_str) {
            let computed = canonical_sha256_value(payload_val)?;
            if computed != expected_sha.trim().to_ascii_lowercase() {
                return Err(DesktopError::Validation(format!(
                    "Lỗi toàn vẹn SHA-256 khi kéo gói Sumi từ Doraemi (expected {expected_sha}, computed {computed})"
                )));
            }
        }
        let parsed: SumiWorkspaceBundleV1 = serde_json::from_value(payload_val.clone())?;
        parsed.verify_integrity()?;
        latest_seq = seq;
        latest_bundle = Some(parsed);
    }
    Ok(latest_bundle)
}

/// Synchronizes (`Pull -> Verify SHA-256 -> Backup -> LWW + Tombstone Merge -> Export -> Push`)
/// `SumiWorkspaceBundleV1` (plus up to 5 latest local `KT01` verdicts) with `Doraemi /sync/v1`
/// so pushing from Machine B never overwrites unmerged edits pushed earlier by Machine A (`HIGH-01`).
pub async fn doraemi_cloud_push_workspace_and_verdicts(
    workspace: &WorkspaceStore,
    data_dir: &Path,
    config_dir: &Path,
    explicit_cred_paths: Option<(&Path, &Path)>,
) -> DesktopResult<DoraemiCloudPushResultDto> {
    let mut session = ensure_fresh_doraemi_session(explicit_cred_paths, false).await?;
    let mut transport = DoraemiSyncTransport::new(
        &session.creds.base_url,
        &session.creds.access_token,
        Duration::from_secs(20),
    )?;

    // 1. Pull & merge any existing remote `sumi_workspace_bundle` FIRST so peer edits are never overwritten!
    let pull_resp = match transport.pull_workspace_bundles_raw(0).await {
        Ok(v) => v,
        Err((Some(StatusCode::UNAUTHORIZED), _))
            if session.creds.refresh_token.is_some() && session.creds.client_id.is_some() =>
        {
            let failed_at = session.creds.access_token.clone();
            session = ensure_fresh_doraemi_session_with_failed_token(
                explicit_cred_paths,
                true,
                Some(&failed_at),
            )
            .await?;
            transport = DoraemiSyncTransport::new(
                &session.creds.base_url,
                &session.creds.access_token,
                Duration::from_secs(20),
            )?;
            transport
                .pull_workspace_bundles_raw(0)
                .await
                .map_err(|(_, e)| e)?
        }
        Err((_, e)) => return Err(e),
    };

    let mut pulled_and_merged_before_push = false;
    let mut merge_report = None;
    if let Some(remote_bundle) = extract_latest_verified_remote_bundle(&pull_resp)? {
        let pre_cfg = load_sync_config(config_dir);
        let pre_local = SumiWorkspaceBundleV1::build_from_store(workspace, &pre_cfg.device_id)?;
        if remote_bundle.payload_sha256 != pre_local.payload_sha256 {
            let rep = merge_bundle_into_store(workspace, &remote_bundle, data_dir)?;
            merge_report = Some(rep);
            pulled_and_merged_before_push = true;
        }
    }
    if let Ok(plan_resp) = transport.pull_weekly_scenario_plans_raw(0).await {
        let _ = cache_pulled_weekly_scenario_plans_to_disk(&plan_resp, data_dir);
    }

    // 2. Build merged canonical bundle & push atomically alongside recent KT01 verdicts
    let mut cfg = load_sync_config(config_dir);
    let bundle = SumiWorkspaceBundleV1::build_from_store(workspace, &cfg.device_id)?;
    bundle.verify_integrity()?;
    let payload_json = serde_json::to_value(&bundle)?;
    let bundle_envelope_sha = canonical_sha256_value(&payload_json)?;

    let mut items = vec![serde_json::json!({
        "entity_kind": DORAEMI_SUMI_WORKSPACE_ENTITY_KIND,
        "entity_key": "workspace:default",
        "as_of": Utc::now().format("%Y-%m-%d").to_string(),
        "payload_json": payload_json,
        "payload_sha256": bundle_envelope_sha,
    })];
    let verdict_items = collect_recent_kt01_verdict_sync_items(data_dir, 5);
    let verdicts_pushed = verdict_items.len();
    items.extend(verdict_items);

    let resp = match transport
        .push_items_raw(&cfg.device_id, items.clone())
        .await
    {
        Ok(v) => v,
        Err((Some(StatusCode::UNAUTHORIZED), _))
            if session.creds.refresh_token.is_some() && session.creds.client_id.is_some() =>
        {
            let failed_at = session.creds.access_token.clone();
            session = ensure_fresh_doraemi_session_with_failed_token(
                explicit_cred_paths,
                true,
                Some(&failed_at),
            )
            .await?;
            let retry_transport = DoraemiSyncTransport::new(
                &session.creds.base_url,
                &session.creds.access_token,
                Duration::from_secs(20),
            )?;
            retry_transport
                .push_items_raw(&cfg.device_id, items)
                .await
                .map_err(|(_, e)| e)?
        }
        Err((_, e)) => return Err(e),
    };

    let now_ms = Utc::now().timestamp_millis();
    cfg.last_synced_at_ms = Some(now_ms);
    cfg.last_synced_sha256 = Some(bundle.payload_sha256.clone());
    save_sync_config(config_dir, &cfg)?;

    Ok(DoraemiCloudPushResultDto {
        ok: resp.get("ok").and_then(Value::as_bool).unwrap_or(true),
        base_url: session.creds.base_url,
        borrowed_from_yumeko: session.borrowed_from_yumeko,
        head_revision_seq: resp
            .get("head_revision_seq")
            .and_then(Value::as_i64)
            .unwrap_or(0),
        inserted: resp.get("inserted").and_then(Value::as_u64).unwrap_or(0) as usize,
        updated: resp.get("updated").and_then(Value::as_u64).unwrap_or(0) as usize,
        skipped_identical: resp
            .get("skipped_identical")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize,
        verdicts_pushed,
        pushed_sha256: bundle.payload_sha256,
        synced_at_ms: now_ms,
        pulled_and_merged_before_push,
        merge_report,
    })
}

/// Pulls the latest `sumi_workspace_bundle` from `Doraemi /sync/v1/pull`, verifies canonical
/// SHA-256 + `SumiWorkspaceBundleV1::verify_integrity()`, creates a rotating `.pre_sync.bak`,
/// and performs LWW + Tombstone merge into `workspace`.
pub async fn doraemi_cloud_pull_workspace(
    workspace: &WorkspaceStore,
    data_dir: &Path,
    config_dir: &Path,
    explicit_cred_paths: Option<(&Path, &Path)>,
) -> DesktopResult<DoraemiCloudPullResultDto> {
    let mut session = ensure_fresh_doraemi_session(explicit_cred_paths, false).await?;
    let transport = DoraemiSyncTransport::new(
        &session.creds.base_url,
        &session.creds.access_token,
        Duration::from_secs(20),
    )?;

    let resp = match transport.pull_workspace_bundles_raw(0).await {
        Ok(v) => v,
        Err((Some(StatusCode::UNAUTHORIZED), _))
            if session.creds.refresh_token.is_some() && session.creds.client_id.is_some() =>
        {
            let failed_at = session.creds.access_token.clone();
            session = ensure_fresh_doraemi_session_with_failed_token(
                explicit_cred_paths,
                true,
                Some(&failed_at),
            )
            .await?;
            let retry_transport = DoraemiSyncTransport::new(
                &session.creds.base_url,
                &session.creds.access_token,
                Duration::from_secs(20),
            )?;
            retry_transport
                .pull_workspace_bundles_raw(0)
                .await
                .map_err(|(_, e)| e)?
        }
        Err((_, e)) => return Err(e),
    };

    let head_revision_seq = resp
        .get("head_revision_seq")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let items = resp
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let pulled_items = items.len();

    let mut latest_bundle: Option<SumiWorkspaceBundleV1> = None;
    let mut latest_seq = -1_i64;
    for item in &items {
        if item.get("entity_kind").and_then(Value::as_str)
            != Some(DORAEMI_SUMI_WORKSPACE_ENTITY_KIND)
        {
            continue;
        }
        let seq = item
            .get("revision_seq")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        if seq < latest_seq {
            continue;
        }
        let Some(payload_val) = item.get("payload_json") else {
            continue;
        };
        if let Some(expected_sha) = item.get("payload_sha256").and_then(Value::as_str) {
            let computed = canonical_sha256_value(payload_val)?;
            if computed != expected_sha.trim().to_ascii_lowercase() {
                return Err(DesktopError::Validation(format!(
                    "Lỗi toàn vẹn SHA-256 khi kéo gói Sumi từ Doraemi (expected {expected_sha}, computed {computed})"
                )));
            }
        }
        let parsed: SumiWorkspaceBundleV1 = serde_json::from_value(payload_val.clone())?;
        parsed.verify_integrity()?;
        latest_seq = seq;
        latest_bundle = Some(parsed);
    }

    let now_ms = Utc::now().timestamp_millis();
    let mut merge_report = None;
    let mut merged = false;
    if let Some(bundle) = latest_bundle {
        let rep = merge_bundle_into_store(workspace, &bundle, data_dir)?;
        let mut cfg = load_sync_config(config_dir);
        cfg.last_synced_at_ms = Some(now_ms);
        cfg.last_synced_sha256 = Some(bundle.payload_sha256);
        save_sync_config(config_dir, &cfg)?;
        merge_report = Some(rep);
        merged = true;
    }

    // Also pull & cache SHA-256-verified `weekly_scenario_plan` revisions into `<SUMI_DATA_DIR>/weekly_scenario_plans/`
    let active_transport = DoraemiSyncTransport::new(
        &session.creds.base_url,
        &session.creds.access_token,
        Duration::from_secs(15),
    );
    if let Ok(tp) = active_transport
        && let Ok(plan_resp) = tp.pull_weekly_scenario_plans_raw(0).await
    {
        let _ = cache_pulled_weekly_scenario_plans_to_disk(&plan_resp, data_dir);
    }

    Ok(DoraemiCloudPullResultDto {
        ok: true,
        base_url: session.creds.base_url,
        borrowed_from_yumeko: session.borrowed_from_yumeko,
        head_revision_seq,
        pulled_items,
        merged,
        merge_report,
        synced_at_ms: now_ms,
    })
}

pub(crate) fn cache_pulled_weekly_scenario_plans_to_disk(
    pull_resp: &Value,
    data_dir: &Path,
) -> DesktopResult<usize> {
    let Some(items) = pull_resp.get("items").and_then(Value::as_array) else {
        return Ok(0);
    };
    let plans_dir = data_dir.join("weekly_scenario_plans");
    let mut written = 0usize;
    for item in items {
        if item.get("entity_kind").and_then(Value::as_str)
            != Some(DORAEMI_WEEKLY_SCENARIO_PLAN_ENTITY_KIND)
        {
            continue;
        }
        let Some(payload_val) = item.get("payload_json") else {
            continue;
        };
        if let Some(expected_sha) = item.get("payload_sha256").and_then(Value::as_str) {
            let computed = canonical_sha256_value(payload_val)?;
            if computed != expected_sha.trim().to_ascii_lowercase() {
                continue;
            }
        }
        let Ok(remote_plan) =
            serde_json::from_value::<sumi_yumeko_bridge::WeeklyScenarioPlanV1>(payload_val.clone())
        else {
            continue;
        };
        if remote_plan.verify_sha256().is_err() {
            continue;
        }
        fs::create_dir_all(&plans_dir)?;
        let file_path = plans_dir.join(format!("{}.json", remote_plan.week_id));
        if file_path.is_file()
            && let Ok(local_raw) = fs::read_to_string(&file_path)
            && let Ok(local_plan) =
                serde_json::from_str::<sumi_yumeko_bridge::WeeklyScenarioPlanV1>(&local_raw)
            && local_plan.verify_sha256().is_ok()
        {
            if local_plan.status == "sealed" && remote_plan.status != "sealed" {
                continue;
            }
            if local_plan.status == remote_plan.status
                && local_plan.updated_at_utc > remote_plan.updated_at_utc
            {
                continue;
            }
        }
        let bytes = serde_json::to_vec_pretty(&remote_plan)?;
        write_private_file_0600(&file_path, &bytes)?;
        written += 1;
    }
    Ok(written)
}

async fn wait_for_oauth_loopback_callback(
    listener: tokio::net::TcpListener,
    expected_state: String,
    timeout: Duration,
) -> DesktopResult<String> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err(DesktopError::Internal(
                "Hết thời gian chờ xác thực Google SSO trên trình duyệt (180s).".to_owned(),
            ));
        }
        let Ok(accepted) = tokio::time::timeout(remaining, listener.accept()).await else {
            return Err(DesktopError::Internal(
                "Hết thời gian chờ xác thực Google SSO trên trình duyệt (180s).".to_owned(),
            ));
        };
        let (mut stream, _) = accepted.map_err(|e| DesktopError::Internal(e.to_string()))?;
        let mut buf = vec![0u8; 8_192];
        let n = stream.read(&mut buf).await.unwrap_or(0);
        if n == 0 {
            continue;
        }
        let req_text = String::from_utf8_lossy(&buf[..n]);
        let first_line = req_text.lines().next().unwrap_or("");
        let target = first_line.split_whitespace().nth(1).unwrap_or("/");
        if target.starts_with("/favicon") {
            let _ = stream
                .write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await;
            continue;
        }
        let parsed = url::Url::parse(&format!("http://127.0.0.1{target}")).ok();
        let mut code: Option<String> = None;
        let mut state: Option<String> = None;
        let mut err_msg: Option<String> = None;
        if let Some(u) = parsed {
            for (k, v) in u.query_pairs() {
                match k.as_ref() {
                    "code" => code = Some(v.into_owned()),
                    "state" => state = Some(v.into_owned()),
                    "error" => err_msg = Some(v.into_owned()),
                    _ => {}
                }
            }
        }
        if let Some(err) = err_msg {
            let html = "<!doctype html><html><body style='font-family:system-ui;padding:32px'><h2>Đăng nhập bị từ chối</h2><p>Bạn có thể đóng tab này và quay lại Sumi.</p></body></html>";
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                html.len(),
                html
            );
            let _ = stream.write_all(resp.as_bytes()).await;
            return Err(DesktopError::Validation(format!("OAuth bị từ chối: {err}")));
        }
        if state.as_deref() == Some(expected_state.as_str())
            && let Some(auth_code) = code.filter(|c| !c.trim().is_empty())
        {
            let html = "<!doctype html><html><body style='font-family:system-ui;padding:32px'><h2>Đăng nhập Sumi thành công!</h2><p>Bạn có thể đóng tab này và quay lại cửa sổ Sumi Supercharts.</p></body></html>";
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                html.len(),
                html
            );
            let _ = stream.write_all(resp.as_bytes()).await;
            return Ok(auth_code);
        }
    }
}

/// Fallback Google SSO OAuth 2.1 + PKCE (`S256`) login (`software_id = "vn.qmv.sumi.desktop"`)
/// for standalone machines where Yumeko.app is not installed.
pub async fn login_doraemi_oauth_standalone_with_opener<F>(
    raw_base_url: Option<&str>,
    device_id: Option<&str>,
    explicit_sumi_cred_path: Option<&Path>,
    callback_timeout: Duration,
    opener: F,
) -> DesktopResult<DoraemiTransportStatusDto>
where
    F: FnOnce(&str) -> DesktopResult<()>,
{
    let base_url = normalize_doraemi_base_url(
        raw_base_url
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DORAEMI_DEFAULT_BASE_URL),
    )?;
    let eff_device = device_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(default_device_id);
    let cred_path = explicit_sumi_cred_path
        .map(Path::to_path_buf)
        .unwrap_or_else(|| sumi_config_dir().join("doraemi_sync.json"));

    sumi_data::ensure_rustls_crypto_provider();
    let mut http_builder = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none());
    if base_url.starts_with("http://127.0.0.1")
        || base_url.starts_with("http://localhost")
        || base_url.starts_with("http://[::1]")
    {
        http_builder = http_builder.no_proxy();
    }
    let http = http_builder
        .build()
        .map_err(|e| DesktopError::Internal(e.to_string()))?;

    let meta_url = format!("{base_url}/.well-known/oauth-authorization-server");
    let meta: Value = http
        .get(&meta_url)
        .header(ACCEPT, HeaderValue::from_static("application/json"))
        .send()
        .await
        .map_err(|e| DesktopError::Internal(format!("doraemi_oauth_discovery_error: {e}")))?
        .json()
        .await
        .map_err(|e| DesktopError::Internal(format!("doraemi_oauth_discovery_json: {e}")))?;

    let reg_endpoint = meta
        .get("registration_endpoint")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| {
            DesktopError::Internal(
                "Máy chủ Doraemi không công bố registration_endpoint.".to_owned(),
            )
        })?;
    let auth_endpoint = meta
        .get("authorization_endpoint")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| DesktopError::Internal("Thiếu authorization_endpoint.".to_owned()))?;
    let token_endpoint = meta
        .get("token_endpoint")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| DesktopError::Internal("Thiếu token_endpoint.".to_owned()))?;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| DesktopError::Internal(format!("bind_oauth_loopback_failed: {e}")))?;
    let port = listener
        .local_addr()
        .map_err(|e| DesktopError::Internal(e.to_string()))?
        .port();
    let redirect_uri = format!("http://127.0.0.1:{port}/oauth/callback");
    let scope_str = DORAEMI_SUMI_OAUTH_SCOPES.join(" ");

    let dcr_payload = serde_json::json!({
        "client_name": format!("Sumi Supercharts ({eff_device})"),
        "redirect_uris": [&redirect_uri],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none",
        "scope": &scope_str,
        "software_id": "vn.qmv.sumi.desktop",
        "software_version": env!("CARGO_PKG_VERSION"),
    });
    let dcr_resp = http
        .post(reg_endpoint)
        .header(ACCEPT, HeaderValue::from_static("application/json"))
        .json(&dcr_payload)
        .send()
        .await
        .map_err(|e| DesktopError::Internal(format!("doraemi_dcr_error: {e}")))?;
    if !dcr_resp.status().is_success() {
        return Err(DesktopError::Internal(format!(
            "Đăng ký OAuth client Sumi thất bại (HTTP {})",
            dcr_resp.status().as_u16()
        )));
    }
    let dcr_json: Value = dcr_resp
        .json()
        .await
        .map_err(|e| DesktopError::Internal(e.to_string()))?;
    let client_id = dcr_json
        .get("client_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .ok_or_else(|| DesktopError::Internal("dcr_missing_client_id".to_owned()))?;

    let pkce = generate_doraemi_pkce_pair();
    let mut auth_url =
        url::Url::parse(auth_endpoint).map_err(|e| DesktopError::Validation(e.to_string()))?;
    {
        let mut qp = auth_url.query_pairs_mut();
        qp.append_pair("response_type", "code");
        qp.append_pair("client_id", &client_id);
        qp.append_pair("redirect_uri", &redirect_uri);
        qp.append_pair("code_challenge", &pkce.code_challenge);
        qp.append_pair("code_challenge_method", "S256");
        qp.append_pair("state", &pkce.state);
        qp.append_pair("scope", &scope_str);
    }

    let cb_handle = tokio::spawn(wait_for_oauth_loopback_callback(
        listener,
        pkce.state.clone(),
        callback_timeout,
    ));
    if let Err(err) = opener(auth_url.as_str()) {
        cb_handle.abort();
        return Err(err);
    }
    let auth_code = cb_handle
        .await
        .map_err(|e| DesktopError::Internal(e.to_string()))??;

    let form_body = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("grant_type", "authorization_code")
        .append_pair("client_id", &client_id)
        .append_pair("code", &auth_code)
        .append_pair("redirect_uri", &redirect_uri)
        .append_pair("code_verifier", &pkce.code_verifier)
        .finish();
    let tok_resp = http
        .post(token_endpoint)
        .header(
            CONTENT_TYPE,
            HeaderValue::from_static("application/x-www-form-urlencoded"),
        )
        .header(ACCEPT, HeaderValue::from_static("application/json"))
        .body(form_body)
        .send()
        .await
        .map_err(|e| DesktopError::Internal(format!("doraemi_token_exchange_error: {e}")))?;
    if !tok_resp.status().is_success() {
        return Err(DesktopError::Internal(format!(
            "Đổi mã OAuth thất bại (HTTP {})",
            tok_resp.status().as_u16()
        )));
    }
    let tok_json: Value = tok_resp
        .json()
        .await
        .map_err(|e| DesktopError::Internal(e.to_string()))?;
    let access_token = tok_json
        .get("access_token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .ok_or_else(|| DesktopError::Internal("missing_access_token".to_owned()))?;
    let refresh_token = tok_json
        .get("refresh_token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let expires_in = tok_json
        .get("expires_in")
        .and_then(Value::as_i64)
        .unwrap_or(900)
        .max(30);
    let expires_at = Some((Utc::now() + TimeDelta::seconds(expires_in)).to_rfc3339());
    let granted_scope = tok_json
        .get("scope")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or(Some(scope_str));

    let granted_scopes_vec: Vec<String> = granted_scope
        .as_deref()
        .unwrap_or("")
        .split_whitespace()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let saved = DoraemiSyncCredentials {
        base_url,
        access_token,
        refresh_token,
        client_id: Some(client_id),
        expires_at,
        scope: granted_scope,
        auth_mode: "oauth_pkce".to_owned(),
        device_id: eff_device,
        updated_at: Some(Utc::now().to_rfc3339()),
        granted_scopes: granted_scopes_vec,
    };
    write_vault_json(&cred_path, DORAEMI_VAULT_AAD, &saved)?;
    let (_, yumeko_path) = default_credential_paths();
    Ok(inspect_doraemi_transport_status_with_paths(
        &cred_path,
        &yumeko_path,
    ))
}

pub async fn login_doraemi_oauth_standalone(
    raw_base_url: Option<&str>,
    device_id: Option<&str>,
) -> DesktopResult<DoraemiTransportStatusDto> {
    login_doraemi_oauth_standalone_with_opener(
        raw_base_url,
        device_id,
        None,
        Duration::from_secs(180),
        |url| open_url_in_system_browser(url).map_err(|e| DesktopError::Internal(e.to_string())),
    )
    .await
}

/// Clears only Sumi's standalone Doraemi credential file (never touches Yumeko's shared vault).
pub fn logout_sumi_standalone_doraemi(
    explicit_sumi_cred_path: Option<&Path>,
) -> DesktopResult<DoraemiTransportStatusDto> {
    let sumi_path = explicit_sumi_cred_path
        .map(Path::to_path_buf)
        .unwrap_or_else(|| sumi_config_dir().join("doraemi_sync.json"));
    if sumi_path.is_file() {
        let _ = fs::remove_file(&sumi_path);
    }
    let (_, yumeko_path) = default_credential_paths();
    Ok(inspect_doraemi_transport_status_with_paths(
        &sumi_path,
        &yumeko_path,
    ))
}

/// Returns current status summary for the UI Sync & Data modal.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatusDto {
    pub device_id: String,
    pub sync_folder: Option<String>,
    pub sync_bundle_exists: bool,
    pub auto_sync_on_launch: bool,
    pub last_synced_at_ms: Option<i64>,
    pub last_synced_sha256: Option<String>,
    pub data_dir: String,
    pub config_dir: String,
    pub pre_sync_backup_count: usize,
    pub doraemi_transport: DoraemiTransportStatusDto,
}

pub fn get_sync_status(data_dir: &Path, config_dir: &Path) -> SyncStatusDto {
    let cfg = load_sync_config(config_dir);
    let sync_bundle_exists = cfg
        .sync_folder
        .as_deref()
        .map(|f| Path::new(f).join(DEFAULT_SYNC_FILENAME).is_file())
        .unwrap_or(false);
    let backup_dir = data_dir.join("backups");
    let pre_sync_backup_count = fs::read_dir(&backup_dir)
        .ok()
        .map(|rd| {
            rd.flatten()
                .filter(|e| {
                    e.file_name()
                        .to_str()
                        .is_some_and(|n| n.ends_with(".pre_sync.bak"))
                })
                .count()
        })
        .unwrap_or(0);
    SyncStatusDto {
        device_id: cfg.device_id,
        sync_folder: cfg.sync_folder,
        sync_bundle_exists,
        auto_sync_on_launch: cfg.auto_sync_on_launch,
        last_synced_at_ms: cfg.last_synced_at_ms,
        last_synced_sha256: cfg.last_synced_sha256,
        data_dir: data_dir.display().to_string(),
        config_dir: config_dir.display().to_string(),
        pre_sync_backup_count,
        doraemi_transport: inspect_doraemi_transport_status(),
    }
}

/// Default path for 1-click bundle export (`<SUMI_DATA_DIR>/exports/sumi_workspace_<date>.sumi.json`).
#[must_use]
pub fn default_export_bundle_path() -> PathBuf {
    let ts = Utc::now().format("%Y%m%d_%H%M%S");
    sumi_data_dir()
        .join("exports")
        .join(format!("sumi_workspace_{ts}.sumi.json"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn mac_to_clean_slate_windows_sync_preserves_all_entities_and_propagates_tombstones() {
        let tmp = tempfile::tempdir().unwrap();
        let mac_data = tmp.path().join("mac_data");
        let mac_cfg = tmp.path().join("mac_cfg");
        let win_data = tmp.path().join("win_data");
        let win_cfg = tmp.path().join("win_cfg");
        let cloud_folder = tmp.path().join("icloud_sync");

        let mac_ws = WorkspaceStore::open(mac_data.join("sumi_workspace.db")).unwrap();
        let win_ws = WorkspaceStore::open(win_data.join("sumi_workspace.db")).unwrap();

        // Mac creates custom watchlist, drawing, layout, alert, journal note, and replay session
        mac_ws
            .create_watchlist("wl_custom", "Săn Cổ Phiếu QMV")
            .unwrap();
        mac_ws
            .add_watchlist_symbol("wl_custom", "HOSE:FPT")
            .unwrap();
        mac_ws
            .upsert_drawing(SavedDrawingRecord {
                id: "draw_avwap_1".to_owned(),
                ticker: "HOSE:FPT".to_owned(),
                name: "segment".to_owned(),
                pane_id: "candle_pane".to_owned(),
                group_id: "user_drawings".to_owned(),
                points: json!([{"timestamp": 1_700_000_000_000_i64, "value": 125_000.0}]),
                styles: None,
                extend_data: None,
                lock: false,
                visible: true,
                mode: "weak_magnet".to_owned(),
                updated_at_ms: Utc::now().timestamp_millis() - 5_000,
            })
            .unwrap();
        mac_ws
            .save_layout("ly_mtf", "Quad MTF", &json!({"gridLayout": "4"}))
            .unwrap();
        mac_ws
            .upsert_journal_annotation("HOSE:FPT", 7, "Pullback", "", "Tuân thủ SL chuẩn")
            .unwrap();

        // Mac pushes to Cloud Sync Folder
        let mac_sync =
            sync_bidirectional_folder(&mac_ws, &mac_data, &mac_cfg, &cloud_folder).unwrap();
        assert!(!mac_sync.pulled_and_merged);
        assert_eq!(mac_sync.pushed_sha256.len(), 64);

        // Clean-Slate Windows PC pulls & merges from Cloud Sync Folder
        let win_sync =
            sync_bidirectional_folder(&win_ws, &win_data, &win_cfg, &cloud_folder).unwrap();
        assert!(win_sync.pulled_and_merged);
        assert!(
            win_ws
                .list_watchlists()
                .unwrap()
                .iter()
                .any(|w| w.id == "wl_custom")
        );
        assert_eq!(win_ws.list_drawings("HOSE:FPT").unwrap().len(), 1);
        assert_eq!(win_ws.list_layouts().unwrap().len(), 1);
        assert_eq!(
            win_ws.list_journal_annotations("HOSE:FPT").unwrap().len(),
            1
        );

        // Windows deletes `draw_avwap_1` -> tombstone propagates back to Mac without resurrection!
        win_ws.delete_drawing("HOSE:FPT", "draw_avwap_1").unwrap();
        sync_bidirectional_folder(&win_ws, &win_data, &win_cfg, &cloud_folder).unwrap();

        let mac_sync_2 =
            sync_bidirectional_folder(&mac_ws, &mac_data, &mac_cfg, &cloud_folder).unwrap();
        assert!(mac_sync_2.pulled_and_merged);
        assert!(
            mac_ws.list_drawings("HOSE:FPT").unwrap().is_empty(),
            "Deleted drawing on Windows must NOT resurrect on Mac!"
        );
    }

    #[test]
    fn tampered_bundle_fails_closed_on_sha256_mismatch_and_rotates_5_backups() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let ws = WorkspaceStore::open(data_dir.join("sumi_workspace.db")).unwrap();

        let mut bundle = SumiWorkspaceBundleV1::build_from_store(&ws, "mac-test").unwrap();
        assert!(bundle.verify_integrity().is_ok());

        // Tamper with payload without updating SHA-256 -> must fail closed!
        bundle.payload.layouts.push(SavedLayoutRecord {
            id: "evil".to_owned(),
            name: "Tampered".to_owned(),
            layout_json: json!({}),
            updated_at_ms: 999,
        });
        assert!(bundle.verify_integrity().is_err());

        // Verify backup rotation keeps at most 5 `.pre_sync.bak` files
        for _ in 0..7 {
            std::thread::sleep(std::time::Duration::from_millis(5));
            let _ = create_rotating_pre_sync_backup(&ws, &data_dir).unwrap();
        }
        let status = get_sync_status(&data_dir, tmp.path());
        assert_eq!(status.pre_sync_backup_count, MAX_PRE_SYNC_BACKUPS);

        // PKCE S256 pair sanity
        let pkce = generate_doraemi_pkce_pair();
        assert!(pkce.code_verifier.len() >= 43);
        assert!(!pkce.code_challenge.is_empty());
        assert!(!pkce.state.is_empty());
    }

    #[test]
    fn wave6_watchlist_lww_preserves_machine_a_edits_and_unicode_section_headers() {
        let tmp = tempfile::tempdir().unwrap();
        let mac_data = tmp.path().join("mac_data");
        let mac_cfg = tmp.path().join("mac_cfg");
        let win_data = tmp.path().join("win_data");
        let win_cfg = tmp.path().join("win_cfg");
        let cloud_folder = tmp.path().join("cloud_sync");

        let mac_ws = WorkspaceStore::open(mac_data.join("sumi_workspace.db")).unwrap();
        let win_ws = WorkspaceStore::open(win_data.join("sumi_workspace.db")).unwrap();

        // T1: Initial shared watchlist synced to both Machine A (Mac) and Machine B (Windows)
        mac_ws
            .create_watchlist("wl_focus", "Rổ Trọng Điểm")
            .unwrap();
        mac_ws
            .add_watchlist_symbol("wl_focus", "###SECTION:Ngân Hàng")
            .unwrap();
        mac_ws.add_watchlist_symbol("wl_focus", "HOSE:VCB").unwrap();
        sync_bidirectional_folder(&mac_ws, &mac_data, &mac_cfg, &cloud_folder).unwrap();
        sync_bidirectional_folder(&win_ws, &win_data, &win_cfg, &cloud_folder).unwrap();

        // Verify Unicode section header casing survived sync intact on Machine B
        let win_wl_t1 = win_ws
            .list_watchlists()
            .unwrap()
            .into_iter()
            .find(|w| w.id == "wl_focus")
            .unwrap();
        assert_eq!(
            win_wl_t1.tickers,
            vec!["###SECTION:Ngân Hàng".to_owned(), "HOSE:VCB".to_owned()]
        );

        // T2: Machine A adds HOSE:MBB to watchlist (newer watchlist updated_at_ms)
        std::thread::sleep(std::time::Duration::from_millis(12));
        mac_ws.add_watchlist_symbol("wl_focus", "HOSE:MBB").unwrap();

        // T3 > T2: Machine B ONLY draws a trendline (does NOT touch watchlist), then exports/pushes!
        std::thread::sleep(std::time::Duration::from_millis(12));
        win_ws
            .upsert_drawing(SavedDrawingRecord {
                id: "draw_win_only".to_owned(),
                ticker: "HOSE:VCB".to_owned(),
                name: "segment".to_owned(),
                pane_id: "candle_pane".to_owned(),
                group_id: "user_drawings".to_owned(),
                points: json!([{"timestamp": 1_700_000_000_000_i64, "value": 92_000.0}]),
                styles: None,
                extend_data: None,
                lock: false,
                visible: true,
                mode: "normal".to_owned(),
                updated_at_ms: Utc::now().timestamp_millis(),
            })
            .unwrap();
        // Machine B pushes at T3 with stale watchlist updated_at_ms == T1 < T2
        sync_bidirectional_folder(&win_ws, &win_data, &win_cfg, &cloud_folder).unwrap();

        // Machine A pulls Machine B's bundle (exported_at_ms == T3) -> MUST NOT clobber HOSE:MBB!
        sync_bidirectional_folder(&mac_ws, &mac_data, &mac_cfg, &cloud_folder).unwrap();
        let mac_wl_after = mac_ws
            .list_watchlists()
            .unwrap()
            .into_iter()
            .find(|w| w.id == "wl_focus")
            .unwrap();
        assert_eq!(
            mac_wl_after.tickers,
            vec![
                "###SECTION:Ngân Hàng".to_owned(),
                "HOSE:VCB".to_owned(),
                "HOSE:MBB".to_owned()
            ],
            "Machine B's older watchlist must NOT overwrite Machine A's newer watchlist edit!"
        );
        assert_eq!(
            mac_ws.list_drawings("HOSE:VCB").unwrap().len(),
            1,
            "Machine A still receives Machine B's newer drawing!"
        );

        // Verify `auto_sync_on_launch` executes on Machine B and pulls HOSE:MBB automatically
        let mut win_sync_cfg = load_sync_config(&win_cfg);
        win_sync_cfg.auto_sync_on_launch = true;
        win_sync_cfg.sync_folder = Some(cloud_folder.display().to_string());
        save_sync_config(&win_cfg, &win_sync_cfg).unwrap();

        let auto_res = maybe_run_auto_sync_on_launch(&win_ws, &win_data, &win_cfg);
        assert!(auto_res.is_some());
        let win_wl_after = win_ws
            .list_watchlists()
            .unwrap()
            .into_iter()
            .find(|w| w.id == "wl_focus")
            .unwrap();
        assert!(win_wl_after.tickers.contains(&"HOSE:MBB".to_owned()));

        // Verify removing a Unicode section header works cleanly
        mac_ws
            .remove_watchlist_symbol("wl_focus", "###SECTION:Ngân Hàng")
            .unwrap();
        let after_rm = mac_ws
            .list_watchlists()
            .unwrap()
            .into_iter()
            .find(|w| w.id == "wl_focus")
            .unwrap();
        assert!(
            !after_rm
                .tickers
                .iter()
                .any(|t| t.starts_with("###SECTION:"))
        );

        // Verify sensitive KV keys are stripped from sync bundles
        mac_ws
            .set_kv("oauth_session_cookie", &json!({"api_key": "secret"}))
            .unwrap();
        let bundle = SumiWorkspaceBundleV1::build_from_store(&mac_ws, "mac-test").unwrap();
        assert!(
            !bundle
                .payload
                .kv_entries
                .iter()
                .any(|kv| kv.key == "oauth_session_cookie")
        );
    }

    #[test]
    fn wave6_1_delete_then_recreate_same_key_never_restamps_tombstone_on_peer_sync() {
        let tmp = tempfile::tempdir().unwrap();
        let sync_dir = tmp.path().join("cloud_sync");
        let mac_dir = tmp.path().join("mac_data");
        let mac_cfg = tmp.path().join("mac_cfg");
        let win_dir = tmp.path().join("win_data");
        let win_cfg = tmp.path().join("win_cfg");
        fs::create_dir_all(&mac_dir).unwrap();
        fs::create_dir_all(&mac_cfg).unwrap();
        fs::create_dir_all(&win_dir).unwrap();
        fs::create_dir_all(&win_cfg).unwrap();

        let mac_ws = WorkspaceStore::open(mac_dir.join("sumi_workspace.db")).unwrap();
        let win_ws = WorkspaceStore::open(win_dir.join("sumi_workspace.db")).unwrap();

        // T1: Machine A creates a symbol flag + drawing on HOSE:FPT and syncs with Machine B
        mac_ws.set_symbol_flag("HOSE:FPT", "red").unwrap();
        mac_ws
            .upsert_drawing(SavedDrawingRecord {
                id: "drw_recreate".to_owned(),
                ticker: "HOSE:FPT".to_owned(),
                name: "horizontalRayLine".to_owned(),
                pane_id: "candle_pane".to_owned(),
                group_id: "user_drawings".to_owned(),
                points: json!([{"timestamp": 1700000000000_i64, "value": 120.0}]),
                styles: None,
                extend_data: None,
                lock: false,
                visible: true,
                mode: "normal".to_owned(),
                updated_at_ms: 0,
            })
            .unwrap();

        sync_bidirectional_folder(&mac_ws, &mac_dir, &mac_cfg, &sync_dir).unwrap();
        sync_bidirectional_folder(&win_ws, &win_dir, &win_cfg, &sync_dir).unwrap();

        assert_eq!(
            win_ws
                .list_symbol_flags()
                .unwrap()
                .iter()
                .find(|f| f.ticker == "HOSE:FPT")
                .map(|f| f.color.as_str()),
            Some("red")
        );
        assert_eq!(win_ws.list_drawings("HOSE:FPT").unwrap().len(), 1);

        // T2 -> T3: Machine A deletes BOTH keys and immediately recreates the exact same keys
        std::thread::sleep(std::time::Duration::from_millis(5));
        mac_ws.clear_symbol_flag("HOSE:FPT").unwrap();
        mac_ws.delete_drawing("HOSE:FPT", "drw_recreate").unwrap();

        // Recreate immediately (even within the same millisecond!)
        mac_ws.set_symbol_flag("HOSE:FPT", "emerald").unwrap();
        mac_ws
            .upsert_drawing(SavedDrawingRecord {
                id: "drw_recreate".to_owned(),
                ticker: "HOSE:FPT".to_owned(),
                name: "horizontalRayLine".to_owned(),
                pane_id: "candle_pane".to_owned(),
                group_id: "user_drawings".to_owned(),
                points: json!([{"timestamp": 1700000000000_i64, "value": 135.5}]),
                styles: None,
                extend_data: None,
                lock: false,
                visible: true,
                mode: "normal".to_owned(),
                updated_at_ms: 0,
            })
            .unwrap();

        sync_bidirectional_folder(&mac_ws, &mac_dir, &mac_cfg, &sync_dir).unwrap();

        // T4 > T3: Machine B syncs later — must NOT bump tombstone to T4 and clobber T3!
        std::thread::sleep(std::time::Duration::from_millis(10));
        sync_bidirectional_folder(&win_ws, &win_dir, &win_cfg, &sync_dir).unwrap();

        assert_eq!(
            win_ws
                .list_symbol_flags()
                .unwrap()
                .iter()
                .find(|f| f.ticker == "HOSE:FPT")
                .map(|f| f.color.as_str()),
            Some("emerald"),
            "Machine B must adopt recreated emerald flag instead of self-tombstoning it"
        );
        let win_drws = win_ws.list_drawings("HOSE:FPT").unwrap();
        assert_eq!(win_drws.len(), 1);
        assert_eq!(win_drws[0].points[0]["value"], json!(135.5));

        // T5 > T4: Machine A syncs back with Machine B's re-exported bundle — recreated items MUST survive!
        std::thread::sleep(std::time::Duration::from_millis(10));
        sync_bidirectional_folder(&mac_ws, &mac_dir, &mac_cfg, &sync_dir).unwrap();

        assert_eq!(
            mac_ws
                .list_symbol_flags()
                .unwrap()
                .iter()
                .find(|f| f.ticker == "HOSE:FPT")
                .map(|f| f.color.as_str()),
            Some("emerald"),
            "Machine A recreated flag must NOT be wiped out by re-stamped peer tombstone"
        );
        let mac_drws = mac_ws.list_drawings("HOSE:FPT").unwrap();
        assert_eq!(mac_drws.len(), 1);
        assert_eq!(mac_drws[0].points[0]["value"], json!(135.5));
    }

    #[tokio::test]
    async fn v31_shared_yumeko_vault_zero_login_auto_refresh_and_cloud_push_pull_roundtrip() {
        use std::sync::{Arc, Mutex};

        let tmp = tempfile::tempdir().unwrap();
        let sumi_cred = tmp.path().join("sumi_cfg/doraemi_sync.json");
        let yumeko_cred = tmp.path().join("yumeko_cfg/doraemi_sync.json");
        let mac_data = tmp.path().join("mac_data");
        let mac_cfg = tmp.path().join("mac_cfg");
        let win_data = tmp.path().join("win_data");
        let win_cfg = tmp.path().join("win_cfg");
        fs::create_dir_all(&mac_data).unwrap();
        fs::create_dir_all(&mac_cfg).unwrap();
        fs::create_dir_all(&win_data).unwrap();
        fs::create_dir_all(&win_cfg).unwrap();

        // Spawn local mock Doraemi server supporting POST /oauth/token, POST /sync/v1/push, GET /sync/v1/pull
        let stored_items: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
        let stored_clone = Arc::clone(&stored_items);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let base_url = format!("http://127.0.0.1:{port}");

        let srv = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let store = Arc::clone(&stored_clone);
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    let mut header_end = None;
                    let mut content_len = 0usize;
                    loop {
                        let Ok(n) = stream.read(&mut chunk).await else {
                            return;
                        };
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        if header_end.is_none()
                            && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                        {
                            header_end = Some(pos + 4);
                            let hdr = String::from_utf8_lossy(&buf[..pos]);
                            for line in hdr.lines() {
                                if let Some((k, v)) = line.split_once(':')
                                    && k.eq_ignore_ascii_case("content-length")
                                {
                                    content_len = v.trim().parse().unwrap_or(0);
                                }
                            }
                        }
                        if let Some(he) = header_end
                            && buf.len() >= he + content_len
                        {
                            break;
                        }
                    }
                    let Some(he) = header_end else {
                        return;
                    };
                    let hdr = String::from_utf8_lossy(&buf[..he]);
                    let first = hdr.lines().next().unwrap_or("");
                    let body_bytes = &buf[he..buf.len().min(he + content_len)];
                    let auth_ok = hdr.lines().any(|l| {
                        l.to_ascii_lowercase()
                            .contains("bearer drm_at_fresh_rotated")
                    });

                    let (status_line, resp_body) = if first.starts_with("POST /oauth/token") {
                        (
                            "HTTP/1.1 200 OK",
                            json!({
                                "access_token": "drm_at_fresh_rotated",
                                "refresh_token": "drm_rt_rotated_v2",
                                "expires_in": 3600,
                                "scope": "reports:read reports:write sync:rw"
                            })
                            .to_string(),
                        )
                    } else if !auth_ok {
                        (
                            "HTTP/1.1 401 Unauthorized",
                            json!({"ok": false, "error_code": "UNAUTHORIZED"}).to_string(),
                        )
                    } else if first.starts_with("POST /sync/v1/push") {
                        let req: Value = serde_json::from_slice(body_bytes).unwrap();
                        let items = req["items"].as_array().cloned().unwrap_or_default();
                        let mut guard = store.lock().unwrap();
                        let count = items.len();
                        for mut it in items {
                            let next_seq = (guard.len() as i64) + 1;
                            it["revision_seq"] = json!(next_seq);
                            guard.push(it);
                        }
                        (
                            "HTTP/1.1 200 OK",
                            json!({
                                "ok": true,
                                "inserted": count,
                                "updated": 0,
                                "skipped_identical": 0,
                                "head_revision_seq": guard.len() as i64
                            })
                            .to_string(),
                        )
                    } else if first.starts_with("GET /sync/v1/pull") {
                        let guard = store.lock().unwrap();
                        let bundles: Vec<Value> = guard
                            .iter()
                            .filter(|it| it["entity_kind"] == DORAEMI_SUMI_WORKSPACE_ENTITY_KIND)
                            .cloned()
                            .collect();
                        (
                            "HTTP/1.1 200 OK",
                            json!({
                                "ok": true,
                                "items": bundles,
                                "head_revision_seq": guard.len() as i64
                            })
                            .to_string(),
                        )
                    } else {
                        ("HTTP/1.1 404 Not Found", "{}".to_owned())
                    };
                    let resp = format!(
                        "{status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp_body.len(),
                        resp_body
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                });
            }
        });

        // 1. Yumeko writes an encrypted VaultEnvelopeV1 with an EXPIRED access_token + valid refresh_token
        let expired_creds = DoraemiSyncCredentials {
            base_url: base_url.clone(),
            access_token: "drm_at_expired_old".to_owned(),
            refresh_token: Some("drm_rt_initial".to_owned()),
            client_id: Some("cli_yumeko_shared".to_owned()),
            expires_at: Some((Utc::now() - TimeDelta::minutes(5)).to_rfc3339()),
            scope: Some("reports:read reports:write sync:rw".to_owned()),
            auth_mode: "oauth_pkce".to_owned(),
            device_id: "yumeko-mac".to_owned(),
            updated_at: None,
            granted_scopes: Vec::new(),
        };
        write_vault_json(&yumeko_cred, DORAEMI_VAULT_AAD, &expired_creds).unwrap();

        // 2. Sumi inspects shared vault (0-Login!) -> immediately configured & ready_for_cloud_push
        let status = inspect_doraemi_transport_status_with_paths(&sumi_cred, &yumeko_cred);
        assert!(status.configured);
        assert!(status.ready_for_cloud_push);
        assert!(status.borrowed_from_yumeko);
        assert!(status.vault_encrypted);
        assert!(status.has_refresh_token);
        assert_eq!(status.base_url.as_deref(), Some(base_url.as_str()));

        // 3. Machine A (Mac Sumi) creates watchlist + local KT01 verdict and pushes via Doraemi cloud sync
        let mac_ws = WorkspaceStore::open(mac_data.join("sumi_workspace.db")).unwrap();
        mac_ws
            .create_watchlist("wl_cloud", "Doraemi Cloud WL")
            .unwrap();
        mac_ws.add_watchlist_symbol("wl_cloud", "HOSE:FPT").unwrap();
        let verdict_dir = mac_data.join("kt01_verdicts/2026-11-28");
        fs::create_dir_all(&verdict_dir).unwrap();
        fs::write(
            verdict_dir.join("FPT_deadbeef.json"),
            serde_json::to_vec_pretty(&json!({
                "schema_version": "kt01_gate_verdict_v1",
                "symbol": "FPT",
                "as_of": "2026-11-28",
                "verdict": "PASS"
            }))
            .unwrap(),
        )
        .unwrap();

        let push_res = doraemi_cloud_push_workspace_and_verdicts(
            &mac_ws,
            &mac_data,
            &mac_cfg,
            Some((&sumi_cred, &yumeko_cred)),
        )
        .await
        .unwrap();
        assert!(push_res.ok);
        assert!(push_res.borrowed_from_yumeko);
        assert_eq!(push_res.verdicts_pushed, 1);
        assert_eq!(push_res.inserted, 2);

        // Verify shared vault was atomically re-sealed with the rotated refresh_token
        let (reloaded, still_enc): (DoraemiSyncCredentials, bool) =
            read_vault_json_readonly(&yumeko_cred, DORAEMI_VAULT_AAD).unwrap();
        assert!(still_enc);
        assert_eq!(reloaded.access_token, "drm_at_fresh_rotated");
        assert_eq!(reloaded.refresh_token.as_deref(), Some("drm_rt_rotated_v2"));
        assert_eq!(reloaded.client_id.as_deref(), Some("cli_yumeko_shared"));

        // 4. Clean-slate Machine B (Windows Sumi) adds its OWN watchlist (`wl_win_local`) and calls
        // `doraemi_cloud_push_workspace_and_verdicts` directly BEFORE manual pull (`HIGH-01`):
        // MUST pull & merge Machine A's `wl_cloud` first instead of overwriting it on Doraemi!
        let win_ws = WorkspaceStore::open(win_data.join("sumi_workspace.db")).unwrap();
        win_ws
            .create_watchlist("wl_win_local", "Windows Local WL")
            .unwrap();
        win_ws
            .add_watchlist_symbol("wl_win_local", "HOSE:VCB")
            .unwrap();

        let win_push = doraemi_cloud_push_workspace_and_verdicts(
            &win_ws,
            &win_data,
            &win_cfg,
            Some((&sumi_cred, &yumeko_cred)),
        )
        .await
        .unwrap();
        assert!(win_push.ok);
        assert!(
            win_push.pulled_and_merged_before_push,
            "Machine B push must pull & merge Machine A's cloud bundle before pushing"
        );
        let win_wls = win_ws.list_watchlists().unwrap();
        assert!(
            win_wls
                .iter()
                .any(|w| w.id == "wl_cloud" && w.tickers.contains(&"HOSE:FPT".to_owned())),
            "Machine B must retain Machine A's wl_cloud"
        );
        assert!(
            win_wls
                .iter()
                .any(|w| w.id == "wl_win_local" && w.tickers.contains(&"HOSE:VCB".to_owned())),
            "Machine B must retain its own wl_win_local"
        );

        // 5. Machine A pulls back from Doraemi -> receives Machine B's `wl_win_local` while keeping `wl_cloud`!
        let mac_pull = doraemi_cloud_pull_workspace(
            &mac_ws,
            &mac_data,
            &mac_cfg,
            Some((&sumi_cred, &yumeko_cred)),
        )
        .await
        .unwrap();
        assert!(mac_pull.ok);
        assert!(mac_pull.merged);
        let mac_wls = mac_ws.list_watchlists().unwrap();
        assert!(mac_wls.iter().any(|w| w.id == "wl_cloud"));
        assert!(mac_wls.iter().any(|w| w.id == "wl_win_local"));

        srv.abort();
    }

    #[tokio::test]
    async fn chang4b_forward_shadow_scorecard_syncs_immutably_across_mac_and_windows_vault_doraemi()
    {
        let tmp = tempfile::tempdir().unwrap();
        let mac_data = tmp.path().join("mac_data");
        let mac_cfg = tmp.path().join("mac_cfg");
        let win_data = tmp.path().join("win_data");
        let win_cfg = tmp.path().join("win_cfg");
        let shared_vault = tmp.path().join("vault");
        fs::create_dir_all(&mac_data).unwrap();
        fs::create_dir_all(&mac_cfg).unwrap();
        fs::create_dir_all(&win_data).unwrap();
        fs::create_dir_all(&win_cfg).unwrap();
        fs::create_dir_all(&shared_vault).unwrap();

        let sumi_cred = shared_vault.join("sumi_doraemi_credentials.json");
        let yumeko_cred = shared_vault.join("yumeko_doraemi_credentials.json");

        // Local loopback Doraemi `/sync/v1/{push,pull}` mock server inside TempDir test
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://{addr}");
        let remote_items: std::sync::Arc<std::sync::Mutex<Vec<Value>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let remote_clone = remote_items.clone();

        let srv = tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let store = remote_clone.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::with_capacity(65_536);
                    let mut chunk = [0_u8; 8192];
                    let header_end = loop {
                        let Ok(n) = stream.read(&mut chunk).await else {
                            return;
                        };
                        if n == 0 {
                            break None;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            break Some(pos + 4);
                        }
                    };
                    let Some(hdr_end) = header_end else {
                        return;
                    };
                    let hdr_str = String::from_utf8_lossy(&buf[..hdr_end]).to_string();
                    let content_len = hdr_str
                        .lines()
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.trim()
                                .eq_ignore_ascii_case("content-length")
                                .then(|| v.trim().parse::<usize>().ok())
                                .flatten()
                        })
                        .unwrap_or(0);
                    while buf.len() < hdr_end + content_len {
                        let Ok(n) = stream.read(&mut chunk).await else {
                            break;
                        };
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                    }
                    let first = hdr_str.lines().next().unwrap_or("");
                    let body_str = String::from_utf8_lossy(
                        &buf[hdr_end..(hdr_end + content_len).min(buf.len())],
                    );
                    let (status_line, resp_body) = if first.starts_with("POST /sync/v1/push") {
                        let parsed: Value = serde_json::from_str(&body_str)
                            .unwrap_or_else(|_| serde_json::json!({}));
                        let mut guard = store.lock().unwrap();
                        let mut ins = 0usize;
                        if let Some(arr) = parsed.get("items").and_then(Value::as_array) {
                            for it in arr {
                                let seq = (guard.len() + 1) as i64;
                                let mut row = it.clone();
                                if let Some(obj) = row.as_object_mut() {
                                    obj.insert("revision_seq".to_owned(), serde_json::json!(seq));
                                }
                                guard.push(row);
                                ins += 1;
                            }
                        }
                        (
                            "HTTP/1.1 200 OK",
                            serde_json::json!({
                                "ok": true,
                                "inserted": ins,
                                "updated": 0,
                                "skipped_identical": 0,
                                "head_revision_seq": guard.len() as i64
                            })
                            .to_string(),
                        )
                    } else if first.starts_with("GET /sync/v1/pull") {
                        let guard = store.lock().unwrap();
                        let bundles: Vec<Value> = guard
                            .iter()
                            .filter(|it| it["entity_kind"] == DORAEMI_SUMI_WORKSPACE_ENTITY_KIND)
                            .cloned()
                            .collect();
                        (
                            "HTTP/1.1 200 OK",
                            serde_json::json!({
                                "ok": true,
                                "items": bundles,
                                "head_revision_seq": guard.len() as i64
                            })
                            .to_string(),
                        )
                    } else {
                        ("HTTP/1.1 404 Not Found", "{}".to_owned())
                    };
                    let resp = format!(
                        "{status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp_body.len(),
                        resp_body
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                });
            }
        });

        // Seal Doraemi credentials inside VaultEnvelopeV1 (AES-256-GCM, URL_SAFE_NO_PAD, AAD="doraemi_sync")
        let creds = DoraemiSyncCredentials {
            base_url: base_url.clone(),
            access_token: "drm_at_valid_chang4b".to_owned(),
            refresh_token: Some("drm_rt_chang4b".to_owned()),
            client_id: Some("cli_yumeko_shared".to_owned()),
            expires_at: Some((Utc::now() + TimeDelta::hours(1)).to_rfc3339()),
            scope: Some("sync:rw".to_owned()),
            auth_mode: "oauth_pkce".to_owned(),
            device_id: "mac-workstation".to_owned(),
            updated_at: None,
            granted_scopes: Vec::new(),
        };
        write_vault_json(&yumeko_cred, DORAEMI_VAULT_AAD, &creds).unwrap();

        // 1. Machine A (Mac) seals an OPEN_PENDING CAND_K T+1 entry in agent_brain/sumi_agent_memory.sqlite
        let mac_ws = WorkspaceStore::open(mac_data.join("sumi_workspace.db")).unwrap();
        let mac_mem =
            SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(&mac_data)), None).unwrap();
        let sha_fpt = sumi_agent_memory::compute_forward_entry_sha256(
            "live_eod",
            "2026-11-28",
            "HOSE:FPT",
            "ACTIONABLE_LONG",
            "LIMIT_TOUCH_LINE",
            "2/3",
            135_000.0,
            Some(135_000.0),
            Some(128_000.0),
            Some(150_000.0),
        );
        let mac_entry = ForwardShadowEntryDto {
            entry_id: "fsc_live_eod_2026-11-28_FPT_cand_k_t1".to_owned(),
            seal_mode: "live_eod".to_owned(),
            seal_date: "2026-11-28".to_owned(),
            sealed_at_ms: 1_764_316_800_000,
            ticker: "HOSE:FPT".to_owned(),
            money_tier: "DT1".to_owned(),
            source_actor: "cand_k_armed_t1".to_owned(),
            strategy_id: "S10".to_owned(),
            verdict_kind: "ACTIONABLE_LONG".to_owned(),
            order_type: "LIMIT_TOUCH_LINE".to_owned(),
            nine_ball_ceiling: "2/3".to_owned(),
            guard_change_alert: false,
            vnindex_matched_date: true,
            blackbox_provenance: "qmv_real".to_owned(),
            blackbox_stars: 5,
            signal_close_price: 135_000.0,
            planned_entry_price: Some(135_000.0),
            stop_loss_price: Some(128_000.0),
            target_tp1_price: Some(150_000.0),
            dojo_discipline_score: 95.0,
            payload_sha256: sha_fpt.clone(),
            sha256_valid: true,
            fill_status: "PENDING".to_owned(),
            filled_date: None,
            filled_price: None,
            ret_t3_net_pct: None,
            ret_t10_net_pct: None,
            ret_t20_net_pct: None,
            realized_r_t20: None,
            mfe_20d_pct: None,
            mae_20d_pct: None,
            veto_saved_loss: false,
            status_stage: "OPEN_PENDING".to_owned(),
            last_graded_bar_date: None,
        };
        mac_mem
            .merge_forward_shadow_entries_immutable(std::slice::from_ref(&mac_entry))
            .unwrap();

        // Push Mac bundle to Doraemi
        let mac_push = doraemi_cloud_push_workspace_and_verdicts(
            &mac_ws,
            &mac_data,
            &mac_cfg,
            Some((&sumi_cred, &yumeko_cred)),
        )
        .await
        .unwrap();
        assert!(mac_push.ok);

        // 2. Machine B (Windows) pulls from Doraemi -> receives verified immutable entry in its agent_brain!
        let win_ws = WorkspaceStore::open(win_data.join("sumi_workspace.db")).unwrap();
        let win_pull = doraemi_cloud_pull_workspace(
            &win_ws,
            &win_data,
            &win_cfg,
            Some((&sumi_cred, &yumeko_cred)),
        )
        .await
        .unwrap();
        assert!(win_pull.ok);
        assert_eq!(
            win_pull
                .merge_report
                .as_ref()
                .unwrap()
                .merged_forward_scorecard,
            1
        );
        let win_mem =
            SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(&win_data)), None).unwrap();
        let win_dash = win_mem.get_forward_scorecard_dashboard("live_eod").unwrap();
        assert_eq!(win_dash.total_sealed_entries, 1);
        assert_eq!(win_dash.cand_k_armed_entries_count, 1);
        assert!(win_dash.sha256_all_verified);

        // 3. Machine B settles T+20 forward outcome (`COMPLETED_T20`) and pushes back to Doraemi
        let mut settled_entry = mac_entry.clone();
        settled_entry.fill_status = "FILLED_LIMIT".to_owned();
        settled_entry.filled_date = Some("2026-12-01".to_owned());
        settled_entry.filled_price = Some(135_000.0);
        settled_entry.ret_t3_net_pct = Some(3.2);
        settled_entry.ret_t10_net_pct = Some(7.5);
        settled_entry.ret_t20_net_pct = Some(10.85);
        settled_entry.realized_r_t20 = Some(2.09);
        settled_entry.mfe_20d_pct = Some(11.4);
        settled_entry.mae_20d_pct = Some(-1.2);
        settled_entry.status_stage = "COMPLETED_T20".to_owned();
        settled_entry.last_graded_bar_date = Some("2026-12-26".to_owned());
        win_mem
            .merge_forward_shadow_entries_immutable(std::slice::from_ref(&settled_entry))
            .unwrap();
        let win_push2 = doraemi_cloud_push_workspace_and_verdicts(
            &win_ws,
            &win_data,
            &win_cfg,
            Some((&sumi_cred, &yumeko_cred)),
        )
        .await
        .unwrap();
        assert!(win_push2.ok);

        // 4. Machine A pulls -> advances monotonically to COMPLETED_T20 while keeping original SHA-256!
        let mac_pull2 = doraemi_cloud_pull_workspace(
            &mac_ws,
            &mac_data,
            &mac_cfg,
            Some((&sumi_cred, &yumeko_cred)),
        )
        .await
        .unwrap();
        assert!(mac_pull2.ok);
        let mac_dash2 = mac_mem.get_forward_scorecard_dashboard("live_eod").unwrap();
        assert_eq!(mac_dash2.settled_t20_trades_count, 1);
        assert_eq!(mac_dash2.entries[0].payload_sha256, sha_fpt);
        assert_eq!(mac_dash2.entries[0].status_stage, "COMPLETED_T20");

        // 5. Tampering with a sealed entry's price inside a bundle MUST fail-closed in `verify_integrity()`!
        let mut tampered_bundle = SumiWorkspaceBundleV1::build_from_store(&mac_ws, "mac").unwrap();
        tampered_bundle.payload.forward_shadow_scorecard[0].planned_entry_price = Some(99_000.0);
        let recomputed_outer =
            canonical_sha256_value(&serde_json::to_value(&tampered_bundle.payload).unwrap())
                .unwrap();
        tampered_bundle.payload_sha256 = recomputed_outer;
        assert!(
            tampered_bundle.verify_integrity().is_err(),
            "Inner per-entry SHA-256 mismatch must fail-closed even if outer bundle hash was recomputed"
        );

        // 6. Legacy bundle without `forwardShadowScorecard` key must deserialize & verify cleanly (`#[serde(default)]`)
        let empty_ws = WorkspaceStore::open(tmp.path().join("legacy_ws.db")).unwrap();
        let legacy_bundle = SumiWorkspaceBundleV1::build_from_store(&empty_ws, "legacy").unwrap();
        let raw_json = serde_json::to_string(&legacy_bundle).unwrap();
        assert!(!raw_json.contains("forwardShadowScorecard"));
        let reparsed: SumiWorkspaceBundleV1 = serde_json::from_str(&raw_json).unwrap();
        assert!(reparsed.verify_integrity().is_ok());

        srv.abort();
    }

    #[tokio::test]
    async fn wave1_refresh_lock_evicts_dead_pid_fails_closed_on_live_pid_and_falls_back_to_yumeko()
    {
        let tmp = tempfile::tempdir().unwrap();
        let vault_dir = tmp.path().join("vault");
        fs::create_dir_all(&vault_dir).unwrap();
        let sumi_cred = vault_dir.join("sumi_doraemi_sync.json");
        let yumeko_cred = vault_dir.join("yumeko_doraemi_sync.json");
        let lock_path = sumi_cred.with_extension("json.refresh.lock");

        // 1. Orphaned lock written by a dead PID (`u32::MAX - 1`) is evicted immediately
        fs::write(&lock_path, format!("{}", u32::MAX - 1)).unwrap();
        let guard =
            RefreshFileLockGuard::acquire_with_timeout(&sumi_cred, Duration::from_millis(200))
                .await
                .expect("dead PID lock must be evicted");
        drop(guard);
        assert!(!lock_path.exists());

        // 2. Active lock held by a live PID (`std::process::id()`) fails-closed after timeout
        fs::write(&lock_path, format!("{}", std::process::id())).unwrap();
        let busy_err =
            RefreshFileLockGuard::acquire_with_timeout(&sumi_cred, Duration::from_millis(120))
                .await;
        assert!(busy_err.is_err(), "live PID lock must fail-closed");
        fs::remove_file(&lock_path).unwrap();

        // 3. Anti-replay + Automatic fallback to shared Yumeko vault on standalone HTTP 400/401
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://{addr}");
        let token_hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let hits_clone = token_hits.clone();

        let srv = tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let hits = hits_clone.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 8192];
                    let n = stream.read(&mut buf).await.unwrap_or(0);
                    let req_txt = String::from_utf8_lossy(&buf[..n]);
                    hits.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let (status_line, body) = if req_txt.contains("drm_rt_revoked_sumi") {
                        (
                            "HTTP/1.1 400 Bad Request",
                            serde_json::json!({
                                "error": "invalid_grant",
                                "error_description": "refresh_token_revoked"
                            })
                            .to_string(),
                        )
                    } else {
                        (
                            "HTTP/1.1 200 OK",
                            serde_json::json!({
                                "access_token": "drm_at_yumeko_fresh_v3",
                                "refresh_token": "drm_rt_yumeko_fresh_v3",
                                "expires_in": 3600,
                                "scope": "sync:rw portfolio:read personal:read personal:write"
                            })
                            .to_string(),
                        )
                    };
                    let resp = format!(
                        "{status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                });
            }
        });

        // 3a. Anti-replay: disk already rotated from `at_old` -> `at_rotated_by_yumeko`
        let rotated_on_disk = DoraemiSyncCredentials {
            base_url: base_url.clone(),
            access_token: "at_rotated_by_yumeko".to_owned(),
            refresh_token: Some("rt_rotated_by_yumeko".to_owned()),
            client_id: Some("cli_yumeko".to_owned()),
            expires_at: Some((Utc::now() + TimeDelta::minutes(14)).to_rfc3339()),
            scope: Some("sync:rw".to_owned()),
            auth_mode: "oauth_pkce".to_owned(),
            device_id: "yumeko-mac".to_owned(),
            updated_at: Some(Utc::now().to_rfc3339()),
            granted_scopes: Vec::new(),
        };
        write_vault_json(&yumeko_cred, DORAEMI_VAULT_AAD, &rotated_on_disk).unwrap();

        let no_replay = ensure_fresh_doraemi_session_with_failed_token(
            Some((&sumi_cred, &yumeko_cred)),
            true,
            Some("at_stale_failed"),
        )
        .await
        .unwrap();
        assert_eq!(no_replay.creds.access_token, "at_rotated_by_yumeko");
        assert_eq!(
            token_hits.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "Anti-replay re-read must adopt rotated disk token with 0 /oauth/token calls"
        );

        // 3b. Standalone Sumi file has expired access_token + revoked refresh_token, while Yumeko
        //     shared vault ALSO needs refresh with a valid refresh_token -> Sumi tries sumi_cred,
        //     gets HTTP 400, retires dead sumi_cred, refreshes & adopts Yumeko shared vault!
        let dead_sumi = DoraemiSyncCredentials {
            base_url: base_url.clone(),
            access_token: "at_expired_sumi".to_owned(),
            refresh_token: Some("drm_rt_revoked_sumi".to_owned()),
            client_id: Some("cli_sumi_standalone".to_owned()),
            expires_at: Some((Utc::now() - TimeDelta::minutes(20)).to_rfc3339()),
            scope: Some("sync:rw".to_owned()),
            auth_mode: "oauth_pkce".to_owned(),
            device_id: "sumi-mac".to_owned(),
            updated_at: Some((Utc::now() + TimeDelta::seconds(5)).to_rfc3339()),
            granted_scopes: Vec::new(),
        };
        let expired_but_valid_yumeko = DoraemiSyncCredentials {
            base_url: base_url.clone(),
            access_token: "at_expired_yumeko".to_owned(),
            refresh_token: Some("drm_rt_valid_yumeko".to_owned()),
            client_id: Some("cli_yumeko_shared".to_owned()),
            expires_at: Some((Utc::now() - TimeDelta::minutes(5)).to_rfc3339()),
            scope: Some("sync:rw portfolio:read".to_owned()),
            auth_mode: "oauth_pkce".to_owned(),
            device_id: "yumeko-mac".to_owned(),
            updated_at: Some(Utc::now().to_rfc3339()),
            granted_scopes: Vec::new(),
        };
        write_vault_json(&sumi_cred, DORAEMI_VAULT_AAD, &dead_sumi).unwrap();
        write_vault_json(&yumeko_cred, DORAEMI_VAULT_AAD, &expired_but_valid_yumeko).unwrap();

        let adopted = ensure_fresh_doraemi_session(Some((&sumi_cred, &yumeko_cred)), false)
            .await
            .expect("must fall back to shared Yumeko vault when standalone Sumi grant is revoked");
        assert!(adopted.borrowed_from_yumeko);
        assert_eq!(adopted.creds.access_token, "drm_at_yumeko_fresh_v3");
        assert!(
            !sumi_cred.exists(),
            "revoked standalone sumi_cred must be retired so it no longer shadows Yumeko vault"
        );

        srv.abort();
    }

    #[test]
    fn v340_wave1_oauth_scopes_require_personal_read_never_write_and_prevent_session_shadowing() {
        assert!(DORAEMI_SUMI_OAUTH_SCOPES.contains(&"portfolio:read"));
        assert!(DORAEMI_SUMI_OAUTH_SCOPES.contains(&"personal:read"));
        assert!(
            !DORAEMI_SUMI_OAUTH_SCOPES.contains(&"personal:write"),
            "Sumi MUST NEVER request personal:write"
        );

        let tmp = tempfile::tempdir().unwrap();
        let sumi_cred = tmp.path().join("sumi_doraemi.json");
        let yumeko_cred = tmp.path().join("yumeko_doraemi.json");

        // Sumi standalone session lacks `personal:read`, while Yumeko 0-Login VaultEnvelopeV1 has `personal:read`!
        let legacy_sumi = DoraemiSyncCredentials {
            base_url: "http://127.0.0.1:19080".to_owned(),
            access_token: "at_sumi_sync_only".to_owned(),
            refresh_token: Some("rt_sumi".to_owned()),
            client_id: Some("cli_sumi".to_owned()),
            expires_at: Some((Utc::now() + TimeDelta::hours(2)).to_rfc3339()),
            scope: Some("sync:rw".to_owned()),
            auth_mode: "oauth_pkce".to_owned(),
            device_id: "mac-sumi".to_owned(),
            updated_at: Some(Utc::now().to_rfc3339()),
            granted_scopes: vec!["sync:rw".to_owned()],
        };
        let yumeko_full = DoraemiSyncCredentials {
            base_url: "http://127.0.0.1:19080".to_owned(),
            access_token: "at_yumeko_with_personal_read".to_owned(),
            refresh_token: Some("rt_yumeko".to_owned()),
            client_id: Some("cli_yumeko".to_owned()),
            expires_at: Some((Utc::now() + TimeDelta::hours(2)).to_rfc3339()),
            scope: Some("sync:rw portfolio:read personal:read".to_owned()),
            auth_mode: "oauth_pkce".to_owned(),
            device_id: "mac-yumeko".to_owned(),
            updated_at: Some((Utc::now() - TimeDelta::minutes(10)).to_rfc3339()),
            granted_scopes: Vec::new(),
        };
        write_vault_json(&sumi_cred, DORAEMI_VAULT_AAD, &legacy_sumi).unwrap();
        write_vault_json(&yumeko_cred, DORAEMI_VAULT_AAD, &yumeko_full).unwrap();

        // Scope-aware resolver MUST bypass `sumi_cred` (anti-shadowing) and borrow Yumeko's `VaultEnvelopeV1`!
        let picked = resolve_doraemi_session_with_paths_requiring_scopes(
            &sumi_cred,
            &yumeko_cred,
            &["personal:read"],
        )
        .expect("must borrow Yumeko session with personal:read");
        assert!(picked.borrowed_from_yumeko);
        assert_eq!(picked.creds.access_token, "at_yumeko_with_personal_read");
        assert!(
            picked
                .creds
                .has_all_scopes(&["portfolio:read", "personal:read"])
        );
    }

    #[test]
    fn v340_wave3_companion_routine_syncs_across_devices_without_leaking_broker_transactions() {
        let mac_dir = tempfile::tempdir().unwrap();
        let win_dir = tempfile::tempdir().unwrap();

        let mac_ws = WorkspaceStore::open(mac_dir.path().join("sumi_workspace.db")).unwrap();
        let mac_mem =
            SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(mac_dir.path())), None)
                .unwrap();
        mac_mem
            .record_companion_checklist_action(
                Some("2026-12-04"),
                "all_morning",
                None,
                Some("M02"),
                1_765_000_000_000,
            )
            .unwrap();
        mac_mem
            .parse_and_schedule_natural_reminder(
                "Chiều thứ Năm 15:15 nhắc tôi kiểm tra FPT",
                None,
                None,
                1_765_000_000_000,
            )
            .unwrap();

        let bundle = SumiWorkspaceBundleV1::build_from_store(&mac_ws, "mac-pro").unwrap();
        bundle.verify_integrity().unwrap();
        let bundle_json = serde_json::to_string(&bundle).unwrap();
        assert!(
            !bundle_json.contains("real_broker_transactions"),
            "Workspace bundle MUST NEVER include raw broker transactions!"
        );
        assert!(bundle.payload.companion_routine_sync.is_some());

        let win_ws = WorkspaceStore::open(win_dir.path().join("sumi_workspace.db")).unwrap();
        let rep = merge_bundle_into_store(&win_ws, &bundle, win_dir.path()).unwrap();
        assert!(rep.merged_companion_routine >= 2);

        let win_mem =
            SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(win_dir.path())), None)
                .unwrap();
        assert_eq!(
            win_mem
                .load_companion_routine_prefs()
                .unwrap()
                .current_streak_days,
            1
        );
        assert_eq!(
            win_mem
                .list_companion_reminders(Some("pending"), 10)
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn kt01_verdict_sync_collector_skips_manifest_json_and_unknown_symbols() {
        let tmp = tempfile::tempdir().unwrap();
        let day_dir = tmp.path().join("kt01_verdicts").join("2026-12-17");
        fs::create_dir_all(&day_dir).unwrap();
        fs::write(
            day_dir.join("manifest.json"),
            r#"{"schema_version":"sumi_kt01_export_manifest_v1","as_of":"2026-12-17","files":[]}"#,
        )
        .unwrap();
        fs::write(
            day_dir.join("UNKNOWN_deadbeef.json"),
            r#"{"symbol":"UNKNOWN","as_of":"2026-12-17","verdict":"CONFIRMED"}"#,
        )
        .unwrap();
        fs::write(
            day_dir.join("MISSING_VERDICT_deadbeef.json"),
            r#"{"symbol":"VCB","as_of":"2026-12-17"}"#,
        )
        .unwrap();
        fs::write(
            day_dir.join("FPT_deadbeef.json"),
            r#"{"schema_version":"sumi_kt01_verdict_v1","symbol":"FPT","as_of":"2026-12-17","verdict":"CONFIRMED"}"#,
        )
        .unwrap();

        let items = collect_recent_kt01_verdict_sync_items(tmp.path(), 20);
        assert_eq!(items.len(), 1);
        assert_eq!(
            items[0].get("entity_key").and_then(Value::as_str),
            Some("2026-12-17:FPT")
        );
    }
}
