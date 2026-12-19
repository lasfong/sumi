//! Headless Sumi Supercharts v4.0.0 CLI & 24-Tool MCP Server (`sumi`).
#![recursion_limit = "256"]
//!
//! Usage:
//!   sumi mcp | --mcp-serve
//!   sumi sync-eod [--scope ALL_VN|QMV60|QMV30|HOSE|HNX|UPCOM] [--bars 200] [--max-symbols 1500] [--sync-bctc] [--refresh-catalog] [--with-derivatives-intraday] [--offline] [--db <path>] [--use-repo-cache] [--json]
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
    build_autonomous_trader_sim_from_store_with_options, compute_breadth_rrg_headless,
    export_kt01_headless, run_backtest_headless, run_mtf_screen_headless,
};
use sumi_cli::mcp::run_stdio_mcp_server;
use sumi_cli::sync_cmd::{
    sync_export_headless, sync_folder_now_headless, sync_import_headless, sync_status_headless,
};
use sumi_yumeko_bridge::{YumekoReadOnlyBridge, render_kt01_markdown};

fn main() -> ExitCode {
    sumi_data::ensure_rustls_crypto_provider();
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
            if has_flag(&args[2..], &["--readonly"]) {
                // SAFETY: set once at single-threaded CLI startup before spawning any threads.
                unsafe {
                    std::env::set_var("SUMI_MCP_READONLY", "1");
                }
            }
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
        "sync-eod" => run_sync_eod_cmd(&args[2..]),
        "sync-pit-bctc" => run_sync_pit_bctc_cmd(&args[2..]),
        "sync-portfolio" => run_sync_portfolio_cmd(&args[2..]),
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
    let want_json = has_flag(args, &["--json"]);
    let max_tickers =
        flag_val(args, &["--max-tickers", "--limit"]).and_then(|s| s.parse::<usize>().ok());
    let min_bars = flag_val(args, &["--min-bars"])
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(300);
    let iv_str = flag_val(args, &["--intervals"]).unwrap_or_else(|| "5m,15m,30m,1h,1W".to_owned());

    let db_path = resolve_cli_market_db_path(args);
    if !want_json {
        eprintln!("  [db] {}", db_path.display());
    }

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

fn default_cli_market_db_path() -> PathBuf {
    sumi_cli::engine::default_market_db_path()
}

fn resolve_cli_market_db_path(args: &[String]) -> PathBuf {
    if let Some(explicit) = flag_val(args, &["--db"]) {
        return PathBuf::from(explicit);
    }
    if has_flag(args, &["--use-repo-cache"]) {
        return PathBuf::from("data/cache/sumi_market.db");
    }
    default_cli_market_db_path()
}

fn run_sync_eod_cmd(args: &[String]) -> ExitCode {
    if has_flag(args, &["--help", "-h"]) {
        println!(
            "Usage: sumi sync-eod [--scope ALL_VN|QMV60|QMV30|HOSE|HNX|UPCOM] [--bars 200] [--max-symbols 1500] [--sync-bctc|--no-sync-bctc] [--refresh-catalog] [--with-derivatives-intraday] [--offline] [--db <path>] [--use-repo-cache] [--cash 1000000000] [--json]"
        );
        return ExitCode::SUCCESS;
    }
    let want_json = has_flag(args, &["--json"]);
    let offline_only = has_flag(args, &["--offline"]);
    let sync_bctc_opt = if has_flag(args, &["--no-sync-bctc"]) {
        Some(false)
    } else if has_flag(args, &["--sync-bctc"]) {
        Some(true)
    } else {
        None
    };
    let refresh_catalog = has_flag(args, &["--refresh-catalog"]);
    let with_deriv_intraday = has_flag(args, &["--with-derivatives-intraday"]);
    let scope = flag_val(args, &["--scope"]).unwrap_or_else(|| "ALL_VN".to_owned());
    let bars_per_symbol = flag_val(args, &["--bars"])
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(200);
    let max_symbols = flag_val(args, &["--max-symbols"])
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(1_500);
    let cash = flag_val(args, &["--cash"])
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(1_000_000_000.0);
    let db_path = resolve_cli_market_db_path(args);
    if !want_json {
        eprintln!("  [db] {}", db_path.display());
    }

    let store = match sumi_data::SqliteMarketStore::open(&db_path) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("Market DB open error ({}): {err}", db_path.display());
            return ExitCode::FAILURE;
        }
    };

    let (sync_report, deriv_intraday_report) = if offline_only {
        let healed = store.heal_post_dividend_spliced_series().unwrap_or(0);
        let hydrated = sumi_data::maybe_auto_hydrate_bundled_pit_bctc(&store).unwrap_or(0);
        let pit_rows = store.count_pit_quarterly_fundamentals().unwrap_or(0);
        let now_ms = chrono::Utc::now().timestamp_millis();
        let (exp_ymd, _) = sumi_data::latest_expected_vn_trading_session_ms(now_ms);
        let vni_ymd = sumi_data::SymbolKey::new("HOSE", "VNINDEX")
            .ok()
            .and_then(|vk| {
                store
                    .query_bars(
                        &sumi_data::SeriesKey::new(
                            &vk,
                            sumi_data::Interval::D1,
                            sumi_data::Adjustment::Splits,
                        ),
                        sumi_data::BarQueryMode::Init,
                        1,
                    )
                    .ok()
            })
            .and_then(|p| {
                p.bars
                    .last()
                    .map(|b| sumi_data::format_ymd_utc(b.timestamp))
            });
        (
            sumi_data::EodSyncReport {
                scope,
                expected_session_date: exp_ymd,
                vnindex_latest_date: vni_ymd,
                vn30_latest_date: None,
                master_clock_synced: false,
                candidate_equities: store.stats().map(|s| s.total_symbols).unwrap_or(0),
                splits_synced_symbols: 0,
                splits_bars_written: 0,
                unadjusted_synced_symbols: 0,
                unadjusted_bars_written: 0,
                failed_symbols: 0,
                healed_post_dividend_bars: healed,
                pit_bctc_rows_upserted: hydrated,
                total_pit_bctc_rows: pit_rows,
                elapsed_ms: 0,
            },
            None,
        )
    } else {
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
        let provider = std::sync::Arc::new(sumi_data::TradingViewFeed::new(
            sumi_data::TradingViewConfig::default(),
        ));
        let svc = sumi_data::MarketDataService::new(
            provider,
            store.clone(),
            sumi_data::CachePolicy::default(),
        );
        let auto_sync_bctc = sync_bctc_opt.unwrap_or_else(|| {
            sumi_data::should_auto_sync_seasonal_pit_bctc(
                svc.store(),
                chrono::Utc::now().timestamp_millis(),
            )
        });
        let eod_cfg = sumi_data::EodSyncConfig {
            scope,
            num_bars: bars_per_symbol,
            max_symbols,
            include_pit_bctc_check: true,
            sync_pit_bctc_online: auto_sync_bctc,
            refresh_universe_catalog: refresh_catalog,
            ..sumi_data::EodSyncConfig::default()
        };
        match rt.block_on(async move {
            let rep = sumi_data::run_vn_eod_sync_pipeline(&svc, &eod_cfg, |prog| {
                if !want_json {
                    eprintln!(
                        "  [sync-eod:{}] {}/{} ({} bars) — {}",
                        prog.phase,
                        prog.completed,
                        prog.total,
                        prog.updated_bars,
                        prog.current_ticker
                    );
                }
            })
            .await?;
            let deriv_rep = if with_deriv_intraday {
                if !want_json {
                    eprintln!("  [sync-eod:derivatives_intraday] HNX:VN30F1! (4h, 1h, 15m, 5m)");
                }
                let d_cfg = sumi_data::PrewarmConfig {
                    tickers: vec!["HNX:VN30F1!".to_owned()],
                    intervals: vec![
                        sumi_data::Interval::H4,
                        sumi_data::Interval::H1,
                        sumi_data::Interval::M15,
                        sumi_data::Interval::M5,
                    ],
                    min_bars_per_series: 3_000,
                    adjustment: sumi_data::Adjustment::Splits,
                };
                Some(sumi_data::prewarm_priority_universe(&svc, &d_cfg).await?)
            } else {
                None
            };
            Ok::<_, sumi_data::DataError>((rep, deriv_rep))
        }) {
            Ok(pair) => pair,
            Err(err) => {
                eprintln!("EOD sync error: {err}");
                return ExitCode::FAILURE;
            }
        }
    };
    let db_stats_opt = store.stats().ok();
    let vni_last_bar_sig = sumi_data::SymbolKey::new("HOSE", "VNINDEX")
        .ok()
        .and_then(|vk| {
            store
                .query_bars(
                    &sumi_data::SeriesKey::new(
                        &vk,
                        sumi_data::Interval::D1,
                        sumi_data::Adjustment::Splits,
                    ),
                    sumi_data::BarQueryMode::Init,
                    1,
                )
                .ok()
        })
        .and_then(|p| p.bars.last().copied())
        .map(|b| {
            format!(
                "{}:{}:{}:{}:{}:{}",
                b.timestamp,
                b.open.to_bits(),
                b.high.to_bits(),
                b.low.to_bits(),
                b.close.to_bits(),
                b.volume.to_bits()
            )
        })
        .unwrap_or_default();
    drop(store);

    let use_qmv_real = parse_use_yumeko_qmv_real_flag(args);
    let yumeko_mtime_ns = {
        let bridge = sumi_yumeko_bridge::YumekoReadOnlyBridge::discover_default();
        let p = bridge.sqlite_path();
        let mut wal_os = p.as_os_str().to_os_string();
        wal_os.push("-wal");
        let wal_p = PathBuf::from(wal_os);
        let mt_main = std::fs::metadata(p)
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0_u128, |d| d.as_nanos());
        let mt_wal = std::fs::metadata(&wal_p)
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0_u128, |d| d.as_nanos());
        mt_main.max(mt_wal)
    };
    let sim_cache_fingerprint = format!(
        "v1|db={}|vni={}|series={}|bars={}|pit={}|cash_bits={}|qmv_flag={:?}|y_mtime={}",
        db_path.display(),
        vni_last_bar_sig,
        db_stats_opt.as_ref().map_or(0, |s| s.total_series),
        db_stats_opt.as_ref().map_or(0, |s| s.total_bars),
        sync_report.total_pit_bctc_rows,
        cash.to_bits(),
        use_qmv_real,
        yumeko_mtime_ns
    );
    let sim_cache_path = db_path
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."))
        .join("t1_order_sheet_cache_v1.json");
    let zero_equity_delta = sync_report.splits_synced_symbols == 0
        && sync_report.unadjusted_synced_symbols == 0
        && sync_report.healed_post_dividend_bars == 0
        && sync_report.pit_bctc_rows_upserted == 0;

    #[derive(serde::Serialize, serde::Deserialize)]
    struct T1OrderSheetSimCache {
        fingerprint: String,
        report: sumi_core::backtest::AutonomousSimReport,
    }

    let cached_sim_opt = if zero_equity_delta {
        std::fs::read_to_string(&sim_cache_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<T1OrderSheetSimCache>(&raw).ok())
            .filter(|c| c.fingerprint == sim_cache_fingerprint)
            .map(|c| c.report)
    } else {
        None
    };

    let live_sim_opt = match cached_sim_opt {
        Some(rep) => Some(rep),
        None => {
            let computed = build_autonomous_trader_sim_from_store_with_options(
                Some(&db_path),
                sumi_core::scanner::PitQuarterConfig::default(),
                use_qmv_real,
            )
            .ok()
            .map(|sim| {
                sim.run(&sumi_core::backtest::AutonomousSimConfig {
                    initial_cash_vnd: cash,
                    end_ymd: (2099, 12, 31),
                    ..sumi_core::backtest::AutonomousSimConfig::default()
                })
            });
            if sync_report.master_clock_synced
                && let Some(ref rep) = computed
                && let Ok(serialized) = serde_json::to_string(&T1OrderSheetSimCache {
                    fingerprint: sim_cache_fingerprint,
                    report: rep.clone(),
                })
            {
                let tmp_cache = sim_cache_path.with_extension("json.tmp");
                if std::fs::write(&tmp_cache, serialized).is_ok() {
                    let _ = std::fs::rename(&tmp_cache, &sim_cache_path);
                }
            }
            computed
        }
    };

    if want_json {
        let payload = serde_json::json!({
            "eodSync": sync_report,
            "derivativesIntradayPrewarm": deriv_intraday_report,
            "liveAsOfDate": live_sim_opt.as_ref().map(|r| &r.end_date),
            "nineBallCeiling": live_sim_opt.as_ref().map(|r| &r.latest_nine_ball_ceiling),
            "guardChangeAlert": live_sim_opt.as_ref().map(|r| r.latest_guard_change_alert),
            "dt3Overheat": live_sim_opt.as_ref().map(|r| r.latest_dt3_overheat),
            "leadingBall": live_sim_opt.as_ref().map(|r| &r.latest_leading_ball),
            "bbs20Pct": live_sim_opt.as_ref().map(|r| r.latest_bbs20_pct),
            "indexBreadthDivergence": live_sim_opt.as_ref().map(|r| r.latest_index_breadth_divergence),
            "qmvRealEnabled": live_sim_opt.as_ref().map(|r| r.qmv_real_enabled),
            "qmvRealSymbolCount": live_sim_opt.as_ref().map(|r| r.qmv_real_symbol_count),
            "availableCashT1Vnd": live_sim_opt.as_ref().map(|r| r.available_cash_t1_vnd),
            "armedNextSessionOrders": live_sim_opt.as_ref().map(|r| &r.armed_next_session_orders),
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&payload).unwrap_or_default()
        );
    } else {
        println!("=== Đồng Bộ Chốt Phiên 15:05 (Sumi EOD Pipeline) ===");
        println!(
            "  VNINDEX Master Clock: {} (Expected: {})",
            sync_report.vnindex_latest_date.as_deref().unwrap_or("—"),
            sync_report.expected_session_date
        );
        println!(
            "  Synced Equities:      Splits={} ({} bars) | Unadjusted={} ({} bars) | Candidates={} | Failed={}",
            sync_report.splits_synced_symbols,
            sync_report.splits_bars_written,
            sync_report.unadjusted_synced_symbols,
            sync_report.unadjusted_bars_written,
            sync_report.candidate_equities,
            sync_report.failed_symbols
        );
        println!(
            "  Self-Heal & PIT BCTC: HealedBars={} | PitRows={} (+{}) | Elapsed={}ms",
            sync_report.healed_post_dividend_bars,
            sync_report.total_pit_bctc_rows,
            sync_report.pit_bctc_rows_upserted,
            sync_report.elapsed_ms
        );
        if let Some(ref d_rep) = deriv_intraday_report {
            println!(
                "  VN30F1! Intraday:     Requested={} | Warm={} | Fetched={} | CachedBars={} | Failed={}",
                d_rep.requested_series,
                d_rep.already_warm_series,
                d_rep.fetched_series,
                d_rep.total_bars_cached,
                d_rep.failed_series
            );
        }
        if let Some(ref rep) = live_sim_opt {
            print_armed_t1_order_sheet(rep);
        }
    }
    if !sync_report.master_clock_synced {
        eprintln!(
            "CẢNH BÁO: Master Clock (HOSE:VNINDEX) chưa đồng bộ — không ghi t1_order_sheet_cache_v1.json; thử lại khi có mạng."
        );
        return ExitCode::from(3);
    }
    ExitCode::SUCCESS
}

fn print_armed_t1_order_sheet(rep: &sumi_core::backtest::AutonomousSimReport) {
    println!(
        "\n=== Tờ Lệnh Sáng T+1 (Sau chốt phiên {} · 9 Bóng `{}` · Sức mua T+1: {:.0} VND) ===",
        rep.end_date, rep.latest_nine_ball_ceiling, rep.available_cash_t1_vnd
    );
    if rep.armed_next_session_orders.is_empty() {
        println!("  (Không có lệnh chờ khớp hoặc vị thế mở cho sáng T+1 — Cầm tiền quan sát)");
        return;
    }
    for ord in &rep.armed_next_session_orders {
        let chase_str = ord
            .raw_max_ato_chase_vnd
            .map_or_else(|| "—".to_owned(), |c| format!("≤ {c:.0}đ"));
        println!(
            "  #{:02} [{} · {}] {:<9} ({} · {}) | {} | Giá {:.0}đ (Trần ATO {}) | SL {:.0}đ | TP {:.0}đ",
            ord.priority_rank,
            ord.side,
            ord.action_kind,
            ord.ticker,
            ord.pit_money_tier,
            ord.playbook,
            ord.tranche_label,
            ord.raw_order_price_vnd,
            chase_str,
            ord.raw_stop_loss_vnd,
            ord.raw_target_price_vnd,
        );
        println!("       ↳ {}", ord.rationale_vi);
    }
}

fn parse_use_yumeko_qmv_real_flag(args: &[String]) -> Option<bool> {
    if has_flag(args, &["--no-yumeko-qmv-real", "--local-proxy-only"]) {
        Some(false)
    } else if has_flag(args, &["--use-yumeko-qmv-real"]) {
        Some(true)
    } else {
        None
    }
}

fn run_sync_pit_bctc_cmd(args: &[String]) -> ExitCode {
    if has_flag(args, &["--help", "-h"]) {
        println!(
            "Usage: sumi sync-pit-bctc [--csv <path>] [--recompute-csv <path>] [--upgrade-db] [--seed-db <path>] [--db <path>] [--use-repo-cache] [--out-csv <path>] [--from-year 2005] [--to-year 2026] [--no-gap-fill] [--json]"
        );
        return ExitCode::SUCCESS;
    }
    let want_json = has_flag(args, &["--json"]);
    let csv_in = flag_val(args, &["--csv"]).map(PathBuf::from);
    let recompute_csv_in = flag_val(args, &["--recompute-csv"]).map(PathBuf::from);
    let seed_db_in = flag_val(args, &["--seed-db"]).map(PathBuf::from);
    let want_upgrade_db = has_flag(args, &["--upgrade-db"]) || seed_db_in.is_some();
    let db_path = resolve_cli_market_db_path(args);
    if !want_json {
        eprintln!("  [db] {}", db_path.display());
    }

    let out_csv = flag_val(args, &["--out-csv"])
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from("data/raw/bctc").join(sumi_data::DEFAULT_PIT_BCTC_CSV_FILENAME)
        });
    let from_year = flag_val(args, &["--from-year"])
        .and_then(|s| s.parse::<i32>().ok())
        .unwrap_or(2005);
    let to_year = flag_val(args, &["--to-year"])
        .and_then(|s| s.parse::<i32>().ok())
        .unwrap_or(2026);
    let skip_gap_fill = has_flag(args, &["--no-gap-fill"]);

    let store = match sumi_data::SqliteMarketStore::open(&db_path) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("Market DB open error ({}): {err}", db_path.display());
            return ExitCode::FAILURE;
        }
    };

    let explicit_year_window = has_flag(args, &["--from-year", "--to-year", "--online"]);
    if want_upgrade_db {
        match sumi_data::upgrade_and_seed_market_store(
            &store,
            seed_db_in.as_deref(),
            csv_in.as_deref(),
        ) {
            Ok((merged_rows, pit_upserted)) if !explicit_year_window => {
                let pit_rows = store.count_pit_quarterly_fundamentals().unwrap_or(0);
                let pit_with_vas = store.count_pit_fundamentals_with_raw_vas().unwrap_or(0);
                if want_json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "dbPath": db_path.display().to_string(),
                            "schemaVersion": 4,
                            "mergedRows": merged_rows,
                            "pitUpserted": pit_upserted,
                            "totalPitRows": pit_rows,
                            "pitRowsWithRawVas": pit_with_vas,
                        }))
                        .unwrap_or_default()
                    );
                } else {
                    println!(
                        "=== Sumi Market DB Upgrade Complete ({}) ===\n  SCHEMA_VERSION = 4 | Merged = {} | PIT BCTC rows = {} (+{}, raw VAS = {})",
                        db_path.display(),
                        merged_rows,
                        pit_rows,
                        pit_upserted,
                        pit_with_vas
                    );
                }
                return ExitCode::SUCCESS;
            }
            Ok((merged_rows, pit_upserted)) => {
                if !want_json {
                    eprintln!(
                        "  [upgrade-db] preflight complete (merged={merged_rows}, seed_upserted={pit_upserted}); continuing online 6-shard BCTC sync ({from_year}..{to_year})"
                    );
                }
            }
            Err(err) => {
                eprintln!("Market DB upgrade error ({}): {err}", db_path.display());
                return ExitCode::FAILURE;
            }
        }
    }

    if let Some(recomp_path) = recompute_csv_in {
        return match sumi_data::recompute_pit_bctc_csv_and_hydrate(&recomp_path, &store) {
            Ok(summary) => {
                if want_json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&summary).unwrap_or_default()
                    );
                } else {
                    println!("=== Sumi PIT Quarterly BCTC Recompute & Freeze ===");
                    println!(
                        "  Frozen CSV:      {} (SHA-256: {})",
                        summary.csv_path, summary.csv_sha256
                    );
                    if let Some(ref mp) = summary.manifest_path {
                        println!("  SHA-256 Manifest:{mp}");
                    }
                    println!("  Target DB:       {}", summary.db_path);
                    println!(
                        "  Hydrated rows:   {} ({} symbols | EPS YoY={} | ROE={})",
                        summary.db_rows_upserted,
                        summary.distinct_symbols,
                        summary.records_with_eps_yoy,
                        summary.records_with_roe
                    );
                }
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("PIT BCTC CSV recompute error: {err}");
                return ExitCode::FAILURE;
            }
        };
    }

    if let Some(csv_path) = csv_in {
        return match sumi_data::import_pit_bctc_csv_to_store(&csv_path, &store) {
            Ok(summary) => {
                if want_json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&summary).unwrap_or_default()
                    );
                } else {
                    println!("=== Sumi PIT Quarterly BCTC Offline Import ===");
                    println!(
                        "  CSV source:      {} (SHA-256: {})",
                        summary.csv_path, summary.csv_sha256
                    );
                    if let Some(ref mp) = summary.manifest_path {
                        println!("  Manifest check:  VERIFIED ({mp})");
                    }
                    println!("  Target DB:       {}", summary.db_path);
                    println!(
                        "  Hydrated rows:   {} ({} symbols | EPS YoY={} | ROE={})",
                        summary.db_rows_upserted,
                        summary.distinct_symbols,
                        summary.records_with_eps_yoy,
                        summary.records_with_roe
                    );
                }
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("PIT BCTC CSV import error: {err}");
                ExitCode::FAILURE
            }
        };
    }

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

    let cfg = sumi_data::PitBctcSyncConfig {
        from_year,
        to_year,
        out_csv_path: out_csv,
        enable_targeted_gap_fill: !skip_gap_fill,
        ..sumi_data::PitBctcSyncConfig::default()
    };

    rt.block_on(async move {
        match sumi_data::sync_pit_bctc_online(&store, &cfg).await {
            Ok(summary) => {
                if want_json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&summary).unwrap_or_default()
                    );
                } else {
                    println!(
                        "=== Sumi PIT Quarterly BCTC Sync & Freeze ({from_year} -> {to_year}) ==="
                    );
                    println!("  Frozen CSV:      {}", summary.csv_path);
                    if let Some(ref mp) = summary.manifest_path {
                        println!("  SHA-256 Manifest:{mp}");
                    }
                    println!("  CSV SHA-256:     {}", summary.csv_sha256);
                    println!("  Target DB:       {}", summary.db_path);
                    println!(
                        "  Hydrated rows:   {} ({} symbols | EPS YoY={} | ROE={})",
                        summary.db_rows_upserted,
                        summary.distinct_symbols,
                        summary.records_with_eps_yoy,
                        summary.records_with_roe
                    );
                    println!("  Source counts:   {:?}", summary.source_breakdown);
                }
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("PIT BCTC online sync error: {err}");
                ExitCode::FAILURE
            }
        }
    })
}

fn run_autonomous_sim_cmd(args: &[String]) -> ExitCode {
    if has_flag(args, &["--help", "-h"]) {
        println!(
            "Usage: sumi autonomous-sim [--wfo] [--baseline] [--db <path>] [--out-dir <dir>] [--cash <vnd>] [--json]"
        );
        return ExitCode::SUCCESS;
    }
    let want_baseline = has_flag(args, &["--baseline"]);
    let want_wfo = has_flag(args, &["--wfo"]);
    let want_json = has_flag(args, &["--json"]);
    let db_override =
        if flag_val(args, &["--db"]).is_some() || has_flag(args, &["--use-repo-cache"]) {
            Some(resolve_cli_market_db_path(args))
        } else {
            None
        };
    let out_dir = flag_val(args, &["--out-dir"]).map(PathBuf::from);
    let cash = flag_val(args, &["--cash"])
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(1_000_000_000.0);

    if out_dir.is_some() || has_flag(args, &["--heal-db"]) {
        let heal_target = db_override
            .clone()
            .unwrap_or_else(default_cli_market_db_path);
        if heal_target.is_file() {
            let _ = sumi_data::SqliteMarketStore::open(&heal_target);
        }
    }

    let sim = match build_autonomous_trader_sim_from_store_with_options(
        db_override.as_deref(),
        sumi_core::scanner::PitQuarterConfig::default(),
        parse_use_yumeko_qmv_real_flag(args),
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
        let cand_c_v321_rep = sim.run(&sumi_core::backtest::AutonomousSimConfig {
            initial_cash_vnd: cash,
            ..sumi_core::backtest::AutonomousSimConfig::v321_unified_cand_c()
        });
        let cand_a_u5_rep = sim.run(&sumi_core::backtest::AutonomousSimConfig {
            initial_cash_vnd: cash,
            u6_pit_fundamental_mode: sumi_core::backtest::PitFundamentalFilterMode::Off,
            enable_u7_index_breadth_divergence_defense: false,
            ..sumi_core::backtest::AutonomousSimConfig::default()
        });
        let ablation_ladder = sim.run_ablation_ladder(cash, &wfo.winning_config);
        if let Some(ref dir) = out_dir {
            let _ = std::fs::create_dir_all(dir);
            let _ = std::fs::write(
                dir.join("wfo_multi_cycle_report.json"),
                serde_json::to_string_pretty(&wfo).unwrap_or_default(),
            );
            let _ = std::fs::write(
                dir.join("ablation_ladder_report.json"),
                serde_json::to_string_pretty(&ablation_ladder).unwrap_or_default(),
            );
            let _ = std::fs::write(
                dir.join("baseline_v321_report.json"),
                serde_json::to_string_pretty(&baseline_rep).unwrap_or_default(),
            );
            let _ = std::fs::write(
                dir.join("cand_c_v321_report.json"),
                serde_json::to_string_pretty(&cand_c_v321_rep).unwrap_or_default(),
            );
            let _ = std::fs::write(
                dir.join("cand_a_u5_report.json"),
                serde_json::to_string_pretty(&cand_a_u5_rep).unwrap_or_default(),
            );
            let _ = std::fs::write(
                dir.join("winning_unified_report.json"),
                serde_json::to_string_pretty(&winning_rep).unwrap_or_default(),
            );
            let acceptance_json = build_acceptance_summary_json(
                &baseline_rep,
                &cand_c_v321_rep,
                &winning_rep,
                &stress_15bps_rep,
                &wfo,
                &ablation_ladder,
            );
            let _ = std::fs::write(
                dir.join("acceptance_summary_2010_2026.json"),
                serde_json::to_string_pretty(&acceptance_json).unwrap_or_default(),
            );
        }
        if want_json {
            println!("{}", serde_json::to_string_pretty(&wfo).unwrap_or_default());
        } else {
            print_sim_summary("BASELINE v3.2.1 (Pre-Refinement)", &baseline_rep);
            println!(
                "\n=== {}-STEP PROGRESSIVE ABLATION LADDER (2010 -> 2026) ===",
                ablation_ladder.steps.len()
            );
            for st_row in &ablation_ladder.steps {
                println!(
                    "  [{}] {}: NAV={:.0} VND ({:+.2}%, Δ={:+.2}%) | CAGR {:.2}% | MaxDD {:.2}% | Calmar {:.2} | PF {:.2} | Trades={} | C5={:+.2}% (Alpha {:+.2}%) | DIG2022Buys={}",
                    st_row.step_id,
                    st_row.label_vi,
                    st_row.final_nav_vnd,
                    st_row.total_return_pct,
                    st_row.delta_return_vs_prev_pct,
                    st_row.cagr_pct,
                    st_row.max_drawdown_pct,
                    st_row.calmar_ratio,
                    st_row.profit_factor,
                    st_row.total_closed_trades,
                    st_row.c5_return_pct,
                    st_row.c5_alpha_pct,
                    st_row.dig_2022_buys,
                );
            }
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
    print_armed_t1_order_sheet(rep);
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
        "availableCashT1Vnd": rep.available_cash_t1_vnd,
        "latestNineBallCeiling": rep.latest_nine_ball_ceiling,
        "latestGuardChangeAlert": rep.latest_guard_change_alert,
        "latestDt3Overheat": rep.latest_dt3_overheat,
        "latestLeadingBall": rep.latest_leading_ball,
        "latestBbs20Pct": rep.latest_bbs20_pct,
        "latestIndexBreadthDivergence": rep.latest_index_breadth_divergence,
        "qmvRealEnabled": rep.qmv_real_enabled,
        "qmvRealSymbolCount": rep.qmv_real_symbol_count,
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
        "armedNextSessionOrders": rep.armed_next_session_orders,
        "sampleJournalHighlights": highlights,
    })
}

fn build_acceptance_summary_json(
    baseline_rep: &sumi_core::backtest::AutonomousSimReport,
    cand_c_v321_rep: &sumi_core::backtest::AutonomousSimReport,
    winning_rep: &sumi_core::backtest::AutonomousSimReport,
    stress_15bps_rep: &sumi_core::backtest::AutonomousSimReport,
    wfo: &sumi_core::backtest::MultiCycleWalkForwardReport,
    ablation_ladder: &sumi_core::backtest::AblationLadderReport,
) -> serde_json::Value {
    serde_json::json!({
        "asOfDate": winning_rep.end_date,
        "marketFocus": "100% Vietnam Stock Market (HOSE, HNX, UPCOM + VN30F1M)",
        "legacyV321Baseline": compact_sim_report_json(baseline_rep),
        "candCV321Anchor": compact_sim_report_json(cand_c_v321_rep),
        "winningUnifiedMasterServant": compact_sim_report_json(winning_rep),
        "ablationLadder": ablation_ladder,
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

fn run_sync_portfolio_cmd(args: &[String]) -> ExitCode {
    if has_flag(args, &["--help", "-h", "help"]) {
        println!(
            "Usage: sumi sync-portfolio [--full] [--no-backfill] [--offline] [--db <path>] [--data-dir <path>] [--json]\n\
             \n\
             Synchronizes Read-Only Doraemi /personal/v1/portfolio/* (NAV, cash, holdings, 2021..2026\n\
             broker transactions, dividends, advisor profile) into sumi_agent_memory.sqlite, backfills\n\
             missing 1D (Splits & Unadjusted) candles, and evaluates Dual-Plane mistake forensics."
        );
        return ExitCode::SUCCESS;
    }
    let force_full = has_flag(args, &["--full", "-f"]);
    let no_backfill = has_flag(args, &["--no-backfill"]);
    let offline = has_flag(args, &["--offline"]);
    let want_json = has_flag(args, &["--json"]);
    let db_override = flag_val(args, &["--db"]).map(PathBuf::from);
    let data_dir_override = flag_val(args, &["--data-dir"]).map(PathBuf::from);

    let market_db_path = db_override.unwrap_or_else(sumi_cli::engine::default_market_db_path);
    let market_store = sumi_data::SqliteMarketStore::open(&market_db_path).ok();
    let brain_dir = sumi_agent_memory::default_agent_brain_dir(data_dir_override.as_deref());
    let mem = match sumi_agent_memory::SumiAgentMemoryStore::open(&brain_dir, None) {
        Ok(m) => m,
        Err(err) => {
            eprintln!("sumi sync-portfolio memory open error: {err}");
            return ExitCode::FAILURE;
        }
    };

    if offline {
        let as_of =
            sumi_agent_memory::utc_ms_to_ict_datetime(chrono::Utc::now().timestamp_millis())
                .date_naive()
                .format("%Y-%m-%d")
                .to_string();
        let shield = match mem.evaluate_personal_holding_shield(market_store.as_ref(), &as_of) {
            Ok(s) => s,
            Err(err) => {
                eprintln!("sumi sync-portfolio offline shield error: {err}");
                return ExitCode::FAILURE;
            }
        };
        let forensics = match mem.compute_personal_forensics(
            market_store.as_ref(),
            Some(&YumekoReadOnlyBridge::discover_default()),
            &as_of,
            true,
        ) {
            Ok(f) => f,
            Err(err) => {
                eprintln!("sumi sync-portfolio offline forensics error: {err}");
                return ExitCode::FAILURE;
            }
        };
        if want_json {
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "mode": "offline_cached",
                    "shield": shield,
                    "fingerprint": forensics.fingerprint,
                }))
                .unwrap_or_default()
            );
        } else {
            println!("{}", shield.summary_vi);
            println!(
                "  2021–2026 Campaigns: {} (Discipline Leak: -{:.1}M VND)",
                forensics.fingerprint.total_equity_campaigns,
                forensics.fingerprint.total_discipline_leak_vnd / 1_000_000.0
            );
        }
        return ExitCode::SUCCESS;
    }

    let (prev_rev, last_dt, _) = mem.last_synced_personal_meta().unwrap_or((None, None, 0));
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

    let sync_res = rt.block_on(async {
        let feed_opt = if no_backfill {
            None
        } else {
            Some(sumi_data::TradingViewFeed::new(Default::default()))
        };
        let prov_ref: Option<&dyn sumi_data::MarketDataProvider> = feed_opt
            .as_ref()
            .map(|f| f as &dyn sumi_data::MarketDataProvider);
        sumi_data::personal_gateway::sync_personal_portfolio_from_doraemi(
            None,
            prev_rev.as_deref(),
            last_dt.as_deref(),
            force_full,
            market_store.as_ref(),
            prov_ref,
        )
        .await
    });

    let bundle = match sync_res {
        Ok(b) => b,
        Err(err) => {
            eprintln!("sumi sync-portfolio error [{}]: {}", err.code, err.message);
            return ExitCode::FAILURE;
        }
    };

    let summary = match mem.persist_personal_gateway_bundle(&bundle) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("sumi sync-portfolio persist error: {err}");
            return ExitCode::FAILURE;
        }
    };
    let forensics = mem
        .compute_personal_forensics(
            market_store.as_ref(),
            Some(&YumekoReadOnlyBridge::discover_default()),
            &summary.as_of,
            true,
        )
        .ok();

    if want_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "syncSummary": summary,
                "fingerprint": forensics.as_ref().map(|f| &f.fingerprint),
            }))
            .unwrap_or_default()
        );
    } else {
        println!(
            "Synced Real Portfolio & 2021–2026 History (Read-Only, borrowed_yumeko={}):",
            summary.borrowed_from_yumeko_vault
        );
        println!(
            "  As of: {} | NAV: {:.1}M VND | Cash: {:.1}M VND | Open Holdings: {}",
            summary.as_of,
            summary.nav_vnd / 1_000_000.0,
            summary.cash_vnd / 1_000_000.0,
            summary.open_holdings_count
        );
        println!(
            "  Stored Transactions: {} (pages_fetched={}, full_resync={}) | Backfilled 1D: {}",
            summary.total_transactions_stored,
            summary.pages_fetched,
            summary.full_resync_performed,
            summary.backfilled_symbols.len()
        );
        if let Some(f) = forensics {
            println!(
                "  Forensics 2021–2026: {} equity campaigns | Compliance: {:.1}% | Discipline Leak: -{:.1}M VND",
                f.fingerprint.total_equity_campaigns,
                f.fingerprint.overall_compliance_rate_pct,
                f.fingerprint.total_discipline_leak_vnd / 1_000_000.0
            );
        }
    }
    ExitCode::SUCCESS
}

fn print_help() {
    println!(
        "Sumi Supercharts v{} — Headless QMV KT01 CLI & MCP Server\n\
         \n\
         COMMANDS:\n\
           sumi mcp | --mcp-serve [--readonly]                   Start JSON-RPC 2.0 stdio MCP server (24 tools)\n\
           sumi sync-portfolio [--full] [--no-backfill]          Sync Read-Only Doraemi real portfolio & 2021–2026\n\
                               [--offline] [--db <path>] [--json] trade history + Dual-Plane mistake forensics\n\
           sumi sync-eod [--scope ALL_VN|QMV60] [--bars 200]     Sync 15:05 EOD close (VNINDEX+VN30F1! Master Clock +\n\
                         [--max-symbols 1500] [--sync-bctc]      Splits + Unadjusted + PIT BCTC check) & T+1 Order Sheet\n\
                         [--refresh-catalog] [--with-derivatives-intraday] [--use-repo-cache]\n\
           sumi sync-pit-bctc [--csv <path>] [--db <path>]       Sync 2005–2026 PIT quarterly BCTC (VNDirect Finfo v4 +\n\
                              [--out-csv <path>] [--json]        Vietcap IQ + CafeF), freeze CSV+SHA256 & hydrate SQLite\n\
           sumi autonomous-sim [--baseline | --wfo]              Run 1-account VND multi-cycle simulator (2010 -> 2026)\n\
                               [--no-yumeko-qmv-real] [--db <path>] [--out-dir <dir>] [--cash 1000000000] [--json]\n\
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

#[cfg(test)]
mod cli_path_tests {
    use super::*;

    #[test]
    fn resolve_cli_market_db_path_defaults_to_engine_canonical_and_supports_use_repo_cache() {
        let default_p = resolve_cli_market_db_path(&[]);
        assert_eq!(default_p, sumi_cli::engine::default_market_db_path());

        let repo_args = vec!["--use-repo-cache".to_owned()];
        assert_eq!(
            resolve_cli_market_db_path(&repo_args),
            PathBuf::from("data/cache/sumi_market.db")
        );

        let explicit_args = vec![
            "--use-repo-cache".to_owned(),
            "--db".to_owned(),
            "/tmp/custom_sumi_test.db".to_owned(),
        ];
        assert_eq!(
            resolve_cli_market_db_path(&explicit_args),
            PathBuf::from("/tmp/custom_sumi_test.db")
        );
    }
}
