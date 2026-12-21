//! `Sumi v4` Minimalist Trading Architecture — 3 Orthogonal Equity Pillars & Multi-Pillar Portfolios.
//!
//! Precomputes and caches `CausalRollingVp60` (`[t-60..t-1]`, 32 bins, 70% Value Area),
//! `CausalStockDna` ($O(N)$, `k + 3 <= t`), and `Sumi Native BB v4.1` (`1D splits + 1D unadjusted`)
//! keyed by causal input slice `SHA-256` (`100%` `30-Cut Bit-Exact` prefix-invariant, `0` static 2026 leaks).

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, OnceLock, RwLock};

use sha2::{Digest, Sha256};
use sumi_core::data::Timeframe;
use sumi_core::fox_dna::{CausalStockDnaBarPoint, compute_causal_stock_dna_series};
use sumi_core::indicators::{
    BollingerOutput, CandleGeometry, CausalRollingVp60Point, IchimokuConfig, IchimokuOutput,
    MacdOutput, MedioStructureBarPoint, NATIVE_BB_V41_ALPHA_DEMAND, NativeBbV41Series,
    QmvCycleBarPoint, QmvCycleNode, QmvMarketMode, QmvRegimeDivBarPoint, QmvVpaBarPoint,
    QmvVpaRegimeState, QmvZoneBarPoint, compute_atr, compute_bollinger_slices,
    compute_causal_rolling_vp60_series, compute_ema_slices, compute_ichimoku, compute_macd_slices,
    compute_pa_medio_structure, compute_qmv_merged_vpa, compute_qmv_regime_ribbon_div,
    compute_qmv_smart_money_cycle, compute_qmv_zone_3touch, compute_rsi_slices, compute_sma_slices,
    compute_sumi_native_bb_v41_with_benchmark, donchian_midpoint_series,
};
use sumi_core::model::Candle;
use sumi_core::scanner::PrecomputedCatalogMatrix;

use super::{SandboxBarSignal, SandboxHypothesis, SandboxSignalSeries, SandboxSleeveBarMeta};

pub(super) struct CachedV4SymbolContext {
    pub(super) sma20: Vec<Option<f64>>,
    pub(super) sma50: Vec<Option<f64>>,
    pub(super) ema50: Vec<Option<f64>>,
    pub(super) atr14: Vec<Option<f64>>,
    pub(super) rvol_sma5: Vec<f64>,
    pub(super) rsi7: Vec<Option<f64>>,
    pub(super) rsi10: Vec<Option<f64>>,
    pub(super) macd: MacdOutput,
    pub(super) bb20_2: BollingerOutput,
    pub(super) ichi_6_18_36: IchimokuOutput,
    pub(super) ichi_raw_sb_36: Vec<Option<f64>>,
    pub(super) ichi_10_30_60: IchimokuOutput,
    pub(super) ichi_raw_sb_60: Vec<Option<f64>>,
    pub(super) pa_medio: Vec<MedioStructureBarPoint>,
    pub(super) qmv_zones: Vec<QmvZoneBarPoint>,
    pub(super) qmv_vpa: Vec<QmvVpaBarPoint>,
    pub(super) qmv_cycle: Vec<QmvCycleBarPoint>,
    pub(super) qmv_regime_div: Vec<QmvRegimeDivBarPoint>,
    pub(super) rolling_vp60: Vec<CausalRollingVp60Point>,
    pub(super) native_bb: NativeBbV41Series,
    pub(super) stock_dna: Vec<CausalStockDnaBarPoint>,
    pub(super) vni_sideways_days: Arc<BTreeSet<i64>>,
    pub(super) vni_above_sma50_days: Arc<BTreeSet<i64>>,
    pub(super) vni_bear_breakdown_days: Arc<BTreeSet<i64>>,
}

#[inline]
fn hash_candles_into(hasher: &mut Sha256, tag: &[u8], slice: &[Candle]) {
    hasher.update(tag);
    hasher.update((slice.len() as u64).to_le_bytes());
    for c in slice {
        hasher.update(c.timestamp.to_le_bytes());
        hasher.update(c.open.to_bits().to_le_bytes());
        hasher.update(c.high.to_bits().to_le_bytes());
        hasher.update(c.low.to_bits().to_le_bytes());
        hasher.update(c.close.to_bits().to_le_bytes());
        hasher.update(c.volume.to_bits().to_le_bytes());
    }
}

type VniRegimeCacheVal = (Arc<BTreeSet<i64>>, Arc<BTreeSet<i64>>, Arc<BTreeSet<i64>>);
type VniSidewaysCacheMap = HashMap<[u8; 32], VniRegimeCacheVal>;

fn get_cached_vni_regime_days(vnindex_candles: Option<&[Candle]>) -> VniRegimeCacheVal {
    static VNI_CACHE: OnceLock<RwLock<VniSidewaysCacheMap>> = OnceLock::new();
    let Some(vni) = vnindex_candles.filter(|v| !v.is_empty()) else {
        return (
            Arc::new(BTreeSet::new()),
            Arc::new(BTreeSet::new()),
            Arc::new(BTreeSet::new()),
        );
    };
    let lock = VNI_CACHE.get_or_init(|| RwLock::new(HashMap::new()));
    let mut hasher = Sha256::new();
    hash_candles_into(&mut hasher, b"VNI_REGIME_V411_B", vni);
    let key: [u8; 32] = hasher.finalize().into();

    if let Ok(g) = lock.read()
        && let Some(hit) = g.get(&key)
    {
        return (Arc::clone(&hit.0), Arc::clone(&hit.1), Arc::clone(&hit.2));
    }

    let reg = compute_qmv_regime_ribbon_div(vni);
    let vni_closes: Vec<f64> = vni.iter().map(|c| c.close).collect();
    let vni_sma50 = compute_sma_slices(&vni_closes, 50);
    let mut sideways_set = BTreeSet::new();
    let mut above_sma50_set = BTreeSet::new();
    let mut bear_breakdown_set = BTreeSet::new();
    for (idx, (c, r)) in vni.iter().zip(reg.iter()).enumerate() {
        let day = c.timestamp.div_euclid(86_400);
        if r.mode == QmvMarketMode::SidewaysBox {
            sideways_set.insert(day);
        }
        if vni_sma50[idx].is_none_or(|m50| c.close >= m50) {
            above_sma50_set.insert(day);
        }
        if let Some(m50) = vni_sma50[idx] {
            let prev_below =
                idx > 0 && vni_sma50[idx - 1].is_some_and(|m50_p| vni[idx - 1].close < m50_p);
            if (c.close < m50 && prev_below) || (c.close < m50 * 0.985 && c.close < c.open) {
                bear_breakdown_set.insert(day);
            }
        }
    }
    let val = (
        Arc::new(sideways_set),
        Arc::new(above_sma50_set),
        Arc::new(bear_breakdown_set),
    );
    if let Ok(mut g) = lock.write() {
        if g.len() > 256 {
            g.clear();
        }
        g.insert(
            key,
            (Arc::clone(&val.0), Arc::clone(&val.1), Arc::clone(&val.2)),
        );
    }
    val
}

pub(super) fn get_cached_v4_context(
    symbol: &str,
    candles: &[Candle],
    raw_unadjusted_candles: Option<&[Candle]>,
    vnindex_candles: Option<&[Candle]>,
) -> Arc<CachedV4SymbolContext> {
    static CTX_CACHE: OnceLock<RwLock<HashMap<[u8; 32], Arc<CachedV4SymbolContext>>>> =
        OnceLock::new();
    let lock = CTX_CACHE.get_or_init(|| RwLock::new(HashMap::new()));

    let last_day = candles
        .last()
        .map_or(i64::MIN, |c| c.timestamp.div_euclid(86_400));
    let unadj_causal = raw_unadjusted_candles.map(|u| {
        let end = u.partition_point(|c| c.timestamp.div_euclid(86_400) <= last_day);
        &u[..end]
    });
    let vni_causal = vnindex_candles.map(|v| {
        let end = v.partition_point(|c| c.timestamp.div_euclid(86_400) <= last_day);
        &v[..end]
    });

    let mut hasher = Sha256::new();
    hasher.update(symbol.as_bytes());
    hash_candles_into(&mut hasher, b"ADJ", candles);
    if let Some(u) = unadj_causal {
        hash_candles_into(&mut hasher, b"UNADJ", u);
    }
    if let Some(v) = vni_causal {
        hash_candles_into(&mut hasher, b"VNI", v);
    }
    let key: [u8; 32] = hasher.finalize().into();

    if let Ok(g) = lock.read()
        && let Some(hit) = g.get(&key)
    {
        return Arc::clone(hit);
    }

    let n = candles.len();
    let closes: Vec<f64> = candles.iter().map(|c| c.close).collect();
    let mut rvol_sma5 = vec![1.0_f64; n];
    for t in 0..n {
        if t >= 4 {
            let sum5: f64 = candles[t - 4..=t]
                .iter()
                .map(|b| {
                    if b.volume.is_finite() {
                        b.volume.max(0.0)
                    } else {
                        0.0
                    }
                })
                .sum();
            if sum5 > 1.0e-9 {
                let v = if candles[t].volume.is_finite() {
                    candles[t].volume.max(0.0)
                } else {
                    0.0
                };
                rvol_sma5[t] = v / (sum5 / 5.0);
            }
        }
    }

    let (vni_sideways_days, vni_above_sma50_days, vni_bear_breakdown_days) =
        get_cached_vni_regime_days(vni_causal);
    let built = Arc::new(CachedV4SymbolContext {
        sma20: compute_sma_slices(&closes, 20),
        sma50: compute_sma_slices(&closes, 50),
        ema50: compute_ema_slices(&closes, 50),
        atr14: compute_atr(candles, 14),
        rvol_sma5,
        rsi7: compute_rsi_slices(&closes, 7),
        rsi10: compute_rsi_slices(&closes, 10),
        macd: compute_macd_slices(&closes, 12, 26, 9),
        bb20_2: compute_bollinger_slices(&closes, 20, 2.0),
        ichi_6_18_36: compute_ichimoku(
            candles,
            IchimokuConfig {
                tenkan_period: 6,
                kijun_period: 18,
                senkou_b_period: 36,
                displacement: 18,
                show_chikou: false,
            },
        ),
        ichi_raw_sb_36: donchian_midpoint_series(candles, 36),
        ichi_10_30_60: compute_ichimoku(
            candles,
            IchimokuConfig {
                tenkan_period: 10,
                kijun_period: 30,
                senkou_b_period: 60,
                displacement: 30,
                show_chikou: false,
            },
        ),
        ichi_raw_sb_60: donchian_midpoint_series(candles, 60),
        pa_medio: compute_pa_medio_structure(candles),
        qmv_zones: compute_qmv_zone_3touch(candles),
        qmv_vpa: compute_qmv_merged_vpa(candles, 0.07),
        qmv_cycle: compute_qmv_smart_money_cycle(candles),
        qmv_regime_div: compute_qmv_regime_ribbon_div(candles),
        rolling_vp60: compute_causal_rolling_vp60_series(candles),
        native_bb: compute_sumi_native_bb_v41_with_benchmark(
            candles,
            unadj_causal,
            vni_causal,
            NATIVE_BB_V41_ALPHA_DEMAND,
        ),
        stock_dna: compute_causal_stock_dna_series(Some(symbol), candles, vni_causal),
        vni_sideways_days,
        vni_above_sma50_days,
        vni_bear_breakdown_days,
    });

    if let Ok(mut g) = lock.write() {
        if g.len() > 1_024 {
            g.clear();
        }
        g.insert(key, Arc::clone(&built));
    }
    built
}

#[inline]
fn is_tier1_bull_cycle_node(node: QmvCycleNode) -> bool {
    matches!(
        node,
        QmvCycleNode::Node0Accumulation
            | QmvCycleNode::Node1BreakoutStageD
            | QmvCycleNode::Node2Reaccum
            | QmvCycleNode::Node3MarkupAcceleration
    )
}

/// Shared causal Tier-2 Top-Warning Exit (`ChristmasTreeClimax`, extended `>= +20%` `StallingHighVol / KillGreen`,
/// or 3-bar causal `>= 2/3` Regular Bearish Divergence paired with `Native BB em_05 < 0`).
#[inline]
fn causal_top_warning_exit(
    ctx: &CachedV4SymbolContext,
    candles: &[Candle],
    t: usize,
    m50: f64,
    use_bb: bool,
) -> bool {
    let c = &candles[t];
    let day = c.timestamp.div_euclid(86_400);
    let vni_bear_defense = ctx.vni_bear_breakdown_days.contains(&day) && c.close < c.open;
    let vpa = ctx.qmv_vpa[t];
    let xmas_climax = vpa.vpa_state == QmvVpaRegimeState::ChristmasTreeClimax;
    let extended_stalling = c.close >= m50 * 1.20
        && (vpa.vpa_state == QmvVpaRegimeState::StallingHighVol || vpa.kill_green)
        && c.close < c.open;
    let recent_2of3_bear_div =
        (t.saturating_sub(2)..=t).any(|k| ctx.qmv_regime_div[k].majority_2of3_regular_bear_div);
    let consensus_div_outflow = use_bb && recent_2of3_bear_div && ctx.native_bb.bars[t].em_05 < 0.0;
    xmas_climax || extended_stalling || consensus_div_outflow || vni_bear_defense
}

// ============================================================================
// PILLAR #1: `cand_v4_1_pa_flipzone_vp`
// (`PA Flip-Zone <= 2 touches × Causal Rolling VP 60d × VPA Dry-Up 2A-2 / Breakout 2/3 LVN`)
// ============================================================================

#[allow(clippy::too_many_arguments)]
pub(super) fn eval_cand_v4_1_bar(
    ctx: &CachedV4SymbolContext,
    candles: &[Candle],
    t: usize,
    use_bb_tier1: bool,
    use_exhaustion_rr_veto: bool,
    use_dna_sideways_lock: bool,
    dry_rvol_max: f64,
    bo_rvol_min: f64,
) -> SandboxBarSignal {
    if t < 55 {
        return SandboxBarSignal::default();
    }
    let c = &candles[t];
    let prev = &candles[t - 1];
    let dna = ctx.stock_dna[t];
    if dna.is_bo_cung {
        return SandboxBarSignal::default();
    }

    let Some(m50) = ctx.sma50[t] else {
        return SandboxBarSignal::default();
    };
    let m50_ok = c.close >= m50 * 0.995;
    let cy = ctx.qmv_cycle[t];
    let cycle_ok = is_tier1_bull_cycle_node(cy.node);

    let bb = &ctx.native_bb.bars[t];
    let vpa = ctx.qmv_vpa[t];
    let prev_vpa = ctx.qmv_vpa[t - 1];
    let zone = ctx.qmv_zones[t];
    let mp = &ctx.pa_medio[t];
    let vp = ctx.rolling_vp60[t];
    let atr = ctx.atr14[t]
        .unwrap_or_else(|| (c.high - c.low).max(c.close * 0.015))
        .max(1.0e-9);
    let rvol5 = ctx.rvol_sma5[t];
    let rvol5_prev = ctx.rvol_sma5[t - 1];

    let bb_tier1_ok = if use_bb_tier1 {
        bb.passes_tier1_flow_gate()
    } else {
        true
    };

    // Leg A (`M3` — QMV HP4-4 Điểm mua 3 / Webapp Signal 3): Medio 2-Bar Confirmed Flip-Zone <= 2 touches × Rolling VP(60d, 32 bins) VA Shelf (<= 2 prior 20d touches) × VPA Dry-Up
    let medio_flip_touch = (1..=2).contains(&mp.keylevel_touches)
        && mp
            .flip_zone_level
            .is_some_and(|fz| c.low <= fz + 0.40 * atr && c.close >= fz * 0.995);
    let vp_shelf_support = !vp.valid
        || (vp.prior_vah_poc_touches_20d <= 2
            && c.close >= vp.val_price * 0.985
            && c.low <= vp.vah_price.max(vp.poc_price) + 0.70 * atr);

    let dry_supply = prev_vpa.vpa_state == QmvVpaRegimeState::TietCung2A2
        || vpa.vpa_state == QmvVpaRegimeState::TietCung2A2
        || bb.supply_dryup_bull
        || rvol5_prev <= dry_rvol_max;
    let geom = CandleGeometry::from_candle(c);
    let demand_return = vpa.vpa_state == QmvVpaRegimeState::HealthyAbsorption
        || vpa.spring
        || vpa.kill_red
        || (geom.close_location >= 0.65 && rvol5 >= 1.05);

    let leg_a_retest = m50_ok
        && cycle_ok
        && medio_flip_touch
        && vp_shelf_support
        && dry_supply
        && demand_return
        && c.close > c.open
        && c.close > prev.close;

    // Leg B: Structural Breakout >= 2/3 body (`RVOL_SMA5 >= bo_rvol_min`) opening into Rolling VP LVN / Open Air
    let raw_bo_2_3 = zone.breakout_body_2_3;
    let day = c.timestamp.div_euclid(86_400);
    let vni_above_sma50 =
        ctx.vni_above_sma50_days.is_empty() || ctx.vni_above_sma50_days.contains(&day);
    let dna_trap_blocked = use_dna_sideways_lock
        && ((dna.breakout_sample_count >= 5 && dna.bull_trap_t3_rate_pct >= 62.0)
            || dna.upside_beta < 0.45);
    let leg_b_breakout = m50_ok
        && cycle_ok
        && !dna_trap_blocked
        && raw_bo_2_3
        && rvol5 >= bo_rvol_min
        && vp.in_lvn_or_open_air
        && c.close > c.open;

    // 3-Day Exhausted Run Veto (`>= 2.0 * ATR14` into overhead HVN) & Causal R:R >= 1.2 against overhead HVN > Close * 1.015
    // (enforced uniformly on BOTH Leg A and Leg B whenever an overhead 60d HVN exists; exempted only in true open air `next_hvn_above == None`)
    let mut veto_3day_or_rr = false;
    if use_exhaustion_rr_veto && t >= 3 {
        let three_up = c.close > prev.close
            && prev.close > candles[t - 2].close
            && candles[t - 2].close > candles[t - 3].close;
        let run_span = c.high - candles[t - 3].close.min(candles[t - 2].low);
        let near_hvn = vp
            .next_hvn_above
            .is_some_and(|hvn| hvn <= c.close + 0.85 * atr);
        if three_up && run_span >= 2.0 * atr && near_hvn && !raw_bo_2_3 {
            veto_3day_or_rr = true;
        }
        if let Some(hvn) = vp.next_hvn_above {
            let stop_anchor = mp
                .flip_zone_level
                .or(zone.support_zone_mid)
                .unwrap_or(c.low)
                - 0.5 * atr;
            let risk = (c.close - stop_anchor).max(0.8 * atr);
            let reward = (hvn - c.close).max(0.0);
            if reward / risk < 1.2 {
                veto_3day_or_rr = true;
            }
        }
    }

    let long_entry =
        vni_above_sma50 && bb_tier1_ok && !veto_3day_or_rr && (leg_a_retest || leg_b_breakout);

    // Structural & Top-Warning Exits (let Hybrid 2/3 Wave + 50% Core SMA50 ride big waves!)
    let box67_breakdown = matches!(
        cy.node,
        QmvCycleNode::Node6Breakdown | QmvCycleNode::Node7Redistrib
    );
    let top_warn = causal_top_warning_exit(ctx, candles, t, m50, use_bb_tier1);
    let m50_prev = ctx.sma50[t - 1].unwrap_or(m50);
    let m50_broken =
        (c.close < m50 && prev.close < m50_prev) || (c.close < m50 * 0.975 && c.close < c.open);
    let long_exit = box67_breakdown || top_warn || m50_broken;

    let prio = if use_bb_tier1 {
        bb.tie_breaker_priority_score
    } else {
        50.0
    };

    SandboxBarSignal {
        long_entry,
        short_entry: false,
        long_exit,
        short_exit: false,
        size_multiplier: 1.0,
        tp_scale_multiplier: 0.0,
        diagnostic_score: prio.clamp(0.0, 100.0),
        ..SandboxBarSignal::default()
    }
}

/// Phase 2 Single-Bit Filter Acceptance Plugin (`role = "rule_or_kt01_filter"`):
/// `mask = 0` runs `PA Flip-Zone × VP60 × VPA` (`R2` & `R3` fixed ON, without `Native BB v4.1`);
/// `mask = 1` activates `Sumi Native BB v4.1` Tier-1 `AND` Gate + Unified `tie_breaker_priority_score`.
pub struct NativeBbV41Tier1FilterPlugin;

impl SandboxHypothesis for NativeBbV41Tier1FilterPlugin {
    fn plugin_id(&self) -> &'static str {
        "native_bb_v41_tier1_filter"
    }
    fn description_vi(&self) -> &'static str {
        "Nghiệm thu Pha 2 (1-bit Rule Filter): Đóng góp biên độc lập của Sumi Native BB v4.1 (Cổng Tầng 1 AND + Tie-Breaker + RS20)"
    }
    fn rule_components(&self) -> &[&'static str] {
        &["R1_NATIVE_BB_V41_TIER1_AND_TIE_BREAKER"]
    }
    fn dial_names(&self) -> &[&'static str] {
        &["dry_rvol_max", "bo_rvol_min"]
    }
    fn evaluate_series(
        &self,
        symbol: &str,
        timeframe: Timeframe,
        candles: &[Candle],
        shared_catalog: Option<&PrecomputedCatalogMatrix>,
        active_rule_mask: u64,
        dials: &[f64],
    ) -> SandboxSignalSeries {
        self.evaluate_series_with_unadjusted(
            symbol,
            timeframe,
            candles,
            None,
            None,
            shared_catalog,
            active_rule_mask,
            dials,
        )
    }
    fn evaluate_series_with_unadjusted(
        &self,
        symbol: &str,
        _timeframe: Timeframe,
        candles: &[Candle],
        raw_unadjusted_candles: Option<&[Candle]>,
        vnindex_candles: Option<&[Candle]>,
        _shared_catalog: Option<&PrecomputedCatalogMatrix>,
        active_rule_mask: u64,
        dials: &[f64],
    ) -> SandboxSignalSeries {
        let n = candles.len();
        if n == 0 {
            return SandboxSignalSeries::default();
        }
        let dry_rvol_max = dials.first().copied().unwrap_or(0.75).clamp(0.50, 1.00);
        let bo_rvol_min = dials.get(1).copied().unwrap_or(1.25).clamp(1.05, 1.80);
        let use_bb = (active_rule_mask & 0b01) != 0;
        let ctx = get_cached_v4_context(symbol, candles, raw_unadjusted_candles, vnindex_candles);
        let mut bars = Vec::with_capacity(n);
        for t in 0..n {
            bars.push(eval_cand_v4_1_bar(
                &ctx,
                candles,
                t,
                use_bb,
                true,
                false,
                dry_rvol_max,
                bo_rvol_min,
            ));
        }
        SandboxSignalSeries { bars }
    }
}

pub struct CandV41PaFlipzoneVpPlugin;

impl SandboxHypothesis for CandV41PaFlipzoneVpPlugin {
    fn plugin_id(&self) -> &'static str {
        "cand_v4_1_pa_flipzone_vp"
    }
    fn description_vi(&self) -> &'static str {
        "Sumi v4 Mũi #1: PA Flip-Zone <=2 chạm × Causal Rolling Volume Profile (60d, 32 bins) × VPA Tiết cung 2A-2 / Breakout 2/3 LVN"
    }
    fn rule_components(&self) -> &[&'static str] {
        &[
            "R1_NATIVE_BB_TIER1_GATE",
            "R2_3DAY_EXHAUSTION_AND_RR12_VETO",
            "R3_CAUSAL_DNA_AND_SIDEWAYS_BREAKOUT_LOCK",
        ]
    }
    fn dial_names(&self) -> &[&'static str] {
        &["dry_rvol_max", "bo_rvol_min"]
    }
    fn evaluate_series(
        &self,
        symbol: &str,
        timeframe: Timeframe,
        candles: &[Candle],
        shared_catalog: Option<&PrecomputedCatalogMatrix>,
        active_rule_mask: u64,
        dials: &[f64],
    ) -> SandboxSignalSeries {
        self.evaluate_series_with_unadjusted(
            symbol,
            timeframe,
            candles,
            None,
            None,
            shared_catalog,
            active_rule_mask,
            dials,
        )
    }
    fn evaluate_series_with_unadjusted(
        &self,
        symbol: &str,
        _timeframe: Timeframe,
        candles: &[Candle],
        raw_unadjusted_candles: Option<&[Candle]>,
        vnindex_candles: Option<&[Candle]>,
        _shared_catalog: Option<&PrecomputedCatalogMatrix>,
        active_rule_mask: u64,
        dials: &[f64],
    ) -> SandboxSignalSeries {
        let n = candles.len();
        if n == 0 {
            return SandboxSignalSeries::default();
        }
        let dry_rvol_max = dials.first().copied().unwrap_or(0.75).clamp(0.50, 1.00);
        let bo_rvol_min = dials.get(1).copied().unwrap_or(1.25).clamp(1.05, 1.80);
        let use_bb = (active_rule_mask & 0b001) != 0;
        let use_exhaustion_rr = (active_rule_mask & 0b010) != 0;
        let use_dna_sideways = (active_rule_mask & 0b100) != 0;

        let ctx = get_cached_v4_context(symbol, candles, raw_unadjusted_candles, vnindex_candles);
        let mut bars = Vec::with_capacity(n);
        for t in 0..n {
            bars.push(eval_cand_v4_1_bar(
                &ctx,
                candles,
                t,
                use_bb,
                use_exhaustion_rr,
                use_dna_sideways,
                dry_rvol_max,
                bo_rvol_min,
            ));
        }
        SandboxSignalSeries { bars }
    }
}

// ============================================================================
// PILLAR #2: `cand_v4_2_pure_ichimoku`
// (`Pure Ichimoku Equilibrium: 6-18-36 Bear-Trap Kijun18 + Kumo vs 10-30-60 Weekly`)
// ============================================================================

#[allow(clippy::too_many_arguments)]
fn eval_cand_v4_2_bar(
    ctx: &CachedV4SymbolContext,
    candles: &[Candle],
    t: usize,
    use_kumo_chikou_guard: bool,
    use_bb_tie_breaker: bool,
    ichi_mode: i32,
    kumo_rvol_min: f64,
) -> (SandboxBarSignal, SandboxSleeveBarMeta) {
    let (ichi, raw_sb_arr, shift) = if ichi_mode >= 1 {
        (&ctx.ichi_10_30_60, &ctx.ichi_raw_sb_60, 30_usize)
    } else {
        (&ctx.ichi_6_18_36, &ctx.ichi_raw_sb_36, 18_usize)
    };
    let warmup = (shift * 2).max(60);
    if t < warmup {
        return (SandboxBarSignal::default(), SandboxSleeveBarMeta::default());
    }
    let c = &candles[t];
    let prev = &candles[t - 1];
    let dna = ctx.stock_dna[t];
    if dna.is_bo_cung {
        return (SandboxBarSignal::default(), SandboxSleeveBarMeta::default());
    }
    let Some(m50) = ctx.sma50[t] else {
        return (SandboxBarSignal::default(), SandboxSleeveBarMeta::default());
    };
    if c.close < m50 * 0.995 {
        return (SandboxBarSignal::default(), SandboxSleeveBarMeta::default());
    }

    let (Some(tk), Some(kj), Some(sa), Some(sb), Some(sa_p), Some(sb_p)) = (
        ichi.tenkan[t],
        ichi.kijun[t],
        ichi.senkou_a[t],
        ichi.senkou_b[t],
        ichi.senkou_a[t - 1],
        ichi.senkou_b[t - 1],
    ) else {
        return (SandboxBarSignal::default(), SandboxSleeveBarMeta::default());
    };
    // Weekly `10-30-60` structural equilibrium anchor so fast `6-18-36` tactical triggers never buy
    // sub-weekly bear-market clouds and always ride the 30-bar structural Kijun trend.
    let (Some(kj30), Some(sa60), Some(sb60)) = (
        ctx.ichi_10_30_60.kijun[t],
        ctx.ichi_10_30_60.senkou_a[t],
        ctx.ichi_10_30_60.senkou_b[t],
    ) else {
        return (SandboxBarSignal::default(), SandboxSleeveBarMeta::default());
    };
    let kj30_p = ctx.ichi_10_30_60.kijun[t - 1].unwrap_or(kj30);
    let weekly_cloud_top = sa60.max(sb60);
    let weekly_cloud_bot = sa60.min(sb60);
    let tk_p = ichi.tenkan[t - 1].unwrap_or(tk);
    let kj_p = ichi.kijun[t - 1].unwrap_or(kj);
    let cloud_top = sa.max(sb);
    let cloud_bot = sa.min(sb);
    let cloud_top_p = sa_p.max(sb_p);
    let rvol5 = ctx.rvol_sma5[t];
    let rvol5_prev = ctx.rvol_sma5[t - 1];
    let m50_rising = t >= 5 && ctx.sma50[t - 5].is_some_and(|m_old| m50 >= m_old);
    let geom = CandleGeometry::from_candle(c);
    let bb = &ctx.native_bb.bars[t];
    let vpa = ctx.qmv_vpa[t];
    let prev_vpa = ctx.qmv_vpa[t - 1];
    let vp = ctx.rolling_vp60[t];

    let atr = ctx.atr14[t]
        .unwrap_or_else(|| (c.high - c.low).max(c.close * 0.015))
        .max(1.0e-9);
    let max_kj_dist_3a = if ichi_mode >= 1 {
        (kj * 0.080).min(2.6 * atr)
    } else {
        (kj * 0.060).min(2.1 * atr)
    };
    let max_kj_dist_3b = if ichi_mode >= 1 {
        (kj * 0.060).min(2.1 * atr)
    } else {
        (kj * 0.048).min(1.75 * atr)
    };
    let dna_trap_ok = !(dna.breakout_sample_count >= 5 && dna.bull_trap_t3_rate_pct >= 60.0)
        && dna.upside_beta >= 0.45;
    let weekly_structure_ok = c.close > weekly_cloud_top && sa60 >= sb60 * 0.99;
    let vp_rr_ok = !vp.valid
        || vp.next_hvn_above.is_none_or(|hvn| {
            let risk = (c.close - kj.min(kj30) + 0.35 * atr).max(0.8 * atr);
            (hvn - c.close) >= 1.15 * risk
        });

    let not_exhausted_3day = !(t >= 3
        && c.close > prev.close
        && prev.close > candles[t - 2].close
        && candles[t - 2].close > candles[t - 3].close
        && (c.high - candles[t - 3].close.min(candles[t - 2].low)) >= 2.2 * atr);

    // Trigger A (Setup 3A): Fresh Kumo Breakout or TK Bull Cross above Kumo near Kijun equilibrium
    let kumo_breakout = prev.close <= cloud_top_p && c.close > cloud_top;
    let tk_cross_above_cloud = c.close > cloud_top && tk_p <= kj_p && tk > kj;
    let setup_3a = dna_trap_ok
        && weekly_structure_ok
        && vp_rr_ok
        && not_exhausted_3day
        && (kumo_breakout || tk_cross_above_cloud)
        && tk >= kj
        && c.close <= kj + max_kj_dist_3a
        && c.close > c.open
        && geom.close_location >= 0.62
        && rvol5 >= kumo_rvol_min;

    // Trigger B (Setup 3B): Bear-Trap Kijun Reclaim (1..=3 bars dip testing/under Kijun with supply dry-up
    // while defending Kumo base, reclaiming Tenkan & Kijun within `<= kj + max_kj_dist_3b`).
    let mut dipped_under_kijun = prev.low <= kj_p * 1.005 || prev.close <= kj_p;
    let mut defended_kumo_base = true;
    let mut dip_dried_up = prev_vpa.vpa_state == QmvVpaRegimeState::TietCung2A2
        || vpa.vpa_state == QmvVpaRegimeState::TietCung2A2
        || bb.supply_dryup_bull
        || rvol5_prev <= 0.90;
    for (k, cb) in candles.iter().enumerate().take(t).skip(t.saturating_sub(3)) {
        if let (Some(kj_k), Some(sa_k), Some(sb_k)) =
            (ichi.kijun[k], ichi.senkou_a[k], ichi.senkou_b[k])
        {
            if cb.low < kj_k || cb.close < kj_k {
                dipped_under_kijun = true;
                if ctx.rvol_sma5[k] <= 0.88 {
                    dip_dried_up = true;
                }
            }
            if cb.close < sa_k.min(sb_k) * 0.99 {
                defended_kumo_base = false;
            }
        }
    }
    let fresh_reclaim_tol = if ichi_mode >= 1 {
        0.55 * atr
    } else {
        0.45 * atr
    };
    let fresh_reclaim = prev.close <= tk_p.max(kj_p) + fresh_reclaim_tol;
    let setup_3b_bear_trap = dna_trap_ok
        && weekly_structure_ok
        && vp_rr_ok
        && m50_rising
        && dipped_under_kijun
        && fresh_reclaim
        && defended_kumo_base
        && dip_dried_up
        && c.close > tk.max(kj).max(cloud_top)
        && c.close <= kj + max_kj_dist_3b
        && c.close > c.open
        && c.close > prev.close
        && geom.close_location >= 0.62
        && rvol5 >= 0.95;

    let kumo_chikou_ok = if use_kumo_chikou_guard {
        let thin_kumo = c.close > 0.0 && ((sa - sb).abs() / c.close) < 0.008;
        let green_current_kumo = sa >= sb * 0.992;
        let chikou_free = c.close > candles[t - shift].close * 1.002;
        let raw_sa_t = 0.5 * (tk + kj);
        let raw_sb_t = raw_sb_arr[t].unwrap_or(sb);
        let future_kumo_bull = raw_sa_t >= raw_sb_t * 0.996;
        if setup_3b_bear_trap {
            green_current_kumo && chikou_free && future_kumo_bull
        } else {
            !thin_kumo && green_current_kumo && chikou_free && future_kumo_bull && tk >= kj * 0.998
        }
    } else {
        true
    };

    let day = c.timestamp.div_euclid(86_400);
    let vni_above_sma50 =
        ctx.vni_above_sma50_days.is_empty() || ctx.vni_above_sma50_days.contains(&day);
    let cy = ctx.qmv_cycle[t];
    let cycle_ok = is_tier1_bull_cycle_node(cy.node);

    let bb_ok = if use_bb_tie_breaker {
        bb.passes_tier1_flow_gate()
    } else {
        true
    };

    let long_entry = vni_above_sma50
        && c.close > m50
        && cycle_ok
        && (setup_3a || setup_3b_bear_trap)
        && kumo_chikou_ok
        && bb_ok;

    // Pure Ichimoku Equilibrium Exits (`S3` Kijun Trailing + Kumo/SMA50 + Top-Warning):
    // - Unconditional structural exit: Kumo Bottom lost (`c.close < cloud_bot && c.close < c.open`),
    //   2 consecutive closes below Kijun & below SMA20 (`c.close < kj * 0.988 && prev.close < kj_p`),
    //   2 consecutive closes below SMA50, or Top-Warning / Climax confirmed below Kijun.
    // - Cushioned Kijun trailing exit (`cushioned_exit_mask = 1`, evaluated against live `OpenLot`
    //   once `peak_px >= entry_px * 1.08`): decisive red close below Kijun (`c.close < kj && c.close < c.open`).
    let box67_breakdown = matches!(
        cy.node,
        QmvCycleNode::Node6Breakdown | QmvCycleNode::Node7Redistrib
    ) && c.close < kj30;
    let m50_prev = ctx.sma50[t - 1].unwrap_or(m50);
    let cloud_lost = c.close < weekly_cloud_bot.max(cloud_bot * 0.99) && c.close < c.open;
    let kijun_hard_break = c.close < kj30 * 0.985 && prev.close < kj30_p && c.close < c.open;
    let m50_lost = (c.close < m50 && prev.close < m50_prev) || c.close < m50 * 0.97;
    let top_warn =
        causal_top_warning_exit(ctx, candles, t, m50, use_bb_tie_breaker) && c.close <= kj30 * 1.01;
    let unconditional_exit =
        box67_breakdown || cloud_lost || kijun_hard_break || m50_lost || top_warn;
    let kijun_cushioned_exit =
        (c.close < kj30 && c.close < c.open) || (c.close < kj30 && prev.close < kj30_p);

    let prio = if use_bb_tie_breaker {
        bb.tie_breaker_priority_score
    } else {
        50.0
    };

    let sig = SandboxBarSignal {
        long_entry,
        short_entry: false,
        long_exit: unconditional_exit,
        short_exit: false,
        size_multiplier: 1.0,
        tp_scale_multiplier: 0.0,
        diagnostic_score: prio.clamp(0.0, 100.0),
        ..SandboxBarSignal::default()
    };
    let meta = SandboxSleeveBarMeta {
        entry_sleeve_id: u8::from(long_entry),
        unconditional_exit_mask: u8::from(unconditional_exit),
        cushioned_exit_mask: u8::from(kijun_cushioned_exit),
    };
    (sig, meta)
}

pub struct CandV42PureIchimokuPlugin;

impl SandboxHypothesis for CandV42PureIchimokuPlugin {
    fn plugin_id(&self) -> &'static str {
        "cand_v4_2_pure_ichimoku"
    }
    fn description_vi(&self) -> &'static str {
        "Sumi v4 Mũi #2: Pure Ichimoku Equilibrium (6-18-36 Bear-Trap Kijun18 + Kumo vs 10-30-60 Sóng tuần)"
    }
    fn rule_components(&self) -> &[&'static str] {
        &[
            "R1_THIN_KUMO_AND_CHIKOU_EQUILIBRIUM",
            "R2_NATIVE_BB_V41_FLOW_AND_TIE_BREAKER",
        ]
    }
    fn dial_names(&self) -> &[&'static str] {
        &["ichi_mode", "kumo_rvol_min"]
    }
    fn evaluate_series(
        &self,
        symbol: &str,
        timeframe: Timeframe,
        candles: &[Candle],
        shared_catalog: Option<&PrecomputedCatalogMatrix>,
        active_rule_mask: u64,
        dials: &[f64],
    ) -> SandboxSignalSeries {
        self.evaluate_series_with_unadjusted(
            symbol,
            timeframe,
            candles,
            None,
            None,
            shared_catalog,
            active_rule_mask,
            dials,
        )
    }
    fn evaluate_series_with_unadjusted(
        &self,
        symbol: &str,
        _timeframe: Timeframe,
        candles: &[Candle],
        raw_unadjusted_candles: Option<&[Candle]>,
        vnindex_candles: Option<&[Candle]>,
        _shared_catalog: Option<&PrecomputedCatalogMatrix>,
        active_rule_mask: u64,
        dials: &[f64],
    ) -> SandboxSignalSeries {
        let n = candles.len();
        if n == 0 {
            return SandboxSignalSeries::default();
        }
        let ichi_mode = dials.first().copied().unwrap_or(0.0).round() as i32;
        let kumo_rvol_min = dials.get(1).copied().unwrap_or(1.15).clamp(0.95, 1.60);
        let use_kumo_guard = (active_rule_mask & 0b01) != 0;
        let use_bb = (active_rule_mask & 0b10) != 0;

        let ctx = get_cached_v4_context(symbol, candles, raw_unadjusted_candles, vnindex_candles);
        let mut bars = Vec::with_capacity(n);
        for t in 0..n {
            bars.push(
                eval_cand_v4_2_bar(
                    &ctx,
                    candles,
                    t,
                    use_kumo_guard,
                    use_bb,
                    ichi_mode,
                    kumo_rvol_min,
                )
                .0,
            );
        }
        SandboxSignalSeries { bars }
    }
    fn evaluate_sleeve_meta_with_unadjusted(
        &self,
        symbol: &str,
        _timeframe: Timeframe,
        candles: &[Candle],
        raw_unadjusted_candles: Option<&[Candle]>,
        vnindex_candles: Option<&[Candle]>,
        _shared_catalog: Option<&PrecomputedCatalogMatrix>,
        active_rule_mask: u64,
        dials: &[f64],
    ) -> Option<Vec<SandboxSleeveBarMeta>> {
        let n = candles.len();
        let ichi_mode = dials.first().copied().unwrap_or(0.0).round() as i32;
        let kumo_rvol_min = dials.get(1).copied().unwrap_or(1.15).clamp(0.95, 1.60);
        let use_kumo_guard = (active_rule_mask & 0b01) != 0;
        let use_bb = (active_rule_mask & 0b10) != 0;
        let ctx = get_cached_v4_context(symbol, candles, raw_unadjusted_candles, vnindex_candles);
        let mut metas = Vec::with_capacity(n);
        for t in 0..n {
            metas.push(
                eval_cand_v4_2_bar(
                    &ctx,
                    candles,
                    t,
                    use_kumo_guard,
                    use_bb,
                    ichi_mode,
                    kumo_rvol_min,
                )
                .1,
            );
        }
        Some(metas)
    }
}

// ============================================================================
// PILLAR #3: `cand_v4_3_classical_pullback`
// (`SMA20 >= EMA50 + MACD(12,26,9) > 0 & Hist Rising + RSI(7/10) [40..56] Hook Up at SMA20 / BB(20,2) Squeeze`
//  routed via `CausalStockDna`)
// ============================================================================

fn eval_cand_v4_3_bar(
    ctx: &CachedV4SymbolContext,
    candles: &[Candle],
    t: usize,
    use_dna_routing: bool,
    use_bb_flow: bool,
    rsi_period: usize,
    include_bb20_squeeze: bool,
) -> (SandboxBarSignal, SandboxSleeveBarMeta) {
    if t < 55 {
        return (SandboxBarSignal::default(), SandboxSleeveBarMeta::default());
    }
    let c = &candles[t];
    let prev = &candles[t - 1];
    let dna = ctx.stock_dna[t];
    if dna.is_bo_cung {
        return (SandboxBarSignal::default(), SandboxSleeveBarMeta::default());
    }
    let day = c.timestamp.div_euclid(86_400);
    let vni_above_sma50 =
        ctx.vni_above_sma50_days.is_empty() || ctx.vni_above_sma50_days.contains(&day);
    let vni_sideways = ctx.vni_sideways_days.contains(&day);
    if use_dna_routing {
        if dna.upside_beta < 0.60 {
            return (SandboxBarSignal::default(), SandboxSleeveBarMeta::default());
        }
        if dna.breakout_sample_count >= 4 && dna.bull_trap_t3_rate_pct >= 58.0 {
            return (SandboxBarSignal::default(), SandboxSleeveBarMeta::default());
        }
    }

    let (Some(m20), Some(e50), Some(m50)) = (ctx.sma20[t], ctx.ema50[t], ctx.sma50[t]) else {
        return (SandboxBarSignal::default(), SandboxSleeveBarMeta::default());
    };
    let m20_rising = ctx.sma20[t - 5].is_none_or(|m_old| m20 >= m_old);
    let e50_rising = ctx.ema50[t - 5].is_none_or(|e_old| e50 >= e_old);
    let cy = ctx.qmv_cycle[t];
    let cycle_ok = is_tier1_bull_cycle_node(cy.node);
    let backbone_ok =
        m20 >= e50 && c.close >= e50 && c.close >= m50 && m20_rising && e50_rising && cycle_ok;

    let (Some(macd_line), Some(hist_cur), Some(hist_prev)) = (
        ctx.macd.macd_line[t],
        ctx.macd.histogram[t],
        ctx.macd.histogram[t - 1],
    ) else {
        return (SandboxBarSignal::default(), SandboxSleeveBarMeta::default());
    };
    let macd_ok = macd_line > 0.0 && hist_cur > hist_prev;

    let bb = &ctx.native_bb.bars[t];
    let geom = CandleGeometry::from_candle(c);
    let rvol5_prev = ctx.rvol_sma5[t - 1];
    let vp = ctx.rolling_vp60[t];
    let atr = ctx.atr14[t]
        .unwrap_or_else(|| (c.high - c.low).max(c.close * 0.015))
        .max(1.0e-9);
    let vp_rr_ok = !vp.valid
        || vp.next_hvn_above.is_none_or(|hvn| {
            let risk = (c.close - m20 + 0.40 * atr).max(0.8 * atr);
            (hvn - c.close) >= 1.20 * risk
        });

    // Genuine SMA20 Value-Zone Pullback + RSI(7/10) reset into [40..57] hooking up >= +2.0 pts
    let pulled_back_to_sma20 = vp_rr_ok
        && (c.low <= m20 * 1.024 || prev.low <= m20 * 1.022)
        && c.close >= m20 * 0.995
        && c.close <= m20 * 1.055
        && (rvol5_prev <= 0.98
            || bb.supply_dryup_bull
            || ctx.qmv_vpa[t - 1].vpa_state == QmvVpaRegimeState::TietCung2A2);

    let rsi_series = if rsi_period >= 9 {
        &ctx.rsi10
    } else {
        &ctx.rsi7
    };
    let rsi_hook_ok = pulled_back_to_sma20
        && match (rsi_series[t - 1], rsi_series[t]) {
            (Some(r_prev), Some(r_cur)) => {
                let r_prev2 = t
                    .checked_sub(2)
                    .and_then(|k| rsi_series[k])
                    .unwrap_or(r_prev);
                let rested_in_zone = (40.0..=57.0).contains(&r_prev)
                    || ((38.0..=55.0).contains(&r_prev2) && r_prev <= 58.0);
                rested_in_zone
                    && r_cur >= r_prev + 2.2
                    && r_cur <= 67.0
                    && c.close > c.open
                    && c.close > prev.close
                    && geom.close_location >= 0.60
            }
            _ => false,
        };

    let early_cycle_for_squeeze = matches!(
        cy.node,
        QmvCycleNode::Node0Accumulation
            | QmvCycleNode::Node1BreakoutStageD
            | QmvCycleNode::Node2Reaccum
    );
    let bb_squeeze_ok = if include_bb20_squeeze
        && early_cycle_for_squeeze
        && dna.upside_beta >= 0.72
        && (bb.stealth_accumulation || bb.supply_dryup_bull)
        && !(use_dna_routing && vni_sideways)
        && vp_rr_ok
    {
        match (
            ctx.bb20_2.upper[t],
            ctx.bb20_2.upper[t - 1],
            ctx.bb20_2.middle[t - 1],
            ctx.bb20_2.lower[t - 1],
        ) {
            (Some(up), Some(up_p), Some(mid_p), Some(lo_p)) if mid_p > 0.0 => {
                let bw_prev_pct = ((up_p - lo_p) / mid_p) * 100.0;
                bw_prev_pct <= 8.0
                    && prev.close <= up_p
                    && c.close > up
                    && c.close <= m20 * 1.055
                    && c.close > c.open
                    && geom.body_ratio >= 0.60
                    && ctx.rvol_sma5[t] >= 1.30
            }
            _ => false,
        }
    } else {
        false
    };

    let bb_ok = if use_bb_flow {
        bb.passes_tier1_flow_gate()
    } else {
        true
    };

    let long_entry =
        vni_above_sma50 && backbone_ok && macd_ok && bb_ok && (rsi_hook_ok || bb_squeeze_ok);

    // Exits: strictly trend/structure-driven (never sell RSI >= 70 or upper BB touch;
    // cushion-trail SMA20 once trade has >= +8% profit cushion).
    let m20_prev = ctx.sma20[t - 1].unwrap_or(m20);
    let e50_prev = ctx.ema50[t - 1].unwrap_or(e50);
    let e50_broken =
        (c.close < e50 && prev.close < e50_prev) || (c.close < e50 * 0.975 && c.close < c.open);
    let box67_breakdown = matches!(
        cy.node,
        QmvCycleNode::Node6Breakdown | QmvCycleNode::Node7Redistrib
    ) && c.close < m20;
    let vpa = ctx.qmv_vpa[t];
    let xmas_climax = vpa.vpa_state == QmvVpaRegimeState::ChristmasTreeClimax;
    let top_warn = xmas_climax
        || (causal_top_warning_exit(ctx, candles, t, m50, use_bb_flow) && c.close < m20);
    let recent_swing_high = candles[t.saturating_sub(14)..=t]
        .iter()
        .map(|b| b.high)
        .fold(c.high, f64::max);
    let m20_swing_lock = recent_swing_high >= m20 * 1.085
        && ((c.close < m20 && prev.close < m20_prev)
            || (c.close < m20 * 0.988 && c.close < c.open));
    let unconditional_exit = e50_broken || box67_breakdown || top_warn || m20_swing_lock;
    let m20_cushioned_exit =
        (c.close < m20 && prev.close < m20_prev) || (c.close < m20 * 0.988 && c.close < c.open);

    let prio = if use_bb_flow {
        bb.tie_breaker_priority_score
    } else {
        50.0
    };

    let sig = SandboxBarSignal {
        long_entry,
        short_entry: false,
        long_exit: unconditional_exit,
        short_exit: false,
        size_multiplier: 1.0,
        tp_scale_multiplier: 0.0,
        diagnostic_score: prio.clamp(0.0, 100.0),
        ..SandboxBarSignal::default()
    };
    let meta = SandboxSleeveBarMeta {
        entry_sleeve_id: u8::from(long_entry),
        unconditional_exit_mask: u8::from(unconditional_exit),
        cushioned_exit_mask: u8::from(m20_cushioned_exit),
    };
    (sig, meta)
}

pub struct CandV43ClassicalPullbackPlugin;

impl SandboxHypothesis for CandV43ClassicalPullbackPlugin {
    fn plugin_id(&self) -> &'static str {
        "cand_v4_3_classical_pullback"
    }
    fn description_vi(&self) -> &'static str {
        "Sumi v4 Mũi #3: Classical Trend Pullback (SMA20 >= EMA50 + MACD > 0 Hist tăng + RSI(7/10) hồi về SMA20 móc lên / BB(20,2) Squeeze) định tuyến CausalStockDna"
    }
    fn rule_components(&self) -> &[&'static str] {
        &[
            "R1_CAUSAL_STOCK_DNA_BETA_TRAP_ROUTING",
            "R2_NATIVE_BB_V41_FLOW_AND_TIE_BREAKER",
        ]
    }
    fn dial_names(&self) -> &[&'static str] {
        &["rsi_period", "include_bb20_squeeze"]
    }
    fn evaluate_series(
        &self,
        symbol: &str,
        timeframe: Timeframe,
        candles: &[Candle],
        shared_catalog: Option<&PrecomputedCatalogMatrix>,
        active_rule_mask: u64,
        dials: &[f64],
    ) -> SandboxSignalSeries {
        self.evaluate_series_with_unadjusted(
            symbol,
            timeframe,
            candles,
            None,
            None,
            shared_catalog,
            active_rule_mask,
            dials,
        )
    }
    fn evaluate_series_with_unadjusted(
        &self,
        symbol: &str,
        _timeframe: Timeframe,
        candles: &[Candle],
        raw_unadjusted_candles: Option<&[Candle]>,
        vnindex_candles: Option<&[Candle]>,
        _shared_catalog: Option<&PrecomputedCatalogMatrix>,
        active_rule_mask: u64,
        dials: &[f64],
    ) -> SandboxSignalSeries {
        let n = candles.len();
        if n == 0 {
            return SandboxSignalSeries::default();
        }
        let rsi_period = (dials.first().copied().unwrap_or(7.0).round() as usize).clamp(5, 14);
        let include_bb20_squeeze = dials.get(1).copied().unwrap_or(0.0) >= 0.5;
        let use_dna = (active_rule_mask & 0b01) != 0;
        let use_bb = (active_rule_mask & 0b10) != 0;

        let ctx = get_cached_v4_context(symbol, candles, raw_unadjusted_candles, vnindex_candles);
        let mut bars = Vec::with_capacity(n);
        for t in 0..n {
            bars.push(
                eval_cand_v4_3_bar(
                    &ctx,
                    candles,
                    t,
                    use_dna,
                    use_bb,
                    rsi_period,
                    include_bb20_squeeze,
                )
                .0,
            );
        }
        SandboxSignalSeries { bars }
    }
    fn evaluate_sleeve_meta_with_unadjusted(
        &self,
        symbol: &str,
        _timeframe: Timeframe,
        candles: &[Candle],
        raw_unadjusted_candles: Option<&[Candle]>,
        vnindex_candles: Option<&[Candle]>,
        _shared_catalog: Option<&PrecomputedCatalogMatrix>,
        active_rule_mask: u64,
        dials: &[f64],
    ) -> Option<Vec<SandboxSleeveBarMeta>> {
        let n = candles.len();
        let rsi_period = (dials.first().copied().unwrap_or(7.0).round() as usize).clamp(5, 14);
        let include_bb20_squeeze = dials.get(1).copied().unwrap_or(0.0) >= 0.5;
        let use_dna = (active_rule_mask & 0b01) != 0;
        let use_bb = (active_rule_mask & 0b10) != 0;
        let ctx = get_cached_v4_context(symbol, candles, raw_unadjusted_candles, vnindex_candles);
        let mut metas = Vec::with_capacity(n);
        for t in 0..n {
            metas.push(
                eval_cand_v4_3_bar(
                    &ctx,
                    candles,
                    t,
                    use_dna,
                    use_bb,
                    rsi_period,
                    include_bb20_squeeze,
                )
                .1,
            );
        }
        Some(metas)
    }
}

// ============================================================================
// COMBINED MULTI-PILLAR PORTFOLIOS: `Portfolio(#1 + #2)` vs `Portfolio(#1 + #2 + #3)`
// ============================================================================

/// Combines $K \in \{2, 3\}$ orthogonal pillars statelessly per bar, emitting exact `SandboxSleeveBarMeta`
/// (`entry_sleeve_id`, `unconditional_exit_mask`, `cushioned_exit_mask`) so the ground-truth live `OpenLot`
/// in `funnel.rs` exits strictly according to its `owner_sleeve`'s own exit rules (`100%` `30-Cut Bit-Exact`,
/// zero shadow-position desynchronization, zero `s1.long_exit && s2.long_exit` exit suppression).
#[inline]
fn combine_multi_sleeve_bar(
    sleeves: &[(u8, bool, SandboxBarSignal, SandboxSleeveBarMeta)],
) -> (SandboxBarSignal, SandboxSleeveBarMeta) {
    let mut entry_sleeve_id = 0_u8;
    let mut max_prio = 50.0_f64;
    let mut any_entry = false;
    let mut uncond_mask = 0_u8;
    let mut cush_mask = 0_u8;

    for &(sl_id, enabled, ref sig, ref meta) in sleeves {
        let bit = 1_u8 << (sl_id - 1).min(7);
        if sig.long_exit || (meta.unconditional_exit_mask & 1) != 0 {
            uncond_mask |= bit;
        }
        if (meta.cushioned_exit_mask & 1) != 0 {
            cush_mask |= bit;
        }
        if enabled && sig.long_entry && (!any_entry || sig.diagnostic_score > max_prio) {
            any_entry = true;
            max_prio = sig.diagnostic_score;
            entry_sleeve_id = sl_id;
        }
    }
    if !any_entry {
        for &(_, enabled, ref sig, _) in sleeves {
            if enabled {
                max_prio = max_prio.max(sig.diagnostic_score);
            }
        }
    }

    let sig = SandboxBarSignal {
        long_entry: any_entry,
        short_entry: false,
        long_exit: false,
        short_exit: false,
        size_multiplier: 1.0,
        tp_scale_multiplier: 0.0,
        diagnostic_score: max_prio.clamp(0.0, 100.0),
        ..SandboxBarSignal::default()
    };
    let meta = SandboxSleeveBarMeta {
        entry_sleeve_id,
        unconditional_exit_mask: uncond_mask,
        cushioned_exit_mask: cush_mask,
    };
    (sig, meta)
}

pub struct PortfolioV412PaIchimokuPlugin;

impl SandboxHypothesis for PortfolioV412PaIchimokuPlugin {
    fn plugin_id(&self) -> &'static str {
        "portfolio_v4_12_pa_ichimoku"
    }
    fn description_vi(&self) -> &'static str {
        "Danh mục 2 Trụ cột Sumi v4: Portfolio(#1 PA FlipZone×VP60×VPA + #2 Pure Ichimoku) thoát độc lập theo owner_sleeve & xếp hạng vốn Native BB v4.1"
    }
    fn rule_components(&self) -> &[&'static str] {
        &["SLEEVE_1_PA_FLIPZONE_VP", "SLEEVE_2_PURE_ICHIMOKU"]
    }
    fn dial_names(&self) -> &[&'static str] {
        &["ichi_mode", "dry_rvol_max"]
    }
    fn independent_sleeve_masks(&self, active_rule_mask: u64) -> Option<Vec<u64>> {
        let mut v = Vec::with_capacity(2);
        for bit in [0b01_u64, 0b10_u64] {
            if (active_rule_mask & bit) != 0 {
                v.push(bit);
            }
        }
        Some(v)
    }
    fn evaluate_series(
        &self,
        symbol: &str,
        timeframe: Timeframe,
        candles: &[Candle],
        shared_catalog: Option<&PrecomputedCatalogMatrix>,
        active_rule_mask: u64,
        dials: &[f64],
    ) -> SandboxSignalSeries {
        self.evaluate_series_with_unadjusted(
            symbol,
            timeframe,
            candles,
            None,
            None,
            shared_catalog,
            active_rule_mask,
            dials,
        )
    }
    fn evaluate_series_with_unadjusted(
        &self,
        symbol: &str,
        _timeframe: Timeframe,
        candles: &[Candle],
        raw_unadjusted_candles: Option<&[Candle]>,
        vnindex_candles: Option<&[Candle]>,
        _shared_catalog: Option<&PrecomputedCatalogMatrix>,
        active_rule_mask: u64,
        dials: &[f64],
    ) -> SandboxSignalSeries {
        let n = candles.len();
        if n == 0 {
            return SandboxSignalSeries::default();
        }
        let ichi_mode = dials.first().copied().unwrap_or(0.0).round() as i32;
        let dry_rvol_max = dials.get(1).copied().unwrap_or(0.75).clamp(0.55, 0.95);
        let en_s1 = (active_rule_mask & 0b01) != 0;
        let en_s2 = (active_rule_mask & 0b10) != 0;
        let ctx = get_cached_v4_context(symbol, candles, raw_unadjusted_candles, vnindex_candles);
        let mut bars = Vec::with_capacity(n);
        for t in 0..n {
            let s1 = eval_cand_v4_1_bar(&ctx, candles, t, true, true, false, dry_rvol_max, 1.25);
            let m1 = SandboxSleeveBarMeta {
                entry_sleeve_id: u8::from(s1.long_entry),
                unconditional_exit_mask: u8::from(s1.long_exit),
                cushioned_exit_mask: 0,
            };
            let (s2, m2) = eval_cand_v4_2_bar(&ctx, candles, t, true, true, ichi_mode, 1.20);
            let sleeves = [(1_u8, en_s1, s1, m1), (2_u8, en_s2, s2, m2)];
            bars.push(combine_multi_sleeve_bar(&sleeves).0);
        }
        SandboxSignalSeries { bars }
    }
    fn evaluate_sleeve_meta_with_unadjusted(
        &self,
        symbol: &str,
        _timeframe: Timeframe,
        candles: &[Candle],
        raw_unadjusted_candles: Option<&[Candle]>,
        vnindex_candles: Option<&[Candle]>,
        _shared_catalog: Option<&PrecomputedCatalogMatrix>,
        active_rule_mask: u64,
        dials: &[f64],
    ) -> Option<Vec<SandboxSleeveBarMeta>> {
        let n = candles.len();
        let ichi_mode = dials.first().copied().unwrap_or(0.0).round() as i32;
        let dry_rvol_max = dials.get(1).copied().unwrap_or(0.75).clamp(0.55, 0.95);
        let en_s1 = (active_rule_mask & 0b01) != 0;
        let en_s2 = (active_rule_mask & 0b10) != 0;
        let ctx = get_cached_v4_context(symbol, candles, raw_unadjusted_candles, vnindex_candles);
        let mut metas = Vec::with_capacity(n);
        for t in 0..n {
            let s1 = eval_cand_v4_1_bar(&ctx, candles, t, true, true, false, dry_rvol_max, 1.25);
            let m1 = SandboxSleeveBarMeta {
                entry_sleeve_id: u8::from(s1.long_entry),
                unconditional_exit_mask: u8::from(s1.long_exit),
                cushioned_exit_mask: 0,
            };
            let (s2, m2) = eval_cand_v4_2_bar(&ctx, candles, t, true, true, ichi_mode, 1.20);
            let sleeves = [(1_u8, en_s1, s1, m1), (2_u8, en_s2, s2, m2)];
            metas.push(combine_multi_sleeve_bar(&sleeves).1);
        }
        Some(metas)
    }
}

pub struct PortfolioV4123FullTrioPlugin;

impl SandboxHypothesis for PortfolioV4123FullTrioPlugin {
    fn plugin_id(&self) -> &'static str {
        "portfolio_v4_123_full_trio"
    }
    fn description_vi(&self) -> &'static str {
        "Danh mục 3 Trụ cột Sumi v4: Portfolio(#1 PA×VP60×VPA + #2 Pure Ichimoku + #3 Classical Pullback) thoát độc lập theo owner_sleeve & xếp hạng vốn Native BB v4.1"
    }
    fn rule_components(&self) -> &[&'static str] {
        &[
            "SLEEVE_1_PA_FLIPZONE_VP",
            "SLEEVE_2_PURE_ICHIMOKU",
            "SLEEVE_3_CLASSICAL_PULLBACK",
        ]
    }
    fn dial_names(&self) -> &[&'static str] {
        &["ichi_mode", "include_bb20_squeeze"]
    }
    fn independent_sleeve_masks(&self, active_rule_mask: u64) -> Option<Vec<u64>> {
        let mut v = Vec::with_capacity(3);
        for bit in [0b001_u64, 0b010_u64, 0b100_u64] {
            if (active_rule_mask & bit) != 0 {
                v.push(bit);
            }
        }
        Some(v)
    }
    fn evaluate_series(
        &self,
        symbol: &str,
        timeframe: Timeframe,
        candles: &[Candle],
        shared_catalog: Option<&PrecomputedCatalogMatrix>,
        active_rule_mask: u64,
        dials: &[f64],
    ) -> SandboxSignalSeries {
        self.evaluate_series_with_unadjusted(
            symbol,
            timeframe,
            candles,
            None,
            None,
            shared_catalog,
            active_rule_mask,
            dials,
        )
    }
    fn evaluate_series_with_unadjusted(
        &self,
        symbol: &str,
        _timeframe: Timeframe,
        candles: &[Candle],
        raw_unadjusted_candles: Option<&[Candle]>,
        vnindex_candles: Option<&[Candle]>,
        _shared_catalog: Option<&PrecomputedCatalogMatrix>,
        active_rule_mask: u64,
        dials: &[f64],
    ) -> SandboxSignalSeries {
        let n = candles.len();
        if n == 0 {
            return SandboxSignalSeries::default();
        }
        let ichi_mode = dials.first().copied().unwrap_or(0.0).round() as i32;
        let include_bb20 = dials.get(1).copied().unwrap_or(0.0) >= 0.5;
        let en_s1 = (active_rule_mask & 0b001) != 0;
        let en_s2 = (active_rule_mask & 0b010) != 0;
        let en_s3 = (active_rule_mask & 0b100) != 0;
        let ctx = get_cached_v4_context(symbol, candles, raw_unadjusted_candles, vnindex_candles);
        let mut bars = Vec::with_capacity(n);
        for t in 0..n {
            let s1 = eval_cand_v4_1_bar(&ctx, candles, t, true, true, false, 0.75, 1.25);
            let m1 = SandboxSleeveBarMeta {
                entry_sleeve_id: u8::from(s1.long_entry),
                unconditional_exit_mask: u8::from(s1.long_exit),
                cushioned_exit_mask: 0,
            };
            let (s2, m2) = eval_cand_v4_2_bar(&ctx, candles, t, true, true, ichi_mode, 1.20);
            let (s3, m3) = eval_cand_v4_3_bar(&ctx, candles, t, true, true, 7, include_bb20);
            let sleeves = [
                (1_u8, en_s1, s1, m1),
                (2_u8, en_s2, s2, m2),
                (3_u8, en_s3, s3, m3),
            ];
            bars.push(combine_multi_sleeve_bar(&sleeves).0);
        }
        SandboxSignalSeries { bars }
    }
    fn evaluate_sleeve_meta_with_unadjusted(
        &self,
        symbol: &str,
        _timeframe: Timeframe,
        candles: &[Candle],
        raw_unadjusted_candles: Option<&[Candle]>,
        vnindex_candles: Option<&[Candle]>,
        _shared_catalog: Option<&PrecomputedCatalogMatrix>,
        active_rule_mask: u64,
        dials: &[f64],
    ) -> Option<Vec<SandboxSleeveBarMeta>> {
        let n = candles.len();
        let ichi_mode = dials.first().copied().unwrap_or(0.0).round() as i32;
        let include_bb20 = dials.get(1).copied().unwrap_or(0.0) >= 0.5;
        let en_s1 = (active_rule_mask & 0b001) != 0;
        let en_s2 = (active_rule_mask & 0b010) != 0;
        let en_s3 = (active_rule_mask & 0b100) != 0;
        let ctx = get_cached_v4_context(symbol, candles, raw_unadjusted_candles, vnindex_candles);
        let mut metas = Vec::with_capacity(n);
        for t in 0..n {
            let s1 = eval_cand_v4_1_bar(&ctx, candles, t, true, true, false, 0.75, 1.25);
            let m1 = SandboxSleeveBarMeta {
                entry_sleeve_id: u8::from(s1.long_entry),
                unconditional_exit_mask: u8::from(s1.long_exit),
                cushioned_exit_mask: 0,
            };
            let (s2, m2) = eval_cand_v4_2_bar(&ctx, candles, t, true, true, ichi_mode, 1.20);
            let (s3, m3) = eval_cand_v4_3_bar(&ctx, candles, t, true, true, 7, include_bb20);
            let sleeves = [
                (1_u8, en_s1, s1, m1),
                (2_u8, en_s2, s2, m2),
                (3_u8, en_s3, s3, m3),
            ];
            metas.push(combine_multi_sleeve_bar(&sleeves).1);
        }
        Some(metas)
    }
}
