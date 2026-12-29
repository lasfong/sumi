#![warn(clippy::all, rust_2018_idioms)]

use std::path::PathBuf;

use sumi_data::paths::sumi_data_dir;

pub mod agent_tools;
pub mod engine;
pub mod mcp;
pub mod sync_cmd;

/// Resolves canonical `sumi_market.db` path (honoring `SUMI_MARKET_DB` or `sumi_data_dir()`).
#[must_use]
pub fn default_market_db_path() -> PathBuf {
    if let Ok(explicit) = std::env::var("SUMI_MARKET_DB")
        && !explicit.trim().is_empty()
    {
        return PathBuf::from(explicit.trim());
    }
    let canonical = sumi_data_dir().join("sumi_market.db");
    if canonical.is_file() {
        return canonical;
    }
    // Check legacy macOS location read-only fallback if user runs CLI before desktop migration
    for legacy in sumi_data::legacy_sumi_app_data_dirs() {
        let p = legacy.join("sumi_market.db");
        if p.is_file() {
            return p;
        }
    }
    canonical
}

/// Resolves whether read-only `Yumeko qmv_real` series should be fused into `AutonomousTraderSim`
/// (`explicit` argument > `SUMI_USE_YUMEKO_QMV_REAL` env var > default `true`).
#[must_use]
pub fn resolve_use_yumeko_qmv_real(explicit: Option<bool>) -> bool {
    if let Some(v) = explicit {
        return v;
    }
    if let Ok(raw) = std::env::var("SUMI_USE_YUMEKO_QMV_REAL") {
        let norm = raw.trim().to_ascii_lowercase();
        if matches!(norm.as_str(), "0" | "false" | "no" | "off") {
            return false;
        }
        if matches!(norm.as_str(), "1" | "true" | "yes" | "on") {
            return true;
        }
    }
    true
}
