pub mod audit_suite;
pub mod pa_touch_decay_3day;

use std::collections::BTreeMap;
use std::sync::Arc;

use sumi_core::backtest::SplitMix64;
use sumi_core::data::Timeframe;
use sumi_core::model::Candle;
use sumi_core::scanner::PrecomputedCatalogMatrix;

use crate::error::{LabError, LabResult};

pub use pa_touch_decay_3day::PaTouchDecay3DayPlugin;

/// Per-bar causal signal & position-sizing output emitted by a [`SandboxHypothesis`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SandboxBarSignal {
    pub long_entry: bool,
    pub short_entry: bool,
    pub long_exit: bool,
    pub short_exit: bool,
    /// Causal position scale multiplier (`1.0` = full size, `0.5` = half scale penalty, `0.0` = veto).
    pub size_multiplier: f64,
    /// Causal take-profit / target multiplier (`1.0` = default, `< 1.0` = tightened target).
    pub tp_scale_multiplier: f64,
    /// Continuous causal diagnostic score verified bit-for-bit (`f64::to_bits()`) by Gate 0's 30-cut test.
    pub diagnostic_score: f64,
}

impl Default for SandboxBarSignal {
    fn default() -> Self {
        Self {
            long_entry: false,
            short_entry: false,
            long_exit: false,
            short_exit: false,
            size_multiplier: 1.0,
            tp_scale_multiplier: 1.0,
            diagnostic_score: 0.0,
        }
    }
}

/// Series output across `0..candles.len()` emitted by [`SandboxHypothesis::evaluate_series`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SandboxSignalSeries {
    pub bars: Vec<SandboxBarSignal>,
}

impl SandboxSignalSeries {
    #[must_use]
    pub fn empty_with_len(len: usize) -> Self {
        Self {
            bars: vec![SandboxBarSignal::default(); len],
        }
    }
}

/// Authoritative trait for Rust experimental quantitative formulas (`crates/sumi-lab/src/sandbox/`).
pub trait SandboxHypothesis: Send + Sync {
    fn plugin_id(&self) -> &'static str;
    fn description_vi(&self) -> &'static str;
    /// Returns sub-rule labels so Gate 2 automatically runs Sequential & Leave-One-Out Ablation.
    fn rule_components(&self) -> &[&'static str];
    /// Evaluates a causal candle slice under `active_rule_mask` and parameter vector `dials`.
    fn evaluate_series(
        &self,
        symbol: &str,
        timeframe: Timeframe,
        candles: &[Candle],
        shared_catalog: Option<&PrecomputedCatalogMatrix>,
        active_rule_mask: u64,
        dials: &[f64],
    ) -> SandboxSignalSeries;

    /// Optional canonical dial ordering so `[dials]` in `.toml` binds deterministically by name.
    fn dial_names(&self) -> &[&'static str] {
        &[]
    }
}

#[must_use]
pub fn full_rule_mask_for_plugin(plugin: &dyn SandboxHypothesis) -> u64 {
    let n = plugin.rule_components().len();
    if n == 0 {
        0
    } else if n >= 64 {
        u64::MAX
    } else {
        (1_u64 << n) - 1
    }
}

/// Thread-safe registry of [`SandboxHypothesis`] plugins.
#[derive(Clone, Default)]
pub struct SandboxRegistry {
    plugins: BTreeMap<String, Arc<dyn SandboxHypothesis>>,
}

impl SandboxRegistry {
    #[must_use]
    pub fn with_builtins() -> Self {
        let mut reg = Self::default();
        reg.register(Arc::new(PaTouchDecay3DayPlugin));
        reg.register(Arc::new(audit_suite::B3RsiPullbackSma50Plugin));
        reg.register(Arc::new(audit_suite::SingleProxyBbV2Plugin));
        reg.register(Arc::new(audit_suite::SingleOscillatorDuelPlugin));
        reg.register(Arc::new(audit_suite::SingleIchimokuDuelPlugin));
        reg.register(Arc::new(audit_suite::SingleBollingerDuelPlugin));
        reg.register(Arc::new(audit_suite::SingleDivergenceDuelPlugin));
        reg.register(Arc::new(audit_suite::PureVpaPillarPlugin));
        reg.register(Arc::new(audit_suite::PureMedioPaPillarPlugin));
        reg.register(Arc::new(audit_suite::PureNukida123BoPillarPlugin));
        reg.register(Arc::new(audit_suite::AblateS1SupportVpaPlugin));
        reg.register(Arc::new(audit_suite::AblateS2BottomDivPlugin));
        reg.register(Arc::new(audit_suite::AblateS6MultiGatePlugin));
        reg.register(Arc::new(audit_suite::AblateS8Retest2A2Plugin));
        reg.register(Arc::new(audit_suite::AblateS9MedioChochPlugin));
        reg.register(Arc::new(audit_suite::AblateS10TamHopPlugin));
        reg
    }

    pub fn register(&mut self, plugin: Arc<dyn SandboxHypothesis>) {
        self.plugins.insert(plugin.plugin_id().to_owned(), plugin);
    }

    #[must_use]
    pub fn get(&self, plugin_id: &str) -> Option<Arc<dyn SandboxHypothesis>> {
        self.plugins.get(plugin_id).cloned()
    }
}

/// Gate 0: **30-Random-Cut Bit-Exact Causal Prefix Test** (`SplitMix64`).
///
/// Evaluates `plugin` on the full `candles` series and on `30` random causal prefix cuts `&candles[..=t_cut]`,
/// asserting that every boolean and every `f64::to_bits()` value at `0..=t_cut` matches 100% identically.
/// Any 1-bar lookahead (`candles[t + 1]`) or backward-mutating global normalization is caught immediately.
pub fn verify_30_cut_causal_prefix(
    plugin: &dyn SandboxHypothesis,
    symbol: &str,
    timeframe: Timeframe,
    candles: &[Candle],
    active_rule_mask: u64,
    dials: &[f64],
    seed: u64,
) -> LabResult<usize> {
    let n = candles.len();
    if n < 8 {
        return Ok(0);
    }

    let full_catalog = PrecomputedCatalogMatrix::compute(candles);
    let full_out = plugin.evaluate_series(
        symbol,
        timeframe,
        candles,
        Some(&full_catalog),
        active_rule_mask,
        dials,
    );
    if full_out.bars.len() != n {
        return Err(LabError::Gate0CausalLookaheadViolation {
            plugin_id: plugin.plugin_id().to_owned(),
            cut_index: n - 1,
            bar_index: 0,
            detail: format!(
                "output length {} did not match candle count {n}",
                full_out.bars.len()
            ),
        });
    }

    let min_cut = 4.min(n - 2);
    let max_cut = n - 2; // Ensures `t_cut + 1 < n` so `full` has a future bar that `prefix` lacks!
    let available = max_cut.saturating_sub(min_cut) + 1;
    let num_cuts = 30.min(available);

    let mut rng = SplitMix64::new(seed ^ 0xA5A5_5A5A_F0F0_0F0F);
    let mut cuts = Vec::with_capacity(num_cuts);
    if available <= 30 {
        for c in min_cut..=max_cut {
            cuts.push(c);
        }
    } else {
        let mut used = std::collections::BTreeSet::new();
        while cuts.len() < num_cuts {
            let candidate = min_cut + ((rng.next_u64() as usize) % available);
            if used.insert(candidate) {
                cuts.push(candidate);
            }
        }
    }

    for t_cut in cuts {
        let prefix_slice = &candles[..=t_cut];
        let prefix_catalog = PrecomputedCatalogMatrix::compute(prefix_slice);
        let prefix_out = plugin.evaluate_series(
            symbol,
            timeframe,
            prefix_slice,
            Some(&prefix_catalog),
            active_rule_mask,
            dials,
        );
        if prefix_out.bars.len() != t_cut + 1 {
            return Err(LabError::Gate0CausalLookaheadViolation {
                plugin_id: plugin.plugin_id().to_owned(),
                cut_index: t_cut,
                bar_index: t_cut,
                detail: format!(
                    "prefix output length {} != expected {}",
                    prefix_out.bars.len(),
                    t_cut + 1
                ),
            });
        }
        for k in 0..=t_cut {
            let a = &prefix_out.bars[k];
            let b = &full_out.bars[k];
            let same_bools = a.long_entry == b.long_entry
                && a.short_entry == b.short_entry
                && a.long_exit == b.long_exit
                && a.short_exit == b.short_exit;
            let same_floats = a.size_multiplier.to_bits() == b.size_multiplier.to_bits()
                && a.tp_scale_multiplier.to_bits() == b.tp_scale_multiplier.to_bits()
                && a.diagnostic_score.to_bits() == b.diagnostic_score.to_bits();
            if !same_bools || !same_floats {
                return Err(LabError::Gate0CausalLookaheadViolation {
                    plugin_id: plugin.plugin_id().to_owned(),
                    cut_index: t_cut,
                    bar_index: k,
                    detail: format!(
                        "causal prefix mismatch at bar {k} (cut {t_cut}): prefix={a:?} vs full={b:?}"
                    ),
                });
            }
        }
    }

    Ok(num_cuts)
}
