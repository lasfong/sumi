use std::path::PathBuf;
use std::process::ExitCode;

use sumi_lab::backfill::{parse_interval_token, run_backfill_derivatives};
use sumi_lab::error::LabResult;
use sumi_lab::sandbox::SandboxRegistry;
use sumi_lab::vault::resolve_market_db_path;
use sumi_lab::{
    BakeoffConfig, cmd_ablate, cmd_bakeoff, cmd_ledger, cmd_promote, cmd_register, cmd_run,
    cmd_unseal_holdout, cmd_validate_native_bb_v41, cmd_verify_cli, collect_spec_paths_from_dir,
};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if matches!(args.first().map(String::as_str), Some("-V" | "--version")) {
        println!("sumi-lab {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        print_usage();
        return ExitCode::SUCCESS;
    }

    let json_flag = args.iter().any(|a| a == "--json");
    match dispatch(&args, json_flag) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            if json_flag {
                let payload = serde_json::json!({
                    "ok": false,
                    "error": err.to_string(),
                });
                println!("{}", payload);
            } else {
                eprintln!("sumi-lab error: {err}");
            }
            ExitCode::FAILURE
        }
    }
}

fn dispatch(args: &[String], json_out: bool) -> LabResult<()> {
    let sub = args[0].as_str();
    let rest = &args[1..];
    let registry = SandboxRegistry::with_builtins();

    match sub {
        "backfill-derivatives" => {
            let db_opt = flag_value(rest, "--db").map(PathBuf::from);
            let db_path = resolve_market_db_path(db_opt.as_deref());
            let csv_opt = flag_value(rest, "--import-csv").map(PathBuf::from);
            let intervals = match flag_value(rest, "--intervals") {
                Some(raw) => raw
                    .split(',')
                    .filter(|s| !s.trim().is_empty())
                    .map(parse_interval_token)
                    .collect::<LabResult<Vec<_>>>()?,
                None => Vec::new(),
            };
            let rep = run_backfill_derivatives(&db_path, &intervals, csv_opt.as_deref())?;
            if json_out {
                println!("{}", serde_json::to_string_pretty(&rep)?);
            } else {
                println!(
                    "Backfill hoàn tất cho `{}` tại `{}`:",
                    rep.symbol, rep.db_path
                );
                for r in &rep.results {
                    println!(
                        "  - [{}] nạp {} nến -> tổng {} nến trong kho (nguồn: {})",
                        r.interval, r.fetched_or_parsed_bars, r.stored_total_bars, r.source
                    );
                }
            }
        }
        "ledger" => {
            let lab_dir = flag_value(rest, "--lab-dir").map(PathBuf::from);
            let family = flag_value(rest, "--family");
            let status = flag_value(rest, "--status");
            let summary = cmd_ledger(lab_dir.as_deref(), family.as_deref(), status.as_deref())?;
            if json_out {
                println!("{}", serde_json::to_string_pretty(&summary)?);
            } else {
                println!(
                    "Sổ cái Quant Lab: {} (Chuỗi SHA-256 hợp lệ: {}, Tổng bản ghi: {})",
                    summary.ledger_path, summary.chain_valid, summary.total_entries
                );
                println!("Head SHA-256: {}", summary.head_sha256);
                for (fam, m_tot) in &summary.cumulative_trials_by_family {
                    println!("  • Họ `{fam}` -> M_total = {m_tot} phép thử lũy kế");
                }
                for e in &summary.entries {
                    println!(
                        "  [#{seq} · {kind}] {lineage} ({status}) — {note}",
                        seq = e.payload.seq,
                        kind = e.payload.event_kind.as_str(),
                        lineage = e.payload.lineage_id,
                        status = e.payload.status,
                        note = e.payload.fox_postmortem_note,
                    );
                }
            }
        }
        "register" => {
            let spec = required_flag_path(rest, "--spec")?;
            let lab_dir = flag_value(rest, "--lab-dir").map(PathBuf::from);
            let out = cmd_register(&spec, lab_dir.as_deref(), &registry)?;
            if json_out {
                println!("{}", serde_json::to_string_pretty(&out)?);
            } else {
                println!(
                    "Đăng ký thành công `{}` (Họ `{}`, M_batch = {}, M_prior = {}, Spec SHA-256 = {}).",
                    out.lineage_id,
                    out.family_slug,
                    out.batch_trials,
                    out.prior_family_trials,
                    out.spec_sha256
                );
            }
        }
        "run" => {
            let spec = required_flag_path(rest, "--spec")?;
            let db_opt = flag_value(rest, "--db").map(PathBuf::from);
            let lab_dir = flag_value(rest, "--lab-dir").map(PathBuf::from);
            let threads = match flag_value(rest, "--threads") {
                Some(raw) => Some(raw.parse::<usize>().map_err(|_| {
                    sumi_lab::error::LabError::InvalidSpec(format!("invalid --threads `{raw}`"))
                })?),
                None => None,
            };
            let out = cmd_run(
                &spec,
                db_opt.as_deref(),
                lab_dir.as_deref(),
                threads,
                &registry,
            )?;
            if json_out {
                println!("{}", serde_json::to_string_pretty(&out)?);
            } else {
                println!(
                    "=== KẾT QUẢ PHỄU 7 TẦNG (PRE-HOLDOUT) — `{}` ({} ms) ===",
                    out.report.lineage_id, out.report.elapsed_ms
                );
                println!(
                    "Trạng thái: {} | M_batch = {} | M_total = {}",
                    if out.report.passed_pre_holdout {
                        "PASSED GATES 0..6 (Sẵn sàng xét mở Holdout)"
                    } else {
                        "BRANCH KILLED (Bị bác bỏ trước Holdout — Bảo toàn 100% tập 2025–2026)"
                    },
                    out.report.batch_trials,
                    out.report.cumulative_family_trials
                );
                for st in &out.report.survival_funnel {
                    println!("  - {}: {} sống sót", st.gate_name, st.survivors);
                }
                if let Some(ref reason) = out.report.failure_reason_vi {
                    println!("Lý do dừng: {reason}");
                }
                if let Some(ref cand) = out.report.best_candidate {
                    println!(
                        "Ứng viên đầu bảng: `{}` (candidate_sha256 = {})",
                        cand.label, cand.candidate_sha256
                    );
                }
                println!("Báo cáo SVG offline: {}/report.html", out.draft_dir);
            }
        }
        "ablate" => {
            let spec = required_flag_path(rest, "--spec")?;
            let db_opt = flag_value(rest, "--db").map(PathBuf::from);
            let lab_dir = flag_value(rest, "--lab-dir").map(PathBuf::from);
            let abl = cmd_ablate(&spec, db_opt.as_deref(), lab_dir.as_deref(), &registry)?;
            if json_out {
                println!("{}", serde_json::to_string_pretty(&abl)?);
            } else {
                println!(
                    "=== BẢNG ĐÓNG GÓP BIÊN TỪNG QUY TẮC (TẦNG 2 ABLATION) — `{}` ===",
                    abl.candidate_label
                );
                for r in &abl.sequential_ladder {
                    println!(
                        "  [Bước {} · {}] N={} | Return={:+.2}% | Sharpe={:.3} (Δ{:+.3}) | MaxDD={:.2}% | PF={:.2}",
                        r.step_index,
                        r.step_label,
                        r.num_trades,
                        r.total_return_pct,
                        r.sharpe_ratio,
                        r.delta_sharpe_vs_prev,
                        r.max_drawdown_pct,
                        r.profit_factor
                    );
                }
                for loo in &abl.leave_one_out {
                    println!(
                        "  -> [{}] {}: {}",
                        loo.status_badge, loo.rule_name, loo.note_vi
                    );
                }
            }
        }
        "bakeoff" => {
            let db_override = flag_value(rest, "--db").map(PathBuf::from);
            let lab_dir_override = flag_value(rest, "--lab-dir").map(PathBuf::from);
            let out_json = flag_value(rest, "--out-json").map(PathBuf::from);
            let run_overlap_audit = rest.iter().any(|a| a == "--overlap-audit");
            let run_ablation = rest.iter().any(|a| a == "--with-ablation");
            let threads_override = match flag_value(rest, "--threads") {
                Some(raw) => Some(raw.parse::<usize>().map_err(|_| {
                    sumi_lab::error::LabError::InvalidSpec(format!("invalid --threads `{raw}`"))
                })?),
                None => None,
            };
            let mut spec_paths = Vec::new();
            if let Some(dir_str) = flag_value(rest, "--spec-dir") {
                spec_paths.extend(collect_spec_paths_from_dir(std::path::Path::new(&dir_str))?);
            }
            if let Some(raw_specs) = flag_value(rest, "--specs") {
                for tok in raw_specs
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    spec_paths.push(PathBuf::from(tok));
                }
            }
            if let Some(single_spec) = flag_value(rest, "--spec") {
                spec_paths.push(PathBuf::from(single_spec));
            }
            spec_paths.sort();
            spec_paths.dedup();

            let cfg = BakeoffConfig {
                spec_paths,
                db_override,
                lab_dir_override,
                threads_override,
                run_overlap_audit,
                run_ablation,
                discovery_window: ["2010-01-01".to_owned(), "2024-12-31".to_owned()],
                out_json,
            };
            let rep = cmd_bakeoff(&cfg, &registry)?;
            if json_out {
                println!("{}", serde_json::to_string_pretty(&rep)?);
            } else {
                println!(
                    "=== ĐẤU TRƯỜNG BAKEOFF DISCOVERY ({}..{}, {} mã PIT, {} ms) ===",
                    rep.discovery_window[0],
                    rep.discovery_window[1],
                    rep.total_symbols_in_pit_universe,
                    rep.elapsed_ms
                );
                println!(
                    "Kho dữ liệu: {} (SHA-256: {})",
                    rep.db_path, rep.dataset_sha256
                );
                println!("\n[1] BENCHMARKS TRUNG LẬP:");
                for b in &rep.neutral_benchmarks {
                    println!(
                        "  • {:<26} | CAGR={:+6.2}% | Sharpe={:5.2} | MaxDD={:5.1}% | OOS_CAGR={:+6.2}% | 2022_DD={:5.1}%",
                        b.benchmark_id,
                        b.cagr_pct,
                        b.sharpe_ratio,
                        b.max_drawdown_pct,
                        b.stitched_5fold_oos_cagr_pct,
                        b.crisis_2022_max_dd_pct
                    );
                }
                if !rep.spec_results.is_empty() {
                    println!("\n[2] KẾT QUẢ ĐỐI SÁNH ({} SPECS):", rep.spec_results.len());
                    for r in &rep.spec_results {
                        println!(
                            "  • {:<34} [{}] | Port(N={:<4} Rej={:<4} Dep={:4.1}% CAGR={:+6.2}% SR={:5.2} DD={:5.1}%) | Trade(N={:<5} WR={:4.1}% Avg={:+5.2}% PF={:4.2}) | OOS_CAGR={:+6.2}% | Gate={}",
                            r.lineage_id,
                            r.exit_mode.as_str(),
                            r.portfolio_num_trades,
                            r.slot_rejected_trades,
                            r.avg_deployed_equity_nav_pct,
                            r.cagr_pct,
                            r.sharpe_ratio,
                            r.max_drawdown_pct,
                            r.trade_level.num_signal_trades,
                            r.trade_level.win_rate_pct,
                            r.trade_level.avg_net_return_pct,
                            r.trade_level.profit_factor,
                            r.stitched_oos_cagr_pct.unwrap_or(0.0),
                            if r.passed_pre_holdout {
                                "PASS 0..6".to_owned()
                            } else {
                                format!("KILL G{}", r.failed_gate.unwrap_or(1))
                            }
                        );
                    }
                }
                if let Some(ref ov) = rep.overlap_audit {
                    println!(
                        "\n[3] KIỂM TOÁN TRÙNG LẶP PROXYBB V2 ({} mã · {} phiên PIT DT1/DT2):",
                        ov.total_symbols_evaluated, ov.total_pit_dt12_symbol_days
                    );
                    for c in &ov.continuous_correlations {
                        println!(
                            "  • r({:<22}, {:<26}) = {:+.4} (n={})",
                            c.proxy_bb_metric, c.classical_metric, c.pearson_r, c.sample_bars
                        );
                    }
                }
            }
        }
        "unseal-holdout" => {
            let lineage = flag_value(rest, "--lineage").ok_or_else(|| {
                sumi_lab::error::LabError::InvalidSpec("missing --lineage <id>".to_owned())
            })?;
            let cand_sha = flag_value(rest, "--candidate-sha256").ok_or_else(|| {
                sumi_lab::error::LabError::InvalidSpec(
                    "missing --candidate-sha256 <hex>".to_owned(),
                )
            })?;
            let spec_opt = flag_value(rest, "--spec").map(PathBuf::from);
            let db_opt = flag_value(rest, "--db").map(PathBuf::from);
            let lab_dir = flag_value(rest, "--lab-dir").map(PathBuf::from);
            let allow_contam = rest.iter().any(|a| a == "--allow-contaminated-rerun");
            let out = cmd_unseal_holdout(
                &lineage,
                &cand_sha,
                spec_opt.as_deref(),
                db_opt.as_deref(),
                lab_dir.as_deref(),
                allow_contam,
                &registry,
            )?;
            if json_out {
                println!("{}", serde_json::to_string_pretty(&out)?);
            } else {
                println!(
                    "Đã thực thi Burn-on-Read tập Holdout cho `{}` -> Tầng 7 = {} (contaminated = {}).\nGói PromotionBundleV1: {}",
                    lineage,
                    if out.passed_gate7 { "PASS" } else { "FAIL" },
                    out.contaminated_holdout,
                    out.bundle_dir
                );
            }
        }
        "verify" => {
            let bundle = required_flag_path(rest, "--bundle")?;
            let db_opt = flag_value(rest, "--db").map(PathBuf::from);
            let no_replay = rest.iter().any(|a| a == "--no-replay");
            let rep = cmd_verify_cli(&bundle, db_opt.as_deref(), no_replay, &registry)?;
            if json_out {
                println!("{}", serde_json::to_string_pretty(&rep)?);
            } else {
                println!(
                    "VERIFY PASS: `{}` (candidate={}, files_verified={}, bit_exact_db_replay={}, contaminated={})",
                    rep.lineage_id,
                    rep.candidate_sha256,
                    rep.files_verified,
                    rep.dataset_replayed_bit_exact,
                    rep.contaminated_holdout
                );
            }
        }
        "validate-native-bb" => {
            let db_opt = flag_value(rest, "--db").map(PathBuf::from);
            let threads = match flag_value(rest, "--threads") {
                Some(raw) => Some(raw.parse::<usize>().map_err(|_| {
                    sumi_lab::error::LabError::InvalidSpec(format!("invalid --threads `{raw}`"))
                })?),
                None => None,
            };
            let rep = cmd_validate_native_bb_v41(db_opt.as_deref(), threads)?;
            println!("{}", serde_json::to_string_pretty(&rep)?);
        }
        "promote" => {
            let bundle = required_flag_path(rest, "--bundle")?;
            let data_dir = flag_value(rest, "--data-dir").map(PathBuf::from);
            let lab_dir = flag_value(rest, "--lab-dir").map(PathBuf::from);
            let rep = cmd_promote(&bundle, data_dir.as_deref(), lab_dir.as_deref(), &registry)?;
            if json_out {
                println!("{}", serde_json::to_string_pretty(&rep)?);
            } else {
                println!(
                    "PROMOTE READY (`{}`): track={:?}, status={}",
                    rep.lineage_id, rep.promotion_track, rep.status
                );
                if let Some(ref slug) = rep.skill_slug {
                    println!(
                        "  -> Đã ghi đề xuất Learned Skill `{slug}` (proposal_id={:?}, status=pending_human — chờ Chủ nhân bấm [Duyệt]).",
                        rep.proposal_id
                    );
                }
                if let Some(ref delta) = rep.contract_delta_path {
                    println!("  -> Đã xuất hợp đồng phẫu thuật: {delta}");
                }
            }
        }
        other => {
            return Err(sumi_lab::error::LabError::InvalidSpec(format!(
                "unknown subcommand `{other}`; run `sumi-lab --help`"
            )));
        }
    }
    Ok(())
}

fn flag_value(args: &[String], flag: &str) -> Option<String> {
    let mut i = 0;
    while i < args.len() {
        if args[i] == flag && i + 1 < args.len() {
            return Some(args[i + 1].clone());
        }
        if let Some(val) = args[i].strip_prefix(&format!("{flag}=")) {
            return Some(val.to_owned());
        }
        i += 1;
    }
    None
}

fn required_flag_path(args: &[String], flag: &str) -> LabResult<PathBuf> {
    flag_value(args, flag).map(PathBuf::from).ok_or_else(|| {
        sumi_lab::error::LabError::InvalidSpec(format!("missing required `{flag} <path>`"))
    })
}

fn print_usage() {
    println!(
        "sumi-lab v{} — Sumi On-Demand Headless Quant Lab (7-Gate Vietnam Microstructure Gauntlet)

USAGE:
  sumi-lab backfill-derivatives [--intervals 1D,4H,1H,15m,5m] [--import-csv <path>] [--db <path>] [--json]
  sumi-lab ledger [--family <slug>] [--status <filter>] [--lab-dir <dir>] [--json]
  sumi-lab register --spec <path.toml> [--lab-dir <dir>] [--json]
  sumi-lab run --spec <path.toml> [--threads <N>] [--db <path>] [--lab-dir <dir>] [--json]
  sumi-lab ablate --spec <path.toml> [--db <path>] [--lab-dir <dir>] [--json]
  sumi-lab bakeoff [--spec-dir <dir>] [--specs <p1,p2>] [--spec <path.toml>] [--with-ablation] [--overlap-audit] [--out-json <path>] [--threads <N>] [--db <path>] [--lab-dir <dir>] [--json]
  sumi-lab unseal-holdout --lineage <id> --candidate-sha256 <hex> [--allow-contaminated-rerun] [--db <path>] [--lab-dir <dir>] [--json]
  sumi-lab verify --bundle <bundle_dir> [--db <path>] [--no-replay] [--json]
  sumi-lab promote --bundle <bundle_dir> [--data-dir <sumi_data_dir>] [--lab-dir <dir>] [--json]",
        env!("CARGO_PKG_VERSION")
    );
}
