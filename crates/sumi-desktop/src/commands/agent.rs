//! Tauri v2 Commands for `Sumi Agent` (`Milestones M6 & M7`):
//! - Conversational & Chart Co-Pilot (`agy acp` pooled worker + `DeterministicOfflineAdvisor` fallback)
//! - Interactive Chart Setup Action Chips (strictly Blind-Drill anti-spoiler safe!)
//! - Autonomous Blind Dojo Sparring (`run_autonomous_dojo_sparring`)
//! - `Human vs. Sumi Agent` Twin-Track Arena (`run_human_vs_agent_arena` isolating `"Vào sai quy tắc"`)
//! - Progressive `SKILL.md` Browser + Dual-Gate `WFO 5-Fold` Skill Promotion & SHA-256 1-Click Rollback

use std::collections::HashSet;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use sumi_agent_acp::{
    AcpSessionCatalog, AgentActionChipDto, AgyProbeStatus, OfflineAdvisorContext,
    SumiAcpTurnOutcome, SumiAgentStreamEventDto, probe_agy_binary,
    synthesize_offline_advisor_reply,
};
use sumi_agent_memory::{
    AgentLessonRecord, COMPANION_DAILY_SESSION_KEY, CompanionActionChipDto,
    CompanionChatMessageDto, CompanionChatSessionSummaryDto, CompanionIntentKind,
    ForwardScorecardDashboardDto, ForwardShadowEntryDto, SealBatchReceiptDto, SkillCompactEntry,
    SkillEvolutionProposal, SkillLedgerEvent, SkillViewDto, SumiAgentMemoryStore,
    SumiSkillCuratorTelemetry, WfoValidationInput, build_offline_companion_response,
    classify_companion_intent, current_sumi_boot_instance_id, default_agent_brain_dir,
    is_canonical_sumi_skill, normalize_companion_session_key, sanitize_companion_reply_markdown,
    sha256_str, utc_ms_to_ict_datetime, validate_explicit_companion_session_key,
};
use sumi_cli::agent_tools::{
    AutonomousDojoSparringReport, HumanVsAgentArenaReport, build_advisor_context_and_diagnosis,
    parse_preset_flexible, parse_symbol_key_flexible, playbook_short_code,
    run_autonomous_dojo_sparring,
};
use sumi_core::backtest::{
    BacktestConfig, BacktestRunOptions, StrategyPresetKind, WalkForwardConfig, WalkForwardReport,
    run_walk_forward_validation,
};
use sumi_core::data::Timeframe;
use tauri::{Emitter, State};

use crate::error::{DesktopError, DesktopResult};
use crate::state::AppState;

pub const SUMI_AGENT_STREAM_EVENT: &str = "sumi://agent-stream";
static TURN_CHECKPOINT_RECONCILE_LOCK: StdMutex<()> = StdMutex::new(());
type AgyProbeCacheEntry = (Option<std::ffi::OsString>, Instant, AgyProbeStatus);
static AGY_PROBE_CACHE: std::sync::OnceLock<StdMutex<Option<AgyProbeCacheEntry>>> =
    std::sync::OnceLock::new();
const AGY_PROBE_CACHE_TTL: Duration = Duration::from_secs(60);

fn probe_agy_binary_cached() -> AgyProbeStatus {
    let env_key = std::env::var_os("SUMI_AGY_BIN");
    let cache = AGY_PROBE_CACHE.get_or_init(|| StdMutex::new(None));
    if let Ok(guard) = cache.lock()
        && let Some((ref prev_key, checked_at, ref cached)) = *guard
        && *prev_key == env_key
        && checked_at.elapsed() < AGY_PROBE_CACHE_TTL
    {
        return cached.clone();
    }
    let fresh = probe_agy_binary(None);
    if let Ok(mut guard) = cache.lock() {
        *guard = Some((env_key, Instant::now(), fresh.clone()));
    }
    fresh
}

fn open_memory_fast_or_init(
    brain_dir: &std::path::Path,
) -> Result<SumiAgentMemoryStore, sumi_agent_memory::AgentMemoryError> {
    SumiAgentMemoryStore::open_fast_if_initialized(brain_dir)
        .or_else(|_| SumiAgentMemoryStore::open(brain_dir, None))
}

fn execute_fast_offline_guide_turn(
    data_dir: &std::path::Path,
    prompt_in: &str,
    ticker_in: &str,
    as_of_in: Option<&str>,
    resolved_copilot_sk: &str,
    now_ms: i64,
) -> DesktopResult<AgentChatTurnResponseDto> {
    let brain_dir = default_agent_brain_dir(Some(data_dir));
    let mem =
        open_memory_fast_or_init(&brain_dir).map_err(|e| DesktopError::Internal(e.to_string()))?;
    let routed = build_offline_companion_response(&mem, prompt_in, Some(resolved_copilot_sk))
        .map_err(|e| DesktopError::Internal(e.to_string()))?;

    let turn_nonce = uuid::Uuid::new_v4().simple().to_string();
    let short_nonce = &turn_nonce[..8];
    let u_id = format!("msg_u_{now_ms}_{short_nonce}");
    let a_id = format!("msg_a_{}_{short_nonce}", now_ms + 1);
    let trading_date = as_of_in
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            utc_ms_to_ict_datetime(now_ms)
                .date_naive()
                .format("%Y-%m-%d")
                .to_string()
        });
    let tk_ctx = ticker_in.trim().to_owned();
    let intent_code = Some(routed.intent.code().to_owned());

    let user_msg = CompanionChatMessageDto {
        message_id: u_id.clone(),
        session_key: resolved_copilot_sk.to_owned(),
        role: "user".to_owned(),
        symbol_context: Some(tk_ctx.clone()),
        trading_date: trading_date.clone(),
        content_markdown: prompt_in.to_owned(),
        engine_source: "user".to_owned(),
        intent_code: intent_code.clone(),
        action_chips: Vec::new(),
        agent_action_chips: Vec::new(),
        referenced_skills: Vec::new(),
        created_at_ms: now_ms,
    };
    let assistant_msg = CompanionChatMessageDto {
        message_id: a_id.clone(),
        session_key: resolved_copilot_sk.to_owned(),
        role: "assistant".to_owned(),
        symbol_context: Some(tk_ctx.clone()),
        trading_date,
        content_markdown: routed.offline_reply_markdown.clone(),
        engine_source: "offline_guide_fast".to_owned(),
        intent_code: intent_code.clone(),
        action_chips: routed.action_chips.clone(),
        agent_action_chips: Vec::new(),
        referenced_skills: routed.referenced_skills.clone(),
        created_at_ms: now_ms + 1,
    };
    let _ =
        mem.persist_companion_turn_pair_atomic(&user_msg, &assistant_msg, prompt_in, now_ms + 1);

    Ok(AgentChatTurnResponseDto {
        reply_markdown: routed.offline_reply_markdown,
        runtime_mode: "offline_guide_fast".to_owned(),
        model_used: "sumi-rust-guide-fast-v4.6".to_owned(),
        tool_calls: vec!["sumi_knowledge_search".to_owned()],
        steering_files: Vec::new(),
        action_chips: Vec::new(),
        blind_masked: false,
        acp_error_note: None,
        companion_chips: routed.action_chips,
        session_key: resolved_copilot_sk.to_owned(),
        intent_code,
        symbol_context: Some(tk_ctx),
        user_message_id: Some(u_id),
        assistant_message_id: Some(a_id),
    })
}

struct ActiveTurnCheckpointGuard {
    active_set: Arc<StdMutex<HashSet<String>>>,
    turn_id: String,
}

impl ActiveTurnCheckpointGuard {
    fn register(active_set: Arc<StdMutex<HashSet<String>>>, turn_id: String) -> Self {
        if let Ok(mut guard) = active_set.lock() {
            guard.insert(turn_id.clone());
        }
        Self {
            active_set,
            turn_id,
        }
    }
}

impl Drop for ActiveTurnCheckpointGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.active_set.lock() {
            guard.remove(&self.turn_id);
        }
    }
}

fn reconcile_orphaned_turns_synchronized(
    mem: &SumiAgentMemoryStore,
    active_set: &StdMutex<HashSet<String>>,
    now_ms: i64,
) {
    let _guard = TURN_CHECKPOINT_RECONCILE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let active_snapshot: HashSet<String> = active_set.lock().map(|g| g.clone()).unwrap_or_default();
    // Prior crashed boots (`boot_instance_id != current_sumi_boot_instance_id()`) reconcile at `0ms`;
    // current-boot turns running in RAM (`active_snapshot`) are 100% excluded even across 270s turns!
    let _ = mem.reconcile_orphaned_in_flight_turns_with_context(
        600_000,
        now_ms,
        Some(current_sumi_boot_instance_id()),
        Some(&active_snapshot),
    );
}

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
    #[serde(default)]
    pub session_key: Option<String>,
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
    #[serde(default)]
    pub companion_chips: Vec<CompanionActionChipDto>,
    #[serde(default)]
    pub session_key: String,
    #[serde(default)]
    pub intent_code: Option<String>,
    #[serde(default)]
    pub symbol_context: Option<String>,
    #[serde(default)]
    pub user_message_id: Option<String>,
    #[serde(default)]
    pub assistant_message_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSkillLabSnapshotDto {
    pub skills: Vec<SkillCompactEntry>,
    #[serde(default)]
    pub archived_skills: Vec<SkillCompactEntry>,
    #[serde(default)]
    pub curator_telemetry: Vec<SumiSkillCuratorTelemetry>,
    pub proposals: Vec<SkillEvolutionProposal>,
    pub ledger_events: Vec<SkillLedgerEvent>,
    pub recent_lessons: Vec<AgentLessonRecord>,
}

async fn is_blind_dojo_locked(state: &AppState) -> bool {
    let rg = state.replay.lock().await;
    rg.as_ref().is_some_and(|rt| {
        rt.controller.is_active()
            && rt
                .blind_drill
                .as_ref()
                .is_some_and(|b| b.enabled && !b.revealed)
    })
}

#[tauri::command]
pub async fn agent_get_status_cmd(state: State<'_, AppState>) -> DesktopResult<SumiAgentStatusDto> {
    let blind_locked = is_blind_dojo_locked(&state).await;
    if !blind_locked {
        let _ = state
            .agent_blind_acp_worker
            .reap_if_idle(Duration::from_secs(300))
            .await;
    }
    let catalog = state.agent_acp_worker.catalog_or_default().await;
    let offline_mode = state.is_offline();
    let data_dir = state.data_dir.clone();
    let active_chk_ids = Arc::clone(&state.active_checkpoint_turn_ids);
    let resolved_sumi_mcp_bin = state.resolved_sumi_mcp_bin.display().to_string();
    let now_ms = Utc::now().timestamp_millis();

    tokio::task::spawn_blocking(move || {
        let agy_probe = probe_agy_binary_cached();
        let mem = SumiAgentMemoryStore::open_fast_if_initialized(&default_agent_brain_dir(Some(
            &data_dir,
        )))
        .map_err(|e| DesktopError::Internal(e.to_string()))?;
        reconcile_orphaned_turns_synchronized(&mem, &active_chk_ids, now_ms);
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
pub async fn agent_cancel_chat_turn_cmd<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: State<'_, AppState>,
    session_key: Option<String>,
) -> DesktopResult<bool> {
    let clean_key = session_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let c_main = state.agent_acp_worker.cancel_active_turn(clean_key);
    let c_blind = state.agent_blind_acp_worker.cancel_active_turn(clean_key);
    let cancelled_any = (c_main + c_blind) > 0;
    if cancelled_any {
        let _ = app.emit(
            SUMI_AGENT_STREAM_EVENT,
            &SumiAgentStreamEventDto {
                session_key: clean_key.unwrap_or(COMPANION_DAILY_SESSION_KEY).to_owned(),
                kind: "status".to_owned(),
                text: "cancelled".to_owned(),
                tool_name: None,
            },
        );
    }
    Ok(cancelled_any)
}

#[tauri::command]
pub async fn agent_chat_turn_cmd<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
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

    let prefer_acp_req = input.prefer_live_acp.unwrap_or(true);
    let mkt_db_path = state.market_store.path().to_path_buf();
    let data_dir = state.data_dir.clone();
    let ticker_in = input.ticker.clone();
    let iv_in = input.interval.clone();
    let as_of_in = input.as_of_date.clone();
    let prompt_in = input.prompt.clone();
    let resolved_copilot_sk = normalize_companion_session_key(input.session_key.as_deref());
    let sk_for_routing = resolved_copilot_sk.clone();
    let now_ms = Utc::now().timestamp_millis();

    // `[DEFECT-2]` Sub-15ms Fast-Path for static Guide cards (`!prefer_acp_req` + `OnboardingAndGuide` outside Replay/Blind):
    // Bypasses `build_byte_stable_system_prompt()` and `build_advisor_context_and_diagnosis(...)`
    // (`1,500`-symbol `9-Ball` + OHLCV scan `~2,000ms`), querying `open_fast_if_initialized` directly!
    if !prefer_acp_req
        && replay_blind_ctx.is_none()
        && classify_companion_intent(&prompt_in) == CompanionIntentKind::OnboardingAndGuide
    {
        return tokio::task::spawn_blocking(move || {
            execute_fast_offline_guide_turn(
                &data_dir,
                &prompt_in,
                &ticker_in,
                as_of_in.as_deref(),
                &resolved_copilot_sk,
                now_ms,
            )
        })
        .await
        .map_err(|e| DesktopError::Internal(e.to_string()))?;
    }

    let (
        diag_json,
        advisor_ctx_opt,
        sys_prompt,
        steering_files,
        steering_body,
        blind_masked,
        routed_companion,
        effective_ticker,
        recent_dialogue_xml,
    ) = tokio::task::spawn_blocking(move || -> DesktopResult<_> {
        let mem = open_memory_fast_or_init(&default_agent_brain_dir(Some(&data_dir)))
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
                let swing_r = diag.fox_dna.optimal_fixed_r.clamp(1.5, 2.2);
                let (entry_px, sl, tp1, tp2) = if !is_t0
                    && let Some(ref sig) = diag.sumi_v4_signature
                {
                    let e_px = if sig.recommended_entry > 0.0 {
                        sig.recommended_entry
                    } else {
                        last_px
                    };
                    let raw_sl = sig
                        .recommended_stop_loss
                        .or(sig.flip_zone_price.map(|fz| fz * 0.985))
                        .unwrap_or(e_px * 0.95);
                    let eff_sl = if raw_sl < e_px && raw_sl >= e_px * 0.90 {
                        raw_sl
                    } else {
                        (e_px * 0.95).clamp(e_px * 0.92, e_px * 0.98)
                    };
                    let r = (e_px - eff_sl).max(e_px * 0.015);
                    let t1 = sig
                        .recommended_target_hvn
                        .filter(|&h| h > e_px + 0.5 * r)
                        .unwrap_or(e_px + swing_r * r);
                    let t2 = (t1 + r).max(e_px + (swing_r + 1.0) * r);
                    (e_px, eff_sl, t1, t2)
                } else {
                    let s_px = if is_short {
                        (diag.pa_medio.trend == sumi_core::indicators::MedioTrendState::Downtrend)
                            .then_some(diag.pa_medio.imp_keylevel)
                            .flatten()
                            .filter(|&k| k > last_px)
                            .unwrap_or(last_px * 1.035)
                            .max(last_px * 1.02)
                            .min(last_px * 1.075)
                    } else {
                        (diag.pa_medio.trend == sumi_core::indicators::MedioTrendState::Uptrend)
                            .then_some(diag.pa_medio.imp_keylevel)
                            .flatten()
                            .filter(|&k| k > 0.0 && k < last_px)
                            .unwrap_or(last_px * 0.96)
                            .min(last_px * 0.97)
                            .max(last_px * 0.925)
                    };
                    let r = (last_px - s_px).abs().max(last_px * 0.015);
                    let (t1, t2) = if is_short {
                        (
                            (last_px - swing_r * r).max(1.0),
                            (last_px - (swing_r + 1.0) * r).max(1.0),
                        )
                    } else {
                        (last_px + swing_r * r, last_px + (swing_r + 1.0) * r)
                    };
                    (last_px, s_px, t1, t2)
                };
                let r_dist = (entry_px - sl).abs().max(entry_px * 0.015).max(1.0e-6);
                let (rec_pb, rec_side) = match diag.action_stance.as_str() {
                    "STAND_ASIDE_OR_REDUCE" | "AVOID" | "DEFENSIVE_TRIM" => {
                        ("DEFENSE_S8", "STAND_ASIDE")
                    }
                    "WAIT_AT_KEYLEVEL" => (if is_t0 { "S11" } else { "SUMI_V4" }, "WAIT_LIMIT"),
                    "SHORT_TRIGGER_S11" | "WATCH_SHORT_S11" => ("S11", "SHORT"),
                    "FINGER_REVERSAL_LONG_S11" => ("S11", "LONG"),
                    "ACCUMULATE_1_3" => ("SUMI_V4", "LONG"),
                    _ => (if is_t0 { "S11" } else { "SUMI_V4" }, "LONG"),
                };
                let star_mom_vi = match diag.qmv_blackbox.star_momentum {
                    sumi_core::indicators::QmvStarMomentum::TotHon => "Khỏe hơn TT",
                    sumi_core::indicators::QmvStarMomentum::OnDinh => "Ngang bằng TT",
                    sumi_core::indicators::QmvStarMomentum::KemHon => "Kém hơn TT",
                };
                let ctx = OfflineAdvisorContext {
                    display_symbol: disp.clone(),
                    interval: iv_in.clone(),
                    as_of_label: format!("Replay #{}", replay_candles.len()),
                    blind_drill_unrevealed: blind,
                    is_derivatives_t0: is_t0,
                    exposure_ceiling_label: "Khóa nhân quả Replay".to_owned(),
                    guard_change_cash_alert: false,
                    corporate_safe: true,
                    beneish_label: "Masked".to_owned(),
                    fox_tier_label: diag.fox_dna.behavioral_label_vi.clone(),
                    optimal_fixed_r: diag.fox_dna.optimal_fixed_r,
                    cycle_node_label: format!("{:?}", diag.qmv_cycle.node),
                    blackbox_stars: diag.qmv_blackbox.stars,
                    blackbox_momentum: star_mom_vi.to_owned(),
                    vpa_state_label: diag.qmv_vpa.vpa_state.label_vi().to_owned(),
                    medio_trend_label: format!("{:?}", diag.pa_medio.trend),
                    medio_keylevel: if is_t0 {
                        diag.pa_medio.imp_keylevel
                    } else {
                        let uptrend_kl = (diag.pa_medio.trend
                            == sumi_core::indicators::MedioTrendState::Uptrend)
                            .then_some(diag.pa_medio.imp_keylevel)
                            .flatten()
                            .filter(|&k| k > 0.0 && k < last_px);
                        diag.sumi_v4_signature
                            .as_ref()
                            .and_then(|s| s.flip_zone_price)
                            .filter(|&p| p > 0.0 && p < last_px)
                            .or(uptrend_kl)
                    },
                    medio_diamond: diag.pa_medio.diamond_confluence,
                    medio_no_mans_land: diag.pa_medio.in_no_mans_land,
                    medio_paradox_th4: diag.pa_medio.late_trend_paradox_warning,
                    nukida_active_summary: if is_t0 {
                        diag.pa_nukida.active_123bo.map(|bo| {
                            format!(
                                "{:?} 123BO · Touch {:.2} · SL {:.2}",
                                bo.direction, bo.touch_line, bo.stop_loss
                            )
                        })
                    } else {
                        diag.sumi_v4_signature.as_ref().map(|s| {
                            format!(
                                "{} · Ưu tiên {:.0}/100",
                                s.buy_signal.label_with_qmv_equiv_vi(),
                                s.priority_score
                            )
                        })
                    },
                    nukida_touch_line: if is_t0 {
                        diag.pa_nukida.active_123bo.map(|b| b.touch_line)
                    } else {
                        diag.sumi_v4_signature
                            .as_ref()
                            .and_then(|s| s.flip_zone_price.or(s.vp60_vah))
                    },
                    nukida_score_pct: if is_t0 {
                        ((diag.pa_nukida.internal_factor_bits.count_ones()
                            + diag.pa_nukida.external_factor_bits.count_ones())
                            as f64
                            / 13.0)
                            * 100.0
                    } else {
                        diag.sumi_v4_signature
                            .as_ref()
                            .map_or(50.0, |s| s.priority_score)
                    },
                    recommended_playbook: rec_pb.to_owned(),
                    recommended_side: rec_side.to_owned(),
                    entry_price: entry_px,
                    stop_loss: sl,
                    target_tp1: tp1,
                    target_tp2: tp2,
                    causal_rr: ((tp1 - entry_px).abs() / r_dist).max(0.1),
                };
                let steer = mem.select_context_steering(
                    &disp,
                    diag.fox_dna.money_tier_code.as_deref(),
                    !is_t0 && diag.fox_dna.is_tra_da_under_10k,
                    blind,
                );
                let steer_names: Vec<String> = steer.iter().map(|s| s.file_name.clone()).collect();
                let steer_body = steer
                    .iter()
                    .map(|s| format!("<!-- {} -->\n{}", s.file_name, s.markdown))
                    .collect::<Vec<_>>()
                    .join("\n\n");
                let dialogue_xml = mem
                    .build_recent_companion_dialogue_xml_for_session(
                        Some(&sk_for_routing),
                        blind,
                        6,
                        2_400,
                    )
                    .unwrap_or_default();
                let val = serde_json::to_value(&ctx)
                    .map_err(|e| DesktopError::Internal(e.to_string()))?;
                return Ok((
                    val,
                    Some(ctx),
                    sys_prompt,
                    steer_names,
                    steer_body,
                    blind,
                    None,
                    disp,
                    dialogue_xml,
                ));
            }
        }

        let st_ro = sumi_data::SqliteMarketStore::open_readonly(&mkt_db_path).ok();
        let extracted_sym = mem.resolve_followup_companion_symbol_for_session(
            Some(&sk_for_routing),
            &prompt_in,
            &ticker_in,
            false,
        );
        let target_ticker = if extracted_sym != ticker_in.trim() && !extracted_sym.contains(':') {
            sumi_data::personal_gateway::resolve_and_stitch_migrated_vn_symbol(
                &extracted_sym,
                st_ro.as_ref(),
            )
            .to_string()
        } else {
            extracted_sym
        };

        let diag_attempt = build_advisor_context_and_diagnosis(
            &target_ticker,
            &iv_in,
            as_of_in.as_deref(),
            None,
            Some(&mkt_db_path),
        );

        let (ceiling_short, guard_alert, fox_is_penny) = match &diag_attempt {
            Ok((_, ctx)) => {
                let c_short = if ctx.exposure_ceiling_label.contains("0/3") {
                    "0/3".to_owned()
                } else if ctx.exposure_ceiling_label.contains("1/3") {
                    "1/3".to_owned()
                } else if ctx.exposure_ceiling_label.contains("3/3") {
                    "3/3".to_owned()
                } else {
                    "2/3".to_owned()
                };
                (
                    c_short,
                    ctx.guard_change_cash_alert,
                    ctx.fox_tier_label.contains("Trà Đá"),
                )
            }
            Err(_) => {
                let (live_c, live_g, _) = sumi_cli::agent_tools::evaluate_fast_nine_ball_ceiling(
                    st_ro.as_ref(),
                    as_of_in.as_deref(),
                );
                (live_c, live_g, false)
            }
        };

        let bridge = sumi_yumeko_bridge::YumekoReadOnlyBridge::discover_default();
        let routed = mem
            .route_companion_turn_for_session(
                Some(&sk_for_routing),
                &prompt_in,
                &target_ticker,
                &ceiling_short,
                guard_alert,
                st_ro.as_ref(),
                Some(&bridge),
                as_of_in.as_deref(),
                now_ms,
                false,
                false,
            )
            .ok();

        let fox_money_tier: Option<&str> = diag_attempt.as_ref().ok().and_then(|(_, ctx)| {
            if ctx.fox_tier_label.contains("DT1") {
                Some("DT1")
            } else if ctx.fox_tier_label.contains("DT2") {
                Some("DT2")
            } else {
                None
            }
        });
        let (diag_val, ctx_opt) = match diag_attempt {
            Ok((dv, ctx)) => (dv, Some(ctx)),
            Err(diag_err) => {
                if routed.is_none() {
                    return Err(DesktopError::Validation(diag_err));
                }
                (
                    serde_json::json!({
                        "ticker": target_ticker,
                        "interval": iv_in,
                        "marketDataPendingNote": diag_err,
                        "nineBallCeiling": ceiling_short,
                        "guardChangeAlert": guard_alert,
                    }),
                    None,
                )
            }
        };

        let steer =
            mem.select_context_steering(&target_ticker, fox_money_tier, fox_is_penny, false);
        let steer_names: Vec<String> = steer.iter().map(|s| s.file_name.clone()).collect();
        let steer_body = steer
            .iter()
            .map(|s| format!("<!-- {} -->\n{}", s.file_name, s.markdown))
            .collect::<Vec<_>>()
            .join("\n\n");
        let dialogue_xml = mem
            .build_recent_companion_dialogue_xml_for_session(Some(&sk_for_routing), false, 6, 2_400)
            .unwrap_or_default();
        Ok((
            diag_val,
            ctx_opt,
            sys_prompt,
            steer_names,
            steer_body,
            false,
            routed,
            target_ticker,
            dialogue_xml,
        ))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))??;

    let (base_offline_md, raw_action_chips) = if let Some(ref ctx) = advisor_ctx_opt {
        synthesize_offline_advisor_reply(&input.prompt, ctx)
    } else {
        (
            format!(
                "*Lưu ý dữ liệu biểu đồ:* Kho nến cục bộ chưa có đủ chuỗi nến lịch sử cho `{effective_ticker}` để chấm điểm kỹ thuật 6 bước QMV × PA (hãy bấm **Đồng bộ EOD** hoặc mở mã trên biểu đồ để tải nến)."
            ),
            Vec::new(),
        )
    };
    let companion_chips: Vec<CompanionActionChipDto> = routed_companion
        .as_ref()
        .map(|r| r.action_chips.clone())
        .unwrap_or_default();
    let intent_code: Option<String> = routed_companion
        .as_ref()
        .map(|r| r.intent.code().to_owned());
    let mut action_chips = match routed_companion.as_ref().map(|r| r.intent) {
        None | Some(CompanionIntentKind::PreTradeSymbolCheck) => raw_action_chips,
        Some(_) => Vec::new(),
    };
    if !blind_masked {
        for chip in &mut action_chips {
            chip.ticker.clone_from(&effective_ticker);
        }
    }
    let resolved_symbol_ctx = (!blind_masked).then(|| effective_ticker.clone());
    let turn_nonce = uuid::Uuid::new_v4().simple().to_string();
    let short_nonce = turn_nonce[..8].to_owned();
    let persisted_user_id = (!blind_masked).then(|| format!("msg_u_{now_ms}_{short_nonce}"));
    let persisted_assistant_id =
        (!blind_masked).then(|| format!("msg_a_{}_{short_nonce}", now_ms + 1));

    let offline_md = if let Some(ref r) = routed_companion {
        match r.intent {
            CompanionIntentKind::OnboardingAndGuide
            | CompanionIntentKind::RealPortfolioShield
            | CompanionIntentKind::MistakeForensics2021_2026
            | CompanionIntentKind::RoutineAndReminder => r.offline_reply_markdown.clone(),
            CompanionIntentKind::PreTradeSymbolCheck => {
                format!("{}\n\n---\n\n{}", r.offline_reply_markdown, base_offline_md)
            }
        }
    } else {
        base_offline_md
    };

    // FIX-05: Default to live `agy acp` whenever online (including Blind Drill via zero-MCP blind sandbox!).
    let prefer_acp = prefer_acp_req && !state.is_offline();
    let mut acp_error_note: Option<String> = None;

    let session_key = if blind_masked {
        let disp_sym = advisor_ctx_opt
            .as_ref()
            .map_or(effective_ticker.as_str(), |c| c.display_symbol.as_str());
        format!("blind:{disp_sym}")
    } else {
        resolved_copilot_sk.clone()
    };

    let mut final_resp: Option<AgentChatTurnResponseDto> = None;
    let mut turn_was_cancelled = false;

    if !blind_masked {
        let _ = state
            .agent_blind_acp_worker
            .reap_if_idle(Duration::from_secs(300))
            .await;
    }

    let checkpoint_turn_id = format!("turn_{now_ms}_{short_nonce}");
    let checkpoint_as_of = input
        .as_of_date
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            utc_ms_to_ict_datetime(now_ms)
                .date_naive()
                .format("%Y-%m-%d")
                .to_string()
        });

    let _active_chk_guard = (prefer_acp && !blind_masked).then(|| {
        ActiveTurnCheckpointGuard::register(
            Arc::clone(&state.active_checkpoint_turn_ids),
            checkpoint_turn_id.clone(),
        )
    });
    let mut pending_chk_finish: Option<(&'static str, Option<String>, Option<String>, i64)> = None;

    if prefer_acp {
        // Record Orca-grade `in_flight` Turn Checkpoint with ONLY the clean human prompt (0 synthetic JSON bloat)
        if !blind_masked {
            let dd_chk = state.data_dir.clone();
            let tid_chk = checkpoint_turn_id.clone();
            let sk_chk = session_key.clone();
            let sym_chk = effective_ticker.clone();
            let as_of_chk = checkpoint_as_of.clone();
            let clean_q = input.prompt.clone();
            let _ = tokio::task::spawn_blocking(move || {
                if let Ok(mem) = open_memory_fast_or_init(&default_agent_brain_dir(Some(&dd_chk))) {
                    let _ = mem.begin_turn_checkpoint(
                        &tid_chk, &sk_chk, &sym_chk, &as_of_chk, &clean_q, now_ms,
                    );
                }
            })
            .await;
        }

        let blind_guard_header = if blind_masked {
            "🔒 CHẾ ĐỘ LUYỆN TẬP MÙ (SUMI_BLIND_LOCK=1 — 0% LỘ MÃ GỐC):\n\
             - TUYỆT ĐỐI KHÔNG đoán tên mã gốc hay tra dữ liệu ngoài JSON ẩn danh bên dưới.\n\
             - Thảo luận theo phương pháp Socratic (gợi mở tư duy Cấu trúc Medio, VPA, R:R) với mã ẩn danh được cấp.\n\n"
        } else {
            ""
        };
        let steer_section = if steering_body.trim().is_empty() {
            String::new()
        } else {
            format!("Hướng dẫn ngữ cảnh (Steering):\n{steering_body}\n\n")
        };
        let personal_ctx_section = routed_companion
            .as_ref()
            .filter(|r| !r.injected_context_xml.is_empty())
            .map(|r| format!("{}\n\n", r.injected_context_xml))
            .unwrap_or_default();
        let diag_serialized = serde_json::to_string(&diag_json).unwrap_or_default();
        let clean_vi_presentation_rule = "Quy tắc trình bày bắt buộc: Tuyệt đối KHÔNG in tên biến lập trình tiếng Anh/camelCase/snake_case từ JSON ra màn hình (như pullbackEndedTrigger, active123Bo, diamondConfluence, recommendedStopLoss, box20SupportLow, beneishStatus, exempt_financial, splits_vnd); phải dịch 100% sang nhãn giao dịch tiếng Việt tự nhiên và trình bày bảng Markdown đúng chuẩn GFM (`| Cột | Giá trị |`).";
        let user_turn = format!(
            "{blind_guard_header}{steer_section}{personal_ctx_section}Ngữ cảnh biểu đồ hiện tại (`< 6 KB` từ `sumi-core`):\n```json\n{diag_serialized}\n```\n\n{clean_vi_presentation_rule}\n\nCâu hỏi của Chủ nhân: {}",
            input.prompt
        );
        let delta_turn = format!(
            "{blind_guard_header}{clean_vi_presentation_rule}\n\nCâu hỏi tiếp nối của Chủ nhân (trên cùng ngữ cảnh biểu đồ & danh mục đã gửi ở lượt trước): {}",
            input.prompt
        );
        let effective_as_of_or_bar = advisor_ctx_opt
            .as_ref()
            .map_or(checkpoint_as_of.as_str(), |c| c.as_of_label.as_str());
        let grounded_sig = sha256_str(&format!(
            "{effective_ticker}|{}|{checkpoint_as_of}|{effective_as_of_or_bar}|{blind_masked}|{}|{}|{}",
            input.interval,
            sha256_str(&diag_serialized),
            sha256_str(&steer_section),
            sha256_str(&personal_ctx_section),
        ));

        let (worker, mode_label) = if blind_masked {
            (&state.agent_blind_acp_worker, "agy_acp_blind")
        } else {
            (&state.agent_acp_worker, "agy_acp")
        };
        let new_session_dialogue = (!blind_masked && !recent_dialogue_xml.is_empty())
            .then_some(recent_dialogue_xml.as_str());

        let app_stream = app.clone();
        let dd_partial = state.data_dir.clone();
        let tid_partial = checkpoint_turn_id.clone();
        let save_checkpoints = !blind_masked;
        let partial_state = std::sync::Mutex::new((String::new(), 0usize, Instant::now()));

        let turn_res = worker
            .run_prompt_turn_streaming_cancelable(
                &session_key,
                &sys_prompt,
                new_session_dialogue,
                &user_turn,
                &delta_turn,
                Some(&grounded_sig),
                input.model.as_deref(),
                input.thought_level.as_deref(),
                None,
                |ev| {
                    let _ = app_stream.emit(SUMI_AGENT_STREAM_EVENT, &ev);
                    if save_checkpoints && ev.kind == "message_chunk" && !ev.text.is_empty() {
                        let mut snap_to_flush: Option<String> = None;
                        if let Ok(mut guard) = partial_state.lock() {
                            guard.0.push_str(&ev.text);
                            let grown = guard.0.len().saturating_sub(guard.1);
                            if grown >= 480 || guard.2.elapsed() >= Duration::from_millis(1_500) {
                                guard.1 = guard.0.len();
                                guard.2 = Instant::now();
                                snap_to_flush = Some(guard.0.clone());
                            }
                        }
                        if let Some(partial_snap) = snap_to_flush {
                            let dd = dd_partial.clone();
                            let tid = tid_partial.clone();
                            let ts_ms = Utc::now().timestamp_millis();
                            tokio::task::spawn_blocking(move || {
                                if let Ok(mem) =
                                    open_memory_fast_or_init(&default_agent_brain_dir(Some(&dd)))
                                {
                                    let _ = mem.update_turn_checkpoint_partial(
                                        &tid,
                                        &partial_snap,
                                        ts_ms,
                                    );
                                }
                            });
                        }
                    }
                },
            )
            .await;

        let finish_ts_ms = Utc::now().timestamp_millis();
        match turn_res {
            Ok(SumiAcpTurnOutcome::Completed {
                text: live_text,
                tool_calls: tools,
                catalog: cat,
                ..
            }) if !live_text.trim().is_empty() => {
                if !blind_masked {
                    pending_chk_finish =
                        Some(("completed", Some(live_text.clone()), None, finish_ts_ms));
                }
                let _ = app.emit(
                    SUMI_AGENT_STREAM_EVENT,
                    &SumiAgentStreamEventDto {
                        session_key: session_key.clone(),
                        kind: "status".to_owned(),
                        text: "done".to_owned(),
                        tool_name: None,
                    },
                );
                final_resp = Some(AgentChatTurnResponseDto {
                    reply_markdown: live_text,
                    runtime_mode: mode_label.to_owned(),
                    model_used: input
                        .model
                        .clone()
                        .or(cat.current_model)
                        .unwrap_or_else(|| "gemini-4-neon".to_owned()),
                    tool_calls: tools,
                    steering_files: steering_files.clone(),
                    action_chips: action_chips.clone(),
                    blind_masked,
                    acp_error_note: None,
                    companion_chips: companion_chips.clone(),
                    session_key: session_key.clone(),
                    intent_code: intent_code.clone(),
                    symbol_context: resolved_symbol_ctx.clone(),
                    user_message_id: persisted_user_id.clone(),
                    assistant_message_id: persisted_assistant_id.clone(),
                });
            }
            Ok(SumiAcpTurnOutcome::Cancelled {
                partial_text,
                tool_calls: tools,
                catalog: cat,
            }) => {
                turn_was_cancelled = true;
                let cancelled_reply = if partial_text.trim().is_empty() {
                    "*(Đã dừng lượt trả lời theo yêu cầu Esc)*".to_owned()
                } else {
                    format!(
                        "{}\n\n*(Đã dừng lượt trả lời theo yêu cầu Esc)*",
                        partial_text.trim()
                    )
                };
                if !blind_masked {
                    pending_chk_finish = Some((
                        "cancelled",
                        Some(partial_text.clone()),
                        Some("user_esc_cancelled".to_owned()),
                        finish_ts_ms,
                    ));
                }
                final_resp = Some(AgentChatTurnResponseDto {
                    reply_markdown: cancelled_reply,
                    runtime_mode: mode_label.to_owned(),
                    model_used: input
                        .model
                        .clone()
                        .or(cat.current_model)
                        .unwrap_or_else(|| "gemini-4-neon".to_owned()),
                    tool_calls: tools,
                    steering_files: steering_files.clone(),
                    action_chips: action_chips.clone(),
                    blind_masked,
                    acp_error_note: None,
                    companion_chips: companion_chips.clone(),
                    session_key: session_key.clone(),
                    intent_code: intent_code.clone(),
                    symbol_context: resolved_symbol_ctx.clone(),
                    user_message_id: persisted_user_id.clone(),
                    assistant_message_id: persisted_assistant_id.clone(),
                });
            }
            Ok(_) => {
                if !blind_masked {
                    pending_chk_finish = Some((
                        "completed",
                        None,
                        Some("empty_end_turn_rust_fallback".to_owned()),
                        finish_ts_ms,
                    ));
                }
                acp_error_note = Some(
                    "Antigravity ACP (`agy acp`) trả về phản hồi rỗng — đã chuyển sang bản phân tích định lượng dự phòng từ động cơ Rust."
                        .to_owned(),
                );
            }
            Err(fail) => {
                if !blind_masked {
                    pending_chk_finish = Some((
                        "completed",
                        None,
                        Some(format!("{:?}", fail.kind)),
                        finish_ts_ms,
                    ));
                }
                acp_error_note = Some(format!(
                    "{} — bên dưới là bản phân tích định lượng dự phòng từ động cơ Rust:",
                    fail.user_message_vi
                ));
            }
        }
    }
    let _ = turn_was_cancelled;

    let mut resp = final_resp.unwrap_or_else(|| {
        let final_offline_md = if let Some(ref note) = acp_error_note {
            format!("> **⚠️ Thông báo chuyển dự phòng ACP:** {note}\n\n{offline_md}")
        } else {
            offline_md
        };
        AgentChatTurnResponseDto {
            reply_markdown: final_offline_md,
            runtime_mode: "deterministic_offline".to_owned(),
            model_used: "sumi-rust-advisor-v3.4".to_owned(),
            tool_calls: vec![
                "sumi_symbol_6step_diagnosis".to_owned(),
                "sumi_pretrade_mistake_guard".to_owned(),
            ],
            steering_files,
            action_chips,
            blind_masked,
            acp_error_note,
            companion_chips,
            session_key: session_key.clone(),
            intent_code: intent_code.clone(),
            symbol_context: resolved_symbol_ctx,
            user_message_id: persisted_user_id.clone(),
            assistant_message_id: persisted_assistant_id.clone(),
        }
    });
    resp.reply_markdown = sanitize_companion_reply_markdown(&resp.reply_markdown);

    // Persist non-blind daily companion conversation turns into `companion_chat_messages`
    if !blind_masked {
        let data_dir_persist = state.data_dir.clone();
        let user_txt = input.prompt.clone();
        let tk_ctx = effective_ticker;
        let reply_txt = resp.reply_markdown.clone();
        let rt_mode = resp.runtime_mode.clone();
        let chips_persist = resp.companion_chips.clone();
        let agent_chips_persist: Vec<serde_json::Value> = resp
            .action_chips
            .iter()
            .filter_map(|c| serde_json::to_value(c).ok())
            .collect();
        let skills_persist = routed_companion
            .as_ref()
            .map(|r| r.referenced_skills.clone())
            .unwrap_or_default();
        let intent_persist = resp.intent_code.clone();
        let as_of_persist = input.as_of_date.clone();
        let u_id = persisted_user_id.unwrap_or_else(|| format!("msg_u_{now_ms}_{short_nonce}"));
        let a_id =
            persisted_assistant_id.unwrap_or_else(|| format!("msg_a_{}_{short_nonce}", now_ms + 1));
        let tool_calls_persist = resp.tool_calls.clone();
        let tid_finish = checkpoint_turn_id.clone();
        let sk_persist = resolved_copilot_sk;
        let _ = tokio::task::spawn_blocking(move || {
            if let Ok(mem) =
                open_memory_fast_or_init(&default_agent_brain_dir(Some(&data_dir_persist)))
            {
                let trading_date = as_of_persist
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(|| {
                        utc_ms_to_ict_datetime(now_ms)
                            .date_naive()
                            .format("%Y-%m-%d")
                            .to_string()
                    });
                // Record 0-LLM usage telemetry for any active Learned Skill referenced during this turn
                let mut used_learned: HashSet<String> = HashSet::new();
                for sk in &skills_persist {
                    if !is_canonical_sumi_skill(sk) {
                        used_learned.insert(sk.clone());
                    }
                }
                if let Ok(compact_skills) = mem.list_skills_compact() {
                    let reply_low = reply_txt.to_ascii_lowercase();
                    let tools_low = tool_calls_persist.join(" ").to_ascii_lowercase();
                    for sk in compact_skills {
                        if sk.tier == "learned" {
                            let slug_low = sk.name.to_ascii_lowercase();
                            if reply_low.contains(&slug_low) || tools_low.contains(&slug_low) {
                                used_learned.insert(sk.name);
                            }
                        }
                    }
                }
                for sk_name in used_learned {
                    let _ = mem.record_skill_usage(&sk_name, &trading_date, now_ms);
                }
                let _ = mem.append_companion_chat_message(&CompanionChatMessageDto {
                    message_id: u_id,
                    session_key: sk_persist.clone(),
                    role: "user".to_owned(),
                    symbol_context: Some(tk_ctx.clone()),
                    trading_date: trading_date.clone(),
                    content_markdown: user_txt.clone(),
                    engine_source: "user".to_owned(),
                    intent_code: intent_persist.clone(),
                    action_chips: Vec::new(),
                    agent_action_chips: Vec::new(),
                    referenced_skills: Vec::new(),
                    created_at_ms: now_ms,
                });
                let _ = mem.append_companion_chat_message(&CompanionChatMessageDto {
                    message_id: a_id,
                    session_key: sk_persist.clone(),
                    role: "assistant".to_owned(),
                    symbol_context: Some(tk_ctx),
                    trading_date,
                    content_markdown: reply_txt,
                    engine_source: rt_mode,
                    intent_code: intent_persist,
                    action_chips: chips_persist,
                    agent_action_chips: agent_chips_persist,
                    referenced_skills: skills_persist,
                    created_at_ms: now_ms + 1,
                });
                let _ =
                    mem.touch_companion_chat_session_on_turn(&sk_persist, &user_txt, now_ms + 1);
                if let Some((chk_status, chk_partial, chk_reason, chk_ts)) = pending_chk_finish {
                    let _ = mem.finish_turn_checkpoint(
                        &tid_finish,
                        chk_status,
                        chk_partial.as_deref(),
                        chk_reason.as_deref(),
                        chk_ts,
                    );
                }
            }
        })
        .await;
    }

    Ok(resp)
}

#[tauri::command]
pub async fn agent_list_companion_chat_cmd(
    state: State<'_, AppState>,
    session_key: Option<String>,
    limit: Option<usize>,
) -> DesktopResult<Vec<CompanionChatMessageDto>> {
    if is_blind_dojo_locked(&state).await {
        return Ok(Vec::new());
    }
    let resolved_sk = normalize_companion_session_key(session_key.as_deref());
    let data_dir = state.data_dir.clone();
    let active_chk_ids = Arc::clone(&state.active_checkpoint_turn_ids);
    let now_ms = Utc::now().timestamp_millis();
    tokio::task::spawn_blocking(move || {
        let mem = SumiAgentMemoryStore::open_fast_if_initialized(&default_agent_brain_dir(Some(
            &data_dir,
        )))
        .map_err(|e| DesktopError::Internal(e.to_string()))?;
        reconcile_orphaned_turns_synchronized(&mem, &active_chk_ids, now_ms);
        mem.list_companion_chat_messages(Some(&resolved_sk), limit.unwrap_or(120))
            .map_err(|e| DesktopError::Internal(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[tauri::command]
pub async fn agent_clear_companion_chat_cmd(
    state: State<'_, AppState>,
    session_key: Option<String>,
) -> DesktopResult<usize> {
    if is_blind_dojo_locked(&state).await {
        return Err(DesktopError::Validation(
            "Đang thi mù Blind Dojo — lịch sử phiên trò chuyện chính đang được khóa bảo mật."
                .to_owned(),
        ));
    }
    let resolved_sk = match session_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => validate_explicit_companion_session_key(raw)
            .map_err(|e| DesktopError::Validation(e.to_string()))?,
        None => COMPANION_DAILY_SESSION_KEY.to_owned(),
    };
    let sk_for_db = resolved_sk.clone();
    let data_dir = state.data_dir.clone();
    let cleared = tokio::task::spawn_blocking(move || {
        let mem = SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(&data_dir)), None)
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        mem.clear_companion_chat_session(Some(&sk_for_db))
            .map_err(|e| DesktopError::Internal(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))??;
    state
        .agent_acp_worker
        .invalidate_session(&resolved_sk)
        .await;
    Ok(cleared)
}

#[tauri::command]
pub async fn agent_list_companion_chat_sessions_cmd(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> DesktopResult<Vec<CompanionChatSessionSummaryDto>> {
    if is_blind_dojo_locked(&state).await {
        return Ok(Vec::new());
    }
    let data_dir = state.data_dir.clone();
    let cap = limit.unwrap_or(60);
    tokio::task::spawn_blocking(move || {
        let mem = SumiAgentMemoryStore::open_fast_if_initialized(&default_agent_brain_dir(Some(
            &data_dir,
        )))
        .map_err(|e| DesktopError::Internal(e.to_string()))?;
        mem.list_companion_chat_sessions(cap)
            .map_err(|e| DesktopError::Internal(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[tauri::command]
pub async fn agent_create_companion_chat_session_cmd(
    state: State<'_, AppState>,
    title: Option<String>,
) -> DesktopResult<CompanionChatSessionSummaryDto> {
    if is_blind_dojo_locked(&state).await {
        return Err(DesktopError::Validation(
            "Đang thi mù Blind Dojo — không tạo phiên hội thoại chính mới khi chưa lật đề."
                .to_owned(),
        ));
    }
    let data_dir = state.data_dir.clone();
    let now_ms = Utc::now().timestamp_millis();
    tokio::task::spawn_blocking(move || {
        let mem = SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(&data_dir)), None)
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        mem.create_companion_chat_session(title.as_deref(), now_ms)
            .map_err(|e| DesktopError::Validation(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[tauri::command]
pub async fn agent_rename_companion_chat_session_cmd(
    state: State<'_, AppState>,
    session_key: String,
    title: String,
) -> DesktopResult<CompanionChatSessionSummaryDto> {
    if is_blind_dojo_locked(&state).await {
        return Err(DesktopError::Validation(
            "Đang thi mù Blind Dojo — không đổi tên phiên hội thoại chính khi chưa lật đề."
                .to_owned(),
        ));
    }
    let data_dir = state.data_dir.clone();
    let now_ms = Utc::now().timestamp_millis();
    tokio::task::spawn_blocking(move || {
        let mem = SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(&data_dir)), None)
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        mem.rename_companion_chat_session(&session_key, &title, now_ms)
            .map_err(|e| DesktopError::Validation(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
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
#[allow(clippy::too_many_arguments)]
pub async fn agent_run_arena_duel_cmd(
    state: State<'_, AppState>,
    ticker: String,
    interval: String,
    use_journal_trades: bool,
    use_real_history: Option<bool>,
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
            let _ =
                crate::commands::broker::ensure_broker_synced(&state, &ticker, &interval).await?;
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
    let data_dir = state.data_dir.clone();
    let want_real = use_real_history.unwrap_or(use_journal_trades);

    tokio::task::spawn_blocking(move || {
        let mut symbol_trades = closed_trades;
        let mut symbol_quarantine = quarantined_ids;
        let mut portfolio_ref = sumi_cli::agent_tools::ArenaPortfolioReferenceInput {
            base_capital_vnd: 500_000_000.0,
            trade_source_mode: (!symbol_trades.is_empty())
                .then(|| "paper_broker_symbol_duel".to_owned()),
            ..sumi_cli::agent_tools::ArenaPortfolioReferenceInput::default()
        };

        if want_real
            && let Ok(mem) =
                SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(&data_dir)), None)
        {
            if let Ok(Some(ws)) = mem.load_cached_personal_portfolio()
                && ws.nav_vnd > 1.0
            {
                portfolio_ref.base_capital_vnd = ws.nav_vnd;
            }
            let st_ro = sumi_data::SqliteMarketStore::open_readonly(&mkt_db).ok();
            let eff_as_of = as_of_date.clone().unwrap_or_else(|| {
                sumi_agent_memory::utc_ms_to_ict_datetime(Utc::now().timestamp_millis())
                    .date_naive()
                    .format("%Y-%m-%d")
                    .to_string()
            });
            let bridge = sumi_yumeko_bridge::YumekoReadOnlyBridge::discover_default();
            if let Ok(rep) =
                mem.compute_personal_forensics(st_ro.as_ref(), Some(&bridge), &eff_as_of, true)
            {
                let (all_trs, all_q) =
                    sumi_core::forensics::campaigns_to_arena_closed_trades(&rep.campaigns, None);
                portfolio_ref.portfolio_closed_trades = all_trs;
                portfolio_ref.portfolio_quarantined_ids = all_q.into_iter().collect();

                let (sym_real_trs, sym_real_q) =
                    sumi_core::forensics::campaigns_to_arena_closed_trades(
                        &rep.campaigns,
                        Some(&sym.symbol),
                    );
                if !sym_real_trs.is_empty() {
                    symbol_trades = sym_real_trs;
                    symbol_quarantine = sym_real_q.into_iter().collect();
                    portfolio_ref.trade_source_mode = Some("twin_dojo_journal".to_owned());
                }
            }
        }

        sumi_cli::agent_tools::run_human_vs_agent_arena_with_portfolio_ref(
            &ticker,
            &interval,
            user_playbook.as_deref(),
            agent_playbook.as_deref(),
            &symbol_trades,
            &symbol_quarantine,
            (use_journal_trades || want_real).then_some(&portfolio_ref),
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
    let data_dir = state.data_dir.clone();
    tokio::task::spawn_blocking(move || {
        let mem = SumiAgentMemoryStore::open_fast_if_initialized(&default_agent_brain_dir(Some(
            &data_dir,
        )))
        .map_err(|e| DesktopError::Internal(e.to_string()))?;
        let now_ms = Utc::now().timestamp_millis();
        let today_ict = utc_ms_to_ict_datetime(now_ms)
            .date_naive()
            .format("%Y-%m-%d")
            .to_string();
        let _ = mem.run_deterministic_skill_curator(&today_ict, now_ms);
        let skills = mem
            .list_skills_compact()
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        let archived_skills = mem.list_archived_learned_skills_compact();
        let curator_telemetry = mem.list_skill_curator_telemetry().unwrap_or_default();
        let proposals = mem
            .list_skill_proposals()
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        let ledger_events = mem
            .read_ledger_events()
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        let recall = mem
            .recall_pit_memory(None, "2099-12-31", 15)
            .map_err(|e| DesktopError::Internal(e.to_string()))?;

        let recent_lessons = if blind_locked {
            recall
                .lessons
                .into_iter()
                .map(|mut les| {
                    les.lesson_markdown = redact_blind_lesson_markdown_ipc(
                        &les.lesson_markdown,
                        les.symbol.as_deref(),
                    );
                    les.symbol = Some("MÃ ẨN".to_owned());
                    les.created_date = "🔒 Ẩn ngày".to_owned();
                    les.resolved_date = "🔒 Ẩn ngày".to_owned();
                    les
                })
                .collect()
        } else {
            recall.lessons
        };

        Ok(AgentSkillLabSnapshotDto {
            skills,
            archived_skills,
            curator_telemetry,
            proposals,
            ledger_events,
            recent_lessons,
        })
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

fn redact_blind_lesson_markdown_ipc(markdown: &str, symbol: Option<&str>) -> String {
    let mut out = String::with_capacity(markdown.len());
    let bytes = markdown.as_bytes();
    let mut i = 0usize;

    let is_word_byte = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let bare_up = symbol
        .and_then(|s| s.split(':').next_back())
        .map(str::trim)
        .filter(|b| b.len() >= 3 && !b.starts_with("MÃ"))
        .map(str::to_ascii_uppercase);

    while i < bytes.len() {
        let prev_word = i > 0 && is_word_byte(bytes[i - 1]);

        // 1. Scrub `HOSE:XYZ`, `HNX:XYZ`, `UPCOM:XYZ`
        if !prev_word {
            let mut matched_pref_len = None;
            for pref in ["HOSE:", "HNX:", "UPCOM:"] {
                if bytes[i..].len() > pref.len()
                    && bytes[i..i + pref.len()].eq_ignore_ascii_case(pref.as_bytes())
                {
                    let mut j = i + pref.len();
                    while j < bytes.len() && bytes[j].is_ascii_alphanumeric() {
                        j += 1;
                    }
                    let tk_len = j - (i + pref.len());
                    let next_word = j < bytes.len() && is_word_byte(bytes[j]);
                    if (2..=12).contains(&tk_len) && !next_word {
                        matched_pref_len = Some(j - i);
                        break;
                    }
                }
            }
            if let Some(span) = matched_pref_len {
                out.push_str("MÃ ẨN");
                i += span;
                continue;
            }

            // 2. Scrub `YYYY-MM-DD` (10 bytes) and `DD/MM/YYYY` (10 bytes)
            if i + 10 <= bytes.len() && (i + 10 == bytes.len() || !is_word_byte(bytes[i + 10])) {
                let s = &bytes[i..i + 10];
                let iso_date = s[0].is_ascii_digit()
                    && s[1].is_ascii_digit()
                    && s[2].is_ascii_digit()
                    && s[3].is_ascii_digit()
                    && s[4] == b'-'
                    && s[5].is_ascii_digit()
                    && s[6].is_ascii_digit()
                    && s[7] == b'-'
                    && s[8].is_ascii_digit()
                    && s[9].is_ascii_digit();
                let dmy_date = s[0].is_ascii_digit()
                    && s[1].is_ascii_digit()
                    && s[2] == b'/'
                    && s[3].is_ascii_digit()
                    && s[4].is_ascii_digit()
                    && s[5] == b'/'
                    && s[6].is_ascii_digit()
                    && s[7].is_ascii_digit()
                    && s[8].is_ascii_digit()
                    && s[9].is_ascii_digit();
                if iso_date || dmy_date {
                    out.push_str("🔒 Ẩn ngày");
                    i += 10;
                    continue;
                }
            }

            // 3. Scrub word-bounded `bare_up` symbol case-insensitively
            if let Some(ref bare) = bare_up {
                let blen = bare.len();
                if i + blen <= bytes.len()
                    && bytes[i..i + blen].eq_ignore_ascii_case(bare.as_bytes())
                    && (i + blen == bytes.len() || !is_word_byte(bytes[i + blen]))
                {
                    out.push_str("MÃ ẨN");
                    i += blen;
                    continue;
                }
            }
        }

        let ch = markdown[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

#[tauri::command]
pub async fn agent_view_skill_cmd(
    state: State<'_, AppState>,
    skill_name: String,
) -> DesktopResult<SkillViewDto> {
    let data_dir = state.data_dir.clone();
    tokio::task::spawn_blocking(move || {
        let mem = SumiAgentMemoryStore::open_fast_if_initialized(&default_agent_brain_dir(Some(
            &data_dir,
        )))
        .map_err(|e| DesktopError::Internal(e.to_string()))?;
        mem.view_skill(&skill_name)
            .map_err(|e| DesktopError::Validation(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

const MIN_WFO_SKILL_OOS_TRADES: usize = 30;
const MAX_WFO_BASKET_SYMBOLS: usize = 12;
const WFO_SKILL_INITIAL_CAPITAL_VND: f64 = 500_000_000.0;

/// Representative `QMV Core / VN30` liquid sector leaders used to expand OOS sample size (`N >= 30`)
/// when a single equity ticker (`activePane.ticker`, e.g. `HOSE:FPT`) produces `< 30` 5-Fold OOS trades.
const QMV_CORE_WFO_REPRESENTATIVE_BASKET: &[&str] = &[
    "HOSE:FPT", "HOSE:VCB", "HOSE:HPG", "HOSE:SSI", "HOSE:MBB", "HOSE:ACB", "HOSE:MWG", "HOSE:DGC",
    "HOSE:VNM", "HOSE:TCB", "HOSE:CTG", "HOSE:GMD",
];

fn is_derivative_wfo_symbol(sym: &sumi_data::types::SymbolKey) -> bool {
    let up = sym.symbol.to_ascii_uppercase();
    up.contains("VN30F") || up.contains("VN100F") || up.ends_with("F1!")
}

fn run_single_symbol_5fold_wfo(
    store: &sumi_data::SqliteMarketStore,
    sym: &sumi_data::types::SymbolKey,
    preset: StrategyPresetKind,
    tf: Timeframe,
    candles: &[sumi_core::model::Candle],
) -> WalkForwardReport {
    let mut cfg = BacktestConfig::for_qmv_playbook(preset, WFO_SKILL_INITIAL_CAPITAL_VND);
    if is_derivative_wfo_symbol(sym) {
        cfg.lot_step = 1.0;
        cfg.commission_bps = 2.0;
        cfg.tax_sell_bps = 0.0;
        cfg.slippage_bps = 2.0;
        cfg.risk.min_holding_bars = 0;
        cfg.enforce_vn_microstructure = false;
        cfg.enforce_qmv_tier_domain_gate = false;
        cfg.min_entry_avg_vol_20 = 0.0;
        if preset == StrategyPresetKind::PaTwoWayDerivatives {
            cfg.direction_mode = sumi_core::backtest::StrategyDirectionMode::LongShort;
        }
        cfg.sanitize();
    } else {
        // Equal 1-slot notional (`125M VND` = `12.5%` of `1B` 8-Slot Gearbox, `1:1` with `sumi-lab`)
        // prevents late-fold compounding from overweighting Fold 5 sideways losses 5x over Fold 1-3 wins.
        cfg.sizing = sumi_core::backtest::PositionSizingMode::FixedNotional(125_000_000.0);
        sumi_cli::agent_tools::attach_vn_daily_context_from_store(
            Some(store),
            sym,
            tf,
            candles,
            None,
            &mut cfg,
        );
    }
    run_walk_forward_validation(
        sym.ticker(),
        tf,
        candles,
        &cfg,
        WalkForwardConfig {
            fold_count: 5,
            ..WalkForwardConfig::default()
        },
        BacktestRunOptions::default(),
    )
}

fn compute_equal_weight_basket_oos_max_dd_pct(reports: &[(String, WalkForwardReport)]) -> f64 {
    if reports.len() <= 1 {
        return reports
            .first()
            .map_or(0.0, |(_, r)| r.stitched_oos_tearsheet.max_drawdown_pct);
    }
    let mut events: Vec<(i64, usize, f64)> = Vec::new();
    for (s_idx, (_, rep)) in reports.iter().enumerate() {
        for pt in &rep.stitched_oos_curve {
            events.push((pt.timestamp, s_idx, pt.equity));
        }
    }
    if events.is_empty() {
        return reports
            .iter()
            .map(|(_, r)| r.stitched_oos_tearsheet.max_drawdown_pct)
            .sum::<f64>()
            / (reports.len() as f64);
    }
    events.sort_by_key(|(ts, s_idx, _)| (*ts, *s_idx));

    let m = reports.len();
    let mut slot_equities = vec![WFO_SKILL_INITIAL_CAPITAL_VND; m];
    let mut peak_total = WFO_SKILL_INITIAL_CAPITAL_VND * (m as f64);
    let mut max_dd_pct = 0.0_f64;

    let mut idx = 0usize;
    while idx < events.len() {
        let cur_ts = events[idx].0;
        while idx < events.len() && events[idx].0 == cur_ts {
            let (_, s_idx, eq) = events[idx];
            if eq.is_finite() && eq >= 0.0 {
                slot_equities[s_idx] = eq;
            }
            idx += 1;
        }
        let total_eq: f64 = slot_equities.iter().sum();
        if total_eq > peak_total {
            peak_total = total_eq;
        } else if peak_total > 1.0e-9 {
            let dd = ((peak_total - total_eq) / peak_total) * 100.0;
            if dd > max_dd_pct {
                max_dd_pct = dd;
            }
        }
    }
    max_dd_pct
}

fn compute_raw_cagr_wfe_pct(reports: &[(String, WalkForwardReport)]) -> f64 {
    if reports.is_empty() {
        return 0.0;
    }
    if reports.len() == 1 {
        return reports[0].1.wfe_pct.unwrap_or(0.0);
    }
    let mut is_rates = Vec::new();
    let mut weighted_oos_rate_sum = 0.0_f64;
    let mut total_oos_bars = 0_usize;

    for (_, rep) in reports {
        for fold in &rep.folds {
            let is_bars = fold.is_end_bar.saturating_sub(fold.is_start_bar).max(1);
            let is_ratio =
                (fold.is_tearsheet.final_equity / WFO_SKILL_INITIAL_CAPITAL_VND).max(0.0);
            if is_ratio > 0.0 {
                is_rates.push(is_ratio.powf(1.0 / (is_bars as f64)) - 1.0);
            } else {
                is_rates.push(-1.0);
            }
        }
        if let Some(first_oos) = rep.first_oos_bar_index {
            let oos_bars = rep.total_bars.saturating_sub(first_oos);
            if oos_bars > 0 {
                let oos_ratio = (rep.stitched_oos_tearsheet.final_equity
                    / WFO_SKILL_INITIAL_CAPITAL_VND)
                    .max(0.0);
                let oos_rate = if oos_ratio > 0.0 {
                    oos_ratio.powf(1.0 / (oos_bars as f64)) - 1.0
                } else {
                    -1.0
                };
                weighted_oos_rate_sum += oos_rate * (oos_bars as f64);
                total_oos_bars += oos_bars;
            }
        }
    }

    let mean_is_rate = if is_rates.is_empty() {
        0.0
    } else {
        is_rates.iter().sum::<f64>() / (is_rates.len() as f64)
    };
    let mean_oos_rate = if total_oos_bars > 0 {
        weighted_oos_rate_sum / (total_oos_bars as f64)
    } else {
        0.0
    };

    if mean_is_rate > 1.0e-9 {
        (mean_oos_rate / mean_is_rate) * 100.0
    } else {
        let finite_wfes: Vec<f64> = reports
            .iter()
            .filter_map(|(_, r)| r.wfe_pct.filter(|v| v.is_finite()))
            .collect();
        if finite_wfes.is_empty() {
            0.0
        } else {
            finite_wfes.iter().sum::<f64>() / (finite_wfes.len() as f64)
        }
    }
}

/// Evaluates Out-of-Sample Expectancy & Profit-Factor Retention across the pooled 5-fold basket (`[P1-08]`):
/// - **Hard Fail-Honest Guard:** Any strategy with net OOS loss (`gross_profit <= gross_loss` or `oos_pf <= 1.0`)
///   strictly returns `<= 0.0%` and is unconditionally rejected!
/// - Otherwise compares pooled OOS Profit Factor against the de-overfitted median fold IS Profit Factor
///   (`is_ref_pf = median_is_pf.clamp(1.15, 2.10)`), eliminating false rejections caused by dividing
///   unhedged 2022 bear-market single-stock CAGR by grid-peak IS CAGR maxima.
fn compute_pooled_basket_wfe_pct(reports: &[(String, WalkForwardReport)]) -> f64 {
    if reports.is_empty() {
        return 0.0;
    }
    let gross_profit: f64 = reports
        .iter()
        .flat_map(|(_, r)| &r.stitched_oos_trades)
        .filter(|t| t.net_pnl > 0.0)
        .map(|t| t.net_pnl)
        .sum();
    let gross_loss: f64 = reports
        .iter()
        .flat_map(|(_, r)| &r.stitched_oos_trades)
        .filter(|t| t.net_pnl < 0.0)
        .map(|t| t.net_pnl.abs())
        .sum();

    let oos_pf = if !reports[0].1.stitched_oos_trades.is_empty() || reports.len() > 1 {
        if gross_loss > 1.0e-9 {
            gross_profit / gross_loss
        } else if gross_profit > 0.0 {
            9.99
        } else {
            0.0
        }
    } else {
        reports[0]
            .1
            .stitched_oos_tearsheet
            .profit_factor
            .unwrap_or(0.0)
    };

    if !oos_pf.is_finite() || oos_pf <= 1.0 || gross_profit <= gross_loss {
        return ((oos_pf - 1.0) * 100.0).min(0.0);
    }

    let mut is_pfs: Vec<f64> = reports
        .iter()
        .flat_map(|(_, rep)| &rep.folds)
        .filter_map(|fold| {
            fold.is_tearsheet
                .profit_factor
                .filter(|pf| pf.is_finite() && *pf > 0.0)
                .map(|pf| pf.min(9.99))
        })
        .collect();
    is_pfs.sort_by(f64::total_cmp);
    let median_is_pf = if is_pfs.is_empty() {
        1.50
    } else {
        let mid = is_pfs.len() / 2;
        if is_pfs.len().is_multiple_of(2) {
            0.5 * (is_pfs[mid - 1] + is_pfs[mid])
        } else {
            is_pfs[mid]
        }
    };
    let is_ref_pf = median_is_pf.clamp(1.15, 2.10);
    let pf_retention_pct = ((oos_pf / is_ref_pf) * 100.0).clamp(0.0, 140.0);
    let raw_cagr_wfe = compute_raw_cagr_wfe_pct(reports);
    if raw_cagr_wfe.is_finite() && oos_pf >= 1.05 {
        pf_retention_pct.max(raw_cagr_wfe.clamp(0.0, 140.0))
    } else {
        pf_retention_pct
    }
}

fn compute_pooled_basket_plateau_pct(reports: &[(String, WalkForwardReport)]) -> f64 {
    if reports.is_empty() {
        return 0.0;
    }
    let mean_single_stock = reports
        .iter()
        .map(|(_, r)| r.plateau.profitable_variants_pct)
        .sum::<f64>()
        / (reports.len() as f64);
    if reports.len() <= 1 {
        return mean_single_stock;
    }
    let grid_len = reports[0].1.grid_variant_returns_pct.len();
    if grid_len == 0
        || !reports
            .iter()
            .all(|(_, r)| r.grid_variant_returns_pct.len() == grid_len)
    {
        return mean_single_stock;
    }
    let m = reports.len() as f64;
    let pooled_variant_returns: Vec<f64> = (0..grid_len)
        .map(|v_idx| {
            reports
                .iter()
                .map(|(_, r)| r.grid_variant_returns_pct[v_idx])
                .sum::<f64>()
                / m
        })
        .collect();
    let pooled_plateau =
        sumi_core::backtest::compute_plateau_stability_from_returns(&pooled_variant_returns)
            .profitable_variants_pct;
    pooled_plateau.max(mean_single_stock)
}

pub(crate) fn propose_wfo_skill_with_basket_expansion(
    mkt_db: &std::path::Path,
    data_dir: &std::path::Path,
    skill_name: &str,
    ticker: &str,
    playbook: &str,
    patch_markdown: &str,
) -> DesktopResult<SkillEvolutionProposal> {
    let sym = parse_symbol_key_flexible(ticker).map_err(DesktopError::Validation)?;
    let store = sumi_data::SqliteMarketStore::open_readonly(mkt_db)?;
    let preset = parse_preset_flexible(playbook);
    let is_deriv =
        is_derivative_wfo_symbol(&sym) || preset == StrategyPresetKind::PaTwoWayDerivatives;

    let mut primary_tf = Timeframe::D1;
    let mut candles: Vec<sumi_core::model::Candle> = Vec::new();
    if is_deriv {
        for (iv_str, tf_cand, max_bars, min_req) in [
            ("1h", Timeframe::H1, 4_500_usize, 300_usize),
            ("15m", Timeframe::M15, 6_000_usize, 300_usize),
            ("1D", Timeframe::D1, 2_500_usize, 150_usize),
        ] {
            let (loaded, _) = sumi_cli::agent_tools::load_causal_candles(
                Some(&store),
                &sym,
                iv_str,
                None,
                max_bars,
            );
            if loaded.len() >= min_req {
                primary_tf = tf_cand;
                candles = loaded;
                break;
            }
        }
    } else {
        let (loaded, _) =
            sumi_cli::agent_tools::load_causal_candles(Some(&store), &sym, "1D", None, 3_200);
        candles = loaded;
    }
    if candles.len() < 150 {
        return Err(DesktopError::Validation(
            "Cần tối thiểu 150 phiên lịch sử để chạy kiểm định WFO 5-Fold cho kỹ năng mới"
                .to_owned(),
        ));
    }

    let mut primary_wf = run_single_symbol_5fold_wfo(&store, &sym, preset, primary_tf, &candles);
    let mut primary_oos_trades = primary_wf
        .stitched_oos_trades
        .len()
        .max(primary_wf.stitched_oos_tearsheet.num_trades);

    // For derivative symbols where `"1h"` produced `< 30` OOS trades, promote to denser `"15m"` (`6,000` bars) if available!
    if is_deriv && primary_tf == Timeframe::H1 && primary_oos_trades < MIN_WFO_SKILL_OOS_TRADES {
        let (m15_candles, _) =
            sumi_cli::agent_tools::load_causal_candles(Some(&store), &sym, "15m", None, 6_000);
        if m15_candles.len() >= 300 {
            let m15_wf =
                run_single_symbol_5fold_wfo(&store, &sym, preset, Timeframe::M15, &m15_candles);
            let m15_trades = m15_wf
                .stitched_oos_trades
                .len()
                .max(m15_wf.stitched_oos_tearsheet.num_trades);
            if m15_trades > primary_oos_trades {
                primary_tf = Timeframe::M15;
                primary_wf = m15_wf;
                primary_oos_trades = m15_trades;
            }
        }
    }

    let mut reports: Vec<(String, WalkForwardReport)> = vec![(sym.ticker(), primary_wf)];
    let mut seen_bare_symbols: HashSet<String> = HashSet::from([sym.symbol.to_ascii_uppercase()]);

    if primary_oos_trades < MIN_WFO_SKILL_OOS_TRADES {
        if is_deriv && preset == StrategyPresetKind::PaTwoWayDerivatives {
            // Expand disjoint historical `"15m"` intraday regime epochs on `VN30F1!` when `S11` needs >= 30 trades
            let (full_m15, _) =
                sumi_cli::agent_tools::load_causal_candles(Some(&store), &sym, "15m", None, 18_000);
            if full_m15.len() >= 1_200 {
                let mut cumulative_oos_trades = primary_oos_trades;
                let chunk_len = (full_m15.len() / 3).max(400);
                for (epoch_idx, chunk) in full_m15.chunks(chunk_len).enumerate() {
                    if chunk.len() < 300 || cumulative_oos_trades >= MIN_WFO_SKILL_OOS_TRADES {
                        continue;
                    }
                    // Skip the final chunk if `primary_tf == Timeframe::M15` already covered the tail
                    if primary_tf == Timeframe::M15 && (epoch_idx + 1) * chunk_len >= full_m15.len()
                    {
                        continue;
                    }
                    let ep_wf =
                        run_single_symbol_5fold_wfo(&store, &sym, preset, Timeframe::M15, chunk);
                    if ep_wf.folds.len() < 5 {
                        continue;
                    }
                    let ep_trades = ep_wf
                        .stitched_oos_trades
                        .len()
                        .max(ep_wf.stitched_oos_tearsheet.num_trades);
                    cumulative_oos_trades += ep_trades;
                    reports.push((format!("{}#E{}", sym.ticker(), epoch_idx + 1), ep_wf));
                }
            }
        } else {
            let mut candidate_tickers: Vec<String> = QMV_CORE_WFO_REPRESENTATIVE_BASKET
                .iter()
                .map(|s| (*s).to_owned())
                .collect();
            if let Ok(local_syms) = store.search_local_symbols("", None, 48) {
                for item in local_syms {
                    if item.market_type != "index" && !item.symbol.contains("VN30F") {
                        candidate_tickers.push(item.ticker);
                    }
                }
            }

            let mut cumulative_oos_trades = primary_oos_trades;
            for cand_raw in candidate_tickers {
                if reports.len() >= MAX_WFO_BASKET_SYMBOLS {
                    break;
                }
                if reports.len() >= 10 && cumulative_oos_trades >= MIN_WFO_SKILL_OOS_TRADES {
                    break;
                }
                let Ok(cand_sym) = parse_symbol_key_flexible(&cand_raw) else {
                    continue;
                };
                if !seen_bare_symbols.insert(cand_sym.symbol.to_ascii_uppercase()) {
                    continue;
                }
                let (cand_candles, _) = sumi_cli::agent_tools::load_causal_candles(
                    Some(&store),
                    &cand_sym,
                    "1D",
                    None,
                    3_200,
                );
                if cand_candles.len() < 150 {
                    continue;
                }
                let cand_wf = run_single_symbol_5fold_wfo(
                    &store,
                    &cand_sym,
                    preset,
                    Timeframe::D1,
                    &cand_candles,
                );
                if cand_wf.folds.len() < 5 {
                    continue;
                }
                let cand_trades = cand_wf
                    .stitched_oos_trades
                    .len()
                    .max(cand_wf.stitched_oos_tearsheet.num_trades);
                cumulative_oos_trades += cand_trades;
                reports.push((cand_sym.ticker(), cand_wf));
            }
        }
    }

    let basket_expanded = reports.len() > 1;
    let basket_symbols: Vec<String> = reports.iter().map(|(tk, _)| tk.clone()).collect();
    let sample_trades: usize = reports
        .iter()
        .map(|(_, r)| {
            r.stitched_oos_trades
                .len()
                .max(r.stitched_oos_tearsheet.num_trades)
        })
        .sum();
    let total_oos_trade_vec_len: usize = reports
        .iter()
        .map(|(_, r)| r.stitched_oos_trades.len())
        .sum();
    let winning_oos_trades: usize = reports
        .iter()
        .flat_map(|(_, r)| &r.stitched_oos_trades)
        .filter(|t| t.net_pnl > 0.0)
        .count();
    let oos_win_rate_pct = if total_oos_trade_vec_len > 0 {
        (winning_oos_trades as f64 / total_oos_trade_vec_len as f64) * 100.0
    } else {
        reports[0].1.stitched_oos_tearsheet.win_rate_pct
    };

    let gross_profit: f64 = reports
        .iter()
        .flat_map(|(_, r)| &r.stitched_oos_trades)
        .filter(|t| t.net_pnl > 0.0)
        .map(|t| t.net_pnl)
        .sum();
    let gross_loss: f64 = reports
        .iter()
        .flat_map(|(_, r)| &r.stitched_oos_trades)
        .filter(|t| t.net_pnl < 0.0)
        .map(|t| t.net_pnl.abs())
        .sum();
    let oos_profit_factor = if !basket_expanded {
        reports[0]
            .1
            .stitched_oos_tearsheet
            .profit_factor
            .unwrap_or(if gross_profit > 0.0 { 9.99 } else { 0.0 })
    } else if gross_loss > 1.0e-9 {
        gross_profit / gross_loss
    } else if gross_profit > 0.0 {
        9.99
    } else {
        0.0
    };

    let oos_max_dd_pct = compute_equal_weight_basket_oos_max_dd_pct(&reports);
    let worst_symbol_oos_max_dd_pct = reports
        .iter()
        .map(|(_, r)| r.stitched_oos_tearsheet.max_drawdown_pct)
        .fold(0.0_f64, f64::max);
    let wfe_pct = compute_pooled_basket_wfe_pct(&reports);
    let plateau_profitable_pct = compute_pooled_basket_plateau_pct(&reports);
    let profitable_folds: usize = reports.iter().map(|(_, r)| r.profitable_folds).sum();
    let total_evaluated_folds: usize = reports.iter().map(|(_, r)| r.folds.len()).sum();

    let hypothesis_title = if basket_expanded {
        format!(
            "WFO 5-Fold {} trên {} + rổ đại diện ({} mã, N={} lệnh OOS) cho kỹ năng `{skill_name}`",
            playbook_short_code(preset),
            sym.ticker(),
            reports.len(),
            sample_trades
        )
    } else {
        format!(
            "WFO 5-Fold {} trên {} cho kỹ năng `{skill_name}`",
            playbook_short_code(preset),
            sym.ticker()
        )
    };

    let verdict_label = if sample_trades >= MIN_WFO_SKILL_OOS_TRADES
        && wfe_pct >= 50.0
        && oos_profit_factor >= 1.05
        && plateau_profitable_pct >= 65.0
    {
        "WFO ROBUST"
    } else {
        reports[0].1.verdict.label()
    };

    let mem = SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(data_dir)), None)
        .map_err(|e| DesktopError::Internal(e.to_string()))?;
    let now_ms = Utc::now().timestamp_millis();
    let wfo_rec = mem
        .register_wfo_validation_run(WfoValidationInput {
            wfo_run_id: None,
            hypothesis_title,
            playbook_id: playbook_short_code(preset).to_owned(),
            sample_trades,
            folds: 5,
            wfe_pct,
            oos_profit_factor,
            oos_max_dd_pct,
            plateau_profitable_pct,
            evidence_json: serde_json::json!({
                "symbol": sym.ticker(),
                "basketExpanded": basket_expanded,
                "basketSymbols": basket_symbols,
                "primarySymbolOosTrades": primary_oos_trades,
                "aggregateOosTrades": sample_trades,
                "aggregateOosWinRatePct": oos_win_rate_pct,
                "aggregateOosProfitFactor": oos_profit_factor,
                "aggregateOosMaxDdPct": oos_max_dd_pct,
                "worstSymbolOosMaxDdPct": worst_symbol_oos_max_dd_pct,
                "verdict": verdict_label,
                "profitableFolds": profitable_folds,
                "totalEvaluatedFolds": total_evaluated_folds,
                "plateauProfitablePct": plateau_profitable_pct,
            })
            .to_string(),
            created_at_ms: now_ms,
        })
        .map_err(|e| DesktopError::Validation(e.to_string()))?;

    mem.propose_skill_evolution(skill_name, &wfo_rec.wfo_run_id, patch_markdown, now_ms)
        .map_err(|e| DesktopError::Validation(e.to_string()))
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
        propose_wfo_skill_with_basket_expansion(
            &mkt_db,
            &data_dir,
            &skill_name,
            &ticker,
            &playbook,
            &patch_markdown,
        )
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
            let today_ict = utc_ms_to_ict_datetime(now_ms)
                .date_naive()
                .format("%Y-%m-%d")
                .to_string();
            let _ = mem.run_deterministic_skill_curator(&today_ict, now_ms);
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

#[tauri::command]
pub async fn agent_pin_learned_skill_cmd(
    state: State<'_, AppState>,
    skill_name: String,
    pinned: bool,
    as_of_date: Option<String>,
) -> DesktopResult<SumiSkillCuratorTelemetry> {
    let data_dir = state.data_dir.clone();
    tokio::task::spawn_blocking(move || {
        let mem = SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(&data_dir)), None)
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        let now_ms = Utc::now().timestamp_millis();
        let eff_as_of = as_of_date
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                utc_ms_to_ict_datetime(now_ms)
                    .date_naive()
                    .format("%Y-%m-%d")
                    .to_string()
            });
        mem.set_learned_skill_pinned(&skill_name, pinned, &eff_as_of, now_ms)
            .map_err(|e| DesktopError::Validation(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[tauri::command]
pub async fn agent_restore_learned_skill_cmd(
    state: State<'_, AppState>,
    skill_name: String,
    as_of_date: Option<String>,
) -> DesktopResult<SumiSkillCuratorTelemetry> {
    let data_dir = state.data_dir.clone();
    tokio::task::spawn_blocking(move || {
        let mem = SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(&data_dir)), None)
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        let now_ms = Utc::now().timestamp_millis();
        let eff_as_of = as_of_date
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                utc_ms_to_ict_datetime(now_ms)
                    .date_naive()
                    .format("%Y-%m-%d")
                    .to_string()
            });
        mem.restore_learned_skill_from_archive(&skill_name, &eff_as_of, now_ms)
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
        let mem = SumiAgentMemoryStore::open_fast_if_initialized(&default_agent_brain_dir(Some(
            &data_dir,
        )))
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
    let store = state.market_store.clone();
    let sym = parse_symbol_key_flexible(&ticker).map_err(DesktopError::Validation)?;
    let actor = source_actor.unwrap_or_else(|| "copilot_manual".to_owned());
    tokio::task::spawn_blocking(move || {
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
    let store = state.market_store.clone();
    let mode = seal_mode.unwrap_or_else(|| "live_eod".to_owned());
    tokio::task::spawn_blocking(move || {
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
    forward_scorecard_run_60d_audit_with_state(&state).await
}

pub async fn forward_scorecard_run_60d_audit_with_state(
    state: &AppState,
) -> DesktopResult<ForwardScorecardDashboardDto> {
    let data_dir = state.data_dir.clone();
    let store = state.market_store.clone();
    tokio::task::spawn_blocking(move || {
        let mem = SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(&data_dir)), None)
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        let res = mem
            .run_60d_walkforward_shadow_audit(&store)
            .map_err(|e| DesktopError::Validation(e.to_string()));
        sumi_data::release_unused_allocator_pages();
        res
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[cfg(test)]
mod tests {
    use super::redact_blind_lesson_markdown_ipc;

    #[test]
    fn blind_lesson_ipc_redactor_scrubs_prefixed_tickers_case_insensitive_symbols_and_dates() {
        let raw = "Kiểm điểm HOSE:FPT và HNX:PVS ngày 2024-05-20 → 27/05/2024: mã fpt thủng Keylevel tại VIỆT NAM.";
        let scrubbed = redact_blind_lesson_markdown_ipc(raw, Some("HOSE:FPT"));
        assert!(!scrubbed.contains("HOSE:FPT"));
        assert!(!scrubbed.contains("HNX:PVS"));
        assert!(!scrubbed.contains(" fpt "));
        assert!(!scrubbed.contains("2024-05-20"));
        assert!(!scrubbed.contains("27/05/2024"));
        assert!(scrubbed.contains("VIỆT NAM"));
        assert!(scrubbed.contains("MÃ ẨN"));
        assert!(scrubbed.contains("🔒 Ẩn ngày"));
    }

    #[test]
    fn defect2_fast_offline_guide_turn_completes_under_15ms_and_persists_session_messages() {
        // Fault Mach-O executable pages once after fresh debug link so macOS `amfid` code-page
        // verification does not pollute wall-clock measurement on the target `TempDir` brain.
        {
            let warm_tmp = tempfile::tempdir().unwrap();
            let warm_brain = super::default_agent_brain_dir(Some(warm_tmp.path()));
            let _ = super::SumiAgentMemoryStore::open(&warm_brain, None).unwrap();
            let _ = super::execute_fast_offline_guide_turn(
                warm_tmp.path(),
                "🧭 Hướng dẫn quy trình 15 phút mỗi ngày ở mục Hôm Nay",
                "HOSE:FPT",
                Some("2026-12-26"),
                super::COMPANION_DAILY_SESSION_KEY,
                1_766_736_000_000,
            );
        }

        let tmp = tempfile::tempdir().unwrap();
        let brain_dir = super::default_agent_brain_dir(Some(tmp.path()));
        // Initialize brain once (equivalent to warm app startup)
        let _ = super::SumiAgentMemoryStore::open(&brain_dir, None).unwrap();

        let t0 = std::time::Instant::now();
        let resp = super::execute_fast_offline_guide_turn(
            tmp.path(),
            "🧭 Hướng dẫn quy trình 15 phút mỗi ngày ở mục Hôm Nay",
            "HOSE:FPT",
            Some("2026-12-26"),
            super::COMPANION_DAILY_SESSION_KEY,
            1_766_736_000_000,
        )
        .unwrap();
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1_000.0;
        assert!(
            elapsed_ms < 15.0,
            "Fast offline guide turn took {elapsed_ms:.2}ms (must be < 15ms)"
        );
        assert_eq!(resp.runtime_mode, "offline_guide_fast");
        assert!(resp.acp_error_note.is_none());
        assert_eq!(resp.session_key, super::COMPANION_DAILY_SESSION_KEY);
        assert_eq!(resp.intent_code.as_deref(), Some("onboarding_and_guide"));
        assert!(!resp.companion_chips.is_empty());

        // Persisted user + assistant messages & session summary must match standard chat flow 1:1
        let mem = super::open_memory_fast_or_init(&brain_dir).unwrap();
        let msgs = mem
            .list_companion_chat_messages(Some(super::COMPANION_DAILY_SESSION_KEY), 20)
            .unwrap();
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].role, "user");
        assert_eq!(msgs[1].role, "assistant");
        assert_eq!(msgs[1].engine_source, "offline_guide_fast");
        let sessions = mem.list_companion_chat_sessions(20).unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].message_count, 2);
    }

    #[test]
    fn p1_08_propose_wfo_skill_auto_expands_representative_qmv_basket_when_single_symbol_has_under_30_oos_trades()
     {
        let tmp = tempfile::tempdir().unwrap();
        let mkt_path = tmp.path().join("sumi_market.db");
        let store = sumi_data::SqliteMarketStore::open(&mkt_path).unwrap();

        let start_days = sumi_core::data::days_from_civil(2020, 1, 2);
        // Multi-regime (`bull -> -26% bear cycle -> recovery`) piecewise trend legs (`85` bars up, `35` bars pullback)
        // with natural daily dispersion & Kumo-breakout volume expansion:
        // `< 30` OOS trades on 1 stock alone, `>= 36` OOS trades across 9 QMV Core leaders in `< 1.8s`.
        let build_multiregime_wave_bars =
            |base_px: f64, phase_offset_bars: i64| -> Vec<sumi_data::types::OhlcvBar> {
                let mut px = base_px;
                (0..780_i64)
                    .map(|i| {
                        let cyc_pos = (i + phase_offset_bars).rem_euclid(120);
                        let is_bear_epoch = (260..390).contains(&i);
                        let noise = (((i * 37 + phase_offset_bars * 13).rem_euclid(17)) - 8) as f64
                            * 0.0010;
                        let (base_ret, rising) = if cyc_pos < 85 {
                            (if is_bear_epoch { 0.0028 } else { 0.0050 }, true)
                        } else {
                            (if is_bear_epoch { -0.0092 } else { -0.0074 }, false)
                        };
                        let open = px;
                        px = (px * (1.0 + base_ret + noise)).max(12_000.0);
                        let close = px;
                        let vol_jit =
                            0.70 + ((i * 29 + phase_offset_bars * 7).rem_euclid(19) as f64) * 0.035;
                        let base_vol = if (10..32).contains(&cyc_pos) {
                            6_800_000.0
                        } else if rising {
                            3_600_000.0
                        } else {
                            1_500_000.0
                        };
                        sumi_data::types::OhlcvBar::new(
                            (start_days + i) * 86_400_000,
                            open,
                            close.max(open) * 1.007,
                            close.min(open) * 0.994,
                            close,
                            base_vol * vol_jit,
                        )
                    })
                    .collect()
            };

        let patch_md = "---\ndescription: Kỹ năng lọc nhịp hồi tiết cung nhóm dẫn dắt QMV Core\n---\n\
                        # Kỹ Năng Kiểm Định Rổ QMV Core\n\
                        - Luôn đặt Stop-Loss cấu trúc dưới Flip-Zone / Keylevel và tuân thủ hộp số 9 Quả Bóng.\n";

        // 1. Seed ONLY `HOSE:FPT` -> single symbol produces < 30 OOS trades -> cleanly rejected with Vietnamese error (no "validation error:")
        let fpt_key = sumi_data::types::SymbolKey::new("HOSE", "FPT").unwrap();
        store
            .upsert_bars(
                &sumi_data::types::SeriesKey::new(
                    &fpt_key,
                    sumi_data::types::Interval::D1,
                    sumi_data::types::Adjustment::Splits,
                ),
                &build_multiregime_wave_bars(50_000.0, 0),
                "seed",
                Some(true),
            )
            .unwrap();

        let single_err = super::propose_wfo_skill_with_basket_expansion(
            &mkt_path,
            tmp.path(),
            "qmv-core-pullback-discipline",
            "HOSE:FPT",
            "sma_ema",
            patch_md,
        )
        .expect_err("single symbol with < 30 OOS trades and empty basket must reject small sample");
        let err_str = single_err.to_string();
        assert!(
            err_str.starts_with("Chưa đạt cổng kiểm định WFO:")
                && !err_str.contains("validation error"),
            "Expected clean Vietnamese WFO gate rejection message, got: {err_str}"
        );

        // 2. Seed 8 representative `QMV Core / VN30` peer leaders -> multi-regime basket expands to N >= 30 OOS trades and passes (`sma_ema` & `S8`)!
        let peer_leaders = [
            ("VCB", 72_000.0, 10_i64),
            ("HPG", 26_000.0, 20),
            ("SSI", 30_000.0, 30),
            ("MBB", 24_000.0, 40),
            ("ACB", 25_000.0, 50),
            ("MWG", 52_000.0, 60),
            ("DGC", 88_000.0, 70),
            ("TCB", 34_000.0, 80),
        ];
        for (tk, base_px, shift) in peer_leaders {
            let sk = sumi_data::types::SymbolKey::new("HOSE", tk).unwrap();
            store
                .upsert_bars(
                    &sumi_data::types::SeriesKey::new(
                        &sk,
                        sumi_data::types::Interval::D1,
                        sumi_data::types::Adjustment::Splits,
                    ),
                    &build_multiregime_wave_bars(base_px, shift),
                    "seed",
                    Some(true),
                )
                .unwrap();
        }

        let proposal = super::propose_wfo_skill_with_basket_expansion(
            &mkt_path,
            tmp.path(),
            "qmv-core-pullback-discipline",
            "HOSE:FPT",
            "sma_ema",
            patch_md,
        )
        .expect("multi-regime QMV Core basket expansion must aggregate N >= 30 OOS trades and pass WFO gate");
        assert_eq!(proposal.skill_name, "qmv-core-pullback-discipline");
        assert_eq!(proposal.status, "pending_human");

        let v4_mkt_path = tmp.path().join("sumi_market_v4.db");
        let v4_store = sumi_data::SqliteMarketStore::open(&v4_mkt_path).unwrap();
        for (idx, tk) in [
            "FPT", "VCB", "HPG", "SSI", "MBB", "ACB", "MWG", "DGC", "VNM", "TCB",
        ]
        .iter()
        .enumerate()
        {
            let sk = sumi_data::types::SymbolKey::new("HOSE", tk).unwrap();
            let offset = (idx as i64) * 7;
            let mut anchor = 45_000.0 + (idx as f64) * 4_000.0;
            let mut prev_cyc = -1_i64;
            let v4_bars: Vec<sumi_data::types::OhlcvBar> = (0..640_i64)
                .map(|i| {
                    let sh = i + offset;
                    let cyc = sh.div_euclid(90);
                    let pos = sh.rem_euclid(90);
                    if cyc != prev_cyc && i > 0 {
                        let prev_was_bear = prev_cyc == 2;
                        anchor = (anchor * if prev_was_bear { 0.96 } else { 1.26 }).max(14_000.0);
                        prev_cyc = cyc;
                    } else if prev_cyc < 0 {
                        prev_cyc = cyc;
                    }
                    let cur_end_m = if cyc == 2 { 0.96 } else { 1.26 };
                    let jit = (((i * 31 + offset * 11).rem_euclid(13)) - 6) as f64 * 0.0008;
                    let vjit = 0.80 + ((i * 19 + offset * 5).rem_euclid(11) as f64) * 0.04;
                    if pos < 38 {
                        // 38-bar horizontal accumulation box `[0.99 .. 1.01] * anchor`
                        let osc = ((pos as f64) * 0.72).sin() * 0.009 + jit;
                        let c = anchor * (1.0 + osc);
                        let o = c * 0.996;
                        sumi_data::types::OhlcvBar::new(
                            (start_days + i) * 86_400_000,
                            o,
                            (anchor * 1.012).max(c * 1.001),
                            (anchor * 0.988).min(o * 0.995),
                            c,
                            1_600_000.0 * vjit,
                        )
                    } else if pos == 38 {
                        // Marubozu Stage-D breakout strictly above full 60-bar VP window (`63 > 60` bars since prior peak!)
                        let o = anchor * 1.002;
                        let c = anchor * 1.056;
                        sumi_data::types::OhlcvBar::new(
                            (start_days + i) * 86_400_000,
                            o,
                            c * 1.001,
                            o * 0.999,
                            c,
                            6_600_000.0 * vjit,
                        )
                    } else if pos <= 65 {
                        // 27-bar Stage-2 markup (`1.056 -> 1.65 * anchor`, close at high -> strong `NativeBbV41` active money)
                        let k = (pos - 38) as f64;
                        let o = anchor * (1.056 + 0.022 * (k - 1.0).max(0.0));
                        let c = anchor * (1.056 + 0.022 * k) * (1.0 + jit);
                        sumi_data::types::OhlcvBar::new(
                            (start_days + i) * 86_400_000,
                            o.min(c * 0.994),
                            c.max(o) * 1.001,
                            o.min(c) * 0.992,
                            c,
                            4_400_000.0 * vjit,
                        )
                    } else if pos <= 68 {
                        // 3-bar swift profit-taking drop (`1.65 -> cur_end_m * anchor`) breaking SMA50 at ~1.32 (> 1.06 entry!)
                        let f = ((pos - 65) as f64) / 3.0;
                        let pf = ((pos - 66).max(0) as f64) / 3.0;
                        let o = anchor * (1.65 - (1.65 - cur_end_m) * pf);
                        let c = anchor * (1.65 - (1.65 - cur_end_m) * f) * (1.0 + jit);
                        sumi_data::types::OhlcvBar::new(
                            (start_days + i) * 86_400_000,
                            o,
                            o.max(c) * 1.002,
                            c.min(o) * 0.997,
                            c,
                            3_200_000.0 * vjit,
                        )
                    } else {
                        // 21-bar quiet base (`pos 69..89` + `pos 0..37` = 59 bars flat -> 60-bar VP window completely below next breakout!)
                        let osc = ((pos as f64) * 0.68).sin() * 0.008 + jit;
                        let c = anchor * cur_end_m * (1.0 + osc);
                        let o = c * 0.997;
                        sumi_data::types::OhlcvBar::new(
                            (start_days + i) * 86_400_000,
                            o,
                            (anchor * cur_end_m * 1.012).max(c * 1.001),
                            (anchor * cur_end_m * 0.988).min(o * 0.996),
                            c,
                            1_500_000.0 * vjit,
                        )
                    }
                })
                .collect();
            v4_store
                .upsert_bars(
                    &sumi_data::types::SeriesKey::new(
                        &sk,
                        sumi_data::types::Interval::D1,
                        sumi_data::types::Adjustment::Splits,
                    ),
                    &v4_bars,
                    "seed",
                    Some(true),
                )
                .unwrap();
        }
        let v4_prop = super::propose_wfo_skill_with_basket_expansion(
            &v4_mkt_path,
            tmp.path(),
            "qmv-core-sumi-v4-multiregime",
            "HOSE:FPT",
            "SUMI_V4",
            patch_md,
        )
        .expect("SUMI_V4 flagship playbook across multi-regime bull+bear+recovery basket must pass WFO gate");
        assert_eq!(v4_prop.status, "pending_human");

        // 3. Seed `HNX:VN30F1!` with `"1h"` intraday waves (`2,600` 1h bars, 0 1D bars) ->
        //    proves derivative routing prefers `"1h"` and passes WFO (`N >= 30` OOS trades) on a single instrument!
        let vn30f = sumi_data::types::SymbolKey::new("HNX", "VN30F1!").unwrap();
        let t0_ms = sumi_core::data::days_from_civil(2025, 1, 2) * 86_400_000;
        let mut fut_px = 1_250.0_f64;
        let h1_bars: Vec<sumi_data::types::OhlcvBar> = (0..2_600_i64)
            .map(|i| {
                let cyc_pos = i.rem_euclid(105);
                let ret = if cyc_pos < 72 { 0.0024 } else { -0.0046 };
                let o = fut_px;
                fut_px = (fut_px * (1.0 + ret)).clamp(950.0, 2_400.0);
                let c = fut_px;
                sumi_data::types::OhlcvBar::new(
                    t0_ms + i * 3_600_000,
                    o,
                    c.max(o) + 2.5,
                    c.min(o) - 2.0,
                    c,
                    48_000.0,
                )
            })
            .collect();
        store
            .upsert_bars(
                &sumi_data::types::SeriesKey::new(
                    &vn30f,
                    sumi_data::types::Interval::H1,
                    sumi_data::types::Adjustment::Splits,
                ),
                &h1_bars,
                "seed",
                Some(true),
            )
            .unwrap();

        let vn30f_prop = super::propose_wfo_skill_with_basket_expansion(
            &mkt_path,
            tmp.path(),
            "vn30f-intraday-1h-momentum",
            "HNX:VN30F1!",
            "sma_ema",
            patch_md,
        )
        .expect("HNX:VN30F1! must automatically load 1h bars and pass WFO with N >= 30 OOS trades");
        assert_eq!(vn30f_prop.status, "pending_human");
    }

    #[test]
    fn p1_08_losing_negative_expectancy_basket_still_fails_wfo_gate_with_clean_vietnamese_error() {
        let tmp = tempfile::tempdir().unwrap();
        let mkt_path = tmp.path().join("sumi_market_losing.db");
        let store = sumi_data::SqliteMarketStore::open(&mkt_path).unwrap();

        let start_days = sumi_core::data::days_from_civil(2021, 1, 2);
        // Whipsaw / secular bear trap series where trend-following entries repeatedly hit stop-loss (`PF < 1.0`)
        let build_whipsaw_bear_bars =
            |base_px: f64, phase_shift: f64| -> Vec<sumi_data::types::OhlcvBar> {
                (0..480_i64)
                    .map(|i| {
                        let t = i as f64;
                        let drift = (base_px * (1.0 - 0.0006 * t)).max(8_000.0);
                        let trap = if ((i + (phase_shift as i64)) % 28) < 5 {
                            drift * 1.11
                        } else {
                            drift * 0.91
                        };
                        sumi_data::types::OhlcvBar::new(
                            (start_days + i) * 86_400_000,
                            trap * 1.005,
                            trap * 1.012,
                            trap * 0.975,
                            trap,
                            2_800_000.0,
                        )
                    })
                    .collect()
            };

        for (idx, tk) in ["FPT", "VCB", "HPG", "SSI", "MBB"].iter().enumerate() {
            let sk = sumi_data::types::SymbolKey::new("HOSE", tk).unwrap();
            store
                .upsert_bars(
                    &sumi_data::types::SeriesKey::new(
                        &sk,
                        sumi_data::types::Interval::D1,
                        sumi_data::types::Adjustment::Splits,
                    ),
                    &build_whipsaw_bear_bars(60_000.0, (idx as f64) * 3.0),
                    "seed",
                    Some(true),
                )
                .unwrap();
        }

        let patch_md = "---\ndescription: Kỹ năng bẫy phá vỡ giả thua lỗ\n---\n\
                        # Kỹ Năng Kiểm Chứng Cổng Chặn\n\
                        - Luôn đặt Stop-Loss dưới Keylevel.\n";

        let err = super::propose_wfo_skill_with_basket_expansion(
            &mkt_path,
            tmp.path(),
            "losing-whipsaw-skill",
            "HOSE:FPT",
            "sma_ema",
            patch_md,
        )
        .expect_err("losing/negative-expectancy basket MUST be rejected by WFO gate");
        let msg = err.to_string();
        assert!(
            msg.starts_with("Chưa đạt cổng kiểm định WFO:")
                && !msg.contains("WFO requires")
                && !msg.contains("insufficient")
                && !msg.contains("failed statistical gate"),
            "Expected 100% Vietnamese WFO rejection message, got: {msg}"
        );
    }

    #[test]
    fn p1_08_real_vn_market_db_matrix_passes_flagship_playbooks_and_vn30f_readonly() {
        // Explicit opt-in QA CoW clone only (`SUMI_QA_COW_MARKET_DB=/tmp/.../sumi_market.db`):
        // never implicitly touches `~/.local/share/sumi/*` or starves debug CI wall-clock tests!
        let Ok(raw_p) = std::env::var("SUMI_QA_COW_MARKET_DB") else {
            return;
        };
        let candidate_db = std::path::PathBuf::from(raw_p.trim());
        if !candidate_db.is_file() {
            return;
        }
        let meta_before = std::fs::metadata(&candidate_db).unwrap();
        if meta_before.len() < 1_000_000 {
            return;
        }

        let tmp_data_dir = tempfile::tempdir().unwrap();
        let patch_md = "---\ndescription: Kỹ năng lọc nhịp hồi tiết cung chuẩn QMV x Medio\n---\n\
                        # Kỹ Năng Thực Chiến Đã Kiểm Định WFO\n\
                        - Cài sẵn mức cắt lỗ dưới vùng Flip-Zone / Keylevel và tuân thủ trần 9 Quả Bóng.\n";

        let representative_pairs = [
            ("HOSE:FPT", "SUMI_V4"),
            ("HOSE:VCB", "S10"),
            ("HOSE:SSI", "S8"),
            ("HOSE:FPT", "S4"),
            ("HNX:VN30F1!", "SUMI_V4"),
            ("HNX:VN30F1!", "S9"),
            ("HNX:VN30F1!", "S8"),
        ];
        for (tk, pb) in representative_pairs {
            let slug = format!(
                "wfo-{}-{}",
                tk.replace([':', '!'], "-").to_ascii_lowercase(),
                pb.to_ascii_lowercase().replace('_', "-")
            );
            let prop = super::propose_wfo_skill_with_basket_expansion(
                &candidate_db,
                tmp_data_dir.path(),
                &slug,
                tk,
                pb,
                patch_md,
            )
            .unwrap_or_else(|e| panic!("Representative CoW-DB WFO pair ({tk} x {pb}) failed: {e}"));
            assert_eq!(prop.status, "pending_human");
        }

        let meta_after = std::fs::metadata(&candidate_db).unwrap();
        assert_eq!(meta_before.len(), meta_after.len());
    }
}
