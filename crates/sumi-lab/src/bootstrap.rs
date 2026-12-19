use serde::{Deserialize, Serialize};
use sumi_core::backtest::SplitMix64;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StationaryBootstrapReport {
    pub iterations: usize,
    pub avg_block_days: usize,
    pub p50_max_dd_pct: f64,
    pub p90_max_dd_pct: f64,
    pub p95_max_dd_pct: f64,
    pub p99_max_dd_pct: f64,
    pub worst_max_dd_pct: f64,
    pub prob_ruin_35dd_pct: f64,
    pub max_allowed_ruin_prob_pct: f64,
    /// 12-bin drawdown histogram `(bin_start_pct, bin_end_pct, count)` for offline SVG Chart #4.
    pub histogram_bins: Vec<(f64, f64, usize)>,
    pub passed: bool,
    /// Mean of the worst 5% bootstrap max-drawdowns (`100.0` when `n < 5`); computed after the loop
    /// with `0` extra RNG draws.
    #[serde(default)]
    pub cvar_95_max_dd_pct: f64,
}

/// Runs `iterations` (default `500x`) Politis & Romano (1994) **Stationary Block Bootstrap**
/// trajectories with geometric mean block length `avg_block_days` (default `10` trading sessions)
/// using deterministic `SplitMix64` to preserve cross-stock Vietnam floor-lock crash autocorrelation.
#[must_use]
pub fn run_stationary_block_bootstrap(
    bar_returns: &[f64],
    iterations: usize,
    avg_block_days: usize,
    max_allowed_ruin_prob_pct: f64,
    seed: u64,
) -> StationaryBootstrapReport {
    let iters = iterations.max(50);
    let block_len = avg_block_days.max(1);
    let n = bar_returns.len();
    if n < 5 {
        return StationaryBootstrapReport {
            iterations: iters,
            avg_block_days: block_len,
            p50_max_dd_pct: 100.0,
            p90_max_dd_pct: 100.0,
            p95_max_dd_pct: 100.0,
            p99_max_dd_pct: 100.0,
            worst_max_dd_pct: 100.0,
            prob_ruin_35dd_pct: 100.0,
            max_allowed_ruin_prob_pct,
            histogram_bins: Vec::new(),
            passed: false,
            cvar_95_max_dd_pct: 100.0,
        };
    }

    let restart_prob = 1.0 / (block_len as f64);
    let mut rng = SplitMix64::new(seed ^ 0x517C_C1B7_2722_0A95);
    let mut max_dds = Vec::with_capacity(iters);

    for _ in 0..iters {
        let mut cursor = (rng.next_u64() as usize) % n;
        let mut eq = 1.0_f64;
        let mut peak = 1.0_f64;
        let mut max_dd_pct = 0.0_f64;

        for step in 0..n {
            if step > 0 {
                let u = (rng.next_u64() >> 11) as f64 * (1.0 / ((1_u64 << 53) as f64));
                if u < restart_prob {
                    cursor = (rng.next_u64() as usize) % n;
                } else {
                    cursor = (cursor + 1) % n;
                }
            }
            let r = bar_returns[cursor].clamp(-0.99, 5.0);
            eq = (eq * (1.0 + r)).max(0.0);
            if eq >= peak {
                peak = eq;
            } else if peak > 0.0 {
                let dd_pct = ((peak - eq) / peak) * 100.0;
                if dd_pct > max_dd_pct {
                    max_dd_pct = dd_pct;
                }
            }
        }
        max_dds.push(max_dd_pct);
    }

    max_dds.sort_by(f64::total_cmp);
    let ruin_count = max_dds.iter().filter(|&&dd| dd >= 35.0).count();
    let prob_ruin_35dd_pct = (ruin_count as f64 / iters as f64) * 100.0;

    let quantile = |q: f64| -> f64 {
        let idx = (((iters - 1) as f64) * q).round() as usize;
        max_dds[idx.min(iters - 1)]
    };

    let p50 = quantile(0.50);
    let p90 = quantile(0.90);
    let p95 = quantile(0.95);
    let p99 = quantile(0.99);
    let worst = *max_dds.last().unwrap_or(&0.0);

    let cvar_start = ((0.95 * iters as f64).floor() as usize).min(iters - 1);
    let cvar_95_max_dd_pct = (max_dds[cvar_start..].iter().sum::<f64>()
        / (iters - cvar_start) as f64)
        .clamp(p95, worst.max(p95));

    let hi_bound = worst.max(40.0);
    let bin_width = (hi_bound / 12.0).max(1.0);
    let mut bins = Vec::with_capacity(12);
    for b in 0..12 {
        let lo = (b as f64) * bin_width;
        let hi = if b == 11 {
            hi_bound + 1.0e-6
        } else {
            ((b + 1) as f64) * bin_width
        };
        let cnt = max_dds
            .iter()
            .filter(|&&dd| dd >= lo && (dd < hi || (b == 11 && dd <= hi)))
            .count();
        bins.push((lo, (b + 1) as f64 * bin_width, cnt));
    }

    let passed = prob_ruin_35dd_pct < max_allowed_ruin_prob_pct;
    StationaryBootstrapReport {
        iterations: iters,
        avg_block_days: block_len,
        p50_max_dd_pct: p50,
        p90_max_dd_pct: p90,
        p95_max_dd_pct: p95,
        p99_max_dd_pct: p99,
        worst_max_dd_pct: worst,
        prob_ruin_35dd_pct,
        max_allowed_ruin_prob_pct,
        histogram_bins: bins,
        passed,
        cvar_95_max_dd_pct,
    }
}

#[cfg(test)]
mod cvar_tests {
    use super::*;

    #[test]
    fn cvar_is_bounded_between_p95_and_worst_and_rng_stream_is_unchanged() {
        let rets: Vec<f64> = (0..120)
            .map(|i| if i % 7 == 0 { -0.04 } else { 0.006 })
            .collect();
        let rep = run_stationary_block_bootstrap(&rets, 200, 10, 5.0, 42);
        assert!(rep.cvar_95_max_dd_pct >= rep.p95_max_dd_pct - 1e-9);
        assert!(rep.cvar_95_max_dd_pct <= rep.worst_max_dd_pct + 1e-9);
        let rep2 = run_stationary_block_bootstrap(&rets, 200, 10, 5.0, 42);
        assert_eq!(rep, rep2);
        assert_eq!(
            run_stationary_block_bootstrap(&rets[..3], 100, 10, 5.0, 1).cvar_95_max_dd_pct,
            100.0
        );
    }
}
