use std::collections::{HashMap, HashSet};

use chrono::{TimeZone, Utc};
use serde::{Deserialize, Serialize};
use sumi_core::data::Timeframe;
use sumi_core::model::Candle;
use sumi_core::replay::{ReplayController, ReplaySpeed, ReplayStatus};
use sumi_data::{
    Adjustment, BarQueryMode, BarsRequest, Interval, OhlcvBar, SeriesKey, SqliteMarketStore,
    SymbolKey,
};
use tauri::State;

use crate::commands::broker::{
    BrokerStateSnapshot, build_broker_snapshot, rescale_replay_broker_on_blind_reveal,
    reset_replay_broker_at, reset_replay_broker_for_blind_drill, restore_replay_broker_from_json,
    snapshot_replay_broker_json,
};
use crate::commands::market::{
    VnBandLevels, compute_vn_band_from_bars, synthesize_fallback_symbol,
};
use crate::commands::workspace::evaluate_replay_bar_alerts;
use crate::error::{DesktopError, DesktopResult};
use crate::state::{
    AppState, BlindDrillMeta, ReplayRuntime, aggregate_monthly_causal, scale_and_shift_ohlcv_bars,
};
use crate::workspace_db::{PriceAlertRecord, SavedReplaySessionRecord};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplaySnapshotResponse {
    pub active: bool,
    pub status: ReplayStatus,
    pub ticker: String,
    pub interval: String,
    pub tracked_intervals: Vec<String>,
    pub cursor_index: usize,
    pub total_bars: usize,
    pub cutoff_timestamp_ms: Option<i64>,
    pub speed_multiplier: f64,
    /// Strict DEF-001 causal slice (`base_bars[..=cursor_index]`, zero future leakage!).
    pub visible_bars: Vec<OhlcvBar>,
    /// Newly revealed single bar on the base interval when stepping forward by +1.
    pub stepped_bar: Option<OhlcvBar>,
    /// Causally aggregated tail bars for EVERY tracked interval (`"1h"`, `"4h"`, `"1D"`, ...),
    /// enabling synchronized zero-lookahead multi-timeframe Bar Replay across panes (`BUG-040`).
    pub stepped_bars_by_interval: HashMap<String, OhlcvBar>,
    /// Exact bar at `cutoff_timestamp_ms` (drives Blind Mode Watchlist/Detail without future leaks, `BUG-041`).
    pub cutoff_bar: Option<OhlcvBar>,
    /// Previous bar close at cutoff (for computing historical replay change % in Blind Mode).
    pub prev_cutoff_close: Option<f64>,
    /// VN Ceiling / Reference / Floor bands computed strictly at `cutoff_timestamp_ms`.
    pub vn_band: Option<VnBandLevels>,
    /// Armed price alerts triggered during this replay step (`BUG-017`).
    pub triggered_alerts: Vec<PriceAlertRecord>,
    pub broker: Option<BrokerStateSnapshot>,
    /// Wave 5 True Blind Drill metadata (`real_ticker` & `cut_date` masked while `!revealed`).
    #[serde(default)]
    pub blind_drill: Option<BlindDrillMeta>,
}

fn display_ticker_for_runtime(rt: &ReplayRuntime) -> String {
    if let Some(ref bd) = rt.blind_drill
        && bd.enabled
        && !bd.revealed
    {
        return bd.alias_code.clone();
    }
    rt.ticker.clone()
}

fn masked_blind_drill(rt: &ReplayRuntime) -> Option<BlindDrillMeta> {
    rt.blind_drill.as_ref().map(BlindDrillMeta::masked_for_ui)
}

fn splitmix64_next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Synthetic fixed epoch (`2000-01-03T00:00:00Z`, Monday) used to strip historical calendar dates
/// from Blind Drill candles while preserving weekday & `1W` bucket alignment (`W6-03`).
const BLIND_EPOCH_START_MS: i64 = 946_857_600_000;
const WEEK_DURATION_MS: i64 = 7 * 86_400_000;

fn compute_blind_time_shift_ms(first_bar_timestamp_ms: i64) -> i64 {
    let raw_delta = first_bar_timestamp_ms.saturating_sub(BLIND_EPOCH_START_MS);
    (raw_delta / WEEK_DURATION_MS) * WEEK_DURATION_MS
}

/// Computes a strictly causal (`<= cut_idx`, zero future peek!) positive constant volume scale
/// normalizing the median of up to 20 positive bars ending at `cut_idx` to `100,000` units.
/// Because `volume_scale > 0` is constant across the series, all relative volume ratios
/// (`RVOL5`, `RVOL20`, `Native BB v4.1`, `VP60` bin weights, `VPA`) remain bit-exact invariant.
#[must_use]
pub(crate) fn compute_causal_blind_volume_scale(raw_bars: &[OhlcvBar], cut_idx: usize) -> f64 {
    if raw_bars.is_empty() {
        return 1.0;
    }
    let end = cut_idx.min(raw_bars.len() - 1);
    let start = end.saturating_sub(19);
    let mut pos_vols: Vec<f64> = raw_bars[start..=end]
        .iter()
        .map(|b| b.volume)
        .filter(|v| v.is_finite() && *v > 0.0)
        .collect();
    if pos_vols.is_empty() {
        return 1.0;
    }
    pos_vols.sort_by(f64::total_cmp);
    let mid = pos_vols.len() / 2;
    let median_vol = if pos_vols.len() % 2 == 1 {
        pos_vols[mid]
    } else {
        (pos_vols[mid - 1] + pos_vols[mid]) * 0.5
    };
    if median_vol > 0.0 {
        100_000.0 / median_vol.max(1.0)
    } else {
        1.0
    }
}

#[cfg(test)]
fn scale_ohlcv_bars(bars: &[OhlcvBar], scale: f64) -> Vec<OhlcvBar> {
    scale_and_shift_ohlcv_bars(bars, scale, 1.0, 0)
}

fn map_speed(mult: f64) -> ReplaySpeed {
    if mult >= 15.0 {
        ReplaySpeed::X20
    } else if mult >= 8.0 {
        ReplaySpeed::X10
    } else if mult >= 4.0 {
        ReplaySpeed::X5
    } else if mult >= 1.5 {
        ReplaySpeed::X2
    } else {
        ReplaySpeed::X1
    }
}

pub(crate) fn resolve_replay_cut_index(bars: &[OhlcvBar], cut_timestamp_ms: Option<i64>) -> usize {
    if bars.len() <= 1 {
        return 0;
    }
    let default_cut = bars.len().saturating_sub(60).max(5).min(bars.len() - 1);
    if let Some(ts_ms) = cut_timestamp_ms {
        let pos = bars.partition_point(|b| b.timestamp <= ts_ms);
        pos.saturating_sub(1).clamp(1, bars.len() - 1)
    } else {
        default_cut
    }
}

/// Computes the causal latest bar for every tracked timeframe when stepping `+1` (`< 0.3ms`).
fn compute_stepped_bars_by_interval(
    rt: &ReplayRuntime,
    store: &SqliteMarketStore,
) -> HashMap<String, OhlcvBar> {
    let mut out = HashMap::new();
    let cutoff_idx = rt
        .controller
        .base_cursor_index
        .min(rt.base_bars.len().saturating_sub(1));
    if let Some(base_bar) = rt.base_bars.get(cutoff_idx).copied() {
        out.insert(rt.interval.as_str().to_owned(), base_bar);
    }

    for &iv in &rt.tracked_intervals {
        if iv == rt.interval {
            continue;
        }
        if iv.duration_ms() > rt.interval.duration_ms() {
            // Fast tail window aggregation: take only the recent tail of base_candles needed
            // to cover at least 2 full buckets of `iv`, keeping single-step latency sub-millisecond!
            let bars_per_bucket =
                (iv.duration_ms() / rt.interval.duration_ms().max(1)).max(1) as usize;
            let tail_len = (bars_per_bucket.saturating_mul(3)).clamp(24, 1_000);
            let start = cutoff_idx.saturating_add(1).saturating_sub(tail_len);
            let tail_candles = &rt.base_candles[start..=cutoff_idx];

            let last_bar = match (rt.interval.to_core_timeframe(), iv.to_core_timeframe()) {
                (Some(base_tf), Some(target_tf)) if base_tf.can_aggregate_to(target_tf) => {
                    sumi_core::data::aggregate_ohlcv(tail_candles, base_tf, target_tf)
                        .ok()
                        .and_then(|cs| cs.last().map(OhlcvBar::from_core_candle))
                }
                _ if iv == Interval::MN1 => {
                    let tail_bars = &rt.base_bars[start..=cutoff_idx];
                    aggregate_monthly_causal(tail_bars).into_iter().last()
                }
                _ => rt.materialize_bars(iv, store).into_iter().last(),
            };
            if let Some(bar) = last_bar {
                out.insert(iv.as_str().to_owned(), bar);
            }
        } else if let Some(bar) = rt.materialize_bars(iv, store).into_iter().last() {
            out.insert(iv.as_str().to_owned(), bar);
        }
    }

    out
}

fn compute_replay_vn_band(
    state: &AppState,
    ticker: &str,
    rt_bars_up_to_cutoff: &[OhlcvBar],
    rt_interval: Interval,
) -> Option<VnBandLevels> {
    let sym = SymbolKey::parse(ticker).ok()?;
    let sym_info = state
        .market_store
        .get_symbol(&sym)
        .ok()
        .flatten()
        .map(|(s, _)| s)
        .unwrap_or_else(|| synthesize_fallback_symbol(&sym));
    if rt_interval == Interval::D1 {
        return compute_vn_band_from_bars(&sym_info, rt_bars_up_to_cutoff);
    }
    // For intraday replay, compute daily band from prior trading day's D1 close <= cutoff!
    if let Some(last) = rt_bars_up_to_cutoff.last() {
        let d1_series = SeriesKey::new(&sym, Interval::D1, Adjustment::Splits);
        if let Ok(d1) = state.market_store.query_bars(
            &d1_series,
            BarQueryMode::Forward {
                before_ms: last.timestamp.saturating_add(1),
            },
            3,
        ) && d1.bars.len() >= 2
        {
            return compute_vn_band_from_bars(&sym_info, &d1.bars);
        }
    }
    compute_vn_band_from_bars(&sym_info, rt_bars_up_to_cutoff)
}

const REPLAY_BASE_BAR_LIMIT: usize = 8_000;

#[tauri::command]
pub async fn replay_start(
    state: State<'_, AppState>,
    ticker: String,
    interval: String,
    cut_timestamp_ms: Option<i64>,
    active_intervals: Option<Vec<String>>,
) -> DesktopResult<ReplaySnapshotResponse> {
    replay_start_with_state(&state, ticker, interval, cut_timestamp_ms, active_intervals).await
}

pub async fn replay_start_with_state(
    state: &AppState,
    ticker: String,
    interval: String,
    cut_timestamp_ms: Option<i64>,
    active_intervals: Option<Vec<String>>,
) -> DesktopResult<ReplaySnapshotResponse> {
    let sym = SymbolKey::parse(&ticker)?;
    let requested_iv: Interval = interval.parse()?;
    let svc = state.active_market_service();

    // Collect all unique open pane intervals for this ticker so Multi-Timeframe Bar Replay
    // automatically drives from the finest timeframe (e.g. `1h` when observing `1h` + `4h`, `BUG-040`).
    let mut tracked_intervals: Vec<Interval> = vec![requested_iv];
    if let Some(ivs) = active_intervals {
        for raw in ivs {
            if let Ok(parsed) = raw.parse::<Interval>()
                && !tracked_intervals.contains(&parsed)
            {
                tracked_intervals.push(parsed);
            }
        }
    }
    tracked_intervals.sort_by_key(|iv| iv.duration_ms());

    // Pick the finest tracked interval that can provide >= 10 historical bars as causal base.
    let mut chosen_iv = requested_iv;
    let mut bars: Vec<OhlcvBar> = Vec::new();
    for &cand_iv in &tracked_intervals {
        let series = SeriesKey::new(&sym, cand_iv, Adjustment::Splits);
        let mut cand_bars = svc
            .get_bars_instant(&BarsRequest::init(series.clone(), REPLAY_BASE_BAR_LIMIT))
            .await
            .map(|p| p.bars)
            .unwrap_or_default();
        if cand_bars.len() < 10 {
            cand_bars = svc
                .get_bars(&BarsRequest::init(series, REPLAY_BASE_BAR_LIMIT))
                .await
                .map(|p| p.bars)
                .unwrap_or_default();
        }
        if cand_bars.len() >= 10 {
            chosen_iv = cand_iv;
            bars = cand_bars;
            break;
        }
    }

    if bars.len() < 10 {
        return Err(DesktopError::Validation(
            "Cần tối thiểu 10 cây nến để khởi động Bar Replay nhân quả".to_owned(),
        ));
    }

    let base_candles: Vec<Candle> = bars.iter().map(|b| b.to_core_candle(chosen_iv)).collect();
    let cut_idx = resolve_replay_cut_index(&bars, cut_timestamp_ms);

    let mut controller = ReplayController::new();
    controller.start_at_base_index(&base_candles, cut_idx);

    let visible_bars = bars[..=cut_idx].to_vec();
    let cutoff_bar = bars.get(cut_idx).copied();
    let prev_cutoff_close = cut_idx
        .checked_sub(1)
        .and_then(|i| bars.get(i))
        .map(|b| b.close);
    let cutoff_ms = cutoff_bar.map(|b| b.timestamp);
    let total_bars = bars.len();
    let status = controller.status;
    let vn_band = compute_replay_vn_band(state, &sym.ticker(), &visible_bars, chosen_iv);
    let tracked_strings: Vec<String> = tracked_intervals
        .iter()
        .map(|iv| iv.as_str().to_owned())
        .collect();

    {
        let mut rg = state.replay.lock().await;
        *rg = Some(ReplayRuntime {
            ticker: sym.ticker(),
            interval: chosen_iv,
            tracked_intervals,
            base_bars: bars.clone(),
            base_candles: base_candles.clone(),
            raw_base_bars: None,
            controller,
            speed_multiplier: 1.0,
            blind_drill: None,
            replay_fired_once_alert_ids: HashSet::new(),
            replay_last_fired_bar_idx: HashMap::new(),
        });
    }

    // Initialize isolated sandbox Replay Broker (NEVER touches or wipes live `paper_broker:*` in SQLite — `BUG-006`!).
    let broker_snapshot =
        reset_replay_broker_at(state, &sym.ticker(), chosen_iv, bars, base_candles, cut_idx)
            .await?;

    Ok(ReplaySnapshotResponse {
        active: true,
        status,
        ticker: sym.ticker(),
        interval: chosen_iv.as_str().to_owned(),
        tracked_intervals: tracked_strings,
        cursor_index: cut_idx,
        total_bars,
        cutoff_timestamp_ms: cutoff_ms,
        speed_multiplier: 1.0,
        visible_bars,
        stepped_bar: None,
        stepped_bars_by_interval: HashMap::new(),
        cutoff_bar,
        prev_cutoff_close,
        vn_band,
        triggered_alerts: Vec::new(),
        broker: Some(broker_snapshot),
        blind_drill: None,
    })
}

/// Wave 5: True Blind Replay Drill — picks a random historical symbol from `QMV60` (or local DB),
/// randomizes a historical cut date with >= 100 bars behind and >= 45 bars ahead, normalizes all
/// OHLC prices so the cut bar closes at `100.00`, and masks symbol identity until revealed!
#[tauri::command]
pub async fn replay_start_random_blind_drill(
    state: State<'_, AppState>,
    interval: Option<String>,
    seed: Option<u64>,
    theme: Option<String>,
) -> DesktopResult<ReplaySnapshotResponse> {
    let chosen_iv: Interval = interval
        .as_deref()
        .unwrap_or("1D")
        .parse()
        .unwrap_or(Interval::D1);
    let dojo_theme = theme
        .as_deref()
        .map(sumi_core::dojo::DojoScenarioTheme::from_slug)
        .unwrap_or_default();

    let store = state.market_store.clone();
    let mut rng_state = seed.unwrap_or_else(|| {
        Utc::now()
            .timestamp_nanos_opt()
            .map(|n| n as u64)
            .unwrap_or(0x554D_495F_5633_0005)
    });
    if rng_state == 0 {
        rng_state = 0x554D_495F_5633_0005;
    }

    let (real_ticker, raw_bars, themed_cut_opt) = tokio::task::spawn_blocking(
        move || -> DesktopResult<(String, Vec<OhlcvBar>, Option<usize>)> {
            let mut candidates: Vec<(String, Vec<OhlcvBar>)> = Vec::new();
            for sym_code in sumi_core::scanner::qmv_universe::QMV60_SYMBOLS {
                let full = match sym_code {
                    "IDC" | "MBS" | "PVS" | "SHS" => format!("HNX:{sym_code}"),
                    "BSR" | "DDV" | "STH" | "VGI" => format!("UPCOM:{sym_code}"),
                    _ => format!("HOSE:{sym_code}"),
                };
                if let Ok(key) = SymbolKey::parse(&full) {
                    let series = SeriesKey::new(&key, chosen_iv, Adjustment::Splits);
                    if let Ok(page) = store.query_bars(&series, BarQueryMode::Init, 2_500)
                        && page.bars.len() >= 180
                    {
                        candidates.push((key.ticker(), page.bars));
                    }
                }
            }
            if candidates.is_empty()
                && let Ok(syms) = store.search_local_symbols("", None, 120)
            {
                for sym in syms {
                    if let Ok(key) = SymbolKey::parse(&sym.ticker) {
                        let series = SeriesKey::new(&key, chosen_iv, Adjustment::Splits);
                        if let Ok(page) = store.query_bars(&series, BarQueryMode::Init, 2_500)
                            && page.bars.len() >= 150
                        {
                            candidates.push((key.ticker(), page.bars));
                        }
                    }
                }
            }
            if candidates.is_empty() {
                return Err(DesktopError::Validation(
                    "Cần tối thiểu 1 mã có >= 150 cây nến trong kho dữ liệu để luyện Blind Drill ngẫu nhiên".to_owned(),
                ));
            }
            if dojo_theme != sumi_core::dojo::DojoScenarioTheme::AllRandom {
                let start_pos = (splitmix64_next(&mut rng_state) as usize) % candidates.len();
                for offset in 0..candidates.len().min(20) {
                    let idx = (start_pos + offset) % candidates.len();
                    let cs: Vec<Candle> = candidates[idx]
                        .1
                        .iter()
                        .map(|b| b.to_core_candle(chosen_iv))
                        .collect();
                    let cuts = sumi_core::dojo::find_dojo_scenario_cuts(&cs, dojo_theme);
                    if !cuts.is_empty() {
                        let chosen_cut =
                            cuts[(splitmix64_next(&mut rng_state) as usize) % cuts.len()];
                        let picked = candidates.swap_remove(idx);
                        return Ok((picked.0, picked.1, Some(chosen_cut)));
                    }
                }
            }
            let pick_idx = (splitmix64_next(&mut rng_state) as usize) % candidates.len();
            let picked = candidates.swap_remove(pick_idx);
            Ok((picked.0, picked.1, None))
        },
    )
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))??;

    let min_cut = 100.min(raw_bars.len().saturating_sub(50));
    let max_cut = raw_bars.len().saturating_sub(45).max(min_cut + 1);
    let cut_span = max_cut.saturating_sub(min_cut).max(1);
    let cut_idx = themed_cut_opt
        .map(|c| c.clamp(min_cut, max_cut))
        .unwrap_or_else(|| min_cut + ((splitmix64_next(&mut rng_state) as usize) % cut_span));

    let raw_cut_bar = raw_bars[cut_idx];
    let price_scale = if raw_cut_bar.close.is_finite() && raw_cut_bar.close > 0.0 {
        100.0 / raw_cut_bar.close
    } else {
        1.0
    };
    let volume_scale = compute_causal_blind_volume_scale(&raw_bars, cut_idx);
    let time_shift_ms = compute_blind_time_shift_ms(raw_bars[0].timestamp);
    let scaled_bars =
        scale_and_shift_ohlcv_bars(&raw_bars, price_scale, volume_scale, time_shift_ms);
    let base_candles: Vec<Candle> = scaled_bars
        .iter()
        .map(|b| b.to_core_candle(chosen_iv))
        .collect();
    let alias_num = 1000 + (splitmix64_next(&mut rng_state) % 9000);
    let alias_code = format!("MÃ ẨN #{alias_num:04}");
    let cut_date = Utc
        .timestamp_millis_opt(raw_cut_bar.timestamp)
        .single()
        .map(|dt| dt.format("%Y-%m-%d").to_string())
        .unwrap_or_default();

    let drill_meta = BlindDrillMeta {
        enabled: true,
        alias_code: alias_code.clone(),
        price_scale,
        volume_scale,
        revealed: false,
        real_ticker: real_ticker.clone(),
        cut_date,
        time_shift_ms,
    };

    let mut controller = ReplayController::new();
    controller.start_at_base_index(&base_candles, cut_idx);

    let visible_bars = scaled_bars[..=cut_idx].to_vec();
    let cutoff_bar = scaled_bars.get(cut_idx).copied();
    let prev_cutoff_close = cut_idx
        .checked_sub(1)
        .and_then(|i| scaled_bars.get(i))
        .map(|b| b.close);
    let cutoff_ms = cutoff_bar.map(|b| b.timestamp);
    let total_bars = scaled_bars.len();
    let status = controller.status;

    let real_venue_enforce_t2 =
        crate::commands::broker::infer_venue_for_ticker(&real_ticker).is_vn_cash_equity();
    let _ = state.workspace.purge_ephemeral_blind_drawings();
    {
        let mut rg = state.replay.lock().await;
        *rg = Some(ReplayRuntime {
            ticker: real_ticker,
            interval: chosen_iv,
            tracked_intervals: vec![chosen_iv],
            base_bars: scaled_bars.clone(),
            base_candles: base_candles.clone(),
            raw_base_bars: Some(raw_bars),
            controller,
            speed_multiplier: 1.0,
            blind_drill: Some(drill_meta.clone()),
            replay_fired_once_alert_ids: HashSet::new(),
            replay_last_fired_bar_idx: HashMap::new(),
        });
    }

    let broker_snapshot = reset_replay_broker_for_blind_drill(
        &state,
        &alias_code,
        chosen_iv,
        scaled_bars,
        base_candles,
        cut_idx,
        real_venue_enforce_t2,
    )
    .await?;

    Ok(ReplaySnapshotResponse {
        active: true,
        status,
        ticker: alias_code,
        interval: chosen_iv.as_str().to_owned(),
        tracked_intervals: vec![chosen_iv.as_str().to_owned()],
        cursor_index: cut_idx,
        total_bars,
        cutoff_timestamp_ms: cutoff_ms,
        speed_multiplier: 1.0,
        visible_bars,
        stepped_bar: None,
        stepped_bars_by_interval: HashMap::new(),
        cutoff_bar,
        prev_cutoff_close,
        vn_band: None,
        triggered_alerts: Vec::new(),
        broker: Some(broker_snapshot),
        blind_drill: Some(drill_meta.masked_for_ui()),
    })
}

pub(crate) fn resolve_campaign_blind_drill_cut_index(
    raw_bars: &[OhlcvBar],
    ticker_label: &str,
    anchor_timestamp_ms: i64,
    step_back_one_bar: bool,
) -> DesktopResult<(usize, f64)> {
    if raw_bars.len() < 15 {
        return Err(DesktopError::Validation(format!(
            "Mã {} không đủ nến lịch sử (cần >= 15 nến) để mở Dojo Replay chiến dịch",
            ticker_label
        )));
    }
    let anchor_ms = if anchor_timestamp_ms.abs() < 100_000_000_000 {
        anchor_timestamp_ms.saturating_mul(1_000)
    } else {
        anchor_timestamp_ms
    };
    let anchor_day = anchor_ms.div_euclid(86_400_000);
    let raw_cut = if step_back_one_bar {
        // `anchor_ms` is `BUY_LO_1` morning execution -> select the last bar strictly before `anchor_day`
        let first_at_or_after =
            raw_bars.partition_point(|b| b.timestamp.div_euclid(86_400_000) < anchor_day);
        first_at_or_after.saturating_sub(1)
    } else {
        // `anchor_ms` is `signal_bar_ts` -> select the bar at or before `anchor_day` (zero look-ahead on gaps!)
        let first_after =
            raw_bars.partition_point(|b| b.timestamp.div_euclid(86_400_000) <= anchor_day);
        first_after.saturating_sub(1)
    };
    let max_cut = raw_bars.len().saturating_sub(2);
    let cut_idx = raw_cut.clamp(5.min(max_cut), max_cut);
    let raw_cut_bar = raw_bars[cut_idx];
    let price_scale = if raw_cut_bar.close.is_finite() && raw_cut_bar.close > 0.0 {
        100.0 / raw_cut_bar.close
    } else {
        1.0
    };
    Ok((cut_idx, price_scale))
}

/// Chặng 5A: 1-Click Campaign Dojo Replay — launches a True Blind Replay Drill anchored at the
/// EOD signal bar immediately preceding a historical campaign's `BUY_LO_1` execution (`step_back_one_bar = true`)
/// or directly on `signal_bar_ts` (`step_back_one_bar = false`), normalizing prices to `100.00`
/// and shifting timestamps so the user can spar causally against `CAND_Q / CAND_K` with 0% spoiler!
#[tauri::command]
pub async fn replay_start_campaign_blind_drill(
    state: State<'_, AppState>,
    ticker: String,
    interval: Option<String>,
    anchor_timestamp_ms: i64,
    step_back_one_bar: Option<bool>,
) -> DesktopResult<ReplaySnapshotResponse> {
    let sym = SymbolKey::parse(&ticker)?;
    let chosen_iv: Interval = interval
        .as_deref()
        .unwrap_or("1D")
        .parse()
        .unwrap_or(Interval::D1);
    let step_back = step_back_one_bar.unwrap_or(true);

    let store = state.market_store.clone();
    let sym_clone = sym.clone();
    let raw_bars = tokio::task::spawn_blocking(move || -> DesktopResult<Vec<OhlcvBar>> {
        let series = SeriesKey::new(&sym_clone, chosen_iv, Adjustment::Splits);
        let page = store
            .query_bars(&series, BarQueryMode::Init, 8_000)
            .map_err(|e| DesktopError::Internal(e.to_string()))?;
        if page.bars.len() < 15 {
            return Err(DesktopError::Validation(format!(
                "Mã {} không đủ nến lịch sử (cần >= 15 nến) để mở Dojo Replay chiến dịch",
                sym_clone.ticker()
            )));
        }
        Ok(page.bars)
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))??;

    let (cut_idx, price_scale) = resolve_campaign_blind_drill_cut_index(
        &raw_bars,
        &sym.ticker(),
        anchor_timestamp_ms,
        step_back,
    )?;
    let raw_cut_bar = raw_bars[cut_idx];
    let anchor_ms = if anchor_timestamp_ms.abs() < 100_000_000_000 {
        anchor_timestamp_ms.saturating_mul(1_000)
    } else {
        anchor_timestamp_ms
    };
    let volume_scale = compute_causal_blind_volume_scale(&raw_bars, cut_idx);
    let time_shift_ms = compute_blind_time_shift_ms(raw_bars[0].timestamp);
    let scaled_bars =
        scale_and_shift_ohlcv_bars(&raw_bars, price_scale, volume_scale, time_shift_ms);
    let base_candles: Vec<Candle> = scaled_bars
        .iter()
        .map(|b| b.to_core_candle(chosen_iv))
        .collect();

    let mut rng_state = Utc::now()
        .timestamp_nanos_opt()
        .map(|n| n as u64)
        .unwrap_or(0x554D_495F_5633_005A)
        ^ (anchor_ms as u64);
    if rng_state == 0 {
        rng_state = 0x554D_495F_5633_005A;
    }
    let alias_num = 1000 + (splitmix64_next(&mut rng_state) % 9000);
    let alias_code = format!("MÃ ẨN #{alias_num:04}");
    let real_ticker = sym.ticker();
    let cut_date = Utc
        .timestamp_millis_opt(raw_cut_bar.timestamp)
        .single()
        .map(|dt| dt.format("%Y-%m-%d").to_string())
        .unwrap_or_default();

    let drill_meta = BlindDrillMeta {
        enabled: true,
        alias_code: alias_code.clone(),
        price_scale,
        volume_scale,
        revealed: false,
        real_ticker: real_ticker.clone(),
        cut_date,
        time_shift_ms,
    };

    let mut controller = ReplayController::new();
    controller.start_at_base_index(&base_candles, cut_idx);

    let visible_bars = scaled_bars[..=cut_idx].to_vec();
    let cutoff_bar = scaled_bars.get(cut_idx).copied();
    let prev_cutoff_close = cut_idx
        .checked_sub(1)
        .and_then(|i| scaled_bars.get(i))
        .map(|b| b.close);
    let cutoff_ms = cutoff_bar.map(|b| b.timestamp);
    let total_bars = scaled_bars.len();
    let status = controller.status;
    let real_venue_enforce_t2 =
        crate::commands::broker::infer_venue_for_ticker(&real_ticker).is_vn_cash_equity();
    let _ = state.workspace.purge_ephemeral_blind_drawings();

    {
        let mut rg = state.replay.lock().await;
        *rg = Some(ReplayRuntime {
            ticker: real_ticker,
            interval: chosen_iv,
            tracked_intervals: vec![chosen_iv],
            base_bars: scaled_bars.clone(),
            base_candles: base_candles.clone(),
            raw_base_bars: Some(raw_bars),
            controller,
            speed_multiplier: 1.0,
            blind_drill: Some(drill_meta.clone()),
            replay_fired_once_alert_ids: HashSet::new(),
            replay_last_fired_bar_idx: HashMap::new(),
        });
    }

    let broker_snapshot = reset_replay_broker_for_blind_drill(
        &state,
        &alias_code,
        chosen_iv,
        scaled_bars,
        base_candles,
        cut_idx,
        real_venue_enforce_t2,
    )
    .await?;

    Ok(ReplaySnapshotResponse {
        active: true,
        status,
        ticker: alias_code,
        interval: chosen_iv.as_str().to_owned(),
        tracked_intervals: vec![chosen_iv.as_str().to_owned()],
        cursor_index: cut_idx,
        total_bars,
        cutoff_timestamp_ms: cutoff_ms,
        speed_multiplier: 1.0,
        visible_bars,
        stepped_bar: None,
        stepped_bars_by_interval: HashMap::new(),
        cutoff_bar,
        prev_cutoff_close,
        vn_band: None,
        triggered_alerts: Vec::new(),
        broker: Some(broker_snapshot),
        blind_drill: Some(drill_meta.masked_for_ui()),
    })
}

/// Reveals the hidden real ticker, restores unscaled real VND bars & timestamps, migrates all
/// user-drawn `MÃ ẨN #XXXX` chart drawings onto `real_ticker` (`[P1-11]`), and rescales the
/// isolated Replay Broker cleanly so Debrief & subsequent orders match real market prices (`W6-03`).
#[tauri::command]
pub async fn replay_reveal_blind_drill(
    state: State<'_, AppState>,
) -> DesktopResult<ReplaySnapshotResponse> {
    replay_reveal_blind_drill_inner(&state).await
}

pub(crate) async fn replay_reveal_blind_drill_inner(
    state: &AppState,
) -> DesktopResult<ReplaySnapshotResponse> {
    type BlindRevealRestore = (String, Interval, Vec<OhlcvBar>, Vec<Candle>, usize, f64);
    type BlindDrawingMigration = (String, String, f64, f64, i64);
    let (reveal_restore, drawing_migration): (
        Option<BlindRevealRestore>,
        Option<BlindDrawingMigration>,
    ) = {
        let mut rg = state.replay.lock().await;
        let rt = rg.as_mut().ok_or_else(|| {
            DesktopError::NotFound("Phiên Bar Replay chưa được khởi động".to_owned())
        })?;
        let mut restore = None;
        let mut draw_mig = None;
        if let Some(bd) = rt.blind_drill.as_mut() {
            let was_unrevealed = bd.enabled && !bd.revealed;
            bd.revealed = true;
            if was_unrevealed {
                draw_mig = Some((
                    bd.alias_code.clone(),
                    rt.ticker.clone(),
                    bd.price_scale,
                    bd.volume_scale,
                    bd.time_shift_ms,
                ));
                if let Some(raw_bars) = rt.raw_base_bars.take()
                    && !raw_bars.is_empty()
                {
                    let raw_candles: Vec<Candle> = raw_bars
                        .iter()
                        .map(|b| b.to_core_candle(rt.interval))
                        .collect();
                    let cursor_idx = rt
                        .controller
                        .base_cursor_index
                        .min(raw_bars.len().saturating_sub(1));
                    rt.base_bars = raw_bars.clone();
                    rt.base_candles = raw_candles.clone();
                    rt.controller
                        .jump_to_base_index(&rt.base_candles, cursor_idx);
                    restore = Some((
                        rt.ticker.clone(),
                        rt.interval,
                        raw_bars,
                        raw_candles,
                        cursor_idx,
                        bd.price_scale,
                    ));
                }
            }
        }
        (restore, draw_mig)
    };

    if let Some((blind_alias, real_ticker, price_scale, volume_scale, time_shift_ms)) =
        drawing_migration
    {
        let ws = state.workspace.clone();
        tokio::task::spawn_blocking(move || {
            ws.migrate_blind_drill_drawings_on_reveal(
                &blind_alias,
                &real_ticker,
                price_scale,
                volume_scale,
                time_shift_ms,
                "splits",
            )
        })
        .await
        .map_err(|e| DesktopError::Internal(e.to_string()))??;
    }

    let broker_snapshot =
        if let Some((real_ticker, iv, raw_bars, raw_candles, cursor_idx, scale)) = reveal_restore {
            Some(
                rescale_replay_broker_on_blind_reveal(
                    state,
                    &real_ticker,
                    iv,
                    raw_bars,
                    raw_candles,
                    cursor_idx,
                    scale,
                )
                .await?,
            )
        } else {
            None
        };

    let mut snap = replay_get_state_inner(state).await?;
    snap.broker = broker_snapshot;
    Ok(snap)
}

#[tauri::command]
pub async fn replay_step(
    state: State<'_, AppState>,
    delta: i32,
) -> DesktopResult<ReplaySnapshotResponse> {
    if delta == 0 {
        return replay_get_state(state).await;
    }

    let (
        ticker,
        display_ticker,
        iv,
        tracked_strings,
        status,
        prev_idx,
        new_idx,
        total_bars,
        speed_mult,
        visible_bars,
        stepped_bar,
        stepped_bars_by_interval,
        cutoff_bar,
        prev_cutoff_close,
        vn_band,
        base_bars_clone,
        base_candles,
        blind_drill_meta,
        fired_once_snapshot,
        last_fired_idx_snapshot,
    ) = {
        let mut rg = state.replay.lock().await;
        let rt = rg.as_mut().ok_or_else(|| {
            DesktopError::NotFound("Phiên Bar Replay chưa được khởi động".to_owned())
        })?;
        let tf = rt.interval.to_core_timeframe().unwrap_or(Timeframe::D1);
        let prev_idx = rt.controller.base_cursor_index;
        if delta > 0 {
            rt.controller
                .step_forward(&rt.base_candles, tf, delta as usize);
        } else {
            rt.controller
                .step_backward(&rt.base_candles, tf, delta.unsigned_abs() as usize);
        }
        let new_idx = rt
            .controller
            .base_cursor_index
            .min(rt.base_bars.len().saturating_sub(1));
        if new_idx < prev_idx {
            rt.replay_last_fired_bar_idx
                .retain(|_, &mut idx| idx <= new_idx);
        }
        let is_single_forward = delta == 1 && new_idx == prev_idx + 1;
        let stepped = if is_single_forward {
            rt.base_bars.get(new_idx).copied()
        } else {
            None
        };
        let stepped_map = if is_single_forward {
            compute_stepped_bars_by_interval(rt, &state.market_store)
        } else {
            HashMap::new()
        };
        let visible = if is_single_forward {
            Vec::new()
        } else {
            rt.base_bars[..=new_idx].to_vec()
        };
        let cutoff_bar = rt.base_bars.get(new_idx).copied();
        let prev_close = new_idx
            .checked_sub(1)
            .and_then(|i| rt.base_bars.get(i))
            .map(|b| b.close);
        let is_blind_masked = rt
            .blind_drill
            .as_ref()
            .is_some_and(|b| b.enabled && !b.revealed);
        let band = if is_blind_masked {
            None
        } else {
            compute_replay_vn_band(&state, &rt.ticker, &rt.base_bars[..=new_idx], rt.interval)
        };
        let tracked_strs: Vec<String> = rt
            .tracked_intervals
            .iter()
            .map(|i| i.as_str().to_owned())
            .collect();
        (
            rt.ticker.clone(),
            display_ticker_for_runtime(rt),
            rt.interval,
            tracked_strs,
            rt.controller.status,
            prev_idx,
            new_idx,
            rt.base_bars.len(),
            rt.speed_multiplier,
            visible,
            stepped,
            stepped_map,
            cutoff_bar,
            prev_close,
            band,
            rt.base_bars.clone(),
            rt.base_candles.clone(),
            masked_blind_drill(rt),
            rt.replay_fired_once_alert_ids.clone(),
            rt.replay_last_fired_bar_idx.clone(),
        )
    };

    // Deterministically advance or rewind isolated Replay Broker (live broker remains untouched!).
    let causal_alert_bars: Vec<OhlcvBar> = if new_idx > prev_idx {
        let start = new_idx.saturating_sub(260);
        base_bars_clone[start..=new_idx].to_vec()
    } else {
        Vec::new()
    };
    let broker_snapshot = {
        let mut broker = state.replay_broker.lock().await;
        broker.base_bars = base_bars_clone;
        broker.base_candles = base_candles.clone();
        broker.cursor_index = new_idx;
        if new_idx > prev_idx {
            broker
                .session
                .advance_through_bars(&base_candles, prev_idx + 1, new_idx);
        } else if new_idx < prev_idx {
            let start = broker.session.session_start_base_index.min(new_idx);
            broker.session.rewind_to(&base_candles, start, new_idx);
        }
        build_broker_snapshot(&state, &broker, true)?
    };

    // Evaluate armed Price + Drawing-Line + Indicator (`RSI`/`MACD`/`EMA`) alerts causally & READ-ONLY during Replay (`[P1-WS-01]`).
    // During an unrevealed Blind Drill, NEVER evaluate alerts belonging to `rt.ticker` — only `display_ticker` (`alias_code`, `W6-03`)!
    let _ = ticker;
    let triggered_alerts = if new_idx > prev_idx
        && let (Some(bar), Some(prev_c)) = (cutoff_bar, prev_cutoff_close)
    {
        let ws = state.workspace.clone();
        let t = display_ticker.clone();
        let iv_str = iv.as_str().to_owned();
        let mut fired_once = fired_once_snapshot;
        let mut last_fired_idx = last_fired_idx_snapshot;
        let (fired, next_fired_once, next_last_fired_idx) =
            tokio::task::spawn_blocking(move || {
                let hits = evaluate_replay_bar_alerts(
                    &ws,
                    &t,
                    prev_c,
                    &bar,
                    &causal_alert_bars,
                    Some(&iv_str),
                    new_idx,
                    &mut fired_once,
                    &mut last_fired_idx,
                );
                (hits, fired_once, last_fired_idx)
            })
            .await
            .unwrap_or_default();
        if !fired.is_empty() {
            let mut rg = state.replay.lock().await;
            if let Some(rt) = rg.as_mut() {
                rt.replay_fired_once_alert_ids.extend(next_fired_once);
                for (aid, bidx) in next_last_fired_idx {
                    rt.replay_last_fired_bar_idx
                        .entry(aid)
                        .and_modify(|cur| *cur = (*cur).max(bidx))
                        .or_insert(bidx);
                }
            }
        }
        fired
    } else {
        Vec::new()
    };

    Ok(ReplaySnapshotResponse {
        active: true,
        status,
        ticker: display_ticker,
        interval: iv.as_str().to_owned(),
        tracked_intervals: tracked_strings,
        cursor_index: new_idx,
        total_bars,
        cutoff_timestamp_ms: cutoff_bar.map(|b| b.timestamp),
        speed_multiplier: speed_mult,
        visible_bars,
        stepped_bar,
        stepped_bars_by_interval,
        cutoff_bar,
        prev_cutoff_close,
        vn_band,
        triggered_alerts,
        broker: Some(broker_snapshot),
        blind_drill: blind_drill_meta,
    })
}

#[tauri::command]
pub async fn replay_jump(
    state: State<'_, AppState>,
    target_timestamp_ms: i64,
) -> DesktopResult<ReplaySnapshotResponse> {
    let (
        display_ticker,
        iv,
        tracked_strings,
        status,
        new_idx,
        total_bars,
        speed_mult,
        visible_bars,
        cutoff_bar,
        prev_cutoff_close,
        vn_band,
        base_bars_clone,
        base_candles,
        blind_drill_meta,
    ) = {
        let mut rg = state.replay.lock().await;
        let rt = rg.as_mut().ok_or_else(|| {
            DesktopError::NotFound("Phiên Bar Replay chưa được khởi động".to_owned())
        })?;
        let pos = rt
            .base_bars
            .partition_point(|b| b.timestamp <= target_timestamp_ms);
        let target_idx = pos.saturating_sub(1).clamp(1, rt.base_bars.len() - 1);
        rt.controller
            .jump_to_base_index(&rt.base_candles, target_idx);
        let new_idx = rt
            .controller
            .base_cursor_index
            .min(rt.base_bars.len().saturating_sub(1));
        rt.replay_last_fired_bar_idx
            .retain(|_, &mut idx| idx <= new_idx);
        let vis = rt.base_bars[..=new_idx].to_vec();
        let cutoff_bar = rt.base_bars.get(new_idx).copied();
        let prev_close = new_idx
            .checked_sub(1)
            .and_then(|i| rt.base_bars.get(i))
            .map(|b| b.close);
        let is_blind_masked = rt
            .blind_drill
            .as_ref()
            .is_some_and(|b| b.enabled && !b.revealed);
        let band = if is_blind_masked {
            None
        } else {
            compute_replay_vn_band(&state, &rt.ticker, &vis, rt.interval)
        };
        let tracked_strs: Vec<String> = rt
            .tracked_intervals
            .iter()
            .map(|i| i.as_str().to_owned())
            .collect();
        (
            display_ticker_for_runtime(rt),
            rt.interval,
            tracked_strs,
            rt.controller.status,
            new_idx,
            rt.base_bars.len(),
            rt.speed_multiplier,
            vis,
            cutoff_bar,
            prev_close,
            band,
            rt.base_bars.clone(),
            rt.base_candles.clone(),
            masked_blind_drill(rt),
        )
    };

    let broker_snapshot = {
        let mut broker = state.replay_broker.lock().await;
        broker.base_bars = base_bars_clone;
        broker.base_candles = base_candles.clone();
        broker.cursor_index = new_idx;
        let start = broker.session.session_start_base_index.min(new_idx);
        broker.session.rewind_to(&base_candles, start, new_idx);
        build_broker_snapshot(&state, &broker, true)?
    };

    Ok(ReplaySnapshotResponse {
        active: true,
        status,
        ticker: display_ticker,
        interval: iv.as_str().to_owned(),
        tracked_intervals: tracked_strings,
        cursor_index: new_idx,
        total_bars,
        cutoff_timestamp_ms: cutoff_bar.map(|b| b.timestamp),
        speed_multiplier: speed_mult,
        visible_bars,
        stepped_bar: None,
        stepped_bars_by_interval: HashMap::new(),
        cutoff_bar,
        prev_cutoff_close,
        vn_band,
        triggered_alerts: Vec::new(),
        broker: Some(broker_snapshot),
        blind_drill: blind_drill_meta,
    })
}

#[tauri::command]
pub async fn replay_set_speed(
    state: State<'_, AppState>,
    speed_multiplier: f64,
) -> DesktopResult<f64> {
    // Allow full `0.5x..20.0x` range so `ReplaySpeed::X20` is reachable (`BUG-028`).
    let clamped = if speed_multiplier.is_finite() {
        speed_multiplier.clamp(0.5, 20.0)
    } else {
        1.0
    };
    let mut rg = state.replay.lock().await;
    if let Some(rt) = rg.as_mut() {
        rt.speed_multiplier = clamped;
        rt.controller.set_speed(map_speed(clamped));
    }
    Ok(clamped)
}

#[tauri::command]
pub async fn replay_stop(state: State<'_, AppState>) -> DesktopResult<()> {
    {
        let mut rg = state.replay.lock().await;
        *rg = None;
    }
    let ws = state.workspace.clone();
    let _ = tokio::task::spawn_blocking(move || ws.purge_ephemeral_blind_drawings()).await;
    Ok(())
}

#[tauri::command]
pub async fn replay_get_state(state: State<'_, AppState>) -> DesktopResult<ReplaySnapshotResponse> {
    replay_get_state_inner(&state).await
}

pub(crate) async fn replay_get_state_inner(
    state: &AppState,
) -> DesktopResult<ReplaySnapshotResponse> {
    let rg = state.replay.lock().await;
    let Some(rt) = rg.as_ref() else {
        return Ok(ReplaySnapshotResponse {
            active: false,
            status: ReplayStatus::Inactive,
            ticker: String::new(),
            interval: "1D".to_owned(),
            tracked_intervals: Vec::new(),
            cursor_index: 0,
            total_bars: 0,
            cutoff_timestamp_ms: None,
            speed_multiplier: 1.0,
            visible_bars: Vec::new(),
            stepped_bar: None,
            stepped_bars_by_interval: HashMap::new(),
            cutoff_bar: None,
            prev_cutoff_close: None,
            vn_band: None,
            triggered_alerts: Vec::new(),
            broker: None,
            blind_drill: None,
        });
    };
    let idx = rt
        .controller
        .base_cursor_index
        .min(rt.base_bars.len().saturating_sub(1));
    let cutoff_bar = rt.base_bars.get(idx).copied();
    let prev_close = idx
        .checked_sub(1)
        .and_then(|i| rt.base_bars.get(i))
        .map(|b| b.close);
    let visible = rt.base_bars[..=idx].to_vec();
    let is_blind_masked = rt
        .blind_drill
        .as_ref()
        .is_some_and(|b| b.enabled && !b.revealed);
    let band = if is_blind_masked {
        None
    } else {
        compute_replay_vn_band(state, &rt.ticker, &visible, rt.interval)
    };
    let tracked_strings = rt
        .tracked_intervals
        .iter()
        .map(|i| i.as_str().to_owned())
        .collect();
    Ok(ReplaySnapshotResponse {
        active: rt.controller.is_active(),
        status: rt.controller.status,
        ticker: display_ticker_for_runtime(rt),
        interval: rt.interval.as_str().to_owned(),
        tracked_intervals: tracked_strings,
        cursor_index: idx,
        total_bars: rt.base_bars.len(),
        cutoff_timestamp_ms: cutoff_bar.map(|b| b.timestamp),
        speed_multiplier: rt.speed_multiplier,
        visible_bars: visible,
        stepped_bar: None,
        stepped_bars_by_interval: HashMap::new(),
        cutoff_bar,
        prev_cutoff_close: prev_close,
        vn_band: band,
        triggered_alerts: Vec::new(),
        broker: None,
        blind_drill: masked_blind_drill(rt),
    })
}

// ─── Save / Resume Bar Replay Practice Sessions (v2.2) ───────────────────────

pub(crate) fn guard_save_replay_session_allowed(rt: &ReplayRuntime) -> DesktopResult<()> {
    if rt
        .blind_drill
        .as_ref()
        .is_some_and(|b| b.enabled && !b.revealed)
    {
        return Err(DesktopError::Validation(
            "Không thể lưu phiên khi đang ở chế độ Luyện Mù chưa lật mở mã — hãy bấm 'Lật Mở Đề' trước khi lưu."
                .to_owned(),
        ));
    }
    Ok(())
}

#[tauri::command]
pub async fn list_replay_sessions(
    state: State<'_, AppState>,
) -> DesktopResult<Vec<SavedReplaySessionRecord>> {
    let ws = state.workspace.clone();
    tokio::task::spawn_blocking(move || ws.list_replay_sessions())
        .await
        .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[tauri::command]
pub async fn save_replay_session(
    state: State<'_, AppState>,
    id: Option<String>,
    name: String,
    blind_mode: Option<bool>,
) -> DesktopResult<SavedReplaySessionRecord> {
    save_replay_session_with_state(&state, id, name, blind_mode).await
}

pub async fn save_replay_session_with_state(
    state: &AppState,
    id: Option<String>,
    name: String,
    blind_mode: Option<bool>,
) -> DesktopResult<SavedReplaySessionRecord> {
    let clean_name = name.trim();
    if clean_name.is_empty() {
        return Err(DesktopError::Validation(
            "Tên phiên Bar Replay không được để trống".to_owned(),
        ));
    }

    let (ticker, base_interval, tracked_intervals, cursor_timestamp_ms, speed_multiplier) = {
        let rg = state.replay.lock().await;
        let rt = rg.as_ref().ok_or_else(|| {
            DesktopError::Validation("Chưa có phiên Bar Replay đang hoạt động để lưu".to_owned())
        })?;
        guard_save_replay_session_allowed(rt)?;
        let idx = rt
            .controller
            .base_cursor_index
            .min(rt.base_bars.len().saturating_sub(1));
        let cursor_ts = rt
            .base_bars
            .get(idx)
            .map(|b| b.timestamp)
            .ok_or_else(|| DesktopError::Internal("Chuỗi nến Replay rỗng".to_owned()))?;
        let ivs: Vec<String> = rt
            .tracked_intervals
            .iter()
            .map(|iv| iv.as_str().to_owned())
            .collect();
        (
            rt.ticker.clone(),
            rt.interval.as_str().to_owned(),
            ivs,
            cursor_ts,
            rt.speed_multiplier,
        )
    };

    let broker_snapshot_json = snapshot_replay_broker_json(state).await;
    let now_ms = chrono::Utc::now().timestamp_millis();
    let rec = SavedReplaySessionRecord {
        id: id
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("replay_{now_ms}")),
        name: clean_name.to_owned(),
        ticker,
        base_interval,
        tracked_intervals,
        cursor_timestamp_ms,
        speed_multiplier,
        blind_mode: blind_mode.unwrap_or(true),
        broker_snapshot_json,
        updated_at_ms: now_ms,
    };

    let ws = state.workspace.clone();
    tokio::task::spawn_blocking(move || ws.save_replay_session(&rec))
        .await
        .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[tauri::command]
pub async fn resume_replay_session(
    state: State<'_, AppState>,
    id: String,
) -> DesktopResult<ReplaySnapshotResponse> {
    resume_replay_session_with_state(&state, id).await
}

pub async fn resume_replay_session_with_state(
    state: &AppState,
    id: String,
) -> DesktopResult<ReplaySnapshotResponse> {
    let ws = state.workspace.clone();
    let saved = tokio::task::spawn_blocking(move || ws.get_replay_session(&id))
        .await
        .map_err(|e| DesktopError::Internal(e.to_string()))??
        .ok_or_else(|| {
            DesktopError::NotFound("Không tìm thấy phiên Bar Replay đã lưu".to_owned())
        })?;

    let sym = SymbolKey::parse(&saved.ticker)?;
    let chosen_iv: Interval = saved.base_interval.parse()?;
    let svc = state.active_market_service();
    let series = SeriesKey::new(&sym, chosen_iv, Adjustment::Splits);
    let mut bars = svc
        .get_bars_instant(&BarsRequest::init(series.clone(), REPLAY_BASE_BAR_LIMIT))
        .await
        .map(|p| p.bars)
        .unwrap_or_default();
    if bars.len() < 10 {
        bars = svc
            .get_bars(&BarsRequest::init(series, REPLAY_BASE_BAR_LIMIT))
            .await
            .map(|p| p.bars)
            .unwrap_or_default();
    }
    if bars.len() < 10 {
        return Err(DesktopError::Validation(
            "Không đủ dữ liệu nến để khôi phục phiên Bar Replay".to_owned(),
        ));
    }

    let mut tracked_intervals: Vec<Interval> = vec![chosen_iv];
    for raw in &saved.tracked_intervals {
        if let Ok(parsed) = raw.parse::<Interval>()
            && !tracked_intervals.contains(&parsed)
        {
            tracked_intervals.push(parsed);
        }
    }
    tracked_intervals.sort_by_key(|iv| iv.duration_ms());

    let base_candles: Vec<Candle> = bars.iter().map(|b| b.to_core_candle(chosen_iv)).collect();
    let cut_idx = resolve_replay_cut_index(&bars, Some(saved.cursor_timestamp_ms));
    let mut controller = ReplayController::new();
    controller.start_at_base_index(&base_candles, cut_idx);
    let clamped_speed = saved.speed_multiplier.clamp(0.5, 20.0);
    controller.set_speed(map_speed(clamped_speed));

    let visible_bars = bars[..=cut_idx].to_vec();
    let cutoff_bar = bars.get(cut_idx).copied();
    let prev_cutoff_close = cut_idx
        .checked_sub(1)
        .and_then(|i| bars.get(i))
        .map(|b| b.close);
    let total_bars = bars.len();
    let status = controller.status;
    let vn_band = compute_replay_vn_band(state, &sym.ticker(), &visible_bars, chosen_iv);
    let tracked_strings: Vec<String> = tracked_intervals
        .iter()
        .map(|iv| iv.as_str().to_owned())
        .collect();

    {
        let mut rg = state.replay.lock().await;
        *rg = Some(ReplayRuntime {
            ticker: sym.ticker(),
            interval: chosen_iv,
            tracked_intervals,
            base_bars: bars.clone(),
            base_candles: base_candles.clone(),
            raw_base_bars: None,
            controller,
            speed_multiplier: clamped_speed,
            blind_drill: None,
            replay_fired_once_alert_ids: HashSet::new(),
            replay_last_fired_bar_idx: HashMap::new(),
        });
    }

    let broker_snapshot = restore_replay_broker_from_json(
        state,
        &sym.ticker(),
        chosen_iv,
        bars,
        base_candles,
        cut_idx,
        saved.broker_snapshot_json.as_ref(),
    )
    .await;

    Ok(ReplaySnapshotResponse {
        active: true,
        status,
        ticker: sym.ticker(),
        interval: chosen_iv.as_str().to_owned(),
        tracked_intervals: tracked_strings,
        cursor_index: cut_idx,
        total_bars,
        cutoff_timestamp_ms: cutoff_bar.map(|b| b.timestamp),
        speed_multiplier: clamped_speed,
        visible_bars,
        stepped_bar: None,
        stepped_bars_by_interval: HashMap::new(),
        cutoff_bar,
        prev_cutoff_close,
        vn_band,
        triggered_alerts: Vec::new(),
        broker: broker_snapshot,
        blind_drill: None,
    })
}

#[tauri::command]
pub async fn delete_replay_session(state: State<'_, AppState>, id: String) -> DesktopResult<()> {
    let ws = state.workspace.clone();
    tokio::task::spawn_blocking(move || ws.delete_replay_session(&id))
        .await
        .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_replay_cut_index_cuts_exact_bar_with_zero_future_leak() {
        let step = 86_400_000_i64;
        let base = 1_700_000_000_000_i64;
        let bars: Vec<OhlcvBar> = (0..200)
            .map(|i| OhlcvBar::new(base + i * step, 100.0, 105.0, 95.0, 102.0, 1_000.0))
            .collect();

        let exact = resolve_replay_cut_index(&bars, Some(base + 42 * step));
        assert_eq!(exact, 42);
        assert_eq!(bars[..=exact].len(), 43);

        let mid = resolve_replay_cut_index(&bars, Some(base + 42 * step + 12_000));
        assert_eq!(mid, 42);

        let early = resolve_replay_cut_index(&bars, Some(base - 10_000));
        assert_eq!(early, 1);

        let default_idx = resolve_replay_cut_index(&bars, None);
        assert_eq!(default_idx, 140);
    }

    #[test]
    fn multi_timeframe_causal_materialization_1h_to_4h_has_zero_future_leak() {
        let store = SqliteMarketStore::open_in_memory().unwrap();
        let start_ms = 1_700_006_400_000_i64; // aligned 00:00 UTC boundary
        let step_ms = 3_600_000_i64; // 1h
        // Create 12 hourly bars (3 full 4h buckets); bar 6 spikes to 999.0 in future!
        let base_bars: Vec<OhlcvBar> = (0..12)
            .map(|i| {
                let high = if i == 6 { 999.0 } else { 105.0 + i as f64 };
                OhlcvBar::new(
                    start_ms + i * step_ms,
                    100.0 + i as f64,
                    high,
                    95.0,
                    102.0 + i as f64,
                    100.0,
                )
            })
            .collect();
        let base_candles: Vec<Candle> = base_bars
            .iter()
            .map(|b| b.to_core_candle(Interval::H1))
            .collect();
        let mut ctrl = ReplayController::new();
        // Cut at bar index 5 (2nd hour inside the 2nd 4h bucket: bars 4 & 5 visible; bar 6's 999.0 is FUTURE!)
        ctrl.start_at_base_index(&base_candles, 5);

        let rt = ReplayRuntime {
            ticker: "BINANCE:BTCUSDT".to_owned(),
            interval: Interval::H1,
            tracked_intervals: vec![Interval::H1, Interval::H4],
            base_bars,
            base_candles,
            raw_base_bars: None,
            controller: ctrl,
            speed_multiplier: 1.0,
            blind_drill: None,
            replay_fired_once_alert_ids: HashSet::new(),
            replay_last_fired_bar_idx: HashMap::new(),
        };

        let h4 = rt.materialize_bars(Interval::H4, &store);
        assert_eq!(h4.len(), 2, "must emit 1 complete + 1 partial 4h bucket");
        assert!(
            h4[1].high < 200.0,
            "forming 4h candle MUST NOT leak future bar 6 high=999.0 (got {})",
            h4[1].high
        );
        assert!(
            (h4[1].volume - 200.0).abs() < 1e-9,
            "partial 4h bar must sum only bars 4..=5 volume"
        );
    }

    #[test]
    fn blind_drill_normalization_scales_cut_bar_to_100_and_masks_metadata() {
        let base = 1_700_000_000_000_i64;
        let bars = vec![
            OhlcvBar::new(base, 120_000.0, 125_000.0, 118_000.0, 122_000.0, 500_000.0),
            OhlcvBar::new(
                base + 86_400_000,
                122_000.0,
                130_000.0,
                121_000.0,
                125_000.0,
                600_000.0,
            ),
        ];
        let scale = 100.0 / bars[1].close;
        let scaled = scale_ohlcv_bars(&bars, scale);
        assert!((scaled[1].close - 100.0).abs() < 1e-6);
        assert!((scaled[0].close - 97.6).abs() < 1e-6);

        let meta = BlindDrillMeta {
            enabled: true,
            alias_code: "MÃ ẨN #4242".to_owned(),
            price_scale: scale,
            volume_scale: 0.2,
            revealed: false,
            real_ticker: "HOSE:FPT".to_owned(),
            cut_date: "2024-03-15".to_owned(),
            time_shift_ms: 604_800_000 * 100,
        };
        let masked = meta.masked_for_ui();
        assert_eq!(masked.alias_code, "MÃ ẨN #4242");
        assert_eq!(masked.volume_scale, 1.0);
        assert!(masked.real_ticker.is_empty());
        assert!(masked.cut_date.is_empty());
        assert_eq!(masked.time_shift_ms, 0);
    }

    #[test]
    fn wave6_blind_drill_scales_1w_and_1h_shifts_timestamps_suppresses_real_alerts_and_blocks_save()
    {
        let store = SqliteMarketStore::open_in_memory().unwrap();
        let sym = SymbolKey::new("HOSE", "FPT").unwrap();
        let d1_key = SeriesKey::new(&sym, Interval::D1, Adjustment::Splits);
        let w1_key = SeriesKey::new(&sym, Interval::W1, Adjustment::Splits);
        let h1_key = SeriesKey::new(&sym, Interval::H1, Adjustment::Splits);

        // Historical 2024 bars in real VND (~125,000 VND)
        let start_2024_ms = Utc
            .with_ymd_and_hms(2024, 1, 8, 0, 0, 0)
            .single()
            .unwrap()
            .timestamp_millis();
        // Seed older 1W bar in 2023 (prior to base_bars window)
        store
            .upsert_bars(
                &w1_key,
                &[OhlcvBar::new(
                    start_2024_ms - 14 * 86_400_000,
                    120_000.0,
                    126_000.0,
                    119_000.0,
                    125_000.0,
                    1_000_000.0,
                )],
                "test",
                Some(true),
            )
            .unwrap();
        // Seed 1D bars (20 sessions)
        let raw_d1: Vec<OhlcvBar> = (0..20_i64)
            .map(|i| {
                let ts = start_2024_ms + i * 86_400_000;
                OhlcvBar::new(ts, 124_000.0, 126_000.0, 123_000.0, 125_000.0, 500_000.0)
            })
            .collect();
        store
            .upsert_bars(&d1_key, &raw_d1, "test", Some(true))
            .unwrap();
        // Seed 1H bar inside the replay window AND 1 future 1H bar beyond cutoff
        let cut_idx = 10_usize;
        let cut_real_ts = raw_d1[cut_idx].timestamp;
        store
            .upsert_bars(
                &h1_key,
                &[
                    OhlcvBar::new(
                        cut_real_ts - 3_600_000,
                        124_500.0,
                        125_500.0,
                        124_000.0,
                        125_000.0,
                        80_000.0,
                    ),
                    OhlcvBar::new(
                        cut_real_ts + 2 * 86_400_000,
                        150_000.0,
                        155_000.0,
                        149_000.0,
                        152_000.0,
                        90_000.0,
                    ),
                ],
                "test",
                Some(true),
            )
            .unwrap();

        let price_scale = 100.0 / raw_d1[cut_idx].close; // 0.0008
        let volume_scale = compute_causal_blind_volume_scale(&raw_d1, cut_idx);
        let time_shift_ms = compute_blind_time_shift_ms(raw_d1[0].timestamp);
        let scaled_d1 =
            scale_and_shift_ohlcv_bars(&raw_d1, price_scale, volume_scale, time_shift_ms);
        assert!(
            scaled_d1[cut_idx].timestamp
                < Utc
                    .with_ymd_and_hms(2005, 1, 1, 0, 0, 0)
                    .single()
                    .unwrap()
                    .timestamp_millis(),
            "Blind Drill timestamps must be shifted away from 2024 history"
        );
        assert!((scaled_d1[cut_idx].close - 100.0).abs() < 1e-6);
        assert!((scaled_d1[cut_idx].volume - 100_000.0).abs() < 1.0);

        let base_candles: Vec<Candle> = scaled_d1
            .iter()
            .map(|b| b.to_core_candle(Interval::D1))
            .collect();
        let mut ctrl = ReplayController::new();
        ctrl.start_at_base_index(&base_candles, cut_idx);

        let rt = ReplayRuntime {
            ticker: "HOSE:FPT".to_owned(),
            interval: Interval::D1,
            tracked_intervals: vec![Interval::D1],
            base_bars: scaled_d1.clone(),
            base_candles,
            raw_base_bars: Some(raw_d1),
            controller: ctrl,
            speed_multiplier: 1.0,
            blind_drill: Some(BlindDrillMeta {
                enabled: true,
                alias_code: "MÃ ẨN #7777".to_owned(),
                price_scale,
                volume_scale,
                revealed: false,
                real_ticker: "HOSE:FPT".to_owned(),
                cut_date: "2024-01-18".to_owned(),
                time_shift_ms,
            }),
            replay_fired_once_alert_ids: HashSet::new(),
            replay_last_fired_bar_idx: HashMap::new(),
        };

        // 1. Save session MUST be blocked while unrevealed
        assert!(guard_save_replay_session_allowed(&rt).is_err());

        // 2. Coarser 1W materialization MUST scale prepended older bars to ~100.0 (never raw 125,000!)
        let w1_bars = rt.materialize_bars(Interval::W1, &store);
        assert!(w1_bars.len() >= 2);
        assert!(
            w1_bars.iter().all(|b| b.close > 80.0 && b.close < 120.0),
            "All 1W bars including prepended older history must be scaled to ~100.0, got: {:?}",
            w1_bars.iter().map(|b| b.close).collect::<Vec<_>>()
        );

        // 3. Finer 1H materialization MUST scale bars to ~100.0 AND cut future 1H bar strictly!
        let h1_bars = rt.materialize_bars(Interval::H1, &store);
        assert_eq!(h1_bars.len(), 1, "Future 1H bar must be cut strictly");
        assert!((h1_bars[0].close - 100.0).abs() < 1e-6);

        // 4. Armed alert on real ticker HOSE:FPT MUST NOT fire when evaluating with display_ticker ("MÃ ẨN #7777")
        let ws = crate::workspace_db::WorkspaceStore::open_in_memory().unwrap();
        ws.upsert_alert(&PriceAlertRecord {
            id: "al_real_fpt".to_owned(),
            ticker: "HOSE:FPT".to_owned(),
            alert_kind: "price".to_owned(),
            condition: "cross_below".to_owned(),
            target_price: 50_000.0,
            interval: Some("1D".to_owned()),
            params_json: None,
            sound_enabled: true,
            message: "SPOILER FPT".to_owned(),
            status: "armed".to_owned(),
            frequency: "once".to_owned(),
            cooldown_bars: 0,
            last_fired_bar_ts: None,
            created_at_ms: 0,
            triggered_at_ms: None,
            updated_at_ms: 0,
        })
        .unwrap();
        let mut fired_once = HashSet::new();
        let mut last_fired_idx = HashMap::new();
        let fired = evaluate_replay_bar_alerts(
            &ws,
            &display_ticker_for_runtime(&rt),
            99.0,
            &scaled_d1[cut_idx],
            &scaled_d1[..=cut_idx],
            Some("1D"),
            cut_idx,
            &mut fired_once,
            &mut last_fired_idx,
        );
        assert!(
            fired.is_empty(),
            "Real ticker alert must NEVER fire during unrevealed Blind Drill!"
        );
    }

    #[test]
    fn replay_bar_alerts_fire_in_memory_without_mutating_live_sqlite_armed_alerts() {
        let ws = crate::workspace_db::WorkspaceStore::open_in_memory().unwrap();
        let t0 = 1_700_000_000_000_i64;
        let step = 86_400_000_i64;

        // 1. Seed a real live `"once"` armed alert AND a `"once_per_bar_close"` cooldown alert on `HOSE:FPT`
        ws.upsert_alert(&PriceAlertRecord {
            id: "al_live_once_fpt".to_owned(),
            ticker: "HOSE:FPT".to_owned(),
            alert_kind: "price".to_owned(),
            condition: "cross_above".to_owned(),
            target_price: 105_000.0,
            interval: Some("1D".to_owned()),
            params_json: None,
            sound_enabled: true,
            message: "Breakout 105k".to_owned(),
            status: "armed".to_owned(),
            frequency: "once".to_owned(),
            cooldown_bars: 0,
            last_fired_bar_ts: None,
            created_at_ms: t0,
            triggered_at_ms: None,
            updated_at_ms: t0,
        })
        .unwrap();
        ws.upsert_alert(&PriceAlertRecord {
            id: "al_live_cooldown_fpt".to_owned(),
            ticker: "HOSE:FPT".to_owned(),
            alert_kind: "price".to_owned(),
            condition: "cross_above".to_owned(),
            target_price: 105_000.0,
            interval: Some("1D".to_owned()),
            params_json: None,
            sound_enabled: true,
            message: "Repeated 105k".to_owned(),
            status: "armed".to_owned(),
            frequency: "once_per_bar_close".to_owned(),
            cooldown_bars: 1,
            // Even if live alert fired in 2026 (`t0 + 500 * step`), historical 2023 replay (`t0 + 1..4 * step`) must work!
            last_fired_bar_ts: Some(t0 + 500 * step),
            created_at_ms: t0,
            triggered_at_ms: Some(t0 + 500 * step),
            updated_at_ms: t0 + 500 * step,
        })
        .unwrap();

        let b0 = OhlcvBar::new(t0, 102_000.0, 104_000.0, 101_000.0, 103_500.0, 1_000_000.0);
        let b1 = OhlcvBar::new(
            t0 + step,
            103_500.0,
            106_500.0,
            103_000.0,
            106_000.0,
            1_200_000.0,
        );
        let b2 = OhlcvBar::new(
            t0 + 2 * step,
            104_000.0,
            106_200.0,
            103_800.0,
            105_500.0,
            900_000.0,
        );
        let b3 = OhlcvBar::new(
            t0 + 3 * step,
            104_200.0,
            107_000.0,
            104_000.0,
            106_800.0,
            1_500_000.0,
        );

        let mut fired_once = HashSet::new();
        let mut last_fired_idx = HashMap::new();

        // Step 1 (`idx = 1`): crosses 105k -> BOTH `once` and `once_per_bar_close` fire in simulated toast output
        let hits_1 = evaluate_replay_bar_alerts(
            &ws,
            "HOSE:FPT",
            b0.close,
            &b1,
            &[b0, b1],
            Some("1D"),
            1,
            &mut fired_once,
            &mut last_fired_idx,
        );
        assert_eq!(hits_1.len(), 2);
        assert!(hits_1.iter().all(|a| a.status == "armed"));

        // Step 2 (`idx = 2`): prev_close=104k -> 105.5k crosses again, but:
        // - `al_live_once_fpt` is suppressed by `fired_once`
        // - `al_live_cooldown_fpt` (`cooldown_bars = 1`, `2 - 1 <= 1`) is suppressed by cooldown
        let hits_2 = evaluate_replay_bar_alerts(
            &ws,
            "HOSE:FPT",
            104_000.0,
            &b2,
            &[b0, b1, b2],
            Some("1D"),
            2,
            &mut fired_once,
            &mut last_fired_idx,
        );
        assert!(hits_2.is_empty());

        // Step 3 (`idx = 3`): `3 - 1 = 2 > 1` -> `al_live_cooldown_fpt` fires again, while `al_live_once_fpt` stays once-per-session
        let hits_3 = evaluate_replay_bar_alerts(
            &ws,
            "HOSE:FPT",
            104_200.0,
            &b3,
            &[b0, b1, b2, b3],
            Some("1D"),
            3,
            &mut fired_once,
            &mut last_fired_idx,
        );
        assert_eq!(hits_3.len(), 1);
        assert_eq!(hits_3[0].id, "al_live_cooldown_fpt");

        // CRITICAL PROOF (`[P1-WS-01]`): SQLite `WorkspaceStore` remains 100% untouched (`armed`, 0 trigger logs)!
        let persisted = ws.list_alerts().unwrap();
        let once_db = persisted
            .iter()
            .find(|a| a.id == "al_live_once_fpt")
            .expect("once alert present");
        assert_eq!(
            once_db.status, "armed",
            "Live SQLite `once` alert MUST stay `armed` after Bar Replay fires!"
        );
        assert_eq!(once_db.triggered_at_ms, None);
        assert_eq!(once_db.last_fired_bar_ts, None);
        assert!(
            ws.list_alert_trigger_logs(50).unwrap().is_empty(),
            "Bar Replay must write 0 rows to live `alert_trigger_logs`!"
        );
    }

    #[test]
    fn chang5a_campaign_blind_drill_cut_steps_back_before_buy_lo1_and_never_leaks_on_holiday_gap() {
        let step = 86_400_000_i64;
        let base = 1_704_067_200_000_i64; // 2024-01-01 UTC

        // 1. Short history (< 15 bars) rejects cleanly
        let short_bars: Vec<OhlcvBar> = (0..10)
            .map(|i| OhlcvBar::new(base + i * step, 50_000.0, 51_000.0, 49_500.0, 50_500.0, 1e5))
            .collect();
        assert!(
            resolve_campaign_blind_drill_cut_index(&short_bars, "HOSE:FPT", base + 6 * step, true)
                .is_err()
        );

        // 2. Build 30 daily bars with a 4-day holiday gap between index 14 (day 14) and index 15 (day 19)
        let bars: Vec<OhlcvBar> = (0..30)
            .map(|i| {
                let day_off = if i < 15 { i } else { i + 4 };
                let close = 40_000.0 + (i as f64) * 500.0;
                OhlcvBar::new(
                    base + day_off * step,
                    close * 0.99,
                    close * 1.01,
                    close * 0.98,
                    close,
                    250_000.0,
                )
            })
            .collect();

        // BUY_LO_1 on index 15 (day 19) with step_back = true -> lands on index 14 (day 14 EOD signal bar), scaled to 100.00!
        let (cut_step, scale_step) =
            resolve_campaign_blind_drill_cut_index(&bars, "HOSE:FPT", bars[15].timestamp, true)
                .unwrap();
        assert_eq!(cut_step, 14);
        assert!((bars[cut_step].close * scale_step - 100.0).abs() < 1e-9);

        // Direct signal bar in seconds (`< 100_000_000_000`) with step_back = false -> lands on index 14
        let sig_sec = bars[14].timestamp / 1_000;
        let (cut_sig, _) =
            resolve_campaign_blind_drill_cut_index(&bars, "HOSE:FPT", sig_sec, false).unwrap();
        assert_eq!(cut_sig, 14);

        // Holiday gap timestamp (day 16, between bar 14 and bar 15) with step_back = false -> MUST stay on bar 14 (zero future leak!)
        let holiday_ts = base + 16 * step;
        let (cut_gap, _) =
            resolve_campaign_blind_drill_cut_index(&bars, "HOSE:FPT", holiday_ts, false).unwrap();
        assert_eq!(cut_gap, 14);

        // Boundary clamps: index 0 clamps to >= 5, far future clamps to <= len - 2 (leaves >= 1 forward bar to step)
        let (cut_early, _) =
            resolve_campaign_blind_drill_cut_index(&bars, "HOSE:FPT", bars[0].timestamp, true)
                .unwrap();
        assert_eq!(cut_early, 5);
        let (cut_late, _) =
            resolve_campaign_blind_drill_cut_index(&bars, "HOSE:FPT", base + 999 * step, false)
                .unwrap();
        assert_eq!(cut_late, bars.len() - 2);
    }

    #[test]
    fn v432_blind_drill_normalizes_causal_volume_to_100k_preserves_rvol_and_ignores_future_bars() {
        let base_ms = 1_735_689_600_000_i64;
        // Bars `0..=19` (`<= cut_idx = 19`): HPG-sized huge volume around `35,000,000` (with bar 19 = `52,500,000` = `1.5x` RVOL)
        // Bars `20..=29` (`> cut_idx`): gigantic future volume `999,000,000` that MUST NEVER leak into `volume_scale`!
        let mut raw_bars = Vec::new();
        for i in 0..30_i64 {
            let vol = if i < 19 {
                35_000_000.0
            } else if i == 19 {
                52_500_000.0
            } else {
                999_000_000.0
            };
            raw_bars.push(OhlcvBar::new(
                base_ms + i * 86_400_000,
                27_000.0,
                27_500.0,
                26_800.0,
                27_200.0,
                vol,
            ));
        }
        let cut_idx = 19_usize;
        let vol_scale = compute_causal_blind_volume_scale(&raw_bars, cut_idx);
        // Median of 19 bars of 35M + 1 bar of 52.5M is 35M -> `vol_scale = 100_000 / 35_000_000`
        assert!((vol_scale - (100_000.0 / 35_000_000.0)).abs() < 1e-12);

        let price_scale = 100.0 / raw_bars[cut_idx].close;
        let scaled = scale_and_shift_ohlcv_bars(&raw_bars, price_scale, vol_scale, 0);
        assert!((scaled[0].volume - 100_000.0).abs() < 1.0);
        assert!((scaled[cut_idx].volume - 150_000.0).abs() < 1.0);

        // Relative volume ratio RVOL at `cut_idx` vs prior 19 bars must remain invariant (`1.50x`)
        let raw_rvol = raw_bars[cut_idx].volume
            / (raw_bars[0..cut_idx].iter().map(|b| b.volume).sum::<f64>() / 19.0);
        let scaled_rvol = scaled[cut_idx].volume
            / (scaled[0..cut_idx].iter().map(|b| b.volume).sum::<f64>() / 19.0);
        assert!((raw_rvol - scaled_rvol).abs() < 1e-6);

        // `masked_for_ui()` MUST hide `volume_scale` (`1.0`) while unrevealed and expose after reveal
        let mut meta = BlindDrillMeta {
            enabled: true,
            alias_code: "MÃ ẨN #8888".to_owned(),
            price_scale,
            volume_scale: vol_scale,
            revealed: false,
            real_ticker: "HOSE:HPG".to_owned(),
            cut_date: "2025-01-20".to_owned(),
            time_shift_ms: 123_456,
        };
        assert_eq!(meta.masked_for_ui().volume_scale, 1.0);
        meta.revealed = true;
        assert!((meta.masked_for_ui().volume_scale - vol_scale).abs() < 1e-12);
    }

    #[tokio::test]
    async fn replay_reveal_blind_drill_migrates_drawings_1_to_1_and_purges_blind_orphans() {
        use crate::workspace_db::SavedDrawingRecord;
        use serde_json::json;

        let dir = tempfile::tempdir().unwrap();
        let state = AppState::initialize(
            dir.path().join("mkt_reveal_draw.db"),
            dir.path().join("ws_reveal_draw.db"),
        )
        .unwrap();
        state.set_offline(true);

        let day_ms = 86_400_000_i64;
        let t0 = 1_685_318_400_000_i64; // 2023-05-29
        let raw_bars: Vec<OhlcvBar> = (0..15)
            .map(|i| {
                let close = 50_000.0 + (i as f64) * 101.0;
                OhlcvBar::new(
                    t0 + i * day_ms,
                    close - 200.0,
                    close + 300.0,
                    close - 300.0,
                    close,
                    400_000.0,
                )
            })
            .collect();
        let sym = SymbolKey::parse("HOSE:FPT").unwrap();
        state
            .market_store
            .upsert_bars(
                &SeriesKey::new(&sym, Interval::D1, Adjustment::Splits),
                &raw_bars,
                "test",
                Some(true),
            )
            .unwrap();

        let cut_idx = 8_usize; // close = 50_808.0
        let price_scale = 100.0 / raw_bars[cut_idx].close;
        let vol_scale = compute_causal_blind_volume_scale(&raw_bars, cut_idx);
        let time_shift_ms = compute_blind_time_shift_ms(raw_bars[0].timestamp);
        let scaled_bars =
            scale_and_shift_ohlcv_bars(&raw_bars, price_scale, vol_scale, time_shift_ms);
        let scaled_candles: Vec<Candle> = scaled_bars
            .iter()
            .map(|b| b.to_core_candle(Interval::D1))
            .collect();

        let mut ctrl = ReplayController::new();
        ctrl.start_at_base_index(&scaled_candles, cut_idx);
        *state.replay.lock().await = Some(ReplayRuntime {
            ticker: "HOSE:FPT".to_owned(),
            interval: Interval::D1,
            tracked_intervals: vec![Interval::D1],
            base_bars: scaled_bars.clone(),
            base_candles: scaled_candles.clone(),
            raw_base_bars: Some(raw_bars.clone()),
            controller: ctrl,
            speed_multiplier: 1.0,
            blind_drill: Some(BlindDrillMeta {
                enabled: true,
                alias_code: "MÃ ẨN #9304".to_owned(),
                price_scale,
                volume_scale: vol_scale,
                revealed: false,
                real_ticker: "HOSE:FPT".to_owned(),
                cut_date: "2023-06-06".to_owned(),
                time_shift_ms,
            }),
            replay_fired_once_alert_ids: HashSet::new(),
            replay_last_fired_bar_idx: HashMap::new(),
        });
        reset_replay_broker_for_blind_drill(
            &state,
            "MÃ ẨN #9304",
            Interval::D1,
            scaled_bars.clone(),
            scaled_candles,
            cut_idx,
            true,
        )
        .await
        .unwrap();

        // User draws trendline connecting bar 3 close -> bar 8 (`cut_idx`) close on `MÃ ẨN #9304`
        let masked_p3 = raw_bars[3].close * price_scale;
        let masked_p8 = raw_bars[cut_idx].close * price_scale;
        state
            .workspace
            .upsert_drawing(SavedDrawingRecord {
                id: "overlay_1".to_owned(),
                ticker: "MÃ ẨN #9304".to_owned(),
                name: "straightLine".to_owned(),
                pane_id: "candle_pane".to_owned(),
                group_id: "user_drawings".to_owned(),
                points: json!([
                    { "timestamp": scaled_bars[3].timestamp, "dataIndex": 3, "value": masked_p3 },
                    { "timestamp": scaled_bars[cut_idx].timestamp, "dataIndex": cut_idx, "value": masked_p8 }
                ]),
                styles: None,
                extend_data: None,
                lock: false,
                visible: true,
                mode: "weak_magnet".to_owned(),
                updated_at_ms: 1_000,
            })
            .unwrap();

        let snap = replay_reveal_blind_drill_inner(&state).await.unwrap();
        assert_eq!(snap.ticker, "HOSE:FPT");
        assert!(snap.blind_drill.as_ref().unwrap().revealed);

        // Orphan `MÃ ẨN #9304` rows must be 0, tombstones 0, and `HOSE:FPT` must hold the exact 1:1 unmasked trendline!
        assert!(
            state
                .workspace
                .list_drawings("MÃ ẨN #9304")
                .unwrap()
                .is_empty()
        );
        assert!(
            !state
                .workspace
                .list_tombstones()
                .unwrap()
                .iter()
                .any(|t| t.entity_key.contains("MÃ ẨN"))
        );
        let fpt_drawings = state.workspace.list_drawings("HOSE:FPT").unwrap();
        assert_eq!(fpt_drawings.len(), 1);
        let line = &fpt_drawings[0];
        assert_eq!(
            line.points[0]["timestamp"].as_i64(),
            Some(raw_bars[3].timestamp)
        );
        assert_eq!(
            line.points[1]["timestamp"].as_i64(),
            Some(raw_bars[cut_idx].timestamp)
        );
        assert!((line.points[0]["value"].as_f64().unwrap() - raw_bars[3].close).abs() < 1e-6);
        assert!((line.points[1]["value"].as_f64().unwrap() - raw_bars[cut_idx].close).abs() < 1e-6);
        assert_eq!(
            line.extend_data.as_ref().unwrap()["drawnAdjustment"].as_str(),
            Some("splits")
        );
    }

    #[tokio::test]
    async fn new_p1_replay_01_resume_replay_session_preserves_open_200cp_position_on_4700_bar_symbol()
     {
        use crate::commands::broker::{SubmitPaperOrderInput, broker_submit_order_inner};

        let dir = tempfile::tempdir().unwrap();
        let mkt_path = dir.path().join("mkt_replay_4700.db");
        let ws_path = dir.path().join("ws_replay_4700.db");

        let day_ms = 86_400_000_i64;
        let now_ms = chrono::Utc::now().timestamp_millis();
        let t0 = now_ms - 4_700 * day_ms; // Ends today so offline MarketCacheService triggers 0 network gap-fill!
        let bars: Vec<OhlcvBar> = (0..4_700_i64)
            .map(|i| {
                let close = 20_000.0 + (i as f64) * 20.0;
                OhlcvBar::new(
                    t0 + i * day_ms,
                    close - 150.0,
                    close + 300.0,
                    close - 250.0,
                    close,
                    1_200_000.0,
                )
            })
            .collect();
        let sym = SymbolKey::parse("HOSE:FPT").unwrap();
        // Pre-seed `mkt_path` BEFORE `AppState::initialize` so `maybe_auto_seed_cafef` does not inject extra bars
        {
            let pre_store = sumi_data::SqliteMarketStore::open(&mkt_path).unwrap();
            pre_store
                .upsert_bars(
                    &SeriesKey::new(&sym, Interval::D1, Adjustment::Splits),
                    &bars,
                    "test",
                    Some(true),
                )
                .unwrap();
        }

        let state = AppState::initialize_isolated_for_test(mkt_path, ws_path).unwrap();
        state.set_offline(true);

        let cut_idx = 4_056_usize;
        let cut_ts_ms = bars[cut_idx].timestamp;
        let started = replay_start_with_state(
            &state,
            "HOSE:FPT".to_owned(),
            "1D".to_owned(),
            Some(cut_ts_ms),
            None,
        )
        .await
        .unwrap();
        assert_eq!(started.total_bars, 4_700);
        assert_eq!(started.cursor_index, cut_idx);
        assert_eq!(started.cutoff_timestamp_ms, Some(cut_ts_ms));

        let after_buy = broker_submit_order_inner(
            &state,
            SubmitPaperOrderInput {
                ticker: "HOSE:FPT".to_owned(),
                interval: "1D".to_owned(),
                side: "BUY".to_owned(),
                vn_order_type: "MP".to_owned(),
                quantity: 200.0,
                price: None,
                stop_loss: None,
                take_profit: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(
            after_buy.open_position.as_ref().map(|p| p.quantity),
            Some(200.0)
        );

        let saved = save_replay_session_with_state(
            &state,
            Some("fpt_2024_06_05".to_owned()),
            "Phiên FPT > 4,000 nến".to_owned(),
            Some(false),
        )
        .await
        .unwrap();

        // Wipe in-memory replay & replay_broker state to simulate app restart before resuming
        *state.replay.lock().await = None;
        *state.replay_broker.lock().await = crate::state::PaperBrokerRuntime::default();

        let resumed = resume_replay_session_with_state(&state, saved.id)
            .await
            .unwrap();
        assert_eq!(resumed.total_bars, 4_700);
        assert_eq!(resumed.cursor_index, cut_idx);
        assert_eq!(resumed.cutoff_timestamp_ms, Some(cut_ts_ms));
        let pos = resumed
            .broker
            .as_ref()
            .and_then(|b| b.open_position.as_ref())
            .expect("open 200 CP position at bar 4,056 must survive resume_replay_session");
        assert_eq!(pos.quantity, 200.0);
    }
}
