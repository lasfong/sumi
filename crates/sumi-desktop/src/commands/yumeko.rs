use std::path::PathBuf;

use sumi_core::indicators::{
    NATIVE_BB_V41_ALPHA_DEMAND, compute_sumi_native_bb_v41_with_benchmark,
};
use sumi_core::model::Candle;
use sumi_core::scanner::MarketExposureCeiling;
use sumi_data::{Adjustment, BarQueryMode, Interval, SeriesKey, SymbolKey};
use sumi_yumeko_bridge::{
    BlackboxCalibrationReportDto, CorporateSafetyAuditDto, DivisionSymbolEntryDto,
    ExportedVerdictListItem, ExportedVerdictReceipt, Kt01AfcSummary, NativeBbV41ChartPointDto,
    QmvRealChartSeriesDto, ResearchExportVerificationDto, TopDownSymbolContextDto,
    Vm01MarketContextDto, YumekoBridgeStatus, YumekoReadOnlyBridge,
    evaluate_kt01_gate_with_store_and_pit_context, export_kt01_verdict_to_disk,
    list_exported_verdicts,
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

fn empty_blind_topdown_context(as_of: Option<String>) -> TopDownSymbolContextDto {
    TopDownSymbolContextDto {
        symbol: "BLIND".to_owned(),
        requested_as_of: as_of,
        effective_as_of: None,
        bridge_available: false,
        flow_provenance: "blind_normalized".to_owned(),
        vm01_market: Vm01MarketContextDto {
            effective_as_of: None,
            market_sentiment: None,
            market_bbm_05: None,
            market_bbm_20: None,
            market_bbmz_05: None,
            market_bbmz_20: None,
            market_foreign_net_value: None,
            top_sectors: Vec::new(),
            macro_highlights: Vec::new(),
        },
        hp01_blackbox: None,
        dn01_valuations: Vec::new(),
        dm01_real_holding: None,
        dm01_yumeko_watchlist: None,
        episodic_theses: Vec::new(),
        dnse_pit_available: false,
        dn01_safety_audit: None,
        active_weekly_scenario_plan: None,
        gaps: Vec::new(),
    }
}

/// Hydrates 59-column PIT BCTC quarterly valuations & corporate safety audit from Sumi's standalone
/// `SqliteMarketStore` (`<= effective_as_of`) onto `TopDownSymbolContextDto` so `TopDownContextStrip`
/// and `RightWidgetBar` always show `1:1` identical `P/E, P/B` without false `dn01_valuation_missing` gaps.
fn hydrate_topdown_context_from_market_store(
    ctx: &mut TopDownSymbolContextDto,
    market_store: &sumi_data::SqliteMarketStore,
    ticker: &str,
    effective_as_of: Option<&str>,
) {
    let resolved_sym_opt = SymbolKey::parse(ticker).ok().or_else(|| {
        let plain = normalize_plain_symbol(ticker);
        (!plain.is_empty()).then(|| {
            sumi_data::personal_gateway::resolve_and_stitch_migrated_vn_symbol(
                &plain,
                Some(market_store),
            )
        })
    });
    let Some(sym_key) = resolved_sym_opt else {
        return;
    };
    let is_vn_equity = matches!(sym_key.exchange.as_str(), "HOSE" | "HNX" | "UPCOM")
        && !sumi_core::forensics::is_non_equity_index_or_derivative(
            &sym_key.symbol,
            &sym_key.to_string(),
        );
    if !is_vn_equity {
        return;
    }
    if let Ok(vals) = sumi_yumeko_bridge::build_market_store_quarterly_valuations(
        market_store,
        &sym_key,
        effective_as_of,
    ) && !vals.is_empty()
    {
        ctx.dn01_valuations = vals;
        ctx.gaps
            .retain(|g| !g.starts_with("dn01_valuation_missing_for_"));
    }
    if let Ok(audit) = sumi_yumeko_bridge::evaluate_market_store_corporate_safety(
        market_store,
        &sym_key.symbol,
        effective_as_of,
    ) && audit.data_available
    {
        ctx.dn01_safety_audit = Some(audit);
    }
}

/// Loads full Top-Down context (`VM01 -> HP01 -> DN01 -> DM01`) for `ticker` at optional PIT `as_of`.
#[tauri::command]
pub async fn yumeko_get_topdown_context(
    state: State<'_, AppState>,
    ticker: String,
    as_of: Option<String>,
) -> DesktopResult<TopDownSymbolContextDto> {
    let env_blind = std::env::var("SUMI_BLIND_LOCK")
        .ok()
        .is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes"));
    if env_blind || ticker.trim().starts_with("MÃ ẨN") {
        return Ok(empty_blind_topdown_context(as_of));
    }
    let req_clean = as_of
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let (effective_as_of, blind_unrevealed) = {
        let rg = state.replay.lock().await;
        if let Some(rt) = rg.as_ref()
            && rt.controller.is_active()
        {
            if rt
                .blind_drill
                .as_ref()
                .is_some_and(|b| b.enabled && !b.revealed)
            {
                (req_clean, true)
            } else {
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
                let cursor_ymd = ts_ms
                    .and_then(|ms| {
                        let vn_tz = chrono::FixedOffset::east_opt(7 * 3_600)?;
                        chrono::TimeZone::timestamp_millis_opt(&vn_tz, ms).single()
                    })
                    .map(|dt| dt.format("%Y-%m-%d").to_string());
                let clamped = match (req_clean, cursor_ymd) {
                    (Some(r), Some(c)) => Some(if r.as_str() <= c.as_str() { r } else { c }),
                    (None, Some(c)) => Some(c),
                    (r, None) => r,
                };
                (clamped, false)
            }
        } else {
            (req_clean, false)
        }
    };
    if blind_unrevealed {
        return Ok(empty_blind_topdown_context(effective_as_of));
    }

    let data_dir = state.data_dir.clone();
    let market_store = state.market_store.clone();
    tokio::task::spawn_blocking(move || {
        let bridge = YumekoReadOnlyBridge::discover_default();
        let mut ctx = bridge
            .load_topdown_context(&ticker, effective_as_of.as_deref())
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        if let Ok(Some(plan)) = bridge.read_active_weekly_scenario_plan_with_sumi_dir_as_of(
            effective_as_of.as_deref(),
            Some(&data_dir),
        ) {
            ctx.active_weekly_scenario_plan = sumi_yumeko_bridge::merge_best_weekly_scenario_plan(
                ctx.active_weekly_scenario_plan.take(),
                Some(plan),
                effective_as_of.as_deref(),
            );
        }
        hydrate_topdown_context_from_market_store(
            &mut ctx,
            &market_store,
            &ticker,
            effective_as_of.as_deref(),
        );
        Ok(ctx)
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

/// Loads real QMV Blackbox chart series (`QMV_STOCK_BB`, `QMV_ACTIVE_MONEY`, `QMV_FOREIGN_FLOW`)
/// marked with explicit `sourceProvenance` (`"qmv_real"` when Yumeko rows exist, or
/// `"sumi_native_bb_v41"` hydrated from `1D splits + 1D unadjusted + HOSE:VNINDEX` otherwise).
#[tauri::command]
pub async fn yumeko_get_qmv_series(
    state: State<'_, AppState>,
    ticker: String,
    as_of: Option<String>,
) -> DesktopResult<QmvRealChartSeriesDto> {
    if ticker.trim().starts_with("MÃ ẨN") {
        return Ok(QmvRealChartSeriesDto {
            symbol: ticker,
            as_of,
            source_provenance: "blind_normalized".to_owned(),
            is_provider_proprietary: false,
            stock_bb: Vec::new(),
            active_money: Vec::new(),
            foreign_flow: Vec::new(),
            native_bb_v41: Vec::new(),
            market_slot_gearbox: None,
            sumi_v4_signature: Vec::new(),
        });
    }
    let (effective_as_of, blind_unrevealed) = {
        let rg = state.replay.lock().await;
        if let Some(rt) = rg.as_ref()
            && rt.controller.is_active()
        {
            if rt
                .blind_drill
                .as_ref()
                .is_some_and(|b| b.enabled && !b.revealed)
            {
                (as_of, true)
            } else if normalize_plain_symbol(&rt.ticker) == normalize_plain_symbol(&ticker)
                && as_of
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
                let inferred = ts_ms
                    .and_then(|ms| {
                        let vn_tz = chrono::FixedOffset::east_opt(7 * 3_600)?;
                        chrono::TimeZone::timestamp_millis_opt(&vn_tz, ms).single()
                    })
                    .map(|dt| dt.format("%Y-%m-%d").to_string());
                (inferred, false)
            } else {
                (as_of, false)
            }
        } else {
            (as_of, false)
        }
    };
    if blind_unrevealed {
        return Ok(QmvRealChartSeriesDto {
            symbol: normalize_plain_symbol(&ticker),
            as_of: effective_as_of,
            source_provenance: "blind_normalized".to_owned(),
            is_provider_proprietary: false,
            stock_bb: Vec::new(),
            active_money: Vec::new(),
            foreign_flow: Vec::new(),
            native_bb_v41: Vec::new(),
            market_slot_gearbox: None,
            sumi_v4_signature: Vec::new(),
        });
    }

    let store = state.market_store.clone();
    let screener_cache = state.screener_cache.clone();
    tokio::task::spawn_blocking(move || {
        let bridge = YumekoReadOnlyBridge::discover_default();
        let mut dto = bridge
            .load_qmv_stock_series(&ticker, effective_as_of.as_deref())
            .map_err(|e| DesktopError::Internal(e.to_string()))?;

        if let Ok(sym_key) = SymbolKey::parse(&ticker) {
            let cutoff_ms = effective_as_of
                .as_deref()
                .and_then(sumi_yumeko_bridge::vn_as_of_end_of_day_ms);
            let mode = match cutoff_ms {
                Some(cut) => BarQueryMode::Forward {
                    before_ms: cut.saturating_add(1),
                },
                None => BarQueryMode::Init,
            };
            let mut adj_bars = store
                .query_bars(
                    &SeriesKey::new(&sym_key, Interval::D1, Adjustment::Splits),
                    mode,
                    1_000,
                )
                .map(|p| p.bars)
                .unwrap_or_default();
            if let Ok(Some(dnse)) =
                bridge.load_dnse_ohlcv_series(&sym_key.ticker(), effective_as_of.as_deref())
                && !dnse.sumi_bars.is_empty()
            {
                if effective_as_of.is_some() {
                    let first_ts = dnse.sumi_bars.first().unwrap().timestamp;
                    let mut stitched: Vec<_> = adj_bars
                        .into_iter()
                        .filter(|b| b.timestamp < first_ts)
                        .collect();
                    stitched.extend(dnse.sumi_bars);
                    if let Some(cut) = cutoff_ms {
                        stitched.retain(|b| b.timestamp <= cut);
                    }
                    let start = stitched.len().saturating_sub(1_000);
                    adj_bars = stitched[start..].to_vec();
                } else if let Some(last_dnse) = dnse.sumi_bars.last()
                    && adj_bars
                        .last()
                        .is_none_or(|b| last_dnse.timestamp > b.timestamp)
                {
                    let last_local = adj_bars.last().map_or(i64::MIN, |b| b.timestamp);
                    adj_bars.extend(
                        dnse.sumi_bars
                            .into_iter()
                            .filter(|b| b.timestamp > last_local),
                    );
                    let start = adj_bars.len().saturating_sub(1_000);
                    if start > 0 {
                        adj_bars.drain(..start);
                    }
                }
            }

            if !adj_bars.is_empty() {
                let adj_candles: Vec<Candle> = adj_bars
                    .iter()
                    .map(|b| b.to_core_candle(Interval::D1))
                    .collect();
                let unadj_candles: Vec<Candle> = store
                    .query_bars(
                        &SeriesKey::new(&sym_key, Interval::D1, Adjustment::Unadjusted),
                        mode,
                        1_000,
                    )
                    .map(|p| {
                        p.bars
                            .iter()
                            .filter(|b| cutoff_ms.is_none_or(|cut| b.timestamp <= cut))
                            .map(|b| b.to_core_candle(Interval::D1))
                            .collect()
                    })
                    .unwrap_or_default();
                let vni_candles: Vec<Candle> = SymbolKey::new("HOSE", "VNINDEX")
                    .ok()
                    .and_then(|vk| {
                        store
                            .query_bars(
                                &SeriesKey::new(&vk, Interval::D1, Adjustment::Splits),
                                mode,
                                1_000,
                            )
                            .ok()
                    })
                    .map(|p| {
                        p.bars
                            .iter()
                            .filter(|b| cutoff_ms.is_none_or(|cut| b.timestamp <= cut))
                            .map(|b| b.to_core_candle(Interval::D1))
                            .collect()
                    })
                    .unwrap_or_default();

                let nb = compute_sumi_native_bb_v41_with_benchmark(
                    &adj_candles,
                    (!unadj_candles.is_empty()).then_some(unadj_candles.as_slice()),
                    (!vni_candles.is_empty()).then_some(vni_candles.as_slice()),
                    NATIVE_BB_V41_ALPHA_DEMAND,
                );
                let vn_tz = chrono::FixedOffset::east_opt(7 * 3_600);
                dto.native_bb_v41 = nb
                    .bars
                    .into_iter()
                    .map(|pt| {
                        let ts_ms = pt.timestamp.saturating_mul(1_000);
                        let date = vn_tz
                            .and_then(|tz| {
                                chrono::TimeZone::timestamp_millis_opt(&tz, ts_ms).single()
                            })
                            .map(|dt| dt.format("%Y-%m-%d").to_string())
                            .unwrap_or_else(|| sumi_data::format_ymd_utc(ts_ms));
                        NativeBbV41ChartPointDto {
                            date,
                            timestamp_ms: ts_ms,
                            has_unadjusted_bar: pt.has_unadjusted_bar,
                            tmc: pt.tmc,
                            tsc: pt.tsc,
                            tma20: pt.tma20,
                            tma50: pt.tma50,
                            bb_status: pt.bb_status.code().to_owned(),
                            em_03: pt.em_03,
                            em_05: pt.em_05,
                            z50_em_03: pt.z50_em_03,
                            z50_em_05: pt.z50_em_05,
                            z50_em_20: pt.z50_em_20,
                            dspi_v4: pt.dspi_v4,
                            mpicp_v4: pt.mpicp_v4,
                            rs20_vs_vnindex_pct: pt.rs20_vs_vnindex_pct,
                            supply_dryup_bull: pt.supply_dryup_bull,
                            stealth_accumulation: pt.stealth_accumulation,
                            t_plus_absorption: pt.t_plus_absorption,
                            retail_fomo_veto: pt.retail_fomo_veto,
                            signed_stars: pt.signed_stars,
                            tie_breaker_priority_score: pt.tie_breaker_priority_score,
                        }
                    })
                    .collect();
                if (!dto.is_provider_proprietary || dto.stock_bb.is_empty())
                    && !dto.native_bb_v41.is_empty()
                {
                    dto.source_provenance = "sumi_native_bb_v41".to_owned();
                }

                let cached_breadth = screener_cache.read().ok().and_then(|g| {
                    crate::commands::scanner::cached_pit_breadth_above_sma50_pct(&g, cutoff_ms)
                });
                dto.market_slot_gearbox =
                    Some(sumi_core::indicators::compute_causal_market_slot_gearbox(
                        (!vni_candles.is_empty()).then_some(vni_candles.as_slice()),
                        cached_breadth,
                    ));

                let up_sym = sym_key.symbol.to_ascii_uppercase();
                let is_deriv = up_sym.starts_with("VN30F")
                    || up_sym.ends_with("F1!")
                    || matches!(sym_key.exchange.as_str(), "BINANCE" | "OKX" | "BYBIT");
                if !is_deriv {
                    let venue_lim = match sym_key.exchange.as_str() {
                        "UPCOM" => 0.15,
                        "HNX" => 0.10,
                        _ => 0.07,
                    };
                    let mut qmv_real_overrides = std::collections::HashMap::new();
                    if dto.is_provider_proprietary && !dto.stock_bb.is_empty() {
                        for pt in &dto.stock_bb {
                            if cutoff_ms.is_none_or(|cut| pt.timestamp_ms <= cut) {
                                qmv_real_overrides.insert(
                                    sumi_core::indicators::utc_civil_day_any_ts(pt.timestamp_ms),
                                    sumi_core::indicators::QmvRealDayOverride {
                                        tmc: pt.tmc,
                                        tma20: pt.tma20,
                                        tma50: pt.tma50,
                                        dspi: pt.dspi,
                                        mpicp_all: pt.mpicp_all,
                                    },
                                );
                            }
                        }
                    }
                    dto.sumi_v4_signature = sumi_core::indicators::compute_sumi_v4_signature_series(
                        Some(sym_key.symbol.as_str()),
                        &adj_candles,
                        (!unadj_candles.is_empty()).then_some(unadj_candles.as_slice()),
                        (!vni_candles.is_empty()).then_some(vni_candles.as_slice()),
                        sumi_core::indicators::SumiV4PricePlane::SplitsVnd,
                        venue_lim,
                        (!qmv_real_overrides.is_empty()).then_some(&qmv_real_overrides),
                    );
                }
            }
        }
        Ok(dto)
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
            "Chế độ Luyện Mù đang ẩn danh tính mã — hãy bấm Lật Mở Đề trước khi xuất KT01 hoặc hỏi Yumeko AI."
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
                "Chế độ Luyện Mù đang ẩn danh tính mã — hãy bấm Lật Mở Đề trước khi xuất KT01 hoặc hỏi Yumeko AI."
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
    let want_dropzone = copy_to_yumeko_dropzone.unwrap_or(false);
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

        let pit_populated = store
            .has_pit_quarterly_fundamentals_at_least(50)
            .unwrap_or(false);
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

        let verdict = evaluate_kt01_gate_with_store_and_pit_context(
            Some(&store),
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
/// `<SUMI_DATA_DIR>/kt01_verdicts/<as_of>/<SYM>_<sha8>.json` (non-fatal if bars are sparse)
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

    // Export full KT01 verdict into Sumi's own `<SUMI_DATA_DIR>/kt01_verdicts/` directory (0 cross-app write)
    let verdict_receipt = yumeko_export_kt01_verdict(
        state.clone(),
        ticker.clone(),
        resolved_as_of.clone(),
        Some(false),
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
    let store = state.market_store.clone();
    tokio::task::spawn_blocking(move || {
        sumi_yumeko_bridge::evaluate_market_store_corporate_safety(
            &store,
            &ticker,
            eff_as_of.as_deref(),
        )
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
