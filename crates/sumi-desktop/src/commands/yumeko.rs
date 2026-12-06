use std::path::PathBuf;

use sumi_core::scanner::MarketExposureCeiling;
use sumi_data::{Adjustment, BarQueryMode, Interval, SeriesKey, SymbolKey};
use sumi_yumeko_bridge::{
    BlackboxCalibrationReportDto, CorporateSafetyAuditDto, DivisionSymbolEntryDto,
    ExportedVerdictListItem, ExportedVerdictReceipt, Kt01AfcSummary, QmvRealChartSeriesDto,
    ResearchExportVerificationDto, TopDownSymbolContextDto, YumekoBridgeStatus,
    YumekoReadOnlyBridge, evaluate_kt01_gate_with_macro_and_pit_context,
    export_kt01_verdict_to_disk, list_exported_verdicts,
};
use tauri::State;

use crate::commands::analog_cone::compute_analog_cone;
use crate::deeplink::{YumekoLaunchResultDto, launch_or_focus_yumeko, normalize_plain_symbol};
use crate::error::{DesktopError, DesktopResult};
use crate::state::AppState;

/// Inspects read-only Yumeko v3.0 SQLite availability, latest `as_of` dates, and cluster counts.
#[tauri::command]
pub async fn yumeko_get_bridge_status() -> DesktopResult<YumekoBridgeStatus> {
    tokio::task::spawn_blocking(|| {
        let bridge = YumekoReadOnlyBridge::discover_default();
        bridge
            .get_status()
            .map_err(|e| DesktopError::Internal(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

/// Loads full Top-Down context (`VM01 -> HP01 -> DN01 -> DM01`) for `ticker` at optional PIT `as_of`.
#[tauri::command]
pub async fn yumeko_get_topdown_context(
    ticker: String,
    as_of: Option<String>,
) -> DesktopResult<TopDownSymbolContextDto> {
    tokio::task::spawn_blocking(move || {
        let bridge = YumekoReadOnlyBridge::discover_default();
        bridge
            .load_topdown_context(&ticker, as_of.as_deref())
            .map_err(|e| DesktopError::Internal(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

/// Loads real QMV Blackbox chart series (`QMV_STOCK_BB`, `QMV_ACTIVE_MONEY`, `QMV_FOREIGN_FLOW`)
/// marked with explicit `sourceProvenance` (`"qmv_real"` vs `"local_proxy"`).
#[tauri::command]
pub async fn yumeko_get_qmv_series(
    ticker: String,
    as_of: Option<String>,
) -> DesktopResult<QmvRealChartSeriesDto> {
    tokio::task::spawn_blocking(move || {
        let bridge = YumekoReadOnlyBridge::discover_default();
        bridge
            .load_qmv_stock_series(&ticker, as_of.as_deref())
            .map_err(|e| DesktopError::Internal(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

/// Resolves Replay-aware `(effective_as_of, is_blind_masked)` so `KT01` & `Hỏi Yumeko AI`:
/// 1. Fail closed while `True Blind Replay Drill` is unrevealed (`HIGH-03`, zero symbol/date leak).
/// 2. Automatically lock `as_of` to the active historical Replay cursor date (VN `UTC+7`) when
///    `as_of` was not explicitly supplied via deep-link (`HIGH-03`, zero future bar leak).
async fn resolve_replay_aware_as_of_and_blind_guard(
    state: &AppState,
    raw_ticker: &str,
    explicit_as_of: Option<String>,
) -> DesktopResult<Option<String>> {
    if raw_ticker.trim().starts_with("MÃ ẨN") {
        return Err(DesktopError::Validation(
            "Chế độ Luyện Mù đang ẩn danh tính mã — hãy lật mở mã thật trước khi xuất KT01 hoặc hỏi Yumeko AI."
                .to_owned(),
        ));
    }
    let rg = state.replay.lock().await;
    if let Some(rt) = rg.as_ref()
        && rt.controller.is_active()
    {
        if rt
            .blind_drill
            .as_ref()
            .is_some_and(|b| b.enabled && !b.revealed)
        {
            return Err(DesktopError::Validation(
                "Chế độ Luyện Mù đang ẩn danh tính mã — hãy lật mở mã thật trước khi xuất KT01 hoặc hỏi Yumeko AI."
                    .to_owned(),
            ));
        }
        if explicit_as_of
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .is_none()
        {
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
            if let Some(ms) = ts_ms
                && let Some(vn_tz) = chrono::FixedOffset::east_opt(7 * 3_600)
                && let Some(dt) = chrono::TimeZone::timestamp_millis_opt(&vn_tz, ms).single()
            {
                return Ok(Some(dt.format("%Y-%m-%d").to_string()));
            }
        }
    }
    Ok(explicit_as_of
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty()))
}

/// Evaluates the full `KT01` Confirmation Gate (`1W / 1D / 1H` + QMV Blackbox + AFC + SL/TP)
/// and exports a SHA-256 pinned `KT01GateVerdictV1` + `TechnicalEvidenceBundleV1` (`.json` + `.md`).
#[tauri::command]
pub async fn yumeko_export_kt01_verdict(
    state: State<'_, AppState>,
    ticker: String,
    as_of: Option<String>,
    copy_to_yumeko_dropzone: Option<bool>,
) -> DesktopResult<ExportedVerdictReceipt> {
    let effective_as_of =
        resolve_replay_aware_as_of_and_blind_guard(&state, &ticker, as_of).await?;
    let primary_sym = normalize_plain_symbol(&ticker);
    let sym_target = if ticker.contains('/')
        || ticker.contains('*')
        || ticker.contains('+')
        || ticker.contains('(')
    {
        primary_sym
    } else {
        ticker.clone()
    };
    let sym_key = SymbolKey::parse(&sym_target)?;
    let canonical_ticker = sym_key.ticker();
    let as_of_cutoff_ms = effective_as_of
        .as_deref()
        .and_then(sumi_yumeko_bridge::vn_as_of_end_of_day_ms);

    // Optional AFC summary (non-fatal if bars insufficient)
    let afc_summary: Option<Kt01AfcSummary> = compute_analog_cone(
        state.clone(),
        canonical_ticker.clone(),
        "1D".to_owned(),
        Some(10),
        Some(100),
        Some(true),
        as_of_cutoff_ms,
    )
    .await
    .ok()
    .and_then(|resp| {
        resp.forecast.map(|f| {
            let last_step = f.steps.last();
            Kt01AfcSummary {
                horizon_bars: resp.horizon,
                win_rate_pct: f.win_rate_pct,
                expected_p50_pct: f.expected_return_p50_pct,
                p10_pct: last_step.map_or(0.0, |s| s.p10_ret_pct),
                p90_pct: last_step.map_or(0.0, |s| s.p90_ret_pct),
                prob_tail_drop_6_pct: f.prob_tail_drop_6pct,
            }
        })
    });

    let store = state.market_store.clone();
    let data_dir = state.data_dir.clone();
    let want_dropzone = copy_to_yumeko_dropzone.unwrap_or(true);
    let as_of = effective_as_of;

    tokio::task::spawn_blocking(move || {
        let bridge = YumekoReadOnlyBridge::discover_default();

        let cutoff_ms = as_of
            .as_deref()
            .and_then(sumi_yumeko_bridge::vn_as_of_end_of_day_ms);
        let pit_query_mode = match cutoff_ms {
            Some(cut) => BarQueryMode::Forward {
                before_ms: cut.saturating_add(1),
            },
            None => BarQueryMode::Init,
        };

        let d1_key = SeriesKey::new(&sym_key, Interval::D1, Adjustment::Splits);
        let mut daily_bars = store
            .query_bars(&d1_key, pit_query_mode, 600)
            .map(|r| r.bars)
            .unwrap_or_default();

        // Decision #3: If Yumeko PIT `as_of` is active or local DB has sparse/lagging bars, merge `dnse_real` bars!
        if let Ok(Some(dnse)) = bridge.load_dnse_ohlcv_series(&canonical_ticker, as_of.as_deref())
            && !dnse.sumi_bars.is_empty()
        {
            let first_dnse = dnse.sumi_bars.first().unwrap().timestamp;
            let last_dnse = dnse.sumi_bars.last().unwrap().timestamp;
            let local_last = daily_bars.last().map_or(0, |b| b.timestamp);
            if as_of.is_some() || daily_bars.is_empty() || last_dnse > local_last {
                let mut stitched: Vec<_> = daily_bars
                    .into_iter()
                    .filter(|b| b.timestamp < first_dnse)
                    .collect();
                stitched.extend(dnse.sumi_bars);
                daily_bars = stitched;
            }
        }

        // BUG-YMK-023: Resolve effective final bar date FIRST before querying Top-Down QMV Blackbox
        // so `qmvBlackboxSnapshot.contentDate <= verdict.asOf` is strictly guaranteed in both Live & PIT modes!
        let inferred_bar_date = daily_bars.last().and_then(|b| {
            chrono::TimeZone::timestamp_millis_opt(&chrono::Utc, b.timestamp)
                .single()
                .map(|dt| dt.format("%Y-%m-%d").to_string())
        });
        let effective_as_of_for_topdown = match (
            as_of
                .as_deref()
                .map(str::trim)
                .filter(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok()),
            inferred_bar_date,
        ) {
            (Some(exp), Some(bar_dt)) => Some(if bar_dt.as_str() < exp {
                bar_dt
            } else {
                exp.to_owned()
            }),
            (Some(exp), None) => Some(exp.to_owned()),
            (None, Some(bar_dt)) => Some(bar_dt),
            (None, None) => None,
        };
        let topdown = bridge
            .load_topdown_context(&canonical_ticker, effective_as_of_for_topdown.as_deref())
            .ok();

        let h1_cutoff_ms = effective_as_of_for_topdown
            .as_deref()
            .and_then(sumi_yumeko_bridge::vn_as_of_end_of_day_ms);
        let h1_query_mode = match h1_cutoff_ms {
            Some(cut) => BarQueryMode::Forward {
                before_ms: cut.saturating_add(1),
            },
            None => pit_query_mode,
        };
        let h1_key = SeriesKey::new(&sym_key, Interval::H1, Adjustment::Splits);
        let hourly_bars = store
            .query_bars(&h1_key, h1_query_mode, 200)
            .ok()
            .map(|r| r.bars)
            .filter(|v| v.len() >= 20);

        let pit_cut_ms = h1_cutoff_ms
            .or_else(|| daily_bars.last().map(|b| b.timestamp))
            .unwrap_or(i64::MAX / 4);
        let pit_records = store
            .query_pit_quarterly_fundamentals_at(&sym_key.symbol, pit_cut_ms)
            .unwrap_or_default();
        let vnindex_bars = SymbolKey::new("HOSE", "VNINDEX")
            .ok()
            .and_then(|vk| {
                store
                    .query_bars(
                        &SeriesKey::new(&vk, Interval::D1, Adjustment::Splits),
                        h1_query_mode,
                        260,
                    )
                    .ok()
            })
            .map(|r| r.bars)
            .filter(|v| v.len() >= 25);
        let unadj_close = store
            .query_bars(
                &SeriesKey::new(&sym_key, Interval::D1, Adjustment::Unadjusted),
                h1_query_mode,
                1,
            )
            .ok()
            .and_then(|r| r.bars.last().map(|b| b.close));

        let pit_populated = store.count_pit_quarterly_fundamentals().unwrap_or(0) >= 50;
        let (nb_code, _, _, vni_up, bbs20, idx_breadth_div) =
            sumi_cli::agent_tools::evaluate_live_nine_ball_snapshot_v2(
                Some(&store),
                effective_as_of_for_topdown.as_deref(),
            );
        let macro_ceil = match nb_code.as_str() {
            "0/3" => Some(MarketExposureCeiling::CashZero),
            "1/3" => Some(MarketExposureCeiling::OneThird),
            "2/3" => Some(MarketExposureCeiling::TwoThirds),
            "3/3" => Some(MarketExposureCeiling::FullThreeThirds),
            _ => None,
        };

        let verdict = evaluate_kt01_gate_with_macro_and_pit_context(
            &canonical_ticker,
            &daily_bars,
            hourly_bars.as_deref(),
            afc_summary,
            topdown.as_ref(),
            effective_as_of_for_topdown.as_deref(),
            (pit_populated || !pit_records.is_empty()).then_some(pit_records.as_slice()),
            vnindex_bars.as_deref(),
            unadj_close,
            macro_ceil,
            vni_up,
            bbs20,
            idx_breadth_div,
        )
        .map_err(|e| DesktopError::Validation(e.to_string()))?;

        export_kt01_verdict_to_disk(&verdict, Some(&data_dir), want_dropzone)
            .map_err(|e| DesktopError::Internal(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

/// Lists recently exported KT01 verdict bundles from `<SUMI_DATA_DIR>/kt01_verdicts/`.
#[tauri::command]
pub async fn yumeko_list_exported_verdicts(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> DesktopResult<Vec<ExportedVerdictListItem>> {
    let data_dir = state.data_dir.clone();
    let lim = limit.unwrap_or(20);
    tokio::task::spawn_blocking(move || {
        list_exported_verdicts(Some(&data_dir), lim)
            .map_err(|e| DesktopError::Internal(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

/// Verifies a `yumeko research export` folder (`manifest.json` + SHA-256 of exported PIT tables).
#[tauri::command]
pub async fn yumeko_verify_research_export(
    dir: String,
) -> DesktopResult<ResearchExportVerificationDto> {
    tokio::task::spawn_blocking(move || {
        YumekoReadOnlyBridge::verify_research_export_dir(&PathBuf::from(dir.trim()))
            .map_err(|e| DesktopError::Internal(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskYumekoResponseDto {
    pub launch: YumekoLaunchResultDto,
    pub verdict_receipt: Option<ExportedVerdictReceipt>,
}

/// 1-click "Hỏi Yumeko AI (KT01)": exports fresh `KT01GateVerdictV1` into
/// `<YUMEKO_DATA_DIR>/sumi_evidence/<as_of>/<SYM>_<sha8>.json` (non-fatal if bars are sparse)
/// and focuses/launches `Yumeko.app` / `yumeko-desktop.exe` over loopback IPC or URL scheme.
#[tauri::command]
pub async fn yumeko_ask_ai(
    state: State<'_, AppState>,
    ticker: String,
    interval: Option<String>,
    as_of: Option<String>,
) -> DesktopResult<AskYumekoResponseDto> {
    // Hard-block during unrevealed Blind Replay Drill and resolve active Replay cursor date (`HIGH-03`)
    let resolved_as_of = resolve_replay_aware_as_of_and_blind_guard(&state, &ticker, as_of).await?;

    let tf = interval
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("1D")
        .to_owned();

    // Attempt full KT01 verdict export into Yumeko's evidence dropzone first
    let verdict_receipt = yumeko_export_kt01_verdict(
        state.clone(),
        ticker.clone(),
        resolved_as_of.clone(),
        Some(true),
    )
    .await
    .ok();

    let eff_sym = verdict_receipt
        .as_ref()
        .map(|r| r.verdict.symbol.clone())
        .unwrap_or_else(|| normalize_plain_symbol(&ticker));
    let eff_as_of = verdict_receipt
        .as_ref()
        .map(|r| r.verdict.as_of.clone())
        .or(resolved_as_of);
    let evidence_path = verdict_receipt.as_ref().and_then(|r| {
        r.yumeko_dropzone_path
            .clone()
            .or_else(|| Some(r.json_path.clone()))
    });

    let launch = tokio::task::spawn_blocking(move || {
        launch_or_focus_yumeko(
            &eff_sym,
            &tf,
            eff_as_of.as_deref(),
            evidence_path.as_deref(),
            None,
        )
        .map_err(DesktopError::Internal)
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))??;

    Ok(AskYumekoResponseDto {
        launch,
        verdict_receipt,
    })
}

/// Evaluates Point-in-Time Corporate Safety Gate (`"Không được chết"` 5 criteria + `Beneish M-Score`).
#[tauri::command]
pub async fn yumeko_get_corporate_safety(
    state: State<'_, AppState>,
    ticker: String,
    as_of: Option<String>,
) -> DesktopResult<CorporateSafetyAuditDto> {
    let eff_as_of = resolve_replay_aware_as_of_and_blind_guard(&state, &ticker, as_of).await?;
    tokio::task::spawn_blocking(move || {
        let bridge = YumekoReadOnlyBridge::discover_default();
        bridge
            .evaluate_corporate_safety_gate(&ticker, eff_as_of.as_deref())
            .map_err(|e| DesktopError::Internal(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

/// Reads Yumeko's full `division_current` (`qmv_division_daily`, `> 1,000` symbols) map read-only.
#[tauri::command]
pub async fn yumeko_get_division_map(
    as_of: Option<String>,
) -> DesktopResult<std::collections::HashMap<String, DivisionSymbolEntryDto>> {
    tokio::task::spawn_blocking(move || {
        let bridge = YumekoReadOnlyBridge::discover_default();
        bridge
            .read_division_daily_map(as_of.as_deref())
            .map_err(|e| DesktopError::Internal(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

/// Runs empirical parameter calibration between Yumeko's `qmv_real` Blackbox series and Sumi's OHLCV Proxy.
#[tauri::command]
pub async fn yumeko_calibrate_blackbox_proxy(
    state: State<'_, AppState>,
    ticker: String,
    as_of: Option<String>,
) -> DesktopResult<BlackboxCalibrationReportDto> {
    let eff_as_of = resolve_replay_aware_as_of_and_blind_guard(&state, &ticker, as_of).await?;
    let sym_key = SymbolKey::parse(&ticker)?;
    let store = state.market_store.clone();
    tokio::task::spawn_blocking(move || {
        let d1_key = SeriesKey::new(&sym_key, Interval::D1, Adjustment::Splits);
        let local_bars = store
            .query_bars(&d1_key, BarQueryMode::Init, 500)
            .map(|r| r.bars)
            .unwrap_or_default();
        let bridge = YumekoReadOnlyBridge::discover_default();
        bridge
            .calibrate_blackbox_proxy(&ticker, &local_bars, eff_as_of.as_deref())
            .map_err(|e| DesktopError::Internal(e.to_string()))
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}
