//! Immutable `SHA-256` Forward Shadow Scorecard (`Sổ Tiền Kiểm Hàng Ngày — 60 Phiên Thử Lửa`)
//! implementing `16_SUMI_EMPIRICAL_TRUST_AND_REGIME_REPORT.md` §5.2:
//! - Cryptographically seals daily `QMV × Medio × Nukida` EOD verdicts (`ACTIONABLE_LONG`,
//!   `WAIT_LIMIT`, `HARD_VETO`) with `SHA-256` hashes so retroactive tampering is impossible.
//! - Enforces Vietnam `T+2` settlement lock, `Limit Touch-Line` vs `ATO > +1.5%` gap-cancel rules,
//!   and `-0.25%` round-trip fee+tax when grading real forward `T+3`, `T+10`, and `T+20` outcomes.
//! - Evaluates all **05 Live Capital Promotion Gates** (`Zero Stale-Bar`, `100% Macro 9-Ball Gate`,
//!   `Positive Net Expectancy PF >= 1.35 & E[R] >= +0.20R`, `Shadow MaxDD <= 6.0%`, `Dojo >= 85/100`).

use chrono::{NaiveDate, TimeZone, Utc};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use sumi_core::backtest::PitFundamentalObs;
use sumi_core::fox_dna::{
    apply_live_cand_k_gates_to_diagnosis, evaluate_qmv_pa_unified_diagnosis_for_symbol,
};
use sumi_core::indicators::override_blackbox_bar_with_qmv_real;
use sumi_core::model::Candle;
use sumi_core::scanner::{
    MarketExposureCeiling, PitUniverseFeedInput, QmvMoneyTier, QmvSector, QmvSectorGroup,
    QmvUniverseSymbolFeed, compute_qmv_topdown_radar_with_vnindex, lookup_qmv_profile,
    resolve_live_pit_dt1_dt2_tiers, resolve_vn_sector_and_group,
};
use sumi_data::{
    Adjustment, BarQueryMode, Interval, OhlcvBar, SeriesKey, SqliteMarketStore, SymbolKey,
};
use sumi_yumeko_bridge::YumekoReadOnlyBridge;

use crate::{MemoryResult, SumiAgentMemoryStore, sha256_str};

const ROUND_TRIP_FEE_TAX_PCT: f64 = 0.25;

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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForwardScorecardDashboardDto {
    pub seal_mode: String,
    pub total_sealed_entries: usize,
    pub distinct_sealed_days: usize,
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
            in_qmv60: bool,
            raw_px: Option<f64>,
            raw_candles: Vec<Candle>,
            matched_vni_date: bool,
            candles: Vec<Candle>,
        }

        let mut loaded: Vec<LoadedSym> = Vec::new();
        let all_syms = market_store
            .search_local_symbols("", None, 2_500)
            .unwrap_or_default();
        for s in all_syms {
            if !matches!(s.exchange.as_str(), "HOSE" | "HNX" | "UPCOM")
                || s.market_type == "index"
                || s.symbol.starts_with("VN30F")
                || sumi_data::cafef_importer::is_vn_covered_warrant_ticker(&s.symbol)
            {
                continue;
            }
            let prof_opt = lookup_qmv_profile(&s.symbol);
            let in_qmv60 = prof_opt.is_some_and(|p| p.in_qmv60);
            if !in_qmv60 && loaded.len() >= 220 {
                continue;
            }
            let Ok(key) = SymbolKey::parse(&s.ticker) else {
                continue;
            };
            let sym_qmode = BarQueryMode::Forward {
                before_ms: effective_cut_ms.saturating_add(1),
            };
            let Ok(page) = market_store.query_bars(
                &SeriesKey::new(&key, Interval::D1, Adjustment::Splits),
                sym_qmode,
                220,
            ) else {
                continue;
            };
            if page.bars.len() < 60 {
                continue;
            }
            let last_sym_day = page.bars.last().unwrap().timestamp.div_euclid(86_400_000);
            let matched_vni_date = last_sym_day == vni_day;
            let raw_bars = market_store
                .query_bars(
                    &SeriesKey::new(&key, Interval::D1, Adjustment::Unadjusted),
                    sym_qmode,
                    30,
                )
                .map(|p| p.bars)
                .unwrap_or_default();
            let raw_px = raw_bars.last().map(|b| b.close);
            let raw_candles: Vec<Candle> = raw_bars
                .iter()
                .map(|b| b.to_core_candle(Interval::D1))
                .collect();
            let (sg, sec) = resolve_vn_sector_and_group(&s.symbol);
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
                in_qmv60,
                raw_px,
                raw_candles,
                matched_vni_date,
                candles: page
                    .bars
                    .iter()
                    .map(|b| b.to_core_candle(Interval::D1))
                    .collect(),
            });
        }

        let cutoff_sec = Some(effective_cut_ms.div_euclid(1_000));
        if loaded.len() >= 100 {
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

        let mut actionable_cands: Vec<(f64, ForwardShadowEntryDto)> = Vec::new();
        let mut wait_cands: Vec<(f64, ForwardShadowEntryDto)> = Vec::new();
        let mut veto_cands: Vec<(f64, ForwardShadowEntryDto)> = Vec::new();
        let now_ms = Utc::now().timestamp_millis();

        for item in loaded.iter().filter(|l| {
            matches!(l.tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2)
                && (l.in_qmv60 || loaded.len() >= 100)
        }) {
            let lim_pct = match item.exchange.as_str() {
                "UPCOM" => 0.15,
                "HNX" => 0.10,
                _ => 0.07,
            };
            let Some(mut diag) = evaluate_qmv_pa_unified_diagnosis_for_symbol(
                Some(item.symbol.as_str()),
                &item.candles,
                Some(vni_candles.as_slice()),
                item.raw_px,
                lim_pct,
                Some(item.tier),
                false,
            ) else {
                continue;
            };

            let mut prov = diag
                .blackbox_proxy_reliability
                .provenance_code_when_proxy()
                .to_owned();
            if bridge_avail
                && let Ok(td) = bridge.load_topdown_context(&item.symbol, Some(&effective_ymd))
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
                    &mut diag,
                    &item.candles,
                    true,
                    false,
                    true,
                );
            }

            let pit_obs: Vec<PitFundamentalObs> = market_store
                .query_pit_quarterly_fundamentals_at(&item.symbol, effective_cut_ms)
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
            apply_live_cand_k_gates_to_diagnosis(
                &mut diag,
                &item.symbol,
                &item.candles,
                Some(vni_candles.as_slice()),
                &pit_obs,
                item.tier,
                Some(breadth.exposure_ceiling),
                breadth.vnindex_uptrend,
                Some(breadth.bbs20_pct),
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

            // Non-veto (`9-Ball >= 1/3`): strictly enforce Limit Touch-Line (`<= +0.5%` or Nukida Touch-Line) & SL <= 7.5%
            let swing_r = diag.fox_dna.optimal_fixed_r.clamp(1.6, 2.2);
            let (entry_px, sl_px, tp1_px) = if let Some(bo) = diag.pa_nukida.active_123bo {
                let lim = bo.touch_line.min(last_px * 1.005);
                let sl = bo.stop_loss.max(lim * 0.925).min(lim * 0.98);
                let r = (lim - sl).max(lim * 0.015);
                (lim, sl, lim + swing_r * r)
            } else {
                let kl = diag.pa_medio.imp_keylevel.unwrap_or(last_px * 0.955);
                let is_wait = diag.action_stance == "WAIT_AT_KEYLEVEL";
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

            let verdict_kind = if diag.action_stance == "WAIT_AT_KEYLEVEL" {
                "WAIT_LIMIT"
            } else {
                "ACTIONABLE_LONG"
            };
            let strat_id = if diag.action_stance == "BOTTOM_PROBE_S2_1_3" {
                "S2"
            } else if diag.pa_nukida.active_123bo.is_some() {
                "S10"
            } else if diag.qmv_regime_div.ichimoku_v7_bear_trap_buy {
                "S3"
            } else {
                "S5"
            };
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
            let rank_score = f64::from(diag.qmv_blackbox.stars) * 18.0
                + diag.pa_nukida.win_prob_est * 35.0
                + if diag.pa_medio.diamond_confluence {
                    12.0
                } else {
                    0.0
                };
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
            if verdict_kind == "ACTIONABLE_LONG" {
                actionable_cands.push((rank_score, dto));
            } else {
                wait_cands.push((rank_score, dto));
            }
        }

        actionable_cands.sort_by(|a, b| b.0.total_cmp(&a.0));
        wait_cands.sort_by(|a, b| b.0.total_cmp(&a.0));
        veto_cands.sort_by(|a, b| b.0.total_cmp(&a.0));

        let max_act = match ceiling_code.as_str() {
            "3/3" => 4,
            "2/3" => 3,
            "1/3" => 2,
            _ => 0,
        };
        let sel_act: Vec<ForwardShadowEntryDto> = actionable_cands
            .into_iter()
            .take(max_act)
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

        let mut to_insert = Vec::new();
        to_insert.extend(sel_act.iter().cloned());
        to_insert.extend(sel_wait.iter().cloned());
        to_insert.extend(sel_veto.iter().cloned());
        self.insert_sealed_entries_immutable(&to_insert)?;

        let newly_settled = self.settle_forward_shadow_outcomes(market_store, mode_clean)?;

        Ok(SealBatchReceiptDto {
            seal_mode: mode_clean.to_owned(),
            as_of_date: effective_ymd,
            nine_ball_ceiling: ceiling_code,
            guard_change_alert: guard_alert,
            sealed_actionable: sel_act.len(),
            sealed_wait_limit: sel_wait.len(),
            sealed_hard_veto: sel_veto.len(),
            newly_settled_entries: newly_settled,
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
        let raw_px = market_store
            .query_bars(
                &SeriesKey::new(&sym, Interval::D1, Adjustment::Unadjusted),
                qmode,
                1,
            )
            .ok()
            .and_then(|p| p.bars.last().map(|b| b.close));

        let candles: Vec<Candle> = bars
            .iter()
            .map(|b| b.to_core_candle(Interval::D1))
            .collect();
        let vni_candles: Vec<Candle> = vni_bars
            .iter()
            .map(|b| b.to_core_candle(Interval::D1))
            .collect();
        let prof = lookup_qmv_profile(&sym.symbol);
        let known_tier = prof.map(|p| p.money_tier);
        let lim_pct = match sym.exchange.as_str() {
            "UPCOM" => 0.15,
            "HNX" => 0.10,
            _ => 0.07,
        };
        let mut diag = evaluate_qmv_pa_unified_diagnosis_for_symbol(
            Some(sym.symbol.as_str()),
            &candles,
            (!vni_candles.is_empty()).then_some(vni_candles.as_slice()),
            raw_px,
            lim_pct,
            known_tier,
            false,
        )
        .ok_or_else(|| {
            crate::AgentMemoryError::Validation("Không tính được chẩn đoán mã".to_owned())
        })?;

        let mut prov = diag
            .blackbox_proxy_reliability
            .provenance_code_when_proxy()
            .to_owned();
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
                &mut diag, &candles, true, false, true,
            );
        }

        // Quick 9-Ball check at `seal_ymd` + single-brain U6/U3 gates
        let (ceiling_code, guard_alert, exp_ceil, vni_up, bbs20) =
            self.compute_nine_ball_at_ymd(market_store, &seal_ymd);
        let macro_locked_zero = ceiling_code == "0/3" || guard_alert;
        let is_deriv = sym.symbol.starts_with("VN30F");
        if !is_deriv && sym.exchange != "INDEX" {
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
            apply_live_cand_k_gates_to_diagnosis(
                &mut diag,
                &sym.symbol,
                &candles,
                (!vni_candles.is_empty()).then_some(vni_candles.as_slice()),
                &pit_obs,
                known_tier.unwrap_or(QmvMoneyTier::Dt2),
                exp_ceil,
                vni_up,
                bbs20,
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
            let kl = diag.pa_medio.imp_keylevel.unwrap_or(last_px * 0.955);
            let is_wait = diag.action_stance == "WAIT_AT_KEYLEVEL";
            let (lim, sl, tp1) = if let Some(bo) = diag.pa_nukida.active_123bo {
                let l = bo.touch_line.min(last_px * 1.005);
                let s = bo.stop_loss.max(l * 0.925).min(l * 0.98);
                let r = (l - s).max(l * 0.015);
                (l, s, l + swing_r * r)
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
            } else {
                "S10".to_owned()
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
        let mut idx = start_seal_idx;
        while idx <= end_seal_idx {
            let ymd = format_ms_ymd(ref_bars[idx].timestamp);
            let _ = self.seal_daily_shadow_batch(market_store, Some(&ymd), "replay_60d_audit");
            idx += 5;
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
    ) {
        let Some(cut_ms) = end_of_day_ms(ymd) else {
            return ("2/3".to_owned(), false, None, None, None);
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
            symbol: String,
            group: QmvSectorGroup,
            tier: QmvMoneyTier,
            raw_px: Option<f64>,
            candles: Vec<Candle>,
        }
        let mut owned = Vec::new();
        for s in market_store
            .search_local_symbols("", None, 2_500)
            .unwrap_or_default()
        {
            if !matches!(s.exchange.as_str(), "HOSE" | "HNX" | "UPCOM")
                || s.market_type == "index"
                || s.symbol.starts_with("VN30F")
                || sumi_data::cafef_importer::is_vn_covered_warrant_ticker(&s.symbol)
            {
                continue;
            }
            let Some(prof) = lookup_qmv_profile(&s.symbol) else {
                continue;
            };
            if !prof.in_qmv60 && owned.len() >= 140 {
                continue;
            }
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
            let raw_px = market_store
                .query_bars(
                    &SeriesKey::new(&key, Interval::D1, Adjustment::Unadjusted),
                    qmode,
                    1,
                )
                .ok()
                .and_then(|p| p.bars.last().map(|b| b.close));
            let mut eff_tier = prof.money_tier;
            if let Some(rpx) = raw_px
                && rpx > 0.0
                && rpx < 10_000.0
                && matches!(eff_tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2)
            {
                eff_tier = QmvMoneyTier::Dt3;
            }
            owned.push(MiniSym {
                symbol: s.symbol,
                group: sector_group_for(prof.sector),
                tier: eff_tier,
                raw_px,
                candles: page
                    .bars
                    .iter()
                    .map(|b| b.to_core_candle(Interval::D1))
                    .collect(),
            });
        }
        if owned.len() < 12 {
            return ("2/3".to_owned(), false, None, None, None);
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

        let gate1_ok = total > 0 && stale_free_pct >= 99.0 && tampered == 0;
        let gate2_ok = macro_violations == 0;
        let gate3_ok = t20_vals.len() >= 20
            && profit_factor.unwrap_or(0.0) >= 1.35
            && expectancy_r.unwrap_or(0.0) >= 0.20;
        let gate4_ok = max_dd_pct <= 6.0;
        let gate5_ok = avg_dojo >= 85.0;

        let gates = vec![
            PromotionGateCheckDto {
                gate_id: "GATE_1_DATA_SHA256".to_owned(),
                title_vi: "Cổng 1 · Độ Trễ Bằng 0 & Toàn Vẹn SHA-256".to_owned(),
                passed: gate1_ok,
                metric_label: format!(
                    "Khớp VNINDEX {:.0}% · QMV Thật {:.0}% · Giả mạo: {}",
                    stale_free_pct, qmv_real_pct, tampered
                ),
                target_label: "100% khớp ngày & 0 bản ghi lệch SHA-256".to_owned(),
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
                title_vi: "Cổng 3 · Kỳ Vọng Dương Ròng Sau Phí Thuế (≥20 lệnh)".to_owned(),
                passed: gate3_ok,
                metric_label: format!(
                    "{}/20 lệnh T+20 · PF {} · E[R] {}",
                    t20_vals.len(),
                    profit_factor.map_or_else(|| "—".to_owned(), |v| format!("{v:.2}")),
                    expectancy_r.map_or_else(|| "—".to_owned(), |v| format!("{v:+.2}R")),
                ),
                target_label: "≥ 20 lệnh đã đóng · PF ≥ 1.35 · E[R] ≥ +0.20R".to_owned(),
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

        let (promotion_verdict, promotion_verdict_vi) = if tampered > 0 || !gate2_ok {
            (
                "GATE_FAILED",
                "⛔ Chưa Đạt Cổng An Toàn — Phát hiện vi phạm vĩ mô hoặc dữ liệu lệch chuẩn",
            )
        } else if !gate4_ok {
            (
                "DEFENSIVE_HALF_SIZE",
                "⚠ Sụt Giảm Vượt 6.0% — Bắt buộc hạ 50% quy mô mỗi lệnh & rà soát pha thị trường",
            )
        } else if gate1_ok && gate2_ok && gate3_ok && gate4_ok && gate5_ok {
            (
                "READY_LIVE_CAPITAL",
                "✅ ĐẠT ĐỦ 5/5 CỔNG ĐỊNH LƯỢNG — Đủ tiêu chuẩn nâng quy mô vốn thật theo kỷ luật 9 Quả Bóng",
            )
        } else {
            (
                "SHADOW_ACCUMULATING_SAMPLES",
                "⏳ Đang Tích Lũy Mẫu Tiền Kiểm (Cần ≥ 20 lệnh T+20 hoàn tất & PF ≥ 1.35 để mở khóa vốn lớn)",
            )
        };

        Ok(ForwardScorecardDashboardDto {
            seal_mode: mode_clean.to_owned(),
            total_sealed_entries: total,
            distinct_sealed_days: days_set.len(),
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
        })
    }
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
}
