//! Tauri v2 Commands for `Sumi v3.4.0` Personal Trading Coach & Agent-First Companion:
//! - Read-Only Doraemi `/personal/v1/*` Portfolio & `2021–2026` History Sync (`0-Login` Yumeko Vault + 1-tap OAuth upgrade)
//! - Real Portfolio Shield (`Engine A WAC` + `Stop-Loss Keylevel`)
//! - Dual-Plane `2021–2026` Mistake Forensics (`M01..M10`) & `< 10ms` `Pre-Trade Deja-Vu Guard`
//! - Vietnam-Calendar-Aware Routine Scheduler (`08:40 / 09:00–14:45 Calm / 15:10 5s & Dojo / Sun 20:00`),
//!   Natural-Language Reminders, macOS Notification & Optional Telegram Delivery
//! - 5 Embedded Everyday-Vietnamese Guides (`? Cẩm Nang (F1)`)

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tauri::State;

use sumi_agent_memory::{
    CompanionGuideChapterDto, CompanionReminderItemDto, CompanionRoutinePrefsDto,
    CompanionRoutineStatusDto, PersonalPortfolioSyncSummaryDto, PreTradeGuardOverridesDto,
    RealPortfolioShieldReportDto, SumiAgentMemoryStore, default_agent_brain_dir,
    list_embedded_guides, utc_ms_to_ict_datetime,
};
use sumi_core::forensics::{PersonalForensicsFullReport, PreTradeDejaVuGuardVerdictDto};
use sumi_data::personal_gateway::{
    RealPortfolioWorkspaceSnapshotDto, sync_personal_portfolio_from_doraemi,
};
use sumi_yumeko_bridge::YumekoReadOnlyBridge;

use crate::commands::workspace::load_alert_delivery_config_from;
use crate::error::{DesktopError, DesktopResult};
use crate::state::AppState;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionPortfolioOverviewDto {
    pub shield: RealPortfolioShieldReportDto,
    pub workspace: Option<RealPortfolioWorkspaceSnapshotDto>,
    pub doraemi_connected: bool,
    pub has_personal_read_scope: bool,
    pub personal_scope_upgrade_required: bool,
    pub borrowed_from_yumeko_vault: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreTradeGuardQueryDto {
    pub symbol: String,
    #[serde(default = "default_buy_side")]
    pub side: String,
    pub entry_price: Option<f64>,
    pub stop_loss: Option<f64>,
    pub target_price: Option<f64>,
    pub quantity: Option<f64>,
    #[serde(default)]
    pub account_equity_vnd: Option<f64>,
    #[serde(default)]
    pub max_position_pct: Option<f64>,
    #[serde(default)]
    pub price_plane: Option<String>,
    pub nine_ball_ceiling: Option<String>,
    pub guard_change_alert: Option<bool>,
    pub as_of: Option<String>,
}

fn default_buy_side() -> String {
    "BUY".to_owned()
}

struct CompanionReplayGuardrail {
    blind_locked: bool,
    replay_active: bool,
    replay_cursor_ict_ymd: Option<String>,
}

async fn inspect_companion_replay_guardrail(state: &AppState) -> CompanionReplayGuardrail {
    let env_blind = std::env::var("SUMI_BLIND_LOCK")
        .ok()
        .is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes"));
    let rg = state.replay.lock().await;
    if let Some(rt) = rg.as_ref().filter(|rt| rt.controller.is_active()) {
        let blind_unrevealed = rt
            .blind_drill
            .as_ref()
            .is_some_and(|b| b.enabled && !b.revealed);
        let idx = rt
            .controller
            .base_cursor_index
            .min(rt.base_bars.len().saturating_sub(1));
        let ts_ms = rt
            .raw_base_bars
            .as_ref()
            .and_then(|raw| raw.get(idx))
            .or_else(|| rt.base_bars.get(idx))
            .map(|b| b.timestamp);
        let cursor_ymd = ts_ms.map(|ms| {
            utc_ms_to_ict_datetime(ms)
                .date_naive()
                .format("%Y-%m-%d")
                .to_string()
        });
        CompanionReplayGuardrail {
            blind_locked: env_blind || blind_unrevealed,
            replay_active: true,
            replay_cursor_ict_ymd: cursor_ymd,
        }
    } else {
        CompanionReplayGuardrail {
            blind_locked: env_blind,
            replay_active: false,
            replay_cursor_ict_ymd: None,
        }
    }
}

fn resolve_replay_clamped_as_of(
    requested: Option<&str>,
    guard: &CompanionReplayGuardrail,
) -> String {
    let req_clean = requested
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    match (req_clean, &guard.replay_cursor_ict_ymd) {
        (Some(req), Some(cur)) => {
            if req.as_str() <= cur.as_str() {
                req
            } else {
                cur.clone()
            }
        }
        (None, Some(cur)) => cur.clone(),
        (Some(req), None) => req,
        (None, None) => utc_ms_to_ict_datetime(Utc::now().timestamp_millis())
            .date_naive()
            .format("%Y-%m-%d")
            .to_string(),
    }
}

#[tauri::command]
pub async fn companion_sync_real_portfolio_cmd(
    state: State<'_, AppState>,
    force_full: Option<bool>,
    backfill_candles: Option<bool>,
) -> DesktopResult<PersonalPortfolioSyncSummaryDto> {
    if state.is_offline() {
        return Err(DesktopError::Validation(
            "Sumi đang ở chế độ Ngoại tuyến (Offline). Vui lòng bật kết nối mạng để đồng bộ danh mục từ Doraemi."
                .to_owned(),
        ));
    }

    let data_dir = state.data_dir.clone();
    let mkt_db = state.market_store.path().to_path_buf();
    let (prev_rev, last_dt) = tokio::task::spawn_blocking({
        let data_dir = data_dir.clone();
        move || -> DesktopResult<_> {
            let mem = SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(&data_dir)), None)
                .map_err(|e| DesktopError::Internal(e.to_string()))?;
            let (r, d, _) = mem
                .last_synced_personal_meta()
                .map_err(|e| DesktopError::Internal(e.to_string()))?;
            Ok((r, d))
        }
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))??;

    let do_backfill = backfill_candles.unwrap_or(true);
    let mkt_store = sumi_data::SqliteMarketStore::open(&mkt_db).ok();
    let feed_opt = do_backfill.then(|| sumi_data::TradingViewFeed::new(Default::default()));
    let prov_ref: Option<&dyn sumi_data::MarketDataProvider> = feed_opt
        .as_ref()
        .map(|f| f as &dyn sumi_data::MarketDataProvider);

    let bundle = sync_personal_portfolio_from_doraemi(
        None,
        prev_rev.as_deref(),
        last_dt.as_deref(),
        force_full.unwrap_or(false),
        mkt_store.as_ref(),
        prov_ref,
    )
    .await
    .map_err(|e| DesktopError::Validation(format!("[{}] {}", e.code, e.message)))?;

    let summary = tokio::task::spawn_blocking(move || {
        let mem = SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(&data_dir)), None)
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        let summary = mem
            .persist_personal_gateway_bundle(&bundle)
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        let st_ro = sumi_data::SqliteMarketStore::open_readonly(&mkt_db).ok();
        let bridge = YumekoReadOnlyBridge::discover_default();
        let _ = mem.compute_personal_forensics(st_ro.as_ref(), Some(&bridge), &summary.as_of, true);
        Ok::<_, DesktopError>(summary)
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))??;

    if do_backfill {
        state.market_service.invalidate_ram_cache();
        if let Ok(mut guard) = state.screener_cache.write() {
            guard.clear();
        }
        crate::state::bump_rrg_cache_epoch();
    }
    Ok(summary)
}

#[tauri::command]
pub async fn companion_get_real_portfolio_shield_cmd(
    state: State<'_, AppState>,
    as_of: Option<String>,
) -> DesktopResult<CompanionPortfolioOverviewDto> {
    let guard = inspect_companion_replay_guardrail(&state).await;
    if guard.blind_locked {
        return Ok(CompanionPortfolioOverviewDto {
            shield: RealPortfolioShieldReportDto {
                synced: false,
                workspace_revision: None,
                as_of: "blind_locked".to_owned(),
                nav_vnd: 0.0,
                cash_vnd: 0.0,
                cash_ratio_pct: 0.0,
                min_cash_buffer_pct: 10.0,
                max_symbol_allocation_pct: 20.0,
                cash_buffer_ok: true,
                borrowed_from_yumeko_vault: false,
                synced_at_ms: None,
                total_transactions_2021_2026: 0,
                holdings: Vec::new(),
                urgent_alert_count: 0,
                summary_vi: "Đang ở chế độ Blind Dojo chưa lật đề — ẩn danh mục và dữ liệu định danh cá nhân 100% để chống lộ đáp án.".to_owned(),
                day_pnl_total_vnd: 0.0,
                day_pnl_pct_nav: 0.0,
            },
            workspace: None,
            doraemi_connected: false,
            has_personal_read_scope: false,
            personal_scope_upgrade_required: false,
            borrowed_from_yumeko_vault: false,
        });
    }
    let eff_as_of = resolve_replay_clamped_as_of(as_of.as_deref(), &guard);
    let replay_active = guard.replay_active;
    let doraemi_st = crate::sync::inspect_doraemi_transport_status();
    let data_dir = state.data_dir.clone();
    let market_store = state.market_store.clone();

    tokio::task::spawn_blocking(move || {
        let mem = SumiAgentMemoryStore::open_fast_if_initialized(&default_agent_brain_dir(Some(
            &data_dir,
        )))
        .map_err(|e| DesktopError::Internal(e.to_string()))?;
        let shield = mem
            .evaluate_personal_holding_shield(Some(&market_store), &eff_as_of)
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        let workspace = if replay_active {
            None
        } else {
            mem.load_cached_personal_portfolio()
                .map_err(|e| DesktopError::Internal(e.to_string()))?
        };

        Ok(CompanionPortfolioOverviewDto {
            borrowed_from_yumeko_vault: shield.borrowed_from_yumeko_vault
                || doraemi_st.borrowed_from_yumeko,
            shield,
            workspace,
            doraemi_connected: doraemi_st.configured,
            has_personal_read_scope: doraemi_st.has_personal_read,
            personal_scope_upgrade_required: doraemi_st.personal_scope_upgrade_required,
        })
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

/// Async Single-Flight lock coalescing concurrent `companion_get_forensics_report_cmd` IPC calls
/// during cold boot so multiple Tokio blocking workers never allocate duplicate BCTC/OHLCV data (`[P0-08]`).
fn companion_forensics_cmd_single_flight() -> &'static tokio::sync::Mutex<()> {
    static LOCK: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

type ForensicsCmdCacheKey = (String, String, bool, String, usize, String, String, u64);
type ForensicsCmdCacheEntry = (
    ForensicsCmdCacheKey,
    std::sync::Arc<PersonalForensicsFullReport>,
);

fn companion_forensics_cmd_cache() -> &'static std::sync::Mutex<Vec<ForensicsCmdCacheEntry>> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<Vec<ForensicsCmdCacheEntry>>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(Vec::with_capacity(2)))
}

/// Clears and shrinks all in-RAM Companion forensics, holding-shield, and pre-trade caches (`[P0-08]`).
pub fn clear_companion_ram_caches() {
    if let Ok(mut guard) = companion_forensics_cmd_cache().lock() {
        guard.clear();
        guard.shrink_to_fit();
    }
    sumi_agent_memory::clear_personal_memory_ram_caches();
}

#[tauri::command]
pub async fn companion_get_forensics_report_cmd(
    state: State<'_, AppState>,
    as_of: Option<String>,
    year_filter: Option<i32>,
    mistake_code_filter: Option<String>,
) -> DesktopResult<PersonalForensicsFullReport> {
    companion_get_forensics_report_with_state(&state, as_of, year_filter, mistake_code_filter).await
}

pub async fn companion_get_forensics_report_with_state(
    state: &AppState,
    as_of: Option<String>,
    year_filter: Option<i32>,
    mistake_code_filter: Option<String>,
) -> DesktopResult<PersonalForensicsFullReport> {
    let guard = inspect_companion_replay_guardrail(state).await;
    if guard.blind_locked {
        let mut empty = sumi_core::forensics::run_personal_trade_forensics(
            "1970-01-01",
            &[],
            &[],
            &[],
            &[],
            &[],
            &Default::default(),
            &Default::default(),
        );
        empty.as_of = "blind_locked".to_owned();
        return Ok(empty);
    }
    let eff_as_of = resolve_replay_clamped_as_of(as_of.as_deref(), &guard);
    let allow_cache_write = !guard.replay_active;
    let data_dir = state.data_dir.clone();
    let market_store = state.market_store.clone();

    let _single_flight = companion_forensics_cmd_single_flight().lock().await;

    tokio::task::spawn_blocking(move || {
        let mem = SumiAgentMemoryStore::open_fast_if_initialized(&default_agent_brain_dir(Some(
            &data_dir,
        )))
        .map_err(|e| DesktopError::Internal(e.to_string()))?;
        let bridge = YumekoReadOnlyBridge::discover_default();
        let (rev_opt, _, tx_cnt) = mem.last_synced_personal_meta().unwrap_or((None, None, 0));
        let d1_wm = market_store
            .d1_candles_watermark_as_of(None)
            .unwrap_or_default();
        let pit_wm = market_store
            .pit_bctc_watermark_as_of(None)
            .unwrap_or_default();
        let yumeko_wm = sumi_data::sqlite_family_mtime_ms(bridge.sqlite_path());
        let cmd_key: ForensicsCmdCacheKey = (
            data_dir.display().to_string(),
            eff_as_of.clone(),
            allow_cache_write,
            rev_opt.unwrap_or_default(),
            tx_cnt,
            d1_wm,
            pit_wm,
            yumeko_wm,
        );

        let base_arc = if let Ok(cache_guard) = companion_forensics_cmd_cache().lock()
            && let Some((_, hit)) = cache_guard.iter().find(|(k, _)| k == &cmd_key)
        {
            std::sync::Arc::clone(hit)
        } else {
            let computed = mem
                .compute_personal_forensics_arc(
                    Some(&market_store),
                    Some(&bridge),
                    &eff_as_of,
                    allow_cache_write,
                )
                .map_err(|e| DesktopError::Internal(e.to_string()))?;
            if let Ok(mut cache_guard) = companion_forensics_cmd_cache().lock() {
                if cache_guard.len() >= 2 {
                    cache_guard.remove(0);
                }
                cache_guard.push((cmd_key, std::sync::Arc::clone(&computed)));
            }
            market_store.shrink_sqlite_memory();
            sumi_data::release_unused_allocator_pages();
            computed
        };

        let mut rep = (*base_arc).clone();
        if year_filter.is_some() || mistake_code_filter.is_some() {
            let mf_up = mistake_code_filter
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_ascii_uppercase);
            rep.campaigns.retain(|c| {
                let yr_ok = year_filter.is_none_or(|yr| {
                    c.entry_date
                        .get(..4)
                        .and_then(|s| s.parse::<i32>().ok())
                        .is_some_and(|cy| cy == yr)
                });
                let mc_ok = mf_up.as_ref().is_none_or(|mf| {
                    c.mistake_codes
                        .iter()
                        .any(|k| k.code() == mf || k.short_code() == mf)
                });
                yr_ok && mc_ok
            });
        }

        Ok(rep)
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[tauri::command]
pub async fn companion_evaluate_pretrade_guard_cmd(
    state: State<'_, AppState>,
    query: PreTradeGuardQueryDto,
) -> DesktopResult<PreTradeDejaVuGuardVerdictDto> {
    let guard = inspect_companion_replay_guardrail(&state).await;
    if guard.blind_locked {
        return Ok(PreTradeDejaVuGuardVerdictDto {
            symbol: "BLIND".to_owned(),
            severity: "CLEAR".to_owned(),
            passed_clean: true,
            current_symbol_weight_pct: 0.0,
            projected_symbol_weight_pct: 0.0,
            max_symbol_allocation_pct: 20.0,
            open_holdings_count: 0,
            nine_ball_max_holdings: 0,
            recommended_wait_price_vnd: None,
            triggered_warnings: Vec::new(),
            banner_markdown_vi: String::new(),
            matched_symbol_past_losses: Vec::new(),
        });
    }
    let eff_as_of = resolve_replay_clamped_as_of(query.as_of.as_deref(), &guard);
    let allow_cache_write = !guard.replay_active;
    let data_dir = state.data_dir.clone();
    let market_store = state.market_store.clone();

    tokio::task::spawn_blocking(move || {
        let mem = SumiAgentMemoryStore::open_fast_if_initialized(&default_agent_brain_dir(Some(
            &data_dir,
        )))
        .map_err(|e| DesktopError::Internal(e.to_string()))?;
        let clean_ceiling_opt = query
            .nine_ball_ceiling
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let (eff_ceiling_owned, eff_guard_alert) =
            if let (Some(c), Some(ga)) = (clean_ceiling_opt, query.guard_change_alert) {
                (c.to_owned(), ga)
            } else {
                let (live_ceiling, live_guard_alert, _) =
                    sumi_cli::agent_tools::evaluate_fast_nine_ball_ceiling(
                        Some(&market_store),
                        Some(&eff_as_of),
                    );
                (
                    clean_ceiling_opt
                        .unwrap_or(live_ceiling.as_str())
                        .to_owned(),
                    query.guard_change_alert.unwrap_or(live_guard_alert),
                )
            };
        let bridge = YumekoReadOnlyBridge::discover_default();
        let overrides = PreTradeGuardOverridesDto {
            account_equity_vnd: query.account_equity_vnd,
            max_position_pct: query.max_position_pct,
            price_plane: query.price_plane,
        };
        mem.evaluate_pretrade_guard_for_symbol_with_overrides(
            Some(&market_store),
            Some(&bridge),
            &query.symbol,
            &query.side,
            query.entry_price,
            query.stop_loss,
            query.target_price,
            query.quantity,
            &eff_ceiling_owned,
            eff_guard_alert,
            &eff_as_of,
            allow_cache_write,
            &overrides,
        )
        .map_err(|e| DesktopError::Internal(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[tauri::command]
pub async fn companion_get_routine_status_cmd(
    state: State<'_, AppState>,
    nine_ball_ceiling: Option<String>,
    guard_change_alert: Option<bool>,
    dispatch_due_notifications: Option<bool>,
) -> DesktopResult<CompanionRoutineStatusDto> {
    companion_get_routine_status_with_state(
        &state,
        nine_ball_ceiling,
        guard_change_alert,
        dispatch_due_notifications,
    )
    .await
}

pub async fn companion_get_routine_status_with_state(
    state: &AppState,
    nine_ball_ceiling: Option<String>,
    guard_change_alert: Option<bool>,
    dispatch_due_notifications: Option<bool>,
) -> DesktopResult<CompanionRoutineStatusDto> {
    let guard = inspect_companion_replay_guardrail(state).await;
    if guard.blind_locked {
        let phase = sumi_agent_memory::VietnamRoutinePhase::IntradayCalmMode;
        return Ok(CompanionRoutineStatusDto {
            now_ict_iso: "blind_locked".to_owned(),
            trading_date: "blind_locked".to_owned(),
            is_vn_trading_day: true,
            is_vn_holiday: false,
            phase_code: phase.code().to_owned(),
            phase_label_vi: "Chế độ Thi Mù Dojo — Khóa Lộ Đáp Án".to_owned(),
            phase,
            suppress_non_urgent_alerts: true,
            urgent_override_active: false,
            urgent_override_reason_vi: None,
            nine_ball_ceiling_code: "2/3".to_owned(),
            guard_change_alert: false,
            checklist: sumi_agent_memory::CompanionDailyChecklistDto {
                trading_date: "blind_locked".to_owned(),
                is_vn_trading_day: true,
                step1_macro_9ball_done: false,
                step2_portfolio_sl_done: false,
                step3_top_mistake_pledge_done: false,
                top_mistake_code: None,
                top_mistake_title_vi: None,
                today_new_fills_count: 0,
                eod_5s_choice: None,
                dojo_replay_done: false,
                suggested_dojo_replay: None,
                completed_steps_count: 0,
                total_required_steps: 3,
                day_completed: false,
                updated_at_ms: 0,
            },
            prefs: sumi_agent_memory::CompanionRoutinePrefsDto {
                calm_mode_intraday: true,
                macos_notifications_enabled: false,
                telegram_notifications_enabled: false,
                current_streak_days: 0,
                best_streak_days: 0,
                last_completed_trading_date: None,
                updated_at_ms: 0,
            },
            pending_reminders: Vec::new(),
            due_reminders: Vec::new(),
            weekly_compliance_pct: None,
            coach_headline_vi: "Đang ở chế độ Thi Mù Dojo chưa lật đề — ẩn gợi ý Replay & lịch nhắc cá nhân để chống lộ mã.".to_owned(),
        });
    }

    let data_dir = state.data_dir.clone();
    let config_dir = state.config_dir.clone();
    let market_store = state.market_store.clone();
    let now_ms = Utc::now().timestamp_millis();
    let replay_active = guard.replay_active;
    let clamped_as_of = resolve_replay_clamped_as_of(None, &guard);
    let allow_cache_write = !replay_active;
    let do_dispatch = dispatch_due_notifications.unwrap_or(false) && !replay_active;

    let (status, popped_due) = tokio::task::spawn_blocking(move || -> DesktopResult<_> {
        let mem = SumiAgentMemoryStore::open_fast_if_initialized(&default_agent_brain_dir(Some(
            &data_dir,
        )))
        .map_err(|e| DesktopError::Internal(e.to_string()))?;
        let as_of = clamped_as_of;
        let eff_eval_ms = if replay_active {
            chrono::NaiveDate::parse_from_str(&as_of, "%Y-%m-%d")
                .ok()
                .and_then(|d| d.and_hms_opt(8, 10, 0))
                .map_or(now_ms, |dt| dt.and_utc().timestamp_millis())
        } else {
            now_ms
        };
        let clean_ceiling_opt = nine_ball_ceiling
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let (eff_ceiling_owned, eff_guard_alert) =
            if let (Some(c), Some(ga)) = (clean_ceiling_opt, guard_change_alert) {
                (c.to_owned(), ga)
            } else {
                let (live_ceiling, live_guard_alert, _) =
                    sumi_cli::agent_tools::evaluate_fast_nine_ball_ceiling(
                        Some(&market_store),
                        Some(&as_of),
                    );
                (
                    clean_ceiling_opt
                        .unwrap_or(live_ceiling.as_str())
                        .to_owned(),
                    guard_change_alert.unwrap_or(live_guard_alert),
                )
            };
        let eff_ceiling = eff_ceiling_owned.as_str();
        let shield_alerts = mem
            .evaluate_personal_holding_shield(Some(&market_store), &as_of)
            .map_or(0, |s| s.urgent_alert_count);
        let bridge = YumekoReadOnlyBridge::discover_default();
        let rep_opt = mem
            .compute_personal_forensics_arc(
                Some(&market_store),
                Some(&bridge),
                &as_of,
                allow_cache_write,
            )
            .ok();
        let top_hint = rep_opt
            .as_ref()
            .and_then(|r| r.fingerprint.top_mistakes.first())
            .map(|b| (b.short_code.as_str(), b.title_vi.as_str()));
        let camps = rep_opt.as_ref().map_or(&[][..], |r| r.campaigns.as_slice());

        let due_fired = if do_dispatch {
            mem.pop_and_advance_due_reminders(now_ms)
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        let mut st = mem
            .evaluate_companion_routine_status(
                eff_eval_ms,
                eff_ceiling,
                eff_guard_alert,
                shield_alerts,
                top_hint,
                camps,
                false,
            )
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        if replay_active {
            st.pending_reminders.clear();
            st.due_reminders.clear();
        }
        merge_popped_due_reminders(&mut st, &due_fired);
        Ok((st, due_fired))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))??;

    // Always deliver explicit user-scheduled reminders once popped (`pop_and_advance_due_reminders`
    // already marked them `'fired'`, so Calm Mode must never swallow explicit user reminders!).
    if !popped_due.is_empty() {
        let prefs = status.prefs.clone();
        let secrets_path = config_dir.join("alerts_secrets.json");
        for rem in &popped_due {
            if prefs.macos_notifications_enabled {
                send_macos_notification_nonblocking("Sumi · Lịch Nhắc Kỷ Luật", &rem.title);
            }
            if prefs.telegram_notifications_enabled {
                let alert_cfg = load_alert_delivery_config_from(&secrets_path);
                let tok = alert_cfg.telegram_bot_token.trim().to_owned();
                let cid = alert_cfg.telegram_chat_id.trim().to_owned();
                if !tok.is_empty() && !cid.is_empty() {
                    let msg = format!(
                        "⏰ Sumi Nhắc Kỷ Luật ({})\n{}{}",
                        rem.scheduled_at_ict,
                        rem.title,
                        rem.symbol
                            .as_ref()
                            .map_or_else(String::new, |s| format!("\nMã: {s}"))
                    );
                    sumi_data::ensure_rustls_crypto_provider();
                    if let Ok(http) = reqwest::Client::builder()
                        .timeout(std::time::Duration::from_secs(5))
                        .build()
                    {
                        let url = format!("https://api.telegram.org/bot{tok}/sendMessage");
                        let _ = http
                            .post(&url)
                            .json(&serde_json::json!({ "chat_id": cid, "text": msg }))
                            .send()
                            .await;
                    }
                }
            }
        }
    }

    Ok(status)
}

#[tauri::command]
pub async fn companion_record_checklist_action_cmd(
    state: State<'_, AppState>,
    action_step: String,
    eod_5s_choice: Option<String>,
    top_mistake_code: Option<String>,
    trading_date: Option<String>,
) -> DesktopResult<CompanionRoutinePrefsDto> {
    let data_dir = state.data_dir.clone();
    let now_ms = Utc::now().timestamp_millis();
    tokio::task::spawn_blocking(move || {
        let mem = SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(&data_dir)), None)
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        mem.record_companion_checklist_action(
            trading_date.as_deref(),
            &action_step,
            eod_5s_choice.as_deref(),
            top_mistake_code.as_deref(),
            now_ms,
        )
        .map_err(|e| DesktopError::Internal(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[tauri::command]
pub async fn companion_schedule_natural_reminder_cmd(
    state: State<'_, AppState>,
    prompt: String,
    symbol: Option<String>,
    when_ict: Option<String>,
) -> DesktopResult<CompanionReminderItemDto> {
    let data_dir = state.data_dir.clone();
    let now_ms = Utc::now().timestamp_millis();
    tokio::task::spawn_blocking(move || {
        let mem = SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(&data_dir)), None)
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        mem.parse_and_schedule_natural_reminder(
            &prompt,
            symbol.as_deref(),
            when_ict.as_deref(),
            now_ms,
        )
        .map_err(|e| DesktopError::Internal(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[tauri::command]
pub async fn companion_dismiss_reminder_cmd(
    state: State<'_, AppState>,
    reminder_id: String,
) -> DesktopResult<bool> {
    let data_dir = state.data_dir.clone();
    let now_ms = Utc::now().timestamp_millis();
    tokio::task::spawn_blocking(move || {
        let mem = SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(&data_dir)), None)
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        mem.dismiss_companion_reminder(&reminder_id, now_ms)
            .map_err(|e| DesktopError::Internal(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[tauri::command]
pub async fn companion_update_routine_prefs_cmd(
    state: State<'_, AppState>,
    calm_mode_intraday: Option<bool>,
    macos_notifications_enabled: Option<bool>,
    telegram_notifications_enabled: Option<bool>,
) -> DesktopResult<CompanionRoutinePrefsDto> {
    let data_dir = state.data_dir.clone();
    let now_ms = Utc::now().timestamp_millis();
    tokio::task::spawn_blocking(move || {
        let mem = SumiAgentMemoryStore::open(&default_agent_brain_dir(Some(&data_dir)), None)
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        mem.update_companion_routine_prefs(
            calm_mode_intraday,
            macos_notifications_enabled,
            telegram_notifications_enabled,
            now_ms,
        )
        .map_err(|e| DesktopError::Internal(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[tauri::command]
pub fn companion_list_guides_cmd() -> Vec<CompanionGuideChapterDto> {
    list_embedded_guides()
}

fn read_weekly_scenario_plan_for_guard(
    bridge: &YumekoReadOnlyBridge,
    sumi_data_dir: &std::path::Path,
    as_of: Option<&str>,
    guard: &CompanionReplayGuardrail,
) -> DesktopResult<Option<sumi_yumeko_bridge::WeeklyScenarioPlanV1>> {
    if guard.blind_locked {
        return Ok(None);
    }
    let eff_as_of = resolve_replay_clamped_as_of(as_of, guard);
    bridge
        .read_active_weekly_scenario_plan_with_sumi_dir_as_of(Some(&eff_as_of), Some(sumi_data_dir))
        .map_err(|e| DesktopError::Internal(e.to_string()))
}

#[tauri::command]
pub async fn companion_get_weekly_scenario_plan_cmd(
    state: State<'_, AppState>,
    as_of: Option<String>,
) -> DesktopResult<Option<sumi_yumeko_bridge::WeeklyScenarioPlanV1>> {
    let guard = inspect_companion_replay_guardrail(&state).await;
    if guard.blind_locked {
        return Ok(None);
    }
    let data_dir = state.data_dir.clone();
    tokio::task::spawn_blocking(move || {
        let bridge = YumekoReadOnlyBridge::discover_default();
        read_weekly_scenario_plan_for_guard(&bridge, &data_dir, as_of.as_deref(), &guard)
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

fn send_macos_notification_nonblocking(title: &str, body: &str) {
    #[cfg(target_os = "macos")]
    {
        let safe_title = title.replace('\\', "\\\\").replace('"', "\\\"");
        let safe_body = body.replace('\\', "\\\\").replace('"', "\\\"");
        let script = format!("display notification \"{safe_body}\" with title \"{safe_title}\"");
        let _ = std::process::Command::new("osascript")
            .arg("-e")
            .arg(script)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (title, body);
    }
}

fn merge_popped_due_reminders(
    status: &mut CompanionRoutineStatusDto,
    popped_due: &[CompanionReminderItemDto],
) {
    for rem in popped_due {
        if !status
            .due_reminders
            .iter()
            .any(|existing| existing.reminder_id == rem.reminder_id)
        {
            status.due_reminders.push(rem.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b10_3_popped_due_reminders_are_preserved_in_routine_status_for_frontend_banner_and_toast() {
        let tmp = tempfile::tempdir().unwrap();
        let mem = SumiAgentMemoryStore::open(tmp.path(), None).unwrap();
        // Schedule a reminder due 5 minutes ago
        let now_ms = 1_756_260_000_000_i64;
        let scheduled = mem
            .parse_and_schedule_natural_reminder(
                "Nhắc tôi kiểm tra Keylevel SSI",
                Some("HOSE:SSI"),
                Some("2025-08-27 08:35"),
                now_ms - 600_000,
            )
            .unwrap();
        let popped = mem.pop_and_advance_due_reminders(now_ms).unwrap();
        assert_eq!(popped.len(), 1);
        assert_eq!(popped[0].reminder_id, scheduled.reminder_id);

        let mut st = mem
            .evaluate_companion_routine_status(now_ms, "2/3", false, 0, None, &[], false)
            .unwrap();
        // Recently fired (`<= 12h`) unacknowledged reminder is retained across status refreshes,
        // and `merge_popped_due_reminders` deduplicates without creating duplicate banner entries.
        assert_eq!(st.due_reminders.len(), 1);
        merge_popped_due_reminders(&mut st, &popped);
        assert_eq!(st.due_reminders.len(), 1);
        assert_eq!(st.due_reminders[0].reminder_id, scheduled.reminder_id);
        assert_eq!(st.due_reminders[0].symbol.as_deref(), Some("SSI"));

        // Also test a freshly popped reminder not yet present in `st.due_reminders` merges cleanly:
        let mut empty_st = st.clone();
        empty_st.due_reminders.clear();
        merge_popped_due_reminders(&mut empty_st, &popped);
        assert_eq!(empty_st.due_reminders.len(), 1);
        assert_eq!(empty_st.due_reminders[0].reminder_id, scheduled.reminder_id);

        // Once the user clicks "Đã xem" (`dismiss_companion_reminder`), `due_reminders` clears:
        assert!(
            mem.dismiss_companion_reminder(&scheduled.reminder_id, now_ms + 1_000)
                .unwrap()
        );
        let st_after_dismiss = mem
            .evaluate_companion_routine_status(now_ms + 5_000, "2/3", false, 0, None, &[], false)
            .unwrap();
        assert!(st_after_dismiss.due_reminders.is_empty());
    }

    #[test]
    fn b8_pretrade_guard_query_dto_deserializes_custom_equity_max_pos_and_price_plane() {
        let dto: PreTradeGuardQueryDto = serde_json::from_str(
            r#"{
                "symbol": "HOSE:HPG",
                "side": "BUY",
                "entryPrice": 21360.0,
                "stopLoss": 20400.0,
                "targetPrice": 24500.0,
                "quantity": 10000.0,
                "accountEquityVnd": 2000000000.0,
                "maxPositionPct": 25.0,
                "pricePlane": "splits",
                "asOf": "2025-01-15"
            }"#,
        )
        .unwrap();
        assert_eq!(dto.account_equity_vnd, Some(2_000_000_000.0));
        assert_eq!(dto.max_position_pct, Some(25.0));
        assert_eq!(dto.price_plane.as_deref(), Some("splits"));
    }

    #[test]
    fn v432_weekly_scenario_plan_enforces_blind_lock_and_replay_cursor_pit_clamp() {
        let tmp = tempfile::tempdir().unwrap();
        let bridge = YumekoReadOnlyBridge::new(tmp.path().join("missing.sqlite"), None);

        // Seed two SHA-256-valid weekly plan files in `tmp/weekly_scenario_plans/`
        let plans_dir = tmp.path().join("weekly_scenario_plans");
        std::fs::create_dir_all(&plans_dir).unwrap();
        let mk_branch = |code: &str, forbid_bo: bool| sumi_yumeko_bridge::WeeklyScenarioBranchV1 {
            scenario_code: code.to_owned(),
            badge_vi: code.to_owned(),
            vnindex_trigger_vi: "VNI".to_owned(),
            vnindex_floor: None,
            vnindex_ceiling: None,
            tm_ts_mbz_trigger_vi: "MB20".to_owned(),
            max_equity_exposure_pct: 50.0,
            max_slots: 3,
            forbid_breakout_entries: forbid_bo,
            focus_symbols: Vec::new(),
            sector_rotations: Vec::new(),
            vn30f1m_t2_hedge: sumi_yumeko_bridge::WeeklyVn30f1mHedgePlanV1 {
                locked_t2_notional_vnd: 0.0,
                portfolio_beta: 1.0,
                vn30f1m_ref_points: 1_350.0,
                hedge_coverage_ratio_min: 0.3,
                hedge_coverage_ratio_max: 0.5,
                recommended_short_contracts_min: 0,
                recommended_short_contracts_max: 0,
                trigger_and_unwind_rule_vi: "0".to_owned(),
            },
            action_playbook_vi: "OK".to_owned(),
        };
        for (wid, dt, title) in [
            ("2026-W49", "2026-12-04", "Kế hoạch Tuần 49"),
            ("2026-W52", "2026-12-22", "Kế hoạch Tuần 52"),
        ] {
            let mut plan = sumi_yumeko_bridge::WeeklyScenarioPlanV1 {
                schema_version: sumi_yumeko_bridge::WEEKLY_SCENARIO_PLAN_SCHEMA_V1.to_owned(),
                week_id: wid.to_owned(),
                as_of: dt.to_owned(),
                status: "sealed".to_owned(),
                active_scenario_code: "bull".to_owned(),
                title_vi: title.to_owned(),
                gate_summary_vi: String::new(),
                scenarios: vec![
                    mk_branch("bull", false),
                    mk_branch("sideway_box", true),
                    mk_branch("risk_off", true),
                ],
                prior_week_adherence: None,
                source_device_id: "test_dev".to_owned(),
                updated_at_utc: format!("{dt}T08:00:00Z"),
                sealed_at_utc: Some(format!("{dt}T08:00:00Z")),
                plan_sha256: String::new(),
            };
            plan.plan_sha256 = plan.compute_canonical_plan_sha256().unwrap();
            std::fs::write(
                plans_dir.join(format!("{wid}.json")),
                serde_json::to_vec(&plan).unwrap(),
            )
            .unwrap();
        }

        // 1. Blind-Drill locked -> MUST return `None` (`0` spoiler leak)
        let blind_guard = CompanionReplayGuardrail {
            blind_locked: true,
            replay_active: true,
            replay_cursor_ict_ymd: Some("2026-12-23".to_owned()),
        };
        assert!(
            read_weekly_scenario_plan_for_guard(
                &bridge,
                tmp.path(),
                Some("2026-12-23"),
                &blind_guard
            )
            .unwrap()
            .is_none()
        );

        // 2. Bar Replay at `2026-12-10` -> even if caller requests `2026-12-23` (or `None`), MUST clamp to `<= 2026-12-10` (`2026-W49`)!
        let replay_guard = CompanionReplayGuardrail {
            blind_locked: false,
            replay_active: true,
            replay_cursor_ict_ymd: Some("2026-12-10".to_owned()),
        };
        let clamped = read_weekly_scenario_plan_for_guard(
            &bridge,
            tmp.path(),
            Some("2026-12-23"),
            &replay_guard,
        )
        .unwrap()
        .expect("Should resolve 2026-W49 <= 2026-12-10");
        assert_eq!(clamped.week_id, "2026-W49");
    }
}
