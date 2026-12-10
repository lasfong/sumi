//! `0-LLM Deterministic Financial Skill Curator` for `Sumi Agent` (`Hermes @ 2944df72` `curator.py`
//! adapted to pure deterministic Rust + SQLite sidecar `skill_curator_telemetry`).
//!
//! Invariants:
//! - Consumes **0 LLM tokens** and **0 background `agy acp` calls**.
//! - All `14` `EMBEDDED_CANONICAL_SKILLS` are **100% immune** (`is_canonical = true, pinned = true, curator_state = 'active'`).
//! - Implements **deferred first pass** on initial learned-skill discovery, deterministic
//!   `active -> stale -> archived` decay, `pinned` immunity, and 1-call `restore`.
//! - Read-only checks (`load_archived_learned_skill_set_readonly`) execute with **0-byte disk writes**
//!   under `SUMI_MCP_READONLY=1` (`[B6]/[N1]`).

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use chrono::NaiveDate;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::{
    AgentMemoryError, EMBEDDED_CANONICAL_SKILLS, MemoryResult, SumiAgentMemoryStore,
    sqlite_table_exists,
};

pub const STALE_UNUSED_DAYS: i64 = 30;
pub const ARCHIVE_AFTER_STALE_DAYS: i64 = 30;
pub const MIN_POST_APPROVAL_EVALS_FOR_DECAY: i64 = 3;
pub const MIN_POST_APPROVAL_WIN_RATE: f64 = 0.34;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SumiSkillCuratorTelemetry {
    pub skill_name: String,
    pub is_canonical: bool,
    pub use_count: i64,
    pub last_used_as_of: Option<String>,
    pub post_approval_eval_count: i64,
    pub post_approval_win_count: i64,
    pub pinned: bool,
    /// `"active"` | `"stale"` | `"archived"`
    pub curator_state: String,
    pub stale_reason: Option<String>,
    pub first_seen_as_of: String,
    pub state_changed_as_of: String,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SumiSkillCuratorPassReport {
    pub as_of_date: String,
    pub canonical_protected_count: usize,
    pub newly_registered_count: usize,
    pub active_learned_count: usize,
    pub transitioned_to_stale: Vec<String>,
    pub transitioned_to_archived: Vec<String>,
}

#[must_use]
pub fn is_canonical_sumi_skill(skill_name: &str) -> bool {
    let norm = skill_name.trim().to_ascii_lowercase();
    EMBEDDED_CANONICAL_SKILLS.iter().any(|(c, _)| *c == norm)
}

fn days_between_iso(earlier_iso: &str, later_iso: &str) -> i64 {
    let Ok(d1) = NaiveDate::parse_from_str(earlier_iso.trim(), "%Y-%m-%d") else {
        return 0;
    };
    let Ok(d2) = NaiveDate::parse_from_str(later_iso.trim(), "%Y-%m-%d") else {
        return 0;
    };
    (d2 - d1).num_days()
}

fn row_to_telemetry(r: &rusqlite::Row<'_>) -> rusqlite::Result<SumiSkillCuratorTelemetry> {
    Ok(SumiSkillCuratorTelemetry {
        skill_name: r.get(0)?,
        is_canonical: r.get::<_, i64>(1)? != 0,
        use_count: r.get(2)?,
        last_used_as_of: r.get(3)?,
        post_approval_eval_count: r.get(4)?,
        post_approval_win_count: r.get(5)?,
        pinned: r.get::<_, i64>(6)? != 0,
        curator_state: r.get(7)?,
        stale_reason: r.get(8)?,
        first_seen_as_of: r.get(9)?,
        state_changed_as_of: r.get(10)?,
        updated_at_ms: r.get(11)?,
    })
}

/// Strictly read-only (`0-byte` disk mutation, `chmod 0555` safe) lookup of archived learned skills.
#[must_use]
pub fn load_archived_learned_skill_set_readonly(brain_dir: &Path) -> HashSet<String> {
    let db_path = brain_dir.join("sumi_agent_memory.sqlite");
    if !db_path.is_file() {
        return HashSet::new();
    }
    let Ok(conn) = sumi_data::open_sqlite_readonly_zero_mutation(&db_path, 2_000) else {
        return HashSet::new();
    };
    if !sqlite_table_exists(&conn, "skill_curator_telemetry").unwrap_or(false) {
        return HashSet::new();
    }
    let Ok(mut stmt) = conn.prepare(
        "SELECT skill_name FROM skill_curator_telemetry \
         WHERE is_canonical = 0 AND pinned = 0 AND curator_state = 'archived'",
    ) else {
        return HashSet::new();
    };
    let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) else {
        return HashSet::new();
    };
    rows.flatten()
        .filter(|name| !is_canonical_sumi_skill(name))
        .collect()
}

impl SumiAgentMemoryStore {
    pub fn get_skill_curator_telemetry(
        &self,
        skill_name: &str,
    ) -> MemoryResult<Option<SumiSkillCuratorTelemetry>> {
        let conn = self.connect()?;
        if !sqlite_table_exists(&conn, "skill_curator_telemetry")? {
            return Ok(None);
        }
        conn.query_row(
            "SELECT skill_name, is_canonical, use_count, last_used_as_of, \
                    post_approval_eval_count, post_approval_win_count, pinned, curator_state, \
                    stale_reason, first_seen_as_of, state_changed_as_of, updated_at_ms \
             FROM skill_curator_telemetry WHERE skill_name = ?1",
            params![skill_name.trim()],
            row_to_telemetry,
        )
        .optional()
        .map_err(AgentMemoryError::from)
    }

    pub fn list_skill_curator_telemetry(&self) -> MemoryResult<Vec<SumiSkillCuratorTelemetry>> {
        let conn = self.connect()?;
        if !sqlite_table_exists(&conn, "skill_curator_telemetry")? {
            return Ok(Vec::new());
        }
        let mut stmt = conn.prepare(
            "SELECT skill_name, is_canonical, use_count, last_used_as_of, \
                    post_approval_eval_count, post_approval_win_count, pinned, curator_state, \
                    stale_reason, first_seen_as_of, state_changed_as_of, updated_at_ms \
             FROM skill_curator_telemetry \
             ORDER BY is_canonical DESC, pinned DESC, skill_name ASC",
        )?;
        let rows = stmt.query_map([], row_to_telemetry)?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(AgentMemoryError::from)
    }

    pub fn run_deterministic_skill_curator(
        &self,
        as_of_date: &str,
        now_ms: i64,
    ) -> MemoryResult<SumiSkillCuratorPassReport> {
        let clean_as_of = as_of_date.trim();
        let conn = self.connect()?;
        let mut report = SumiSkillCuratorPassReport {
            as_of_date: clean_as_of.to_owned(),
            canonical_protected_count: EMBEDDED_CANONICAL_SKILLS.len(),
            ..Default::default()
        };

        // 1. Enforce 100% immunity on all 14 Canonical Skills
        for (canonical_slug, _) in EMBEDDED_CANONICAL_SKILLS {
            conn.execute(
                "INSERT INTO skill_curator_telemetry \
                 (skill_name, is_canonical, use_count, last_used_as_of, post_approval_eval_count, \
                  post_approval_win_count, pinned, curator_state, stale_reason, first_seen_as_of, \
                  state_changed_as_of, updated_at_ms) \
                 VALUES (?1, 1, 0, NULL, 0, 0, 1, 'active', NULL, ?2, ?2, ?3) \
                 ON CONFLICT(skill_name) DO UPDATE SET \
                   is_canonical = 1, \
                   pinned = 1, \
                   curator_state = 'active', \
                   stale_reason = NULL",
                params![canonical_slug, clean_as_of, now_ms],
            )?;
        }

        // 2. Discover on-disk approved Learned Skills (`skills/learned/<slug>/SKILL.md`)
        let learned_dir = self.brain_dir.join("skills").join("learned");
        let mut learned_slugs: Vec<String> = Vec::new();
        if let Ok(entries) = fs::read_dir(&learned_dir) {
            for e in entries.flatten() {
                if e.path().is_dir()
                    && e.path().join("SKILL.md").is_file()
                    && let Ok(slug) = e.file_name().into_string()
                    && !is_canonical_sumi_skill(&slug)
                {
                    learned_slugs.push(slug);
                }
            }
        }
        learned_slugs.sort();

        for slug in learned_slugs {
            let existing: Option<SumiSkillCuratorTelemetry> = conn
                .query_row(
                    "SELECT skill_name, is_canonical, use_count, last_used_as_of, \
                            post_approval_eval_count, post_approval_win_count, pinned, curator_state, \
                            stale_reason, first_seen_as_of, state_changed_as_of, updated_at_ms \
                     FROM skill_curator_telemetry WHERE skill_name = ?1",
                    params![slug],
                    row_to_telemetry,
                )
                .optional()?;

            let Some(existing) = existing else {
                // Deferred first pass: register newly discovered learned skill as `active`
                conn.execute(
                    "INSERT INTO skill_curator_telemetry \
                     (skill_name, is_canonical, use_count, last_used_as_of, post_approval_eval_count, \
                      post_approval_win_count, pinned, curator_state, stale_reason, first_seen_as_of, \
                      state_changed_as_of, updated_at_ms) \
                     VALUES (?1, 0, 0, NULL, 0, 0, 0, 'active', NULL, ?2, ?2, ?3)",
                    params![slug, clean_as_of, now_ms],
                )?;
                report.newly_registered_count += 1;
                report.active_learned_count += 1;
                continue;
            };

            if existing.pinned || existing.is_canonical {
                if existing.curator_state != "active" {
                    conn.execute(
                        "UPDATE skill_curator_telemetry \
                         SET curator_state = 'active', stale_reason = NULL, state_changed_as_of = ?2, updated_at_ms = ?3 \
                         WHERE skill_name = ?1",
                        params![slug, clean_as_of, now_ms],
                    )?;
                }
                report.active_learned_count += 1;
                continue;
            }

            let ref_date = existing
                .last_used_as_of
                .as_deref()
                .unwrap_or(&existing.first_seen_as_of);
            let unused_days = days_between_iso(ref_date, clean_as_of);
            let low_win_rate = existing.post_approval_eval_count
                >= MIN_POST_APPROVAL_EVALS_FOR_DECAY
                && ((existing.post_approval_win_count as f64)
                    / (existing.post_approval_eval_count as f64))
                    < MIN_POST_APPROVAL_WIN_RATE;

            match existing.curator_state.as_str() {
                "active" => {
                    let reason = if low_win_rate {
                        Some("win_rate_decay")
                    } else if unused_days >= STALE_UNUSED_DAYS {
                        Some("unused_30d")
                    } else {
                        None
                    };
                    if let Some(r) = reason {
                        conn.execute(
                            "UPDATE skill_curator_telemetry \
                             SET curator_state = 'stale', stale_reason = ?2, state_changed_as_of = ?3, updated_at_ms = ?4 \
                             WHERE skill_name = ?1",
                            params![slug, r, clean_as_of, now_ms],
                        )?;
                        report.transitioned_to_stale.push(slug);
                    } else {
                        report.active_learned_count += 1;
                    }
                }
                "stale" => {
                    let days_in_stale =
                        days_between_iso(&existing.state_changed_as_of, clean_as_of);
                    if days_in_stale >= ARCHIVE_AFTER_STALE_DAYS
                        || unused_days >= (STALE_UNUSED_DAYS + ARCHIVE_AFTER_STALE_DAYS)
                    {
                        conn.execute(
                            "UPDATE skill_curator_telemetry \
                             SET curator_state = 'archived', state_changed_as_of = ?2, updated_at_ms = ?3 \
                             WHERE skill_name = ?1",
                            params![slug, clean_as_of, now_ms],
                        )?;
                        report.transitioned_to_archived.push(slug);
                    }
                }
                _ => {}
            }
        }

        Ok(report)
    }

    pub fn record_skill_usage(
        &self,
        skill_name: &str,
        as_of_date: &str,
        now_ms: i64,
    ) -> MemoryResult<SumiSkillCuratorTelemetry> {
        let clean = skill_name.trim();
        let canonical = is_canonical_sumi_skill(clean);
        let clean_as_of = as_of_date.trim();
        let conn = self.connect()?;
        conn.execute(
            "INSERT INTO skill_curator_telemetry \
             (skill_name, is_canonical, use_count, last_used_as_of, post_approval_eval_count, \
              post_approval_win_count, pinned, curator_state, stale_reason, first_seen_as_of, \
              state_changed_as_of, updated_at_ms) \
             VALUES (?1, ?2, 1, ?3, 0, 0, ?2, 'active', NULL, ?3, ?3, ?4) \
             ON CONFLICT(skill_name) DO UPDATE SET \
               use_count = skill_curator_telemetry.use_count + 1, \
               last_used_as_of = CASE \
                   WHEN skill_curator_telemetry.last_used_as_of IS NULL OR excluded.last_used_as_of > skill_curator_telemetry.last_used_as_of \
                   THEN excluded.last_used_as_of \
                   ELSE skill_curator_telemetry.last_used_as_of \
               END, \
               curator_state = CASE WHEN skill_curator_telemetry.curator_state = 'stale' THEN 'active' ELSE skill_curator_telemetry.curator_state END, \
               stale_reason = CASE WHEN skill_curator_telemetry.curator_state = 'stale' THEN NULL ELSE skill_curator_telemetry.stale_reason END, \
               updated_at_ms = excluded.updated_at_ms",
            params![clean, i64::from(canonical), clean_as_of, now_ms],
        )?;
        self.get_skill_curator_telemetry(clean)?.ok_or_else(|| {
            AgentMemoryError::NotFound(format!("Missing curator telemetry for `{clean}`"))
        })
    }

    pub fn record_skill_post_approval_outcome(
        &self,
        skill_name: &str,
        won: bool,
        as_of_date: &str,
        now_ms: i64,
    ) -> MemoryResult<SumiSkillCuratorTelemetry> {
        let clean = skill_name.trim();
        let canonical = is_canonical_sumi_skill(clean);
        let clean_as_of = as_of_date.trim();
        let win_inc = i64::from(won);
        let conn = self.connect()?;
        conn.execute(
            "INSERT INTO skill_curator_telemetry \
             (skill_name, is_canonical, use_count, last_used_as_of, post_approval_eval_count, \
              post_approval_win_count, pinned, curator_state, stale_reason, first_seen_as_of, \
              state_changed_as_of, updated_at_ms) \
             VALUES (?1, ?2, 0, NULL, 1, ?3, ?2, 'active', NULL, ?4, ?4, ?5) \
             ON CONFLICT(skill_name) DO UPDATE SET \
               post_approval_eval_count = skill_curator_telemetry.post_approval_eval_count + 1, \
               post_approval_win_count = skill_curator_telemetry.post_approval_win_count + ?3, \
               updated_at_ms = excluded.updated_at_ms",
            params![clean, i64::from(canonical), win_inc, clean_as_of, now_ms],
        )?;
        self.get_skill_curator_telemetry(clean)?.ok_or_else(|| {
            AgentMemoryError::NotFound(format!("Missing curator telemetry for `{clean}`"))
        })
    }

    pub fn set_learned_skill_pinned(
        &self,
        skill_name: &str,
        pinned: bool,
        as_of_date: &str,
        now_ms: i64,
    ) -> MemoryResult<SumiSkillCuratorTelemetry> {
        let clean = skill_name.trim();
        if is_canonical_sumi_skill(clean) && !pinned {
            return Err(AgentMemoryError::ConstitutionViolation(format!(
                "Canonical skill `{clean}` is permanently protected and cannot be unpinned"
            )));
        }
        let effective_pin = pinned || is_canonical_sumi_skill(clean);
        let clean_as_of = as_of_date.trim();
        let conn = self.connect()?;
        conn.execute(
            "INSERT INTO skill_curator_telemetry \
             (skill_name, is_canonical, use_count, last_used_as_of, post_approval_eval_count, \
              post_approval_win_count, pinned, curator_state, stale_reason, first_seen_as_of, \
              state_changed_as_of, updated_at_ms) \
             VALUES (?1, ?2, 0, NULL, 0, 0, ?3, 'active', NULL, ?4, ?4, ?5) \
             ON CONFLICT(skill_name) DO UPDATE SET \
               pinned = ?3, \
               curator_state = CASE WHEN ?3 = 1 THEN 'active' ELSE skill_curator_telemetry.curator_state END, \
               stale_reason = CASE WHEN ?3 = 1 THEN NULL ELSE skill_curator_telemetry.stale_reason END, \
               updated_at_ms = excluded.updated_at_ms",
            params![
                clean,
                i64::from(is_canonical_sumi_skill(clean)),
                i64::from(effective_pin),
                clean_as_of,
                now_ms
            ],
        )?;
        self.get_skill_curator_telemetry(clean)?.ok_or_else(|| {
            AgentMemoryError::NotFound(format!("Missing curator telemetry for `{clean}`"))
        })
    }

    pub fn restore_learned_skill_from_archive(
        &self,
        skill_name: &str,
        as_of_date: &str,
        now_ms: i64,
    ) -> MemoryResult<SumiSkillCuratorTelemetry> {
        let clean = skill_name.trim();
        let clean_as_of = as_of_date.trim();
        let conn = self.connect()?;
        conn.execute(
            "INSERT INTO skill_curator_telemetry \
             (skill_name, is_canonical, use_count, last_used_as_of, post_approval_eval_count, \
              post_approval_win_count, pinned, curator_state, stale_reason, first_seen_as_of, \
              state_changed_as_of, updated_at_ms) \
             VALUES (?1, ?2, 0, ?3, 0, 0, 0, 'active', NULL, ?3, ?3, ?4) \
             ON CONFLICT(skill_name) DO UPDATE SET \
               curator_state = 'active', \
               stale_reason = NULL, \
               post_approval_eval_count = 0, \
               post_approval_win_count = 0, \
               last_used_as_of = ?3, \
               state_changed_as_of = ?3, \
               updated_at_ms = ?4",
            params![
                clean,
                i64::from(is_canonical_sumi_skill(clean)),
                clean_as_of,
                now_ms
            ],
        )?;
        self.get_skill_curator_telemetry(clean)?.ok_or_else(|| {
            AgentMemoryError::NotFound(format!("Missing curator telemetry for `{clean}`"))
        })
    }
}
