//! Immutable `SHA-256` Forward Shadow Scorecard (`Sổ Tiền Kiểm Hàng Ngày — 60 Phiên Thử Lửa`)
//! implementing `16_SUMI_EMPIRICAL_TRUST_AND_REGIME_REPORT.md` §5.2:
//! - Cryptographically seals daily `QMV × Medio × Nukida` EOD verdicts (`ACTIONABLE_LONG`,
//!   `WAIT_LIMIT`, `HARD_VETO`) with `SHA-256` hashes so retroactive tampering is impossible.
//! - Enforces Vietnam `T+2` settlement lock, `Limit Touch-Line` vs `ATO > +1.5%` gap-cancel rules,
//!   and `-0.25%` round-trip fee+tax when grading real forward `T+3`, `T+10`, and `T+20` outcomes.
//! - Evaluates all **05 Live Capital Promotion Gates** (`Zero Stale-Bar`, `100% Macro 9-Ball Gate`,
//!   `Positive Net Expectancy PF >= 1.35 & E[R] >= +0.20R`, `Shadow MaxDD <= 6.0%`, `Dojo >= 85/100`).

use std::collections::{BTreeSet, HashMap, HashSet};

use chrono::{Datelike, NaiveDate, TimeZone, Utc};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sumi_core::backtest::{
    AutonomousSimConfig, AutonomousSymbolInput, AutonomousTraderSim, PitFundamentalObs,
    QmvRealDailyObs,
};
use sumi_core::fox_dna::{PrecomputedCausalDiagnosisTape, apply_live_cand_q_gates_to_diagnosis};
use sumi_core::indicators::override_blackbox_bar_with_qmv_real;
use sumi_core::model::Candle;
use sumi_core::scanner::{
    MarketExposureCeiling, PitQuarterConfig, PitQuarterlyUniverseTable, PitUniverseFeedInput,
    QmvMoneyTier, QmvSector, QmvSectorGroup, QmvUniverseSymbolFeed,
    compute_qmv_topdown_radar_with_vnindex, lookup_qmv_profile, resolve_live_pit_dt1_dt2_tiers,
    resolve_live_pit_dt1_dt2_tiers_with_table,
};
use sumi_data::{
    Adjustment, BarQueryMode, Interval, OhlcvBar, PitQuarterlyFundamentalRecord, SeriesKey,
    SqliteMarketStore, SymbolKey,
};
use sumi_yumeko_bridge::{QmvTechnicalMetricsPointDto, YumekoReadOnlyBridge};

use crate::{MemoryResult, SumiAgentMemoryStore, sha256_str};

const ROUND_TRIP_FEE_TAX_PCT: f64 = 0.25;
pub const LIVE_BURN_IN_TARGET_SESSIONS: usize = 60;

const fn default_burn_in_target_60() -> usize {
    LIVE_BURN_IN_TARGET_SESSIONS
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForwardShadowEntryDto {
    pub entry_id: String,
    /// `"live_eod"` | `"replay_60d_audit"`
    pub seal_mode: String,
    pub seal_date: String,
    pub sealed_at_ms: i64,
    pub ticker: String,
    pub money_tier: String,
    pub source_actor: String,
    pub strategy_id: String,
    /// `"ACTIONABLE_LONG"` | `"WAIT_LIMIT"` | `"HARD_VETO"`
    pub verdict_kind: String,
    /// `"LIMIT_TOUCH_LINE"` | `"ATC_CLOSE"` | `"NONE"`
    pub order_type: String,
    pub nine_ball_ceiling: String,
    pub guard_change_alert: bool,
    pub vnindex_matched_date: bool,
    pub blackbox_provenance: String,
    pub blackbox_stars: u8,
    pub signal_close_price: f64,
    pub planned_entry_price: Option<f64>,
    pub stop_loss_price: Option<f64>,
    pub target_tp1_price: Option<f64>,
    pub dojo_discipline_score: f64,
    pub payload_sha256: String,
    pub sha256_valid: bool,
    pub fill_status: String,
    pub filled_date: Option<String>,
    pub filled_price: Option<f64>,
    pub ret_t3_net_pct: Option<f64>,
    pub ret_t10_net_pct: Option<f64>,
    pub ret_t20_net_pct: Option<f64>,
    pub realized_r_t20: Option<f64>,
    pub mfe_20d_pct: Option<f64>,
    pub mae_20d_pct: Option<f64>,
    pub veto_saved_loss: bool,
    pub status_stage: String,
    pub last_graded_bar_date: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromotionGateCheckDto {
    pub gate_id: String,
    pub title_vi: String,
    pub passed: bool,
    pub metric_label: String,
    pub target_label: String,
}

/// Per-strategy Advisory-Only live forward health telemetry (`Mũi C1` — Kill-Line `2.0x OOS MaxDD` & Frequency Drift).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StrategyHealthRowDto {
    pub strategy_id: String,
    pub strategy_label_vi: String,
    pub filled_trades_count: usize,
    pub distinct_sealed_sessions: usize,
    pub live_return_pct: f64,
    pub live_dd_pct: f64,
    pub reference_oos_max_dd_pct: f64,
    pub watch_line_dd_pct: f64,
    pub kill_line_dd_pct: f64,
    /// Consumed `%` of the path toward `kill_line_dd_pct` (`(live_dd_pct / kill_line_dd_pct) * 100.0`).
    pub distance_to_kill_line_pct: f64,
    pub trades_per_20_sessions: f64,
    pub expected_oos_trades_per_20_sessions: f64,
    /// `Some(actual_freq / expected_oos_freq)` once `distinct_sealed_sessions >= 15`; `None` on smaller samples.
    pub frequency_ratio: Option<f64>,
    pub frequency_drift_flagged: bool,
    /// `"KEEP"` | `"WATCH"` | `"FREQ_DRIFT"` | `"KILL_LINE_ALERT"`
    pub health_status: String,
    pub advisory_note_vi: String,
    pub advisory_only: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForwardScorecardDashboardDto {
    pub seal_mode: String,
    pub total_sealed_entries: usize,
    pub distinct_sealed_days: usize,
    #[serde(default = "default_burn_in_target_60")]
    pub burn_in_target_sessions: usize,
    #[serde(default)]
    pub burn_in_progress_pct: f64,
    #[serde(default)]
    pub stale_bars_count: usize,
    #[serde(default)]
    pub cand_k_armed_entries_count: usize,
    pub sha256_all_verified: bool,
    pub tampered_entries_count: usize,
    pub actionable_filled_count: usize,
    pub settled_t20_trades_count: usize,
    pub cancelled_ato_gap_count: usize,
    pub hard_veto_count: usize,
    pub hard_veto_settled_count: usize,
    pub hard_veto_true_positive_pct: f64,
    pub hit_rate_t3_pct: Option<f64>,
    pub hit_rate_t10_pct: Option<f64>,
    pub hit_rate_t20_pct: Option<f64>,
    pub avg_net_ret_t20_pct: Option<f64>,
    pub profit_factor: Option<f64>,
    pub expectancy_r: Option<f64>,
    pub shadow_portfolio_return_pct: f64,
    pub shadow_portfolio_max_dd_pct: f64,
    pub avg_dojo_discipline_score: f64,
    pub stale_free_days_pct: f64,
    pub qmv_real_provenance_pct: f64,
    pub macro_0_3_buy_violations: usize,
    /// `"READY_LIVE_CAPITAL"` | `"SHADOW_ACCUMULATING_SAMPLES"` | `"DEFENSIVE_HALF_SIZE"` | `"GATE_FAILED"`
    pub promotion_verdict: String,
    pub promotion_verdict_vi: String,
    pub gates: Vec<PromotionGateCheckDto>,
    pub entries: Vec<ForwardShadowEntryDto>,
    #[serde(default)]
    pub strategy_health: Vec<StrategyHealthRowDto>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SealBatchReceiptDto {
    pub seal_mode: String,
    pub as_of_date: String,
    pub nine_ball_ceiling: String,
    pub guard_change_alert: bool,
    pub sealed_actionable: usize,
    pub sealed_wait_limit: usize,
    pub sealed_hard_veto: usize,
    pub newly_settled_entries: usize,
    #[serde(default)]
    pub pit_universe_scanned: usize,
    #[serde(default)]
    pub cand_k_armed_sealed: usize,
}

#[must_use]
pub fn verify_forward_entry_integrity(e: &ForwardShadowEntryDto) -> bool {
    let expected = compute_forward_entry_sha256(
        &e.seal_mode,
        &e.seal_date,
        &e.ticker,
        &e.verdict_kind,
        &e.order_type,
        &e.nine_ball_ceiling,
        e.signal_close_price,
        e.planned_entry_price,
        e.stop_loss_price,
        e.target_tp1_price,
    );
    expected == e.payload_sha256.trim().to_ascii_lowercase()
}

fn parse_ymd_tuple(ymd: &str) -> Option<(i32, u32, u32)> {
    let d = NaiveDate::parse_from_str(ymd.trim(), "%Y-%m-%d").ok()?;
    Some((d.year(), d.month(), d.day()))
}

#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn compute_forward_entry_sha256(
    seal_mode: &str,
    seal_date: &str,
    ticker: &str,
    verdict_kind: &str,
    order_type: &str,
    nine_ball_ceiling: &str,
    signal_close_price: f64,
    planned_entry_price: Option<f64>,
    stop_loss_price: Option<f64>,
    target_tp1_price: Option<f64>,
) -> String {
    let canonical = format!(
        "fsc_v1|{seal_mode}|{seal_date}|{ticker}|{verdict_kind}|{order_type}|{nine_ball_ceiling}|{signal_close_price:.4}|{:.4}|{:.4}|{:.4}",
        planned_entry_price.unwrap_or(0.0),
        stop_loss_price.unwrap_or(0.0),
        target_tp1_price.unwrap_or(0.0),
    );
    sha256_str(&canonical)
}

fn format_ms_ymd(ts_ms: i64) -> String {
    let ts_sec = if ts_ms.abs() > 100_000_000_000 {
        ts_ms.div_euclid(1_000)
    } else {
        ts_ms
    };
    Utc.timestamp_opt(ts_sec, 0).single().map_or_else(
        || "1970-01-01".to_owned(),
        |d| d.format("%Y-%m-%d").to_string(),
    )
}

fn end_of_day_ms(ymd: &str) -> Option<i64> {
    let d = NaiveDate::parse_from_str(ymd.trim(), "%Y-%m-%d").ok()?;
    Some(d.and_hms_opt(23, 59, 59)?.and_utc().timestamp_millis())
}

fn sector_group_for(sec: QmvSector) -> QmvSectorGroup {
    match sec {
        QmvSector::Banking
        | QmvSector::Brokerage
        | QmvSector::RealEstate
        | QmvSector::ConstructionSteel => QmvSectorGroup::Group1FinancialLeverage,
        QmvSector::UtilitiesDefensive => QmvSectorGroup::Group3Defensive,
        QmvSector::MarketIndex => QmvSectorGroup::MarketIndex,
        _ => QmvSectorGroup::Group2OperatingCycle,
    }
}

impl SumiAgentMemoryStore {
    /// Seals a complete causal EOD batch (`QMV60` `DT1 + DT2`) at `as_of_date` (`None` = latest `HOSE:VNINDEX` bar date)
    /// into `forward_shadow_scorecard`, then immediately runs `settle_forward_shadow_outcomes`.
    pub fn seal_daily_shadow_batch(
        &self,
        market_store: &SqliteMarketStore,
        as_of_date: Option<&str>,
        seal_mode: &str,
    ) -> MemoryResult<SealBatchReceiptDto> {
        let mode_clean = if seal_mode == "replay_60d_audit" {
            "replay_60d_audit"
        } else {
            "live_eod"
        };

        let vni_sym = SymbolKey::new("HOSE", "VNINDEX")
            .map_err(|e| crate::AgentMemoryError::Validation(e.to_string()))?;
        let cutoff_ms = as_of_date.and_then(end_of_day_ms);
        let qmode = match cutoff_ms {
            Some(cut) => BarQueryMode::Forward {
                before_ms: cut.saturating_add(1),
            },
            None => BarQueryMode::Init,
        };
        let vni_bars = market_store
            .query_bars(
                &SeriesKey::new(&vni_sym, Interval::D1, Adjustment::Splits),
                qmode,
                400,
            )
            .map(|p| p.bars)
            .unwrap_or_default();
        let Some(last_vni_bar) = vni_bars.last() else {
            return Err(crate::AgentMemoryError::Validation(
                "Không tìm thấy dữ liệu HOSE:VNINDEX trong sumi_market.db".to_owned(),
            ));
        };
        let effective_ymd = format_ms_ymd(last_vni_bar.timestamp);
        let effective_cut_ms = end_of_day_ms(&effective_ymd).unwrap_or(last_vni_bar.timestamp);
        let vni_day = last_vni_bar.timestamp.div_euclid(86_400_000);

        // Fast idempotent short-circuit (`< 8ms`): if the daily batch for `(mode_clean, effective_ymd)`
        // was already sealed into `forward_shadow_scorecard`, settle any matured `T+3/T+10/T+20` outcomes
        // and return the sealed receipt immediately without re-scanning 1,600+ symbols!
        let existing_batch_summary = {
            let mut summary_opt = None;
            if let Ok(conn) = self.connect()
                && let Ok(mut stmt) = conn.prepare(
                    "SELECT source_actor, verdict_kind, nine_ball_ceiling, guard_change_alert
                     FROM forward_shadow_scorecard
                     WHERE seal_mode = ?1
                       AND seal_date = ?2
                       AND source_actor IN ('sumi_scanner_top', 'cand_k_armed_t1')",
                )
                && let Ok(rows) = stmt.query_map(params![mode_clean, &effective_ymd], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, i64>(3)?,
                    ))
                })
            {
                let mut existing_total = 0usize;
                let mut existing_act = 0usize;
                let mut existing_wait = 0usize;
                let mut existing_veto = 0usize;
                let mut existing_cand_k = 0usize;
                let mut existing_ceiling = String::from("2/3");
                let mut existing_guard = false;
                for item in rows.flatten() {
                    if existing_total == 0 {
                        existing_ceiling = item.2;
                        existing_guard = item.3 != 0;
                    }
                    existing_total += 1;
                    if item.0 == "cand_k_armed_t1" {
                        existing_cand_k += 1;
                    }
                    match item.1.as_str() {
                        "ACTIONABLE_LONG" => existing_act += 1,
                        "WAIT_LIMIT" => existing_wait += 1,
                        "HARD_VETO" => existing_veto += 1,
                        _ => {}
                    }
                }
                if existing_total > 0 {
                    summary_opt = Some((
                        existing_total,
                        existing_act,
                        existing_wait,
                        existing_veto,
                        existing_cand_k,
                        existing_ceiling,
                        existing_guard,
                    ));
                }
            }
            summary_opt
        };
        if let Some((
            existing_total,
            existing_act,
            existing_wait,
            existing_veto,
            existing_cand_k,
            existing_ceiling,
            existing_guard,
        )) = existing_batch_summary
        {
            let newly_settled = self.settle_forward_shadow_outcomes(market_store, mode_clean)?;
            return Ok(SealBatchReceiptDto {
                seal_mode: mode_clean.to_owned(),
                as_of_date: effective_ymd,
                nine_ball_ceiling: existing_ceiling,
                guard_change_alert: existing_guard,
                sealed_actionable: existing_act,
                sealed_wait_limit: existing_wait,
                sealed_hard_veto: existing_veto,
                newly_settled_entries: newly_settled,
                pit_universe_scanned: existing_total,
                cand_k_armed_sealed: existing_cand_k,
            });
        }

        let vni_candles: Vec<Candle> = vni_bars
            .iter()
            .map(|b| b.to_core_candle(Interval::D1))
            .collect();

        struct LoadedSym {
            ticker: String,
            symbol: String,
            exchange: String,
            group: QmvSectorGroup,
            tier: QmvMoneyTier,
            raw_px: Option<f64>,
            raw_candles: Vec<Candle>,
            matched_vni_date: bool,
            candles: Vec<Candle>,
        }

        let min_batch_ts_ms = effective_cut_ms.saturating_sub(560 * 86_400_000);
        let mut splits_batch = market_store
            .load_vn_d1_recent_bars_batch(min_batch_ts_ms, Some(effective_cut_ms))
            .unwrap_or_default();
        let mut unadj_batch = market_store
            .load_vn_d1_recent_bars_batch_for_adjustment(
                min_batch_ts_ms,
                Some(effective_cut_ms),
                Adjustment::Unadjusted,
            )
            .unwrap_or_default();

        let mut loaded: Vec<LoadedSym> = Vec::new();
        let all_syms = market_store
            .search_local_symbols("", None, 2_500)
            .unwrap_or_default();
        for s in all_syms {
            if !matches!(s.exchange.as_str(), "HOSE" | "HNX" | "UPCOM")
                || s.market_type == "index"
                || s.market_type == "futures"
                || s.symbol.starts_with("VN30F")
                || sumi_data::ResolvedSymbol::is_vn_market_index_symbol(&s.symbol)
                || sumi_data::cafef_importer::is_vn_covered_warrant_ticker(&s.symbol)
                || sumi_data::cafef_importer::is_vn_etf_or_fund_ticker(&s.symbol)
            {
                continue;
            }
            let prof_opt = lookup_qmv_profile(&s.symbol);
            let Ok(key) = SymbolKey::parse(&s.ticker) else {
                continue;
            };
            let tk_key = key.ticker();
            let sym_qmode = BarQueryMode::Forward {
                before_ms: effective_cut_ms.saturating_add(1),
            };
            let mut split_bars = match splits_batch.remove(&tk_key) {
                Some(b) if b.len() >= 60 => b,
                _ => match market_store.query_bars(
                    &SeriesKey::new(&key, Interval::D1, Adjustment::Splits),
                    sym_qmode,
                    280,
                ) {
                    Ok(p) => p.bars,
                    Err(_) => continue,
                },
            };
            if split_bars.len() < 60 {
                continue;
            }
            if split_bars.len() > 280 {
                split_bars.drain(0..(split_bars.len() - 280));
            }
            let last_sym_day = split_bars.last().unwrap().timestamp.div_euclid(86_400_000);
            let matched_vni_date = last_sym_day == vni_day;
            let mut raw_bars = unadj_batch.remove(&tk_key).unwrap_or_else(|| {
                market_store
                    .query_bars(
                        &SeriesKey::new(&key, Interval::D1, Adjustment::Unadjusted),
                        sym_qmode,
                        280,
                    )
                    .map(|p| p.bars)
                    .unwrap_or_default()
            });
            if raw_bars.len() > 280 {
                raw_bars.drain(0..(raw_bars.len() - 280));
            }
            let raw_px = raw_bars
                .last()
                .map(|b| b.close)
                .or_else(|| split_bars.last().map(|b| b.close));
            let raw_candles: Vec<Candle> = raw_bars
                .iter()
                .map(|b| b.to_core_candle(Interval::D1))
                .collect();
            let tier_cache = sumi_data::PitUniverseTierCache::global();
            let (sg, sec) = tier_cache.resolve_symbol_sector(Some(market_store), &s.symbol, None);
            let mut eff_tier = prof_opt.map_or(QmvMoneyTier::Dt3, |p| p.money_tier);
            if let Some(rpx) = raw_px
                && rpx > 0.0
                && rpx < 10_000.0
                && matches!(eff_tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2)
            {
                eff_tier = QmvMoneyTier::Dt3;
            }
            loaded.push(LoadedSym {
                ticker: s.ticker,
                symbol: s.symbol,
                exchange: s.exchange,
                group: if sg == QmvSectorGroup::MarketIndex {
                    sector_group_for(sec)
                } else {
                    sg
                },
                tier: eff_tier,
                raw_px,
                raw_candles,
                matched_vni_date,
                candles: split_bars
                    .iter()
                    .map(|b| b.to_core_candle(Interval::D1))
                    .collect(),
            });
        }

        let cutoff_sec = Some(effective_cut_ms.div_euclid(1_000));
        if loaded.len() >= 80 {
            let pit_inputs: Vec<PitUniverseFeedInput<'_>> = loaded
                .iter()
                .map(|l| PitUniverseFeedInput {
                    symbol: &l.ticker,
                    adjusted_candles: &l.candles,
                    raw_unadjusted_candles: (!l.raw_candles.is_empty())
                        .then_some(l.raw_candles.as_slice()),
                })
                .collect();
            let dynamic_tiers = resolve_live_pit_dt1_dt2_tiers(&pit_inputs, cutoff_sec);
            for l in &mut loaded {
                if let Some(&(dyn_tier, _)) = dynamic_tiers.get(&l.symbol.to_ascii_uppercase()) {
                    l.tier = dyn_tier;
                } else {
                    l.tier = QmvMoneyTier::Dt3;
                }
            }
        } else if loaded.len() <= 20 {
            for l in &mut loaded {
                if l.tier == QmvMoneyTier::Dt3 && l.raw_px.unwrap_or(0.0) >= 10_000.0 {
                    l.tier = QmvMoneyTier::Dt2;
                }
            }
        }

        let feeds: Vec<QmvUniverseSymbolFeed<'_>> = loaded
            .iter()
            .map(|l| QmvUniverseSymbolFeed {
                symbol: &l.symbol,
                sector_group: l.group,
                money_tier: l.tier,
                raw_unadjusted_close: l.raw_px,
                candles: &l.candles,
            })
            .collect();
        let (breadth, nine_ball) =
            compute_qmv_topdown_radar_with_vnindex(&feeds, Some(&vni_candles), cutoff_sec);
        let ceiling_code = breadth.exposure_ceiling.code().to_owned();
        let guard_alert = nine_ball.guard_change_red_alert;
        let macro_locked_zero = ceiling_code == "0/3" || guard_alert;

        let bridge = YumekoReadOnlyBridge::discover_default();
        let bridge_avail = bridge.is_available();
        let qmv_real_syms: HashSet<String> = if bridge_avail {
            bridge.available_qmv_real_symbols().unwrap_or_default()
        } else {
            HashSet::new()
        };
        let target_qmv_syms: BTreeSet<String> = if bridge_avail && !qmv_real_syms.is_empty() {
            loaded
                .iter()
                .filter(|l| {
                    l.matched_vni_date && matches!(l.tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2)
                })
                .map(|l| l.symbol.to_ascii_uppercase())
                .filter(|s| qmv_real_syms.contains(s))
                .collect()
        } else {
            BTreeSet::new()
        };
        let preloaded_qmv_tech: HashMap<String, Vec<QmvTechnicalMetricsPointDto>> =
            if !target_qmv_syms.is_empty() {
                bridge
                    .preload_qmv_technical_metrics_series(&target_qmv_syms, Some(&effective_ymd))
                    .unwrap_or_default()
            } else {
                HashMap::new()
            };
        let all_pit_funda = market_store
            .load_all_pit_quarterly_fundamentals()
            .unwrap_or_default();

        let now_ms = Utc::now().timestamp_millis();

        // Chặng 4B: Run causal AutonomousTraderSim (`CAND_Q / CAND_K` PIT DT1/DT2 + U1..U7) up to `effective_ymd`
        // to seal `ArmedNextSessionOrder` (`BUY_LO_1 / ADD_LO_2 / ADD_LO_3`) directly from the live/PIT engine!
        let mut cand_k_armed_entries: Vec<ForwardShadowEntryDto> = Vec::new();
        let mut cand_k_armed_syms: HashSet<String> = HashSet::new();
        if !macro_locked_zero && let Some(end_ymd_tup) = parse_ymd_tuple(&effective_ymd) {
            let start_bar_ts = vni_bars
                .get(vni_bars.len().saturating_sub(140))
                .map_or(last_vni_bar.timestamp, |b| b.timestamp);
            let start_ymd_tup =
                parse_ymd_tuple(&format_ms_ymd(start_bar_ts)).unwrap_or(end_ymd_tup);
            let mut sim_inputs: Vec<AutonomousSymbolInput> = Vec::new();
            for item in loaded.iter().filter(|l| {
                l.matched_vni_date && matches!(l.tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2)
            }) {
                let sym_upper = item.symbol.to_ascii_uppercase();
                let qmv_real_by_ts = build_qmv_real_obs_by_ts(
                    preloaded_qmv_tech.get(&sym_upper).map(Vec::as_slice),
                    effective_cut_ms,
                );
                let pit_fundamentals: Vec<PitFundamentalObs> = all_pit_funda
                    .get(&sym_upper)
                    .map(|rows| {
                        rows.iter()
                            .filter(|r| r.public_visible_ts_ms <= effective_cut_ms)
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
                            .collect()
                    })
                    .unwrap_or_default();
                let venue_limit_pct = match item.exchange.as_str() {
                    "UPCOM" => 0.15,
                    "HNX" => 0.10,
                    _ => 0.07,
                };
                sim_inputs.push(AutonomousSymbolInput {
                    ticker: item.ticker.clone(),
                    symbol: item.symbol.clone(),
                    exchange: item.exchange.clone(),
                    venue_limit_pct,
                    adjusted_candles: item.candles.clone(),
                    raw_unadjusted_candles: if item.raw_candles.is_empty() {
                        item.candles.clone()
                    } else {
                        item.raw_candles.clone()
                    },
                    qmv_real_by_ts,
                    pit_fundamentals,
                });
            }
            if !sim_inputs.is_empty() {
                let sim = AutonomousTraderSim::new(
                    &vni_candles,
                    &sim_inputs,
                    PitQuarterConfig::default(),
                );
                let sim_cfg = AutonomousSimConfig {
                    start_ymd: start_ymd_tup,
                    end_ymd: end_ymd_tup,
                    ..AutonomousSimConfig::default()
                };
                let sim_rep = sim.run(&sim_cfg);
                if sim_rep.latest_nine_ball_ceiling != "0/3" {
                    for ord in sim_rep.armed_next_session_orders {
                        if !matches!(
                            ord.action_kind.as_str(),
                            "BUY_LO_1" | "ADD_LO_2" | "ADD_LO_3"
                        ) {
                            continue;
                        }
                        let sym_clean = ord
                            .ticker
                            .split(':')
                            .next_back()
                            .unwrap_or(&ord.ticker)
                            .to_ascii_uppercase();
                        if !cand_k_armed_syms.insert(sym_clean.clone()) {
                            continue;
                        }
                        let sig_px = ord.adj_order_price.max(1e-6);
                        let ent_px = Some(sig_px);
                        let sl_px = Some(ord.adj_stop_loss.max(1e-6));
                        let tp1_px = Some(ord.adj_target_price.max(sig_px * 1.02));
                        let sha = compute_forward_entry_sha256(
                            mode_clean,
                            &effective_ymd,
                            &ord.ticker,
                            "ACTIONABLE_LONG",
                            "LIMIT_TOUCH_LINE",
                            &ceiling_code,
                            sig_px,
                            ent_px,
                            sl_px,
                            tp1_px,
                        );
                        let prov = if qmv_real_syms.contains(&sym_clean) {
                            "qmv_real".to_owned()
                        } else {
                            "local_proxy_calibrated".to_owned()
                        };
                        cand_k_armed_entries.push(ForwardShadowEntryDto {
                            entry_id: format!(
                                "fsc_{mode_clean}_{effective_ymd}_{sym_clean}_cand_k_t1"
                            ),
                            seal_mode: mode_clean.to_owned(),
                            seal_date: effective_ymd.clone(),
                            sealed_at_ms: now_ms,
                            ticker: ord.ticker,
                            money_tier: ord.pit_money_tier,
                            source_actor: "cand_k_armed_t1".to_owned(),
                            strategy_id: ord.playbook,
                            verdict_kind: "ACTIONABLE_LONG".to_owned(),
                            order_type: "LIMIT_TOUCH_LINE".to_owned(),
                            nine_ball_ceiling: ceiling_code.clone(),
                            guard_change_alert: guard_alert,
                            vnindex_matched_date: true,
                            blackbox_provenance: prov,
                            blackbox_stars: 4,
                            signal_close_price: sig_px,
                            planned_entry_price: ent_px,
                            stop_loss_price: sl_px,
                            target_tp1_price: tp1_px,
                            dojo_discipline_score: 95.0,
                            payload_sha256: sha,
                            sha256_valid: true,
                            fill_status: "PENDING".to_owned(),
                            filled_date: None,
                            filled_price: None,
                            ret_t3_net_pct: None,
                            ret_t10_net_pct: None,
                            ret_t20_net_pct: None,
                            realized_r_t20: None,
                            mfe_20d_pct: None,
                            mae_20d_pct: None,
                            veto_saved_loss: false,
                            status_stage: "OPEN_PENDING".to_owned(),
                            last_graded_bar_date: None,
                        });
                    }
                }
            }
        }

        let mut actionable_cands: Vec<(f64, ForwardShadowEntryDto)> = Vec::new();
        let mut wait_cands: Vec<(f64, ForwardShadowEntryDto)> = Vec::new();
        let mut veto_cands: Vec<(f64, ForwardShadowEntryDto)> = Vec::new();
        let mut pit_universe_scanned = 0usize;

        for item in loaded.iter().filter(|l| {
            // Strictly enforce Zero Stale-Bar (`l.matched_vni_date`) across full PIT DT1 + DT2 universe!
            l.matched_vni_date && matches!(l.tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2)
        }) {
            pit_universe_scanned += 1;
            let sym_upper = item.symbol.to_ascii_uppercase();
            let lim_pct = match item.exchange.as_str() {
                "UPCOM" => 0.15,
                "HNX" => 0.10,
                _ => 0.07,
            };
            let (_, item_sector) = sumi_data::PitUniverseTierCache::global().resolve_symbol_sector(
                Some(market_store),
                &item.symbol,
                None,
            );
            let Some(mut diag) =
                sumi_core::fox_dna::evaluate_qmv_pa_unified_diagnosis_with_taxonomy(
                    Some(item.symbol.as_str()),
                    &item.candles,
                    (!item.raw_candles.is_empty()).then_some(item.raw_candles.as_slice()),
                    Some(vni_candles.as_slice()),
                    item.raw_px,
                    lim_pct,
                    Some(item.tier),
                    Some(item_sector),
                    false,
                )
            else {
                continue;
            };

            let mut prov = "sumi_native_bb_v41".to_owned();
            if let Some(real_bb) = lookup_causal_qmv_tech_point_as_of(
                preloaded_qmv_tech.get(&sym_upper).map(Vec::as_slice),
                &effective_ymd,
            ) {
                override_blackbox_bar_with_qmv_real(
                    &mut diag.qmv_blackbox,
                    real_bb.tmc,
                    real_bb.tma20,
                    real_bb.tma50,
                    real_bb.dspi,
                    real_bb.mpicp_all,
                    real_bb.trading_score,
                    real_bb.money_in_today,
                    real_bb.reversal_up_t_plus,
                );
                prov = "qmv_real".to_owned();
                sumi_core::fox_dna::recompute_diagnosis_after_blackbox_override(
                    &mut diag,
                    &item.candles,
                    true,
                    false,
                    true,
                );
            }

            let pit_obs: Vec<PitFundamentalObs> = all_pit_funda
                .get(&sym_upper)
                .map(|rows| {
                    rows.iter()
                        .filter(|r| r.public_visible_ts_ms <= effective_cut_ms)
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
                        .collect()
                })
                .unwrap_or_default();
            apply_live_cand_q_gates_to_diagnosis(
                &mut diag,
                &item.symbol,
                &item.candles,
                Some(vni_candles.as_slice()),
                &pit_obs,
                item.tier,
                Some(breadth.exposure_ceiling),
                breadth.vnindex_uptrend,
                Some(breadth.bbs20_pct),
                Some(breadth.index_breadth_divergence),
                all_pit_funda.len() >= 50,
                false,
            );

            let last_px = diag.last_close;
            let tier_code = item.tier.code().to_owned();
            let is_veto = macro_locked_zero
                || matches!(
                    diag.action_stance.as_str(),
                    "STAND_ASIDE_OR_REDUCE" | "AVOID" | "DEFENSIVE_TRIM"
                );

            if is_veto {
                let sha = compute_forward_entry_sha256(
                    mode_clean,
                    &effective_ymd,
                    &item.ticker,
                    "HARD_VETO",
                    "NONE",
                    &ceiling_code,
                    last_px,
                    None,
                    None,
                    None,
                );
                let danger_score = if matches!(
                    diag.qmv_cycle.node,
                    sumi_core::indicators::QmvCycleNode::Node6Breakdown
                        | sumi_core::indicators::QmvCycleNode::Node7Redistrib
                        | sumi_core::indicators::QmvCycleNode::Node8MarkdownPanic
                ) {
                    90.0 - f64::from(diag.qmv_blackbox.stars) * 8.0
                } else {
                    60.0 - f64::from(diag.qmv_blackbox.stars) * 5.0
                };
                veto_cands.push((
                    danger_score,
                    ForwardShadowEntryDto {
                        entry_id: format!(
                            "fsc_{mode_clean}_{effective_ymd}_{}_scanner",
                            item.symbol
                        ),
                        seal_mode: mode_clean.to_owned(),
                        seal_date: effective_ymd.clone(),
                        sealed_at_ms: now_ms,
                        ticker: item.ticker.clone(),
                        money_tier: tier_code,
                        source_actor: "sumi_scanner_top".to_owned(),
                        strategy_id: "HARD_VETO".to_owned(),
                        verdict_kind: "HARD_VETO".to_owned(),
                        order_type: "NONE".to_owned(),
                        nine_ball_ceiling: ceiling_code.clone(),
                        guard_change_alert: guard_alert,
                        vnindex_matched_date: item.matched_vni_date,
                        blackbox_provenance: prov,
                        blackbox_stars: diag.qmv_blackbox.stars,
                        signal_close_price: last_px,
                        planned_entry_price: None,
                        stop_loss_price: None,
                        target_tp1_price: None,
                        dojo_discipline_score: 94.0,
                        payload_sha256: sha,
                        sha256_valid: true,
                        fill_status: "VETO_BENCHMARK".to_owned(),
                        filled_date: None,
                        filled_price: None,
                        ret_t3_net_pct: None,
                        ret_t10_net_pct: None,
                        ret_t20_net_pct: None,
                        realized_r_t20: None,
                        mfe_20d_pct: None,
                        mae_20d_pct: None,
                        veto_saved_loss: false,
                        status_stage: "OPEN_PENDING".to_owned(),
                        last_graded_bar_date: None,
                    },
                ));
                continue;
            }

            // Non-veto (`9-Ball >= 1/3`): strictly seal Sumi v4 Signature (`M2 / M3 / Flip-Zone`) levels & SL <= 7.5%
            let swing_r = diag.fox_dna.optimal_fixed_r.clamp(1.6, 2.2);
            let is_wait = diag.action_stance == "WAIT_AT_KEYLEVEL";
            let uptrend_kl = (diag.pa_medio.trend
                == sumi_core::indicators::MedioTrendState::Uptrend)
                .then_some(diag.pa_medio.imp_keylevel)
                .flatten()
                .filter(|&k| k > 0.0 && k < last_px);
            let (entry_px, sl_px, tp1_px) = if let Some(ref sig) = diag.sumi_v4_signature {
                let fz = sig
                    .flip_zone_price
                    .filter(|&p| p > 0.0 && p < last_px)
                    .or(uptrend_kl)
                    .unwrap_or(last_px * 0.955);
                let lim = if is_wait && fz < last_px && fz > last_px * 0.90 {
                    fz
                } else {
                    sig.recommended_entry.min(last_px * 1.003)
                };
                let raw_sl = if is_wait && lim < last_px {
                    lim * 0.95
                } else {
                    sig.recommended_stop_loss.unwrap_or(fz.min(lim * 0.965))
                };
                let sl = raw_sl.max(lim * 0.925).min(lim * 0.985);
                let r = (lim - sl).max(lim * 0.015);
                let tp1 = sig
                    .recommended_target_hvn
                    .filter(|&hvn| hvn >= lim + 1.2 * r)
                    .unwrap_or(lim + swing_r * r);
                (lim, sl, tp1)
            } else {
                let kl = uptrend_kl.unwrap_or(last_px * 0.955);
                let lim = if is_wait && kl < last_px && kl > last_px * 0.91 {
                    kl
                } else {
                    last_px * 1.003
                };
                let sl = if is_wait {
                    (lim * 0.95).max(lim * 0.925)
                } else {
                    kl.min(lim * 0.965).max(lim * 0.925)
                };
                let r = (lim - sl).max(lim * 0.015);
                (lim, sl, lim + swing_r * r)
            };

            let verdict_kind = if is_wait {
                "WAIT_LIMIT"
            } else {
                "ACTIONABLE_LONG"
            };
            let strat_id = "SUMI_V4";
            let sha = compute_forward_entry_sha256(
                mode_clean,
                &effective_ymd,
                &item.ticker,
                verdict_kind,
                "LIMIT_TOUCH_LINE",
                &ceiling_code,
                last_px,
                Some(entry_px),
                Some(sl_px),
                Some(tp1_px),
            );
            let sig_prio = diag
                .sumi_v4_signature
                .as_ref()
                .map_or(50.0, |s| s.priority_score);
            let m2_m3_bonus = diag.sumi_v4_signature.as_ref().map_or(0.0, |s| {
                if s.buy_signal.is_actionable_entry() {
                    25.0
                } else {
                    0.0
                }
            });
            let rank_score = sig_prio + m2_m3_bonus + f64::from(diag.qmv_blackbox.stars) * 6.0;
            let dto = ForwardShadowEntryDto {
                entry_id: format!("fsc_{mode_clean}_{effective_ymd}_{}_scanner", item.symbol),
                seal_mode: mode_clean.to_owned(),
                seal_date: effective_ymd.clone(),
                sealed_at_ms: now_ms,
                ticker: item.ticker.clone(),
                money_tier: tier_code,
                source_actor: "sumi_scanner_top".to_owned(),
                strategy_id: strat_id.to_owned(),
                verdict_kind: verdict_kind.to_owned(),
                order_type: "LIMIT_TOUCH_LINE".to_owned(),
                nine_ball_ceiling: ceiling_code.clone(),
                guard_change_alert: guard_alert,
                vnindex_matched_date: item.matched_vni_date,
                blackbox_provenance: prov,
                blackbox_stars: diag.qmv_blackbox.stars,
                signal_close_price: last_px,
                planned_entry_price: Some(entry_px),
                stop_loss_price: Some(sl_px),
                target_tp1_price: Some(tp1_px),
                dojo_discipline_score: if item.matched_vni_date { 92.0 } else { 78.0 },
                payload_sha256: sha,
                sha256_valid: true,
                fill_status: "PENDING".to_owned(),
                filled_date: None,
                filled_price: None,
                ret_t3_net_pct: None,
                ret_t10_net_pct: None,
                ret_t20_net_pct: None,
                realized_r_t20: None,
                mfe_20d_pct: None,
                mae_20d_pct: None,
                veto_saved_loss: false,
                status_stage: "OPEN_PENDING".to_owned(),
                last_graded_bar_date: None,
            };
            if cand_k_armed_syms.contains(&sym_upper) {
                continue;
            }
            if verdict_kind == "ACTIONABLE_LONG" {
                actionable_cands.push((rank_score, dto));
            } else {
                wait_cands.push((rank_score, dto));
            }
        }

        actionable_cands.sort_by(|a, b| b.0.total_cmp(&a.0));
        wait_cands.sort_by(|a, b| b.0.total_cmp(&a.0));
        veto_cands.sort_by(|a, b| b.0.total_cmp(&a.0));

        let max_act_total = match ceiling_code.as_str() {
            "3/3" => 6,
            "2/3" => 4,
            "1/3" => 2,
            _ => 0,
        };
        let cand_k_sealed: Vec<ForwardShadowEntryDto> = cand_k_armed_entries
            .into_iter()
            .take(max_act_total)
            .collect();
        let rem_act = max_act_total.saturating_sub(cand_k_sealed.len());
        let sel_act: Vec<ForwardShadowEntryDto> = actionable_cands
            .into_iter()
            .take(rem_act)
            .map(|(_, d)| d)
            .collect();
        let sel_wait: Vec<ForwardShadowEntryDto> = wait_cands
            .into_iter()
            .take(if macro_locked_zero { 0 } else { 2 })
            .map(|(_, d)| d)
            .collect();
        let sel_veto: Vec<ForwardShadowEntryDto> = veto_cands
            .into_iter()
            .take(if macro_locked_zero { 5 } else { 3 })
            .map(|(_, d)| d)
            .collect();

        let cand_k_armed_sealed = cand_k_sealed.len();
        let total_actionable = cand_k_armed_sealed + sel_act.len();

        let mut to_insert = Vec::new();
        to_insert.extend(cand_k_sealed);
        to_insert.extend(sel_act);
        to_insert.extend(sel_wait.iter().cloned());
        to_insert.extend(sel_veto.iter().cloned());
        self.insert_sealed_entries_immutable(&to_insert)?;

        let newly_settled = self.settle_forward_shadow_outcomes(market_store, mode_clean)?;

        Ok(SealBatchReceiptDto {
            seal_mode: mode_clean.to_owned(),
            as_of_date: effective_ymd,
            nine_ball_ceiling: ceiling_code,
            guard_change_alert: guard_alert,
            sealed_actionable: total_actionable,
            sealed_wait_limit: sel_wait.len(),
            sealed_hard_veto: sel_veto.len(),
            newly_settled_entries: newly_settled,
            pit_universe_scanned,
            cand_k_armed_sealed,
        })
    }

    /// Seals a single chart symbol's live EOD diagnosis into `live_eod` (`1-Click Seal` from Co-Pilot / Agent).
    pub fn seal_single_symbol_shadow_entry(
        &self,
        market_store: &SqliteMarketStore,
        ticker_raw: &str,
        source_actor: &str,
        as_of_date: Option<&str>,
    ) -> MemoryResult<ForwardShadowEntryDto> {
        let sym = SymbolKey::parse(ticker_raw)
            .map_err(|e| crate::AgentMemoryError::Validation(e.to_string()))?;
        let cutoff_ms = as_of_date.and_then(end_of_day_ms);
        let qmode = match cutoff_ms {
            Some(cut) => BarQueryMode::Forward {
                before_ms: cut.saturating_add(1),
            },
            None => BarQueryMode::Init,
        };
        let bars = market_store
            .query_bars(
                &SeriesKey::new(&sym, Interval::D1, Adjustment::Splits),
                qmode,
                400,
            )
            .map(|p| p.bars)
            .unwrap_or_default();
        if bars.len() < 30 {
            return Err(crate::AgentMemoryError::Validation(format!(
                "Mã {} chưa đủ 30 phiên lịch sử để đóng dấu Sổ Tiền Kiểm",
                sym.ticker()
            )));
        }
        let vni_sym = SymbolKey::new("HOSE", "VNINDEX")
            .map_err(|e| crate::AgentMemoryError::Validation(e.to_string()))?;
        let vni_bars = market_store
            .query_bars(
                &SeriesKey::new(&vni_sym, Interval::D1, Adjustment::Splits),
                qmode,
                400,
            )
            .map(|p| p.bars)
            .unwrap_or_default();
        let sym_last = bars.last().unwrap();
        let seal_ymd = format_ms_ymd(sym_last.timestamp);
        let matched_vni = vni_bars.last().is_some_and(|vb| {
            vb.timestamp.div_euclid(86_400_000) == sym_last.timestamp.div_euclid(86_400_000)
        });
        let unadj_candles: Vec<Candle> = market_store
            .query_bars(
                &SeriesKey::new(&sym, Interval::D1, Adjustment::Unadjusted),
                qmode,
                400,
            )
            .ok()
            .map(|p| {
                p.bars
                    .iter()
                    .filter(|b| cutoff_ms.is_none_or(|cut| b.timestamp <= cut))
                    .map(|b| b.to_core_candle(Interval::D1))
                    .collect()
            })
            .unwrap_or_default();
        let raw_px = unadj_candles.last().map(|b| b.close);

        let candles: Vec<Candle> = bars
            .iter()
            .map(|b| b.to_core_candle(Interval::D1))
            .collect();
        let vni_candles: Vec<Candle> = vni_bars
            .iter()
            .map(|b| b.to_core_candle(Interval::D1))
            .collect();
        let is_deriv = sym.symbol.starts_with("VN30F");
        let tier_cache = sumi_data::PitUniverseTierCache::global();
        let known_tier = if is_deriv {
            None
        } else {
            let cut_sec = cutoff_ms.unwrap_or(sym_last.timestamp).div_euclid(1_000);
            Some(
                tier_cache
                    .resolve_pit_tier_fast(
                        Some(market_store),
                        &sym.symbol,
                        if as_of_date.is_some() {
                            Some(cut_sec)
                        } else {
                            None
                        },
                        raw_px,
                        lookup_qmv_profile(&sym.symbol).map(|p| p.money_tier),
                    )
                    .0,
            )
        };
        let known_sector = (!is_deriv).then(|| {
            tier_cache
                .resolve_symbol_sector(Some(market_store), &sym.symbol, None)
                .1
        });
        let lim_pct = match sym.exchange.as_str() {
            "UPCOM" => 0.15,
            "HNX" if !is_deriv => 0.10,
            _ => 0.07,
        };
        let mut diag = sumi_core::fox_dna::evaluate_qmv_pa_unified_diagnosis_with_taxonomy(
            Some(sym.symbol.as_str()),
            &candles,
            (!unadj_candles.is_empty()).then_some(unadj_candles.as_slice()),
            (!vni_candles.is_empty()).then_some(vni_candles.as_slice()),
            raw_px,
            lim_pct,
            known_tier,
            known_sector,
            is_deriv,
        )
        .ok_or_else(|| {
            crate::AgentMemoryError::Validation("Không tính được chẩn đoán mã".to_owned())
        })?;

        let mut prov = "sumi_native_bb_v41".to_owned();
        let bridge = YumekoReadOnlyBridge::discover_default();
        if bridge.is_available()
            && let Ok(td) = bridge.load_topdown_context(&sym.symbol, Some(&seal_ymd))
            && let Some(real_bb) = td.hp01_blackbox
        {
            override_blackbox_bar_with_qmv_real(
                &mut diag.qmv_blackbox,
                real_bb.tmc,
                real_bb.tma20,
                real_bb.tma50,
                real_bb.dspi,
                real_bb.mpicp_all,
                real_bb.trading_score,
                real_bb.money_in_today,
                real_bb.reversal_up_t_plus,
            );
            prov = "qmv_real".to_owned();
            sumi_core::fox_dna::recompute_diagnosis_after_blackbox_override(
                &mut diag, &candles, true, is_deriv, true,
            );
        }

        // Quick 9-Ball check at `seal_ymd` + single-brain U6/U3/U7 gates
        let (ceiling_code, guard_alert, exp_ceil, vni_up, bbs20, idx_breadth_div) =
            self.compute_nine_ball_at_ymd(market_store, &seal_ymd);
        let macro_locked_zero = ceiling_code == "0/3" || guard_alert;
        if !is_deriv && sym.exchange != "INDEX" {
            let pit_populated = market_store
                .has_pit_quarterly_fundamentals_at_least(50)
                .unwrap_or(false);
            let pit_obs: Vec<PitFundamentalObs> = market_store
                .query_pit_quarterly_fundamentals_at(&sym.symbol, sym_last.timestamp)
                .unwrap_or_default()
                .into_iter()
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
            apply_live_cand_q_gates_to_diagnosis(
                &mut diag,
                &sym.symbol,
                &candles,
                (!vni_candles.is_empty()).then_some(vni_candles.as_slice()),
                &pit_obs,
                known_tier.unwrap_or(QmvMoneyTier::Dt2),
                exp_ceil,
                vni_up,
                bbs20,
                idx_breadth_div,
                pit_populated,
                false,
            );
        }

        let last_px = diag.last_close;
        let is_veto = macro_locked_zero
            || matches!(
                diag.action_stance.as_str(),
                "STAND_ASIDE_OR_REDUCE" | "AVOID" | "DEFENSIVE_TRIM"
            );
        let swing_r = diag.fox_dna.optimal_fixed_r.clamp(1.6, 2.2);
        let (verdict_kind, order_type, entry_opt, sl_opt, tp1_opt) = if is_veto {
            ("HARD_VETO", "NONE", None, None, None)
        } else {
            let uptrend_kl = (diag.pa_medio.trend
                == sumi_core::indicators::MedioTrendState::Uptrend)
                .then_some(diag.pa_medio.imp_keylevel)
                .flatten()
                .filter(|&k| k > 0.0 && k < last_px);
            let kl = uptrend_kl.unwrap_or(last_px * 0.955);
            let is_wait = diag.action_stance == "WAIT_AT_KEYLEVEL";
            let (lim, sl, tp1) = if is_deriv && let Some(bo) = diag.pa_nukida.active_123bo {
                let l = bo.touch_line.min(last_px * 1.005);
                let s = bo.stop_loss.max(l * 0.925).min(l * 0.98);
                let r = (l - s).max(l * 0.015);
                (l, s, l + swing_r * r)
            } else if !is_deriv && let Some(ref sig) = diag.sumi_v4_signature {
                let fz = sig
                    .flip_zone_price
                    .filter(|&p| p > 0.0 && p < last_px)
                    .unwrap_or(kl);
                let l = if is_wait && fz < last_px && fz > last_px * 0.90 {
                    fz
                } else {
                    sig.recommended_entry.min(last_px * 1.003)
                };
                let raw_sl = if is_wait && l < last_px {
                    l * 0.95
                } else {
                    sig.recommended_stop_loss.unwrap_or(fz.min(l * 0.965))
                };
                let s = raw_sl.max(l * 0.925).min(l * 0.985);
                let r = (l - s).max(l * 0.015);
                let tp1 = sig
                    .recommended_target_hvn
                    .filter(|&hvn| hvn >= l + 1.2 * r)
                    .unwrap_or(l + swing_r * r);
                (l, s, tp1)
            } else {
                let l = if is_wait && kl < last_px && kl > last_px * 0.90 {
                    kl
                } else {
                    last_px * 1.003
                };
                let s = if is_wait && l < last_px {
                    (l * 0.95).clamp(l * 0.925, l * 0.975)
                } else {
                    kl.min(l * 0.965).max(l * 0.925)
                };
                let r = (l - s).max(l * 0.015);
                (l, s, l + swing_r * r)
            };
            (
                if is_wait {
                    "WAIT_LIMIT"
                } else {
                    "ACTIONABLE_LONG"
                },
                "LIMIT_TOUCH_LINE",
                Some(lim),
                Some(sl),
                Some(tp1),
            )
        };

        let actor_clean = if source_actor.trim().is_empty() {
            "copilot_manual"
        } else {
            source_actor.trim()
        };
        let sha = compute_forward_entry_sha256(
            "live_eod",
            &seal_ymd,
            &sym.ticker(),
            verdict_kind,
            order_type,
            &ceiling_code,
            last_px,
            entry_opt,
            sl_opt,
            tp1_opt,
        );
        let entry = ForwardShadowEntryDto {
            entry_id: format!("fsc_live_eod_{seal_ymd}_{}_{actor_clean}", sym.symbol),
            seal_mode: "live_eod".to_owned(),
            seal_date: seal_ymd,
            sealed_at_ms: Utc::now().timestamp_millis(),
            ticker: sym.ticker(),
            money_tier: known_tier.map_or("DT2", QmvMoneyTier::code).to_owned(),
            source_actor: actor_clean.to_owned(),
            strategy_id: if is_veto {
                "HARD_VETO".to_owned()
            } else if is_deriv {
                "S11".to_owned()
            } else {
                "SUMI_V4".to_owned()
            },
            verdict_kind: verdict_kind.to_owned(),
            order_type: order_type.to_owned(),
            nine_ball_ceiling: ceiling_code,
            guard_change_alert: guard_alert,
            vnindex_matched_date: matched_vni,
            blackbox_provenance: prov,
            blackbox_stars: diag.qmv_blackbox.stars,
            signal_close_price: last_px,
            planned_entry_price: entry_opt,
            stop_loss_price: sl_opt,
            target_tp1_price: tp1_opt,
            dojo_discipline_score: if matched_vni { 92.0 } else { 78.0 },
            payload_sha256: sha,
            sha256_valid: true,
            fill_status: if is_veto {
                "VETO_BENCHMARK".to_owned()
            } else {
                "PENDING".to_owned()
            },
            filled_date: None,
            filled_price: None,
            ret_t3_net_pct: None,
            ret_t10_net_pct: None,
            ret_t20_net_pct: None,
            realized_r_t20: None,
            mfe_20d_pct: None,
            mae_20d_pct: None,
            veto_saved_loss: false,
            status_stage: "OPEN_PENDING".to_owned(),
            last_graded_bar_date: None,
        };
        self.insert_sealed_entries_immutable(std::slice::from_ref(&entry))?;
        let _ = self.settle_forward_shadow_outcomes(market_store, "live_eod")?;
        Ok(entry)
    }

    /// Executes an automated 60-session Walk-Forward Shadow Audit (`seal_mode = "replay_60d_audit"`)
    /// over historical `sumi_market.db` dates (strictly isolated from `live_eod`) so the user can
    /// immediately inspect real settled `T+3 / T+10 / T+20` scorecard behavior across the last quarter!
    pub fn run_60d_walkforward_shadow_audit(
        &self,
        market_store: &SqliteMarketStore,
    ) -> MemoryResult<ForwardScorecardDashboardDto> {
        {
            let conn = self.connect()?;
            conn.execute(
                "DELETE FROM forward_shadow_scorecard WHERE seal_mode = 'replay_60d_audit'",
                [],
            )?;
        }
        // Use a representative liquid QMV30 leader (`HOSE:FPT`, fallback `HOSE:VNINDEX`) so sample dates
        // align with stock bars present in `sumi_market.db` and still have >= 20 forward bars to grade!
        let ref_sym = SymbolKey::new("HOSE", "FPT")
            .ok()
            .filter(|k| {
                market_store
                    .query_bars(
                        &SeriesKey::new(k, Interval::D1, Adjustment::Splits),
                        BarQueryMode::Init,
                        100,
                    )
                    .is_ok_and(|p| p.bars.len() >= 90)
            })
            .or_else(|| SymbolKey::new("HOSE", "VNINDEX").ok())
            .ok_or_else(|| {
                crate::AgentMemoryError::Validation("Thiếu chuỗi tham chiếu lịch sử".to_owned())
            })?;
        let ref_bars = market_store
            .query_bars(
                &SeriesKey::new(&ref_sym, Interval::D1, Adjustment::Splits),
                BarQueryMode::Init,
                120,
            )
            .map(|p| p.bars)
            .unwrap_or_default();
        if ref_bars.len() < 45 {
            return self.get_forward_scorecard_dashboard("replay_60d_audit");
        }

        // Step every 5 trading sessions across `[len - 85 .. len - 21]` (~13 weekly seal checkpoints, each with >= 20 forward bars!)
        let end_seal_idx = ref_bars.len().saturating_sub(21);
        let start_seal_idx = end_seal_idx.saturating_sub(60);
        let mut checkpoint_ymds = Vec::new();
        let mut idx = start_seal_idx;
        while idx <= end_seal_idx {
            checkpoint_ymds.push(format_ms_ymd(ref_bars[idx].timestamp));
            idx += 5;
        }
        if checkpoint_ymds.is_empty() {
            return self.get_forward_scorecard_dashboard("replay_60d_audit");
        }

        // Single-pass preload of VNINDEX, universe OHLCV bars, PIT BCTC, and QMV `technical_metrics`
        // across all 13 checkpoints (`[P1-07]`: replaces ~2,000 N+1 `load_topdown_context` queries
        // and 13 redundant full-universe SQLite scans with 1 preloaded parallel evaluation `< 1.0s`!).
        let first_cut_ms = end_of_day_ms(&checkpoint_ymds[0]).unwrap_or(0);
        let last_ymd = checkpoint_ymds.last().unwrap().as_str();
        let last_cut_ms = end_of_day_ms(last_ymd).unwrap_or(i64::MAX / 4);

        let vni_sym = SymbolKey::new("HOSE", "VNINDEX")
            .map_err(|e| crate::AgentMemoryError::Validation(e.to_string()))?;
        let vni_all_bars = market_store
            .query_bars(
                &SeriesKey::new(&vni_sym, Interval::D1, Adjustment::Splits),
                BarQueryMode::Forward {
                    before_ms: last_cut_ms.saturating_add(1),
                },
                520,
            )
            .map(|p| p.bars)
            .unwrap_or_default();
        if vni_all_bars.is_empty() {
            return self.get_forward_scorecard_dashboard("replay_60d_audit");
        }

        let min_batch_ts_ms = first_cut_ms.saturating_sub(560 * 86_400_000);
        let tier_cache = sumi_data::PitUniverseTierCache::global();
        let all_syms = market_store
            .search_local_symbols("", None, 2_500)
            .unwrap_or_default();
        let allow_per_sym_fallback = all_syms.len() <= 50 || min_batch_ts_ms == 0;
        let sym_qmode = BarQueryMode::Forward {
            before_ms: last_cut_ms.saturating_add(1),
        };
        let mut preloaded_syms: Vec<PreloadedAuditUniverseSym> =
            Vec::with_capacity(all_syms.len().min(1_800));
        let mut target_qmv_syms = BTreeSet::new();

        let bridge = YumekoReadOnlyBridge::discover_default();
        let bridge_avail = bridge.is_available();
        let qmv_real_syms: HashSet<String> = if bridge_avail {
            bridge.available_qmv_real_symbols().unwrap_or_default()
        } else {
            HashSet::new()
        };

        // Stage 1: Load & consume `splits_batch`, then drop it BEFORE loading `unadj_batch`
        // so both full-universe OHLCV maps never coexist on the heap (`[P0-PERF-01]`).
        let mut splits_batch = market_store
            .load_vn_d1_recent_bars_batch(min_batch_ts_ms, Some(last_cut_ms))
            .unwrap_or_default();
        let mut staged_splits: Vec<(sumi_data::SymbolSearchResult, SymbolKey, Vec<Candle>)> =
            Vec::with_capacity(all_syms.len().min(1_800));
        for s in all_syms {
            if !matches!(s.exchange.as_str(), "HOSE" | "HNX" | "UPCOM")
                || s.market_type == "index"
                || s.market_type == "futures"
                || s.symbol.starts_with("VN30F")
                || sumi_data::ResolvedSymbol::is_vn_market_index_symbol(&s.symbol)
                || sumi_data::cafef_importer::is_vn_covered_warrant_ticker(&s.symbol)
                || sumi_data::cafef_importer::is_vn_etf_or_fund_ticker(&s.symbol)
            {
                continue;
            }
            let Ok(key) = SymbolKey::parse(&s.ticker) else {
                continue;
            };
            let tk_key = key.ticker();
            let split_bars = match splits_batch.remove(&tk_key) {
                Some(b) if b.len() >= 60 => b,
                _ if allow_per_sym_fallback => match market_store.query_bars(
                    &SeriesKey::new(&key, Interval::D1, Adjustment::Splits),
                    sym_qmode,
                    380,
                ) {
                    Ok(p) => p.bars,
                    Err(_) => continue,
                },
                _ => continue,
            };
            if split_bars.len() < 60 {
                continue;
            }
            let splits_candles: Vec<Candle> = split_bars
                .into_iter()
                .map(|b| b.to_core_candle_unlabeled())
                .collect();
            staged_splits.push((s, key, splits_candles));
        }
        drop(splits_batch);

        let mut unadj_batch = market_store
            .load_vn_d1_recent_bars_batch_for_adjustment(
                min_batch_ts_ms,
                Some(last_cut_ms),
                Adjustment::Unadjusted,
            )
            .unwrap_or_default();

        for (s, key, splits_candles) in staged_splits {
            let tk_key = key.ticker();
            let raw_bars = match unadj_batch.remove(&tk_key) {
                Some(b) => b,
                None if allow_per_sym_fallback => market_store
                    .query_bars(
                        &SeriesKey::new(&key, Interval::D1, Adjustment::Unadjusted),
                        sym_qmode,
                        380,
                    )
                    .map(|p| p.bars)
                    .unwrap_or_default(),
                None => Vec::new(),
            };
            let (sg, sec) = tier_cache.resolve_symbol_sector(Some(market_store), &s.symbol, None);
            let group = if sg == QmvSectorGroup::MarketIndex {
                sector_group_for(sec)
            } else {
                sg
            };
            let base_tier =
                lookup_qmv_profile(&s.symbol).map_or(QmvMoneyTier::Dt3, |p| p.money_tier);
            let sym_upper = s.symbol.to_ascii_uppercase();
            preloaded_syms.push(PreloadedAuditUniverseSym {
                ticker: s.ticker,
                symbol: s.symbol,
                sym_upper,
                exchange: s.exchange,
                group,
                sector: sec,
                base_tier,
                splits_candles,
                raw_candles: raw_bars
                    .into_iter()
                    .map(|b| b.to_core_candle_unlabeled())
                    .collect(),
            });
        }
        drop(unadj_batch);

        let vni_all_candles: Vec<Candle> = vni_all_bars
            .iter()
            .map(OhlcvBar::to_core_candle_unlabeled)
            .collect();

        // Build `PitQuarterlyUniverseTable` ONCE across the preloaded universe and pre-resolve
        // causal `DT1/DT2` tiers for every checkpoint (`[P1-PERF-04]`).
        let shared_pit_table: Option<PitQuarterlyUniverseTable> = (preloaded_syms.len() >= 80)
            .then(|| {
                let full_pit_inputs: Vec<PitUniverseFeedInput<'_>> = preloaded_syms
                    .iter()
                    .map(|s| PitUniverseFeedInput {
                        symbol: &s.ticker,
                        adjusted_candles: &s.splits_candles,
                        raw_unadjusted_candles: (!s.raw_candles.is_empty())
                            .then_some(s.raw_candles.as_slice()),
                    })
                    .collect();
                PitQuarterlyUniverseTable::build(&full_pit_inputs, PitQuarterConfig::default())
            });

        let full_pit_feeds: Vec<PitUniverseFeedInput<'_>> = if shared_pit_table.is_some() {
            preloaded_syms
                .iter()
                .map(|s| PitUniverseFeedInput {
                    symbol: &s.ticker,
                    adjusted_candles: &s.splits_candles,
                    raw_unadjusted_candles: (!s.raw_candles.is_empty())
                        .then_some(s.raw_candles.as_slice()),
                })
                .collect()
        } else {
            Vec::new()
        };

        let mut dt12_union_syms: BTreeSet<String> = BTreeSet::new();
        let mut precomputed_checkpoint_tiers: Vec<Option<HashMap<String, (QmvMoneyTier, bool)>>> =
            Vec::with_capacity(checkpoint_ymds.len());

        for ymd in &checkpoint_ymds {
            let tiers_opt = shared_pit_table.as_ref().and_then(|pt| {
                let req_cut_ms = end_of_day_ms(ymd)?;
                let vni_end = vni_all_bars.partition_point(|b| b.timestamp <= req_cut_ms);
                if vni_end == 0 {
                    return None;
                }
                let eff_ymd = format_ms_ymd(vni_all_bars[vni_end - 1].timestamp);
                let eff_cut_ms =
                    end_of_day_ms(&eff_ymd).unwrap_or(vni_all_bars[vni_end - 1].timestamp);
                let eff_cut_sec = eff_cut_ms.div_euclid(1_000);
                let tmap = resolve_live_pit_dt1_dt2_tiers_with_table(
                    pt,
                    &full_pit_feeds,
                    Some(eff_cut_sec),
                );
                for (sym_u, &(tier, _)) in &tmap {
                    if matches!(tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2) {
                        dt12_union_syms.insert(sym_u.clone());
                    }
                }
                Some(tmap)
            });
            precomputed_checkpoint_tiers.push(tiers_opt);
        }
        drop(full_pit_feeds);
        drop(shared_pit_table);

        if dt12_union_syms.is_empty() {
            for s in &preloaded_syms {
                dt12_union_syms.insert(s.sym_upper.clone());
            }
        }
        for sym_u in &dt12_union_syms {
            if qmv_real_syms.contains(sym_u) {
                target_qmv_syms.insert(sym_u.clone());
            }
        }

        let preloaded_qmv_tech: HashMap<String, Vec<QmvTechnicalMetricsPointDto>> =
            if !target_qmv_syms.is_empty() {
                bridge
                    .preload_qmv_technical_metrics_series(&target_qmv_syms, Some(last_ymd))
                    .unwrap_or_default()
            } else {
                HashMap::new()
            };
        let all_pit_funda = market_store
            .load_pit_quarterly_fundamentals_for_symbols(&dt12_union_syms)
            .unwrap_or_default();
        let universe_has_pit_bctc =
            all_pit_funda.len() >= 50 || (preloaded_syms.len() >= 80 && !all_pit_funda.is_empty());

        // Build ONE causal `AutonomousTraderSim` across the `DT1 ∪ DT2` candidate set instead of
        // rebuilding 9 indicator series × 160 symbols × 13 checkpoints (`[P1-PERF-04]`).
        let shared_sim: Option<AutonomousTraderSim> = {
            let mut sim_inputs: Vec<AutonomousSymbolInput> =
                Vec::with_capacity(dt12_union_syms.len());
            for item in &preloaded_syms {
                if !dt12_union_syms.contains(&item.sym_upper) {
                    continue;
                }
                let qmv_real_by_ts = build_qmv_real_obs_by_ts(
                    preloaded_qmv_tech.get(&item.sym_upper).map(Vec::as_slice),
                    last_cut_ms,
                );
                let pit_fundamentals: Vec<PitFundamentalObs> = all_pit_funda
                    .get(&item.sym_upper)
                    .map(|rows| {
                        rows.iter()
                            .filter(|r| r.public_visible_ts_ms <= last_cut_ms)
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
                            .collect()
                    })
                    .unwrap_or_default();
                let venue_limit_pct = match item.exchange.as_str() {
                    "UPCOM" => 0.15,
                    "HNX" => 0.10,
                    _ => 0.07,
                };
                sim_inputs.push(AutonomousSymbolInput {
                    ticker: item.ticker.clone(),
                    symbol: item.symbol.clone(),
                    exchange: item.exchange.clone(),
                    venue_limit_pct,
                    adjusted_candles: item.splits_candles.clone(),
                    raw_unadjusted_candles: if item.raw_candles.is_empty() {
                        item.splits_candles.clone()
                    } else {
                        item.raw_candles.clone()
                    },
                    qmv_real_by_ts,
                    pit_fundamentals,
                });
            }
            if sim_inputs.is_empty() {
                None
            } else {
                let mut chunks = sim_inputs.chunks(64);
                AutonomousTraderSim::build_from_symbol_batches(
                    &vni_all_candles,
                    PitQuarterConfig::default(),
                    universe_has_pit_bctc,
                    sim_inputs.len(),
                    || Ok(chunks.next().map(|sl| sl.to_vec())),
                )
                .ok()
            }
        };

        let now_ms = Utc::now().timestamp_millis();

        let num_workers = std::thread::available_parallelism()
            .map(std::num::NonZeroUsize::get)
            .unwrap_or(4)
            .min(checkpoint_ymds.len().max(1));

        // Precompute causal 9-indicator tapes ONCE in parallel across the `DT1 ∪ DT2` candidate set
        // (`~170` symbols instead of `13 × 160 = 2,080` redundant full-series evaluations, `[P1-PERF-04]`).
        let dt12_sym_refs: Vec<&PreloadedAuditUniverseSym> = preloaded_syms
            .iter()
            .filter(|s| dt12_union_syms.contains(&s.sym_upper))
            .collect();
        let precomputed_diag_tapes: HashMap<String, PrecomputedCausalDiagnosisTape> =
            if dt12_sym_refs.is_empty() {
                HashMap::new()
            } else {
                let diag_workers = std::thread::available_parallelism()
                    .map(std::num::NonZeroUsize::get)
                    .unwrap_or(4)
                    .min(dt12_sym_refs.len().max(1));
                let diag_chunk = dt12_sym_refs.len().div_ceil(diag_workers).max(1);
                std::thread::scope(|scope| {
                    let mut handles = Vec::new();
                    for sym_chunk in dt12_sym_refs.chunks(diag_chunk) {
                        let vni_c = &vni_all_candles;
                        handles.push(scope.spawn(move || {
                            let mut part = Vec::with_capacity(sym_chunk.len());
                            for item in sym_chunk {
                                let lim_pct = match item.exchange.as_str() {
                                    "UPCOM" => 0.15,
                                    "HNX" => 0.10,
                                    _ => 0.07,
                                };
                                let tape = PrecomputedCausalDiagnosisTape::build(
                                    &item.symbol,
                                    &item.splits_candles,
                                    (!item.raw_candles.is_empty())
                                        .then_some(item.raw_candles.as_slice()),
                                    Some(vni_c),
                                    lim_pct,
                                );
                                part.push((item.sym_upper.clone(), tape));
                            }
                            part
                        }));
                    }
                    let mut map = HashMap::with_capacity(dt12_sym_refs.len());
                    for h in handles {
                        if let Ok(part) = h.join() {
                            for (k, v) in part {
                                map.insert(k, v);
                            }
                        }
                    }
                    map
                })
            };

        let chunk_size = checkpoint_ymds.len().div_ceil(num_workers).max(1);
        let indexed_ymds: Vec<(usize, &str)> = checkpoint_ymds
            .iter()
            .enumerate()
            .map(|(i, s)| (i, s.as_str()))
            .collect();

        let per_checkpoint_batches: Vec<(String, Vec<ForwardShadowEntryDto>)> =
            std::thread::scope(|scope| {
                let mut handles = Vec::new();
                for ymd_chunk in indexed_ymds.chunks(chunk_size) {
                    let vni_bars_ref = &vni_all_bars;
                    let vni_candles_ref = &vni_all_candles;
                    let syms_ref = &preloaded_syms;
                    let qmv_syms_ref = &qmv_real_syms;
                    let qmv_tech_ref = &preloaded_qmv_tech;
                    let pit_funda_ref = &all_pit_funda;
                    let tiers_slice_ref = &precomputed_checkpoint_tiers;
                    let shared_sim_ref = shared_sim.as_ref();
                    let diag_tapes_ref = &precomputed_diag_tapes;
                    handles.push(scope.spawn(move || {
                        let mut local = Vec::with_capacity(ymd_chunk.len());
                        for &(cp_idx, ymd) in ymd_chunk {
                            let pre_tiers = tiers_slice_ref.get(cp_idx).and_then(Option::as_ref);
                            if let Some(batch) = evaluate_audit_checkpoint_in_ram(
                                ymd,
                                vni_bars_ref,
                                vni_candles_ref,
                                syms_ref,
                                qmv_syms_ref,
                                qmv_tech_ref,
                                pit_funda_ref,
                                universe_has_pit_bctc,
                                pre_tiers,
                                shared_sim_ref,
                                diag_tapes_ref,
                                now_ms,
                            ) {
                                local.push(batch);
                            }
                        }
                        local
                    }));
                }
                let mut out = Vec::with_capacity(checkpoint_ymds.len());
                for h in handles {
                    if let Ok(part) = h.join() {
                        out.extend(part);
                    }
                }
                out
            });

        let mut seen_effective_dates = HashSet::new();
        let mut all_to_insert = Vec::new();
        for (eff_ymd, entries) in per_checkpoint_batches {
            if seen_effective_dates.insert(eff_ymd) {
                all_to_insert.extend(entries);
            }
        }
        if !all_to_insert.is_empty() {
            self.insert_sealed_entries_immutable(&all_to_insert)?;
        }

        let _ = self.settle_forward_shadow_outcomes(market_store, "replay_60d_audit")?;
        self.get_forward_scorecard_dashboard("replay_60d_audit")
    }

    fn compute_nine_ball_at_ymd(
        &self,
        market_store: &SqliteMarketStore,
        ymd: &str,
    ) -> (
        String,
        bool,
        Option<MarketExposureCeiling>,
        Option<bool>,
        Option<f64>,
        Option<bool>,
    ) {
        let Some(cut_ms) = end_of_day_ms(ymd) else {
            return ("2/3".to_owned(), false, None, None, None, None);
        };
        let qmode = BarQueryMode::Forward {
            before_ms: cut_ms.saturating_add(1),
        };
        let vni_candles: Vec<Candle> = SymbolKey::new("HOSE", "VNINDEX")
            .ok()
            .and_then(|vk| {
                market_store
                    .query_bars(
                        &SeriesKey::new(&vk, Interval::D1, Adjustment::Splits),
                        qmode,
                        220,
                    )
                    .ok()
            })
            .map(|p| {
                p.bars
                    .iter()
                    .map(|b| b.to_core_candle(Interval::D1))
                    .collect()
            })
            .unwrap_or_default();
        struct MiniSym {
            ticker: String,
            symbol: String,
            group: QmvSectorGroup,
            tier: QmvMoneyTier,
            raw_px: Option<f64>,
            raw_candles: Vec<Candle>,
            candles: Vec<Candle>,
        }
        let mut owned = Vec::new();
        for s in market_store
            .search_local_symbols("", None, 2_500)
            .unwrap_or_default()
        {
            if !matches!(s.exchange.as_str(), "HOSE" | "HNX" | "UPCOM")
                || s.market_type == "index"
                || s.market_type == "futures"
                || s.symbol.starts_with("VN30F")
                || sumi_data::ResolvedSymbol::is_vn_market_index_symbol(&s.symbol)
                || sumi_data::cafef_importer::is_vn_covered_warrant_ticker(&s.symbol)
                || sumi_data::cafef_importer::is_vn_etf_or_fund_ticker(&s.symbol)
            {
                continue;
            }
            let prof_opt = lookup_qmv_profile(&s.symbol);
            let Ok(key) = SymbolKey::parse(&s.ticker) else {
                continue;
            };
            let Ok(page) = market_store.query_bars(
                &SeriesKey::new(&key, Interval::D1, Adjustment::Splits),
                qmode,
                220,
            ) else {
                continue;
            };
            if page.bars.len() < 25 {
                continue;
            }
            let raw_bars = market_store
                .query_bars(
                    &SeriesKey::new(&key, Interval::D1, Adjustment::Unadjusted),
                    qmode,
                    30,
                )
                .map(|p| p.bars)
                .unwrap_or_default();
            let raw_px = raw_bars
                .last()
                .map(|b| b.close)
                .or_else(|| page.bars.last().map(|b| b.close));
            let raw_candles: Vec<Candle> = raw_bars
                .iter()
                .map(|b| b.to_core_candle(Interval::D1))
                .collect();
            let tier_cache = sumi_data::PitUniverseTierCache::global();
            let (sg, sec) = tier_cache.resolve_symbol_sector(Some(market_store), &s.symbol, None);
            let mut eff_tier = prof_opt.map_or(QmvMoneyTier::Dt3, |p| p.money_tier);
            if let Some(rpx) = raw_px
                && rpx > 0.0
                && rpx < 10_000.0
                && matches!(eff_tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2)
            {
                eff_tier = QmvMoneyTier::Dt3;
            }
            owned.push(MiniSym {
                ticker: s.ticker,
                symbol: s.symbol,
                group: if sg == QmvSectorGroup::MarketIndex {
                    sector_group_for(sec)
                } else {
                    sg
                },
                tier: eff_tier,
                raw_px,
                raw_candles,
                candles: page
                    .bars
                    .iter()
                    .map(|b| b.to_core_candle(Interval::D1))
                    .collect(),
            });
        }
        let cutoff_sec = Some(cut_ms.div_euclid(1_000));
        if owned.len() >= 80 {
            let pit_inputs: Vec<PitUniverseFeedInput<'_>> = owned
                .iter()
                .map(|o| PitUniverseFeedInput {
                    symbol: &o.ticker,
                    adjusted_candles: &o.candles,
                    raw_unadjusted_candles: (!o.raw_candles.is_empty())
                        .then_some(o.raw_candles.as_slice()),
                })
                .collect();
            let dynamic_tiers = resolve_live_pit_dt1_dt2_tiers(&pit_inputs, cutoff_sec);
            for o in &mut owned {
                if let Some(&(dyn_tier, _)) = dynamic_tiers.get(&o.symbol.to_ascii_uppercase()) {
                    o.tier = dyn_tier;
                } else {
                    o.tier = QmvMoneyTier::Dt3;
                }
            }
        }
        if owned.len() < 12 {
            return ("2/3".to_owned(), false, None, None, None, None);
        }
        let feeds: Vec<QmvUniverseSymbolFeed<'_>> = owned
            .iter()
            .map(|o| QmvUniverseSymbolFeed {
                symbol: &o.symbol,
                sector_group: o.group,
                money_tier: o.tier,
                raw_unadjusted_close: o.raw_px,
                candles: &o.candles,
            })
            .collect();
        let (b, nb) = compute_qmv_topdown_radar_with_vnindex(
            &feeds,
            (!vni_candles.is_empty()).then_some(vni_candles.as_slice()),
            Some(cut_ms.div_euclid(1_000)),
        );
        (
            b.exposure_ceiling.code().to_owned(),
            nb.guard_change_red_alert,
            Some(b.exposure_ceiling),
            b.vnindex_uptrend,
            Some(b.bbs20_pct),
            Some(b.index_breadth_divergence),
        )
    }

    /// Inserts sealed rows with `INSERT OR IGNORE` so an already-sealed `(mode, date, ticker, actor)`
    /// can NEVER have its sealed price, stop-loss, or SHA-256 hash overwritten retroactively!
    fn insert_sealed_entries_immutable(
        &self,
        entries: &[ForwardShadowEntryDto],
    ) -> MemoryResult<()> {
        let mut conn = self.connect()?;
        let tx = conn.transaction()?;
        for e in entries {
            tx.execute(
                "INSERT OR IGNORE INTO forward_shadow_scorecard (
                    entry_id, seal_mode, seal_date, sealed_at_ms, ticker, money_tier,
                    source_actor, strategy_id, verdict_kind, order_type, nine_ball_ceiling,
                    guard_change_alert, vnindex_matched_date, blackbox_provenance, blackbox_stars,
                    signal_close_price, planned_entry_price, stop_loss_price, target_tp1_price,
                    dojo_discipline_score, payload_sha256, fill_status, status_stage
                ) VALUES (
                    ?1, ?2, ?3, ?4, ?5, ?6,
                    ?7, ?8, ?9, ?10, ?11,
                    ?12, ?13, ?14, ?15,
                    ?16, ?17, ?18, ?19,
                    ?20, ?21, ?22, ?23
                )",
                params![
                    e.entry_id,
                    e.seal_mode,
                    e.seal_date,
                    e.sealed_at_ms,
                    e.ticker,
                    e.money_tier,
                    e.source_actor,
                    e.strategy_id,
                    e.verdict_kind,
                    e.order_type,
                    e.nine_ball_ceiling,
                    i64::from(e.guard_change_alert),
                    i64::from(e.vnindex_matched_date),
                    e.blackbox_provenance,
                    i64::from(e.blackbox_stars),
                    e.signal_close_price,
                    e.planned_entry_price,
                    e.stop_loss_price,
                    e.target_tp1_price,
                    e.dojo_discipline_score,
                    e.payload_sha256,
                    e.fill_status,
                    e.status_stage,
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Grades all non-completed rows in `seal_mode` against physical bars strictly `> seal_date`
    /// in `market_store` (`T+3`, `T+10`, `T+20` net of `-0.25%` fee+tax, Vietnam `T+2` lockup, and
    /// `Limit Touch-Line` anti-ATO execution). Never modifies sealed decision columns!
    pub fn settle_forward_shadow_outcomes(
        &self,
        market_store: &SqliteMarketStore,
        seal_mode: &str,
    ) -> MemoryResult<usize> {
        let rows = self.list_forward_entries_raw(seal_mode, 1_000)?;
        let mut updated = 0usize;
        let mut conn = self.connect()?;
        let tx = conn.transaction()?;

        for r in rows {
            if r.status_stage == "COMPLETED_T20" {
                continue;
            }
            let Some(seal_end_ms) = end_of_day_ms(&r.seal_date) else {
                continue;
            };
            let Ok(sym) = SymbolKey::parse(&r.ticker) else {
                continue;
            };
            let Ok(page) = market_store.query_bars(
                &SeriesKey::new(&sym, Interval::D1, Adjustment::Splits),
                BarQueryMode::Backward {
                    after_ms: seal_end_ms,
                },
                26,
            ) else {
                continue;
            };
            let f_bars: &[OhlcvBar] = &page.bars;
            if f_bars.is_empty() {
                continue;
            }

            let last_bar_ymd = format_ms_ymd(f_bars.last().unwrap().timestamp);

            if r.verdict_kind == "HARD_VETO" {
                let ref_px = r.signal_close_price.max(1e-6);
                let win20 = &f_bars[..f_bars.len().min(20)];
                let max_hi = win20.iter().fold(ref_px, |a, b| a.max(b.high));
                let min_lo = win20.iter().fold(ref_px, |a, b| a.min(b.low));
                let mfe_pct = ((max_hi - ref_px) / ref_px) * 100.0;
                let mae_pct = ((min_lo - ref_px) / ref_px) * 100.0;
                let r_t3 = f_bars.get(2).map(|b| ((b.close - ref_px) / ref_px) * 100.0);
                let r_t10 = f_bars.get(9).map(|b| ((b.close - ref_px) / ref_px) * 100.0);
                let r_t20 = f_bars
                    .get(19)
                    .map(|b| ((b.close - ref_px) / ref_px) * 100.0);
                let saved = mae_pct <= -5.0 || r_t20.is_some_and(|ret| ret < 0.0);
                let stage = if r_t20.is_some() {
                    "COMPLETED_T20"
                } else if r_t10.is_some() {
                    "SETTLED_T10"
                } else if r_t3.is_some() {
                    "SETTLED_T3"
                } else {
                    "OPEN_PENDING"
                };
                tx.execute(
                    "UPDATE forward_shadow_scorecard
                     SET fill_status = 'VETO_BENCHMARK',
                         ret_t3_net_pct = ?1,
                         ret_t10_net_pct = ?2,
                         ret_t20_net_pct = ?3,
                         mfe_20d_pct = ?4,
                         mae_20d_pct = ?5,
                         veto_saved_loss = ?6,
                         status_stage = ?7,
                         last_graded_bar_date = ?8
                     WHERE entry_id = ?9",
                    params![
                        r_t3,
                        r_t10,
                        r_t20,
                        mfe_pct,
                        mae_pct,
                        i64::from(saved),
                        stage,
                        last_bar_ymd,
                        r.entry_id,
                    ],
                )?;
                updated += 1;
                continue;
            }

            // Evaluate `ACTIONABLE_LONG` / `WAIT_LIMIT` execution over `T+1..T+3` (`0..3`)
            let sig_px = r.signal_close_price.max(1e-6);
            let lim_px = r.planned_entry_price.unwrap_or(sig_px * 1.003);
            let mut fill_match: Option<(usize, f64, &'static str)> = None;

            for (k, fb) in f_bars.iter().take(3).enumerate() {
                if k == 0
                    && r.verdict_kind == "ACTIONABLE_LONG"
                    && fb.open <= sig_px * 1.015
                    && fb.open > 0.0
                {
                    fill_match = Some((0, fb.open, "FILLED_LIMIT"));
                    break;
                }
                if fb.low <= lim_px && fb.open > 0.0 {
                    fill_match = Some((k, lim_px.min(fb.open), "FILLED_LIMIT"));
                    break;
                }
                if fb.high >= sig_px * 1.085 {
                    break;
                }
            }

            let Some((fill_idx, fill_px, fill_lbl)) = fill_match else {
                if f_bars.len() >= 3 {
                    let cancel_lbl = if f_bars[0].open > sig_px * 1.015 {
                        "CANCELLED_GAP_ATO"
                    } else {
                        "UNFILLED_NO_RETEST"
                    };
                    tx.execute(
                        "UPDATE forward_shadow_scorecard
                         SET fill_status = ?1,
                             status_stage = 'COMPLETED_T20',
                             last_graded_bar_date = ?2
                         WHERE entry_id = ?3",
                        params![cancel_lbl, last_bar_ymd, r.entry_id],
                    )?;
                    updated += 1;
                }
                continue;
            };

            let filled_ymd = format_ms_ymd(f_bars[fill_idx].timestamp);
            let post = &f_bars[fill_idx..];
            let sl_px = r.stop_loss_price.unwrap_or(fill_px * 0.93);
            let tp1_px = r.target_tp1_price.unwrap_or(fill_px * 1.12);

            let eval_horizon = |h: usize| -> Option<f64> {
                if post.len() <= h {
                    return None;
                }
                for (rel_i, b) in post.iter().enumerate().take(h + 1) {
                    // Vietnam VSD T+2 settlement lock: shares bought on `rel_i == 0` unlock on `rel_i == 2`!
                    if rel_i < 2 {
                        continue;
                    }
                    if b.open <= sl_px {
                        return Some(
                            ((b.open - fill_px) / fill_px) * 100.0 - ROUND_TRIP_FEE_TAX_PCT,
                        );
                    }
                    if b.low <= sl_px {
                        return Some(
                            ((sl_px - fill_px) / fill_px) * 100.0 - ROUND_TRIP_FEE_TAX_PCT,
                        );
                    }
                    if b.open >= tp1_px {
                        return Some(
                            ((b.open - fill_px) / fill_px) * 100.0 - ROUND_TRIP_FEE_TAX_PCT,
                        );
                    }
                    if b.high >= tp1_px {
                        return Some(
                            ((tp1_px - fill_px) / fill_px) * 100.0 - ROUND_TRIP_FEE_TAX_PCT,
                        );
                    }
                }
                Some(((post[h].close - fill_px) / fill_px) * 100.0 - ROUND_TRIP_FEE_TAX_PCT)
            };

            let r_t3 = eval_horizon(3);
            let r_t10 = eval_horizon(10);
            let r_t20 = eval_horizon(20);
            let win_post = &post[..post.len().min(21)];
            let max_hi = win_post.iter().fold(fill_px, |a, b| a.max(b.high));
            let min_lo = win_post.iter().fold(fill_px, |a, b| a.min(b.low));
            let mfe_pct = ((max_hi - fill_px) / fill_px) * 100.0;
            let mae_pct = ((min_lo - fill_px) / fill_px) * 100.0;
            let risk_pct = (((fill_px - sl_px).abs() / fill_px) * 100.0).max(1.5);
            let realized_r = r_t20.map(|net_pct| net_pct / risk_pct);

            let stage = if r_t20.is_some() {
                "COMPLETED_T20"
            } else if r_t10.is_some() {
                "SETTLED_T10"
            } else if r_t3.is_some() {
                "SETTLED_T3"
            } else {
                "OPEN_PENDING"
            };

            tx.execute(
                "UPDATE forward_shadow_scorecard
                 SET fill_status = ?1,
                     filled_date = ?2,
                     filled_price = ?3,
                     ret_t3_net_pct = ?4,
                     ret_t10_net_pct = ?5,
                     ret_t20_net_pct = ?6,
                     realized_r_t20 = ?7,
                     mfe_20d_pct = ?8,
                     mae_20d_pct = ?9,
                     status_stage = ?10,
                     last_graded_bar_date = ?11
                 WHERE entry_id = ?12",
                params![
                    fill_lbl,
                    filled_ymd,
                    fill_px,
                    r_t3,
                    r_t10,
                    r_t20,
                    realized_r,
                    mfe_pct,
                    mae_pct,
                    stage,
                    last_bar_ymd,
                    r.entry_id,
                ],
            )?;
            updated += 1;
        }

        tx.commit()?;
        Ok(updated)
    }

    fn list_forward_entries_raw(
        &self,
        seal_mode: &str,
        limit: usize,
    ) -> MemoryResult<Vec<ForwardShadowEntryDto>> {
        let conn = self.connect()?;
        let mut stmt = conn.prepare(
            "SELECT
                entry_id, seal_mode, seal_date, sealed_at_ms, ticker, money_tier,
                source_actor, strategy_id, verdict_kind, order_type, nine_ball_ceiling,
                guard_change_alert, vnindex_matched_date, blackbox_provenance, blackbox_stars,
                signal_close_price, planned_entry_price, stop_loss_price, target_tp1_price,
                dojo_discipline_score, payload_sha256, fill_status, filled_date, filled_price,
                ret_t3_net_pct, ret_t10_net_pct, ret_t20_net_pct, realized_r_t20,
                mfe_20d_pct, mae_20d_pct, veto_saved_loss, status_stage, last_graded_bar_date
             FROM forward_shadow_scorecard
             WHERE seal_mode = ?1
             ORDER BY seal_date DESC, entry_id ASC
             LIMIT ?2",
        )?;
        let iter = stmt.query_map(params![seal_mode, limit as i64], |r| {
            let mode: String = r.get(1)?;
            let sdate: String = r.get(2)?;
            let tk: String = r.get(4)?;
            let vkind: String = r.get(8)?;
            let otype: String = r.get(9)?;
            let ceil: String = r.get(10)?;
            let sig_px: f64 = r.get(15)?;
            let ent_px: Option<f64> = r.get(16)?;
            let sl_px: Option<f64> = r.get(17)?;
            let tp1_px: Option<f64> = r.get(18)?;
            let stored_sha: String = r.get(20)?;
            let expected_sha = compute_forward_entry_sha256(
                &mode, &sdate, &tk, &vkind, &otype, &ceil, sig_px, ent_px, sl_px, tp1_px,
            );
            Ok(ForwardShadowEntryDto {
                entry_id: r.get(0)?,
                seal_mode: mode,
                seal_date: sdate,
                sealed_at_ms: r.get(3)?,
                ticker: tk,
                money_tier: r.get(5)?,
                source_actor: r.get(6)?,
                strategy_id: r.get(7)?,
                verdict_kind: vkind,
                order_type: otype,
                nine_ball_ceiling: ceil,
                guard_change_alert: r.get::<_, i64>(11)? != 0,
                vnindex_matched_date: r.get::<_, i64>(12)? != 0,
                blackbox_provenance: r.get(13)?,
                blackbox_stars: r.get::<_, i64>(14)?.clamp(0, 5) as u8,
                signal_close_price: sig_px,
                planned_entry_price: ent_px,
                stop_loss_price: sl_px,
                target_tp1_price: tp1_px,
                dojo_discipline_score: r.get(19)?,
                sha256_valid: stored_sha == expected_sha,
                payload_sha256: stored_sha,
                fill_status: r.get(21)?,
                filled_date: r.get(22)?,
                filled_price: r.get(23)?,
                ret_t3_net_pct: r.get(24)?,
                ret_t10_net_pct: r.get(25)?,
                ret_t20_net_pct: r.get(26)?,
                realized_r_t20: r.get(27)?,
                mfe_20d_pct: r.get(28)?,
                mae_20d_pct: r.get(29)?,
                veto_saved_loss: r.get::<_, i64>(30)? != 0,
                status_stage: r.get(31)?,
                last_graded_bar_date: r.get(32)?,
            })
        })?;
        let mut out = Vec::new();
        for row in iter {
            out.push(row?);
        }
        Ok(out)
    }

    /// Computes the full **05-Gate Live Capital Promotion Dashboard** and returns all verified rows.
    pub fn get_forward_scorecard_dashboard(
        &self,
        seal_mode: &str,
    ) -> MemoryResult<ForwardScorecardDashboardDto> {
        let mode_clean = if seal_mode == "replay_60d_audit" {
            "replay_60d_audit"
        } else {
            "live_eod"
        };
        let entries = self.list_forward_entries_raw(mode_clean, 400)?;
        let total = entries.len();
        let mut days_set = std::collections::BTreeSet::new();
        for e in &entries {
            days_set.insert(e.seal_date.clone());
        }
        let tampered = entries.iter().filter(|e| !e.sha256_valid).count();

        let stale_free_cnt = entries.iter().filter(|e| e.vnindex_matched_date).count();
        let stale_free_pct = if total > 0 {
            (stale_free_cnt as f64 / total as f64) * 100.0
        } else {
            100.0
        };
        let qmv_real_cnt = entries
            .iter()
            .filter(|e| e.blackbox_provenance == "qmv_real")
            .count();
        let qmv_real_pct = if total > 0 {
            (qmv_real_cnt as f64 / total as f64) * 100.0
        } else {
            0.0
        };

        let macro_violations = entries
            .iter()
            .filter(|e| {
                (e.nine_ball_ceiling == "0/3" || e.guard_change_alert)
                    && e.verdict_kind != "HARD_VETO"
            })
            .count();

        let filled: Vec<&ForwardShadowEntryDto> = entries
            .iter()
            .filter(|e| e.verdict_kind != "HARD_VETO" && e.fill_status == "FILLED_LIMIT")
            .collect();
        let cancelled_ato = entries
            .iter()
            .filter(|e| e.fill_status == "CANCELLED_GAP_ATO")
            .count();

        let vetoes: Vec<&ForwardShadowEntryDto> = entries
            .iter()
            .filter(|e| e.verdict_kind == "HARD_VETO")
            .collect();
        let veto_settled: Vec<&&ForwardShadowEntryDto> = vetoes
            .iter()
            .filter(|e| e.mae_20d_pct.is_some() || e.ret_t20_net_pct.is_some())
            .collect();
        let veto_tp_pct = if !veto_settled.is_empty() {
            let saved = veto_settled.iter().filter(|e| e.veto_saved_loss).count();
            (saved as f64 / veto_settled.len() as f64) * 100.0
        } else {
            0.0
        };

        let hit_rate = |vals: &[f64]| -> Option<f64> {
            if vals.is_empty() {
                None
            } else {
                let wins = vals.iter().filter(|&&v| v > 0.0).count();
                Some((wins as f64 / vals.len() as f64) * 100.0)
            }
        };
        let t3_vals: Vec<f64> = filled.iter().filter_map(|e| e.ret_t3_net_pct).collect();
        let t10_vals: Vec<f64> = filled.iter().filter_map(|e| e.ret_t10_net_pct).collect();
        let t20_vals: Vec<f64> = filled.iter().filter_map(|e| e.ret_t20_net_pct).collect();
        let r_vals: Vec<f64> = filled.iter().filter_map(|e| e.realized_r_t20).collect();

        let hit_t3 = hit_rate(&t3_vals);
        let hit_t10 = hit_rate(&t10_vals);
        let hit_t20 = hit_rate(&t20_vals);
        let avg_ret_t20 =
            (!t20_vals.is_empty()).then(|| t20_vals.iter().sum::<f64>() / t20_vals.len() as f64);
        let expectancy_r =
            (!r_vals.is_empty()).then(|| r_vals.iter().sum::<f64>() / r_vals.len() as f64);

        let gross_win: f64 = t20_vals.iter().copied().filter(|&v| v > 0.0).sum();
        let gross_loss: f64 = t20_vals
            .iter()
            .copied()
            .filter(|&v| v < 0.0)
            .map(f64::abs)
            .sum();
        let profit_factor = if t20_vals.is_empty() {
            None
        } else if gross_loss <= 1e-9 {
            (gross_win > 0.0).then_some(9.99)
        } else {
            Some(gross_win / gross_loss)
        };

        // Chronological 1/6-slot Shadow Portfolio Equity & MaxDD
        let mut chron_filled: Vec<&ForwardShadowEntryDto> = filled
            .iter()
            .copied()
            .filter(|e| {
                e.ret_t20_net_pct.is_some()
                    || e.ret_t10_net_pct.is_some()
                    || e.ret_t3_net_pct.is_some()
            })
            .collect();
        chron_filled.sort_by(|a, b| a.seal_date.cmp(&b.seal_date));
        let mut eq = 1.0_f64;
        let mut peak = 1.0_f64;
        let mut max_dd_pct = 0.0_f64;
        for f in chron_filled {
            let trade_ret = f
                .ret_t20_net_pct
                .or(f.ret_t10_net_pct)
                .or(f.ret_t3_net_pct)
                .unwrap_or(0.0);
            // Active 1/6 leader slot allocation (`16.67%` per position)
            eq *= (1.0 + (trade_ret * 0.01) / 6.0).max(0.01);
            peak = peak.max(eq);
            let dd = ((peak - eq) / peak) * 100.0;
            max_dd_pct = max_dd_pct.max(dd);
        }
        let shadow_ret_pct = (eq - 1.0) * 100.0;

        let avg_dojo = if total > 0 {
            entries.iter().map(|e| e.dojo_discipline_score).sum::<f64>() / total as f64
        } else {
            90.0
        };

        let stale_bars_count = entries.iter().filter(|e| !e.vnindex_matched_date).count();
        let cand_k_armed_entries_count = entries
            .iter()
            .filter(|e| e.source_actor == "cand_k_armed_t1")
            .count();
        let distinct_days = days_set.len();
        let burn_in_progress_pct =
            ((distinct_days as f64 / LIVE_BURN_IN_TARGET_SESSIONS as f64) * 100.0).min(100.0);

        let gate1_ok = total > 0 && stale_bars_count == 0 && tampered == 0;
        let gate2_ok = macro_violations == 0;
        let burn_in_sessions_ok =
            mode_clean != "live_eod" || distinct_days >= LIVE_BURN_IN_TARGET_SESSIONS;
        let gate3_ok = burn_in_sessions_ok
            && t20_vals.len() >= 20
            && profit_factor.unwrap_or(0.0) >= 1.35
            && expectancy_r.unwrap_or(0.0) >= 0.20;
        let gate4_ok = max_dd_pct <= 6.0;
        let gate5_ok = avg_dojo >= 85.0;

        let gates = vec![
            PromotionGateCheckDto {
                gate_id: "GATE_1_DATA_SHA256".to_owned(),
                title_vi: "Cổng 1 · Độ Trễ Bằng 0 (Zero Stale-Bar) & Toàn Vẹn SHA-256".to_owned(),
                passed: gate1_ok,
                metric_label: format!(
                    "Nến trễ: {} · Khớp VNI {:.0}% · QMV Gốc {:.0}% · Giả mạo: {}",
                    stale_bars_count, stale_free_pct, qmv_real_pct, tampered
                ),
                target_label: "0 nến trễ (100% khớp ngày VNINDEX) & 0 bản ghi lệch SHA-256"
                    .to_owned(),
            },
            PromotionGateCheckDto {
                gate_id: "GATE_2_MACRO_9BALL".to_owned(),
                title_vi: "Cổng 2 · Kỷ Luật Cổng Vĩ Mô 9 Quả Bóng".to_owned(),
                passed: gate2_ok,
                metric_label: format!(
                    "{} vi phạm khi 9 Bóng = 0/3 · {} bẫy đã chặn",
                    macro_violations,
                    vetoes.len()
                ),
                target_label: "0 lệnh mua mới khi trần vốn 0/3 hoặc Đổi gác".to_owned(),
            },
            PromotionGateCheckDto {
                gate_id: "GATE_3_EXPECTANCY".to_owned(),
                title_vi: if mode_clean == "live_eod" {
                    "Cổng 3 · Thử Lửa 60 Phiên & Kỳ Vọng Dương Ròng (PF ≥ 1.35)".to_owned()
                } else {
                    "Cổng 3 · Kỳ Vọng Dương Ròng Sau Phí Thuế (≥20 lệnh)".to_owned()
                },
                passed: gate3_ok,
                metric_label: format!(
                    "{}/{} phiên · {}/20 lệnh T+20 · PF {} · E[R] {}",
                    distinct_days,
                    LIVE_BURN_IN_TARGET_SESSIONS,
                    t20_vals.len(),
                    profit_factor.map_or_else(|| "—".to_owned(), |v| format!("{v:.2}")),
                    expectancy_r.map_or_else(|| "—".to_owned(), |v| format!("{v:+.2}R")),
                ),
                target_label: if mode_clean == "live_eod" {
                    "≥ 60 phiên niêm phong · ≥ 20 lệnh T+20 · PF ≥ 1.35 · E[R] ≥ +0.20R".to_owned()
                } else {
                    "≥ 20 lệnh đã đóng · PF ≥ 1.35 · E[R] ≥ +0.20R".to_owned()
                },
            },
            PromotionGateCheckDto {
                gate_id: "GATE_4_DRAWDOWN".to_owned(),
                title_vi: "Cổng 4 · Trần Sụt Giảm Danh Mục Tiền Kiểm".to_owned(),
                passed: gate4_ok,
                metric_label: format!(
                    "MaxDD {:.2}% (NAV Tiền kiểm {:+.2}%)",
                    max_dd_pct, shadow_ret_pct
                ),
                target_label: "MaxDD ≤ 6.0% (vượt 6% tự động cưa đôi quy mô lệnh)".to_owned(),
            },
            PromotionGateCheckDto {
                gate_id: "GATE_5_DOJO_DISCIPLINE".to_owned(),
                title_vi: "Cổng 5 · Kỷ Luật Khớp Lệnh Limit & Dojo".to_owned(),
                passed: gate5_ok,
                metric_label: format!(
                    "Dojo {:.1}/100 · Đã hủy {} kèo gap ATO > +1.5%",
                    avg_dojo, cancelled_ato
                ),
                target_label: "Dojo TB ≥ 85/100 & 0 lệnh đua ATO FOMO".to_owned(),
            },
        ];

        let (promotion_verdict, promotion_verdict_vi) = if tampered > 0
            || !gate2_ok
            || (total > 0 && stale_bars_count > 0)
        {
            (
                "GATE_FAILED",
                "⛔ Chưa Đạt Cổng An Toàn — Phát hiện nến trễ (Stale-Bar), vi phạm 9 Bóng 0/3 hoặc sai lệch SHA-256",
            )
        } else if !gate4_ok {
            (
                "DEFENSIVE_HALF_SIZE",
                "⚠ Sụt Giảm Vượt 6.0% — Bắt buộc hạ 50% quy mô mỗi lệnh & rà soát pha thị trường",
            )
        } else if gate1_ok && gate2_ok && gate3_ok && gate4_ok && gate5_ok {
            (
                "READY_LIVE_CAPITAL",
                "✅ ĐẠT ĐỦ 5/5 CỔNG ĐỊNH LƯỢNG (60 PHIÊN THỬ LỬA) — Đủ tiêu chuẩn nâng quy mô vốn thực chiến theo kỷ luật 9 Quả Bóng",
            )
        } else {
            (
                "SHADOW_ACCUMULATING_SAMPLES",
                "⏳ Đang Tích Lũy Mẫu Thử Lửa 60 Phiên (Cần đủ 60 phiên niêm phong, ≥ 20 lệnh T+20 hoàn tất, PF ≥ 1.35 & E[R] ≥ +0.20R)",
            )
        };

        let strategy_health = compute_strategy_health_rows(&filled, distinct_days);

        Ok(ForwardScorecardDashboardDto {
            seal_mode: mode_clean.to_owned(),
            total_sealed_entries: total,
            distinct_sealed_days: distinct_days,
            burn_in_target_sessions: LIVE_BURN_IN_TARGET_SESSIONS,
            burn_in_progress_pct,
            stale_bars_count,
            cand_k_armed_entries_count,
            sha256_all_verified: tampered == 0,
            tampered_entries_count: tampered,
            actionable_filled_count: filled.len(),
            settled_t20_trades_count: t20_vals.len(),
            cancelled_ato_gap_count: cancelled_ato,
            hard_veto_count: vetoes.len(),
            hard_veto_settled_count: veto_settled.len(),
            hard_veto_true_positive_pct: veto_tp_pct,
            hit_rate_t3_pct: hit_t3,
            hit_rate_t10_pct: hit_t10,
            hit_rate_t20_pct: hit_t20,
            avg_net_ret_t20_pct: avg_ret_t20,
            profit_factor,
            expectancy_r,
            shadow_portfolio_return_pct: shadow_ret_pct,
            shadow_portfolio_max_dd_pct: max_dd_pct,
            avg_dojo_discipline_score: avg_dojo,
            stale_free_days_pct: stale_free_pct,
            qmv_real_provenance_pct: qmv_real_pct,
            macro_0_3_buy_violations: macro_violations,
            promotion_verdict: promotion_verdict.to_owned(),
            promotion_verdict_vi: promotion_verdict_vi.to_owned(),
            gates,
            entries,
            strategy_health,
        })
    }

    /// Exports all verified live shadow scorecard rows (`seal_mode != 'replay_60d_audit'`) in deterministic
    /// `(seal_date ASC, entry_id ASC)` canonical order for Cross-Device `SumiWorkspacePayloadV1` sync (`Chặng 4B`).
    pub fn export_forward_shadow_scorecard_for_sync(
        &self,
    ) -> MemoryResult<Vec<ForwardShadowEntryDto>> {
        let conn = self.connect()?;
        let mut stmt = conn.prepare(
            "SELECT
                entry_id, seal_mode, seal_date, sealed_at_ms, ticker, money_tier,
                source_actor, strategy_id, verdict_kind, order_type, nine_ball_ceiling,
                guard_change_alert, vnindex_matched_date, blackbox_provenance, blackbox_stars,
                signal_close_price, planned_entry_price, stop_loss_price, target_tp1_price,
                dojo_discipline_score, payload_sha256, fill_status, filled_date, filled_price,
                ret_t3_net_pct, ret_t10_net_pct, ret_t20_net_pct, realized_r_t20,
                mfe_20d_pct, mae_20d_pct, veto_saved_loss, status_stage, last_graded_bar_date
             FROM forward_shadow_scorecard
             WHERE seal_mode != 'replay_60d_audit'
             ORDER BY seal_date ASC, entry_id ASC",
        )?;
        let iter = stmt.query_map([], |r| {
            let mode: String = r.get(1)?;
            let sdate: String = r.get(2)?;
            let tk: String = r.get(4)?;
            let vkind: String = r.get(8)?;
            let otype: String = r.get(9)?;
            let ceil: String = r.get(10)?;
            let sig_px: f64 = r.get(15)?;
            let ent_px: Option<f64> = r.get(16)?;
            let sl_px: Option<f64> = r.get(17)?;
            let tp1_px: Option<f64> = r.get(18)?;
            let stored_sha: String = r.get(20)?;
            let expected_sha = compute_forward_entry_sha256(
                &mode, &sdate, &tk, &vkind, &otype, &ceil, sig_px, ent_px, sl_px, tp1_px,
            );
            Ok(ForwardShadowEntryDto {
                entry_id: r.get(0)?,
                seal_mode: mode,
                seal_date: sdate,
                sealed_at_ms: r.get(3)?,
                ticker: tk,
                money_tier: r.get(5)?,
                source_actor: r.get(6)?,
                strategy_id: r.get(7)?,
                verdict_kind: vkind,
                order_type: otype,
                nine_ball_ceiling: ceil,
                guard_change_alert: r.get::<_, i64>(11)? != 0,
                vnindex_matched_date: r.get::<_, i64>(12)? != 0,
                blackbox_provenance: r.get(13)?,
                blackbox_stars: r.get::<_, i64>(14)?.clamp(0, 5) as u8,
                signal_close_price: sig_px,
                planned_entry_price: ent_px,
                stop_loss_price: sl_px,
                target_tp1_price: tp1_px,
                dojo_discipline_score: r.get(19)?,
                sha256_valid: stored_sha == expected_sha,
                payload_sha256: stored_sha,
                fill_status: r.get(21)?,
                filled_date: r.get(22)?,
                filled_price: r.get(23)?,
                ret_t3_net_pct: r.get(24)?,
                ret_t10_net_pct: r.get(25)?,
                ret_t20_net_pct: r.get(26)?,
                realized_r_t20: r.get(27)?,
                mfe_20d_pct: r.get(28)?,
                mae_20d_pct: r.get(29)?,
                veto_saved_loss: r.get::<_, i64>(30)? != 0,
                status_stage: r.get(31)?,
                last_graded_bar_date: r.get(32)?,
            })
        })?;
        let mut out = Vec::new();
        for row in iter {
            let entry = row?;
            if entry.sha256_valid {
                out.push(entry);
            }
        }
        Ok(out)
    }

    /// Merges incoming cross-device `forward_shadow_scorecard` entries (`Chặng 4B`) with:
    /// 1. **Fail-closed `SHA-256` verification** on every incoming entry before touching SQLite.
    /// 2. **Deterministic first-seal-wins immutability** (`(sealed_at_ms, payload_sha256)`) on sealed decision columns.
    /// 3. **Monotonic settlement progression** (`OPEN_PENDING -> SETTLED_T3 -> SETTLED_T10 -> COMPLETED_T20`) on forward outcomes.
    pub fn merge_forward_shadow_entries_immutable(
        &self,
        incoming: &[ForwardShadowEntryDto],
    ) -> MemoryResult<usize> {
        for e in incoming {
            if !verify_forward_entry_integrity(e) {
                return Err(crate::AgentMemoryError::Validation(format!(
                    "Lỗi toàn vẹn SHA-256 bản ghi Sổ Tiền Kiểm ({})",
                    e.entry_id
                )));
            }
        }
        if incoming.is_empty() {
            return Ok(0);
        }

        let stage_rank = |stage: &str| -> u8 {
            match stage {
                "COMPLETED_T20" => 3,
                "SETTLED_T10" => 2,
                "SETTLED_T3" => 1,
                _ => 0,
            }
        };

        let mut conn = self.connect()?;
        let tx = conn.transaction()?;
        let mut merged = 0usize;

        for e in incoming {
            if e.seal_mode == "replay_60d_audit" {
                continue;
            }
            let existing: Option<(i64, String, String, Option<String>)> = tx
                .query_row(
                    "SELECT sealed_at_ms, payload_sha256, status_stage, last_graded_bar_date
                     FROM forward_shadow_scorecard
                     WHERE entry_id = ?1",
                    params![e.entry_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()?;

            match existing {
                None => {
                    tx.execute(
                        "INSERT INTO forward_shadow_scorecard (
                            entry_id, seal_mode, seal_date, sealed_at_ms, ticker, money_tier,
                            source_actor, strategy_id, verdict_kind, order_type, nine_ball_ceiling,
                            guard_change_alert, vnindex_matched_date, blackbox_provenance, blackbox_stars,
                            signal_close_price, planned_entry_price, stop_loss_price, target_tp1_price,
                            dojo_discipline_score, payload_sha256, fill_status, filled_date, filled_price,
                            ret_t3_net_pct, ret_t10_net_pct, ret_t20_net_pct, realized_r_t20,
                            mfe_20d_pct, mae_20d_pct, veto_saved_loss, status_stage, last_graded_bar_date
                        ) VALUES (
                            ?1, ?2, ?3, ?4, ?5, ?6,
                            ?7, ?8, ?9, ?10, ?11,
                            ?12, ?13, ?14, ?15,
                            ?16, ?17, ?18, ?19,
                            ?20, ?21, ?22, ?23, ?24,
                            ?25, ?26, ?27, ?28,
                            ?29, ?30, ?31, ?32, ?33
                        )",
                        params![
                            e.entry_id,
                            e.seal_mode,
                            e.seal_date,
                            e.sealed_at_ms,
                            e.ticker,
                            e.money_tier,
                            e.source_actor,
                            e.strategy_id,
                            e.verdict_kind,
                            e.order_type,
                            e.nine_ball_ceiling,
                            i64::from(e.guard_change_alert),
                            i64::from(e.vnindex_matched_date),
                            e.blackbox_provenance,
                            i64::from(e.blackbox_stars),
                            e.signal_close_price,
                            e.planned_entry_price,
                            e.stop_loss_price,
                            e.target_tp1_price,
                            e.dojo_discipline_score,
                            e.payload_sha256.trim().to_ascii_lowercase(),
                            e.fill_status,
                            e.filled_date,
                            e.filled_price,
                            e.ret_t3_net_pct,
                            e.ret_t10_net_pct,
                            e.ret_t20_net_pct,
                            e.realized_r_t20,
                            e.mfe_20d_pct,
                            e.mae_20d_pct,
                            i64::from(e.veto_saved_loss),
                            e.status_stage,
                            e.last_graded_bar_date,
                        ],
                    )?;
                    merged += 1;
                }
                Some((loc_sealed_ms, loc_sha, loc_stage, loc_graded)) => {
                    let inc_sha = e.payload_sha256.trim().to_ascii_lowercase();
                    let loc_sha_norm = loc_sha.trim().to_ascii_lowercase();
                    if inc_sha != loc_sha_norm {
                        if (e.sealed_at_ms, inc_sha.as_str())
                            < (loc_sealed_ms, loc_sha_norm.as_str())
                        {
                            tx.execute(
                                "DELETE FROM forward_shadow_scorecard WHERE entry_id = ?1",
                                params![e.entry_id],
                            )?;
                            tx.execute(
                                "INSERT INTO forward_shadow_scorecard (
                                    entry_id, seal_mode, seal_date, sealed_at_ms, ticker, money_tier,
                                    source_actor, strategy_id, verdict_kind, order_type, nine_ball_ceiling,
                                    guard_change_alert, vnindex_matched_date, blackbox_provenance, blackbox_stars,
                                    signal_close_price, planned_entry_price, stop_loss_price, target_tp1_price,
                                    dojo_discipline_score, payload_sha256, fill_status, filled_date, filled_price,
                                    ret_t3_net_pct, ret_t10_net_pct, ret_t20_net_pct, realized_r_t20,
                                    mfe_20d_pct, mae_20d_pct, veto_saved_loss, status_stage, last_graded_bar_date
                                ) VALUES (
                                    ?1, ?2, ?3, ?4, ?5, ?6,
                                    ?7, ?8, ?9, ?10, ?11,
                                    ?12, ?13, ?14, ?15,
                                    ?16, ?17, ?18, ?19,
                                    ?20, ?21, ?22, ?23, ?24,
                                    ?25, ?26, ?27, ?28,
                                    ?29, ?30, ?31, ?32, ?33
                                )",
                                params![
                                    e.entry_id,
                                    e.seal_mode,
                                    e.seal_date,
                                    e.sealed_at_ms,
                                    e.ticker,
                                    e.money_tier,
                                    e.source_actor,
                                    e.strategy_id,
                                    e.verdict_kind,
                                    e.order_type,
                                    e.nine_ball_ceiling,
                                    i64::from(e.guard_change_alert),
                                    i64::from(e.vnindex_matched_date),
                                    e.blackbox_provenance,
                                    i64::from(e.blackbox_stars),
                                    e.signal_close_price,
                                    e.planned_entry_price,
                                    e.stop_loss_price,
                                    e.target_tp1_price,
                                    e.dojo_discipline_score,
                                    inc_sha,
                                    e.fill_status,
                                    e.filled_date,
                                    e.filled_price,
                                    e.ret_t3_net_pct,
                                    e.ret_t10_net_pct,
                                    e.ret_t20_net_pct,
                                    e.realized_r_t20,
                                    e.mfe_20d_pct,
                                    e.mae_20d_pct,
                                    i64::from(e.veto_saved_loss),
                                    e.status_stage,
                                    e.last_graded_bar_date,
                                ],
                            )?;
                            merged += 1;
                        }
                    } else {
                        let inc_prog = (
                            stage_rank(&e.status_stage),
                            e.last_graded_bar_date.as_deref().unwrap_or(""),
                        );
                        let loc_prog =
                            (stage_rank(&loc_stage), loc_graded.as_deref().unwrap_or(""));
                        if inc_prog > loc_prog {
                            tx.execute(
                                "UPDATE forward_shadow_scorecard
                                 SET fill_status = ?1,
                                     filled_date = ?2,
                                     filled_price = ?3,
                                     ret_t3_net_pct = ?4,
                                     ret_t10_net_pct = ?5,
                                     ret_t20_net_pct = ?6,
                                     realized_r_t20 = ?7,
                                     mfe_20d_pct = ?8,
                                     mae_20d_pct = ?9,
                                     veto_saved_loss = ?10,
                                     status_stage = ?11,
                                     last_graded_bar_date = ?12
                                 WHERE entry_id = ?13",
                                params![
                                    e.fill_status,
                                    e.filled_date,
                                    e.filled_price,
                                    e.ret_t3_net_pct,
                                    e.ret_t10_net_pct,
                                    e.ret_t20_net_pct,
                                    e.realized_r_t20,
                                    e.mfe_20d_pct,
                                    e.mae_20d_pct,
                                    i64::from(e.veto_saved_loss),
                                    e.status_stage,
                                    e.last_graded_bar_date,
                                    e.entry_id,
                                ],
                            )?;
                            merged += 1;
                        }
                    }
                }
            }
        }

        tx.commit()?;
        Ok(merged)
    }
}

fn strategy_c5_oos_reference(strategy_id: &str) -> (&'static str, f64, f64) {
    match strategy_id.trim().to_ascii_uppercase().as_str() {
        "S1" => ("S1 · Mua Hỗ Trợ KT01", 3.8, 1.2),
        "S2" => ("S2 · Đáy 2 Phân Kỳ", 3.2, 0.6),
        "S3" => ("S3 · Ichimoku V7 6-18-36", 3.6, 1.4),
        "S4" => ("S4 · Vòng Quay Kép Dòng Tiền", 3.5, 1.8),
        "S5" => ("S5 · Tắc Nghẽn Bứt Phá", 3.5, 1.2),
        "S6" => ("S6 · Hội Tụ Đa Cổng", 3.2, 1.0),
        "S7" => ("S7 · Mua Chỉnh BB(15,2)", 3.4, 1.1),
        "S8" => ("S8 · Vượt Cản Retest 2A-2", 3.6, 1.3),
        "S9" => ("S9 · Medio Keylevel CHoCH", 3.4, 1.1),
        "S10" => ("S10 · Tam Hợp QMV×PA 123BO", 3.0, 1.2),
        "S11" => ("S11 · PA 2 Chiều VN30F/T+0", 4.0, 2.0),
        _ => ("Chiến lược Tùy chỉnh / Học mới", 3.5, 1.2),
    }
}

/// Computes per-strategy Advisory-Only health rows (`Kill-Line 2.0x OOS MaxDD` & `Frequency Drift`)
/// from filled forward shadow entries (`Mũi C1` — never locks or suppresses chart signals).
#[must_use]
pub fn compute_strategy_health_rows(
    filled: &[&ForwardShadowEntryDto],
    distinct_sealed_days: usize,
) -> Vec<StrategyHealthRowDto> {
    let mut grouped: std::collections::BTreeMap<String, Vec<&ForwardShadowEntryDto>> =
        std::collections::BTreeMap::new();
    for &entry in filled {
        let sid = entry.strategy_id.trim().to_ascii_uppercase();
        if sid.is_empty() || sid == "HARD_VETO" {
            continue;
        }
        grouped.entry(sid).or_default().push(entry);
    }

    let mut out = Vec::with_capacity(grouped.len());
    for (sid, mut rows) in grouped {
        rows.sort_by(|a, b| {
            a.seal_date
                .cmp(&b.seal_date)
                .then_with(|| a.entry_id.cmp(&b.entry_id))
        });

        let (label_vi, ref_oos_dd_pct, exp_freq_20d) = strategy_c5_oos_reference(&sid);
        let mut eq = 1.0_f64;
        let mut peak = 1.0_f64;
        let mut max_dd_pct = 0.0_f64;
        for r in &rows {
            if let Some(trade_ret) = r
                .ret_t20_net_pct
                .or(r.ret_t10_net_pct)
                .or(r.ret_t3_net_pct)
                .filter(|v| v.is_finite())
            {
                // 1/6-slot portfolio allocation (`16.67%` per position, matching Shadow Portfolio Gate 4)
                eq *= (1.0 + (trade_ret * 0.01) / 6.0).max(0.01);
                peak = peak.max(eq);
                let dd = ((peak - eq) / peak) * 100.0;
                max_dd_pct = max_dd_pct.max(dd);
            }
        }
        let live_ret_pct = (eq - 1.0) * 100.0;
        let watch_line = ref_oos_dd_pct;
        let kill_line = 2.0 * ref_oos_dd_pct;
        let dist_to_kill_pct = if kill_line > 1.0e-9 {
            (max_dd_pct / kill_line) * 100.0
        } else {
            0.0
        };

        let trades_per_20 = if distinct_sealed_days > 0 {
            (rows.len() as f64 / distinct_sealed_days as f64) * 20.0
        } else {
            0.0
        };
        let frequency_ratio = if distinct_sealed_days >= 15 && exp_freq_20d > 1.0e-9 {
            Some(trades_per_20 / exp_freq_20d)
        } else {
            None
        };
        let frequency_drift_flagged =
            frequency_ratio.is_some_and(|ratio| !(0.50..=2.00).contains(&ratio));

        let (health_status, advisory_note_vi) = if dist_to_kill_pct >= 100.0 - 1.0e-9 {
            (
                "KILL_LINE_ALERT".to_owned(),
                "Chiến lược đang lệch chuẩn kiểm định — cân nhắc hạ 1/2 quy mô hoặc rà soát trong Ablation"
                    .to_owned(),
            )
        } else if frequency_drift_flagged {
            (
                "FREQ_DRIFT".to_owned(),
                format!(
                    "Mật độ lệnh lệch chuẩn OOS ({:.2}× kỳ vọng sau {} phiên) — rà soát lại bộ lọc chế độ thị trường (Advisory-Only)",
                    frequency_ratio.unwrap_or(1.0),
                    distinct_sealed_days
                ),
            )
        } else if dist_to_kill_pct > 50.0 {
            (
                "WATCH".to_owned(),
                "Sụt giảm vượt 1.0× OOS MaxDD (>50% quãng đường tới Kill-Line) — theo dõi sát kỷ luật cắt lỗ (Advisory-Only)"
                    .to_owned(),
            )
        } else {
            (
                "KEEP".to_owned(),
                "Độ lệch sụt giảm và tần suất lệnh nằm trong biên chuẩn OOS C5 (Advisory-Only)"
                    .to_owned(),
            )
        };

        out.push(StrategyHealthRowDto {
            strategy_id: sid.clone(),
            strategy_label_vi: if label_vi.starts_with(&sid) {
                label_vi.to_owned()
            } else {
                format!("{sid} · {label_vi}")
            },
            filled_trades_count: rows.len(),
            distinct_sealed_sessions: distinct_sealed_days,
            live_return_pct: live_ret_pct,
            live_dd_pct: max_dd_pct,
            reference_oos_max_dd_pct: ref_oos_dd_pct,
            watch_line_dd_pct: watch_line,
            kill_line_dd_pct: kill_line,
            distance_to_kill_line_pct: dist_to_kill_pct,
            trades_per_20_sessions: trades_per_20,
            expected_oos_trades_per_20_sessions: exp_freq_20d,
            frequency_ratio,
            frequency_drift_flagged,
            health_status,
            advisory_note_vi,
            advisory_only: true,
        });
    }

    // Sort alerts first (`KILL_LINE_ALERT` -> `FREQ_DRIFT` -> `WATCH` -> `KEEP`), then by distance_to_kill_line_pct desc
    let status_rank = |s: &str| -> u8 {
        match s {
            "KILL_LINE_ALERT" => 0,
            "FREQ_DRIFT" => 1,
            "WATCH" => 2,
            _ => 3,
        }
    };
    out.sort_by(|a, b| {
        status_rank(&a.health_status)
            .cmp(&status_rank(&b.health_status))
            .then_with(|| {
                b.distance_to_kill_line_pct
                    .total_cmp(&a.distance_to_kill_line_pct)
            })
            .then_with(|| a.strategy_id.cmp(&b.strategy_id))
    });
    out
}

struct PreloadedAuditUniverseSym {
    ticker: String,
    symbol: String,
    sym_upper: String,
    exchange: String,
    group: QmvSectorGroup,
    sector: QmvSector,
    base_tier: QmvMoneyTier,
    splits_candles: Vec<Candle>,
    raw_candles: Vec<Candle>,
}

fn build_qmv_real_obs_by_ts(
    points: Option<&[QmvTechnicalMetricsPointDto]>,
    effective_cut_ms: i64,
) -> HashMap<i64, QmvRealDailyObs> {
    let Some(pts) = points else {
        return HashMap::new();
    };
    let end = pts.partition_point(|pt| pt.timestamp_ms <= effective_cut_ms);
    let slice = &pts[..end];
    let mut map = HashMap::with_capacity(slice.len());
    for pt in slice {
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
        map.insert(
            ts_sec,
            QmvRealDailyObs {
                tmc: pt.tmc,
                tma20: pt.tma20,
                tma50: pt.tma50,
                dspi: pt.dspi,
                mpicp_all: pt.mpicp_all,
                trading_score: stars_est,
                money_in_today: pt.tmc.zip(pt.tma20).is_some_and(|(tmc, t20)| tmc > t20),
                reversal_up_t_plus: pt.dspi.is_some_and(|d| d > 0.0),
            },
        );
    }
    map
}

fn lookup_causal_qmv_tech_point_as_of<'a>(
    points: Option<&'a [QmvTechnicalMetricsPointDto]>,
    effective_ymd: &str,
) -> Option<&'a QmvTechnicalMetricsPointDto> {
    let pts = points?;
    let end = pts.partition_point(|pt| pt.content_date.as_str() <= effective_ymd);
    end.checked_sub(1).and_then(|idx| pts.get(idx))
}

#[allow(clippy::too_many_arguments)]
fn evaluate_audit_checkpoint_in_ram(
    requested_ymd: &str,
    vni_all_bars: &[OhlcvBar],
    vni_all_candles: &[Candle],
    preloaded_syms: &[PreloadedAuditUniverseSym],
    qmv_real_syms: &HashSet<String>,
    preloaded_qmv_tech: &HashMap<String, Vec<QmvTechnicalMetricsPointDto>>,
    all_pit_funda: &HashMap<String, Vec<PitQuarterlyFundamentalRecord>>,
    universe_has_pit_bctc: bool,
    precomputed_tiers: Option<&HashMap<String, (QmvMoneyTier, bool)>>,
    shared_sim: Option<&AutonomousTraderSim>,
    diag_tapes: &HashMap<String, PrecomputedCausalDiagnosisTape>,
    now_ms: i64,
) -> Option<(String, Vec<ForwardShadowEntryDto>)> {
    let mode_clean = "replay_60d_audit";
    let req_cut_ms = end_of_day_ms(requested_ymd)?;
    let vni_end = vni_all_bars.partition_point(|b| b.timestamp <= req_cut_ms);
    if vni_end == 0 {
        return None;
    }
    let vni_start = vni_end.saturating_sub(400);
    let vni_bars = &vni_all_bars[vni_start..vni_end];
    let vni_candles = &vni_all_candles[vni_start..vni_end];
    let last_vni_bar = vni_bars.last()?;
    let effective_ymd = format_ms_ymd(last_vni_bar.timestamp);
    let effective_cut_ms = end_of_day_ms(&effective_ymd).unwrap_or(last_vni_bar.timestamp);
    let effective_cut_sec = effective_cut_ms.div_euclid(1_000);
    let vni_day = last_vni_bar.timestamp.div_euclid(86_400_000);

    struct SlicedSym<'a> {
        src: &'a PreloadedAuditUniverseSym,
        sp_end: usize,
        raw_end: usize,
        tier: QmvMoneyTier,
        raw_px: Option<f64>,
        matched_vni_date: bool,
        candles: &'a [Candle],
        raw_candles: &'a [Candle],
    }

    let mut loaded: Vec<SlicedSym<'_>> = Vec::with_capacity(preloaded_syms.len());
    for s in preloaded_syms {
        let sp_end = s
            .splits_candles
            .partition_point(|c| c.timestamp <= effective_cut_sec);
        if sp_end < 60 {
            continue;
        }
        let sp_start = sp_end.saturating_sub(280);
        let candles = &s.splits_candles[sp_start..sp_end];
        let last_sym_day = candles.last().unwrap().timestamp.div_euclid(86_400);
        let matched_vni_date = last_sym_day == vni_day;

        let raw_end = s
            .raw_candles
            .partition_point(|c| c.timestamp <= effective_cut_sec);
        let raw_start = raw_end.saturating_sub(280);
        let raw_candles = &s.raw_candles[raw_start..raw_end];
        let raw_px = raw_candles
            .last()
            .map(|c| c.close)
            .or_else(|| candles.last().map(|c| c.close));
        let mut eff_tier = s.base_tier;
        if let Some(rpx) = raw_px
            && rpx > 0.0
            && rpx < 10_000.0
            && matches!(eff_tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2)
        {
            eff_tier = QmvMoneyTier::Dt3;
        }
        loaded.push(SlicedSym {
            src: s,
            sp_end,
            raw_end,
            tier: eff_tier,
            raw_px,
            matched_vni_date,
            candles,
            raw_candles,
        });
    }

    let cutoff_sec = Some(effective_cut_sec);
    if let Some(dynamic_tiers) = precomputed_tiers {
        for l in &mut loaded {
            if let Some(&(dyn_tier, _)) = dynamic_tiers.get(&l.src.sym_upper) {
                l.tier = dyn_tier;
            } else {
                l.tier = QmvMoneyTier::Dt3;
            }
        }
    } else if loaded.len() >= 80 {
        let pit_inputs: Vec<PitUniverseFeedInput<'_>> = loaded
            .iter()
            .map(|l| PitUniverseFeedInput {
                symbol: &l.src.ticker,
                adjusted_candles: l.candles,
                raw_unadjusted_candles: (!l.raw_candles.is_empty()).then_some(l.raw_candles),
            })
            .collect();
        let dynamic_tiers = resolve_live_pit_dt1_dt2_tiers(&pit_inputs, cutoff_sec);
        for l in &mut loaded {
            if let Some(&(dyn_tier, _)) = dynamic_tiers.get(&l.src.sym_upper) {
                l.tier = dyn_tier;
            } else {
                l.tier = QmvMoneyTier::Dt3;
            }
        }
    } else if loaded.len() <= 20 {
        for l in &mut loaded {
            if l.tier == QmvMoneyTier::Dt3 && l.raw_px.unwrap_or(0.0) >= 10_000.0 {
                l.tier = QmvMoneyTier::Dt2;
            }
        }
    }

    let feeds: Vec<QmvUniverseSymbolFeed<'_>> = loaded
        .iter()
        .map(|l| QmvUniverseSymbolFeed {
            symbol: &l.src.symbol,
            sector_group: l.src.group,
            money_tier: l.tier,
            raw_unadjusted_close: l.raw_px,
            candles: l.candles,
        })
        .collect();
    let (breadth, nine_ball) =
        compute_qmv_topdown_radar_with_vnindex(&feeds, Some(vni_candles), cutoff_sec);
    let ceiling_code = breadth.exposure_ceiling.code().to_owned();
    let guard_alert = nine_ball.guard_change_red_alert;
    let macro_locked_zero = ceiling_code == "0/3" || guard_alert;

    let matched_dt12_syms: HashSet<&str> = loaded
        .iter()
        .filter(|l| l.matched_vni_date && matches!(l.tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2))
        .map(|l| l.src.sym_upper.as_str())
        .collect();

    let mut cand_k_armed_entries: Vec<ForwardShadowEntryDto> = Vec::new();
    let mut cand_k_armed_syms: HashSet<String> = HashSet::new();
    if !macro_locked_zero
        && !matched_dt12_syms.is_empty()
        && let Some(end_ymd_tup) = parse_ymd_tuple(&effective_ymd)
    {
        let start_bar_ts = vni_bars
            .get(vni_bars.len().saturating_sub(140))
            .map_or(last_vni_bar.timestamp, |b| b.timestamp);
        let start_ymd_tup = parse_ymd_tuple(&format_ms_ymd(start_bar_ts)).unwrap_or(end_ymd_tup);
        let sim_cfg = AutonomousSimConfig {
            start_ymd: start_ymd_tup,
            end_ymd: end_ymd_tup,
            ..AutonomousSimConfig::default()
        };
        let sim_rep_opt = if let Some(sim) = shared_sim {
            Some(sim.run(&sim_cfg))
        } else {
            let mut sim_inputs: Vec<AutonomousSymbolInput> = Vec::new();
            for item in loaded.iter().filter(|l| {
                l.matched_vni_date && matches!(l.tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2)
            }) {
                let qmv_real_by_ts = build_qmv_real_obs_by_ts(
                    preloaded_qmv_tech
                        .get(&item.src.sym_upper)
                        .map(Vec::as_slice),
                    effective_cut_ms,
                );
                let pit_fundamentals: Vec<PitFundamentalObs> = all_pit_funda
                    .get(&item.src.sym_upper)
                    .map(|rows| {
                        rows.iter()
                            .filter(|r| r.public_visible_ts_ms <= effective_cut_ms)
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
                            .collect()
                    })
                    .unwrap_or_default();
                let venue_limit_pct = match item.src.exchange.as_str() {
                    "UPCOM" => 0.15,
                    "HNX" => 0.10,
                    _ => 0.07,
                };
                sim_inputs.push(AutonomousSymbolInput {
                    ticker: item.src.ticker.clone(),
                    symbol: item.src.symbol.clone(),
                    exchange: item.src.exchange.clone(),
                    venue_limit_pct,
                    adjusted_candles: item.candles.to_vec(),
                    raw_unadjusted_candles: if item.raw_candles.is_empty() {
                        item.candles.to_vec()
                    } else {
                        item.raw_candles.to_vec()
                    },
                    qmv_real_by_ts,
                    pit_fundamentals,
                });
            }
            if sim_inputs.is_empty() {
                None
            } else {
                let sim =
                    AutonomousTraderSim::new(vni_candles, &sim_inputs, PitQuarterConfig::default());
                Some(sim.run(&sim_cfg))
            }
        };
        if let Some(sim_rep) = sim_rep_opt
            && sim_rep.latest_nine_ball_ceiling != "0/3"
        {
            for ord in sim_rep.armed_next_session_orders {
                if !matches!(
                    ord.action_kind.as_str(),
                    "BUY_LO_1" | "ADD_LO_2" | "ADD_LO_3"
                ) {
                    continue;
                }
                let sym_clean = ord
                    .ticker
                    .split(':')
                    .next_back()
                    .unwrap_or(&ord.ticker)
                    .to_ascii_uppercase();
                if !matched_dt12_syms.contains(sym_clean.as_str())
                    || !cand_k_armed_syms.insert(sym_clean.clone())
                {
                    continue;
                }
                let sig_px = ord.adj_order_price.max(1e-6);
                let ent_px = Some(sig_px);
                let sl_px = Some(ord.adj_stop_loss.max(1e-6));
                let tp1_px = Some(ord.adj_target_price.max(sig_px * 1.02));
                let sha = compute_forward_entry_sha256(
                    mode_clean,
                    &effective_ymd,
                    &ord.ticker,
                    "ACTIONABLE_LONG",
                    "LIMIT_TOUCH_LINE",
                    &ceiling_code,
                    sig_px,
                    ent_px,
                    sl_px,
                    tp1_px,
                );
                let prov = if qmv_real_syms.contains(&sym_clean) {
                    "qmv_real".to_owned()
                } else {
                    "local_proxy_calibrated".to_owned()
                };
                cand_k_armed_entries.push(ForwardShadowEntryDto {
                    entry_id: format!("fsc_{mode_clean}_{effective_ymd}_{sym_clean}_cand_k_t1"),
                    seal_mode: mode_clean.to_owned(),
                    seal_date: effective_ymd.clone(),
                    sealed_at_ms: now_ms,
                    ticker: ord.ticker,
                    money_tier: ord.pit_money_tier,
                    source_actor: "cand_k_armed_t1".to_owned(),
                    strategy_id: ord.playbook,
                    verdict_kind: "ACTIONABLE_LONG".to_owned(),
                    order_type: "LIMIT_TOUCH_LINE".to_owned(),
                    nine_ball_ceiling: ceiling_code.clone(),
                    guard_change_alert: guard_alert,
                    vnindex_matched_date: true,
                    blackbox_provenance: prov,
                    blackbox_stars: 4,
                    signal_close_price: sig_px,
                    planned_entry_price: ent_px,
                    stop_loss_price: sl_px,
                    target_tp1_price: tp1_px,
                    dojo_discipline_score: 95.0,
                    payload_sha256: sha,
                    sha256_valid: true,
                    fill_status: "PENDING".to_owned(),
                    filled_date: None,
                    filled_price: None,
                    ret_t3_net_pct: None,
                    ret_t10_net_pct: None,
                    ret_t20_net_pct: None,
                    realized_r_t20: None,
                    mfe_20d_pct: None,
                    mae_20d_pct: None,
                    veto_saved_loss: false,
                    status_stage: "OPEN_PENDING".to_owned(),
                    last_graded_bar_date: None,
                });
            }
        }
    }

    let mut actionable_cands: Vec<(f64, ForwardShadowEntryDto)> = Vec::new();
    let mut wait_cands: Vec<(f64, ForwardShadowEntryDto)> = Vec::new();
    let mut veto_cands: Vec<(f64, ForwardShadowEntryDto)> = Vec::new();

    for item in loaded
        .iter()
        .filter(|l| l.matched_vni_date && matches!(l.tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2))
    {
        let diag_opt = if let Some(tape) = diag_tapes.get(&item.src.sym_upper) {
            let raw_prefix = (item.raw_end > 0).then_some(&item.src.raw_candles[..item.raw_end]);
            tape.evaluate_prefix(
                &item.src.symbol,
                &item.src.splits_candles,
                item.sp_end,
                raw_prefix,
                Some(vni_candles),
                item.raw_px,
                Some(item.tier),
                Some(item.src.sector),
            )
        } else {
            let lim_pct = match item.src.exchange.as_str() {
                "UPCOM" => 0.15,
                "HNX" => 0.10,
                _ => 0.07,
            };
            sumi_core::fox_dna::evaluate_qmv_pa_unified_diagnosis_with_taxonomy(
                Some(item.src.symbol.as_str()),
                item.candles,
                (!item.raw_candles.is_empty()).then_some(item.raw_candles),
                Some(vni_candles),
                item.raw_px,
                lim_pct,
                Some(item.tier),
                Some(item.src.sector),
                false,
            )
        };
        let Some(mut diag) = diag_opt else {
            continue;
        };

        let mut prov = "sumi_native_bb_v41".to_owned();
        if let Some(real_bb) = lookup_causal_qmv_tech_point_as_of(
            preloaded_qmv_tech
                .get(&item.src.sym_upper)
                .map(Vec::as_slice),
            &effective_ymd,
        ) {
            override_blackbox_bar_with_qmv_real(
                &mut diag.qmv_blackbox,
                real_bb.tmc,
                real_bb.tma20,
                real_bb.tma50,
                real_bb.dspi,
                real_bb.mpicp_all,
                real_bb.trading_score,
                real_bb.money_in_today,
                real_bb.reversal_up_t_plus,
            );
            prov = "qmv_real".to_owned();
            sumi_core::fox_dna::recompute_diagnosis_after_blackbox_override(
                &mut diag,
                item.candles,
                true,
                false,
                true,
            );
        }

        let pit_obs: Vec<PitFundamentalObs> = all_pit_funda
            .get(&item.src.sym_upper)
            .map(|rows| {
                rows.iter()
                    .filter(|r| r.public_visible_ts_ms <= effective_cut_ms)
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
                    .collect()
            })
            .unwrap_or_default();
        apply_live_cand_q_gates_to_diagnosis(
            &mut diag,
            &item.src.symbol,
            item.candles,
            Some(vni_candles),
            &pit_obs,
            item.tier,
            Some(breadth.exposure_ceiling),
            breadth.vnindex_uptrend,
            Some(breadth.bbs20_pct),
            Some(breadth.index_breadth_divergence),
            universe_has_pit_bctc,
            false,
        );

        let last_px = diag.last_close;
        let tier_code = item.tier.code().to_owned();
        let is_veto = macro_locked_zero
            || matches!(
                diag.action_stance.as_str(),
                "STAND_ASIDE_OR_REDUCE" | "AVOID" | "DEFENSIVE_TRIM"
            );

        if is_veto {
            let sha = compute_forward_entry_sha256(
                mode_clean,
                &effective_ymd,
                &item.src.ticker,
                "HARD_VETO",
                "NONE",
                &ceiling_code,
                last_px,
                None,
                None,
                None,
            );
            let danger_score = if matches!(
                diag.qmv_cycle.node,
                sumi_core::indicators::QmvCycleNode::Node6Breakdown
                    | sumi_core::indicators::QmvCycleNode::Node7Redistrib
                    | sumi_core::indicators::QmvCycleNode::Node8MarkdownPanic
            ) {
                90.0 - f64::from(diag.qmv_blackbox.stars) * 8.0
            } else {
                60.0 - f64::from(diag.qmv_blackbox.stars) * 5.0
            };
            veto_cands.push((
                danger_score,
                ForwardShadowEntryDto {
                    entry_id: format!(
                        "fsc_{mode_clean}_{effective_ymd}_{}_scanner",
                        item.src.symbol
                    ),
                    seal_mode: mode_clean.to_owned(),
                    seal_date: effective_ymd.clone(),
                    sealed_at_ms: now_ms,
                    ticker: item.src.ticker.clone(),
                    money_tier: tier_code,
                    source_actor: "sumi_scanner_top".to_owned(),
                    strategy_id: "HARD_VETO".to_owned(),
                    verdict_kind: "HARD_VETO".to_owned(),
                    order_type: "NONE".to_owned(),
                    nine_ball_ceiling: ceiling_code.clone(),
                    guard_change_alert: guard_alert,
                    vnindex_matched_date: item.matched_vni_date,
                    blackbox_provenance: prov,
                    blackbox_stars: diag.qmv_blackbox.stars,
                    signal_close_price: last_px,
                    planned_entry_price: None,
                    stop_loss_price: None,
                    target_tp1_price: None,
                    dojo_discipline_score: 94.0,
                    payload_sha256: sha,
                    sha256_valid: true,
                    fill_status: "VETO_BENCHMARK".to_owned(),
                    filled_date: None,
                    filled_price: None,
                    ret_t3_net_pct: None,
                    ret_t10_net_pct: None,
                    ret_t20_net_pct: None,
                    realized_r_t20: None,
                    mfe_20d_pct: None,
                    mae_20d_pct: None,
                    veto_saved_loss: false,
                    status_stage: "OPEN_PENDING".to_owned(),
                    last_graded_bar_date: None,
                },
            ));
            continue;
        }

        let swing_r = diag.fox_dna.optimal_fixed_r.clamp(1.6, 2.2);
        let is_wait = diag.action_stance == "WAIT_AT_KEYLEVEL";
        let uptrend_kl = (diag.pa_medio.trend == sumi_core::indicators::MedioTrendState::Uptrend)
            .then_some(diag.pa_medio.imp_keylevel)
            .flatten()
            .filter(|&k| k > 0.0 && k < last_px);
        let (entry_px, sl_px, tp1_px) = if let Some(ref sig) = diag.sumi_v4_signature {
            let fz = sig
                .flip_zone_price
                .filter(|&p| p > 0.0 && p < last_px)
                .or(uptrend_kl)
                .unwrap_or(last_px * 0.955);
            let lim = if is_wait && fz < last_px && fz > last_px * 0.90 {
                fz
            } else {
                sig.recommended_entry.min(last_px * 1.003)
            };
            let raw_sl = if is_wait && lim < last_px {
                lim * 0.95
            } else {
                sig.recommended_stop_loss.unwrap_or(fz.min(lim * 0.965))
            };
            let sl = raw_sl.max(lim * 0.925).min(lim * 0.985);
            let r = (lim - sl).max(lim * 0.015);
            let tp1 = sig
                .recommended_target_hvn
                .filter(|&hvn| hvn >= lim + 1.2 * r)
                .unwrap_or(lim + swing_r * r);
            (lim, sl, tp1)
        } else {
            let kl = uptrend_kl.unwrap_or(last_px * 0.955);
            let lim = if is_wait && kl < last_px && kl > last_px * 0.91 {
                kl
            } else {
                last_px * 1.003
            };
            let sl = if is_wait {
                (lim * 0.95).max(lim * 0.925)
            } else {
                kl.min(lim * 0.965).max(lim * 0.925)
            };
            let r = (lim - sl).max(lim * 0.015);
            (lim, sl, lim + swing_r * r)
        };

        let verdict_kind = if is_wait {
            "WAIT_LIMIT"
        } else {
            "ACTIONABLE_LONG"
        };
        let sha = compute_forward_entry_sha256(
            mode_clean,
            &effective_ymd,
            &item.src.ticker,
            verdict_kind,
            "LIMIT_TOUCH_LINE",
            &ceiling_code,
            last_px,
            Some(entry_px),
            Some(sl_px),
            Some(tp1_px),
        );
        let sig_prio = diag
            .sumi_v4_signature
            .as_ref()
            .map_or(50.0, |s| s.priority_score);
        let m2_m3_bonus = diag.sumi_v4_signature.as_ref().map_or(0.0, |s| {
            if s.buy_signal.is_actionable_entry() {
                25.0
            } else {
                0.0
            }
        });
        let rank_score = sig_prio + m2_m3_bonus + f64::from(diag.qmv_blackbox.stars) * 6.0;
        let dto = ForwardShadowEntryDto {
            entry_id: format!(
                "fsc_{mode_clean}_{effective_ymd}_{}_scanner",
                item.src.symbol
            ),
            seal_mode: mode_clean.to_owned(),
            seal_date: effective_ymd.clone(),
            sealed_at_ms: now_ms,
            ticker: item.src.ticker.clone(),
            money_tier: tier_code,
            source_actor: "sumi_scanner_top".to_owned(),
            strategy_id: "SUMI_V4".to_owned(),
            verdict_kind: verdict_kind.to_owned(),
            order_type: "LIMIT_TOUCH_LINE".to_owned(),
            nine_ball_ceiling: ceiling_code.clone(),
            guard_change_alert: guard_alert,
            vnindex_matched_date: item.matched_vni_date,
            blackbox_provenance: prov,
            blackbox_stars: diag.qmv_blackbox.stars,
            signal_close_price: last_px,
            planned_entry_price: Some(entry_px),
            stop_loss_price: Some(sl_px),
            target_tp1_price: Some(tp1_px),
            dojo_discipline_score: if item.matched_vni_date { 92.0 } else { 78.0 },
            payload_sha256: sha,
            sha256_valid: true,
            fill_status: "PENDING".to_owned(),
            filled_date: None,
            filled_price: None,
            ret_t3_net_pct: None,
            ret_t10_net_pct: None,
            ret_t20_net_pct: None,
            realized_r_t20: None,
            mfe_20d_pct: None,
            mae_20d_pct: None,
            veto_saved_loss: false,
            status_stage: "OPEN_PENDING".to_owned(),
            last_graded_bar_date: None,
        };
        if cand_k_armed_syms.contains(&item.src.sym_upper) {
            continue;
        }
        if verdict_kind == "ACTIONABLE_LONG" {
            actionable_cands.push((rank_score, dto));
        } else {
            wait_cands.push((rank_score, dto));
        }
    }

    actionable_cands.sort_by(|a, b| b.0.total_cmp(&a.0));
    wait_cands.sort_by(|a, b| b.0.total_cmp(&a.0));
    veto_cands.sort_by(|a, b| b.0.total_cmp(&a.0));

    let max_act_total = match ceiling_code.as_str() {
        "3/3" => 6,
        "2/3" => 4,
        "1/3" => 2,
        _ => 0,
    };
    let cand_k_sealed: Vec<ForwardShadowEntryDto> = cand_k_armed_entries
        .into_iter()
        .take(max_act_total)
        .collect();
    let rem_act = max_act_total.saturating_sub(cand_k_sealed.len());
    let sel_act: Vec<ForwardShadowEntryDto> = actionable_cands
        .into_iter()
        .take(rem_act)
        .map(|(_, d)| d)
        .collect();
    let sel_wait: Vec<ForwardShadowEntryDto> = wait_cands
        .into_iter()
        .take(if macro_locked_zero { 0 } else { 2 })
        .map(|(_, d)| d)
        .collect();
    let sel_veto: Vec<ForwardShadowEntryDto> = veto_cands
        .into_iter()
        .take(if macro_locked_zero { 5 } else { 3 })
        .map(|(_, d)| d)
        .collect();

    let mut to_insert =
        Vec::with_capacity(cand_k_sealed.len() + sel_act.len() + sel_wait.len() + sel_veto.len());
    to_insert.extend(cand_k_sealed);
    to_insert.extend(sel_act);
    to_insert.extend(sel_wait);
    to_insert.extend(sel_veto);
    Some((effective_ymd, to_insert))
}

#[cfg(test)]
mod forward_scorecard_tests {
    use super::*;
    use sumi_data::ResolvedSymbol;
    use tempfile::TempDir;

    #[test]
    fn forward_scorecard_seals_immutably_and_detects_sha256_tampering() {
        let tmp = TempDir::new().unwrap();
        let mkt = SqliteMarketStore::open(tmp.path().join("mkt.db")).unwrap();
        let mem = SumiAgentMemoryStore::open(&tmp.path().join("brain"), None).unwrap();

        let base_ms = 1_735_689_600_000_i64; // 2025-01-01
        for (ex, sym, is_idx) in [("HOSE", "VNINDEX", true), ("HOSE", "FPT", false)] {
            let key = SymbolKey::new(ex, sym).unwrap();
            mkt.upsert_symbol(&ResolvedSymbol::from_cafef_vn_ticker(ex, sym, is_idx))
                .unwrap();
            let bars: Vec<OhlcvBar> = (0..100_i64)
                .map(|d| {
                    let px = if is_idx {
                        1250.0 + (d as f64) * 1.5
                    } else {
                        100_000.0 + (d as f64) * 650.0
                    };
                    OhlcvBar::new(
                        base_ms + d * 86_400_000,
                        px - 200.0,
                        px + 500.0,
                        px - 400.0,
                        px,
                        1_500_000.0,
                    )
                })
                .collect();
            mkt.upsert_bars(
                &SeriesKey::new(&key, Interval::D1, Adjustment::Splits),
                &bars,
                "test",
                Some(true),
            )
            .unwrap();
        }

        let seal_ymd = format_ms_ymd(base_ms + 70 * 86_400_000);
        let sealed = mem
            .seal_single_symbol_shadow_entry(&mkt, "HOSE:FPT", "copilot_manual", Some(&seal_ymd))
            .unwrap();
        assert!(sealed.sha256_valid);

        let dash = mem.get_forward_scorecard_dashboard("live_eod").unwrap();
        assert_eq!(dash.total_sealed_entries, 1);
        assert!(dash.sha256_all_verified);
        assert!(dash.entries[0].ret_t20_net_pct.is_some());

        // Attempt direct SQLite tampering on `planned_entry_price` -> `sha256_all_verified` MUST flip to false!
        let conn = rusqlite::Connection::open(mem.db_path()).unwrap();
        conn.execute(
            "UPDATE forward_shadow_scorecard SET signal_close_price = signal_close_price * 0.5 WHERE entry_id = ?1",
            params![sealed.entry_id],
        )
        .unwrap();
        let dash_tampered = mem.get_forward_scorecard_dashboard("live_eod").unwrap();
        assert!(!dash_tampered.sha256_all_verified);
        assert_eq!(dash_tampered.tampered_entries_count, 1);
        assert_eq!(dash_tampered.promotion_verdict, "GATE_FAILED");
    }

    #[test]
    fn chang4b_burn_in_60_sessions_gate_zero_stale_bar_and_first_seal_wins_merge() {
        let tmp = TempDir::new().unwrap();
        let mem = SumiAgentMemoryStore::open(&tmp.path().join("brain_4b"), None).unwrap();

        // 1. Empty slice merge is a clean no-op
        assert_eq!(mem.merge_forward_shadow_entries_immutable(&[]).unwrap(), 0);

        let mk_entry = |day_idx: usize, matched_vni: bool, stage: &str| -> ForwardShadowEntryDto {
            let base = NaiveDate::from_ymd_opt(2026, 8, 1).unwrap();
            let sdate = (base + chrono::Days::new(day_idx as u64))
                .format("%Y-%m-%d")
                .to_string();
            let sha = compute_forward_entry_sha256(
                "live_eod",
                &sdate,
                "HOSE:FPT",
                "ACTIONABLE_LONG",
                "LIMIT_TOUCH_LINE",
                "2/3",
                120_000.0,
                Some(120_000.0),
                Some(114_000.0),
                Some(132_000.0),
            );
            ForwardShadowEntryDto {
                entry_id: format!("fsc_live_eod_{sdate}_FPT_cand_k_t1"),
                seal_mode: "live_eod".to_owned(),
                seal_date: sdate.clone(),
                sealed_at_ms: 1_754_000_000_000 + (day_idx as i64) * 86_400_000,
                ticker: "HOSE:FPT".to_owned(),
                money_tier: "DT1".to_owned(),
                source_actor: "cand_k_armed_t1".to_owned(),
                strategy_id: "S4".to_owned(),
                verdict_kind: "ACTIONABLE_LONG".to_owned(),
                order_type: "LIMIT_TOUCH_LINE".to_owned(),
                nine_ball_ceiling: "2/3".to_owned(),
                guard_change_alert: false,
                vnindex_matched_date: matched_vni,
                blackbox_provenance: "qmv_real".to_owned(),
                blackbox_stars: 5,
                signal_close_price: 120_000.0,
                planned_entry_price: Some(120_000.0),
                stop_loss_price: Some(114_000.0),
                target_tp1_price: Some(132_000.0),
                dojo_discipline_score: 95.0,
                payload_sha256: sha,
                sha256_valid: true,
                fill_status: "FILLED_LIMIT".to_owned(),
                filled_date: Some(sdate.clone()),
                filled_price: Some(120_000.0),
                ret_t3_net_pct: Some(2.1),
                ret_t10_net_pct: Some(4.8),
                ret_t20_net_pct: if stage == "COMPLETED_T20" {
                    Some(8.5)
                } else {
                    None
                },
                realized_r_t20: if stage == "COMPLETED_T20" {
                    Some(1.7)
                } else {
                    None
                },
                mfe_20d_pct: Some(9.4),
                mae_20d_pct: Some(-0.9),
                veto_saved_loss: false,
                status_stage: stage.to_owned(),
                last_graded_bar_date: Some(sdate),
            }
        };

        // 2. 59 distinct sessions (< 60 target) with 59 winning T+20 trades -> still SHADOW_ACCUMULATING_SAMPLES!
        let batch_59: Vec<ForwardShadowEntryDto> = (0..59)
            .map(|i| mk_entry(i, true, "COMPLETED_T20"))
            .collect();
        assert_eq!(
            mem.merge_forward_shadow_entries_immutable(&batch_59)
                .unwrap(),
            59
        );
        let dash_59 = mem.get_forward_scorecard_dashboard("live_eod").unwrap();
        assert_eq!(dash_59.distinct_sealed_days, 59);
        assert_eq!(dash_59.burn_in_target_sessions, 60);
        assert_eq!(dash_59.stale_bars_count, 0);
        assert_eq!(dash_59.promotion_verdict, "SHADOW_ACCUMULATING_SAMPLES");

        // 3. Monotonic progression guard: attempting to regress day 0 back to OPEN_PENDING is ignored (0 rows updated)
        let regressed = mk_entry(0, true, "OPEN_PENDING");
        assert_eq!(
            mem.merge_forward_shadow_entries_immutable(&[regressed])
                .unwrap(),
            0
        );

        // 4. Sealing the 60th distinct session unlocks READY_LIVE_CAPITAL (`5/5` gates green)!
        let day_60 = mk_entry(59, true, "COMPLETED_T20");
        assert_eq!(
            mem.merge_forward_shadow_entries_immutable(&[day_60])
                .unwrap(),
            1
        );
        let dash_60 = mem.get_forward_scorecard_dashboard("live_eod").unwrap();
        assert_eq!(dash_60.distinct_sealed_days, 60);
        assert!((dash_60.burn_in_progress_pct - 100.0).abs() < 1e-6);
        assert_eq!(dash_60.promotion_verdict, "READY_LIVE_CAPITAL");

        // 5. Zero Stale-Bar Gate: a single stale-bar entry (`vnindex_matched_date == false`) fails Gate 1 -> GATE_FAILED
        let stale_61 = mk_entry(60, false, "OPEN_PENDING");
        mem.merge_forward_shadow_entries_immutable(&[stale_61])
            .unwrap();
        let dash_stale = mem.get_forward_scorecard_dashboard("live_eod").unwrap();
        assert_eq!(dash_stale.stale_bars_count, 1);
        assert_eq!(dash_stale.promotion_verdict, "GATE_FAILED");
    }

    #[test]
    fn mui_c1_strategy_health_kill_line_watch_and_frequency_drift_advisory_only() {
        let mk = |id: usize, strat: &str, ret_t20: f64| -> ForwardShadowEntryDto {
            let sdate = format!("2026-09-{:02}", (id % 28) + 1);
            let sha = compute_forward_entry_sha256(
                "live_eod",
                &sdate,
                "HOSE:FPT",
                "ACTIONABLE_LONG",
                "LIMIT_TOUCH_LINE",
                "2/3",
                120_000.0,
                Some(120_000.0),
                Some(114_000.0),
                Some(132_000.0),
            );
            ForwardShadowEntryDto {
                entry_id: format!("fsc_test_{strat}_{id:03}"),
                seal_mode: "live_eod".to_owned(),
                seal_date: sdate.clone(),
                sealed_at_ms: 1_757_000_000_000 + (id as i64) * 86_400_000,
                ticker: "HOSE:FPT".to_owned(),
                money_tier: "DT1".to_owned(),
                source_actor: "cand_k_armed_t1".to_owned(),
                strategy_id: strat.to_owned(),
                verdict_kind: "ACTIONABLE_LONG".to_owned(),
                order_type: "LIMIT_TOUCH_LINE".to_owned(),
                nine_ball_ceiling: "2/3".to_owned(),
                guard_change_alert: false,
                vnindex_matched_date: true,
                blackbox_provenance: "qmv_real".to_owned(),
                blackbox_stars: 4,
                signal_close_price: 120_000.0,
                planned_entry_price: Some(120_000.0),
                stop_loss_price: Some(114_000.0),
                target_tp1_price: Some(132_000.0),
                dojo_discipline_score: 94.0,
                payload_sha256: sha,
                sha256_valid: true,
                fill_status: "FILLED_LIMIT".to_owned(),
                filled_date: Some(sdate.clone()),
                filled_price: Some(120_000.0),
                ret_t3_net_pct: Some(ret_t20 * 0.3),
                ret_t10_net_pct: Some(ret_t20 * 0.6),
                ret_t20_net_pct: Some(ret_t20),
                realized_r_t20: Some(ret_t20 / 5.0),
                mfe_20d_pct: Some(ret_t20.max(0.5)),
                mae_20d_pct: Some(ret_t20.min(-0.5)),
                veto_saved_loss: false,
                status_stage: "COMPLETED_T20".to_owned(),
                last_graded_bar_date: Some(sdate),
            }
        };

        // 1. `< 15` distinct sessions -> `frequency_ratio` MUST stay `None` (no premature small-sample drift flag!)
        let e_keep = mk(1, "S10", 6.0);
        let refs_small = vec![&e_keep];
        let h_small = compute_strategy_health_rows(&refs_small, 10);
        assert_eq!(h_small.len(), 1);
        assert_eq!(h_small[0].health_status, "KEEP");
        assert!(h_small[0].frequency_ratio.is_none());
        assert!(!h_small[0].frequency_drift_flagged);
        assert!(h_small[0].advisory_only);

        // 2. `>= 15` sessions (`20` sessions):
        // - `S10` (`ref_dd = 3.0%`, `kill_line = 6.0%`): 4 consecutive `-11%` losses -> 1/6-slot DD `~ 7.1% >= 6.0%` -> `KILL_LINE_ALERT`
        // - `S8` (`ref_dd = 3.6%`, `kill_line = 7.2%`, `exp_freq = 1.3`): 1 loss `-24%` -> 1/6-slot DD `= 4.0% > 3.6%` (`55.6%` of kill-line, freq `1.0 / 1.3 = 0.77` normal) -> `WATCH`
        // - `S3` (`exp_freq = 1.4`): 6 winning trades in 20 sessions (`actual = 6.0`, `ratio = 4.28 > 2.0`) -> `FREQ_DRIFT`
        let owned: Vec<ForwardShadowEntryDto> = vec![
            mk(1, "S10", -11.0),
            mk(2, "S10", -11.0),
            mk(3, "S10", -11.0),
            mk(4, "S10", -11.0),
            mk(5, "S8", -24.0),
            mk(6, "S3", 5.0),
            mk(7, "S3", 4.0),
            mk(8, "S3", 6.0),
            mk(9, "S3", 3.5),
            mk(10, "S3", 4.5),
            mk(11, "S3", 5.5),
        ];
        let refs: Vec<&ForwardShadowEntryDto> = owned.iter().collect();
        let health = compute_strategy_health_rows(&refs, 20);
        assert_eq!(health.len(), 3);

        let s10 = health.iter().find(|r| r.strategy_id == "S10").unwrap();
        assert_eq!(s10.health_status, "KILL_LINE_ALERT");
        assert!(s10.distance_to_kill_line_pct >= 100.0);
        assert!(
            s10.advisory_note_vi
                .contains("cân nhắc hạ 1/2 quy mô hoặc rà soát trong Ablation")
        );
        assert!(s10.advisory_only);

        let s8 = health.iter().find(|r| r.strategy_id == "S8").unwrap();
        assert_eq!(s8.health_status, "WATCH");
        assert!(s8.distance_to_kill_line_pct > 50.0 && s8.distance_to_kill_line_pct < 100.0);

        let s3 = health.iter().find(|r| r.strategy_id == "S3").unwrap();
        assert_eq!(s3.health_status, "FREQ_DRIFT");
        assert!(s3.frequency_drift_flagged);
        assert!(s3.frequency_ratio.unwrap() > 2.0);
    }
}
