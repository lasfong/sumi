#![warn(clippy::all, rust_2018_idioms)]

pub mod contract;
pub mod corporate_safety;
pub mod evidence;
pub mod reader;
pub mod weekly_plan;

pub use contract::{
    BacktestRequestV1, BacktestSummaryV1, Basis, BridgeError, BridgeResult, CandleBarV1,
    CandleSeriesV1, HistoricalMode, IndicatorColumnV1, IndicatorFrameV1, KT01GateVerdictV1,
    Kt01AfcSummary, Kt01ExecutionLevels, Kt01GateVerdict, Kt01PitFundamentalSummary,
    Kt01U3GateSummary, MtfAlignmentSummary, QuantityUnit, SUMI_CONTRACT_VERSION_V1,
    SUMI_KT01_VERDICT_VERSION_V1, Scale, TechnicalEvidenceBundleV1, TimeframeV1,
    candle_series_v1_to_sumi_bars, canonical_sha256_value, is_index_or_futures_symbol,
    normalize_price_to_sumi_vnd, normalize_sumi_vnd_to_kvnd, parse_provider_price_unit,
    scale_multiplier_to_sumi_chart, strip_exchange_prefix,
};
pub use corporate_safety::{
    AntiDelistingGateDto, BeneishMScoreDto, BeneishZone, BlackboxCalibrationReportDto,
    CalibrationCandidateScoreDto, CorporateSafetyAuditDto, DECHOW_F_UNCONDITIONAL_PROB,
    DivisionSymbolEntryDto, MAX_PIT_VALUATION_QUARTERS_HISTORY, PeriodFinancialInput,
    build_market_store_quarterly_valuations, calibrate_blackbox_proxy_series,
    compute_beneish_m_score_pair, evaluate_corporate_safety_ro,
    evaluate_full_pit_rows_corporate_safety, evaluate_market_store_corporate_safety,
    evaluate_market_store_corporate_safety_for_symbols, evaluate_market_store_corporate_safety_map,
    hydrate_symbol_valuations_and_safety_from_market_store,
    hydrate_symbol_valuations_and_safety_from_market_store_capped, open_strict_readonly_sqlite,
    pit_three_statement_row_to_period_input, read_corporate_safety_for_symbols_ro,
    read_corporate_safety_map_ro, read_division_daily_map_ro,
};
pub use evidence::{
    ExportedVerdictListItem, ExportedVerdictReceipt, evaluate_kt01_gate,
    evaluate_kt01_gate_with_macro_and_pit_context, evaluate_kt01_gate_with_pit_context,
    evaluate_kt01_gate_with_store_and_pit_context, export_kt01_verdict_to_disk,
    list_exported_verdicts, render_kt01_markdown, vn_as_of_end_of_day_ms,
};
pub use reader::{
    Dm01HoldingDto, Dm01WatchlistEntryDto, DnseLoadedSeries, EpisodicThesisDto,
    MacroObservationDto, NativeBbV41ChartPointDto, QmvActiveMoneyPointDto, QmvForeignFlowPointDto,
    QmvRealChartSeriesDto, QmvScreenerSnapshotDto, QmvStockBbPointDto, QmvStockBlackboxSnapshotDto,
    QmvTechnicalMetricsPointDto, ResearchExportVerificationDto, SectorBreadthSnapshotDto,
    TopDownSymbolContextDto, ValuationQuarterDto, Vm01MarketContextDto, YumekoBridgeStatus,
    YumekoPracticalBasketsDto, YumekoReadOnlyBridge, clear_bridge_runtime_caches,
    serialize_sumi_v4_signature_compact,
};
pub use weekly_plan::{
    WEEKLY_SCENARIO_META_PREFIX, WEEKLY_SCENARIO_PLAN_SCHEMA_V1, WeeklyFocusSymbolPlanV1,
    WeeklyPlanAdherenceScoreV1, WeeklyScenarioBranchV1, WeeklyScenarioPlanV1,
    WeeklySectorRotationPairV1, WeeklyVn30f1mHedgePlanV1, is_valid_iso_week_id,
    merge_best_weekly_scenario_plan, read_weekly_scenario_plan_from_cache_dir,
    read_weekly_scenario_plan_from_yumeko_ro_conn, weekly_plan_canonical_sha256,
};
