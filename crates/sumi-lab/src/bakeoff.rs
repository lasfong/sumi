use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use sumi_core::indicators::{
    QmvStarMomentum, compute_bollinger_slices, compute_cci, compute_macd_slices,
    compute_qmv_blackbox_v2, compute_rsi_slices, compute_sma_slices,
};
use sumi_core::scanner::QmvMoneyTier;
use sumi_data::Interval;

use crate::ablation::{Gate2AblationReport, TradeLevelMetrics, run_rule_by_rule_ablation};
use crate::bundle::write_experiment_bundle;
use crate::error::{LabError, LabResult};
use crate::funnel::{
    CrisisSliceScore, PitScopeFilter, PreparedEquityUniverse, WfoFoldRow,
    run_seven_gate_discovery_funnel_with_preloaded,
};
use crate::ledger::{LedgerEventKind, NewLedgerEvent, ResearchLedger, resolve_lab_home};
use crate::load_spec_with_registry;
use crate::sandbox::{SandboxRegistry, full_rule_mask_for_plugin};
use crate::spec::{ExitHarnessMode, ExperimentRole, UniverseTrack};
use crate::vault::{
    LabDataVault, SEALED_EQUITY_HOLDOUT_START_MS, parse_ymd_end_inclusive_ms, parse_ymd_start_ms,
    resolve_market_db_path,
};

#[derive(Debug, Clone)]
pub struct BakeoffConfig {
    pub spec_paths: Vec<PathBuf>,
    pub db_override: Option<PathBuf>,
    pub lab_dir_override: Option<PathBuf>,
    pub threads_override: Option<usize>,
    pub run_overlap_audit: bool,
    pub run_ablation: bool,
    pub discovery_window: [String; 2],
    pub out_json: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NeutralBenchmarkRow {
    pub benchmark_id: String,
    pub label_vi: String,
    pub pit_scope: String,
    pub uses_vnindex_sma50_gate: bool,
    pub total_return_pct: f64,
    pub cagr_pct: f64,
    pub sharpe_ratio: f64,
    pub calmar_ratio: f64,
    pub max_drawdown_pct: f64,
    pub profit_factor: f64,
    pub win_rate_pct: f64,
    pub num_trades: usize,
    pub total_fees_and_tax: f64,
    pub cost_to_gross_edge_ratio: f64,
    pub trade_level: TradeLevelMetrics,
    pub stitched_5fold_oos_return_pct: f64,
    pub stitched_5fold_oos_cagr_pct: f64,
    pub stitched_5fold_oos_max_dd_pct: f64,
    pub positive_oos_folds: usize,
    pub crisis_2011_2012_return_pct: f64,
    pub crisis_2011_2012_max_dd_pct: f64,
    pub crisis_2022_return_pct: f64,
    pub crisis_2022_max_dd_pct: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContinuousCorrelationPair {
    pub proxy_bb_metric: String,
    pub classical_metric: String,
    pub sample_bars: usize,
    pub pearson_r: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiscreteSignalOverlapRow {
    pub proxy_bb_signal: String,
    pub classical_signal: String,
    pub proxy_bb_count: usize,
    pub classical_count: usize,
    pub same_bar_intersection: usize,
    pub same_bar_jaccard_pct: f64,
    pub window_3bar_intersection: usize,
    pub window_3bar_jaccard_pct: f64,
    pub p_classical_given_bb_same_bar_pct: f64,
    pub p_classical_given_bb_3bar_pct: f64,
    pub p_bb_given_classical_3bar_pct: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProxyBbOverlapAuditReport {
    pub window: [String; 2],
    pub total_symbols_evaluated: usize,
    pub total_pit_dt12_symbol_days: usize,
    pub continuous_correlations: Vec<ContinuousCorrelationPair>,
    pub discrete_signal_overlaps: Vec<DiscreteSignalOverlapRow>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BakeoffSpecResultRow {
    pub lineage_id: String,
    pub family_slug: String,
    pub title_vi: String,
    pub role: ExperimentRole,
    pub exit_mode: ExitHarnessMode,
    pub baseline_preset: String,
    pub sandbox_plugin: Option<String>,
    pub pit_tier_scope: String,
    pub batch_trials: usize,
    pub cumulative_family_trials: usize,
    pub chosen_candidate_label: String,
    pub candidate_sha256: String,
    pub effective_rule_mask: u64,
    pub passed_pre_holdout: bool,
    pub failed_gate: Option<u8>,
    pub failure_reason_vi: Option<String>,
    // (B) 1B VND 8-Slot Portfolio Metrics (Discovery 2010-2024)
    pub portfolio_num_trades: usize,
    pub slot_rejected_trades: usize,
    pub avg_active_slots: f64,
    pub max_active_slots: usize,
    pub realized_net_profit: f64,
    pub total_return_pct: f64,
    pub cagr_pct: f64,
    pub sharpe_ratio: f64,
    pub calmar_ratio: f64,
    pub max_drawdown_pct: f64,
    pub profit_factor: f64,
    pub portfolio_win_rate_pct: f64,
    pub cost_to_gross_edge_ratio: f64,
    pub dt1_net_profit: f64,
    pub dt2_net_profit: f64,
    // (A) Pure Signal Trade-Level Metrics
    pub trade_level: TradeLevelMetrics,
    // Neutral Baseline Reference Delta
    pub baseline_cagr_pct: f64,
    pub baseline_sharpe: f64,
    pub baseline_max_dd_pct: f64,
    pub delta_sharpe_vs_baseline: f64,
    pub delta_cagr_vs_baseline_pct: f64,
    // Gate 3 Plateau
    pub plateau_profitable_neighbor_pct: Option<f64>,
    pub plateau_median_neighbor_sharpe: Option<f64>,
    pub plateau_passed: Option<bool>,
    // Gate 4 5-Fold Blind WFO & Crisis Resilience
    pub wfo_positive_oos_folds: usize,
    pub wfo_total_folds: usize,
    pub stitched_oos_return_pct: Option<f64>,
    pub stitched_oos_cagr_pct: Option<f64>,
    pub stitched_oos_sharpe: Option<f64>,
    pub stitched_oos_max_dd_pct: Option<f64>,
    pub stitched_oos_profit_factor: Option<f64>,
    pub stitched_oos_trades: Option<usize>,
    pub wfe_pct: Option<f64>,
    pub slippage_15bps_return_pct: Option<f64>,
    pub wfo_folds: Vec<WfoFoldRow>,
    pub crisis_scores: Vec<CrisisSliceScore>,
    pub crisis_2011_2012_return_pct: Option<f64>,
    pub crisis_2011_2012_max_dd_pct: Option<f64>,
    pub crisis_2022_return_pct: Option<f64>,
    pub crisis_2022_max_dd_pct: Option<f64>,
    // Gate 5 DSR & Bootstrap
    pub dsr_prob_pct: Option<f64>,
    pub dsr_passed: Option<bool>,
    pub bootstrap_p95_max_dd_pct: Option<f64>,
    pub bootstrap_prob_ruin_35dd_pct: Option<f64>,
    // Gate 6 Cold-Transfer DT1 -> DT2
    pub cold_dt1_net_profit: Option<f64>,
    pub cold_dt1_profit_factor: Option<f64>,
    pub cold_dt2_num_trades: Option<usize>,
    pub cold_dt2_net_profit: Option<f64>,
    pub cold_dt2_return_pct: Option<f64>,
    pub cold_dt2_profit_factor: Option<f64>,
    pub cold_dt2_max_dd_pct: Option<f64>,
    pub cold_transfer_passed: Option<bool>,
    // Gate 2 Ablation (when applicable)
    pub ablation: Option<Gate2AblationReport>,
    pub draft_dir: String,
    pub elapsed_ms: u128,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BakeoffSuiteReport {
    pub db_path: String,
    pub dataset_sha256: String,
    pub discovery_window: [String; 2],
    pub holdout_sealed_from_ms: i64,
    pub total_symbols_in_pit_universe: usize,
    pub elapsed_ms: u128,
    pub neutral_benchmarks: Vec<NeutralBenchmarkRow>,
    pub spec_results: Vec<BakeoffSpecResultRow>,
    pub overlap_audit: Option<ProxyBbOverlapAuditReport>,
}

const CANONICAL_5FOLD_OOS_WINDOWS: [(&str, &str); 5] = [
    ("2015-01-01", "2016-12-31"),
    ("2017-01-01", "2018-12-31"),
    ("2019-01-01", "2020-12-31"),
    ("2021-01-01", "2022-12-31"),
    ("2023-01-01", "2024-12-31"),
];

pub fn collect_spec_paths_from_dir(dir: &Path) -> LabResult<Vec<PathBuf>> {
    let mut out = Vec::new();
    if !dir.exists() {
        return Err(LabError::InvalidSpec(format!(
            "spec directory `{}` does not exist",
            dir.display()
        )));
    }
    collect_toml_recursive(dir, &mut out)?;
    out.sort();
    out.dedup();
    Ok(out)
}

fn collect_toml_recursive(dir: &Path, out: &mut Vec<PathBuf>) -> LabResult<()> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|x| x.path()))
        .collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            collect_toml_recursive(&p, out)?;
        } else if p.extension().and_then(|s| s.to_str()) == Some("toml") {
            out.push(p);
        }
    }
    Ok(())
}

/// Executes a peer-to-peer multi-spec Discovery Bakeoff (`2010–2024`, `0-byte` SQLite mutation, `0` Holdout reads).
pub fn cmd_bakeoff(
    cfg: &BakeoffConfig,
    registry: &SandboxRegistry,
) -> LabResult<BakeoffSuiteReport> {
    let t0 = Instant::now();
    if let Some(n_threads) = cfg.threads_override
        && n_threads > 0
    {
        let _ = rayon::ThreadPoolBuilder::new()
            .num_threads(n_threads)
            .build_global();
    }

    let db_path = resolve_market_db_path(cfg.db_override.as_deref());
    let lab_dir = resolve_lab_home(cfg.lab_dir_override.as_deref());
    let mut ledger = ResearchLedger::open(&lab_dir)?;

    let vault = LabDataVault::open_cash_discovery(&db_path, Some(SEALED_EQUITY_HOLDOUT_START_MS))?;
    let ds = vault.load_vn_cash_dataset(Interval::D1)?;
    let uni = PreparedEquityUniverse::build(ds, Interval::D1, true);

    let disc_start_sec = parse_ymd_start_ms(&cfg.discovery_window[0])?.div_euclid(1_000);
    let disc_end_sec = parse_ymd_end_inclusive_ms(&cfg.discovery_window[1])?
        .min(vault.holdout_start_ms() - 1)
        .div_euclid(1_000);

    let neutral_benchmarks = evaluate_neutral_benchmarks(&uni, disc_start_sec, disc_end_sec)?;

    let mut spec_results = Vec::with_capacity(cfg.spec_paths.len());
    for spec_path in &cfg.spec_paths {
        let loaded = load_spec_with_registry(spec_path, registry)?;
        if loaded.spec.universe.track != UniverseTrack::VnCashEquities {
            return Err(LabError::InvalidSpec(format!(
                "`sumi-lab bakeoff` requires `vn_cash_equities` track (got {:?} in `{}`)",
                loaded.spec.universe.track,
                spec_path.display()
            )));
        }
        if let Some(ref pid) = loaded.spec.hypothesis.sandbox_plugin
            && registry.get(pid.trim()).is_none()
        {
            return Err(LabError::UnknownSandboxPlugin(pid.clone()));
        }

        let prior_trials = ledger.cumulative_trials_for_family(&loaded.spec.family_slug);
        let batch_trials = loaded.effective_batch_trials();

        if let Some(existing) = ledger.find_registration(&loaded.spec.lineage_id) {
            if existing.payload.spec_sha256 != loaded.spec_sha256 {
                return Err(LabError::SpecSha256Mismatch {
                    lineage_id: loaded.spec.lineage_id.clone(),
                    registered_sha256: existing.payload.spec_sha256.clone(),
                    current_sha256: loaded.spec_sha256.clone(),
                });
            }
        } else {
            ledger.append_and_fsync(NewLedgerEvent {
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
                    "Tiền đăng ký bakeoff `{}` ({} biến thể, {} phép thử trước của họ `{}`).",
                    loaded.spec.title_vi, batch_trials, prior_trials, loaded.spec.family_slug
                ),
                metrics_summary: None,
            })?;
        }

        let prior_for_run = ledger.cumulative_trials_for_family(&loaded.spec.family_slug);
        let mut report = run_seven_gate_discovery_funnel_with_preloaded(
            &vault,
            Some(&uni),
            &loaded,
            registry,
            prior_for_run,
            true,
            cfg.threads_override,
            true,
        )?;

        // Ensure rule-by-rule ablation is computed if requested (`--with-ablation`) and not yet present
        if cfg.run_ablation
            && report.gate2_ablation.is_none()
            && let Some(abl) = compute_optional_ablation(&uni, &loaded, registry, &report)?
        {
            report.gate2_ablation = Some(abl);
        }

        let cand_opt = report.best_candidate.clone();
        let cand_sha = cand_opt
            .as_ref()
            .map(|c| c.candidate_sha256.clone())
            .unwrap_or_default();
        let cand_lbl = cand_opt
            .as_ref()
            .map(|c| c.label.clone())
            .unwrap_or_else(|| "default".to_owned());

        let (ev_kind, status_str, postmortem) = if report.passed_pre_holdout {
            (
                LedgerEventKind::PassedPreHoldout,
                "passed_pre_holdout".to_owned(),
                format!(
                    "Bakeoff vượt qua Tầng 0..6 trên Discovery (N={}, Sharpe={:.2}, MaxDD={:.1}%, M_total={}). Holdout 2025–2026 giữ nguyên niêm phong.",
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
                    .unwrap_or_else(|| "Bị bác bỏ trong đấu trường bakeoff.".to_owned()),
            )
        };

        let metrics_json = serde_json::json!({
            "num_trades": report.best_discovery.num_trades,
            "signal_trades": report.best_discovery.trade_level.num_signal_trades,
            "slot_rejected_trades": report.best_discovery.slot_rejected_trades,
            "cagr_pct": report.best_discovery.cagr_pct,
            "sharpe_ratio": report.best_discovery.sharpe_ratio,
            "max_drawdown_pct": report.best_discovery.max_drawdown_pct,
            "profit_factor": report.best_discovery.profit_factor,
            "cost_to_gross_edge_ratio": report.best_discovery.cost_to_gross_edge_ratio,
            "elapsed_ms": report.elapsed_ms,
        });

        ledger.append_and_fsync(NewLedgerEvent {
            event_kind: ev_kind,
            lineage_id: loaded.spec.lineage_id.clone(),
            family_slug: loaded.spec.family_slug.clone(),
            spec_sha256: loaded.spec_sha256.clone(),
            dataset_sha256: Some(report.dataset_sha256.clone()),
            candidate_sha256: (!cand_sha.is_empty()).then_some(cand_sha.clone()),
            batch_trials: report.batch_trials,
            status: status_str,
            failed_gate: report.failed_gate,
            contaminated_holdout: false,
            fox_postmortem_note: postmortem,
            metrics_summary: Some(metrics_json),
        })?;

        let draft_dir = lab_dir.join("runs").join(&loaded.spec.lineage_id);
        write_experiment_bundle(&draft_dir, &loaded, &report, false, false, None)?;

        let best = &report.best_discovery;
        let base = &report.baseline_discovery;
        let g3 = report.gate3_plateau.as_ref();
        let g4 = report.gate4_wfo.as_ref();
        let g5_dsr = report.gate5_dsr.as_ref();
        let g5_bs = report.gate5_bootstrap.as_ref();
        let g6 = report.gate6_cold_transfer.as_ref();

        let (wfo_pos, wfo_tot, wfo_folds, crisis_scores) = if let Some(w) = g4 {
            let pos = w.folds.iter().filter(|f| f.oos_return_pct > 0.0).count();
            (pos, w.folds.len(), w.folds.clone(), w.crisis_scores.clone())
        } else {
            (0, 0, Vec::new(), Vec::new())
        };
        let c_2011 = crisis_scores
            .iter()
            .find(|c| c.window[0].starts_with("2011"));
        let c_2011_ret = c_2011.map(|c| c.total_return_pct);
        let c_2011_dd = c_2011.map(|c| c.max_drawdown_pct);
        let c_2022 = crisis_scores
            .iter()
            .find(|c| c.window[0].starts_with("2022"));
        let c_2022_ret = c_2022.map(|c| c.total_return_pct);
        let c_2022_dd = c_2022.map(|c| c.max_drawdown_pct);

        spec_results.push(BakeoffSpecResultRow {
            lineage_id: loaded.spec.lineage_id.clone(),
            family_slug: loaded.spec.family_slug.clone(),
            title_vi: loaded.spec.title_vi.clone(),
            role: loaded.spec.role,
            exit_mode: loaded.spec.hypothesis.exit_mode,
            baseline_preset: loaded.spec.hypothesis.baseline_preset.clone(),
            sandbox_plugin: loaded.spec.hypothesis.sandbox_plugin.clone(),
            pit_tier_scope: loaded.spec.universe.pit_tier_scope.clone(),
            batch_trials: report.batch_trials,
            cumulative_family_trials: report.cumulative_family_trials,
            chosen_candidate_label: cand_lbl,
            candidate_sha256: cand_sha,
            effective_rule_mask: report.effective_rule_mask,
            passed_pre_holdout: report.passed_pre_holdout,
            failed_gate: report.failed_gate,
            failure_reason_vi: report.failure_reason_vi.clone(),
            portfolio_num_trades: best.num_trades,
            slot_rejected_trades: best.slot_rejected_trades,
            avg_active_slots: best.avg_active_slots,
            max_active_slots: best.max_active_slots,
            realized_net_profit: best.realized_net_profit,
            total_return_pct: best.total_return_pct,
            cagr_pct: best.cagr_pct,
            sharpe_ratio: best.sharpe_ratio,
            calmar_ratio: best.calmar_ratio,
            max_drawdown_pct: best.max_drawdown_pct,
            profit_factor: best.profit_factor,
            portfolio_win_rate_pct: best.win_rate_pct,
            cost_to_gross_edge_ratio: best.cost_to_gross_edge_ratio,
            dt1_net_profit: best.dt1_net_profit,
            dt2_net_profit: best.dt2_net_profit,
            trade_level: best.trade_level.clone(),
            baseline_cagr_pct: base.cagr_pct,
            baseline_sharpe: base.sharpe_ratio,
            baseline_max_dd_pct: base.max_drawdown_pct,
            delta_sharpe_vs_baseline: best.sharpe_ratio - base.sharpe_ratio,
            delta_cagr_vs_baseline_pct: best.cagr_pct - base.cagr_pct,
            plateau_profitable_neighbor_pct: g3.map(|p| p.profitable_neighbor_ratio * 100.0),
            plateau_median_neighbor_sharpe: g3.map(|p| p.median_neighbor_sharpe),
            plateau_passed: g3.map(|p| p.passed),
            wfo_positive_oos_folds: wfo_pos,
            wfo_total_folds: wfo_tot,
            stitched_oos_return_pct: g4.map(|w| w.stitched_oos_return_pct),
            stitched_oos_cagr_pct: g4.map(|w| w.stitched_oos_cagr_pct),
            stitched_oos_sharpe: g4.map(|w| w.stitched_oos_sharpe),
            stitched_oos_max_dd_pct: g4.map(|w| w.stitched_oos_max_dd_pct),
            stitched_oos_profit_factor: g4.map(|w| w.stitched_oos_profit_factor),
            stitched_oos_trades: g4.map(|w| w.stitched_oos_trades),
            wfe_pct: g4.map(|w| w.wfe_pct),
            slippage_15bps_return_pct: g4.map(|w| w.slippage_15bps_return_pct),
            wfo_folds,
            crisis_scores,
            crisis_2011_2012_return_pct: c_2011_ret,
            crisis_2011_2012_max_dd_pct: c_2011_dd,
            crisis_2022_return_pct: c_2022_ret,
            crisis_2022_max_dd_pct: c_2022_dd,
            dsr_prob_pct: g5_dsr.map(|d| d.dsr_prob_pct),
            dsr_passed: g5_dsr.map(|d| d.passed),
            bootstrap_p95_max_dd_pct: g5_bs.map(|b| b.p95_max_dd_pct),
            bootstrap_prob_ruin_35dd_pct: g5_bs.map(|b| b.prob_ruin_35dd_pct),
            cold_dt1_net_profit: g6.map(|c| c.source_net_profit),
            cold_dt1_profit_factor: g6.map(|c| c.source_profit_factor),
            cold_dt2_num_trades: g6.map(|c| c.target_num_trades),
            cold_dt2_net_profit: g6.map(|c| c.target_net_profit),
            cold_dt2_return_pct: g6.map(|c| c.target_return_pct),
            cold_dt2_profit_factor: g6.map(|c| c.target_profit_factor),
            cold_dt2_max_dd_pct: g6.map(|c| c.target_max_dd_pct),
            cold_transfer_passed: g6.map(|c| c.passed),
            ablation: report.gate2_ablation,
            draft_dir: draft_dir.display().to_string(),
            elapsed_ms: report.elapsed_ms,
        });
    }

    let overlap_audit = if cfg.run_overlap_audit {
        Some(compute_proxy_bb_overlap_audit(
            &uni,
            &cfg.discovery_window,
            disc_start_sec,
            disc_end_sec,
        ))
    } else {
        None
    };

    let suite = BakeoffSuiteReport {
        db_path: db_path.display().to_string(),
        dataset_sha256: uni.dataset_sha256.clone(),
        discovery_window: cfg.discovery_window.clone(),
        holdout_sealed_from_ms: uni.holdout_start_ms,
        total_symbols_in_pit_universe: uni.symbols.len(),
        elapsed_ms: t0.elapsed().as_millis(),
        neutral_benchmarks,
        spec_results,
        overlap_audit,
    };

    if let Some(ref out_path) = cfg.out_json {
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(out_path, serde_json::to_string_pretty(&suite)?)?;
    }

    Ok(suite)
}

fn compute_optional_ablation(
    uni: &PreparedEquityUniverse,
    loaded: &crate::spec::LoadedSpec,
    registry: &SandboxRegistry,
    report: &crate::funnel::FunnelRunReport,
) -> LabResult<Option<Gate2AblationReport>> {
    let plugin_arc = match loaded.spec.hypothesis.sandbox_plugin.as_deref() {
        Some(pid) if !pid.trim().is_empty() => registry.get(pid.trim()),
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
    if rule_names.is_empty() {
        return Ok(None);
    }
    let full_mask = if let Some(ref pl) = plugin_arc {
        full_rule_mask_for_plugin(pl.as_ref())
    } else {
        (1_u64 << rule_names.len().min(62)) - 1
    };
    let candidates = loaded.expand_candidates(full_mask);
    let rep_cand = report
        .best_candidate
        .clone()
        .unwrap_or_else(|| candidates[0].clone());
    let disc_start_sec =
        parse_ymd_start_ms(&loaded.spec.universe.discovery_wfo_window[0])?.div_euclid(1_000);
    let disc_end_sec = parse_ymd_end_inclusive_ms(&loaded.spec.universe.discovery_wfo_window[1])?
        .min(uni.holdout_start_ms - 1)
        .div_euclid(1_000);
    let scope = PitScopeFilter::from_spec_str(&loaded.spec.universe.pit_tier_scope);
    let require_edge = loaded.spec.role == ExperimentRole::RuleOrKt01Filter;

    let abl = run_rule_by_rule_ablation(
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
                loaded,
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
    );
    Ok(Some(abl))
}

fn evaluate_neutral_benchmarks(
    uni: &PreparedEquityUniverse,
    disc_start_sec: i64,
    disc_end_sec: i64,
) -> LabResult<Vec<NeutralBenchmarkRow>> {
    let c11_s = parse_ymd_start_ms("2011-01-01")?.div_euclid(1_000);
    let c11_e = parse_ymd_end_inclusive_ms("2012-12-31")?.div_euclid(1_000);
    let c22_s = parse_ymd_start_ms("2022-01-01")?.div_euclid(1_000);
    let c22_e = parse_ymd_end_inclusive_ms("2022-12-31")?.div_euclid(1_000);

    type NeutralBenchKind = Option<(PitScopeFilter, bool, &'static str)>;
    let defs: [(&str, &str, NeutralBenchKind); 5] = [
        (
            "VNINDEX_BUY_HOLD",
            "Buy & Hold VNINDEX (Thụ động toàn kỳ, trừ phí/thuế VN)",
            None,
        ),
        (
            "B0_EW_PIT_DT1_NO_GATE",
            "B0a: Equal-Weight PIT DT1 (Tái cân bằng hàng quý, KHÔNG cổng VNINDEX)",
            Some((PitScopeFilter::Dt1Only, false, "dt1_only")),
        ),
        (
            "B0_EW_PIT_DT1_VNI_SMA50",
            "B0b: Equal-Weight PIT DT1 + Cổng thị trường VNINDEX >= SMA50",
            Some((PitScopeFilter::Dt1Only, true, "dt1_only")),
        ),
        (
            "B0_EW_PIT_DT12_NO_GATE",
            "B0c: Equal-Weight PIT DT1+DT2 (Tái cân bằng hàng quý, KHÔNG cổng VNINDEX)",
            Some((PitScopeFilter::Dt1AndDt2, false, "dt1_dt2")),
        ),
        (
            "B0_EW_PIT_DT12_VNI_SMA50",
            "B0d: Equal-Weight PIT DT1+DT2 + Cổng thị trường VNINDEX >= SMA50",
            Some((PitScopeFilter::Dt1AndDt2, true, "dt1_dt2")),
        ),
    ];

    let mut rows = Vec::with_capacity(defs.len());
    for (id, label, kind) in defs {
        let eval_slice = |s: i64, e: i64| match kind {
            None => uni.evaluate_vnindex_buy_and_hold(s, e, 5.0),
            Some((scope, gate, _)) => {
                uni.evaluate_equal_weight_pit_benchmark(s, e, scope, gate, 5.0)
            }
        };
        let full = eval_slice(disc_start_sec, disc_end_sec);
        let c11 = eval_slice(c11_s, c11_e);
        let c22 = eval_slice(c22_s, c22_e);

        let mut stitched_mult = 1.0_f64;
        let mut stitched_peak = 1.0_f64;
        let mut stitched_max_dd = 0.0_f64;
        let mut pos_folds = 0_usize;
        let mut total_oos_years = 0.0_f64;

        for (fs, fe) in CANONICAL_5FOLD_OOS_WINDOWS {
            let ws = parse_ymd_start_ms(fs)?.div_euclid(1_000);
            let we = parse_ymd_end_inclusive_ms(fe)?.div_euclid(1_000);
            if we <= disc_start_sec || ws >= disc_end_sec {
                continue;
            }
            let f_eval = eval_slice(ws.max(disc_start_sec), we.min(disc_end_sec));
            if f_eval.total_return_pct > 0.0 {
                pos_folds += 1;
            }
            if !f_eval.equity_curve.is_empty() {
                let base_eq = 1_000_000_000.0_f64;
                for pt in &f_eval.equity_curve {
                    let norm = stitched_mult * (pt.equity / base_eq).max(1.0e-6);
                    stitched_peak = stitched_peak.max(norm);
                    let dd = ((stitched_peak - norm) / stitched_peak) * 100.0;
                    stitched_max_dd = stitched_max_dd.max(dd);
                }
            } else {
                stitched_max_dd = stitched_max_dd.max(f_eval.max_drawdown_pct);
            }
            stitched_mult *= (1.0 + f_eval.total_return_pct / 100.0).max(1.0e-6);
            total_oos_years +=
                ((we.min(disc_end_sec) - ws.max(disc_start_sec)) as f64) / (365.25 * 86_400.0);
        }
        let stitched_ret_pct = (stitched_mult - 1.0) * 100.0;
        let stitched_cagr_pct = if total_oos_years > 0.25 {
            (stitched_mult.powf(1.0 / total_oos_years) - 1.0) * 100.0
        } else {
            0.0
        };

        rows.push(NeutralBenchmarkRow {
            benchmark_id: id.to_owned(),
            label_vi: label.to_owned(),
            pit_scope: kind.map_or("vnindex", |(_, _, s)| s).to_owned(),
            uses_vnindex_sma50_gate: kind.is_some_and(|(_, g, _)| g),
            total_return_pct: full.total_return_pct,
            cagr_pct: full.cagr_pct,
            sharpe_ratio: full.sharpe_ratio,
            calmar_ratio: full.calmar_ratio,
            max_drawdown_pct: full.max_drawdown_pct,
            profit_factor: full.profit_factor,
            win_rate_pct: full.win_rate_pct,
            num_trades: full.num_trades,
            total_fees_and_tax: full.total_fees_and_tax,
            cost_to_gross_edge_ratio: full.cost_to_gross_edge_ratio,
            trade_level: full.trade_level,
            stitched_5fold_oos_return_pct: stitched_ret_pct,
            stitched_5fold_oos_cagr_pct: stitched_cagr_pct,
            stitched_5fold_oos_max_dd_pct: stitched_max_dd,
            positive_oos_folds: pos_folds,
            crisis_2011_2012_return_pct: c11.total_return_pct,
            crisis_2011_2012_max_dd_pct: c11.max_drawdown_pct,
            crisis_2022_return_pct: c22.total_return_pct,
            crisis_2022_max_dd_pct: c22.max_drawdown_pct,
        });
    }
    Ok(rows)
}

#[derive(Default, Clone, Copy)]
struct RunningCorr {
    n: usize,
    sum_x: f64,
    sum_y: f64,
    sum_xx: f64,
    sum_yy: f64,
    sum_xy: f64,
}

impl RunningCorr {
    #[inline]
    fn push(&mut self, x: f64, y: f64) {
        if x.is_finite() && y.is_finite() {
            self.n += 1;
            self.sum_x += x;
            self.sum_y += y;
            self.sum_xx += x * x;
            self.sum_yy += y * y;
            self.sum_xy += x * y;
        }
    }

    fn merge(&mut self, other: Self) {
        self.n += other.n;
        self.sum_x += other.sum_x;
        self.sum_y += other.sum_y;
        self.sum_xx += other.sum_xx;
        self.sum_yy += other.sum_yy;
        self.sum_xy += other.sum_xy;
    }

    fn pearson(self) -> f64 {
        if self.n < 3 {
            return 0.0;
        }
        let nf = self.n as f64;
        let cov = self.sum_xy - (self.sum_x * self.sum_y) / nf;
        let vx = self.sum_xx - (self.sum_x * self.sum_x) / nf;
        let vy = self.sum_yy - (self.sum_y * self.sum_y) / nf;
        let denom = (vx.max(0.0) * vy.max(0.0)).sqrt();
        if denom > 1.0e-12 {
            (cov / denom).clamp(-1.0, 1.0)
        } else {
            0.0
        }
    }
}

#[derive(Default, Clone, Copy)]
struct DiscretePairAcc {
    bb_cnt: usize,
    cl_cnt: usize,
    same_hit: usize,
    bb_matches_cl_3bar: usize,
    cl_matches_bb_3bar: usize,
}

impl DiscretePairAcc {
    fn merge(&mut self, o: Self) {
        self.bb_cnt += o.bb_cnt;
        self.cl_cnt += o.cl_cnt;
        self.same_hit += o.same_hit;
        self.bb_matches_cl_3bar += o.bb_matches_cl_3bar;
        self.cl_matches_bb_3bar += o.cl_matches_bb_3bar;
    }
}

#[derive(Default)]
struct PerSymbolOverlapAcc {
    active_days: usize,
    // 5 ProxyBB continuous metrics x 5 classical continuous metrics
    corrs: [[RunningCorr; 5]; 5],
    // 3 ProxyBB discrete signals x 8 classical discrete signals
    disc: [[DiscretePairAcc; 8]; 3],
}

fn compute_proxy_bb_overlap_audit(
    uni: &PreparedEquityUniverse,
    window: &[String; 2],
    disc_start_sec: i64,
    disc_end_sec: i64,
) -> ProxyBbOverlapAuditReport {
    let bb_cont_names = [
        "ProxyBB_Z50_Safe_T05",
        "ProxyBB_Z50_Safe_T20",
        "ProxyBB_DSPI",
        "ProxyBB_MPICP",
        "ProxyBB_SP_Spread",
    ];
    let cl_cont_names = [
        "RSI_14",
        "Bollinger_20_2_ZScore",
        "MACD_12_26_9_NormHistPct",
        "CCI_14",
        "RVOL_20",
    ];
    let bb_disc_names = [
        "ProxyBB_StarUpgrade_4Plus",
        "ProxyBB_Z50Safe_TurnUp",
        "ProxyBB_BullSignal",
    ];
    let cl_disc_names = [
        "RSI14_CrossUp_35",
        "RSI14_CrossUp_50",
        "MACD_Hist_CrossUp_0",
        "BB20_Z_Reclaim_Neg1",
        "BB20_Z_Break_Pos1",
        "CCI14_CrossUp_Neg100",
        "CCI14_CrossUp_Pos100",
        "Any_Classical_Osc_Entry",
    ];

    let per_sym: Vec<PerSymbolOverlapAcc> = uni
        .symbols
        .par_iter()
        .map(|sym| {
            let candles = &sym.adjusted_candles;
            let n = candles.len();
            if n < 55 {
                return PerSymbolOverlapAcc::default();
            }
            let closes: Vec<f64> = candles.iter().map(|c| c.close).collect();
            let vols: Vec<f64> = candles.iter().map(|c| c.volume).collect();
            let rsi14 = compute_rsi_slices(&closes, 14);
            let macd = compute_macd_slices(&closes, 12, 26, 9);
            let bb20 = compute_bollinger_slices(&closes, 20, 2.0);
            let cci14 = compute_cci(candles, 14);
            let vol_sma20 = compute_sma_slices(&vols, 20);
            let bb_v2 = compute_qmv_blackbox_v2(candles, 1.15);

            let mut bb_flags = vec![[false; 3]; n];
            let mut cl_flags = vec![[false; 8]; n];
            let mut elig = vec![false; n];
            let mut acc = PerSymbolOverlapAcc::default();

            for t in 50..n.min(bb_v2.bars.len()) {
                let ts = candles[t].timestamp;
                if ts < disc_start_sec || ts > disc_end_sec {
                    continue;
                }
                if !matches!(sym.pit_tiers[t], QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2) {
                    continue;
                }
                elig[t] = true;
                acc.active_days += 1;

                let cur_bb = &bb_v2.bars[t];
                let prev_bb = &bb_v2.bars[t - 1];
                let c = &candles[t];

                let bb_z_val = match (bb20.middle[t], bb20.upper[t]) {
                    (Some(mid), Some(up)) if (up - mid).abs() > 1.0e-9 => {
                        let std1 = (up - mid) / 2.0;
                        Some((c.close - mid) / std1)
                    }
                    _ => None,
                };
                let prev_bb_z = match (bb20.middle[t - 1], bb20.upper[t - 1]) {
                    (Some(mid), Some(up)) if (up - mid).abs() > 1.0e-9 => {
                        let std1 = (up - mid) / 2.0;
                        Some((candles[t - 1].close - mid) / std1)
                    }
                    _ => None,
                };
                let norm_hist = macd
                    .histogram
                    .get(t)
                    .copied()
                    .flatten()
                    .map(|h| (h / c.close.max(1.0)) * 100.0);
                let rvol = vol_sma20
                    .get(t)
                    .copied()
                    .flatten()
                    .filter(|&v| v > 1.0e-6)
                    .map(|v| c.volume / v);

                let bb_vals = [
                    cur_bb.z50_safe_t05,
                    cur_bb.z50_safe_t20,
                    cur_bb.dspi,
                    cur_bb.mpicp,
                    cur_bb.sp_spread,
                ];
                let cl_vals = [rsi14[t], bb_z_val, norm_hist, cci14[t], rvol];

                for (bi, &bv) in bb_vals.iter().enumerate() {
                    for (ci, cv_opt) in cl_vals.iter().enumerate() {
                        if let Some(cv) = *cv_opt {
                            acc.corrs[bi][ci].push(bv, cv);
                        }
                    }
                }

                // Discrete ProxyBB v2 signals
                bb_flags[t][0] = prev_bb.stars < 4
                    && cur_bb.stars >= 4
                    && cur_bb.star_momentum != QmvStarMomentum::KemHon;
                bb_flags[t][1] = cur_bb.uon_len_t_plus
                    || (prev_bb.z50_safe_t05 <= 30.0
                        && cur_bb.z50_safe_t05 > prev_bb.z50_safe_t05 + 2.5
                        && cur_bb.z50_safe_t20 >= 30.0);
                bb_flags[t][2] =
                    cur_bb.bull_signal.is_some() && cur_bb.stars >= 3 && c.close >= c.open;

                // Discrete Classical signals
                let r_prev = rsi14[t - 1];
                let r_cur = rsi14[t];
                cl_flags[t][0] =
                    matches!((r_prev, r_cur), (Some(rp), Some(rc)) if rp <= 35.0 && rc > 35.0);
                cl_flags[t][1] =
                    matches!((r_prev, r_cur), (Some(rp), Some(rc)) if rp < 50.0 && rc >= 50.0);
                let h_prev = macd.histogram.get(t - 1).copied().flatten();
                let h_cur = macd.histogram.get(t).copied().flatten();
                cl_flags[t][2] =
                    matches!((h_prev, h_cur), (Some(hp), Some(hc)) if hp <= 0.0 && hc > 0.0);
                cl_flags[t][3] = matches!(
                    (prev_bb_z, bb_z_val),
                    (Some(zp), Some(zc)) if zp <= -1.0 && zc > -1.0
                );
                cl_flags[t][4] = matches!(
                    (prev_bb_z, bb_z_val),
                    (Some(zp), Some(zc)) if zp < 1.0 && zc >= 1.0
                );
                let c_prev = cci14[t - 1];
                let c_cur = cci14[t];
                cl_flags[t][5] =
                    matches!((c_prev, c_cur), (Some(cp), Some(cc)) if cp <= -100.0 && cc > -100.0);
                cl_flags[t][6] =
                    matches!((c_prev, c_cur), (Some(cp), Some(cc)) if cp < 100.0 && cc >= 100.0);
                cl_flags[t][7] = cl_flags[t][0..7].iter().any(|&f| f);
            }

            // Second causal pass `[t-2 ..= t]` for 3-bar causal co-occurrence window
            for t in 50..n {
                if !elig[t] {
                    continue;
                }
                let lo = t.saturating_sub(2).max(50);
                for (bi, &b_now) in bb_flags[t].iter().enumerate() {
                    let b_recent = (lo..=t).any(|k| elig[k] && bb_flags[k][bi]);
                    for (ci, &c_now) in cl_flags[t].iter().enumerate() {
                        let c_recent = (lo..=t).any(|k| elig[k] && cl_flags[k][ci]);
                        let cell = &mut acc.disc[bi][ci];
                        if b_now {
                            cell.bb_cnt += 1;
                            if c_now {
                                cell.same_hit += 1;
                            }
                            if c_recent {
                                cell.bb_matches_cl_3bar += 1;
                            }
                        }
                        if c_now {
                            cell.cl_cnt += 1;
                            if b_recent {
                                cell.cl_matches_bb_3bar += 1;
                            }
                        }
                    }
                }
            }
            acc
        })
        .collect();

    let mut total_syms = 0_usize;
    let mut total_days = 0_usize;
    let mut merged = PerSymbolOverlapAcc::default();
    for s in per_sym {
        if s.active_days > 0 {
            total_syms += 1;
            total_days += s.active_days;
            for bi in 0..5 {
                for ci in 0..5 {
                    merged.corrs[bi][ci].merge(s.corrs[bi][ci]);
                }
            }
            for bi in 0..3 {
                for ci in 0..8 {
                    merged.disc[bi][ci].merge(s.disc[bi][ci]);
                }
            }
        }
    }

    let mut continuous_correlations = Vec::with_capacity(25);
    for (bi, b_name) in bb_cont_names.iter().enumerate() {
        for (ci, c_name) in cl_cont_names.iter().enumerate() {
            let rc = merged.corrs[bi][ci];
            continuous_correlations.push(ContinuousCorrelationPair {
                proxy_bb_metric: (*b_name).to_owned(),
                classical_metric: (*c_name).to_owned(),
                sample_bars: rc.n,
                pearson_r: rc.pearson(),
            });
        }
    }

    let mut discrete_signal_overlaps = Vec::with_capacity(24);
    for (bi, b_name) in bb_disc_names.iter().enumerate() {
        for (ci, c_name) in cl_disc_names.iter().enumerate() {
            let d = merged.disc[bi][ci];
            let same_union = d.bb_cnt + d.cl_cnt - d.same_hit;
            let same_jacc = if same_union > 0 {
                (d.same_hit as f64 / same_union as f64) * 100.0
            } else {
                0.0
            };
            // Symmetric causal 3-bar intersection estimate (`min` or average of matched events bounded by `min(bb, cl)` / union)
            let inter_3b = d
                .bb_matches_cl_3bar
                .max(d.cl_matches_bb_3bar)
                .min(d.bb_cnt.min(d.cl_cnt).max(d.same_hit));
            let union_3b = d.bb_cnt + d.cl_cnt - inter_3b;
            let jacc_3b = if union_3b > 0 {
                (inter_3b as f64 / union_3b as f64) * 100.0
            } else {
                0.0
            };
            let p_cl_bb_same = if d.bb_cnt > 0 {
                (d.same_hit as f64 / d.bb_cnt as f64) * 100.0
            } else {
                0.0
            };
            let p_cl_bb_3b = if d.bb_cnt > 0 {
                (d.bb_matches_cl_3bar as f64 / d.bb_cnt as f64) * 100.0
            } else {
                0.0
            };
            let p_bb_cl_3b = if d.cl_cnt > 0 {
                (d.cl_matches_bb_3bar as f64 / d.cl_cnt as f64) * 100.0
            } else {
                0.0
            };

            discrete_signal_overlaps.push(DiscreteSignalOverlapRow {
                proxy_bb_signal: (*b_name).to_owned(),
                classical_signal: (*c_name).to_owned(),
                proxy_bb_count: d.bb_cnt,
                classical_count: d.cl_cnt,
                same_bar_intersection: d.same_hit,
                same_bar_jaccard_pct: same_jacc,
                window_3bar_intersection: inter_3b,
                window_3bar_jaccard_pct: jacc_3b,
                p_classical_given_bb_same_bar_pct: p_cl_bb_same,
                p_classical_given_bb_3bar_pct: p_cl_bb_3b,
                p_bb_given_classical_3bar_pct: p_bb_cl_3b,
            });
        }
    }

    ProxyBbOverlapAuditReport {
        window: window.clone(),
        total_symbols_evaluated: total_syms,
        total_pit_dt12_symbol_days: total_days,
        continuous_correlations,
        discrete_signal_overlaps,
    }
}
