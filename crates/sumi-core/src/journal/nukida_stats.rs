//! Nukida Empirical Statistical Journal, 13-Factor Audit & `"Vào sai quy tắc"` Quarantine Engine (`Milestone M5`).
//!
//! Enforces Nukida's core statistical law (`TEST-PA-04-NUKIDA-QUARANTINE-STATS-SEPARATION`):
//! - Every closed trade can record the 7 Internal + 6 External Price Action / VPA confluence factors,
//!   entry trigger mode (`Early` / `MarketClose` / `LimitRetest`), and `mfe_max_r_before_sl` (capped at `10.0R`
//!   so lucky outlier runners never distort optimal fixed-target math).
//! - Any trade flagged `is_rule_violation_quarantined = true` (`"Vào sai quy tắc"`) is **100% isolated**
//!   from the strategy's `Valid Expectancy`, `Valid Win Rate`, `Valid Profit Factor`, and `Optimal Fixed R`,
//!   and is reported separately under the `Discipline Leak` bucket.

use serde::{Deserialize, Serialize};

use crate::backtest::MfeTargetRowDto;

/// Nukida's 3 canonical `123BO` entry execution modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NukidaEntryTriggerKind {
    Early,
    #[default]
    MarketClose,
    LimitRetest,
}

impl NukidaEntryTriggerKind {
    #[must_use]
    pub const fn label_vi(self) -> &'static str {
        match self {
            Self::Early => "Early (Vào sớm vùng 3)",
            Self::MarketClose => "Market (Đóng nến BO)",
            Self::LimitRetest => "Limit (Chờ Retest đường chạm)",
        }
    }
}

/// Canonical 7 Internal (`bit 0..6`) + 6 External (`bit 0..5`) Nukida × QMV audit record per trade.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NukidaFactorAuditRecord {
    pub trade_id: u64,
    pub ticker: String,
    pub entry_trigger: NukidaEntryTriggerKind,
    /// 7-bit mask of Internal Setup Factors (`0..=0b0111_1111`).
    pub internal_factors_mask: u8,
    /// 6-bit mask of External Context Factors (`0..=0b0011_1111`).
    pub external_factors_mask: u8,
    /// Maximum favorable excursion in `R` reached BEFORE hitting initial Stop-Loss (clamped to `[0.0, 10.0]`).
    pub mfe_max_r_before_sl: f64,
    pub realized_r: f64,
    pub net_pnl: f64,
    /// `"Vào sai quy tắc"` quarantine flag: when `true`, strictly excluded from valid method edge metrics!
    pub is_rule_violation_quarantined: bool,
    pub violation_reason: String,
    pub updated_at_ms: i64,
}

impl NukidaFactorAuditRecord {
    #[must_use]
    pub fn sanitized(mut self) -> Self {
        self.internal_factors_mask &= 0b0111_1111;
        self.external_factors_mask &= 0b0011_1111;
        self.mfe_max_r_before_sl = if self.mfe_max_r_before_sl.is_finite() {
            self.mfe_max_r_before_sl.clamp(0.0, 10.0)
        } else {
            0.0
        };
        if !self.realized_r.is_finite() {
            self.realized_r = 0.0;
        }
        if !self.net_pnl.is_finite() {
            self.net_pnl = 0.0;
        }
        self
    }

    #[must_use]
    pub const fn total_factor_score(&self) -> u8 {
        (self.internal_factors_mask & 0b0111_1111).count_ones() as u8
            + (self.external_factors_mask & 0b0011_1111).count_ones() as u8
    }
}

/// Strictly separated Method Edge vs. Rule-Violation Quarantine statistics (`Nukida Lesson 25–26`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NukidaQuarantineStatsReport {
    // 1. Valid Method Pool (`is_rule_violation_quarantined == false`)
    pub valid_trade_count: usize,
    pub valid_win_count: usize,
    pub valid_loss_count: usize,
    pub valid_win_rate_pct: f64,
    pub valid_net_pnl: f64,
    pub valid_profit_factor: Option<f64>,
    pub valid_expectancy_r: Option<f64>,
    pub optimal_fixed_r: f64,
    pub expected_r_at_optimal: f64,
    pub median_valid_mfe_r: f64,
    pub high_confluence_win_rate_pct: Option<f64>,
    pub mfe_distribution_rows: Vec<MfeTargetRowDto>,

    // 2. Quarantined `"Vào sai quy tắc"` Pool (`is_rule_violation_quarantined == true`)
    pub quarantined_trade_count: usize,
    pub quarantined_win_count: usize,
    pub quarantined_loss_count: usize,
    pub quarantined_win_rate_pct: f64,
    pub quarantined_net_pnl: f64,
    pub quarantined_expectancy_r: Option<f64>,
    pub discipline_leak_cost_abs: f64,
}

/// Computes Nukida statistical edge metrics with 100% mathematical isolation between
/// valid rule-abiding trades and quarantined `"Vào sai quy tắc"` trades (`TEST-PA-04`).
#[must_use]
pub fn compute_nukida_quarantined_journal_stats(
    records: &[NukidaFactorAuditRecord],
) -> NukidaQuarantineStatsReport {
    let mut valid_wins = 0usize;
    let mut valid_losses = 0usize;
    let mut valid_pnl = 0.0_f64;
    let mut valid_gross_win = 0.0_f64;
    let mut valid_gross_loss_abs = 0.0_f64;
    let mut valid_r_sum = 0.0_f64;
    let mut valid_mfe_rs: Vec<f64> = Vec::new();
    let mut hi_conf_cnt = 0usize;
    let mut hi_conf_wins = 0usize;

    let mut q_cnt = 0usize;
    let mut q_wins = 0usize;
    let mut q_losses = 0usize;
    let mut q_pnl = 0.0_f64;
    let mut q_r_sum = 0.0_f64;
    let mut leak_abs = 0.0_f64;

    for raw in records {
        let rec = raw.clone().sanitized();
        if rec.is_rule_violation_quarantined {
            q_cnt += 1;
            q_pnl += rec.net_pnl;
            q_r_sum += rec.realized_r;
            if rec.net_pnl > 1e-6 {
                q_wins += 1;
            } else if rec.net_pnl < -1e-6 {
                q_losses += 1;
                leak_abs += rec.net_pnl.abs();
            }
            continue;
        }

        valid_pnl += rec.net_pnl;
        valid_r_sum += rec.realized_r;
        // Strictly cap MFE at 10.0R so extreme black-swan runners never skew fixed-target selection
        valid_mfe_rs.push(rec.mfe_max_r_before_sl.clamp(0.0, 10.0));

        let is_win = rec.net_pnl > 1e-6 || (rec.net_pnl.abs() <= 1e-6 && rec.realized_r > 1e-6);
        if is_win {
            valid_wins += 1;
            valid_gross_win += rec.net_pnl.max(0.0);
        } else if rec.net_pnl < -1e-6 || rec.realized_r < -1e-6 {
            valid_losses += 1;
            valid_gross_loss_abs += rec.net_pnl.abs();
        }

        if rec.total_factor_score() >= 8 {
            hi_conf_cnt += 1;
            if is_win {
                hi_conf_wins += 1;
            }
        }
    }

    let valid_cnt = valid_mfe_rs.len();
    valid_mfe_rs.sort_by(|a, b| a.total_cmp(b));
    let median_valid_mfe_r = if valid_cnt == 0 {
        0.0
    } else {
        valid_mfe_rs[valid_cnt / 2]
    };

    let targets = [1.5_f64, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0];
    let mut mfe_rows = Vec::with_capacity(targets.len());
    let mut best_r = 2.0;
    let mut best_exp = f64::NEG_INFINITY;

    for &target_r in &targets {
        let hit_count = valid_mfe_rs
            .iter()
            .filter(|&&mfe| mfe + 1e-9 >= target_r)
            .count();
        let hit_prob = if valid_cnt == 0 {
            0.0
        } else {
            hit_count as f64 / valid_cnt as f64
        };
        let expected_net_r = if valid_cnt == 0 {
            0.0
        } else {
            hit_prob * target_r - (1.0 - hit_prob) * 1.0
        };
        if valid_cnt > 0 && expected_net_r > best_exp {
            best_exp = expected_net_r;
            best_r = target_r;
        }
        mfe_rows.push(MfeTargetRowDto {
            target_r,
            hit_count,
            hit_rate_pct: hit_prob * 100.0,
            expected_net_r,
        });
    }

    NukidaQuarantineStatsReport {
        valid_trade_count: valid_cnt,
        valid_win_count: valid_wins,
        valid_loss_count: valid_losses,
        valid_win_rate_pct: if valid_cnt > 0 {
            (valid_wins as f64 / valid_cnt as f64) * 100.0
        } else {
            0.0
        },
        valid_net_pnl: valid_pnl,
        valid_profit_factor: (valid_gross_loss_abs > 1e-9)
            .then(|| valid_gross_win / valid_gross_loss_abs),
        valid_expectancy_r: (valid_cnt > 0).then(|| valid_r_sum / valid_cnt as f64),
        optimal_fixed_r: best_r,
        expected_r_at_optimal: if best_exp.is_finite() { best_exp } else { 0.0 },
        median_valid_mfe_r,
        high_confluence_win_rate_pct: (hi_conf_cnt > 0)
            .then(|| (hi_conf_wins as f64 / hi_conf_cnt as f64) * 100.0),
        mfe_distribution_rows: mfe_rows,
        quarantined_trade_count: q_cnt,
        quarantined_win_count: q_wins,
        quarantined_loss_count: q_losses,
        quarantined_win_rate_pct: if q_cnt > 0 {
            (q_wins as f64 / q_cnt as f64) * 100.0
        } else {
            0.0
        },
        quarantined_net_pnl: q_pnl,
        quarantined_expectancy_r: (q_cnt > 0).then(|| q_r_sum / q_cnt as f64),
        discipline_leak_cost_abs: leak_abs,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pa_04_nukida_quarantine_stats_separation() {
        // Mandatory Invariant #10 (`TEST-PA-04-NUKIDA-QUARANTINE-STATS-SEPARATION`):
        // 1. Valid trades compute true method Win Rate, Expectancy, Profit Factor, and Optimal Fixed R
        //    with `mfe_max_r_before_sl` strictly capped at `10.0R`.
        let valid_only = vec![
            NukidaFactorAuditRecord {
                trade_id: 1,
                ticker: "HOSE:FPT".to_owned(),
                entry_trigger: NukidaEntryTriggerKind::MarketClose,
                internal_factors_mask: 0b0011_1111,
                external_factors_mask: 0b0000_1111,
                mfe_max_r_before_sl: 3.4,
                realized_r: 2.5,
                net_pnl: 5_000_000.0,
                is_rule_violation_quarantined: false,
                violation_reason: String::new(),
                updated_at_ms: 1,
            },
            NukidaFactorAuditRecord {
                trade_id: 2,
                ticker: "HOSE:FPT".to_owned(),
                entry_trigger: NukidaEntryTriggerKind::LimitRetest,
                internal_factors_mask: 0b0111_1111,
                external_factors_mask: 0b0001_1111,
                mfe_max_r_before_sl: 25.0, // Extreme outlier -> MUST cap at 10.0R!
                realized_r: 3.0,
                net_pnl: 6_000_000.0,
                is_rule_violation_quarantined: false,
                violation_reason: String::new(),
                updated_at_ms: 2,
            },
            NukidaFactorAuditRecord {
                trade_id: 3,
                ticker: "HOSE:FPT".to_owned(),
                entry_trigger: NukidaEntryTriggerKind::MarketClose,
                internal_factors_mask: 0b0000_0111,
                external_factors_mask: 0b0000_0011,
                mfe_max_r_before_sl: 0.6,
                realized_r: -1.0,
                net_pnl: -2_000_000.0,
                is_rule_violation_quarantined: false,
                violation_reason: String::new(),
                updated_at_ms: 3,
            },
        ];

        let baseline = compute_nukida_quarantined_journal_stats(&valid_only);
        assert_eq!(baseline.valid_trade_count, 3);
        assert_eq!(baseline.quarantined_trade_count, 0);
        assert!((baseline.valid_win_rate_pct - (200.0 / 3.0)).abs() < 1e-9);
        assert!((baseline.valid_expectancy_r.unwrap() - 1.5).abs() < 1e-9);
        assert!((baseline.valid_profit_factor.unwrap() - 5.5).abs() < 1e-9);

        // 2. Injecting multiple quarantined `"Vào sai quy tắc"` trades (both catastrophic FOMO losses
        //    and lucky counter-trend gambles!) MUST NOT alter ANY valid method statistic by even 1e-12!
        let mut with_quarantined = valid_only.clone();
        with_quarantined.push(NukidaFactorAuditRecord {
            trade_id: 4,
            ticker: "HOSE:FPT".to_owned(),
            entry_trigger: NukidaEntryTriggerKind::Early,
            internal_factors_mask: 0,
            external_factors_mask: 0,
            mfe_max_r_before_sl: 0.1,
            realized_r: -3.5,
            net_pnl: -18_000_000.0,
            is_rule_violation_quarantined: true,
            violation_reason: "Vào sai quy tắc: FOMO đuổi trần không có nền 123BO".to_owned(),
            updated_at_ms: 4,
        });
        with_quarantined.push(NukidaFactorAuditRecord {
            trade_id: 5,
            ticker: "HOSE:FPT".to_owned(),
            entry_trigger: NukidaEntryTriggerKind::Early,
            internal_factors_mask: 1,
            external_factors_mask: 0,
            mfe_max_r_before_sl: 8.0,
            realized_r: 4.0,
            net_pnl: 9_000_000.0,
            is_rule_violation_quarantined: true,
            violation_reason: "Vào sai quy tắc: Bắt dao rơi không đặt SL".to_owned(),
            updated_at_ms: 5,
        });

        let mixed = compute_nukida_quarantined_journal_stats(&with_quarantined);
        assert_eq!(mixed.valid_trade_count, baseline.valid_trade_count);
        assert!((mixed.valid_win_rate_pct - baseline.valid_win_rate_pct).abs() < 1e-12);
        assert!((mixed.valid_net_pnl - baseline.valid_net_pnl).abs() < 1e-12);
        assert!(
            (mixed.valid_expectancy_r.unwrap() - baseline.valid_expectancy_r.unwrap()).abs()
                < 1e-12
        );
        assert!(
            (mixed.valid_profit_factor.unwrap() - baseline.valid_profit_factor.unwrap()).abs()
                < 1e-12
        );
        assert!((mixed.optimal_fixed_r - baseline.optimal_fixed_r).abs() < 1e-12);
        assert_eq!(mixed.mfe_distribution_rows, baseline.mfe_distribution_rows);

        // Quarantined pool tracks the discipline leaks accurately in its own isolated ledger:
        assert_eq!(mixed.quarantined_trade_count, 2);
        assert_eq!(mixed.quarantined_win_count, 1);
        assert_eq!(mixed.quarantined_loss_count, 1);
        assert!((mixed.quarantined_net_pnl - (-9_000_000.0)).abs() < 1e-9);
        assert!((mixed.discipline_leak_cost_abs - 18_000_000.0).abs() < 1e-9);
    }
}
