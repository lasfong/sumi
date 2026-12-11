use serde::{Deserialize, Serialize};
use sumi_core::backtest::{compute_deflated_sharpe_prob_pct, compute_non_annualized_sharpe};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DsrEvaluation {
    /// Probability `[0.0, 1.0]` that true Sharpe exceeds multiple-testing expected maximum `SR_0`.
    pub dsr_prob: f64,
    pub dsr_prob_pct: f64,
    pub non_annualized_sr: f64,
    pub skewness: f64,
    pub pearson_kurtosis: f64,
    pub cumulative_trials_m_total: usize,
    pub trials_sr_std: Option<f64>,
    pub passed: bool,
}

/// Computes empirical standard deviation across per-bar non-annualized Sharpe ratios of a trial batch.
#[must_use]
pub fn compute_trials_bar_sr_std(trial_bar_srs: &[f64]) -> Option<f64> {
    let finite: Vec<f64> = trial_bar_srs
        .iter()
        .copied()
        .filter(|v| v.is_finite())
        .collect();
    if finite.len() < 2 {
        return None;
    }
    let n = finite.len() as f64;
    let mean = finite.iter().sum::<f64>() / n;
    let var = finite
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

/// Evaluates Bailey & López de Prado (2014) **Deflated Sharpe Ratio (`DSR`)** penalized by
/// cumulative family trials `M_total` from `research_ledger.jsonl`.
#[must_use]
pub fn evaluate_deflated_sharpe(
    bar_returns: &[f64],
    cumulative_trials_m_total: usize,
    trials_sr_std: Option<f64>,
    min_dsr_prob: f64,
) -> DsrEvaluation {
    let m_total = cumulative_trials_m_total.max(1);
    let (skewness, pearson_kurtosis) = compute_skew_and_pearson_kurtosis(bar_returns);
    let non_annualized_sr = compute_non_annualized_sharpe(bar_returns).unwrap_or(0.0);
    let dsr_prob_pct =
        compute_deflated_sharpe_prob_pct(bar_returns, m_total, trials_sr_std).unwrap_or(0.0);
    let dsr_prob = (dsr_prob_pct * 0.01).clamp(0.0, 1.0);
    let passed = dsr_prob.is_finite() && non_annualized_sr > 0.0 && dsr_prob >= min_dsr_prob;

    DsrEvaluation {
        dsr_prob,
        dsr_prob_pct,
        non_annualized_sr,
        skewness,
        pearson_kurtosis,
        cumulative_trials_m_total: m_total,
        trials_sr_std,
        passed,
    }
}

fn compute_skew_and_pearson_kurtosis(returns: &[f64]) -> (f64, f64) {
    let n = returns.len();
    if n < 3 {
        return (0.0, 3.0);
    }
    let mean = returns.iter().sum::<f64>() / (n as f64);
    let mut var_sum = 0.0_f64;
    for &r in returns {
        let d = r - mean;
        var_sum += d * d;
    }
    let std = (var_sum / ((n - 1) as f64)).sqrt();
    if std <= 1.0e-12 || !std.is_finite() {
        return (0.0, 3.0);
    }
    let mut m3 = 0.0_f64;
    let mut m4 = 0.0_f64;
    for &r in returns {
        let z = (r - mean) / std;
        let z2 = z * z;
        m3 += z2 * z;
        m4 += z2 * z2;
    }
    (m3 / (n as f64), (m4 / (n as f64)).max(1.0))
}
