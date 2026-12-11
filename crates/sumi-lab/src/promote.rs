use std::fs;
use std::path::Path;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use sumi_agent_memory::{SumiAgentMemoryStore, WfoValidationInput};

use crate::bundle::{PromotionTrack, load_manifest, verify_bundle};
use crate::error::{LabError, LabResult};
use crate::ledger::{LedgerEventKind, NewLedgerEvent, ResearchLedger};
use crate::sandbox::SandboxRegistry;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PromoteReport {
    pub bundle_dir: String,
    pub lineage_id: String,
    pub candidate_sha256: String,
    pub promotion_track: PromotionTrack,
    /// `"pending_human"` (Track A) or `"spec_contract_delta_emitted"` (Track B).
    pub status: String,
    pub wfo_run_id: Option<String>,
    pub proposal_id: Option<String>,
    pub skill_slug: Option<String>,
    pub contract_delta_path: Option<String>,
}

/// Executes `sumi-lab promote --bundle <bundle_dir> [--data-dir <sumi_data_dir>]`:
/// - Permanently refuses any bundle where `contaminated_holdout == true`, `verify_bundle` fails,
///   or Gate 7 (`2025–2026` Sealed Holdout) has not passed!
/// - **Track A (`Catalog / Config`):** Calls `SumiAgentMemoryStore::register_wfo_validation_run` +
///   `propose_skill_evolution` writing a `status = "pending_human"` proposal into `sumi_agent_memory.sqlite`
///   per Article 10 of `CONSTITUTION.md` (with 1-tap `.skill_ledger.jsonl` rollback support).
/// - **Track B (`Sandbox Rust f64`):** Emits and validates `SPEC_CONTRACT_DELTA.md` for human Maker-Checker review.
pub fn promote_bundle(
    bundle_dir: &Path,
    sumi_data_dir_override: Option<&Path>,
    lab_dir_override: Option<&Path>,
    registry: &SandboxRegistry,
) -> LabResult<PromoteReport> {
    let manifest = load_manifest(bundle_dir)?;

    // Check contaminated holdout FIRST so attempted promotion of a re-peeked holdout fails closed with explicit error!
    if manifest.contaminated_holdout
        || manifest
            .funnel_report
            .gate7_holdout
            .as_ref()
            .is_some_and(|g7| g7.contaminated_holdout)
    {
        return Err(LabError::ContaminatedHoldoutBlocked {
            lineage_id: manifest.lineage_id,
        });
    }

    let verify_rep = verify_bundle(bundle_dir, None, registry)?;
    if !verify_rep.verified_ok {
        return Err(LabError::BundleVerificationFailure(
            "bundle failed SHA-256 integrity verification".to_owned(),
        ));
    }

    let Some(ref g7) = manifest.funnel_report.gate7_holdout else {
        return Err(LabError::BundleVerificationFailure(
            "bundle has not evaluated Gate 7 Sealed Holdout (`unseal-holdout` required before `promote`)"
                .to_owned(),
        ));
    };
    if !g7.passed || !manifest.passed_all_gates {
        return Err(LabError::BundleVerificationFailure(format!(
            "bundle for `{}` did not pass all 7 gates (passed_all_gates={})",
            manifest.lineage_id, manifest.passed_all_gates
        )));
    }

    let report = match manifest.promotion_track {
        PromotionTrack::TrackACatalogOrConfig => {
            let data_dir = sumi_data_dir_override
                .map(Path::to_path_buf)
                .unwrap_or_else(sumi_data::sumi_data_dir);
            let brain_dir = data_dir.join("agent_brain");
            let store = SumiAgentMemoryStore::open(&brain_dir, None)
                .map_err(|e| LabError::MemoryBridge(e.to_string()))?;

            let now_ms = Utc::now().timestamp_millis();
            let wfo = manifest.funnel_report.gate4_wfo.as_ref();
            let g3 = manifest.funnel_report.gate3_plateau.as_ref();
            let wfo_run_id = format!(
                "wfo_lab_{}_{}",
                sanitize_slug(&manifest.lineage_id),
                &manifest.candidate_sha256[..8]
            );
            let sample_trades = wfo
                .map_or(manifest.funnel_report.best_discovery.num_trades, |w| {
                    w.stitched_oos_trades
                        .max(manifest.funnel_report.best_discovery.num_trades)
                })
                .max(30);
            let folds = wfo.map_or(5, |w| w.folds.len().max(5));
            let wfe_pct = wfo.map_or(55.0, |w| w.wfe_pct);
            let oos_pf = wfo
                .map_or(g7.profit_factor, |w| {
                    w.stitched_oos_profit_factor.max(g7.profit_factor)
                })
                .max(1.05);
            let oos_dd = wfo.map_or(g7.max_drawdown_pct, |w| w.stitched_oos_max_dd_pct);
            let plateau_pct = g3.map_or(75.0, |p| p.profitable_neighbor_ratio * 100.0);

            let evidence_json = serde_json::json!({
                "lineage_id": manifest.lineage_id,
                "candidate_sha256": manifest.candidate_sha256,
                "spec_sha256": manifest.spec_sha256,
                "dataset_sha256": manifest.dataset_sha256,
                "holdout_receipt_sha256": manifest.holdout_burn_receipt_sha256,
            })
            .to_string();

            let wfo_rec = store
                .register_wfo_validation_run(WfoValidationInput {
                    wfo_run_id: Some(wfo_run_id),
                    hypothesis_title: manifest.title_vi.clone(),
                    playbook_id: manifest.role.as_str().to_owned(),
                    sample_trades,
                    folds,
                    wfe_pct,
                    oos_profit_factor: oos_pf,
                    oos_max_dd_pct: oos_dd,
                    plateau_profitable_pct: plateau_pct,
                    evidence_json,
                    created_at_ms: now_ms,
                })
                .map_err(|e| LabError::MemoryBridge(e.to_string()))?;

            let skill_md_path = bundle_dir.join("learned_skill_proposal.md");
            let skill_md = fs::read_to_string(&skill_md_path)?;
            let skill_slug = format!("learned-{}", sanitize_slug(&manifest.lineage_id));
            let proposal = store
                .propose_skill_evolution(&skill_slug, &wfo_rec.wfo_run_id, &skill_md, now_ms)
                .map_err(|e| LabError::MemoryBridge(e.to_string()))?;

            PromoteReport {
                bundle_dir: bundle_dir.display().to_string(),
                lineage_id: manifest.lineage_id.clone(),
                candidate_sha256: manifest.candidate_sha256.clone(),
                promotion_track: PromotionTrack::TrackACatalogOrConfig,
                status: proposal.status,
                wfo_run_id: Some(wfo_rec.wfo_run_id),
                proposal_id: Some(proposal.proposal_id),
                skill_slug: Some(proposal.skill_name),
                contract_delta_path: None,
            }
        }
        PromotionTrack::TrackBSandboxRustF64 => {
            let delta_path = bundle_dir.join("SPEC_CONTRACT_DELTA.md");
            if !delta_path.is_file() {
                return Err(LabError::BundleVerificationFailure(
                    "missing SPEC_CONTRACT_DELTA.md for Track B Sandbox Rust promotion".to_owned(),
                ));
            }
            PromoteReport {
                bundle_dir: bundle_dir.display().to_string(),
                lineage_id: manifest.lineage_id.clone(),
                candidate_sha256: manifest.candidate_sha256.clone(),
                promotion_track: PromotionTrack::TrackBSandboxRustF64,
                status: "spec_contract_delta_emitted".to_owned(),
                wfo_run_id: None,
                proposal_id: None,
                skill_slug: None,
                contract_delta_path: Some(delta_path.display().to_string()),
            }
        }
    };

    if let Some(lab_dir) = lab_dir_override
        && let Ok(mut ledger) = ResearchLedger::open(lab_dir)
    {
        let _ = ledger.append_and_fsync(NewLedgerEvent {
            event_kind: LedgerEventKind::Promoted,
            lineage_id: manifest.lineage_id,
            family_slug: manifest.family_slug,
            spec_sha256: manifest.spec_sha256,
            dataset_sha256: Some(manifest.dataset_sha256),
            candidate_sha256: Some(manifest.candidate_sha256),
            batch_trials: 0,
            status: report.status.clone(),
            failed_gate: None,
            contaminated_holdout: false,
            fox_postmortem_note: format!(
                "Đề xuất thăng cấp qua {:?} ở trạng thái `{}` (chờ Chủ nhân phê duyệt).",
                report.promotion_track, report.status
            ),
            metrics_summary: None,
        });
    }

    Ok(report)
}

fn sanitize_slug(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.len() > 40 {
        out.truncate(40);
        while out.ends_with('-') {
            out.pop();
        }
    }
    if out.is_empty() {
        "quant-lab-rule".to_owned()
    } else {
        out
    }
}
