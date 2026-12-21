use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};

use sha2::{Digest, Sha256};
use sumi_core::data::Timeframe;
use sumi_core::indicators::{
    BollingerOutput, CandleGeometry, IchimokuConfig, MacdOutput, MedioStructureBarPoint,
    MedioTrendState, Nukida123BoBarPoint, NukidaDirection, QmvBlackboxSeriesV2, QmvCycleBarPoint,
    QmvCycleNode, QmvRegimeDivBarPoint, QmvStarMomentum, QmvVnCandleClass, QmvVpaBarPoint,
    QmvVpaRegimeState, QmvZoneBarPoint, classify_qmv_vn_candle, compute_bollinger_slices,
    compute_cci, compute_ema_slices, compute_ichimoku, compute_macd_slices,
    compute_pa_medio_structure, compute_pa_nukida_123bo, compute_qmv_blackbox_v2,
    compute_qmv_merged_vpa, compute_qmv_regime_ribbon_div, compute_qmv_smart_money_cycle,
    compute_qmv_zone_3touch, compute_rsi_slices, compute_sma_slices, donchian_midpoint_series,
};
use sumi_core::model::Candle;
use sumi_core::scanner::{MarketRegime, PrecomputedCatalogMatrix, catalog_entry_index};

use super::{SandboxBarSignal, SandboxHypothesis, SandboxSignalSeries};

struct CachedAuditIndicators {
    sma20: Vec<Option<f64>>,
    sma50: Vec<Option<f64>>,
    ema200: Vec<Option<f64>>,
    rsi14: Vec<Option<f64>>,
    macd_std: MacdOutput,
    cci14: Vec<Option<f64>>,
    bb15_2: BollingerOutput,
    bb20_2: BollingerOutput,
    pa_medio: Vec<MedioStructureBarPoint>,
    pa_nukida: Vec<Nukida123BoBarPoint>,
    qmv_zones: Vec<QmvZoneBarPoint>,
    qmv_vpa: Vec<QmvVpaBarPoint>,
    qmv_regime_div: Vec<QmvRegimeDivBarPoint>,
    qmv_bb2: QmvBlackboxSeriesV2,
    qmv_cycle: Vec<QmvCycleBarPoint>,
}

fn get_cached_indicators(candles: &[Candle]) -> Arc<CachedAuditIndicators> {
    static CACHE: OnceLock<RwLock<HashMap<[u8; 32], Arc<CachedAuditIndicators>>>> = OnceLock::new();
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
    let built = Arc::new(CachedAuditIndicators {
        sma20: compute_sma_slices(&closes, 20),
        sma50: compute_sma_slices(&closes, 50),
        ema200: compute_ema_slices(&closes, 200),
        rsi14: compute_rsi_slices(&closes, 14),
        macd_std: compute_macd_slices(&closes, 12, 26, 9),
        cci14: compute_cci(candles, 14),
        bb15_2: compute_bollinger_slices(&closes, 15, 2.0),
        bb20_2: compute_bollinger_slices(&closes, 20, 2.0),
        pa_medio: compute_pa_medio_structure(candles),
        pa_nukida: compute_pa_nukida_123bo(candles),
        qmv_zones: compute_qmv_zone_3touch(candles),
        qmv_vpa: compute_qmv_merged_vpa(candles, 0.07),
        qmv_regime_div: compute_qmv_regime_ribbon_div(candles),
        qmv_bb2: compute_qmv_blackbox_v2(candles, 1.15),
        qmv_cycle: compute_qmv_smart_money_cycle(candles),
    });

    if let Ok(mut guard) = lock.write() {
        if guard.len() > 2_048 {
            guard.clear();
        }
        guard.insert(key, Arc::clone(&built));
    }
    built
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

// ============================================================================
// 1. Classical Benchmark B3: `RSI(period) < thresh` Pullback above `SMA50`
// ============================================================================
pub struct B3RsiPullbackSma50Plugin;

impl SandboxHypothesis for B3RsiPullbackSma50Plugin {
    fn plugin_id(&self) -> &'static str {
        "b3_rsi_pullback_sma50"
    }
    fn description_vi(&self) -> &'static str {
        "Benchmark B3: RSI(14) < 30/35 quá bán nhịp hồi trên nền xu hướng SMA50"
    }
    fn rule_components(&self) -> &[&'static str] {
        &["R1_SMA50_UPTREND_FILTER"]
    }
    fn dial_names(&self) -> &[&'static str] {
        &["rsi_period", "rsi_thresh", "sma50_floor_mult"]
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
        let n = candles.len();
        if n == 0 {
            return SandboxSignalSeries::default();
        }
        let rsi_p = (dials.first().copied().unwrap_or(14.0).round() as usize).clamp(2, 100);
        let thresh = dials.get(1).copied().unwrap_or(30.0).clamp(10.0, 50.0);
        let sma50_mult = dials.get(2).copied().unwrap_or(1.0).clamp(0.0, 1.05);
        let require_sma50 = (active_rule_mask & 1) != 0 && sma50_mult > 0.1;

        let ind = get_cached_indicators(candles);
        let owned_rsi;
        let rsi_slice: &[Option<f64>] = if rsi_p == 14 {
            &ind.rsi14
        } else {
            let closes: Vec<f64> = candles.iter().map(|c| c.close).collect();
            owned_rsi = compute_rsi_slices(&closes, rsi_p);
            &owned_rsi
        };

        let mut bars = Vec::with_capacity(n);
        for t in 0..n {
            if t < 50 {
                bars.push(SandboxBarSignal::default());
                continue;
            }
            let c = &candles[t];
            let r_cur = rsi_slice[t];
            let r_prev = rsi_slice[t - 1];
            let m50_ok = if require_sma50 {
                ind.sma50[t].is_some_and(|m| {
                    c.close >= m * sma50_mult
                        || (m >= ind.sma50[t.saturating_sub(10)].unwrap_or(m)
                            && c.close >= m * 0.94)
                })
            } else {
                true
            };
            // Strict RSI oversold dip or cross-up within last 3 bars while holding/reclaiming SMA50 trend
            let recent_dip =
                (t.saturating_sub(2)..=t).any(|k| rsi_slice[k].is_some_and(|rv| rv <= thresh));
            let turn_up = r_cur.zip(r_prev).is_some_and(|(rc, rp)| {
                (rp <= thresh && rc > thresh) || (recent_dip && rc > rp && c.close > c.open)
            });
            let long_entry = m50_ok && turn_up;
            let long_exit = r_cur.is_some_and(|rc| rc >= 65.0);
            bars.push(SandboxBarSignal {
                long_entry,
                short_entry: false,
                long_exit,
                short_exit: false,
                size_multiplier: 1.0,
                tp_scale_multiplier: 1.0,
                diagnostic_score: r_cur.unwrap_or(50.0),
                ..SandboxBarSignal::default()
            });
        }
        SandboxSignalSeries { bars }
    }
}

// ============================================================================
// 2. Single-Indicator ProxyBB v2 (`Blackbox tự tính`) Standalone Evaluator
// ============================================================================
pub struct SingleProxyBbV2Plugin;

impl SandboxHypothesis for SingleProxyBbV2Plugin {
    fn plugin_id(&self) -> &'static str {
        "single_proxy_bb_v2"
    }
    fn description_vi(&self) -> &'static str {
        "Đánh giá độc lập chỉ báo Blackbox tự tính (ProxyBB v2) không ghép Medio/Nukida/VPA"
    }
    fn rule_components(&self) -> &[&'static str] {
        &[]
    }
    fn dial_names(&self) -> &[&'static str] {
        &["mode", "min_stars", "low_zone"]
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
        let n = candles.len();
        if n == 0 {
            return SandboxSignalSeries::default();
        }
        let mode = dials.first().copied().unwrap_or(0.0).round() as i32;
        let min_stars = (dials.get(1).copied().unwrap_or(4.0).round() as u8).clamp(2, 5);
        let low_zone = dials.get(2).copied().unwrap_or(30.0).clamp(15.0, 48.0);

        let ind = get_cached_indicators(candles);
        let bb_bars = &ind.qmv_bb2.bars;
        let mut bars = Vec::with_capacity(n);

        for t in 0..n {
            if t < 50 || t >= bb_bars.len() {
                bars.push(SandboxBarSignal::default());
                continue;
            }
            let cur = &bb_bars[t];
            let prev = &bb_bars[t - 1];
            let c = &candles[t];
            let long_entry = match mode {
                // Mode 0: Star rating upgrade (`prev.stars < min_stars && cur.stars >= min_stars`)
                0 => {
                    prev.stars < min_stars
                        && cur.stars >= min_stars
                        && cur.star_momentum != QmvStarMomentum::KemHon
                }
                // Mode 1: Pure Z50_Safe turn-up out of `low_zone` (`uon_len_t_plus` or Z50_Safe T05 turn-up)
                1 => {
                    cur.uon_len_t_plus
                        || (prev.z50_safe_t05 <= low_zone
                            && cur.z50_safe_t05 > prev.z50_safe_t05 + 2.5
                            && cur.z50_safe_t20 >= 30.0)
                }
                // Mode 2: Explicit ProxyBB v2 BullSignal (`Signal2TPlusConfirm` / `Signal3` / `Signal4`)
                _ => {
                    cur.bull_signal.is_some() && cur.stars >= min_stars.min(3) && c.close >= c.open
                }
            };
            let long_exit = cur.bear_signal.is_some()
                || (prev.z50_safe_t20 >= 78.0 && cur.z50_safe_t20 < prev.z50_safe_t20 - 3.0);
            bars.push(SandboxBarSignal {
                long_entry,
                short_entry: false,
                long_exit,
                short_exit: false,
                size_multiplier: 1.0,
                tp_scale_multiplier: 1.0,
                diagnostic_score: f64::from(cur.stars) * 10.0 + cur.z50_safe_t05 * 0.1,
                ..SandboxBarSignal::default()
            });
        }
        SandboxSignalSeries { bars }
    }
}

// ============================================================================
// 3. Pure Classical Oscillator Standalone Duel (`RSI` vs `MACD` vs `BB Z-Score` vs `CCI`)
// ============================================================================
pub struct SingleOscillatorDuelPlugin;

impl SandboxHypothesis for SingleOscillatorDuelPlugin {
    fn plugin_id(&self) -> &'static str {
        "single_oscillator_duel"
    }
    fn description_vi(&self) -> &'static str {
        "Đấu trường đơn lẻ các dao động chuẩn: 0=RSI, 1=MACD Hist, 2=Bollinger Z-Score, 3=CCI"
    }
    fn rule_components(&self) -> &[&'static str] {
        &[]
    }
    fn dial_names(&self) -> &[&'static str] {
        &["osc_kind", "period", "threshold"]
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
        let n = candles.len();
        if n == 0 {
            return SandboxSignalSeries::default();
        }
        let osc_kind = dials.first().copied().unwrap_or(0.0).round() as i32;
        let period = (dials.get(1).copied().unwrap_or(14.0).round() as usize).clamp(5, 100);
        let threshold = dials.get(2).copied().unwrap_or(30.0);

        let ind = get_cached_indicators(candles);
        let closes: Vec<f64> = candles.iter().map(|c| c.close).collect();

        let owned_rsi;
        let rsi_ref: &[Option<f64>] = if osc_kind == 0 && period != 14 {
            owned_rsi = compute_rsi_slices(&closes, period);
            &owned_rsi
        } else {
            &ind.rsi14
        };

        let owned_bb;
        let bb_ref: &BollingerOutput = if osc_kind == 2 {
            if period == 15 {
                &ind.bb15_2
            } else if period == 20 {
                &ind.bb20_2
            } else {
                owned_bb = compute_bollinger_slices(&closes, period, 2.0);
                &owned_bb
            }
        } else {
            &ind.bb20_2
        };

        let owned_cci;
        let cci_ref: &[Option<f64>] = if osc_kind == 3 && period != 14 {
            owned_cci = compute_cci(candles, period);
            &owned_cci
        } else {
            &ind.cci14
        };

        let mut bars = Vec::with_capacity(n);
        for t in 0..n {
            if t < 50 {
                bars.push(SandboxBarSignal::default());
                continue;
            }
            let (long_entry, diag) = match osc_kind {
                // 0: Pure RSI cross above threshold (e.g. 30 / 35 / 50 momentum)
                0 => {
                    let ok = rsi_ref[t - 1]
                        .zip(rsi_ref[t])
                        .is_some_and(|(rp, rc)| rp <= threshold && rc > threshold);
                    (ok, rsi_ref[t].unwrap_or(0.0))
                }
                // 1: Pure MACD(12,26,9) Histogram zero-cross upward
                1 => {
                    let hp = ind.macd_std.histogram.get(t - 1).copied().flatten();
                    let hc = ind.macd_std.histogram.get(t).copied().flatten();
                    let ok = hp.zip(hc).is_some_and(|(p, c)| p <= 0.0 && c > 0.0);
                    (ok, hc.unwrap_or(0.0))
                }
                // 2: Pure Bollinger Z-Score cross above threshold (`threshold <= 0`: oversold reclaim e.g. -1.8; `threshold > 0`: momentum breakout e.g. +1.5)
                2 => {
                    let z_at = |k: usize| -> Option<f64> {
                        let m = bb_ref.middle.get(k).copied().flatten()?;
                        let u = bb_ref.upper.get(k).copied().flatten()?;
                        let half_w = (u - m) * 0.5; // 1.0 sigma since std_mult = 2.0
                        (half_w > 1.0e-9).then_some((candles[k].close - m) / half_w)
                    };
                    let zp = z_at(t - 1);
                    let zc = z_at(t);
                    let ok = zp
                        .zip(zc)
                        .is_some_and(|(p, c)| p <= threshold && c > threshold);
                    (ok, zc.unwrap_or(0.0))
                }
                // 3: Pure CCI cross above threshold (e.g. -100 oversold or +100 breakout)
                _ => {
                    let ok = cci_ref[t - 1]
                        .zip(cci_ref[t])
                        .is_some_and(|(cp, cc)| cp <= threshold && cc > threshold);
                    (ok, cci_ref[t].unwrap_or(0.0) * 0.01)
                }
            };
            bars.push(SandboxBarSignal {
                long_entry,
                short_entry: false,
                long_exit: false,
                short_exit: false,
                size_multiplier: 1.0,
                tp_scale_multiplier: 1.0,
                diagnostic_score: diag,
                ..SandboxBarSignal::default()
            });
        }
        SandboxSignalSeries { bars }
    }
}

// ============================================================================
// 4. Pure Ichimoku Parameter Duel (`(6,18,36)` vs `(9,26,52)` vs `(10,30,60)`)
// ============================================================================
pub struct SingleIchimokuDuelPlugin;

impl SandboxHypothesis for SingleIchimokuDuelPlugin {
    fn plugin_id(&self) -> &'static str {
        "single_ichimoku_duel"
    }
    fn description_vi(&self) -> &'static str {
        "So găng thông số Ichimoku độc lập: QMV (6,18,36) vs Cổ điển (9,26,52) vs Hiện đại 5 ngày (10,30,60)"
    }
    fn rule_components(&self) -> &[&'static str] {
        &[]
    }
    fn dial_names(&self) -> &[&'static str] {
        &["tenkan", "kijun", "senkou_b_mult"]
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
        let n = candles.len();
        if n == 0 {
            return SandboxSignalSeries::default();
        }
        let tenkan = (dials.first().copied().unwrap_or(6.0).round() as usize).clamp(3, 60);
        let kijun = (dials.get(1).copied().unwrap_or(18.0).round() as usize)
            .max(tenkan + 2)
            .min(120);
        let sb_mult = dials.get(2).copied().unwrap_or(2.0).clamp(1.5, 3.0);
        let senkou_b = ((kijun as f64 * sb_mult).round() as usize).clamp(kijun + 4, 240);

        let icfg = IchimokuConfig {
            tenkan_period: tenkan,
            kijun_period: kijun,
            senkou_b_period: senkou_b,
            displacement: kijun,
            show_chikou: false,
        };
        let ichi = compute_ichimoku(candles, icfg);
        let raw_sb = donchian_midpoint_series(candles, senkou_b);

        let mut bars = Vec::with_capacity(n);
        for t in 0..n {
            if t < senkou_b.max(kijun * 2).max(50) {
                bars.push(SandboxBarSignal::default());
                continue;
            }
            let c = &candles[t];
            let prev_c = candles[t - 1].close;
            let (Some(tk), Some(kj), Some(sa), Some(sb), Some(sa_p), Some(sb_p)) = (
                ichi.tenkan[t],
                ichi.kijun[t],
                ichi.senkou_a[t],
                ichi.senkou_b[t],
                ichi.senkou_a[t - 1],
                ichi.senkou_b[t - 1],
            ) else {
                bars.push(SandboxBarSignal::default());
                continue;
            };
            let tk_p = ichi.tenkan[t - 1].unwrap_or(tk);
            let kj_p = ichi.kijun[t - 1].unwrap_or(kj);
            let top = sa.max(sb);
            let top_p = sa_p.max(sb_p);
            let raw_sa_t = 0.5 * (tk + kj);
            let raw_sb_t = raw_sb[t].unwrap_or(sb);

            let kumo_break = prev_c <= top_p && c.close > top;
            let tk_cross_above = c.close > top && tk_p <= kj_p && tk > kj;
            let chikou_free = c.close > candles[t - kijun].close;
            let future_bull = raw_sa_t >= raw_sb_t;

            let long_entry =
                (kumo_break || tk_cross_above) && tk >= kj && chikou_free && future_bull;
            let long_exit = c.close < sa.min(sb) && c.close < c.open;
            bars.push(SandboxBarSignal {
                long_entry,
                short_entry: false,
                long_exit,
                short_exit: false,
                size_multiplier: 1.0,
                tp_scale_multiplier: 1.0,
                diagnostic_score: if top > 0.0 {
                    (c.close - top) / top
                } else {
                    0.0
                },
                ..SandboxBarSignal::default()
            });
        }
        SandboxSignalSeries { bars }
    }
}

// ============================================================================
// 5. Pure Bollinger Parameter Duel (`BB(15, 2.0)` vs `BB(20, 2.0)`)
// ============================================================================
pub struct SingleBollingerDuelPlugin;

impl SandboxHypothesis for SingleBollingerDuelPlugin {
    fn plugin_id(&self) -> &'static str {
        "single_bollinger_duel"
    }
    fn description_vi(&self) -> &'static str {
        "So găng thông số Bollinger độc lập: QMV BB(15,2) vs Cổ điển BB(20,2) (0=Pullback Uptrend, 1=Squeeze Breakout)"
    }
    fn rule_components(&self) -> &[&'static str] {
        &[]
    }
    fn dial_names(&self) -> &[&'static str] {
        &["bb_period", "bb_std", "setup_mode"]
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
        let n = candles.len();
        if n == 0 {
            return SandboxSignalSeries::default();
        }
        let period = (dials.first().copied().unwrap_or(15.0).round() as usize).clamp(5, 100);
        let std_mult = dials.get(1).copied().unwrap_or(2.0).clamp(1.0, 3.5);
        let setup_mode = dials.get(2).copied().unwrap_or(0.0).round() as i32;

        let ind = get_cached_indicators(candles);
        let owned_bb;
        let bb: &BollingerOutput = if period == 15 && (std_mult - 2.0).abs() < 1.0e-6 {
            &ind.bb15_2
        } else if period == 20 && (std_mult - 2.0).abs() < 1.0e-6 {
            &ind.bb20_2
        } else {
            let closes: Vec<f64> = candles.iter().map(|c| c.close).collect();
            owned_bb = compute_bollinger_slices(&closes, period, std_mult);
            &owned_bb
        };

        let mut bars = Vec::with_capacity(n);
        for t in 0..n {
            if t < 50 {
                bars.push(SandboxBarSignal::default());
                continue;
            }
            let c = &candles[t];
            let prev = &candles[t - 1];
            let (Some(up), Some(mid), Some(lo), Some(up_p), Some(mid_p), Some(lo_p)) = (
                bb.upper[t],
                bb.middle[t],
                bb.lower[t],
                bb.upper[t - 1],
                bb.middle[t - 1],
                bb.lower[t - 1],
            ) else {
                bars.push(SandboxBarSignal::default());
                continue;
            };

            let long_entry = if setup_mode == 0 {
                // Mode 0: Uptrend Pullback / Lower-Band Dip & Reclaim above SMA50
                let m50_up = ind.sma50[t].is_some_and(|m50| c.close >= m50 * 0.985);
                let dipped = c.low <= lo * 1.008 || prev.low <= lo_p * 1.008;
                m50_up && dipped && c.close > lo && c.close > c.open && c.close > prev.close
            } else {
                // Mode 1: Volatility Squeeze Upper-Band Breakout
                let bw_prev = if mid_p > 0.0 {
                    ((up_p - lo_p) / mid_p) * 100.0
                } else {
                    999.0
                };
                bw_prev <= 14.0 && prev.close <= up_p && c.close > up && c.close > c.open
            };

            bars.push(SandboxBarSignal {
                long_entry,
                short_entry: false,
                long_exit: c.close < mid && setup_mode == 1,
                short_exit: false,
                size_multiplier: 1.0,
                tp_scale_multiplier: 1.0,
                diagnostic_score: if mid > 0.0 {
                    (c.close - mid) / mid
                } else {
                    0.0
                },
                ..SandboxBarSignal::default()
            });
        }
        SandboxSignalSeries { bars }
    }
}

// ============================================================================
// 6. Divergence Duel (`RSI Div` vs `MACD Div` vs `CCI Div` vs `Combined`)
// ============================================================================
pub struct SingleDivergenceDuelPlugin;

impl SandboxHypothesis for SingleDivergenceDuelPlugin {
    fn plugin_id(&self) -> &'static str {
        "single_divergence_duel"
    }
    fn description_vi(&self) -> &'static str {
        "So găng Phân kỳ RSI vs Phân kỳ MACD vs Phân kỳ CCI đơn lẻ và gộp chung"
    }
    fn rule_components(&self) -> &[&'static str] {
        &["R1_RSI_BULL_DIV", "R2_MACD_BULL_DIV", "R3_CCI_BULL_DIV"]
    }
    fn dial_names(&self) -> &[&'static str] {
        &["combine_mode", "require_green_confirm"]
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
        let combine_mode = dials.first().copied().unwrap_or(0.0).round() as i32;
        let req_green = dials.get(1).copied().unwrap_or(1.0) >= 0.5;

        let owned_cat;
        let cat: &PrecomputedCatalogMatrix = match shared_catalog {
            Some(c) if c.bar_count == n => c,
            _ => {
                owned_cat = PrecomputedCatalogMatrix::compute(candles);
                &owned_cat
            }
        };
        let ind = get_cached_indicators(candles);

        let idx_rsi_reg = catalog_entry_index("divergence.rsi_regular_bullish");
        let idx_rsi_hid = catalog_entry_index("divergence.rsi_hidden_bullish");
        let idx_macd_reg = catalog_entry_index("divergence.macd_regular_bullish");
        let idx_macd_hid = catalog_entry_index("divergence.macd_hidden_bullish");
        let idx_cci_reg = catalog_entry_index("divergence.cci_regular_bullish");
        let idx_cci_hid = catalog_entry_index("divergence.cci_hidden_bullish");

        let use_r1 = (active_rule_mask & 1) != 0;
        let use_r2 = (active_rule_mask & 2) != 0;
        let use_r3 = (active_rule_mask & 4) != 0;

        let mut bars = Vec::with_capacity(n);
        for t in 0..n {
            if t < 50 {
                bars.push(SandboxBarSignal::default());
                continue;
            }
            let c = &candles[t];
            let prev = &candles[t - 1];
            let reg = ind.qmv_regime_div[t];

            let rsi_div = use_r1
                && (cat_recent(cat, idx_rsi_reg, t, 3) || cat_recent(cat, idx_rsi_hid, t, 2));
            let macd_div = use_r2
                && (reg.macd_three_bottom_bull_div
                    || cat_recent(cat, idx_macd_reg, t, 3)
                    || cat_recent(cat, idx_macd_hid, t, 2));
            let cci_div = use_r3
                && (cat_recent(cat, idx_cci_reg, t, 3) || cat_recent(cat, idx_cci_hid, t, 2));

            let cnt = u8::from(rsi_div) + u8::from(macd_div) + u8::from(cci_div);
            let raw_ok = match combine_mode {
                0 => cnt >= 1, // Any enabled divergence
                1 => cnt >= 2, // >= 2 oscillators agree
                2 => rsi_div,  // Pure RSI divergence
                3 => macd_div, // Pure MACD divergence
                _ => cci_div,  // Pure CCI divergence
            };
            let green_ok = !req_green || (c.close > c.open && c.close > prev.close);
            bars.push(SandboxBarSignal {
                long_entry: raw_ok && green_ok,
                short_entry: false,
                long_exit: false,
                short_exit: false,
                size_multiplier: 1.0,
                tp_scale_multiplier: 1.0,
                diagnostic_score: f64::from(cnt),
                ..SandboxBarSignal::default()
            });
        }
        SandboxSignalSeries { bars }
    }
}

// ============================================================================
// 7. Three Pure Standalone Doctrine Pillars (`VPA`, `Medio PA`, `Nukida 123BO`)
// ============================================================================
pub struct PureVpaPillarPlugin;

impl SandboxHypothesis for PureVpaPillarPlugin {
    fn plugin_id(&self) -> &'static str {
        "pure_vpa_pillar"
    }
    fn description_vi(&self) -> &'static str {
        "Thuần VPA Độc lập (Cạn cung 2A-2 / Spring / KillRed + Cầu quay lại, không Blackbox/Medio/Ichimoku)"
    }
    fn rule_components(&self) -> &[&'static str] {
        &[]
    }
    fn dial_names(&self) -> &[&'static str] {
        &["min_rvol_demand"]
    }
    fn evaluate_series(
        &self,
        _symbol: &str,
        _timeframe: Timeframe,
        candles: &[Candle],
        shared_catalog: Option<&PrecomputedCatalogMatrix>,
        _active_rule_mask: u64,
        dials: &[f64],
    ) -> SandboxSignalSeries {
        let n = candles.len();
        if n == 0 {
            return SandboxSignalSeries::default();
        }
        let min_rvol = dials.first().copied().unwrap_or(1.10).clamp(0.8, 2.5);
        let owned_cat;
        let cat: &PrecomputedCatalogMatrix = match shared_catalog {
            Some(c) if c.bar_count == n => c,
            _ => {
                owned_cat = PrecomputedCatalogMatrix::compute(candles);
                &owned_cat
            }
        };
        let ind = get_cached_indicators(candles);
        let idx_dry = catalog_entry_index("qmv.vsa_support_dry_up");
        let idx_spr = catalog_entry_index("vsa.spring");

        let mut bars = Vec::with_capacity(n);
        for t in 0..n {
            if t < 50 {
                bars.push(SandboxBarSignal::default());
                continue;
            }
            let c = &candles[t];
            let prev = &candles[t - 1];
            let vpa = ind.qmv_vpa[t];
            let prev_vpa = ind.qmv_vpa[t - 1];
            let rvol5 = vpa.rvol_sma5.unwrap_or(0.0);
            let geom = CandleGeometry::from_candle(c);

            let dry_up = matches!(
                prev_vpa.vpa_state,
                QmvVpaRegimeState::TietCung2A2 | QmvVpaRegimeState::CanCungExhaust
            ) || cat_recent(cat, idx_dry, t - 1, 3);
            let demand_return = c.close > prev.close
                && c.close > c.open
                && geom.close_location >= 0.65
                && rvol5 >= min_rvol;
            let spring_event =
                (vpa.spring || vpa.kill_red || cat_bool(cat, idx_spr, t)) && c.close >= c.open;

            bars.push(SandboxBarSignal {
                long_entry: (dry_up && demand_return) || spring_event,
                short_entry: false,
                long_exit: vpa.vpa_state == QmvVpaRegimeState::ChristmasTreeClimax,
                short_exit: false,
                size_multiplier: 1.0,
                tp_scale_multiplier: 1.0,
                diagnostic_score: rvol5,
                ..SandboxBarSignal::default()
            });
        }
        SandboxSignalSeries { bars }
    }
}

pub struct PureMedioPaPillarPlugin;

impl SandboxHypothesis for PureMedioPaPillarPlugin {
    fn plugin_id(&self) -> &'static str {
        "pure_medio_pa_pillar"
    }
    fn description_vi(&self) -> &'static str {
        "Thuần Medio Price Action Độc lập (Cấu trúc Uptrend + Keylevel / FlipZone / Fibo 0.5–0.618 + CHoCH)"
    }
    fn rule_components(&self) -> &[&'static str] {
        &[]
    }
    fn dial_names(&self) -> &[&'static str] {
        &["max_keylevel_touches"]
    }
    fn evaluate_series(
        &self,
        _symbol: &str,
        _timeframe: Timeframe,
        candles: &[Candle],
        shared_catalog: Option<&PrecomputedCatalogMatrix>,
        _active_rule_mask: u64,
        dials: &[f64],
    ) -> SandboxSignalSeries {
        let n = candles.len();
        if n == 0 {
            return SandboxSignalSeries::default();
        }
        let max_touches = (dials.first().copied().unwrap_or(99.0).round() as u8).max(1);
        let owned_cat;
        let cat: &PrecomputedCatalogMatrix = match shared_catalog {
            Some(c) if c.bar_count == n => c,
            _ => {
                owned_cat = PrecomputedCatalogMatrix::compute(candles);
                &owned_cat
            }
        };
        let ind = get_cached_indicators(candles);
        let idx_choch = catalog_entry_index("pa.medio_pullback_end_choch");
        let idx_fibo = catalog_entry_index("pa.medio_golden_fibo_confluence");

        let mut bars = Vec::with_capacity(n);
        for t in 0..n {
            if t < 50 {
                bars.push(SandboxBarSignal::default());
                continue;
            }
            let c = &candles[t];
            let prev = &candles[t - 1];
            let mp = ind.pa_medio[t];
            let choch = cat_bool(cat, idx_choch, t);
            let fibo = cat_bool(cat, idx_fibo, t) && c.close > c.open && c.close > prev.close;
            let touch_ok = mp.keylevel_touches <= max_touches;

            let long_entry = mp.trend == MedioTrendState::Uptrend
                && !mp.in_no_mans_land
                && touch_ok
                && (choch || fibo);

            bars.push(SandboxBarSignal {
                long_entry,
                short_entry: false,
                long_exit: mp.trend == MedioTrendState::Downtrend,
                short_exit: false,
                size_multiplier: 1.0,
                tp_scale_multiplier: 1.0,
                diagnostic_score: f64::from(5_u8.saturating_sub(mp.keylevel_touches.min(5))),
                ..SandboxBarSignal::default()
            });
        }
        SandboxSignalSeries { bars }
    }
}

pub struct PureNukida123BoPillarPlugin;

impl SandboxHypothesis for PureNukida123BoPillarPlugin {
    fn plugin_id(&self) -> &'static str {
        "pure_nukida_123bo_pillar"
    }
    fn description_vi(&self) -> &'static str {
        "Thuần Nukida 123BO Độc lập (123BO Bull Trigger + Finger Counter-Trend Room >= 2.5R, không Blackbox/Medio/VPA)"
    }
    fn rule_components(&self) -> &[&'static str] {
        &[]
    }
    fn dial_names(&self) -> &[&'static str] {
        &["min_room_r"]
    }
    fn evaluate_series(
        &self,
        _symbol: &str,
        _timeframe: Timeframe,
        candles: &[Candle],
        shared_catalog: Option<&PrecomputedCatalogMatrix>,
        _active_rule_mask: u64,
        dials: &[f64],
    ) -> SandboxSignalSeries {
        let n = candles.len();
        if n == 0 {
            return SandboxSignalSeries::default();
        }
        let min_room_r = dials.first().copied().unwrap_or(1.2).clamp(0.5, 4.0);
        let owned_cat;
        let cat: &PrecomputedCatalogMatrix = match shared_catalog {
            Some(c) if c.bar_count == n => c,
            _ => {
                owned_cat = PrecomputedCatalogMatrix::compute(candles);
                &owned_cat
            }
        };
        let ind = get_cached_indicators(candles);
        let idx_123_bull = catalog_entry_index("pa.nukida_123bo_bull_trigger");
        let idx_123_bear = catalog_entry_index("pa.nukida_123bo_bear_trigger");

        let mut bars = Vec::with_capacity(n);
        for t in 0..n {
            if t < 50 {
                bars.push(SandboxBarSignal::default());
                continue;
            }
            let np = ind.pa_nukida[t];
            let bo_bull = cat_bool(cat, idx_123_bull, t);
            let finger_bull = np.counter_trend_finger_allowed
                && np
                    .active_123bo
                    .is_some_and(|p| p.direction == NukidaDirection::Long);
            let room_ok = np.room_to_opp_r >= min_room_r || finger_bull;

            bars.push(SandboxBarSignal {
                long_entry: (bo_bull || finger_bull) && room_ok && !np.wick_sweep_penalty,
                short_entry: false,
                long_exit: cat_bool(cat, idx_123_bear, t),
                short_exit: false,
                size_multiplier: 1.0,
                tp_scale_multiplier: 1.0,
                diagnostic_score: np.room_to_opp_r.min(10.0),
                ..SandboxBarSignal::default()
            });
        }
        SandboxSignalSeries { bars }
    }
}

// ============================================================================
// 8. Multi-Indicator Playbook Clause-Level Leave-One-Out Ablation Plugins
//    (`S1`, `S2`, `S6`, `S8`, `S9`, `S10 Tam Hợp`)
// ============================================================================

/// `S1 · QMV Mua Hỗ Trợ KT01` component-by-component LOO decomposition.
pub struct AblateS1SupportVpaPlugin;

impl SandboxHypothesis for AblateS1SupportVpaPlugin {
    fn plugin_id(&self) -> &'static str {
        "ablate_s1_support_vpa"
    }
    fn description_vi(&self) -> &'static str {
        "Bóc tách Leave-One-Out từng điều kiện trong S1 (Mua Hỗ Trợ KT01)"
    }
    fn rule_components(&self) -> &[&'static str] {
        &[
            "R1_STRUCTURE_NOT_DOWNTREND_BOX678",
            "R2_NEAR_SUPPORT_ZONE_2TOUCH",
            "R3_VPA_DRYUP_OR_SPRING",
            "R4_TOP_THIRD_RVOL_CONFIRM",
            "R5_NO_PANIC_BEAR_AT_SUPPORT",
        ]
    }
    fn evaluate_series(
        &self,
        _symbol: &str,
        _timeframe: Timeframe,
        candles: &[Candle],
        shared_catalog: Option<&PrecomputedCatalogMatrix>,
        mask: u64,
        _dials: &[f64],
    ) -> SandboxSignalSeries {
        let n = candles.len();
        if n == 0 {
            return SandboxSignalSeries::default();
        }
        let owned_cat;
        let cat = match shared_catalog {
            Some(c) if c.bar_count == n => c,
            _ => {
                owned_cat = PrecomputedCatalogMatrix::compute(candles);
                &owned_cat
            }
        };
        let ind = get_cached_indicators(candles);
        let idx_sup = catalog_entry_index("sr.near_support");
        let idx_dry = catalog_entry_index("qmv.vsa_support_dry_up");
        let idx_spr = catalog_entry_index("vsa.spring");
        let idx_dem = catalog_entry_index("vsa.strong_demand_at_support");

        let mut bars = Vec::with_capacity(n);
        for t in 0..n {
            if t < 50 {
                bars.push(SandboxBarSignal::default());
                continue;
            }
            let c = &candles[t];
            let prev_c = candles[t - 1].close;
            let vpa = ind.qmv_vpa[t];
            let zone = ind.qmv_zones[t];
            let rvol5 = vpa.rvol_sma5.unwrap_or(0.0);
            let geom = CandleGeometry::from_candle(c);
            let c_eval = classify_qmv_vn_candle(c, Some(prev_c), 0.07, vpa.vol_sma5);

            // Base trigger when mask == 0: positive green demand bar at/above prior close
            let raw_green = c.close > prev_c && c.close >= c.open;

            let regime = cat.regime_at(t);
            let e200_ok = ind.ema200[t].is_some_and(|e| c.close >= e);
            let cycle_bad = matches!(
                ind.qmv_cycle[t].node,
                QmvCycleNode::Node6Breakdown
                    | QmvCycleNode::Node7Redistrib
                    | QmvCycleNode::Node8MarkdownPanic
            );
            let r1_ok =
                (mask & 1) == 0 || !((regime == MarketRegime::Downtrend && !e200_ok) || cycle_bad);
            let r2_ok =
                (mask & 2) == 0 || zone.support_touches >= 2 || cat_recent(cat, idx_sup, t, 3);
            let spring_or_kill = vpa.spring
                || vpa.kill_red
                || cat_bool(cat, idx_spr, t)
                || cat_bool(cat, idx_dem, t);
            let dry_up = matches!(
                vpa.vpa_state,
                QmvVpaRegimeState::TietCung2A2 | QmvVpaRegimeState::CanCungExhaust
            ) || cat_recent(cat, idx_dry, t, 3);
            let r3_ok = (mask & 4) == 0 || (dry_up || spring_or_kill);
            let top_bull = raw_green
                && (geom.close_location >= 0.6667
                    || c_eval.class == QmvVnCandleClass::OneThirdTopBull)
                && rvol5 >= 1.05;
            let r4_ok = (mask & 8) == 0 || (top_bull || spring_or_kill);
            let panic = matches!(
                c_eval.class,
                QmvVnCandleClass::OneThirdBottomBear | QmvVnCandleClass::MarubozuBear
            ) && rvol5 >= 1.35;
            let r5_ok = (mask & 16) == 0 || !panic;

            bars.push(SandboxBarSignal {
                long_entry: (raw_green || spring_or_kill)
                    && r1_ok
                    && r2_ok
                    && r3_ok
                    && r4_ok
                    && r5_ok,
                short_entry: false,
                long_exit: false,
                short_exit: false,
                size_multiplier: 1.0,
                tp_scale_multiplier: 1.0,
                diagnostic_score: rvol5,
                ..SandboxBarSignal::default()
            });
        }
        SandboxSignalSeries { bars }
    }
}

/// `S2 · QMV Bắt Đáy An Toàn Đáy 2 Phân Kỳ` component-by-component LOO decomposition.
pub struct AblateS2BottomDivPlugin;

impl SandboxHypothesis for AblateS2BottomDivPlugin {
    fn plugin_id(&self) -> &'static str {
        "ablate_s2_bottom_div"
    }
    fn description_vi(&self) -> &'static str {
        "Bóc tách Leave-One-Out từng điều kiện trong S2 (Đáy 2 Phân Kỳ Dương)"
    }
    fn rule_components(&self) -> &[&'static str] {
        &[
            "R1_EMA200_OR_15PCT_DEEP_PULLBACK_CRADLE",
            "R2_RSI_BULL_DIV",
            "R3_MACD_3BOTTOM_OR_BULL_DIV",
            "R4_CCI_BULL_DIV",
            "R5_CANDLE_OR_SPRING_CONFIRM",
            "R6_NO_DIST_ON_WAY_DOWN",
        ]
    }
    fn evaluate_series(
        &self,
        _symbol: &str,
        _timeframe: Timeframe,
        candles: &[Candle],
        shared_catalog: Option<&PrecomputedCatalogMatrix>,
        mask: u64,
        _dials: &[f64],
    ) -> SandboxSignalSeries {
        let n = candles.len();
        if n == 0 {
            return SandboxSignalSeries::default();
        }
        let owned_cat;
        let cat = match shared_catalog {
            Some(c) if c.bar_count == n => c,
            _ => {
                owned_cat = PrecomputedCatalogMatrix::compute(candles);
                &owned_cat
            }
        };
        let ind = get_cached_indicators(candles);
        let idx_rsi = catalog_entry_index("divergence.rsi_regular_bullish");
        let idx_macd = catalog_entry_index("divergence.macd_regular_bullish");
        let idx_cci = catalog_entry_index("divergence.cci_regular_bullish");

        let mut bars = Vec::with_capacity(n);
        for t in 0..n {
            if t < 50 {
                bars.push(SandboxBarSignal::default());
                continue;
            }
            let c = &candles[t];
            let prev_c = candles[t - 1].close;
            let vpa = ind.qmv_vpa[t];
            let reg = ind.qmv_regime_div[t];
            let rvol5 = vpa.rvol_sma5.unwrap_or(0.0);
            let geom = CandleGeometry::from_candle(c);

            let hi_120 = candles[t.saturating_sub(120)..=t]
                .iter()
                .map(|b| b.high)
                .fold(0.0_f64, f64::max);
            let dd_pct = if hi_120 > 0.0 {
                ((hi_120 - c.close) / hi_120) * 100.0
            } else {
                0.0
            };
            let deep_ok = ind.ema200[t].is_some_and(|e| c.close <= e * 1.05) || dd_pct >= 15.0;
            let r1_ok = (mask & 1) == 0 || deep_ok;

            let rsi_d = (mask & 2) != 0 && cat_recent(cat, idx_rsi, t, 4);
            let macd_d = (mask & 4) != 0
                && (reg.macd_three_bottom_bull_div || cat_recent(cat, idx_macd, t, 4));
            let cci_d = (mask & 8) != 0 && cat_recent(cat, idx_cci, t, 4);
            let any_div_bit_on = (mask & 0b1110) != 0;
            let div_ok = if any_div_bit_on {
                rsi_d || macd_d || cci_d
            } else {
                // Base without divergence bits: oversold RSI <= 32 bounce
                ind.rsi14[t - 1].is_some_and(|r| r <= 32.0) && c.close > prev_c
            };

            let confirm_ok = vpa.kill_red
                || vpa.spring
                || (c.close > prev_c
                    && c.close >= c.open
                    && geom.close_location >= 0.55
                    && rvol5 >= 0.90);
            let r5_ok = (mask & 16) == 0 || confirm_ok;
            let r6_ok = (mask & 32) == 0 || vpa.vpa_state != QmvVpaRegimeState::DistOnWayDown;

            bars.push(SandboxBarSignal {
                long_entry: div_ok && r1_ok && r5_ok && r6_ok && c.close >= c.open,
                short_entry: false,
                long_exit: false,
                short_exit: false,
                size_multiplier: 1.0,
                tp_scale_multiplier: 1.0,
                diagnostic_score: dd_pct,
                ..SandboxBarSignal::default()
            });
        }
        SandboxSignalSeries { bars }
    }
}

/// `S6 · QMV Hội Tụ Đa Cổng` component-by-component LOO decomposition.
pub struct AblateS6MultiGatePlugin;

impl SandboxHypothesis for AblateS6MultiGatePlugin {
    fn plugin_id(&self) -> &'static str {
        "ablate_s6_multigate"
    }
    fn description_vi(&self) -> &'static str {
        "Bóc tách Leave-One-Out 4 trụ cột trong S6 (Hội Tụ Đa Cổng)"
    }
    fn rule_components(&self) -> &[&'static str] {
        &[
            "R1_REGIME_AND_MA20_MA50_TREND",
            "R2_PROXYBB_3STAR_Z50_FLOW",
            "R3_VPA_OR_BREAKOUT_SETUP",
            "R4_ICHIMOKU_V7_TRIGGER",
            "R5_RVOL_115_GREEN_CANDLE",
        ]
    }
    fn evaluate_series(
        &self,
        _symbol: &str,
        _timeframe: Timeframe,
        candles: &[Candle],
        shared_catalog: Option<&PrecomputedCatalogMatrix>,
        mask: u64,
        _dials: &[f64],
    ) -> SandboxSignalSeries {
        let n = candles.len();
        if n == 0 {
            return SandboxSignalSeries::default();
        }
        let owned_cat;
        let cat = match shared_catalog {
            Some(c) if c.bar_count == n => c,
            _ => {
                owned_cat = PrecomputedCatalogMatrix::compute(candles);
                &owned_cat
            }
        };
        let ind = get_cached_indicators(candles);
        let idx_kumo = catalog_entry_index("qmv.ichimoku_v7_kumo_break_up");
        let idx_tk = catalog_entry_index("qmv.ichimoku_v7_tk_cross_up");
        let idx_nh50 = catalog_entry_index("qmv.new_high_50");
        let idx_dry = catalog_entry_index("qmv.vsa_support_dry_up");

        let mut bars = Vec::with_capacity(n);
        for t in 0..n {
            if t < 50 {
                bars.push(SandboxBarSignal::default());
                continue;
            }
            let c = &candles[t];
            let prev_c = candles[t - 1].close;
            let (Some(m20), Some(m50)) = (ind.sma20[t], ind.sma50[t]) else {
                bars.push(SandboxBarSignal::default());
                continue;
            };
            let bb = &ind.qmv_bb2.bars[t];
            let vpa = ind.qmv_vpa[t];
            let zone = ind.qmv_zones[t];
            let rvol5 = vpa.rvol_sma5.unwrap_or(0.0);

            let p1_trend = matches!(
                cat.regime_at(t),
                MarketRegime::Uptrend | MarketRegime::Pullback | MarketRegime::Recovery
            ) && c.close >= m50
                && m20 >= m50 * 0.985;
            let p2_flow = bb.stars >= 3
                && bb.tmc >= bb.tma20
                && bb.z50_safe_t20 >= 42.0
                && bb.star_momentum != QmvStarMomentum::KemHon;
            let vpa_setup = zone.breakout_body_2_3
                || vpa.spring
                || vpa.kill_red
                || cat_bool(cat, idx_nh50, t)
                || (cat_recent(cat, idx_dry, t - 1, 3) && rvol5 >= 1.15);
            let ichi_setup = cat_bool(cat, idx_kumo, t) || cat_bool(cat, idx_tk, t);
            let p4_rvol = rvol5 >= 1.15 && c.close > prev_c && c.close > c.open;

            let r1_ok = (mask & 1) == 0 || p1_trend;
            let r2_ok = (mask & 2) == 0 || p2_flow;
            let setup_any = match ((mask & 4) != 0, (mask & 8) != 0) {
                (true, true) => vpa_setup || ichi_setup,
                (true, false) => vpa_setup,
                (false, true) => ichi_setup,
                (false, false) => c.close > prev_c,
            };
            let r5_ok = (mask & 16) == 0 || p4_rvol;

            bars.push(SandboxBarSignal {
                long_entry: r1_ok && r2_ok && setup_any && r5_ok && c.close > c.open,
                short_entry: false,
                long_exit: false,
                short_exit: false,
                size_multiplier: 1.0,
                tp_scale_multiplier: 1.0,
                diagnostic_score: f64::from(bb.stars) + rvol5,
                ..SandboxBarSignal::default()
            });
        }
        SandboxSignalSeries { bars }
    }
}

/// `S8 · QMV Vượt Cản & Retest Đỉnh Cũ Cạn Cung 2A-2` component-by-component LOO decomposition.
pub struct AblateS8Retest2A2Plugin;

impl SandboxHypothesis for AblateS8Retest2A2Plugin {
    fn plugin_id(&self) -> &'static str {
        "ablate_s8_retest_2a2"
    }
    fn description_vi(&self) -> &'static str {
        "Bóc tách Leave-One-Out từng điều kiện trong S8 (Vượt Cản & Retest 2A-2)"
    }
    fn rule_components(&self) -> &[&'static str] {
        &[
            "R1_SMA50_TREND_FILTER",
            "R2_SMART_MONEY_CYCLE_NODE_0_3",
            "R3_BREAKOUT_2_3_ARM",
            "R4_RETEST_2A2_DRYUP_ARM",
            "R5_ABSORPTION_SPRING_RVOL_CONFIRM",
        ]
    }
    fn evaluate_series(
        &self,
        _symbol: &str,
        _timeframe: Timeframe,
        candles: &[Candle],
        _shared_catalog: Option<&PrecomputedCatalogMatrix>,
        mask: u64,
        _dials: &[f64],
    ) -> SandboxSignalSeries {
        let n = candles.len();
        if n == 0 {
            return SandboxSignalSeries::default();
        }
        let ind = get_cached_indicators(candles);
        let mut bars = Vec::with_capacity(n);

        for t in 0..n {
            if t < 50 {
                bars.push(SandboxBarSignal::default());
                continue;
            }
            let c = &candles[t];
            let prev_c = candles[t - 1].close;
            let vpa = ind.qmv_vpa[t];
            let prev_vpa = ind.qmv_vpa[t - 1];
            let zone = ind.qmv_zones[t];
            let cy = ind.qmv_cycle[t];
            let rvol5 = vpa.rvol_sma5.unwrap_or(0.0);

            let m50_ok = (mask & 1) == 0 || ind.sma50[t].is_none_or(|m| c.close >= m * 0.99);
            let cycle_ok = (mask & 2) == 0
                || matches!(
                    cy.node,
                    QmvCycleNode::Node0Accumulation
                        | QmvCycleNode::Node1BreakoutStageD
                        | QmvCycleNode::Node2Reaccum
                        | QmvCycleNode::Node3MarkupAcceleration
                );
            let rvol_abs_ok = (mask & 16) == 0
                || vpa.vpa_state == QmvVpaRegimeState::HealthyAbsorption
                || vpa.spring
                || vpa.kill_red
                || rvol5 >= 1.10;

            let arm_bo = (mask & 4) != 0
                && m50_ok
                && zone.breakout_body_2_3
                && ((mask & 16) == 0 || rvol5 >= 1.15)
                && c.close > c.open;
            let arm_retest = (mask & 8) != 0
                && m50_ok
                && cycle_ok
                && (prev_vpa.vpa_state == QmvVpaRegimeState::TietCung2A2
                    || vpa.vpa_state == QmvVpaRegimeState::TietCung2A2
                    || zone.support_touches >= 2)
                && rvol_abs_ok
                && c.close > prev_c
                && c.close > c.open;

            let base_fallback = (mask & 0b1100) == 0
                && m50_ok
                && cycle_ok
                && rvol_abs_ok
                && c.close > prev_c
                && c.close > c.open;

            bars.push(SandboxBarSignal {
                long_entry: arm_bo || arm_retest || base_fallback,
                short_entry: false,
                long_exit: false,
                short_exit: false,
                size_multiplier: 1.0,
                tp_scale_multiplier: 1.0,
                diagnostic_score: rvol5,
                ..SandboxBarSignal::default()
            });
        }
        SandboxSignalSeries { bars }
    }
}

/// `S9 · Medio Keylevel CHoCH` component-by-component LOO decomposition.
pub struct AblateS9MedioChochPlugin;

impl SandboxHypothesis for AblateS9MedioChochPlugin {
    fn plugin_id(&self) -> &'static str {
        "ablate_s9_medio_choch"
    }
    fn description_vi(&self) -> &'static str {
        "Bóc tách Leave-One-Out từng điều kiện trong S9 (Medio Keylevel + CHoCH + Fibo Kim Cương)"
    }
    fn rule_components(&self) -> &[&'static str] {
        &[
            "R1_SMA50_TREND_FILTER",
            "R2_MEDIO_UPTREND_STRUCTURE",
            "R3_CHOCH_PULLBACK_END_TRIGGER",
            "R4_GOLDEN_FIBO_CONFLUENCE_TRIGGER",
        ]
    }
    fn evaluate_series(
        &self,
        _symbol: &str,
        _timeframe: Timeframe,
        candles: &[Candle],
        shared_catalog: Option<&PrecomputedCatalogMatrix>,
        mask: u64,
        _dials: &[f64],
    ) -> SandboxSignalSeries {
        let n = candles.len();
        if n == 0 {
            return SandboxSignalSeries::default();
        }
        let owned_cat;
        let cat = match shared_catalog {
            Some(c) if c.bar_count == n => c,
            _ => {
                owned_cat = PrecomputedCatalogMatrix::compute(candles);
                &owned_cat
            }
        };
        let ind = get_cached_indicators(candles);
        let idx_choch = catalog_entry_index("pa.medio_pullback_end_choch");
        let idx_fibo = catalog_entry_index("pa.medio_golden_fibo_confluence");

        let mut bars = Vec::with_capacity(n);
        for t in 0..n {
            if t < 50 {
                bars.push(SandboxBarSignal::default());
                continue;
            }
            let c = &candles[t];
            let prev_c = candles[t - 1].close;
            let mp = ind.pa_medio[t];

            let r1_ok = (mask & 1) == 0 || ind.sma50[t].is_none_or(|m| c.close >= m * 0.985);
            let r2_ok = (mask & 2) == 0 || mp.trend == MedioTrendState::Uptrend;
            let choch = (mask & 4) != 0 && cat_bool(cat, idx_choch, t);
            let fibo = (mask & 8) != 0
                && cat_bool(cat, idx_fibo, t)
                && c.close > prev_c
                && c.close > c.open;
            let trig_ok = if (mask & 0b1100) != 0 {
                choch || fibo
            } else {
                c.close > prev_c && c.close > c.open
            };

            bars.push(SandboxBarSignal {
                long_entry: r1_ok && r2_ok && trig_ok,
                short_entry: false,
                long_exit: false,
                short_exit: false,
                size_multiplier: 1.0,
                tp_scale_multiplier: 1.0,
                diagnostic_score: if choch { 2.0 } else { 1.0 },
                ..SandboxBarSignal::default()
            });
        }
        SandboxSignalSeries { bars }
    }
}

/// `S10 · Tam Hợp Chủ Lực (QMV Blackbox × Medio Keylevel × Nukida 123BO)` component-by-component LOO decomposition.
pub struct AblateS10TamHopPlugin;

impl SandboxHypothesis for AblateS10TamHopPlugin {
    fn plugin_id(&self) -> &'static str {
        "ablate_s10_tam_hop"
    }
    fn description_vi(&self) -> &'static str {
        "Bóc tách Leave-One-Out từng điều kiện trong S10 Tam Hợp (SMA50 + Medio Keylevel + QMV Blackbox + Nukida 123BO + CHoCH + RVOL)"
    }
    fn rule_components(&self) -> &[&'static str] {
        &[
            "R1_SMA50_TREND_FILTER",
            "R2_MEDIO_UPTREND_NO_MANS_LAND_GATE",
            "R3_QMV_BLACKBOX_3STAR_FLOW_GATE",
            "R4_NUKIDA_123BO_TRIGGER",
            "R5_MEDIO_CHOCH_OR_4STAR_VPA_ALT_TRIGGER",
            "R6_RVOL_SMA5_090_CONFIRM",
        ]
    }
    fn evaluate_series(
        &self,
        _symbol: &str,
        _timeframe: Timeframe,
        candles: &[Candle],
        shared_catalog: Option<&PrecomputedCatalogMatrix>,
        mask: u64,
        _dials: &[f64],
    ) -> SandboxSignalSeries {
        let n = candles.len();
        if n == 0 {
            return SandboxSignalSeries::default();
        }
        let owned_cat;
        let cat = match shared_catalog {
            Some(c) if c.bar_count == n => c,
            _ => {
                owned_cat = PrecomputedCatalogMatrix::compute(candles);
                &owned_cat
            }
        };
        let ind = get_cached_indicators(candles);
        let idx_star4 = catalog_entry_index("qmv.v2.blackbox_star_4plus");
        let idx_vpa_bull = catalog_entry_index("qmv.v2.vpa_effort_result_bull");
        let idx_123bo = catalog_entry_index("pa.nukida_123bo_bull_trigger");
        let idx_choch = catalog_entry_index("pa.medio_pullback_end_choch");

        let mut bars = Vec::with_capacity(n);
        for t in 0..n {
            if t < 50 {
                bars.push(SandboxBarSignal::default());
                continue;
            }
            let c = &candles[t];
            let prev_c = candles[t - 1].close;
            let mp = ind.pa_medio[t];
            let np = ind.pa_nukida[t];
            let vpa = ind.qmv_vpa[t];
            let zone = ind.qmv_zones[t];
            let bb = &ind.qmv_bb2.bars[t];
            let rvol5 = vpa.rvol_sma5.unwrap_or(0.0);

            let r1_m50 = (mask & 1) == 0 || ind.sma50[t].is_none_or(|m| c.close >= m * 0.99);
            let r2_medio =
                (mask & 2) == 0 || (mp.trend == MedioTrendState::Uptrend && !mp.in_no_mans_land);
            let r3_qmv = (mask & 4) == 0
                || (bb.stars >= 3
                    && (bb.tmc >= bb.tma20 || bb.star_momentum != QmvStarMomentum::KemHon))
                || cat_recent(cat, idx_star4, t, 3)
                || cat_recent(cat, idx_vpa_bull, t, 2);

            let trig_123 = (mask & 8) != 0
                && (cat_bool(cat, idx_123bo, t)
                    || (np.counter_trend_finger_allowed
                        && np
                            .active_123bo
                            .is_some_and(|p| p.direction == NukidaDirection::Long)));
            let trig_alt = (mask & 16) != 0
                && (cat_bool(cat, idx_choch, t)
                    || (bb.stars >= 4 && (zone.breakout_body_2_3 || vpa.spring || vpa.kill_red)));
            let trigger_ok = if (mask & 0b11000) != 0 {
                trig_123 || trig_alt
            } else {
                c.close > prev_c && c.close > c.open
            };

            let r6_rvol = (mask & 32) == 0 || rvol5 >= 0.90;

            bars.push(SandboxBarSignal {
                long_entry: r1_m50 && r2_medio && r3_qmv && trigger_ok && r6_rvol,
                short_entry: false,
                long_exit: false,
                short_exit: false,
                size_multiplier: 1.0,
                tp_scale_multiplier: 1.0,
                diagnostic_score: f64::from(bb.stars) + rvol5,
                ..SandboxBarSignal::default()
            });
        }
        SandboxSignalSeries { bars }
    }
}
