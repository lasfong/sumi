//! Multi-Timeframe (`5m, 15m, 30m, 1H, 1W`) Priority Universe Pre-warmer (`Milestone M1`).
//!
//! Pre-fetches and caches intraday & weekly OHLCV history for Vietnam's core priority universe
//! (`HOSE:VNINDEX`, `HOSE:VN30`, `HNX:VN30F1!`, and `QMV60_SYMBOLS`) with strict offline-mode
//! graceful degradation and per-series error isolation (network hiccups never abort the batch).

use std::collections::HashSet;
use std::time::Instant;

use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};
use sumi_core::scanner::qmv_universe::QMV60_SYMBOLS;
use tracing::{debug, warn};

use crate::cache_service::MarketDataService;
use crate::error::Result;
use crate::paths::{count_missing_vn_sessions, latest_expected_vn_trading_session_ms};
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

/// Approximate number of candles per Vietnam exchange trading day (`09:00–11:30` & `13:00–14:45/15:00 ICT`).
#[must_use]
pub const fn bars_per_vn_day(iv: Interval) -> usize {
    match iv {
        Interval::M1 => 270,
        Interval::M5 => 56,
        Interval::M15 => 20,
        Interval::M30 => 10,
        Interval::H1 => 5,
        Interval::H4 => 2,
        Interval::D1 | Interval::W1 | Interval::MN1 => 1,
    }
}

/// Returns the expected closing bar open timestamp (UTC ms) for a completed Vietnam trading session
/// whose UTC day start (`00:00:00 UTC` = `07:00:00 ICT`) is `expected_day_start_ms`.
///
/// Anchored to the Vietnam afternoon session (`13:00–14:45 ICT`, `06:00–07:45 UTC`) so both
/// continuous closing candles (`14:30..14:44 ICT`) and ATC prints (`14:45 ICT`) are recognized
/// as complete with zero redundant after-hours, weekend, or holiday re-fetches.
#[must_use]
pub const fn expected_vn_session_last_bar_ms(expected_day_start_ms: i64, iv: Interval) -> i64 {
    match iv {
        Interval::D1 | Interval::W1 | Interval::MN1 => expected_day_start_ms,
        _ => {
            let afternoon_open_utc_ms = expected_day_start_ms.saturating_add(6 * 3_600_000);
            let dur = iv.duration_ms();
            let step = if dur > 0 { dur } else { 60_000 };
            let bucket_idx = (104 * 60_000 + 59_000) / step;
            afternoon_open_utc_ms.saturating_add(bucket_idx * step)
        }
    }
}

/// Pure Vietnam trading-session freshness check (`Upg-3`):
/// - For `1D / 1W / 1M` on `HOSE / HNX / UPCOM`: checks `count_missing_vn_sessions` against the
///   latest expected VN trading session (`expected_day_start_ms`, aligned to Monday for `1W` and
///   1st of month for `1M`).
/// - For intraday (`< 1D`) on `HOSE / HNX / UPCOM`: outside live matching hours (`>= 15:00 ICT`,
///   `< 09:00 ICT`, weekends, and statutory VN holidays), a series is fresh whenever
///   `latest_ms >= expected_vn_session_last_bar_ms(expected_day_start_ms, iv)` (`14:30..14:45 ICT`
///   closing bar, `14:00 ICT` for `1h`, `13:00 ICT` for `4h`). During live trading hours
///   (`09:00..15:00 ICT` on a VN trading day), checks `now_ms - latest_ms < iv.duration_ms()`.
#[must_use]
pub fn is_vn_series_fresh_at(sym: &SymbolKey, iv: Interval, latest_ms: i64, now_ms: i64) -> bool {
    if !matches!(sym.exchange.as_str(), "HOSE" | "HNX" | "UPCOM") {
        return now_ms.saturating_sub(latest_ms) < iv.duration_ms();
    }

    let (expected_ymd, expected_day_start_ms) = latest_expected_vn_trading_session_ms(now_ms);
    match iv {
        Interval::D1 => count_missing_vn_sessions(latest_ms, expected_day_start_ms) == 0,
        Interval::W1 => {
            let week_monday_ms = NaiveDate::parse_from_str(&expected_ymd, "%Y-%m-%d")
                .ok()
                .map(|d| {
                    let back = i64::from(d.weekday().num_days_from_monday());
                    expected_day_start_ms.saturating_sub(back * 86_400_000)
                })
                .unwrap_or(expected_day_start_ms);
            count_missing_vn_sessions(latest_ms, week_monday_ms) == 0
        }
        Interval::MN1 => {
            let month_start_ms = NaiveDate::parse_from_str(&expected_ymd, "%Y-%m-%d")
                .ok()
                .and_then(|d| NaiveDate::from_ymd_opt(d.year(), d.month(), 1))
                .map(|m1| {
                    sumi_core::data::days_from_civil(m1.year(), m1.month(), m1.day())
                        .saturating_mul(86_400_000)
                })
                .unwrap_or(expected_day_start_ms);
            count_missing_vn_sessions(latest_ms, month_start_ms) == 0
        }
        _ => {
            const ICT_OFFSET_MS: i64 = 7 * 3_600_000;
            let now_ict_ms = now_ms.saturating_add(ICT_OFFSET_MS);
            let ict_epoch_days = now_ict_ms.div_euclid(86_400_000);
            let ms_of_ict_day = now_ict_ms.rem_euclid(86_400_000);
            let in_vn_trading_hours =
                sumi_core::journal::is_vn_exchange_trading_day_days(ict_epoch_days)
                    && (9 * 3_600_000..15 * 3_600_000).contains(&ms_of_ict_day);
            if in_vn_trading_hours {
                now_ms.saturating_sub(latest_ms) < iv.duration_ms()
            } else {
                latest_ms >= expected_vn_session_last_bar_ms(expected_day_start_ms, iv)
            }
        }
    }
}

/// Pre-warms multi-timeframe OHLCV series into local SQLite + RAM cache.
///
/// - When `service.policy().offline_mode` is `true`, inspects local SQLite metadata only and
///   reports cold series under `skipped_offline` with zero network attempts and zero errors.
/// - When online, checks both `meta.bar_count >= cfg.min_bars_per_series` AND Vietnam session
///   freshness ([`is_vn_series_fresh_at`]), appending missing intraday/daily tail bars via
///   [`MarketDataService::revalidate_series`] (`WITHOUT ROWID` monotonic growth) with zero
///   redundant weekend/holiday fetches.
pub async fn prewarm_priority_universe<P: MarketDataProvider + 'static>(
    service: &MarketDataService<P>,
    cfg: &PrewarmConfig,
) -> Result<PrewarmReportDto> {
    prewarm_priority_universe_at(service, cfg, chrono::Utc::now().timestamp_millis()).await
}

/// Deterministic clock-injected variant of [`prewarm_priority_universe`].
pub async fn prewarm_priority_universe_at<P: MarketDataProvider + 'static>(
    service: &MarketDataService<P>,
    cfg: &PrewarmConfig,
    now_ms: i64,
) -> Result<PrewarmReportDto> {
    let started = Instant::now();
    let min_bars = cfg.min_bars_per_series.max(20);
    let is_offline = service.policy().offline_mode;
    let (_, expected_day_start_ms) = latest_expected_vn_trading_session_ms(now_ms);
    let expected_close_m15_ms =
        expected_vn_session_last_bar_ms(expected_day_start_ms, Interval::M15);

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
        let mirror_vn30f_unadj =
            sym_key.symbol.eq_ignore_ascii_case("VN30F1!") && cfg.adjustment == Adjustment::Splits;

        for &iv in &cfg.intervals {
            requested_series += 1;
            let series_key = SeriesKey::new(&sym_key, iv, cfg.adjustment);
            let existing_meta = service.store().series_meta(&series_key)?;
            if let Some(meta) = existing_meta
                && meta.bar_count >= min_bars
            {
                let recently_synced = meta.source == "tradingview"
                    && now_ms.saturating_sub(meta.updated_at_ms)
                        < service.policy().resync_cooldown_ms;
                let higher_tf_updated_for_session = !matches!(iv, Interval::W1 | Interval::MN1)
                    || meta.latest_ms >= expected_day_start_ms
                    || meta.updated_at_ms >= expected_close_m15_ms;
                let is_fresh = recently_synced
                    || (is_vn_series_fresh_at(&sym_key, iv, meta.latest_ms, now_ms)
                        && higher_tf_updated_for_session);
                if is_fresh {
                    already_warm_series += 1;
                    total_bars_cached = total_bars_cached.saturating_add(meta.bar_count);
                    continue;
                }

                if is_offline {
                    skipped_offline += 1;
                    continue;
                }

                let missing_vn_sessions =
                    count_missing_vn_sessions(meta.latest_ms, expected_day_start_ms).max(1);
                let gap_bars = (missing_vn_sessions * bars_per_vn_day(iv) + 16).clamp(32, 5_000);
                match service.revalidate_series(&series_key, gap_bars).await {
                    Ok(delta) => {
                        if mirror_vn30f_unadj && !delta.is_empty() {
                            let unadj_key = SeriesKey::new(&sym_key, iv, Adjustment::Unadjusted);
                            let _ = service.store().upsert_bars(
                                &unadj_key,
                                &delta,
                                "tradingview",
                                None,
                            );
                            service.ram_cache().merge_bars(&unadj_key, &delta, None);
                        }
                        let updated_count = service
                            .store()
                            .series_meta(&series_key)?
                            .map_or(meta.bar_count.saturating_add(delta.len()), |m| m.bar_count);
                        fetched_series += 1;
                        total_bars_cached = total_bars_cached.saturating_add(updated_count);
                        debug!(
                            series = %series_key,
                            delta_bars = delta.len(),
                            total_bars = updated_count,
                            "accumulated incremental tail bars into pre-warmed series"
                        );
                    }
                    Err(err) => {
                        warn!(series = %series_key, error = %err, "incremental pre-warm revalidation failed; continuing gracefully");
                        failed_series += 1;
                        if errors.len() < 16 {
                            errors.push(format!("{series_key}: {err}"));
                        }
                    }
                }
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
                    if mirror_vn30f_unadj {
                        let unadj_key = SeriesKey::new(&sym_key, iv, Adjustment::Unadjusted);
                        let _ = service.store().upsert_bars(
                            &unadj_key,
                            &page.bars,
                            "tradingview",
                            None,
                        );
                        service.ram_cache().merge_bars(&unadj_key, &page.bars, None);
                    }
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
        assert_eq!(list[0], "HOSE:VNINDEX");
        assert!(list.contains(&"HOSE:VN30".to_owned()));
        assert!(list.contains(&"HNX:VN30F1!".to_owned()));
        assert!(list.contains(&"HOSE:FPT".to_owned()));
        assert!(list.len() >= 60);
    }

    #[test]
    fn is_vn_series_fresh_at_avoids_weekend_and_holiday_refetches_while_detecting_next_session_gap()
    {
        use chrono::{TimeZone, Utc};

        let fpt = SymbolKey::new("HOSE", "FPT").unwrap();
        let vn30f = SymbolKey::new("HNX", "VN30F1!").unwrap();

        // Friday 2026-11-20 14:45 ICT = 07:45 UTC (ATC close)
        let fri_1445_ict_ms = Utc
            .with_ymd_and_hms(2026, 11, 20, 7, 45, 0)
            .unwrap()
            .timestamp_millis();
        // Friday 2026-11-20 14:15 ICT = 07:15 UTC (before 14:30..14:45 close!)
        let fri_1415_ict_ms = Utc
            .with_ymd_and_hms(2026, 11, 20, 7, 15, 0)
            .unwrap()
            .timestamp_millis();
        // Friday 2026-11-20 14:00 ICT = 07:00 UTC (1h closing candle)
        let fri_1400_ict_ms = Utc
            .with_ymd_and_hms(2026, 11, 20, 7, 0, 0)
            .unwrap()
            .timestamp_millis();

        // Check after-hours Friday 18:00 ICT (11:00 UTC), Sunday 10:00 ICT (03:00 UTC), Monday 08:30 ICT (01:30 UTC)
        for check_ms in [
            Utc.with_ymd_and_hms(2026, 11, 20, 11, 0, 0)
                .unwrap()
                .timestamp_millis(),
            Utc.with_ymd_and_hms(2026, 11, 22, 3, 0, 0)
                .unwrap()
                .timestamp_millis(),
            Utc.with_ymd_and_hms(2026, 11, 23, 1, 30, 0)
                .unwrap()
                .timestamp_millis(),
        ] {
            assert!(is_vn_series_fresh_at(
                &vn30f,
                Interval::M15,
                fri_1445_ict_ms,
                check_ms
            ));
            assert!(is_vn_series_fresh_at(
                &fpt,
                Interval::M5,
                fri_1445_ict_ms,
                check_ms
            ));
            assert!(is_vn_series_fresh_at(
                &fpt,
                Interval::H1,
                fri_1400_ict_ms,
                check_ms
            ));
            assert!(
                !is_vn_series_fresh_at(&vn30f, Interval::M15, fri_1415_ict_ms, check_ms),
                "14:15 ICT bar stopped before session close must be marked stale"
            );
        }

        // National Day holiday 2026-09-02 (Wednesday) 11:00 ICT (04:00 UTC):
        // Tue 2026-09-01 14:45 ICT (07:45 UTC) must stay fresh throughout the holiday!
        let tue_sep01_close_ms = Utc
            .with_ymd_and_hms(2026, 9, 1, 7, 45, 0)
            .unwrap()
            .timestamp_millis();
        let holiday_sep02_ms = Utc
            .with_ymd_and_hms(2026, 9, 2, 4, 0, 0)
            .unwrap()
            .timestamp_millis();
        assert!(is_vn_series_fresh_at(
            &vn30f,
            Interval::M15,
            tue_sep01_close_ms,
            holiday_sep02_ms
        ));

        // Monday 2026-11-23 15:25 ICT (08:25 UTC): Friday's 14:45 ICT bar is now STALE (`!fresh`)!
        let mon_1525_ict_ms = Utc
            .with_ymd_and_hms(2026, 11, 23, 8, 25, 0)
            .unwrap()
            .timestamp_millis();
        assert!(!is_vn_series_fresh_at(
            &vn30f,
            Interval::M15,
            fri_1445_ict_ms,
            mon_1525_ict_ms
        ));
    }

    #[tokio::test]
    async fn prewarm_accumulates_new_intraday_tail_when_bar_count_exceeds_300_and_skips_weekends() {
        use chrono::{TimeZone, Utc};
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct SessionAwareMockProvider {
            calls: AtomicUsize,
            mon_close_ms: i64,
        }

        #[async_trait]
        impl MarketDataProvider for SessionAwareMockProvider {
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
                    false,
                ))
            }

            async fn fetch_history(
                &self,
                key: &SeriesKey,
                count: usize,
                _from_ms: Option<i64>,
            ) -> Result<HistoryFetchOutput> {
                self.calls.fetch_add(1, Ordering::SeqCst);
                let step = key.interval.duration_ms();
                let n = count.min(24);
                let start = self.mon_close_ms - ((n as i64 - 1) * step);
                let bars: Vec<OhlcvBar> = (0..n)
                    .map(|i| {
                        let p = 1_350.0 + (i as f64) * 0.5;
                        OhlcvBar::new(
                            start + (i as i64) * step,
                            p,
                            p + 1.0,
                            p - 1.0,
                            p + 0.2,
                            5_000.0,
                        )
                    })
                    .collect();
                Ok(HistoryFetchOutput {
                    bars,
                    symbol_info: None,
                    reached_start_of_history: false,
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
                Err(DataError::Offline("unused".to_owned()))
            }

            async fn subscribe_quotes(
                &self,
                _symbols: Vec<SymbolKey>,
            ) -> Result<QuoteSubscription> {
                Err(DataError::Offline("unused".to_owned()))
            }
        }

        let tmp = tempfile::tempdir().unwrap();
        let store = SqliteMarketStore::open(tmp.path().join("prewarm_acc.db")).unwrap();
        let vn30f = SymbolKey::new("HNX", "VN30F1!").unwrap();
        let split_m15 = SeriesKey::new(&vn30f, Interval::M15, Adjustment::Splits);

        let fri_close_ms = Utc
            .with_ymd_and_hms(2026, 11, 20, 7, 45, 0)
            .unwrap()
            .timestamp_millis();
        let sun_check_ms = Utc
            .with_ymd_and_hms(2026, 11, 22, 3, 0, 0)
            .unwrap()
            .timestamp_millis();
        let mon_close_ms = Utc
            .with_ymd_and_hms(2026, 11, 23, 7, 45, 0)
            .unwrap()
            .timestamp_millis();
        let mon_1525_ms = Utc
            .with_ymd_and_hms(2026, 11, 23, 8, 25, 0)
            .unwrap()
            .timestamp_millis();

        // Seed 320 (>= 300!) 15m bars ending Friday 14:45 ICT
        let seed_bars: Vec<OhlcvBar> = (0..320_i64)
            .map(|i| {
                let ts = fri_close_ms - (319 - i) * 900_000;
                OhlcvBar::new(ts, 1_330.0, 1_332.0, 1_329.0, 1_331.0, 4_000.0)
            })
            .collect();
        store
            .upsert_bars(&split_m15, &seed_bars, "cafef_seed", Some(false))
            .unwrap();

        let provider = Arc::new(SessionAwareMockProvider {
            calls: AtomicUsize::new(0),
            mon_close_ms,
        });
        let svc = MarketDataService::new(
            Arc::clone(&provider),
            store.clone(),
            CachePolicy {
                resync_cooldown_ms: 0,
                ..CachePolicy::default()
            },
        );
        let cfg = PrewarmConfig {
            tickers: vec!["HNX:VN30F1!".to_owned()],
            intervals: vec![Interval::M15],
            min_bars_per_series: 300,
            adjustment: Adjustment::Splits,
        };

        // 1. Sunday run: 0 network fetches because Friday 14:45 ICT is already fresh!
        let sun_rep = prewarm_priority_universe_at(&svc, &cfg, sun_check_ms)
            .await
            .unwrap();
        assert_eq!(sun_rep.already_warm_series, 1);
        assert_eq!(sun_rep.fetched_series, 0);
        assert_eq!(provider.calls.load(Ordering::SeqCst), 0);

        // 2. Monday 15:25 ICT run: even though `bar_count == 320 >= 300`, appends Monday bars & mirrors Unadjusted!
        let mon_rep = prewarm_priority_universe_at(&svc, &cfg, mon_1525_ms)
            .await
            .unwrap();
        assert_eq!(mon_rep.fetched_series, 1);
        assert_eq!(provider.calls.load(Ordering::SeqCst), 1);
        let new_meta = store.series_meta(&split_m15).unwrap().unwrap();
        assert!(
            new_meta.bar_count > 320,
            "Intraday bars must accumulate past 320, got {}",
            new_meta.bar_count
        );
        assert_eq!(new_meta.latest_ms, mon_close_ms);
        let unadj_meta = store
            .series_meta(&SeriesKey::new(
                &vn30f,
                Interval::M15,
                Adjustment::Unadjusted,
            ))
            .unwrap()
            .unwrap();
        assert_eq!(unadj_meta.latest_ms, mon_close_ms);
    }
}
