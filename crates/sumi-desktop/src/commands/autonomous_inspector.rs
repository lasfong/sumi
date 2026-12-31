use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use tauri::State;

use sumi_core::backtest::{
    AblationLadderReport, ArmedNextSessionOrder, AutonomousCampaignRecord, AutonomousSimConfig,
    AutonomousSimReport, HistoricalCycleScore, MultiCycleWalkForwardReport,
};
use sumi_core::data::{civil_from_days, format_utc_date};
use sumi_data::{Adjustment, BarQueryMode, Interval, SeriesKey, SqliteMarketStore, SymbolKey};

use crate::error::{DesktopError, DesktopResult};
use crate::state::AppState;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutonomousProfileOptionDto {
    pub profile_id: String,
    pub label_vi: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutonomousCurvePointDto {
    pub timestamp_ms: i64,
    pub date: String,
    pub cycle_code: String,
    pub sumi_nav_vnd: f64,
    pub vnindex_nav_vnd: f64,
    pub drawdown_pct: f64,
    pub invested_pct: f64,
    pub active_positions: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutonomousSlRatchetPointDto {
    pub timestamp_ms: i64,
    pub date: String,
    pub adj_stop_loss: f64,
    pub raw_stop_loss_vnd: f64,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutonomousJournalRowDto {
    pub seq: usize,
    pub campaign_id: usize,
    pub date: String,
    pub timestamp_ms: i64,
    pub signal_bar_ts_ms: Option<i64>,
    pub cycle_code: String,
    pub action_kind: String,
    pub ticker: String,
    pub playbook: String,
    pub pit_money_tier: String,
    pub nine_ball_ceiling: String,
    pub leading_ball: String,
    pub tranche_label: String,
    pub nominal_shares: f64,
    pub raw_exec_price_vnd: f64,
    pub adj_exec_price: f64,
    pub raw_avg_entry_vnd: f64,
    pub adj_avg_entry: f64,
    pub raw_stop_loss_vnd: f64,
    pub adj_stop_loss: f64,
    pub raw_target_price_vnd: f64,
    pub adj_target_price: f64,
    pub adj_sma50_at_bar: Option<f64>,
    pub gross_value_vnd: f64,
    pub fee_and_tax_vnd: f64,
    pub realized_pnl_vnd: Option<f64>,
    pub realized_return_pct: Option<f64>,
    pub cash_after_vnd: f64,
    pub nav_after_vnd: f64,
    pub active_positions_after: usize,
    pub rationale_vi: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutonomousCampaignDto {
    pub campaign_id: usize,
    pub trade_id: Option<u64>,
    pub ticker: String,
    pub cycle_code: String,
    pub playbook: String,
    pub pit_money_tier: String,
    pub nine_ball_ceiling_at_entry: String,
    pub leading_ball_at_entry: String,
    pub entry_date: String,
    pub entry_timestamp_ms: i64,
    pub exit_date: Option<String>,
    pub exit_timestamp_ms: Option<i64>,
    pub is_open: bool,
    pub bars_held: usize,
    pub max_tranche_reached: u8,
    pub scaled_out_partial: bool,
    pub floor_lock_delays: usize,
    pub adj_initial_entry: f64,
    pub raw_initial_entry_vnd: f64,
    pub adj_avg_entry: f64,
    pub raw_avg_entry_vnd: f64,
    pub adj_initial_sl: f64,
    pub raw_initial_sl_vnd: f64,
    pub adj_target_price: f64,
    pub raw_target_price_vnd: f64,
    pub adj_exit_or_mark_price: f64,
    pub raw_exit_or_mark_price_vnd: f64,
    pub highest_adj_since_entry: f64,
    pub campaign_cost_vnd: f64,
    pub net_pnl_vnd: f64,
    pub return_pct: f64,
    pub r_multiple: Option<f64>,
    pub exit_reason_label: String,
    pub entry_rationale_vi: String,
    pub exit_rationale_vi: Option<String>,
    pub journal_seqs: Vec<usize>,
    pub sl_ratchet_points: Vec<AutonomousSlRatchetPointDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutonomousArmedOrderDto {
    pub priority_rank: usize,
    pub action_kind: String,
    pub side: String,
    pub campaign_id: Option<usize>,
    pub signal_date: String,
    pub signal_timestamp_ms: i64,
    pub ticker: String,
    pub exchange: String,
    pub playbook: String,
    pub pit_money_tier: String,
    pub nine_ball_ceiling: String,
    pub leading_ball: String,
    pub tranche_label: String,
    pub nominal_shares: f64,
    pub settled_shares_t1: f64,
    pub total_held_shares: f64,
    pub raw_order_price_vnd: f64,
    pub raw_max_ato_chase_vnd: Option<f64>,
    pub max_gap_chase_pct: f64,
    pub raw_avg_entry_vnd: Option<f64>,
    pub raw_stop_loss_vnd: f64,
    pub raw_target_price_vnd: f64,
    pub adj_order_price: f64,
    pub adj_stop_loss: f64,
    pub adj_target_price: f64,
    pub estimated_gross_vnd: f64,
    pub estimated_fee_tax_vnd: f64,
    pub risk_pct: f64,
    pub net_rr_ratio: f64,
    pub current_return_pct: Option<f64>,
    pub current_r_multiple: Option<f64>,
    pub latest_sl_ratchet_label: Option<String>,
    pub pit_quarter_label: Option<String>,
    pub pit_roe_pct: Option<f64>,
    pub pit_eps_yoy_pct: Option<f64>,
    pub pit_dilution_pct: Option<f64>,
    #[serde(default)]
    pub rs20_vs_vnindex_pct: Option<f64>,
    pub rationale_vi: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutonomousInspectorBundleDto {
    pub profile_id: String,
    pub profile_label_vi: String,
    pub available_profiles: Vec<AutonomousProfileOptionDto>,
    pub start_date: String,
    pub end_date: String,
    pub vnindex_latest_date: Option<String>,
    pub is_live_auto_refreshed: bool,
    #[serde(default)]
    pub is_revalidating_live: bool,
    #[serde(default)]
    pub latest_store_vnindex_date: Option<String>,
    pub total_sessions: usize,
    pub initial_cash_vnd: f64,
    pub final_nav_vnd: f64,
    pub final_cash_vnd: f64,
    pub final_receivable_cash_vnd: f64,
    pub available_cash_t1_vnd: f64,
    pub latest_nine_ball_ceiling: String,
    pub latest_leading_ball: String,
    pub latest_bbs20_pct: f64,
    #[serde(default)]
    pub latest_bbs50_pct: f64,
    #[serde(default)]
    pub latest_median_rs20_pct: f64,
    #[serde(default)]
    pub latest_index_breadth_divergence: bool,
    #[serde(default)]
    pub latest_guard_change_alert: bool,
    #[serde(default)]
    pub latest_dt3_overheat: bool,
    #[serde(default)]
    pub qmv_real_enabled: bool,
    #[serde(default)]
    pub qmv_real_symbol_count: usize,
    pub total_return_pct: f64,
    pub cagr_pct: f64,
    pub max_drawdown_pct: f64,
    pub sharpe_ratio: f64,
    pub sortino_ratio: f64,
    pub calmar_ratio: f64,
    pub vnindex_total_return_pct: f64,
    pub vnindex_cagr_pct: f64,
    pub vnindex_max_drawdown_pct: f64,
    pub total_closed_trades: usize,
    pub win_rate_pct: f64,
    pub profit_factor: f64,
    pub expectancy_r: f64,
    pub total_fees_and_taxes_vnd: f64,
    pub total_tranche_2_adds: usize,
    pub total_tranche_3_adds: usize,
    pub total_rescue_half_cuts: usize,
    pub total_floor_lock_delays: usize,
    pub avg_concurrent_positions: f64,
    pub max_concurrent_positions_reached: usize,
    pub playbook_trade_counts: HashMap<String, usize>,
    pub cycle_scores: Vec<HistoricalCycleScore>,
    pub equity_curve: Vec<AutonomousCurvePointDto>,
    pub journal: Vec<AutonomousJournalRowDto>,
    pub campaigns: Vec<AutonomousCampaignDto>,
    pub armed_next_session_orders: Vec<AutonomousArmedOrderDto>,
    #[serde(default)]
    pub tactical_phase: Option<sumi_core::scanner::MarketTacticalPhaseSnapshotV1>,
    pub wfo_report: Option<MultiCycleWalkForwardReport>,
    pub ablation_ladder: Option<AblationLadderReport>,
}

#[inline]
fn to_ms(ts_sec_or_ms: i64) -> i64 {
    if ts_sec_or_ms > 100_000_000_000 {
        ts_sec_or_ms
    } else {
        ts_sec_or_ms.saturating_mul(1_000)
    }
}

fn cycle_code_for_sec(ts_sec: i64) -> &'static str {
    let (y, _, _) = civil_from_days(ts_sec.div_euclid(86_400));
    if y <= 2012 {
        "C1_2010_2012"
    } else if y <= 2015 {
        "C2_2013_2015"
    } else if y <= 2019 {
        "C3_2016_2019"
    } else if y <= 2022 {
        "C4_2020_2022"
    } else {
        "C5_2023_2026"
    }
}

fn discover_evidence_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut push = |p: PathBuf| {
        if !dirs.contains(&p) {
            dirs.push(p);
        }
    };

    if let Ok(explicit) = std::env::var("SUMI_EVIDENCE_DIR")
        && !explicit.trim().is_empty()
    {
        push(PathBuf::from(explicit.trim()));
    }

    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        push(exe_dir.join("evidence_vn_2010_2026"));
        push(exe_dir.join("seed").join("evidence_vn_2010_2026"));
        if let Some(contents_dir) = exe_dir.parent() {
            push(contents_dir.join("Resources").join("evidence_vn_2010_2026"));
        }
    }

    if let Ok(cwd) = std::env::current_dir() {
        let mut cur: Option<&Path> = Some(cwd.as_path());
        for _ in 0..5 {
            let Some(p) = cur else { break };
            push(p.join("docs/qa/evidence_vn_2010_2026"));
            cur = p.parent();
        }
    }

    if let Some(ws_root) = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
    {
        push(ws_root.join("docs/qa/evidence_vn_2010_2026"));
    }

    dirs
}

fn read_json_from_dirs<T: serde::de::DeserializeOwned>(
    dirs: &[PathBuf],
    filename: &str,
) -> Option<T> {
    for dir in dirs {
        let p = dir.join(filename);
        if p.is_file()
            && let Ok(bytes) = std::fs::read(&p)
            && let Ok(parsed) = serde_json::from_slice::<T>(&bytes)
        {
            return Some(parsed);
        }
    }
    None
}

fn available_profile_options() -> Vec<AutonomousProfileOptionDto> {
    vec![
        AutonomousProfileOptionDto {
            profile_id: "winning_unified".to_owned(),
            label_vi: "Chiến thắng WFO v3.3 (CAND_Q · U6 PIT BCTC + U7 Phòng Thủ Kéo Trụ)"
                .to_owned(),
        },
        AutonomousProfileOptionDto {
            profile_id: "u5_price_vol".to_owned(),
            label_vi: "Thuần Giá–Khối Lượng U5 (CAND_A · Trước U6 PIT BCTC)".to_owned(),
        },
        AutonomousProfileOptionDto {
            profile_id: "cand_c_v321".to_owned(),
            label_vi: "Mốc đối chứng CAND_C v3.2.1+ (Max 10 CP · Chốt 50%)".to_owned(),
        },
        AutonomousProfileOptionDto {
            profile_id: "baseline_v321".to_owned(),
            label_vi: "Baseline v3.2.1 gốc (Trước tinh chỉnh 7 xung đột)".to_owned(),
        },
    ]
}

/// Converts a core [`AutonomousSimReport`] into the UI-ready [`AutonomousInspectorBundleDto`],
/// aligning `VNINDEX` 1B VND buy-and-hold equity curve and synthesizing dual `ADJ/RAW` campaign
/// coordinates seamlessly even when reading legacy JSON files that predate `campaigns`.
pub fn build_inspector_bundle_from_report(
    profile_id: &str,
    profile_label_vi: &str,
    rep: AutonomousSimReport,
    market_store: &SqliteMarketStore,
    wfo_report: Option<MultiCycleWalkForwardReport>,
    ablation_ladder: Option<AblationLadderReport>,
) -> AutonomousInspectorBundleDto {
    build_inspector_bundle_from_report_opts(
        profile_id,
        profile_label_vi,
        rep,
        market_store,
        wfo_report,
        ablation_ladder,
        false,
    )
}

fn build_inspector_bundle_from_report_opts(
    profile_id: &str,
    profile_label_vi: &str,
    rep: AutonomousSimReport,
    market_store: &SqliteMarketStore,
    wfo_report: Option<MultiCycleWalkForwardReport>,
    ablation_ladder: Option<AblationLadderReport>,
    skip_live_tactical_scan: bool,
) -> AutonomousInspectorBundleDto {
    // Build `ts_sec -> vnindex_close` lookup for 1,000,000,000 VND benchmark alignment
    let mut vni_close_by_sec: HashMap<i64, f64> = HashMap::new();
    let mut vnindex_latest_date: Option<String> = None;
    if let Ok(vni_key) = SymbolKey::new("HOSE", "VNINDEX")
        && let Ok(page) = market_store.query_bars(
            &SeriesKey::new(&vni_key, Interval::D1, Adjustment::Splits),
            BarQueryMode::Init,
            8_000,
        )
    {
        if let Some(last_b) = page.bars.last() {
            vnindex_latest_date = Some(format_utc_date(last_b.timestamp.div_euclid(1_000)));
        }
        for b in page.bars {
            vni_close_by_sec.insert(b.timestamp.div_euclid(1_000), b.close);
        }
    }

    let first_vni_close = rep
        .equity_curve
        .first()
        .and_then(|pt| vni_close_by_sec.get(&pt.timestamp).copied())
        .filter(|v| *v > 0.0);
    let mut last_vni_nav = rep.initial_cash_vnd;

    let equity_curve: Vec<AutonomousCurvePointDto> = rep
        .equity_curve
        .iter()
        .map(|pt| {
            let ts_sec = if pt.timestamp > 100_000_000_000 {
                pt.timestamp.div_euclid(1_000)
            } else {
                pt.timestamp
            };
            if let (Some(v0), Some(&vc)) = (first_vni_close, vni_close_by_sec.get(&ts_sec))
                && vc > 0.0
            {
                last_vni_nav = rep.initial_cash_vnd * (vc / v0);
            }
            let eq = pt.equity.max(0.0);
            let invested_vnd = (eq - pt.cash).max(0.0);
            let invested_pct = if eq > 1.0 {
                ((invested_vnd / eq) * 100.0).clamp(0.0, 100.0)
            } else {
                0.0
            };
            AutonomousCurvePointDto {
                timestamp_ms: to_ms(pt.timestamp),
                date: format_utc_date(ts_sec),
                cycle_code: cycle_code_for_sec(ts_sec).to_owned(),
                sumi_nav_vnd: eq,
                vnindex_nav_vnd: last_vni_nav,
                drawdown_pct: pt.underwater_pct,
                invested_pct,
                active_positions: pt.position_qty.round().max(0.0) as usize,
            }
        })
        .collect();

    // Synthesize `campaigns` and dual coordinates if reading an older JSON without `rep.campaigns`
    let mut journal_rows: Vec<AutonomousJournalRowDto> = Vec::with_capacity(rep.journal.len());
    let mut campaign_dtos: Vec<AutonomousCampaignDto> = Vec::new();

    if !rep.campaigns.is_empty() {
        for j in &rep.journal {
            let raw_exec = j.raw_exec_price_vnd.max(1.0);
            let adj_exec = j.adj_exec_price.unwrap_or(raw_exec);
            let adj_avg = j.adj_avg_entry.unwrap_or(adj_exec);
            let raw_avg = j.raw_avg_entry_vnd.unwrap_or(raw_exec);
            let adj_sl = j.adj_stop_loss.unwrap_or(adj_avg * 0.93);
            let raw_sl = j.raw_stop_loss_vnd.unwrap_or(raw_avg * 0.93);
            let adj_tp = j.adj_target_price.unwrap_or(adj_avg * 1.18);
            let raw_tp = j.raw_target_price_vnd.unwrap_or(raw_avg * 1.18);
            journal_rows.push(AutonomousJournalRowDto {
                seq: j.seq,
                campaign_id: j.campaign_id,
                date: j.date.clone(),
                timestamp_ms: to_ms(j.timestamp),
                signal_bar_ts_ms: j.signal_bar_ts.map(to_ms),
                cycle_code: j.cycle_code.clone(),
                action_kind: j.action_kind.clone(),
                ticker: j.ticker.clone(),
                playbook: j.playbook.clone(),
                pit_money_tier: j.pit_money_tier.clone(),
                nine_ball_ceiling: j.nine_ball_ceiling.clone(),
                leading_ball: j.leading_ball.clone(),
                tranche_label: j.tranche_label.clone(),
                nominal_shares: j.nominal_shares,
                raw_exec_price_vnd: raw_exec,
                adj_exec_price: adj_exec,
                raw_avg_entry_vnd: raw_avg,
                adj_avg_entry: adj_avg,
                raw_stop_loss_vnd: raw_sl,
                adj_stop_loss: adj_sl,
                raw_target_price_vnd: raw_tp,
                adj_target_price: adj_tp,
                adj_sma50_at_bar: j.adj_sma50_at_bar,
                gross_value_vnd: j.gross_value_vnd,
                fee_and_tax_vnd: j.fee_and_tax_vnd,
                realized_pnl_vnd: j.realized_pnl_vnd,
                realized_return_pct: j.realized_return_pct,
                cash_after_vnd: j.cash_after_vnd,
                nav_after_vnd: j.nav_after_vnd,
                active_positions_after: j.active_positions_after,
                rationale_vi: j.rationale_vi.clone(),
            });
        }
        campaign_dtos = rep
            .campaigns
            .into_iter()
            .map(convert_campaign_record)
            .collect();
    } else {
        // Legacy JSON fallback: group sequential journal rows per ticker into campaigns,
        // interpolating true `adj_close / raw_close` split factors from `market_store`!
        let mut adj_ratio_cache: HashMap<String, Vec<(i64, f64)>> = HashMap::new();
        let mut lookup_adj_per_raw = |ticker: &str, ts_ms: i64| -> f64 {
            let pairs = adj_ratio_cache
                .entry(ticker.to_owned())
                .or_insert_with(|| load_adj_over_raw_series(market_store, ticker));
            if pairs.is_empty() {
                return 1.0;
            }
            let pos = pairs.partition_point(|(t, _)| *t <= ts_ms);
            if pos == 0 {
                pairs[0].1
            } else if pos >= pairs.len() {
                pairs[pairs.len() - 1].1
            } else {
                let (t_lo, r_lo) = pairs[pos - 1];
                let (t_hi, r_hi) = pairs[pos];
                if (ts_ms - t_lo).abs() <= (t_hi - ts_ms).abs() {
                    r_lo
                } else {
                    r_hi
                }
            }
        };

        let mut open_by_ticker: HashMap<String, AutonomousCampaignDto> = HashMap::new();
        let mut next_cid = 1usize;
        for j in &rep.journal {
            let ts_ms = to_ms(j.timestamp);
            let raw_exec = j.raw_exec_price_vnd.max(1.0);
            let adj_per_raw = lookup_adj_per_raw(&j.ticker, ts_ms);
            let adj_exec = j
                .adj_exec_price
                .unwrap_or((raw_exec * adj_per_raw).max(0.01));
            if j.action_kind == "BUY_LO_1" || !open_by_ticker.contains_key(&j.ticker) {
                let cid = next_cid;
                next_cid += 1;
                let raw_init_sl = j.raw_stop_loss_vnd.unwrap_or(raw_exec * 0.93);
                let adj_init_sl = j.adj_stop_loss.unwrap_or(adj_exec * 0.93);
                let raw_init_tp = j.raw_target_price_vnd.unwrap_or(raw_exec * 1.18);
                let adj_init_tp = j.adj_target_price.unwrap_or(adj_exec * 1.18);
                open_by_ticker.insert(
                    j.ticker.clone(),
                    AutonomousCampaignDto {
                        campaign_id: cid,
                        trade_id: None,
                        ticker: j.ticker.clone(),
                        cycle_code: j.cycle_code.clone(),
                        playbook: j.playbook.clone(),
                        pit_money_tier: j.pit_money_tier.clone(),
                        nine_ball_ceiling_at_entry: j.nine_ball_ceiling.clone(),
                        leading_ball_at_entry: j.leading_ball.clone(),
                        entry_date: j.date.clone(),
                        entry_timestamp_ms: ts_ms,
                        exit_date: None,
                        exit_timestamp_ms: None,
                        is_open: true,
                        bars_held: 0,
                        max_tranche_reached: 1,
                        scaled_out_partial: false,
                        floor_lock_delays: 0,
                        adj_initial_entry: adj_exec,
                        raw_initial_entry_vnd: raw_exec,
                        adj_avg_entry: adj_exec,
                        raw_avg_entry_vnd: raw_exec,
                        adj_initial_sl: adj_init_sl,
                        raw_initial_sl_vnd: raw_init_sl,
                        adj_target_price: adj_init_tp,
                        raw_target_price_vnd: raw_init_tp,
                        adj_exit_or_mark_price: adj_exec,
                        raw_exit_or_mark_price_vnd: raw_exec,
                        highest_adj_since_entry: adj_exec,
                        campaign_cost_vnd: j.gross_value_vnd + j.fee_and_tax_vnd,
                        net_pnl_vnd: 0.0,
                        return_pct: 0.0,
                        r_multiple: None,
                        exit_reason_label: "OPEN_END_OF_PERIOD".to_owned(),
                        entry_rationale_vi: j.rationale_vi.clone(),
                        exit_rationale_vi: None,
                        journal_seqs: vec![j.seq],
                        sl_ratchet_points: vec![AutonomousSlRatchetPointDto {
                            timestamp_ms: ts_ms,
                            date: j.date.clone(),
                            adj_stop_loss: adj_init_sl,
                            raw_stop_loss_vnd: raw_init_sl,
                            label: "SL khởi điểm".to_owned(),
                        }],
                    },
                );
            } else if let Some(camp) = open_by_ticker.get_mut(&j.ticker) {
                camp.journal_seqs.push(j.seq);
                camp.highest_adj_since_entry = camp.highest_adj_since_entry.max(adj_exec);
                if j.action_kind == "ADD_LO_2" {
                    camp.max_tranche_reached = camp.max_tranche_reached.max(2);
                    camp.campaign_cost_vnd += j.gross_value_vnd + j.fee_and_tax_vnd;
                } else if j.action_kind == "ADD_LO_3" {
                    camp.max_tranche_reached = camp.max_tranche_reached.max(3);
                    camp.campaign_cost_vnd += j.gross_value_vnd + j.fee_and_tax_vnd;
                } else if j.action_kind == "PARTIAL_TP_50" {
                    camp.scaled_out_partial = true;
                    camp.net_pnl_vnd += j.realized_pnl_vnd.unwrap_or(0.0);
                } else if j.action_kind == "FLOOR_LOCK_BLOCKED" {
                    camp.floor_lock_delays += 1;
                } else if j.action_kind == "RESCUE_CUT_SETTLED" {
                    camp.net_pnl_vnd += j.realized_pnl_vnd.unwrap_or(0.0);
                }
            }

            let camp_ref = open_by_ticker.get(&j.ticker).unwrap();
            let cid = camp_ref.campaign_id;
            let raw_sl = j.raw_stop_loss_vnd.unwrap_or(camp_ref.raw_initial_sl_vnd);
            let adj_sl = j.adj_stop_loss.unwrap_or(camp_ref.adj_initial_sl);
            let raw_tp = j
                .raw_target_price_vnd
                .unwrap_or(camp_ref.raw_target_price_vnd);
            let adj_tp = j.adj_target_price.unwrap_or(camp_ref.adj_target_price);
            journal_rows.push(AutonomousJournalRowDto {
                seq: j.seq,
                campaign_id: cid,
                date: j.date.clone(),
                timestamp_ms: ts_ms,
                signal_bar_ts_ms: None,
                cycle_code: j.cycle_code.clone(),
                action_kind: j.action_kind.clone(),
                ticker: j.ticker.clone(),
                playbook: j.playbook.clone(),
                pit_money_tier: j.pit_money_tier.clone(),
                nine_ball_ceiling: j.nine_ball_ceiling.clone(),
                leading_ball: j.leading_ball.clone(),
                tranche_label: j.tranche_label.clone(),
                nominal_shares: j.nominal_shares,
                raw_exec_price_vnd: raw_exec,
                adj_exec_price: adj_exec,
                raw_avg_entry_vnd: j.raw_avg_entry_vnd.unwrap_or(camp_ref.raw_avg_entry_vnd),
                adj_avg_entry: j.adj_avg_entry.unwrap_or(camp_ref.adj_avg_entry),
                raw_stop_loss_vnd: raw_sl,
                adj_stop_loss: adj_sl,
                raw_target_price_vnd: raw_tp,
                adj_target_price: adj_tp,
                adj_sma50_at_bar: j.adj_sma50_at_bar,
                gross_value_vnd: j.gross_value_vnd,
                fee_and_tax_vnd: j.fee_and_tax_vnd,
                realized_pnl_vnd: j.realized_pnl_vnd,
                realized_return_pct: j.realized_return_pct,
                cash_after_vnd: j.cash_after_vnd,
                nav_after_vnd: j.nav_after_vnd,
                active_positions_after: j.active_positions_after,
                rationale_vi: j.rationale_vi.clone(),
            });

            if j.action_kind == "EXIT_ALL"
                && let Some(mut closed) = open_by_ticker.remove(&j.ticker)
            {
                closed.is_open = false;
                closed.exit_date = Some(j.date.clone());
                closed.exit_timestamp_ms = Some(ts_ms);
                closed.adj_exit_or_mark_price = adj_exec;
                closed.raw_exit_or_mark_price_vnd = raw_exec;
                closed.net_pnl_vnd += j.realized_pnl_vnd.unwrap_or(0.0);
                closed.return_pct = j.realized_return_pct.unwrap_or(0.0);
                closed.exit_reason_label = "SIGNAL_EXIT".to_owned();
                closed.exit_rationale_vi = Some(j.rationale_vi.clone());
                campaign_dtos.push(closed);
            }
        }
        campaign_dtos.extend(open_by_ticker.into_values());
        campaign_dtos.sort_by_key(|c| c.campaign_id);
    }

    let rep_as_of_opt = (!rep.end_date.trim().is_empty()).then_some(rep.end_date.trim());
    let rep_bar_qmode = rep_as_of_opt
        .and_then(sumi_yumeko_bridge::vn_as_of_end_of_day_ms)
        .map_or(BarQueryMode::Init, |cut_ms| BarQueryMode::Forward {
            before_ms: cut_ms.saturating_add(1),
        });
    let vni_candles_for_tactical: Vec<sumi_core::model::Candle> = SymbolKey::new("HOSE", "VNINDEX")
        .ok()
        .and_then(|vk| {
            market_store
                .query_bars(
                    &SeriesKey::new(&vk, Interval::D1, Adjustment::Splits),
                    rep_bar_qmode,
                    240,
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
    let vni_ret20_opt: Option<f64> = (vni_candles_for_tactical.len() >= 21).then(|| {
        let n = vni_candles_for_tactical.len();
        let c1 = vni_candles_for_tactical[n - 1].close;
        let c0 = vni_candles_for_tactical[n - 21].close.max(1.0e-6);
        ((c1 - c0) / c0) * 100.0
    });

    let armed_dtos: Vec<AutonomousArmedOrderDto> = rep
        .armed_next_session_orders
        .into_iter()
        .map(|o| {
            let mut dto = convert_armed_order(o);
            if let Some(vni_r20) = vni_ret20_opt
                && let Ok(sk) = SymbolKey::parse(&dto.ticker)
                && let Ok(p) = market_store.query_bars(
                    &SeriesKey::new(&sk, Interval::D1, Adjustment::Splits),
                    rep_bar_qmode,
                    25,
                )
                && p.bars.len() >= 21
            {
                let m = p.bars.len();
                let sc1 = p.bars[m - 1].close;
                let sc0 = p.bars[m - 21].close.max(1.0e-6);
                dto.rs20_vs_vnindex_pct = Some(((sc1 - sc0) / sc0) * 100.0 - vni_r20);
            }
            dto
        })
        .collect();
    let tactical_phase = if skip_live_tactical_scan {
        None
    } else {
        sumi_cli::agent_tools::peek_cached_nine_ball_tactical_phase(
            Some(market_store),
            rep_as_of_opt,
        )
    }
    .or_else(|| {
        let gearbox = sumi_core::indicators::compute_causal_market_slot_gearbox(
            (!vni_candles_for_tactical.is_empty()).then_some(vni_candles_for_tactical.as_slice()),
            Some(rep.latest_bbs50_pct),
        );
        let dt1_est = match rep.latest_nine_ball_ceiling.as_str() {
            "3/3" => 66.0,
            "2/3" => 52.0,
            "1/3" => 40.0,
            _ => 25.0,
        };
        let sent = if rep.latest_bbs20_pct <= 22.0 {
            sumi_core::scanner::MarketSentimentState::ExtremePanicWashout
        } else if rep.latest_bbs50_pct >= 62.0 {
            sumi_core::scanner::MarketSentimentState::BroadExpansion
        } else if rep.latest_bbs50_pct >= 45.0 {
            sumi_core::scanner::MarketSentimentState::HealthyAccumulation
        } else {
            sumi_core::scanner::MarketSentimentState::BearishContraction
        };
        Some(
            sumi_core::scanner::classify_market_tactical_phase_from_inputs(
                sumi_core::scanner::TacticalMacroInputs {
                    gearbox,
                    bbs20_pct: rep.latest_bbs20_pct,
                    bbs50_pct: rep.latest_bbs50_pct,
                    bbs200_pct: rep.latest_bbs50_pct,
                    bbs20_slope_5d: 0.0,
                    dt1_inflow_pct: dt1_est,
                    sentiment: sent,
                    index_breadth_divergence: rep.latest_index_breadth_divergence,
                    guard_change_red_alert: rep.latest_guard_change_alert,
                    post_distribution_bull_trap: false,
                },
            ),
        )
    });
    let avail_t1 = if rep.available_cash_t1_vnd > 0.0 || rep.final_cash_vnd <= 0.0 {
        rep.available_cash_t1_vnd
    } else {
        rep.final_cash_vnd
    };

    let mut bundle = AutonomousInspectorBundleDto {
        profile_id: profile_id.to_owned(),
        profile_label_vi: profile_label_vi.to_owned(),
        available_profiles: available_profile_options(),
        start_date: rep.start_date,
        end_date: rep.end_date,
        vnindex_latest_date: vnindex_latest_date.clone(),
        is_live_auto_refreshed: false,
        is_revalidating_live: false,
        latest_store_vnindex_date: vnindex_latest_date,
        total_sessions: rep.total_sessions,
        initial_cash_vnd: rep.initial_cash_vnd,
        final_nav_vnd: rep.final_nav_vnd,
        final_cash_vnd: rep.final_cash_vnd,
        final_receivable_cash_vnd: rep.final_receivable_cash_vnd,
        available_cash_t1_vnd: avail_t1,
        latest_nine_ball_ceiling: rep.latest_nine_ball_ceiling,
        latest_leading_ball: rep.latest_leading_ball,
        latest_bbs20_pct: rep.latest_bbs20_pct,
        latest_bbs50_pct: rep.latest_bbs50_pct,
        latest_median_rs20_pct: rep.latest_median_rs20_pct,
        latest_index_breadth_divergence: rep.latest_index_breadth_divergence,
        latest_guard_change_alert: rep.latest_guard_change_alert,
        latest_dt3_overheat: rep.latest_dt3_overheat,
        qmv_real_enabled: rep.qmv_real_enabled,
        qmv_real_symbol_count: rep.qmv_real_symbol_count,
        total_return_pct: rep.total_return_pct,
        cagr_pct: rep.cagr_pct,
        max_drawdown_pct: rep.max_drawdown_pct,
        sharpe_ratio: rep.sharpe_ratio,
        sortino_ratio: rep.sortino_ratio,
        calmar_ratio: rep.calmar_ratio,
        vnindex_total_return_pct: rep.vnindex_total_return_pct,
        vnindex_cagr_pct: rep.vnindex_cagr_pct,
        vnindex_max_drawdown_pct: rep.vnindex_max_drawdown_pct,
        total_closed_trades: rep.total_closed_trades,
        win_rate_pct: rep.win_rate_pct,
        profit_factor: rep.profit_factor,
        expectancy_r: rep.expectancy_r,
        total_fees_and_taxes_vnd: rep.total_fees_and_taxes_vnd,
        total_tranche_2_adds: rep.total_tranche_2_adds,
        total_tranche_3_adds: rep.total_tranche_3_adds,
        total_rescue_half_cuts: rep.total_rescue_half_cuts,
        total_floor_lock_delays: rep.total_floor_lock_delays,
        avg_concurrent_positions: rep.avg_concurrent_positions,
        max_concurrent_positions_reached: rep.max_concurrent_positions_reached,
        playbook_trade_counts: rep.playbook_trade_counts,
        cycle_scores: rep.cycle_scores,
        equity_curve,
        journal: journal_rows,
        campaigns: campaign_dtos,
        armed_next_session_orders: armed_dtos,
        tactical_phase,
        wfo_report,
        ablation_ladder,
    };
    shrink_inspector_bundle_dto(&mut bundle);
    bundle
}

fn shrink_inspector_bundle_dto(bundle: &mut AutonomousInspectorBundleDto) {
    bundle.available_profiles.shrink_to_fit();
    bundle.playbook_trade_counts.shrink_to_fit();
    bundle.cycle_scores.shrink_to_fit();
    bundle.equity_curve.shrink_to_fit();
    bundle.journal.shrink_to_fit();
    for c in &mut bundle.campaigns {
        c.journal_seqs.shrink_to_fit();
        c.sl_ratchet_points.shrink_to_fit();
    }
    bundle.campaigns.shrink_to_fit();
    bundle.armed_next_session_orders.shrink_to_fit();
}

fn load_adj_over_raw_series(market_store: &SqliteMarketStore, ticker: &str) -> Vec<(i64, f64)> {
    let Ok(sym) = SymbolKey::parse(ticker) else {
        return Vec::new();
    };
    let Ok(adj_page) = market_store.query_bars(
        &SeriesKey::new(&sym, Interval::D1, Adjustment::Splits),
        BarQueryMode::Init,
        8_000,
    ) else {
        return Vec::new();
    };
    let Ok(raw_page) = market_store.query_bars(
        &SeriesKey::new(&sym, Interval::D1, Adjustment::Unadjusted),
        BarQueryMode::Init,
        8_000,
    ) else {
        return Vec::new();
    };
    if adj_page.bars.is_empty() || raw_page.bars.is_empty() {
        return Vec::new();
    }
    let raw_by_day: HashMap<i64, f64> = raw_page
        .bars
        .into_iter()
        .filter(|b| b.close > 0.0)
        .map(|b| (b.timestamp.div_euclid(86_400_000), b.close))
        .collect();
    let mut out = Vec::with_capacity(adj_page.bars.len());
    for ab in adj_page.bars {
        if ab.close <= 0.0 {
            continue;
        }
        let day_key = ab.timestamp.div_euclid(86_400_000);
        if let Some(&rc) = raw_by_day.get(&day_key)
            && rc > 0.0
        {
            out.push((ab.timestamp, ab.close / rc));
        }
    }
    out.sort_by_key(|(t, _)| *t);
    out
}

fn normalize_live_profile_id(raw_mode: &str) -> &'static str {
    match raw_mode.trim() {
        "legacy" | "baseline_v321" => "baseline_v321",
        "cand_c_v321" => "cand_c_v321",
        "u5_price_vol" => "u5_price_vol",
        _ => "winning_unified",
    }
}

fn convert_campaign_record(c: AutonomousCampaignRecord) -> AutonomousCampaignDto {
    AutonomousCampaignDto {
        campaign_id: c.campaign_id,
        trade_id: c.trade_id,
        ticker: c.ticker,
        cycle_code: c.cycle_code,
        playbook: c.playbook,
        pit_money_tier: c.pit_money_tier,
        nine_ball_ceiling_at_entry: c.nine_ball_ceiling_at_entry,
        leading_ball_at_entry: c.leading_ball_at_entry,
        entry_date: c.entry_date,
        entry_timestamp_ms: to_ms(c.entry_timestamp),
        exit_date: c.exit_date,
        exit_timestamp_ms: c.exit_timestamp.map(to_ms),
        is_open: c.is_open,
        bars_held: c.bars_held,
        max_tranche_reached: c.max_tranche_reached,
        scaled_out_partial: c.scaled_out_partial,
        floor_lock_delays: c.floor_lock_delays,
        adj_initial_entry: c.adj_initial_entry,
        raw_initial_entry_vnd: c.raw_initial_entry_vnd,
        adj_avg_entry: c.adj_avg_entry,
        raw_avg_entry_vnd: c.raw_avg_entry_vnd,
        adj_initial_sl: c.adj_initial_sl,
        raw_initial_sl_vnd: c.raw_initial_sl_vnd,
        adj_target_price: c.adj_target_price,
        raw_target_price_vnd: c.raw_target_price_vnd,
        adj_exit_or_mark_price: c.adj_exit_or_mark_price,
        raw_exit_or_mark_price_vnd: c.raw_exit_or_mark_price_vnd,
        highest_adj_since_entry: c.highest_adj_since_entry,
        campaign_cost_vnd: c.campaign_cost_vnd,
        net_pnl_vnd: c.net_pnl_vnd,
        return_pct: c.return_pct,
        r_multiple: c.r_multiple,
        exit_reason_label: c.exit_reason_label,
        entry_rationale_vi: c.entry_rationale_vi,
        exit_rationale_vi: c.exit_rationale_vi,
        journal_seqs: c.journal_seqs,
        sl_ratchet_points: c
            .sl_ratchet_points
            .into_iter()
            .map(|p| AutonomousSlRatchetPointDto {
                timestamp_ms: to_ms(p.timestamp),
                date: p.date,
                adj_stop_loss: p.adj_stop_loss,
                raw_stop_loss_vnd: p.raw_stop_loss_vnd,
                label: p.label,
            })
            .collect(),
    }
}

fn convert_armed_order(o: ArmedNextSessionOrder) -> AutonomousArmedOrderDto {
    AutonomousArmedOrderDto {
        priority_rank: o.priority_rank,
        action_kind: o.action_kind,
        side: o.side,
        campaign_id: o.campaign_id,
        signal_date: o.signal_date,
        signal_timestamp_ms: to_ms(o.signal_timestamp),
        ticker: o.ticker,
        exchange: o.exchange,
        playbook: o.playbook,
        pit_money_tier: o.pit_money_tier,
        nine_ball_ceiling: o.nine_ball_ceiling,
        leading_ball: o.leading_ball,
        tranche_label: o.tranche_label,
        nominal_shares: o.nominal_shares,
        settled_shares_t1: o.settled_shares_t1,
        total_held_shares: o.total_held_shares,
        raw_order_price_vnd: o.raw_order_price_vnd,
        raw_max_ato_chase_vnd: o.raw_max_ato_chase_vnd,
        max_gap_chase_pct: o.max_gap_chase_pct,
        raw_avg_entry_vnd: o.raw_avg_entry_vnd,
        raw_stop_loss_vnd: o.raw_stop_loss_vnd,
        raw_target_price_vnd: o.raw_target_price_vnd,
        adj_order_price: o.adj_order_price,
        adj_stop_loss: o.adj_stop_loss,
        adj_target_price: o.adj_target_price,
        estimated_gross_vnd: o.estimated_gross_vnd,
        estimated_fee_tax_vnd: o.estimated_fee_tax_vnd,
        risk_pct: o.risk_pct,
        net_rr_ratio: o.net_rr_ratio,
        current_return_pct: o.current_return_pct,
        current_r_multiple: o.current_r_multiple,
        latest_sl_ratchet_label: o.latest_sl_ratchet_label,
        pit_quarter_label: o.pit_quarter_label,
        pit_roe_pct: o.pit_roe_pct,
        pit_eps_yoy_pct: o.pit_eps_yoy_pct,
        pit_dilution_pct: o.pit_dilution_pct,
        rs20_vs_vnindex_pct: None,
        rationale_vi: o.rationale_vi,
    }
}

type LiveInspectorCacheKey = (String, String, String, Option<bool>);
type LiveInspectorCacheMap = HashMap<LiveInspectorCacheKey, AutonomousInspectorBundleDto>;

static LAST_SEEN_INSPECTOR_CACHE_EPOCH: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(1);

fn live_inspector_cache() -> &'static Mutex<LiveInspectorCacheMap> {
    static CACHE: OnceLock<Mutex<LiveInspectorCacheMap>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::with_capacity(1)));
    let cur = crate::state::current_inspector_cache_epoch();
    if LAST_SEEN_INSPECTOR_CACHE_EPOCH.swap(cur, std::sync::atomic::Ordering::SeqCst) != cur
        && let Ok(mut guard) = cache.lock()
    {
        guard.clear();
        guard.shrink_to_fit();
    }
    cache
}

static INSPECTOR_SIM_EXEC_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
static LIVE_INSPECTOR_COMPUTE_GEN: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

fn inspector_sim_exec_lock() -> &'static tokio::sync::Mutex<()> {
    INSPECTOR_SIM_EXEC_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

fn live_inspector_sim_single_flight() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

fn evict_resident_caches_before_inspector_sim(
    clear_screener: Option<&(dyn Fn() + Send + Sync)>,
    market_store: &SqliteMarketStore,
) {
    if let Some(clear_fn) = clear_screener {
        clear_fn();
    }
    sumi_data::clear_global_pit_tier_cache();
    sumi_yumeko_bridge::clear_bridge_runtime_caches();
    crate::commands::yumeko::clear_hydrated_yumeko_lrus();
    crate::commands::companion::clear_companion_ram_caches();
    sumi_cli::agent_tools::clear_live_nine_ball_ram_cache();
    crate::commands::analytics::invalidate_rrg_caches();
    market_store.shrink_sqlite_memory();
    sumi_data::release_unused_allocator_pages();
}

fn in_flight_inspector_jobs() -> &'static Mutex<HashSet<String>> {
    static JOBS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    JOBS.get_or_init(|| Mutex::new(HashSet::new()))
}

/// RAII guard ensuring single-flight SWR background job slot is always released even on panic.
struct InFlightInspectorJobGuard {
    job_key: String,
}

impl Drop for InFlightInspectorJobGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = in_flight_inspector_jobs().lock() {
            guard.remove(&self.job_key);
        }
    }
}

/// Clears the live-computed `AutonomousInspectorBundleDto` cache (invoked automatically after EOD sync).
pub fn invalidate_autonomous_inspector_live_cache() {
    let cur = crate::state::bump_inspector_cache_epoch();
    LAST_SEEN_INSPECTOR_CACHE_EPOCH.store(cur, std::sync::atomic::Ordering::SeqCst);
    if let Ok(mut guard) = live_inspector_cache().lock() {
        guard.clear();
        guard.shrink_to_fit();
    }
}

/// Marks `db_path` as freshly synchronized via `"Đồng Bộ Chốt Phiên 15:05"` so subsequent
/// `load_or_refresh_inspector_bundle` calls recompute `"Tờ Lệnh Sáng T+1"` live from `market_store`
/// even when `HOSE:VNINDEX` date already equalled the bundled JSON's `end_date` (same-day intraday -> 15:05 close).
pub fn mark_eod_sync_completed_for_store(db_path: &Path) {
    crate::state::mark_eod_sync_completed_for_store(db_path);
    invalidate_autonomous_inspector_live_cache();
}

/// Fast `< 0.1ms` D1-only watermark for `HOSE:VNINDEX` `(last_ts, close_bits, vol_bits, bar_count, eod_synced)`.
/// Immune to intraday `1m/5m/15m/1h` `-wal` writes while invalidating immediately on new `1D` bars,
/// same-day `15:05 EOD` close/volume updates, or `mark_eod_sync_completed_for_store`.
fn vnindex_d1_full_watermark(
    market_store: &SqliteMarketStore,
    eod_synced_in_session: bool,
) -> Option<String> {
    if !market_store.path().is_file() {
        return None;
    }
    let vni_key = SymbolKey::new("HOSE", "VNINDEX").ok()?;
    let series = SeriesKey::new(&vni_key, Interval::D1, Adjustment::Splits);
    let bar_count = market_store
        .series_meta(&series)
        .ok()
        .flatten()
        .map_or(0, |m| m.bar_count);
    let page = market_store
        .query_bars(&series, BarQueryMode::Init, 5)
        .ok()?;
    let last_b = page.bars.last()?;
    Some(format!(
        "{}:{:016x}:{:016x}:{bar_count}:{}",
        last_b.timestamp,
        last_b.close.to_bits(),
        last_b.volume.to_bits(),
        u8::from(eod_synced_in_session)
    ))
}

fn latest_vnindex_ymd_in_store(market_store: &SqliteMarketStore) -> Option<String> {
    let vni_key = SymbolKey::new("HOSE", "VNINDEX").ok()?;
    let page = market_store
        .query_bars(
            &SeriesKey::new(&vni_key, Interval::D1, Adjustment::Splits),
            BarQueryMode::Init,
            5,
        )
        .ok()?;
    page.bars
        .last()
        .map(|b| format_utc_date(b.timestamp.div_euclid(1_000)))
}

fn config_for_profile_from_dirs(
    profile_key: &str,
    dirs: &[PathBuf],
    extend_to_live_end: bool,
) -> AutonomousSimConfig {
    #[derive(serde::Deserialize)]
    struct WfoWinningConfigOnly {
        winning_config: AutonomousSimConfig,
    }
    let mut cfg = match profile_key {
        "baseline_v321" => AutonomousSimConfig::v321_baseline(),
        "cand_c_v321" => AutonomousSimConfig::v321_unified_cand_c(),
        "u5_price_vol" => AutonomousSimConfig {
            u6_pit_fundamental_mode: sumi_core::backtest::PitFundamentalFilterMode::Off,
            enable_u7_index_breadth_divergence_defense: false,
            ..AutonomousSimConfig::default()
        },
        _ => {
            let mut c =
                read_json_from_dirs::<WfoWinningConfigOnly>(dirs, "wfo_multi_cycle_report.json")
                    .map(|w| w.winning_config)
                    .unwrap_or_default();
            c.allow_washout_s2_entries = false;
            c
        }
    };
    if extend_to_live_end {
        cfg.end_ymd = cfg.end_ymd.max((2099, 12, 31));
    }
    cfg
}

/// Loads `AutonomousInspectorBundleDto` from `dirs`, automatically recomputing a fresh live report
/// from `market_store` whenever `HOSE:VNINDEX` in `market_store` has a newer bar date than the
/// bundled JSON's `end_date` (or when reading a pre-v3.3 JSON missing `armed_next_session_orders`
/// while holding open end-of-period positions).
pub fn load_or_refresh_inspector_bundle(
    market_store: &SqliteMarketStore,
    profile_key: &str,
    dirs: &[PathBuf],
) -> DesktopResult<AutonomousInspectorBundleDto> {
    load_or_refresh_inspector_bundle_with_options(market_store, profile_key, dirs, None)
}

/// Loads `AutonomousInspectorBundleDto` with optional explicit `use_yumeko_qmv_real` override.
/// When `use_yumeko_qmv_real` is explicitly toggled (`Some(false)` for pure local proxy reproducibility,
/// or `Some(true)` when Yumeko bridge is available), recomputes live if the static JSON's provenance differs.
pub fn load_or_refresh_inspector_bundle_with_options(
    market_store: &SqliteMarketStore,
    profile_key: &str,
    dirs: &[PathBuf],
    use_yumeko_qmv_real: Option<bool>,
) -> DesktopResult<AutonomousInspectorBundleDto> {
    load_or_refresh_inspector_bundle_internal(
        market_store,
        None,
        profile_key,
        dirs,
        use_yumeko_qmv_real,
    )
}

fn canonical_qmv_real_cache_flag(use_yumeko_qmv_real: Option<bool>) -> Option<bool> {
    Some(use_yumeko_qmv_real.unwrap_or_else(|| {
        sumi_yumeko_bridge::YumekoReadOnlyBridge::discover_default().is_available()
    }))
}

fn build_live_inspector_cache_key(
    market_store: &SqliteMarketStore,
    profile_key: &str,
    use_yumeko_qmv_real: Option<bool>,
) -> Option<LiveInspectorCacheKey> {
    if !market_store.path().is_file() {
        return None;
    }
    let db_path_key = market_store.path().display().to_string();
    let eod_synced_in_session = crate::state::is_eod_synced_store_path(&db_path_key);
    let wm = vnindex_d1_full_watermark(market_store, eod_synced_in_session)?;
    let canonical_profile = normalize_live_profile_id(profile_key).to_owned();
    Some((
        db_path_key,
        canonical_profile,
        wm,
        canonical_qmv_real_cache_flag(use_yumeko_qmv_real),
    ))
}

fn lookup_fresh_live_inspector_cache(
    market_store: &SqliteMarketStore,
    profile_key: &str,
    use_yumeko_qmv_real: Option<bool>,
) -> Option<AutonomousInspectorBundleDto> {
    let key = build_live_inspector_cache_key(market_store, profile_key, use_yumeko_qmv_real)?;
    let guard = live_inspector_cache().lock().ok()?;
    guard
        .get(&key)
        .filter(|b| b.is_live_auto_refreshed)
        .cloned()
}

fn load_or_refresh_inspector_bundle_internal(
    market_store: &SqliteMarketStore,
    clear_screener: Option<&(dyn Fn() + Send + Sync)>,
    profile_key: &str,
    dirs: &[PathBuf],
    use_yumeko_qmv_real: Option<bool>,
) -> DesktopResult<AutonomousInspectorBundleDto> {
    let profile_key = normalize_live_profile_id(profile_key);
    let db_path_key = market_store.path().display().to_string();
    let eod_synced_in_session = crate::state::is_eod_synced_store_path(&db_path_key);
    if let Some(cached) =
        lookup_fresh_live_inspector_cache(market_store, profile_key, use_yumeko_qmv_real)
    {
        return Ok(cached);
    }

    let (file_candidates, label_vi): (&[&str], &str) = match profile_key {
        "baseline_v321" => (
            &["baseline_v321_report.json"],
            "Baseline v3.2.1 gốc (Trước tinh chỉnh 7 xung đột)",
        ),
        "cand_c_v321" => (
            &["cand_c_v321_report.json", "winning_unified_report.json"],
            "Mốc đối chứng CAND_C v3.2.1+ (Max 10 CP · Chốt 50%)",
        ),
        "u5_price_vol" => (
            &["cand_a_u5_report.json"],
            "Thuần Giá–Khối Lượng U5 (CAND_A · Trước U6 PIT BCTC)",
        ),
        _ => (
            &["winning_unified_report.json"],
            "Chiến thắng WFO v3.3 (CAND_Q · U6 PIT BCTC + U7 Phòng Thủ Kéo Trụ)",
        ),
    };

    // Skip parsing heavy static report JSON completely when `eod_synced_in_session` already forces
    // a live 16-year simulation (`0` `Malloc Small` pinning before `AutonomousTraderSim`!).
    let mut loaded_rep: Option<AutonomousSimReport> = None;
    if !(eod_synced_in_session && market_store.path().is_file()) {
        for fname in file_candidates {
            if let Some(r) = read_json_from_dirs(dirs, fname) {
                loaded_rep = Some(r);
                break;
            }
        }
    }

    let vni_latest = latest_vnindex_ymd_in_store(market_store);
    let qmv_real_override_mismatch = match (use_yumeko_qmv_real, &loaded_rep) {
        (Some(false), Some(r)) if r.qmv_real_enabled => true,
        (Some(true), Some(r))
            if !r.qmv_real_enabled
                && sumi_yumeko_bridge::YumekoReadOnlyBridge::discover_default().is_available() =>
        {
            true
        }
        _ => false,
    };
    let json_is_stale_or_missing_armed = eod_synced_in_session
        || qmv_real_override_mismatch
        || match (&loaded_rep, &vni_latest) {
            (None, _) => true,
            (Some(r), Some(vni_d)) if vni_d.as_str() > r.end_date.as_str() => true,
            (Some(r), _)
                if r.armed_next_session_orders.is_empty()
                    && r.campaigns.iter().any(|c| c.is_open) =>
            {
                true
            }
            (Some(r), _)
                if !matches!(profile_key, "baseline_v321" | "cand_c_v321")
                    && (r.config.allow_washout_s2_entries
                        || r.campaigns.iter().any(|c| c.is_open && c.playbook == "S2")
                        || r.armed_next_session_orders
                            .iter()
                            .any(|o| o.playbook == "S2")) =>
            {
                true
            }
            _ => false,
        };

    if json_is_stale_or_missing_armed && market_store.path().is_file() {
        let cache_key_opt =
            build_live_inspector_cache_key(market_store, profile_key, use_yumeko_qmv_real);
        if let Some(ref cache_key) = cache_key_opt
            && let Ok(guard) = live_inspector_cache().lock()
            && let Some(cached) = guard.get(cache_key)
        {
            return Ok(cached.clone());
        }

        // Hold `_sim_guard` across cache eviction, `AutonomousTraderSim` execution, DTO extraction,
        // and allocator page release so overlapping `load_cmd` + `run_live_cmd` calls never coexist in RAM (`[P0-08]`).
        let _sim_guard = live_inspector_sim_single_flight()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(ref cache_key) = cache_key_opt
            && let Ok(guard) = live_inspector_cache().lock()
            && let Some(cached) = guard.get(cache_key)
        {
            return Ok(cached.clone());
        }

        // Drop any parsed static report BEFORE evicting caches & building `AutonomousTraderSim`!
        drop(loaded_rep);
        loaded_rep = None;
        let cfg = config_for_profile_from_dirs(profile_key, dirs, true);
        evict_resident_caches_before_inspector_sim(clear_screener, market_store);

        let sim_result = sumi_cli::engine::build_autonomous_trader_sim_from_store_with_options(
            Some(market_store.path()),
            sumi_core::scanner::PitQuarterConfig::default(),
            use_yumeko_qmv_real,
        )
        .map(|sim| sim.run(&cfg));
        market_store.shrink_sqlite_memory();
        sumi_data::release_unused_allocator_pages();

        match sim_result {
            Ok(live_rep) => {
                let wfo_report: Option<MultiCycleWalkForwardReport> =
                    read_json_from_dirs(dirs, "wfo_multi_cycle_report.json");
                let ablation_ladder: Option<AblationLadderReport> =
                    read_json_from_dirs(dirs, "ablation_ladder_report.json");
                let live_lbl = format!("{label_vi} · Tự động cập nhật Live EOD");
                let mut bundle = build_inspector_bundle_from_report(
                    profile_key,
                    &live_lbl,
                    live_rep,
                    market_store,
                    wfo_report,
                    ablation_ladder,
                );
                bundle.is_live_auto_refreshed = true;
                bundle.is_revalidating_live = false;
                bundle.latest_store_vnindex_date = vni_latest;
                shrink_inspector_bundle_dto(&mut bundle);
                if let Some(cache_key) = cache_key_opt
                    && let Ok(mut guard) = live_inspector_cache().lock()
                {
                    // Strictly cap cache to `<= 1` compact report (`[P0-08]`)!
                    guard.clear();
                    guard.shrink_to_fit();
                    guard.insert(cache_key, bundle.clone());
                    LIVE_INSPECTOR_COMPUTE_GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                }
                market_store.shrink_sqlite_memory();
                sumi_data::release_unused_allocator_pages();
                return Ok(bundle);
            }
            Err(err) => {
                market_store.shrink_sqlite_memory();
                sumi_data::release_unused_allocator_pages();
                for fname in file_candidates {
                    if let Some(r) = read_json_from_dirs(dirs, fname) {
                        loaded_rep = Some(r);
                        break;
                    }
                }
                if loaded_rep.is_none() {
                    return Err(DesktopError::Internal(err));
                }
            }
        }
    }

    let rep = loaded_rep.ok_or_else(|| {
        DesktopError::Internal(
            "Không tìm thấy dữ liệu bằng chứng JSON hoặc kho sumi_market.db hợp lệ".to_owned(),
        )
    })?;
    let wfo_report: Option<MultiCycleWalkForwardReport> =
        read_json_from_dirs(dirs, "wfo_multi_cycle_report.json");
    let ablation_ladder: Option<AblationLadderReport> =
        read_json_from_dirs(dirs, "ablation_ladder_report.json");

    Ok(build_inspector_bundle_from_report(
        profile_key,
        label_vi,
        rep,
        market_store,
        wfo_report,
        ablation_ladder,
    ))
}

/// Fast `< 20ms` Stale-While-Revalidate decision helper for `autonomous_inspector_load_cmd`:
/// - Returns `Ok((bundle, false))` when `live_inspector_cache()` already has a fresh hit or when
///   bundled static JSON is already up to date (`<= 2ms`).
/// - Returns `Ok((stale_preview_bundle, true))` with `is_revalidating_live = true` in `< 20ms`
///   whenever static JSON exists on disk while `HOSE:VNINDEX` in `market_store` has advanced
///   (allowing the Tauri command to revalidate single-flight in the background without freezing UI `30s`).
/// - Falls back to synchronous computation only when no static JSON exists on disk at all.
#[cfg(test)]
pub(crate) fn load_inspector_bundle_swr_preview_or_cached(
    market_store: &SqliteMarketStore,
    profile_key: &str,
    dirs: &[PathBuf],
    use_yumeko_qmv_real: Option<bool>,
) -> DesktopResult<(AutonomousInspectorBundleDto, bool)> {
    match load_inspector_bundle_swr_fast_only(market_store, profile_key, dirs, use_yumeko_qmv_real)?
    {
        Some(res) => Ok(res),
        None => {
            let sync_bundle = load_or_refresh_inspector_bundle_with_options(
                market_store,
                profile_key,
                dirs,
                use_yumeko_qmv_real,
            )?;
            Ok((sync_bundle, false))
        }
    }
}

/// Pure `< 20ms` fast path returning `Ok(None)` only when no static JSON exists on disk and a full
/// `AutonomousTraderSim` run is required (so async callers can acquire `INSPECTOR_SIM_EXEC_LOCK`
/// and evict `state.screener_cache` before spawning the sim).
fn load_inspector_bundle_swr_fast_only(
    market_store: &SqliteMarketStore,
    profile_key: &str,
    dirs: &[PathBuf],
    use_yumeko_qmv_real: Option<bool>,
) -> DesktopResult<Option<(AutonomousInspectorBundleDto, bool)>> {
    let profile_key = normalize_live_profile_id(profile_key);
    // Check `live_inspector_cache()` BEFORE parsing any 25 MB static report JSON (`[P0-08]`)!
    if let Some(cached) =
        lookup_fresh_live_inspector_cache(market_store, profile_key, use_yumeko_qmv_real)
    {
        return Ok(Some((cached, false)));
    }

    let wfo_report: Option<MultiCycleWalkForwardReport> =
        read_json_from_dirs(dirs, "wfo_multi_cycle_report.json");
    let ablation_ladder: Option<AblationLadderReport> =
        read_json_from_dirs(dirs, "ablation_ladder_report.json");

    let (file_candidates, label_vi): (&[&str], &str) = match profile_key {
        "baseline_v321" => (
            &["baseline_v321_report.json"],
            "Baseline v3.2.1 gốc (Trước tinh chỉnh 7 xung đột)",
        ),
        "cand_c_v321" => (
            &["cand_c_v321_report.json", "winning_unified_report.json"],
            "Mốc đối chứng CAND_C v3.2.1+ (Max 10 CP · Chốt 50%)",
        ),
        "u5_price_vol" => (
            &["cand_a_u5_report.json"],
            "Thuần Giá–Khối Lượng U5 (CAND_A · Trước U6 PIT BCTC)",
        ),
        _ => (
            &["winning_unified_report.json"],
            "Chiến thắng WFO v3.3 (CAND_Q · U6 PIT BCTC + U7 Phòng Thủ Kéo Trụ)",
        ),
    };

    let mut loaded_rep: Option<AutonomousSimReport> = None;
    for fname in file_candidates {
        if let Some(r) = read_json_from_dirs(dirs, fname) {
            loaded_rep = Some(r);
            break;
        }
    }

    let db_path_key = market_store.path().display().to_string();
    let eod_synced_in_session = crate::state::is_eod_synced_store_path(&db_path_key);
    let vni_latest = latest_vnindex_ymd_in_store(market_store);
    let qmv_real_override_mismatch = match (use_yumeko_qmv_real, &loaded_rep) {
        (Some(false), Some(r)) if r.qmv_real_enabled => true,
        (Some(true), Some(r))
            if !r.qmv_real_enabled
                && sumi_yumeko_bridge::YumekoReadOnlyBridge::discover_default().is_available() =>
        {
            true
        }
        _ => false,
    };
    let json_is_stale_or_missing_armed = eod_synced_in_session
        || qmv_real_override_mismatch
        || match (&loaded_rep, &vni_latest) {
            (None, _) => true,
            (Some(r), Some(vni_d)) if vni_d.as_str() > r.end_date.as_str() => true,
            (Some(r), _)
                if r.armed_next_session_orders.is_empty()
                    && r.campaigns.iter().any(|c| c.is_open) =>
            {
                true
            }
            (Some(r), _)
                if !matches!(profile_key, "baseline_v321" | "cand_c_v321")
                    && (r.config.allow_washout_s2_entries
                        || r.campaigns.iter().any(|c| c.is_open && c.playbook == "S2")
                        || r.armed_next_session_orders
                            .iter()
                            .any(|o| o.playbook == "S2")) =>
            {
                true
            }
            _ => false,
        };

    if json_is_stale_or_missing_armed && market_store.path().is_file() {
        if let Some(cached) =
            lookup_fresh_live_inspector_cache(market_store, profile_key, use_yumeko_qmv_real)
        {
            drop(loaded_rep);
            market_store.shrink_sqlite_memory();
            sumi_data::release_unused_allocator_pages();
            return Ok(Some((cached, false)));
        }

        if let Some(rep) = loaded_rep {
            let mut stale_bundle = build_inspector_bundle_from_report_opts(
                profile_key,
                label_vi,
                rep,
                market_store,
                wfo_report,
                ablation_ladder,
                true,
            );
            stale_bundle.is_revalidating_live = true;
            stale_bundle.latest_store_vnindex_date = vni_latest;
            shrink_inspector_bundle_dto(&mut stale_bundle);
            market_store.shrink_sqlite_memory();
            sumi_data::release_unused_allocator_pages();
            return Ok(Some((stale_bundle, true)));
        }

        market_store.shrink_sqlite_memory();
        sumi_data::release_unused_allocator_pages();
        return Ok(None);
    }

    let rep = loaded_rep.ok_or_else(|| {
        DesktopError::Internal(
            "Không tìm thấy dữ liệu bằng chứng JSON hoặc kho sumi_market.db hợp lệ".to_owned(),
        )
    })?;
    let mut bundle = build_inspector_bundle_from_report(
        profile_key,
        label_vi,
        rep,
        market_store,
        wfo_report,
        ablation_ladder,
    );
    bundle.latest_store_vnindex_date = vni_latest;
    shrink_inspector_bundle_dto(&mut bundle);
    market_store.shrink_sqlite_memory();
    sumi_data::release_unused_allocator_pages();
    Ok(Some((bundle, false)))
}

pub async fn autonomous_inspector_load_with_state(
    state: &AppState,
    profile: Option<String>,
    use_yumeko_qmv_real: Option<bool>,
) -> DesktopResult<AutonomousInspectorBundleDto> {
    let profile_key =
        normalize_live_profile_id(profile.as_deref().unwrap_or("winning_unified")).to_owned();
    // Serialize behind `INSPECTOR_SIM_EXEC_LOCK` before parsing any 25 MB report JSON so overlapping
    // `load_with_state` + `run_live_with_state` calls never coexist in RAM (`[P0-08]`)!
    let _exec_guard = inspector_sim_exec_lock().lock().await;
    state.market_service.ram_cache().clear();
    if let Ok(mut g) = state.analog_bank.write() {
        *g = None;
    }
    let market_store = state.market_store.clone();
    let clear_screener = state.screener_cache_clearer();
    tokio::task::spawn_blocking(move || {
        let dirs = discover_evidence_dirs();
        load_or_refresh_inspector_bundle_internal(
            &market_store,
            Some(clear_screener.as_ref()),
            &profile_key,
            &dirs,
            use_yumeko_qmv_real,
        )
    })
    .await
    .map_err(|e| DesktopError::Internal(format!("Inspector worker join error: {e}")))?
}

#[tauri::command]
pub async fn autonomous_inspector_load_cmd<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: State<'_, AppState>,
    profile: Option<String>,
    use_yumeko_qmv_real: Option<bool>,
) -> DesktopResult<AutonomousInspectorBundleDto> {
    use tauri::{Emitter, Manager};

    let profile_key =
        normalize_live_profile_id(profile.as_deref().unwrap_or("winning_unified")).to_owned();
    let market_store = state.market_store.clone();
    let bg_store = market_store.clone();
    let bg_profile = profile_key.clone();
    let clear_screener = state.screener_cache_clearer();

    // Hold `INSPECTOR_SIM_EXEC_LOCK` across the `< 15ms` fast SWR check so static 25 MB report JSON
    // deserialization never overlaps an in-flight `run_live_cmd` `AutonomousTraderSim` (`[P0-08]`)!
    let fast_exec_guard = inspector_sim_exec_lock().lock().await;
    let (fast_opt, dirs) = tokio::task::spawn_blocking(move || {
        let dirs = discover_evidence_dirs();
        let fast = load_inspector_bundle_swr_fast_only(
            &market_store,
            &profile_key,
            &dirs,
            use_yumeko_qmv_real,
        )?;
        Ok::<_, DesktopError>((fast, dirs))
    })
    .await
    .map_err(|e| DesktopError::Internal(format!("Inspector worker join error: {e}")))??;
    drop(fast_exec_guard);

    let (bundle, needs_bg_revalidate) = match fast_opt {
        Some(pair) => pair,
        None => {
            let _exec_guard = inspector_sim_exec_lock().lock().await;
            state.market_service.ram_cache().clear();
            if let Ok(mut g) = state.analog_bank.write() {
                *g = None;
            }
            let clear_sync = std::sync::Arc::clone(&clear_screener);
            let st_sync = bg_store.clone();
            let pr_sync = bg_profile.clone();
            let dirs_sync = dirs.clone();
            let fresh = tokio::task::spawn_blocking(move || {
                load_or_refresh_inspector_bundle_internal(
                    &st_sync,
                    Some(clear_sync.as_ref()),
                    &pr_sync,
                    &dirs_sync,
                    use_yumeko_qmv_real,
                )
            })
            .await
            .map_err(|e| DesktopError::Internal(format!("Inspector worker join error: {e}")))??;
            (fresh, false)
        }
    };

    if needs_bg_revalidate {
        let job_key = format!(
            "{}::{}::{:?}",
            bg_store.path().display(),
            bg_profile,
            canonical_qmv_real_cache_flag(use_yumeko_qmv_real)
        );
        let acquired = in_flight_inspector_jobs()
            .lock()
            .is_ok_and(|mut g| g.insert(job_key.clone()));
        if acquired {
            tokio::spawn(async move {
                let _job_guard = InFlightInspectorJobGuard { job_key };
                let _exec_guard = inspector_sim_exec_lock().lock().await;
                // If an overlapping `run_live_cmd` (or sibling caller) already populated a fresh
                // bundle for this exact store/profile/watermark while we waited on `INSPECTOR_SIM_EXEC_LOCK`,
                // skip the redundant second 16Y simulation (`[P0-08]`)!
                if let Some(mut cached_bundle) =
                    lookup_fresh_live_inspector_cache(&bg_store, &bg_profile, use_yumeko_qmv_real)
                {
                    cached_bundle.is_revalidating_live = false;
                    let _ = app.emit("sumi://autonomous-inspector-updated", &cached_bundle);
                    return;
                }
                if let Some(st) = app.try_state::<AppState>() {
                    st.market_service.ram_cache().clear();
                    if let Ok(mut g) = st.analog_bank.write() {
                        *g = None;
                    }
                }
                let refreshed = tokio::task::spawn_blocking(move || {
                    load_or_refresh_inspector_bundle_internal(
                        &bg_store,
                        Some(clear_screener.as_ref()),
                        &bg_profile,
                        &dirs,
                        use_yumeko_qmv_real,
                    )
                })
                .await;
                if let Ok(Ok(mut fresh_bundle)) = refreshed {
                    fresh_bundle.is_revalidating_live = false;
                    let _ = app.emit("sumi://autonomous-inspector-updated", &fresh_bundle);
                }
            });
        }
    }

    Ok(bundle)
}

#[tauri::command]
pub async fn autonomous_inspector_run_live_cmd(
    state: State<'_, AppState>,
    dialect: Option<String>,
    use_yumeko_qmv_real: Option<bool>,
) -> DesktopResult<AutonomousInspectorBundleDto> {
    autonomous_inspector_run_live_with_state(&state, dialect, use_yumeko_qmv_real).await
}

pub async fn autonomous_inspector_run_live_with_state(
    state: &AppState,
    dialect: Option<String>,
    use_yumeko_qmv_real: Option<bool>,
) -> DesktopResult<AutonomousInspectorBundleDto> {
    let gen_at_entry = LIVE_INSPECTOR_COMPUTE_GEN.load(std::sync::atomic::Ordering::SeqCst);
    // Process-wide async single-flight guard held until AFTER `AutonomousTraderSim` is dropped,
    // DTO extraction/shrinking finishes, and `release_unused_allocator_pages()` runs (`[P0-08]`).
    let _exec_guard = inspector_sim_exec_lock().lock().await;
    state.market_service.ram_cache().clear();
    if let Ok(mut g) = state.analog_bank.write() {
        *g = None;
    }
    let market_store = state.market_store.clone();
    let clear_screener = state.screener_cache_clearer();
    let canonical_profile =
        normalize_live_profile_id(dialect.as_deref().unwrap_or("winning_unified"));

    tokio::task::spawn_blocking(move || {
        let _sim_guard = live_inspector_sim_single_flight()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // If an overlapping `load_cmd` / `run_live_cmd` that entered ahead of us JUST computed a
        // fresh live bundle for this exact `(db, profile, watermark, qmv_real)` while we waited on
        // `INSPECTOR_SIM_EXEC_LOCK`, coalesce instead of running a duplicate back-to-back 16Y Sim!
        if LIVE_INSPECTOR_COMPUTE_GEN.load(std::sync::atomic::Ordering::SeqCst) > gen_at_entry
            && let Some(cached) = lookup_fresh_live_inspector_cache(
                &market_store,
                canonical_profile,
                use_yumeko_qmv_real,
            )
        {
            return Ok(cached);
        }
        invalidate_autonomous_inspector_live_cache();
        let dirs = discover_evidence_dirs();
        let cfg = config_for_profile_from_dirs(canonical_profile, &dirs, true);
        evict_resident_caches_before_inspector_sim(Some(clear_screener.as_ref()), &market_store);

        let label_vi = match canonical_profile {
            "baseline_v321" => "Chạy Trực Tiếp · Baseline v3.2.1 (Read-Only)",
            "cand_c_v321" => "Chạy Trực Tiếp · CAND_C v3.2.1+ (Read-Only)",
            "u5_price_vol" => "Chạy Trực Tiếp · Thuần Giá–KL U5 CAND_A (Read-Only)",
            _ => {
                "Chạy Trực Tiếp · Hợp Nhất Chiến Thắng v3.3 CAND_Q (U6 PIT BCTC + U7 Phòng Thủ Kéo Trụ)"
            }
        };

        // Run & IMMEDIATELY drop the 16-year `AutonomousTraderSim` (`~130 MB` indicator tapes)
        // before loading `wfo_report` / `ablation_ladder` or allocating the output DTO (`[P0-08]`)!
        let rep = {
            let sim = sumi_cli::engine::build_autonomous_trader_sim_from_store_with_options(
                Some(market_store.path()),
                sumi_core::scanner::PitQuarterConfig::default(),
                use_yumeko_qmv_real,
            )
            .map_err(DesktopError::Internal)?;
            sim.run(&cfg)
        };
        market_store.shrink_sqlite_memory();
        sumi_data::release_unused_allocator_pages();

        let wfo_report: Option<MultiCycleWalkForwardReport> =
            read_json_from_dirs(&dirs, "wfo_multi_cycle_report.json");
        let ablation_ladder: Option<AblationLadderReport> =
            read_json_from_dirs(&dirs, "ablation_ladder_report.json");

        let vni_latest = latest_vnindex_ymd_in_store(&market_store);

        let mut bundle = build_inspector_bundle_from_report(
            canonical_profile,
            label_vi,
            rep,
            &market_store,
            wfo_report,
            ablation_ladder,
        );
        bundle.is_live_auto_refreshed = true;
        bundle.is_revalidating_live = false;
        bundle.latest_store_vnindex_date = vni_latest;
        shrink_inspector_bundle_dto(&mut bundle);

        if let Some(cache_key) =
            build_live_inspector_cache_key(&market_store, canonical_profile, use_yumeko_qmv_real)
            && let Ok(mut guard) = live_inspector_cache().lock()
        {
            guard.clear();
            guard.shrink_to_fit();
            guard.insert(cache_key, bundle.clone());
            LIVE_INSPECTOR_COMPUTE_GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }

        market_store.shrink_sqlite_memory();
        sumi_data::release_unused_allocator_pages();
        Ok(bundle)
    })
    .await
    .map_err(|e| DesktopError::Internal(format!("Live sim worker join error: {e}")))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use sumi_core::backtest::{BacktestEquityPoint, TraderJournalEntry};

    #[test]
    fn inspector_bundle_converts_seconds_to_ms_and_synthesizes_legacy_campaigns() {
        let store = SqliteMarketStore::open_in_memory().unwrap();
        let vni_sym = SymbolKey::new("HOSE", "VNINDEX").unwrap();
        let vni_key = SeriesKey::new(&vni_sym, Interval::D1, Adjustment::Splits);
        let t1_sec = 1_704_153_600_i64; // 2024-01-02
        let t2_sec = t1_sec + 86_400 * 10;
        store
            .upsert_bars(
                &vni_key,
                &[
                    sumi_data::OhlcvBar::new(
                        t1_sec * 1_000,
                        1_130.0,
                        1_135.0,
                        1_128.0,
                        1_132.0,
                        500_000_000.0,
                    ),
                    sumi_data::OhlcvBar::new(
                        t2_sec * 1_000,
                        1_160.0,
                        1_168.0,
                        1_155.0,
                        1_165.96,
                        520_000_000.0,
                    ),
                ],
                "test",
                Some(true),
            )
            .unwrap();

        // Insert 2:1 split-adjusted (`48,000`) vs raw (`96,000`) FPT bars to verify legacy split interpolation!
        let fpt_sym = SymbolKey::new("HOSE", "FPT").unwrap();
        store
            .upsert_bars(
                &SeriesKey::new(&fpt_sym, Interval::D1, Adjustment::Splits),
                &[
                    sumi_data::OhlcvBar::new(
                        t1_sec * 1_000,
                        48_000.0,
                        48_500.0,
                        47_500.0,
                        48_000.0,
                        1_000_000.0,
                    ),
                    sumi_data::OhlcvBar::new(
                        t2_sec * 1_000,
                        153_000.0,
                        154_000.0,
                        151_000.0,
                        153_000.0,
                        1_200_000.0,
                    ),
                ],
                "test",
                Some(true),
            )
            .unwrap();
        store
            .upsert_bars(
                &SeriesKey::new(&fpt_sym, Interval::D1, Adjustment::Unadjusted),
                &[
                    sumi_data::OhlcvBar::new(
                        t1_sec * 1_000,
                        96_000.0,
                        97_000.0,
                        95_000.0,
                        96_000.0,
                        500_000.0,
                    ),
                    sumi_data::OhlcvBar::new(
                        t2_sec * 1_000,
                        153_000.0,
                        154_000.0,
                        151_000.0,
                        153_000.0,
                        1_200_000.0,
                    ),
                ],
                "test",
                Some(true),
            )
            .unwrap();

        let rep = AutonomousSimReport {
            config: AutonomousSimConfig::default(),
            start_date: "2024-01-02".to_owned(),
            end_date: "2024-01-12".to_owned(),
            total_sessions: 2,
            initial_cash_vnd: 1_000_000_000.0,
            final_nav_vnd: 1_085_000_000.0,
            final_cash_vnd: 1_085_000_000.0,
            final_receivable_cash_vnd: 0.0,
            available_cash_t1_vnd: 1_085_000_000.0,
            latest_nine_ball_ceiling: "3/3".to_owned(),
            latest_leading_ball: "GROUP_2_DT1".to_owned(),
            latest_bbs20_pct: 68.5,
            latest_bbs50_pct: 62.0,
            latest_median_rs20_pct: 1.8,
            latest_index_breadth_divergence: false,
            latest_guard_change_alert: false,
            latest_dt3_overheat: false,
            qmv_real_enabled: false,
            qmv_real_symbol_count: 0,
            total_return_pct: 8.5,
            cagr_pct: 12.0,
            max_drawdown_pct: 2.1,
            sharpe_ratio: 1.4,
            sortino_ratio: 1.9,
            calmar_ratio: 5.7,
            vnindex_total_return_pct: 3.0,
            vnindex_cagr_pct: 5.0,
            vnindex_max_drawdown_pct: 1.5,
            total_closed_trades: 1,
            win_rate_pct: 100.0,
            profit_factor: 9.99,
            expectancy_r: 2.1,
            total_fees_and_taxes_vnd: 500_000.0,
            total_tranche_2_adds: 0,
            total_tranche_3_adds: 0,
            total_rescue_half_cuts: 0,
            total_floor_lock_delays: 0,
            avg_concurrent_positions: 1.0,
            max_concurrent_positions_reached: 1,
            playbook_trade_counts: HashMap::from([("S10".to_owned(), 1)]),
            cycle_scores: Vec::new(),
            pit_quarter_count: 1,
            sample_pit_quarters: Vec::new(),
            equity_curve: vec![
                BacktestEquityPoint {
                    bar_index: 0,
                    timestamp: t1_sec,
                    equity: 1_000_000_000.0,
                    cash: 850_000_000.0,
                    drawdown_abs: 0.0,
                    underwater_pct: 0.0,
                    position_qty: 1.0,
                },
                BacktestEquityPoint {
                    bar_index: 1,
                    timestamp: t2_sec,
                    equity: 1_085_000_000.0,
                    cash: 1_085_000_000.0,
                    drawdown_abs: 0.0,
                    underwater_pct: 0.0,
                    position_qty: 0.0,
                },
            ],
            closed_trades: Vec::new(),
            journal: vec![
                TraderJournalEntry {
                    seq: 1,
                    campaign_id: 0,
                    date: "2024-01-02".to_owned(),
                    timestamp: t1_sec,
                    signal_bar_ts: None,
                    cycle_code: "C5_2023_2026".to_owned(),
                    action_kind: "BUY_LO_1".to_owned(),
                    ticker: "HOSE:FPT".to_owned(),
                    playbook: "S10".to_owned(),
                    pit_money_tier: "DT1".to_owned(),
                    nine_ball_ceiling: "3/3".to_owned(),
                    leading_ball: "GROUP_2_DT1".to_owned(),
                    tranche_label: "Mở Lô 1/3".to_owned(),
                    nominal_shares: 1_500.0,
                    raw_exec_price_vnd: 96_000.0,
                    adj_exec_price: None,
                    raw_avg_entry_vnd: None,
                    adj_avg_entry: None,
                    raw_stop_loss_vnd: None,
                    adj_stop_loss: None,
                    raw_target_price_vnd: None,
                    adj_target_price: None,
                    adj_sma50_at_bar: None,
                    gross_value_vnd: 144_000_000.0,
                    fee_and_tax_vnd: 216_000.0,
                    realized_pnl_vnd: None,
                    realized_return_pct: None,
                    cash_after_vnd: 855_784_000.0,
                    nav_after_vnd: 1_000_000_000.0,
                    active_positions_after: 1,
                    rationale_vi: "Tam Hợp S10".to_owned(),
                },
                TraderJournalEntry {
                    seq: 2,
                    campaign_id: 0,
                    date: "2024-01-12".to_owned(),
                    timestamp: t2_sec,
                    signal_bar_ts: None,
                    cycle_code: "C5_2023_2026".to_owned(),
                    action_kind: "EXIT_ALL".to_owned(),
                    ticker: "HOSE:FPT".to_owned(),
                    playbook: "S10".to_owned(),
                    pit_money_tier: "DT1".to_owned(),
                    nine_ball_ceiling: "3/3".to_owned(),
                    leading_ball: "GROUP_2_DT1".to_owned(),
                    tranche_label: "Đóng toàn bộ".to_owned(),
                    nominal_shares: 1_500.0,
                    raw_exec_price_vnd: 153_000.0,
                    adj_exec_price: None,
                    raw_avg_entry_vnd: None,
                    adj_avg_entry: None,
                    raw_stop_loss_vnd: None,
                    adj_stop_loss: None,
                    raw_target_price_vnd: None,
                    adj_target_price: None,
                    adj_sma50_at_bar: None,
                    gross_value_vnd: 229_500_000.0,
                    fee_and_tax_vnd: 573_750.0,
                    realized_pnl_vnd: Some(84_710_250.0),
                    realized_return_pct: Some(58.7),
                    cash_after_vnd: 855_784_000.0,
                    nav_after_vnd: 1_085_000_000.0,
                    active_positions_after: 0,
                    rationale_vi: "Gãy SMA50".to_owned(),
                },
            ],
            campaigns: Vec::new(),
            armed_next_session_orders: Vec::new(),
        };

        let bundle = build_inspector_bundle_from_report(
            "winning_unified",
            "Test Profile",
            rep,
            &store,
            None,
            None,
        );
        assert_eq!(bundle.equity_curve.len(), 2);
        assert_eq!(bundle.equity_curve[0].timestamp_ms, t1_sec * 1_000);
        assert!((bundle.equity_curve[0].invested_pct - 15.0).abs() < 1e-6);
        assert!((bundle.equity_curve[1].vnindex_nav_vnd - 1_030_000_000.0).abs() < 1_000.0);
        assert_eq!(bundle.campaigns.len(), 1);
        assert!(!bundle.campaigns[0].is_open);
        assert_eq!(bundle.journal[0].campaign_id, 1);
        assert_eq!(bundle.journal[1].campaign_id, 1);
        assert!(
            (bundle.journal[0].adj_exec_price - 48_000.0).abs() < 1e-6,
            "Legacy JSON fallback must interpolate 0.5x split factor from SqliteMarketStore"
        );
        assert!((bundle.campaigns[0].adj_initial_entry - 48_000.0).abs() < 1e-6);
        assert_eq!(normalize_live_profile_id("legacy"), "baseline_v321");
        assert_eq!(normalize_live_profile_id("baseline_v321"), "baseline_v321");
        assert_eq!(normalize_live_profile_id("cand_c_v321"), "cand_c_v321");
        assert_eq!(normalize_live_profile_id("unified"), "winning_unified");
    }

    #[test]
    fn load_or_refresh_auto_recomputes_when_vnindex_advances_past_stale_json() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db_path = tmp.path().join("sumi_market.db");
        let ev_dir = tmp.path().join("evidence");
        std::fs::create_dir_all(&ev_dir).unwrap();

        let store = SqliteMarketStore::open(&db_path).unwrap();
        let base_ms = 1_760_054_400_000_i64; // 2025-10-10 UTC
        for (ex, sym, is_idx) in [("HOSE", "VNINDEX", true), ("HOSE", "FPT", false)] {
            let key = SymbolKey::new(ex, sym).unwrap();
            store
                .upsert_symbol(&sumi_data::ResolvedSymbol::from_cafef_vn_ticker(
                    ex, sym, is_idx,
                ))
                .unwrap();
            let bars: Vec<sumi_data::OhlcvBar> = (0..130_i64)
                .map(|i| {
                    let px = if is_idx {
                        1_220.0 + (i as f64) * 2.0
                    } else {
                        95_000.0 + (i as f64) * 400.0
                    };
                    sumi_data::OhlcvBar::new(
                        base_ms + i * 86_400_000,
                        px - 150.0,
                        px + 300.0,
                        px - 200.0,
                        px,
                        1_500_000.0,
                    )
                })
                .collect();
            store
                .upsert_bars(
                    &SeriesKey::new(&key, Interval::D1, Adjustment::Splits),
                    &bars,
                    "test",
                    Some(true),
                )
                .unwrap();
            if !is_idx {
                store
                    .upsert_bars(
                        &SeriesKey::new(&key, Interval::D1, Adjustment::Unadjusted),
                        &bars,
                        "test",
                        Some(true),
                    )
                    .unwrap();
            }
        }

        // Write a deliberately STALE `winning_unified_report.json` (`end_date = 2025-12-01`)
        // while `HOSE:VNINDEX` in `store` is already at `2026-02-16`!
        let stale_rep = AutonomousSimReport {
            config: AutonomousSimConfig::default(),
            start_date: "2025-10-10".to_owned(),
            end_date: "2025-12-01".to_owned(),
            total_sessions: 35,
            initial_cash_vnd: 1_000_000_000.0,
            final_nav_vnd: 1_000_000_000.0,
            final_cash_vnd: 1_000_000_000.0,
            final_receivable_cash_vnd: 0.0,
            available_cash_t1_vnd: 1_000_000_000.0,
            latest_nine_ball_ceiling: "1/3".to_owned(),
            latest_leading_ball: "NONE".to_owned(),
            latest_bbs20_pct: 40.0,
            latest_bbs50_pct: 42.0,
            latest_median_rs20_pct: -0.5,
            latest_index_breadth_divergence: false,
            latest_guard_change_alert: false,
            latest_dt3_overheat: false,
            qmv_real_enabled: false,
            qmv_real_symbol_count: 0,
            total_return_pct: 0.0,
            cagr_pct: 0.0,
            max_drawdown_pct: 0.0,
            sharpe_ratio: 0.0,
            sortino_ratio: 0.0,
            calmar_ratio: 0.0,
            vnindex_total_return_pct: 0.0,
            vnindex_cagr_pct: 0.0,
            vnindex_max_drawdown_pct: 0.0,
            total_closed_trades: 0,
            win_rate_pct: 0.0,
            profit_factor: 0.0,
            expectancy_r: 0.0,
            total_fees_and_taxes_vnd: 0.0,
            total_tranche_2_adds: 0,
            total_tranche_3_adds: 0,
            total_rescue_half_cuts: 0,
            total_floor_lock_delays: 0,
            avg_concurrent_positions: 0.0,
            max_concurrent_positions_reached: 0,
            playbook_trade_counts: HashMap::new(),
            cycle_scores: Vec::new(),
            pit_quarter_count: 1,
            sample_pit_quarters: Vec::new(),
            equity_curve: Vec::new(),
            closed_trades: Vec::new(),
            journal: Vec::new(),
            campaigns: Vec::new(),
            armed_next_session_orders: Vec::new(),
        };
        std::fs::write(
            ev_dir.join("winning_unified_report.json"),
            serde_json::to_string(&stale_rep).unwrap(),
        )
        .unwrap();

        invalidate_autonomous_inspector_live_cache();
        let refreshed = load_or_refresh_inspector_bundle(
            &store,
            "winning_unified",
            std::slice::from_ref(&ev_dir),
        )
        .unwrap();
        assert!(
            refreshed.is_live_auto_refreshed,
            "Must auto-refresh live report when VNINDEX in market_store is newer than bundled JSON end_date"
        );
        assert!(
            refreshed.end_date.as_str() > "2025-12-01",
            "Refreshed end_date ({}) must match live VNINDEX rather than stale 2025-12-01",
            refreshed.end_date
        );

        // Even when bundled JSON `end_date` ALREADY equals `VNINDEX` latest date (same-day intraday -> 15:05 close),
        // `mark_eod_sync_completed_for_store` MUST force live recomputation instead of serving static JSON!
        let mut same_day_json = stale_rep;
        same_day_json.end_date = refreshed.end_date.clone();
        same_day_json.final_nav_vnd = 777_777_777.0;
        std::fs::write(
            ev_dir.join("winning_unified_report.json"),
            serde_json::to_string(&same_day_json).unwrap(),
        )
        .unwrap();
        mark_eod_sync_completed_for_store(store.path());
        let same_day_refreshed = load_or_refresh_inspector_bundle(
            &store,
            "winning_unified",
            std::slice::from_ref(&ev_dir),
        )
        .unwrap();
        assert!(
            same_day_refreshed.is_live_auto_refreshed
                && (same_day_refreshed.final_nav_vnd - 777_777_777.0).abs() > 1.0,
            "Same-day 15:05 EOD sync must recompute live report from market_store rather than serving static JSON"
        );

        // `v4.3.2` SWR fast path: when cache is cleared and JSON is stale, `load_inspector_bundle_swr_preview_or_cached`
        // returns `(stale_preview, true)` in `< 20ms` with `is_revalidating_live = true`; once background
        // `load_or_refresh_inspector_bundle` populates `live_inspector_cache`, SWR returns `(fresh, false)` in `< 2ms`!
        invalidate_autonomous_inspector_live_cache();
        let swr_t0 = std::time::Instant::now();
        let (swr_preview, needs_bg) = load_inspector_bundle_swr_preview_or_cached(
            &store,
            "winning_unified",
            std::slice::from_ref(&ev_dir),
            None,
        )
        .unwrap();
        assert!(
            swr_t0.elapsed().as_millis() < 20,
            "SWR stale preview must return in < 20ms"
        );
        assert!(needs_bg && swr_preview.is_revalidating_live);
        assert!((swr_preview.final_nav_vnd - 777_777_777.0).abs() < 1.0);

        // Simulate background single-flight worker completing
        let bg_fresh = load_or_refresh_inspector_bundle(
            &store,
            "winning_unified",
            std::slice::from_ref(&ev_dir),
        )
        .unwrap();
        assert!(!bg_fresh.is_revalidating_live && bg_fresh.is_live_auto_refreshed);

        let hit_t0 = std::time::Instant::now();
        let (swr_cached, needs_bg_after) = load_inspector_bundle_swr_preview_or_cached(
            &store,
            "winning_unified",
            std::slice::from_ref(&ev_dir),
            None,
        )
        .unwrap();
        assert!(hit_t0.elapsed().as_millis() < 10);
        assert!(
            !needs_bg_after
                && !swr_cached.is_revalidating_live
                && swr_cached.is_live_auto_refreshed
        );
    }

    #[tokio::test]
    async fn p0_08_overlapping_load_and_run_live_evict_screener_cache_and_serialize_single_flight()
    {
        // Seed isolated temp store, run Screener to populate `state.screener_cache`, then overlap `load` + `run_live`
        let tmp = tempfile::TempDir::new().unwrap();
        let mkt_path = tmp.path().join("mkt_p008.db");
        let ws_path = tmp.path().join("ws_p008.db");
        {
            let store = SqliteMarketStore::open(&mkt_path).unwrap();
            let base_ms = 1_735_689_600_000_i64; // 2025-01-01
            for (ex, sym, is_idx) in [
                ("HOSE", "VNINDEX", true),
                ("HOSE", "FPT", false),
                ("HOSE", "VCB", false),
            ] {
                let key = SymbolKey::new(ex, sym).unwrap();
                store
                    .upsert_symbol(&sumi_data::ResolvedSymbol::from_cafef_vn_ticker(
                        ex, sym, is_idx,
                    ))
                    .unwrap();
                let bars: Vec<sumi_data::OhlcvBar> = (0..140_i64)
                    .map(|i| {
                        let px = if is_idx {
                            1_220.0 + (i as f64) * 1.5
                        } else {
                            90_000.0 + (i as f64) * 350.0
                        };
                        sumi_data::OhlcvBar::new(
                            base_ms + i * 86_400_000,
                            px - 100.0,
                            px + 200.0,
                            px - 150.0,
                            px,
                            1_500_000.0,
                        )
                    })
                    .collect();
                for adj in [Adjustment::Splits, Adjustment::Unadjusted] {
                    if is_idx && adj == Adjustment::Unadjusted {
                        continue;
                    }
                    store
                        .upsert_bars(
                            &SeriesKey::new(&key, Interval::D1, adj),
                            &bars,
                            "test",
                            Some(true),
                        )
                        .unwrap();
                }
            }
        }

        let state = std::sync::Arc::new(
            AppState::initialize_isolated_for_test(mkt_path.clone(), ws_path).unwrap(),
        );
        state.set_offline(true);

        let scr_input: crate::commands::scanner::StockScreenerInput =
            serde_json::from_value(serde_json::json!({ "exchangeFilter": "ALL_VN" })).unwrap();
        let scr_res = crate::commands::scanner::run_stock_screener_with_state(&state, scr_input)
            .await
            .unwrap();
        assert!(!scr_res.rows.is_empty());
        assert!(
            state
                .screener_cache
                .read()
                .ok()
                .and_then(
                    |g| crate::commands::scanner::cached_pit_breadth_above_sma50_pct(&g, None)
                )
                .is_some(),
            "Screener must populate screener_cache before 16Y Live Inspector runs"
        );

        mark_eod_sync_completed_for_store(&mkt_path);
        let st_a = std::sync::Arc::clone(&state);
        let st_b = std::sync::Arc::clone(&state);
        let (res_load, res_live) = tokio::join!(
            autonomous_inspector_load_with_state(
                &st_a,
                Some("winning_unified".to_owned()),
                Some(false)
            ),
            autonomous_inspector_run_live_with_state(
                &st_b,
                Some("winning_unified".to_owned()),
                Some(false)
            ),
        );
        assert!(res_load.unwrap().is_live_auto_refreshed);
        assert!(res_live.unwrap().is_live_auto_refreshed);
        assert!(
            state
                .screener_cache
                .read()
                .ok()
                .and_then(
                    |g| crate::commands::scanner::cached_pit_breadth_above_sma50_pct(&g, None)
                )
                .is_none(),
            "Autonomous Inspector MUST evict state.screener_cache before spawning AutonomousTraderSim!"
        );
    }

    #[tokio::test]
    async fn p0_08_cow_cold_new_day_screener_plus_overlapping_16y_live_bit_exact() {
        if std::env::var("SUMI_QA_COW_DIR").is_err() {
            return;
        }
        let Ok(raw_mkt) = std::env::var("SUMI_QA_COW_MARKET_DB") else {
            return;
        };
        let mkt_path = std::path::PathBuf::from(raw_mkt.trim());
        if !mkt_path.is_file() {
            return;
        }
        let use_qmv_real = match std::env::var("SUMI_QA_USE_QMV_REAL") {
            Ok(v) if v.trim().eq_ignore_ascii_case("false") || v.trim() == "0" => Some(false),
            Ok(v) if v.trim().eq_ignore_ascii_case("true") || v.trim() == "1" => Some(true),
            _ => None,
        };
        let tmp = tempfile::tempdir().unwrap();
        let ws_path = tmp.path().join("ws_cow_p008.db");
        if let Some(cow_data_dir) = mkt_path.parent() {
            let _ = std::fs::remove_file(cow_data_dir.join(".nine_ball_snapshot_cache_v1.json"));
            let _ = std::fs::remove_file(
                cow_data_dir
                    .join("agent_brain")
                    .join(".holding_shield_cache_v1.json"),
            );
        }
        let sample_rss_mb = || -> f64 {
            std::process::Command::new("ps")
                .args(["-o", "rss=", "-p", &std::process::id().to_string()])
                .output()
                .ok()
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .and_then(|s| s.trim().parse::<f64>().ok())
                .map_or(0.0, |kb| kb / 1024.0)
        };
        let state = std::sync::Arc::new(
            AppState::initialize_isolated_for_test(mkt_path.clone(), ws_path).unwrap(),
        );
        state.set_offline(true);
        eprintln!("[P0-08 Stage 0 startup] rss={:.2} MB", sample_rss_mb());

        // 1. Worst-Case Cold New-Day `1_nine_ball_routine` (`companion_get_routine_status_with_state`)
        let _ = crate::commands::companion::companion_get_routine_status_with_state(
            &state,
            None,
            None,
            Some(false),
        )
        .await;
        eprintln!(
            "[P0-08 Stage 1 nine_ball_routine] rss={:.2} MB",
            sample_rss_mb()
        );

        // 2. `2_holding_shield_and_forensics`
        let _ = crate::commands::companion::companion_get_forensics_report_with_state(
            &state, None, None, None,
        )
        .await;
        eprintln!(
            "[P0-08 Stage 2 holding_shield_and_forensics] rss={:.2} MB",
            sample_rss_mb()
        );

        // 3. `3_screener_1537_symbols`
        let scr_input: crate::commands::scanner::StockScreenerInput = serde_json::from_value(
            serde_json::json!({ "exchangeFilter": "ALL_VN", "maxSymbols": 2000 }),
        )
        .unwrap();
        let scr = crate::commands::scanner::run_stock_screener_with_state(&state, scr_input)
            .await
            .unwrap();
        assert!(scr.rows.len() >= 100);
        drop(scr);
        eprintln!(
            "[P0-08 Stage 3 screener_1537_symbols] rss={:.2} MB",
            sample_rss_mb()
        );

        // 4. `4_overlapping_16y_load_and_run_live` (overlapping SWR load + bg revalidate + run_live)
        mark_eod_sync_completed_for_store(&mkt_path);
        let st_a = std::sync::Arc::clone(&state);
        let st_b = std::sync::Arc::clone(&state);
        let swr_and_bg_task = async move {
            let fast_guard = inspector_sim_exec_lock().lock().await;
            let st_fast = st_a.market_store.clone();
            let (fast_opt, dirs) = tokio::task::spawn_blocking(move || {
                let dirs = discover_evidence_dirs();
                let fast = load_inspector_bundle_swr_fast_only(
                    &st_fast,
                    "winning_unified",
                    &dirs,
                    use_qmv_real,
                )?;
                Ok::<_, DesktopError>((fast, dirs))
            })
            .await
            .unwrap()?;
            drop(fast_guard);
            match fast_opt {
                Some((bundle, false)) => Ok::<_, DesktopError>(bundle),
                Some((_stale_preview, true)) => {
                    let _exec_guard = inspector_sim_exec_lock().lock().await;
                    if let Some(mut cached) = lookup_fresh_live_inspector_cache(
                        &st_a.market_store,
                        "winning_unified",
                        use_qmv_real,
                    ) {
                        cached.is_revalidating_live = false;
                        return Ok(cached);
                    }
                    st_a.market_service.ram_cache().clear();
                    let st_bg = st_a.market_store.clone();
                    let clear_scr = st_a.screener_cache_clearer();
                    tokio::task::spawn_blocking(move || {
                        load_or_refresh_inspector_bundle_internal(
                            &st_bg,
                            Some(clear_scr.as_ref()),
                            "winning_unified",
                            &dirs,
                            use_qmv_real,
                        )
                    })
                    .await
                    .unwrap()
                }
                None => {
                    autonomous_inspector_load_with_state(
                        &st_a,
                        Some("winning_unified".to_owned()),
                        use_qmv_real,
                    )
                    .await
                }
            }
        };
        let (res_load, res_live) = tokio::join!(
            swr_and_bg_task,
            autonomous_inspector_run_live_with_state(
                &st_b,
                Some("winning_unified".to_owned()),
                use_qmv_real
            ),
        );
        let b_load = res_load.unwrap();
        let b_live = res_live.unwrap();
        eprintln!(
            "[P0-08 Stage 4 overlapping_16y_load_and_run_live (qmv_real={:?})] rss={:.2} MB | sessions={} trades={} cagr={:.2}% wr={:.2}% pf={:.2}",
            use_qmv_real,
            sample_rss_mb(),
            b_live.total_sessions,
            b_live.total_closed_trades,
            b_live.cagr_pct,
            b_live.win_rate_pct,
            b_live.profit_factor
        );
        assert_eq!(b_load.total_sessions, b_live.total_sessions);
        assert_eq!(b_load.total_closed_trades, b_live.total_closed_trades);
    }
}
