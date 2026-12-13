use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use sumi_core::backtest::SplitMix64;
use sumi_core::indicators::{
    NATIVE_BB_V41_ALPHA_DEMAND, QmvCycleNode, QmvStarMomentum, QmvVpaRegimeState,
    compute_bollinger_slices, compute_cci, compute_macd_slices, compute_qmv_blackbox_v2,
    compute_qmv_merged_vpa, compute_qmv_smart_money_cycle, compute_rsi_slices, compute_sma_slices,
    compute_sumi_native_bb_v41_with_benchmark,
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
    #[serde(default)]
    pub avg_deployed_equity_nav_pct: f64,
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
pub struct RankIcHorizonStat {
    pub signal_name: String,
    pub horizon_days: usize,
    pub num_cross_section_days: usize,
    pub total_obs: usize,
    pub mean_rank_ic: f64,
    pub std_rank_ic: f64,
    pub t_stat: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TietCungSignSample {
    pub date_label: String,
    pub close: f64,
    pub raw_dm_step: f64,
    pub raw_ds_step: f64,
    pub em_03: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NativeBbV41ValidationReport {
    pub window: [String; 2],
    pub total_symbols_evaluated: usize,
    pub total_pit_dt12_symbol_days: usize,
    pub unadjusted_matched_pit_days: usize,
    pub unadjusted_coverage_pct: f64,
    pub fpt_30_cut_bit_exact_passed: bool,
    pub fpt_30_cuts_tested: usize,
    pub fpt_tiet_cung_up_sessions: usize,
    pub fpt_tiet_cung_dm_pos_ds_neg_count: usize,
    pub fpt_tiet_cung_em03_pos_count: usize,
    pub fpt_tiet_cung_samples: Vec<TietCungSignSample>,
    pub sma50_retest_total_setups: usize,
    pub sma50_retest_retained_tier1: usize,
    pub sma50_retest_retention_pct: f64,
    pub continuous_correlations: Vec<ContinuousCorrelationPair>,
    /// Conditional Cross-Sectional `RankIC(T+5, T+10, T+20)` on trend-aligned stocks (`Close >= SMA50 & Cycle Node 0..3 & !retail_fomo_veto`).
    #[serde(default)]
    pub conditional_trend_rank_ic_stats: Vec<RankIcHorizonStat>,
    /// Unconditional Cross-Sectional `RankIC(T+5, T+10, T+20)` across all PIT `DT1 + DT2` stock-days.
    pub rank_ic_stats: Vec<RankIcHorizonStat>,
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
    #[serde(default)]
    pub native_bb_v41_audit: Option<NativeBbV41ValidationReport>,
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
            avg_deployed_equity_nav_pct: best.avg_deployed_equity_nav_pct,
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

    let (overlap_audit, native_bb_v41_audit) = if cfg.run_overlap_audit {
        (
            Some(compute_proxy_bb_overlap_audit(
                &uni,
                &cfg.discovery_window,
                disc_start_sec,
                disc_end_sec,
            )),
            Some(compute_native_bb_v41_validation_audit(
                &uni,
                &cfg.discovery_window,
                disc_start_sec,
                disc_end_sec,
            )),
        )
    } else {
        (None, None)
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
        native_bb_v41_audit,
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
            uni.evaluate_variant(
                loaded,
                plugin_arc.as_deref(),
                &rep_cand.values,
                &rep_cand.named,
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

/// Pure read-only Phase 2 empirical validation of `Sumi Native BB v4.1` on `2010–2024` (`< 2025-01-01`).
/// Opens `sumi_market.db` strictly read-only (`0-byte` mutation, `0` ledger writes, `0` Holdout reads).
pub fn cmd_validate_native_bb_v41(
    db_override: Option<&Path>,
    threads_override: Option<usize>,
) -> LabResult<NativeBbV41ValidationReport> {
    if let Some(n_threads) = threads_override
        && n_threads > 0
    {
        let _ = rayon::ThreadPoolBuilder::new()
            .num_threads(n_threads)
            .build_global();
    }
    let db_path = resolve_market_db_path(db_override);
    let vault = LabDataVault::open_cash_discovery(&db_path, Some(SEALED_EQUITY_HOLDOUT_START_MS))?;
    let ds = vault.load_vn_cash_dataset(Interval::D1)?;
    let uni = PreparedEquityUniverse::build(ds, Interval::D1, true);
    let window = ["2010-01-01".to_owned(), "2024-12-31".to_owned()];
    let disc_start_sec = parse_ymd_start_ms(&window[0])?.div_euclid(1_000);
    let disc_end_sec = parse_ymd_end_inclusive_ms(&window[1])?
        .min(vault.holdout_start_ms() - 1)
        .div_euclid(1_000);
    Ok(compute_native_bb_v41_validation_audit(
        &uni,
        &window,
        disc_start_sec,
        disc_end_sec,
    ))
}

fn spearman_rank_corr(pairs: &[(f64, f64)]) -> Option<f64> {
    let n = pairs.len();
    if n < 10 {
        return None;
    }
    fn mid_ranks(vals: impl Iterator<Item = f64>, n: usize) -> Vec<f64> {
        let mut idx_val: Vec<(usize, f64)> = vals.enumerate().collect();
        idx_val.sort_by(|a, b| a.1.total_cmp(&b.1));
        let mut ranks = vec![0.0_f64; n];
        let mut i = 0;
        while i < n {
            let mut j = i + 1;
            while j < n && (idx_val[j].1 - idx_val[i].1).abs() <= 1.0e-12 {
                j += 1;
            }
            let avg_rank = 0.5 * ((i + j - 1) as f64) + 1.0;
            for k in i..j {
                ranks[idx_val[k].0] = avg_rank;
            }
            i = j;
        }
        ranks
    }
    let rx = mid_ranks(pairs.iter().map(|p| p.0), n);
    let ry = mid_ranks(pairs.iter().map(|p| p.1), n);
    let mut acc = RunningCorr::default();
    for (&x, &y) in rx.iter().zip(ry.iter()) {
        acc.push(x, y);
    }
    Some(acc.pearson())
}

#[derive(Default)]
struct PerSymbolNativeBbAcc {
    active_days: usize,
    unadj_matched_days: usize,
    retest_total: usize,
    retest_retained: usize,
    corrs: [[RunningCorr; 5]; 6],
    // (day, signal_idx 0..3, horizon_idx 0..3, score, fwd_ret)
    cond_ic_rows: Vec<(i64, u8, u8, f64, f64)>,
    ic_rows: Vec<(i64, u8, u8, f64, f64)>,
}

pub fn compute_native_bb_v41_validation_audit(
    uni: &PreparedEquityUniverse,
    window: &[String; 2],
    disc_start_sec: i64,
    disc_end_sec: i64,
) -> NativeBbV41ValidationReport {
    let bb_names = [
        "NativeBB_EM03",
        "NativeBB_SupplyDryUpBull",
        "NativeBB_StealthAccumulation",
        "NativeBB_DSPI_v4",
        "NativeBB_MPICP_v4",
        "NativeBB_TieBreakerScore",
    ];
    let cl_names = [
        "RSI_14",
        "Bollinger_20_2_ZScore",
        "MACD_12_26_9_NormHistPct",
        "CCI_14",
        "RVOL_20",
    ];

    let vni_opt = (!uni.vnindex_candles.is_empty()).then_some(uni.vnindex_candles.as_slice());

    // 1. 30-Cut Bit-Exact Prefix & FPT Tiết cung tăng giá sign check on HOSE:FPT (< 2025-01-01)
    let mut fpt_30_cut_bit_exact_passed = false;
    let mut fpt_30_cuts_tested = 0_usize;
    let mut fpt_tiet_cung_up_sessions = 0_usize;
    let mut fpt_tiet_cung_dm_pos_ds_neg_count = 0_usize;
    let mut fpt_tiet_cung_em03_pos_count = 0_usize;
    let mut fpt_tiet_cung_samples = Vec::new();

    if let Some(fpt_sym) = uni
        .symbols
        .iter()
        .find(|s| s.company_symbol == "FPT")
        .or_else(|| uni.symbols.iter().max_by_key(|s| s.adjusted_candles.len()))
    {
        let adj = &fpt_sym.adjusted_candles;
        let unadj_opt = (!fpt_sym.raw_unadjusted_candles.is_empty())
            .then_some(fpt_sym.raw_unadjusted_candles.as_slice());
        let full = compute_sumi_native_bb_v41_with_benchmark(
            adj,
            unadj_opt,
            vni_opt,
            NATIVE_BB_V41_ALPHA_DEMAND,
        );

        // Test 30 random cuts on up to 600 bars of FPT (including causal VNINDEX RS(20) prefix!)
        let slice_len = adj.len().min(600);
        if slice_len >= 40 {
            let sub_adj = &adj[..slice_len];
            let last_d = sub_adj[slice_len - 1].timestamp.div_euclid(86_400);
            let sub_unadj = unadj_opt.map(|u| {
                let k = u.partition_point(|c| c.timestamp.div_euclid(86_400) <= last_d);
                &u[..k]
            });
            let sub_vni = vni_opt.map(|v| {
                let k = v.partition_point(|c| c.timestamp.div_euclid(86_400) <= last_d);
                &v[..k]
            });
            let sub_full = compute_sumi_native_bb_v41_with_benchmark(
                sub_adj,
                sub_unadj,
                sub_vni,
                NATIVE_BB_V41_ALPHA_DEMAND,
            );
            let mut rng = SplitMix64::new(0x2026_0410_BB41);
            let mut cuts = std::collections::BTreeSet::new();
            while cuts.len() < 30.min(slice_len - 6) {
                let c = 5 + ((rng.next_u64() as usize) % (slice_len - 6));
                cuts.insert(c);
            }
            let mut all_ok = true;
            for &tc in &cuts {
                let p_adj = &sub_adj[..=tc];
                let cd = p_adj[tc].timestamp.div_euclid(86_400);
                let p_unadj = sub_unadj.map(|u| {
                    let k = u.partition_point(|c| c.timestamp.div_euclid(86_400) <= cd);
                    &u[..k]
                });
                let p_vni = sub_vni.map(|v| {
                    let k = v.partition_point(|c| c.timestamp.div_euclid(86_400) <= cd);
                    &v[..k]
                });
                let p_out = compute_sumi_native_bb_v41_with_benchmark(
                    p_adj,
                    p_unadj,
                    p_vni,
                    NATIVE_BB_V41_ALPHA_DEMAND,
                );
                if p_out.bars.len() != tc + 1 {
                    all_ok = false;
                    break;
                }
                for k in 0..=tc {
                    let a = &p_out.bars[k];
                    let b = &sub_full.bars[k];
                    if a.raw_dm_step.to_bits() != b.raw_dm_step.to_bits()
                        || a.raw_ds_step.to_bits() != b.raw_ds_step.to_bits()
                        || a.tmc.to_bits() != b.tmc.to_bits()
                        || a.tsc.to_bits() != b.tsc.to_bits()
                        || a.em_03.to_bits() != b.em_03.to_bits()
                        || a.z50_em_05.to_bits() != b.z50_em_05.to_bits()
                        || a.dspi_v4.to_bits() != b.dspi_v4.to_bits()
                        || a.mpicp_v4.to_bits() != b.mpicp_v4.to_bits()
                        || a.rs20_vs_vnindex_pct.to_bits() != b.rs20_vs_vnindex_pct.to_bits()
                        || a.tie_breaker_priority_score.to_bits()
                            != b.tie_breaker_priority_score.to_bits()
                        || a.supply_dryup_bull != b.supply_dryup_bull
                        || a.stealth_accumulation != b.stealth_accumulation
                        || a.retail_fomo_veto != b.retail_fomo_veto
                        || a.signed_stars != b.signed_stars
                    {
                        all_ok = false;
                        break;
                    }
                }
                if !all_ok {
                    break;
                }
            }
            fpt_30_cut_bit_exact_passed = all_ok;
            fpt_30_cuts_tested = cuts.len();
        }

        // FPT Tiết cung tăng giá sign audit (`Close > PrevClose`, upper-1/3 close, `delta_vol_t2 < -0.15`, `norm_vol_50 <= 0.85` in uptrend `Close >= SMA50`)
        for t in 50..adj.len().min(full.bars.len()) {
            let c = &adj[t];
            if c.timestamp < disc_start_sec || c.timestamp > disc_end_sec {
                continue;
            }
            let hl = (c.high - c.low).max(1.0e-9);
            let pos = (c.close - c.low) / hl;
            let bp = &full.bars[t];
            let m50_ok = fpt_sym
                .sma50
                .get(t)
                .copied()
                .flatten()
                .is_some_and(|m| c.close >= m);
            if m50_ok
                && c.close > adj[t - 1].close
                && pos >= 2.0 / 3.0
                && bp.delta_vol_t2 < -0.15
                && bp.norm_vol_50 <= 0.85
            {
                fpt_tiet_cung_up_sessions += 1;
                if bp.raw_dm_step > 0.0 && bp.raw_ds_step < 0.0 {
                    fpt_tiet_cung_dm_pos_ds_neg_count += 1;
                }
                if bp.em_03 > 0.0 {
                    fpt_tiet_cung_em03_pos_count += 1;
                }
                if fpt_tiet_cung_samples.len() < 5 {
                    fpt_tiet_cung_samples.push(TietCungSignSample {
                        date_label: c.date_label.clone(),
                        close: c.close,
                        raw_dm_step: bp.raw_dm_step,
                        raw_ds_step: bp.raw_ds_step,
                        em_03: bp.em_03,
                    });
                }
            }
        }
    }

    // 2. Full PIT DT1/DT2 Universe Scan (`2010–2024`, `< 2025-01-01`)
    let horizons = [5_usize, 10, 20];
    let per_sym: Vec<PerSymbolNativeBbAcc> = uni
        .symbols
        .par_iter()
        .map(|sym| {
            let candles = &sym.adjusted_candles;
            let n = candles.len();
            if n < 60 {
                return PerSymbolNativeBbAcc::default();
            }
            let unadj_opt = (!sym.raw_unadjusted_candles.is_empty())
                .then_some(sym.raw_unadjusted_candles.as_slice());
            let nb = compute_sumi_native_bb_v41_with_benchmark(
                candles,
                unadj_opt,
                vni_opt,
                NATIVE_BB_V41_ALPHA_DEMAND,
            );
            let closes: Vec<f64> = candles.iter().map(|c| c.close).collect();
            let vols: Vec<f64> = candles.iter().map(|c| c.volume).collect();
            let sma20 = compute_sma_slices(&closes, 20);
            let rsi14 = compute_rsi_slices(&closes, 14);
            let macd = compute_macd_slices(&closes, 12, 26, 9);
            let bb20 = compute_bollinger_slices(&closes, 20, 2.0);
            let cci14 = compute_cci(candles, 14);
            let vol_sma20 = compute_sma_slices(&vols, 20);
            let vpa = compute_qmv_merged_vpa(candles, 0.07);
            let cyc = compute_qmv_smart_money_cycle(candles);

            let mut acc = PerSymbolNativeBbAcc::default();
            for t in 50..n.min(nb.bars.len()) {
                let c = &candles[t];
                let ts = c.timestamp;
                if ts < disc_start_sec || ts > disc_end_sec {
                    continue;
                }
                if !matches!(sym.pit_tiers[t], QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2) {
                    continue;
                }
                acc.active_days += 1;
                let bp = &nb.bars[t];
                if bp.has_unadjusted_bar {
                    acc.unadj_matched_days += 1;
                }

                let bb_z_val = match (bb20.middle[t], bb20.upper[t]) {
                    (Some(mid), Some(up)) if (up - mid).abs() > 1.0e-9 => {
                        let std1 = (up - mid) / 2.0;
                        Some((c.close - mid) / std1)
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
                    bp.em_03,
                    if bp.supply_dryup_bull { 1.0 } else { 0.0 },
                    if bp.stealth_accumulation { 1.0 } else { 0.0 },
                    bp.dspi_v4,
                    bp.mpicp_v4,
                    bp.tie_breaker_priority_score,
                ];
                let cl_vals = [rsi14[t], bb_z_val, norm_hist, cci14[t], rvol];
                for (bi, &bv) in bb_vals.iter().enumerate() {
                    for (ci, cv_opt) in cl_vals.iter().enumerate() {
                        if let Some(cv) = *cv_opt {
                            acc.corrs[bi][ci].push(bv, cv);
                        }
                    }
                }

                // SMA(50) Retest retention check (`Node 0..3`, `Close >= SMA50`, dry pullback / SMA20 retest + green recovery)
                let m50_ok = sym
                    .sma50
                    .get(t)
                    .copied()
                    .flatten()
                    .is_some_and(|m| c.close >= m);
                let cycle_ok = matches!(
                    cyc[t].node,
                    QmvCycleNode::Node0Accumulation
                        | QmvCycleNode::Node1BreakoutStageD
                        | QmvCycleNode::Node2Reaccum
                        | QmvCycleNode::Node3MarkupAcceleration
                );
                let retest_touch = sma20[t]
                    .is_some_and(|m20| c.low <= m20 * 1.01 && c.close >= m20 * 0.99)
                    && (vpa[t - 1].vpa_state == QmvVpaRegimeState::TietCung2A2
                        || vpa[t].vpa_state == QmvVpaRegimeState::TietCung2A2
                        || vpa[t].kill_red
                        || bp.norm_vol_50 <= 0.85)
                    && c.close > candles[t - 1].close
                    && c.close > c.open;
                if m50_ok && cycle_ok && retest_touch {
                    acc.retest_total += 1;
                    if bp.passes_tier1_flow_gate() {
                        acc.retest_retained += 1;
                    }
                }

                // Cross-sectional RankIC observations (strictly `< 2025-01-01` for `t + h`!):
                // Records BOTH (1) Conditional Trend-Aligned (`Close >= SMA50 & Cycle Node 0..3 & !FOMO`)
                // and (2) Unconditional PIT DT1+DT2 cross-sections using 100% physically QMV-aligned signals.
                if c.close > 0.0 {
                    let day = ts.div_euclid(86_400);
                    let is_cond_trend = m50_ok && cycle_ok && !bp.retail_fomo_veto;
                    let sigs = [
                        bp.tie_breaker_priority_score,
                        bp.dspi_v4,
                        bp.em_05 - 0.50 * bp.ds_03,
                    ];
                    for (hi, &h) in horizons.iter().enumerate() {
                        if t + h < n && candles[t + h].timestamp <= disc_end_sec {
                            let fwd = (candles[t + h].close - c.close) / c.close;
                            if fwd.is_finite() {
                                for (si, &sv) in sigs.iter().enumerate() {
                                    if sv.is_finite() {
                                        if is_cond_trend {
                                            acc.cond_ic_rows
                                                .push((day, si as u8, hi as u8, sv, fwd));
                                        }
                                        acc.ic_rows.push((day, si as u8, hi as u8, sv, fwd));
                                    }
                                }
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
    let mut unadj_matched_days = 0_usize;
    let mut retest_total = 0_usize;
    let mut retest_retained = 0_usize;
    let mut merged_corrs = [[RunningCorr::default(); 5]; 6];
    let mut cond_ic_buckets: BTreeMap<(u8, u8, i64), Vec<(f64, f64)>> = BTreeMap::new();
    let mut ic_buckets: BTreeMap<(u8, u8, i64), Vec<(f64, f64)>> = BTreeMap::new();

    for s in per_sym {
        if s.active_days > 0 {
            total_syms += 1;
            total_days += s.active_days;
            unadj_matched_days += s.unadj_matched_days;
            retest_total += s.retest_total;
            retest_retained += s.retest_retained;
            for (m_row, s_row) in merged_corrs.iter_mut().zip(s.corrs.iter()) {
                for (m_cell, s_cell) in m_row.iter_mut().zip(s_row.iter()) {
                    m_cell.merge(*s_cell);
                }
            }
            for (day, si, hi, sv, fwd) in s.cond_ic_rows {
                cond_ic_buckets
                    .entry((si, hi, day))
                    .or_default()
                    .push((sv, fwd));
            }
            for (day, si, hi, sv, fwd) in s.ic_rows {
                ic_buckets.entry((si, hi, day)).or_default().push((sv, fwd));
            }
        }
    }

    let mut continuous_correlations = Vec::with_capacity(30);
    for (bi, b_name) in bb_names.iter().enumerate() {
        for (ci, c_name) in cl_names.iter().enumerate() {
            let rc = merged_corrs[bi][ci];
            continuous_correlations.push(ContinuousCorrelationPair {
                proxy_bb_metric: (*b_name).to_owned(),
                classical_metric: (*c_name).to_owned(),
                sample_bars: rc.n,
                pearson_r: rc.pearson(),
            });
        }
    }

    let sig_labels = [
        "NativeBB_TieBreakerScore",
        "NativeBB_DSPI_v4",
        "NativeBB_EM05_Plus_SupplyContraction",
    ];
    type DailyIcBuckets = BTreeMap<(u8, u8, i64), Vec<(f64, f64)>>;
    let summarize_ic_buckets = |buckets: &DailyIcBuckets, min_pairs: usize| {
        let mut out = Vec::new();
        for (si, s_lbl) in sig_labels.iter().enumerate() {
            for (hi, &h) in horizons.iter().enumerate() {
                let mut daily_ics = Vec::new();
                let mut total_obs = 0_usize;
                for ((k_si, k_hi, _day), pairs) in buckets {
                    if *k_si == si as u8
                        && *k_hi == hi as u8
                        && pairs.len() >= min_pairs
                        && let Some(ic) = spearman_rank_corr(pairs)
                    {
                        daily_ics.push(ic);
                        total_obs += pairs.len();
                    }
                }
                let nd = daily_ics.len();
                let mean_ic = if nd > 0 {
                    daily_ics.iter().sum::<f64>() / (nd as f64)
                } else {
                    0.0
                };
                let var_ic = if nd > 1 {
                    daily_ics
                        .iter()
                        .map(|&x| {
                            let d = x - mean_ic;
                            d * d
                        })
                        .sum::<f64>()
                        / ((nd - 1) as f64)
                } else {
                    0.0
                };
                let std_ic = var_ic.max(0.0).sqrt();
                let t_stat = if nd > 1 && std_ic > 1.0e-12 {
                    mean_ic / (std_ic / (nd as f64).sqrt())
                } else {
                    0.0
                };
                out.push(RankIcHorizonStat {
                    signal_name: (*s_lbl).to_owned(),
                    horizon_days: h,
                    num_cross_section_days: nd,
                    total_obs,
                    mean_rank_ic: mean_ic,
                    std_rank_ic: std_ic,
                    t_stat,
                });
            }
        }
        out
    };
    let conditional_trend_rank_ic_stats = summarize_ic_buckets(&cond_ic_buckets, 10);
    let rank_ic_stats = summarize_ic_buckets(&ic_buckets, 15);

    let unadjusted_coverage_pct = if total_days > 0 {
        (100.0 * (unadj_matched_days as f64)) / (total_days as f64)
    } else {
        0.0
    };
    let sma50_retest_retention_pct = if retest_total > 0 {
        (100.0 * (retest_retained as f64)) / (retest_total as f64)
    } else {
        100.0
    };

    NativeBbV41ValidationReport {
        window: window.clone(),
        total_symbols_evaluated: total_syms,
        total_pit_dt12_symbol_days: total_days,
        unadjusted_matched_pit_days: unadj_matched_days,
        unadjusted_coverage_pct,
        fpt_30_cut_bit_exact_passed,
        fpt_30_cuts_tested,
        fpt_tiet_cung_up_sessions,
        fpt_tiet_cung_dm_pos_ds_neg_count,
        fpt_tiet_cung_em03_pos_count,
        fpt_tiet_cung_samples,
        sma50_retest_total_setups: retest_total,
        sma50_retest_retained_tier1: retest_retained,
        sma50_retest_retention_pct,
        continuous_correlations,
        conditional_trend_rank_ic_stats,
        rank_ic_stats,
    }
}
