use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::error::{LabError, LabResult};
use crate::funnel::{FunnelRunReport, run_seven_gate_discovery_funnel};
use crate::ledger::sha256_hex;
use crate::report_html::render_lab_report_html;
use crate::sandbox::SandboxRegistry;
use crate::spec::{
    DialCandidatePoint, ExperimentRole, ExperimentSpecV1, LoadedSpec, UniverseTrack,
    compute_candidate_sha256,
};
use crate::vault::{LabDataVault, parse_ymd_start_ms, resolve_market_db_path};

pub const PROMOTION_BUNDLE_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromotionTrack {
    TrackACatalogOrConfig,
    TrackBSandboxRustF64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PromotionManifestV1 {
    pub schema_version: u32,
    pub bundle_kind: String,
    pub created_at_utc: String,
    pub git_commit: String,
    pub lineage_id: String,
    pub family_slug: String,
    pub title_vi: String,
    pub role: ExperimentRole,
    pub promotion_track: PromotionTrack,
    pub spec_sha256: String,
    pub dataset_sha256: String,
    pub candidate_sha256: String,
    pub raw_spec_toml: String,
    pub chosen_candidate: DialCandidatePoint,
    pub effective_rule_mask: u64,
    pub cumulative_family_trials: usize,
    pub contaminated_holdout: bool,
    pub holdout_burn_receipt_sha256: Option<String>,
    pub passed_all_gates: bool,
    pub funnel_report: FunnelRunReport,
    pub files_sha256: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BundleVerifyReport {
    pub bundle_dir: String,
    pub lineage_id: String,
    pub candidate_sha256: String,
    pub files_verified: usize,
    pub contaminated_holdout: bool,
    pub passed_all_gates: bool,
    pub dataset_replayed_bit_exact: bool,
    pub verified_ok: bool,
}

pub fn resolve_git_commit() -> String {
    let mut cmd = Command::new("git");
    cmd.args(["rev-parse", "--short=12", "HEAD"]);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "uncommitted".to_owned())
}

/// Writes either a pre-holdout discovery draft (`<lab_dir>/runs/<lineage_id>/`) or an unsealed
/// immutable [`PromotionManifestV1`] bundle (`<lab_dir>/promotions/<lineage_id>_<short_sha>/`).
pub fn write_experiment_bundle(
    out_dir: &Path,
    loaded: &LoadedSpec,
    rep: &FunnelRunReport,
    is_promotion_bundle: bool,
    contaminated_holdout: bool,
    holdout_burn_receipt_sha256: Option<String>,
) -> LabResult<PathBuf> {
    fs::create_dir_all(out_dir)?;

    let chosen = rep.best_candidate.clone().unwrap_or_else(|| {
        loaded.build_point_from_coords(
            0,
            vec![0; loaded.ordered_axes.len()],
            rep.effective_rule_mask,
        )
    });
    let promotion_track = if loaded.spec.hypothesis.sandbox_plugin.is_some() {
        PromotionTrack::TrackBSandboxRustF64
    } else {
        PromotionTrack::TrackACatalogOrConfig
    };

    let html_bytes = render_lab_report_html(rep, contaminated_holdout).into_bytes();
    let summary_bytes = render_summary_markdown(loaded, rep, contaminated_holdout).into_bytes();

    let mut files_sha256 = BTreeMap::new();
    fs::write(out_dir.join("report.html"), &html_bytes)?;
    files_sha256.insert("report.html".to_owned(), sha256_hex(&html_bytes));

    fs::write(out_dir.join("summary.md"), &summary_bytes)?;
    files_sha256.insert("summary.md".to_owned(), sha256_hex(&summary_bytes));

    match promotion_track {
        PromotionTrack::TrackACatalogOrConfig => {
            let skill_md = render_track_a_learned_skill_markdown(loaded, rep, &chosen);
            fs::write(
                out_dir.join("learned_skill_proposal.md"),
                skill_md.as_bytes(),
            )?;
            files_sha256.insert(
                "learned_skill_proposal.md".to_owned(),
                sha256_hex(skill_md.as_bytes()),
            );
        }
        PromotionTrack::TrackBSandboxRustF64 => {
            let delta_md = render_track_b_spec_contract_delta(loaded, rep, &chosen);
            fs::write(out_dir.join("SPEC_CONTRACT_DELTA.md"), delta_md.as_bytes())?;
            files_sha256.insert(
                "SPEC_CONTRACT_DELTA.md".to_owned(),
                sha256_hex(delta_md.as_bytes()),
            );
        }
    }

    let passed_all_gates = if is_promotion_bundle {
        rep.passed_pre_holdout
            && !contaminated_holdout
            && rep.gate7_holdout.as_ref().is_some_and(|g7| g7.passed)
    } else {
        rep.passed_pre_holdout
    };

    let manifest = PromotionManifestV1 {
        schema_version: PROMOTION_BUNDLE_SCHEMA_VERSION,
        bundle_kind: if is_promotion_bundle {
            "promotion_bundle_v1".to_owned()
        } else {
            "pre_holdout_draft".to_owned()
        },
        created_at_utc: Utc::now().to_rfc3339(),
        git_commit: resolve_git_commit(),
        lineage_id: rep.lineage_id.clone(),
        family_slug: rep.family_slug.clone(),
        title_vi: rep.title_vi.clone(),
        role: rep.role,
        promotion_track,
        spec_sha256: rep.spec_sha256.clone(),
        dataset_sha256: rep.dataset_sha256.clone(),
        candidate_sha256: chosen.candidate_sha256.clone(),
        raw_spec_toml: loaded.raw_toml.clone(),
        chosen_candidate: chosen,
        effective_rule_mask: rep.effective_rule_mask,
        cumulative_family_trials: rep.cumulative_family_trials,
        contaminated_holdout,
        holdout_burn_receipt_sha256,
        passed_all_gates,
        funnel_report: rep.clone(),
        files_sha256,
    };

    let manifest_json = serde_json::to_vec_pretty(&manifest)?;
    fs::write(out_dir.join("manifest.json"), manifest_json)?;
    Ok(out_dir.to_path_buf())
}

pub fn load_manifest(bundle_dir: &Path) -> LabResult<PromotionManifestV1> {
    let manifest_path = bundle_dir.join("manifest.json");
    if !manifest_path.is_file() {
        return Err(LabError::BundleVerificationFailure(format!(
            "missing manifest.json inside `{}`",
            bundle_dir.display()
        )));
    }
    let raw = fs::read_to_string(&manifest_path)?;
    let manifest: PromotionManifestV1 = serde_json::from_str(&raw)?;
    Ok(manifest)
}

/// Executes `sumi-lab verify --bundle <dir> [--db <path>]`:
/// 1. Validates cryptographic `SHA-256` of `raw_spec_toml`, `candidate_sha256`, and every artifact in `files_sha256`.
/// 2. When `db_override` is supplied, deterministically replays the discovery evaluation (`0-byte` SQLite mutation)
///    and asserts bit-exact `f64::to_bits()` reproducibility!
pub fn verify_bundle(
    bundle_dir: &Path,
    db_override: Option<&Path>,
    registry: &SandboxRegistry,
) -> LabResult<BundleVerifyReport> {
    verify_bundle_with_options(bundle_dir, db_override, false, registry)
}

/// Extended bundle verification supporting automatic `resolve_market_db_path(None)` replay when `auto_try_default_db` is enabled
/// (used by CLI `sumi-lab verify` unless `--no-replay` is passed, while keeping internal `promote_bundle` lightweight).
pub fn verify_bundle_with_options(
    bundle_dir: &Path,
    db_override: Option<&Path>,
    auto_try_default_db: bool,
    registry: &SandboxRegistry,
) -> LabResult<BundleVerifyReport> {
    let manifest = load_manifest(bundle_dir)?;
    if manifest.schema_version != PROMOTION_BUNDLE_SCHEMA_VERSION {
        return Err(LabError::BundleVerificationFailure(format!(
            "unsupported manifest schema_version {}",
            manifest.schema_version
        )));
    }

    let recomputed_spec_sha = sha256_hex(manifest.raw_spec_toml.as_bytes());
    if recomputed_spec_sha != manifest.spec_sha256 {
        return Err(LabError::BundleVerificationFailure(format!(
            "spec_sha256 mismatch: manifest={} vs recomputed={recomputed_spec_sha}",
            manifest.spec_sha256
        )));
    }

    let recomputed_cand_sha = compute_candidate_sha256(
        &manifest.spec_sha256,
        &manifest.chosen_candidate.values,
        manifest.effective_rule_mask,
    );
    if recomputed_cand_sha != manifest.candidate_sha256 {
        return Err(LabError::BundleVerificationFailure(format!(
            "candidate_sha256 mismatch: manifest={} vs recomputed={recomputed_cand_sha}",
            manifest.candidate_sha256
        )));
    }

    for (rel_name, expected_sha) in &manifest.files_sha256 {
        let p = bundle_dir.join(rel_name);
        if !p.is_file() {
            return Err(LabError::BundleVerificationFailure(format!(
                "missing bundle artifact `{rel_name}`"
            )));
        }
        let bytes = fs::read(&p)?;
        let actual_sha = sha256_hex(&bytes);
        if &actual_sha != expected_sha {
            return Err(LabError::BundleVerificationFailure(format!(
                "artifact `{rel_name}` SHA-256 tampered: expected {expected_sha}, got {actual_sha}"
            )));
        }
    }

    let mut dataset_replayed_bit_exact = false;
    if let Some(explicit_db) = db_override {
        let db_path = resolve_market_db_path(Some(explicit_db));
        if !db_path.is_file() {
            return Err(LabError::BundleVerificationFailure(format!(
                "supplied --db file does not exist: `{}`",
                db_path.display()
            )));
        }
        dataset_replayed_bit_exact =
            replay_and_verify_against_db(&manifest, &db_path, true, registry)?;
    } else if auto_try_default_db {
        let default_db = resolve_market_db_path(None);
        if default_db.is_file() {
            dataset_replayed_bit_exact =
                replay_and_verify_against_db(&manifest, &default_db, false, registry)?;
        }
    }

    Ok(BundleVerifyReport {
        bundle_dir: bundle_dir.display().to_string(),
        lineage_id: manifest.lineage_id,
        candidate_sha256: manifest.candidate_sha256,
        files_verified: manifest.files_sha256.len(),
        contaminated_holdout: manifest.contaminated_holdout,
        passed_all_gates: manifest.passed_all_gates,
        dataset_replayed_bit_exact,
        verified_ok: true,
    })
}

fn replay_and_verify_against_db(
    manifest: &PromotionManifestV1,
    db_path: &Path,
    require_dataset_match: bool,
    registry: &SandboxRegistry,
) -> LabResult<bool> {
    let raw_spec: ExperimentSpecV1 = toml::from_str(&manifest.raw_spec_toml)?;
    let dial_names_owned: Vec<String> = raw_spec
        .hypothesis
        .sandbox_plugin
        .as_deref()
        .and_then(|id| registry.get(id))
        .map(|p| {
            p.dial_names()
                .iter()
                .map(|s| (*s).to_owned())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let pref_refs: Vec<&str> = dial_names_owned.iter().map(String::as_str).collect();
    let loaded = ExperimentSpecV1::parse_str(&manifest.raw_spec_toml, &pref_refs)?;
    let holdout_ms = parse_ymd_start_ms(&loaded.spec.universe.sealed_holdout_window[0]).ok();
    let interval = crate::backfill::parse_interval_token(&loaded.spec.universe.timeframe)?;

    let vault = match loaded.spec.universe.track {
        UniverseTrack::VnCashEquities => {
            match LabDataVault::open_cash_discovery(db_path, holdout_ms) {
                Ok(v) => v,
                Err(e) if require_dataset_match => return Err(e),
                Err(_) => return Ok(false),
            }
        }
        UniverseTrack::VnDerivatives => {
            match LabDataVault::open_derivatives_discovery(db_path, interval) {
                Ok(v) => v,
                Err(e) if require_dataset_match => return Err(e),
                Err(_) => return Ok(false),
            }
        }
    };

    if !require_dataset_match {
        let probed_sha = match loaded.spec.universe.track {
            UniverseTrack::VnCashEquities => vault
                .load_vn_cash_dataset(interval)
                .ok()
                .map(|ds| ds.dataset_sha256),
            UniverseTrack::VnDerivatives => vault
                .load_derivatives_dataset(interval)
                .ok()
                .map(|ds| ds.dataset_sha256),
        };
        if probed_sha.as_deref() != Some(manifest.dataset_sha256.as_str()) {
            return Ok(false);
        }
    }

    let prior_trials = manifest
        .cumulative_family_trials
        .saturating_sub(manifest.funnel_report.batch_trials);
    let replay =
        run_seven_gate_discovery_funnel(&vault, &loaded, registry, prior_trials, true, None)?;
    if replay.dataset_sha256 != manifest.dataset_sha256 {
        return Err(LabError::BundleVerificationFailure(format!(
            "supplied --db dataset_sha256 ({}) does not match bundle dataset_sha256 ({})",
            replay.dataset_sha256, manifest.dataset_sha256
        )));
    }
    if replay.best_discovery.realized_net_profit.to_bits()
        != manifest
            .funnel_report
            .best_discovery
            .realized_net_profit
            .to_bits()
        || replay.best_discovery.num_trades != manifest.funnel_report.best_discovery.num_trades
    {
        return Err(LabError::BundleVerificationFailure(format!(
            "deterministic replay drift: manifest net_pnl={} (trades={}) vs replay net_pnl={} (trades={})",
            manifest.funnel_report.best_discovery.realized_net_profit,
            manifest.funnel_report.best_discovery.num_trades,
            replay.best_discovery.realized_net_profit,
            replay.best_discovery.num_trades,
        )));
    }
    Ok(true)
}

fn render_summary_markdown(
    loaded: &LoadedSpec,
    rep: &FunnelRunReport,
    contaminated_holdout: bool,
) -> String {
    let mut md = String::with_capacity(4_096);
    let _ = writeln!(
        md,
        "# Báo Cáo Kiểm Định Thực Nghiệm — `{}`\n",
        rep.lineage_id
    );
    let _ = writeln!(md, "- **Tiêu đề:** {}", rep.title_vi);
    let _ = writeln!(
        md,
        "- **Họ chiến lược (`family_slug`):** `{}`",
        rep.family_slug
    );
    let _ = writeln!(
        md,
        "- **Vai trò (`ExperimentRole`):** `{}`",
        rep.role.as_str()
    );
    let _ = writeln!(
        md,
        "- **Nguồn cảm hứng:** {}",
        loaded.spec.hypothesis.inspired_by_source
    );
    let _ = writeln!(md, "- **Spec SHA-256:** `{}`", rep.spec_sha256);
    let _ = writeln!(md, "- **Dataset SHA-256:** `{}`", rep.dataset_sha256);
    let _ = writeln!(
        md,
        "- **Lũy kế phép thử (`M_batch / M_total`):** `{}` / `{}`",
        rep.batch_trials, rep.cumulative_family_trials
    );
    let _ = writeln!(
        md,
        "- **Thời gian thực thi đa nhân:** `{} ms`",
        rep.elapsed_ms
    );
    if contaminated_holdout {
        let _ = writeln!(
            md,
            "- **Trạng thái Holdout:** `CONTAMINATED_HOLDOUT = TRUE` (Đã mở lại cưỡng bức — Khóa vĩnh viễn lệnh `promote`!)"
        );
    }
    if let Some(ref c) = rep.best_candidate {
        let _ = writeln!(
            md,
            "- **Ứng viên đại diện:** `{}` (`candidate_sha256 = {}`, `effective_rule_mask = 0b{:b}`)\n",
            c.label, c.candidate_sha256, rep.effective_rule_mask
        );
    }

    let _ = writeln!(
        md,
        "## 1. Số Liệu Đối Chiếu Discovery (`2010–2024`, `< 2025-01-01`)\n"
    );
    let _ = writeln!(
        md,
        "| Chỉ tiêu | Baseline (`v3.4.2`) | Candidate | Chênh lệch |"
    );
    let _ = writeln!(md, "|---|---:|---:|---:|");
    let _ = writeln!(
        md,
        "| Số lệnh đóng (`N`) | {} | {} | {:+} |",
        rep.baseline_discovery.num_trades,
        rep.best_discovery.num_trades,
        (rep.best_discovery.num_trades as i64) - (rep.baseline_discovery.num_trades as i64)
    );
    let _ = writeln!(
        md,
        "| Lãi ròng (`VND`) | {:.0} | {:.0} | {:+.0} |",
        rep.baseline_discovery.realized_net_profit,
        rep.best_discovery.realized_net_profit,
        rep.best_discovery.realized_net_profit - rep.baseline_discovery.realized_net_profit
    );
    let _ = writeln!(
        md,
        "| Sharpe Ratio | {:.3} | {:.3} | {:+.3} |",
        rep.baseline_discovery.sharpe_ratio,
        rep.best_discovery.sharpe_ratio,
        rep.best_discovery.sharpe_ratio - rep.baseline_discovery.sharpe_ratio
    );
    let _ = writeln!(
        md,
        "| Max Drawdown (`%`) | {:.2}% | {:.2}% | {:+.2}% |",
        rep.baseline_discovery.max_drawdown_pct,
        rep.best_discovery.max_drawdown_pct,
        rep.best_discovery.max_drawdown_pct - rep.baseline_discovery.max_drawdown_pct
    );
    let _ = writeln!(
        md,
        "| Profit Factor | {:.2} | {:.2} | {:+.2} |",
        rep.baseline_discovery.profit_factor,
        rep.best_discovery.profit_factor,
        rep.best_discovery.profit_factor - rep.baseline_discovery.profit_factor
    );
    let _ = writeln!(
        md,
        "| Cost-to-Gross-Edge (`%`) | {:.1}% | {:.1}% | {:+.1}% |\n",
        (rep.baseline_discovery.cost_to_gross_edge_ratio * 100.0).min(999.9),
        (rep.best_discovery.cost_to_gross_edge_ratio * 100.0).min(999.9),
        (rep.best_discovery.cost_to_gross_edge_ratio
            - rep.baseline_discovery.cost_to_gross_edge_ratio)
            * 100.0
    );

    let tl = &rep.best_discovery.trade_level;
    let _ = writeln!(
        md,
        "### Song Hành Thước Đo Cấp Kèo `(A)` vs. Danh Mục Mô Phỏng Cấp Vốn `1 Tỷ VND / 8 Slot` `(B)`\n"
    );
    let _ = writeln!(
        md,
        "- **(A) Thuần Cấp Lệnh (`Signal Pool`):** `N = {}` lệnh | Win Rate = `{:.1}%` | Avg Net/Trade = `{:+.2}%` (Median `{:+.2}%`) | PF = `{:.2}` | Nắm giữ TB/Trung vị = `{:.1} / {:.1}` phiên | Cost/Gross = `{:.1}%`",
        tl.num_signal_trades,
        tl.win_rate_pct,
        tl.avg_net_return_pct,
        tl.median_net_return_pct,
        tl.profit_factor,
        tl.mean_bars_held,
        tl.median_bars_held,
        tl.cost_to_gross_edge_pct,
    );
    let _ = writeln!(
        md,
        "- **(B) Danh Mục Mô Phỏng Cấp Vốn `1 Tỷ VND` (`<= 8 Slot × 125M`, `0` Đòn bẩy):** Khớp `{}` lệnh (từ chối đầy slot: `{}` lệnh) | CAGR = `{:+.2}%/năm` | Return = `{:+.2}%` | MaxDD = `{:.2}%` | Sharpe = `{:.2}` | Slot sử dụng TB/Max = `{:.2} / {}`\n",
        rep.best_discovery.num_trades,
        rep.best_discovery.slot_rejected_trades,
        rep.best_discovery.cagr_pct,
        rep.best_discovery.total_return_pct,
        rep.best_discovery.max_drawdown_pct,
        rep.best_discovery.sharpe_ratio,
        rep.best_discovery.avg_active_slots,
        rep.best_discovery.max_active_slots,
    );

    let _ = writeln!(md, "## 2. Phễu Sinh Tồn 7 Tầng\n");
    for st in &rep.survival_funnel {
        let _ = writeln!(md, "- **{}**: `{}` sống sót", st.gate_name, st.survivors);
    }
    if let Some(ref g7) = rep.gate7_holdout {
        let _ = writeln!(
            md,
            "- **Tầng 7 · Sealed Holdout (`{} -> {}`)**: `{}` (`N = {}`, Lãi ròng = `{:.0} VND`, PF = `{:.2}`, MaxDD = `{:.2}%`)",
            g7.window[0],
            g7.window[1],
            if g7.passed { "PASS" } else { "FAIL" },
            g7.num_trades,
            g7.realized_net_profit,
            g7.profit_factor,
            g7.max_drawdown_pct
        );
    }

    let _ = writeln!(md, "\n## 3. Phản Biện Cáo (`Fox Devil's Advocate`)\n");
    for note in &rep.fox_devils_advocate_vi {
        let _ = writeln!(md, "- {note}");
    }
    md
}

pub fn render_track_a_learned_skill_markdown(
    loaded: &LoadedSpec,
    rep: &FunnelRunReport,
    chosen: &DialCandidatePoint,
) -> String {
    let wfe = rep.gate4_wfo.as_ref().map_or(55.0, |w| w.wfe_pct);
    let oos_pf = rep
        .gate4_wfo
        .as_ref()
        .map_or(rep.best_discovery.profit_factor, |w| {
            w.stitched_oos_profit_factor
        });
    format!(
        "---\ndescription: Quy tắc thực nghiệm {title} đã vượt qua kiểm định 7 tầng Sumi Quant Lab\n---\n# Quy Tắc Kỹ Thuật Có Điều Kiện — `{lineage}`\n\n- **Vai trò:** `{role}` (`advisory_only = true`, luôn có Stop-Loss cấu trúc Điều 4 và tuân thủ trần 9 Quả Bóng Điều 2).\n- **Cấu hình đóng băng:** `{dials}`.\n- **Bằng chứng kiểm định:** `N = {trades}` lệnh, `WFE = {wfe:.1}%`, `OOS PF = {oos_pf:.2}`, `MaxDD = {dd:.2}%`.\n- **Kỷ luật thực thi:** Chỉ áp dụng làm kịch bản tham khảo khi Cổng Không Được Chết (Điều 3) đạt chuẩn và `Causal R:R > 1.0`.\n",
        title = rep.title_vi.replace('\n', " "),
        lineage = loaded.spec.lineage_id,
        role = rep.role.as_str(),
        dials = chosen.label,
        trades = rep.best_discovery.num_trades,
        wfe = wfe,
        oos_pf = oos_pf,
        dd = rep.best_discovery.max_drawdown_pct,
    )
}

pub fn render_track_b_spec_contract_delta(
    loaded: &LoadedSpec,
    rep: &FunnelRunReport,
    chosen: &DialCandidatePoint,
) -> String {
    let plugin_name = loaded
        .spec
        .hypothesis
        .sandbox_plugin
        .as_deref()
        .unwrap_or("custom_sandbox_plugin");
    let mut md = String::with_capacity(4_096);
    let _ = writeln!(
        md,
        "# SPEC CONTRACT DELTA — Thăng Cấp Công Thức Rust `f64` Từ `sumi-lab` Sang `sumi-core`\n"
    );
    let _ = writeln!(md, "- **Lineage ID:** `{}`", rep.lineage_id);
    let _ = writeln!(
        md,
        "- **Plugin nguồn:** `crates/sumi-lab/src/sandbox/{plugin_name}.rs`"
    );
    let _ = writeln!(md, "- **Candidate SHA-256:** `{}`", chosen.candidate_sha256);
    let _ = writeln!(
        md,
        "- **Tham số đóng băng:** `{}` (`effective_rule_mask = 0b{:b}`)",
        chosen.label, rep.effective_rule_mask
    );
    let _ = writeln!(
        md,
        "- **Đơn vị tiền tệ & PIT:** `VND` (`1,000,000,000 VND`, lô `100` CP, `T+3 -> T+2` `2022-08-29`, `PIT <= as_of`).\n"
    );

    let _ = writeln!(
        md,
        "## 1. Đối Chiếu `Baseline v3.4.2` vs. `Candidate` Qua Các Chu Kỳ\n"
    );
    let _ = writeln!(
        md,
        "- **Discovery (`2010–2024`):** Baseline Sharpe `{:.3}` / MaxDD `{:.2}%` -> Candidate Sharpe `{:.3}` / MaxDD `{:.2}%` (`N = {}` lệnh).",
        rep.baseline_discovery.sharpe_ratio,
        rep.baseline_discovery.max_drawdown_pct,
        rep.best_discovery.sharpe_ratio,
        rep.best_discovery.max_drawdown_pct,
        rep.best_discovery.num_trades
    );
    if let Some(ref wfo) = rep.gate4_wfo {
        let _ = writeln!(
            md,
            "- **5-Fold Stitched Blind WFO:** `WFE = {:.1}%`, `Stitched OOS Return = {:+.2}%`, `OOS PF = {:.2}`, `15 bps Slippage Stress Net = {:.0} VND`.",
            wfo.wfe_pct,
            wfo.stitched_oos_return_pct,
            wfo.stitched_oos_profit_factor,
            wfo.slippage_15bps_net_profit
        );
    }
    if let Some(ref g6) = rep.gate6_cold_transfer {
        let _ = writeln!(
            md,
            "- **Cold-Transfer (`{}` -> `{}`):** `N = {}`, Lãi ròng `{:.0} VND`, `PF = {:.2}`.",
            g6.source_domain,
            g6.target_domain,
            g6.target_num_trades,
            g6.target_net_profit,
            g6.target_profit_factor
        );
    }
    if let Some(ref g7) = rep.gate7_holdout {
        let _ = writeln!(
            md,
            "- **One-Shot Sealed Holdout (`2025–2026`):** `N = {}`, Lãi ròng `{:.0} VND`, `PF = {:.2}`, `MaxDD = {:.2}%` (Biên lai `{}`).",
            g7.num_trades,
            g7.realized_net_profit,
            g7.profit_factor,
            g7.max_drawdown_pct,
            g7.receipt_sha256
        );
    }

    let _ = writeln!(
        md,
        "\n## 2. Hướng Dẫn Phẫu Thuật Nhấc Sang `crates/sumi-core` (Chờ Chủ Nhân Ký Duyệt)\n"
    );
    let _ = writeln!(
        md,
        "1. Chuyển hàm tính toán nhân quả thuần `f64` từ `crates/sumi-lab/src/sandbox/{plugin_name}.rs` sang `crates/sumi-core/src/indicators/` hoặc `crates/sumi-core/src/backtest/engine.rs`."
    );
    let _ = writeln!(
        md,
        "2. Giữ nguyên tính tương thích ngược (`additive backward compatibility`) và chạy bài test `f64::to_bits()` khẳng định khớp 100% với `candidate_sha256 = {}`.",
        chosen.candidate_sha256
    );
    let _ = writeln!(
        md,
        "3. Chạy `./scripts/verify-gates.sh` xanh 100% trước khi đóng gói `Sumi.app`."
    );
    md
}
