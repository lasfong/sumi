use std::fmt;

#[derive(Debug)]
pub enum LabError {
    Io(std::io::Error),
    Sqlite(rusqlite::Error),
    Data(sumi_data::DataError),
    Json(serde_json::Error),
    TomlDe(toml::de::Error),
    TomlSer(toml::ser::Error),
    InvalidSpec(String),
    LineageNotRegistered {
        lineage_id: String,
    },
    SpecSha256Mismatch {
        lineage_id: String,
        registered_sha256: String,
        current_sha256: String,
    },
    UnknownSandboxPlugin(String),
    Gate0CausalLookaheadViolation {
        plugin_id: String,
        cut_index: usize,
        bar_index: usize,
        detail: String,
    },
    LedgerIntegrityFailure(String),
    PreHoldoutNotPassed {
        lineage_id: String,
        candidate_sha256: String,
    },
    HoldoutAlreadyBurned {
        lineage_id: String,
        first_burned_at: String,
        receipt_sha256: String,
    },
    ContaminatedHoldoutBlocked {
        lineage_id: String,
    },
    BundleVerificationFailure(String),
    ConstitutionViolation(String),
    MemoryBridge(String),
}

pub type LabResult<T> = Result<T, LabError>;

impl fmt::Display for LabError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "I/O error: {e}"),
            Self::Sqlite(e) => write!(f, "SQLite error: {e}"),
            Self::Data(e) => write!(f, "Market data error: {e}"),
            Self::Json(e) => write!(f, "JSON serialization error: {e}"),
            Self::TomlDe(e) => write!(f, "TOML parse error: {e}"),
            Self::TomlSer(e) => write!(f, "TOML serialize error: {e}"),
            Self::InvalidSpec(msg) => write!(f, "Invalid experiment spec: {msg}"),
            Self::LineageNotRegistered { lineage_id } => write!(
                f,
                "Lineage `{lineage_id}` is not pre-registered in research_ledger.jsonl; run `sumi-lab register --spec ...` first"
            ),
            Self::SpecSha256Mismatch {
                lineage_id,
                registered_sha256,
                current_sha256,
            } => write!(
                f,
                "Lineage `{lineage_id}` spec SHA-256 changed after registration (registered={registered_sha256}, current={current_sha256}); declare a new lineage_id instead of mutating registered specs"
            ),
            Self::UnknownSandboxPlugin(id) => {
                write!(f, "Unknown SandboxHypothesis plugin `{id}`")
            }
            Self::Gate0CausalLookaheadViolation {
                plugin_id,
                cut_index,
                bar_index,
                detail,
            } => write!(
                f,
                "Gate 0 30-Cut Causal Sanity FAILED on plugin `{plugin_id}` (cut={cut_index}, bar={bar_index}): {detail}"
            ),
            Self::LedgerIntegrityFailure(msg) => {
                write!(f, "Research ledger integrity check failed: {msg}")
            }
            Self::PreHoldoutNotPassed {
                lineage_id,
                candidate_sha256,
            } => write!(
                f,
                "Candidate `{candidate_sha256}` of lineage `{lineage_id}` has not passed Gates 0..6 (`passed_pre_holdout` missing in ledger)"
            ),
            Self::HoldoutAlreadyBurned {
                lineage_id,
                first_burned_at,
                receipt_sha256,
            } => write!(
                f,
                "HoldoutAlreadyBurned: lineage `{lineage_id}` already unsealed holdout at {first_burned_at} (receipt={receipt_sha256})"
            ),
            Self::ContaminatedHoldoutBlocked { lineage_id } => write!(
                f,
                "Promotion permanently refused: bundle for lineage `{lineage_id}` is marked `contaminated_holdout = true`"
            ),
            Self::BundleVerificationFailure(msg) => {
                write!(f, "PromotionBundleV1 verification failed: {msg}")
            }
            Self::ConstitutionViolation(msg) => {
                write!(f, "CONSTITUTION.md compliance violation: {msg}")
            }
            Self::MemoryBridge(msg) => write!(f, "SumiAgentMemory promotion bridge error: {msg}"),
        }
    }
}

impl std::error::Error for LabError {}

impl From<std::io::Error> for LabError {
    fn from(v: std::io::Error) -> Self {
        Self::Io(v)
    }
}

impl From<rusqlite::Error> for LabError {
    fn from(v: rusqlite::Error) -> Self {
        Self::Sqlite(v)
    }
}

impl From<sumi_data::DataError> for LabError {
    fn from(v: sumi_data::DataError) -> Self {
        Self::Data(v)
    }
}

impl From<serde_json::Error> for LabError {
    fn from(v: serde_json::Error) -> Self {
        Self::Json(v)
    }
}

impl From<toml::de::Error> for LabError {
    fn from(v: toml::de::Error) -> Self {
        Self::TomlDe(v)
    }
}

impl From<toml::ser::Error> for LabError {
    fn from(v: toml::ser::Error) -> Self {
        Self::TomlSer(v)
    }
}
