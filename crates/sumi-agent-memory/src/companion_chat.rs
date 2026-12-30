//! Persistent Cross-Symbol Companion Chat (`companion_chat_messages`, session `"copilot:daily_companion"`)
//! & Smart `IntentRouter` for Online `agy acp` + Offline `DeterministicOfflineAdvisor` (`Sumi v3.4.0` Wave 3).

use rusqlite::params;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use sumi_data::storage::SqliteMarketStore;
use sumi_yumeko_bridge::YumekoReadOnlyBridge;

use crate::routine_scheduler::utc_ms_to_ict_datetime;
pub use crate::vn_text::{AMBIGUOUS_CONCEPT_VN_TICKERS, extract_vn_ticker_token};
use crate::vn_text::{
    extract_all_vn_ticker_tokens, extract_vn_ticker_token_impl, fold_vn_ascii,
    is_concept_or_feature_question,
};
use crate::{MemoryResult, SumiAgentMemoryStore, sqlite_table_exists};

pub const COMPANION_DAILY_SESSION_KEY: &str = "copilot:daily_companion";
pub const DEFAULT_NEW_SESSION_TITLE_VI: &str = "Cuộc trò chuyện mới";
pub const DEFAULT_DAILY_SESSION_TITLE_VI: &str = "Phiên đồng hành chính";
pub const MAX_SESSION_TITLE_CHARS: usize = 56;
pub const MAX_SESSION_PREVIEW_CHARS: usize = 90;
pub const MAX_RECENT_COMPANION_DIALOGUE_MESSAGES: usize = 6;
pub const MAX_RECENT_COMPANION_DIALOGUE_BYTES: usize = 2_400;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompanionIntentKind {
    OnboardingAndGuide,
    RealPortfolioShield,
    MistakeForensics2021_2026,
    RoutineAndReminder,
    PreTradeSymbolCheck,
}

impl CompanionIntentKind {
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::OnboardingAndGuide => "onboarding_and_guide",
            Self::RealPortfolioShield => "real_portfolio_shield",
            Self::MistakeForensics2021_2026 => "mistake_forensics_2021_2026",
            Self::RoutineAndReminder => "routine_and_reminder",
            Self::PreTradeSymbolCheck => "pretrade_symbol_check",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionActionChipDto {
    pub chip_id: String,
    pub label: String,
    /// `"open_guide_f1"` | `"focus_companion_card"` | `"open_campaign_on_chart"` |
    /// `"start_dojo_replay"` | `"switch_ui_mode"` | `"open_trade_planner"` |
    /// `"sync_real_portfolio"` | `"open_dock_tab"`
    pub action_kind: String,
    pub target: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionChatMessageDto {
    pub message_id: String,
    pub session_key: String,
    /// `"user"` | `"assistant"`
    pub role: String,
    pub symbol_context: Option<String>,
    pub trading_date: String,
    pub content_markdown: String,
    pub engine_source: String,
    pub intent_code: Option<String>,
    pub action_chips: Vec<CompanionActionChipDto>,
    #[serde(default)]
    pub agent_action_chips: Vec<serde_json::Value>,
    pub referenced_skills: Vec<String>,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionChatSessionSummaryDto {
    pub session_key: String,
    pub title: String,
    pub last_symbol_context: Option<String>,
    pub last_trading_date: Option<String>,
    pub preview_snippet: String,
    pub message_count: usize,
    pub pinned: bool,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

fn default_companion_sync_session_mode() -> String {
    "copilot".to_owned()
}

/// Cross-device sync DTO for `companion_chat_sessions` (`[P1-15]` Wave D) preserving custom
/// renamed (`[✎]`) `Sumi AI` session titles & pin state `1:1` across `Mac <-> Windows PC`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionChatSessionSyncDto {
    #[serde(alias = "sessionKey")]
    pub session_id: String,
    pub title: String,
    #[serde(default = "default_companion_sync_session_mode")]
    pub mode: String,
    #[serde(default)]
    pub pinned: bool,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone)]
pub struct RoutedCompanionOutcome {
    pub intent: CompanionIntentKind,
    pub injected_context_xml: String,
    pub offline_reply_markdown: String,
    pub action_chips: Vec<CompanionActionChipDto>,
    pub referenced_skills: Vec<String>,
}

pub(crate) const COMPANION_CHAT_DDL: &str = "
    CREATE TABLE IF NOT EXISTS companion_chat_messages (
        message_id              TEXT PRIMARY KEY,
        session_key             TEXT NOT NULL,
        role                    TEXT NOT NULL,
        symbol_context          TEXT,
        trading_date            TEXT NOT NULL,
        content_markdown        TEXT NOT NULL,
        engine_source           TEXT NOT NULL,
        intent_code             TEXT,
        action_chips_json       TEXT NOT NULL DEFAULT '[]',
        agent_action_chips_json TEXT NOT NULL DEFAULT '[]',
        referenced_skills_json  TEXT NOT NULL DEFAULT '[]',
        created_at_ms           INTEGER NOT NULL
    );
    CREATE INDEX IF NOT EXISTS idx_companion_chat_session_time
        ON companion_chat_messages(session_key, created_at_ms ASC);

    CREATE TABLE IF NOT EXISTS companion_chat_sessions (
        session_key             TEXT PRIMARY KEY,
        title                   TEXT NOT NULL,
        pinned                  INTEGER NOT NULL DEFAULT 0,
        created_at_ms           INTEGER NOT NULL,
        updated_at_ms           INTEGER NOT NULL
    );
    CREATE INDEX IF NOT EXISTS idx_companion_chat_sessions_updated
        ON companion_chat_sessions(pinned DESC, updated_at_ms DESC);
";

/// Normalizes an optional `session_key` into a safe non-blind `"copilot:*"` thread key,
/// rejecting `"blind:*"`, control/whitespace characters, or oversized keys and falling back to
/// [`COMPANION_DAILY_SESSION_KEY`].
#[must_use]
pub fn normalize_companion_session_key(session_key: Option<&str>) -> String {
    let Some(raw) = session_key.map(str::trim).filter(|s| !s.is_empty()) else {
        return COMPANION_DAILY_SESSION_KEY.to_owned();
    };
    if is_valid_copilot_session_key(raw) {
        raw.to_owned()
    } else {
        COMPANION_DAILY_SESSION_KEY.to_owned()
    }
}

/// Validates an explicit `"copilot:*"` session key for mutating operations (rename / delete).
pub fn validate_explicit_companion_session_key(raw: &str) -> MemoryResult<String> {
    let trimmed = raw.trim();
    if !is_valid_copilot_session_key(trimmed) {
        return Err(crate::AgentMemoryError::Validation(
            "Khóa phiên hội thoại không hợp lệ (chỉ chấp nhận phiên copilot:* ngoài chế độ thi mù)."
                .to_owned(),
        ));
    }
    Ok(trimmed.to_owned())
}

#[must_use]
pub fn is_valid_copilot_session_key(raw: &str) -> bool {
    let suffix = match raw.strip_prefix("copilot:") {
        Some(s) => s,
        None => return false,
    };
    !suffix.is_empty()
        && raw.len() <= 96
        && !raw.to_ascii_lowercase().starts_with("blind:")
        && suffix
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b':'))
}

#[must_use]
pub(crate) fn collapse_and_truncate_utf8_chars(raw: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = collapsed.chars();
    let keep = max_chars.saturating_sub(1);
    let mut out: String = chars.by_ref().take(keep).collect();
    if let Some(next_ch) = chars.next() {
        if chars.next().is_none() {
            out.push(next_ch);
        } else {
            out.push('…');
        }
    }
    out
}

/// Normalizes legacy or user-facing `Sumi AI` thread titles so developer `"thật"` jargon
/// never leaks on screen when reading historical threads (`[P1-TEXT-08]`).
#[must_use]
pub fn normalize_companion_session_title_vi(raw: &str) -> String {
    raw.replace(
        concat!("Khám danh mục ", "thật của tôi"),
        "Khám danh mục của tôi",
    )
    .replace(
        concat!("khám danh mục ", "thật của tôi"),
        "khám danh mục của tôi",
    )
    .replace(concat!("Khiên danh mục ", "thật"), "Khiên danh mục")
    .replace(concat!("khiên danh mục ", "thật"), "khiên danh mục")
    .replace(concat!("Danh mục ", "thật"), "Danh mục")
    .replace(concat!("danh mục ", "thật"), "danh mục")
    .replace(concat!("Tài khoản ", "thật"), "Tài khoản")
    .replace(concat!("tài khoản ", "thật"), "tài khoản")
    .replace(concat!("Giá vốn ", "thật"), "Giá vốn")
    .replace(concat!("giá vốn ", "thật"), "giá vốn")
    .replace(concat!("Tiền mặt ", "thật"), "Tiền mặt")
    .replace(concat!("tiền mặt ", "thật"), "tiền mặt")
    .replace(concat!("Sức mua ", "thật"), "Sức mua")
    .replace(concat!("sức mua ", "thật"), "sức mua")
}

#[must_use]
pub(crate) fn derive_companion_session_title_or(raw_prompt: &str, fallback: &str) -> String {
    let cleaned = normalize_companion_session_title_vi(
        raw_prompt
            .trim()
            .trim_start_matches(['#', '-', '*', '>', ' ']),
    );
    let snippet = collapse_and_truncate_utf8_chars(&cleaned, MAX_SESSION_TITLE_CHARS);
    if snippet.is_empty() {
        fallback.to_owned()
    } else {
        snippet
    }
}

fn onboarding_guide_sort_key(
    hit: &crate::KnowledgeSearchHit,
    original_rank: usize,
) -> (u8, usize, usize, usize, usize) {
    let is_guide = hit.module_tag == "guide" || hit.doc_path.contains("agent_pack/guides/guide_");
    if !is_guide {
        return (1, usize::MAX, usize::MAX, usize::MAX, original_rank);
    }
    let guide_num = hit
        .doc_path
        .split("guide_")
        .nth(1)
        .map(|tail| {
            let digits: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
            digits.parse::<usize>().unwrap_or(usize::MAX)
        })
        .unwrap_or(usize::MAX);
    let chunk_seq = hit
        .chunk_id
        .rsplit_once('#')
        .and_then(|(_, n)| n.parse::<usize>().ok())
        .unwrap_or(usize::MAX);
    let heading_seq = {
        let trimmed = hit.heading.trim();
        if trimmed.starts_with("Cẩm Nang") || trimmed.starts_with("Cam Nang") {
            0
        } else {
            let digits: String = trimmed.chars().take_while(|c| c.is_ascii_digit()).collect();
            digits.parse::<usize>().unwrap_or(usize::MAX)
        }
    };
    (0, guide_num, chunk_seq, heading_seq, original_rank)
}

pub(crate) fn sort_onboarding_guide_hits_chronologically(
    hits: &mut Vec<crate::KnowledgeSearchHit>,
) {
    let mut indexed: Vec<(usize, crate::KnowledgeSearchHit)> =
        std::mem::take(hits).into_iter().enumerate().collect();
    indexed.sort_by(|(ia, a), (ib, b)| {
        onboarding_guide_sort_key(a, *ia).cmp(&onboarding_guide_sort_key(b, *ib))
    });
    *hits = indexed.into_iter().map(|(_, h)| h).collect();
}

/// Classifies a Vietnamese or English user prompt into one of the 5 canonical Companion intents.
#[must_use]
pub fn classify_companion_intent(user_prompt: &str) -> CompanionIntentKind {
    let f = fold_vn_ascii(user_prompt);

    // 1. Natural-language reminder or daily routine / checklist / streak
    if f.contains("nhac toi")
        || f.contains("dat lich")
        || f.contains("len lich")
        || f.contains("checklist")
        || f.contains("streak")
        || f.contains("chuoi ngay")
        || f.contains("hom nay toi can")
        || f.contains("hom nay can chu y")
        || f.contains("thoi quen")
        || f.contains("phan tu")
    {
        return CompanionIntentKind::RoutineAndReminder;
    }

    // 1b. Concept / feature questions (`LVN/HVN là gì`, `TMC nghĩa là gì`, `Ý nghĩa điểm mua M1/M2/M3`)
    // must never be hijacked as a ticker check or mistake forensics.
    if is_concept_or_feature_question(&f) {
        return CompanionIntentKind::OnboardingAndGuide;
    }

    // 2. Onboarding / app usage / glossary / UI confusion / step recall follow-ups
    if f.contains("bat dau tu dau")
        || f.contains("cach dung")
        || f.contains("cach loc")
        || f.contains("cach ghim")
        || f.contains("cach luyen tap")
        || f.contains("doc rrg")
        || f.contains("phong full")
        || f.contains("sao luu du lieu")
        || f.contains("huong dan")
        || f.contains("cam nang")
        || f.contains("roi mat")
        || f.contains("kho hieu")
        || f.contains("nut nay")
        || f.contains("chuc nang")
        || f.contains("che do")
        || f.contains("la gi")
        || f.contains("nghia la gi")
        || f.contains("f1")
        || ((f.contains("nhac lai") || f.contains("giai thich lai") || f.contains("noi ro hon"))
            && (f.contains("buoc 1")
                || f.contains("buoc 2")
                || f.contains("buoc 3")
                || f.contains("buoc 4")
                || f.contains("buoc 5")
                || f.contains("buoc 6")))
    {
        return CompanionIntentKind::OnboardingAndGuide;
    }

    // 3. Historical mistake forensics (`2021–2026`, `M01..M10`, `học phí`, `gương sai lầm`)
    if f.contains("sai lam")
        || f.contains("tat xau")
        || f.contains("hoc phi")
        || f.contains("guong sai lam")
        || f.contains("loi hay mac")
        || f.contains("2021")
        || f.contains("giai phau")
        || f.contains("lich su lenh")
        || f.contains("cua chan ban")
        || f.contains("gong lo")
        || f.contains("chot non")
        || f.contains("bat dao roi")
        || f.contains("m01")
        || f.contains("m02")
        || f.contains("m03")
        || f.contains("m04")
        || f.contains("m05")
        || f.contains("m06")
        || f.contains("m07")
        || f.contains("m08")
        || f.contains("m09")
        || (f.contains("m10") && !f.contains("ma m10") && !f.contains("co phieu m10"))
    {
        return CompanionIntentKind::MistakeForensics2021_2026;
    }

    // 4. Real portfolio / current holdings / NAV / cash check
    if f.contains("danh muc that")
        || f.contains("tai khoan that")
        || f.contains("kham danh muc")
        || f.contains("dang cam")
        || f.contains("dang giu")
        || f.contains("danh muc cua toi")
    {
        return CompanionIntentKind::RealPortfolioShield;
    }

    // 5. Default: Symbol / Pre-Trade evaluation (includes `Pre-Trade Deja-Vu Guard`)
    CompanionIntentKind::PreTradeSymbolCheck
}

/// Intent-aware variant: for `OnboardingAndGuide` only explicit `EXCHANGE:SYM` (Pass 1) or
/// `mã SYM` / `cổ phiếu SYM` (Pass 2) may switch the symbol; bare tokens (Pass 3) never do.
#[must_use]
pub fn extract_vn_ticker_token_for_intent(
    user_prompt: &str,
    keep_exchange_prefix: bool,
    intent: CompanionIntentKind,
) -> Option<String> {
    extract_vn_ticker_token_impl(
        user_prompt,
        keep_exchange_prefix,
        intent != CompanionIntentKind::OnboardingAndGuide,
    )
}

/// Extracts an explicit ticker mentioned inside `user_prompt` (falling back to `active_symbol`).
#[must_use]
pub fn extract_mentioned_vn_symbol(user_prompt: &str, active_symbol: &str) -> String {
    extract_vn_ticker_token(user_prompt, true).unwrap_or_else(|| active_symbol.trim().to_owned())
}

impl SumiAgentMemoryStore {
    pub fn append_companion_chat_message(&self, msg: &CompanionChatMessageDto) -> MemoryResult<()> {
        let clean_md = if msg.role.eq_ignore_ascii_case("assistant") {
            sanitize_companion_reply_markdown(&msg.content_markdown)
        } else {
            normalize_companion_session_title_vi(&msg.content_markdown)
        };
        let conn = self.connect()?;
        conn.execute(
            "INSERT OR REPLACE INTO companion_chat_messages (
                message_id, session_key, role, symbol_context, trading_date,
                content_markdown, engine_source, intent_code, action_chips_json,
                agent_action_chips_json, referenced_skills_json, created_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                msg.message_id,
                msg.session_key,
                msg.role,
                msg.symbol_context,
                msg.trading_date,
                clean_md,
                msg.engine_source,
                msg.intent_code,
                serde_json::to_string(&msg.action_chips)?,
                serde_json::to_string(&msg.agent_action_chips)?,
                serde_json::to_string(&msg.referenced_skills)?,
                msg.created_at_ms,
            ],
        )?;
        // Advance `updated_at_ms` on any pre-existing `companion_chat_sessions` row without touching `title` (`[P1-15]`).
        if is_valid_copilot_session_key(&msg.session_key)
            && sqlite_table_exists(&conn, "companion_chat_sessions")?
        {
            let _ = conn.execute(
                "UPDATE companion_chat_sessions
                 SET created_at_ms = MIN(created_at_ms, ?2),
                     updated_at_ms = MAX(updated_at_ms, ?2)
                 WHERE session_key = ?1",
                params![&msg.session_key, msg.created_at_ms],
            );
        }
        Ok(())
    }

    /// Atomically persists `(user_msg, assistant_msg)` and updates `companion_chat_sessions`
    /// in a SINGLE SQLite connection & transaction (`1` WAL commit instead of `3`, `< 3ms`).
    pub fn persist_companion_turn_pair_atomic(
        &self,
        user_msg: &CompanionChatMessageDto,
        assistant_msg: &CompanionChatMessageDto,
        user_prompt: &str,
        touch_now_ms: i64,
    ) -> MemoryResult<()> {
        let sk = normalize_companion_session_key(Some(&user_msg.session_key));
        let default_fallback = if sk == COMPANION_DAILY_SESSION_KEY {
            DEFAULT_DAILY_SESSION_TITLE_VI
        } else {
            DEFAULT_NEW_SESSION_TITLE_VI
        };
        let auto_title = derive_companion_session_title_or(user_prompt, default_fallback);
        let mut conn = self.connect()?;
        let tx = conn.transaction()?;
        for msg in [user_msg, assistant_msg] {
            let clean_md = if msg.role.eq_ignore_ascii_case("assistant") {
                sanitize_companion_reply_markdown(&msg.content_markdown)
            } else {
                normalize_companion_session_title_vi(&msg.content_markdown)
            };
            tx.execute(
                "INSERT OR REPLACE INTO companion_chat_messages (
                    message_id, session_key, role, symbol_context, trading_date,
                    content_markdown, engine_source, intent_code, action_chips_json,
                    agent_action_chips_json, referenced_skills_json, created_at_ms
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![
                    msg.message_id,
                    msg.session_key,
                    msg.role,
                    msg.symbol_context,
                    msg.trading_date,
                    clean_md,
                    msg.engine_source,
                    msg.intent_code,
                    serde_json::to_string(&msg.action_chips)?,
                    serde_json::to_string(&msg.agent_action_chips)?,
                    serde_json::to_string(&msg.referenced_skills)?,
                    msg.created_at_ms,
                ],
            )?;
        }
        tx.execute(
            "INSERT INTO companion_chat_sessions (session_key, title, pinned, created_at_ms, updated_at_ms)
             VALUES (
                 ?1,
                 ?2,
                 0,
                 COALESCE(
                     (SELECT MIN(created_at_ms) FROM companion_chat_messages WHERE session_key = ?1),
                     ?3
                 ),
                 ?3
             )
             ON CONFLICT(session_key) DO UPDATE SET
                 title = CASE
                     WHEN TRIM(companion_chat_sessions.title) = ''
                       OR companion_chat_sessions.title = ?4
                     THEN excluded.title
                     ELSE companion_chat_sessions.title
                 END,
                 updated_at_ms = MAX(companion_chat_sessions.updated_at_ms, excluded.updated_at_ms)",
            params![&sk, &auto_title, touch_now_ms, DEFAULT_NEW_SESSION_TITLE_VI],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn load_recent_companion_chat(
        &self,
        limit: usize,
    ) -> MemoryResult<Vec<CompanionChatMessageDto>> {
        self.list_companion_chat_messages(Some(COMPANION_DAILY_SESSION_KEY), limit)
    }

    pub fn list_companion_chat_messages(
        &self,
        session_key: Option<&str>,
        limit: usize,
    ) -> MemoryResult<Vec<CompanionChatMessageDto>> {
        let sk = normalize_companion_session_key(session_key);
        let conn = self.connect()?;
        if !sqlite_table_exists(&conn, "companion_chat_messages")? {
            return Ok(Vec::new());
        }
        let mut stmt = conn.prepare(
            "SELECT message_id, session_key, role, symbol_context, trading_date,
                    content_markdown, engine_source, intent_code, action_chips_json,
                    agent_action_chips_json, referenced_skills_json, created_at_ms
             FROM (
                 SELECT * FROM companion_chat_messages
                 WHERE session_key = ?1
                 ORDER BY created_at_ms DESC
                 LIMIT ?2
             )
             ORDER BY created_at_ms ASC",
        )?;
        let rows = stmt.query_map(params![sk, limit.clamp(1, 500) as i64], |r| {
            let role: String = r.get(2)?;
            let raw_content: String = r.get(5)?;
            let content_markdown = sanitize_companion_reply_markdown(&raw_content);
            let chips_raw: String = r.get(8)?;
            let agent_chips_raw: String = r.get(9)?;
            let skills_raw: String = r.get(10)?;
            Ok(CompanionChatMessageDto {
                message_id: r.get(0)?,
                session_key: r.get(1)?,
                role,
                symbol_context: r.get(3)?,
                trading_date: r.get(4)?,
                content_markdown,
                engine_source: r.get(6)?,
                intent_code: r.get(7)?,
                action_chips: serde_json::from_str(&chips_raw).unwrap_or_default(),
                agent_action_chips: serde_json::from_str(&agent_chips_raw).unwrap_or_default(),
                referenced_skills: serde_json::from_str(&skills_raw).unwrap_or_default(),
                created_at_ms: r.get(11)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn clear_companion_chat_session(&self, session_key: Option<&str>) -> MemoryResult<usize> {
        let sk = normalize_companion_session_key(session_key);
        let conn = self.connect()?;
        let mut deleted = 0usize;
        if sqlite_table_exists(&conn, "companion_chat_messages")? {
            deleted = conn.execute(
                "DELETE FROM companion_chat_messages WHERE session_key = ?1",
                params![&sk],
            )?;
        }
        if sqlite_table_exists(&conn, "companion_chat_sessions")? {
            let _ = conn.execute(
                "DELETE FROM companion_chat_sessions WHERE session_key = ?1",
                params![&sk],
            )?;
        }
        if sqlite_table_exists(&conn, "agent_turn_checkpoints")? {
            let _ = conn.execute(
                "DELETE FROM agent_turn_checkpoints WHERE session_key = ?1",
                params![&sk],
            )?;
        }
        Ok(deleted)
    }

    /// Lists all persisted non-blind (`copilot:*`) `Sumi AI` conversation threads, seamlessly merging
    /// `companion_chat_sessions` metadata with legacy/synced `companion_chat_messages` rows and strictly
    /// excluding any `blind:*` keys (`0%` spoiler leakage).
    pub fn list_companion_chat_sessions(
        &self,
        limit: usize,
    ) -> MemoryResult<Vec<CompanionChatSessionSummaryDto>> {
        let conn = self.connect()?;
        let has_msgs = sqlite_table_exists(&conn, "companion_chat_messages")?;
        let has_sessions = sqlite_table_exists(&conn, "companion_chat_sessions")?;
        if !has_msgs && !has_sessions {
            return Ok(Vec::new());
        }
        let cap = limit.clamp(1, 200) as i64;
        let sql = match (has_sessions, has_msgs) {
            (true, true) => {
                "WITH all_keys AS (
                    SELECT session_key FROM companion_chat_sessions
                    WHERE session_key GLOB 'copilot:*'
                    UNION
                    SELECT DISTINCT session_key FROM companion_chat_messages
                    WHERE session_key GLOB 'copilot:*'
                ),
                msg_agg AS (
                    SELECT
                        session_key,
                        COUNT(*) AS msg_cnt,
                        MIN(created_at_ms) AS min_ts,
                        MAX(created_at_ms) AS max_ts
                    FROM companion_chat_messages
                    WHERE session_key GLOB 'copilot:*'
                    GROUP BY session_key
                )
                SELECT
                    k.session_key,
                    s.title,
                    COALESCE(s.pinned, 0) AS pinned,
                    CASE
                        WHEN s.created_at_ms IS NOT NULL AND a.min_ts IS NOT NULL
                            THEN MIN(s.created_at_ms, a.min_ts)
                        ELSE COALESCE(s.created_at_ms, a.min_ts, 0)
                    END AS created_at_ms,
                    MAX(COALESCE(s.updated_at_ms, 0), COALESCE(a.max_ts, 0)) AS updated_at_ms,
                    COALESCE(a.msg_cnt, 0) AS message_count,
                    (
                        SELECT m.symbol_context
                        FROM companion_chat_messages m
                        WHERE m.session_key = k.session_key
                          AND m.symbol_context IS NOT NULL
                          AND TRIM(m.symbol_context) != ''
                          AND m.symbol_context NOT LIKE 'MÃ ẨN%'
                        ORDER BY m.created_at_ms DESC, m.rowid DESC
                        LIMIT 1
                    ) AS last_symbol_context,
                    (
                        SELECT m.trading_date
                        FROM companion_chat_messages m
                        WHERE m.session_key = k.session_key
                        ORDER BY m.created_at_ms DESC, m.rowid DESC
                        LIMIT 1
                    ) AS last_trading_date,
                    (
                        SELECT m.content_markdown
                        FROM companion_chat_messages m
                        WHERE m.session_key = k.session_key
                        ORDER BY m.created_at_ms DESC, m.rowid DESC
                        LIMIT 1
                    ) AS last_content,
                    (
                        SELECT m.content_markdown
                        FROM companion_chat_messages m
                        WHERE m.session_key = k.session_key AND m.role = 'user'
                        ORDER BY m.created_at_ms ASC, m.rowid ASC
                        LIMIT 1
                    ) AS first_user_content
                FROM all_keys k
                LEFT JOIN companion_chat_sessions s ON s.session_key = k.session_key
                LEFT JOIN msg_agg a ON a.session_key = k.session_key
                ORDER BY COALESCE(s.pinned, 0) DESC, updated_at_ms DESC, k.session_key ASC
                LIMIT ?1"
            }
            (false, true) => {
                "WITH msg_agg AS (
                    SELECT
                        session_key,
                        COUNT(*) AS msg_cnt,
                        MIN(created_at_ms) AS min_ts,
                        MAX(created_at_ms) AS max_ts
                    FROM companion_chat_messages
                    WHERE session_key GLOB 'copilot:*'
                    GROUP BY session_key
                )
                SELECT
                    a.session_key,
                    NULL AS title,
                    0 AS pinned,
                    COALESCE(a.min_ts, 0) AS created_at_ms,
                    COALESCE(a.max_ts, 0) AS updated_at_ms,
                    a.msg_cnt AS message_count,
                    (
                        SELECT m.symbol_context
                        FROM companion_chat_messages m
                        WHERE m.session_key = a.session_key
                          AND m.symbol_context IS NOT NULL
                          AND TRIM(m.symbol_context) != ''
                          AND m.symbol_context NOT LIKE 'MÃ ẨN%'
                        ORDER BY m.created_at_ms DESC, m.rowid DESC
                        LIMIT 1
                    ) AS last_symbol_context,
                    (
                        SELECT m.trading_date
                        FROM companion_chat_messages m
                        WHERE m.session_key = a.session_key
                        ORDER BY m.created_at_ms DESC, m.rowid DESC
                        LIMIT 1
                    ) AS last_trading_date,
                    (
                        SELECT m.content_markdown
                        FROM companion_chat_messages m
                        WHERE m.session_key = a.session_key
                        ORDER BY m.created_at_ms DESC, m.rowid DESC
                        LIMIT 1
                    ) AS last_content,
                    (
                        SELECT m.content_markdown
                        FROM companion_chat_messages m
                        WHERE m.session_key = a.session_key AND m.role = 'user'
                        ORDER BY m.created_at_ms ASC, m.rowid ASC
                        LIMIT 1
                    ) AS first_user_content
                FROM msg_agg a
                ORDER BY updated_at_ms DESC, a.session_key ASC
                LIMIT ?1"
            }
            (true, false) => {
                "SELECT
                    s.session_key,
                    s.title,
                    s.pinned,
                    s.created_at_ms,
                    s.updated_at_ms,
                    0 AS message_count,
                    NULL AS last_symbol_context,
                    NULL AS last_trading_date,
                    NULL AS last_content,
                    NULL AS first_user_content
                FROM companion_chat_sessions s
                WHERE s.session_key GLOB 'copilot:*'
                ORDER BY s.pinned DESC, s.updated_at_ms DESC, s.session_key ASC
                LIMIT ?1"
            }
            (false, false) => unreachable!(),
        };

        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map(params![cap], |r| {
            let session_key: String = r.get(0)?;
            let raw_title: Option<String> = r.get(1)?;
            let pinned_i: i64 = r.get(2)?;
            let created_at_ms: i64 = r.get(3)?;
            let updated_at_ms: i64 = r.get(4)?;
            let message_count_i: i64 = r.get(5)?;
            let last_symbol_context: Option<String> = r.get(6)?;
            let last_trading_date: Option<String> = r.get(7)?;
            let last_content: Option<String> = r.get(8)?;
            let first_user_content: Option<String> = r.get(9)?;

            let default_fallback = if session_key == COMPANION_DAILY_SESSION_KEY {
                DEFAULT_DAILY_SESSION_TITLE_VI
            } else {
                DEFAULT_NEW_SESSION_TITLE_VI
            };
            let title = match raw_title.as_deref().map(str::trim) {
                Some(t)
                    if !t.is_empty()
                        && !(t == DEFAULT_NEW_SESSION_TITLE_VI
                            && first_user_content
                                .as_deref()
                                .is_some_and(|u| !u.trim().is_empty())) =>
                {
                    let norm_t = normalize_companion_session_title_vi(t);
                    collapse_and_truncate_utf8_chars(&norm_t, MAX_SESSION_TITLE_CHARS)
                }
                _ => match first_user_content.as_deref() {
                    Some(u) if !u.trim().is_empty() => {
                        derive_companion_session_title_or(u, default_fallback)
                    }
                    _ => default_fallback.to_owned(),
                },
            };
            let preview_snippet = last_content
                .as_deref()
                .map(|c| {
                    let scrubbed = sanitize_companion_reply_markdown(c);
                    collapse_and_truncate_utf8_chars(&scrubbed, MAX_SESSION_PREVIEW_CHARS)
                })
                .unwrap_or_default();

            Ok(CompanionChatSessionSummaryDto {
                session_key,
                title,
                last_symbol_context: last_symbol_context.filter(|s| !s.trim().is_empty()),
                last_trading_date: last_trading_date.filter(|s| !s.trim().is_empty()),
                preview_snippet,
                message_count: message_count_i.max(0) as usize,
                pinned: pinned_i != 0,
                created_at_ms,
                updated_at_ms,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            let item = row?;
            if is_valid_copilot_session_key(&item.session_key) {
                out.push(item);
            }
        }
        Ok(out)
    }

    pub fn create_companion_chat_session(
        &self,
        title: Option<&str>,
        now_ms: i64,
    ) -> MemoryResult<CompanionChatSessionSummaryDto> {
        let short8 = &Uuid::new_v4().simple().to_string()[..8];
        let session_key = format!("copilot:thread_{now_ms}_{short8}");
        let clean_title = title.map(str::trim).filter(|s| !s.is_empty()).map_or_else(
            || DEFAULT_NEW_SESSION_TITLE_VI.to_owned(),
            |s| {
                let norm = normalize_companion_session_title_vi(s);
                collapse_and_truncate_utf8_chars(&norm, MAX_SESSION_TITLE_CHARS)
            },
        );
        let conn = self.connect()?;
        conn.execute(
            "INSERT INTO companion_chat_sessions (
                session_key, title, pinned, created_at_ms, updated_at_ms
             ) VALUES (?1, ?2, 0, ?3, ?3)",
            params![&session_key, &clean_title, now_ms],
        )?;
        Ok(CompanionChatSessionSummaryDto {
            session_key,
            title: clean_title,
            last_symbol_context: None,
            last_trading_date: None,
            preview_snippet: String::new(),
            message_count: 0,
            pinned: false,
            created_at_ms: now_ms,
            updated_at_ms: now_ms,
        })
    }

    pub fn rename_companion_chat_session(
        &self,
        session_key: &str,
        title: &str,
        now_ms: i64,
    ) -> MemoryResult<CompanionChatSessionSummaryDto> {
        let clean_sk = validate_explicit_companion_session_key(session_key)?;
        let clean_title = collapse_and_truncate_utf8_chars(
            &normalize_companion_session_title_vi(title.trim()),
            MAX_SESSION_TITLE_CHARS,
        );
        if clean_title.is_empty() {
            return Err(crate::AgentMemoryError::Validation(
                "Tiêu đề phiên hội thoại không được để trống.".to_owned(),
            ));
        }
        let conn = self.connect()?;
        conn.execute(
            "INSERT INTO companion_chat_sessions (session_key, title, pinned, created_at_ms, updated_at_ms)
             VALUES (
                 ?1,
                 ?2,
                 COALESCE((SELECT pinned FROM companion_chat_sessions WHERE session_key = ?1), 0),
                 COALESCE(
                     (SELECT created_at_ms FROM companion_chat_sessions WHERE session_key = ?1),
                     (SELECT MIN(created_at_ms) FROM companion_chat_messages WHERE session_key = ?1),
                     ?3
                 ),
                 ?3
             )
             ON CONFLICT(session_key) DO UPDATE SET
                 title = excluded.title,
                 updated_at_ms = MAX(companion_chat_sessions.updated_at_ms, excluded.updated_at_ms)",
            params![&clean_sk, &clean_title, now_ms],
        )?;
        drop(conn);
        let sessions = self.list_companion_chat_sessions(200)?;
        sessions
            .into_iter()
            .find(|s| s.session_key == clean_sk)
            .ok_or_else(|| crate::AgentMemoryError::NotFound(clean_sk))
    }

    /// Updates `companion_chat_sessions` after a non-blind user turn, automatically upgrading
    /// placeholder titles (`"Cuộc trò chuyện mới"`) to the user's first question while preserving
    /// any custom renamed title.
    pub fn touch_companion_chat_session_on_turn(
        &self,
        session_key: &str,
        user_prompt: &str,
        now_ms: i64,
    ) -> MemoryResult<()> {
        let sk = normalize_companion_session_key(Some(session_key));
        let default_fallback = if sk == COMPANION_DAILY_SESSION_KEY {
            DEFAULT_DAILY_SESSION_TITLE_VI
        } else {
            DEFAULT_NEW_SESSION_TITLE_VI
        };
        let auto_title = derive_companion_session_title_or(user_prompt, default_fallback);
        let conn = self.connect()?;
        if !sqlite_table_exists(&conn, "companion_chat_sessions")? {
            return Ok(());
        }
        conn.execute(
            "INSERT INTO companion_chat_sessions (session_key, title, pinned, created_at_ms, updated_at_ms)
             VALUES (
                 ?1,
                 ?2,
                 0,
                 COALESCE(
                     (SELECT MIN(created_at_ms) FROM companion_chat_messages WHERE session_key = ?1),
                     ?3
                 ),
                 ?3
             )
             ON CONFLICT(session_key) DO UPDATE SET
                 title = CASE
                     WHEN TRIM(companion_chat_sessions.title) = ''
                       OR companion_chat_sessions.title = ?4
                     THEN excluded.title
                     ELSE companion_chat_sessions.title
                 END,
                 updated_at_ms = MAX(companion_chat_sessions.updated_at_ms, excluded.updated_at_ms)",
            params![&sk, &auto_title, now_ms, DEFAULT_NEW_SESSION_TITLE_VI],
        )?;
        Ok(())
    }

    /// Formats up to `max_messages` (`<= 6`) recent turns from `companion_chat_messages`
    /// (`session_key = "copilot:daily_companion"`) into a strictly UTF-8 char-boundary-safe
    /// `<recent_companion_dialogue>...</recent_companion_dialogue>` block bounded to `<= max_bytes`
    /// (`2,400` bytes) for restoring conversational continuity on new `agy acp` sessions and
    /// Offline Advisor fallbacks (`[B7]`).
    ///
    /// When `blind_masked == true`, strictly returns an empty string (`0%` spoiler leakage).
    pub fn build_recent_companion_dialogue_xml(
        &self,
        blind_masked: bool,
        max_messages: usize,
        max_bytes: usize,
    ) -> MemoryResult<String> {
        self.build_recent_companion_dialogue_xml_for_session(
            Some(COMPANION_DAILY_SESSION_KEY),
            blind_masked,
            max_messages,
            max_bytes,
        )
    }

    pub fn build_recent_companion_dialogue_xml_for_session(
        &self,
        session_key: Option<&str>,
        blind_masked: bool,
        max_messages: usize,
        max_bytes: usize,
    ) -> MemoryResult<String> {
        if blind_masked
            || session_key.is_some_and(|s| s.trim().to_ascii_lowercase().starts_with("blind:"))
        {
            return Ok(String::new());
        }
        let sk = normalize_companion_session_key(session_key);
        let cap_msgs = max_messages.clamp(1, MAX_RECENT_COMPANION_DIALOGUE_MESSAGES);
        let cap_bytes = max_bytes.clamp(256, MAX_RECENT_COMPANION_DIALOGUE_BYTES);
        let msgs = self.list_companion_chat_messages(Some(&sk), cap_msgs)?;
        if msgs.is_empty() {
            return Ok(String::new());
        }

        const OPEN_TAG: &str = "<recent_companion_dialogue>\n";
        const CLOSE_TAG: &str = "</recent_companion_dialogue>";
        let inner_budget = cap_bytes.saturating_sub(OPEN_TAG.len() + CLOSE_TAG.len());
        let per_msg_budget = (inner_budget / msgs.len().max(1)).clamp(140, 460);

        let mut formatted_entries: Vec<String> = Vec::with_capacity(msgs.len());
        let escape_xml_bounded = |s: &str, max_b: usize| -> String {
            let mut out = String::with_capacity(s.len().min(max_b));
            for ch in s.chars() {
                let rep = match ch {
                    '&' => "&amp;",
                    '<' => "&lt;",
                    '>' => "&gt;",
                    '"' => "&quot;",
                    _ => "",
                };
                if rep.is_empty() {
                    if out.len() + ch.len_utf8() > max_b {
                        break;
                    }
                    out.push(ch);
                } else {
                    if out.len() + rep.len() > max_b {
                        break;
                    }
                    out.push_str(rep);
                }
            }
            out
        };

        for m in &msgs {
            let role_label = if m.role == "assistant" {
                "assistant"
            } else {
                "user"
            };
            let sym_attr = m
                .symbol_context
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map_or_else(String::new, |s| {
                    format!(" symbol=\"{}\"", escape_xml_bounded(s.trim(), 32))
                });
            let collapsed = m
                .content_markdown
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            let open_turn = format!("<turn role=\"{role_label}\"{sym_attr}>");
            let close_turn = "</turn>\n";
            let body_max = per_msg_budget.saturating_sub(open_turn.len() + close_turn.len());
            let body = escape_xml_bounded(&collapsed, body_max);
            formatted_entries.push(format!("{open_turn}{body}{close_turn}"));
        }

        // Drop oldest turns if total inner length still exceeds `inner_budget`
        let mut total_inner_len: usize = formatted_entries.iter().map(String::len).sum();
        while total_inner_len > inner_budget && formatted_entries.len() > 1 {
            let removed = formatted_entries.remove(0);
            total_inner_len = total_inner_len.saturating_sub(removed.len());
        }
        if total_inner_len > inner_budget
            && !formatted_entries.is_empty()
            && let Some(last_m) = msgs.last()
        {
            let role_label = if last_m.role == "assistant" {
                "assistant"
            } else {
                "user"
            };
            let open_turn = format!("<turn role=\"{role_label}\">");
            let close_turn = "</turn>\n";
            let body_max = inner_budget.saturating_sub(open_turn.len() + close_turn.len());
            let collapsed = last_m
                .content_markdown
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            let body = escape_xml_bounded(&collapsed, body_max);
            formatted_entries[0] = format!("{open_turn}{body}{close_turn}");
            total_inner_len = formatted_entries[0].len();
        }

        let mut out = String::with_capacity(OPEN_TAG.len() + total_inner_len + CLOSE_TAG.len());
        out.push_str(OPEN_TAG);
        for entry in formatted_entries {
            out.push_str(&entry);
        }
        out.push_str(CLOSE_TAG);
        Ok(out)
    }

    /// Resolves conversational follow-up ticker references (such as *"còn mã thứ hai thì sao?"* or
    /// *"điểm cắt lỗ mã đó ở đâu?"*) from the user's real holdings or recent `companion_chat_messages`
    /// when `user_prompt` contains no explicit ticker token (`[B7]`).
    pub fn resolve_followup_companion_symbol(
        &self,
        user_prompt: &str,
        active_symbol: &str,
        blind_masked: bool,
    ) -> String {
        self.resolve_followup_companion_symbol_for_session(
            Some(COMPANION_DAILY_SESSION_KEY),
            user_prompt,
            active_symbol,
            blind_masked,
        )
    }

    pub fn resolve_followup_companion_symbol_for_session(
        &self,
        session_key: Option<&str>,
        user_prompt: &str,
        active_symbol: &str,
        blind_masked: bool,
    ) -> String {
        if blind_masked
            || session_key.is_some_and(|s| s.trim().to_ascii_lowercase().starts_with("blind:"))
        {
            return active_symbol.trim().to_owned();
        }
        let sk = normalize_companion_session_key(session_key);
        let intent = classify_companion_intent(user_prompt);
        if let Some(explicit) = extract_vn_ticker_token_for_intent(user_prompt, true, intent) {
            return explicit;
        }
        let f = fold_vn_ascii(user_prompt);
        let asks_second_symbol = f.contains("ma thu hai")
            || f.contains("ma thu 2")
            || f.contains("co phieu thu hai")
            || f.contains("co phieu thu 2");
        if asks_second_symbol {
            // 1. Check recent dialogue turns first if >= 2 distinct VN tickers were discussed (e.g. "So sánh FPT và MWG")
            if let Ok(msgs) = self.list_companion_chat_messages(Some(&sk), 6) {
                for m in msgs.iter().rev() {
                    if m.intent_code.as_deref() == Some("real_portfolio_shield") {
                        break;
                    }
                    if m.role == "assistant"
                        || m.intent_code.as_deref() == Some("onboarding_and_guide")
                    {
                        continue;
                    }
                    let mut found_tickers = extract_all_vn_ticker_tokens(&m.content_markdown, true);
                    if found_tickers.len() >= 2 {
                        return found_tickers.remove(1);
                    }
                }
            }
            // 2. Otherwise resolve the 2nd largest real portfolio holding
            if let Ok(Some(mut ws)) = self.load_cached_personal_portfolio() {
                ws.holdings.retain(|h| h.quantity > 0.0);
                ws.holdings.sort_by(|a, b| {
                    b.market_value_vnd
                        .partial_cmp(&a.market_value_vnd)
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                if let Some(second) = ws.holdings.get(1) {
                    return second.canonical_ticker.clone();
                }
            }
        }
        let is_pronoun_followup = f.contains("con ma do")
            || f.contains("ma vua hoi")
            || f.contains("the con no")
            || f.contains("diem cat lo o dau")
            || f.contains("mua them duoc khong");
        if is_pronoun_followup
            && let Ok(msgs) = self.list_companion_chat_messages(Some(&sk), 6)
            && let Some(prev_sym) = msgs
                .iter()
                .rev()
                .filter_map(|m| m.symbol_context.as_deref())
                .find(|s| !s.trim().is_empty() && !s.starts_with("MÃ ẨN"))
        {
            return prev_sym.to_owned();
        }
        active_symbol.trim().to_owned()
    }

    /// Executes `IntentRouter` for a user turn:
    /// - Under `blind_mode == true`, strictly blocks personal portfolio/forensics/reminder data.
    /// - Otherwise gathers the exact guide chunks, real portfolio shield, `2021–2026` forensics,
    ///   `< 10ms` `Pre-Trade Deja-Vu Guard`, or natural-language reminder action, returning both
    ///   online `<personal_coach_context>` XML and a complete everyday-Vietnamese offline reply + `ActionChips`!
    #[allow(clippy::too_many_arguments)]
    pub fn route_companion_turn(
        &self,
        user_prompt: &str,
        active_symbol: &str,
        nine_ball_ceiling: &str,
        guard_change_alert: bool,
        market_store: Option<&SqliteMarketStore>,
        yumeko_bridge: Option<&YumekoReadOnlyBridge>,
        as_of_override: Option<&str>,
        now_utc_ms: i64,
        blind_mode: bool,
        readonly: bool,
    ) -> MemoryResult<RoutedCompanionOutcome> {
        self.route_companion_turn_for_session(
            Some(COMPANION_DAILY_SESSION_KEY),
            user_prompt,
            active_symbol,
            nine_ball_ceiling,
            guard_change_alert,
            market_store,
            yumeko_bridge,
            as_of_override,
            now_utc_ms,
            blind_mode,
            readonly,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn route_companion_turn_for_session(
        &self,
        session_key: Option<&str>,
        user_prompt: &str,
        active_symbol: &str,
        nine_ball_ceiling: &str,
        guard_change_alert: bool,
        market_store: Option<&SqliteMarketStore>,
        yumeko_bridge: Option<&YumekoReadOnlyBridge>,
        as_of_override: Option<&str>,
        now_utc_ms: i64,
        blind_mode: bool,
        readonly: bool,
    ) -> MemoryResult<RoutedCompanionOutcome> {
        if blind_mode
            || session_key.is_some_and(|s| s.trim().to_ascii_lowercase().starts_with("blind:"))
        {
            return Ok(RoutedCompanionOutcome {
                intent: CompanionIntentKind::PreTradeSymbolCheck,
                injected_context_xml: String::new(),
                offline_reply_markdown:
                    "Chế độ Thi Mù Dojo: Dữ liệu danh mục & lịch sử cá nhân được khóa kín để bảo vệ bài kiểm tra khách quan."
                        .to_owned(),
                action_chips: Vec::new(),
                referenced_skills: vec!["unified-qmv-pa-synthesis".to_owned()],
            });
        }

        let sk = normalize_companion_session_key(session_key);
        let intent = classify_companion_intent(user_prompt);
        let dt_ict = utc_ms_to_ict_datetime(now_utc_ms);
        let today_str = dt_ict.date_naive().format("%Y-%m-%d").to_string();
        let as_of = as_of_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| today_str.clone());
        let is_historical_override = as_of != today_str;
        let eff_routine_ms = if is_historical_override
            && let Ok(custom_dt) = chrono::NaiveDate::parse_from_str(&as_of, "%Y-%m-%d")
        {
            let off = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
            let ndt = chrono::NaiveDateTime::new(custom_dt, dt_ict.time());
            chrono::TimeZone::from_local_datetime(&off, &ndt)
                .single()
                .map_or(now_utc_ms, |d| d.timestamp_millis())
        } else {
            now_utc_ms
        };

        let raw_sym = self.resolve_followup_companion_symbol_for_session(
            Some(&sk),
            user_prompt,
            active_symbol,
            false,
        );
        let target_sym = if !raw_sym.contains(':') && !raw_sym.trim().is_empty() {
            sumi_data::personal_gateway::resolve_and_stitch_migrated_vn_symbol(
                &raw_sym,
                market_store,
            )
            .to_string()
        } else {
            raw_sym
        };

        match intent {
            CompanionIntentKind::OnboardingAndGuide => {
                self.synthesize_fast_onboarding_guide_turn(Some(&sk), user_prompt)
            }

            CompanionIntentKind::RealPortfolioShield => {
                let shield = self.evaluate_personal_holding_shield(market_store, &as_of)?;
                let mut md = format!(
                    "### 💼 Khiên Bảo Vệ Danh Mục (Tính đến `{}`)\n\n",
                    shield.as_of
                );
                if !shield.synced {
                    md.push_str(&format!(
                        "- {}\n- Hệ thống vận hành ở chế độ chỉ đọc an toàn (tự động mượn phiên `0-Login` của `Yumeko` nếu sẵn có).\n",
                        shield.summary_vi
                    ));
                } else {
                    md.push_str(&format!(
                        "- **Tổng tài sản `NAV`:** `{:.1} triệu VND` · **Tiền mặt:** `{:.1} triệu VND` (`{:.1}% NAV` — chuẩn đệm tối thiểu `{:.0}%`).\n- **Tóm tắt:** {}\n\n",
                        shield.nav_vnd / 1_000_000.0,
                        shield.cash_vnd / 1_000_000.0,
                        shield.cash_ratio_pct,
                        shield.min_cash_buffer_pct,
                        shield.summary_vi
                    ));
                    if !shield.holdings.is_empty() {
                        md.push_str(
                            "| Mã | Khối lượng | Giá vốn | Lãi/Lỗ | Khuyến nghị bảo vệ |\n",
                        );
                        md.push_str("| --- | --- | --- | --- | --- |\n");
                        for item in shield.holdings.iter().take(8) {
                            md.push_str(&format!(
                                "| **{}** | {:.0} CP | {:.0}đ | {:+.1}% | {} |\n",
                                escape_gfm_table_cell(&item.symbol),
                                item.quantity,
                                item.avg_cost_vnd,
                                item.unrealized_pnl_pct,
                                escape_gfm_table_cell(&item.shield_note_vi)
                            ));
                        }
                    }
                }
                md.push_str(&format!(
                    "\n- **🦊 Phản biện Cáo:** Trần vĩ mô `9 Quả Bóng` hiện tại là **`{nine_ball_ceiling}`**{} — tuyệt đối không mua nhồi bình quân giá xuống vào mã đang dưới `Keylevel`.",
                    if guard_change_alert { " (BÁO ĐỘNG ĐỎ ĐỔI GÁC)" } else { "" }
                ));
                md = sanitize_companion_reply_markdown(&md);

                let mut chips = vec![CompanionActionChipDto {
                    chip_id: "chip_focus_pf".to_owned(),
                    label: "💼 Xem Thẻ Danh Mục".to_owned(),
                    action_kind: "focus_companion_card".to_owned(),
                    target: Some("portfolio".to_owned()),
                }];
                if !shield.synced {
                    chips.push(CompanionActionChipDto {
                        chip_id: "chip_sync_pf".to_owned(),
                        label: "🔄 Đồng Bộ Danh Mục 2021–2026".to_owned(),
                        action_kind: "sync_real_portfolio".to_owned(),
                        target: None,
                    });
                }

                let xml = format!(
                    "<personal_coach_context intent=\"real_portfolio_shield\">\n{}\n</personal_coach_context>",
                    serde_json::to_string(&shield).unwrap_or_default()
                );
                Ok(RoutedCompanionOutcome {
                    intent,
                    injected_context_xml: xml,
                    offline_reply_markdown: md,
                    action_chips: chips,
                    referenced_skills: vec![
                        "sumi-personal-habit-and-mistake-coach".to_owned(),
                        "qmv-active-exit-rebalance-s8".to_owned(),
                    ],
                })
            }

            CompanionIntentKind::MistakeForensics2021_2026 => {
                let rep = self.compute_personal_forensics(
                    market_store,
                    yumeko_bridge,
                    &as_of,
                    !readonly,
                )?;
                let fp = &rep.fingerprint;
                let mut md = format!(
                    "### 🪞 Giải Phẫu Lịch Sử Khớp Lệnh `2021–2026` (`PIT <= {}`)\n\n",
                    fp.as_of
                );
                if fp.total_equity_campaigns == 0 {
                    md.push_str(
                        "- Chưa có chiến dịch cổ phiếu lịch sử nào trong bộ nhớ cục bộ. Hãy bấm **`🔄 Đồng Bộ Danh Mục 2021–2026`** để Sumi tự động dựng lại hiện trường 6 năm giao dịch mà bạn không tốn 1 phút nhập tay!\n",
                    );
                } else {
                    md.push_str(&format!(
                        "- **Tổng quan:** `{}` chiến dịch cổ phiếu/ETF (`{}` đã đóng, `{}` đang mở; tách riêng `{}` lệnh Chứng quyền `CW`).\n\
                         - **Tỷ lệ tuân thủ quy tắc:** `{:.1}%` · **Tổng học phí rò rỉ kỷ luật (vào sai quy tắc):** **`-{:.1} triệu VND`** · **Tiền lỡ sóng chốt non (`M05`):** `{:.1} triệu VND`.\n\
                         - **Xu hướng tiến bộ:** {}\n\n#### Top Căn Bệnh Chiếm Phần Lớn Học Phí Của Bạn:\n",
                        fp.total_equity_campaigns,
                        fp.closed_campaigns_count,
                        fp.open_campaigns_count,
                        fp.cw_campaigns_excluded,
                        fp.overall_compliance_rate_pct,
                        fp.total_discipline_leak_vnd / 1_000_000.0,
                        fp.total_missed_upside_m05_vnd / 1_000_000.0,
                        fp.improvement_trend_vi
                    ));
                    for (idx, b) in fp.top_mistakes.iter().take(3).enumerate() {
                        md.push_str(&format!(
                            "{}. **`{}` — {}:** `{}` chiến dịch (thua `{}/{}` · thiệt hại **`-{:.1} triệu VND`**{}).\n   - *Thuốc đặc trị:* {}\n",
                            idx + 1,
                            b.short_code,
                            b.title_vi,
                            b.campaign_count,
                            b.losing_count,
                            b.campaign_count,
                            b.financial_damage_vnd / 1_000_000.0,
                            match (&b.most_recent_symbol, &b.most_recent_date) {
                                (Some(s), Some(d)) => format!(", gần nhất `{s}` ngày `{d}`"),
                                _ => String::new(),
                            },
                            b.coaching_remedy_vi
                        ));
                    }
                }
                md = sanitize_companion_reply_markdown(&md);

                let mut chips = vec![CompanionActionChipDto {
                    chip_id: "chip_mirror".to_owned(),
                    label: "🛡️ Mở Bảng 141 Chiến Dịch & Giải Phẫu".to_owned(),
                    action_kind: "open_dock_tab".to_owned(),
                    target: Some("real_portfolio".to_owned()),
                }];
                if let Some(bad_camp) = rep
                    .campaigns
                    .iter()
                    .find(|c| !c.mistake_codes.is_empty() && !c.seeded_from_opening)
                {
                    chips.push(CompanionActionChipDto {
                        chip_id: "chip_jump_camp".to_owned(),
                        label: format!(
                            "📍 Xem Lệnh {} ({}) Trên Biểu Đồ",
                            bad_camp.symbol, bad_camp.entry_date
                        ),
                        action_kind: "open_campaign_on_chart".to_owned(),
                        target: Some(bad_camp.campaign_id.clone()),
                    });
                    chips.push(CompanionActionChipDto {
                        chip_id: "chip_dojo_camp".to_owned(),
                        label: format!("🥋 Đánh Lại {} Trong Dojo", bad_camp.symbol),
                        action_kind: "start_dojo_replay".to_owned(),
                        target: Some(format!(
                            "{}|{}",
                            bad_camp.canonical_ticker, bad_camp.entry_date
                        )),
                    });
                }

                let xml = format!(
                    "<personal_coach_context intent=\"mistake_forensics_2021_2026\">\n{}\n</personal_coach_context>",
                    serde_json::to_string(fp).unwrap_or_default()
                );
                Ok(RoutedCompanionOutcome {
                    intent,
                    injected_context_xml: xml,
                    offline_reply_markdown: md,
                    action_chips: chips,
                    referenced_skills: vec!["sumi-personal-habit-and-mistake-coach".to_owned()],
                })
            }

            CompanionIntentKind::RoutineAndReminder => {
                let f = fold_vn_ascii(user_prompt);
                let is_schedule_request =
                    f.contains("nhac toi") || f.contains("dat lich") || f.contains("len lich");

                let mut scheduled_rem = None;
                if is_schedule_request && !readonly {
                    scheduled_rem = Some(self.parse_and_schedule_natural_reminder(
                        user_prompt,
                        None,
                        None,
                        eff_routine_ms,
                    )?);
                }

                let rep_opt = self
                    .compute_personal_forensics(market_store, yumeko_bridge, &as_of, !readonly)
                    .ok();
                let top_hint = rep_opt
                    .as_ref()
                    .and_then(|r| r.fingerprint.top_mistakes.first())
                    .map(|b| (b.short_code.as_str(), b.title_vi.as_str()));
                let campaigns_slice = rep_opt.as_ref().map_or(&[][..], |r| r.campaigns.as_slice());
                let shield = self.evaluate_personal_holding_shield(market_store, &as_of)?;
                let status = self.evaluate_companion_routine_status(
                    eff_routine_ms,
                    nine_ball_ceiling,
                    guard_change_alert,
                    shield.urgent_alert_count,
                    top_hint,
                    campaigns_slice,
                    readonly || is_historical_override,
                )?;

                let mut md = String::new();
                if let Some(rem) = &scheduled_rem {
                    let channels_vi = rem
                        .channels
                        .iter()
                        .map(|c| format_reminder_channel_vi(c))
                        .collect::<Vec<_>>()
                        .join(" + ");
                    md.push_str(&format!(
                        "### ⏰ Đã Đặt Lịch Nhắc Kỷ Luật Thành Công!\n\n\
                         - **Nội dung:** {}\n\
                         - **Thời điểm (`UTC+7`, chuẩn lịch sàn VN):** `{}`{}{}\n\
                         - **Kênh thông báo:** `{}`\n\n---\n",
                        rem.title,
                        rem.scheduled_at_ict,
                        rem.symbol
                            .as_ref()
                            .map_or_else(String::new, |s| format!(" · Mã: **`{s}`**")),
                        rem.trigger_price_vnd
                            .map_or_else(String::new, |p| format!(" · Mốc giá: **`{p:.0}đ`**")),
                        channels_vi
                    ));
                }

                md.push_str(&format!(
                    "### 🔥 Nhịp Kỷ Luật Hôm Nay (`{}`)\n\n\
                     - **Trạng thái phiên:** {}\n\
                     - **Lời nhắn HLV:** {}\n\
                     - **Tiến độ Checklist:** `{}/{}` mục hoàn thành · **Chuỗi Ngày Kỷ Luật:** **`🔥 {} ngày`** (Kỷ lục: `{}` ngày).\n",
                    status.trading_date,
                    status.phase_label_vi,
                    status.coach_headline_vi,
                    status.checklist.completed_steps_count,
                    status.checklist.total_required_steps,
                    status.prefs.current_streak_days,
                    status.prefs.best_streak_days
                ));
                if let Some(dojo) = &status.checklist.suggested_dojo_replay {
                    md.push_str(&format!(
                        "- **Bài tập Dojo 5 phút hôm nay:** {}\n",
                        dojo.prompt_vi
                    ));
                }
                md = sanitize_companion_reply_markdown(&md);

                let mut chips = vec![CompanionActionChipDto {
                    chip_id: "chip_chk".to_owned(),
                    label: "📋 Mở Kế Hoạch & Lịch Nhắc".to_owned(),
                    action_kind: "focus_companion_card".to_owned(),
                    target: Some("plan".to_owned()),
                }];
                if let Some(dojo) = &status.checklist.suggested_dojo_replay {
                    chips.push(CompanionActionChipDto {
                        chip_id: "chip_dojo_today".to_owned(),
                        label: "🥋 Tập 1 Ván Mù Dojo".to_owned(),
                        action_kind: "start_dojo_replay".to_owned(),
                        target: Some(format!("{}|{}", dojo.canonical_ticker, dojo.entry_date)),
                    });
                }

                let ctx_payload = serde_json::json!({
                    "alreadyScheduledReminder": scheduled_rem,
                    "alreadyScheduledNote": scheduled_rem.as_ref().map(|_| "Lịch nhắc này ĐÃ ĐƯỢC LƯU vào companion_reminders — không cần gọi lại add_reminder cho cùng nội dung."),
                    "routineStatus": status,
                });
                let xml = format!(
                    "<personal_coach_context intent=\"routine_and_reminder\">\n{}\n</personal_coach_context>",
                    serde_json::to_string(&ctx_payload).unwrap_or_default()
                );
                Ok(RoutedCompanionOutcome {
                    intent,
                    injected_context_xml: xml,
                    offline_reply_markdown: md,
                    action_chips: chips,
                    referenced_skills: vec![
                        "sumi-personal-habit-and-mistake-coach".to_owned(),
                        "sumi-app-onboarding-mentor".to_owned(),
                    ],
                })
            }

            CompanionIntentKind::PreTradeSymbolCheck => {
                let guard = self.evaluate_pretrade_guard_for_symbol(
                    market_store,
                    yumeko_bridge,
                    &target_sym,
                    "BUY",
                    None,
                    None,
                    None,
                    None,
                    nine_ball_ceiling,
                    guard_change_alert,
                    &as_of,
                    !readonly,
                )?;
                let ws_opt = self.load_cached_personal_portfolio()?;
                let nav_vnd = ws_opt.as_ref().map_or(500_000_000.0, |w| w.nav_vnd);
                let cash_vnd = ws_opt.as_ref().map_or(nav_vnd, |w| w.cash_vnd);
                let slot_pct = guard.max_symbol_allocation_pct.min(12.5);
                let slot_budget_vnd = (nav_vnd * (slot_pct / 100.0)).min(cash_vnd * 0.95);
                let severity_vi = format_guard_severity_vi(&guard.severity);
                let clean_banner = clean_guard_banner_markdown_vi(&guard.banner_markdown_vi);

                let mut md = format!(
                    "### 🛡️ Gác Cổng Kỷ Luật Trước Lệnh Cho Mã `{}` ({})\n\n{}\n\n\
                     | Hạng mục kiểm tra | Giá trị |\n\
                     | --- | --- |\n\
                     | Mã giao dịch | **{}** |\n\
                     | Trạng thái gác cổng | **{}** |\n\
                     | Trần giải ngân 9 Quả Bóng | **{}**{} |\n\
                     | Tổng tài sản tham chiếu (NAV) | {:.1} triệu VND |\n\
                     | Tiền mặt khả dụng | {:.1} triệu VND |\n\
                     | Ngân sách 1 Slot chuẩn (12.5% NAV) | **{:.1} triệu VND** (lô chẵn 100 CP) |\n\
                     | Trần tỷ trọng tối đa mỗi mã | {:.0}% NAV |\n",
                    guard.symbol,
                    severity_vi,
                    clean_banner,
                    escape_gfm_table_cell(&guard.symbol),
                    severity_vi,
                    escape_gfm_table_cell(nine_ball_ceiling),
                    if guard_change_alert {
                        " (Báo động đỏ Đổi gác)"
                    } else {
                        ""
                    },
                    nav_vnd / 1_000_000.0,
                    cash_vnd / 1_000_000.0,
                    slot_budget_vnd / 1_000_000.0,
                    guard.max_symbol_allocation_pct
                );
                if let Some(wait_px) = guard.recommended_wait_price_vnd {
                    md.push_str(&format!(
                        "| Mốc hỗ trợ / Keylevel canh chờ | **{wait_px:.0}đ** |\n"
                    ));
                }
                md.push_str(
                    "\n- **🦊 Phản biện Cáo:** Hãy cài sẵn mức cắt lỗ dưới `Flip-Zone` / `Keylevel` ngay từ điểm mua `M2/M3` (cấm bắt đáy `S2` trong thực chiến); nếu giá mở cửa nhảy Gap vượt `+1.5%`, tuyệt đối đặt lệnh `Limit` chờ kiểm định lại thay vì mua đuổi.",
                );
                md = sanitize_companion_reply_markdown(&md);

                let chips = vec![
                    CompanionActionChipDto {
                        chip_id: "chip_planner".to_owned(),
                        label: format!("🧮 Lập Kế Hoạch Lệnh {}", guard.symbol),
                        action_kind: "open_trade_planner".to_owned(),
                        target: Some(target_sym),
                    },
                    CompanionActionChipDto {
                        chip_id: "chip_pro".to_owned(),
                        label: "📈 Mở Phân Tích & 41 Chỉ Báo".to_owned(),
                        action_kind: "switch_ui_mode".to_owned(),
                        target: Some("pro".to_owned()),
                    },
                ];

                let xml = format!(
                    "<personal_coach_context intent=\"pretrade_symbol_check\">\n{}\n</personal_coach_context>",
                    serde_json::to_string(&guard).unwrap_or_default()
                );
                Ok(RoutedCompanionOutcome {
                    intent,
                    injected_context_xml: xml,
                    offline_reply_markdown: md,
                    action_chips: chips,
                    referenced_skills: vec![
                        "sumi-personal-habit-and-mistake-coach".to_owned(),
                        "unified-qmv-pa-synthesis".to_owned(),
                    ],
                })
            }
        }
    }

    /// Sub-15ms pure-memory/SQLite-FTS5 synthesizer for `OnboardingAndGuide` turns (`[DEFECT-2]`).
    ///
    /// - Zero `sumi_market.db` / `YumekoReadOnlyBridge` / `9-Ball` universe scan overhead.
    /// - When `requested_step.is_none()` and a guide chapter matches, loads ALL sequential chunks
    ///   (`#000 -> #001 -> #002 -> #003 -> #004`) of that SINGLE best-matching `primary_doc`
    ///   (`list_knowledge_chunks_for_doc(&primary_doc, 6)`) without mixing sibling guides or
    ///   `SKILL.md` chunks, guaranteeing strict `1. -> 2. -> 3.` reading order!
    pub fn synthesize_fast_onboarding_guide_turn(
        &self,
        session_key: Option<&str>,
        user_prompt: &str,
    ) -> MemoryResult<RoutedCompanionOutcome> {
        let sk = normalize_companion_session_key(session_key);
        let f_prompt = fold_vn_ascii(user_prompt);
        let requested_step: Option<usize> =
            (1..=6).find(|n| f_prompt.contains(&format!("buoc {n}")));
        let recent_step_excerpt: Option<String> = requested_step.and_then(|step_n| {
            let prefix_num = format!("{step_n}.");
            let prefix_buoc = format!("buoc {step_n}");
            let msgs = self.list_companion_chat_messages(Some(&sk), 6).ok()?;
            msgs.iter()
                .rev()
                .filter(|m| m.role == "assistant")
                .find_map(|m| {
                    m.content_markdown.lines().map(str::trim).find_map(|l| {
                        let cleaned = l.trim_start_matches('-').trim();
                        let lf = fold_vn_ascii(cleaned);
                        if cleaned.starts_with(&prefix_num) || lf.contains(&prefix_buoc) {
                            Some(cleaned.to_owned())
                        } else {
                            None
                        }
                    })
                })
        });

        let routed_guide_doc = select_best_embedded_guide_doc_path(user_prompt);
        let guide_hits = if routed_guide_doc.is_some() {
            Vec::new()
        } else {
            self.search_knowledge(user_prompt, Some("guide"), 3)
                .unwrap_or_default()
        };
        let resolved_primary_guide_doc =
            routed_guide_doc.or_else(|| guide_hits.first().map(|h| h.doc_path.clone()));
        let mut matched_guide_id = "guide_01".to_owned();
        let hits: Vec<crate::KnowledgeSearchHit> = if let Some(step_n) = requested_step {
            let primary_doc = resolved_primary_guide_doc
                .unwrap_or_else(|| "agent_pack/guides/guide_01.md".to_owned());
            if let Some(gid) = extract_guide_id_from_doc_path(&primary_doc) {
                matched_guide_id = gid;
            }
            let doc_chunks = self
                .list_knowledge_chunks_for_doc(&primary_doc, 6)
                .unwrap_or_default();
            let prefix_num = format!("{step_n}.");
            let prefix_buoc = format!("buoc {step_n}");
            let step_filtered: Vec<crate::KnowledgeSearchHit> = doc_chunks
                .iter()
                .filter(|c| {
                    let h_trim = c.heading.trim();
                    let hf = fold_vn_ascii(h_trim);
                    h_trim.starts_with(&prefix_num) || hf.contains(&prefix_buoc)
                })
                .cloned()
                .collect();
            if !step_filtered.is_empty() {
                step_filtered
            } else if !doc_chunks.is_empty() {
                doc_chunks
            } else {
                let mut fb = guide_hits;
                sort_onboarding_guide_hits_chronologically(&mut fb);
                fb
            }
        } else if let Some(primary_doc) = resolved_primary_guide_doc {
            if let Some(gid) = extract_guide_id_from_doc_path(&primary_doc) {
                matched_guide_id = gid;
            }
            let doc_chunks = self
                .list_knowledge_chunks_for_doc(&primary_doc, 6)
                .unwrap_or_default();
            if !doc_chunks.is_empty() {
                doc_chunks
            } else {
                let mut fb = guide_hits;
                sort_onboarding_guide_hits_chronologically(&mut fb);
                fb
            }
        } else {
            let mut fallback = self
                .search_knowledge(user_prompt, None, 3)
                .unwrap_or_default();
            sort_onboarding_guide_hits_chronologically(&mut fallback);
            fallback
        };

        let mut md = String::from("### 🧭 Hướng Dẫn Sử Dụng Sumi `v4.6` (`10 – 15 Phút/Ngày`)\n\n");
        if let (Some(step_n), Some(excerpt)) = (requested_step, recent_step_excerpt) {
            md.push_str(&format!(
                "- **Nhắc lại Bước {step_n} (từ mạch hội thoại gần nhất):** {excerpt}\n"
            ));
        } else if requested_step == Some(2) {
            md.push_str(
                "- **Bước 2 (`08:40` Sáng — Rà Khiên Bảo Vệ Danh Mục, 1p30s):** Mở thẻ `💼 Danh Mục` ở không gian `🧭 Hôm Nay` kiểm tra 2 cột `Trong phiên` vs `Tổng vị thế`, đường cắt lỗ `Stop-Loss Keylevel` (`SL`, vạch đỏ đứt nét trên biểu đồ) và mốc chốt lãi một nửa (`>= +24%`).\n",
            );
        }
        if hits.is_empty() {
            md.push_str(
                "- **Buổi sáng (`08:40` — 3 phút tại `🧭 Hôm Nay`):** Nhìn `Market Pulse Strip` & Hộp số `0/2/4/6 Slot` -> Đọc `📋 Kế Hoạch` & ghim `📌 Kế hoạch mã` lên biểu đồ -> Rà `💼 Danh Mục` & `🔭 Theo Dõi & Cơ Hội` (`🔔 Cần Chú Ý`).\n\
                 - **Trong phiên (`09:00–14:45`):** Chế độ Tĩnh tâm; bấm `🎯 Lập Lệnh` kiểm tra `Pre-Trade Deja-Vu Guard (< 10ms)` trước khi đặt lệnh.\n\
                 - **Sau giờ đóng cửa (`15:10` — 5 phút):** Hệ thống tự chốt nến EOD nền (hoặc bấm `🗄️ Dữ Liệu → Làm Mới Toàn Bộ`) -> Lọc mã tại `📈 Phân Tích & Lọc Mã → 🔍 Bộ Lọc QMV` (bấm `[⤢]` phóng full bảng) -> Tập 1 ván `🧪 Luyện Tập & Lab → 🥋 Dojo & Giả Lập T+2`.\n",
            );
        } else {
            for h in &hits {
                let clean_snip = clean_fts_snippet_for_markdown(&h.snippet);
                md.push_str(&format!("- **{}:** {}\n", h.heading, clean_snip));
            }
        }
        md.push_str(
            "\n💡 *Mẹo:* Bạn có thể chuyển nhanh giữa **3 Không gian (`🧭 Hôm Nay` · `📈 Phân Tích & Lọc Mã` · `🧪 Luyện Tập & Lab`)** trên thanh đầu, bấm **`[⤢]` (`⌘⇧J` / `Alt+C`)** để mở **`Sumi AI` Toàn màn hình 100%** (có cột trái `🕘 Lịch sử Session`), hoặc bấm **`F1`** mở trọn bộ 5 tập Cẩm nang tiếng Việt!",
        );
        let md = sanitize_companion_reply_markdown(&md);

        let chips = vec![
            CompanionActionChipDto {
                chip_id: format!("chip_{}", &Uuid::new_v4().simple().to_string()[..8]),
                label: "📖 Mở Cẩm Nang 5 Tập (F1)".to_owned(),
                action_kind: "open_guide_f1".to_owned(),
                target: Some(matched_guide_id),
            },
            CompanionActionChipDto {
                chip_id: format!("chip_{}", &Uuid::new_v4().simple().to_string()[..8]),
                label: "📋 Mở Thẻ Kế Hoạch Hôm Nay".to_owned(),
                action_kind: "focus_companion_card".to_owned(),
                target: Some("plan".to_owned()),
            },
            CompanionActionChipDto {
                chip_id: format!("chip_{}", &Uuid::new_v4().simple().to_string()[..8]),
                label: "🔍 Mở Bộ Lọc Cơ Hội QMV".to_owned(),
                action_kind: "open_dock_tab".to_owned(),
                target: Some("screener".to_owned()),
            },
        ];

        let xml = format!(
            "<personal_coach_context intent=\"onboarding_and_guide\">\n{md}\n</personal_coach_context>"
        );
        Ok(RoutedCompanionOutcome {
            intent: CompanionIntentKind::OnboardingAndGuide,
            injected_context_xml: xml,
            offline_reply_markdown: md,
            action_chips: chips,
            referenced_skills: vec!["sumi-app-onboarding-mentor".to_owned()],
        })
    }
}

fn extract_guide_id_from_doc_path(doc_path: &str) -> Option<String> {
    let tail = doc_path.split("guide_").nth(1)?;
    let digits: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
    (!digits.is_empty()).then(|| format!("guide_{digits}"))
}

struct PrecomputedEmbeddedGuideEntry {
    guide_id: &'static str,
    doc_path: String,
    heading_words: std::collections::HashSet<String>,
    body_words: std::collections::HashSet<String>,
}

struct PrecomputedEmbeddedGuideIndex {
    entries: Vec<PrecomputedEmbeddedGuideEntry>,
    doc_freq: std::collections::HashMap<String, usize>,
}

const GUIDE_QUERY_STOPWORDS: &[&str] = &[
    "cach", "dung", "len", "muc", "kiem", "tra", "huong", "dan", "xem", "lai", "tren", "cho",
    "cua", "voi", "khi", "nhu", "the", "nao", "trong", "nut", "va", "hay", "hoac", "sumi", "ai",
    "co", "phieu", "chuan", "tu", "dau", "gi", "la", "nghia", "toi", "nen", "can", "lam", "sao",
    "de", "v4", "v46", "app", "phan", "mem",
];

fn embedded_guide_index() -> &'static PrecomputedEmbeddedGuideIndex {
    static INDEX: std::sync::OnceLock<PrecomputedEmbeddedGuideIndex> = std::sync::OnceLock::new();
    INDEX.get_or_init(|| {
        let mut entries = Vec::with_capacity(crate::EMBEDDED_GUIDE_DOCS.len());
        let mut doc_freq: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
        for (gid, title, markdown) in crate::EMBEDDED_GUIDE_DOCS {
            let mut heading_words = std::collections::HashSet::new();
            let mut body_words = std::collections::HashSet::new();
            let folded_title = fold_vn_ascii(title);
            for w in folded_title
                .split(|c: char| !c.is_ascii_alphanumeric())
                .filter(|s| s.len() >= 2)
            {
                heading_words.insert(w.to_owned());
                body_words.insert(w.to_owned());
            }
            for line in markdown.lines() {
                let trimmed = line.trim();
                let is_heading = trimmed.starts_with('#');
                let folded = fold_vn_ascii(trimmed);
                for w in folded
                    .split(|c: char| !c.is_ascii_alphanumeric())
                    .filter(|s| s.len() >= 2)
                {
                    if is_heading {
                        heading_words.insert(w.to_owned());
                    }
                    body_words.insert(w.to_owned());
                }
            }
            for w in &body_words {
                *doc_freq.entry(w.clone()).or_insert(0) += 1;
            }
            entries.push(PrecomputedEmbeddedGuideEntry {
                guide_id: gid,
                doc_path: format!("agent_pack/guides/{gid}.md"),
                heading_words,
                body_words,
            });
        }
        PrecomputedEmbeddedGuideIndex { entries, doc_freq }
    })
}

fn guide_domain_phrase_boost(guide_id: &str, f_prompt: &str) -> usize {
    let rules: &[(&str, usize)] = match guide_id {
        "guide_01" => &[
            ("quy trinh", 28),
            ("15 phut", 32),
            ("10 - 15 phut", 28),
            ("moi ngay", 22),
            ("muc hom nay", 24),
            ("buoi sang", 22),
            ("08:40", 24),
            ("sau gio dong cua", 24),
            ("bat dau tu dau", 26),
            ("roi mat", 20),
        ],
        "guide_02" => &[
            ("3 khong gian", 30),
            ("ba khong gian", 30),
            ("ban do 3", 28),
            ("loc co phieu", 28),
            ("bo loc qmv", 30),
            ("doc rrg", 32),
            ("rrg", 18),
            ("ban do nganh", 28),
            ("phong full", 28),
            ("bang phan tich", 28),
            ("phan tich & loc ma", 28),
            ("toan man hinh", 24),
            ("zen chart", 26),
            ("phim tat", 26),
        ],
        "guide_03" => &[
            ("tu dien", 32),
            ("thuat ngu", 30),
            ("binh dan", 24),
            ("9 qua bong", 28),
            ("doi gac", 24),
            ("keylevel", 26),
            ("no-man", 26),
            ("123bo", 26),
            ("tiet cung", 22),
            ("lvn", 26),
            ("hvn", 26),
            ("m1/m2/m3", 30),
            ("diem mua m1", 28),
            ("flip-zone", 28),
            ("action ruler", 30),
            ("plateau", 26),
        ],
        "guide_04" => &[
            ("ghim ke hoach", 28),
            ("lap lenh", 32),
            ("kiem tra loi cu", 36),
            ("loi cu", 26),
            ("mistake", 28),
            ("deja-vu", 32),
            ("coi gac cong", 28),
            ("vet xe", 28),
            ("danh muc", 24),
            ("khoa lai", 28),
            ("di tau luon", 28),
            ("giai phau 141", 28),
            ("guong sai lam", 28),
            ("can benh", 26),
            ("cua chan ban", 26),
            ("gong lo", 24),
        ],
        "guide_05" => &[
            ("luyen tap", 32),
            ("tap mu", 32),
            ("phong tap mu", 34),
            ("dojo", 36),
            ("gia lap t+2", 30),
            ("boc de", 28),
            ("lat mo de", 28),
            ("sao luu du lieu", 26),
            ("da phien", 28),
            ("multi-session", 28),
            ("chuoi ky luat", 28),
            ("chuoi ngay ky luat", 28),
        ],
        _ => &[],
    };
    rules
        .iter()
        .filter(|(phrase, _)| f_prompt.contains(phrase))
        .map(|(_, pts)| *pts)
        .sum()
}

/// Stopword-filtered, whole-word IDF + domain-phrase router across the 5 embedded Vietnamese
/// Guides (`guide_01..guide_05`) (`[BONUS-D]`). Returns `None` when a technical concept prompt
/// has weak guide overlap (`< 18` pts) so non-guide QMV research queries fall through cleanly.
fn select_best_embedded_guide_doc_path(user_prompt: &str) -> Option<String> {
    const MIN_GUIDE_MATCH_SCORE: usize = 18;
    let f_prompt = fold_vn_ascii(user_prompt);
    let mut query_tokens: Vec<String> = Vec::new();
    for raw_tok in f_prompt
        .split(|c: char| !c.is_ascii_alphanumeric())
        .map(str::trim)
        .filter(|s| s.len() >= 2)
    {
        if GUIDE_QUERY_STOPWORDS.contains(&raw_tok) {
            continue;
        }
        if !query_tokens.iter().any(|existing| existing == raw_tok) {
            query_tokens.push(raw_tok.to_owned());
            if query_tokens.len() >= 32 {
                break;
            }
        }
    }

    let index = embedded_guide_index();
    let total_docs = index.entries.len().max(1);
    let mut best: Option<(&str, usize)> = None;
    for entry in &index.entries {
        let mut score = guide_domain_phrase_boost(entry.guide_id, &f_prompt);
        for tok in &query_tokens {
            if entry.body_words.contains(tok) {
                let df = index.doc_freq.get(tok).copied().unwrap_or(total_docs);
                let specificity = (total_docs + 1).saturating_sub(df).max(1);
                score += specificity * 3;
                if entry.heading_words.contains(tok) {
                    score += specificity * 2;
                }
            }
        }
        if score >= MIN_GUIDE_MATCH_SCORE && best.is_none_or(|(_, best_score)| score > best_score) {
            best = Some((entry.doc_path.as_str(), score));
        }
    }
    best.map(|(p, _)| p.to_owned())
}

fn escape_gfm_table_cell(raw: &str) -> String {
    raw.replace('|', "·")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn format_reminder_channel_vi(channel: &str) -> &'static str {
    match channel.trim().to_ascii_lowercase().as_str() {
        "in_app" | "app" => "Trong ứng dụng Sumi",
        "macos" | "macos_notification" | "os_notification" | "desktop" | "windows_toast" => {
            "Thông báo hệ thống"
        }
        "telegram" => "Telegram",
        _ => "Trong ứng dụng Sumi",
    }
}

fn format_guard_severity_vi(severity: &str) -> &'static str {
    match severity.trim().to_ascii_uppercase().as_str() {
        "HARD_VETO" => "Khóa chặn rủi ro",
        "WARN" | "WARNING" => "Cảnh báo chú ý",
        "CLEAR" | "CLEAN" => "Đạt chuẩn kỷ luật",
        _ => "Kiểm tra kỷ luật",
    }
}

fn clean_guard_banner_markdown_vi(banner: &str) -> String {
    banner
        .replace(
            "(`Pre-Trade Deja-Vu Guard`)",
            "(Đối chiếu lịch sử giao dịch cá nhân)",
        )
        .replace("`HARD_VETO`", "**Khóa chặn rủi ro**")
        .replace("`WARN`", "**Cảnh báo chú ý**")
        .replace("`CLEAR`", "**Đạt chuẩn kỷ luật**")
}

const COMPOUND_TECH_LEAK_REPLACEMENTS: &[(&str, &str)] = &[
    (
        "`pullbackEndedTrigger = true`",
        "Điểm kết thúc nhịp rũ: **Đã kích hoạt**",
    ),
    (
        "`pullbackEndedTrigger = false`",
        "Điểm kết thúc nhịp rũ: **Chưa kích hoạt**",
    ),
    (
        "`pullbackEndedTrigger == true`",
        "Điểm kết thúc nhịp rũ: **Đã kích hoạt**",
    ),
    (
        "`pullbackEndedTrigger == false`",
        "Điểm kết thúc nhịp rũ: **Chưa kích hoạt**",
    ),
    (
        "pullbackEndedTrigger = true",
        "Điểm kết thúc nhịp rũ: Đã kích hoạt",
    ),
    (
        "pullbackEndedTrigger = false",
        "Điểm kết thúc nhịp rũ: Chưa kích hoạt",
    ),
    (
        "pullbackEndedTrigger == true",
        "Điểm kết thúc nhịp rũ: Đã kích hoạt",
    ),
    (
        "pullbackEndedTrigger == false",
        "Điểm kết thúc nhịp rũ: Chưa kích hoạt",
    ),
    (
        "pullbackEndedTrigger: true",
        "Điểm kết thúc nhịp rũ: Đã kích hoạt",
    ),
    (
        "pullbackEndedTrigger: false",
        "Điểm kết thúc nhịp rũ: Chưa kích hoạt",
    ),
    (
        "\"pullbackEndedTrigger\": true",
        "Điểm kết thúc nhịp rũ: Đã kích hoạt",
    ),
    (
        "\"pullbackEndedTrigger\": false",
        "Điểm kết thúc nhịp rũ: Chưa kích hoạt",
    ),
    ("`active123Bo = null`", "Mẫu hình 123BO: **Chưa có**"),
    ("`active123Bo: null`", "Mẫu hình 123BO: **Chưa có**"),
    ("active123Bo = null", "Mẫu hình 123BO: Chưa có"),
    ("active123Bo == null", "Mẫu hình 123BO: Chưa có"),
    ("active123Bo = None", "Mẫu hình 123BO: Chưa có"),
    ("active123Bo: null", "Mẫu hình 123BO: Chưa có"),
    ("\"active123Bo\": null", "Mẫu hình 123BO: Chưa có"),
    ("`diamondConfluence = true`", "Hợp lưu Kim cương: **Có**"),
    (
        "`diamondConfluence = false`",
        "Hợp lưu Kim cương: **Không**",
    ),
    ("`diamondConfluence == true`", "Hợp lưu Kim cương: **Có**"),
    (
        "`diamondConfluence == false`",
        "Hợp lưu Kim cương: **Không**",
    ),
    ("diamondConfluence = true", "Hợp lưu Kim cương: Có"),
    ("diamondConfluence = false", "Hợp lưu Kim cương: Không"),
    ("diamondConfluence == true", "Hợp lưu Kim cương: Có"),
    ("diamondConfluence == false", "Hợp lưu Kim cương: Không"),
    ("diamondConfluence: true", "Hợp lưu Kim cương: Có"),
    ("diamondConfluence: false", "Hợp lưu Kim cương: Không"),
    ("\"diamondConfluence\": true", "Hợp lưu Kim cương: Có"),
    ("\"diamondConfluence\": false", "Hợp lưu Kim cương: Không"),
    (
        "`beneishStatus: exempt_financial`",
        "Pháp y Beneish: **Miễn trừ nhóm Tài chính/Ngân hàng**",
    ),
    (
        "beneishStatus: exempt_financial",
        "Pháp y Beneish: Miễn trừ nhóm Tài chính/Ngân hàng",
    ),
    (
        "beneishStatus = exempt_financial",
        "Pháp y Beneish: Miễn trừ nhóm Tài chính/Ngân hàng",
    ),
    (
        "\"beneishStatus\": \"exempt_financial\"",
        "Pháp y Beneish: Miễn trừ nhóm Tài chính/Ngân hàng",
    ),
    (
        "beneishStatus: \"exempt_financial\"",
        "Pháp y Beneish: Miễn trừ nhóm Tài chính/Ngân hàng",
    ),
    (
        "beneishStatus: insufficient_data",
        "Pháp y Beneish: Chưa đủ BCTC 3 bảng",
    ),
    (
        "beneishStatus = insufficient_data",
        "Pháp y Beneish: Chưa đủ BCTC 3 bảng",
    ),
    (
        "Safe (exempt_financial)",
        "Miễn trừ nhóm Tài chính/Ngân hàng",
    ),
    (
        "Clean (exempt_financial)",
        "Miễn trừ nhóm Tài chính/Ngân hàng",
    ),
    (
        "Exempt (exempt_financial)",
        "Miễn trừ nhóm Tài chính/Ngân hàng",
    ),
    (
        "LikelyNonManipulator (exempt_financial)",
        "Miễn trừ nhóm Tài chính/Ngân hàng",
    ),
    (
        "UnlikelyManipulator (exempt_financial)",
        "Miễn trừ nhóm Tài chính/Ngân hàng",
    ),
    (
        "pricePlane: splits_vnd",
        "Mặt phẳng giá: Giá điều chỉnh chia tách (VND)",
    ),
    (
        "pricePlane = splits_vnd",
        "Mặt phẳng giá: Giá điều chỉnh chia tách (VND)",
    ),
    (
        "\"pricePlane\": \"splits_vnd\"",
        "Mặt phẳng giá: Giá điều chỉnh chia tách (VND)",
    ),
    (
        "pricePlane: \"splits_vnd\"",
        "Mặt phẳng giá: Giá điều chỉnh chia tách (VND)",
    ),
    (
        "pricePlane: unadjusted_vnd",
        "Mặt phẳng giá: Giá gốc chưa điều chỉnh (VND)",
    ),
    (
        "pricePlane = unadjusted_vnd",
        "Mặt phẳng giá: Giá gốc chưa điều chỉnh (VND)",
    ),
    ("inNoMansLand = true", "Vùng lưng chừng: Đang ở lưng chừng"),
    ("inNoMansLand: true", "Vùng lưng chừng: Đang ở lưng chừng"),
    ("inNoMansLand = false", "Vùng lưng chừng: Không"),
    ("inNoMansLand: false", "Vùng lưng chừng: Không"),
    ("falseBreakTrap = true", "Bẫy phá vỡ giả: Có cảnh báo"),
    ("falseBreakTrap: true", "Bẫy phá vỡ giả: Có cảnh báo"),
    ("falseBreakTrap = false", "Bẫy phá vỡ giả: Không"),
    ("falseBreakTrap: false", "Bẫy phá vỡ giả: Không"),
    ("lateTrendParadox = true", "Cảnh báo cuối sóng: Có"),
    ("lateTrendParadox: true", "Cảnh báo cuối sóng: Có"),
    ("lateTrendParadox = false", "Cảnh báo cuối sóng: Không"),
    ("lateTrendParadox: false", "Cảnh báo cuối sóng: Không"),
    (
        "`supplyDryupBull = true`",
        "Tiết cung cạn khối lượng: **Có**",
    ),
    (
        "`supplyDryupBull = false`",
        "Tiết cung cạn khối lượng: **Không**",
    ),
    (
        "`supplyDryupBull == true`",
        "Tiết cung cạn khối lượng: **Có**",
    ),
    (
        "`supplyDryupBull == false`",
        "Tiết cung cạn khối lượng: **Không**",
    ),
    ("supplyDryupBull = true", "Tiết cung cạn khối lượng: Có"),
    ("supplyDryupBull == true", "Tiết cung cạn khối lượng: Có"),
    ("supplyDryupBull: true", "Tiết cung cạn khối lượng: Có"),
    ("\"supplyDryupBull\": true", "Tiết cung cạn khối lượng: Có"),
    ("supplyDryupBull = false", "Tiết cung cạn khối lượng: Không"),
    (
        "supplyDryupBull == false",
        "Tiết cung cạn khối lượng: Không",
    ),
    ("supplyDryupBull: false", "Tiết cung cạn khối lượng: Không"),
    (
        "\"supplyDryupBull\": false",
        "Tiết cung cạn khối lượng: Không",
    ),
    (
        "`corporateSafe = true`",
        "An toàn doanh nghiệp: **Đạt chuẩn**",
    ),
    (
        "`corporateSafe = false`",
        "An toàn doanh nghiệp: **Cảnh báo rủi ro**",
    ),
    ("corporateSafe = true", "An toàn doanh nghiệp: Đạt chuẩn"),
    ("corporateSafe == true", "An toàn doanh nghiệp: Đạt chuẩn"),
    ("corporateSafe: true", "An toàn doanh nghiệp: Đạt chuẩn"),
    ("\"corporateSafe\": true", "An toàn doanh nghiệp: Đạt chuẩn"),
    (
        "corporateSafe = false",
        "An toàn doanh nghiệp: Cảnh báo rủi ro",
    ),
    (
        "corporateSafe == false",
        "An toàn doanh nghiệp: Cảnh báo rủi ro",
    ),
    (
        "corporateSafe: false",
        "An toàn doanh nghiệp: Cảnh báo rủi ro",
    ),
    (
        "\"corporateSafe\": false",
        "An toàn doanh nghiệp: Cảnh báo rủi ro",
    ),
    (
        "Ưu tiên Tỉa / Hạ tỷ trọng (`trim_or_exit`)",
        "Canh hạ / Thoát",
    ),
    (
        "Ưu tiên Tỉa / Hạ tỷ trọng ( trim_or_exit )",
        "Canh hạ / Thoát",
    ),
    (
        "Ưu tiên Tỉa / Hạ tỷ trọng (trim_or_exit)",
        "Canh hạ / Thoát",
    ),
    ("(`trim_or_exit`)", "(Canh hạ / Thoát)"),
    ("( trim_or_exit )", "(Canh hạ / Thoát)"),
    ("(trim_or_exit)", "(Canh hạ / Thoát)"),
    ("(`splits_vnd`)", "(Giá điều chỉnh chia tách VND)"),
    ("(splits_vnd)", "(Giá điều chỉnh chia tách VND)"),
    ("(`recommendedStopLoss`)", "(Mốc cắt lỗ khuyến nghị)"),
    ("(recommendedStopLoss)", "(Mốc cắt lỗ khuyến nghị)"),
    ("(`box20SupportLow`)", "(Đáy hộp tích lũy 20 phiên)"),
    ("(box20SupportLow)", "(Đáy hộp tích lũy 20 phiên)"),
    ("GreyTheo dõi", "Vùng xám · Theo dõi"),
    ("GreyWatch (", "Vùng xám · Theo dõi ("),
    ("ManipulationRisk (", "Vùng đỏ · Cảnh báo rủi ro ("),
    ("Safe (-", "Vùng xanh · An toàn (-"),
    ("(KemHon)", "(Kém hơn TT)"),
    ("(KhoeHon)", "(Khỏe hơn TT)"),
    ("(TotHon)", "(Khỏe hơn TT)"),
    ("(NgangBang)", "(Ngang bằng TT)"),
    ("(OnDinh)", "(Ngang bằng TT)"),
    (
        concat!("Khám danh mục ", "thật của tôi"),
        "Khám danh mục của tôi",
    ),
    (
        concat!("khám danh mục ", "thật của tôi"),
        "khám danh mục của tôi",
    ),
    (concat!("khiên danh mục ", "thật"), "khiên danh mục"),
    (concat!("Khiên danh mục ", "thật"), "Khiên danh mục"),
    (concat!("danh mục ", "thật"), "danh mục"),
    (concat!("Danh mục ", "thật"), "Danh mục"),
    (concat!("tài khoản ", "thật"), "tài khoản"),
    (concat!("Tài khoản ", "thật"), "Tài khoản"),
    (concat!("giá vốn ", "thật"), "giá vốn"),
    (concat!("Giá vốn ", "thật"), "Giá vốn"),
    (concat!("tiền mặt ", "thật"), "tiền mặt"),
    (concat!("Tiền mặt ", "thật"), "Tiền mặt"),
    (concat!("sức mua ", "thật"), "sức mua"),
    (concat!("Sức mua ", "thật"), "Sức mua"),
    (
        "actionStance: STAND_ASIDE_OR_REDUCE",
        "Khuyến nghị hành động: Đứng ngoài / Hạ tỷ trọng",
    ),
    (
        "actionStance = STAND_ASIDE_OR_REDUCE",
        "Khuyến nghị hành động: Đứng ngoài / Hạ tỷ trọng",
    ),
    ("cashBufferOk: false", "Đệm tiền mặt an toàn: Chưa đạt"),
    ("cashBufferOk = false", "Đệm tiền mặt an toàn: Chưa đạt"),
    ("cashBufferOk: true", "Đệm tiền mặt an toàn: Đạt chuẩn"),
    ("cashBufferOk = true", "Đệm tiền mặt an toàn: Đạt chuẩn"),
    ("candleLagsVnindex = true", "Cổ phiếu yếu hơn VNINDEX: Có"),
    ("candleLagsVnindex: true", "Cổ phiếu yếu hơn VNINDEX: Có"),
    (
        "candleLagsVnindex = false",
        "Cổ phiếu yếu hơn VNINDEX: Không",
    ),
    (
        "candleLagsVnindex: false",
        "Cổ phiếu yếu hơn VNINDEX: Không",
    ),
    ("lockedT2Qty = 0", "Khối lượng chờ về T+2: 0 CP"),
    ("lockedT2Qty: 0", "Khối lượng chờ về T+2: 0 CP"),
    ("guardChangeAlert = true", "Cảnh báo Đổi gác: Báo động đỏ"),
    ("guardChangeAlert: true", "Cảnh báo Đổi gác: Báo động đỏ"),
    ("guardChangeAlert = false", "Cảnh báo Đổi gác: Không"),
    ("guardChangeAlert: false", "Cảnh báo Đổi gác: Không"),
    (
        "*(advisory_only = true)*",
        "*(Kịch bản tham khảo có điều kiện)*",
    ),
    ("`advisory_only = true`", "Kịch bản tham khảo có điều kiện"),
    ("advisory_only = true", "Kịch bản tham khảo có điều kiện"),
    ("advisoryOnly = true", "Kịch bản tham khảo có điều kiện"),
    ("advisoryOnly: true", "Kịch bản tham khảo có điều kiện"),
    ("`SUMI_BLIND_LOCK=1`", "Khóa ẩn danh Thi Mù"),
    ("SUMI_BLIND_LOCK=1", "Khóa ẩn danh Thi Mù"),
];

const IDENTIFIER_TECH_LEAK_REPLACEMENTS: &[(&str, &str)] = &[
    ("pullbackEndedTrigger", "Điểm kết thúc nhịp rũ"),
    ("pullback_ended_trigger", "Điểm kết thúc nhịp rũ"),
    ("active123Bo", "Mẫu hình 123BO"),
    ("active_123bo", "Mẫu hình 123BO"),
    ("diamondConfluence", "Hợp lưu Kim cương"),
    ("diamond_confluence", "Hợp lưu Kim cương"),
    ("recommendedStopLoss", "Mốc cắt lỗ khuyến nghị"),
    ("recommended_stop_loss", "Mốc cắt lỗ khuyến nghị"),
    ("recommendedEntry", "Vùng giá vào khuyến nghị"),
    ("recommended_entry", "Vùng giá vào khuyến nghị"),
    ("recommendedTargetHvn", "Mục tiêu kháng cự HVN"),
    ("recommended_target_hvn", "Mục tiêu kháng cự HVN"),
    ("box20SupportLow", "Đáy hộp tích lũy 20 phiên"),
    ("box20_support_low", "Đáy hộp tích lũy 20 phiên"),
    ("box55ResistanceHigh", "Đỉnh hộp kháng cự 55 phiên"),
    ("box55_resistance_high", "Đỉnh hộp kháng cự 55 phiên"),
    ("waveTwoThirdsStop", "Mốc chặn lãi 2/3 sóng"),
    ("wave_two_thirds_stop", "Mốc chặn lãi 2/3 sóng"),
    ("beneishStatus", "Pháp y Beneish"),
    ("beneish_status", "Pháp y Beneish"),
    ("exempt_financial", "Miễn trừ nhóm Tài chính/Ngân hàng"),
    ("insufficient_data", "Chưa đủ BCTC 3 bảng"),
    ("splits_vnd", "Giá điều chỉnh chia tách (VND)"),
    ("unadjusted_vnd", "Giá gốc chưa điều chỉnh (VND)"),
    ("pricePlane", "Mặt phẳng giá"),
    ("price_plane", "Mặt phẳng giá"),
    ("inNoMansLand", "Vùng lưng chừng"),
    ("in_no_mans_land", "Vùng lưng chừng"),
    ("falseBreakTrap", "Bẫy phá vỡ giả"),
    ("false_break_trap", "Bẫy phá vỡ giả"),
    ("lateTrendParadox", "Cảnh báo cuối sóng"),
    ("late_trend_paradox_warning", "Cảnh báo cuối sóng"),
    ("impKeylevel", "Mốc Keylevel quan trọng"),
    ("imp_keylevel", "Mốc Keylevel quan trọng"),
    ("flipZonePrice", "Vùng Flip-Zone"),
    ("flip_zone_price", "Vùng Flip-Zone"),
    ("flipZoneTouches", "Số lần chạm Flip-Zone"),
    ("flip_zone_touches", "Số lần chạm Flip-Zone"),
    ("vp60NextHvnAbove", "Kháng cự HVN 60 phiên"),
    ("vp60_next_hvn_above", "Kháng cự HVN 60 phiên"),
    ("vp60InLvnOrOpenAir", "Vùng thoáng cản LVN 60 phiên"),
    ("vp60_in_lvn_or_open_air", "Vùng thoáng cản LVN 60 phiên"),
    ("causalRrToHvn", "Tỷ lệ R:R tới cản HVN"),
    ("causal_rr_to_hvn", "Tỷ lệ R:R tới cản HVN"),
    ("zoneCausalRr", "Tỷ lệ R:R nhân quả"),
    ("supplyDryupBull", "Tiết cung cạn khối lượng"),
    ("supply_dryup_bull", "Tiết cung cạn khối lượng"),
    ("stealthAccumulation", "Gom ngầm nền chặt"),
    ("stealth_accumulation", "Gom ngầm nền chặt"),
    ("retailFomoVeto", "Khóa FOMO nhỏ lẻ"),
    ("retail_fomo_veto", "Khóa FOMO nhỏ lẻ"),
    ("tier1FlowPass", "Đạt Bước 1 Dòng tiền"),
    ("tier1_flow_pass", "Đạt Bước 1 Dòng tiền"),
    ("tier1OverallPass", "Đạt tổng hợp Bước 1"),
    ("tier1_overall_pass", "Đạt tổng hợp Bước 1"),
    ("priorityScore", "Điểm ưu tiên dòng tiền"),
    ("priority_score", "Điểm ưu tiên dòng tiền"),
    ("rs20VsVnindexPct", "Sức mạnh tương đối RS20"),
    ("rs20_vs_vnindex_pct", "Sức mạnh tương đối RS20"),
    ("blackboxProvenance", "Nguồn tín hiệu dòng tiền"),
    ("bbProvenance", "Nguồn tín hiệu dòng tiền"),
    ("bb_provenance", "Nguồn tín hiệu dòng tiền"),
    ("sumi_native_bb_v41", "Dòng tiền Sumi BB v4.1"),
    ("qmv_real", "Hộp đen QMV Gốc"),
    ("corporateSafe", "An toàn doanh nghiệp"),
    ("corporate_safe", "An toàn doanh nghiệp"),
    ("guardChangeAlert", "Cảnh báo Đổi gác"),
    ("guard_change_alert", "Cảnh báo Đổi gác"),
    ("nineBallCeiling", "Trần giải ngân 9 Quả Bóng"),
    ("nine_ball_ceiling", "Trần giải ngân 9 Quả Bóng"),
    (
        "nineBallMaxHoldings",
        "Số mã nắm giữ tối đa theo 9 Quả Bóng",
    ),
    (
        "nine_ball_max_holdings",
        "Số mã nắm giữ tối đa theo 9 Quả Bóng",
    ),
    ("actionStance", "Khuyến nghị hành động"),
    ("action_stance", "Khuyến nghị hành động"),
    ("actionTier", "Mức ưu tiên xử lý"),
    ("action_tier", "Mức ưu tiên xử lý"),
    ("shieldStance", "Trạng thái bảo vệ vị thế"),
    ("shield_stance", "Trạng thái bảo vệ vị thế"),
    ("cashBufferOk", "Đệm tiền mặt an toàn"),
    ("cash_buffer_ok", "Đệm tiền mặt an toàn"),
    ("lockedT2Qty", "Khối lượng chờ về T+2"),
    ("locked_t2_qty", "Khối lượng chờ về T+2"),
    ("sellableQty", "Khối lượng khả dụng bán ngay"),
    ("sellable_qty", "Khối lượng khả dụng bán ngay"),
    ("candleLagsVnindex", "Cổ phiếu yếu hơn VNINDEX"),
    ("candle_lags_vnindex", "Cổ phiếu yếu hơn VNINDEX"),
    ("exceedsMaxWeightCap", "Vượt trần tỷ trọng tối đa"),
    ("exceeds_max_weight_cap", "Vượt trần tỷ trọng tối đa"),
    ("STAND_ASIDE_OR_REDUCE", "Đứng ngoài / Hạ tỷ trọng"),
    ("STAND_ASIDE", "Đứng ngoài quan sát"),
    ("DEFENSIVE_TRIM", "Chủ động tỉa giảm phòng thủ"),
    ("WAIT_AT_KEYLEVEL", "Chờ phản ứng tại vùng Keylevel"),
    ("WAIT_AT_SUPPORT", "Chờ kiểm định vùng hỗ trợ"),
    ("WAIT_LIMIT", "Đặt lệnh chờ vùng hỗ trợ"),
    ("WAIT_PULLBACK", "Chờ nhịp rũ kiểm định lại"),
    ("STRONG_TRIGGER", "Điểm kích hoạt mạnh"),
    ("BUY_TRIGGER", "Điểm kích hoạt mua"),
    ("SHORT_TRIGGER_S11", "Kích hoạt Short phái sinh (S11)"),
    ("WATCH_SHORT_S11", "Theo dõi kịch bản Short (S11)"),
    ("LONG_TRIGGER_S11", "Kích hoạt Long phái sinh (S11)"),
    ("WATCH_LONG_S11", "Theo dõi kịch bản Long (S11)"),
    ("DEFENSE_S8", "Phòng thủ chủ động S8"),
    ("DEFENSE_S2", "Phòng thủ hoảng loạn S2"),
    ("DEFENSE_S1", "Phòng thủ hỗ trợ S1"),
    ("DEFENSE_CASH", "Phòng thủ giữ tiền mặt"),
    ("ACTION_BREACH_SL", "Cảnh báo thủng mốc cắt lỗ"),
    ("ACTION_OVERWEIGHT_TRIM", "Cần tỉa bớt tỷ trọng vượt trần"),
    ("ACTION_PROFIT_LOCK", "Chốt một phần khóa lãi"),
    ("ACTION_HOLD_OR_T2_LOCKED", "Nắm giữ / Đang chờ hàng T+2 về"),
    ("ACTION_HOLD", "Tiếp tục nắm giữ theo xu hướng"),
    ("ACTION_REDUCE", "Chủ động hạ tỷ trọng"),
    ("VI_PHAM_SL_CAT_1_2", "Vi phạm cắt lỗ (ưu tiên hạ 1/2)"),
    ("VI_PHAM_CHAN_LAI", "Vi phạm mốc chặn lãi"),
    ("CANH_BAO_SAT_SL", "Cảnh báo áp sát mốc cắt lỗ"),
    ("CHOT_50_KHOA_LAI", "Chốt 50% khóa lợi nhuận"),
    ("DOI_SL_HOA_VON", "Dời cắt lỗ về hòa vốn"),
    ("GIU_THEO_SONG", "Nắm giữ theo sóng"),
    ("KET_T2_CHUA_VE", "Hàng T+2 chưa về tài khoản"),
    ("vnindex_below_sma50", "VNINDEX nằm dưới đường SMA50"),
    ("vnindex_bear_defense", "Phòng thủ khi VNINDEX suy yếu"),
    (
        "bo_cung_manipulated",
        "Cổ phiếu bo cung / thanh khoản bất thường",
    ),
    ("below_sma50_or_bear_cycle", "Giá dưới SMA50 hoặc pha giảm"),
    ("weak_flow_or_outflow", "Dòng tiền suy yếu hoặc rút ra"),
    ("retail_fomo_mpicp82", "Hưng phấn FOMO quá mức (MPICP ≥ 82)"),
    ("third_touch_weakened", "Chạm vùng giá lần 3 suy yếu"),
    (
        "three_day_exhaustion_near_hvn",
        "Kiệt sức 3 phiên sát cản HVN",
    ),
    ("causal_rr_below12", "Tỷ lệ Lợi nhuận/Rủi ro R:R dưới 1.2"),
    (
        "christmas_tree_climax",
        "Nến cao trào phân phối (Cây thông)",
    ),
    (
        "extended_stalling_high_vol",
        "Chững giá khối lượng lớn vùng đỉnh",
    ),
    ("consensus_bear_div_outflow", "Phân kỳ âm kèm dòng tiền rút"),
    (
        "broken_sma50_or_node67",
        "Gãy đường SMA50 hoặc pha phân phối",
    ),
    ("watch_m1_support", "Quan sát hỗ trợ nền M1"),
    (
        "trigger_m2_breakout_lvn",
        "Điểm mua M2 vượt vùng thoáng cản LVN",
    ),
    (
        "trigger_m3_flip_retest",
        "Điểm mua M3 kiểm định lại Flip-Zone",
    ),
    ("shakeout_stage_a", "Pha rũ bỏ giai đoạn A"),
    ("shakeout_stage_b", "Pha rũ bỏ giai đoạn B"),
    ("shakeout_stage_c", "Pha rũ bỏ giai đoạn C"),
    ("shakeout_stage_d", "Pha rũ bỏ cạn cung giai đoạn D"),
    ("shakeout_stage", "Pha rũ bỏ kiểm định cung"),
    ("hold_core_favorable", "Nắm giữ vị thế cốt lõi thuận lợi"),
    ("hold_core_watch", "Nắm giữ cốt lõi · Theo dõi sát"),
    ("hold_core_trim", "Nắm giữ cốt lõi · Tỉa bớt"),
    ("hold_core", "Nắm giữ vị thế cốt lõi"),
    ("portfolio_fit_gate", "Cổng phù hợp cấu trúc danh mục"),
    ("TienKhoe", "Tiền khỏe"),
    ("TienDuyTri", "Tiền duy trì"),
    ("TienBaoHoa", "Tiền bão hòa"),
    ("TienYeu", "Tiền yếu"),
    ("buySignal", "Tín hiệu điểm mua"),
    ("buy_signal", "Tín hiệu điểm mua"),
    ("exitSignal", "Tín hiệu cảnh báo thoát"),
    ("exit_signal", "Tín hiệu cảnh báo thoát"),
    ("vetoReason", "Lý do khóa lệnh"),
    ("veto_reason", "Lý do khóa lệnh"),
    ("advisoryOnly", "Kịch bản tham khảo"),
    ("trim_or_exit", "Canh hạ / Thoát"),
    ("buy_on_pullback", "Canh mua nhịp rũ"),
    ("second_touch_buy", "Canh mua nhịp rũ"),
    ("rebalance_t0_buy", "Canh mua nhịp rũ"),
    ("stand_aside", "Đứng ngoài"),
    ("GreyWatch", "Vùng xám · Theo dõi"),
    ("EXTREME_PANIC_WASHOUT", "Rũ bỏ hoảng loạn tột độ"),
    ("HEALTHY_ACCUMULATION", "Tích lũy & Hồi phục lành mạnh"),
    ("BROAD_EXPANSION", "Lan tỏa đồng thuận sóng tăng"),
    ("OVERHEATED_SATURATION", "Bão hòa quá nhiệt"),
    ("POST_DISTRIBUTION_BULL_TRAP", "Bẫy phân phối đỉnh"),
    ("BEARISH_CONTRACTION", "Thu hẹp suy yếu"),
    ("KemHon", "Kém hơn TT"),
    ("KhoeHon", "Khỏe hơn TT"),
    ("TotHon", "Khỏe hơn TT"),
    ("NgangBang", "Ngang bằng TT"),
    ("OnDinh", "Ngang bằng TT"),
    ("BLIND_MASKED", "Khóa ẩn danh Thi Mù"),
];

fn replace_word_bounded_identifier(haystack: &str, needle: &str, replacement: &str) -> String {
    if !haystack.contains(needle) {
        return haystack.to_owned();
    }
    let is_ident_byte = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let bytes = haystack.as_bytes();
    let nlen = needle.len();
    let mut out = String::with_capacity(haystack.len() + 32);
    let mut cursor = 0usize;
    while let Some(rel) = haystack[cursor..].find(needle) {
        let start = cursor + rel;
        let end = start + nlen;
        let prev_ok = start == 0 || !is_ident_byte(bytes[start - 1]);
        let next_ok = end == bytes.len() || !is_ident_byte(bytes[end]);
        if prev_ok && next_ok {
            let wrapped_in_backticks =
                start > 0 && end < bytes.len() && bytes[start - 1] == b'`' && bytes[end] == b'`';
            if wrapped_in_backticks {
                out.push_str(&haystack[cursor..start - 1]);
                out.push_str(replacement);
                cursor = end + 1;
            } else {
                out.push_str(&haystack[cursor..start]);
                out.push_str(replacement);
                cursor = end;
            }
        } else {
            out.push_str(&haystack[cursor..end]);
            cursor = end;
        }
    }
    out.push_str(&haystack[cursor..]);
    out
}

fn is_gfm_separator_cell(cell: &str) -> bool {
    let t = cell.trim();
    if t.is_empty() {
        return false;
    }
    let core = t.trim_start_matches(':').trim_end_matches(':');
    core.len() >= 3 && core.bytes().all(|b| b == b'-')
}

fn split_pipe_row_cells(line: &str) -> Vec<String> {
    let trimmed = line.trim();
    let inner = trimmed
        .strip_prefix('|')
        .unwrap_or(trimmed)
        .strip_suffix('|')
        .unwrap_or(trimmed.strip_prefix('|').unwrap_or(trimmed));
    inner.split('|').map(|c| c.trim().to_owned()).collect()
}

/// Ensures every Markdown pipe table outside fenced code blocks conforms strictly to GitHub-Flavored
/// Markdown (`| Cột | Giá trị |` + `| --- | --- |` divider row + blank line before table header +
/// uniform column count across all rows).
#[must_use]
pub fn normalize_gfm_markdown_tables(raw: &str) -> String {
    if !raw.contains('|') {
        return raw.to_owned();
    }
    let lines: Vec<&str> = raw.lines().collect();
    let mut out_lines: Vec<String> = Vec::with_capacity(lines.len() + 4);
    let mut in_fence = false;
    let mut idx = 0usize;

    let looks_like_table_row = |line: &str| -> bool {
        let t = line.trim();
        if t.is_empty()
            || t.starts_with("```")
            || t.starts_with('>')
            || t.starts_with('#')
            || t.starts_with("- ")
            || t.starts_with("* ")
        {
            return false;
        }
        (t.starts_with('|') && t.matches('|').count() >= 2)
            || (t.matches('|').count() >= 2 && t.ends_with('|'))
    };

    while idx < lines.len() {
        let line = lines[idx];
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            out_lines.push(line.to_owned());
            idx += 1;
            continue;
        }
        if !in_fence && looks_like_table_row(line) {
            let start = idx;
            while idx < lines.len()
                && !lines[idx].trim().starts_with("```")
                && looks_like_table_row(lines[idx])
            {
                idx += 1;
            }
            let block = &lines[start..idx];
            if block.len() >= 2 {
                if out_lines.last().is_some_and(|prev| !prev.trim().is_empty()) {
                    out_lines.push(String::new());
                }
                let parsed_rows: Vec<Vec<String>> =
                    block.iter().map(|l| split_pipe_row_cells(l)).collect();
                let col_count = parsed_rows.first().map_or(2, |r| r.len().max(2));
                let has_sep_second = parsed_rows
                    .get(1)
                    .is_some_and(|r| !r.is_empty() && r.iter().all(|c| is_gfm_separator_cell(c)));

                let format_row = |cells: &[String], is_sep: bool| -> String {
                    let mut normalized: Vec<String> = Vec::with_capacity(col_count);
                    for c_i in 0..col_count {
                        if is_sep {
                            let align = cells.get(c_i).map(String::as_str).unwrap_or("---").trim();
                            if is_gfm_separator_cell(align) {
                                normalized.push(align.to_owned());
                            } else {
                                normalized.push("---".to_owned());
                            }
                        } else {
                            let val = cells.get(c_i).map_or("", String::as_str).trim();
                            normalized.push(val.to_owned());
                        }
                    }
                    format!("| {} |", normalized.join(" | "))
                };

                out_lines.push(format_row(&parsed_rows[0], false));
                if has_sep_second {
                    out_lines.push(format_row(&parsed_rows[1], true));
                    for row in parsed_rows.iter().skip(2) {
                        if !row.iter().all(|c| is_gfm_separator_cell(c)) {
                            out_lines.push(format_row(row, false));
                        }
                    }
                } else {
                    let sep_cells = vec!["---".to_owned(); col_count];
                    out_lines.push(format_row(&sep_cells, true));
                    for row in parsed_rows.iter().skip(1) {
                        out_lines.push(format_row(row, false));
                    }
                }
                continue;
            }
            for &raw_row in block {
                out_lines.push(raw_row.to_owned());
            }
            continue;
        }
        out_lines.push(line.to_owned());
        idx += 1;
    }

    let mut joined = out_lines.join("\n");
    if raw.ends_with('\n') && !joined.ends_with('\n') {
        joined.push('\n');
    }
    joined
}

/// Scrubs internal Rust/TypeScript camelCase & snake_case field names (`pullbackEndedTrigger`,
/// `active123Bo`, `diamondConfluence`, `recommendedStopLoss`, `box20SupportLow`, `beneishStatus`,
/// `exempt_financial`, `splits_vnd`, etc.) from user-facing `Sumi AI` Markdown replies, replacing
/// them with natural Vietnamese trader terminology and normalizing GFM tables (`[P0-05]`).
#[must_use]
pub fn sanitize_companion_reply_markdown(raw: &str) -> String {
    let mut s = raw.to_owned();
    for &(needle, rep) in COMPOUND_TECH_LEAK_REPLACEMENTS {
        if s.contains(needle) {
            s = s.replace(needle, rep);
        }
    }
    for &(ident, rep) in IDENTIFIER_TECH_LEAK_REPLACEMENTS {
        if s.contains(ident) {
            s = replace_word_bounded_identifier(&s, ident, rep);
        }
    }
    normalize_gfm_markdown_tables(&s)
}

fn build_offline_symbol_technical_table_markdown(
    store: &SqliteMarketStore,
    canonical_ticker: &str,
) -> Option<String> {
    let sym = sumi_data::types::SymbolKey::parse(canonical_ticker).ok()?;
    let is_t0 = sym.symbol.contains("VN30F") || sym.symbol.contains("VN100F");
    let series_key = sumi_data::types::SeriesKey::new(
        &sym,
        sumi_data::types::Interval::D1,
        sumi_data::types::Adjustment::Splits,
    );
    let page = store
        .query_bars(&series_key, sumi_data::types::BarQueryMode::Init, 420)
        .ok()?;
    if page.bars.len() < 35 {
        return None;
    }
    let candles: Vec<sumi_core::model::Candle> = page
        .bars
        .into_iter()
        .map(|b| b.to_core_candle(sumi_data::types::Interval::D1))
        .collect();
    let limit_pct = match sym.exchange.as_str() {
        "HNX" => 0.10,
        "UPCOM" => 0.15,
        _ => 0.07,
    };
    let diag = sumi_core::fox_dna::evaluate_qmv_pa_unified_diagnosis_for_symbol(
        Some(sym.symbol.as_str()),
        &candles,
        None,
        None,
        limit_pct,
        None,
        is_t0,
    )?;

    let beneish_vi = if is_t0 {
        "Phái sinh chỉ số (Không áp dụng BCTC)".to_owned()
    } else {
        match sumi_yumeko_bridge::evaluate_market_store_corporate_safety(store, &sym.symbol, None) {
            Ok(aud) if aud.forensic_tier == "exempt_financial" => {
                "Miễn trừ nhóm Tài chính/Ngân hàng".to_owned()
            }
            Ok(aud) if !aud.data_available || aud.forensic_tier == "insufficient_data" => {
                "Chưa đủ BCTC 3 bảng".to_owned()
            }
            Ok(aud) => match aud.beneish.m_score {
                Some(m) if m > -1.78 => format!("Cảnh báo rủi ro ({m:.2})"),
                Some(m) => format!("Đạt chuẩn an toàn ({m:.2})"),
                None => "Đạt chuẩn an toàn".to_owned(),
            },
            Err(_) => "Chưa đủ BCTC 3 bảng".to_owned(),
        }
    };

    let pullback_vi = if diag.pa_medio.pullback_ended_trigger {
        "Đã kích hoạt"
    } else {
        "Chưa kích hoạt"
    };
    let diamond_vi = if diag.pa_medio.diamond_confluence {
        "Có (Đỉnh cũ trùng Fibo 0.5–0.618)"
    } else {
        "Không"
    };
    let bo123_vi = match diag.pa_nukida.active_123bo {
        Some(bo) => format!(
            "Đang có (Đường chạm {:.0}đ · Cắt lỗ {:.0}đ)",
            bo.touch_line, bo.stop_loss
        ),
        None => "Chưa có".to_owned(),
    };
    let sig_opt = diag.sumi_v4_signature.as_ref();
    let buy_sig_vi = sig_opt.map_or("Đang quan sát cấu trúc", |s| {
        s.buy_signal.label_with_qmv_equiv_vi()
    });
    let box20_vi = sig_opt
        .and_then(|s| s.box20_support_low)
        .filter(|&v| v > 0.0)
        .map_or_else(|| "Đang kiến tạo nền".to_owned(), |v| format!("{v:.0}đ"));
    let rec_sl_vi = sig_opt
        .and_then(|s| s.recommended_stop_loss)
        .or(diag.pa_medio.imp_keylevel)
        .filter(|&v| v > 0.0)
        .map_or_else(
            || format!("{:.0}đ (ước tính -6%)", diag.last_close * 0.94),
            |v| format!("{v:.0}đ"),
        );

    Some(format!(
        "#### 📊 Bảng Chẩn Đoán Kỹ Thuật & Pháp Y (`{}` · Mặt phẳng giá: Giá điều chỉnh chia tách (VND))\n\n\
         | Chỉ tiêu phân tích | Trạng thái |\n\
         | --- | --- |\n\
         | Giá đóng cửa gần nhất | **{:.0}đ** |\n\
         | Tín hiệu điểm mua Sumi v4 | {} |\n\
         | Đáy hộp tích lũy 20 phiên | {} |\n\
         | Mốc cắt lỗ khuyến nghị | **{}** |\n\
         | Điểm kết thúc nhịp rũ | {} |\n\
         | Hợp lưu Kim cương | {} |\n\
         | Mẫu hình 123BO | {} |\n\
         | Pháp y Beneish | {} |\n",
        sym.ticker(),
        diag.last_close,
        escape_gfm_table_cell(buy_sig_vi),
        box20_vi,
        rec_sl_vi,
        pullback_vi,
        diamond_vi,
        escape_gfm_table_cell(&bo123_vi),
        escape_gfm_table_cell(&beneish_vi),
    ))
}

/// Offline `Sumi AI` response synthesizer (`[DEFECT-2]` + `[P0-05]`):
/// - Sub-15ms pure-memory guide path for `OnboardingAndGuide` prompts;
/// - Full trader-Vietnamese offline analysis (with clean GFM Markdown tables and `0%` leaked
///   camelCase/snake_case code identifiers) for symbol (`@FPT`), portfolio, forensics, and routine turns.
pub fn build_offline_companion_response(
    memory: &SumiAgentMemoryStore,
    user_prompt: &str,
    session_key: Option<&str>,
) -> MemoryResult<RoutedCompanionOutcome> {
    let intent = classify_companion_intent(user_prompt);
    if intent == CompanionIntentKind::OnboardingAndGuide {
        return memory.synthesize_fast_onboarding_guide_turn(session_key, user_prompt);
    }

    let sibling_mkt_store = memory
        .brain_dir()
        .parent()
        .map(|parent| parent.join("sumi_market.db"))
        .filter(|p| p.is_file())
        .and_then(|p| SqliteMarketStore::open_readonly(&p).ok());

    let raw_sym = extract_mentioned_vn_symbol(user_prompt, "HOSE:VNINDEX");
    let target_sym = if !raw_sym.contains(':') && !raw_sym.trim().is_empty() {
        sumi_data::personal_gateway::resolve_and_stitch_migrated_vn_symbol(
            &raw_sym,
            sibling_mkt_store.as_ref(),
        )
        .to_string()
    } else {
        raw_sym
    };

    let now_ms = chrono::Utc::now().timestamp_millis();
    let mut routed = memory.route_companion_turn_for_session(
        session_key,
        user_prompt,
        &target_sym,
        "2/3",
        false,
        sibling_mkt_store.as_ref(),
        None,
        None,
        now_ms,
        false,
        true,
    )?;

    if routed.intent == CompanionIntentKind::PreTradeSymbolCheck
        && let Some(ref st) = sibling_mkt_store
        && let Some(tech_table) = build_offline_symbol_technical_table_markdown(st, &target_sym)
    {
        routed.offline_reply_markdown = format!(
            "{}\n\n---\n\n{}",
            routed.offline_reply_markdown.trim_end(),
            tech_table
        );
    }
    routed.offline_reply_markdown =
        sanitize_companion_reply_markdown(&routed.offline_reply_markdown);
    Ok(routed)
}

/// Strips internal FTS5 highlight sentinels (`\u{0001}` / `\u{0002}`) while preserving genuine
/// Markdown UI brackets (`[⤢]`, `[Khóa M03]`, `[Mẫu v4 ▾]`, `[Trần/Sàn]`) and balancing any
/// inline code `` ` `` or bold `**` spans truncated at the FTS5 `28`-token snippet boundary.
#[must_use]
pub fn clean_fts_snippet_for_markdown(raw: &str) -> String {
    let mut s = String::with_capacity(raw.len() + 4);
    let mut prev_space = false;
    for ch in raw.chars() {
        if ch == '\u{0001}' || ch == '\u{0002}' {
            continue;
        }
        if ch.is_whitespace() {
            if !prev_space && !s.is_empty() {
                s.push(' ');
                prev_space = true;
            }
        } else {
            s.push(ch);
            prev_space = false;
        }
    }
    if s.ends_with(' ') {
        s.pop();
    }

    // Defensive guard against any pre-v4.6.2 cached YAML frontmatter fragment (`triggers: [...]`)
    if let Some(trig_idx) = s.find("triggers: [") {
        if let Some(close_idx) = s[trig_idx..].find(']') {
            let after = s[trig_idx + close_idx + 1..].trim_start();
            s = format!(
                "{}{}",
                s[..trig_idx].trim_end(),
                if after.is_empty() {
                    String::new()
                } else {
                    format!(" {after}")
                }
            );
        } else {
            s.truncate(trig_idx);
            s = s.trim_end().to_owned();
        }
    }

    let starts_ellipsis = s.starts_with('…') || s.starts_with("...");

    // Step 1: Independent head check — repair an orphan CLOSING backtick right after leading `… `
    // (including ``… Gác Cổng`**,`` where `next_ch == Some('*')`!) even when both head AND tail truncated mid-code!
    if starts_ellipsis && let Some(first_bt) = s.find('`') {
        let prev_ch = s[..first_bt].chars().next_back();
        let next_ch = s[first_bt + 1..].chars().next();
        let first_is_orphan_close = prev_ch.is_some_and(|c| {
            !c.is_whitespace() && !matches!(c, '*' | '(' | '[' | '"' | '“' | '\'' | '-')
        }) && next_ch.is_none_or(|c| {
            c.is_whitespace()
                || matches!(c, '*' | ',' | '.' | ':' | ';' | ')' | ']' | '!' | '?' | '…')
        });
        if first_is_orphan_close {
            if let Some(after_lead) = s.strip_prefix("… ") {
                s = format!("… `{after_lead}");
            } else if let Some(after_lead) = s.strip_prefix("... ") {
                s = format!("... `{after_lead}");
            } else {
                s.insert(0, '`');
            }
        }
    }

    // Step 2: After any head repair, an odd backtick count guarantees an unclosed OPENING backtick near the tail.
    if s.bytes().filter(|&b| b == b'`').count() % 2 == 1 {
        if let Some(before_tail) = s.strip_suffix(" …") {
            s = format!("{before_tail}` …");
        } else if let Some(before_tail) = s.strip_suffix(" ...") {
            s = format!("{before_tail}` ...");
        } else {
            s.push('`');
        }
    }

    fn collect_bold_positions_outside_code(text: &str) -> Vec<usize> {
        let mut out = Vec::new();
        let b = text.as_bytes();
        let mut idx = 0;
        let mut in_code = false;
        while idx < b.len() {
            if b[idx] == b'`' {
                in_code = !in_code;
                idx += 1;
                continue;
            }
            if !in_code && idx + 1 < b.len() && b[idx] == b'*' && b[idx + 1] == b'*' {
                out.push(idx);
                idx += 2;
                continue;
            }
            idx += 1;
        }
        out
    }

    // Step 3: Independent head check for orphan CLOSING `**` outside inline code (`… `Gác Cổng`**, ...`).
    let bold_positions = collect_bold_positions_outside_code(&s);
    if starts_ellipsis && let Some(&first_b) = bold_positions.first() {
        let prev_ch = s[..first_b].chars().next_back();
        let next_ch = s[first_b + 2..].chars().next();
        let first_bold_is_orphan_close = prev_ch
            .is_some_and(|c| !c.is_whitespace() && !matches!(c, '(' | '[' | '"' | '“' | '-'))
            && next_ch.is_none_or(|c| {
                c.is_whitespace()
                    || matches!(c, ',' | '.' | ':' | ';' | ')' | ']' | '!' | '?' | '…')
            });
        if first_bold_is_orphan_close {
            if let Some(after_lead) = s.strip_prefix("… ") {
                s = format!("… **{after_lead}");
            } else if let Some(after_lead) = s.strip_prefix("... ") {
                s = format!("... **{after_lead}");
            } else {
                s.insert_str(0, "**");
            }
        }
    }

    // Step 4: After any head bold repair, close any trailing unclosed OPENING `**` outside inline code.
    if collect_bold_positions_outside_code(&s).len() % 2 == 1 {
        if let Some(before_tail) = s.strip_suffix(" …") {
            s = format!("{before_tail}** …");
        } else if let Some(before_tail) = s.strip_suffix(" ...") {
            s = format!("{before_tail}** ...");
        } else {
            s.push_str("**");
        }
    }

    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persistent_companion_chat_survives_symbol_switches_and_store_reopen() {
        let tmp = tempfile::tempdir().unwrap();
        {
            let store = SumiAgentMemoryStore::open(tmp.path(), None).unwrap();
            store
                .append_companion_chat_message(&CompanionChatMessageDto {
                    message_id: "m1".to_owned(),
                    session_key: COMPANION_DAILY_SESSION_KEY.to_owned(),
                    role: "user".to_owned(),
                    symbol_context: Some("HOSE:FPT".to_owned()),
                    trading_date: "2026-12-04".to_owned(),
                    content_markdown: "Hôm nay tôi nên bắt đầu từ đâu?".to_owned(),
                    engine_source: "user".to_owned(),
                    intent_code: Some("onboarding_and_guide".to_owned()),
                    action_chips: Vec::new(),
                    agent_action_chips: Vec::new(),
                    referenced_skills: Vec::new(),
                    created_at_ms: 1_000,
                })
                .unwrap();
            store
                .append_companion_chat_message(&CompanionChatMessageDto {
                    message_id: "m2".to_owned(),
                    session_key: COMPANION_DAILY_SESSION_KEY.to_owned(),
                    role: "assistant".to_owned(),
                    symbol_context: Some("HOSE:SSI".to_owned()),
                    trading_date: "2026-12-05".to_owned(),
                    content_markdown: "Chào bạn! Quy trình 15 phút mỗi ngày gồm 3 bước sáng 08:40."
                        .to_owned(),
                    engine_source: "rust_deterministic_offline".to_owned(),
                    intent_code: Some("onboarding_and_guide".to_owned()),
                    action_chips: vec![CompanionActionChipDto {
                        chip_id: "c1".to_owned(),
                        label: "📖 Mở Cẩm Nang (F1)".to_owned(),
                        action_kind: "open_guide_f1".to_owned(),
                        target: Some("guide_01".to_owned()),
                    }],
                    agent_action_chips: Vec::new(),
                    referenced_skills: vec!["sumi-app-onboarding-mentor".to_owned()],
                    created_at_ms: 2_000,
                })
                .unwrap();
        }

        // Re-open store from disk (simulating full Sumi.app restart)
        let reopened = SumiAgentMemoryStore::open(tmp.path(), None).unwrap();
        let history = reopened
            .list_companion_chat_messages(Some(COMPANION_DAILY_SESSION_KEY), 50)
            .unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].symbol_context.as_deref(), Some("HOSE:FPT"));
        assert_eq!(history[1].symbol_context.as_deref(), Some("HOSE:SSI"));
        assert_eq!(history[1].action_chips.len(), 1);
    }

    #[test]
    fn intent_router_handles_onboarding_reminder_and_pretrade_offline_with_action_chips() {
        let tmp = tempfile::tempdir().unwrap();
        let store = SumiAgentMemoryStore::open(tmp.path(), None).unwrap();

        // 1. Onboarding query
        let guide_out = store
            .route_companion_turn(
                "App nhiều nút rối mắt quá, tôi nên bắt đầu từ đâu?",
                "HOSE:FPT",
                "2/3",
                false,
                None,
                None,
                None,
                1_765_000_000_000,
                false,
                false,
            )
            .unwrap();
        assert_eq!(guide_out.intent, CompanionIntentKind::OnboardingAndGuide);
        assert!(!guide_out.action_chips.is_empty());
        assert!(guide_out.offline_reply_markdown.contains("F1"));

        // 2. Natural-language reminder query
        let rem_out = store
            .route_companion_turn(
                "Nhắc tôi chiều thứ Năm 15:15 kiểm tra lại mã FPT sau khi hàng T+2 về",
                "HOSE:FPT",
                "2/3",
                false,
                None,
                None,
                None,
                1_765_000_000_000,
                false,
                false,
            )
            .unwrap();
        assert_eq!(rem_out.intent, CompanionIntentKind::RoutineAndReminder);
        assert!(rem_out.offline_reply_markdown.contains("FPT"));
        assert_eq!(
            store
                .list_companion_reminders(Some("pending"), 10)
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn intent_classifier_and_ticker_extractor_handle_m06_m10_alphanumeric_and_lowercase_tickers() {
        assert_eq!(
            classify_companion_intent("Tại sao tôi hay dính lỗi M09 all-in một mã?"),
            CompanionIntentKind::MistakeForensics2021_2026
        );
        assert_eq!(
            classify_companion_intent("Thống kê tật cưa chân bàn M03 và M10 của tôi"),
            CompanionIntentKind::MistakeForensics2021_2026
        );

        assert_eq!(
            extract_mentioned_vn_symbol("Tôi định mua PC1 hôm nay được không?", "HOSE:FPT"),
            "PC1"
        );
        assert_eq!(
            extract_mentioned_vn_symbol("Xem giúp tôi NT2 chiều nay", "HOSE:FPT"),
            "NT2"
        );
        assert_eq!(
            extract_mentioned_vn_symbol("Tôi định mua hpg hôm nay ổn không?", "HOSE:FPT"),
            "HPG"
        );
        assert_eq!(
            extract_mentioned_vn_symbol("Xem mã vnd có giữ được không?", "HOSE:FPT"),
            "VND"
        );
        assert_eq!(
            extract_mentioned_vn_symbol("Quỹ e1vfvn30 đang tích lũy thế nào?", "HOSE:FPT"),
            "E1VFVN30"
        );
        // Must NOT false-positive on mistake/playbook codes or Vietnamese prose!
        assert_eq!(
            extract_mentioned_vn_symbol("Hôm nay mua vào lúc nào để tránh M02 và S10?", "HOSE:FPT"),
            "HOSE:FPT"
        );
    }

    #[test]
    fn pit_forensics_blocks_future_contributions_leak_and_dividend_503_preserves_cache() {
        use sumi_data::personal_gateway::{
            AdvisorProfileSyncDto, FullPersonalGatewayBundle, RealBrokerDividendRecord,
            RealBrokerTransactionRecord, RealInstrumentKind, RealPortfolioWorkspaceSnapshotDto,
            RealSymbolContributionRowDto,
        };

        let tmp = tempfile::tempdir().unwrap();
        let mem = SumiAgentMemoryStore::open(tmp.path(), None).unwrap();

        let mk_ws = |rev: &str| RealPortfolioWorkspaceSnapshotDto {
            workspace_revision: rev.to_owned(),
            as_of: "2026-12-06".to_owned(),
            nav_vnd: 1_200_000_000.0,
            cash_vnd: 500_000_000.0,
            market_value_vnd: 700_000_000.0,
            opening_date: Some("2021-01-01".to_owned()),
            opening_cash_vnd: Some(500_000_000.0),
            performance_start: Some("2021-01-02".to_owned()),
            period_start: Some("2021-01-01".to_owned()),
            opening_positions: Vec::new(),
            holdings: Vec::new(),
            annual_table: Vec::new(),
            // Cumulative 2021..2026 contribution on FPT is +70M (-10M in 2022 + +80M in 2025)
            contributions: vec![RealSymbolContributionRowDto {
                symbol: "FPT".to_owned(),
                pnl_vnd: Some(70_000_000.0),
                realized_pnl_vnd: Some(70_000_000.0),
                unrealized_pnl_delta_vnd: Some(0.0),
                cash_dividends_vnd: Some(0.0),
                broker_costs_vnd: Some(0.0),
                trade_fees_vnd: Some(0.0),
                trade_pit_vnd: Some(0.0),
                net_buy_vnd: None,
                net_sell_vnd: None,
            }],
            advisor_profile: AdvisorProfileSyncDto::default(),
            synced_at_ms: 1_765_000_000_000,
            borrowed_from_yumeko: true,
        };

        let txs = vec![
            RealBrokerTransactionRecord {
                tx_uid: "fpt_2022_b".to_owned(),
                upstream_id: Some(1),
                trade_date: "2022-04-10".to_owned(),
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
                synced_at_ms: 1_000,
            },
            RealBrokerTransactionRecord {
                tx_uid: "fpt_2022_s".to_owned(),
                upstream_id: Some(2),
                trade_date: "2022-05-12".to_owned(),
                symbol: "FPT".to_owned(),
                canonical_ticker: "HOSE:FPT".to_owned(),
                instrument_kind: RealInstrumentKind::Equity,
                order_side: "SELL".to_owned(),
                quantity: 1_000.0,
                price_vnd: 90_000.0, // -10M VND loss in 2022
                gross_amount_vnd: 90_000_000.0,
                fee_vnd: 0.0,
                tax_pit_vnd: 0.0,
                external_value_vnd: None,
                synced_at_ms: 1_000,
            },
            RealBrokerTransactionRecord {
                tx_uid: "fpt_2025_b".to_owned(),
                upstream_id: Some(3),
                trade_date: "2025-02-10".to_owned(),
                symbol: "FPT".to_owned(),
                canonical_ticker: "HOSE:FPT".to_owned(),
                instrument_kind: RealInstrumentKind::Equity,
                order_side: "BUY".to_owned(),
                quantity: 2_000.0,
                price_vnd: 110_000.0,
                gross_amount_vnd: 220_000_000.0,
                fee_vnd: 0.0,
                tax_pit_vnd: 0.0,
                external_value_vnd: None,
                synced_at_ms: 1_000,
            },
            RealBrokerTransactionRecord {
                tx_uid: "fpt_2025_s".to_owned(),
                upstream_id: Some(4),
                trade_date: "2025-07-15".to_owned(),
                symbol: "FPT".to_owned(),
                canonical_ticker: "HOSE:FPT".to_owned(),
                instrument_kind: RealInstrumentKind::Equity,
                order_side: "SELL".to_owned(),
                quantity: 2_000.0,
                price_vnd: 150_000.0, // +80M VND gain in 2025
                gross_amount_vnd: 300_000_000.0,
                fee_vnd: 0.0,
                tax_pit_vnd: 0.0,
                external_value_vnd: None,
                synced_at_ms: 1_000,
            },
        ];

        let bundle1 = FullPersonalGatewayBundle {
            workspace: mk_ws("rev_1"),
            transactions: txs.clone(),
            dividends: vec![RealBrokerDividendRecord {
                div_uid: "div_fpt_2023".to_owned(),
                upstream_id: Some(10),
                ex_or_pay_date: "2023-06-01".to_owned(),
                symbol: "FPT".to_owned(),
                stock_shares: 0,
                cash_vnd: 2_000_000.0,
                synced_at_ms: 1_000,
            }],
            dividends_fetched_ok: true,
            full_resync_performed: true,
            pages_fetched: 1,
            backfilled_symbols: Vec::new(),
        };
        let s1 = mem.persist_personal_gateway_bundle(&bundle1).unwrap();
        assert_eq!(s1.total_dividends_stored, 1);

        // PIT check at 2023-12-31: 2025's +80M gain MUST NOT leak into 2022's -10M campaign!
        let pit_2023 = mem
            .compute_personal_forensics(None, None, "2023-12-31", false)
            .unwrap();
        assert_eq!(pit_2023.campaigns.len(), 1);
        assert!(
            (pit_2023.campaigns[0].realized_net_pnl_vnd - (-10_000_000.0)).abs() < 1.0,
            "PIT <= 2023-12-31 leaked future 2025 contribution! Got {}",
            pit_2023.campaigns[0].realized_net_pnl_vnd
        );

        // Simulate full_resync where `/dividends` had a transient HTTP 503 (`dividends_fetched_ok = false`):
        // cached dividends MUST be preserved!
        let bundle_503 = FullPersonalGatewayBundle {
            workspace: mk_ws("rev_2"),
            transactions: txs,
            dividends: Vec::new(),
            dividends_fetched_ok: false,
            full_resync_performed: true,
            pages_fetched: 1,
            backfilled_symbols: Vec::new(),
        };
        let s2 = mem.persist_personal_gateway_bundle(&bundle_503).unwrap();
        assert_eq!(
            s2.total_dividends_stored, 1,
            "Transient /dividends failure must NOT wipe cached dividends during full_resync!"
        );

        // Verify `route_companion_turn` honors `as_of_override: Some("2023-12-31")` (`PIT <= as_of`)
        // instead of unconditionally using `now_utc_ms` (`2026-12-06`)!
        let routed_pit_2023 = mem
            .route_companion_turn(
                "Chỉ tôi lỗi hay mắc nhất 2021–2026",
                "HOSE:FPT",
                "2/3",
                false,
                None,
                None,
                Some("2023-12-31"),
                1_765_000_000_000,
                false,
                false,
            )
            .unwrap();
        assert!(
            routed_pit_2023
                .offline_reply_markdown
                .contains("PIT <= 2023-12-31"),
            "Expected PIT <= 2023-12-31 in reply: {}",
            routed_pit_2023.offline_reply_markdown
        );
        assert!(
            routed_pit_2023
                .injected_context_xml
                .contains("\"totalClosedCampaigns\":1")
                || routed_pit_2023
                    .injected_context_xml
                    .contains("\"closedCampaignsCount\":1"),
            "Expected only 1 closed campaign up to 2023-12-31: {}",
            routed_pit_2023.injected_context_xml
        );
    }

    #[test]
    fn online_acp_reminder_turn_is_idempotent_against_duplicate_mcp_add_reminder() {
        let tmp = tempfile::tempdir().unwrap();
        let store = SumiAgentMemoryStore::open(tmp.path(), None).unwrap();
        let now_ms = 1_765_000_000_000i64;

        // Step 1: `agent_chat_turn_cmd` runs `route_companion_turn(..., readonly = false)`
        let out = store
            .route_companion_turn(
                "Nhắc tôi chiều thứ Năm 15:15 kiểm tra lại mã FPT sau khi hàng T+2 về",
                "HOSE:FPT",
                "2/3",
                false,
                None,
                None,
                None,
                now_ms,
                false,
                false,
            )
            .unwrap();
        assert_eq!(out.intent, CompanionIntentKind::RoutineAndReminder);
        let after_first = store.list_companion_reminders(Some("pending"), 10).unwrap();
        assert_eq!(after_first.len(), 1);
        let first_rem = &after_first[0];

        // Step 2: Online `agy acp` also invokes MCP `sumi_routine_and_checklist(action = "add_reminder")`
        // with a cleaned title and explicit `when_ict` + `symbol` 2 seconds later — MUST NOT insert a duplicate!
        let second_rem = store
            .parse_and_schedule_natural_reminder(
                "Kiểm tra lại mã FPT sau khi hàng T+2 về",
                Some("HOSE:FPT"),
                Some(&first_rem.scheduled_at_ict),
                now_ms + 2_000,
            )
            .unwrap();
        assert_eq!(second_rem.reminder_id, first_rem.reminder_id);
        let after_second = store.list_companion_reminders(Some("pending"), 10).unwrap();
        assert_eq!(
            after_second.len(),
            1,
            "Duplicate reminder row inserted on online ACP turn!"
        );

        // Step 3: Exact repeat call is also idempotent even minutes later
        let third_rem = store
            .parse_and_schedule_natural_reminder(
                "Nhắc tôi chiều thứ Năm 15:15 kiểm tra lại mã FPT sau khi hàng T+2 về",
                None,
                None,
                now_ms + 180_000,
            )
            .unwrap();
        assert_eq!(third_rem.reminder_id, first_rem.reminder_id);
        assert_eq!(
            store
                .list_companion_reminders(Some("pending"), 10)
                .unwrap()
                .len(),
            1
        );

        // Step 4: A genuinely different reminder (e.g. for `SSI`) at the same time IS preserved
        let distinct_ssi = store
            .parse_and_schedule_natural_reminder(
                "Chiều thứ Năm 15:15 nhắc tôi hạ 1/2 mã SSI nếu thủng 26",
                None,
                None,
                now_ms + 3_000,
            )
            .unwrap();
        assert_ne!(distinct_ssi.reminder_id, first_rem.reminder_id);
        assert_eq!(
            store
                .list_companion_reminders(Some("pending"), 10)
                .unwrap()
                .len(),
            2
        );

        // Step 5: Paraphrased LLM `add_reminder` (shortened wording + ISO `YYYY-MM-DDTHH:MM:SS` without tz)
        // AND `as_of_override` scheduling relative to `2026-02-13` (skipping Tết to `2026-02-23T08:45:00`)!
        let out_tet = store
            .route_companion_turn(
                "Nhắc tôi sáng mai 08:45 kiểm tra lại mã HPG sau khi hàng T+2 về",
                "HOSE:HPG",
                "2/3",
                false,
                None,
                None,
                Some("2026-02-13"),
                now_ms,
                false,
                false,
            )
            .unwrap();
        assert!(
            out_tet
                .offline_reply_markdown
                .contains("2026-02-23T08:45:00"),
            "Expected as_of_override 2026-02-13 to schedule next open morning 2026-02-23T08:45:00: {}",
            out_tet.offline_reply_markdown
        );
        let hpg_paraphrased = store
            .parse_and_schedule_natural_reminder(
                "Kiểm tra HPG hàng T+2 về",
                Some("HPG"),
                Some("2026-02-23T08:45:00"),
                now_ms + 1_000,
            )
            .unwrap();
        assert!(
            hpg_paraphrased
                .scheduled_at_ict
                .starts_with("2026-02-23T08:45:00")
        );
        assert_eq!(
            store
                .list_companion_reminders(Some("pending"), 10)
                .unwrap()
                .len(),
            3,
            "Paraphrased online LLM add_reminder with YYYY-MM-DDTHH:MM:SS must NOT create a 4th duplicate row!"
        );
    }

    #[test]
    fn pit_pretrade_guard_does_not_leak_2026_holdings_into_historical_as_of() {
        use sumi_data::personal_gateway::{
            AdvisorProfileSyncDto, FullPersonalGatewayBundle, RealHoldingItemDto,
            RealInstrumentKind, RealPortfolioWorkspaceSnapshotDto,
        };

        let tmp = tempfile::tempdir().unwrap();
        let mem = SumiAgentMemoryStore::open(tmp.path(), None).unwrap();

        // Snapshot at `2026-12-06` holds a heavy `32% NAV` losing position (`-8.0%`) in `HPG`
        let ws = RealPortfolioWorkspaceSnapshotDto {
            workspace_revision: "rev_pit_guard".to_owned(),
            as_of: "2026-12-06".to_owned(),
            nav_vnd: 1_000_000_000.0,
            cash_vnd: 680_000_000.0,
            market_value_vnd: 320_000_000.0,
            opening_date: Some("2021-01-01".to_owned()),
            opening_cash_vnd: Some(500_000_000.0),
            performance_start: Some("2021-01-02".to_owned()),
            period_start: Some("2021-01-01".to_owned()),
            opening_positions: Vec::new(),
            holdings: vec![RealHoldingItemDto {
                symbol: "HPG".to_owned(),
                canonical_ticker: "HOSE:HPG".to_owned(),
                instrument_kind: RealInstrumentKind::Equity,
                state: "open".to_owned(),
                quantity: 12_800.0,
                sellable_qty: Some(12_800.0),
                locked_t2_qty: Some(0.0),
                avg_cost_vnd: 27_174.0,
                cost_basis_vnd: 347_826_000.0,
                market_price_vnd: 25_000.0,
                market_value_vnd: 320_000_000.0,
                unrealized_pnl_vnd: Some(-27_826_000.0),
                unrealized_pnl_pct: Some(-8.0),
                realized_pnl_vnd: None,
                nav_weight_pct: Some(32.0),
            }],
            annual_table: Vec::new(),
            contributions: Vec::new(),
            advisor_profile: AdvisorProfileSyncDto::default(),
            synced_at_ms: 1_765_000_000_000,
            borrowed_from_yumeko: true,
        };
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

        // 1. Historical `as_of = "2022-04-22"` (`< 2026-12-06`) MUST NOT see 2026's `HPG` holding!
        let pit_2022 = mem
            .evaluate_pretrade_guard_for_symbol(
                None,
                None,
                "HOSE:HPG",
                "BUY",
                Some(25_000.0),
                Some(23_500.0),
                Some(29_000.0),
                Some(1_000.0),
                "2/3",
                false,
                "2022-04-22",
                false,
            )
            .unwrap();
        assert_eq!(pit_2022.open_holdings_count, 0);
        assert!(pit_2022.current_symbol_weight_pct.abs() < 1e-6);
        assert!(
            pit_2022.passed_clean,
            "2026 holdings leaked into 2022 PIT guard: {:?}",
            pit_2022.triggered_warnings
        );

        // 2. Live `as_of = "2026-12-06"` (`>= ws.as_of`) sees the `32% NAV` losing `HPG` holding and flags M03/M09!
        let live_2026 = mem
            .evaluate_pretrade_guard_for_symbol(
                None,
                None,
                "HOSE:HPG",
                "BUY",
                Some(25_000.0),
                Some(23_500.0),
                Some(29_000.0),
                Some(1_000.0),
                "2/3",
                false,
                "2026-12-06",
                false,
            )
            .unwrap();
        assert_eq!(live_2026.open_holdings_count, 1);
        assert!(live_2026.current_symbol_weight_pct > 30.0);
        assert!(!live_2026.passed_clean);
    }

    #[test]
    fn b7_sliding_window_companion_dialogue_caps_at_6_messages_2400_bytes_and_blocks_blind_mode() {
        let tmp = tempfile::tempdir().unwrap();
        let mem = SumiAgentMemoryStore::open(tmp.path(), None).unwrap();

        // Append 8 long messages (4 turns) -> sliding window must keep at most 6 messages and <= 2,400 bytes!
        for i in 0..8 {
            let role = if i % 2 == 0 { "user" } else { "assistant" };
            let sym = if i < 4 { "HOSE:FPT" } else { "HOSE:SSI" };
            let long_body = format!(
                "Lượt #{i} ({sym}): {}",
                "Phân tích cấu trúc Keylevel Medio kết hợp dòng tiền Hộp đen QMV và kỷ luật T+2. "
                    .repeat(10)
            );
            mem.append_companion_chat_message(&CompanionChatMessageDto {
                message_id: format!("m_{i}"),
                session_key: COMPANION_DAILY_SESSION_KEY.to_owned(),
                role: role.to_owned(),
                symbol_context: Some(sym.to_owned()),
                trading_date: "2026-12-07".to_owned(),
                content_markdown: long_body,
                engine_source: "test".to_owned(),
                intent_code: Some("pretrade_symbol_check".to_owned()),
                action_chips: Vec::new(),
                agent_action_chips: Vec::new(),
                referenced_skills: Vec::new(),
                created_at_ms: 1_765_000_000_000 + i * 1_000,
            })
            .unwrap();
        }

        let xml = mem
            .build_recent_companion_dialogue_xml(
                false,
                MAX_RECENT_COMPANION_DIALOGUE_MESSAGES,
                MAX_RECENT_COMPANION_DIALOGUE_BYTES,
            )
            .unwrap();
        assert!(xml.starts_with("<recent_companion_dialogue>\n"));
        assert!(xml.ends_with("</recent_companion_dialogue>"));
        assert!(
            xml.len() <= MAX_RECENT_COMPANION_DIALOGUE_BYTES,
            "Dialogue XML must never exceed 2,400 bytes, got {}",
            xml.len()
        );
        let turn_count = xml.matches("<turn ").count();
        assert!(
            (1..=6).contains(&turn_count),
            "Sliding window must contain 1..=6 turns, got {turn_count}"
        );
        assert!(
            !xml.contains("Lượt #0"),
            "Oldest turns beyond 6-message window must be trimmed!"
        );
        assert!(xml.contains("Lượt #7"));

        // Strictly 0% leakage in Blind Dojo mode!
        let blind_xml = mem
            .build_recent_companion_dialogue_xml(
                true,
                MAX_RECENT_COMPANION_DIALOGUE_MESSAGES,
                MAX_RECENT_COMPANION_DIALOGUE_BYTES,
            )
            .unwrap();
        assert!(
            blind_xml.is_empty(),
            "Blind Dojo mode MUST NOT inject copilot:daily_companion history!"
        );

        // Verify follow-up intent & pronoun resolution ("nhắc lại giúp tôi bước 2", "Giải thích lại bước 2", "còn mã thứ hai thì sao?")
        assert_eq!(
            classify_companion_intent("Nhắc lại giúp tôi bước 2 trong quy trình sáng"),
            CompanionIntentKind::OnboardingAndGuide
        );
        assert_eq!(
            classify_companion_intent("Giải thích lại bước 2"),
            CompanionIntentKind::OnboardingAndGuide
        );
        assert_eq!(
            mem.resolve_followup_companion_symbol(
                "Còn mã đó điểm cắt lỗ ở đâu?",
                "HOSE:VCB",
                false
            ),
            "HOSE:SSI"
        );

        // Verify XML escaping on `<` / `>` / `&` AND multi-ticker "còn mã thứ hai thì sao?" resolution
        mem.append_companion_chat_message(&CompanionChatMessageDto {
            message_id: "m_xml_multi".to_owned(),
            session_key: COMPANION_DAILY_SESSION_KEY.to_owned(),
            role: "user".to_owned(),
            symbol_context: Some("HOSE:FPT".to_owned()),
            trading_date: "2026-12-07".to_owned(),
            content_markdown: "So sánh FPT và MWG khi R:R <= 1.0 & Close < SMA20".to_owned(),
            engine_source: "user".to_owned(),
            intent_code: Some("pretrade_symbol_check".to_owned()),
            action_chips: Vec::new(),
            agent_action_chips: Vec::new(),
            referenced_skills: Vec::new(),
            created_at_ms: 1_765_000_010_000,
        })
        .unwrap();
        let escaped_xml = mem
            .build_recent_companion_dialogue_xml(false, 6, 2_400)
            .unwrap();
        assert!(escaped_xml.len() <= 2_400);
        assert!(
            escaped_xml.contains("R:R &lt;= 1.0 &amp; Close &lt; SMA20"),
            "XML special characters `<` and `&` must be escaped inside <turn> tags! Got: {escaped_xml}"
        );
        assert_eq!(
            mem.resolve_followup_companion_symbol("Còn mã thứ hai thì sao?", "HOSE:FPT", false),
            "MWG"
        );
        let step2_routed = mem
            .route_companion_turn(
                "Nhắc lại giúp tôi bước 2",
                "HOSE:FPT",
                "2/3",
                false,
                None,
                None,
                Some("2026-12-07"),
                1_765_000_020_000,
                false,
                true,
            )
            .unwrap();
        assert!(
            step2_routed.offline_reply_markdown.contains("Bước 2")
                && step2_routed.offline_reply_markdown.contains("Keylevel"),
            "Offline follow-up 'Nhắc lại giúp tôi bước 2' must directly surface Step 2!"
        );
    }

    #[test]
    fn b8_and_b11_pretrade_guard_syncs_custom_nav_and_splits_plane_without_k_squared_and_macro_breadth_detects_doi_gac()
     {
        let tmp = tempfile::tempdir().unwrap();
        let mkt_path = tmp.path().join("sumi_market.db");
        let st = SqliteMarketStore::open(&mkt_path).unwrap();

        // Seed HPG at historical 2021-05-05 (`Close_splits = 25,000`, `Close_unadjusted = 65,000` -> `k ≈ 0.3846`)
        let hpg = sumi_data::types::SymbolKey::new("HOSE", "HPG").unwrap();
        let start_days = sumi_core::data::days_from_civil(2021, 3, 15);
        let mut hpg_s = Vec::new();
        let mut hpg_u = Vec::new();
        for i in 0..55_i64 {
            let ts_ms = (start_days + i) * 86_400_000;
            hpg_s.push(sumi_data::types::OhlcvBar::new(
                ts_ms,
                24_800.0,
                25_200.0,
                24_700.0,
                25_000.0,
                10_000_000.0,
            ));
            hpg_u.push(sumi_data::types::OhlcvBar::new(
                ts_ms,
                64_500.0,
                65_500.0,
                64_200.0,
                65_000.0,
                10_000_000.0,
            ));
        }
        st.upsert_bars(
            &sumi_data::types::SeriesKey::new(
                &hpg,
                sumi_data::types::Interval::D1,
                sumi_data::types::Adjustment::Splits,
            ),
            &hpg_s,
            "seed",
            Some(true),
        )
        .unwrap();
        st.upsert_bars(
            &sumi_data::types::SeriesKey::new(
                &hpg,
                sumi_data::types::Interval::D1,
                sumi_data::types::Adjustment::Unadjusted,
            ),
            &hpg_u,
            "seed",
            Some(true),
        )
        .unwrap();

        // Planner passes custom `account_equity_vnd = 2_000_000_000` (2B), `max_position_pct = 20`,
        // `price_plane = "splits"`, `entry = 25_000` (Splits plane!), `qty = 12_000` (`300M` = `15%` of 2B, which would be `60%` of hardcoded 500M!).
        let verdict = crate::personal_store::evaluate_pretrade_guard_with_optional_store(
            None,
            Some(&st),
            None,
            "HOSE:HPG",
            "BUY",
            Some(25_000.0),
            Some(23_800.0),
            Some(28_500.0),
            Some(12_000.0),
            "2/3",
            false,
            "2021-05-05",
            false,
            &crate::personal_store::PreTradeGuardOverridesDto {
                account_equity_vnd: Some(2_000_000_000.0),
                max_position_pct: Some(20.0),
                price_plane: Some("splits".to_owned()),
            },
        )
        .unwrap();
        assert!(
            (verdict.projected_symbol_weight_pct - 15.0).abs() < 0.2,
            "300M order on custom 2B NAV must project to 15.0% NAV (not 60% on 500M!), got {}",
            verdict.projected_symbol_weight_pct
        );
        assert!(
            !verdict
                .triggered_warnings
                .iter()
                .any(|w| w.short_code == "M09"),
            "15% NAV order MUST NOT trigger false M09!"
        );

        // Also verify `[B8]` auto-detects `Splits` plane (`price_plane = None`) on a `25%` stock dividend (`k = 0.80`) without k^2!
        let ssi = sumi_data::types::SymbolKey::new("HOSE", "SSI").unwrap();
        let mut ssi_s = Vec::new();
        let mut ssi_u = Vec::new();
        for i in 0..55_i64 {
            let ts_ms = (start_days + i) * 86_400_000;
            ssi_s.push(sumi_data::types::OhlcvBar::new(
                ts_ms,
                23_900.0,
                24_200.0,
                23_800.0,
                24_000.0,
                8_000_000.0,
            ));
            ssi_u.push(sumi_data::types::OhlcvBar::new(
                ts_ms,
                29_900.0,
                30_250.0,
                29_750.0,
                30_000.0,
                6_400_000.0,
            ));
        }
        st.upsert_bars(
            &sumi_data::types::SeriesKey::new(
                &ssi,
                sumi_data::types::Interval::D1,
                sumi_data::types::Adjustment::Splits,
            ),
            &ssi_s,
            "seed",
            Some(true),
        )
        .unwrap();
        st.upsert_bars(
            &sumi_data::types::SeriesKey::new(
                &ssi,
                sumi_data::types::Interval::D1,
                sumi_data::types::Adjustment::Unadjusted,
            ),
            &ssi_u,
            "seed",
            Some(true),
        )
        .unwrap();
        let verdict_25pct = crate::personal_store::evaluate_pretrade_guard_with_optional_store(
            None,
            Some(&st),
            None,
            "HOSE:SSI",
            "BUY",
            Some(24_200.0), // Splits-plane price (+0.83% above 24,000 SMA20) with `price_plane = None`
            None,
            None,
            Some(4_000.0),
            "2/3",
            false,
            "2021-05-05",
            false,
            &crate::personal_store::PreTradeGuardOverridesDto {
                account_equity_vnd: Some(1_000_000_000.0),
                max_position_pct: Some(20.0),
                price_plane: None,
            },
        )
        .unwrap();
        // Notional preserved: (4,000 * 0.80) * (24,200 / 0.80) = 96.8M -> 9.68% of 1B (NOT 12.1% k-distorted!)
        assert!(
            (verdict_25pct.projected_symbol_weight_pct - 9.68).abs() < 0.2,
            "Auto-detected Splits plane on 25% split (k=0.80) must preserve 9.68% weight without k^2 distortion, got {}",
            verdict_25pct.projected_symbol_weight_pct
        );

        // `[B11]`: Seed VNINDEX + 12 cash equities where 10/12 stocks roll over below SMA20 (`pct20` drops from 100% -> 16.7%)
        // while VNINDEX dips -1.2% slightly below SMA20 (`< -3.2%` single-bar threshold) -> breadth divergence MUST fire `guard_change_alert` (`0/3`)!
        let vni = sumi_data::types::SymbolKey::new("HOSE", "VNINDEX").unwrap();
        let b_start = sumi_core::data::days_from_civil(2025, 6, 1);
        let vni_bars: Vec<_> = (0..65_i64)
            .map(|i| {
                let c = if i < 64 {
                    1_200.0 + (i as f64) * 2.0
                } else {
                    1_312.0 // ~-1.1% mild index dip just below SMA20 (~1,316), NOT a -3.2% crash bar!
                };
                sumi_data::types::OhlcvBar::new(
                    (b_start + i) * 86_400_000,
                    c,
                    c + 3.0,
                    c - 3.0,
                    c,
                    500_000_000.0,
                )
            })
            .collect();
        st.upsert_bars(
            &sumi_data::types::SeriesKey::new(
                &vni,
                sumi_data::types::Interval::D1,
                sumi_data::types::Adjustment::Splits,
            ),
            &vni_bars,
            "seed",
            Some(true),
        )
        .unwrap();

        let tickers = [
            "ACB", "BID", "CTG", "FPT", "GAS", "MBB", "MWG", "SSI", "STB", "TCB", "VCB", "VPB",
        ];
        for (s_idx, tk) in tickers.iter().enumerate() {
            let sk = sumi_data::types::SymbolKey::new("HOSE", tk).unwrap();
            let bars: Vec<_> = (0..65_i64)
                .map(|i| {
                    let c = if i < 61 || s_idx < 2 {
                        30_000.0 + (i as f64) * 100.0
                    } else {
                        31_000.0 // 10 of 12 stocks break below their ~35,100 SMA20 (`pct20 = 16.7% < 32%`)!
                    };
                    sumi_data::types::OhlcvBar::new(
                        (b_start + i) * 86_400_000,
                        c,
                        c + 100.0,
                        c - 100.0,
                        c,
                        2_000_000.0,
                    )
                })
                .collect();
            st.upsert_bars(
                &sumi_data::types::SeriesKey::new(
                    &sk,
                    sumi_data::types::Interval::D1,
                    sumi_data::types::Adjustment::Splits,
                ),
                &bars,
                "seed",
                Some(true),
            )
            .unwrap();
        }

        let last_dt = sumi_core::forensics::candle_ymd_string((b_start + 64) * 86_400);
        let mem = SumiAgentMemoryStore::open(tmp.path().join("brain").as_path(), None).unwrap();
        let bundle = sumi_data::personal_gateway::FullPersonalGatewayBundle {
            workspace: sumi_data::personal_gateway::RealPortfolioWorkspaceSnapshotDto {
                workspace_revision: "rev_b11".to_owned(),
                as_of: last_dt.clone(),
                nav_vnd: 1_000_000_000.0,
                cash_vnd: 1_000_000_000.0,
                market_value_vnd: 0.0,
                opening_date: Some("2025-01-01".to_owned()),
                opening_cash_vnd: Some(1_000_000_000.0),
                performance_start: Some("2025-01-02".to_owned()),
                period_start: Some("2025-01-01".to_owned()),
                opening_positions: Vec::new(),
                holdings: Vec::new(),
                annual_table: Vec::new(),
                contributions: Vec::new(),
                advisor_profile: Default::default(),
                synced_at_ms: 1_765_000_000_000,
                borrowed_from_yumeko: false,
            },
            transactions: vec![sumi_data::personal_gateway::RealBrokerTransactionRecord {
                tx_uid: "tx_b11".to_owned(),
                upstream_id: Some(1),
                trade_date: last_dt.clone(),
                symbol: "FPT".to_owned(),
                canonical_ticker: "HOSE:FPT".to_owned(),
                instrument_kind: sumi_data::personal_gateway::RealInstrumentKind::Equity,
                order_side: "BUY".to_owned(),
                quantity: 1_000.0,
                price_vnd: 31_000.0,
                gross_amount_vnd: 31_000_000.0,
                fee_vnd: 0.0,
                tax_pit_vnd: 0.0,
                external_value_vnd: None,
                synced_at_ms: 1_765_000_000_000,
            }],
            dividends: Vec::new(),
            dividends_fetched_ok: true,
            full_resync_performed: true,
            pages_fetched: 1,
            backfilled_symbols: Vec::new(),
        };
        mem.persist_personal_gateway_bundle(&bundle).unwrap();
        let rep = mem
            .compute_personal_forensics(Some(&st), None, &last_dt, false)
            .unwrap();
        assert!(
            rep.campaigns[0]
                .mistake_codes
                .contains(&sumi_core::forensics::PersonalMistakeCode::M01CounterRegimeBuy),
            "Breadth collapse Đổi gác (`16.7% > SMA20` while VNINDEX near 20D high) MUST flag M01_COUNTER_REGIME_BUY! Got {:?}",
            rep.campaigns[0].mistake_codes
        );
    }

    #[test]
    fn g8_ticker_disambiguation_concepts_vs_stocks() {
        use sumi_data::types::infer_vn_exchange_for_ticker;
        let resolve = |p: &str| -> String {
            let intent = classify_companion_intent(p);
            let tok = extract_vn_ticker_token_for_intent(p, true, intent).unwrap();
            if tok.contains(':') {
                return tok;
            }
            format!("{}:{tok}", infer_vn_exchange_for_ticker(&tok, false))
        };
        for (p, want) in [
            ("Phân tích HVN", "HOSE:HVN"),
            ("HOSE:HVN", "HOSE:HVN"),
            ("mã TMC", "HNX:TMC"),
            ("mua VPA", "UPCOM:VPA"),
            ("cổ phiếu VPS", "HOSE:VPS"),
            ("mã M10", "UPCOM:M10"),
        ] {
            assert_eq!(resolve(p), want, "{p}");
            assert_ne!(
                classify_companion_intent(p),
                CompanionIntentKind::OnboardingAndGuide,
                "{p}"
            );
        }
        for p in [
            "Vượt cản LVN/HVN là gì?",
            "TMC cắt TMA20 nghĩa là gì?",
            "VPA tiết cung là gì?",
            "Chuyển tiền tài khoản VPS",
            "Ý nghĩa điểm mua M1/M2/M3?",
            "Khi nào Action Ruler hiện lên?",
        ] {
            assert_eq!(
                classify_companion_intent(p),
                CompanionIntentKind::OnboardingAndGuide,
                "{p}"
            );
            let intent = classify_companion_intent(p);
            assert_eq!(
                extract_vn_ticker_token_for_intent(p, true, intent),
                None,
                "{p}"
            );
        }
        assert_eq!(
            extract_vn_ticker_token_for_intent(
                "mã HVN là gì?",
                true,
                CompanionIntentKind::OnboardingAndGuide
            )
            .as_deref(),
            Some("HVN")
        );

        // FINDING-04.2: Layer-3 concept suppression for BBS/VSA/ICT/SMC/DNA/PRO/APP/TAB/API/CLI/LLM
        for p in [
            "Xem độ rộng BBS hôm nay",
            "Xem độ rộng BBS / VSA / Fox DNA",
            "Phân tích VSA / ICT / SMC / Fox DNA",
            "Bật chế độ PRO trên APP xem API CLI LLM",
        ] {
            assert_eq!(extract_vn_ticker_token(p, true), None, "{p}");
        }
        // Real stock lookups for newly added HNX/UPCOM ambiguous tickers
        for (p, want) in [
            ("mua BBS", "HNX:BBS"),
            ("cổ phiếu VSA", "HNX:VSA"),
            ("mã API", "HNX:API"),
            ("mã DNA", "UPCOM:DNA"),
            ("mã DT4", "UPCOM:DT4"),
            ("mã APP", "UPCOM:APP"),
            ("mã LLM", "UPCOM:LLM"),
            ("mã PRO", "UPCOM:PRO"),
            ("mã TAB", "UPCOM:TAB"),
            ("mã VMA", "UPCOM:VMA"),
        ] {
            assert_eq!(resolve(p), want, "{p}");
        }
        // Full-sentence multi-ticker extraction preserves `"mã M10"` & `"mã S99"`
        assert_eq!(
            extract_all_vn_ticker_tokens("So sánh mã M10 và mã S99", true),
            vec!["M10".to_owned(), "S99".to_owned()]
        );
    }

    #[test]
    fn v451_multi_session_chat_preserves_legacy_daily_isolates_pronouns_blocks_blind_and_syncs_cross_os()
     {
        let tmp_mac = tempfile::tempdir().unwrap();
        let mem_mac = SumiAgentMemoryStore::open(tmp_mac.path(), None).unwrap();

        // 1. Legacy `"copilot:daily_companion"` messages WITHOUT an explicit `companion_chat_sessions` row
        mem_mac
            .append_companion_chat_message(&CompanionChatMessageDto {
                message_id: "leg_u1".to_owned(),
                session_key: COMPANION_DAILY_SESSION_KEY.to_owned(),
                role: "user".to_owned(),
                symbol_context: Some("HOSE:SSI".to_owned()),
                trading_date: "2026-12-25".to_owned(),
                content_markdown: "Kiểm tra giúp tôi điểm cắt lỗ của mã SSI trong danh mục"
                    .to_owned(),
                engine_source: "user".to_owned(),
                intent_code: Some("pretrade_symbol_check".to_owned()),
                action_chips: Vec::new(),
                agent_action_chips: Vec::new(),
                referenced_skills: Vec::new(),
                created_at_ms: 1_766_600_001_000,
            })
            .unwrap();
        mem_mac
            .append_companion_chat_message(&CompanionChatMessageDto {
                message_id: "leg_a1".to_owned(),
                session_key: COMPANION_DAILY_SESSION_KEY.to_owned(),
                role: "assistant".to_owned(),
                symbol_context: Some("HOSE:SSI".to_owned()),
                trading_date: "2026-12-25".to_owned(),
                content_markdown: "Keylevel bảo vệ của SSI đang ở 25,800đ.".to_owned(),
                engine_source: "deterministic_offline".to_owned(),
                intent_code: Some("pretrade_symbol_check".to_owned()),
                action_chips: Vec::new(),
                agent_action_chips: Vec::new(),
                referenced_skills: Vec::new(),
                created_at_ms: 1_766_600_002_000,
            })
            .unwrap();

        // Also inject a rogue `blind:MÃ ẨN #7` row -> MUST NEVER appear in session list or sync export!
        mem_mac
            .append_companion_chat_message(&CompanionChatMessageDto {
                message_id: "blind_u1".to_owned(),
                session_key: "blind:MA_AN_07".to_owned(),
                role: "user".to_owned(),
                symbol_context: Some("MÃ ẨN #7".to_owned()),
                trading_date: "2026-12-26".to_owned(),
                content_markdown: "Phân tích đề thi mù".to_owned(),
                engine_source: "user".to_owned(),
                intent_code: None,
                action_chips: Vec::new(),
                agent_action_chips: Vec::new(),
                referenced_skills: Vec::new(),
                created_at_ms: 1_766_600_999_000,
            })
            .unwrap();

        let initial_sessions = mem_mac.list_companion_chat_sessions(50).unwrap();
        assert_eq!(initial_sessions.len(), 1);
        assert_eq!(initial_sessions[0].session_key, COMPANION_DAILY_SESSION_KEY);
        assert_eq!(initial_sessions[0].message_count, 2);
        assert_eq!(
            initial_sessions[0].last_symbol_context.as_deref(),
            Some("HOSE:SSI")
        );
        assert!(initial_sessions[0].title.contains("SSI"));

        // 2. Create a brand-new thread -> legacy session remains 100% intact, pronoun resolution isolated!
        let new_thread = mem_mac
            .create_companion_chat_session(None, 1_766_700_000_000)
            .unwrap();
        assert!(new_thread.session_key.starts_with("copilot:thread_"));
        assert_eq!(new_thread.title, DEFAULT_NEW_SESSION_TITLE_VI);
        assert_eq!(new_thread.message_count, 0);

        // Pronoun follow-up inside `new_thread` MUST NOT bleed `HOSE:SSI` from `copilot:daily_companion`!
        assert_eq!(
            mem_mac.resolve_followup_companion_symbol_for_session(
                Some(&new_thread.session_key),
                "Còn mã đó điểm cắt lỗ ở đâu?",
                "HOSE:FPT",
                false,
            ),
            "HOSE:FPT"
        );
        assert!(
            mem_mac
                .build_recent_companion_dialogue_xml_for_session(
                    Some(&new_thread.session_key),
                    false,
                    6,
                    2_400,
                )
                .unwrap()
                .is_empty()
        );
        // Meanwhile switching back to `copilot:daily_companion` still resolves `HOSE:SSI`!
        assert_eq!(
            mem_mac.resolve_followup_companion_symbol_for_session(
                Some(COMPANION_DAILY_SESSION_KEY),
                "Còn mã đó điểm cắt lỗ ở đâu?",
                "HOSE:FPT",
                false,
            ),
            "HOSE:SSI"
        );

        // 3. First user turn in `new_thread` auto-upgrades title from placeholder, and manual rename sticks
        mem_mac
            .append_companion_chat_message(&CompanionChatMessageDto {
                message_id: "nt_u1".to_owned(),
                session_key: new_thread.session_key.clone(),
                role: "user".to_owned(),
                symbol_context: Some("HOSE:FPT".to_owned()),
                trading_date: "2026-12-26".to_owned(),
                content_markdown: "Hướng dẫn tôi quy trình 15 phút mỗi ngày trên Sumi v4.5.1"
                    .to_owned(),
                engine_source: "user".to_owned(),
                intent_code: Some("onboarding_and_guide".to_owned()),
                action_chips: Vec::new(),
                agent_action_chips: Vec::new(),
                referenced_skills: Vec::new(),
                created_at_ms: 1_766_700_005_000,
            })
            .unwrap();
        mem_mac
            .touch_companion_chat_session_on_turn(
                &new_thread.session_key,
                "Hướng dẫn tôi quy trình 15 phút mỗi ngày trên Sumi v4.5.1",
                1_766_700_005_000,
            )
            .unwrap();

        let after_first_turn = mem_mac.list_companion_chat_sessions(50).unwrap();
        assert_eq!(after_first_turn.len(), 2);
        assert_eq!(after_first_turn[0].session_key, new_thread.session_key);
        assert!(after_first_turn[0].title.contains("15 phút"));

        let renamed = mem_mac
            .rename_companion_chat_session(
                &new_thread.session_key,
                "Cẩm nang làm chủ Sumi tuần 52",
                1_766_700_010_000,
            )
            .unwrap();
        assert_eq!(renamed.title, "Cẩm nang làm chủ Sumi tuần 52");
        // Subsequent turn does NOT clobber custom renamed title
        mem_mac
            .touch_companion_chat_session_on_turn(
                &new_thread.session_key,
                "Câu hỏi tiếp theo về RRG",
                1_766_700_020_000,
            )
            .unwrap();
        let after_rename_turn = mem_mac.list_companion_chat_sessions(50).unwrap();
        assert_eq!(after_rename_turn[0].title, "Cẩm nang làm chủ Sumi tuần 52");

        // Blind session key rename MUST be rejected
        assert!(
            mem_mac
                .rename_companion_chat_session("blind:MA_AN_07", "Hack", 1_766_700_030_000)
                .is_err()
        );

        // 4. Cross-OS (`Mac <-> Windows PC`) sync preserves multiple `copilot:*` threads & excludes `blind:*`
        let exported = mem_mac.export_recent_companion_chat_for_sync(60).unwrap();
        assert_eq!(exported.len(), 3);
        assert!(
            exported
                .iter()
                .all(|m| m.session_key.starts_with("copilot:"))
        );

        let tmp_win = tempfile::tempdir().unwrap();
        let mem_win = SumiAgentMemoryStore::open(tmp_win.path(), None).unwrap();
        let merged = mem_win
            .merge_recent_companion_chat_for_sync(&exported)
            .unwrap();
        assert_eq!(merged, 3);
        let win_sessions = mem_win.list_companion_chat_sessions(50).unwrap();
        assert_eq!(win_sessions.len(), 2);
        assert_eq!(
            mem_win
                .list_companion_chat_messages(Some(COMPANION_DAILY_SESSION_KEY), 50)
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            mem_win
                .list_companion_chat_messages(Some(&new_thread.session_key), 50)
                .unwrap()
                .len(),
            1
        );

        // 5. Deleting one thread keeps sibling threads 100% intact
        let deleted = mem_mac
            .clear_companion_chat_session(Some(&new_thread.session_key))
            .unwrap();
        assert_eq!(deleted, 1);
        let remaining = mem_mac.list_companion_chat_sessions(50).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].session_key, COMPANION_DAILY_SESSION_KEY);
        assert_eq!(
            mem_mac
                .list_companion_chat_messages(Some(COMPANION_DAILY_SESSION_KEY), 50)
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn v46_clean_fts_snippet_strips_highlight_sentinels_preserves_ui_brackets_and_balances_markdown()
     {
        // 1. Strips `\u{0001}` / `\u{0002}` sentinels while keeping `[⤢]`, `[Khóa M03]`, `[Mẫu v4 ▾]` intact
        let raw = "\u{0001}Danh\u{0002} \u{0001}mục\u{0002} hiển thị nhãn `[Khóa M03]` và nút phóng to **`[⤢]`** / `[Mẫu v4 ▾]`";
        let cleaned = clean_fts_snippet_for_markdown(raw);
        assert_eq!(
            cleaned,
            "Danh mục hiển thị nhãn `[Khóa M03]` và nút phóng to **`[⤢]`** / `[Mẫu v4 ▾]`"
        );
        assert!(!cleaned.contains('\u{0001}') && !cleaned.contains('\u{0002}'));
        assert!(!cleaned.contains("[Danh]") && !cleaned.contains("[mục]"));

        // 2. Balances trailing truncated backtick and bold marker before `" …"`
        let tail_trunc = "Bấm **`🎯 Lập Lệnh` và mở `[Mẫu v4 …";
        let tail_fixed = clean_fts_snippet_for_markdown(tail_trunc);
        assert_eq!(tail_fixed.bytes().filter(|&b| b == b'`').count() % 2, 0);
        assert_eq!(tail_fixed, "Bấm **`🎯 Lập Lệnh` và mở `[Mẫu v4`** …");

        // 3. Balances leading truncated backtick and bold marker after `"… "`
        let head_trunc = "… 15 Phút/Ngày`)** giúp tiết kiệm thời gian";
        let head_fixed = clean_fts_snippet_for_markdown(head_trunc);
        assert_eq!(head_fixed.bytes().filter(|&b| b == b'`').count() % 2, 0);
        assert_eq!(head_fixed, "… **`15 Phút/Ngày`)** giúp tiết kiệm thời gian");

        // 3b. Dual-ellipsis (`… ... …`) with valid opening `**`+backtick near start and truncated `[Khóa M03 …` at tail
        // must close at the tail (`R2-06`) instead of inverting backtick polarity across the entire snippet!
        let dual_ellipsis = "… 2. **`💼 Danh Mục`:** Hiển thị `Δ Hôm nay` của toàn danh mục cùng 2 cột **`Trong phiên`** vs **`Tổng vị thế`**, nhãn nhắc lỗi cá nhân `[Khóa M03 …";
        let dual_fixed = clean_fts_snippet_for_markdown(dual_ellipsis);
        assert_eq!(
            dual_fixed,
            "… 2. **`💼 Danh Mục`:** Hiển thị `Δ Hôm nay` của toàn danh mục cùng 2 cột **`Trong phiên`** vs **`Tổng vị thế`**, nhãn nhắc lỗi cá nhân `[Khóa M03` …"
        );

        // 3c. Head orphan-close backtick immediately followed by `**,` (`R3-01`: ``… Gác Cổng`**, ...``)
        // AND simultaneous head + tail mid-code truncation (`even` raw backtick count!) must both repair cleanly!
        let r3_head_bold_code = "… Gác Cổng`**, và hộp thu gọn *Checklist 3 bước + Phản tư 5s + Hẹn giờ*. 2. **`💼 Danh Mục`:** Hiển thị `Δ Hôm nay` của toàn danh mục cùng 2 …";
        let r3_fixed = clean_fts_snippet_for_markdown(r3_head_bold_code);
        assert_eq!(
            r3_fixed,
            "… **`Gác Cổng`**, và hộp thu gọn *Checklist 3 bước + Phản tư 5s + Hẹn giờ*. 2. **`💼 Danh Mục`:** Hiển thị `Δ Hôm nay` của toàn danh mục cùng 2 …"
        );
        let r3_both_ends = "… Gác Cổng`**, và nhãn `[Khóa M03 …";
        assert_eq!(
            clean_fts_snippet_for_markdown(r3_both_ends),
            "… **`Gác Cổng`**, và nhãn `[Khóa M03` …"
        );

        // 4. End-to-end `search_knowledge` onboarding query never leaks `[Danh] [mục]`, `[15]`, or `SKILL.md` YAML `triggers:`
        let tmp = tempfile::tempdir().unwrap();
        let store = SumiAgentMemoryStore::open(tmp.path(), None).unwrap();
        let hits = store
            .search_knowledge(
                "Hướng dẫn tôi sử dụng không gian Hôm Nay Kế Hoạch Danh Mục Theo Dõi",
                None,
                8,
            )
            .unwrap();
        assert!(!hits.is_empty());
        for h in &hits {
            assert!(
                !h.snippet.contains("triggers:"),
                "leaked SKILL.md YAML frontmatter: {}",
                h.snippet
            );
            let cleaned_hit = clean_fts_snippet_for_markdown(&h.snippet);
            assert!(
                !cleaned_hit.contains("[Danh]"),
                "leaked token bracket: {cleaned_hit}"
            );
            assert_eq!(cleaned_hit.bytes().filter(|&b| b == b'`').count() % 2, 0);
        }
    }

    #[test]
    fn v46_onboarding_guide_synthesis_sorts_guide_chunks_in_chronological_reading_order() {
        let mut hits = vec![
            crate::KnowledgeSearchHit {
                chunk_id: "agent_pack/skills/canonical/sumi-app-onboarding-mentor/SKILL.md#002"
                    .to_owned(),
                doc_path: "agent_pack/skills/canonical/sumi-app-onboarding-mentor/SKILL.md"
                    .to_owned(),
                module_tag: "onboarding".to_owned(),
                heading: "2. Bản Đồ 3 Không Gian & `Sumi AI` 3 Nấc".to_owned(),
                snippet: "Không gian 1..3".to_owned(),
                bm25_score: 9.5,
            },
            crate::KnowledgeSearchHit {
                chunk_id: "agent_pack/guides/guide_01.md#003".to_owned(),
                doc_path: "agent_pack/guides/guide_01.md".to_owned(),
                module_tag: "guide".to_owned(),
                heading: "3. Sau Giờ Đóng Cửa `15:10`".to_owned(),
                snippet: "Chốt nến EOD".to_owned(),
                bm25_score: 9.1,
            },
            crate::KnowledgeSearchHit {
                chunk_id: "agent_pack/guides/guide_02.md#001".to_owned(),
                doc_path: "agent_pack/guides/guide_02.md".to_owned(),
                module_tag: "guide".to_owned(),
                heading: "1. Không Gian 1 — `🧭 Hôm Nay`".to_owned(),
                snippet: "Market Pulse Strip".to_owned(),
                bm25_score: 8.8,
            },
            crate::KnowledgeSearchHit {
                chunk_id: "agent_pack/guides/guide_01.md#000".to_owned(),
                doc_path: "agent_pack/guides/guide_01.md".to_owned(),
                module_tag: "guide".to_owned(),
                heading: "Cẩm Nang 1: Quy Trình 15 Phút Mỗi Ngày".to_owned(),
                snippet: "Tổng quan 15 phút".to_owned(),
                bm25_score: 8.2,
            },
            crate::KnowledgeSearchHit {
                chunk_id: "agent_pack/guides/guide_01.md#001".to_owned(),
                doc_path: "agent_pack/guides/guide_01.md".to_owned(),
                module_tag: "guide".to_owned(),
                heading: "1. Buổi Sáng `08:40`".to_owned(),
                snippet: "Mở Hôm Nay".to_owned(),
                bm25_score: 7.9,
            },
        ];

        sort_onboarding_guide_hits_chronologically(&mut hits);
        let ordered_ids: Vec<&str> = hits.iter().map(|h| h.chunk_id.as_str()).collect();
        assert_eq!(
            ordered_ids,
            vec![
                "agent_pack/guides/guide_01.md#000",
                "agent_pack/guides/guide_01.md#001",
                "agent_pack/guides/guide_01.md#003",
                "agent_pack/guides/guide_02.md#001",
                "agent_pack/skills/canonical/sumi-app-onboarding-mentor/SKILL.md#002",
            ]
        );

        // End-to-end deterministic onboarding reply must render earlier guide sections before later sections!
        let tmp = tempfile::tempdir().unwrap();
        let store = SumiAgentMemoryStore::open(tmp.path(), None).unwrap();
        let routed = store
            .route_companion_turn(
                "Hướng dẫn quy trình 15 phút mỗi ngày buổi sáng 08:40 và sau giờ đóng cửa 15:10",
                "HOSE:FPT",
                "2/3",
                false,
                None,
                None,
                None,
                1_766_736_000_000,
                false,
                true,
            )
            .unwrap();
        let reply = &routed.offline_reply_markdown;
        if let (Some(p_morning), Some(p_after_close)) = (
            reply
                .find("1. Buổi Sáng")
                .or_else(|| reply.find("Cẩm Nang 1")),
            reply.find("3. Sau Giờ Đóng Cửa"),
        ) {
            assert!(
                p_morning < p_after_close,
                "Chronological guide order violated (`1. Buổi Sáng` / `Cẩm Nang 1` must precede `3. Sau Giờ Đóng Cửa`):\n{reply}"
            );
        }
    }

    #[test]
    fn defect2_all_four_default_sumi_ai_guide_cards_return_single_coherent_guide_in_strict_1_2_3_order()
     {
        let tmp = tempfile::tempdir().unwrap();
        let store = SumiAgentMemoryStore::open(tmp.path(), None).unwrap();

        let default_guide_cards = [
            (
                "🧭 Hướng dẫn quy trình 15 phút mỗi ngày ở mục Hôm Nay",
                "guide_01",
                "Cẩm Nang 1:",
            ),
            (
                "📈 Cách lọc cổ phiếu chuẩn QMV, đọc RRG & phóng full bảng Phân Tích",
                "guide_02",
                "Cẩm Nang 2:",
            ),
            (
                "📌 Cách ghim Kế hoạch lên Biểu đồ & dùng Lập Lệnh kiểm tra lỗi cũ",
                "guide_04",
                "Cẩm Nang 4:",
            ),
            (
                "🧪 Cách luyện tập mù Dojo, xem lại 141 Chiến dịch & Sao lưu dữ liệu",
                "guide_05",
                "Cẩm Nang 5:",
            ),
        ];

        let mut distinct_guide_ids: std::collections::HashSet<String> =
            std::collections::HashSet::new();
        let mut distinct_cam_nang_titles: std::collections::HashSet<String> =
            std::collections::HashSet::new();

        for (card_prompt, expected_guide_id, expected_header_prefix) in default_guide_cards {
            assert_eq!(
                classify_companion_intent(card_prompt),
                CompanionIntentKind::OnboardingAndGuide,
                "Default guide card `{card_prompt}` must classify as OnboardingAndGuide"
            );

            let t0 = std::time::Instant::now();
            let out = build_offline_companion_response(
                &store,
                card_prompt,
                Some(COMPANION_DAILY_SESSION_KEY),
            )
            .unwrap();
            let elapsed_ms = t0.elapsed().as_secs_f64() * 1_000.0;
            assert!(
                elapsed_ms < 15.0,
                "Fast offline guide synthesis for `{card_prompt}` took {elapsed_ms:.2}ms (must be < 15ms)"
            );

            let f1_chip_target = out
                .action_chips
                .iter()
                .find(|c| c.action_kind == "open_guide_f1")
                .and_then(|c| c.target.clone())
                .expect("must emit open_guide_f1 action chip with matched guide_id");
            assert_eq!(
                f1_chip_target, expected_guide_id,
                "Guide card `{card_prompt}` must route to `{expected_guide_id}`, got `{f1_chip_target}`"
            );
            distinct_guide_ids.insert(f1_chip_target);

            let md = &out.offline_reply_markdown;
            let mut numbered_sections: Vec<usize> = Vec::new();
            let mut cam_nang_headers: Vec<String> = Vec::new();
            for line in md.lines() {
                let Some(rest) = line.strip_prefix("- **") else {
                    continue;
                };
                let Some((heading, _)) = rest.split_once(":**") else {
                    continue;
                };
                let h_trim = heading.trim();
                if h_trim.starts_with("Cẩm Nang ") {
                    cam_nang_headers.push(h_trim.to_owned());
                }
                let digits: String = h_trim.chars().take_while(|c| c.is_ascii_digit()).collect();
                if !digits.is_empty() && h_trim[digits.len()..].starts_with('.') {
                    numbered_sections.push(digits.parse::<usize>().unwrap());
                }
            }

            assert_eq!(
                cam_nang_headers.len(),
                1,
                "Reply for `{card_prompt}` must come from strictly 1 coherent guide chapter, got {cam_nang_headers:?}:\n{md}"
            );
            assert!(
                cam_nang_headers[0].starts_with(expected_header_prefix),
                "Guide card `{card_prompt}` expected `{expected_header_prefix}`, got `{}`:\n{md}",
                cam_nang_headers[0]
            );
            distinct_cam_nang_titles.insert(cam_nang_headers.remove(0));

            assert!(
                numbered_sections.len() >= 3,
                "Reply for `{card_prompt}` must include at least sections 1..=3, got {numbered_sections:?}:\n{md}"
            );
            let expected_seq: Vec<usize> = (1..=numbered_sections.len()).collect();
            assert_eq!(
                numbered_sections, expected_seq,
                "Numbered sections for `{card_prompt}` must be strictly sequential 1 -> 2 -> 3 (never 3 before 1!), got {numbered_sections:?}:\n{md}"
            );
        }

        assert_eq!(
            distinct_guide_ids.len(),
            4,
            "All 4 default Sumi AI guide cards MUST map to 4 distinct guide chapters, got {distinct_guide_ids:?}"
        );
        assert_eq!(
            distinct_cam_nang_titles.len(),
            4,
            "All 4 default Sumi AI guide cards MUST render 4 distinct Cẩm Nang titles, got {distinct_cam_nang_titles:?}"
        );

        // Also verify glossary terminology prompt routes to `guide_03` (`Cẩm Nang 3`)
        let glossary_out = build_offline_companion_response(
            &store,
            "Giải thích thuật ngữ Keylevel, LVN/HVN và Action Ruler là gì?",
            Some(COMPANION_DAILY_SESSION_KEY),
        )
        .unwrap();
        assert!(
            glossary_out
                .offline_reply_markdown
                .contains("- **Cẩm Nang 3:"),
            "Terminology prompt must route to Cẩm Nang 3:\n{}",
            glossary_out.offline_reply_markdown
        );
    }

    #[test]
    fn p0_05_build_offline_companion_response_and_sanitizer_purge_all_code_leaks_and_emit_clean_gfm_tables()
     {
        let tmp = tempfile::tempdir().unwrap();
        let mkt_path = tmp.path().join("sumi_market.db");
        let mkt = SqliteMarketStore::open(&mkt_path).unwrap();

        let start_days = sumi_core::data::days_from_civil(2026, 7, 1);
        for (ticker, base_px) in [("FPT", 132_000.0_f64), ("VCB", 92_000.0_f64)] {
            let sym = sumi_data::types::SymbolKey::new("HOSE", ticker).unwrap();
            let bars: Vec<sumi_data::types::OhlcvBar> = (0..90_i64)
                .map(|i| {
                    let wave = ((i as f64) * 0.25).sin() * 1_500.0;
                    let c = base_px + (i as f64) * 180.0 + wave;
                    sumi_data::types::OhlcvBar::new(
                        (start_days + i) * 86_400_000,
                        c - 300.0,
                        c + 650.0,
                        c - 550.0,
                        c,
                        2_400_000.0 + (i % 7) as f64 * 250_000.0,
                    )
                })
                .collect();
            mkt.upsert_bars(
                &sumi_data::types::SeriesKey::new(
                    &sym,
                    sumi_data::types::Interval::D1,
                    sumi_data::types::Adjustment::Splits,
                ),
                &bars,
                "seed",
                Some(true),
            )
            .unwrap();
        }

        let brain_dir = tmp.path().join("agent_brain");
        let store = SumiAgentMemoryStore::open(&brain_dir, None).unwrap();

        assert_eq!(
            extract_mentioned_vn_symbol("Phân tích @FPT hôm nay", "HOSE:VNINDEX"),
            "FPT"
        );
        assert_eq!(extract_mentioned_vn_symbol("@VCB", "HOSE:VNINDEX"), "VCB");

        let forbidden_code_tokens = [
            "pullbackEndedTrigger",
            "active123Bo",
            "diamondConfluence",
            "recommendedStopLoss",
            "box20SupportLow",
            "beneishStatus",
            "exempt_financial",
            "splits_vnd",
            "insufficient_data",
            "inNoMansLand",
            "advisory_only",
            "SUMI_BLIND_LOCK",
        ];

        for prompt in ["Phân tích @FPT", "@FPT", "Đánh giá điểm mua @VCB hôm nay"] {
            let out =
                build_offline_companion_response(&store, prompt, Some(COMPANION_DAILY_SESSION_KEY))
                    .unwrap();
            assert_eq!(out.intent, CompanionIntentKind::PreTradeSymbolCheck);
            let md = &out.offline_reply_markdown;
            for leaked in forbidden_code_tokens {
                assert!(
                    !md.contains(leaked),
                    "Prompt `{prompt}` leaked internal identifier `{leaked}` in Markdown:\n{md}"
                );
            }
            assert!(
                md.contains("| Hạng mục kiểm tra | Giá trị |")
                    && md.contains("| Chỉ tiêu phân tích | Trạng thái |")
                    && md.contains("| --- | --- |"),
                "Expected clean GFM Markdown tables in `{prompt}` reply:\n{md}"
            );
            assert!(
                md.contains("Điểm kết thúc nhịp rũ")
                    && md.contains("Mẫu hình 123BO")
                    && md.contains("Hợp lưu Kim cương")
                    && md.contains("Mốc cắt lỗ khuyến nghị")
                    && md.contains("Đáy hộp tích lũy 20 phiên")
                    && md.contains("Pháp y Beneish")
                    && md.contains("Giá điều chỉnh chia tách (VND)"),
                "Expected natural Vietnamese trader labels in `{prompt}` reply:\n{md}"
            );
            if prompt.contains("VCB") {
                assert!(
                    md.contains("Miễn trừ nhóm Tài chính/Ngân hàng"),
                    "Bank VCB must display Vietnamese financial-exemption label instead of exempt_financial:\n{md}"
                );
            }
        }

        // Also verify `sanitize_companion_reply_markdown` scrubs dirty online LLM output & repairs missing GFM table divider
        let dirty_llm = "Phân tích nhanh mã FPT (`advisory_only = true`):\n\
                         | Trường | Trạng thái |\n\
                         | `pullbackEndedTrigger` | `pullbackEndedTrigger = false` |\n\
                         | `active123Bo` | `active123Bo = null` |\n\
                         | `diamondConfluence` | `diamondConfluence = false` |\n\
                         | `recommendedStopLoss` | 128,500 |\n\
                         | `box20SupportLow` | 129,200 |\n\
                         | Pháp y | `beneishStatus: exempt_financial` |\n\
                         | Mặt phẳng | `splits_vnd` |";
        let scrubbed = sanitize_companion_reply_markdown(dirty_llm);
        for leaked in forbidden_code_tokens {
            assert!(
                !scrubbed.contains(leaked),
                "Sanitizer failed to scrub `{leaked}`:\n{scrubbed}"
            );
        }
        assert!(
            scrubbed.contains("| Trường | Trạng thái |\n| --- | --- |"),
            "Sanitizer must inject missing GFM separator row:\n{scrubbed}"
        );
    }

    #[test]
    fn p1_text_08_historical_sqlite_messages_and_sessions_scrub_all_leaked_tokens_on_read() {
        let tmp = tempfile::tempdir().unwrap();
        let brain_dir = tmp.path().join("agent_brain_p1_text_08");
        let store = SumiAgentMemoryStore::open(&brain_dir, None).unwrap();
        let sk = "copilot:thread_1760000000_legacy08";

        let user_msg = CompanionChatMessageDto {
            message_id: "m_u_legacy".to_owned(),
            session_key: sk.to_owned(),
            role: "user".to_owned(),
            symbol_context: Some("HOSE:FPT".to_owned()),
            trading_date: "2026-12-30".to_owned(),
            content_markdown: "Khám danh mục thật của tôi & @FPT".to_owned(),
            engine_source: "user".to_owned(),
            intent_code: Some("PRE_TRADE_SYMBOL_CHECK".to_owned()),
            action_chips: Vec::new(),
            agent_action_chips: Vec::new(),
            referenced_skills: Vec::new(),
            created_at_ms: 1_760_000_001_000,
        };
        let legacy_assistant_msg = CompanionChatMessageDto {
            message_id: "m_a_legacy".to_owned(),
            session_key: sk.to_owned(),
            role: "assistant".to_owned(),
            symbol_context: Some("HOSE:FPT".to_owned()),
            trading_date: "2026-12-30".to_owned(),
            content_markdown:
                "Mặt phẳng (splits_vnd), cắt lỗ (recommendedStopLoss), đáy (box20SupportLow), \
                supplyDryupBull = true, corporateSafe = false, beneishStatus: exempt_financial, \
                vai trò Ưu tiên Tỉa / Hạ tỷ trọng (`trim_or_exit`) / ( trim_or_exit ), \
                Pháp y `GreyTheo dõi (-2.21)`, Vĩ mô `0/3 (EXTREME_PANIC_WASHOUT)`, \
                Hộp đen `0★ (KemHon)` / `(KhoeHon)` / `(NgangBang)`."
                    .to_owned(),
            engine_source: "offline_rust".to_owned(),
            intent_code: Some("PRE_TRADE_SYMBOL_CHECK".to_owned()),
            action_chips: Vec::new(),
            agent_action_chips: Vec::new(),
            referenced_skills: Vec::new(),
            created_at_ms: 1_760_000_002_000,
        };

        store
            .persist_companion_turn_pair_atomic(
                &user_msg,
                &legacy_assistant_msg,
                "Khám danh mục thật của tôi",
                1_760_000_002_000,
            )
            .unwrap();

        let msgs = store.list_companion_chat_messages(Some(sk), 50).unwrap();
        assert_eq!(msgs.len(), 2);
        let read_md = &msgs[1].content_markdown;
        for leaked in [
            "splits_vnd",
            "recommendedStopLoss",
            "box20SupportLow",
            "supplyDryupBull",
            "corporateSafe",
            "beneishStatus",
            "exempt_financial",
            "trim_or_exit",
            "GreyTheo dõi",
            "GreyWatch",
            "EXTREME_PANIC_WASHOUT",
            "KemHon",
            "KhoeHon",
            "NgangBang",
        ] {
            assert!(
                !read_md.contains(leaked),
                "Historical SQLite assistant reply leaked `{leaked}`:\n{read_md}"
            );
        }
        assert!(read_md.contains("Canh hạ / Thoát"));
        assert!(read_md.contains("Vùng xám · Theo dõi (-2.21)"));
        assert!(read_md.contains("Rũ bỏ hoảng loạn tột độ"));
        assert!(read_md.contains("(Kém hơn TT)"));
        assert!(read_md.contains("(Khỏe hơn TT)"));
        assert!(read_md.contains("(Ngang bằng TT)"));

        let sessions = store.list_companion_chat_sessions(50).unwrap();
        let sess = sessions.iter().find(|s| s.session_key == sk).unwrap();
        assert_eq!(sess.title, "Khám danh mục của tôi");
        assert!(!sess.title.contains("danh mục thật"));
        assert!(!sess.preview_snippet.contains("EXTREME_PANIC_WASHOUT"));
        assert!(!sess.preview_snippet.contains("KemHon"));
    }

    #[test]
    fn p0_05_read_time_and_write_time_sanitization_scrubs_all_legacy_sqlite_chat_identifiers_without_disk_mutation()
     {
        let tmp = tempfile::tempdir().unwrap();
        let brain_dir = tmp.path().join("agent_brain_p0_05_wave_f");
        let store = SumiAgentMemoryStore::open(&brain_dir, None).unwrap();
        let sk = "copilot:thread_1767100000_legacy_p005";

        let raw_dirty_legacy = "Tóm tắt trạng thái: `actionStance: STAND_ASIDE_OR_REDUCE`, \
            lý do `vnindex_below_sma50` + `vnindex_bear_defense`, \
            `cashBufferOk: false`, `lockedT2Qty = 0`, `ACTION_BREACH_SL`, \
            `candleLagsVnindex = true`, `nineBallMaxHoldings = 2`, \
            kịch bản `DEFENSE_S8` / `SHORT_TRIGGER_S11` / `WAIT_AT_KEYLEVEL` / `STRONG_TRIGGER` / `DEFENSIVE_TRIM`, \
            cấu trúc `shakeout_stage_d` và luận điểm `hold_core_favorable`.";

        // Insert raw dirty row directly into SQLite (simulating pre-existing legacy DB on user's workstation)
        {
            let db_path = brain_dir.join("sumi_agent_memory.sqlite");
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            conn.execute(
                "INSERT INTO companion_chat_messages (
                    message_id, session_key, role, symbol_context, trading_date,
                    content_markdown, engine_source, intent_code, action_chips_json,
                    agent_action_chips_json, referenced_skills_json, created_at_ms
                 ) VALUES (?1, ?2, 'assistant', 'HOSE:FPT', '2026-12-30', ?3, 'legacy_db', NULL, '[]', '[]', '[]', 1767100001000)",
                params!["legacy_raw_row_1", sk, raw_dirty_legacy],
            )
            .unwrap();
        }

        let leaked_tokens = [
            "actionStance",
            "STAND_ASIDE_OR_REDUCE",
            "vnindex_below_sma50",
            "vnindex_bear_defense",
            "cashBufferOk",
            "lockedT2Qty",
            "ACTION_BREACH_SL",
            "candleLagsVnindex",
            "nineBallMaxHoldings",
            "DEFENSE_S8",
            "SHORT_TRIGGER_S11",
            "WAIT_AT_KEYLEVEL",
            "STRONG_TRIGGER",
            "DEFENSIVE_TRIM",
            "shakeout_stage_d",
            "hold_core_favorable",
        ];

        // 1. Read-time `list_companion_chat_messages` & `export_recent_companion_chat_for_sync` return 100% clean Vietnamese
        let msgs = store.list_companion_chat_messages(Some(sk), 20).unwrap();
        assert_eq!(msgs.len(), 1);
        let clean_read = &msgs[0].content_markdown;
        for tok in leaked_tokens {
            assert!(
                !clean_read.contains(tok),
                "Read-time list_companion_chat_messages leaked `{tok}`:\n{clean_read}"
            );
        }

        let exported = store.export_recent_companion_chat_for_sync(20).unwrap();
        assert_eq!(exported.len(), 1);
        for tok in leaked_tokens {
            assert!(
                !exported[0].content_markdown.contains(tok),
                "Read-time export_recent_companion_chat_for_sync leaked `{tok}`:\n{}",
                exported[0].content_markdown
            );
        }

        // 2. Verify on-disk row was NOT mutated during read
        {
            let db_path = brain_dir.join("sumi_agent_memory.sqlite");
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            let on_disk: String = conn
                .query_row(
                    "SELECT content_markdown FROM companion_chat_messages WHERE message_id = 'legacy_raw_row_1'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(on_disk, raw_dirty_legacy);
        }
    }

    #[test]
    fn p1_15_direct_memory_sync_preserves_renamed_title_regardless_of_session_vs_message_merge_order()
     {
        let tmp_a = tempfile::tempdir().unwrap();
        let mem_a = SumiAgentMemoryStore::open(tmp_a.path(), None).unwrap();

        let sess = mem_a
            .create_companion_chat_session(None, 1_767_200_001_000)
            .unwrap();
        mem_a
            .rename_companion_chat_session(&sess.session_key, "Kế hoạch FPT T12", 1_767_200_005_000)
            .unwrap();
        let u_msg = CompanionChatMessageDto {
            message_id: "u_fpt_t12".to_owned(),
            session_key: sess.session_key.clone(),
            role: "user".to_owned(),
            symbol_context: Some("HOSE:FPT".to_owned()),
            trading_date: "2026-12-30".to_owned(),
            content_markdown: "@FPT có mua thêm được không?".to_owned(),
            engine_source: "user".to_owned(),
            intent_code: None,
            action_chips: Vec::new(),
            agent_action_chips: Vec::new(),
            referenced_skills: Vec::new(),
            created_at_ms: 1_767_200_020_000,
        };
        let a_msg = CompanionChatMessageDto {
            message_id: "a_fpt_t12".to_owned(),
            session_key: sess.session_key.clone(),
            role: "assistant".to_owned(),
            symbol_context: Some("HOSE:FPT".to_owned()),
            trading_date: "2026-12-30".to_owned(),
            content_markdown: "Giữ kỷ luật dừng mua đuổi, đợi nhịp kiểm định Keylevel.".to_owned(),
            engine_source: "deterministic_offline".to_owned(),
            intent_code: None,
            action_chips: Vec::new(),
            agent_action_chips: Vec::new(),
            referenced_skills: Vec::new(),
            created_at_ms: 1_767_200_021_000,
        };
        mem_a
            .persist_companion_turn_pair_atomic(
                &u_msg,
                &a_msg,
                "@FPT có mua thêm được không?",
                1_767_200_021_000,
            )
            .unwrap();

        let exp_sessions = mem_a.export_companion_chat_sessions_for_sync(50).unwrap();
        let exp_msgs = mem_a.export_recent_companion_chat_for_sync(50).unwrap();

        // Order 1 (canonical sync.rs order): sessions first, then messages
        let tmp_b1 = tempfile::tempdir().unwrap();
        let mem_b1 = SumiAgentMemoryStore::open(tmp_b1.path(), None).unwrap();
        mem_b1
            .merge_companion_chat_sessions_for_sync(&exp_sessions)
            .unwrap();
        mem_b1
            .merge_recent_companion_chat_for_sync(&exp_msgs)
            .unwrap();
        assert_eq!(
            mem_b1.list_companion_chat_sessions(50).unwrap()[0].title,
            "Kế hoạch FPT T12"
        );

        // Order 2 (reverse order resilience): messages first, then sessions
        let tmp_b2 = tempfile::tempdir().unwrap();
        let mem_b2 = SumiAgentMemoryStore::open(tmp_b2.path(), None).unwrap();
        mem_b2
            .merge_recent_companion_chat_for_sync(&exp_msgs)
            .unwrap();
        mem_b2
            .merge_companion_chat_sessions_for_sync(&exp_sessions)
            .unwrap();
        assert_eq!(
            mem_b2.list_companion_chat_sessions(50).unwrap()[0].title,
            "Kế hoạch FPT T12"
        );
    }
}
