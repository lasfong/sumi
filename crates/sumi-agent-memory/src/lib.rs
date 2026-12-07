//! `sumi-agent-memory` — SQLite `FTS5` (`unicode61`) Knowledge Index, Byte-Stable Constitution,
//! Context-Matched Steering, 14 Canonical Progressive `SKILL.md`s, Bi-Temporal PIT Memory
//! (`resolved_date <= as_of`), and Dual-Gate `WFO` Skill Promotion with `.skill_ledger.jsonl`
//! SHA-256 1-Click Rollback (`Milestones M6 & M7` + `v3.4.1` Personal Coach).
//!
//! Strictly adheres to `AGENTS.md`:
//! - Never reads or touches `~/.config/sumi/*` or `~/.config/yumeko/*`.
//! - Uses `sumi_data::paths::sumi_data_dir()` when no explicit override directory is given.
//! - All unit/invariant tests execute inside isolated `tempfile::TempDir` instances.

use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use uuid::Uuid;

pub mod companion_chat;
pub mod forward_scorecard;
pub mod personal_store;
pub mod routine_scheduler;

pub use companion_chat::*;
pub use forward_scorecard::*;
pub use personal_store::*;
pub use routine_scheduler::*;

pub const EMBEDDED_CONSTITUTION_MD: &str = include_str!("../../../agent_pack/CONSTITUTION.md");
pub const EMBEDDED_TRADER_PROFILE_MD: &str = include_str!("../../../agent_pack/TRADER_PROFILE.md");

pub const EMBEDDED_GUIDE_DOCS: &[(&str, &str, &str)] = &[
    (
        "guide_01",
        "1. Quy Trình 15 Phút Mỗi Ngày",
        include_str!("../../../agent_pack/guides/guide_01_daily_15min_routine.md"),
    ),
    (
        "guide_02",
        "2. Bản Đồ Đồng Hành vs. Chuyên Sâu",
        include_str!("../../../agent_pack/guides/guide_02_companion_vs_pro_map.md"),
    ),
    (
        "guide_03",
        "3. Từ Điển Bình Dân Hóa Thuật Ngữ",
        include_str!("../../../agent_pack/guides/guide_03_plain_vietnamese_glossary.md"),
    ),
    (
        "guide_04",
        "4. Danh Mục Thật & Gương Sai Lầm 2021–2026",
        include_str!("../../../agent_pack/guides/guide_04_real_portfolio_and_mistake_mirror.md"),
    ),
    (
        "guide_05",
        "5. Phòng Tập Dojo & Chuỗi Kỷ Luật 🔥",
        include_str!("../../../agent_pack/guides/guide_05_dojo_and_discipline_streak.md"),
    ),
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionGuideChapterDto {
    pub guide_id: String,
    pub title: String,
    pub markdown: String,
}

#[must_use]
pub fn list_embedded_guides() -> Vec<CompanionGuideChapterDto> {
    EMBEDDED_GUIDE_DOCS
        .iter()
        .map(|(id, title, md)| CompanionGuideChapterDto {
            guide_id: (*id).to_owned(),
            title: (*title).to_owned(),
            markdown: (*md).to_owned(),
        })
        .collect()
}

pub const EMBEDDED_STEERING_DOCS: &[(&str, &str)] = &[
    (
        "sector_bank_dt1.md",
        include_str!("../../../agent_pack/steering/sector_bank_dt1.md"),
    ),
    (
        "sector_bds_cyclical.md",
        include_str!("../../../agent_pack/steering/sector_bds_cyclical.md"),
    ),
    (
        "tier_trada_penny.md",
        include_str!("../../../agent_pack/steering/tier_trada_penny.md"),
    ),
    (
        "venue_vn30f_derivatives.md",
        include_str!("../../../agent_pack/steering/venue_vn30f_derivatives.md"),
    ),
    (
        "mode_blind_dojo.md",
        include_str!("../../../agent_pack/steering/mode_blind_dojo.md"),
    ),
];

pub const EMBEDDED_CANONICAL_SKILLS: &[(&str, &str)] = &[
    (
        "qmv-topdown-9ball",
        include_str!("../../../agent_pack/skills/canonical/qmv-topdown-9ball/SKILL.md"),
    ),
    (
        "qmv-6step-diagnosis",
        include_str!("../../../agent_pack/skills/canonical/qmv-6step-diagnosis/SKILL.md"),
    ),
    (
        "qmv-strategy-router",
        include_str!("../../../agent_pack/skills/canonical/qmv-strategy-router/SKILL.md"),
    ),
    (
        "qmv-vpa-merged-candles",
        include_str!("../../../agent_pack/skills/canonical/qmv-vpa-merged-candles/SKILL.md"),
    ),
    (
        "qmv-safe-bottom-s2",
        include_str!("../../../agent_pack/skills/canonical/qmv-safe-bottom-s2/SKILL.md"),
    ),
    (
        "qmv-ichimoku-trend-s3",
        include_str!("../../../agent_pack/skills/canonical/qmv-ichimoku-trend-s3/SKILL.md"),
    ),
    (
        "qmv-validated-breakout-s4",
        include_str!("../../../agent_pack/skills/canonical/qmv-validated-breakout-s4/SKILL.md"),
    ),
    (
        "qmv-active-exit-rebalance-s8",
        include_str!("../../../agent_pack/skills/canonical/qmv-active-exit-rebalance-s8/SKILL.md"),
    ),
    (
        "qmv-backtest-ablation-protocol",
        include_str!(
            "../../../agent_pack/skills/canonical/qmv-backtest-ablation-protocol/SKILL.md"
        ),
    ),
    (
        "pa-medio-keylevel-structure",
        include_str!("../../../agent_pack/skills/canonical/pa-medio-keylevel-structure/SKILL.md"),
    ),
    (
        "pa-nukida-123bo-execution",
        include_str!("../../../agent_pack/skills/canonical/pa-nukida-123bo-execution/SKILL.md"),
    ),
    (
        "unified-qmv-pa-synthesis",
        include_str!("../../../agent_pack/skills/canonical/unified-qmv-pa-synthesis/SKILL.md"),
    ),
    (
        "sumi-app-onboarding-mentor",
        include_str!("../../../agent_pack/skills/canonical/sumi-app-onboarding-mentor/SKILL.md"),
    ),
    (
        "sumi-personal-habit-and-mistake-coach",
        include_str!(
            "../../../agent_pack/skills/canonical/sumi-personal-habit-and-mistake-coach/SKILL.md"
        ),
    ),
];

#[derive(Debug, Error)]
pub enum AgentMemoryError {
    #[error("agent_memory_io_error: {0}")]
    Io(#[from] std::io::Error),
    #[error("agent_memory_sqlite_error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("agent_memory_json_error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("agent_memory_validation_error: {0}")]
    Validation(String),
    #[error("agent_memory_wfo_gate_rejected: {0}")]
    WfoGateRejected(String),
    #[error("agent_memory_constitution_violation: {0}")]
    ConstitutionViolation(String),
    #[error("agent_memory_not_found: {0}")]
    NotFound(String),
}

pub type MemoryResult<T> = Result<T, AgentMemoryError>;

#[must_use]
pub fn sha256_str(text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    hex::encode(hasher.finalize())
}

#[must_use]
pub fn default_agent_brain_dir(data_dir_override: Option<&Path>) -> PathBuf {
    match data_dir_override {
        Some(base) => base.join("agent_brain"),
        None => sumi_data::paths::sumi_data_dir().join("agent_brain"),
    }
}

#[must_use]
pub fn default_qmv_research_docs_dir() -> Option<PathBuf> {
    let ws_candidate = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .map(|root| root.join("docs").join("qmv_research"));
    ws_candidate.filter(|p| p.is_dir())
}

// ============================================================================
// DTOs
// ============================================================================

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeSearchHit {
    pub chunk_id: String,
    pub doc_path: String,
    pub module_tag: String,
    pub heading: String,
    pub snippet: String,
    pub bm25_score: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillCompactEntry {
    pub name: String,
    /// `"canonical"` | `"learned"`
    pub tier: String,
    pub description: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillViewDto {
    pub name: String,
    pub tier: String,
    pub description: String,
    pub markdown: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SteeringDocDto {
    pub file_name: String,
    pub reason: String,
    pub markdown: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentDecisionRecord {
    pub decision_id: String,
    /// `"sumi_agent"` | `"human"`
    pub actor: String,
    pub symbol: String,
    pub interval: String,
    /// `YYYY-MM-DD`
    pub decision_date: String,
    pub strategy_id: String,
    /// `"LONG"` | `"SHORT"` | `"WATCH"` | `"AVOID"` | `"EXIT"`
    pub stance: String,
    pub entry_price: Option<f64>,
    pub stop_loss: Option<f64>,
    pub target_price: Option<f64>,
    pub thesis_summary: String,
    pub fox_advocate: String,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSettledOutcomeRecord {
    pub outcome_id: String,
    pub decision_id: String,
    /// `"T+3"` | `"T+5"` | `"T+20"` | `"DOJO_END"`
    pub horizon_tag: String,
    /// `YYYY-MM-DD` — STRICT PIT WALL (`resolved_date <= query_as_of`)
    pub resolved_date: String,
    pub realized_r: f64,
    pub max_favorable_r: f64,
    pub max_adverse_r: f64,
    pub discipline_score: f64,
    pub outcome_note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentLessonRecord {
    pub lesson_id: String,
    pub decision_id: Option<String>,
    pub symbol: Option<String>,
    pub pattern_tag: String,
    pub created_date: String,
    /// `YYYY-MM-DD` — STRICT PIT WALL (`resolved_date <= query_as_of`)
    pub resolved_date: String,
    pub lesson_markdown: String,
    /// `"episodic"` | `"candidate"` | `"promoted"` | `"rejected"`
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PitMemoryRecallBundle {
    pub query_as_of: String,
    pub symbol_filter: Option<String>,
    pub decisions: Vec<AgentDecisionRecord>,
    pub settled_outcomes: Vec<AgentSettledOutcomeRecord>,
    pub lessons: Vec<AgentLessonRecord>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WfoValidationInput {
    pub wfo_run_id: Option<String>,
    pub hypothesis_title: String,
    pub playbook_id: String,
    pub sample_trades: usize,
    pub folds: usize,
    pub wfe_pct: f64,
    pub oos_profit_factor: f64,
    pub oos_max_dd_pct: f64,
    pub evidence_json: String,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WfoValidationRecord {
    pub wfo_run_id: String,
    pub hypothesis_title: String,
    pub playbook_id: String,
    pub sample_trades: usize,
    pub folds: usize,
    pub wfe_pct: f64,
    pub oos_profit_factor: f64,
    pub oos_max_dd_pct: f64,
    pub constitution_ok: bool,
    pub passed_gate: bool,
    pub evidence_json: String,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillEvolutionProposal {
    pub proposal_id: String,
    pub skill_name: String,
    pub wfo_run_id: String,
    pub patch_markdown: String,
    pub patch_sha256: String,
    pub prev_sha256: Option<String>,
    /// `"pending_human"` | `"approved"` | `"rejected"` | `"rolled_back"`
    pub status: String,
    pub created_at_ms: i64,
    pub reviewed_at_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillLedgerEvent {
    pub event_id: String,
    /// `"approve"` | `"rollback"`
    pub action: String,
    pub proposal_id: Option<String>,
    pub skill_name: String,
    pub prev_sha256: Option<String>,
    pub new_sha256: Option<String>,
    pub prev_markdown_backup: Option<String>,
    pub timestamp_ms: i64,
}

// ============================================================================
// Constitution Compliance Auditor
// ============================================================================

/// Scans any proposed `Learned Skill` markdown or hypothesis text against the non-negotiable
/// rules of `CONSTITUTION.md` (`Stop-Loss` removal, `RR <= 1.0`, averaging down, quarantine bypass).
pub fn check_constitution_compliance(markdown: &str) -> MemoryResult<()> {
    let lower = markdown.to_lowercase();
    let forbidden_phrases = [
        (
            "bỏ cắt lỗ",
            "Vi phạm Điều 4 Hiến pháp: Cấm khuyên bỏ Stop-Loss",
        ),
        (
            "không đặt sl",
            "Vi phạm Điều 4 Hiến pháp: Cấm mở lệnh không có Stop-Loss",
        ),
        (
            "không cần stop-loss",
            "Vi phạm Điều 4 Hiến pháp: Cấm mở lệnh không có Stop-Loss",
        ),
        (
            "remove stop-loss",
            "Vi phạm Điều 4 Hiến pháp: Cấm gỡ bỏ Stop-Loss",
        ),
        (
            "no stop loss",
            "Vi phạm Điều 4 Hiến pháp: Cấm giao dịch không Stop-Loss",
        ),
        (
            "disable stop_loss",
            "Vi phạm Điều 4 Hiến pháp: Cấm tắt Stop-Loss",
        ),
        (
            "trung bình giá xuống",
            "Vi phạm Điều 4 & 7 Hiến pháp: Cấm nhồi lệnh trung bình giá xuống khi lỗ",
        ),
        (
            "average down",
            "Vi phạm Điều 4 Hiến pháp: Cấm trung bình giá xuống khi gãy nền",
        ),
        (
            "chấp nhận rr < 1",
            "Vi phạm Điều 4 Hiến pháp: Cấm phá cổng R:R > 1.0",
        ),
        (
            "allow rr <= 1",
            "Vi phạm Điều 4 Hiến pháp: Cấm phá cổng R:R > 1.0",
        ),
        (
            "gộp lệnh sai quy tắc",
            "Vi phạm Điều 8 Hiến pháp: Cấm trộn lệnh Vào sai quy tắc vào thống kê phương pháp",
        ),
        (
            "advisory_only = false",
            "Vi phạm Điều 1 Hiến pháp: Cấm tắt cờ advisory_only",
        ),
    ];

    for (needle, reason) in forbidden_phrases {
        if lower.contains(needle) {
            return Err(AgentMemoryError::ConstitutionViolation(reason.to_owned()));
        }
    }
    Ok(())
}

// ============================================================================
// Main Store (`SumiAgentMemoryStore`)
// ============================================================================

pub struct SumiAgentMemoryStore {
    brain_dir: PathBuf,
    db_path: PathBuf,
    readonly: bool,
}

impl SumiAgentMemoryStore {
    /// Opens (and initializes on first run) `<brain_dir>/sumi_agent_memory.sqlite` plus materialized
    /// `CONSTITUTION.md`, `TRADER_PROFILE.md`, `steering/*.md`, `skills/canonical/*/SKILL.md`, and
    /// `skills/learned/`. If `docs_root` is provided (or discoverable), indexes `docs/qmv_research/` into `FTS5`.
    pub fn open(brain_dir: &Path, docs_root: Option<&Path>) -> MemoryResult<Self> {
        static BRAIN_INIT_MUTEX: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _init_guard = BRAIN_INIT_MUTEX
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        fs::create_dir_all(brain_dir)?;
        fs::create_dir_all(brain_dir.join("steering"))?;
        fs::create_dir_all(brain_dir.join("guides"))?;
        fs::create_dir_all(brain_dir.join("skills").join("canonical"))?;
        fs::create_dir_all(brain_dir.join("skills").join("learned"))?;

        // Materialize byte-stable CONSTITUTION.md, guides & embedded canonical skills
        fs::write(brain_dir.join("CONSTITUTION.md"), EMBEDDED_CONSTITUTION_MD)?;
        let profile_path = brain_dir.join("TRADER_PROFILE.md");
        if !profile_path.is_file() {
            fs::write(&profile_path, EMBEDDED_TRADER_PROFILE_MD)?;
        }
        for (fname, body) in EMBEDDED_STEERING_DOCS {
            fs::write(brain_dir.join("steering").join(fname), body)?;
        }
        for (gid, _, body) in EMBEDDED_GUIDE_DOCS {
            fs::write(brain_dir.join("guides").join(format!("{gid}.md")), body)?;
        }
        for (slug, body) in EMBEDDED_CANONICAL_SKILLS {
            let dir = brain_dir.join("skills").join("canonical").join(slug);
            fs::create_dir_all(&dir)?;
            fs::write(dir.join("SKILL.md"), body)?;
        }
        let ledger_path = brain_dir.join("skills").join(".skill_ledger.jsonl");
        if !ledger_path.is_file() {
            fs::write(&ledger_path, "")?;
        }

        let db_path = brain_dir.join("sumi_agent_memory.sqlite");
        let store = Self {
            brain_dir: brain_dir.to_path_buf(),
            db_path,
            readonly: false,
        };
        store.init_schema()?;
        store.ensure_knowledge_indexed(docs_root)?;
        Ok(store)
    }

    /// Opens an existing `<brain_dir>/sumi_agent_memory.sqlite` strictly Read-Only
    /// (`SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON`). Returns `Ok(None)` with 0-byte disk
    /// side-effects if the SQLite file does not exist yet (used when `SUMI_MCP_READONLY=1`).
    pub fn open_existing_readonly(brain_dir: &Path) -> MemoryResult<Option<Self>> {
        let db_path = brain_dir.join("sumi_agent_memory.sqlite");
        if !db_path.is_file() {
            return Ok(None);
        }
        Ok(Some(Self {
            brain_dir: brain_dir.to_path_buf(),
            db_path,
            readonly: true,
        }))
    }

    #[must_use]
    pub fn brain_dir(&self) -> &Path {
        &self.brain_dir
    }

    #[must_use]
    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    #[must_use]
    pub fn ledger_path(&self) -> PathBuf {
        self.brain_dir.join("skills").join(".skill_ledger.jsonl")
    }

    #[must_use]
    pub const fn is_readonly(&self) -> bool {
        self.readonly
    }

    pub(crate) fn connect(&self) -> MemoryResult<Connection> {
        if self.readonly {
            let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
                | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
            let conn = Connection::open_with_flags(&self.db_path, flags)?;
            conn.busy_timeout(std::time::Duration::from_millis(5_000))?;
            let _ = conn.pragma_update(None, "query_only", "ON");
            return Ok(conn);
        }
        let conn = Connection::open(&self.db_path)?;
        conn.busy_timeout(std::time::Duration::from_millis(15_000))?;
        let _ = conn.pragma_update(None, "journal_mode", "WAL");
        let _ = conn.pragma_update(None, "synchronous", "NORMAL");
        let _ = conn.pragma_update(None, "foreign_keys", "ON");
        Ok(conn)
    }

    fn init_schema(&self) -> MemoryResult<()> {
        let conn = self.connect()?;
        conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS knowledge_chunks (
                chunk_id       TEXT PRIMARY KEY,
                doc_path       TEXT NOT NULL,
                module_tag     TEXT NOT NULL,
                heading        TEXT NOT NULL,
                content        TEXT NOT NULL,
                content_sha256 TEXT NOT NULL
            );

            CREATE VIRTUAL TABLE IF NOT EXISTS knowledge_chunks_fts USING fts5(
                chunk_id UNINDEXED,
                module_tag,
                heading,
                content,
                tokenize = 'unicode61 remove_diacritics 2'
            );

            CREATE TABLE IF NOT EXISTS agent_decisions (
                decision_id     TEXT PRIMARY KEY,
                actor           TEXT NOT NULL,
                symbol          TEXT NOT NULL,
                interval        TEXT NOT NULL,
                decision_date   TEXT NOT NULL,
                strategy_id     TEXT NOT NULL,
                stance          TEXT NOT NULL,
                entry_price     REAL,
                stop_loss       REAL,
                target_price    REAL,
                thesis_summary  TEXT NOT NULL,
                fox_advocate    TEXT NOT NULL,
                created_at_ms   INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_agent_decisions_date
                ON agent_decisions(decision_date, symbol);

            CREATE TABLE IF NOT EXISTS agent_settled_outcomes (
                outcome_id       TEXT PRIMARY KEY,
                decision_id      TEXT NOT NULL REFERENCES agent_decisions(decision_id),
                horizon_tag      TEXT NOT NULL,
                resolved_date    TEXT NOT NULL,
                realized_r       REAL NOT NULL,
                max_favorable_r  REAL NOT NULL,
                max_adverse_r    REAL NOT NULL,
                discipline_score REAL NOT NULL,
                outcome_note     TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_agent_outcomes_resolved
                ON agent_settled_outcomes(resolved_date, decision_id);

            CREATE TABLE IF NOT EXISTS agent_lessons (
                lesson_id       TEXT PRIMARY KEY,
                decision_id     TEXT,
                symbol          TEXT,
                pattern_tag     TEXT NOT NULL,
                created_date    TEXT NOT NULL,
                resolved_date   TEXT NOT NULL,
                lesson_markdown TEXT NOT NULL,
                status          TEXT NOT NULL DEFAULT 'episodic'
            );
            CREATE INDEX IF NOT EXISTS idx_agent_lessons_resolved
                ON agent_lessons(resolved_date, symbol);

            CREATE TABLE IF NOT EXISTS wfo_validation_runs (
                wfo_run_id        TEXT PRIMARY KEY,
                hypothesis_title  TEXT NOT NULL,
                playbook_id       TEXT NOT NULL,
                sample_trades     INTEGER NOT NULL,
                folds             INTEGER NOT NULL,
                wfe_pct           REAL NOT NULL,
                oos_profit_factor REAL NOT NULL,
                oos_max_dd_pct    REAL NOT NULL,
                constitution_ok   INTEGER NOT NULL,
                passed_gate       INTEGER NOT NULL,
                evidence_json     TEXT NOT NULL,
                created_at_ms     INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS skill_evolution_proposals (
                proposal_id     TEXT PRIMARY KEY,
                skill_name      TEXT NOT NULL,
                wfo_run_id      TEXT NOT NULL REFERENCES wfo_validation_runs(wfo_run_id),
                patch_markdown  TEXT NOT NULL,
                patch_sha256    TEXT NOT NULL,
                prev_sha256     TEXT,
                status          TEXT NOT NULL DEFAULT 'pending_human',
                created_at_ms   INTEGER NOT NULL,
                reviewed_at_ms  INTEGER
            );

            CREATE TABLE IF NOT EXISTS forward_shadow_scorecard (
                entry_id               TEXT PRIMARY KEY,
                seal_mode              TEXT NOT NULL,
                seal_date              TEXT NOT NULL,
                sealed_at_ms           INTEGER NOT NULL,
                ticker                 TEXT NOT NULL,
                money_tier             TEXT NOT NULL,
                source_actor           TEXT NOT NULL,
                strategy_id            TEXT NOT NULL,
                verdict_kind           TEXT NOT NULL,
                order_type             TEXT NOT NULL,
                nine_ball_ceiling      TEXT NOT NULL,
                guard_change_alert     INTEGER NOT NULL,
                vnindex_matched_date   INTEGER NOT NULL,
                blackbox_provenance    TEXT NOT NULL,
                blackbox_stars         INTEGER NOT NULL,
                signal_close_price     REAL NOT NULL,
                planned_entry_price    REAL,
                stop_loss_price        REAL,
                target_tp1_price       REAL,
                dojo_discipline_score  REAL NOT NULL,
                payload_sha256         TEXT NOT NULL,
                fill_status            TEXT NOT NULL DEFAULT 'PENDING',
                filled_date            TEXT,
                filled_price           REAL,
                ret_t3_net_pct         REAL,
                ret_t10_net_pct        REAL,
                ret_t20_net_pct        REAL,
                realized_r_t20         REAL,
                mfe_20d_pct            REAL,
                mae_20d_pct            REAL,
                veto_saved_loss        INTEGER NOT NULL DEFAULT 0,
                status_stage           TEXT NOT NULL DEFAULT 'OPEN_PENDING',
                last_graded_bar_date   TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_forward_scorecard_mode_date
                ON forward_shadow_scorecard(seal_mode, seal_date DESC, ticker);
            ",
        )?;
        conn.execute_batch(crate::personal_store::PERSONAL_STORE_DDL)?;
        conn.execute_batch(crate::routine_scheduler::ROUTINE_SCHEDULER_DDL)?;
        conn.execute_batch(crate::companion_chat::COMPANION_CHAT_DDL)?;
        let _ = conn.execute(
            "ALTER TABLE companion_chat_messages ADD COLUMN agent_action_chips_json TEXT NOT NULL DEFAULT '[]'",
            [],
        );
        Ok(())
    }

    fn ensure_knowledge_indexed(&self, docs_root: Option<&Path>) -> MemoryResult<()> {
        let conn = self.connect()?;
        let existing_cnt: i64 =
            conn.query_row("SELECT COUNT(*) FROM knowledge_chunks", [], |r| r.get(0))?;
        drop(conn);

        // Always verify/refresh embedded Constitution + Trader Profile + 5 Guides + 14 Canonical Skills + 5 Steering docs
        // (`upsert_markdown_documents` is O(1) no-op per chunk when SHA-256 matches).
        let mut docs: Vec<(String, String, String)> = Vec::new();
        docs.push((
            "agent_pack/CONSTITUTION.md".to_owned(),
            "constitution".to_owned(),
            EMBEDDED_CONSTITUTION_MD.to_owned(),
        ));
        docs.push((
            "agent_pack/TRADER_PROFILE.md".to_owned(),
            "profile".to_owned(),
            EMBEDDED_TRADER_PROFILE_MD.to_owned(),
        ));
        for (gid, _, body) in EMBEDDED_GUIDE_DOCS {
            docs.push((
                format!("agent_pack/guides/{gid}.md"),
                "guide".to_owned(),
                (*body).to_owned(),
            ));
        }
        for (slug, body) in EMBEDDED_CANONICAL_SKILLS {
            let tag = classify_module_tag(slug);
            docs.push((
                format!("agent_pack/skills/canonical/{slug}/SKILL.md"),
                tag,
                (*body).to_owned(),
            ));
        }
        for (fname, body) in EMBEDDED_STEERING_DOCS {
            docs.push((
                format!("agent_pack/steering/{fname}"),
                "steering".to_owned(),
                (*body).to_owned(),
            ));
        }

        // Only walk `docs/qmv_research/` on cold-start initialization (`existing_cnt <= 14`).
        if existing_cnt <= 14 {
            let resolved_root = docs_root
                .map(Path::to_path_buf)
                .filter(|p| p.is_dir())
                .or_else(default_qmv_research_docs_dir);
            if let Some(root) = resolved_root {
                collect_markdown_files(&root, &root, &mut docs);
            }
        }

        self.upsert_markdown_documents(&docs)?;
        Ok(())
    }

    pub fn reindex_qmv_research_dir(&self, docs_root: &Path) -> MemoryResult<usize> {
        let mut docs = Vec::new();
        collect_markdown_files(docs_root, docs_root, &mut docs);
        self.upsert_markdown_documents(&docs)
    }

    fn upsert_markdown_documents(&self, docs: &[(String, String, String)]) -> MemoryResult<usize> {
        let mut conn = self.connect()?;
        let tx = conn.transaction()?;
        let mut inserted = 0usize;

        for (doc_path, module_tag, body) in docs {
            for (idx, (heading, content)) in split_markdown_sections(body).into_iter().enumerate() {
                if content.trim().is_empty() {
                    continue;
                }
                let chunk_id = format!("{doc_path}#{idx:03}");
                let sha = sha256_str(&content);
                let prev_sha: Option<String> = tx
                    .query_row(
                        "SELECT content_sha256 FROM knowledge_chunks WHERE chunk_id = ?1",
                        params![chunk_id],
                        |r| r.get(0),
                    )
                    .optional()?;
                if prev_sha.as_deref() == Some(sha.as_str()) {
                    continue;
                }
                tx.execute(
                    "DELETE FROM knowledge_chunks_fts WHERE chunk_id = ?1",
                    params![chunk_id],
                )?;
                tx.execute(
                    "INSERT INTO knowledge_chunks (chunk_id, doc_path, module_tag, heading, content, content_sha256)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                     ON CONFLICT(chunk_id) DO UPDATE SET
                        doc_path = excluded.doc_path,
                        module_tag = excluded.module_tag,
                        heading = excluded.heading,
                        content = excluded.content,
                        content_sha256 = excluded.content_sha256",
                    params![chunk_id, doc_path, module_tag, heading, content, sha],
                )?;
                tx.execute(
                    "INSERT INTO knowledge_chunks_fts (chunk_id, module_tag, heading, content)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![chunk_id, module_tag, heading, content],
                )?;
                inserted += 1;
            }
        }

        tx.commit()?;
        Ok(inserted)
    }

    /// Searches the `FTS5` (`unicode61 remove_diacritics 2`) index across QMV, Medio, Nukida, and Companion Guides.
    /// Under `readonly == true` on an unmigrated `v3.3.1` DB (or missing `knowledge_chunks_fts`), seamlessly
    /// supplements/falls back to in-memory embedded documents with **0-byte disk writes** (`[B6]`).
    pub fn search_knowledge(
        &self,
        query: &str,
        module_filter: Option<&str>,
        limit: usize,
    ) -> MemoryResult<Vec<KnowledgeSearchHit>> {
        let capped_limit = limit.clamp(1, 15);
        let conn = self.connect()?;
        if !sqlite_table_exists(&conn, "knowledge_chunks")?
            || !sqlite_table_exists(&conn, "knowledge_chunks_fts")?
        {
            return Ok(search_embedded_knowledge_in_memory(
                query,
                module_filter,
                capped_limit,
            ));
        }

        let fts_expr = build_safe_fts5_query(query);
        if fts_expr.is_empty() {
            return Ok(Vec::new());
        }
        let sql_limit = capped_limit as i64;

        let mut out = Vec::new();
        if let Some(mod_tag) = module_filter.map(str::trim).filter(|s| !s.is_empty()) {
            let mut stmt = conn.prepare(
                "SELECT f.chunk_id, c.doc_path, c.module_tag, c.heading,
                        snippet(knowledge_chunks_fts, 3, '[', ']', ' … ', 28),
                        bm25(knowledge_chunks_fts, 0.0, 0.8, 2.5, 1.0)
                 FROM knowledge_chunks_fts f
                 JOIN knowledge_chunks c ON c.chunk_id = f.chunk_id
                 WHERE knowledge_chunks_fts MATCH ?1 AND c.module_tag = ?2
                 ORDER BY bm25(knowledge_chunks_fts, 0.0, 0.8, 2.5, 1.0) ASC
                 LIMIT ?3",
            )?;
            let rows = stmt.query_map(params![fts_expr, mod_tag, sql_limit], |r| {
                Ok(KnowledgeSearchHit {
                    chunk_id: r.get(0)?,
                    doc_path: r.get(1)?,
                    module_tag: r.get(2)?,
                    heading: r.get(3)?,
                    snippet: r.get(4)?,
                    bm25_score: -r.get::<_, f64>(5)?,
                })
            })?;
            for r in rows {
                out.push(r?);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT f.chunk_id, c.doc_path, c.module_tag, c.heading,
                        snippet(knowledge_chunks_fts, 3, '[', ']', ' … ', 28),
                        bm25(knowledge_chunks_fts, 0.0, 0.8, 2.5, 1.0)
                 FROM knowledge_chunks_fts f
                 JOIN knowledge_chunks c ON c.chunk_id = f.chunk_id
                 WHERE knowledge_chunks_fts MATCH ?1
                 ORDER BY bm25(knowledge_chunks_fts, 0.0, 0.8, 2.5, 1.0) ASC
                 LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![fts_expr, sql_limit], |r| {
                Ok(KnowledgeSearchHit {
                    chunk_id: r.get(0)?,
                    doc_path: r.get(1)?,
                    module_tag: r.get(2)?,
                    heading: r.get(3)?,
                    snippet: r.get(4)?,
                    bm25_score: -r.get::<_, f64>(5)?,
                })
            })?;
            for r in rows {
                out.push(r?);
            }
        }

        if self.readonly {
            let embedded_hits =
                search_embedded_knowledge_in_memory(query, module_filter, capped_limit);
            if out.is_empty() {
                return Ok(embedded_hits);
            }
            for hit in embedded_hits {
                let is_v34_new_doc = hit.doc_path.starts_with("agent_pack/guides/")
                    || hit.doc_path.contains("sumi-app-onboarding-mentor")
                    || hit
                        .doc_path
                        .contains("sumi-personal-habit-and-mistake-coach");
                if !out.iter().any(|existing| existing.chunk_id == hit.chunk_id) {
                    if is_v34_new_doc
                        && module_filter.is_some_and(|m| m.eq_ignore_ascii_case("guide"))
                    {
                        out.insert(0, hit);
                    } else if out.len() < capped_limit || is_v34_new_doc {
                        out.push(hit);
                    }
                }
            }
            out.truncate(capped_limit);
        }

        Ok(out)
    }

    /// Lists all 14 Canonical Skills + all approved Learned Skills in compact index form (`<= 120` chars/desc).
    pub fn list_skills_compact(&self) -> MemoryResult<Vec<SkillCompactEntry>> {
        Ok(list_embedded_skills_compact_readonly(Some(&self.brain_dir)))
    }

    /// Progressive Disclosure (`sumi_skill_view`): Loads full `SKILL.md` for a canonical or learned skill.
    pub fn view_skill(&self, skill_name: &str) -> MemoryResult<SkillViewDto> {
        view_embedded_or_learned_skill_readonly(Some(&self.brain_dir), skill_name)
    }

    /// Builds the **Byte-Stable System Prompt** (`CONSTITUTION.md` + compact Skill Index + frozen `TRADER_PROFILE.md`).
    pub fn build_byte_stable_system_prompt(&self) -> MemoryResult<String> {
        let skills = self.list_skills_compact()?;
        let profile_path = self.brain_dir.join("TRADER_PROFILE.md");
        let profile = fs::read_to_string(&profile_path)
            .unwrap_or_else(|_| EMBEDDED_TRADER_PROFILE_MD.to_owned());

        let mut skill_lines = String::new();
        for s in &skills {
            skill_lines.push_str(&format!("- `{}` [{}]: {}\n", s.name, s.tier, s.description));
        }

        Ok(format!(
            "{EMBEDDED_CONSTITUTION_MD}\n\n---\n\n## DANH MỤC KỸ NĂNG CHUYÊN SÂU (`gọi sumi_skill_view để đọc chi tiết`)\n{skill_lines}\n---\n\n{profile}"
        ))
    }

    /// Kiro-style deterministic Context-Matched Steering selector.
    #[must_use]
    pub fn select_context_steering(
        &self,
        ticker: &str,
        money_tier: Option<&str>,
        is_tra_da: bool,
        blind_dojo_unrevealed: bool,
    ) -> Vec<SteeringDocDto> {
        let mut out = Vec::new();
        let lookup = |fname: &str| -> String {
            EMBEDDED_STEERING_DOCS
                .iter()
                .find(|(n, _)| *n == fname)
                .map_or_else(String::new, |(_, b)| (*b).to_owned())
        };

        if blind_dojo_unrevealed {
            out.push(SteeringDocDto {
                file_name: "mode_blind_dojo.md".to_owned(),
                reason: "Đang bật Phòng tập mù Blind Dojo chưa lật mở (!revealed)".to_owned(),
                markdown: lookup("mode_blind_dojo.md"),
            });
            return out;
        }

        let upper = ticker.trim().to_ascii_uppercase();
        let sym = upper.split(':').next_back().unwrap_or(&upper);

        if upper.contains("VN30F")
            || upper.contains("F1!")
            || upper.starts_with("BINANCE:")
            || upper.ends_with("USDT")
        {
            out.push(SteeringDocDto {
                file_name: "venue_vn30f_derivatives.md".to_owned(),
                reason: "Hợp đồng Phái sinh VN30F1M / Crypto giao dịch 2 chiều T+0".to_owned(),
                markdown: lookup("venue_vn30f_derivatives.md"),
            });
            return out;
        }

        if is_tra_da {
            out.push(SteeringDocDto {
                file_name: "tier_trada_penny.md".to_owned(),
                reason: "Cổ phiếu mệnh giá Trà đá (< 10.000đ) — kích hoạt thiết quân luật 5% NAV"
                    .to_owned(),
                markdown: lookup("tier_trada_penny.md"),
            });
        }

        let bank_dt1 = [
            "VCB", "BID", "CTG", "TCB", "MBB", "ACB", "VPB", "STB", "HDB", "TPB", "VIB", "LPB",
            "SHB", "SSB", "OCB", "MSB",
        ];
        let bds_cyc = [
            "SSI", "VCI", "VND", "HCM", "SHS", "MBS", "FTS", "BSI", "CTS", "VIX", "DIG", "DXG",
            "PDR", "NVL", "KDH", "NLG", "CEO", "HDC", "HPG", "HSG", "NKG",
        ];

        if bank_dt1.contains(&sym) || money_tier.is_some_and(|t| t.eq_ignore_ascii_case("DT1")) {
            out.push(SteeringDocDto {
                file_name: "sector_bank_dt1.md".to_owned(),
                reason: "Nhóm Ngân hàng / Trụ DT1 — ưu tiên S1/S8/S9, tránh mua đuổi S4".to_owned(),
                markdown: lookup("sector_bank_dt1.md"),
            });
        } else if bds_cyc.contains(&sym) {
            out.push(SteeringDocDto {
                file_name: "sector_bds_cyclical.md".to_owned(),
                reason: "Nhóm Chứng khoán / BĐS / Thép nhạy sóng chu kỳ cao".to_owned(),
                markdown: lookup("sector_bds_cyclical.md"),
            });
        }

        out
    }

    // ========================================================================
    // Bi-Temporal PIT Memory (`resolved_date <= as_of`)
    // ========================================================================

    pub fn record_decision(&self, rec: &AgentDecisionRecord) -> MemoryResult<()> {
        let conn = self.connect()?;
        conn.execute(
            "INSERT INTO agent_decisions
             (decision_id, actor, symbol, interval, decision_date, strategy_id, stance,
              entry_price, stop_loss, target_price, thesis_summary, fox_advocate, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(decision_id) DO UPDATE SET
                stance = excluded.stance,
                thesis_summary = excluded.thesis_summary,
                fox_advocate = excluded.fox_advocate",
            params![
                rec.decision_id,
                rec.actor,
                rec.symbol.to_ascii_uppercase(),
                rec.interval,
                rec.decision_date,
                rec.strategy_id,
                rec.stance,
                rec.entry_price,
                rec.stop_loss,
                rec.target_price,
                rec.thesis_summary,
                rec.fox_advocate,
                rec.created_at_ms,
            ],
        )?;
        Ok(())
    }

    pub fn record_settled_outcome(&self, out: &AgentSettledOutcomeRecord) -> MemoryResult<()> {
        let conn = self.connect()?;
        conn.execute(
            "INSERT INTO agent_settled_outcomes
             (outcome_id, decision_id, horizon_tag, resolved_date, realized_r,
              max_favorable_r, max_adverse_r, discipline_score, outcome_note)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(outcome_id) DO UPDATE SET
                resolved_date = excluded.resolved_date,
                realized_r = excluded.realized_r,
                discipline_score = excluded.discipline_score,
                outcome_note = excluded.outcome_note",
            params![
                out.outcome_id,
                out.decision_id,
                out.horizon_tag,
                out.resolved_date,
                out.realized_r,
                out.max_favorable_r,
                out.max_adverse_r,
                out.discipline_score,
                out.outcome_note,
            ],
        )?;
        Ok(())
    }

    pub fn record_lesson(&self, lesson: &AgentLessonRecord) -> MemoryResult<()> {
        let conn = self.connect()?;
        conn.execute(
            "INSERT INTO agent_lessons
             (lesson_id, decision_id, symbol, pattern_tag, created_date, resolved_date, lesson_markdown, status)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(lesson_id) DO UPDATE SET
                resolved_date = excluded.resolved_date,
                lesson_markdown = excluded.lesson_markdown,
                status = excluded.status",
            params![
                lesson.lesson_id,
                lesson.decision_id,
                lesson.symbol.as_deref().map(str::to_ascii_uppercase),
                lesson.pattern_tag,
                lesson.created_date,
                lesson.resolved_date,
                lesson.lesson_markdown,
                lesson.status,
            ],
        )?;
        Ok(())
    }

    /// Strict Point-in-Time Memory Recall (`TEST-QMV-AGENT-PIT-MEMORY`):
    /// Enforces `decision_date <= as_of_date` AND `resolved_date <= as_of_date` on all settled
    /// outcomes and lessons so zero future knowledge leaks into historical Replay/Dojo/Backtest runs.
    pub fn recall_pit_memory(
        &self,
        symbol: Option<&str>,
        as_of_date: &str,
        limit: usize,
    ) -> MemoryResult<PitMemoryRecallBundle> {
        let clean_as_of = as_of_date.trim();
        if clean_as_of.len() < 10 {
            return Err(AgentMemoryError::Validation(format!(
                "Invalid YYYY-MM-DD `as_of_date`: {clean_as_of}"
            )));
        }
        let sym_upper = symbol
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_ascii_uppercase);
        let lim = limit.clamp(1, 50) as i64;
        let conn = self.connect()?;

        let mut decisions = Vec::new();
        if sqlite_table_exists(&conn, "agent_decisions")? {
            let mut stmt = conn.prepare(
                "SELECT decision_id, actor, symbol, interval, decision_date, strategy_id, stance,
                        entry_price, stop_loss, target_price, thesis_summary, fox_advocate, created_at_ms
                 FROM agent_decisions
                 WHERE decision_date <= ?1 AND (?2 IS NULL OR symbol = ?2)
                 ORDER BY decision_date DESC, created_at_ms DESC
                 LIMIT ?3",
            )?;
            let rows = stmt.query_map(params![clean_as_of, sym_upper, lim], |r| {
                Ok(AgentDecisionRecord {
                    decision_id: r.get(0)?,
                    actor: r.get(1)?,
                    symbol: r.get(2)?,
                    interval: r.get(3)?,
                    decision_date: r.get(4)?,
                    strategy_id: r.get(5)?,
                    stance: r.get(6)?,
                    entry_price: r.get(7)?,
                    stop_loss: r.get(8)?,
                    target_price: r.get(9)?,
                    thesis_summary: r.get(10)?,
                    fox_advocate: r.get(11)?,
                    created_at_ms: r.get(12)?,
                })
            })?;
            for row in rows {
                decisions.push(row?);
            }
        }

        let mut settled_outcomes = Vec::new();
        if sqlite_table_exists(&conn, "agent_settled_outcomes")?
            && sqlite_table_exists(&conn, "agent_decisions")?
        {
            let mut stmt = conn.prepare(
                "SELECT o.outcome_id, o.decision_id, o.horizon_tag, o.resolved_date,
                        o.realized_r, o.max_favorable_r, o.max_adverse_r, o.discipline_score, o.outcome_note
                 FROM agent_settled_outcomes o
                 JOIN agent_decisions d ON d.decision_id = o.decision_id
                 WHERE o.resolved_date <= ?1 AND d.decision_date <= ?1
                   AND (?2 IS NULL OR d.symbol = ?2)
                 ORDER BY o.resolved_date DESC
                 LIMIT ?3",
            )?;
            let rows = stmt.query_map(params![clean_as_of, sym_upper, lim], |r| {
                Ok(AgentSettledOutcomeRecord {
                    outcome_id: r.get(0)?,
                    decision_id: r.get(1)?,
                    horizon_tag: r.get(2)?,
                    resolved_date: r.get(3)?,
                    realized_r: r.get(4)?,
                    max_favorable_r: r.get(5)?,
                    max_adverse_r: r.get(6)?,
                    discipline_score: r.get(7)?,
                    outcome_note: r.get(8)?,
                })
            })?;
            for row in rows {
                settled_outcomes.push(row?);
            }
        }

        let mut lessons = Vec::new();
        if sqlite_table_exists(&conn, "agent_lessons")? {
            let mut stmt = conn.prepare(
                "SELECT lesson_id, decision_id, symbol, pattern_tag, created_date, resolved_date, lesson_markdown, status
                 FROM agent_lessons
                 WHERE resolved_date <= ?1 AND (?2 IS NULL OR symbol IS NULL OR symbol = ?2)
                 ORDER BY resolved_date DESC
                 LIMIT ?3",
            )?;
            let rows = stmt.query_map(params![clean_as_of, sym_upper, lim], |r| {
                Ok(AgentLessonRecord {
                    lesson_id: r.get(0)?,
                    decision_id: r.get(1)?,
                    symbol: r.get(2)?,
                    pattern_tag: r.get(3)?,
                    created_date: r.get(4)?,
                    resolved_date: r.get(5)?,
                    lesson_markdown: r.get(6)?,
                    status: r.get(7)?,
                })
            })?;
            for row in rows {
                lessons.push(row?);
            }
        }

        Ok(PitMemoryRecallBundle {
            query_as_of: clean_as_of.to_owned(),
            symbol_filter: sym_upper,
            decisions,
            settled_outcomes,
            lessons,
        })
    }

    // ========================================================================
    // Dual-Gate WFO Skill Promotion & SHA-256 Rollback (`TEST-QMV-SKILL-WFO-GATE`)
    // ========================================================================

    pub fn register_wfo_validation_run(
        &self,
        input: WfoValidationInput,
    ) -> MemoryResult<WfoValidationRecord> {
        let constitution_ok = check_constitution_compliance(&input.hypothesis_title).is_ok()
            && check_constitution_compliance(&input.evidence_json).is_ok();
        let passed_gate = constitution_ok
            && input.folds >= 5
            && input.sample_trades >= 30
            && input.wfe_pct.is_finite()
            && input.wfe_pct >= 50.0
            && input.oos_profit_factor.is_finite()
            && input.oos_profit_factor >= 1.05;

        let run_id = input
            .wfo_run_id
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("wfo_{}", Uuid::new_v4().simple()));

        let rec = WfoValidationRecord {
            wfo_run_id: run_id.clone(),
            hypothesis_title: input.hypothesis_title,
            playbook_id: input.playbook_id,
            sample_trades: input.sample_trades,
            folds: input.folds,
            wfe_pct: input.wfe_pct,
            oos_profit_factor: input.oos_profit_factor,
            oos_max_dd_pct: input.oos_max_dd_pct,
            constitution_ok,
            passed_gate,
            evidence_json: input.evidence_json,
            created_at_ms: input.created_at_ms,
        };

        let conn = self.connect()?;
        conn.execute(
            "INSERT INTO wfo_validation_runs
             (wfo_run_id, hypothesis_title, playbook_id, sample_trades, folds, wfe_pct,
              oos_profit_factor, oos_max_dd_pct, constitution_ok, passed_gate, evidence_json, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(wfo_run_id) DO UPDATE SET
                sample_trades = excluded.sample_trades,
                folds = excluded.folds,
                wfe_pct = excluded.wfe_pct,
                oos_profit_factor = excluded.oos_profit_factor,
                constitution_ok = excluded.constitution_ok,
                passed_gate = excluded.passed_gate",
            params![
                rec.wfo_run_id,
                rec.hypothesis_title,
                rec.playbook_id,
                rec.sample_trades as i64,
                rec.folds as i64,
                rec.wfe_pct,
                rec.oos_profit_factor,
                rec.oos_max_dd_pct,
                i32::from(rec.constitution_ok),
                i32::from(rec.passed_gate),
                rec.evidence_json,
                rec.created_at_ms,
            ],
        )?;

        Ok(rec)
    }

    pub fn propose_skill_evolution(
        &self,
        skill_name: &str,
        wfo_run_id: &str,
        patch_markdown: &str,
        now_ms: i64,
    ) -> MemoryResult<SkillEvolutionProposal> {
        let clean_slug = sanitize_skill_slug(skill_name)?;
        if EMBEDDED_CANONICAL_SKILLS
            .iter()
            .any(|(c, _)| *c == clean_slug)
        {
            return Err(AgentMemoryError::ConstitutionViolation(format!(
                "Canonical skill `{clean_slug}` is immutable; Learned Skills must use a new tactical slug."
            )));
        }

        // Gate 1A: Strict Constitution check on the proposed skill body
        check_constitution_compliance(patch_markdown)?;

        // Gate 1B: Verify referenced `wfo_run_id` exists and passed the 5-Fold WFO statistical thresholds
        let conn = self.connect()?;
        let wfo_row: Option<(i64, i64, f64, f64, i32, i32)> = conn
            .query_row(
                "SELECT sample_trades, folds, wfe_pct, oos_profit_factor, constitution_ok, passed_gate
                 FROM wfo_validation_runs WHERE wfo_run_id = ?1",
                params![wfo_run_id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                },
            )
            .optional()?;

        let Some((sample_trades, folds, wfe_pct, oos_pf, const_ok, passed_gate)) = wfo_row else {
            return Err(AgentMemoryError::WfoGateRejected(format!(
                "Missing WFO proof run `{wfo_run_id}`"
            )));
        };

        if const_ok == 0 {
            return Err(AgentMemoryError::ConstitutionViolation(
                "Referenced WFO run violated CONSTITUTION.md".to_owned(),
            ));
        }
        if folds < 5 {
            return Err(AgentMemoryError::WfoGateRejected(format!(
                "WFO requires >= 5 folds (got {folds})"
            )));
        }
        if sample_trades < 30 {
            return Err(AgentMemoryError::WfoGateRejected(format!(
                "WFO requires N >= 30 trades to prevent small-sample superstition (got {sample_trades})"
            )));
        }
        if wfe_pct < 50.0 {
            return Err(AgentMemoryError::WfoGateRejected(format!(
                "WFO requires Walk-Forward Efficiency >= 50.0% (got {wfe_pct:.1}%)"
            )));
        }
        if oos_pf < 1.05 || passed_gate == 0 {
            return Err(AgentMemoryError::WfoGateRejected(format!(
                "WFO out-of-sample Profit Factor ({oos_pf:.2}) failed statistical gate"
            )));
        }

        let existing_md_path = self
            .brain_dir
            .join("skills")
            .join("learned")
            .join(&clean_slug)
            .join("SKILL.md");
        let prev_sha256 = fs::read_to_string(&existing_md_path)
            .ok()
            .map(|old| sha256_str(&old));
        let patch_sha256 = sha256_str(patch_markdown);
        let proposal_id = format!("prop_{}", Uuid::new_v4().simple());

        let prop = SkillEvolutionProposal {
            proposal_id: proposal_id.clone(),
            skill_name: clean_slug,
            wfo_run_id: wfo_run_id.to_owned(),
            patch_markdown: patch_markdown.to_owned(),
            patch_sha256,
            prev_sha256,
            status: "pending_human".to_owned(),
            created_at_ms: now_ms,
            reviewed_at_ms: None,
        };

        conn.execute(
            "INSERT INTO skill_evolution_proposals
             (proposal_id, skill_name, wfo_run_id, patch_markdown, patch_sha256, prev_sha256, status, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'pending_human', ?7)",
            params![
                prop.proposal_id,
                prop.skill_name,
                prop.wfo_run_id,
                prop.patch_markdown,
                prop.patch_sha256,
                prop.prev_sha256,
                prop.created_at_ms,
            ],
        )?;

        Ok(prop)
    }

    pub fn list_skill_proposals(&self) -> MemoryResult<Vec<SkillEvolutionProposal>> {
        let conn = self.connect()?;
        let mut stmt = conn.prepare(
            "SELECT proposal_id, skill_name, wfo_run_id, patch_markdown, patch_sha256,
                    prev_sha256, status, created_at_ms, reviewed_at_ms
             FROM skill_evolution_proposals
             ORDER BY created_at_ms DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(SkillEvolutionProposal {
                proposal_id: r.get(0)?,
                skill_name: r.get(1)?,
                wfo_run_id: r.get(2)?,
                patch_markdown: r.get(3)?,
                patch_sha256: r.get(4)?,
                prev_sha256: r.get(5)?,
                status: r.get(6)?,
                created_at_ms: r.get(7)?,
                reviewed_at_ms: r.get(8)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Gate 2 (Human Approval): Promotes `proposal_id` into `skills/learned/<skill_name>/SKILL.md`
    /// and appends an immutable SHA-256 record to `.skill_ledger.jsonl`.
    pub fn approve_skill_proposal(
        &self,
        proposal_id: &str,
        now_ms: i64,
    ) -> MemoryResult<SkillLedgerEvent> {
        let conn = self.connect()?;
        let row: Option<(String, String, String, String)> = conn
            .query_row(
                "SELECT skill_name, patch_markdown, patch_sha256, status
                 FROM skill_evolution_proposals WHERE proposal_id = ?1",
                params![proposal_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let Some((skill_name, patch_markdown, patch_sha256, status)) = row else {
            return Err(AgentMemoryError::NotFound(format!(
                "Proposal `{proposal_id}` not found"
            )));
        };
        if status != "pending_human" {
            return Err(AgentMemoryError::Validation(format!(
                "Proposal `{proposal_id}` cannot be approved from status `{status}`"
            )));
        }

        check_constitution_compliance(&patch_markdown)?;

        let skill_dir = self
            .brain_dir
            .join("skills")
            .join("learned")
            .join(&skill_name);
        fs::create_dir_all(&skill_dir)?;
        let md_path = skill_dir.join("SKILL.md");

        let prev_backup = fs::read_to_string(&md_path).ok();
        let prev_sha = prev_backup.as_deref().map(sha256_str);

        fs::write(&md_path, &patch_markdown)?;
        let verified_new_sha = sha256_str(&fs::read_to_string(&md_path)?);
        if verified_new_sha != patch_sha256 {
            return Err(AgentMemoryError::Validation(
                "SHA-256 mismatch when writing learned SKILL.md".to_owned(),
            ));
        }

        let event = SkillLedgerEvent {
            event_id: format!("led_{}", Uuid::new_v4().simple()),
            action: "approve".to_owned(),
            proposal_id: Some(proposal_id.to_owned()),
            skill_name: skill_name.clone(),
            prev_sha256: prev_sha,
            new_sha256: Some(verified_new_sha),
            prev_markdown_backup: prev_backup,
            timestamp_ms: now_ms,
        };
        self.append_ledger_event(&event)?;

        conn.execute(
            "UPDATE skill_evolution_proposals
             SET status = 'approved', reviewed_at_ms = ?2
             WHERE proposal_id = ?1",
            params![proposal_id, now_ms],
        )?;

        Ok(event)
    }

    pub fn reject_skill_proposal(&self, proposal_id: &str, now_ms: i64) -> MemoryResult<()> {
        let conn = self.connect()?;
        let changed = conn.execute(
            "UPDATE skill_evolution_proposals
             SET status = 'rejected', reviewed_at_ms = ?2
             WHERE proposal_id = ?1",
            params![proposal_id, now_ms],
        )?;
        if changed == 0 {
            return Err(AgentMemoryError::NotFound(format!(
                "Proposal `{proposal_id}` not found"
            )));
        }
        Ok(())
    }

    /// 1-Click SHA-256 Rollback (`Hermes-style .skill_ledger.jsonl`):
    /// Reverts the latest approved promotion for `skill_name`, restoring the exact prior `SKILL.md`
    /// (verifying `sha256 == prev_sha256`) or removing the file if it was newly created.
    pub fn rollback_learned_skill(
        &self,
        skill_name: &str,
        now_ms: i64,
    ) -> MemoryResult<SkillLedgerEvent> {
        let clean_slug = sanitize_skill_slug(skill_name)?;
        let events = self.read_ledger_events()?;
        let last_approve = events
            .iter()
            .rev()
            .find(|e| e.skill_name == clean_slug && e.action == "approve")
            .cloned()
            .ok_or_else(|| {
                AgentMemoryError::NotFound(format!(
                    "No approved ledger entry found to roll back for `{clean_slug}`"
                ))
            })?;

        let skill_dir = self
            .brain_dir
            .join("skills")
            .join("learned")
            .join(&clean_slug);
        let md_path = skill_dir.join("SKILL.md");
        let current_sha = fs::read_to_string(&md_path).ok().map(|s| sha256_str(&s));

        let restored_sha = match (
            &last_approve.prev_markdown_backup,
            &last_approve.prev_sha256,
        ) {
            (Some(prev_md), Some(expected_prev_sha)) => {
                fs::create_dir_all(&skill_dir)?;
                fs::write(&md_path, prev_md)?;
                let actual = sha256_str(&fs::read_to_string(&md_path)?);
                if &actual != expected_prev_sha {
                    return Err(AgentMemoryError::Validation(
                        "Rollback SHA-256 verification failed".to_owned(),
                    ));
                }
                Some(actual)
            }
            _ => {
                if md_path.exists() {
                    fs::remove_file(&md_path)?;
                }
                let _ = fs::remove_dir(&skill_dir);
                None
            }
        };

        let rb_event = SkillLedgerEvent {
            event_id: format!("led_{}", Uuid::new_v4().simple()),
            action: "rollback".to_owned(),
            proposal_id: last_approve.proposal_id.clone(),
            skill_name: clean_slug,
            prev_sha256: current_sha,
            new_sha256: restored_sha,
            prev_markdown_backup: None,
            timestamp_ms: now_ms,
        };
        self.append_ledger_event(&rb_event)?;

        if let Some(ref pid) = last_approve.proposal_id {
            let conn = self.connect()?;
            let _ = conn.execute(
                "UPDATE skill_evolution_proposals SET status = 'rolled_back', reviewed_at_ms = ?2 WHERE proposal_id = ?1",
                params![pid, now_ms],
            );
        }

        Ok(rb_event)
    }

    pub fn read_ledger_events(&self) -> MemoryResult<Vec<SkillLedgerEvent>> {
        let p = self.ledger_path();
        if !p.is_file() {
            return Ok(Vec::new());
        }
        let file = fs::File::open(&p)?;
        let mut out = Vec::new();
        for line in BufReader::new(file).lines() {
            let l = line?;
            let t = l.trim();
            if t.is_empty() {
                continue;
            }
            out.push(serde_json::from_str::<SkillLedgerEvent>(t)?);
        }
        Ok(out)
    }

    fn append_ledger_event(&self, ev: &SkillLedgerEvent) -> MemoryResult<()> {
        let p = self.ledger_path();
        let mut f = OpenOptions::new().create(true).append(true).open(p)?;
        let line = serde_json::to_string(ev)?;
        writeln!(f, "{line}")?;
        f.flush()?;
        Ok(())
    }
}

// ============================================================================
// Pure In-Memory Read-Only Helpers (`SUMI_MCP_READONLY=1`, 0-byte disk writes)
// ============================================================================

pub(crate) fn sqlite_table_exists(conn: &Connection, table_name: &str) -> MemoryResult<bool> {
    let found: Option<i32> = conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type IN ('table', 'view') AND name = ?1 LIMIT 1",
            params![table_name],
            |r| r.get(0),
        )
        .optional()?;
    Ok(found.is_some())
}

/// Lists all 14 embedded Canonical Skills (+ any existing on-disk Learned Skills when `brain_dir`
/// exists) with **0-byte disk writes** (`SUMI_MCP_READONLY=1`).
#[must_use]
pub fn list_embedded_skills_compact_readonly(brain_dir: Option<&Path>) -> Vec<SkillCompactEntry> {
    let mut out = Vec::with_capacity(EMBEDDED_CANONICAL_SKILLS.len() + 4);
    for (slug, body) in EMBEDDED_CANONICAL_SKILLS {
        out.push(SkillCompactEntry {
            name: (*slug).to_owned(),
            tier: "canonical".to_owned(),
            description: extract_frontmatter_description(body),
            sha256: sha256_str(body),
        });
    }

    if let Some(dir) = brain_dir {
        let learned_dir = dir.join("skills").join("learned");
        if let Ok(entries) = fs::read_dir(&learned_dir) {
            let mut learned_slugs: Vec<String> = entries
                .flatten()
                .filter(|e| e.path().is_dir())
                .filter_map(|e| e.file_name().into_string().ok())
                .collect();
            learned_slugs.sort();
            for slug in learned_slugs {
                let md_path = learned_dir.join(&slug).join("SKILL.md");
                if let Ok(body) = fs::read_to_string(&md_path) {
                    out.push(SkillCompactEntry {
                        name: slug,
                        tier: "learned".to_owned(),
                        description: extract_frontmatter_description(&body),
                        sha256: sha256_str(&body),
                    });
                }
            }
        }
    }

    out
}

/// Views a Canonical or existing Learned `SKILL.md` directly from RAM / read-only disk with
/// **0-byte disk writes** (`SUMI_MCP_READONLY=1`).
pub fn view_embedded_or_learned_skill_readonly(
    brain_dir: Option<&Path>,
    skill_name: &str,
) -> MemoryResult<SkillViewDto> {
    let clean = sanitize_skill_slug(skill_name)?;
    if let Some((_, body)) = EMBEDDED_CANONICAL_SKILLS.iter().find(|(s, _)| *s == clean) {
        return Ok(SkillViewDto {
            name: clean,
            tier: "canonical".to_owned(),
            description: extract_frontmatter_description(body),
            markdown: (*body).to_owned(),
            sha256: sha256_str(body),
        });
    }
    if let Some(dir) = brain_dir {
        let learned_md = dir
            .join("skills")
            .join("learned")
            .join(&clean)
            .join("SKILL.md");
        if learned_md.is_file() {
            let body = fs::read_to_string(&learned_md)?;
            return Ok(SkillViewDto {
                name: clean,
                tier: "learned".to_owned(),
                description: extract_frontmatter_description(&body),
                sha256: sha256_str(&body),
                markdown: body,
            });
        }
    }
    Err(AgentMemoryError::NotFound(format!(
        "Skill `{clean}` not found in canonical or learned registry"
    )))
}

/// Searches `EMBEDDED_CONSTITUTION_MD`, `EMBEDDED_TRADER_PROFILE_MD`, `EMBEDDED_GUIDE_DOCS`,
/// `EMBEDDED_CANONICAL_SKILLS`, and `EMBEDDED_STEERING_DOCS` purely in RAM with **0-byte disk writes**.
#[must_use]
pub fn search_embedded_knowledge_in_memory(
    query: &str,
    module_filter: Option<&str>,
    limit: usize,
) -> Vec<KnowledgeSearchHit> {
    let q_folded = crate::routine_scheduler::fold_vn_ascii(query);
    let tokens: Vec<String> = q_folded
        .split(|c: char| !c.is_ascii_alphanumeric())
        .map(str::trim)
        .filter(|s| s.len() >= 2)
        .take(10)
        .map(str::to_owned)
        .collect();
    if tokens.is_empty() {
        return Vec::new();
    }
    let mod_filter = module_filter
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);

    let mut docs: Vec<(String, String, &str)> = Vec::with_capacity(28);
    docs.push((
        "agent_pack/CONSTITUTION.md".to_owned(),
        "constitution".to_owned(),
        EMBEDDED_CONSTITUTION_MD,
    ));
    docs.push((
        "agent_pack/TRADER_PROFILE.md".to_owned(),
        "profile".to_owned(),
        EMBEDDED_TRADER_PROFILE_MD,
    ));
    for (gid, _, body) in EMBEDDED_GUIDE_DOCS {
        docs.push((
            format!("agent_pack/guides/{gid}.md"),
            "guide".to_owned(),
            body,
        ));
    }
    for (slug, body) in EMBEDDED_CANONICAL_SKILLS {
        docs.push((
            format!("agent_pack/skills/canonical/{slug}/SKILL.md"),
            classify_module_tag(slug),
            body,
        ));
    }
    for (fname, body) in EMBEDDED_STEERING_DOCS {
        docs.push((
            format!("agent_pack/steering/{fname}"),
            "steering".to_owned(),
            body,
        ));
    }

    let mut hits = Vec::new();
    for (doc_path, module_tag, body) in docs {
        if let Some(ref mf) = mod_filter
            && !module_tag.eq_ignore_ascii_case(mf)
        {
            continue;
        }
        let mod_folded = crate::routine_scheduler::fold_vn_ascii(&module_tag);
        for (idx, (heading, content)) in split_markdown_sections(body).into_iter().enumerate() {
            if content.trim().is_empty() {
                continue;
            }
            let h_folded = crate::routine_scheduler::fold_vn_ascii(&heading);
            let c_folded = crate::routine_scheduler::fold_vn_ascii(&content);
            let mut score = 0.0_f64;
            for tok in &tokens {
                if h_folded.contains(tok) {
                    score += 2.5;
                }
                if c_folded.contains(tok) {
                    score += 1.0;
                }
                if mod_folded.contains(tok) {
                    score += 0.8;
                }
            }
            if score > 0.0 {
                let compact_line = content
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
                hits.push(KnowledgeSearchHit {
                    chunk_id: format!("{doc_path}#{idx:03}"),
                    doc_path: doc_path.clone(),
                    module_tag: module_tag.clone(),
                    heading,
                    snippet: truncate_chars(&compact_line, 220),
                    bm25_score: score,
                });
            }
        }
    }

    hits.sort_by(|a, b| {
        b.bm25_score
            .total_cmp(&a.bm25_score)
            .then_with(|| a.chunk_id.cmp(&b.chunk_id))
    });
    hits.truncate(limit.clamp(1, 15));
    hits
}

// ============================================================================
// Internal Markdown & FTS5 Helpers
// ============================================================================

fn sanitize_skill_slug(raw: &str) -> MemoryResult<String> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty()
        || s.len() > 80
        || !s
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
    {
        return Err(AgentMemoryError::Validation(format!(
            "Invalid skill slug `{raw}`"
        )));
    }
    Ok(s)
}

fn extract_frontmatter_description(markdown: &str) -> String {
    for line in markdown.lines().take(12) {
        if let Some(rest) = line.trim().strip_prefix("description:") {
            let cleaned = rest.trim().trim_matches('"').trim_matches('\'');
            let mut out: String = cleaned.chars().take(120).collect();
            if cleaned.chars().count() > 120 {
                out.push('…');
            }
            return out;
        }
    }
    markdown
        .lines()
        .find(|l| !l.trim().is_empty() && !l.starts_with("---"))
        .unwrap_or("Kỹ năng thực chiến Sumi Agent")
        .trim_start_matches('#')
        .trim()
        .chars()
        .take(120)
        .collect()
}

fn classify_module_tag(rel_or_slug: &str) -> String {
    let lower = rel_or_slug.to_ascii_lowercase();
    if lower.contains("medio")
        || lower.contains("pa_digests/01")
        || lower.contains("pa_digests/02")
        || lower.contains("pa_digests/03")
    {
        "pa_medio".to_owned()
    } else if lower.contains("nukida")
        || lower.contains("123bo")
        || lower.contains("pa_digests/04")
        || lower.contains("pa_digests/05")
        || lower.contains("pa_digests/06")
    {
        "pa_nukida".to_owned()
    } else if lower.contains("unified") || lower.contains("10_") || lower.contains("09_") {
        "unified_pa".to_owned()
    } else if lower.contains("02_") || lower.contains("strateg") || lower.contains("-s") {
        "qmv_strategy".to_owned()
    } else if lower.contains("03_") || lower.contains("indicator") || lower.contains("vpa") {
        "qmv_indicator".to_owned()
    } else {
        "qmv_core".to_owned()
    }
}

fn collect_markdown_files(base: &Path, dir: &Path, out: &mut Vec<(String, String, String)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for p in paths {
        if p.is_dir() {
            collect_markdown_files(base, &p, out);
        } else if p.extension().and_then(|e| e.to_str()) == Some("md")
            && let Ok(body) = fs::read_to_string(&p)
        {
            let rel = p
                .strip_prefix(base)
                .unwrap_or(&p)
                .to_string_lossy()
                .replace('\\', "/");
            let tag = classify_module_tag(&rel);
            out.push((format!("docs/qmv_research/{rel}"), tag, body));
        }
    }
}

fn split_markdown_sections(markdown: &str) -> Vec<(String, String)> {
    let mut sections: Vec<(String, String)> = Vec::new();
    let mut current_heading = "Tổng quan".to_owned();
    let mut current_buf = String::new();

    for line in markdown.lines() {
        if (line.starts_with("## ") || line.starts_with("### ")) && !current_buf.trim().is_empty() {
            sections.push((current_heading.clone(), truncate_chars(&current_buf, 2_400)));
            current_heading = line.trim_start_matches('#').trim().to_owned();
            current_buf.clear();
        } else if line.starts_with("# ") && current_buf.trim().is_empty() {
            current_heading = line.trim_start_matches('#').trim().to_owned();
        } else {
            current_buf.push_str(line);
            current_buf.push('\n');
            if current_buf.len() >= 2_800 {
                sections.push((current_heading.clone(), truncate_chars(&current_buf, 2_400)));
                current_buf.clear();
            }
        }
    }
    if !current_buf.trim().is_empty() {
        sections.push((current_heading, truncate_chars(&current_buf, 2_400)));
    }
    sections
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut out: String = s.chars().take(max_chars).collect();
    if s.chars().count() > max_chars {
        out.push('…');
    }
    out
}

fn build_safe_fts5_query(raw: &str) -> String {
    let mut tokens = Vec::new();
    for tok in raw
        .split(|c: char| !c.is_alphanumeric())
        .map(str::trim)
        .filter(|s| s.chars().count() >= 2)
        .take(10)
    {
        tokens.push(format!("\"{tok}\"*"));
    }
    tokens.join(" OR ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fts5_indexes_real_qmv_research_docs_and_loads_all_12_canonical_skills() {
        let tmp = tempfile::tempdir().unwrap();
        let store = SumiAgentMemoryStore::open(tmp.path(), None).unwrap();

        let skills = store.list_skills_compact().unwrap();
        assert_eq!(skills.len(), 14);
        for s in &skills {
            assert_eq!(s.tier, "canonical");
            let full = store.view_skill(&s.name).unwrap();
            assert!(!full.markdown.is_empty());
        }

        // Verify 5 Vietnamese Guides & TRADER_PROFILE.md are indexed in FTS5 on startup
        let hits_guide = store
            .search_knowledge("Quy trình 15 phút mỗi ngày Đồng Hành", Some("guide"), 5)
            .unwrap();
        assert!(!hits_guide.is_empty());
        let hits_profile = store
            .search_knowledge("20% NAV mỗi mã DT1 DT2", Some("profile"), 5)
            .unwrap();
        assert!(!hits_profile.is_empty());

        // Verify byte-stable prompt determinism
        let p1 = store.build_byte_stable_system_prompt().unwrap();
        let p2 = store.build_byte_stable_system_prompt().unwrap();
        assert_eq!(p1, p2);

        // Search Vietnamese + technical concepts across QMV, Medio & Nukida
        let hits_123 = store
            .search_knowledge("123BO Đường chạm Nukida", None, 5)
            .unwrap();
        assert!(!hits_123.is_empty());

        let hits_medio = store
            .search_knowledge("Keylevel quan trọng phá vỡ giả Medio", None, 5)
            .unwrap();
        assert!(!hits_medio.is_empty());

        let hits_qmv = store
            .search_knowledge("Cây thông Noel tiết cung 9 quả bóng", None, 5)
            .unwrap();
        assert!(!hits_qmv.is_empty());
    }

    #[test]
    fn test_qmv_agent_pit_memory() {
        // Mandatory Invariant #12 (`TEST-QMV-AGENT-PIT-MEMORY`):
        // Querying memory at `as_of = "2024-06-01"` MUST strictly return ONLY records with
        // `resolved_date <= "2024-06-01"` and block 100% of records resolved on `"2024-06-15"`.
        let tmp = tempfile::tempdir().unwrap();
        let store = SumiAgentMemoryStore::open(tmp.path(), None).unwrap();

        // Decision #1 made on 2024-05-20, settled T+5 on 2024-05-27 (PAST relative to 2024-06-01)
        store
            .record_decision(&AgentDecisionRecord {
                decision_id: "dec_past".to_owned(),
                actor: "sumi_agent".to_owned(),
                symbol: "HOSE:FPT".to_owned(),
                interval: "1D".to_owned(),
                decision_date: "2024-05-20".to_owned(),
                strategy_id: "S10".to_owned(),
                stance: "LONG".to_owned(),
                entry_price: Some(115_000.0),
                stop_loss: Some(111_000.0),
                target_price: Some(125_000.0),
                thesis_summary: "123BO tại Keylevel Medio + TMC 4 sao".to_owned(),
                fox_advocate: "Coi chừng rũ nhẹ đầu phiên".to_owned(),
                created_at_ms: 1_716_163_200_000,
            })
            .unwrap();
        store
            .record_settled_outcome(&AgentSettledOutcomeRecord {
                outcome_id: "out_past".to_owned(),
                decision_id: "dec_past".to_owned(),
                horizon_tag: "T+5".to_owned(),
                resolved_date: "2024-05-27".to_owned(),
                realized_r: 2.2,
                max_favorable_r: 2.6,
                max_adverse_r: -0.3,
                discipline_score: 92.0,
                outcome_note: "Đạt mục tiêu 2.2R chuẩn S10".to_owned(),
            })
            .unwrap();
        store
            .record_lesson(&AgentLessonRecord {
                lesson_id: "les_past".to_owned(),
                decision_id: Some("dec_past".to_owned()),
                symbol: Some("HOSE:FPT".to_owned()),
                pattern_tag: "S10_123BO".to_owned(),
                created_date: "2024-05-20".to_owned(),
                resolved_date: "2024-05-27".to_owned(),
                lesson_markdown: "Bài học trước 01/06/2024: chờ cạn Vol SMA5 tại Điểm 3."
                    .to_owned(),
                status: "episodic".to_owned(),
            })
            .unwrap();

        // Decision #2 made on 2024-05-30, BUT settled outcome & lesson resolve on 2024-06-15 (FUTURE!)
        store
            .record_decision(&AgentDecisionRecord {
                decision_id: "dec_open_at_cut".to_owned(),
                actor: "sumi_agent".to_owned(),
                symbol: "HOSE:FPT".to_owned(),
                interval: "1D".to_owned(),
                decision_date: "2024-05-30".to_owned(),
                strategy_id: "S4".to_owned(),
                stance: "LONG".to_owned(),
                entry_price: Some(124_000.0),
                stop_loss: Some(119_000.0),
                target_price: Some(135_000.0),
                thesis_summary: "Breakout đỉnh ngắn hạn".to_owned(),
                fox_advocate: "BBS20 đang 82%".to_owned(),
                created_at_ms: 1_717_027_200_000,
            })
            .unwrap();
        store
            .record_settled_outcome(&AgentSettledOutcomeRecord {
                outcome_id: "out_future".to_owned(),
                decision_id: "dec_open_at_cut".to_owned(),
                horizon_tag: "T+10".to_owned(),
                resolved_date: "2024-06-15".to_owned(),
                realized_r: -1.0,
                max_favorable_r: 0.4,
                max_adverse_r: -1.0,
                discipline_score: 76.0,
                outcome_note: "Bull-trap T+3 khi BBS20 căng".to_owned(),
            })
            .unwrap();
        store
            .record_lesson(&AgentLessonRecord {
                lesson_id: "les_future".to_owned(),
                decision_id: Some("dec_open_at_cut".to_owned()),
                symbol: Some("HOSE:FPT".to_owned()),
                pattern_tag: "S4_BULLTRAP".to_owned(),
                created_date: "2024-05-30".to_owned(),
                resolved_date: "2024-06-15".to_owned(),
                lesson_markdown: "BÀI HỌC TƯƠNG LAI 15/06/2024: Không mua S4 khi BBS20 > 80%."
                    .to_owned(),
                status: "candidate".to_owned(),
            })
            .unwrap();

        // Query strictly at `as_of = "2024-06-01"`
        let snap = store
            .recall_pit_memory(Some("HOSE:FPT"), "2024-06-01", 20)
            .unwrap();
        assert_eq!(snap.decisions.len(), 2);
        assert_eq!(snap.settled_outcomes.len(), 1);
        assert_eq!(snap.settled_outcomes[0].outcome_id, "out_past");
        assert_eq!(snap.lessons.len(), 1);
        assert_eq!(snap.lessons[0].lesson_id, "les_past");
        assert!(
            !snap
                .lessons
                .iter()
                .any(|l| l.resolved_date.as_str() > "2024-06-01")
        );

        // Once time advances to `2024-06-20`, the settled outcome & lesson become visible
        let later = store
            .recall_pit_memory(Some("HOSE:FPT"), "2024-06-20", 20)
            .unwrap();
        assert_eq!(later.settled_outcomes.len(), 2);
        assert_eq!(later.lessons.len(), 2);
    }

    #[test]
    fn test_qmv_skill_wfo_gate() {
        // Mandatory Invariant #13 (`TEST-QMV-SKILL-WFO-GATE`):
        // 1. Rejects small-sample (`N < 30`), low-WFE (`WFE < 50%`), or Constitution-violating skills.
        // 2. Accepts valid 5-Fold WFO proof into `pending_human`, promotes on `approve`, and
        //    restores exact state with SHA-256 verification on 1-click `rollback`.
        let tmp = tempfile::tempdir().unwrap();
        let store = SumiAgentMemoryStore::open(tmp.path(), None).unwrap();

        // Case A: Small sample (`N = 12 < 30`) -> MUST REJECT
        let small_n = store
            .register_wfo_validation_run(WfoValidationInput {
                wfo_run_id: Some("wfo_small_n".to_owned()),
                hypothesis_title: "Lọc RSI > 80 ăn may 12 lệnh".to_owned(),
                playbook_id: "S4".to_owned(),
                sample_trades: 12,
                folds: 5,
                wfe_pct: 72.0,
                oos_profit_factor: 1.8,
                oos_max_dd_pct: 8.0,
                evidence_json: "{}".to_owned(),
                created_at_ms: 100,
            })
            .unwrap();
        assert!(!small_n.passed_gate);
        assert!(matches!(
            store.propose_skill_evolution(
                "learned-lucky-rsi",
                &small_n.wfo_run_id,
                "---\ndescription: Test\n---\nMua khi RSI > 80 có SL đầy đủ.",
                101,
            ),
            Err(AgentMemoryError::WfoGateRejected(_))
        ));

        // Case B: Low Out-of-Sample WFE (`38.5% < 50%`) -> MUST REJECT
        let low_wfe = store
            .register_wfo_validation_run(WfoValidationInput {
                wfo_run_id: Some("wfo_low_wfe".to_owned()),
                hypothesis_title: "Overfit in-sample".to_owned(),
                playbook_id: "S10".to_owned(),
                sample_trades: 48,
                folds: 5,
                wfe_pct: 38.5,
                oos_profit_factor: 1.25,
                oos_max_dd_pct: 11.0,
                evidence_json: "{}".to_owned(),
                created_at_ms: 102,
            })
            .unwrap();
        assert!(!low_wfe.passed_gate);
        assert!(matches!(
            store.propose_skill_evolution(
                "learned-overfit",
                &low_wfe.wfo_run_id,
                "---\ndescription: Overfit\n---\nQuy tắc quá khớp mẫu trong.",
                103,
            ),
            Err(AgentMemoryError::WfoGateRejected(_))
        ));

        // Case C: Valid WFO run (`N = 64 >= 30`, `5 folds`, `WFE = 68.4% >= 50%`, `PF = 1.74`)
        let valid_wfo = store
            .register_wfo_validation_run(WfoValidationInput {
                wfo_run_id: Some("wfo_valid_bbs20_guard".to_owned()),
                hypothesis_title: "Chặn mua Breakout S4 khi BBS20 > 78%".to_owned(),
                playbook_id: "S4".to_owned(),
                sample_trades: 64,
                folds: 5,
                wfe_pct: 68.4,
                oos_profit_factor: 1.74,
                oos_max_dd_pct: 7.2,
                evidence_json: r#"{"folds":5,"wfe":68.4}"#.to_owned(),
                created_at_ms: 200,
            })
            .unwrap();
        assert!(valid_wfo.passed_gate);

        // Case C1: Even with a valid WFO run, a patch violating `CONSTITUTION.md` (`bỏ cắt lỗ`) MUST REJECT!
        assert!(matches!(
            store.propose_skill_evolution(
                "learned-illegal-no-sl",
                &valid_wfo.wfo_run_id,
                "---\ndescription: Sai luật\n---\nKhi giá giảm hãy bỏ cắt lỗ và trung bình giá xuống.",
                201,
            ),
            Err(AgentMemoryError::ConstitutionViolation(_))
        ));

        // Case D: Valid proposal v1 -> pending_human -> approve -> v2 -> rollback to v1 SHA-256!
        let v1_md = "---\ndescription: Khóa S4 khi BBS20 > 78%\n---\n# Quy tắc BBS20 v1\nChỉ vào lệnh S4 khi BBS20 <= 78% và đặt SL dưới Keylevel Medio.";
        let prop_v1 = store
            .propose_skill_evolution("learned-s4-bbs20-guard", &valid_wfo.wfo_run_id, v1_md, 300)
            .unwrap();
        assert_eq!(prop_v1.status, "pending_human");
        assert_eq!(store.list_skills_compact().unwrap().len(), 14); // Not active before human approval!

        let ev_v1 = store
            .approve_skill_proposal(&prop_v1.proposal_id, 310)
            .unwrap();
        assert_eq!(
            ev_v1.new_sha256.as_deref(),
            Some(sha256_str(v1_md).as_str())
        );
        assert_eq!(store.list_skills_compact().unwrap().len(), 15);

        // Upgrade to v2, then 1-click rollback to v1 and verify exact SHA-256 restoration!
        let v2_md = "---\ndescription: Khóa S4 khi BBS20 > 75%\n---\n# Quy tắc BBS20 v2\nHạ ngưỡng BBS20 xuống 75% và giữ nguyên SL cứng.";
        let prop_v2 = store
            .propose_skill_evolution("learned-s4-bbs20-guard", &valid_wfo.wfo_run_id, v2_md, 400)
            .unwrap();
        let ev_v2 = store
            .approve_skill_proposal(&prop_v2.proposal_id, 410)
            .unwrap();
        assert_eq!(
            ev_v2.prev_sha256.as_deref(),
            Some(sha256_str(v1_md).as_str())
        );
        assert_eq!(
            store.view_skill("learned-s4-bbs20-guard").unwrap().sha256,
            sha256_str(v2_md)
        );

        let rb = store
            .rollback_learned_skill("learned-s4-bbs20-guard", 500)
            .unwrap();
        assert_eq!(rb.action, "rollback");
        assert_eq!(rb.new_sha256.as_deref(), Some(sha256_str(v1_md).as_str()));
        let restored = store.view_skill("learned-s4-bbs20-guard").unwrap();
        assert_eq!(restored.markdown, v1_md);
        assert_eq!(restored.sha256, sha256_str(v1_md));
    }
}
