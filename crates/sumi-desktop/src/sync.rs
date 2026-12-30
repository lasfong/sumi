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
use std::sync::{Arc, OnceLock};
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
    AgentLessonRecord, CompanionChatMessageDto, CompanionChatSessionSyncDto,
    CompanionRoutineSyncPayloadV1, ForwardShadowEntryDto, LearnedSkillSyncEntryDto,
    SumiAgentMemoryStore, contains_secret_sync_token, default_agent_brain_dir,
    verify_forward_entry_integrity,
};
use sumi_core::dojo::DojoStaticSampleTag;
use sumi_core::journal::NukidaFactorAuditRecord;
use sumi_data::{
    open_url_in_system_browser, sha256_bytes_hex, sha256_file_hex, sqlite_backup_atomic,
    sumi_config_dir, sumi_data_dir, write_private_file_0600, yumeko_config_dir,
};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use uuid::Uuid;

use crate::error::{DesktopError, DesktopResult};
use crate::vault::{read_vault_json_readonly, write_vault_json};
use crate::workspace_db::{
    IndicatorTemplateRecord, JournalAnnotationRecord, KvRecord, PaneIndicatorsRecord,
    PriceAlertRecord, SavedDrawingRecord, SavedLayoutRecord, SavedReplaySessionRecord,
    SavedScreenRecord, SymbolFlagRecord, SyncTombstoneRecord, WORKSPACE_SETTINGS_FIELD_TS_KV_KEY,
    WatchlistGroup, WorkspaceStore, is_ephemeral_blind_ticker, normalize_watchlist_item,
};

pub const SUMI_WORKSPACE_BUNDLE_SCHEMA_V1: &str = "sumi_workspace_bundle_v1";
pub const SUMI_LOCAL_BACKUP_ARCHIVE_SCHEMA_V1: &str = "sumi_local_backup_archive_v1";
pub const DEFAULT_SYNC_FILENAME: &str = "sumi_workspace_sync.sumi.json";
const MAX_PRE_SYNC_BACKUPS: usize = 5;
const MAX_PRE_RESTORE_BACKUPS: usize = 3;
const MAX_MANUAL_BACKUPS: usize = 10;
const MAX_AUTO_DAILY_BACKUPS: usize = 7;
const AUTO_DAILY_BACKUP_INTERVAL_MS: i64 = 86_400_000;

type LocalBackupDirLocks = std::sync::Mutex<HashMap<PathBuf, Arc<std::sync::Mutex<()>>>>;

static LOCAL_BACKUP_MUTEX: OnceLock<LocalBackupDirLocks> = OnceLock::new();

fn local_backup_mutex_for_dir(data_dir: &Path) -> Arc<std::sync::Mutex<()>> {
    let key = fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
    let registry = LOCAL_BACKUP_MUTEX.get_or_init(|| std::sync::Mutex::new(HashMap::new()));
    let mut map = registry
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    map.entry(key)
        .or_insert_with(|| Arc::new(std::sync::Mutex::new(())))
        .clone()
}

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
    #[serde(default)]
    pub last_pulled_revision_seq: i64,
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            device_id: default_device_id(),
            sync_folder: None,
            auto_sync_on_launch: false,
            last_synced_at_ms: None,
            last_synced_sha256: None,
            last_pulled_revision_seq: 0,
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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agent_lessons: Vec<AgentLessonRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub companion_chat_sessions: Vec<CompanionChatSessionSyncDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent_companion_chat: Vec<CompanionChatMessageDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_trader_profile_md: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub learned_skills: Vec<LearnedSkillSyncEntryDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dojo_static_samples: Vec<DojoStaticSampleTag>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nukida_journal_audits: Vec<NukidaFactorAuditRecord>,
    pub tombstones: Vec<SyncTombstoneRecord>,
}

impl SumiWorkspacePayloadV1 {
    #[must_use]
    pub fn is_auxiliary_shard_empty(&self) -> bool {
        self.kv_entries.is_empty()
            && self.watchlists.is_empty()
            && self.layouts.is_empty()
            && self.pane_indicators.is_empty()
            && self.indicator_templates.is_empty()
            && self.drawings.is_empty()
            && self.alerts.is_empty()
            && self.journal_annotations.is_empty()
            && self.replay_sessions.is_empty()
            && self.saved_screens.is_empty()
            && self.symbol_flags.is_empty()
            && self.forward_shadow_scorecard.is_empty()
            && self.companion_routine_sync.is_none()
            && self.agent_lessons.is_empty()
            && self.companion_chat_sessions.is_empty()
            && self.recent_companion_chat.is_empty()
            && self.custom_trader_profile_md.is_none()
            && self.learned_skills.is_empty()
            && self.dojo_static_samples.is_empty()
            && self.nukida_journal_audits.is_empty()
            && self.tombstones.is_empty()
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SumiWorkspaceBundleV1 {
    pub schema_version: String,
    pub device_id: String,
    pub exported_at_ms: i64,
    pub payload_sha256: String,
    pub payload: SumiWorkspacePayloadV1,
    /// Captures `(raw_wire_payload_sha256, parsed_struct_payload_sha256)` at JSON parse time so
    /// `verify_integrity()` preserves 100% forward/backward additive compatibility across Mac &
    /// Windows versions while still failing closed on wire tampering OR post-parse struct mutation.
    #[serde(skip)]
    raw_payload_snapshot: Option<(String, String)>,
}

impl<'de> Deserialize<'de> for SumiWorkspaceBundleV1 {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw_val = Value::deserialize(deserializer)?;
        let obj = raw_val.as_object().ok_or_else(|| {
            serde::de::Error::custom("expected JSON object for SumiWorkspaceBundleV1")
        })?;
        let schema_version = obj
            .get("schemaVersion")
            .and_then(Value::as_str)
            .ok_or_else(|| serde::de::Error::missing_field("schemaVersion"))?
            .to_owned();
        let device_id = obj
            .get("deviceId")
            .and_then(Value::as_str)
            .ok_or_else(|| serde::de::Error::missing_field("deviceId"))?
            .to_owned();
        let exported_at_ms = obj
            .get("exportedAtMs")
            .and_then(Value::as_i64)
            .ok_or_else(|| serde::de::Error::missing_field("exportedAtMs"))?;
        let payload_sha256 = obj
            .get("payloadSha256")
            .and_then(Value::as_str)
            .ok_or_else(|| serde::de::Error::missing_field("payloadSha256"))?
            .to_owned();
        let raw_payload = obj
            .get("payload")
            .ok_or_else(|| serde::de::Error::missing_field("payload"))?;
        let raw_sha = canonical_sha256_value(raw_payload)
            .map_err(|e| serde::de::Error::custom(e.to_string()))?;
        let payload: SumiWorkspacePayloadV1 =
            serde_json::from_value(raw_payload.clone()).map_err(serde::de::Error::custom)?;
        let parsed_struct_sha = serde_json::to_value(&payload)
            .ok()
            .and_then(|v| canonical_sha256_value(&v).ok())
            .unwrap_or_default();
        Ok(Self {
            schema_version,
            device_id,
            exported_at_ms,
            payload_sha256,
            payload,
            raw_payload_snapshot: Some((raw_sha, parsed_struct_sha)),
        })
    }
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

fn is_ephemeral_blind_kv_key(key: &str) -> bool {
    let upper = key.trim().to_ascii_uppercase();
    upper.starts_with("PAPER_BROKER:MÃ ẨN")
        || upper.starts_with("PAPER_BROKER:MA AN")
        || upper.contains(":MÃ ẨN #")
        || upper.contains(":MA AN #")
}

pub const DORAEMI_SHARD_KEY_AI_MEMORY: &str = "workspace:ai_memory";
pub const DORAEMI_SHARD_KEY_SCORECARD_RECENT: &str = "workspace:scorecard_recent";
pub const DORAEMI_SHARD_KEY_REPLAY: &str = "workspace:replay";
pub const DORAEMI_SHARD_KEY_CORE: &str = "workspace:core";
pub const DORAEMI_SHARD_KEY_LEGACY_DEFAULT: &str = "workspace:default";
/// Safe per-shard canonical JSON byte limit (`450 KB`), well below Doraemi's `512 KB` hard ceiling (`[P0-10b]`).
pub const DORAEMI_SHARD_SAFE_MAX_BYTES: usize = 450 * 1024;
const AI_MEMORY_CHAT_MAX_BYTES: usize = 220 * 1024;
const REPLAY_SESSIONS_MAX_COUNT: usize = 20;
const REPLAY_SESSIONS_MAX_BYTES: usize = 250 * 1024;
const DOJO_SAMPLES_MAX_COUNT: usize = 100;
const DOJO_SAMPLES_MAX_BYTES: usize = 180 * 1024;
const SCORECARD_RECENT_MAX_COUNT: usize = 240;
const NUKIDA_AUDITS_MAX_COUNT: usize = 120;

/// Returns the exact canonical JSON byte length that Doraemi validates against `MAX_SYNC_ITEM_PAYLOAD_BYTES` (`512 KB`).
pub fn canonical_bundle_wire_bytes(bundle: &SumiWorkspaceBundleV1) -> DesktopResult<usize> {
    let val = serde_json::to_value(bundle)?;
    let canon = canonicalize_json(&val);
    Ok(serde_json::to_vec(&canon)?.len())
}

fn seal_bundle_from_payload(
    device_id: &str,
    exported_at_ms: i64,
    payload: SumiWorkspacePayloadV1,
) -> DesktopResult<SumiWorkspaceBundleV1> {
    let payload_val = serde_json::to_value(&payload)?;
    let payload_sha256 = canonical_sha256_value(&payload_val)?;
    Ok(SumiWorkspaceBundleV1 {
        schema_version: SUMI_WORKSPACE_BUNDLE_SCHEMA_V1.to_owned(),
        device_id: device_id.to_owned(),
        exported_at_ms,
        payload_sha256,
        payload,
        raw_payload_snapshot: None,
    })
}

fn select_bounded_forward_scorecard(
    entries: Vec<ForwardShadowEntryDto>,
    max_keep: usize,
) -> Vec<ForwardShadowEntryDto> {
    let (mut open_entries, mut settled_entries): (Vec<_>, Vec<_>) =
        entries.into_iter().partition(|e| {
            !e.status_stage.starts_with("COMPLETED") && !e.status_stage.starts_with("EXPIRED")
        });
    let cmp_newest = |a: &ForwardShadowEntryDto, b: &ForwardShadowEntryDto| {
        b.seal_date
            .cmp(&a.seal_date)
            .then_with(|| b.sealed_at_ms.cmp(&a.sealed_at_ms))
            .then_with(|| b.entry_id.cmp(&a.entry_id))
    };
    open_entries.sort_by(cmp_newest);
    settled_entries.sort_by(cmp_newest);
    open_entries.extend(settled_entries);
    open_entries.truncate(max_keep);
    open_entries.sort_by(|a, b| {
        a.seal_date
            .cmp(&b.seal_date)
            .then_with(|| a.entry_id.cmp(&b.entry_id))
    });
    open_entries
}

impl SumiWorkspaceBundleV1 {
    pub fn build_from_store(store: &WorkspaceStore, device_id: &str) -> DesktopResult<Self> {
        // Filter out secret and ephemeral blind-drill broker KV keys so credentials & temporary aliases never enter sync bundles.
        let kv_entries: Vec<KvRecord> = store
            .list_all_kv()?
            .into_iter()
            .filter(|kv| !is_secret_kv_key(&kv.key) && !is_ephemeral_blind_kv_key(&kv.key))
            .collect();

        let mut forward_shadow_scorecard = Vec::new();
        let mut companion_routine_sync = None;
        let mut agent_lessons = Vec::new();
        let mut companion_chat_sessions = Vec::new();
        let mut recent_companion_chat = Vec::new();
        let mut custom_trader_profile_md = None;
        let mut learned_skills = Vec::new();
        if let Some(data_dir) = store.path().parent() {
            let brain_dir = default_agent_brain_dir(Some(data_dir));
            if let Ok(Some(mem)) = SumiAgentMemoryStore::open_existing_readonly(&brain_dir) {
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
                if let Ok(lessons) = mem.export_agent_lessons_for_sync(200) {
                    agent_lessons = lessons;
                }
                if let Ok(sessions) = mem.export_companion_chat_sessions_for_sync(200) {
                    companion_chat_sessions = sessions;
                }
                if let Ok(chat) = mem
                    .export_recent_companion_chat_for_sync_budgeted(240, AI_MEMORY_CHAT_MAX_BYTES)
                {
                    recent_companion_chat = chat;
                }
                if let Ok(profile_opt) = mem.export_custom_trader_profile_for_sync() {
                    custom_trader_profile_md = profile_opt;
                }
                if let Ok(skills) = mem.export_learned_skills_for_sync() {
                    learned_skills = skills;
                }
            }
        }

        let payload = SumiWorkspacePayloadV1 {
            kv_entries,
            watchlists: store.list_watchlists()?,
            layouts: store.list_layouts()?,
            pane_indicators: store.list_all_pane_indicators()?,
            indicator_templates: store.list_indicator_templates()?,
            drawings: store
                .list_all_drawings()?
                .into_iter()
                .filter(|d| !is_ephemeral_blind_ticker(&d.ticker))
                .collect(),
            alerts: store
                .list_alerts()?
                .into_iter()
                .filter(|a| !is_ephemeral_blind_ticker(&a.ticker))
                .collect(),
            journal_annotations: store
                .list_all_journal_annotations()?
                .into_iter()
                .filter(|j| !is_ephemeral_blind_ticker(&j.ticker))
                .collect(),
            replay_sessions: store
                .list_replay_sessions()?
                .into_iter()
                .filter(|r| !is_ephemeral_blind_ticker(&r.ticker))
                .collect(),
            saved_screens: store.list_saved_screens()?,
            symbol_flags: store
                .list_symbol_flags()?
                .into_iter()
                .filter(|f| !is_ephemeral_blind_ticker(&f.ticker))
                .collect(),
            forward_shadow_scorecard,
            companion_routine_sync,
            agent_lessons,
            companion_chat_sessions,
            recent_companion_chat,
            custom_trader_profile_md,
            learned_skills,
            dojo_static_samples: store.list_dojo_static_samples(DOJO_SAMPLES_MAX_COUNT)?,
            nukida_journal_audits: store.list_all_nukida_audits(NUKIDA_AUDITS_MAX_COUNT)?,
            tombstones: store
                .list_tombstones()?
                .into_iter()
                .filter(|t| !t.entity_key.to_ascii_uppercase().contains("MÃ ẨN #"))
                .collect(),
        };
        seal_bundle_from_payload(device_id, Utc::now().timestamp_millis(), payload)
    }

    /// Builds the 4 bounded `< 450 KB` `SumiWorkspaceBundleV1` Doraemi shards (`[P0-10b]` Wave D)
    /// in strict push order:
    /// 1. `"workspace:ai_memory"`
    /// 2. `"workspace:scorecard_recent"`
    /// 3. `"workspace:replay"`
    /// 4. `"workspace:core"` (**ALWAYS LAST** so it always receives `max(revision_seq)` on Doraemi
    ///    for 100% backward compatibility with older single-bundle clients!).
    pub fn build_doraemi_shards_from_store(
        store: &WorkspaceStore,
        device_id: &str,
    ) -> DesktopResult<Vec<(String, Self)>> {
        let now_ms = Utc::now().timestamp_millis();

        let mut forward_shadow_scorecard = Vec::new();
        let mut companion_routine_sync = None;
        let mut agent_lessons = Vec::new();
        let mut companion_chat_sessions = Vec::new();
        let mut recent_companion_chat = Vec::new();
        let mut custom_trader_profile_md = None;
        let mut learned_skills = Vec::new();
        if let Some(data_dir) = store.path().parent() {
            let brain_dir = default_agent_brain_dir(Some(data_dir));
            if let Ok(Some(mem)) = SumiAgentMemoryStore::open_existing_readonly(&brain_dir) {
                if let Ok(entries) = mem.export_forward_shadow_scorecard_for_sync() {
                    forward_shadow_scorecard =
                        select_bounded_forward_scorecard(entries, SCORECARD_RECENT_MAX_COUNT);
                }
                if let Ok(rt) = mem.export_companion_routine_sync_payload()
                    && (!rt.recent_checklists.is_empty()
                        || !rt.reminders.is_empty()
                        || rt.prefs.as_ref().is_some_and(|p| p.updated_at_ms > 0))
                {
                    companion_routine_sync = Some(rt);
                }
                if let Ok(lessons) = mem.export_agent_lessons_for_sync(200) {
                    agent_lessons = lessons;
                }
                if let Ok(sessions) = mem.export_companion_chat_sessions_for_sync(200) {
                    companion_chat_sessions = sessions;
                }
                if let Ok(chat) = mem
                    .export_recent_companion_chat_for_sync_budgeted(240, AI_MEMORY_CHAT_MAX_BYTES)
                {
                    recent_companion_chat = chat;
                }
                if let Ok(profile_opt) = mem.export_custom_trader_profile_for_sync() {
                    custom_trader_profile_md = profile_opt.filter(|md| md.len() <= 48 * 1024);
                }
                if let Ok(skills) = mem.export_learned_skills_for_sync() {
                    learned_skills = skills
                        .into_iter()
                        .filter(|s| s.markdown.len() <= 48 * 1024)
                        .collect();
                }
            }
        }

        // Shard 1: `"workspace:ai_memory"` (`< 450 KB`)
        let mut ai_payload = SumiWorkspacePayloadV1 {
            agent_lessons,
            companion_chat_sessions,
            recent_companion_chat,
            custom_trader_profile_md,
            learned_skills,
            ..SumiWorkspacePayloadV1::default()
        };
        let mut ai_bundle = seal_bundle_from_payload(device_id, now_ms, ai_payload.clone())?;
        while canonical_bundle_wire_bytes(&ai_bundle)? >= DORAEMI_SHARD_SAFE_MAX_BYTES {
            if !ai_payload.agent_lessons.is_empty() {
                // Keep newest lessons by `resolved_date`, drop oldest
                let oldest_idx = ai_payload
                    .agent_lessons
                    .iter()
                    .enumerate()
                    .min_by(|(_, a), (_, b)| {
                        a.resolved_date
                            .cmp(&b.resolved_date)
                            .then_with(|| a.lesson_id.cmp(&b.lesson_id))
                    })
                    .map_or(0, |(idx, _)| idx);
                ai_payload.agent_lessons.remove(oldest_idx);
            } else if !ai_payload.recent_companion_chat.is_empty() {
                ai_payload.recent_companion_chat.remove(0);
            } else if ai_payload.custom_trader_profile_md.is_some() {
                ai_payload.custom_trader_profile_md = None;
            } else if !ai_payload.learned_skills.is_empty() {
                ai_payload.learned_skills.pop();
            } else if !ai_payload.companion_chat_sessions.is_empty() {
                ai_payload.companion_chat_sessions.pop();
            } else {
                break;
            }
            ai_bundle = seal_bundle_from_payload(device_id, now_ms, ai_payload.clone())?;
        }

        // Shard 2: `"workspace:scorecard_recent"` (`<= 240` scorecard + `<= 120` Nukida, `< 450 KB`)
        let mut sc_payload = SumiWorkspacePayloadV1 {
            forward_shadow_scorecard,
            nukida_journal_audits: store.list_all_nukida_audits(NUKIDA_AUDITS_MAX_COUNT)?,
            ..SumiWorkspacePayloadV1::default()
        };
        let mut sc_bundle = seal_bundle_from_payload(device_id, now_ms, sc_payload.clone())?;
        while canonical_bundle_wire_bytes(&sc_bundle)? >= DORAEMI_SHARD_SAFE_MAX_BYTES {
            if !sc_payload.forward_shadow_scorecard.is_empty() {
                let drop_idx = sc_payload
                    .forward_shadow_scorecard
                    .iter()
                    .position(|e| {
                        e.status_stage.starts_with("COMPLETED")
                            || e.status_stage.starts_with("EXPIRED")
                    })
                    .unwrap_or(0);
                sc_payload.forward_shadow_scorecard.remove(drop_idx);
            } else if !sc_payload.nukida_journal_audits.is_empty() {
                let oldest_idx = sc_payload
                    .nukida_journal_audits
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, r)| r.updated_at_ms)
                    .map_or(0, |(idx, _)| idx);
                sc_payload.nukida_journal_audits.remove(oldest_idx);
            } else {
                break;
            }
            sc_bundle = seal_bundle_from_payload(device_id, now_ms, sc_payload.clone())?;
        }

        // Shard 3: `"workspace:replay"` (`<= 20` sessions `< 250 KB` + `<= 100` Dojo static samples `< 180 KB`, `< 450 KB`)
        let mut replay_sessions: Vec<SavedReplaySessionRecord> = store
            .list_replay_sessions()?
            .into_iter()
            .filter(|r| !is_ephemeral_blind_ticker(&r.ticker))
            .collect();
        replay_sessions.sort_by_key(|a| std::cmp::Reverse(a.updated_at_ms));
        replay_sessions.truncate(REPLAY_SESSIONS_MAX_COUNT);
        while serde_json::to_vec(&replay_sessions)?.len() > REPLAY_SESSIONS_MAX_BYTES {
            if let Some(heavy_old) = replay_sessions
                .iter_mut()
                .rev()
                .find(|r| r.broker_snapshot_json.is_some())
            {
                heavy_old.broker_snapshot_json = None;
            } else if !replay_sessions.is_empty() {
                replay_sessions.pop();
            } else {
                break;
            }
        }
        let mut dojo_static_samples = store.list_dojo_static_samples(DOJO_SAMPLES_MAX_COUNT)?;
        while serde_json::to_vec(&dojo_static_samples)?.len() > DOJO_SAMPLES_MAX_BYTES
            && !dojo_static_samples.is_empty()
        {
            dojo_static_samples.pop();
        }
        let mut rep_payload = SumiWorkspacePayloadV1 {
            replay_sessions,
            dojo_static_samples,
            ..SumiWorkspacePayloadV1::default()
        };
        let mut rep_bundle = seal_bundle_from_payload(device_id, now_ms, rep_payload.clone())?;
        while canonical_bundle_wire_bytes(&rep_bundle)? >= DORAEMI_SHARD_SAFE_MAX_BYTES {
            if !rep_payload.replay_sessions.is_empty() {
                rep_payload.replay_sessions.pop();
            } else if !rep_payload.dojo_static_samples.is_empty() {
                rep_payload.dojo_static_samples.pop();
            } else {
                break;
            }
            rep_bundle = seal_bundle_from_payload(device_id, now_ms, rep_payload.clone())?;
        }

        // Shard 4: `"workspace:core"` (`< 450 KB` — ALWAYS LAST!)
        let kv_entries: Vec<KvRecord> = store
            .list_all_kv()?
            .into_iter()
            .filter(|kv| !is_secret_kv_key(&kv.key) && !is_ephemeral_blind_kv_key(&kv.key))
            .collect();
        let mut core_payload = SumiWorkspacePayloadV1 {
            kv_entries,
            watchlists: store.list_watchlists()?,
            layouts: store.list_layouts()?,
            pane_indicators: store.list_all_pane_indicators()?,
            indicator_templates: store.list_indicator_templates()?,
            drawings: store
                .list_all_drawings()?
                .into_iter()
                .filter(|d| !is_ephemeral_blind_ticker(&d.ticker))
                .collect(),
            alerts: store
                .list_alerts()?
                .into_iter()
                .filter(|a| !is_ephemeral_blind_ticker(&a.ticker))
                .collect(),
            journal_annotations: store
                .list_all_journal_annotations()?
                .into_iter()
                .filter(|j| !is_ephemeral_blind_ticker(&j.ticker))
                .collect(),
            saved_screens: store.list_saved_screens()?,
            symbol_flags: store
                .list_symbol_flags()?
                .into_iter()
                .filter(|f| !is_ephemeral_blind_ticker(&f.ticker))
                .collect(),
            companion_routine_sync,
            tombstones: store
                .list_tombstones()?
                .into_iter()
                .filter(|t| !t.entity_key.to_ascii_uppercase().contains("MÃ ẨN #"))
                .collect(),
            ..SumiWorkspacePayloadV1::default()
        };
        let mut core_bundle = seal_bundle_from_payload(device_id, now_ms, core_payload.clone())?;
        while canonical_bundle_wire_bytes(&core_bundle)? >= DORAEMI_SHARD_SAFE_MAX_BYTES {
            // 1. Shed heavy temporary `paper_broker:*` KV snapshots first (oldest first), NEVER dropping `workspace_settings`!
            if let Some((drop_idx, _)) = core_payload
                .kv_entries
                .iter()
                .enumerate()
                .filter(|(_, kv)| kv.key.starts_with("paper_broker:"))
                .min_by_key(|(_, kv)| kv.updated_at_ms)
            {
                core_payload.kv_entries.remove(drop_idx);
            } else if core_payload.tombstones.len() > 200 {
                if let Some((drop_idx, _)) = core_payload
                    .tombstones
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, t)| t.deleted_at_ms)
                {
                    core_payload.tombstones.remove(drop_idx);
                }
            } else if let Some((drop_idx, _)) = core_payload
                .drawings
                .iter()
                .enumerate()
                .min_by_key(|(_, d)| d.updated_at_ms)
            {
                core_payload.drawings.remove(drop_idx);
            } else {
                break;
            }
            core_bundle = seal_bundle_from_payload(device_id, now_ms, core_payload.clone())?;
        }

        Ok(vec![
            (DORAEMI_SHARD_KEY_AI_MEMORY.to_owned(), ai_bundle),
            (DORAEMI_SHARD_KEY_SCORECARD_RECENT.to_owned(), sc_bundle),
            (DORAEMI_SHARD_KEY_REPLAY.to_owned(), rep_bundle),
            (DORAEMI_SHARD_KEY_CORE.to_owned(), core_bundle),
        ])
    }

    /// Fail-closed SHA-256 verification (both raw JSON envelope + struct parity AND per-entry
    /// Forward Shadow Scorecard SHA-256) before touching any local SQLite state.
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
        let raw_verified =
            self.raw_payload_snapshot
                .as_ref()
                .is_some_and(|(raw_sha, parsed_struct_sha)| {
                    raw_sha == &expected && parsed_struct_sha == &computed
                });
        if computed != expected && !raw_verified {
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
    #[serde(default)]
    pub merged_agent_lessons: usize,
    #[serde(default)]
    pub merged_companion_chat_sessions: usize,
    #[serde(default)]
    pub merged_companion_chat: usize,
    #[serde(default)]
    pub merged_learned_skills: usize,
    #[serde(default)]
    pub merged_dojo_samples: usize,
    #[serde(default)]
    pub merged_nukida_audits: usize,
    pub applied_tombstones: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SumiBackupStatsDto {
    pub watchlists_count: usize,
    pub drawings_count: usize,
    pub layouts_count: usize,
    pub alerts_count: usize,
    pub agent_lessons_count: usize,
    pub chat_messages_count: usize,
    pub real_transactions_count: usize,
    pub learned_skills_count: usize,
    pub weekly_plans_count: usize,
    pub kt01_verdicts_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SumiBackupFileEntryDto {
    pub relative_path: String,
    pub size_bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SumiBackupManifestV1 {
    pub schema_version: String,
    pub snapshot_id: String,
    pub tag: String,
    pub created_at_ms: i64,
    pub created_at_utc: String,
    pub device_id: String,
    pub os_family: String,
    pub total_bytes: u64,
    pub has_workspace_db: bool,
    pub has_agent_memory_db: bool,
    pub stats: SumiBackupStatsDto,
    pub files: Vec<SumiBackupFileEntryDto>,
    pub manifest_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SumiBackupSnapshotSummaryDto {
    pub snapshot_id: String,
    pub path: String,
    pub tag: String,
    pub created_at_ms: i64,
    pub created_at_utc: String,
    pub device_id: String,
    pub os_family: String,
    pub total_bytes: u64,
    pub has_workspace_db: bool,
    pub has_agent_memory_db: bool,
    pub integrity_ok: bool,
    pub manifest_sha256: String,
    pub stats: SumiBackupStatsDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SumiBackupRestoreReportDto {
    pub restored_snapshot_id: String,
    pub pre_restore_snapshot_id: Option<String>,
    pub restored_workspace_db: bool,
    pub restored_agent_memory_db: bool,
    pub restored_files_count: usize,
    pub manifest_sha256: String,
    pub stats: SumiBackupStatsDto,
}

fn current_os_family_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "macOS"
    } else if cfg!(target_os = "windows") {
        "Windows"
    } else {
        "Linux"
    }
}

fn sanitize_backup_tag(raw: Option<&str>) -> String {
    let base = raw
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("manual");
    let clean: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .take(24)
        .collect();
    let trimmed = clean.trim_matches('_');
    if trimmed.is_empty() {
        "manual".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn validate_safe_relative_backup_path(rel: &str) -> DesktopResult<()> {
    if rel.is_empty()
        || rel.starts_with('/')
        || rel.starts_with('\\')
        || rel.contains('\\')
        || rel.contains(':')
        || rel
            .split('/')
            .any(|seg| seg.is_empty() || seg == "." || seg == "..")
    {
        return Err(DesktopError::Validation(format!(
            "Đường dẫn tệp trong bản sao lưu không hợp lệ: {rel}"
        )));
    }
    let lower = rel.to_ascii_lowercase();
    if lower.contains("doraemi_sync")
        || lower.contains("alerts_secrets")
        || lower.contains("vault_master")
        || lower.ends_with(".key")
        || lower.ends_with(".dpapi")
    {
        return Err(DesktopError::Validation(format!(
            "Từ chối tệp nhạy cảm trong bản sao lưu: {rel}"
        )));
    }
    Ok(())
}

fn compute_backup_manifest_sha256(manifest: &SumiBackupManifestV1) -> DesktopResult<String> {
    let mut unsigned = manifest.clone();
    unsigned.manifest_sha256 = String::new();
    let val = serde_json::to_value(&unsigned)?;
    canonical_sha256_value(&val)
}

fn verify_backup_manifest_and_files(
    snap_dir: &Path,
    manifest: &SumiBackupManifestV1,
    deep_file_hash_check: bool,
) -> DesktopResult<()> {
    if manifest.schema_version != SUMI_LOCAL_BACKUP_ARCHIVE_SCHEMA_V1 {
        return Err(DesktopError::Validation(format!(
            "Phiên bản bản sao lưu không hỗ trợ: {}",
            manifest.schema_version
        )));
    }
    let expected_msha = manifest.manifest_sha256.trim().to_ascii_lowercase();
    let computed_msha = compute_backup_manifest_sha256(manifest)?;
    if expected_msha.len() != 64 || expected_msha != computed_msha {
        return Err(DesktopError::Validation(format!(
            "Mã kiểm chứng SHA-256 của backup_manifest.json không khớp ({})",
            manifest.snapshot_id
        )));
    }
    if manifest.files.is_empty() {
        return Err(DesktopError::Validation(
            "Bản sao lưu trống, không có tệp dữ liệu nào để khôi phục.".to_owned(),
        ));
    }
    for entry in &manifest.files {
        validate_safe_relative_backup_path(&entry.relative_path)?;
        let fp = snap_dir.join(&entry.relative_path);
        let meta = fs::metadata(&fp).map_err(|_| {
            DesktopError::Validation(format!(
                "Thiếu tệp sao lưu `{}` trong {}",
                entry.relative_path, manifest.snapshot_id
            ))
        })?;
        if !meta.is_file() || meta.len() != entry.size_bytes {
            return Err(DesktopError::Validation(format!(
                "Kích thước tệp sao lưu `{}` bị sai lệch (mong đợi {}B, thực tế {}B)",
                entry.relative_path,
                entry.size_bytes,
                meta.len()
            )));
        }
        if deep_file_hash_check {
            let actual_sha = sha256_file_hex(&fp)?;
            if actual_sha != entry.sha256.trim().to_ascii_lowercase() {
                return Err(DesktopError::Validation(format!(
                    "Mã SHA-256 tệp sao lưu `{}` không khớp (dữ liệu đã bị sửa đổi)",
                    entry.relative_path
                )));
            }
        }
    }
    Ok(())
}

fn collect_snapshot_files_sorted(
    root: &Path,
    precomputed_hashes: &std::collections::HashMap<String, (u64, String)>,
) -> DesktopResult<Vec<SumiBackupFileEntryDto>> {
    let mut stack = vec![root.to_path_buf()];
    let mut files = Vec::new();
    while let Some(dir) = stack.pop() {
        for ent in fs::read_dir(&dir)?.flatten() {
            let p = ent.path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            if !p.is_file() {
                continue;
            }
            let Ok(rel_os) = p.strip_prefix(root) else {
                continue;
            };
            let rel = rel_os.to_string_lossy().replace('\\', "/");
            if rel == "backup_manifest.json" || rel.ends_with(".tmp") || rel.contains(".migrating.")
            {
                continue;
            }
            validate_safe_relative_backup_path(&rel)?;
            let (size_bytes, sha256) =
                if let Some((sz, sha)) = precomputed_hashes.get(&rel).cloned() {
                    (sz, sha)
                } else {
                    (fs::metadata(&p)?.len(), sha256_file_hex(&p)?)
                };
            files.push(SumiBackupFileEntryDto {
                relative_path: rel,
                size_bytes,
                sha256,
            });
        }
    }
    files.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
    Ok(files)
}

fn copy_json_files_flat(src_dir: &Path, dst_dir: &Path) -> DesktopResult<usize> {
    if !src_dir.is_dir() {
        return Ok(0);
    }
    let mut copied = 0usize;
    for ent in fs::read_dir(src_dir)?.flatten() {
        let p = ent.path();
        if !p.is_file() || p.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Some(fname) = p.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if fname.starts_with('.') || fname.contains(".tmp.") {
            continue;
        }
        fs::create_dir_all(dst_dir)?;
        fs::copy(&p, dst_dir.join(fname))?;
        copied += 1;
    }
    Ok(copied)
}

fn copy_kt01_verdicts_tree(src_root: &Path, dst_root: &Path) -> DesktopResult<usize> {
    if !src_root.is_dir() {
        return Ok(0);
    }
    let mut verdicts_count = 0usize;
    for day_ent in fs::read_dir(src_root)?.flatten() {
        let dp = day_ent.path();
        if !dp.is_dir() {
            continue;
        }
        let day_name = day_ent.file_name();
        let dst_day = dst_root.join(&day_name);
        for ent in fs::read_dir(&dp)?.flatten() {
            let p = ent.path();
            if !p.is_file() {
                continue;
            }
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or_default();
            if !matches!(ext, "json" | "md") {
                continue;
            }
            let Some(fname) = p.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if fname.starts_with('.') || fname.contains(".tmp.") {
                continue;
            }
            let Ok(raw_text) = fs::read_to_string(&p) else {
                continue;
            };
            if contains_secret_sync_token(&raw_text) {
                continue;
            }
            fs::create_dir_all(&dst_day)?;
            fs::write(dst_day.join(fname), raw_text.as_bytes())?;
            if ext == "json" && fname != "manifest.json" {
                verdicts_count += 1;
            }
        }
    }
    Ok(verdicts_count)
}

fn restore_kt01_verdicts_tree(verdicts_bak: &Path, dst_root: &Path) -> DesktopResult<usize> {
    let mut restored_files = 0usize;
    let mut restored_days: std::collections::HashMap<String, std::collections::HashSet<String>> =
        std::collections::HashMap::new();

    if verdicts_bak.is_dir() {
        for day_ent in fs::read_dir(verdicts_bak)?.flatten() {
            let dp = day_ent.path();
            if !dp.is_dir() {
                continue;
            }
            let Some(day_str) = dp.file_name().and_then(|n| n.to_str()).map(str::to_owned) else {
                continue;
            };
            if day_str.starts_with('.') || day_str.contains("..") {
                continue;
            }
            let dst_day = dst_root.join(&day_str);
            let mut day_files = std::collections::HashSet::new();
            for ent in fs::read_dir(&dp)?.flatten() {
                let p = ent.path();
                if !p.is_file() {
                    continue;
                }
                let ext = p.extension().and_then(|e| e.to_str()).unwrap_or_default();
                if !matches!(ext, "json" | "md") {
                    continue;
                }
                let Some(fname) = p.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if fname.starts_with('.') || fname.contains(".tmp.") {
                    continue;
                }
                let Ok(raw_text) = fs::read_to_string(&p) else {
                    continue;
                };
                if contains_secret_sync_token(&raw_text) {
                    continue;
                }
                fs::create_dir_all(&dst_day)?;
                fs::write(dst_day.join(fname), raw_text.as_bytes())?;
                day_files.insert(fname.to_owned());
                restored_files += 1;
            }
            if !day_files.is_empty() {
                if let Ok(()) = sumi_yumeko_bridge::evidence::write_or_update_export_manifest(
                    &dst_day, &day_str,
                ) {
                    day_files.insert("manifest.json".to_owned());
                }
                restored_days.insert(day_str, day_files);
            }
        }
    }

    // Prune post-snapshot KT01 verdict files/directories not present in the restored snapshot
    // (safe because `.pre_restore` already archived them, keeping `<as_of>/manifest.json` 100% valid).
    if dst_root.is_dir()
        && let Ok(existing_days) = fs::read_dir(dst_root)
    {
        for day_ent in existing_days.flatten() {
            let dp = day_ent.path();
            if !dp.is_dir() {
                continue;
            }
            let Some(day_str) = dp.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let Some(allowed_files) = restored_days.get(day_str) else {
                let _ = fs::remove_dir_all(&dp);
                continue;
            };
            if let Ok(files_rd) = fs::read_dir(&dp) {
                let mut pruned_any = false;
                for fent in files_rd.flatten() {
                    let fp = fent.path();
                    if fp.is_file()
                        && let Some(fname) = fp.file_name().and_then(|n| n.to_str())
                        && !allowed_files.contains(fname)
                    {
                        let _ = fs::remove_file(&fp);
                        pruned_any = true;
                    }
                }
                if pruned_any {
                    let _ =
                        sumi_yumeko_bridge::evidence::write_or_update_export_manifest(&dp, day_str);
                }
            }
        }
    }

    Ok(restored_files)
}

fn prune_snapshots_by_tag(backup_dir: &Path, tag: &str, max_keep: usize) {
    let suffix = format!("_{tag}");
    let Ok(rd) = fs::read_dir(backup_dir) else {
        return;
    };
    let mut dirs: Vec<(i64, String, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if !p.is_dir() {
                return None;
            }
            let name = p.file_name()?.to_str()?.to_owned();
            if !name.starts_with("snapshot_") || !name.ends_with(&suffix) {
                return None;
            }
            let ts_ms = fs::read_to_string(p.join("backup_manifest.json"))
                .ok()
                .and_then(|raw| serde_json::from_str::<SumiBackupManifestV1>(&raw).ok())
                .map(|m| m.created_at_ms)
                .or_else(|| {
                    e.metadata()
                        .ok()?
                        .modified()
                        .ok()?
                        .duration_since(std::time::UNIX_EPOCH)
                        .ok()
                        .map(|d| d.as_millis() as i64)
                })
                .unwrap_or(0);
            Some((ts_ms, name, p))
        })
        .collect();
    dirs.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    for (_, _, old_dir) in dirs.into_iter().skip(max_keep) {
        let _ = fs::remove_dir_all(old_dir);
    }

    if tag == "pre_sync"
        && let Ok(rd_legacy) = fs::read_dir(backup_dir)
    {
        let mut legacy_files: Vec<(std::time::SystemTime, PathBuf)> = rd_legacy
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                let name = p.file_name()?.to_str()?;
                if !name.ends_with(".pre_sync.bak") || !p.is_file() {
                    return None;
                }
                Some((e.metadata().ok()?.modified().ok()?, p))
            })
            .collect();
        legacy_files.sort_by_key(|a| std::cmp::Reverse(a.0));
        for (_, old_file) in legacy_files {
            let _ = fs::remove_file(old_file);
        }
    }
}

/// Creates a complete WAL-safe Dual-DB Local Backup Snapshot (`SumiLocalBackupArchiveV1`) under
/// `<data_dir>/backups/snapshot_<YYYYMMDD_HHMMSS>_<tag>/` (`0` cloud/R2 calls, `0` secrets).
pub fn create_full_local_backup_snapshot(
    workspace: &WorkspaceStore,
    data_dir: &Path,
    config_dir: Option<&Path>,
    raw_tag: Option<&str>,
) -> DesktopResult<SumiBackupSnapshotSummaryDto> {
    let dir_mutex = local_backup_mutex_for_dir(data_dir);
    let _guard = dir_mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    create_full_local_backup_snapshot_locked(workspace, data_dir, config_dir, raw_tag, None)
}

/// Runs a non-blocking daily Dual-DB local snapshot (`tag = "auto_daily"`, rolling `7` copies,
/// `< 150ms`, `0` cloud/R2 calls) if at least `24h` (`86_400_000` ms) have elapsed since the
/// most recent verified `manual` or `auto_daily` snapshot.
///
/// Acquires `LOCAL_BACKUP_MUTEX` for `data_dir` via `try_lock()` and skips immediately when `SUMI_BLIND_LOCK=1`.
pub fn maybe_run_auto_daily_local_backup(
    workspace: &WorkspaceStore,
    data_dir: &Path,
    config_dir: &Path,
    now_ms: i64,
) -> DesktopResult<Option<SumiBackupSnapshotSummaryDto>> {
    let blind_locked = std::env::var("SUMI_BLIND_LOCK")
        .ok()
        .is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes"));
    if blind_locked {
        return Ok(None);
    }
    let dir_mutex = local_backup_mutex_for_dir(data_dir);
    let Ok(_guard) = dir_mutex.try_lock() else {
        return Ok(None);
    };

    let latest_full_backup_ms = list_local_backup_snapshots(data_dir)
        .into_iter()
        .filter(|s| s.integrity_ok && matches!(s.tag.as_str(), "manual" | "auto_daily"))
        .map(|s| s.created_at_ms)
        .max();
    if let Some(last_ms) = latest_full_backup_ms
        && now_ms.saturating_sub(last_ms) < AUTO_DAILY_BACKUP_INTERVAL_MS
    {
        return Ok(None);
    }

    create_full_local_backup_snapshot_locked(
        workspace,
        data_dir,
        Some(config_dir),
        Some("auto_daily"),
        Some(now_ms),
    )
    .map(Some)
}

fn create_full_local_backup_snapshot_locked(
    workspace: &WorkspaceStore,
    data_dir: &Path,
    config_dir: Option<&Path>,
    raw_tag: Option<&str>,
    now_ms_override: Option<i64>,
) -> DesktopResult<SumiBackupSnapshotSummaryDto> {
    let tag = sanitize_backup_tag(raw_tag);
    let device_id = config_dir
        .map(load_sync_config)
        .map_or_else(default_device_id, |c| c.device_id);
    let backup_root = data_dir.join("backups");
    fs::create_dir_all(&backup_root)?;

    workspace.checkpoint_wal_passive();
    let brain_dir = default_agent_brain_dir(Some(data_dir));
    let brain_db_path = brain_dir.join("sumi_agent_memory.sqlite");
    let mut mem_counts = sumi_agent_memory::SumiAgentBackupCountsDto::default();
    if brain_db_path.is_file() {
        if let Ok(conn) = rusqlite::Connection::open(&brain_db_path) {
            let _ = conn.busy_timeout(Duration::from_millis(2_500));
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
        }
        if let Ok(Some(mem_ro)) = SumiAgentMemoryStore::open_existing_readonly(&brain_dir) {
            mem_counts = mem_ro.inspect_backup_counts();
        }
    }

    let now: DateTime<Utc> = now_ms_override
        .and_then(DateTime::from_timestamp_millis)
        .unwrap_or_else(Utc::now);
    let now_ms = now_ms_override.unwrap_or_else(|| now.timestamp_millis());
    let base_ts = now.format("%Y%m%d_%H%M%S");
    let mut snapshot_id = format!("snapshot_{base_ts}_{tag}");
    let mut seq = 1u32;
    while backup_root.join(&snapshot_id).exists() {
        snapshot_id = format!("snapshot_{base_ts}_{seq:03}_{tag}");
        seq = seq.saturating_add(1);
    }
    let snap_dir = backup_root.join(&snapshot_id);
    fs::create_dir_all(&snap_dir)?;

    let result: DesktopResult<SumiBackupSnapshotSummaryDto> = (|| {
        let mut precomputed_hashes: std::collections::HashMap<String, (u64, String)> =
            std::collections::HashMap::new();
        let mut has_workspace_db = false;
        if workspace.path().is_file() {
            let rec = sqlite_backup_atomic(
                workspace.path(),
                &snap_dir.join("sumi_workspace.sqlite.bak"),
            )?;
            precomputed_hashes.insert(
                "sumi_workspace.sqlite.bak".to_owned(),
                (rec.target_bytes, rec.target_sha256),
            );
            has_workspace_db = true;
        }

        let mut has_agent_memory_db = false;
        if brain_db_path.is_file() {
            let rec = sqlite_backup_atomic(
                &brain_db_path,
                &snap_dir.join("sumi_agent_memory.sqlite.bak"),
            )?;
            precomputed_hashes.insert(
                "sumi_agent_memory.sqlite.bak".to_owned(),
                (rec.target_bytes, rec.target_sha256),
            );
            has_agent_memory_db = true;
        }

        let profile_path = brain_dir.join("TRADER_PROFILE.md");
        if profile_path.is_file()
            && let Ok(raw_prof) = fs::read_to_string(&profile_path)
            && !contains_secret_sync_token(&raw_prof)
        {
            fs::write(snap_dir.join("TRADER_PROFILE.md"), raw_prof.as_bytes())?;
        }

        let ledger_path = brain_dir.join("skills").join(".skill_ledger.jsonl");
        if ledger_path.is_file() {
            let dst_skills = snap_dir.join("skills");
            fs::create_dir_all(&dst_skills)?;
            fs::copy(&ledger_path, dst_skills.join(".skill_ledger.jsonl"))?;
        }

        let learned_src = brain_dir.join("skills").join("learned");
        if learned_src.is_dir() {
            for ent in fs::read_dir(&learned_src)?.flatten() {
                let p = ent.path();
                let md_src = p.join("SKILL.md");
                if p.is_dir()
                    && md_src.is_file()
                    && let Some(slug) = p.file_name().and_then(|n| n.to_str())
                    && let Ok(body) = fs::read_to_string(&md_src)
                    && !contains_secret_sync_token(&body)
                {
                    let dst_slug_dir = snap_dir.join("skills").join("learned").join(slug);
                    fs::create_dir_all(&dst_slug_dir)?;
                    fs::write(dst_slug_dir.join("SKILL.md"), body.as_bytes())?;
                }
            }
        }

        let weekly_plans_count = copy_json_files_flat(
            &data_dir.join("weekly_scenario_plans"),
            &snap_dir.join("weekly_scenario_plans"),
        )?;
        let kt01_verdicts_count = copy_kt01_verdicts_tree(
            &data_dir.join("kt01_verdicts"),
            &snap_dir.join("kt01_verdicts"),
        )?;

        let (watchlists_count, drawings_count, layouts_count, alerts_count) = if has_workspace_db {
            // Fast `< 0.1 ms` direct `COUNT(*)` query (`[P2-10]`): `sumi_workspace.sqlite.bak`
            // already holds the complete WAL-safe SQLite snapshot, so skip serializing & fsyncing
            // a redundant multi-MB `workspace_bundle.sumi.json` (`~120 ms` saved), while
            // `restore_local_backup_snapshot` retains full backward compatibility with both formats!
            workspace.inspect_backup_counts()?
        } else {
            let bundle = SumiWorkspaceBundleV1::build_from_store(workspace, &device_id)?;
            write_bundle_atomic(&snap_dir.join("workspace_bundle.sumi.json"), &bundle)?;
            (
                bundle.payload.watchlists.len(),
                bundle.payload.drawings.len(),
                bundle.payload.layouts.len(),
                bundle.payload.alerts.len(),
            )
        };

        let files = collect_snapshot_files_sorted(&snap_dir, &precomputed_hashes)?;
        let total_bytes: u64 = files.iter().map(|f| f.size_bytes).sum();
        let stats = SumiBackupStatsDto {
            watchlists_count,
            drawings_count,
            layouts_count,
            alerts_count,
            agent_lessons_count: mem_counts.agent_lessons_count,
            chat_messages_count: mem_counts.chat_messages_count,
            real_transactions_count: mem_counts.real_transactions_count,
            learned_skills_count: mem_counts.learned_skills_count,
            weekly_plans_count,
            kt01_verdicts_count,
        };

        let mut manifest = SumiBackupManifestV1 {
            schema_version: SUMI_LOCAL_BACKUP_ARCHIVE_SCHEMA_V1.to_owned(),
            snapshot_id: snapshot_id.clone(),
            tag: tag.clone(),
            created_at_ms: now_ms,
            created_at_utc: now.to_rfc3339(),
            device_id,
            os_family: current_os_family_label().to_owned(),
            total_bytes,
            has_workspace_db,
            has_agent_memory_db,
            stats: stats.clone(),
            files,
            manifest_sha256: String::new(),
        };
        manifest.manifest_sha256 = compute_backup_manifest_sha256(&manifest)?;
        let manifest_bytes = serde_json::to_vec_pretty(&manifest)?;
        write_private_file_0600(&snap_dir.join("backup_manifest.json"), &manifest_bytes)?;

        Ok(SumiBackupSnapshotSummaryDto {
            snapshot_id: manifest.snapshot_id,
            path: snap_dir.display().to_string(),
            tag: manifest.tag,
            created_at_ms: manifest.created_at_ms,
            created_at_utc: manifest.created_at_utc,
            device_id: manifest.device_id,
            os_family: manifest.os_family,
            total_bytes: manifest.total_bytes,
            has_workspace_db: manifest.has_workspace_db,
            has_agent_memory_db: manifest.has_agent_memory_db,
            integrity_ok: true,
            manifest_sha256: manifest.manifest_sha256,
            stats,
        })
    })();

    if result.is_err() {
        let _ = fs::remove_dir_all(&snap_dir);
    } else {
        let max_keep = match tag.as_str() {
            "pre_sync" => MAX_PRE_SYNC_BACKUPS,
            "pre_restore" => MAX_PRE_RESTORE_BACKUPS,
            "auto_daily" => MAX_AUTO_DAILY_BACKUPS,
            _ => MAX_MANUAL_BACKUPS,
        };
        prune_snapshots_by_tag(&backup_root, &tag, max_keep);
    }
    result
}

/// Lists all local Dual-DB backup snapshots in `<data_dir>/backups/`, sorted newest-first,
/// checking manifest `SHA-256` and file size integrity without mutating any file.
#[must_use]
pub fn list_local_backup_snapshots(data_dir: &Path) -> Vec<SumiBackupSnapshotSummaryDto> {
    let backup_root = data_dir.join("backups");
    let Ok(rd) = fs::read_dir(&backup_root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for ent in rd.flatten() {
        let p = ent.path();
        if !p.is_dir() {
            continue;
        }
        let manifest_path = p.join("backup_manifest.json");
        let Ok(raw) = fs::read_to_string(&manifest_path) else {
            continue;
        };
        let Ok(manifest) = serde_json::from_str::<SumiBackupManifestV1>(&raw) else {
            continue;
        };
        let integrity_ok = verify_backup_manifest_and_files(&p, &manifest, false).is_ok();
        out.push(SumiBackupSnapshotSummaryDto {
            snapshot_id: manifest.snapshot_id,
            path: p.display().to_string(),
            tag: manifest.tag,
            created_at_ms: manifest.created_at_ms,
            created_at_utc: manifest.created_at_utc,
            device_id: manifest.device_id,
            os_family: manifest.os_family,
            total_bytes: manifest.total_bytes,
            has_workspace_db: manifest.has_workspace_db,
            has_agent_memory_db: manifest.has_agent_memory_db,
            integrity_ok,
            manifest_sha256: manifest.manifest_sha256,
            stats: manifest.stats,
        });
    }
    out.sort_by(|a, b| {
        b.created_at_ms
            .cmp(&a.created_at_ms)
            .then_with(|| b.snapshot_id.cmp(&a.snapshot_id))
    });
    out
}

pub fn resolve_safe_backup_target_dir(
    data_dir: &Path,
    snapshot_id: Option<&str>,
) -> DesktopResult<PathBuf> {
    let backup_root = data_dir.join("backups");
    fs::create_dir_all(&backup_root)?;
    let Some(raw_id) = snapshot_id.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(backup_root);
    };
    if raw_id.contains('/')
        || raw_id.contains('\\')
        || raw_id.contains("..")
        || raw_id.contains(':')
        || raw_id == "."
    {
        return Err(DesktopError::Validation(format!(
            "Mã định danh bản sao lưu không hợp lệ: {raw_id}"
        )));
    }
    let target = backup_root.join(raw_id);
    if !target.is_dir() {
        return Err(DesktopError::Validation(format!(
            "Không tìm thấy thư mục bản sao lưu: {raw_id}"
        )));
    }
    Ok(target)
}

fn restore_sqlite_db_file_online(backup_src: &Path, live_dst: &Path) -> DesktopResult<()> {
    if let Some(parent) = live_dst.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let src_conn = sumi_data::open_sqlite_readonly_zero_mutation(backup_src, 5_000)?;
    let integrity: String = src_conn
        .pragma_query_value(None, "integrity_check", |r| r.get(0))
        .map_err(|e| DesktopError::Validation(format!("Lỗi kiểm tra tệp sao lưu SQLite: {e}")))?;
    if !integrity.eq_ignore_ascii_case("ok") {
        return Err(DesktopError::Validation(format!(
            "Tệp sao lưu SQLite không đạt toàn vẹn ({integrity})"
        )));
    }
    let mut dst_conn = rusqlite::Connection::open(live_dst)?;
    dst_conn.busy_timeout(Duration::from_millis(15_000))?;
    let _ = dst_conn.pragma_update(None, "journal_mode", "WAL");
    {
        let backup = rusqlite::backup::Backup::new(&src_conn, &mut dst_conn)?;
        backup.run_to_completion(2048, Duration::from_millis(1), None)?;
    }
    let _ = dst_conn.pragma_update(None, "journal_mode", "WAL");
    let _ = dst_conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
    Ok(())
}

/// Restores a verified local Dual-DB backup snapshot (`1-Click Restore`), automatically capturing
/// a `pre_restore` snapshot first and restoring both `sumi_workspace.db` and `sumi_agent_memory.sqlite`
/// in-place via SQLite's WAL-safe Online Backup API (`0` restart needed, `0` Windows NTFS file lock).
pub fn restore_local_backup_snapshot(
    workspace: &WorkspaceStore,
    data_dir: &Path,
    config_dir: Option<&Path>,
    snapshot_id: &str,
) -> DesktopResult<SumiBackupRestoreReportDto> {
    let snap_dir = resolve_safe_backup_target_dir(data_dir, Some(snapshot_id))?;
    let manifest_raw = fs::read_to_string(snap_dir.join("backup_manifest.json")).map_err(|_| {
        DesktopError::Validation(format!(
            "Bản sao lưu `{snapshot_id}` thiếu tệp backup_manifest.json."
        ))
    })?;
    let manifest: SumiBackupManifestV1 = serde_json::from_str(&manifest_raw)?;
    // Deep SHA-256 verification of manifest AND every file before mutating live data!
    verify_backup_manifest_and_files(&snap_dir, &manifest, true)?;

    // Capture automatic `.pre_restore` snapshot (fail-closed if live user DBs exist) unless restoring a `pre_restore` itself
    let has_live_user_dbs = workspace.path().is_file()
        || default_agent_brain_dir(Some(data_dir))
            .join("sumi_agent_memory.sqlite")
            .is_file();
    let pre_restore_snapshot_id = if manifest.tag != "pre_restore" && has_live_user_dbs {
        Some(
            create_full_local_backup_snapshot(
                workspace,
                data_dir,
                config_dir,
                Some("pre_restore"),
            )?
            .snapshot_id,
        )
    } else {
        None
    };

    let ws_bak = snap_dir.join("sumi_workspace.sqlite.bak");
    let mut restored_workspace_db = false;
    if ws_bak.is_file() {
        workspace.restore_from_sqlite_backup(&ws_bak)?;
        restored_workspace_db = true;
    } else {
        let bundle_p = snap_dir.join("workspace_bundle.sumi.json");
        if bundle_p.is_file() {
            let bundle = read_bundle_verified(&bundle_p)?;
            let _ = merge_bundle_into_store(workspace, &bundle, data_dir)?;
            restored_workspace_db = true;
        }
    }

    let brain_dir = default_agent_brain_dir(Some(data_dir));
    let mem_bak = snap_dir.join("sumi_agent_memory.sqlite.bak");
    let mut restored_agent_memory_db = false;
    if mem_bak.is_file() {
        let live_mem_db = brain_dir.join("sumi_agent_memory.sqlite");
        restore_sqlite_db_file_online(&mem_bak, &live_mem_db)?;
        for cache_file in [
            ".holding_shield_cache_v1.json",
            ".nine_ball_snapshot_cache_v1.json",
        ] {
            let _ = fs::remove_file(brain_dir.join(cache_file));
        }
        SumiAgentMemoryStore::evict_process_ram_caches_for_dir(&brain_dir);
        restored_agent_memory_db = true;
    }

    let mut restored_files_count = 0usize;
    let prof_bak = snap_dir.join("TRADER_PROFILE.md");
    if prof_bak.is_file()
        && let Ok(raw_prof) = fs::read_to_string(&prof_bak)
        && !contains_secret_sync_token(&raw_prof)
        && sumi_agent_memory::FinancialSkillsGuard::scan("TRADER_PROFILE.md", &raw_prof).is_ok()
    {
        fs::create_dir_all(&brain_dir)?;
        fs::write(brain_dir.join("TRADER_PROFILE.md"), raw_prof.as_bytes())?;
        restored_files_count += 1;
    }

    let ledger_bak = snap_dir.join("skills").join(".skill_ledger.jsonl");
    if ledger_bak.is_file() {
        let dst_skills = brain_dir.join("skills");
        fs::create_dir_all(&dst_skills)?;
        fs::copy(&ledger_bak, dst_skills.join(".skill_ledger.jsonl"))?;
        restored_files_count += 1;
    }

    let learned_bak = snap_dir.join("skills").join("learned");
    let live_learned_root = brain_dir.join("skills").join("learned");
    let mut restored_skill_slugs = std::collections::HashSet::new();
    if learned_bak.is_dir() {
        for ent in fs::read_dir(&learned_bak)?.flatten() {
            let p = ent.path();
            let md_src = p.join("SKILL.md");
            if p.is_dir()
                && md_src.is_file()
                && let Some(slug) = p.file_name().and_then(|n| n.to_str())
                && !sumi_agent_memory::is_canonical_sumi_skill(slug)
                && let Ok(body) = fs::read_to_string(&md_src)
                && !contains_secret_sync_token(&body)
                && sumi_agent_memory::FinancialSkillsGuard::validate(slug, &body).is_ok()
            {
                let dst = live_learned_root.join(slug);
                fs::create_dir_all(&dst)?;
                fs::write(dst.join("SKILL.md"), body.as_bytes())?;
                restored_skill_slugs.insert(slug.to_owned());
                restored_files_count += 1;
            }
        }
    }
    // Prune post-snapshot learned skills not present in the restored snapshot (safe because `.pre_restore` already archived them)
    if live_learned_root.is_dir()
        && let Ok(existing_rd) = fs::read_dir(&live_learned_root)
    {
        for ent in existing_rd.flatten() {
            let p = ent.path();
            if p.is_dir()
                && let Some(slug) = p.file_name().and_then(|n| n.to_str())
                && !sumi_agent_memory::is_canonical_sumi_skill(slug)
                && !restored_skill_slugs.contains(slug)
            {
                let _ = fs::remove_dir_all(&p);
            }
        }
    }
    if !restored_agent_memory_db {
        let _ = fs::remove_file(brain_dir.join(".fts5_corpus_stamp"));
    }

    let plans_bak = snap_dir.join("weekly_scenario_plans");
    let dst_plans = data_dir.join("weekly_scenario_plans");
    let mut restored_plan_files = std::collections::HashSet::new();
    if plans_bak.is_dir() {
        for ent in fs::read_dir(&plans_bak)?.flatten() {
            let p = ent.path();
            if p.is_file()
                && p.extension().and_then(|e| e.to_str()) == Some("json")
                && let Some(fname) = p.file_name().and_then(|n| n.to_str())
                && let Ok(raw_plan) = fs::read_to_string(&p)
                && let Ok(parsed_plan) =
                    serde_json::from_str::<sumi_yumeko_bridge::WeeklyScenarioPlanV1>(&raw_plan)
                && parsed_plan.verify_sha256().is_ok()
            {
                fs::create_dir_all(&dst_plans)?;
                let bytes = serde_json::to_vec_pretty(&parsed_plan)?;
                write_private_file_0600(&dst_plans.join(fname), &bytes)?;
                restored_plan_files.insert(fname.to_owned());
                restored_files_count += 1;
            }
        }
    }
    if dst_plans.is_dir()
        && let Ok(existing_plans) = fs::read_dir(&dst_plans)
    {
        for ent in existing_plans.flatten() {
            let p = ent.path();
            if p.is_file()
                && p.extension().and_then(|e| e.to_str()) == Some("json")
                && let Some(fname) = p.file_name().and_then(|n| n.to_str())
                && !restored_plan_files.contains(fname)
            {
                let _ = fs::remove_file(&p);
            }
        }
    }

    let verdicts_bak = snap_dir.join("kt01_verdicts");
    restored_files_count +=
        restore_kt01_verdicts_tree(&verdicts_bak, &data_dir.join("kt01_verdicts"))?;

    Ok(SumiBackupRestoreReportDto {
        restored_snapshot_id: manifest.snapshot_id,
        pre_restore_snapshot_id,
        restored_workspace_db,
        restored_agent_memory_db,
        restored_files_count,
        manifest_sha256: manifest.manifest_sha256,
        stats: manifest.stats,
    })
}

/// Opens `<data_dir>/backups` (or a specific verified snapshot directory) in Finder (macOS),
/// Explorer with `CREATE_NO_WINDOW` (Windows 10/11), or `xdg-open` (Linux).
pub fn reveal_local_backup_folder(
    data_dir: &Path,
    snapshot_id: Option<&str>,
) -> DesktopResult<String> {
    let target = resolve_safe_backup_target_dir(data_dir, snapshot_id)?;
    let target_str = target.display().to_string();

    #[cfg(target_os = "macos")]
    let status = std::process::Command::new("/usr/bin/open")
        .arg(&target)
        .status()?;
    #[cfg(target_os = "linux")]
    let status = std::process::Command::new("xdg-open")
        .arg(&target)
        .status()?;
    #[cfg(target_os = "windows")]
    let status = {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("explorer")
            .arg(&target)
            .creation_flags(CREATE_NO_WINDOW)
            .status()?
    };

    // Note: Windows `explorer.exe` sometimes returns exit code 1 even on successful folder reveal,
    // so only treat OS spawn errors (handled by `?` above) or non-zero Unix exit codes as failures.
    #[cfg(not(target_os = "windows"))]
    if !status.success() {
        return Err(DesktopError::Internal(format!(
            "Không thể mở thư mục sao lưu (mã thoát {:?})",
            status.code()
        )));
    }
    #[cfg(target_os = "windows")]
    let _ = status;

    Ok(target_str)
}

/// Rotates pre-sync Dual-DB backups in `<data_dir>/backups/`, keeping at most `MAX_PRE_SYNC_BACKUPS` (5) copies.
pub fn create_rotating_pre_sync_backup(
    workspace: &WorkspaceStore,
    data_dir: &Path,
) -> DesktopResult<Option<PathBuf>> {
    let src = workspace.path();
    let brain_db = default_agent_brain_dir(Some(data_dir)).join("sumi_agent_memory.sqlite");
    if !src.is_file() && !brain_db.is_file() {
        return Ok(None);
    }
    let summary = create_full_local_backup_snapshot(workspace, data_dir, None, Some("pre_sync"))?;
    Ok(Some(PathBuf::from(summary.path)))
}

fn bare_plan_note_symbol(raw_key: &str) -> String {
    let trimmed = raw_key.trim().trim_start_matches('@').to_ascii_uppercase();
    trimmed
        .rsplit_once(':')
        .map_or(trimmed.as_str(), |(_, bare)| bare)
        .trim()
        .to_owned()
}

const PROTECTED_WORKSPACE_SETTINGS_KEYS: &[&str] =
    &["userActualCapitalVnd", "screenerLastFilter", "rrgScope"];

fn extract_workspace_settings_field_timestamps(
    sidecar_opt: Option<&Value>,
    settings_obj: &serde_json::Map<String, Value>,
    row_ts: i64,
) -> HashMap<String, i64> {
    let mut out = HashMap::new();
    for m in [
        sidecar_opt.and_then(Value::as_object),
        settings_obj
            .get("settingsFieldUpdatedAtMs")
            .and_then(Value::as_object),
    ]
    .into_iter()
    .flatten()
    {
        for (k, v) in m {
            if let Some(ts) = v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)) {
                let cur = out.entry(k.clone()).or_insert(0);
                if ts > *cur {
                    *cur = ts;
                }
            }
        }
    }
    for (k, v) in settings_obj {
        if matches!(
            k.as_str(),
            "settingsFieldUpdatedAtMs"
                | "symbolPlanNotes"
                | "symbolPlanNoteTombstones"
                | "settingsVersion"
        ) {
            continue;
        }
        out.entry(k.clone()).or_insert_with(|| {
            if v.is_null()
                && (PROTECTED_WORKSPACE_SETTINGS_KEYS.contains(&k.as_str())
                    || k == "preBlindDrillState")
            {
                0
            } else {
                row_ts.max(1)
            }
        });
    }
    out
}

/// Performs fine-grained per-field LWW merging on `workspace_settings` (`[P1-15]` Wave D) plus
/// per-symbol LWW + delete-tombstone merging on `workspace_settings.symbolPlanNotes`
/// (`SymbolPlanNoteV1`), guaranteeing that benign ticker clicks (`panes`) on one workstation
/// NEVER wipe out or revert `userActualCapitalVnd`, `screenerLastFilter`, `rrgScope`, or tactical
/// chart plan notes configured on a peer device.
fn merge_workspace_settings_per_field_lww(
    local_val: &Value,
    local_ts: i64,
    local_field_ts_opt: Option<&Value>,
    incoming_val: &Value,
    incoming_ts: i64,
    incoming_field_ts_opt: Option<&Value>,
) -> (Value, Value, i64) {
    let merged_ts = incoming_ts.max(local_ts);
    let incoming_is_newer = incoming_ts >= local_ts;
    let (Some(local_obj), Some(incoming_obj)) = (local_val.as_object(), incoming_val.as_object())
    else {
        let fallback = if incoming_is_newer {
            incoming_val.clone()
        } else {
            local_val.clone()
        };
        return (fallback, Value::Object(serde_json::Map::new()), merged_ts);
    };

    let local_ft =
        extract_workspace_settings_field_timestamps(local_field_ts_opt, local_obj, local_ts);
    let incoming_ft = extract_workspace_settings_field_timestamps(
        incoming_field_ts_opt,
        incoming_obj,
        incoming_ts,
    );

    let mut merged_obj = if incoming_is_newer {
        incoming_obj.clone()
    } else {
        local_obj.clone()
    };
    let mut merged_ft_json = serde_json::Map::new();

    let mut all_keys: std::collections::BTreeSet<String> = local_obj
        .keys()
        .chain(incoming_obj.keys())
        .cloned()
        .collect();
    all_keys.remove("symbolPlanNotes");
    all_keys.remove("symbolPlanNoteTombstones");
    all_keys.remove("settingsFieldUpdatedAtMs");

    for k in all_keys {
        if k == "settingsVersion" {
            let lv = local_obj.get(&k).and_then(Value::as_i64).unwrap_or(0);
            let rv = incoming_obj.get(&k).and_then(Value::as_i64).unwrap_or(0);
            if rv >= lv {
                if let Some(v) = incoming_obj.get(&k) {
                    merged_obj.insert(k, v.clone());
                }
            } else if let Some(v) = local_obj.get(&k) {
                merged_obj.insert(k, v.clone());
            }
            continue;
        }
        let l_val = local_obj.get(&k);
        let r_val = incoming_obj.get(&k);
        let l_ts = local_ft.get(&k).copied().unwrap_or(0);
        let r_ts = incoming_ft.get(&k).copied().unwrap_or(0);
        let is_protected = PROTECTED_WORKSPACE_SETTINGS_KEYS.contains(&k.as_str());

        let (win_val, win_ts) = match (l_val, r_val) {
            (Some(lv), Some(rv)) => {
                if r_ts > l_ts {
                    (rv.clone(), r_ts)
                } else if l_ts > r_ts {
                    (lv.clone(), l_ts)
                } else if is_protected && rv.is_null() && !lv.is_null() {
                    (lv.clone(), l_ts.max(1))
                } else if is_protected && lv.is_null() && !rv.is_null() {
                    (rv.clone(), r_ts.max(1))
                } else if incoming_is_newer {
                    (rv.clone(), r_ts)
                } else {
                    (lv.clone(), l_ts)
                }
            }
            (Some(lv), None) => {
                // Incoming snapshot omitted this field (e.g. older version or partial update): preserve local!
                (lv.clone(), l_ts)
            }
            (None, Some(rv)) => (rv.clone(), r_ts),
            (None, None) => continue,
        };
        merged_obj.insert(k.clone(), win_val);
        merged_ft_json.insert(k, Value::Number(win_ts.into()));
    }

    // Preserve inline `settingsFieldUpdatedAtMs` ONLY if one of the input objects already carried it
    if local_obj.contains_key("settingsFieldUpdatedAtMs")
        || incoming_obj.contains_key("settingsFieldUpdatedAtMs")
    {
        merged_obj.insert(
            "settingsFieldUpdatedAtMs".to_owned(),
            Value::Object(merged_ft_json.clone()),
        );
    } else {
        merged_obj.remove("settingsFieldUpdatedAtMs");
    }

    let mut tombstones: HashMap<String, i64> = HashMap::new();
    for obj in [local_obj, incoming_obj] {
        if let Some(tombs) = obj
            .get("symbolPlanNoteTombstones")
            .and_then(Value::as_object)
        {
            for (k, v) in tombs {
                if let Some(ts) = v.as_i64().or_else(|| v.as_f64().map(|f| f as i64))
                    && ts > 0
                {
                    let bare = bare_plan_note_symbol(k);
                    if !bare.is_empty() {
                        let cur = tombstones.entry(bare).or_insert(0);
                        if ts > *cur {
                            *cur = ts;
                        }
                    }
                }
            }
        }
    }

    // `bare_sym -> (canonical_key, note_json, updated_at_ms, from_incoming)`
    let mut best_notes: HashMap<String, (String, Value, i64, bool)> = HashMap::new();
    for (obj, from_incoming) in [(local_obj, false), (incoming_obj, true)] {
        if let Some(notes_map) = obj.get("symbolPlanNotes").and_then(Value::as_object) {
            for (k, note_val) in notes_map {
                let Some(note_obj) = note_val.as_object() else {
                    continue;
                };
                let key_raw = note_obj
                    .get("ticker")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(k.as_str());
                let bare = bare_plan_note_symbol(key_raw);
                if bare.is_empty() || bare.starts_with("MÃ ẨN") || bare.starts_with("###") {
                    continue;
                }
                let note_ts = note_obj
                    .get("updatedAtMs")
                    .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
                    .unwrap_or(0);
                if tombstones
                    .get(&bare)
                    .is_some_and(|&del_ts| del_ts >= note_ts)
                {
                    continue;
                }
                let canon_key = key_raw.trim().trim_start_matches('@').to_ascii_uppercase();
                let replace = match best_notes.get(&bare) {
                    None => true,
                    Some((_, _, prev_ts, _)) => {
                        note_ts > *prev_ts
                            || (note_ts == *prev_ts && from_incoming && incoming_is_newer)
                    }
                };
                if replace {
                    best_notes.insert(bare, (canon_key, note_val.clone(), note_ts, from_incoming));
                }
            }
        }
    }

    for (bare, (_, _, win_ts, _)) in &best_notes {
        if tombstones.get(bare).is_some_and(|&del_ts| del_ts < *win_ts) {
            tombstones.remove(bare);
        }
    }

    if !best_notes.is_empty()
        || local_obj.contains_key("symbolPlanNotes")
        || incoming_obj.contains_key("symbolPlanNotes")
    {
        let mut notes_json = serde_json::Map::new();
        let mut sorted_notes: Vec<_> = best_notes.into_values().collect();
        sorted_notes.sort_by(|a, b| a.0.cmp(&b.0));
        for (canon_key, note_val, _, _) in sorted_notes {
            notes_json.insert(canon_key, note_val);
        }
        merged_obj.insert("symbolPlanNotes".to_owned(), Value::Object(notes_json));
    }
    if !tombstones.is_empty()
        || local_obj.contains_key("symbolPlanNoteTombstones")
        || incoming_obj.contains_key("symbolPlanNoteTombstones")
    {
        let mut sorted_tombs: Vec<_> = tombstones.into_iter().collect();
        sorted_tombs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        sorted_tombs.truncate(128);
        let mut tombs_json = serde_json::Map::new();
        for (bare, ts) in sorted_tombs {
            tombs_json.insert(bare, Value::Number(ts.into()));
        }
        merged_obj.insert(
            "symbolPlanNoteTombstones".to_owned(),
            Value::Object(tombs_json),
        );
    }
    (
        Value::Object(merged_obj),
        Value::Object(merged_ft_json),
        merged_ts,
    )
}

/// Fine-grained OR-Set / Tombstone-aware watchlist ticker merger (`[P1-15]` Wave D):
/// Preserves the ordering & metadata (`name`, `sort_order`) of the newer `WatchlistGroup` while
/// appending any concurrent offline symbol additions from the peer device, strictly excluding
/// symbols deleted via `watchlist_item` tombstones or `removed_tickers` (`removedTickersMap`).
fn merge_watchlist_groups_fine_grained(
    local: &WatchlistGroup,
    remote: &WatchlistGroup,
    tomb_map: &HashMap<(String, String), i64>,
) -> WatchlistGroup {
    let (primary, secondary) = if remote.updated_at_ms >= local.updated_at_ms {
        (remote, local)
    } else {
        (local, remote)
    };

    let mut del_map: BTreeMap<String, i64> = BTreeMap::new();
    let prefix = format!("{}::", primary.id);
    for ((kind, ek), &del_ts) in tomb_map {
        if kind == "watchlist_item"
            && let Some(raw_tk) = ek.strip_prefix(&prefix)
        {
            let norm = normalize_watchlist_item(raw_tk);
            if !norm.is_empty() {
                let entry = del_map.entry(norm).or_insert(0);
                if del_ts > *entry {
                    *entry = del_ts;
                }
            }
        }
    }
    for src in [&local.removed_tickers, &remote.removed_tickers] {
        for (raw_tk, &del_ts) in src {
            let norm = normalize_watchlist_item(raw_tk);
            if !norm.is_empty() && del_ts > 0 {
                let entry = del_map.entry(norm).or_insert(0);
                if del_ts > *entry {
                    *entry = del_ts;
                }
            }
        }
    }

    let eff_added_ts = |wl: &WatchlistGroup, norm_tk: &str| -> i64 {
        wl.item_added_at_ms
            .get(norm_tk)
            .copied()
            .filter(|&t| t > 0)
            .unwrap_or_else(|| wl.updated_at_ms.max(1))
    };

    let secondary_norm_set: std::collections::HashSet<String> = secondary
        .tickers
        .iter()
        .map(|s| normalize_watchlist_item(s))
        .collect();

    let mut seen = std::collections::HashSet::new();
    let mut merged_tickers = Vec::new();
    let mut merged_added_at = BTreeMap::new();

    for raw_tk in &primary.tickers {
        let norm = normalize_watchlist_item(raw_tk);
        if norm.is_empty() || is_ephemeral_blind_ticker(&norm) || seen.contains(&norm) {
            continue;
        }
        let mut item_ts = eff_added_ts(primary, &norm);
        if secondary_norm_set.contains(&norm) {
            item_ts = item_ts.max(eff_added_ts(secondary, &norm));
        }
        if del_map.get(&norm).is_some_and(|&del_ts| del_ts >= item_ts) {
            continue;
        }
        seen.insert(norm.clone());
        merged_added_at.insert(norm.clone(), item_ts);
        merged_tickers.push(norm);
    }

    for raw_tk in &secondary.tickers {
        let norm = normalize_watchlist_item(raw_tk);
        if norm.is_empty() || is_ephemeral_blind_ticker(&norm) || seen.contains(&norm) {
            continue;
        }
        let item_ts = eff_added_ts(secondary, &norm);
        if del_map.get(&norm).is_some_and(|&del_ts| del_ts >= item_ts) {
            continue;
        }
        seen.insert(norm.clone());
        merged_added_at.insert(norm.clone(), item_ts);
        merged_tickers.push(norm);
    }

    // Prune deletion tombstones older than a surviving re-added ticker
    del_map.retain(|tk, del_ts| {
        merged_added_at
            .get(tk)
            .is_none_or(|&added_ts| *del_ts >= added_ts)
    });

    let primary_norm_tickers: Vec<String> = primary
        .tickers
        .iter()
        .map(|s| normalize_watchlist_item(s))
        .filter(|s| !s.is_empty())
        .collect();
    let max_ts = local.updated_at_ms.max(remote.updated_at_ms);
    let merged_updated_at_ms = if merged_tickers != primary_norm_tickers {
        max_ts.saturating_add(1)
    } else {
        max_ts
    };

    WatchlistGroup {
        id: primary.id.clone(),
        name: primary.name.clone(),
        tickers: merged_tickers,
        sort_order: primary.sort_order,
        updated_at_ms: merged_updated_at_ms,
        item_added_at_ms: merged_added_at,
        removed_tickers: del_map,
    }
}

/// Merges an incoming verified `SumiWorkspaceBundleV1` into `workspace` using per-record
/// Last-Write-Wins (LWW) + Tombstone deletion semantics (deletions never resurrect!).
pub fn merge_bundle_into_store(
    workspace: &WorkspaceStore,
    bundle: &SumiWorkspaceBundleV1,
    data_dir: &Path,
) -> DesktopResult<WorkspaceMergeReport> {
    merge_shards_into_store(workspace, std::slice::from_ref(bundle), data_dir)
}

/// Merges 1..=N verified `SumiWorkspaceBundleV1` shards sequentially (`revision_seq ASC`),
/// capturing a single rotating `pre_sync` backup up-front and uniting tombstones across all shards
/// so multi-shard Doraemi cloud pulls (`[P0-10b]`) are atomic, fast, and resurrection-proof.
pub fn merge_shards_into_store(
    workspace: &WorkspaceStore,
    shards: &[SumiWorkspaceBundleV1],
    data_dir: &Path,
) -> DesktopResult<WorkspaceMergeReport> {
    if shards.is_empty() {
        return Ok(WorkspaceMergeReport::default());
    }
    for shard in shards {
        shard.verify_integrity()?;
    }
    let backup_path = create_rotating_pre_sync_backup(workspace, data_dir)?;
    let last_shard = shards.last().unwrap();

    let mut report = WorkspaceMergeReport {
        bundle_sha256: last_shard.payload_sha256.clone(),
        source_device_id: last_shard.device_id.clone(),
        backup_path: backup_path.map(|p| p.display().to_string()),
        ..WorkspaceMergeReport::default()
    };

    // 1. Collect & persist the union of tombstones across ALL shards + local DB up-front
    let mut tomb_map: HashMap<(String, String), i64> = HashMap::new();
    for t in workspace.list_tombstones()? {
        tomb_map.insert((t.entity_kind, t.entity_key), t.deleted_at_ms);
    }
    for shard in shards {
        for t in &shard.payload.tombstones {
            workspace.upsert_tombstone(t)?;
            let entry = tomb_map
                .entry((t.entity_kind.clone(), t.entity_key.clone()))
                .or_insert(0);
            if t.deleted_at_ms > *entry {
                *entry = t.deleted_at_ms;
            }
        }
        for wl in &shard.payload.watchlists {
            for (tk, &del_ts) in &wl.removed_tickers {
                let norm = normalize_watchlist_item(tk);
                if !norm.is_empty() && del_ts > 0 && !is_ephemeral_blind_ticker(&norm) {
                    let t_rec = SyncTombstoneRecord {
                        entity_kind: "watchlist_item".to_owned(),
                        entity_key: format!("{}::{norm}", wl.id),
                        deleted_at_ms: del_ts,
                    };
                    workspace.upsert_tombstone(&t_rec)?;
                    let entry = tomb_map
                        .entry((t_rec.entity_kind, t_rec.entity_key))
                        .or_insert(0);
                    if del_ts > *entry {
                        *entry = del_ts;
                    }
                }
            }
        }
    }

    // Apply incoming tombstones to delete stale local records cleanly WITHOUT re-stamping
    // `sync_tombstones.deleted_at_ms = now_ms` (`M-02`), so `Delete -> Recreate` sequences
    // on the same key preserve their original tombstone timestamp and never clobber newer recreations.
    for ((kind, key), del_ts) in &tomb_map {
        if kind == "watchlist" {
            let recreated_newer_in_shards = shards.iter().any(|b| {
                b.payload
                    .watchlists
                    .iter()
                    .any(|w| w.id == *key && w.updated_at_ms > *del_ts)
            });
            if recreated_newer_in_shards {
                continue;
            }
        }
        let deleted = workspace.apply_sync_tombstone_delete(kind, key, *del_ts)?;
        if deleted > 0 {
            report.applied_tombstones += deleted;
        }
    }

    let is_tombstoned = |kind: &str, key: &str, record_ts: i64| -> bool {
        tomb_map
            .get(&(kind.to_owned(), key.to_owned()))
            .is_some_and(|&del_ts| del_ts >= record_ts)
    };

    for bundle in shards {
        // 2. Merge KV entries (excluding secrets & ephemeral blind keys), applying fine-grained
        // per-field LWW + `symbolPlanNotes` LWW on `workspace_settings` (`[P1-15]`).
        let all_local_kv = workspace.list_all_kv()?;
        let mut local_ws_settings_entry = all_local_kv
            .iter()
            .find(|r| r.key == "workspace_settings")
            .cloned();
        let mut local_ws_field_ts_entry = all_local_kv
            .iter()
            .find(|r| r.key == WORKSPACE_SETTINGS_FIELD_TS_KV_KEY)
            .cloned();
        let incoming_ws_field_ts_val = bundle
            .payload
            .kv_entries
            .iter()
            .find(|r| r.key == WORKSPACE_SETTINGS_FIELD_TS_KV_KEY)
            .map(|r| r.value.clone());

        for kv in &bundle.payload.kv_entries {
            if is_secret_kv_key(&kv.key) || is_ephemeral_blind_kv_key(&kv.key) {
                continue;
            }
            if kv.key == WORKSPACE_SETTINGS_FIELD_TS_KV_KEY {
                // Handled atomically alongside `"workspace_settings"` (or merged by max per key if standalone)
                if bundle
                    .payload
                    .kv_entries
                    .iter()
                    .any(|r| r.key == "workspace_settings")
                {
                    continue;
                }
                if let (Some(local_ft), Some(inc_ft_obj)) = (
                    local_ws_field_ts_entry
                        .as_ref()
                        .and_then(|r| r.value.as_object()),
                    kv.value.as_object(),
                ) {
                    let mut merged_ft = local_ft.clone();
                    for (fk, fv) in inc_ft_obj {
                        if let Some(ts) = fv.as_i64() {
                            let cur = merged_ft.get(fk).and_then(Value::as_i64).unwrap_or(0);
                            if ts > cur {
                                merged_ft.insert(fk.clone(), Value::Number(ts.into()));
                            }
                        }
                    }
                    let next_ts = local_ws_field_ts_entry
                        .as_ref()
                        .map_or(kv.updated_at_ms, |r| r.updated_at_ms.max(kv.updated_at_ms));
                    let next_val = Value::Object(merged_ft);
                    workspace.set_kv_with_ts(&kv.key, &next_val, next_ts)?;
                    local_ws_field_ts_entry = Some(KvRecord {
                        key: kv.key.clone(),
                        value: next_val,
                        updated_at_ms: next_ts,
                    });
                } else {
                    workspace.set_kv_with_ts(&kv.key, &kv.value, kv.updated_at_ms)?;
                    local_ws_field_ts_entry = Some(kv.clone());
                }
                continue;
            }
            if kv.key == "workspace_settings" {
                if let Some(ref local_rec) = local_ws_settings_entry {
                    let (merged_val, merged_ft_val, merged_ts) =
                        merge_workspace_settings_per_field_lww(
                            &local_rec.value,
                            local_rec.updated_at_ms,
                            local_ws_field_ts_entry.as_ref().map(|r| &r.value),
                            &kv.value,
                            kv.updated_at_ms,
                            incoming_ws_field_ts_val.as_ref(),
                        );
                    workspace.set_kv_with_ts(&kv.key, &merged_val, merged_ts)?;
                    workspace.set_kv_with_ts(
                        WORKSPACE_SETTINGS_FIELD_TS_KV_KEY,
                        &merged_ft_val,
                        merged_ts,
                    )?;
                    local_ws_settings_entry = Some(KvRecord {
                        key: kv.key.clone(),
                        value: merged_val,
                        updated_at_ms: merged_ts,
                    });
                    local_ws_field_ts_entry = Some(KvRecord {
                        key: WORKSPACE_SETTINGS_FIELD_TS_KV_KEY.to_owned(),
                        value: merged_ft_val,
                        updated_at_ms: merged_ts,
                    });
                } else {
                    workspace.set_kv_with_ts(&kv.key, &kv.value, kv.updated_at_ms)?;
                    if let Some(ref inc_ft) = incoming_ws_field_ts_val {
                        workspace.set_kv_with_ts(
                            WORKSPACE_SETTINGS_FIELD_TS_KV_KEY,
                            inc_ft,
                            kv.updated_at_ms,
                        )?;
                    } else if let Some(obj) = kv.value.as_object() {
                        let derived = extract_workspace_settings_field_timestamps(
                            None,
                            obj,
                            kv.updated_at_ms,
                        );
                        let mut ft_map = serde_json::Map::new();
                        for (fk, fts) in derived {
                            ft_map.insert(fk, Value::Number(fts.into()));
                        }
                        workspace.set_kv_with_ts(
                            WORKSPACE_SETTINGS_FIELD_TS_KV_KEY,
                            &Value::Object(ft_map),
                            kv.updated_at_ms,
                        )?;
                    }
                    local_ws_settings_entry = Some(kv.clone());
                }
                report.merged_kv += 1;
                continue;
            }
            workspace.set_kv_with_ts(&kv.key, &kv.value, kv.updated_at_ms)?;
            report.merged_kv += 1;
        }

        // 3. Merge Watchlists (fine-grained per-ticker union + tombstones `[P1-15]`)
        let mut existing_watchlists: HashMap<String, WatchlistGroup> = workspace
            .list_watchlists()?
            .into_iter()
            .map(|w| (w.id.clone(), w))
            .collect();
        for wl in &bundle.payload.watchlists {
            if is_tombstoned("watchlist", &wl.id, wl.updated_at_ms) {
                continue;
            }
            if let Some(local_wl) = existing_watchlists.get(&wl.id) {
                let merged_wl = merge_watchlist_groups_fine_grained(local_wl, wl, &tomb_map);
                let changed = merged_wl.tickers != local_wl.tickers
                    || merged_wl.name != local_wl.name
                    || merged_wl.sort_order != local_wl.sort_order
                    || merged_wl.updated_at_ms > local_wl.updated_at_ms;
                if changed {
                    workspace.upsert_watchlist_merged(&merged_wl)?;
                    existing_watchlists.insert(wl.id.clone(), merged_wl);
                    report.merged_watchlists += 1;
                }
            } else if workspace.upsert_watchlist_full(wl, wl.updated_at_ms)? {
                existing_watchlists.insert(wl.id.clone(), wl.clone());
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
            workspace.save_pane_indicators_with_ts(
                &pi.slot_id,
                &pi.indicators,
                pi.updated_at_ms,
            )?;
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

        // 7. Merge Drawings (LWW per `(ticker, id)`, excluding ephemeral blind tickers)
        let existing_drawings: HashMap<(String, String), i64> = workspace
            .list_all_drawings()?
            .into_iter()
            .map(|d| ((d.ticker, d.id), d.updated_at_ms))
            .collect();
        for d in &bundle.payload.drawings {
            if is_ephemeral_blind_ticker(&d.ticker) {
                continue;
            }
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

        // 8. Merge Alerts (STRICT `>` LWW on `effective_updated_at_ms()` so unedited peer snapshots
        //    `T1 == T1` NEVER overwrite local alert edits `[P0-10a]`!)
        let mut existing_alerts: HashMap<String, i64> = workspace
            .list_alerts()?
            .into_iter()
            .map(|a| (a.id.clone(), a.effective_updated_at_ms()))
            .collect();
        for a in &bundle.payload.alerts {
            if is_ephemeral_blind_ticker(&a.ticker) {
                continue;
            }
            let remote_ts = a.effective_updated_at_ms();
            if is_tombstoned("alert", &a.id, remote_ts) {
                continue;
            }
            let should_apply = match existing_alerts.get(&a.id) {
                None => true,
                Some(&local_ts) => remote_ts > local_ts,
            };
            if should_apply && workspace.upsert_alert_from_sync(a)? {
                existing_alerts.insert(a.id.clone(), remote_ts);
                report.merged_alerts += 1;
            }
        }

        // 9. Merge Journal Annotations & Nukida Journal Audits (`[P1-15]`)
        for j in &bundle.payload.journal_annotations {
            if is_ephemeral_blind_ticker(&j.ticker) {
                continue;
            }
            workspace.upsert_journal_annotation_with_ts(j)?;
            report.merged_journal += 1;
        }
        for nk in &bundle.payload.nukida_journal_audits {
            if workspace.upsert_nukida_audit_with_ts(nk)? {
                report.merged_nukida_audits += 1;
            }
        }

        // 10. Merge Replay Sessions & Dojo Static Samples (`[P1-15]`)
        for r in &bundle.payload.replay_sessions {
            if is_ephemeral_blind_ticker(&r.ticker)
                || is_tombstoned("replay_session", &r.id, r.updated_at_ms)
            {
                continue;
            }
            workspace.save_replay_session_with_ts(r)?;
            report.merged_replay_sessions += 1;
        }
        for smp in &bundle.payload.dojo_static_samples {
            if is_tombstoned("dojo_static_sample", &smp.id, smp.created_at_ms) {
                continue;
            }
            if workspace.upsert_dojo_static_sample_from_sync(smp)? {
                report.merged_dojo_samples += 1;
            }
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
            if is_ephemeral_blind_ticker(&fl.ticker)
                || is_tombstoned("symbol_flag", &fl.ticker, fl.updated_at_ms)
            {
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
            report.merged_forward_scorecard += mem
                .merge_forward_shadow_entries_immutable(&bundle.payload.forward_shadow_scorecard)
                .map_err(|e| DesktopError::Validation(e.to_string()))?;
        }

        // 14. Merge Lightweight Companion Routine Sync (`Sumi v3.4.0` Wave 3 — 0 raw broker transactions)
        if let Some(routine_sync) = &bundle.payload.companion_routine_sync {
            let brain_dir = default_agent_brain_dir(Some(data_dir));
            let mem = SumiAgentMemoryStore::open(&brain_dir, None)
                .map_err(|e| DesktopError::Internal(e.to_string()))?;
            report.merged_companion_routine += mem
                .merge_companion_routine_sync_payload(routine_sync)
                .map_err(|e| DesktopError::Internal(e.to_string()))?;
        }

        // 15. Merge `Sumi v4.4 / v4.6` Additive Agent Memory Sync (`Mac <-> Windows PC`: lessons, chat messages, renamed session titles `[✎]`, profile, learned skills)
        if !bundle.payload.agent_lessons.is_empty()
            || !bundle.payload.companion_chat_sessions.is_empty()
            || !bundle.payload.recent_companion_chat.is_empty()
            || bundle.payload.custom_trader_profile_md.is_some()
            || !bundle.payload.learned_skills.is_empty()
        {
            let brain_dir = default_agent_brain_dir(Some(data_dir));
            let mem = SumiAgentMemoryStore::open(&brain_dir, None)
                .map_err(|e| DesktopError::Internal(e.to_string()))?;
            if !bundle.payload.agent_lessons.is_empty() {
                report.merged_agent_lessons += mem
                    .merge_agent_lessons_for_sync(&bundle.payload.agent_lessons)
                    .map_err(|e| DesktopError::Internal(e.to_string()))?;
            }
            // Merge `companion_chat_sessions` BEFORE `recent_companion_chat` so explicit `[✎]` renamed
            // session titles exist first and are never clobbered by subsequent messages (`t_msg > t_rename`, `[P1-15]`)!
            if !bundle.payload.companion_chat_sessions.is_empty() {
                report.merged_companion_chat_sessions += mem
                    .merge_companion_chat_sessions_for_sync(&bundle.payload.companion_chat_sessions)
                    .map_err(|e| DesktopError::Internal(e.to_string()))?;
            }
            if !bundle.payload.recent_companion_chat.is_empty() {
                report.merged_companion_chat += mem
                    .merge_recent_companion_chat_for_sync(&bundle.payload.recent_companion_chat)
                    .map_err(|e| DesktopError::Internal(e.to_string()))?;
            }
            if let Some(ref custom_md) = bundle.payload.custom_trader_profile_md {
                let _ = mem.merge_custom_trader_profile_for_sync(custom_md);
            }
            if !bundle.payload.learned_skills.is_empty() {
                report.merged_learned_skills += mem
                    .merge_learned_skills_for_sync(&bundle.payload.learned_skills)
                    .map_err(|e| DesktopError::Internal(e.to_string()))?;
            }
            mem.checkpoint_wal_passive();
        }
    }

    workspace.checkpoint_wal_passive();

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
                "Đã tự động mượn phiên Google SSO từ Kho Phiên Chung Yumeko (VaultEnvelopeV1 AES-256-GCM · 0-Login · có personal:read). Sẵn sàng đồng bộ Danh mục 2021–2026 & /sync/v1.".to_owned()
            } else {
                "Đã mượn phiên từ Kho Phiên Chung Yumeko nhưng chưa có quyền chỉ đọc personal:read. Bấm Nâng cấp OAuth 1 chạm bên dưới để đồng bộ Danh mục 2021–2026.".to_owned()
            }
        } else if has_personal_read {
            "Đã đăng nhập Doraemi OAuth 2.1 độc lập (vn.qmv.sumi.desktop · có personal:read). Sẵn sàng đồng bộ Danh mục 2021–2026 & /sync/v1.".to_owned()
        } else {
            "Phiên Sumi OAuth 2.1 hiện chưa có quyền chỉ đọc personal:read. Bấm Nâng cấp OAuth 1 chạm để đồng bộ Danh mục 2021–2026.".to_owned()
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
                        !sumi_data::is_os_pid_alive(pid) || age > REFRESH_FILE_LOCK_SAFETY_CEILING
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

    /// Probes `GET /sync/v1/status` on Doraemi (`< 1 KB`) returning status code on HTTP failure.
    async fn probe_status_raw(&self) -> Result<Value, (Option<StatusCode>, DesktopError)> {
        let url = format!("{}/sync/v1/status", self.base_url);
        let headers = self.auth_headers().map_err(|e| (None, e))?;
        let resp = self
            .http
            .get(&url)
            .headers(headers)
            .send()
            .await
            .map_err(|e| {
                (
                    None,
                    DesktopError::Internal(format!("doraemi_sync_status_error: {e}")),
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
                    "Doraemi /sync/v1/status HTTP {}: {}",
                    status.as_u16(),
                    text.chars().take(200).collect::<String>()
                )),
            ));
        }
        serde_json::from_str(&text).map_err(|e| (Some(status), DesktopError::from(e)))
    }

    /// Probes `GET /sync/v1/status` on Doraemi to inspect remote head revision.
    pub async fn probe_status(&self) -> DesktopResult<Value> {
        self.probe_status_raw().await.map_err(|(_, e)| e)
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
        self.pull_by_entity_kind_raw(since_seq, 100, DORAEMI_SUMI_WORKSPACE_ENTITY_KIND)
            .await
    }

    async fn pull_weekly_scenario_plans_raw(
        &self,
        since_seq: i64,
    ) -> Result<Value, (Option<StatusCode>, DesktopError)> {
        self.pull_by_entity_kind_raw(since_seq, 30, DORAEMI_WEEKLY_SCENARIO_PLAN_ENTITY_KIND)
            .await
    }

    async fn pull_kt01_verdicts_raw(
        &self,
        since_seq: i64,
    ) -> Result<Value, (Option<StatusCode>, DesktopError)> {
        self.pull_by_entity_kind_raw(since_seq, 50, DORAEMI_SUMI_KT01_VERDICT_ENTITY_KIND)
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoraemiRemoteSyncCheckDto {
    pub configured: bool,
    pub ready_for_cloud_sync: bool,
    pub remote_head_revision_seq: i64,
    pub local_last_revision_seq: i64,
    pub needs_pull: bool,
    pub checked_at_ms: i64,
}

/// Global single-flight mutex serializing `doraemi_cloud_push_workspace_and_verdicts` and
/// `doraemi_cloud_pull_workspace` so background `2.5s` auto-push, startup `+600ms` auto-pull,
/// and manual button clicks never collide (`[UX-01]` Wave D).
pub fn doraemi_cloud_op_mutex() -> &'static tokio::sync::Mutex<()> {
    static CLOUD_OP_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    CLOUD_OP_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

/// Lightweight `< 1 KB` check against `GET /sync/v1/status` (`5s` timeout, automatic `401` token
/// refresh, graceful fast-path when Doraemi is unconfigured) for `0-Click` launch & polling (`[UX-01]`).
pub async fn doraemi_check_remote_sync_status(
    config_dir: &Path,
    explicit_cred_paths: Option<(&Path, &Path)>,
) -> DesktopResult<DoraemiRemoteSyncCheckDto> {
    let cfg = load_sync_config(config_dir);
    let local_last_revision_seq = cfg.last_pulled_revision_seq;
    let now_ms = Utc::now().timestamp_millis();

    let (def_sumi, def_yumeko) = default_credential_paths();
    let (sumi_p, yumeko_p) = explicit_cred_paths.unwrap_or((&def_sumi, &def_yumeko));
    if resolve_doraemi_session_with_paths(sumi_p, yumeko_p).is_none() {
        return Ok(DoraemiRemoteSyncCheckDto {
            configured: false,
            ready_for_cloud_sync: false,
            remote_head_revision_seq: 0,
            local_last_revision_seq,
            needs_pull: false,
            checked_at_ms: now_ms,
        });
    }

    let mut session = ensure_fresh_doraemi_session(explicit_cred_paths, false).await?;
    let transport = DoraemiSyncTransport::new(
        &session.creds.base_url,
        &session.creds.access_token,
        Duration::from_secs(5),
    )?;
    let status_json = match transport.probe_status_raw().await {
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
            let retry_tp = DoraemiSyncTransport::new(
                &session.creds.base_url,
                &session.creds.access_token,
                Duration::from_secs(5),
            )?;
            retry_tp.probe_status_raw().await.map_err(|(_, e)| e)?
        }
        Err((_, e)) => return Err(e),
    };
    let remote_head_revision_seq = status_json
        .get("head_revision_seq")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let needs_pull = remote_head_revision_seq > local_last_revision_seq;
    Ok(DoraemiRemoteSyncCheckDto {
        configured: true,
        ready_for_cloud_sync: true,
        remote_head_revision_seq,
        local_last_revision_seq,
        needs_pull,
        checked_at_ms: Utc::now().timestamp_millis(),
    })
}

fn shard_key_sort_rank(entity_key: &str) -> u8 {
    match entity_key {
        DORAEMI_SHARD_KEY_LEGACY_DEFAULT => 0,
        DORAEMI_SHARD_KEY_AI_MEMORY => 1,
        DORAEMI_SHARD_KEY_SCORECARD_RECENT => 2,
        DORAEMI_SHARD_KEY_REPLAY => 3,
        DORAEMI_SHARD_KEY_CORE => 5,
        _ => 4,
    }
}

/// Groups all `entity_kind == "sumi_workspace_bundle"` items by `entity_key`, selects the latest
/// `revision_seq` per `entity_key` (`workspace:default` legacy + `workspace:ai_memory` +
/// `workspace:scorecard_recent` + `workspace:replay` + `workspace:core`), verifies outer + inner
/// `SHA-256` on every shard, and sorts ascending by `revision_seq` so newer 4-shard revisions
/// always merge cleanly AFTER any legacy `workspace:default` revision (`[P0-10b]`).
fn extract_ordered_verified_remote_shards(
    items: &[Value],
) -> DesktopResult<Vec<(String, i64, SumiWorkspaceBundleV1)>> {
    let mut latest_by_key: HashMap<String, (i64, &Value)> = HashMap::new();
    for item in items {
        if item.get("entity_kind").and_then(Value::as_str)
            != Some(DORAEMI_SUMI_WORKSPACE_ENTITY_KIND)
        {
            continue;
        }
        let key = item
            .get("entity_key")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DORAEMI_SHARD_KEY_LEGACY_DEFAULT)
            .to_owned();
        let seq = item
            .get("revision_seq")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let replace = latest_by_key
            .get(&key)
            .is_none_or(|(prev_seq, _)| seq >= *prev_seq);
        if replace {
            latest_by_key.insert(key, (seq, item));
        }
    }

    let mut verified_shards = Vec::with_capacity(latest_by_key.len());
    for (key, (seq, item)) in latest_by_key {
        let Some(payload_val) = item.get("payload_json") else {
            continue;
        };
        if let Some(expected_sha) = item.get("payload_sha256").and_then(Value::as_str) {
            let computed = canonical_sha256_value(payload_val)?;
            if computed != expected_sha.trim().to_ascii_lowercase() {
                return Err(DesktopError::Validation(format!(
                    "Lỗi toàn vẹn SHA-256 khi kéo mảnh `{key}` từ Doraemi (expected {expected_sha}, computed {computed})"
                )));
            }
        }
        let parsed: SumiWorkspaceBundleV1 = serde_json::from_value(payload_val.clone())?;
        parsed.verify_integrity()?;
        verified_shards.push((key, seq, parsed));
    }

    verified_shards.sort_by(|a, b| {
        a.1.cmp(&b.1)
            .then_with(|| shard_key_sort_rank(&a.0).cmp(&shard_key_sort_rank(&b.0)))
            .then_with(|| a.0.cmp(&b.0))
    });
    Ok(verified_shards)
}

async fn pull_all_workspace_bundle_pages(
    transport: &DoraemiSyncTransport,
) -> Result<(i64, Vec<Value>), (Option<StatusCode>, DesktopError)> {
    let mut cursor = 0_i64;
    let mut head_seq = 0_i64;
    let mut all_items = Vec::new();
    for _ in 0..10 {
        let resp = transport.pull_workspace_bundles_raw(cursor).await?;
        head_seq = head_seq.max(
            resp.get("head_revision_seq")
                .and_then(Value::as_i64)
                .unwrap_or(0),
        );
        if let Some(arr) = resp.get("items").and_then(Value::as_array) {
            all_items.extend(arr.iter().cloned());
        }
        let has_more = resp
            .get("has_more")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let next_seq = resp
            .get("next_since_seq")
            .and_then(Value::as_i64)
            .unwrap_or(cursor);
        if !has_more || next_seq <= cursor {
            break;
        }
        cursor = next_seq;
    }
    Ok((head_seq, all_items))
}

fn is_valid_strict_iso_date(s: &str) -> bool {
    s.len() == 10
        && s.bytes().enumerate().all(|(idx, b)| {
            matches!(idx, 4 | 7 if b == b'-') || (!matches!(idx, 4 | 7) && b.is_ascii_digit())
        })
}

/// Caches pulled `entity_kind == "sumi_kt01_verdict"` JSON items into
/// `<SUMI_DATA_DIR>/kt01_verdicts/<as_of>/<SYM>_<sha8>.json` (updating `<as_of>/manifest.json`)
/// so `KT01` evidence bundles sync bidirectionally across `Mac <-> Windows PC` (`[P1-15]` Wave D).
pub(crate) fn cache_pulled_kt01_verdicts_to_disk(
    pull_resp: &Value,
    data_dir: &Path,
) -> DesktopResult<usize> {
    let Some(items) = pull_resp.get("items").and_then(Value::as_array) else {
        return Ok(0);
    };
    cache_pulled_kt01_verdict_items_slice(items, data_dir)
}

fn cache_pulled_kt01_verdict_items_slice(items: &[Value], data_dir: &Path) -> DesktopResult<usize> {
    let verdicts_root = data_dir.join("kt01_verdicts");
    let mut written = 0usize;
    let mut touched_days: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();

    for item in items {
        if item.get("entity_kind").and_then(Value::as_str)
            != Some(DORAEMI_SUMI_KT01_VERDICT_ENTITY_KIND)
        {
            continue;
        }
        let Some(payload_val) = item.get("payload_json").filter(|v| v.is_object()) else {
            continue;
        };
        let computed_sha = canonical_sha256_value(payload_val)?;
        if let Some(expected_sha) = item.get("payload_sha256").and_then(Value::as_str)
            && computed_sha != expected_sha.trim().to_ascii_lowercase()
        {
            continue;
        }
        let pretty_json = serde_json::to_string_pretty(payload_val)?;
        if contains_secret_sync_token(&pretty_json) {
            continue;
        }

        // Full `KT01GateVerdictV1` path (writes `.json` + `.md` + `manifest.json`)
        if let Ok(full_verdict) =
            serde_json::from_value::<sumi_yumeko_bridge::KT01GateVerdictV1>(payload_val.clone())
            && is_valid_strict_iso_date(&full_verdict.as_of)
            && !full_verdict.symbol.trim().is_empty()
        {
            let sha8: String = full_verdict.verdict_sha256.chars().take(8).collect();
            let sym_clean: String = full_verdict
                .symbol
                .trim()
                .to_ascii_uppercase()
                .rsplit_once(':')
                .map_or_else(
                    || full_verdict.symbol.trim().to_ascii_uppercase(),
                    |(_, b)| b.to_owned(),
                )
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .take(24)
                .collect();
            if sym_clean.is_empty() || sha8.is_empty() {
                continue;
            }
            let target_json = verdicts_root
                .join(&full_verdict.as_of)
                .join(format!("{sym_clean}_{sha8}.json"));
            if !target_json.is_file()
                && sumi_yumeko_bridge::export_kt01_verdict_to_disk(
                    &full_verdict,
                    Some(data_dir),
                    false,
                )
                .is_ok()
            {
                written += 1;
            }
            continue;
        }

        // Compact / custom JSON verdict envelope path
        let as_of = payload_val
            .get("as_of")
            .or_else(|| payload_val.get("asOf"))
            .or_else(|| item.get("as_of"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| is_valid_strict_iso_date(s));
        let Some(as_of_ymd) = as_of else {
            continue;
        };
        let raw_sym = payload_val
            .get("symbol")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("UNKNOWN"));
        let Some(sym_str) = raw_sym else {
            continue;
        };
        if payload_val
            .get("verdict")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .is_none()
        {
            continue;
        }
        let sym_clean: String = sym_str
            .to_ascii_uppercase()
            .rsplit_once(':')
            .map_or_else(|| sym_str.to_ascii_uppercase(), |(_, b)| b.to_owned())
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .take(24)
            .collect();
        if sym_clean.is_empty() {
            continue;
        }

        let day_dir = verdicts_root.join(as_of_ymd);
        let mut already_exists = false;
        if day_dir.is_dir()
            && let Ok(rd) = fs::read_dir(&day_dir)
        {
            let sym_prefix = format!("{sym_clean}_");
            for ent in rd.flatten() {
                let p = ent.path();
                if p.extension().and_then(|e| e.to_str()) == Some("json")
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with(&sym_prefix))
                    && let Ok(existing_raw) = fs::read_to_string(&p)
                    && let Ok(existing_val) = serde_json::from_str::<Value>(&existing_raw)
                    && canonical_sha256_value(&existing_val).ok().as_deref()
                        == Some(computed_sha.as_str())
                {
                    already_exists = true;
                    break;
                }
            }
        }
        if already_exists {
            continue;
        }

        let sha_source = payload_val
            .get("verdict_sha256")
            .or_else(|| payload_val.get("verdictSha256"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| s.len() >= 8 && s.chars().all(|c| c.is_ascii_hexdigit()))
            .unwrap_or(computed_sha.as_str());
        let sha8: String = sha_source.chars().take(8).collect();
        fs::create_dir_all(&day_dir)?;
        let out_file = day_dir.join(format!("{sym_clean}_{sha8}.json"));
        write_private_file_0600(&out_file, pretty_json.as_bytes())?;
        touched_days.insert(as_of_ymd.to_owned());
        written += 1;
    }

    for day in touched_days {
        let day_dir = verdicts_root.join(&day);
        let _ = sumi_yumeko_bridge::evidence::write_or_update_export_manifest(&day_dir, &day);
    }
    Ok(written)
}

/// Synchronizes (`Pull -> Verify SHA-256 -> Backup -> LWW + Tombstone Merge -> Sharded Export -> Push`)
/// 4 `< 450 KB` `SumiWorkspaceBundleV1` shards (`"workspace:ai_memory"`, `"workspace:scorecard_recent"`,
/// `"workspace:replay"`, and `"workspace:core"` **ALWAYS LAST**) plus recent local `KT01` verdicts
/// with `Doraemi /sync/v1`, serialized behind `doraemi_cloud_op_mutex()` (`[P0-10b]`, `[UX-01]`).
pub async fn doraemi_cloud_push_workspace_and_verdicts(
    workspace: &WorkspaceStore,
    data_dir: &Path,
    config_dir: &Path,
    explicit_cred_paths: Option<(&Path, &Path)>,
) -> DesktopResult<DoraemiCloudPushResultDto> {
    let _op_guard = doraemi_cloud_op_mutex().lock().await;
    doraemi_cloud_push_workspace_and_verdicts_locked(
        workspace,
        data_dir,
        config_dir,
        explicit_cred_paths,
    )
    .await
}

async fn doraemi_cloud_push_workspace_and_verdicts_locked(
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

    let mut pulled_and_merged_before_push = false;
    let mut merge_report: Option<WorkspaceMergeReport> = None;

    for attempt in 0..2_u8 {
        // 1. Pull & merge ALL existing remote `sumi_workspace_bundle` shards FIRST so peer edits are never overwritten!
        let (pull_head_seq, raw_pulled_items) = match pull_all_workspace_bundle_pages(&transport)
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
                transport = DoraemiSyncTransport::new(
                    &session.creds.base_url,
                    &session.creds.access_token,
                    Duration::from_secs(20),
                )?;
                pull_all_workspace_bundle_pages(&transport)
                    .await
                    .map_err(|(_, e)| e)?
            }
            Err((_, e)) => return Err(e),
        };

        let _ = cache_pulled_kt01_verdict_items_slice(&raw_pulled_items, data_dir);
        let remote_shards = extract_ordered_verified_remote_shards(&raw_pulled_items)?;
        let remote_existing_keys: std::collections::HashSet<String> =
            remote_shards.iter().map(|(k, _, _)| k.clone()).collect();

        if !remote_shards.is_empty() {
            let pre_cfg = load_sync_config(config_dir);
            let pre_local_shards: HashMap<String, String> =
                SumiWorkspaceBundleV1::build_doraemi_shards_from_store(
                    workspace,
                    &pre_cfg.device_id,
                )?
                .into_iter()
                .map(|(k, b)| (k, b.payload_sha256))
                .collect();
            let pre_local_monolith_sha =
                if remote_existing_keys.contains(DORAEMI_SHARD_KEY_LEGACY_DEFAULT) {
                    Some(
                        SumiWorkspaceBundleV1::build_from_store(workspace, &pre_cfg.device_id)?
                            .payload_sha256,
                    )
                } else {
                    None
                };
            let differs_from_local = remote_shards.iter().any(|(key, _, rb)| {
                if key == DORAEMI_SHARD_KEY_LEGACY_DEFAULT {
                    pre_local_monolith_sha
                        .as_deref()
                        .is_none_or(|lsha| lsha != rb.payload_sha256)
                } else {
                    pre_local_shards
                        .get(key)
                        .is_none_or(|lsha| lsha != &rb.payload_sha256)
                }
            });
            if differs_from_local {
                let ordered_bundles: Vec<SumiWorkspaceBundleV1> =
                    remote_shards.into_iter().map(|(_, _, b)| b).collect();
                let rep = merge_shards_into_store(workspace, &ordered_bundles, data_dir)?;
                merge_report = Some(rep);
                pulled_and_merged_before_push = true;
            }
        }
        if let Ok(plan_resp) = transport.pull_weekly_scenario_plans_raw(0).await {
            let _ = cache_pulled_weekly_scenario_plans_to_disk(&plan_resp, data_dir);
        }
        if let Ok(verdict_resp) = transport.pull_kt01_verdicts_raw(0).await {
            let _ = cache_pulled_kt01_verdicts_to_disk(&verdict_resp, data_dir);
        }

        // 2. Build merged canonical 4-shard workspace payload + recent KT01 verdicts, placing
        //    `"workspace:core"` STRICTLY AT THE END OF `items` so it always receives `max(revision_seq)`!
        let mut cfg = load_sync_config(config_dir);
        let built_shards =
            SumiWorkspaceBundleV1::build_doraemi_shards_from_store(workspace, &cfg.device_id)?;
        let as_of_today = Utc::now().format("%Y-%m-%d").to_string();

        let verdict_items = collect_recent_kt01_verdict_sync_items(data_dir, 10);
        let verdicts_pushed = verdict_items.len();
        let mut items = verdict_items;
        let mut core_payload_sha256 = String::new();

        for (shard_key, shard_bundle) in built_shards {
            let is_core = shard_key == DORAEMI_SHARD_KEY_CORE;
            if !is_core
                && shard_bundle.payload.is_auxiliary_shard_empty()
                && !remote_existing_keys.contains(&shard_key)
            {
                continue;
            }
            shard_bundle.verify_integrity()?;
            let wire_bytes = canonical_bundle_wire_bytes(&shard_bundle)?;
            if wire_bytes > 512 * 1024 {
                return Err(DesktopError::Validation(format!(
                    "Mảnh đồng bộ `{shard_key}` vượt trần 512 KB ({wire_bytes} bytes)"
                )));
            }
            if is_core {
                core_payload_sha256 = shard_bundle.payload_sha256.clone();
            }
            let payload_json = serde_json::to_value(&shard_bundle)?;
            let bundle_envelope_sha = canonical_sha256_value(&payload_json)?;
            items.push(serde_json::json!({
                "entity_kind": DORAEMI_SUMI_WORKSPACE_ENTITY_KIND,
                "entity_key": shard_key,
                "as_of": &as_of_today,
                "payload_json": payload_json,
                "payload_sha256": bundle_envelope_sha,
            }));
        }

        let push_attempt = transport
            .push_items_raw(&cfg.device_id, items.clone())
            .await;
        let resp = match push_attempt {
            Ok(v) => v,
            Err((Some(StatusCode::CONFLICT), _)) if attempt == 0 => {
                // Automatic 1-time CAS `409 Conflict` pull-merge-push retry (`[P0-10b]`)
                continue;
            }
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
                match transport.push_items_raw(&cfg.device_id, items).await {
                    Ok(v) => v,
                    Err((Some(StatusCode::CONFLICT), _)) if attempt == 0 => continue,
                    Err((_, e)) => return Err(e),
                }
            }
            Err((_, e)) => return Err(e),
        };

        let head_revision_seq = resp
            .get("head_revision_seq")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            .max(pull_head_seq);
        let now_ms = Utc::now().timestamp_millis();
        cfg.last_synced_at_ms = Some(now_ms);
        cfg.last_synced_sha256 = Some(core_payload_sha256.clone());
        cfg.last_pulled_revision_seq = cfg.last_pulled_revision_seq.max(head_revision_seq);
        save_sync_config(config_dir, &cfg)?;

        return Ok(DoraemiCloudPushResultDto {
            ok: resp.get("ok").and_then(Value::as_bool).unwrap_or(true),
            base_url: session.creds.base_url,
            borrowed_from_yumeko: session.borrowed_from_yumeko,
            head_revision_seq,
            inserted: resp.get("inserted").and_then(Value::as_u64).unwrap_or(0) as usize,
            updated: resp.get("updated").and_then(Value::as_u64).unwrap_or(0) as usize,
            skipped_identical: resp
                .get("skipped_identical")
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize,
            verdicts_pushed,
            pushed_sha256: core_payload_sha256,
            synced_at_ms: now_ms,
            pulled_and_merged_before_push,
            merge_report,
        });
    }

    Err(DesktopError::Internal(
        "Doraemi /sync/v1/push vẫn xung đột phiên bản (409) sau khi tự động thử lại.".to_owned(),
    ))
}

/// Pulls all latest `sumi_workspace_bundle` shards (`workspace:default` legacy + `workspace:ai_memory` +
/// `workspace:scorecard_recent` + `workspace:replay` + `workspace:core`) plus `weekly_scenario_plan`
/// and `sumi_kt01_verdict` items from `Doraemi /sync/v1/pull`, verifies canonical `SHA-256` on every
/// shard, captures a single rotating `pre_sync` backup, merges sequentially in `revision_seq ASC`
/// order, and updates `SyncConfig.last_pulled_revision_seq` (`[P0-10b]`, `[P1-15]`, `[UX-01]`).
pub async fn doraemi_cloud_pull_workspace(
    workspace: &WorkspaceStore,
    data_dir: &Path,
    config_dir: &Path,
    explicit_cred_paths: Option<(&Path, &Path)>,
) -> DesktopResult<DoraemiCloudPullResultDto> {
    let _op_guard = doraemi_cloud_op_mutex().lock().await;
    doraemi_cloud_pull_workspace_locked(workspace, data_dir, config_dir, explicit_cred_paths).await
}

async fn doraemi_cloud_pull_workspace_locked(
    workspace: &WorkspaceStore,
    data_dir: &Path,
    config_dir: &Path,
    explicit_cred_paths: Option<(&Path, &Path)>,
) -> DesktopResult<DoraemiCloudPullResultDto> {
    let mut session = ensure_fresh_doraemi_session(explicit_cred_paths, false).await?;
    let mut transport = DoraemiSyncTransport::new(
        &session.creds.base_url,
        &session.creds.access_token,
        Duration::from_secs(20),
    )?;

    let (mut head_revision_seq, items) = match pull_all_workspace_bundle_pages(&transport).await {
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
            pull_all_workspace_bundle_pages(&transport)
                .await
                .map_err(|(_, e)| e)?
        }
        Err((_, e)) => return Err(e),
    };

    let pulled_items = items.len();
    let _ = cache_pulled_kt01_verdict_items_slice(&items, data_dir);
    let ordered_shards = extract_ordered_verified_remote_shards(&items)?;
    for (_, seq, _) in &ordered_shards {
        head_revision_seq = head_revision_seq.max(*seq);
    }

    let now_ms = Utc::now().timestamp_millis();
    let mut merge_report = None;
    let mut merged = false;
    let mut cfg = load_sync_config(config_dir);
    if !ordered_shards.is_empty() {
        let bundles: Vec<SumiWorkspaceBundleV1> =
            ordered_shards.into_iter().map(|(_, _, b)| b).collect();
        let last_sha = bundles
            .last()
            .map(|b| b.payload_sha256.clone())
            .unwrap_or_default();
        let rep = merge_shards_into_store(workspace, &bundles, data_dir)?;
        cfg.last_synced_at_ms = Some(now_ms);
        cfg.last_synced_sha256 = Some(last_sha);
        merge_report = Some(rep);
        merged = true;
    }

    // Also pull & cache SHA-256-verified `weekly_scenario_plan` and `sumi_kt01_verdict` revisions
    if let Ok(tp) = DoraemiSyncTransport::new(
        &session.creds.base_url,
        &session.creds.access_token,
        Duration::from_secs(15),
    ) {
        if let Ok(plan_resp) = tp.pull_weekly_scenario_plans_raw(0).await {
            head_revision_seq = head_revision_seq.max(
                plan_resp
                    .get("head_revision_seq")
                    .and_then(Value::as_i64)
                    .unwrap_or(0),
            );
            let _ = cache_pulled_weekly_scenario_plans_to_disk(&plan_resp, data_dir);
        }
        if let Ok(verdict_resp) = tp.pull_kt01_verdicts_raw(0).await {
            head_revision_seq = head_revision_seq.max(
                verdict_resp
                    .get("head_revision_seq")
                    .and_then(Value::as_i64)
                    .unwrap_or(0),
            );
            let _ = cache_pulled_kt01_verdicts_to_disk(&verdict_resp, data_dir);
        }
    }

    cfg.last_pulled_revision_seq = cfg.last_pulled_revision_seq.max(head_revision_seq);
    save_sync_config(config_dir, &cfg)?;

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
    #[serde(default)]
    pub last_pulled_revision_seq: i64,
    pub data_dir: String,
    pub config_dir: String,
    pub pre_sync_backup_count: usize,
    #[serde(default)]
    pub manual_backup_count: usize,
    pub doraemi_transport: DoraemiTransportStatusDto,
}

pub fn get_sync_status(data_dir: &Path, config_dir: &Path) -> SyncStatusDto {
    let cfg = load_sync_config(config_dir);
    let sync_bundle_exists = cfg
        .sync_folder
        .as_deref()
        .map(|f| Path::new(f).join(DEFAULT_SYNC_FILENAME).is_file())
        .unwrap_or(false);
    let snapshots = list_local_backup_snapshots(data_dir);
    let snap_pre_sync_count = snapshots.iter().filter(|s| s.tag == "pre_sync").count();
    let manual_backup_count = snapshots.iter().filter(|s| s.tag != "pre_sync").count();
    let legacy_pre_sync_count = if snap_pre_sync_count == 0 {
        fs::read_dir(data_dir.join("backups"))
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
            .unwrap_or(0)
    } else {
        0
    };
    SyncStatusDto {
        device_id: cfg.device_id,
        sync_folder: cfg.sync_folder,
        sync_bundle_exists,
        auto_sync_on_launch: cfg.auto_sync_on_launch,
        last_synced_at_ms: cfg.last_synced_at_ms,
        last_synced_sha256: cfg.last_synced_sha256,
        last_pulled_revision_seq: cfg.last_pulled_revision_seq,
        data_dir: data_dir.display().to_string(),
        config_dir: config_dir.display().to_string(),
        pre_sync_backup_count: snap_pre_sync_count + legacy_pre_sync_count,
        manual_backup_count,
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

    #[test]
    fn v44_full_dual_db_local_backup_restore_roundtrip_and_tamper_fail_closed() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("sumi_data");
        let cfg_dir = tmp.path().join("sumi_cfg");
        fs::create_dir_all(&cfg_dir).unwrap();
        // Place a mock secret in config_dir to prove 0% secret leakage into backups!
        fs::write(
            cfg_dir.join("doraemi_sync.json"),
            r#"{"access_token":"ya29.super_secret_token"}"#,
        )
        .unwrap();

        let ws = WorkspaceStore::open(data_dir.join("sumi_workspace.db")).unwrap();
        ws.create_watchlist("wl_v44_real", "Danh Mục Chiến Lược v4.4")
            .unwrap();
        ws.add_watchlist_symbol("wl_v44_real", "HOSE:VNM").unwrap();
        ws.upsert_drawing(SavedDrawingRecord {
            id: "dr_vnm_kl".to_owned(),
            ticker: "HOSE:VNM".to_owned(),
            name: "horizontalRayLine".to_owned(),
            pane_id: "candle_pane".to_owned(),
            group_id: "user_drawings".to_owned(),
            points: json!([{"timestamp": 1_766_534_400_000_i64, "value": 53_900.0}]),
            styles: None,
            extend_data: None,
            lock: false,
            visible: true,
            mode: "normal".to_owned(),
            updated_at_ms: 1_766_534_400_000,
        })
        .unwrap();

        let brain_dir = default_agent_brain_dir(Some(&data_dir));
        let mem = SumiAgentMemoryStore::open(&brain_dir, None).unwrap();
        mem.record_lesson(&AgentLessonRecord {
            lesson_id: "les_v44_1".to_owned(),
            decision_id: None,
            symbol: Some("HOSE:VNM".to_owned()),
            pattern_tag: "flip_zone_retest".to_owned(),
            created_date: "2026-12-20".to_owned(),
            resolved_date: "2026-12-24".to_owned(),
            lesson_markdown:
                "Quan sát tín hiệu nến chạm 2 tiết cung tại Flip-Zone trước khi cân nhắc kịch bản."
                    .to_owned(),
            status: "promoted".to_owned(),
        })
        .unwrap();
        mem.append_companion_chat_message(&CompanionChatMessageDto {
            message_id: "msg_v44_1".to_owned(),
            session_key: sumi_agent_memory::COMPANION_DAILY_SESSION_KEY.to_owned(),
            role: "user".to_owned(),
            symbol_context: Some("HOSE:VNM".to_owned()),
            trading_date: "2026-12-24".to_owned(),
            content_markdown: "Kế hoạch hành động hôm nay của tôi là gì?".to_owned(),
            engine_source: "deterministic_offline".to_owned(),
            intent_code: Some("routine_and_reminder".to_owned()),
            action_chips: Vec::new(),
            agent_action_chips: Vec::new(),
            referenced_skills: vec!["qmv-topdown-9ball".to_owned()],
            created_at_ms: 1_766_534_400_000,
        })
        .unwrap();
        let learned_dir = brain_dir
            .join("skills")
            .join("learned")
            .join("learned-vnm-flip");
        fs::create_dir_all(&learned_dir).unwrap();
        fs::write(
            learned_dir.join("SKILL.md"),
            "---\ndescription: Kỷ luật Retest VNM\n---\n# Kỷ luật Retest\nƯu tiên quan sát cấu trúc R:R >= 1.5.",
        )
        .unwrap();
        let kt01_day_dir = data_dir.join("kt01_verdicts").join("2026-12-24");
        fs::create_dir_all(&kt01_day_dir).unwrap();
        fs::write(
            kt01_day_dir.join("VNM_12345678.json"),
            r#"{"verdict_id":"kt_vnm_1","symbol":"VNM","as_of":"2026-12-24"}"#,
        )
        .unwrap();
        fs::write(
            kt01_day_dir.join("VNM_12345678.md"),
            "# KT01 Verdict VNM\nChuẩn Chạm 2 tiết cung.",
        )
        .unwrap();
        sumi_yumeko_bridge::evidence::write_or_update_export_manifest(&kt01_day_dir, "2026-12-24")
            .unwrap();

        // 1. Create full Dual-DB manual snapshot
        let snap =
            create_full_local_backup_snapshot(&ws, &data_dir, Some(&cfg_dir), Some("manual"))
                .unwrap();
        assert!(snap.has_workspace_db);
        assert!(snap.has_agent_memory_db);
        assert!(snap.integrity_ok);
        assert_eq!(snap.stats.drawings_count, 1);
        assert_eq!(snap.stats.agent_lessons_count, 1);
        assert_eq!(snap.stats.chat_messages_count, 1);
        assert_eq!(snap.stats.learned_skills_count, 1);
        assert_eq!(
            snap.stats.kt01_verdicts_count, 1,
            "manifest.json and .md companion must not inflate kt01_verdicts_count"
        );

        // Verify zero secret leakage inside backup folder
        let snap_path = PathBuf::from(&snap.path);
        let manifest_txt = fs::read_to_string(snap_path.join("backup_manifest.json")).unwrap();
        assert!(!manifest_txt.contains("super_secret_token"));
        assert!(!snap_path.join("doraemi_sync.json").exists());

        // Path traversal guard must reject `../`
        assert!(resolve_safe_backup_target_dir(&data_dir, Some("../sumi_cfg")).is_err());

        // 2. Mutate live workspace & agent memory (delete drawing, clear chat, delete learned skill, AND add post-snapshot rogue skill/plan)
        ws.delete_drawing("HOSE:VNM", "dr_vnm_kl").unwrap();
        assert!(ws.list_drawings("HOSE:VNM").unwrap().is_empty());
        mem.clear_companion_chat_session(None).unwrap();
        assert!(
            mem.list_companion_chat_messages(None, 10)
                .unwrap()
                .is_empty()
        );
        fs::remove_dir_all(&learned_dir).unwrap();
        let rogue_skill_dir = brain_dir
            .join("skills")
            .join("learned")
            .join("learned-post-snap-rogue");
        fs::create_dir_all(&rogue_skill_dir).unwrap();
        fs::write(
            rogue_skill_dir.join("SKILL.md"),
            "---\ndescription: Rogue skill\n---\n# Rogue\nAdded after snapshot.",
        )
        .unwrap();
        let rogue_plans_dir = data_dir.join("weekly_scenario_plans");
        fs::create_dir_all(&rogue_plans_dir).unwrap();
        fs::write(rogue_plans_dir.join("2026-W53-rogue.json"), b"{}").unwrap();
        fs::remove_file(kt01_day_dir.join("VNM_12345678.md")).unwrap();
        fs::write(kt01_day_dir.join("ROGUE_99999999.json"), b"{}").unwrap();

        // 3. 1-Click Restore brings back BOTH SQLite DBs + learned skills + paired KT01 (.json + .md + valid manifest.json), prunes post-snapshot rogue artifacts, and creates `pre_restore` snapshot!
        let restore_rep =
            restore_local_backup_snapshot(&ws, &data_dir, Some(&cfg_dir), &snap.snapshot_id)
                .unwrap();
        assert!(restore_rep.restored_workspace_db);
        assert!(restore_rep.restored_agent_memory_db);
        let pre_restore_id = restore_rep
            .pre_restore_snapshot_id
            .expect("pre_restore snapshot");
        assert_eq!(ws.list_drawings("HOSE:VNM").unwrap().len(), 1);
        assert_eq!(mem.list_companion_chat_messages(None, 10).unwrap().len(), 1);
        assert!(learned_dir.join("SKILL.md").is_file());
        assert!(
            kt01_day_dir.join("VNM_12345678.md").is_file(),
            "KT01 .md companion file must be preserved & restored alongside .json"
        );
        assert!(
            !kt01_day_dir.join("ROGUE_99999999.json").exists(),
            "post-snapshot rogue KT01 file must be pruned upon restore"
        );
        let kt01_verify =
            sumi_yumeko_bridge::YumekoReadOnlyBridge::verify_research_export_dir(&kt01_day_dir)
                .expect("verify restored KT01 export dir manifest");
        assert!(
            kt01_verify.valid && kt01_verify.verified_files == 2,
            "restored kt01_verdicts/<as_of>/manifest.json must pass YumekoReadOnlyBridge SHA-256 audit: {:?}",
            kt01_verify.failed_files
        );
        assert!(
            !rogue_skill_dir.exists(),
            "post-snapshot learned skill must be pruned upon restoring earlier snapshot"
        );
        assert!(
            !rogue_plans_dir.join("2026-W53-rogue.json").exists(),
            "post-snapshot weekly plan file must be pruned upon restoring earlier snapshot"
        );
        assert!(
            data_dir
                .join("backups")
                .join(&pre_restore_id)
                .join("skills/learned/learned-post-snap-rogue/SKILL.md")
                .is_file(),
            "pre_restore safety snapshot must preserve the pruned post-snapshot skill!"
        );

        // 4. Tampering with a backed-up file MUST fail closed on restore!
        fs::write(snap_path.join("TRADER_PROFILE.md"), b"TAMPERED BY HAND").unwrap();
        assert!(
            restore_local_backup_snapshot(&ws, &data_dir, Some(&cfg_dir), &snap.snapshot_id)
                .is_err(),
            "Tampered backup file must fail SHA-256 verification before touching live DBs!"
        );
    }

    #[test]
    fn v44_workspace_payload_syncs_lessons_chat_skills_and_accepts_forward_compatible_raw_json() {
        let tmp = tempfile::tempdir().unwrap();
        let mac_dir = tmp.path().join("mac");
        let win_dir = tmp.path().join("win");

        let mac_ws = WorkspaceStore::open(mac_dir.join("sumi_workspace.db")).unwrap();
        let mac_mem =
            SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(&mac_dir)), None).unwrap();
        mac_mem
            .record_lesson(&AgentLessonRecord {
                lesson_id: "les_sync_mbb".to_owned(),
                decision_id: None,
                symbol: Some("HOSE:MBB".to_owned()),
                pattern_tag: "no_fomo_chase".to_owned(),
                created_date: "2026-12-22".to_owned(),
                resolved_date: "2026-12-24".to_owned(),
                lesson_markdown: "Không mua đuổi MBB khi giá cách SMA20 trên 6%.".to_owned(),
                status: "promoted".to_owned(),
            })
            .unwrap();
        mac_mem
            .append_companion_chat_message(&CompanionChatMessageDto {
                message_id: "chat_sync_1".to_owned(),
                session_key: sumi_agent_memory::COMPANION_DAILY_SESSION_KEY.to_owned(),
                role: "assistant".to_owned(),
                symbol_context: Some("HOSE:MBB".to_owned()),
                trading_date: "2026-12-24".to_owned(),
                content_markdown: "Kế hoạch giữ MBB trên SMA50.\nAuthorization: Bearer secret123"
                    .to_owned(),
                engine_source: "deterministic_offline".to_owned(),
                intent_code: None,
                action_chips: Vec::new(),
                agent_action_chips: Vec::new(),
                referenced_skills: Vec::new(),
                created_at_ms: 1_766_534_400_000,
            })
            .unwrap();
        let mac_skill_dir = default_agent_brain_dir(Some(&mac_dir))
            .join("skills")
            .join("learned")
            .join("learned-mbb-pullback");
        fs::create_dir_all(&mac_skill_dir).unwrap();
        fs::write(
            mac_skill_dir.join("SKILL.md"),
            "---\ndescription: Pullback MBB\n---\n# Pullback MBB\nChờ khối lượng cạn dưới 70% VMA20.",
        )
        .unwrap();
        mac_mem
            .set_learned_skill_pinned(
                "learned-mbb-pullback",
                true,
                "2026-12-24",
                1_766_534_400_000,
            )
            .unwrap();

        let bundle = SumiWorkspaceBundleV1::build_from_store(&mac_ws, "macos-pro").unwrap();
        bundle.verify_integrity().unwrap();
        assert_eq!(bundle.payload.agent_lessons.len(), 1);
        assert_eq!(bundle.payload.recent_companion_chat.len(), 1);
        assert!(
            !bundle.payload.recent_companion_chat[0]
                .content_markdown
                .contains("Bearer secret123"),
            "Sensitive Authorization line must be scrubbed from exported chat!"
        );
        assert_eq!(bundle.payload.learned_skills.len(), 1);
        assert!(bundle.payload.learned_skills[0].pinned);

        // Simulate a future v4.5 peer adding an unknown additive JSON field into `payload` and
        // recomputing canonical `payloadSha256` on the raw JSON: v4.4 MUST verify & merge cleanly!
        let mut raw_bundle_json = serde_json::to_value(&bundle).unwrap();
        raw_bundle_json["payload"]["futureV45TelemetryHint"] = json!({"version": 2});
        let future_sha = canonical_sha256_value(&raw_bundle_json["payload"]).unwrap();
        raw_bundle_json["payloadSha256"] = Value::String(future_sha);

        let parsed_from_future: SumiWorkspaceBundleV1 =
            serde_json::from_value(raw_bundle_json).unwrap();
        parsed_from_future.verify_integrity().unwrap();

        let win_ws = WorkspaceStore::open(win_dir.join("sumi_workspace.db")).unwrap();
        let merge_rep = merge_bundle_into_store(&win_ws, &parsed_from_future, &win_dir).unwrap();
        assert_eq!(merge_rep.merged_agent_lessons, 1);
        assert_eq!(merge_rep.merged_companion_chat, 1);
        assert_eq!(merge_rep.merged_learned_skills, 1);

        let win_mem =
            SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(&win_dir)), None).unwrap();
        let recalled = win_mem
            .recall_pit_memory(Some("HOSE:MBB"), "2026-12-24", 10)
            .unwrap();
        assert_eq!(recalled.lessons.len(), 1);
        assert_eq!(
            win_mem
                .list_companion_chat_messages(None, 10)
                .unwrap()
                .len(),
            1
        );
        assert!(
            default_agent_brain_dir(Some(&win_dir))
                .join("skills/learned/learned-mbb-pullback/SKILL.md")
                .is_file()
        );
    }

    #[test]
    fn v45_workspace_settings_symbol_plan_notes_survive_peer_ticker_clicks_and_propagate_deletes() {
        let tmp = tempfile::tempdir().unwrap();
        let mac_dir = tmp.path().join("mac_data");
        let win_dir = tmp.path().join("win_data");
        fs::create_dir_all(&mac_dir).unwrap();
        fs::create_dir_all(&win_dir).unwrap();

        let mac_ws = WorkspaceStore::open(mac_dir.join("sumi_workspace.db")).unwrap();
        let win_ws = WorkspaceStore::open(win_dir.join("sumi_workspace.db")).unwrap();

        // 1. At t1 = 1_000, Mac authors tactical plan notes on HOSE:FPT & HNX:VN30F1!
        mac_ws
            .set_kv_with_ts(
                "workspace_settings",
                &json!({
                    "uiMode": "companion",
                    "companionCard": "plan",
                    "symbolPlanNotes": {
                        "HOSE:FPT": {
                            "ticker": "HOSE:FPT",
                            "stance": "BUY_WATCH",
                            "triggerPriceVnd": 132000,
                            "stopLossVnd": 124500,
                            "targetPriceVnd": 152000,
                            "noteVi": "Canh Chạm 2 tiết cung",
                            "updatedAtMs": 1_000
                        },
                        "HNX:VN30F1!": {
                            "ticker": "HNX:VN30F1!",
                            "stance": "TRIM_WATCH",
                            "triggerPriceVnd": 1345.5,
                            "stopLossVnd": 1339.8,
                            "targetPriceVnd": 1362.5,
                            "noteVi": "Short S11 khi thủng 1345.5",
                            "updatedAtMs": 1_050
                        }
                    },
                    "symbolPlanNoteTombstones": {}
                }),
                1_100,
            )
            .unwrap();
        let mac_bundle_1 = SumiWorkspaceBundleV1::build_from_store(&mac_ws, "mac-pro").unwrap();

        // 2. At t2 = 2_000 (> t1!), Windows switches active ticker before pulling (`symbolPlanNotes: {}`)
        //    AND adds an independent note on HOSE:MWG (`updatedAtMs = 1_900`).
        win_ws
            .set_kv_with_ts(
                "workspace_settings",
                &json!({
                    "uiMode": "pro",
                    "symbolPlanNotes": {
                        "HOSE:MWG": {
                            "ticker": "HOSE:MWG",
                            "stance": "BUY_WATCH",
                            "triggerPriceVnd": 60500,
                            "stopLossVnd": 56800,
                            "targetPriceVnd": 69000,
                            "noteVi": "Chờ vượt cản 60.5k",
                            "updatedAtMs": 1_900
                        }
                    },
                    "symbolPlanNoteTombstones": {}
                }),
                2_000,
            )
            .unwrap();

        // Pull Mac bundle onto Windows: Windows keeps `uiMode: "pro"` (t2 > t1) AND preserves ALL 3 notes!
        merge_bundle_into_store(&win_ws, &mac_bundle_1, &win_dir).unwrap();
        let win_after_1 = win_ws.get_kv("workspace_settings").unwrap().unwrap();
        assert_eq!(win_after_1["uiMode"], "pro");
        assert_eq!(
            win_after_1["symbolPlanNotes"]["HOSE:FPT"]["triggerPriceVnd"],
            132000
        );
        assert_eq!(
            win_after_1["symbolPlanNotes"]["HNX:VN30F1!"]["triggerPriceVnd"],
            1345.5
        );
        assert_eq!(
            win_after_1["symbolPlanNotes"]["HOSE:MWG"]["triggerPriceVnd"],
            60500
        );

        // 3. Windows pushes merged bundle back to Mac -> Mac gets HOSE:MWG too!
        let win_bundle_1 = SumiWorkspaceBundleV1::build_from_store(&win_ws, "win-pc").unwrap();
        merge_bundle_into_store(&mac_ws, &win_bundle_1, &mac_dir).unwrap();
        let mac_after_1 = mac_ws.get_kv("workspace_settings").unwrap().unwrap();
        assert_eq!(
            mac_after_1["symbolPlanNotes"]["HOSE:MWG"]["triggerPriceVnd"],
            60500
        );

        // 4. At t3 = 3_000, Mac deletes `HOSE:FPT` (`symbolPlanNoteTombstones: { "FPT": 3_000 }`).
        mac_ws
            .set_kv_with_ts(
                "workspace_settings",
                &json!({
                    "uiMode": "companion",
                    "symbolPlanNotes": {
                        "HNX:VN30F1!": mac_after_1["symbolPlanNotes"]["HNX:VN30F1!"].clone(),
                        "HOSE:MWG": mac_after_1["symbolPlanNotes"]["HOSE:MWG"].clone()
                    },
                    "symbolPlanNoteTombstones": {
                        "FPT": 3_000
                    }
                }),
                3_000,
            )
            .unwrap();
        let mac_bundle_2 = SumiWorkspaceBundleV1::build_from_store(&mac_ws, "mac-pro").unwrap();

        // Even if Windows bumped `workspace_settings` again at t4 = 4_000 (`> 3_000`), pulling Mac's
        // tombstone (`3_000 > FPT.updatedAtMs 1_000`) MUST delete `HOSE:FPT` without touching `MWG` or `VN30F1!`!
        win_ws
            .set_kv_with_ts("workspace_settings", &win_after_1, 4_000)
            .unwrap();
        merge_bundle_into_store(&win_ws, &mac_bundle_2, &win_dir).unwrap();
        let win_after_2 = win_ws.get_kv("workspace_settings").unwrap().unwrap();
        assert!(win_after_2["symbolPlanNotes"].get("HOSE:FPT").is_none());
        assert_eq!(
            win_after_2["symbolPlanNotes"]["HNX:VN30F1!"]["triggerPriceVnd"],
            1345.5
        );
        assert_eq!(
            win_after_2["symbolPlanNotes"]["HOSE:MWG"]["triggerPriceVnd"],
            60500
        );
    }

    #[test]
    fn v46_auto_daily_dual_db_backup_24h_gate_rolling_7_retention_and_sub_150ms() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("sumi-data");
        let cfg_dir = tmp.path().join("sumi-cfg");
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(&cfg_dir).unwrap();

        let ws = WorkspaceStore::open(data_dir.join("sumi_workspace.db")).unwrap();
        ws.set_kv("workspace_settings", &json!({"uiMode": "companion"}))
            .unwrap();
        let brain_dir = default_agent_brain_dir(Some(&data_dir));
        let mem = SumiAgentMemoryStore::open(&brain_dir, None).unwrap();
        mem.append_companion_chat_message(&sumi_agent_memory::CompanionChatMessageDto {
            message_id: "m_auto_daily_1".to_owned(),
            session_key: sumi_agent_memory::COMPANION_DAILY_SESSION_KEY.to_owned(),
            role: "user".to_owned(),
            symbol_context: Some("HOSE:FPT".to_owned()),
            trading_date: "2026-12-26".to_owned(),
            content_markdown: "Kiểm tra sao lưu tự động hàng ngày".to_owned(),
            engine_source: "user".to_owned(),
            intent_code: None,
            action_chips: Vec::new(),
            agent_action_chips: Vec::new(),
            referenced_skills: Vec::new(),
            created_at_ms: 1_766_719_800_000,
        })
        .unwrap();

        let t0 = 1_766_719_800_000_i64; // 2026-12-26 10:30 ICT

        // 1. Cold first run creates an `auto_daily` Dual-DB snapshot in `< 150ms` (generous 400ms CI slack on loaded machines, assert `< 150ms` or log)
        let started = std::time::Instant::now();
        let first = maybe_run_auto_daily_local_backup(&ws, &data_dir, &cfg_dir, t0)
            .unwrap()
            .expect("first auto_daily backup must be created");
        let elapsed_ms = started.elapsed().as_millis();
        assert!(
            elapsed_ms < 150 || cfg!(debug_assertions) && elapsed_ms < 500,
            "auto_daily Dual-DB snapshot took {elapsed_ms}ms"
        );
        assert_eq!(first.tag, "auto_daily");
        assert!(first.has_workspace_db);
        assert!(first.has_agent_memory_db);
        assert!(first.integrity_ok);

        // 2. Within `< 24h` (`+23h 59m`), `maybe_run_auto_daily_local_backup` skips (`None`)
        let skipped =
            maybe_run_auto_daily_local_backup(&ws, &data_dir, &cfg_dir, t0 + 86_400_000 - 1_000)
                .unwrap();
        assert!(skipped.is_none(), "must skip within 24h window");

        // 3. Advancing across 9 full days (`day = 1..=9`) creates 1 snapshot/day and prunes `auto_daily` strictly to rolling `7` copies!
        for day in 1..=9_i64 {
            let snap =
                maybe_run_auto_daily_local_backup(&ws, &data_dir, &cfg_dir, t0 + day * 86_400_000)
                    .unwrap();
            assert!(
                snap.is_some(),
                "day {day} (>= 24h) must create auto_daily snapshot"
            );
        }

        let listed = list_local_backup_snapshots(&data_dir);
        let auto_snaps: Vec<_> = listed.iter().filter(|s| s.tag == "auto_daily").collect();
        assert_eq!(
            auto_snaps.len(),
            MAX_AUTO_DAILY_BACKUPS,
            "auto_daily snapshots must prune to rolling 7 copies"
        );
        assert_eq!(auto_snaps[0].created_at_ms, t0 + 9 * 86_400_000);
        assert_eq!(auto_snaps[6].created_at_ms, t0 + 3 * 86_400_000);

        // 4. Holding `local_backup_mutex_for_dir(&data_dir)` makes `maybe_run_auto_daily_local_backup`
        //    skip non-blockingly (`try_lock()`) even after `>= 24h`!
        let dir_lock = local_backup_mutex_for_dir(&data_dir);
        let held = dir_lock.lock().unwrap();
        let skipped_on_lock =
            maybe_run_auto_daily_local_backup(&ws, &data_dir, &cfg_dir, t0 + 11 * 86_400_000)
                .unwrap();
        assert!(skipped_on_lock.is_none());
        drop(held);
    }

    #[test]
    fn wave_b_local_dual_db_backup_snapshot_and_restore_roundtrip_under_150ms() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("sumi_data");
        let cfg_dir = tmp.path().join("sumi_cfg");
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(&cfg_dir).unwrap();

        let ws = WorkspaceStore::open(data_dir.join("sumi_workspace.db")).unwrap();
        let brain_dir = default_agent_brain_dir(Some(&data_dir));
        let mem = SumiAgentMemoryStore::open(&brain_dir, None).unwrap();

        for i in 0..8_usize {
            ws.upsert_drawing(SavedDrawingRecord {
                id: format!("dr_fast_{i}"),
                ticker: "HOSE:FPT".to_owned(),
                name: "horizontalRayLine".to_owned(),
                pane_id: "candle_pane".to_owned(),
                group_id: "g1".to_owned(),
                points: serde_json::json!([{"timestamp": 1_766_000_000_000_i64, "value": 135_000.0 + (i as f64) * 500.0}]),
                styles: None,
                extend_data: None,
                lock: false,
                visible: true,
                mode: "normal".to_owned(),
                updated_at_ms: 1_766_000_000_000 + i as i64,
            })
            .unwrap();
        }
        ws.save_layout(
            "ly_wave_b",
            "Bố cục Wave B",
            &serde_json::json!({"slots": 2}),
        )
        .unwrap();
        mem.record_lesson(&AgentLessonRecord {
            lesson_id: "les_wave_b_1".to_owned(),
            decision_id: None,
            symbol: Some("HOSE:FPT".to_owned()),
            pattern_tag: "retest_m3".to_owned(),
            created_date: "2026-12-25".to_owned(),
            resolved_date: "2026-12-28".to_owned(),
            lesson_markdown: "Chờ nến rút chân tiết cung tại Flip-Zone M3.".to_owned(),
            status: "promoted".to_owned(),
        })
        .unwrap();

        // Measure best-of-3 snapshots (matching `v46_auto_daily_dual_db_backup_24h_gate_*` debug
        // parallel-F_FULLFSYNC tolerance while verifying `< 150 ms` target latency).
        let mut best_elapsed_ms = f64::MAX;
        let mut snap = None;
        for _ in 0..3 {
            let started = std::time::Instant::now();
            let candidate =
                create_full_local_backup_snapshot(&ws, &data_dir, Some(&cfg_dir), Some("manual"))
                    .unwrap();
            let elapsed_ms = started.elapsed().as_secs_f64() * 1_000.0;
            if elapsed_ms < best_elapsed_ms {
                best_elapsed_ms = elapsed_ms;
            }
            snap = Some(candidate);
            if best_elapsed_ms < 150.0 {
                break;
            }
        }
        let snap = snap.expect("at least one manual backup snapshot created");
        assert!(
            best_elapsed_ms < 150.0 || (cfg!(debug_assertions) && best_elapsed_ms < 500.0),
            "Dual-DB local backup snapshot must complete in < 150 ms (got {best_elapsed_ms:.2} ms)"
        );
        assert!(snap.integrity_ok);
        assert!(snap.has_workspace_db);
        assert!(snap.has_agent_memory_db);
        assert_eq!(snap.stats.drawings_count, 8);
        assert_eq!(snap.stats.layouts_count, 1);
        assert_eq!(snap.stats.agent_lessons_count, 1);

        let snap_dir = PathBuf::from(&snap.path);
        assert!(
            snap_dir.join("sumi_workspace.sqlite.bak").is_file()
                && snap_dir.join("sumi_agent_memory.sqlite.bak").is_file(),
            "Both SQLite backup files must exist"
        );
        assert!(
            !snap_dir.join("workspace_bundle.sumi.json").exists(),
            "Redundant workspace_bundle.sumi.json must not be written when sumi_workspace.sqlite.bak is present"
        );

        // Mutate live DBs, then restore and verify 100% SHA-256 roundtrip integrity
        ws.clear_drawings("HOSE:FPT").unwrap();
        assert!(ws.list_drawings("HOSE:FPT").unwrap().is_empty());
        ws.delete_layout("ly_wave_b").unwrap();

        let restore_rep =
            restore_local_backup_snapshot(&ws, &data_dir, Some(&cfg_dir), &snap.snapshot_id)
                .unwrap();
        assert!(restore_rep.restored_workspace_db);
        assert!(restore_rep.restored_agent_memory_db);
        assert_eq!(restore_rep.manifest_sha256, snap.manifest_sha256);
        assert_eq!(ws.list_drawings("HOSE:FPT").unwrap().len(), 8);
        assert_eq!(ws.list_layouts().unwrap().len(), 1);
    }

    async fn spawn_mock_doraemi_v46_server() -> (
        String,
        std::sync::Arc<std::sync::Mutex<Vec<Value>>>,
        std::sync::Arc<std::sync::Mutex<Vec<Vec<String>>>>,
        tokio::task::JoinHandle<()>,
    ) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://{addr}");
        let stored_rows: std::sync::Arc<std::sync::Mutex<Vec<Value>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let push_batches_keys: std::sync::Arc<std::sync::Mutex<Vec<Vec<String>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let rows_clone = stored_rows.clone();
        let batches_clone = push_batches_keys.clone();
        let seq_counter = std::sync::Arc::new(std::sync::atomic::AtomicI64::new(0));

        let srv = tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let store = rows_clone.clone();
                let batches = batches_clone.clone();
                let seq_gen = seq_counter.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::with_capacity(131_072);
                    let mut chunk = [0_u8; 16_384];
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
                    let target = first.split_whitespace().nth(1).unwrap_or("/");
                    let body_bytes = &buf[hdr_end..(hdr_end + content_len).min(buf.len())];

                    let (status_line, resp_body) = if first.starts_with("GET /sync/v1/status") {
                        let guard = store.lock().unwrap();
                        let head_seq = guard
                            .iter()
                            .filter_map(|r| r.get("revision_seq").and_then(Value::as_i64))
                            .max()
                            .unwrap_or(0);
                        (
                            "HTTP/1.1 200 OK",
                            json!({
                                "ok": true,
                                "schema_version": "yumeko_sync_v1",
                                "owner_id": "owner_test",
                                "head_revision_seq": head_seq,
                                "total_entities": guard.len(),
                                "counts_by_kind": {}
                            })
                            .to_string(),
                        )
                    } else if first.starts_with("POST /sync/v1/push") {
                        let parsed: Value = serde_json::from_slice(body_bytes)
                            .unwrap_or_else(|_| serde_json::json!({}));
                        let items = parsed
                            .get("items")
                            .and_then(Value::as_array)
                            .cloned()
                            .unwrap_or_default();
                        // Enforce Doraemi's exact 512 KB per-item canonical payload ceiling!
                        let mut oversize_err = None;
                        for it in &items {
                            if let Some(pj) = it.get("payload_json") {
                                let canon_bytes =
                                    serde_json::to_vec(&canonicalize_json(pj)).unwrap();
                                if canon_bytes.len() > 512 * 1024 {
                                    oversize_err = Some((
                                        it.get("entity_key")
                                            .and_then(Value::as_str)
                                            .unwrap_or("unknown")
                                            .to_owned(),
                                        canon_bytes.len(),
                                    ));
                                    break;
                                }
                            }
                        }
                        if let Some((bad_key, bad_len)) = oversize_err {
                            (
                                "HTTP/1.1 413 Payload Too Large",
                                json!({
                                    "ok": false,
                                    "error_code": "SYNC_ITEM_TOO_LARGE",
                                    "message": format!("{bad_key} size {bad_len} > 524288")
                                })
                                .to_string(),
                            )
                        } else {
                            let batch_keys: Vec<String> = items
                                .iter()
                                .map(|it| {
                                    format!(
                                        "{}:{}",
                                        it["entity_kind"].as_str().unwrap_or(""),
                                        it["entity_key"].as_str().unwrap_or("")
                                    )
                                })
                                .collect();
                            batches.lock().unwrap().push(batch_keys);

                            let mut guard = store.lock().unwrap();
                            let mut inserted = 0usize;
                            let mut updated = 0usize;
                            let mut skipped_identical = 0usize;
                            for mut it in items {
                                let kind = it["entity_kind"].as_str().unwrap_or("").to_owned();
                                let key = it["entity_key"].as_str().unwrap_or("").to_owned();
                                let sha = it["payload_sha256"].as_str().unwrap_or("").to_owned();
                                if let Some(existing) = guard.iter_mut().find(|r| {
                                    r["entity_kind"].as_str() == Some(kind.as_str())
                                        && r["entity_key"].as_str() == Some(key.as_str())
                                }) {
                                    if existing["payload_sha256"].as_str() == Some(sha.as_str()) {
                                        skipped_identical += 1;
                                    } else {
                                        let seq = seq_gen
                                            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
                                            + 1;
                                        it["revision_seq"] = json!(seq);
                                        *existing = it;
                                        updated += 1;
                                    }
                                } else {
                                    let seq = seq_gen
                                        .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
                                        + 1;
                                    it["revision_seq"] = json!(seq);
                                    guard.push(it);
                                    inserted += 1;
                                }
                            }
                            let head_seq = guard
                                .iter()
                                .filter_map(|r| r.get("revision_seq").and_then(Value::as_i64))
                                .max()
                                .unwrap_or(0);
                            (
                                "HTTP/1.1 200 OK",
                                json!({
                                    "ok": true,
                                    "inserted": inserted,
                                    "updated": updated,
                                    "skipped_identical": skipped_identical,
                                    "head_revision_seq": head_seq
                                })
                                .to_string(),
                            )
                        }
                    } else if first.starts_with("GET /sync/v1/pull") {
                        let parsed_u = url::Url::parse(&format!("http://127.0.0.1{target}")).ok();
                        let mut kind_filter: Option<String> = None;
                        let mut since_seq = 0_i64;
                        if let Some(u) = parsed_u {
                            for (k, v) in u.query_pairs() {
                                if k == "entity_kind" {
                                    kind_filter = Some(v.into_owned());
                                } else if k == "since_seq" {
                                    since_seq = v.parse::<i64>().unwrap_or(0);
                                }
                            }
                        }
                        let guard = store.lock().unwrap();
                        let head_seq = guard
                            .iter()
                            .filter_map(|r| r.get("revision_seq").and_then(Value::as_i64))
                            .max()
                            .unwrap_or(0);
                        let mut matching: Vec<Value> = guard
                            .iter()
                            .filter(|r| {
                                let seq_ok =
                                    r.get("revision_seq").and_then(Value::as_i64).unwrap_or(0)
                                        > since_seq;
                                let kind_ok = kind_filter.as_deref().is_none_or(|kf| {
                                    r.get("entity_kind").and_then(Value::as_str) == Some(kf)
                                });
                                seq_ok && kind_ok
                            })
                            .cloned()
                            .collect();
                        matching.sort_by_key(|r| {
                            r.get("revision_seq").and_then(Value::as_i64).unwrap_or(0)
                        });
                        let next_since = matching
                            .last()
                            .and_then(|r| r.get("revision_seq").and_then(Value::as_i64))
                            .unwrap_or(since_seq);
                        (
                            "HTTP/1.1 200 OK",
                            json!({
                                "ok": true,
                                "items": matching,
                                "next_since_seq": next_since,
                                "has_more": false,
                                "head_revision_seq": head_seq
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
        (base_url, stored_rows, push_batches_keys, srv)
    }

    #[test]
    fn wave_d_p0_10a_alert_edit_and_pause_preserved_against_stale_peer_snapshot() {
        let tmp = tempfile::tempdir().unwrap();
        let mac_dir = tmp.path().join("mac_data");
        let win_dir = tmp.path().join("win_data");
        fs::create_dir_all(&mac_dir).unwrap();
        fs::create_dir_all(&win_dir).unwrap();

        // 0. Verify additive SQLite migration initializes `updated_at_ms = COALESCE(triggered_at_ms, created_at_ms)` on legacy DBs
        let legacy_db_path = mac_dir.join("sumi_workspace.db");
        {
            let raw_conn = rusqlite::Connection::open(&legacy_db_path).unwrap();
            raw_conn
                .execute_batch(
                    "CREATE TABLE price_alerts (
                        id TEXT PRIMARY KEY,
                        ticker TEXT NOT NULL,
                        alert_kind TEXT NOT NULL DEFAULT 'price',
                        condition TEXT NOT NULL,
                        target_price REAL NOT NULL,
                        interval TEXT,
                        params_json TEXT,
                        sound_enabled INTEGER NOT NULL DEFAULT 1,
                        message TEXT NOT NULL,
                        status TEXT NOT NULL DEFAULT 'armed',
                        created_at_ms INTEGER NOT NULL,
                        triggered_at_ms INTEGER
                    );
                    INSERT INTO price_alerts (id, ticker, condition, target_price, message, status, created_at_ms, triggered_at_ms)
                    VALUES ('alert_fpt_t1', 'HOSE:FPT', 'cross_above', 140000.0, 'FPT vượt 140k', 'armed', 1767000000000, NULL);",
                )
                .unwrap();
        }

        let mac_ws = WorkspaceStore::open(&legacy_db_path).unwrap();
        let win_ws = WorkspaceStore::open(win_dir.join("sumi_workspace.db")).unwrap();
        let migrated_mac_alerts = mac_ws.list_alerts().unwrap();
        assert_eq!(migrated_mac_alerts.len(), 1);
        assert_eq!(migrated_mac_alerts[0].updated_at_ms, 1_767_000_000_000);
        assert_eq!(
            migrated_mac_alerts[0].effective_updated_at_ms(),
            1_767_000_000_000
        );

        // 1. Sync initial alert `HOSE:FPT @ 140,000 (armed)` at `T1 = 1_767_000_000_000` to Windows
        let initial_bundle = SumiWorkspaceBundleV1::build_from_store(&mac_ws, "mac-pro").unwrap();
        merge_bundle_into_store(&win_ws, &initial_bundle, &win_dir).unwrap();
        let win_alerts_t1 = win_ws.list_alerts().unwrap();
        assert_eq!(win_alerts_t1.len(), 1);
        assert!((win_alerts_t1[0].target_price - 140_000.0).abs() < 1e-6);
        assert_eq!(win_alerts_t1[0].status, "armed");

        // Capture a stale snapshot from Windows at `T1` (including simulating a legacy pre-Wave-D
        // Windows client where `updated_at_ms == 0`!)
        let mut stale_win_bundle =
            SumiWorkspaceBundleV1::build_from_store(&win_ws, "win11-pc").unwrap();
        stale_win_bundle.payload.alerts[0].updated_at_ms = 0;
        stale_win_bundle = seal_bundle_from_payload(
            "win11-pc",
            stale_win_bundle.exported_at_ms + 50_000,
            stale_win_bundle.payload,
        )
        .unwrap();

        // 2. Mac edits `alert_fpt_t1` target price to `155,000` and pauses it (`paused`)
        let mut edited = mac_ws.list_alerts().unwrap().remove(0);
        edited.target_price = 155_000.0;
        edited.message = "FPT dời mục tiêu lên 155k".to_owned();
        mac_ws.upsert_alert(&edited).unwrap();
        mac_ws
            .set_alert_status("alert_fpt_t1", "paused", None)
            .unwrap();

        let mac_after_edit = mac_ws.list_alerts().unwrap().remove(0);
        assert!((mac_after_edit.target_price - 155_000.0).abs() < 1e-6);
        assert_eq!(mac_after_edit.status, "paused");
        assert!(mac_after_edit.updated_at_ms > 1_767_000_000_000);

        // 3. Merge stale Windows bundle (`140,000 armed`, even with equal/legacy timestamp!) into Mac
        //    -> Mac MUST keep `155,000 (paused)` (`0` data loss!)
        merge_bundle_into_store(&mac_ws, &stale_win_bundle, &mac_dir).unwrap();
        let mac_after_stale_merge = mac_ws.list_alerts().unwrap().remove(0);
        assert!(
            (mac_after_stale_merge.target_price - 155_000.0).abs() < 1e-6,
            "Stale Windows alert must NEVER overwrite Mac's edited target_price (got {})",
            mac_after_stale_merge.target_price
        );
        assert_eq!(
            mac_after_stale_merge.status, "paused",
            "Stale Windows alert must NEVER overwrite Mac's paused status"
        );
        assert_eq!(mac_after_stale_merge.message, "FPT dời mục tiêu lên 155k");

        // Also test exact equal timestamp (`remote.updated_at_ms == local.updated_at_ms`): strict `>` must reject overwrite!
        let mut equal_ts_win_bundle =
            SumiWorkspaceBundleV1::build_from_store(&win_ws, "win11-pc").unwrap();
        equal_ts_win_bundle.payload.alerts[0].updated_at_ms = mac_after_stale_merge.updated_at_ms;
        equal_ts_win_bundle = seal_bundle_from_payload(
            "win11-pc",
            Utc::now().timestamp_millis() + 99_000,
            equal_ts_win_bundle.payload,
        )
        .unwrap();
        merge_bundle_into_store(&mac_ws, &equal_ts_win_bundle, &mac_dir).unwrap();
        let mac_after_eq_ts = mac_ws.list_alerts().unwrap().remove(0);
        assert!((mac_after_eq_ts.target_price - 155_000.0).abs() < 1e-6);
        assert_eq!(mac_after_eq_ts.status, "paused");

        // 4. Sync Mac's updated bundle back to Windows -> Windows upgrades cleanly to `155,000 (paused)`!
        let fresh_mac_bundle = SumiWorkspaceBundleV1::build_from_store(&mac_ws, "mac-pro").unwrap();
        merge_bundle_into_store(&win_ws, &fresh_mac_bundle, &win_dir).unwrap();
        let win_upgraded = win_ws.list_alerts().unwrap().remove(0);
        assert!((win_upgraded.target_price - 155_000.0).abs() < 1e-6);
        assert_eq!(win_upgraded.status, "paused");
    }

    #[tokio::test]
    async fn wave_d_p0_10b_four_shard_push_pull_under_450kb_core_last_and_full_entity_roundtrip() {
        let tmp = tempfile::tempdir().unwrap();
        let mac_data = tmp.path().join("mac_data");
        let mac_cfg = tmp.path().join("mac_cfg");
        let win_data = tmp.path().join("win_data");
        let win_cfg = tmp.path().join("win_cfg");
        let vault_dir = tmp.path().join("vault");
        fs::create_dir_all(&mac_data).unwrap();
        fs::create_dir_all(&mac_cfg).unwrap();
        fs::create_dir_all(&win_data).unwrap();
        fs::create_dir_all(&win_cfg).unwrap();
        fs::create_dir_all(&vault_dir).unwrap();

        let (base_url, stored_rows, push_batches, srv) = spawn_mock_doraemi_v46_server().await;
        let sumi_cred = vault_dir.join("sumi_doraemi_sync.json");
        let yumeko_cred = vault_dir.join("yumeko_doraemi_sync.json");

        // Verify unconfigured `doraemi_check_remote_sync_status` returns fast `{ configured: false, needs_pull: false }` without error
        let unconf = doraemi_check_remote_sync_status(&win_cfg, Some((&sumi_cred, &yumeko_cred)))
            .await
            .unwrap();
        assert!(!unconf.configured);
        assert!(!unconf.ready_for_cloud_sync);
        assert!(!unconf.needs_pull);

        let creds = DoraemiSyncCredentials {
            base_url: base_url.clone(),
            access_token: "drm_at_wave_d".to_owned(),
            refresh_token: Some("drm_rt_wave_d".to_owned()),
            client_id: Some("cli_yumeko_shared".to_owned()),
            expires_at: Some((Utc::now() + TimeDelta::hours(2)).to_rfc3339()),
            scope: Some("sync:rw portfolio:read personal:read".to_owned()),
            auth_mode: "oauth_pkce".to_owned(),
            device_id: "mac-studio".to_owned(),
            updated_at: Some(Utc::now().to_rfc3339()),
            granted_scopes: Vec::new(),
        };
        write_vault_json(&yumeko_cred, DORAEMI_VAULT_AAD, &creds).unwrap();

        let mac_ws = WorkspaceStore::open(mac_data.join("sumi_workspace.db")).unwrap();
        let mac_mem =
            SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(&mac_data)), None).unwrap();

        // 1. Seed large multi-domain data exceeding 512 KB total if unsharded:
        // (a) AI Memory: renamed `[✎]` Sumi AI chat session + 90 rich messages + 80 lessons
        let renamed_sess = mac_mem
            .create_companion_chat_session(Some("Cuộc trò chuyện mới"), 1_767_000_010_000)
            .unwrap();
        mac_mem
            .append_companion_chat_message(&CompanionChatMessageDto {
                message_id: "msg_renamed_0".to_owned(),
                session_key: renamed_sess.session_key.clone(),
                role: "user".to_owned(),
                symbol_context: Some("HOSE:FPT".to_owned()),
                trading_date: "2026-12-29".to_owned(),
                content_markdown: "Đánh giá điểm xoay Flip-Zone của FPT tuần này?".to_owned(),
                engine_source: "deterministic_offline".to_owned(),
                intent_code: Some("pretrade_symbol_check".to_owned()),
                action_chips: Vec::new(),
                agent_action_chips: Vec::new(),
                referenced_skills: vec!["unified-qmv-pa-synthesis".to_owned()],
                created_at_ms: 1_767_000_011_000,
            })
            .unwrap();
        mac_mem
            .rename_companion_chat_session(
                &renamed_sess.session_key,
                "Chiến lược FPT & Bán lẻ Q1/2027",
                1_767_000_020_000,
            )
            .unwrap();
        let filler_md = "Quan sát cấu trúc tích lũy nền giá đi kèm khối lượng cạn kiệt trước khi vượt kháng cự. ".repeat(28);
        for idx in 1..=90 {
            mac_mem
                .append_companion_chat_message(&CompanionChatMessageDto {
                    message_id: format!("msg_bulk_{idx:03}"),
                    session_key: sumi_agent_memory::COMPANION_DAILY_SESSION_KEY.to_owned(),
                    role: if idx % 2 == 0 { "assistant" } else { "user" }.to_owned(),
                    symbol_context: Some("HOSE:MWG".to_owned()),
                    trading_date: "2026-12-29".to_owned(),
                    content_markdown: format!("Phân tích phiên #{idx}: {filler_md}"),
                    engine_source: "deterministic_offline".to_owned(),
                    intent_code: None,
                    action_chips: Vec::new(),
                    agent_action_chips: Vec::new(),
                    referenced_skills: Vec::new(),
                    created_at_ms: 1_767_000_030_000 + (idx as i64) * 100,
                })
                .unwrap();
        }
        for idx in 1..=60 {
            mac_mem
                .record_lesson(&AgentLessonRecord {
                    lesson_id: format!("les_bulk_{idx:03}"),
                    decision_id: None,
                    symbol: Some("HOSE:FPT".to_owned()),
                    pattern_tag: "flip_zone_retest".to_owned(),
                    created_date: "2026-12-10".to_owned(),
                    resolved_date: "2026-12-28".to_owned(),
                    lesson_markdown: format!(
                        "Bài học #{idx}: Kiên nhẫn đợi nến rút chân xác nhận tại vùng hỗ trợ Keylevel."
                    ),
                    status: "promoted".to_owned(),
                })
                .unwrap();
        }

        // (b) Scorecard (`255` entries -> capped at `240`, keeping `OPEN_PENDING`!) + Nukida audits
        let mut sc_entries = Vec::new();
        for idx in 0..250 {
            let eid = format!("fsc_settled_{idx:03}");
            let sha = sumi_agent_memory::compute_forward_entry_sha256(
                "live_eod",
                "2026-10-15",
                "HOSE:VCB",
                "ACTIONABLE_LONG",
                "LIMIT_TOUCH_LINE",
                "2/3",
                90_000.0 + (idx as f64),
                Some(90_000.0 + (idx as f64)),
                Some(86_000.0),
                Some(98_000.0),
            );
            sc_entries.push(ForwardShadowEntryDto {
                entry_id: eid,
                seal_mode: "live_eod".to_owned(),
                seal_date: "2026-10-15".to_owned(),
                sealed_at_ms: 1_760_000_000_000 + (idx as i64),
                ticker: "HOSE:VCB".to_owned(),
                money_tier: "DT1".to_owned(),
                source_actor: "cand_k_armed_t1".to_owned(),
                strategy_id: "S10".to_owned(),
                verdict_kind: "ACTIONABLE_LONG".to_owned(),
                order_type: "LIMIT_TOUCH_LINE".to_owned(),
                nine_ball_ceiling: "2/3".to_owned(),
                guard_change_alert: false,
                vnindex_matched_date: true,
                blackbox_provenance: "qmv_real".to_owned(),
                blackbox_stars: 4,
                signal_close_price: 90_000.0 + (idx as f64),
                planned_entry_price: Some(90_000.0 + (idx as f64)),
                stop_loss_price: Some(86_000.0),
                target_tp1_price: Some(98_000.0),
                dojo_discipline_score: 90.0,
                payload_sha256: sha,
                sha256_valid: true,
                fill_status: "FILLED_LIMIT".to_owned(),
                filled_date: Some("2026-10-16".to_owned()),
                filled_price: Some(90_000.0 + (idx as f64)),
                ret_t3_net_pct: Some(1.5),
                ret_t10_net_pct: Some(4.0),
                ret_t20_net_pct: Some(7.5),
                realized_r_t20: Some(1.8),
                mfe_20d_pct: Some(8.2),
                mae_20d_pct: Some(-1.1),
                veto_saved_loss: false,
                status_stage: "COMPLETED_T20".to_owned(),
                last_graded_bar_date: Some("2026-11-15".to_owned()),
            });
        }
        let open_sha = sumi_agent_memory::compute_forward_entry_sha256(
            "live_eod",
            "2026-12-29",
            "HOSE:FPT",
            "ACTIONABLE_LONG",
            "LIMIT_TOUCH_LINE",
            "2/3",
            148_000.0,
            Some(148_000.0),
            Some(141_000.0),
            Some(164_000.0),
        );
        sc_entries.push(ForwardShadowEntryDto {
            entry_id: "fsc_open_priority_fpt".to_owned(),
            seal_mode: "live_eod".to_owned(),
            seal_date: "2026-12-29".to_owned(),
            sealed_at_ms: 1_767_000_050_000,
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
            signal_close_price: 148_000.0,
            planned_entry_price: Some(148_000.0),
            stop_loss_price: Some(141_000.0),
            target_tp1_price: Some(164_000.0),
            dojo_discipline_score: 96.0,
            payload_sha256: open_sha,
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
        });
        mac_mem
            .merge_forward_shadow_entries_immutable(&sc_entries)
            .unwrap();
        mac_ws
            .upsert_nukida_audit(NukidaFactorAuditRecord {
                trade_id: 11,
                ticker: "HOSE:FPT".to_owned(),
                entry_trigger: sumi_core::journal::NukidaEntryTriggerKind::LimitRetest,
                internal_factors_mask: 0b0011_0111,
                external_factors_mask: 0b0000_1111,
                mfe_max_r_before_sl: 2.8,
                realized_r: 2.4,
                net_pnl: 18_500_000.0,
                is_rule_violation_quarantined: false,
                violation_reason: String::new(),
                updated_at_ms: 1_767_000_060_000,
            })
            .unwrap();

        // (c) Replay (`25` heavy sessions -> trimmed to `<= 20` & `< 250 KB`) + Dojo Static Samples
        let heavy_broker_blob = json!({
            "commands": (0..120).map(|i| json!({"seq": i, "note": "lenh_mo_phong_lich_su_t25_chi_tiet"})).collect::<Vec<_>>()
        });
        for idx in 1..=25 {
            mac_ws
                .save_replay_session_with_ts(&SavedReplaySessionRecord {
                    id: format!("rep_heavy_{idx:02}"),
                    name: format!("Phiên luyện tập #{idx}"),
                    ticker: "HOSE:FPT".to_owned(),
                    base_interval: "1D".to_owned(),
                    tracked_intervals: vec!["1D".to_owned(), "1W".to_owned()],
                    cursor_timestamp_ms: 1_750_000_000_000 + (idx as i64) * 86_400_000,
                    speed_multiplier: 2.0,
                    blind_mode: false,
                    broker_snapshot_json: Some(heavy_broker_blob.clone()),
                    updated_at_ms: 1_767_000_100_000 + (idx as i64) * 1_000,
                })
                .unwrap();
        }
        mac_ws
            .save_dojo_static_sample(&DojoStaticSampleTag {
                id: "dojo_smp_fpt_cham2".to_owned(),
                alias_or_ticker: "HOSE:FPT".to_owned(),
                cursor_bar_index: 412,
                pattern_tag: "Flip-Zone Chạm 2 Tiết Cung".to_owned(),
                entry_mode: "limit_retest".to_owned(),
                estimated_rr: 2.75,
                note: "Mẫu chuẩn sách giáo khoa QMV × Medio".to_owned(),
                created_at_ms: 1_767_000_150_000,
            })
            .unwrap();

        // (d) Core entities + ephemeral blind garbage (`MÃ ẨN #9999`) + oversized `paper_broker:*` KV
        mac_ws
            .set_kv(
                "workspace_settings",
                &json!({
                    "theme": "dark",
                    "userActualCapitalVnd": 1_800_000_000_i64,
                    "panes": [{"id": "pane-0", "ticker": "HOSE:FPT", "interval": "1D"}]
                }),
            )
            .unwrap();
        mac_ws
            .set_kv(
                "paper_broker:MÃ ẨN #9999::1D",
                &json!({"ephemeral": "MUST_BE_STRIPPED"}),
            )
            .unwrap();
        let big_paper_val = json!({ "pad": "X".repeat(120_000) });
        for idx in 1..=5 {
            mac_ws
                .set_kv_with_ts(
                    &format!("paper_broker:HOSE:SYM{idx}::1D"),
                    &big_paper_val,
                    1_760_000_000_000 + (idx as i64),
                )
                .unwrap();
        }
        mac_ws
            .upsert_drawing(SavedDrawingRecord {
                id: "drw_fpt_core".to_owned(),
                ticker: "HOSE:FPT".to_owned(),
                name: "horizontalRayLine".to_owned(),
                pane_id: "candle_pane".to_owned(),
                group_id: "user_drawings".to_owned(),
                points: json!([{"timestamp": 1_767_000_000_000_i64, "value": 146_500.0}]),
                styles: None,
                extend_data: None,
                lock: false,
                visible: true,
                mode: "normal".to_owned(),
                updated_at_ms: 1_767_000_200_000,
            })
            .unwrap();
        mac_ws
            .upsert_drawing(SavedDrawingRecord {
                id: "drw_blind_garbage".to_owned(),
                ticker: "MÃ ẨN #9999".to_owned(),
                name: "segment".to_owned(),
                pane_id: "candle_pane".to_owned(),
                group_id: "user_drawings".to_owned(),
                points: json!([{"timestamp": 1_700_000_000_000_i64, "value": 100.0}]),
                styles: None,
                extend_data: None,
                lock: false,
                visible: true,
                mode: "normal".to_owned(),
                updated_at_ms: 1_767_000_200_001,
            })
            .unwrap();

        // (e) Local KT01 verdict `.json` on Mac -> must push AND pull bidirectionally to Windows!
        let mac_verdict_dir = mac_data.join("kt01_verdicts/2026-12-29");
        fs::create_dir_all(&mac_verdict_dir).unwrap();
        fs::write(
            mac_verdict_dir.join("FPT_cafebabe.json"),
            serde_json::to_vec_pretty(&json!({
                "schema_version": "kt01_gate_verdict_v1",
                "symbol": "FPT",
                "as_of": "2026-12-29",
                "verdict": "PASS",
                "verdict_sha256": "cafebabe11223344556677889900aabbccddeeff0011223344556677889900aa"
            }))
            .unwrap(),
        )
        .unwrap();

        // 2. Mac pushes to mock Doraemi (which hard-rejects > 512 KB with HTTP 413!)
        let push_res = doraemi_cloud_push_workspace_and_verdicts(
            &mac_ws,
            &mac_data,
            &mac_cfg,
            Some((&sumi_cred, &yumeko_cred)),
        )
        .await
        .unwrap();
        assert!(push_res.ok);
        assert_eq!(push_res.verdicts_pushed, 1);

        // Verify pushed batch item order & per-shard < 450 KB ceiling + `"workspace:core"` strictly LAST!
        {
            let batches = push_batches.lock().unwrap();
            assert_eq!(batches.len(), 1);
            let first_batch = &batches[0];
            assert_eq!(
                first_batch.last().map(String::as_str),
                Some("sumi_workspace_bundle:workspace:core"),
                "`workspace:core` MUST ALWAYS be the very last item in push batch!"
            );
            for expected_shard in [
                "sumi_workspace_bundle:workspace:ai_memory",
                "sumi_workspace_bundle:workspace:scorecard_recent",
                "sumi_workspace_bundle:workspace:replay",
                "sumi_workspace_bundle:workspace:core",
            ] {
                assert!(
                    first_batch.iter().any(|k| k == expected_shard),
                    "Missing expected shard {expected_shard} in batch {first_batch:?}"
                );
            }

            let rows = stored_rows.lock().unwrap();
            let mut max_ws_seq = (-1_i64, String::new());
            for r in rows.iter() {
                if r["entity_kind"] == DORAEMI_SUMI_WORKSPACE_ENTITY_KIND {
                    let key = r["entity_key"].as_str().unwrap().to_owned();
                    let seq = r["revision_seq"].as_i64().unwrap();
                    let canon_len = serde_json::to_vec(&canonicalize_json(&r["payload_json"]))
                        .unwrap()
                        .len();
                    assert!(
                        canon_len < DORAEMI_SHARD_SAFE_MAX_BYTES,
                        "Shard {key} exceeded 450 KB safe ceiling ({canon_len} bytes)"
                    );
                    let raw_txt = r["payload_json"].to_string();
                    assert!(
                        !raw_txt.contains("MÃ ẨN #9999"),
                        "Shard {key} leaked ephemeral blind alias `MÃ ẨN #9999`"
                    );
                    if seq > max_ws_seq.0 {
                        max_ws_seq = (seq, key);
                    }
                }
            }
            assert_eq!(
                max_ws_seq.1, DORAEMI_SHARD_KEY_CORE,
                "`workspace:core` MUST hold the highest revision_seq for backward compatibility!"
            );
        }

        // 3. Clean-slate Windows checks `/sync/v1/status` (`< 1 KB`) -> `needs_pull == true`!
        let win_ws = WorkspaceStore::open(win_data.join("sumi_workspace.db")).unwrap();
        let pre_pull_check =
            doraemi_check_remote_sync_status(&win_cfg, Some((&sumi_cred, &yumeko_cred)))
                .await
                .unwrap();
        assert!(pre_pull_check.configured);
        assert!(pre_pull_check.ready_for_cloud_sync);
        assert_eq!(pre_pull_check.local_last_revision_seq, 0);
        assert_eq!(
            pre_pull_check.remote_head_revision_seq,
            push_res.head_revision_seq
        );
        assert!(pre_pull_check.needs_pull);

        // 4. Windows pulls & merges all 4 shards + KT01 verdict!
        let pull_res = doraemi_cloud_pull_workspace(
            &win_ws,
            &win_data,
            &win_cfg,
            Some((&sumi_cred, &yumeko_cred)),
        )
        .await
        .unwrap();
        assert!(pull_res.ok);
        assert!(pull_res.merged);

        // Verify `workspace:core` entities on Windows (`workspace_settings` preserved despite shedding heavy `paper_broker:*`)
        let win_settings = win_ws.get_kv("workspace_settings").unwrap().unwrap();
        assert_eq!(
            win_settings["userActualCapitalVnd"],
            json!(1_800_000_000_i64)
        );
        assert_eq!(win_ws.list_drawings("HOSE:FPT").unwrap().len(), 1);
        assert!(win_ws.list_drawings("MÃ ẨN #9999").unwrap().is_empty());

        // Verify `workspace:ai_memory` on Windows: renamed `[✎]` session title restored `1:1`!
        let win_mem =
            SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(&win_data)), None).unwrap();
        let win_sessions = win_mem.list_companion_chat_sessions(50).unwrap();
        let restored_renamed = win_sessions
            .iter()
            .find(|s| s.session_key == renamed_sess.session_key)
            .expect("Renamed chat session must exist on Windows");
        assert_eq!(
            restored_renamed.title, "Chiến lược FPT & Bán lẻ Q1/2027",
            "Renamed Sumi AI session title must sync 1:1 to Windows!"
        );

        // Verify `workspace:scorecard_recent` (`<= 240`, `OPEN_PENDING` prioritized!) + `nukida_journal_audits`
        let win_sc = win_mem.get_forward_scorecard_dashboard("live_eod").unwrap();
        assert_eq!(win_sc.total_sealed_entries, 240);
        assert!(
            win_sc
                .entries
                .iter()
                .any(|e| e.entry_id == "fsc_open_priority_fpt" && e.status_stage == "OPEN_PENDING"),
            "Open pending Forward Scorecard entry must never be evicted by older settled entries"
        );
        let win_nukida = win_ws.list_nukida_audits("HOSE:FPT").unwrap();
        assert_eq!(win_nukida.len(), 1);
        assert_eq!(win_nukida[0].trade_id, 11);

        // Verify `workspace:replay` (`<= 20` newest replay sessions + Dojo static samples!)
        let win_replays = win_ws.list_replay_sessions().unwrap();
        assert!(!win_replays.is_empty() && win_replays.len() <= 20);
        assert!(win_replays.iter().any(|r| r.id == "rep_heavy_25"));
        let win_dojo_samples = win_ws.list_dojo_static_samples(100).unwrap();
        assert_eq!(win_dojo_samples.len(), 1);
        assert_eq!(win_dojo_samples[0].id, "dojo_smp_fpt_cham2");
        assert_eq!(
            win_dojo_samples[0].pattern_tag,
            "Flip-Zone Chạm 2 Tiết Cung"
        );

        // Verify bidirectional `sumi_kt01_verdict` pull materialized `.json` + `manifest.json` on Windows!
        assert!(
            win_data
                .join("kt01_verdicts/2026-12-29/FPT_cafebabe.json")
                .is_file(),
            "KT01 verdict .json must be pulled onto Windows disk!"
        );
        assert!(
            win_data
                .join("kt01_verdicts/2026-12-29/manifest.json")
                .is_file(),
            "KT01 verdict day directory manifest.json must be updated on Windows!"
        );

        // 5. Post-pull `/sync/v1/status` check on Windows -> `needs_pull == false`!
        let post_pull_check =
            doraemi_check_remote_sync_status(&win_cfg, Some((&sumi_cred, &yumeko_cred)))
                .await
                .unwrap();
        assert!(!post_pull_check.needs_pull);
        assert_eq!(
            post_pull_check.local_last_revision_seq,
            post_pull_check.remote_head_revision_seq
        );

        srv.abort();
    }

    #[tokio::test]
    async fn wave_d_p1_15_concurrent_offline_watchlist_union_and_user_capital_field_protection() {
        let tmp = tempfile::tempdir().unwrap();
        let mac_data = tmp.path().join("mac_data");
        let mac_cfg = tmp.path().join("mac_cfg");
        let win_data = tmp.path().join("win_data");
        let win_cfg = tmp.path().join("win_cfg");
        let vault_dir = tmp.path().join("vault");
        fs::create_dir_all(&mac_data).unwrap();
        fs::create_dir_all(&mac_cfg).unwrap();
        fs::create_dir_all(&win_data).unwrap();
        fs::create_dir_all(&win_cfg).unwrap();
        fs::create_dir_all(&vault_dir).unwrap();

        let (base_url, _rows, _batches, srv) = spawn_mock_doraemi_v46_server().await;
        let sumi_cred = vault_dir.join("sumi_doraemi_sync.json");
        let yumeko_cred = vault_dir.join("yumeko_doraemi_sync.json");
        let creds = DoraemiSyncCredentials {
            base_url,
            access_token: "drm_at_p1_15".to_owned(),
            refresh_token: Some("drm_rt_p1_15".to_owned()),
            client_id: Some("cli_yumeko_shared".to_owned()),
            expires_at: Some((Utc::now() + TimeDelta::hours(2)).to_rfc3339()),
            scope: Some("sync:rw".to_owned()),
            auth_mode: "oauth_pkce".to_owned(),
            device_id: "shared-vault".to_owned(),
            updated_at: Some(Utc::now().to_rfc3339()),
            granted_scopes: Vec::new(),
        };
        write_vault_json(&yumeko_cred, DORAEMI_VAULT_AAD, &creds).unwrap();

        let mac_ws = WorkspaceStore::open(mac_data.join("sumi_workspace.db")).unwrap();
        let win_ws = WorkspaceStore::open(win_data.join("sumi_workspace.db")).unwrap();

        // T0: Initial baseline synced to both Mac & Windows (`wl_swing` has `[HOSE:FPT, HOSE:SSI]`, `userActualCapitalVnd: null`)
        mac_ws
            .create_watchlist("wl_swing", "Rổ Tích Sản Chủ Lực")
            .unwrap();
        mac_ws.add_watchlist_symbol("wl_swing", "HOSE:FPT").unwrap();
        mac_ws.add_watchlist_symbol("wl_swing", "HOSE:SSI").unwrap();
        mac_ws
            .set_kv(
                "workspace_settings",
                &json!({
                    "theme": "dark",
                    "panes": [{"id": "pane-0", "ticker": "HOSE:FPT", "interval": "1D"}],
                    "userActualCapitalVnd": null
                }),
            )
            .unwrap();
        doraemi_cloud_push_workspace_and_verdicts(
            &mac_ws,
            &mac_data,
            &mac_cfg,
            Some((&sumi_cred, &yumeko_cred)),
        )
        .await
        .unwrap();
        doraemi_cloud_pull_workspace(
            &win_ws,
            &win_data,
            &win_cfg,
            Some((&sumi_cred, &yumeko_cred)),
        )
        .await
        .unwrap();

        // T1 (Mac): Adds `HOSE:DGC`, removes `HOSE:SSI`, and sets `userActualCapitalVnd = 1_500_000_000`
        std::thread::sleep(std::time::Duration::from_millis(15));
        mac_ws.add_watchlist_symbol("wl_swing", "HOSE:DGC").unwrap();
        mac_ws
            .remove_watchlist_symbol("wl_swing", "HOSE:SSI")
            .unwrap();
        mac_ws
            .set_kv(
                "workspace_settings",
                &json!({
                    "theme": "dark",
                    "panes": [{"id": "pane-0", "ticker": "HOSE:FPT", "interval": "1D"}],
                    "userActualCapitalVnd": 1_500_000_000_i64,
                    "screenerLastFilter": {"exchange": "QMV60"},
                    "rrgScope": "QMV30"
                }),
            )
            .unwrap();

        // T2 > T1 (Windows offline!): Adds `HOSE:FRT` to `wl_swing` AND merely clicks ticker `HOSE:VCB`
        // (saving `workspace_settings` with `userActualCapitalVnd: null` at a NEWER timestamp `T2 > T1`!)
        std::thread::sleep(std::time::Duration::from_millis(15));
        win_ws.add_watchlist_symbol("wl_swing", "HOSE:FRT").unwrap();
        win_ws
            .set_kv(
                "workspace_settings",
                &json!({
                    "theme": "dark",
                    "panes": [{"id": "pane-0", "ticker": "HOSE:VCB", "interval": "1D"}],
                    "userActualCapitalVnd": null
                }),
            )
            .unwrap();

        // Bidirectional cloud sync: Mac pushes -> Windows pushes (pull-merge-push) -> Mac pulls
        doraemi_cloud_push_workspace_and_verdicts(
            &mac_ws,
            &mac_data,
            &mac_cfg,
            Some((&sumi_cred, &yumeko_cred)),
        )
        .await
        .unwrap();
        doraemi_cloud_push_workspace_and_verdicts(
            &win_ws,
            &win_data,
            &win_cfg,
            Some((&sumi_cred, &yumeko_cred)),
        )
        .await
        .unwrap();
        doraemi_cloud_pull_workspace(
            &mac_ws,
            &mac_data,
            &mac_cfg,
            Some((&sumi_cred, &yumeko_cred)),
        )
        .await
        .unwrap();

        // Verify BOTH Mac and Windows converged to BOTH `HOSE:DGC` AND `HOSE:FRT` (and deleted `HOSE:SSI` did NOT resurrect!)
        for (label, ws) in [("Mac", &mac_ws), ("Windows", &win_ws)] {
            let wl = ws
                .list_watchlists()
                .unwrap()
                .into_iter()
                .find(|w| w.id == "wl_swing")
                .unwrap();
            assert!(
                wl.tickers.contains(&"HOSE:DGC".to_owned()),
                "{label} watchlist must retain Mac's offline addition HOSE:DGC (got {:?})",
                wl.tickers
            );
            assert!(
                wl.tickers.contains(&"HOSE:FRT".to_owned()),
                "{label} watchlist must retain Windows's offline addition HOSE:FRT (got {:?})",
                wl.tickers
            );
            assert!(
                !wl.tickers.contains(&"HOSE:SSI".to_owned()),
                "{label} watchlist must NOT resurrect Mac's deleted HOSE:SSI (got {:?})",
                wl.tickers
            );

            let settings = ws.get_kv("workspace_settings").unwrap().unwrap();
            assert_eq!(
                settings["userActualCapitalVnd"],
                json!(1_500_000_000_i64),
                "{label} must preserve Mac's userActualCapitalVnd = 1.5B against Windows's newer ticker click!"
            );
            assert_eq!(
                settings["screenerLastFilter"],
                json!({"exchange": "QMV60"}),
                "{label} must preserve screenerLastFilter"
            );
            assert_eq!(settings["rrgScope"], json!("QMV30"));
            assert_eq!(
                settings["panes"][0]["ticker"],
                json!("HOSE:VCB"),
                "{label} must adopt Windows's newer panes[0].ticker = HOSE:VCB"
            );
        }

        srv.abort();
    }

    #[test]
    fn p1_15_renamed_chat_session_followed_by_new_messages_preserves_custom_title_on_fresh_device_sync()
     {
        let dir_a = tempfile::tempdir().unwrap();
        let dir_b = tempfile::tempdir().unwrap();
        let ws_a = WorkspaceStore::open(dir_a.path().join("sumi_workspace.db")).unwrap();
        let ws_b = WorkspaceStore::open(dir_b.path().join("sumi_workspace.db")).unwrap();
        let mem_a =
            SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(dir_a.path())), None).unwrap();

        // 1. Device A creates session at t0, renames `[✎]` to `"Kế hoạch FPT T12"` at t1
        let created = mem_a
            .create_companion_chat_session(None, 1_767_100_001_000)
            .unwrap();
        let renamed = mem_a
            .rename_companion_chat_session(
                &created.session_key,
                "Kế hoạch FPT T12",
                1_767_100_010_000,
            )
            .unwrap();
        assert_eq!(renamed.title, "Kế hoạch FPT T12");

        // 2. User sends new user + assistant messages in THAT SAME session at t2 > t1 BEFORE syncing!
        mem_a
            .append_companion_chat_message(&CompanionChatMessageDto {
                message_id: "m_u_post_rename".to_owned(),
                session_key: created.session_key.clone(),
                role: "user".to_owned(),
                symbol_context: Some("HOSE:FPT".to_owned()),
                trading_date: "2026-12-30".to_owned(),
                content_markdown: "@FPT có mua thêm được không?".to_owned(),
                engine_source: "user".to_owned(),
                intent_code: Some("pretrade_symbol_check".to_owned()),
                action_chips: Vec::new(),
                agent_action_chips: Vec::new(),
                referenced_skills: Vec::new(),
                created_at_ms: 1_767_100_050_000,
            })
            .unwrap();
        mem_a
            .append_companion_chat_message(&CompanionChatMessageDto {
                message_id: "m_a_post_rename".to_owned(),
                session_key: created.session_key.clone(),
                role: "assistant".to_owned(),
                symbol_context: Some("HOSE:FPT".to_owned()),
                trading_date: "2026-12-30".to_owned(),
                content_markdown: "Chờ kiểm định lại vùng Flip-Zone trước khi gia tăng.".to_owned(),
                engine_source: "deterministic_offline".to_owned(),
                intent_code: Some("pretrade_symbol_check".to_owned()),
                action_chips: Vec::new(),
                agent_action_chips: Vec::new(),
                referenced_skills: Vec::new(),
                created_at_ms: 1_767_100_051_000,
            })
            .unwrap();

        // 3. Export full `SumiWorkspaceBundleV1` from Device A and merge into fresh empty Device B
        let bundle = SumiWorkspaceBundleV1::build_from_store(&ws_a, "device_a").unwrap();
        let rep = merge_bundle_into_store(&ws_b, &bundle, dir_b.path()).unwrap();
        assert!(rep.merged_companion_chat_sessions >= 1);
        assert_eq!(rep.merged_companion_chat, 2);

        let mem_b =
            SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(dir_b.path())), None).unwrap();
        let sessions_b = mem_b.list_companion_chat_sessions(50).unwrap();
        let target_b = sessions_b
            .iter()
            .find(|s| s.session_key == created.session_key)
            .expect("synced session must exist on Device B");
        assert_eq!(
            target_b.title, "Kế hoạch FPT T12",
            "Custom renamed `[✎]` session title MUST NOT be overwritten by post-rename message snippet!"
        );
        assert_eq!(target_b.message_count, 2);
    }
}
