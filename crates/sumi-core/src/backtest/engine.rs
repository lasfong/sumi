use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::data::{DataSourcePreset, Timeframe, WatchlistFeedEntry, aggregate_ohlcv};
use crate::fox_dna::{CausalStockDnaBarPoint, compute_causal_stock_dna_series};
use crate::indicators::{
    BollingerOutput, CandleGeometry, CausalRollingVp60Point, IchimokuConfig, IchimokuOutput,
    MacdOutput, MedioStructureBarPoint, MedioTrendState, NATIVE_BB_V41_ALPHA_DEMAND,
    NativeBbV41Series, Nukida123BoBarPoint, QmvBbStatus, QmvBlackboxSeriesV2, QmvCycleBarPoint,
    QmvCycleNode, QmvMarketMode, QmvRegimeDivBarPoint, QmvStarMomentum, QmvVnCandleClass,
    QmvVpaBarPoint, QmvVpaRegimeState, QmvZoneBarPoint, SeriesBlockIndex, classify_qmv_vn_candle,
    compute_atr, compute_bollinger_slices, compute_causal_rolling_vp60_series, compute_ema_slices,
    compute_ichimoku, compute_macd_slices, compute_pa_medio_structure, compute_pa_nukida_123bo,
    compute_qmv_blackbox_v2, compute_qmv_merged_vpa, compute_qmv_regime_ribbon_div,
    compute_qmv_smart_money_cycle, compute_qmv_zone_3touch, compute_rsi_slices, compute_sma_slices,
    compute_sumi_native_bb_v41_with_benchmark, donchian_midpoint_series,
};
use crate::journal::{
    DailyPriceBand, ExchangeVenue, UnadjustedAnchoredBand, VnPriceUnit,
    align_unadjusted_closes_vnd, compute_daily_price_band, compute_unadjusted_anchored_daily_band,
    infer_series_quote_scale, is_session_locked_ceiling_no_ask, is_session_locked_floor_no_bid,
    quantize_adjusted_exec_price_from_unadjusted, resolve_ex_split_unadjusted_ref_vnd,
    round_down_to_tick, round_up_to_tick,
};
use crate::model::Candle;
use crate::scanner::{
    MarketRegime, PrecomputedCatalogMatrix, SessionDate, UniverseDefinition, UniverseMode,
    UniverseResolver, catalog_entry_index,
};
use crate::trading::{
    MAX_ORDER_NOTIONAL, MAX_ORDER_PRICE, MAX_ORDER_QUANTITY, MIN_ORDER_QUANTITY, OrderSide,
    PositionSide, apply_slippage, compute_commission,
};

use super::metrics::{
    BacktestEquityPoint, BacktestExitReason, BacktestTearsheet, BacktestTrade, RobustnessVerdict,
    UnexecutedSignal, UnfilledReason, compute_deflated_sharpe_prob_pct,
    compute_non_annualized_sharpe, compute_tearsheet, evaluate_robustness,
    extract_bar_returns_from_equity_slice,
};
use super::strategy::{
    BacktestConfig, PositionSizingMode, StrategyDirectionMode, StrategyPresetKind,
    SweepRankingMetric, build_preset_sweep_configs, evaluate_custom_rules_at_bar,
};

/// Causal execution options gating lookahead during active Bar Replay (`DEF-001`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BacktestRunOptions {
    /// Optional causal Replay frontier timestamp (`candles` beyond this timestamp are strictly excluded).
    pub replay_cutoff_timestamp: Option<i64>,
    /// When `true`, suppresses close-of-bar signal generation on the final unclosed higher-timeframe bucket.
    pub incomplete_tail_bar: bool,
}

/// Per-lot `T+2/T+3` settlement record attached to an [`OpenBacktestPosition`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BacktestTrancheDto {
    pub tranche_index: usize,
    pub qty: f64,
    pub entry_bar_abs: usize,
    pub unlock_bar_abs: usize,
    pub entry_timestamp: i64,
}

/// Active unclosed position held at the end of a backtest window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenBacktestPosition {
    pub side: PositionSide,
    pub quantity: f64,
    pub entry_bar_index: usize,
    pub entry_timestamp: i64,
    pub entry_price: f64,
    pub entry_fee: f64,
    pub stop_loss: Option<f64>,
    pub take_profit: Option<f64>,
    pub trailing_stop: Option<f64>,
    pub unrealized_pnl: f64,
    pub unrealized_return_pct: f64,
    #[serde(default)]
    pub tranches: Vec<BacktestTrancheDto>,
}

/// Complete deterministic output of a single-symbol strategy backtest (`Milestone R09 / Wave 8`).
#[derive(Debug, Clone)]
pub struct BacktestRunResult {
    pub symbol: String,
    pub timeframe: Timeframe,
    pub config: BacktestConfig,
    pub bar_count: usize,
    pub first_timestamp: Option<i64>,
    pub last_timestamp: Option<i64>,
    pub equity_curve: Vec<BacktestEquityPoint>,
    /// Bar-aligned mark-to-market equity values (`len == bar_count`) indexed for `OscillatorPaneId::Equity`.
    pub equity_values: Vec<Option<f64>>,
    pub equity_idx: SeriesBlockIndex,
    /// Bar-aligned underwater drawdown `%` values (`<= 0.0`, `len == bar_count`).
    pub underwater_values: Vec<Option<f64>>,
    pub underwater_idx: SeriesBlockIndex,
    pub trades: Vec<BacktestTrade>,
    pub open_position: Option<OpenBacktestPosition>,
    pub unexecuted_signals: Vec<UnexecutedSignal>,
    pub tearsheet: BacktestTearsheet,
    pub split_bar_index: Option<usize>,
    pub in_sample_tearsheet: Option<BacktestTearsheet>,
    pub out_of_sample_tearsheet: Option<BacktestTearsheet>,
    pub robustness: Option<RobustnessVerdict>,
}

/// Single ranked row inside a deterministic parameter sweep (`run_parameter_sweep`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SweepVariantRow {
    pub rank: usize,
    pub label: String,
    pub config: BacktestConfig,
    pub tearsheet: BacktestTearsheet,
    pub in_sample_return_pct: Option<f64>,
    pub out_of_sample_return_pct: Option<f64>,
    pub robustness: Option<RobustnessVerdict>,
}

/// Minimum profitable-variant ratio (`>= 65.0%`) across the 12-variant neighborhood grid required
/// to pass the Plateau Stability anti-overfitting gate (`Mũi B`).
pub const MIN_PLATEAU_PROFITABLE_PCT: f64 = 65.0;

/// Neighborhood parameter-grid stability summary (`>= 65%` plateau rule against solitary spike traps).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct PlateauStabilitySummary {
    #[serde(default)]
    pub total_variants: usize,
    #[serde(default)]
    pub profitable_variants: usize,
    #[serde(default)]
    pub profitable_variants_pct: f64,
    #[serde(default)]
    pub median_return_pct: f64,
    #[serde(default)]
    pub best_return_pct: f64,
    #[serde(default)]
    pub plateau_passed: bool,
}

/// Computes [`PlateauStabilitySummary`] from net `total_return_pct` across a parameter sweep grid.
#[must_use]
pub fn compute_plateau_stability_from_returns(returns_pct: &[f64]) -> PlateauStabilitySummary {
    let mut finite: Vec<f64> = returns_pct
        .iter()
        .copied()
        .map(|r| if r.is_finite() { r } else { 0.0 })
        .collect();
    let total_variants = finite.len();
    if total_variants == 0 {
        return PlateauStabilitySummary::default();
    }
    finite.sort_by(f64::total_cmp);
    let profitable_variants = finite.iter().filter(|&&r| r > 0.0).count();
    let profitable_variants_pct = (profitable_variants as f64 / total_variants as f64) * 100.0;
    let mid = total_variants / 2;
    let median_return_pct = if total_variants.is_multiple_of(2) {
        0.5 * (finite[mid - 1] + finite[mid])
    } else {
        finite[mid]
    };
    let best_return_pct = *finite.last().unwrap_or(&0.0);
    let plateau_passed =
        profitable_variants_pct >= MIN_PLATEAU_PROFITABLE_PCT && median_return_pct > 0.0;

    PlateauStabilitySummary {
        total_variants,
        profitable_variants,
        profitable_variants_pct,
        median_return_pct,
        best_return_pct,
        plateau_passed,
    }
}

/// Computes empirical standard deviation across non-annualized per-bar Sharpe values.
pub(crate) fn compute_cross_trial_sr_std(trial_srs: &[f64]) -> Option<f64> {
    if trial_srs.len() < 2 {
        return None;
    }
    let n = trial_srs.len() as f64;
    let mean = trial_srs.iter().sum::<f64>() / n;
    let var = trial_srs
        .iter()
        .map(|&s| {
            let d = s - mean;
            d * d
        })
        .sum::<f64>()
        / (n - 1.0);
    let std = var.sqrt();
    (std.is_finite() && std > 1.0e-12).then_some(std)
}

/// Complete output of a multi-variant parameter grid sweep on an instrument.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParameterSweepReport {
    pub symbol: String,
    pub timeframe: Timeframe,
    pub preset: StrategyPresetKind,
    pub ranking_metric: SweepRankingMetric,
    pub variants: Vec<SweepVariantRow>,
    #[serde(default)]
    pub plateau: PlateauStabilitySummary,
}

/// Single symbol row inside a multi-symbol universe strategy battle (`run_multi_symbol_battle`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SymbolBattleRow {
    pub rank: usize,
    pub instrument_id: String,
    pub symbol: String,
    pub source_label: String,
    pub timeframe: Timeframe,
    pub bar_count: usize,
    pub tearsheet: BacktestTearsheet,
    pub robustness: Option<RobustnessVerdict>,
}

/// Aggregated multi-symbol backtest comparison across the Watchlist Universe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MultiSymbolBattleReport {
    pub preset: StrategyPresetKind,
    pub ranking_metric: SweepRankingMetric,
    pub rows: Vec<SymbolBattleRow>,
    pub profitable_symbols: usize,
    pub average_return_pct: f64,
    /// Optional identifier of the [`UniverseDefinition`] gating constituent eligibility (`Milestone R18 / B4`).
    pub universe_id: Option<String>,
    /// Effective [`UniverseMode`] applied (`PointInTime` vs `RetrospectiveFixed`).
    pub universe_mode: Option<UniverseMode>,
    /// `true` iff constituent eligibility respected historical `PointInTime` `[effective_from, effective_to]` bounds.
    pub is_point_in_time: bool,
    /// Explicit caveat banner whenever `is_point_in_time == false` (`RetrospectiveFixed` or ungated watchlist).
    pub survivor_bias_caveat: Option<String>,
}

/// Single preset row comparing all 6 [`StrategyPresetKind`] strategies on the active symbol.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PresetBattleRow {
    pub rank: usize,
    pub preset: StrategyPresetKind,
    pub param_summary: String,
    pub tearsheet: BacktestTearsheet,
    pub robustness: Option<RobustnessVerdict>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PendingStrategyOrder {
    Entry {
        side: PositionSide,
        signal_bar: usize,
    },
    ScaleIn {
        side: PositionSide,
        signal_bar: usize,
    },
    Exit {
        signal_bar: usize,
        reason: BacktestExitReason,
    },
    PartialExit {
        fraction_bits: u64,
        signal_bar: usize,
        reason: BacktestExitReason,
    },
    Reverse {
        new_side: PositionSide,
        signal_bar: usize,
    },
}

#[derive(Debug, Clone, Copy)]
struct PositionTranche {
    qty: f64,
    entry_bar_abs: usize,
    unlock_bar_abs: usize,
    entry_timestamp: i64,
}

#[derive(Debug, Clone)]
pub(crate) struct ActivePositionState {
    side: PositionSide,
    quantity: f64,
    entry_bar_abs: usize,
    entry_bar_index: usize,
    entry_timestamp: i64,
    pub(crate) entry_price: f64,
    pub(crate) entry_fee: f64,
    pub(crate) entry_sell_tax: f64,
    fixed_stop_loss: Option<f64>,
    take_profit: Option<f64>,
    tp1_price: Option<f64>,
    wave_2_3_swing_stop: Option<f64>,
    scaled_out_tp1: bool,
    rescued_half: bool,
    trailing_stop: Option<f64>,
    initial_risk_amount: Option<f64>,
    highest_since_entry: f64,
    lowest_since_entry: f64,
    mae_pct: f64,
    mfe_pct: f64,
    tranches: Vec<PositionTranche>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct WorkingLimitEntry {
    side: PositionSide,
    signal_bar_local: usize,
    limit_px: f64,
    max_runaway_px: f64,
    expires_bar_abs: usize,
}

#[derive(Debug, Clone)]
pub(crate) struct SimulationCarryState {
    pub(crate) cash: f64,
    pub(crate) peak_equity: f64,
    pub(crate) active_pos: Option<ActivePositionState>,
    pub(crate) pending_order: Option<PendingStrategyOrder>,
    pub(crate) working_limit: Option<WorkingLimitEntry>,
    pub(crate) next_trade_id: u64,
}

impl SimulationCarryState {
    #[inline]
    pub(crate) fn new(initial_cash: f64) -> Self {
        Self {
            cash: initial_cash,
            peak_equity: initial_cash,
            active_pos: None,
            pending_order: None,
            working_limit: None,
            next_trade_id: 1,
        }
    }

    #[inline]
    pub(crate) fn open_position_total_entry_fee(&self) -> f64 {
        self.active_pos
            .as_ref()
            .map_or(0.0, |p| p.entry_fee + p.entry_sell_tax)
    }
}

impl ActivePositionState {
    #[inline]
    fn unrealized_pnl(&self, mark_price: f64) -> f64 {
        if !mark_price.is_finite() || self.quantity <= 0.0 {
            return 0.0;
        }
        self.side.sign() * (mark_price - self.entry_price) * self.quantity
    }

    #[inline]
    fn unrealized_return_pct(&self, mark_price: f64) -> f64 {
        if self.entry_price <= 0.0 || !mark_price.is_finite() {
            return 0.0;
        }
        self.side.sign() * ((mark_price - self.entry_price) / self.entry_price) * 100.0
    }

    /// Resolves effective stop level combining fixed `stop_loss` and prior-bar `trailing_stop`.
    #[inline]
    fn effective_stop(&self) -> Option<(f64, BacktestExitReason)> {
        match (self.fixed_stop_loss, self.trailing_stop) {
            (Some(sl), Some(tr)) => match self.side {
                PositionSide::Long => {
                    if tr > sl {
                        Some((tr, BacktestExitReason::TrailingStop))
                    } else {
                        Some((sl, BacktestExitReason::StopLoss))
                    }
                }
                PositionSide::Short => {
                    if tr < sl {
                        Some((tr, BacktestExitReason::TrailingStop))
                    } else {
                        Some((sl, BacktestExitReason::StopLoss))
                    }
                }
            },
            (Some(sl), None) => Some((sl, BacktestExitReason::StopLoss)),
            (None, Some(tr)) => Some((tr, BacktestExitReason::TrailingStop)),
            (None, None) => None,
        }
    }

    #[inline]
    fn observe_price(&mut self, px: f64) {
        if self.entry_price <= 0.0 || !px.is_finite() {
            return;
        }
        let rel_pct = self.side.sign() * ((px - self.entry_price) / self.entry_price) * 100.0;
        if rel_pct.is_finite() {
            self.mae_pct = self.mae_pct.min(rel_pct);
            self.mfe_pct = self.mfe_pct.max(rel_pct);
        }
    }

    #[inline]
    fn update_excursions(&mut self, candle: &Candle) {
        self.observe_price(candle.open);
        self.observe_price(candle.low);
        self.observe_price(candle.high);
        self.observe_price(candle.close);
    }

    #[inline]
    fn unlocked_quantity_at(
        &self,
        bar_idx: usize,
        min_hold_bars: usize,
        timeframe: Timeframe,
        venue: ExchangeVenue,
        enforce_vn: bool,
    ) -> f64 {
        if self.tranches.is_empty() {
            let req = effective_pit_min_hold_bars(
                min_hold_bars,
                self.entry_timestamp,
                timeframe,
                venue,
                enforce_vn,
            );
            return if bar_idx.saturating_sub(self.entry_bar_abs) >= req {
                self.quantity
            } else {
                0.0
            };
        }
        let mut unlocked = 0.0_f64;
        for t in &self.tranches {
            let req = effective_pit_min_hold_bars(
                min_hold_bars,
                t.entry_timestamp,
                timeframe,
                venue,
                enforce_vn,
            );
            let unlock_at = t.unlock_bar_abs.max(t.entry_bar_abs + req);
            if bar_idx >= unlock_at {
                unlocked += t.qty;
            }
        }
        unlocked.min(self.quantity)
    }

    fn deduct_tranches_fifo(&mut self, mut qty_to_deduct: f64) {
        let mut idx = 0;
        while idx < self.tranches.len() && qty_to_deduct > 1.0e-9 {
            if self.tranches[idx].qty <= qty_to_deduct + 1.0e-9 {
                qty_to_deduct -= self.tranches[idx].qty;
                self.tranches.remove(idx);
            } else {
                self.tranches[idx].qty -= qty_to_deduct;
                qty_to_deduct = 0.0;
                idx += 1;
            }
        }
        if let Some(first) = self.tranches.first() {
            self.entry_bar_abs = first.entry_bar_abs;
            self.entry_timestamp = first.entry_timestamp;
        }
    }
}

pub(crate) struct PrecomputedFeatures {
    pub(crate) venue: ExchangeVenue,
    pub(crate) tier_domain_blocked_long: bool,
    pub(crate) unadjusted_closes_vnd: Option<Arc<Vec<f64>>>,
    sma_fast: Vec<Option<f64>>,
    ema_slow: Vec<Option<f64>>,
    sma_20: Vec<Option<f64>>,
    sma_50: Vec<Option<f64>>,
    ema_200: Vec<Option<f64>>,
    trailing_ma: Vec<Option<f64>>,
    trailing_kijun: Vec<Option<f64>>,
    rsi: Vec<Option<f64>>,
    macd: MacdOutput,
    macd_trend_ema: Vec<Option<f64>>,
    bb: BollingerOutput,
    donchian_entry_high: Vec<Option<f64>>,
    donchian_entry_low: Vec<Option<f64>>,
    donchian_exit_high: Vec<Option<f64>>,
    donchian_exit_low: Vec<Option<f64>>,
    prior_support_low: Vec<Option<f64>>,
    prior_box_high_15: Vec<Option<f64>>,
    prior_box_low_15: Vec<Option<f64>>,
    ichimoku_s3: IchimokuOutput,
    ichi_s3_raw_sa: Vec<Option<f64>>,
    ichi_s3_raw_sb: Vec<Option<f64>>,
    atr: Vec<Option<f64>>,
    catalog_matrix: Option<Arc<PrecomputedCatalogMatrix>>,
    pa_medio: Vec<MedioStructureBarPoint>,
    pa_nukida: Vec<Nukida123BoBarPoint>,
    qmv_zones: Vec<QmvZoneBarPoint>,
    qmv_vpa: Vec<QmvVpaBarPoint>,
    qmv_regime_div: Vec<QmvRegimeDivBarPoint>,
    qmv_blackbox_v2: Option<QmvBlackboxSeriesV2>,
    qmv_cycle: Vec<QmvCycleBarPoint>,
    weekly_ema_200: Vec<Option<f64>>,
    rolling_vp60: Vec<CausalRollingVp60Point>,
    native_bb_v41: Option<NativeBbV41Series>,
    causal_stock_dna: Vec<CausalStockDnaBarPoint>,
    rvol_sma5_v4: Vec<f64>,
    vni_sma50_day_state: BTreeMap<i64, (bool, bool)>,
}

impl PrecomputedFeatures {
    pub(crate) fn build_with_shared_catalog(
        candles: &[Candle],
        config: &BacktestConfig,
        shared_catalog: Option<Arc<PrecomputedCatalogMatrix>>,
    ) -> Self {
        let len = candles.len();
        let closes: Vec<f64> = candles.iter().map(|c| c.close).collect();
        let p = &config.params;
        let is_qmv = StrategyPresetKind::QMV_PLAYBOOKS.contains(&config.preset);

        let need_atr = is_qmv
            || p.skip_after_3bar_directional_run
            || config.risk.stop_loss_atr_mult.is_some()
            || config.risk.trailing_stop_atr_mult.is_some()
            || config.risk.support_stop_lookback.is_some()
            || config.risk.qmv_wave_trailing_2_3
            || config.preset == StrategyPresetKind::DonchianAtrBreakout;

        let sma_fast = if config.preset == StrategyPresetKind::SmaEmaTrendCross {
            compute_sma_slices(&closes, p.fast_sma)
        } else {
            Vec::new()
        };
        let ema_slow = if config.preset == StrategyPresetKind::SmaEmaTrendCross {
            compute_ema_slices(&closes, p.slow_ema)
        } else {
            Vec::new()
        };
        let sma_20 = if is_qmv {
            compute_sma_slices(&closes, 20)
        } else {
            Vec::new()
        };
        let sma_50 = if is_qmv {
            compute_sma_slices(&closes, 50)
        } else {
            Vec::new()
        };
        let ema_200 = if is_qmv {
            compute_ema_slices(&closes, 200)
        } else {
            Vec::new()
        };
        let trailing_ma = config
            .risk
            .trailing_ma_period
            .map(|period| compute_sma_slices(&closes, period))
            .unwrap_or_default();
        let trailing_kijun = config
            .risk
            .trailing_kijun_period
            .filter(|_| len > 0)
            .map(|period| donchian_midpoint_series(candles, period))
            .unwrap_or_default();
        let rsi = if matches!(
            config.preset,
            StrategyPresetKind::RsiMeanReversion
                | StrategyPresetKind::RsiBollingerConfluence
                | StrategyPresetKind::QmvSafeBottomDiv
        ) {
            compute_rsi_slices(&closes, p.rsi_period)
        } else {
            Vec::new()
        };
        let macd = if config.preset == StrategyPresetKind::MacdMomentum {
            compute_macd_slices(&closes, p.macd_fast, p.macd_slow, p.macd_signal)
        } else {
            MacdOutput::default()
        };
        let macd_trend_ema =
            if config.preset == StrategyPresetKind::MacdMomentum && p.macd_trend_ema >= 2 {
                compute_ema_slices(&closes, p.macd_trend_ema)
            } else {
                Vec::new()
            };
        let bb = if config.preset == StrategyPresetKind::QmvTrendPullbackBb15 {
            let s7_period = p.qmv_bb_period.unwrap_or(15);
            compute_bollinger_slices(&closes, s7_period, p.bb_std_mult)
        } else if matches!(
            config.preset,
            StrategyPresetKind::BollingerSqueezeBreakout
                | StrategyPresetKind::RsiBollingerConfluence
                | StrategyPresetKind::QmvCongestionBreakout
        ) {
            compute_bollinger_slices(&closes, p.bb_period, p.bb_std_mult)
        } else {
            BollingerOutput::default()
        };

        let (donchian_entry_high, donchian_entry_low, donchian_exit_high, donchian_exit_low) =
            if config.preset == StrategyPresetKind::DonchianAtrBreakout && len > 0 {
                let highs: Vec<f64> = candles.iter().map(|c| c.high).collect();
                let lows: Vec<f64> = candles.iter().map(|c| c.low).collect();
                (
                    compute_prior_window_max(&highs, p.donchian_entry_period),
                    compute_prior_window_min(&lows, p.donchian_entry_period),
                    compute_prior_window_max(&highs, p.donchian_exit_period),
                    compute_prior_window_min(&lows, p.donchian_exit_period),
                )
            } else {
                (Vec::new(), Vec::new(), Vec::new(), Vec::new())
            };

        let sup_lookback = config.risk.support_stop_lookback.or_else(|| {
            (config.preset == StrategyPresetKind::QmvSupportVpa).then_some(p.qmv_support_window)
        });
        let prior_support_low = if let Some(w) = sup_lookback.filter(|_| len > 0) {
            let lows: Vec<f64> = candles.iter().map(|c| c.low).collect();
            compute_prior_window_min(&lows, w)
        } else {
            Vec::new()
        };

        let (prior_box_high_15, prior_box_low_15) =
            if config.preset == StrategyPresetKind::QmvCongestionBreakout && len > 0 {
                let highs: Vec<f64> = candles.iter().map(|c| c.high).collect();
                let lows: Vec<f64> = candles.iter().map(|c| c.low).collect();
                (
                    compute_prior_window_max(&highs, 15),
                    compute_prior_window_min(&lows, 15),
                )
            } else {
                (Vec::new(), Vec::new())
            };

        let (ichimoku_s3, ichi_s3_raw_sa, ichi_s3_raw_sb) = if config.preset
            == StrategyPresetKind::QmvIchimokuV7
            && len > 0
        {
            let icfg =
                if p.ichi_tenkan.is_some() || p.ichi_kijun.is_some() || p.ichi_senkou_b.is_some() {
                    let tk = p.ichi_tenkan.unwrap_or(6).clamp(2, 250);
                    let kj = p.ichi_kijun.unwrap_or(tk * 3).clamp(tk.max(3), 250);
                    let sb = p.ichi_senkou_b.unwrap_or(kj * 2).clamp(kj.max(4), 500);
                    IchimokuConfig {
                        tenkan_period: tk,
                        kijun_period: kj,
                        senkou_b_period: sb,
                        displacement: kj,
                        show_chikou: true,
                    }
                } else {
                    match p.qmv_ichi_variant {
                        1 => IchimokuConfig::qmv_short(),
                        2 => IchimokuConfig::default(),
                        3 => IchimokuConfig::modern_5day(),
                        _ => IchimokuConfig::qmv_v7(),
                    }
                };
            let out = compute_ichimoku(candles, icfg);
            let r_sb = donchian_midpoint_series(candles, icfg.senkou_b_period);
            let mut r_sa = Vec::with_capacity(len);
            for idx in 0..len {
                let sa = match (out.tenkan[idx], out.kijun[idx]) {
                    (Some(tk), Some(kj)) if tk.is_finite() && kj.is_finite() => {
                        Some(0.5 * tk + 0.5 * kj)
                    }
                    _ => None,
                };
                r_sa.push(sa);
            }
            (out, r_sa, r_sb)
        } else {
            (IchimokuOutput::default(), Vec::new(), Vec::new())
        };

        let atr = if need_atr {
            compute_atr(candles, p.atr_period)
        } else {
            Vec::new()
        };

        let catalog_matrix = if config.preset.uses_catalog_matrix() && len > 0 {
            match shared_catalog {
                Some(arc) if arc.bar_count == len => Some(arc),
                _ => Some(Arc::new(PrecomputedCatalogMatrix::compute(candles))),
            }
        } else {
            None
        };

        let need_pa = len > 0
            && (config.risk.medio_keylevel_trailing
                || config.risk.min_pretrade_rr.is_some()
                || config.risk.max_entry_gap_up_pct.is_some()
                || p.enforce_max_2_zone_touches
                || p.skip_after_3bar_directional_run
                || p.s11_relax_htf_bias_on_sweep
                || matches!(
                    config.preset,
                    StrategyPresetKind::PaMedioPullbackChoch
                        | StrategyPresetKind::UnifiedTamHop123Bo
                        | StrategyPresetKind::PaTwoWayDerivatives
                        | StrategyPresetKind::SumiV4PaFlipzoneVp
                ));
        let pa_medio = if need_pa {
            compute_pa_medio_structure(candles)
        } else {
            Vec::new()
        };
        let pa_nukida = if len > 0
            && (config.risk.min_pretrade_rr.is_some()
                || config.risk.max_entry_gap_up_pct.is_some()
                || matches!(
                    config.preset,
                    StrategyPresetKind::UnifiedTamHop123Bo
                        | StrategyPresetKind::PaTwoWayDerivatives
                )) {
            compute_pa_nukida_123bo(candles)
        } else {
            Vec::new()
        };
        let qmv_zones = if len > 0 && (config.risk.min_pretrade_rr.is_some() || is_qmv) {
            compute_qmv_zone_3touch(candles)
        } else {
            Vec::new()
        };
        let qmv_vpa = if len > 0 && is_qmv {
            compute_qmv_merged_vpa(candles, 0.07)
        } else {
            Vec::new()
        };
        let qmv_regime_div = if len > 0 && is_qmv {
            compute_qmv_regime_ribbon_div(candles)
        } else {
            Vec::new()
        };
        let qmv_blackbox_v2 =
            if len > 0 && is_qmv && config.preset != StrategyPresetKind::SumiV4PaFlipzoneVp {
                Some(compute_qmv_blackbox_v2(candles, 1.15))
            } else {
                None
            };
        let qmv_cycle = if len > 0 && is_qmv {
            compute_qmv_smart_money_cycle(candles)
        } else {
            Vec::new()
        };
        let weekly_ema_200 = if len > 0 && config.preset == StrategyPresetKind::QmvSafeBottomDiv {
            compute_causal_weekly_ema200(candles)
        } else {
            Vec::new()
        };

        let is_v4_flip_vp = len > 0 && config.preset == StrategyPresetKind::SumiV4PaFlipzoneVp;
        let last_day = candles
            .last()
            .map_or(i64::MIN, |c| c.timestamp.div_euclid(86_400));
        let unadj_causal = config.raw_unadjusted_candles.as_deref().map(|u| {
            let end = u.partition_point(|c| c.timestamp.div_euclid(86_400) <= last_day);
            &u[..end]
        });
        let vni_causal = config.benchmark_candles.as_deref().map(|v| {
            let end = v.partition_point(|c| c.timestamp.div_euclid(86_400) <= last_day);
            &v[..end]
        });
        let unadjusted_closes_vnd = unadj_causal.filter(|u| !u.is_empty()).map(|u| {
            Arc::new(align_unadjusted_closes_vnd(
                candles,
                u,
                infer_series_quote_scale(candles) >= 500.0,
            ))
        });

        let (rolling_vp60, native_bb_v41, causal_stock_dna, rvol_sma5_v4, vni_sma50_day_state) =
            if is_v4_flip_vp {
                let mut rvol5 = vec![1.0_f64; len];
                for t in 4..len {
                    let sum5: f64 = candles[t - 4..=t]
                        .iter()
                        .map(|b| {
                            if b.volume.is_finite() {
                                b.volume.max(0.0)
                            } else {
                                0.0
                            }
                        })
                        .sum();
                    if sum5 > 1.0e-9 {
                        let v = if candles[t].volume.is_finite() {
                            candles[t].volume.max(0.0)
                        } else {
                            0.0
                        };
                        rvol5[t] = v / (sum5 / 5.0);
                    }
                }
                let mut vni_map = BTreeMap::new();
                if let Some(vni) = vni_causal.filter(|v| !v.is_empty()) {
                    let vni_closes: Vec<f64> = vni.iter().map(|c| c.close).collect();
                    let vni_sma50 = compute_sma_slices(&vni_closes, 50);
                    for (idx, c) in vni.iter().enumerate() {
                        let day = c.timestamp.div_euclid(86_400);
                        let above_m50 = vni_sma50[idx].is_none_or(|m50| c.close >= m50);
                        let bear_bd = if let Some(m50) = vni_sma50[idx] {
                            let prev_below = idx > 0
                                && vni_sma50[idx - 1]
                                    .is_some_and(|m50_p| vni[idx - 1].close < m50_p);
                            (c.close < m50 && prev_below)
                                || (c.close < m50 * 0.985 && c.close < c.open)
                        } else {
                            false
                        };
                        vni_map.insert(day, (above_m50, bear_bd));
                    }
                }
                (
                    compute_causal_rolling_vp60_series(candles),
                    Some(compute_sumi_native_bb_v41_with_benchmark(
                        candles,
                        unadj_causal,
                        vni_causal,
                        NATIVE_BB_V41_ALPHA_DEMAND,
                    )),
                    compute_causal_stock_dna_series(None, candles, vni_causal),
                    rvol5,
                    vni_map,
                )
            } else {
                (Vec::new(), None, Vec::new(), Vec::new(), BTreeMap::new())
            };

        Self {
            venue: ExchangeVenue::Hose,
            tier_domain_blocked_long: false,
            unadjusted_closes_vnd,
            sma_fast,
            ema_slow,
            sma_20,
            sma_50,
            ema_200,
            trailing_ma,
            trailing_kijun,
            rsi,
            macd,
            macd_trend_ema,
            bb,
            donchian_entry_high,
            donchian_entry_low,
            donchian_exit_high,
            donchian_exit_low,
            prior_support_low,
            prior_box_high_15,
            prior_box_low_15,
            ichimoku_s3,
            ichi_s3_raw_sa,
            ichi_s3_raw_sb,
            atr,
            catalog_matrix,
            pa_medio,
            pa_nukida,
            qmv_zones,
            qmv_vpa,
            qmv_regime_div,
            qmv_blackbox_v2,
            qmv_cycle,
            weekly_ema_200,
            rolling_vp60,
            native_bb_v41,
            causal_stock_dna,
            rvol_sma5_v4,
            vni_sma50_day_state,
        }
    }
}

pub(crate) struct WindowSimulationOutput {
    pub(crate) final_cash: f64,
    pub(crate) equity_curve: Vec<BacktestEquityPoint>,
    pub(crate) trades: Vec<BacktestTrade>,
    pub(crate) open_position: Option<OpenBacktestPosition>,
    pub(crate) unexecuted_signals: Vec<UnexecutedSignal>,
}

/// Runs a deterministic, zero-lookahead strategy backtest on `candles`.
#[must_use]
pub fn run_backtest(
    symbol: impl Into<String>,
    timeframe: Timeframe,
    candles: &[Candle],
    config: &BacktestConfig,
    replay_cutoff_timestamp: Option<i64>,
) -> BacktestRunResult {
    run_backtest_with_options(
        symbol,
        timeframe,
        candles,
        config,
        BacktestRunOptions {
            replay_cutoff_timestamp,
            incomplete_tail_bar: false,
        },
    )
}

/// Runs a deterministic strategy backtest with explicit causal [`BacktestRunOptions`].
#[must_use]
pub fn run_backtest_with_options(
    symbol: impl Into<String>,
    timeframe: Timeframe,
    candles: &[Candle],
    config: &BacktestConfig,
    options: BacktestRunOptions,
) -> BacktestRunResult {
    run_backtest_with_shared_catalog_and_magnifier(
        symbol, timeframe, candles, config, options, None, None,
    )
}

/// Runs a deterministic strategy backtest with optional intrabar sub-bars for Bar Magnifier
/// dual-touch SL/TP chronological resolution (`Wave 5 — Strategy Tester 2.0`).
#[must_use]
pub fn run_backtest_with_magnifier(
    symbol: impl Into<String>,
    timeframe: Timeframe,
    candles: &[Candle],
    config: &BacktestConfig,
    options: BacktestRunOptions,
    intrabar_candles: Option<&[Candle]>,
) -> BacktestRunResult {
    run_backtest_with_shared_catalog_and_magnifier(
        symbol,
        timeframe,
        candles,
        config,
        options,
        None,
        intrabar_candles,
    )
}

/// Returns `false` when `symbol` maps to a Vietnamese spot equity venue (`HOSE`, `HNX`, `UPCOM`)
/// where short selling is prohibited by regulation (`BUG-008`).
#[inline]
#[must_use]
pub(crate) fn venue_allows_short_for_symbol(symbol: &str) -> bool {
    let trimmed = symbol.trim();
    if trimmed.is_empty() {
        return true;
    }
    crate::journal::ExchangeVenue::infer_from_symbol_and_preset(
        trimmed,
        DataSourcePreset::CustomFile,
    )
    .allows_short()
}

/// Read-only precomputed catalog wrapper for headless sweeps (`crates/sumi-lab`).
#[derive(Debug, Clone)]
pub struct HeadlessPrecomputedContext {
    pub symbol: String,
    pub venue: ExchangeVenue,
    pub shared_catalog: Arc<PrecomputedCatalogMatrix>,
    pub unadjusted_closes_vnd: Option<Arc<Vec<f64>>>,
}

impl HeadlessPrecomputedContext {
    #[must_use]
    pub fn build(symbol: impl Into<String>, causal_candles: &[Candle]) -> Self {
        let symbol = symbol.into();
        let venue = if symbol.trim().is_empty() {
            ExchangeVenue::Hose
        } else {
            ExchangeVenue::infer_from_symbol_and_preset(&symbol, DataSourcePreset::CustomFile)
        };
        Self {
            symbol,
            venue,
            shared_catalog: Arc::new(PrecomputedCatalogMatrix::compute(causal_candles)),
            unadjusted_closes_vnd: None,
        }
    }

    /// Builds a headless context anchoring daily tick steps (`10/50/100 VND`) and ceiling/floor bands
    /// to historical nominal `1D unadjusted` closes (with causal day-aligned fallback when an odd day
    /// is missing from `raw_unadjusted_candles`).
    #[must_use]
    pub fn build_with_unadjusted(
        symbol: impl Into<String>,
        causal_candles: &[Candle],
        raw_unadjusted_candles: &[Candle],
        series_is_kvnd_quote: bool,
    ) -> Self {
        let mut ctx = Self::build(symbol, causal_candles);
        ctx.unadjusted_closes_vnd = Some(Arc::new(align_unadjusted_closes_vnd(
            causal_candles,
            raw_unadjusted_candles,
            series_is_kvnd_quote,
        )));
        ctx
    }

    #[must_use]
    pub fn run_variant(
        &self,
        timeframe: Timeframe,
        causal_candles: &[Candle],
        config: &BacktestConfig,
        intrabar_candles: Option<&[Candle]>,
    ) -> BacktestRunResult {
        run_headless_variant_with_shared_catalog(
            &self.symbol,
            timeframe,
            causal_candles,
            config,
            Some(Arc::clone(&self.shared_catalog)),
            intrabar_candles,
        )
    }

    /// Evaluates `[start_idx..end_idx)` against `full_causal_candles` reusing `self.shared_catalog`
    /// (`bar_count == full_causal_candles.len()`, zero catalog recomputation) with `use_absolute_indices = true`
    /// and mark-to-market settlement of any open position at `end_idx - 1`.
    #[must_use]
    pub fn run_variant_window(
        &self,
        timeframe: Timeframe,
        full_causal_candles: &[Candle],
        start_idx: usize,
        end_idx: usize,
        config: &BacktestConfig,
    ) -> BacktestRunResult {
        let mut clean_cfg = config.clone();
        clean_cfg.sanitize();
        let end = end_idx.min(full_causal_candles.len());
        let start = start_idx.min(end);
        if start >= end {
            return BacktestRunResult {
                symbol: self.symbol.clone(),
                timeframe,
                tearsheet: BacktestTearsheet::empty(clean_cfg.initial_cash),
                config: clean_cfg,
                bar_count: 0,
                first_timestamp: None,
                last_timestamp: None,
                equity_curve: Vec::new(),
                equity_values: Vec::new(),
                equity_idx: SeriesBlockIndex::default(),
                underwater_values: Vec::new(),
                underwater_idx: SeriesBlockIndex::default(),
                trades: Vec::new(),
                open_position: None,
                unexecuted_signals: Vec::new(),
                split_bar_index: None,
                in_sample_tearsheet: None,
                out_of_sample_tearsheet: None,
                robustness: None,
            };
        }

        let mut features = PrecomputedFeatures::build_with_shared_catalog(
            full_causal_candles,
            &clean_cfg,
            Some(Arc::clone(&self.shared_catalog)),
        );
        features.venue = self.venue;
        if self.unadjusted_closes_vnd.is_some() {
            features.unadjusted_closes_vnd = self.unadjusted_closes_vnd.clone();
        }
        // Fix 1: Never consult the static 2026 `lookup_qmv_profile` money-tier gate when historical
        // Point-in-Time (`PIT DT1/DT2`) day gating (`benchmark_non_downtrend_days`) is active or
        // when `enforce_qmv_tier_domain_gate` is disabled, eliminating reverse survivorship bias!
        let apply_static_2026_tier_gate = clean_cfg.enforce_qmv_tier_domain_gate
            && clean_cfg.benchmark_non_downtrend_days.is_none();
        if !self.symbol.trim().is_empty() && apply_static_2026_tier_gate {
            let sym_code = self
                .symbol
                .trim()
                .split(':')
                .next_back()
                .unwrap_or(self.symbol.trim());
            if let Some(prof) = crate::scanner::lookup_qmv_profile(sym_code)
                && (prof.money_tier == crate::scanner::QmvMoneyTier::Dt3
                    || (clean_cfg.preset == StrategyPresetKind::QmvSafeBottomDiv
                        && prof.money_tier != crate::scanner::QmvMoneyTier::Dt1))
            {
                features.tier_domain_blocked_long = true;
            }
            if features.qmv_blackbox_v2.is_some() {
                let lim = match features.venue {
                    ExchangeVenue::Upcom => 0.15,
                    ExchangeVenue::Hnx => 0.10,
                    ExchangeVenue::Hose => 0.07,
                    _ => 0.0,
                };
                let (bb_cal, _) = crate::indicators::compute_qmv_blackbox_v2_for_symbol(
                    Some(self.symbol.trim()),
                    full_causal_candles,
                    lim,
                );
                features.qmv_blackbox_v2 = Some(bb_cal);
            }
        }

        let venue_allows_short = venue_allows_short_for_symbol(&self.symbol);
        let (mut sim_out, mut carry_out) = simulate_window_with_carry(
            full_causal_candles,
            start,
            end,
            timeframe,
            &clean_cfg,
            &features,
            false,
            None,
            false,
            true,
            venue_allows_short,
        );

        if let Some(mut pos) = carry_out.active_pos.take() {
            let last_idx = end - 1;
            let last_candle = &full_causal_candles[last_idx];
            let exit_side = pos.side.exit_order_side();
            let raw_px = if last_candle.close.is_finite() && last_candle.close > 0.0 {
                last_candle.close
            } else if last_candle.open.is_finite() && last_candle.open > 0.0 {
                last_candle.open
            } else {
                pos.entry_price
            };
            let last_band = causal_daily_band(
                &features,
                full_causal_candles,
                last_idx,
                clean_cfg.enforce_vn_microstructure,
            );
            let exec_price = quantize_vn_exec_price(
                apply_slippage(raw_px, exit_side, clean_cfg.slippage_bps),
                exit_side,
                features.venue,
                last_band,
                clean_cfg.enforce_vn_microstructure,
            );
            pos.observe_price(raw_px);
            pos.observe_price(exec_price);
            close_position_into_trade(
                pos,
                last_idx,
                last_idx,
                true,
                last_candle.timestamp,
                exec_price,
                BacktestExitReason::UniverseRemoval,
                &clean_cfg,
                &mut carry_out.cash,
                &mut carry_out.next_trade_id,
                &mut sim_out.trades,
            );
            carry_out.cash = carry_out.cash.max(0.0);
            let prior_len = sim_out.equity_curve.len().saturating_sub(1);
            let prior_peak = sim_out.equity_curve[..prior_len]
                .iter()
                .map(|pt| pt.equity)
                .fold(clean_cfg.initial_cash, f64::max);
            carry_out.peak_equity = prior_peak.max(carry_out.cash);
            if let Some(last_pt) = sim_out.equity_curve.last_mut() {
                last_pt.equity = carry_out.cash;
                last_pt.cash = carry_out.cash;
                last_pt.position_qty = 0.0;
                last_pt.drawdown_abs = (carry_out.peak_equity - carry_out.cash).max(0.0);
                last_pt.underwater_pct =
                    if carry_out.peak_equity > 0.0 && carry_out.cash < carry_out.peak_equity {
                        ((carry_out.cash - carry_out.peak_equity) / carry_out.peak_equity) * 100.0
                    } else {
                        0.0
                    };
            }
            sim_out.final_cash = carry_out.cash;
            sim_out.open_position = None;
        }

        let tearsheet = compute_tearsheet(
            clean_cfg.initial_cash,
            sim_out.final_cash,
            timeframe,
            &sim_out.equity_curve,
            &sim_out.trades,
            0.0,
        );
        let equity_values: Vec<Option<f64>> = sim_out
            .equity_curve
            .iter()
            .map(|p| Some(p.equity))
            .collect();
        let underwater_values: Vec<Option<f64>> = sim_out
            .equity_curve
            .iter()
            .map(|p| Some(p.underwater_pct))
            .collect();
        let equity_idx = SeriesBlockIndex::build(&equity_values);
        let underwater_idx = SeriesBlockIndex::build(&underwater_values);

        BacktestRunResult {
            symbol: self.symbol.clone(),
            timeframe,
            config: clean_cfg,
            bar_count: end - start,
            first_timestamp: sim_out.equity_curve.first().map(|p| p.timestamp),
            last_timestamp: sim_out.equity_curve.last().map(|p| p.timestamp),
            equity_curve: sim_out.equity_curve,
            equity_values,
            equity_idx,
            underwater_values,
            underwater_idx,
            trades: sim_out.trades,
            open_position: None,
            unexecuted_signals: sim_out.unexecuted_signals,
            tearsheet,
            split_bar_index: None,
            in_sample_tearsheet: None,
            out_of_sample_tearsheet: None,
            robustness: None,
        }
    }
}

/// Runs a headless backtest variant sharing `Arc<PrecomputedCatalogMatrix>` with 100% bit-exact parity.
#[must_use]
pub fn run_headless_variant_with_shared_catalog(
    symbol: &str,
    timeframe: Timeframe,
    causal_candles: &[Candle],
    config: &BacktestConfig,
    shared_catalog: Option<Arc<PrecomputedCatalogMatrix>>,
    intrabar_candles: Option<&[Candle]>,
) -> BacktestRunResult {
    run_backtest_with_shared_catalog_and_magnifier(
        symbol,
        timeframe,
        causal_candles,
        config,
        BacktestRunOptions::default(),
        shared_catalog,
        intrabar_candles,
    )
}

pub(crate) fn run_backtest_with_shared_catalog(
    symbol: impl Into<String>,
    timeframe: Timeframe,
    candles: &[Candle],
    config: &BacktestConfig,
    options: BacktestRunOptions,
    shared_catalog: Option<Arc<PrecomputedCatalogMatrix>>,
) -> BacktestRunResult {
    run_backtest_with_shared_catalog_and_magnifier(
        symbol,
        timeframe,
        candles,
        config,
        options,
        shared_catalog,
        None,
    )
}

fn run_backtest_with_shared_catalog_and_magnifier(
    symbol: impl Into<String>,
    timeframe: Timeframe,
    candles: &[Candle],
    config: &BacktestConfig,
    options: BacktestRunOptions,
    shared_catalog: Option<Arc<PrecomputedCatalogMatrix>>,
    intrabar_candles: Option<&[Candle]>,
) -> BacktestRunResult {
    let symbol = symbol.into();
    let mut clean_cfg = config.clone();
    clean_cfg.sanitize();
    let venue_allows_short = venue_allows_short_for_symbol(&symbol);

    let causal_candles =
        slice_causal_series_for_symbol_and_options(Some(&symbol), candles, timeframe, options);
    if causal_candles.is_empty() {
        return BacktestRunResult {
            symbol,
            timeframe,
            tearsheet: BacktestTearsheet::empty(clean_cfg.initial_cash),
            config: clean_cfg,
            bar_count: 0,
            first_timestamp: None,
            last_timestamp: None,
            equity_curve: Vec::new(),
            equity_values: Vec::new(),
            equity_idx: SeriesBlockIndex::default(),
            underwater_values: Vec::new(),
            underwater_idx: SeriesBlockIndex::default(),
            trades: Vec::new(),
            open_position: None,
            unexecuted_signals: Vec::new(),
            split_bar_index: None,
            in_sample_tearsheet: None,
            out_of_sample_tearsheet: None,
            robustness: None,
        };
    }

    let mut features =
        PrecomputedFeatures::build_with_shared_catalog(causal_candles, &clean_cfg, shared_catalog);
    if !symbol.trim().is_empty() {
        features.venue =
            ExchangeVenue::infer_from_symbol_and_preset(&symbol, DataSourcePreset::CustomFile);
        if clean_cfg.enforce_qmv_tier_domain_gate {
            let sym_code = symbol
                .trim()
                .split(':')
                .next_back()
                .unwrap_or(symbol.trim());
            if let Some(prof) = crate::scanner::lookup_qmv_profile(sym_code)
                && (prof.money_tier == crate::scanner::QmvMoneyTier::Dt3
                    || (clean_cfg.preset == StrategyPresetKind::QmvSafeBottomDiv
                        && prof.money_tier != crate::scanner::QmvMoneyTier::Dt1))
            {
                features.tier_domain_blocked_long = true;
            }
            if features.qmv_blackbox_v2.is_some() {
                let lim = match features.venue {
                    ExchangeVenue::Upcom => 0.15,
                    ExchangeVenue::Hnx => 0.10,
                    ExchangeVenue::Hose => 0.07,
                    _ => 0.0,
                };
                let (bb_cal, _) = crate::indicators::compute_qmv_blackbox_v2_for_symbol(
                    Some(symbol.trim()),
                    causal_candles,
                    lim,
                );
                features.qmv_blackbox_v2 = Some(bb_cal);
            }
        }
    }
    let (full_sim, _) = simulate_window_with_carry_and_magnifier(
        causal_candles,
        0,
        causal_candles.len(),
        timeframe,
        &clean_cfg,
        &features,
        options.incomplete_tail_bar,
        None,
        false,
        false,
        venue_allows_short,
        intrabar_candles,
    );

    let open_entry_fee = full_sim
        .open_position
        .as_ref()
        .map_or(0.0, |pos| pos.entry_fee);
    let tearsheet = compute_tearsheet(
        clean_cfg.initial_cash,
        full_sim.final_cash,
        timeframe,
        &full_sim.equity_curve,
        &full_sim.trades,
        open_entry_fee,
    );

    let mut equity_values = Vec::with_capacity(full_sim.equity_curve.len());
    let mut underwater_values = Vec::with_capacity(full_sim.equity_curve.len());
    for pt in &full_sim.equity_curve {
        equity_values.push(Some(pt.equity));
        underwater_values.push(Some(pt.underwater_pct));
    }
    let equity_idx = SeriesBlockIndex::build(&equity_values);
    let underwater_idx = SeriesBlockIndex::build(&underwater_values);

    // Continuous causal In-Sample / Out-of-Sample (`IS / OOS`) partition directly on `full_sim`
    // (`[CRITICAL-02]`: preserves 100% of cross-boundary trades, `Close[split-1] -> Open[split]` fills,
    // and geometric equity compounding `(1 + IS%) * (1 + OOS%) == (1 + Full%)` matching the Equity pane!).
    let (split_bar_index, in_sample_tearsheet, out_of_sample_tearsheet, robustness) =
        if let Some(split_pct) = clean_cfg
            .in_sample_split_pct
            .filter(|_| causal_candles.len() >= 10)
        {
            let split_idx = ((causal_candles.len() as f64 * split_pct).round() as usize)
                .clamp(4, causal_candles.len() - 4);
            let is_curve = &full_sim.equity_curve[..split_idx];
            let oos_curve = &full_sim.equity_curve[split_idx..];

            let is_final_eq = is_curve
                .last()
                .map_or(clean_cfg.initial_cash, |pt| pt.equity);
            let is_final_cash = is_curve.last().map_or(clean_cfg.initial_cash, |pt| pt.cash);

            let trade_split_pos = full_sim
                .trades
                .partition_point(|t| t.exit_bar_index < split_idx);
            let is_trades = &full_sim.trades[..trade_split_pos];
            let oos_trades = &full_sim.trades[trade_split_pos..];

            let (is_open_fee, oos_open_fee) = match full_sim.open_position.as_ref() {
                Some(pos) if pos.entry_bar_index < split_idx => (pos.entry_fee, 0.0),
                Some(pos) => (0.0, pos.entry_fee),
                None => (0.0, 0.0),
            };

            let is_sheet = compute_tearsheet(
                clean_cfg.initial_cash,
                is_final_cash,
                timeframe,
                is_curve,
                is_trades,
                is_open_fee,
            );
            let oos_sheet = compute_tearsheet(
                is_final_eq,
                full_sim.final_cash,
                timeframe,
                oos_curve,
                oos_trades,
                oos_open_fee,
            );
            let verdict = evaluate_robustness(&is_sheet, &oos_sheet);
            (
                Some(split_idx),
                Some(is_sheet),
                Some(oos_sheet),
                Some(verdict),
            )
        } else {
            (None, None, None, None)
        };

    BacktestRunResult {
        symbol,
        timeframe,
        config: clean_cfg,
        bar_count: causal_candles.len(),
        first_timestamp: causal_candles.first().map(|c| c.timestamp),
        last_timestamp: causal_candles.last().map(|c| c.timestamp),
        equity_curve: full_sim.equity_curve,
        equity_values,
        equity_idx,
        underwater_values,
        underwater_idx,
        trades: full_sim.trades,
        open_position: full_sim.open_position,
        unexecuted_signals: full_sim.unexecuted_signals,
        tearsheet,
        split_bar_index,
        in_sample_tearsheet,
        out_of_sample_tearsheet,
        robustness,
    }
}

/// Evaluates a deterministic 12-variant parameter grid sweep ranked by `ranking_metric`.
#[must_use]
pub fn run_parameter_sweep(
    symbol: impl Into<String>,
    timeframe: Timeframe,
    candles: &[Candle],
    base_config: &BacktestConfig,
    ranking_metric: SweepRankingMetric,
    options: BacktestRunOptions,
) -> ParameterSweepReport {
    let symbol = symbol.into();
    let mut clean_base = base_config.clone();
    clean_base.sanitize();
    let causal_candles =
        slice_causal_series_for_symbol_and_options(Some(&symbol), candles, timeframe, options);

    let grid = build_preset_sweep_configs(&clean_base);
    let shared_catalog = if clean_base.preset.uses_catalog_matrix() && !causal_candles.is_empty() {
        Some(Arc::new(PrecomputedCatalogMatrix::compute(causal_candles)))
    } else {
        None
    };
    let k_trials = grid.len().max(1);
    let mut variants = Vec::with_capacity(grid.len());
    let mut variant_bar_returns: Vec<Vec<f64>> = Vec::with_capacity(grid.len());
    let mut trial_bar_srs: Vec<f64> = Vec::with_capacity(grid.len());
    for (label, cfg) in grid {
        let res = run_backtest_with_shared_catalog(
            symbol.clone(),
            timeframe,
            causal_candles,
            &cfg,
            BacktestRunOptions {
                replay_cutoff_timestamp: None,
                incomplete_tail_bar: options.incomplete_tail_bar,
            },
            shared_catalog.clone(),
        );
        let bar_rets =
            extract_bar_returns_from_equity_slice(res.config.initial_cash, &res.equity_curve);
        if let Some(sr_bar) = compute_non_annualized_sharpe(&bar_rets) {
            trial_bar_srs.push(sr_bar);
        }
        variant_bar_returns.push(bar_rets);
        variants.push(SweepVariantRow {
            rank: 0,
            label,
            config: res.config,
            in_sample_return_pct: res.in_sample_tearsheet.as_ref().map(|t| t.total_return_pct),
            out_of_sample_return_pct: res
                .out_of_sample_tearsheet
                .as_ref()
                .map(|t| t.total_return_pct),
            robustness: res.robustness,
            tearsheet: res.tearsheet,
        });
    }

    let trials_sr_std = compute_cross_trial_sr_std(&trial_bar_srs);
    for (row, bar_rets) in variants.iter_mut().zip(variant_bar_returns.iter()) {
        row.tearsheet.deflated_sharpe_prob_pct =
            compute_deflated_sharpe_prob_pct(bar_rets, k_trials, trials_sr_std);
    }

    let all_returns: Vec<f64> = variants
        .iter()
        .map(|v| v.tearsheet.total_return_pct)
        .collect();
    let plateau = compute_plateau_stability_from_returns(&all_returns);

    variants.sort_by(|a, b| {
        compare_tearsheets_desc(&a.tearsheet, &b.tearsheet, ranking_metric)
            .then_with(|| a.label.cmp(&b.label))
    });
    for (i, row) in variants.iter_mut().enumerate() {
        row.rank = i + 1;
    }

    ParameterSweepReport {
        symbol,
        timeframe,
        preset: clean_base.preset,
        ranking_metric,
        variants,
        plateau,
    }
}

/// Compares all 6 [`StrategyPresetKind`] presets on `candles` under identical risk/fee assumptions.
#[must_use]
pub fn run_all_presets_battle(
    symbol: impl Into<String>,
    timeframe: Timeframe,
    candles: &[Candle],
    base_config: &BacktestConfig,
    ranking_metric: SweepRankingMetric,
    options: BacktestRunOptions,
) -> Vec<PresetBattleRow> {
    let symbol = symbol.into();
    let causal_candles =
        slice_causal_series_for_symbol_and_options(Some(&symbol), candles, timeframe, options);
    let mut rows = Vec::with_capacity(StrategyPresetKind::ALL.len());

    for preset in StrategyPresetKind::ALL {
        let mut cfg = base_config.clone();
        cfg.preset = preset;
        cfg.sanitize();
        let param_summary = cfg.param_summary();
        let res = run_backtest_with_options(
            symbol.clone(),
            timeframe,
            causal_candles,
            &cfg,
            BacktestRunOptions {
                replay_cutoff_timestamp: None,
                incomplete_tail_bar: options.incomplete_tail_bar,
            },
        );
        rows.push(PresetBattleRow {
            rank: 0,
            preset,
            param_summary,
            tearsheet: res.tearsheet,
            robustness: res.robustness,
        });
    }

    rows.sort_by(|a, b| {
        compare_tearsheets_desc(&a.tearsheet, &b.tearsheet, ranking_metric)
            .then_with(|| a.preset.short_label().cmp(b.preset.short_label()))
    });
    for (i, row) in rows.iter_mut().enumerate() {
        row.rank = i + 1;
    }
    rows
}

/// Returns `true` when a causal replay frontier whose completed base bar closed at `causal_close_ts`
/// (`cursor_open_ts + base_tf.seconds() - 1`) has **not yet** reached the closing boundary of `active_tf`
/// (`[MAJOR-04]`: pure prefix function of `(bar_open_ts, causal_close_ts, base_tf, active_tf)` — never peeks at `idx + 1`!).
#[inline]
#[must_use]
pub fn is_bucket_incomplete_at_close(
    bar_open_ts: i64,
    causal_close_ts: i64,
    base_tf: Timeframe,
    active_tf: Timeframe,
) -> bool {
    is_bucket_incomplete_at_close_for_symbol("", bar_open_ts, causal_close_ts, base_tf, active_tf)
}

/// Exchange-schedule-aware causal bucket-close check (`DEF-001`, `[CRITICAL-R16-01]`):
/// - Pure prefix function of `(symbol, bar_open_ts, causal_close_ts, base_tf, active_tf)` — never peeks at `idx + 1`!
/// - Computes `D1 -> W1` weekday from the `D1` bar's open day (`last_base_open_ts`) so NYSE/SPY `14:30:00` UTC
///   Thursday bars (`close = Fri 14:29:59 UTC`) remain `incomplete = true` until Friday's session!
/// - Recognizes Vietnam exchange intraday session closes (`04:29:59` UTC morning close for `04:00` `1h` bucket,
///   and `07:44:59` UTC afternoon close for `1h`, `4h`, `1D`, and Friday `1W` buckets on `VN30F1M` / `HOSE` / `HNX` / `UPCOM`),
///   while preserving 24/7 UTC boundaries on `CryptoSpotPerp` (`BTCUSDT`).
#[must_use]
pub fn is_bucket_incomplete_at_close_for_symbol(
    symbol: &str,
    bar_open_ts: i64,
    causal_close_ts: i64,
    base_tf: Timeframe,
    active_tf: Timeframe,
) -> bool {
    use crate::journal::ExchangeVenue;

    if active_tf <= base_tf {
        return false;
    }
    let next_instant = causal_close_ts.saturating_add(1);
    if active_tf.bucket_start_timestamp(next_instant)
        != active_tf.bucket_start_timestamp(bar_open_ts)
    {
        return false;
    }

    let symbol_trimmed = symbol.trim();
    let venue = if symbol_trimmed.is_empty() {
        None
    } else {
        Some(ExchangeVenue::infer_from_symbol_and_preset(
            symbol_trimmed,
            DataSourcePreset::CustomFile,
        ))
    };
    let last_base_open_ts =
        causal_close_ts.saturating_sub(base_tf.seconds().max(1).saturating_sub(1));

    if active_tf == Timeframe::W1
        && base_tf == Timeframe::D1
        && venue != Some(ExchangeVenue::CryptoSpotPerp)
    {
        // Use `last_base_open_ts` (NOT `causal_close_ts`) so non-midnight `D1` feeds like `SPY` (`14:30:00` UTC)
        // evaluate mid-week days as `incomplete = true` and the week's final open trading session (Friday, or
        // Thursday when Friday is an official VN/NYSE public holiday) as `incomplete = false` (`BUG-010`).
        let days_since_epoch = last_base_open_ts.div_euclid(86_400);
        let dow_mon0 = (days_since_epoch + 3).rem_euclid(7);
        if dow_mon0 >= 4 {
            return false;
        }
        let has_later_open_day_this_week = ((dow_mon0 + 1)..=4).any(|rem_dow| {
            let candidate_day = days_since_epoch + (rem_dow - dow_mon0);
            match venue {
                Some(
                    ExchangeVenue::Hose
                    | ExchangeVenue::Hnx
                    | ExchangeVenue::Upcom
                    | ExchangeVenue::Vn30Futures
                    | ExchangeVenue::VnIndexBenchmark,
                ) => crate::journal::is_vn_exchange_trading_day_days(candidate_day),
                Some(ExchangeVenue::UsEquities) => {
                    let (y, m, d) = crate::data::civil_from_days(candidate_day);
                    !crate::data::is_us_nyse_holiday_ymd(y, m, d)
                }
                _ => true,
            }
        });
        return has_later_open_day_this_week;
    }

    if base_tf.seconds() < 86_400 {
        let Some(venue) = venue else {
            // No exchange symbol provided (`is_bucket_incomplete_at_close`): enforce pure UTC bucket boundary.
            return true;
        };
        let bar_day = bar_open_ts.div_euclid(86_400);
        let close_day = causal_close_ts.div_euclid(86_400);
        let bar_tod = bar_open_ts.rem_euclid(86_400);
        let tod_close = causal_close_ts.rem_euclid(86_400);

        let is_vn_session = matches!(
            venue,
            ExchangeVenue::Vn30Futures
                | ExchangeVenue::Hose
                | ExchangeVenue::Hnx
                | ExchangeVenue::Upcom
                | ExchangeVenue::VnIndexBenchmark
        );
        if is_vn_session {
            const VN_MORNING_CLOSE_TOD_UTC: i64 = 4 * 3_600 + 29 * 60 + 59; // 04:29:59 UTC (11:30 ICT)
            const VN_AFTERNOON_CLOSE_TOD_UTC: i64 = 7 * 3_600 + 44 * 60 + 59; // 07:44:59 UTC (14:45 ICT)

            // Morning 1h (`04:00..04:29:59` UTC) has zero trading bars during 11:30..13:00 ICT lunch break;
            // monotonically stays closed once `tod_close >= 04:29:59 UTC` (`BUG-010`).
            if active_tf == Timeframe::H1
                && bar_tod == 4 * 3_600
                && (close_day > bar_day
                    || (close_day == bar_day && tod_close >= VN_MORNING_CLOSE_TOD_UTC))
            {
                return false;
            }

            // Afternoon session close: monotonically closed for any `causal_close_ts` at or past `07:44:59 UTC`
            // (`14:45 ICT`) on buckets opened at or before `07:44:59 UTC` — never dropping a bar at `08:00:00 UTC`
            // (`BUG-010`) while still guarding synthetic buckets opened after `07:45 UTC`.
            if bar_tod <= VN_AFTERNOON_CLOSE_TOD_UTC
                && (close_day > bar_day
                    || (close_day == bar_day && tod_close >= VN_AFTERNOON_CLOSE_TOD_UTC))
                && matches!(active_tf, Timeframe::H1 | Timeframe::H4 | Timeframe::D1)
            {
                return false;
            }
            if active_tf == Timeframe::W1
                && Timeframe::W1.bucket_start_timestamp(causal_close_ts)
                    == Timeframe::W1.bucket_start_timestamp(bar_open_ts)
            {
                let close_dow_mon0 = (close_day + 3).rem_euclid(7);
                let has_later_open_day = ((close_dow_mon0 + 1)..=4).any(|rem_dow| {
                    let cand_day = close_day + (rem_dow - close_dow_mon0);
                    crate::journal::is_vn_exchange_trading_day_days(cand_day)
                });
                if !has_later_open_day
                    && (close_dow_mon0 >= 5 || tod_close >= VN_AFTERNOON_CLOSE_TOD_UTC)
                {
                    return false;
                }
            }
        } else if venue == ExchangeVenue::UsEquities {
            // DST-aware NYSE/NASDAQ regular session close (`19:59:59 UTC` EDT / `20:59:59 UTC` EST),
            // monotonically closed once `tod_close >= us_close_tod` so stepping past `20:00`/`21:00 UTC`
            // never drops a bar (`BUG-010`).
            let us_close_tod = crate::journal::us_nyse_regular_close_tod_utc(close_day);

            if bar_tod <= us_close_tod
                && (close_day > bar_day || (close_day == bar_day && tod_close >= us_close_tod))
                && matches!(active_tf, Timeframe::H1 | Timeframe::H4 | Timeframe::D1)
            {
                return false;
            }
            if active_tf == Timeframe::W1
                && Timeframe::W1.bucket_start_timestamp(causal_close_ts)
                    == Timeframe::W1.bucket_start_timestamp(bar_open_ts)
            {
                let close_dow_mon0 = (close_day + 3).rem_euclid(7);
                let has_later_open_day = ((close_dow_mon0 + 1)..=4).any(|rem_dow| {
                    let cand_day = close_day + (rem_dow - close_dow_mon0);
                    let (y, m, d) = crate::data::civil_from_days(cand_day);
                    !crate::data::is_us_nyse_holiday_ymd(y, m, d)
                });
                if !has_later_open_day && (close_dow_mon0 >= 5 || tod_close >= us_close_tod) {
                    return false;
                }
            }
        }
    }

    true
}

/// Runs `config` causally across every feed in `feeds` using a bar-open `replay_cutoff_timestamp`.
///
/// For mixed-timeframe universes during active Bar Replay, prefer [`run_multi_symbol_battle_with_close_cutoff`]
/// passing the exact inclusive causal close instant `cursor_open_ts + active_base_tf.seconds() - 1`.
#[must_use]
pub fn run_multi_symbol_battle(
    feeds: &[WatchlistFeedEntry],
    preferred_timeframe: Timeframe,
    config: &BacktestConfig,
    ranking_metric: SweepRankingMetric,
    replay_cutoff_timestamp: Option<i64>,
) -> MultiSymbolBattleReport {
    let inferred_close_cutoff = replay_cutoff_timestamp.map(|ts| {
        if ts.rem_euclid(86_400) == 0 && preferred_timeframe >= Timeframe::D1 {
            ts.saturating_add(86_399)
        } else {
            ts.saturating_add(59)
        }
    });
    run_multi_symbol_battle_with_close_cutoff(
        feeds,
        preferred_timeframe,
        config,
        ranking_metric,
        inferred_close_cutoff,
    )
}

/// Runs `config` causally across every feed in `feeds` strictly gated by `replay_causal_close_timestamp`
/// (`[CRITICAL-01]` `DEF-001` cross-timeframe guard: coarse daily/15m bars whose closing instant exceeds
/// `replay_causal_close_timestamp` are withheld completely so future afternoon/intrabar prices never leak!).
#[must_use]
pub fn run_multi_symbol_battle_with_close_cutoff(
    feeds: &[WatchlistFeedEntry],
    preferred_timeframe: Timeframe,
    config: &BacktestConfig,
    ranking_metric: SweepRankingMetric,
    replay_causal_close_timestamp: Option<i64>,
) -> MultiSymbolBattleReport {
    run_multi_symbol_battle_with_universe(
        feeds,
        preferred_timeframe,
        config,
        ranking_metric,
        replay_causal_close_timestamp,
        None,
        None,
    )
}

/// Runs a single-symbol backtest gated by `universe` (`PointInTime` vs `RetrospectiveFixed`, `Milestone R18 / B4`):
/// - Pre-inclusion exchange bars warm up `PrecomputedFeatures` (`SMA`, `EMA`, `RSI`, `ATR`, `PrecomputedCatalogMatrix`)
///   causally with zero future leakage, while trade simulation executes strictly on active membership episodes.
/// - If an active `PointInTime` episode terminates at `ep_end < causal_candles.len()`, any open position is settled
///   on the final active bar close (`ep_end - 1`) with [`BacktestExitReason::UniverseRemoval`] so phantom exposure
///   never leaks into inactive / post-delisting periods.
#[must_use]
pub fn run_pit_episodes_backtest(
    symbol: impl Into<String>,
    timeframe: Timeframe,
    candles: &[Candle],
    config: &BacktestConfig,
    options: BacktestRunOptions,
    universe: &UniverseDefinition,
    mode_override: Option<UniverseMode>,
) -> BacktestRunResult {
    let symbol = symbol.into();
    let mut clean_cfg = config.clone();
    clean_cfg.sanitize();
    let causal_candles =
        slice_causal_series_for_symbol_and_options(Some(&symbol), candles, timeframe, options);
    let eval_mode = mode_override.unwrap_or(universe.default_mode);

    let make_empty = |sym: String, cfg: BacktestConfig| -> BacktestRunResult {
        let empty_sheet =
            compute_tearsheet(cfg.initial_cash, cfg.initial_cash, timeframe, &[], &[], 0.0);
        BacktestRunResult {
            symbol: sym,
            timeframe,
            config: cfg,
            bar_count: 0,
            first_timestamp: None,
            last_timestamp: None,
            equity_curve: Vec::new(),
            equity_values: Vec::new(),
            equity_idx: SeriesBlockIndex::default(),
            underwater_values: Vec::new(),
            underwater_idx: SeriesBlockIndex::default(),
            trades: Vec::new(),
            open_position: None,
            unexecuted_signals: Vec::new(),
            tearsheet: empty_sheet,
            split_bar_index: None,
            in_sample_tearsheet: None,
            out_of_sample_tearsheet: None,
            robustness: None,
        }
    };

    if causal_candles.is_empty() {
        return make_empty(symbol, clean_cfg);
    }

    if eval_mode == UniverseMode::RetrospectiveFixed {
        let eligible = UniverseResolver::is_symbol_active_on(
            universe,
            &symbol,
            SessionDate::from_utc_timestamp(0),
            Some(UniverseMode::RetrospectiveFixed),
        );
        if !eligible {
            return make_empty(symbol, clean_cfg);
        }
        return run_backtest_with_options(
            symbol,
            timeframe,
            causal_candles,
            &clean_cfg,
            BacktestRunOptions {
                replay_cutoff_timestamp: None,
                incomplete_tail_bar: options.incomplete_tail_bar,
            },
        );
    }

    // `UniverseMode::PointInTime`: historical PIT schedule governs constituent eligibility —
    // explicitly disable the static 2026 `lookup_qmv_profile` money-tier gate (`Fix 1`).
    clean_cfg.enforce_qmv_tier_domain_gate = false;
    // Identify maximal contiguous active index episodes `[ep_start..ep_end)`.
    let mut episodes: Vec<(usize, usize)> = Vec::new();
    let mut cur_start: Option<usize> = None;
    for (idx, c) in causal_candles.iter().enumerate() {
        let d = SessionDate::from_utc_timestamp(c.timestamp);
        let active = UniverseResolver::is_symbol_active_on(
            universe,
            &symbol,
            d,
            Some(UniverseMode::PointInTime),
        );
        match (cur_start, active) {
            (None, true) => cur_start = Some(idx),
            (Some(s), false) => {
                episodes.push((s, idx));
                cur_start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = cur_start {
        episodes.push((s, causal_candles.len()));
    }

    if episodes.is_empty() {
        return make_empty(symbol, clean_cfg);
    }
    if episodes.len() == 1 && episodes[0] == (0, causal_candles.len()) {
        return run_backtest_with_options(
            symbol,
            timeframe,
            causal_candles,
            &clean_cfg,
            BacktestRunOptions {
                replay_cutoff_timestamp: None,
                incomplete_tail_bar: options.incomplete_tail_bar,
            },
        );
    }

    let mut features =
        PrecomputedFeatures::build_with_shared_catalog(causal_candles, &clean_cfg, None);
    if !symbol.trim().is_empty() {
        features.venue =
            ExchangeVenue::infer_from_symbol_and_preset(&symbol, DataSourcePreset::CustomFile);
        if clean_cfg.enforce_qmv_tier_domain_gate {
            let sym_code = symbol
                .trim()
                .split(':')
                .next_back()
                .unwrap_or(symbol.trim());
            if let Some(prof) = crate::scanner::lookup_qmv_profile(sym_code)
                && (prof.money_tier == crate::scanner::QmvMoneyTier::Dt3
                    || (clean_cfg.preset == StrategyPresetKind::QmvSafeBottomDiv
                        && prof.money_tier != crate::scanner::QmvMoneyTier::Dt1))
            {
                features.tier_domain_blocked_long = true;
            }
            if features.qmv_blackbox_v2.is_some() {
                let lim = match features.venue {
                    ExchangeVenue::Upcom => 0.15,
                    ExchangeVenue::Hnx => 0.10,
                    ExchangeVenue::Hose => 0.07,
                    _ => 0.0,
                };
                let (bb_cal, _) = crate::indicators::compute_qmv_blackbox_v2_for_symbol(
                    Some(symbol.trim()),
                    causal_candles,
                    lim,
                );
                features.qmv_blackbox_v2 = Some(bb_cal);
            }
        }
    }
    let mut carry = SimulationCarryState::new(clean_cfg.initial_cash);
    let mut all_equity_curve: Vec<BacktestEquityPoint> = Vec::with_capacity(causal_candles.len());
    let mut all_trades: Vec<BacktestTrade> = Vec::new();
    let mut all_unexecuted: Vec<UnexecutedSignal> = Vec::new();
    let mut final_open_position: Option<OpenBacktestPosition> = None;
    let mut active_bar_count = 0_usize;
    let mut emit_cursor = 0_usize;

    let push_inactive_flat_bars =
        |from: usize,
         to: usize,
         carry_state: &SimulationCarryState,
         out_curve: &mut Vec<BacktestEquityPoint>| {
            let eq = carry_state.cash.max(0.0);
            let dd_abs = (carry_state.peak_equity - eq).max(0.0);
            let uw_pct = if carry_state.peak_equity > 0.0 && eq < carry_state.peak_equity {
                ((eq - carry_state.peak_equity) / carry_state.peak_equity) * 100.0
            } else {
                0.0
            };
            for (idx, bar) in causal_candles
                .iter()
                .enumerate()
                .take(to.min(causal_candles.len()))
                .skip(from)
            {
                out_curve.push(BacktestEquityPoint {
                    bar_index: idx,
                    timestamp: bar.timestamp,
                    equity: eq,
                    cash: eq,
                    drawdown_abs: dd_abs,
                    underwater_pct: uw_pct,
                    position_qty: 0.0,
                });
            }
        };

    let ep_count = episodes.len();
    let venue_allows_short = venue_allows_short_for_symbol(&symbol);
    for (ep_idx, &(ep_start, ep_end)) in episodes.iter().enumerate() {
        if emit_cursor < ep_start {
            push_inactive_flat_bars(emit_cursor, ep_start, &carry, &mut all_equity_curve);
        }
        let peak_before_ep = carry.peak_equity;
        let ep_incomplete_tail = options.incomplete_tail_bar && ep_end == causal_candles.len();
        let (mut sim_out, mut carry_out) = simulate_window_with_carry(
            causal_candles,
            ep_start,
            ep_end,
            timeframe,
            &clean_cfg,
            &features,
            ep_incomplete_tail,
            Some(carry),
            false,
            true,
            venue_allows_short,
        );
        active_bar_count += ep_end.saturating_sub(ep_start);
        carry_out.pending_order = None;

        // If the constituent leaves the PIT universe before the end of `causal_candles`, settle any open position
        // on its final active bar close (`ep_end - 1`) with `UniverseRemoval` so no phantom exposure crosses gaps.
        if ep_end < causal_candles.len()
            && let Some(mut pos) = carry_out.active_pos.take()
        {
            let last_active_idx = ep_end.saturating_sub(1);
            let last_candle = &causal_candles[last_active_idx];
            let exit_side = pos.side.exit_order_side();
            let raw_px = if last_candle.close.is_finite() && last_candle.close > 0.0 {
                last_candle.close
            } else if last_candle.open.is_finite() && last_candle.open > 0.0 {
                last_candle.open
            } else {
                pos.entry_price
            };
            let last_band = causal_daily_band(
                &features,
                causal_candles,
                last_active_idx,
                clean_cfg.enforce_vn_microstructure,
            );
            let exec_price = quantize_vn_exec_price(
                apply_slippage(raw_px, exit_side, clean_cfg.slippage_bps),
                exit_side,
                features.venue,
                last_band,
                clean_cfg.enforce_vn_microstructure,
            );
            pos.observe_price(raw_px);
            pos.observe_price(exec_price);
            close_position_into_trade(
                pos,
                last_active_idx,
                last_active_idx,
                true,
                last_candle.timestamp,
                exec_price,
                BacktestExitReason::UniverseRemoval,
                &clean_cfg,
                &mut carry_out.cash,
                &mut carry_out.next_trade_id,
                &mut sim_out.trades,
            );
            carry_out.cash = carry_out.cash.max(0.0);
            // Recompute peak strictly excluding any pre-liquidation mark-to-market spike on the final bar
            // (`BUG-034`: eliminates phantom peak equity & spurious drawdown from `UniverseRemoval` friction).
            let prior_len = sim_out.equity_curve.len().saturating_sub(1);
            let prior_ep_peak = sim_out.equity_curve[..prior_len]
                .iter()
                .map(|pt| pt.equity)
                .fold(peak_before_ep, f64::max);
            carry_out.peak_equity = prior_ep_peak.max(carry_out.cash);
            if let Some(last_pt) = sim_out.equity_curve.last_mut() {
                last_pt.equity = carry_out.cash;
                last_pt.cash = carry_out.cash;
                last_pt.position_qty = 0.0;
                last_pt.drawdown_abs = (carry_out.peak_equity - carry_out.cash).max(0.0);
                last_pt.underwater_pct =
                    if carry_out.peak_equity > 0.0 && carry_out.cash < carry_out.peak_equity {
                        ((carry_out.cash - carry_out.peak_equity) / carry_out.peak_equity) * 100.0
                    } else {
                        0.0
                    };
            }
            sim_out.open_position = None;
        }

        if ep_idx + 1 == ep_count {
            final_open_position = sim_out.open_position;
        }
        all_equity_curve.extend(sim_out.equity_curve);
        all_trades.extend(sim_out.trades);
        all_unexecuted.extend(sim_out.unexecuted_signals);
        emit_cursor = ep_end;
        carry = carry_out;
    }
    if emit_cursor < causal_candles.len() {
        push_inactive_flat_bars(
            emit_cursor,
            causal_candles.len(),
            &carry,
            &mut all_equity_curve,
        );
    }
    debug_assert_eq!(all_equity_curve.len(), causal_candles.len());

    let open_entry_fee = final_open_position
        .as_ref()
        .map_or(0.0, |pos| pos.entry_fee);
    let tearsheet = compute_tearsheet(
        clean_cfg.initial_cash,
        carry.cash,
        timeframe,
        &all_equity_curve,
        &all_trades,
        open_entry_fee,
    );

    let mut equity_values = Vec::with_capacity(all_equity_curve.len());
    let mut underwater_values = Vec::with_capacity(all_equity_curve.len());
    for pt in &all_equity_curve {
        equity_values.push(Some(pt.equity));
        underwater_values.push(Some(pt.underwater_pct));
    }
    let equity_idx = SeriesBlockIndex::build(&equity_values);
    let underwater_idx = SeriesBlockIndex::build(&underwater_values);

    let (split_bar_index, in_sample_tearsheet, out_of_sample_tearsheet, robustness) =
        if let Some(split_pct) = clean_cfg
            .in_sample_split_pct
            .filter(|_| all_equity_curve.len() >= 10)
        {
            let split_pos = ((all_equity_curve.len() as f64 * split_pct).round() as usize)
                .clamp(4, all_equity_curve.len() - 4);
            let split_abs_idx = all_equity_curve[split_pos].bar_index;
            let is_curve = &all_equity_curve[..split_pos];
            let oos_curve = &all_equity_curve[split_pos..];
            let is_final_eq = is_curve
                .last()
                .map_or(clean_cfg.initial_cash, |pt| pt.equity);
            let is_final_cash = is_curve.last().map_or(clean_cfg.initial_cash, |pt| pt.cash);
            let trade_split_pos = all_trades.partition_point(|t| t.exit_bar_index < split_abs_idx);
            let is_trades = &all_trades[..trade_split_pos];
            let oos_trades = &all_trades[trade_split_pos..];
            let (is_open_fee, oos_open_fee) = match final_open_position.as_ref() {
                Some(pos) if pos.entry_bar_index < split_abs_idx => (pos.entry_fee, 0.0),
                Some(pos) => (0.0, pos.entry_fee),
                None => (0.0, 0.0),
            };
            let is_sheet = compute_tearsheet(
                clean_cfg.initial_cash,
                is_final_cash,
                timeframe,
                is_curve,
                is_trades,
                is_open_fee,
            );
            let oos_sheet = compute_tearsheet(
                is_final_eq,
                carry.cash,
                timeframe,
                oos_curve,
                oos_trades,
                oos_open_fee,
            );
            let verdict = evaluate_robustness(&is_sheet, &oos_sheet);
            (
                Some(split_abs_idx),
                Some(is_sheet),
                Some(oos_sheet),
                Some(verdict),
            )
        } else {
            (None, None, None, None)
        };

    BacktestRunResult {
        symbol,
        timeframe,
        config: clean_cfg,
        bar_count: active_bar_count,
        first_timestamp: all_equity_curve.first().map(|pt| pt.timestamp),
        last_timestamp: all_equity_curve.last().map(|pt| pt.timestamp),
        equity_curve: all_equity_curve,
        equity_values,
        equity_idx,
        underwater_values,
        underwater_idx,
        trades: all_trades,
        open_position: final_open_position,
        unexecuted_signals: all_unexecuted,
        tearsheet,
        split_bar_index,
        in_sample_tearsheet,
        out_of_sample_tearsheet,
        robustness,
    }
}

/// Runs `config` causally across `feeds`, optionally gated by a versioned [`UniverseDefinition`]
/// (`PointInTime` vs `RetrospectiveFixed`, `Milestone R18 / B4`).
#[must_use]
pub fn run_multi_symbol_battle_with_universe(
    feeds: &[WatchlistFeedEntry],
    preferred_timeframe: Timeframe,
    config: &BacktestConfig,
    ranking_metric: SweepRankingMetric,
    replay_causal_close_timestamp: Option<i64>,
    universe: Option<&UniverseDefinition>,
    mode_override: Option<UniverseMode>,
) -> MultiSymbolBattleReport {
    let mut clean_cfg = config.clone();
    clean_cfg.sanitize();

    let (universe_id, universe_mode, is_point_in_time, survivor_bias_caveat) = match universe {
        Some(u) => {
            let eff_mode = mode_override.unwrap_or(u.default_mode);
            let is_pit = eff_mode == UniverseMode::PointInTime;
            let caveat = if is_pit {
                None
            } else {
                let eff_lbl = u
                    .effective_from
                    .map_or_else(|| "curated".to_owned(), |d| d.to_iso_string());
                Some(format!(
                    "RETROSPECTIVE_FIXED MODE ({} @ {}): Fixed constituent snapshot (effective {eff_lbl}) carries survivorship bias.",
                    u.universe_id, u.version
                ))
            };
            (Some(u.universe_id.clone()), Some(eff_mode), is_pit, caveat)
        }
        None => (
            None,
            None,
            false,
            Some(
                "UNIVERSE_UNGATED: Evaluated across active Watchlist feeds without Point-In-Time (PIT) membership schedule."
                    .to_owned(),
            ),
        ),
    };

    let mut rows = Vec::with_capacity(feeds.len());
    for feed in feeds {
        let effective_tf = if feed.base_timeframe.can_aggregate_to(preferred_timeframe) {
            preferred_timeframe
        } else {
            feed.base_timeframe
        };
        let base_bar_span = feed.base_timeframe.seconds().max(1).saturating_sub(1);
        let closed_base_slice: &[Candle] = match replay_causal_close_timestamp {
            None => &feed.candles,
            Some(close_cut) => {
                let end = feed
                    .candles
                    .partition_point(|c| c.timestamp.saturating_add(base_bar_span) <= close_cut);
                &feed.candles[..end]
            }
        };
        if closed_base_slice.is_empty() {
            continue;
        }

        let series_cow: Vec<Candle>;
        let series_ref: &[Candle] = if effective_tf == feed.base_timeframe {
            closed_base_slice
        } else {
            match aggregate_ohlcv(closed_base_slice, feed.base_timeframe, effective_tf) {
                Ok(v) => {
                    series_cow = v;
                    &series_cow
                }
                Err(_) => continue,
            }
        };

        if series_ref.is_empty() {
            continue;
        }

        let incomplete_tail = match (replay_causal_close_timestamp, series_ref.last()) {
            (Some(close_cut), Some(last_bar)) => {
                let last_feed_close_ts = closed_base_slice
                    .last()
                    .map_or(close_cut, |c| c.timestamp.saturating_add(base_bar_span));
                is_bucket_incomplete_at_close_for_symbol(
                    &feed.symbol,
                    last_bar.timestamp,
                    close_cut,
                    feed.base_timeframe,
                    effective_tf,
                ) && is_bucket_incomplete_at_close_for_symbol(
                    &feed.symbol,
                    last_bar.timestamp,
                    last_feed_close_ts,
                    feed.base_timeframe,
                    effective_tf,
                )
            }
            _ => false,
        };

        let feed_cfg = normalize_config_for_universe_feed(&clean_cfg, feed.preset, effective_tf);
        let run_opts = BacktestRunOptions {
            replay_cutoff_timestamp: None,
            incomplete_tail_bar: incomplete_tail,
        };
        let res = match universe {
            Some(u) => run_pit_episodes_backtest(
                feed.symbol.clone(),
                effective_tf,
                series_ref,
                &feed_cfg,
                run_opts,
                u,
                mode_override,
            ),
            None => run_backtest_with_options(
                feed.symbol.clone(),
                effective_tf,
                series_ref,
                &feed_cfg,
                run_opts,
            ),
        };
        if universe.is_some() && res.bar_count == 0 {
            continue;
        }
        rows.push(SymbolBattleRow {
            rank: 0,
            instrument_id: feed.instrument_id.clone(),
            symbol: feed.symbol.clone(),
            source_label: feed.preset.short_label().to_owned(),
            timeframe: effective_tf,
            bar_count: res.bar_count,
            tearsheet: res.tearsheet,
            robustness: res.robustness,
        });
    }

    rows.sort_by(|a, b| {
        compare_tearsheets_desc(&a.tearsheet, &b.tearsheet, ranking_metric)
            .then_with(|| a.symbol.cmp(&b.symbol))
            .then_with(|| a.instrument_id.cmp(&b.instrument_id))
    });

    let mut profitable_symbols = 0_usize;
    let mut sum_return_pct = 0.0_f64;
    for (i, row) in rows.iter_mut().enumerate() {
        row.rank = i + 1;
        if row.tearsheet.total_return_pct > 0.0 {
            profitable_symbols += 1;
        }
        sum_return_pct += row.tearsheet.total_return_pct;
    }
    let average_return_pct = if rows.is_empty() {
        0.0
    } else {
        sum_return_pct / (rows.len() as f64)
    };

    MultiSymbolBattleReport {
        preset: clean_cfg.preset,
        ranking_metric,
        rows,
        profitable_symbols,
        average_return_pct,
        universe_id,
        universe_mode,
        is_point_in_time,
        survivor_bias_caveat,
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn simulate_window_with_features(
    candles: &[Candle],
    start_idx: usize,
    end_idx: usize,
    timeframe: Timeframe,
    config: &BacktestConfig,
    features: &PrecomputedFeatures,
    incomplete_tail_bar: bool,
    venue_allows_short: bool,
) -> WindowSimulationOutput {
    let (out, _) = simulate_window_with_carry(
        candles,
        start_idx,
        end_idx,
        timeframe,
        config,
        features,
        incomplete_tail_bar,
        None,
        false,
        false,
        venue_allows_short,
    );
    out
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn simulate_window_with_carry(
    candles: &[Candle],
    start_idx: usize,
    end_idx: usize,
    timeframe: Timeframe,
    config: &BacktestConfig,
    features: &PrecomputedFeatures,
    incomplete_tail_bar: bool,
    carry_in: Option<SimulationCarryState>,
    allow_handoff_at_end: bool,
    use_absolute_indices: bool,
    venue_allows_short: bool,
) -> (WindowSimulationOutput, SimulationCarryState) {
    simulate_window_with_carry_and_magnifier(
        candles,
        start_idx,
        end_idx,
        timeframe,
        config,
        features,
        incomplete_tail_bar,
        carry_in,
        allow_handoff_at_end,
        use_absolute_indices,
        venue_allows_short,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn simulate_window_with_carry_and_magnifier(
    candles: &[Candle],
    start_idx: usize,
    end_idx: usize,
    timeframe: Timeframe,
    config: &BacktestConfig,
    features: &PrecomputedFeatures,
    incomplete_tail_bar: bool,
    carry_in: Option<SimulationCarryState>,
    allow_handoff_at_end: bool,
    use_absolute_indices: bool,
    venue_allows_short: bool,
    intrabar_candles: Option<&[Candle]>,
) -> (WindowSimulationOutput, SimulationCarryState) {
    let end = end_idx.min(candles.len());
    let start = start_idx.min(end);
    let span = end.saturating_sub(start);
    let min_hold_bars = effective_min_holding_bars(config.risk.min_holding_bars, timeframe);

    let init = carry_in.unwrap_or_else(|| SimulationCarryState::new(config.initial_cash));
    let mut cash = init.cash;
    let mut peak_equity = init.peak_equity;
    let mut active_pos: Option<ActivePositionState> = init.active_pos;
    let mut pending_order: Option<PendingStrategyOrder> = init.pending_order;
    let mut working_limit: Option<WorkingLimitEntry> = init.working_limit;
    let mut next_trade_id = init.next_trade_id;

    let mut equity_curve = Vec::with_capacity(span);
    let mut trades = Vec::new();
    let mut unexecuted_signals = Vec::new();

    for i in start..end {
        let candle = &candles[i];
        let out_bar_idx = if use_absolute_indices { i } else { i - start };
        let valid_open = candle.open.is_finite() && candle.open > 0.0;
        let valid_close = candle.close.is_finite() && candle.close > 0.0;
        let vn_band = causal_daily_band(features, candles, i, config.enforce_vn_microstructure);
        let locked_floor_no_bid =
            vn_band.is_some_and(|b| is_session_locked_floor_no_bid(candle, b.band));

        // STEP A: Execute pending close-of-bar signal from `i - 1` at `Open[i]` (`BT-TIME-001`).
        if let Some(order) = pending_order.take() {
            match order {
                PendingStrategyOrder::Exit { signal_bar, reason } => {
                    if let Some(mut pos) = active_pos.take() {
                        let unlocked_qty = pos.unlocked_quantity_at(
                            i,
                            min_hold_bars,
                            timeframe,
                            features.venue,
                            config.enforce_vn_microstructure,
                        );
                        if unlocked_qty <= 1.0e-9 {
                            active_pos = Some(pos);
                        } else if pos.side == PositionSide::Long && locked_floor_no_bid {
                            // Vietnam `trắng bên mua`: cannot sell into a locked-floor session; defer to next bar!
                            active_pos = Some(pos);
                            if i + 1 < end || allow_handoff_at_end {
                                pending_order =
                                    Some(PendingStrategyOrder::Exit { signal_bar, reason });
                            } else {
                                unexecuted_signals.push(UnexecutedSignal {
                                    signal_bar_index: out_bar_idx,
                                    timestamp: candle.timestamp,
                                    side: PositionSide::Long,
                                    is_exit: true,
                                    reason: UnfilledReason::LimitLocked,
                                });
                            }
                        } else {
                            let exit_side = pos.side.exit_order_side();
                            let raw_px = if valid_open {
                                candle.open
                            } else if valid_close {
                                candle.close
                            } else {
                                pos.entry_price
                            };
                            let exec_price = quantize_vn_exec_price(
                                apply_slippage(raw_px, exit_side, config.slippage_bps),
                                exit_side,
                                features.venue,
                                vn_band,
                                config.enforce_vn_microstructure,
                            );
                            pos.observe_price(raw_px);
                            pos.observe_price(exec_price);
                            if unlocked_qty + 1.0e-9 >= pos.quantity {
                                close_position_into_trade(
                                    pos,
                                    i,
                                    out_bar_idx,
                                    use_absolute_indices,
                                    candle.timestamp,
                                    exec_price,
                                    reason,
                                    config,
                                    &mut cash,
                                    &mut next_trade_id,
                                    &mut trades,
                                );
                            } else {
                                partial_close_position_into_trade(
                                    &mut pos,
                                    unlocked_qty,
                                    i,
                                    out_bar_idx,
                                    use_absolute_indices,
                                    candle.timestamp,
                                    exec_price,
                                    reason,
                                    config,
                                    &mut cash,
                                    &mut next_trade_id,
                                    &mut trades,
                                );
                                active_pos = Some(pos);
                            }
                        }
                    }
                }
                PendingStrategyOrder::PartialExit {
                    fraction_bits,
                    signal_bar,
                    reason,
                } => {
                    if let Some(mut pos) = active_pos.take() {
                        let unlocked_qty = pos.unlocked_quantity_at(
                            i,
                            min_hold_bars,
                            timeframe,
                            features.venue,
                            config.enforce_vn_microstructure,
                        );
                        let frac = f64::from_bits(fraction_bits).clamp(0.1, 1.0);
                        if unlocked_qty <= 1.0e-9 {
                            active_pos = Some(pos);
                        } else if pos.side == PositionSide::Long && locked_floor_no_bid {
                            active_pos = Some(pos);
                            if i + 1 < end || allow_handoff_at_end {
                                pending_order = Some(PendingStrategyOrder::PartialExit {
                                    fraction_bits,
                                    signal_bar,
                                    reason,
                                });
                            }
                        } else {
                            let raw_target = pos.quantity * frac;
                            let mut exec_qty = raw_target.min(unlocked_qty);
                            if config.lot_step >= 1.0 && exec_qty + 1.0e-9 < unlocked_qty {
                                exec_qty = (exec_qty / config.lot_step).floor() * config.lot_step;
                                if exec_qty < MIN_ORDER_QUANTITY {
                                    exec_qty = unlocked_qty;
                                }
                            }
                            let exit_side = pos.side.exit_order_side();
                            let raw_px = if valid_open {
                                candle.open
                            } else if valid_close {
                                candle.close
                            } else {
                                pos.entry_price
                            };
                            let exec_price = quantize_vn_exec_price(
                                apply_slippage(raw_px, exit_side, config.slippage_bps),
                                exit_side,
                                features.venue,
                                vn_band,
                                config.enforce_vn_microstructure,
                            );
                            pos.observe_price(raw_px);
                            pos.observe_price(exec_price);
                            pos.rescued_half = true;
                            if exec_qty + 1.0e-9 >= pos.quantity {
                                close_position_into_trade(
                                    pos,
                                    i,
                                    out_bar_idx,
                                    use_absolute_indices,
                                    candle.timestamp,
                                    exec_price,
                                    reason,
                                    config,
                                    &mut cash,
                                    &mut next_trade_id,
                                    &mut trades,
                                );
                            } else if exec_qty >= MIN_ORDER_QUANTITY {
                                partial_close_position_into_trade(
                                    &mut pos,
                                    exec_qty,
                                    i,
                                    out_bar_idx,
                                    use_absolute_indices,
                                    candle.timestamp,
                                    exec_price,
                                    reason,
                                    config,
                                    &mut cash,
                                    &mut next_trade_id,
                                    &mut trades,
                                );
                                active_pos = Some(pos);
                            } else {
                                active_pos = Some(pos);
                            }
                        }
                    }
                }
                PendingStrategyOrder::Reverse {
                    new_side,
                    signal_bar,
                } => {
                    if let Some(mut pos) = active_pos.take() {
                        let unlocked_qty = pos.unlocked_quantity_at(
                            i,
                            min_hold_bars,
                            timeframe,
                            features.venue,
                            config.enforce_vn_microstructure,
                        );
                        if unlocked_qty <= 1.0e-9 {
                            active_pos = Some(pos);
                        } else if pos.side == PositionSide::Long && locked_floor_no_bid {
                            active_pos = Some(pos);
                            if i + 1 < end || allow_handoff_at_end {
                                pending_order = Some(PendingStrategyOrder::Reverse {
                                    new_side,
                                    signal_bar,
                                });
                            }
                        } else {
                            let exit_side = pos.side.exit_order_side();
                            let raw_px = if valid_open {
                                candle.open
                            } else if valid_close {
                                candle.close
                            } else {
                                pos.entry_price
                            };
                            let exec_price = quantize_vn_exec_price(
                                apply_slippage(raw_px, exit_side, config.slippage_bps),
                                exit_side,
                                features.venue,
                                vn_band,
                                config.enforce_vn_microstructure,
                            );
                            pos.observe_price(raw_px);
                            pos.observe_price(exec_price);
                            if unlocked_qty + 1.0e-9 >= pos.quantity {
                                close_position_into_trade(
                                    pos,
                                    i,
                                    out_bar_idx,
                                    use_absolute_indices,
                                    candle.timestamp,
                                    exec_price,
                                    BacktestExitReason::SignalReversal,
                                    config,
                                    &mut cash,
                                    &mut next_trade_id,
                                    &mut trades,
                                );
                            } else {
                                partial_close_position_into_trade(
                                    &mut pos,
                                    unlocked_qty,
                                    i,
                                    out_bar_idx,
                                    use_absolute_indices,
                                    candle.timestamp,
                                    exec_price,
                                    BacktestExitReason::SignalReversal,
                                    config,
                                    &mut cash,
                                    &mut next_trade_id,
                                    &mut trades,
                                );
                                active_pos = Some(pos);
                            }
                        }
                    }
                    let side_permitted = config.direction_mode.allows_side(new_side)
                        && (venue_allows_short || new_side == PositionSide::Long);
                    if active_pos.is_none() && side_permitted {
                        let sig_out = if use_absolute_indices {
                            signal_bar
                        } else {
                            signal_bar.saturating_sub(start)
                        };
                        try_open_position_at_open(
                            new_side,
                            sig_out,
                            i,
                            start,
                            min_hold_bars,
                            timeframe,
                            candles,
                            candle,
                            None,
                            vn_band,
                            config,
                            features,
                            &mut cash,
                            &mut active_pos,
                            &mut unexecuted_signals,
                        );
                    }
                }
                PendingStrategyOrder::Entry { side, signal_bar } => {
                    let side_permitted = config.direction_mode.allows_side(side)
                        && (venue_allows_short || side == PositionSide::Long);
                    if active_pos.is_none() && side_permitted {
                        let sig_out = if use_absolute_indices {
                            signal_bar
                        } else {
                            signal_bar.saturating_sub(start)
                        };
                        let mut deferred_to_limit = false;
                        let mut limit_fill_override: Option<f64> = None;
                        if side == PositionSide::Long
                            && i >= 1
                            && valid_open
                            && let Some(max_gap) = config.risk.max_entry_gap_up_pct
                        {
                            let prev_c = candles[i - 1].close;
                            if prev_c.is_finite()
                                && prev_c > 0.0
                                && candle.open > prev_c * (1.0 + max_gap * 0.01)
                            {
                                let touch_cand = features
                                    .pa_nukida
                                    .get(i - 1)
                                    .and_then(|n| n.active_123bo)
                                    .filter(|b| {
                                        b.direction == crate::indicators::NukidaDirection::Long
                                            && b.touch_line >= prev_c * 0.94
                                            && b.touch_line <= prev_c * (1.0 + max_gap * 0.01)
                                    })
                                    .map(|b| b.touch_line)
                                    .unwrap_or(prev_c * 1.005);
                                if candle.low.is_finite() && candle.low <= touch_cand {
                                    limit_fill_override = Some(touch_cand);
                                } else if config.risk.limit_retest_touch_bars >= 2 {
                                    working_limit = Some(WorkingLimitEntry {
                                        side,
                                        signal_bar_local: sig_out,
                                        limit_px: touch_cand,
                                        max_runaway_px: prev_c * 1.085,
                                        expires_bar_abs: i
                                            + (config.risk.limit_retest_touch_bars as usize)
                                            - 1,
                                    });
                                    deferred_to_limit = true;
                                } else {
                                    unexecuted_signals.push(UnexecutedSignal {
                                        signal_bar_index: sig_out,
                                        timestamp: candle.timestamp,
                                        side,
                                        is_exit: false,
                                        reason: UnfilledReason::GapExceededLimit,
                                    });
                                    deferred_to_limit = true;
                                }
                            }
                        }
                        if !deferred_to_limit {
                            working_limit = None;
                            try_open_position_at_open(
                                side,
                                sig_out,
                                i,
                                start,
                                min_hold_bars,
                                timeframe,
                                candles,
                                candle,
                                limit_fill_override,
                                vn_band,
                                config,
                                features,
                                &mut cash,
                                &mut active_pos,
                                &mut unexecuted_signals,
                            );
                        }
                    }
                }
                PendingStrategyOrder::ScaleIn { side, signal_bar } => {
                    let side_permitted = config.direction_mode.allows_side(side)
                        && (venue_allows_short || side == PositionSide::Long);
                    if let Some(pos) = active_pos.as_mut()
                        && pos.side == side
                        && side_permitted
                    {
                        let sig_out = if use_absolute_indices {
                            signal_bar
                        } else {
                            signal_bar.saturating_sub(start)
                        };
                        try_scale_in_position_at_open(
                            pos,
                            sig_out,
                            i,
                            min_hold_bars,
                            timeframe,
                            candles,
                            candle,
                            vn_band,
                            config,
                            features,
                            &mut cash,
                            &mut unexecuted_signals,
                        );
                    }
                }
            }
        } else if active_pos.is_none()
            && let Some(wl) = working_limit
        {
            if valid_open && candle.low.is_finite() && candle.low <= wl.limit_px {
                working_limit = None;
                try_open_position_at_open(
                    wl.side,
                    wl.signal_bar_local,
                    i,
                    start,
                    min_hold_bars,
                    timeframe,
                    candles,
                    candle,
                    Some(wl.limit_px.min(candle.open)),
                    vn_band,
                    config,
                    features,
                    &mut cash,
                    &mut active_pos,
                    &mut unexecuted_signals,
                );
            } else if (candle.high.is_finite() && candle.high >= wl.max_runaway_px)
                || i >= wl.expires_bar_abs
            {
                working_limit = None;
                unexecuted_signals.push(UnexecutedSignal {
                    signal_bar_index: wl.signal_bar_local,
                    timestamp: candle.timestamp,
                    side: wl.side,
                    is_exit: false,
                    reason: UnfilledReason::GapExceededLimit,
                });
            }
        }

        // STEP B: Evaluate Margin Insolvency (`[CRITICAL-03]`) & Intrabar Protective `SL`, `TP1`, `TP`, `TrailingStop`.
        if let Some(mut pos) = active_pos.take() {
            let is_after_entry_bar = i > pos.entry_bar_abs;
            let exit_side = pos.side.exit_order_side();
            let unlocked_qty = pos.unlocked_quantity_at(
                i,
                min_hold_bars,
                timeframe,
                features.venue,
                config.enforce_vn_microstructure,
            );
            let voluntary_unlocked = unlocked_qty > 1.0e-9;
            let all_unlocked = unlocked_qty + 1.0e-9 >= pos.quantity;
            let suppress_long_exit_locked_floor =
                pos.side == PositionSide::Long && locked_floor_no_bid;
            let eff_stop = if voluntary_unlocked && !suppress_long_exit_locked_floor {
                pos.effective_stop()
            } else {
                None
            };
            let tp_opt = if voluntary_unlocked {
                pos.take_profit
            } else {
                None
            };
            let tp1_opt = if voluntary_unlocked && !pos.scaled_out_tp1 {
                pos.tp1_price
            } else {
                None
            };
            let liq_raw_opt = if suppress_long_exit_locked_floor {
                None
            } else {
                compute_bankruptcy_raw_price(&pos, cash, config)
            };

            // Combine protective `eff_stop` and involuntary `MarginLiquidation` into the tighter adverse stop!
            let effective_adverse_stop: Option<(f64, BacktestExitReason)> =
                match (eff_stop, liq_raw_opt) {
                    (Some((sl_px, sl_reason)), Some(liq_px)) => match pos.side {
                        PositionSide::Long => {
                            if liq_px >= sl_px {
                                Some((liq_px, BacktestExitReason::MarginLiquidation))
                            } else {
                                Some((sl_px, sl_reason))
                            }
                        }
                        PositionSide::Short => {
                            if liq_px <= sl_px {
                                Some((liq_px, BacktestExitReason::MarginLiquidation))
                            } else {
                                Some((sl_px, sl_reason))
                            }
                        }
                    },
                    (Some(s), None) => Some(s),
                    (None, Some(liq_px)) => Some((liq_px, BacktestExitReason::MarginLiquidation)),
                    (None, None) => None,
                };

            let bar_end_ts = candles
                .get(i + 1)
                .map(|c| c.timestamp)
                .unwrap_or_else(|| candle.timestamp.saturating_add(timeframe.seconds().max(60)));

            // 1. Gap-Open check at `Open[i]` (only when `i > pos.entry_bar_abs` and `Open[i]` is valid finite > 0).
            let gap_trigger: Option<(f64, BacktestExitReason)> = if is_after_entry_bar && valid_open
            {
                let open_exec = apply_slippage(candle.open, exit_side, config.slippage_bps);
                let open_insolvent = net_equity_after_exit(&pos, cash, open_exec, config) <= 0.0;
                match pos.side {
                    PositionSide::Long => {
                        if let Some((_, reason)) =
                            effective_adverse_stop.filter(|(px, _)| candle.open <= *px)
                        {
                            let final_reason = if open_insolvent {
                                BacktestExitReason::MarginLiquidation
                            } else {
                                reason
                            };
                            Some((candle.open, final_reason))
                        } else if open_insolvent {
                            Some((candle.open, final_reason_or_liq()))
                        } else if tp_opt.is_some_and(|px| candle.open >= px) {
                            Some((candle.open, BacktestExitReason::TakeProfit))
                        } else {
                            None
                        }
                    }
                    PositionSide::Short => {
                        if let Some((_, reason)) =
                            effective_adverse_stop.filter(|(px, _)| candle.open >= *px)
                        {
                            let final_reason = if open_insolvent {
                                BacktestExitReason::MarginLiquidation
                            } else {
                                reason
                            };
                            Some((candle.open, final_reason))
                        } else if open_insolvent {
                            Some((candle.open, BacktestExitReason::MarginLiquidation))
                        } else if tp_opt.is_some_and(|px| candle.open <= px) {
                            Some((candle.open, BacktestExitReason::TakeProfit))
                        } else {
                            None
                        }
                    }
                }
            } else {
                None
            };

            if let Some((gap_raw_px, reason)) = gap_trigger {
                let exec_price = quantize_vn_exec_price(
                    apply_slippage(gap_raw_px, exit_side, config.slippage_bps),
                    exit_side,
                    features.venue,
                    vn_band,
                    config.enforce_vn_microstructure,
                );
                pos.observe_price(candle.open);
                pos.observe_price(exec_price);
                if all_unlocked || reason == BacktestExitReason::MarginLiquidation {
                    close_position_into_trade(
                        pos,
                        i,
                        out_bar_idx,
                        use_absolute_indices,
                        candle.timestamp,
                        exec_price,
                        reason,
                        config,
                        &mut cash,
                        &mut next_trade_id,
                        &mut trades,
                    );
                } else {
                    partial_close_position_into_trade(
                        &mut pos,
                        unlocked_qty,
                        i,
                        out_bar_idx,
                        use_absolute_indices,
                        candle.timestamp,
                        exec_price,
                        reason,
                        config,
                        &mut cash,
                        &mut next_trade_id,
                        &mut trades,
                    );
                    pos.update_excursions(candle);
                    ratchet_trailing_stop_post_close(&mut pos, candle, i, config, features);
                    active_pos = Some(pos);
                }
            } else {
                if is_after_entry_bar {
                    pos.observe_price(candle.open);
                }
                // 2. Intrabar `[Low, High]` check with optional Bar Magnifier chronological tie-breaker!
                let sl_hit_opt = match pos.side {
                    PositionSide::Long => {
                        let moved_adversely = is_after_entry_bar || candle.low < candle.open;
                        if moved_adversely {
                            effective_adverse_stop.filter(|(px, _)| candle.low <= *px)
                        } else {
                            None
                        }
                    }
                    PositionSide::Short => {
                        let moved_adversely = is_after_entry_bar || candle.high > candle.open;
                        if moved_adversely {
                            effective_adverse_stop.filter(|(px, _)| candle.high >= *px)
                        } else {
                            None
                        }
                    }
                };
                let tp_hit_opt = match pos.side {
                    PositionSide::Long => tp_opt.filter(|px| candle.high >= *px),
                    PositionSide::Short => tp_opt.filter(|px| candle.low <= *px),
                };
                let tp1_hit_opt = match pos.side {
                    PositionSide::Long => tp1_opt.filter(|px| candle.high >= *px),
                    PositionSide::Short => tp1_opt.filter(|px| candle.low <= *px),
                };

                let intrabar_trigger = match (sl_hit_opt, tp_hit_opt) {
                    (Some((sl_px, reason)), Some(tp_px)) => {
                        let tp_first = config.risk.use_bar_magnifier
                            && intrabar_candles.is_some_and(|subs| {
                                resolve_dual_touch_with_magnifier(
                                    pos.side,
                                    sl_px,
                                    tp_px,
                                    candle.timestamp,
                                    bar_end_ts,
                                    subs,
                                ) == Some(true)
                            });
                        if tp_first {
                            Some((tp_px, BacktestExitReason::TakeProfit, false))
                        } else {
                            Some((sl_px, reason, true))
                        }
                    }
                    (Some((sl_px, reason)), None) => Some((sl_px, reason, true)),
                    (None, Some(tp_px)) => Some((tp_px, BacktestExitReason::TakeProfit, false)),
                    (None, None) => None,
                };

                // Optional partial TP1 scale-out if TP1 triggered before full exit (or solo on bar)!
                let mut current_unlocked = unlocked_qty;
                if let (Some(tp1_px), Some(scale_pct)) = (tp1_hit_opt, config.risk.scale_out_pct) {
                    let allow_tp1 = match intrabar_trigger {
                        None => true,
                        Some((_, BacktestExitReason::TakeProfit, false)) => false,
                        Some((sl_px, _, true)) => {
                            config.risk.use_bar_magnifier
                                && intrabar_candles.is_some_and(|subs| {
                                    resolve_dual_touch_with_magnifier(
                                        pos.side,
                                        sl_px,
                                        tp1_px,
                                        candle.timestamp,
                                        bar_end_ts,
                                        subs,
                                    ) == Some(true)
                                })
                        }
                        Some(_) => false,
                    };
                    if allow_tp1 && current_unlocked > 1.0e-9 {
                        let raw_part_qty = current_unlocked * (scale_pct * 0.01);
                        let part_qty = if config.lot_step >= 1.0 {
                            (raw_part_qty / config.lot_step).floor() * config.lot_step
                        } else {
                            raw_part_qty
                        };
                        if part_qty >= MIN_ORDER_QUANTITY && part_qty + 1.0e-9 < pos.quantity {
                            let raw_tp1_px = if is_after_entry_bar && valid_open {
                                match pos.side {
                                    PositionSide::Long if candle.open >= tp1_px => candle.open,
                                    PositionSide::Short if candle.open <= tp1_px => candle.open,
                                    _ => tp1_px,
                                }
                            } else {
                                tp1_px
                            };
                            let exec_tp1 = quantize_vn_exec_price(
                                apply_slippage(raw_tp1_px, exit_side, config.slippage_bps),
                                exit_side,
                                features.venue,
                                vn_band,
                                config.enforce_vn_microstructure,
                            );
                            pos.observe_price(raw_tp1_px);
                            pos.observe_price(exec_tp1);
                            partial_close_position_into_trade(
                                &mut pos,
                                part_qty,
                                i,
                                out_bar_idx,
                                use_absolute_indices,
                                candle.timestamp,
                                exec_tp1,
                                BacktestExitReason::TakeProfit,
                                config,
                                &mut cash,
                                &mut next_trade_id,
                                &mut trades,
                            );
                            pos.scaled_out_tp1 = true;
                            current_unlocked = (current_unlocked - part_qty).max(0.0);
                        }
                    }
                }

                // `v3.2.1` Hybrid Offense (`Core-Trend 50% + Swing-Trim 50%`):
                // When `wave_2_3_swing_stop` is hit while `intrabar_trigger` has NOT closed 100% of the position,
                // bank `50%` of unlocked shares at the `2/3`-wave profit stop and raise the remaining `50%` Core-Trend
                // tranche's floor to `entry_price` (breakeven), letting it ride `SMA(50)` / `Kijun(18)`!
                if !pos.scaled_out_tp1
                    && intrabar_trigger.is_none()
                    && current_unlocked > 1.0e-9
                    && !suppress_long_exit_locked_floor
                    && pos.side == PositionSide::Long
                    && let Some(swing_stop_px) = pos.wave_2_3_swing_stop
                    && (is_after_entry_bar || candle.low < candle.open)
                    && candle.low <= swing_stop_px
                {
                    let raw_half = current_unlocked * 0.5;
                    let part_qty = if config.lot_step >= 1.0 {
                        (raw_half / config.lot_step).floor() * config.lot_step
                    } else {
                        raw_half
                    };
                    if part_qty >= MIN_ORDER_QUANTITY && part_qty + 1.0e-9 < pos.quantity {
                        let raw_swing_px =
                            if is_after_entry_bar && valid_open && candle.open <= swing_stop_px {
                                candle.open
                            } else {
                                swing_stop_px
                            };
                        let exec_swing = quantize_vn_exec_price(
                            apply_slippage(raw_swing_px, exit_side, config.slippage_bps),
                            exit_side,
                            features.venue,
                            vn_band,
                            config.enforce_vn_microstructure,
                        );
                        pos.observe_price(raw_swing_px);
                        pos.observe_price(exec_swing);
                        partial_close_position_into_trade(
                            &mut pos,
                            part_qty,
                            i,
                            out_bar_idx,
                            use_absolute_indices,
                            candle.timestamp,
                            exec_swing,
                            BacktestExitReason::TrailingStop,
                            config,
                            &mut cash,
                            &mut next_trade_id,
                            &mut trades,
                        );
                        pos.scaled_out_tp1 = true;
                        pos.wave_2_3_swing_stop = None;
                        let core_floor = if config.preset == StrategyPresetKind::SumiV4PaFlipzoneVp
                            && !config.risk.suppress_signal_exits
                        {
                            pos.entry_price * 1.008
                        } else {
                            pos.entry_price
                        };
                        pos.trailing_stop = Some(
                            pos.trailing_stop
                                .map_or(core_floor, |prev| prev.max(core_floor)),
                        );
                        current_unlocked = (current_unlocked - part_qty).max(0.0);
                    }
                }

                if let Some((raw_px, reason, is_adverse_exit)) = intrabar_trigger {
                    if !is_adverse_exit {
                        match pos.side {
                            PositionSide::Long => pos.observe_price(candle.low),
                            PositionSide::Short => pos.observe_price(candle.high),
                        }
                    }
                    pos.observe_price(raw_px);
                    let exec_price = quantize_vn_exec_price(
                        apply_slippage(raw_px, exit_side, config.slippage_bps),
                        exit_side,
                        features.venue,
                        vn_band,
                        config.enforce_vn_microstructure,
                    );
                    pos.observe_price(exec_price);
                    let final_reason =
                        if net_equity_after_exit(&pos, cash, exec_price, config) <= 0.0 {
                            BacktestExitReason::MarginLiquidation
                        } else {
                            reason
                        };
                    if current_unlocked + 1.0e-9 >= pos.quantity
                        || final_reason == BacktestExitReason::MarginLiquidation
                    {
                        close_position_into_trade(
                            pos,
                            i,
                            out_bar_idx,
                            use_absolute_indices,
                            candle.timestamp,
                            exec_price,
                            final_reason,
                            config,
                            &mut cash,
                            &mut next_trade_id,
                            &mut trades,
                        );
                    } else if current_unlocked > 1.0e-9 {
                        partial_close_position_into_trade(
                            &mut pos,
                            current_unlocked,
                            i,
                            out_bar_idx,
                            use_absolute_indices,
                            candle.timestamp,
                            exec_price,
                            final_reason,
                            config,
                            &mut cash,
                            &mut next_trade_id,
                            &mut trades,
                        );
                        pos.update_excursions(candle);
                        ratchet_trailing_stop_post_close(&mut pos, candle, i, config, features);
                        active_pos = Some(pos);
                    } else {
                        pos.update_excursions(candle);
                        ratchet_trailing_stop_post_close(&mut pos, candle, i, config, features);
                        active_pos = Some(pos);
                    }
                } else {
                    pos.update_excursions(candle);
                    ratchet_trailing_stop_post_close(&mut pos, candle, i, config, features);
                    active_pos = Some(pos);
                }
            }
        }

        // STEP C: Record bar-aligned mark-to-market `BacktestEquityPoint` at `Close[i]`.
        let (unrealized, pos_signed_qty) = match active_pos.as_ref() {
            Some(pos) => {
                let mtm_px = if valid_close {
                    candle.close
                } else if valid_open {
                    candle.open
                } else {
                    pos.entry_price
                };
                (pos.unrealized_pnl(mtm_px), pos.side.sign() * pos.quantity)
            }
            None => (0.0, 0.0),
        };
        let equity = (cash + unrealized).max(0.0);
        if equity >= peak_equity {
            peak_equity = equity;
        }
        let drawdown_abs = (peak_equity - equity).max(0.0);
        let underwater_pct = if peak_equity > 0.0 && equity < peak_equity {
            ((equity - peak_equity) / peak_equity) * 100.0
        } else {
            0.0
        };

        equity_curve.push(BacktestEquityPoint {
            bar_index: out_bar_idx,
            timestamp: candle.timestamp,
            equity,
            cash,
            drawdown_abs,
            underwater_pct,
            position_qty: pos_signed_qty,
        });

        // STEP D: Evaluate causal close-of-bar strategy rules at `Close[i]`.
        let is_last_bar_in_window = i + 1 == end;
        if is_last_bar_in_window && incomplete_tail_bar {
            continue;
        }

        let desired_order = evaluate_close_of_bar_order(
            i,
            min_hold_bars,
            timeframe,
            candles,
            config,
            features,
            active_pos.as_ref(),
            venue_allows_short,
        );
        if let Some(order) = desired_order {
            if is_last_bar_in_window && !allow_handoff_at_end {
                // `TEST-BT-001`: Final causal bar cannot fill on non-existent bar `end`!
                let (side, is_exit) = match order {
                    PendingStrategyOrder::Entry { side, .. }
                    | PendingStrategyOrder::ScaleIn { side, .. } => (side, false),
                    PendingStrategyOrder::Exit { .. }
                    | PendingStrategyOrder::PartialExit { .. } => (
                        active_pos.as_ref().map_or(PositionSide::Long, |p| p.side),
                        true,
                    ),
                    PendingStrategyOrder::Reverse { new_side, .. } => (new_side, false),
                };
                unexecuted_signals.push(UnexecutedSignal {
                    signal_bar_index: out_bar_idx,
                    timestamp: candle.timestamp,
                    side,
                    is_exit,
                    reason: UnfilledReason::EndOfSeriesCutoff,
                });
            } else {
                pending_order = Some(order);
            }
        }
    }

    let last_close = candles.get(end.saturating_sub(1)).map_or(0.0, |c| c.close);
    let open_position = active_pos.as_ref().map(|pos| OpenBacktestPosition {
        side: pos.side,
        quantity: pos.quantity,
        entry_bar_index: if use_absolute_indices {
            pos.entry_bar_abs
        } else {
            pos.entry_bar_index
        },
        entry_timestamp: pos.entry_timestamp,
        entry_price: pos.entry_price,
        entry_fee: pos.entry_fee + pos.entry_sell_tax,
        stop_loss: pos.fixed_stop_loss,
        take_profit: pos.take_profit,
        trailing_stop: pos.trailing_stop,
        unrealized_pnl: pos.unrealized_pnl(last_close),
        unrealized_return_pct: pos.unrealized_return_pct(last_close),
        tranches: pos
            .tranches
            .iter()
            .enumerate()
            .map(|(ti, t)| BacktestTrancheDto {
                tranche_index: ti + 1,
                qty: t.qty,
                entry_bar_abs: t.entry_bar_abs,
                unlock_bar_abs: t.unlock_bar_abs,
                entry_timestamp: t.entry_timestamp,
            })
            .collect(),
    });

    let carry_out = SimulationCarryState {
        cash,
        peak_equity,
        active_pos,
        pending_order,
        working_limit,
        next_trade_id,
    };

    (
        WindowSimulationOutput {
            final_cash: cash,
            equity_curve,
            trades,
            open_position,
            unexecuted_signals,
        },
        carry_out,
    )
}

#[inline]
const fn final_reason_or_liq() -> BacktestExitReason {
    BacktestExitReason::MarginLiquidation
}

/// Official VSD Vietnam `T+2` settlement cutover (`2022-08-29 00:00:00 UTC`).
/// Trades opened before this date were subject to `T+3` (`3` sessions); on/after `2022-08-29`, `T+2` (`2` sessions).
const VN_T2_SETTLEMENT_CUTOVER_UTC: i64 = 1_661_731_200;

#[inline]
fn effective_pit_min_hold_bars(
    base_min_hold: usize,
    entry_timestamp: i64,
    timeframe: Timeframe,
    venue: ExchangeVenue,
    enforce_vn: bool,
) -> usize {
    if enforce_vn && venue.is_vn_cash_equity() && timeframe == Timeframe::D1 {
        let pit_bars = if entry_timestamp < VN_T2_SETTLEMENT_CUTOVER_UTC {
            3
        } else {
            2
        };
        base_min_hold.max(pit_bars)
    } else {
        base_min_hold
    }
}

#[derive(Debug, Clone, Copy)]
struct SessionVnBand {
    band: DailyPriceBand,
    anchored: Option<UnadjustedAnchoredBand>,
}

#[inline]
fn causal_daily_band(
    features: &PrecomputedFeatures,
    candles: &[Candle],
    i: usize,
    enforce_vn: bool,
) -> Option<SessionVnBand> {
    let venue = features.venue;
    if !enforce_vn || !venue.is_vn_cash_equity() || i == 0 {
        return None;
    }
    let prev_close = candles.get(i - 1)?.close;
    if !prev_close.is_finite() || prev_close <= 0.0 {
        return None;
    }
    if let Some(ref u_vec) = features.unadjusted_closes_vnd
        && let Some(raw_unadj_prev_vnd) = u_vec
            .get(i - 1)
            .copied()
            .filter(|v| v.is_finite() && *v > 0.0)
    {
        let eff_unadj_ref_vnd = resolve_ex_split_unadjusted_ref_vnd(
            prev_close,
            candles.get(i).map(|c| c.close),
            raw_unadj_prev_vnd,
            u_vec.get(i).copied(),
        );
        if let Some(anc) =
            compute_unadjusted_anchored_daily_band(venue, prev_close, eff_unadj_ref_vnd)
        {
            return Some(SessionVnBand {
                band: anc.adjusted_band,
                anchored: Some(anc),
            });
        }
    }
    let band = compute_daily_price_band(venue, prev_close, VnPriceUnit::Auto)?;
    Some(SessionVnBand {
        band,
        anchored: None,
    })
}

#[inline]
fn quantize_vn_exec_price(
    raw_exec: f64,
    side: OrderSide,
    venue: ExchangeVenue,
    band_opt: Option<SessionVnBand>,
    enforce_vn: bool,
) -> f64 {
    if !enforce_vn || !venue.is_vn_cash_equity() || !raw_exec.is_finite() || raw_exec <= 0.0 {
        return raw_exec;
    }
    if let Some(anc) = band_opt.and_then(|s| s.anchored) {
        return quantize_adjusted_exec_price_from_unadjusted(raw_exec, side, anc);
    }
    let unit = VnPriceUnit::Auto.resolve_for_venue(venue, raw_exec);
    let mut px = match side {
        OrderSide::Buy => round_up_to_tick(raw_exec, venue, unit),
        OrderSide::Sell => round_down_to_tick(raw_exec, venue, unit),
    };
    if px <= 0.0 {
        px = raw_exec;
    }
    if let Some(s) = band_opt {
        px = px.clamp(s.band.floor_price, s.band.ceiling_price);
    }
    px
}

#[allow(clippy::too_many_arguments)]
fn try_open_position_at_open(
    side: PositionSide,
    signal_bar_local: usize,
    fill_bar_abs: usize,
    window_start: usize,
    min_hold_bars: usize,
    timeframe: Timeframe,
    candles: &[Candle],
    candle: &Candle,
    limit_price_override: Option<f64>,
    vn_band: Option<SessionVnBand>,
    config: &BacktestConfig,
    features: &PrecomputedFeatures,
    cash: &mut f64,
    active_pos: &mut Option<ActivePositionState>,
    unexecuted_signals: &mut Vec<UnexecutedSignal>,
) {
    let signal_bar = signal_bar_local;
    let fill_bar = fill_bar_abs;
    if !candle.open.is_finite() || candle.open <= 0.0 || candle.open > MAX_ORDER_PRICE {
        unexecuted_signals.push(UnexecutedSignal {
            signal_bar_index: signal_bar,
            timestamp: candle.timestamp,
            side,
            is_exit: false,
            reason: UnfilledReason::InvalidCandlePrice,
        });
        return;
    }

    if side == PositionSide::Long
        && let Some(ref fill_days) = config.pit_fill_open_days
        && !fill_days.contains(&candle.timestamp.div_euclid(86_400))
    {
        return;
    }

    // Vietnam Market Microstructure Rule 1: Block Buy fills on locked-ceiling sessions (`trắng bên bán`)!
    if config.enforce_vn_microstructure
        && features.venue.is_vn_cash_equity()
        && side == PositionSide::Long
        && vn_band.is_some_and(|b| is_session_locked_ceiling_no_ask(candle, b.band))
    {
        unexecuted_signals.push(UnexecutedSignal {
            signal_bar_index: signal_bar,
            timestamp: candle.timestamp,
            side,
            is_exit: false,
            reason: UnfilledReason::LimitLocked,
        });
        return;
    }

    // Causal minimum 20-bar liquidity filter (`QMV V7` illiquid penny guard).
    if config.min_entry_avg_vol_20 > 0.0 {
        if fill_bar < 20 {
            unexecuted_signals.push(UnexecutedSignal {
                signal_bar_index: signal_bar,
                timestamp: candle.timestamp,
                side,
                is_exit: false,
                reason: UnfilledReason::IlliquidBar,
            });
            return;
        }
        let avg_vol_20: f64 = candles[fill_bar - 20..fill_bar]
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
        if avg_vol_20 < config.min_entry_avg_vol_20 {
            unexecuted_signals.push(UnexecutedSignal {
                signal_bar_index: signal_bar,
                timestamp: candle.timestamp,
                side,
                is_exit: false,
                reason: UnfilledReason::IlliquidBar,
            });
            return;
        }
    }

    if *cash <= 0.0 || !cash.is_finite() {
        unexecuted_signals.push(UnexecutedSignal {
            signal_bar_index: signal_bar,
            timestamp: candle.timestamp,
            side,
            is_exit: false,
            reason: UnfilledReason::InsufficientEquity,
        });
        return;
    }

    let order_side = match side {
        PositionSide::Long => OrderSide::Buy,
        PositionSide::Short => OrderSide::Sell,
    };
    let raw_fill_px = match limit_price_override {
        Some(lim_px) => lim_px,
        None => apply_slippage(candle.open, order_side, config.slippage_bps),
    };
    let exec_price = quantize_vn_exec_price(
        raw_fill_px,
        order_side,
        features.venue,
        vn_band,
        config.enforce_vn_microstructure,
    );
    if !exec_price.is_finite() || exec_price <= 0.0 || exec_price > MAX_ORDER_PRICE {
        unexecuted_signals.push(UnexecutedSignal {
            signal_bar_index: signal_bar,
            timestamp: candle.timestamp,
            side,
            is_exit: false,
            reason: UnfilledReason::InvalidCandlePrice,
        });
        return;
    }

    // Strictly causal ATR from `fill_bar - 1` (`Close[fill_bar - 1]`) — never `atr[fill_bar]`!
    let prev_atr = fill_bar
        .checked_sub(1)
        .and_then(|pi| features.atr.get(pi).copied().flatten())
        .filter(|v| v.is_finite() && *v > 0.0);

    // Optional QMV Support-Zone Stop Loss (`min(Low[fill_bar - lookback .. fill_bar]) - 0.35 * ATR`).
    let prior_sup_low = features
        .prior_support_low
        .get(fill_bar)
        .copied()
        .flatten()
        .filter(|v| v.is_finite() && *v > 0.0);
    let support_sl = if config.risk.support_stop_lookback.is_some() && side == PositionSide::Long {
        prior_sup_low.map(|sup_lo| {
            let buf = prev_atr.map_or(exec_price * 0.01, |a| 0.35 * a);
            let raw_sup_sl = (sup_lo - buf).max(1.0e-8);
            // Ensure stop is strictly below `exec_price` by at least `0.8 * ATR` (or `1.5%`).
            let max_sl = prev_atr.map_or(exec_price * 0.985, |a| exec_price - 0.8 * a);
            raw_sup_sl.min(max_sl).max(1.0e-8)
        })
    } else {
        None
    };

    // Compute fixed SL and initial trailing stop at `Open[fill_bar]`.
    let pct_sl = config.risk.stop_loss_pct.map(|pct| match side {
        PositionSide::Long => (exec_price * (1.0 - pct * 0.01)).max(1.0e-8),
        PositionSide::Short => exec_price * (1.0 + pct * 0.01),
    });
    let atr_sl = config
        .risk
        .stop_loss_atr_mult
        .zip(prev_atr)
        .map(|(mult, atr_v)| match side {
            PositionSide::Long => (exec_price - mult * atr_v).max(1.0e-8),
            PositionSide::Short => exec_price + mult * atr_v,
        });
    let base_fixed_sl = match (pct_sl, atr_sl) {
        (Some(a), Some(b)) => Some(match side {
            PositionSide::Long => a.max(b),
            PositionSide::Short => a.min(b),
        }),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };
    let fixed_stop_loss = match (base_fixed_sl, support_sl) {
        (Some(a), Some(b)) => Some(match side {
            PositionSide::Long => a.max(b),
            PositionSide::Short => a.min(b),
        }),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };

    let initial_trail = config
        .risk
        .trailing_stop_atr_mult
        .zip(prev_atr)
        .map(|(mult, atr_v)| match side {
            PositionSide::Long => (exec_price - mult * atr_v).max(1.0e-8),
            PositionSide::Short => exec_price + mult * atr_v,
        });

    let effective_initial_stop = match (fixed_stop_loss, initial_trail) {
        (Some(a), Some(b)) => Some(match side {
            PositionSide::Long => a.max(b),
            PositionSide::Short => a.min(b),
        }),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };

    let unit_stop_dist = effective_initial_stop
        .map(|sl| (exec_price - sl).abs())
        .filter(|d| d.is_finite() && *d > 1.0e-9);

    let entry_fee_rate = (config.commission_bps
        + if order_side == OrderSide::Sell {
            config.tax_sell_bps
        } else {
            0.0
        })
        * 1.0e-4;
    let max_notional_cap =
        ((*cash * config.max_leverage) / (1.0 + entry_fee_rate)).clamp(0.0, MAX_ORDER_NOTIONAL);

    let tranche_divisor = config.risk.max_pyramiding.max(1) as f64;
    let desired_notional = match config.sizing {
        PositionSizingMode::PercentEquity(pct) => {
            ((*cash * (pct * 0.01) * config.max_leverage) / tranche_divisor).min(max_notional_cap)
        }
        PositionSizingMode::RiskPercentPerTrade(risk_pct) => {
            if let Some(unit_dist) = unit_stop_dist {
                let risk_budget = (*cash * (risk_pct * 0.01)) / tranche_divisor;
                ((risk_budget / unit_dist) * exec_price).min(max_notional_cap)
            } else {
                ((*cash * 0.25 * config.max_leverage) / tranche_divisor).min(max_notional_cap)
            }
        }
        PositionSizingMode::FixedNotional(notional) => {
            (notional / tranche_divisor).min(max_notional_cap)
        }
    };

    let mut quantity = (desired_notional / exec_price).min(MAX_ORDER_QUANTITY);
    if config.lot_step >= 1.0 {
        quantity = (quantity / config.lot_step).floor() * config.lot_step;
    }
    if !quantity.is_finite() || quantity < MIN_ORDER_QUANTITY || quantity * exec_price <= 0.0 {
        unexecuted_signals.push(UnexecutedSignal {
            signal_bar_index: signal_bar,
            timestamp: candle.timestamp,
            side,
            is_exit: false,
            reason: UnfilledReason::ZeroSizedLot,
        });
        return;
    }

    let entry_comm = compute_commission(exec_price, quantity, config.commission_bps);
    let entry_sell_tax = if order_side == OrderSide::Sell {
        compute_commission(exec_price, quantity, config.tax_sell_bps)
    } else {
        0.0
    };
    let total_entry_fee = entry_comm + entry_sell_tax;
    if total_entry_fee >= *cash {
        unexecuted_signals.push(UnexecutedSignal {
            signal_bar_index: signal_bar,
            timestamp: candle.timestamp,
            side,
            is_exit: false,
            reason: UnfilledReason::InsufficientEquity,
        });
        return;
    }

    let pct_tp = config.risk.take_profit_pct.map(|pct| match side {
        PositionSide::Long => exec_price * (1.0 + pct * 0.01),
        PositionSide::Short => (exec_price * (1.0 - pct * 0.01)).max(1.0e-8),
    });
    let rr_tp = config
        .risk
        .take_profit_rr_mult
        .zip(unit_stop_dist)
        .map(|(rr, dist)| match side {
            PositionSide::Long => exec_price + rr * dist,
            PositionSide::Short => (exec_price - rr * dist).max(1.0e-8),
        });
    let take_profit = rr_tp.or(pct_tp);

    // Milestone M4 Pre-Trade `Reward / Risk` Gate (`TEST-QMV-RR-AND-TIMESTOP`):
    if let Some(min_rr) = config.risk.min_pretrade_rr {
        let risk_d = unit_stop_dist.unwrap_or(exec_price * 0.05).max(1.0e-9);
        let prev_i = fill_bar.saturating_sub(1);
        let reward_d_opt = take_profit
            .map(|tp| match side {
                PositionSide::Long => (tp - exec_price).max(0.0),
                PositionSide::Short => (exec_price - tp).max(0.0),
            })
            .or_else(|| {
                features
                    .pa_nukida
                    .get(prev_i)
                    .filter(|np| {
                        np.active_123bo.is_some()
                            && np.room_to_opp_r.is_finite()
                            && np.room_to_opp_r > 0.0
                    })
                    .map(|np| np.room_to_opp_r * risk_d)
            })
            .or_else(|| {
                features.pa_medio.get(prev_i).and_then(|mp| match side {
                    PositionSide::Long if mp.pullback_ended_trigger => {
                        let sl = mp.borrowed_tight_sl?;
                        let struct_risk = (exec_price - sl).max(exec_price * 0.012);
                        let target = mp
                            .swing_high
                            .filter(|&sh| sh > exec_price * 1.005)
                            .unwrap_or(exec_price + 1.8 * struct_risk);
                        Some(((target - exec_price).max(0.0) / struct_risk) * risk_d)
                    }
                    _ => None,
                })
            })
            .or_else(|| {
                // Conflict #5 Fix: Open-air trend/retest/bottom playbooks (`S2, S3, S4, S6, S7, S8`)
                // project wave continuation rather than treating a freshly broken 20d/55d high as a box lid,
                // provided structural stop distance is bounded (`<= 9.5%`); horizontal box/range playbooks
                // (`S1, S5`) use 20-bar active-support & breakout-projected `qmv_zones.causal_rr_ratio`.
                if matches!(
                    config.preset,
                    StrategyPresetKind::QmvSafeBottomDiv
                        | StrategyPresetKind::QmvIchimokuV7
                        | StrategyPresetKind::QmvDualCycleFlow
                        | StrategyPresetKind::QmvMultiGateConfluence
                        | StrategyPresetKind::QmvTrendPullbackBb15
                        | StrategyPresetKind::QmvBreakoutRetest2A2
                        | StrategyPresetKind::SumiV4PaFlipzoneVp
                ) {
                    return if risk_d <= exec_price * 0.095 {
                        Some(2.2 * risk_d)
                    } else {
                        Some(0.5 * risk_d)
                    };
                }
                features.qmv_zones.get(prev_i).and_then(|z| match side {
                    PositionSide::Long => z
                        .causal_rr_ratio
                        .filter(|r| r.is_finite())
                        .map(|r| r.max(0.0) * risk_d),
                    PositionSide::Short => z
                        .support_zone_mid
                        .filter(|&s| s < exec_price * 0.995)
                        .map(|s| exec_price - s),
                })
            });

        if let Some(rew_d) = reward_d_opt
            && rew_d <= min_rr * risk_d + 1.0e-9
        {
            unexecuted_signals.push(UnexecutedSignal {
                signal_bar_index: signal_bar,
                timestamp: candle.timestamp,
                side,
                is_exit: false,
                reason: UnfilledReason::InsufficientRewardRisk,
            });
            return;
        }
    }
    let tp1_price = config
        .risk
        .scale_out_pct
        .zip(config.risk.tp1_pct)
        .map(|(_, pct)| match side {
            PositionSide::Long => exec_price * (1.0 + pct * 0.01),
            PositionSide::Short => (exec_price * (1.0 - pct * 0.01)).max(1.0e-8),
        });
    let initial_risk_amount = unit_stop_dist.map(|d| d * quantity);

    let hold_req = effective_pit_min_hold_bars(
        min_hold_bars,
        candle.timestamp,
        timeframe,
        features.venue,
        config.enforce_vn_microstructure,
    );
    *cash -= total_entry_fee;
    *active_pos = Some(ActivePositionState {
        side,
        quantity,
        entry_bar_abs: fill_bar,
        entry_bar_index: fill_bar.saturating_sub(window_start),
        entry_timestamp: candle.timestamp,
        entry_price: exec_price,
        entry_fee: entry_comm,
        entry_sell_tax,
        fixed_stop_loss,
        take_profit,
        tp1_price,
        wave_2_3_swing_stop: None,
        scaled_out_tp1: false,
        rescued_half: false,
        trailing_stop: initial_trail,
        initial_risk_amount,
        highest_since_entry: exec_price,
        lowest_since_entry: exec_price,
        mae_pct: 0.0,
        mfe_pct: 0.0,
        tranches: vec![PositionTranche {
            qty: quantity,
            entry_bar_abs: fill_bar,
            unlock_bar_abs: fill_bar + hold_req,
            entry_timestamp: candle.timestamp,
        }],
    });
}

#[allow(clippy::too_many_arguments)]
fn try_scale_in_position_at_open(
    pos: &mut ActivePositionState,
    signal_bar_local: usize,
    fill_bar_abs: usize,
    min_hold_bars: usize,
    timeframe: Timeframe,
    candles: &[Candle],
    candle: &Candle,
    vn_band: Option<SessionVnBand>,
    config: &BacktestConfig,
    features: &PrecomputedFeatures,
    cash: &mut f64,
    unexecuted_signals: &mut Vec<UnexecutedSignal>,
) {
    if pos.tranches.len() >= config.risk.max_pyramiding.max(1) {
        return;
    }
    let side = pos.side;
    if !candle.open.is_finite() || candle.open <= 0.0 || candle.open > MAX_ORDER_PRICE {
        return;
    }
    if config.enforce_vn_microstructure
        && features.venue.is_vn_cash_equity()
        && side == PositionSide::Long
        && vn_band.is_some_and(|b| is_session_locked_ceiling_no_ask(candle, b.band))
    {
        unexecuted_signals.push(UnexecutedSignal {
            signal_bar_index: signal_bar_local,
            timestamp: candle.timestamp,
            side,
            is_exit: false,
            reason: UnfilledReason::LimitLocked,
        });
        return;
    }
    if config.min_entry_avg_vol_20 > 0.0 && fill_bar_abs >= 20 {
        let avg_vol_20: f64 = candles[fill_bar_abs - 20..fill_bar_abs]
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
        if avg_vol_20 < config.min_entry_avg_vol_20 {
            return;
        }
    }
    if *cash <= 0.0 || !cash.is_finite() {
        return;
    }

    let order_side = match side {
        PositionSide::Long => OrderSide::Buy,
        PositionSide::Short => OrderSide::Sell,
    };
    let exec_price = quantize_vn_exec_price(
        apply_slippage(candle.open, order_side, config.slippage_bps),
        order_side,
        features.venue,
        vn_band,
        config.enforce_vn_microstructure,
    );
    if !exec_price.is_finite() || exec_price <= 0.0 || exec_price > MAX_ORDER_PRICE {
        return;
    }

    let entry_fee_rate = (config.commission_bps
        + if order_side == OrderSide::Sell {
            config.tax_sell_bps
        } else {
            0.0
        })
        * 1.0e-4;
    let total_equity = (*cash + pos.unrealized_pnl(exec_price)).max(0.0);
    let remaining_notional_cap = ((total_equity * config.max_leverage) / (1.0 + entry_fee_rate)
        - pos.quantity * exec_price)
        .clamp(0.0, MAX_ORDER_NOTIONAL);
    if remaining_notional_cap <= 0.0 {
        return;
    }

    let tranche_divisor = config.risk.max_pyramiding.max(1) as f64;
    let unit_stop_dist = pos
        .effective_stop()
        .map(|(sl, _)| (exec_price - sl).abs())
        .filter(|d| d.is_finite() && *d > 1.0e-9);
    let desired_notional = match config.sizing {
        PositionSizingMode::PercentEquity(pct) => {
            ((total_equity * (pct * 0.01) * config.max_leverage) / tranche_divisor)
                .min(remaining_notional_cap)
        }
        PositionSizingMode::RiskPercentPerTrade(risk_pct) => {
            if let Some(unit_dist) = unit_stop_dist {
                let risk_budget = (total_equity * (risk_pct * 0.01)) / tranche_divisor;
                ((risk_budget / unit_dist) * exec_price).min(remaining_notional_cap)
            } else {
                ((total_equity * 0.25 * config.max_leverage) / tranche_divisor)
                    .min(remaining_notional_cap)
            }
        }
        PositionSizingMode::FixedNotional(notional) => {
            (notional / tranche_divisor).min(remaining_notional_cap)
        }
    };

    let mut add_qty = (desired_notional / exec_price).min(MAX_ORDER_QUANTITY - pos.quantity);
    if config.lot_step >= 1.0 {
        add_qty = (add_qty / config.lot_step).floor() * config.lot_step;
    }
    if !add_qty.is_finite() || add_qty < MIN_ORDER_QUANTITY || add_qty * exec_price <= 0.0 {
        return;
    }

    let add_comm = compute_commission(exec_price, add_qty, config.commission_bps);
    let add_sell_tax = if order_side == OrderSide::Sell {
        compute_commission(exec_price, add_qty, config.tax_sell_bps)
    } else {
        0.0
    };
    let total_add_fee = add_comm + add_sell_tax;
    if total_add_fee >= *cash {
        return;
    }

    let new_qty = pos.quantity + add_qty;
    let new_avg = (pos.entry_price * pos.quantity + exec_price * add_qty) / new_qty;
    *cash -= total_add_fee;
    pos.quantity = new_qty;
    pos.entry_price = new_avg;
    pos.entry_fee += add_comm;
    pos.entry_sell_tax += add_sell_tax;
    if let (Some(risk_amt), Some(unit_dist)) = (pos.initial_risk_amount.as_mut(), unit_stop_dist) {
        *risk_amt += unit_dist * add_qty;
    }
    if !pos.scaled_out_tp1
        && let Some((_, pct)) = config.risk.scale_out_pct.zip(config.risk.tp1_pct)
    {
        pos.tp1_price = Some(match side {
            PositionSide::Long => new_avg * (1.0 + pct * 0.01),
            PositionSide::Short => (new_avg * (1.0 - pct * 0.01)).max(1.0e-8),
        });
    }
    let hold_req = effective_pit_min_hold_bars(
        min_hold_bars,
        candle.timestamp,
        timeframe,
        features.venue,
        config.enforce_vn_microstructure,
    );
    pos.rescued_half = false;
    pos.tranches.push(PositionTranche {
        qty: add_qty,
        entry_bar_abs: fill_bar_abs,
        unlock_bar_abs: fill_bar_abs + hold_req,
        entry_timestamp: candle.timestamp,
    });
}

/// Uses intrabar `sub_bars` inside `[bar_start_ts, bar_end_ts)` chronologically to determine
/// whether `tp_px` was touched strictly BEFORE `sl_px` on a dual-touch bar.
fn resolve_dual_touch_with_magnifier(
    side: PositionSide,
    sl_px: f64,
    tp_px: f64,
    bar_start_ts: i64,
    bar_end_ts: i64,
    sub_bars: &[Candle],
) -> Option<bool> {
    let start = sub_bars.partition_point(|c| c.timestamp < bar_start_ts);
    let mut saw_any = false;
    for sb in &sub_bars[start..] {
        if sb.timestamp >= bar_end_ts {
            break;
        }
        saw_any = true;
        let (sl_hit, tp_hit) = match side {
            PositionSide::Long => (sb.low <= sl_px, sb.high >= tp_px),
            PositionSide::Short => (sb.high >= sl_px, sb.low <= tp_px),
        };
        if sl_hit && tp_hit {
            return Some(false);
        }
        if sl_hit {
            return Some(false);
        }
        if tp_hit {
            return Some(true);
        }
    }
    if saw_any { Some(false) } else { None }
}

#[inline]
fn ratchet_trailing_stop_post_close(
    pos: &mut ActivePositionState,
    candle: &Candle,
    bar_idx: usize,
    config: &BacktestConfig,
    features: &PrecomputedFeatures,
) {
    if candle.high.is_finite() {
        pos.highest_since_entry = pos.highest_since_entry.max(candle.high);
    }
    if candle.low.is_finite() {
        pos.lowest_since_entry = pos.lowest_since_entry.min(candle.low);
    }
    let is_v4_hybrid = config.preset == StrategyPresetKind::SumiV4PaFlipzoneVp
        && !config.risk.suppress_signal_exits;
    if is_v4_hybrid
        && pos.side == PositionSide::Long
        && bar_idx > pos.entry_bar_abs
        && pos.highest_since_entry >= pos.entry_price * 1.12
    {
        let be_cushion = pos.entry_price * 1.006;
        pos.fixed_stop_loss = Some(
            pos.fixed_stop_loss
                .map_or(be_cushion, |prev| prev.max(be_cushion)),
        );
    }
    let atr_opt = features
        .atr
        .get(bar_idx)
        .copied()
        .flatten()
        .filter(|v| v.is_finite() && *v > 0.0);

    if let Some(trail_mult) = config.risk.trailing_stop_atr_mult
        && let Some(atr_val) = atr_opt
    {
        match pos.side {
            PositionSide::Long => {
                let cand = (pos.highest_since_entry - trail_mult * atr_val).max(1.0e-8);
                pos.trailing_stop = Some(pos.trailing_stop.map_or(cand, |prev| prev.max(cand)));
            }
            PositionSide::Short => {
                let cand = pos.lowest_since_entry + trail_mult * atr_val;
                pos.trailing_stop = Some(pos.trailing_stop.map_or(cand, |prev| prev.min(cand)));
            }
        }
    }

    // QMV `KT01T3` `2/3`-Wave Profit-Locking Stop: once unrealized profit wave from `entry_price`
    // reaches a true parabolic impulse (`>= 24%` on Sumi v4, or `>= max(6.0 * ATR, 28% of entry)`),
    // lock at least `2/3` of the realized wave gain (`entry_price + 2/3 * (highest_since_entry - entry_price)`).
    if config.risk.qmv_wave_trailing_2_3 && pos.side == PositionSide::Long {
        let min_profit_wave = if is_v4_hybrid {
            pos.entry_price * 0.24
        } else {
            atr_opt
                .map(|a| (6.0 * a).max(pos.entry_price * 0.28))
                .unwrap_or(pos.entry_price * 0.28)
        };
        let profit_span = pos.highest_since_entry - pos.entry_price;
        if profit_span >= min_profit_wave {
            let cand_2_3 = (pos.entry_price + (2.0 / 3.0) * profit_span).max(1.0e-8);
            if config.risk.hybrid_core_trend_half {
                if !pos.scaled_out_tp1 {
                    pos.wave_2_3_swing_stop = Some(
                        pos.wave_2_3_swing_stop
                            .map_or(cand_2_3, |prev| prev.max(cand_2_3)),
                    );
                }
            } else {
                pos.trailing_stop = Some(
                    pos.trailing_stop
                        .map_or(cand_2_3, |prev| prev.max(cand_2_3)),
                );
            }
        }
    }

    // Wave 5 Post-Close MA Trailing Stop (strictly causal: computed after `Close[bar_idx]`, protects `bar_idx + 1`).
    // Under `hybrid_core_trend_half`, `SMA(50)` arms only after the position has banked its `50%` Swing-Trim
    // (`scaled_out_tp1`) or cleared a `+14%/+15%` trend cushion above breakeven so Day-0 entries near `SMA(50)`
    // are never wicked out by normal `-1%` pullbacks!
    if config.risk.trailing_ma_period.is_some()
        && let Some(ma_val) = features
            .trailing_ma
            .get(bar_idx)
            .copied()
            .flatten()
            .filter(|v| v.is_finite() && *v > 0.0)
    {
        let (peak_mult, ma_floor_mult) = if is_v4_hybrid {
            (1.14, 1.006)
        } else {
            (1.15, 1.01)
        };
        let allow_ma_ratchet = !config.risk.hybrid_core_trend_half
            || pos.scaled_out_tp1
            || (pos.highest_since_entry >= pos.entry_price * peak_mult
                && ma_val >= pos.entry_price * ma_floor_mult);
        match pos.side {
            PositionSide::Long if allow_ma_ratchet && candle.close > ma_val => {
                pos.trailing_stop = Some(pos.trailing_stop.map_or(ma_val, |prev| prev.max(ma_val)));
            }
            PositionSide::Short if candle.close < ma_val => {
                pos.trailing_stop = Some(pos.trailing_stop.map_or(ma_val, |prev| prev.min(ma_val)));
            }
            _ => {}
        }
    }

    // Wave 5 Post-Close Ichimoku Kijun-sen Trailing Stop (strictly causal post-close ratchet).
    if config.risk.trailing_kijun_period.is_some()
        && let Some(kj_val) = features
            .trailing_kijun
            .get(bar_idx)
            .copied()
            .flatten()
            .filter(|v| v.is_finite() && *v > 0.0)
    {
        match pos.side {
            PositionSide::Long if candle.close > kj_val => {
                pos.trailing_stop = Some(pos.trailing_stop.map_or(kj_val, |prev| prev.max(kj_val)));
            }
            PositionSide::Short if candle.close < kj_val => {
                pos.trailing_stop = Some(pos.trailing_stop.map_or(kj_val, |prev| prev.min(kj_val)));
            }
            _ => {}
        }
    }

    // Milestone M4: Hybrid Medio `Important Keylevel` Post-Close Trailing Stop
    // (automatically combines into `max(Medio imp_keylevel, QMV 2/3 parabolic stop)` on Long!).
    if config.risk.medio_keylevel_trailing
        && let Some(kl) = features
            .pa_medio
            .get(bar_idx)
            .and_then(|m| m.imp_keylevel)
            .filter(|v| v.is_finite() && *v > 0.0)
    {
        match pos.side {
            PositionSide::Long if kl < candle.close => {
                pos.trailing_stop = Some(pos.trailing_stop.map_or(kl, |prev| prev.max(kl)));
            }
            PositionSide::Short if kl > candle.close => {
                pos.trailing_stop = Some(pos.trailing_stop.map_or(kl, |prev| prev.min(kl)));
            }
            _ => {}
        }
    }

    // Milestone M4: Auto-Breakeven stop shift at `+1.0R` unrealized excursion (`VN30F1M` / `S11`).
    if config.risk.auto_breakeven_at_1r
        && pos.quantity > 0.0
        && let Some(risk_amt) = pos.initial_risk_amount
    {
        let one_r_px = (risk_amt / pos.quantity).max(1.0e-8);
        match pos.side {
            PositionSide::Long if pos.highest_since_entry >= pos.entry_price + one_r_px => {
                pos.trailing_stop = Some(
                    pos.trailing_stop
                        .map_or(pos.entry_price, |prev| prev.max(pos.entry_price)),
                );
            }
            PositionSide::Short if pos.lowest_since_entry <= pos.entry_price - one_r_px => {
                pos.trailing_stop = Some(
                    pos.trailing_stop
                        .map_or(pos.entry_price, |prev| prev.min(pos.entry_price)),
                );
            }
            _ => {}
        }
    }
}

#[inline]
fn net_equity_after_exit(
    pos: &ActivePositionState,
    cash: f64,
    exec_price: f64,
    config: &BacktestConfig,
) -> f64 {
    let exit_side = pos.side.exit_order_side();
    let exit_fee = compute_commission(exec_price, pos.quantity, config.commission_bps);
    let close_sell_tax = if exit_side == OrderSide::Sell {
        compute_commission(exec_price, pos.quantity, config.tax_sell_bps)
    } else {
        0.0
    };
    let gross_pnl = pos.side.sign() * (exec_price - pos.entry_price) * pos.quantity;
    cash + gross_pnl - exit_fee - close_sell_tax
}

/// Computes the exact raw market price at which net post-exit equity reaches `0.0` (`MarginLiquidation`).
#[inline]
fn compute_bankruptcy_raw_price(
    pos: &ActivePositionState,
    cash: f64,
    config: &BacktestConfig,
) -> Option<f64> {
    if pos.quantity <= 0.0 || !cash.is_finite() {
        return None;
    }
    let exit_side = pos.side.exit_order_side();
    let r_fee = (config.commission_bps
        + if exit_side == OrderSide::Sell {
            config.tax_sell_bps
        } else {
            0.0
        })
        * 1.0e-4;
    let slip = config.slippage_bps * 1.0e-4;

    match pos.side {
        PositionSide::Long => {
            // `cash + (exec_px - entry_px) * qty - exec_px * qty * r_fee == 0`
            // where `exec_px = raw_px * (1 - slip)`.
            let numerator = pos.entry_price * pos.quantity - cash;
            if numerator <= 0.0 {
                // Unleveraged position with sufficient remaining cash cannot go negative at any `raw_px > 0`.
                return None;
            }
            let denom = pos.quantity * (1.0 - r_fee).max(1.0e-6) * (1.0 - slip).max(1.0e-6);
            let raw_px = numerator / denom;
            (raw_px.is_finite() && raw_px > 0.0).then_some(raw_px)
        }
        PositionSide::Short => {
            // `cash + (entry_px - exec_px) * qty - exec_px * qty * r_fee == 0`
            // where `exec_px = raw_px * (1 + slip)`.
            let numerator = cash + pos.entry_price * pos.quantity;
            if numerator <= 0.0 {
                return Some(pos.entry_price);
            }
            let denom = pos.quantity * (1.0 + r_fee) * (1.0 + slip);
            let raw_px = numerator / denom;
            (raw_px.is_finite() && raw_px > 0.0).then_some(raw_px)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn close_position_into_trade(
    pos: ActivePositionState,
    exit_bar_abs: usize,
    exit_bar_out: usize,
    use_absolute_indices: bool,
    exit_timestamp: i64,
    exec_price: f64,
    exit_reason: BacktestExitReason,
    config: &BacktestConfig,
    cash: &mut f64,
    next_trade_id: &mut u64,
    trades: &mut Vec<BacktestTrade>,
) {
    let exec_price = if exec_price.is_finite() && exec_price > 0.0 {
        exec_price
    } else {
        pos.entry_price
    };
    let exit_side = pos.side.exit_order_side();
    let exit_fee = compute_commission(exec_price, pos.quantity, config.commission_bps);
    let close_sell_tax = if exit_side == OrderSide::Sell {
        compute_commission(exec_price, pos.quantity, config.tax_sell_bps)
    } else {
        0.0
    };
    let total_sell_tax = pos.entry_sell_tax + close_sell_tax;
    let gross_pnl = pos.side.sign() * (exec_price - pos.entry_price) * pos.quantity;
    let equity_before_entry = *cash + pos.entry_fee + pos.entry_sell_tax;
    let raw_new_cash = *cash + gross_pnl - exit_fee - close_sell_tax;

    // Zero-balance protection (`[CRITICAL-03]`): settled cash never drops below `0.0`, while
    // `initial_cash + sum(net_pnl) == final_cash` conservation holds bit-exactly!
    let net_pnl = if raw_new_cash <= 0.0 {
        *cash = 0.0;
        -equity_before_entry
    } else {
        *cash = raw_new_cash;
        gross_pnl - pos.entry_fee - exit_fee - total_sell_tax
    };

    let notional_in = pos.entry_price * pos.quantity;
    let return_pct = if notional_in > 0.0 {
        (net_pnl / notional_in) * 100.0
    } else {
        0.0
    };
    let r_multiple = pos
        .initial_risk_amount
        .filter(|r| r.is_finite() && *r > 1.0e-9)
        .map(|r| net_pnl / r);

    let trade_id = *next_trade_id;
    *next_trade_id = next_trade_id.saturating_add(1);
    let entry_bar_out = if use_absolute_indices {
        pos.entry_bar_abs
    } else {
        pos.entry_bar_index
    };

    trades.push(BacktestTrade {
        trade_id,
        side: pos.side,
        quantity: pos.quantity,
        entry_bar_index: entry_bar_out,
        exit_bar_index: exit_bar_out,
        entry_timestamp: pos.entry_timestamp,
        exit_timestamp,
        entry_price: pos.entry_price,
        exit_price: exec_price,
        bars_held: exit_bar_abs.saturating_sub(pos.entry_bar_abs),
        gross_pnl,
        entry_fee: pos.entry_fee,
        exit_fee,
        exit_tax: total_sell_tax,
        net_pnl,
        return_pct,
        r_multiple,
        mae_pct: pos.mae_pct.min(return_pct).min(0.0),
        mfe_pct: pos.mfe_pct.max(return_pct).max(0.0),
        exit_reason,
    });
}

#[allow(clippy::too_many_arguments)]
fn partial_close_position_into_trade(
    pos: &mut ActivePositionState,
    close_qty: f64,
    exit_bar_abs: usize,
    exit_bar_out: usize,
    use_absolute_indices: bool,
    exit_timestamp: i64,
    exec_price: f64,
    exit_reason: BacktestExitReason,
    config: &BacktestConfig,
    cash: &mut f64,
    next_trade_id: &mut u64,
    trades: &mut Vec<BacktestTrade>,
) {
    let close_qty = close_qty.clamp(0.0, pos.quantity);
    if close_qty <= 1.0e-9 || pos.quantity <= 1.0e-9 {
        return;
    }
    let exec_price = if exec_price.is_finite() && exec_price > 0.0 {
        exec_price
    } else {
        pos.entry_price
    };
    let frac = (close_qty / pos.quantity).clamp(0.0, 1.0);
    let part_entry_fee = pos.entry_fee * frac;
    let part_entry_tax = pos.entry_sell_tax * frac;
    let part_risk_amt = pos.initial_risk_amount.map(|r| r * frac);

    let exit_side = pos.side.exit_order_side();
    let exit_fee = compute_commission(exec_price, close_qty, config.commission_bps);
    let close_sell_tax = if exit_side == OrderSide::Sell {
        compute_commission(exec_price, close_qty, config.tax_sell_bps)
    } else {
        0.0
    };
    let total_sell_tax = part_entry_tax + close_sell_tax;
    let gross_pnl = pos.side.sign() * (exec_price - pos.entry_price) * close_qty;
    let net_pnl = gross_pnl - part_entry_fee - exit_fee - total_sell_tax;
    *cash = (*cash + gross_pnl - exit_fee - close_sell_tax).max(0.0);

    let notional_in = pos.entry_price * close_qty;
    let return_pct = if notional_in > 0.0 {
        (net_pnl / notional_in) * 100.0
    } else {
        0.0
    };
    let r_multiple = part_risk_amt
        .filter(|r| r.is_finite() && *r > 1.0e-9)
        .map(|r| net_pnl / r);

    let trade_id = *next_trade_id;
    *next_trade_id = next_trade_id.saturating_add(1);
    let entry_bar_out = if use_absolute_indices {
        pos.entry_bar_abs
    } else {
        pos.entry_bar_index
    };
    let entry_bar_abs_before = pos.entry_bar_abs;
    let entry_ts_before = pos.entry_timestamp;

    pos.quantity = (pos.quantity - close_qty).max(0.0);
    pos.entry_fee = (pos.entry_fee - part_entry_fee).max(0.0);
    pos.entry_sell_tax = (pos.entry_sell_tax - part_entry_tax).max(0.0);
    if let (Some(rem_risk), Some(used_risk)) = (pos.initial_risk_amount.as_mut(), part_risk_amt) {
        *rem_risk = (*rem_risk - used_risk).max(0.0);
    }
    pos.deduct_tranches_fifo(close_qty);

    trades.push(BacktestTrade {
        trade_id,
        side: pos.side,
        quantity: close_qty,
        entry_bar_index: entry_bar_out,
        exit_bar_index: exit_bar_out,
        entry_timestamp: entry_ts_before,
        exit_timestamp,
        entry_price: pos.entry_price,
        exit_price: exec_price,
        bars_held: exit_bar_abs.saturating_sub(entry_bar_abs_before),
        gross_pnl,
        entry_fee: part_entry_fee,
        exit_fee,
        exit_tax: total_sell_tax,
        net_pnl,
        return_pct,
        r_multiple,
        mae_pct: pos.mae_pct.min(return_pct).min(0.0),
        mfe_pct: pos.mfe_pct.max(return_pct).max(0.0),
        exit_reason,
    });
}

#[allow(clippy::too_many_arguments)]
fn evaluate_close_of_bar_order(
    i: usize,
    min_hold_bars: usize,
    timeframe: Timeframe,
    candles: &[Candle],
    config: &BacktestConfig,
    features: &PrecomputedFeatures,
    active_pos: Option<&ActivePositionState>,
    venue_allows_short: bool,
) -> Option<PendingStrategyOrder> {
    let (bull_entry, bear_entry, long_exit, short_exit) =
        evaluate_preset_signals_at_bar(i, candles, config, features);

    if let Some(pos) = active_pos {
        // Notice: at `Close[i]`, if the exit fills at `Open[i + 1]`, `exit_bar - entry_bar == (i + 1) - entry_bar_abs`.
        let bars_held_at_next_open = (i + 1).saturating_sub(pos.entry_bar_abs);
        let unlocked_at_next = pos.unlocked_quantity_at(
            i + 1,
            min_hold_bars,
            timeframe,
            features.venue,
            config.enforce_vn_microstructure,
        );
        let has_unlocked_exit = unlocked_at_next > 1.0e-9;

        if has_unlocked_exit {
            if let Some(ref pit_days) = config.pit_active_tier_days
                && !pit_days.contains(&candles[i].timestamp.div_euclid(86_400))
            {
                return Some(PendingStrategyOrder::Exit {
                    signal_bar: i,
                    reason: BacktestExitReason::UniverseRemoval,
                });
            }

            if !config.risk.suppress_signal_exits {
                // 1. Check opposite reversal signal first when `LongShort` is active AND venue permits the new side (`BUG-008`).
                let opposite_entry = match pos.side {
                    PositionSide::Long => bear_entry,
                    PositionSide::Short => bull_entry,
                };
                let opposite_side = match pos.side {
                    PositionSide::Long => PositionSide::Short,
                    PositionSide::Short => PositionSide::Long,
                };
                let opposite_side_permitted =
                    venue_allows_short || opposite_side == PositionSide::Long;
                if opposite_entry
                    && config.direction_mode == StrategyDirectionMode::LongShort
                    && opposite_side_permitted
                {
                    return Some(PendingStrategyOrder::Reverse {
                        new_side: opposite_side,
                        signal_bar: i,
                    });
                }

                // 2. Check strategy exit rule (`CustomSignalRules` keeps all 4 directional legs strictly isolated
                //    so `short_entry` / `long_entry` never leaks into `LongOnly` / `ShortOnly` exits).
                let rule_exit = if config.preset == StrategyPresetKind::CustomSignalRules {
                    match pos.side {
                        PositionSide::Long => long_exit,
                        PositionSide::Short => short_exit,
                    }
                } else {
                    match pos.side {
                        PositionSide::Long => long_exit || bear_entry,
                        PositionSide::Short => short_exit || bull_entry,
                    }
                };
                if rule_exit {
                    if config.risk.cut_half_rescue_on_support_break
                        && pos.tranches.len() >= 2
                        && !pos.rescued_half
                    {
                        return Some(PendingStrategyOrder::PartialExit {
                            fraction_bits: 0.5_f64.to_bits(),
                            signal_bar: i,
                            reason: BacktestExitReason::PartialSupportRescue,
                        });
                    }
                    return Some(PendingStrategyOrder::Exit {
                        signal_bar: i,
                        reason: BacktestExitReason::SignalExit,
                    });
                }
            }

            // Milestone M4: `Cut 1/2` Multi-Tranche Support-Break Rescue (`TEST-QMV-TRANCHE-T2-CUT-HALF`):
            // When holding >= 2 tranches and price breaks below SMA20 near cost (`<= +3%`) or drops
            // >= 2.5% below avg entry on a red bar, immediately rescue up to 1/2 of total position
            // capped strictly by `unlocked_at_next` (without choking mature +20%..+100% trend waves!).
            if config.risk.cut_half_rescue_on_support_break
                && pos.tranches.len() >= 2
                && !pos.rescued_half
            {
                let c_bar = &candles[i];
                let sup_broken = match pos.side {
                    PositionSide::Long => {
                        let m20_lost_near_cost = c_bar.close <= pos.entry_price * 1.03
                            && features
                                .sma_20
                                .get(i)
                                .copied()
                                .flatten()
                                .is_some_and(|m| c_bar.close < m && c_bar.close < c_bar.open);
                        m20_lost_near_cost
                            || (c_bar.close < pos.entry_price * 0.975 && c_bar.close < c_bar.open)
                    }
                    PositionSide::Short => {
                        c_bar.close > pos.entry_price * 1.025 && c_bar.close > c_bar.open
                    }
                };
                if sup_broken {
                    return Some(PendingStrategyOrder::PartialExit {
                        fraction_bits: 0.5_f64.to_bits(),
                        signal_bar: i,
                        reason: BacktestExitReason::PartialSupportRescue,
                    });
                }
            }

            // Milestone M4: QMV `T+3/T+5` Setup Time-Stop (`TEST-QMV-RR-AND-TIMESTOP`):
            // If setup fails to advance meaningfully after `setup_time_stop_bars`, exit stagnant capital!
            if let Some(ts_bars) = config.risk.setup_time_stop_bars
                && bars_held_at_next_open >= ts_bars
            {
                let c_close = candles[i].close;
                let stalled = if config.preset == StrategyPresetKind::SumiV4PaFlipzoneVp
                    && !config.risk.suppress_signal_exits
                {
                    pos.highest_since_entry < pos.entry_price * 1.04
                        && (c_close - pos.entry_price) <= pos.entry_price * 0.002
                        && c_close < candles[i].open
                } else {
                    pos.side.sign() * (c_close - pos.entry_price) <= pos.entry_price * 0.002
                };
                if stalled {
                    return Some(PendingStrategyOrder::Exit {
                        signal_bar: i,
                        reason: BacktestExitReason::SetupExpiredTimeStop,
                    });
                }
            }

            // 3. Check `max_holding_bars` timeout (`bars_held_at_next_open >= max_h`).
            if let Some(max_h) = config.risk.max_holding_bars
                && bars_held_at_next_open >= max_h
            {
                return Some(PendingStrategyOrder::Exit {
                    signal_bar: i,
                    reason: BacktestExitReason::MaxBarsExit,
                });
            }
        }

        // 4. Wave 5 / QMV 3-Tranche Pyramiding (`max_pyramiding > 1`): allow same-direction
        //    scale-in tranche at `Open[i + 1]` on repeat entry OR profitable QMV trend confirmation
        //    (`Lô 2 / Lô 3`: settled cushion `>= +2.5%`, top-1/3 green candle, `Vol >= 1.15 * SMA(Vol, 5)`).
        if config.risk.max_pyramiding > 1
            && pos.tranches.len() < config.risk.max_pyramiding
            && i >= pos
                .tranches
                .last()
                .map_or(pos.entry_bar_abs, |t| t.entry_bar_abs)
        {
            let same_side_entry = match pos.side {
                PositionSide::Long => bull_entry,
                PositionSide::Short => bear_entry,
            };
            let qmv_continuation_scale = pos.side == PositionSide::Long
                && i >= 1
                && StrategyPresetKind::QMV_PLAYBOOKS.contains(&config.preset)
                && i.saturating_sub(
                    pos.tranches
                        .last()
                        .map_or(pos.entry_bar_abs, |t| t.entry_bar_abs),
                ) >= 2
                && candles[i].close >= pos.entry_price * 1.025
                && candles[i].close > candles[i].open
                && candles[i].close > candles[i - 1].close
                && features
                    .sma_20
                    .get(i)
                    .copied()
                    .flatten()
                    .is_none_or(|m20| candles[i].close >= m20)
                && causal_rvol_sma5_at(candles, features, i).unwrap_or(0.0) >= 1.15
                && CandleGeometry::from_candle(&candles[i]).close_location >= 0.65;
            if same_side_entry || qmv_continuation_scale {
                return Some(PendingStrategyOrder::ScaleIn {
                    side: pos.side,
                    signal_bar: i,
                });
            }
        }

        None
    } else {
        if bull_entry && config.direction_mode.allows_side(PositionSide::Long) {
            return Some(PendingStrategyOrder::Entry {
                side: PositionSide::Long,
                signal_bar: i,
            });
        }
        if bear_entry
            && venue_allows_short
            && config.direction_mode.allows_side(PositionSide::Short)
        {
            return Some(PendingStrategyOrder::Entry {
                side: PositionSide::Short,
                signal_bar: i,
            });
        }
        None
    }
}

fn evaluate_preset_signals_at_bar(
    i: usize,
    candles: &[Candle],
    config: &BacktestConfig,
    features: &PrecomputedFeatures,
) -> (bool, bool, bool, bool) {
    if i == 0 {
        return (false, false, false, false);
    }
    let close = candles[i].close;
    let prev_close = candles[i - 1].close;
    if !close.is_finite() || !prev_close.is_finite() {
        return (false, false, false, false);
    }
    let p = &config.params;
    let stage = p.ablation_stack_stage;

    let (mut bull, mut bear, long_exit, short_exit) = match config.preset {
        StrategyPresetKind::SmaEmaTrendCross => {
            let (Some(s_prev), Some(s_cur), Some(e_prev), Some(e_cur)) = (
                features.sma_fast.get(i - 1).copied().flatten(),
                features.sma_fast.get(i).copied().flatten(),
                features.ema_slow.get(i - 1).copied().flatten(),
                features.ema_slow.get(i).copied().flatten(),
            ) else {
                return (false, false, false, false);
            };
            let prev_diff = s_prev - e_prev;
            let cur_diff = s_cur - e_cur;
            let bull = prev_diff <= 0.0 && cur_diff > 0.0;
            let bear = prev_diff >= 0.0 && cur_diff < 0.0;
            (bull, bear, bear, bull)
        }
        StrategyPresetKind::RsiMeanReversion => {
            let (Some(r_prev), Some(r_cur)) = (
                features.rsi.get(i - 1).copied().flatten(),
                features.rsi.get(i).copied().flatten(),
            ) else {
                return (false, false, false, false);
            };
            let bull = r_prev <= p.rsi_oversold && r_cur > p.rsi_oversold;
            let bear = r_prev >= p.rsi_overbought && r_cur < p.rsi_overbought;
            let long_exit = r_cur >= p.rsi_exit_midline;
            let short_exit = r_cur <= p.rsi_exit_midline;
            (bull, bear, long_exit, short_exit)
        }
        StrategyPresetKind::MacdMomentum => {
            let (Some(h_prev), Some(h_cur)) = (
                features.macd.histogram.get(i - 1).copied().flatten(),
                features.macd.histogram.get(i).copied().flatten(),
            ) else {
                return (false, false, false, false);
            };
            let (allow_long, allow_short) = if stage == 1 {
                (true, true)
            } else if p.macd_trend_ema >= 2 {
                match features.macd_trend_ema.get(i).copied().flatten() {
                    Some(ema_v) => (close > ema_v, close < ema_v),
                    None => (false, false),
                }
            } else {
                (true, true)
            };
            let raw_bull_cross = h_prev <= 0.0 && h_cur > 0.0;
            let raw_bear_cross = h_prev >= 0.0 && h_cur < 0.0;
            (
                raw_bull_cross && allow_long,
                raw_bear_cross && allow_short,
                raw_bear_cross,
                raw_bull_cross,
            )
        }
        StrategyPresetKind::BollingerSqueezeBreakout => {
            let (Some(u_prev), Some(m_prev), Some(l_prev), Some(u_cur), Some(m_cur), Some(l_cur)) = (
                features.bb.upper.get(i - 1).copied().flatten(),
                features.bb.middle.get(i - 1).copied().flatten(),
                features.bb.lower.get(i - 1).copied().flatten(),
                features.bb.upper.get(i).copied().flatten(),
                features.bb.middle.get(i).copied().flatten(),
                features.bb.lower.get(i).copied().flatten(),
            ) else {
                return (false, false, false, false);
            };
            if m_prev <= 0.0 {
                return (false, false, false, false);
            }
            let bw_prev_pct = ((u_prev - l_prev) / m_prev) * 100.0;
            let squeezed = bw_prev_pct <= p.max_squeeze_bw_pct;
            let bull = squeezed && prev_close <= u_prev && close > u_cur;
            let bear = squeezed && prev_close >= l_prev && close < l_cur;
            let long_exit = close < m_cur;
            let short_exit = close > m_cur;
            (bull, bear, long_exit, short_exit)
        }
        StrategyPresetKind::DonchianAtrBreakout => {
            let entry_h = features.donchian_entry_high.get(i).copied().flatten();
            let entry_l = features.donchian_entry_low.get(i).copied().flatten();
            let exit_h = features.donchian_exit_high.get(i).copied().flatten();
            let exit_l = features.donchian_exit_low.get(i).copied().flatten();

            let bull = entry_h.is_some_and(|h| close > h);
            let bear = entry_l.is_some_and(|l| close < l);
            let long_exit = exit_l.is_some_and(|l| close < l);
            let short_exit = exit_h.is_some_and(|h| close > h);
            (bull, bear, long_exit, short_exit)
        }
        StrategyPresetKind::RsiBollingerConfluence => {
            let (Some(r_cur), Some(u_cur), Some(m_cur), Some(l_cur)) = (
                features.rsi.get(i).copied().flatten(),
                features.bb.upper.get(i).copied().flatten(),
                features.bb.middle.get(i).copied().flatten(),
                features.bb.lower.get(i).copied().flatten(),
            ) else {
                return (false, false, false, false);
            };
            let bull = close <= l_cur && r_cur <= p.rsi_confluence_buy;
            let bear = close >= u_cur && r_cur >= p.rsi_confluence_sell;
            let long_exit = close >= m_cur || r_cur >= p.rsi_confluence_sell;
            let short_exit = close <= m_cur || r_cur <= p.rsi_confluence_buy;
            (bull, bear, long_exit, short_exit)
        }
        StrategyPresetKind::CustomSignalRules => {
            let Some(ref matrix) = features.catalog_matrix else {
                return (false, false, false, false);
            };
            if p.qmv_use_vnindex_gate && !qmv_vnindex_gate_ok(candles, i, config) {
                return (false, false, false, false);
            }
            evaluate_custom_rules_at_bar(&config.custom_rules, matrix, i)
        }
        StrategyPresetKind::QmvSupportVpa => {
            let Some(ref matrix) = features.catalog_matrix else {
                return (false, false, false, false);
            };
            if p.qmv_use_vnindex_gate && !qmv_vnindex_gate_ok(candles, i, config) {
                return (false, false, false, false);
            }
            let regime = matrix.regime_at(i);
            let e200_ok = features
                .ema_200
                .get(i)
                .copied()
                .flatten()
                .is_some_and(|e| close >= e);
            let cycle_bad = features.qmv_cycle.get(i).is_some_and(|cy| {
                matches!(
                    cy.node,
                    QmvCycleNode::Node6Breakdown
                        | QmvCycleNode::Node7Redistrib
                        | QmvCycleNode::Node8MarkdownPanic
                )
            });
            let structure_ok = !((regime == MarketRegime::Downtrend && !e200_ok) || cycle_bad);
            if stage == 0 && !structure_ok {
                return (false, false, false, false);
            }
            let vpa = features.qmv_vpa.get(i).copied().unwrap_or_default();
            let zone = features.qmv_zones.get(i).copied().unwrap_or_default();
            let rvol5 = causal_rvol_sma5_at(candles, features, i).unwrap_or(0.0);
            let atr = features.atr.get(i).copied().flatten().unwrap_or(0.0);
            let geom = CandleGeometry::from_candle(&candles[i]);
            let candle_eval =
                classify_qmv_vn_candle(&candles[i], Some(prev_close), 0.07, vpa.vol_sma5);
            // Block panic red selling at support (`NoPanicAtSupport` — GAP-E5)
            let panic_at_support = matches!(
                candle_eval.class,
                QmvVnCandleClass::OneThirdBottomBear | QmvVnCandleClass::MarubozuBear
            ) && rvol5 >= 1.35;

            let zone_sup_hit = if p.enforce_max_2_zone_touches {
                (1..=2).contains(&zone.support_touches)
                    && zone
                        .support_zone_upper
                        .is_some_and(|su| candles[i].low <= su + 0.35 * atr)
            } else {
                zone.support_touches >= 2
            };
            let near_sup = zone_sup_hit
                || catalog_bool_recent(matrix, "sr.near_support", i, 3)
                || features
                    .prior_support_low
                    .get(i)
                    .copied()
                    .flatten()
                    .is_some_and(|lo| candles[i].low <= lo + 0.70 * atr && close >= lo);
            let dry_up = vpa.vpa_state == QmvVpaRegimeState::TietCung2A2
                || vpa.vpa_state == QmvVpaRegimeState::CanCungExhaust
                || catalog_bool_recent(matrix, "qmv.vsa_support_dry_up", i, 3);
            let ghost_bull = vpa.ghost_merged.is_some_and(|g| {
                matches!(
                    g.merged_class,
                    QmvVnCandleClass::OneThirdTopBull
                        | QmvVnCandleClass::MarubozuBull
                        | QmvVnCandleClass::SolidBullCeiling
                )
            });
            let spring_or_kill = vpa.spring
                || vpa.kill_red
                || ghost_bull
                || catalog_bool_at(matrix, "vsa.spring", i)
                || catalog_bool_at(matrix, "vsa.strong_demand_at_support", i);
            let raw_top_bull_candle = close > prev_close
                && close >= candles[i].open
                && (geom.close_location >= 0.6667
                    || candle_eval.class == QmvVnCandleClass::OneThirdTopBull);
            let one_third_top_demand = raw_top_bull_candle && rvol5 >= p.qmv_rvol_confirm.min(1.05);
            let max2_ok = !p.enforce_max_2_zone_touches
                || zone_touches_ok_for_retest(candles, features, i, atr);

            let bull = match stage {
                1 => !panic_at_support && (raw_top_bull_candle || spring_or_kill),
                2 => {
                    !panic_at_support
                        && structure_ok
                        && near_sup
                        && (raw_top_bull_candle || spring_or_kill)
                }
                _ => {
                    !panic_at_support
                        && near_sup
                        && max2_ok
                        && ((dry_up && one_third_top_demand) || spring_or_kill)
                }
            };

            let m50_break = features.sma_50.get(i).copied().flatten().is_some_and(|m| {
                (close < m && prev_close < m) || (close < m * 0.985 && close < candles[i].open)
            });
            let xmas_or_kill = vpa.vpa_state == QmvVpaRegimeState::ChristmasTreeClimax
                || (vpa.kill_green && rvol5 >= 1.5);
            let unnegated_upthrust = vpa.upthrust
                && !vpa.upthrust_negated_3bar
                && rvol5 >= 1.9
                && close < candles[i].open;
            let long_exit = m50_break || xmas_or_kill || unnegated_upthrust;
            (bull, false, long_exit, false)
        }
        StrategyPresetKind::QmvSafeBottomDiv => {
            // S2 (v2 — FIX-03 / GAP-B5 / GAP-E5):
            // Weekly EMA200 support cradle + Deep pullback + 3-Bottom MACD / Regular Bull Div + Kill Red/Spring.
            // STRICTLY removes premature `RSI >= 70.0` exits (respects `suppress_premature_rsi_sell` in Uptrend!).
            let Some(ref matrix) = features.catalog_matrix else {
                return (false, false, false, false);
            };
            let vpa = features.qmv_vpa.get(i).copied().unwrap_or_default();
            let reg = features.qmv_regime_div.get(i).copied().unwrap_or_default();
            let rvol5 = causal_rvol_sma5_at(candles, features, i).unwrap_or(0.0);

            let rsi_div = catalog_bool_recent(matrix, "divergence.rsi_regular_bullish", i, 4);
            let macd_div = reg.macd_three_bottom_bull_div
                || catalog_bool_recent(matrix, "divergence.macd_regular_bullish", i, 4);
            let cci_div = catalog_bool_recent(matrix, "divergence.cci_regular_bullish", i, 4);
            let div_ok = match p.qmv_div_osc {
                1 => rsi_div,
                2 => macd_div,
                3 => cci_div,
                _ => {
                    reg.macd_three_bottom_bull_div
                        || reg.regular_bull_div
                        || rsi_div
                        || macd_div
                        || cci_div
                }
            };

            // Causal Weekly EMA200 cradle (with graceful daily EMA200 / deep-drawdown fallback on short series)
            let w_ema200 = features.weekly_ema_200.get(i).copied().flatten();
            let d_ema200 = features.ema_200.get(i).copied().flatten();
            let d_sma50 = features.sma_50.get(i).copied().flatten();
            let hi_win_start = i.saturating_sub(120);
            let hi_120 = candles[hi_win_start..=i]
                .iter()
                .map(|b| b.high)
                .fold(0.0_f64, f64::max);
            let drawdown_pct = if hi_120 > 0.0 {
                ((hi_120 - close) / hi_120) * 100.0
            } else {
                0.0
            };
            let deep_base_ok = if w_ema200.is_some() || d_ema200.is_some() {
                w_ema200.is_some_and(|we| close <= we * 1.12)
                    || d_ema200.is_some_and(|de| close <= de * 1.03)
                    || drawdown_pct >= 15.0
            } else {
                drawdown_pct >= 10.0 || d_sma50.is_some_and(|m50| close <= m50 * 1.02)
            };

            let ghost_bull = vpa.ghost_merged.is_some_and(|g| {
                matches!(
                    g.merged_class,
                    QmvVnCandleClass::OneThirdTopBull
                        | QmvVnCandleClass::MarubozuBull
                        | QmvVnCandleClass::SolidBullCeiling
                )
            });
            let geom = CandleGeometry::from_candle(&candles[i]);
            let kill_or_spring = vpa.kill_red || vpa.spring || ghost_bull;
            let confirm_ok = if p.qmv_confirm_mode == 0 {
                kill_or_spring
                    || (close > prev_close
                        && close >= candles[i].open
                        && geom.close_location >= 0.55
                        && rvol5 >= 0.90)
            } else {
                (kill_or_spring
                    || catalog_bool_at(matrix, "pattern.any_bullish", i)
                    || catalog_bool_at(matrix, "vsa.spring", i))
                    && (rvol5 >= 0.95 || close > prev_close)
            };

            let bull = match stage {
                1 => div_ok && close >= candles[i].open,
                2 => div_ok && deep_base_ok && close >= candles[i].open,
                _ => {
                    div_ok
                        && deep_base_ok
                        && confirm_ok
                        && vpa.vpa_state != QmvVpaRegimeState::DistOnWayDown
                }
            };

            // ZERO premature `rsi >= 70.0` exit! Exit ONLY on structural reversal/climax or non-trending bear divergence.
            let m20 = features.sma_20.get(i).copied().flatten();
            let m50_break = d_sma50
                .is_some_and(|m| prev_close >= m && close < m * 0.985 && close < candles[i].open);
            let bear_div_exit = !reg.suppress_premature_rsi_sell
                && reg.regular_bear_div
                && m20.is_some_and(|m| close < m)
                && close < candles[i].open;
            let climax_exit = vpa.vpa_state == QmvVpaRegimeState::ChristmasTreeClimax
                || (vpa.kill_green && rvol5 >= 1.6)
                || (vpa.upthrust
                    && !vpa.upthrust_negated_3bar
                    && rvol5 >= 2.0
                    && !reg.suppress_premature_rsi_sell);
            let long_exit = m50_break || bear_div_exit || climax_exit;
            (bull, false, long_exit, false)
        }
        StrategyPresetKind::QmvIchimokuV7 => {
            if p.qmv_use_vnindex_gate && !qmv_vnindex_gate_ok(candles, i, config) {
                return (false, false, false, false);
            }
            let disp = features.ichimoku_s3.displacement;
            if i < disp.max(1) {
                return (false, false, false, false);
            }
            let (Some(tk), Some(kj), Some(sa), Some(sb), Some(sa_p), Some(sb_p), Some(m50)) = (
                features.ichimoku_s3.tenkan.get(i).copied().flatten(),
                features.ichimoku_s3.kijun.get(i).copied().flatten(),
                features.ichimoku_s3.senkou_a.get(i).copied().flatten(),
                features.ichimoku_s3.senkou_b.get(i).copied().flatten(),
                features.ichimoku_s3.senkou_a.get(i - 1).copied().flatten(),
                features.ichimoku_s3.senkou_b.get(i - 1).copied().flatten(),
                features.sma_50.get(i).copied().flatten(),
            ) else {
                return (false, false, false, false);
            };
            let tk_p = features
                .ichimoku_s3
                .tenkan
                .get(i - 1)
                .copied()
                .flatten()
                .unwrap_or(tk);
            let kj_p = features
                .ichimoku_s3
                .kijun
                .get(i - 1)
                .copied()
                .flatten()
                .unwrap_or(kj);
            let raw_sa = features
                .ichi_s3_raw_sa
                .get(i)
                .copied()
                .flatten()
                .unwrap_or(sa);
            let raw_sb = features
                .ichi_s3_raw_sb
                .get(i)
                .copied()
                .flatten()
                .unwrap_or(sb);
            let past_c = candles[i - disp].close;
            let top = sa.max(sb);
            let bot = sa.min(sb);
            let top_p = sa_p.max(sb_p);
            let rvol5 = causal_rvol_sma5_at(candles, features, i).unwrap_or(0.0);
            let vpa = features.qmv_vpa.get(i).copied().unwrap_or_default();
            let reg = features.qmv_regime_div.get(i).copied().unwrap_or_default();

            // Setup 3A: Kumo Breakout or TK Cross above Kumo with Bull Future Cloud + Chikou free + SMA(Vol,5)
            let kumo_break = prev_close <= top_p && close > top;
            let tk_cross_above_cloud = close > top && tk_p <= kj_p && tk > kj;
            let setup_3a = close > m50
                && (kumo_break || tk_cross_above_cloud)
                && tk >= kj
                && past_c.is_finite()
                && close > past_c
                && raw_sa >= raw_sb
                && rvol5 >= p.qmv_rvol_confirm;

            // Setup 3B: QMV Ichimoku Bear-Trap in Uptrend (dipped below Kijun(18) within 4 bars, then reclaims Tenkan & Kijun!)
            let dipped_below_kj = (i.saturating_sub(4)..i).any(|k| {
                features
                    .ichimoku_s3
                    .kijun
                    .get(k)
                    .copied()
                    .flatten()
                    .is_some_and(|kval| candles[k].low < kval || candles[k].close < kval)
            });
            let m50_rising = i >= 5
                && features
                    .sma_50
                    .get(i - 5)
                    .copied()
                    .flatten()
                    .is_some_and(|m_old| m50 >= m_old);
            let setup_3b = close > m50
                && m50_rising
                && close > top
                && close > candles[i].open
                && (reg.ichimoku_v7_bear_trap_buy
                    || (dipped_below_kj && close > tk.max(kj) && rvol5 >= 0.95));

            let bull = match stage {
                1 => {
                    kumo_break
                        || tk_cross_above_cloud
                        || (dipped_below_kj && close > tk.max(kj) && close > candles[i].open)
                }
                2 => {
                    let s3a_struct = close > m50
                        && (kumo_break || tk_cross_above_cloud)
                        && tk >= kj
                        && past_c.is_finite()
                        && close > past_c
                        && raw_sa >= raw_sb;
                    let s3b_struct = close > m50
                        && m50_rising
                        && close > top
                        && close > candles[i].open
                        && (reg.ichimoku_v7_bear_trap_buy
                            || (dipped_below_kj && close > tk.max(kj)));
                    s3a_struct || s3b_struct
                }
                _ => setup_3a || setup_3b,
            };

            // Let big trend waves run: exit only on Kumo Bottom break, 2 closes below SMA50, or ChristmasTree climax below Kijun!
            let cloud_lost = close < bot && close < candles[i].open;
            let m50_lost = (close < m50 && prev_close < m50) || close < m50 * 0.965;
            let climax_exit = vpa.vpa_state == QmvVpaRegimeState::ChristmasTreeClimax && close < kj;
            let long_exit = cloud_lost || m50_lost || climax_exit;
            (bull, false, long_exit, false)
        }
        StrategyPresetKind::QmvDualCycleFlow => {
            // S4 (v2 — FIX-03): Uses damped `Z50_Safe` from `QMV_BLACKBOX_PROXY` v2 instead of raw un-damped Z50!
            let Some(ref bb2) = features.qmv_blackbox_v2 else {
                return (false, false, false, false);
            };
            if p.qmv_use_vnindex_gate && !qmv_vnindex_gate_ok(candles, i, config) {
                return (false, false, false, false);
            }
            let (Some(cur_bb), Some(prev_bb)) = (bb2.bars.get(i), bb2.bars.get(i - 1)) else {
                return (false, false, false, false);
            };
            let (Some(m20), Some(m50)) = (
                features.sma_20.get(i).copied().flatten(),
                features.sma_50.get(i).copied().flatten(),
            ) else {
                return (false, false, false, false);
            };
            let reg = features.qmv_regime_div.get(i).copied().unwrap_or_default();
            let vpa = features.qmv_vpa.get(i).copied().unwrap_or_default();
            let rvol5 = causal_rvol_sma5_at(candles, features, i).unwrap_or(0.0);

            let (cf, pf, cs, ps) = match p.qmv_flow_horizon_pair {
                2 => (
                    cur_bb.z50_safe_t20,
                    prev_bb.z50_safe_t20,
                    cur_bb.mpicp,
                    prev_bb.mpicp,
                ),
                _ => (
                    cur_bb.z50_safe_t05,
                    prev_bb.z50_safe_t05,
                    cur_bb.z50_safe_t20,
                    prev_bb.z50_safe_t20,
                ),
            };
            let trend_ok = close >= m50 && m20 >= m50 * 0.985;
            let flow_support = matches!(
                cur_bb.bb_status,
                QmvBbStatus::TienDuyTri | QmvBbStatus::TienKhoe
            ) || cur_bb.tmc >= cur_bb.tma50 * 0.98;
            let turn_up = cur_bb.uon_len_t_plus
                || (pf <= p.qmv_flow_low_zone.max(35.0)
                    && cf > pf + 2.0
                    && cs >= ps - 0.5
                    && cs >= 32.0);
            let bull = match stage {
                1 => turn_up && close > prev_close && close >= candles[i].open,
                2 => trend_ok && turn_up && close > prev_close && close >= candles[i].open,
                _ => {
                    trend_ok
                        && flow_support
                        && turn_up
                        && close > prev_close
                        && close >= candles[i].open
                        && rvol5 >= 0.90
                }
            };

            let swing_exhausted = !reg.suppress_premature_rsi_sell
                && ps >= p.qmv_flow_high_zone
                && cs < ps
                && close < m20
                && close < candles[i].open;
            let trend_break = (close < m50 && prev_close < m50)
                || (close < m50 * 0.98 && close < candles[i].open)
                || vpa.vpa_state == QmvVpaRegimeState::ChristmasTreeClimax;
            let long_exit = swing_exhausted || trend_break;
            (bull, false, long_exit, false)
        }
        StrategyPresetKind::QmvCongestionBreakout => {
            let Some(ref matrix) = features.catalog_matrix else {
                return (false, false, false, false);
            };
            if p.qmv_use_vnindex_gate && !qmv_vnindex_gate_ok(candles, i, config) {
                return (false, false, false, false);
            }
            let regime = matrix.regime_at(i);
            if stage == 0 && regime == MarketRegime::Downtrend {
                return (false, false, false, false);
            }
            let (Some(u_prev), Some(m_prev), Some(l_prev), Some(box_hi), Some(box_lo)) = (
                features.bb.upper.get(i - 1).copied().flatten(),
                features.bb.middle.get(i - 1).copied().flatten(),
                features.bb.lower.get(i - 1).copied().flatten(),
                features.prior_box_high_15.get(i).copied().flatten(),
                features.prior_box_low_15.get(i).copied().flatten(),
            ) else {
                return (false, false, false, false);
            };
            if m_prev <= 0.0 {
                return (false, false, false, false);
            }
            let vpa = features.qmv_vpa.get(i).copied().unwrap_or_default();
            let prev_vpa = features.qmv_vpa.get(i - 1).copied().unwrap_or_default();
            let zone = features.qmv_zones.get(i).copied().unwrap_or_default();
            let bw_prev_pct = ((u_prev - l_prev) / m_prev) * 100.0;
            let was_tight = bw_prev_pct <= p.max_squeeze_bw_pct
                || prev_vpa.vpa_state == QmvVpaRegimeState::TietCung2A2
                || catalog_bool_recent(matrix, "qmv.vsa_withholding_supply", i - 1, 3)
                || catalog_bool_recent(matrix, "qmv.congestion_zone", i - 1, 2);
            let rvol5 = causal_rvol_sma5_at(candles, features, i).unwrap_or(0.0);
            let geom = CandleGeometry::from_candle(&candles[i]);
            let body_span = (close - candles[i].open).max(1.0e-9);
            // QMV `>= 2/3` real body strictly above box ceiling (`GAP-E5`) + `1/3` top close + `SMA(Vol, 5)`!
            let body_2_3_above_box = zone.breakout_body_2_3
                || (close > box_hi
                    && close > candles[i].open
                    && ((close - box_hi) / body_span) >= (2.0 / 3.0));
            let bull = match stage {
                1 => prev_close <= box_hi && close > box_hi && close > candles[i].open,
                2 => {
                    regime != MarketRegime::Downtrend
                        && was_tight
                        && prev_close <= box_hi
                        && close > box_hi
                        && body_2_3_above_box
                }
                _ => {
                    was_tight
                        && prev_close <= box_hi
                        && close > box_hi
                        && body_2_3_above_box
                        && rvol5 >= p.qmv_rvol_confirm
                        && geom.close_location >= 0.6667
                }
            };

            let m50_break = features.sma_50.get(i).copied().flatten().is_some_and(|m| {
                (close < m && prev_close < m) || (close < m * 0.98 && close < candles[i].open)
            });
            let dist_climax = vpa.vpa_state == QmvVpaRegimeState::ChristmasTreeClimax
                || (vpa.kill_green && rvol5 >= 1.8)
                || (rvol5 >= 2.5 && geom.close_location <= 0.25 && close < candles[i].open);
            let long_exit = (close < box_lo && close < candles[i].open) || m50_break || dist_climax;
            (bull, false, long_exit, false)
        }
        StrategyPresetKind::QmvMultiGateConfluence => {
            let (Some(matrix), Some(bb2)) = (&features.catalog_matrix, &features.qmv_blackbox_v2)
            else {
                return (false, false, false, false);
            };
            let vnidx_ok = if p.qmv_use_vnindex_gate {
                qmv_vnindex_gate_ok(candles, i, config)
            } else {
                true
            };
            let regime = matrix.regime_at(i);
            let (Some(m20), Some(m50)) = (
                features.sma_20.get(i).copied().flatten(),
                features.sma_50.get(i).copied().flatten(),
            ) else {
                return (false, false, false, false);
            };
            let Some(cur_bb) = bb2.bars.get(i) else {
                return (false, false, false, false);
            };
            let vpa = features.qmv_vpa.get(i).copied().unwrap_or_default();
            let zone = features.qmv_zones.get(i).copied().unwrap_or_default();
            let rvol5 = causal_rvol_sma5_at(candles, features, i).unwrap_or(0.0);

            let pillar1_trend = vnidx_ok
                && matches!(
                    regime,
                    MarketRegime::Uptrend | MarketRegime::Pullback | MarketRegime::Recovery
                )
                && close >= m50
                && m20 >= m50 * 0.985;

            let pillar2_flow = cur_bb.stars >= 3
                && cur_bb.tmc >= cur_bb.tma20
                && cur_bb.z50_safe_t20 >= 42.0
                && cur_bb.star_momentum != QmvStarMomentum::KemHon;

            let pillar3_setup = zone.breakout_body_2_3
                || vpa.spring
                || vpa.kill_red
                || catalog_bool_at(matrix, "qmv.ichimoku_v7_kumo_break_up", i)
                || catalog_bool_at(matrix, "qmv.ichimoku_v7_tk_cross_up", i)
                || catalog_bool_at(matrix, "qmv.new_high_50", i)
                || (catalog_bool_recent(matrix, "qmv.vsa_support_dry_up", i - 1, 3)
                    && rvol5 >= 1.15);

            let pillar4_rvol = rvol5 >= p.qmv_rvol_confirm.min(1.15)
                && close > prev_close
                && close > candles[i].open;

            let score = u8::from(pillar1_trend)
                + u8::from(pillar2_flow)
                + u8::from(pillar3_setup)
                + u8::from(pillar4_rvol);
            let req = p.qmv_min_pillars.clamp(3, 4);
            let bull = match stage {
                1 => pillar3_setup && close > candles[i].open,
                2 => pillar1_trend && pillar3_setup && close > candles[i].open,
                _ => pillar1_trend && score >= req && close > candles[i].open,
            };

            let vnidx_bear_shock =
                p.qmv_use_vnindex_gate && !vnidx_ok && close < m20 && close < candles[i].open;
            let trend_lost = (close < m50 && prev_close < m50)
                || (close < m50 * 0.98 && close < candles[i].open);
            let climax_top = vpa.vpa_state == QmvVpaRegimeState::ChristmasTreeClimax
                || (vpa.upthrust && !vpa.upthrust_negated_3bar && rvol5 >= 2.2);
            let long_exit = trend_lost || vnidx_bear_shock || climax_top;
            (bull, false, long_exit, false)
        }
        StrategyPresetKind::QmvTrendPullbackBb15 => {
            if p.qmv_use_vnindex_gate && !qmv_vnindex_gate_ok(candles, i, config) {
                return (false, false, false, false);
            }
            let reg = features.qmv_regime_div.get(i).copied().unwrap_or_default();
            let vpa = features.qmv_vpa.get(i).copied().unwrap_or_default();
            let prev_vpa = features.qmv_vpa.get(i - 1).copied().unwrap_or_default();
            let rvol5 = causal_rvol_sma5_at(candles, features, i).unwrap_or(0.0);
            let m20_opt = features.sma_20.get(i).copied().flatten();
            let m50_opt = features.sma_50.get(i).copied().flatten();
            let m50_ok = m50_opt.is_some_and(|m| close >= m * 0.99);
            let m50_rising = i >= 5
                && m50_opt
                    .zip(features.sma_50.get(i - 5).copied().flatten())
                    .is_some_and(|(cur, old)| cur >= old * 1.001);
            let m20_trend = m20_opt
                .zip(m50_opt)
                .is_some_and(|(m20, m50)| m20 >= m50 * 0.985);
            let bb15_lo_reclaim = features
                .bb
                .lower
                .get(i)
                .copied()
                .flatten()
                .is_some_and(|lo| {
                    (candles[i].low <= lo * 1.008 || candles[i - 1].low <= lo * 1.008) && close > lo
                });
            let ma20_dry_pullback = m50_rising
                && m20_opt.is_some_and(|m20| {
                    (candles[i].low <= m20 * 1.006 || candles[i - 1].low <= m20 * 1.006)
                        && close > m20
                })
                && (vpa.spring
                    || vpa.kill_red
                    || prev_vpa.vpa_state == QmvVpaRegimeState::TietCung2A2);
            let custom_bb_second_dip = if p.qmv_bb_period.is_some_and(|bp| bp != 15) {
                let prior_dip = (i.saturating_sub(20)..i.saturating_sub(2)).any(|k| {
                    features
                        .bb
                        .lower
                        .get(k)
                        .copied()
                        .flatten()
                        .is_some_and(|lo| candles[k].low <= lo * 1.005)
                });
                prior_dip && bb15_lo_reclaim && close > candles[i].open
            } else {
                reg.bb15_2_second_dip_buy
            };
            let pullback_trigger = custom_bb_second_dip
                || reg.hidden_bull_div
                || (reg.ichimoku_v7_bear_trap_buy && rvol5 >= 0.95)
                || (m50_rising && bb15_lo_reclaim && rvol5 >= 0.95)
                || (ma20_dry_pullback && rvol5 >= 0.95);
            let bull = match stage {
                1 => {
                    (custom_bb_second_dip
                        || reg.hidden_bull_div
                        || reg.ichimoku_v7_bear_trap_buy
                        || bb15_lo_reclaim)
                        && close >= candles[i].open
                }
                2 => {
                    m50_ok
                        && m20_trend
                        && reg.mode != QmvMarketMode::TrendingDown
                        && (custom_bb_second_dip
                            || reg.hidden_bull_div
                            || reg.ichimoku_v7_bear_trap_buy
                            || (m50_rising && bb15_lo_reclaim))
                        && close >= candles[i].open
                        && close > prev_close * 0.998
                }
                _ => {
                    m50_ok
                        && m20_trend
                        && reg.mode != QmvMarketMode::TrendingDown
                        && pullback_trigger
                        && close >= candles[i].open
                        && close > prev_close * 0.998
                }
            };
            // Lock out premature `RSI > 70` exits in TrendingUp! Exit only on SMA50 trend break or climax.
            let m50_lost = features.sma_50.get(i).copied().flatten().is_some_and(|m| {
                (close < m && prev_close < m) || (close < m * 0.975 && close < candles[i].open)
            });
            let xmas_top = vpa.vpa_state == QmvVpaRegimeState::ChristmasTreeClimax
                || (vpa.kill_green && rvol5 >= 1.8);
            (bull, false, m50_lost || xmas_top, false)
        }
        StrategyPresetKind::QmvBreakoutRetest2A2 => {
            if p.qmv_use_vnindex_gate && !qmv_vnindex_gate_ok(candles, i, config) {
                return (false, false, false, false);
            }
            let vpa = features.qmv_vpa.get(i).copied().unwrap_or_default();
            let prev_vpa = features.qmv_vpa.get(i - 1).copied().unwrap_or_default();
            let zone = features.qmv_zones.get(i).copied().unwrap_or_default();
            let cy = features.qmv_cycle.get(i).copied().unwrap_or_default();
            let rvol5 = causal_rvol_sma5_at(candles, features, i).unwrap_or(0.0);
            let cycle_ok = matches!(
                cy.node,
                QmvCycleNode::Node0Accumulation
                    | QmvCycleNode::Node1BreakoutStageD
                    | QmvCycleNode::Node2Reaccum
                    | QmvCycleNode::Node3MarkupAcceleration
            );
            let m50_ok = features
                .sma_50
                .get(i)
                .copied()
                .flatten()
                .is_none_or(|m| close >= m * 0.99);
            let atr = features.atr.get(i).copied().flatten().unwrap_or(0.0);
            let sup_touch_ok = if p.enforce_max_2_zone_touches {
                (1..=2).contains(&zone.support_touches)
                    && zone
                        .support_zone_upper
                        .is_some_and(|su| candles[i].low <= su + 0.35 * atr)
            } else {
                zone.support_touches >= 2
                    && zone
                        .support_zone_upper
                        .is_some_and(|su| candles[i].low <= su + 0.35 * atr)
            };
            let max2_ok = !p.enforce_max_2_zone_touches
                || zone_touches_ok_for_retest(candles, features, i, atr);
            let breakout_2_3 = m50_ok
                && cycle_ok
                && zone.breakout_body_2_3
                && rvol5 >= p.qmv_rvol_confirm
                && close > candles[i].open;
            let retest_2a2 = m50_ok
                && cycle_ok
                && max2_ok
                && (prev_vpa.vpa_state == QmvVpaRegimeState::TietCung2A2
                    || vpa.vpa_state == QmvVpaRegimeState::TietCung2A2
                    || sup_touch_ok)
                && (vpa.vpa_state == QmvVpaRegimeState::HealthyAbsorption
                    || vpa.spring
                    || vpa.kill_red
                    || rvol5 >= p.qmv_rvol_confirm.min(1.10))
                && close > prev_close
                && close > candles[i].open;
            let bull = match stage {
                1 => {
                    (zone.breakout_body_2_3 || (zone.support_touches >= 2 && close > prev_close))
                        && close > candles[i].open
                }
                2 => {
                    m50_ok
                        && (zone.breakout_body_2_3
                            || (cycle_ok && zone.support_touches >= 2 && close > prev_close))
                        && close > candles[i].open
                }
                _ => breakout_2_3 || retest_2a2,
            };
            let box67_trap = matches!(
                cy.node,
                QmvCycleNode::Node6Breakdown | QmvCycleNode::Node7Redistrib
            );
            let m50_lost = features.sma_50.get(i).copied().flatten().is_some_and(|m| {
                (close < m && prev_close < m) || (close < m * 0.975 && close < candles[i].open)
            });
            let xmas_top = vpa.vpa_state == QmvVpaRegimeState::ChristmasTreeClimax;
            (bull, false, box67_trap || m50_lost || xmas_top, false)
        }
        StrategyPresetKind::PaMedioPullbackChoch => {
            let Some(ref matrix) = features.catalog_matrix else {
                return (false, false, false, false);
            };
            if p.qmv_use_vnindex_gate && !qmv_vnindex_gate_ok(candles, i, config) {
                return (false, false, false, false);
            }
            let vpa = features.qmv_vpa.get(i).copied().unwrap_or_default();
            let mp = features.pa_medio.get(i);
            let m50_ok = features
                .sma_50
                .get(i)
                .copied()
                .flatten()
                .is_none_or(|m| close >= m * 0.985);
            let atr = features.atr.get(i).copied().flatten().unwrap_or(0.0);
            let medio_up = mp.is_some_and(|m| m.trend == MedioTrendState::Uptrend);
            let choch = catalog_bool_at(matrix, "pa.medio_pullback_end_choch", i);
            let raw_fibo = catalog_bool_at(matrix, "pa.medio_golden_fibo_confluence", i);
            let fibo_conf = raw_fibo && close > prev_close && close > candles[i].open;
            let fresh_flip_zone_12 = p.enforce_max_2_zone_touches
                && mp.is_some_and(|m| {
                    (1..=2).contains(&m.keylevel_touches)
                        && m.flip_zone_level.is_some_and(|fz| {
                            let safe_atr = if atr > 1.0e-9 {
                                atr
                            } else {
                                (candles[i].high - candles[i].low).max(close.abs() * 0.012)
                            };
                            candles[i].low <= fz + 0.45 * safe_atr && close >= fz
                        })
                })
                && close > prev_close
                && close > candles[i].open;
            let max2_ok = !p.enforce_max_2_zone_touches
                || zone_touches_ok_for_retest(candles, features, i, atr);
            let bull = match stage {
                1 => choch || raw_fibo,
                2 => medio_up && (choch || fibo_conf),
                _ => medio_up && m50_ok && max2_ok && (choch || fibo_conf || fresh_flip_zone_12),
            };
            let trend_flip = mp.is_some_and(|m| m.trend == MedioTrendState::Downtrend);
            let m50_lost = features
                .sma_50
                .get(i)
                .copied()
                .flatten()
                .is_some_and(|m50| close < m50 && prev_close < m50);
            let xmas_top = vpa.vpa_state == QmvVpaRegimeState::ChristmasTreeClimax;
            (bull, false, trend_flip || m50_lost || xmas_top, false)
        }
        StrategyPresetKind::UnifiedTamHop123Bo => {
            let Some(ref matrix) = features.catalog_matrix else {
                return (false, false, false, false);
            };
            if p.qmv_use_vnindex_gate && !qmv_vnindex_gate_ok(candles, i, config) {
                return (false, false, false, false);
            }
            let mp = features.pa_medio.get(i);
            let np = features.pa_nukida.get(i);
            let vpa = features.qmv_vpa.get(i).copied().unwrap_or_default();
            let zone = features.qmv_zones.get(i).copied().unwrap_or_default();
            let cur_bb = features
                .qmv_blackbox_v2
                .as_ref()
                .and_then(|b| b.bars.get(i));
            let rvol5 = causal_rvol_sma5_at(candles, features, i).unwrap_or(0.0);

            let m50_ok = features
                .sma_50
                .get(i)
                .copied()
                .flatten()
                .is_none_or(|m| close >= m * 0.99);
            let medio_ok = m50_ok
                && mp.is_some_and(|m| m.trend == MedioTrendState::Uptrend && !m.in_no_mans_land);
            let qmv_ok = cur_bb.is_some_and(|b| {
                b.stars >= 3 && (b.tmc >= b.tma20 || b.star_momentum != QmvStarMomentum::KemHon)
            }) || catalog_bool_recent(matrix, "qmv.v2.blackbox_star_4plus", i, 3)
                || catalog_bool_recent(matrix, "qmv.v2.vpa_effort_result_bull", i, 2);
            let trigger_ok = catalog_bool_at(matrix, "pa.nukida_123bo_bull_trigger", i)
                || catalog_bool_at(matrix, "pa.medio_pullback_end_choch", i)
                || (cur_bb.is_some_and(|b| b.stars >= 4)
                    && (zone.breakout_body_2_3 || vpa.spring || vpa.kill_red));
            // FIX-04: Nukida Finger Pattern is the SOLE counter-trend reversal exception when Room >= 2.5R!
            let finger_reversal_bull = np.is_some_and(|n| {
                n.counter_trend_finger_allowed
                    && n.active_123bo
                        .is_some_and(|p| p.direction == crate::indicators::NukidaDirection::Long)
            });

            let atr = features.atr.get(i).copied().flatten().unwrap_or(0.0);
            let max2_ok = !p.enforce_max_2_zone_touches
                || zone.breakout_body_2_3
                || zone_touches_ok_for_retest(candles, features, i, atr);
            let bull = match stage {
                1 => trigger_ok || finger_reversal_bull,
                2 => (medio_ok && trigger_ok) || finger_reversal_bull,
                _ => {
                    (medio_ok && max2_ok && qmv_ok && trigger_ok && rvol5 >= 0.90)
                        || (finger_reversal_bull && qmv_ok && rvol5 >= 1.0)
                }
            };
            let xmas_warn = vpa.vpa_state == QmvVpaRegimeState::ChristmasTreeClimax;
            let medio_broken = mp.is_some_and(|m| m.trend == MedioTrendState::Downtrend);
            let m50_broken = features
                .sma_50
                .get(i)
                .copied()
                .flatten()
                .is_some_and(|m| close < m && prev_close < m);
            (bull, false, xmas_warn || medio_broken || m50_broken, false)
        }
        StrategyPresetKind::PaTwoWayDerivatives => {
            let Some(ref matrix) = features.catalog_matrix else {
                return (false, false, false, false);
            };
            let mp = features.pa_medio.get(i);
            let np = features.pa_nukida.get(i);
            let medio_up =
                mp.is_some_and(|m| m.trend == MedioTrendState::Uptrend && !m.in_no_mans_land);
            let medio_dn =
                mp.is_some_and(|m| m.trend == MedioTrendState::Downtrend && !m.in_no_mans_land);
            let bo_bull = catalog_bool_at(matrix, "pa.nukida_123bo_bull_trigger", i)
                || catalog_bool_at(matrix, "pa.medio_pullback_end_choch", i);
            let bo_bear = catalog_bool_at(matrix, "pa.nukida_123bo_bear_trigger", i);
            // FIX-04: Sole counter-trend override via Nukida Finger Pattern (`Room >= 2.5R`, no wick sweep)!
            let finger_bull = np.is_some_and(|n| {
                n.counter_trend_finger_allowed
                    && n.active_123bo
                        .is_some_and(|p| p.direction == crate::indicators::NukidaDirection::Long)
            });
            let finger_bear = np.is_some_and(|n| {
                n.counter_trend_finger_allowed
                    && n.active_123bo
                        .is_some_and(|p| p.direction == crate::indicators::NukidaDirection::Short)
            });
            let sweep_bull = p.s11_relax_htf_bias_on_sweep
                && np.is_some_and(|n| {
                    !n.wick_sweep_penalty
                        && n.room_to_opp_r >= 1.5
                        && n.active_123bo.is_some_and(|pat| {
                            pat.direction == crate::indicators::NukidaDirection::Long
                                && super::m4_unified::detect_causal_liquidity_sweep_before_123bo(
                                    candles, &pat, i,
                                )
                        })
                });
            let sweep_bear = p.s11_relax_htf_bias_on_sweep
                && np.is_some_and(|n| {
                    !n.wick_sweep_penalty
                        && n.room_to_opp_r >= 1.5
                        && n.active_123bo.is_some_and(|pat| {
                            pat.direction == crate::indicators::NukidaDirection::Short
                                && super::m4_unified::detect_causal_liquidity_sweep_before_123bo(
                                    candles, &pat, i,
                                )
                        })
                });
            let (bull, bear) = match stage {
                1 => (bo_bull || finger_bull, bo_bear || finger_bear),
                2 => {
                    let raw_up = mp.is_some_and(|m| m.trend == MedioTrendState::Uptrend);
                    let raw_dn = mp.is_some_and(|m| m.trend == MedioTrendState::Downtrend);
                    (
                        (raw_up && bo_bull) || finger_bull,
                        (raw_dn && bo_bear) || finger_bear,
                    )
                }
                _ => (
                    (medio_up && bo_bull) || finger_bull || sweep_bull,
                    (medio_dn && bo_bear) || finger_bear || sweep_bear,
                ),
            };
            let (l_exit, s_exit) = if p.s11_relax_htf_bias_on_sweep {
                let fresh_medio_dn = medio_dn
                    && features
                        .pa_medio
                        .get(i - 1)
                        .is_none_or(|m| m.trend != MedioTrendState::Downtrend);
                let fresh_medio_up = medio_up
                    && features
                        .pa_medio
                        .get(i - 1)
                        .is_none_or(|m| m.trend != MedioTrendState::Uptrend);
                (bear || fresh_medio_dn, bull || fresh_medio_up)
            } else {
                (bear || medio_dn, bull || medio_up)
            };
            (bull, bear, l_exit, s_exit)
        }
        StrategyPresetKind::SumiV4PaFlipzoneVp => {
            if i < 55 {
                return (false, false, false, false);
            }
            let c = &candles[i];
            if features.venue.is_vn_cash_equity()
                && features
                    .causal_stock_dna
                    .get(i)
                    .is_some_and(|d| d.is_bo_cung)
            {
                return (false, false, false, false);
            }
            let Some(m50) = features.sma_50.get(i).copied().flatten() else {
                return (false, false, false, false);
            };
            let Some(bb) = features.native_bb_v41.as_ref().and_then(|s| s.bars.get(i)) else {
                return (false, false, false, false);
            };

            let m50_ok = close >= m50 * 0.995;
            let cy = features.qmv_cycle.get(i).copied().unwrap_or_default();
            let cycle_ok = matches!(
                cy.node,
                QmvCycleNode::Node0Accumulation
                    | QmvCycleNode::Node1BreakoutStageD
                    | QmvCycleNode::Node2Reaccum
                    | QmvCycleNode::Node3MarkupAcceleration
            );
            let bb_tier1_ok = bb.passes_tier1_flow_gate();
            let vpa = features.qmv_vpa.get(i).copied().unwrap_or_default();
            let prev_vpa = features.qmv_vpa.get(i - 1).copied().unwrap_or_default();
            let zone = features.qmv_zones.get(i).copied().unwrap_or_default();
            let mp = features.pa_medio.get(i);
            let vp = features.rolling_vp60.get(i).copied().unwrap_or_default();
            let atr = features
                .atr
                .get(i)
                .copied()
                .flatten()
                .unwrap_or_else(|| (c.high - c.low).max(close * 0.015))
                .max(1.0e-9);
            let rvol5 = features.rvol_sma5_v4.get(i).copied().unwrap_or(1.0);
            let rvol5_prev = features.rvol_sma5_v4.get(i - 1).copied().unwrap_or(1.0);

            // Leg A: Structural Flip-Zone / Support <= 2 touches × Rolling VP60 VA Shelf (<= 2 prior 20d touches) × VPA Dry-Up
            let medio_flip_touch = mp.is_some_and(|m| {
                (1..=2).contains(&m.keylevel_touches)
                    && m.flip_zone_level
                        .is_some_and(|fz| c.low <= fz + 0.40 * atr && close >= fz * 0.995)
            });
            let qmv_sup_touch = (1..=2).contains(&zone.support_touches)
                && !zone.third_touch_alert
                && zone
                    .support_zone_upper
                    .is_some_and(|su| c.low <= su + 0.35 * atr && close >= su * 0.99);
            let vp_shelf_support = !vp.valid
                || (vp.prior_vah_poc_touches_20d <= 2
                    && close >= vp.val_price * 0.985
                    && c.low <= vp.vah_price.max(vp.poc_price) + 0.70 * atr);
            let dry_supply = prev_vpa.vpa_state == QmvVpaRegimeState::TietCung2A2
                || vpa.vpa_state == QmvVpaRegimeState::TietCung2A2
                || bb.supply_dryup_bull
                || rvol5_prev <= p.v4_dry_rvol_max;
            let geom = CandleGeometry::from_candle(c);
            let demand_return = vpa.vpa_state == QmvVpaRegimeState::HealthyAbsorption
                || vpa.spring
                || vpa.kill_red
                || (geom.close_location >= 0.65 && rvol5 >= 1.05);
            let leg_a_core = (medio_flip_touch || qmv_sup_touch)
                && demand_return
                && close > c.open
                && close > prev_close;
            let leg_a_retest = m50_ok && cycle_ok && vp_shelf_support && dry_supply && leg_a_core;

            // Leg B: Structural Breakout >= 2/3 body (`RVOL_SMA5 >= bo_rvol_min`) opening into Rolling VP60 LVN / Open Air
            let raw_bo_2_3 = zone.breakout_body_2_3;
            let leg_b_core = raw_bo_2_3 && close > c.open;
            let leg_b_breakout = m50_ok
                && cycle_ok
                && raw_bo_2_3
                && rvol5 >= p.v4_bo_rvol_min
                && vp.in_lvn_or_open_air
                && close > c.open;

            // R2: 3-Day Exhausted Run Veto (`>= 2.0 * ATR14` near overhead HVN) & Causal R:R >= 1.2 against overhead 60d HVN > Close * 1.015
            let mut veto_3day_or_rr = false;
            if p.v4_use_vp_rr_and_exhaustion_veto && i >= 3 {
                let three_up = close > prev_close
                    && prev_close > candles[i - 2].close
                    && candles[i - 2].close > candles[i - 3].close;
                let run_span = c.high - candles[i - 3].close.min(candles[i - 2].low);
                let near_hvn = vp
                    .next_hvn_above
                    .is_some_and(|hvn| hvn <= close + 0.85 * atr);
                if three_up && run_span >= 2.0 * atr && near_hvn && !raw_bo_2_3 {
                    veto_3day_or_rr = true;
                }
                if let Some(hvn) = vp.next_hvn_above {
                    let stop_anchor = mp
                        .and_then(|m| m.flip_zone_level)
                        .or(zone.support_zone_mid)
                        .unwrap_or(c.low)
                        - 0.5 * atr;
                    let risk = (close - stop_anchor).max(0.8 * atr);
                    let reward = (hvn - close).max(0.0);
                    if reward / risk < 1.2 {
                        veto_3day_or_rr = true;
                    }
                }
            }

            let day = c.timestamp.div_euclid(86_400);
            let (vni_above_sma50, vni_bear_breakdown) = if !p.qmv_use_vnindex_gate {
                (true, false)
            } else if let Some(&(above_m50, bear_bd)) = features.vni_sma50_day_state.get(&day) {
                (above_m50, bear_bd)
            } else {
                (qmv_vnindex_gate_ok(candles, i, config), false)
            };

            let bull = match stage {
                1 => leg_a_core || leg_b_core,
                2 => {
                    m50_ok
                        && cycle_ok
                        && ((leg_a_core && vp_shelf_support)
                            || (leg_b_core && vp.in_lvn_or_open_air))
                }
                _ => {
                    vni_above_sma50
                        && bb_tier1_ok
                        && !veto_3day_or_rr
                        && (leg_a_retest || leg_b_breakout)
                }
            };

            let box67_breakdown = matches!(
                cy.node,
                QmvCycleNode::Node6Breakdown | QmvCycleNode::Node7Redistrib
            );
            let vni_bear_defense = vni_bear_breakdown && close < c.open;
            let xmas_climax = vpa.vpa_state == QmvVpaRegimeState::ChristmasTreeClimax;
            let extended_stalling = close >= m50 * 1.20
                && (vpa.vpa_state == QmvVpaRegimeState::StallingHighVol || vpa.kill_green)
                && close < c.open;
            let recent_2of3_bear_div = (i.saturating_sub(2)..=i).any(|k| {
                features
                    .qmv_regime_div
                    .get(k)
                    .is_some_and(|r| r.majority_2of3_regular_bear_div)
            });
            let consensus_div_outflow = recent_2of3_bear_div && bb.em_05 < 0.0;
            let m50_prev = features.sma_50.get(i - 1).copied().flatten().unwrap_or(m50);
            let m50_broken =
                (close < m50 && prev_close < m50_prev) || (close < m50 * 0.975 && close < c.open);
            let long_exit = box67_breakdown
                || xmas_climax
                || extended_stalling
                || consensus_div_outflow
                || vni_bear_defense
                || m50_broken;
            (bull, false, long_exit, false)
        }
    };
    if p.skip_after_3bar_directional_run {
        if bull && is_exhausted_3bar_directional_run(candles, features, i, true) {
            bull = false;
        }
        if bear && is_exhausted_3bar_directional_run(candles, features, i, false) {
            bear = false;
        }
    }
    if bull && p.qmv_use_vnindex_gate && !qmv_vnindex_gate_ok(candles, i, config) {
        bull = false;
    }
    if features.tier_domain_blocked_long {
        bull = false;
    }
    (bull, bear, long_exit, short_exit)
}

#[inline]
fn zone_touches_ok_for_retest(
    candles: &[Candle],
    features: &PrecomputedFeatures,
    i: usize,
    atr: f64,
) -> bool {
    let c = &candles[i];
    let safe_atr = if atr > 1.0e-9 {
        atr
    } else {
        (c.high - c.low).max(c.close.abs() * 0.012).max(1.0e-9)
    };
    let qmv_fatigued = features.qmv_zones.get(i).is_some_and(|z| {
        z.third_touch_alert
            || z.box_slope == crate::indicators::QmvBoxSlopeKind::FlatRev3
            || (z.support_touches > 2
                && z.support_zone_upper
                    .is_some_and(|su| c.low <= su + 0.35 * safe_atr))
    });
    let medio_fatigued = features
        .pa_medio
        .get(i)
        .is_some_and(|m| m.keylevel_touches > 2);
    !qmv_fatigued && !medio_fatigued
}

fn is_exhausted_3bar_directional_run(
    candles: &[Candle],
    features: &PrecomputedFeatures,
    i: usize,
    is_bull: bool,
) -> bool {
    if i < 3 || i >= candles.len() {
        return false;
    }
    let atr = features
        .atr
        .get(i)
        .copied()
        .flatten()
        .unwrap_or_else(|| (candles[i].high - candles[i].low).max(candles[i].close.abs() * 0.012))
        .max(1.0e-9);
    let c0 = &candles[i];
    let c1 = &candles[i - 1];
    let c2 = &candles[i - 2];
    let c3 = &candles[i - 3];
    if is_bull {
        let three_up = c0.close > c1.close && c1.close > c2.close && c2.close > c3.close;
        if !three_up {
            return false;
        }
        let base_lo = c3.close.min(c2.low).min(c1.low);
        let total_span = (c0.close - c3.close).max(c0.high - base_lo);
        if total_span < 2.2 * atr {
            return false;
        }
        let prior_start = i.saturating_sub(25);
        let prior_hi = candles[prior_start..i]
            .iter()
            .map(|b| b.high)
            .fold(f64::NEG_INFINITY, f64::max);
        let near_qmv_res = features.qmv_zones.get(i).is_some_and(|z| {
            !z.breakout_body_2_3
                && z.resistance_zone_lower.is_some_and(|rl| {
                    c0.high >= rl - 0.35 * atr
                        && c0.close <= z.resistance_zone_mid.unwrap_or(rl) + 0.35 * atr
                })
        });
        let near_medio_res = features.pa_medio.get(i).is_some_and(|m| {
            m.in_no_mans_land
                || m.swing_high
                    .is_some_and(|sh| c0.high >= sh - 0.50 * atr && c0.close <= sh + 0.25 * atr)
        });
        let near_prior_hi = prior_hi.is_finite()
            && c0.high >= prior_hi - 0.50 * atr
            && c0.close <= prior_hi + 0.25 * atr;
        near_qmv_res || near_medio_res || near_prior_hi
    } else {
        let three_dn = c0.close < c1.close && c1.close < c2.close && c2.close < c3.close;
        if !three_dn {
            return false;
        }
        let base_hi = c3.close.max(c2.high).max(c1.high);
        let total_span = (c3.close - c0.close).max(base_hi - c0.low);
        if total_span < 2.2 * atr {
            return false;
        }
        let prior_start = i.saturating_sub(25);
        let prior_lo = candles[prior_start..i]
            .iter()
            .map(|b| b.low)
            .fold(f64::INFINITY, f64::min);
        let near_medio_sup = features.pa_medio.get(i).is_some_and(|m| {
            m.in_no_mans_land
                || m.swing_low
                    .is_some_and(|sl| c0.low <= sl + 0.50 * atr && c0.close >= sl - 0.25 * atr)
        });
        let near_prior_lo = prior_lo.is_finite()
            && c0.low <= prior_lo + 0.50 * atr
            && c0.close >= prior_lo - 0.25 * atr;
        near_medio_sup || near_prior_lo
    }
}

#[inline]
fn catalog_bool_at(matrix: &PrecomputedCatalogMatrix, id: &str, bar_idx: usize) -> bool {
    let Some(c_idx) = catalog_entry_index(id) else {
        return false;
    };
    matrix
        .point_at(c_idx, bar_idx)
        .is_some_and(|pt| pt.quality.is_valid() && pt.bool_value == Some(true))
}

#[inline]
fn catalog_bool_recent(
    matrix: &PrecomputedCatalogMatrix,
    id: &str,
    bar_idx: usize,
    window: usize,
) -> bool {
    let Some(c_idx) = catalog_entry_index(id) else {
        return false;
    };
    let start = bar_idx.saturating_sub(window.saturating_sub(1));
    (start..=bar_idx).any(|k| {
        matrix
            .point_at(c_idx, k)
            .is_some_and(|pt| pt.quality.is_valid() && pt.bool_value == Some(true))
    })
}

/// Causal relative volume against `SMA(Vol, 5)` per QMV VPA Doctrine (`GAP-E5` / `FIX-03`).
#[inline]
fn causal_rvol_sma5_at(
    candles: &[Candle],
    features: &PrecomputedFeatures,
    i: usize,
) -> Option<f64> {
    if let Some(rv) = features.qmv_vpa.get(i).and_then(|v| v.rvol_sma5)
        && rv.is_finite()
    {
        return Some(rv);
    }
    if i < 4 || i >= candles.len() {
        return None;
    }
    let v = candles[i].volume;
    if !v.is_finite() || v < 0.0 {
        return None;
    }
    let sum: f64 = candles[i - 4..=i]
        .iter()
        .map(|b| {
            if b.volume.is_finite() {
                b.volume.max(0.0)
            } else {
                0.0
            }
        })
        .sum();
    if sum <= 0.0 {
        return None;
    }
    Some(v / (sum / 5.0))
}

/// Strictly causal Weekly `EMA(200)` projected onto daily bars using Monday-anchored ISO week
/// buckets (`zero lookahead`: never sees Friday's close on Monday).
fn compute_causal_weekly_ema200(candles: &[Candle]) -> Vec<Option<f64>> {
    let n = candles.len();
    let mut out = vec![None; n];
    if n == 0 {
        return out;
    }
    const ALPHA: f64 = 2.0 / 201.0;
    const MIN_SEED_WEEKS: usize = 20;

    let mut completed_closes: Vec<f64> = Vec::new();
    let mut ema_completed: Option<f64> = None;
    let mut cur_week_bucket: Option<i64> = None;
    let mut last_close_in_week: Option<f64> = None;

    for (t, c) in candles.iter().enumerate() {
        let ts_sec = if c.timestamp.abs() >= 100_000_000_000 {
            c.timestamp.div_euclid(1_000)
        } else {
            c.timestamp
        };
        // Unix epoch 1970-01-01 was Thursday (+3 days aligns Monday 00:00 UTC to bucket boundary).
        let week_bucket = (ts_sec + 3 * 86_400).div_euclid(604_800);
        if let Some(prev_wb) = cur_week_bucket
            && week_bucket != prev_wb
            && let Some(wk_close) = last_close_in_week.filter(|v| v.is_finite() && *v > 0.0)
        {
            completed_closes.push(wk_close);
            ema_completed = match ema_completed {
                Some(prev_e) => Some(prev_e + ALPHA * (wk_close - prev_e)),
                None if completed_closes.len() >= MIN_SEED_WEEKS => {
                    let sum: f64 = completed_closes.iter().sum();
                    Some(sum / completed_closes.len() as f64)
                }
                None => None,
            };
        }
        cur_week_bucket = Some(week_bucket);
        if c.close.is_finite() && c.close > 0.0 {
            last_close_in_week = Some(c.close);
            // Causal provisional weekly EMA at bar `t`: uses prior completed EMA + current close `<= t`.
            if let Some(prev_e) = ema_completed {
                out[t] = Some(prev_e + ALPHA * (c.close - prev_e));
            }
        }
    }
    out
}

#[inline]
fn qmv_vnindex_gate_ok(candles: &[Candle], i: usize, config: &BacktestConfig) -> bool {
    let Some(ref ok_days) = config.benchmark_non_downtrend_days else {
        return true;
    };
    let day = candles[i].timestamp.div_euclid(86_400);
    ok_days.contains(&day)
}

/// $O(N)$ monotonic-deque prior-window maximum: `out[i] = max(values[i - window .. i])` (`TEST-CAUSAL-003`).
fn compute_prior_window_max(values: &[f64], window: usize) -> Vec<Option<f64>> {
    let n = values.len();
    let mut out = vec![None; n];
    if window == 0 || n <= window {
        return out;
    }
    let mut deque: VecDeque<usize> = VecDeque::with_capacity(window + 1);
    for i in 0..n {
        // Evict indices outside `[i - window, i - 1]` BEFORE reading `front()` for `out[i]`.
        if let Some(min_valid) = i.checked_sub(window) {
            while deque.front().is_some_and(|&idx| idx < min_valid) {
                deque.pop_front();
            }
            if let Some(&front_idx) = deque.front()
                && values[front_idx].is_finite()
            {
                out[i] = Some(values[front_idx]);
            }
        }
        // Now insert `i` so it participates starting at `i + 1` (strictly excluding bar `i` from `out[i]`).
        let v = values[i];
        if v.is_finite() {
            while deque.back().is_some_and(|&b_idx| values[b_idx] <= v) {
                deque.pop_back();
            }
            deque.push_back(i);
        }
    }
    out
}

/// $O(N)$ monotonic-deque prior-window minimum: `out[i] = min(values[i - window .. i])` (`TEST-CAUSAL-003`).
fn compute_prior_window_min(values: &[f64], window: usize) -> Vec<Option<f64>> {
    let n = values.len();
    let mut out = vec![None; n];
    if window == 0 || n <= window {
        return out;
    }
    let mut deque: VecDeque<usize> = VecDeque::with_capacity(window + 1);
    for i in 0..n {
        if let Some(min_valid) = i.checked_sub(window) {
            while deque.front().is_some_and(|&idx| idx < min_valid) {
                deque.pop_front();
            }
            if let Some(&front_idx) = deque.front()
                && values[front_idx].is_finite()
            {
                out[i] = Some(values[front_idx]);
            }
        }
        let v = values[i];
        if v.is_finite() {
            while deque.back().is_some_and(|&b_idx| values[b_idx] >= v) {
                deque.pop_back();
            }
            deque.push_back(i);
        }
    }
    out
}

#[inline]
fn effective_min_holding_bars(min_holding_bars: usize, timeframe: Timeframe) -> usize {
    if min_holding_bars == 0 {
        return 0;
    }
    match timeframe {
        Timeframe::W1 => min_holding_bars.div_ceil(5),
        Timeframe::MN1 => min_holding_bars.div_ceil(21),
        _ => min_holding_bars,
    }
}

/// Normalizes VN spot-specific board lot (`lot_step = 100`), `tax_sell_bps`, and `T+2` lockup
/// when comparing across heterogeneous asset classes (`BTCUSDT`, `SPY`, `VN30F1M`, `VNINDEX`) in
/// `run_multi_symbol_battle` (`[MINOR-01]`).
#[inline]
pub(crate) fn normalize_config_for_universe_feed(
    base: &BacktestConfig,
    preset: DataSourcePreset,
    effective_tf: Timeframe,
) -> BacktestConfig {
    let mut cfg = base.clone();
    match preset {
        DataSourcePreset::Vn30Basket => {
            cfg.risk.min_holding_bars =
                effective_min_holding_bars(cfg.risk.min_holding_bars, effective_tf);
        }
        DataSourcePreset::BtcUsdt15mJson
        | DataSourcePreset::CafeFIndexCsv
        | DataSourcePreset::SyntheticVnindex => {
            cfg.lot_step = 0.0;
            cfg.tax_sell_bps = 0.0;
            cfg.risk.min_holding_bars = 0;
        }
        DataSourcePreset::IntradayVn30F1m | DataSourcePreset::SpyDailyCsv => {
            if cfg.lot_step > 1.0 {
                cfg.lot_step = 1.0;
            }
            cfg.tax_sell_bps = 0.0;
            cfg.risk.min_holding_bars = 0;
        }
        DataSourcePreset::CustomFile => {
            cfg.risk.min_holding_bars =
                effective_min_holding_bars(cfg.risk.min_holding_bars, effective_tf);
        }
    }
    cfg
}

/// Slices `candles` causally up to `options.replay_cutoff_timestamp`, withholding any un-aggregated
/// coarse tail bar whose closing boundary exceeds `cutoff` when `cutoff` falls strictly inside the
/// interior of that bar (`[CRITICAL-01]`), while recognizing exchange-specific session closes
/// (`VN30F1M`/`HOSE`/`HNX`/`UPCOM` `04:29:59` H1 & `07:44:59` H1/H4/D1/W1 UTC, `US` `20:59:59` UTC,
/// and `D1 -> W1` Friday weekly closes) when `symbol` is supplied (`[CRITIC-R17-CRITICAL-01]`).
#[inline]
pub(crate) fn slice_causal_series_for_symbol_and_options<'a>(
    symbol: Option<&str>,
    candles: &'a [Candle],
    timeframe: Timeframe,
    options: BacktestRunOptions,
) -> &'a [Candle] {
    match options.replay_cutoff_timestamp {
        None => candles,
        Some(cutoff) => {
            let mut end = candles.partition_point(|c| c.timestamp <= cutoff);
            if !options.incomplete_tail_bar
                && end > 0
                && let Some(last) = candles.get(end - 1)
            {
                let close_ts = last
                    .timestamp
                    .saturating_add(timeframe.seconds().max(1).saturating_sub(1));
                if cutoff > last.timestamp && cutoff < close_ts {
                    let sym_trimmed = symbol.map(str::trim).filter(|s| !s.is_empty());
                    let is_incomplete = match sym_trimmed {
                        None => true,
                        Some(sym) => {
                            let m1_incomplete = is_bucket_incomplete_at_close_for_symbol(
                                sym,
                                last.timestamp,
                                cutoff,
                                Timeframe::M1,
                                timeframe,
                            );
                            if !m1_incomplete {
                                false
                            } else if timeframe == Timeframe::W1 {
                                let venue =
                                    crate::journal::ExchangeVenue::infer_from_symbol_and_preset(
                                        sym,
                                        DataSourcePreset::CustomFile,
                                    );
                                !(venue != crate::journal::ExchangeVenue::CryptoSpotPerp
                                    && cutoff.saturating_sub(last.timestamp) >= 4 * 86_400 + 86_399)
                            } else {
                                true
                            }
                        }
                    };
                    if is_incomplete {
                        end -= 1;
                    }
                }
            }
            &candles[..end]
        }
    }
}

pub(crate) fn compare_tearsheets_desc(
    a: &BacktestTearsheet,
    b: &BacktestTearsheet,
    metric: SweepRankingMetric,
) -> core::cmp::Ordering {
    match metric {
        SweepRankingMetric::TotalReturnPct => cmp_f64_desc(a.total_return_pct, b.total_return_pct),
        SweepRankingMetric::SharpeRatio => cmp_opt_f64_desc(a.sharpe_ratio, b.sharpe_ratio)
            .then_with(|| cmp_f64_desc(a.total_return_pct, b.total_return_pct)),
        SweepRankingMetric::ProfitFactor => {
            // Note: 0-loss winning strategies (`num_winners > 0 && num_losers == 0`) have `profit_factor == None` ("∞"),
            // which should rank ABOVE finite PF, whereas 0-trade (`num_trades == 0`) `None` ranks BELOW finite PF!
            let pf_score = |t: &BacktestTearsheet| -> Option<f64> {
                if let Some(pf) = t.profit_factor {
                    Some(pf)
                } else if t.num_winners > 0 && t.num_losers == 0 {
                    Some(1.0e9 + t.realized_net_profit.max(0.0))
                } else {
                    None
                }
            };
            cmp_opt_f64_desc(pf_score(a), pf_score(b))
                .then_with(|| cmp_f64_desc(a.total_return_pct, b.total_return_pct))
        }
        SweepRankingMetric::CalmarRatio => cmp_opt_f64_desc(a.calmar_ratio, b.calmar_ratio)
            .then_with(|| cmp_f64_desc(a.total_return_pct, b.total_return_pct)),
    }
}

#[inline]
fn cmp_f64_desc(a: f64, b: f64) -> core::cmp::Ordering {
    match (a.is_finite(), b.is_finite()) {
        (true, true) => b.total_cmp(&a),
        (true, false) => core::cmp::Ordering::Less,
        (false, true) => core::cmp::Ordering::Greater,
        (false, false) => core::cmp::Ordering::Equal,
    }
}

#[inline]
fn cmp_opt_f64_desc(a: Option<f64>, b: Option<f64>) -> core::cmp::Ordering {
    match (a.filter(|v| v.is_finite()), b.filter(|v| v.is_finite())) {
        (Some(va), Some(vb)) => vb.total_cmp(&va),
        (Some(_), None) => core::cmp::Ordering::Less,
        (None, Some(_)) => core::cmp::Ordering::Greater,
        (None, None) => core::cmp::Ordering::Equal,
    }
}
