#![warn(clippy::all, rust_2018_idioms)]

pub mod commands;
pub mod deeplink;
pub mod error;
pub mod state;
pub mod sync;
pub mod vault;
pub mod workspace_db;

use tauri::Manager;

use crate::state::{AppState, resolve_database_paths};

/// Starts the Tauri v2 Supercharts Desktop Workstation runtime.
///
/// # Panics
/// Panics if the Tauri application fails to initialize or bind its native webview window.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    sumi_data::ensure_rustls_crypto_provider();
    let cli_args: Vec<String> = std::env::args().collect();
    let initial_deeplink = deeplink::extract_deeplink_from_args(&cli_args);
    if let Some(ref url) = initial_deeplink
        && deeplink::try_forward_to_running_instance(url, None)
    {
        // Delivered to already-running Sumi instance cleanly; exit secondary process.
        return;
    }

    sumi_data::init_tracing("info");

    let app = tauri::Builder::default()
        .setup(move |app| {
            let app_data_dir = app.path().app_data_dir().ok();
            let (market_db, workspace_db) = resolve_database_paths(app_data_dir);
            let app_state = AppState::initialize(market_db, workspace_db)
                .map_err(|e| std::io::Error::other(e.to_string()))?;

            // Execute bidirectional Cloud Folder sync on launch when enabled (`W6-02`).
            sync::maybe_run_auto_sync_on_launch(
                &app_state.workspace,
                &app_state.data_dir,
                &app_state.config_dir,
            );

            // Queue CLI cold-start deep-link deterministically (drained via `take_pending_deeplink`, `W6-01`).
            if let Some(ref raw_url) = initial_deeplink
                && let Some(payload) = deeplink::parse_sumi_deeplink(raw_url)
                && let Ok(mut pending) = app_state.pending_deeplink.lock()
            {
                *pending = Some(payload);
            }

            let data_dir_for_ipc = app_state.data_dir.clone();
            let blind_worker_reaper = app_state.agent_blind_acp_worker.clone();
            let app_handle_for_cloud_pull = app.handle().clone();
            let app_handle_for_prewarm = app.handle().clone();
            let app_handle_for_rrg_prewarm = app.handle().clone();
            let app_handle_for_auto_backup = app.handle().clone();
            app.manage(app_state);

            // Wave D (`[UX-01]`): Non-blocking `+600ms` startup Doraemi `/sync/v1/status` check & auto-pull
            // (`0` window-open blocking, `0` OS launchd/cron). Emits `"sumi://cloud-sync-pulled"` on merge.
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(600)).await;
                let Some(st) = app_handle_for_cloud_pull.try_state::<AppState>() else {
                    return;
                };
                if st.offline_mode.load(std::sync::atomic::Ordering::Relaxed) {
                    return;
                }
                let replay_blind_active = {
                    let rg = st.replay.lock().await;
                    rg.as_ref().is_some_and(|rt| {
                        rt.controller.is_active()
                            && rt
                                .blind_drill
                                .as_ref()
                                .is_some_and(|b| b.enabled && !b.revealed)
                    })
                };
                if replay_blind_active {
                    return;
                }
                let transport_st = sync::inspect_doraemi_transport_status();
                if !transport_st.configured || !transport_st.ready_for_cloud_push {
                    return;
                }
                let cfg_dir = st.config_dir.clone();
                let Ok(check) = sync::doraemi_check_remote_sync_status(&cfg_dir, None).await else {
                    return;
                };
                if check.ready_for_cloud_sync && check.needs_pull {
                    let ws = st.workspace.clone();
                    let data_dir = st.data_dir.clone();
                    if let Ok(pull_res) =
                        sync::doraemi_cloud_pull_workspace(&ws, &data_dir, &cfg_dir, None).await
                    {
                        if pull_res.merged {
                            commands::sync::invalidate_runtime_caches_after_workspace_mutation(
                                &st, false,
                            )
                            .await;
                        }
                        use tauri::Emitter;
                        let _ =
                            app_handle_for_cloud_pull.emit("sumi://cloud-sync-pulled", &pull_res);
                    }
                }
            });

            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(1_500)).await;
                commands::scanner::prewarm_screener_cache_readonly(app_handle_for_prewarm).await;
            });

            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(2_200)).await;
                commands::analytics::prewarm_rrg_cache_readonly(app_handle_for_rrg_prewarm).await;
            });

            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(4_000)).await;
                let mut hourly = tokio::time::interval(std::time::Duration::from_secs(3_600));
                loop {
                    hourly.tick().await;
                    let Some(st) = app_handle_for_auto_backup.try_state::<AppState>() else {
                        break;
                    };
                    let replay_blind_active = {
                        let rg = st.replay.lock().await;
                        rg.as_ref().is_some_and(|rt| {
                            rt.controller.is_active()
                                && rt
                                    .blind_drill
                                    .as_ref()
                                    .is_some_and(|b| b.enabled && !b.revealed)
                        })
                    };
                    if replay_blind_active {
                        continue;
                    }
                    let ws = st.workspace.clone();
                    let data_dir = st.data_dir.clone();
                    let cfg_dir = st.config_dir.clone();
                    let now_ms = chrono::Utc::now().timestamp_millis();
                    let _ = tokio::task::spawn_blocking(move || {
                        let _ = sync::maybe_run_auto_daily_local_backup(
                            &ws, &data_dir, &cfg_dir, now_ms,
                        );
                    })
                    .await;
                }
            });

            tauri::async_runtime::spawn(async move {
                let mut ticker = tokio::time::interval(std::time::Duration::from_secs(60));
                loop {
                    ticker.tick().await;
                    let _ = blind_worker_reaper
                        .reap_if_idle(std::time::Duration::from_secs(300))
                        .await;
                }
            });

            deeplink::start_single_instance_ipc_listener(app.handle().clone(), data_dir_for_ipc);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            // Market Data & Live Channels
            commands::market::search_symbols,
            commands::market::resolve_symbol,
            commands::market::get_bars,
            commands::market::subscribe_bars,
            commands::market::unsubscribe_bars,
            commands::market::subscribe_quotes,
            commands::market::unsubscribe_quotes,
            commands::market::get_watchlist_snapshots,
            commands::market::get_data_status,
            commands::market::set_offline_mode,
            commands::market::import_cafef_dir,
            commands::market::sync_vn_universe_catalog,
            commands::market::sync_universe_eod,
            commands::market::refresh_priority_symbols_eod_cmd,
            commands::market::get_corporate_events,
            commands::market::get_symbol_fundamentals,
            commands::market::get_compare_series,
            commands::market::prewarm_priority_intraday,
            // Cross-Device Workspace Sync v1/v2 (Mac <-> Windows PC, .sumi.json + Folder Merge + Doraemi Cloud Sync + Dual-DB Local Backup)
            commands::sync::sync_get_status,
            commands::sync::sync_export_bundle,
            commands::sync::sync_import_bundle,
            commands::sync::sync_configure_folder,
            commands::sync::sync_folder_now,
            commands::sync::sync_get_doraemi_status,
            commands::sync::sync_doraemi_check_remote_status,
            commands::sync::sync_doraemi_push_now,
            commands::sync::sync_doraemi_pull_now,
            commands::sync::sync_doraemi_login_oauth,
            commands::sync::sync_doraemi_logout,
            commands::sync::backup_create_full_snapshot_cmd,
            commands::sync::backup_maybe_run_auto_daily_cmd,
            commands::sync::backup_list_snapshots_cmd,
            commands::sync::backup_restore_snapshot_cmd,
            commands::sync::backup_reveal_folder_cmd,
            // Workspace, Layouts, Drawings, Indicators, Watchlists, Alerts
            commands::workspace::load_workspace_bootstrap,
            commands::workspace::save_workspace_settings,
            commands::workspace::get_drawings,
            commands::workspace::upsert_drawing,
            commands::workspace::delete_drawing,
            commands::workspace::clear_drawings,
            commands::workspace::get_pane_indicators,
            commands::workspace::save_pane_indicators,
            commands::workspace::list_layouts,
            commands::workspace::save_layout,
            commands::workspace::delete_layout,
            commands::workspace::list_watchlists,
            commands::workspace::create_watchlist,
            commands::workspace::delete_watchlist,
            commands::workspace::rename_watchlist,
            commands::workspace::add_watchlist_symbol,
            commands::workspace::remove_watchlist_symbol,
            commands::workspace::reorder_watchlist_symbols,
            commands::workspace::list_symbol_flags,
            commands::workspace::set_symbol_flag,
            commands::workspace::clear_symbol_flag,
            commands::workspace::list_alerts,
            commands::workspace::create_alert,
            commands::workspace::update_alert,
            commands::workspace::toggle_alert_status,
            commands::workspace::delete_alert,
            commands::workspace::check_price_alerts,
            commands::workspace::check_bar_alerts,
            commands::workspace::scan_watchlist_alerts,
            commands::workspace::list_alert_logs,
            commands::workspace::clear_alert_logs,
            commands::workspace::get_alert_delivery_config,
            commands::workspace::save_alert_delivery_config,
            commands::workspace::test_alert_delivery,
            commands::workspace::list_indicator_templates,
            commands::workspace::save_indicator_template,
            commands::workspace::delete_indicator_template,
            commands::workspace::open_detached_window,
            commands::workspace::broadcast_sync_event,
            commands::workspace::take_pending_deeplink,
            // Causal Bar Replay (+ Save/Resume Sessions v2.2 + True Blind Drill Wave 5 + Campaign Dojo Replay v3.3)
            commands::replay::replay_start,
            commands::replay::replay_start_random_blind_drill,
            commands::replay::replay_start_campaign_blind_drill,
            commands::replay::replay_reveal_blind_drill,
            commands::replay::replay_step,
            commands::replay::replay_jump,
            commands::replay::replay_set_speed,
            commands::replay::replay_stop,
            commands::replay::replay_get_state,
            commands::replay::list_replay_sessions,
            commands::replay::save_replay_session,
            commands::replay::resume_replay_session,
            commands::replay::delete_replay_session,
            // Paper Broker (Vietnam VSD T+2 FIFO & Journal)
            commands::broker::broker_get_state,
            commands::broker::broker_submit_order,
            commands::broker::broker_cancel_order,
            commands::broker::broker_modify_order,
            commands::broker::broker_update_brackets,
            commands::broker::broker_flatten_position,
            commands::broker::broker_reset_account,
            commands::broker::broker_update_journal_note,
            // Strategy Tester (Backtest, Custom 101-Signal Rules, Portfolio, WFO, Monte Carlo, Sweep, Battle, HTML)
            commands::backtest::run_strategy_backtest,
            commands::backtest::run_strategy_portfolio,
            commands::backtest::run_strategy_wfo,
            commands::backtest::run_strategy_monte_carlo,
            commands::backtest::export_backtest_report_html,
            commands::backtest::run_strategy_parameter_sweep,
            commands::backtest::run_strategy_presets_battle,
            // 16-Year Autonomous Trade Inspector (`2010 -> 2026`, 5 Historical VN Cycles)
            commands::autonomous_inspector::autonomous_inspector_load_cmd,
            commands::autonomous_inspector::autonomous_inspector_run_live_cmd,
            commands::backtest::run_six_part_inventory_cmd,
            commands::backtest::run_strategy_ablation_cmd,
            commands::backtest::run_two_way_derivatives_cmd,
            // Wave 3 Analytics: Breadth & RRG, Volume Structure, Trade Planner, Synthetic DOM, Journal & Debrief
            commands::analytics::get_market_breadth_and_rrg,
            commands::analytics::compute_volume_structure,
            commands::analytics::compute_trade_plan_cmd,
            commands::analytics::compute_dom_ladder_cmd,
            commands::analytics::broker_get_journal_analytics,
            commands::analytics::compute_replay_debrief_cmd,
            commands::analytics::compute_qmv_pa_copilot_cmd,
            commands::analytics::upsert_nukida_journal_audit_cmd,
            commands::analytics::evaluate_dojo_scorecard_cmd,
            commands::analytics::list_dojo_themes_cmd,
            commands::analytics::save_dojo_static_sample_cmd,
            commands::analytics::list_dojo_static_samples_cmd,
            // Stock Screener (123 Signals + MTF 1W/1D/1H + Fundamentals + Saved Screens)
            commands::scanner::get_signal_catalog,
            commands::scanner::run_stock_screener,
            commands::scanner::list_saved_screens,
            commands::scanner::save_screen,
            commands::scanner::delete_screen,
            // AFC — Analog Forecast Cone (Dual-Horizon PIT Probability Fan)
            commands::analog_cone::compute_analog_cone,
            // Yumeko v3.1 Companion Bridge & KT01 Evidence Exporter
            commands::yumeko::yumeko_get_bridge_status,
            commands::yumeko::yumeko_get_topdown_context,
            commands::yumeko::yumeko_get_qmv_series,
            commands::yumeko::yumeko_export_kt01_verdict,
            commands::yumeko::yumeko_list_exported_verdicts,
            commands::yumeko::yumeko_verify_research_export,
            commands::yumeko::yumeko_ask_ai,
            commands::yumeko::yumeko_get_corporate_safety,
            commands::yumeko::yumeko_get_division_map,
            commands::yumeko::yumeko_calibrate_blackbox_proxy,
            // Sumi Agent v3.2 Co-Pilot, Autonomous Dojo Sparring, Twin-Track Arena & WFO Skill Lab (M6–M7)
            commands::agent::agent_get_status_cmd,
            commands::agent::agent_chat_turn_cmd,
            commands::agent::agent_cancel_chat_turn_cmd,
            commands::agent::agent_list_companion_chat_cmd,
            commands::agent::agent_clear_companion_chat_cmd,
            commands::agent::agent_list_companion_chat_sessions_cmd,
            commands::agent::agent_create_companion_chat_session_cmd,
            commands::agent::agent_rename_companion_chat_session_cmd,
            commands::agent::agent_run_dojo_sparring_cmd,
            commands::agent::agent_run_arena_duel_cmd,
            commands::agent::agent_list_skills_and_proposals_cmd,
            commands::agent::agent_view_skill_cmd,
            commands::agent::agent_propose_wfo_skill_cmd,
            commands::agent::agent_review_skill_proposal_cmd,
            commands::agent::agent_rollback_learned_skill_cmd,
            commands::agent::agent_pin_learned_skill_cmd,
            commands::agent::agent_restore_learned_skill_cmd,
            commands::agent::forward_scorecard_get_dashboard_cmd,
            commands::agent::forward_scorecard_seal_batch_cmd,
            commands::agent::forward_scorecard_seal_single_cmd,
            commands::agent::forward_scorecard_settle_now_cmd,
            commands::agent::forward_scorecard_run_60d_audit_cmd,
            // Sumi v3.4.0 Personal Trading Coach & Daily Companion
            commands::companion::companion_sync_real_portfolio_cmd,
            commands::companion::companion_get_real_portfolio_shield_cmd,
            commands::companion::companion_get_forensics_report_cmd,
            commands::companion::companion_evaluate_pretrade_guard_cmd,
            commands::companion::companion_get_routine_status_cmd,
            commands::companion::companion_record_checklist_action_cmd,
            commands::companion::companion_schedule_natural_reminder_cmd,
            commands::companion::companion_dismiss_reminder_cmd,
            commands::companion::companion_update_routine_prefs_cmd,
            commands::companion::companion_list_guides_cmd,
            commands::companion::companion_get_weekly_scenario_plan_cmd,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Sumi Supercharts Tauri application");

    app.run(|app_handle, event| match event {
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        tauri::RunEvent::Opened { urls } => {
            for url in urls {
                if let Some(payload) = deeplink::parse_sumi_deeplink(url.as_str()) {
                    deeplink::dispatch_deeplink_payload(app_handle, payload);
                }
            }
        }
        tauri::RunEvent::Exit => {
            if let Some(state) = app_handle.try_state::<AppState>() {
                state.workspace.checkpoint_wal_passive();
                if !state
                    .offline_mode
                    .load(std::sync::atomic::Ordering::Relaxed)
                {
                    let transport_st = sync::inspect_doraemi_transport_status();
                    if transport_st.configured && transport_st.ready_for_cloud_push {
                        let cfg = sync::load_sync_config(&state.config_dir);
                        let is_dirty =
                            sync::SumiWorkspaceBundleV1::build_doraemi_shards_from_store(
                                &state.workspace,
                                &cfg.device_id,
                            )
                            .ok()
                            .and_then(|shards| {
                                shards
                                    .into_iter()
                                    .find(|(k, _)| k == sync::DORAEMI_SHARD_KEY_CORE)
                                    .map(|(_, b)| b.payload_sha256)
                            })
                            .is_some_and(|core_sha| {
                                cfg.last_synced_sha256.as_deref() != Some(core_sha.as_str())
                            });
                        if is_dirty {
                            let ws = state.workspace.clone();
                            let data_dir = state.data_dir.clone();
                            let cfg_dir = state.config_dir.clone();
                            let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
                            std::thread::spawn(move || {
                                if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                                    .enable_all()
                                    .build()
                                {
                                    let _ = rt.block_on(
                                        sync::doraemi_cloud_push_workspace_and_verdicts(
                                            &ws, &data_dir, &cfg_dir, None,
                                        ),
                                    );
                                }
                                let _ = done_tx.send(());
                            });
                            let _ = done_rx.recv_timeout(std::time::Duration::from_millis(2_500));
                        }
                    }
                }
                deeplink::cleanup_runtime_lock_if_owned(&state.data_dir);
            }
        }
        _ => {}
    });
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::state::resolve_database_paths;
    use crate::workspace_db::{
        PriceAlertRecord, SavedDrawingRecord, SavedIndicatorSpec, WorkspaceStore,
    };

    #[test]
    fn desktop_sqlite_persistence_full_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let ws_path = dir.path().join("sumi_workspace.db");
        let store = WorkspaceStore::open(&ws_path).unwrap();

        // Settings KV roundtrip
        let settings = json!({
            "theme": "dark",
            "gridLayout": "4",
            "sync": { "symbol": false, "interval": true, "crosshair": true }
        });
        store.set_kv("workspace_settings", &settings).unwrap();
        assert_eq!(store.get_kv("workspace_settings").unwrap(), Some(settings));

        // Layout save & reload
        let saved = store
            .save_layout("ly_1", "VN30 Quad Monitor", &json!({ "gridLayout": "4" }))
            .unwrap();
        assert_eq!(saved.name, "VN30 Quad Monitor");
        assert_eq!(store.list_layouts().unwrap().len(), 1);

        // Multiple custom drawings persisted per ticker
        for (id, name) in [
            ("d1", "longPosition"),
            ("d2", "shortPosition"),
            ("d3", "priceDateRange"),
            ("d4", "fibonacciExtension"),
        ] {
            store
                .upsert_drawing(SavedDrawingRecord {
                    id: id.to_owned(),
                    ticker: "HOSE:FPT".to_owned(),
                    name: name.to_owned(),
                    pane_id: "candle_pane".to_owned(),
                    group_id: "user_drawings".to_owned(),
                    points: json!([{"timestamp": 1700000000000_i64, "value": 120000.0}]),
                    styles: None,
                    extend_data: None,
                    lock: false,
                    visible: true,
                    mode: "weak_magnet".to_owned(),
                    updated_at_ms: 1700000000000,
                })
                .unwrap();
        }
        assert_eq!(store.list_drawings("HOSE:FPT").unwrap().len(), 4);
        store.delete_drawing("HOSE:FPT", "d2").unwrap();
        assert_eq!(store.list_drawings("HOSE:FPT").unwrap().len(), 3);

        // Pane indicators roundtrip
        store
            .save_pane_indicators(
                "pane-0",
                &[
                    SavedIndicatorSpec {
                        id: "i1".to_owned(),
                        name: "ICHIMOKU".to_owned(),
                        pane_id: "candle_pane".to_owned(),
                        is_main: true,
                        calc_params: vec![9.0, 26.0, 52.0],
                        visible: true,
                        styles: None,
                        collapsed: None,
                        pane_height_px: None,
                    },
                    SavedIndicatorSpec {
                        id: "i2".to_owned(),
                        name: "STOCHRSI".to_owned(),
                        pane_id: "pane_i2".to_owned(),
                        is_main: false,
                        calc_params: vec![14.0, 14.0, 3.0, 3.0],
                        visible: true,
                        styles: None,
                        collapsed: Some(true),
                        pane_height_px: Some(72.0),
                    },
                ],
            )
            .unwrap();
        assert_eq!(store.get_pane_indicators("pane-0").unwrap().len(), 2);

        // Alerts lifecycle
        store
            .upsert_alert(&PriceAlertRecord {
                id: "al_99".to_owned(),
                ticker: "HOSE:VCB".to_owned(),
                alert_kind: "price".to_owned(),
                condition: "cross_above".to_owned(),
                target_price: 95_000.0,
                interval: Some("1D".to_owned()),
                params_json: None,
                sound_enabled: true,
                message: "VCB break".to_owned(),
                status: "armed".to_owned(),
                frequency: "once".to_owned(),
                cooldown_bars: 0,
                last_fired_bar_ts: None,
                created_at_ms: 1700000000000,
                triggered_at_ms: None,
                updated_at_ms: 1700000000000,
            })
            .unwrap();
        store
            .set_alert_status("al_99", "triggered", Some(1700000010000))
            .unwrap();
        let alerts = store.list_alerts().unwrap();
        assert_eq!(alerts[0].status, "triggered");
        assert_eq!(alerts[0].triggered_at_ms, Some(1700000010000));

        // Journal annotation roundtrip
        let ann = store
            .upsert_journal_annotation("HOSE:FPT", 1, "Breakout", "", "Tuân thủ SL chuẩn")
            .unwrap();
        assert_eq!(ann.setup_tag, "Breakout");
        assert_eq!(store.list_journal_annotations("HOSE:FPT").unwrap().len(), 1);

        // Database path resolver returns coherent canonical paths
        let (mkt, ws) = resolve_database_paths(Some(dir.path().to_path_buf()));
        assert!(mkt.ends_with("sumi_market.db"));
        assert!(ws.ends_with("sumi_workspace.db"));
    }

    #[test]
    fn non_destructive_legacy_migration_copies_wal_databases_with_sha256_receipt() {
        let tmp = tempfile::tempdir().unwrap();
        let legacy_dir = tmp.path().join("legacy_app_support");
        let target_dir = tmp.path().join("canonical_sumi_data");
        std::fs::create_dir_all(&legacy_dir).unwrap();

        let legacy_mkt_path = legacy_dir.join("sumi_market.db");
        let legacy_ws_path = legacy_dir.join("sumi_workspace.db");
        {
            let mkt = sumi_data::SqliteMarketStore::open(&legacy_mkt_path).unwrap();
            let sym = sumi_data::SymbolKey::new("HOSE", "FPT").unwrap();
            let key = sumi_data::SeriesKey::new(
                &sym,
                sumi_data::Interval::D1,
                sumi_data::Adjustment::Splits,
            );
            mkt.upsert_bars(
                &key,
                &[sumi_data::OhlcvBar::new(
                    1_700_000_000_000,
                    100_000.0,
                    102_000.0,
                    99_000.0,
                    101_000.0,
                    1_200_000.0,
                )],
                "cafef_adjusted",
                Some(true),
            )
            .unwrap();
            let ws = WorkspaceStore::open(&legacy_ws_path).unwrap();
            ws.create_watchlist("wl_legacy_test", "Legacy Test")
                .unwrap();
        }

        let receipt = crate::state::migrate_legacy_databases_into(&target_dir, Some(&legacy_dir))
            .expect("migration receipt emitted");
        assert!(receipt.market_db.is_some());
        assert!(receipt.workspace_db.is_some());
        assert!(legacy_mkt_path.is_file(), "legacy DB must remain untouched");
        assert!(target_dir.join(".migration_v3_receipt.json").is_file());

        let migrated_mkt =
            sumi_data::SqliteMarketStore::open(target_dir.join("sumi_market.db")).unwrap();
        assert_eq!(migrated_mkt.stats().unwrap().total_bars, 1);
        let migrated_ws = WorkspaceStore::open(target_dir.join("sumi_workspace.db")).unwrap();
        assert!(
            migrated_ws
                .list_watchlists()
                .unwrap()
                .iter()
                .any(|w| w.id == "wl_legacy_test")
        );
    }

    #[test]
    fn curated_catalog_contains_vn_equities_for_cold_start_screener() {
        let catalog = crate::commands::market::curated_catalog();
        let vn_stocks: Vec<_> = catalog
            .iter()
            .filter(|c| {
                c.market_type == "stock" && matches!(c.exchange.as_str(), "HOSE" | "HNX" | "UPCOM")
            })
            .collect();
        assert!(vn_stocks.len() >= 15);
        assert!(vn_stocks.iter().any(|c| c.ticker == "HOSE:FPT"));
        assert!(vn_stocks.iter().any(|c| c.ticker == "HNX:SHS"));
        assert!(vn_stocks.iter().any(|c| c.ticker == "UPCOM:ACV"));
    }
}
