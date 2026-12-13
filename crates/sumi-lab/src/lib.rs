#![warn(clippy::all)]

pub mod ablation;
pub mod backfill;
pub mod bakeoff;
pub mod bootstrap;
pub mod bundle;
pub mod dsr;
pub mod error;
pub mod funnel;
pub mod ledger;
pub mod promote;
pub mod report_html;
pub mod sandbox;
pub mod spec;
pub mod vault;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::ablation::{Gate2AblationReport, run_rule_by_rule_ablation};
use crate::bundle::{
    BundleVerifyReport, load_manifest, verify_bundle, verify_bundle_with_options,
    write_experiment_bundle,
};
use crate::error::{LabError, LabResult};
use crate::funnel::{
    FunnelRunReport, PitScopeFilter, PreparedEquityUniverse, evaluate_derivatives_variant,
    evaluate_unsealed_holdout_gate7, interval_to_timeframe, run_seven_gate_discovery_funnel,
};
use crate::ledger::{
    LedgerAuditSummary, LedgerEntryV1, LedgerEventKind, NewLedgerEvent, ResearchLedger,
    resolve_lab_home,
};
use crate::promote::{PromoteReport, promote_bundle};
use crate::sandbox::{SandboxRegistry, full_rule_mask_for_plugin};
use crate::spec::{ExperimentRole, ExperimentSpecV1, LoadedSpec, UniverseTrack};
use crate::vault::{
    LabDataVault, SEALED_EQUITY_HOLDOUT_START_MS, compute_derivatives_holdout_start_ms,
    holdout_seal, parse_ymd_end_inclusive_ms, parse_ymd_start_ms, resolve_market_db_path,
};
pub use bakeoff::{
    BakeoffConfig, BakeoffSpecResultRow, BakeoffSuiteReport, NativeBbV41ValidationReport,
    NeutralBenchmarkRow, ProxyBbOverlapAuditReport, RankIcHorizonStat, TietCungSignSample,
    cmd_bakeoff, cmd_validate_native_bb_v41, collect_spec_paths_from_dir,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegisterOutcome {
    pub lineage_id: String,
    pub family_slug: String,
    pub spec_sha256: String,
    pub batch_trials: usize,
    pub prior_family_trials: usize,
    pub already_registered: bool,
    pub ledger_entry: LedgerEntryV1,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunOutcome {
    pub draft_dir: String,
    pub ledger_entry: LedgerEntryV1,
    pub report: FunnelRunReport,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnsealHoldoutOutcome {
    pub bundle_dir: String,
    pub passed_gate7: bool,
    pub contaminated_holdout: bool,
    pub ledger_entry: LedgerEntryV1,
    pub report: FunnelRunReport,
}

pub fn load_spec_with_registry(
    spec_path: &Path,
    registry: &SandboxRegistry,
) -> LabResult<LoadedSpec> {
    let raw = std::fs::read_to_string(spec_path)?;
    let preliminary: ExperimentSpecV1 = toml::from_str(&raw)?;
    let dial_order: Vec<String> = preliminary
        .hypothesis
        .sandbox_plugin
        .as_deref()
        .and_then(|pid| registry.get(pid.trim()))
        .map(|pl| pl.dial_names().iter().map(|s| (*s).to_owned()).collect())
        .unwrap_or_default();
    let refs: Vec<&str> = dial_order.iter().map(String::as_str).collect();
    ExperimentSpecV1::parse_str(&raw, &refs)
}

/// `sumi-lab register --spec <path.toml>`
pub fn cmd_register(
    spec_path: &Path,
    lab_dir_override: Option<&Path>,
    registry: &SandboxRegistry,
) -> LabResult<RegisterOutcome> {
    let loaded = load_spec_with_registry(spec_path, registry)?;
    if let Some(ref pid) = loaded.spec.hypothesis.sandbox_plugin
        && registry.get(pid.trim()).is_none()
    {
        return Err(LabError::UnknownSandboxPlugin(pid.clone()));
    }
    let lab_dir = resolve_lab_home(lab_dir_override);
    let mut ledger = ResearchLedger::open(&lab_dir)?;
    let prior_trials = ledger.cumulative_trials_for_family(&loaded.spec.family_slug);
    let batch_trials = loaded.effective_batch_trials();

    if let Some(existing) = ledger.find_registration(&loaded.spec.lineage_id).cloned() {
        if existing.payload.spec_sha256 != loaded.spec_sha256 {
            return Err(LabError::SpecSha256Mismatch {
                lineage_id: loaded.spec.lineage_id,
                registered_sha256: existing.payload.spec_sha256,
                current_sha256: loaded.spec_sha256,
            });
        }
        return Ok(RegisterOutcome {
            lineage_id: loaded.spec.lineage_id,
            family_slug: loaded.spec.family_slug,
            spec_sha256: loaded.spec_sha256,
            batch_trials,
            prior_family_trials: prior_trials,
            already_registered: true,
            ledger_entry: existing,
        });
    }

    let entry = ledger.append_and_fsync(NewLedgerEvent {
        event_kind: LedgerEventKind::Registered,
        lineage_id: loaded.spec.lineage_id.clone(),
        family_slug: loaded.spec.family_slug.clone(),
        spec_sha256: loaded.spec_sha256.clone(),
        dataset_sha256: None,
        candidate_sha256: None,
        batch_trials,
        status: "registered".to_owned(),
        failed_gate: None,
        contaminated_holdout: false,
        fox_postmortem_note: format!(
            "Tiền đăng ký giả thuyết `{}` ({} biến thể trong lô, {} phép thử trước đó của họ `{}`).",
            loaded.spec.title_vi, batch_trials, prior_trials, loaded.spec.family_slug
        ),
        metrics_summary: None,
    })?;

    Ok(RegisterOutcome {
        lineage_id: loaded.spec.lineage_id,
        family_slug: loaded.spec.family_slug,
        spec_sha256: loaded.spec_sha256,
        batch_trials,
        prior_family_trials: prior_trials,
        already_registered: false,
        ledger_entry: entry,
    })
}

/// `sumi-lab ledger`
pub fn cmd_ledger(
    lab_dir_override: Option<&Path>,
    family_filter: Option<&str>,
    status_filter: Option<&str>,
) -> LabResult<LedgerAuditSummary> {
    let lab_dir = resolve_lab_home(lab_dir_override);
    let ledger = ResearchLedger::open(&lab_dir)?;
    Ok(ledger.query_audit(family_filter, status_filter))
}

/// `sumi-lab run --spec <path.toml>` (Gates `0..6` strictly on `VaultAccess::DiscoveryOnly`)
pub fn cmd_run(
    spec_path: &Path,
    db_override: Option<&Path>,
    lab_dir_override: Option<&Path>,
    threads_override: Option<usize>,
    registry: &SandboxRegistry,
) -> LabResult<RunOutcome> {
    let loaded = load_spec_with_registry(spec_path, registry)?;
    let lab_dir = resolve_lab_home(lab_dir_override);
    let mut ledger = ResearchLedger::open(&lab_dir)?;
    ledger.ensure_registered(&loaded.spec.lineage_id, &loaded.spec_sha256)?;

    let prior_trials = ledger.cumulative_trials_for_family(&loaded.spec.family_slug);
    let db_path = resolve_market_db_path(db_override);
    let holdout_ms = parse_ymd_start_ms(&loaded.spec.universe.sealed_holdout_window[0]).ok();
    let interval = backfill::parse_interval_token(&loaded.spec.universe.timeframe)?;

    let vault = match loaded.spec.universe.track {
        UniverseTrack::VnCashEquities => LabDataVault::open_cash_discovery(&db_path, holdout_ms)?,
        UniverseTrack::VnDerivatives => {
            LabDataVault::open_derivatives_discovery(&db_path, interval)?
        }
    };

    let run_res = run_seven_gate_discovery_funnel(
        &vault,
        &loaded,
        registry,
        prior_trials,
        true,
        threads_override,
    );

    match run_res {
        Err(LabError::Gate0CausalLookaheadViolation {
            plugin_id,
            cut_index,
            bar_index,
            detail,
        }) => {
            let batch_trials = loaded.effective_batch_trials();
            let _ = ledger.append_and_fsync(NewLedgerEvent {
                event_kind: LedgerEventKind::BranchKilled,
                lineage_id: loaded.spec.lineage_id,
                family_slug: loaded.spec.family_slug,
                spec_sha256: loaded.spec_sha256,
                dataset_sha256: None,
                candidate_sha256: None,
                batch_trials,
                status: "killed_gate0_lookahead".to_owned(),
                failed_gate: Some(0),
                contaminated_holdout: false,
                fox_postmortem_note: format!(
                    "Bắt quả tang gian lận nhìn trộm tương lai (Lookahead Bias) ở Tầng 0 trên plugin `{plugin_id}` tại cut={cut_index}, bar={bar_index}: {detail}"
                ),
                metrics_summary: None,
            });
            Err(LabError::Gate0CausalLookaheadViolation {
                plugin_id,
                cut_index,
                bar_index,
                detail,
            })
        }
        Err(other) => Err(other),
        Ok(report) => {
            let cand_sha = report
                .best_candidate
                .as_ref()
                .map(|c| c.candidate_sha256.clone());
            let (ev_kind, status_str, postmortem) = if report.passed_pre_holdout {
                (
                    LedgerEventKind::PassedPreHoldout,
                    "passed_pre_holdout".to_owned(),
                    format!(
                        "Vượt qua đủ Tầng 0..6 trên Discovery (N={}, Sharpe={:.2}, MaxDD={:.1}%, M_total={}). Tập Holdout 2025–2026 vẫn giữ nguyên niêm phong 0-byte read.",
                        report.best_discovery.num_trades,
                        report.best_discovery.sharpe_ratio,
                        report.best_discovery.max_drawdown_pct,
                        report.cumulative_family_trials
                    ),
                )
            } else {
                (
                    LedgerEventKind::BranchKilled,
                    format!("branch_killed_gate_{}", report.failed_gate.unwrap_or(1)),
                    report
                        .failure_reason_vi
                        .clone()
                        .unwrap_or_else(|| "Bị bác bỏ bởi phễu kiểm định 7 tầng.".to_owned()),
                )
            };

            let metrics_json = serde_json::json!({
                "num_trades": report.best_discovery.num_trades,
                "realized_net_profit": report.best_discovery.realized_net_profit,
                "sharpe_ratio": report.best_discovery.sharpe_ratio,
                "max_drawdown_pct": report.best_discovery.max_drawdown_pct,
                "profit_factor": report.best_discovery.profit_factor,
                "cost_to_gross_edge_ratio": report.best_discovery.cost_to_gross_edge_ratio,
                "effective_rule_mask": report.effective_rule_mask,
                "elapsed_ms": report.elapsed_ms,
            });

            let ledger_entry = ledger.append_and_fsync(NewLedgerEvent {
                event_kind: ev_kind,
                lineage_id: loaded.spec.lineage_id.clone(),
                family_slug: loaded.spec.family_slug.clone(),
                spec_sha256: loaded.spec_sha256.clone(),
                dataset_sha256: Some(report.dataset_sha256.clone()),
                candidate_sha256: cand_sha,
                batch_trials: report.batch_trials,
                status: status_str,
                failed_gate: report.failed_gate,
                contaminated_holdout: false,
                fox_postmortem_note: postmortem,
                metrics_summary: Some(metrics_json),
            })?;

            let draft_dir = lab_dir.join("runs").join(&loaded.spec.lineage_id);
            write_experiment_bundle(&draft_dir, &loaded, &report, false, false, None)?;

            Ok(RunOutcome {
                draft_dir: draft_dir.display().to_string(),
                ledger_entry,
                report,
            })
        }
    }
}

/// `sumi-lab ablate --spec <path.toml>` (Dedicated Gate 2 Sequential & Leave-One-Out Rule-by-Rule Audit)
pub fn cmd_ablate(
    spec_path: &Path,
    db_override: Option<&Path>,
    lab_dir_override: Option<&Path>,
    registry: &SandboxRegistry,
) -> LabResult<Gate2AblationReport> {
    let loaded = load_spec_with_registry(spec_path, registry)?;
    let lab_dir = resolve_lab_home(lab_dir_override);
    let mut ledger = ResearchLedger::open(&lab_dir)?;
    let db_path = resolve_market_db_path(db_override);
    let holdout_ms = parse_ymd_start_ms(&loaded.spec.universe.sealed_holdout_window[0]).ok();
    let interval = backfill::parse_interval_token(&loaded.spec.universe.timeframe)?;

    let plugin_arc = match loaded.spec.hypothesis.sandbox_plugin.as_deref() {
        Some(pid) if !pid.trim().is_empty() => Some(
            registry
                .get(pid.trim())
                .ok_or_else(|| LabError::UnknownSandboxPlugin(pid.to_owned()))?,
        ),
        _ => None,
    };

    let rule_names: Vec<String> = if let Some(ref pl) = plugin_arc {
        pl.rule_components()
            .iter()
            .map(|s| (*s).to_owned())
            .collect()
    } else if !loaded.spec.hypothesis.custom_signal_clauses.is_empty() {
        loaded.spec.hypothesis.custom_signal_clauses.clone()
    } else if loaded.spec.role == ExperimentRole::PortfolioSleeve
        && loaded.spec.is_autonomous_sim_preset()
    {
        vec![
            "U1_DELIST_AUDIT".to_owned(),
            "U2_SUPER_STOCK_BREAKOUT".to_owned(),
            "U3_NARROW_DT2_LEADER_LO3".to_owned(),
            "U4_SLOT_ROTATION_INTRADAY_PIT".to_owned(),
            "U7_INDEX_BREADTH_DIV_DEFENSE".to_owned(),
        ]
    } else {
        Vec::new()
    };
    let full_mask = if let Some(ref pl) = plugin_arc {
        full_rule_mask_for_plugin(pl.as_ref())
    } else if rule_names.is_empty() {
        0
    } else {
        (1_u64 << rule_names.len().min(62)) - 1
    };

    let vault = match loaded.spec.universe.track {
        UniverseTrack::VnCashEquities => LabDataVault::open_cash_discovery(&db_path, holdout_ms)?,
        UniverseTrack::VnDerivatives => {
            LabDataVault::open_derivatives_discovery(&db_path, interval)?
        }
    };

    let candidates = loaded.expand_candidates(full_mask);
    // Pick midpoint representative dial candidate (e.g. fresh_touches=2, run_bars=3) for focused ablation
    let rep_cand = if let Ok(ref draft_manifest) =
        load_manifest(&lab_dir.join("runs").join(&loaded.spec.lineage_id))
    {
        draft_manifest.chosen_candidate.clone()
    } else {
        let mid_coords: Vec<usize> = loaded
            .ordered_axes
            .iter()
            .map(|(_, vals)| (vals.len() / 2).min(vals.len().saturating_sub(1)))
            .collect();
        if mid_coords.is_empty() {
            candidates[0].clone()
        } else {
            loaded.build_point_from_coords(0, mid_coords, full_mask)
        }
    };

    let disc_start_sec =
        parse_ymd_start_ms(&loaded.spec.universe.discovery_wfo_window[0])?.div_euclid(1_000);
    let disc_end_sec = parse_ymd_end_inclusive_ms(&loaded.spec.universe.discovery_wfo_window[1])?
        .min(vault.holdout_start_ms() - 1)
        .div_euclid(1_000);
    let scope = PitScopeFilter::from_spec_str(&loaded.spec.universe.pit_tier_scope);
    let require_edge =
        loaded.spec.role == ExperimentRole::RuleOrKt01Filter && !rule_names.is_empty();

    let abl = match loaded.spec.universe.track {
        UniverseTrack::VnCashEquities => {
            let ds = vault.load_vn_cash_dataset(interval)?;
            let uni = PreparedEquityUniverse::build(
                ds,
                interval,
                loaded.spec.universe.include_delisted_u1_audit,
            );
            run_rule_by_rule_ablation(
                &rep_cand.label,
                &rule_names,
                full_mask,
                require_edge,
                |mask| {
                    let empty_named = BTreeMap::new();
                    let (vals, named): (&[f64], &BTreeMap<String, f64>) =
                        if mask == 0 && plugin_arc.is_some() {
                            (&[], &empty_named)
                        } else {
                            (&rep_cand.values, &rep_cand.named)
                        };
                    uni.evaluate_variant(
                        &loaded,
                        plugin_arc.as_deref(),
                        vals,
                        named,
                        mask,
                        disc_start_sec,
                        disc_end_sec,
                        scope,
                        5.0,
                    )
                },
            )
        }
        UniverseTrack::VnDerivatives => {
            let dds = vault.load_derivatives_dataset(interval)?;
            let tf = interval_to_timeframe(interval);
            run_rule_by_rule_ablation(
                &rep_cand.label,
                &rule_names,
                full_mask,
                require_edge,
                |mask| {
                    evaluate_derivatives_variant(
                        &dds.candles,
                        tf,
                        plugin_arc.as_deref(),
                        &rep_cand.values,
                        &rep_cand.named,
                        mask,
                        None,
                    )
                },
            )
        }
    };

    let _ = ledger.append_and_fsync(NewLedgerEvent {
        event_kind: LedgerEventKind::AblationCompleted,
        lineage_id: loaded.spec.lineage_id,
        family_slug: loaded.spec.family_slug,
        spec_sha256: loaded.spec_sha256,
        dataset_sha256: None,
        candidate_sha256: Some(rep_cand.candidate_sha256),
        batch_trials: 0,
        status: if abl.passed {
            "ablation_marginal_edge_ok".to_owned()
        } else {
            "ablation_redundant_superstition".to_owned()
        },
        failed_gate: (!abl.passed).then_some(2),
        contaminated_holdout: false,
        fox_postmortem_note: if abl.redundant_rules.is_empty() {
            "Tất cả quy tắc con đều đóng góp biên dương.".to_owned()
        } else {
            format!(
                "Quy tắc bị gắn cờ REDUNDANT_SUPERSTITION: [{}].",
                abl.redundant_rules.join(", ")
            )
        },
        metrics_summary: None,
    });

    Ok(abl)
}

/// `sumi-lab unseal-holdout --lineage <id> --candidate-sha256 <hex>` (`Burn-on-Read` on `2025–2026`)
pub fn cmd_unseal_holdout(
    lineage_id: &str,
    candidate_sha256: &str,
    spec_override: Option<&Path>,
    db_override: Option<&Path>,
    lab_dir_override: Option<&Path>,
    allow_contaminated_rerun: bool,
    registry: &SandboxRegistry,
) -> LabResult<UnsealHoldoutOutcome> {
    let lab_dir = resolve_lab_home(lab_dir_override);
    let mut ledger = ResearchLedger::open(&lab_dir)?;
    let db_path = resolve_market_db_path(db_override);

    let draft_dir = lab_dir.join("runs").join(lineage_id);
    let draft_manifest = load_manifest(&draft_dir)?;
    if draft_manifest.candidate_sha256 != candidate_sha256 {
        return Err(LabError::PreHoldoutNotPassed {
            lineage_id: lineage_id.to_owned(),
            candidate_sha256: candidate_sha256.to_owned(),
        });
    }

    let loaded = if let Some(sp) = spec_override {
        load_spec_with_registry(sp, registry)?
    } else {
        let preliminary: ExperimentSpecV1 = toml::from_str(&draft_manifest.raw_spec_toml)?;
        let dial_order: Vec<String> = preliminary
            .hypothesis
            .sandbox_plugin
            .as_deref()
            .and_then(|pid| registry.get(pid.trim()))
            .map(|pl| pl.dial_names().iter().map(|s| (*s).to_owned()).collect())
            .unwrap_or_default();
        let refs: Vec<&str> = dial_order.iter().map(String::as_str).collect();
        ExperimentSpecV1::parse_str(&draft_manifest.raw_spec_toml, &refs)?
    };

    let interval = backfill::parse_interval_token(&loaded.spec.universe.timeframe)?;
    let holdout_start_ms = match loaded.spec.universe.track {
        UniverseTrack::VnCashEquities => {
            parse_ymd_start_ms(&loaded.spec.universe.sealed_holdout_window[0])
                .map_or(SEALED_EQUITY_HOLDOUT_START_MS, |ms| {
                    ms.min(SEALED_EQUITY_HOLDOUT_START_MS)
                })
        }
        UniverseTrack::VnDerivatives => {
            let ro = sumi_data::open_sqlite_readonly_zero_mutation(&db_path, 3_000)?;
            compute_derivatives_holdout_start_ms(&ro, interval)?
        }
    };

    // Burn-on-Read firewall: writes & fsyncs receipt BEFORE querying Holdout bars!
    let unsealed_vault = holdout_seal::unseal_holdout_with_burn_on_read(
        &mut ledger,
        &db_path,
        lineage_id,
        candidate_sha256,
        holdout_start_ms,
        allow_contaminated_rerun,
    )?;

    let worst_wfo_dd = draft_manifest
        .funnel_report
        .gate4_wfo
        .as_ref()
        .map_or(15.0, |w| w.worst_fold_oos_dd_pct.max(8.0));

    let (g7_rep, holdout_curve) = evaluate_unsealed_holdout_gate7(
        &unsealed_vault,
        &loaded,
        registry,
        &draft_manifest.chosen_candidate,
        draft_manifest.effective_rule_mask,
        worst_wfo_dd,
    )?;

    let contaminated = g7_rep.contaminated_holdout;
    let passed_g7 = g7_rep.passed;
    let receipt_sha = g7_rep.receipt_sha256.clone();

    let mut full_report = draft_manifest.funnel_report;
    full_report.gate7_holdout = Some(g7_rep);
    full_report.holdout_curve = holdout_curve;

    let eval_entry = ledger.append_and_fsync(NewLedgerEvent {
        event_kind: LedgerEventKind::HoldoutEvaluated,
        lineage_id: lineage_id.to_owned(),
        family_slug: loaded.spec.family_slug.clone(),
        spec_sha256: loaded.spec_sha256.clone(),
        dataset_sha256: Some(full_report.dataset_sha256.clone()),
        candidate_sha256: Some(candidate_sha256.to_owned()),
        batch_trials: 0,
        status: if contaminated {
            "holdout_contaminated".to_owned()
        } else if passed_g7 {
            "passed_all_7_gates".to_owned()
        } else {
            "failed_gate_7_holdout".to_owned()
        },
        failed_gate: (!passed_g7).then_some(7),
        contaminated_holdout: contaminated,
        fox_postmortem_note: if contaminated {
            "Cảnh báo đỏ: Lần chạy lại Holdout bị đóng dấu `contaminated_holdout = true`, khóa cứng lệnh `promote`.".to_owned()
        } else if passed_g7 {
            "Ứng viên vượt qua kiểm định 1 lần (One-Shot) trên tập Sealed Holdout 2025–2026!".to_owned()
        } else {
            "Ứng viên thất bại trên tập Sealed Holdout 2025–2026; nhánh nghiên cứu này bị đóng vĩnh viễn.".to_owned()
        },
        metrics_summary: None,
    })?;

    let short_sha = &candidate_sha256[..candidate_sha256.len().min(8)];
    let promo_dir: PathBuf = lab_dir
        .join("promotions")
        .join(format!("{lineage_id}_{short_sha}"));
    write_experiment_bundle(
        &promo_dir,
        &loaded,
        &full_report,
        true,
        contaminated,
        Some(receipt_sha),
    )?;

    Ok(UnsealHoldoutOutcome {
        bundle_dir: promo_dir.display().to_string(),
        passed_gate7: passed_g7,
        contaminated_holdout: contaminated,
        ledger_entry: eval_entry,
        report: full_report,
    })
}

/// `sumi-lab verify --bundle <dir>`
pub fn cmd_verify(
    bundle_dir: &Path,
    db_override: Option<&Path>,
    registry: &SandboxRegistry,
) -> LabResult<BundleVerifyReport> {
    verify_bundle(bundle_dir, db_override, registry)
}

/// CLI entrypoint for `sumi-lab verify --bundle <dir> [--db <path>] [--no-replay]`:
/// When `--no-replay` is not set and `--db` is omitted, automatically probes `resolve_market_db_path(None)`
/// and executes deterministic `f64::to_bits()` replay whenever `dataset_sha256` matches `manifest.dataset_sha256`.
pub fn cmd_verify_cli(
    bundle_dir: &Path,
    db_override: Option<&Path>,
    no_replay: bool,
    registry: &SandboxRegistry,
) -> LabResult<BundleVerifyReport> {
    if no_replay {
        verify_bundle_with_options(bundle_dir, None, false, registry)
    } else if db_override.is_some() {
        verify_bundle_with_options(bundle_dir, db_override, false, registry)
    } else {
        verify_bundle_with_options(bundle_dir, None, true, registry)
    }
}

/// `sumi-lab promote --bundle <dir>`
pub fn cmd_promote(
    bundle_dir: &Path,
    sumi_data_dir_override: Option<&Path>,
    lab_dir_override: Option<&Path>,
    registry: &SandboxRegistry,
) -> LabResult<PromoteReport> {
    let lab_home = resolve_lab_home(lab_dir_override);
    promote_bundle(
        bundle_dir,
        sumi_data_dir_override,
        Some(lab_home.as_path()),
        registry,
    )
}
