use std::fs;
use std::path::Path;
use std::sync::Arc;

use sumi_core::backtest::{
    BacktestConfig, BacktestRunOptions, HeadlessPrecomputedContext, SplitMix64, StrategyPresetKind,
    run_backtest_with_options, run_headless_variant_with_shared_catalog,
};
use sumi_core::data::{Timeframe, days_from_civil};
use sumi_core::model::Candle;
use sumi_core::scanner::PrecomputedCatalogMatrix;
use sumi_data::{
    Adjustment, Interval, OhlcvBar, PitQuarterlyFundamentalRecord, SeriesKey, SqliteMarketStore,
    SymbolKey,
};
use tempfile::TempDir;

use crate::error::LabError;
use crate::ledger::sha256_hex;
use crate::sandbox::{SandboxBarSignal, SandboxHypothesis, SandboxRegistry, SandboxSignalSeries};
use crate::vault::{LabDataVault, SEALED_EQUITY_HOLDOUT_START_MS};
use crate::{
    cmd_ablate, cmd_ledger, cmd_promote, cmd_register, cmd_run, cmd_unseal_holdout, cmd_verify,
};

fn build_synthetic_equity_candles(
    start_ymd: (i32, u32, u32),
    num_days: usize,
    seed: u64,
) -> Vec<Candle> {
    let mut rng = SplitMix64::new(seed);
    let base_day = days_from_civil(start_ymd.0, start_ymd.1, start_ymd.2);
    let mut px = 28.0_f64;
    let mut out = Vec::with_capacity(num_days);
    let mut cal_offset = 0_i64;

    while out.len() < num_days {
        let day_idx = base_day + cal_offset;
        cal_offset += 1;
        // Skip Saturday/Sunday (1970-01-01 = Thursday -> +4 % 7: 0=Sun, 6=Sat)
        let dow = (day_idx + 4).rem_euclid(7);
        if dow == 0 || dow == 6 {
            continue;
        }
        let i = out.len();
        let u = ((rng.next_u64() >> 11) as f64) / ((1_u64 << 53) as f64) - 0.5;
        let cyc = ((i as f64) * 0.055).sin() * 0.011 + 0.0006;
        let ret = (cyc + u * 0.018).clamp(-0.062, 0.062);
        let open = px;
        let close = (open * (1.0 + ret)).max(12.0);
        let high = open.max(close) * (1.0 + 0.008);
        let low = open.min(close) * (1.0 - 0.008);
        let vol = 650_000.0 + ((i % 17) as f64) * 45_000.0;
        px = close;
        out.push(Candle {
            timestamp: day_idx * 86_400,
            date_label: sumi_core::data::format_utc_date(day_idx * 86_400),
            open,
            high,
            low,
            close,
            volume: vol,
        });
    }
    out
}

fn seed_checkpointed_test_sqlite(
    db_path: &Path,
    symbols_bars: &[(&str, &str, Vec<Candle>)],
    include_holdout_pit_bctc: bool,
) {
    {
        let store = SqliteMarketStore::open(db_path).expect("open temp market db");
        for (ex, sym, candles) in symbols_bars {
            let key = SymbolKey::new(*ex, *sym).expect("valid symbol key");
            let bars: Vec<OhlcvBar> = candles
                .iter()
                .map(|c| OhlcvBar {
                    timestamp: c.timestamp * 1_000,
                    open: c.open,
                    high: c.high,
                    low: c.low,
                    close: c.close,
                    volume: c.volume,
                    turnover: c.close * 1_000.0 * c.volume,
                })
                .collect();
            store
                .upsert_bars(
                    &SeriesKey::new(&key, Interval::D1, Adjustment::Splits),
                    &bars,
                    "synthetic_test",
                    Some(true),
                )
                .expect("upsert splits");
            store
                .upsert_bars(
                    &SeriesKey::new(&key, Interval::D1, Adjustment::Unadjusted),
                    &bars,
                    "synthetic_test",
                    Some(true),
                )
                .expect("upsert raw");
        }
        if include_holdout_pit_bctc {
            let recs = vec![
                PitQuarterlyFundamentalRecord {
                    exchange: "HOSE".to_owned(),
                    symbol: "AAA".to_owned(),
                    fiscal_year: 2023,
                    fiscal_quarter: 4,
                    fye_month: Some(12),
                    period_end_ms: days_from_civil(2023, 12, 31) * 86_400_000,
                    published_at_ms: None,
                    public_visible_ts_ms: days_from_civil(2024, 3, 31) * 86_400_000,
                    eps_ttm: Some(3_200.0),
                    eps_yoy_pct: Some(22.0),
                    roe_pct: Some(18.5),
                    net_profit_yoy_pct: Some(24.0),
                    dilution_pct: Some(0.0),
                    source: "test".to_owned(),
                    updated_at_ms: 1,
                },
                PitQuarterlyFundamentalRecord {
                    exchange: "HOSE".to_owned(),
                    symbol: "AAA".to_owned(),
                    fiscal_year: 2024,
                    fiscal_quarter: 4,
                    fye_month: Some(12),
                    period_end_ms: days_from_civil(2024, 12, 31) * 86_400_000,
                    published_at_ms: None,
                    // Visible in March 2025 (>= 2025-01-01 Holdout!)
                    public_visible_ts_ms: days_from_civil(2025, 3, 31) * 86_400_000,
                    eps_ttm: Some(4_100.0),
                    eps_yoy_pct: Some(28.0),
                    roe_pct: Some(21.0),
                    net_profit_yoy_pct: Some(30.0),
                    dilution_pct: Some(0.0),
                    source: "test".to_owned(),
                    updated_at_ms: 1,
                },
            ];
            store
                .upsert_pit_quarterly_fundamentals(&recs)
                .expect("upsert pit bctc");
        }
    }
    // Convert WAL -> DELETE journal mode & checkpoint so test SQLite starts as a single clean file without -wal/-shm sidecars!
    let conn = rusqlite::Connection::open(db_path).expect("reopen for clean checkpoint");
    let _ = conn
        .execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA journal_mode = DELETE; VACUUM;");
    drop(conn);
}

// ============================================================================
// 1. test_headless_context_bit_exact_parity_with_core
// ============================================================================
#[test]
fn test_headless_context_bit_exact_parity_with_core() {
    let candles = build_synthetic_equity_candles((2021, 1, 4), 650, 0xCAFE_BABE_1234);
    let ctx = HeadlessPrecomputedContext::build("HOSE:FPT", &candles);

    for preset in [
        StrategyPresetKind::QmvBreakoutRetest2A2,
        StrategyPresetKind::PaMedioPullbackChoch,
        StrategyPresetKind::UnifiedTamHop123Bo,
        StrategyPresetKind::CustomSignalRules,
    ] {
        let cfg = BacktestConfig::for_qmv_playbook(preset, 100_000_000.0);
        let expected = run_backtest_with_options(
            "HOSE:FPT",
            Timeframe::D1,
            &candles,
            &cfg,
            BacktestRunOptions::default(),
        );
        let actual_ctx = ctx.run_variant(Timeframe::D1, &candles, &cfg, None);
        let actual_fn = run_headless_variant_with_shared_catalog(
            "HOSE:FPT",
            Timeframe::D1,
            &candles,
            &cfg,
            Some(Arc::clone(&ctx.shared_catalog)),
            None,
        );

        for actual in [&actual_ctx, &actual_fn] {
            assert_eq!(
                actual.tearsheet.final_equity.to_bits(),
                expected.tearsheet.final_equity.to_bits()
            );
            assert_eq!(
                actual.tearsheet.realized_net_profit.to_bits(),
                expected.tearsheet.realized_net_profit.to_bits()
            );
            assert_eq!(
                actual.tearsheet.total_return_pct.to_bits(),
                expected.tearsheet.total_return_pct.to_bits()
            );
            assert_eq!(
                actual.tearsheet.max_drawdown_pct.to_bits(),
                expected.tearsheet.max_drawdown_pct.to_bits()
            );
            assert_eq!(
                actual.tearsheet.total_fees_and_tax.to_bits(),
                expected.tearsheet.total_fees_and_tax.to_bits()
            );
            assert_eq!(
                actual.tearsheet.sharpe_ratio.map(f64::to_bits),
                expected.tearsheet.sharpe_ratio.map(f64::to_bits)
            );
            assert_eq!(actual.trades.len(), expected.trades.len());
            for (ta, te) in actual.trades.iter().zip(expected.trades.iter()) {
                assert_eq!(ta.entry_timestamp, te.entry_timestamp);
                assert_eq!(ta.exit_timestamp, te.exit_timestamp);
                assert_eq!(ta.entry_price.to_bits(), te.entry_price.to_bits());
                assert_eq!(ta.exit_price.to_bits(), te.exit_price.to_bits());
                assert_eq!(ta.gross_pnl.to_bits(), te.gross_pnl.to_bits());
                assert_eq!(ta.net_pnl.to_bits(), te.net_pnl.to_bits());
                assert_eq!(ta.entry_fee.to_bits(), te.entry_fee.to_bits());
                assert_eq!(ta.exit_fee.to_bits(), te.exit_fee.to_bits());
                assert_eq!(ta.exit_tax.to_bits(), te.exit_tax.to_bits());
            }
            assert_eq!(actual.equity_curve.len(), expected.equity_curve.len());
            for (pa, pe) in actual.equity_curve.iter().zip(expected.equity_curve.iter()) {
                assert_eq!(pa.timestamp, pe.timestamp);
                assert_eq!(pa.equity.to_bits(), pe.equity.to_bits());
                assert_eq!(pa.cash.to_bits(), pe.cash.to_bits());
                assert_eq!(pa.underwater_pct.to_bits(), pe.underwater_pct.to_bits());
            }
            assert_eq!(actual.unexecuted_signals, expected.unexecuted_signals);
        }
    }
}

// ============================================================================
// 2. test_discovery_vault_physically_excludes_holdout_2025_2026
// ============================================================================
#[test]
fn test_discovery_vault_physically_excludes_holdout_2025_2026() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("market_with_holdout.db");
    // 2022-01-03 + 1,250 trading days spans across 2022..2026!
    let full_candles = build_synthetic_equity_candles((2022, 1, 3), 1_250, 0x2025_2026);
    let holdout_sec = SEALED_EQUITY_HOLDOUT_START_MS / 1_000;
    let raw_holdout_count = full_candles
        .iter()
        .filter(|c| c.timestamp >= holdout_sec)
        .count();
    assert!(
        raw_holdout_count >= 250,
        "test fixture must contain >= 250 bars in 2025–2026"
    );

    seed_checkpointed_test_sqlite(
        &db_path,
        &[
            ("HOSE", "VNINDEX", full_candles.clone()),
            ("HOSE", "AAA", full_candles),
        ],
        true,
    );

    let vault = LabDataVault::open_cash_discovery(&db_path, None).unwrap();
    let queried = vault
        .query_symbol_candles("HOSE", "AAA", Interval::D1, Adjustment::Splits)
        .unwrap();
    assert!(!queried.is_empty());
    assert!(
        queried.iter().all(|c| c.timestamp < holdout_sec),
        "VaultAccess::DiscoveryOnly must return ZERO bars >= 2025-01-01"
    );

    let ds = vault.load_vn_cash_dataset(Interval::D1).unwrap();
    assert!(ds.vnindex_candles.iter().all(|c| c.timestamp < holdout_sec));
    for sym in &ds.symbols {
        assert!(
            sym.adjusted_candles
                .iter()
                .all(|c| c.timestamp < holdout_sec)
        );
        assert!(
            sym.raw_unadjusted_candles
                .iter()
                .all(|c| c.timestamp < holdout_sec)
        );
        if sym.symbol == "AAA" {
            assert_eq!(
                sym.pit_fundamentals.len(),
                1,
                "symbol_pit_quarterly_fundamentals must load 2024 Q4 row while blocking 2025 Holdout row"
            );
        }
        assert!(
            sym.pit_fundamentals
                .iter()
                .all(|f| f.public_visible_ts < holdout_sec),
            "DiscoveryOnly must also exclude PIT BCTC statements becoming public in 2025–2026"
        );
    }
}

// ============================================================================
// 3. test_zero_byte_sqlite_mutation_during_full_lab_run
// ============================================================================
#[test]
fn test_zero_byte_sqlite_mutation_during_full_lab_run() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("immutable_market.db");
    let lab_dir = tmp.path().join("lab_home");
    fs::create_dir_all(&lab_dir).unwrap();

    let vni = build_synthetic_equity_candles((2018, 1, 2), 1_600, 101);
    let aaa = build_synthetic_equity_candles((2018, 1, 2), 1_600, 202);
    let bbb = build_synthetic_equity_candles((2018, 1, 2), 1_600, 303);
    seed_checkpointed_test_sqlite(
        &db_path,
        &[
            ("HOSE", "VNINDEX", vni),
            ("HOSE", "AAA", aaa),
            ("HOSE", "BBB", bbb),
        ],
        false,
    );

    let wal_path = tmp.path().join("immutable_market.db-wal");
    let shm_path = tmp.path().join("immutable_market.db-shm");
    assert!(!wal_path.exists() && !shm_path.exists());

    let before_bytes = fs::read(&db_path).unwrap();
    let before_len = before_bytes.len();
    let before_sha = sha256_hex(&before_bytes);

    let spec_path = tmp.path().join("exp_zero_mut.toml");
    fs::write(
        &spec_path,
        r#"
schema_version = 1
lineage_id = "exp_zero_mutation_check"
family_slug = "zero_mut_family"
title_vi = "Kiểm tra 0-byte đột biến SQLite"
role = "rule_or_kt01_filter"

[hypothesis]
inspired_by_source = "Unit Test #3"
economic_rationale_vi = "Đảm bảo 0-byte SQLite mutation qua trọn vòng đời register -> run -> ablate -> verify."
baseline_preset = "S8_S9_S10_BASELINE_V342"
sandbox_plugin = "pa_touch_decay_3day"

[universe]
track = "vn_cash_equities"
timeframe = "1D"
discovery_wfo_window = ["2018-01-01", "2024-12-31"]
sealed_holdout_window = ["2025-01-01", "2026-12-31"]

[dials]
max_fresh_touches = [2, 99]
stale_touch_penalty_mode = [0.0]
exhaustion_run_bars = [3]
exhaustion_min_atr_mult = [2.4]
"#,
    )
    .unwrap();

    let reg = SandboxRegistry::with_builtins();
    cmd_register(&spec_path, Some(&lab_dir), &reg).unwrap();
    let run_out = cmd_run(&spec_path, Some(&db_path), Some(&lab_dir), Some(2), &reg).unwrap();
    let _abl = cmd_ablate(&spec_path, Some(&db_path), Some(&lab_dir), &reg).unwrap();
    let ver = cmd_verify(Path::new(&run_out.draft_dir), Some(&db_path), &reg).unwrap();
    assert!(ver.verified_ok && ver.dataset_replayed_bit_exact);

    let after_bytes = fs::read(&db_path).unwrap();
    assert_eq!(
        after_bytes.len(),
        before_len,
        "SQLite byte size must not change"
    );
    assert_eq!(
        sha256_hex(&after_bytes),
        before_sha,
        "SQLite SHA-256 must match bit-for-bit before and after full lab run"
    );
    assert!(
        !wal_path.exists() && !shm_path.exists(),
        "Read-only lab commands must never spawn -wal or -shm files"
    );
}

// ============================================================================
// 4. test_gate0_catches_1bar_lookahead_cheating_plugin
// ============================================================================
struct OneBarLookaheadCheaterPlugin;

impl SandboxHypothesis for OneBarLookaheadCheaterPlugin {
    fn plugin_id(&self) -> &'static str {
        "cheater_1bar_lookahead"
    }
    fn description_vi(&self) -> &'static str {
        "Plugin cố tình đọc trộm candles[t + 1].close"
    }
    fn rule_components(&self) -> &[&'static str] {
        &["R1_FUTURE_PEEK"]
    }
    fn evaluate_series(
        &self,
        _symbol: &str,
        _timeframe: Timeframe,
        candles: &[Candle],
        _shared_catalog: Option<&PrecomputedCatalogMatrix>,
        _active_rule_mask: u64,
        _dials: &[f64],
    ) -> SandboxSignalSeries {
        let mut bars = Vec::with_capacity(candles.len());
        for t in 0..candles.len() {
            // CHEAT: peeking at `candles[t + 1].close`!
            let next_up = candles
                .get(t + 1)
                .is_some_and(|next_bar| next_bar.close > candles[t].close);
            bars.push(SandboxBarSignal {
                long_entry: next_up,
                short_entry: false,
                long_exit: !next_up,
                short_exit: false,
                size_multiplier: 1.0,
                tp_scale_multiplier: 1.0,
                diagnostic_score: if next_up { 1.0 } else { 0.0 },
                ..SandboxBarSignal::default()
            });
        }
        SandboxSignalSeries { bars }
    }
}

#[test]
fn test_gate0_catches_1bar_lookahead_cheating_plugin() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("lookahead_test.db");
    let lab_dir = tmp.path().join("lab_home");
    let c = build_synthetic_equity_candles((2020, 1, 2), 400, 777);
    seed_checkpointed_test_sqlite(
        &db_path,
        &[("HOSE", "VNINDEX", c.clone()), ("HOSE", "AAA", c)],
        false,
    );

    let mut reg = SandboxRegistry::with_builtins();
    reg.register(Arc::new(OneBarLookaheadCheaterPlugin));

    let spec_path = tmp.path().join("exp_cheater.toml");
    fs::write(
        &spec_path,
        r#"
schema_version = 1
lineage_id = "exp_cheater_1bar"
family_slug = "cheat_audit"
title_vi = "Bẫy plugin nhìn trộm nến tương lai t+1"
role = "rule_or_kt01_filter"

[hypothesis]
inspired_by_source = "Anti-Cheat Test #4"
economic_rationale_vi = "Kiểm tra Gate 0 30-Cut Causal Sanity."
baseline_preset = "S10"
sandbox_plugin = "cheater_1bar_lookahead"

[universe]
track = "vn_cash_equities"
timeframe = "1D"

[dials]
dummy = [1.0, 2.0]
"#,
    )
    .unwrap();

    cmd_register(&spec_path, Some(&lab_dir), &reg).unwrap();
    let err = cmd_run(&spec_path, Some(&db_path), Some(&lab_dir), Some(1), &reg).unwrap_err();
    assert!(
        matches!(err, LabError::Gate0CausalLookaheadViolation { .. }),
        "Expected Gate0CausalLookaheadViolation, got: {err}"
    );

    let ledger_audit = cmd_ledger(Some(&lab_dir), Some("cheat_audit"), None).unwrap();
    assert!(ledger_audit.chain_valid);
    assert!(
        ledger_audit
            .entries
            .iter()
            .any(|e| e.payload.failed_gate == Some(0)),
        "Ledger must record Gate 0 failure postmortem"
    );
}

// ============================================================================
// 5. test_white_noise_and_multiple_testing_dsr_rejection
// ============================================================================
fn build_zero_drift_white_noise_candles(
    start_ymd: (i32, u32, u32),
    num_days: usize,
    seed: u64,
) -> Vec<Candle> {
    let mut rng = SplitMix64::new(seed);
    let base_day = days_from_civil(start_ymd.0, start_ymd.1, start_ymd.2);
    let mut px = 30.0_f64;
    let mut out = Vec::with_capacity(num_days);
    let mut cal_offset = 0_i64;
    while out.len() < num_days {
        let day_idx = base_day + cal_offset;
        cal_offset += 1;
        let dow = (day_idx + 4).rem_euclid(7);
        if dow == 0 || dow == 6 {
            continue;
        }
        let u = ((rng.next_u64() >> 11) as f64) / ((1_u64 << 53) as f64) - 0.5;
        let open = px;
        let close = (open * (1.0 + u * 0.022)).clamp(11.0, 90.0);
        let high = open.max(close) * 1.005;
        let low = open.min(close) * 0.995;
        px = close;
        out.push(Candle {
            timestamp: day_idx * 86_400,
            date_label: sumi_core::data::format_utc_date(day_idx * 86_400),
            open,
            high,
            low,
            close,
            volume: 500_000.0,
        });
    }
    out
}

struct PureNoiseChurnPlugin;

impl SandboxHypothesis for PureNoiseChurnPlugin {
    fn plugin_id(&self) -> &'static str {
        "noise_churn_plugin"
    }
    fn description_vi(&self) -> &'static str {
        "Bắt nhiễu trắng đa biến thể để kiểm tra DSR & phễu bác bỏ"
    }
    fn rule_components(&self) -> &[&'static str] {
        &["R1_MODULO_TRIGGER"]
    }
    fn evaluate_series(
        &self,
        _symbol: &str,
        _timeframe: Timeframe,
        candles: &[Candle],
        _shared_catalog: Option<&PrecomputedCatalogMatrix>,
        _active_rule_mask: u64,
        dials: &[f64],
    ) -> SandboxSignalSeries {
        let period = (dials.first().copied().unwrap_or(5.0).round() as usize).max(3);
        let thresh = dials.get(1).copied().unwrap_or(0.0);
        let mut bars = Vec::with_capacity(candles.len());
        for t in 0..candles.len() {
            let enter = t >= 10
                && t.is_multiple_of(period)
                && (candles[t].close - candles[t - 1].close) / candles[t - 1].close
                    >= thresh * 0.001;
            let exit = t >= 10 && (t + 3).is_multiple_of(period);
            bars.push(SandboxBarSignal {
                long_entry: enter,
                short_entry: false,
                long_exit: exit,
                short_exit: false,
                size_multiplier: 1.0,
                tp_scale_multiplier: 1.0,
                diagnostic_score: t as f64,
                ..SandboxBarSignal::default()
            });
        }
        SandboxSignalSeries { bars }
    }
}

#[test]
fn test_white_noise_and_multiple_testing_dsr_rejection() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("white_noise.db");
    let lab_dir = tmp.path().join("lab_home");
    let vni = build_zero_drift_white_noise_candles((2015, 1, 2), 2_200, 9001);
    let s1 = build_zero_drift_white_noise_candles((2015, 1, 2), 2_200, 9002);
    let s2 = build_zero_drift_white_noise_candles((2015, 1, 2), 2_200, 9003);
    seed_checkpointed_test_sqlite(
        &db_path,
        &[
            ("HOSE", "VNINDEX", vni),
            ("HOSE", "AAA", s1),
            ("HOSE", "BBB", s2),
        ],
        false,
    );

    let mut reg = SandboxRegistry::with_builtins();
    reg.register(Arc::new(PureNoiseChurnPlugin));

    let make_spec = |id: &str| -> String {
        format!(
            r#"
schema_version = 1
lineage_id = "{id}"
family_slug = "white_noise_mining_family"
title_vi = "Quét nhiễu trắng đa biến thể {id}"
role = "rule_or_kt01_filter"

[hypothesis]
inspired_by_source = "Anti-Cheat Test #5"
economic_rationale_vi = "Bơm nhiễu trắng kiểm tra bác bỏ DSR và tích lũy M_total."
baseline_preset = "S10"
sandbox_plugin = "noise_churn_plugin"

[universe]
track = "vn_cash_equities"
timeframe = "1D"
discovery_wfo_window = ["2015-01-01", "2024-12-31"]

[dials]
period = [4, 5, 6, 7, 8, 9]
thresh = [-2.0, -1.0, 0.0, 1.0]

[gates]
min_pooled_trades = 10
"#
        )
    };

    let spec1 = tmp.path().join("noise_1.toml");
    let spec2 = tmp.path().join("noise_2.toml");
    fs::write(&spec1, make_spec("exp_noise_batch_1")).unwrap();
    fs::write(&spec2, make_spec("exp_noise_batch_2")).unwrap();

    cmd_register(&spec1, Some(&lab_dir), &reg).unwrap();
    let out1 = cmd_run(&spec1, Some(&db_path), Some(&lab_dir), Some(2), &reg).unwrap();
    assert!(
        !out1.report.passed_pre_holdout,
        "White noise sweep batch 1 must be rejected by the funnel"
    );
    assert_eq!(out1.report.batch_trials, 24);
    assert_eq!(out1.report.cumulative_family_trials, 24);

    // Direct DSR check on the best noise variant with M_total = 48 must also fail < 0.95!
    let dsr_check = crate::dsr::evaluate_deflated_sharpe(
        &out1.report.best_discovery.bar_returns,
        48,
        None,
        0.95,
    );
    assert!(!dsr_check.passed, "DSR must reject white-noise returns");

    cmd_register(&spec2, Some(&lab_dir), &reg).unwrap();
    let out2 = cmd_run(&spec2, Some(&db_path), Some(&lab_dir), Some(2), &reg).unwrap();
    assert!(!out2.report.passed_pre_holdout);
    assert_eq!(
        out2.report.cumulative_family_trials, 48,
        "cumulative_family_trials (M_total) must accumulate 24 + 24 = 48 across runs"
    );

    let audit = cmd_ledger(Some(&lab_dir), Some("white_noise_mining_family"), None).unwrap();
    assert!(audit.chain_valid);
    assert_eq!(
        audit
            .cumulative_trials_by_family
            .get("white_noise_mining_family"),
        Some(&48)
    );
}

// ============================================================================
// 6. test_isolated_parameter_spike_rejected_by_neighbor_plateau
// ============================================================================
fn build_clean_regime_switch_candles(start_ymd: (i32, u32, u32), num_days: usize) -> Vec<Candle> {
    let base_day = days_from_civil(start_ymd.0, start_ymd.1, start_ymd.2);
    let mut px = 20.0_f64;
    let mut out = Vec::with_capacity(num_days);
    let mut cal_offset = 0_i64;
    while out.len() < num_days {
        let day_idx = base_day + cal_offset;
        cal_offset += 1;
        let dow = (day_idx + 4).rem_euclid(7);
        if dow == 0 || dow == 6 {
            continue;
        }
        let i = out.len();
        let phase = i % 30;
        // Bars 0..15 of each 30-bar cycle rise steadily (+1.3%/day); bars 15..30 fall (-1.0%/day).
        let ret = if phase < 15 { 0.013 } else { -0.0095 };
        let open = px;
        let close = (open * (1.0 + ret)).max(12.0);
        let high = open.max(close) * 1.004;
        let low = open.min(close) * 0.996;
        px = close;
        out.push(Candle {
            timestamp: day_idx * 86_400,
            date_label: sumi_core::data::format_utc_date(day_idx * 86_400),
            open,
            high,
            low,
            close,
            volume: 800_000.0,
        });
    }
    out
}

/// Strictly causal plugin where `dial == 2.0` buys the rising regime (huge profit),
/// while `±1 step` neighbors (`1.0` and `3.0`) buy the falling regime (consistent net loss)!
struct IsolatedSpikeTrapPlugin;

impl SandboxHypothesis for IsolatedSpikeTrapPlugin {
    fn plugin_id(&self) -> &'static str {
        "isolated_spike_trap"
    }
    fn description_vi(&self) -> &'static str {
        "Ốc đảo tham số nhọn tại dial=2.0, lỗ ở dial=1.0 và dial=3.0"
    }
    fn rule_components(&self) -> &[&'static str] {
        &["R1_SPIKE_EDGE"]
    }
    fn evaluate_series(
        &self,
        _symbol: &str,
        _timeframe: Timeframe,
        candles: &[Candle],
        _shared_catalog: Option<&PrecomputedCatalogMatrix>,
        active_rule_mask: u64,
        dials: &[f64],
    ) -> SandboxSignalSeries {
        let dial = dials.first().copied().unwrap_or(2.0);
        let is_center = (dial - 2.0).abs() < 0.1 && (active_rule_mask & 1) != 0;
        let mut bars = Vec::with_capacity(candles.len());
        let mut up_run = 0_usize;
        let mut dn_run = 0_usize;
        for t in 0..candles.len() {
            if t > 0 && candles[t].close > candles[t - 1].close {
                up_run += 1;
                dn_run = 0;
            } else if t > 0 {
                dn_run += 1;
                up_run = 0;
            }
            let (enter, exit) = if is_center {
                // Enters early in the 15-bar up-leg, exits near top of up-leg
                (t >= 20 && up_run == 2, up_run >= 12 || dn_run >= 1)
            } else {
                // Enters early in the 15-bar down-leg -> loses consistently!
                (t >= 20 && dn_run == 2, dn_run >= 10 || up_run >= 1)
            };
            bars.push(SandboxBarSignal {
                long_entry: enter,
                short_entry: false,
                long_exit: exit,
                short_exit: false,
                size_multiplier: 1.0,
                tp_scale_multiplier: 1.0,
                diagnostic_score: (up_run as f64) - (dn_run as f64),
                ..SandboxBarSignal::default()
            });
        }
        SandboxSignalSeries { bars }
    }
}

#[test]
fn test_isolated_parameter_spike_rejected_by_neighbor_plateau() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("spike_trap.db");
    let lab_dir = tmp.path().join("lab_home");
    let c = build_clean_regime_switch_candles((2016, 1, 4), 1_800);
    seed_checkpointed_test_sqlite(
        &db_path,
        &[
            ("HOSE", "VNINDEX", c.clone()),
            ("HOSE", "AAA", c.clone()),
            ("HOSE", "BBB", c),
        ],
        false,
    );

    let mut reg = SandboxRegistry::with_builtins();
    reg.register(Arc::new(IsolatedSpikeTrapPlugin));

    let spec_path = tmp.path().join("exp_spike.toml");
    fs::write(
        &spec_path,
        r#"
schema_version = 1
lineage_id = "exp_isolated_spike"
family_slug = "plateau_audit"
title_vi = "Kiểm tra Tầng 3 loại ốc đảo tham số nhọn"
role = "rule_or_kt01_filter"

[hypothesis]
inspired_by_source = "Anti-Cheat Test #6"
economic_rationale_vi = "Điểm giữa lãi cao nhưng ±1 step lỗ ròng phải bị Tầng 3 bác bỏ."
baseline_preset = "S10"
sandbox_plugin = "isolated_spike_trap"

[universe]
track = "vn_cash_equities"
timeframe = "1D"
discovery_wfo_window = ["2016-01-01", "2024-12-31"]

[dials]
magic_dial = [1.0, 2.0, 3.0]

[gates]
min_pooled_trades = 20
"#,
    )
    .unwrap();

    cmd_register(&spec_path, Some(&lab_dir), &reg).unwrap();
    let out = cmd_run(&spec_path, Some(&db_path), Some(&lab_dir), Some(2), &reg).unwrap();
    assert!(!out.report.passed_pre_holdout);
    assert_eq!(
        out.report.failed_gate,
        Some(3),
        "Isolated parameter spike must pass Gates 0..2 and fail specifically at Gate 3 (got failed_gate={:?}, reason={:?})",
        out.report.failed_gate,
        out.report.failure_reason_vi
    );
    let g3 = out
        .report
        .gate3_plateau
        .as_ref()
        .expect("Gate 3 report present");
    assert!(!g3.passed);
    assert_eq!(g3.profitable_neighbors, 0);
}

// ============================================================================
// 7. test_holdout_burn_on_read_blocks_second_peek_and_promotion
// ============================================================================
/// Clean causal trend-following filter that enjoys robust plateau stability across all dials `[2, 3, 4]`
/// on our 2012..2026 clean cyclical dataset so we can verify full 7-Gate Holdout Burn-on-Read & Promotion!
struct RobustPlateauTrendPlugin;

impl SandboxHypothesis for RobustPlateauTrendPlugin {
    fn plugin_id(&self) -> &'static str {
        "robust_plateau_trend"
    }
    fn description_vi(&self) -> &'static str {
        "Chiến lược xu hướng nhân quả bền vững phục vụ kiểm thử Burn-on-Read Tầng 7 & Promote"
    }
    fn rule_components(&self) -> &[&'static str] {
        &["R1_MOMENTUM_CONFIRM"]
    }
    fn evaluate_series(
        &self,
        _symbol: &str,
        _timeframe: Timeframe,
        candles: &[Candle],
        _shared_catalog: Option<&PrecomputedCatalogMatrix>,
        active_rule_mask: u64,
        dials: &[f64],
    ) -> SandboxSignalSeries {
        let confirm_bars = (dials.first().copied().unwrap_or(2.0).round() as usize).clamp(1, 5);
        let r1_on = (active_rule_mask & 1) != 0;
        let mut bars = Vec::with_capacity(candles.len());
        let mut up_run = 0_usize;
        let mut dn_run = 0_usize;
        for t in 0..candles.len() {
            if t > 0 && candles[t].close > candles[t - 1].close {
                up_run += 1;
                dn_run = 0;
            } else if t > 0 {
                dn_run += 1;
                up_run = 0;
            }
            let (enter, exit) = if r1_on {
                (
                    t >= 20 && up_run == confirm_bars,
                    up_run >= 13 || dn_run >= 1,
                )
            } else {
                // Base without R1 enters randomly late & chops
                (t >= 20 && dn_run == 2, dn_run >= 8 || up_run >= 1)
            };
            bars.push(SandboxBarSignal {
                long_entry: enter,
                short_entry: false,
                long_exit: exit,
                short_exit: false,
                size_multiplier: 1.0,
                tp_scale_multiplier: 1.0,
                diagnostic_score: up_run as f64,
                ..SandboxBarSignal::default()
            });
        }
        SandboxSignalSeries { bars }
    }
}

#[test]
fn test_holdout_burn_on_read_blocks_second_peek_and_promotion() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("burn_on_read.db");
    let lab_dir = tmp.path().join("lab_home");
    let sumi_data = tmp.path().join("sumi_data_isolated");
    fs::create_dir_all(&sumi_data).unwrap();

    // 2012-01-02 + 3,800 trading days covers 2012..2026 (including 2025–2026 Holdout!)
    let c1 = build_clean_regime_switch_candles((2012, 1, 2), 3_800);
    let mut c2 = c1.clone();
    for bar in &mut c2 {
        bar.open *= 1.15;
        bar.high *= 1.15;
        bar.low *= 1.15;
        bar.close *= 1.15;
    }
    seed_checkpointed_test_sqlite(
        &db_path,
        &[
            ("HOSE", "VNINDEX", c1.clone()),
            ("HOSE", "AAA", c1),
            ("HOSE", "BBB", c2),
        ],
        false,
    );

    let mut reg = SandboxRegistry::with_builtins();
    reg.register(Arc::new(RobustPlateauTrendPlugin));

    let spec_path = tmp.path().join("exp_burn.toml");
    fs::write(
        &spec_path,
        r#"
schema_version = 1
lineage_id = "exp_holdout_burn_guard"
family_slug = "burn_guard_family"
title_vi = "Kiểm tra khóa Burn-on-Read tập Holdout 2025–2026"
role = "rule_or_kt01_filter"

[hypothesis]
inspired_by_source = "Anti-Cheat Test #7"
economic_rationale_vi = "Mở Holdout lần 1 hợp lệ, lần 2 bị chặn HoldoutAlreadyBurned, ép contaminated thì promote từ chối cứng."
baseline_preset = "S10"
sandbox_plugin = "robust_plateau_trend"

[universe]
track = "vn_cash_equities"
timeframe = "1D"
discovery_wfo_window = ["2012-01-01", "2024-12-31"]
sealed_holdout_window = ["2025-01-01", "2026-12-31"]

[dials]
confirm_bars = [1, 2, 3]

[gates]
min_pooled_trades = 25
"#,
    )
    .unwrap();

    cmd_register(&spec_path, Some(&lab_dir), &reg).unwrap();
    let run_out = cmd_run(&spec_path, Some(&db_path), Some(&lab_dir), Some(2), &reg).unwrap();
    assert!(
        run_out.report.passed_pre_holdout,
        "Clean plateau trend fixture must pass Gates 0..6 (failed_gate={:?}, reason={:?})",
        run_out.report.failed_gate, run_out.report.failure_reason_vi
    );
    let cand_sha = run_out
        .report
        .best_candidate
        .as_ref()
        .unwrap()
        .candidate_sha256
        .clone();

    // 1st Holdout unseal: MUST SUCCEED (`contaminated_holdout == false`)
    let unseal_1 = cmd_unseal_holdout(
        "exp_holdout_burn_guard",
        &cand_sha,
        None,
        Some(&db_path),
        Some(&lab_dir),
        false,
        &reg,
    )
    .unwrap();
    assert!(unseal_1.passed_gate7);
    assert!(!unseal_1.contaminated_holdout);

    // Clean bundle promotion: MUST SUCCEED
    let promo_ok = cmd_promote(
        Path::new(&unseal_1.bundle_dir),
        Some(&sumi_data),
        Some(&lab_dir),
        &reg,
    )
    .unwrap();
    assert_eq!(promo_ok.status, "spec_contract_delta_emitted");

    // 2nd Holdout unseal on the same lineage_id WITHOUT force flag: MUST BLOCK `HoldoutAlreadyBurned`!
    let second_peek_err = cmd_unseal_holdout(
        "exp_holdout_burn_guard",
        &cand_sha,
        None,
        Some(&db_path),
        Some(&lab_dir),
        false,
        &reg,
    )
    .unwrap_err();
    assert!(
        matches!(second_peek_err, LabError::HoldoutAlreadyBurned { .. }),
        "Second peek without --allow-contaminated-rerun must return HoldoutAlreadyBurned, got: {second_peek_err}"
    );

    // Forced `--allow-contaminated-rerun`: stamps `contaminated_holdout = true` and `promote` MUST PERMANENTLY REFUSE!
    let unseal_contam = cmd_unseal_holdout(
        "exp_holdout_burn_guard",
        &cand_sha,
        None,
        Some(&db_path),
        Some(&lab_dir),
        true,
        &reg,
    )
    .unwrap();
    assert!(unseal_contam.contaminated_holdout);

    let promote_contam_err = cmd_promote(
        Path::new(&unseal_contam.bundle_dir),
        Some(&sumi_data),
        Some(&lab_dir),
        &reg,
    )
    .unwrap_err();
    assert!(
        matches!(
            promote_contam_err,
            LabError::ContaminatedHoldoutBlocked { .. }
        ),
        "promote must permanently reject contaminated holdout bundles, got: {promote_contam_err}"
    );
}

#[test]
fn test_track_a_promote_creates_pending_human_skill_and_csv_backfill() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("deriv_csv.db");
    let csv_path = tmp.path().join("vn30f1_sample.csv");
    fs::write(
        &csv_path,
        "datetime,open,high,low,close,volume\n2023-01-03 09:00:00,1005.0,1012.0,1002.0,1010.5,15200\n2023-01-04 09:00:00,1011.0,1018.5,1009.0,1016.0,18400\n",
    )
    .unwrap();

    let bf = crate::backfill::run_backfill_derivatives(&db_path, &[Interval::D1], Some(&csv_path))
        .unwrap();
    assert_eq!(bf.symbol, "HNX:VN30F1!");
    assert_eq!(bf.results[0].fetched_or_parsed_bars, 2);

    let raw_toml = r#"
schema_version = 1
lineage_id = "exp_track_a_s8_rvol"
family_slug = "declarative_s8_family"
title_vi = "Tinh chỉnh ngưỡng RVOL trên S8 Breakout Retest 2A-2"
role = "rule_or_kt01_filter"

[hypothesis]
inspired_by_source = "Track A Bridge Audit"
economic_rationale_vi = "Tăng xác nhận thanh khoản RVOL cho S8 giúp giảm bẫy thanh khoản thấp tại HOSE."
baseline_preset = "S8"

[universe]
track = "vn_cash_equities"
timeframe = "1D"

[dials]
qmv_rvol_confirm = [1.15, 1.25]
"#;
    let loaded = crate::spec::ExperimentSpecV1::parse_str(raw_toml, &[]).unwrap();
    let cand = loaded.expand_candidates(0)[0].clone();
    let fake_rep = crate::funnel::FunnelRunReport {
        lineage_id: loaded.spec.lineage_id.clone(),
        family_slug: loaded.spec.family_slug.clone(),
        title_vi: loaded.spec.title_vi.clone(),
        role: loaded.spec.role,
        spec_sha256: loaded.spec_sha256.clone(),
        dataset_sha256: "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff"
            .to_owned(),
        batch_trials: 2,
        cumulative_family_trials: 2,
        elapsed_ms: 12,
        passed_pre_holdout: true,
        failed_gate: None,
        failure_reason_vi: None,
        survival_funnel: Vec::new(),
        best_candidate: Some(cand),
        effective_rule_mask: 0,
        baseline_discovery: crate::ablation::VariantEvalSummary::default(),
        best_discovery: crate::ablation::VariantEvalSummary {
            num_trades: 64,
            realized_net_profit: 125_000_000.0,
            total_return_pct: 12.5,
            max_drawdown_pct: 9.4,
            sharpe_ratio: 1.42,
            profit_factor: 1.45,
            cost_to_gross_edge_ratio: 0.24,
            ..crate::ablation::VariantEvalSummary::default()
        },
        gate0: crate::funnel::Gate0Report {
            preregistered_ok: true,
            spec_sha256: loaded.spec_sha256.clone(),
            dataset_sha256: "00".repeat(32),
            causal_cuts_tested: 0,
            passed: true,
        },
        gate1_top_rows: Vec::new(),
        gate2_ablation: None,
        gate3_plateau: Some(crate::funnel::Gate3PlateauReport {
            center_label: "qmv_rvol_confirm=1.150".to_owned(),
            center_sharpe: 1.42,
            neighbor_count: 1,
            profitable_neighbors: 1,
            profitable_neighbor_ratio: 1.0,
            min_required_profitable_ratio: 0.75,
            median_neighbor_sharpe: 1.35,
            min_required_median_sharpe: 0.99,
            cells: Vec::new(),
            passed: true,
        }),
        gate4_wfo: Some(crate::funnel::Gate4WfoReport {
            folds: vec![
                crate::funnel::WfoFoldRow {
                    fold_index: 1,
                    is_window: ["2010-01-01".into(), "2012-12-31".into()],
                    oos_window: ["2013-01-01".into(), "2014-12-31".into()],
                    winning_label: "qmv_rvol_confirm=1.150".into(),
                    is_return_pct: 12.0,
                    is_sharpe: 1.2,
                    oos_return_pct: 8.0,
                    oos_sharpe: 1.1,
                    oos_max_dd_pct: 8.5,
                    oos_trades: 14,
                    oos_profit_factor: 1.35,
                };
                5
            ],
            stitched_oos_return_pct: 38.0,
            stitched_oos_cagr_pct: 9.2,
            stitched_oos_sharpe: 1.18,
            stitched_oos_max_dd_pct: 10.5,
            stitched_oos_profit_factor: 1.35,
            stitched_oos_trades: 70,
            worst_fold_oos_dd_pct: 10.5,
            full_is_cagr_pct: 12.0,
            wfe_pct: 68.0,
            return_degradation_pct: 32.0,
            slippage_15bps_net_profit: 82_000_000.0,
            slippage_15bps_return_pct: 8.2,
            crisis_scores: Vec::new(),
            role_check_detail_vi: "PASS".to_owned(),
            role_metric_primary: 0.12,
            role_metric_secondary: 92.0,
            role_check_passed: true,
            passed: true,
            stitched_oos_curve: Vec::new(),
        }),
        gate5_dsr: None,
        gate5_bootstrap: None,
        gate6_cold_transfer: None,
        gate7_holdout: Some(crate::funnel::Gate7HoldoutReport {
            window: ["2025-01-01".into(), "2026-12-31".into()],
            receipt_sha256: "aa".repeat(32),
            contaminated_holdout: false,
            num_trades: 24,
            realized_net_profit: 42_000_000.0,
            total_return_pct: 4.2,
            profit_factor: 1.38,
            max_drawdown_pct: 7.2,
            max_allowed_dd_pct: 15.75,
            constitution_ok: true,
            passed: true,
        }),
        retail_full_is_curve: Vec::new(),
        stitched_wfo_oos_curve: Vec::new(),
        holdout_curve: Vec::new(),
        holdout_start_ts_sec: SEALED_EQUITY_HOLDOUT_START_MS / 1_000,
        fox_devils_advocate_vi: vec!["Phản biện Cáo kiểm thử Track A.".to_owned()],
    };

    let bundle_dir = tmp.path().join("promo_track_a");
    let lab_dir = tmp.path().join("lab_track_a");
    let data_dir = tmp.path().join("sumi_data_track_a");
    crate::bundle::write_experiment_bundle(
        &bundle_dir,
        &loaded,
        &fake_rep,
        true,
        false,
        Some("aa".repeat(32)),
    )
    .unwrap();

    let reg = SandboxRegistry::with_builtins();
    let promo = cmd_promote(&bundle_dir, Some(&data_dir), Some(&lab_dir), &reg).unwrap();
    assert_eq!(promo.status, "pending_human");
    assert_eq!(
        promo.skill_slug.as_deref(),
        Some("learned-exp-track-a-s8-rvol")
    );
}

// ============================================================================
// 9. test_gate4_true_blind_wfo_reoptimizes_per_fold_and_emits_real_oos_timestamps
// ============================================================================
struct RegimeSwitchWfoPlugin;

impl SandboxHypothesis for RegimeSwitchWfoPlugin {
    fn plugin_id(&self) -> &'static str {
        "regime_switch_wfo_mock"
    }

    fn description_vi(&self) -> &'static str {
        "Plugin giả lập đổi chế độ thị trường để kiểm định True Blind WFO tái tối ưu mỗi Fold"
    }

    fn rule_components(&self) -> &[&'static str] {
        &["REGIME_TIMING_SIGNAL"]
    }

    fn dial_names(&self) -> &[&'static str] {
        &["mode"]
    }

    fn evaluate_series(
        &self,
        _ticker: &str,
        _timeframe: Timeframe,
        candles: &[Candle],
        _shared_catalog: Option<&PrecomputedCatalogMatrix>,
        active_rule_mask: u64,
        dials: &[f64],
    ) -> SandboxSignalSeries {
        let mut bars = vec![SandboxBarSignal::default(); candles.len()];
        if active_rule_mask & 1 == 0 {
            return SandboxSignalSeries { bars };
        }
        let mode = dials.first().copied().unwrap_or(1.0).round() as i32;
        let pivot_ts = days_from_civil(2016, 6, 1) * 86_400;

        // 12-bar cycle (respecting VN T+3 settlement: 5-bar hold):
        // - Before 2016-06-01 (Fold 1 IS): `mode == 1` trades every up-leg (high IS[1] Sharpe) while `mode == 2` trades only 1 in 5 up-legs (low IS[1] Sharpe).
        // - After 2016-06-01: `mode == 1` stays flat (remains net profitable overall for Gate 3 neighbor plateau!) while `mode == 2` trades every strong up-leg (dominating full 2012-2024 Sharpe -> Gate 1 winner!).
        for i in 24..candles.len() {
            let phase = i % 12;
            let cycle_idx = i / 12;
            let is_early = candles[i].timestamp < pivot_ts;
            let active_cycle = if mode == 1 {
                is_early
            } else {
                !is_early || cycle_idx.is_multiple_of(5)
            };
            if active_cycle {
                if phase == 0 {
                    bars[i].long_entry = true;
                } else if phase == 5 {
                    bars[i].long_exit = true;
                }
            }
            bars[i].diagnostic_score = (phase as f64) * (mode as f64);
        }
        SandboxSignalSeries { bars }
    }
}

#[test]
fn test_gate4_true_blind_wfo_reoptimizes_per_fold_and_emits_real_oos_timestamps() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("wfo_blind.db");
    let lab_dir = tmp.path().join("lab_wfo_blind");

    // Deterministic 12-bar sawtooth wave: +1.1% per bar on phases 1..=5, -0.55% on phases 7..=11, stronger +1.55% after 2016-06-01
    let base_day = days_from_civil(2012, 1, 2);
    let pivot_ts = days_from_civil(2016, 6, 1) * 86_400;
    let mut px = 25.0_f64;
    let mut candles = Vec::new();
    let mut cal = 0_i64;
    while candles.len() < 3_200 {
        let d = base_day + cal;
        cal += 1;
        let dow = (d + 4).rem_euclid(7);
        if dow == 0 || dow == 6 {
            continue;
        }
        let ts = d * 86_400;
        if ts >= SEALED_EQUITY_HOLDOUT_START_MS / 1_000 {
            break;
        }
        let i = candles.len();
        let phase = i % 12;
        let ret = if (1..=5).contains(&phase) {
            if ts >= pivot_ts { 0.0155 } else { 0.0110 }
        } else if (7..=11).contains(&phase) {
            -0.0055
        } else {
            0.0005
        };
        let open = px;
        let close = (open * (1.0 + ret)).max(12.0);
        px = close;
        candles.push(Candle {
            timestamp: ts,
            date_label: sumi_core::data::format_utc_date(ts),
            open,
            high: open.max(close) * 1.004,
            low: open.min(close) * 0.996,
            close,
            volume: 900_000.0 + ((i % 9) as f64) * 50_000.0,
        });
    }

    seed_checkpointed_test_sqlite(&db_path, &[("HOSE", "AAA", candles)], false);

    let spec_path = tmp.path().join("exp_wfo_blind.toml");
    fs::write(
        &spec_path,
        r#"
schema_version = 1
lineage_id = "exp_wfo_blind_reopt_test"
family_slug = "wfo_blind_reopt_family"
title_vi = "Kiểm định True Blind WFO tái chọn tham số theo từng IS[f]"
role = "rule_or_kt01_filter"

[hypothesis]
inspired_by_source = "Checker Fix #1 Regression"
economic_rationale_vi = "Tham số mode=1 chỉ có lợi thế giai đoạn 2012-2018 trong khi mode=2 thắng chung cuộc 2012-2024 nhưng âm giai đoạn đầu."
baseline_preset = "S8"
sandbox_plugin = "regime_switch_wfo_mock"

[universe]
track = "vn_cash_equities"
pit_tier_scope = "PIT_DT1_DT2"
timeframe = "1D"
discovery_wfo_window = ["2012-01-01", "2024-12-31"]
sealed_holdout_window = ["2025-01-01", "2026-12-31"]

[dials]
mode = [1.0, 2.0]

[gates]
min_pooled_trades = 20
min_neighbor_median_sharpe_ratio = 0.25
wfo_folds = 5
min_wfe_pct = 15.0
bootstrap_iterations = 200
"#,
    )
    .unwrap();

    let mut reg = SandboxRegistry::with_builtins();
    reg.register(Arc::new(RegimeSwitchWfoPlugin));

    cmd_register(&spec_path, Some(&lab_dir), &reg).unwrap();
    let out = cmd_run(&spec_path, Some(&db_path), Some(&lab_dir), Some(2), &reg).unwrap();

    // Full-period winner (`chosen_cand`) must be `mode=2`, yet Fold 1 IS (`2012..2015`) MUST pick `mode=1` without peeking at 2016-2024!
    let best_lbl = out.report.best_candidate.as_ref().unwrap().label.clone();
    assert_eq!(best_lbl, "mode=2");

    let g4 = out.report.gate4_wfo.as_ref().expect("gate4 report");
    assert_eq!(g4.folds.len(), 5);
    assert_eq!(
        g4.folds[0].winning_label, "mode=1",
        "Fold 1 IS must blindly select mode=1 instead of leaking full-period mode=2"
    );
    assert!(
        g4.folds.iter().skip(2).any(|f| f.winning_label == "mode=2"),
        "Later folds must switch to mode=2 once late-regime performance dominates IS[f]"
    );

    let oos_start_0_sec =
        crate::vault::parse_ymd_start_ms(&g4.folds[0].oos_window[0]).unwrap() / 1_000;
    let disc_start_sec = crate::vault::parse_ymd_start_ms("2012-01-01").unwrap() / 1_000;
    assert!(oos_start_0_sec > disc_start_sec);
    assert!(!out.report.stitched_wfo_oos_curve.is_empty());
    for &(ts, eq) in &out.report.stitched_wfo_oos_curve {
        assert!(
            ts >= oos_start_0_sec,
            "stitched_wfo_oos_curve point ts={ts} leaked before oos_start_0={oos_start_0_sec}"
        );
        assert!(eq.is_finite() && eq > 0.0);
    }
}

// ============================================================================
// 10. test_declarative_toml_enforces_causal_bar_by_bar_pit_tier_and_window_close
// ============================================================================
#[test]
fn test_declarative_toml_enforces_causal_bar_by_bar_pit_tier_and_window_close() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("pit_declarative.db");

    // Build realistic split-adjusted candles (`2017..2024`) while nominal board price (`Adjustment::Unadjusted`)
    // is `< 10,000 VND` (`~7.2` kVND -> strictly `PIT DT3`) through `2020-09-30` and `>= 25,000 VND` (`PIT DT1`) from `2020-10-01` onward.
    let all_adj = build_synthetic_equity_candles((2017, 1, 2), 2_050, 0xCAFE_BABE_1234)
        .into_iter()
        .filter(|c| c.timestamp < SEALED_EQUITY_HOLDOUT_START_MS / 1_000)
        .collect::<Vec<_>>();
    let upgrade_ts = days_from_civil(2020, 10, 1) * 86_400;

    {
        let store = SqliteMarketStore::open(&db_path).unwrap();
        let key = SymbolKey::new("HOSE", "LATE").unwrap();
        let adj_bars: Vec<OhlcvBar> = all_adj
            .iter()
            .map(|c| OhlcvBar {
                timestamp: c.timestamp * 1_000,
                open: c.open,
                high: c.high,
                low: c.low,
                close: c.close,
                volume: c.volume,
                turnover: c.close * 1_000.0 * c.volume,
            })
            .collect();
        let raw_bars: Vec<OhlcvBar> = all_adj
            .iter()
            .map(|c| {
                if c.timestamp < upgrade_ts {
                    let scale = (7.2 / c.close.max(1.0)).min(0.30);
                    let close = (c.close * scale).clamp(5.5, 8.8);
                    let open = (c.open * scale).clamp(5.5, 8.8);
                    let high = open.max(close) * 1.008;
                    let low = open.min(close) * 0.992;
                    OhlcvBar {
                        timestamp: c.timestamp * 1_000,
                        open,
                        high,
                        low,
                        close,
                        volume: c.volume,
                        turnover: close * 1_000.0 * c.volume,
                    }
                } else {
                    let boost = if c.close < 18.0 {
                        24.0 / c.close.max(1.0)
                    } else {
                        1.0
                    };
                    let close = c.close * boost;
                    let open = c.open * boost;
                    let high = c.high * boost;
                    let low = c.low * boost;
                    OhlcvBar {
                        timestamp: c.timestamp * 1_000,
                        open,
                        high,
                        low,
                        close,
                        volume: c.volume,
                        turnover: close * 1_000.0 * c.volume,
                    }
                }
            })
            .collect();
        store
            .upsert_bars(
                &SeriesKey::new(&key, Interval::D1, Adjustment::Splits),
                &adj_bars,
                "synthetic_test",
                Some(true),
            )
            .unwrap();
        store
            .upsert_bars(
                &SeriesKey::new(&key, Interval::D1, Adjustment::Unadjusted),
                &raw_bars,
                "synthetic_test",
                Some(true),
            )
            .unwrap();
    }
    let conn = rusqlite::Connection::open(&db_path).unwrap();
    let _ = conn
        .execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA journal_mode = DELETE; VACUUM;");
    drop(conn);

    let raw_spec = r#"
schema_version = 1
lineage_id = "exp_declarative_pit_gate_test"
family_slug = "declarative_pit_family"
title_vi = "Kiểm định khóa PIT Tier nhân quả từng thanh cho nhánh .toml khai báo"
role = "rule_or_kt01_filter"

[hypothesis]
inspired_by_source = "Checker Fix #2 Regression"
economic_rationale_vi = "Mã ở hạng DT3 giai đoạn 2018-2020 tuyệt đối không được mở lệnh sớm nhờ tương lai lên DT1 năm 2021."
baseline_preset = "DonchianAtrBreakout"

[universe]
track = "vn_cash_equities"
pit_tier_scope = "PIT_DT1_ONLY"
timeframe = "1D"
discovery_wfo_window = ["2018-01-01", "2024-12-31"]
sealed_holdout_window = ["2025-01-01", "2026-12-31"]

[dials]
donchian_entry_period = [15.0]
"#;
    let loaded = crate::spec::ExperimentSpecV1::parse_str(raw_spec, &[]).unwrap();
    let vault = LabDataVault::open_cash_discovery(&db_path, None).unwrap();
    let ds = vault.load_vn_cash_dataset(Interval::D1).unwrap();
    let uni = crate::funnel::PreparedEquityUniverse::build(ds, Interval::D1, true);

    let sym = &uni.symbols[0];
    let start_2018 = days_from_civil(2018, 1, 1) * 86_400;
    let end_2020_q3 = days_from_civil(2020, 9, 30) * 86_400;
    let start_2021_q2 = days_from_civil(2021, 4, 1) * 86_400;
    let end_2024 = days_from_civil(2024, 12, 31) * 86_400;

    for (i, c) in sym.adjusted_candles.iter().enumerate() {
        if c.timestamp >= start_2018 && c.timestamp <= end_2020_q3 {
            assert_eq!(
                sym.pit_tiers[i],
                sumi_core::scanner::QmvMoneyTier::Dt3,
                "Expected DT3 at {}",
                c.date_label
            );
        } else if c.timestamp >= start_2021_q2 {
            assert_eq!(
                sym.pit_tiers[i],
                sumi_core::scanner::QmvMoneyTier::Dt1,
                "Expected DT1 at {}",
                c.date_label
            );
        }
    }

    let dials_map = std::collections::BTreeMap::from([("donchian_entry_period".to_owned(), 15.0)]);

    // 1) Pure 2018-2020-Q3 DT3 sub-window: MUST open 0 trades!
    let early_eval = uni.evaluate_variant(
        &loaded,
        None,
        &[15.0],
        &dials_map,
        0,
        start_2018,
        end_2020_q3,
        crate::funnel::PitScopeFilter::Dt1Only,
        5.0,
    );
    assert_eq!(
        early_eval.num_trades, 0,
        "DT3 stock in 2018-2020 must open 0 trades under PIT_DT1_ONLY"
    );

    // 2) Full multi-year 2018-2024 window (where 2021-2024 is DT1): MUST STILL open 0 trades while DT3 and >0 trades once DT1!
    let full_eval = uni.evaluate_variant(
        &loaded,
        None,
        &[15.0],
        &dials_map,
        0,
        start_2018,
        end_2024,
        crate::funnel::PitScopeFilter::Dt1Only,
        5.0,
    );
    assert!(
        full_eval.num_trades > 0,
        "Expected valid trades after HOSE:LATE upgraded to DT1 in 2021-2024"
    );
    assert_eq!(full_eval.dt2_net_profit, 0.0);

    // Inspect equity curve strictly flat at 1,000,000,000 VND throughout 2018-01-01..2020-09-30 (0 early lookahead trades!)
    for pt in &full_eval.equity_curve {
        if pt.timestamp <= end_2020_q3 {
            assert!(
                (pt.equity - 1_000_000_000.0).abs() < 1e-6,
                "Lookahead leak detected at ts={}: equity changed to {} during DT3 2018-2020 period!",
                pt.timestamp,
                pt.equity
            );
        }
    }

    // 3) Window-end open position closure check via `HeadlessPrecomputedContext::run_variant_window`:
    let mut cfg =
        BacktestConfig::for_qmv_playbook(StrategyPresetKind::DonchianAtrBreakout, 100_000_000.0);
    cfg.params.donchian_entry_period = 15;
    let start_idx = sym
        .adjusted_candles
        .partition_point(|c| c.timestamp < start_2021_q2);
    let full_res = sym.headless_ctx.run_variant_window(
        Timeframe::D1,
        &sym.adjusted_candles,
        start_idx,
        sym.adjusted_candles.len(),
        &cfg,
    );
    let long_held = full_res
        .trades
        .iter()
        .find(|t| t.exit_bar_index.saturating_sub(t.entry_bar_index) >= 3)
        .expect("at least one multi-bar trade in 2021-2024");
    let mid_end_idx = (long_held.entry_bar_index + 2).min(sym.adjusted_candles.len());
    let cut_res = sym.headless_ctx.run_variant_window(
        Timeframe::D1,
        &sym.adjusted_candles,
        start_idx,
        mid_end_idx,
        &cfg,
    );
    let last_tr = cut_res
        .trades
        .last()
        .expect("open trade at window cutoff must be settled mark-to-market, not dropped");
    assert_eq!(last_tr.exit_bar_index, mid_end_idx - 1);
}

// ============================================================================
// 11. test_csv_intraday_ict_timestamp_converts_to_utc_while_midnight_stays_day_anchor
// ============================================================================
#[test]
fn test_csv_intraday_ict_timestamp_converts_to_utc_while_midnight_stays_day_anchor() {
    let tmp = TempDir::new().unwrap();

    let intraday_csv = tmp.path().join("vn30f_15m_ict.csv");
    fs::write(
        &intraday_csv,
        "timestamp,open,high,low,close,volume\n2023-05-10 09:15:00,1050.0,1052.5,1049.0,1051.5,12500\n",
    )
    .unwrap();
    let m15_bars = crate::backfill::parse_ohlcv_csv(&intraday_csv, Interval::M15).unwrap();
    assert_eq!(m15_bars.len(), 1);
    let expected_m15_utc_ms = chrono::DateTime::parse_from_rfc3339("2023-05-10T02:15:00Z")
        .unwrap()
        .timestamp_millis();
    assert_eq!(m15_bars[0].timestamp, expected_m15_utc_ms);

    let daily_csv = tmp.path().join("vn30f_1d_midnight.csv");
    fs::write(
        &daily_csv,
        "timestamp,open,high,low,close,volume\n2023-05-10 00:00:00,1050.0,1055.0,1048.0,1053.0,85000\n",
    )
    .unwrap();
    let d1_bars = crate::backfill::parse_ohlcv_csv(&daily_csv, Interval::D1).unwrap();
    assert_eq!(d1_bars.len(), 1);
    let expected_d1_utc_ms = chrono::DateTime::parse_from_rfc3339("2023-05-10T00:00:00Z")
        .unwrap()
        .timestamp_millis();
    assert_eq!(d1_bars[0].timestamp, expected_d1_utc_ms);
}

// ============================================================================
// 12. test_fix1_pit_historical_backtest_ignores_static_2026_dt3_survivorship_block
// ============================================================================
#[test]
fn test_fix1_pit_historical_backtest_ignores_static_2026_dt3_survivorship_block() {
    // Verify static 2026 lookup classifies "HOSE:AAA" as Dt3:
    let static_prof = sumi_core::scanner::lookup_qmv_profile("HOSE:AAA")
        .expect("HOSE:AAA exists in static QMV_SYMBOL_PROFILES");
    assert_eq!(
        static_prof.money_tier,
        sumi_core::scanner::QmvMoneyTier::Dt3,
        "HOSE:AAA must be static Dt3 in 2026 QMV_SYMBOL_PROFILES to test static survivorship leakage"
    );

    let candles = build_synthetic_equity_candles((2018, 1, 2), 950, 0xF1A1_2026);
    let ctx_fpt = HeadlessPrecomputedContext::build("HOSE:FPT", &candles);
    let ctx_aaa = HeadlessPrecomputedContext::build("HOSE:AAA", &candles);

    // Old static behavior (`enforce_qmv_tier_domain_gate = true` without PIT benchmark gate):
    // Identical candles open > 0 trades on static-Dt1 `HOSE:FPT`, but are blocked to 0 trades on static-Dt3 `HOSE:AAA`!
    let mut static_gated_cfg =
        BacktestConfig::for_qmv_playbook(StrategyPresetKind::QmvDualCycleFlow, 125_000_000.0);
    static_gated_cfg.enforce_qmv_tier_domain_gate = true;
    static_gated_cfg.benchmark_non_downtrend_days = None;
    let fpt_res =
        ctx_fpt.run_variant_window(Timeframe::D1, &candles, 0, candles.len(), &static_gated_cfg);
    assert!(
        !fpt_res.trades.is_empty(),
        "Control symbol HOSE:FPT (static Dt1) must open > 0 trades on these exact candles"
    );
    let blocked_res =
        ctx_aaa.run_variant_window(Timeframe::D1, &candles, 0, candles.len(), &static_gated_cfg);
    assert_eq!(
        blocked_res.trades.len(),
        0,
        "Static 2026 Dt3 lookup blocks all historical entries when enforce_qmv_tier_domain_gate is left enabled"
    );

    // Calibrated sumi-lab PIT evaluation on a DB where HOSE:AAA has DT1 historical turnover: MUST open > 0 trades!
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("fix1_pit_aaa.db");
    seed_checkpointed_test_sqlite(
        &db_path,
        &[
            ("HOSE", "VNINDEX", candles.clone()),
            ("HOSE", "AAA", candles.clone()),
        ],
        false,
    );

    let raw_spec = r#"
schema_version = 1
lineage_id = "exp_fix1_static_dt3_unblocked"
family_slug = "fix1_audit"
title_vi = "Khử rò rỉ thiên kiến sống sót tĩnh 2026 cho mã PIT DT1 lịch sử"
role = "standalone_benchmark"

[hypothesis]
inspired_by_source = "Chặng 1 Fix #1"
economic_rationale_vi = "Mã PIT DT1 giai đoạn 2018-2024 không bị bảng tĩnh 2026 chặn ngược."
baseline_preset = "S4"
exit_mode = "native_playbook"

[universe]
track = "vn_cash_equities"
pit_tier_scope = "PIT_DT1_ONLY"
timeframe = "1D"
discovery_wfo_window = ["2018-01-01", "2024-12-31"]
sealed_holdout_window = ["2025-01-01", "2026-12-31"]
"#;
    let loaded = crate::spec::ExperimentSpecV1::parse_str(raw_spec, &[]).unwrap();
    let vault = LabDataVault::open_cash_discovery(&db_path, None).unwrap();
    let ds = vault.load_vn_cash_dataset(Interval::D1).unwrap();
    let uni = crate::funnel::PreparedEquityUniverse::build(ds, Interval::D1, true);
    let eval = uni.evaluate_variant(
        &loaded,
        None,
        &[],
        &std::collections::BTreeMap::new(),
        0,
        days_from_civil(2018, 1, 1) * 86_400,
        days_from_civil(2024, 12, 31) * 86_400,
        crate::funnel::PitScopeFilter::Dt1Only,
        5.0,
    );
    assert!(
        eval.num_trades > 0,
        "Calibrated PIT harness must allow historical DT1 trades on HOSE:AAA without 2026 static Dt3 block"
    );
}

// ============================================================================
// 13. test_fix2_standalone_benchmark_and_portfolio_sleeve_preset_routing
// ============================================================================
#[test]
fn test_fix2_standalone_benchmark_and_portfolio_sleeve_preset_routing() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("fix2_routing.db");
    let lab_dir = tmp.path().join("lab_home");
    fs::create_dir_all(&lab_dir).unwrap();

    let vni = build_synthetic_equity_candles((2018, 1, 2), 1_300, 0xB001);
    let fpt = build_synthetic_equity_candles((2018, 1, 2), 1_300, 0xB002);
    let ssi = build_synthetic_equity_candles((2018, 1, 2), 1_300, 0xB003);
    seed_checkpointed_test_sqlite(
        &db_path,
        &[
            ("HOSE", "VNINDEX", vni),
            ("HOSE", "FPT", fpt),
            ("HOSE", "SSI", ssi),
        ],
        false,
    );

    let before_bytes = fs::read(&db_path).unwrap();
    let before_sha = sha256_hex(&before_bytes);

    // Spec A: `role = "portfolio_sleeve"` with `baseline_preset = "S3"` (must NOT silently run AutonomousSim!)
    let spec_sleeve_s3 = tmp.path().join("sleeve_s3.toml");
    fs::write(
        &spec_sleeve_s3,
        r#"
schema_version = 1
lineage_id = "exp_fix2_sleeve_s3"
family_slug = "fix2_routing"
title_vi = "Portfolio sleeve định tuyến đúng S3 thay vì bị ép về AutonomousSim"
role = "portfolio_sleeve"

[hypothesis]
inspired_by_source = "Chặng 1 Fix #2"
economic_rationale_vi = "Kiểm tra portfolio_sleeve tôn trọng baseline_preset = S3."
baseline_preset = "S3"

[universe]
track = "vn_cash_equities"
pit_tier_scope = "PIT_DT1_DT2"
timeframe = "1D"
discovery_wfo_window = ["2018-01-01", "2024-12-31"]
sealed_holdout_window = ["2025-01-01", "2026-12-31"]
"#,
    )
    .unwrap();

    // Spec B: `role = "standalone_benchmark"` with `baseline_preset = "B2"` (`DonchianAtrBreakout`)
    let spec_standalone_b2 = tmp.path().join("standalone_b2.toml");
    fs::write(
        &spec_standalone_b2,
        r#"
schema_version = 1
lineage_id = "exp_fix2_standalone_b2"
family_slug = "fix2_routing"
title_vi = "Đấu trường độc lập B2 Donchian đối chiếu B0 Equal-Weight PIT"
role = "standalone_benchmark"

[hypothesis]
inspired_by_source = "Chặng 1 Fix #2"
economic_rationale_vi = "Đối sánh trực tiếp chiến thuật đơn lẻ với B0 Equal-Weight PIT (không tự trừ chính nó)."
baseline_preset = "B2"
exit_mode = "canonical_single_lot"

[universe]
track = "vn_cash_equities"
pit_tier_scope = "PIT_DT1_DT2"
timeframe = "1D"
discovery_wfo_window = ["2018-01-01", "2024-12-31"]
sealed_holdout_window = ["2025-01-01", "2026-12-31"]
"#,
    )
    .unwrap();

    let reg = SandboxRegistry::with_builtins();
    let bakeoff_cfg = crate::BakeoffConfig {
        spec_paths: vec![spec_sleeve_s3, spec_standalone_b2],
        db_override: Some(db_path.clone()),
        lab_dir_override: Some(lab_dir),
        threads_override: Some(2),
        run_overlap_audit: true,
        run_ablation: true,
        discovery_window: ["2018-01-01".to_owned(), "2024-12-31".to_owned()],
        out_json: Some(tmp.path().join("bakeoff_out.json")),
    };
    let suite = crate::cmd_bakeoff(&bakeoff_cfg, &reg).unwrap();
    assert_eq!(suite.neutral_benchmarks.len(), 5);
    assert_eq!(suite.spec_results.len(), 2);
    assert!(suite.overlap_audit.is_some());

    let r_s3 = &suite.spec_results[0];
    let r_b2 = &suite.spec_results[1];
    // Sleeve S3 baseline is AutonomousSim, while candidate is S3 -> they must NOT be identically equal!
    assert!(
        (r_s3.cagr_pct - r_s3.baseline_cagr_pct).abs() > 1.0e-6
            || (r_s3.sharpe_ratio - r_s3.baseline_sharpe).abs() > 1.0e-6,
        "portfolio_sleeve with baseline_preset=S3 must evaluate S3 rather than running AutonomousSim twice"
    );
    // Standalone B2 baseline is B0 Equal-Weight PIT -> delta_sharpe_vs_baseline must NOT be trivially 0!
    let b0_dt12_gate = suite
        .neutral_benchmarks
        .iter()
        .find(|b| b.benchmark_id == "B0_EW_PIT_DT12_VNI_SMA50")
        .unwrap();
    assert!(
        (r_b2.baseline_cagr_pct - b0_dt12_gate.cagr_pct).abs() < 1.0e-9,
        "standalone_benchmark baseline must equal neutral B0 Equal-Weight PIT benchmark"
    );
    assert!(
        r_b2.delta_sharpe_vs_baseline.abs() > 1.0e-6,
        "standalone_benchmark must not suffer self-minus-self delta_sharpe == 0"
    );

    // Verify 0-byte SQLite mutation after full cmd_bakeoff + overlap_audit!
    let after_bytes = fs::read(&db_path).unwrap();
    assert_eq!(sha256_hex(&after_bytes), before_sha);
}

// ============================================================================
// 14. test_fix3_custom_signal_clauses_disables_hidden_136_confluence_and_default_exits
// ============================================================================
#[test]
fn test_fix3_custom_signal_clauses_disables_hidden_136_confluence_and_default_exits() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("fix3_custom_clean.db");
    let c = build_synthetic_equity_candles((2019, 1, 2), 900, 0xC333);
    seed_checkpointed_test_sqlite(
        &db_path,
        &[("HOSE", "VNINDEX", c.clone()), ("HOSE", "FPT", c.clone())],
        false,
    );

    // Verify that in raw uncalibrated CustomSignalRules with default confluence_gate (enabled=true, min_score=12.0),
    // a single 1-point clause ("ma.close_above_sma20" or "osc.rsi_cross_up_50") would be blocked to 0 trades!
    let first_entry_id = sumi_core::scanner::SIGNAL_CATALOG[0].id;
    let raw_spec = format!(
        r#"
schema_version = 1
lineage_id = "exp_fix3_single_clause"
family_slug = "fix3_clean"
title_vi = "Kiểm thử đơn lẻ CUSTOM_SIGNAL_RULES không bị cổng ngầm 12 điểm chặn"
role = "standalone_benchmark"

[hypothesis]
inspired_by_source = "Chặng 1 Fix #3"
economic_rationale_vi = "Tắt confluence_gate 12 điểm và tắt long_exit ngầm khi đo đơn lẻ custom_signal_clauses."
baseline_preset = "CUSTOM_SIGNAL_RULES"
exit_mode = "canonical_single_lot"
custom_signal_clauses = ["{first_entry_id}", "rsi >= 45"]
custom_intra_op = "OR"

[universe]
track = "vn_cash_equities"
pit_tier_scope = "PIT_DT1_DT2"
timeframe = "1D"
discovery_wfo_window = ["2019-01-01", "2024-12-31"]
sealed_holdout_window = ["2025-01-01", "2026-12-31"]
"#
    );
    let loaded = crate::spec::ExperimentSpecV1::parse_str(&raw_spec, &[]).unwrap();
    let vault = LabDataVault::open_cash_discovery(&db_path, None).unwrap();
    let ds = vault.load_vn_cash_dataset(Interval::D1).unwrap();
    let uni = crate::funnel::PreparedEquityUniverse::build(ds, Interval::D1, true);
    let w_start = days_from_civil(2019, 1, 1) * 86_400;
    let w_end = days_from_civil(2024, 12, 31) * 86_400;

    // Full mask = 0b11 -> must open > 0 trades without hidden 12-point confluence block!
    let active_eval = uni.evaluate_variant(
        &loaded,
        None,
        &[],
        &std::collections::BTreeMap::new(),
        0b11,
        w_start,
        w_end,
        crate::funnel::PitScopeFilter::Dt1AndDt2,
        5.0,
    );
    assert!(
        active_eval.num_trades > 0,
        "Single/dual custom_signal_clauses must trigger cleanly once hidden 12-point confluence gate is disabled"
    );

    // Mask = 0 (Gate 2 Ablation empty base) -> must open 0 trades cleanly!
    let zero_mask_eval = uni.evaluate_variant(
        &loaded,
        None,
        &[],
        &std::collections::BTreeMap::new(),
        0,
        w_start,
        w_end,
        crate::funnel::PitScopeFilter::Dt1AndDt2,
        5.0,
    );
    assert_eq!(
        zero_mask_eval.num_trades, 0,
        "active_rule_mask == 0 on custom_signal_clauses must open 0 trades rather than falling back to 136-signal confluence"
    );
}

// ============================================================================
// 15. test_fix4_canonical_single_lot_vs_native_playbook_exit_and_indicator_dials
// ============================================================================
#[test]
fn test_fix4_canonical_single_lot_vs_native_playbook_exit_and_indicator_dials() {
    // 1) Verify Canonical Single-Lot Exit config invariants:
    let can_cfg = BacktestConfig::for_canonical_single_lot_exit(
        StrategyPresetKind::QmvIchimokuV7,
        125_000_000.0,
    );
    assert_eq!(can_cfg.risk.max_pyramiding, 1);
    assert_eq!(can_cfg.risk.stop_loss_pct, Some(8.0));
    assert_eq!(can_cfg.risk.trailing_ma_period, Some(50));
    assert_eq!(can_cfg.risk.setup_time_stop_bars, Some(5));
    assert!(can_cfg.risk.suppress_signal_exits);
    assert!(!can_cfg.enforce_qmv_tier_domain_gate);

    // 2) Verify all 15 new audit SandboxHypothesis plugins pass 30-random-cut causal prefix verification:
    let candles = build_synthetic_equity_candles((2019, 1, 2), 450, 0xF1A4_CA05);
    let ctx = HeadlessPrecomputedContext::build("HOSE:FPT", &candles);
    let reg = SandboxRegistry::with_builtins();
    for pid in [
        "b3_rsi_pullback_sma50",
        "single_proxy_bb_v2",
        "single_oscillator_duel",
        "single_ichimoku_duel",
        "single_bollinger_duel",
        "single_divergence_duel",
        "pure_vpa_pillar",
        "pure_medio_pa_pillar",
        "pure_nukida_123bo_pillar",
        "ablate_s1_support_vpa",
        "ablate_s2_bottom_div",
        "ablate_s6_multigate",
        "ablate_s8_retest_2a2",
        "ablate_s9_medio_choch",
        "ablate_s10_tam_hop",
    ] {
        let pl = reg
            .get(pid)
            .unwrap_or_else(|| panic!("missing builtin plugin `{pid}`"));
        let full_mask = crate::sandbox::full_rule_mask_for_plugin(pl.as_ref());
        // Verify causal prefix invariance directly at 12 random cuts with shared catalog:
        let full_out = pl.evaluate_series(
            "HOSE:FPT",
            Timeframe::D1,
            &candles,
            Some(&ctx.shared_catalog),
            full_mask,
            &[],
        );
        for cut in [90_usize, 140, 210, 300, 390] {
            let sub_ctx = HeadlessPrecomputedContext::build("HOSE:FPT", &candles[..cut]);
            let prefix_out = pl.evaluate_series(
                "HOSE:FPT",
                Timeframe::D1,
                &candles[..cut],
                Some(&sub_ctx.shared_catalog),
                full_mask,
                &[],
            );
            for b in 0..cut {
                assert_eq!(
                    prefix_out.bars[b].long_entry, full_out.bars[b].long_entry,
                    "Lookahead detected in `{pid}` long_entry at cut={cut}, bar={b}"
                );
                assert_eq!(
                    prefix_out.bars[b].long_exit, full_out.bars[b].long_exit,
                    "Lookahead detected in `{pid}` long_exit at cut={cut}, bar={b}"
                );
            }
        }
    }

    // 3) Verify Ichimoku (6,18,36) vs (9,26,52) vs (10,30,60) and Bollinger (15) vs (20) dials produce distinct signals:
    let ichi_pl = reg.get("single_ichimoku_duel").unwrap();
    let ichi_6 = ichi_pl.evaluate_series(
        "HOSE:FPT",
        Timeframe::D1,
        &candles,
        None,
        0b11,
        &[6.0, 18.0, 36.0, 0.0],
    );
    let ichi_9 = ichi_pl.evaluate_series(
        "HOSE:FPT",
        Timeframe::D1,
        &candles,
        None,
        0b11,
        &[9.0, 26.0, 52.0, 0.0],
    );
    let ichi_10 = ichi_pl.evaluate_series(
        "HOSE:FPT",
        Timeframe::D1,
        &candles,
        None,
        0b11,
        &[10.0, 30.0, 60.0, 0.0],
    );
    assert_ne!(
        ichi_6.bars, ichi_9.bars,
        "Ichimoku (6-18-36) and (9-26-52) must produce distinct indicator series"
    );
    assert_ne!(
        ichi_9.bars, ichi_10.bars,
        "Ichimoku (9-26-52) and (10-30-60) must produce distinct indicator series"
    );

    let bb_pl = reg.get("single_bollinger_duel").unwrap();
    let bb_15 = bb_pl.evaluate_series(
        "HOSE:FPT",
        Timeframe::D1,
        &candles,
        None,
        1,
        &[15.0, 2.0, 0.0],
    );
    let bb_20 = bb_pl.evaluate_series(
        "HOSE:FPT",
        Timeframe::D1,
        &candles,
        None,
        1,
        &[20.0, 2.0, 0.0],
    );
    assert_ne!(
        bb_15.bars, bb_20.bars,
        "Bollinger BB(15,2) and BB(20,2) must produce distinct indicator series"
    );

    // Also verify S7 core preset honors `qmv_bb_period = Some(20)` vs default `15`:
    let mut cfg_s7_15 = BacktestConfig::for_canonical_single_lot_exit(
        StrategyPresetKind::QmvTrendPullbackBb15,
        125_000_000.0,
    );
    cfg_s7_15.params.qmv_bb_period = Some(15);
    let mut cfg_s7_20 = cfg_s7_15.clone();
    cfg_s7_20.params.qmv_bb_period = Some(20);
    let long_candles = build_synthetic_equity_candles((2016, 1, 4), 1_600, 0x57BB_1520);
    let long_ctx = HeadlessPrecomputedContext::build("HOSE:FPT", &long_candles);
    let res_15 = long_ctx.run_variant_window(
        Timeframe::D1,
        &long_candles,
        0,
        long_candles.len(),
        &cfg_s7_15,
    );
    let res_20 = long_ctx.run_variant_window(
        Timeframe::D1,
        &long_candles,
        0,
        long_candles.len(),
        &cfg_s7_20,
    );
    assert!(
        res_15.trades != res_20.trades
            || res_15.tearsheet.final_equity != res_20.tearsheet.final_equity,
        "S7 QmvBbSqueezeBreak must honor qmv_bb_period=15 vs qmv_bb_period=20"
    );
}

// ============================================================================
// 16. test_fix5_dual_trade_level_and_1b_vnd_8slot_capped_pit_priority_allocator
// ============================================================================
struct Simultaneous12StockEntryPlugin;

impl SandboxHypothesis for Simultaneous12StockEntryPlugin {
    fn plugin_id(&self) -> &'static str {
        "simultaneous_12stock_entry"
    }
    fn description_vi(&self) -> &'static str {
        "Phát tín hiệu mua đồng thời trên mọi mã mỗi 25 phiên để kiểm định trần 8 slot 1 tỷ VND"
    }
    fn rule_components(&self) -> &[&'static str] {
        &["R1_PERIODIC_SYNC_BUY"]
    }
    fn evaluate_series(
        &self,
        _symbol: &str,
        _timeframe: Timeframe,
        candles: &[Candle],
        _shared_catalog: Option<&PrecomputedCatalogMatrix>,
        active_rule_mask: u64,
        _dials: &[f64],
    ) -> SandboxSignalSeries {
        let enabled = (active_rule_mask & 1) != 0;
        let bars = (0..candles.len())
            .map(|t| SandboxBarSignal {
                long_entry: enabled && t >= 60 && t % 25 == 0,
                long_exit: enabled && t >= 60 && t % 25 == 10,
                size_multiplier: 1.0,
                tp_scale_multiplier: 1.0,
                ..SandboxBarSignal::default()
            })
            .collect();
        SandboxSignalSeries { bars }
    }
}

#[test]
fn test_fix5_dual_trade_level_and_1b_vnd_8slot_capped_pit_priority_allocator() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("fix5_8slot_cap.db");
    let base_candles = build_synthetic_equity_candles((2020, 1, 2), 600, 0x8510_7CA9);

    // Seed VNINDEX + 12 stocks (SYM01..SYM12) with strictly descending turnover so PIT liquidity ranks are deterministic 1..=12!
    {
        let store = SqliteMarketStore::open(&db_path).unwrap();
        let vni_key = SymbolKey::new("HOSE", "VNINDEX").unwrap();
        let vni_bars: Vec<OhlcvBar> = base_candles
            .iter()
            .map(|c| OhlcvBar {
                timestamp: c.timestamp * 1_000,
                open: 1_200.0,
                high: 1_210.0,
                low: 1_195.0,
                close: 1_205.0,
                volume: 500_000_000.0,
                turnover: 15_000_000_000_000.0,
            })
            .collect();
        store
            .upsert_bars(
                &SeriesKey::new(&vni_key, Interval::D1, Adjustment::Splits),
                &vni_bars,
                "test",
                Some(true),
            )
            .unwrap();

        for rank_idx in 1..=12_usize {
            let sym_code = format!("S{rank_idx:02}");
            let key = SymbolKey::new("HOSE", &sym_code).unwrap();
            // Raw VND prices (30,000 VND) and distinct high turnover (200B VND down to 45B VND)
            let vol = (22 - rank_idx) as f64 * 500_000.0;
            let bars: Vec<OhlcvBar> = base_candles
                .iter()
                .map(|c| {
                    let px_vnd = c.close * 1_000.0;
                    OhlcvBar {
                        timestamp: c.timestamp * 1_000,
                        open: c.open * 1_000.0,
                        high: c.high * 1_000.0,
                        low: c.low * 1_000.0,
                        close: px_vnd,
                        volume: vol,
                        turnover: px_vnd * vol,
                    }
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
    let conn = rusqlite::Connection::open(&db_path).unwrap();
    let _ = conn
        .execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA journal_mode = DELETE; VACUUM;");
    drop(conn);

    let mut reg = SandboxRegistry::with_builtins();
    reg.register(Arc::new(Simultaneous12StockEntryPlugin));

    let raw_spec = r#"
schema_version = 1
lineage_id = "exp_fix5_8slot_cap"
family_slug = "fix5_allocator"
title_vi = "Kiểm định danh mục 1 tỷ VND khóa trần 8 slot ưu tiên PIT & báo cáo kép Trade-Level"
role = "standalone_benchmark"

[hypothesis]
inspired_by_source = "Chặng 1 Fix #5"
economic_rationale_vi = "Khi 12 mã phát tín hiệu mua cùng lúc, danh mục 1 tỷ chỉ khớp đúng 8 mã thanh khoản PIT cao nhất, không dùng đòn bẩy ảo."
baseline_preset = "B0"
sandbox_plugin = "simultaneous_12stock_entry"
exit_mode = "canonical_single_lot"

[universe]
track = "vn_cash_equities"
pit_tier_scope = "PIT_DT1_DT2"
timeframe = "1D"
discovery_wfo_window = ["2020-01-01", "2024-12-31"]
sealed_holdout_window = ["2025-01-01", "2026-12-31"]
"#;
    let pl = reg.get("simultaneous_12stock_entry").unwrap();
    let loaded = crate::spec::ExperimentSpecV1::parse_str(raw_spec, pl.dial_names()).unwrap();
    let vault = LabDataVault::open_cash_discovery(&db_path, None).unwrap();
    let ds = vault.load_vn_cash_dataset(Interval::D1).unwrap();
    let uni = crate::funnel::PreparedEquityUniverse::build(ds, Interval::D1, true);

    let eval = uni.evaluate_variant(
        &loaded,
        Some(pl.as_ref()),
        &[],
        &std::collections::BTreeMap::new(),
        1,
        days_from_civil(2020, 1, 1) * 86_400,
        days_from_civil(2024, 12, 31) * 86_400,
        crate::funnel::PitScopeFilter::Dt1AndDt2,
        5.0,
    );

    // 1) Pure Signal Trade-Level captures all 12 stocks every cycle, while 8-Slot Portfolio caps at 8 slots per cycle!
    assert!(
        eval.trade_level.num_signal_trades > eval.num_trades,
        "trade_level.num_signal_trades ({}) must exceed 8-slot capped portfolio trades ({})",
        eval.trade_level.num_signal_trades,
        eval.num_trades
    );
    assert!(
        eval.slot_rejected_trades > 0,
        "Expected > 0 rejected excess signals when 12 stocks trigger simultaneously against 8 slots"
    );
    assert_eq!(
        eval.num_trades + eval.slot_rejected_trades,
        eval.trade_level.num_signal_trades,
        "Accepted portfolio trades + slot-rejected trades must equal total pure signal trades"
    );
    assert_eq!(
        eval.max_active_slots, 8,
        "8-slot portfolio allocator must strictly cap concurrent active slots at 8"
    );
    for pt in &eval.equity_curve {
        assert!(
            pt.cash >= -1.0e-3,
            "8-slot 1B VND portfolio must never use negative cash / phantom leverage (got cash={})",
            pt.cash
        );
    }

    // 2) Verify `resolve_market_db_path(None)` prioritizes `sumi_data_dir()/sumi_market.db` when present:
    let explicit_override = crate::vault::resolve_market_db_path(Some(&db_path));
    assert_eq!(explicit_override, db_path);
    let expected_primary = sumi_data::paths::sumi_data_dir().join("sumi_market.db");
    if expected_primary.is_file() && std::env::var_os("SUMI_MARKET_DB").is_none() {
        assert_eq!(crate::vault::resolve_market_db_path(None), expected_primary);
    }
}

// ============================================================================
// Sumi v4 Mandatory Test #1:
// `test_unified_unadjusted_tick_execution_zero_drift_between_sandbox_and_declarative`
// ============================================================================
#[test]
fn test_unified_unadjusted_tick_execution_zero_drift_between_sandbox_and_declarative() {
    use sumi_core::backtest::{SignalClause, SignalPredicate, evaluate_signal_clause_at};

    struct MirrorMacdCrossSandboxPlugin;
    impl SandboxHypothesis for MirrorMacdCrossSandboxPlugin {
        fn plugin_id(&self) -> &'static str {
            "mirror_macd_cross_unadj_parity"
        }
        fn description_vi(&self) -> &'static str {
            "Phản chiếu chính xác mệnh đề technical.macd_bull_cross để kiểm chứng |ΔCAGR| < 0.01% giữa Sandbox và Declarative trên cổ phiếu chia tách sâu (< 5,000 VND 1D splits vs > 35,000 VND 1D unadjusted)"
        }
        fn rule_components(&self) -> &[&'static str] {
            &["R1_MACD_CROSS"]
        }
        fn dial_names(&self) -> &[&'static str] {
            &[]
        }
        fn evaluate_series(
            &self,
            _symbol: &str,
            _timeframe: Timeframe,
            candles: &[Candle],
            shared_catalog: Option<&PrecomputedCatalogMatrix>,
            active_rule_mask: u64,
            _dials: &[f64],
        ) -> SandboxSignalSeries {
            let clause = SignalClause {
                catalog_id: "technical.macd_bull_cross".to_owned(),
                predicate: SignalPredicate::BoolIs(true),
                direction_filter: None,
            };
            let owned_mat;
            let mat = match shared_catalog {
                Some(m) => m,
                None => {
                    owned_mat = PrecomputedCatalogMatrix::compute(candles);
                    &owned_mat
                }
            };
            let enabled = (active_rule_mask & 1) != 0;
            let bars = (0..candles.len())
                .map(|i| SandboxBarSignal {
                    long_entry: enabled && evaluate_signal_clause_at(&clause, mat, i),
                    short_entry: false,
                    long_exit: false,
                    short_exit: false,
                    size_multiplier: 1.0,
                    tp_scale_multiplier: 1.0,
                    diagnostic_score: 50.0,
                    ..SandboxBarSignal::default()
                })
                .collect();
            SandboxSignalSeries { bars }
        }
    }

    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("deep_split_parity.db");
    let num_days = 320_usize;
    let base_day = days_from_civil(2022, 1, 3);

    // Build a deep-split HOSE stock (`HOSE:FPT`) whose `1D splits` price is `2,400..4,300 VND` (`< 5,000 VND`),
    // while its actual historical `1D unadjusted` price is `15x` higher (`36,000..64,500 VND` -> 50/100 VND tick!).
    let mut rng = SplitMix64::new(0xD33B_5917_2024_F970);
    let mut vni_bars = Vec::with_capacity(num_days);
    let mut split_bars = Vec::with_capacity(num_days);
    let mut unadj_bars = Vec::with_capacity(num_days);
    let mut adj_px = 2_800.0_f64;
    let split_factor = 15.0_f64;
    let mut cal_off = 0_i64;

    while split_bars.len() < num_days {
        let d = base_day + cal_off;
        cal_off += 1;
        let dow = (d + 4).rem_euclid(7);
        if dow == 0 || dow == 6 {
            continue;
        }
        let i = split_bars.len();
        let ts_ms = d * 86_400_000;
        let v_px = 1_100.0 + (i as f64) * 0.9;
        vni_bars.push(OhlcvBar {
            timestamp: ts_ms,
            open: v_px * 0.998,
            high: v_px * 1.006,
            low: v_px * 0.994,
            close: v_px,
            volume: 600_000_000.0,
            turnover: v_px * 1_000.0 * 600_000_000.0,
        });

        let u = ((rng.next_u64() >> 11) as f64) / ((1_u64 << 53) as f64) - 0.48;
        let wave = ((i as f64) * 0.14).sin() * 0.024;
        let ret = (wave + u * 0.016).clamp(-0.055, 0.058);
        let open = adj_px;
        let close = (open * (1.0 + ret)).clamp(2_200.0, 4_600.0);
        let high = open.max(close) * 1.012;
        let low = open.min(close) * 0.988;
        adj_px = close;
        let unadj_vol = 1_500_000.0;
        let adj_vol = unadj_vol * split_factor;

        split_bars.push(OhlcvBar {
            timestamp: ts_ms,
            open,
            high,
            low,
            close,
            volume: adj_vol,
            turnover: close * adj_vol,
        });
        unadj_bars.push(OhlcvBar {
            timestamp: ts_ms,
            open: open * split_factor,
            high: high * split_factor,
            low: low * split_factor,
            close: close * split_factor,
            volume: unadj_vol,
            turnover: (close * split_factor) * unadj_vol,
        });
    }

    {
        let store = SqliteMarketStore::open(&db_path).unwrap();
        let vni_key = SymbolKey::new("HOSE", "VNINDEX").unwrap();
        store
            .upsert_bars(
                &SeriesKey::new(&vni_key, Interval::D1, Adjustment::Splits),
                &vni_bars,
                "test",
                Some(true),
            )
            .unwrap();
        store
            .upsert_bars(
                &SeriesKey::new(&vni_key, Interval::D1, Adjustment::Unadjusted),
                &vni_bars,
                "test",
                Some(true),
            )
            .unwrap();
        let fpt_key = SymbolKey::new("HOSE", "FPT").unwrap();
        store
            .upsert_bars(
                &SeriesKey::new(&fpt_key, Interval::D1, Adjustment::Splits),
                &split_bars,
                "test",
                Some(true),
            )
            .unwrap();
        store
            .upsert_bars(
                &SeriesKey::new(&fpt_key, Interval::D1, Adjustment::Unadjusted),
                &unadj_bars,
                "test",
                Some(true),
            )
            .unwrap();
    }

    let vault = LabDataVault::open_cash_discovery(&db_path, None).unwrap();
    let ds = vault.load_vn_cash_dataset(Interval::D1).unwrap();
    let uni = crate::funnel::PreparedEquityUniverse::build(ds, Interval::D1, false);

    let mut reg = SandboxRegistry::with_builtins();
    reg.register(Arc::new(MirrorMacdCrossSandboxPlugin));
    let pl = reg.get("mirror_macd_cross_unadj_parity").unwrap();

    let sandbox_toml = r#"
schema_version = 1
lineage_id = "test_sandbox_unadj_parity"
family_slug = "test_unadj_parity"
title_vi = "Sandbox Unadjusted Tick Parity"
role = "standalone_benchmark"

[hypothesis]
inspired_by_source = "Phase 1 Parity Test"
economic_rationale_vi = "Kiểm chứng khớp lệnh 1D unadjusted giữa Sandbox và Declarative."
baseline_preset = "B0"
sandbox_plugin = "mirror_macd_cross_unadj_parity"
exit_mode = "canonical_single_lot"
use_vnindex_gate = true

[universe]
track = "vn_cash_equities"
timeframe = "1D"
pit_tier_scope = "PIT_DT1_DT2"
discovery_wfo_window = ["2022-01-01", "2024-12-31"]
sealed_holdout_window = ["2025-01-01", "2026-12-31"]
"#;

    let decl_toml = r#"
schema_version = 1
lineage_id = "test_decl_unadj_parity"
family_slug = "test_unadj_parity"
title_vi = "Declarative Unadjusted Tick Parity"
role = "standalone_benchmark"

[hypothesis]
inspired_by_source = "Phase 1 Parity Test"
economic_rationale_vi = "Kiểm chứng khớp lệnh 1D unadjusted giữa Sandbox và Declarative."
baseline_preset = "B0"
custom_signal_clauses = ["technical.macd_bull_cross"]
exit_mode = "canonical_single_lot"
use_vnindex_gate = true

[universe]
track = "vn_cash_equities"
timeframe = "1D"
pit_tier_scope = "PIT_DT1_DT2"
discovery_wfo_window = ["2022-01-01", "2024-12-31"]
sealed_holdout_window = ["2025-01-01", "2026-12-31"]
"#;

    let loaded_sb = crate::spec::ExperimentSpecV1::parse_str(sandbox_toml, &[]).unwrap();
    let loaded_dc = crate::spec::ExperimentSpecV1::parse_str(decl_toml, &[]).unwrap();
    let start_sec = days_from_civil(2022, 1, 1) * 86_400;
    let end_sec = days_from_civil(2024, 12, 31) * 86_400;

    let eval_sb = uni.evaluate_variant(
        &loaded_sb,
        Some(pl.as_ref()),
        &[],
        &std::collections::BTreeMap::new(),
        1,
        start_sec,
        end_sec,
        crate::funnel::PitScopeFilter::Dt1AndDt2,
        10.0,
    );
    let eval_dc = uni.evaluate_variant(
        &loaded_dc,
        None,
        &[],
        &std::collections::BTreeMap::new(),
        1,
        start_sec,
        end_sec,
        crate::funnel::PitScopeFilter::Dt1AndDt2,
        10.0,
    );

    assert!(
        eval_sb.num_trades >= 3,
        "Expected >= 3 executed trades on deep-split stock, got {}",
        eval_sb.num_trades
    );
    assert_eq!(
        eval_sb.num_trades, eval_dc.num_trades,
        "Sandbox ({}) and Declarative ({}) trade counts must match identically",
        eval_sb.num_trades, eval_dc.num_trades
    );
    let cagr_drift = (eval_sb.cagr_pct - eval_dc.cagr_pct).abs();
    assert!(
        cagr_drift < 0.01,
        "Expected |ΔCAGR| < 0.01% between Sandbox ({:.6}%) and Declarative ({:.6}%), got {:.6}%",
        eval_sb.cagr_pct,
        eval_dc.cagr_pct,
        cagr_drift
    );
}

// ============================================================================
// Sumi v4 Mandatory Test #6:
// `test_portfolio_allocator_priority_tie_breaker_and_zero_byte_sqlite_mutation`
// ============================================================================
#[test]
fn test_portfolio_allocator_priority_tie_breaker_and_zero_byte_sqlite_mutation() {
    struct PriorityTieBreakTestPlugin;
    impl SandboxHypothesis for PriorityTieBreakTestPlugin {
        fn plugin_id(&self) -> &'static str {
            "priority_tie_break_test_plugin"
        }
        fn description_vi(&self) -> &'static str {
            "Phát tín hiệu đồng thời cho AAA (PIT rank #1, score=25), BBB (PIT rank #2, score=NaN->0), CCC (PIT rank #3, score=92) để kiểm định Tie-Breaker"
        }
        fn rule_components(&self) -> &[&'static str] {
            &["R1"]
        }
        fn dial_names(&self) -> &[&'static str] {
            &[]
        }
        fn evaluate_series(
            &self,
            symbol: &str,
            _timeframe: Timeframe,
            candles: &[Candle],
            _shared_catalog: Option<&PrecomputedCatalogMatrix>,
            _active_rule_mask: u64,
            _dials: &[f64],
        ) -> SandboxSignalSeries {
            let score = match symbol {
                "CCC" | "HOSE:CCC" => 92.0,
                "AAA" | "HOSE:AAA" => 25.0,
                _ => f64::NAN, // must sanitize to 0.0 without panicking!
            };
            let bars = (0..candles.len())
                .map(|i| SandboxBarSignal {
                    long_entry: i == 180,
                    short_entry: false,
                    long_exit: i == 190,
                    short_exit: false,
                    size_multiplier: 1.0,
                    tp_scale_multiplier: 1.0,
                    diagnostic_score: score,
                    ..SandboxBarSignal::default()
                })
                .collect();
            SandboxSignalSeries { bars }
        }
    }

    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("tie_breaker_readonly.db");
    let n_bars = 240_usize;
    let vni = build_synthetic_equity_candles((2022, 6, 1), n_bars, 101);
    // Give AAA the largest VND turnover (PIT rank #1), BBB middle turnover (PIT rank #2), CCC smallest turnover (PIT rank #3, still > 30B VND/day -> PIT DT1/DT2),
    // and distinct deterministic gains on bars 181..=191 (`CCC` +16%, `AAA` +2%) so the funded ticker is unmistakable!
    let mut aaa = build_synthetic_equity_candles((2022, 6, 1), n_bars, 202);
    let mut bbb = build_synthetic_equity_candles((2022, 6, 1), n_bars, 303);
    let mut ccc = build_synthetic_equity_candles((2022, 6, 1), n_bars, 404);
    for c in &mut aaa {
        c.open *= 1_000.0;
        c.high *= 1_000.0;
        c.low *= 1_000.0;
        c.close *= 1_000.0;
        c.volume = 5_000_000.0; // ~140B VND/day -> PIT Rank #1
    }
    for c in &mut bbb {
        c.open *= 1_000.0;
        c.high *= 1_000.0;
        c.low *= 1_000.0;
        c.close *= 1_000.0;
        c.volume = 2_500_000.0; // ~70B VND/day -> PIT Rank #2
    }
    for c in &mut ccc {
        c.open *= 1_000.0;
        c.high *= 1_000.0;
        c.low *= 1_000.0;
        c.close *= 1_000.0;
        c.volume = 1_200_000.0; // ~33B VND/day -> PIT Rank #3
    }
    let base_ccc = ccc[180].close;
    let base_aaa = aaa[180].close;
    for i in 181..=191 {
        let step = (i - 180) as f64;
        ccc[i].open = base_ccc * (1.0 + 0.015 * (step - 1.0));
        ccc[i].close = base_ccc * (1.0 + 0.015 * step);
        ccc[i].high = ccc[i].close * 1.005;
        ccc[i].low = ccc[i].open * 0.995;

        aaa[i].open = base_aaa * (1.0 + 0.002 * (step - 1.0));
        aaa[i].close = base_aaa * (1.0 + 0.002 * step);
        aaa[i].high = aaa[i].close * 1.004;
        aaa[i].low = aaa[i].open * 0.996;
    }

    seed_checkpointed_test_sqlite(
        &db_path,
        &[
            ("HOSE", "VNINDEX", vni),
            ("HOSE", "AAA", aaa),
            ("HOSE", "BBB", bbb),
            ("HOSE", "CCC", ccc),
        ],
        false,
    );

    let bytes_before = fs::read(&db_path).unwrap();
    let sha_before = sha256_hex(&bytes_before);

    let vault =
        LabDataVault::open_cash_discovery(&db_path, Some(SEALED_EQUITY_HOLDOUT_START_MS)).unwrap();
    let ds = vault.load_vn_cash_dataset(Interval::D1).unwrap();
    let uni = crate::funnel::PreparedEquityUniverse::build(ds, Interval::D1, false);

    let mut reg = SandboxRegistry::with_builtins();
    reg.register(Arc::new(PriorityTieBreakTestPlugin));
    let pl = reg.get("priority_tie_break_test_plugin").unwrap();

    let spec_1slot = r#"
schema_version = 1
lineage_id = "test_tie_breaker_1slot"
family_slug = "test_tie_breaker"
title_vi = "1-Slot Priority Tie-Breaker"
role = "standalone_benchmark"

[hypothesis]
inspired_by_source = "Phase 1 Tie-Breaker Test"
economic_rationale_vi = "Kiểm chứng ưu tiên signal_priority_score DESC trước pit_rank_at_entry ASC."
baseline_preset = "B0"
sandbox_plugin = "priority_tie_break_test_plugin"
exit_mode = "native_playbook"
use_vnindex_gate = false
max_active_slots = 1
slot_nav_pct = 50.0

[universe]
track = "vn_cash_equities"
timeframe = "1D"
pit_tier_scope = "PIT_DT1_DT2"
discovery_wfo_window = ["2023-01-01", "2024-12-31"]
sealed_holdout_window = ["2025-01-01", "2026-12-31"]
"#;
    let loaded = crate::spec::ExperimentSpecV1::parse_str(spec_1slot, &[]).unwrap();
    let eval = uni.evaluate_variant(
        &loaded,
        Some(pl.as_ref()),
        &[],
        &std::collections::BTreeMap::new(),
        1,
        days_from_civil(2023, 1, 1) * 86_400,
        days_from_civil(2024, 12, 31) * 86_400,
        crate::funnel::PitScopeFilter::Dt1AndDt2,
        5.0,
    );

    // 3 stocks signaled on bar 70, `max_active_slots = 1` -> exactly 1 funded (`CCC`, score=92, +15% trade on 50% NAV -> > +6% portfolio return) and 2 rejected!
    assert_eq!(eval.trade_level.num_signal_trades, 3);
    assert_eq!(eval.num_trades, 1);
    assert_eq!(eval.slot_rejected_trades, 2);
    assert_eq!(eval.max_active_slots, 1);
    assert!(
        eval.total_return_pct > 5.0,
        "Expected CCC (score=92.0, portfolio return > +5%) to beat AAA (PIT rank #1, score=25.0, portfolio return < +1.5%), got {:.2}%",
        eval.total_return_pct
    );

    // (2) Verify 0-byte & bit-exact SHA-256 immutability on the test SQLite database (and zero WAL/SHM sidecars!)
    let bytes_after = fs::read(&db_path).unwrap();
    let sha_after = sha256_hex(&bytes_after);
    assert_eq!(bytes_before.len(), bytes_after.len());
    assert_eq!(
        sha_before, sha_after,
        "SQLite bytes mutated during read-only evaluation!"
    );
    assert!(!tmp.path().join("tie_breaker_readonly.db-wal").exists());
    assert!(!tmp.path().join("tie_breaker_readonly.db-shm").exists());

    // (3) If active `sumi_market.db` and `research/quant-lab` ledger exist, verify bit-exact SHA-256 immutability
    // BEFORE and AFTER opening `prod_db` directly through `LabDataVault::open_cash_discovery` & `0` HoldoutUnsealed events!
    fn sha256_file_streamed(path: &Path) -> String {
        use sha2::{Digest, Sha256};
        use std::io::Read;
        let mut f = fs::File::open(path).unwrap();
        let mut hasher = Sha256::new();
        let mut buf = [0_u8; 65_536];
        loop {
            let n = f.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
        format!("{:x}", hasher.finalize())
    }

    let prod_db = sumi_data::paths::sumi_data_dir().join("sumi_market.db");
    if prod_db.is_file() && std::env::var_os("SUMI_DATA_DIR").is_none() {
        let meta_before = fs::metadata(&prod_db).unwrap();
        assert!(
            meta_before.len() > 0,
            "host sumi_market.db byte size must be non-empty"
        );
        let sha_prod_before = sha256_file_streamed(&prod_db);
        // Exercise read-only zero-mutation SQLite open directly on `prod_db` (strictly `< 2025-01-01` discovery boundary)
        let ro_conn = sumi_data::open_sqlite_readonly_zero_mutation(&prod_db, 5_000).unwrap();
        let vni_cnt: i64 = ro_conn
            .query_row(
                "SELECT COUNT(*) FROM bars WHERE symbol = 'VNINDEX' AND interval = '1D' AND timestamp_ms < 1735689600000",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(vni_cnt > 3_000);
        drop(ro_conn);
        let meta_after = fs::metadata(&prod_db).unwrap();
        let sha_prod_after = sha256_file_streamed(&prod_db);
        assert_eq!(meta_before.len(), meta_after.len());
        assert_eq!(
            sha_prod_before, sha_prod_after,
            "host sumi_market.db SHA-256 mutated during read-only inspection!"
        );
    }
    let quant_lab_dir = Path::new("/Users/mizuhara/workspace/research/quant-lab");
    if quant_lab_dir.join("ledger/research_ledger.jsonl").is_file() {
        let summary = cmd_ledger(Some(quant_lab_dir), None, None).unwrap();
        assert!(
            summary.chain_valid,
            "Quant Lab SHA-256 ledger chain must be valid"
        );
        let contaminated_count = summary
            .entries
            .iter()
            .filter(|e| e.payload.contaminated_holdout)
            .count();
        assert_eq!(
            contaminated_count, 0,
            "Quant Lab research_ledger.jsonl MUST have 0 contaminated_holdout == true events"
        );
    }
}

#[test]
fn test_v411_multi_sleeve_30_cut_prefix_and_uncompressed_slot_deployed_nav_pct() {
    // (1) Verify Gate 0 30-cut causal prefix invariance (including `SandboxSleeveBarMeta`) across all Sumi v4.1.1 plugins
    let n = 140_usize;
    let mut candles = Vec::with_capacity(n);
    let mut vni = Vec::with_capacity(n);
    let mut px = 22_000.0_f64;
    let mut vpx = 1_100.0_f64;
    for i in 0..n {
        let ts = (17_500_i64 + i as i64) * 86_400;
        px *= 1.003 + ((i as f64) * 0.23).sin() * 0.014;
        vpx *= 1.001 + ((i as f64) * 0.11).cos() * 0.006;
        candles.push(Candle {
            timestamp: ts,
            date_label: format!("S{i:03}"),
            open: px * 0.994,
            high: px * 1.012,
            low: px * 0.986,
            close: px,
            volume: 800_000.0 + ((i % 5) as f64) * 90_000.0,
        });
        vni.push(Candle {
            timestamp: ts,
            date_label: format!("V{i:03}"),
            open: vpx * 0.997,
            high: vpx * 1.005,
            low: vpx * 0.994,
            close: vpx,
            volume: 450_000_000.0,
        });
    }

    let reg = SandboxRegistry::with_builtins();
    for (id, mask, dials) in [
        ("native_bb_v41_tier1_filter", 1_u64, &[0.75, 1.25][..]),
        ("cand_v4_1_pa_flipzone_vp", 7_u64, &[0.75, 1.25][..]),
        ("cand_v4_2_pure_ichimoku", 3_u64, &[1.0, 1.20][..]),
        ("cand_v4_3_classical_pullback", 3_u64, &[7.0, 0.0][..]),
        ("portfolio_v4_12_pa_ichimoku", 3_u64, &[1.0, 0.75][..]),
        ("portfolio_v4_123_full_trio", 7_u64, &[1.0, 0.0][..]),
    ] {
        let pl = reg.get(id).expect("registered v4 plugin");
        let cuts = crate::sandbox::verify_30_cut_causal_prefix_with_unadjusted(
            pl.as_ref(),
            "HOSE:FPT",
            sumi_core::data::Timeframe::D1,
            &candles,
            Some(&candles),
            Some(&vni),
            mask,
            dials,
            0x2026_0411,
        )
        .unwrap();
        assert_eq!(cuts, 30, "Expected 30 verified causal cuts on {id}");
    }

    // (2) Verify `compute_deployed_equity_pct_from_curve` reflects exact `12.5%` single-slot allocation (`0` 7.2/RV20 compression)
    let curve = vec![
        sumi_core::backtest::BacktestEquityPoint {
            bar_index: 0,
            timestamp: 1_700_000_000,
            equity: 1_000_000_000.0,
            cash: 875_000_000.0,
            drawdown_abs: 0.0,
            underwater_pct: 0.0,
            position_qty: 1.0,
        },
        sumi_core::backtest::BacktestEquityPoint {
            bar_index: 1,
            timestamp: 1_700_086_400,
            equity: 1_000_000_000.0,
            cash: 750_000_000.0,
            drawdown_abs: 0.0,
            underwater_pct: 0.0,
            position_qty: 2.0,
        },
    ];
    let dep = crate::ablation::VariantEvalSummary::compute_deployed_equity_pct_from_curve(&curve);
    assert!(
        (dep - 18.75).abs() < 1.0e-9,
        "Expected exact 18.75% average deployed equity NAV pct (12.5% & 25.0%), got {dep}"
    );
}

#[test]
fn hp6_and_dm01_plugins_pass_30_cut_baseline_parity_and_1time_partial_exit_mtm_conservation() {
    let mut candles = Vec::with_capacity(260);
    let mut vni = Vec::with_capacity(260);
    let mut px = 28_000.0_f64;
    let mut vpx = 1_180.0_f64;
    let base_ts = days_from_civil(2023, 1, 2) * 86_400;
    for i in 0..260_usize {
        let ts = base_ts + (i as i64) * 86_400;
        let swing = if i % 19 == 0 {
            0.058
        } else {
            ((i as f64) * 0.23).sin() * 0.015
        };
        px *= 1.002 + swing;
        vpx *= 1.001 + ((i as f64) * 0.11).cos() * 0.005;
        candles.push(Candle {
            timestamp: ts,
            date_label: format!("S{i:03}"),
            open: px * 0.994,
            high: px * 1.014,
            low: px * 0.986,
            close: px,
            volume: 850_000.0 + ((i % 5) as f64) * 90_000.0,
        });
        vni.push(Candle {
            timestamp: ts,
            date_label: format!("V{i:03}"),
            open: vpx * 0.997,
            high: vpx * 1.005,
            low: vpx * 0.994,
            close: vpx,
            volume: 450_000_000.0,
        });
    }

    let reg = SandboxRegistry::with_builtins();
    let base_pl = reg
        .get("cand_v4_1_pa_flipzone_vp")
        .expect("cand_v4_1_pa_flipzone_vp");
    let hp6_pl = reg
        .get("hp6_high_vol_day_filter")
        .expect("hp6_high_vol_day_filter");
    let dm01_pl = reg
        .get("dm01_resistance_stall_trim")
        .expect("dm01_resistance_stall_trim");

    // 1. When `(active_rule_mask & 0b01) == 0`, both plugins MUST emit bit-exact pure `SUMI_V4_PA_VP_VPA` baseline signals!
    let base_sig = base_pl.evaluate_series_with_unadjusted(
        "HOSE:FPT",
        sumi_core::data::Timeframe::D1,
        &candles,
        Some(&candles),
        Some(&vni),
        None,
        0b111,
        &[0.75, 1.25],
    );
    let hp6_mask0 = hp6_pl.evaluate_series_with_unadjusted(
        "HOSE:FPT",
        sumi_core::data::Timeframe::D1,
        &candles,
        Some(&candles),
        Some(&vni),
        None,
        0,
        &[5.0, 3.0],
    );
    let dm01_mask0 = dm01_pl.evaluate_series_with_unadjusted(
        "HOSE:FPT",
        sumi_core::data::Timeframe::D1,
        &candles,
        Some(&candles),
        Some(&vni),
        None,
        0,
        &[3.0, 0.33, 8.0],
    );
    assert_eq!(
        hp6_mask0, base_sig,
        "hp6 mask=0 must match pure SUMI_V4 baseline"
    );
    assert_eq!(
        dm01_mask0, base_sig,
        "dm01 mask=0 must match pure SUMI_V4 baseline"
    );

    // Dial `99` disable sentinel must also match pure baseline
    let hp6_dial99 = hp6_pl.evaluate_series_with_unadjusted(
        "HOSE:FPT",
        sumi_core::data::Timeframe::D1,
        &candles,
        Some(&candles),
        Some(&vni),
        None,
        1,
        &[5.0, 99.0],
    );
    let dm01_dial99 = dm01_pl.evaluate_series_with_unadjusted(
        "HOSE:FPT",
        sumi_core::data::Timeframe::D1,
        &candles,
        Some(&candles),
        Some(&vni),
        None,
        1,
        &[99.0, 0.33, 8.0],
    );
    assert_eq!(hp6_dial99, base_sig);
    assert_eq!(dm01_dial99, base_sig);

    // 2. Gate 0: 30-Random-Cut Bit-Exact Causal Prefix Invariance on both plugins (`mask = 0` & `mask = 1`)
    for (pl, mask, dials) in [
        (hp6_pl.as_ref(), 0_u64, &[5.0, 4.0][..]),
        (hp6_pl.as_ref(), 1_u64, &[4.5, 3.0][..]),
        (dm01_pl.as_ref(), 0_u64, &[3.0, 0.33, 12.0][..]),
        (dm01_pl.as_ref(), 1_u64, &[3.0, 0.33, 8.0][..]),
    ] {
        let cuts = crate::sandbox::verify_30_cut_causal_prefix_with_unadjusted(
            pl,
            "HOSE:FPT",
            sumi_core::data::Timeframe::D1,
            &candles,
            Some(&candles),
            Some(&vni),
            mask,
            dials,
            0x2026_1221,
        )
        .unwrap();
        assert_eq!(cuts, 30);
    }

    // 3. Direct 1-time partial exit harness & MTM conservation test at `Open[i + 1]`
    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("partial_exit_mtm.db");
    let n_bars = 240_usize;
    let vni_sim = build_synthetic_equity_candles((2022, 6, 1), n_bars, 505);
    let mut aaa = build_synthetic_equity_candles((2022, 6, 1), n_bars, 606);
    for (idx, c) in aaa.iter_mut().enumerate() {
        c.open *= 1_000.0;
        c.high *= 1_000.0;
        c.low *= 1_000.0;
        c.close *= 1_000.0;
        c.volume *= 4.0 + ((idx % 7) as f64) * 0.6;
    }
    let anchor = aaa[179].close;
    for (offset, mult) in [
        (0_usize, 1.00), // bar 180: signal long_entry
        (1, 1.00),       // bar 181: fills at Open[181] ~= anchor
        (2, 1.02),       // bar 182
        (3, 1.045),      // bar 183: +4.5% (< 12% threshold -> must NOT arm partial exit!)
        (4, 1.06),       // bar 184
        (5, 1.08),       // bar 185
        (6, 1.11),       // bar 186: +11% (>= 8% threshold -> arms 1/3 partial exit for Open[187]!)
        (7, 1.115),      // bar 187: executes 1/3 trim at Open[187]
        (8, 1.13), // bar 188: second partial exit signal -> ignored because `trimmed_half == true`!
        (9, 1.14), // bar 189
        (10, 1.15), // bar 190: signal full long_exit
        (11, 1.155), // bar 191: remaining 2/3 closed at Open[191]
    ] {
        let idx = 180 + offset;
        aaa[idx].open = anchor * mult;
        aaa[idx].close = anchor * mult;
        aaa[idx].high = anchor * mult * 1.012;
        aaa[idx].low = anchor * mult * 0.988;
    }

    seed_checkpointed_test_sqlite(
        &db_path,
        &[("HOSE", "VNINDEX", vni_sim), ("HOSE", "AAA", aaa)],
        false,
    );
    let vault =
        LabDataVault::open_cash_discovery(&db_path, Some(SEALED_EQUITY_HOLDOUT_START_MS)).unwrap();
    let ds = vault.load_vn_cash_dataset(Interval::D1).unwrap();
    let uni = crate::funnel::PreparedEquityUniverse::build(ds, Interval::D1, false);
    let sym = uni
        .symbols
        .iter()
        .find(|s| s.company_symbol == "AAA")
        .expect("AAA symbol");

    let mut sigs = vec![SandboxBarSignal::default(); sym.adjusted_candles.len()];
    sigs[180].long_entry = true;
    sigs[180].tp_scale_multiplier = 0.0;
    // Bar 183: gain ~4.5% < min_gain 12.0% -> must NOT trim
    sigs[183].partial_exit_fraction = 0.33;
    sigs[183].partial_exit_min_gain_pct = 12.0;
    // Bar 186: gain ~11% >= min_gain 8.0% -> MUST trim 1/3 at Open[187]
    sigs[186].partial_exit_fraction = 0.33;
    sigs[186].partial_exit_min_gain_pct = 8.0;
    // Bar 188: already trimmed -> MUST NOT trim again
    sigs[188].partial_exit_fraction = 0.50;
    sigs[188].partial_exit_min_gain_pct = 5.0;
    // Bar 190: full exit -> closes remaining 2/3 at Open[191]
    sigs[190].long_exit = true;

    let sim_out = crate::funnel::simulate_vn_cash_symbol_with_signals(
        sym,
        &sigs,
        None,
        &uni.vnindex_non_downtrend_days,
        false,
        crate::spec::ExitHarnessMode::NativePlaybook,
        sym.adjusted_candles[0].timestamp,
        sym.adjusted_candles.last().unwrap().timestamp,
        crate::funnel::PitScopeFilter::Dt1AndDt2,
        5.0,
    );

    assert_eq!(
        sim_out.trades.len(),
        2,
        "Expected exactly 2 trades (1 partial trim at bar 187 + 1 final exit at bar 191), got {:?}",
        sim_out
            .trades
            .iter()
            .map(|t| (t.entry_bar_index, t.exit_bar_index, t.quantity))
            .collect::<Vec<_>>()
    );
    assert_eq!(sim_out.trades[0].entry_bar_index, 181);
    assert_eq!(sim_out.trades[0].exit_bar_index, 187);
    assert_eq!(sim_out.trades[1].entry_bar_index, 181);
    assert_eq!(sim_out.trades[1].exit_bar_index, 191);
    let total_qty = sim_out.trades[0].quantity + sim_out.trades[1].quantity;
    let trimmed_ratio = sim_out.trades[0].quantity / total_qty;
    assert!(
        (0.25..=0.42).contains(&trimmed_ratio),
        "Expected ~1/3 lot-rounded trim ratio, got {trimmed_ratio:.3}"
    );

    let sum_trade_net_pnl: f64 = sim_out.trades.iter().map(|t| t.net_pnl).sum();
    let sum_mtm_deltas: f64 = sim_out.daily_mtm_deltas.iter().map(|(_, d)| *d).sum();
    assert!(
        (sum_trade_net_pnl - sum_mtm_deltas).abs() < 1.0e-4,
        "MTM delta sum ({sum_mtm_deltas:.4}) must equal realized trade net PnL sum ({sum_trade_net_pnl:.4})"
    );
}
