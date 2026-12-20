//! Bounded, sanitized `agy acp` `stderr` drain (`O(1)` memory, tail-preserving).
//!
//! `agy acp` is spawned with `Stdio::piped()` for `stderr`; without a reader the OS pipe buffer
//! (`16–64 KB`) can fill and deadlock the child. This module drains `stderr` through a fixed
//! `2,048`-byte read buffer, redacts secrets / URLs / paths (ToS & privacy hygiene) and keeps only
//! the most recent lines for failure classification (`429 / RESOURCE_EXHAUSTED`, auth, network).

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use tokio::io::AsyncReadExt;
use tokio::process::ChildStderr;
use tokio::sync::mpsc::UnboundedSender;
use tokio::task::JoinHandle;

pub const STDERR_RING_MAX_LINES: usize = 24;
pub const STDERR_RING_MAX_BYTES: usize = 6_144;
pub const STDERR_LINE_MAX_CHARS: usize = 512;
pub const STDERR_RAW_LINE_MAX_BYTES: usize = 2_048;
pub const STDERR_TAIL_SNAPSHOT_CHARS: usize = 540;

const SENSITIVE_KEYS: &[&str] = &[
    "access_token",
    "refresh_token",
    "id_token",
    "client_secret",
    "api_key",
    "apikey",
    "code_verifier",
    "session_token",
    "token",
    "code",
    "state",
];

fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            match chars.peek() {
                Some('[') => {
                    chars.next();
                    for n in chars.by_ref() {
                        if ('@'..='~').contains(&n) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    chars.next();
                    for n in chars.by_ref() {
                        if n == '\u{7}' {
                            break;
                        }
                    }
                }
                _ => {
                    chars.next();
                }
            }
        } else if c.is_control() && c != '\t' {
            // drop other control chars
        } else {
            out.push(c);
        }
    }
    out
}

fn is_value_terminator(c: char) -> bool {
    c.is_whitespace() || matches!(c, '"' | '\'' | '&' | ',' | '}' | ')' | ']' | '<' | '>')
}

/// Redacts `?query` of every `http(s)://` URL.
fn redact_url_queries(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find("http") {
        let tail = &rest[pos..];
        let is_url = tail.starts_with("http://") || tail.starts_with("https://");
        out.push_str(&rest[..pos]);
        if !is_url {
            out.push_str("http");
            rest = &rest[pos + 4..];
            continue;
        }
        let end = tail.find(is_value_terminator).unwrap_or(tail.len());
        let url = &tail[..end];
        if let Some(q) = url.find('?') {
            out.push_str(&url[..q]);
            out.push_str("?[REDACTED_QUERY]");
        } else {
            out.push_str(url);
        }
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

fn redact_key_values(input: &str) -> String {
    let mut line = input.to_owned();
    for key in SENSITIVE_KEYS {
        let mut search_from = 0usize;
        loop {
            let low = line.to_ascii_lowercase();
            let Some(rel) = low[search_from..].find(key) else {
                break;
            };
            let start = search_from + rel;
            let after_key = start + key.len();
            search_from = after_key;
            // key must start at a token boundary (not inside e.g. `quotaToken` or `error_code`).
            if start > 0 {
                let prev = line[..start].chars().next_back().unwrap_or(' ');
                if prev.is_ascii_alphanumeric() || prev == '_' {
                    continue;
                }
            }
            let bytes = line.as_bytes();
            let mut i = after_key;
            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                i += 1;
            }
            while i < bytes.len() && bytes[i] == b' ' {
                i += 1;
            }
            if i >= bytes.len() || !(bytes[i] == b'=' || bytes[i] == b':') {
                continue;
            }
            i += 1;
            while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'"' || bytes[i] == b'\'') {
                i += 1;
            }
            let val_end = line[i..]
                .find(is_value_terminator)
                .map_or(line.len(), |o| i + o);
            let value = &line[i..val_end];
            if value.is_empty() || value == "[REDACTED]" {
                continue;
            }
            // Keep numeric status codes (`"code": 429`) and diagnostic gRPC/HTTP status enums
            // (`code = ResourceExhausted`, `"code":"RESOURCE_EXHAUSTED"`, `code = Unauthenticated`)
            // so 429 quota & auth circuit-breakers survive while OAuth codes/PKCE states stay redacted.
            if (*key == "code" || *key == "state") && is_safe_diagnostic_status_value(value) {
                continue;
            }
            line.replace_range(i..val_end, "[REDACTED]");
            search_from = i + "[REDACTED]".len();
        }
    }
    line
}

fn is_safe_diagnostic_status_value(value: &str) -> bool {
    if value.chars().all(|c| c.is_ascii_digit()) {
        return true;
    }
    matches!(
        value.to_ascii_lowercase().as_str(),
        "ok" | "canceled"
            | "cancelled"
            | "unknown"
            | "invalidargument"
            | "invalid_argument"
            | "deadlineexceeded"
            | "deadline_exceeded"
            | "notfound"
            | "not_found"
            | "alreadyexists"
            | "already_exists"
            | "permissiondenied"
            | "permission_denied"
            | "resourceexhausted"
            | "resource_exhausted"
            | "quotaexhausted"
            | "quota_exhausted"
            | "failedprecondition"
            | "failed_precondition"
            | "aborted"
            | "outofrange"
            | "out_of_range"
            | "unimplemented"
            | "internal"
            | "unavailable"
            | "dataloss"
            | "data_loss"
            | "unauthenticated"
            | "unauthorized"
            | "forbidden"
            | "too_many_requests"
            | "toomanyrequests"
            | "rate_limit_exceeded"
    )
}

fn is_path_terminator(c: char) -> bool {
    matches!(
        c,
        '"' | '\'' | ',' | ';' | ')' | ']' | '}' | '<' | '>' | '\t' | '\r' | '\n'
    )
}

/// Redacts Unix & Windows user/AppData/home paths before whitespace splitting so Windows user
/// folders containing spaces (e.g. `C:\Users\Nguyen Van A\AppData\Local\...`) never leak segments.
fn redact_user_paths(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    let bytes = input.as_bytes();
    while i < bytes.len() {
        let rest = &input[i..];
        let win_drive_users = bytes[i].is_ascii_alphabetic()
            && rest.get(1..8).is_some_and(|s| {
                s.eq_ignore_ascii_case(":\\users") || s.eq_ignore_ascii_case(":/users")
            })
            && rest
                .as_bytes()
                .get(8)
                .is_some_and(|&b| b == b'\\' || b == b'/');
        let unix_or_appdata = rest.starts_with("/Users/")
            || rest.starts_with("/home/")
            || rest.starts_with("~/.gemini")
            || rest.starts_with("~/.config")
            || rest.starts_with("~/.local")
            || rest.get(..9).is_some_and(|s| {
                s.eq_ignore_ascii_case("\\appdata\\") || s.eq_ignore_ascii_case("/appdata/")
            });
        if win_drive_users || unix_or_appdata {
            out.push_str("[REDACTED_PATH]");
            let mut end = rest.len();
            for (off, ch) in rest.char_indices() {
                if is_path_terminator(ch) {
                    end = off;
                    break;
                }
                // Stop on whitespace unless inside `C:\Users\<First Last>\...` before next `\` or `/`
                if ch == ' ' {
                    let after = &rest[off + 1..];
                    let looks_like_win_subpath = win_drive_users
                        && after
                            .find(['\\', '/', '"', '\'', '\n'])
                            .is_some_and(|sep_idx| {
                                matches!(after.as_bytes()[sep_idx], b'\\' | b'/') && sep_idx <= 24
                            });
                    if !looks_like_win_subpath {
                        end = off;
                        break;
                    }
                }
            }
            i += end.max(1);
            continue;
        }
        let ch = rest.chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn redact_token_shapes(input: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut redact_next = false;
    for raw in input.split(' ') {
        let core = raw.trim_matches(|c: char| matches!(c, '"' | '\'' | ',' | ';' | '(' | ')'));
        if redact_next && !core.is_empty() {
            redact_next = false;
            out.push("[REDACTED]".to_owned());
            continue;
        }
        if core.eq_ignore_ascii_case("bearer") {
            redact_next = true;
            out.push(raw.to_owned());
            continue;
        }
        if core.starts_with("ya29.")
            || core.starts_with("1//")
            || core.starts_with("AIza")
            || core.starts_with("eyJ")
            || (core.starts_with("sk-") && core.len() > 8)
        {
            out.push("[REDACTED]".to_owned());
            continue;
        }
        if let Some(at) = core.find('@')
            && at > 0
            && core[at + 1..].contains('.')
            && !core.contains('/')
        {
            out.push("[REDACTED_EMAIL]".to_owned());
            continue;
        }
        let path_markers = [
            "/Users/",
            "/home/",
            "~/.gemini",
            "~/.config",
            "~/.local",
            "\\.gemini",
            "\\.config",
            "\\.local",
        ];
        let mut replaced = None;
        for m in path_markers {
            if let Some(p) = raw.find(m) {
                replaced = Some(format!("{}[REDACTED_PATH]", &raw[..p]));
                break;
            }
        }
        if let Some(r) = replaced {
            out.push(r);
            continue;
        }
        out.push(raw.to_owned());
    }
    out.join(" ")
}

/// Strips ANSI and redacts secrets, URL queries, emails and user/home/config paths.
#[must_use]
pub fn sanitize_stderr_line(raw: &str) -> String {
    let s = strip_ansi(raw);
    let s = redact_url_queries(&s);
    let s = redact_key_values(&s);
    let s = redact_user_paths(&s);
    let s = redact_token_shapes(&s);
    let s = s.trim();
    if s.chars().count() > STDERR_LINE_MAX_CHARS {
        // keep the TAIL of oversized lines (the failure reason is usually last)
        let skip = s.chars().count() - STDERR_LINE_MAX_CHARS;
        s.chars().skip(skip).collect()
    } else {
        s.to_owned()
    }
}

#[derive(Debug, Default)]
pub struct SanitizedStderrRing {
    lines: VecDeque<String>,
    bytes: usize,
}

impl SanitizedStderrRing {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sanitizes `raw` and stores it, evicting oldest lines beyond `24` lines / `6,144` bytes.
    pub fn push_raw_line(&mut self, raw: &str) {
        let clean = sanitize_stderr_line(raw);
        if clean.is_empty() {
            return;
        }
        self.bytes += clean.len();
        self.lines.push_back(clean);
        while self.lines.len() > STDERR_RING_MAX_LINES
            || (self.bytes > STDERR_RING_MAX_BYTES && self.lines.len() > 1)
        {
            if let Some(old) = self.lines.pop_front() {
                self.bytes = self.bytes.saturating_sub(old.len());
            }
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    #[must_use]
    pub fn total_bytes(&self) -> usize {
        self.bytes
    }

    /// Joins recent lines and keeps the TAIL (`<= max_chars` chars).
    #[must_use]
    pub fn snapshot_tail(&self, max_chars: usize) -> Option<String> {
        if self.lines.is_empty() || max_chars == 0 {
            return None;
        }
        let joined = self.lines.iter().cloned().collect::<Vec<_>>().join("\n");
        let n = joined.chars().count();
        if n <= max_chars {
            Some(joined)
        } else {
            Some(joined.chars().skip(n - max_chars).collect())
        }
    }
}

pub type SharedStderrRing = Arc<Mutex<SanitizedStderrRing>>;

/// Spawns a task draining `stderr` through a fixed `2,048`-byte buffer (never unbounded
/// `read_line`). `raw_line_hook` receives each RAW (pre-redaction) line for legacy auth-URL capture.
pub fn spawn_sanitized_stderr_drain(
    mut stderr: ChildStderr,
    raw_line_hook: Option<UnboundedSender<String>>,
) -> (SharedStderrRing, JoinHandle<()>) {
    let ring: SharedStderrRing = Arc::new(Mutex::new(SanitizedStderrRing::new()));
    let ring_task = Arc::clone(&ring);
    let handle = tokio::spawn(async move {
        let mut buf = [0u8; 2048];
        let mut pending: Vec<u8> = Vec::with_capacity(STDERR_RAW_LINE_MAX_BYTES);
        let flush = |pending: &mut Vec<u8>| {
            if pending.is_empty() {
                return;
            }
            let line = String::from_utf8_lossy(pending).into_owned();
            pending.clear();
            if let Some(tx) = raw_line_hook.as_ref() {
                let _ = tx.send(line.clone());
            }
            if let Ok(mut g) = ring_task.lock() {
                g.push_raw_line(&line);
            }
        };
        loop {
            match stderr.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    for &b in &buf[..n] {
                        if b == b'\n' || b == b'\r' {
                            flush(&mut pending);
                        } else {
                            pending.push(b);
                            if pending.len() >= STDERR_RAW_LINE_MAX_BYTES {
                                flush(&mut pending);
                            }
                        }
                    }
                }
            }
        }
        flush(&mut pending);
    });
    (ring, handle)
}

/// Joins the drain task (`<= 250 ms`, aborting on timeout) and snapshots the ring tail.
pub async fn join_stderr_drain(
    ring: &SharedStderrRing,
    mut handle: JoinHandle<()>,
) -> Option<String> {
    if tokio::time::timeout(std::time::Duration::from_millis(250), &mut handle)
        .await
        .is_err()
    {
        handle.abort();
    }
    ring.lock()
        .ok()
        .and_then(|g| g.snapshot_tail(STDERR_TAIL_SNAPSHOT_CHARS))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_secrets_urls_paths_and_keeps_quota_tail() {
        let l = sanitize_stderr_line(
            "\u{1b}[31mfail\u{1b}[0m https://accounts.google.com/o/oauth2/auth?client_id=abc&state=xyz Bearer ya29.A0AbCd token=sekret user@example.com /Users/someone/.gemini/oauth.json",
        );
        assert!(l.contains("https://accounts.google.com/o/oauth2/auth?[REDACTED_QUERY]"));
        assert!(!l.contains("ya29"));
        assert!(!l.contains("sekret"));
        assert!(!l.contains("example.com"));
        assert!(!l.contains("someone"));
        assert!(!l.contains('\u{1b}'));
        let j = sanitize_stderr_line(
            r#"{"access_token":"abc123","code":429,"quotaResetDelay":"2h30m0s"}"#,
        );
        assert!(!j.contains("abc123"));
        assert!(j.contains("429"));
        assert!(j.contains("2h30m0s"));
        assert!(!sanitize_stderr_line("key AIzaSyABCDEFG eyJhbGciOi.x.y").contains("AIza"));
    }

    #[test]
    fn ring_is_bounded_and_tail_preserving() {
        let mut ring = SanitizedStderrRing::new();
        for i in 0..5_000 {
            ring.push_raw_line(&format!("spam line {i} {}", "x".repeat(200)));
        }
        assert!(ring.len() <= STDERR_RING_MAX_LINES);
        assert!(ring.total_bytes() <= STDERR_RING_MAX_BYTES + STDERR_LINE_MAX_CHARS);
        ring.push_raw_line(&format!(
            "{} 429 RESOURCE_EXHAUSTED quotaResetDelay: 2h30m0s",
            "y".repeat(2_500)
        ));
        let tail = ring.snapshot_tail(STDERR_TAIL_SNAPSHOT_CHARS).unwrap();
        assert!(tail.chars().count() <= STDERR_TAIL_SNAPSHOT_CHARS);
        assert!(tail.contains("RESOURCE_EXHAUSTED"));
        assert!(tail.ends_with("quotaResetDelay: 2h30m0s"));
    }

    #[tokio::test]
    async fn drains_over_128kb_without_deadlock() {
        #[cfg(unix)]
        let mut child = tokio::process::Command::new("sh")
            .arg("-c")
            .arg("i=0; while [ $i -lt 3000 ]; do echo \"noise noise noise noise noise noise noise noise noise noise line $i\" >&2; i=$((i+1)); done; echo 'rpc error: code = ResourceExhausted desc = quotaResetDelay: 2h30m0s' >&2")
            .stderr(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        #[cfg(windows)]
        let mut child = tokio::process::Command::new("cmd.exe")
            .args([
                "/C",
                "(for /L %i in (1,1,3000) do @echo noise noise noise noise noise noise noise noise noise noise line %i 1>&2) & @echo rpc error: code = ResourceExhausted desc = quotaResetDelay: 2h30m0s 1>&2",
            ])
            .stderr(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let (ring, handle) = spawn_sanitized_stderr_drain(child.stderr.take().unwrap(), None);
        tokio::time::timeout(std::time::Duration::from_secs(15), child.wait())
            .await
            .expect("child must not deadlock on stderr")
            .unwrap();
        let tail = join_stderr_drain(&ring, handle).await.unwrap();
        assert!(tail.contains("ResourceExhausted"));
        assert!(tail.contains("quotaResetDelay: 2h30m0s"));
        assert!(ring.lock().unwrap().len() <= STDERR_RING_MAX_LINES);
    }

    #[test]
    fn preserves_grpc_status_codes_and_redacts_windows_paths() {
        let s = sanitize_stderr_line(
            r#"rpc error: code = ResourceExhausted error_code="RESOURCE_EXHAUSTED" path=C:\Users\Minh Hieu\AppData\Local\sumi\secret.json code=4/0AanRR123secret"#,
        );
        assert!(s.contains("code = ResourceExhausted"), "got: {s}");
        assert!(s.contains(r#"error_code="RESOURCE_EXHAUSTED""#), "got: {s}");
        assert!(!s.contains("Minh Hieu"), "got: {s}");
        assert!(!s.contains("4/0AanRR123secret"), "got: {s}");
        assert!(s.contains("[REDACTED_PATH]"), "got: {s}");
    }
}
