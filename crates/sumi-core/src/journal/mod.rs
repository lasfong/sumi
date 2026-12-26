//! Pure `f64`/`i64`, `wasm32-unknown-unknown`-compatible Vietnam & Multi-Asset Market Microstructure,
//! Friction-Aware Position Sizing Risk Planner, and Structured Trade Journal (`Milestone R10 / Wave 9`).
//!
//! Enforces statutory Vietnam `HOSE` / `HNX` / `UPCOM` / `VN30F` tick ladders, daily price bands
//! (`±7%` / `±10%` / `±15%` with tier-aware ceiling-down / floor-up tick rounding), `100`-share board lots,
//! `VN30F` `100,000 VND/pt` (`100 kVND/pt`) contract multiplier & `17%` margin, `T+2` VSD local-timezone
//! settlement, all-in stop-out risk sizing (`commission_bps + tax_sell_bps + slippage_bps`),
//! `DEF-001` Bar Replay causal visibility, and formula-injection-safe CSV/Markdown exports.

pub mod ledger;
pub mod market_rules;
pub mod nukida_stats;
pub mod planner;
#[cfg(test)]
mod tests;

pub use ledger::{
    ChecklistState, JournalAnalytics, JournalEntry, JournalEntrySource, JournalEntryStatus,
    JournalSetupBreakdown, MAX_JOURNAL_ENTRIES, MAX_JOURNAL_NOTE_BYTES, MistakeTag, SetupTag,
    TradeJournalStore, sanitize_csv_cell,
};
pub use market_rules::{
    DailyPriceBand, ExchangeVenue, FifoSettlementSummary, HNX_LISTED_SYMBOLS, HoldingLot,
    ResolvedVnPriceUnit, UPCOM_LISTED_SYMBOLS, UnadjustedAnchoredBand, VIETNAM_HOLIDAYS_V1,
    VSD_T2_CUTOVER_YMD, VnPriceUnit, add_vn_trading_days, align_unadjusted_closes_vnd,
    causal_settlement_eval_timestamp, clamp_vn_quote_timestamp_ms, compute_daily_price_band,
    compute_daily_price_band_with_resolved_unit, compute_fifo_holding_lots,
    compute_fifo_holding_lots_with_bar_secs, compute_settlement_timestamp,
    compute_settlement_timestamp_for_venue, compute_unadjusted_anchored_daily_band,
    floor_to_board_lot, infer_series_quote_scale, is_session_locked_ceiling_no_ask,
    is_session_locked_floor_no_bid, is_us_nyse_dst_day, is_vn_exchange_holiday_ymd,
    is_vn_exchange_symbol, is_vn_exchange_trading_day_days, is_vn_live_matching_window,
    last_completed_vn_eod_session_days, latest_active_or_completed_vn_session_days,
    quantize_adjusted_exec_price_from_unadjusted, resolve_ex_split_unadjusted_ref_vnd,
    round_down_to_tick, round_up_to_tick, snap_to_nearest_tick, step_one_tick_above,
    step_one_tick_below, tick_size_at_price, us_nyse_regular_close_tod_utc,
    vn_trading_days_between,
};
pub use nukida_stats::{
    NukidaEntryTriggerKind, NukidaFactorAuditRecord, NukidaQuarantineStatsReport,
    compute_nukida_quarantined_journal_stats,
};
pub use planner::{
    PlanWarning, TradePlanComputed, TradePlanError, TradePlanInput, TrancheOrderTicket,
    compute_qmv_tranche_tickets, compute_trade_plan,
};
