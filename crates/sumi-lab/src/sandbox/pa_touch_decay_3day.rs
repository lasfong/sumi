use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};

use sha2::{Digest, Sha256};
use sumi_core::data::Timeframe;
use sumi_core::indicators::{
    MedioStructureBarPoint, MedioTrendState, QmvVpaBarPoint, QmvVpaRegimeState, QmvZoneBarPoint,
    compute_atr, compute_pa_medio_structure, compute_qmv_merged_vpa, compute_qmv_zone_3touch,
    compute_sma_slices,
};
use sumi_core::model::Candle;
use sumi_core::scanner::{PrecomputedCatalogMatrix, catalog_entry_index};

use super::{SandboxBarSignal, SandboxHypothesis, SandboxSignalSeries};

struct PureCausalPaIndicators {
    sma20: Vec<Option<f64>>,
    sma50: Vec<Option<f64>>,
    atr14: Vec<Option<f64>>,
    pa_medio: Vec<MedioStructureBarPoint>,
    qmv_zones: Vec<QmvZoneBarPoint>,
    qmv_vpa: Vec<QmvVpaBarPoint>,
}

fn precompute_or_get_pa_indicators(candles: &[Candle]) -> Arc<PureCausalPaIndicators> {
    static CACHE: OnceLock<RwLock<HashMap<[u8; 32], Arc<PureCausalPaIndicators>>>> =
        OnceLock::new();
    let lock = CACHE.get_or_init(|| RwLock::new(HashMap::new()));

    let mut hasher = Sha256::new();
    hasher.update((candles.len() as u64).to_le_bytes());
    for c in candles {
        hasher.update(c.timestamp.to_le_bytes());
        hasher.update(c.open.to_bits().to_le_bytes());
        hasher.update(c.high.to_bits().to_le_bytes());
        hasher.update(c.low.to_bits().to_le_bytes());
        hasher.update(c.close.to_bits().to_le_bytes());
        hasher.update(c.volume.to_bits().to_le_bytes());
    }
    let key: [u8; 32] = hasher.finalize().into();

    if let Ok(guard) = lock.read()
        && let Some(hit) = guard.get(&key)
    {
        return Arc::clone(hit);
    }

    let closes: Vec<f64> = candles.iter().map(|c| c.close).collect();
    let built = Arc::new(PureCausalPaIndicators {
        sma20: compute_sma_slices(&closes, 20),
        sma50: compute_sma_slices(&closes, 50),
        atr14: compute_atr(candles, 14),
        pa_medio: compute_pa_medio_structure(candles),
        qmv_zones: compute_qmv_zone_3touch(candles),
        qmv_vpa: compute_qmv_merged_vpa(candles, 0.07),
    });

    if let Ok(mut guard) = lock.write() {
        if guard.len() > 2_048 {
            guard.clear();
        }
        guard.insert(key, Arc::clone(&built));
    }
    built
}

/// Experimental Hypothesis #001 (`Notebook Research #03 — 100,000 Price Action Strategies`):
/// Tests whether Vietnamese cash-equity `S8 / S9 / S10` setups suffer edge decay on structural
/// Keylevels / Flip Zones tested `>= 3` times (`R1: Touch-Count Decay`) and after `N` consecutive
/// strong bullish expansion bars pressing into opposing resistance (`R2: N-Day Directional Exhaustion`).
pub struct PaTouchDecay3DayPlugin;

impl PaTouchDecay3DayPlugin {
    pub const PLUGIN_ID: &'static str = "pa_touch_decay_3day";
    const RULES: [&'static str; 2] = [
        "R1_CAUSAL_TOUCH_COUNT_DECAY",
        "R2_3DAY_DIRECTIONAL_EXHAUSTION",
    ];
    const DIALS: [&'static str; 4] = [
        "max_fresh_touches",
        "stale_touch_penalty_mode",
        "exhaustion_run_bars",
        "exhaustion_min_atr_mult",
    ];
}

impl SandboxHypothesis for PaTouchDecay3DayPlugin {
    fn plugin_id(&self) -> &'static str {
        Self::PLUGIN_ID
    }

    fn description_vi(&self) -> &'static str {
        "Kiểm định Suy hao Số lần Chạm Cản (Touch-Count Decay) & Bộ lọc Cạn sức Chuỗi N Phiên Tăng Liên tiếp trên S8/S9/S10"
    }

    fn rule_components(&self) -> &[&'static str] {
        &Self::RULES
    }

    fn dial_names(&self) -> &[&'static str] {
        &Self::DIALS
    }

    fn evaluate_series(
        &self,
        _symbol: &str,
        _timeframe: Timeframe,
        candles: &[Candle],
        shared_catalog: Option<&PrecomputedCatalogMatrix>,
        active_rule_mask: u64,
        dials: &[f64],
    ) -> SandboxSignalSeries {
        let n = candles.len();
        if n == 0 {
            return SandboxSignalSeries::default();
        }

        let max_fresh_touches = dials.first().copied().unwrap_or(2.0).round().max(1.0) as usize;
        let stale_touch_penalty_mode = dials.get(1).copied().unwrap_or(0.0);
        let exhaustion_run_bars = dials.get(2).copied().unwrap_or(3.0).round().max(1.0) as usize;
        let exhaustion_min_atr_mult = dials.get(3).copied().unwrap_or(2.4).max(0.5);

        let enable_r1 = (active_rule_mask & 1) != 0 && max_fresh_touches < 90;
        let enable_r2 = (active_rule_mask & 2) != 0 && exhaustion_run_bars < 90;

        let owned_cat;
        let cat: &PrecomputedCatalogMatrix = match shared_catalog {
            Some(c) if c.bar_count == n => c,
            _ => {
                owned_cat = PrecomputedCatalogMatrix::compute(candles);
                &owned_cat
            }
        };

        let ind = precompute_or_get_pa_indicators(candles);

        let idx_choch = catalog_entry_index("pa.medio_pullback_end_choch");
        let idx_fibo = catalog_entry_index("pa.medio_golden_fibo_confluence");
        let idx_123bo = catalog_entry_index("pa.nukida_123bo_bull_trigger");
        let idx_star4 = catalog_entry_index("qmv.v2.blackbox_star_4plus");
        let idx_vpa_bull = catalog_entry_index("qmv.v2.vpa_effort_result_bull");
        let idx_money_in = catalog_entry_index("qmv.money_in_streak_2d");
        let idx_box7 = catalog_entry_index("qmv.v2.cycle_box7_distribution");

        let mut bars = Vec::with_capacity(n);
        let mut green_streak = 0_usize;

        for t in 0..n {
            let c = &candles[t];
            if t == 0 || !c.close.is_finite() || !c.open.is_finite() {
                bars.push(SandboxBarSignal::default());
                continue;
            }
            let prev_close = candles[t - 1].close;
            if c.close > c.open && c.close > prev_close {
                green_streak += 1;
            } else {
                green_streak = 0;
            }

            if t < 50 {
                bars.push(SandboxBarSignal::default());
                continue;
            }

            let atr = ind.atr14[t]
                .unwrap_or_else(|| (c.high - c.low).max(c.close.abs() * 0.015))
                .max(1.0e-6);
            let m50_opt = ind.sma50[t];
            let m50_prev = ind.sma50[t.saturating_sub(5)];
            let m20_opt = ind.sma20[t];
            let m50_ok = m50_opt.is_some_and(|m| c.close >= m * 0.99);
            let m50_rising = m50_opt
                .zip(m50_prev)
                .is_some_and(|(cur, old)| cur >= old * 0.998);
            let m20_above_m50 = m20_opt
                .zip(m50_opt)
                .is_some_and(|(m20, m50)| m20 >= m50 * 0.995);

            let mp = ind.pa_medio[t];
            let zone = ind.qmv_zones[t];
            let vpa = ind.qmv_vpa[t];
            let prev_vpa = ind.qmv_vpa[t - 1];
            let rvol5 = vpa.rvol_sma5.unwrap_or(1.0);

            let choch = cat_bool(cat, idx_choch, t);
            let fibo_conf = cat_bool(cat, idx_fibo, t) && c.close > prev_close && c.close > c.open;
            let bo_123 = cat_bool(cat, idx_123bo, t);
            let qmv_flow_ok = cat_recent(cat, idx_star4, t, 3)
                || (cat_recent(cat, idx_vpa_bull, t, 2) && cat_bool(cat, idx_money_in, t));

            // Authentic S8 / S9 / S10 triggers (`S8_S9_S10_BASELINE_V342`):
            let flip_or_sup = mp.flip_zone_level.or(zone.support_zone_upper);
            let near_retest_zone =
                flip_or_sup.is_some_and(|lvl| c.low <= lvl + 0.55 * atr && c.close >= lvl * 0.995);

            let s8_breakout = m50_ok
                && m50_rising
                && m20_above_m50
                && zone.breakout_body_2_3
                && rvol5 >= 1.25
                && c.close > c.open;
            let s8_retest = m50_ok
                && m50_rising
                && near_retest_zone
                && (prev_vpa.vpa_state == QmvVpaRegimeState::TietCung2A2
                    || vpa.vpa_state == QmvVpaRegimeState::TietCung2A2)
                && (vpa.spring || vpa.kill_red || rvol5 >= 1.05)
                && c.close > prev_close
                && c.close > c.open;
            let s9_pullback = mp.trend == MedioTrendState::Uptrend
                && m50_ok
                && m50_rising
                && ((choch && near_retest_zone) || (fibo_conf && mp.diamond_confluence));
            let s10_tam_hop = mp.trend == MedioTrendState::Uptrend
                && !mp.in_no_mans_land
                && m50_ok
                && m20_above_m50
                && qmv_flow_ok
                && (bo_123 || choch)
                && rvol5 >= 1.05;

            let mut long_entry = s8_breakout || s8_retest || s9_pullback || s10_tam_hop;
            let m50_broken = m50_opt.is_some_and(|m| c.close < m * 0.985 && prev_close < m);
            let xmas_warn = vpa.vpa_state == QmvVpaRegimeState::ChristmasTreeClimax;
            let medio_broken = mp.trend == MedioTrendState::Downtrend;
            let box7_trap = cat_bool(cat, idx_box7, t) && c.close < c.open;
            let long_exit = xmas_warn || medio_broken || m50_broken || box7_trap;

            let ref_level_opt = if s8_breakout {
                zone.resistance_zone_mid.or(mp.swing_high)
            } else {
                mp.flip_zone_level
                    .or(mp.imp_keylevel)
                    .or(zone.support_zone_mid)
            };
            let causal_touches = match ref_level_opt {
                Some(lvl) if lvl.is_finite() && lvl > 0.0 => {
                    let end_idx = if s8_breakout { t } else { t + 1 };
                    count_distinct_causal_touches(
                        candles,
                        t.saturating_sub(55),
                        end_idx,
                        lvl,
                        0.45 * atr,
                    )
                    .max(if s8_breakout {
                        usize::from(zone.resistance_touches)
                    } else {
                        usize::from(zone.support_touches.min(4))
                    })
                }
                _ => usize::from(zone.support_touches.max(1)),
            };

            let mut size_multiplier = 1.0_f64;
            let mut tp_scale_multiplier = 1.0_f64;

            if enable_r1 && long_entry && causal_touches > max_fresh_touches {
                if stale_touch_penalty_mode < 0.25 {
                    long_entry = false;
                    size_multiplier = 0.0;
                } else {
                    size_multiplier = 0.50;
                    tp_scale_multiplier = 0.75;
                }
            }

            let mut run_atr_excursion = 0.0_f64;
            if green_streak >= exhaustion_run_bars && t + 1 >= exhaustion_run_bars {
                let run_start = t + 1 - exhaustion_run_bars;
                let window_low = candles[run_start..=t]
                    .iter()
                    .map(|b| b.low)
                    .fold(f64::INFINITY, f64::min);
                if window_low.is_finite() {
                    run_atr_excursion = (c.close - window_low).max(0.0) / atr;
                }
            }
            if enable_r2 && long_entry && green_streak >= exhaustion_run_bars {
                let near_opposing_res = zone
                    .resistance_zone_lower
                    .is_some_and(|rl| c.high >= rl - 0.85 * atr)
                    || zone.causal_rr_ratio.is_some_and(|rr| rr < 1.35)
                    || m20_opt.is_some_and(|m20| (c.close - m20) >= 2.0 * atr);
                if run_atr_excursion >= exhaustion_min_atr_mult && near_opposing_res {
                    long_entry = false;
                    size_multiplier = 0.0;
                }
            }

            // Higher conviction on fresh touch #1/#2 (`diagnostic_score` breaks ties when portfolio slots compete)
            let freshness_bonus = (5_usize.saturating_sub(causal_touches)) as f64;
            let diagnostic_score = freshness_bonus * 2.0 + rvol5 - run_atr_excursion * 0.15;

            bars.push(SandboxBarSignal {
                long_entry,
                short_entry: false,
                long_exit,
                short_exit: false,
                size_multiplier,
                tp_scale_multiplier,
                diagnostic_score,
                ..SandboxBarSignal::default()
            });
        }

        SandboxSignalSeries { bars }
    }
}

#[inline]
fn count_distinct_causal_touches(
    candles: &[Candle],
    start: usize,
    end_exclusive: usize,
    level: f64,
    tol: f64,
) -> usize {
    let lo = level - tol;
    let hi = level + tol;
    let mut touches = 0_usize;
    let mut last_touch_bar: Option<usize> = None;
    for (idx, bar) in candles
        .iter()
        .enumerate()
        .take(end_exclusive.min(candles.len()))
        .skip(start)
    {
        if bar.low <= hi && bar.high >= lo {
            let distinct = last_touch_bar.is_none_or(|prev| idx >= prev + 3);
            if distinct {
                touches += 1;
            }
            last_touch_bar = Some(idx);
        }
    }
    touches.max(1)
}

#[inline]
fn cat_bool(cat: &PrecomputedCatalogMatrix, idx_opt: Option<usize>, bar_idx: usize) -> bool {
    let Some(c_idx) = idx_opt else {
        return false;
    };
    cat.point_at(c_idx, bar_idx)
        .is_some_and(|pt| pt.quality.is_valid() && pt.bool_value == Some(true))
}

#[inline]
fn cat_recent(
    cat: &PrecomputedCatalogMatrix,
    idx_opt: Option<usize>,
    bar_idx: usize,
    window: usize,
) -> bool {
    let Some(c_idx) = idx_opt else {
        return false;
    };
    let start = bar_idx.saturating_sub(window.saturating_sub(1));
    (start..=bar_idx).any(|k| {
        cat.point_at(c_idx, k)
            .is_some_and(|pt| pt.quality.is_valid() && pt.bool_value == Some(true))
    })
}
