//! Unified Antigravity ACP (`agy acp`) JSON-RPC & Inline `⚠` Stream Failure Classifier,
//! Per-Chunk `ProvisionalFailureTracker` (`Orca` `acp-provisional-failure-notices.ts` parity),
//! Single-Account Quota-Group Cooldown Tracker (`gemini` vs `3p`, zero multi-account rotation),
//! and `&_a_m_p_;_` post-tool artifact scrubber (`OpenMausBot` `antigravity.ts` parity).

use crate::{ContentBlock, InitializeResult, SessionUpdateEvent, StopReason};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Mutex;

/// Maximum valid reset horizon accepted from upstream quota headers/notices (`8 days` in ms).
pub const MAX_QUOTA_RESET_WAIT_MS: u64 = 8 * 24 * 3_600_000;

/// Conservative default cooldown (`5 minutes`) when `429 / RESOURCE_EXHAUSTED` carries no explicit reset timer.
pub const DEFAULT_QUOTA_FALLBACK_COOLDOWN_MS: u64 = 5 * 60 * 1_000;

/// Maximum bytes retained when serializing/inspecting `error.data` from JSON-RPC error envelopes.
pub const MAX_RPC_ERROR_DATA_BYTES: usize = 4_096;

const GOOGLE_RPC_STATUS_CODES: &[&str] = &[
    "CANCELLED",
    "UNKNOWN",
    "INVALID_ARGUMENT",
    "DEADLINE_EXCEEDED",
    "NOT_FOUND",
    "ALREADY_EXISTS",
    "PERMISSION_DENIED",
    "RESOURCE_EXHAUSTED",
    "FAILED_PRECONDITION",
    "ABORTED",
    "OUT_OF_RANGE",
    "UNIMPLEMENTED",
    "INTERNAL",
    "UNAVAILABLE",
    "DATA_LOSS",
    "UNAUTHENTICATED",
];

/// Strip `agy_acp_server`'s entity-escaped `^(?:&_a_m_p_;_\s*)+` prefix emitted at the start
/// of a text run immediately following a tool call (`OpenMausBot` `cleanAntigravityTextStart`).
#[must_use]
pub fn clean_antigravity_text_start(mut delta: &str) -> &str {
    const TOKEN: &str = "&_a_m_p_;_";
    while let Some(rest) = delta.strip_prefix(TOKEN) {
        delta = rest.trim_start_matches(char::is_whitespace);
    }
    delta
}

/// Strip `^(?:&_a_m_p_;_[ \t]*)+` while preserving leading `\r`/`\n` warning-frame boundaries so
/// post-tool `&_a_m_p_;_\n⚠ ...\n` notices are still classified before reaching the UI stream.
fn strip_antigravity_wire_token_preserve_newlines(mut delta: &str) -> (&str, bool) {
    const TOKEN: &str = "&_a_m_p_;_";
    let mut stripped_any = false;
    while let Some(rest) = delta.strip_prefix(TOKEN) {
        stripped_any = true;
        delta = rest.trim_start_matches([' ', '\t']);
    }
    (delta, stripped_any)
}

/// Parse the first `major.minor.patch` semantic version tuple embedded in a CLI version string
/// (e.g. `"1.5.14"`, `"agy 1.5.14 (darwin-arm64)"`, `"v1.6.0-rc1"`).
#[must_use]
pub fn parse_agy_semver(raw: &str) -> Option<(u32, u32, u32)> {
    for raw_tok in
        raw.split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']' | ','))
    {
        let tok = raw_tok
            .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '.')
            .trim_start_matches(['v', 'V']);
        let mut parts = tok.split('.');
        let (Some(maj_s), Some(min_s), Some(pat_raw)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let pat_digits: String = pat_raw.chars().take_while(char::is_ascii_digit).collect();
        if pat_digits.is_empty() {
            continue;
        }
        if let (Ok(maj), Ok(min), Ok(pat)) = (
            maj_s.parse::<u32>(),
            min_s.parse::<u32>(),
            pat_digits.parse::<u32>(),
        ) {
            return Some((maj, min, pat));
        }
    }
    None
}

#[must_use]
pub fn is_agy_version_at_least(raw: &str, min_ver: (u32, u32, u32)) -> bool {
    parse_agy_semver(raw).is_some_and(|v| v >= min_ver)
}

/// Returns `true` when the running native `agy` CLI (`>= 1.5.14`) automatically opens the system
/// browser itself upon receiving `authenticate`, so callers MUST NOT invoke a second browser tab.
#[must_use]
pub fn agy_natively_opens_browser_on_authenticate(
    init: &InitializeResult,
    probed_version: Option<&str>,
) -> bool {
    if let Some(ref info) = init.agent_info
        && is_agy_version_at_least(&info.version, (1, 5, 14))
    {
        return true;
    }
    probed_version.is_some_and(|v| is_agy_version_at_least(v, (1, 5, 14)))
}

/// Bound an optional JSON-RPC `error.data` payload to `<= 4 KB` so large Go stack traces never
/// bloat memory while preserving diagnostic fields (`details`, `message`, `reason`).
#[must_use]
pub fn clamp_rpc_error_data(data: Option<&Value>) -> Option<Value> {
    let val = data?;
    if val.is_null() {
        return None;
    }
    if let Some(s) = val.as_str() {
        if s.len() <= MAX_RPC_ERROR_DATA_BYTES {
            return Some(Value::String(s.to_owned()));
        }
        let truncated: String = s.chars().take(MAX_RPC_ERROR_DATA_BYTES).collect();
        return Some(Value::String(truncated));
    }
    if let Ok(serialized) = serde_json::to_string(val) {
        if serialized.len() <= MAX_RPC_ERROR_DATA_BYTES {
            return Some(val.clone());
        }
        let truncated: String = serialized.chars().take(MAX_RPC_ERROR_DATA_BYTES).collect();
        return Some(Value::String(truncated));
    }
    None
}

/// Extract searchable diagnostic text from `error.data` (`<= 4 KB`).
#[must_use]
pub fn flatten_rpc_error_data_text(data: Option<&Value>) -> String {
    let Some(val) = data else {
        return String::new();
    };
    if let Some(s) = val.as_str() {
        return s.chars().take(MAX_RPC_ERROR_DATA_BYTES).collect();
    }
    let mut parts = Vec::new();
    for ptr in [
        "/details",
        "/message",
        "/reason",
        "/error/message",
        "/error/status",
    ] {
        if let Some(s) = val.pointer(ptr).and_then(Value::as_str)
            && !s.trim().is_empty()
        {
            parts.push(s.trim().to_owned());
        }
    }
    if let Ok(raw_json) = serde_json::to_string(val) {
        let bounded: String = raw_json.chars().take(MAX_RPC_ERROR_DATA_BYTES).collect();
        if !parts.iter().any(|p| p == &bounded) {
            parts.push(bounded);
        }
    }
    let joined = parts.join(" ");
    joined.chars().take(MAX_RPC_ERROR_DATA_BYTES).collect()
}

/// Civil days from `1970-01-01` (Howard Hinnant algorithm) for zero-dependency ISO-8601 UTC parsing.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = year - i64::from(month <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u32;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + i64::from(doe) - 719_468
}

fn parse_iso8601_epoch_ms(ts: &str) -> Option<i64> {
    let s = ts.trim();
    if s.len() < 20 || s.as_bytes().get(4) != Some(&b'-') || s.as_bytes().get(7) != Some(&b'-') {
        return None;
    }
    let b = s.as_bytes();
    if b.get(10) != Some(&b'T') && b.get(10) != Some(&b't') {
        return None;
    }
    let year: i64 = s.get(0..4)?.parse().ok()?;
    let month: u32 = s.get(5..7)?.parse().ok()?;
    let day: u32 = s.get(8..10)?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let hour: u32 = s.get(11..13)?.parse().ok()?;
    let min: u32 = s.get(14..16)?.parse().ok()?;
    let sec: u32 = s.get(17..19)?.parse().ok()?;
    if hour > 23 || min > 59 || sec > 60 {
        return None;
    }
    let mut rest = s.get(19..)?;
    let mut frac_ms: i64 = 0;
    if let Some(after_dot) = rest.strip_prefix('.') {
        let digits: String = after_dot.chars().take_while(char::is_ascii_digit).collect();
        rest = &after_dot[digits.len()..];
        if !digits.is_empty() {
            let mut padded = digits;
            padded.truncate(3);
            while padded.len() < 3 {
                padded.push('0');
            }
            frac_ms = padded.parse::<i64>().unwrap_or(0);
        }
    }
    let offset_sec: i64 = if rest == "Z" || rest == "z" {
        0
    } else {
        let off = rest.strip_prefix('+').or_else(|| rest.strip_prefix('-'))?;
        let sign: i64 = if rest.starts_with('-') { -1 } else { 1 };
        let (oh, om) = if let Some((h_s, m_s)) = off.split_once(':') {
            (h_s.parse::<i64>().ok()?, m_s.parse::<i64>().ok()?)
        } else if off.len() == 4 {
            (
                off[0..2].parse::<i64>().ok()?,
                off[2..4].parse::<i64>().ok()?,
            )
        } else {
            return None;
        };
        sign * (oh * 3600 + om * 60)
    };

    let days = days_from_civil(year, month, day);
    let utc_secs =
        days * 86_400 + i64::from(hour) * 3_600 + i64::from(min) * 60 + i64::from(sec) - offset_sec;
    Some(utc_secs * 1_000 + frac_ms)
}

fn parse_duration_sequence_ms(mut rest: &str) -> Option<u64> {
    let mut total_ms: f64 = 0.0;
    let mut parts_parsed = 0usize;

    while parts_parsed < 6 {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == ',');
        if let Some(after_and) = rest
            .strip_prefix("and ")
            .or_else(|| rest.strip_prefix("AND "))
        {
            rest = after_and.trim_start();
        }
        let num_len = rest
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .map(char::len_utf8)
            .sum::<usize>();
        if num_len == 0 || num_len > 20 {
            break;
        }
        let Ok(amount) = rest[..num_len].parse::<f64>() else {
            break;
        };
        if !amount.is_finite() || amount < 0.0 {
            break;
        }
        rest = rest[num_len..].trim_start_matches(' ');

        let unit_len = rest
            .chars()
            .take_while(|c| c.is_ascii_alphabetic() || *c == 'µ' || *c == 'μ')
            .map(char::len_utf8)
            .sum::<usize>();
        if unit_len == 0 {
            break;
        }
        let unit_raw = &rest[..unit_len];
        let unit_low = unit_raw.to_lowercase();
        let mult_ms: f64 = match unit_low.as_str() {
            "ns" | "nanosecond" | "nanoseconds" => 1e-6,
            "us" | "µs" | "μs" | "microsecond" | "microseconds" => 1e-3,
            "ms" | "millisecond" | "milliseconds" => 1.0,
            "s" | "sec" | "secs" | "second" | "seconds" => 1_000.0,
            "m" | "min" | "mins" | "minute" | "minutes" => 60_000.0,
            "h" | "hr" | "hrs" | "hour" | "hours" => 3_600_000.0,
            "d" | "day" | "days" => 86_400_000.0,
            _ => break,
        };
        total_ms += amount * mult_ms;
        parts_parsed += 1;
        rest = &rest[unit_len..];
    }

    if parts_parsed == 0 || !total_ms.is_finite() || total_ms <= 0.0 {
        return None;
    }
    let rounded = total_ms.round() as u64;
    (rounded > 0 && rounded <= MAX_QUOTA_RESET_WAIT_MS).then_some(rounded)
}

fn find_case_insensitive_after<'a>(haystack: &'a str, needle_lower: &str) -> Option<&'a str> {
    let hay_bytes = haystack.as_bytes();
    let n_bytes = needle_lower.as_bytes();
    if n_bytes.is_empty() || hay_bytes.len() < n_bytes.len() {
        return None;
    }
    for idx in 0..=(hay_bytes.len() - n_bytes.len()) {
        if !haystack.is_char_boundary(idx) || !haystack.is_char_boundary(idx + n_bytes.len()) {
            continue;
        }
        if hay_bytes[idx..idx + n_bytes.len()]
            .iter()
            .zip(n_bytes.iter())
            .all(|(a, b)| a.to_ascii_lowercase() == *b)
        {
            return Some(&haystack[idx + n_bytes.len()..]);
        }
    }
    None
}

/// Extract upstream usage-limit reset wait in milliseconds (`<= 8 days`), supporting:
/// - `quotaResetTimeStamp` ISO-8601 timestamps
/// - `quotaResetDelay` / `retryDelay` Go durations (`"2h30m0s"`, `"4m42s"`, `"45s"`)
/// - Human notices (`"Resets in 2h30m0s."`, `"reset after 15 minutes"`, `"Please retry in 30s"`)
#[must_use]
pub fn parse_provider_reset_wait_ms(text: &str, now_epoch_ms: i64) -> Option<u64> {
    if let Some(after_ts) = find_case_insensitive_after(text, "quotaresettimestamp") {
        let trimmed = after_ts.trim_start_matches(['"', '\'', ' ', ':']);
        let token: String = trimmed
            .chars()
            .take_while(|c| !c.is_whitespace() && !matches!(c, '"' | '\'' | ',' | ']' | '}'))
            .collect();
        if let Some(epoch_ms) = parse_iso8601_epoch_ms(&token) {
            let delta = epoch_ms - now_epoch_ms;
            if delta > 0 && (delta as u64) <= MAX_QUOTA_RESET_WAIT_MS {
                return Some(delta as u64);
            }
        }
    }

    for key in ["quotaresetdelay", "retrydelay"] {
        if let Some(after_key) = find_case_insensitive_after(text, key) {
            let trimmed = after_key.trim_start_matches(['"', '\'', ' ', ':']);
            if let Some(ms) = parse_duration_sequence_ms(trimmed) {
                return Some(ms);
            }
        }
    }

    for lead in [
        "resets in ",
        "reset in ",
        "resets after ",
        "reset after ",
        "retry in ",
    ] {
        if let Some(after_lead) = find_case_insensitive_after(text, lead)
            && let Some(ms) = parse_duration_sequence_ms(after_lead)
        {
            return Some(ms);
        }
    }

    None
}

/// Render a calm Vietnamese countdown string from milliseconds (e.g. `"2 giờ 30 phút"`, `"5 phút"`).
#[must_use]
pub fn format_reset_wait_vi(wait_ms: u64) -> String {
    let total_secs = (wait_ms / 1_000).max(1);
    let days = total_secs / 86_400;
    let hours = (total_secs % 86_400) / 3_600;
    let mins = (total_secs % 3_600) / 60;
    let secs = total_secs % 60;

    if days > 0 {
        if hours > 0 {
            format!("{days} ngày {hours} giờ")
        } else {
            format!("{days} ngày")
        }
    } else if hours > 0 {
        if mins > 0 {
            format!("{hours} giờ {mins} phút")
        } else {
            format!("{hours} giờ")
        }
    } else if mins > 0 {
        format!("{mins} phút")
    } else {
        format!("{secs} giây")
    }
}

// ============================================================================
// Single-Account Quota-Group Cooldown Tracker (`gemini` vs `3p` — Zero Account Rotation)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgyQuotaGroup {
    Gemini,
    #[serde(rename = "3p")]
    ThirdParty,
    All,
}

impl AgyQuotaGroup {
    /// Map a model identifier to its Antigravity single-account quota allowance (`Orca` `agyQuotaGroup`).
    #[must_use]
    pub fn from_model_id(model: Option<&str>) -> Self {
        let Some(raw) = model.map(str::trim).filter(|s| !s.is_empty()) else {
            return Self::All;
        };
        let low = raw.to_ascii_lowercase();
        let stripped = low
            .strip_prefix("google/")
            .or_else(|| low.strip_prefix("anthropic/"))
            .or_else(|| low.strip_prefix("openai/"))
            .unwrap_or(&low);
        if stripped.starts_with("gemini-")
            || stripped.starts_with("gemma-")
            || stripped.starts_with("tab_")
            || stripped.contains("orchestrator")
        {
            Self::Gemini
        } else if stripped.starts_with("claude-")
            || stripped.starts_with("gpt-")
            || stripped == "o1"
            || stripped == "o3"
            || stripped == "o4"
            || stripped.starts_with("o1-")
            || stripped.starts_with("o3-")
            || stripped.starts_with("o4-")
        {
            Self::ThirdParty
        } else {
            Self::All
        }
    }

    #[must_use]
    pub const fn label_vi(self) -> &'static str {
        match self {
            Self::Gemini => "nhóm mô hình Gemini",
            Self::ThirdParty => "nhóm mô hình đối tác (Claude / GPT-OSS)",
            Self::All => "phiên mô hình hiện tại",
        }
    }

    #[must_use]
    pub const fn alternate_hint_vi(self) -> &'static str {
        match self {
            Self::Gemini => {
                "Bạn có thể chuyển tạm sang mô hình nhóm đối tác (nếu tài khoản hỗ trợ) hoặc tiếp tục làm việc bình thường với Động cơ Cố vấn Định lượng Rust cục bộ."
            }
            Self::ThirdParty => {
                "Bạn có thể chuyển về nhóm mô hình Gemini (ví dụ `Gemini 4 Neon` / `Gemini 3.8 Flash`) hoặc tiếp tục với Động cơ Cố vấn Định lượng Rust cục bộ."
            }
            Self::All => {
                "Hệ thống tự động chuyển mượt sang Động cơ Cố vấn Định lượng Rust cục bộ (0 tốn thêm lượt thử mù)."
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaCooldownActive {
    pub group: AgyQuotaGroup,
    pub reset_at_epoch_ms: i64,
    pub remaining_ms: u64,
    pub user_message_vi: String,
}

#[derive(Debug, Default)]
struct QuotaGroupState {
    cooldowns_until_ms: BTreeMap<AgyQuotaGroup, i64>,
}

/// Thread-safe single-account quota cooldown tracker (`0` Keychain scraping, `0` account rotation).
#[derive(Debug, Default)]
pub struct QuotaGroupTracker {
    inner: Mutex<QuotaGroupState>,
}

impl QuotaGroupTracker {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record_quota_exhausted(
        &self,
        model_id: Option<&str>,
        raw_notice: &str,
        now_epoch_ms: i64,
    ) -> QuotaCooldownActive {
        let trimmed_model = model_id.map(str::trim).filter(|s| !s.is_empty());
        let group = match trimmed_model {
            None => AgyQuotaGroup::Gemini,
            Some(explicit) => AgyQuotaGroup::from_model_id(Some(explicit)),
        };
        let wait_ms = parse_provider_reset_wait_ms(raw_notice, now_epoch_ms)
            .unwrap_or(DEFAULT_QUOTA_FALLBACK_COOLDOWN_MS);
        let reset_at = now_epoch_ms.saturating_add(wait_ms as i64);
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let prev = guard.cooldowns_until_ms.get(&group).copied().unwrap_or(0);
        let effective_reset = prev.max(reset_at);
        guard.cooldowns_until_ms.insert(group, effective_reset);
        let rem_ms = (effective_reset - now_epoch_ms).max(1) as u64;
        QuotaCooldownActive {
            group,
            reset_at_epoch_ms: effective_reset,
            remaining_ms: rem_ms,
            user_message_vi: format!(
                "Đã chạm hạn mức tạm thời trên {} (hồi lại sau khoảng {}). {}",
                group.label_vi(),
                format_reset_wait_vi(rem_ms),
                group.alternate_hint_vi()
            ),
        }
    }

    #[must_use]
    pub fn check_cooldown(
        &self,
        model_id: Option<&str>,
        now_epoch_ms: i64,
    ) -> Option<QuotaCooldownActive> {
        let trimmed_model = model_id.map(str::trim).filter(|s| !s.is_empty());
        let group = match trimmed_model {
            // On `sumi-agent` / `yumeko` clients, an unspecified (`None`) model always resolves
            // to `agy acp`'s default Gemini allowance unless overridden.
            None => AgyQuotaGroup::Gemini,
            Some(explicit) => AgyQuotaGroup::from_model_id(Some(explicit)),
        };
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard
            .cooldowns_until_ms
            .retain(|_, &mut exp| exp > now_epoch_ms);

        let candidate = if let Some(&all_exp) = guard.cooldowns_until_ms.get(&AgyQuotaGroup::All) {
            Some((AgyQuotaGroup::All, all_exp))
        } else if group != AgyQuotaGroup::All {
            guard
                .cooldowns_until_ms
                .get(&group)
                .copied()
                .map(|exp| (group, exp))
        } else {
            guard
                .cooldowns_until_ms
                .iter()
                .max_by_key(|(_, exp)| **exp)
                .map(|(&grp, &exp)| (grp, exp))
        };

        candidate.map(|(active_grp, exp)| {
            let rem_ms = (exp - now_epoch_ms).max(1) as u64;
            QuotaCooldownActive {
                group: active_grp,
                reset_at_epoch_ms: exp,
                remaining_ms: rem_ms,
                user_message_vi: format!(
                    "Đang trong thời gian nghỉ hạn mức của {} (còn khoảng {}). {}",
                    active_grp.label_vi(),
                    format_reset_wait_vi(rem_ms),
                    active_grp.alternate_hint_vi()
                ),
            }
        })
    }

    pub fn clear_all(&self) {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.cooldowns_until_ms.clear();
    }
}

// ============================================================================
// Unified Failure Taxonomy (`RPC` + Inline `⚠` Stream Notices)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcpFailureKind {
    QuotaExhausted,
    AuthRequired,
    VerificationRequired,
    NetworkTransient,
    PoisonedSession,
    ProviderExecutorError,
    Cancelled,
}

impl AcpFailureKind {
    #[must_use]
    pub const fn priority(self) -> u8 {
        match self {
            Self::PoisonedSession => 6,
            Self::QuotaExhausted => 5,
            Self::VerificationRequired => 4,
            Self::AuthRequired => 3,
            Self::NetworkTransient => 2,
            Self::ProviderExecutorError => 1,
            Self::Cancelled => 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpClassifiedFailure {
    pub kind: AcpFailureKind,
    pub reset_wait_ms: Option<u64>,
    pub invalidate_session: bool,
    pub raw_detail: String,
    pub user_message_vi: String,
}

#[must_use]
pub fn is_poisoned_session_text(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    low.contains("corrupted thought signature")
        || low.contains("invalid `signature` in `thinking` block")
        || low.contains(".thinking.signature: field required")
        || low.contains("model_placeholder_")
        || low.contains("plan model not specified")
        || low.contains("failed to rebuild agent:")
        || low.contains("session not found:")
        || low.contains("file or media data is empty, corrupted, or malformed")
}

#[must_use]
pub fn is_verification_required_text(text: &str) -> bool {
    if text.len() > 16_384 {
        return false;
    }
    let trimmed = text.trim();
    if let Some(after_warn) = trimmed.strip_prefix('\u{26a0}') {
        let clean = after_warn
            .trim_start_matches(['\u{fe0e}', '\u{fe0f}'])
            .trim_matches([' ', '\t']);
        if clean == "Verification Required" {
            return true;
        }
    }
    let has_validation_reason = text.contains("reason:VALIDATION_REQUIRED")
        || (text.contains("\"reason\"") && text.contains("\"VALIDATION_REQUIRED\""));
    let has_403 = text.contains("PERMISSION_DENIED")
        || text.contains("(403)")
        || text.contains("Error 403")
        || text.contains("code 403");
    has_validation_reason && has_403
}

#[must_use]
pub fn has_strict_quota_signal(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    low.contains("individual quota reached")
        || low.contains("you have exhausted your quota")
        || low.contains("you have exhausted your capacity")
        || low.contains("resource_exhausted")
        || low.contains("resourceexhausted")
        || low.contains("quota_exhausted")
        || low.contains("quotaexhausted")
        || low.contains("http 429")
        || low.contains("error 429")
        || low.contains("code 429")
        || low.contains("status 429")
        || low.contains("(429)")
        || low.contains("too many requests")
        || low.contains("rate limit")
        || low.contains("rate_limit")
        || low.contains("rate-limit")
        || low.contains("ratelimit")
}

#[must_use]
pub fn is_transient_network_or_sleep_text(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    low.contains("there was a network issue connecting to the server")
        || low.contains("getaddrinfo")
        || low.contains("enotfound")
        || low.contains("eai_again")
        || low.contains("network unreachable")
        || low.contains("enetunreach")
        || low.contains("ehostunreach")
        || low.contains("connection reset")
        || low.contains("econnreset")
        || low.contains("econnrefused")
        || low.contains("etimedout")
        || low.contains("authentication service unavailable")
        || low.contains("authentication required check failed")
        || low.contains("sign-in service")
}

fn is_explicit_sign_in_asked_text(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    if low.contains("authentication service unavailable")
        || low.contains("authentication required check failed")
    {
        return false;
    }
    low.contains("authentication required")
        || low.contains("authentication is required")
        || low.contains("sign-in required")
        || low.contains("sign in required")
        || low.contains("signin required")
        || low.contains("sign-in is required")
        || low.contains("sign in is required")
        || low.contains("log-in required")
        || low.contains("login required")
        || low.contains("unauthenticated")
        || low.contains("not logged in")
        || low.contains("not signed in")
        || low.contains("sign in again")
        || low.contains("please sign in")
        || low.contains("please log in")
        || low.contains("login expired")
        || low.contains("please re-authenticate")
        || low.contains("re-authentication required")
        || low.contains("invalid_grant")
        || low.contains("token revoked")
        || low.contains("token has been revoked")
        || low.contains("credentials revoked")
        || low.contains("oauth_sign_in_required")
}

fn build_classified_failure(
    kind: AcpFailureKind,
    raw_detail: &str,
    now_epoch_ms: i64,
) -> AcpClassifiedFailure {
    let bounded_raw: String = raw_detail.trim().chars().take(600).collect();
    let reset_wait_ms = if kind == AcpFailureKind::QuotaExhausted {
        parse_provider_reset_wait_ms(raw_detail, now_epoch_ms)
    } else {
        None
    };
    let invalidate_session = kind == AcpFailureKind::PoisonedSession;
    let user_message_vi = match kind {
        AcpFailureKind::QuotaExhausted => match reset_wait_ms {
            Some(ms) => format!(
                "Phiên Antigravity ACP tạm chạm hạn mức mô hình (hồi lại sau khoảng {}) — chuyển sang Động cơ Cố vấn Định lượng Rust cục bộ",
                format_reset_wait_vi(ms)
            ),
            None => "Phiên Antigravity ACP tạm chạm hạn mức mô hình — chuyển sang Động cơ Cố vấn Định lượng Rust cục bộ".to_owned(),
        },
        AcpFailureKind::AuthRequired => {
            "Phiên Antigravity ACP cần đăng nhập Google cá nhân (`agy acp --login`) — chuyển sang Động cơ Cố vấn Định lượng Rust cục bộ".to_owned()
        }
        AcpFailureKind::VerificationRequired => {
            "Tài khoản Google Antigravity yêu cầu xác minh bảo mật bổ sung (`Verification Required`) — chuyển sang Động cơ Cố vấn Định lượng Rust cục bộ".to_owned()
        }
        AcpFailureKind::NetworkTransient => {
            "Kết nối mạng / DNS tạm thời gián đoạn (ví dụ vừa mở máy sau khi nghỉ) — phiên OAuth vẫn an toàn, chuyển sang Động cơ Cố vấn Định lượng Rust cục bộ".to_owned()
        }
        AcpFailureKind::PoisonedSession => {
            "Phiên hội thoại ACP cũ có chữ ký suy luận hoặc cấu hình model không tương thích — đã làm sạch ID phiên cho lượt kế tiếp và trả lời bằng Động cơ Định lượng Rust cục bộ".to_owned()
        }
        AcpFailureKind::ProviderExecutorError => {
            "Máy chủ Antigravity ACP gặp lỗi thực thi tạm thời — chuyển sang Động cơ Cố vấn Định lượng Rust cục bộ".to_owned()
        }
        AcpFailureKind::Cancelled => "Đã dừng lượt phản hồi theo yêu cầu".to_owned(),
    };

    AcpClassifiedFailure {
        kind,
        reset_wait_ms,
        invalidate_session,
        raw_detail: bounded_raw,
        user_message_vi,
    }
}

/// Classify a JSON-RPC error (`code` + `message` + `error.data`).
#[must_use]
pub fn classify_acp_rpc_error(
    code: i64,
    message: &str,
    data: Option<&Value>,
    now_epoch_ms: i64,
) -> AcpClassifiedFailure {
    let data_text = flatten_rpc_error_data_text(data);
    let combined = if data_text.is_empty() {
        message.to_owned()
    } else {
        format!("{message}\n{data_text}")
    };

    if is_poisoned_session_text(&combined) {
        return build_classified_failure(AcpFailureKind::PoisonedSession, &combined, now_epoch_ms);
    }
    if is_verification_required_text(&combined) {
        return build_classified_failure(
            AcpFailureKind::VerificationRequired,
            &combined,
            now_epoch_ms,
        );
    }
    if has_strict_quota_signal(&combined) {
        return build_classified_failure(AcpFailureKind::QuotaExhausted, &combined, now_epoch_ms);
    }
    if is_transient_network_or_sleep_text(&combined) {
        return build_classified_failure(AcpFailureKind::NetworkTransient, &combined, now_epoch_ms);
    }
    if code == -32603
        && message
            .trim_start()
            .starts_with("No browser is available here")
    {
        return build_classified_failure(AcpFailureKind::AuthRequired, &combined, now_epoch_ms);
    }
    if code == -32000 {
        if is_explicit_sign_in_asked_text(&combined) {
            return build_classified_failure(AcpFailureKind::AuthRequired, &combined, now_epoch_ms);
        }
        let low = combined.to_ascii_lowercase();
        let mentions_auth = low.contains("authenticat")
            || low.contains("sign-in")
            || low.contains("sign in")
            || low.contains("logged in")
            || low.contains("credential");
        if mentions_auth && !low.contains("unavailable") && !low.contains("timeout") {
            return build_classified_failure(AcpFailureKind::AuthRequired, &combined, now_epoch_ms);
        }
        return build_classified_failure(
            AcpFailureKind::ProviderExecutorError,
            &combined,
            now_epoch_ms,
        );
    }
    if is_explicit_sign_in_asked_text(&combined) {
        return build_classified_failure(AcpFailureKind::AuthRequired, &combined, now_epoch_ms);
    }

    build_classified_failure(
        AcpFailureKind::ProviderExecutorError,
        &combined,
        now_epoch_ms,
    )
}

#[must_use]
pub fn classify_acp_error(err: &crate::AcpError, now_epoch_ms: i64) -> AcpClassifiedFailure {
    classify_acp_error_with_stderr(err, err.stderr_tail(), now_epoch_ms)
}

/// Classifies an `AcpError`, inspecting the sanitized multi-line `stderr` tail for transport-level
/// failures (`stdout` EOF while `agy acp` wrote `429 / RESOURCE_EXHAUSTED` / auth errors to `stderr`).
#[must_use]
pub fn classify_acp_error_with_stderr(
    err: &crate::AcpError,
    stderr_tail: Option<&str>,
    now_epoch_ms: i64,
) -> AcpClassifiedFailure {
    if matches!(
        err,
        crate::AcpError::TransportClosed
            | crate::AcpError::TransportClosedWithStderr { .. }
            | crate::AcpError::Io(_)
    ) {
        let tail = stderr_tail.map(str::trim).filter(|t| !t.is_empty());
        let err_text = err.to_string();
        let combined = match (tail, err.stderr_tail()) {
            (Some(t), Some(own)) if own == t => err_text.clone(),
            (Some(t), _) => format!("{err_text}: {t}"),
            (None, _) => err_text.clone(),
        };
        let has_stderr = tail.is_some() || err.stderr_tail().is_some();
        if has_stderr || matches!(err, crate::AcpError::Io(_)) {
            let low = combined.to_ascii_lowercase();
            let has_403 = combined.contains("PERMISSION_DENIED")
                || combined.contains("(403)")
                || combined.contains("Error 403")
                || combined.contains("code 403");
            let kind = if combined.lines().any(is_verification_required_text)
                || (low.contains("verification required") && has_403)
            {
                Some(AcpFailureKind::VerificationRequired)
            } else if has_strict_quota_signal(&combined) {
                Some(AcpFailureKind::QuotaExhausted)
            } else if is_poisoned_session_text(&combined) {
                Some(AcpFailureKind::PoisonedSession)
            } else if is_transient_network_or_sleep_text(&combined) {
                Some(AcpFailureKind::NetworkTransient)
            } else if is_explicit_sign_in_asked_text(&combined)
                || low.contains("no browser is available here")
                || low.contains("invalid_grant")
                || low.contains("unauthenticated")
            {
                Some(AcpFailureKind::AuthRequired)
            } else {
                None
            };
            return build_classified_failure(
                kind.unwrap_or(AcpFailureKind::ProviderExecutorError),
                &combined,
                now_epoch_ms,
            );
        }
    }
    match err {
        crate::AcpError::Rpc {
            code,
            message,
            data,
        } => classify_acp_rpc_error(*code, message, data.as_ref(), now_epoch_ms),
        crate::AcpError::OAuthMethodUnavailable { .. } => {
            build_classified_failure(AcpFailureKind::AuthRequired, &err.to_string(), now_epoch_ms)
        }
        crate::AcpError::TransportClosed | crate::AcpError::Io(_) => build_classified_failure(
            AcpFailureKind::ProviderExecutorError,
            &err.to_string(),
            now_epoch_ms,
        ),
        other => build_classified_failure(
            AcpFailureKind::ProviderExecutorError,
            &other.to_string(),
            now_epoch_ms,
        ),
    }
}

#[must_use]
pub fn is_antigravity_retry_notice_chunk(text: &str) -> bool {
    text.len() <= 256 && text.trim() == "\u{26a0} Model produced invalid output."
}

fn has_blank_paragraph_break(s: &str) -> bool {
    let mut saw_newline = false;
    for ch in s.chars() {
        if ch == '\n' {
            if saw_newline {
                return true;
            }
            saw_newline = true;
        } else if ch != '\r' && ch != ' ' && ch != '\t' {
            saw_newline = false;
        }
    }
    false
}

fn matches_google_rpc_status_warning(trimmed: &str) -> bool {
    let Some(rest) = trimmed.strip_prefix("\u{26a0} ") else {
        return false;
    };
    let Some((status_tok, after_space)) = rest.split_once(" (code ") else {
        return false;
    };
    if !GOOGLE_RPC_STATUS_CODES.contains(&status_tok) {
        return false;
    }
    let Some((code_digits, tail)) = after_space.split_once(')') else {
        return false;
    };
    if code_digits.is_empty()
        || code_digits.len() > 3
        || !code_digits.chars().all(|c| c.is_ascii_digit())
    {
        return false;
    }
    tail.is_empty()
        || tail.starts_with(": ")
        || tail == ":"
        || tail.starts_with(":\n")
        || tail.starts_with(":\r\n")
}

fn matches_executor_or_request_warning(trimmed: &str) -> bool {
    if let Some(rest) = trimmed.strip_prefix("\u{26a0} ") {
        if rest.starts_with("agent executor error:")
            || rest.starts_with("failed to construct executor:")
            || rest.starts_with("Session not found:")
            || rest.starts_with("Failed to rebuild agent:")
        {
            return true;
        }
        if let Some(after_rf) = rest.strip_prefix("request failed ")
            && (after_rf.starts_with("(code ")
                || after_rf.starts_with("with status ")
                || after_rf.starts_with("with empty body (code "))
        {
            return true;
        }
    }
    trimmed == "failed to construct executor: plan model not specified"
        || trimmed
            == "failed to construct executor: plan model not specified; you must specify a valid model"
        || trimmed == "API key not valid. Please pass a valid API key."
        || trimmed.starts_with("Agent execution error: failed to create Gemini client:")
        || trimmed.starts_with(
            "Agent connection was lost and could not be re-established: Failed to rebuild agent:",
        )
        || trimmed.starts_with("Failed to rebuild agent:")
        || trimmed.starts_with("Session not found:")
}

#[must_use]
pub fn classify_inline_provisional_warning_chunk(
    raw_chunk: &str,
    now_epoch_ms: i64,
) -> Option<AcpClassifiedFailure> {
    if raw_chunk.is_empty() || raw_chunk.len() > 16_384 {
        return None;
    }
    let trimmed = raw_chunk.trim_matches(['\r', '\n']);
    let trimmed_ws = trimmed.trim();
    if trimmed_ws.is_empty() || has_blank_paragraph_break(trimmed_ws) {
        return None;
    }

    if !trimmed_ws.contains('\n')
        && (trimmed_ws.starts_with("\u{26a0} Individual quota reached")
            || trimmed_ws.starts_with("\u{26a0} You have exhausted your quota on this model")
            || trimmed_ws.starts_with("\u{26a0} You have exhausted your capacity on this model")
            || trimmed_ws.starts_with("\u{26a0} You have exhausted your quota")
            || trimmed_ws.starts_with("\u{26a0} You have exhausted your capacity"))
    {
        return Some(build_classified_failure(
            AcpFailureKind::QuotaExhausted,
            trimmed_ws,
            now_epoch_ms,
        ));
    }

    if is_verification_required_text(trimmed_ws) && trimmed_ws.starts_with('\u{26a0}') {
        return Some(build_classified_failure(
            AcpFailureKind::VerificationRequired,
            trimmed_ws,
            now_epoch_ms,
        ));
    }

    if trimmed_ws
        == "\u{26a0} There was a network issue connecting to the server, please try again."
    {
        return Some(build_classified_failure(
            AcpFailureKind::NetworkTransient,
            trimmed_ws,
            now_epoch_ms,
        ));
    }

    let is_provider_frame = matches_google_rpc_status_warning(trimmed_ws)
        || matches_executor_or_request_warning(trimmed_ws);
    let is_poisoned_warning =
        trimmed_ws.starts_with('\u{26a0}') && is_poisoned_session_text(trimmed_ws);

    if is_provider_frame || is_poisoned_warning {
        if is_poisoned_session_text(trimmed_ws) {
            return Some(build_classified_failure(
                AcpFailureKind::PoisonedSession,
                trimmed_ws,
                now_epoch_ms,
            ));
        }
        if is_verification_required_text(trimmed_ws) {
            return Some(build_classified_failure(
                AcpFailureKind::VerificationRequired,
                trimmed_ws,
                now_epoch_ms,
            ));
        }
        if has_strict_quota_signal(trimmed_ws) {
            return Some(build_classified_failure(
                AcpFailureKind::QuotaExhausted,
                trimmed_ws,
                now_epoch_ms,
            ));
        }
        if is_transient_network_or_sleep_text(trimmed_ws) {
            return Some(build_classified_failure(
                AcpFailureKind::NetworkTransient,
                trimmed_ws,
                now_epoch_ms,
            ));
        }
        if trimmed_ws.starts_with("\u{26a0} UNAUTHENTICATED ")
            || is_explicit_sign_in_asked_text(trimmed_ws)
        {
            return Some(build_classified_failure(
                AcpFailureKind::AuthRequired,
                trimmed_ws,
                now_epoch_ms,
            ));
        }
        return Some(build_classified_failure(
            AcpFailureKind::ProviderExecutorError,
            trimmed_ws,
            now_epoch_ms,
        ));
    }

    None
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProvisionalStreamStep {
    DroppedRetryNotice,
    HeldProvisionalNotice,
    Emit(Vec<SessionUpdateEvent>),
}

#[derive(Debug, Default)]
pub struct ProvisionalFailureTracker {
    at_text_run_start: bool,
    open_line: bool,
    pending: Vec<(String, AcpClassifiedFailure)>,
}

impl ProvisionalFailureTracker {
    #[must_use]
    pub fn new() -> Self {
        Self {
            at_text_run_start: true,
            open_line: false,
            pending: Vec::new(),
        }
    }

    #[must_use]
    pub fn has_pending_failure(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn push_event(
        &mut self,
        event: SessionUpdateEvent,
        now_epoch_ms: i64,
    ) -> ProvisionalStreamStep {
        match event {
            SessionUpdateEvent::AgentMessageChunk {
                content: ContentBlock::Text { text },
                message_id,
            } => {
                if text.is_empty() {
                    return ProvisionalStreamStep::Emit(Vec::new());
                }

                let (wire_candidate, stripped_wire_tok) = if self.at_text_run_start {
                    strip_antigravity_wire_token_preserve_newlines(&text)
                } else {
                    (text.as_str(), false)
                };

                if stripped_wire_tok && wire_candidate.trim().is_empty() {
                    return ProvisionalStreamStep::Emit(Vec::new());
                }

                if message_id.is_none() {
                    if is_antigravity_retry_notice_chunk(wire_candidate) {
                        self.at_text_run_start = true;
                        self.open_line = false;
                        return ProvisionalStreamStep::DroppedRetryNotice;
                    }
                    let continues_open_line = self.open_line
                        && !wire_candidate.starts_with('\n')
                        && !wire_candidate.starts_with("\r\n")
                        && !wire_candidate.ends_with('\n');
                    if !continues_open_line
                        && let Some(failure) =
                            classify_inline_provisional_warning_chunk(wire_candidate, now_epoch_ms)
                    {
                        self.pending.push((wire_candidate.to_owned(), failure));
                        return ProvisionalStreamStep::HeldProvisionalNotice;
                    }
                }

                let cleaned = if self.at_text_run_start {
                    clean_antigravity_text_start(&text).to_owned()
                } else {
                    text
                };

                if cleaned.is_empty() {
                    return ProvisionalStreamStep::Emit(Vec::new());
                }
                self.at_text_run_start = false;
                self.open_line = !cleaned.ends_with('\n');

                let mut out = Vec::new();
                if !self.pending.is_empty() && !cleaned.trim().is_empty() {
                    for (held_text, _) in self.pending.drain(..) {
                        out.push(SessionUpdateEvent::AgentMessageChunk {
                            content: ContentBlock::Text { text: held_text },
                            message_id: None,
                        });
                    }
                }
                out.push(SessionUpdateEvent::AgentMessageChunk {
                    content: ContentBlock::Text { text: cleaned },
                    message_id,
                });
                ProvisionalStreamStep::Emit(out)
            }
            SessionUpdateEvent::AgentThoughtChunk {
                content: ContentBlock::Text { ref text },
            } => {
                self.at_text_run_start = true;
                self.open_line = false;
                let mut out = Vec::new();
                if !self.pending.is_empty() && !text.trim().is_empty() {
                    for (held_text, _) in self.pending.drain(..) {
                        out.push(SessionUpdateEvent::AgentMessageChunk {
                            content: ContentBlock::Text { text: held_text },
                            message_id: None,
                        });
                    }
                }
                out.push(event);
                ProvisionalStreamStep::Emit(out)
            }
            SessionUpdateEvent::ToolCall { .. } => {
                self.at_text_run_start = true;
                self.open_line = false;
                let mut out = Vec::new();
                if !self.pending.is_empty() {
                    for (held_text, _) in self.pending.drain(..) {
                        out.push(SessionUpdateEvent::AgentMessageChunk {
                            content: ContentBlock::Text { text: held_text },
                            message_id: None,
                        });
                    }
                }
                out.push(event);
                ProvisionalStreamStep::Emit(out)
            }
            SessionUpdateEvent::ToolCallUpdate { .. }
            | SessionUpdateEvent::AgentMessageChunk { .. }
            | SessionUpdateEvent::AgentThoughtChunk { .. }
            | SessionUpdateEvent::Other => {
                self.at_text_run_start = true;
                self.open_line = false;
                ProvisionalStreamStep::Emit(vec![event])
            }
        }
    }

    #[must_use]
    pub fn finalize_turn(
        &mut self,
        stop_reason: &StopReason,
        now_epoch_ms: i64,
    ) -> Option<AcpClassifiedFailure> {
        if !self.pending.is_empty() {
            let drained: Vec<(String, AcpClassifiedFailure)> = std::mem::take(&mut self.pending);
            let combined_raw = drained
                .iter()
                .map(|(raw, _)| raw.trim())
                .collect::<Vec<_>>()
                .join("\n");
            let mut best = drained
                .into_iter()
                .map(|(_, f)| f)
                .max_by_key(|f| f.kind.priority())?;
            if best.kind == AcpFailureKind::QuotaExhausted && best.reset_wait_ms.is_none() {
                best.reset_wait_ms = parse_provider_reset_wait_ms(&combined_raw, now_epoch_ms);
            }
            if is_poisoned_session_text(&combined_raw) {
                best = build_classified_failure(
                    AcpFailureKind::PoisonedSession,
                    &combined_raw,
                    now_epoch_ms,
                );
            }
            return Some(best);
        }

        if *stop_reason == StopReason::Refusal {
            return Some(build_classified_failure(
                AcpFailureKind::QuotaExhausted,
                "stopReason=refusal (QUOTA_EXHAUSTED)",
                now_epoch_ms,
            ));
        }

        None
    }
}

#[cfg(test)]
mod stderr_classification_tests {
    use super::*;
    use crate::AcpError;

    #[test]
    fn transport_closed_with_quota_stderr_is_quota_exhausted_and_keeps_reset_delay() {
        let noise = "x".repeat(2_100);
        let tail = format!("{noise}\n429 RESOURCE_EXHAUSTED quotaResetDelay: 2h30m0s");
        let tail: String = tail.chars().skip(tail.chars().count() - 540).collect();
        let f = classify_acp_error_with_stderr(&AcpError::TransportClosed, Some(&tail), 0);
        assert_eq!(f.kind, AcpFailureKind::QuotaExhausted);
        assert_eq!(f.reset_wait_ms, Some(9_000_000));
    }

    #[test]
    fn transport_closed_without_stderr_stays_provider_error() {
        let f = classify_acp_error(&AcpError::TransportClosed, 0);
        assert_eq!(f.kind, AcpFailureKind::ProviderExecutorError);
    }

    #[test]
    fn enriched_error_round_trips_and_auth_detected() {
        let e = AcpError::TransportClosed.with_stderr_tail("No browser is available here".into());
        assert!(e.stderr_tail().is_some());
        assert_eq!(classify_acp_error(&e, 0).kind, AcpFailureKind::AuthRequired);
    }
}
