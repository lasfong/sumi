//! Headless Sumi Supercharts v3.0 CLI & MCP Server (`sumi`).
//!
//! Usage:
//!   sumi mcp | --mcp-serve
//!   sumi bridge status [--json]
//!   sumi sync [--status | --now [--folder <dir>] | --export <path> | --import <path>] [--json]
//!   sumi kt01 --symbol HOSE:FPT [--as-of YYYY-MM-DD] [--export] [--json]
//!   sumi screen [--scope ALL_VN|QMV60|QMV30] [--signal <id>] [--min-health <f64>]
//!               [--only-money-in] [--min-tmc <f64>] [--max-pe <f64>] [--min-roe <f64>]
//!               [--weekly-regime uptrend|downtrend] [--as-of YYYY-MM-DD] [--limit <N>]
//!   sumi backtest --symbol HOSE:FPT [--preset qmv_s1] [--interval 1D] [--cash 500000000]
//!   sumi breadth [--as-of YYYY-MM-DD]

use std::path::PathBuf;
use std::process::ExitCode;

use sumi_cli::engine::{
    BacktestCliParams, ScreenCliParams, analyze_kt01_headless,
    build_autonomous_trader_sim_from_store, compute_breadth_rrg_headless, export_kt01_headless,
    run_backtest_headless, run_mtf_screen_headless,
};
use sumi_cli::mcp::run_stdio_mcp_server;
use sumi_cli::sync_cmd::{
    sync_export_headless, sync_folder_now_headless, sync_import_headless, sync_status_headless,
};
use sumi_yumeko_bridge::{YumekoReadOnlyBridge, render_kt01_markdown};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() <= 1 {
        print_help();
        return ExitCode::SUCCESS;
    }

    match args[1].as_str() {
        "-h" | "--help" | "help" => {
            print_help();
            ExitCode::SUCCESS
        }
        "-V" | "--version" | "version" => {
            println!("sumi {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        "mcp" | "--mcp-serve" => {
            if let Err(err) = run_stdio_mcp_server() {
                eprintln!("sumi-mcp error: {err}");
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        "bridge" => run_bridge_cmd(&args[2..]),
        "sync" => run_sync_cmd(&args[2..]),
        "kt01" => run_kt01_cmd(&args[2..]),
        "screen" => run_screen_cmd(&args[2..]),
        "backtest" => run_backtest_cmd(&args[2..]),
        "breadth" => run_breadth_cmd(&args[2..]),
        "prewarm" => run_prewarm_cmd(&args[2..]),
        "autonomous-sim" => run_autonomous_sim_cmd(&args[2..]),
        other => {
            eprintln!("Unknown subcommand: {other}\n");
            print_help();
            ExitCode::FAILURE
        }
    }
}

fn run_bridge_cmd(args: &[String]) -> ExitCode {
    let sub = args.first().map(String::as_str).unwrap_or("status");
    if sub != "status" && !sub.starts_with("--") {
        eprintln!("Unknown bridge subcommand: {sub} (expected: `sumi bridge status [--json]`)");
        return ExitCode::FAILURE;
    }
    let want_json = has_flag(args, &["--json"]);
    let bridge = match flag_val(args, &["--yumeko-db"]) {
        Some(p) => YumekoReadOnlyBridge::new(PathBuf::from(p), None),
        None => YumekoReadOnlyBridge::discover_default(),
    };
    let status = match bridge.get_status() {
        Ok(s) => s,
        Err(err) => {
            eprintln!("Yumeko bridge status error: {err}");
            return ExitCode::FAILURE;
        }
    };
    if want_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&status).unwrap_or_default()
        );
    } else {
        println!(
            "Yumeko Bridge (READ-ONLY): {}",
            if status.available {
                "CONNECTED"
            } else {
                "OFFLINE / CLEAN-SLATE"
            }
        );
        println!("  SQLite path:       {}", status.sqlite_path);
        if let Some(qmv_path) = status.qmv_shared_path.as_deref() {
            println!("  QMV shared path:   {qmv_path}");
        }
        println!(
            "  QMV symbols:       tech={} | active_money={} | foreign_flow={}",
            status.qmv_technical_symbols,
            status.qmv_active_money_symbols,
            status.qmv_foreign_flow_symbols
        );
        println!(
            "  DN01 / DNSE / VM:  valuations={} | dnse_history={} | macro_obs={} | portfolios={}",
            status.valuation_symbols,
            status.dnse_history_symbols,
            status.macro_observations_count,
            status.portfolio_snapshots_count
        );
        println!(
            "  Latest as_of:      {}",
            status
                .latest_as_of_dates
                .first()
                .map(String::as_str)
                .unwrap_or("—")
        );
        if !status.latest_as_of_dates.is_empty() {
            let preview: Vec<&str> = status
                .latest_as_of_dates
                .iter()
                .take(8)
                .map(String::as_str)
                .collect();
            println!("  Available as_of:   {}", preview.join(", "));
        }
        if !status.note.is_empty() {
            println!("  Note:              {}", status.note);
        }
    }
    ExitCode::SUCCESS
}

fn run_sync_cmd(args: &[String]) -> ExitCode {
    let want_json = has_flag(args, &["--json"]);
    if let Some(out_str) = flag_val(args, &["--export"]) {
        let p = PathBuf::from(out_str);
        return match sync_export_headless(Some(&p), None, None) {
            Ok(res) => {
                println!("{}", serde_json::to_string_pretty(&res).unwrap_or_default());
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("Sync export error: {err}");
                ExitCode::FAILURE
            }
        };
    }
    if let Some(in_str) = flag_val(args, &["--import"]) {
        let p = PathBuf::from(in_str);
        return match sync_import_headless(&p, None, None) {
            Ok(res) => {
                println!("{}", serde_json::to_string_pretty(&res).unwrap_or_default());
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("Sync import error: {err}");
                ExitCode::FAILURE
            }
        };
    }
    if has_flag(args, &["--now"]) {
        let folder = flag_val(args, &["--folder"]).map(PathBuf::from);
        return match sync_folder_now_headless(folder.as_deref(), None, None, None) {
            Ok(res) => {
                println!("{}", serde_json::to_string_pretty(&res).unwrap_or_default());
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("Sync folder error: {err}");
                ExitCode::FAILURE
            }
        };
    }

    let status = sync_status_headless(None, None);
    if want_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&status).unwrap_or_default()
        );
    } else {
        println!("Sumi Workspace Sync Status");
        println!("  Device ID:         {}", status.device_id);
        println!(
            "  Sync folder:       {}",
            status.sync_folder.as_deref().unwrap_or("(chưa cấu hình)")
        );
        println!("  Bundle exists:     {}", status.sync_bundle_exists);
        println!("  Auto-sync launch:  {}", status.auto_sync_on_launch);
        println!(
            "  Last SHA-256:      {}",
            status.last_synced_sha256.as_deref().unwrap_or("—")
        );
        println!(
            "  Workspace DB:      {} (exists={})",
            status.workspace_db_path, status.workspace_db_exists
        );
        println!("  Pre-sync backups:  {}", status.pre_sync_backup_count);
    }
    ExitCode::SUCCESS
}

fn flag_val(args: &[String], names: &[&str]) -> Option<String> {
    let mut i = 0;
    while i < args.len() {
        if names.iter().any(|n| args[i] == *n) && i + 1 < args.len() {
            return Some(args[i + 1].clone());
        }
        i += 1;
    }
    None
}

fn has_flag(args: &[String], names: &[&str]) -> bool {
    args.iter().any(|a| names.iter().any(|n| a == n))
}

fn run_kt01_cmd(args: &[String]) -> ExitCode {
    let symbol =
        flag_val(args, &["--symbol", "-s", "--ticker"]).unwrap_or_else(|| "HOSE:FPT".to_owned());
    let as_of = flag_val(args, &["--as-of", "--as_of"]);
    let want_export = has_flag(args, &["--export", "-e"]);
    let want_json = has_flag(args, &["--json"]);
    let copy_dropzone = !has_flag(args, &["--no-dropzone"]);

    if want_export {
        match export_kt01_headless(&symbol, as_of.as_deref(), copy_dropzone, None, None) {
            Ok(receipt) => {
                if want_json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&receipt).unwrap_or_default()
                    );
                } else {
                    println!("{}", receipt.markdown_summary);
                    println!("JSON: {}", receipt.json_path);
                    println!("MD:   {}", receipt.markdown_path);
                    if let Some(dz) = receipt.yumeko_dropzone_path {
                        println!("Yumeko dropzone: {dz}");
                    }
                }
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("KT01 export error: {err}");
                ExitCode::FAILURE
            }
        }
    } else {
        match analyze_kt01_headless(&symbol, as_of.as_deref(), None, None) {
            Ok(out) => {
                if want_json {
                    println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
                } else {
                    println!("{}", render_kt01_markdown(&out.verdict));
                }
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("KT01 analyze error: {err}");
                ExitCode::FAILURE
            }
        }
    }
}

fn run_screen_cmd(args: &[String]) -> ExitCode {
    let scope = flag_val(args, &["--scope", "--exchange"]).unwrap_or_else(|| "ALL_VN".to_owned());
    let signal_ids: Vec<String> = flag_val(args, &["--signal", "--signals"])
        .map(|s| {
            s.split(',')
                .map(|x| x.trim().to_owned())
                .filter(|x| !x.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let min_health_score = flag_val(args, &["--min-health"]).and_then(|s| s.parse::<f64>().ok());
    let as_of = flag_val(args, &["--as-of", "--as_of"]);
    let weekly_regime = flag_val(args, &["--weekly-regime"]);
    let only_money_in = has_flag(args, &["--only-money-in"]);
    let min_tmc = flag_val(args, &["--min-tmc"]).and_then(|s| s.parse::<f64>().ok());
    let max_pe = flag_val(args, &["--max-pe"]).and_then(|s| s.parse::<f64>().ok());
    let min_roe = flag_val(args, &["--min-roe"]).and_then(|s| s.parse::<f64>().ok());
    let limit = flag_val(args, &["--limit"])
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(25);

    match run_mtf_screen_headless(
        &ScreenCliParams {
            scope,
            signal_ids,
            min_health_score,
            as_of,
            weekly_regime,
            only_money_in,
            min_tmc,
            max_pe,
            min_roe,
            limit,
        },
        None,
    ) {
        Ok(res) => {
            println!("{}", serde_json::to_string_pretty(&res).unwrap_or_default());
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("Screen error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_backtest_cmd(args: &[String]) -> ExitCode {
    let ticker =
        flag_val(args, &["--symbol", "-s", "--ticker"]).unwrap_or_else(|| "HOSE:FPT".to_owned());
    let preset = flag_val(args, &["--preset", "-p"]).unwrap_or_else(|| "qmv_s1".to_owned());
    let interval = flag_val(args, &["--interval", "--tf"]).unwrap_or_else(|| "1D".to_owned());
    let initial_cash = flag_val(args, &["--cash"])
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(500_000_000.0);

    match run_backtest_headless(
        &BacktestCliParams {
            ticker,
            preset,
            interval,
            initial_cash,
            from_date: flag_val(args, &["--from"]),
            to_date: flag_val(args, &["--to"]),
        },
        None,
    ) {
        Ok(res) => {
            println!("{}", serde_json::to_string_pretty(&res).unwrap_or_default());
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("Backtest error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_breadth_cmd(args: &[String]) -> ExitCode {
    let as_of = flag_val(args, &["--as-of", "--as_of"]);
    match compute_breadth_rrg_headless(as_of.as_deref(), None) {
        Ok(snap) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&snap).unwrap_or_default()
            );
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("Breadth/RRG error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_prewarm_cmd(args: &[String]) -> ExitCode {
    let offline = has_flag(args, &["--offline"]);
    let max_tickers =
        flag_val(args, &["--max-tickers", "--limit"]).and_then(|s| s.parse::<usize>().ok());
    let min_bars = flag_val(args, &["--min-bars"])
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(300);
    let iv_str = flag_val(args, &["--intervals"]).unwrap_or_else(|| "5m,15m,30m,1h,1W".to_owned());

    let db_path = std::env::var("SUMI_MARKET_DB")
        .ok()
        .map(PathBuf::from)
        .unwrap_or_else(|| sumi_data::sumi_data_dir().join("sumi_market.db"));

    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(err) => {
            eprintln!("Tokio runtime error: {err}");
            return ExitCode::FAILURE;
        }
    };

    rt.block_on(async move {
        let store = match sumi_data::SqliteMarketStore::open(&db_path) {
            Ok(s) => s,
            Err(err) => {
                eprintln!("Market DB open error: {err}");
                return ExitCode::FAILURE;
            }
        };
        let feed = std::sync::Arc::new(sumi_data::TradingViewFeed::new(
            sumi_data::TradingViewConfig::default(),
        ));
        let svc = sumi_data::MarketDataService::new(
            feed,
            store,
            sumi_data::CachePolicy {
                offline_mode: offline,
                ..sumi_data::CachePolicy::default()
            },
        );
        let mut parsed_ivs = Vec::new();
        for tok in iv_str.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            match tok.parse::<sumi_data::Interval>() {
                Ok(iv) => parsed_ivs.push(iv),
                Err(err) => {
                    eprintln!("Invalid interval '{tok}': {err}");
                    return ExitCode::FAILURE;
                }
            }
        }
        let mut tickers = sumi_data::default_priority_prewarm_tickers();
        if let Some(cap) = max_tickers {
            tickers.truncate(cap.max(1));
        }
        let cfg = sumi_data::PrewarmConfig {
            tickers,
            intervals: parsed_ivs,
            min_bars_per_series: min_bars,
            adjustment: sumi_data::Adjustment::Splits,
        };
        match sumi_data::prewarm_priority_universe(&svc, &cfg).await {
            Ok(rep) => {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap_or_default());
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("Prewarm error: {err}");
                ExitCode::FAILURE
            }
        }
    })
}

fn run_autonomous_sim_cmd(args: &[String]) -> ExitCode {
    let want_baseline = has_flag(args, &["--baseline"]);
    let want_wfo = has_flag(args, &["--wfo"]);
    let want_json = has_flag(args, &["--json"]);
    let db_override = flag_val(args, &["--db"]).map(PathBuf::from);
    let out_dir = flag_val(args, &["--out-dir"]).map(PathBuf::from);
    let cash = flag_val(args, &["--cash"])
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(1_000_000_000.0);

    let sim = match build_autonomous_trader_sim_from_store(
        db_override.as_deref(),
        sumi_core::scanner::PitQuarterConfig::default(),
    ) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("AutonomousTraderSim init error: {err}");
            return ExitCode::FAILURE;
        }
    };

    let base_cfg = if want_baseline {
        sumi_core::backtest::AutonomousSimConfig {
            initial_cash_vnd: cash,
            ..sumi_core::backtest::AutonomousSimConfig::v321_baseline()
        }
    } else {
        sumi_core::backtest::AutonomousSimConfig {
            initial_cash_vnd: cash,
            ..sumi_core::backtest::AutonomousSimConfig::default()
        }
    };

    if want_wfo {
        let wfo = sim.run_multi_cycle_walk_forward(&base_cfg);
        let winning_rep = sim.run(&wfo.winning_config);
        let stress_15bps_rep = sim.run(&sumi_core::backtest::AutonomousSimConfig {
            slippage_bps: 15.0,
            ..wfo.winning_config.clone()
        });
        let baseline_rep = sim.run(&sumi_core::backtest::AutonomousSimConfig {
            initial_cash_vnd: cash,
            ..sumi_core::backtest::AutonomousSimConfig::v321_baseline()
        });
        if let Some(ref dir) = out_dir {
            let _ = std::fs::create_dir_all(dir);
            let _ = std::fs::write(
                dir.join("wfo_multi_cycle_report.json"),
                serde_json::to_string_pretty(&wfo).unwrap_or_default(),
            );
            let _ = std::fs::write(
                dir.join("baseline_v321_report.json"),
                serde_json::to_string_pretty(&baseline_rep).unwrap_or_default(),
            );
            let _ = std::fs::write(
                dir.join("winning_unified_report.json"),
                serde_json::to_string_pretty(&winning_rep).unwrap_or_default(),
            );
            let acceptance_json =
                build_acceptance_summary_json(&baseline_rep, &winning_rep, &stress_15bps_rep, &wfo);
            let _ = std::fs::write(
                dir.join("acceptance_summary_2010_2026.json"),
                serde_json::to_string_pretty(&acceptance_json).unwrap_or_default(),
            );
        }
        if want_json {
            println!("{}", serde_json::to_string_pretty(&wfo).unwrap_or_default());
        } else {
            print_sim_summary("BASELINE v3.2.1 (Pre-Refinement)", &baseline_rep);
            println!("\n=== WALK-FORWARD (IS -> OOS) MULTI-CYCLE FOLDS ===");
            for f in &wfo.folds {
                println!(
                    "  Fold #{} [IS {} -> OOS {}]: Selected={} | IS={:+.2}% (DD {:.2}%, Score {:.3}) | OOS={:+.2}% vs VNI {:+.2}% (Alpha {:+.2}%, DD {:.2}%, PF {:.2})",
                    f.fold_index,
                    f.is_period,
                    f.oos_period,
                    f.selected_candidate_id,
                    f.is_return_pct,
                    f.is_max_dd_pct,
                    f.is_objective_score,
                    f.oos_return_pct,
                    f.oos_vnindex_return_pct,
                    f.oos_alpha_pct,
                    f.oos_max_dd_pct,
                    f.oos_profit_factor,
                );
            }
            let st = &wfo.stitched_oos_summary;
            println!(
                "\n=== STITCHED CONTINUOUS SINGLE-ACCOUNT OOS ({} -> {}) ===",
                st.start_date, st.end_date
            );
            println!(
                "  Stitched OOS Ret={:+.2}% (CAGR {:.2}%, MaxDD {:.2}%, Sharpe {:.2}, Calmar {:.2}, PF {:.2}, Trades={}) vs VNI {:+.2}% (CAGR {:.2}%, DD {:.2}%) | Alpha={:+.2}%",
                st.total_return_pct,
                st.cagr_pct,
                st.max_drawdown_pct,
                st.sharpe_ratio,
                st.calmar_ratio,
                st.profit_factor,
                st.total_closed_trades,
                st.vnindex_return_pct,
                st.vnindex_cagr_pct,
                st.vnindex_max_drawdown_pct,
                st.alpha_vs_vnindex_pct,
            );
            println!(
                "\n=== CANDIDATE RANKINGS (Zero-Snooping IS WFO Score + OOS Validation + Full 2010 -> 2026) ==="
            );
            for r in &wfo.candidate_rankings {
                let tag = if r.is_ablation_control {
                    " [ABLATION]"
                } else {
                    ""
                };
                println!(
                    "  {}{} | ISWins={}/4 ISWFOScore={:.3} | OOSScore={:.3} MeanOOSAlpha={:+.2}% WorstOOSDD={:.2}% | 16yRet={:+.2}% CAGR={:.2}% MaxDD={:.2}% PF={:.2}",
                    r.candidate_id,
                    tag,
                    r.folds_won_in_sample,
                    r.composite_wfo_score,
                    r.mean_oos_objective_score,
                    r.mean_oos_alpha_pct,
                    r.worst_oos_dd_pct,
                    r.full_16y_return_pct,
                    r.full_16y_cagr_pct,
                    r.full_16y_max_dd_pct,
                    r.full_16y_profit_factor,
                );
            }
            println!();
            print_sim_summary(
                &format!("WINNING UNIFIED ({})", wfo.winning_candidate.candidate_id),
                &winning_rep,
            );
            println!(
                "\n  [Slippage Stress 15 bps/leg]: Ret={:+.2}% | CAGR {:.2}% | MaxDD {:.2}% | Sharpe {:.2} | PF {:.2} | Trades={}",
                stress_15bps_rep.total_return_pct,
                stress_15bps_rep.cagr_pct,
                stress_15bps_rep.max_drawdown_pct,
                stress_15bps_rep.sharpe_ratio,
                stress_15bps_rep.profit_factor,
                stress_15bps_rep.total_closed_trades,
            );
        }
        return ExitCode::SUCCESS;
    }

    let rep = sim.run(&base_cfg);
    if let Some(ref dir) = out_dir {
        let _ = std::fs::create_dir_all(dir);
        let fname = if want_baseline {
            "baseline_v321_report.json"
        } else {
            "autonomous_sim_report.json"
        };
        let _ = std::fs::write(
            dir.join(fname),
            serde_json::to_string_pretty(&rep).unwrap_or_default(),
        );
    }
    if want_json {
        println!("{}", serde_json::to_string_pretty(&rep).unwrap_or_default());
    } else {
        let title = if want_baseline {
            "BASELINE v3.2.1 (Pre-Refinement)"
        } else {
            "UNIFIED VN MASTER-SERVANT"
        };
        print_sim_summary(title, &rep);
    }
    ExitCode::SUCCESS
}

fn print_sim_summary(title: &str, rep: &sumi_core::backtest::AutonomousSimReport) {
    println!(
        "=== AutonomousTraderSim [{title}] ({} -> {}) ===",
        rep.start_date, rep.end_date
    );
    println!(
        "  NAV: {:.0} VND -> {:.0} VND ({:+.2}% | CAGR {:.2}% | MaxDD {:.2}% | Sharpe {:.2} | Calmar {:.2})",
        rep.initial_cash_vnd,
        rep.final_nav_vnd,
        rep.total_return_pct,
        rep.cagr_pct,
        rep.max_drawdown_pct,
        rep.sharpe_ratio,
        rep.calmar_ratio,
    );
    println!(
        "  VNINDEX Benchmark: {:+.2}% | CAGR {:.2}% | MaxDD {:.2}%",
        rep.vnindex_total_return_pct, rep.vnindex_cagr_pct, rep.vnindex_max_drawdown_pct
    );
    println!(
        "  Trades: {} | WR: {:.1}% | PF: {:.2} | ExpR: {:+.2}R | Fees+Tax: {:.0} VND | Lô2: {} | Lô3: {} | Rescue1/2: {} | FloorLockDelays: {}",
        rep.total_closed_trades,
        rep.win_rate_pct,
        rep.profit_factor,
        rep.expectancy_r,
        rep.total_fees_and_taxes_vnd,
        rep.total_tranche_2_adds,
        rep.total_tranche_3_adds,
        rep.total_rescue_half_cuts,
        rep.total_floor_lock_delays,
    );
    println!(
        "  Positions: avg={:.2}, max={} | PIT Quarters={}",
        rep.avg_concurrent_positions, rep.max_concurrent_positions_reached, rep.pit_quarter_count
    );
    for pq in &rep.sample_pit_quarters {
        println!("    PIT {pq}");
    }
    println!("  5-Cycle Scorecard:");
    for c in &rep.cycle_scores {
        println!(
            "    [{}] {}..{}: Ret={:+.2}% (CAGR {:+.2}%, DD {:.2}%) vs VNI {:+.2}% (DD {:.2}%) | Alpha={:+.2}% | Trades={} WR={:.1}% PF={:.2} AvgPos={:.2} CashDays={:.0}% FloorLocks={}",
            c.cycle_code,
            c.start_date,
            c.end_date,
            c.cycle_return_pct,
            c.cagr_pct,
            c.max_drawdown_pct,
            c.vnindex_return_pct,
            c.vnindex_max_drawdown_pct,
            c.alpha_vs_vnindex_pct,
            c.closed_trades,
            c.win_rate_pct,
            c.profit_factor,
            c.avg_active_positions,
            c.pct_days_in_cash_defense,
            c.floor_lock_events,
        );
    }
}

fn compact_sim_report_json(rep: &sumi_core::backtest::AutonomousSimReport) -> serde_json::Value {
    let mut highlights: Vec<_> = rep
        .journal
        .iter()
        .filter(|j| {
            j.action_kind == "FLOOR_LOCK_BLOCKED"
                || j.action_kind == "ADD_LO_3"
                || j.action_kind == "PARTIAL_TP_50"
                || j.action_kind == "RESCUE_CUT_SETTLED"
        })
        .take(24)
        .collect();
    if highlights.len() < 24 {
        for j in rep.journal.iter().step_by((rep.journal.len() / 16).max(1)) {
            if highlights.len() >= 32 {
                break;
            }
            if !highlights.iter().any(|h| h.seq == j.seq) {
                highlights.push(j);
            }
        }
    }
    highlights.sort_by_key(|j| j.seq);
    serde_json::json!({
        "config": rep.config,
        "startDate": rep.start_date,
        "endDate": rep.end_date,
        "totalSessions": rep.total_sessions,
        "initialCashVnd": rep.initial_cash_vnd,
        "finalNavVnd": rep.final_nav_vnd,
        "finalCashVnd": rep.final_cash_vnd,
        "totalReturnPct": rep.total_return_pct,
        "cagrPct": rep.cagr_pct,
        "maxDrawdownPct": rep.max_drawdown_pct,
        "sharpeRatio": rep.sharpe_ratio,
        "sortinoRatio": rep.sortino_ratio,
        "calmarRatio": rep.calmar_ratio,
        "vnindexTotalReturnPct": rep.vnindex_total_return_pct,
        "vnindexCagrPct": rep.vnindex_cagr_pct,
        "vnindexMaxDrawdownPct": rep.vnindex_max_drawdown_pct,
        "totalClosedTrades": rep.total_closed_trades,
        "winRatePct": rep.win_rate_pct,
        "profitFactor": rep.profit_factor,
        "expectancyR": rep.expectancy_r,
        "totalFeesAndTaxesVnd": rep.total_fees_and_taxes_vnd,
        "totalTranche2Adds": rep.total_tranche_2_adds,
        "totalTranche3Adds": rep.total_tranche_3_adds,
        "totalRescueHalfCuts": rep.total_rescue_half_cuts,
        "totalFloorLockDelays": rep.total_floor_lock_delays,
        "avgConcurrentPositions": rep.avg_concurrent_positions,
        "maxConcurrentPositionsReached": rep.max_concurrent_positions_reached,
        "playbookTradeCounts": rep.playbook_trade_counts,
        "cycleScores": rep.cycle_scores,
        "pitQuarterCount": rep.pit_quarter_count,
        "samplePitQuarters": rep.sample_pit_quarters,
        "sampleJournalHighlights": highlights,
    })
}

fn build_acceptance_summary_json(
    baseline_rep: &sumi_core::backtest::AutonomousSimReport,
    winning_rep: &sumi_core::backtest::AutonomousSimReport,
    stress_15bps_rep: &sumi_core::backtest::AutonomousSimReport,
    wfo: &sumi_core::backtest::MultiCycleWalkForwardReport,
) -> serde_json::Value {
    serde_json::json!({
        "asOfDate": winning_rep.end_date,
        "marketFocus": "100% Vietnam Stock Market (HOSE, HNX, UPCOM + VN30F1M)",
        "legacyV321Baseline": compact_sim_report_json(baseline_rep),
        "winningUnifiedMasterServant": compact_sim_report_json(winning_rep),
        "slippage15BpsStressSummary": {
            "slippageBps": stress_15bps_rep.config.slippage_bps,
            "finalNavVnd": stress_15bps_rep.final_nav_vnd,
            "totalReturnPct": stress_15bps_rep.total_return_pct,
            "cagrPct": stress_15bps_rep.cagr_pct,
            "maxDrawdownPct": stress_15bps_rep.max_drawdown_pct,
            "sharpeRatio": stress_15bps_rep.sharpe_ratio,
            "calmarRatio": stress_15bps_rep.calmar_ratio,
            "profitFactor": stress_15bps_rep.profit_factor,
            "totalClosedTrades": stress_15bps_rep.total_closed_trades,
            "totalFeesAndTaxesVnd": stress_15bps_rep.total_fees_and_taxes_vnd,
            "cycleScores": stress_15bps_rep.cycle_scores,
        },
        "multiCycleWalkForward": wfo,
    })
}

fn print_help() {
    println!(
        "Sumi Supercharts v{} — Headless QMV KT01 CLI & MCP Server\n\
         \n\
         COMMANDS:\n\
           sumi mcp | --mcp-serve                                Start JSON-RPC 2.0 stdio MCP server (19 tools)\n\
           sumi autonomous-sim [--baseline | --wfo]              Run 1-account VND multi-cycle simulator (2010 -> 2026)\n\
                               [--db <path>] [--out-dir <dir>] [--cash 1000000000] [--json]\n\
           sumi bridge status [--json]                           Inspect read-only Yumeko SQLite bridge & as_of dates\n\
           sumi sync [--status | --now [--folder <dir>]          Cross-device Workspace Sync (.sumi.json LWW + SHA-256)\n\
                     | --export <path> | --import <path>] [--json]\n\
           sumi kt01 --symbol <TICKER> [--as-of YYYY-MM-DD]      Evaluate KT01 Confirmation Gate\n\
                     [--export] [--json] [--no-dropzone]\n\
           sumi screen [--scope ALL_VN|PIT_DT1_DT2|PIT_DT1|QMV60|QMV30] Run MTF 1W+1D 135-signal + PIT + QMV screener\n\
                       [--signal id1,id2] [--min-health 20] [--only-money-in]\n\
                       [--min-tmc <f64>] [--max-pe <f64>] [--min-roe <f64>]\n\
                       [--weekly-regime uptrend|downtrend] [--as-of YYYY-MM-DD] [--limit 25]\n\
           sumi backtest --symbol <TICKER> [--preset qmv_s1]     Run VN T+2 quantitative backtest\n\
                         [--interval 1D] [--cash 500000000]\n\
           sumi breadth [--as-of YYYY-MM-DD]                     Compute Market Breadth & 4-Quadrant RRG\n\
           sumi prewarm [--intervals 5m,15m,30m,1h,1W] [--offline] Pre-warm multi-timeframe priority universe",
        env!("CARGO_PKG_VERSION")
    );
}
