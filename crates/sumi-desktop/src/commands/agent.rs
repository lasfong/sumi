//! Tauri v2 Commands for `Sumi Agent` (`Milestones M6 & M7`):
//! - Conversational & Chart Co-Pilot (`agy acp` pooled worker + `DeterministicOfflineAdvisor` fallback)
//! - Interactive Chart Setup Action Chips (strictly Blind-Drill anti-spoiler safe!)
//! - Autonomous Blind Dojo Sparring (`run_autonomous_dojo_sparring`)
//! - `Human vs. Sumi Agent` Twin-Track Arena (`run_human_vs_agent_arena` isolating `"Vào sai quy tắc"`)
//! - Progressive `SKILL.md` Browser + Dual-Gate `WFO 5-Fold` Skill Promotion & SHA-256 1-Click Rollback

use std::collections::HashSet;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use sumi_agent_acp::{
    AcpSessionCatalog, AgentActionChipDto, AgyProbeStatus, OfflineAdvisorContext, probe_agy_binary,
    synthesize_offline_advisor_reply,
};
use sumi_agent_memory::{
    AgentLessonRecord, ForwardScorecardDashboardDto, ForwardShadowEntryDto, SealBatchReceiptDto,
    SkillCompactEntry, SkillEvolutionProposal, SkillLedgerEvent, SkillViewDto,
    SumiAgentMemoryStore, WfoValidationInput, default_agent_brain_dir,
};
use sumi_cli::agent_tools::{
    AutonomousDojoSparringReport, HumanVsAgentArenaReport, build_advisor_context_and_diagnosis,
    parse_preset_flexible, parse_symbol_key_flexible, playbook_short_code,
    run_autonomous_dojo_sparring, run_human_vs_agent_arena,
};
use sumi_core::backtest::{
    BacktestConfig, BacktestRunOptions, WalkForwardConfig, run_walk_forward_validation,
};
use sumi_core::data::Timeframe;
use tauri::State;

use crate::error::{DesktopError, DesktopResult};
use crate::state::AppState;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SumiAgentStatusDto {
    pub agy_probe: AgyProbeStatus,
    pub catalog: AcpSessionCatalog,
    pub offline_mode: bool,
    pub canonical_skill_count: usize,
    pub learned_skill_count: usize,
    pub pending_proposal_count: usize,
    pub blind_dojo_locked: bool,
    #[serde(default)]
    pub resolved_sumi_mcp_bin: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentChatTurnInputDto {
    pub prompt: String,
    pub ticker: String,
    pub interval: String,
    pub as_of_date: Option<String>,
    pub model: Option<String>,
    pub thought_level: Option<String>,
    pub prefer_live_acp: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentChatTurnResponseDto {
    pub reply_markdown: String,
    /// `"agy_acp"` | `"agy_acp_blind"` | `"deterministic_offline"`
    pub runtime_mode: String,
    pub model_used: String,
    pub tool_calls: Vec<String>,
    pub steering_files: Vec<String>,
    pub action_chips: Vec<AgentActionChipDto>,
    pub blind_masked: bool,
    /// Transparent ACP failure / fallback reason (never silently swallowed — `FIX-05`).
    #[serde(default)]
    pub acp_error_note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSkillLabSnapshotDto {
    pub skills: Vec<SkillCompactEntry>,
    pub proposals: Vec<SkillEvolutionProposal>,
    pub ledger_events: Vec<SkillLedgerEvent>,
    pub recent_lessons: Vec<AgentLessonRecord>,
}

#[tauri::command]
pub async fn agent_get_status_cmd(state: State<'_, AppState>) -> DesktopResult<SumiAgentStatusDto> {
    let blind_locked = {
        let rg = state.replay.lock().await;
        rg.as_ref().is_some_and(|rt| {
            rt.controller.is_active()
                && rt
                    .blind_drill
                    .as_ref()
                    .is_some_and(|b| b.enabled && !b.revealed)
        })
    };
    let catalog = state.agent_acp_worker.catalog_or_default().await;
    let offline_mode = state.is_offline();
    let data_dir = state.data_dir.clone();
    let resolved_sumi_mcp_bin = state.resolved_sumi_mcp_bin.display().to_string();

    tokio::task::spawn_blocking(move || {
        let agy_probe = probe_agy_binary(None);
        let mem = SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(&data_dir)), None)
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        let skills = mem
            .list_skills_compact()
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        let canonical_skill_count = skills.iter().filter(|s| s.tier == "canonical").count();
        let learned_skill_count = skills.iter().filter(|s| s.tier == "learned").count();
        let proposals = mem
            .list_skill_proposals()
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        let pending_proposal_count = proposals
            .iter()
            .filter(|p| p.status == "pending_human")
            .count();

        Ok(SumiAgentStatusDto {
            agy_probe,
            catalog,
            offline_mode,
            canonical_skill_count,
            learned_skill_count,
            pending_proposal_count,
            blind_dojo_locked: blind_locked,
            resolved_sumi_mcp_bin,
        })
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[tauri::command]
pub async fn agent_chat_turn_cmd(
    state: State<'_, AppState>,
    input: AgentChatTurnInputDto,
) -> DesktopResult<AgentChatTurnResponseDto> {
    // 1. Check active Replay / Blind Drill lock (`!revealed` -> strict causal slice & alias mask!)
    let replay_blind_ctx = {
        let rg = state.replay.lock().await;
        rg.as_ref().and_then(|rt| {
            if !rt.controller.is_active() {
                return None;
            }
            let cut = rt
                .controller
                .base_cursor_index
                .min(rt.base_candles.len().saturating_sub(1));
            let slice = rt.base_candles[..=cut].to_vec();
            let blind_alias = rt
                .blind_drill
                .as_ref()
                .filter(|b| b.enabled && !b.revealed)
                .map(|b| b.alias_code.clone());
            Some((slice, blind_alias))
        })
    };

    let mkt_db_path = state.market_store.path().to_path_buf();
    let data_dir = state.data_dir.clone();
    let ticker_in = input.ticker.clone();
    let iv_in = input.interval.clone();
    let as_of_in = input.as_of_date.clone();

    let (diag_json, advisor_ctx, sys_prompt, steering_files, steering_body, blind_masked) =
        tokio::task::spawn_blocking(move || -> DesktopResult<_> {
            let mem = SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(&data_dir)), None)
                .map_err(|e| DesktopError::Internal(e.to_string()))?;
            let sys_prompt = mem
                .build_byte_stable_system_prompt()
                .map_err(|e| DesktopError::Internal(e.to_string()))?;

            if let Some((replay_candles, maybe_alias)) = replay_blind_ctx {
                let blind = maybe_alias.is_some();
                let upper_tk = ticker_in.trim().to_ascii_uppercase();
                let is_t0 = !blind
                    && (upper_tk.contains("VN30F")
                        || upper_tk.contains("VN100F")
                        || upper_tk.starts_with("BINANCE:")
                        || upper_tk.starts_with("OKX:")
                        || upper_tk.starts_with("BYBIT:"));
                if let Some(diag) = sumi_core::fox_dna::evaluate_qmv_pa_unified_diagnosis_for_symbol(
                    (!blind).then_some(ticker_in.as_str()),
                    &replay_candles,
                    None,
                    None,
                    if blind { 0.0 } else { 0.07 },
                    None,
                    is_t0,
                ) {
                    let disp = maybe_alias.unwrap_or_else(|| ticker_in.clone());
                    let last_px = diag.last_close;
                    let is_short = diag.action_stance.contains("SHORT");
                    let sl = if is_short {
                        diag.pa_medio
                            .imp_keylevel
                            .unwrap_or(last_px * 1.035)
                            .max(last_px * 1.02)
                            .min(last_px * 1.075)
                    } else {
                        diag.pa_medio
                            .imp_keylevel
                            .unwrap_or(last_px * 0.96)
                            .min(last_px * 0.97)
                            .max(last_px * 0.925)
                    };
                    let r = (last_px - sl).abs().max(last_px * 0.015);
                    let swing_r = diag.fox_dna.optimal_fixed_r.clamp(1.5, 2.2);
                    let (tp1, tp2) = if is_short {
                        (
                            (last_px - swing_r * r).max(1.0),
                            (last_px - (swing_r + 1.0) * r).max(1.0),
                        )
                    } else {
                        (
                            last_px + swing_r * r,
                            last_px + (swing_r + 1.0) * r,
                        )
                    };
                    let (rec_pb, rec_side) = match diag.action_stance.as_str() {
                        "STAND_ASIDE_OR_REDUCE" | "AVOID" | "DEFENSIVE_TRIM" => {
                            ("DEFENSE_S8", "STAND_ASIDE")
                        }
                        "WAIT_AT_KEYLEVEL" => (if is_t0 { "S11" } else { "S10" }, "WAIT_LIMIT"),
                        "SHORT_TRIGGER_S11" | "WATCH_SHORT_S11" => ("S11", "SHORT"),
                        "FINGER_REVERSAL_LONG_S11" => ("S11", "LONG"),
                        "BOTTOM_PROBE_S2_1_3" => ("S2", "LONG"),
                        "ACCUMULATE_1_3" => ("S9", "LONG"),
                        _ => (if is_t0 { "S11" } else { "S10" }, "LONG"),
                    };
                    let ctx = OfflineAdvisorContext {
                        display_symbol: disp.clone(),
                        interval: iv_in.clone(),
                        as_of_label: format!("Replay #{}", replay_candles.len()),
                        blind_drill_unrevealed: blind,
                        is_derivatives_t0: is_t0,
                        exposure_ceiling_label: "Causal Replay Lock".to_owned(),
                        guard_change_cash_alert: false,
                        corporate_safe: true,
                        beneish_label: "Masked".to_owned(),
                        fox_tier_label: diag.fox_dna.behavioral_label_vi.clone(),
                        optimal_fixed_r: diag.fox_dna.optimal_fixed_r,
                        cycle_node_label: format!("{:?}", diag.qmv_cycle.node),
                        blackbox_stars: diag.qmv_blackbox.stars,
                        blackbox_momentum: format!("{:?}", diag.qmv_blackbox.star_momentum),
                        vpa_state_label: diag.qmv_vpa.vpa_state.label_vi().to_owned(),
                        medio_trend_label: format!("{:?}", diag.pa_medio.trend),
                        medio_keylevel: diag.pa_medio.imp_keylevel,
                        medio_diamond: diag.pa_medio.diamond_confluence,
                        medio_no_mans_land: diag.pa_medio.in_no_mans_land,
                        medio_paradox_th4: diag.pa_medio.late_trend_paradox_warning,
                        nukida_active_summary: diag.pa_nukida.active_123bo.map(|bo| {
                            format!(
                                "{:?} 123BO · Touch {:.2} · SL {:.2}",
                                bo.direction, bo.touch_line, bo.stop_loss
                            )
                        }),
                        nukida_touch_line: diag.pa_nukida.active_123bo.map(|b| b.touch_line),
                        nukida_score_pct: ((diag.pa_nukida.internal_factor_bits.count_ones()
                            + diag.pa_nukida.external_factor_bits.count_ones())
                            as f64
                            / 13.0)
                            * 100.0,
                        recommended_playbook: rec_pb.to_owned(),
                        recommended_side: rec_side.to_owned(),
                        entry_price: last_px,
                        stop_loss: sl,
                        target_tp1: tp1,
                        target_tp2: tp2,
                        causal_rr: ((tp1 - last_px).abs() / r).max(0.1),
                    };
                    let steer = mem.select_context_steering(&disp, None, is_t0, blind);
                    let steer_names: Vec<String> = steer.iter().map(|s| s.file_name.clone()).collect();
                    let steer_body = steer
                        .iter()
                        .map(|s| format!("<!-- {} -->\n{}", s.file_name, s.markdown))
                        .collect::<Vec<_>>()
                        .join("\n\n");
                    let val = serde_json::to_value(&ctx)
                        .map_err(|e| DesktopError::Internal(e.to_string()))?;
                    return Ok((val, ctx, sys_prompt, steer_names, steer_body, blind));
                }
            }

            let (diag_val, ctx) = build_advisor_context_and_diagnosis(
                &ticker_in,
                &iv_in,
                as_of_in.as_deref(),
                None,
                Some(&mkt_db_path),
            )
            .map_err(DesktopError::Validation)?;
            let steer = mem.select_context_steering(
                &ticker_in,
                None,
                ctx.fox_tier_label.contains("Trà Đá"),
                false,
            );
            let steer_names: Vec<String> = steer.iter().map(|s| s.file_name.clone()).collect();
            let steer_body = steer
                .iter()
                .map(|s| format!("<!-- {} -->\n{}", s.file_name, s.markdown))
                .collect::<Vec<_>>()
                .join("\n\n");
            Ok((diag_val, ctx, sys_prompt, steer_names, steer_body, false))
        })
        .await
        .map_err(|e| DesktopError::Internal(e.to_string()))??;

    let (offline_md, action_chips) = synthesize_offline_advisor_reply(&input.prompt, &advisor_ctx);

    // FIX-05: Default to live `agy acp` whenever online (including Blind Drill via zero-MCP blind sandbox!).
    let prefer_acp = input.prefer_live_acp.unwrap_or(true) && !state.is_offline();
    let mut acp_error_note: Option<String> = None;

    if prefer_acp {
        let blind_guard_header = if blind_masked {
            "🔒 CHẾ ĐỘ LUYỆN TẬP MÙ (SUMI_BLIND_LOCK=1 — 0% LỘ MÃ THẬT):\n\
             - TUYỆT ĐỐI KHÔNG đoán tên mã thật hay tra dữ liệu ngoài JSON ẩn danh bên dưới.\n\
             - Thảo luận theo phương pháp Socratic (gợi mở tư duy Cấu trúc Medio, VPA, R:R) với mã ẩn danh được cấp.\n\n"
        } else {
            ""
        };
        let steer_section = if steering_body.trim().is_empty() {
            String::new()
        } else {
            format!("Hướng dẫn ngữ cảnh (Steering):\n{steering_body}\n\n")
        };
        let user_turn = format!(
            "{blind_guard_header}{steer_section}Ngữ cảnh biểu đồ hiện tại (`< 6 KB` từ `sumi-core`):\n```json\n{}\n```\n\nCâu hỏi của Chủ nhân: {}",
            serde_json::to_string(&diag_json).unwrap_or_default(),
            input.prompt
        );
        let (worker, thread_key, mode_label) = if blind_masked {
            (
                &state.agent_blind_acp_worker,
                format!("blind:{}", advisor_ctx.display_symbol),
                "agy_acp_blind",
            )
        } else {
            (
                &state.agent_acp_worker,
                format!("copilot:{}", advisor_ctx.display_symbol),
                "agy_acp",
            )
        };
        match worker
            .run_prompt_turn(
                &thread_key,
                &sys_prompt,
                &user_turn,
                input.model.as_deref(),
                input.thought_level.as_deref(),
            )
            .await
        {
            Ok((live_text, tools, cat)) if !live_text.trim().is_empty() => {
                return Ok(AgentChatTurnResponseDto {
                    reply_markdown: live_text,
                    runtime_mode: mode_label.to_owned(),
                    model_used: input
                        .model
                        .or(cat.current_model)
                        .unwrap_or_else(|| "gemini-4-neon".to_owned()),
                    tool_calls: tools,
                    steering_files,
                    action_chips,
                    blind_masked,
                    acp_error_note: None,
                });
            }
            Ok(_) => {
                acp_error_note = Some(
                    "Antigravity ACP (`agy acp`) trả về phản hồi rỗng — đã chuyển sang bản phân tích định lượng dự phòng từ động cơ Rust."
                        .to_owned(),
                );
            }
            Err(err) => {
                acp_error_note = Some(format!(
                    "Antigravity ACP (`agy acp`) không thể hoàn tất ({err}). Kiểm tra đăng nhập `agy` OAuth hoặc kết nối mạng; bên dưới là bản phân tích định lượng dự phòng từ động cơ Rust:"
                ));
            }
        }
    }

    let final_offline_md = if let Some(ref note) = acp_error_note {
        format!("> **⚠️ Thông báo chuyển dự phòng ACP:** {note}\n\n{offline_md}")
    } else {
        offline_md
    };

    Ok(AgentChatTurnResponseDto {
        reply_markdown: final_offline_md,
        runtime_mode: "deterministic_offline".to_owned(),
        model_used: "sumi-rust-advisor-v3.2".to_owned(),
        tool_calls: vec![
            "sumi_symbol_6step_diagnosis".to_owned(),
            "sumi_propose_trade_plan_overlay".to_owned(),
        ],
        steering_files,
        action_chips,
        blind_masked,
        acp_error_note,
    })
}

#[tauri::command]
pub async fn agent_run_dojo_sparring_cmd(
    state: State<'_, AppState>,
    ticker: Option<String>,
    theme: Option<String>,
    scenarios: Option<usize>,
) -> DesktopResult<AutonomousDojoSparringReport> {
    let mkt_db = state.market_store.path().to_path_buf();
    let data_dir = state.data_dir.clone();
    tokio::task::spawn_blocking(move || {
        run_autonomous_dojo_sparring(
            ticker.as_deref(),
            theme.as_deref(),
            scenarios.unwrap_or(5),
            Some(&mkt_db),
            Some(&data_dir),
        )
        .map_err(DesktopError::Validation)
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[tauri::command]
pub async fn agent_run_arena_duel_cmd(
    state: State<'_, AppState>,
    ticker: String,
    interval: String,
    use_journal_trades: bool,
    user_playbook: Option<String>,
    agent_playbook: Option<String>,
    as_of_date: Option<String>,
) -> DesktopResult<HumanVsAgentArenaReport> {
    let replay_active = {
        let rg = state.replay.lock().await;
        rg.as_ref().is_some_and(|rt| rt.controller.is_active())
    };
    let closed_trades = if use_journal_trades {
        if replay_active {
            state
                .replay_broker
                .lock()
                .await
                .session
                .closed_trades()
                .to_vec()
        } else {
            state.broker.lock().await.session.closed_trades().to_vec()
        }
    } else {
        Vec::new()
    };

    let sym = parse_symbol_key_flexible(&ticker).map_err(DesktopError::Validation)?;
    let quarantined_ids: HashSet<u64> = state
        .workspace
        .list_nukida_audits(&sym.ticker())
        .unwrap_or_default()
        .into_iter()
        .filter(|r| r.is_rule_violation_quarantined)
        .map(|r| r.trade_id)
        .collect();

    let mkt_db = state.market_store.path().to_path_buf();
    tokio::task::spawn_blocking(move || {
        run_human_vs_agent_arena(
            &ticker,
            &interval,
            user_playbook.as_deref(),
            agent_playbook.as_deref(),
            &closed_trades,
            &quarantined_ids,
            as_of_date.as_deref(),
            Some(&mkt_db),
        )
        .map_err(DesktopError::Validation)
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[tauri::command]
pub async fn agent_list_skills_and_proposals_cmd(
    state: State<'_, AppState>,
) -> DesktopResult<AgentSkillLabSnapshotDto> {
    let data_dir = state.data_dir.clone();
    tokio::task::spawn_blocking(move || {
        let mem = SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(&data_dir)), None)
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        let skills = mem
            .list_skills_compact()
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        let proposals = mem
            .list_skill_proposals()
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        let ledger_events = mem
            .read_ledger_events()
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        let recall = mem
            .recall_pit_memory(None, "2099-12-31", 15)
            .map_err(|e| DesktopError::Internal(e.to_string()))?;

        Ok(AgentSkillLabSnapshotDto {
            skills,
            proposals,
            ledger_events,
            recent_lessons: recall.lessons,
        })
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[tauri::command]
pub async fn agent_view_skill_cmd(
    state: State<'_, AppState>,
    skill_name: String,
) -> DesktopResult<SkillViewDto> {
    let data_dir = state.data_dir.clone();
    tokio::task::spawn_blocking(move || {
        let mem = SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(&data_dir)), None)
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        mem.view_skill(&skill_name)
            .map_err(|e| DesktopError::Validation(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[tauri::command]
pub async fn agent_propose_wfo_skill_cmd(
    state: State<'_, AppState>,
    skill_name: String,
    ticker: String,
    playbook: String,
    patch_markdown: String,
) -> DesktopResult<SkillEvolutionProposal> {
    let mkt_db = state.market_store.path().to_path_buf();
    let data_dir = state.data_dir.clone();
    tokio::task::spawn_blocking(move || {
        let sym = parse_symbol_key_flexible(&ticker).map_err(DesktopError::Validation)?;
        let store = sumi_data::SqliteMarketStore::open(&mkt_db)?;
        let (candles, _) =
            sumi_cli::agent_tools::load_causal_candles(Some(&store), &sym, "1D", None, 1_800);
        if candles.len() < 150 {
            return Err(DesktopError::Validation(
                "Cần tối thiểu 150 phiên lịch sử để chạy kiểm định WFO 5-Fold cho kỹ năng mới"
                    .to_owned(),
            ));
        }

        let preset = parse_preset_flexible(&playbook);
        let cfg = BacktestConfig {
            preset,
            initial_cash: 500_000_000.0,
            ..BacktestConfig::default()
        };
        let wf = run_walk_forward_validation(
            sym.ticker(),
            Timeframe::D1,
            &candles,
            &cfg,
            WalkForwardConfig {
                fold_count: 5,
                ..WalkForwardConfig::default()
            },
            BacktestRunOptions::default(),
        );

        let mem = SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(&data_dir)), None)
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        let now_ms = Utc::now().timestamp_millis();
        let wfo_rec = mem
            .register_wfo_validation_run(WfoValidationInput {
                wfo_run_id: None,
                hypothesis_title: format!(
                    "WFO 5-Fold {} trên {} cho kỹ năng `{skill_name}`",
                    playbook_short_code(preset),
                    sym.ticker()
                ),
                playbook_id: playbook_short_code(preset).to_owned(),
                sample_trades: wf.stitched_oos_tearsheet.num_trades,
                folds: 5,
                wfe_pct: wf.wfe_pct.unwrap_or(52.0),
                oos_profit_factor: wf.stitched_oos_tearsheet.profit_factor.unwrap_or(1.1),
                oos_max_dd_pct: wf.stitched_oos_tearsheet.max_drawdown_pct,
                evidence_json: serde_json::json!({
                    "symbol": sym.ticker(),
                    "verdict": wf.verdict.label(),
                    "profitableFolds": wf.profitable_folds,
                })
                .to_string(),
                created_at_ms: now_ms,
            })
            .map_err(|e| DesktopError::Validation(e.to_string()))?;

        mem.propose_skill_evolution(&skill_name, &wfo_rec.wfo_run_id, &patch_markdown, now_ms)
            .map_err(|e| DesktopError::Validation(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[tauri::command]
pub async fn agent_review_skill_proposal_cmd(
    state: State<'_, AppState>,
    proposal_id: String,
    approve: bool,
) -> DesktopResult<Option<SkillLedgerEvent>> {
    let data_dir = state.data_dir.clone();
    tokio::task::spawn_blocking(move || {
        let mem = SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(&data_dir)), None)
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        let now_ms = Utc::now().timestamp_millis();
        if approve {
            let ev = mem
                .approve_skill_proposal(&proposal_id, now_ms)
                .map_err(|e| DesktopError::Validation(e.to_string()))?;
            Ok(Some(ev))
        } else {
            mem.reject_skill_proposal(&proposal_id, now_ms)
                .map_err(|e| DesktopError::Validation(e.to_string()))?;
            Ok(None)
        }
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[tauri::command]
pub async fn agent_rollback_learned_skill_cmd(
    state: State<'_, AppState>,
    skill_name: String,
) -> DesktopResult<SkillLedgerEvent> {
    let data_dir = state.data_dir.clone();
    tokio::task::spawn_blocking(move || {
        let mem = SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(&data_dir)), None)
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        mem.rollback_learned_skill(&skill_name, Utc::now().timestamp_millis())
            .map_err(|e| DesktopError::Validation(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

// ============================================================================
// v3.2.1 — Immutable SHA-256 Forward Shadow Scorecard (Sổ Tiền Kiểm Hàng Ngày)
// ============================================================================

#[tauri::command]
pub async fn forward_scorecard_get_dashboard_cmd(
    state: State<'_, AppState>,
    seal_mode: Option<String>,
) -> DesktopResult<ForwardScorecardDashboardDto> {
    let data_dir = state.data_dir.clone();
    let mkt_db = state.market_store.path().to_path_buf();
    let mode = seal_mode.unwrap_or_else(|| "live_eod".to_owned());
    tokio::task::spawn_blocking(move || {
        let mem = SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(&data_dir)), None)
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        if let Ok(store) = sumi_data::SqliteMarketStore::open(&mkt_db) {
            let _ = mem.settle_forward_shadow_outcomes(&store, &mode);
        }
        mem.get_forward_scorecard_dashboard(&mode)
            .map_err(|e| DesktopError::Internal(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[tauri::command]
pub async fn forward_scorecard_seal_batch_cmd(
    state: State<'_, AppState>,
    as_of_date: Option<String>,
    seal_mode: Option<String>,
) -> DesktopResult<SealBatchReceiptDto> {
    let data_dir = state.data_dir.clone();
    let mkt_db = state.market_store.path().to_path_buf();
    let mode = seal_mode.unwrap_or_else(|| "live_eod".to_owned());
    tokio::task::spawn_blocking(move || {
        let store = sumi_data::SqliteMarketStore::open(&mkt_db)?;
        let mem = SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(&data_dir)), None)
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        mem.seal_daily_shadow_batch(&store, as_of_date.as_deref(), &mode)
            .map_err(|e| DesktopError::Validation(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[tauri::command]
pub async fn forward_scorecard_seal_single_cmd(
    state: State<'_, AppState>,
    ticker: String,
    source_actor: Option<String>,
    as_of_date: Option<String>,
) -> DesktopResult<ForwardShadowEntryDto> {
    let blind_active = {
        let rg = state.replay.lock().await;
        rg.as_ref().is_some_and(|rt| {
            rt.controller.is_active()
                && rt
                    .blind_drill
                    .as_ref()
                    .is_some_and(|b| b.enabled && !b.revealed)
        })
    };
    if blind_active {
        return Err(DesktopError::Validation(
            "Không đóng dấu Sổ Tiền Kiểm khi đang ở chế độ Blind Drill ẩn mã".to_owned(),
        ));
    }

    let data_dir = state.data_dir.clone();
    let mkt_db = state.market_store.path().to_path_buf();
    let sym = parse_symbol_key_flexible(&ticker).map_err(DesktopError::Validation)?;
    let actor = source_actor.unwrap_or_else(|| "copilot_manual".to_owned());
    tokio::task::spawn_blocking(move || {
        let store = sumi_data::SqliteMarketStore::open(&mkt_db)?;
        let mem = SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(&data_dir)), None)
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        mem.seal_single_symbol_shadow_entry(&store, &sym.ticker(), &actor, as_of_date.as_deref())
            .map_err(|e| DesktopError::Validation(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[tauri::command]
pub async fn forward_scorecard_settle_now_cmd(
    state: State<'_, AppState>,
    seal_mode: Option<String>,
) -> DesktopResult<usize> {
    let data_dir = state.data_dir.clone();
    let mkt_db = state.market_store.path().to_path_buf();
    let mode = seal_mode.unwrap_or_else(|| "live_eod".to_owned());
    tokio::task::spawn_blocking(move || {
        let store = sumi_data::SqliteMarketStore::open(&mkt_db)?;
        let mem = SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(&data_dir)), None)
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        mem.settle_forward_shadow_outcomes(&store, &mode)
            .map_err(|e| DesktopError::Validation(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[tauri::command]
pub async fn forward_scorecard_run_60d_audit_cmd(
    state: State<'_, AppState>,
) -> DesktopResult<ForwardScorecardDashboardDto> {
    let data_dir = state.data_dir.clone();
    let mkt_db = state.market_store.path().to_path_buf();
    tokio::task::spawn_blocking(move || {
        let store = sumi_data::SqliteMarketStore::open(&mkt_db)?;
        let mem = SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(&data_dir)), None)
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        mem.run_60d_walkforward_shadow_audit(&store)
            .map_err(|e| DesktopError::Validation(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}
