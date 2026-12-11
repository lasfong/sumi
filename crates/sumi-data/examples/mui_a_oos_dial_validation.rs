//! Read-Only Empirical In-Sample (`C1..C4: 2010–2022`) -> Blind Out-of-Sample (`C5: 2023–2026`)
//! Validation Harness for Batch 2 (`Mũi A`) Opt-In Dials (`sumi_bac_backtest_upgrade_spec.md` §3.2.2).
//!
//! Security & Zero-Mutation Invariant:
//! - Opens `sumi_market.db` strictly via [`sumi_data::open_sqlite_readonly_zero_mutation`]
//!   (`SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON`, `?immutable=1` when no live WAL).
//! - Verifies `0-byte` disk mutation (file size, mtime, and `-wal`/`-shm` sidecar state unchanged).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::SystemTime;

use sumi_core::backtest::{
    BacktestConfig, BacktestRunOptions, BacktestTearsheet, BacktestTrade,
    HeadlessPrecomputedContext, StrategyPresetKind, TwoWayDerivativesConfig,
    build_preset_sweep_configs, compute_plateau_stability_from_returns, run_backtest_with_options,
    run_two_way_derivatives_s11,
};
use sumi_core::data::{
    DataSourcePreset, Timeframe, aggregate_ohlcv, days_from_civil, load_preset_dataset,
};
use sumi_core::model::Candle;
use sumi_core::scanner::qmv_universe::{QmvMoneyTier, is_vn_exchange, lookup_qmv_profile};
use sumi_core::scanner::{MarketRegime, compute_regime_series};
use sumi_data::{Interval, OhlcvBar, open_sqlite_readonly_zero_mutation, sumi_data_dir};

#[derive(Debug, Clone, PartialEq, Eq)]
struct DbDiskFingerprint {
    db_len: u64,
    db_mtime: Option<SystemTime>,
    wal_exists: bool,
    wal_len: Option<u64>,
    shm_exists: bool,
    shm_len: Option<u64>,
}

fn snapshot_db_fingerprint(db_path: &Path) -> DbDiskFingerprint {
    let meta = std::fs::metadata(db_path).expect("stat sumi_market.db");
    let mut wal_os = db_path.as_os_str().to_os_string();
    wal_os.push("-wal");
    let wal_path = PathBuf::from(wal_os);
    let wal_meta = std::fs::metadata(&wal_path).ok();

    let mut shm_os = db_path.as_os_str().to_os_string();
    shm_os.push("-shm");
    let shm_path = PathBuf::from(shm_os);
    let shm_meta = std::fs::metadata(&shm_path).ok();

    DbDiskFingerprint {
        db_len: meta.len(),
        db_mtime: meta.modified().ok(),
        wal_exists: wal_meta.is_some(),
        wal_len: wal_meta.map(|m| m.len()),
        shm_exists: shm_meta.is_some(),
        shm_len: shm_meta.map(|m| m.len()),
    }
}

struct RawEquityInput {
    ticker: String,
    candles: Vec<Candle>,
    split_2023_idx: usize,
    in_qmv30: bool,
    money_tier: QmvMoneyTier,
}

#[derive(Clone, Copy)]
struct WindowRunPoint {
    ret_pct: f64,
    max_dd_pct: f64,
    plateau_pct: f64,
    trades: usize,
    gross_win: f64,
    gross_loss: f64,
}

impl WindowRunPoint {
    fn from_sheet_and_trades(
        sheet: &BacktestTearsheet,
        trades_slice: &[BacktestTrade],
        plateau_pct: f64,
    ) -> Self {
        let mut gw = 0.0_f64;
        let mut gl = 0.0_f64;
        for tr in trades_slice {
            if tr.net_pnl > 0.0 {
                gw += tr.net_pnl;
            } else if tr.net_pnl < 0.0 {
                gl += tr.net_pnl.abs();
            }
        }
        Self {
            ret_pct: sheet.total_return_pct,
            max_dd_pct: sheet.max_drawdown_pct,
            plateau_pct,
            trades: sheet.num_trades,
            gross_win: gw,
            gross_loss: gl,
        }
    }
}

#[derive(Clone, Copy)]
struct EvalCellRecord {
    in_qmv30: bool,
    money_tier: QmvMoneyTier,
    preset: StrategyPresetKind,
    dial_idx: usize,
    is_pt: Option<WindowRunPoint>,
    oos_pt: Option<WindowRunPoint>,
}

#[derive(Default, Clone, Copy)]
struct PooledDialMetrics {
    mean_return_pct: f64,
    mean_max_dd_pct: f64,
    calmar: Option<f64>,
    pooled_pf: Option<f64>,
    total_trades: usize,
    mean_plateau_pct: f64,
}

fn aggregate_points(pts: impl Iterator<Item = WindowRunPoint>, years: f64) -> PooledDialMetrics {
    let mut runs = 0_usize;
    let mut ret_sum = 0.0_f64;
    let mut dd_sum = 0.0_f64;
    let mut plat_sum = 0.0_f64;
    let mut trades = 0_usize;
    let mut gw = 0.0_f64;
    let mut gl = 0.0_f64;

    for p in pts {
        runs += 1;
        ret_sum += p.ret_pct;
        dd_sum += p.max_dd_pct;
        plat_sum += p.plateau_pct;
        trades += p.trades;
        gw += p.gross_win;
        gl += p.gross_loss;
    }
    if runs == 0 {
        return PooledDialMetrics::default();
    }
    let mean_ret = ret_sum / runs as f64;
    let mean_dd = dd_sum / runs as f64;
    let ann = if mean_ret > -99.0 {
        ((1.0 + mean_ret / 100.0).powf(1.0 / years) - 1.0) * 100.0
    } else {
        -100.0
    };
    PooledDialMetrics {
        mean_return_pct: mean_ret,
        mean_max_dd_pct: mean_dd,
        calmar: (mean_dd > 1.0e-6).then_some(ann / mean_dd),
        pooled_pf: (gl > 1.0e-6).then_some(gw / gl),
        total_trades: trades,
        mean_plateau_pct: plat_sum / runs as f64,
    }
}

fn evaluate_single_symbol_all_cells(
    sym: &RawEquityInput,
    presets: &[StrategyPresetKind],
    dial_configs: &[(&str, bool, bool)],
    non_down_days: &Arc<BTreeSet<i64>>,
) -> Vec<EvalCellRecord> {
    let ctx = HeadlessPrecomputedContext::build(&sym.ticker, &sym.candles);
    let len = sym.candles.len();
    let has_both = sym.split_2023_idx >= 60 && len.saturating_sub(sym.split_2023_idx) >= 60;
    let split_pct_opt = has_both.then(|| sym.split_2023_idx as f64 / len as f64);

    let mut out = Vec::with_capacity(presets.len() * dial_configs.len());
    for &preset in presets {
        for (dial_idx, &(_, d_max2, d_skip3)) in dial_configs.iter().enumerate() {
            let mut cfg = BacktestConfig::for_qmv_playbook(preset, 500_000_000.0);
            cfg.benchmark_non_downtrend_days = Some(Arc::clone(non_down_days));
            cfg.params.enforce_max_2_zone_touches = d_max2;
            cfg.params.skip_after_3bar_directional_run = d_skip3;
            cfg.in_sample_split_pct = split_pct_opt;

            let base_res = ctx.run_variant(Timeframe::D1, &sym.candles, &cfg, None);
            if base_res.bar_count < 60 {
                continue;
            }

            let sweep_cfgs = build_preset_sweep_configs(&cfg);
            let mut is_sweep_rets = Vec::with_capacity(sweep_cfgs.len());
            let mut oos_sweep_rets = Vec::with_capacity(sweep_cfgs.len());
            for (_, mut v_cfg) in sweep_cfgs {
                v_cfg.in_sample_split_pct = split_pct_opt;
                let v_res = ctx.run_variant(Timeframe::D1, &sym.candles, &v_cfg, None);
                if has_both {
                    if let Some(ref is_ts) = v_res.in_sample_tearsheet {
                        is_sweep_rets.push(is_ts.total_return_pct);
                    }
                    if let Some(ref oos_ts) = v_res.out_of_sample_tearsheet {
                        oos_sweep_rets.push(oos_ts.total_return_pct);
                    }
                } else if sym.split_2023_idx == 0 {
                    oos_sweep_rets.push(v_res.tearsheet.total_return_pct);
                } else if sym.split_2023_idx == len {
                    is_sweep_rets.push(v_res.tearsheet.total_return_pct);
                }
            }

            let mut is_pt = None;
            let mut oos_pt = None;
            if has_both {
                let split_bar = base_res.split_bar_index.unwrap_or(sym.split_2023_idx);
                let tr_cut = base_res
                    .trades
                    .partition_point(|t| t.exit_bar_index < split_bar);
                if let Some(ref is_ts) = base_res.in_sample_tearsheet {
                    let is_plat = compute_plateau_stability_from_returns(&is_sweep_rets);
                    is_pt = Some(WindowRunPoint::from_sheet_and_trades(
                        is_ts,
                        &base_res.trades[..tr_cut],
                        is_plat.profitable_variants_pct,
                    ));
                }
                if let Some(ref oos_ts) = base_res.out_of_sample_tearsheet {
                    let oos_plat = compute_plateau_stability_from_returns(&oos_sweep_rets);
                    oos_pt = Some(WindowRunPoint::from_sheet_and_trades(
                        oos_ts,
                        &base_res.trades[tr_cut..],
                        oos_plat.profitable_variants_pct,
                    ));
                }
            } else if sym.split_2023_idx == 0 && len >= 60 {
                let oos_plat = compute_plateau_stability_from_returns(&oos_sweep_rets);
                oos_pt = Some(WindowRunPoint::from_sheet_and_trades(
                    &base_res.tearsheet,
                    &base_res.trades,
                    oos_plat.profitable_variants_pct,
                ));
            } else if sym.split_2023_idx == len && len >= 60 {
                let is_plat = compute_plateau_stability_from_returns(&is_sweep_rets);
                is_pt = Some(WindowRunPoint::from_sheet_and_trades(
                    &base_res.tearsheet,
                    &base_res.trades,
                    is_plat.profitable_variants_pct,
                ));
            }

            out.push(EvalCellRecord {
                in_qmv30: sym.in_qmv30,
                money_tier: sym.money_tier,
                preset,
                dial_idx,
                is_pt,
                oos_pt,
            });
        }
    }
    out
}

fn evaluate_s11_vn30f(
    d1_candles: &[Candle],
    m15_candles: &[Candle],
    h1_candles: &[Candle],
    is_c5_blind_oos: bool,
    ts_2023_sec: i64,
    relax_sweep: bool,
    skip_3bar: bool,
) -> (String, PooledDialMetrics) {
    let slice_window = |bars: &[Candle]| -> Vec<Candle> {
        if is_c5_blind_oos {
            bars.iter()
                .filter(|c| c.timestamp >= ts_2023_sec)
                .cloned()
                .collect()
        } else {
            bars.iter()
                .filter(|c| c.timestamp < ts_2023_sec)
                .cloned()
                .collect()
        }
    };

    let m15_win = slice_window(m15_candles);
    let h1_win = slice_window(h1_candles);
    let d1_win = slice_window(d1_candles);

    let (mode_lbl, ltf_bars, ltf_tf, htf_bars, htf_tf) =
        if m15_win.len() >= 120 && h1_win.len() >= 30 {
            (
                "15m+1H".to_owned(),
                m15_win,
                Timeframe::M15,
                h1_win,
                Timeframe::H1,
            )
        } else {
            let w1 = aggregate_ohlcv(&d1_win, Timeframe::D1, Timeframe::W1)
                .unwrap_or_else(|_| d1_win.clone());
            ("1D+1W".to_owned(), d1_win, Timeframe::D1, w1, Timeframe::W1)
        };

    if ltf_bars.len() < 30 {
        return (mode_lbl, PooledDialMetrics::default());
    }

    let base_s11_cfg = TwoWayDerivativesConfig {
        s11_relax_htf_bias_on_sweep: relax_sweep,
        ..TwoWayDerivativesConfig::default()
    };
    let rep = run_two_way_derivatives_s11(&ltf_bars, ltf_tf, &htf_bars, htf_tf, base_s11_cfg);

    let mut grid_rets = Vec::with_capacity(12);
    for &risk_pct in &[0.75_f64, 1.0, 1.25] {
        for &rr in &[2.0_f64, 2.5, 3.0, 3.5] {
            let g_rep = run_two_way_derivatives_s11(
                &ltf_bars,
                ltf_tf,
                &htf_bars,
                htf_tf,
                TwoWayDerivativesConfig {
                    risk_pct_per_trade: risk_pct,
                    target_rr: rr,
                    s11_relax_htf_bias_on_sweep: relax_sweep,
                    ..TwoWayDerivativesConfig::default()
                },
            );
            grid_rets.push(g_rep.tearsheet.total_return_pct);
        }
    }
    let plat = compute_plateau_stability_from_returns(&grid_rets);

    let ts = if skip_3bar {
        let mut bt_cfg = BacktestConfig::for_qmv_playbook(
            StrategyPresetKind::PaTwoWayDerivatives,
            500_000_000.0,
        );
        bt_cfg.params.s11_relax_htf_bias_on_sweep = relax_sweep;
        bt_cfg.params.skip_after_3bar_directional_run = true;
        run_backtest_with_options(
            "HNX:VN30F1!",
            ltf_tf,
            &ltf_bars,
            &bt_cfg,
            BacktestRunOptions::default(),
        )
        .tearsheet
    } else {
        rep.tearsheet
    };

    (
        mode_lbl,
        PooledDialMetrics {
            mean_return_pct: ts.total_return_pct,
            mean_max_dd_pct: ts.max_drawdown_pct,
            calmar: ts.calmar_ratio,
            pooled_pf: ts.profit_factor,
            total_trades: ts.num_trades,
            mean_plateau_pct: plat.profitable_variants_pct,
        },
    )
}

fn fmt_opt(v: Option<f64>) -> String {
    v.filter(|x| x.is_finite())
        .map_or_else(|| "—".to_owned(), |x| format!("{x:.2}"))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let s11_only = args.iter().any(|a| a == "--s11-only");
    let db_path = args
        .iter()
        .skip(1)
        .find(|a| !a.starts_with("--"))
        .map(PathBuf::from)
        .unwrap_or_else(|| sumi_data_dir().join("sumi_market.db"));
    assert!(
        db_path.exists(),
        "sumi_market.db not found at {}",
        db_path.display()
    );

    let fp_before = snapshot_db_fingerprint(&db_path);
    let conn = open_sqlite_readonly_zero_mutation(&db_path, 5_000)
        .expect("open sumi_market.db strictly read-only");
    let query_only: i64 = conn
        .query_row("PRAGMA query_only;", [], |r| r.get(0))
        .expect("verify PRAGMA query_only");
    assert_eq!(query_only, 1, "PRAGMA query_only MUST be ON (1)");

    let ts_2010_ms = days_from_civil(2010, 1, 1) * 86_400_000;
    let ts_2023_sec = days_from_civil(2023, 1, 1) * 86_400;

    let mut grouped_d1: BTreeMap<(String, String), Vec<Candle>> = BTreeMap::new();
    {
        let mut stmt = conn
            .prepare(
                r#"
                SELECT exchange, symbol, timestamp_ms, open, high, low, close, volume
                FROM bars
                WHERE interval = '1D' AND adjustment = 'splits'
                  AND exchange IN ('HOSE', 'HNX', 'UPCOM')
                  AND timestamp_ms >= ?1
                ORDER BY exchange ASC, symbol ASC, timestamp_ms ASC
                "#,
            )
            .expect("prepare 1D query");
        let rows = stmt
            .query_map([ts_2010_ms], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, f64>(3)?,
                    r.get::<_, f64>(4)?,
                    r.get::<_, f64>(5)?,
                    r.get::<_, f64>(6)?,
                    r.get::<_, f64>(7)?,
                ))
            })
            .expect("execute 1D query");
        for row in rows {
            let (ex, sym, ts_ms, o, h, l, c, v) = row.expect("bar row");
            if !is_vn_exchange(&ex) {
                continue;
            }
            let candle = OhlcvBar::new(ts_ms, o, h, l, c, v).to_core_candle(Interval::D1);
            grouped_d1.entry((ex, sym)).or_default().push(candle);
        }
    }

    let load_deriv_interval = |iv_str: &str, iv: Interval| -> Vec<Candle> {
        let mut stmt = conn
            .prepare(
                r#"
                SELECT timestamp_ms, open, high, low, close, volume
                FROM bars
                WHERE exchange = 'HNX' AND symbol IN ('VN30F1!', 'VN301!')
                  AND interval = ?1 AND adjustment = 'splits'
                ORDER BY timestamp_ms ASC
                "#,
            )
            .expect("prepare VN30F query");
        let rows = stmt
            .query_map([iv_str], |r| {
                Ok(OhlcvBar::new(
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                )
                .to_core_candle(iv))
            })
            .expect("query VN30F");
        let mut out: Vec<Candle> = rows.filter_map(Result::ok).collect();
        out.dedup_by_key(|c| c.timestamp);
        out
    };

    let vn30f_m15 = load_deriv_interval("15m", Interval::M15);
    let vn30f_h1 = load_deriv_interval("1h", Interval::H1);
    drop(conn);

    // Immediately verify 0-byte disk mutation right after closing SQLite handle!
    let fp_after = snapshot_db_fingerprint(&db_path);
    assert_eq!(
        fp_before, fp_after,
        "ZERO-BYTE MUTATION VIOLATION on sumi_market.db"
    );

    let vnindex_candles = grouped_d1
        .remove(&("HOSE".to_owned(), "VNINDEX".to_owned()))
        .unwrap_or_default();
    let vn30f_d1 = grouped_d1
        .remove(&("HNX".to_owned(), "VN30F1!".to_owned()))
        .or_else(|| grouped_d1.remove(&("HNX".to_owned(), "VN301!".to_owned())))
        .unwrap_or_default();

    let mut non_down = BTreeSet::new();
    for (c, reg) in vnindex_candles
        .iter()
        .zip(compute_regime_series(&vnindex_candles))
    {
        if reg != MarketRegime::Downtrend && reg != MarketRegime::InsufficientHistory {
            non_down.insert(c.timestamp.div_euclid(86_400));
        }
    }
    let non_down_arc = Arc::new(non_down);

    let mut raw_equities = Vec::new();
    for ((ex, sym), candles) in grouped_d1 {
        if matches!(
            sym.as_str(),
            "VN30" | "HNXINDEX" | "UPINDEX" | "VNXALL" | "VN30F1!" | "VN301!"
        ) {
            continue;
        }
        let Some(prof) = lookup_qmv_profile(&sym).copied() else {
            continue;
        };
        if !(prof.in_qmv30 || matches!(prof.money_tier, QmvMoneyTier::Dt1 | QmvMoneyTier::Dt2)) {
            continue;
        }
        if candles.len() < 180 {
            continue;
        }
        let split_2023_idx = candles.partition_point(|c| c.timestamp < ts_2023_sec);
        raw_equities.push(RawEquityInput {
            ticker: format!("{ex}:{sym}"),
            candles,
            split_2023_idx,
            in_qmv30: prof.in_qmv30,
            money_tier: prof.money_tier,
        });
    }

    let qmv30_cnt = raw_equities.iter().filter(|s| s.in_qmv30).count();
    let dt1_cnt = raw_equities
        .iter()
        .filter(|s| s.money_tier == QmvMoneyTier::Dt1)
        .count();
    let dt2_cnt = raw_equities
        .iter()
        .filter(|s| s.money_tier == QmvMoneyTier::Dt2)
        .count();

    let target_playbooks = [
        StrategyPresetKind::QmvSupportVpa,
        StrategyPresetKind::QmvBreakoutRetest2A2,
        StrategyPresetKind::PaMedioPullbackChoch,
        StrategyPresetKind::UnifiedTamHop123Bo,
    ];
    let dial_configs = [
        ("Baseline (`All Dials = false`)", false, false),
        ("Dial 1 (`enforce_max_2_zone_touches = true`)", true, false),
        (
            "Dial 2 (`skip_after_3bar_directional_run = true`)",
            false,
            true,
        ),
        ("Dial 1 + Dial 2 (`Combined`)", true, true),
    ];

    let workers = std::thread::available_parallelism()
        .map_or(8, |n| n.get())
        .clamp(2, 16);
    let next_idx = AtomicUsize::new(0);
    let all_cells: Vec<EvalCellRecord> = if s11_only {
        Vec::new()
    } else {
        std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(workers);
            for _ in 0..workers {
                handles.push(scope.spawn(|| {
                    let mut local = Vec::new();
                    loop {
                        let i = next_idx.fetch_add(1, Ordering::Relaxed);
                        if i >= raw_equities.len() {
                            break;
                        }
                        local.extend(evaluate_single_symbol_all_cells(
                            &raw_equities[i],
                            &target_playbooks,
                            &dial_configs,
                            &non_down_arc,
                        ));
                    }
                    local
                }));
            }
            let mut merged = Vec::new();
            for h in handles {
                merged.extend(h.join().expect("worker thread join"));
            }
            merged
        })
    };

    println!(
        "# Kiểm Nghiệm Thực Chứng Đọc Chỉ-Đọc `Mũi A` (`0-Byte` Write Verified: `{} bytes`)",
        fp_after.db_len
    );
    println!(
        "- Nguồn dữ liệu: `{}` (`PRAGMA query_only = 1` · `fp_before == fp_after`)",
        db_path.display()
    );
    println!(
        "- Vũ trụ cổ phiếu chuẩn QMV: Tổng `QMV30 ∪ DT1 ∪ DT2` = **{} mã** (`QMV30`: {} mã · `DT1`: {} mã · `DT2`: {} mã) | `HNX:VN30F1!`: `1D={}` nến, `1h={}` nến, `15m={}` nến\n",
        raw_equities.len(),
        qmv30_cnt,
        dt1_cnt,
        dt2_cnt,
        vn30f_d1.len(),
        vn30f_h1.len(),
        vn30f_m15.len(),
    );

    println!("## 1. Tổ Hợp `S1, S8, S9, S10` Trên Rổ `QMV30 ∪ DT1 ∪ DT2`");
    println!(
        "| Giai đoạn | Cấu hình | Mean Return % | Mean MaxDD % | Calmar | Pooled PF | Tổng số lệnh | Mean Plateau % |"
    );
    println!("|---|---|---:|---:|---:|---:|---:|---:|");
    for (d_idx, &(cfg_lbl, _, _)) in dial_configs.iter().enumerate() {
        let is_m = aggregate_points(
            all_cells
                .iter()
                .filter(|c| c.dial_idx == d_idx)
                .filter_map(|c| c.is_pt),
            13.0,
        );
        println!(
            "| IS `C1..C4 (2010–2022)` | {} | {:+.2}% | -{:.2}% | {} | {} | {} | {:.1}% |",
            cfg_lbl,
            is_m.mean_return_pct,
            is_m.mean_max_dd_pct,
            fmt_opt(is_m.calmar),
            fmt_opt(is_m.pooled_pf),
            is_m.total_trades,
            is_m.mean_plateau_pct,
        );
    }
    for (d_idx, &(cfg_lbl, _, _)) in dial_configs.iter().enumerate() {
        let oos_m = aggregate_points(
            all_cells
                .iter()
                .filter(|c| c.dial_idx == d_idx)
                .filter_map(|c| c.oos_pt),
            4.0,
        );
        println!(
            "| Blind OOS `C5 (2023–2026)` | {} | {:+.2}% | -{:.2}% | {} | {} | {} | {:.1}% |",
            cfg_lbl,
            oos_m.mean_return_pct,
            oos_m.mean_max_dd_pct,
            fmt_opt(oos_m.calmar),
            fmt_opt(oos_m.pooled_pf),
            oos_m.total_trades,
            oos_m.mean_plateau_pct,
        );
    }

    println!(
        "\n## 2. Chi Tiết Tập Khóa Mù `Blind OOS C5 (2023–2026)` Theo Từng Rổ (`QMV30`, `DT1`, `DT2`) & Từng Chiến Lược (`S1, S8, S9, S10`)"
    );
    println!(
        "| Nhóm / Chiến lược (`C5 2023–2026`) | Cấu hình | Mean Return % | Mean MaxDD % | Calmar | Pooled PF | Tổng số lệnh | Mean Plateau % |"
    );
    println!("|---|---|---:|---:|---:|---:|---:|---:|");

    type PredFn = fn(&EvalCellRecord) -> bool;
    let slices: [(&str, PredFn); 7] = [
        ("Rổ `QMV30` (`S1,S8,S9,S10`)", |c| c.in_qmv30),
        ("Nhóm `DT1` (`S1,S8,S9,S10`)", |c| {
            c.money_tier == QmvMoneyTier::Dt1
        }),
        ("Nhóm `DT2` (`S1,S8,S9,S10`)", |c| {
            c.money_tier == QmvMoneyTier::Dt2
        }),
        (
            "Riêng `S1 · Mua Hỗ Trợ` (`QMV30 ∪ DT1 ∪ DT2`)",
            |c| c.preset == StrategyPresetKind::QmvSupportVpa,
        ),
        (
            "Riêng `S8 · Vượt Cản Retest 2A-2` (`QMV30 ∪ DT1 ∪ DT2`)",
            |c| c.preset == StrategyPresetKind::QmvBreakoutRetest2A2,
        ),
        (
            "Riêng `S9 · Medio Keylevel CHoCH` (`QMV30 ∪ DT1 ∪ DT2`)",
            |c| c.preset == StrategyPresetKind::PaMedioPullbackChoch,
        ),
        ("Riêng `S10 · Tam Hợp` (`QMV30 ∪ DT1 ∪ DT2`)", |c| {
            c.preset == StrategyPresetKind::UnifiedTamHop123Bo
        }),
    ];
    for (slice_lbl, pred) in slices {
        for (d_idx, &(cfg_lbl, _, _)) in dial_configs.iter().enumerate() {
            let oos_m = aggregate_points(
                all_cells
                    .iter()
                    .filter(|c| c.dial_idx == d_idx && pred(c))
                    .filter_map(|c| c.oos_pt),
                4.0,
            );
            println!(
                "| {} | {} | {:+.2}% | -{:.2}% | {} | {} | {} | {:.1}% |",
                slice_lbl,
                cfg_lbl,
                oos_m.mean_return_pct,
                oos_m.mean_max_dd_pct,
                fmt_opt(oos_m.calmar),
                fmt_opt(oos_m.pooled_pf),
                oos_m.total_trades,
                oos_m.mean_plateau_pct,
            );
        }
    }

    println!(
        "\n## 3. Chiến Lược `S11` (`HNX:VN30F1!` · Phái Sinh 2 Chiều `T+0`) — Dial 3 (`s11_relax_htf_bias_on_sweep`)"
    );
    println!(
        "| Giai đoạn | Khung | Cấu hình | Return % | MaxDD % | Calmar | PF | Số lệnh | Plateau % |"
    );
    println!("|---|---|---|---:|---:|---:|---:|---:|---:|");
    for &(period_lbl, is_c5) in &[
        ("IS `C1..C4 (≤2022)`", false),
        ("Blind OOS `C5 (2023–2026)`", true),
    ] {
        for &(cfg_lbl, relax, skip3) in &[
            (
                "Baseline (`s11_relax_htf_bias_on_sweep = false`)",
                false,
                false,
            ),
            ("Dial 3 (`s11_relax_htf_bias_on_sweep = true`)", true, false),
            ("Dial 3 + Dial 2 (`engine PaTwoWayDerivatives`)", true, true),
        ] {
            let (tf_lbl, m) = evaluate_s11_vn30f(
                &vn30f_d1,
                &vn30f_m15,
                &vn30f_h1,
                is_c5,
                ts_2023_sec,
                relax,
                skip3,
            );
            println!(
                "| {} | `{}` | {} | {:+.2}% | -{:.2}% | {} | {} | {} | {:.1}% |",
                period_lbl,
                tf_lbl,
                cfg_lbl,
                m.mean_return_pct,
                m.mean_max_dd_pct,
                fmt_opt(m.calmar),
                fmt_opt(m.pooled_pf),
                m.total_trades,
                m.mean_plateau_pct,
            );
        }
    }

    // Intraday `VN30F1M` (`5m + 15m`) validation when `sumi_market.db` only caches `1D` bars for `HNX:VN30F1!`
    let intra_m1 = load_preset_dataset(DataSourcePreset::IntradayVn30F1m, 50_000, None);
    if let (Ok(m5), Ok(m15)) = (
        aggregate_ohlcv(&intra_m1.candles, Timeframe::M1, Timeframe::M5),
        aggregate_ohlcv(&intra_m1.candles, Timeframe::M1, Timeframe::M15),
    ) && m5.len() >= 120
        && m15.len() >= 30
    {
        for &(cfg_lbl, relax) in &[
            ("Baseline (`s11_relax_htf_bias_on_sweep = false`)", false),
            ("Dial 3 (`s11_relax_htf_bias_on_sweep = true`)", true),
        ] {
            let rep = run_two_way_derivatives_s11(
                &m5,
                Timeframe::M5,
                &m15,
                Timeframe::M15,
                TwoWayDerivativesConfig {
                    s11_relax_htf_bias_on_sweep: relax,
                    ..TwoWayDerivativesConfig::default()
                },
            );
            let mut grid_rets = Vec::with_capacity(12);
            for &risk_pct in &[0.75_f64, 1.0, 1.25] {
                for &rr in &[2.0_f64, 2.5, 3.0, 3.5] {
                    let g_rep = run_two_way_derivatives_s11(
                        &m5,
                        Timeframe::M5,
                        &m15,
                        Timeframe::M15,
                        TwoWayDerivativesConfig {
                            risk_pct_per_trade: risk_pct,
                            target_rr: rr,
                            s11_relax_htf_bias_on_sweep: relax,
                            ..TwoWayDerivativesConfig::default()
                        },
                    );
                    grid_rets.push(g_rep.tearsheet.total_return_pct);
                }
            }
            let plat = compute_plateau_stability_from_returns(&grid_rets);
            println!(
                "| Intraday `VN30F1M` (`{}` nến 5m) | `5m+15m` | {} | {:+.2}% | -{:.2}% | {} | {} | {} | {:.1}% |",
                m5.len(),
                cfg_lbl,
                rep.tearsheet.total_return_pct,
                rep.tearsheet.max_drawdown_pct,
                fmt_opt(rep.tearsheet.calmar_ratio),
                fmt_opt(rep.tearsheet.profit_factor),
                rep.tearsheet.num_trades,
                plat.profitable_variants_pct,
            );
        }
    }
}
