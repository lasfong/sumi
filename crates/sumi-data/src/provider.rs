use async_trait::async_trait;
use tokio::sync::broadcast;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::error::Result;
use crate::types::{
    Adjustment, BatchBarsResult, HistoryFetchOutput, Interval, LiveBarEvent, LiveQuote,
    ResolvedSymbol, SeriesKey, SymbolKey, SymbolSearchResult,
};

/// Active live candlestick stream backed by a broadcast channel and clean cancellation lifecycle.
///
/// Dropping this subscription automatically cancels the background WebSocket supervisor so
/// no socket or background Tokio task leaks. For deterministic cleanup (awaiting session deletion
/// and socket close), call [`Self::unsubscribe`].
pub struct BarSubscription {
    series: SeriesKey,
    tx: broadcast::Sender<LiveBarEvent>,
    rx: broadcast::Receiver<LiveBarEvent>,
    cancel: CancellationToken,
    task: Option<JoinHandle<()>>,
}

impl BarSubscription {
    #[must_use]
    pub fn new(
        series: SeriesKey,
        tx: broadcast::Sender<LiveBarEvent>,
        cancel: CancellationToken,
        task: JoinHandle<()>,
    ) -> Self {
        let rx = tx.subscribe();
        Self {
            series,
            tx,
            rx,
            cancel,
            task: Some(task),
        }
    }

    /// The `(exchange, symbol, interval, adjustment)` key associated with this stream.
    #[must_use]
    pub fn series(&self) -> &SeriesKey {
        &self.series
    }

    /// Creates an additional fan-out receiver listening to the exact same stream.
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<LiveBarEvent> {
        self.tx.subscribe()
    }

    /// Awaits the next candlestick event, skipping lagged notifications gracefully if a slow reader falls behind.
    pub async fn recv(&mut self) -> Option<LiveBarEvent> {
        loop {
            match self.rx.recv().await {
                Ok(ev) => return Some(ev),
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    }

    /// Signals cancellation, tears down the remote chart session, closes the WebSocket, and awaits exit.
    pub async fn unsubscribe(mut self) {
        self.cancel.cancel();
        if let Some(handle) = self.task.take() {
            let _ = handle.await;
        }
    }
}

impl Drop for BarSubscription {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// Active live quote stream backed by a broadcast channel and clean cancellation lifecycle.
pub struct QuoteSubscription {
    symbols: Vec<SymbolKey>,
    tx: broadcast::Sender<LiveQuote>,
    rx: broadcast::Receiver<LiveQuote>,
    cancel: CancellationToken,
    task: Option<JoinHandle<()>>,
}

impl QuoteSubscription {
    #[must_use]
    pub fn new(
        symbols: Vec<SymbolKey>,
        tx: broadcast::Sender<LiveQuote>,
        cancel: CancellationToken,
        task: JoinHandle<()>,
    ) -> Self {
        let rx = tx.subscribe();
        Self {
            symbols,
            tx,
            rx,
            cancel,
            task: Some(task),
        }
    }

    /// Instruments currently watched by this quote subscription.
    #[must_use]
    pub fn symbols(&self) -> &[SymbolKey] {
        &self.symbols
    }

    /// Creates an additional fan-out receiver listening to the exact same quote stream.
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<LiveQuote> {
        self.tx.subscribe()
    }

    /// Awaits the next merged quote update.
    pub async fn recv(&mut self) -> Option<LiveQuote> {
        loop {
            match self.rx.recv().await {
                Ok(q) => return Some(q),
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    }

    /// Signals cancellation, deletes the remote quote session, closes the WebSocket, and awaits exit.
    pub async fn unsubscribe(mut self) {
        self.cancel.cancel();
        if let Some(handle) = self.task.take() {
            let _ = handle.await;
        }
    }
}

impl Drop for QuoteSubscription {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// Per-symbol latest daily bar timestamp & session volume snapshot from `scanner.tradingview.com/vietnam/scan`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct VnScanPreflightEntry {
    /// Latest TradingView bar civil-day timestamp snapped to `00:00:00 UTC` of the ICT (`UTC+7`) session day.
    pub bar_day_utc_ms: Option<i64>,
    /// Reported session trading volume (`None` or `<= 0.0` when untraded).
    pub volume: Option<f64>,
}

/// Bulk market activity snapshot returned by [`MarketDataProvider::fetch_vn_scan_activity_preflight`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VnScanPreflightSnapshot {
    pub latest_by_symbol: std::collections::HashMap<String, VnScanPreflightEntry>,
    /// `true` when `vietnam/scan` returned the unpaginated full active TradingView Vietnam catalog
    /// (`totalCount >= 800 && totalCount <= 2500 && items.len() + 10 >= totalCount`), so non-watchlist
    /// symbols absent from `latest_by_symbol` are known to be delisted / unresolvable on TradingView WS.
    pub is_complete_catalog: bool,
}

impl VnScanPreflightSnapshot {
    /// Counts how many symbols in `vietnam/scan` have rolled over to `>= target_session_ms`
    /// (used for the `>= 50` CDN lag quorum guard in `eod_sync`).
    #[must_use]
    pub fn active_on_target_count(&self, target_session_ms: i64) -> usize {
        self.latest_by_symbol
            .values()
            .filter(|e| e.bar_day_utc_ms.is_some_and(|t| t >= target_session_ms))
            .count()
    }
}

/// Unified asynchronous abstraction over an upstream market data source
/// (implemented by [`crate::TradingViewFeed`] and mock/offline test doubles).
#[async_trait]
pub trait MarketDataProvider: Send + Sync {
    /// Searches symbols matching `query`, optionally filtered by `exchange` (e.g. `"HOSE"`, `"BINANCE"`).
    async fn search_symbols(
        &self,
        query: &str,
        exchange: Option<&str>,
        limit: usize,
    ) -> Result<Vec<SymbolSearchResult>>;

    /// Resolves authoritative instrument metadata (precision, tick ladder, Vietnam price bands, session).
    async fn resolve_symbol(&self, symbol: &SymbolKey) -> Result<ResolvedSymbol>;

    /// Retrieves historical OHLCV bars in ascending Unix-millisecond order, deduplicated, with `turnover`.
    ///
    /// - `num_bars`: target number of bars (when `from_ms` is `None`) or maximum bars cap.
    /// - `from_ms`: optional earliest Unix millisecond boundary enabling server pagination.
    async fn fetch_history(
        &self,
        series: &SeriesKey,
        num_bars: usize,
        from_ms: Option<i64>,
    ) -> Result<HistoryFetchOutput>;

    /// Rate-limited concurrent batch historical retrieval across many symbols (used by Scanner).
    async fn fetch_history_batch(
        &self,
        symbols: &[SymbolKey],
        interval: Interval,
        adjustment: Adjustment,
        num_bars: usize,
    ) -> BatchBarsResult;

    /// Subscribes to live real-time OHLCV bar updates for a single `(exchange, symbol, interval, adjustment)`.
    async fn subscribe_bars(&self, series: SeriesKey) -> Result<BarSubscription>;

    /// Subscribes to live real-time quote snapshots for one or more symbols.
    async fn subscribe_quotes(&self, symbols: Vec<SymbolKey>) -> Result<QuoteSubscription>;

    /// Bulk-lists the full Vietnam listed catalog (`HOSE`, `HNX`, `UPCOM`, indices & futures).
    /// Defaults to an empty list on mock/offline test doubles.
    async fn list_vn_universe_symbols(&self) -> Result<Vec<ResolvedSymbol>> {
        Ok(Vec::new())
    }

    /// Optional single-POST HTTP preflight (`~150ms` against `scanner.tradingview.com/vietnam/scan`)
    /// returning uppercase bare symbols (`"SYMBOL"`) whose reported session `volume` is `0` or `null`.
    /// Defaults to `Ok(None)` on mock/offline providers so standard WebSocket sync runs unchanged.
    async fn fetch_vn_zero_volume_symbols_preflight(
        &self,
    ) -> Result<Option<std::collections::HashSet<String>>> {
        Ok(None)
    }

    /// Optional single-POST HTTP preflight (`["name", "close", "volume", "time"]` against
    /// `scanner.tradingview.com/vietnam/scan`) returning each symbol's latest bar ICT civil-day
    /// `00:00:00 UTC` timestamp and session volume. Defaults to `Ok(None)` on mock/offline providers.
    async fn fetch_vn_scan_activity_preflight(&self) -> Result<Option<VnScanPreflightSnapshot>> {
        Ok(None)
    }

    /// Optional VNDirect `/v4/industry_classification` L2–L4 ICB taxonomy lookup (`symbol -> (icb_code, icb_name)`).
    /// Defaults to `Ok(None)` on mock/offline providers so unit tests remain 100% zero-egress.
    async fn fetch_vn_icb_classification_map(
        &self,
    ) -> Result<Option<std::collections::HashMap<String, (String, String)>>> {
        Ok(None)
    }
}
