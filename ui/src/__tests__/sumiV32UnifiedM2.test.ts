import { describe, expect, it } from 'vitest'
import { findIndicatorMeta } from '../chart/indicators/catalog'
import {
  M2_UNIFIED_QMV_PA_INDICATORS,
  computePaNukida123BoTs,
  computeQmvBlackboxProxyV2,
  computeQmvMergedVpaTs,
  qmvSmartMoneyCycleIndicator,
} from '../chart/indicators/qmvPaUnifiedIndicators'
import { webFallbackApi } from '../api/webFallback'
import parityFixture from './fixtures/realOhlcvParityFixture.json'

describe('Sumi v3.2 Milestone M2 — Unified QMV × Medio × Nukida Indicators & Blind Guard', () => {
  it('registers all 8 M2 stock-level indicators (incl. Ghost Merged Candle) in catalog and template registry', () => {
    const names = [
      'QMV_MERGED_VPA',
      'QMV_GHOST_MERGED_CANDLE',
      'QMV_ZONE_3TOUCH',
      'QMV_SMART_MONEY_CYCLE',
      'QMV_REGIME_RIBBON_DIV',
      'QMV_BLACKBOX_PROXY',
      'PA_MEDIO_KEYLEVEL',
      'PA_NUKIDA_123BO',
    ]
    for (const name of names) {
      expect(findIndicatorMeta(name)).toBeDefined()
      expect(M2_UNIFIED_QMV_PA_INDICATORS.some((t) => t.name === name)).toBe(true)
    }
  })

  it('FIX-04 & FIX-06 (GOLDEN-05): TS == Rust 100% bar-by-bar parity on real 120-bar HOSE:FPT & Nukida Finger Pattern', () => {
    const fptVpa = computeQmvMergedVpaTs(parityFixture.fpt120, 0.07)
    expect(fptVpa).toHaveLength(120)

    const ghosts = fptVpa
      .filter((p) => p.ghostMerged !== null)
      .map((p) => [p.barIndex, p.ghostMerged!.spanBars, p.ghostMerged!.mergedClass])
    const springs = fptVpa.filter((p) => p.spring).map((p) => p.barIndex)
    const upthrusts = fptVpa.filter((p) => p.upthrust).map((p) => p.barIndex)
    const killReds = fptVpa.filter((p) => p.killRed).map((p) => p.barIndex)
    const killGreens = fptVpa.filter((p) => p.killGreen).map((p) => p.barIndex)

    expect(ghosts).toEqual(parityFixture.expectedParity.ghosts)
    expect(springs).toEqual(parityFixture.expectedParity.springs)
    expect(upthrusts).toEqual(parityFixture.expectedParity.upthrusts)
    expect(killReds).toEqual(parityFixture.expectedParity.killReds)
    expect(killGreens).toEqual(parityFixture.expectedParity.killGreens)

    const fptNk = computePaNukida123BoTs(parityFixture.fpt120)
      .filter((p) => p.active123bo !== null)
      .map((p) => [
        p.barIndex,
        p.active123bo!.direction,
        p.isFingerPattern,
        p.wickSweepPenalty,
        Math.round(p.winProbEst * 10_000) / 10_000,
      ])
    expect(fptNk).toEqual(parityFixture.expectedParity.fptNk)

    const fingerOut = computePaNukida123BoTs(parityFixture.finger34)
    expect(fingerOut).toHaveLength(34)
    const bo = fingerOut[33]
    expect(bo.active123bo).not.toBeNull()
    expect(bo.active123bo?.direction).toBe('long')
    expect(bo.isFingerPattern).toBe(true)
    expect(bo.wickSweepPenalty).toBe(false)
    expect(bo.counterTrendFingerAllowed).toBe(true)
    expect(bo.internalFactorBits).toBe(parityFixture.expectedParity.finger33.inBits)
    expect(bo.externalFactorBits).toBe(parityFixture.expectedParity.finger33.exBits)
    expect(bo.roomToOppR).toBeCloseTo(parityFixture.expectedParity.finger33.room, 5)
    expect(bo.winProbEst).toBeCloseTo(parityFixture.expectedParity.finger33.prob, 5)
  })

  it('dampens Z50_Safe under microscopic dead-amplitude bars (< 60)', () => {
    const deadBars = Array.from({ length: 60 }, (_, i) => ({
      timestamp: 1_700_000_000_000 + i * 86_400_000,
      open: 10,
      high: 10 + 0.001 * ((i % 3) + 1),
      low: 9.999,
      close: 10 + 0.001 * ((i % 3) + 1),
      volume: 500,
    }))
    const out = computeQmvBlackboxProxyV2(deadBars, 1.15)
    expect(out).toHaveLength(60)
    for (let i = 20; i < 60; i++) {
      expect(out[i].z50Safe ?? 50).toBeLessThan(60)
    }
  })

  it('masks real identity when computing Co-Pilot on a Blind Drill alias', () => {
    const blindRes = webFallbackApi.computeQmvPaCopilot('MÃ ẨN #8899', '1D')
    expect(blindRes.blindMasked).toBe(true)
    expect(blindRes.ticker).toBe('MÃ ẨN #8899')
    expect(blindRes.diagnosis?.paMedio.impKeylevel).not.toBeNull()
  })

  it('computes M3 Top-Down 9-Ball Rotation, Exposure Ceiling, and Bo Cung filtering', () => {
    const res = webFallbackApi.runScreener({
      exchangeFilter: 'ALL_VN',
      hideBoCung: true,
    })
    expect(res.totalCatalogSignals).toBe(135)
    expect(res.marketBreadthBb?.exposureCode).toBe('3/3')
    expect(res.nineBallRotation?.cells).toHaveLength(9)
    expect(res.nineBallRotation?.pennyCell.cellId).toBe('PENNY_UNDER_10K')
    expect(res.rows.every((r) => !r.isBoCung)).toBe(true)

    const cellFiltered = webFallbackApi.runScreener({
      exchangeFilter: 'ALL_VN',
      sectorGroupFilter: 'GROUP_1',
      moneyTierFilter: 'DT1',
      hideBoCung: false,
    })
    expect(cellFiltered.nineBallRotation?.cells).toHaveLength(9)
    expect(cellFiltered.rows.every((r) => r.qmvSectorGroup === 'GROUP_1' && r.moneyTier === 'DT1')).toBe(true)
  })

  it('supports M4 Unified S1..S11 Playbooks, MFE Optimal R, Ablation, and 6-Part Inventory', () => {
    const bt = webFallbackApi.runBacktest({
      ticker: 'HOSE:FPT',
      interval: '1D',
      preset: 'pa_s10_tam_hop',
      direction: 'long',
      initialCash: 500_000_000,
      commissionBps: 15,
      taxSellBps: 10,
      slippageBps: 5,
      lotStep: 100,
      positionSizePct: 95,
      minPretradeRr: 1.0,
      setupTimeStopBars: 4,
      cutHalfRescueOnSupportBreak: true,
      medioKeylevelTrailing: true,
    })
    expect(bt.presetLabel).toContain('Tam Hợp S10')
    expect(bt.mfeOptimalR?.rows).toHaveLength(9)
    expect(bt.mfeOptimalR?.optimalTargetR).toBeGreaterThan(1.0)

    const abl = webFallbackApi.runStrategyAblation({
      ticker: 'HOSE:FPT',
      interval: '1D',
      preset: 'qmv_s7',
      direction: 'long',
      initialCash: 500_000_000,
      commissionBps: 15,
      taxSellBps: 10,
      slippageBps: 5,
      lotStep: 100,
      positionSizePct: 95,
    })
    expect(abl.variants).toHaveLength(5)
    expect(abl.variants[0].variantId).toBe('FULL')

    const six = webFallbackApi.runSixPartInventory({
      ticker: 'HOSE:FPT',
      initialShares: 6000,
      corePartsOf6: 4,
    })
    expect(six.coreShares).toBe(4000)
    expect(six.rotatingShares).toBe(2000)
    expect(six.finalSharesHeld).toBe(6000)
  })

  it('supports M5 3-tranche 1/3 Trade Planner, RR > 1.0 gate, and Trading Dojo scorecard', () => {
    const goodPlan = webFallbackApi.computeTradePlan({
      ticker: 'HOSE:FPT',
      side: 'LONG',
      accountEquity: 500_000_000,
      availableCash: 500_000_000,
      riskPct: 1.5,
      entryPrice: 120_000,
      stopLoss: 114_000,
      targetPrice: 138_000,
    })
    expect(goodPlan.rrGatePassed).toBe(true)
    expect(goodPlan.trancheTickets).toHaveLength(3)
    const sumLots = goodPlan.trancheTickets.reduce((s, t) => s + t.quantity, 0)
    expect(sumLots).toBe(goodPlan.plannedQuantity)

    const badRrPlan = webFallbackApi.computeTradePlan({
      ticker: 'HOSE:FPT',
      side: 'LONG',
      accountEquity: 500_000_000,
      availableCash: 500_000_000,
      riskPct: 1.5,
      entryPrice: 120_000,
      stopLoss: 110_000,
      targetPrice: 126_000,
    })
    expect(badRrPlan.rrGatePassed).toBe(false)
    expect(badRrPlan.warnings.length).toBeGreaterThan(0)

    const themes = webFallbackApi.listDojoThemes()
    expect(themes.length).toBeGreaterThanOrEqual(5)
    const card = webFallbackApi.evaluateDojoScorecard()
    expect(card.totalScore100).toBeGreaterThanOrEqual(80)
  })

  it('maintains TS == Rust parity on Vietnam white-bid floor-lock VPA (incl. pre-2013 ±5% HOSE limit) and Stage-B flat base cycle', () => {
    // 1. Pre-2013 HOSE ±5% regime (`2012-08-22`): -4.8% pinned bar with dried matched volume
    //    MUST classify as DistOnWayDown (-2), NEVER TietCung2A2 (+2) or CanCungExhaust (+1)!
    const ts2012Base = Date.UTC(2012, 6, 2)
    const bars2012 = Array.from({ length: 35 }, (_, i) => {
      const p = 20_000 + i * 150
      return {
        timestamp: ts2012Base + i * 86_400_000,
        open: p - 80,
        high: p + 140,
        low: p - 120,
        close: p,
        volume: 1_200_000,
      }
    })
    const prevClose = bars2012[bars2012.length - 1].close
    const floor2012 = Math.round(prevClose * 0.952) // -4.8% under pre-2013 ±5% HOSE band
    bars2012.push({
      timestamp: Date.UTC(2012, 7, 22),
      open: floor2012,
      high: floor2012,
      low: floor2012,
      close: floor2012,
      volume: 60_000,
    })
    const vpa2012 = computeQmvMergedVpaTs(bars2012, 0.07)
    const lastVpa = vpa2012[vpa2012.length - 1]
    expect(lastVpa.vpaState).toBe('dist_on_way_down')
    expect(lastVpa.vpaState).not.toBe('tiet_cung_2a2')
    expect(lastVpa.vpaState).not.toBe('can_cung_exhaust')

    // 2. Tight 80-bar flat Stage-B base without prior >= +38% runup must NOT be misclassified as Node 5 Distribution
    const ts2024Base = Date.UTC(2024, 0, 2)
    const flatBars = Array.from({ length: 80 }, (_, i) => {
      const c = 30_000 + ((i % 5) - 2) * 80
      return {
        timestamp: ts2024Base + i * 86_400_000,
        open: c - 60,
        high: c + 120,
        low: c - 120,
        close: c,
        volume: 1_500_000 + (i % 7) * 250_000,
      }
    })
    const cycOut = qmvSmartMoneyCycleIndicator.calc(flatBars as never, {} as never) as Array<{
      node?: number
    }>
    expect(cycOut).toHaveLength(80)
    expect(cycOut[79].node).not.toBe(5)
  })
})
