#![warn(clippy::all, rust_2018_idioms)]

//! `sumi-data` — Cache-First Market Data Engine for Sumi v2.0.
//!
//! Combines:
//! - Pure-Rust `tradingview-rs` (`rustls-tls` only, no `user` / `wreq` / BoringSSL / CMake / Perl)
//!   with `ProData` -> `Data` automatic fallback and rate-limited batch fetching.
//! - Local SQLite `WITHOUT ROWID` clustered OHLCV store supporting KLineChart v10 `DataLoader`
//!   pagination (`Init`, `Forward { before_ms }`, `Backward { after_ms }`) with sub-millisecond reads,
//!   online gap-fill, monotonic >11,000-bar intraday retention, and 100% offline degradation.
//! - High-speed single-pass [`CafeFImporter`] seeding 471+ Vietnamese equities & indices.

pub mod cache_service;
pub mod cafef_importer;
pub mod eod_sync;
pub mod error;
pub mod expression;
pub mod logging;
pub mod paths;
pub mod personal_gateway;
pub mod pit_bctc_importer;
pub mod pit_tier_cache;
pub mod pit_valuation;
pub mod prewarm;
pub mod provider;
pub mod ram_cache;
pub mod rate_limit;
pub mod storage;
pub mod tradingview_feed;
pub mod types;

pub use cache_service::{BarsSwrPage, CachePolicy, MarketDataService, collect_bar_events_for};
pub use cafef_importer::{
    CafeFImportConfig, CafeFImportSummary, CafeFImporter, maybe_auto_backfill_workspace_cafef_raw,
};
pub use eod_sync::{
    EodSyncConfig, EodSyncProgress, EodSyncReport, discover_bundled_pit_bctc_csv,
    maybe_auto_hydrate_bundled_pit_bctc, run_vn_eod_sync_pipeline,
    should_auto_sync_seasonal_pit_bctc, upgrade_and_seed_market_store,
    vn_session_close_1505_ict_ms,
};
pub use error::{DataError, Result};
pub use expression::{
    BinOp, ExprNode, ParsedExpression, compute_rebased_comparison_series,
    evaluate_expression_ohlcv, is_synthetic_expression, parse_expression,
};
pub use logging::{RECOMMENDED_LOG_DIRECTIVES, build_safe_filter_spec, init_tracing};
pub use paths::{
    SqliteMigrationReceipt, count_missing_vn_sessions, format_ymd_utc,
    last_completed_vn_eod_trading_session_ms, latest_expected_vn_trading_session_ms,
    legacy_sumi_app_data_dirs, open_url_in_system_browser, sha256_bytes_hex, sha256_file_hex,
    sqlite_backup_atomic, sumi_config_dir, sumi_data_dir, user_home_dir, write_private_file_0600,
    yumeko_config_dir, yumeko_data_dir,
};
pub use personal_gateway::{
    AdvisorProfileSyncDto, FullPersonalGatewayBundle, PERSONAL_IPC_ERROR_PREFIX,
    PERSONAL_READ_SCOPE, PORTFOLIO_READ_SCOPE, PersonalGatewayError, PersonalScopeStatusDto,
    RealAnnualPerformanceRowDto, RealBrokerDividendRecord, RealBrokerTransactionRecord,
    RealHoldingItemDto, RealInstrumentKind, RealOpeningPositionDto,
    RealPortfolioWorkspaceSnapshotDto, RealSymbolContributionRowDto, SharedDoraemiCredentials,
    SharedResolvedSession, SumiPersonalGatewayClient, classify_vn_personal_instrument,
    compute_unsettled_vsd_t2_buy_volume_as_of, default_doraemi_credential_paths,
    ensure_fresh_personal_session, inspect_personal_scope_status,
    inspect_personal_scope_status_with_paths, is_os_pid_alive, normalize_personal_price_to_vnd,
    parse_advisor_profile_payload, parse_dividends_payload, parse_portfolio_workspace_payload,
    parse_transactions_page, query_stitched_d1_bars_readonly, read_shared_vault_json_readonly,
    reconstruct_pit_holdings_from_ledger_as_of, refresh_pit_vsd_t2_split_for_holdings,
    resolve_and_stitch_migrated_vn_symbol, resolve_shared_doraemi_session_with_paths,
    sync_personal_portfolio_from_doraemi, write_shared_vault_json,
};
pub use pit_bctc_importer::{
    CANONICAL_VN_27_COMMERCIAL_BANKS, DEFAULT_PIT_BCTC_CSV_FILENAME,
    DEFAULT_PIT_BCTC_MANIFEST_FILENAME, EnrichedPitQuarterRow, MIN_SQLITE_LOOKBACK_QUARTERS,
    PitBctcManifestV1, PitBctcSyncConfig, PitBctcSyncSummary, PitThreeStatementExtra,
    PitThreeStatementQuarterRow, VNDIRECT_BULK_SHARDS, VNDIRECT_SHARD_BS1_CODES,
    VNDIRECT_SHARD_BS2_CODES, VNDIRECT_SHARD_BS3A_CODES, VNDIRECT_SHARD_BS3B_CODES,
    VNDIRECT_SHARD_CF1A_CODES, VNDIRECT_SHARD_CF1B_CODES, VNDIRECT_SHARD_IS1_CODES,
    VNDIRECT_SHARD_IS2_CODES, VndirectStatementKind, classify_vndirect_consolidated_item,
    compute_ias33_pit_metrics_for_symbol, decumulate_ytd_cash_flows_for_symbol_rows,
    fetch_vndirect_icb_classification_map, fetch_vndirect_icb_classification_map_default,
    import_pit_bctc_csv_to_store, merge_append_only_full_pit_csv_rows,
    merge_append_only_pit_csv_rows, merge_earliest_valid_published_ms,
    recompute_pit_bctc_csv_and_hydrate, safe_pit_yoy_growth_pct,
    splice_and_enrich_incremental_full_pit_bctc, splice_and_enrich_incremental_pit_bctc,
    sync_pit_bctc_online, write_full_pit_bctc_csv_and_manifest, write_pit_bctc_csv_and_manifest,
};
pub use pit_tier_cache::{
    PitUniverseTierCache, clear_global_pit_tier_cache, sector_group_for_sector,
    sqlite_family_mtime_ms,
};
pub use pit_valuation::{
    PitLiveValuationSnapshot, SourcedDailyBar, compute_clamped_ttm_minority_leakage_pct,
    compute_pit_split_adjusted_live_valuation, compute_pit_split_adjusted_live_valuations_batch,
};
pub use prewarm::{
    DEFAULT_PREWARM_INTERVALS, PrewarmConfig, PrewarmReportDto, bars_per_vn_day,
    default_priority_prewarm_tickers, expected_vn_session_last_bar_ms, is_vn_series_fresh_at,
    prewarm_priority_universe, prewarm_priority_universe_at,
};
pub use provider::{
    BarSubscription, MarketDataProvider, QuoteSubscription, VnScanPreflightEntry,
    VnScanPreflightSnapshot,
};
pub use ram_cache::{RamCacheStats, SeriesRamCache};
pub use rate_limit::{RateLimitConfig, RateLimitPermit, RateLimitStats, TokenBucketRateLimiter};
pub use storage::{
    CacheBarsResult, CorporateEventMarker, FundamentalSnapshot, PIT_THREE_STATEMENT_EXTRA_COLUMNS,
    PitQuarterlyFundamentalRecord, QuarterlyFundamentalRow, SeriesMeta, SqliteMarketStore,
    StoreStats, VnFreshnessSummary, canonical_vn_fye_month, compute_pit_public_visible_ts_ms,
    compute_pit_public_visible_ts_ms_with_fye, compute_pit_public_visible_ts_ms_with_fye_and_auth,
    compute_tt96_public_visible_date, encode_sqlite_file_uri_immutable,
    is_vndirect_db_migration_ts_ms, load_full_pit_quarterly_fundamentals_for_symbols,
    local_market_write_epoch, open_sqlite_readonly_zero_mutation,
};
pub use tradingview_feed::{TradingViewConfig, TradingViewFeed};
pub use types::{
    Adjustment, BarQueryMode, BarsPage, BarsRequest, BatchBarsResult, DataSourceOrigin,
    HistoryFetchOutput, Interval, KLinePeriod, LiveBarEvent, LiveQuote, OhlcvBar, ResolvedSymbol,
    SeriesKey, SymbolKey, SymbolSearchResult, VariableTickTable, VariableTickTier,
    VietnamPriceBand, canonicalize_bar_timestamp_ms, compute_price_precision,
    infer_vn_exchange_for_ticker, match_vi_symbol_search_tokens, matches_vi_search_query,
    normalize_bars, normalize_exchange_alias, normalize_vi_search_ascii, vn_bluechip_search_rank,
    vn_sector_search_keywords,
};

/// Installs the deterministic process-level `ring` [`rustls::crypto::CryptoProvider`] once.
///
/// Required because `reqwest` (`0.12`) activates `rustls/ring` while `tradingview-rs` activates
/// `rustls/aws-lc-rs`; without an explicit default provider, `rustls 0.23` panics at runtime
/// whenever an HTTPS/WSS client initializes TLS.
#[allow(deprecated)]
pub fn ensure_rustls_crypto_provider() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

/// Returns unused free allocator pages to the OS kernel after temporary bulk batch scans or
/// 16-year simulations (`[P0-PERF-01]`, 100% Dual-OS `macOS + Windows MSVC` safe, `0` `std::os::unix`).
#[inline]
pub fn release_unused_allocator_pages() {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn malloc_zone_pressure_relief(zone: *mut core::ffi::c_void, goal: usize) -> usize;
        }
        // SAFETY: `malloc_zone_pressure_relief(NULL, 0)` is the documented thread-safe macOS
        // `libSystem` API instructing all `libmalloc` zones to release unused free pages to Mach VM.
        unsafe {
            let _ = malloc_zone_pressure_relief(core::ptr::null_mut(), 0);
        }
    }
}

#[cfg(test)]
mod tls_provider_tests {
    use super::*;

    #[test]
    fn ensure_rustls_crypto_provider_prevents_dual_feature_https_client_panic() {
        ensure_rustls_crypto_provider();
        assert!(rustls::crypto::CryptoProvider::get_default().is_some());
        let client = reqwest::Client::builder().https_only(true).build();
        assert!(client.is_ok());
    }
}
