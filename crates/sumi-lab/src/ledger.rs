use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{LabError, LabResult};

pub const GENESIS_PREV_SHA256: &str =
    "0000000000000000000000000000000000000000000000000000000000000000";

/// Resolves `SUMI_LAB_HOME` cross-platform (`explicit --lab-dir` > `SUMI_LAB_HOME` env >
/// sibling workspace `research/quant-lab` > `<HOME>/workspace/research/quant-lab` > `<SUMI_DATA_DIR>/quant-lab`),
/// avoiding any hardcoded developer username on Windows PC or Linux/macOS.
#[must_use]
pub fn resolve_lab_home(explicit: Option<&Path>) -> PathBuf {
    if let Some(p) = explicit {
        return p.to_path_buf();
    }
    if let Ok(env_val) = std::env::var("SUMI_LAB_HOME") {
        let trimmed = env_val.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    if let Some(ws_research) = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .map(|ws| ws.join("research").join("quant-lab"))
        && ws_research.exists()
    {
        return ws_research;
    }
    let home_ws = sumi_data::user_home_dir()
        .join("workspace")
        .join("research")
        .join("quant-lab");
    if home_ws.exists() {
        return home_ws;
    }
    sumi_data::sumi_data_dir().join("quant-lab")
}

/// Computes lowercase hex `SHA-256` of raw bytes.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedgerEventKind {
    Registered,
    AblationCompleted,
    BranchKilled,
    PassedPreHoldout,
    HoldoutUnsealed,
    HoldoutEvaluated,
    Promoted,
}

impl LedgerEventKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Registered => "registered",
            Self::AblationCompleted => "ablation_completed",
            Self::BranchKilled => "branch_killed",
            Self::PassedPreHoldout => "passed_pre_holdout",
            Self::HoldoutUnsealed => "holdout_unsealed",
            Self::HoldoutEvaluated => "holdout_evaluated",
            Self::Promoted => "promoted",
        }
    }

    #[must_use]
    pub const fn counts_toward_family_trials(self) -> bool {
        matches!(self, Self::BranchKilled | Self::PassedPreHoldout)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LedgerEntryPayloadV1 {
    pub seq: u64,
    pub timestamp_utc: String,
    pub event_kind: LedgerEventKind,
    pub lineage_id: String,
    pub family_slug: String,
    pub spec_sha256: String,
    #[serde(default)]
    pub dataset_sha256: Option<String>,
    #[serde(default)]
    pub candidate_sha256: Option<String>,
    pub batch_trials: usize,
    pub cumulative_family_trials: usize,
    pub status: String,
    #[serde(default)]
    pub failed_gate: Option<u8>,
    #[serde(default)]
    pub contaminated_holdout: bool,
    pub fox_postmortem_note: String,
    #[serde(default)]
    pub metrics_summary: Option<serde_json::Value>,
    pub prev_entry_sha256: String,
}

impl LedgerEntryPayloadV1 {
    pub fn compute_sha256(&self) -> LabResult<String> {
        let canonical = serde_json::to_vec(self)?;
        Ok(sha256_hex(&canonical))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LedgerEntryV1 {
    #[serde(flatten)]
    pub payload: LedgerEntryPayloadV1,
    pub entry_sha256: String,
}

#[derive(Debug, Clone)]
pub struct NewLedgerEvent {
    pub event_kind: LedgerEventKind,
    pub lineage_id: String,
    pub family_slug: String,
    pub spec_sha256: String,
    pub dataset_sha256: Option<String>,
    pub candidate_sha256: Option<String>,
    pub batch_trials: usize,
    pub status: String,
    pub failed_gate: Option<u8>,
    pub contaminated_holdout: bool,
    pub fox_postmortem_note: String,
    pub metrics_summary: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LedgerAuditSummary {
    pub ledger_path: String,
    pub chain_valid: bool,
    pub total_entries: usize,
    pub head_sha256: String,
    pub cumulative_trials_by_family: BTreeMap<String, usize>,
    pub entries: Vec<LedgerEntryV1>,
}

/// Immutable append-only hash-chained research ledger (`<lab_dir>/ledger/research_ledger.jsonl`).
pub struct ResearchLedger {
    lab_dir: PathBuf,
    ledger_path: PathBuf,
    entries: Vec<LedgerEntryV1>,
}

impl ResearchLedger {
    pub fn open(lab_dir: impl AsRef<Path>) -> LabResult<Self> {
        let lab_dir = lab_dir.as_ref().to_path_buf();
        let ledger_dir = lab_dir.join("ledger");
        fs::create_dir_all(&ledger_dir)?;
        let ledger_path = ledger_dir.join("research_ledger.jsonl");

        let mut entries = Vec::new();
        if ledger_path.is_file() {
            let file = File::open(&ledger_path)?;
            let reader = BufReader::new(file);
            for (idx, line_res) in reader.lines().enumerate() {
                let line = line_res?;
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let entry: LedgerEntryV1 = serde_json::from_str(trimmed).map_err(|e| {
                    LabError::LedgerIntegrityFailure(format!("line {} invalid JSON: {e}", idx + 1))
                })?;
                entries.push(entry);
            }
        }

        let ledger = Self {
            lab_dir,
            ledger_path,
            entries,
        };
        ledger.verify_chain()?;
        Ok(ledger)
    }

    #[must_use]
    pub fn lab_dir(&self) -> &Path {
        &self.lab_dir
    }

    #[must_use]
    pub fn ledger_path(&self) -> &Path {
        &self.ledger_path
    }

    #[must_use]
    pub fn entries(&self) -> &[LedgerEntryV1] {
        &self.entries
    }

    #[must_use]
    pub fn head_sha256(&self) -> String {
        self.entries.last().map_or_else(
            || GENESIS_PREV_SHA256.to_owned(),
            |e| e.entry_sha256.clone(),
        )
    }

    /// Verifies cryptographic hash-chain continuity (`prev_entry_sha256` & `entry_sha256`) and monotonic `seq`.
    pub fn verify_chain(&self) -> LabResult<()> {
        let mut expected_prev = GENESIS_PREV_SHA256;
        let mut family_totals: BTreeMap<&str, usize> = BTreeMap::new();
        for (idx, entry) in self.entries.iter().enumerate() {
            let expected_seq = (idx + 1) as u64;
            if entry.payload.seq != expected_seq {
                return Err(LabError::LedgerIntegrityFailure(format!(
                    "non-monotonic sequence at index {idx}: expected {expected_seq}, got {}",
                    entry.payload.seq
                )));
            }
            if entry.payload.prev_entry_sha256 != expected_prev {
                return Err(LabError::LedgerIntegrityFailure(format!(
                    "broken prev_entry_sha256 chain at seq {expected_seq}: expected {expected_prev}, got {}",
                    entry.payload.prev_entry_sha256
                )));
            }
            let recomputed = entry.payload.compute_sha256()?;
            if recomputed != entry.entry_sha256 {
                return Err(LabError::LedgerIntegrityFailure(format!(
                    "tampered entry_sha256 at seq {expected_seq}: expected {recomputed}, got {}",
                    entry.entry_sha256
                )));
            }
            let fam_acc = family_totals
                .entry(entry.payload.family_slug.as_str())
                .or_insert(0);
            if entry.payload.event_kind.counts_toward_family_trials() {
                *fam_acc = fam_acc.saturating_add(entry.payload.batch_trials);
            }
            if entry.payload.cumulative_family_trials < *fam_acc {
                return Err(LabError::LedgerIntegrityFailure(format!(
                    "non-monotonic cumulative_family_trials at seq {expected_seq}: got {}, expected >= {}",
                    entry.payload.cumulative_family_trials, *fam_acc
                )));
            }
            expected_prev = &entry.entry_sha256;
        }
        Ok(())
    }

    /// Returns cumulative trials `M_total` already executed in prior runs for `family_slug`.
    #[must_use]
    pub fn cumulative_trials_for_family(&self, family_slug: &str) -> usize {
        self.entries
            .iter()
            .filter(|e| {
                e.payload.family_slug == family_slug
                    && e.payload.event_kind.counts_toward_family_trials()
            })
            .map(|e| e.payload.batch_trials)
            .fold(0_usize, usize::saturating_add)
    }

    #[must_use]
    pub fn cumulative_trials_map(&self) -> BTreeMap<String, usize> {
        let mut out = BTreeMap::new();
        for e in &self.entries {
            let slot = out.entry(e.payload.family_slug.clone()).or_insert(0_usize);
            if e.payload.event_kind.counts_toward_family_trials() {
                *slot = slot.saturating_add(e.payload.batch_trials);
            }
        }
        out
    }

    /// Ensures `lineage_id` is pre-registered and its `spec_sha256` has not been mutated post-registration.
    pub fn ensure_registered(&self, lineage_id: &str, spec_sha256: &str) -> LabResult<()> {
        let reg = self
            .entries
            .iter()
            .find(|e| {
                e.payload.lineage_id == lineage_id
                    && e.payload.event_kind == LedgerEventKind::Registered
            })
            .ok_or_else(|| LabError::LineageNotRegistered {
                lineage_id: lineage_id.to_owned(),
            })?;
        if reg.payload.spec_sha256 != spec_sha256 {
            return Err(LabError::SpecSha256Mismatch {
                lineage_id: lineage_id.to_owned(),
                registered_sha256: reg.payload.spec_sha256.clone(),
                current_sha256: spec_sha256.to_owned(),
            });
        }
        Ok(())
    }

    /// Returns the most recent `Registered` entry for `lineage_id` if already registered.
    #[must_use]
    pub fn find_registration(&self, lineage_id: &str) -> Option<&LedgerEntryV1> {
        self.entries.iter().find(|e| {
            e.payload.lineage_id == lineage_id
                && e.payload.event_kind == LedgerEventKind::Registered
        })
    }

    /// Finds a `PassedPreHoldout` entry matching `(lineage_id, candidate_sha256)`.
    #[must_use]
    pub fn find_passed_pre_holdout(
        &self,
        lineage_id: &str,
        candidate_sha256: &str,
    ) -> Option<&LedgerEntryV1> {
        self.entries.iter().rev().find(|e| {
            e.payload.lineage_id == lineage_id
                && e.payload.event_kind == LedgerEventKind::PassedPreHoldout
                && e.payload.candidate_sha256.as_deref() == Some(candidate_sha256)
        })
    }

    /// Returns the first `HoldoutUnsealed` entry ever recorded for `lineage_id`, if any.
    #[must_use]
    pub fn find_first_holdout_burn(&self, lineage_id: &str) -> Option<&LedgerEntryV1> {
        self.entries.iter().find(|e| {
            e.payload.lineage_id == lineage_id
                && e.payload.event_kind == LedgerEventKind::HoldoutUnsealed
        })
    }

    /// Appends a new event and `fsync`s (`File::sync_all`) immediately before returning.
    pub fn append_and_fsync(&mut self, ev: NewLedgerEvent) -> LabResult<LedgerEntryV1> {
        let prev_sha = self.head_sha256();
        let next_seq = (self.entries.len() + 1) as u64;
        let prior_trials = self.cumulative_trials_for_family(&ev.family_slug);
        let cumulative_family_trials = if ev.event_kind.counts_toward_family_trials() {
            prior_trials.saturating_add(ev.batch_trials)
        } else {
            prior_trials
        };

        let payload = LedgerEntryPayloadV1 {
            seq: next_seq,
            timestamp_utc: Utc::now().to_rfc3339(),
            event_kind: ev.event_kind,
            lineage_id: ev.lineage_id,
            family_slug: ev.family_slug,
            spec_sha256: ev.spec_sha256,
            dataset_sha256: ev.dataset_sha256,
            candidate_sha256: ev.candidate_sha256,
            batch_trials: ev.batch_trials,
            cumulative_family_trials,
            status: ev.status,
            failed_gate: ev.failed_gate,
            contaminated_holdout: ev.contaminated_holdout,
            fox_postmortem_note: ev.fox_postmortem_note,
            metrics_summary: ev.metrics_summary,
            prev_entry_sha256: prev_sha,
        };
        let entry_sha256 = payload.compute_sha256()?;
        let entry = LedgerEntryV1 {
            payload,
            entry_sha256,
        };

        let mut line = serde_json::to_vec(&entry)?;
        line.push(b'\n');

        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.ledger_path)?;
        file.write_all(&line)?;
        file.flush()?;
        file.sync_all()?;

        self.entries.push(entry.clone());
        Ok(entry)
    }

    #[must_use]
    pub fn query_audit(
        &self,
        family_filter: Option<&str>,
        status_filter: Option<&str>,
    ) -> LedgerAuditSummary {
        let filtered: Vec<LedgerEntryV1> = self
            .entries
            .iter()
            .filter(|e| {
                family_filter.is_none_or(|f| e.payload.family_slug == f)
                    && status_filter.is_none_or(|s| {
                        e.payload.status.eq_ignore_ascii_case(s)
                            || e.payload.event_kind.as_str().eq_ignore_ascii_case(s)
                    })
            })
            .cloned()
            .collect();

        LedgerAuditSummary {
            ledger_path: self.ledger_path.display().to_string(),
            chain_valid: self.verify_chain().is_ok(),
            total_entries: self.entries.len(),
            head_sha256: self.head_sha256(),
            cumulative_trials_by_family: self.cumulative_trials_map(),
            entries: filtered,
        }
    }
}
