//! KT01 Technical Confirmation Gate Evaluator & Bidirectional Evidence Exporter
//! (`Sumi -> Yumeko Step 6: stock_confirmation_gate` & `agy acp`).
//!
//! Computes deterministic MTF (`1W / 1D / 1H`) technical structure, QMV Blackbox / Proxy
//! confirmation, AFC probability cone alignment, VND/kVND normalized `Entry / SL / TP1 / TP2`,
//! builds a SHA-256 pinned `KT01GateVerdictV1` + `TechnicalEvidenceBundleV1` (`advisory_only = true`),
//! and exports `.json` + `.md` artifacts safely to `~/.local/share/sumi/kt01_verdicts/<as_of>/`
//! (one-way isolated write: Sumi writes ONLY under `<SUMI_DATA_DIR>/kt01_verdicts/`; zero cross-writes to Yumeko!).

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use chrono::{FixedOffset, NaiveDate, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::Digest;
use sumi_core::backtest::PitFundamentalObs;
use sumi_core::data::{Timeframe, aggregate_ohlcv};
use sumi_core::fox_dna::{
    evaluate_live_u3_technical_gate_with_u7, evaluate_live_u6_pit_bctc_gate_with_context,
    infer_live_equity_money_tier,
};
use sumi_core::indicators::{
    compute_qmv_blackbox_v2, compute_qmv_smart_money_cycle, compute_recalibrated_bb_v3,
};
use sumi_core::model::Candle;
use sumi_core::scanner::{
    ConfluenceWeightProfile, MarketExposureCeiling, MarketRegime, PrecomputedCatalogMatrix,
    QmvMoneyTier, SIGNAL_CATALOG, SignalOutputType, evaluate_symbol_scan, is_qmv_screener_signal,
    lookup_qmv_profile,
};
use sumi_data::{OhlcvBar, PitQuarterlyFundamentalRecord, sumi_data_dir};

use crate::contract::{
    Basis, BridgeError, BridgeResult, CandleBarV1, CandleSeriesV1, HistoricalMode,
    IndicatorColumnV1, IndicatorFrameV1, KT01GateVerdictV1, Kt01AfcSummary, Kt01ExecutionLevels,
    Kt01GateVerdict, Kt01PitFundamentalSummary, Kt01U3GateSummary, MtfAlignmentSummary,
    QuantityUnit, SUMI_CONTRACT_VERSION_V1, SUMI_KT01_VERDICT_VERSION_V1, Scale,
    TechnicalEvidenceBundleV1, TimeframeV1, canonical_sha256_value, is_index_or_futures_symbol,
    normalize_sumi_vnd_to_kvnd, strip_exchange_prefix,
};
use crate::reader::TopDownSymbolContextDto;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportedVerdictReceipt {
    pub verdict: KT01GateVerdictV1,
    pub json_path: String,
    pub markdown_path: String,
    pub yumeko_dropzone_path: Option<String>,
    pub markdown_summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportedVerdictListItem {
    pub verdict_id: String,
    pub symbol: String,
    pub as_of: String,
    pub verdict: Kt01GateVerdict,
    pub confidence_score: f64,
    pub flow_provenance: String,
    pub json_path: String,
    pub markdown_path: String,
    pub generated_at_utc: String,
}

/// Converts a `YYYY-MM-DD` `as_of` date to Vietnam (`UTC+7`) end-of-day cutoff in epoch milliseconds
/// (`23:59:59.999+07:00` = `16:59:59.999Z`), cleanly including all `1D` (`00:00Z`) and `1H` VN intraday
/// sessions on `as_of` while excluding every bar of `as_of + 1` (`W6-04`).
#[must_use]
pub fn vn_as_of_end_of_day_ms(as_of: &str) -> Option<i64> {
    let d = NaiveDate::parse_from_str(as_of.trim(), "%Y-%m-%d").ok()?;
    let vn_tz = FixedOffset::east_opt(7 * 3_600)?;
    let local_end = d.and_hms_milli_opt(23, 59, 59, 999)?;
    vn_tz
        .from_local_datetime(&local_end)
        .single()
        .map(|dt| dt.timestamp_millis())
}

/// Evaluates the deterministic `KT01` confirmation gate from `1D` OHLCV bars (plus optional `1H`
/// bars, optional AFC summary, and upstream Yumeko Top-Down context).
pub fn evaluate_kt01_gate(
    ticker: &str,
    daily_bars: &[OhlcvBar],
    hourly_bars: Option<&[OhlcvBar]>,
    afc: Option<Kt01AfcSummary>,
    topdown: Option<&TopDownSymbolContextDto>,
    as_of_override: Option<&str>,
) -> BridgeResult<KT01GateVerdictV1> {
    evaluate_kt01_gate_with_pit_context(
        ticker,
        daily_bars,
        hourly_bars,
        afc,
        topdown,
        as_of_override,
        None,
        None,
        None,
    )
}

/// Evaluates `KT01` with `CAND_K` single-brain parity (`Chặng 3B`): incorporates causal `PIT BCTC`
/// (`U6 QualityAndAntiDilutionVeto`, IAS-33 dilution, TTM EPS/ROE YoY) and `U3` relative-strength /
/// anti-SMA50-chase checks vs `HOSE:VNINDEX` while preserving strict read-only Yumeko boundaries.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub fn evaluate_kt01_gate_with_pit_context(
    ticker: &str,
    daily_bars: &[OhlcvBar],
    hourly_bars: Option<&[OhlcvBar]>,
    afc: Option<Kt01AfcSummary>,
    topdown: Option<&TopDownSymbolContextDto>,
    as_of_override: Option<&str>,
    pit_records: Option<&[PitQuarterlyFundamentalRecord]>,
    vnindex_bars: Option<&[OhlcvBar]>,
    unadjusted_close_vnd: Option<f64>,
) -> BridgeResult<KT01GateVerdictV1> {
    evaluate_kt01_gate_with_macro_and_pit_context(
        ticker,
        daily_bars,
        hourly_bars,
        afc,
        topdown,
        as_of_override,
        pit_records,
        vnindex_bars,
        unadjusted_close_vnd,
        None,
        None,
        None,
        None,
    )
}

/// Evaluates `KT01` with full `CAND_Q` (`v3.3.1`) single-brain parity (`U3 + U6 + U7 + BBS20 88%`):
/// incorporates causal `PIT BCTC` (`> 280d` evasion veto + IAS-33 dilution + TTM EPS/ROE YoY),
/// `9-Ball` macro ceiling, `BBS20` saturation (`>= 88%`), and `U7` narrow `Index-Breadth Divergence`.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub fn evaluate_kt01_gate_with_macro_and_pit_context(
    ticker: &str,
    daily_bars: &[OhlcvBar],
    hourly_bars: Option<&[OhlcvBar]>,
    afc: Option<Kt01AfcSummary>,
    topdown: Option<&TopDownSymbolContextDto>,
    as_of_override: Option<&str>,
    pit_records: Option<&[PitQuarterlyFundamentalRecord]>,
    vnindex_bars: Option<&[OhlcvBar]>,
    unadjusted_close_vnd: Option<f64>,
    macro_ceiling: Option<MarketExposureCeiling>,
    vni_uptrend: Option<bool>,
    bbs20_pct: Option<f64>,
    index_breadth_divergence: Option<bool>,
) -> BridgeResult<KT01GateVerdictV1> {
    evaluate_kt01_gate_with_store_and_pit_context(
        None,
        ticker,
        daily_bars,
        hourly_bars,
        afc,
        topdown,
        as_of_override,
        pit_records,
        vnindex_bars,
        unadjusted_close_vnd,
        macro_ceiling,
        vni_uptrend,
        bbs20_pct,
        index_breadth_divergence,
    )
}

/// Evaluates `KT01` backed by [`sumi_data::PitUniverseTierCache`] (`< 0.05 ms` causal PIT tier &
/// persisted ICB sector resolution, eliminating static 2026 `lookup_qmv_profile` leakage — `Upg-5b`).
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub fn evaluate_kt01_gate_with_store_and_pit_context(
    market_store: Option<&sumi_data::SqliteMarketStore>,
    ticker: &str,
    daily_bars: &[OhlcvBar],
    hourly_bars: Option<&[OhlcvBar]>,
    afc: Option<Kt01AfcSummary>,
    topdown: Option<&TopDownSymbolContextDto>,
    as_of_override: Option<&str>,
    pit_records: Option<&[PitQuarterlyFundamentalRecord]>,
    vnindex_bars: Option<&[OhlcvBar]>,
    unadjusted_close_vnd: Option<f64>,
    macro_ceiling: Option<MarketExposureCeiling>,
    vni_uptrend: Option<bool>,
    bbs20_pct: Option<f64>,
    index_breadth_divergence: Option<bool>,
) -> BridgeResult<KT01GateVerdictV1> {
    if daily_bars.len() < 20 {
        return Err(BridgeError::Contract(format!(
            "Không đủ nến 1D để đánh giá KT01 cho {ticker} (có {}, cần >= 20)",
            daily_bars.len()
        )));
    }

    let sym = strip_exchange_prefix(ticker);
    let exchange = ticker
        .split_once(':')
        .map_or("HOSE", |(ex, _)| ex)
        .to_ascii_uppercase();

    // Filter daily & hourly bars strictly <= end-of-day Vietnam (UTC+7) `as_of` (Point-in-Time guard, `W6-04`)!
    let cutoff_ms = as_of_override.and_then(vn_as_of_end_of_day_ms);
    let pit_daily: Vec<OhlcvBar> = match cutoff_ms {
        Some(cut) => daily_bars
            .iter()
            .copied()
            .filter(|b| b.timestamp <= cut)
            .collect(),
        None => daily_bars.to_vec(),
    };
    if pit_daily.len() < 20 {
        return Err(BridgeError::Contract(format!(
            "Không đủ nến 1D trước ngày chốt as_of cho {ticker} (còn {} nến)",
            pit_daily.len()
        )));
    }

    let candles_d1: Vec<Candle> = pit_daily
        .iter()
        .map(|b| b.to_core_candle(sumi_data::Interval::D1))
        .collect();
    let last_idx = candles_d1.len() - 1;
    let last_bar = &pit_daily[last_idx];
    let last_date = Utc
        .timestamp_millis_opt(last_bar.timestamp)
        .single()
        .map(|dt| dt.date_naive())
        .unwrap_or_else(|| Utc::now().date_naive());
    let as_of_str = as_of_override
        .filter(|s| NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").is_ok())
        .map_or_else(|| last_date.format("%Y-%m-%d").to_string(), str::to_owned);

    // 1. Daily Structure & 123-Signal Matrix
    let scan_d1 = evaluate_symbol_scan(
        &ticker.to_ascii_uppercase(),
        &sym,
        &exchange,
        Timeframe::D1,
        &candles_d1,
        None,
        5,
    );
    let matrix_d1 = PrecomputedCatalogMatrix::compute(&candles_d1);
    let profile = ConfluenceWeightProfile::Balanced;
    let health_d1 = matrix_d1
        .health_score_at(last_idx, profile)
        .ok()
        .filter(|v| v.is_finite());
    let daily_regime = scan_d1.as_ref().map_or(MarketRegime::Neutral, |r| r.regime);

    let mut active_signals = Vec::new();
    for (idx, entry) in SIGNAL_CATALOG.iter().enumerate().rev() {
        if !is_qmv_screener_signal(entry.id) || entry.output_type != SignalOutputType::Bool {
            continue;
        }
        if let Some(pt) = matrix_d1.point_at_with_profile(idx, last_idx, profile)
            && pt.quality.is_valid()
            && pt.bool_value == Some(true)
        {
            active_signals.push(entry.label_vi.to_owned());
            if active_signals.len() >= 8 {
                break;
            }
        }
    }

    // 2. Weekly MTF Structure (causally rolled up from 1D)
    let weekly_trend = aggregate_ohlcv(&candles_d1, Timeframe::D1, Timeframe::W1)
        .ok()
        .and_then(|w_bars| {
            if w_bars.len() < 12 {
                return None;
            }
            let last_w = w_bars.last()?.close;
            let sma10: f64 = w_bars[w_bars.len() - 10..]
                .iter()
                .map(|c| c.close)
                .sum::<f64>()
                / 10.0;
            let sma20: Option<f64> = (w_bars.len() >= 20).then(|| {
                w_bars[w_bars.len() - 20..]
                    .iter()
                    .map(|c| c.close)
                    .sum::<f64>()
                    / 20.0
            });
            Some(match sma20 {
                Some(m20) if last_w > sma10 && sma10 >= m20 => {
                    "Tăng (1W > MA10W >= MA20W)".to_owned()
                }
                Some(m20) if last_w < sma10 && sma10 < m20 => {
                    "Giảm (1W < MA10W < MA20W)".to_owned()
                }
                _ if last_w >= sma10 => "Tích lũy / Hồi phục (1W >= MA10W)".to_owned(),
                _ => "Điều chỉnh (1W < MA10W)".to_owned(),
            })
        })
        .unwrap_or_else(|| "Chưa đủ dữ liệu 1W".to_owned());

    // 3. Hourly Timing (optional 1H bars — strictly filtered <= VN `as_of` cutoff, `W6-04`)
    let hourly_timing = hourly_bars.and_then(|raw_h| {
        let h_bars: Vec<OhlcvBar> = match cutoff_ms {
            Some(cut) => raw_h
                .iter()
                .copied()
                .filter(|b| b.timestamp <= cut)
                .collect(),
            None => raw_h.to_vec(),
        };
        if h_bars.len() < 20 {
            return None;
        }
        let last_h = h_bars.last()?.close;
        let ema20: f64 = h_bars[h_bars.len() - 20..]
            .iter()
            .map(|b| b.close)
            .sum::<f64>()
            / 20.0;
        Some(if last_h >= ema20 {
            "1H tích cực (Giá >= MA20H)".to_owned()
        } else {
            "1H đang điều chỉnh (< MA20H)".to_owned()
        })
    });

    // Moving Averages & ATR(14) for execution levels
    let ma20 = sma_tail(&candles_d1, 20);
    let ma50 = sma_tail(&candles_d1, 50);
    let ma200 = sma_tail(&candles_d1, 200);
    let atr14 = compute_atr14(&candles_d1).unwrap_or(last_bar.close * 0.025);
    let rsi_14 = scan_d1.as_ref().and_then(|r| r.rsi_14);
    let rvol_20 = scan_d1.as_ref().and_then(|r| r.rvol_20);

    // 4. Execution Levels (`SL / TP1 / TP2`) — prefer QMV real levels when available (strictly `content_date <= as_of_str` per BUG-YMK-023!), fallback to ATR/Swing structure
    let qmv_bb = topdown
        .and_then(|t| t.hp01_blackbox.as_ref())
        .filter(|b| b.content_date.is_empty() || b.content_date.as_str() <= as_of_str.as_str());
    let swing_low_20 = candles_d1[candles_d1.len().saturating_sub(20)..]
        .iter()
        .map(|c| c.low)
        .fold(f64::INFINITY, f64::min);
    let last_close = last_bar.close;

    let (sl_vnd, tp1_vnd, tp2_vnd, levels_source) = if let Some(bb) = qmv_bb
        && let Some(q_sl) = bb.stop_loss_vnd.filter(|v| *v > 0.0 && *v < last_close)
    {
        let q_tp1 = bb
            .target_price_1_vnd
            .filter(|v| *v > last_close)
            .unwrap_or(last_close + (last_close - q_sl) * 2.0);
        let q_tp2 = bb
            .target_price_2_vnd
            .filter(|v| *v > q_tp1)
            .unwrap_or(last_close + (last_close - q_sl) * 3.0);
        (q_sl, q_tp1, q_tp2, "qmv_real_blackbox".to_owned())
    } else {
        let structural_sl = (swing_low_20 * 0.992)
            .max(last_close - 2.2 * atr14)
            .min(last_close * 0.95);
        let risk = (last_close - structural_sl).max(last_close * 0.02);
        (
            structural_sl,
            last_close + risk * 2.0,
            last_close + risk * 3.2,
            "sumi_atr_structure".to_owned(),
        )
    };

    let risk_pct = ((last_close - sl_vnd) / last_close.max(1e-9)) * 100.0;
    let reward_tp1_pct = ((tp1_vnd - last_close) / last_close.max(1e-9)) * 100.0;
    let rr_ratio_tp1 = if risk_pct > 1e-6 {
        reward_tp1_pct / risk_pct
    } else {
        0.0
    };

    let entry_zone_low = (last_close - 0.5 * atr14).max(sl_vnd * 1.01);
    let entry_zone_high = last_close + 0.25 * atr14;

    // 5. Deterministic KT01 Gate Verdict & Confidence Scoring
    let mut score: f64 = 50.0;
    match daily_regime {
        MarketRegime::Uptrend => score += 16.0,
        MarketRegime::Recovery | MarketRegime::Pullback => score += 10.0,
        MarketRegime::SidewaysSqueeze => score += 4.0,
        MarketRegime::Downtrend => score -= 22.0,
        MarketRegime::Neutral | MarketRegime::InsufficientHistory => {}
    }
    if weekly_trend.starts_with("Tăng") {
        score += 10.0;
    } else if weekly_trend.starts_with("Giảm") {
        score -= 12.0;
    }
    if let Some(h) = health_d1 {
        score += (h * 0.25).clamp(-15.0, 18.0);
    }
    let recal_v3_series = compute_recalibrated_bb_v3(&candles_d1, None);
    let recal_last = recal_v3_series.points.get(last_idx);
    if let Some(bb) = qmv_bb {
        if bb.money_in_today || bb.money_in_2_sessions || bb.reversal_up_t_plus {
            score += 12.0;
        }
        if bb.dspi.is_some_and(|d| d >= 75.0) {
            score -= 8.0; // Overheated DSPI saturation caution
        }
        if recal_last.is_some_and(|r| r.recal_hybrid_pullback_v3) {
            score += 6.0;
        }
    } else if let Some(r3) = recal_last {
        if r3.recal_hybrid_pullback_v3 {
            score += 10.0;
        } else if r3.recal_bb20_v3 >= 55.0 && r3.recal_dspi_v3 >= 0.12 {
            score += 6.0;
        } else if r3.recal_bb20_v3 <= 44.0 && r3.recal_dspi_v3 <= -0.15 {
            score -= 8.0;
        }
    }
    if let Some(ref afc_s) = afc {
        if afc_s.win_rate_pct >= 55.0 && afc_s.expected_p50_pct > 0.0 {
            score += 8.0;
        } else if afc_s.win_rate_pct < 42.0 {
            score -= 8.0;
        }
    }

    // 5B. Chặng 3B Single-Brain `CAND_K` Parity: Causal `PIT BCTC` (`U6`) & `RS / Anti-Chase` (`U3`)
    let is_idx_or_fut = is_index_or_futures_symbol(&sym);
    let mut dt3_speculative_blocked = false;
    let (pit_fundamental_u6, u3_technical_gate) = if is_idx_or_fut {
        (None, None)
    } else {
        let tier_cache = sumi_data::PitUniverseTierCache::global();
        let last_ts_sec = last_bar.timestamp.div_euclid(1_000);
        let kt01_cut_sec = as_of_override.map(|_| last_ts_sec);
        let (cached_pit_tier, _) = tier_cache.resolve_pit_tier_fast(
            market_store,
            &sym,
            kt01_cut_sec,
            unadjusted_close_vnd,
            lookup_qmv_profile(&sym).map(|p| p.money_tier),
        );
        let money_tier =
            infer_live_equity_money_tier(Some(cached_pit_tier), &candles_d1, unadjusted_close_vnd);
        if money_tier == QmvMoneyTier::Dt3 {
            dt3_speculative_blocked = true;
        }
        let (sector_group, _) = tier_cache.resolve_symbol_sector(market_store, &sym, None);

        let listed_span_sec = candles_d1
            .first()
            .zip(candles_d1.last())
            .map(|(f, l)| l.timestamp.saturating_sub(f.timestamp));

        let u6_opt = pit_records.and_then(|recs| {
            let obs: Vec<PitFundamentalObs> = recs
                .iter()
                .map(|r| PitFundamentalObs {
                    fiscal_year: r.fiscal_year,
                    fiscal_quarter: r.fiscal_quarter,
                    public_visible_ts: r.public_visible_ts_ms.div_euclid(1_000),
                    eps_ttm: r.eps_ttm,
                    eps_yoy_pct: r.eps_yoy_pct,
                    roe_pct: r.roe_pct,
                    net_profit_yoy_pct: r.net_profit_yoy_pct,
                    dilution_pct: r.dilution_pct,
                })
                .collect();
            let ev = evaluate_live_u6_pit_bctc_gate_with_context(
                &obs,
                last_bar.timestamp.div_euclid(1_000),
                money_tier,
                sector_group,
                true,
                listed_span_sec,
            );
            if !ev.has_pit_bctc && ev.u6_passed {
                return None;
            }
            if !ev.u6_passed {
                score -= 26.0;
            } else if ev.roe_pct.unwrap_or(0.0) >= 15.0
                && ev.eps_yoy_pct.unwrap_or(0.0) >= 15.0
                && ev.dilution_pct.unwrap_or(0.0) < 8.0
            {
                score += 6.0;
            }
            Some(Kt01PitFundamentalSummary {
                has_pit_bctc: ev.has_pit_bctc,
                quarter_label: ev.quarter_label,
                eps_ttm: ev.eps_ttm,
                eps_yoy_pct: ev.eps_yoy_pct,
                roe_pct: ev.roe_pct,
                net_profit_yoy_pct: ev.net_profit_yoy_pct,
                dilution_pct: ev.dilution_pct,
                u6_passed: ev.u6_passed,
                u6_veto_reason_vi: ev.u6_veto_reason_vi,
                rationale_tag_vi: ev.rationale_tag_vi,
            })
        });

        let u3_opt = if candles_d1.len() >= 55 && vnindex_bars.is_some() {
            let pit_vni_candles: Option<Vec<Candle>> = vnindex_bars.map(|v_raw| {
                v_raw
                    .iter()
                    .filter(|b| cutoff_ms.is_none_or(|cut| b.timestamp <= cut))
                    .map(|b| b.to_core_candle(sumi_data::Interval::D1))
                    .collect()
            });
            let eff_vni_up = vni_uptrend.or_else(|| {
                let pv = pit_vni_candles.as_deref()?;
                let m50 = sma_tail(pv, 50)?;
                Some(pv.last()?.close >= m50)
            });
            let bb_v2 = compute_qmv_blackbox_v2(&candles_d1, 1.15);
            let stars = bb_v2.bars.last().map_or(3, |b| b.stars);
            let cyc = compute_qmv_smart_money_cycle(&candles_d1);
            let cyc_node = cyc.last().map_or(
                sumi_core::indicators::QmvCycleNode::Node1BreakoutStageD,
                |c| c.node,
            );
            let ev_u3 = evaluate_live_u3_technical_gate_with_u7(
                &candles_d1,
                pit_vni_candles.as_deref(),
                money_tier,
                macro_ceiling,
                eff_vni_up,
                bbs20_pct,
                index_breadth_divergence,
                cyc_node,
                stars,
            );
            if !ev_u3.u3_passed {
                if ev_u3.ext_sma50_pct.unwrap_or(0.0) >= 12.0 {
                    score -= 8.0;
                } else {
                    score -= 10.0;
                }
            }
            Some(Kt01U3GateSummary {
                money_tier: money_tier.code().to_owned(),
                rs20_vs_vnindex_pct: ev_u3.rs20_vs_vnindex_pct,
                rs60_vs_vnindex_pct: ev_u3.rs60_vs_vnindex_pct,
                ext_sma50_pct: ev_u3.ext_sma50_pct,
                dd_from_120d_high_pct: ev_u3.dd_from_120d_high_pct,
                is_high_tight_flag_leader: ev_u3.is_high_tight_flag_leader,
                u3_passed: ev_u3.u3_passed,
                u3_veto_reason_vi: ev_u3.u3_veto_reason_vi,
            })
        } else {
            None
        };

        (u6_opt, u3_opt)
    };

    let confidence_score = score.clamp(5.0, 98.0);

    let macro_cash_zero_blocked = macro_ceiling == Some(MarketExposureCeiling::CashZero);
    let overbought = !macro_cash_zero_blocked
        && (rsi_14.is_some_and(|r| r >= 72.0)
            || qmv_bb.and_then(|b| b.dspi).is_some_and(|d| d >= 78.0)
            || u3_technical_gate
                .as_ref()
                .is_some_and(|u3| !u3.u3_passed && u3.ext_sma50_pct.unwrap_or(0.0) >= 12.0));
    let u6_hard_reject = pit_fundamental_u6.as_ref().is_some_and(|u6| !u6.u6_passed);
    let u3_rs_failed = dt3_speculative_blocked
        || macro_cash_zero_blocked
        || u3_technical_gate
            .as_ref()
            .is_some_and(|u3| !u3.u3_passed && u3.ext_sma50_pct.unwrap_or(0.0) < 12.0);
    let verdict =
        if u6_hard_reject || daily_regime == MarketRegime::Downtrend || confidence_score < 42.0 {
            Kt01GateVerdict::Reject
        } else if overbought && confidence_score >= 50.0 {
            Kt01GateVerdict::WaitPullback
        } else if u3_rs_failed {
            Kt01GateVerdict::Watch
        } else if confidence_score >= 66.0 && rr_ratio_tp1 >= 1.5 {
            Kt01GateVerdict::Pass
        } else {
            Kt01GateVerdict::Watch
        };

    let flow_provenance =
        topdown.map_or_else(|| "local_proxy".to_owned(), |t| t.flow_provenance.clone());
    let mut caveats = topdown.map_or_else(Vec::new, |t| t.gaps.clone());
    caveats.push("advisory_only: Kết quả KT01 chỉ mang tính bằng chứng nghiên cứu định lượng, không phải lệnh đặt tự động.".to_owned());
    if dt3_speculative_blocked && u3_technical_gate.is_none() {
        caveats.push(
            "Cổng U3 Phân Tầng: Cổ phiếu thuộc nhóm DT3 / Thị giá < 10,000 VND / Thanh khoản mỏng — không cấp xác nhận PASS tự động.".to_owned(),
        );
    }
    if let Some(ref u6) = pit_fundamental_u6
        && let Some(ref reason) = u6.u6_veto_reason_vi
    {
        caveats.push(reason.clone());
    }
    if let Some(ref u3) = u3_technical_gate
        && let Some(ref reason) = u3.u3_veto_reason_vi
    {
        caveats.push(reason.clone());
    }
    if let Some(h) = topdown.and_then(|t| t.dm01_real_holding.as_ref()) {
        if h.sleeve_style.is_some() || h.bctc_game_basket.is_some() {
            let sl_lbl = h.sleeve_style.as_deref().unwrap_or("trading");
            let bk_sfx = h
                .bctc_game_basket
                .as_deref()
                .map(|b| format!(" · {b}"))
                .unwrap_or_default();
            caveats.push(format!(
                "[Khẩu quyết #4]: Vị thế thuộc rổ {sl_lbl}{bk_sfx} — giữ đúng kỷ luật rổ (không biến lướt sóng T+ thành gồng lỗ dài hạn)."
            ));
        }
        if let Some(locked) = h.locked_t2_qty.filter(|&q| q > 0.0) {
            let sellable = h.sellable_qty.unwrap_or((h.quantity - locked).max(0.0));
            caveats.push(format!(
                "Cảnh báo VSD T+2.5: Đang kẹt {locked:.0} CP chưa về (khả dụng {sellable:.0}/{:.0} CP) — cân nhắc rào chắn Short VN30F1M tạm thời (30%–50% quy mô kẹt T+) nếu thị trường/cổ phiếu gãy hỗ trợ và đóng ngay chiều T+2.",
                h.quantity
            ));
        }
    }

    let mut invalidation_triggers = vec![format!(
        "Đóng cửa ngày thủng mốc cắt lỗ {:.0} VND ({:.2} kVND)",
        sl_vnd,
        normalize_sumi_vnd_to_kvnd(sl_vnd, &sym)
    )];
    if let Some(m20) = ma20
        && last_close >= m20
    {
        invalidation_triggers.push(format!(
            "Đóng cửa mất MA20 ({:.0} VND) kèm khối lượng lớn (>= 1.3x MA20)",
            m20
        ));
    }
    if let Some(ref u6) = pit_fundamental_u6
        && let Some(ref reason) = u6.u6_veto_reason_vi
    {
        invalidation_triggers.insert(0, reason.clone());
    }

    // Build wire-identical `TechnicalEvidenceBundleV1` (`yumeko_sumi_contract_v1`)
    let mut evidence_bundle =
        build_technical_evidence_bundle(&sym, &pit_daily, last_date, qmv_bb, &caveats)?;
    if let Some(ref u6) = pit_fundamental_u6
        && let Ok(val) = serde_json::to_value(u6)
    {
        evidence_bundle
            .raw_qmv_signals
            .insert("pit_bctc_u6".to_owned(), val);
    }
    if let Some(ref u3) = u3_technical_gate
        && let Ok(val) = serde_json::to_value(u3)
    {
        evidence_bundle
            .raw_qmv_signals
            .insert("u3_rs_gate".to_owned(), val);
    }
    {
        let pit_vni_for_sig: Option<Vec<Candle>> = vnindex_bars.map(|v_raw| {
            v_raw
                .iter()
                .filter(|b| cutoff_ms.is_none_or(|cut| b.timestamp <= cut))
                .map(|b| b.to_core_candle(sumi_data::Interval::D1))
                .collect()
        });
        let venue_lim = match exchange.as_str() {
            "UPCOM" => 0.15,
            "HNX" if !sym.starts_with("VN30F") => 0.10,
            _ => 0.07,
        };
        let mut real_map = std::collections::HashMap::new();
        if let Some(bb) = qmv_bb
            && let Some(last_c) = candles_d1.last()
        {
            real_map.insert(
                sumi_core::indicators::utc_civil_day_any_ts(last_c.timestamp),
                sumi_core::indicators::QmvRealDayOverride {
                    tmc: bb.tmc,
                    tma20: bb.tma20,
                    tma50: bb.tma50,
                    dspi: bb.dspi,
                    mpicp_all: bb.mpicp_all,
                },
            );
        }
        let sig_series = sumi_core::indicators::compute_sumi_v4_signature_series(
            Some(sym.as_str()),
            &candles_d1,
            None,
            pit_vni_for_sig.as_deref(),
            sumi_core::indicators::SumiV4PricePlane::SplitsVnd,
            venue_lim,
            (!real_map.is_empty()).then_some(&real_map),
        );
        if let Some(last_sig) = sig_series.last()
            && let Ok(sig_val) = serde_json::to_value(last_sig)
        {
            evidence_bundle
                .raw_qmv_signals
                .insert("sumi_v4_signature".to_owned(), sig_val);
        }
    }

    let qmv_blackbox_snapshot = qmv_bb.and_then(|b| serde_json::to_value(b).ok());
    let generated_at_utc = Utc::now().to_rfc3339();
    let verdict_id = format!(
        "kt01_{}_{}",
        sym.to_ascii_lowercase(),
        as_of_str.replace('-', "")
    );

    let mut result = KT01GateVerdictV1 {
        schema_version: SUMI_KT01_VERDICT_VERSION_V1.to_owned(),
        verdict_id,
        symbol: sym.clone(),
        ticker: ticker.to_ascii_uppercase(),
        as_of: as_of_str,
        generated_at_utc,
        advisory_only: true,
        flow_provenance,
        verdict,
        verdict_label_vi: verdict.label_vi().to_owned(),
        confidence_score: (confidence_score * 10.0).round() / 10.0,
        mtf_alignment: MtfAlignmentSummary {
            weekly_trend,
            daily_regime: daily_regime.full_label().to_owned(),
            daily_health_score: health_d1.map(|v| (v * 10.0).round() / 10.0),
            hourly_timing,
            ma20_vnd: ma20.map(f64::round),
            ma50_vnd: ma50.map(f64::round),
            ma200_vnd: ma200.map(f64::round),
            rsi_14: rsi_14.map(|v| (v * 10.0).round() / 10.0),
            rvol_20: rvol_20.map(|v| (v * 100.0).round() / 100.0),
            active_signals,
        },
        execution_levels: Kt01ExecutionLevels {
            last_close_vnd: last_close,
            last_close_kvnd: normalize_sumi_vnd_to_kvnd(last_close, &sym),
            entry_zone_low_vnd: entry_zone_low.round(),
            entry_zone_high_vnd: entry_zone_high.round(),
            stop_loss_vnd: sl_vnd.round(),
            stop_loss_kvnd: normalize_sumi_vnd_to_kvnd(sl_vnd, &sym),
            take_profit_1_vnd: tp1_vnd.round(),
            take_profit_1_kvnd: normalize_sumi_vnd_to_kvnd(tp1_vnd, &sym),
            take_profit_2_vnd: tp2_vnd.round(),
            take_profit_2_kvnd: normalize_sumi_vnd_to_kvnd(tp2_vnd, &sym),
            risk_pct: (risk_pct * 100.0).round() / 100.0,
            reward_tp1_pct: (reward_tp1_pct * 100.0).round() / 100.0,
            rr_ratio_tp1: (rr_ratio_tp1 * 100.0).round() / 100.0,
            levels_source,
        },
        afc_summary: afc,
        pit_fundamental_u6,
        u3_technical_gate,
        qmv_blackbox_snapshot,
        dm01_is_real_holding: topdown.is_some_and(|t| t.dm01_real_holding.is_some()),
        dm01_is_yumeko_watchlist: topdown.is_some_and(|t| t.dm01_yumeko_watchlist.is_some()),
        invalidation_triggers,
        caveats,
        evidence_bundle: Some(evidence_bundle),
        verdict_sha256: String::new(),
    };

    let hash_val = serde_json::to_value(&result)?;
    result.verdict_sha256 = canonical_sha256_value(&hash_val);
    Ok(result)
}

/// Renders a concise Vietnamese Markdown evidence brief ready for Yumeko / `agy acp`.
#[must_use]
pub fn render_kt01_markdown(v: &KT01GateVerdictV1) -> String {
    let mut md = String::new();
    md.push_str(&format!(
        "## Bằng Chứng Kỹ Thuật KT01 — `{}` (`as_of: {}`)\n\n",
        v.ticker, v.as_of
    ));
    md.push_str(&format!(
        "- **Kết luận cổng KT01:** **{}** (Độ tin cậy: `{:.1}/100`, `advisory_only = true`)\n",
        v.verdict_label_vi, v.confidence_score
    ));
    md.push_str(&format!(
        "- **Nguồn dòng tiền:** `{}` · **Danh mục DM01:** {}\n",
        v.flow_provenance,
        if v.dm01_is_real_holding {
            "Đang nắm giữ thật (Real Holding)"
        } else if v.dm01_is_yumeko_watchlist {
            "Trong Watchlist Yumeko (★ — Chưa nắm giữ)"
        } else {
            "Ngoài danh mục"
        }
    ));
    md.push_str(&format!(
        "- **Đa khung thời gian (MTF):** 1W `{}` | 1D `{}` (Health `{}`) | 1H `{}`\n",
        v.mtf_alignment.weekly_trend,
        v.mtf_alignment.daily_regime,
        v.mtf_alignment
            .daily_health_score
            .map_or_else(|| "—".to_owned(), |h| format!("{h:.1}")),
        v.mtf_alignment
            .hourly_timing
            .as_deref()
            .unwrap_or("Chưa nạp 1H")
    ));
    md.push_str(&format!(
        "- **Kế hoạch giá ({}):** Đóng cửa `{:.0}` VND (`{:.2}` kVND) | Vùng mua `{:.0}–{:.0}` | SL `{:.0}` (`-{:.2}%`) | TP1 `{:.0}` (`+{:.2}%`, **R:R `{:.2}`**) | TP2 `{:.0}`\n",
        v.execution_levels.levels_source,
        v.execution_levels.last_close_vnd,
        v.execution_levels.last_close_kvnd,
        v.execution_levels.entry_zone_low_vnd,
        v.execution_levels.entry_zone_high_vnd,
        v.execution_levels.stop_loss_vnd,
        v.execution_levels.risk_pct,
        v.execution_levels.take_profit_1_vnd,
        v.execution_levels.reward_tp1_pct,
        v.execution_levels.rr_ratio_tp1,
        v.execution_levels.take_profit_2_vnd,
    ));
    if let Some(ref afc) = v.afc_summary {
        md.push_str(&format!(
            "- **Nón xác suất lịch sử AFC (H={}):** Win-rate `{:.1}%`, Trung vị P50 `{:+.2}%`, Dải P10..P90 `{:+.2}% .. {:+.2}%`\n",
            afc.horizon_bars, afc.win_rate_pct, afc.expected_p50_pct, afc.p10_pct, afc.p90_pct
        ));
    }
    if let Some(ref u6) = v.pit_fundamental_u6 {
        md.push_str(&format!(
            "- **Cổng U6 BCTC PIT (IAS-33):** **{}** · {}\n",
            if u6.u6_passed {
                "ĐẠT U6"
            } else {
                "CHẶN CỨNG U6"
            },
            u6.rationale_tag_vi
                .as_deref()
                .unwrap_or("Chưa có dữ liệu BCTC quý PIT"),
        ));
    }
    if let Some(ref u3) = v.u3_technical_gate {
        md.push_str(&format!(
            "- **Cổng U3 (RS & Chống Mua Đuổi · `{}`):** **{}** · RS20 `{}` · RS60 `{}` · Ext SMA50 `{}`\n",
            u3.money_tier,
            if u3.u3_passed { "ĐẠT U3" } else { "CHƯA ĐẠT U3" },
            u3.rs20_vs_vnindex_pct
                .map_or_else(|| "—".to_owned(), |x| format!("{x:+.1}%")),
            u3.rs60_vs_vnindex_pct
                .map_or_else(|| "—".to_owned(), |x| format!("{x:+.1}%")),
            u3.ext_sma50_pct
                .map_or_else(|| "—".to_owned(), |x| format!("{x:+.1}%")),
        ));
    }
    if !v.mtf_alignment.active_signals.is_empty() {
        md.push_str(&format!(
            "- **Tín hiệu KT01 kích hoạt:** {}\n",
            v.mtf_alignment.active_signals.join(" · ")
        ));
    }
    let position_guard_caveats: Vec<&String> = v
        .caveats
        .iter()
        .filter(|c| c.contains("[Khẩu quyết #4]") || c.contains("T+2.5") || c.contains("VN30F1M"))
        .collect();
    if !position_guard_caveats.is_empty() {
        for pc in position_guard_caveats {
            md.push_str(&format!("- **Kỷ luật vị thế & Rào chắn T+2.5:** {pc}\n"));
        }
    }
    if !v.invalidation_triggers.is_empty() {
        md.push_str("\n### Điểm Gãy Luận Điểm (Invalidation)\n");
        for trig in &v.invalidation_triggers {
            md.push_str(&format!("- {trig}\n"));
        }
    }
    md.push_str(&format!(
        "\n> `verdict_sha256`: `{}` · `schema`: `{}`\n",
        v.verdict_sha256, v.schema_version
    ));
    md
}

/// Persists `KT01GateVerdictV1` (`.json` + `.md`) strictly under `<sumi_data_dir>/kt01_verdicts/<as_of>/`.
///
/// Guardrail #7: `_copy_to_yumeko_dropzone` is retained in the function signature & MCP JSON Schema
/// for `0-byte` `agy acp < 45 KB` schema invariance (`GATE-ARCH-02`), while cross-app writing to
/// `<YUMEKO_DATA_DIR>/sumi_evidence/` is intentionally a **no-op (`yumeko_dropzone_path = None`)**.
pub fn export_kt01_verdict_to_disk(
    verdict: &KT01GateVerdictV1,
    base_data_dir: Option<&Path>,
    _copy_to_yumeko_dropzone: bool,
) -> BridgeResult<ExportedVerdictReceipt> {
    let data_root = base_data_dir
        .map(Path::to_path_buf)
        .unwrap_or_else(sumi_data_dir);
    let out_dir = data_root.join("kt01_verdicts").join(&verdict.as_of);
    fs::create_dir_all(&out_dir)?;

    let sha8: String = verdict.verdict_sha256.chars().take(8).collect();
    let stem = format!("{}_{}", verdict.symbol.to_ascii_uppercase(), sha8);
    let json_path = out_dir.join(format!("{stem}.json"));
    let md_path = out_dir.join(format!("{stem}.md"));

    let json_pretty = serde_json::to_string_pretty(verdict)?;
    let markdown = render_kt01_markdown(verdict);
    write_atomic(&json_path, json_pretty.as_bytes())?;
    write_atomic(&md_path, markdown.as_bytes())?;
    let _ = write_or_update_export_manifest(&out_dir, &verdict.as_of);

    let yumeko_dropzone_path = None;

    Ok(ExportedVerdictReceipt {
        verdict: verdict.clone(),
        json_path: json_path.display().to_string(),
        markdown_path: md_path.display().to_string(),
        yumeko_dropzone_path,
        markdown_summary: markdown,
    })
}

/// Atomically writes/updates `manifest.json` inside an evidence export directory (`<as_of>/`)
/// using the exact `{ as_of, files: [{ path, sha256, bytes }] }` contract verified by
/// `YumekoReadOnlyBridge::verify_research_export_dir` (`BUG-V32-015`).
pub fn write_or_update_export_manifest(dir: &Path, as_of: &str) -> BridgeResult<()> {
    let mut file_entries: Vec<(String, String, usize)> = Vec::new();
    for entry in fs::read_dir(dir)?.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if fname == "manifest.json" || fname.contains(".tmp.") || fname.starts_with('.') {
            continue;
        }
        let bytes = fs::read(&path)?;
        let sha_hex = hex::encode(sha2::Sha256::digest(&bytes));
        file_entries.push((fname.to_owned(), sha_hex, bytes.len()));
    }
    file_entries.sort_by(|a, b| a.0.cmp(&b.0));

    let files_json: Vec<serde_json::Value> = file_entries
        .into_iter()
        .map(|(rel, sha256, len)| {
            json!({
                "path": rel,
                "sha256": sha256,
                "bytes": len,
            })
        })
        .collect();
    let manifest = json!({
        "schema_version": "sumi_kt01_export_manifest_v1",
        "as_of": as_of,
        "generated_at_utc": Utc::now().to_rfc3339(),
        "files": files_json,
    });
    let pretty = serde_json::to_string_pretty(&manifest)?;
    write_atomic(&dir.join("manifest.json"), pretty.as_bytes())
}

/// Lists recently exported KT01 verdicts from `<sumi_data_dir>/kt01_verdicts/`.
pub fn list_exported_verdicts(
    base_data_dir: Option<&Path>,
    limit: usize,
) -> BridgeResult<Vec<ExportedVerdictListItem>> {
    let root = base_data_dir
        .map(Path::to_path_buf)
        .unwrap_or_else(sumi_data_dir)
        .join("kt01_verdicts");
    if !root.is_dir() {
        return Ok(Vec::new());
    }
    let mut items = Vec::new();
    for day_entry in fs::read_dir(&root)?.flatten() {
        let day_path = day_entry.path();
        if !day_path.is_dir() {
            continue;
        }
        for file_entry in fs::read_dir(&day_path)?.flatten() {
            let p = file_entry.path();
            if p.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let Ok(raw) = fs::read_to_string(&p) else {
                continue;
            };
            let Ok(v) = serde_json::from_str::<KT01GateVerdictV1>(&raw) else {
                continue;
            };
            let md = p.with_extension("md");
            items.push(ExportedVerdictListItem {
                verdict_id: v.verdict_id,
                symbol: v.symbol,
                as_of: v.as_of,
                verdict: v.verdict,
                confidence_score: v.confidence_score,
                flow_provenance: v.flow_provenance,
                json_path: p.display().to_string(),
                markdown_path: md.display().to_string(),
                generated_at_utc: v.generated_at_utc,
            });
        }
    }
    items.sort_by(|a, b| b.generated_at_utc.cmp(&a.generated_at_utc));
    items.truncate(limit.clamp(1, 200));
    Ok(items)
}

fn build_technical_evidence_bundle(
    sym: &str,
    bars: &[OhlcvBar],
    as_of: NaiveDate,
    qmv_bb: Option<&crate::reader::QmvStockBlackboxSnapshotDto>,
    gaps: &[String],
) -> BridgeResult<TechnicalEvidenceBundleV1> {
    let tail = &bars[bars.len().saturating_sub(120)..];
    let is_idx = is_index_or_futures_symbol(sym);
    let (price_unit, price_scale) = if is_idx {
        (QuantityUnit::Points, Scale::Unit)
    } else {
        (QuantityUnit::ThousandVnd, Scale::Thousand)
    };

    let mut by_date: BTreeMap<NaiveDate, CandleBarV1> = BTreeMap::new();
    for b in tail {
        let Some(dt) = Utc.timestamp_millis_opt(b.timestamp).single() else {
            continue;
        };
        let d = dt.date_naive();
        let o = normalize_sumi_vnd_to_kvnd(b.open, sym);
        let h = normalize_sumi_vnd_to_kvnd(b.high, sym);
        let l = normalize_sumi_vnd_to_kvnd(b.low, sym);
        let c = normalize_sumi_vnd_to_kvnd(b.close, sym);
        by_date.insert(
            d,
            CandleBarV1 {
                bar_date: d,
                timestamp_utc: None,
                open: o,
                high: h.max(o).max(c),
                low: l.min(o).min(c),
                close: c,
                volume: b.volume.max(0.0),
                value_traded: (b.turnover > 0.0).then_some(b.turnover),
            },
        );
    }
    let contract_bars: Vec<CandleBarV1> = by_date.into_values().collect();
    let series_payload = serde_json::to_value(&contract_bars)?;
    let source_sha256 = canonical_sha256_value(&series_payload);

    let candle_series = CandleSeriesV1 {
        schema_version: SUMI_CONTRACT_VERSION_V1.to_owned(),
        symbol: sym.to_owned(),
        timeframe: TimeframeV1::Daily1d,
        price_unit,
        price_scale,
        basis: Basis::AdjustedClose,
        historical_mode: HistoricalMode::PointInTime,
        source_provider: "sumi_supercharts_v3".to_owned(),
        source_sha256: source_sha256.clone(),
        as_of,
        bars: contract_bars,
    };

    let dates: Vec<NaiveDate> = candle_series.bars.iter().map(|b| b.bar_date).collect();
    let closes: Vec<f64> = candle_series.bars.iter().map(|b| b.close).collect();
    let sma = |w: usize| -> Vec<Option<f64>> {
        closes
            .iter()
            .enumerate()
            .map(|(i, _)| {
                if i + 1 < w {
                    None
                } else {
                    let s: f64 = closes[(i + 1 - w)..=i].iter().sum();
                    Some((s / (w as f64) * 100.0).round() / 100.0)
                }
            })
            .collect()
    };
    let mut indicators = BTreeMap::new();
    for (key, label, w) in [
        ("sumi_sma_20", "SMA(20) [Sumi Deterministic]", 20),
        ("sumi_sma_50", "SMA(50) [Sumi Deterministic]", 50),
    ] {
        indicators.insert(
            key.to_owned(),
            IndicatorColumnV1 {
                name: label.to_owned(),
                formula_version: format!("sumi.sma.v1(window={w})"),
                unit: price_unit,
                values: sma(w),
                is_provider_proprietary: false,
            },
        );
    }

    let frame = IndicatorFrameV1 {
        schema_version: SUMI_CONTRACT_VERSION_V1.to_owned(),
        symbol: sym.to_owned(),
        timeframe: TimeframeV1::Daily1d,
        source_series_sha256: source_sha256,
        dates,
        indicators,
    };

    let mut raw_qmv_signals = BTreeMap::new();
    if let Some(bb) = qmv_bb {
        raw_qmv_signals.insert(
            "qmv_blackbox_real".to_owned(),
            serde_json::to_value(bb).unwrap_or(json!({})),
        );
    }
    let tail_candles: Vec<Candle> = tail
        .iter()
        .map(|b| b.to_core_candle(sumi_data::Interval::D1))
        .collect();
    let tail_turnovers: Vec<f64> = tail.iter().map(|b| b.turnover).collect();
    let recal_tail = compute_recalibrated_bb_v3(&tail_candles, Some(&tail_turnovers));
    if let Some(last_r3) = recal_tail.points.last() {
        raw_qmv_signals.insert(
            "recalibrated_bb_v3".to_owned(),
            json!({
                "methodologyVersion": recal_tail.methodology_version,
                "recalDspiV3": (last_r3.recal_dspi_v3 * 10_000.0).round() / 10_000.0,
                "recalBb20V3": (last_r3.recal_bb20_v3 * 100.0).round() / 100.0,
                "recalHybridPullbackV3": last_r3.recal_hybrid_pullback_v3,
                "liquidityWeight": (last_r3.liquidity_weight * 1_000.0).round() / 1_000.0,
            }),
        );
    }

    let bundle = TechnicalEvidenceBundleV1 {
        schema_version: SUMI_CONTRACT_VERSION_V1.to_owned(),
        symbol: sym.to_owned(),
        as_of,
        candle_series,
        indicator_frame: Some(frame),
        backtest_summaries: Vec::new(),
        raw_qmv_signals,
        gaps: gaps.to_vec(),
    };
    bundle.validate()?;
    Ok(bundle)
}

fn sma_tail(candles: &[Candle], window: usize) -> Option<f64> {
    if candles.len() < window || window == 0 {
        return None;
    }
    let sum: f64 = candles[candles.len() - window..]
        .iter()
        .map(|c| c.close)
        .sum();
    Some(sum / window as f64)
}

fn compute_atr14(candles: &[Candle]) -> Option<f64> {
    if candles.len() < 15 {
        return None;
    }
    let start = candles.len() - 14;
    let mut tr_sum = 0.0;
    for i in start..candles.len() {
        let cur = &candles[i];
        let prev_close = candles[i - 1].close;
        let tr = (cur.high - cur.low)
            .max((cur.high - prev_close).abs())
            .max((cur.low - prev_close).abs());
        tr_sum += tr;
    }
    Some(tr_sum / 14.0)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> BridgeResult<()> {
    let tmp = path.with_extension(format!(
        "tmp.{}",
        Utc::now().timestamp_nanos_opt().unwrap_or(0)
    ));
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn evaluate_and_export_kt01_verdict_enforces_advisory_only_and_sha256_pin() {
        let base_ms = NaiveDate::from_ymd_opt(2026, 5, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis();
        let bars: Vec<OhlcvBar> = (0..90_i64)
            .map(|i| {
                let p = 110_000.0 + (i as f64) * 280.0;
                OhlcvBar::new(
                    base_ms + i * 86_400_000,
                    p - 400.0,
                    p + 900.0,
                    p - 900.0,
                    p + 200.0,
                    1_200_000.0,
                )
            })
            .collect();

        let verdict = evaluate_kt01_gate("HOSE:FPT", &bars, None, None, None, None).unwrap();
        assert!(
            verdict.advisory_only,
            "Hard Guard: advisory_only MUST always be true"
        );
        assert_eq!(verdict.verdict_sha256.len(), 64);
        assert!(verdict.execution_levels.last_close_vnd > 100_000.0);
        assert!(
            verdict.execution_levels.last_close_kvnd > 100.0
                && verdict.execution_levels.last_close_kvnd < 300.0
        );
        assert!(verdict.evidence_bundle.as_ref().unwrap().validate().is_ok());

        let tmp = tempfile::tempdir().unwrap();
        let receipt = export_kt01_verdict_to_disk(&verdict, Some(tmp.path()), true).unwrap();
        assert!(
            receipt.yumeko_dropzone_path.is_none(),
            "Guardrail #7: export_kt01_verdict_to_disk must NEVER cross-write into YUMEKO_DATA_DIR/sumi_evidence"
        );
        let json_pb = PathBuf::from(&receipt.json_path);
        assert!(json_pb.is_file());
        assert!(PathBuf::from(&receipt.markdown_path).is_file());
        assert!(receipt.markdown_summary.contains("HOSE:FPT"));

        // BUG-V32-015: Exported directory MUST contain valid `manifest.json` passing `verify_research_export_dir`!
        let export_dir = json_pb.parent().unwrap();
        let verified = crate::YumekoReadOnlyBridge::verify_research_export_dir(export_dir).unwrap();
        assert!(verified.manifest_found);
        assert!(
            verified.valid,
            "manifest verification failed: {:?}",
            verified.failed_files
        );
        assert!(verified.verified_files >= 2);

        let listed = list_exported_verdicts(Some(tmp.path()), 10).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].symbol, "FPT");
    }

    #[test]
    fn wave6_kt01_verdict_filters_future_1h_bars_strictly_at_vn_as_of_cutoff() {
        let base_ms = NaiveDate::from_ymd_opt(2026, 5, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis();
        let daily: Vec<OhlcvBar> = (0..60_i64)
            .map(|i| {
                let p = 110_000.0 + (i as f64) * 200.0;
                OhlcvBar::new(
                    base_ms + i * 86_400_000,
                    p,
                    p + 500.0,
                    p - 500.0,
                    p,
                    1_000_000.0,
                )
            })
            .collect();
        // Put 25 hourly bars strictly AFTER `as_of = 2026-06-01` (future!) and only 5 BEFORE -> must return `None`!
        let cutoff_ms = vn_as_of_end_of_day_ms("2026-06-01").unwrap();
        let mut hourly = Vec::new();
        for i in 0..5_i64 {
            hourly.push(OhlcvBar::new(
                cutoff_ms - (5 - i) * 3_600_000,
                115_000.0,
                116_000.0,
                114_000.0,
                115_500.0,
                100_000.0,
            ));
        }
        for i in 1..=25_i64 {
            hourly.push(OhlcvBar::new(
                cutoff_ms + i * 3_600_000,
                140_000.0,
                145_000.0,
                139_000.0,
                144_000.0,
                200_000.0,
            ));
        }

        let verdict = evaluate_kt01_gate(
            "HOSE:FPT",
            &daily,
            Some(&hourly),
            None,
            None,
            Some("2026-06-01"),
        )
        .unwrap();
        assert!(
            verdict.mtf_alignment.hourly_timing.is_none(),
            "Future 1H bars after as_of MUST be stripped so <20 pre-cutoff bars yield None!"
        );

        // Now supply 22 pre-cutoff 1H bars (bearish) + 25 future 1H bars (bullish spike) -> verdict MUST reflect bearish pre-cutoff!
        let mut hourly_bear_pre = Vec::new();
        for i in 0..22_i64 {
            let p = 120_000.0 - (i as f64) * 500.0;
            hourly_bear_pre.push(OhlcvBar::new(
                cutoff_ms - (22 - i) * 3_600_000,
                p,
                p + 200.0,
                p - 200.0,
                p,
                100_000.0,
            ));
        }
        for i in 1..=25_i64 {
            hourly_bear_pre.push(OhlcvBar::new(
                cutoff_ms + i * 3_600_000,
                180_000.0,
                185_000.0,
                179_000.0,
                184_000.0,
                300_000.0,
            ));
        }
        let v2 = evaluate_kt01_gate(
            "HOSE:FPT",
            &daily,
            Some(&hourly_bear_pre),
            None,
            None,
            Some("2026-06-01"),
        )
        .unwrap();
        assert_eq!(
            v2.mtf_alignment.hourly_timing.as_deref(),
            Some("1H đang điều chỉnh (< MA20H)"),
            "1H timing must evaluate strictly on <= as_of bars and ignore future bullish spike!"
        );
    }

    #[test]
    fn kt01_gate_with_pit_context_enforces_u6_ias33_veto_and_u3_anti_chase_causally() {
        let base_ms = NaiveDate::from_ymd_opt(2026, 2, 2)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis();
        let daily: Vec<OhlcvBar> = (0..75_i64)
            .map(|i| {
                let p = 80_000.0 + (i as f64) * 320.0;
                OhlcvBar::new(
                    base_ms + i * 86_400_000,
                    p - 200.0,
                    p + 350.0,
                    p - 300.0,
                    p,
                    1_200_000.0,
                )
            })
            .collect();
        let vni: Vec<OhlcvBar> = (0..75_i64)
            .map(|i| {
                let vp = 1_200.0 + (i as f64) * 1.5;
                OhlcvBar::new(
                    base_ms + i * 86_400_000,
                    vp - 2.0,
                    vp + 4.0,
                    vp - 3.0,
                    vp,
                    500_000_000.0,
                )
            })
            .collect();
        let last_ts_ms = daily.last().unwrap().timestamp;

        // 1. Visible TTM loss / IAS-33 dilution MUST reject KT01 even on a bullish price chart!
        let bad_pit = vec![PitQuarterlyFundamentalRecord {
            exchange: "HOSE".to_owned(),
            symbol: "DIG".to_owned(),
            fiscal_year: 2025,
            fiscal_quarter: 4,
            fye_month: Some(12),
            period_end_ms: base_ms - 35 * 86_400_000,
            published_at_ms: Some(base_ms - 5 * 86_400_000),
            public_visible_ts_ms: base_ms - 5 * 86_400_000,
            eps_ttm: Some(-250.0),
            eps_yoy_pct: Some(-140.0),
            roe_pct: Some(-2.8),
            net_profit_yoy_pct: Some(-110.0),
            dilution_pct: Some(32.0),
            source: "test".to_owned(),
            updated_at_ms: base_ms,
        }];
        let v_rej = evaluate_kt01_gate_with_pit_context(
            "HOSE:DIG",
            &daily,
            None,
            None,
            None,
            None,
            Some(&bad_pit),
            Some(&vni),
            Some(daily.last().unwrap().close),
        )
        .unwrap();
        assert_eq!(v_rej.verdict, Kt01GateVerdict::Reject);
        assert!(!v_rej.pit_fundamental_u6.as_ref().unwrap().u6_passed);
        assert!(
            v_rej
                .evidence_bundle
                .as_ref()
                .unwrap()
                .raw_qmv_signals
                .contains_key("pit_bctc_u6")
        );
        let md = render_kt01_markdown(&v_rej);
        assert!(md.contains("CHẶN CỨNG U6"));

        // 2. Future un-disclosed loss (`public_visible_ts_ms > last_ts_ms`) MUST NOT leak into past `as_of`!
        let mut future_pit = bad_pit;
        future_pit[0].public_visible_ts_ms = last_ts_ms + 20 * 86_400_000;
        let v_clean = evaluate_kt01_gate_with_pit_context(
            "HOSE:DIG",
            &daily,
            None,
            None,
            None,
            None,
            Some(&future_pit),
            Some(&vni),
            Some(daily.last().unwrap().close),
        )
        .unwrap();
        assert_ne!(
            v_clean.verdict,
            Kt01GateVerdict::Reject,
            "Un-disclosed future BCTC must never reject historical KT01!"
        );
        assert!(v_clean.pit_fundamental_u6.is_none());

        // 3. Unadjusted penny `< 10,000 VND` (`4,500 VND` x `5M` volume = `22.5B VND` turnover) MUST
        //    still be forced to `DT3` and blocked from `Pass` even without `vnindex_bars`!
        let penny_bars: Vec<OhlcvBar> = (0..75_i64)
            .map(|i| {
                let p = 3_800.0 + (i as f64) * 12.0;
                OhlcvBar::new(
                    base_ms + i * 86_400_000,
                    p - 20.0,
                    p + 40.0,
                    p - 30.0,
                    p,
                    5_000_000.0,
                )
            })
            .collect();
        let v_penny = evaluate_kt01_gate_with_pit_context(
            "HOSE:PENNYX",
            &penny_bars,
            None,
            None,
            None,
            None,
            None,
            Some(&vni),
            Some(4_500.0),
        )
        .unwrap();
        assert_eq!(
            v_penny.u3_technical_gate.as_ref().unwrap().money_tier,
            "DT3"
        );
        assert!(!v_penny.u3_technical_gate.as_ref().unwrap().u3_passed);
        assert_ne!(v_penny.verdict, Kt01GateVerdict::Pass);

        let v_penny_no_vni = evaluate_kt01_gate_with_pit_context(
            "HOSE:PENNYX",
            &penny_bars,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(4_500.0),
        )
        .unwrap();
        assert_ne!(
            v_penny_no_vni.verdict,
            Kt01GateVerdict::Pass,
            "Penny < 10,000 VND DT3 ticker must never receive KT01 Pass even when vnindex_bars is absent"
        );

        // 4. `v3.3.1` Company that stopped filing BCTC > 280 days ago MUST be hard-rejected (`Kt01GateVerdict::Reject`)!
        let stale_pit = vec![PitQuarterlyFundamentalRecord {
            exchange: "HOSE".to_owned(),
            symbol: "DIG".to_owned(),
            fiscal_year: 2023,
            fiscal_quarter: 1,
            fye_month: Some(12),
            period_end_ms: base_ms - 650 * 86_400_000,
            published_at_ms: Some(base_ms - 600 * 86_400_000),
            public_visible_ts_ms: base_ms - 600 * 86_400_000,
            eps_ttm: Some(2_800.0),
            eps_yoy_pct: Some(22.0),
            roe_pct: Some(18.0),
            net_profit_yoy_pct: Some(22.0),
            dilution_pct: Some(0.0),
            source: "test".to_owned(),
            updated_at_ms: base_ms,
        }];
        let v_stale = evaluate_kt01_gate_with_pit_context(
            "HOSE:DIG",
            &daily,
            None,
            None,
            None,
            None,
            Some(&stale_pit),
            Some(&vni),
            Some(daily.last().unwrap().close),
        )
        .unwrap();
        assert_eq!(
            v_stale.verdict,
            Kt01GateVerdict::Reject,
            "Company evading BCTC > 280d must be rejected by KT01, got {v_stale:?}"
        );
        assert!(!v_stale.pit_fundamental_u6.as_ref().unwrap().u6_passed);

        // 5. `v3.3.1` Macro `0/3 CashZero` ("Đổi gác") MUST block `Kt01GateVerdict::Pass` even on clean DT1 compounders!
        let good_pit = vec![PitQuarterlyFundamentalRecord {
            exchange: "HOSE".to_owned(),
            symbol: "FPT".to_owned(),
            fiscal_year: 2024,
            fiscal_quarter: 3,
            fye_month: Some(12),
            period_end_ms: last_ts_ms - 50 * 86_400_000,
            published_at_ms: Some(last_ts_ms - 25 * 86_400_000),
            public_visible_ts_ms: last_ts_ms - 5 * 86_400_000,
            eps_ttm: Some(5_200.0),
            eps_yoy_pct: Some(24.0),
            roe_pct: Some(26.0),
            net_profit_yoy_pct: Some(24.0),
            dilution_pct: Some(0.0),
            source: "test".to_owned(),
            updated_at_ms: last_ts_ms,
        }];
        let v_cash_zero = evaluate_kt01_gate_with_macro_and_pit_context(
            "HOSE:FPT",
            &daily,
            None,
            None,
            None,
            None,
            Some(&good_pit),
            Some(&vni),
            Some(daily.last().unwrap().close),
            Some(MarketExposureCeiling::CashZero),
            Some(false),
            Some(28.0),
            Some(false),
        )
        .unwrap();
        assert_ne!(
            v_cash_zero.verdict,
            Kt01GateVerdict::Pass,
            "KT01 must never issue Pass on DT1 during 9-Ball 0/3 CashZero, got {v_cash_zero:?}"
        );
        assert!(!v_cash_zero.u3_technical_gate.as_ref().unwrap().u3_passed);
    }

    #[test]
    fn kt01_verdict_propagates_khau_quyet_4_sleeve_and_locked_t2_vn30f1m_warning_to_markdown() {
        let base_ms = NaiveDate::from_ymd_opt(2026, 5, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis();
        let bars: Vec<OhlcvBar> = (0..70_i64)
            .map(|i| {
                let p = 100_000.0 + (i as f64) * 250.0;
                OhlcvBar::new(
                    base_ms + i * 86_400_000,
                    p - 200.0,
                    p + 500.0,
                    p - 500.0,
                    p,
                    1_100_000.0,
                )
            })
            .collect();
        let topdown = crate::TopDownSymbolContextDto {
            symbol: "FPT".to_owned(),
            requested_as_of: Some("2026-07-09".to_owned()),
            effective_as_of: Some("2026-07-09".to_owned()),
            bridge_available: true,
            flow_provenance: "local_proxy".to_owned(),
            vm01_market: crate::Vm01MarketContextDto {
                effective_as_of: Some("2026-07-09".to_owned()),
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
            dm01_real_holding: Some(crate::Dm01HoldingDto {
                as_of: "2026-07-09".to_owned(),
                effective_as_of: "2026-07-09".to_owned(),
                sha256_verified: true,
                quantity: 2_000.0,
                sellable_qty: Some(500.0),
                locked_t2_qty: Some(1_500.0),
                sleeve_style: Some("trading".to_owned()),
                bctc_game_basket: Some("momentum_swing".to_owned()),
                avg_cost_vnd: 112_000.0,
                current_price_vnd: 115_000.0,
                current_value_vnd: 230_000_000.0,
                unrealized_pnl_vnd: 6_000_000.0,
                unrealized_pnl_pct: 2.68,
                weight_pct: 18.0,
                days_held: Some(2),
                sector: Some("Công nghệ".to_owned()),
                portfolio_nav_vnd: None,
                portfolio_cash_vnd: None,
            }),
            dm01_yumeko_watchlist: None,
            episodic_theses: Vec::new(),
            dnse_pit_available: false,
            dn01_safety_audit: None,
            active_weekly_scenario_plan: None,
            gaps: Vec::new(),
        };
        let verdict =
            evaluate_kt01_gate("HOSE:FPT", &bars, None, None, Some(&topdown), None).unwrap();
        assert!(verdict.dm01_is_real_holding);
        assert!(
            verdict
                .caveats
                .iter()
                .any(|c| c.contains("[Khẩu quyết #4]") && c.contains("momentum_swing"))
        );
        assert!(
            verdict
                .caveats
                .iter()
                .any(|c| c.contains("1500 CP") && c.contains("Short VN30F1M"))
        );
        let md = render_kt01_markdown(&verdict);
        assert!(md.contains("[Khẩu quyết #4]"));
        assert!(md.contains("Short VN30F1M"));
    }
}
