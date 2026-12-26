//! Orca-grade SQLite `Turn Checkpoints` (`in_flight -> completed | cancelled | interrupted`)
//! for `Sumi Agent` post-sleep / post-crash reconciliation without synthetic context bloat.

use std::collections::HashSet;
use std::sync::OnceLock;

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    AgentMemoryError, COMPANION_DAILY_SESSION_KEY, MemoryResult, SumiAgentMemoryStore,
    sqlite_table_exists,
};

pub const INTERRUPTED_TURN_NOTE_VI: &str = "*(Lượt trả lời bị gián đoạn do máy nghỉ hoặc mất kết nối tạm thời — bạn có thể gửi tiếp câu hỏi)*";

static SUMI_BOOT_INSTANCE_ID: OnceLock<String> = OnceLock::new();

/// Unique process-lifetime identifier distinguishing previous crashed/restarted Sumi instances
/// (`0s` orphan cutoff) from live in-flight turns running inside the current process.
#[must_use]
pub fn current_sumi_boot_instance_id() -> &'static str {
    SUMI_BOOT_INSTANCE_ID
        .get_or_init(|| Uuid::new_v4().simple().to_string())
        .as_str()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentTurnCheckpointRecord {
    pub turn_id: String,
    pub session_key: String,
    pub symbol: String,
    pub as_of_date: String,
    pub user_prompt_clean: String,
    pub partial_response_text: String,
    /// `"in_flight"` | `"completed"` | `"cancelled"` | `"interrupted"`
    pub status: String,
    pub interrupt_reason: Option<String>,
    pub started_at_ms: i64,
    pub updated_at_ms: i64,
    #[serde(default)]
    pub boot_instance_id: String,
}

/// Strip any synthetic chart JSON / steering / personal XML prefix if accidentally passed,
/// ensuring turn checkpoints persist ONLY the clean human question.
#[must_use]
pub fn extract_clean_user_prompt(raw: &str) -> String {
    if let Some((_, after)) = raw.rsplit_once("Câu hỏi của Chủ nhân:") {
        return after.trim().to_owned();
    }
    raw.trim().to_owned()
}

fn row_to_checkpoint(r: &rusqlite::Row<'_>) -> rusqlite::Result<AgentTurnCheckpointRecord> {
    Ok(AgentTurnCheckpointRecord {
        turn_id: r.get(0)?,
        session_key: r.get(1)?,
        symbol: r.get(2)?,
        as_of_date: r.get(3)?,
        user_prompt_clean: r.get(4)?,
        partial_response_text: r.get(5)?,
        status: r.get(6)?,
        interrupt_reason: r.get(7)?,
        started_at_ms: r.get(8)?,
        updated_at_ms: r.get(9)?,
        boot_instance_id: r.get::<_, Option<String>>(10)?.unwrap_or_default(),
    })
}

impl SumiAgentMemoryStore {
    pub fn begin_turn_checkpoint(
        &self,
        turn_id: &str,
        session_key: &str,
        symbol: &str,
        as_of_date: &str,
        user_prompt: &str,
        now_ms: i64,
    ) -> MemoryResult<AgentTurnCheckpointRecord> {
        self.begin_turn_checkpoint_with_boot_id(
            turn_id,
            session_key,
            symbol,
            as_of_date,
            user_prompt,
            now_ms,
            current_sumi_boot_instance_id(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn begin_turn_checkpoint_with_boot_id(
        &self,
        turn_id: &str,
        session_key: &str,
        symbol: &str,
        as_of_date: &str,
        user_prompt: &str,
        now_ms: i64,
        boot_instance_id: &str,
    ) -> MemoryResult<AgentTurnCheckpointRecord> {
        let clean_prompt = extract_clean_user_prompt(user_prompt);
        let conn = self.connect()?;
        conn.execute(
            "INSERT INTO agent_turn_checkpoints
             (turn_id, session_key, symbol, as_of_date, user_prompt_clean, partial_response_text,
              status, interrupt_reason, started_at_ms, updated_at_ms, boot_instance_id)
             VALUES (?1, ?2, ?3, ?4, ?5, '', 'in_flight', NULL, ?6, ?6, ?7)
             ON CONFLICT(turn_id) DO UPDATE SET
               status = 'in_flight',
               interrupt_reason = NULL,
               updated_at_ms = excluded.updated_at_ms,
               boot_instance_id = excluded.boot_instance_id",
            params![
                turn_id.trim(),
                session_key.trim(),
                symbol.trim(),
                as_of_date.trim(),
                clean_prompt,
                now_ms,
                boot_instance_id.trim(),
            ],
        )?;
        self.get_turn_checkpoint(turn_id)?.ok_or_else(|| {
            AgentMemoryError::NotFound(format!("Turn checkpoint `{turn_id}` missing after insert"))
        })
    }

    pub fn update_turn_checkpoint_partial(
        &self,
        turn_id: &str,
        partial_text: &str,
        now_ms: i64,
    ) -> MemoryResult<()> {
        let conn = self.connect()?;
        conn.execute(
            "UPDATE agent_turn_checkpoints
             SET partial_response_text = ?2, updated_at_ms = ?3
             WHERE turn_id = ?1 AND status = 'in_flight'",
            params![turn_id.trim(), partial_text, now_ms],
        )?;
        Ok(())
    }

    pub fn finish_turn_checkpoint(
        &self,
        turn_id: &str,
        status: &str,
        partial_text: Option<&str>,
        interrupt_reason: Option<&str>,
        now_ms: i64,
    ) -> MemoryResult<()> {
        let valid_status = match status {
            "completed" | "cancelled" | "interrupted" => status,
            _ => "interrupted",
        };
        let conn = self.connect()?;
        if let Some(txt) = partial_text {
            conn.execute(
                "UPDATE agent_turn_checkpoints
                 SET status = ?2, partial_response_text = ?3, interrupt_reason = ?4, updated_at_ms = ?5
                 WHERE turn_id = ?1",
                params![turn_id.trim(), valid_status, txt, interrupt_reason, now_ms],
            )?;
        } else {
            conn.execute(
                "UPDATE agent_turn_checkpoints
                 SET status = ?2, interrupt_reason = ?3, updated_at_ms = ?4
                 WHERE turn_id = ?1",
                params![turn_id.trim(), valid_status, interrupt_reason, now_ms],
            )?;
        }
        Ok(())
    }

    pub fn get_turn_checkpoint(
        &self,
        turn_id: &str,
    ) -> MemoryResult<Option<AgentTurnCheckpointRecord>> {
        let conn = self.connect()?;
        if !sqlite_table_exists(&conn, "agent_turn_checkpoints")? {
            return Ok(None);
        }
        conn.query_row(
            "SELECT turn_id, session_key, symbol, as_of_date, user_prompt_clean,
                    partial_response_text, status, interrupt_reason, started_at_ms, updated_at_ms,
                    COALESCE(boot_instance_id, '')
             FROM agent_turn_checkpoints WHERE turn_id = ?1",
            params![turn_id.trim()],
            row_to_checkpoint,
        )
        .optional()
        .map_err(AgentMemoryError::from)
    }

    /// Reconcile orphaned `in_flight` turns left behind by macOS/Windows sleep, WebView reload,
    /// or process crash (`updated_at_ms <= cutoff_ms`).
    pub fn reconcile_orphaned_in_flight_turns(
        &self,
        stale_older_than_ms: i64,
        now_ms: i64,
    ) -> MemoryResult<Vec<AgentTurnCheckpointRecord>> {
        self.reconcile_orphaned_in_flight_turns_with_context(
            stale_older_than_ms,
            now_ms,
            None,
            None,
        )
    }

    /// Boot-instance & RAM-aware reconciliation:
    /// - Any `turn_id` present in `active_turn_ids` is actively running in RAM (up to `270s`+ in `Sumi`)
    ///   and MUST NEVER be cut prematurely!
    /// - Any `in_flight` row belonging to a previous process (`boot_instance_id != current_boot_id`)
    ///   is reconciled immediately (`0ms` cutoff) across all sessions.
    /// - Any `in_flight` row from `current_boot_id` that is no longer in `active_turn_ids` is only
    ///   reconciled once older than `stale_older_than_ms`.
    pub fn reconcile_orphaned_in_flight_turns_with_context(
        &self,
        stale_older_than_ms: i64,
        now_ms: i64,
        current_boot_id: Option<&str>,
        active_turn_ids: Option<&HashSet<String>>,
    ) -> MemoryResult<Vec<AgentTurnCheckpointRecord>> {
        if self.readonly {
            return Ok(Vec::new());
        }
        let mut conn = self.connect()?;
        if !sqlite_table_exists(&conn, "agent_turn_checkpoints")? {
            return Ok(Vec::new());
        }
        let cutoff_ms = now_ms.saturating_sub(stale_older_than_ms.max(0));
        let tx = conn.transaction()?;

        let candidates: Vec<AgentTurnCheckpointRecord> = {
            let mut stmt = tx.prepare(
                "SELECT turn_id, session_key, symbol, as_of_date, user_prompt_clean,
                        partial_response_text, status, interrupt_reason, started_at_ms, updated_at_ms,
                        COALESCE(boot_instance_id, '')
                 FROM agent_turn_checkpoints
                 WHERE status = 'in_flight'
                 ORDER BY started_at_ms ASC",
            )?;
            let rows = stmt.query_map([], row_to_checkpoint)?;
            rows.collect::<Result<Vec<_>, _>>()?
        };

        let mut reconciled = Vec::new();
        let has_chat_tbl = sqlite_table_exists(&tx, "companion_chat_messages")?;
        let has_sessions_tbl = sqlite_table_exists(&tx, "companion_chat_sessions")?;

        for mut rec in candidates {
            if active_turn_ids.is_some_and(|set| set.contains(&rec.turn_id)) {
                continue;
            }
            let from_prior_boot =
                current_boot_id.is_some_and(|cur| rec.boot_instance_id.as_str() != cur);
            if !from_prior_boot && rec.updated_at_ms > cutoff_ms {
                continue;
            }

            tx.execute(
                "UPDATE agent_turn_checkpoints
                 SET status = 'interrupted',
                     interrupt_reason = 'sleep_or_restart_reconciled',
                     updated_at_ms = ?2
                 WHERE turn_id = ?1",
                params![rec.turn_id, now_ms],
            )?;
            rec.status = "interrupted".to_owned();
            rec.interrupt_reason = Some("sleep_or_restart_reconciled".to_owned());
            rec.updated_at_ms = now_ms;

            if has_chat_tbl && crate::companion_chat::is_valid_copilot_session_key(&rec.session_key)
            {
                let u_msg_id = format!("msg_u_chk_{}", rec.turn_id);
                let a_msg_id = format!("msg_a_chk_{}", rec.turn_id);
                let sym_opt = (!rec.symbol.trim().is_empty()).then(|| rec.symbol.clone());
                let assistant_ts_ms = rec
                    .started_at_ms
                    .saturating_add(1)
                    .max(Uuid::nil().as_u128() as i64);
                if !rec.user_prompt_clean.trim().is_empty() {
                    tx.execute(
                        "INSERT OR IGNORE INTO companion_chat_messages
                         (message_id, session_key, role, symbol_context, trading_date, content_markdown,
                          engine_source, intent_code, action_chips_json, agent_action_chips_json,
                          referenced_skills_json, created_at_ms)
                         VALUES (?1, ?2, 'user', ?3, ?4, ?5, 'human', NULL, '[]', '[]', '[]', ?6)",
                        params![
                            u_msg_id,
                            &rec.session_key,
                            sym_opt,
                            rec.as_of_date,
                            rec.user_prompt_clean,
                            rec.started_at_ms
                        ],
                    )?;
                }
                let assistant_body = if rec.partial_response_text.trim().is_empty() {
                    format!("> {INTERRUPTED_TURN_NOTE_VI}")
                } else {
                    format!(
                        "{}\n\n> {INTERRUPTED_TURN_NOTE_VI}",
                        rec.partial_response_text.trim()
                    )
                };
                tx.execute(
                    "INSERT OR IGNORE INTO companion_chat_messages
                     (message_id, session_key, role, symbol_context, trading_date, content_markdown,
                      engine_source, intent_code, action_chips_json, agent_action_chips_json,
                      referenced_skills_json, created_at_ms)
                     VALUES (?1, ?2, 'assistant', ?3, ?4, ?5, 'turn_checkpoint_recovery', NULL, '[]', '[]', '[]', ?6)",
                    params![
                        a_msg_id,
                        &rec.session_key,
                        sym_opt,
                        rec.as_of_date,
                        assistant_body,
                        assistant_ts_ms
                    ],
                )?;

                if has_sessions_tbl {
                    let fallback_title = if rec.session_key == COMPANION_DAILY_SESSION_KEY {
                        crate::companion_chat::DEFAULT_DAILY_SESSION_TITLE_VI
                    } else {
                        crate::companion_chat::DEFAULT_NEW_SESSION_TITLE_VI
                    };
                    let derived_title = crate::companion_chat::derive_companion_session_title_or(
                        &rec.user_prompt_clean,
                        fallback_title,
                    );
                    tx.execute(
                        "INSERT INTO companion_chat_sessions (
                            session_key, title, pinned, created_at_ms, updated_at_ms
                         ) VALUES (?1, ?2, 0, ?3, ?4)
                         ON CONFLICT(session_key) DO UPDATE SET
                             title = CASE
                                 WHEN TRIM(companion_chat_sessions.title) = ''
                                   OR companion_chat_sessions.title = ?5
                                 THEN excluded.title
                                 ELSE companion_chat_sessions.title
                             END,
                             created_at_ms = MIN(companion_chat_sessions.created_at_ms, excluded.created_at_ms),
                             updated_at_ms = MAX(companion_chat_sessions.updated_at_ms, excluded.updated_at_ms)",
                        params![
                            &rec.session_key,
                            &derived_title,
                            rec.started_at_ms,
                            assistant_ts_ms,
                            crate::companion_chat::DEFAULT_NEW_SESSION_TITLE_VI,
                        ],
                    )?;
                }
            }

            reconciled.push(rec);
        }

        tx.commit()?;
        Ok(reconciled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sumi_boot_instance_id_reconciles_prior_boot_at_0s_and_never_cuts_270s_live_turn() {
        let tmp = tempfile::tempdir().unwrap();
        let store = SumiAgentMemoryStore::open(tmp.path(), None).unwrap();

        // Orphaned turn from previous crashed process (only 500ms old -> must reconcile immediately at 0ms!)
        store
            .begin_turn_checkpoint_with_boot_id(
                "turn_prev_boot",
                COMPANION_DAILY_SESSION_KEY,
                "HOSE:FPT",
                "2026-12-09",
                "Ngữ cảnh...\n\nCâu hỏi của Chủ nhân: Kiểm tra Keylevel FPT?",
                1_000_000,
                "boot-old-crashed",
            )
            .unwrap();

        // Live 270s turn running in the current process (`updated_at_ms` is 265_000ms ago > 180_000ms!)
        store
            .begin_turn_checkpoint(
                "turn_live_270s",
                COMPANION_DAILY_SESSION_KEY,
                "HOSE:VCB",
                "2026-12-09",
                "Câu hỏi của Chủ nhân: Phân tích đa khung VCB?",
                735_500,
            )
            .unwrap();

        let mut active_ids = HashSet::new();
        active_ids.insert("turn_live_270s".to_owned());

        let reconciled = store
            .reconcile_orphaned_in_flight_turns_with_context(
                180_000,
                1_000_500,
                Some(current_sumi_boot_instance_id()),
                Some(&active_ids),
            )
            .unwrap();

        assert_eq!(reconciled.len(), 1);
        assert_eq!(reconciled[0].turn_id, "turn_prev_boot");
        assert_eq!(reconciled[0].status, "interrupted");

        let live_chk = store
            .get_turn_checkpoint("turn_live_270s")
            .unwrap()
            .unwrap();
        assert_eq!(
            live_chk.status, "in_flight",
            "270s live turn in RAM must NEVER be cut by 180s orphan reconciliation!"
        );
    }

    #[test]
    fn v451_reconciles_interrupted_turn_checkpoint_into_custom_copilot_thread_and_skips_blind() {
        let tmp = tempfile::tempdir().unwrap();
        let store = SumiAgentMemoryStore::open(tmp.path(), None).unwrap();

        let thread = store
            .create_companion_chat_session(None, 2_000_000)
            .unwrap();
        store
            .begin_turn_checkpoint_with_boot_id(
                "turn_thread_crashed",
                &thread.session_key,
                "HOSE:HPG",
                "2026-12-26",
                "Phân tích cấu trúc Flip-Zone của HPG phiên hôm nay",
                2_000_100,
                "boot-old-crashed",
            )
            .unwrap();
        store
            .update_turn_checkpoint_partial(
                "turn_thread_crashed",
                "HPG đang giữ vững nền Flip-Zone 26,800đ với VPA tiết cung...",
                2_000_500,
            )
            .unwrap();

        // Blind session checkpoint (if ever written) must NEVER leak into `companion_chat_messages`
        store
            .begin_turn_checkpoint_with_boot_id(
                "turn_blind_crashed",
                "blind:MA_AN_02",
                "MÃ ẨN #2",
                "2026-12-26",
                "Phân tích mã ẩn",
                2_000_200,
                "boot-old-crashed",
            )
            .unwrap();

        let reconciled = store
            .reconcile_orphaned_in_flight_turns_with_context(
                180_000,
                2_001_000,
                Some(current_sumi_boot_instance_id()),
                None,
            )
            .unwrap();
        assert_eq!(reconciled.len(), 2);

        let msgs = store
            .list_companion_chat_messages(Some(&thread.session_key), 20)
            .unwrap();
        assert_eq!(
            msgs.len(),
            2,
            "Interrupted turn in custom copilot:thread_* must recover both user prompt and partial stream!"
        );
        assert_eq!(msgs[0].role, "user");
        assert!(msgs[0].content_markdown.contains("Flip-Zone của HPG"));
        assert_eq!(msgs[1].role, "assistant");
        assert!(msgs[1].content_markdown.contains("26,800đ"));
        assert!(msgs[1].content_markdown.contains(INTERRUPTED_TURN_NOTE_VI));

        let sessions = store.list_companion_chat_sessions(20).unwrap();
        let found = sessions
            .iter()
            .find(|s| s.session_key == thread.session_key)
            .expect("custom thread present");
        assert_eq!(found.message_count, 2);
        assert!(
            found.title.contains("Flip-Zone của HPG"),
            "Placeholder title must auto-upgrade from recovered user prompt, got: {}",
            found.title
        );
        assert!(
            sessions
                .iter()
                .all(|s| !s.session_key.starts_with("blind:")),
            "Blind checkpoint must never appear in session list"
        );
    }
}
