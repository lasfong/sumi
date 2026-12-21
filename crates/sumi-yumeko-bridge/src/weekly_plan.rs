//! Wire-identical Read-Only Contract & `0-byte WAL` Loader for `WeeklyScenarioPlanV1`
//! (`Yumeko yr_knowledge_meta` + `<SUMI_DATA_DIR>/weekly_scenario_plans/*.json` Doraemi cache).

use std::collections::BTreeMap;
use std::path::Path;

use chrono::NaiveDate;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::contract::{BridgeError, BridgeResult};

pub const WEEKLY_SCENARIO_PLAN_SCHEMA_V1: &str = "weekly_scenario_plan_v1";
pub const WEEKLY_SCENARIO_META_PREFIX: &str = "weekly_scenario_plan:v1:";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeeklyFocusSymbolPlanV1 {
    pub symbol: String,
    #[serde(default)]
    pub sector: String,
    #[serde(default)]
    pub money_tier: String,
    pub role_tag: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_touch_buy_low_vnd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_touch_buy_high_vnd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_loss_vnd: Option<f64>,
    pub tranche_fraction_label: String,
    pub tranche_fraction: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_consensus_tp_vnd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub haircut_tp_minus_one_third_vnd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rebalance_t0_buy_support_vnd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rebalance_t0_sell_resist_vnd: Option<f64>,
    #[serde(default)]
    pub rebalance_t0_note_vi: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeeklySectorRotationPairV1 {
    pub trim_from_sector: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trim_from_symbol: Option<String>,
    pub rotate_to_sector: String,
    pub rotate_to_dt1_symbol: String,
    pub tranche_label: String,
    pub rationale_vi: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeeklyVn30f1mHedgePlanV1 {
    pub locked_t2_notional_vnd: f64,
    pub portfolio_beta: f64,
    pub vn30f1m_ref_points: f64,
    pub hedge_coverage_ratio_min: f64,
    pub hedge_coverage_ratio_max: f64,
    pub recommended_short_contracts_min: u32,
    pub recommended_short_contracts_max: u32,
    pub trigger_and_unwind_rule_vi: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeeklyScenarioBranchV1 {
    pub scenario_code: String,
    pub badge_vi: String,
    pub vnindex_trigger_vi: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vnindex_floor: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vnindex_ceiling: Option<f64>,
    pub tm_ts_mbz_trigger_vi: String,
    pub max_equity_exposure_pct: f64,
    pub max_slots: u8,
    pub forbid_breakout_entries: bool,
    pub focus_symbols: Vec<WeeklyFocusSymbolPlanV1>,
    pub sector_rotations: Vec<WeeklySectorRotationPairV1>,
    pub vn30f1m_t2_hedge: WeeklyVn30f1mHedgePlanV1,
    #[serde(default)]
    pub action_playbook_vi: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeeklyPlanAdherenceScoreV1 {
    pub prior_week_id: String,
    pub prior_as_of: String,
    pub score_pct: f64,
    pub grade_label_vi: String,
    pub in_plan_actions: usize,
    pub fomo_or_drift_count: usize,
    pub summary_vi: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeeklyScenarioPlanV1 {
    pub schema_version: String,
    pub week_id: String,
    pub as_of: String,
    pub status: String,
    pub active_scenario_code: String,
    pub title_vi: String,
    #[serde(default)]
    pub gate_summary_vi: String,
    pub scenarios: Vec<WeeklyScenarioBranchV1>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prior_week_adherence: Option<WeeklyPlanAdherenceScoreV1>,
    pub source_device_id: String,
    pub updated_at_utc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sealed_at_utc: Option<String>,
    pub plan_sha256: String,
}

fn canonicalize_sync_json(val: &Value) -> Value {
    match val {
        Value::Object(map) => {
            let mut sorted = BTreeMap::new();
            for (k, v) in map {
                sorted.insert(k.clone(), canonicalize_sync_json(v));
            }
            let mut out = serde_json::Map::new();
            for (k, v) in sorted {
                out.insert(k, v);
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(canonicalize_sync_json).collect()),
        other => other.clone(),
    }
}

pub fn weekly_plan_canonical_sha256<T: Serialize>(value: &T) -> BridgeResult<String> {
    let v = serde_json::to_value(value)?;
    let canon = canonicalize_sync_json(&v);
    let bytes = serde_json::to_vec(&canon)?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    Ok(format!("{:x}", hasher.finalize()))
}

pub fn is_valid_iso_week_id(week_id: &str) -> bool {
    let b = week_id.as_bytes();
    if b.len() != 8 || b[4] != b'-' || b[5] != b'W' {
        return false;
    }
    if !b[0..4].iter().all(u8::is_ascii_digit) || !b[6..8].iter().all(u8::is_ascii_digit) {
        return false;
    }
    let wk: u32 = week_id[6..8].parse().unwrap_or(0);
    (1..=53).contains(&wk)
}

impl WeeklyScenarioPlanV1 {
    #[must_use]
    pub fn active_branch(&self) -> Option<&WeeklyScenarioBranchV1> {
        self.scenarios
            .iter()
            .find(|s| s.scenario_code == self.active_scenario_code)
            .or_else(|| self.scenarios.first())
    }

    pub fn compute_canonical_plan_sha256(&self) -> BridgeResult<String> {
        let mut unsigned = self.clone();
        unsigned.plan_sha256 = String::new();
        weekly_plan_canonical_sha256(&unsigned)
    }

    pub fn verify_sha256(&self) -> BridgeResult<()> {
        if self.schema_version != WEEKLY_SCENARIO_PLAN_SCHEMA_V1 {
            return Err(BridgeError::Contract(format!(
                "unsupported_weekly_plan_schema:{}",
                self.schema_version
            )));
        }
        if !is_valid_iso_week_id(&self.week_id) {
            return Err(BridgeError::Contract(format!(
                "invalid_week_id:{}",
                self.week_id
            )));
        }
        if NaiveDate::parse_from_str(self.as_of.trim(), "%Y-%m-%d").is_err() {
            return Err(BridgeError::Contract(format!(
                "invalid_weekly_plan_as_of:{}",
                self.as_of
            )));
        }
        if self.scenarios.len() != 3 {
            return Err(BridgeError::Contract(format!(
                "expected_3_scenarios_got:{}",
                self.scenarios.len()
            )));
        }
        for req_code in ["bull", "sideway_box", "risk_off"] {
            let Some(branch) = self.scenarios.iter().find(|s| s.scenario_code == req_code) else {
                return Err(BridgeError::Contract(format!(
                    "missing_scenario_branch:{req_code}"
                )));
            };
            if matches!(req_code, "sideway_box" | "risk_off") && !branch.forbid_breakout_entries {
                return Err(BridgeError::Contract(format!(
                    "breakout_must_be_forbidden_in:{req_code}"
                )));
            }
        }
        let expected = self.plan_sha256.trim().to_ascii_lowercase();
        let computed = self.compute_canonical_plan_sha256()?;
        if expected.len() != 64 || expected != computed {
            return Err(BridgeError::Integrity(format!(
                "weekly_plan_sha256_mismatch:{}:expected={expected},computed={computed}",
                self.week_id
            )));
        }
        Ok(())
    }
}

fn prefer_newer_weekly_plan(
    best: &mut Option<WeeklyScenarioPlanV1>,
    cand: WeeklyScenarioPlanV1,
    as_of_cutoff: Option<&str>,
) {
    if let Some(cut) = as_of_cutoff
        && cand.as_of.as_str() > cut
    {
        return;
    }
    if cand.verify_sha256().is_err() {
        return;
    }
    let replace = match best {
        None => true,
        Some(cur) => {
            let cand_key = (
                cand.week_id.as_str(),
                cand.as_of.as_str(),
                cand.status == "sealed",
                cand.updated_at_utc.as_str(),
            );
            let cur_key = (
                cur.week_id.as_str(),
                cur.as_of.as_str(),
                cur.status == "sealed",
                cur.updated_at_utc.as_str(),
            );
            cand_key > cur_key
        }
    };
    if replace {
        *best = Some(cand);
    }
}

pub fn read_weekly_scenario_plan_from_yumeko_ro_conn(
    conn: &Connection,
    as_of_cutoff: Option<&str>,
) -> Option<WeeklyScenarioPlanV1> {
    let exists: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'yr_knowledge_meta'",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if exists == 0 {
        return None;
    }
    let pattern = format!("{WEEKLY_SCENARIO_META_PREFIX}%");
    let mut stmt = conn
        .prepare(
            "SELECT meta_value FROM yr_knowledge_meta \
             WHERE meta_key LIKE ?1 \
             ORDER BY meta_key DESC",
        )
        .ok()?;
    let rows = stmt
        .query_map(params![pattern], |r| r.get::<_, String>(0))
        .ok()?;
    let mut best = None;
    for raw in rows.flatten() {
        if let Ok(plan) = serde_json::from_str::<WeeklyScenarioPlanV1>(&raw) {
            prefer_newer_weekly_plan(&mut best, plan, as_of_cutoff);
        }
    }
    best
}

pub fn read_weekly_scenario_plan_from_cache_dir(
    plans_dir: &Path,
    as_of_cutoff: Option<&str>,
) -> Option<WeeklyScenarioPlanV1> {
    if !plans_dir.is_dir() {
        return None;
    }
    let entries = std::fs::read_dir(plans_dir).ok()?;
    let mut best = None;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        if let Ok(raw) = std::fs::read_to_string(&p)
            && let Ok(plan) = serde_json::from_str::<WeeklyScenarioPlanV1>(&raw)
        {
            prefer_newer_weekly_plan(&mut best, plan, as_of_cutoff);
        }
    }
    best
}

pub fn merge_best_weekly_scenario_plan(
    a: Option<WeeklyScenarioPlanV1>,
    b: Option<WeeklyScenarioPlanV1>,
    as_of_cutoff: Option<&str>,
) -> Option<WeeklyScenarioPlanV1> {
    let mut best = None;
    if let Some(pa) = a {
        prefer_newer_weekly_plan(&mut best, pa, as_of_cutoff);
    }
    if let Some(pb) = b {
        prefer_newer_weekly_plan(&mut best, pb, as_of_cutoff);
    }
    best
}
