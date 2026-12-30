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
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::{Mutex, mpsc};

pub mod error_classifier;
pub mod stderr_ring;
pub use error_classifier::*;
pub use stderr_ring::{
    SanitizedStderrRing, SharedStderrRing, join_stderr_drain, sanitize_stderr_line,
    spawn_sanitized_stderr_drain,
};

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
    Rpc {
        code: i64,
        message: String,
        data: Option<Value>,
    },
    #[error("acp_transport_closed")]
    TransportClosed,
    #[error("acp_transport_closed: {stderr_tail}")]
    TransportClosedWithStderr { stderr_tail: String },
    #[error(
        "acp_cancel_grace_timeout: worker did not acknowledge session/cancel within grace window"
    )]
    CancelGraceTimeout,
    #[error("acp_forbidden_unsafe_flag: {0}")]
    ForbiddenUnsafeFlag(String),
}

impl AcpError {
    /// Enriches transport-level errors with the sanitized `stderr` tail (non-breaking).
    #[must_use]
    pub fn with_stderr_tail(self, tail: String) -> Self {
        if tail.trim().is_empty() {
            return self;
        }
        match self {
            Self::TransportClosed | Self::TransportClosedWithStderr { .. } => {
                Self::TransportClosedWithStderr { stderr_tail: tail }
            }
            Self::Io(e) => Self::Io(std::io::Error::new(
                e.kind(),
                format!("{e}; stderr: {tail}"),
            )),
            other => other,
        }
    }

    #[must_use]
    pub fn stderr_tail(&self) -> Option<&str> {
        match self {
            Self::TransportClosedWithStderr { stderr_tail } => Some(stderr_tail.as_str()),
            _ => None,
        }
    }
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
    #[serde(other)]
    Other,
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
        #[serde(default, rename = "messageId")]
        message_id: Option<String>,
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
    /// 18 read-only bounded (`<= 6 KB`) Sumi MCP tools exposed when `SUMI_MCP_READONLY=1`
    /// (1-to-1 parity with `yumeko_agent_acp::PermissionPolicy::SUMI_CHAT_READONLY_MCP_TOOLS`).
    pub const SUMI_CHAT_READONLY_MCP_TOOLS: &'static [&'static str] = &[
        "sumi_market_topdown_radar",
        "sumi_symbol_6step_diagnosis",
        "sumi_symbol_fox_dna",
        "sumi_screener_scan",
        "sumi_strategy_fit_ranker",
        "sumi_backtest_run",
        "sumi_wfo_and_ablation",
        "sumi_compare_with_user",
        "sumi_knowledge_search",
        "sumi_skill_view",
        "sumi_kt01_analyze_symbol",
        "sumi_mtf_screen",
        "sumi_run_backtest",
        "sumi_market_breadth_rrg",
        "sumi_pit_bctc_and_armed_orders",
        "sumi_user_real_portfolio",
        "sumi_user_trade_history_forensics",
        "sumi_pretrade_mistake_guard",
    ];

    /// 6 operator/stateful Sumi MCP tools hidden from `tools/list` under `SUMI_MCP_READONLY=1`.
    pub const SUMI_OPERATOR_MUTATING_MCP_TOOLS: &'static [&'static str] = &[
        "sumi_export_kt01_verdict",
        "sumi_propose_trade_plan_overlay",
        "sumi_dojo_step_session",
        "sumi_memory_recall_and_record",
        "sumi_skill_propose_evolution",
        "sumi_routine_and_checklist",
    ];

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
        if let Some(prog_files) = std::env::var_os("ProgramFiles").map(PathBuf::from) {
            candidate_dirs.push(prog_files.join("Antigravity").join("bin"));
        }
        if let Some(appdata) = std::env::var_os("APPDATA").map(PathBuf::from) {
            candidate_dirs.push(appdata.join("npm"));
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

    let names = if cfg!(target_os = "windows")
        && !binary_name.to_ascii_lowercase().ends_with(".exe")
        && !binary_name.to_ascii_lowercase().ends_with(".cmd")
        && !binary_name.to_ascii_lowercase().ends_with(".bat")
    {
        vec![
            format!("{binary_name}.exe"),
            format!("{binary_name}.cmd"),
            format!("{binary_name}.bat"),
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

    let raw_candidate = explicit_binary.map(PathBuf::from).or(env_override);
    let candidate = match raw_candidate {
        Some(p) if p.is_file() => Some(p),
        Some(p) => find_agy_in_path(&p.to_string_lossy()).or(Some(p)),
        None => find_agy_in_path("agy"),
    };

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
            args: vec!["acp".to_owned(), "--disable-telemetry".to_owned()],
            cwd: cwd.into(),
            default_model: None,
        }
    }

    #[must_use]
    pub fn with_telemetry_disabled(mut self, disabled: bool) -> Self {
        self.args.retain(|a| a != "--disable-telemetry");
        if disabled {
            self.args.push("--disable-telemetry".to_owned());
        }
        self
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

    /// Computes a scrubbed environment map removing all 13 foreign API/Cloud keys and pinning
    /// `AGY_CLI_DISABLE_AUTO_UPDATE="true"` (never overriding `GEMINI_HOME` / file token stores).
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
        out.insert("AGY_CLI_DISABLE_AUTO_UPDATE".to_owned(), "true".to_owned());
        if let Some(ref m) = self.default_model {
            out.insert("AGY_ACP_DEFAULT_MODEL".to_owned(), m.clone());
        } else {
            out.remove("AGY_ACP_DEFAULT_MODEL");
        }
        out
    }

    pub fn spawn(&self) -> Result<Child, AcpError> {
        self.validate_safety()?;
        let resolved_bin = if self.binary.is_file() {
            self.binary.clone()
        } else if let Some(found) = find_agy_in_path(&self.binary.to_string_lossy()) {
            found
        } else if self.binary.exists() {
            self.binary.clone()
        } else {
            return Err(AcpError::BinaryNotFound(self.binary.display().to_string()));
        };
        let _ = std::fs::create_dir_all(&self.cwd);
        let is_win_cmd = cfg!(target_os = "windows")
            && resolved_bin
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
        let mut cmd = if is_win_cmd {
            let mut c = Command::new("cmd.exe");
            c.arg("/C").arg(&resolved_bin).args(&self.args);
            c
        } else {
            let mut c = Command::new(&resolved_bin);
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
        cmd.env("AGY_CLI_DISABLE_AUTO_UPDATE", "true");
        if let Some(ref model) = self.default_model {
            cmd.env("AGY_ACP_DEFAULT_MODEL", model);
        } else {
            cmd.env_remove("AGY_ACP_DEFAULT_MODEL");
        }
        Ok(cmd.spawn()?)
    }
}

pub fn validate_local_stdio_mcp_servers(servers: &[McpServerStdioSpec]) -> Result<(), AcpError> {
    for srv in servers {
        let low = srv.command.trim().to_ascii_lowercase();
        if low.starts_with("http://") || low.starts_with("https://") {
            return Err(AcpError::ForbiddenUnsafeFlag(format!(
                "http_mcp_disallowed_without_process_per_session: {}",
                srv.name
            )));
        }
    }
    Ok(())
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

    pub async fn shutdown_stdin(&mut self) {
        let _ = self.writer.shutdown().await;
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
                let session_matches = match expected_session_id {
                    Some(exp) => note_sid == Some(exp),
                    None => true,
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
                    let data = clamp_rpc_error_data(err.get("data"));
                    return Err(AcpError::Rpc {
                        code,
                        message,
                        data,
                    });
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
        validate_local_stdio_mcp_servers(&mcp_servers)?;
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
        validate_local_stdio_mcp_servers(&mcp_servers)?;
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

    pub async fn cancel_session(&mut self, session_id: &str) -> Result<(), AcpError> {
        let note = json!({
            "jsonrpc": "2.0",
            "method": "session/cancel",
            "params": { "sessionId": session_id },
        });
        self.send_json_line(&note).await
    }

    pub async fn prompt_turn(
        &mut self,
        session_id: &str,
        prompt_text: &str,
        updates_tx: &mut mpsc::UnboundedSender<SessionUpdateEvent>,
    ) -> Result<PromptResult, AcpError> {
        let (_cancel_tx, mut cancel_rx) = tokio::sync::watch::channel(false);
        self.prompt_streaming_cancelable(session_id, prompt_text, updates_tx, &mut cancel_rx)
            .await
    }

    /// Stream an ACP prompt turn while watching `cancel_rx`; if `true` is observed,
    /// immediately dispatches JSON-RPC `session/cancel` (`< 150ms`) and drains remaining frames
    /// within a `2s` grace window so the pooled `agy acp` subprocess stays alive across turns.
    pub async fn prompt_streaming_cancelable(
        &mut self,
        session_id: &str,
        prompt_text: &str,
        updates_tx: &mut mpsc::UnboundedSender<SessionUpdateEvent>,
        cancel_rx: &mut tokio::sync::watch::Receiver<bool>,
    ) -> Result<PromptResult, AcpError> {
        if *cancel_rx.borrow_and_update() {
            let _ = self.cancel_session(session_id).await;
            return Ok(PromptResult {
                stop_reason: StopReason::Cancelled,
            });
        }

        let req_id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let request = json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "method": "session/prompt",
            "params": {
                "sessionId": session_id,
                "prompt": [{ "type": "text", "text": prompt_text }],
            },
        });
        self.send_json_line(&request).await?;

        const CANCEL_DRAIN_GRACE: Duration = Duration::from_secs(2);
        let mut line = String::new();
        loop {
            line.clear();
            let read_res = tokio::select! {
                biased;
                changed = cancel_rx.changed() => {
                    if changed.is_ok() && *cancel_rx.borrow() {
                        let _ = self.cancel_session(session_id).await;
                        let deadline = tokio::time::Instant::now() + CANCEL_DRAIN_GRACE;
                        let mut drain_line = String::new();
                        loop {
                            drain_line.clear();
                            let now_inst = tokio::time::Instant::now();
                            if now_inst >= deadline {
                                return Err(AcpError::CancelGraceTimeout);
                            }
                            let rem = deadline - now_inst;
                            match tokio::time::timeout(rem, self.reader.read_line(&mut drain_line)).await {
                                Ok(Ok(0)) => {
                                    return Ok(PromptResult {
                                        stop_reason: StopReason::Cancelled,
                                    });
                                }
                                Ok(Ok(_)) => {
                                    let trimmed = drain_line.trim();
                                    if trimmed.is_empty() {
                                        continue;
                                    }
                                    if let Ok(msg) = serde_json::from_str::<Value>(trimmed)
                                        && msg.get("id").and_then(Value::as_u64) == Some(req_id)
                                    {
                                        return Ok(PromptResult {
                                            stop_reason: StopReason::Cancelled,
                                        });
                                    }
                                }
                                Ok(Err(e)) => return Err(AcpError::Io(e)),
                                Err(_) => return Err(AcpError::CancelGraceTimeout),
                            }
                        }
                    }
                    continue;
                }
                res = self.reader.read_line(&mut line) => res,
            };

            let n = read_res?;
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
                if in_method == "session/update"
                    && !is_replay
                    && note_sid == Some(session_id)
                    && let Some(update_val) = msg.pointer("/params/update")
                    && let Some(ev) = parse_session_update_event(update_val)
                {
                    let _ = updates_tx.send(ev);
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
                    let data = clamp_rpc_error_data(err.get("data"));
                    return Err(AcpError::Rpc {
                        code,
                        message,
                        data,
                    });
                }
                let raw = msg.get("result").cloned().unwrap_or(Value::Null);
                return Ok(serde_json::from_value(raw)?);
            }
        }
    }
}

/// Gracefully shut down an ACP subprocess (`OpenMausBot` `antigravity-acp.ts:560-574` parity):
/// closes & drops `ChildStdin` inside `client` FIRST so `agy acp` receives EOF, waiting up to `3s`
/// on `child.wait()` before `start_kill()`.
pub async fn shutdown_acp_child_gracefully<R, W>(mut client: AcpClient<R, W>, mut child: Child)
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    client.shutdown_stdin().await;
    drop(client);
    if child.try_wait().ok().flatten().is_none()
        && tokio::time::timeout(Duration::from_secs(3), child.wait())
            .await
            .is_err()
    {
        #[cfg(target_os = "windows")]
        if let Some(pid) = child.id() {
            let mut tk = Command::new("taskkill");
            tk.args(["/F", "/T", "/PID", &pid.to_string()])
                .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            let _ = tokio::time::timeout(Duration::from_secs(2), tk.status()).await;
        }
        let _ = child.start_kill();
        let _ = tokio::time::timeout(Duration::from_millis(500), child.wait()).await;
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
        "agent_message_chunk" => {
            let message_id = update_val
                .get("messageId")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned);
            text_opt.map(|text| SessionUpdateEvent::AgentMessageChunk {
                content: ContentBlock::Text { text },
                message_id,
            })
        }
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
        "tool_call_update" => Some(SessionUpdateEvent::ToolCallUpdate {
            tool_call_id: update_val
                .get("toolCallId")
                .and_then(Value::as_str)
                .unwrap_or("tc")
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
// Pooled Persistent `agy acp` Worker (`Sumi <-> Yumeko` Core ACP Parity)
// ============================================================================

/// Default idle TTL (`300s`) for secondary `agent_blind_acp_worker` reaping (`Yumeko` parity).
pub const BLIND_ACP_IDLE_REAP_SECS: u64 = 300;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SumiAgentStreamEventDto {
    pub session_key: String,
    /// `"thought"` | `"tool_call"` | `"message_chunk"` | `"status"`
    pub kind: String,
    pub text: String,
    #[serde(default)]
    pub tool_name: Option<String>,
}

#[derive(Debug, Clone)]
pub enum SumiAcpTurnOutcome {
    Completed {
        text: String,
        tool_calls: Vec<String>,
        catalog: AcpSessionCatalog,
        used_delta_prompt: bool,
    },
    Cancelled {
        partial_text: String,
        tool_calls: Vec<String>,
        catalog: AcpSessionCatalog,
    },
}

fn current_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

struct PooledWorkerInner {
    child: Child,
    stderr_ring: SharedStderrRing,
    stderr_drain: tokio::task::JoinHandle<()>,
    client: AcpClient<ChildStdout, ChildStdin>,
    init: InitializeResult,
    catalog: AcpSessionCatalog,
    sessions_by_thread: HashMap<String, String>,
    applied_configs_by_thread: HashMap<String, (Option<String>, Option<String>)>,
    last_grounded_sigs: HashMap<String, String>,
    last_used_at: Instant,
}

/// Shuts a pooled worker down FIRST, then joins the `stderr` drain (`<= 250 ms`) and returns the
/// sanitized tail for classification (order matters: the child must be dead/EOF before snapshot).
async fn shutdown_pooled_worker(w: PooledWorkerInner) -> Option<String> {
    shutdown_acp_child_gracefully(w.client, w.child).await;
    join_stderr_drain(&w.stderr_ring, w.stderr_drain).await
}

fn apply_quota_cooldown(
    tracker: &QuotaGroupTracker,
    classified: &mut AcpClassifiedFailure,
    model: Option<&str>,
    now_ms: i64,
) {
    if classified.kind == AcpFailureKind::QuotaExhausted {
        let cd = tracker.record_quota_exhausted(model, &classified.raw_detail, now_ms);
        classified.user_message_vi = cd.user_message_vi;
        classified.reset_wait_ms = Some(cd.remaining_ms);
    }
}

pub struct PooledAgyAcpWorker {
    clean_cwd: PathBuf,
    mcp_servers: Vec<McpServerStdioSpec>,
    inner: Mutex<Option<PooledWorkerInner>>,
    quota_tracker: QuotaGroupTracker,
    active_cancels: std::sync::Mutex<HashMap<String, tokio::sync::watch::Sender<bool>>>,
}

impl PooledAgyAcpWorker {
    #[must_use]
    pub fn new(clean_cwd: PathBuf, mcp_servers: Vec<McpServerStdioSpec>) -> Self {
        Self {
            clean_cwd,
            mcp_servers,
            inner: Mutex::new(None),
            quota_tracker: QuotaGroupTracker::new(),
            active_cancels: std::sync::Mutex::new(HashMap::new()),
        }
    }

    #[must_use]
    pub fn quota_tracker(&self) -> &QuotaGroupTracker {
        &self.quota_tracker
    }

    /// Trigger immediate `< 150ms` cooperative `session/cancel` for an active turn (or all turns on this worker).
    /// Returns the number of in-flight turns signalled.
    pub fn cancel_active_turn(&self, thread_key: Option<&str>) -> usize {
        let guard = self
            .active_cancels
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut count = 0usize;
        for (key, tx) in guard.iter() {
            if thread_key.is_none_or(|tk| key == tk || key.starts_with(&format!("{tk}::"))) {
                let _ = tx.send(true);
                count += 1;
            }
        }
        count
    }

    /// Reap the pooled child process gracefully (`stdin` EOF -> `<= 3s` `wait()` -> `start_kill()`)
    /// if unlocked and idle for at least `max_idle` (`300s` for `agent_blind_acp_worker`).
    pub async fn reap_if_idle(&self, max_idle: Duration) -> bool {
        let Ok(mut guard) = self.inner.try_lock() else {
            return false;
        };
        let should_reap = guard.as_mut().is_some_and(|w| {
            w.child.try_wait().ok().flatten().is_some() || w.last_used_at.elapsed() >= max_idle
        });
        if should_reap && let Some(old) = guard.take() {
            shutdown_acp_child_gracefully(old.client, old.child).await;
            return true;
        }
        false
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
            worker.applied_configs_by_thread.remove(thread_key);
            worker.last_grounded_sigs.remove(thread_key);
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
        let cat = resumed.extract_catalog();
        worker.applied_configs_by_thread.insert(
            thread_key.to_owned(),
            (cat.current_model.clone(), cat.current_thought_level.clone()),
        );
        worker.catalog = cat;
        worker
            .sessions_by_thread
            .insert(thread_key.to_owned(), resumed.session_id);
        worker.last_used_at = Instant::now();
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
        match self
            .run_prompt_turn_streaming_cancelable(
                thread_key,
                system_preamble_once,
                new_session_dialogue_xml,
                user_prompt,
                user_prompt,
                None,
                model,
                thought_level,
                None,
                |_| {},
            )
            .await
        {
            Ok(SumiAcpTurnOutcome::Completed {
                text,
                tool_calls,
                catalog,
                ..
            }) => Ok((text, tool_calls, catalog)),
            Ok(SumiAcpTurnOutcome::Cancelled {
                partial_text,
                tool_calls,
                catalog,
            }) => Ok((partial_text, tool_calls, catalog)),
            Err(fail) => Err(AcpError::Rpc {
                code: -32000,
                message: fail.user_message_vi,
                data: None,
            }),
        }
    }

    /// Full streaming, cancelable (`Esc` `< 150ms`), `last_grounded_sig`-deduplicated ACP turn runner
    /// with per-chunk `ProvisionalFailureTracker`, single-account `QuotaGroupTracker`, and explicit
    /// `explicit_binary_override` for deterministic offline/mock unit tests.
    #[allow(clippy::too_many_arguments)]
    pub async fn run_prompt_turn_streaming_cancelable<F>(
        &self,
        thread_key: &str,
        system_preamble_once: &str,
        new_session_dialogue_xml: Option<&str>,
        full_grounded_user_prompt: &str,
        delta_user_prompt: &str,
        grounded_sig: Option<&str>,
        model: Option<&str>,
        thought_level: Option<&str>,
        explicit_binary_override: Option<&Path>,
        mut on_event: F,
    ) -> Result<SumiAcpTurnOutcome, AcpClassifiedFailure>
    where
        F: FnMut(SumiAgentStreamEventDto),
    {
        let now_ms = current_epoch_ms();
        if let Some(cd) = self.quota_tracker.check_cooldown(model, now_ms) {
            return Err(AcpClassifiedFailure {
                kind: AcpFailureKind::QuotaExhausted,
                reset_wait_ms: Some(cd.remaining_ms),
                invalidate_session: false,
                raw_detail: "quota_group_cooldown".to_owned(),
                user_message_vi: cd.user_message_vi,
            });
        }

        let cancel_slot_key = format!("{thread_key}::{}", current_epoch_ms().saturating_add(1));
        let (cancel_tx, mut cancel_rx) = tokio::sync::watch::channel(false);
        {
            let mut cg = self
                .active_cancels
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            cg.insert(cancel_slot_key.clone(), cancel_tx);
        }
        struct CancelSlotDropGuard<'a> {
            map: &'a std::sync::Mutex<HashMap<String, tokio::sync::watch::Sender<bool>>>,
            key: String,
        }
        impl Drop for CancelSlotDropGuard<'_> {
            fn drop(&mut self) {
                if let Ok(mut g) = self.map.lock() {
                    g.remove(&self.key);
                }
            }
        }
        let _cancel_guard = CancelSlotDropGuard {
            map: &self.active_cancels,
            key: cancel_slot_key,
        };

        let mut guard = {
            let lock_fut = self.inner.lock();
            tokio::pin!(lock_fut);
            loop {
                if *cancel_rx.borrow() {
                    return Ok(SumiAcpTurnOutcome::Cancelled {
                        partial_text: String::new(),
                        tool_calls: Vec::new(),
                        catalog: AcpSessionCatalog::default(),
                    });
                }
                tokio::select! {
                    g = &mut lock_fut => break g,
                    res = cancel_rx.changed() => {
                        if res.is_err() || *cancel_rx.borrow() {
                            return Ok(SumiAcpTurnOutcome::Cancelled {
                                partial_text: String::new(),
                                tool_calls: Vec::new(),
                                catalog: AcpSessionCatalog::default(),
                            });
                        }
                    }
                }
            }
        };

        let needs_respawn = match guard.as_mut() {
            Some(w) => w.child.try_wait().ok().flatten().is_some(),
            None => true,
        };
        if needs_respawn {
            if let Some(old) = guard.take() {
                let _ = shutdown_pooled_worker(old).await;
            }
            let AgyProbeStatus::Available { binary_path, .. } =
                probe_agy_binary(explicit_binary_override)
            else {
                return Err(classify_acp_error(
                    &AcpError::BinaryNotFound("agy".to_owned()),
                    current_epoch_ms(),
                ));
            };
            let cfg = AcpSubprocessConfig::for_agy_acp(binary_path, &self.clean_cwd)
                .with_default_model(model);
            let mut child = cfg
                .spawn()
                .map_err(|e| classify_acp_error(&e, current_epoch_ms()))?;
            let (stderr_ring, stderr_drain) = match child.stderr.take() {
                Some(se) => spawn_sanitized_stderr_drain(se, None),
                None => (
                    std::sync::Arc::new(std::sync::Mutex::new(SanitizedStderrRing::new())),
                    tokio::spawn(async {}),
                ),
            };
            let stdin = child.stdin.take().ok_or_else(|| {
                classify_acp_error(&AcpError::TransportClosed, current_epoch_ms())
            })?;
            let stdout = child.stdout.take().ok_or_else(|| {
                classify_acp_error(&AcpError::TransportClosed, current_epoch_ms())
            })?;
            let mut client = AcpClient::new(stdout, stdin, PermissionPolicy::sumi_mcp_allowlist());
            let init = match tokio::time::timeout(Duration::from_secs(20), client.initialize())
                .await
            {
                Ok(Ok(res)) => res,
                Ok(Err(e)) => {
                    shutdown_acp_child_gracefully(client, child).await;
                    let tail = join_stderr_drain(&stderr_ring, stderr_drain).await;
                    let now = current_epoch_ms();
                    let mut classified = classify_acp_error_with_stderr(&e, tail.as_deref(), now);
                    apply_quota_cooldown(&self.quota_tracker, &mut classified, model, now);
                    return Err(classified);
                }
                Err(_) => {
                    shutdown_acp_child_gracefully(client, child).await;
                    let tail = join_stderr_drain(&stderr_ring, stderr_drain).await;
                    let now = current_epoch_ms();
                    let mut classified =
                        classify_acp_rpc_error(-32001, "initialize_timeout", None, now);
                    if let Some(t) = tail.as_deref().filter(|t| has_strict_quota_signal(t)) {
                        classified = classify_acp_error_with_stderr(
                            &AcpError::TransportClosed,
                            Some(t),
                            now,
                        );
                    }
                    apply_quota_cooldown(&self.quota_tracker, &mut classified, model, now);
                    return Err(classified);
                }
            };
            // NEVER call `authenticate_oauth_only` unconditionally before `new_session`
            // (`agy >= 1.5.14` opens a browser tab and blocks 300s on `authenticate`!).
            if let Err(e) = client.ensure_oauth_method_advertised(&init) {
                shutdown_acp_child_gracefully(client, child).await;
                let tail = join_stderr_drain(&stderr_ring, stderr_drain).await;
                let now = current_epoch_ms();
                let mut classified = classify_acp_error_with_stderr(&e, tail.as_deref(), now);
                apply_quota_cooldown(&self.quota_tracker, &mut classified, model, now);
                return Err(classified);
            }

            *guard = Some(PooledWorkerInner {
                child,
                stderr_ring,
                stderr_drain,
                client,
                init,
                catalog: AcpSessionCatalog::default(),
                sessions_by_thread: HashMap::new(),
                applied_configs_by_thread: HashMap::new(),
                last_grounded_sigs: HashMap::new(),
                last_used_at: Instant::now(),
            });
        }

        let worker = guard.as_mut().expect("initialized");
        worker.last_used_at = Instant::now();
        let is_new_session = !worker.sessions_by_thread.contains_key(thread_key);
        let session_id = if let Some(existing) = worker.sessions_by_thread.get(thread_key).cloned()
        {
            existing
        } else {
            let sess = match tokio::time::timeout(
                Duration::from_secs(20),
                worker
                    .client
                    .new_session(&self.clean_cwd, self.mcp_servers.clone()),
            )
            .await
            {
                Ok(Ok(s)) => s,
                Ok(Err(e)) => {
                    let tail = match guard.take() {
                        Some(dead) => shutdown_pooled_worker(dead).await,
                        None => None,
                    };
                    let now = current_epoch_ms();
                    let mut classified = classify_acp_error_with_stderr(&e, tail.as_deref(), now);
                    apply_quota_cooldown(&self.quota_tracker, &mut classified, model, now);
                    return Err(classified);
                }
                Err(_) => {
                    let tail = match guard.take() {
                        Some(dead) => shutdown_pooled_worker(dead).await,
                        None => None,
                    };
                    let now = current_epoch_ms();
                    let mut classified =
                        classify_acp_rpc_error(-32001, "new_session_timeout", None, now);
                    if let Some(t) = tail.as_deref().filter(|t| has_strict_quota_signal(t)) {
                        classified = classify_acp_error_with_stderr(
                            &AcpError::TransportClosed,
                            Some(t),
                            now,
                        );
                    }
                    apply_quota_cooldown(&self.quota_tracker, &mut classified, model, now);
                    return Err(classified);
                }
            };
            let cat = sess.extract_catalog();
            worker.applied_configs_by_thread.insert(
                thread_key.to_owned(),
                (cat.current_model.clone(), cat.current_thought_level.clone()),
            );
            worker.catalog = cat;
            worker
                .sessions_by_thread
                .insert(thread_key.to_owned(), sess.session_id.clone());
            worker.last_grounded_sigs.remove(thread_key);
            sess.session_id
        };

        let (mut thread_applied_model, mut thread_applied_thought) = worker
            .applied_configs_by_thread
            .get(thread_key)
            .cloned()
            .unwrap_or_else(|| {
                (
                    worker.catalog.current_model.clone(),
                    worker.catalog.current_thought_level.clone(),
                )
            });

        if let Some(m) = model.filter(|s| !s.trim().is_empty())
            && thread_applied_model.as_deref() != Some(m)
            && let Ok(Ok(updated)) = tokio::time::timeout(
                Duration::from_secs(15),
                worker.client.set_config_option(&session_id, "model", m),
            )
            .await
        {
            let cat = updated.extract_catalog();
            if !cat.models.is_empty() {
                worker.catalog.models = cat.models;
            }
            thread_applied_model = Some(m.to_owned());
        }
        if let Some(tl) = thought_level.filter(|s| !s.trim().is_empty())
            && thread_applied_thought.as_deref() != Some(tl)
        {
            let cfg_id = worker.catalog.thought_config_id.clone();
            if tokio::time::timeout(
                Duration::from_secs(15),
                worker.client.set_config_option(&session_id, &cfg_id, tl),
            )
            .await
            .is_ok_and(|r| r.is_ok())
            {
                thread_applied_thought = Some(tl.to_owned());
            }
        }
        worker
            .catalog
            .current_model
            .clone_from(&thread_applied_model);
        worker
            .catalog
            .current_thought_level
            .clone_from(&thread_applied_thought);
        worker.applied_configs_by_thread.insert(
            thread_key.to_owned(),
            (thread_applied_model.clone(), thread_applied_thought),
        );

        let effective_model = thread_applied_model
            .or_else(|| model.map(ToOwned::to_owned))
            .or_else(|| worker.catalog.current_model.clone());

        let sig_unchanged = !is_new_session
            && grounded_sig.is_some_and(|sig| {
                worker
                    .last_grounded_sigs
                    .get(thread_key)
                    .is_some_and(|prev| prev == sig)
            });
        let used_delta_prompt = sig_unchanged;

        let dialogue_prefix = if is_new_session {
            new_session_dialogue_xml
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map_or_else(String::new, |xml| format!("{xml}\n\n"))
        } else {
            String::new()
        };

        let chosen_user_body = if sig_unchanged {
            delta_user_prompt
        } else {
            full_grounded_user_prompt
        };

        let full_prompt = if is_new_session && !system_preamble_once.is_empty() {
            format!(
                "{system_preamble_once}\n\n---\n\n# YÊU CẦU HIỆN TẠI TỪ CHỦ HỆ THỐNG\n{dialogue_prefix}{chosen_user_body}"
            )
        } else {
            format!("{dialogue_prefix}{chosen_user_body}")
        };

        let (mut tx, mut rx) = mpsc::unbounded_channel();
        let mut cancel_clone = cancel_rx.clone();
        let mut text = String::new();
        let mut tool_calls = Vec::new();
        let mut provisional_tracker = ProvisionalFailureTracker::new();

        let dispatch_step = |step: ProvisionalStreamStep,
                             text_buf: &mut String,
                             tools_buf: &mut Vec<String>,
                             emit_cb: &mut F| {
            match step {
                ProvisionalStreamStep::DroppedRetryNotice => {
                    emit_cb(SumiAgentStreamEventDto {
                        session_key: thread_key.to_owned(),
                        kind: "status".to_owned(),
                        text: "Mô hình đang tự tinh chỉnh lại định dạng đầu ra...".to_owned(),
                        tool_name: None,
                    });
                }
                ProvisionalStreamStep::HeldProvisionalNotice => {}
                ProvisionalStreamStep::Emit(events) => {
                    for ev in events {
                        match ev {
                            SessionUpdateEvent::AgentThoughtChunk {
                                content: ContentBlock::Text { text: t_chunk },
                            } => {
                                if !t_chunk.trim().is_empty() {
                                    emit_cb(SumiAgentStreamEventDto {
                                        session_key: thread_key.to_owned(),
                                        kind: "thought".to_owned(),
                                        text: t_chunk.trim().to_owned(),
                                        tool_name: None,
                                    });
                                }
                            }
                            SessionUpdateEvent::ToolCall { title, .. } => {
                                tools_buf.push(title.clone());
                                emit_cb(SumiAgentStreamEventDto {
                                    session_key: thread_key.to_owned(),
                                    kind: "tool_call".to_owned(),
                                    text: title.clone(),
                                    tool_name: Some(title),
                                });
                            }
                            SessionUpdateEvent::AgentMessageChunk {
                                content: ContentBlock::Text { text: m_chunk },
                                ..
                            } if !m_chunk.is_empty() => {
                                text_buf.push_str(&m_chunk);
                                emit_cb(SumiAgentStreamEventDto {
                                    session_key: thread_key.to_owned(),
                                    kind: "message_chunk".to_owned(),
                                    text: m_chunk,
                                    tool_name: None,
                                });
                            }
                            _ => {}
                        }
                    }
                }
            }
        };

        let prompt_res = {
            let client_ref = &mut worker.client;
            let prompt_fut = client_ref.prompt_streaming_cancelable(
                &session_id,
                &full_prompt,
                &mut tx,
                &mut cancel_clone,
            );
            tokio::pin!(prompt_fut);
            let turn_deadline = tokio::time::sleep(Duration::from_secs(180));
            tokio::pin!(turn_deadline);

            loop {
                tokio::select! {
                    maybe_ev = rx.recv() => {
                        if let Some(ev) = maybe_ev {
                            let step = provisional_tracker.push_event(ev, current_epoch_ms());
                            dispatch_step(step, &mut text, &mut tool_calls, &mut on_event);
                        }
                    }
                    done = &mut prompt_fut => break Some(done),
                    _ = &mut turn_deadline => break None,
                }
            }
        };
        drop(tx);
        while let Ok(ev) = rx.try_recv() {
            let step = provisional_tracker.push_event(ev, current_epoch_ms());
            dispatch_step(step, &mut text, &mut tool_calls, &mut on_event);
        }

        let end_ms = current_epoch_ms();
        match prompt_res {
            None => {
                let tail = match guard.take() {
                    Some(dead) => shutdown_pooled_worker(dead).await,
                    None => None,
                };
                let mut classified = classify_acp_rpc_error(
                    -32001,
                    "prompt_turn_timeout (180s) — agy acp không phản hồi kịp",
                    None,
                    end_ms,
                );
                if let Some(t) = tail.as_deref().filter(|t| has_strict_quota_signal(t)) {
                    classified =
                        classify_acp_error_with_stderr(&AcpError::TransportClosed, Some(t), end_ms);
                }
                apply_quota_cooldown(
                    &self.quota_tracker,
                    &mut classified,
                    effective_model.as_deref(),
                    end_ms,
                );
                Err(classified)
            }
            Some(Ok(pr)) => {
                if *cancel_rx.borrow() || pr.stop_reason == StopReason::Cancelled {
                    let catalog_snap = worker.catalog.clone();
                    if worker.child.try_wait().ok().flatten().is_some() {
                        *guard = None;
                    } else {
                        worker.last_used_at = Instant::now();
                    }
                    return Ok(SumiAcpTurnOutcome::Cancelled {
                        partial_text: text,
                        tool_calls,
                        catalog: catalog_snap,
                    });
                }
                if let Some(mut inline_fail) =
                    provisional_tracker.finalize_turn(&pr.stop_reason, end_ms)
                {
                    if inline_fail.kind == AcpFailureKind::QuotaExhausted {
                        let cd = self.quota_tracker.record_quota_exhausted(
                            effective_model.as_deref(),
                            &inline_fail.raw_detail,
                            end_ms,
                        );
                        inline_fail.user_message_vi = cd.user_message_vi;
                        inline_fail.reset_wait_ms = Some(cd.remaining_ms);
                    }
                    if inline_fail.invalidate_session {
                        worker.sessions_by_thread.remove(thread_key);
                        worker.applied_configs_by_thread.remove(thread_key);
                        worker.last_grounded_sigs.remove(thread_key);
                    }
                    if worker.child.try_wait().ok().flatten().is_some() {
                        *guard = None;
                    }
                    return Err(inline_fail);
                }

                // Empty `EndTurn` Synthesis Recovery (`BUG-03` parity with `Yumeko`):
                // ONLY permitted when `stop_reason == StopReason::EndTurn`, `0` provisional stream
                // failures, `!cancel_rx`, empty assistant prose, AND `!tool_calls.is_empty()`!
                if pr.stop_reason == StopReason::EndTurn
                    && !*cancel_rx.borrow()
                    && text.trim().is_empty()
                    && !tool_calls.is_empty()
                {
                    on_event(SumiAgentStreamEventDto {
                        session_key: thread_key.to_owned(),
                        kind: "status".to_owned(),
                        text: "Model đã hoàn tất tra cứu — đang tổng hợp câu trả lời tiếng Việt..."
                            .to_owned(),
                        tool_name: None,
                    });
                    let synth_prompt = "Hãy trình bày trực tiếp câu trả lời hoàn chỉnh bằng tiếng Việt có cấu trúc Markdown rõ ràng (Tiêu đề, mức hỗ trợ/Stop-Loss Keylevel, điều kiện vô hiệu hóa) dựa trên các bằng chứng công cụ Point-in-Time vừa tra cứu ở trên. KHÔNG gọi thêm công cụ nào nữa.";
                    let (mut rec_tx, mut rec_rx) = mpsc::unbounded_channel();
                    let mut rec_cancel = cancel_rx.clone();
                    let mut rec_tracker = ProvisionalFailureTracker::new();
                    let rec_res = {
                        let client_ref = &mut worker.client;
                        let rec_fut = client_ref.prompt_streaming_cancelable(
                            &session_id,
                            synth_prompt,
                            &mut rec_tx,
                            &mut rec_cancel,
                        );
                        tokio::pin!(rec_fut);
                        let rec_deadline = tokio::time::sleep(Duration::from_secs(90));
                        tokio::pin!(rec_deadline);
                        loop {
                            tokio::select! {
                                maybe_ev = rec_rx.recv() => {
                                    if let Some(ev) = maybe_ev {
                                        let step = rec_tracker.push_event(ev, current_epoch_ms());
                                        dispatch_step(step, &mut text, &mut tool_calls, &mut on_event);
                                    }
                                }
                                done = &mut rec_fut => break Some(done),
                                _ = &mut rec_deadline => break None,
                            }
                        }
                    };
                    drop(rec_tx);
                    while let Ok(ev) = rec_rx.try_recv() {
                        let step = rec_tracker.push_event(ev, current_epoch_ms());
                        dispatch_step(step, &mut text, &mut tool_calls, &mut on_event);
                    }
                    let rec_end_ms = current_epoch_ms();
                    match rec_res {
                        None => {
                            if let Some(dead) = guard.take() {
                                let _ = shutdown_pooled_worker(dead).await;
                            }
                            return Err(classify_acp_rpc_error(
                                -32001,
                                "prompt_recovery_timeout (90s)",
                                None,
                                rec_end_ms,
                            ));
                        }
                        Some(Ok(rec_pr)) => {
                            if *cancel_rx.borrow() || rec_pr.stop_reason == StopReason::Cancelled {
                                let catalog_snap = worker.catalog.clone();
                                if worker.child.try_wait().ok().flatten().is_some() {
                                    *guard = None;
                                } else {
                                    worker.last_used_at = Instant::now();
                                }
                                return Ok(SumiAcpTurnOutcome::Cancelled {
                                    partial_text: text,
                                    tool_calls,
                                    catalog: catalog_snap,
                                });
                            }
                            if let Some(mut rec_fail) =
                                rec_tracker.finalize_turn(&rec_pr.stop_reason, rec_end_ms)
                            {
                                if rec_fail.kind == AcpFailureKind::QuotaExhausted {
                                    let cd = self.quota_tracker.record_quota_exhausted(
                                        effective_model.as_deref(),
                                        &rec_fail.raw_detail,
                                        rec_end_ms,
                                    );
                                    rec_fail.user_message_vi = cd.user_message_vi;
                                    rec_fail.reset_wait_ms = Some(cd.remaining_ms);
                                }
                                if rec_fail.invalidate_session {
                                    worker.sessions_by_thread.remove(thread_key);
                                    worker.applied_configs_by_thread.remove(thread_key);
                                    worker.last_grounded_sigs.remove(thread_key);
                                }
                                return Err(rec_fail);
                            }
                        }
                        Some(Err(rec_err)) => {
                            let catalog_snap = worker.catalog.clone();
                            let tail = match guard.take() {
                                Some(dead) => shutdown_pooled_worker(dead).await,
                                None => None,
                            };
                            if *cancel_rx.borrow() {
                                return Ok(SumiAcpTurnOutcome::Cancelled {
                                    partial_text: text,
                                    tool_calls,
                                    catalog: catalog_snap,
                                });
                            }
                            let mut classified = classify_acp_error_with_stderr(
                                &rec_err,
                                tail.as_deref(),
                                rec_end_ms,
                            );
                            apply_quota_cooldown(
                                &self.quota_tracker,
                                &mut classified,
                                effective_model.as_deref(),
                                rec_end_ms,
                            );
                            return Err(classified);
                        }
                    }
                }

                if !text.trim().is_empty()
                    && let Some(sig) = grounded_sig
                {
                    worker
                        .last_grounded_sigs
                        .insert(thread_key.to_owned(), sig.to_owned());
                }
                let catalog_snap = worker.catalog.clone();
                if worker.child.try_wait().ok().flatten().is_some() {
                    *guard = None;
                } else {
                    worker.last_used_at = Instant::now();
                }
                Ok(SumiAcpTurnOutcome::Completed {
                    text,
                    tool_calls,
                    catalog: catalog_snap,
                    used_delta_prompt,
                })
            }
            Some(Err(err)) => {
                let catalog_snap = worker.catalog.clone();
                let tail = match guard.take() {
                    Some(dead) => shutdown_pooled_worker(dead).await,
                    None => None,
                };
                if *cancel_rx.borrow() {
                    return Ok(SumiAcpTurnOutcome::Cancelled {
                        partial_text: text,
                        tool_calls,
                        catalog: catalog_snap,
                    });
                }
                let mut classified = classify_acp_error_with_stderr(&err, tail.as_deref(), end_ms);
                apply_quota_cooldown(
                    &self.quota_tracker,
                    &mut classified,
                    effective_model.as_deref(),
                    end_ms,
                );
                Err(classified)
            }
        }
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
        if ctx.is_derivatives_t0 {
            "⏳ KIÊN NHẪN KÊ LIMIT TẠI KEYLEVEL / ĐƯỜNG CHẠM (KHÔNG MUA ĐUỔI GIÁ THỊ TRƯỜNG)"
        } else {
            "⏳ QUAN SÁT CHỜ ĐẠT PHỄU 2 BƯỚC SUMI V4 (M3 RETEST FLIP-ZONE TIẾT CUNG / M2 BREAKOUT LVN)"
        }
    } else if ctx.medio_no_mans_land
        || ctx.causal_rr < if ctx.is_derivatives_t0 { 1.0 } else { 1.2 }
    {
        "⏳ QUAN SÁT CHỜ VỀ FLIP-ZONE / KỆ ĐỠ VP60 (CHƯA ĐẠT CỔNG R:R NHÂN QUẢ)"
    } else if ctx.recommended_side == "SHORT" {
        "📉 KỊCH BẢN SHORT CÓ ĐIỀU KIỆN (T+0 PHÁI SINH · S11)"
    } else if ctx.is_derivatives_t0 {
        "📈 KỊCH BẢN LONG CÓ ĐIỀU KIỆN (T+0 PHÁI SINH · S11)"
    } else {
        "📈 KỊCH BẢN LONG CHUẨN PHỄU 2 BƯỚC SUMI V4 (M2 BREAKOUT LVN / M3 RETEST FLIP-ZONE)"
    };

    let humanize_beneish = |raw: &str| -> String {
        let t = raw.trim();
        if t.contains("exempt_financial") || t.contains("FinancialInstitutionExempt") {
            "Miễn trừ nhóm Tài chính/Ngân hàng".to_owned()
        } else if t.eq_ignore_ascii_case("insufficient_data")
            || t.contains("InsufficientData")
            || t.contains("(insufficient_data)")
        {
            "Chưa đủ BCTC 3 bảng".to_owned()
        } else if t.eq_ignore_ascii_case("Masked") || t.eq_ignore_ascii_case("N/A") {
            "Không áp dụng".to_owned()
        } else {
            t.replace("GreyWatch (", "Vùng xám · Theo dõi (")
                .replace("GreyTheo dõi (", "Vùng xám · Theo dõi (")
                .replace("Grey (", "Vùng xám · Theo dõi (")
                .replace("ManipulationRisk (", "Vùng đỏ · Cảnh báo rủi ro (")
                .replace("Red (", "Vùng đỏ · Cảnh báo rủi ro (")
                .replace("Safe (", "Vùng xanh · An toàn (")
                .replace("Clean (", "Vùng xanh · An toàn (")
                .replace("LikelyNonManipulator (", "Vùng xanh · An toàn (")
                .replace("Watch (", "Theo dõi (")
        }
    };
    let humanize_trend = |raw: &str| -> String {
        match raw.trim() {
            "Uptrend" => "Xu hướng Tăng".to_owned(),
            "Downtrend" => "Xu hướng Giảm".to_owned(),
            "Sideways" | "Range" | "Neutral" => "Đi ngang tích lũy".to_owned(),
            other => other.to_owned(),
        }
    };
    let humanize_cycle = |raw: &str| -> String {
        let t = raw.trim();
        if t.starts_with("Node0") {
            "Hộp 0 · Tích lũy đáy".to_owned()
        } else if t.starts_with("Node1") {
            "Hộp 1 · Rũ bỏ gom hàng".to_owned()
        } else if t.starts_with("Node2") {
            "Hộp 2 · Tái tích lũy đẩy giá".to_owned()
        } else if t.starts_with("Node3") {
            "Hộp 3 · Tăng tốc thân sóng".to_owned()
        } else if t.starts_with("Node4") {
            "Hộp 4 · Chững đà vùng đỉnh".to_owned()
        } else if t.starts_with("Node5") {
            "Hộp 5 · Phân phối đỉnh".to_owned()
        } else if t.starts_with("Node6") {
            "Hộp 6 · Tái phân phối".to_owned()
        } else if t.starts_with("Node7") {
            "Hộp 7 · Đè giá giảm".to_owned()
        } else if t.starts_with("Node8") {
            "Hộp 8 · Bán tháo hoảng loạn".to_owned()
        } else {
            t.to_owned()
        }
    };
    let humanize_momentum = |raw: &str| -> String {
        match raw.trim() {
            "KemHon" => "Kém hơn TT".to_owned(),
            "KhoeHon" | "TotHon" => "Khỏe hơn TT".to_owned(),
            "NgangBang" | "OnDinh" => "Ngang bằng TT".to_owned(),
            "Accelerating" | "Rising" => "Động lượng tăng tốc".to_owned(),
            "Steady" | "Flat" => "Duy trì ổn định".to_owned(),
            "Cooling" | "Decelerating" | "Falling" => "Động lượng hạ nhiệt".to_owned(),
            other => other.to_owned(),
        }
    };
    let humanize_exposure_ceiling = |raw: &str| -> String {
        raw.trim()
            .replace("EXTREME_PANIC_WASHOUT", "Rũ bỏ hoảng loạn tột độ")
            .replace("HEALTHY_ACCUMULATION", "Tích lũy & Hồi phục lành mạnh")
            .replace("BROAD_EXPANSION", "Lan tỏa đồng thuận sóng tăng")
            .replace("OVERHEATED_SATURATION", "Bão hòa quá nhiệt")
            .replace("POST_DISTRIBUTION_BULL_TRAP", "Bẫy phân phối đỉnh")
            .replace("BEARISH_CONTRACTION", "Thu hẹp suy yếu")
            .replace("BLIND_MASKED", "Khóa ẩn danh Thi Mù")
            .replace("Causal Replay Lock", "Khóa nhân quả Replay")
    };

    let beneish_vi = humanize_beneish(&ctx.beneish_label);
    let cycle_vi = humanize_cycle(&ctx.cycle_node_label);
    let mom_vi = humanize_momentum(&ctx.blackbox_momentum);
    let mtrend_vi = humanize_trend(&ctx.medio_trend_label);
    let ceil_vi = humanize_exposure_ceiling(&ctx.exposure_ceiling_label);

    let safety_line = if ctx.blind_drill_unrevealed {
        "- **Chế độ Luyện Mù (`Anti-Spoiler`):** Đã khóa ẩn danh tính mã gốc & BCTC cơ bản; đánh giá 100% thuần cấu trúc nhân quả `<= cutoff`.".to_owned()
    } else if ctx.is_derivatives_t0 {
        format!(
            "- **Vi cấu trúc Sàn:** Phái sinh / `T+0` 2 chiều (`Long/Short`), định cỡ `1% NAV / 1R`, hệ số R tối ưu lịch sử `{:.1}R`.",
            ctx.optimal_fixed_r
        )
    } else {
        format!(
            "- **Cổng Sinh Tồn & Fox DNA:** `{}` | Pháp y Beneish: `{}` | Nhóm hành vi: `{}` | Hệ số R tối ưu: `{:.1}R`.",
            if ctx.corporate_safe {
                "ĐẠT 5/5 Không được chết"
            } else {
                "CẢNH BÁO RỦI RO TÀI CHÍNH"
            },
            beneish_vi,
            ctx.fox_tier_label,
            ctx.optimal_fixed_r
        )
    };

    let keylevel_txt = ctx
        .medio_keylevel
        .map_or_else(|| "Đang kiến tạo".to_owned(), |v| format!("{v:.2}"));
    let trigger_txt = ctx.nukida_active_summary.clone().unwrap_or_else(|| {
        if ctx.is_derivatives_t0 {
            "Chưa nén xong 123BO mới — ưu tiên kê chờ phản ứng tại Keylevel".to_owned()
        } else {
            "Chưa nổ M2 (Breakout LVN ↔ QMV Signal 4) hoặc M3 (Retest Flip-Zone Tiết cung ↔ QMV Signal 3)".to_owned()
        }
    });

    let tranche_note = if ctx.is_derivatives_t0 {
        "Đi vốn `T+0`: Rủi ro `1.0% NAV` trên `1R`, tự động dời `SL` về `Breakeven` ngay khi chạm `+1.0R`, hủy lệnh `Limit` nếu giá chạy bỏ xa `>= 1.5R`."
    } else {
        "Đi vốn Cơ sở `T+2.5` theo **Hộp số Thị trường (`0 / 2 / 4 / 6 Slot × 12.5% NAV`, bội số `100` CP)**: Giải ngân **`1 Full Slot (12.5% NAV)`** tại điểm xác nhận **`M2` hoặc `M3`** (nếu vào nửa slot tại `M2` thì chỉ bồi lệnh tại `M3` khi có đệm lãi; tuyệt đối không nổ Full-Slot tự động tại nền `M1`). Quản trị thoát lệnh: `SL -6%` (dời hòa vốn `+0.6%` khi lãi `>= +12%`), `Time-Stop >= T+5` nếu chưa đạt `+4%` quay đỏ về vốn, chốt `50%` ở `2/3` sóng khi `>= +24%` và nuôi `50% Core` bám `SMA50`."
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
- **Vùng giá vào chuẩn:** `{entry:.2}` | **Mốc cắt lỗ cấu trúc:** `{sl:.2}` | **Mục tiêu TP1:** `{tp1:.2}` | **TP2:** `{tp2:.2}` (**`R:R = {rr:.2}R`**).\n\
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

    let section2_md = if ctx.is_derivatives_t0 {
        format!(
            "#### 2. Chẩn đoán Phái sinh `S11 (T+0 · Medio × Nukida 123BO)`\n\
- **Chu kỳ & Dòng tiền QMV:** `{node}` | Hộp đen: **`{stars}★ ({mom})`** | VPA: `{vpa}`.\n\
- **Cấu trúc Medio:** `{mtrend}` | `Keylevel quan trọng`: **`{kl}`** {dia}{nml}.\n\
- **Mẫu hình Nukida `123BO`:** {trig} *(Điểm hội tụ 13 yếu tố: `{nscore:.0}%`)*.",
            node = cycle_vi,
            stars = ctx.blackbox_stars,
            mom = mom_vi,
            vpa = ctx.vpa_state_label,
            mtrend = mtrend_vi,
            kl = keylevel_txt,
            dia = if ctx.medio_diamond {
                "· 💎 **Hợp lưu Kim cương (Đỉnh cũ trùng Fibo 0.5–0.618)**"
            } else {
                ""
            },
            nml = if ctx.medio_no_mans_land {
                "· ⚠️ **Đang ở vùng lưng chừng (No-Man's Land)**"
            } else {
                ""
            },
            trig = trigger_txt,
            nscore = ctx.nukida_score_pct,
        )
    } else {
        format!(
            "#### 2. Chẩn đoán Phễu 2 Bước `Sumi v4 (BB v4.1 × Medio Flip-Zone × Rolling VP60)`\n\
- **Bước 1 (Tiền Vào & Chu Kỳ):** `{node}` | Dòng tiền BB v4.1 / QMV: **`{stars}★ ({mom})`** · Ưu tiên Slot: **`{prio:.0}/100`** | VPA: `{vpa}`.\n\
- **Bước 2 (Cấu trúc Flip-Zone & Kệ VP60):** `{mtrend}` | `Flip-Zone / Keylevel`: **`{kl}`** {dia}{nml}.\n\
- **Điểm Mua Chuẩn Hóa (`M2 / M3`):** {trig}.",
            node = cycle_vi,
            stars = ctx.blackbox_stars,
            mom = mom_vi,
            prio = ctx.nukida_score_pct,
            vpa = ctx.vpa_state_label,
            mtrend = mtrend_vi,
            kl = keylevel_txt,
            dia = if ctx.medio_diamond {
                "· 💎 **Hợp lưu Kim cương (Đỉnh cũ trùng Fibo 0.5–0.618)**"
            } else {
                ""
            },
            nml = if ctx.medio_no_mans_land {
                "· ⚠️ **Đang ở vùng lưng chừng (No-Man's Land)**"
            } else {
                ""
            },
            trig = trigger_txt,
        )
    };

    let md = format!(
        "### {stance_vi}\n\
**Đối tượng:** `{sym}` · Khung `{iv}` · Mốc `{as_of}` *(Kịch bản tham khảo có điều kiện)*\n\n\
#### 1. Bối cảnh Thượng nguồn & Hộp Số Vốn\n\
- **Hộp số Thị trường & Nhiệt kế Vốn:** `{ceil}` {guard}\n\
{safety_line}\n\n\
{section2_md}\n\n\
{section3_md}\n\n\
> **🦊 Phản biện Cáo (`Fox Devil's Advocate`):** {fox_devil}\n\
*(Trả lời cho truy vấn: \"{q}\")*",
        sym = ctx.display_symbol,
        iv = ctx.interval,
        as_of = ctx.as_of_label,
        ceil = ceil_vi,
        guard = if ctx.guard_change_cash_alert {
            "— **CẢNH BÁO ĐỔI GÁC!**"
        } else {
            ""
        },
        section2_md = section2_md,
        section3_md = section3_md,
        q = user_question.chars().take(90).collect::<String>(),
    );

    let mut chips = vec![AgentActionChipDto {
        chip_id: "chip_draw_setup".to_owned(),
        kind: "draw_setup_on_chart".to_owned(),
        label_vi: if is_stand_aside {
            "📐 Vẽ Mốc Phòng Thủ Flip-Zone / Keylevel Lên Chart".to_owned()
        } else if ctx.is_derivatives_t0 {
            format!(
                "📐 Vẽ Keylevel + 123BO + R:R ({}) Lên Chart",
                ctx.recommended_playbook
            )
        } else {
            format!(
                "📐 Vẽ Flip-Zone + Target HVN + R:R ({}) Lên Chart",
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
                "🧮 Mở Phiếu Lệnh Sumi v4 (1 Slot 12.5% NAV · Lô 100)".to_owned()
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
            "🔬 Kiểm Định Backtest {} Trong Phòng Lab (WFO/MC)",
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
                ..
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

    #[tokio::test]
    async fn v35_sumi_acp_parity_no_auto_auth_streaming_cancel_delta_sig_and_idle_reap() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = AcpSubprocessConfig::for_agy_acp("agy", tmp.path());
        assert_eq!(cfg.args, vec!["acp", "--disable-telemetry"]);
        let scrubbed = cfg.build_scrubbed_env(Vec::<(String, String)>::new());
        assert_eq!(
            scrubbed
                .get("AGY_CLI_DISABLE_AUTO_UPDATE")
                .map(String::as_str),
            Some("true")
        );
        assert!(!scrubbed.contains_key("GEMINI_HOME"));
        assert!(!scrubbed.contains_key("AGY_CLI_FORCE_FILE_TOKEN_STORAGE"));

        // Cross-platform (`Unix` + `Windows MSVC`) Node.js mock `agy acp` subprocess proving:
        // 1. `authenticate` is NEVER called automatically when spawning `PooledAgyAcpWorker`;
        // 2. Follow-up turn with unchanged `grounded_sig` sends ONLY `delta_user_prompt` (~75% token drop);
        // 3. `cancel_active_turn` sends `session/cancel` < 150ms and keeps the pooled worker alive;
        // 4. `reap_if_idle` gracefully closes `ChildStdin` and reaps idle blind worker
        //    (exercising `.cmd` resolution & `taskkill /F /T` tree cleanup on Windows too!).
        let js_path = tmp.path().join("mock_agy.js");
        let log_file = tmp.path().join("prompts.log");
        let cfg_log_file = tmp.path().join("configs.log");
        let unix_shebang = if std::env::var_os("PATH")
            .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("node").is_file()))
        {
            "#!/usr/bin/env node".to_owned()
        } else if let Some(nb) = find_agy_in_path("node") {
            format!("#!{}", nb.display())
        } else {
            "#!/usr/bin/env node".to_owned()
        };
        let script = r#"__SHEBANG__
const fs = require("node:fs");
const readline = require("node:readline");
const logPath = __LOG_PATH__;
const cfgPath = __CFG_LOG_PATH__;
if (process.argv.includes("--version")) {
    process.stdout.write("mock-agy 1.5.14\n");
    process.exit(0);
}
if (!process.argv.includes("--disable-telemetry")) {
    process.stderr.write("missing --disable-telemetry\n");
    process.exit(2);
}
let sessSeq = 0;
let pendingCancelRid = null;
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
rl.on("line", (raw) => {
    const trimmed = raw.trim();
    if (!trimmed) return;
    const msg = JSON.parse(trimmed);
    const m = msg.method;
    const rid = msg.id;
    if (m === "initialize") {
        process.stdout.write(JSON.stringify({
            jsonrpc: "2.0",
            id: rid,
            result: {
                protocolVersion: 1,
                agentInfo: { name: "agy", version: "1.5.14" },
                authMethods: [{ id: "oauth-personal", name: "OAuth" }],
                agentCapabilities: { sessionCapabilities: { resume: {} } }
            }
        }) + "\n");
    } else if (m === "authenticate") {
        process.stderr.write("FORBIDDEN: PooledAgyAcpWorker MUST NOT call authenticate automatically!\n");
        process.exit(1);
    } else if (m === "session/new") {
        sessSeq += 1;
        process.stdout.write(JSON.stringify({
            jsonrpc: "2.0",
            id: rid,
            result: { sessionId: `sess_sumi_live_${sessSeq}` }
        }) + "\n");
    } else if (m === "session/set_config_option") {
        const p = msg.params || {};
        fs.appendFileSync(
            cfgPath,
            JSON.stringify({ sessionId: p.sessionId, configId: p.configId, value: p.value }) + "\n",
            "utf8"
        );
        process.stdout.write(JSON.stringify({ jsonrpc: "2.0", id: rid, result: { configOptions: [] } }) + "\n");
    } else if (m === "session/prompt") {
        const sid = msg.params.sessionId;
        const ptxt = msg.params.prompt[0].text;
        fs.appendFileSync(logPath, JSON.stringify({ sessionId: sid, len: ptxt.length, text: ptxt }) + "\n", "utf8");
        if (ptxt.includes("SLOW_CANCEL_TEST")) {
            pendingCancelRid = rid;
            process.stdout.write(JSON.stringify({
                jsonrpc: "2.0",
                method: "session/update",
                params: {
                    sessionId: sid,
                    update: {
                        sessionUpdate: "agent_thought_chunk",
                        content: { type: "text", text: "Đang suy luận..." }
                    }
                }
            }) + "\n");
        } else {
            process.stdout.write(JSON.stringify({
                jsonrpc: "2.0",
                method: "session/update",
                params: {
                    sessionId: sid,
                    update: {
                        sessionUpdate: "agent_message_chunk",
                        content: { type: "text", text: "\n\u26a0 Model produced invalid output.\n" }
                    }
                }
            }) + "\n");
            process.stdout.write(JSON.stringify({
                jsonrpc: "2.0",
                method: "session/update",
                params: {
                    sessionId: sid,
                    update: {
                        sessionUpdate: "agent_message_chunk",
                        content: { type: "text", text: "&_a_m_p_;_ Phân tích trực tiếp hoàn tất." }
                    }
                }
            }) + "\n");
            process.stdout.write(JSON.stringify({ jsonrpc: "2.0", id: rid, result: { stopReason: "end_turn" } }) + "\n");
        }
    } else if (m === "session/cancel") {
        if (pendingCancelRid !== null) {
            const targetRid = pendingCancelRid;
            pendingCancelRid = null;
            process.stdout.write(JSON.stringify({
                jsonrpc: "2.0",
                id: targetRid,
                result: { stopReason: "cancelled" }
            }) + "\n");
        }
    }
});
rl.on("close", () => process.exit(0));
"#
        .replace("__SHEBANG__", &unix_shebang)
        .replace(
            "__LOG_PATH__",
            &serde_json::to_string(&log_file.display().to_string()).unwrap(),
        )
        .replace(
            "__CFG_LOG_PATH__",
            &serde_json::to_string(&cfg_log_file.display().to_string()).unwrap(),
        );
        std::fs::write(&js_path, script).unwrap();

        #[cfg(unix)]
        let mock_agy = {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&js_path).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&js_path, perms).unwrap();
            js_path
        };
        #[cfg(windows)]
        let mock_agy = {
            let cmd_path = tmp.path().join("mock-sumi-agy.cmd");
            std::fs::write(&cmd_path, "@echo off\r\nnode \"%~dp0mock_agy.js\" %*\r\n").unwrap();
            cmd_path
        };

        let worker = PooledAgyAcpWorker::new(tmp.path().join("cwd"), Vec::new());
        let heavy_grounded = format!("HEAVY_6KB_DIAG_JSON:{}\nCâu hỏi 1", "X".repeat(5_500));

        // Turn 1: New session -> sends full grounded prompt
        let mut streamed_1 = Vec::new();
        let out1 = worker
            .run_prompt_turn_streaming_cancelable(
                "companion_daily",
                "CONSTITUTION_PREFIX",
                None,
                &heavy_grounded,
                "Câu hỏi 1",
                Some("sig_fpt_1d_bar100"),
                Some("gemini-4-neon"),
                Some("high"),
                Some(&mock_agy),
                |ev| streamed_1.push(ev),
            )
            .await
            .expect("turn 1 ok");
        match out1 {
            SumiAcpTurnOutcome::Completed {
                text,
                used_delta_prompt,
                ..
            } => {
                assert!(!used_delta_prompt);
                assert_eq!(text, "Phân tích trực tiếp hoàn tất.");
            }
            other => panic!("expected Completed, got {other:?}"),
        }

        // Turn 2: Same `grounded_sig` on resumed session -> sends ONLY delta prompt (~99% smaller)!
        let out2 = worker
            .run_prompt_turn_streaming_cancelable(
                "companion_daily",
                "CONSTITUTION_PREFIX",
                None,
                &heavy_grounded,
                "Câu hỏi nối tiếp ngắn gọn",
                Some("sig_fpt_1d_bar100"),
                Some("gemini-4-neon"),
                Some("high"),
                Some(&mock_agy),
                |_| {},
            )
            .await
            .expect("turn 2 delta ok");
        match out2 {
            SumiAcpTurnOutcome::Completed {
                used_delta_prompt, ..
            } => {
                assert!(
                    used_delta_prompt,
                    "Turn 2 with identical grounded_sig MUST use delta prompt!"
                );
            }
            other => panic!("expected Completed, got {other:?}"),
        }

        let logged: Vec<Value> = std::fs::read_to_string(&log_file)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(logged.len(), 2);
        assert!(logged[0]["len"].as_u64().unwrap() > 5_500);
        assert!(
            logged[1]["len"].as_u64().unwrap() < 100,
            "Follow-up delta prompt must omit the 6 KB diag_json block!"
        );

        // Turn 3: Mid-stream `Esc` cancel (`< 150ms`) keeps pooled worker alive for Turn 4!
        let worker_arc = std::sync::Arc::new(worker);
        let (thought_seen_tx, thought_seen_rx) = tokio::sync::oneshot::channel::<()>();
        let mut thought_tx_opt = Some(thought_seen_tx);
        let w_turn = worker_arc.clone();
        let mock_cl = mock_agy.clone();
        let turn_handle = tokio::spawn(async move {
            w_turn
                .run_prompt_turn_streaming_cancelable(
                    "companion_daily",
                    "CONSTITUTION_PREFIX",
                    None,
                    "SLOW_CANCEL_TEST",
                    "SLOW_CANCEL_TEST",
                    Some("sig_fpt_1d_bar100"),
                    None,
                    None,
                    Some(&mock_cl),
                    move |ev| {
                        if ev.kind == "thought"
                            && let Some(tx) = thought_tx_opt.take()
                        {
                            let _ = tx.send(());
                        }
                    },
                )
                .await
        });
        thought_seen_rx.await.unwrap();
        let cancel_t0 = Instant::now();
        let signalled = worker_arc.cancel_active_turn(Some("companion_daily"));
        assert_eq!(signalled, 1);
        let cancelled_res = turn_handle.await.unwrap().expect("cancel resolves cleanly");
        assert!(
            cancel_t0.elapsed() < Duration::from_millis(150),
            "Esc session/cancel latency must be < 150ms, got {:?}",
            cancel_t0.elapsed()
        );
        assert!(matches!(
            cancelled_res,
            SumiAcpTurnOutcome::Cancelled { .. }
        ));

        // Turn 4: Pooled worker is STILL alive (no respawn, delta sig still active!) + idle reap works
        let out4 = worker_arc
            .run_prompt_turn_streaming_cancelable(
                "companion_daily",
                "CONSTITUTION_PREFIX",
                None,
                &heavy_grounded,
                "Hỏi tiếp sau khi bấm Esc",
                Some("sig_fpt_1d_bar100"),
                None,
                None,
                Some(&mock_agy),
                |_| {},
            )
            .await
            .expect("worker survived cancel");
        assert!(matches!(
            out4,
            SumiAcpTurnOutcome::Completed {
                used_delta_prompt: true,
                ..
            }
        ));

        // Turn 5 & 6 (v4.5.1 Multi-Session ACP Config Isolation):
        // Switching to a second thread `"copilot:thread_2"` with `claude-opus-4-6-thinking` / `low`
        // and then switching back to `"companion_daily"` with `claude-opus-4-6-thinking` / `low`
        // MUST issue `session/set_config_option` to BOTH `sess_sumi_live_2` AND `sess_sumi_live_1`!
        let _out5 = worker_arc
            .run_prompt_turn_streaming_cancelable(
                "copilot:thread_2",
                "CONSTITUTION_PREFIX",
                None,
                &heavy_grounded,
                "Phiên 2",
                Some("sig_vcb_1d"),
                Some("claude-opus-4-6-thinking"),
                Some("low"),
                Some(&mock_agy),
                |_| {},
            )
            .await
            .expect("thread 2 ok");
        let _out6 = worker_arc
            .run_prompt_turn_streaming_cancelable(
                "companion_daily",
                "CONSTITUTION_PREFIX",
                None,
                &heavy_grounded,
                "Quay lại phiên 1 với model mới",
                Some("sig_fpt_1d_bar100"),
                Some("claude-opus-4-6-thinking"),
                Some("low"),
                Some(&mock_agy),
                |_| {},
            )
            .await
            .expect("thread 1 model sync ok");

        let cfg_logged: Vec<Value> = std::fs::read_to_string(&cfg_log_file)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert!(
            cfg_logged.iter().any(|c| {
                c["sessionId"] == "sess_sumi_live_2"
                    && c["configId"] == "model"
                    && c["value"] == "claude-opus-4-6-thinking"
            }),
            "Thread 2 must receive set_config_option(model)"
        );
        assert!(
            cfg_logged.iter().any(|c| {
                c["sessionId"] == "sess_sumi_live_1"
                    && c["configId"] == "model"
                    && c["value"] == "claude-opus-4-6-thinking"
            }),
            "Returning to Thread 1 with newly selected model MUST apply set_config_option(model) on sess_sumi_live_1!"
        );
        assert!(
            cfg_logged.iter().any(|c| {
                c["sessionId"] == "sess_sumi_live_1"
                    && c["configId"] == "thought_level"
                    && c["value"] == "low"
            }),
            "Returning to Thread 1 with newly selected thought_level MUST apply set_config_option(thought_level) on sess_sumi_live_1!"
        );

        assert!(
            worker_arc.reap_if_idle(Duration::ZERO).await,
            "reap_if_idle(0s) must gracefully reap idle worker"
        );
        assert!(
            !worker_arc.reap_if_idle(Duration::ZERO).await,
            "second reap_if_idle must be a no-op once reaped"
        );

        // Verify QuotaGroupTracker blocks default unspecified `model: None` after Gemini quota exhaustion,
        // and ProvisionalFailureTracker handles post-tool `&_a_m_p_;_\n⚠ ...`, unprefixed `Failed to rebuild agent:`,
        // and open-line prose continuation (`0` false positive)!
        let qg = QuotaGroupTracker::new();
        let now_ms = 1_760_000_000_000_i64;
        let _ = qg.record_quota_exhausted(
            Some("gemini-4-neon"),
            "\u{26a0} Individual quota reached. Resets in 1h.",
            now_ms,
        );
        assert!(qg.check_cooldown(None, now_ms + 500).is_some());
        assert!(
            qg.check_cooldown(Some("claude-sonnet-4-6"), now_ms + 500)
                .is_none()
        );
        let qg_none = QuotaGroupTracker::new();
        let cd_none = qg_none.record_quota_exhausted(
            None,
            "\u{26a0} Individual quota reached. Resets in 30m.",
            now_ms,
        );
        assert_eq!(cd_none.group, AgyQuotaGroup::Gemini);
        assert!(
            qg_none
                .check_cooldown(Some("claude-sonnet-4-6"), now_ms + 500)
                .is_none()
        );

        let mut pt = ProvisionalFailureTracker::new();
        let _ = pt.push_event(
            SessionUpdateEvent::ToolCall {
                tool_call_id: "t1".to_owned(),
                title: "sumi_symbol_360".to_owned(),
                status: Some("completed".to_owned()),
            },
            now_ms,
        );
        assert_eq!(
            pt.push_event(
                SessionUpdateEvent::AgentMessageChunk {
                    content: ContentBlock::Text {
                        text: "&_a_m_p_;_\n\u{26a0} Individual quota reached. Resets in 30m.\n"
                            .to_owned(),
                    },
                    message_id: None,
                },
                now_ms,
            ),
            ProvisionalStreamStep::HeldProvisionalNotice
        );
        assert_eq!(
            pt.finalize_turn(&StopReason::EndTurn, now_ms).unwrap().kind,
            AcpFailureKind::QuotaExhausted
        );

        let mut rb = ProvisionalFailureTracker::new();
        assert_eq!(
            rb.push_event(
                SessionUpdateEvent::AgentMessageChunk {
                    content: ContentBlock::Text {
                        text: "Agent connection was lost and could not be re-established: Failed to rebuild agent: session dropped\n"
                            .to_owned(),
                    },
                    message_id: None,
                },
                now_ms,
            ),
            ProvisionalStreamStep::HeldProvisionalNotice
        );
        let rb_out = rb.finalize_turn(&StopReason::EndTurn, now_ms).unwrap();
        assert_eq!(rb_out.kind, AcpFailureKind::PoisonedSession);
        assert!(rb_out.invalidate_session);

        let mut ol = ProvisionalFailureTracker::new();
        let _ = ol.push_event(
            SessionUpdateEvent::AgentMessageChunk {
                content: ContentBlock::Text {
                    text: "Ví dụ dòng cảnh báo: ".to_owned(),
                },
                message_id: None,
            },
            now_ms,
        );
        assert!(matches!(
            ol.push_event(
                SessionUpdateEvent::AgentMessageChunk {
                    content: ContentBlock::Text {
                        text: "\u{26a0} Verification Required".to_owned(),
                    },
                    message_id: None,
                },
                now_ms,
            ),
            ProvisionalStreamStep::Emit(_)
        ));
        assert!(ol.finalize_turn(&StopReason::EndTurn, now_ms).is_none());
    }

    #[test]
    fn test_offline_advisor_sumi_v4_cash_equity_vs_s11_derivatives_isolation() {
        let eq_ctx = OfflineAdvisorContext {
            display_symbol: "HOSE:FPT".to_owned(),
            interval: "1D".to_owned(),
            as_of_label: "2026-12-10".to_owned(),
            blind_drill_unrevealed: false,
            is_derivatives_t0: false,
            exposure_ceiling_label: "4/6 Slot (50% NAV) · Trần 2/3".to_owned(),
            guard_change_cash_alert: false,
            corporate_safe: true,
            beneish_label: "Safe (-2.41)".to_owned(),
            fox_tier_label: "DT1 Trụ Dẫn Sóng".to_owned(),
            optimal_fixed_r: 2.0,
            cycle_node_label: "Node2Reaccum".to_owned(),
            blackbox_stars: 4,
            blackbox_momentum: "Tiền Khỏe · EM03 +0.24".to_owned(),
            vpa_state_label: "Tiết cung 2A-2".to_owned(),
            medio_trend_label: "Uptrend".to_owned(),
            medio_keylevel: Some(132_000.0),
            medio_diamond: true,
            medio_no_mans_land: false,
            medio_paradox_th4: false,
            nukida_active_summary: Some(
                "M3 · Retest Tiết Cung (Medio Flip-Zone ≤2 chạm + 2A-2 · Tương ứng QMV Signal 3)"
                    .to_owned(),
            ),
            nukida_touch_line: Some(132_500.0),
            nukida_score_pct: 84.0,
            recommended_playbook: "SUMI_V4".to_owned(),
            recommended_side: "LONG".to_owned(),
            entry_price: 133_000.0,
            stop_loss: 128_500.0,
            target_tp1: 141_500.0,
            target_tp2: 146_000.0,
            causal_rr: 1.89,
        };
        let (eq_md, eq_chips) = synthesize_offline_advisor_reply("Đánh giá điểm mua FPT?", &eq_ctx);
        assert!(eq_md.contains("Sumi v4"));
        assert!(eq_md.contains("12.5% NAV"));
        assert!(eq_md.contains("M3 · Retest Tiết Cung"));
        assert!(!eq_md.contains("123BO"));
        assert!(!eq_md.contains("S10"));
        assert!(!eq_md.contains("3 lô `1/3"));
        assert!(
            eq_chips
                .iter()
                .all(|c| !c.label_vi.contains("123BO") && c.playbook_id == "SUMI_V4")
        );

        let mut deriv_ctx = eq_ctx;
        deriv_ctx.display_symbol = "HNX:VN30F1!".to_owned();
        deriv_ctx.is_derivatives_t0 = true;
        deriv_ctx.recommended_playbook = "S11".to_owned();
        deriv_ctx.nukida_active_summary = Some("Long 123BO · Touch 1310.00".to_owned());
        let (d_md, d_chips) =
            synthesize_offline_advisor_reply("Kịch bản VN30F1! hôm nay?", &deriv_ctx);
        assert!(d_md.contains("123BO") && d_md.contains("S11"));
        assert!(d_chips.iter().any(|c| c.playbook_id == "S11"));
    }
}
