//! Multi-Timeframe (`5m, 15m, 30m, 1H, 1W`) Priority Universe Pre-warmer (`Milestone M1`).
//!
//! Pre-fetches and caches intraday & weekly OHLCV history for Vietnam's core priority universe
//! (`HOSE:VNINDEX`, `HOSE:VN30`, `HNX:VN30F1!`, and `QMV60_SYMBOLS`) with strict offline-mode
//! graceful degradation and per-series error isolation (network hiccups never abort the batch).

use std::collections::HashSet;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use sumi_core::scanner::qmv_universe::QMV60_SYMBOLS;
use tracing::{debug, warn};

use crate::cache_service::MarketDataService;
use crate::error::Result;
use crate::provider::MarketDataProvider;
use crate::types::{
    Adjustment, BarQueryMode, BarsRequest, Interval, SeriesKey, SymbolKey,
    infer_vn_exchange_for_ticker,
};

/// Canonical timeframes pre-warmed for Multi-Timeframe (`1W -> 1D -> 1H -> 30m -> 15m -> 5m`)
/// QMV × Medio × Nukida execution.
pub const DEFAULT_PREWARM_INTERVALS: [Interval; 5] = [
    Interval::M5,
    Interval::M15,
    Interval::M30,
    Interval::H1,
    Interval::W1,
];

/// Returns the deduplicated priority universe tickers (`HOSE:VNINDEX`, `HOSE:VN30`, `HNX:VN30F1!`,
/// and all `QMV60` equities prefixed with their canonical Vietnam exchange).
#[must_use]
pub fn default_priority_prewarm_tickers() -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(QMV60_SYMBOLS.len() + 3);
    for core in ["HOSE:VNINDEX", "HOSE:VN30", "HNX:VN30F1!"] {
        if seen.insert(core.to_owned()) {
            out.push(core.to_owned());
        }
    }
    for sym in QMV60_SYMBOLS {
        let ex = infer_vn_exchange_for_ticker(sym, false);
        let ticker = format!("{ex}:{sym}");
        if seen.insert(ticker.clone()) {
            out.push(ticker);
        }
    }
    out
}

/// Configuration for [`prewarm_priority_universe`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrewarmConfig {
    pub tickers: Vec<String>,
    pub intervals: Vec<Interval>,
    pub min_bars_per_series: usize,
    pub adjustment: Adjustment,
}

impl Default for PrewarmConfig {
    fn default() -> Self {
        Self {
            tickers: default_priority_prewarm_tickers(),
            intervals: DEFAULT_PREWARM_INTERVALS.to_vec(),
            min_bars_per_series: 300,
            adjustment: Adjustment::Splits,
        }
    }
}

/// Telemetry summary emitted by [`prewarm_priority_universe`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrewarmReportDto {
    pub requested_series: usize,
    pub already_warm_series: usize,
    pub fetched_series: usize,
    pub total_bars_cached: usize,
    pub skipped_offline: usize,
    pub failed_series: usize,
    pub errors: Vec<String>,
    pub elapsed_ms: u64,
}

/// Pre-warms multi-timeframe OHLCV series into local SQLite + RAM cache.
///
/// - When `service.policy().offline_mode` is `true`, inspects local SQLite metadata only and
///   reports cold series under `skipped_offline` with zero network attempts and zero errors.
/// - When online, skips series that already have `>= cfg.min_bars_per_series` cached bars and
///   isolates individual upstream errors cleanly so transient timeouts never abort the batch.
pub async fn prewarm_priority_universe<P: MarketDataProvider + 'static>(
    service: &MarketDataService<P>,
    cfg: &PrewarmConfig,
) -> Result<PrewarmReportDto> {
    let started = Instant::now();
    let min_bars = cfg.min_bars_per_series.max(20);
    let is_offline = service.policy().offline_mode;

    let mut requested_series = 0_usize;
    let mut already_warm_series = 0_usize;
    let mut fetched_series = 0_usize;
    let mut total_bars_cached = 0_usize;
    let mut skipped_offline = 0_usize;
    let mut failed_series = 0_usize;
    let mut errors = Vec::new();

    for raw_ticker in &cfg.tickers {
        let Ok(sym_key) = SymbolKey::parse(raw_ticker) else {
            failed_series += 1;
            if errors.len() < 16 {
                errors.push(format!("invalid_ticker:{raw_ticker}"));
            }
            continue;
        };
        for &iv in &cfg.intervals {
            requested_series += 1;
            let series_key = SeriesKey::new(&sym_key, iv, cfg.adjustment);
            let existing_meta = service.store().series_meta(&series_key)?;
            if let Some(meta) = existing_meta
                && meta.bar_count >= min_bars
            {
                already_warm_series += 1;
                total_bars_cached = total_bars_cached.saturating_add(meta.bar_count);
                continue;
            }

            if is_offline {
                skipped_offline += 1;
                continue;
            }

            let req = BarsRequest {
                key: series_key.clone(),
                mode: BarQueryMode::Init,
                limit: min_bars,
            };
            match service.get_bars(&req).await {
                Ok(page) if !page.bars.is_empty() => {
                    fetched_series += 1;
                    total_bars_cached = total_bars_cached.saturating_add(page.bars.len());
                    debug!(series = %series_key, bars = page.bars.len(), "pre-warmed series");
                }
                Ok(_) => {
                    failed_series += 1;
                    if errors.len() < 16 {
                        errors.push(format!("{series_key}: empty upstream response"));
                    }
                }
                Err(err) => {
                    warn!(series = %series_key, error = %err, "pre-warm fetch failed; continuing gracefully");
                    failed_series += 1;
                    if errors.len() < 16 {
                        errors.push(format!("{series_key}: {err}"));
                    }
                }
            }
        }
    }

    Ok(PrewarmReportDto {
        requested_series,
        already_warm_series,
        fetched_series,
        total_bars_cached,
        skipped_offline,
        failed_series,
        errors,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use async_trait::async_trait;

    use super::*;
    use crate::cache_service::CachePolicy;
    use crate::error::DataError;
    use crate::provider::{BarSubscription, QuoteSubscription};
    use crate::storage::SqliteMarketStore;
    use crate::types::{
        BatchBarsResult, HistoryFetchOutput, OhlcvBar, ResolvedSymbol, SymbolSearchResult,
    };

    struct MockPrewarmProvider;

    #[async_trait]
    impl MarketDataProvider for MockPrewarmProvider {
        async fn search_symbols(
            &self,
            _query: &str,
            _exchange: Option<&str>,
            _limit: usize,
        ) -> Result<Vec<SymbolSearchResult>> {
            Ok(Vec::new())
        }

        async fn resolve_symbol(&self, symbol: &SymbolKey) -> Result<ResolvedSymbol> {
            Ok(ResolvedSymbol::from_cafef_vn_ticker(
                &symbol.exchange,
                &symbol.symbol,
                symbol.symbol == "VNINDEX" || symbol.symbol == "VN30",
            ))
        }

        async fn fetch_history(
            &self,
            key: &SeriesKey,
            count: usize,
            _from_ms: Option<i64>,
        ) -> Result<HistoryFetchOutput> {
            if key.symbol == "FAILSYM" {
                return Err(DataError::Timeout("simulated timeout".to_owned()));
            }
            let step_ms = key.interval.duration_ms().max(60_000);
            let base_ts = 1_700_000_000_000_i64;
            let bars: Vec<OhlcvBar> = (0..count)
                .map(|i| {
                    let p = 50_000.0 + (i as f64) * 10.0;
                    OhlcvBar::new(
                        base_ts + (i as i64) * step_ms,
                        p,
                        p + 100.0,
                        p - 100.0,
                        p + 25.0,
                        10_000.0,
                    )
                })
                .collect();
            Ok(HistoryFetchOutput {
                bars,
                symbol_info: None,
                reached_start_of_history: true,
                pages_fetched: 1,
            })
        }

        async fn fetch_history_batch(
            &self,
            _symbols: &[SymbolKey],
            _interval: Interval,
            _adjustment: Adjustment,
            _num_bars: usize,
        ) -> BatchBarsResult {
            BatchBarsResult {
                successful: Vec::new(),
                failed: Vec::new(),
                elapsed_ms: 0,
            }
        }

        async fn subscribe_bars(&self, _key: SeriesKey) -> Result<BarSubscription> {
            Err(DataError::Offline("not used in prewarm test".to_owned()))
        }

        async fn subscribe_quotes(&self, _symbols: Vec<SymbolKey>) -> Result<QuoteSubscription> {
            Err(DataError::Offline("not used in prewarm test".to_owned()))
        }
    }

    #[tokio::test]
    async fn prewarm_priority_universe_handles_offline_skip_and_partial_network_errors() {
        let store = SqliteMarketStore::open_in_memory().unwrap();
        let provider = Arc::new(MockPrewarmProvider);

        let cfg = PrewarmConfig {
            tickers: vec![
                "HOSE:VNINDEX".to_owned(),
                "HNX:VN30F1!".to_owned(),
                "HOSE:FAILSYM".to_owned(),
            ],
            intervals: vec![Interval::M15, Interval::H1],
            min_bars_per_series: 40,
            adjustment: Adjustment::Splits,
        };

        // 1. Offline mode: zero network fetches, 6 skipped_offline, 0 errors
        let offline_svc = MarketDataService::new(
            Arc::clone(&provider),
            store.clone(),
            CachePolicy {
                offline_mode: true,
                cold_fetch_min_bars: 40,
                ..CachePolicy::default()
            },
        );
        let off_rep = prewarm_priority_universe(&offline_svc, &cfg).await.unwrap();
        assert_eq!(off_rep.requested_series, 6);
        assert_eq!(off_rep.fetched_series, 0);
        assert_eq!(off_rep.skipped_offline, 6);
        assert_eq!(off_rep.failed_series, 0);

        // 2. Online mode: fetches VNINDEX & VN30F1! (4 series), isolates FAILSYM (2 failed) cleanly
        let online_svc = MarketDataService::new(
            Arc::clone(&provider),
            store.clone(),
            CachePolicy {
                offline_mode: false,
                cold_fetch_min_bars: 40,
                ..CachePolicy::default()
            },
        );
        let on_rep = prewarm_priority_universe(&online_svc, &cfg).await.unwrap();
        assert_eq!(on_rep.requested_series, 6);
        assert_eq!(on_rep.fetched_series, 4);
        assert_eq!(on_rep.failed_series, 2);
        assert!(on_rep.total_bars_cached >= 160);

        // 3. Re-running online skips the 4 already-warm series immediately!
        let second_rep = prewarm_priority_universe(&online_svc, &cfg).await.unwrap();
        assert_eq!(second_rep.already_warm_series, 4);
        assert_eq!(second_rep.fetched_series, 0);
    }

    #[test]
    fn default_priority_tickers_include_vnindex_vn30_vn30f_and_qmv60() {
        let list = default_priority_prewarm_tickers();
        assert!(list.contains(&"HOSE:VNINDEX".to_owned()));
        assert!(list.contains(&"HOSE:VN30".to_owned()));
        assert!(list.contains(&"HNX:VN30F1!".to_owned()));
        assert!(list.contains(&"HOSE:FPT".to_owned()));
        assert!(list.len() >= 60);
    }
}
