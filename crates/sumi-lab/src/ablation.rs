use serde::{Deserialize, Serialize};
use sumi_core::backtest::{BacktestEquityPoint, BacktestTrade};

/// Pure trade-level performance diagnostics computed across the complete causal signal pool (`Fix 5A`),
/// independent of portfolio slot saturation (`8`-slot cap).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TradeLevelMetrics {
    pub num_signal_trades: usize,
    pub win_rate_pct: f64,
    pub avg_net_return_pct: f64,
    pub median_net_return_pct: f64,
    pub profit_factor: f64,
    pub mean_bars_held: f64,
    pub median_bars_held: f64,
    pub cost_to_gross_edge_pct: f64,
}

impl Default for TradeLevelMetrics {
    fn default() -> Self {
        Self {
            num_signal_trades: 0,
            win_rate_pct: 0.0,
            avg_net_return_pct: 0.0,
            median_net_return_pct: 0.0,
            profit_factor: 0.0,
            mean_bars_held: 0.0,
            median_bars_held: 0.0,
            cost_to_gross_edge_pct: 999.9,
        }
    }
}

impl TradeLevelMetrics {
    #[must_use]
    pub fn from_trades(trades: &[BacktestTrade]) -> Self {
        if trades.is_empty() {
            return Self::default();
        }
        let n = trades.len();
        let mut wins = 0_usize;
        let mut sum_ret = 0.0_f64;
        let mut sum_bars = 0_usize;
        let mut pos_net = 0.0_f64;
        let mut neg_net_abs = 0.0_f64;
        let mut sum_gross = 0.0_f64;
        let mut sum_costs = 0.0_f64;
        let mut rets = Vec::with_capacity(n);
        let mut bars = Vec::with_capacity(n);

        for tr in trades {
            if tr.net_pnl > 1.0e-9 {
                wins += 1;
                pos_net += tr.net_pnl;
            } else if tr.net_pnl < -1.0e-9 {
                neg_net_abs += tr.net_pnl.abs();
            }
            sum_ret += tr.return_pct;
            sum_bars += tr.bars_held;
            sum_gross += tr.gross_pnl;
            sum_costs += tr.entry_fee + tr.exit_fee + tr.exit_tax;
            rets.push(if tr.return_pct.is_finite() {
                tr.return_pct
            } else {
                0.0
            });
            bars.push(tr.bars_held as f64);
        }

        rets.sort_by(f64::total_cmp);
        bars.sort_by(f64::total_cmp);
        let median_of = |sorted: &[f64]| -> f64 {
            let mid = sorted.len() / 2;
            if sorted.len().is_multiple_of(2) {
                0.5 * (sorted[mid - 1] + sorted[mid])
            } else {
                sorted[mid]
            }
        };

        let pf = if neg_net_abs > 1.0e-9 {
            pos_net / neg_net_abs
        } else if pos_net > 1.0e-9 {
            9.99
        } else {
            0.0
        };
        let cost_pct = if sum_gross > 1.0e-6 {
            ((sum_costs / sum_gross) * 100.0).min(999.9)
        } else {
            999.9
        };

        Self {
            num_signal_trades: n,
            win_rate_pct: (wins as f64 / n as f64) * 100.0,
            avg_net_return_pct: sum_ret / (n as f64),
            median_net_return_pct: median_of(&rets),
            profit_factor: pf,
            mean_bars_held: sum_bars as f64 / (n as f64),
            median_bars_held: median_of(&bars),
            cost_to_gross_edge_pct: cost_pct,
        }
    }
}

/// Standardized evaluation snapshot of a single `(dials, active_rule_mask)` run on a window/tier slice.
///
/// Primary portfolio fields (`num_trades`, `realized_net_profit`, `total_return_pct`, `cagr_pct`, `max_drawdown_pct`,
/// `sharpe_ratio`, `profit_factor`) reflect **(B) the unleveraged `1 tỷ VND` `8-Slot` Capped Capital Portfolio**
/// (`125 triệu VND/slot` initial, deterministic causal `PIT` liquidity rank priority), while `trade_level` reports
/// **(A) Pure Unconstrained Trade-Level Metrics** across all valid `PIT` signals (`Fix 5`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VariantEvalSummary {
    pub num_trades: usize,
    pub realized_net_profit: f64,
    pub total_return_pct: f64,
    pub cagr_pct: f64,
    pub max_drawdown_pct: f64,
    pub sharpe_ratio: f64,
    pub calmar_ratio: f64,
    pub profit_factor: f64,
    pub win_rate_pct: f64,
    pub total_fees_and_tax: f64,
    pub gross_profit_before_costs: f64,
    /// `total_fees_and_tax / gross_profit_before_costs` (`+inf` or `9.99` when gross `<= 0`).
    pub cost_to_gross_edge_ratio: f64,
    pub dt1_net_profit: f64,
    pub dt2_net_profit: f64,
    pub daily_circuit_breaker_violations: usize,
    #[serde(default)]
    pub trade_level: TradeLevelMetrics,
    #[serde(default)]
    pub slot_rejected_trades: usize,
    #[serde(default)]
    pub avg_active_slots: f64,
    #[serde(default)]
    pub max_active_slots: usize,
    /// Exact mean `((equity - cash) / equity) * 100.0` across all `equity_curve` days (`[0.0, 100.0]`).
    #[serde(default)]
    pub avg_deployed_equity_nav_pct: f64,
    #[serde(skip)]
    pub bar_returns: Vec<f64>,
    #[serde(skip)]
    pub equity_curve: Vec<BacktestEquityPoint>,
}

impl Default for VariantEvalSummary {
    fn default() -> Self {
        Self {
            num_trades: 0,
            realized_net_profit: 0.0,
            total_return_pct: 0.0,
            cagr_pct: 0.0,
            max_drawdown_pct: 0.0,
            sharpe_ratio: 0.0,
            calmar_ratio: 0.0,
            profit_factor: 0.0,
            win_rate_pct: 0.0,
            total_fees_and_tax: 0.0,
            gross_profit_before_costs: 0.0,
            cost_to_gross_edge_ratio: 9.99,
            dt1_net_profit: 0.0,
            dt2_net_profit: 0.0,
            daily_circuit_breaker_violations: 0,
            trade_level: TradeLevelMetrics::default(),
            slot_rejected_trades: 0,
            avg_active_slots: 0.0,
            max_active_slots: 0,
            avg_deployed_equity_nav_pct: 0.0,
            bar_returns: Vec::new(),
            equity_curve: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SequentialAblationRow {
    pub step_index: usize,
    pub step_label: String,
    pub rule_mask: u64,
    pub num_trades: usize,
    pub total_return_pct: f64,
    pub sharpe_ratio: f64,
    pub max_drawdown_pct: f64,
    pub profit_factor: f64,
    pub delta_sharpe_vs_prev: f64,
    /// Positive means this step REDUCED `MaxDD` relative to previous step.
    pub dd_reduction_vs_prev_pct: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LeaveOneOutRuleRow {
    pub rule_index: usize,
    pub rule_name: String,
    pub mask_without_rule: u64,
    pub without_num_trades: usize,
    pub full_num_trades: usize,
    pub delta_sharpe: f64,
    /// Positive means keeping `R_k` reduces `MaxDD` (`without_dd - full_dd`).
    pub max_dd_reduction_pct: f64,
    /// Fraction of trades pruned when `R_k` is enabled (`(without_trades - full_trades) / without_trades`).
    pub trades_cut_ratio: f64,
    pub delta_profit_factor: f64,
    pub is_redundant_superstition: bool,
    pub status_badge: String,
    pub note_vi: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Gate2AblationReport {
    pub candidate_label: String,
    pub original_rule_mask: u64,
    pub effective_rule_mask: u64,
    pub sequential_ladder: Vec<SequentialAblationRow>,
    pub leave_one_out: Vec<LeaveOneOutRuleRow>,
    pub redundant_rules: Vec<String>,
    pub base_summary: VariantEvalSummary,
    pub full_summary: VariantEvalSummary,
    pub reduced_summary: VariantEvalSummary,
    pub passed: bool,
}

/// Gate 2: Runs **Sequential Rule Addition** (`Base -> +R1 -> +R1+R2 ...`) and
/// **Leave-One-Out (`Full - R_k`)** marginal edge audit.
///
/// Flags rule `R_k` as `REDUNDANT_SUPERSTITION` whenever:
/// - `(delta_sharpe <= 0.0 && max_dd_reduction_pct < 1.5)`, OR
/// - `(trades_cut_ratio > 0.50 && delta_profit_factor < 0.10)`.
///
/// Automatically constructs the pruned `effective_rule_mask` removing all superstitious rules.
pub fn run_rule_by_rule_ablation<F>(
    candidate_label: &str,
    rule_names: &[String],
    full_mask: u64,
    require_positive_edge_over_base: bool,
    mut eval_mask: F,
) -> Gate2AblationReport
where
    F: FnMut(u64) -> VariantEvalSummary,
{
    let k_rules = rule_names.len().min(63);
    if k_rules == 0 || full_mask == 0 {
        let base = eval_mask(0);
        let row = SequentialAblationRow {
            step_index: 0,
            step_label: "Base (Không gắn thêm quy tắc phụ)".to_owned(),
            rule_mask: 0,
            num_trades: base.num_trades,
            total_return_pct: base.total_return_pct,
            sharpe_ratio: base.sharpe_ratio,
            max_drawdown_pct: base.max_drawdown_pct,
            profit_factor: base.profit_factor,
            delta_sharpe_vs_prev: 0.0,
            dd_reduction_vs_prev_pct: 0.0,
        };
        let passed = base.realized_net_profit > 0.0;
        return Gate2AblationReport {
            candidate_label: candidate_label.to_owned(),
            original_rule_mask: 0,
            effective_rule_mask: 0,
            sequential_ladder: vec![row],
            leave_one_out: Vec::new(),
            redundant_rules: Vec::new(),
            base_summary: base.clone(),
            full_summary: base.clone(),
            reduced_summary: base,
            passed,
        };
    }

    let mut cache = std::collections::BTreeMap::<u64, VariantEvalSummary>::new();
    let mut get_eval = |mask: u64| -> VariantEvalSummary {
        if let Some(hit) = cache.get(&mask) {
            return hit.clone();
        }
        let val = eval_mask(mask);
        cache.insert(mask, val.clone());
        val
    };

    let base_summary = get_eval(0);
    let mut sequential_ladder = Vec::with_capacity(k_rules + 1);
    sequential_ladder.push(SequentialAblationRow {
        step_index: 0,
        step_label: "Base".to_owned(),
        rule_mask: 0,
        num_trades: base_summary.num_trades,
        total_return_pct: base_summary.total_return_pct,
        sharpe_ratio: base_summary.sharpe_ratio,
        max_drawdown_pct: base_summary.max_drawdown_pct,
        profit_factor: base_summary.profit_factor,
        delta_sharpe_vs_prev: 0.0,
        dd_reduction_vs_prev_pct: 0.0,
    });

    let mut running_mask = 0_u64;
    let mut prev_sharpe = base_summary.sharpe_ratio;
    let mut prev_dd = base_summary.max_drawdown_pct;
    for (idx, r_name) in rule_names.iter().enumerate().take(k_rules) {
        let bit = 1_u64 << idx;
        if (full_mask & bit) == 0 {
            continue;
        }
        running_mask |= bit;
        let cur = get_eval(running_mask);
        let d_sharpe = cur.sharpe_ratio - prev_sharpe;
        let dd_red = prev_dd - cur.max_drawdown_pct;
        sequential_ladder.push(SequentialAblationRow {
            step_index: idx + 1,
            step_label: format!("+ {r_name}"),
            rule_mask: running_mask,
            num_trades: cur.num_trades,
            total_return_pct: cur.total_return_pct,
            sharpe_ratio: cur.sharpe_ratio,
            max_drawdown_pct: cur.max_drawdown_pct,
            profit_factor: cur.profit_factor,
            delta_sharpe_vs_prev: d_sharpe,
            dd_reduction_vs_prev_pct: dd_red,
        });
        prev_sharpe = cur.sharpe_ratio;
        prev_dd = cur.max_drawdown_pct;
    }

    let full_summary = get_eval(full_mask);
    let mut leave_one_out = Vec::with_capacity(k_rules);
    let mut redundant_rules = Vec::new();
    let mut effective_rule_mask = full_mask;

    for (idx, r_name) in rule_names.iter().enumerate().take(k_rules) {
        let bit = 1_u64 << idx;
        if (full_mask & bit) == 0 {
            continue;
        }
        let mask_without = full_mask & !bit;
        let without = get_eval(mask_without);

        let delta_sharpe = full_summary.sharpe_ratio - without.sharpe_ratio;
        let max_dd_reduction_pct = without.max_dd_pct_safe() - full_summary.max_dd_pct_safe();
        let trades_cut_ratio = if without.num_trades > 0 {
            (without.num_trades.saturating_sub(full_summary.num_trades) as f64)
                / (without.num_trades as f64)
        } else {
            0.0
        };
        let delta_pf = full_summary.profit_factor - without.profit_factor;

        let no_risk_adj_gain = delta_sharpe <= 0.0 && max_dd_reduction_pct < 1.5;
        let over_pruned_low_pf = trades_cut_ratio > 0.50 && delta_pf < 0.10;
        let is_superstition = no_risk_adj_gain || over_pruned_low_pf;

        let (badge, note_vi) = if is_superstition {
            effective_rule_mask &= !bit;
            redundant_rules.push(r_name.clone());
            let reason = if over_pruned_low_pf {
                format!(
                    "Cắt {:.1}% số lệnh nhưng PF chỉ tăng {:+.2} (< +0.10)",
                    trades_cut_ratio * 100.0,
                    delta_pf
                )
            } else {
                format!(
                    "ΔSharpe = {:+.3} (<= 0) và giảm MaxDD = {:+.2}% (< 1.5%)",
                    delta_sharpe, max_dd_reduction_pct
                )
            };
            ("REDUNDANT_SUPERSTITION".to_owned(), reason)
        } else {
            (
                "MARGINAL_EDGE_CONFIRMED".to_owned(),
                format!(
                    "Đóng góp biên dương: ΔSharpe = {:+.3}, Giảm MaxDD = {:+.2}%, ΔPF = {:+.2}",
                    delta_sharpe, max_dd_reduction_pct, delta_pf
                ),
            )
        };

        leave_one_out.push(LeaveOneOutRuleRow {
            rule_index: idx,
            rule_name: r_name.clone(),
            mask_without_rule: mask_without,
            without_num_trades: without.num_trades,
            full_num_trades: full_summary.num_trades,
            delta_sharpe,
            max_dd_reduction_pct,
            trades_cut_ratio,
            delta_profit_factor: delta_pf,
            is_redundant_superstition: is_superstition,
            status_badge: badge,
            note_vi,
        });
    }

    let reduced_summary = get_eval(effective_rule_mask);
    let passed = if require_positive_edge_over_base {
        effective_rule_mask != 0
            && reduced_summary.realized_net_profit > 0.0
            && (reduced_summary.sharpe_ratio > base_summary.sharpe_ratio
                || (base_summary.max_drawdown_pct - reduced_summary.max_drawdown_pct) >= 1.5)
    } else {
        reduced_summary.realized_net_profit > 0.0
    };

    Gate2AblationReport {
        candidate_label: candidate_label.to_owned(),
        original_rule_mask: full_mask,
        effective_rule_mask,
        sequential_ladder,
        leave_one_out,
        redundant_rules,
        base_summary,
        full_summary,
        reduced_summary,
        passed,
    }
}

impl VariantEvalSummary {
    #[inline]
    #[must_use]
    pub fn compute_deployed_equity_pct_from_curve(curve: &[BacktestEquityPoint]) -> f64 {
        if curve.is_empty() {
            return 0.0;
        }
        let mut sum = 0.0_f64;
        let mut cnt = 0_usize;
        for pt in curve {
            if pt.equity.is_finite() && pt.equity > 0.0 && pt.cash.is_finite() {
                sum += ((pt.equity - pt.cash) / pt.equity).clamp(0.0, 1.0) * 100.0;
                cnt += 1;
            }
        }
        if cnt > 0 { sum / (cnt as f64) } else { 0.0 }
    }

    #[inline]
    fn max_dd_pct_safe(&self) -> f64 {
        if self.max_drawdown_pct.is_finite() {
            self.max_drawdown_pct
        } else {
            0.0
        }
    }
}
