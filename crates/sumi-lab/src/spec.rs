use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sumi_core::backtest::{SplitMix64, StrategyPresetKind};

use crate::error::{LabError, LabResult};
use crate::ledger::sha256_hex;

/// Maximum full Cartesian grid size before switching to deterministic `Latin Hypercube /SplitMix64` sampling.
pub const MAX_EXHAUSTIVE_GRID_POINTS: usize = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExperimentRole {
    PortfolioSleeve,
    RuleOrKt01Filter,
    DerivativesS11,
    StandaloneBenchmark,
}

impl ExperimentRole {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PortfolioSleeve => "portfolio_sleeve",
            Self::RuleOrKt01Filter => "rule_or_kt01_filter",
            Self::DerivativesS11 => "derivatives_s11",
            Self::StandaloneBenchmark => "standalone_benchmark",
        }
    }
}

/// Standardized exit execution harness separating entry-signal quality from playbook trade-management alpha (`Fix 4`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExitHarnessMode {
    /// Native QMV / Preset exit (`3`-lot pyramiding, `2/3`-wave + `50%` Core SMA50, `1.5%` ATO gap gate, and preset signal exits).
    #[default]
    NativePlaybook,
    /// Standardized single-lot entry-attribution harness (`1` lot, `T+3 -> T+2`, `SL -8%`, `Trailing SMA50`, `Time-stop T+5`, no preset signal exit).
    CanonicalSingleLot,
}

impl ExitHarnessMode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NativePlaybook => "native_playbook",
            Self::CanonicalSingleLot => "canonical_single_lot",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UniverseTrack {
    VnCashEquities,
    VnDerivatives,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum DialScalar {
    Int(i64),
    Float(f64),
    Bool(bool),
}

impl DialScalar {
    #[must_use]
    pub fn as_f64(self) -> f64 {
        match self {
            Self::Int(v) => v as f64,
            Self::Float(v) => v,
            Self::Bool(b) => {
                if b {
                    1.0
                } else {
                    0.0
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HypothesisSection {
    pub inspired_by_source: String,
    pub economic_rationale_vi: String,
    pub baseline_preset: String,
    #[serde(default)]
    pub sandbox_plugin: Option<String>,
    #[serde(default)]
    pub custom_signal_clauses: Vec<String>,
    #[serde(default)]
    pub exit_mode: ExitHarnessMode,
    #[serde(default)]
    pub use_vnindex_gate: Option<bool>,
    #[serde(default)]
    pub custom_intra_op: Option<String>,
    #[serde(default)]
    pub custom_exit_clauses: Vec<String>,
    #[serde(default)]
    pub custom_confluence_gate_min_score: Option<f64>,
    #[serde(default)]
    pub disable_preset_signal_exit: Option<bool>,
    /// Optional portfolio concurrent slot cap (`5..=8`, default `8`) for conservative drawdown control.
    #[serde(default)]
    pub max_active_slots: Option<usize>,
    /// Optional per-slot NAV allocation percentage (`2.0..=100.0`, e.g. `12.5` so `6 × 12.5% = 75%` equity + `25%` cash buffer).
    #[serde(default)]
    pub slot_nav_pct: Option<f64>,
    /// When `true`, causally throttles max concurrent slots using prior-day 20-bar `VNINDEX` realized annualized volatility.
    #[serde(default)]
    pub vnindex_vol_slot_scaling: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UniverseSection {
    pub track: UniverseTrack,
    pub timeframe: String,
    #[serde(default)]
    pub transfer_timeframe: Option<String>,
    #[serde(default = "default_pit_tier_scope")]
    pub pit_tier_scope: String,
    #[serde(default = "default_true")]
    pub include_delisted_u1_audit: bool,
    #[serde(default = "default_era_stress_window")]
    pub era_stress_window: [String; 2],
    #[serde(default = "default_discovery_window")]
    pub discovery_wfo_window: [String; 2],
    #[serde(default = "default_holdout_window")]
    pub sealed_holdout_window: [String; 2],
}

fn default_pit_tier_scope() -> String {
    "PIT_DT1_DT2".to_owned()
}
const fn default_true() -> bool {
    true
}
fn default_era_stress_window() -> [String; 2] {
    ["2007-01-01".to_owned(), "2009-12-31".to_owned()]
}
fn default_discovery_window() -> [String; 2] {
    ["2010-01-01".to_owned(), "2024-12-31".to_owned()]
}
fn default_holdout_window() -> [String; 2] {
    ["2025-01-01".to_owned(), "2026-12-31".to_owned()]
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GatesSection {
    #[serde(default = "default_min_pooled_trades")]
    pub min_pooled_trades: usize,
    #[serde(default = "default_max_cost_to_gross_edge")]
    pub max_cost_to_gross_edge: f64,
    #[serde(default = "default_min_neighbor_profitable_ratio")]
    pub min_neighbor_profitable_ratio: f64,
    #[serde(default = "default_min_neighbor_median_sharpe_ratio")]
    pub min_neighbor_median_sharpe_ratio: f64,
    #[serde(default = "default_wfo_folds")]
    pub wfo_folds: usize,
    #[serde(default = "default_min_wfe_pct")]
    pub min_wfe_pct: f64,
    #[serde(default = "default_slippage_stress_bps")]
    pub slippage_stress_bps: f64,
    #[serde(default = "default_min_dt1_retention_pct")]
    pub min_dt1_leader_profit_retention_pct: f64,
    #[serde(default = "default_min_dsr_prob")]
    pub min_deflated_sharpe_prob: f64,
    #[serde(default = "default_bootstrap_iters")]
    pub bootstrap_iterations: usize,
    #[serde(default = "default_bootstrap_block_days")]
    pub bootstrap_avg_block_days: usize,
    #[serde(default = "default_max_ruin_prob_pct")]
    pub max_ruin_35dd_prob_pct: f64,
    #[serde(default = "default_cold_transfer_split")]
    pub cold_transfer_split: String,
    #[serde(default = "default_max_sleeve_corr")]
    pub max_portfolio_sleeve_weekly_corr: f64,
    #[serde(default = "default_min_deriv_oos_pf")]
    pub min_derivatives_oos_pf: f64,
}

const fn default_min_pooled_trades() -> usize {
    100
}
const fn default_max_cost_to_gross_edge() -> f64 {
    0.50
}
const fn default_min_neighbor_profitable_ratio() -> f64 {
    0.75
}
const fn default_min_neighbor_median_sharpe_ratio() -> f64 {
    0.70
}
const fn default_wfo_folds() -> usize {
    5
}
const fn default_min_wfe_pct() -> f64 {
    50.0
}
const fn default_slippage_stress_bps() -> f64 {
    15.0
}
const fn default_min_dt1_retention_pct() -> f64 {
    70.0
}
const fn default_min_dsr_prob() -> f64 {
    0.95
}
const fn default_bootstrap_iters() -> usize {
    500
}
const fn default_bootstrap_block_days() -> usize {
    10
}
const fn default_max_ruin_prob_pct() -> f64 {
    1.0
}
fn default_cold_transfer_split() -> String {
    "PIT_DT1_TO_PIT_DT2".to_owned()
}
const fn default_max_sleeve_corr() -> f64 {
    0.60
}
const fn default_min_deriv_oos_pf() -> f64 {
    1.20
}

impl Default for GatesSection {
    fn default() -> Self {
        Self {
            min_pooled_trades: default_min_pooled_trades(),
            max_cost_to_gross_edge: default_max_cost_to_gross_edge(),
            min_neighbor_profitable_ratio: default_min_neighbor_profitable_ratio(),
            min_neighbor_median_sharpe_ratio: default_min_neighbor_median_sharpe_ratio(),
            wfo_folds: default_wfo_folds(),
            min_wfe_pct: default_min_wfe_pct(),
            slippage_stress_bps: default_slippage_stress_bps(),
            min_dt1_leader_profit_retention_pct: default_min_dt1_retention_pct(),
            min_deflated_sharpe_prob: default_min_dsr_prob(),
            bootstrap_iterations: default_bootstrap_iters(),
            bootstrap_avg_block_days: default_bootstrap_block_days(),
            max_ruin_35dd_prob_pct: default_max_ruin_prob_pct(),
            cold_transfer_split: default_cold_transfer_split(),
            max_portfolio_sleeve_weekly_corr: default_max_sleeve_corr(),
            min_derivatives_oos_pf: default_min_deriv_oos_pf(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExperimentSpecV1 {
    pub schema_version: u32,
    pub lineage_id: String,
    pub family_slug: String,
    pub title_vi: String,
    pub role: ExperimentRole,
    pub hypothesis: HypothesisSection,
    pub universe: UniverseSection,
    #[serde(default)]
    pub dials: BTreeMap<String, Vec<DialScalar>>,
    #[serde(default)]
    pub gates: GatesSection,
}

#[derive(Debug, Clone)]
pub struct LoadedSpec {
    pub spec: ExperimentSpecV1,
    pub raw_toml: String,
    pub spec_sha256: String,
    /// Ordered dial axes `(dial_name, values_f64)`.
    pub ordered_axes: Vec<(String, Vec<f64>)>,
    pub total_cartesian_points: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DialCandidatePoint {
    pub index: usize,
    pub coords: Vec<usize>,
    pub values: Vec<f64>,
    pub named: BTreeMap<String, f64>,
    pub label: String,
    pub candidate_sha256: String,
}

impl ExperimentSpecV1 {
    pub fn load_from_path(path: &Path, preferred_dial_order: &[&str]) -> LabResult<LoadedSpec> {
        let raw_toml = fs::read_to_string(path)?;
        Self::parse_str(&raw_toml, preferred_dial_order)
    }

    pub fn parse_str(raw_toml: &str, preferred_dial_order: &[&str]) -> LabResult<LoadedSpec> {
        let spec: Self = toml::from_str(raw_toml)?;
        spec.validate()?;
        let spec_sha256 = sha256_hex(raw_toml.as_bytes());
        let ordered_axes = spec.build_ordered_axes(raw_toml, preferred_dial_order)?;
        let total_cartesian_points = if ordered_axes.is_empty() {
            1
        } else {
            ordered_axes
                .iter()
                .try_fold(1_usize, |acc, (_, vals)| acc.checked_mul(vals.len()))
                .unwrap_or(usize::MAX)
        };
        Ok(LoadedSpec {
            spec,
            raw_toml: raw_toml.to_owned(),
            spec_sha256,
            ordered_axes,
            total_cartesian_points,
        })
    }

    pub fn validate(&self) -> LabResult<()> {
        if self.schema_version != 1 {
            return Err(LabError::InvalidSpec(format!(
                "unsupported schema_version {} (expected 1)",
                self.schema_version
            )));
        }
        if self.lineage_id.trim().is_empty() {
            return Err(LabError::InvalidSpec(
                "lineage_id must not be empty".to_owned(),
            ));
        }
        if self.family_slug.trim().is_empty() {
            return Err(LabError::InvalidSpec(
                "family_slug must not be empty".to_owned(),
            ));
        }
        if self.hypothesis.economic_rationale_vi.trim().is_empty() {
            return Err(LabError::InvalidSpec(
                "hypothesis.economic_rationale_vi must not be empty".to_owned(),
            ));
        }
        for (name, vals) in &self.dials {
            if vals.is_empty() {
                return Err(LabError::InvalidSpec(format!(
                    "dial `{name}` must contain at least 1 value"
                )));
            }
            for v in vals {
                if !v.as_f64().is_finite() {
                    return Err(LabError::InvalidSpec(format!(
                        "dial `{name}` contains non-finite value"
                    )));
                }
            }
        }
        if self.gates.wfo_folds < 2 {
            return Err(LabError::InvalidSpec(
                "gates.wfo_folds must be >= 2".to_owned(),
            ));
        }
        Ok(())
    }

    fn build_ordered_axes(
        &self,
        raw_toml: &str,
        preferred_dial_order: &[&str],
    ) -> LabResult<Vec<(String, Vec<f64>)>> {
        if self.dials.is_empty() {
            return Ok(Vec::new());
        }
        let mut ordered_keys: Vec<String> = Vec::with_capacity(self.dials.len());
        // 1. Honor explicit plugin dial binding order first so `dials[0..k]` always match plugin expectations!
        for &pref in preferred_dial_order {
            if self.dials.contains_key(pref) && !ordered_keys.iter().any(|k| k == pref) {
                ordered_keys.push(pref.to_owned());
            }
        }
        // 2. Otherwise preserve textual declaration order inside `[dials]` of the TOML document.
        let mut in_dials_section = false;
        for line in raw_toml.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with('[') && trimmed.ends_with(']') {
                in_dials_section = trimmed == "[dials]";
                continue;
            }
            if in_dials_section
                && !trimmed.starts_with('#')
                && let Some((k, _)) = trimmed.split_once('=')
            {
                let key = k.trim();
                if self.dials.contains_key(key) && !ordered_keys.iter().any(|x| x == key) {
                    ordered_keys.push(key.to_owned());
                }
            }
        }
        // 3. Append any remaining keys deterministically from BTreeMap.
        for k in self.dials.keys() {
            if !ordered_keys.iter().any(|x| x == k) {
                ordered_keys.push(k.clone());
            }
        }

        let mut axes = Vec::with_capacity(ordered_keys.len());
        for k in ordered_keys {
            let vals: Vec<f64> = self.dials[&k].iter().map(|s| s.as_f64()).collect();
            axes.push((k, vals));
        }
        Ok(axes)
    }

    /// Returns `true` ONLY when `baseline_preset` explicitly requests the multi-playbook `AutonomousTraderSim`
    /// (`"AUTONOMOUS_SIM" | "AUTONOMOUS_TRADER_SIM" | "CAND_C" | "V321_UNIFIED"` or blank), never hijacking `S1..S10`!
    #[must_use]
    pub fn is_autonomous_sim_preset(&self) -> bool {
        let p = self.hypothesis.baseline_preset.trim().to_ascii_uppercase();
        p.is_empty()
            || matches!(
                p.as_str(),
                "AUTONOMOUS"
                    | "AUTONOMOUS_SIM"
                    | "AUTONOMOUS_TRADER_SIM"
                    | "CAND_C"
                    | "V321_UNIFIED"
            )
    }

    /// Returns `true` when `baseline_preset` explicitly designates the neutral `B0` Equal-Weight PIT benchmark.
    #[must_use]
    pub fn is_equal_weight_pit_benchmark_preset(&self) -> bool {
        matches!(
            self.hypothesis
                .baseline_preset
                .trim()
                .to_ascii_uppercase()
                .as_str(),
            "B0" | "EQUAL_WEIGHT_PIT" | "EW_PIT" | "B0_EQUAL_WEIGHT"
        )
    }

    /// Resolves `baseline_preset` string to a `sumi-core` [`StrategyPresetKind`] when applicable.
    #[must_use]
    pub fn resolve_core_preset(&self) -> StrategyPresetKind {
        match self
            .hypothesis
            .baseline_preset
            .trim()
            .to_ascii_uppercase()
            .as_str()
        {
            "B1" | "SMA_EMA" | "SMA_EMA_TREND_CROSS" | "SMAEMATRENDCROSS" => {
                StrategyPresetKind::SmaEmaTrendCross
            }
            "B2" | "DONCHIAN" | "DONCHIAN_ATR_BREAKOUT" | "DONCHIANATRBREAKOUT" => {
                StrategyPresetKind::DonchianAtrBreakout
            }
            "B3" | "RSI" | "RSI_MEAN_REVERSION" | "RSIMEANREVERSION" => {
                StrategyPresetKind::RsiMeanReversion
            }
            "MACD" | "MACD_MOMENTUM" | "MACDMOMENTUM" => StrategyPresetKind::MacdMomentum,
            "BB_SQUEEZE" | "BOLLINGER_SQUEEZE_BREAKOUT" | "BOLLINGERSQUEEZEBREAKOUT" => {
                StrategyPresetKind::BollingerSqueezeBreakout
            }
            "RSI_BB" | "RSI_BOLLINGER_CONFLUENCE" | "RSIBOLLINGERCONFLUENCE" => {
                StrategyPresetKind::RsiBollingerConfluence
            }
            "SUMI_V4" | "SUMI_V4_PA_VP_VPA" | "CAND_V4_1_PA_FLIPZONE_VP" | "SUMIV4PAFLIPZONEVP" => {
                StrategyPresetKind::SumiV4PaFlipzoneVp
            }
            "S1" | "QMV_SUPPORT_VPA" => StrategyPresetKind::QmvSupportVpa,
            "S2" | "QMV_SAFE_BOTTOM_DIV" => StrategyPresetKind::QmvSafeBottomDiv,
            "S3" | "QMV_ICHIMOKU_V7" => StrategyPresetKind::QmvIchimokuV7,
            "S4" | "QMV_DUAL_CYCLE_FLOW" => StrategyPresetKind::QmvDualCycleFlow,
            "S5" | "QMV_CONGESTION_BREAKOUT" => StrategyPresetKind::QmvCongestionBreakout,
            "S6" | "QMV_MULTI_GATE_CONFLUENCE" => StrategyPresetKind::QmvMultiGateConfluence,
            "S7" | "QMV_TREND_PULLBACK_BB15" => StrategyPresetKind::QmvTrendPullbackBb15,
            "S8" | "QMV_BREAKOUT_RETEST_2A2" => StrategyPresetKind::QmvBreakoutRetest2A2,
            "S9" | "PA_MEDIO_PULLBACK_CHOCH" => StrategyPresetKind::PaMedioPullbackChoch,
            "S10" | "UNIFIED_TAM_HOP_123BO" | "S8_S9_S10_BASELINE_V342" => {
                StrategyPresetKind::UnifiedTamHop123Bo
            }
            "S11" | "PA_TWO_WAY_DERIVATIVES" => StrategyPresetKind::PaTwoWayDerivatives,
            "CUSTOM" | "CUSTOM_SIGNAL_RULES" | "CUSTOMSIGNALRULES" => {
                StrategyPresetKind::CustomSignalRules
            }
            _ => StrategyPresetKind::UnifiedTamHop123Bo,
        }
    }
}

impl LoadedSpec {
    /// Returns the effective batch trial count `M_batch` (`min(total_cartesian_points, 10_000)`).
    #[must_use]
    pub fn effective_batch_trials(&self) -> usize {
        self.total_cartesian_points
            .clamp(1, MAX_EXHAUSTIVE_GRID_POINTS)
    }

    /// Expands `[dials]` into concrete [`DialCandidatePoint`]s:
    /// - Full Cartesian product when `total_cartesian_points <= 10,000`.
    /// - Deterministic `SplitMix64` Latin-Hypercube / stratified grid sample of `10,000` points when `> 10,000`.
    #[must_use]
    pub fn expand_candidates(&self, default_rule_mask: u64) -> Vec<DialCandidatePoint> {
        if self.ordered_axes.is_empty() {
            return vec![self.build_point_from_coords(0, Vec::new(), default_rule_mask)];
        }

        let dims: Vec<usize> = self.ordered_axes.iter().map(|(_, v)| v.len()).collect();
        if self.total_cartesian_points <= MAX_EXHAUSTIVE_GRID_POINTS {
            let mut out = Vec::with_capacity(self.total_cartesian_points);
            let mut coords = vec![0_usize; dims.len()];
            for idx in 0..self.total_cartesian_points {
                out.push(self.build_point_from_coords(idx, coords.clone(), default_rule_mask));
                // Odometric increment (last axis fastest)
                for axis in (0..dims.len()).rev() {
                    coords[axis] += 1;
                    if coords[axis] < dims[axis] {
                        break;
                    }
                    coords[axis] = 0;
                }
            }
            out
        } else {
            let seed = seed_from_hex(&self.spec_sha256);
            let mut rng = SplitMix64::new(seed);
            let target = MAX_EXHAUSTIVE_GRID_POINTS;
            let mut seen = std::collections::BTreeSet::new();
            let mut out = Vec::with_capacity(target);

            // Latin Hypercube stratified permutation across every axis
            let mut lhs_axes: Vec<Vec<usize>> = Vec::with_capacity(dims.len());
            for &len in &dims {
                let mut col: Vec<usize> = (0..target).map(|i| (i * len) / target).collect();
                for i in (1..target).rev() {
                    let j = (rng.next_u64() as usize) % (i + 1);
                    col.swap(i, j);
                }
                lhs_axes.push(col);
            }

            for row in 0..target {
                let coords: Vec<usize> = lhs_axes.iter().map(|col| col[row]).collect();
                if seen.insert(coords.clone()) {
                    let idx = out.len();
                    out.push(self.build_point_from_coords(idx, coords, default_rule_mask));
                }
            }
            while out.len() < target {
                let coords: Vec<usize> = dims
                    .iter()
                    .map(|&len| (rng.next_u64() as usize) % len)
                    .collect();
                if seen.insert(coords.clone()) {
                    let idx = out.len();
                    out.push(self.build_point_from_coords(idx, coords, default_rule_mask));
                }
            }
            out
        }
    }

    #[must_use]
    pub fn build_point_from_coords(
        &self,
        index: usize,
        coords: Vec<usize>,
        rule_mask: u64,
    ) -> DialCandidatePoint {
        let mut values = Vec::with_capacity(coords.len());
        let mut named = BTreeMap::new();
        let mut parts = Vec::with_capacity(coords.len());
        for (axis_idx, &c_idx) in coords.iter().enumerate() {
            let (ref name, ref axis_vals) = self.ordered_axes[axis_idx];
            let val = axis_vals[c_idx];
            values.push(val);
            named.insert(name.clone(), val);
            if (val - val.round()).abs() < 1.0e-9 && val.abs() < 1.0e9 {
                parts.push(format!("{name}={}", val.round() as i64));
            } else {
                parts.push(format!("{name}={val:.3}"));
            }
        }
        let label = if parts.is_empty() {
            "default".to_owned()
        } else {
            parts.join(", ")
        };
        let candidate_sha256 = compute_candidate_sha256(&self.spec_sha256, &values, rule_mask);
        DialCandidatePoint {
            index,
            coords,
            values,
            named,
            label,
            candidate_sha256,
        }
    }

    /// Generates all `±1 step` immediate neighbors in grid coordinate space for Gate 3 Plateau Stability.
    #[must_use]
    pub fn immediate_neighbor_coords(&self, center_coords: &[usize]) -> Vec<Vec<usize>> {
        let mut neighbors = Vec::new();
        for axis in 0..self.ordered_axes.len() {
            let len = self.ordered_axes[axis].1.len();
            if len <= 1 {
                continue;
            }
            let c = center_coords[axis];
            if c > 0 {
                let mut prev = center_coords.to_vec();
                prev[axis] = c - 1;
                neighbors.push(prev);
            }
            if c + 1 < len {
                let mut next = center_coords.to_vec();
                next[axis] = c + 1;
                neighbors.push(next);
            }
        }
        neighbors
    }
}

#[must_use]
pub fn compute_candidate_sha256(spec_sha256: &str, dials: &[f64], rule_mask: u64) -> String {
    let mut hasher = Sha256::new();
    hasher.update(spec_sha256.as_bytes());
    hasher.update(rule_mask.to_le_bytes());
    hasher.update((dials.len() as u64).to_le_bytes());
    for &d in dials {
        hasher.update(d.to_bits().to_le_bytes());
    }
    hex::encode(hasher.finalize())
}

#[must_use]
pub fn seed_from_hex(hex_sha: &str) -> u64 {
    let mut acc = 0x9E37_79B9_7F4A_7C15_u64;
    for b in hex_sha.bytes().take(16) {
        acc = acc.rotate_left(5) ^ u64::from(b);
    }
    acc
}

#[cfg(test)]
mod spec_v43_tests {
    use super::*;

    #[test]
    fn parses_s11_vn30f1_intraday_spec_and_checks_live_deprecation_flags() {
        assert!(StrategyPresetKind::QmvSafeBottomDiv.is_deprecated_for_live_capital());
        assert!(!StrategyPresetKind::PaTwoWayDerivatives.is_deprecated_for_live_capital());
        assert!(!StrategyPresetKind::SumiV4PaFlipzoneVp.is_deprecated_for_live_capital());

        let fallback_toml = r#"
schema_version = 1
lineage_id = "cand_v43_s11_vn30f1_intraday_15m_1h"
family_slug = "s11_vn30f1_two_way_pa"
title_vi = "S11 Phái Sinh VN30F1! Đa Khung 15m -> 1h"
role = "derivatives_s11"

[hypothesis]
inspired_by_source = "Sumi v4.3 Upg-3/Upg-6"
economic_rationale_vi = "VN30F1! T+0 2 chiều kèm phí + thuế HĐTL và trượt giá 0.25-0.30 pt/chiều"
baseline_preset = "S11"

[universe]
track = "vn_derivatives"
timeframe = "15m"
transfer_timeframe = "1h"
discovery_wfo_window = ["2019-01-01", "2024-12-31"]
sealed_holdout_window = ["2025-01-01", "2026-12-31"]

[dials]
fee_per_contract = [15000.0]
slippage_points = [0.25, 0.30]
risk_pct_per_trade = [0.75, 1.0]
target_rr = [2.0, 2.5, 3.0]
"#;
        let research_path = Path::new(env!("CARGO_MANIFEST_DIR")).join(
            "../../../research/quant-lab/specs/s11_derivatives/01_pa_s11_vn30f1_intraday.toml",
        );
        let loaded = if research_path.is_file() {
            ExperimentSpecV1::load_from_path(&research_path, &[]).expect("parse research S11 TOML")
        } else {
            ExperimentSpecV1::parse_str(fallback_toml, &[]).expect("parse fallback S11 TOML")
        };
        assert_eq!(loaded.spec.role, ExperimentRole::DerivativesS11);
        assert_eq!(loaded.spec.universe.track, UniverseTrack::VnDerivatives);
        assert_eq!(loaded.spec.universe.timeframe, "15m");
        assert_eq!(
            loaded.spec.universe.transfer_timeframe.as_deref(),
            Some("1h")
        );
        assert!(loaded.spec.universe.discovery_wfo_window[1].as_str() < "2025-01-01");
        assert_eq!(
            loaded.spec.resolve_core_preset(),
            StrategyPresetKind::PaTwoWayDerivatives
        );
        assert!(loaded.total_cartesian_points >= 12);
    }
}
