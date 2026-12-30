use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use sumi_data::{
    Adjustment, BarQueryMode, BarsRequest, CafeFImportConfig, CafeFImportSummary, CafeFImporter,
    CorporateEventMarker, DataSourceOrigin, Interval, LiveQuote, OhlcvBar, ParsedExpression,
    PrewarmConfig, PrewarmReportDto, ResolvedSymbol, SeriesKey, StoreStats, SymbolKey,
    SymbolSearchResult, VietnamPriceBand, VnFreshnessSummary, compute_rebased_comparison_series,
    default_priority_prewarm_tickers, evaluate_expression_ohlcv, is_synthetic_expression,
    parse_expression, prewarm_priority_universe, yumeko_data_dir,
};
use sumi_yumeko_bridge::ValuationQuarterDto;
use tauri::ipc::Channel;
use tauri::{AppHandle, Emitter, State};
use tracing::{debug, warn};

use crate::error::{DesktopError, DesktopResult};
use crate::state::{ActiveBarStream, ActiveQuoteStream, AppState};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VnBandLevels {
    pub venue: String,
    pub label: String,
    pub reference: f64,
    pub ceiling: f64,
    pub floor: f64,
    pub tick_size: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedSymbolResponse {
    pub symbol_info: ResolvedSymbol,
    pub last_price: Option<f64>,
    pub prev_close: Option<f64>,
    pub change: Option<f64>,
    pub change_percent: Option<f64>,
    pub volume: Option<f64>,
    pub vn_band: Option<VnBandLevels>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BarsPageResponse {
    pub bars: Vec<OhlcvBar>,
    pub has_older: bool,
    pub has_newer: bool,
    pub source: DataSourceOrigin,
    pub symbol_info: Option<ResolvedSymbol>,
    pub vn_band: Option<VnBandLevels>,
    pub replay_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveBarPayload {
    pub ticker: String,
    pub interval: String,
    pub bar: OhlcvBar,
    pub is_update: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchlistQuoteSnapshot {
    pub ticker: String,
    pub exchange: String,
    pub symbol: String,
    pub description: String,
    pub last_price: Option<f64>,
    pub prev_close: Option<f64>,
    pub open: Option<f64>,
    pub high: Option<f64>,
    pub low: Option<f64>,
    pub bid: Option<f64>,
    pub ask: Option<f64>,
    pub change: Option<f64>,
    pub change_percent: Option<f64>,
    pub volume: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rvol20: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avg_vol20: Option<f64>,
    pub price_precision: u32,
    pub vn_band: Option<VnBandLevels>,
    pub timestamp_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataStatusResponse {
    pub stats: StoreStats,
    pub offline_mode: bool,
    pub freshness: VnFreshnessSummary,
    pub data_dir: String,
    pub config_dir: String,
    pub yumeko_db_detected: bool,
    #[serde(default)]
    pub market_db_bytes: u64,
    #[serde(default)]
    pub workspace_db_bytes: u64,
    #[serde(default)]
    pub agent_memory_db_bytes: u64,
    #[serde(default)]
    pub vnindex_latest_date: Option<String>,
    #[serde(default)]
    pub pit_bctc_rows: usize,
    #[serde(default)]
    pub pit_bctc_latest_period: Option<String>,
    #[serde(default)]
    pub real_holdings_total: usize,
    #[serde(default)]
    pub real_holdings_dual_fresh: usize,
    #[serde(default)]
    pub desynced_holding_symbols: Vec<String>,
    #[serde(default)]
    pub real_transactions_count: usize,
    #[serde(default)]
    pub real_portfolio_synced_at_ms: Option<i64>,
    #[serde(default)]
    pub real_portfolio_borrowed_from_yumeko: bool,
    #[serde(default)]
    pub yumeko_qmv_latest_date: Option<String>,
    #[serde(default)]
    pub weekly_plan_week_id: Option<String>,
    #[serde(default)]
    pub weekly_plan_status: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PriorityMiniSyncReportDto {
    pub checked_symbols: usize,
    pub updated_splits_symbols: usize,
    pub updated_unadjusted_symbols: usize,
    pub updated_bars: usize,
    pub vnindex_latest_date: Option<String>,
    pub healed_post_dividend_bars: usize,
    pub elapsed_ms: u64,
    pub skipped_fresh: bool,
    pub updated_tickers: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncProgressPayload {
    pub scope: String,
    pub completed: usize,
    pub total: usize,
    pub current_ticker: String,
    pub updated_symbols: usize,
    pub updated_bars: usize,
    pub failed_symbols: usize,
    pub done: bool,
    #[serde(default)]
    pub vnindex_latest_date: Option<String>,
    #[serde(default)]
    pub synced_unadjusted_symbols: usize,
    #[serde(default)]
    pub healed_post_dividend_bars: usize,
    #[serde(default)]
    pub pit_bctc_rows_in_store: usize,
    #[serde(default)]
    pub note_vi: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VnUniverseSyncSummary {
    pub discovered_symbols: usize,
    pub upserted_symbols: usize,
    pub elapsed_ms: u64,
}

pub(crate) fn curated_catalog() -> Vec<SymbolSearchResult> {
    let entries: &[(&str, &str, &str, &str, &str, &str)] = &[
        ("HOSE", "FPT", "Công ty Cổ phần FPT", "stock", "VND", "VN"),
        (
            "HOSE",
            "VCB",
            "Ngân hàng TMCP Ngoại thương Việt Nam (Vietcombank)",
            "stock",
            "VND",
            "VN",
        ),
        ("HOSE", "HPG", "Tập đoàn Hòa Phát", "stock", "VND", "VN"),
        (
            "HOSE",
            "MWG",
            "Đầu tư Thế Giới Di Động",
            "stock",
            "VND",
            "VN",
        ),
        (
            "HOSE",
            "TCB",
            "Ngân hàng TMCP Kỹ thương Việt Nam (Techcombank)",
            "stock",
            "VND",
            "VN",
        ),
        (
            "HOSE",
            "MBB",
            "Ngân hàng TMCP Quân đội (MBBank)",
            "stock",
            "VND",
            "VN",
        ),
        ("HOSE", "SSI", "Chứng khoán SSI", "stock", "VND", "VN"),
        ("HOSE", "VHM", "Vinhomes JSC", "stock", "VND", "VN"),
        (
            "HOSE",
            "VNM",
            "Sữa Việt Nam (Vinamilk)",
            "stock",
            "VND",
            "VN",
        ),
        ("HOSE", "VIC", "Tập đoàn Vingroup", "stock", "VND", "VN"),
        ("HOSE", "ACB", "Ngân hàng TMCP Á Châu", "stock", "VND", "VN"),
        ("HOSE", "MSN", "Tập đoàn Masan", "stock", "VND", "VN"),
        (
            "HOSE",
            "VNINDEX",
            "Chỉ số VN-Index (HOSE)",
            "index",
            "VND",
            "VN",
        ),
        ("HOSE", "VN30", "Chỉ số VN30 (HOSE)", "index", "VND", "VN"),
        (
            "HNX",
            "VN30F1!",
            "Hợp đồng tương lai VN30 kỳ hạn gần nhất (VN30F1M)",
            "futures",
            "VND",
            "VN",
        ),
        ("HNX", "HNXINDEX", "Chỉ số HNX-Index", "index", "VND", "VN"),
        (
            "HNX",
            "SHS",
            "Chứng khoán Sài Gòn - Hà Nội",
            "stock",
            "VND",
            "VN",
        ),
        (
            "HNX",
            "PVS",
            "Dịch vụ Kỹ thuật Dầu khí Việt Nam",
            "stock",
            "VND",
            "VN",
        ),
        ("HNX", "CEO", "Tập đoàn C.E.O", "stock", "VND", "VN"),
        (
            "UPCOM",
            "ACV",
            "Tổng Công ty Cảng hàng không Việt Nam",
            "stock",
            "VND",
            "VN",
        ),
        ("UPCOM", "BSR", "Lọc hóa dầu Bình Sơn", "stock", "VND", "VN"),
        ("UPCOM", "MCH", "Hàng tiêu dùng Masan", "stock", "VND", "VN"),
        (
            "BINANCE",
            "BTCUSDT",
            "Bitcoin / TetherUS",
            "crypto",
            "USDT",
            "",
        ),
        (
            "BINANCE",
            "ETHUSDT",
            "Ethereum / TetherUS",
            "crypto",
            "USDT",
            "",
        ),
        (
            "BINANCE",
            "SOLUSDT",
            "Solana / TetherUS",
            "crypto",
            "USDT",
            "",
        ),
        ("BINANCE", "BNBUSDT", "BNB / TetherUS", "crypto", "USDT", ""),
        ("BINANCE", "XRPUSDT", "XRP / TetherUS", "crypto", "USDT", ""),
        ("NASDAQ", "AAPL", "Apple Inc.", "stock", "USD", "US"),
        ("NASDAQ", "NVDA", "NVIDIA Corporation", "stock", "USD", "US"),
        (
            "NASDAQ",
            "MSFT",
            "Microsoft Corporation",
            "stock",
            "USD",
            "US",
        ),
        ("AMEX", "SPY", "SPDR S&P 500 ETF Trust", "fund", "USD", "US"),
        (
            "FX_IDC",
            "USDVND",
            "US Dollar / Vietnamese Dong",
            "forex",
            "VND",
            "",
        ),
        ("OANDA", "XAUUSD", "Gold / US Dollar Spot", "cfd", "USD", ""),
    ];
    entries
        .iter()
        .map(|(ex, sym, desc, mt, curr, country)| SymbolSearchResult {
            ticker: format!("{ex}:{sym}"),
            exchange: (*ex).to_owned(),
            prefix: (*ex).to_owned(),
            symbol: (*sym).to_owned(),
            description: (*desc).to_owned(),
            market_type: (*mt).to_owned(),
            currency_code: (*curr).to_owned(),
            country_code: (*country).to_owned(),
            provider_id: "sumi_catalog".to_owned(),
            type_specs: Vec::new(),
        })
        .collect()
}

pub(crate) fn compute_vn_band_from_bars(
    symbol: &ResolvedSymbol,
    bars: &[OhlcvBar],
) -> Option<VnBandLevels> {
    let band = symbol.vn_price_band.clone().or_else(|| {
        VietnamPriceBand::infer(&symbol.exchange, &symbol.symbol, &symbol.market_type)
    })?;
    let reference = if bars.len() >= 2 {
        bars[bars.len() - 2].close
    } else {
        bars.last()?.close
    };
    if !reference.is_finite() || reference <= 0.0 {
        return None;
    }
    let (floor, ceiling) = band.ceiling_floor_for_reference(reference)?;
    let tick_size = symbol.tick_size_at(reference);
    Some(VnBandLevels {
        venue: band.venue_label,
        label: band.label,
        reference,
        ceiling,
        floor,
        tick_size,
    })
}

pub(crate) fn synthesize_fallback_symbol(key: &SymbolKey) -> ResolvedSymbol {
    let ex = key.exchange.as_str();
    if matches!(ex, "HOSE" | "HNX" | "UPCOM") {
        let is_index = key.symbol.contains("INDEX") || key.symbol == "VN30";
        return ResolvedSymbol::from_cafef_vn_ticker(&key.exchange, &key.symbol, is_index);
    }
    let is_crypto = matches!(ex, "BINANCE" | "OKX" | "BYBIT" | "COINBASE");
    let is_fx = matches!(ex, "FX_IDC" | "OANDA");
    let price_precision = if key.symbol == "USDVND" { 0 } else { 2 };
    ResolvedSymbol {
        ticker: key.ticker(),
        exchange: key.exchange.clone(),
        listed_exchange: key.exchange.clone(),
        symbol: key.symbol.clone(),
        description: format!("{} ({})", key.symbol, key.exchange),
        market_type: if is_crypto {
            "crypto".to_owned()
        } else if is_fx {
            "forex".to_owned()
        } else {
            "stock".to_owned()
        },
        currency: if is_crypto {
            "USDT".to_owned()
        } else {
            "USD".to_owned()
        },
        timezone: if is_crypto {
            "Etc/UTC".to_owned()
        } else {
            "America/New_York".to_owned()
        },
        session: if is_crypto {
            "24x7".to_owned()
        } else {
            "0930-1600".to_owned()
        },
        price_precision,
        volume_precision: if is_crypto { 4 } else { 0 },
        pricescale: 100,
        minmov: 1,
        minmove2: 0,
        tick_size: Some(0.01),
        variable_tick_size: String::new(),
        variable_tick_table: None,
        point_value: 1.0,
        delay_secs: 0,
        isin: String::new(),
        vn_price_band: None,
        exchange_venue: None,
        sector: None,
        industry: None,
        market_cap_basic: None,
        price_earnings_ttm: None,
        last_annual_eps: None,
        total_shares_outstanding: None,
        total_revenue: None,
        earnings_release_date: None,
        founded: None,
        business_description: None,
        icb_code: None,
        icb_name: None,
        qmv_sector: None,
        qmv_sector_group: None,
    }
}

pub(crate) fn synthesize_expression_symbol(parsed: &ParsedExpression) -> ResolvedSymbol {
    let is_ratio = parsed.canonical.contains('/');
    let precision = if is_ratio { 4 } else { 2 };
    let pricescale = if is_ratio { 10_000 } else { 100 };
    ResolvedSymbol {
        ticker: parsed.canonical.clone(),
        exchange: "EXPR".to_owned(),
        listed_exchange: "EXPR".to_owned(),
        symbol: parsed.canonical.clone(),
        description: format!("Biểu đồ Công thức Tổng hợp: {}", parsed.canonical),
        market_type: "spread".to_owned(),
        currency: if is_ratio {
            "RATIO".to_owned()
        } else {
            "PTS".to_owned()
        },
        timezone: "Asia/Ho_Chi_Minh".to_owned(),
        session: "0900-1500".to_owned(),
        price_precision: precision,
        volume_precision: 0,
        pricescale,
        minmov: 1,
        minmove2: 0,
        tick_size: Some(1.0 / (pricescale as f64)),
        variable_tick_size: String::new(),
        variable_tick_table: None,
        point_value: 1.0,
        delay_secs: 0,
        isin: String::new(),
        vn_price_band: None,
        exchange_venue: None,
        sector: None,
        industry: None,
        market_cap_basic: None,
        price_earnings_ttm: None,
        last_annual_eps: None,
        total_shares_outstanding: None,
        total_revenue: None,
        earnings_release_date: None,
        founded: None,
        business_description: None,
        icb_code: None,
        icb_name: None,
        qmv_sector: None,
        qmv_sector_group: None,
    }
}

pub(crate) async fn load_expression_bars(
    state: &AppState,
    parsed: &ParsedExpression,
    iv: Interval,
    adj: Adjustment,
    limit: usize,
    cutoff_ms: Option<i64>,
) -> DesktopResult<Vec<OhlcvBar>> {
    let svc = state.active_market_service();
    let fetch_limit = limit.clamp(200, 3_000);
    let mut series_map: HashMap<SymbolKey, Vec<OhlcvBar>> = HashMap::new();
    for sym in &parsed.symbols {
        let sk = SeriesKey::new(sym, iv, adj);
        let req = BarsRequest::init(sk, fetch_limit);
        let mut bars = match svc.get_bars_instant(&req).await {
            Ok(p) if !p.bars.is_empty() => p.bars,
            _ if !state.is_offline() => {
                svc.get_bars(&req).await.map(|p| p.bars).unwrap_or_default()
            }
            _ => Vec::new(),
        };
        if let Some(cut) = cutoff_ms {
            bars.retain(|b| b.timestamp <= cut);
        }
        series_map.insert(sym.clone(), bars);
    }
    Ok(evaluate_expression_ohlcv(parsed, &series_map))
}

fn matches_category(item: &SymbolSearchResult, category: Option<&str>) -> bool {
    let Some(cat) = category.map(|c| c.trim().to_ascii_lowercase()) else {
        return true;
    };
    if cat.is_empty() || cat == "all" {
        return true;
    }
    let ex = item.exchange.to_ascii_uppercase();
    let mt = item.market_type.to_ascii_lowercase();
    match cat.as_str() {
        "vn" => matches!(ex.as_str(), "HOSE" | "HNX" | "UPCOM"),
        "hose" => ex == "HOSE",
        "hnx" => ex == "HNX" && mt != "futures" && !item.symbol.starts_with("VN30F"),
        "upcom" => ex == "UPCOM",
        "derivatives" | "futures" => {
            mt == "futures" || item.symbol.starts_with("VN30F") || ex == "CME"
        }
        "crypto" => {
            mt == "crypto"
                || matches!(
                    ex.as_str(),
                    "BINANCE" | "OKX" | "BYBIT" | "COINBASE" | "KRAKEN"
                )
        }
        "global" | "international" => {
            !matches!(ex.as_str(), "HOSE" | "HNX" | "UPCOM")
                && mt != "crypto"
                && !matches!(
                    ex.as_str(),
                    "BINANCE" | "OKX" | "BYBIT" | "COINBASE" | "KRAKEN"
                )
        }
        _ => true,
    }
}

#[tauri::command]
pub async fn search_symbols(
    state: State<'_, AppState>,
    query: String,
    category: Option<String>,
    limit: Option<usize>,
) -> DesktopResult<Vec<SymbolSearchResult>> {
    search_symbols_inner(&state, query, category, limit).await
}

pub(crate) async fn search_symbols_inner(
    state: &AppState,
    query: String,
    category: Option<String>,
    limit: Option<usize>,
) -> DesktopResult<Vec<SymbolSearchResult>> {
    let max_items = limit.unwrap_or(40).clamp(1, 100);
    let q_trimmed = query.trim().to_owned();
    let q_upper = q_trimmed.to_ascii_uppercase();

    let cat_norm = category
        .as_deref()
        .map(|c| c.trim().to_ascii_lowercase())
        .unwrap_or_default();
    let exchange_filter = match cat_norm.as_str() {
        "hose" => Some("HOSE"),
        "hnx" => Some("HNX"),
        "upcom" => Some("UPCOM"),
        "crypto" => Some("BINANCE"),
        _ => None,
    };

    let (mut q_for_db, mut parsed_ex) = match q_trimmed.split_once(':') {
        Some((ex_part, sym_part)) if !ex_part.trim().is_empty() && !sym_part.trim().is_empty() => (
            sym_part.trim().to_owned(),
            Some(ex_part.trim().to_ascii_uppercase()),
        ),
        _ => (q_trimmed.clone(), None),
    };
    match q_for_db.to_ascii_uppercase().as_str() {
        "VN30F1M" | "VN301!" => {
            q_for_db = "VN30F1!".to_owned();
            if matches!(parsed_ex.as_deref(), Some("HOSE" | "HSX")) {
                parsed_ex = Some("HNX".to_owned());
            }
        }
        "VN30F2M" | "VN302!" => {
            q_for_db = "VN30F2!".to_owned();
            if matches!(parsed_ex.as_deref(), Some("HOSE" | "HSX")) {
                parsed_ex = Some("HNX".to_owned());
            }
        }
        _ => {}
    }
    let q_canonical = q_for_db.to_ascii_uppercase();

    let mut combined: Vec<SymbolSearchResult> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    // 1. Curated hits matching query + category (ensures Vietnamese descriptions & global/crypto quick picks).
    for item in curated_catalog() {
        if !matches_category(&item, category.as_deref()) {
            continue;
        }
        let sector_kw = sumi_data::vn_sector_search_keywords(&item.exchange, &item.symbol);
        let hit = q_trimmed.is_empty()
            || sumi_data::match_vi_symbol_search_tokens(
                &q_for_db,
                &item.symbol,
                &item.exchange,
                &item.ticker,
                &[&item.description, sector_kw],
            )
            .is_some();
        if hit && seen.insert(item.ticker.clone()) {
            combined.push(item);
        }
    }

    // 2. Local SQLite symbols (`1,500+` Vietnam equities/indices + cached remote symbols).
    let store = state.market_store.clone();
    let ex_for_db = exchange_filter.map(str::to_owned).or(parsed_ex);
    let q_for_local = q_for_db.clone();
    let local_hits = tokio::task::spawn_blocking(move || {
        store.search_local_symbols(&q_for_local, ex_for_db.as_deref(), max_items * 2)
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))??;

    for item in local_hits {
        if matches_category(&item, category.as_deref()) && seen.insert(item.ticker.clone()) {
            combined.push(item);
        }
    }

    // 3. Online TradingView fallback ONLY when local matches are sparse (`< 5`) OR the user
    //    explicitly targets global/crypto venues or `: / USDT / USD / BTC / ETH` (`[P1-WS-04b]`).
    let is_global_or_crypto_cat =
        matches!(cat_norm.as_str(), "crypto" | "global" | "international");
    let has_global_or_crypto_token = q_trimmed.contains(':')
        || q_upper.contains("USDT")
        || q_upper.contains("USD")
        || q_upper.contains("BTC")
        || q_upper.contains("ETH");
    let should_query_remote = !q_trimmed.is_empty()
        && !state.is_offline()
        && combined.len() < max_items
        && (combined.len() < 5 || is_global_or_crypto_cat || has_global_or_crypto_token);
    if should_query_remote {
        let svc = state.active_market_service();
        if let Ok(remote) = svc
            .search_symbols(&q_trimmed, exchange_filter, max_items)
            .await
        {
            for item in remote {
                if matches_category(&item, category.as_deref()) && seen.insert(item.ticker.clone())
                {
                    combined.push(item);
                }
            }
        }
    }

    // Rank exact symbol match first, then prefix match, then domestic VN venues (`HOSE` > `HNX` > `UPCOM`)
    // strictly ahead of foreign venues (`EUROTLX`, `SET`, etc.), then VN30/QMV60 bluechip & active coverage!
    if !q_upper.is_empty() {
        let indexed: Vec<(usize, SymbolSearchResult)> = combined.into_iter().enumerate().collect();
        let mut sorted = indexed;
        sorted.sort_by(|(idx_a, a), (idx_b, b)| {
            let match_rank = |item: &SymbolSearchResult| -> u8 {
                let sym_up = item.symbol.to_ascii_uppercase();
                let tk_up = item.ticker.to_ascii_uppercase();
                if sym_up == q_upper
                    || tk_up == q_upper
                    || (!q_canonical.is_empty() && sym_up == q_canonical)
                {
                    0
                } else if sym_up.starts_with(&q_upper)
                    || (!q_canonical.is_empty() && sym_up.starts_with(&q_canonical))
                {
                    1
                } else if tk_up.starts_with(&q_upper) {
                    2
                } else {
                    3
                }
            };
            let venue_rank = |item: &SymbolSearchResult| -> u8 {
                match item.exchange.to_ascii_uppercase().as_str() {
                    "HOSE" => 0,
                    "HNX" => 1,
                    "UPCOM" => 2,
                    _ => 3,
                }
            };
            let bluechip_rank = |item: &SymbolSearchResult| -> u8 {
                if matches!(
                    item.exchange.to_ascii_uppercase().as_str(),
                    "HOSE" | "HNX" | "UPCOM"
                ) {
                    sumi_data::vn_bluechip_search_rank(&item.symbol)
                } else {
                    4
                }
            };
            let ma = match_rank(a);
            let mb = match_rank(b);
            let va = venue_rank(a);
            let vb = venue_rank(b);
            let ba = bluechip_rank(a);
            let bb = bluechip_rank(b);
            ma.cmp(&mb)
                .then_with(|| va.cmp(&vb))
                .then_with(|| ba.cmp(&bb))
                .then_with(|| {
                    if ba >= 3 && a.provider_id == "local_cache" && b.provider_id == "local_cache" {
                        idx_a.cmp(idx_b)
                    } else {
                        a.symbol.cmp(&b.symbol)
                    }
                })
        });
        combined = sorted.into_iter().map(|(_, item)| item).collect();
    }

    combined.truncate(max_items);
    Ok(combined)
}

#[tauri::command]
pub async fn resolve_symbol(
    state: State<'_, AppState>,
    ticker: String,
) -> DesktopResult<ResolvedSymbolResponse> {
    // Wave 5: True Blind Replay Drill symbol alias resolution (zero spoiler!)
    {
        let rg = state.replay.lock().await;
        if let Some(rt) = rg.as_ref()
            && rt.controller.is_active()
            && let Some(ref bd) = rt.blind_drill
            && bd.enabled
            && !bd.revealed
            && (bd.alias_code == ticker || rt.ticker.eq_ignore_ascii_case(&ticker))
        {
            let idx = rt
                .controller
                .base_cursor_index
                .min(rt.base_bars.len().saturating_sub(1));
            let last = rt.base_bars.get(idx);
            let prev = idx.checked_sub(1).and_then(|i| rt.base_bars.get(i));
            let (last_price, prev_close, change, change_percent, volume) = match (prev, last) {
                (Some(p), Some(l)) => {
                    let chg = l.close - p.close;
                    let pct = if p.close.abs() > 1e-9 {
                        (chg / p.close) * 100.0
                    } else {
                        0.0
                    };
                    (
                        Some(l.close),
                        Some(p.close),
                        Some(chg),
                        Some(pct),
                        Some(l.volume),
                    )
                }
                (None, Some(l)) => (
                    Some(l.close),
                    Some(l.open),
                    Some(l.close - l.open),
                    Some(0.0),
                    Some(l.volume),
                ),
                _ => (None, None, None, None, None),
            };
            let display = if bd.revealed {
                rt.ticker.clone()
            } else {
                bd.alias_code.clone()
            };
            let mut blind_sym = synthesize_fallback_symbol(&SymbolKey {
                exchange: "BLIND".to_owned(),
                symbol: display.clone(),
            });
            blind_sym.ticker = display.clone();
            blind_sym.description = if bd.revealed {
                format!("Blind Drill — {} (Cắt {})", bd.real_ticker, bd.cut_date)
            } else {
                "Chế độ Luyện Mù — Giá đã chuẩn hóa về 100.00".to_owned()
            };
            blind_sym.currency = "IDX".to_owned();
            blind_sym.timezone = "Asia/Ho_Chi_Minh".to_owned();
            return Ok(ResolvedSymbolResponse {
                symbol_info: blind_sym,
                last_price,
                prev_close,
                change,
                change_percent,
                volume,
                vn_band: None,
            });
        }
    }

    if is_synthetic_expression(&ticker) {
        let parsed = parse_expression(&ticker)?;
        let resolved = synthesize_expression_symbol(&parsed);
        let bars =
            load_expression_bars(&state, &parsed, Interval::D1, Adjustment::Splits, 60, None)
                .await?;
        let (last_price, prev_close, change, change_percent, volume) = match bars.as_slice() {
            [.., prev, last] => {
                let chg = last.close - prev.close;
                let pct = if prev.close.abs() > 1e-9 {
                    (chg / prev.close) * 100.0
                } else {
                    0.0
                };
                (
                    Some(last.close),
                    Some(prev.close),
                    Some(chg),
                    Some(pct),
                    Some(last.volume),
                )
            }
            [only] => (
                Some(only.close),
                Some(only.open),
                Some(only.close - only.open),
                Some(0.0),
                Some(only.volume),
            ),
            [] => (None, None, None, None, None),
        };
        return Ok(ResolvedSymbolResponse {
            symbol_info: resolved,
            last_price,
            prev_close,
            change,
            change_percent,
            volume,
            vn_band: None,
        });
    }

    let key = SymbolKey::parse(&ticker)?;
    let svc = state.active_market_service();
    let resolved = match svc.resolve_symbol(&key).await {
        Ok(info) => info,
        Err(_) => synthesize_fallback_symbol(&key),
    };

    // Query latest 2 daily bars from cache for instant reference price & VN ceiling/floor band.
    let series_d1 = SeriesKey::new(&key, Interval::D1, Adjustment::Splits);
    let latest_bars = svc
        .get_bars_instant(&BarsRequest::init(series_d1, 2))
        .await
        .map(|p| p.bars)
        .unwrap_or_default();

    let (last_price, prev_close, change, change_percent, volume) = match latest_bars.as_slice() {
        [.., prev, last] => {
            let chg = last.close - prev.close;
            let pct = if prev.close.abs() > 1e-9 {
                (chg / prev.close) * 100.0
            } else {
                0.0
            };
            (
                Some(last.close),
                Some(prev.close),
                Some(chg),
                Some(pct),
                Some(last.volume),
            )
        }
        [only] => (
            Some(only.close),
            Some(only.open),
            Some(only.close - only.open),
            if only.open.abs() > 1e-9 {
                Some(((only.close - only.open) / only.open) * 100.0)
            } else {
                Some(0.0)
            },
            Some(only.volume),
        ),
        [] => (None, None, None, None, None),
    };

    let vn_band = compute_vn_band_from_bars(&resolved, &latest_bars);
    Ok(ResolvedSymbolResponse {
        symbol_info: resolved,
        last_price,
        prev_close,
        change,
        change_percent,
        volume,
        vn_band,
    })
}

fn is_vn_cash_equity(sym: &SymbolKey) -> bool {
    if !matches!(sym.exchange.as_str(), "HOSE" | "HNX" | "UPCOM") {
        return false;
    }
    let s = sym.symbol.to_ascii_uppercase();
    !ResolvedSymbol::is_vn_market_index_symbol(&s)
        && !s.starts_with("VN30")
        && !s.ends_with("F1!")
        && !sumi_data::cafef_importer::is_vn_covered_warrant_ticker(&s)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn get_bars<R: tauri::Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    ticker: String,
    interval: String,
    mode: String,
    timestamp: Option<i64>,
    limit: Option<usize>,
    adjustment: Option<String>,
    as_of_date: Option<String>,
) -> DesktopResult<BarsPageResponse> {
    let iv: Interval = interval.parse()?;
    let adj: Adjustment = adjustment
        .as_deref()
        .map(str::parse)
        .transpose()?
        .unwrap_or(Adjustment::Splits);
    let page_limit = limit.unwrap_or(300).clamp(1, 8_000);

    // Wave 5/6: True Blind Replay Drill bar serving BEFORE `SymbolKey::parse` (only while unrevealed!).
    // Once revealed, `rt.base_bars` holds real VND bars so normal symbol resolution + VN bands apply cleanly.
    {
        let mut replay_guard = state.replay.lock().await;
        if let Some(rt) = replay_guard.as_mut()
            && rt.controller.is_active()
            && let Some(ref bd) = rt.blind_drill
            && bd.enabled
            && !bd.revealed
            && (bd.alias_code == ticker || rt.ticker.eq_ignore_ascii_case(&ticker))
        {
            let visible = rt.materialize_bars(iv, &state.market_store);
            let mode_lower = mode.to_ascii_lowercase();
            let bars: Vec<OhlcvBar> = match mode_lower.as_str() {
                "forward" => {
                    let before = timestamp.unwrap_or(i64::MAX);
                    let older: Vec<OhlcvBar> = visible
                        .iter()
                        .copied()
                        .filter(|b| b.timestamp < before)
                        .collect();
                    let start = older.len().saturating_sub(page_limit);
                    older[start..].to_vec()
                }
                "backward" => Vec::new(),
                _ => {
                    let start = visible.len().saturating_sub(page_limit);
                    visible[start..].to_vec()
                }
            };
            let has_older = bars
                .first()
                .and_then(|first| visible.first().map(|v| first.timestamp > v.timestamp))
                .unwrap_or(false);
            let display = if bd.revealed {
                rt.ticker.clone()
            } else {
                bd.alias_code.clone()
            };
            let mut blind_sym = synthesize_fallback_symbol(&SymbolKey {
                exchange: "BLIND".to_owned(),
                symbol: display.clone(),
            });
            blind_sym.ticker = display.clone();
            blind_sym.description = "Blind Drill (Normalized 100.00)".to_owned();
            blind_sym.currency = "IDX".to_owned();
            blind_sym.timezone = "Asia/Ho_Chi_Minh".to_owned();
            return Ok(BarsPageResponse {
                bars,
                has_older,
                has_newer: false,
                source: DataSourceOrigin::CacheHit,
                symbol_info: Some(blind_sym),
                vn_band: None,
                replay_active: true,
            });
        }
    }

    // Synthetic arithmetic ratio/spread expressions (`HOSE:SSI / HOSE:VNINDEX`, `HNX:VN30F1! - HOSE:VN30`, etc.)
    if is_synthetic_expression(&ticker) {
        let parsed = parse_expression(&ticker)?;
        let pit_cut_ms = as_of_date
            .as_deref()
            .map(str::trim)
            .and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
            .and_then(|d| d.and_hms_opt(23, 59, 59))
            .map(|dt| dt.and_utc().timestamp_millis());
        let replay_cut_ms = {
            let guard = state.replay.lock().await;
            guard
                .as_ref()
                .filter(|rt| rt.controller.is_active())
                .and_then(|rt| rt.controller.cutoff_timestamp(&rt.base_candles))
                .map(|ts| ts.saturating_mul(1_000))
        };
        let eff_cut = match (pit_cut_ms, replay_cut_ms) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let all_bars =
            load_expression_bars(&state, &parsed, iv, adj, page_limit.max(800), eff_cut).await?;
        let mode_lower = mode.to_ascii_lowercase();
        let bars: Vec<OhlcvBar> = match mode_lower.as_str() {
            "forward" => {
                let before = timestamp.unwrap_or(i64::MAX);
                let older: Vec<OhlcvBar> = all_bars
                    .iter()
                    .copied()
                    .filter(|b| b.timestamp < before)
                    .collect();
                let start = older.len().saturating_sub(page_limit);
                older[start..].to_vec()
            }
            "backward" => {
                let after = timestamp.unwrap_or(i64::MIN);
                all_bars
                    .iter()
                    .copied()
                    .filter(|b| b.timestamp > after)
                    .take(page_limit)
                    .collect()
            }
            _ => {
                let start = all_bars.len().saturating_sub(page_limit);
                all_bars[start..].to_vec()
            }
        };
        let has_older = bars
            .first()
            .and_then(|first| all_bars.first().map(|v| first.timestamp > v.timestamp))
            .unwrap_or(false);
        let has_newer = bars
            .last()
            .and_then(|last| all_bars.last().map(|v| last.timestamp < v.timestamp))
            .unwrap_or(false);
        return Ok(BarsPageResponse {
            bars,
            has_older,
            has_newer,
            source: DataSourceOrigin::CacheHit,
            symbol_info: Some(synthesize_expression_symbol(&parsed)),
            vn_band: None,
            replay_active: replay_cut_ms.is_some(),
        });
    }

    let sym = SymbolKey::parse(&ticker)?;

    // Causal Multi-Timeframe Bar Replay guard (`DEF-001`, `BUG-040`):
    // If Replay is active on this ticker (on ANY timeframe!), materialize causally up to cutoff
    // so higher-TF panes (e.g. `4h` alongside `1h`) NEVER leak future candles!
    {
        let mut replay_guard = state.replay.lock().await;
        if let Some(rt) = replay_guard.as_mut()
            && rt.controller.is_active()
            && rt.ticker.eq_ignore_ascii_case(&sym.ticker())
        {
            if !rt.tracked_intervals.contains(&iv) {
                rt.tracked_intervals.push(iv);
                rt.tracked_intervals.sort_by_key(|i| i.duration_ms());
            }
            let visible = rt.materialize_bars(iv, &state.market_store);
            let mode_lower = mode.to_ascii_lowercase();
            let bars: Vec<OhlcvBar> = match mode_lower.as_str() {
                "forward" => {
                    let before = timestamp.unwrap_or(i64::MAX);
                    let older: Vec<OhlcvBar> = visible
                        .iter()
                        .copied()
                        .filter(|b| b.timestamp < before)
                        .collect();
                    let start = older.len().saturating_sub(page_limit);
                    older[start..].to_vec()
                }
                "backward" => Vec::new(),
                _ => {
                    let start = visible.len().saturating_sub(page_limit);
                    visible[start..].to_vec()
                }
            };
            let has_older = bars
                .first()
                .and_then(|first| visible.first().map(|v| first.timestamp > v.timestamp))
                .unwrap_or(false);
            let sym_info = state
                .market_store
                .get_symbol(&sym)
                .ok()
                .flatten()
                .map(|(s, _)| s)
                .unwrap_or_else(|| synthesize_fallback_symbol(&sym));
            let vn_band = if mode_lower == "init" {
                compute_vn_band_from_bars(&sym_info, &visible)
            } else {
                None
            };
            return Ok(BarsPageResponse {
                bars,
                has_older,
                has_newer: false,
                source: DataSourceOrigin::CacheHit,
                symbol_info: Some(sym_info),
                vn_band,
                replay_active: true,
            });
        }
    }

    let series = SeriesKey::new(&sym, iv, adj);
    let query_mode = match mode.to_ascii_lowercase().as_str() {
        "forward" => BarQueryMode::Forward {
            before_ms: timestamp.ok_or_else(|| {
                DesktopError::Validation("forward pagination requires timestamp".to_owned())
            })?,
        },
        "backward" => BarQueryMode::Backward {
            after_ms: timestamp.ok_or_else(|| {
                DesktopError::Validation("backward pagination requires timestamp".to_owned())
            })?,
        },
        _ => BarQueryMode::Init,
    };

    let svc = state.active_market_service();
    let req = BarsRequest {
        key: series.clone(),
        mode: query_mode,
        limit: page_limit,
    };

    let (mut page, needs_revalidation) = match svc.get_bars_stale_while_revalidate(&req).await {
        Ok(swr) => (swr.page, swr.needs_revalidation),
        Err(err) => {
            warn!(ticker = %sym, %interval, error = %err, "get_bars SWR failed; falling back to instant cache");
            (svc.get_bars_instant(&req).await?, false)
        }
    };

    // Decision #3 — OHLCV Priority & PIT Lock Mode (`dnse_real` + `sumi_market.db` long-history stitch):
    // - When `as_of_date` is locked (Yumeko PIT mode) on `1D` (`splits`): prioritize verified `dnse_real`
    //   bars from Yumeko (`kVND -> VND` via Scale Guard), stitching older `sumi_market.db` bars prior to
    //   the DNSE window so MA200/AFC stay intact, and clip strictly `<= as_of_date`!
    // - In normal mode (`as_of_date = None`), if `dnse_real` has fresher `1D` bars than local cache (or offline),
    //   transparently append those fresher bars.
    let pit_as_of = as_of_date
        .as_deref()
        .map(str::trim)
        .filter(|s| s.len() == 10 && chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok())
        .map(ToOwned::to_owned);
    if iv == Interval::D1 && adj == Adjustment::Splits && matches!(query_mode, BarQueryMode::Init) {
        let ticker_clone = sym.ticker();
        let pit_clone = pit_as_of.clone();
        let dnse_opt = tokio::task::spawn_blocking(move || {
            let bridge = sumi_yumeko_bridge::YumekoReadOnlyBridge::discover_default();
            bridge
                .load_dnse_ohlcv_series(&ticker_clone, pit_clone.as_deref())
                .ok()
                .flatten()
        })
        .await
        .ok()
        .flatten();

        if let Some(dnse) = dnse_opt
            && !dnse.sumi_bars.is_empty()
        {
            if pit_as_of.is_some() {
                let first_dnse_ts = dnse.sumi_bars.first().unwrap().timestamp;
                let mut stitched: Vec<OhlcvBar> = page
                    .bars
                    .into_iter()
                    .filter(|b| b.timestamp < first_dnse_ts)
                    .collect();
                stitched.extend(dnse.sumi_bars);
                let start = stitched.len().saturating_sub(page_limit);
                page.bars = stitched[start..].to_vec();
            } else if let Some(last_dnse) = dnse.sumi_bars.last()
                && page
                    .bars
                    .last()
                    .is_none_or(|b| last_dnse.timestamp > b.timestamp)
            {
                let last_local = page.bars.last().map_or(i64::MIN, |b| b.timestamp);
                page.bars.extend(
                    dnse.sumi_bars
                        .into_iter()
                        .filter(|b| b.timestamp > last_local),
                );
                let start = page.bars.len().saturating_sub(page_limit);
                if start > 0 {
                    page.bars.drain(..start);
                }
            }
        }
    }

    if let Some(ref cut_str) = pit_as_of
        && let Ok(cut_date) = chrono::NaiveDate::parse_from_str(cut_str, "%Y-%m-%d")
        && let Some(cut_dt) = cut_date.and_hms_opt(23, 59, 59)
    {
        let cut_ms = cut_dt.and_utc().timestamp_millis();
        page.bars.retain(|b| b.timestamp <= cut_ms);
    }

    // Non-blocking Stale-While-Revalidate + On-Demand `1D Unadjusted` Tail-Desync Self-Heal (`Upg-2`):
    // Skip background live network ticks when offline, during Replay (returned above), or while PIT `as_of_date` is locked!
    let is_init_d1_live = matches!(query_mode, BarQueryMode::Init)
        && iv == Interval::D1
        && !state.is_offline()
        && pit_as_of.is_none();
    let splits_latest_ms = page.bars.last().map(|b| b.timestamp);
    let tail_has_live_gap = is_init_d1_live
        && matches!(sym.exchange.as_str(), "HOSE" | "HNX" | "UPCOM")
        && page.bars.len() >= 2
        && sumi_data::count_missing_vn_sessions(
            page.bars[page.bars.len() - 2].timestamp,
            page.bars[page.bars.len() - 1].timestamp,
        ) >= 2
        && state
            .market_store
            .series_meta(&series)
            .ok()
            .flatten()
            .is_some_and(|m| m.source == "tradingview_live");
    let unadj_series = SeriesKey::new(&sym, Interval::D1, Adjustment::Unadjusted);
    let unadj_needs_sync =
        is_init_d1_live && is_vn_cash_equity(&sym) && adj == Adjustment::Splits && {
            let u_meta = state.market_store.series_meta(&unadj_series).ok().flatten();
            match (u_meta, splits_latest_ms) {
                (None, _) => true,
                (Some(m), Some(s_ts)) => m.latest_ms < s_ts,
                (Some(_), None) => needs_revalidation,
            }
        };

    if (needs_revalidation || tail_has_live_gap || unadj_needs_sync)
        && !state.is_offline()
        && pit_as_of.is_none()
    {
        let bg_svc = svc.clone();
        let bg_series = series.clone();
        let bg_unadj_series = unadj_series.clone();
        let bg_tx = state.bar_updates_tx.clone();
        let bg_store = state.market_store.clone();
        let bg_screener_cache = std::sync::Arc::clone(&state.screener_cache);
        let bg_app = app.clone();
        let ticker_norm = sym.ticker();
        let iv_str = iv.as_str().to_owned();
        let do_primary_swr = needs_revalidation || tail_has_live_gap;
        let primary_swr_limit = if tail_has_live_gap {
            page_limit.max(200)
        } else {
            page_limit
        };
        let is_direct_unadj_d1 =
            iv == Interval::D1 && adj == Adjustment::Unadjusted && is_vn_cash_equity(&sym);

        tokio::spawn(async move {
            let mut splits_advanced = false;
            let mut gap_healed = false;
            if do_primary_swr {
                match bg_svc
                    .revalidate_series(&bg_series, primary_swr_limit)
                    .await
                {
                    Ok(delta_bars) => {
                        if tail_has_live_gap {
                            gap_healed = true;
                        }
                        if !delta_bars.is_empty() {
                            splits_advanced = true;
                        }
                        for bar in delta_bars {
                            let _ = bg_tx.send(LiveBarPayload {
                                ticker: ticker_norm.clone(),
                                interval: iv_str.clone(),
                                bar,
                                is_update: true,
                            });
                        }
                    }
                    Err(err) => {
                        debug!(series = %bg_series, error = %err, "background SWR revalidation skipped");
                    }
                }
            }

            let should_sync_unadj = unadj_needs_sync
                || ((splits_advanced || gap_healed)
                    && iv == Interval::D1
                    && adj == Adjustment::Splits
                    && is_vn_cash_equity(&bg_series.symbol_key()));

            if should_sync_unadj {
                match bg_svc.revalidate_series(&bg_unadj_series, 200).await {
                    Ok(_) => {
                        let st_heal = bg_store.clone();
                        let mut healed = tokio::task::spawn_blocking(move || {
                            st_heal.heal_post_dividend_spliced_series().unwrap_or(0)
                        })
                        .await
                        .unwrap_or(0);
                        if gap_healed {
                            healed = healed.max(1);
                        }
                        if healed > 0 {
                            bg_svc.invalidate_ram_cache();
                            crate::state::bump_rrg_cache_epoch();
                        }
                        if let Ok(mut guard) = bg_screener_cache.write() {
                            guard.invalidate_single_symbol_preserving_breadth(
                                &bg_unadj_series.symbol_key(),
                            );
                        }
                        let _ = bg_app.emit(
                            "sumi://unadjusted-synced",
                            serde_json::json!({
                                "ticker": ticker_norm,
                                "healedSplitsBars": healed,
                            }),
                        );
                    }
                    Err(err) => {
                        debug!(series = %bg_unadj_series, error = %err, "background Unadjusted tail-desync heal skipped");
                    }
                }
            } else if do_primary_swr && (is_direct_unadj_d1 || gap_healed) {
                let st_heal = bg_store.clone();
                let mut healed = tokio::task::spawn_blocking(move || {
                    st_heal.heal_post_dividend_spliced_series().unwrap_or(0)
                })
                .await
                .unwrap_or(0);
                if gap_healed {
                    healed = healed.max(1);
                }
                if healed > 0 {
                    bg_svc.invalidate_ram_cache();
                    crate::state::bump_rrg_cache_epoch();
                }
                if let Ok(mut guard) = bg_screener_cache.write() {
                    guard.invalidate_single_symbol_preserving_breadth(&bg_series.symbol_key());
                }
                let _ = bg_app.emit(
                    "sumi://unadjusted-synced",
                    serde_json::json!({
                        "ticker": ticker_norm,
                        "healedSplitsBars": healed,
                    }),
                );
            }
        });
    }

    let sym_info = page
        .symbol_info
        .clone()
        .unwrap_or_else(|| synthesize_fallback_symbol(&sym));

    // Compute Vietnam price band ONLY for `init` loads (`BUG-005`: forward historical pagination must
    // never overwrite today's live Ceiling/Reference/Floor band!).
    let vn_band = if matches!(query_mode, BarQueryMode::Init) {
        let d1_bars = if iv == Interval::D1 && !page.bars.is_empty() {
            page.bars.clone()
        } else {
            svc.get_bars_instant(&BarsRequest::init(
                SeriesKey::new(&sym, Interval::D1, adj),
                2,
            ))
            .await
            .map(|p| p.bars)
            .unwrap_or_default()
        };
        compute_vn_band_from_bars(&sym_info, &d1_bars)
    } else {
        None
    };

    Ok(BarsPageResponse {
        bars: page.bars,
        has_older: page.has_older,
        has_newer: page.has_newer,
        source: page.source,
        symbol_info: Some(sym_info),
        vn_band,
        replay_active: false,
    })
}

#[tauri::command]
pub async fn subscribe_bars(
    app: AppHandle,
    state: State<'_, AppState>,
    stream_id: String,
    ticker: String,
    interval: String,
    adjustment: Option<String>,
    on_bar: Channel<LiveBarPayload>,
) -> DesktopResult<bool> {
    // Bump monotonic generation and tear down any existing stream for this slot (`BUG-012` race guard!).
    let my_gen = {
        let mut gens = state.bar_stream_generations.lock().await;
        let entry = gens.entry(stream_id.clone()).or_insert(0);
        *entry = entry.saturating_add(1);
        *entry
    };
    let prev_stream = {
        let mut guard = state.bar_streams.lock().await;
        guard.remove(&stream_id)
    };
    if let Some(stream) = prev_stream {
        let _ = stream.cancel_tx.send(());
        stream.forwarder.abort();
    }

    if state.is_offline() || is_synthetic_expression(&ticker) {
        return Ok(false);
    }

    let sym = SymbolKey::parse(&ticker)?;
    let iv: Interval = interval.parse()?;
    let adj: Adjustment = adjustment
        .as_deref()
        .map(str::parse)
        .transpose()?
        .unwrap_or(Adjustment::Splits);
    let series = SeriesKey::new(&sym, iv, adj);
    let svc = state.active_market_service();

    let is_vn_d1_equity = iv == Interval::D1 && is_vn_cash_equity(&sym);
    let mut last_synced_unadj_day_ms = if is_vn_d1_equity {
        state
            .market_store
            .series_meta(&SeriesKey::new(&sym, Interval::D1, Adjustment::Unadjusted))
            .ok()
            .flatten()
            .map_or(0, |m| m.latest_ms)
    } else {
        i64::MAX
    };
    let sym_for_unadj = sym.clone();
    let app_for_stream = app.clone();

    let (cancel_tx, mut cancel_rx) = tokio::sync::oneshot::channel::<()>();
    let ticker_norm = sym.ticker();
    let iv_str = iv.as_str().to_owned();
    let mut swr_rx = state.bar_updates_tx.subscribe();
    let stream_id_log = stream_id.clone();

    let forwarder = tokio::spawn(async move {
        // Connect upstream TradingView WS in the background while immediately forwarding any
        // Stale-While-Revalidate delta bars so `subscribe_bars` returns in < 0.2ms!
        let connect_fut = svc.subscribe_bars_with_archival(series.clone());
        tokio::pin!(connect_fut);

        let mut live_pair: Option<(sumi_data::BarSubscription, tokio::task::JoinHandle<()>)> = None;

        // Phase 1: Wait for either WS connection, SWR update, or cancellation.
        loop {
            tokio::select! {
                _ = &mut cancel_rx => {
                    debug!(%ticker_norm, %iv_str, "bar stream cancelled before WS handshake completed");
                    return;
                }
                swr_ev = swr_rx.recv() => {
                    match swr_ev {
                        Ok(payload)
                            if payload.ticker.eq_ignore_ascii_case(&ticker_norm)
                                && payload.interval == iv_str =>
                        {
                            if on_bar.send(payload).is_err() {
                                return;
                            }
                        }
                        Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }
                ws_res = &mut connect_fut => {
                    match ws_res {
                        Ok(pair) => {
                            live_pair = Some(pair);
                        }
                        Err(err) => {
                            warn!(stream_id = %stream_id_log, %ticker_norm, %iv_str, error = %err, "live WS bar subscription unavailable; keeping SWR bar channel active");
                        }
                    }
                    break;
                }
            }
        }

        // Phase 2: Forward both live WS ticks and SWR delta updates until cancelled.
        if let Some((mut bar_sub, archiver)) = live_pair {
            loop {
                tokio::select! {
                    _ = &mut cancel_rx => {
                        debug!(%ticker_norm, %iv_str, "bar stream cancelled by frontend");
                        break;
                    }
                    swr_ev = swr_rx.recv() => {
                        match swr_ev {
                            Ok(payload)
                                if payload.ticker.eq_ignore_ascii_case(&ticker_norm)
                                    && payload.interval == iv_str =>
                            {
                                if on_bar.send(payload).is_err() {
                                    break;
                                }
                            }
                            Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                            Err(tokio::sync::broadcast::error::RecvError::Closed) => {}
                        }
                    }
                    maybe_ev = bar_sub.recv() => {
                        let Some(ev) = maybe_ev else { break; };
                        if is_vn_d1_equity && ev.bar.timestamp > last_synced_unadj_day_ms {
                            last_synced_unadj_day_ms = ev.bar.timestamp;
                            let bg_svc = svc.clone();
                            let unadj_key = SeriesKey::new(
                                &sym_for_unadj,
                                Interval::D1,
                                Adjustment::Unadjusted,
                            );
                            let tk_emit = ticker_norm.clone();
                            let bg_app = app_for_stream.clone();
                            tokio::spawn(async move {
                                if bg_svc.revalidate_series(&unadj_key, 5).await.is_ok() {
                                    let _ = bg_app.emit(
                                        "sumi://unadjusted-synced",
                                        serde_json::json!({
                                            "ticker": tk_emit,
                                            "healedSplitsBars": 0_usize,
                                        }),
                                    );
                                }
                            });
                        }
                        let payload = LiveBarPayload {
                            ticker: ticker_norm.clone(),
                            interval: iv_str.clone(),
                            bar: ev.bar,
                            is_update: ev.is_update,
                        };
                        if on_bar.send(payload).is_err() {
                            break;
                        }
                    }
                }
            }
            bar_sub.unsubscribe().await;
            archiver.abort();
        } else {
            // Keep forwarding background SWR updates even when live WS failed.
            loop {
                tokio::select! {
                    _ = &mut cancel_rx => break,
                    swr_ev = swr_rx.recv() => {
                        match swr_ev {
                            Ok(payload)
                                if payload.ticker.eq_ignore_ascii_case(&ticker_norm)
                                    && payload.interval == iv_str =>
                            {
                                if on_bar.send(payload).is_err() {
                                    break;
                                }
                            }
                            Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                            Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                        }
                    }
                }
            }
        }
    });

    // Re-check monotonic generation under lock so an interleaved `unsubscribe_bars` never leaves a zombie stream (`BUG-012`).
    let still_current = {
        let gens = state.bar_stream_generations.lock().await;
        gens.get(&stream_id).copied() == Some(my_gen)
    };
    if !still_current {
        let _ = cancel_tx.send(());
        forwarder.abort();
        return Ok(false);
    }

    let mut guard = state.bar_streams.lock().await;
    if let Some(old) = guard.insert(
        stream_id,
        ActiveBarStream {
            cancel_tx,
            forwarder,
        },
    ) {
        let _ = old.cancel_tx.send(());
        old.forwarder.abort();
    }
    Ok(true)
}

async fn unsubscribe_bars_inner(state: &AppState, stream_id: &str) {
    {
        let mut gens = state.bar_stream_generations.lock().await;
        let entry = gens.entry(stream_id.to_owned()).or_insert(0);
        *entry = entry.saturating_add(1);
    }
    let existing = {
        let mut guard = state.bar_streams.lock().await;
        guard.remove(stream_id)
    };
    if let Some(stream) = existing {
        let _ = stream.cancel_tx.send(());
        stream.forwarder.abort();
    }
}

#[tauri::command]
pub async fn unsubscribe_bars(state: State<'_, AppState>, stream_id: String) -> DesktopResult<()> {
    unsubscribe_bars_inner(&state, &stream_id).await;
    Ok(())
}

#[tauri::command]
pub async fn subscribe_quotes(
    state: State<'_, AppState>,
    tickers: Vec<String>,
    on_quote: Channel<LiveQuote>,
) -> DesktopResult<bool> {
    unsubscribe_quotes_inner(&state).await;

    if state.is_offline() {
        return Ok(false);
    }

    // Union requested Watchlist tickers with all `armed` alert tickers so alerts on symbols
    // outside the currently viewed Watchlist still receive live quotes and fire (`BUG-017`)!
    let mut merged_tickers = tickers;
    if let Ok(armed_alerts) = state.workspace.list_alerts() {
        for a in armed_alerts {
            if a.status == "armed"
                && !merged_tickers
                    .iter()
                    .any(|t| t.eq_ignore_ascii_case(&a.ticker))
            {
                merged_tickers.push(a.ticker);
            }
        }
    }

    if merged_tickers.is_empty() {
        return Ok(false);
    }

    let keys: Vec<SymbolKey> = merged_tickers
        .iter()
        .filter_map(|t| SymbolKey::parse(t).ok())
        .collect();
    if keys.is_empty() {
        return Ok(false);
    }

    let svc = state.active_market_service();
    let mut quote_sub = match svc.subscribe_quotes(keys).await {
        Ok(sub) => sub,
        Err(err) => {
            warn!(error = %err, "live quote stream unavailable");
            return Ok(false);
        }
    };

    let (cancel_tx, mut cancel_rx) = tokio::sync::oneshot::channel::<()>();
    let forwarder = tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut cancel_rx => break,
                maybe_q = quote_sub.recv() => {
                    let Some(q) = maybe_q else { break; };
                    if on_quote.send(q).is_err() {
                        break;
                    }
                }
            }
        }
        quote_sub.unsubscribe().await;
    });

    let mut guard = state.quote_stream.lock().await;
    *guard = Some(ActiveQuoteStream {
        cancel_tx,
        forwarder,
    });
    Ok(true)
}

async fn unsubscribe_quotes_inner(state: &AppState) {
    let existing = {
        let mut guard = state.quote_stream.lock().await;
        guard.take()
    };
    if let Some(stream) = existing {
        let _ = stream.cancel_tx.send(());
        stream.forwarder.abort();
    }
}

#[tauri::command]
pub async fn unsubscribe_quotes(state: State<'_, AppState>) -> DesktopResult<()> {
    unsubscribe_quotes_inner(&state).await;
    Ok(())
}

/// Computes causal 20-session `(rvol20, avg_vol20)` for the latest bar in chronologically ordered
/// `1D` `bars` strictly from the prior 20 sessions `bars[n - 21 .. n - 1]` (excluding `bars[n - 1]`).
pub(crate) fn compute_snapshot_rvol20_from_d1_bars(
    bars: &[OhlcvBar],
) -> (Option<f64>, Option<f64>) {
    let n = bars.len();
    if n < 21 {
        return (None, None);
    }
    let prior_20 = &bars[n - 21..n - 1];
    let mut sum = 0.0_f64;
    for b in prior_20 {
        if !b.volume.is_finite() || b.volume < 0.0 {
            return (None, None);
        }
        sum += b.volume;
    }
    let avg20 = sum / 20.0;
    if !avg20.is_finite() || avg20 <= 0.0 {
        return (None, None);
    }
    let last_vol = bars[n - 1].volume;
    let rvol20 = if last_vol.is_finite() && last_vol >= 0.0 {
        let rv = last_vol / avg20;
        rv.is_finite().then_some(rv)
    } else {
        None
    };
    (rvol20, Some(avg20))
}

#[tauri::command]
pub async fn get_watchlist_snapshots(
    state: State<'_, AppState>,
    tickers: Vec<String>,
) -> DesktopResult<Vec<WatchlistQuoteSnapshot>> {
    let keys: Vec<SymbolKey> = tickers
        .iter()
        .filter_map(|raw| SymbolKey::parse(raw).ok())
        .collect();

    // On a fresh cold-start machine (before CafeF import), hydrate missing daily series online
    // (bounded to 16 symbols per batch, protected by sumi-data's rate limiter) so Watchlist shows
    // real prices & VN ceiling/floor bands out-of-the-box even outside trading hours.
    if !state.is_offline() && !keys.is_empty() {
        let store_check = state.market_store.clone();
        let keys_check = keys.clone();
        let missing: Vec<SymbolKey> = tokio::task::spawn_blocking(move || {
            keys_check
                .into_iter()
                .filter(|key| {
                    let series = SeriesKey::new(key, Interval::D1, Adjustment::Splits);
                    store_check
                        .query_bars(&series, BarQueryMode::Init, 2)
                        .map(|r| r.bars.is_empty())
                        .unwrap_or(true)
                })
                .take(16)
                .collect()
        })
        .await
        .unwrap_or_default();

        if !missing.is_empty() {
            let svc = state.active_market_service();
            for key in missing {
                let series = SeriesKey::new(&key, Interval::D1, Adjustment::Splits);
                let _ = svc.get_bars(&BarsRequest::init(series, 30)).await;
            }
        }
    }

    let store = state.market_store.clone();
    tokio::task::spawn_blocking(move || {
        let mut out = Vec::with_capacity(keys.len());
        for key in keys {
            let sym_info = store
                .get_symbol(&key)
                .ok()
                .flatten()
                .map(|(s, _)| s)
                .unwrap_or_else(|| synthesize_fallback_symbol(&key));

            let series = SeriesKey::new(&key, Interval::D1, Adjustment::Splits);
            let bars = store
                .query_bars(&series, BarQueryMode::Init, 25)
                .map(|r| r.bars)
                .unwrap_or_default();
            let (rvol20, avg_vol20) = compute_snapshot_rvol20_from_d1_bars(&bars);

            let (
                last_price,
                prev_close,
                open,
                high,
                low,
                change,
                change_percent,
                volume,
                timestamp_ms,
            ) = match bars.as_slice() {
                [.., prev, last] => {
                    let chg = last.close - prev.close;
                    let pct = if prev.close.abs() > 1e-9 {
                        (chg / prev.close) * 100.0
                    } else {
                        0.0
                    };
                    (
                        Some(last.close),
                        Some(prev.close),
                        Some(last.open),
                        Some(last.high),
                        Some(last.low),
                        Some(chg),
                        Some(pct),
                        Some(last.volume),
                        Some(last.timestamp),
                    )
                }
                [only] => (
                    Some(only.close),
                    Some(only.open),
                    Some(only.open),
                    Some(only.high),
                    Some(only.low),
                    Some(only.close - only.open),
                    if only.open.abs() > 1e-9 {
                        Some(((only.close - only.open) / only.open) * 100.0)
                    } else {
                        Some(0.0)
                    },
                    Some(only.volume),
                    Some(only.timestamp),
                ),
                [] => (None, None, None, None, None, None, None, None, None),
            };

            let vn_band = compute_vn_band_from_bars(&sym_info, &bars);
            out.push(WatchlistQuoteSnapshot {
                ticker: sym_info.ticker.clone(),
                exchange: sym_info.exchange.clone(),
                symbol: sym_info.symbol.clone(),
                description: sym_info.description.clone(),
                last_price,
                prev_close,
                open,
                high,
                low,
                bid: None,
                ask: None,
                change,
                change_percent,
                volume,
                rvol20,
                avg_vol20,
                price_precision: sym_info.price_precision,
                vn_band,
                timestamp_ms,
            });
        }
        Ok(out)
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

fn sqlite_db_plus_wal_bytes(db_path: &std::path::Path) -> u64 {
    let base = std::fs::metadata(db_path).map_or(0, |m| m.len());
    let mut wal_os = db_path.as_os_str().to_os_string();
    wal_os.push("-wal");
    let wal = std::fs::metadata(std::path::PathBuf::from(wal_os)).map_or(0, |m| m.len());
    base.saturating_add(wal)
}

async fn is_replay_or_blind_active(state: &AppState) -> (bool, bool) {
    let env_blind = std::env::var("SUMI_BLIND_LOCK")
        .ok()
        .is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes"));
    let rg = state.replay.lock().await;
    if let Some(rt) = rg.as_ref().filter(|rt| rt.controller.is_active()) {
        let blind = env_blind
            || rt
                .blind_drill
                .as_ref()
                .is_some_and(|b| b.enabled && !b.revealed);
        (true, blind)
    } else {
        (false, env_blind)
    }
}

async fn build_data_status(state: &AppState) -> DesktopResult<DataStatusResponse> {
    let (_replay_active, blind_locked) = is_replay_or_blind_active(state).await;
    let stats = state.active_market_service().store_stats().await?;
    let store = state.market_store.clone();
    let ws_path = state.workspace.path().to_path_buf();
    let data_dir = state.data_dir.clone();
    let config_dir = state.config_dir.clone();
    let offline_mode = state.is_offline();
    let now_ms = chrono::Utc::now().timestamp_millis();

    tokio::task::spawn_blocking(move || {
        let freshness = store.vn_freshness_summary(now_ms)?;
        let yumeko_db_detected = yumeko_data_dir().join("yumeko-app.sqlite").is_file();
        let market_db_bytes = sqlite_db_plus_wal_bytes(store.path());
        let workspace_db_bytes = sqlite_db_plus_wal_bytes(&ws_path);
        let brain_dir = sumi_agent_memory::default_agent_brain_dir(Some(&data_dir));
        let agent_memory_db_bytes =
            sqlite_db_plus_wal_bytes(&brain_dir.join("sumi_agent_memory.sqlite"));

        if blind_locked {
            return Ok(DataStatusResponse {
                stats,
                offline_mode,
                freshness,
                data_dir: data_dir.display().to_string(),
                config_dir: config_dir.display().to_string(),
                yumeko_db_detected,
                market_db_bytes,
                workspace_db_bytes,
                agent_memory_db_bytes,
                vnindex_latest_date: None,
                pit_bctc_rows: 0,
                pit_bctc_latest_period: None,
                real_holdings_total: 0,
                real_holdings_dual_fresh: 0,
                desynced_holding_symbols: Vec::new(),
                real_transactions_count: 0,
                real_portfolio_synced_at_ms: None,
                real_portfolio_borrowed_from_yumeko: false,
                yumeko_qmv_latest_date: None,
                weekly_plan_week_id: None,
                weekly_plan_status: None,
            });
        }

        let vni_meta = SymbolKey::new("HOSE", "VNINDEX").ok().and_then(|k| {
            store
                .series_meta(&SeriesKey::new(&k, Interval::D1, Adjustment::Splits))
                .ok()
                .flatten()
        });
        let vni_latest_ms = vni_meta.as_ref().map(|m| m.latest_ms).unwrap_or(0);
        let (_, _, last_completed_vn_eod_session_ms) =
            sumi_core::journal::last_completed_vn_eod_session_days(now_ms);
        let vni_eod_cmp_ms = if vni_latest_ms > 0 {
            vni_latest_ms.min(last_completed_vn_eod_session_ms)
        } else {
            0
        };
        let vnindex_latest_date = (vni_latest_ms > 0)
            .then(|| sumi_data::format_ymd_utc(vni_latest_ms))
            .or_else(|| freshness.newest_cached_date.clone());

        let pit_bctc_rows = store.count_pit_quarterly_fundamentals().unwrap_or(0);
        let pit_bctc_latest_period = store.latest_pit_quarterly_period_label().ok().flatten();

        let bridge = sumi_yumeko_bridge::YumekoReadOnlyBridge::discover_default();
        let (
            holding_keys,
            real_transactions_count,
            real_portfolio_synced_at_ms,
            real_portfolio_borrowed_from_yumeko,
        ) = resolve_unified_real_holding_keys_for_status(&store, &brain_dir, &bridge);

        let mut real_holdings_total = 0usize;
        let mut real_holdings_dual_fresh = 0usize;
        let mut desynced_holding_symbols = Vec::new();
        for sym_key in holding_keys {
            real_holdings_total += 1;
            let s_ms = store
                .series_meta(&SeriesKey::new(&sym_key, Interval::D1, Adjustment::Splits))
                .ok()
                .flatten()
                .map_or(0, |m| m.latest_ms);
            if is_vn_cash_equity(&sym_key) || sym_key.symbol.eq_ignore_ascii_case("VN30F1!") {
                let u_ms = store
                    .series_meta(&SeriesKey::new(
                        &sym_key,
                        Interval::D1,
                        Adjustment::Unadjusted,
                    ))
                    .ok()
                    .flatten()
                    .map_or(0, |m| m.latest_ms);
                let legs_match_eod = s_ms == u_ms
                    || (s_ms > last_completed_vn_eod_session_ms
                        && u_ms == last_completed_vn_eod_session_ms);
                let dual_ok = s_ms > 0
                    && u_ms > 0
                    && legs_match_eod
                    && (vni_eod_cmp_ms <= 0 || s_ms >= vni_eod_cmp_ms);
                if dual_ok {
                    real_holdings_dual_fresh += 1;
                } else {
                    desynced_holding_symbols.push(sym_key.symbol);
                }
            } else if s_ms > 0 && (vni_eod_cmp_ms <= 0 || s_ms >= vni_eod_cmp_ms) {
                real_holdings_dual_fresh += 1;
            } else {
                desynced_holding_symbols.push(sym_key.symbol);
            }
        }

        let yumeko_qmv_latest_date = bridge
            .get_status()
            .ok()
            .and_then(|st| st.latest_as_of_dates.into_iter().next());
        let (weekly_plan_week_id, weekly_plan_status) = bridge
            .read_active_weekly_scenario_plan_with_sumi_dir_as_of(None, Some(&data_dir))
            .ok()
            .flatten()
            .map_or((None, None), |p| (Some(p.week_id), Some(p.status)));

        Ok(DataStatusResponse {
            stats,
            offline_mode,
            freshness,
            data_dir: data_dir.display().to_string(),
            config_dir: config_dir.display().to_string(),
            yumeko_db_detected,
            market_db_bytes,
            workspace_db_bytes,
            agent_memory_db_bytes,
            vnindex_latest_date,
            pit_bctc_rows,
            pit_bctc_latest_period,
            real_holdings_total,
            real_holdings_dual_fresh,
            desynced_holding_symbols,
            real_transactions_count,
            real_portfolio_synced_at_ms,
            real_portfolio_borrowed_from_yumeko,
            yumeko_qmv_latest_date,
            weekly_plan_week_id,
            weekly_plan_status,
        })
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

#[tauri::command]
pub async fn get_data_status(state: State<'_, AppState>) -> DesktopResult<DataStatusResponse> {
    build_data_status(&state).await
}

#[tauri::command]
pub async fn set_offline_mode(
    state: State<'_, AppState>,
    offline: bool,
) -> DesktopResult<DataStatusResponse> {
    state.set_offline(offline);
    if offline {
        unsubscribe_quotes_inner(&state).await;
    }
    build_data_status(&state).await
}

#[tauri::command]
pub async fn import_cafef_dir(
    state: State<'_, AppState>,
    dir: String,
    include_raw: Option<bool>,
) -> DesktopResult<CafeFImportSummary> {
    let store = state.market_store.clone();
    let want_raw = include_raw.unwrap_or(true);
    let summary = tokio::task::spawn_blocking(move || {
        let raw_path = std::path::PathBuf::from(dir.trim());
        let resolved_dir = if raw_path.exists() {
            raw_path
        } else {
            crate::state::workspace_ancestor_dirs()
                .into_iter()
                .map(|root| root.join(&raw_path))
                .find(|cand| cand.exists())
                .unwrap_or(raw_path)
        };
        let cfg = CafeFImportConfig {
            include_raw: want_raw,
            ..CafeFImportConfig::default()
        };
        let importer = CafeFImporter::new(cfg);
        importer
            .import_dir(resolved_dir, &store)
            .map_err(DesktopError::from)
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))??;
    state.market_service.invalidate_ram_cache();
    state.invalidate_analog_memory_bank();
    crate::state::bump_rrg_cache_epoch();
    Ok(summary)
}

/// Hydrates the full Vietnam listed market catalog (`~1,600+` HOSE/HNX/UPCOM symbols) via
/// `tradingview-rs::list_symbols` so Clean-Slate machines & Screener cover the entire VN market.
#[tauri::command]
pub async fn sync_vn_universe_catalog(
    state: State<'_, AppState>,
) -> DesktopResult<VnUniverseSyncSummary> {
    if state.is_offline() {
        return Err(DesktopError::Validation(
            "Không thể đồng bộ danh mục mã VN khi đang bật chế độ Offline.".to_owned(),
        ));
    }
    let started = std::time::Instant::now();
    let symbols = state
        .market_service
        .provider()
        .list_vn_universe_symbols()
        .await?;
    let discovered = symbols.len();
    let store = state.market_store.clone();
    let upserted = tokio::task::spawn_blocking(move || store.upsert_symbols_bulk(&symbols))
        .await
        .map_err(|e| DesktopError::Internal(e.to_string()))??;
    if let Ok(mut guard) = state.screener_cache.write() {
        guard.clear();
    }
    crate::state::bump_rrg_cache_epoch();
    Ok(VnUniverseSyncSummary {
        discovered_symbols: discovered,
        upserted_symbols: upserted,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

/// `"Đồng Bộ Chốt Phiên 15:05"` (`Chặng 4A`): Synchronizes `HOSE:VNINDEX` (Master Clock!) + `HOSE:VN30`
/// + active Vietnam cash equities across **both** `Adjustment::Splits` and `Adjustment::Unadjusted`
/// (eliminating the old `< 60` `Splits`-only cap), runs post-GDKHQ self-heal & `PIT BCTC` check,
/// and invalidates live Screener / Analog / `"Tờ Lệnh Sáng T+1"` caches while streaming progress!
#[tauri::command]
pub async fn sync_universe_eod(
    state: State<'_, AppState>,
    scope: String,
    tickers: Option<Vec<String>>,
    max_symbols: Option<usize>,
    sync_pit_bctc: Option<bool>,
    on_progress: Channel<SyncProgressPayload>,
) -> DesktopResult<SyncProgressPayload> {
    if state.is_offline() {
        return Err(DesktopError::Validation(
            "Không thể đồng bộ nến EOD khi đang bật chế độ Offline.".to_owned(),
        ));
    }
    let _eod_guard = state.eod_sync_lock.lock().await;

    let scope_upper = scope.trim().to_ascii_uppercase();
    let cap = max_symbols.unwrap_or(1_500).clamp(1, 2_500);
    let svc = state.active_market_service();

    let cfg = sumi_data::EodSyncConfig {
        scope: scope_upper.clone(),
        explicit_tickers: tickers,
        max_symbols: cap,
        num_bars: 200,
        batch_chunk_size: 24,
        include_pit_bctc_check: true,
        sync_pit_bctc_online: sync_pit_bctc.unwrap_or_else(|| {
            sumi_data::should_auto_sync_seasonal_pit_bctc(
                svc.store(),
                chrono::Utc::now().timestamp_millis(),
            )
        }),
        refresh_universe_catalog: false,
    };

    let scope_prog = scope_upper.clone();
    let ch_ref = &on_progress;
    let rep = sumi_data::run_vn_eod_sync_pipeline(&svc, &cfg, |prog| {
        let _ = ch_ref.send(SyncProgressPayload {
            scope: scope_prog.clone(),
            completed: prog.completed,
            total: prog.total.max(1),
            current_ticker: prog.current_ticker,
            updated_symbols: prog.updated_symbols,
            updated_bars: prog.updated_bars,
            failed_symbols: prog.failed_symbols,
            done: false,
            vnindex_latest_date: prog.vnindex_latest_date,
            synced_unadjusted_symbols: 0,
            healed_post_dividend_bars: 0,
            pit_bctc_rows_in_store: 0,
            note_vi: None,
        });
    })
    .await?;

    state.market_service.invalidate_ram_cache();
    if let Ok(mut guard) = state.screener_cache.write() {
        guard.clear();
    }
    state.invalidate_analog_memory_bank();
    crate::state::bump_rrg_cache_epoch();
    crate::commands::autonomous_inspector::mark_eod_sync_completed_for_store(
        state.market_store.path(),
    );
    state.workspace.checkpoint_wal_passive();
    let brain_dir_ckpt = sumi_agent_memory::default_agent_brain_dir(Some(&state.data_dir));
    let _ = tokio::task::spawn_blocking(move || {
        if let Ok(mem) =
            sumi_agent_memory::SumiAgentMemoryStore::open_fast_if_initialized(&brain_dir_ckpt)
        {
            mem.checkpoint_wal_passive();
        }
    })
    .await;

    let total_steps = (rep.candidate_equities + 2).max(1);
    let total_bars = rep.splits_bars_written + rep.unadjusted_bars_written;
    let bctc_delta_txt = if rep.pit_bctc_rows_upserted > 0 {
        format!(" (+{} quý mới append-only)", rep.pit_bctc_rows_upserted)
    } else {
        String::new()
    };
    let note_vi = format!(
        "Đồng bộ chốt phiên 15:10 hoàn tất (VNINDEX {}, Splits {} mã + Raw {} mã, tự lành {} nến GDKHQ, kho BCTC PIT {} dòng{}).",
        rep.vnindex_latest_date.as_deref().unwrap_or("—"),
        rep.splits_synced_symbols,
        rep.unadjusted_synced_symbols,
        rep.healed_post_dividend_bars,
        rep.total_pit_bctc_rows,
        bctc_delta_txt,
    );
    let final_payload = SyncProgressPayload {
        scope: scope_upper,
        completed: total_steps,
        total: total_steps,
        current_ticker: String::new(),
        updated_symbols: rep.splits_synced_symbols + usize::from(rep.master_clock_synced),
        updated_bars: total_bars,
        failed_symbols: rep.failed_symbols,
        done: true,
        vnindex_latest_date: rep.vnindex_latest_date,
        synced_unadjusted_symbols: rep.unadjusted_synced_symbols,
        healed_post_dividend_bars: rep.healed_post_dividend_bars,
        pit_bctc_rows_in_store: rep.total_pit_bctc_rows,
        note_vi: Some(note_vi),
    };
    let _ = on_progress.send(final_payload.clone());
    Ok(final_payload)
}

fn resolve_unified_real_holding_keys_for_status(
    store: &sumi_data::SqliteMarketStore,
    brain_dir: &std::path::Path,
    bridge: &sumi_yumeko_bridge::YumekoReadOnlyBridge,
) -> (Vec<SymbolKey>, usize, Option<i64>, bool) {
    let mut tx_cnt = 0usize;
    let mut mem_ws_opt = None;
    if let Ok(mem) = sumi_agent_memory::SumiAgentMemoryStore::open_fast_if_initialized(brain_dir) {
        if let Ok((_, _, cnt)) = mem.last_synced_personal_meta() {
            tx_cnt = cnt;
        }
        mem_ws_opt = mem.load_cached_personal_portfolio().ok().flatten();
    }
    let yumeko_ro_opt = bridge
        .read_unified_portfolio_holdings_as_of(None)
        .ok()
        .flatten();

    let mut raw_syms: Vec<String> = Vec::new();
    let mut synced_at_ms = None;
    let mut borrowed_from_yumeko = false;

    match (mem_ws_opt, yumeko_ro_opt) {
        (Some(ws_snap), Some((y_as_of, y_items))) if y_as_of > ws_snap.as_of => {
            borrowed_from_yumeko = true;
            synced_at_ms = Some(ws_snap.synced_at_ms);
            for (sym, dto) in y_items {
                if dto.quantity > 1e-6 {
                    raw_syms.push(sym);
                }
            }
        }
        (Some(ws_snap), _) => {
            synced_at_ms = Some(ws_snap.synced_at_ms);
            borrowed_from_yumeko = ws_snap.borrowed_from_yumeko;
            for h in ws_snap.holdings.into_iter().filter(|h| h.quantity > 1e-6) {
                raw_syms.push(if h.canonical_ticker.trim().is_empty() {
                    h.symbol
                } else {
                    h.canonical_ticker
                });
            }
        }
        (None, Some((_y_as_of, y_items))) => {
            borrowed_from_yumeko = true;
            for (sym, dto) in y_items {
                if dto.quantity > 1e-6 {
                    raw_syms.push(sym);
                }
            }
        }
        (None, None) => {}
    }

    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in raw_syms {
        let sym_key = SymbolKey::parse(&raw).ok().unwrap_or_else(|| {
            sumi_data::personal_gateway::resolve_and_stitch_migrated_vn_symbol(&raw, Some(store))
        });
        if seen.insert(sym_key.symbol.clone()) {
            out.push(sym_key);
        }
    }
    (out, tx_cnt, synced_at_ms, borrowed_from_yumeko)
}

/// Hard cap (`<= 45` symbols) for Priority Mini-Sync (`HOSE:VNINDEX`, `HNX:VN30F1!`,
/// `Danh Mục`, explicit pane/watchlist tickers, and persisted `Active Watchlist`).
pub const MAX_PRIORITY_MINI_SYNC_SYMBOLS: usize = 45;

fn collect_priority_mini_sync_keys(
    store: &sumi_data::SqliteMarketStore,
    ws: &crate::workspace_db::WorkspaceStore,
    holding_keys: Vec<SymbolKey>,
    explicit_tickers: &[String],
) -> Vec<SymbolKey> {
    let mut ordered: Vec<SymbolKey> = Vec::new();
    let mut seen_symbols: HashSet<String> = HashSet::new();
    let push_candidate =
        |raw: &str, ordered: &mut Vec<SymbolKey>, seen_symbols: &mut HashSet<String>| {
            if ordered.len() >= MAX_PRIORITY_MINI_SYNC_SYMBOLS {
                return;
            }
            let trimmed = raw.trim();
            if trimmed.is_empty()
                || trimmed.starts_with("###")
                || trimmed.starts_with("MÃ ẨN")
                || is_synthetic_expression(trimmed)
            {
                return;
            }
            let resolved = if trimmed.contains(':') {
                SymbolKey::parse(trimmed).ok()
            } else {
                Some(
                    sumi_data::personal_gateway::resolve_and_stitch_migrated_vn_symbol(
                        trimmed,
                        Some(store),
                    ),
                )
            };
            if let Some(k) = resolved
                && matches!(k.exchange.as_str(), "HOSE" | "HNX" | "UPCOM")
                && seen_symbols.insert(k.symbol.clone())
            {
                ordered.push(k);
            }
        };

    for seed in ["HOSE:VNINDEX", "HNX:VN30F1!"] {
        push_candidate(seed, &mut ordered, &mut seen_symbols);
    }
    for hk in holding_keys {
        if ordered.len() >= MAX_PRIORITY_MINI_SYNC_SYMBOLS {
            break;
        }
        if matches!(hk.exchange.as_str(), "HOSE" | "HNX" | "UPCOM")
            && seen_symbols.insert(hk.symbol.clone())
        {
            ordered.push(hk);
        }
    }
    for raw in explicit_tickers {
        push_candidate(raw, &mut ordered, &mut seen_symbols);
    }
    if let Ok(wls) = ws.list_watchlists() {
        let active_wl_id = ws
            .get_kv("workspace_settings")
            .ok()
            .flatten()
            .and_then(|v| {
                v.get("activeWatchlistId")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned)
            });
        let active_wl = active_wl_id
            .as_deref()
            .and_then(|id| wls.iter().find(|w| w.id == id))
            .or_else(|| wls.first());
        if let Some(wl) = active_wl {
            for wl_tk in &wl.tickers {
                push_candidate(wl_tk, &mut ordered, &mut seen_symbols);
            }
        }
    }
    ordered
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct LatestD1LegFingerprint {
    latest_ms: i64,
    close_bits: u64,
    volume_bits: u64,
    is_live_source: bool,
}

fn latest_d1_leg_fingerprint(
    store: &sumi_data::SqliteMarketStore,
    key: &SymbolKey,
    adj: Adjustment,
) -> LatestD1LegFingerprint {
    let series = SeriesKey::new(key, Interval::D1, adj);
    let meta = store.series_meta(&series).ok().flatten();
    let latest_ms = meta.as_ref().map_or(0, |m| m.latest_ms);
    let is_live_source = meta
        .as_ref()
        .is_some_and(|m| m.source == "tradingview_live");
    let last_bar = store
        .query_bars(&series, BarQueryMode::Init, 1)
        .ok()
        .and_then(|page| page.bars.into_iter().last());
    let (close_bits, volume_bits) =
        last_bar.map_or((0, 0), |b| (b.close.to_bits(), b.volume.to_bits()));
    LatestD1LegFingerprint {
        latest_ms,
        close_bits,
        volume_bits,
        is_live_source,
    }
}

/// Priority Mini-Sync (`< 3s` for `<= 45` priority tickers): Atomically synchronizes **both**
/// `Adjustment::Splits` and `Adjustment::Unadjusted` (`Raw`) for `HOSE:VNINDEX`, `HNX:VN30F1!`,
/// Real Portfolio Holdings, and Active Watchlist symbols — eliminating `[BUG-DATA-01]` Split-Brain
/// warnings (`VNM ⚠ Nến 23/12`) and `[BUG-DATA-02]` `MBB` `Splits` vs `Unadjusted` desync!
#[tauri::command]
pub async fn refresh_priority_symbols_eod_cmd(
    state: State<'_, AppState>,
    tickers: Vec<String>,
    only_if_stale: Option<bool>,
) -> DesktopResult<PriorityMiniSyncReportDto> {
    let started = std::time::Instant::now();
    let (replay_active, blind_locked) = is_replay_or_blind_active(&state).await;
    if state.is_offline() || replay_active || blind_locked {
        return Ok(PriorityMiniSyncReportDto {
            checked_symbols: 0,
            updated_splits_symbols: 0,
            updated_unadjusted_symbols: 0,
            updated_bars: 0,
            vnindex_latest_date: None,
            healed_post_dividend_bars: 0,
            elapsed_ms: started.elapsed().as_millis() as u64,
            skipped_fresh: true,
            updated_tickers: Vec::new(),
        });
    }
    let Ok(_eod_guard) = state.eod_sync_lock.try_lock() else {
        return Ok(PriorityMiniSyncReportDto {
            checked_symbols: 0,
            updated_splits_symbols: 0,
            updated_unadjusted_symbols: 0,
            updated_bars: 0,
            vnindex_latest_date: None,
            healed_post_dividend_bars: 0,
            elapsed_ms: started.elapsed().as_millis() as u64,
            skipped_fresh: true,
            updated_tickers: Vec::new(),
        });
    };

    let store_norm = state.market_store.clone();
    let ws_norm = state.workspace.clone();
    let data_dir_norm = state.data_dir.clone();
    let check_stale_only = only_if_stale.unwrap_or(false);
    let now_ms = chrono::Utc::now().timestamp_millis();

    let (priority_keys, pre_meta, all_fresh, vni_pre_date) =
        tokio::task::spawn_blocking(move || {
            let brain_dir = sumi_agent_memory::default_agent_brain_dir(Some(&data_dir_norm));
            let bridge = sumi_yumeko_bridge::YumekoReadOnlyBridge::discover_default();
            let (holding_keys, _, _, _) =
                resolve_unified_real_holding_keys_for_status(&store_norm, &brain_dir, &bridge);
            let ordered =
                collect_priority_mini_sync_keys(&store_norm, &ws_norm, holding_keys, &tickers);

            let (_target_date, target_session_ms) =
                sumi_data::latest_expected_vn_trading_session_ms(now_ms);
            // Post-15:10 ICT (`08:10 UTC`) finalization stamp for `target_session_ms` (`1:1` with `VnSessionClock`)
            let finalized_cutoff_ms = target_session_ms + 8 * 3_600_000 + 10 * 60_000;
            let post_close_ready = now_ms >= finalized_cutoff_ms;
            let vni_meta = SymbolKey::new("HOSE", "VNINDEX").ok().and_then(|k| {
                store_norm
                    .series_meta(&SeriesKey::new(&k, Interval::D1, Adjustment::Splits))
                    .ok()
                    .flatten()
            });
            let vni_latest_ms = vni_meta.as_ref().map_or(0, |m| m.latest_ms);
            let vni_pre_date =
                (vni_latest_ms > 0).then(|| sumi_data::format_ymd_utc(vni_latest_ms));
            let vni_finalized = vni_meta.as_ref().is_some_and(|m| {
                m.latest_ms >= target_session_ms
                    && m.updated_at_ms >= finalized_cutoff_ms
                    && m.source != "tradingview_live"
            });

            let mut pre_meta: HashMap<String, (LatestD1LegFingerprint, LatestD1LegFingerprint)> =
                HashMap::with_capacity(ordered.len());
            let mut every_symbol_fresh = vni_finalized;
            for k in &ordered {
                let s_meta = store_norm
                    .series_meta(&SeriesKey::new(k, Interval::D1, Adjustment::Splits))
                    .ok()
                    .flatten();
                let s_fp = latest_d1_leg_fingerprint(&store_norm, k, Adjustment::Splits);
                let s_ms = s_fp.latest_ms;
                let s_synced = s_meta.as_ref().map_or(0, |m| m.updated_at_ms);
                let s_live = s_fp.is_live_source;
                let has_dual_leg = is_vn_cash_equity(k) || k.symbol.eq_ignore_ascii_case("VN30F1!");
                let u_meta = has_dual_leg
                    .then(|| {
                        store_norm
                            .series_meta(&SeriesKey::new(k, Interval::D1, Adjustment::Unadjusted))
                            .ok()
                            .flatten()
                    })
                    .flatten();
                let u_fp = if has_dual_leg {
                    latest_d1_leg_fingerprint(&store_norm, k, Adjustment::Unadjusted)
                } else {
                    s_fp
                };
                let u_ms = u_fp.latest_ms;
                let u_synced = if has_dual_leg {
                    u_meta.as_ref().map_or(0, |m| m.updated_at_ms)
                } else {
                    s_synced
                };
                let u_live = has_dual_leg && u_fp.is_live_source;
                pre_meta.insert(k.ticker(), (s_fp, u_fp));

                if check_stale_only && every_symbol_fresh {
                    let dual_aligned = s_ms > 0 && s_ms == u_ms;
                    let both_finalized = (s_synced >= finalized_cutoff_ms
                        || s_ms > target_session_ms)
                        && (u_synced >= finalized_cutoff_ms || u_ms > target_session_ms)
                        && (!post_close_ready || (!s_live && !u_live));
                    let at_vni_clock = s_ms >= vni_latest_ms || (both_finalized && dual_aligned);
                    if !(dual_aligned && at_vni_clock && both_finalized) {
                        every_symbol_fresh = false;
                    }
                }
            }
            (
                ordered,
                pre_meta,
                check_stale_only && every_symbol_fresh,
                vni_pre_date,
            )
        })
        .await
        .map_err(|e| DesktopError::Internal(e.to_string()))?;

    let checked_symbols = priority_keys.len();
    if all_fresh || priority_keys.is_empty() {
        return Ok(PriorityMiniSyncReportDto {
            checked_symbols,
            updated_splits_symbols: 0,
            updated_unadjusted_symbols: 0,
            updated_bars: 0,
            vnindex_latest_date: vni_pre_date,
            healed_post_dividend_bars: 0,
            elapsed_ms: started.elapsed().as_millis() as u64,
            skipped_fresh: true,
            updated_tickers: Vec::new(),
        });
    }

    let explicit_tickers: Vec<String> = priority_keys.iter().map(SymbolKey::ticker).collect();
    let svc = state.active_market_service();
    let cfg = sumi_data::EodSyncConfig {
        scope: "EXPLICIT".to_owned(),
        explicit_tickers: Some(explicit_tickers),
        max_symbols: MAX_PRIORITY_MINI_SYNC_SYMBOLS,
        num_bars: 200,
        batch_chunk_size: 24,
        include_pit_bctc_check: false,
        sync_pit_bctc_online: false,
        refresh_universe_catalog: false,
    };

    let rep = sumi_data::run_vn_eod_sync_pipeline(&svc, &cfg, |_| {}).await?;

    let store_after = state.market_store.clone();
    let updated_tickers = tokio::task::spawn_blocking(move || {
        let mut changed = Vec::new();
        for k in &priority_keys {
            let tk = k.ticker();
            let (old_s, old_u) = pre_meta.get(&tk).copied().unwrap_or_default();
            let new_s = latest_d1_leg_fingerprint(&store_after, k, Adjustment::Splits);
            let new_u = if is_vn_cash_equity(k) || k.symbol.eq_ignore_ascii_case("VN30F1!") {
                latest_d1_leg_fingerprint(&store_after, k, Adjustment::Unadjusted)
            } else {
                new_s
            };
            if new_s != old_s || new_u != old_u {
                changed.push(tk);
            }
        }
        changed
    })
    .await
    .unwrap_or_default();

    let total_bars = rep.splits_bars_written + rep.unadjusted_bars_written;
    if total_bars > 0
        || rep.splits_synced_symbols > 0
        || rep.unadjusted_synced_symbols > 0
        || rep.healed_post_dividend_bars > 0
    {
        state.market_service.invalidate_ram_cache();
        if let Ok(mut guard) = state.screener_cache.write() {
            guard.clear();
        }
        state.invalidate_analog_memory_bank();
        crate::state::bump_rrg_cache_epoch();
        state.market_store.checkpoint_wal_passive();
    }

    Ok(PriorityMiniSyncReportDto {
        checked_symbols,
        updated_splits_symbols: rep.splits_synced_symbols + usize::from(rep.master_clock_synced),
        updated_unadjusted_symbols: rep.unadjusted_synced_symbols,
        updated_bars: total_bars,
        vnindex_latest_date: rep.vnindex_latest_date,
        healed_post_dividend_bars: rep.healed_post_dividend_bars,
        elapsed_ms: started.elapsed().as_millis() as u64,
        skipped_fresh: false,
        updated_tickers,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SymbolFundamentalsResponse {
    pub ticker: String,
    pub symbol: String,
    pub exchange: String,
    pub source: String,
    pub sector: Option<String>,
    pub industry: Option<String>,
    pub market_cap_basic: Option<f64>,
    pub pe: Option<f64>,
    pub pb: Option<f64>,
    pub ps: Option<f64>,
    pub ev_ebitda: Option<f64>,
    pub roe: Option<f64>,
    pub roa: Option<f64>,
    pub eps: Option<f64>,
    pub bvps: Option<f64>,
    pub debt_to_equity: Option<f64>,
    pub total_revenue: Option<f64>,
    pub total_shares_outstanding: Option<f64>,
    pub earnings_release_date: Option<i64>,
    pub business_description: Option<String>,
    pub quarterly_valuations: Vec<ValuationQuarterDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComparePointDto {
    pub timestamp: i64,
    pub pct: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompareSeriesItemDto {
    pub ticker: String,
    pub symbol: String,
    pub points: Vec<ComparePointDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompareSeriesResponse {
    pub base_ticker: String,
    pub series: Vec<CompareSeriesItemDto>,
}

fn same_ticker_or_bare_symbol(a: &str, b: &str) -> bool {
    let a_trim = a.trim();
    let b_trim = b.trim();
    if a_trim.eq_ignore_ascii_case(b_trim) {
        return true;
    }
    let a_bare = a_trim.rsplit_once(':').map_or(a_trim, |(_, s)| s.trim());
    let b_bare = b_trim.rsplit_once(':').map_or(b_trim, |(_, s)| s.trim());
    !a_bare.is_empty() && a_bare.eq_ignore_ascii_case(b_bare)
}

/// Formats an epoch millisecond timestamp as a Vietnam exchange civil date (`ICT / UTC+7`, `YYYY-MM-DD`).
pub(crate) fn timestamp_ms_to_ict_ymd(ts_ms: i64) -> Option<String> {
    let vn_tz = chrono::FixedOffset::east_opt(7 * 3_600)?;
    chrono::TimeZone::timestamp_millis_opt(&vn_tz, ts_ms)
        .single()
        .map(|dt| dt.format("%Y-%m-%d").to_string())
}

/// Clamps caller `requested_as_of` against an active Bar Replay cursor (`effective_as_of = min(requested_as_of, replay_cursor_ymd)`
/// in `ICT / UTC+7`), guaranteeing `as_of = None` (or a future/malformed `as_of`) can never leak post-cutoff BCTC (`[P0-02]`).
pub(crate) fn clamp_pit_as_of_with_replay_cursor(
    requested_as_of: Option<&str>,
    replay_cursor_ts_ms: Option<i64>,
) -> Option<String> {
    let parsed_req_ymd = requested_as_of
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|s| {
            let prefix = s.get(..10).unwrap_or(s);
            chrono::NaiveDate::parse_from_str(prefix, "%Y-%m-%d")
                .ok()
                .map(|d| d.format("%Y-%m-%d").to_string())
        });
    if let Some(cursor_ymd) = replay_cursor_ts_ms.and_then(timestamp_ms_to_ict_ymd) {
        Some(match parsed_req_ymd {
            Some(req_ymd) if req_ymd <= cursor_ymd => req_ymd,
            _ => cursor_ymd,
        })
    } else {
        parsed_req_ymd.or_else(|| {
            requested_as_of
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        })
    }
}

/// Inspects `state.replay` to enforce:
/// 1. Full spoiler-free masking (`blind_blocked == true`) whenever an unrevealed Blind Drill is active and
///    `ticker` refers to either the masked alias (`MÃ ẨN #XXXX`) or the underlying `real_ticker` (prefixed or bare).
/// 2. Exact unshifted historical Replay cursor timestamp (`replay_cursor_ts_ms`) whenever Bar Replay is active.
async fn inspect_replay_pit_gate_for_ticker(state: &AppState, ticker: &str) -> (bool, Option<i64>) {
    let env_blind = std::env::var("SUMI_BLIND_LOCK")
        .ok()
        .is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes"));
    let trimmed = ticker.trim();
    if env_blind || trimmed.contains('#') || trimmed.starts_with("MÃ ẨN") {
        return (true, None);
    }
    let guard = state.replay.lock().await;
    let Some(rt) = guard.as_ref().filter(|rt| rt.controller.is_active()) else {
        return (false, None);
    };
    let idx = rt
        .controller
        .base_cursor_index
        .min(rt.base_bars.len().saturating_sub(1));
    let real_cursor_ts_ms = rt
        .raw_base_bars
        .as_ref()
        .and_then(|raw| raw.get(idx))
        .map(|b| b.timestamp)
        .or_else(|| {
            rt.base_bars.get(idx).map(|b| {
                let shift = rt
                    .blind_drill
                    .as_ref()
                    .filter(|bd| bd.enabled && !bd.revealed)
                    .map_or(0, |bd| bd.time_shift_ms);
                b.timestamp.saturating_add(shift)
            })
        });
    let blind_blocked = rt.blind_drill.as_ref().is_some_and(|bd| {
        bd.enabled
            && !bd.revealed
            && (bd.alias_code.eq_ignore_ascii_case(trimmed)
                || same_ticker_or_bare_symbol(&rt.ticker, trimmed)
                || same_ticker_or_bare_symbol(&bd.real_ticker, trimmed))
    });
    (blind_blocked, real_cursor_ts_ms)
}

/// Returns auto-detected corporate action & earnings markers (`D` Dividend, `S` Split/Bonus, `E` Earnings/BCTC).
#[tauri::command]
pub async fn get_corporate_events(
    state: State<'_, AppState>,
    ticker: String,
) -> DesktopResult<Vec<CorporateEventMarker>> {
    if is_synthetic_expression(&ticker) {
        return Ok(Vec::new());
    }
    let (blind_blocked, replay_cursor_ts_ms) =
        inspect_replay_pit_gate_for_ticker(&state, &ticker).await;
    if blind_blocked {
        return Ok(Vec::new());
    }
    let replay_cutoff_ms = clamp_pit_as_of_with_replay_cursor(None, replay_cursor_ts_ms)
        .as_deref()
        .and_then(sumi_yumeko_bridge::vn_as_of_end_of_day_ms);
    let sym = SymbolKey::parse(&ticker)?;
    let store = state.market_store.clone();
    tokio::task::spawn_blocking(move || {
        let mut events = store.compute_corporate_events(&sym)?;
        if let Some(cut_ms) = replay_cutoff_ms {
            events.retain(|e| e.timestamp_ms <= cut_ms);
        }
        let mut seen_e_dates: HashSet<String> = HashSet::new();

        // Merge `E` (Earnings / PIT BCTC disclosure) markers directly from `sumi_market.db` (`0` Yumeko BCTC read!)
        let pit_query_cut = replay_cutoff_ms.unwrap_or(i64::MAX / 4);
        if let Ok(pit_rows) = store.query_pit_quarterly_fundamentals_at(&sym.symbol, pit_query_cut)
        {
            for q in pit_rows
                .into_iter()
                .take(sumi_yumeko_bridge::MAX_PIT_VALUATION_QUARTERS_HISTORY)
            {
                let iso = sumi_data::format_ymd_utc(q.public_visible_ts_ms);
                if iso.len() < 10 || !seen_e_dates.insert(iso.clone()) {
                    continue;
                }
                let period_lbl = format!("Q{}/{}", q.fiscal_quarter, q.fiscal_year);
                let eps_str = q.eps_ttm.map(|v| format!("EPS {v:.0}")).unwrap_or_default();
                let roe_str = q
                    .roe_pct
                    .map(|v| format!("ROE {v:.1}%"))
                    .unwrap_or_default();
                let detail = format!("BCTC {period_lbl} ({iso}) — {eps_str} {roe_str}")
                    .trim()
                    .to_owned();
                events.push(CorporateEventMarker {
                    timestamp_ms: q.public_visible_ts_ms,
                    date: iso,
                    kind: "E".to_owned(),
                    label: format!("BCTC {period_lbl}"),
                    factor: q.eps_ttm,
                    detail,
                });
            }
        }

        // Fallback/supplement: TradingView cached `earnings_release_date` (only when not PIT-gated by Replay)
        if replay_cutoff_ms.is_none()
            && let Ok(Some(snap)) = store.get_fundamental_snapshot(&sym)
            && let Some(ts_sec) = snap.earnings_release_date
            && ts_sec > 0
        {
            let ts_ms = if ts_sec > 10_000_000_000 {
                ts_sec
            } else {
                ts_sec.saturating_mul(1_000)
            };
            let iso = sumi_data::format_ymd_utc(ts_ms);
            if seen_e_dates.insert(iso.clone()) {
                events.push(CorporateEventMarker {
                    timestamp_ms: ts_ms,
                    date: iso.clone(),
                    kind: "E".to_owned(),
                    label: "Kỳ BCTC".to_owned(),
                    factor: snap.eps,
                    detail: format!("Ngày công bố KQKD dự kiến/gần nhất: {iso}"),
                });
            }
        }

        events.sort_by_key(|e| e.timestamp_ms);
        Ok(events)
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?
}

/// Returns unified causal Point-in-Time fundamental metrics & up to 72-quarter (`18`-year) valuation
/// time series for `ticker`, clamping `effective_as_of = min(requested_as_of, replay_cursor_ymd)`
/// whenever Bar Replay is active and masking all identity/future fields during unrevealed Blind Drill (`[P0-02]`).
#[tauri::command]
pub async fn get_symbol_fundamentals(
    state: State<'_, AppState>,
    ticker: String,
    as_of: Option<String>,
) -> DesktopResult<SymbolFundamentalsResponse> {
    get_symbol_fundamentals_inner(&state, ticker, as_of).await
}

pub(crate) async fn get_symbol_fundamentals_inner(
    state: &AppState,
    ticker: String,
    as_of: Option<String>,
) -> DesktopResult<SymbolFundamentalsResponse> {
    let is_expr = is_synthetic_expression(&ticker);
    let (blind_blocked, replay_cursor_ts_ms) = if is_expr {
        (false, None)
    } else {
        inspect_replay_pit_gate_for_ticker(state, &ticker).await
    };
    if is_expr || blind_blocked {
        let is_blind = !is_expr;
        return Ok(SymbolFundamentalsResponse {
            ticker: ticker.clone(),
            symbol: ticker,
            exchange: if is_blind { "BLIND" } else { "EXPR" }.to_owned(),
            source: "none".to_owned(),
            sector: None,
            industry: None,
            market_cap_basic: None,
            pe: None,
            pb: None,
            ps: None,
            ev_ebitda: None,
            roe: None,
            roa: None,
            eps: None,
            bvps: None,
            debt_to_equity: None,
            total_revenue: None,
            total_shares_outstanding: None,
            earnings_release_date: None,
            business_description: None,
            quarterly_valuations: Vec::new(),
        });
    }
    let sym = SymbolKey::parse(&ticker)?;
    let store = state.market_store.clone();
    let effective_as_of = clamp_pit_as_of_with_replay_cursor(as_of.as_deref(), replay_cursor_ts_ms);
    let cutoff_ms = effective_as_of
        .as_deref()
        .and_then(sumi_yumeko_bridge::vn_as_of_end_of_day_ms);

    // 1. Check Priority 1: Standalone `sumi_market.db` PIT 3-Statement BCTC & Split-Adjusted Valuation
    //    (`0` Yumeko BCTC dependency, `0` zero-day TradingView fundamental leak on VN equities!)
    let is_vn_equity = matches!(sym.exchange.as_str(), "HOSE" | "HNX" | "UPCOM");
    let sym_for_blocking = sym.clone();
    let as_of_for_blocking = effective_as_of.clone();
    let store_for_blocking = store.clone();
    let (
        local_snap,
        sym_cached,
        qmv_prof,
        mut valuations,
        cached_quarterly_rows,
        cached_quarterly_updated_ms,
    ) = tokio::task::spawn_blocking(move || {
        let local_snap = cutoff_ms
            .is_none()
            .then(|| {
                store_for_blocking
                    .get_fundamental_snapshot(&sym_for_blocking)
                    .ok()
                    .flatten()
            })
            .flatten();
        let sym_cached = store_for_blocking
            .get_symbol(&sym_for_blocking)
            .ok()
            .flatten()
            .map(|(s, _)| s);
        let qmv_prof = sumi_core::scanner::lookup_qmv_profile(&sym_for_blocking.symbol);
        let valuations = if is_vn_equity {
            sumi_yumeko_bridge::build_market_store_quarterly_valuations(
                &store_for_blocking,
                &sym_for_blocking,
                as_of_for_blocking.as_deref(),
            )
            .unwrap_or_default()
        } else {
            Vec::new()
        };
        let cached_q = if is_vn_equity {
            Vec::new()
        } else {
            store_for_blocking
                .list_quarterly_fundamentals(&sym_for_blocking.ticker(), cutoff_ms)
                .unwrap_or_default()
        };
        let latest_q_upd = if is_vn_equity {
            None
        } else {
            store_for_blocking
                .latest_quarterly_fundamental_updated_ms(&sym_for_blocking.ticker())
                .ok()
                .flatten()
        };
        (
            local_snap,
            sym_cached,
            qmv_prof,
            valuations,
            cached_q,
            latest_q_upd,
        )
    })
    .await
    .map_err(|e| DesktopError::Internal(e.to_string()))?;

    // 2. Priority 2 (Non-VN foreign instruments only — severed for VN equities to guarantee 0% TradingView 0-day PIT leak!)
    let mut used_tv_quarterly = false;
    if !is_vn_equity && valuations.is_empty() {
        let now_ms = chrono::Utc::now().timestamp_millis();
        let seven_days_ms = 7 * 86_400_000_i64;
        let cache_stale = cached_quarterly_rows.is_empty()
            || cached_quarterly_updated_ms
                .is_none_or(|ts| now_ms.saturating_sub(ts) > seven_days_ms);

        let effective_rows = if cache_stale && !state.is_offline() {
            let feed = state.market_service.provider().clone();
            let fetched = tokio::time::timeout(
                std::time::Duration::from_secs(20),
                feed.fetch_quarterly_fundamentals(&sym),
            )
            .await;
            if let Ok(Ok(fresh_rows)) = fetched
                && !fresh_rows.is_empty()
            {
                let st = store.clone();
                let sym_t = sym.ticker();
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = st.upsert_quarterly_fundamentals(&fresh_rows);
                    st.list_quarterly_fundamentals(&sym_t, cutoff_ms)
                        .unwrap_or_default()
                })
                .await
                .map(|filtered| {
                    if !filtered.is_empty() {
                        used_tv_quarterly = true;
                        valuations = filtered
                            .into_iter()
                            .map(|r| {
                                let cd = Some(sumi_data::format_ymd_utc(r.period_end_ms));
                                sumi_yumeko_bridge::ValuationQuarterDto {
                                    period: r.period_label,
                                    content_date: cd.clone(),
                                    price_eval_date: cd,
                                    source_family: r.source,
                                    pe: r.pe,
                                    pb: r.pb,
                                    ps: None,
                                    ev_ebitda: None,
                                    eps: r.eps_ttm,
                                    bvps: r.bvps,
                                    roe: r.roe_pct,
                                    roa: None,
                                    debt_to_equity: None,
                                }
                            })
                            .collect();
                    }
                });
            }
            if valuations.is_empty() {
                cached_quarterly_rows
            } else {
                Vec::new()
            }
        } else {
            cached_quarterly_rows
        };

        if valuations.is_empty() && !effective_rows.is_empty() {
            used_tv_quarterly = true;
            valuations = effective_rows
                .into_iter()
                .map(|r| {
                    let cd = Some(sumi_data::format_ymd_utc(r.period_end_ms));
                    sumi_yumeko_bridge::ValuationQuarterDto {
                        period: r.period_label,
                        content_date: cd.clone(),
                        price_eval_date: cd,
                        source_family: r.source,
                        pe: r.pe,
                        pb: r.pb,
                        ps: None,
                        ev_ebitda: None,
                        eps: r.eps_ttm,
                        bvps: r.bvps,
                        roe: r.roe_pct,
                        roa: None,
                        debt_to_equity: None,
                    }
                })
                .collect();
        }
    }

    let latest_q = valuations.first();
    let source = if latest_q.is_some() && !used_tv_quarterly {
        "sumi_pit_bctc".to_owned()
    } else if used_tv_quarterly {
        "tradingview_fundamental".to_owned()
    } else if local_snap.is_some() {
        "tradingview_cache".to_owned()
    } else {
        "none".to_owned()
    };

    let allow_live_sym_metrics = cutoff_ms.is_none();
    let sector = local_snap
        .as_ref()
        .and_then(|s| s.sector.clone())
        .or_else(|| sym_cached.as_ref().and_then(|s| s.sector.clone()))
        .or_else(|| qmv_prof.map(|p| p.sector.label_vi().to_owned()));
    let industry = local_snap
        .as_ref()
        .and_then(|s| s.industry.clone())
        .or_else(|| sym_cached.as_ref().and_then(|s| s.industry.clone()));
    let market_cap_basic = local_snap
        .as_ref()
        .and_then(|s| s.market_cap_basic)
        .or_else(|| {
            allow_live_sym_metrics
                .then(|| sym_cached.as_ref().and_then(|s| s.market_cap_basic))
                .flatten()
        });
    let pe = latest_q
        .and_then(|q| q.pe)
        .or_else(|| local_snap.as_ref().and_then(|s| s.pe_ttm))
        .or_else(|| {
            allow_live_sym_metrics
                .then(|| sym_cached.as_ref().and_then(|s| s.price_earnings_ttm))
                .flatten()
        });
    let pb = latest_q
        .and_then(|q| q.pb)
        .or_else(|| local_snap.as_ref().and_then(|s| s.pb));
    let roe = latest_q
        .and_then(|q| q.roe)
        .or_else(|| local_snap.as_ref().and_then(|s| s.roe));
    let eps = latest_q
        .and_then(|q| q.eps)
        .or_else(|| local_snap.as_ref().and_then(|s| s.eps))
        .or_else(|| {
            allow_live_sym_metrics
                .then(|| sym_cached.as_ref().and_then(|s| s.last_annual_eps))
                .flatten()
        });

    Ok(SymbolFundamentalsResponse {
        ticker: sym.ticker(),
        symbol: sym.symbol.clone(),
        exchange: sym.exchange.clone(),
        source,
        sector,
        industry,
        market_cap_basic,
        pe,
        pb,
        ps: latest_q.and_then(|q| q.ps),
        ev_ebitda: latest_q.and_then(|q| q.ev_ebitda),
        roe,
        roa: latest_q.and_then(|q| q.roa),
        eps,
        bvps: latest_q.and_then(|q| q.bvps),
        debt_to_equity: latest_q.and_then(|q| q.debt_to_equity),
        total_revenue: local_snap
            .as_ref()
            .and_then(|s| s.total_revenue)
            .or_else(|| {
                allow_live_sym_metrics
                    .then(|| sym_cached.as_ref().and_then(|s| s.total_revenue))
                    .flatten()
            }),
        total_shares_outstanding: local_snap
            .as_ref()
            .and_then(|s| s.total_shares_outstanding)
            .or_else(|| {
                allow_live_sym_metrics
                    .then(|| sym_cached.as_ref().and_then(|s| s.total_shares_outstanding))
                    .flatten()
            }),
        earnings_release_date: local_snap
            .as_ref()
            .and_then(|s| s.earnings_release_date)
            .or_else(|| {
                allow_live_sym_metrics
                    .then(|| sym_cached.as_ref().and_then(|s| s.earnings_release_date))
                    .flatten()
            }),
        business_description: local_snap
            .as_ref()
            .and_then(|s| s.business_description.clone())
            .or_else(|| {
                sym_cached
                    .as_ref()
                    .and_then(|s| s.business_description.clone())
            }),
        quarterly_valuations: valuations,
    })
}

/// Computes strictly causal `0.00%`-rebased multi-symbol comparison curves aligned to `base_ticker`
/// (supports plain symbols, indices, and synthetic expressions; honors active Replay & PIT `as_of_date`).
#[tauri::command]
pub async fn get_compare_series(
    state: State<'_, AppState>,
    base_ticker: String,
    compare_tickers: Vec<String>,
    interval: String,
    limit: Option<usize>,
    as_of_date: Option<String>,
) -> DesktopResult<CompareSeriesResponse> {
    let iv: Interval = interval.parse()?;
    let adj = Adjustment::Splits;
    let bar_limit = limit.unwrap_or(400).clamp(30, 3_000);

    let pit_cut_ms = as_of_date
        .as_deref()
        .map(str::trim)
        .and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
        .and_then(|d| d.and_hms_opt(23, 59, 59))
        .map(|dt| dt.and_utc().timestamp_millis());
    let replay_cut_ms = {
        let guard = state.replay.lock().await;
        guard
            .as_ref()
            .filter(|rt| rt.controller.is_active())
            .and_then(|rt| rt.controller.cutoff_timestamp(&rt.base_candles))
            .map(|ts| ts.saturating_mul(1_000))
    };
    let eff_cut = match (pit_cut_ms, replay_cut_ms) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };

    let load_one = |raw: String| {
        let svc = state.active_market_service();
        let offline = state.is_offline();
        async move {
            if is_synthetic_expression(&raw) {
                let Ok(parsed) = parse_expression(&raw) else {
                    return Vec::new();
                };
                let mut map = HashMap::new();
                for s in &parsed.symbols {
                    let req = BarsRequest::init(SeriesKey::new(s, iv, adj), bar_limit);
                    let mut bars = match svc.get_bars_instant(&req).await {
                        Ok(p) if !p.bars.is_empty() => p.bars,
                        _ if !offline => {
                            svc.get_bars(&req).await.map(|p| p.bars).unwrap_or_default()
                        }
                        _ => Vec::new(),
                    };
                    if let Some(cut) = eff_cut {
                        bars.retain(|b| b.timestamp <= cut);
                    }
                    map.insert(s.clone(), bars);
                }
                return evaluate_expression_ohlcv(&parsed, &map);
            }
            let Ok(sk) = SymbolKey::parse(&raw) else {
                return Vec::new();
            };
            let req = BarsRequest::init(SeriesKey::new(&sk, iv, adj), bar_limit);
            let mut bars = match svc.get_bars_instant(&req).await {
                Ok(p) if !p.bars.is_empty() => p.bars,
                _ if !offline => svc.get_bars(&req).await.map(|p| p.bars).unwrap_or_default(),
                _ => Vec::new(),
            };
            if let Some(cut) = eff_cut {
                bars.retain(|b| b.timestamp <= cut);
            }
            bars
        }
    };

    let base_bars = load_one(base_ticker.clone()).await;
    let mut series = Vec::new();
    for raw_cmp in compare_tickers.into_iter().take(6) {
        let trimmed = raw_cmp.trim().to_owned();
        if trimmed.is_empty() {
            continue;
        }
        let cmp_bars = load_one(trimmed.clone()).await;
        let pts: Vec<ComparePointDto> = compute_rebased_comparison_series(&base_bars, &cmp_bars)
            .into_iter()
            .map(|(timestamp, pct)| ComparePointDto { timestamp, pct })
            .collect();
        let sym_label = SymbolKey::parse(&trimmed)
            .map(|k| k.symbol)
            .unwrap_or_else(|_| trimmed.clone());
        series.push(CompareSeriesItemDto {
            ticker: trimmed,
            symbol: sym_label,
            points: pts,
        });
    }

    Ok(CompareSeriesResponse {
        base_ticker,
        series,
    })
}

/// Pre-warms multi-timeframe (`5m, 15m, 30m, 1H, 1W`) history for `HOSE:VNINDEX`, `HOSE:VN30`,
/// `HNX:VN30F1!`, and `QMV60` (offline-safe graceful degradation).
#[tauri::command]
pub async fn prewarm_priority_intraday(
    state: State<'_, AppState>,
    intervals: Option<Vec<String>>,
    max_tickers: Option<usize>,
    min_bars: Option<usize>,
) -> DesktopResult<PrewarmReportDto> {
    let svc = state.active_market_service();
    let parsed_ivs: Vec<Interval> = match intervals {
        Some(list) if !list.is_empty() => {
            let mut out = Vec::with_capacity(list.len());
            for raw in list {
                out.push(raw.parse::<Interval>()?);
            }
            out
        }
        _ => sumi_data::DEFAULT_PREWARM_INTERVALS.to_vec(),
    };
    let mut tickers = default_priority_prewarm_tickers();
    if let Some(cap) = max_tickers {
        tickers.truncate(cap.max(1));
    }
    let cfg = PrewarmConfig {
        tickers,
        intervals: parsed_ivs,
        min_bars_per_series: min_bars.unwrap_or(300).max(20),
        adjustment: Adjustment::Splits,
    };
    prewarm_priority_universe(&svc, &cfg)
        .await
        .map_err(DesktopError::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace_db::WorkspaceStore;
    use sumi_data::SqliteMarketStore;

    #[test]
    fn priority_mini_sync_selects_active_watchlist_over_first_and_falls_back_when_missing() {
        let store = SqliteMarketStore::open_in_memory().expect("in-memory market store");
        let ws = WorkspaceStore::open_in_memory().expect("in-memory workspace store");
        let first_wl = ws
            .list_watchlists()
            .expect("default watchlists")
            .into_iter()
            .next()
            .expect("seeded first watchlist");
        assert_ne!(first_wl.id, "wl_custom_active");

        ws.create_watchlist("wl_custom_active", "Danh mục theo dõi riêng")
            .expect("create custom active watchlist");
        for item in [
            "###SECTION:Dầu Khí & Viễn Thông",
            "HNX:PVS",
            "UPCOM:FOX",
            "MÃ ẨN #12",
            "HOSE:FPT/HOSE:VNINDEX",
            "NASDAQ:AAPL",
        ] {
            ws.add_watchlist_symbol("wl_custom_active", item)
                .expect("add watchlist item");
        }
        ws.set_kv(
            "workspace_settings",
            &serde_json::json!({ "activeWatchlistId": "wl_custom_active" }),
        )
        .expect("persist activeWatchlistId");

        let holdings = vec![
            SymbolKey::new("HOSE", "VNM").expect("VNM"),
            SymbolKey::new("HOSE", "MBB").expect("MBB"),
        ];
        let keys = collect_priority_mini_sync_keys(&store, &ws, holdings.clone(), &[]);
        let tickers: Vec<String> = keys.iter().map(SymbolKey::ticker).collect();
        assert_eq!(
            tickers,
            vec![
                "HOSE:VNINDEX",
                "HNX:VN30F1!",
                "HOSE:VNM",
                "HOSE:MBB",
                "HNX:PVS",
                "UPCOM:FOX",
            ],
            "must select activeWatchlistId instead of unconditionally appending wls.first()"
        );

        // Deleted/unknown activeWatchlistId must fall back cleanly to wls.first() and cap <= 45.
        ws.set_kv(
            "workspace_settings",
            &serde_json::json!({ "activeWatchlistId": "wl_deleted_id" }),
        )
        .expect("persist stale activeWatchlistId");
        let fallback_keys = collect_priority_mini_sync_keys(&store, &ws, holdings, &[]);
        assert!(fallback_keys.len() > 4);
        assert!(fallback_keys.len() <= MAX_PRIORITY_MINI_SYNC_SYMBOLS);
        assert_eq!(fallback_keys[0].ticker(), "HOSE:VNINDEX");
        assert_eq!(fallback_keys[1].ticker(), "HNX:VN30F1!");
    }

    #[test]
    fn priority_mini_sync_strictly_caps_at_45_preserving_anchors_and_real_holdings() {
        let store = SqliteMarketStore::open_in_memory().expect("in-memory market store");
        let ws = WorkspaceStore::open_in_memory().expect("in-memory workspace store");
        ws.create_watchlist("wl_big_60", "Big 60 Watchlist")
            .expect("create big watchlist");
        for idx in 0..60 {
            let c1 = (b'A' + ((idx / 26) as u8)) as char;
            let c2 = (b'A' + ((idx % 26) as u8)) as char;
            let tk = format!("HOSE:Z{c1}{c2}");
            ws.add_watchlist_symbol("wl_big_60", &tk)
                .expect("add symbol");
        }
        ws.set_kv(
            "workspace_settings",
            &serde_json::json!({ "activeWatchlistId": "wl_big_60" }),
        )
        .expect("persist activeWatchlistId");

        let holdings = vec![
            SymbolKey::new("HOSE", "FPT").expect("FPT"),
            SymbolKey::new("HOSE", "VNM").expect("VNM"),
            SymbolKey::new("HOSE", "MBB").expect("MBB"),
        ];
        let explicit = vec!["VNM".to_owned(), "HNX:MBS".to_owned()];
        let keys = collect_priority_mini_sync_keys(&store, &ws, holdings, &explicit);
        assert_eq!(keys.len(), MAX_PRIORITY_MINI_SYNC_SYMBOLS);
        assert_eq!(MAX_PRIORITY_MINI_SYNC_SYMBOLS, 45);
        assert_eq!(keys[0].ticker(), "HOSE:VNINDEX");
        assert_eq!(keys[1].ticker(), "HNX:VN30F1!");
        assert_eq!(keys[2].ticker(), "HOSE:FPT");
        assert_eq!(keys[3].ticker(), "HOSE:VNM");
        assert_eq!(keys[4].ticker(), "HOSE:MBB");
        assert_eq!(keys[5].ticker(), "HNX:MBS");
    }

    #[test]
    fn latest_d1_leg_fingerprint_detects_same_day_intraday_and_live_to_eod_finalization_without_false_0vol_trigger()
     {
        let store = SqliteMarketStore::open_in_memory().expect("in-memory market store");
        let vnm = SymbolKey::new("HOSE", "VNM").expect("VNM");
        let vnm_s = SeriesKey::new(&vnm, Interval::D1, Adjustment::Splits);
        let session_ms = 1_766_534_400_000; // 2026-12-24 00:00 UTC

        store
            .upsert_bars(
                &vnm_s,
                &[sumi_data::OhlcvBar::new(
                    session_ms,
                    53_000.0,
                    53_600.0,
                    52_900.0,
                    53_400.0,
                    1_200_000.0,
                )],
                "tradingview_live",
                None,
            )
            .unwrap();
        let fp_live_1 = latest_d1_leg_fingerprint(&store, &vnm, Adjustment::Splits);
        assert!(fp_live_1.is_live_source);

        // Same-day intraday quote move (`latest_ms` identical, close/volume changed) MUST change fingerprint!
        store
            .upsert_bars(
                &vnm_s,
                &[sumi_data::OhlcvBar::new(
                    session_ms,
                    53_000.0,
                    54_100.0,
                    52_900.0,
                    53_900.0,
                    1_850_000.0,
                )],
                "tradingview_live",
                None,
            )
            .unwrap();
        let fp_live_2 = latest_d1_leg_fingerprint(&store, &vnm, Adjustment::Splits);
        assert_ne!(fp_live_2, fp_live_1);

        // Post-15:05 ICT ATC finalization (`tradingview_live` -> `"tradingview"` even with same OHLCV) MUST change fingerprint!
        store
            .upsert_bars(
                &vnm_s,
                &[sumi_data::OhlcvBar::new(
                    session_ms,
                    53_000.0,
                    54_100.0,
                    52_900.0,
                    53_900.0,
                    1_850_000.0,
                )],
                "tradingview",
                None,
            )
            .unwrap();
        let fp_eod = latest_d1_leg_fingerprint(&store, &vnm, Adjustment::Splits);
        assert!(!fp_eod.is_live_source);
        assert_ne!(fp_eod, fp_live_2);

        // Merely stamping `updated_at_ms` for a 0-volume check MUST NOT falsely change fingerprint!
        store
            .stamp_series_meta_checked_at_ms_batch(
                std::slice::from_ref(&vnm_s),
                session_ms + 36_000_000,
            )
            .unwrap();
        let fp_after_0vol_stamp = latest_d1_leg_fingerprint(&store, &vnm, Adjustment::Splits);
        assert_eq!(fp_after_0vol_stamp, fp_eod);
    }

    #[test]
    fn compute_snapshot_rvol20_from_d1_bars_matches_causal_20_session_window() {
        let day_ms = 86_400_000_i64;
        let t0 = 1_760_000_000_000_i64;

        // Fewer than 21 bars (< 20 prior bars) must return (None, None) without look-ahead bias.
        let short_bars: Vec<sumi_data::OhlcvBar> = (0..20)
            .map(|i| {
                sumi_data::OhlcvBar::new(
                    t0 + i * day_ms,
                    1280.0,
                    1285.0,
                    1275.0,
                    1282.0,
                    600_000_000.0,
                )
            })
            .collect();
        assert_eq!(
            compute_snapshot_rvol20_from_d1_bars(&short_bars),
            (None, None)
        );

        // 20 prior sessions @ 600M + today @ 810M -> avg_vol20 = 600M, rvol20 = 1.35x.
        let mut vni_bars = short_bars;
        vni_bars.push(sumi_data::OhlcvBar::new(
            t0 + 20 * day_ms,
            1282.0,
            1292.0,
            1280.0,
            1290.5,
            810_000_000.0,
        ));
        let (rvol20, avg_vol20) = compute_snapshot_rvol20_from_d1_bars(&vni_bars);
        assert!((avg_vol20.expect("avg_vol20") - 600_000_000.0).abs() < 1e-6);
        assert!((rvol20.expect("rvol20") - 1.35).abs() < 1e-6);

        // Pre-open 0-volume bar preserves positive avg_vol20 for live WS tick recomputation while reporting 0.0x RVol.
        vni_bars.push(sumi_data::OhlcvBar::new(
            t0 + 21 * day_ms,
            1290.5,
            1290.5,
            1290.5,
            1290.5,
            0.0,
        ));
        let (rvol_preopen, avg_preopen) = compute_snapshot_rvol20_from_d1_bars(&vni_bars);
        // Prior 20 sessions now include nineteen 600M bars + one 810M bar -> avg = 610.5M
        assert!((avg_preopen.expect("avg_preopen") - 610_500_000.0).abs() < 1e-6);
        assert!((rvol_preopen.expect("rvol_preopen") - 0.0).abs() < 1e-6);
    }

    #[tokio::test]
    async fn search_symbols_excludes_khai_khoang_for_chung_khoan_and_ranks_hose_banks_ahead_of_upcom_and_foreign()
     {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::initialize(
            dir.path().join("mkt_search.db"),
            dir.path().join("ws_search.db"),
        )
        .unwrap();
        state.set_offline(true);

        let mk_sym = |ex: &str, sym: &str, desc: &str, icb: Option<&str>| {
            let mut r = sumi_data::ResolvedSymbol::from_cafef_vn_ticker(ex, sym, false);
            r.description = desc.to_owned();
            r.icb_name = icb.map(str::to_owned);
            r
        };

        for s in [
            mk_sym(
                "HOSE",
                "VCI",
                "Vietcap Securities",
                Some("Môi giới chứng khoán"),
            ),
            mk_sym(
                "HOSE",
                "HCM",
                "Chứng khoán TP.HCM",
                Some("Môi giới chứng khoán"),
            ),
            mk_sym(
                "HOSE",
                "VND",
                "Chứng khoán VNDIRECT",
                Some("Môi giới chứng khoán"),
            ),
            mk_sym("HNX", "AMC", "Khoáng sản Á Châu", Some("Khai khoáng chung")),
            mk_sym(
                "UPCOM",
                "MSR",
                "Masan High-Tech Materials",
                Some("Khai khoáng chung"),
            ),
            mk_sym(
                "HOSE",
                "BID",
                "Ngân hàng TMCP Đầu tư và Phát triển Việt Nam",
                Some("Ngân hàng"),
            ),
            mk_sym(
                "HOSE",
                "CTG",
                "Ngân hàng TMCP Công thương Việt Nam",
                Some("Ngân hàng"),
            ),
            mk_sym("UPCOM", "ABB", "Ngân hàng TMCP An Bình", Some("Ngân hàng")),
            mk_sym("EUROTLX", "AAABANK", "Ngân hàng EUROTLX Certificate", None),
        ] {
            state.market_store.upsert_symbol(&s).unwrap();
        }

        let ck = search_symbols_inner(
            &state,
            "chung khoan".to_owned(),
            Some("all".to_owned()),
            Some(25),
        )
        .await
        .unwrap();
        let ck_syms: Vec<&str> = ck.iter().map(|r| r.symbol.as_str()).collect();
        for broker in ["SSI", "VCI", "HCM", "VND", "SHS"] {
            assert!(
                ck_syms.contains(&broker),
                "expected Vietnamese securities broker {broker} in `chung khoan`, got {ck_syms:?}"
            );
        }
        assert!(
            !ck_syms.contains(&"AMC") && !ck_syms.contains(&"MSR"),
            "`chung khoan` MUST return 0 `Khai khoáng chung` mining stocks, got {ck_syms:?}"
        );

        let nh = search_symbols_inner(
            &state,
            "ngan hang".to_owned(),
            Some("all".to_owned()),
            Some(50),
        )
        .await
        .unwrap();
        let nh_tickers: Vec<&str> = nh.iter().map(|r| r.ticker.as_str()).collect();
        // All HOSE banks (`ACB`, `BID`, `CTG`, `MBB`, `TCB`, `VCB`) MUST rank strictly ahead of `UPCOM:ABB` and `EUROTLX:AAABANK`!
        let abb_idx = nh_tickers.iter().position(|&t| t == "UPCOM:ABB").unwrap();
        let foreign_idx = nh_tickers
            .iter()
            .position(|&t| t == "EUROTLX:AAABANK")
            .unwrap();
        for hose_bank in [
            "HOSE:ACB", "HOSE:BID", "HOSE:CTG", "HOSE:MBB", "HOSE:TCB", "HOSE:VCB",
        ] {
            let h_idx = nh_tickers
                .iter()
                .position(|&t| t == hose_bank)
                .unwrap_or_else(|| panic!("missing {hose_bank} in {nh_tickers:?}"));
            assert!(
                h_idx < abb_idx && abb_idx < foreign_idx,
                "{hose_bank} (idx={h_idx}) must rank ahead of UPCOM:ABB ({abb_idx}) and EUROTLX:AAABANK ({foreign_idx})"
            );
        }
    }

    #[tokio::test]
    async fn replay_pit_firewall_clamps_symbol_fundamentals_as_of_and_masks_unrevealed_blind_drill()
    {
        use chrono::NaiveDate;
        use sumi_core::replay::ReplayController;

        // 1. Verify ICT (UTC+7) boundary (`2022-05-15T17:00:00Z` == `2022-05-16T00:00:00+07:00` -> `2022-05-16`)
        let may16_ict_midnight_ms = NaiveDate::from_ymd_opt(2022, 5, 15)
            .unwrap()
            .and_hms_opt(17, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis();
        assert_eq!(
            timestamp_ms_to_ict_ymd(may16_ict_midnight_ms).as_deref(),
            Some("2022-05-16")
        );
        assert_eq!(
            clamp_pit_as_of_with_replay_cursor(None, Some(may16_ict_midnight_ms)).as_deref(),
            Some("2022-05-16")
        );
        assert_eq!(
            clamp_pit_as_of_with_replay_cursor(Some("2026-12-29"), Some(may16_ict_midnight_ms))
                .as_deref(),
            Some("2022-05-16")
        );
        assert_eq!(
            clamp_pit_as_of_with_replay_cursor(Some("2020-06-30"), Some(may16_ict_midnight_ms))
                .as_deref(),
            Some("2020-06-30")
        );
        assert_eq!(
            clamp_pit_as_of_with_replay_cursor(Some("malformed"), Some(may16_ict_midnight_ms))
                .as_deref(),
            Some("2022-05-16")
        );

        // 2. Initialize isolated temp AppState and seed `HOSE:ZZT` with 2013..2026 PIT BCTC + live 2026 `ResolvedSymbol`
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::initialize(
            dir.path().join("mkt_pit_replay.db"),
            dir.path().join("ws_pit_replay.db"),
        )
        .unwrap();
        state.set_offline(true);

        let mut test_sym = sumi_data::ResolvedSymbol::from_cafef_vn_ticker("HOSE", "ZZT", false);
        test_sym.description = "Công ty Cổ phần Kiểm Thử PIT".to_owned();
        test_sym.sector = Some("Công nghệ".to_owned());
        test_sym.market_cap_basic = Some(195_000_000_000_000.0); // 2026 live mcap (must NOT leak in Replay!)
        test_sym.total_revenue = Some(62_000_000_000_000.0);
        test_sym.price_earnings_ttm = Some(24.9);
        state.market_store.upsert_symbol(&test_sym).unwrap();

        let day_ms = 86_400_000_i64;
        let sym_key = SymbolKey::parse("HOSE:ZZT").unwrap();
        let mut pit_rows = Vec::new();
        let mut d1_bars = Vec::new();
        for fy in 2013..=2026 {
            for fq in 1..=4 {
                let (m, d) = match fq {
                    1 => (3, 31),
                    2 => (6, 30),
                    3 => (9, 30),
                    _ => (12, 31),
                };
                let pend_ms = NaiveDate::from_ymd_opt(fy, m, d)
                    .unwrap()
                    .and_hms_opt(0, 0, 0)
                    .unwrap()
                    .and_utc()
                    .timestamp_millis();
                let vis_ms = pend_ms + 25 * day_ms;
                pit_rows.push(sumi_data::EnrichedPitQuarterRow {
                    exchange: "HOSE".to_owned(),
                    symbol: "ZZT".to_owned(),
                    fiscal_year: fy,
                    fiscal_quarter: fq,
                    fye_month: 12,
                    period_end_ms: pend_ms,
                    published_at_ms: Some(vis_ms),
                    public_visible_ts_ms: vis_ms,
                    equity_vnd: Some(20_000_000_000_000.0),
                    charter_capital_vnd: Some(10_000_000_000_000.0),
                    share_premium_vnd: Some(0.0),
                    npat_parent_vnd: Some(1_000_000_000_000.0),
                    npat_total_vnd: Some(1_000_000_000_000.0),
                    eps_ttm: Some(3_000.0 + ((fy - 2013) as f64) * 200.0),
                    eps_yoy_pct: Some(20.0),
                    roe_pct: Some(22.5),
                    net_profit_yoy_pct: Some(20.0),
                    dilution_pct: Some(0.0),
                    source: "vndirect_finfo_v4".to_owned(),
                });
                d1_bars.push(OhlcvBar::new(
                    vis_ms, 50_000.0, 51_000.0, 49_000.0, 50_000.0, 800_000.0,
                ));
            }
        }
        state
            .market_store
            .upsert_enriched_pit_quarterly_fundamentals(&pit_rows, true, 500)
            .unwrap();
        state
            .market_store
            .upsert_bars(
                &SeriesKey::new(&sym_key, Interval::D1, Adjustment::Splits),
                &d1_bars,
                "tradingview",
                Some(true),
            )
            .unwrap();
        state
            .market_store
            .upsert_bars(
                &SeriesKey::new(&sym_key, Interval::D1, Adjustment::Unadjusted),
                &d1_bars,
                "tradingview",
                Some(true),
            )
            .unwrap();

        // Find bar index corresponding to Q1/2022 disclosure (`~2022-04-25 <= 2022-05-16`)
        let cut_idx = d1_bars
            .iter()
            .rposition(|b| b.timestamp <= may16_ict_midnight_ms)
            .unwrap();
        let base_candles: Vec<sumi_core::model::Candle> = d1_bars
            .iter()
            .map(|b| b.to_core_candle(Interval::D1))
            .collect();

        // 3. Active Unrevealed Blind Drill: querying masked alias, `HOSE:ZZT`, OR bare `ZZT` MUST return empty BLIND response!
        {
            let time_shift_ms = 300_000_000_000_i64;
            let scaled_bars =
                crate::state::scale_and_shift_ohlcv_bars(&d1_bars, 0.002, 1.0, time_shift_ms);
            let scaled_candles: Vec<sumi_core::model::Candle> = scaled_bars
                .iter()
                .map(|b| b.to_core_candle(Interval::D1))
                .collect();
            let mut ctrl = ReplayController::new();
            ctrl.start_at_base_index(&scaled_candles, cut_idx);
            *state.replay.lock().await = Some(crate::state::ReplayRuntime {
                ticker: "HOSE:ZZT".to_owned(),
                interval: Interval::D1,
                tracked_intervals: vec![Interval::D1],
                base_bars: scaled_bars,
                base_candles: scaled_candles,
                raw_base_bars: Some(d1_bars.clone()),
                controller: ctrl,
                speed_multiplier: 1.0,
                blind_drill: Some(crate::state::BlindDrillMeta {
                    enabled: true,
                    alias_code: "MÃ ẨN #9304".to_owned(),
                    price_scale: 0.002,
                    volume_scale: 1.0,
                    revealed: false,
                    real_ticker: "HOSE:ZZT".to_owned(),
                    cut_date: "2022-04-25".to_owned(),
                    time_shift_ms,
                }),
                replay_fired_once_alert_ids: HashSet::new(),
                replay_last_fired_bar_idx: HashMap::new(),
            });
        }

        for probe in ["MÃ ẨN #9304", "HOSE:ZZT", "ZZT", "hose:zzt"] {
            let masked = get_symbol_fundamentals_inner(&state, probe.to_owned(), None)
                .await
                .unwrap();
            assert_eq!(masked.exchange, "BLIND");
            assert_eq!(masked.source, "none");
            assert!(masked.sector.is_none());
            assert!(masked.pe.is_none());
            assert!(masked.quarterly_valuations.is_empty());
        }

        // 4. Revealed / Regular Bar Replay at `2022-04-25`: even when caller passes `as_of = None` or `2026-12-29`,
        //    `get_symbol_fundamentals_inner` MUST clamp to `2022-04-25` (`Q1/2022` latest, 2013..2022 Q1 full history, 0 leak of 2026!).
        {
            let mut rg = state.replay.lock().await;
            let rt = rg.as_mut().unwrap();
            rt.blind_drill.as_mut().unwrap().revealed = true;
            rt.base_bars = d1_bars.clone();
            rt.base_candles = base_candles.clone();
            rt.controller.jump_to_base_index(&rt.base_candles, cut_idx);
        }

        for req_as_of in [None, Some("2026-12-29".to_owned())] {
            let res = get_symbol_fundamentals_inner(&state, "HOSE:ZZT".to_owned(), req_as_of)
                .await
                .unwrap();
            assert_eq!(res.quarterly_valuations.first().unwrap().period, "Q1/2022");
            assert_eq!(res.quarterly_valuations.last().unwrap().period, "Q1/2013");
            assert_eq!(res.quarterly_valuations.len(), 37);
            assert!(
                res.market_cap_basic.is_none() && res.total_revenue.is_none(),
                "Live 2026 ResolvedSymbol snapshot metrics must never leak during historical Replay"
            );
        }
    }
}
