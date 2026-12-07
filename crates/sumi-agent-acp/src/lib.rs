//! `sumi-agent-acp` — Antigravity ACP v1 (`agy acp`) Pooled Stdio Client, 13-Key Environment
//! Scrubber (`oauth-personal` exclusive), Multi-Model & `thought_level` Catalog, Zero-Bleed
//! Session Multiplexer, Fail-Closed `PermissionPolicy` (`reject_once`), and `DeterministicOfflineAdvisor`
//! (`Milestones M6 & M7`).
//!
//! Modelled directly on OpenMausBot & `yumeko-agent-acp` while strictly enforcing `AGENTS.md`:
//! - Never scrapes IDE/CLI OAuth tokens or SQLite credential stores.
//! - Never passes `--dangerously-skip-permissions` or `--yolo`.
//! - Strips all 13 foreign paid API / Cloud project environment variables before spawning `agy acp`.
//! - Denies non-allowlisted tools via `reject-once` (NEVER `cancelled` when a reject option exists).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::{Mutex, mpsc};

pub const ACP_PROTOCOL_VERSION: u16 = 1;
pub const PREFERRED_OAUTH_METHOD_ID: &str = "oauth-personal";
pub const ANTIGRAVITY_AUTH_PREFIX: &str =
    "Open the following link to authenticate the ACP server: ";

/// Exact 13 foreign API/Cloud credential environment variables stripped before spawning `agy acp`
/// (`SUMI_UNIFIED_V3_2_TECH_SPEC.md` §4.6.3 & `TEST-QMV-ACP-FAIL-CLOSED-POLICY`).
pub const SCRUBBED_FOREIGN_CREDENTIAL_ENV_VARS: &[&str] = &[
    "GEMINI_API_KEY",
    "GOOGLE_API_KEY",
    "GOOGLE_APPLICATION_CREDENTIALS",
    "GOOGLE_CLOUD_PROJECT",
    "GOOGLE_CLOUD_LOCATION",
    "GOOGLE_CLOUD_QUOTA_PROJECT",
    "GOOGLE_GENAI_USE_VERTEXAI",
    "GCLOUD_PROJECT",
    "CLOUDSDK_CORE_PROJECT",
    "AGY_ACP_CCPA_PROJECT",
    "OPENAI_API_KEY",
    "ANTHROPIC_API_KEY",
    "VERTEX_API_KEY",
];

#[derive(Debug, Error)]
pub enum AcpError {
    #[error("acp_io_error: {0}")]
    Io(#[from] std::io::Error),
    #[error("acp_json_error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("acp_binary_not_found: {0}")]
    BinaryNotFound(String),
    #[error("acp_protocol_mismatch: requested v{requested}, agent returned v{returned}")]
    ProtocolMismatch { requested: u16, returned: u16 },
    #[error("acp_oauth_method_unavailable: agent advertised {advertised:?}")]
    OAuthMethodUnavailable { advertised: Vec<String> },
    #[error("acp_rpc_error ({code}): {message}")]
    Rpc { code: i64, message: String },
    #[error("acp_transport_closed")]
    TransportClosed,
    #[error("acp_forbidden_unsafe_flag: {0}")]
    ForbiddenUnsafeFlag(String),
}

// ============================================================================
// Wire DTOs (`ACP v1`)
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientInfo {
    pub name: String,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FsCapabilities {
    pub read_text_file: bool,
    pub write_text_file: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientCapabilities {
    pub fs: FsCapabilities,
    pub terminal: bool,
}

impl Default for ClientCapabilities {
    /// Fail-closed default: raw filesystem and terminal delegation disabled so the ACP agent
    /// operates strictly through `sumi-mcp`'s bounded `< 6 KB` quantitative tools.
    fn default() -> Self {
        Self {
            fs: FsCapabilities {
                read_text_file: false,
                write_text_file: false,
            },
            terminal: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeParams {
    pub protocol_version: u16,
    pub client_capabilities: ClientCapabilities,
    pub client_info: ClientInfo,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthMethodDescriptor {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeResult {
    pub protocol_version: u16,
    #[serde(default)]
    pub auth_methods: Vec<AuthMethodDescriptor>,
    #[serde(default)]
    pub agent_info: Option<ClientInfo>,
    #[serde(default)]
    pub agent_capabilities: Value,
}

impl InitializeResult {
    #[must_use]
    pub fn supports_session_resume(&self) -> bool {
        self.agent_capabilities
            .pointer("/sessionCapabilities/resume")
            .is_some()
            || self
                .agent_capabilities
                .pointer("/session_capabilities/resume")
                .is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvVarPair {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerStdioSpec {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    #[serde(default)]
    pub env: Vec<EnvVarPair>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpSelectOptionItem {
    pub value: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpConfigOptionWire {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub current_value: Option<String>,
    #[serde(default)]
    pub options: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpSessionCatalog {
    pub current_model: Option<String>,
    pub models: Vec<AcpSelectOptionItem>,
    pub thought_config_id: String,
    pub current_thought_level: Option<String>,
    pub thought_levels: Vec<AcpSelectOptionItem>,
    #[serde(default)]
    pub model_variants: BTreeMap<String, Vec<AcpSelectOptionItem>>,
    pub account_tier: Option<String>,
}

impl Default for AcpSessionCatalog {
    fn default() -> Self {
        let levels_4 = vec![
            AcpSelectOptionItem {
                value: "low".to_owned(),
                name: "Low".to_owned(),
            },
            AcpSelectOptionItem {
                value: "medium".to_owned(),
                name: "Medium".to_owned(),
            },
            AcpSelectOptionItem {
                value: "high".to_owned(),
                name: "High".to_owned(),
            },
            AcpSelectOptionItem {
                value: "xhigh".to_owned(),
                name: "Extra".to_owned(),
            },
        ];
        Self {
            current_model: Some("gemini-4-neon".to_owned()),
            models: vec![
                AcpSelectOptionItem {
                    value: "gemini-4-neon".to_owned(),
                    name: "Gemini 4 Neon".to_owned(),
                },
                AcpSelectOptionItem {
                    value: "gemini-pro-orchestrator-neon".to_owned(),
                    name: "Orchestrator (Neon)".to_owned(),
                },
                AcpSelectOptionItem {
                    value: "gemini-3.8-flash".to_owned(),
                    name: "Gemini 3.8 Flash".to_owned(),
                },
                AcpSelectOptionItem {
                    value: "claude-sonnet-4-6".to_owned(),
                    name: "Claude Sonnet 4.6 (Thinking)".to_owned(),
                },
                AcpSelectOptionItem {
                    value: "claude-opus-4-6-thinking".to_owned(),
                    name: "Claude Opus 4.6 (Thinking)".to_owned(),
                },
            ],
            thought_config_id: "thought_level".to_owned(),
            current_thought_level: Some("high".to_owned()),
            thought_levels: levels_4,
            model_variants: BTreeMap::new(),
            account_tier: None,
        }
    }
}

pub fn flatten_config_select_options(value: &Value) -> Vec<AcpSelectOptionItem> {
    fn collect(
        entries: &Value,
        seen: &mut BTreeSet<String>,
        out: &mut Vec<AcpSelectOptionItem>,
        depth: u8,
    ) {
        if depth > 8 {
            return;
        }
        let Some(arr) = entries.as_array() else {
            return;
        };
        for raw in arr {
            let Some(obj) = raw.as_object() else {
                continue;
            };
            if let Some(val_str) = obj
                .get("value")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                if seen.insert(val_str.to_owned()) {
                    let label = obj
                        .get("name")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(val_str)
                        .to_owned();
                    out.push(AcpSelectOptionItem {
                        value: val_str.to_owned(),
                        name: label,
                    });
                }
            } else if let Some(nested) = obj.get("options") {
                collect(nested, seen, out, depth + 1);
            }
        }
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    collect(value, &mut seen, &mut out, 0);
    out
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewSessionResult {
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub config_options: Vec<AcpConfigOptionWire>,
    #[serde(default)]
    pub models: Value,
    #[serde(rename = "_meta", default)]
    pub meta: Value,
}

impl NewSessionResult {
    #[must_use]
    pub fn extract_catalog(&self) -> AcpSessionCatalog {
        let mut out = AcpSessionCatalog::default();
        if let Some(tier_name) = self
            .meta
            .pointer("/antigravity/tier/name")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            out.account_tier = Some(tier_name.trim().to_owned());
        }
        if let Some(model_opt) = self
            .config_options
            .iter()
            .find(|c| c.id == "model" || c.category.as_deref() == Some("model"))
        {
            let all_models = flatten_config_select_options(&model_opt.options);
            if !all_models.is_empty() {
                out.models = all_models;
            }
            if let Some(cur) = model_opt
                .current_value
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                out.current_model = Some(cur.to_owned());
            }
        }
        if let Some(thought_opt) = self.config_options.iter().find(|c| {
            matches!(
                c.id.as_str(),
                "thought_level" | "effort" | "reasoning_effort"
            ) || c.category.as_deref() == Some("thought_level")
        }) {
            out.thought_config_id = thought_opt.id.clone();
            let levels = flatten_config_select_options(&thought_opt.options);
            if !levels.is_empty() {
                out.thought_levels = levels;
            }
            if let Some(cur) = thought_opt
                .current_value
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                out.current_thought_level = Some(cur.to_owned());
            }
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentBlock {
    Text {
        text: String,
    },
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    EndTurn,
    MaxTokens,
    MaxTurnRequests,
    Refusal,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptResult {
    pub stop_reason: StopReason,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionOption {
    pub option_id: String,
    pub name: String,
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestPermissionParams {
    pub session_id: String,
    pub tool_call: Value,
    pub options: Vec<PermissionOption>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "sessionUpdate", rename_all = "snake_case")]
pub enum SessionUpdateEvent {
    AgentMessageChunk {
        content: ContentBlock,
    },
    AgentThoughtChunk {
        content: ContentBlock,
    },
    ToolCall {
        #[serde(rename = "toolCallId")]
        tool_call_id: String,
        title: String,
        #[serde(default)]
        status: Option<String>,
    },
    ToolCallUpdate {
        #[serde(rename = "toolCallId")]
        tool_call_id: String,
        #[serde(default)]
        status: Option<String>,
    },
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditPermissionDecision {
    pub session_id: String,
    pub tool_title: String,
    pub selected_option_id: Option<String>,
    pub allowed: bool,
    pub reason: String,
}

// ============================================================================
// Fail-Closed Permission Broker (`TEST-QMV-ACP-FAIL-CLOSED-POLICY`)
// ============================================================================

#[derive(Debug, Clone)]
pub enum PermissionPolicy {
    DefaultDeny,
    CapabilityScopedAllowOnce {
        allowed_tool_names: BTreeSet<String>,
    },
}

impl PermissionPolicy {
    /// Complete 24-tool Sumi MCP allowlist (`5 v3.1.0 legacy + 15 v3.2/v3.3 quantitative + 4 v3.4.0 Personal Coach tools`).
    pub const SUMI_MCP_TOOLS: &'static [&'static str] = &[
        // 5 Legacy v3.1.0 tools
        "sumi_kt01_analyze_symbol",
        "sumi_mtf_screen",
        "sumi_run_backtest",
        "sumi_market_breadth_rrg",
        "sumi_export_kt01_verdict",
        // 15 Sumi Agent v3.2.0 / v3.3.0 tools
        "sumi_market_topdown_radar",
        "sumi_symbol_6step_diagnosis",
        "sumi_symbol_fox_dna",
        "sumi_screener_scan",
        "sumi_strategy_fit_ranker",
        "sumi_propose_trade_plan_overlay",
        "sumi_backtest_run",
        "sumi_wfo_and_ablation",
        "sumi_compare_with_user",
        "sumi_dojo_step_session",
        "sumi_knowledge_search",
        "sumi_skill_view",
        "sumi_memory_recall_and_record",
        "sumi_skill_propose_evolution",
        "sumi_pit_bctc_and_armed_orders",
        // 4 Sumi v3.4.0 Personal Coach & Companion tools
        "sumi_user_real_portfolio",
        "sumi_user_trade_history_forensics",
        "sumi_pretrade_mistake_guard",
        "sumi_routine_and_checklist",
    ];

    #[must_use]
    pub fn sumi_mcp_allowlist() -> Self {
        let mut names = BTreeSet::new();
        for base in Self::SUMI_MCP_TOOLS {
            let b = base.to_ascii_lowercase();
            names.insert(b.clone());
            for srv in ["sumi", "sumi-mcp", "sumi_mcp"] {
                names.insert(format!("mcp_{srv}_{b}"));
                names.insert(format!("mcp__{srv}__{b}"));
                names.insert(format!("{srv}/{b}"));
                names.insert(format!("{srv}:{b}"));
                names.insert(format!("{srv}.{b}"));
            }
        }
        Self::CapabilityScopedAllowOnce {
            allowed_tool_names: names,
        }
    }

    #[must_use]
    pub fn normalize_tool_title(raw: &str) -> String {
        let mut s = raw.trim();
        loop {
            let lower = s.to_ascii_lowercase();
            let stripped = if lower.starts_with("run ") {
                Some(&s[4..])
            } else if lower.starts_with("call ") {
                Some(&s[5..])
            } else if lower.starts_with("execute ") {
                Some(&s[8..])
            } else if lower.starts_with("invoke ") {
                Some(&s[7..])
            } else if lower.starts_with("use ") {
                Some(&s[4..])
            } else if lower.starts_with("tool ") {
                Some(&s[5..])
            } else {
                None
            };
            if let Some(rest) = stripped {
                s = rest.trim();
            } else {
                break;
            }
        }
        s = s.trim_matches(|c| matches!(c, '`' | '"' | '\''));
        if let Some((head, _)) = s.split_once('(') {
            s = head.trim();
        }
        if let Some((head, _)) = s.split_once(' ') {
            s = head.trim();
        }
        s.trim_matches(|c| matches!(c, '`' | '"' | '\'' | ':'))
            .to_ascii_lowercase()
    }

    #[must_use]
    pub fn decide(&self, req: &RequestPermissionParams) -> (Value, AuditPermissionDecision) {
        let tool_title = req
            .tool_call
            .get("title")
            .or_else(|| req.tool_call.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("unknown_tool")
            .to_owned();

        let mut candidate_names = vec![Self::normalize_tool_title(&tool_title)];
        for ptr in [
            "/name",
            "/toolName",
            "/tool_name",
            "/rawInput/tool",
            "/rawInput/name",
            "/rawInput/toolName",
        ] {
            if let Some(v) = req.tool_call.pointer(ptr).and_then(Value::as_str) {
                let norm = Self::normalize_tool_title(v);
                if !norm.is_empty() && !candidate_names.contains(&norm) {
                    candidate_names.push(norm);
                }
            }
        }

        let should_allow = match self {
            Self::DefaultDeny => false,
            Self::CapabilityScopedAllowOnce { allowed_tool_names } => candidate_names
                .iter()
                .any(|cand| allowed_tool_names.contains(cand)),
        };

        if should_allow
            && let Some(opt) = req
                .options
                .iter()
                .find(|o| o.kind == "allow_once" || o.option_id == "allow-once")
                .or_else(|| {
                    req.options
                        .iter()
                        .find(|o| o.kind.starts_with("allow") || o.option_id.starts_with("allow"))
                })
        {
            return (
                json!({
                    "outcome": {
                        "outcome": "selected",
                        "optionId": opt.option_id,
                    }
                }),
                AuditPermissionDecision {
                    session_id: req.session_id.clone(),
                    tool_title,
                    selected_option_id: Some(opt.option_id.clone()),
                    allowed: true,
                    reason: "allowlisted_sumi_mcp_tool".to_owned(),
                },
            );
        }

        // OpenMausBot `acp/core.ts:826` law: NEVER reply `"cancelled"` when ANY reject/deny option
        // exists, otherwise Antigravity aborts the entire prompt turn!
        let reject_opt = req
            .options
            .iter()
            .find(|o| o.kind == "reject_once" || o.option_id == "reject-once")
            .or_else(|| {
                req.options.iter().find(|o| {
                    let k = o.kind.to_ascii_lowercase();
                    let oid = o.option_id.to_ascii_lowercase();
                    let nm = o.name.to_ascii_lowercase();
                    k.starts_with("reject")
                        || k.contains("deny")
                        || oid.contains("reject")
                        || oid.contains("deny")
                        || oid.contains("decline")
                        || nm.contains("reject")
                        || nm.contains("deny")
                        || nm.contains("decline")
                })
            });

        if let Some(reject_opt) = reject_opt {
            (
                json!({
                    "outcome": {
                        "outcome": "selected",
                        "optionId": reject_opt.option_id,
                    }
                }),
                AuditPermissionDecision {
                    session_id: req.session_id.clone(),
                    tool_title,
                    selected_option_id: Some(reject_opt.option_id.clone()),
                    allowed: false,
                    reason: "denied_by_fail_closed_policy".to_owned(),
                },
            )
        } else {
            (
                json!({ "outcome": { "outcome": "cancelled" } }),
                AuditPermissionDecision {
                    session_id: req.session_id.clone(),
                    tool_title,
                    selected_option_id: None,
                    allowed: false,
                    reason: "cancelled_no_reject_option".to_owned(),
                },
            )
        }
    }
}

// ============================================================================
// Binary Probe & Clean-Env Subprocess Spawner
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum AgyProbeStatus {
    Available {
        binary_path: String,
        version: String,
    },
    BinaryNotFound {
        searched_binary: String,
        remediation: String,
    },
    ExecutionFailed {
        binary_path: String,
        error: String,
    },
}

#[must_use]
pub fn find_agy_in_path(binary_name: &str) -> Option<PathBuf> {
    let mut candidate_dirs: Vec<PathBuf> = Vec::new();
    if let Some(path_var) = std::env::var_os("PATH") {
        candidate_dirs.extend(std::env::split_paths(&path_var));
    }
    #[cfg(not(target_os = "windows"))]
    {
        for static_dir in [
            "/opt/homebrew/bin",
            "/usr/local/bin",
            "/Applications/Antigravity.app/Contents/Resources/app/bin",
            "/Applications/Antigravity.app/Contents/Resources/bin",
        ] {
            candidate_dirs.push(PathBuf::from(static_dir));
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(local_appdata) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
            candidate_dirs.push(
                local_appdata
                    .join("Programs")
                    .join("Antigravity")
                    .join("bin"),
            );
        }
    }
    let home = sumi_data::paths::user_home_dir();
    for rel in [
        [".local", "bin"].as_slice(),
        [".cargo", "bin"].as_slice(),
        [".antigravity", "bin"].as_slice(),
        [".gemini", "bin"].as_slice(),
    ] {
        let mut p = home.clone();
        for seg in rel {
            p.push(seg);
        }
        candidate_dirs.push(p);
    }

    let names = if cfg!(target_os = "windows") && !binary_name.ends_with(".exe") {
        vec![
            format!("{binary_name}.exe"),
            format!("{binary_name}.cmd"),
            binary_name.to_owned(),
        ]
    } else {
        vec![binary_name.to_owned()]
    };

    for dir in candidate_dirs {
        for fname in &names {
            let full = dir.join(fname);
            if full.is_file() {
                return Some(full);
            }
        }
    }
    None
}

#[must_use]
pub fn probe_agy_binary(explicit_binary: Option<&Path>) -> AgyProbeStatus {
    let env_override = std::env::var_os("SUMI_AGY_BIN")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty());

    let candidate = explicit_binary
        .map(PathBuf::from)
        .or(env_override)
        .or_else(|| find_agy_in_path("agy"));

    let Some(bin_path) = candidate else {
        return AgyProbeStatus::BinaryNotFound {
            searched_binary: "agy".to_owned(),
            remediation: "Chưa cài đặt `agy` CLI — Sumi Agent tự động kích hoạt Động cơ Cố vấn Định lượng Nội bộ (`DeterministicOfflineAdvisor` 0ms, 100% offline).".to_owned(),
        };
    };
    if !bin_path.is_file() {
        return AgyProbeStatus::BinaryNotFound {
            searched_binary: bin_path.display().to_string(),
            remediation: "Không tìm thấy tệp thực thi `agy` — đang dùng chế độ Offline Advisor."
                .to_owned(),
        };
    }

    let is_win_cmd = cfg!(target_os = "windows")
        && bin_path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
    let mut probe_cmd = if is_win_cmd {
        let mut c = std::process::Command::new("cmd.exe");
        c.arg("/C").arg(&bin_path).arg("--version");
        c
    } else {
        let mut c = std::process::Command::new(&bin_path);
        c.arg("--version");
        c
    };
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        probe_cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }

    match probe_cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
    {
        Ok(out) if out.status.success() => {
            let ver = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            AgyProbeStatus::Available {
                binary_path: bin_path.display().to_string(),
                version: if ver.is_empty() {
                    String::from_utf8_lossy(&out.stderr).trim().to_owned()
                } else {
                    ver
                },
            }
        }
        Ok(out) => AgyProbeStatus::ExecutionFailed {
            binary_path: bin_path.display().to_string(),
            error: format!("exit_code={:?}", out.status.code()),
        },
        Err(err) => AgyProbeStatus::ExecutionFailed {
            binary_path: bin_path.display().to_string(),
            error: err.to_string(),
        },
    }
}

#[derive(Debug, Clone)]
pub struct AcpSubprocessConfig {
    pub binary: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub default_model: Option<String>,
}

impl AcpSubprocessConfig {
    #[must_use]
    pub fn for_agy_acp(binary: impl Into<PathBuf>, cwd: impl Into<PathBuf>) -> Self {
        Self {
            binary: binary.into(),
            args: vec!["acp".to_owned()],
            cwd: cwd.into(),
            default_model: None,
        }
    }

    #[must_use]
    pub fn with_default_model(mut self, model: Option<&str>) -> Self {
        self.default_model = model
            .map(str::trim)
            .filter(|m| {
                !m.is_empty()
                    && m.len() <= 200
                    && m.chars().all(|c| {
                        c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '/' | '-')
                    })
            })
            .map(ToOwned::to_owned);
        self
    }

    pub fn validate_safety(&self) -> Result<(), AcpError> {
        for arg in &self.args {
            if arg.contains("dangerously-skip-permissions") || arg == "--yolo" {
                return Err(AcpError::ForbiddenUnsafeFlag(arg.clone()));
            }
        }
        Ok(())
    }

    /// Computes a scrubbed environment map removing all 13 foreign API/Cloud keys.
    #[must_use]
    pub fn build_scrubbed_env<I, K, V>(&self, base_env: I) -> BTreeMap<String, String>
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        let mut out: BTreeMap<String, String> = base_env
            .into_iter()
            .map(|(k, v)| (k.into(), v.into()))
            .collect();
        for &forbidden in SCRUBBED_FOREIGN_CREDENTIAL_ENV_VARS {
            out.remove(forbidden);
        }
        if let Some(ref m) = self.default_model {
            out.insert("AGY_ACP_DEFAULT_MODEL".to_owned(), m.clone());
        } else {
            out.remove("AGY_ACP_DEFAULT_MODEL");
        }
        out
    }

    pub fn spawn(&self) -> Result<Child, AcpError> {
        self.validate_safety()?;
        if !self.binary.exists() && find_agy_in_path(&self.binary.to_string_lossy()).is_none() {
            return Err(AcpError::BinaryNotFound(self.binary.display().to_string()));
        }
        let _ = std::fs::create_dir_all(&self.cwd);
        let is_win_cmd = cfg!(target_os = "windows")
            && self
                .binary
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
        let mut cmd = if is_win_cmd {
            let mut c = Command::new("cmd.exe");
            c.arg("/C").arg(&self.binary).args(&self.args);
            c
        } else {
            let mut c = Command::new(&self.binary);
            c.args(&self.args);
            c
        };
        #[cfg(target_os = "windows")]
        {
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        cmd.current_dir(&self.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        for &key in SCRUBBED_FOREIGN_CREDENTIAL_ENV_VARS {
            cmd.env_remove(key);
        }
        if let Some(ref model) = self.default_model {
            cmd.env("AGY_ACP_DEFAULT_MODEL", model);
        } else {
            cmd.env_remove("AGY_ACP_DEFAULT_MODEL");
        }
        Ok(cmd.spawn()?)
    }
}

// ============================================================================
// Duplex ACP JSON-RPC 2.0 Client (Session-Scoped Stream Isolation = 0 Bleed)
// ============================================================================

pub struct AcpClient<R, W> {
    reader: BufReader<R>,
    writer: W,
    next_id: AtomicU64,
    policy: PermissionPolicy,
    audit_log: Vec<AuditPermissionDecision>,
}

impl<R, W> AcpClient<R, W>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    pub fn new(reader: R, writer: W, policy: PermissionPolicy) -> Self {
        Self {
            reader: BufReader::new(reader),
            writer,
            next_id: AtomicU64::new(1),
            policy,
            audit_log: Vec::new(),
        }
    }

    #[must_use]
    pub fn permission_audit_log(&self) -> &[AuditPermissionDecision] {
        &self.audit_log
    }

    async fn send_json_line(&mut self, payload: &Value) -> Result<(), AcpError> {
        let line = serde_json::to_string(payload)?;
        self.writer.write_all(line.as_bytes()).await?;
        self.writer.write_all(b"\n").await?;
        self.writer.flush().await?;
        Ok(())
    }

    pub async fn call_rpc(
        &mut self,
        method: &str,
        params: Value,
        expected_session_id: Option<&str>,
        mut updates_tx: Option<&mut mpsc::UnboundedSender<SessionUpdateEvent>>,
    ) -> Result<Value, AcpError> {
        let req_id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let request = json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "method": method,
            "params": params,
        });
        self.send_json_line(&request).await?;

        let mut line = String::new();
        loop {
            line.clear();
            let n = self.reader.read_line(&mut line).await?;
            if n == 0 {
                return Err(AcpError::TransportClosed);
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let msg: Value = serde_json::from_str(trimmed)?;

            if let (Some(in_method), Some(in_id)) =
                (msg.get("method").and_then(Value::as_str), msg.get("id"))
            {
                if in_method == "session/request_permission" {
                    let perm_params: RequestPermissionParams = serde_json::from_value(
                        msg.get("params").cloned().unwrap_or_else(|| json!({})),
                    )?;
                    let (result_val, audit) = self.policy.decide(&perm_params);
                    self.audit_log.push(audit);
                    let reply = json!({
                        "jsonrpc": "2.0",
                        "id": in_id,
                        "result": result_val,
                    });
                    self.send_json_line(&reply).await?;
                } else {
                    let reply = json!({
                        "jsonrpc": "2.0",
                        "id": in_id,
                        "error": {
                            "code": -32601,
                            "message": format!("client_capability_disabled: {in_method}"),
                        }
                    });
                    self.send_json_line(&reply).await?;
                }
                continue;
            }

            if let Some(in_method) = msg.get("method").and_then(Value::as_str) {
                let is_replay = msg
                    .pointer("/params/_meta/isReplay")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let note_sid = msg.pointer("/params/sessionId").and_then(Value::as_str);
                let session_matches = match (expected_session_id, note_sid) {
                    (Some(exp), Some(actual)) => exp == actual,
                    _ => true,
                };
                if in_method == "session/update"
                    && !is_replay
                    && session_matches
                    && let Some(update_val) = msg.pointer("/params/update")
                    && let Some(ev) = parse_session_update_event(update_val)
                    && let Some(tx) = updates_tx.as_deref_mut()
                {
                    let _ = tx.send(ev);
                }
                continue;
            }

            if msg.get("id").and_then(Value::as_u64) == Some(req_id) {
                if let Some(err) = msg.get("error") {
                    let code = err.get("code").and_then(Value::as_i64).unwrap_or(-32000);
                    let message = err
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown_rpc_error")
                        .to_owned();
                    return Err(AcpError::Rpc { code, message });
                }
                return Ok(msg.get("result").cloned().unwrap_or(Value::Null));
            }
        }
    }

    pub async fn initialize(&mut self) -> Result<InitializeResult, AcpError> {
        let params = InitializeParams {
            protocol_version: ACP_PROTOCOL_VERSION,
            client_capabilities: ClientCapabilities::default(),
            client_info: ClientInfo {
                name: "sumi-agent".to_owned(),
                version: env!("CARGO_PKG_VERSION").to_owned(),
            },
        };
        let raw = self
            .call_rpc("initialize", serde_json::to_value(params)?, None, None)
            .await?;
        let res: InitializeResult = serde_json::from_value(raw)?;
        if res.protocol_version != ACP_PROTOCOL_VERSION {
            return Err(AcpError::ProtocolMismatch {
                requested: ACP_PROTOCOL_VERSION,
                returned: res.protocol_version,
            });
        }
        Ok(res)
    }

    pub fn ensure_oauth_method_advertised(
        &self,
        init: &InitializeResult,
    ) -> Result<Option<String>, AcpError> {
        if init.auth_methods.is_empty() {
            return Ok(None);
        }
        let chosen = init
            .auth_methods
            .iter()
            .find(|m| m.id == PREFERRED_OAUTH_METHOD_ID || m.id.contains("oauth"))
            .ok_or_else(|| AcpError::OAuthMethodUnavailable {
                advertised: init.auth_methods.iter().map(|m| m.id.clone()).collect(),
            })?;
        Ok(Some(chosen.id.clone()))
    }

    pub async fn authenticate_oauth_only(
        &mut self,
        init: &InitializeResult,
    ) -> Result<Option<String>, AcpError> {
        let Some(chosen_id) = self.ensure_oauth_method_advertised(init)? else {
            return Ok(None);
        };
        self.call_rpc("authenticate", json!({ "methodId": chosen_id }), None, None)
            .await?;
        Ok(Some(chosen_id))
    }

    pub async fn new_session(
        &mut self,
        cwd: &Path,
        mcp_servers: Vec<McpServerStdioSpec>,
    ) -> Result<NewSessionResult, AcpError> {
        let raw = self
            .call_rpc(
                "session/new",
                json!({
                    "cwd": cwd.display().to_string(),
                    "mcpServers": mcp_servers,
                }),
                None,
                None,
            )
            .await?;
        Ok(serde_json::from_value(raw)?)
    }

    pub async fn resume_session(
        &mut self,
        init: &InitializeResult,
        session_id: &str,
        cwd: &Path,
        mcp_servers: Vec<McpServerStdioSpec>,
    ) -> Result<NewSessionResult, AcpError> {
        let method = if init.supports_session_resume() {
            "session/resume"
        } else {
            "session/load"
        };
        let raw = self
            .call_rpc(
                method,
                json!({
                    "sessionId": session_id,
                    "cwd": cwd.display().to_string(),
                    "mcpServers": mcp_servers,
                }),
                Some(session_id),
                None,
            )
            .await?;
        let mut parsed: NewSessionResult = serde_json::from_value(raw)?;
        if parsed.session_id.is_empty() {
            parsed.session_id = session_id.to_owned();
        }
        Ok(parsed)
    }

    pub async fn set_config_option(
        &mut self,
        session_id: &str,
        config_id: &str,
        value: &str,
    ) -> Result<NewSessionResult, AcpError> {
        if config_id == "mode" && value == "yolo" {
            return Err(AcpError::ForbiddenUnsafeFlag("mode:yolo".to_owned()));
        }
        let raw = self
            .call_rpc(
                "session/set_config_option",
                json!({
                    "sessionId": session_id,
                    "configId": config_id,
                    "value": value,
                }),
                Some(session_id),
                None,
            )
            .await?;
        let mut parsed: NewSessionResult = serde_json::from_value(raw)?;
        if parsed.session_id.is_empty() {
            parsed.session_id = session_id.to_owned();
        }
        Ok(parsed)
    }

    pub async fn prompt_turn(
        &mut self,
        session_id: &str,
        prompt_text: &str,
        updates_tx: &mut mpsc::UnboundedSender<SessionUpdateEvent>,
    ) -> Result<PromptResult, AcpError> {
        let raw = self
            .call_rpc(
                "session/prompt",
                json!({
                    "sessionId": session_id,
                    "prompt": [{ "type": "text", "text": prompt_text }],
                }),
                Some(session_id),
                Some(updates_tx),
            )
            .await?;
        Ok(serde_json::from_value(raw)?)
    }
}

pub fn parse_session_update_event(update_val: &Value) -> Option<SessionUpdateEvent> {
    if let Ok(ev) = serde_json::from_value::<SessionUpdateEvent>(update_val.clone()) {
        return Some(ev);
    }
    let kind = update_val
        .get("sessionUpdate")
        .or_else(|| update_val.get("type"))
        .and_then(Value::as_str)?;
    let text_opt = update_val
        .pointer("/content/text")
        .and_then(Value::as_str)
        .or_else(|| update_val.get("text").and_then(Value::as_str))
        .map(ToOwned::to_owned);
    match kind {
        "agent_message_chunk" => text_opt.map(|text| SessionUpdateEvent::AgentMessageChunk {
            content: ContentBlock::Text { text },
        }),
        "agent_thought_chunk" => text_opt.map(|text| SessionUpdateEvent::AgentThoughtChunk {
            content: ContentBlock::Text { text },
        }),
        "tool_call" => Some(SessionUpdateEvent::ToolCall {
            tool_call_id: update_val
                .get("toolCallId")
                .and_then(Value::as_str)
                .unwrap_or("tc")
                .to_owned(),
            title: update_val
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("tool")
                .to_owned(),
            status: update_val
                .get("status")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned),
        }),
        _ => Some(SessionUpdateEvent::Other),
    }
}

// ============================================================================
// Pooled Persistent `agy acp` Worker
// ============================================================================

struct PooledWorkerInner {
    _child: Child,
    client: AcpClient<ChildStdout, ChildStdin>,
    init: InitializeResult,
    catalog: AcpSessionCatalog,
    sessions_by_thread: HashMap<String, String>,
}

pub struct PooledAgyAcpWorker {
    clean_cwd: PathBuf,
    mcp_servers: Vec<McpServerStdioSpec>,
    inner: Mutex<Option<PooledWorkerInner>>,
}

impl PooledAgyAcpWorker {
    #[must_use]
    pub fn new(clean_cwd: PathBuf, mcp_servers: Vec<McpServerStdioSpec>) -> Self {
        Self {
            clean_cwd,
            mcp_servers,
            inner: Mutex::new(None),
        }
    }

    pub async fn catalog_or_default(&self) -> AcpSessionCatalog {
        let guard = self.inner.lock().await;
        guard
            .as_ref()
            .map_or_else(AcpSessionCatalog::default, |w| w.catalog.clone())
    }

    pub async fn invalidate_session(&self, thread_key: &str) {
        let mut guard = self.inner.lock().await;
        if let Some(worker) = guard.as_mut() {
            worker.sessions_by_thread.remove(thread_key);
        }
    }

    pub async fn resume_persisted_session(
        &self,
        thread_key: &str,
        persisted_session_id: &str,
    ) -> Result<AcpSessionCatalog, AcpError> {
        let mut guard = self.inner.lock().await;
        let Some(worker) = guard.as_mut() else {
            return Ok(AcpSessionCatalog::default());
        };
        let resumed = worker
            .client
            .resume_session(
                &worker.init,
                persisted_session_id,
                &self.clean_cwd,
                self.mcp_servers.clone(),
            )
            .await?;
        worker.catalog = resumed.extract_catalog();
        worker
            .sessions_by_thread
            .insert(thread_key.to_owned(), resumed.session_id);
        Ok(worker.catalog.clone())
    }

    /// Runs a conversational or research turn over the pooled `agy acp` child process,
    /// spawning/re-using the worker and `session/resume` per `thread_key`.
    pub async fn run_prompt_turn(
        &self,
        thread_key: &str,
        system_preamble_once: &str,
        user_prompt: &str,
        model: Option<&str>,
        thought_level: Option<&str>,
    ) -> Result<(String, Vec<String>, AcpSessionCatalog), AcpError> {
        self.run_prompt_turn_with_new_session_context(
            thread_key,
            system_preamble_once,
            None,
            user_prompt,
            model,
            thought_level,
        )
        .await
    }

    /// Extended ACP prompt turn that attaches `new_session_dialogue_xml` (`<recent_companion_dialogue>`)
    /// strictly when opening a new ACP session (`is_new_session == true`, e.g. after app restart or
    /// worker respawn) while keeping `system_preamble_once` byte-stable (`[B7]`).
    pub async fn run_prompt_turn_with_new_session_context(
        &self,
        thread_key: &str,
        system_preamble_once: &str,
        new_session_dialogue_xml: Option<&str>,
        user_prompt: &str,
        model: Option<&str>,
        thought_level: Option<&str>,
    ) -> Result<(String, Vec<String>, AcpSessionCatalog), AcpError> {
        let mut guard = self.inner.lock().await;

        if guard.is_none() {
            let AgyProbeStatus::Available { binary_path, .. } = probe_agy_binary(None) else {
                return Err(AcpError::BinaryNotFound("agy".to_owned()));
            };
            let cfg = AcpSubprocessConfig::for_agy_acp(binary_path, &self.clean_cwd)
                .with_default_model(model);
            let mut child = cfg.spawn()?;
            let stdin = child.stdin.take().ok_or(AcpError::TransportClosed)?;
            let stdout = child.stdout.take().ok_or(AcpError::TransportClosed)?;
            let mut client = AcpClient::new(stdout, stdin, PermissionPolicy::sumi_mcp_allowlist());
            let init = tokio::time::timeout(Duration::from_secs(20), client.initialize())
                .await
                .map_err(|_| AcpError::Rpc {
                    code: -32001,
                    message: "initialize_timeout".to_owned(),
                })??;
            let _ = tokio::time::timeout(
                Duration::from_secs(6),
                client.authenticate_oauth_only(&init),
            )
            .await;

            *guard = Some(PooledWorkerInner {
                _child: child,
                client,
                init,
                catalog: AcpSessionCatalog::default(),
                sessions_by_thread: HashMap::new(),
            });
        }

        let worker = guard.as_mut().expect("initialized");
        let is_new_session = !worker.sessions_by_thread.contains_key(thread_key);
        let session_id = if let Some(existing) = worker.sessions_by_thread.get(thread_key).cloned()
        {
            existing
        } else {
            let sess = tokio::time::timeout(
                Duration::from_secs(20),
                worker
                    .client
                    .new_session(&self.clean_cwd, self.mcp_servers.clone()),
            )
            .await
            .map_err(|_| AcpError::Rpc {
                code: -32001,
                message: "new_session_timeout".to_owned(),
            })??;
            worker.catalog = sess.extract_catalog();
            worker
                .sessions_by_thread
                .insert(thread_key.to_owned(), sess.session_id.clone());
            sess.session_id
        };

        if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
            let _ = worker
                .client
                .set_config_option(&session_id, "model", m)
                .await;
        }
        if let Some(tl) = thought_level.filter(|s| !s.trim().is_empty()) {
            let cfg_id = worker.catalog.thought_config_id.clone();
            let _ = worker
                .client
                .set_config_option(&session_id, &cfg_id, tl)
                .await;
        }

        let dialogue_prefix = if is_new_session {
            new_session_dialogue_xml
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map_or_else(String::new, |xml| format!("{xml}\n\n"))
        } else {
            String::new()
        };

        let full_prompt = if is_new_session && !system_preamble_once.is_empty() {
            format!(
                "{system_preamble_once}\n\n---\n\n# YÊU CẦU HIỆN TẠI TỪ CHỦ HỆ THỐNG\n{dialogue_prefix}{user_prompt}"
            )
        } else {
            format!("{dialogue_prefix}{user_prompt}")
        };

        let (mut tx, mut rx) = mpsc::unbounded_channel();
        let prompt_res = tokio::time::timeout(
            Duration::from_secs(90),
            worker
                .client
                .prompt_turn(&session_id, &full_prompt, &mut tx),
        )
        .await;
        drop(tx);

        match prompt_res {
            Err(_) => {
                *guard = None;
                return Err(AcpError::Rpc {
                    code: -32001,
                    message: "prompt_turn_timeout (90s) — agy acp không phản hồi kịp".to_owned(),
                });
            }
            Ok(Err(err)) => {
                *guard = None;
                return Err(err);
            }
            Ok(Ok(_)) => {}
        }

        let mut text = String::new();
        let mut tool_calls = Vec::new();
        while let Some(ev) = rx.recv().await {
            match ev {
                SessionUpdateEvent::AgentMessageChunk {
                    content: ContentBlock::Text { text: chunk },
                } => text.push_str(&chunk),
                SessionUpdateEvent::ToolCall { title, .. } => tool_calls.push(title),
                _ => {}
            }
        }

        Ok((text, tool_calls, worker.catalog.clone()))
    }
}

// ============================================================================
// Interactive Action Chips & Deterministic Offline Advisor (`< 5 ms`, 100% Offline)
// ============================================================================

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentActionChipDto {
    pub chip_id: String,
    /// `"draw_setup_on_chart"` | `"open_trade_planner"` | `"run_playbook_backtest"` | `"open_arena_duel"`
    pub kind: String,
    pub label_vi: String,
    pub ticker: String,
    pub interval: String,
    pub playbook_id: String,
    pub side: String,
    pub medio_keylevel: Option<f64>,
    pub nukida_touch_line: Option<f64>,
    pub entry_price: f64,
    pub stop_loss: f64,
    pub target_tp1: f64,
    pub target_tp2: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OfflineAdvisorContext {
    pub display_symbol: String,
    pub interval: String,
    pub as_of_label: String,
    pub blind_drill_unrevealed: bool,
    pub is_derivatives_t0: bool,
    pub exposure_ceiling_label: String,
    pub guard_change_cash_alert: bool,
    pub corporate_safe: bool,
    pub beneish_label: String,
    pub fox_tier_label: String,
    pub optimal_fixed_r: f64,
    pub cycle_node_label: String,
    pub blackbox_stars: u8,
    pub blackbox_momentum: String,
    pub vpa_state_label: String,
    pub medio_trend_label: String,
    pub medio_keylevel: Option<f64>,
    pub medio_diamond: bool,
    pub medio_no_mans_land: bool,
    pub medio_paradox_th4: bool,
    pub nukida_active_summary: Option<String>,
    pub nukida_touch_line: Option<f64>,
    pub nukida_score_pct: f64,
    pub recommended_playbook: String,
    pub recommended_side: String,
    pub entry_price: f64,
    pub stop_loss: f64,
    pub target_tp1: f64,
    pub target_tp2: f64,
    pub causal_rr: f64,
}

/// Synthesizes an authoritative, zero-hallucination `QMV × Medio × Nukida` Markdown analysis +
/// interactive chart Action Chips purely from deterministic Rust engine outputs (`< 5 ms`).
#[must_use]
pub fn synthesize_offline_advisor_reply(
    user_question: &str,
    ctx: &OfflineAdvisorContext,
) -> (String, Vec<AgentActionChipDto>) {
    let stance_vi = if ctx.guard_change_cash_alert {
        "🛑 KHÓA TIỀN MẶT 0% (BÁO ĐỘNG ĐỎ ĐỔI GÁC)"
    } else if !ctx.corporate_safe && !ctx.blind_drill_unrevealed && !ctx.is_derivatives_t0 {
        "⛔ ĐỨNG NGOÀI (VI PHẠM CỔNG KHÔNG ĐƯỢC CHẾT)"
    } else if ctx.recommended_side == "STAND_ASIDE" {
        "🛑 ĐỨNG NGOÀI / CANH HỒI HẠ TỶ TRỌNG (CỔNG CHẶN CỨNG HỘP 6–7–8 / DOWNTREND MEDIO)"
    } else if ctx.recommended_side == "WAIT_LIMIT" {
        "⏳ KIÊN NHẪN KÊ LIMIT TẠI KEYLEVEL / ĐƯỜNG CHẠM (KHÔNG MUA ĐUỔI GIÁ THỊ TRƯỜNG)"
    } else if ctx.medio_no_mans_land || ctx.causal_rr <= 1.0 {
        "⏳ QUAN SÁT CHỜ VỀ VÙNG ĐẶC BIỆT (CHƯA ĐẠT CỔNG R:R > 1.0)"
    } else if ctx.recommended_side == "SHORT" {
        "📉 KỊCH BẢN SHORT CÓ ĐIỀU KIỆN (T+0 PHÁI SINH · S11)"
    } else {
        "📈 KỊCH BẢN LONG CÓ ĐIỀU KIỆN (ĐỒNG THUẬN TAM HỢP)"
    };

    let safety_line = if ctx.blind_drill_unrevealed {
        "- **Chế độ Luyện Mù (`Anti-Spoiler`):** Đã khóa ẩn danh tính mã thật & BCTC cơ bản; đánh giá 100% thuần cấu trúc nhân quả `<= cutoff`.".to_owned()
    } else if ctx.is_derivatives_t0 {
        format!(
            "- **Vi cấu trúc Sàn:** Phái sinh / `T+0` 2 chiều (`Long/Short`), định cỡ `1% NAV / 1R`, Optimal Fixed R lịch sử `{:.1}R`.",
            ctx.optimal_fixed_r
        )
    } else {
        format!(
            "- **Cổng Sinh Tồn & Fox DNA:** `{}` | Beneish: `{}` | Nhóm hành vi: `{}` | Optimal Fixed R: `{:.1}R`.",
            if ctx.corporate_safe {
                "ĐẠT 5/5 Không được chết"
            } else {
                "CẢNH BÁO RỦI RO TÀI CHÍNH"
            },
            ctx.beneish_label,
            ctx.fox_tier_label,
            ctx.optimal_fixed_r
        )
    };

    let keylevel_txt = ctx
        .medio_keylevel
        .map_or_else(|| "Đang kiến tạo".to_owned(), |v| format!("{v:.2}"));
    let nukida_txt = ctx.nukida_active_summary.clone().unwrap_or_else(|| {
        "Chưa nén xong 123BO mới — ưu tiên kê chờ phản ứng tại Keylevel".to_owned()
    });

    let tranche_note = if ctx.is_derivatives_t0 {
        "Đi vốn `T+0`: Rủi ro `1.0% NAV` trên `1R`, tự động dời `SL` về `Breakeven` ngay khi chạm `+1.0R`, hủy lệnh `Limit` nếu giá chạy bỏ xa `>= 1.5R`."
    } else {
        "Đi vốn Cơ sở `T+2.5`: Chia **3 lô `1/3 – 1/3 – 1/3`** làm tròn bội số `100` cổ phiếu. Nếu thủng mức phòng thủ đầu tiên khi giữ 2 lô, kích hoạt **`Cắt 1/2` bán ngay lô đã khả dụng**; kích hoạt `Time-Stop T+3` nếu hàng về không bứt thoát."
    };

    let fox_devil = if ctx.medio_paradox_th4 {
        "Xu hướng đã đi >= 3 nhịp đẩy liên tiếp (`Nghịch lý Trường hợp 4 Medio`) — coi chừng Cáo kéo rướn nhịp cuối để phân phối!"
    } else if ctx.blackbox_stars <= 2 {
        "Dòng tiền Hộp đen chưa đồng thuận mạnh (`<= 2★`) — nếu nến nổ Vol nhưng râu trên dài quá 1/3 phải đề phòng Bull-trap T+3!"
    } else {
        "Nếu phiên tới nhảy GAP cao xa khỏi Đường chạm rồi đóng nến đỏ nuốt ngược (`Kill Nến Xanh` / `False Break 2 nến`), kịch bản tăng bị vô hiệu hóa — tuyệt đối không mua đuổi ngoài vùng Entry!"
    };

    let is_stand_aside = ctx.recommended_side == "STAND_ASIDE"
        || ctx.guard_change_cash_alert
        || (!ctx.corporate_safe && !ctx.blind_drill_unrevealed && !ctx.is_derivatives_t0);

    let section3_md = if is_stand_aside {
        format!(
            "#### 3. Chiến lược Phòng thủ (`Playbook {pb}`) & Kỷ luật Bảo toàn Vốn\n\
- **Mốc quan sát phòng thủ:** Keylevel kháng cự hồi: **`{kl}`** | **Đáy hỗ trợ cắt lỗ cứng:** **`{sl:.2}`**.\n\
- **Hướng dẫn hành động:** Tuyệt đối đứng ngoài chưa mở mua mới; nếu đang kẹt hàng canh nhịp hồi về Keylevel/Kháng cự để hạ tỷ trọng và cắt dứt khoát nếu thủng đáy hỗ trợ.",
            pb = ctx.recommended_playbook,
            kl = keylevel_txt,
            sl = ctx.stop_loss,
        )
    } else {
        format!(
            "#### 3. Chiến lược Đề xuất (`Playbook {pb}`) & Kịch bản Lệnh\n\
- **Vùng Entry chuẩn:** `{entry:.2}` | **Stop-Loss cấu trúc:** `{sl:.2}` | **TP1 (`Optimal R`):** `{tp1:.2}` | **TP2:** `{tp2:.2}` (**`R:R = {rr:.2}R`**).\n\
- **Kỷ luật thực thi:** {tranche_note}",
            pb = ctx.recommended_playbook,
            entry = ctx.entry_price,
            sl = ctx.stop_loss,
            tp1 = ctx.target_tp1,
            tp2 = ctx.target_tp2,
            rr = ctx.causal_rr,
            tranche_note = tranche_note,
        )
    };

    let md = format!(
        "### {stance_vi}\n\
**Đối tượng:** `{sym}` · Khung `{iv}` · Mốc `{as_of}` *(advisory_only = true)*\n\n\
#### 1. Bối cảnh Thượng nguồn & Hồ sơ Hành vi\n\
- **Nhiệt kế Tổng vốn:** `{ceil}` {guard}\n\
{safety_line}\n\n\
#### 2. Chẩn đoán Tam Hợp `QMV × Medio × Nukida`\n\
- **Chu kỳ & Dòng tiền QMV:** `{node}` | Hộp đen: **`{stars}★ ({mom})`** | VPA: `{vpa}`.\n\
- **Cấu trúc Medio:** `{mtrend}` | `Keylevel quan trọng`: **`{kl}`** {dia}{nml}.\n\
- **Mẫu hình Nukida `123BO`:** {nukida} *(Điểm hội tụ 13 yếu tố: `{nscore:.0}%`)*.\n\n\
{section3_md}\n\n\
> **🦊 Phản biện Cáo (`Fox Devil's Advocate`):** {fox_devil}\n\
*(Trả lời cho truy vấn: \"{q}\")*",
        sym = ctx.display_symbol,
        iv = ctx.interval,
        as_of = ctx.as_of_label,
        ceil = ctx.exposure_ceiling_label,
        guard = if ctx.guard_change_cash_alert {
            "— **CẢNH BÁO ĐỔI GÁC!**"
        } else {
            ""
        },
        node = ctx.cycle_node_label,
        stars = ctx.blackbox_stars,
        mom = ctx.blackbox_momentum,
        vpa = ctx.vpa_state_label,
        mtrend = ctx.medio_trend_label,
        kl = keylevel_txt,
        dia = if ctx.medio_diamond {
            "· 💎 **Hợp lưu Kim cương (Đỉnh cũ == Fibo 0.5–0.618)**"
        } else {
            ""
        },
        nml = if ctx.medio_no_mans_land {
            "· ⚠️ **Đang ở Lưng chừng (No-Man's Land)**"
        } else {
            ""
        },
        nukida = nukida_txt,
        nscore = ctx.nukida_score_pct,
        section3_md = section3_md,
        q = user_question.chars().take(90).collect::<String>(),
    );

    let mut chips = vec![AgentActionChipDto {
        chip_id: "chip_draw_setup".to_owned(),
        kind: "draw_setup_on_chart".to_owned(),
        label_vi: if is_stand_aside {
            "📐 Vẽ Mốc Phòng Thủ Keylevel Lên Chart".to_owned()
        } else {
            format!(
                "📐 Vẽ Keylevel + 123BO + R:R ({}) Lên Chart",
                ctx.recommended_playbook
            )
        },
        ticker: ctx.display_symbol.clone(),
        interval: ctx.interval.clone(),
        playbook_id: ctx.recommended_playbook.clone(),
        side: if is_stand_aside {
            "STAND_ASIDE".to_owned()
        } else {
            ctx.recommended_side.clone()
        },
        medio_keylevel: ctx.medio_keylevel,
        nukida_touch_line: ctx.nukida_touch_line,
        entry_price: ctx.entry_price,
        stop_loss: ctx.stop_loss,
        target_tp1: ctx.target_tp1,
        target_tp2: Some(ctx.target_tp2),
    }];

    if !is_stand_aside {
        chips.push(AgentActionChipDto {
            chip_id: "chip_open_planner".to_owned(),
            kind: "open_trade_planner".to_owned(),
            label_vi: if ctx.is_derivatives_t0 {
                if ctx.recommended_side == "SHORT" {
                    "🧮 Mở Phiếu SHORT S11 1% NAV (T+0)".to_owned()
                } else {
                    "🧮 Mở Phiếu Tính Hợp Đồng 1% NAV (T+0)".to_owned()
                }
            } else {
                "🧮 Mở Phiếu Chia 3 Lô 1/3 Chuẩn Lô 100".to_owned()
            },
            ticker: ctx.display_symbol.clone(),
            interval: ctx.interval.clone(),
            playbook_id: ctx.recommended_playbook.clone(),
            side: ctx.recommended_side.clone(),
            medio_keylevel: ctx.medio_keylevel,
            nukida_touch_line: ctx.nukida_touch_line,
            entry_price: ctx.entry_price,
            stop_loss: ctx.stop_loss,
            target_tp1: ctx.target_tp1,
            target_tp2: Some(ctx.target_tp2),
        });
    }

    chips.push(AgentActionChipDto {
        chip_id: "chip_run_backtest".to_owned(),
        kind: "run_playbook_backtest".to_owned(),
        label_vi: format!(
            "🧪 Kiểm Định Backtest {} Tại Dock Dưới",
            ctx.recommended_playbook
        ),
        ticker: ctx.display_symbol.clone(),
        interval: ctx.interval.clone(),
        playbook_id: ctx.recommended_playbook.clone(),
        side: if is_stand_aside {
            "STAND_ASIDE".to_owned()
        } else {
            ctx.recommended_side.clone()
        },
        medio_keylevel: ctx.medio_keylevel,
        nukida_touch_line: ctx.nukida_touch_line,
        entry_price: ctx.entry_price,
        stop_loss: ctx.stop_loss,
        target_tp1: ctx.target_tp1,
        target_tp2: Some(ctx.target_tp2),
    });

    (md, chips)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_qmv_acp_fail_closed_policy() {
        // Mandatory Invariant #11 (`TEST-QMV-ACP-FAIL-CLOSED-POLICY`):
        // 1. Scrubs all 13 foreign API/Cloud keys.
        // 2. Rejects `--yolo` and `--dangerously-skip-permissions`.
        // 3. Enforces `oauth-personal` (rejects paid-key-only servers).
        // 4. Allows `sumi_*` MCP tools (`allow-once`) and denies `bash_exec` / `write_file`
        //    strictly with `reject-once` (NEVER `cancelled` when a reject option exists),
        //    and isolates streaming notifications by `sessionId` (0 stream bleed).
        assert_eq!(SCRUBBED_FOREIGN_CREDENTIAL_ENV_VARS.len(), 13);

        let tmp = tempfile::tempdir().unwrap();
        let cfg = AcpSubprocessConfig::for_agy_acp("agy", tmp.path())
            .with_default_model(Some("gemini-4-neon"));

        let mut dirty_env: Vec<(String, String)> = SCRUBBED_FOREIGN_CREDENTIAL_ENV_VARS
            .iter()
            .map(|k| ((*k).to_owned(), "LEAKED_SECRET".to_owned()))
            .collect();
        dirty_env.push(("PATH".to_owned(), "/usr/bin".to_owned()));
        let cleaned = cfg.build_scrubbed_env(dirty_env);
        for &forbidden in SCRUBBED_FOREIGN_CREDENTIAL_ENV_VARS {
            assert!(
                !cleaned.contains_key(forbidden),
                "Foreign credential {forbidden} MUST be scrubbed!"
            );
        }
        assert_eq!(
            cleaned.get("AGY_ACP_DEFAULT_MODEL").map(String::as_str),
            Some("gemini-4-neon")
        );

        let mut yolo_cfg = cfg.clone();
        yolo_cfg.args.push("--yolo".to_owned());
        assert!(matches!(
            yolo_cfg.validate_safety(),
            Err(AcpError::ForbiddenUnsafeFlag(_))
        ));

        let mut skip_cfg = cfg.clone();
        skip_cfg
            .args
            .push("--dangerously-skip-permissions".to_owned());
        assert!(matches!(
            skip_cfg.validate_safety(),
            Err(AcpError::ForbiddenUnsafeFlag(_))
        ));

        // Duplex mock ACP server test
        let (client_io, server_io) = tokio::io::duplex(64 * 1024);
        let (client_r, client_w) = tokio::io::split(client_io);
        let (server_r, mut server_w) = tokio::io::split(server_io);

        let server_task = tokio::spawn(async move {
            let mut reader = BufReader::new(server_r);
            let mut line = String::new();
            let mut perm_id = 500_u64;

            loop {
                line.clear();
                let n = reader.read_line(&mut line).await.unwrap();
                if n == 0 {
                    break;
                }
                let msg: Value = serde_json::from_str(line.trim()).unwrap();
                let id = msg.get("id").cloned();
                let method = msg.get("method").and_then(Value::as_str).unwrap_or("");

                match method {
                    "initialize" => {
                        let resp = json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "protocolVersion": 1,
                                "authMethods": [
                                    { "id": "gemini-api-key", "name": "Paid Key" },
                                    { "id": "oauth-personal", "name": "Personal OAuth" }
                                ],
                                "agentCapabilities": { "sessionCapabilities": { "resume": true } }
                            }
                        });
                        server_w
                            .write_all(format!("{resp}\n").as_bytes())
                            .await
                            .unwrap();
                    }
                    "authenticate" => {
                        assert_eq!(
                            msg.pointer("/params/methodId").and_then(Value::as_str),
                            Some("oauth-personal")
                        );
                        let resp = json!({ "jsonrpc": "2.0", "id": id, "result": {} });
                        server_w
                            .write_all(format!("{resp}\n").as_bytes())
                            .await
                            .unwrap();
                    }
                    "session/new" => {
                        let resp = json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": { "sessionId": "sess_sumi_copilot" }
                        });
                        server_w
                            .write_all(format!("{resp}\n").as_bytes())
                            .await
                            .unwrap();
                    }
                    "session/prompt" => {
                        let sid = msg
                            .pointer("/params/sessionId")
                            .and_then(Value::as_str)
                            .unwrap()
                            .to_owned();

                        // 1. Allowlisted Sumi Agent MCP tool -> `allow-once`
                        perm_id += 1;
                        let req_allow = json!({
                            "jsonrpc": "2.0",
                            "id": perm_id,
                            "method": "session/request_permission",
                            "params": {
                                "sessionId": sid,
                                "toolCall": { "toolCallId": "t1", "title": "Call mcp__sumi-mcp__sumi_symbol_6step_diagnosis" },
                                "options": [
                                    { "optionId": "allow-once", "name": "Allow once", "kind": "allow_once" },
                                    { "optionId": "reject-once", "name": "Reject once", "kind": "reject_once" }
                                ]
                            }
                        });
                        server_w
                            .write_all(format!("{req_allow}\n").as_bytes())
                            .await
                            .unwrap();
                        line.clear();
                        reader.read_line(&mut line).await.unwrap();
                        let r1: Value = serde_json::from_str(line.trim()).unwrap();
                        assert_eq!(
                            r1.pointer("/result/outcome/optionId")
                                .and_then(Value::as_str),
                            Some("allow-once")
                        );

                        // 2. Unapproved shell tool `bash_exec` -> MUST return `reject-once`, NOT `cancelled`!
                        perm_id += 1;
                        let req_deny = json!({
                            "jsonrpc": "2.0",
                            "id": perm_id,
                            "method": "session/request_permission",
                            "params": {
                                "sessionId": sid,
                                "toolCall": { "toolCallId": "t2", "title": "Run bash_exec(rm -rf /)" },
                                "options": [
                                    { "optionId": "allow-once", "name": "Allow once", "kind": "allow_once" },
                                    { "optionId": "reject-once", "name": "Reject once", "kind": "reject_once" }
                                ]
                            }
                        });
                        server_w
                            .write_all(format!("{req_deny}\n").as_bytes())
                            .await
                            .unwrap();
                        line.clear();
                        reader.read_line(&mut line).await.unwrap();
                        let r2: Value = serde_json::from_str(line.trim()).unwrap();
                        assert_eq!(
                            r2.pointer("/result/outcome/outcome")
                                .and_then(Value::as_str),
                            Some("selected")
                        );
                        assert_eq!(
                            r2.pointer("/result/outcome/optionId")
                                .and_then(Value::as_str),
                            Some("reject-once")
                        );

                        // 3. Emit an interleaved foreign-session chunk (must NOT bleed!) + own-session chunk
                        let foreign_chunk = json!({
                            "jsonrpc": "2.0",
                            "method": "session/update",
                            "params": {
                                "sessionId": "sess_other_background",
                                "update": {
                                    "sessionUpdate": "agent_message_chunk",
                                    "content": { "type": "text", "text": "BLEED_FROM_OTHER_SESSION" }
                                }
                            }
                        });
                        let own_chunk = json!({
                            "jsonrpc": "2.0",
                            "method": "session/update",
                            "params": {
                                "sessionId": sid,
                                "update": {
                                    "sessionUpdate": "agent_message_chunk",
                                    "content": { "type": "text", "text": "Phân tích FPT chuẩn Tam Hợp QMV × Medio × Nukida." }
                                }
                            }
                        });
                        let done = json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": { "stopReason": "end_turn" }
                        });
                        server_w
                            .write_all(format!("{foreign_chunk}\n{own_chunk}\n{done}\n").as_bytes())
                            .await
                            .unwrap();
                    }
                    _ => {}
                }
            }
        });

        let mut client = AcpClient::new(client_r, client_w, PermissionPolicy::sumi_mcp_allowlist());
        let init = client.initialize().await.unwrap();
        assert_eq!(
            client
                .authenticate_oauth_only(&init)
                .await
                .unwrap()
                .as_deref(),
            Some("oauth-personal")
        );

        // Verify paid-key-only server is rejected
        let paid_only = InitializeResult {
            protocol_version: 1,
            auth_methods: vec![AuthMethodDescriptor {
                id: "gemini-api-key".to_owned(),
                name: "Paid".to_owned(),
                description: None,
            }],
            agent_info: None,
            agent_capabilities: Value::Null,
        };
        assert!(matches!(
            client.ensure_oauth_method_advertised(&paid_only),
            Err(AcpError::OAuthMethodUnavailable { .. })
        ));

        let sess = client.new_session(tmp.path(), Vec::new()).await.unwrap();
        let (mut tx, mut rx) = mpsc::unbounded_channel();
        let res = client
            .prompt_turn(&sess.session_id, "Khám FPT", &mut tx)
            .await
            .unwrap();
        assert_eq!(res.stop_reason, StopReason::EndTurn);
        drop(tx);

        let mut collected = String::new();
        while let Some(ev) = rx.recv().await {
            if let SessionUpdateEvent::AgentMessageChunk {
                content: ContentBlock::Text { text },
            } = ev
            {
                collected.push_str(&text);
            }
        }
        assert!(!collected.contains("BLEED_FROM_OTHER_SESSION"));
        assert!(collected.contains("Tam Hợp QMV"));

        drop(client);
        server_task.await.unwrap();
    }
}
