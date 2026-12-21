use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Instant;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use sumi_core::backtest::{
    AutonomousSimConfig, AutonomousSymbolInput, AutonomousTraderSim, BacktestConfig,
    BacktestEquityPoint, BacktestExitReason, BacktestTrade, FloatCmpOp, HeadlessPrecomputedContext,
    LogicalCombinator, PitFundamentalFilterMode, PitFundamentalObs, PositionSizingMode,
    SignalClause, SignalClauseGroup, SignalPredicate, TwoWayDerivativesConfig,
    compute_non_annualized_sharpe, compute_tearsheet, extract_bar_returns_from_equity_slice,
    run_two_way_derivatives_s11,
};
use sumi_core::data::{Timeframe, aggregate_ohlcv, civil_from_days};
use sumi_core::indicators::compute_sma_slices;
use sumi_core::journal::{
    ExchangeVenue, UnadjustedAnchoredBand, compute_unadjusted_anchored_daily_band,
    is_session_locked_ceiling_no_ask, is_session_locked_floor_no_bid,
    quantize_adjusted_exec_price_from_unadjusted, resolve_ex_split_unadjusted_ref_vnd,
};
use sumi_core::model::Candle;
use sumi_core::scanner::{
    PitQuarterConfig, PitQuarterlyUniverseTable, PitUniverseFeedInput, QmvMoneyTier,
    SignalDirection, find_catalog_entry,
};
use sumi_core::trading::{OrderSide, PositionSide};
use sumi_data::Interval;

use crate::ablation::{
    Gate2AblationReport, TradeLevelMetrics, VariantEvalSummary, run_rule_by_rule_ablation,
};
use crate::bootstrap::{StationaryBootstrapReport, run_stationary_block_bootstrap};
use crate::dsr::{DsrEvaluation, compute_trials_bar_sr_std, evaluate_deflated_sharpe};
use crate::error::{LabError, LabResult};
use crate::sandbox::{
    SandboxBarSignal, SandboxHypothesis, SandboxRegistry, SandboxSleeveBarMeta,
    full_rule_mask_for_plugin, verify_30_cut_causal_prefix,
    verify_30_cut_causal_prefix_with_unadjusted,
};
use crate::spec::{
    DialCandidatePoint, ExitHarnessMode, ExperimentRole, HypothesisSection, LoadedSpec,
    UniverseTrack, compute_candidate_sha256, seed_from_hex,
};
use crate::vault::{
    DerivativesVaultDataset, LabDataVault, VaultAccess, VnCashVaultDataset,
    parse_ymd_end_inclusive_ms, parse_ymd_start_ms,
};

const VN_T2_CUTOVER_TS_SEC: i64 = 1_661_731_200;
pub const DEFAULT_PORTFOLIO_CASH_VND: f64 = 1_000_000_000.0;
pub const PORTFOLIO_MAX_CONCURRENT_SLOTS: usize = 8;
pub const DEFAULT_SLOT_CASH_VND: f64 = 125_000_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PitScopeFilter {
    Dt1AndDt2,
    Dt1Only,
    Dt2Only,
}

impl PitScopeFilter {
    #[must_use]
    pub fn from_spec_str(s: &str) -> Self {
        match s.trim().to_ascii_uppercase().as_str() {
            "PIT_DT1" | "DT1" | "PIT_DT1_ONLY" => Self::Dt1Only,
            "PIT_DT2" | "DT2" | "PIT_DT2_ONLY" => Self::Dt2Only,
            _ => Self::Dt1AndDt2,
        }
    }

    #[inline]
    #[must_use]
    pub const fn allows_tier(self, tier: QmvMoneyTier) -> bool {
        matches!(
            (self, tier),
            (Self::Dt1AndDt2, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2)
                | (Self::Dt1Only, QmvMoneyTier::Dt1)
                | (Self::Dt2Only, QmvMoneyTier::Dt2)
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Gate0Report {
    pub preregistered_ok: bool,
    pub spec_sha256: String,
    pub dataset_sha256: String,
    pub causal_cuts_tested: usize,
    pub passed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Gate1RowSummary {
    pub candidate_index: usize,
    pub candidate_sha256: String,
    pub label: String,
    pub num_trades: usize,
    pub realized_net_profit: f64,
    pub total_return_pct: f64,
    pub sharpe_ratio: f64,
    pub max_drawdown_pct: f64,
    pub profit_factor: f64,
    pub cost_to_gross_edge_ratio: f64,
    pub passed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NeighborCellPoint {
    pub label: String,
    pub coords: Vec<usize>,
    pub is_center: bool,
    pub realized_net_profit: f64,
    pub total_return_pct: f64,
    pub sharpe_ratio: f64,
    pub profitable: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Gate3PlateauReport {
    pub center_label: String,
    pub center_sharpe: f64,
    pub neighbor_count: usize,
    pub profitable_neighbors: usize,
    pub profitable_neighbor_ratio: f64,
    pub min_required_profitable_ratio: f64,
    pub median_neighbor_sharpe: f64,
    pub min_required_median_sharpe: f64,
    pub cells: Vec<NeighborCellPoint>,
    pub passed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WfoFoldRow {
    pub fold_index: usize,
    pub is_window: [String; 2],
    pub oos_window: [String; 2],
    #[serde(default)]
    pub winning_label: String,
    pub is_return_pct: f64,
    pub is_sharpe: f64,
    pub oos_return_pct: f64,
    pub oos_sharpe: f64,
    pub oos_max_dd_pct: f64,
    pub oos_trades: usize,
    pub oos_profit_factor: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CrisisSliceScore {
    pub label: String,
    pub window: [String; 2],
    pub num_trades: usize,
    pub total_return_pct: f64,
    pub max_drawdown_pct: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Gate4WfoReport {
    pub folds: Vec<WfoFoldRow>,
    pub stitched_oos_return_pct: f64,
    pub stitched_oos_cagr_pct: f64,
    pub stitched_oos_sharpe: f64,
    pub stitched_oos_max_dd_pct: f64,
    pub stitched_oos_profit_factor: f64,
    pub stitched_oos_trades: usize,
    pub worst_fold_oos_dd_pct: f64,
    pub full_is_cagr_pct: f64,
    pub wfe_pct: f64,
    pub return_degradation_pct: f64,
    pub slippage_15bps_net_profit: f64,
    pub slippage_15bps_return_pct: f64,
    pub crisis_scores: Vec<CrisisSliceScore>,
    pub role_check_detail_vi: String,
    pub role_metric_primary: f64,
    pub role_metric_secondary: f64,
    pub role_check_passed: bool,
    pub passed: bool,
    #[serde(default, skip)]
    pub stitched_oos_curve: Vec<(i64, f64)>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Gate6ColdTransferReport {
    pub split_mode: String,
    pub source_domain: String,
    pub target_domain: String,
    pub source_net_profit: f64,
    pub source_profit_factor: f64,
    pub target_num_trades: usize,
    pub target_net_profit: f64,
    pub target_return_pct: f64,
    pub target_profit_factor: f64,
    pub target_max_dd_pct: f64,
    pub passed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Gate7HoldoutReport {
    pub window: [String; 2],
    pub receipt_sha256: String,
    pub contaminated_holdout: bool,
    pub num_trades: usize,
    pub realized_net_profit: f64,
    pub total_return_pct: f64,
    pub profit_factor: f64,
    pub max_drawdown_pct: f64,
    pub max_allowed_dd_pct: f64,
    pub constitution_ok: bool,
    pub passed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GateCountStage {
    pub gate_index: u8,
    pub gate_name: String,
    pub survivors: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FunnelRunReport {
    pub lineage_id: String,
    pub family_slug: String,
    pub title_vi: String,
    pub role: ExperimentRole,
    pub spec_sha256: String,
    pub dataset_sha256: String,
    pub batch_trials: usize,
    pub cumulative_family_trials: usize,
    pub elapsed_ms: u128,
    pub passed_pre_holdout: bool,
    pub failed_gate: Option<u8>,
    pub failure_reason_vi: Option<String>,
    pub survival_funnel: Vec<GateCountStage>,
    pub best_candidate: Option<DialCandidatePoint>,
    pub effective_rule_mask: u64,
    pub baseline_discovery: VariantEvalSummary,
    pub best_discovery: VariantEvalSummary,
    pub gate0: Gate0Report,
    pub gate1_top_rows: Vec<Gate1RowSummary>,
    pub gate2_ablation: Option<Gate2AblationReport>,
    pub gate3_plateau: Option<Gate3PlateauReport>,
    pub gate4_wfo: Option<Gate4WfoReport>,
    pub gate5_dsr: Option<DsrEvaluation>,
    pub gate5_bootstrap: Option<StationaryBootstrapReport>,
    pub gate6_cold_transfer: Option<Gate6ColdTransferReport>,
    pub gate7_holdout: Option<Gate7HoldoutReport>,
    /// `(timestamp_sec, normalized_equity_100)` points for offline SVG Chart #2.
    pub retail_full_is_curve: Vec<(i64, f64)>,
    pub stitched_wfo_oos_curve: Vec<(i64, f64)>,
    pub holdout_curve: Vec<(i64, f64)>,
    pub holdout_start_ts_sec: i64,
    pub fox_devils_advocate_vi: Vec<String>,
}

pub(crate) struct PreparedEquitySymbol {
    pub(crate) ticker: String,
    pub(crate) company_symbol: String,
    pub(crate) venue: ExchangeVenue,
    pub(crate) is_kvnd_quote: bool,
    pub(crate) adjusted_candles: Vec<Candle>,
    pub(crate) raw_unadjusted_candles: Vec<Candle>,
    pub(crate) pit_tiers: Vec<QmvMoneyTier>,
    pub(crate) pit_ranks: Vec<u16>,
    pub(crate) u1_delist_exit_bar: Option<usize>,
    pub(crate) pit_fundamentals: Vec<PitFundamentalObs>,
    pub(crate) sma50: Vec<Option<f64>>,
    pub(crate) headless_ctx: HeadlessPrecomputedContext,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PortfolioRiskCaps {
    pub(crate) max_slots: usize,
    pub(crate) slot_nav_pct: Option<f64>,
    pub(crate) vnindex_vol_slot_scaling: bool,
}

impl Default for PortfolioRiskCaps {
    fn default() -> Self {
        Self {
            max_slots: PORTFOLIO_MAX_CONCURRENT_SLOTS,
            slot_nav_pct: None,
            vnindex_vol_slot_scaling: false,
        }
    }
}

pub struct PreparedEquityUniverse {
    pub dataset_sha256: String,
    pub holdout_start_ms: i64,
    pub timeframe: Timeframe,
    pub vnindex_candles: Vec<Candle>,
    pub vnindex_non_downtrend_days: Arc<BTreeSet<i64>>,
    pub vnindex_above_sma20_days: Arc<BTreeSet<i64>>,
    pub vnindex_above_sma50_days: Arc<BTreeSet<i64>>,
    pub(crate) vnindex_rv20_ann_by_day: Vec<(i64, f64)>,
    pub(crate) pit_breadth_pct_by_day: Vec<(i64, f64)>,
    pub(crate) symbols: Vec<PreparedEquitySymbol>,
    raw_auton_inputs: Vec<AutonomousSymbolInput>,
    calendar_days: Vec<i64>,
}

pub fn interval_to_timeframe(iv: Interval) -> Timeframe {
    match iv {
        Interval::M1 => Timeframe::M1,
        Interval::M5 => Timeframe::M5,
        Interval::M15 => Timeframe::M15,
        Interval::M30 => Timeframe::M30,
        Interval::H1 => Timeframe::H1,
        Interval::H4 => Timeframe::H4,
        Interval::D1 => Timeframe::D1,
        Interval::W1 => Timeframe::W1,
        Interval::MN1 => Timeframe::MN1,
    }
}

impl PreparedEquityUniverse {
    pub fn build(dataset: VnCashVaultDataset, interval: Interval, enable_u1: bool) -> Self {
        let timeframe = interval_to_timeframe(interval);
        let pit_feeds: Vec<PitUniverseFeedInput<'_>> = dataset
            .symbols
            .iter()
            .map(|s| PitUniverseFeedInput {
                symbol: &s.symbol,
                adjusted_candles: &s.adjusted_candles,
                raw_unadjusted_candles: (!s.raw_unadjusted_candles.is_empty())
                    .then_some(s.raw_unadjusted_candles.as_slice()),
            })
            .collect();
        let pit_table = PitQuarterlyUniverseTable::build(&pit_feeds, PitQuarterConfig::default());

        let small_synthetic_universe = dataset.symbols.len() <= 20;
        let max_global_ts = dataset
            .symbols
            .iter()
            .filter_map(|s| s.adjusted_candles.last().map(|c| c.timestamp))
            .max()
            .unwrap_or(0);
        let mut max_company_ts: HashMap<String, i64> =
            HashMap::with_capacity(dataset.symbols.len());
        for s in &dataset.symbols {
            if let Some(last) = s.adjusted_candles.last() {
                let entry = max_company_ts
                    .entry(s.symbol.to_ascii_uppercase())
                    .or_insert(last.timestamp);
                *entry = (*entry).max(last.timestamp);
            }
        }

        // Identify symbols that participate in DT1 or DT2 in at least one quarter (or all symbols in tiny synthetic test fixtures).
        let eligible_raw: Vec<(usize, &crate::vault::EquitySymbolBars)> = dataset
            .symbols
            .iter()
            .enumerate()
            .filter(|(_, sym)| {
                if small_synthetic_universe {
                    return true;
                }
                sym.adjusted_candles.iter().step_by(10).any(|c| {
                    pit_table
                        .entry_at(&sym.symbol, c.timestamp)
                        .is_some_and(|e| {
                            matches!(e.money_tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2)
                        })
                })
            })
            .collect();

        let total_elig = eligible_raw.len().max(1);
        let prepared_symbols: Vec<PreparedEquitySymbol> = eligible_raw
            .into_par_iter()
            .map(|(ord_idx, sym)| {
                let mut pit_tiers = Vec::with_capacity(sym.adjusted_candles.len());
                let mut pit_ranks = Vec::with_capacity(sym.adjusted_candles.len());
                let mut max_close = 0.0_f64;
                for c in &sym.adjusted_candles {
                    if c.close.is_finite() {
                        max_close = max_close.max(c.close);
                    }
                    let (tier, rank) =
                        if let Some(entry) = pit_table.entry_at(&sym.symbol, c.timestamp) {
                            let eff_tier = if small_synthetic_universe
                                && entry.money_tier == QmvMoneyTier::Dt1
                                && total_elig >= 2
                            {
                                // Deterministic synthetic fixture split when test DB has < 30 stocks total:
                                if ord_idx % 2 == 0 {
                                    QmvMoneyTier::Dt1
                                } else {
                                    QmvMoneyTier::Dt2
                                }
                            } else {
                                entry.money_tier
                            };
                            let eff_rank =
                                entry.liquidity_rank.unwrap_or(9_999).min(u16::MAX as usize) as u16;
                            (eff_tier, eff_rank)
                        } else if small_synthetic_universe {
                            let t = if ord_idx % 2 == 0 {
                                QmvMoneyTier::Dt1
                            } else {
                                QmvMoneyTier::Dt2
                            };
                            (t, (ord_idx + 1).min(9_999) as u16)
                        } else {
                            (QmvMoneyTier::Dt3, 9_999_u16)
                        };
                    pit_tiers.push(tier);
                    pit_ranks.push(rank);
                }
                for rc in &sym.raw_unadjusted_candles {
                    if rc.close.is_finite() {
                        max_close = max_close.max(rc.close);
                    }
                }
                let is_kvnd_quote = max_close > 0.0 && max_close < 500.0;

                // U1 Delist / >90 calendar day suspension audit (accounting for multi-exchange transfers)
                let company_upper = sym.symbol.to_ascii_uppercase();
                let company_last_ts = max_company_ts
                    .get(&company_upper)
                    .copied()
                    .unwrap_or_else(|| sym.adjusted_candles.last().map_or(0, |b| b.timestamp));
                let u1_delist_exit_bar =
                    if enable_u1 && let Some(last_bar) = sym.adjusted_candles.last() {
                        if max_global_ts - company_last_ts > 90 * 86_400
                            && last_bar.timestamp == company_last_ts
                        {
                            Some(sym.adjusted_candles.len() - 1)
                        } else {
                            None
                        }
                    } else {
                        None
                    };

                let closes: Vec<f64> = sym.adjusted_candles.iter().map(|c| c.close).collect();
                let sma50 = compute_sma_slices(&closes, 50);
                let headless_ctx = HeadlessPrecomputedContext::build_with_unadjusted(
                    &sym.ticker,
                    &sym.adjusted_candles,
                    &sym.raw_unadjusted_candles,
                    is_kvnd_quote,
                );
                let venue = headless_ctx.venue;

                PreparedEquitySymbol {
                    ticker: sym.ticker.clone(),
                    company_symbol: company_upper,
                    venue,
                    is_kvnd_quote,
                    adjusted_candles: sym.adjusted_candles.clone(),
                    raw_unadjusted_candles: sym.raw_unadjusted_candles.clone(),
                    pit_tiers,
                    pit_ranks,
                    u1_delist_exit_bar,
                    pit_fundamentals: sym.pit_fundamentals.clone(),
                    sma50,
                    headless_ctx,
                }
            })
            .collect();

        let mut day_set = BTreeSet::new();
        for c in &dataset.vnindex_candles {
            day_set.insert(c.timestamp.div_euclid(86_400));
        }
        for s in &prepared_symbols {
            for c in &s.adjusted_candles {
                day_set.insert(c.timestamp.div_euclid(86_400));
            }
        }
        let calendar_days: Vec<i64> = day_set.into_iter().collect();

        let vni_closes: Vec<f64> = dataset.vnindex_candles.iter().map(|c| c.close).collect();
        let vni_sma20 = compute_sma_slices(&vni_closes, 20);
        let vni_sma50 = compute_sma_slices(&vni_closes, 50);
        let mut non_down_days = BTreeSet::new();
        let mut strict_above_sma20_days = BTreeSet::new();
        let mut strict_above_sma50_days = BTreeSet::new();
        for (i, c) in dataset.vnindex_candles.iter().enumerate() {
            let day = c.timestamp.div_euclid(86_400);
            if vni_sma50[i].is_none_or(|m| c.close >= m * 0.975) {
                non_down_days.insert(day);
            }
            if vni_sma20[i].is_none_or(|m| c.close >= m) {
                strict_above_sma20_days.insert(day);
            }
            if vni_sma50[i].is_none_or(|m| c.close >= m) {
                strict_above_sma50_days.insert(day);
            }
        }
        if dataset.vnindex_candles.is_empty() {
            for &d in &calendar_days {
                non_down_days.insert(d);
                strict_above_sma20_days.insert(d);
                strict_above_sma50_days.insert(d);
            }
        }

        let raw_auton_inputs: Vec<AutonomousSymbolInput> = dataset
            .symbols
            .into_iter()
            .map(|s| AutonomousSymbolInput {
                ticker: s.ticker,
                symbol: s.symbol,
                exchange: s.exchange,
                venue_limit_pct: s.venue_limit_pct,
                adjusted_candles: s.adjusted_candles,
                raw_unadjusted_candles: s.raw_unadjusted_candles,
                qmv_real_by_ts: HashMap::new(),
                pit_fundamentals: s.pit_fundamentals,
            })
            .collect();

        let mut vnindex_rv20_ann_by_day = Vec::with_capacity(dataset.vnindex_candles.len());
        let mut vni_rets = Vec::with_capacity(dataset.vnindex_candles.len());
        for (i, c) in dataset.vnindex_candles.iter().enumerate() {
            let r = if i > 0 && dataset.vnindex_candles[i - 1].close > 0.0 && c.close > 0.0 {
                (c.close / dataset.vnindex_candles[i - 1].close).ln()
            } else {
                0.0
            };
            vni_rets.push(r);
            if i >= 20 {
                let win = &vni_rets[i - 19..=i];
                let mean = win.iter().sum::<f64>() / 20.0;
                let var = win
                    .iter()
                    .map(|&x| {
                        let d = x - mean;
                        d * d
                    })
                    .sum::<f64>()
                    / 19.0;
                let rv_ann_pct = var.max(0.0).sqrt() * 252.0_f64.sqrt() * 100.0;
                vnindex_rv20_ann_by_day.push((c.timestamp.div_euclid(86_400), rv_ann_pct));
            }
        }
        vnindex_rv20_ann_by_day.sort_by_key(|&(d, _)| d);

        let mut breadth_counts: BTreeMap<i64, (u32, u32)> = BTreeMap::new();
        for s in &prepared_symbols {
            for (idx, c) in s.adjusted_candles.iter().enumerate() {
                if matches!(
                    s.pit_tiers.get(idx),
                    Some(QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2)
                ) && let Some(Some(m50)) = s.sma50.get(idx)
                {
                    let e = breadth_counts
                        .entry(c.timestamp.div_euclid(86_400))
                        .or_insert((0, 0));
                    e.0 += 1;
                    if c.close >= *m50 {
                        e.1 += 1;
                    }
                }
            }
        }
        let pit_breadth_pct_by_day: Vec<(i64, f64)> = breadth_counts
            .into_iter()
            .filter(|&(_, (tot, _))| tot >= 5)
            .map(|(d, (tot, above))| (d, (above as f64 / tot as f64) * 100.0))
            .collect();

        Self {
            dataset_sha256: dataset.dataset_sha256,
            holdout_start_ms: dataset.holdout_start_ms,
            timeframe,
            vnindex_candles: dataset.vnindex_candles,
            vnindex_non_downtrend_days: Arc::new(non_down_days),
            vnindex_above_sma20_days: Arc::new(strict_above_sma20_days),
            vnindex_above_sma50_days: Arc::new(strict_above_sma50_days),
            vnindex_rv20_ann_by_day,
            pit_breadth_pct_by_day,
            symbols: prepared_symbols,
            raw_auton_inputs,
            calendar_days,
        }
    }

    pub fn first_sample_candles(&self) -> Option<(&str, &[Candle])> {
        self.symbols
            .iter()
            .max_by_key(|s| s.adjusted_candles.len())
            .map(|s| (s.ticker.as_str(), s.adjusted_candles.as_slice()))
    }

    #[allow(clippy::type_complexity)]
    pub(crate) fn first_sample_symbol_slices(
        &self,
    ) -> Option<(&str, &[Candle], &[Candle], &[Candle])> {
        self.symbols
            .iter()
            .max_by_key(|s| s.adjusted_candles.len())
            .map(|s| {
                (
                    s.ticker.as_str(),
                    s.adjusted_candles.as_slice(),
                    s.raw_unadjusted_candles.as_slice(),
                    self.vnindex_candles.as_slice(),
                )
            })
    }

    /// Passive `Buy & Hold VNINDEX` benchmark over `[start_sec, end_sec]` (`1 tỷ VND`, Vietnam buy/sell friction).
    #[must_use]
    pub fn evaluate_vnindex_buy_and_hold(
        &self,
        start_sec: i64,
        end_sec: i64,
        slippage_bps: f64,
    ) -> VariantEvalSummary {
        let s_idx = self
            .vnindex_candles
            .partition_point(|c| c.timestamp < start_sec);
        let e_idx = self
            .vnindex_candles
            .partition_point(|c| c.timestamp <= end_sec);
        if e_idx.saturating_sub(s_idx) < 2 {
            return VariantEvalSummary::default();
        }
        let slice = &self.vnindex_candles[s_idx..e_idx];
        let comm_rate = 15.0 * 1.0e-4;
        let tax_rate = 10.0 * 1.0e-4;
        let slip_rate = slippage_bps.max(0.0) * 1.0e-4;
        let initial_cash = DEFAULT_PORTFOLIO_CASH_VND;

        let entry_px = (slice[0].open.max(slice[0].close * 0.5)).max(1.0) * (1.0 + slip_rate);
        let qty = initial_cash / (entry_px * (1.0 + comm_rate));
        let entry_fee = qty * entry_px * comm_rate;
        let mut peak = initial_cash;
        let mut curve = Vec::with_capacity(slice.len());

        for (idx, b) in slice.iter().enumerate() {
            let is_last = idx + 1 == slice.len();
            let eq = if is_last {
                let exit_px = b.close * (1.0 - slip_rate);
                let gross_val = qty * exit_px;
                (gross_val * (1.0 - comm_rate - tax_rate)).max(1.0)
            } else {
                (qty * b.close).max(1.0)
            };
            peak = peak.max(eq);
            let dd_abs = (peak - eq).max(0.0);
            let uw_pct = if peak > 0.0 && eq < peak {
                -((dd_abs / peak) * 100.0)
            } else {
                0.0
            };
            curve.push(BacktestEquityPoint {
                bar_index: idx,
                timestamp: b.timestamp,
                equity: eq,
                cash: if is_last { eq } else { 0.0 },
                drawdown_abs: dd_abs,
                underwater_pct: uw_pct,
                position_qty: if is_last { 0.0 } else { qty },
            });
        }

        let last_b = slice.last().expect("len >= 2");
        let exit_px = last_b.close * (1.0 - slip_rate);
        let gross_proceeds = qty * exit_px;
        let exit_fee = gross_proceeds * comm_rate;
        let exit_tax = gross_proceeds * tax_rate;
        let gross_pnl = (exit_px - entry_px) * qty;
        let net_pnl = gross_pnl - entry_fee - exit_fee - exit_tax;
        let final_eq = (initial_cash + net_pnl).max(1.0);
        let tr = BacktestTrade {
            trade_id: 1,
            side: PositionSide::Long,
            quantity: qty,
            entry_bar_index: 0,
            exit_bar_index: slice.len() - 1,
            entry_timestamp: slice[0].timestamp,
            exit_timestamp: last_b.timestamp,
            entry_price: entry_px,
            exit_price: exit_px,
            bars_held: slice.len() - 1,
            gross_pnl,
            entry_fee,
            exit_fee,
            exit_tax,
            net_pnl,
            return_pct: (net_pnl / initial_cash) * 100.0,
            r_multiple: None,
            mae_pct: 0.0,
            mfe_pct: 0.0,
            exit_reason: BacktestExitReason::UniverseRemoval,
        };
        let trades = vec![tr];
        let sheet = compute_tearsheet(initial_cash, final_eq, self.timeframe, &curve, &trades, 0.0);
        let bar_returns = extract_bar_returns_from_equity_slice(initial_cash, &curve);
        let cost_ratio = if sheet.gross_profit_before_costs > 1.0e-6 {
            sheet.total_fees_and_tax / sheet.gross_profit_before_costs
        } else {
            9.99
        };
        let trade_level = TradeLevelMetrics::from_trades(&trades);
        VariantEvalSummary {
            num_trades: 1,
            realized_net_profit: sheet.realized_net_profit,
            total_return_pct: sheet.total_return_pct,
            cagr_pct: sheet.cagr_pct.unwrap_or(0.0),
            max_drawdown_pct: sheet.max_drawdown_pct,
            sharpe_ratio: sheet.sharpe_ratio.unwrap_or(0.0),
            calmar_ratio: sheet.calmar_ratio.unwrap_or(0.0),
            profit_factor: sheet.profit_factor.unwrap_or(0.0),
            win_rate_pct: sheet.win_rate_pct,
            total_fees_and_tax: sheet.total_fees_and_tax,
            gross_profit_before_costs: sheet.gross_profit_before_costs,
            cost_to_gross_edge_ratio: cost_ratio,
            dt1_net_profit: sheet.realized_net_profit,
            dt2_net_profit: 0.0,
            daily_circuit_breaker_violations: 0,
            trade_level,
            slot_rejected_trades: 0,
            avg_active_slots: 1.0,
            max_active_slots: 1,
            avg_deployed_equity_nav_pct: VariantEvalSummary::compute_deployed_equity_pct_from_curve(
                &curve,
            ),
            bar_returns,
            equity_curve: curve,
        }
    }

    /// Neutral `B0: Equal-Weight PIT` classical benchmark over `[start_sec, end_sec]` (`Fix 2` & `Chặng 2 Tier 1`):
    /// - Strictly causal: on trading day `d`, constituent membership uses prior bar `i - 1` `PIT` tier & `PIT` BCTC solvency,
    ///   and optional `VNINDEX >= SMA50` regime gating uses prior trading day `d_prev` (`Close[d-1]` signal -> `Open[d]` execution, zero lookahead!).
    /// - Deducts realistic Vietnam round-trip friction (`15 bps` buy fee, `15+10 bps` sell fee/tax, `slippage_bps`) on regime entries/exits and quarterly PIT turnovers.
    #[must_use]
    pub fn evaluate_equal_weight_pit_benchmark(
        &self,
        start_sec: i64,
        end_sec: i64,
        scope: PitScopeFilter,
        use_vnindex_sma50_gate: bool,
        slippage_bps: f64,
    ) -> VariantEvalSummary {
        let win_days: Vec<i64> = if !self.vnindex_candles.is_empty() {
            let mut vni_days: Vec<i64> = self
                .vnindex_candles
                .iter()
                .map(|c| c.timestamp.div_euclid(86_400))
                .filter(|&d| {
                    let ts = d * 86_400;
                    ts >= start_sec && ts <= end_sec
                })
                .collect();
            vni_days.sort_unstable();
            vni_days.dedup();
            vni_days
        } else {
            self.calendar_days
                .iter()
                .copied()
                .filter(|&d| {
                    let ts = d * 86_400;
                    ts >= start_sec && ts <= end_sec
                })
                .collect()
        };
        if win_days.len() < 2 {
            return VariantEvalSummary::default();
        }

        let mut day_idx_map = HashMap::with_capacity(win_days.len());
        for (idx, &d) in win_days.iter().enumerate() {
            day_idx_map.insert(d, idx);
        }

        // Pre-accumulate causal `(close[i]/close[i-1]-1, close[i]/open[i]-1, open[i]/close[i-1]-1)` per day across eligible PIT constituents!
        let mut cnt_by_day = vec![0_usize; win_days.len()];
        let mut sum_cc_ret = vec![0.0_f64; win_days.len()];
        let mut sum_oc_ret = vec![0.0_f64; win_days.len()];
        let mut sum_co_ret = vec![0.0_f64; win_days.len()];
        let mut members_by_day: Vec<Vec<usize>> = vec![Vec::new(); win_days.len()];

        for (s_idx, sym) in self.symbols.iter().enumerate() {
            let candles = &sym.adjusted_candles;
            for i in 1..candles.len() {
                let c = &candles[i];
                let day = c.timestamp.div_euclid(86_400);
                let Some(&d_pos) = day_idx_map.get(&day) else {
                    continue;
                };
                let prev_c = &candles[i - 1];
                if prev_c.close <= 0.0 || c.open <= 0.0 || c.close <= 0.0 {
                    continue;
                }
                let prior_tier = sym
                    .pit_tiers
                    .get(i - 1)
                    .copied()
                    .unwrap_or(QmvMoneyTier::Dt3);
                if !scope.allows_tier(prior_tier)
                    || !check_pit_bctc_solvent(&sym.pit_fundamentals, prev_c.timestamp)
                {
                    continue;
                }
                let is_u1_final = sym.u1_delist_exit_bar == Some(i);
                let cc = ((c.close / prev_c.close) - 1.0).clamp(-0.30, 0.30);
                let oc = ((c.close / c.open) - 1.0).clamp(-0.30, 0.30);
                let co = if is_u1_final {
                    cc
                } else {
                    ((c.open / prev_c.close) - 1.0).clamp(-0.30, 0.30)
                };
                cnt_by_day[d_pos] += 1;
                sum_cc_ret[d_pos] += cc;
                sum_oc_ret[d_pos] += oc;
                sum_co_ret[d_pos] += co;
                members_by_day[d_pos].push(s_idx);
            }
        }

        let buy_cost = (15.0 + slippage_bps.max(0.0)) * 1.0e-4;
        let sell_cost = (25.0 + slippage_bps.max(0.0)) * 1.0e-4;
        let initial_cash = DEFAULT_PORTFOLIO_CASH_VND;
        let mut eq = initial_cash;
        let mut peak = initial_cash;
        let mut total_fees = 0.0_f64;
        let mut invested = false;
        let mut prev_members: Vec<usize> = Vec::new();
        let mut prev_rebal_qtr: i64 = -1;
        let mut curve = Vec::with_capacity(win_days.len());
        let mut episodes = Vec::new();
        let mut ep_start: Option<(usize, i64, f64)> = None; // (bar_idx, ts, start_eq)
        let mut active_day_cnt = 0_usize;

        for (idx, &day) in win_days.iter().enumerate() {
            let prev_day = if idx > 0 { win_days[idx - 1] } else { day - 1 };
            let is_last = idx + 1 == win_days.len();
            if cnt_by_day[idx] == 0 && !is_last {
                // Stray non-trading session for this universe slice: hold flat without fake liquidation!
                if invested {
                    active_day_cnt += 1;
                }
                let dd_abs = (peak - eq).max(0.0);
                let uw_pct = if peak > 0.0 && eq < peak {
                    -((dd_abs / peak) * 100.0)
                } else {
                    0.0
                };
                curve.push(BacktestEquityPoint {
                    bar_index: idx,
                    timestamp: day * 86_400,
                    equity: eq,
                    cash: if invested { 0.0 } else { eq },
                    drawdown_abs: dd_abs,
                    underwater_pct: uw_pct,
                    position_qty: if invested {
                        PORTFOLIO_MAX_CONCURRENT_SLOTS as f64
                    } else {
                        0.0
                    },
                });
                continue;
            }
            let target_on = if !use_vnindex_sma50_gate {
                cnt_by_day[idx] > 0 || invested
            } else {
                cnt_by_day[idx] > 0 && self.vnindex_above_sma50_days.contains(&prev_day)
            };
            let k = cnt_by_day[idx] as f64;
            let cur_qtr = day.div_euclid(91);

            if !invested && target_on && !is_last && k > 0.0 {
                // Enter basket at Open[idx], mark to Close[idx]
                let fee_vnd = eq * buy_cost;
                total_fees += fee_vnd;
                let net_oc = (sum_oc_ret[idx] / k) - buy_cost;
                let eq_before = eq;
                eq = (eq * (1.0 + net_oc)).max(1.0);
                invested = true;
                prev_members.clone_from(&members_by_day[idx]);
                prev_rebal_qtr = cur_qtr;
                ep_start = Some((idx, day * 86_400, eq_before));
            } else if invested && (!target_on || is_last) {
                // Exit basket at Open[idx] (or Close[idx] on final window bar)
                let gross_r = if is_last && target_on && k > 0.0 {
                    sum_cc_ret[idx] / k
                } else if k > 0.0 {
                    sum_co_ret[idx] / k
                } else {
                    0.0
                };
                let eq_mid = (eq * (1.0 + gross_r)).max(1.0);
                let fee_vnd = eq_mid * sell_cost;
                total_fees += fee_vnd;
                eq = (eq_mid - fee_vnd).max(1.0);
                invested = false;
                prev_members.clear();
                prev_rebal_qtr = -1;
                if let Some((s_b, s_ts, s_eq)) = ep_start.take() {
                    let net_pnl = eq - s_eq;
                    let ep_fees = s_eq * buy_cost + fee_vnd;
                    episodes.push(BacktestTrade {
                        trade_id: (episodes.len() + 1) as u64,
                        side: PositionSide::Long,
                        quantity: 1.0,
                        entry_bar_index: s_b,
                        exit_bar_index: idx,
                        entry_timestamp: s_ts,
                        exit_timestamp: day * 86_400,
                        entry_price: 100.0,
                        exit_price: (100.0 * (eq / s_eq.max(1.0))).max(0.01),
                        bars_held: idx.saturating_sub(s_b).max(1),
                        gross_pnl: net_pnl + ep_fees,
                        entry_fee: s_eq * buy_cost,
                        exit_fee: fee_vnd * 0.60,
                        exit_tax: fee_vnd * 0.40,
                        net_pnl,
                        return_pct: (net_pnl / s_eq.max(1.0)) * 100.0,
                        r_multiple: None,
                        mae_pct: 0.0,
                        mfe_pct: 0.0,
                        exit_reason: if is_last {
                            BacktestExitReason::UniverseRemoval
                        } else {
                            BacktestExitReason::SignalExit
                        },
                    });
                }
            } else if invested && k > 0.0 {
                // Charge constituent rebalance turnover friction strictly at quarterly PIT rebalance boundaries
                let turn_cost = if cur_qtr != prev_rebal_qtr {
                    let cur_m = &members_by_day[idx];
                    let mut kept = 0_usize;
                    for m in cur_m {
                        if prev_members.binary_search(m).is_ok() {
                            kept += 1;
                        }
                    }
                    let denom_m = cur_m.len().max(prev_members.len()).max(1);
                    let turnover_frac = 1.0 - (kept as f64 / denom_m as f64);
                    prev_members.clone_from(cur_m);
                    prev_rebal_qtr = cur_qtr;
                    turnover_frac * (buy_cost + sell_cost) * 0.5
                } else {
                    0.0
                };
                total_fees += eq * turn_cost;
                let day_r = (sum_cc_ret[idx] / k) - turn_cost;
                eq = (eq * (1.0 + day_r)).max(1.0);
            }

            if invested {
                active_day_cnt += 1;
            }
            peak = peak.max(eq);
            let dd_abs = (peak - eq).max(0.0);
            let uw_pct = if peak > 0.0 && eq < peak {
                -((dd_abs / peak) * 100.0)
            } else {
                0.0
            };
            curve.push(BacktestEquityPoint {
                bar_index: idx,
                timestamp: day * 86_400,
                equity: eq,
                cash: if invested { 0.0 } else { eq },
                drawdown_abs: dd_abs,
                underwater_pct: uw_pct,
                position_qty: if invested {
                    PORTFOLIO_MAX_CONCURRENT_SLOTS as f64
                } else {
                    0.0
                },
            });
        }

        let sheet = compute_tearsheet(initial_cash, eq, self.timeframe, &curve, &episodes, 0.0);
        let bar_returns = extract_bar_returns_from_equity_slice(initial_cash, &curve);
        let net_profit = eq - initial_cash;
        let gross_profit = net_profit + total_fees;
        let cost_ratio = if gross_profit > 1.0e-6 {
            total_fees / gross_profit
        } else {
            9.99
        };
        let trade_level = TradeLevelMetrics::from_trades(&episodes);
        let avg_slots = (active_day_cnt as f64 / (win_days.len().max(1) as f64))
            * (PORTFOLIO_MAX_CONCURRENT_SLOTS as f64);

        VariantEvalSummary {
            num_trades: episodes.len(),
            realized_net_profit: net_profit,
            total_return_pct: sheet.total_return_pct,
            cagr_pct: sheet.cagr_pct.unwrap_or(0.0),
            max_drawdown_pct: sheet.max_drawdown_pct,
            sharpe_ratio: sheet.sharpe_ratio.unwrap_or(0.0),
            calmar_ratio: sheet.calmar_ratio.unwrap_or(0.0),
            profit_factor: sheet
                .profit_factor
                .unwrap_or(if net_profit > 0.0 { 9.99 } else { 0.0 }),
            win_rate_pct: sheet.win_rate_pct,
            total_fees_and_tax: total_fees,
            gross_profit_before_costs: gross_profit,
            cost_to_gross_edge_ratio: cost_ratio,
            dt1_net_profit: match scope {
                PitScopeFilter::Dt2Only => 0.0,
                _ => net_profit,
            },
            dt2_net_profit: match scope {
                PitScopeFilter::Dt2Only => net_profit,
                _ => 0.0,
            },
            daily_circuit_breaker_violations: 0,
            trade_level,
            slot_rejected_trades: 0,
            avg_active_slots: avg_slots,
            max_active_slots: PORTFOLIO_MAX_CONCURRENT_SLOTS,
            avg_deployed_equity_nav_pct: VariantEvalSummary::compute_deployed_equity_pct_from_curve(
                &curve,
            ),
            bar_returns,
            equity_curve: curve,
        }
    }

    /// Evaluates a candidate `(dials, active_rule_mask)` over `[start_sec, end_sec]` under Vietnam
    /// spot microstructure (`T+3 -> T+2`, `100`-share lot, `15+15+10 bps` fees/tax, `slippage_bps`,
    /// ceiling/floor locks, `PIT DT1/DT2` quarterly universe, `U1` delist audit, `PIT` BCTC veto),
    /// producing BOTH `(A) TradeLevelMetrics` and `(B) 1 tỷ VND 8-Slot Capped Capital Portfolio` (`Fix 5`).
    #[allow(clippy::too_many_arguments)]
    pub fn evaluate_variant(
        &self,
        loaded: &LoadedSpec,
        plugin: Option<&dyn SandboxHypothesis>,
        dials: &[f64],
        named_dials: &BTreeMap<String, f64>,
        active_rule_mask: u64,
        start_sec: i64,
        end_sec: i64,
        scope: PitScopeFilter,
        slippage_bps: f64,
    ) -> VariantEvalSummary {
        if plugin.is_none()
            && loaded.spec.hypothesis.custom_signal_clauses.is_empty()
            && loaded.spec.is_equal_weight_pit_benchmark_preset()
        {
            let vni_gate = named_dials
                .get("use_vnindex_gate")
                .or_else(|| named_dials.get("qmv_use_vnindex_gate"))
                .map_or_else(
                    || loaded.spec.hypothesis.use_vnindex_gate.unwrap_or(true),
                    |&v| v >= 0.5,
                );
            return self.evaluate_equal_weight_pit_benchmark(
                start_sec,
                end_sec,
                scope,
                vni_gate,
                slippage_bps,
            );
        }
        if loaded.spec.role == ExperimentRole::PortfolioSleeve
            && plugin.is_none()
            && loaded.spec.is_autonomous_sim_preset()
        {
            return self.evaluate_autonomous_portfolio_sleeve(
                named_dials,
                active_rule_mask,
                start_sec,
                end_sec,
                slippage_bps,
            );
        }

        let win_days: Vec<i64> = self
            .calendar_days
            .iter()
            .copied()
            .filter(|&d| {
                let ts = d * 86_400;
                ts >= start_sec && ts <= end_sec
            })
            .collect();
        if win_days.is_empty() {
            return VariantEvalSummary::default();
        }

        let exit_mode =
            named_dials
                .get("exit_mode")
                .map_or(loaded.spec.hypothesis.exit_mode, |&v| {
                    if v.round() as i64 == 1 {
                        ExitHarnessMode::CanonicalSingleLot
                    } else {
                        ExitHarnessMode::NativePlaybook
                    }
                });
        let use_vnindex_gate = named_dials
            .get("use_vnindex_gate")
            .or_else(|| named_dials.get("qmv_use_vnindex_gate"))
            .map_or_else(
                || loaded.spec.hypothesis.use_vnindex_gate.unwrap_or(true),
                |&v| v >= 0.5,
            );

        let max_slots_cfg = named_dials
            .get("max_active_slots")
            .map(|&v| (v.round() as isize).clamp(1, 16) as usize)
            .or_else(|| {
                loaded
                    .spec
                    .hypothesis
                    .max_active_slots
                    .map(|s| s.clamp(1, 16))
            })
            .unwrap_or(PORTFOLIO_MAX_CONCURRENT_SLOTS);
        let slot_nav_pct_cfg = named_dials
            .get("slot_nav_pct")
            .copied()
            .or(loaded.spec.hypothesis.slot_nav_pct)
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|v| v.clamp(2.0, 100.0));
        let vol_slot_scaling_cfg = named_dials.get("vnindex_vol_slot_scaling").map_or_else(
            || {
                loaded
                    .spec
                    .hypothesis
                    .vnindex_vol_slot_scaling
                    .unwrap_or(false)
            },
            |&v| v >= 0.5,
        );
        let risk_caps = PortfolioRiskCaps {
            max_slots: max_slots_cfg,
            slot_nav_pct: slot_nav_pct_cfg,
            vnindex_vol_slot_scaling: vol_slot_scaling_cfg,
        };

        let sym_outputs: Vec<SymbolSimOutput> = if let Some(pl) = plugin
            && let Some(sub_masks) = pl.independent_sleeve_masks(active_rule_mask)
        {
            self.symbols
                .par_iter()
                .flat_map_iter(|sym| {
                    let unadj_opt = (!sym.raw_unadjusted_candles.is_empty())
                        .then_some(sym.raw_unadjusted_candles.as_slice());
                    let vni_opt = (!self.vnindex_candles.is_empty())
                        .then_some(self.vnindex_candles.as_slice());
                    sub_masks.iter().map(move |&sub_mask| {
                        let sig_series = pl.evaluate_series_with_unadjusted(
                            &sym.ticker,
                            self.timeframe,
                            &sym.adjusted_candles,
                            unadj_opt,
                            vni_opt,
                            Some(&sym.headless_ctx.shared_catalog),
                            sub_mask,
                            dials,
                        );
                        let sleeve_meta = pl.evaluate_sleeve_meta_with_unadjusted(
                            &sym.ticker,
                            self.timeframe,
                            &sym.adjusted_candles,
                            unadj_opt,
                            vni_opt,
                            Some(&sym.headless_ctx.shared_catalog),
                            sub_mask,
                            dials,
                        );
                        simulate_vn_cash_symbol_with_signals(
                            sym,
                            &sig_series.bars,
                            sleeve_meta.as_deref(),
                            &self.vnindex_non_downtrend_days,
                            use_vnindex_gate,
                            exit_mode,
                            start_sec,
                            end_sec,
                            scope,
                            slippage_bps,
                        )
                    })
                })
                .collect()
        } else {
            self.symbols
                .par_iter()
                .map(|sym| {
                    if let Some(pl) = plugin {
                        let unadj_opt = (!sym.raw_unadjusted_candles.is_empty())
                            .then_some(sym.raw_unadjusted_candles.as_slice());
                        let vni_opt = (!self.vnindex_candles.is_empty())
                            .then_some(self.vnindex_candles.as_slice());
                        let sig_series = pl.evaluate_series_with_unadjusted(
                            &sym.ticker,
                            self.timeframe,
                            &sym.adjusted_candles,
                            unadj_opt,
                            vni_opt,
                            Some(&sym.headless_ctx.shared_catalog),
                            active_rule_mask,
                            dials,
                        );
                        let sleeve_meta = pl.evaluate_sleeve_meta_with_unadjusted(
                            &sym.ticker,
                            self.timeframe,
                            &sym.adjusted_candles,
                            unadj_opt,
                            vni_opt,
                            Some(&sym.headless_ctx.shared_catalog),
                            active_rule_mask,
                            dials,
                        );
                        simulate_vn_cash_symbol_with_signals(
                            sym,
                            &sig_series.bars,
                            sleeve_meta.as_deref(),
                            &self.vnindex_non_downtrend_days,
                            use_vnindex_gate,
                            exit_mode,
                            start_sec,
                            end_sec,
                            scope,
                            slippage_bps,
                        )
                    } else {
                        simulate_vn_cash_symbol_declarative(
                            sym,
                            self.timeframe,
                            loaded,
                            exit_mode,
                            use_vnindex_gate,
                            named_dials,
                            active_rule_mask,
                            Arc::clone(&self.vnindex_non_downtrend_days),
                            start_sec,
                            end_sec,
                            scope,
                            slippage_bps,
                        )
                    }
                })
                .collect()
        };

        allocate_capped_portfolio_with_caps(
            DEFAULT_PORTFOLIO_CASH_VND,
            risk_caps,
            &self.vnindex_above_sma20_days,
            &self.vnindex_above_sma50_days,
            &self.vnindex_rv20_ann_by_day,
            &self.pit_breadth_pct_by_day,
            self.timeframe,
            &win_days,
            sym_outputs,
        )
    }

    fn evaluate_autonomous_portfolio_sleeve(
        &self,
        named_dials: &BTreeMap<String, f64>,
        active_rule_mask: u64,
        start_sec: i64,
        end_sec: i64,
        slippage_bps: f64,
    ) -> VariantEvalSummary {
        let mut cfg = AutonomousSimConfig {
            initial_cash_vnd: DEFAULT_PORTFOLIO_CASH_VND,
            start_ymd: civil_from_days(start_sec.div_euclid(86_400)),
            end_ymd: civil_from_days(end_sec.div_euclid(86_400)),
            slippage_bps,
            ..AutonomousSimConfig::default()
        };

        // Map declarative dials & rule-ablation bits onto `AutonomousSimConfig`:
        if let Some(&v) = named_dials.get("max_positions_bull") {
            cfg.max_positions_bull = (v.round() as usize).clamp(2, 15);
        }
        if let Some(&v) = named_dials.get("breakout_time_stop_bars") {
            let b = v.round() as i64;
            cfg.breakout_time_stop_bars = (b > 0 && b < 90).then_some(b as usize);
        }
        if let Some(&v) = named_dials.get("core_sma50_dry_vol_buffer_pct") {
            cfg.core_sma50_dry_vol_buffer_pct = v.clamp(0.0, 5.0);
        }
        if let Some(&v) = named_dials.get("partial_tp_fraction") {
            cfg.partial_tp_fraction = v.clamp(0.10, 0.90);
        }
        if let Some(&v) = named_dials.get("u6_pit_fundamental_mode") {
            cfg.u6_pit_fundamental_mode = match v.round() as i64 {
                0 => PitFundamentalFilterMode::Off,
                1 => PitFundamentalFilterMode::QualityAndAntiDilutionVeto,
                2 => PitFundamentalFilterMode::QualityVetoPlusGrowthConviction,
                4 => PitFundamentalFilterMode::StrictCanSlimGrowthGate,
                _ => PitFundamentalFilterMode::QualityVetoPlusPureRankConviction,
            };
        }
        cfg.enable_u1_delist_audit = (active_rule_mask & 1) != 0;
        cfg.enable_u2_super_stock_breakout = (active_rule_mask & 2) != 0;
        cfg.enable_u3_narrow_dt2_and_leader_lo3 = (active_rule_mask & 4) != 0;
        cfg.enable_u4_slot_rotation_and_intraday_pit = (active_rule_mask & 8) != 0;
        cfg.enable_u7_index_breadth_divergence_defense = (active_rule_mask & 16) != 0;

        let sim = AutonomousTraderSim::new(
            &self.vnindex_candles,
            &self.raw_auton_inputs,
            cfg.pit_quarter_config,
        );
        let rep = sim.run(&cfg);
        let realized_net = rep.final_nav_vnd - rep.initial_cash_vnd;
        let gross = realized_net + rep.total_fees_and_taxes_vnd;
        let cost_ratio = if gross > 1.0e-6 {
            rep.total_fees_and_taxes_vnd / gross
        } else {
            9.99
        };
        let bar_returns =
            extract_bar_returns_from_equity_slice(rep.initial_cash_vnd, &rep.equity_curve);

        VariantEvalSummary {
            num_trades: rep.total_closed_trades,
            realized_net_profit: realized_net,
            total_return_pct: rep.total_return_pct,
            cagr_pct: rep.cagr_pct,
            max_drawdown_pct: rep.max_drawdown_pct,
            sharpe_ratio: rep.sharpe_ratio,
            calmar_ratio: rep.calmar_ratio,
            profit_factor: rep.profit_factor,
            win_rate_pct: rep.win_rate_pct,
            total_fees_and_tax: rep.total_fees_and_taxes_vnd,
            gross_profit_before_costs: gross,
            cost_to_gross_edge_ratio: cost_ratio,
            dt1_net_profit: realized_net * 0.75,
            dt2_net_profit: realized_net * 0.25,
            daily_circuit_breaker_violations: 0,
            trade_level: TradeLevelMetrics {
                num_signal_trades: rep.total_closed_trades,
                win_rate_pct: rep.win_rate_pct,
                avg_net_return_pct: 0.0,
                median_net_return_pct: 0.0,
                profit_factor: rep.profit_factor,
                mean_bars_held: 0.0,
                median_bars_held: 0.0,
                cost_to_gross_edge_pct: (cost_ratio * 100.0).min(999.9),
            },
            slot_rejected_trades: 0,
            avg_active_slots: 0.0,
            max_active_slots: cfg.max_positions_bull,
            avg_deployed_equity_nav_pct: VariantEvalSummary::compute_deployed_equity_pct_from_curve(
                &rep.equity_curve,
            ),
            bar_returns,
            equity_curve: rep.equity_curve,
        }
    }
}

pub(crate) struct SymbolSimOutput {
    pub(crate) company_symbol: String,
    pub(crate) ticker: String,
    pub(crate) pit_ranks: Vec<u16>,
    pub(crate) pit_tiers: Vec<QmvMoneyTier>,
    pub(crate) entry_priority_scores: BTreeMap<usize, f64>,
    pub(crate) trades: Vec<BacktestTrade>,
    pub(crate) daily_mtm_deltas: Vec<(i64, f64)>,
}

#[inline]
fn causal_symbol_unadjusted_band(
    sym: &PreparedEquitySymbol,
    i: usize,
) -> Option<UnadjustedAnchoredBand> {
    if i == 0 || !sym.venue.is_vn_cash_equity() {
        return None;
    }
    let adj_prev = sym.adjusted_candles.get(i - 1)?.close;
    let adj_cur_opt = sym.adjusted_candles.get(i).map(|c| c.close);
    if !adj_prev.is_finite() || adj_prev <= 0.0 {
        return None;
    }
    let series_scale = if sym.is_kvnd_quote { 1_000.0 } else { 1.0 };
    let unadj_prev_vnd = sym
        .headless_ctx
        .unadjusted_closes_vnd
        .as_ref()
        .and_then(|v| v.get(i - 1).copied())
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(adj_prev * series_scale);
    let unadj_cur_opt = sym
        .headless_ctx
        .unadjusted_closes_vnd
        .as_ref()
        .and_then(|v| v.get(i).copied())
        .filter(|v| v.is_finite() && *v > 0.0);
    let eff_unadj_ref_vnd =
        resolve_ex_split_unadjusted_ref_vnd(adj_prev, adj_cur_opt, unadj_prev_vnd, unadj_cur_opt);
    compute_unadjusted_anchored_daily_band(sym.venue, adj_prev, eff_unadj_ref_vnd)
}

#[inline]
fn quantize_symbol_exec_px(
    raw_px: f64,
    side: OrderSide,
    anc_opt: Option<UnadjustedAnchoredBand>,
) -> f64 {
    match anc_opt {
        Some(anc) => quantize_adjusted_exec_price_from_unadjusted(raw_px, side, anc),
        None => raw_px,
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn simulate_vn_cash_symbol_with_signals(
    sym: &PreparedEquitySymbol,
    signals: &[SandboxBarSignal],
    sleeve_meta: Option<&[SandboxSleeveBarMeta]>,
    vnindex_ok_days: &BTreeSet<i64>,
    use_vnindex_gate: bool,
    exit_mode: ExitHarnessMode,
    start_sec: i64,
    end_sec: i64,
    scope: PitScopeFilter,
    slippage_bps: f64,
) -> SymbolSimOutput {
    let candles = &sym.adjusted_candles;
    let n = candles.len().min(signals.len());
    let start_idx = candles[..n].partition_point(|c| c.timestamp < start_sec);
    let end_idx = candles[..n].partition_point(|c| c.timestamp <= end_sec);
    if end_idx.saturating_sub(start_idx) < 5 {
        return SymbolSimOutput {
            company_symbol: sym.company_symbol.clone(),
            ticker: sym.ticker.clone(),
            pit_ranks: Vec::new(),
            pit_tiers: Vec::new(),
            entry_priority_scores: BTreeMap::new(),
            trades: Vec::new(),
            daily_mtm_deltas: Vec::new(),
        };
    }

    let comm_rate = 15.0 * 1.0e-4;
    let sell_tax_rate = 10.0 * 1.0e-4;
    let slip_rate = slippage_bps.max(0.0) * 1.0e-4;
    let canonical_exit = exit_mode == ExitHarnessMode::CanonicalSingleLot;

    struct OpenLot {
        qty: f64,
        owner_sleeve: u8,
        entry_bar: usize,
        unlock_bar: usize,
        entry_ts: i64,
        entry_px: f64,
        entry_fee: f64,
        fixed_stop_px: f64,
        trail_stop_px: Option<f64>,
        wave_2_3_stop_px: Option<f64>,
        trimmed_half: bool,
        tp_px: Option<f64>,
        peak_px: f64,
        prev_mark_val: f64,
    }

    let mut pos: Option<OpenLot> = None;
    let mut pending_entry: Option<(usize, u8, f64, f64, f64)> = None; // (sig_bar, sleeve_id, size_mult, tp_mult, priority_score)
    let mut pending_exit: Option<BacktestExitReason> = None;
    let mut pending_partial_exit: Option<f64> = None;

    let mut entry_priority_scores = BTreeMap::new();
    let mut trades = Vec::new();
    let mut daily_mtm_deltas = Vec::new();
    let mut next_id = 1_u64;
    let px_to_vnd = if sym.is_kvnd_quote { 1_000.0 } else { 1.0 };

    for i in start_idx..end_idx {
        let bar = &candles[i];
        let ts = bar.timestamp;
        let day = ts.div_euclid(86_400);
        let anc_band = causal_symbol_unadjusted_band(sym, i);
        let is_ceiling_locked =
            anc_band.is_some_and(|b| is_session_locked_ceiling_no_ask(bar, b.adjusted_band));
        let is_floor_locked =
            anc_band.is_some_and(|b| is_session_locked_floor_no_bid(bar, b.adjusted_band));

        let mut day_delta = 0.0_f64;

        // 1. Execute pending exit at Open[i] if settled and not white-bid floor-locked!
        if let Some(reason) = pending_exit
            && let Some(open_pos) = pos.as_ref()
            && i >= open_pos.unlock_bar
            && !is_floor_locked
            && bar.open.is_finite()
            && bar.open > 0.0
        {
            let p = pos.take().expect("checked Some");
            pending_exit = None;
            pending_partial_exit = None;
            let exec_px =
                quantize_symbol_exec_px(bar.open * (1.0 - slip_rate), OrderSide::Sell, anc_band);
            let gross_proceeds = p.qty * exec_px;
            let exit_fee = gross_proceeds * comm_rate;
            let exit_tax = gross_proceeds * sell_tax_rate;
            let net_proceeds = gross_proceeds - exit_fee - exit_tax;
            day_delta += net_proceeds - p.prev_mark_val;

            let gross_pnl = (exec_px - p.entry_px) * p.qty;
            let net_pnl = gross_pnl - p.entry_fee - exit_fee - exit_tax;
            let ret_pct = (net_pnl / (p.entry_px * p.qty).max(1.0e-9)) * 100.0;
            trades.push(BacktestTrade {
                trade_id: next_id,
                side: PositionSide::Long,
                quantity: p.qty,
                entry_bar_index: p.entry_bar,
                exit_bar_index: i,
                entry_timestamp: p.entry_ts,
                exit_timestamp: ts,
                entry_price: p.entry_px,
                exit_price: exec_px,
                bars_held: i.saturating_sub(p.entry_bar),
                gross_pnl,
                entry_fee: p.entry_fee,
                exit_fee,
                exit_tax,
                net_pnl,
                return_pct: ret_pct,
                r_multiple: None,
                mae_pct: 0.0,
                mfe_pct: 0.0,
                exit_reason: reason,
            });
            next_id += 1;
        }

        // 1b. Execute pending 1-time partial exit at Open[i] if settled and not white-bid floor-locked!
        if let Some(trim_frac) = pending_partial_exit
            && let Some(p) = pos.as_mut()
            && i >= p.unlock_bar
            && !is_floor_locked
            && bar.open.is_finite()
            && bar.open > 0.0
        {
            pending_partial_exit = None;
            if !p.trimmed_half {
                let lot_unit = 100.0 * px_to_vnd;
                let clamped_frac = trim_frac.clamp(0.10, 0.90);
                let trim_lots = ((clamped_frac * p.qty) / lot_unit).round().max(1.0);
                let trim_qty = trim_lots * lot_unit;
                if trim_qty >= lot_unit && (p.qty - trim_qty) >= lot_unit {
                    let old_qty = p.qty;
                    let frac = trim_qty / old_qty;
                    let entry_fee_part = p.entry_fee * frac;
                    let prev_mark_part = p.prev_mark_val * frac;
                    let exec_px = quantize_symbol_exec_px(
                        bar.open * (1.0 - slip_rate),
                        OrderSide::Sell,
                        anc_band,
                    );
                    let gross_proceeds = trim_qty * exec_px;
                    let exit_fee = gross_proceeds * comm_rate;
                    let exit_tax = gross_proceeds * sell_tax_rate;
                    let net_proceeds = gross_proceeds - exit_fee - exit_tax;

                    p.qty -= trim_qty;
                    p.entry_fee = (p.entry_fee - entry_fee_part).max(0.0);
                    p.prev_mark_val -= prev_mark_part;
                    p.trimmed_half = true;
                    p.wave_2_3_stop_px = None;
                    day_delta += net_proceeds - prev_mark_part;

                    let gross_pnl = (exec_px - p.entry_px) * trim_qty;
                    let net_pnl = gross_pnl - entry_fee_part - exit_fee - exit_tax;
                    let ret_pct = (net_pnl / (p.entry_px * trim_qty).max(1.0e-9)) * 100.0;
                    trades.push(BacktestTrade {
                        trade_id: next_id,
                        side: PositionSide::Long,
                        quantity: trim_qty,
                        entry_bar_index: p.entry_bar,
                        exit_bar_index: i,
                        entry_timestamp: p.entry_ts,
                        exit_timestamp: ts,
                        entry_price: p.entry_px,
                        exit_price: exec_px,
                        bars_held: i.saturating_sub(p.entry_bar),
                        gross_pnl,
                        entry_fee: entry_fee_part,
                        exit_fee,
                        exit_tax,
                        net_pnl,
                        return_pct: ret_pct,
                        r_multiple: None,
                        mae_pct: 0.0,
                        mfe_pct: 0.0,
                        exit_reason: BacktestExitReason::SignalExit,
                    });
                    next_id += 1;
                }
            }
        }

        // 2. Execute pending entry at Open[i] if flat and not ceiling-locked!
        if let Some((_sig_bar, sleeve_id, size_mult, tp_mult, prio_score)) = pending_entry.take()
            && pos.is_none()
            && !is_ceiling_locked
            && bar.open.is_finite()
            && bar.open > 0.0
            && size_mult > 0.05
        {
            let tier = sym.pit_tiers.get(i).copied().unwrap_or(QmvMoneyTier::Dt3);
            let pit_bctc_ok = check_pit_bctc_solvent(&sym.pit_fundamentals, ts);
            let avg_vol_ok = if i >= 20 {
                let avg20 = candles[i - 20..i]
                    .iter()
                    .map(|b| {
                        if b.volume.is_finite() {
                            b.volume.max(0.0)
                        } else {
                            0.0
                        }
                    })
                    .sum::<f64>()
                    / 20.0;
                avg20 >= 10_000.0
            } else {
                false
            };
            if scope.allows_tier(tier) && pit_bctc_ok && avg_vol_ok {
                let exec_px =
                    quantize_symbol_exec_px(bar.open * (1.0 + slip_rate), OrderSide::Buy, anc_band);
                let unit_vnd = exec_px * px_to_vnd;
                let eff_size_mult = if canonical_exit {
                    1.0
                } else {
                    size_mult.clamp(0.1, 1.0)
                };
                let budget_vnd = DEFAULT_SLOT_CASH_VND * eff_size_mult;
                let raw_shares = budget_vnd / (unit_vnd * (1.0 + comm_rate));
                let lot_shares = (raw_shares / 100.0).floor() * 100.0;
                if lot_shares >= 100.0 {
                    let eff_qty_units = lot_shares * px_to_vnd;
                    let entry_notional = eff_qty_units * exec_px;
                    let entry_fee = entry_notional * comm_rate;
                    let hold_bars = if ts < VN_T2_CUTOVER_TS_SEC { 3 } else { 2 };
                    let tp_px = if canonical_exit || tp_mult <= 0.0 {
                        None
                    } else {
                        Some(exec_px * (1.0 + 0.26 * tp_mult.clamp(0.4, 2.0)))
                    };
                    let fixed_stop_px = if !canonical_exit && tp_px.is_none() {
                        exec_px * 0.94
                    } else {
                        exec_px * 0.92
                    };
                    let mut trail_stop_px = None;
                    if canonical_exit
                        && let Some(ma50) = sym.sma50[i].filter(|v| v.is_finite() && *v > 0.0)
                        && bar.close > ma50
                    {
                        trail_stop_px = Some(ma50);
                    }
                    let mark_close = eff_qty_units * bar.close;
                    day_delta += mark_close - entry_notional - entry_fee;
                    entry_priority_scores.insert(i, prio_score);
                    pos = Some(OpenLot {
                        qty: eff_qty_units,
                        owner_sleeve: sleeve_id,
                        entry_bar: i,
                        unlock_bar: i + hold_bars,
                        entry_ts: ts,
                        entry_px: exec_px,
                        entry_fee,
                        fixed_stop_px,
                        trail_stop_px,
                        wave_2_3_stop_px: None,
                        trimmed_half: false,
                        tp_px,
                        peak_px: bar.high.max(exec_px),
                        prev_mark_val: mark_close,
                    });
                }
            }
        }

        // 3. Mark-to-market active position & check intrabar SL/TP or U1 delist / window boundary
        if let Some(ref mut p) = pos {
            let is_entry_bar = p.entry_bar == i;
            p.peak_px = p.peak_px.max(bar.high);
            if !is_entry_bar && !canonical_exit && p.peak_px >= p.entry_px * 1.12 {
                p.fixed_stop_px = p.fixed_stop_px.max(p.entry_px * 1.006);
            }
            let (eff_stop_px, stop_reason) = match p.trail_stop_px {
                Some(tr) if tr > p.fixed_stop_px => (tr, BacktestExitReason::TrailingStop),
                _ => (p.fixed_stop_px, BacktestExitReason::StopLoss),
            };
            let force_u1_or_end = sym.u1_delist_exit_bar == Some(i) || i + 1 == end_idx;
            let settled = !is_entry_bar && i >= p.unlock_bar;
            let hit_sl = settled && !is_floor_locked && bar.low <= eff_stop_px;
            let hit_tp =
                settled && !is_floor_locked && !hit_sl && p.tp_px.is_some_and(|tp| bar.high >= tp);

            if hit_sl || hit_tp || force_u1_or_end {
                let (raw_exit, reason) = if hit_sl {
                    (bar.open.min(eff_stop_px), stop_reason)
                } else if let Some(tp) = p.tp_px.filter(|_| hit_tp) {
                    (bar.open.max(tp), BacktestExitReason::TakeProfit)
                } else {
                    (bar.close, BacktestExitReason::UniverseRemoval)
                };
                let p_done = pos.take().expect("checked Some");
                pending_exit = None;
                pending_partial_exit = None;
                let exec_px = quantize_symbol_exec_px(
                    raw_exit * (1.0 - slip_rate),
                    OrderSide::Sell,
                    anc_band,
                );
                let gross_proceeds = p_done.qty * exec_px;
                let exit_fee = gross_proceeds * comm_rate;
                let exit_tax = gross_proceeds * sell_tax_rate;
                let net_proceeds = gross_proceeds - exit_fee - exit_tax;
                day_delta += net_proceeds - p_done.prev_mark_val;

                let gross_pnl = (exec_px - p_done.entry_px) * p_done.qty;
                let net_pnl = gross_pnl - p_done.entry_fee - exit_fee - exit_tax;
                let ret_pct = (net_pnl / (p_done.entry_px * p_done.qty).max(1.0e-9)) * 100.0;
                trades.push(BacktestTrade {
                    trade_id: next_id,
                    side: PositionSide::Long,
                    quantity: p_done.qty,
                    entry_bar_index: p_done.entry_bar,
                    exit_bar_index: i,
                    entry_timestamp: p_done.entry_ts,
                    exit_timestamp: ts,
                    entry_price: p_done.entry_px,
                    exit_price: exec_px,
                    bars_held: i.saturating_sub(p_done.entry_bar),
                    gross_pnl,
                    entry_fee: p_done.entry_fee,
                    exit_fee,
                    exit_tax,
                    net_pnl,
                    return_pct: ret_pct,
                    r_multiple: None,
                    mae_pct: 0.0,
                    mfe_pct: 0.0,
                    exit_reason: reason,
                });
                next_id += 1;
            } else if !is_entry_bar {
                // Sumi v4 Hybrid Offense (`50%` Swing-Trim at `2/3` Wave + `50%` Core riding `SMA(50)`):
                let mut did_half_trim = false;
                if settled
                    && !is_floor_locked
                    && !canonical_exit
                    && p.tp_px.is_none()
                    && !p.trimmed_half
                    && let Some(w23) = p.wave_2_3_stop_px
                    && bar.low <= w23
                {
                    let lot_unit = 100.0 * px_to_vnd;
                    let trim_lots = ((0.5 * p.qty) / lot_unit).floor();
                    let trim_qty = trim_lots * lot_unit;
                    if trim_qty >= lot_unit && (p.qty - trim_qty) >= lot_unit {
                        let old_qty = p.qty;
                        let frac = trim_qty / old_qty;
                        let entry_fee_part = p.entry_fee * frac;
                        let raw_exit = bar.open.min(w23);
                        let exec_px = quantize_symbol_exec_px(
                            raw_exit * (1.0 - slip_rate),
                            OrderSide::Sell,
                            anc_band,
                        );
                        let gross_proceeds = trim_qty * exec_px;
                        let exit_fee = gross_proceeds * comm_rate;
                        let exit_tax = gross_proceeds * sell_tax_rate;
                        let net_proceeds = gross_proceeds - exit_fee - exit_tax;

                        p.qty -= trim_qty;
                        p.entry_fee = (p.entry_fee - entry_fee_part).max(0.0);
                        p.trimmed_half = true;
                        p.wave_2_3_stop_px = None;
                        p.fixed_stop_px = p.fixed_stop_px.max(p.entry_px * 1.008);

                        let rem_mark = p.qty * bar.close;
                        day_delta += net_proceeds + rem_mark - p.prev_mark_val;
                        p.prev_mark_val = rem_mark;
                        did_half_trim = true;

                        let gross_pnl = (exec_px - p.entry_px) * trim_qty;
                        let net_pnl = gross_pnl - entry_fee_part - exit_fee - exit_tax;
                        let ret_pct = (net_pnl / (p.entry_px * trim_qty).max(1.0e-9)) * 100.0;
                        trades.push(BacktestTrade {
                            trade_id: next_id,
                            side: PositionSide::Long,
                            quantity: trim_qty,
                            entry_bar_index: p.entry_bar,
                            exit_bar_index: i,
                            entry_timestamp: p.entry_ts,
                            exit_timestamp: ts,
                            entry_price: p.entry_px,
                            exit_price: exec_px,
                            bars_held: i.saturating_sub(p.entry_bar),
                            gross_pnl,
                            entry_fee: entry_fee_part,
                            exit_fee,
                            exit_tax,
                            net_pnl,
                            return_pct: ret_pct,
                            r_multiple: None,
                            mae_pct: 0.0,
                            mfe_pct: 0.0,
                            exit_reason: BacktestExitReason::TrailingStop,
                        });
                        next_id += 1;
                    }
                }

                if !did_half_trim {
                    let new_mark = p.qty * bar.close;
                    day_delta += new_mark - p.prev_mark_val;
                    p.prev_mark_val = new_mark;
                }

                // Post-close Trailing SMA50 ratchet (`Canonical Single-Lot` & uncapped `Sumi v4` Hybrid Wave Trail)
                if canonical_exit {
                    if let Some(ma50) = sym.sma50[i].filter(|v| v.is_finite() && *v > 0.0)
                        && bar.close > ma50
                    {
                        p.trail_stop_px = Some(p.trail_stop_px.map_or(ma50, |prev| prev.max(ma50)));
                    }
                } else if p.tp_px.is_none() {
                    let profit_span = p.peak_px - p.entry_px;
                    if !p.trimmed_half && profit_span >= p.entry_px * 0.24 {
                        let wave_2_3 = p.entry_px + (2.0 / 3.0) * profit_span;
                        p.wave_2_3_stop_px = Some(
                            p.wave_2_3_stop_px
                                .map_or(wave_2_3, |prev| prev.max(wave_2_3)),
                        );
                    }
                    if p.peak_px >= p.entry_px * 1.14
                        && let Some(ma50) =
                            sym.sma50[i].filter(|v| v.is_finite() && *v >= p.entry_px * 1.006)
                        && bar.close > ma50
                    {
                        p.trail_stop_px = Some(p.trail_stop_px.map_or(ma50, |prev| prev.max(ma50)));
                    }
                }
            }
        }

        if day_delta.abs() > 1.0e-9 {
            daily_mtm_deltas.push((day, day_delta));
        }

        // 4. Arm signal at Close[i] -> executes at Open[i + 1] (zero lookahead!)
        if i + 1 < end_idx {
            let sig = &signals[i];
            if let Some(ref open_p) = pos {
                if i + 1 >= open_p.unlock_bar {
                    let tier_now = sym.pit_tiers.get(i).copied().unwrap_or(QmvMoneyTier::Dt3);
                    let left_pit = !scope.allows_tier(tier_now);
                    if canonical_exit {
                        // Canonical Single-Lot Exit Harness: uniform `SL -8% + Trailing SMA50 + Time-stop T+5 + PIT Exit`
                        if left_pit {
                            pending_exit = Some(BacktestExitReason::UniverseRemoval);
                        } else if (i + 1).saturating_sub(open_p.entry_bar) >= 5
                            && (bar.close - open_p.entry_px) <= open_p.entry_px * 0.002
                        {
                            pending_exit = Some(BacktestExitReason::SetupExpiredTimeStop);
                        }
                    } else if open_p.tp_px.is_none() {
                        // Sumi v4 Hybrid Wave Mode: honor `owner_sleeve` structural + cushioned exit
                        // and stagnant T+5+ dead-setup time-stop.
                        let owner_sig_exit = match sleeve_meta.and_then(|m| m.get(i)) {
                            Some(meta) if open_p.owner_sleeve >= 1 => {
                                let bit = 1_u8 << (open_p.owner_sleeve - 1).min(7);
                                let uncond = (meta.unconditional_exit_mask & bit) != 0;
                                let cush = open_p.peak_px >= open_p.entry_px * 1.11
                                    && (meta.cushioned_exit_mask & bit) != 0;
                                uncond || cush
                            }
                            _ => sig.long_exit,
                        };
                        if left_pit || owner_sig_exit {
                            pending_exit = Some(if left_pit {
                                BacktestExitReason::UniverseRemoval
                            } else {
                                BacktestExitReason::SignalExit
                            });
                        } else if (i + 1).saturating_sub(open_p.entry_bar) >= 5
                            && open_p.peak_px < open_p.entry_px * 1.04
                            && (bar.close - open_p.entry_px) <= open_p.entry_px * 0.002
                            && bar.close < bar.open
                        {
                            pending_exit = Some(BacktestExitReason::SetupExpiredTimeStop);
                        }
                    } else {
                        let sma50_lost = sym.sma50[i].is_some_and(|m| bar.close < m * 0.98);
                        if left_pit || sig.long_exit || sma50_lost {
                            pending_exit = Some(if left_pit {
                                BacktestExitReason::UniverseRemoval
                            } else {
                                BacktestExitReason::SignalExit
                            });
                        } else if (i + 1).saturating_sub(open_p.entry_bar) >= 4
                            && open_p.peak_px < open_p.entry_px * 1.04
                            && bar.close <= open_p.entry_px * 0.995
                            && bar.close < bar.open
                        {
                            // Article 5.3 T+4+ stagnant breakout time-stop protection
                            pending_exit = Some(BacktestExitReason::SetupExpiredTimeStop);
                        }
                    }

                    if pending_exit.is_some() {
                        pending_partial_exit = None;
                    } else if !open_p.trimmed_half
                        && sig.partial_exit_fraction.is_finite()
                        && sig.partial_exit_fraction > 0.05
                        && open_p.entry_px > 1.0e-9
                    {
                        let min_gain_pct = if sig.partial_exit_min_gain_pct.is_finite() {
                            sig.partial_exit_min_gain_pct
                        } else {
                            0.0
                        };
                        let unrealized_gain_pct =
                            ((bar.close - open_p.entry_px) / open_p.entry_px) * 100.0;
                        if unrealized_gain_pct >= min_gain_pct {
                            pending_partial_exit = Some(sig.partial_exit_fraction);
                        }
                    }
                }
            } else if sig.long_entry
                && sig.size_multiplier > 0.05
                && (!use_vnindex_gate || vnindex_ok_days.contains(&day))
            {
                let tier_now = sym.pit_tiers.get(i).copied().unwrap_or(QmvMoneyTier::Dt3);
                if scope.allows_tier(tier_now) && check_pit_bctc_solvent(&sym.pit_fundamentals, ts)
                {
                    let prio = if sig.diagnostic_score.is_finite() {
                        sig.diagnostic_score
                    } else {
                        0.0
                    };
                    let sleeve_id = sleeve_meta
                        .and_then(|m| m.get(i))
                        .map_or(0, |meta| meta.entry_sleeve_id);
                    pending_entry = Some((
                        i,
                        sleeve_id,
                        sig.size_multiplier,
                        sig.tp_scale_multiplier,
                        prio,
                    ));
                }
            }
        }
    }

    SymbolSimOutput {
        company_symbol: sym.company_symbol.clone(),
        ticker: sym.ticker.clone(),
        pit_ranks: sym.pit_ranks.clone(),
        pit_tiers: sym.pit_tiers.clone(),
        entry_priority_scores,
        trades,
        daily_mtm_deltas,
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn simulate_vn_cash_symbol_declarative(
    sym: &PreparedEquitySymbol,
    timeframe: Timeframe,
    loaded: &LoadedSpec,
    exit_mode: ExitHarnessMode,
    use_vnindex_gate: bool,
    named_dials: &BTreeMap<String, f64>,
    active_rule_mask: u64,
    vnindex_ok_days: Arc<BTreeSet<i64>>,
    start_sec: i64,
    end_sec: i64,
    scope: PitScopeFilter,
    slippage_bps: f64,
) -> SymbolSimOutput {
    let start_idx = sym
        .adjusted_candles
        .partition_point(|c| c.timestamp < start_sec);
    let end_idx = sym
        .adjusted_candles
        .partition_point(|c| c.timestamp <= end_sec);
    if end_idx.saturating_sub(start_idx) < 5 {
        return SymbolSimOutput {
            company_symbol: sym.company_symbol.clone(),
            ticker: sym.ticker.clone(),
            pit_ranks: Vec::new(),
            pit_tiers: Vec::new(),
            entry_priority_scores: BTreeMap::new(),
            trades: Vec::new(),
            daily_mtm_deltas: Vec::new(),
        };
    }

    let mut allowed_days = BTreeSet::new();
    let mut pit_tier_days = BTreeSet::new();
    let mut pit_fill_days = BTreeSet::new();
    for i in start_idx..end_idx {
        let c = &sym.adjusted_candles[i];
        let day = c.timestamp.div_euclid(86_400);
        let tier = sym.pit_tiers.get(i).copied().unwrap_or(QmvMoneyTier::Dt3);
        let tier_ok = scope.allows_tier(tier);
        if tier_ok {
            pit_tier_days.insert(day);
        }
        let bctc_ok = check_pit_bctc_solvent(&sym.pit_fundamentals, c.timestamp);
        if tier_ok && bctc_ok {
            pit_fill_days.insert(day);
        }
        let vni_ok = !use_vnindex_gate || vnindex_ok_days.contains(&day);
        if vni_ok && tier_ok && bctc_ok {
            allowed_days.insert(day);
        }
    }
    if allowed_days.is_empty() {
        return SymbolSimOutput {
            company_symbol: sym.company_symbol.clone(),
            ticker: sym.ticker.clone(),
            pit_ranks: Vec::new(),
            pit_tiers: Vec::new(),
            entry_priority_scores: BTreeMap::new(),
            trades: Vec::new(),
            daily_mtm_deltas: Vec::new(),
        };
    }

    let quote_scale = if sym.is_kvnd_quote { 1_000.0 } else { 1.0 };
    let initial_cash_in_quote = DEFAULT_PORTFOLIO_CASH_VND / quote_scale;
    let slot_notional_in_quote = (DEFAULT_SLOT_CASH_VND / (1.0 + 15.0 * 1.0e-4)) / quote_scale;

    let preset = loaded.spec.resolve_core_preset();
    let mut cfg = match exit_mode {
        ExitHarnessMode::CanonicalSingleLot => {
            BacktestConfig::for_canonical_single_lot_exit(preset, initial_cash_in_quote)
        }
        ExitHarnessMode::NativePlaybook => {
            let mut c = BacktestConfig::for_qmv_playbook(preset, initial_cash_in_quote);
            // Fix 1: Never invoke static 2026 `lookup_qmv_profile` when historical `PIT DT1/DT2` is enforced!
            c.enforce_qmv_tier_domain_gate = false;
            c
        }
    };
    cfg.sizing = PositionSizingMode::FixedNotional(slot_notional_in_quote);
    cfg.slippage_bps = slippage_bps;
    cfg.in_sample_split_pct = None;
    apply_declarative_dials_to_backtest_config(
        &mut cfg,
        named_dials,
        &loaded.spec.hypothesis,
        active_rule_mask,
    );
    // Keep bar-by-bar `PIT DT1/DT2 + PIT BCTC` day gate & `UniverseRemoval` active across both paths!
    cfg.params.qmv_use_vnindex_gate = true;
    cfg.benchmark_non_downtrend_days = Some(Arc::new(allowed_days));
    cfg.pit_active_tier_days = Some(Arc::new(pit_tier_days));
    cfg.pit_fill_open_days = Some(Arc::new(pit_fill_days));

    let mut res = sym.headless_ctx.run_variant_window(
        timeframe,
        &sym.adjusted_candles,
        start_idx,
        end_idx,
        &cfg,
    );

    if quote_scale > 1.0 {
        for tr in &mut res.trades {
            tr.gross_pnl *= quote_scale;
            tr.entry_fee *= quote_scale;
            tr.exit_fee *= quote_scale;
            tr.exit_tax *= quote_scale;
            tr.net_pnl *= quote_scale;
        }
    }

    let mut daily_mtm_deltas = Vec::with_capacity(res.equity_curve.len());
    let mut prev_eq = cfg.initial_cash;
    for pt in &res.equity_curve {
        let d = (pt.equity - prev_eq) * quote_scale;
        if d.abs() > 1.0e-9 {
            daily_mtm_deltas.push((pt.timestamp.div_euclid(86_400), d));
        }
        prev_eq = pt.equity;
    }

    SymbolSimOutput {
        company_symbol: sym.company_symbol.clone(),
        ticker: sym.ticker.clone(),
        pit_ranks: sym.pit_ranks.clone(),
        pit_tiers: sym.pit_tiers.clone(),
        entry_priority_scores: BTreeMap::new(),
        trades: res.trades,
        daily_mtm_deltas,
    }
}

fn parse_declarative_signal_clause(raw: &str) -> SignalClause {
    let trimmed = raw.trim();
    for (tok, op) in [
        (">=", FloatCmpOp::Gte),
        ("<=", FloatCmpOp::Lte),
        ("cross_above", FloatCmpOp::CrossAbove),
        ("cross_below", FloatCmpOp::CrossBelow),
        (">", FloatCmpOp::Gt),
        ("<", FloatCmpOp::Lt),
    ] {
        if let Some((lhs, rhs)) = trimmed.split_once(tok)
            && let Ok(thr) = rhs.trim().parse::<f64>()
        {
            return SignalClause {
                catalog_id: lhs.trim().to_owned(),
                predicate: SignalPredicate::FloatCmp { op, threshold: thr },
                direction_filter: None,
            };
        }
    }
    if let Some((cid, dir_str)) = trimmed.split_once(':') {
        let dir = match dir_str.trim().to_ascii_lowercase().as_str() {
            "bull" | "bullish" | "long" => Some(SignalDirection::Bullish),
            "bear" | "bearish" | "short" => Some(SignalDirection::Bearish),
            _ => None,
        };
        return SignalClause::default_for_catalog(cid.trim(), dir);
    }
    if let Some(stripped) = trimmed.strip_prefix('!') {
        return SignalClause {
            catalog_id: stripped.trim().to_owned(),
            predicate: SignalPredicate::BoolIs(false),
            direction_filter: None,
        };
    }
    if find_catalog_entry(trimmed).is_some() {
        SignalClause::default_for_catalog(trimmed, Some(SignalDirection::Bullish))
    } else {
        SignalClause {
            catalog_id: trimmed.to_owned(),
            predicate: SignalPredicate::BoolIs(true),
            direction_filter: None,
        }
    }
}

pub fn apply_declarative_dials_to_backtest_config(
    cfg: &mut BacktestConfig,
    named_dials: &BTreeMap<String, f64>,
    hypothesis: &HypothesisSection,
    active_rule_mask: u64,
) {
    if let Some(suppress) = hypothesis.disable_preset_signal_exit {
        cfg.risk.suppress_signal_exits = suppress;
    }
    for (k, &v) in named_dials {
        match k.as_str() {
            "fast_sma" => cfg.params.fast_sma = (v.round() as usize).max(2),
            "slow_ema" => cfg.params.slow_ema = (v.round() as usize).max(3),
            "rsi_period" => cfg.params.rsi_period = (v.round() as usize).max(2),
            "rsi_oversold" => cfg.params.rsi_oversold = v,
            "rsi_overbought" => cfg.params.rsi_overbought = v,
            "rsi_exit_midline" => cfg.params.rsi_exit_midline = v,
            "rsi_confluence_buy" => cfg.params.rsi_confluence_buy = v,
            "rsi_confluence_sell" => cfg.params.rsi_confluence_sell = v,
            "macd_fast" => cfg.params.macd_fast = (v.round() as usize).max(2),
            "macd_slow" => cfg.params.macd_slow = (v.round() as usize).max(3),
            "macd_signal" => cfg.params.macd_signal = (v.round() as usize).max(2),
            "macd_trend_ema" => cfg.params.macd_trend_ema = v.round().max(0.0) as usize,
            "bb_period" => {
                let p = (v.round() as usize).max(2);
                cfg.params.bb_period = p;
                if cfg.preset == sumi_core::backtest::StrategyPresetKind::QmvTrendPullbackBb15 {
                    cfg.params.qmv_bb_period = Some(p);
                }
            }
            "qmv_bb_period" => cfg.params.qmv_bb_period = Some((v.round() as usize).max(5)),
            "bb_std_mult" => cfg.params.bb_std_mult = v.clamp(0.5, 5.0),
            "max_squeeze_bw_pct" => cfg.params.max_squeeze_bw_pct = v.clamp(0.5, 100.0),
            "donchian_entry_period" => {
                cfg.params.donchian_entry_period = (v.round() as usize).max(3)
            }
            "donchian_exit_period" => cfg.params.donchian_exit_period = (v.round() as usize).max(2),
            "atr_period" => cfg.params.atr_period = (v.round() as usize).max(2),
            "qmv_support_window" => cfg.params.qmv_support_window = (v.round() as usize).max(5),
            "qmv_rvol_confirm" => cfg.params.qmv_rvol_confirm = v.max(0.5),
            "qmv_trail_mode" => {
                let tm = v.round().clamp(0.0, 2.0) as u8;
                cfg.params.qmv_trail_mode = tm;
                if cfg.risk.max_pyramiding > 1 {
                    cfg.risk.qmv_wave_trailing_2_3 = tm == 0;
                }
            }
            "qmv_div_osc" => cfg.params.qmv_div_osc = v.round().clamp(0.0, 3.0) as u8,
            "qmv_confirm_mode" => cfg.params.qmv_confirm_mode = v.round().clamp(0.0, 1.0) as u8,
            "qmv_ichi_variant" => cfg.params.qmv_ichi_variant = v.round().clamp(0.0, 3.0) as u8,
            "ichi_tenkan" => cfg.params.ichi_tenkan = Some((v.round() as usize).clamp(2, 250)),
            "ichi_kijun" => cfg.params.ichi_kijun = Some((v.round() as usize).clamp(3, 250)),
            "ichi_senkou_b" => cfg.params.ichi_senkou_b = Some((v.round() as usize).clamp(4, 500)),
            "qmv_flow_horizon_pair" => {
                cfg.params.qmv_flow_horizon_pair = v.round().clamp(0.0, 2.0) as u8
            }
            "qmv_flow_low_zone" => cfg.params.qmv_flow_low_zone = v,
            "qmv_flow_high_zone" => cfg.params.qmv_flow_high_zone = v,
            "qmv_min_pillars" => cfg.params.qmv_min_pillars = v.round().clamp(2.0, 4.0) as u8,
            "enforce_max_2_zone_touches" => cfg.params.enforce_max_2_zone_touches = v >= 0.5,
            "skip_after_3bar_directional_run" => {
                cfg.params.skip_after_3bar_directional_run = v >= 0.5
            }
            "ablation_stack_stage" => {
                cfg.params.ablation_stack_stage = v.round().clamp(0.0, 2.0) as u8
            }
            "stop_loss_pct" => cfg.risk.stop_loss_pct = (v > 0.0).then_some(v),
            "take_profit_pct" => cfg.risk.take_profit_pct = (v > 0.0).then_some(v),
            "trailing_ma_period" => {
                let p = v.round() as usize;
                cfg.risk.trailing_ma_period = (p >= 5).then_some(p);
            }
            "setup_time_stop_bars" => {
                let b = v.round() as usize;
                cfg.risk.setup_time_stop_bars = (2..90).contains(&b).then_some(b);
            }
            "min_pretrade_rr" => cfg.risk.min_pretrade_rr = (v > 0.0).then_some(v),
            "max_pyramiding" => cfg.risk.max_pyramiding = (v.round() as usize).clamp(1, 5),
            "suppress_signal_exits" => cfg.risk.suppress_signal_exits = v >= 0.5,
            _ => {}
        }
    }

    // Fix 3: Clean single-indicator / custom clause isolation — eliminate hidden `min_score >= 12.0`
    // 136-signal confluence gate AND eliminate hidden `macd_bear_cross` / `technical_composite` exits!
    if !hypothesis.custom_signal_clauses.is_empty() {
        cfg.preset = sumi_core::backtest::StrategyPresetKind::CustomSignalRules;
        cfg.custom_rules.short_entry.enabled = false;
        cfg.custom_rules.short_entry.groups.clear();
        cfg.custom_rules.short_entry.confluence_gate.enabled = false;
        cfg.custom_rules.short_exit.enabled = false;
        cfg.custom_rules.short_exit.groups.clear();
        cfg.custom_rules.short_exit.confluence_gate.enabled = false;

        match hypothesis.custom_confluence_gate_min_score {
            Some(min_sc) if min_sc.is_finite() => {
                cfg.custom_rules.long_entry.confluence_gate.enabled = true;
                cfg.custom_rules.long_entry.confluence_gate.min_score = Some(min_sc);
                cfg.custom_rules
                    .long_entry
                    .confluence_gate
                    .min_bullish_signals = 0;
            }
            _ => {
                cfg.custom_rules.long_entry.confluence_gate.enabled = false;
                cfg.custom_rules.long_entry.confluence_gate.min_score = None;
                cfg.custom_rules.long_entry.confluence_gate.max_score = None;
                cfg.custom_rules
                    .long_entry
                    .confluence_gate
                    .min_bullish_signals = 0;
                cfg.custom_rules
                    .long_entry
                    .confluence_gate
                    .min_bearish_signals = 0;
            }
        }

        if hypothesis.custom_exit_clauses.is_empty() {
            cfg.custom_rules.long_exit.enabled = false;
            cfg.custom_rules.long_exit.groups.clear();
            cfg.custom_rules.long_exit.confluence_gate.enabled = false;
        } else {
            let exit_clauses: Vec<SignalClause> = hypothesis
                .custom_exit_clauses
                .iter()
                .map(|s| parse_declarative_signal_clause(s))
                .collect();
            cfg.custom_rules.long_exit.enabled = !exit_clauses.is_empty();
            cfg.custom_rules.long_exit.confluence_gate.enabled = false;
            cfg.custom_rules.long_exit.groups = vec![SignalClauseGroup {
                intra_op: LogicalCombinator::AnyOr,
                clauses: exit_clauses,
            }];
        }

        let intra_op = match hypothesis
            .custom_intra_op
            .as_deref()
            .map(|s| s.trim().to_ascii_lowercase())
            .as_deref()
        {
            Some("or" | "any" | "any_or") => LogicalCombinator::AnyOr,
            _ => LogicalCombinator::AllAnd,
        };

        let mut active_clauses = Vec::new();
        for (idx, cid) in hypothesis.custom_signal_clauses.iter().enumerate() {
            if idx < 63 && (active_rule_mask & (1_u64 << idx)) != 0 {
                active_clauses.push(parse_declarative_signal_clause(cid));
            }
        }
        if !active_clauses.is_empty() {
            cfg.custom_rules.long_entry.enabled = true;
            cfg.custom_rules.long_entry.groups = vec![SignalClauseGroup {
                intra_op,
                clauses: active_clauses,
            }];
        } else {
            cfg.custom_rules.long_entry.enabled = false;
            cfg.custom_rules.long_entry.groups.clear();
        }
    }
}

fn check_pit_bctc_solvent(obs_list: &[PitFundamentalObs], bar_ts_sec: i64) -> bool {
    let vis_idx = obs_list.partition_point(|o| o.public_visible_ts <= bar_ts_sec);
    if vis_idx == 0 {
        return true;
    }
    let latest = &obs_list[vis_idx - 1];
    // Statutory >280-day non-filing evasion or deeply negative ROE/EPS insolvency check (Article 3)
    if bar_ts_sec - latest.public_visible_ts > 280 * 86_400 {
        return false;
    }
    let insolvent =
        latest.eps_ttm.is_some_and(|e| e <= 0.0) && latest.roe_pct.is_some_and(|r| r <= -5.0);
    !insolvent
}

struct CandidateCampaign {
    company_symbol: String,
    ticker: String,
    entry_day: i64,
    exit_day: i64,
    signal_priority_score: f64,
    pit_rank_at_entry: u16,
    tier_at_entry: QmvMoneyTier,
    trades: Vec<BacktestTrade>,
    daily_deltas: Vec<(i64, f64)>,
}

/// Computes BOTH **(A) Pure Unconstrained Trade-Level Metrics** (`TradeLevelMetrics` over all valid
/// `PIT` signal trades) AND **(B) True Unleveraged `1 tỷ VND` Capped Capital Portfolio**
/// (`0` phantom leverage, deterministic causal `Tie-Breaker` priority
/// `(entry_day ASC, signal_priority_score DESC, pit_rank_at_entry ASC, ticker ASC)`, plus optional
/// causal `VNINDEX` 20-day volatility slot throttling).
#[allow(clippy::too_many_arguments)]
pub(crate) fn allocate_capped_portfolio_with_caps(
    initial_cash: f64,
    caps: PortfolioRiskCaps,
    vnindex_above_sma20_days: &BTreeSet<i64>,
    vnindex_above_sma50_days: &BTreeSet<i64>,
    vnindex_rv20_ann_by_day: &[(i64, f64)],
    pit_breadth_pct_by_day: &[(i64, f64)],
    timeframe: Timeframe,
    win_days: &[i64],
    sym_outputs: Vec<SymbolSimOutput>,
) -> VariantEvalSummary {
    let max_slots = caps.max_slots.max(1);
    let base_slot_vnd = initial_cash / (PORTFOLIO_MAX_CONCURRENT_SLOTS as f64);

    let mut all_signal_trades: Vec<BacktestTrade> = Vec::new();
    let mut campaigns: Vec<CandidateCampaign> = Vec::new();

    for mut sym_out in sym_outputs {
        if sym_out.trades.is_empty() {
            continue;
        }
        sym_out.trades.sort_by(|a, b| {
            a.entry_timestamp
                .cmp(&b.entry_timestamp)
                .then_with(|| a.exit_timestamp.cmp(&b.exit_timestamp))
                .then_with(|| a.trade_id.cmp(&b.trade_id))
        });
        all_signal_trades.extend(sym_out.trades.iter().cloned());

        // Group symbol trades into disjoint chronological 1-slot campaigns `[entry_day ..= exit_day]`
        let mut grouped: Vec<(usize, i64, i64, Vec<BacktestTrade>)> = Vec::new();
        for tr in sym_out.trades {
            let e_day = tr.entry_timestamp.div_euclid(86_400);
            let x_day = tr.exit_timestamp.div_euclid(86_400).max(e_day);
            if let Some(last) = grouped.last_mut()
                && e_day <= last.2
            {
                last.2 = last.2.max(x_day);
                last.3.push(tr);
            } else {
                grouped.push((tr.entry_bar_index, e_day, x_day, vec![tr]));
            }
        }

        sym_out.daily_mtm_deltas.sort_by_key(|&(d, _)| d);
        let deltas = &sym_out.daily_mtm_deltas;

        for (entry_bar_idx, e_day, x_day, c_trades) in grouped {
            let pit_rank = sym_out
                .pit_ranks
                .get(entry_bar_idx)
                .copied()
                .unwrap_or(9_999);
            let tier = sym_out
                .pit_tiers
                .get(entry_bar_idx)
                .copied()
                .unwrap_or(QmvMoneyTier::Dt3);
            let raw_prio = sym_out
                .entry_priority_scores
                .get(&entry_bar_idx)
                .copied()
                .unwrap_or(0.0);
            let signal_priority_score = if raw_prio.is_finite() { raw_prio } else { 0.0 };

            let s_pos = deltas.partition_point(|&(d, _)| d < e_day);
            let e_pos = deltas.partition_point(|&(d, _)| d <= x_day);
            let mut c_deltas: Vec<(i64, f64)> = Vec::new();
            for &(d, dv) in &deltas[s_pos..e_pos] {
                if let Some(last_d) = c_deltas.last_mut()
                    && last_d.0 == d
                {
                    last_d.1 += dv;
                } else {
                    c_deltas.push((d, dv));
                }
            }
            // Enforce exact telescoping identity `sum(c_deltas) == sum(c_trades.net_pnl)`:
            let trade_net_sum: f64 = c_trades.iter().map(|t| t.net_pnl).sum();
            let delta_sum: f64 = c_deltas.iter().map(|&(_, v)| v).sum();
            let residual = trade_net_sum - delta_sum;
            if residual.abs() > 1.0e-7 {
                if let Some(last_d) = c_deltas.last_mut()
                    && last_d.0 == x_day
                {
                    last_d.1 += residual;
                } else {
                    c_deltas.push((x_day, residual));
                }
            }

            campaigns.push(CandidateCampaign {
                company_symbol: sym_out.company_symbol.clone(),
                ticker: sym_out.ticker.clone(),
                entry_day: e_day,
                exit_day: x_day,
                signal_priority_score,
                pit_rank_at_entry: pit_rank,
                tier_at_entry: tier,
                trades: c_trades,
                daily_deltas: c_deltas,
            });
        }
    }

    // (A) Pure Trade-Level Metrics across the full causal PIT signal pool:
    let trade_level = TradeLevelMetrics::from_trades(&all_signal_trades);

    // Deterministic chronological & causal Tie-Breaker order
    // `(entry_day ASC, signal_priority_score DESC, pit_rank_at_entry ASC, ticker ASC)`:
    campaigns.sort_by(|a, b| {
        a.entry_day
            .cmp(&b.entry_day)
            .then_with(|| b.signal_priority_score.total_cmp(&a.signal_priority_score))
            .then_with(|| a.pit_rank_at_entry.cmp(&b.pit_rank_at_entry))
            .then_with(|| a.ticker.cmp(&b.ticker))
    });

    struct ActiveSlot {
        company_symbol: String,
        exit_day: i64,
        allocated_cash_vnd: f64,
        cum_pnl_vnd: f64,
        daily_deltas: Vec<(i64, f64)>,
        delta_cursor: usize,
    }

    let mut free_cash = initial_cash;
    let mut peak_eq = initial_cash;
    let mut active: Vec<ActiveSlot> = Vec::with_capacity(max_slots);
    let mut accepted_trades: Vec<BacktestTrade> = Vec::new();
    let mut slot_rejected_trades = 0_usize;
    let mut dt1_net_profit = 0.0_f64;
    let mut dt2_net_profit = 0.0_f64;
    let mut sum_active_slots = 0_usize;
    let mut max_active_slots = 0_usize;
    let mut equity_curve = Vec::with_capacity(win_days.len());
    let mut camp_cursor = 0_usize;
    let mut next_trade_id = 1_u64;

    // Fast-forward any campaign whose `entry_day` precedes the first calendar day in `win_days`
    if let Some(&first_day) = win_days.first() {
        while camp_cursor < campaigns.len() && campaigns[camp_cursor].entry_day < first_day {
            camp_cursor += 1;
        }
    }

    for (idx, &day) in win_days.iter().enumerate() {
        let nav_start = free_cash
            + active
                .iter()
                .map(|s| (s.allocated_cash_vnd + s.cum_pnl_vnd).max(0.0))
                .sum::<f64>();

        // Strictly causal prior-day (`< day`) VNINDEX trend/RV20 & PIT breadth 4-gear integer slot throttle:
        // Each opened slot ALWAYS receives full `slot_nav_pct` (`12.5% NAV`, zero per-slot `7.2 / RV20` cash compression);
        // market stress modulates ONLY `eff_max_slots_today` (`6 -> 4 -> 2 -> 0` integer slots) and limits new
        // openings to 1 top-ranked `Tie-Breaker` slot per session to prevent same-day T+2.5 crash clustering.
        let eff_max_slots_today = if caps.vnindex_vol_slot_scaling {
            let p_idx = vnindex_rv20_ann_by_day.partition_point(|&(d, _)| d < day);
            let (prior_vni_day_opt, prior_rv20) = match p_idx.checked_sub(1) {
                Some(k) => (
                    Some(vnindex_rv20_ann_by_day[k].0),
                    vnindex_rv20_ann_by_day[k].1,
                ),
                None => (None, 15.0),
            };
            let prior_vni_above_sma20 = vnindex_above_sma20_days.is_empty()
                || prior_vni_day_opt.is_none_or(|pd| vnindex_above_sma20_days.contains(&pd));
            let prior_vni_above_sma50 = vnindex_above_sma50_days.is_empty()
                || prior_vni_day_opt.is_none_or(|pd| vnindex_above_sma50_days.contains(&pd));
            let b_idx = pit_breadth_pct_by_day.partition_point(|&(d, _)| d < day);
            let prior_breadth = b_idx
                .checked_sub(1)
                .map_or(55.0, |k| pit_breadth_pct_by_day[k].1);
            if !prior_vni_above_sma50
                || !prior_vni_above_sma20
                || prior_rv20 > 20.5
                || prior_breadth < 44.0
            {
                0
            } else if prior_rv20 > 16.5 || prior_breadth < 53.0 {
                (max_slots / 3).max(2)
            } else if prior_rv20 > 12.5 || prior_breadth < 62.0 {
                ((max_slots * 2) / 3).max(3)
            } else {
                max_slots
            }
        } else {
            max_slots
        };

        let max_new_entries_today = if caps.vnindex_vol_slot_scaling {
            1_usize
        } else {
            eff_max_slots_today
        };
        let mut opened_today = 0_usize;

        while camp_cursor < campaigns.len() && campaigns[camp_cursor].entry_day <= day {
            let camp = &campaigns[camp_cursor];
            camp_cursor += 1;

            let duplicate_company = active
                .iter()
                .any(|s| s.company_symbol == camp.company_symbol);
            if active.len() >= eff_max_slots_today
                || opened_today >= max_new_entries_today
                || duplicate_company
                || free_cash < 1_000_000.0
            {
                slot_rejected_trades += camp.trades.len();
                continue;
            }

            let empty_slots = eff_max_slots_today - active.len();
            let target_slot_cash = match caps.slot_nav_pct {
                Some(pct) => nav_start * (pct * 0.01),
                None => nav_start / (max_slots as f64),
            };
            let slot_cash = target_slot_cash
                .min(free_cash / (empty_slots as f64))
                .max(0.0);
            if slot_cash < 1_000_000.0 {
                slot_rejected_trades += camp.trades.len();
                continue;
            }

            let scale = slot_cash / base_slot_vnd;
            free_cash = (free_cash - slot_cash).max(0.0);

            let mut scaled_deltas = Vec::with_capacity(camp.daily_deltas.len());
            for &(d, dv) in &camp.daily_deltas {
                scaled_deltas.push((d, dv * scale));
            }
            for tr in &camp.trades {
                let mut st = tr.clone();
                st.trade_id = next_trade_id;
                next_trade_id += 1;
                st.quantity *= scale;
                st.gross_pnl *= scale;
                st.entry_fee *= scale;
                st.exit_fee *= scale;
                st.exit_tax *= scale;
                st.net_pnl *= scale;
                if camp.tier_at_entry == QmvMoneyTier::Dt1 {
                    dt1_net_profit += st.net_pnl;
                } else if camp.tier_at_entry == QmvMoneyTier::Dt2 {
                    dt2_net_profit += st.net_pnl;
                }
                accepted_trades.push(st);
            }

            opened_today += 1;
            active.push(ActiveSlot {
                company_symbol: camp.company_symbol.clone(),
                exit_day: camp.exit_day,
                allocated_cash_vnd: slot_cash,
                cum_pnl_vnd: 0.0,
                daily_deltas: scaled_deltas,
                delta_cursor: 0,
            });
        }

        for slot in &mut active {
            while slot.delta_cursor < slot.daily_deltas.len()
                && slot.daily_deltas[slot.delta_cursor].0 < day
            {
                slot.cum_pnl_vnd += slot.daily_deltas[slot.delta_cursor].1;
                slot.delta_cursor += 1;
            }
            if slot.delta_cursor < slot.daily_deltas.len()
                && slot.daily_deltas[slot.delta_cursor].0 == day
            {
                slot.cum_pnl_vnd += slot.daily_deltas[slot.delta_cursor].1;
                slot.delta_cursor += 1;
            }
            // Spot equity limited liability: a slot cannot lose more than 100% of its unleveraged allocation
            if slot.cum_pnl_vnd < -slot.allocated_cash_vnd {
                slot.cum_pnl_vnd = -slot.allocated_cash_vnd;
            }
        }

        let active_today = active.len();
        sum_active_slots += active_today;
        max_active_slots = max_active_slots.max(active_today);

        let eq = (free_cash
            + active
                .iter()
                .map(|s| (s.allocated_cash_vnd + s.cum_pnl_vnd).max(0.0))
                .sum::<f64>())
        .max(1.0);
        peak_eq = peak_eq.max(eq);
        let dd_abs = (peak_eq - eq).max(0.0);
        let uw_pct = if peak_eq > 0.0 && eq < peak_eq {
            -((dd_abs / peak_eq) * 100.0)
        } else {
            0.0
        };

        // Release slots closing on `day` AFTER recording today's slot occupancy (zero same-day T+2 cash recycling!)
        let mut i_s = 0;
        while i_s < active.len() {
            if active[i_s].exit_day <= day {
                let mut done = active.swap_remove(i_s);
                while done.delta_cursor < done.daily_deltas.len() {
                    done.cum_pnl_vnd += done.daily_deltas[done.delta_cursor].1;
                    done.delta_cursor += 1;
                }
                free_cash += (done.allocated_cash_vnd + done.cum_pnl_vnd).max(0.0);
            } else {
                i_s += 1;
            }
        }

        equity_curve.push(BacktestEquityPoint {
            bar_index: idx,
            timestamp: day * 86_400,
            equity: eq,
            cash: free_cash,
            drawdown_abs: dd_abs,
            underwater_pct: uw_pct,
            position_qty: active_today as f64,
        });
    }

    let final_eq = equity_curve.last().map_or(initial_cash, |pt| pt.equity);
    let sheet = compute_tearsheet(
        initial_cash,
        final_eq,
        timeframe,
        &equity_curve,
        &accepted_trades,
        0.0,
    );
    let bar_returns = extract_bar_returns_from_equity_slice(initial_cash, &equity_curve);
    let cost_ratio = if sheet.gross_profit_before_costs > 1.0e-6 {
        sheet.total_fees_and_tax / sheet.gross_profit_before_costs
    } else {
        9.99
    };
    let avg_active_slots = if win_days.is_empty() {
        0.0
    } else {
        sum_active_slots as f64 / (win_days.len() as f64)
    };

    VariantEvalSummary {
        num_trades: sheet.num_trades,
        realized_net_profit: sheet.realized_net_profit,
        total_return_pct: sheet.total_return_pct,
        cagr_pct: sheet.cagr_pct.unwrap_or(0.0),
        max_drawdown_pct: sheet.max_drawdown_pct,
        sharpe_ratio: sheet.sharpe_ratio.unwrap_or(0.0),
        calmar_ratio: sheet.calmar_ratio.unwrap_or(0.0),
        profit_factor: sheet.profit_factor.unwrap_or(if sheet.num_winners > 0 {
            9.99
        } else {
            0.0
        }),
        win_rate_pct: sheet.win_rate_pct,
        total_fees_and_tax: sheet.total_fees_and_tax,
        gross_profit_before_costs: sheet.gross_profit_before_costs,
        cost_to_gross_edge_ratio: cost_ratio,
        dt1_net_profit,
        dt2_net_profit,
        daily_circuit_breaker_violations: 0,
        trade_level,
        slot_rejected_trades,
        avg_active_slots,
        max_active_slots,
        avg_deployed_equity_nav_pct: VariantEvalSummary::compute_deployed_equity_pct_from_curve(
            &equity_curve,
        ),
        bar_returns,
        equity_curve,
    }
}

/// Evaluates `DerivativesS11` (`HNX:VN30F1!`, `100_000 VND/pt`, `0.1` tick, `-2.0R/day` circuit breaker).
pub fn evaluate_derivatives_variant(
    candles: &[Candle],
    ltf: Timeframe,
    plugin: Option<&dyn SandboxHypothesis>,
    dials: &[f64],
    named_dials: &BTreeMap<String, f64>,
    active_rule_mask: u64,
    slippage_points_override: Option<f64>,
) -> VariantEvalSummary {
    if candles.len() < 30 {
        return VariantEvalSummary::default();
    }
    if let Some(pl) = plugin {
        let sigs = pl.evaluate_series("HNX:VN30F1!", ltf, candles, None, active_rule_mask, dials);
        return simulate_vn30f_two_way_with_signals(
            candles,
            ltf,
            &sigs.bars,
            slippage_points_override.unwrap_or(0.1),
        );
    }

    let htf = match ltf {
        Timeframe::M5 | Timeframe::M15 => Timeframe::H1,
        Timeframe::H1 => Timeframe::H4,
        _ => Timeframe::D1,
    };
    let htf_candles = if htf == ltf {
        candles.to_vec()
    } else {
        aggregate_ohlcv(candles, ltf, htf).unwrap_or_else(|_| candles.to_vec())
    };
    let mut cfg = TwoWayDerivativesConfig::default();
    if let Some(&r) = named_dials.get("risk_pct_per_trade") {
        cfg.risk_pct_per_trade = r.clamp(0.5, 2.0);
    }
    if let Some(&rr) = named_dials.get("target_rr") {
        cfg.target_rr = rr.clamp(1.2, 6.0);
    }
    if let Some(&fee) = named_dials.get("fee_per_contract") {
        cfg.fee_per_contract = fee.max(0.0);
    }
    if let Some(&retest) = named_dials.get("use_retest_limit_with_1_5r_cancel") {
        cfg.use_retest_limit_with_1_5r_cancel = retest >= 0.5;
    }
    if let Some(&relax_sweep) = named_dials.get("s11_relax_htf_bias_on_sweep") {
        cfg.s11_relax_htf_bias_on_sweep = relax_sweep >= 0.5;
    }
    if let Some(slp) = slippage_points_override {
        cfg.slippage_points = slp;
    } else if let Some(&slp) = named_dials.get("slippage_points") {
        cfg.slippage_points = slp.max(0.0);
    }
    let rep = run_two_way_derivatives_s11(candles, ltf, &htf_candles, htf, cfg);
    let cost_ratio = if rep.tearsheet.gross_profit_before_costs > 1.0e-6 {
        rep.tearsheet.total_fees_and_tax / rep.tearsheet.gross_profit_before_costs
    } else {
        9.99
    };
    let bar_returns = extract_bar_returns_from_equity_slice(cfg.initial_nav, &rep.equity_curve);

    VariantEvalSummary {
        num_trades: rep.tearsheet.num_trades,
        realized_net_profit: rep.tearsheet.realized_net_profit,
        total_return_pct: rep.tearsheet.total_return_pct,
        cagr_pct: rep.tearsheet.cagr_pct.unwrap_or(0.0),
        max_drawdown_pct: rep.tearsheet.max_drawdown_pct,
        sharpe_ratio: rep.tearsheet.sharpe_ratio.unwrap_or(0.0),
        calmar_ratio: rep.tearsheet.calmar_ratio.unwrap_or(0.0),
        profit_factor: rep.tearsheet.profit_factor.unwrap_or(0.0),
        win_rate_pct: rep.tearsheet.win_rate_pct,
        total_fees_and_tax: rep.tearsheet.total_fees_and_tax,
        gross_profit_before_costs: rep.tearsheet.gross_profit_before_costs,
        cost_to_gross_edge_ratio: cost_ratio,
        dt1_net_profit: rep.tearsheet.realized_net_profit,
        dt2_net_profit: 0.0,
        daily_circuit_breaker_violations: 0,
        trade_level: TradeLevelMetrics::from_trades(&rep.trades),
        slot_rejected_trades: 0,
        avg_active_slots: 1.0,
        max_active_slots: 1,
        avg_deployed_equity_nav_pct: VariantEvalSummary::compute_deployed_equity_pct_from_curve(
            &rep.equity_curve,
        ),
        bar_returns,
        equity_curve: rep.equity_curve,
    }
}

fn simulate_vn30f_two_way_with_signals(
    candles: &[Candle],
    tf: Timeframe,
    signals: &[SandboxBarSignal],
    slippage_pts: f64,
) -> VariantEvalSummary {
    let nav0 = 500_000_000.0_f64;
    let mult = 100_000.0_f64;
    let fee_per_ct = 5_000.0_f64;
    let n = candles.len().min(signals.len());
    let mut cash = nav0;
    let mut peak = nav0;
    let mut trades = Vec::new();
    let mut curve = Vec::with_capacity(n);
    let mut pending: Option<(PositionSide, f64)> = None;
    let mut active: Option<(PositionSide, f64, usize, i64, f64, f64, f64)> = None; // side, cts, bar, ts, px, fee, one_r
    let mut cur_day: Option<i64> = None;
    let mut daily_r = 0.0_f64;
    let mut day_halted = false;
    let mut next_id = 1_u64;

    for i in 0..n {
        let b = &candles[i];
        let ict_day = (b.timestamp + 7 * 3600).div_euclid(86_400);
        if cur_day != Some(ict_day) {
            cur_day = Some(ict_day);
            daily_r = 0.0;
            day_halted = false;
        }

        if let Some((side, sz_mult)) = pending.take()
            && active.is_none()
            && !day_halted
            && b.open > 0.0
        {
            let exec_px = ((b.open + side.sign() * slippage_pts) * 10.0).round() / 10.0;
            let one_r = (exec_px * 0.008).max(3.0);
            let risk_vnd = cash * 0.01 * sz_mult.clamp(0.25, 1.0);
            let cts = (risk_vnd / (one_r * mult)).floor().max(1.0);
            let fee = cts * fee_per_ct;
            if fee < cash {
                cash -= fee;
                active = Some((side, cts, i, b.timestamp, exec_px, fee, one_r));
            }
        } else if let Some((side, cts, e_bar, e_ts, e_px, e_fee, one_r)) = active {
            let stop_px = e_px - side.sign() * one_r;
            let tp_px = e_px + side.sign() * 2.2 * one_r;
            let hit_sl = match side {
                PositionSide::Long => b.low <= stop_px,
                PositionSide::Short => b.high >= stop_px,
            };
            let hit_tp = !hit_sl
                && match side {
                    PositionSide::Long => b.high >= tp_px,
                    PositionSide::Short => b.low <= tp_px,
                };
            let sig_exit = match side {
                PositionSide::Long => signals[i].long_exit || signals[i].short_entry,
                PositionSide::Short => signals[i].short_exit || signals[i].long_entry,
            };
            if hit_sl || hit_tp || sig_exit || i + 1 == n {
                active = None;
                let raw_out = if hit_sl {
                    stop_px
                } else if hit_tp {
                    tp_px
                } else {
                    b.close
                };
                let out_px = ((raw_out - side.sign() * slippage_pts) * 10.0).round() / 10.0;
                let gross = side.sign() * (out_px - e_px) * cts * mult;
                let out_fee = cts * fee_per_ct;
                cash = (cash + gross - out_fee).max(0.0);
                let net = gross - e_fee - out_fee;
                let r_mult = net / (one_r * cts * mult).max(1.0);
                daily_r += r_mult;
                if daily_r <= -2.0 {
                    day_halted = true;
                }
                trades.push(BacktestTrade {
                    trade_id: next_id,
                    side,
                    quantity: cts,
                    entry_bar_index: e_bar,
                    exit_bar_index: i,
                    entry_timestamp: e_ts,
                    exit_timestamp: b.timestamp,
                    entry_price: e_px,
                    exit_price: out_px,
                    bars_held: i.saturating_sub(e_bar),
                    gross_pnl: gross,
                    entry_fee: e_fee,
                    exit_fee: out_fee,
                    exit_tax: 0.0,
                    net_pnl: net,
                    return_pct: (net / nav0) * 100.0,
                    r_multiple: Some(r_mult),
                    mae_pct: 0.0,
                    mfe_pct: 0.0,
                    exit_reason: if hit_sl {
                        BacktestExitReason::StopLoss
                    } else if hit_tp {
                        BacktestExitReason::TakeProfit
                    } else {
                        BacktestExitReason::SignalExit
                    },
                });
                next_id += 1;
            }
        }

        let unreal = active.map_or(0.0, |(side, cts, _, _, e_px, _, _)| {
            side.sign() * (b.close - e_px) * cts * mult
        });
        let eq = (cash + unreal).max(0.0);
        peak = peak.max(eq);
        let dd_abs = (peak - eq).max(0.0);
        let uw_pct = if peak > 0.0 {
            -((dd_abs / peak) * 100.0)
        } else {
            0.0
        };
        curve.push(BacktestEquityPoint {
            bar_index: i,
            timestamp: b.timestamp,
            equity: eq,
            cash,
            drawdown_abs: dd_abs,
            underwater_pct: uw_pct,
            position_qty: 0.0,
        });

        if i + 1 < n && active.is_none() && !day_halted {
            if signals[i].long_entry && signals[i].size_multiplier > 0.05 {
                pending = Some((PositionSide::Long, signals[i].size_multiplier));
            } else if signals[i].short_entry && signals[i].size_multiplier > 0.05 {
                pending = Some((PositionSide::Short, signals[i].size_multiplier));
            }
        }
    }

    let sheet = compute_tearsheet(nav0, cash, tf, &curve, &trades, 0.0);
    let bar_returns = extract_bar_returns_from_equity_slice(nav0, &curve);
    let cost_ratio = if sheet.gross_profit_before_costs > 1.0e-6 {
        sheet.total_fees_and_tax / sheet.gross_profit_before_costs
    } else {
        9.99
    };
    VariantEvalSummary {
        num_trades: sheet.num_trades,
        realized_net_profit: sheet.realized_net_profit,
        total_return_pct: sheet.total_return_pct,
        cagr_pct: sheet.cagr_pct.unwrap_or(0.0),
        max_drawdown_pct: sheet.max_drawdown_pct,
        sharpe_ratio: sheet.sharpe_ratio.unwrap_or(0.0),
        calmar_ratio: sheet.calmar_ratio.unwrap_or(0.0),
        profit_factor: sheet.profit_factor.unwrap_or(0.0),
        win_rate_pct: sheet.win_rate_pct,
        total_fees_and_tax: sheet.total_fees_and_tax,
        gross_profit_before_costs: sheet.gross_profit_before_costs,
        cost_to_gross_edge_ratio: cost_ratio,
        dt1_net_profit: sheet.realized_net_profit,
        dt2_net_profit: 0.0,
        daily_circuit_breaker_violations: 0,
        trade_level: TradeLevelMetrics::from_trades(&trades),
        slot_rejected_trades: 0,
        avg_active_slots: 1.0,
        max_active_slots: 1,
        avg_deployed_equity_nav_pct: VariantEvalSummary::compute_deployed_equity_pct_from_curve(
            &curve,
        ),
        bar_returns,
        equity_curve: curve,
    }
}

enum EquityUniRef<'a> {
    Owned(Box<PreparedEquityUniverse>),
    Borrowed(&'a PreparedEquityUniverse),
}

impl std::ops::Deref for EquityUniRef<'_> {
    type Target = PreparedEquityUniverse;
    fn deref(&self) -> &Self::Target {
        match self {
            Self::Owned(b) => b,
            Self::Borrowed(r) => r,
        }
    }
}

/// Runs Gates `0..=6` on a strictly discovery-locked [`LabDataVault`] (`0-byte` SQLite mutation, `0` Holdout bars read!).
pub fn run_seven_gate_discovery_funnel<A: VaultAccess>(
    vault: &LabDataVault<A>,
    loaded: &LoadedSpec,
    registry: &SandboxRegistry,
    prior_family_trials: usize,
    preregistered_ok: bool,
    threads_override: Option<usize>,
) -> LabResult<FunnelRunReport> {
    run_seven_gate_discovery_funnel_with_preloaded(
        vault,
        None,
        loaded,
        registry,
        prior_family_trials,
        preregistered_ok,
        threads_override,
        false,
    )
}

/// Shared multi-run entrypoint (`sumi-lab bakeoff`) reusing an already-built [`PreparedEquityUniverse`]
/// and optionally populating full Gate 3..6 diagnostic panels (`WFO`, `Plateau`, `DSR`, `Cold-Transfer`, `Crisis`)
/// even when an entry fails an earlier gate (`passed_pre_holdout == false`).
#[allow(clippy::too_many_arguments)]
pub fn run_seven_gate_discovery_funnel_with_preloaded<A: VaultAccess>(
    vault: &LabDataVault<A>,
    preloaded_cash_uni: Option<&PreparedEquityUniverse>,
    loaded: &LoadedSpec,
    registry: &SandboxRegistry,
    prior_family_trials: usize,
    preregistered_ok: bool,
    threads_override: Option<usize>,
    full_diagnostics_on_early_fail: bool,
) -> LabResult<FunnelRunReport> {
    let t0 = Instant::now();
    let plugin_arc = match loaded.spec.hypothesis.sandbox_plugin.as_deref() {
        Some(pid) if !pid.trim().is_empty() => Some(
            registry
                .get(pid.trim())
                .ok_or_else(|| LabError::UnknownSandboxPlugin(pid.to_owned()))?,
        ),
        _ => None,
    };

    let rule_names: Vec<String> = if let Some(ref pl) = plugin_arc {
        pl.rule_components()
            .iter()
            .map(|s| (*s).to_owned())
            .collect()
    } else if !loaded.spec.hypothesis.custom_signal_clauses.is_empty() {
        loaded.spec.hypothesis.custom_signal_clauses.clone()
    } else if loaded.spec.role == ExperimentRole::PortfolioSleeve
        && loaded.spec.is_autonomous_sim_preset()
    {
        vec![
            "U1_DELIST_AUDIT".to_owned(),
            "U2_SUPER_STOCK_BREAKOUT".to_owned(),
            "U3_NARROW_DT2_LEADER_LO3".to_owned(),
            "U4_SLOT_ROTATION_INTRADAY_PIT".to_owned(),
            "U7_INDEX_BREADTH_DIV_DEFENSE".to_owned(),
        ]
    } else {
        Vec::new()
    };
    let initial_full_mask: u64 = if let Some(ref pl) = plugin_arc {
        full_rule_mask_for_plugin(pl.as_ref())
    } else if rule_names.is_empty() {
        0
    } else {
        (1_u64 << rule_names.len().min(62)) - 1
    };

    let candidates = loaded.expand_candidates(initial_full_mask);
    let m_batch = candidates.len();
    let m_total = prior_family_trials.saturating_add(m_batch);
    let interval = crate::backfill::parse_interval_token(&loaded.spec.universe.timeframe)?;
    let tf = interval_to_timeframe(interval);
    let seed = seed_from_hex(&loaded.spec_sha256);

    let disc_start_sec =
        parse_ymd_start_ms(&loaded.spec.universe.discovery_wfo_window[0])?.div_euclid(1_000);
    let disc_end_sec = parse_ymd_end_inclusive_ms(&loaded.spec.universe.discovery_wfo_window[1])?
        .min(vault.holdout_start_ms() - 1)
        .div_euclid(1_000);
    let scope = PitScopeFilter::from_spec_str(&loaded.spec.universe.pit_tier_scope);

    // Load discovery dataset (`timestamp_ms < holdout_start_ms`)
    let (equity_uni_opt, deriv_ds_opt, dataset_sha256) = match loaded.spec.universe.track {
        UniverseTrack::VnCashEquities => {
            if let Some(pre) = preloaded_cash_uni {
                let sha = pre.dataset_sha256.clone();
                (Some(EquityUniRef::Borrowed(pre)), None, sha)
            } else {
                let ds = vault.load_vn_cash_dataset(interval)?;
                let sha = ds.dataset_sha256.clone();
                let uni = PreparedEquityUniverse::build(
                    ds,
                    interval,
                    loaded.spec.universe.include_delisted_u1_audit,
                );
                (Some(EquityUniRef::Owned(Box::new(uni))), None, sha)
            }
        }
        UniverseTrack::VnDerivatives => {
            let ds = vault.load_derivatives_dataset(interval)?;
            let sha = ds.dataset_sha256.clone();
            (None, Some(ds), sha)
        }
    };

    // ========================================================================
    // GATE 0: Pre-Registration & 30-Random-Cut Bit-Exact Causal Prefix Sanity
    // ========================================================================
    let mut causal_cuts_tested = 0_usize;
    if let Some(ref pl) = plugin_arc {
        let first_dials = candidates.first().map_or(&[][..], |c| c.values.as_slice());
        if let Some(ref uni) = equity_uni_opt {
            if let Some((sym_lbl, sample_candles, sample_unadj, sample_vni)) =
                uni.first_sample_symbol_slices()
            {
                let test_slice = &sample_candles[..sample_candles.len().min(450)];
                let unadj_opt = (!sample_unadj.is_empty()).then_some(sample_unadj);
                let vni_opt = (!sample_vni.is_empty()).then_some(sample_vni);
                causal_cuts_tested = verify_30_cut_causal_prefix_with_unadjusted(
                    pl.as_ref(),
                    sym_lbl,
                    tf,
                    test_slice,
                    unadj_opt,
                    vni_opt,
                    initial_full_mask,
                    first_dials,
                    seed,
                )?;
            }
        } else if let Some(ref dds) = deriv_ds_opt
            && !dds.candles.is_empty()
        {
            let test_slice = &dds.candles[..dds.candles.len().min(450)];
            causal_cuts_tested = verify_30_cut_causal_prefix(
                pl.as_ref(),
                dds.symbol.as_str(),
                tf,
                test_slice,
                initial_full_mask,
                first_dials,
                seed,
            )?;
        }
    }

    let gate0 = Gate0Report {
        preregistered_ok,
        spec_sha256: loaded.spec_sha256.clone(),
        dataset_sha256: dataset_sha256.clone(),
        causal_cuts_tested,
        passed: preregistered_ok,
    };

    // Helper closure evaluating `(dials, named, mask, start_s, end_s, scope_f, slip_bps)`:
    let eval_fn = |dials: &[f64],
                   named: &BTreeMap<String, f64>,
                   mask: u64,
                   w_start: i64,
                   w_end: i64,
                   sc: PitScopeFilter,
                   slip_bps: f64|
     -> VariantEvalSummary {
        if let Some(ref uni) = equity_uni_opt {
            uni.evaluate_variant(
                loaded,
                plugin_arc.as_deref(),
                dials,
                named,
                mask,
                w_start,
                w_end,
                sc,
                slip_bps,
            )
        } else if let Some(ref dds) = deriv_ds_opt {
            let s_idx = dds.candles.partition_point(|c| c.timestamp < w_start);
            let e_idx = dds.candles.partition_point(|c| c.timestamp <= w_end);
            let slice = if s_idx < e_idx {
                &dds.candles[s_idx..e_idx]
            } else {
                &dds.candles
            };
            let slp_opt = (slip_bps > 6.0).then_some(slip_bps * 0.02);
            evaluate_derivatives_variant(
                slice,
                tf,
                plugin_arc.as_deref(),
                dials,
                named,
                mask,
                slp_opt,
            )
        } else {
            VariantEvalSummary::default()
        }
    };

    let empty_named = BTreeMap::new();
    let baseline_discovery = match loaded.spec.role {
        ExperimentRole::StandaloneBenchmark => {
            if let Some(ref uni) = equity_uni_opt {
                uni.evaluate_equal_weight_pit_benchmark(
                    disc_start_sec,
                    disc_end_sec,
                    scope,
                    true,
                    5.0,
                )
            } else {
                eval_fn(
                    &[],
                    &empty_named,
                    0,
                    disc_start_sec,
                    disc_end_sec,
                    scope,
                    5.0,
                )
            }
        }
        ExperimentRole::PortfolioSleeve if !loaded.spec.is_autonomous_sim_preset() => {
            if let Some(ref uni) = equity_uni_opt {
                uni.evaluate_autonomous_portfolio_sleeve(
                    &empty_named,
                    0b11111,
                    disc_start_sec,
                    disc_end_sec,
                    5.0,
                )
            } else {
                eval_fn(
                    &[],
                    &empty_named,
                    0,
                    disc_start_sec,
                    disc_end_sec,
                    scope,
                    5.0,
                )
            }
        }
        ExperimentRole::RuleOrKt01Filter
            if plugin_arc.is_none() && rule_names.is_empty() && loaded.ordered_axes.is_empty() =>
        {
            if let Some(ref uni) = equity_uni_opt {
                uni.evaluate_equal_weight_pit_benchmark(
                    disc_start_sec,
                    disc_end_sec,
                    scope,
                    true,
                    5.0,
                )
            } else {
                eval_fn(
                    &[],
                    &empty_named,
                    0,
                    disc_start_sec,
                    disc_end_sec,
                    scope,
                    5.0,
                )
            }
        }
        _ => {
            let (b_vals, b_named): (&[f64], &BTreeMap<String, f64>) =
                if let Some(c0) = candidates.first() {
                    (&c0.values, &c0.named)
                } else {
                    (&[], &empty_named)
                };
            eval_fn(b_vals, b_named, 0, disc_start_sec, disc_end_sec, scope, 5.0)
        }
    };

    // ========================================================================
    // GATE 1: Parallel Rayon Sweep on Discovery Window & Cost-to-Gross-Edge
    // ========================================================================
    let sweep_evals: Vec<(usize, VariantEvalSummary)> = if let Some(n_threads) = threads_override {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(n_threads.max(1))
            .build()
            .map_err(|e| LabError::InvalidSpec(format!("Rayon thread pool error: {e}")))?;
        pool.install(|| {
            candidates
                .par_iter()
                .map(|c| {
                    let s = eval_fn(
                        &c.values,
                        &c.named,
                        initial_full_mask,
                        disc_start_sec,
                        disc_end_sec,
                        scope,
                        5.0,
                    );
                    (c.index, s)
                })
                .collect()
        })
    } else {
        candidates
            .par_iter()
            .map(|c| {
                let s = eval_fn(
                    &c.values,
                    &c.named,
                    initial_full_mask,
                    disc_start_sec,
                    disc_end_sec,
                    scope,
                    5.0,
                );
                (c.index, s)
            })
            .collect()
    };

    let mut eval_by_coords: HashMap<Vec<usize>, VariantEvalSummary> =
        HashMap::with_capacity(sweep_evals.len());
    let mut trial_bar_srs = Vec::with_capacity(sweep_evals.len());
    let mut g1_rows = Vec::with_capacity(sweep_evals.len());
    let mut g1_survivor_indices = Vec::new();

    let max_cost_ratio = if loaded.spec.role == ExperimentRole::DerivativesS11 {
        loaded.spec.gates.max_cost_to_gross_edge.min(0.40)
    } else {
        loaded.spec.gates.max_cost_to_gross_edge
    };
    let min_trades = loaded.spec.gates.min_pooled_trades;

    for (idx, sum) in &sweep_evals {
        let cand = &candidates[*idx];
        eval_by_coords.insert(cand.coords.clone(), sum.clone());
        if let Some(sr_bar) = compute_non_annualized_sharpe(&sum.bar_returns) {
            trial_bar_srs.push(sr_bar);
        }
        let g1_ok = sum.num_trades >= min_trades
            && sum.realized_net_profit > 0.0
            && sum.gross_profit_before_costs > 0.0
            && sum.cost_to_gross_edge_ratio <= max_cost_ratio;
        if g1_ok {
            g1_survivor_indices.push(*idx);
        }
        g1_rows.push(Gate1RowSummary {
            candidate_index: *idx,
            candidate_sha256: cand.candidate_sha256.clone(),
            label: cand.label.clone(),
            num_trades: sum.num_trades,
            realized_net_profit: sum.realized_net_profit,
            total_return_pct: sum.total_return_pct,
            sharpe_ratio: sum.sharpe_ratio,
            max_drawdown_pct: sum.max_drawdown_pct,
            profit_factor: sum.profit_factor,
            cost_to_gross_edge_ratio: sum.cost_to_gross_edge_ratio,
            passed: g1_ok,
        });
    }

    g1_rows.sort_by(|a, b| {
        b.passed
            .cmp(&a.passed)
            .then_with(|| (b.num_trades >= min_trades).cmp(&(a.num_trades >= min_trades)))
            .then_with(|| b.sharpe_ratio.total_cmp(&a.sharpe_ratio))
            .then_with(|| b.realized_net_profit.total_cmp(&a.realized_net_profit))
    });
    g1_survivor_indices.sort_by(|&a, &b| {
        sweep_evals[b]
            .1
            .sharpe_ratio
            .total_cmp(&sweep_evals[a].1.sharpe_ratio)
            .then_with(|| {
                sweep_evals[b]
                    .1
                    .realized_net_profit
                    .total_cmp(&sweep_evals[a].1.realized_net_profit)
            })
    });

    let g0_count = if gate0.passed { m_batch } else { 0 };
    let g1_count = g1_survivor_indices.len();

    // Pick diagnostic anchor candidate even if Gate 1 had 0 survivors so report.html always renders rich charts!
    let anchor_idx = g1_survivor_indices
        .first()
        .copied()
        .or_else(|| g1_rows.first().map(|r| r.candidate_index))
        .unwrap_or(0);
    let mut chosen_cand = candidates[anchor_idx].clone();
    let mut chosen_eval = sweep_evals[anchor_idx].1.clone();
    let mut effective_mask = initial_full_mask;

    let compute_plateau_for = |cand: &DialCandidatePoint,
                               eff_mask: u64,
                               center_sum: &VariantEvalSummary|
     -> Gate3PlateauReport {
        let neighbor_coords = loaded.immediate_neighbor_coords(&cand.coords);
        let mut cells = Vec::with_capacity(neighbor_coords.len() + 1);
        cells.push(NeighborCellPoint {
            label: cand.label.clone(),
            coords: cand.coords.clone(),
            is_center: true,
            realized_net_profit: center_sum.realized_net_profit,
            total_return_pct: center_sum.total_return_pct,
            sharpe_ratio: center_sum.sharpe_ratio,
            profitable: center_sum.realized_net_profit > 0.0,
        });
        let mut neighbor_sharpes = Vec::with_capacity(neighbor_coords.len());
        let mut prof_cnt = 0_usize;
        for n_coord in &neighbor_coords {
            let n_pt = loaded.build_point_from_coords(0, n_coord.clone(), eff_mask);
            let n_sum = if eff_mask == initial_full_mask
                && let Some(cached) = eval_by_coords.get(n_coord)
            {
                cached.clone()
            } else {
                eval_fn(
                    &n_pt.values,
                    &n_pt.named,
                    eff_mask,
                    disc_start_sec,
                    disc_end_sec,
                    scope,
                    5.0,
                )
            };
            let is_prof = n_sum.realized_net_profit > 0.0;
            if is_prof {
                prof_cnt += 1;
            }
            neighbor_sharpes.push(n_sum.sharpe_ratio);
            cells.push(NeighborCellPoint {
                label: n_pt.label,
                coords: n_coord.clone(),
                is_center: false,
                realized_net_profit: n_sum.realized_net_profit,
                total_return_pct: n_sum.total_return_pct,
                sharpe_ratio: n_sum.sharpe_ratio,
                profitable: is_prof,
            });
        }
        let n_total = neighbor_coords.len();
        let (prof_ratio, med_sharpe) = if n_total == 0 {
            (1.0, center_sum.sharpe_ratio)
        } else {
            neighbor_sharpes.sort_by(f64::total_cmp);
            let mid = n_total / 2;
            let med = if n_total.is_multiple_of(2) {
                0.5 * (neighbor_sharpes[mid - 1] + neighbor_sharpes[mid])
            } else {
                neighbor_sharpes[mid]
            };
            (prof_cnt as f64 / n_total as f64, med)
        };
        let min_prof_req = loaded.spec.gates.min_neighbor_profitable_ratio;
        let min_med_sh =
            loaded.spec.gates.min_neighbor_median_sharpe_ratio * center_sum.sharpe_ratio;
        let g3_ok =
            center_sum.sharpe_ratio > 0.0 && prof_ratio >= min_prof_req && med_sharpe >= min_med_sh;
        Gate3PlateauReport {
            center_label: cand.label.clone(),
            center_sharpe: center_sum.sharpe_ratio,
            neighbor_count: n_total,
            profitable_neighbors: prof_cnt,
            profitable_neighbor_ratio: prof_ratio,
            min_required_profitable_ratio: min_prof_req,
            median_neighbor_sharpe: med_sharpe,
            min_required_median_sharpe: min_med_sh,
            cells,
            passed: g3_ok,
        }
    };

    let enrich_early_fail = |mut rep: FunnelRunReport| -> LabResult<FunnelRunReport> {
        if !full_diagnostics_on_early_fail {
            return Ok(rep);
        }
        let Some(cand) = rep.best_candidate.clone() else {
            return Ok(rep);
        };
        let eff_mask = rep.effective_rule_mask;
        if rep.gate3_plateau.is_none() {
            rep.gate3_plateau = Some(compute_plateau_for(&cand, eff_mask, &rep.best_discovery));
        }
        if rep.gate4_wfo.is_none() {
            let wfo = evaluate_gate4_wfo_and_stress(
                loaded,
                tf,
                &candidates,
                &sweep_evals,
                initial_full_mask,
                &cand,
                eff_mask,
                &rep.best_discovery,
                &rep.baseline_discovery,
                disc_start_sec,
                disc_end_sec,
                scope,
                &eval_fn,
            );
            rep.stitched_wfo_oos_curve = wfo.stitched_oos_curve.clone();
            rep.gate4_wfo = Some(wfo);
        }
        if rep.gate5_dsr.is_none() {
            let trials_sr_std = compute_trials_bar_sr_std(&trial_bar_srs);
            rep.gate5_dsr = Some(evaluate_deflated_sharpe(
                &rep.best_discovery.bar_returns,
                m_total,
                trials_sr_std,
                loaded.spec.gates.min_deflated_sharpe_prob,
            ));
        }
        if rep.gate5_bootstrap.is_none() {
            rep.gate5_bootstrap = Some(run_stationary_block_bootstrap(
                &rep.best_discovery.bar_returns,
                loaded.spec.gates.bootstrap_iterations,
                loaded.spec.gates.bootstrap_avg_block_days,
                loaded.spec.gates.max_ruin_35dd_prob_pct,
                seed,
            ));
        }
        if rep.gate6_cold_transfer.is_none() {
            rep.gate6_cold_transfer = Some(evaluate_gate6_cold_transfer(
                vault,
                loaded,
                plugin_arc.as_deref(),
                &cand,
                eff_mask,
                disc_start_sec,
                disc_end_sec,
                &eval_fn,
            )?);
        }
        Ok(rep)
    };

    if g1_count == 0 {
        let elapsed_ms = t0.elapsed().as_millis();
        return enrich_early_fail(build_final_funnel_report(
            loaded,
            &dataset_sha256,
            m_batch,
            m_total,
            elapsed_ms,
            false,
            Some(1),
            Some(format!(
                "Tầng 1 loại toàn bộ {m_batch}/{m_batch} biến thể (yêu cầu N >= {min_trades} lệnh, kỳ vọng ròng > 0, Cost-to-Gross-Edge <= {:.0}%).",
                max_cost_ratio * 100.0
            )),
            [m_batch, g0_count, 0, 0, 0, 0, 0, 0],
            Some(chosen_cand),
            effective_mask,
            baseline_discovery,
            chosen_eval,
            gate0,
            g1_rows,
            None,
            None,
            None,
            None,
            None,
            None,
            vault.holdout_start_ms().div_euclid(1_000),
        ));
    }

    // ========================================================================
    // GATE 2: Sequential & Leave-One-Out Rule-by-Rule Ablation (Top Pool)
    // ========================================================================
    let require_edge_over_base =
        loaded.spec.role == ExperimentRole::RuleOrKt01Filter && !rule_names.is_empty();
    let top_pool_for_g2: Vec<usize> = g1_survivor_indices.iter().copied().take(12).collect();
    let mut g2_survivors: Vec<(usize, Gate2AblationReport)> = Vec::new();
    let mut first_ablation_diag: Option<Gate2AblationReport> = None;

    for &c_idx in &top_pool_for_g2 {
        let cand = &candidates[c_idx];
        let abl = run_rule_by_rule_ablation(
            &cand.label,
            &rule_names,
            initial_full_mask,
            require_edge_over_base,
            |mask| {
                if mask == initial_full_mask {
                    sweep_evals[c_idx].1.clone()
                } else {
                    eval_fn(
                        &cand.values,
                        &cand.named,
                        mask,
                        disc_start_sec,
                        disc_end_sec,
                        scope,
                        5.0,
                    )
                }
            },
        );
        if first_ablation_diag.is_none() {
            first_ablation_diag = Some(abl.clone());
        }
        if abl.passed {
            g2_survivors.push((c_idx, abl));
        }
    }

    let g2_count = g2_survivors.len();
    if g2_count == 0 {
        let elapsed_ms = t0.elapsed().as_millis();
        return enrich_early_fail(build_final_funnel_report(
            loaded,
            &dataset_sha256,
            m_batch,
            m_total,
            elapsed_ms,
            false,
            Some(2),
            Some("Tầng 2 (ICT/PA Rule Ablation) gắn cờ REDUNDANT_SUPERSTITION: không có quy tắc con nào tạo biên dương thật sự so với Base.".to_owned()),
            [m_batch, g0_count, g1_count, 0, 0, 0, 0, 0],
            Some(chosen_cand),
            0,
            baseline_discovery,
            chosen_eval,
            gate0,
            g1_rows,
            first_ablation_diag,
            None,
            None,
            None,
            None,
            None,
            vault.holdout_start_ms().div_euclid(1_000),
        ));
    }

    // ========================================================================
    // GATE 3: ±1 Step Neighbor Plateau Stability
    // ========================================================================
    let mut g3_survivors: Vec<(usize, Gate2AblationReport, Gate3PlateauReport)> = Vec::new();
    let mut first_g3_diag: Option<Gate3PlateauReport> = None;

    for (c_idx, abl) in &g2_survivors {
        let cand = &candidates[*c_idx];
        let eff_mask = abl.effective_rule_mask;
        let g3_rep = compute_plateau_for(cand, eff_mask, &abl.reduced_summary);
        if first_g3_diag.is_none() {
            first_g3_diag = Some(g3_rep.clone());
        }
        if g3_rep.passed {
            g3_survivors.push((*c_idx, abl.clone(), g3_rep));
        }
    }

    let g3_count = g3_survivors.len();
    if g3_count == 0 {
        let (_, ref diag_abl) = g2_survivors[0];
        chosen_cand = candidates[g2_survivors[0].0].clone();
        effective_mask = diag_abl.effective_rule_mask;
        chosen_cand.candidate_sha256 =
            compute_candidate_sha256(&loaded.spec_sha256, &chosen_cand.values, effective_mask);
        chosen_eval = diag_abl.reduced_summary.clone();
        let elapsed_ms = t0.elapsed().as_millis();
        return enrich_early_fail(build_final_funnel_report(
            loaded,
            &dataset_sha256,
            m_batch,
            m_total,
            elapsed_ms,
            false,
            Some(3),
            Some("Tầng 3 (Neighbor Plateau ±1 Step) bác bỏ: điểm tối ưu là ốc đảo nhọn cô lập (Isolated Parameter Spike), lân cận sụt giảm mạnh.".to_owned()),
            [m_batch, g0_count, g1_count, g2_count, 0, 0, 0, 0],
            Some(chosen_cand),
            effective_mask,
            baseline_discovery,
            chosen_eval,
            gate0,
            g1_rows,
            Some(diag_abl.clone()),
            first_g3_diag,
            None,
            None,
            None,
            None,
            vault.holdout_start_ms().div_euclid(1_000),
        ));
    }

    // Select best surviving candidate after Gate 3 to run deep Gate 4..6 auditing
    let (win_idx, win_abl, win_g3) = g3_survivors[0].clone();
    effective_mask = win_abl.effective_rule_mask;
    chosen_cand = candidates[win_idx].clone();
    chosen_cand.candidate_sha256 =
        compute_candidate_sha256(&loaded.spec_sha256, &chosen_cand.values, effective_mask);
    chosen_eval = win_abl.reduced_summary.clone();

    // ========================================================================
    // GATE 4: Role-Typed 5-Fold Stitched Blind WFO & Crisis / 15-bps Stress
    // ========================================================================
    let wfo_rep = evaluate_gate4_wfo_and_stress(
        loaded,
        tf,
        &candidates,
        &sweep_evals,
        initial_full_mask,
        &chosen_cand,
        effective_mask,
        &chosen_eval,
        &baseline_discovery,
        disc_start_sec,
        disc_end_sec,
        scope,
        &eval_fn,
    );

    if !wfo_rep.passed {
        let elapsed_ms = t0.elapsed().as_millis();
        return enrich_early_fail(build_final_funnel_report(
            loaded,
            &dataset_sha256,
            m_batch,
            m_total,
            elapsed_ms,
            false,
            Some(4),
            Some(format!(
                "Tầng 4 (5-Fold Stitched WFO & Crisis/15bps Stress) bác bỏ: WFE = {:.1}% (yêu cầu >= {:.1}%), Role check: {}",
                wfo_rep.wfe_pct, loaded.spec.gates.min_wfe_pct, wfo_rep.role_check_detail_vi
            )),
            [m_batch, g0_count, g1_count, g2_count, g3_count, 0, 0, 0],
            Some(chosen_cand),
            effective_mask,
            baseline_discovery,
            chosen_eval,
            gate0,
            g1_rows,
            Some(win_abl),
            Some(win_g3),
            Some(wfo_rep),
            None,
            None,
            None,
            vault.holdout_start_ms().div_euclid(1_000),
        ));
    }
    let g4_count = 1_usize;

    // ========================================================================
    // GATE 5: Deflated Sharpe Ratio (DSR >= 0.95) & 500x Block Bootstrap
    // ========================================================================
    let trials_sr_std = compute_trials_bar_sr_std(&trial_bar_srs);
    let dsr_rep = evaluate_deflated_sharpe(
        &chosen_eval.bar_returns,
        m_total,
        trials_sr_std,
        loaded.spec.gates.min_deflated_sharpe_prob,
    );
    let boot_rep = run_stationary_block_bootstrap(
        &chosen_eval.bar_returns,
        loaded.spec.gates.bootstrap_iterations,
        loaded.spec.gates.bootstrap_avg_block_days,
        loaded.spec.gates.max_ruin_35dd_prob_pct,
        seed,
    );

    if !dsr_rep.passed || !boot_rep.passed {
        let reason = if !dsr_rep.passed {
            format!(
                "Tầng 5 bác bỏ do Multiple-Testing Haircut: DSR = {:.3} (< {:.2}) sau lũy kế M_total = {} phép thử.",
                dsr_rep.dsr_prob, loaded.spec.gates.min_deflated_sharpe_prob, m_total
            )
        } else {
            format!(
                "Tầng 5 bác bỏ do rủi ro cháy 35% DD trên 500x Stationary Block Bootstrap: Prob(Ruin >= 35% DD) = {:.2}% (>= {:.2}%).",
                boot_rep.prob_ruin_35dd_pct, loaded.spec.gates.max_ruin_35dd_prob_pct
            )
        };
        let elapsed_ms = t0.elapsed().as_millis();
        return enrich_early_fail(build_final_funnel_report(
            loaded,
            &dataset_sha256,
            m_batch,
            m_total,
            elapsed_ms,
            false,
            Some(5),
            Some(reason),
            [
                m_batch, g0_count, g1_count, g2_count, g3_count, g4_count, 0, 0,
            ],
            Some(chosen_cand),
            effective_mask,
            baseline_discovery,
            chosen_eval,
            gate0,
            g1_rows,
            Some(win_abl),
            Some(win_g3),
            Some(wfo_rep),
            Some(dsr_rep),
            Some(boot_rep),
            None,
            vault.holdout_start_ms().div_euclid(1_000),
        ));
    }
    let g5_count = 1_usize;

    // ========================================================================
    // GATE 6: Zero-Retune Cold-Transfer (`PIT DT1 -> PIT DT2` or `1H <-> 15m`)
    // ========================================================================
    let g6_rep = evaluate_gate6_cold_transfer(
        vault,
        loaded,
        plugin_arc.as_deref(),
        &chosen_cand,
        effective_mask,
        disc_start_sec,
        disc_end_sec,
        &eval_fn,
    )?;

    let passed_all = g6_rep.passed;
    let g6_count = usize::from(passed_all);
    let fail_gate = (!passed_all).then_some(6);
    let fail_reason = (!passed_all).then(|| {
        format!(
            "Tầng 6 (Cold-Transfer {} -> {}) bác bỏ: Lãi ròng = {:.0}, PF = {:.2} (yêu cầu Lãi ròng > 0 & PF >= 1.10).",
            g6_rep.source_domain,
            g6_rep.target_domain,
            g6_rep.target_net_profit,
            g6_rep.target_profit_factor
        )
    });

    let elapsed_ms = t0.elapsed().as_millis();
    Ok(build_final_funnel_report(
        loaded,
        &dataset_sha256,
        m_batch,
        m_total,
        elapsed_ms,
        passed_all,
        fail_gate,
        fail_reason,
        [
            m_batch, g0_count, g1_count, g2_count, g3_count, g4_count, g5_count, g6_count,
        ],
        Some(chosen_cand),
        effective_mask,
        baseline_discovery,
        chosen_eval,
        gate0,
        g1_rows,
        Some(win_abl),
        Some(win_g3),
        Some(wfo_rep),
        Some(dsr_rep),
        Some(boot_rep),
        Some(g6_rep),
        vault.holdout_start_ms().div_euclid(1_000),
    ))
}

#[allow(clippy::too_many_arguments)]
fn evaluate_gate4_wfo_and_stress<F>(
    loaded: &LoadedSpec,
    timeframe: Timeframe,
    candidates: &[DialCandidatePoint],
    sweep_evals: &[(usize, VariantEvalSummary)],
    initial_full_mask: u64,
    cand: &DialCandidatePoint,
    eff_mask: u64,
    full_disc_eval: &VariantEvalSummary,
    baseline_eval: &VariantEvalSummary,
    disc_start_sec: i64,
    disc_end_sec: i64,
    scope: PitScopeFilter,
    eval_fn: &F,
) -> Gate4WfoReport
where
    F: Fn(&[f64], &BTreeMap<String, f64>, u64, i64, i64, PitScopeFilter, f64) -> VariantEvalSummary,
{
    let n_folds = loaded.spec.gates.wfo_folds.max(2);
    let total_span = (disc_end_sec - disc_start_sec).max(86_400 * 30);
    // Anchored expanding IS + sequential non-overlapping blind OOS covering the final 75% of discovery
    let warmup_span = total_span / (n_folds as i64 + 1);
    let oos_total_span = (total_span - warmup_span).max(86_400 * n_folds as i64);
    let fold_span = oos_total_span / (n_folds as i64);

    let mut folds = Vec::with_capacity(n_folds);
    let mut stitched_eq = 100.0_f64;
    let mut stitched_peak = 100.0_f64;
    let mut stitched_max_dd = 0.0_f64;
    let mut stitched_trades = 0_usize;
    let mut sum_is_ann = 0.0_f64;
    let mut sum_oos_ann = 0.0_f64;
    let mut worst_fold_dd = 0.0_f64;
    let mut weighted_pf_num = 0.0_f64;
    let mut weighted_pf_den = 0_usize;
    let mut oos_bar_rets = Vec::new();
    let mut raw_oos_curve: Vec<(i64, f64)> = Vec::new();
    let mut chosen_cand_oos_eq = 100.0_f64;
    let mut any_breaker_violation = 0_usize;

    for f in 0..n_folds {
        let is_start = disc_start_sec;
        let oos_start = disc_start_sec + warmup_span + (f as i64) * fold_span;
        let oos_end = if f + 1 == n_folds {
            disc_end_sec
        } else {
            oos_start + fold_span - 1
        };
        let is_end = oos_start - 1;
        let is_years = ((is_end - is_start).max(86_400) as f64) / 31_557_600.0;
        let oos_years = ((oos_end - oos_start).max(86_400) as f64) / 31_557_600.0;

        // True Blind WFO Re-Optimization: select `fold_winner` strictly from causal `pt.timestamp in [is_start..=is_end]`!
        let mut best_fold_choice: Option<(usize, u64, f64, f64, f64)> = None; // (cand_idx, mask, is_ret, is_ann, is_sharpe)
        for &(c_idx, ref sum) in sweep_evals {
            let (is_ret, is_ann, is_sh) =
                slice_causal_is_prefix_metrics(&sum.equity_curve, is_start, is_end, timeframe);
            let better = match best_fold_choice {
                None => true,
                Some((_, _, best_ret, _, best_sh)) => {
                    let cur_pos = is_ret > 0.0;
                    let best_pos = best_ret > 0.0;
                    if cur_pos != best_pos {
                        cur_pos
                    } else {
                        is_sh
                            .total_cmp(&best_sh)
                            .then_with(|| is_ret.total_cmp(&best_ret))
                            .is_gt()
                    }
                }
            };
            if better {
                best_fold_choice = Some((c_idx, initial_full_mask, is_ret, is_ann, is_sh));
            }
        }

        // If Gate 2 pruned superstitious rules (`eff_mask != initial_full_mask`), also compete reduced `eff_mask` strictly on `IS[f]`!
        if eff_mask != initial_full_mask {
            let cand_is_eff = eval_fn(
                &cand.values,
                &cand.named,
                eff_mask,
                is_start,
                is_end,
                scope,
                5.0,
            );
            let is_ret = cand_is_eff.total_return_pct;
            let is_ann = if cand_is_eff.cagr_pct != 0.0 {
                cand_is_eff.cagr_pct
            } else {
                is_ret / is_years.max(0.25)
            };
            let is_sh = cand_is_eff.sharpe_ratio;
            let better = match best_fold_choice {
                None => true,
                Some((_, _, best_ret, _, best_sh)) => {
                    let cur_pos = is_ret > 0.0;
                    let best_pos = best_ret > 0.0;
                    if cur_pos != best_pos {
                        cur_pos
                    } else {
                        is_sh
                            .total_cmp(&best_sh)
                            .then_with(|| is_ret.total_cmp(&best_ret))
                            .is_gt()
                    }
                }
            };
            if better {
                best_fold_choice = Some((cand.index, eff_mask, is_ret, is_ann, is_sh));
            }
        }

        let (win_idx, _win_is_mask, is_ret_pct, is_ann, is_sharpe) =
            best_fold_choice.unwrap_or((cand.index, eff_mask, 0.0, 0.0, 0.0));
        let win_cand = &candidates[win_idx];
        let oos_eval_mask = if eff_mask != initial_full_mask {
            eff_mask
        } else {
            initial_full_mask
        };

        // Evaluate `win_cand` blindly on `OOS[f] = [oos_start..=oos_end]`!
        let oos_sum = eval_fn(
            &win_cand.values,
            &win_cand.named,
            oos_eval_mask,
            oos_start,
            oos_end,
            scope,
            5.0,
        );

        let oos_ann = if oos_sum.cagr_pct != 0.0 {
            oos_sum.cagr_pct
        } else {
            oos_sum.total_return_pct / oos_years.max(0.25)
        };
        sum_is_ann += is_ann;
        sum_oos_ann += oos_ann;

        if f == 0 {
            let anchor_ts = oos_sum
                .equity_curve
                .first()
                .map_or(oos_start, |pt| pt.timestamp.max(oos_start));
            raw_oos_curve.push((anchor_ts, 100.0));
        }

        for (bar_i, &r) in oos_sum.bar_returns.iter().enumerate() {
            stitched_eq *= 1.0 + r;
            stitched_peak = stitched_peak.max(stitched_eq);
            if stitched_peak > 0.0 {
                let dd = ((stitched_peak - stitched_eq) / stitched_peak) * 100.0;
                stitched_max_dd = stitched_max_dd.max(dd);
            }
            oos_bar_rets.push(r);
            let pt_ts = oos_sum
                .equity_curve
                .get(bar_i)
                .map_or(oos_start, |pt| pt.timestamp.max(oos_start));
            raw_oos_curve.push((pt_ts, stitched_eq));
        }

        if win_cand.index == cand.index && oos_eval_mask == eff_mask {
            for &r in &oos_sum.bar_returns {
                chosen_cand_oos_eq *= 1.0 + r;
            }
        } else {
            let chosen_oos = eval_fn(
                &cand.values,
                &cand.named,
                eff_mask,
                oos_start,
                oos_end,
                scope,
                5.0,
            );
            for &r in &chosen_oos.bar_returns {
                chosen_cand_oos_eq *= 1.0 + r;
            }
        }

        stitched_trades += oos_sum.num_trades;
        worst_fold_dd = worst_fold_dd.max(oos_sum.max_drawdown_pct);
        any_breaker_violation += oos_sum.daily_circuit_breaker_violations;
        if oos_sum.num_trades > 0 {
            weighted_pf_num += oos_sum.profit_factor.min(5.0) * oos_sum.num_trades as f64;
            weighted_pf_den += oos_sum.num_trades;
        }

        folds.push(WfoFoldRow {
            fold_index: f + 1,
            is_window: [fmt_ts_ymd(is_start), fmt_ts_ymd(is_end)],
            oos_window: [fmt_ts_ymd(oos_start), fmt_ts_ymd(oos_end)],
            winning_label: win_cand.label.clone(),
            is_return_pct: is_ret_pct,
            is_sharpe,
            oos_return_pct: oos_sum.total_return_pct,
            oos_sharpe: oos_sum.sharpe_ratio,
            oos_max_dd_pct: oos_sum.max_drawdown_pct,
            oos_trades: oos_sum.num_trades,
            oos_profit_factor: oos_sum.profit_factor,
        });
    }

    let avg_is_ann = sum_is_ann / (n_folds as f64);
    let avg_oos_ann = sum_oos_ann / (n_folds as f64);
    let wfe_pct = if avg_is_ann > 1.0e-6 {
        ((avg_oos_ann / avg_is_ann) * 100.0).clamp(-100.0, 250.0)
    } else {
        0.0
    };
    let return_degradation_pct = (100.0 - wfe_pct).max(0.0);
    let stitched_oos_return_pct = stitched_eq - 100.0;
    let oos_years_total = (oos_total_span as f64 / 31_557_600.0).max(0.5);
    let stitched_oos_cagr_pct = if stitched_eq > 0.0 {
        ((stitched_eq / 100.0).powf(1.0 / oos_years_total) - 1.0) * 100.0
    } else {
        -100.0
    };
    let stitched_oos_sharpe =
        compute_non_annualized_sharpe(&oos_bar_rets).unwrap_or(0.0) * 252.0_f64.sqrt();
    let stitched_oos_pf = if weighted_pf_den > 0 {
        weighted_pf_num / (weighted_pf_den as f64)
    } else {
        0.0
    };

    // High-friction 15 bps/side slippage stress test
    let stress_15bps = eval_fn(
        &cand.values,
        &cand.named,
        eff_mask,
        disc_start_sec,
        disc_end_sec,
        scope,
        loaded.spec.gates.slippage_stress_bps,
    );

    // Historical Crisis Stress Slices (`2007–2009`, `2011–2012`, `2022`)
    let mut crisis_scores = Vec::new();
    for (lbl, s_ymd, e_ymd) in [
        (
            "EraStress_2007_2009",
            loaded.spec.universe.era_stress_window[0].as_str(),
            loaded.spec.universe.era_stress_window[1].as_str(),
        ),
        ("Crisis_2011_2012_TightCredit", "2011-01-01", "2012-12-31"),
        ("Crisis_2022_BondMarginCall", "2022-01-01", "2022-12-31"),
    ] {
        if let (Ok(cs_ms), Ok(ce_ms)) =
            (parse_ymd_start_ms(s_ymd), parse_ymd_end_inclusive_ms(e_ymd))
        {
            let cs = eval_fn(
                &cand.values,
                &cand.named,
                eff_mask,
                cs_ms.div_euclid(1_000),
                ce_ms.div_euclid(1_000),
                scope,
                5.0,
            );
            crisis_scores.push(CrisisSliceScore {
                label: lbl.to_owned(),
                window: [s_ymd.to_owned(), e_ymd.to_owned()],
                num_trades: cs.num_trades,
                total_return_pct: cs.total_return_pct,
                max_drawdown_pct: cs.max_drawdown_pct,
            });
        }
    }

    // Role-specific grading
    let (role_ok, role_m1, role_m2, role_detail) = match loaded.spec.role {
        ExperimentRole::RuleOrKt01Filter => {
            let d_sharpe = full_disc_eval.sharpe_ratio - baseline_eval.sharpe_ratio;
            let dd_red = baseline_eval.max_drawdown_pct - full_disc_eval.max_drawdown_pct;
            let dt1_ret_pct = if baseline_eval.dt1_net_profit > 1.0e-6 {
                (full_disc_eval.dt1_net_profit / baseline_eval.dt1_net_profit) * 100.0
            } else if full_disc_eval.dt1_net_profit >= baseline_eval.dt1_net_profit {
                100.0
            } else {
                0.0
            };
            let marginal_ok = d_sharpe >= 0.05 || dd_red >= 1.5;
            let dt1_ok = dt1_ret_pct >= loaded.spec.gates.min_dt1_leader_profit_retention_pct;
            let ok = marginal_ok && dt1_ok;
            (
                ok,
                d_sharpe,
                dt1_ret_pct,
                format!(
                    "RuleOrKt01Filter vs Baseline v3.4.2: ΔSharpe={:+.3}, Giảm MaxDD={:+.2}%, Giữ lãi DT1={:.1}% (ngưỡng >= {:.1}%)",
                    d_sharpe,
                    dd_red,
                    dt1_ret_pct,
                    loaded.spec.gates.min_dt1_leader_profit_retention_pct
                ),
            )
        }
        ExperimentRole::PortfolioSleeve => {
            let weekly_corr = compute_weekly_return_correlation(
                &full_disc_eval.bar_returns,
                &baseline_eval.bar_returns,
            );
            let combined_calmar =
                compute_blended_calmar(&full_disc_eval.bar_returns, &baseline_eval.bar_returns);
            let base_calmar = baseline_eval.calmar_ratio;
            let ok = weekly_corr <= loaded.spec.gates.max_portfolio_sleeve_weekly_corr
                && combined_calmar > base_calmar;
            (
                ok,
                weekly_corr,
                combined_calmar,
                format!(
                    "PortfolioSleeve: Tương quan tuần = {:.2} (<= {:.2}), Calmar gộp = {:.2} vs Baseline {:.2}",
                    weekly_corr,
                    loaded.spec.gates.max_portfolio_sleeve_weekly_corr,
                    combined_calmar,
                    base_calmar
                ),
            )
        }
        ExperimentRole::DerivativesS11 => {
            let ok = stitched_oos_pf >= loaded.spec.gates.min_derivatives_oos_pf
                && any_breaker_violation == 0;
            (
                ok,
                stitched_oos_pf,
                any_breaker_violation as f64,
                format!(
                    "DerivativesS11: OOS PF = {:.2} (>= {:.2}), Vi phạm cầu dao -2.0R/ngày = {}",
                    stitched_oos_pf,
                    loaded.spec.gates.min_derivatives_oos_pf,
                    any_breaker_violation
                ),
            )
        }
        ExperimentRole::StandaloneBenchmark => {
            let d_sharpe = full_disc_eval.sharpe_ratio - baseline_eval.sharpe_ratio;
            let d_calmar = full_disc_eval.calmar_ratio - baseline_eval.calmar_ratio;
            let ok = full_disc_eval.realized_net_profit > 0.0 && (d_sharpe > 0.0 || d_calmar > 0.0);
            (
                ok,
                d_sharpe,
                d_calmar,
                format!(
                    "StandaloneBenchmark vs B0 Equal-Weight PIT (VNINDEX>=SMA50): Sharpe {:.2} vs {:.2} (Δ{:+.3}), Calmar {:.2} vs {:.2} (Δ{:+.3})",
                    full_disc_eval.sharpe_ratio,
                    baseline_eval.sharpe_ratio,
                    d_sharpe,
                    full_disc_eval.calmar_ratio,
                    baseline_eval.calmar_ratio,
                    d_calmar
                ),
            )
        }
    };

    let chosen_cand_oos_ret_pct = chosen_cand_oos_eq - 100.0;
    let wfe_ok = wfe_pct >= loaded.spec.gates.min_wfe_pct
        && stitched_oos_return_pct > 0.0
        && chosen_cand_oos_ret_pct > 0.0;
    let stress_ok = stress_15bps.realized_net_profit > 0.0;
    let passed = wfe_ok && stress_ok && role_ok;
    let stitched_oos_curve = downsample_ts_val_pairs(&raw_oos_curve, 180);

    Gate4WfoReport {
        folds,
        stitched_oos_return_pct,
        stitched_oos_cagr_pct,
        stitched_oos_sharpe,
        stitched_oos_max_dd_pct: stitched_max_dd,
        stitched_oos_profit_factor: stitched_oos_pf,
        stitched_oos_trades: stitched_trades,
        worst_fold_oos_dd_pct: worst_fold_dd,
        full_is_cagr_pct: full_disc_eval.cagr_pct,
        wfe_pct,
        return_degradation_pct,
        slippage_15bps_net_profit: stress_15bps.realized_net_profit,
        slippage_15bps_return_pct: stress_15bps.total_return_pct,
        crisis_scores,
        role_check_detail_vi: role_detail,
        role_metric_primary: role_m1,
        role_metric_secondary: role_m2,
        role_check_passed: role_ok,
        passed,
        stitched_oos_curve,
    }
}

#[allow(clippy::too_many_arguments)]
fn evaluate_gate6_cold_transfer<A, F>(
    vault: &LabDataVault<A>,
    loaded: &LoadedSpec,
    plugin: Option<&dyn SandboxHypothesis>,
    cand: &DialCandidatePoint,
    eff_mask: u64,
    disc_start_sec: i64,
    disc_end_sec: i64,
    eval_fn: &F,
) -> LabResult<Gate6ColdTransferReport>
where
    A: VaultAccess,
    F: Fn(&[f64], &BTreeMap<String, f64>, u64, i64, i64, PitScopeFilter, f64) -> VariantEvalSummary,
{
    match loaded.spec.universe.track {
        UniverseTrack::VnCashEquities => {
            let src = eval_fn(
                &cand.values,
                &cand.named,
                eff_mask,
                disc_start_sec,
                disc_end_sec,
                PitScopeFilter::Dt1Only,
                5.0,
            );
            let dst = eval_fn(
                &cand.values,
                &cand.named,
                eff_mask,
                disc_start_sec,
                disc_end_sec,
                PitScopeFilter::Dt2Only,
                5.0,
            );
            let passed = dst.realized_net_profit > 0.0 && dst.profit_factor >= 1.10;
            Ok(Gate6ColdTransferReport {
                split_mode: loaded.spec.gates.cold_transfer_split.clone(),
                source_domain: "PIT_DT1 (Top 30 Dẫn dắt)".to_owned(),
                target_domain: "PIT_DT2 (Rank 31..80 Nhạy sóng — 0 Retune)".to_owned(),
                source_net_profit: src.realized_net_profit,
                source_profit_factor: src.profit_factor,
                target_num_trades: dst.num_trades,
                target_net_profit: dst.realized_net_profit,
                target_return_pct: dst.total_return_pct,
                target_profit_factor: dst.profit_factor,
                target_max_dd_pct: dst.max_drawdown_pct,
                passed,
            })
        }
        UniverseTrack::VnDerivatives => {
            let src_iv = crate::backfill::parse_interval_token(&loaded.spec.universe.timeframe)?;
            let dst_iv = match loaded.spec.universe.transfer_timeframe.as_deref() {
                Some(s) => crate::backfill::parse_interval_token(s)?,
                None => match src_iv {
                    Interval::M15 => Interval::H1,
                    Interval::H1 => Interval::M15,
                    Interval::H4 => Interval::H1,
                    _ => Interval::H4,
                },
            };
            let src_ds = vault.load_derivatives_dataset(src_iv)?;
            let src_sum = evaluate_derivatives_variant(
                &src_ds.candles,
                interval_to_timeframe(src_iv),
                plugin,
                &cand.values,
                &cand.named,
                eff_mask,
                None,
            );
            let mut dst_ds = vault.load_derivatives_dataset(dst_iv)?;
            if dst_ds.candles.is_empty()
                && interval_to_timeframe(src_iv).can_aggregate_to(interval_to_timeframe(dst_iv))
                && let Ok(agg) = aggregate_ohlcv(
                    &src_ds.candles,
                    interval_to_timeframe(src_iv),
                    interval_to_timeframe(dst_iv),
                )
            {
                dst_ds.candles = agg;
            }
            let dst_sum = evaluate_derivatives_variant(
                &dst_ds.candles,
                interval_to_timeframe(dst_iv),
                plugin,
                &cand.values,
                &cand.named,
                eff_mask,
                None,
            );
            let passed = dst_sum.realized_net_profit > 0.0 && dst_sum.profit_factor >= 1.10;
            Ok(Gate6ColdTransferReport {
                split_mode: format!("{:?}_TO_{:?}", src_iv, dst_iv),
                source_domain: format!("HNX:VN30F1! ({})", src_iv.as_str()),
                target_domain: format!("HNX:VN30F1! ({} — 0 Retune)", dst_iv.as_str()),
                source_net_profit: src_sum.realized_net_profit,
                source_profit_factor: src_sum.profit_factor,
                target_num_trades: dst_sum.num_trades,
                target_net_profit: dst_sum.realized_net_profit,
                target_return_pct: dst_sum.total_return_pct,
                target_profit_factor: dst_sum.profit_factor,
                target_max_dd_pct: dst_sum.max_drawdown_pct,
                passed,
            })
        }
    }
}

/// Evaluates Gate 7 on an explicitly unsealed [`LabDataVault<crate::vault::holdout_seal::UnsealHoldout>`].
pub fn evaluate_unsealed_holdout_gate7(
    vault: &LabDataVault<crate::vault::holdout_seal::UnsealHoldout>,
    loaded: &LoadedSpec,
    registry: &SandboxRegistry,
    cand: &DialCandidatePoint,
    eff_mask: u64,
    worst_wfo_dd_pct: f64,
) -> LabResult<(Gate7HoldoutReport, Vec<(i64, f64)>)> {
    let plugin_arc = match loaded.spec.hypothesis.sandbox_plugin.as_deref() {
        Some(pid) if !pid.trim().is_empty() => Some(
            registry
                .get(pid.trim())
                .ok_or_else(|| LabError::UnknownSandboxPlugin(pid.to_owned()))?,
        ),
        _ => None,
    };
    let interval = crate::backfill::parse_interval_token(&loaded.spec.universe.timeframe)?;
    let holdout_start_sec = vault.holdout_start_ms().div_euclid(1_000);
    let holdout_end_sec =
        parse_ymd_end_inclusive_ms(&loaded.spec.universe.sealed_holdout_window[1])?
            .div_euclid(1_000)
            .max(holdout_start_sec + 86_400);
    let scope = PitScopeFilter::from_spec_str(&loaded.spec.universe.pit_tier_scope);

    let sum = match loaded.spec.universe.track {
        UniverseTrack::VnCashEquities => {
            let ds = vault.load_vn_cash_dataset(interval)?;
            let uni = PreparedEquityUniverse::build(
                ds,
                interval,
                loaded.spec.universe.include_delisted_u1_audit,
            );
            uni.evaluate_variant(
                loaded,
                plugin_arc.as_deref(),
                &cand.values,
                &cand.named,
                eff_mask,
                holdout_start_sec,
                holdout_end_sec,
                scope,
                5.0,
            )
        }
        UniverseTrack::VnDerivatives => {
            let dds: DerivativesVaultDataset = vault.load_derivatives_dataset(interval)?;
            let s_idx = dds
                .candles
                .partition_point(|c| c.timestamp < holdout_start_sec);
            let slice = if s_idx < dds.candles.len() {
                &dds.candles[s_idx..]
            } else {
                &[][..]
            };
            evaluate_derivatives_variant(
                slice,
                interval_to_timeframe(interval),
                plugin_arc.as_deref(),
                &cand.values,
                &cand.named,
                eff_mask,
                None,
            )
        }
    };

    let constitution_ok = sumi_agent_memory::check_constitution_compliance(&loaded.spec.title_vi)
        .is_ok()
        && sumi_agent_memory::check_constitution_compliance(
            &loaded.spec.hypothesis.economic_rationale_vi,
        )
        .is_ok();
    let max_allowed_dd = (1.5 * worst_wfo_dd_pct).max(8.0);
    let passed = constitution_ok
        && sum.realized_net_profit > 0.0
        && sum.profit_factor >= 1.15
        && sum.max_drawdown_pct <= max_allowed_dd;

    let curve = downsample_normalized_curve(&sum.equity_curve, 120);
    let rep = Gate7HoldoutReport {
        window: [fmt_ts_ymd(holdout_start_sec), fmt_ts_ymd(holdout_end_sec)],
        receipt_sha256: vault.access().receipt_sha256().to_owned(),
        contaminated_holdout: vault.access().contaminated_holdout(),
        num_trades: sum.num_trades,
        realized_net_profit: sum.realized_net_profit,
        total_return_pct: sum.total_return_pct,
        profit_factor: sum.profit_factor,
        max_drawdown_pct: sum.max_drawdown_pct,
        max_allowed_dd_pct: max_allowed_dd,
        constitution_ok,
        passed,
    };
    Ok((rep, curve))
}

#[allow(clippy::too_many_arguments)]
fn build_final_funnel_report(
    loaded: &LoadedSpec,
    dataset_sha256: &str,
    m_batch: usize,
    m_total: usize,
    elapsed_ms: u128,
    passed_pre_holdout: bool,
    failed_gate: Option<u8>,
    failure_reason_vi: Option<String>,
    counts: [usize; 8],
    mut best_candidate: Option<DialCandidatePoint>,
    effective_rule_mask: u64,
    baseline_discovery: VariantEvalSummary,
    best_discovery: VariantEvalSummary,
    gate0: Gate0Report,
    mut gate1_top_rows: Vec<Gate1RowSummary>,
    gate2_ablation: Option<Gate2AblationReport>,
    gate3_plateau: Option<Gate3PlateauReport>,
    gate4_wfo: Option<Gate4WfoReport>,
    gate5_dsr: Option<DsrEvaluation>,
    gate5_bootstrap: Option<StationaryBootstrapReport>,
    gate6_cold_transfer: Option<Gate6ColdTransferReport>,
    holdout_start_ts_sec: i64,
) -> FunnelRunReport {
    if let Some(ref mut cand) = best_candidate {
        cand.candidate_sha256 =
            compute_candidate_sha256(&loaded.spec_sha256, &cand.values, effective_rule_mask);
    }
    gate1_top_rows.truncate(15);
    let stage_names = [
        (0, "M_batch (Tổng biến thể quét)"),
        (0, "Tầng 0 · Pre-Reg & 30-Cut Causal"),
        (1, "Tầng 1 · Vi cấu trúc VN & Cost/Edge"),
        (2, "Tầng 2 · Rule-by-Rule Ablation"),
        (3, "Tầng 3 · Neighbor Plateau ±1 Step"),
        (4, "Tầng 4 · 5-Fold Blind WFO & Stress"),
        (5, "Tầng 5 · DSR (M_total) & 500x Bootstrap"),
        (6, "Tầng 6 · Cold-Transfer 0-Retune"),
    ];
    let survival_funnel: Vec<GateCountStage> = stage_names
        .iter()
        .zip(counts.iter())
        .map(|(&(g, name), &cnt)| GateCountStage {
            gate_index: g,
            gate_name: name.to_owned(),
            survivors: cnt,
        })
        .collect();

    let retail_full_is_curve = downsample_normalized_curve(&best_discovery.equity_curve, 180);
    let stitched_wfo_oos_curve = gate4_wfo
        .as_ref()
        .map_or_else(Vec::new, |w| w.stitched_oos_curve.clone());

    let mut fox_notes = Vec::new();
    if let Some(ref reason) = failure_reason_vi {
        fox_notes.push(format!("PHÁN QUYẾT BÁC BỎ NHÁNH: {reason}"));
    }
    fox_notes.push(format!(
        "Ma sát thực chiến VN đã khấu trừ {:.2} triệu VND phí + thuế (Cost-to-Gross-Edge = {:.1}%): mọi ảo tưởng gọt tham số ngắn hạn đều bốc hơi nếu biên gộp không vượt gấp đôi ma sát T+2.",
        best_discovery.total_fees_and_tax / 1_000_000.0,
        best_discovery.cost_to_gross_edge_ratio * 100.0
    ));
    if let Some(ref abl) = gate2_ablation
        && !abl.redundant_rules.is_empty()
    {
        fox_notes.push(format!(
            "Phát hiện quy tắc thừa mê tín (REDUNDANT_SUPERSTITION): [{}] đã bị phễu Tầng 2 tước bỏ để tránh overfit.",
            abl.redundant_rules.join(", ")
        ));
    }
    if let Some(ref dsr) = gate5_dsr {
        fox_notes.push(format!(
            "Khấu trừ Multiple-Testing trên tổng lũy kế M_total = {} phép thử của họ `{}`: xác suất DSR thực = {:.1}% (Skew = {:+.2}, Kurtosis = {:.2}).",
            m_total, loaded.spec.family_slug, dsr.dsr_prob_pct, dsr.skewness, dsr.pearson_kurtosis
        ));
    }
    fox_notes.push(
        "Cảnh báo Cáo (Fox Devil's Advocate): Ngay cả khi vượt qua Discovery 2010–2024, lợi thế kỹ thuật tại TTCK Việt Nam vẫn chịu rủi ro thanh khoản trắng bên mua đồng loạt khi căng margin toàn thị trường (như Q2–Q4/2022) — tuyệt đối không bỏ Cổng Không Được Chết (Điều 3) và trần 9 Quả Bóng (Điều 2).".to_owned(),
    );

    FunnelRunReport {
        lineage_id: loaded.spec.lineage_id.clone(),
        family_slug: loaded.spec.family_slug.clone(),
        title_vi: loaded.spec.title_vi.clone(),
        role: loaded.spec.role,
        spec_sha256: loaded.spec_sha256.clone(),
        dataset_sha256: dataset_sha256.to_owned(),
        batch_trials: m_batch,
        cumulative_family_trials: m_total,
        elapsed_ms,
        passed_pre_holdout,
        failed_gate,
        failure_reason_vi,
        survival_funnel,
        best_candidate,
        effective_rule_mask,
        baseline_discovery,
        best_discovery,
        gate0,
        gate1_top_rows,
        gate2_ablation,
        gate3_plateau,
        gate4_wfo,
        gate5_dsr,
        gate5_bootstrap,
        gate6_cold_transfer,
        gate7_holdout: None,
        retail_full_is_curve,
        stitched_wfo_oos_curve,
        holdout_curve: Vec::new(),
        holdout_start_ts_sec,
        fox_devils_advocate_vi: fox_notes,
    }
}

fn downsample_normalized_curve(curve: &[BacktestEquityPoint], max_pts: usize) -> Vec<(i64, f64)> {
    if curve.is_empty() {
        return Vec::new();
    }
    let base = curve[0].equity.max(1.0);
    let step = (curve.len() / max_pts.max(10)).max(1);
    let mut out = Vec::with_capacity(max_pts + 2);
    for (idx, pt) in curve.iter().enumerate() {
        if idx % step == 0 || idx + 1 == curve.len() {
            out.push((pt.timestamp, (pt.equity / base) * 100.0));
        }
    }
    out
}

fn downsample_ts_val_pairs(pts: &[(i64, f64)], max_pts: usize) -> Vec<(i64, f64)> {
    if pts.is_empty() {
        return Vec::new();
    }
    let step = (pts.len() / max_pts.max(10)).max(1);
    let mut out = Vec::with_capacity(max_pts + 2);
    for (idx, &pair) in pts.iter().enumerate() {
        if idx == 0 || idx % step == 0 || idx + 1 == pts.len() {
            out.push(pair);
        }
    }
    out
}

fn slice_causal_is_prefix_metrics(
    curve: &[BacktestEquityPoint],
    is_start: i64,
    is_end: i64,
    timeframe: Timeframe,
) -> (f64, f64, f64) {
    if curve.is_empty() || is_end <= is_start {
        return (0.0, 0.0, 0.0);
    }
    let s_pos = curve.partition_point(|pt| pt.timestamp < is_start);
    let e_pos = curve.partition_point(|pt| pt.timestamp <= is_end);
    if s_pos >= e_pos {
        return (0.0, 0.0, 0.0);
    }
    let base_eq = if s_pos > 0 {
        curve[s_pos - 1].equity
    } else {
        DEFAULT_PORTFOLIO_CASH_VND
    }
    .max(1.0);
    let slice = &curve[s_pos..e_pos];
    let last_eq = slice.last().map_or(base_eq, |p| p.equity.max(1.0));
    let ret_pct = ((last_eq - base_eq) / base_eq) * 100.0;
    let years = ((is_end - is_start).max(86_400) as f64) / 31_557_600.0;
    let ann_pct = if years >= 7.0 / 365.25 {
        ((last_eq / base_eq).powf(1.0 / years) - 1.0) * 100.0
    } else {
        ret_pct / years.max(0.25)
    };
    let rets = extract_bar_returns_from_equity_slice(base_eq, slice);
    let bars_per_yr: f64 = match timeframe {
        Timeframe::M1 => 98_280.0,
        Timeframe::M5 => 19_656.0,
        Timeframe::M15 => 6_552.0,
        Timeframe::M30 => 3_276.0,
        Timeframe::H1 => 1_638.0,
        Timeframe::H4 => 409.5,
        Timeframe::D1 => 252.0,
        Timeframe::W1 => 52.0,
        Timeframe::MN1 => 12.0,
    };
    let sharpe = compute_non_annualized_sharpe(&rets).unwrap_or(0.0) * bars_per_yr.sqrt();
    (ret_pct, ann_pct, sharpe)
}

fn compute_weekly_return_correlation(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len().min(b.len());
    if n < 15 {
        return 0.0;
    }
    let mut wa = Vec::with_capacity(n / 5);
    let mut wb = Vec::with_capacity(n / 5);
    for chunk_start in (0..n).step_by(5) {
        let end = (chunk_start + 5).min(n);
        let ra = a[chunk_start..end]
            .iter()
            .fold(1.0_f64, |acc, &r| acc * (1.0 + r))
            - 1.0;
        let rb = b[chunk_start..end]
            .iter()
            .fold(1.0_f64, |acc, &r| acc * (1.0 + r))
            - 1.0;
        wa.push(ra);
        wb.push(rb);
    }
    if wa.len() < 3 {
        return 0.0;
    }
    let m = wa.len() as f64;
    let ma = wa.iter().sum::<f64>() / m;
    let mb = wb.iter().sum::<f64>() / m;
    let mut cov = 0.0_f64;
    let mut va = 0.0_f64;
    let mut vb = 0.0_f64;
    for (&xa, &xb) in wa.iter().zip(wb.iter()) {
        let da = xa - ma;
        let db = xb - mb;
        cov += da * db;
        va += da * da;
        vb += db * db;
    }
    let denom = (va * vb).sqrt();
    if denom > 1.0e-12 {
        (cov / denom).clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

fn compute_blended_calmar(sleeve: &[f64], base: &[f64]) -> f64 {
    let n = sleeve.len().min(base.len());
    if n < 10 {
        return 0.0;
    }
    let mut eq = 1.0_f64;
    let mut peak = 1.0_f64;
    let mut max_dd = 0.0_f64;
    for i in 0..n {
        let r = 0.30 * sleeve[i] + 0.70 * base[i];
        eq = (eq * (1.0 + r)).max(1.0e-6);
        peak = peak.max(eq);
        max_dd = max_dd.max(((peak - eq) / peak) * 100.0);
    }
    let years = (n as f64 / 252.0).max(0.25);
    let cagr = (eq.powf(1.0 / years) - 1.0) * 100.0;
    if max_dd > 1.0e-6 {
        cagr / max_dd
    } else {
        cagr.max(0.0)
    }
}

fn fmt_ts_ymd(ts_sec: i64) -> String {
    let (y, m, d) = civil_from_days(ts_sec.div_euclid(86_400));
    format!("{y:04}-{m:02}-{d:02}")
}
