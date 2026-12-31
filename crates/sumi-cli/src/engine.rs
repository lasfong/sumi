//! Headless quantitative analysis engine shared by `sumi` CLI and `sumi-mcp` server.
//! Reads `sumi_market.db` (plus read-only `yumeko-app.sqlite` via `sumi-yumeko-bridge`).

use std::path::Path;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use sumi_core::backtest::{
    BacktestConfig, BacktestRunOptions, BacktestTearsheet, StopTakeConfig, StrategyPresetKind,
    run_backtest_with_options,
};
use sumi_core::data::{Timeframe, aggregate_ohlcv};
use sumi_core::model::Candle;
use sumi_core::scanner::breadth::{
    BreadthFeedInput, MarketBreadthSnapshot, compute_market_breadth_and_rrg,
};
use sumi_core::scanner::{
    ConfluenceWeightProfile, MarketExposureCeiling, PitQuarterConfig, PitQuarterlyUniverseTable,
    PitUniverseFeedInput, PrecomputedCatalogMatrix, QmvMoneyTier, SIGNAL_CATALOG, SignalOutputType,
    catalog_entry_index, evaluate_symbol_scan, is_qmv_screener_signal, lookup_qmv_profile,
    resolve_vn_sector_and_group,
};
use sumi_data::{
    Adjustment, BarQueryMode, Interval, OhlcvBar, SeriesKey, SqliteMarketStore, SymbolKey,
    infer_vn_exchange_for_ticker,
};
use sumi_yumeko_bridge::{
    ExportedVerdictReceipt, KT01GateVerdictV1, TopDownSymbolContextDto, YumekoReadOnlyBridge,
    evaluate_kt01_gate_with_store_and_pit_context, export_kt01_verdict_to_disk,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Kt01AnalyzeOutput {
    pub verdict: KT01GateVerdictV1,
    pub topdown_context: TopDownSymbolContextDto,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenCliParams {
    pub scope: String,
    #[serde(default)]
    pub signal_ids: Vec<String>,
    #[serde(default)]
    pub min_health_score: Option<f64>,
    #[serde(default)]
    pub as_of: Option<String>,
    #[serde(default)]
    pub weekly_regime: Option<String>,
    #[serde(default)]
    pub only_money_in: bool,
    #[serde(default)]
    pub min_tmc: Option<f64>,
    #[serde(default)]
    pub max_pe: Option<f64>,
    #[serde(default)]
    pub min_roe: Option<f64>,
    pub limit: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenRowOut {
    pub ticker: String,
    pub symbol: String,
    pub last_close: f64,
    pub change_pct: f64,
    pub rvol_20: Option<f64>,
    pub rsi_14: Option<f64>,
    pub regime: String,
    pub weekly_trend: String,
    pub health_score: Option<f64>,
    pub matched_signals: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pe: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pb: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub roe: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qmv_real_tmc: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qmv_real_dspi: Option<f64>,
    pub qmv_real_money_in_today: bool,
    pub qmv_real_provenance: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenCliResponse {
    pub scope: String,
    pub scanned_symbols: usize,
    pub matched_symbols: usize,
    pub rows: Vec<ScreenRowOut>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BacktestCliParams {
    pub ticker: String,
    pub preset: String,
    pub interval: String,
    pub initial_cash: f64,
    pub from_date: Option<String>,
    pub to_date: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BacktestCliResponse {
    pub ticker: String,
    pub interval: String,
    pub preset: String,
    pub bar_count: usize,
    pub advisory_only: bool,
    pub tearsheet: BacktestTearsheet,
}

pub use crate::default_market_db_path;

fn parse_canonical_symbol(raw: &str) -> Result<SymbolKey, String> {
    let trimmed = raw.trim().to_ascii_uppercase();
    if trimmed.contains(':') {
        SymbolKey::parse(&trimmed).map_err(|e| e.to_string())
    } else {
        let is_idx = matches!(
            trimmed.as_str(),
            "VNINDEX" | "VN30" | "HNXINDEX" | "HNX30" | "UPCOMINDEX" | "VNXALL"
        );
        let ex = infer_vn_exchange_for_ticker(&trimmed, is_idx);
        SymbolKey::new(ex, &trimmed).map_err(|e| e.to_string())
    }
}

fn load_daily_bars_with_dnse_stitch(
    store: Option<&SqliteMarketStore>,
    bridge: &YumekoReadOnlyBridge,
    sym: &SymbolKey,
    as_of: Option<&str>,
) -> Vec<OhlcvBar> {
    let cutoff_ms = as_of.and_then(sumi_yumeko_bridge::vn_as_of_end_of_day_ms);
    let query_mode = match cutoff_ms {
        Some(cut) => BarQueryMode::Forward {
            before_ms: cut.saturating_add(1),
        },
        None => BarQueryMode::Init,
    };
    let mut bars = store
        .and_then(|s| {
            s.query_bars(
                &SeriesKey::new(sym, Interval::D1, Adjustment::Splits),
                query_mode,
                600,
            )
            .ok()
        })
        .map(|r| r.bars)
        .unwrap_or_default();

    if let Ok(Some(dnse)) = bridge.load_dnse_ohlcv_series(&sym.ticker(), as_of)
        && !dnse.sumi_bars.is_empty()
    {
        let first_dnse = dnse.sumi_bars.first().unwrap().timestamp;
        if as_of.is_some() || bars.is_empty() {
            let mut stitched: Vec<OhlcvBar> = bars
                .into_iter()
                .filter(|b| b.timestamp < first_dnse)
                .collect();
            stitched.extend(dnse.sumi_bars);
            bars = stitched;
        } else if let Some(last_dnse) = dnse.sumi_bars.last()
            && bars
                .last()
                .is_none_or(|b| last_dnse.timestamp > b.timestamp)
        {
            let last_local = bars.last().map_or(i64::MIN, |b| b.timestamp);
            bars.extend(
                dnse.sumi_bars
                    .into_iter()
                    .filter(|b| b.timestamp > last_local),
            );
        }
    }
    bars
}

pub fn analyze_kt01_headless(
    ticker_raw: &str,
    as_of: Option<&str>,
    market_db_override: Option<&Path>,
    yumeko_db_override: Option<&Path>,
) -> Result<Kt01AnalyzeOutput, String> {
    let sym = parse_canonical_symbol(ticker_raw)?;
    let market_path = market_db_override
        .map(Path::to_path_buf)
        .unwrap_or_else(default_market_db_path);
    let store = market_path
        .is_file()
        .then(|| SqliteMarketStore::open_readonly(&market_path).ok())
        .flatten();
    let bridge = match yumeko_db_override {
        Some(p) => YumekoReadOnlyBridge::new(p.to_path_buf(), None),
        None => YumekoReadOnlyBridge::discover_default(),
    };

    // BUG-YMK-023: Resolve effective final bar date FIRST so Top-Down QMV Blackbox never leaks dates > verdict.as_of!
    let daily_bars = load_daily_bars_with_dnse_stitch(store.as_ref(), &bridge, &sym, as_of);
    let inferred_bar_as_of = daily_bars.last().and_then(|b| {
        chrono::TimeZone::timestamp_millis_opt(&chrono::Utc, b.timestamp)
            .single()
            .map(|dt| dt.format("%Y-%m-%d").to_string())
    });
    let effective_as_of_str: Option<String> = match (
        as_of
            .map(str::trim)
            .filter(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok()),
        inferred_bar_as_of,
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
    let mut topdown = bridge
        .load_topdown_context(&sym.ticker(), effective_as_of_str.as_deref())
        .map_err(|e| e.to_string())?;
    if let Some(ref st) = store {
        if let Ok(standalone_vals) = sumi_yumeko_bridge::build_market_store_quarterly_valuations(
            st,
            &sym,
            effective_as_of_str.as_deref(),
        ) && !standalone_vals.is_empty()
        {
            topdown.dn01_valuations = standalone_vals;
        }
        if let Ok(standalone_safety) = sumi_yumeko_bridge::evaluate_market_store_corporate_safety(
            st,
            &sym.symbol,
            effective_as_of_str.as_deref(),
        ) {
            topdown.dn01_safety_audit = Some(standalone_safety);
        }
    }
    let h1_query_mode = match effective_as_of_str
        .as_deref()
        .and_then(sumi_yumeko_bridge::vn_as_of_end_of_day_ms)
    {
        Some(cut) => BarQueryMode::Forward {
            before_ms: cut.saturating_add(1),
        },
        None => BarQueryMode::Init,
    };
    let hourly_bars = store
        .as_ref()
        .and_then(|s| {
            s.query_bars(
                &SeriesKey::new(&sym, Interval::H1, Adjustment::Splits),
                h1_query_mode,
                200,
            )
            .ok()
        })
        .map(|r| r.bars)
        .filter(|v| v.len() >= 20);

    let pit_cut_ms = effective_as_of_str
        .as_deref()
        .and_then(sumi_yumeko_bridge::vn_as_of_end_of_day_ms)
        .or_else(|| daily_bars.last().map(|b| b.timestamp))
        .unwrap_or(i64::MAX / 4);
    let pit_records = store
        .as_ref()
        .and_then(|s| {
            s.query_pit_quarterly_fundamentals_at(&sym.symbol, pit_cut_ms)
                .ok()
        })
        .unwrap_or_default();
    let vnindex_bars = store
        .as_ref()
        .and_then(|s| {
            let vk = SymbolKey::new("HOSE", "VNINDEX").ok()?;
            s.query_bars(
                &SeriesKey::new(&vk, Interval::D1, Adjustment::Splits),
                h1_query_mode,
                260,
            )
            .ok()
        })
        .map(|r| r.bars)
        .filter(|v| v.len() >= 25);
    let unadj_close = store
        .as_ref()
        .and_then(|s| {
            s.query_bars(
                &SeriesKey::new(&sym, Interval::D1, Adjustment::Unadjusted),
                h1_query_mode,
                1,
            )
            .ok()
        })
        .and_then(|r| r.bars.last().map(|b| b.close));

    let pit_populated = store.as_ref().is_some_and(|s| {
        s.has_pit_quarterly_fundamentals_at_least(50)
            .unwrap_or(false)
    });
    let (nb_code, _, _, vni_up, bbs20, idx_breadth_div) =
        crate::agent_tools::evaluate_live_nine_ball_snapshot_v2(
            store.as_ref(),
            effective_as_of_str.as_deref(),
        );
    let macro_ceil = match nb_code.as_str() {
        "0/3" => Some(MarketExposureCeiling::CashZero),
        "1/3" => Some(MarketExposureCeiling::OneThird),
        "2/3" => Some(MarketExposureCeiling::TwoThirds),
        "3/3" => Some(MarketExposureCeiling::FullThreeThirds),
        _ => None,
    };

    let verdict = evaluate_kt01_gate_with_store_and_pit_context(
        store.as_ref(),
        &sym.ticker(),
        &daily_bars,
        hourly_bars.as_deref(),
        None,
        Some(&topdown),
        effective_as_of_str.as_deref(),
        (pit_populated || !pit_records.is_empty()).then_some(pit_records.as_slice()),
        vnindex_bars.as_deref(),
        unadj_close,
        macro_ceil,
        vni_up,
        bbs20,
        idx_breadth_div,
    )
    .map_err(|e| e.to_string())?;

    Ok(Kt01AnalyzeOutput {
        verdict,
        topdown_context: topdown,
    })
}

pub fn export_kt01_headless(
    ticker_raw: &str,
    as_of: Option<&str>,
    copy_to_yumeko_dropzone: bool,
    market_db_override: Option<&Path>,
    data_dir_override: Option<&Path>,
) -> Result<ExportedVerdictReceipt, String> {
    let analysis = analyze_kt01_headless(ticker_raw, as_of, market_db_override, None)?;
    export_kt01_verdict_to_disk(
        &analysis.verdict,
        data_dir_override,
        copy_to_yumeko_dropzone,
    )
    .map_err(|e| e.to_string())
}

pub fn run_mtf_screen_headless(
    params: &ScreenCliParams,
    market_db_override: Option<&Path>,
) -> Result<ScreenCliResponse, String> {
    let market_path = market_db_override
        .map(Path::to_path_buf)
        .unwrap_or_else(default_market_db_path);
    if !market_path.is_file() {
        return Ok(ScreenCliResponse {
            scope: params.scope.clone(),
            scanned_symbols: 0,
            matched_symbols: 0,
            rows: Vec::new(),
        });
    }
    let store = SqliteMarketStore::open_readonly(&market_path).map_err(|e| e.to_string())?;
    let local_funda_map = store.list_fundamentals_map().unwrap_or_default();
    let pit_enriched_map = store
        .load_all_enriched_pit_quarterly_fundamentals()
        .unwrap_or_default();
    let bridge = YumekoReadOnlyBridge::discover_default();
    let yumeko_qmv_map = bridge
        .read_latest_qmv_screener_map(params.as_of.as_deref())
        .unwrap_or_default();
    let cutoff_ms = params
        .as_of
        .as_deref()
        .and_then(sumi_yumeko_bridge::vn_as_of_end_of_day_ms);
    let query_mode = match cutoff_ms {
        Some(cut) => BarQueryMode::Forward {
            before_ms: cut.saturating_add(1),
        },
        None => BarQueryMode::Init,
    };
    let weekly_target = params
        .weekly_regime
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());

    let scope_upper = params.scope.trim().to_ascii_uppercase();
    let ex_filter = match scope_upper.as_str() {
        "HOSE" | "HNX" | "UPCOM" => Some(scope_upper.as_str()),
        _ => None,
    };
    let hits = store
        .search_local_symbols("", ex_filter, 2_500)
        .map_err(|e| e.to_string())?;
    let unadj_map = store
        .load_vn_unadjusted_close_map(cutoff_ms)
        .unwrap_or_default();
    let want_pit_scope = matches!(
        scope_upper.as_str(),
        "PIT_DT1_DT2" | "PIT_DT1" | "DT1_DT2" | "DT1"
    );
    let pit_allowed: Option<std::collections::HashSet<String>> = if want_pit_scope {
        struct PitBuf {
            sym: String,
            adj: Vec<Candle>,
            raw: Vec<Candle>,
        }
        let mut bufs = Vec::new();
        for h in &hits {
            if h.market_type == "index"
                || h.market_type == "futures"
                || !matches!(h.exchange.as_str(), "HOSE" | "HNX" | "UPCOM")
                || sumi_data::cafef_importer::is_vn_covered_warrant_ticker(&h.symbol)
            {
                continue;
            }
            let Ok(sk) = SymbolKey::parse(&h.ticker) else {
                continue;
            };
            let Ok(ap) = store.query_bars(
                &SeriesKey::new(&sk, Interval::D1, Adjustment::Splits),
                query_mode,
                140,
            ) else {
                continue;
            };
            if ap.bars.len() < 40 {
                continue;
            }
            let rp = store
                .query_bars(
                    &SeriesKey::new(&sk, Interval::D1, Adjustment::Unadjusted),
                    query_mode,
                    80,
                )
                .map(|r| {
                    r.bars
                        .iter()
                        .map(|b| b.to_core_candle(Interval::D1))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            bufs.push(PitBuf {
                sym: sk.symbol.to_ascii_uppercase(),
                adj: ap
                    .bars
                    .iter()
                    .map(|b| b.to_core_candle(Interval::D1))
                    .collect(),
                raw: rp,
            });
        }
        let feeds: Vec<PitUniverseFeedInput<'_>> = bufs
            .iter()
            .map(|b| PitUniverseFeedInput {
                symbol: &b.sym,
                adjusted_candles: &b.adj,
                raw_unadjusted_candles: (!b.raw.is_empty()).then_some(b.raw.as_slice()),
            })
            .collect();
        let tbl = PitQuarterlyUniverseTable::build(&feeds, PitQuarterConfig::default());
        let dt1_only = matches!(scope_upper.as_str(), "PIT_DT1" | "DT1");
        let mut set = std::collections::HashSet::new();
        for b in &bufs {
            let ts = b.adj.last().map_or(0, |c| c.timestamp);
            let t = tbl.tier_at(&b.sym, ts);
            if (dt1_only && t == QmvMoneyTier::Dt1)
                || (!dt1_only && matches!(t, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2))
            {
                set.insert(b.sym.clone());
            }
        }
        Some(set)
    } else {
        None
    };

    let req_indices: Vec<usize> = params
        .signal_ids
        .iter()
        .filter_map(|id| catalog_entry_index(id.trim()))
        .collect();
    let profile = ConfluenceWeightProfile::Balanced;

    let mut scanned = 0usize;
    let mut rows = Vec::new();
    for h in hits {
        if h.market_type == "index"
            || h.market_type == "futures"
            || sumi_data::cafef_importer::is_vn_covered_warrant_ticker(&h.symbol)
        {
            continue;
        }
        if !matches!(h.exchange.as_str(), "HOSE" | "HNX" | "UPCOM") {
            continue;
        }
        let sym_upper_chk = h.symbol.to_ascii_uppercase();
        if let Some(ref pset) = pit_allowed
            && !pset.contains(&sym_upper_chk)
        {
            continue;
        }
        if scope_upper == "QMV30" && !lookup_qmv_profile(&h.symbol).is_some_and(|p| p.in_qmv30) {
            continue;
        }
        if scope_upper == "QMV60" && !lookup_qmv_profile(&h.symbol).is_some_and(|p| p.in_qmv60) {
            continue;
        }
        if matches!(scope_upper.as_str(), "QMV30" | "QMV60")
            && unadj_map
                .get(&h.ticker)
                .or_else(|| unadj_map.get(&sym_upper_chk))
                .is_some_and(|&p| p > 0.0 && p < 10_000.0)
        {
            continue;
        }
        let Ok(sym) = SymbolKey::parse(&h.ticker) else {
            continue;
        };

        // Early QMV Blackbox (`qmv_real`) & Standalone `sumi_market.db` PIT Valuation filters
        let sym_up = sym.symbol.to_ascii_uppercase();
        let l_funda = cutoff_ms
            .is_none()
            .then(|| local_funda_map.get(&sym_up))
            .flatten();
        let y_qmv = yumeko_qmv_map.get(&sym_up);
        let pit_val = pit_enriched_map.get(&sym_up).and_then(|q_rows| {
            let sp_src = store
                .query_sourced_daily_valuation_bars(
                    &SeriesKey::new(&sym, Interval::D1, Adjustment::Splits),
                    cutoff_ms,
                    1_500,
                )
                .unwrap_or_default();
            let un_src = store
                .query_sourced_daily_valuation_bars(
                    &SeriesKey::new(&sym, Interval::D1, Adjustment::Unadjusted),
                    cutoff_ms,
                    1_500,
                )
                .unwrap_or_default();
            let eval_ms = cutoff_ms
                .or_else(|| sp_src.last().map(|b| b.timestamp_ms))
                .unwrap_or(i64::MAX / 4);
            sumi_data::compute_pit_split_adjusted_live_valuation(q_rows, &sp_src, &un_src, eval_ms)
        });

        let pe = pit_val
            .as_ref()
            .and_then(|v| v.pe)
            .or_else(|| l_funda.and_then(|f| f.pe_ttm))
            .filter(|v| v.is_finite() && *v > 0.0);
        let pb = pit_val
            .as_ref()
            .and_then(|v| v.pb)
            .or_else(|| l_funda.and_then(|f| f.pb))
            .filter(|v| v.is_finite() && *v > 0.0);
        let roe = pit_val
            .as_ref()
            .and_then(|v| v.roe_pct)
            .or_else(|| l_funda.and_then(|f| f.roe))
            .filter(|v| v.is_finite());

        if params.only_money_in && !y_qmv.is_some_and(|q| q.money_in_today) {
            continue;
        }
        if let Some(lo_tmc) = params.min_tmc
            && y_qmv.and_then(|q| q.tmc).is_none_or(|v| v < lo_tmc)
        {
            continue;
        }
        if let Some(cap_pe) = params.max_pe
            && pe.is_none_or(|v| v > cap_pe)
        {
            continue;
        }
        if let Some(lo_roe) = params.min_roe
            && roe.is_none_or(|v| v < lo_roe)
        {
            continue;
        }

        let Ok(page) = store.query_bars(
            &SeriesKey::new(&sym, Interval::D1, Adjustment::Splits),
            query_mode,
            300,
        ) else {
            continue;
        };
        if page.bars.len() < 55 {
            continue;
        }
        scanned += 1;
        let candles: Vec<Candle> = page
            .bars
            .iter()
            .map(|b| b.to_core_candle(Interval::D1))
            .collect();
        let last_idx = candles.len() - 1;
        let Some(scan) = evaluate_symbol_scan(
            &h.ticker,
            &sym.symbol,
            &sym.exchange,
            Timeframe::D1,
            &candles,
            None,
            5,
        ) else {
            continue;
        };
        let matrix = PrecomputedCatalogMatrix::compute(&candles);
        let health = matrix
            .health_score_at(last_idx, profile)
            .ok()
            .filter(|v| v.is_finite());
        if let Some(min_h) = params.min_health_score
            && health.is_none_or(|v| v < min_h)
        {
            continue;
        }
        let mut all_ok = true;
        for &c_idx in &req_indices {
            let entry = &SIGNAL_CATALOG[c_idx];
            let matched = matrix
                .point_at_with_profile(c_idx, last_idx, profile)
                .is_some_and(|p| {
                    p.quality.is_valid()
                        && match entry.output_type {
                            SignalOutputType::Bool => p.bool_value == Some(true),
                            SignalOutputType::Float => p.float_value.is_some_and(f64::is_finite),
                            SignalOutputType::Enum => true,
                        }
                });
            if !matched {
                all_ok = false;
                break;
            }
        }
        if !all_ok {
            continue;
        }

        let (weekly_trend, weekly_regime_slug) =
            aggregate_ohlcv(&candles, Timeframe::D1, Timeframe::W1)
                .ok()
                .and_then(|w| {
                    if w.len() < 10 {
                        return None;
                    }
                    let last_c = w.last()?.close;
                    let ma10: f64 = w[w.len() - 10..].iter().map(|b| b.close).sum::<f64>() / 10.0;
                    if last_c >= ma10 {
                        Some(("1W Tăng/Tích lũy".to_owned(), "uptrend"))
                    } else {
                        Some(("1W Điều chỉnh".to_owned(), "downtrend"))
                    }
                })
                .unwrap_or_else(|| ("—".to_owned(), "neutral"));

        if let Some(ref target_w) = weekly_target {
            let matched_w = match target_w.as_str() {
                "uptrend" | "bull" | "tang" => weekly_regime_slug == "uptrend",
                "downtrend" | "bear" | "giam" => weekly_regime_slug == "downtrend",
                _ => true,
            };
            if !matched_w {
                continue;
            }
        }

        let mut matched_signals = Vec::new();
        for (idx, entry) in SIGNAL_CATALOG.iter().enumerate().rev() {
            if !is_qmv_screener_signal(entry.id) || entry.output_type != SignalOutputType::Bool {
                continue;
            }
            if let Some(pt) = matrix.point_at_with_profile(idx, last_idx, profile)
                && pt.quality.is_valid()
                && pt.bool_value == Some(true)
            {
                matched_signals.push(entry.label_vi.to_owned());
                if matched_signals.len() >= 5 {
                    break;
                }
            }
        }

        rows.push(ScreenRowOut {
            ticker: h.ticker,
            symbol: sym.symbol,
            last_close: scan.last_close,
            change_pct: (scan.change_pct * 100.0).round() / 100.0,
            rvol_20: scan.rvol_20.map(|v| (v * 100.0).round() / 100.0),
            rsi_14: scan.rsi_14.map(|v| (v * 10.0).round() / 10.0),
            regime: scan.regime.full_label().to_owned(),
            weekly_trend,
            health_score: health.map(|v| (v * 10.0).round() / 10.0),
            matched_signals,
            pe,
            pb,
            roe,
            qmv_real_tmc: y_qmv.and_then(|q| q.tmc),
            qmv_real_dspi: y_qmv.and_then(|q| q.dspi),
            qmv_real_money_in_today: y_qmv.is_some_and(|q| q.money_in_today),
            qmv_real_provenance: y_qmv.is_some(),
        });
    }

    rows.sort_by(|a, b| {
        b.health_score
            .unwrap_or(-999.0)
            .total_cmp(&a.health_score.unwrap_or(-999.0))
    });
    let matched_symbols = rows.len();
    rows.truncate(params.limit.clamp(1, 200));

    Ok(ScreenCliResponse {
        scope: params.scope.clone(),
        scanned_symbols: scanned,
        matched_symbols,
        rows,
    })
}

pub fn run_backtest_headless(
    params: &BacktestCliParams,
    market_db_override: Option<&Path>,
) -> Result<BacktestCliResponse, String> {
    let sym = parse_canonical_symbol(&params.ticker)?;
    let iv: Interval = params
        .interval
        .parse()
        .map_err(|e: sumi_data::DataError| e.to_string())?;
    let tf = iv.to_core_timeframe().unwrap_or(Timeframe::D1);
    let market_path = market_db_override
        .map(Path::to_path_buf)
        .unwrap_or_else(default_market_db_path);
    let store = SqliteMarketStore::open_readonly(&market_path).map_err(|e| e.to_string())?;
    let mut bars = store
        .query_bars(
            &SeriesKey::new(&sym, iv, Adjustment::Splits),
            BarQueryMode::Init,
            2_500,
        )
        .map_err(|e| e.to_string())?
        .bars;

    let from_ms = params
        .from_date
        .as_deref()
        .and_then(|s| NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok())
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .map(|dt| dt.and_utc().timestamp_millis());
    let to_ms = params
        .to_date
        .as_deref()
        .and_then(|s| NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok())
        .and_then(|d| d.and_hms_opt(23, 59, 59))
        .map(|dt| dt.and_utc().timestamp_millis());
    if from_ms.is_some() || to_ms.is_some() {
        bars.retain(|b| {
            from_ms.is_none_or(|f| b.timestamp >= f) && to_ms.is_none_or(|t| b.timestamp <= t)
        });
    }
    if bars.len() < 30 {
        return Err(format!(
            "Không đủ dữ liệu backtest cho {} (có {} nến, cần >= 30)",
            sym.ticker(),
            bars.len()
        ));
    }

    let preset = match params.preset.trim().to_ascii_lowercase().as_str() {
        "sumi_v4_pa_vp_vpa" | "sumi_v4" | "cand_v4_1_pa_flipzone_vp" => {
            StrategyPresetKind::SumiV4PaFlipzoneVp
        }
        "qmv_s1" => StrategyPresetKind::QmvSupportVpa,
        "qmv_s2" => StrategyPresetKind::QmvSafeBottomDiv,
        "qmv_s3" => StrategyPresetKind::QmvIchimokuV7,
        "qmv_s4" => StrategyPresetKind::QmvDualCycleFlow,
        "qmv_s5" => StrategyPresetKind::QmvCongestionBreakout,
        "qmv_s6" => StrategyPresetKind::QmvMultiGateConfluence,
        "qmv_s7" => StrategyPresetKind::QmvTrendPullbackBb15,
        "qmv_s8" => StrategyPresetKind::QmvBreakoutRetest2A2,
        "pa_s9_medio" | "pa_s9" => StrategyPresetKind::PaMedioPullbackChoch,
        "pa_s10_tam_hop" | "pa_s10" => StrategyPresetKind::UnifiedTamHop123Bo,
        "pa_s11_two_way" | "pa_s11" => StrategyPresetKind::PaTwoWayDerivatives,
        "rsi_mean_rev" | "rsi" => StrategyPresetKind::RsiMeanReversion,
        "macd" => StrategyPresetKind::MacdMomentum,
        "bb_squeeze" | "bb" => StrategyPresetKind::BollingerSqueezeBreakout,
        "donchian_atr" | "donchian" => StrategyPresetKind::DonchianAtrBreakout,
        "rsi_bb" => StrategyPresetKind::RsiBollingerConfluence,
        _ => StrategyPresetKind::SmaEmaTrendCross,
    };

    let risk = StopTakeConfig {
        min_holding_bars: if iv == Interval::D1
            && matches!(sym.exchange.as_str(), "HOSE" | "HNX" | "UPCOM")
        {
            2
        } else {
            0
        },
        ..StopTakeConfig::default()
    };

    let mut cfg = BacktestConfig {
        preset,
        risk,
        initial_cash: params.initial_cash.max(10_000_000.0),
        commission_bps: 15.0,
        tax_sell_bps: 10.0,
        slippage_bps: 2.0,
        lot_step: if matches!(sym.exchange.as_str(), "HOSE" | "HNX" | "UPCOM") {
            100.0
        } else {
            1.0
        },
        enforce_vn_microstructure: matches!(sym.exchange.as_str(), "HOSE" | "HNX" | "UPCOM"),
        ..BacktestConfig::default()
    };
    cfg.sanitize();

    let candles: Vec<Candle> = bars.iter().map(|b| b.to_core_candle(iv)).collect();
    if cfg.enforce_vn_microstructure && iv == Interval::D1 {
        let max_ts = candles.last().map(|c| c.timestamp);
        if let Ok(vni_sym) = SymbolKey::new("HOSE", "VNINDEX")
            && let Ok(vni_res) = store.query_bars(
                &SeriesKey::new(&vni_sym, Interval::D1, Adjustment::Splits),
                BarQueryMode::Init,
                8_000,
            )
        {
            let vni_candles: Vec<Candle> = vni_res
                .bars
                .iter()
                .map(|b| b.to_core_candle(Interval::D1))
                .filter(|c| max_ts.is_none_or(|mx| c.timestamp <= mx))
                .collect();
            if vni_candles.len() >= 60 {
                let regimes = sumi_core::scanner::compute_regime_series(&vni_candles);
                let mut ok_days = std::collections::BTreeSet::new();
                for (c, reg) in vni_candles.iter().zip(regimes) {
                    if reg != sumi_core::scanner::MarketRegime::Downtrend
                        && reg != sumi_core::scanner::MarketRegime::InsufficientHistory
                    {
                        ok_days.insert(c.timestamp.div_euclid(86_400));
                    }
                }
                cfg.benchmark_non_downtrend_days = Some(std::sync::Arc::new(ok_days));
            }
            if !vni_candles.is_empty() {
                cfg.benchmark_candles = Some(std::sync::Arc::new(vni_candles));
            }
        }
        if let Ok(unadj_res) = store.query_bars(
            &SeriesKey::new(&sym, Interval::D1, Adjustment::Unadjusted),
            BarQueryMode::Init,
            8_000,
        ) {
            let unadj_candles: Vec<Candle> = unadj_res
                .bars
                .iter()
                .map(|b| b.to_core_candle(Interval::D1))
                .filter(|c| max_ts.is_none_or(|mx| c.timestamp <= mx))
                .collect();
            if !unadj_candles.is_empty() {
                cfg.raw_unadjusted_candles = Some(std::sync::Arc::new(unadj_candles));
            }
        }
    }
    let report = run_backtest_with_options(
        sym.ticker(),
        tf,
        &candles,
        &cfg,
        BacktestRunOptions::default(),
    );

    Ok(BacktestCliResponse {
        ticker: report.symbol,
        interval: iv.as_str().to_owned(),
        preset: report.config.preset.full_label().to_owned(),
        bar_count: report.bar_count,
        advisory_only: true,
        tearsheet: report.tearsheet,
    })
}

pub fn compute_breadth_rrg_headless(
    as_of: Option<&str>,
    market_db_override: Option<&Path>,
) -> Result<MarketBreadthSnapshot, String> {
    let market_path = market_db_override
        .map(Path::to_path_buf)
        .unwrap_or_else(default_market_db_path);
    if !market_path.is_file() {
        return Ok(MarketBreadthSnapshot::default());
    }
    let store = SqliteMarketStore::open_readonly(&market_path).map_err(|e| e.to_string())?;
    let cutoff_ts = as_of
        .and_then(|s| NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok())
        .and_then(|d| d.and_hms_opt(23, 59, 59))
        .map(|dt| dt.and_utc().timestamp());

    let breadth_qmode = match cutoff_ts {
        Some(ts_s) => BarQueryMode::Forward {
            before_ms: ts_s.saturating_mul(1_000).saturating_add(1_000),
        },
        None => BarQueryMode::Init,
    };
    let bench_sym = SymbolKey::new("HOSE", "VNINDEX").map_err(|e| e.to_string())?;
    let bench_bars = store
        .query_bars(
            &SeriesKey::new(&bench_sym, Interval::D1, Adjustment::Splits),
            breadth_qmode,
            400,
        )
        .map(|r| r.bars)
        .unwrap_or_default();
    let bench_candles: Vec<Candle> = bench_bars
        .iter()
        .map(|b| b.to_core_candle(Interval::D1))
        .collect();

    let hits = store
        .search_local_symbols("", None, 2_500)
        .map_err(|e| e.to_string())?;
    let mut owned: Vec<(String, String, String, Vec<Candle>)> = Vec::new();
    for h in hits {
        if h.market_type == "index"
            || h.market_type == "futures"
            || !matches!(h.exchange.as_str(), "HOSE" | "HNX" | "UPCOM")
            || sumi_data::cafef_importer::is_vn_covered_warrant_ticker(&h.symbol)
        {
            continue;
        }
        let Ok(sym) = SymbolKey::parse(&h.ticker) else {
            continue;
        };
        let Ok(res) = store.query_bars(
            &SeriesKey::new(&sym, Interval::D1, Adjustment::Splits),
            breadth_qmode,
            260,
        ) else {
            continue;
        };
        if res.bars.len() < 40 {
            continue;
        }
        let (_, fallback_sec) = resolve_vn_sector_and_group(&sym.symbol);
        let sector_lbl = lookup_qmv_profile(&sym.symbol)
            .map_or_else(|| fallback_sec.label_vi(), |p| p.sector.label_vi())
            .to_owned();
        let candles: Vec<Candle> = res
            .bars
            .iter()
            .map(|b| b.to_core_candle(Interval::D1))
            .collect();
        owned.push((h.ticker, sym.symbol, sector_lbl, candles));
    }

    let feeds: Vec<BreadthFeedInput<'_>> = owned
        .iter()
        .map(|(ticker, sym, sector, cs)| BreadthFeedInput {
            instrument_id: ticker.as_str(),
            symbol: sym.as_str(),
            preset_label: sector.as_str(),
            timeframe: Timeframe::D1,
            candles: cs.as_slice(),
            exclude_incomplete_tail: false,
        })
        .collect();

    Ok(compute_market_breadth_and_rrg(
        &feeds,
        &bench_candles,
        Timeframe::D1,
        "VNINDEX",
        cutoff_ts,
    ))
}

pub use crate::resolve_use_yumeko_qmv_real;

/// Builds a full-market (`HOSE + HNX + UPCOM`, `2008 → 2026+`) [`sumi_core::backtest::AutonomousTraderSim`]
/// from `SqliteMarketStore` (`Adjustment::Splits` + `Adjustment::Unadjusted`) plus optional read-only
/// `Yumeko qmv_real` series where available.
pub fn build_autonomous_trader_sim_from_store(
    market_db_override: Option<&Path>,
    pit_cfg: sumi_core::scanner::PitQuarterConfig,
) -> Result<sumi_core::backtest::AutonomousTraderSim, String> {
    build_autonomous_trader_sim_from_store_with_options(market_db_override, pit_cfg, None)
}

/// Builds [`sumi_core::backtest::AutonomousTraderSim`] with explicit control over whether local
/// read-only `Yumeko qmv_real` series are fused (`use_yumeko_qmv_real = Some(false)` forces 100%
/// deterministic pure-OHLCV `local_proxy` parity across machines with vs. without `yumeko-app.sqlite`).
pub fn build_autonomous_trader_sim_from_store_with_options(
    market_db_override: Option<&Path>,
    pit_cfg: sumi_core::scanner::PitQuarterConfig,
    use_yumeko_qmv_real: Option<bool>,
) -> Result<sumi_core::backtest::AutonomousTraderSim, String> {
    let db_path = market_db_override
        .map(Path::to_path_buf)
        .unwrap_or_else(default_market_db_path);
    let store = SqliteMarketStore::open_readonly(&db_path).map_err(|e| e.to_string())?;
    store.set_streaming_scan_cache_size();

    let vni_key = SymbolKey::new("HOSE", "VNINDEX").map_err(|e| e.to_string())?;
    let vni_bars = store
        .query_bars(
            &SeriesKey::new(&vni_key, Interval::D1, Adjustment::Splits),
            BarQueryMode::Init,
            8_000,
        )
        .map_err(|e| e.to_string())?
        .bars;
    if vni_bars.len() < 100 {
        return Err("VNINDEX series in sumi_market.db has < 100 bars".to_owned());
    }
    let vni_candles: Vec<Candle> = vni_bars
        .iter()
        .map(|b| b.to_core_candle(Interval::D1))
        .collect();

    let want_qmv_real = resolve_use_yumeko_qmv_real(use_yumeko_qmv_real);
    let bridge = YumekoReadOnlyBridge::discover_default();
    let bridge_ok = want_qmv_real && bridge.is_available();
    let mut preloaded_qmv_map = if bridge_ok {
        let qmv_targets: std::collections::BTreeSet<String> = bridge
            .available_qmv_real_symbols()
            .unwrap_or_default()
            .into_iter()
            .collect();
        let mut map = if qmv_targets.is_empty() {
            std::collections::HashMap::new()
        } else {
            bridge
                .preload_qmv_technical_metrics_series(&qmv_targets, None)
                .unwrap_or_default()
        };
        for pts in map.values_mut() {
            pts.shrink_to_fit();
        }
        map.shrink_to_fit();
        sumi_yumeko_bridge::clear_bridge_runtime_caches();
        sumi_data::release_unused_allocator_pages();
        map
    } else {
        std::collections::HashMap::new()
    };
    drop(bridge);
    let mut pit_funda_by_sym: std::collections::HashMap<
        String,
        Vec<sumi_core::backtest::PitFundamentalObs>,
    > = store
        .load_all_pit_quarterly_fundamentals_compact(
            |fy, fq, vis_ms, eps_ttm, eps_yoy_pct, roe_pct, net_profit_yoy_pct, dilution_pct| {
                sumi_core::backtest::PitFundamentalObs {
                    fiscal_year: fy,
                    fiscal_quarter: fq,
                    public_visible_ts: vis_ms.div_euclid(1_000),
                    eps_ttm,
                    eps_yoy_pct,
                    roe_pct,
                    net_profit_yoy_pct,
                    dilution_pct,
                }
            },
        )
        .unwrap_or_default();
    store.shrink_sqlite_memory();
    sumi_data::release_unused_allocator_pages();

    let hits = store
        .search_local_symbols("", None, 2_500)
        .map_err(|e| e.to_string())?;

    let mut candidate_hits = Vec::with_capacity(hits.len());
    for h in hits {
        if h.market_type == "index"
            || h.market_type == "futures"
            || !matches!(h.exchange.as_str(), "HOSE" | "HNX" | "UPCOM")
            || sumi_data::ResolvedSymbol::is_vn_market_index_symbol(&h.symbol)
            || sumi_data::cafef_importer::is_vn_covered_warrant_ticker(&h.symbol)
            || sumi_data::cafef_importer::is_vn_etf_or_fund_ticker(&h.symbol)
        {
            continue;
        }
        let Ok(sym_key) = SymbolKey::parse(&h.ticker) else {
            continue;
        };
        candidate_hits.push((h.ticker, h.exchange, sym_key));
    }

    let universe_has_pit_bctc = candidate_hits
        .iter()
        .filter(|(_, _, sym_key)| {
            pit_funda_by_sym
                .get(&sym_key.symbol)
                .is_some_and(|rows| !rows.is_empty())
        })
        .count()
        >= 50;

    let expected_symbols = candidate_hits.len();
    let mut pass1_chunks = candidate_hits.chunks(4);
    let mut pass1_counter = 0_usize;
    let mut pass2_chunks = candidate_hits.chunks(4);
    let mut pass2_counter = 0_usize;

    let sim = sumi_core::backtest::AutonomousTraderSim::build_from_two_pass_batches(
        &vni_candles,
        pit_cfg,
        universe_has_pit_bctc,
        expected_symbols,
        || {
            if pass1_counter > 0 {
                store.shrink_sqlite_memory();
                sumi_data::release_unused_allocator_pages();
            }
            let Some(chunk) = pass1_chunks.next() else {
                store.shrink_sqlite_memory();
                sumi_data::release_unused_allocator_pages();
                return Ok(None);
            };
            pass1_counter += 1;
            let chunk_keys: Vec<SymbolKey> = chunk.iter().map(|(_, _, k)| k.clone()).collect();
            let mut adj_map = store
                .load_d1_bars_for_keys_chunk(&chunk_keys, Adjustment::Splits, None, 8_000)
                .map_err(|e| e.to_string())?;
            let mut raw_map = store
                .load_d1_bars_for_keys_chunk(&chunk_keys, Adjustment::Unadjusted, None, 8_000)
                .unwrap_or_default();

            let mut batch_inputs = Vec::with_capacity(chunk.len());
            for (_, _, sym_key) in chunk {
                let tk_key = sym_key.ticker();
                let Some(adj_bars) = adj_map.remove(&tk_key) else {
                    continue;
                };
                if adj_bars.len() < 40 {
                    continue;
                }
                let mut adj_candles: Vec<Candle> = adj_bars
                    .into_iter()
                    .map(|b| b.to_core_candle_unlabeled())
                    .collect();
                adj_candles.shrink_to_fit();
                let mut raw_candles: Vec<Candle> = raw_map
                    .remove(&tk_key)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|b| b.to_core_candle_unlabeled())
                    .collect();
                raw_candles.shrink_to_fit();
                batch_inputs.push(sumi_core::backtest::AutonomousPitPassInput {
                    symbol: sym_key.symbol.clone(),
                    adjusted_candles: adj_candles,
                    raw_unadjusted_candles: raw_candles,
                });
            }
            drop(adj_map);
            drop(raw_map);
            Ok(Some(batch_inputs))
        },
        || {
            if pass2_counter > 0 {
                if pass2_counter.is_multiple_of(16) {
                    pit_funda_by_sym.shrink_to_fit();
                    preloaded_qmv_map.shrink_to_fit();
                }
                store.shrink_sqlite_memory();
                sumi_data::release_unused_allocator_pages();
            }
            let Some(chunk) = pass2_chunks.next() else {
                pit_funda_by_sym.clear();
                pit_funda_by_sym.shrink_to_fit();
                preloaded_qmv_map.clear();
                preloaded_qmv_map.shrink_to_fit();
                store.shrink_sqlite_memory();
                sumi_data::release_unused_allocator_pages();
                return Ok(None);
            };
            pass2_counter += 1;
            let chunk_keys: Vec<SymbolKey> = chunk.iter().map(|(_, _, k)| k.clone()).collect();
            let mut adj_map = store
                .load_d1_bars_for_keys_chunk(&chunk_keys, Adjustment::Splits, None, 8_000)
                .map_err(|e| e.to_string())?;
            let mut raw_map = store
                .load_d1_bars_for_keys_chunk(&chunk_keys, Adjustment::Unadjusted, None, 8_000)
                .unwrap_or_default();

            let mut batch_inputs = Vec::with_capacity(chunk.len());
            for (ticker, exchange, sym_key) in chunk {
                let tk_key = sym_key.ticker();
                let Some(adj_bars) = adj_map.remove(&tk_key) else {
                    continue;
                };
                if adj_bars.len() < 40 {
                    continue;
                }
                let mut adj_candles: Vec<Candle> = adj_bars
                    .into_iter()
                    .map(|b| b.to_core_candle_unlabeled())
                    .collect();
                adj_candles.shrink_to_fit();
                let mut raw_candles: Vec<Candle> = raw_map
                    .remove(&tk_key)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|b| b.to_core_candle_unlabeled())
                    .collect();
                raw_candles.shrink_to_fit();

                let venue_limit_pct = match exchange.as_str() {
                    "UPCOM" => 0.15,
                    "HNX" => 0.10,
                    _ => 0.07,
                };

                let sym_upper = sym_key.symbol.to_ascii_uppercase();
                let mut qmv_real_by_ts = std::collections::HashMap::new();
                if let Some(pts) = preloaded_qmv_map.remove(&sym_upper) {
                    qmv_real_by_ts.reserve(pts.len());
                    for pt in pts {
                        let ts_sec = pt.timestamp_ms.div_euclid(1_000);
                        let stars_est = match (pt.tmc, pt.tma20, pt.tma50, pt.dspi) {
                            (Some(tmc), Some(t20), Some(t50), dspi_opt) => {
                                let mut sc = 0.0_f64;
                                if tmc > t20 {
                                    sc += 2.0;
                                }
                                if tmc > t50 {
                                    sc += 1.5;
                                }
                                if t20 >= t50 {
                                    sc += 1.0;
                                }
                                if dspi_opt.unwrap_or(0.0) > 0.0 {
                                    sc += 0.5;
                                }
                                Some(sc.clamp(0.0, 5.0))
                            }
                            _ => None,
                        };
                        let money_in = pt.tmc.zip(pt.tma20).is_some_and(|(tmc, t20)| tmc > t20);
                        qmv_real_by_ts.insert(
                            ts_sec,
                            sumi_core::backtest::QmvRealDailyObs {
                                tmc: pt.tmc,
                                tma20: pt.tma20,
                                tma50: pt.tma50,
                                dspi: pt.dspi,
                                mpicp_all: pt.mpicp_all,
                                trading_score: stars_est,
                                money_in_today: money_in,
                                reversal_up_t_plus: pt.dspi.is_some_and(|d| d > 0.0),
                            },
                        );
                    }
                    qmv_real_by_ts.shrink_to_fit();
                }

                let pit_fundamentals: Vec<sumi_core::backtest::PitFundamentalObs> =
                    pit_funda_by_sym.remove(&sym_key.symbol).unwrap_or_default();

                batch_inputs.push(sumi_core::backtest::AutonomousSymbolInput {
                    ticker: ticker.clone(),
                    symbol: sym_key.symbol.clone(),
                    exchange: exchange.clone(),
                    venue_limit_pct,
                    adjusted_candles: adj_candles,
                    raw_unadjusted_candles: raw_candles,
                    qmv_real_by_ts,
                    pit_fundamentals,
                });
            }
            drop(adj_map);
            drop(raw_map);
            Ok(Some(batch_inputs))
        },
    )?;

    store.shrink_sqlite_memory();
    drop(store);
    drop(pit_funda_by_sym);
    drop(preloaded_qmv_map);
    drop(candidate_hits);
    drop(vni_candles);
    if bridge_ok {
        sumi_yumeko_bridge::clear_bridge_runtime_caches();
    }
    sumi_data::release_unused_allocator_pages();
    Ok(sim)
}
