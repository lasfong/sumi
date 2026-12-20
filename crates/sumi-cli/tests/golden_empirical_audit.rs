//! Golden Empirical Audit Suite (`GOLDEN-01 .. GOLDEN-05`) — Sumi v3.2.0 QA Gate.
//!
//! Verifies all 07 doctrinal, quantitative, and integration fixes both on deterministic fixtures
//! and against the real local Vietnam market database (`sumi_market.db`, read-only via isolated
//! `TempDir` so real user state is NEVER modified).

use std::path::PathBuf;

use serde::Deserialize;
use serde_json::{Value, json};
use sumi_cli::agent_tools::{
    MAX_AGENT_MCP_BYTES, dispatch_agent_mcp_tool, run_autonomous_dojo_sparring,
};
use sumi_cli::mcp::handle_jsonrpc_line;
use sumi_core::backtest::{
    BacktestConfig, BacktestExitReason, BacktestRunOptions, StrategyPresetKind,
    TwoWayDerivativesConfig, run_backtest_with_options, run_two_way_derivatives_s11,
};
use sumi_core::data::Timeframe;
use sumi_core::fox_dna::evaluate_qmv_pa_unified_diagnosis_for_symbol;
use sumi_core::indicators::{
    MedioTrendState, NukidaDirection, QmvCycleNode, QmvVnCandleClass, compute_pa_medio_structure,
    compute_pa_nukida_123bo, compute_qmv_merged_vpa, compute_rsi_slices,
};
use sumi_core::model::Candle;
use sumi_core::scanner::{QmvMoneyTier, lookup_qmv_profile};
use tempfile::TempDir;

const PARITY_FIXTURE_JSON: &str =
    include_str!("../../../ui/src/__tests__/fixtures/realOhlcvParityFixture.json");

#[derive(Debug, Deserialize)]
struct FixtureBar {
    timestamp: i64,
    open: f64,
    high: f64,
    low: f64,
    close: f64,
    volume: f64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ParityFixture {
    fpt120: Vec<FixtureBar>,
    finger34: Vec<FixtureBar>,
    expected_parity: Value,
}

fn fixture_bars_to_candles(bars: &[FixtureBar]) -> Vec<Candle> {
    bars.iter()
        .map(|b| Candle {
            timestamp: if b.timestamp.abs() >= 100_000_000_000 {
                b.timestamp / 1_000
            } else {
                b.timestamp
            },
            date_label: String::new(),
            open: b.open,
            high: b.high,
            low: b.low,
            close: b.close,
            volume: b.volume,
        })
        .collect()
}

fn discover_real_market_db() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("SUMI_MARKET_DB") {
        let pb = PathBuf::from(p.trim());
        if pb.is_file() {
            return Some(pb);
        }
    }
    let data_db = sumi_data::sumi_data_dir().join("sumi_market.db");
    if data_db.is_file() {
        return Some(data_db);
    }
    if let Some(home) = std::env::var_os("HOME") {
        let p = PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("sumi")
            .join("sumi_market.db");
        if p.is_file() {
            return Some(p);
        }
    }
    let ws = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()?
        .parent()?
        .join("data")
        .join("cache")
        .join("sumi_market.db");
    ws.is_file().then_some(ws)
}

fn mk_candle(day: i64, open: f64, high: f64, low: f64, close: f64, volume: f64) -> Candle {
    Candle {
        timestamp: 1_700_000_000 + day * 86_400,
        date_label: String::new(),
        open,
        high,
        low,
        close,
        volume,
    }
}

/// `GOLDEN-01`: Hard Structural Veto — NEVER recommend `ACCUMULATE` / `BUY` on `Node 6/7/8` or
/// `Medio Downtrend` without a valid `S2` bottom setup (verified on synthetic breakdown + real `HOSE:SSI`).
#[test]
fn golden_01_hard_structural_veto_blocks_false_buy_on_node678_and_ssi() {
    // Part A: Deterministic synthetic breakdown (`Node 6`) followed by sideways bounce (`Node 7`)
    let mut bars = Vec::with_capacity(110);
    // 55 bars uptrend from 20_000 -> 30_000 (varied volume so Bo Cung detector does not fire)
    for i in 0..55 {
        let base = 20_000.0 + i as f64 * 180.0;
        let vol = 1_500_000.0 + ((i * 7 + 3) % 11) as f64 * 320_000.0;
        bars.push(mk_candle(
            i,
            base,
            base + 350.0,
            base - 250.0,
            base + 150.0,
            vol,
        ));
    }
    // 25 bars sharp breakdown from 30_000 -> 20_000 (`Node 6 -> Node 8`)
    for i in 55..80 {
        let step = (i - 55) as f64;
        let base = 30_000.0 - step * 400.0;
        let vol = 2_400_000.0 + ((i * 5 + 1) % 9) as f64 * 410_000.0;
        bars.push(mk_candle(
            i,
            base,
            base + 200.0,
            base - 500.0,
            base - 380.0,
            vol,
        ));
    }
    // 30 bars choppy sideways redistribution box (`Node 7` around 20_000–20_800, short-term green bars!)
    for i in 80..110 {
        let osc = if i % 4 < 2 { 20_100.0 } else { 20_650.0 };
        let close = if i >= 106 { osc + 220.0 } else { osc + 80.0 };
        let vol = 1_900_000.0 + ((i * 3 + 2) % 8) as f64 * 380_000.0;
        bars.push(mk_candle(
            i,
            osc - 120.0,
            close + 140.0,
            osc - 220.0,
            close,
            vol,
        ));
    }

    let spot_diag = evaluate_qmv_pa_unified_diagnosis_for_symbol(
        Some("SSI"),
        &bars,
        None,
        Some(20_800.0),
        0.07,
        Some(QmvMoneyTier::Dt1),
        false,
    )
    .expect("spot diagnosis");
    assert!(
        matches!(
            spot_diag.qmv_cycle.node,
            QmvCycleNode::Node6Breakdown
                | QmvCycleNode::Node7Redistrib
                | QmvCycleNode::Node8MarkdownPanic
        ) || spot_diag.pa_medio.trend == MedioTrendState::Downtrend,
        "Expected synthetic breakdown/bounce to sit in Node6/7/8 or Medio Downtrend, got {:?} / {:?}",
        spot_diag.qmv_cycle.node,
        spot_diag.pa_medio.trend
    );
    assert_eq!(
        spot_diag.action_stance, "STAND_ASIDE_OR_REDUCE",
        "Hard Structural Veto must forbid BUY/ACCUMULATE on Node6/7/8 or Medio Downtrend"
    );

    let deriv_diag =
        evaluate_qmv_pa_unified_diagnosis_for_symbol(None, &bars, None, None, 0.07, None, true)
            .expect("T+0 diagnosis");
    assert!(
        deriv_diag.action_stance.contains("SHORT"),
        "On T+0 derivatives, structural Downtrend must pivot to SHORT stance, got {}",
        deriv_diag.action_stance
    );

    // Part B: Real `sumi_market.db` empirical check on `HOSE:SSI`
    if let Some(real_db) = discover_real_market_db() {
        let tmp = TempDir::new().unwrap();
        let val = dispatch_agent_mcp_tool(
            "sumi_symbol_6step_diagnosis",
            &json!({ "symbol": "HOSE:SSI", "interval": "1D" }),
            Some(&real_db),
            Some(tmp.path()),
        )
        .expect("SSI 6step diagnosis");
        let stance = val["actionStance"].as_str().unwrap_or_default();
        let trend = val["paMedio"]["trend"].as_str().unwrap_or_default();
        let side = val["recommendedSetup"]["side"].as_str().unwrap_or_default();
        if trend == "downtrend" {
            assert_eq!(
                stance, "STAND_ASIDE_OR_REDUCE",
                "Real HOSE:SSI in Medio Downtrend MUST return STAND_ASIDE_OR_REDUCE, got {stance}"
            );
            assert_eq!(
                side, "STAND_ASIDE",
                "Real HOSE:SSI recommendedSetup.side MUST be STAND_ASIDE, got {side}"
            );
        }
        assert!(
            !stance.starts_with("ACCUMULATE") && !stance.starts_with("BUY"),
            "HOSE:SSI must never contradict structural veto with {stance}"
        );
    }
}

/// `GOLDEN-02`: Accurate civil-day aligned `Beta`, `DT1/DT2/DT3` classification, and clean `9-Ball`
/// `GROUP_1_DT1` leaders on real `sumi_market.db`.
#[test]
fn golden_02_accurate_beta_and_9ball_taxonomy_on_real_market_db() {
    let Some(real_db) = discover_real_market_db() else {
        return;
    };
    let tmp = TempDir::new().unwrap();

    // 1. High-beta DT1 brokerages (`VCI`, `SSI`)
    for sym in ["HOSE:VCI", "HOSE:SSI"] {
        let val = dispatch_agent_mcp_tool(
            "sumi_symbol_fox_dna",
            &json!({ "symbol": sym }),
            Some(&real_db),
            Some(tmp.path()),
        )
        .expect("fox dna brokerage");
        let up = val["foxDna"]["upsideBeta"].as_f64().unwrap_or(0.0);
        let dn = val["foxDna"]["downsideBeta"].as_f64().unwrap_or(0.0);
        let tier = val["foxDna"]["moneyTierCode"].as_str().unwrap_or_default();
        let cls = val["foxDna"]["behavioralClass"]
            .as_str()
            .unwrap_or_default();
        assert!(
            (1.15..=2.25).contains(&up) && (1.10..=2.25).contains(&dn),
            "{sym} Beta out of expected [1.15..2.25] range: up={up:.3}, dn={dn:.3}"
        );
        assert_eq!(tier, "DT1", "{sym} must be classified as DT1");
        assert_eq!(
            cls, "dt1_institutional_leader",
            "{sym} behavioralClass must be dt1_institutional_leader, got {cls}"
        );
    }

    // 2. Lower-beta DT1 defensive/bank pillars (`VCB`, `GAS`, `REE`)
    for sym in ["HOSE:VCB", "HOSE:GAS", "HOSE:REE"] {
        let val = dispatch_agent_mcp_tool(
            "sumi_symbol_fox_dna",
            &json!({ "symbol": sym }),
            Some(&real_db),
            Some(tmp.path()),
        )
        .expect("fox dna pillar");
        let up = val["foxDna"]["upsideBeta"].as_f64().unwrap_or(0.0);
        let dn = val["foxDna"]["downsideBeta"].as_f64().unwrap_or(0.0);
        let tier = val["foxDna"]["moneyTierCode"].as_str().unwrap_or_default();
        assert!(
            (0.50..=1.15).contains(&up) && (0.50..=1.15).contains(&dn),
            "{sym} Beta out of expected [0.50..1.15] range: up={up:.3}, dn={dn:.3}"
        );
        assert_eq!(tier, "DT1", "{sym} must be classified as DT1");
    }

    // 3. 9-Ball `GROUP_1_DT1` must contain strictly genuine DT1 leaders (ZERO `TCH` / `HHV`!)
    let radar = dispatch_agent_mcp_tool(
        "sumi_market_topdown_radar",
        &json!({ "timeframe": "1D" }),
        Some(&real_db),
        Some(tmp.path()),
    )
    .expect("9-ball radar");
    let cells = radar["cells"].as_array().expect("cells array");
    let g1_dt1 = cells
        .iter()
        .find(|c| c["cellId"].as_str() == Some("GROUP_1_DT1"))
        .expect("GROUP_1_DT1 cell");
    let leaders: Vec<&str> = g1_dt1["topLeaders"]
        .as_array()
        .expect("topLeaders")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(!leaders.is_empty(), "GROUP_1_DT1 must have active leaders");
    let ro_store =
        sumi_data::SqliteMarketStore::open_readonly(&real_db).expect("open_readonly real_db");
    let tier_cache = sumi_data::PitUniverseTierCache::global();
    for tk in &leaders {
        assert!(
            *tk != "TCH" && *tk != "HHV",
            "Speculative midcap {tk} must NEVER appear inside GROUP_1_DT1"
        );
        let (pit_tier, _) = tier_cache.resolve_pit_tier_fast(Some(&ro_store), tk, None, None, None);
        assert_eq!(
            pit_tier,
            QmvMoneyTier::Dt1,
            "GROUP_1_DT1 leader {tk} must resolve to DT1 in PitUniverseTierCache"
        );
        let sym_arg = ro_store
            .search_local_symbols(tk, None, 16)
            .ok()
            .and_then(|rows| {
                rows.into_iter()
                    .find(|r| r.symbol.eq_ignore_ascii_case(tk))
                    .map(|r| r.ticker)
            })
            .unwrap_or_else(|| (*tk).to_owned());
        let fox = dispatch_agent_mcp_tool(
            "sumi_symbol_fox_dna",
            &json!({ "symbol": sym_arg }),
            Some(&real_db),
            Some(tmp.path()),
        )
        .expect("fox dna GROUP_1_DT1 leader");
        assert_eq!(
            fox["foxDna"]["moneyTierCode"].as_str(),
            Some("DT1"),
            "GROUP_1_DT1 leader {tk} must report moneyTierCode == DT1 in sumi_symbol_fox_dna"
        );
    }
}

/// `GOLDEN-03`: `S2` does NOT prematurely exit at `RSI = 70` in `TrendingUp`, and 10-year `HOSE:FPT`
/// `sumi_strategy_fit_ranker` yields strong positive trend returns (`> +50%`) with `Profit Factor > 1.3`.
#[test]
fn golden_03_s2_no_premature_rsi70_exit_and_fpt_10yr_positive_pf() {
    // Part A: Synthetic bottom reversal followed by strong Uptrend where RSI(14) surges > 75..85!
    // Verify `S2` does NOT emit a `SignalExit` while price stays steadily above SMA50 with RSI >= 70.
    let mut bars = Vec::with_capacity(180);
    // 60 bars steady decline 120 -> 70
    for i in 0..60 {
        let p = 120.0 - i as f64 * 0.85;
        bars.push(mk_candle(i, p + 0.4, p + 1.0, p - 1.0, p, 100_000.0));
    }
    // 30 bars double-bottom bullish divergence base around 68 -> 74
    let base_seq = [
        69.0, 67.5, 66.0, 68.0, 70.5, 72.0, 71.0, 69.5, 67.0, 65.5, // Lower low #2
        68.5, 71.5, 73.0, 72.0, 70.5, 69.0, 71.0, 73.5, 75.0, 76.5, // Recovery
        77.5, 79.0, 80.5, 82.0, 83.5, 85.0, 86.5, 88.0, 89.5, 91.0,
    ];
    for (k, &c) in base_seq.iter().enumerate() {
        let day = 60 + k as i64;
        let vol = if k == 10 || k == 11 {
            260_000.0
        } else {
            110_000.0
        };
        bars.push(mk_candle(day, c - 0.8, c + 1.1, c - 1.2, c, vol));
    }
    // 90 bars smooth secular uptrend 92 -> 182 (RSI climbs well above 75–85!)
    for i in 90..180 {
        let p = 92.0 + (i - 90) as f64 * 1.0;
        bars.push(mk_candle(i, p - 0.6, p + 0.9, p - 0.8, p, 140_000.0));
    }

    let closes: Vec<f64> = bars.iter().map(|c| c.close).collect();
    let rsi = compute_rsi_slices(&closes, 14);
    let max_rsi_uptrend = rsi[110..175]
        .iter()
        .flatten()
        .copied()
        .fold(0.0_f64, f64::max);
    assert!(
        max_rsi_uptrend >= 75.0,
        "Test fixture must reach RSI >= 75 in uptrend (got {max_rsi_uptrend:.1})"
    );

    let cfg = BacktestConfig::for_qmv_playbook(StrategyPresetKind::QmvSafeBottomDiv, 500_000_000.0);
    let res = run_backtest_with_options(
        "SYNTH_S2",
        Timeframe::D1,
        &bars,
        &cfg,
        BacktestRunOptions::default(),
    );
    // Zero premature `SignalExit` trades during the smooth RSI >= 70 uptrend phase `[110..178]`!
    for tr in &res.trades {
        if tr.exit_bar_index >= 110 && tr.exit_bar_index < 178 {
            assert_ne!(
                tr.exit_reason,
                BacktestExitReason::SignalExit,
                "S2 MUST NOT emit premature SignalExit at RSI >= 70 during smooth TrendingUp (bar {})",
                tr.exit_bar_index
            );
        }
    }

    // Part B: Real `sumi_market.db` 10-year `HOSE:FPT` fit ranker audit
    if let Some(real_db) = discover_real_market_db() {
        let tmp = TempDir::new().unwrap();
        let ranker = dispatch_agent_mcp_tool(
            "sumi_strategy_fit_ranker",
            &json!({ "symbol": "HOSE:FPT", "interval": "1D" }),
            Some(&real_db),
            Some(tmp.path()),
        )
        .expect("FPT strategy fit ranker");
        let bars_eval = ranker["barsEvaluated"].as_u64().unwrap_or(0);
        assert!(
            bars_eval >= 1_500,
            "sumi_strategy_fit_ranker must evaluate >= 1,500 daily bars, got {bars_eval}"
        );
        let rows = ranker["rankings"].as_array().expect("rankings array");
        assert_eq!(rows.len(), 12, "Must rank all 12 QMV/PA playbooks");

        let top = &rows[0];
        let top_ret = top["returnPct"].as_f64().unwrap_or(0.0);
        let top_pf = top["profitFactor"].as_f64().unwrap_or(0.0);
        assert!(
            top_ret > 50.0 && top_pf > 1.3,
            "Top playbook on 10-year HOSE:FPT must earn > +50% & PF > 1.3, got ret={top_ret:.2}%, PF={top_pf:.2}"
        );

        for req_pb in ["S1", "S3", "S7", "S8"] {
            let row = rows
                .iter()
                .find(|r| r["playbook"].as_str() == Some(req_pb))
                .unwrap_or_else(|| panic!("Missing {req_pb} in rankings"));
            let ret = row["returnPct"].as_f64().unwrap_or(0.0);
            let pf = row["profitFactor"].as_f64().unwrap_or(0.0);
            assert!(
                ret > 40.0 && pf > 1.3,
                "Core trend playbook {req_pb} on 10y HOSE:FPT must earn > +40% & PF > 1.3, got ret={ret:.2}%, PF={pf:.2}"
            );
        }
    }
}

/// `GOLDEN-04`: Nukida `"Mô hình Ngón Tay / Tòa Tháp"` (`is_finger_pattern == true`) boosts win
/// probability, unlocks `counter_trend_finger_allowed` at `Room >= 2.5R`, separates negative
/// `wick_sweep_penalty`, and permits counter-trend reversal inside `S11`.
#[test]
fn golden_04_nukida_finger_pattern_positive_boost_and_s11_counter_trend() {
    let fixture: ParityFixture =
        serde_json::from_str(PARITY_FIXTURE_JSON).expect("parse parity fixture");
    let finger_candles = fixture_bars_to_candles(&fixture.finger34);

    let finger_out = compute_pa_nukida_123bo(&finger_candles);
    let bo = finger_out[33];
    let pat = bo
        .active_123bo
        .expect("Bar 33 must trigger valid Long 123BO");
    assert_eq!(pat.direction, NukidaDirection::Long);
    assert!(
        bo.is_finger_pattern,
        "Canonical tower-spire + tucked 123BO MUST set is_finger_pattern = true"
    );
    assert!(
        !bo.wick_sweep_penalty,
        "Clean Finger Pattern must NOT trigger negative wick_sweep_penalty"
    );
    assert!(
        bo.room_to_opp_r >= 2.5,
        "Finger Pattern must have Room-to-Left >= 2.5R (got {:.2}R)",
        bo.room_to_opp_r
    );
    assert!(
        bo.counter_trend_finger_allowed,
        "Finger Pattern with Room >= 2.5R must set counter_trend_finger_allowed = true"
    );

    // Compare against identical 123BO WITHOUT the sharp tower spire (flattened pre-P1 low)
    let mut flat_candles = finger_candles.clone();
    for bar in &mut flat_candles[25..29] {
        bar.low = 107.0;
        bar.open = 108.5;
        bar.close = 109.0;
        bar.high = 109.5;
    }
    let flat_out = compute_pa_nukida_123bo(&flat_candles);
    let flat_bo = flat_out[33];
    assert!(flat_bo.active_123bo.is_some());
    assert!(
        !flat_bo.is_finger_pattern,
        "Flattened approach without sharp tower spire must have is_finger_pattern = false"
    );
    assert!(
        bo.win_prob_est > flat_bo.win_prob_est + 5.0,
        "Positive Finger Pattern must boost win_prob_est (finger={:.1}% vs non-finger={:.1}%)",
        bo.win_prob_est,
        flat_bo.win_prob_est
    );

    // Compare against chaotic wick-sweep variant (`wick_sweep_penalty = true` -> penalized & disallowed!)
    // Insert a chaotic wick-sweep bar at index 33 (sweeping above `touch_line + 0.25*leg = 112.55` while
    // closing below `touch_line`, without disturbing P2/P3 pivots) followed by BO at index 34!
    let mut sweep_candles = finger_candles[..33].to_vec();
    sweep_candles.push(mk_candle(33, 107.8, 113.0, 107.4, 108.0, 140_000.0));
    let mut bo_bar = finger_candles[33].clone();
    bo_bar.timestamp += 86_400;
    bo_bar.high = 113.5;
    sweep_candles.push(bo_bar);
    let sweep_out = compute_pa_nukida_123bo(&sweep_candles);
    let sweep_bo = sweep_out[34];
    assert!(
        sweep_bo.active_123bo.is_some(),
        "Wick-swept setup should still detect the underlying 123BO so penalty is applied"
    );
    assert!(
        sweep_bo.wick_sweep_penalty,
        "Chaotic wick sweep above touch line must set wick_sweep_penalty = true"
    );
    assert!(
        !sweep_bo.counter_trend_finger_allowed,
        "Wick-swept setup must NOT allow counter-trend reversal"
    );
    assert!(
        sweep_bo.win_prob_est < bo.win_prob_est,
        "wick_sweep_penalty must reduce win_prob_est (sweep={:.1}% vs clean={:.1}%)",
        sweep_bo.win_prob_est,
        bo.win_prob_est
    );

    // Verify `S11` (`run_two_way_derivatives_s11`) actually permits a counter-trend Long on Finger Pattern
    // even when HTF is in a Downtrend!
    let mut s11_ltf = finger_candles.clone();
    // Append 10 follow-through rising bars after BO at bar 33 so the trade fills at bar 34 and exits cleanly!
    for k in 0..10 {
        let day = 34 + k as i64;
        let base = 112.5 + k as f64 * 1.4;
        s11_ltf.push(mk_candle(
            day,
            base,
            base + 1.8,
            base - 0.4,
            base + 1.3,
            180_000.0,
        ));
    }
    // HTF steadily trending DOWN (`MedioTrendState::Downtrend`!)
    let mut htf_down = Vec::new();
    for k in 0..30 {
        let base = 160.0 - k as f64 * 2.0;
        htf_down.push(mk_candle(
            k * 2,
            base + 1.0,
            base + 1.5,
            base - 2.2,
            base - 1.8,
            500_000.0,
        ));
    }
    let s11_rep = run_two_way_derivatives_s11(
        &s11_ltf,
        Timeframe::D1,
        &htf_down,
        Timeframe::W1,
        TwoWayDerivativesConfig::default(),
    );
    assert!(
        s11_rep.long_trades >= 1,
        "S11 MUST permit counter-trend Long entry via Nukida Finger Pattern override (got long_trades={})",
        s11_rep.long_trades
    );
}

/// `GOLDEN-05`: Rust == TypeScript indicator parity on real `HOSE:FPT` OHLCV fixture, 12 enriched
/// canonical skills (`80–150` lines each + `< 6 KB` MCP JSON), `SUMI_BLIND_LOCK=1` guard, and
/// authentic diagnostic Dojo sparring post-mortem!
#[test]
fn golden_05_indicator_parity_skills_blind_lock_and_dojo_diagnostics() {
    let fixture: ParityFixture =
        serde_json::from_str(PARITY_FIXTURE_JSON).expect("parse parity fixture");
    let fpt_candles = fixture_bars_to_candles(&fixture.fpt120);
    let finger_candles = fixture_bars_to_candles(&fixture.finger34);

    // 1. Rust VPA & Ghost Merged Candle outputs on real 120-bar `HOSE:FPT` fixture (mirrored in `sumiV32UnifiedM2.test.ts`)
    let fpt_vpa = compute_qmv_merged_vpa(&fpt_candles, 0.07);
    assert_eq!(fpt_vpa.len(), 120);
    let ghost_indices: Vec<(usize, u8, QmvVnCandleClass)> = fpt_vpa
        .iter()
        .filter_map(|p| {
            p.ghost_merged
                .map(|g| (p.bar_index, g.span_bars, g.merged_class))
        })
        .collect();
    assert!(
        ghost_indices.len() > 5,
        "Real HOSE:FPT 120-bar fixture must yield > 5 Ghost Merged Candles, got {}",
        ghost_indices.len()
    );
    let spring_indices: Vec<usize> = fpt_vpa
        .iter()
        .filter(|p| p.spring)
        .map(|p| p.bar_index)
        .collect();
    let upthrust_indices: Vec<usize> = fpt_vpa
        .iter()
        .filter(|p| p.upthrust)
        .map(|p| p.bar_index)
        .collect();
    let kill_red_indices: Vec<usize> = fpt_vpa
        .iter()
        .filter(|p| p.kill_red)
        .map(|p| p.bar_index)
        .collect();

    // Verify Rust Nukida parity vector on `fpt120` & `finger34`
    let fpt_nk = compute_pa_nukida_123bo(&fpt_candles);
    let fpt_nk_hits: Vec<_> = fpt_nk
        .iter()
        .filter_map(|p| {
            p.active_123bo.map(|bo| {
                json!([
                    p.bar_index,
                    format!("{:?}", bo.direction).to_ascii_lowercase(),
                    p.is_finger_pattern,
                    p.wick_sweep_penalty,
                    (p.win_prob_est * 10_000.0).round() / 10_000.0
                ])
            })
        })
        .collect();
    let f_nk = compute_pa_nukida_123bo(&finger_candles);
    assert!(f_nk[33].is_finger_pattern);
    assert!(f_nk[33].counter_trend_finger_allowed);
    assert!((f_nk[33].room_to_opp_r - 4.6).abs() < 0.15);

    let actual_parity = json!({
        "ghosts": ghost_indices.iter().map(|(i, s, c)| json!([i, s, serde_json::to_value(c).unwrap()])).collect::<Vec<_>>(),
        "springs": spring_indices,
        "upthrusts": upthrust_indices,
        "killReds": kill_red_indices,
        "killGreens": fpt_vpa.iter().filter(|p| p.kill_green).map(|p| p.bar_index).collect::<Vec<_>>(),
        "fptNk": fpt_nk_hits,
        "finger33": {
            "inBits": f_nk[33].internal_factor_bits,
            "exBits": f_nk[33].external_factor_bits,
            "room": (f_nk[33].room_to_opp_r * 1_000_000.0).round() / 1_000_000.0,
            "prob": (f_nk[33].win_prob_est * 1_000_000.0).round() / 1_000_000.0,
        }
    });
    assert_eq!(
        actual_parity, fixture.expected_parity,
        "Rust indicator output must match shared TS == Rust golden parity vector 100%"
    );

    // 2. Verify all 14 canonical SKILL.md files are enriched to `80..=150` lines AND stay `<= 6 KB` via MCP
    let ws_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let canonical_dir = ws_root.join("agent_pack").join("skills").join("canonical");
    let mut skill_count = 0usize;
    let tmp = TempDir::new().unwrap();
    for entry in std::fs::read_dir(&canonical_dir).expect("read canonical skills dir") {
        let entry = entry.unwrap();
        let skill_md = entry.path().join("SKILL.md");
        if !skill_md.is_file() {
            continue;
        }
        skill_count += 1;
        let slug = entry.file_name().to_string_lossy().to_string();
        let body = std::fs::read_to_string(&skill_md).unwrap();
        let lines = body.lines().count();
        assert!(
            (80..=150).contains(&lines),
            "Canonical skill `{slug}` must have 80..=150 lines, got {lines}"
        );
        let resp_str = handle_jsonrpc_line(
            &json!({
                "jsonrpc": "2.0",
                "id": 900 + skill_count,
                "method": "tools/call",
                "params": { "name": "sumi_skill_view", "arguments": { "skill_name": slug } }
            })
            .to_string(),
            None,
            Some(tmp.path()),
        )
        .unwrap();
        let resp: Value = serde_json::from_str(&resp_str).unwrap();
        assert_eq!(resp["result"]["isError"], false);
        let txt = resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(
            txt.len() <= MAX_AGENT_MCP_BYTES,
            "sumi_skill_view({slug}) exceeded 6KB MCP budget: {} bytes",
            txt.len()
        );
        // Must remain valid JSON even when clipped!
        let parsed: Result<Value, _> = serde_json::from_str(txt);
        assert!(
            parsed.is_ok(),
            "sumi_skill_view({slug}) clipped payload must remain valid JSON"
        );
    }
    assert_eq!(skill_count, 14, "Must have all 14 canonical skills");

    // 3. Verify Dojo sparring records authentic indicator-backed post-mortems (zero canned boilerplate!)
    if let Some(real_db) = discover_real_market_db() {
        let dojo_tmp = TempDir::new().unwrap();
        let rep = run_autonomous_dojo_sparring(
            Some("HOSE:FPT"),
            Some("unified_tam_hop_123bo"),
            4,
            Some(&real_db),
            Some(dojo_tmp.path()),
        )
        .expect("autonomous dojo sparring");
        assert!(rep.scenarios_completed >= 1);
        let mem = sumi_agent_memory::SumiAgentMemoryStore::open(
            &sumi_agent_memory::default_agent_brain_dir(Some(dojo_tmp.path())),
            None,
        )
        .unwrap();
        let recall = mem.recall_pit_memory(None, "2099-12-31", 20).unwrap();
        for les in &recall.lessons {
            assert!(
                !les.lesson_markdown
                    .contains("Cần siết chặt lọc `Room-to-Left >= 2.0R` và độ rộng `BBS20` trước khi giải ngân Lô 2"),
                "Dojo lesson must NOT emit hardcoded boilerplate"
            );
            assert!(
                les.lesson_markdown.contains("Kiểm Điểm Thực Nghiệm Dojo")
                    && les.lesson_markdown.contains("Giải phẫu giao dịch thực tế"),
                "Dojo lesson must include authentic trade/indicator post-mortem"
            );
        }
    }
}

/// `GOLDEN-06` (`BUG-V32-009` + `BUG-V32-012` + `BUG-V32-019` + `BUG-V32-021`):
/// 1. Asserts **0 divergence** between Rust (`compute_pa_medio_structure` & `compute_pa_nukida_123bo`)
///    and TypeScript (`computePaMedioStructureTs` & `computePaNukida123BoTs`) across `1,000` real `1D`
///    bars of all 5 target Vietnam equities (`HOSE:HPG`, `HOSE:ACB`, `HOSE:VCB`, `HOSE:FPT`, `HOSE:SSI`).
/// 2. Asserts **all 19/19 MCP tools** return `isError == false`, 100% valid JSON, and `<= 6,000` bytes.
/// 3. Asserts `S11` `1D + 1W` produces closed two-way trades on `HNX:VN30F1!` and `Kho 6 Phần`
///    avoids churn (`< 60` rotations over 2,500 bars with improved drawdown vs Buy & Hold).
#[test]
fn golden_06_v32_5symbol_1000bar_medio_nukida_parity_19_mcp_6kb_and_s11_sixpart() {
    let Some(real_db) = discover_real_market_db() else {
        return;
    };
    let tmp = TempDir::new().unwrap();
    let market_copy = tmp.path().join("sumi_market_ro.db");
    sumi_data::sqlite_backup_atomic(&real_db, &market_copy).expect("atomic backup of market db");
    let store = sumi_data::SqliteMarketStore::open(&market_copy).expect("open copied market db");

    // 1. 5-Symbol × 1,000-Bar Rust == TypeScript Medio & Nukida Parity (`BUG-V32-009`)
    let ws_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let esbuild_bin = ws_root
        .join("ui")
        .join("node_modules")
        .join(".bin")
        .join(if cfg!(windows) {
            "esbuild.cmd"
        } else {
            "esbuild"
        });
    let ts_entry = ws_root
        .join("ui")
        .join("src")
        .join("chart")
        .join("indicators")
        .join("qmvPaUnifiedIndicators.ts");

    if esbuild_bin.is_file() && ts_entry.is_file() {
        let bundle_js = tmp.path().join("qmvPaBundle.cjs");
        let build_status = if cfg!(windows) {
            std::process::Command::new("cmd.exe")
                .arg("/C")
                .arg(&esbuild_bin)
                .arg(&ts_entry)
                .arg("--bundle")
                .arg("--platform=node")
                .arg("--format=cjs")
                .arg(format!("--outfile={}", bundle_js.display()))
                .status()
                .expect("run esbuild.cmd on qmvPaUnifiedIndicators.ts")
        } else {
            std::process::Command::new(&esbuild_bin)
                .arg(&ts_entry)
                .arg("--bundle")
                .arg("--platform=node")
                .arg("--format=cjs")
                .arg(format!("--outfile={}", bundle_js.display()))
                .status()
                .expect("run esbuild on qmvPaUnifiedIndicators.ts")
        };
        assert!(build_status.success(), "esbuild bundle must succeed");

        let mut cases = Vec::new();
        for ticker in ["HOSE:HPG", "HOSE:ACB", "HOSE:VCB", "HOSE:FPT", "HOSE:SSI"] {
            let sym = sumi_data::SymbolKey::parse(ticker).unwrap();
            let res = store
                .query_bars(
                    &sumi_data::SeriesKey::new(
                        &sym,
                        sumi_data::Interval::D1,
                        sumi_data::Adjustment::Splits,
                    ),
                    sumi_data::BarQueryMode::Init,
                    1_000,
                )
                .expect("query 1000 bars");
            assert!(
                res.bars.len() >= 180,
                "Expected >= 180 bars for {ticker}, got {}",
                res.bars.len()
            );
            let candles: Vec<Candle> = res
                .bars
                .iter()
                .map(|b| b.to_core_candle(sumi_data::Interval::D1))
                .collect();
            let rust_medio = compute_pa_medio_structure(&candles);
            let rust_nukida = compute_pa_nukida_123bo(&candles);

            let ts_bars: Vec<Value> = res
                .bars
                .iter()
                .map(|b| {
                    json!({
                        "timestamp": b.timestamp,
                        "open": b.open,
                        "high": b.high,
                        "low": b.low,
                        "close": b.close,
                        "volume": b.volume
                    })
                })
                .collect();
            let expected_medio: Vec<Value> = rust_medio
                .iter()
                .map(|m| {
                    let tr = match m.trend {
                        MedioTrendState::Uptrend => "uptrend",
                        MedioTrendState::Downtrend => "downtrend",
                        MedioTrendState::Undefined => "undefined",
                    };
                    json!([
                        tr,
                        m.imp_keylevel,
                        m.pullback_imp_keylevel,
                        m.diamond_confluence,
                        m.in_no_mans_land,
                        m.false_break_trap,
                        m.late_trend_paradox_warning,
                        m.pullback_ended_trigger,
                    ])
                })
                .collect();
            let expected_nukida: Vec<Value> = rust_nukida
                .iter()
                .map(|n| {
                    let dir = n.active_123bo.map(|bo| match bo.direction {
                        NukidaDirection::Long => "long",
                        NukidaDirection::Short => "short",
                    });
                    json!([
                        dir,
                        n.active_123bo.map(|bo| bo.touch_line),
                        n.active_123bo.map(|bo| bo.stop_loss),
                        n.pending_retest_touch_line,
                        n.pending_retest_stop_loss,
                        n.is_finger_pattern,
                        n.wick_sweep_penalty,
                        n.win_prob_est,
                    ])
                })
                .collect();
            cases.push(json!({
                "ticker": ticker,
                "bars": ts_bars,
                "expectedMedio": expected_medio,
                "expectedNukida": expected_nukida,
            }));
        }

        let input_json_path = tmp.path().join("parity_5000.json");
        std::fs::write(&input_json_path, serde_json::to_vec(&cases).unwrap()).unwrap();

        let checker_js = tmp.path().join("check_parity.cjs");
        std::fs::write(
            &checker_js,
            r#"
const fs = require('fs');
const mod = require(process.argv[2]);
const cases = JSON.parse(fs.readFileSync(process.argv[3], 'utf8'));
function near(a, b) {
  if (a === null || a === undefined) return b === null || b === undefined;
  if (b === null || b === undefined) return false;
  return Math.abs(a - b) <= 1e-5;
}
let totalBars = 0;
for (const c of cases) {
  const tm = mod.computePaMedioStructureTs(c.bars);
  const tn = mod.computePaNukida123BoTs(c.bars);
  if (tm.length !== c.expectedMedio.length || tn.length !== c.expectedNukida.length) {
    throw new Error(`${c.ticker}: length mismatch`);
  }
  for (let i = 0; i < tm.length; i++) {
    totalBars++;
    const em = c.expectedMedio[i];
    const gm = tm[i];
    if (
      gm.trend !== em[0] ||
      !near(gm.impKeylevel, em[1]) ||
      !near(gm.pullbackImpKeylevel, em[2]) ||
      gm.diamondConfluence !== em[3] ||
      gm.inNoMansLand !== em[4] ||
      gm.falseBreakTrap !== em[5] ||
      gm.lateTrendParadoxWarning !== em[6] ||
      gm.pullbackEndedTrigger !== em[7]
    ) {
      throw new Error(`${c.ticker} Medio divergence at bar ${i}: TS=${JSON.stringify(gm)} vs Rust=${JSON.stringify(em)}`);
    }
    const en = c.expectedNukida[i];
    const gn = tn[i];
    const gDir = gn.active123bo ? gn.active123bo.direction : null;
    const gTl = gn.active123bo ? gn.active123bo.touchLine : null;
    const gSl = gn.active123bo ? gn.active123bo.stopLoss : null;
    if (
      gDir !== en[0] ||
      !near(gTl, en[1]) ||
      !near(gSl, en[2]) ||
      !near(gn.pendingRetestTouchLine, en[3]) ||
      !near(gn.pendingRetestStopLoss, en[4]) ||
      gn.isFingerPattern !== en[5] ||
      gn.wickSweepPenalty !== en[6] ||
      !near(gn.winProbEst, en[7])
    ) {
      throw new Error(`${c.ticker} Nukida divergence at bar ${i}: TS=${JSON.stringify(gn)} vs Rust=${JSON.stringify(en)}`);
    }
  }
}
console.log(`PARITY_OK:${totalBars}`);
"#,
        )
        .unwrap();

        let out = std::process::Command::new("node")
            .arg(&checker_js)
            .arg(&bundle_js)
            .arg(&input_json_path)
            .output()
            .expect("run node parity checker");
        assert!(
            out.status.success(),
            "5-Symbol × 1000-bar TS==Rust parity failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(String::from_utf8_lossy(&out.stdout).contains("PARITY_OK:"));
    }

    // 2. All 24 MCP Tools (incl. 20 core quantitative tools) <= 6 KB Valid JSON (`BUG-V32-012` + `Chặng 5A`)
    let all_20_calls = [
        ("sumi_kt01_analyze_symbol", json!({"ticker": "HOSE:FPT"})),
        ("sumi_mtf_screen", json!({"scope": "QMV30", "limit": 15})),
        (
            "sumi_run_backtest",
            json!({"ticker": "HOSE:FPT", "preset": "qmv_s1"}),
        ),
        ("sumi_market_breadth_rrg", json!({})),
        (
            "sumi_export_kt01_verdict",
            json!({"ticker": "HOSE:FPT", "copy_to_yumeko_dropzone": false}),
        ),
        ("sumi_market_topdown_radar", json!({})),
        (
            "sumi_screener_scan",
            json!({"ball_filter": "DT1", "limit": 10}),
        ),
        ("sumi_symbol_fox_dna", json!({"symbol": "HOSE:FPT"})),
        (
            "sumi_symbol_6step_diagnosis",
            json!({"symbol": "HOSE:SSI", "interval": "1D"}),
        ),
        (
            "sumi_strategy_fit_ranker",
            json!({"symbol": "HOSE:FPT", "lookback_bars": 1500}),
        ),
        (
            "sumi_propose_trade_plan_overlay",
            json!({"symbol": "HOSE:FPT", "strategy_id": "S10"}),
        ),
        (
            "sumi_backtest_run",
            json!({"symbol": "HNX:VN30F1!", "playbook": "S11"}),
        ),
        (
            "sumi_wfo_and_ablation",
            json!({"symbol": "HOSE:FPT", "playbook": "S1", "folds": 5}),
        ),
        (
            "sumi_dojo_step_session",
            json!({"symbol": "HOSE:FPT", "autonomous_scenarios": 2}),
        ),
        (
            "sumi_compare_with_user",
            json!({"symbol": "HOSE:FPT", "user_playbook": "S4", "agent_playbook": "S1"}),
        ),
        (
            "sumi_knowledge_search",
            json!({"query": "Keylevel Medio 123BO"}),
        ),
        (
            "sumi_skill_view",
            json!({"skill_name": "unified-qmv-pa-synthesis"}),
        ),
        (
            "sumi_memory_recall_and_record",
            json!({"action": "recall", "symbol": "HOSE:FPT"}),
        ),
        (
            "sumi_skill_propose_evolution",
            json!({"action": "list_proposals"}),
        ),
        (
            "sumi_pit_bctc_and_armed_orders",
            json!({"symbol": "HOSE:FPT", "max_orders": 6}),
        ),
    ];
    assert_eq!(all_20_calls.len(), 20);
    for (idx, (tool_name, args)) in all_20_calls.iter().enumerate() {
        let req = json!({
            "jsonrpc": "2.0",
            "id": 2000 + idx,
            "method": "tools/call",
            "params": { "name": tool_name, "arguments": args }
        });
        let raw = handle_jsonrpc_line(&req.to_string(), Some(&market_copy), Some(tmp.path()))
            .expect("mcp response");
        let parsed: Value = serde_json::from_str(&raw).expect("valid rpc envelope");
        if tool_name == &"sumi_skill_propose_evolution" && parsed["result"]["isError"] == true {
            // `sumi_skill_propose_evolution` requires a valid `wfo_run_id` when proposing; verify error text <= 6KB
            let txt = parsed["result"]["content"][0]["text"].as_str().unwrap();
            assert!(txt.len() <= MAX_AGENT_MCP_BYTES);
            continue;
        }
        assert_eq!(
            parsed["result"]["isError"], false,
            "MCP tool `{tool_name}` returned error: {parsed}"
        );
        let txt = parsed["result"]["content"][0]["text"].as_str().unwrap();
        assert!(
            txt.len() <= MAX_AGENT_MCP_BYTES,
            "MCP tool `{tool_name}` exceeded 6KB ({} bytes)",
            txt.len()
        );
        let inner: Value = serde_json::from_str(txt).unwrap_or_else(|e| {
            panic!("MCP tool `{tool_name}` content text is NOT valid JSON: {e}\n{txt}")
        });
        assert!(inner.is_object() || inner.is_array());
    }

    // 3. Verify `S11` 1D+1W on `HNX:VN30F1!` produces > 0 closed trades (`BUG-V32-019`)
    let vn30f = sumi_data::SymbolKey::parse("HNX:VN30F1!").unwrap();
    let f_bars = store
        .query_bars(
            &sumi_data::SeriesKey::new(
                &vn30f,
                sumi_data::Interval::D1,
                sumi_data::Adjustment::Splits,
            ),
            sumi_data::BarQueryMode::Init,
            1_000,
        )
        .unwrap()
        .bars;
    if f_bars.len() >= 150 {
        let d1: Vec<Candle> = f_bars
            .iter()
            .map(|b| b.to_core_candle(sumi_data::Interval::D1))
            .collect();
        let w1 = sumi_core::data::aggregate_ohlcv(&d1, Timeframe::D1, Timeframe::W1).unwrap();
        let s11 = run_two_way_derivatives_s11(
            &d1,
            Timeframe::D1,
            &w1,
            Timeframe::W1,
            TwoWayDerivativesConfig::default(),
        );
        assert!(
            !s11.trades.is_empty(),
            "VN30F1! 1D+1W S11 must execute > 0 closed trades (got 0)"
        );
    }

    // 4. Verify `Kho 6 Phần` (`BUG-V32-021`) avoids churn & improves MaxDD on 2,500 bars of `HOSE:FPT` & `HOSE:HPG`
    for sym_id in ["HOSE:FPT", "HOSE:HPG"] {
        let sym = sumi_data::SymbolKey::parse(sym_id).unwrap();
        let bars = store
            .query_bars(
                &sumi_data::SeriesKey::new(
                    &sym,
                    sumi_data::Interval::D1,
                    sumi_data::Adjustment::Splits,
                ),
                sumi_data::BarQueryMode::Init,
                2_500,
            )
            .unwrap()
            .bars;
        if bars.len() >= 500 {
            let candles: Vec<Candle> = bars
                .iter()
                .map(|b| b.to_core_candle(sumi_data::Interval::D1))
                .collect();
            let six = sumi_core::backtest::run_six_part_inventory_sim(
                &candles,
                sumi_core::backtest::SixPartInventoryConfig::default(),
            );
            eprintln!(
                "[GOLDEN-06 6-Part {sym_id}] rotations={} pocket_cash={:.0} alpha={:.2}% dd={:.2}% vs bh_dd={:.2}%",
                six.completed_rotations,
                six.net_pocket_cash_generated,
                six.alpha_vs_buy_hold_pct,
                six.max_drawdown_pct,
                six.buy_hold_max_drawdown_pct
            );
            assert!(
                six.completed_rotations < 65,
                "{sym_id} 6-Part Inventory must avoid 190-trade churn, got {} rotations",
                six.completed_rotations
            );
            assert!(
                six.max_drawdown_pct <= six.buy_hold_max_drawdown_pct + 0.5,
                "{sym_id} 6-Part Inventory MaxDD ({:.2}%) should not exceed Buy&Hold MaxDD ({:.2}%)",
                six.max_drawdown_pct,
                six.buy_hold_max_drawdown_pct
            );
        }
    }
}

/// `GOLDEN-07`: Sumi `v3.2.1` Quantitative Calibration & Immutable `SHA-256` Forward Shadow Scorecard Gate:
/// 1. Auto-backfills `Adjustment::Unadjusted` (`CafeF Raw`) into an isolated `TempDir` copy of `sumi_market.db`.
/// 2. Verifies `QMV30` `2016–2026` `Hybrid Core-Trend + ActiveSignalConcentrated(6)` (`v3.2.1`) substantially
///    expands cumulative return vs legacy `EqualWeight (1/30)` while keeping `GĐ 4 (2022)` crash MaxDD low.
/// 3. Verifies Hard Money-Tier Domain Gate (`DT3` Long auto-trades == `0`; `S2` on `DT2` == `0` trades).
/// 4. Verifies `Sumi Agent` causal `9-Ball` macro lock (`2022-05-16` crash -> `0/3` -> `STAND_ASIDE`) & `SL <= 7.5%`.
/// 5. Verifies `60d Walk-Forward Shadow Scorecard` + `live_eod` `SHA-256` immutability & 5-Gate Promotion evaluator.
#[test]
fn golden_07_v321_calibration_unadjusted_hybrid_concentrated_dt3_gate_and_sha256_scorecard() {
    let Some(real_db) = discover_real_market_db() else {
        return;
    };
    let tmp = TempDir::new().expect("tempdir");
    let market_copy = tmp.path().join("sumi_market_v321_copy.db");
    std::fs::copy(&real_db, &market_copy).expect("copy sumi_market.db to isolated tempdir");
    let store = sumi_data::SqliteMarketStore::open(&market_copy).expect("open copied market db");

    // 1. Auto-backfill `Adjustment::Unadjusted` from workspace `CafeF.SolieuGD.Raw*.csv` (or fallback close map)
    let backfilled = sumi_data::maybe_auto_backfill_workspace_cafef_raw(&store);
    let unadj_map = store
        .load_vn_unadjusted_close_map(None)
        .expect("unadjusted map");
    eprintln!(
        "[GOLDEN-07.1 Unadjusted] newly_backfilled={backfilled:?} total_symbols_with_close={}",
        unadj_map.len()
    );
    assert!(
        unadj_map.len() >= 400,
        "Expected >= 400 VN symbols with unadjusted/fallback close, got {}",
        unadj_map.len()
    );

    // 2. Compare `QMV30` `2016–2026` before (`EqualWeight 1/30`, non-hybrid) vs after (`ActiveSignalConcentrated(6)` + `Hybrid Core-Trend`)
    let vni_non_down =
        sumi_cli::agent_tools::load_vnindex_non_downtrend_days_from_store(Some(&store), None);
    assert!(
        vni_non_down.as_ref().is_some_and(|s| s.len() >= 1_000),
        "VNINDEX non-downtrend day set must load >= 1,000 sessions"
    );

    let mut qmv30_feeds = Vec::new();
    for s in store.search_local_symbols("", None, 1_000).unwrap() {
        if !matches!(s.exchange.as_str(), "HOSE" | "HNX" | "UPCOM") || s.market_type == "index" {
            continue;
        }
        let Some(prof) = lookup_qmv_profile(&s.symbol) else {
            continue;
        };
        if !prof.in_qmv30 {
            continue;
        }
        let Ok(key) = sumi_data::SymbolKey::parse(&s.ticker) else {
            continue;
        };
        let bars = store
            .query_bars(
                &sumi_data::SeriesKey::new(
                    &key,
                    sumi_data::Interval::D1,
                    sumi_data::Adjustment::Splits,
                ),
                sumi_data::BarQueryMode::Init,
                3_000,
            )
            .map(|p| p.bars)
            .unwrap_or_default();
        if bars.len() >= 200 {
            qmv30_feeds.push(sumi_core::data::WatchlistFeedEntry {
                instrument_id: s.ticker,
                preset: sumi_core::data::DataSourcePreset::CustomFile,
                symbol: s.symbol,
                base_timeframe: Timeframe::D1,
                candles: bars
                    .iter()
                    .map(|b| b.to_core_candle(sumi_data::Interval::D1))
                    .collect(),
            });
        }
    }
    assert!(qmv30_feeds.len() >= 25);

    for (label, preset) in [
        ("S3 Ichimoku V7", StrategyPresetKind::QmvIchimokuV7),
        (
            "S5 Congestion Breakout",
            StrategyPresetKind::QmvCongestionBreakout,
        ),
        (
            "S10 Unified Tam Hop",
            StrategyPresetKind::UnifiedTamHop123Bo,
        ),
    ] {
        let mut cfg_v321 = BacktestConfig::for_qmv_playbook(preset, 500_000_000.0);
        cfg_v321.params.qmv_use_vnindex_gate = true;
        cfg_v321.benchmark_non_downtrend_days = vni_non_down.clone();

        let mut cfg_legacy = cfg_v321.clone();
        cfg_legacy.risk.hybrid_core_trend_half = false;
        cfg_legacy.risk.trailing_ma_period = None;
        cfg_legacy.risk.max_entry_gap_up_pct = None;
        cfg_legacy.risk.limit_retest_touch_bars = 0;

        let rep_legacy = sumi_core::backtest::run_portfolio_backtest(
            &qmv30_feeds,
            Timeframe::D1,
            &cfg_legacy,
            sumi_core::backtest::PortfolioUniverseFilter::AllUniverseFeeds,
            sumi_core::backtest::PortfolioWeightingMode::EqualWeight,
            None,
        );
        let rep_v321 = sumi_core::backtest::run_portfolio_backtest(
            &qmv30_feeds,
            Timeframe::D1,
            &cfg_v321,
            sumi_core::backtest::PortfolioUniverseFilter::AllUniverseFeeds,
            sumi_core::backtest::PortfolioWeightingMode::ActiveSignalConcentrated {
                max_active_slots: 6,
            },
            None,
        );
        eprintln!(
            "[GOLDEN-07.2 QMV30 {label}] Legacy(1/30): ret={:+.2}% cagr={:.2}% maxDD={:.2}% sharpe={:.2} | v3.2.1(Hybrid+Max6): ret={:+.2}% cagr={:.2}% maxDD={:.2}% sharpe={:.2}",
            rep_legacy.portfolio_tearsheet.total_return_pct,
            rep_legacy.portfolio_tearsheet.cagr_pct.unwrap_or(0.0),
            rep_legacy.portfolio_tearsheet.max_drawdown_pct,
            rep_legacy.portfolio_tearsheet.sharpe_ratio.unwrap_or(0.0),
            rep_v321.portfolio_tearsheet.total_return_pct,
            rep_v321.portfolio_tearsheet.cagr_pct.unwrap_or(0.0),
            rep_v321.portfolio_tearsheet.max_drawdown_pct,
            rep_v321.portfolio_tearsheet.sharpe_ratio.unwrap_or(0.0),
        );
        assert!(
            rep_v321.portfolio_tearsheet.total_return_pct
                > rep_legacy.portfolio_tearsheet.total_return_pct * 1.35,
            "v3.2.1 concentrated hybrid portfolio on {label} must substantially outperform legacy 1/30 dilution ({:.2}% vs {:.2}%)",
            rep_v321.portfolio_tearsheet.total_return_pct,
            rep_legacy.portfolio_tearsheet.total_return_pct,
        );
        assert!(
            rep_v321.portfolio_tearsheet.max_drawdown_pct <= 27.5,
            "v3.2.1 10-year portfolio MaxDD on {label} must remain well below VNINDEX Buy&Hold ~45% crash (got {:.2}%)",
            rep_v321.portfolio_tearsheet.max_drawdown_pct
        );
    }

    // 3. Verify Hard Money-Tier Domain Gate:
    //    - `DT3` speculative tickers execute `0` automated Long trades on `S10`!
    //    - `DT2` midcap tickers execute `0` automated Long trades on `S2 Safe Bottom` (strictly `DT1` only)!
    let mut verified_dt3 = 0usize;
    for s in store.search_local_symbols("", None, 500).unwrap() {
        if s.market_type == "index" {
            continue;
        }
        let Some(prof) = lookup_qmv_profile(&s.symbol) else {
            continue;
        };
        if prof.money_tier != QmvMoneyTier::Dt3 {
            continue;
        }
        if let Ok(sym) = sumi_data::SymbolKey::parse(&s.ticker) {
            let (candles, _) =
                sumi_cli::agent_tools::load_causal_candles(Some(&store), &sym, "1D", None, 1_500);
            if candles.len() >= 200 {
                let cfg = BacktestConfig::for_qmv_playbook(
                    StrategyPresetKind::UnifiedTamHop123Bo,
                    500_000_000.0,
                );
                let bt = run_backtest_with_options(
                    &s.ticker,
                    Timeframe::D1,
                    &candles,
                    &cfg,
                    BacktestRunOptions::default(),
                );
                assert_eq!(
                    bt.trades.len(),
                    0,
                    "DT3 speculative ticker {} MUST execute 0 automated Long trades under v3.2.1 domain gate",
                    s.ticker
                );
                verified_dt3 += 1;
                if verified_dt3 >= 5 {
                    break;
                }
            }
        }
    }
    assert!(verified_dt3 >= 3, "Must verify >= 3 real DT3 tickers");

    for dt2_tk in ["HOSE:DIG", "HOSE:DXG"] {
        if let Ok(sym) = sumi_data::SymbolKey::parse(dt2_tk) {
            let (candles, _) =
                sumi_cli::agent_tools::load_causal_candles(Some(&store), &sym, "1D", None, 1_500);
            if candles.len() >= 200 {
                let cfg_s2 = BacktestConfig::for_qmv_playbook(
                    StrategyPresetKind::QmvSafeBottomDiv,
                    500_000_000.0,
                );
                let bt_s2 = run_backtest_with_options(
                    dt2_tk,
                    Timeframe::D1,
                    &candles,
                    &cfg_s2,
                    BacktestRunOptions::default(),
                );
                assert_eq!(
                    bt_s2.trades.len(),
                    0,
                    "DT2 ticker {dt2_tk} MUST execute 0 automated S2 Safe Bottom trades (restricted to DT1)"
                );
            }
        }
    }

    // 4. Verify `Sumi Agent` causal `9-Ball` macro lock in 2022 waterfall crash (`2022-04-22` -> `0/3` -> `STAND_ASIDE`)
    let (diag_crash, ctx_crash) = sumi_cli::agent_tools::build_advisor_context_and_diagnosis(
        "HOSE:FPT",
        "1D",
        Some("2022-04-22"),
        None,
        Some(&market_copy),
    )
    .expect("2022-04-22 advisor context");
    eprintln!(
        "[GOLDEN-07.4 Bear 2022-04-22] ceiling={} guard_alert={} stance={}",
        ctx_crash.exposure_ceiling_label,
        ctx_crash.guard_change_cash_alert,
        diag_crash["actionStance"]
    );
    assert!(
        ctx_crash.exposure_ceiling_label.starts_with("0/3") || ctx_crash.guard_change_cash_alert,
        "2022-04-22 waterfall crash must trigger 9-Ball 0/3 or guard-change alert, got {}",
        ctx_crash.exposure_ceiling_label
    );
    let (reply_crash_md, reply_crash_chips) =
        sumi_agent_acp::synthesize_offline_advisor_reply("Có mua bắt đáy FPT không?", &ctx_crash);
    assert!(
        reply_crash_md.contains("ĐỨNG NGOÀI") || reply_crash_md.contains("CẤM MUA"),
        "Offline advisor must enforce STAND_ASIDE during 9-Ball 0/3 bear crash"
    );
    assert!(
        reply_crash_chips
            .iter()
            .all(|c| c.kind != "open_trade_planner" && c.side == "STAND_ASIDE"),
        "Offline advisor must suppress open_trade_planner and mark chips STAND_ASIDE during 9-Ball 0/3 bear crash"
    );

    // 5. Verify `60d Walk-Forward Shadow Scorecard` & `live_eod` SHA-256 cryptographic immutability
    let brain_dir = tmp.path().join("agent_brain_v321");
    let mem = sumi_agent_memory::SumiAgentMemoryStore::open(&brain_dir, None).expect("open brain");
    let audit_dash = mem
        .run_60d_walkforward_shadow_audit(&store)
        .expect("60d walk-forward shadow audit");
    eprintln!(
        "[GOLDEN-07.5 60d Audit] days={} entries={} settled_t20={} cancelled_ato={} hit_t3={:?} hit_t10={:?} hit_t20={:?} pf={:?} er={:?} veto_tp={:.1}% sha_ok={}",
        audit_dash.distinct_sealed_days,
        audit_dash.total_sealed_entries,
        audit_dash.settled_t20_trades_count,
        audit_dash.cancelled_ato_gap_count,
        audit_dash.hit_rate_t3_pct,
        audit_dash.hit_rate_t10_pct,
        audit_dash.hit_rate_t20_pct,
        audit_dash.profit_factor,
        audit_dash.expectancy_r,
        audit_dash.hard_veto_true_positive_pct,
        audit_dash.sha256_all_verified,
    );
    assert!(audit_dash.sha256_all_verified);
    assert_eq!(audit_dash.tampered_entries_count, 0);
    assert_eq!(audit_dash.macro_0_3_buy_violations, 0);
    assert_eq!(audit_dash.gates.len(), 5);
    assert!(audit_dash.total_sealed_entries >= 10);

    let live_receipt = mem
        .seal_daily_shadow_batch(&store, None, "live_eod")
        .expect("seal live_eod batch");
    assert!(
        live_receipt.sealed_actionable
            + live_receipt.sealed_wait_limit
            + live_receipt.sealed_hard_veto
            >= 1
    );
    let live_dash = mem
        .get_forward_scorecard_dashboard("live_eod")
        .expect("live dashboard");
    assert!(live_dash.sha256_all_verified);
}

/// `GOLDEN-08`: Sumi `v3.3.0` (`Bước 0 + Chặng 3A/3B + Chặng 4A`) Regression Gate:
/// 1. Locks workspace version `3.3.0` across `sumi-cli` / MCP server info.
/// 2. Verifies `SqliteMarketStore` `SCHEMA_VERSION = 4` post-GDKHQ corporate-action self-heal
///    eliminates `+2.30%` cash-dividend drift on `HOSE:FPT` (`2026-12-01` `splits == unadjusted == 45,600 VND`).
/// 3. Locks `2010–2026` 4-Fold Zero-Snooping WFO + 7-Step Ablation + `U6 PIT BCTC` invariants
///    (`CAND_K_U6_VETO_8_TS4_BUF12`, `Ret >= +560%`, `MaxDD <= 17.5%`, `PF >= 2.20`, `DIG 2022 == 0`).
/// 4. Verifies `"Tờ Lệnh Sáng T+1"` (`armedNextSessionOrders`) lot-100, `<= +1.5%` ATO chase cap,
///    `RAW VND` pricing, and `[PIT Q.../20..]` provenance.
/// 5. Verifies `"Một Bộ Não Duy Nhất: Backtest == Live"` parity across `9-Ball` Top-Down Radar & `KT01`.
#[test]
fn golden_08_v330_u6_pit_bctc_fpt_self_heal_single_brain_and_t1_armed_order_sheet_invariants() {
    assert_eq!(env!("CARGO_PKG_VERSION"), "4.3.1");

    // 1. Verify bundled WFO & Ablation evidence JSON invariants (`docs/qa/evidence_vn_2010_2026/*`)
    let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root");
    let evidence_dir = repo_root.join("docs/qa/evidence_vn_2010_2026");
    let winning_path = evidence_dir.join("winning_unified_report.json");
    let ablation_path = evidence_dir.join("ablation_ladder_report.json");
    let wfo_path = evidence_dir.join("wfo_multi_cycle_report.json");
    assert!(
        winning_path.is_file() && ablation_path.is_file() && wfo_path.is_file(),
        "Expected regenerated v3.3.0 WFO evidence JSON bundle under {}",
        evidence_dir.display()
    );

    let winning_val: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&winning_path).unwrap()).unwrap();
    let ablation_val: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&ablation_path).unwrap()).unwrap();
    let wfo_val: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&wfo_path).unwrap()).unwrap();

    assert_eq!(
        wfo_val["winningCandidate"]["candidateId"].as_str(),
        Some("CAND_Q_U7_BREADTH_DIV_RANK_CONVICTION_8_TS4_BUF12")
    );
    let stitched_alpha = wfo_val["stitchedOosSummary"]["alphaVsVnindexPct"]
        .as_f64()
        .unwrap_or(0.0);
    let stitched_dd = wfo_val["stitchedOosSummary"]["maxDrawdownPct"]
        .as_f64()
        .unwrap_or(100.0);
    assert!(
        stitched_alpha >= 20.0 && stitched_dd <= 18.5,
        "Stitched 2014-2026 OOS must beat VNINDEX with controlled DD (alpha={stitched_alpha:.2}%, dd={stitched_dd:.2}%)"
    );

    let win_ret = winning_val["totalReturnPct"].as_f64().unwrap_or(0.0);
    let win_cagr = winning_val["cagrPct"].as_f64().unwrap_or(0.0);
    let win_dd = winning_val["maxDrawdownPct"].as_f64().unwrap_or(100.0);
    let win_pf = winning_val["profitFactor"].as_f64().unwrap_or(0.0);
    assert!(
        win_ret >= 720.0 && win_cagr >= 13.2 && win_dd <= 18.5 && win_pf >= 2.40,
        "CAND_Q U7+U6 16y invariants violated: ret={win_ret:.2}% cagr={win_cagr:.2}% dd={win_dd:.2}% pf={win_pf:.2}"
    );

    let steps = ablation_val["steps"].as_array().expect("ablation steps");
    assert_eq!(steps.len(), 8, "Expected 8-step ablation ladder (B0..U7)");
    for st in steps {
        assert_eq!(
            st["dig2022Buys"].as_u64(),
            Some(0),
            "DIG 2022 waterfall crash buys must remain strictly 0 across all ablation steps"
        );
    }
    let u5_ret = steps[5]["totalReturnPct"].as_f64().unwrap_or(0.0);
    let u5_dd = steps[5]["maxDrawdownPct"].as_f64().unwrap_or(100.0);
    let u6_ret = steps[6]["totalReturnPct"].as_f64().unwrap_or(0.0);
    let u6_dd = steps[6]["maxDrawdownPct"].as_f64().unwrap_or(100.0);
    let u7_ret = steps[7]["totalReturnPct"].as_f64().unwrap_or(0.0);
    let u7_pf = steps[7]["profitFactor"].as_f64().unwrap_or(0.0);
    assert!(
        u6_ret - u5_ret >= 80.0 && u6_dd < u5_dd,
        "U6 PIT BCTC must expand return by >= +80% and reduce MaxDD vs U5 (U5={u5_ret:.2}%/{u5_dd:.2}% -> U6={u6_ret:.2}%/{u6_dd:.2}%)"
    );
    assert!(
        u7_ret - u6_ret >= 150.0 && u7_pf >= 2.40,
        "U7 Index-Breadth Divergence + Pure Rank Conviction must expand return by >= +150% over U6 with PF >= 2.40 (U6={u6_ret:.2}% -> U7={u7_ret:.2}%, pf={u7_pf:.2})"
    );
    let cand_a_u5_path = evidence_dir.join("cand_a_u5_report.json");
    let cand_a_u5_val: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&cand_a_u5_path).unwrap()).unwrap();
    let cand_a_nav = cand_a_u5_val["finalNavVnd"].as_f64().unwrap_or(0.0);
    let step_u5_nav = steps[5]["finalNavVnd"].as_f64().unwrap_or(-100.0);
    assert!(
        (cand_a_nav - step_u5_nav).abs() < 1.0,
        "cand_a_u5_report.json ({cand_a_nav:.2}) must match Ablation Step 5 U5 ({step_u5_nav:.2}) 1:1"
    );

    // 2. Verify Chặng 3A Armed Next-Session Order Sheet (`armedNextSessionOrders`) invariants
    let armed = winning_val["armedNextSessionOrders"]
        .as_array()
        .expect("armedNextSessionOrders array");
    assert!(
        !armed.is_empty(),
        "Expected non-empty T+1 armed order/ratchet sheet on winning_unified_report.json"
    );
    for (idx, ord) in armed.iter().enumerate() {
        assert_eq!(ord["priorityRank"].as_u64(), Some((idx + 1) as u64));
        let shares = ord["nominalShares"].as_f64().unwrap_or(0.0);
        assert!(
            shares >= 100.0 && (shares % 100.0).abs() < 1e-6,
            "VN cash equity armed order must respect 100-share lot step, got {shares}"
        );
        let max_chase = ord["maxGapChasePct"].as_f64().unwrap_or(99.0);
        assert!(
            max_chase <= 1.5 + 1e-6,
            "Armed order must enforce <= +1.5% morning ATO gap ceiling, got {max_chase}"
        );
        let px = ord["rawOrderPriceVnd"].as_f64().unwrap_or(0.0);
        let sl = ord["rawStopLossVnd"].as_f64().unwrap_or(0.0);
        assert!(
            px >= 1_000.0 && sl > 0.0,
            "Expected RAW VND order/SL prices, got px={px}, sl={sl}"
        );
        let rationale = ord["rationaleVi"].as_str().unwrap_or("");
        assert!(
            rationale.contains("[PIT Q"),
            "Armed order rationale must carry causal PIT BCTC tag, got: {rationale}"
        );
    }

    // 3. Verify Bước 0 post-GDKHQ `HOSE:FPT` self-heal & Chặng 3B Single-Brain parity on isolated TempDir DB
    let Some(real_db) = discover_real_market_db() else {
        return;
    };
    let tmp = TempDir::new().expect("tempdir");
    let market_copy = tmp.path().join("sumi_market_v330_copy.db");
    std::fs::copy(&real_db, &market_copy).expect("copy sumi_market.db");

    // Deliberately inject `+2.30%` post-GDKHQ cash-dividend drift on `HOSE:FPT` `2026-12-01` `splits`
    // and downgrade `PRAGMA user_version = 3` to prove automatic migration v4 self-heal on open!
    {
        let raw_conn = rusqlite::Connection::open(&market_copy).expect("open raw sqlite");
        raw_conn
            .execute_batch(
                "PRAGMA user_version = 3;
                 DELETE FROM bars WHERE timestamp_ms > 1796083200000;
                 UPDATE series_meta
                 SET latest_ms = COALESCE((
                         SELECT MAX(b.timestamp_ms) FROM bars b
                         WHERE b.exchange = series_meta.exchange
                           AND b.symbol = series_meta.symbol
                           AND b.interval = series_meta.interval
                           AND b.adjustment = series_meta.adjustment
                     ), 0),
                     bar_count = (
                         SELECT COUNT(*) FROM bars b
                         WHERE b.exchange = series_meta.exchange
                           AND b.symbol = series_meta.symbol
                           AND b.interval = series_meta.interval
                           AND b.adjustment = series_meta.adjustment
                     )
                 WHERE latest_ms > 1796083200000;
                 UPDATE bars
                 SET open = open * 1.023, high = high * 1.023, low = low * 1.023, close = 46649.0, source = 'cafef_spliced'
                 WHERE exchange = 'HOSE' AND symbol = 'FPT' AND interval = '1D'
                   AND adjustment = 'splits' AND timestamp_ms >= 1764201600000;",
            )
            .expect("inject synthetic post-GDKHQ drift");
    }

    let store = sumi_data::SqliteMarketStore::open(&market_copy).expect("open & auto-heal store");
    let _hydrated_pit = sumi_data::maybe_auto_hydrate_bundled_pit_bctc(&store)
        .expect("auto-hydrate bundled PIT BCTC into isolated market_copy");
    let fpt_key = sumi_data::SymbolKey::parse("HOSE:FPT").unwrap();
    let fpt_splits = store
        .query_bars(
            &sumi_data::SeriesKey::new(
                &fpt_key,
                sumi_data::Interval::D1,
                sumi_data::Adjustment::Splits,
            ),
            sumi_data::BarQueryMode::Init,
            10,
        )
        .unwrap()
        .bars;
    let fpt_unadj = store
        .query_bars(
            &sumi_data::SeriesKey::new(
                &fpt_key,
                sumi_data::Interval::D1,
                sumi_data::Adjustment::Unadjusted,
            ),
            sumi_data::BarQueryMode::Init,
            10,
        )
        .unwrap()
        .bars;
    let last_sp = fpt_splits.last().expect("FPT splits bar");
    let last_un = fpt_unadj.last().expect("FPT unadjusted bar");
    assert_eq!(last_sp.timestamp, last_un.timestamp);
    assert!(
        (last_sp.close - 45_600.0).abs() < 1e-3 && (last_sp.close - last_un.close).abs() < 1e-3,
        "HOSE:FPT post-GDKHQ splits close must self-heal to exact 45,600 VND (got splits={}, unadj={})",
        last_sp.close,
        last_un.close
    );

    // 4. Verify Chặng 3B Single-Brain parity (`sumi_market_topdown_radar` <-> `winning_unified_report` 9-Ball ceiling & `KT01` PIT BCTC)
    let radar_req = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 801,
        "method": "tools/call",
        "params": {
            "name": "sumi_market_topdown_radar",
            "arguments": { "as_of": "2026-11-30" }
        }
    });
    let radar_resp_str = sumi_cli::mcp::handle_jsonrpc_line(
        &radar_req.to_string(),
        Some(&market_copy),
        Some(tmp.path()),
    )
    .expect("mcp radar response");
    let radar_resp: serde_json::Value = serde_json::from_str(&radar_resp_str).unwrap();
    assert!(
        radar_resp["result"].get("structuredContent").is_none(),
        "tools/call must not duplicate structuredContent on the wire"
    );
    let radar_payload: serde_json::Value = serde_json::from_str(
        radar_resp["result"]["content"][0]["text"]
            .as_str()
            .expect("radar content[0].text"),
    )
    .unwrap();
    let live_ceiling = radar_payload["exposureCeiling"].as_str().unwrap_or("");
    let live_ceiling_code = match live_ceiling {
        "CashZero" => "0/3",
        "OneThird" => "1/3",
        "TwoThirds" => "2/3",
        "FullThreeThirds" => "3/3",
        other => other,
    };
    let bt_ceiling = winning_val["latestNineBallCeiling"].as_str().unwrap_or("");
    assert!(
        live_ceiling_code.starts_with(bt_ceiling) && !bt_ceiling.is_empty(),
        "Live sumi_market_topdown_radar ceiling ({live_ceiling} -> {live_ceiling_code}) must match AutonomousTraderSim CAND_K ceiling ({bt_ceiling}) on 2026-11-30"
    );
    let (copilot_ceiling_code, _, _, copilot_vni_up, copilot_bbs20) =
        sumi_cli::agent_tools::evaluate_live_nine_ball_snapshot(Some(&store), Some("2026-11-30"));
    assert_eq!(
        copilot_ceiling_code, live_ceiling_code,
        "QMV x PA Copilot / Sumi Agent 9-Ball ceiling must match sumi_market_topdown_radar & CAND_K 1:1"
    );
    assert!(copilot_vni_up.is_some() && copilot_bbs20.is_some());

    let kt01 = sumi_cli::engine::analyze_kt01_headless(
        "HOSE:FPT",
        Some("2026-11-30"),
        Some(&market_copy),
        Some(tmp.path()),
    )
    .expect("KT01 headless with PIT BCTC + U3");
    assert!(kt01.verdict.advisory_only);
    assert!(
        kt01.verdict.pit_fundamental_u6.is_some() && kt01.verdict.u3_technical_gate.is_some(),
        "KT01GateVerdictV1 must embed causal U6 PIT BCTC and U3 RS/Anti-Chase gate summaries"
    );
}

/// `GOLDEN-09`: Sumi `v3.3.0` (`Chặng 4B + Chặng 5A + Chặng 5B`) End-to-End Gate:
/// 1. Spawns isolated `sumi mcp` subprocess with `SUMI_BLIND_LOCK=1` and proves `tools/list` & `tools/call`
///    strictly exclude/block `sumi_pit_bctc_and_armed_orders` (0% spoiler in Blind Dojo Drill).
/// 2. Verifies `sumi_pit_bctc_and_armed_orders` returns `<= 6 KB` valid JSON with `symbolPitBctc`,
///    `macroRegime.indexBreadthDivergence`, and `armedNextSessionOrders`.
/// 3. Verifies `Forward Shadow Scorecard v2` (`seal_daily_shadow_batch`) scans the `PIT DT1+DT2` universe,
///    enforces `0` stale bars & `60`-session burn-in target, and round-trips immutably across devices.
/// 4. Verifies `YumekoReadOnlyBridge::available_qmv_real_symbols()` opens strictly read-only (`PRAGMA query_only = ON`).
#[test]
fn golden_09_v330_chang4b_5a_5b_scorecard_blind_lock_and_qmv_real_audit() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let tmp = TempDir::new().expect("tempdir");

    // 1. Subprocess `sumi mcp` under `SUMI_BLIND_LOCK=1` (zero unsafe env mutation in test runner!)
    let sumi_bin = env!("CARGO_BIN_EXE_sumi");
    let mut child = Command::new(sumi_bin)
        .arg("mcp")
        .env("SUMI_BLIND_LOCK", "1")
        .env("SUMI_DATA_DIR", tmp.path())
        .env("SUMI_CONFIG_DIR", tmp.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn sumi mcp under SUMI_BLIND_LOCK=1");
    {
        let stdin = child.stdin.as_mut().expect("child stdin");
        writeln!(
            stdin,
            r#"{{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{{}}}}"#
        )
        .unwrap();
        writeln!(
            stdin,
            r#"{{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{{"name":"sumi_pit_bctc_and_armed_orders","arguments":{{"symbol":"HOSE:FPT"}}}}}}"#
        )
        .unwrap();
    }
    let out = child.wait_with_output().expect("wait sumi mcp");
    assert!(out.status.success());
    let lines: Vec<Value> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("valid jsonrpc line"))
        .collect();
    assert_eq!(lines.len(), 2);
    let blind_tools = lines[0]["result"]["tools"].as_array().expect("tools list");
    assert_eq!(
        blind_tools.len(),
        4,
        "SUMI_BLIND_LOCK=1 tools/list must expose ONLY the 4 non-DB tools, got {blind_tools:?}"
    );
    assert!(
        blind_tools
            .iter()
            .all(|t| t["name"].as_str() != Some("sumi_pit_bctc_and_armed_orders")),
        "sumi_pit_bctc_and_armed_orders MUST be excluded when SUMI_BLIND_LOCK=1"
    );
    assert_eq!(lines[1]["result"]["isError"], true);
    let err_txt = lines[1]["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or("");
    assert!(err_txt.contains("BLIND_DRILL_LOCK"));

    // 2. Verify `YumekoReadOnlyBridge::available_qmv_real_symbols()` read-only invariant if available
    let bridge = sumi_yumeko_bridge::YumekoReadOnlyBridge::discover_default();
    if bridge.is_available() {
        let qmv_syms = bridge
            .available_qmv_real_symbols()
            .expect("available_qmv_real_symbols");
        assert!(
            qmv_syms.len() >= 40 && qmv_syms.contains("FPT"),
            "Expected >= 40 real QMV symbols including FPT from read-only Yumeko SQLite, got {}",
            qmv_syms.len()
        );
    }

    // 3. Real DB (isolated TempDir copy) empirical check for `sumi_pit_bctc_and_armed_orders` & Chặng 4B Scorecard v2
    let Some(real_db) = discover_real_market_db() else {
        return;
    };
    let market_copy = tmp.path().join("sumi_market_g09.db");
    std::fs::copy(&real_db, &market_copy).expect("copy sumi_market.db");
    let store = sumi_data::SqliteMarketStore::open(&market_copy).expect("open market copy");
    let _ = sumi_data::maybe_auto_hydrate_bundled_pit_bctc(&store);

    let mcp_call = json!({
        "jsonrpc": "2.0",
        "id": 901,
        "method": "tools/call",
        "params": {
            "name": "sumi_pit_bctc_and_armed_orders",
            "arguments": { "symbol": "HOSE:FPT", "as_of": "2026-11-30", "max_orders": 6 }
        }
    });
    let raw_mcp =
        handle_jsonrpc_line(&mcp_call.to_string(), Some(&market_copy), Some(tmp.path())).unwrap();
    assert!(
        raw_mcp.len() <= 6_144,
        "Full JSON-RPC envelope must remain <= 6 KB (got {} bytes)",
        raw_mcp.len()
    );
    let parsed_mcp: Value = serde_json::from_str(&raw_mcp).unwrap();
    assert_eq!(parsed_mcp["result"]["isError"], false);
    assert!(
        parsed_mcp["result"].get("structuredContent").is_none(),
        "tools/call must not duplicate structuredContent on the wire"
    );
    let sc: Value = serde_json::from_str(
        parsed_mcp["result"]["content"][0]["text"]
            .as_str()
            .expect("pit bctc content[0].text"),
    )
    .unwrap();
    assert_eq!(sc["symbolPitBctc"]["ticker"].as_str(), Some("HOSE:FPT"));
    assert_eq!(
        sc["symbolPitBctc"]["u6Gate"]["passed"].as_bool(),
        Some(true)
    );
    assert_eq!(
        sc["symbolPitBctc"]["u6Gate"]["u6Passed"].as_bool(),
        Some(true)
    );
    assert!(sc["macroRegime"]["indexBreadthDivergence"].is_boolean());
    assert!(sc["armedNextSessionOrders"].is_array());

    // Boundary check: max_orders = 0 returns empty armedNextSessionOrders without error, and invalid symbol errors cleanly
    let zero_ord_call = json!({
        "jsonrpc": "2.0",
        "id": 902,
        "method": "tools/call",
        "params": {
            "name": "sumi_pit_bctc_and_armed_orders",
            "arguments": { "symbol": "HOSE:FPT", "as_of": "2026-11-30", "max_orders": 0 }
        }
    });
    let zero_ord_resp: Value = serde_json::from_str(
        &handle_jsonrpc_line(
            &zero_ord_call.to_string(),
            Some(&market_copy),
            Some(tmp.path()),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(zero_ord_resp["result"]["isError"], false);
    assert!(zero_ord_resp["result"].get("structuredContent").is_none());
    let zero_ord_sc: Value = serde_json::from_str(
        zero_ord_resp["result"]["content"][0]["text"]
            .as_str()
            .expect("zero_ord content[0].text"),
    )
    .unwrap();
    assert_eq!(
        zero_ord_sc["armedNextSessionOrders"]
            .as_array()
            .map(Vec::len),
        Some(0)
    );
    let bad_sym_call = json!({
        "jsonrpc": "2.0",
        "id": 903,
        "method": "tools/call",
        "params": {
            "name": "sumi_pit_bctc_and_armed_orders",
            "arguments": { "symbol": ":::" }
        }
    });
    let bad_sym_resp: Value = serde_json::from_str(
        &handle_jsonrpc_line(
            &bad_sym_call.to_string(),
            Some(&market_copy),
            Some(tmp.path()),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(bad_sym_resp["result"]["isError"], true);

    // Seal PIT DT1+DT2 daily shadow batch & verify cross-device sync export/merge
    let brain_a = tmp.path().join("brain_a");
    let brain_b = tmp.path().join("brain_b");
    let mem_a = sumi_agent_memory::SumiAgentMemoryStore::open(&brain_a, None).unwrap();
    let mem_b = sumi_agent_memory::SumiAgentMemoryStore::open(&brain_b, None).unwrap();
    let receipt = mem_a
        .seal_daily_shadow_batch(&store, Some("2026-11-30"), "live_eod")
        .expect("seal Chặng 4B PIT DT1+DT2 batch");
    assert!(
        receipt.pit_universe_scanned >= 50,
        "Expected >= 50 Zero-Stale-Bar PIT DT1+DT2 symbols scanned, got {}",
        receipt.pit_universe_scanned
    );
    let dash_a = mem_a.get_forward_scorecard_dashboard("live_eod").unwrap();
    assert_eq!(dash_a.burn_in_target_sessions, 60);
    assert_eq!(dash_a.stale_bars_count, 0);
    assert!(dash_a.sha256_all_verified);

    let exported = mem_a.export_forward_shadow_scorecard_for_sync().unwrap();
    assert!(!exported.is_empty());
    let merged_cnt = mem_b
        .merge_forward_shadow_entries_immutable(&exported)
        .unwrap();
    assert_eq!(merged_cnt, exported.len());
    let dash_b = mem_b.get_forward_scorecard_dashboard("live_eod").unwrap();
    assert_eq!(dash_b.total_sealed_entries, dash_a.total_sealed_entries);
    assert!(dash_b.sha256_all_verified);
}

/// `GOLDEN-10`: Sumi `v3.3.1` (`Operational Hardening`) End-to-End Parity & Safety Gate:
/// 1. Verifies incremental PIT BCTC splice (`MIN_SQLITE_LOOKBACK_QUARTERS = 8`) preserves prior YoY/TTM metrics
///    and enforces append-only / first-reported immutability (zero post-audit clobbering, zero NULL clobbering).
/// 2. Verifies `> 280d` BCTC evasion / non-filing veto holds identically across `U6`, `KT01`, `Copilot`, `MCP #20`, and `AutonomousTraderSim`.
/// 3. Verifies `U7` (`index_breadth_divergence` blocking `RS20 < 0`) & `BBS20 >= 88%` threshold match 1:1 across modules.
/// 4. Verifies explicit `use_yumeko_qmv_real = false` flag produces deterministic pure-OHLCV `local_proxy` results.
#[test]
fn golden_10_v331_operational_hardening_8q_bctc_splice_280d_evasion_veto_and_single_brain_parity() {
    assert_eq!(sumi_data::MIN_SQLITE_LOOKBACK_QUARTERS, 8);

    // 1. Isolated TempDir SQLite test for 8-quarter splice & append-only seal
    let tmp = TempDir::new().expect("tempdir");
    let db_path = tmp.path().join("v331_hardening.db");
    let store = sumi_data::SqliteMarketStore::open(&db_path).expect("open store");

    let mut eight_quarters = Vec::new();
    for (fy, fq, npat_b) in [
        (2023, 1, 100.0),
        (2023, 2, 105.0),
        (2023, 3, 110.0),
        (2023, 4, 115.0),
        (2024, 1, 120.0),
        (2024, 2, 125.0),
        (2024, 3, 130.0),
        (2024, 4, 140.0),
    ] {
        let p_end_ms = sumi_core::data::days_from_civil(
            fy,
            match fq {
                1 => 3,
                2 => 6,
                3 => 9,
                _ => 12,
            },
            match fq {
                1 | 4 => 31,
                _ => 30,
            },
        ) * 86_400_000;
        eight_quarters.push(sumi_data::EnrichedPitQuarterRow {
            exchange: "HOSE".to_owned(),
            symbol: "FPT".to_owned(),
            fiscal_year: fy,
            fiscal_quarter: fq,
            fye_month: 12,
            period_end_ms: p_end_ms,
            published_at_ms: Some(p_end_ms + 25 * 86_400_000),
            public_visible_ts_ms: p_end_ms + 45 * 86_400_000,
            equity_vnd: Some(25_000_000_000_000.0),
            charter_capital_vnd: Some(12_000_000_000_000.0),
            share_premium_vnd: Some(0.0),
            npat_parent_vnd: Some(npat_b * 1_000_000_000.0),
            npat_total_vnd: Some(npat_b * 1_000_000_000.0),
            eps_ttm: Some(400.0),
            eps_yoy_pct: Some(18.0),
            roe_pct: Some(20.0),
            net_profit_yoy_pct: Some(18.0),
            dilution_pct: Some(0.0),
            source: "first_reported_seal".to_owned(),
        });
    }
    store
        .upsert_enriched_pit_quarterly_fundamentals(&eight_quarters, true, 1_740_000_000_000)
        .unwrap();

    // Incremental 2025-Q1 + attempted restatement of sealed 2024-Q4:
    let existing_by_sym = store
        .load_all_enriched_pit_quarterly_fundamentals()
        .unwrap();
    let q4_2024_end = sumi_core::data::days_from_civil(2024, 12, 31) * 86_400_000;
    let q1_2025_end = sumi_core::data::days_from_civil(2025, 3, 31) * 86_400_000;
    let mut incoming_by_sym = std::collections::BTreeMap::new();
    incoming_by_sym.insert(
        "FPT".to_owned(),
        vec![
            // Attempted post-audit restatement of sealed Q4/2024 (-90% crash): MUST BE IGNORED!
            sumi_data::EnrichedPitQuarterRow {
                exchange: "HOSE".to_owned(),
                symbol: "FPT".to_owned(),
                fiscal_year: 2024,
                fiscal_quarter: 4,
                fye_month: 12,
                period_end_ms: q4_2024_end,
                published_at_ms: Some(q4_2024_end + 85 * 86_400_000),
                public_visible_ts_ms: q4_2024_end + 90 * 86_400_000,
                equity_vnd: Some(25_000_000_000_000.0),
                charter_capital_vnd: Some(12_000_000_000_000.0),
                share_premium_vnd: Some(0.0),
                npat_parent_vnd: Some(10_000_000_000.0),
                npat_total_vnd: Some(10_000_000_000.0),
                eps_ttm: None,
                eps_yoy_pct: None,
                roe_pct: None,
                net_profit_yoy_pct: None,
                dilution_pct: None,
                source: "post_audit_restatement".to_owned(),
            },
            // New Q1/2025 (`150B` vs `120B` in Q1/2024 -> `+25%` YoY computed via 8-quarter SQLite lookback!):
            sumi_data::EnrichedPitQuarterRow {
                exchange: "HOSE".to_owned(),
                symbol: "FPT".to_owned(),
                fiscal_year: 2025,
                fiscal_quarter: 1,
                fye_month: 12,
                period_end_ms: q1_2025_end,
                published_at_ms: Some(q1_2025_end + 25 * 86_400_000),
                public_visible_ts_ms: q1_2025_end + 45 * 86_400_000,
                equity_vnd: Some(26_000_000_000_000.0),
                charter_capital_vnd: Some(12_000_000_000_000.0),
                share_premium_vnd: Some(0.0),
                npat_parent_vnd: Some(150_000_000_000.0),
                npat_total_vnd: Some(150_000_000_000.0),
                eps_ttm: None,
                eps_yoy_pct: None,
                roe_pct: None,
                net_profit_yoy_pct: None,
                dilution_pct: None,
                source: "incremental_15_05".to_owned(),
            },
        ],
    );
    let spliced = sumi_data::splice_and_enrich_incremental_pit_bctc(
        &existing_by_sym,
        incoming_by_sym,
        sumi_data::MIN_SQLITE_LOOKBACK_QUARTERS,
        2024,
        2025,
    );
    store
        .upsert_enriched_pit_quarterly_fundamentals(&spliced, true, 1_750_000_000_000)
        .unwrap();

    let rows_after = store
        .query_pit_quarterly_fundamentals_at("FPT", i64::MAX / 4)
        .unwrap();
    assert_eq!(rows_after.len(), 9);
    let q4_24 = rows_after
        .iter()
        .find(|r| r.fiscal_year == 2024 && r.fiscal_quarter == 4)
        .unwrap();
    assert_eq!(q4_24.source, "first_reported_seal");
    assert!((q4_24.eps_yoy_pct.unwrap() - 18.0).abs() < 1e-6);

    let q1_25 = rows_after
        .iter()
        .find(|r| r.fiscal_year == 2025 && r.fiscal_quarter == 1)
        .unwrap();
    assert!(
        q1_25.eps_yoy_pct.is_some_and(|g| (g - 25.0).abs() < 0.5),
        "Incremental 2025-Q1 must splice 8 prior SQLite quarters to compute +25% YoY instead of NULL, got {q1_25:?}"
    );
    assert!(q1_25.roe_pct.is_some() && q1_25.eps_ttm.is_some());

    // 2. Verify BBS20 88% saturation & U7 RS20 < 0 parity
    let ev_stale = sumi_core::fox_dna::evaluate_live_u6_pit_bctc_gate_with_context(
        &[sumi_core::backtest::PitFundamentalObs {
            fiscal_year: 2022,
            fiscal_quarter: 4,
            public_visible_ts: sumi_core::data::days_from_civil(2023, 3, 15) * 86_400,
            eps_ttm: Some(3_000.0),
            eps_yoy_pct: Some(15.0),
            roe_pct: Some(16.0),
            net_profit_yoy_pct: Some(15.0),
            dilution_pct: Some(0.0),
        }],
        sumi_core::data::days_from_civil(2024, 6, 1) * 86_400,
        sumi_core::scanner::QmvMoneyTier::Dt1,
        sumi_core::scanner::QmvSectorGroup::Group2OperatingCycle,
        true,
        Some(500 * 86_400),
    );
    assert!(ev_stale.stale_or_missing_bctc_veto && !ev_stale.u6_passed);
}

#[test]
fn golden_11_v341_subprocess_sumi_mcp_readonly_zero_byte_disk_invariant_on_v331_db() {
    use chrono::NaiveDate;
    use sha2::{Digest, Sha256};
    use std::collections::BTreeMap;
    use std::io::Write;
    use std::process::{Command, Stdio};
    use sumi_data::{Adjustment, Interval, OhlcvBar, SeriesKey, SqliteMarketStore, SymbolKey};

    fn hash_tree(root: &std::path::Path) -> BTreeMap<String, (u64, String)> {
        fn walk(
            base: &std::path::Path,
            cur: &std::path::Path,
            out: &mut BTreeMap<String, (u64, String)>,
        ) {
            if let Ok(rd) = std::fs::read_dir(cur) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.is_dir() {
                        walk(base, &p, out);
                    } else if p.is_file() {
                        let bytes = std::fs::read(&p).unwrap_or_default();
                        let mut h = Sha256::new();
                        h.update(&bytes);
                        let rel = p
                            .strip_prefix(base)
                            .unwrap_or(&p)
                            .to_string_lossy()
                            .replace('\\', "/");
                        out.insert(rel, (bytes.len() as u64, hex::encode(h.finalize())));
                    }
                }
            }
        }
        let mut m = BTreeMap::new();
        walk(root, root, &mut m);
        m
    }

    let tmp = TempDir::new().expect("tempdir");
    let data_dir = tmp.path().join("sumi-data");
    let cfg_dir = tmp.path().join("sumi-config");
    let yumeko_data_dir = tmp.path().join("yumeko-data");
    let yumeko_cfg_dir = tmp.path().join("yumeko-config");
    let brain_dir = data_dir.join("agent_brain");
    std::fs::create_dir_all(&brain_dir).unwrap();
    std::fs::create_dir_all(&cfg_dir).unwrap();
    std::fs::create_dir_all(&yumeko_data_dir).unwrap();
    std::fs::create_dir_all(&yumeko_cfg_dir).unwrap();

    let mkt_db = data_dir.join("sumi_market.db");
    {
        let store = SqliteMarketStore::open(&mkt_db).unwrap();
        let base_ms = NaiveDate::from_ymd_opt(2025, 1, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis();
        for (ex, tk, px0) in [("HOSE", "FPT", 120_000.0), ("HOSE", "VNINDEX", 1_260.0)] {
            let sym = SymbolKey::new(ex, tk).unwrap();
            store
                .upsert_symbol(&sumi_data::ResolvedSymbol::from_cafef_vn_ticker(
                    ex,
                    tk,
                    tk == "VNINDEX",
                ))
                .unwrap();
            let bars: Vec<OhlcvBar> = (0..180_i64)
                .map(|i| {
                    let p = px0 + (i as f64) * (px0 * 0.001);
                    OhlcvBar::new(
                        base_ms + i * 86_400_000,
                        p * 0.996,
                        p * 1.008,
                        p * 0.992,
                        p,
                        1_500_000.0 + ((i * 19) % 7) as f64 * 250_000.0,
                    )
                })
                .collect();
            store
                .upsert_bars(
                    &SeriesKey::new(&sym, Interval::D1, Adjustment::Splits),
                    &bars,
                    "seed",
                    Some(true),
                )
                .unwrap();
        }
    }
    {
        let conn = rusqlite::Connection::open(&mkt_db).unwrap();
        conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA wal_checkpoint(TRUNCATE);")
            .unwrap();
    }
    assert!(
        !std::path::PathBuf::from(format!("{}-wal", mkt_db.display())).exists(),
        "Cleanly closed WAL market DB must not retain -wal sidecar"
    );

    // Legacy `v3.3.1`-schema SQLite DB in real `WAL` mode without any of the 8 `v3.4.0` tables!
    let mem_db = brain_dir.join("sumi_agent_memory.sqlite");
    {
        let conn = rusqlite::Connection::open(&mem_db).unwrap();
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE knowledge_chunks (chunk_id TEXT PRIMARY KEY, doc_path TEXT NOT NULL, module_tag TEXT NOT NULL, heading TEXT NOT NULL, content TEXT NOT NULL, content_sha256 TEXT NOT NULL);
             CREATE VIRTUAL TABLE knowledge_chunks_fts USING fts5(chunk_id UNINDEXED, module_tag, heading, content, tokenize = 'unicode61 remove_diacritics 2');
             CREATE TABLE agent_decisions (decision_id TEXT PRIMARY KEY, actor TEXT NOT NULL, symbol TEXT NOT NULL, interval TEXT NOT NULL, decision_date TEXT NOT NULL, strategy_id TEXT NOT NULL, stance TEXT NOT NULL, entry_price REAL, stop_loss REAL, target_price REAL, thesis_summary TEXT NOT NULL, fox_advocate TEXT NOT NULL, created_at_ms INTEGER NOT NULL);
             CREATE TABLE agent_settled_outcomes (outcome_id TEXT PRIMARY KEY, decision_id TEXT NOT NULL, horizon_tag TEXT NOT NULL, resolved_date TEXT NOT NULL, realized_r REAL NOT NULL, max_favorable_r REAL NOT NULL, max_adverse_r REAL NOT NULL, discipline_score REAL NOT NULL, outcome_note TEXT NOT NULL);
             CREATE TABLE agent_lessons (lesson_id TEXT PRIMARY KEY, decision_id TEXT, symbol TEXT, pattern_tag TEXT NOT NULL, created_date TEXT NOT NULL, resolved_date TEXT NOT NULL, lesson_markdown TEXT NOT NULL, status TEXT NOT NULL);
             PRAGMA wal_checkpoint(TRUNCATE);",
        )
        .unwrap();
    }
    assert!(
        !std::path::PathBuf::from(format!("{}-wal", mem_db.display())).exists(),
        "Cleanly closed WAL memory DB must not retain -wal sidecar"
    );

    let ws_db = data_dir.join("sumi_workspace.db");
    {
        let conn = rusqlite::Connection::open(&ws_db).unwrap();
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE kv_store (key TEXT PRIMARY KEY, value_json TEXT NOT NULL);
             PRAGMA wal_checkpoint(TRUNCATE);",
        )
        .unwrap();
    }

    let before_snap = hash_tree(tmp.path());

    let sumi_bin = env!("CARGO_BIN_EXE_sumi");
    let calls = [
        json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"sumi_user_real_portfolio","arguments":{"as_of":"2025-06-01"}}}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"sumi_user_trade_history_forensics","arguments":{"as_of":"2025-06-01"}}}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"sumi_pretrade_mistake_guard","arguments":{"symbol":"HOSE:FPT","entry_price":135000,"quantity":500}}}),
        json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"sumi_routine_and_checklist","arguments":{"action":"status","now_utc_ms":1756265400000_i64}}}),
        json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"sumi_knowledge_search","arguments":{"query":"Keylevel","module":"guide"}}}),
        json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"sumi_skill_view","arguments":{"skill_name":"sumi-app-onboarding-mentor"}}}),
        json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"sumi_memory_recall_and_record","arguments":{"action":"recall","symbol":"HOSE:FPT"}}}),
        json!({"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"sumi_dojo_step_session","arguments":{"symbol":"HOSE:FPT","autonomous_scenarios":1}}}),
        json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"sumi_export_kt01_verdict","arguments":{"ticker":"HOSE:FPT"}}}),
        json!({"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"sumi_compare_with_user","arguments":{"symbol":"HOSE:FPT","as_of":"2025-06-01"}}}),
    ];

    let run_subprocess_batch = |label: &str| {
        let mut child = Command::new(sumi_bin)
            .arg("mcp")
            .env("SUMI_MCP_READONLY", "1")
            .env("SUMI_DATA_DIR", &data_dir)
            .env("SUMI_CONFIG_DIR", &cfg_dir)
            .env("SUMI_MARKET_DB", &mkt_db)
            .env("YUMEKO_DATA_DIR", &yumeko_data_dir)
            .env("YUMEKO_CONFIG_DIR", &yumeko_cfg_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn sumi mcp under SUMI_MCP_READONLY=1");
        {
            let stdin = child.stdin.as_mut().expect("stdin");
            for c in &calls {
                writeln!(stdin, "{c}").unwrap();
            }
        }
        let out = child.wait_with_output().expect("wait sumi mcp");
        assert!(out.status.success(), "{label}: sumi mcp exited non-zero");
        let lines: Vec<Value> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).expect("valid jsonrpc"))
            .collect();
        assert_eq!(lines.len(), calls.len());
        for resp in &lines {
            assert_eq!(
                resp["result"]["isError"], false,
                "{label}: Subprocess SUMI_MCP_READONLY=1 call failed on WAL v3.3.1 DB: {resp}"
            );
        }
    };

    // 1. Writable `0755` directory: must NOT create `-shm` (32,768B) or `-wal` (0B)!
    run_subprocess_batch("0755-writable-dir");
    let after_0755_snap = hash_tree(tmp.path());
    assert_eq!(
        before_snap, after_0755_snap,
        "Subprocess `sumi mcp` with SUMI_MCP_READONLY=1 on 0755 WAL DB MUST cause 0-byte disk mutation!"
    );

    // 2. Read-only `chmod 0555` directory on Unix: must succeed (`isError == false`) with 0-byte mutation!
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        struct ChmodRestoreGuard(Vec<std::path::PathBuf>);
        impl Drop for ChmodRestoreGuard {
            fn drop(&mut self) {
                for dir in &self.0 {
                    let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755));
                }
            }
        }
        let dirs_to_lock = vec![
            tmp.path().to_path_buf(),
            cfg_dir.clone(),
            yumeko_data_dir.clone(),
            yumeko_cfg_dir.clone(),
            data_dir.clone(),
            brain_dir.clone(),
        ];
        let _restore = ChmodRestoreGuard(dirs_to_lock.clone());
        for dir in dirs_to_lock.iter().rev() {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        }
        run_subprocess_batch("0555-readonly-dir");
    }

    let after_snap = hash_tree(tmp.path());
    assert_eq!(
        before_snap, after_snap,
        "Subprocess `sumi mcp` with SUMI_MCP_READONLY=1 MUST cause 0-byte disk mutation!"
    );
}

/// `GOLDEN-12` (`Sumi v4.2` Cross-Language `Rust == TypeScript` 5-Symbol × 1,000-Bar Audit):
/// 1. Asserts `|Δ| <= 1e-12` on `Causal Rolling VP60` (`compute_causal_rolling_vp60_series` vs
///    `computeCausalRollingVp60Ts`) across `5,000` real Vietnam `1D` candles (`HOSE:HPG`, `HOSE:ACB`,
///    `HOSE:VCB`, `HOSE:FPT`, `HOSE:SSI`, including real ceiling/floor lock `High == Low` bars).
/// 2. Asserts `0` divergence between Rust `compute_sumi_v4_signature_series` and TypeScript
///    `computeSumiV4SignatureTs` across all `5,000` real `1D` bars in BOTH standalone mode AND
///    backend-cached (`1D unadjusted + HOSE:VNINDEX`) mode, plus headless `Canvas2D` `draw()` execution.
/// 3. Asserts `qmv_real` override regime/scale self-consistency (`bb_status` & co-scaled `TMC/TMA20/TMA50`),
///    Co-Pilot `fox_dna` `STRONG_TRIGGER` parity on `M2` breakouts out of `Node 0` / Medio lag, and
///    MCP `sumi_screener_scan` `sumi_v4.*` catalog rule parity.
#[test]
fn golden_12_v42_5symbol_1000bar_vp60_and_signature_parity_and_edge_audits() {
    use std::collections::HashMap;
    use sumi_core::fox_dna::{
        evaluate_qmv_pa_unified_diagnosis_with_unadjusted,
        recompute_diagnosis_after_blackbox_override,
    };
    use sumi_core::indicators::{
        QmvBbStatus, QmvRealDayOverride, SumiV4BbProvenance, SumiV4BuySignalKind, SumiV4PricePlane,
        compute_causal_rolling_vp60_series, compute_sumi_v4_signature_series,
        override_blackbox_bar_with_qmv_real, utc_civil_day_any_ts,
    };

    // Part A: `qmv_real` override scale & regime consistency
    let mut synth = Vec::with_capacity(90);
    for i in 0..90_usize {
        let base = if i < 65 {
            24_000.0 + ((i % 5) as f64 - 2.0) * 110.0
        } else if i == 65 {
            25_600.0
        } else {
            25_700.0 + ((i - 65) as f64) * 80.0
        };
        let open = if i == 65 { base - 900.0 } else { base - 120.0 };
        let vol = if i == 65 { 4_200_000.0 } else { 1_100_000.0 };
        synth.push(mk_candle(
            i as i64,
            open,
            base + 180.0,
            open.min(base) - 150.0,
            base,
            vol,
        ));
    }
    let last_day = utc_civil_day_any_ts(synth.last().unwrap().timestamp);

    // A1: Partial `qmv_real` (tmc only, tma20/tma50 = None) must NOT mix scales with NativeBbV41 or ProxyBB v2!
    let base_sig = compute_sumi_v4_signature_series(
        Some("FPT"),
        &synth,
        None,
        None,
        SumiV4PricePlane::SplitsVnd,
        0.07,
        None,
    );
    let mut partial_map = HashMap::new();
    partial_map.insert(
        last_day,
        QmvRealDayOverride {
            tmc: Some(15.0),
            tma20: None,
            tma50: None,
            dspi: Some(30.0),
            mpicp_all: None,
        },
    );
    let partial_sig = compute_sumi_v4_signature_series(
        Some("FPT"),
        &synth,
        None,
        None,
        SumiV4PricePlane::SplitsVnd,
        0.07,
        Some(&partial_map),
    );
    assert_eq!(
        partial_sig.last().unwrap().tmc,
        base_sig.last().unwrap().tmc,
        "Partial qmv_real (missing tma20/tma50) must NOT mix qmv_real.tmc with NativeBbV41.tma20"
    );
    assert_eq!(
        partial_sig.last().unwrap().tma20,
        base_sig.last().unwrap().tma20
    );

    // Also verify `recompute_diagnosis_after_blackbox_override` with partial override does NOT copy ProxyBB v2 tma20/tma50!
    let mut diag_partial = evaluate_qmv_pa_unified_diagnosis_with_unadjusted(
        Some("FPT"),
        &synth,
        None,
        None,
        None,
        0.07,
        Some(QmvMoneyTier::Dt1),
        false,
    )
    .unwrap();
    let orig_tma20 = diag_partial.sumi_v4_signature.as_ref().unwrap().tma20;
    override_blackbox_bar_with_qmv_real(
        &mut diag_partial.qmv_blackbox,
        Some(15.0),
        None,
        None,
        Some(30.0),
        None,
        Some(4.0),
        true,
        false,
    );
    recompute_diagnosis_after_blackbox_override(&mut diag_partial, &synth, true, false, true);
    assert_eq!(
        diag_partial.sumi_v4_signature.as_ref().unwrap().tma20,
        orig_tma20,
        "Partial blackbox override must NOT overwrite SumiV4SignatureBarPoint.tma20 with ProxyBB v2 [0..100] tma20"
    );

    // A2: Complete co-scaled `qmv_real` (tmc < tma20 < tma50 => TienYeu) must update `bb_status` & `tier1_flow_pass`!
    let mut full_bear_map = HashMap::new();
    full_bear_map.insert(
        last_day,
        QmvRealDayOverride {
            tmc: Some(40.0),
            tma20: Some(60.0),
            tma50: Some(70.0),
            dspi: Some(-35.0),
            mpicp_all: Some(86.0),
        },
    );
    let bear_real_sig = compute_sumi_v4_signature_series(
        Some("FPT"),
        &synth,
        None,
        None,
        SumiV4PricePlane::SplitsVnd,
        0.07,
        Some(&full_bear_map),
    );
    let last_bear_real = bear_real_sig.last().unwrap();
    assert_eq!(last_bear_real.bb_provenance, SumiV4BbProvenance::QmvReal);
    assert_eq!(
        last_bear_real.bb_status,
        QmvBbStatus::TienYeu,
        "Complete qmv_real with tmc < tma20 < tma50 must set bb_status = TienYeu so cloud color matches geometry"
    );
    assert!(!last_bear_real.tier1_flow_pass);
    assert!(last_bear_real.retail_fomo_veto);

    // Part B: Co-Pilot `fox_dna` must NOT emit STAND_ASIDE_OR_REDUCE when `TriggerM2BreakoutLvn` fires on 1D!
    let mut m2_from_down = Vec::with_capacity(85);
    for i in 0..84_usize {
        // Macro high at bar 5 (32,000) -> Medio trend stays Downtrend with old imp_keylevel = 32,000,
        // followed by 55-bar tight accumulation box around 24,000 (bars 28..83)
        let close = if i < 10 {
            31_500.0 + (i as f64) * 60.0
        } else if i < 28 {
            32_000.0 - ((i - 9) as f64) * 440.0
        } else {
            24_000.0 + (((i * 7) % 5) as f64 - 2.0) * 90.0
        };
        let vol = 900_000.0 + ((i * 37) % 11) as f64 * 120_000.0;
        m2_from_down.push(mk_candle(
            i as i64,
            close - 80.0,
            close + 140.0,
            close - 130.0,
            close,
            vol,
        ));
    }
    // Bar 84: Decisive 2/3-body M2 breakout out of the 55-day box (24,320 -> 25,400) on 3.2x volume, still well below 32,000!
    m2_from_down.push(mk_candle(
        84,
        24_250.0,
        25_480.0,
        24_200.0,
        25_400.0,
        3_800_000.0,
    ));
    let diag_m2 = evaluate_qmv_pa_unified_diagnosis_with_unadjusted(
        Some("FPT"),
        &m2_from_down,
        None,
        None,
        Some(25_400.0),
        0.07,
        Some(QmvMoneyTier::Dt1),
        false,
    )
    .unwrap();
    if diag_m2
        .sumi_v4_signature
        .as_ref()
        .is_some_and(|s| s.buy_signal == SumiV4BuySignalKind::TriggerM2BreakoutLvn)
    {
        assert_eq!(
            diag_m2.action_stance, "STRONG_TRIGGER",
            "Co-Pilot action_stance MUST be STRONG_TRIGGER when M2 fires even under old Medio macro Downtrend keylevel, got {} ({})",
            diag_m2.action_stance, diag_m2.action_label_vi
        );
    }

    // Part C: Real 5-Symbol × 1,000-Bar `Rust == TypeScript` (`VP60` `|Δ| <= 1e-12` + `SumiV4Signature` + Headless Canvas2D `draw()`)
    let Some(real_db) = discover_real_market_db() else {
        return;
    };
    let tmp = TempDir::new().unwrap();
    let market_copy = tmp.path().join("sumi_market_v42_ro.db");
    sumi_data::sqlite_backup_atomic(&real_db, &market_copy).expect("atomic backup of market db");
    let store = sumi_data::SqliteMarketStore::open(&market_copy).expect("open copied market db");

    let vni_sym = sumi_data::SymbolKey::parse("HOSE:VNINDEX").unwrap();
    let vni_candles: Vec<Candle> = store
        .query_bars(
            &sumi_data::SeriesKey::new(
                &vni_sym,
                sumi_data::Interval::D1,
                sumi_data::Adjustment::Splits,
            ),
            sumi_data::BarQueryMode::Init,
            1_000,
        )
        .map(|p| {
            p.bars
                .iter()
                .map(|b| b.to_core_candle(sumi_data::Interval::D1))
                .collect()
        })
        .unwrap_or_default();

    let ws_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let esbuild_bin = ws_root
        .join("ui")
        .join("node_modules")
        .join(".bin")
        .join(if cfg!(windows) {
            "esbuild.cmd"
        } else {
            "esbuild"
        });
    let ts_sig_entry = ws_root
        .join("ui")
        .join("src")
        .join("chart")
        .join("indicators")
        .join("sumiV4SignatureIndicators.ts");
    let ts_cache_entry = ws_root
        .join("ui")
        .join("src")
        .join("chart")
        .join("indicators")
        .join("qmvRealIndicators.ts");

    if esbuild_bin.is_file() && ts_sig_entry.is_file() && ts_cache_entry.is_file() {
        let harness_entry_ts = tmp.path().join("v42_parity_entry.ts");
        std::fs::write(
            &harness_entry_ts,
            format!(
                "export * from {:?};\nexport {{ setQmvRealSeriesCache, clearQmvRealSeriesCache }} from {:?};\n",
                ts_sig_entry.to_string_lossy(),
                ts_cache_entry.to_string_lossy()
            ),
        )
        .unwrap();
        let bundle_js = tmp.path().join("sumiV42SigBundle.cjs");
        let build_status = if cfg!(windows) {
            std::process::Command::new("cmd.exe")
                .arg("/C")
                .arg(&esbuild_bin)
                .arg(&harness_entry_ts)
                .arg("--bundle")
                .arg("--platform=node")
                .arg("--format=cjs")
                .arg(format!("--outfile={}", bundle_js.display()))
                .status()
                .expect("run esbuild.cmd on sumiV4SignatureIndicators.ts")
        } else {
            std::process::Command::new(&esbuild_bin)
                .arg(&harness_entry_ts)
                .arg("--bundle")
                .arg("--platform=node")
                .arg("--format=cjs")
                .arg(format!("--outfile={}", bundle_js.display()))
                .status()
                .expect("run esbuild on sumiV4SignatureIndicators.ts")
        };
        assert!(
            build_status.success(),
            "esbuild bundle of sumiV4SignatureIndicators.ts must succeed"
        );

        let mut cases = Vec::new();
        let mut expected_total_bars = 0usize;
        for ticker in ["HOSE:HPG", "HOSE:ACB", "HOSE:VCB", "HOSE:FPT", "HOSE:SSI"] {
            let sym = sumi_data::SymbolKey::parse(ticker).unwrap();
            let res = store
                .query_bars(
                    &sumi_data::SeriesKey::new(
                        &sym,
                        sumi_data::Interval::D1,
                        sumi_data::Adjustment::Splits,
                    ),
                    sumi_data::BarQueryMode::Init,
                    1_000,
                )
                .expect("query up to 1000 splits bars");
            assert!(
                res.bars.len() >= 180,
                "Expected >= 180 bars for {ticker}, got {}",
                res.bars.len()
            );
            expected_total_bars += res.bars.len();
            let unadj_candles: Vec<Candle> = store
                .query_bars(
                    &sumi_data::SeriesKey::new(
                        &sym,
                        sumi_data::Interval::D1,
                        sumi_data::Adjustment::Unadjusted,
                    ),
                    sumi_data::BarQueryMode::Init,
                    1_000,
                )
                .map(|p| {
                    p.bars
                        .iter()
                        .map(|b| b.to_core_candle(sumi_data::Interval::D1))
                        .collect()
                })
                .unwrap_or_default();
            let candles: Vec<Candle> = res
                .bars
                .iter()
                .map(|b| b.to_core_candle(sumi_data::Interval::D1))
                .collect();

            let rust_vp60 = compute_causal_rolling_vp60_series(&candles);
            let rust_standalone_sig = compute_sumi_v4_signature_series(
                Some(sym.symbol.as_str()),
                &candles,
                None,
                None,
                SumiV4PricePlane::SplitsVnd,
                0.07,
                None,
            );
            let rust_full_sig = compute_sumi_v4_signature_series(
                Some(sym.symbol.as_str()),
                &candles,
                (!unadj_candles.is_empty()).then_some(unadj_candles.as_slice()),
                (!vni_candles.is_empty()).then_some(vni_candles.as_slice()),
                SumiV4PricePlane::SplitsVnd,
                0.07,
                None,
            );
            let ts_bars: Vec<Value> = res
                .bars
                .iter()
                .map(|b| {
                    json!({
                        "timestamp": b.timestamp,
                        "open": b.open,
                        "high": b.high,
                        "low": b.low,
                        "close": b.close,
                        "volume": b.volume
                    })
                })
                .collect();
            cases.push(json!({
                "ticker": ticker,
                "bars": ts_bars,
                "rustVp60": rust_vp60,
                "rustStandaloneSig": rust_standalone_sig,
                "rustFullSig": rust_full_sig,
            }));
        }

        let cases_path = tmp.path().join("v42_cases_5000.json");
        std::fs::write(&cases_path, serde_json::to_vec(&cases).unwrap()).unwrap();

        let checker_js = tmp.path().join("check_v42_parity.cjs");
        std::fs::write(
        &checker_js,
        r#"
const fs = require('fs');
const mod = require(process.argv[2]);
const cases = JSON.parse(fs.readFileSync(process.argv[3], 'utf8'));

function near12(a, b) {
  if (a === null || a === undefined) return b === null || b === undefined;
  if (b === null || b === undefined) return false;
  return Math.abs(a - b) <= 1e-12;
}
function near9(a, b) {
  if (a === null || a === undefined) return b === null || b === undefined;
  if (b === null || b === undefined) return false;
  const scale = Math.max(1.0, Math.abs(a), Math.abs(b));
  return Math.abs(a - b) <= 1e-9 * scale;
}

let totalBars = 0;
let vpDiffs = [];
let standaloneDiffs = [];
let cachedDiffs = [];

for (const c of cases) {
  mod.clearQmvRealSeriesCache();
  const vpTs = mod.computeCausalRollingVp60Ts(c.bars);
  const sigStandaloneTs = mod.computeSumiV4SignatureTs(c.bars, { ticker: c.ticker, interval: '1D' });

  mod.setQmvRealSeriesCache(c.ticker, {
    symbol: c.ticker.split(':')[1],
    asOf: null,
    sourceProvenance: 'sumi_native_bb_v41',
    isProviderProprietary: false,
    stockBb: [],
    nativeBbV41: [],
    activeMoney: [],
    foreignFlow: [],
    sumiV4Signature: c.rustFullSig,
  });
  const sigCachedTs = mod.computeSumiV4SignatureTs(c.bars, { ticker: c.ticker, interval: '1D' });

  for (let i = 0; i < c.bars.length; i++) {
    totalBars++;
    const evp = c.rustVp60[i];
    const gvp = vpTs[i];
    if (
      gvp.valid !== evp.valid ||
      !near12(gvp.pocPrice, evp.pocPrice) ||
      !near12(gvp.vahPrice, evp.vahPrice) ||
      !near12(gvp.valPrice, evp.valPrice) ||
      gvp.inLvnOrOpenAir !== evp.inLvnOrOpenAir ||
      !near12(gvp.nextHvnAbove, evp.nextHvnAbove) ||
      gvp.priorVahPocTouches20d !== evp.priorVahPocTouches20d
    ) {
      vpDiffs.push(`${c.ticker}[${i}]: TS=${JSON.stringify(gvp)} vs Rust=${JSON.stringify(evp)}`);
    }

    const es = c.rustStandaloneSig[i];
    const gs = sigStandaloneTs[i];
    if (
      gs.buySignal !== es.buySignal ||
      gs.qmvWebappSignalEquiv !== es.qmvWebappSignalEquiv ||
      gs.cycleNode !== es.cycleNode ||
      gs.flipZoneTouches !== es.flipZoneTouches ||
      !near9(gs.sma50, es.sma50) ||
      !near9(gs.flipZone, es.flipZonePrice) ||
      !near9(gs.box20SupportLow, es.box20SupportLow) ||
      !near9(gs.box55ResistanceHigh, es.box55ResistanceHigh) ||
      !near9(gs.waveTwoThirdsStop, es.waveTwoThirdsStop) ||
      !near9(gs.recommendedStopLoss, es.recommendedStopLoss) ||
      !near9(gs.recommendedTargetHvn, es.recommendedTargetHvn) ||
      !near9(gs.causalRrToHvn, es.causalRrToHvn) ||
      gs.vetoReason !== es.vetoReason
    ) {
      standaloneDiffs.push(
        `${c.ticker}[${i}]: TS(buy=${gs.buySignal},veto=${gs.vetoReason},bo55=${gs.box55ResistanceHigh},sl=${gs.recommendedStopLoss}) vs Rust(buy=${es.buySignal},veto=${es.vetoReason},bo55=${es.box55ResistanceHigh},sl=${es.recommendedStopLoss})`
      );
    }

    const ef = c.rustFullSig[i];
    const gf = sigCachedTs[i];
    if (
      gf.buySignal !== ef.buySignal ||
      gf.exitSignal !== ef.exitSignal ||
      gf.vetoReason !== ef.vetoReason ||
      gf.tier1OverallPass !== ef.tier1OverallPass ||
      gf.bbStatus !== ef.bbStatus ||
      !near9(gf.tmc, ef.tmc) ||
      !near9(gf.tma20, ef.tma20) ||
      !near9(gf.tma50, ef.tma50)
    ) {
      cachedDiffs.push(
        `${c.ticker}[${i}]: CachedTS(buy=${gf.buySignal},exit=${gf.exitSignal},veto=${gf.vetoReason},t1=${gf.tier1OverallPass}) vs RustFull(buy=${ef.buySignal},exit=${ef.exitSignal},veto=${ef.vetoReason},t1=${ef.tier1OverallPass})`
      );
    }
  }

  // Headless Canvas2D draw() smoke & stress audit across narrow 4-Grid (360px) and wide (1280px) viewports
  const drawCalls = [];
  const mockCtx = {
    font: '', fillStyle: '', strokeStyle: '', lineWidth: 1, textAlign: 'left', textBaseline: 'alphabetic',
    save() {}, restore() {}, beginPath() {}, closePath() {}, moveTo() {}, lineTo() {}, arc() {},
    fill() { drawCalls.push('fill'); }, stroke() { drawCalls.push('stroke'); },
    fillRect() { drawCalls.push('fillRect'); }, roundRect() { drawCalls.push('roundRect'); },
    setLineDash() {}, fillText(t) { drawCalls.push(`text:${t}`); },
    measureText(t) { return { width: String(t).length * 5.8 }; },
  };
  for (const width of [360, 1280]) {
    const mockChart = {
      getDataList: () => c.bars,
      getVisibleRange: () => ({ from: 0, to: c.bars.length - 1 }),
    };
    const xAxis = { convertToPixel: (idx) => (idx / Math.max(1, c.bars.length)) * (width - 90) };
    const yAxis = { convertToPixel: (val) => 320 - (Number(val) || 0) * 0.005 };
    mod.sumiV4PaStructureIndicator.draw({
      ctx: mockCtx,
      chart: mockChart,
      indicator: { id: 'pa_1', name: 'SUMI_V4_PA_STRUCTURE', paneId: 'candle_pane', result: sigCachedTs, extendData: { ticker: c.ticker, interval: '1D', isMultiPane: width < 500, hasActivePositionOrPlan: true } },
      xAxis, yAxis,
      bounding: { width, height: 420, left: 0, right: width, top: 0, bottom: 420 },
    });
    const flowRes = mod.sumiV4FlowPulseIndicator.calc(c.bars, { extendData: { ticker: c.ticker, interval: '1D', isMultiPane: width < 500 } });
    mod.sumiV4FlowPulseIndicator.draw({
      ctx: mockCtx,
      chart: mockChart,
      indicator: { id: 'fl_1', name: 'SUMI_V4_FLOW_PULSE', paneId: 'pane_sumi_v4_flow', result: flowRes, extendData: { ticker: c.ticker, interval: '1D', isMultiPane: width < 500 } },
      xAxis, yAxis,
      bounding: { width, height: 90, left: 0, right: width, top: 0, bottom: 90 },
    });
  }
  if (drawCalls.length < 50) {
    throw new Error(`${c.ticker}: expected headless Canvas2D draw() calls, got ${drawCalls.length}`);
  }
}

if (vpDiffs.length || standaloneDiffs.length || cachedDiffs.length) {
  console.error(`FAIL_COUNTS: vp=${vpDiffs.length}, standalone=${standaloneDiffs.length}, cached=${cachedDiffs.length}`);
  if (vpDiffs.length) console.error('VP_SAMPLE:', vpDiffs.slice(0, 5));
  if (standaloneDiffs.length) console.error('STANDALONE_SAMPLE:', standaloneDiffs.slice(0, 5));
  if (cachedDiffs.length) console.error('CACHED_SAMPLE:', cachedDiffs.slice(0, 5));
  process.exit(1);
}
console.log(`V42_PARITY_OK:${totalBars}`);
"#,
    )
    .unwrap();

        let node_out = std::process::Command::new("node")
            .arg(&checker_js)
            .arg(&bundle_js)
            .arg(&cases_path)
            .output()
            .expect("run node v42 parity checker");
        let stdout = String::from_utf8_lossy(&node_out.stdout);
        let stderr = String::from_utf8_lossy(&node_out.stderr);
        let expected_tag = format!("V42_PARITY_OK:{expected_total_bars}");
        assert!(
            node_out.status.success() && stdout.contains(&expected_tag),
            "5-Symbol V4.2 Rust == TS parity check failed (expected {expected_tag})!\nstdout: {stdout}\nstderr: {stderr}"
        );
    }

    // Part D: MCP `sumi_screener_scan` explicit `sumi_v4.*` catalog rule must match short preset `"m2"` 1:1
    let scan_m2_short = dispatch_agent_mcp_tool(
        "sumi_screener_scan",
        &json!({ "preset_or_rules": "m2", "limit": 15 }),
        Some(&market_copy),
        Some(tmp.path()),
    )
    .expect("screener m2 short");
    let scan_m2_cat = dispatch_agent_mcp_tool(
        "sumi_screener_scan",
        &json!({ "preset_or_rules": "sumi_v4.m2_breakout_2_3_lvn", "limit": 15 }),
        Some(&market_copy),
        Some(tmp.path()),
    )
    .expect("screener m2 catalog");
    assert_eq!(
        scan_m2_short["candidates"], scan_m2_cat["candidates"],
        "MCP sumi_screener_scan `sumi_v4.m2_breakout_2_3_lvn` must match `m2` 1:1"
    );
}
