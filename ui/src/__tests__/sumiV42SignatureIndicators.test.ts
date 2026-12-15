import { beforeEach, describe, expect, it } from 'vitest'
import type { Chart, Crosshair, Indicator, KLineData, XAxis, YAxis } from 'klinecharts'
import { INDICATOR_CATALOG, findIndicatorMeta } from '../chart/indicators/catalog'
import {
  clearQmvRealSeriesCache,
  setQmvRealSeriesCache,
} from '../chart/indicators/qmvRealIndicators'
import {
  LEGACY_FRAGMENTED_V4_OVERLAY_NAMES,
  computeCausalRollingVp60Ts,
  computeSumiV4SignatureTs,
  formatSumiV4FlowHudLabel,
  isActionableSumiV4BuySignal,
  isIntradaySameDayEodUnclosedIct,
  resolveContextAwareActionRulerTargetIndex,
  sumiV4FlowPulseIndicator,
  sumiV4PaStructureIndicator,
  type SumiV4FlowChartPt,
  type SumiV4PaChartPt,
} from '../chart/indicators/sumiV4SignatureIndicators'
import type { MarketSlotGearboxSnapshotDto, SumiV4SignatureBarPointDto } from '../types/market'

function makeExactVp60Fixture(): KLineData[] {
  const baseMs = Date.UTC(2026, 0, 5, 8, 0, 0) // 15:00 ICT
  const bars: KLineData[] = []
  for (let i = 0; i < 65; i++) {
    const ts = baseMs + i * 86_400_000
    if (i === 0) {
      // Pin 60-bar range floor at exact 20,000
      bars.push({ timestamp: ts, open: 20_100, high: 20_200, low: 20_000, close: 20_150, volume: 300_000 })
    } else if (i === 1) {
      // Pin 60-bar range ceiling at exact 23,200 -> span = 3,200 -> 32 bins of exact height 100.0
      bars.push({ timestamp: ts, open: 23_050, high: 23_200, low: 23_000, close: 23_100, volume: 300_000 })
    } else if (i >= 2 && i < 36) {
      // Dense accumulation inside bin 12 ([21,200 .. 21,300], mid = 21,250) -> POC = 21,250
      bars.push({ timestamp: ts, open: 21_220, high: 21_290, low: 21_210, close: 21_270, volume: 2_400_000 })
    } else if (i >= 36 && i < 50) {
      // Overhead HVN cluster inside bin 26 ([22,600 .. 22,700], mid = 22,650)
      bars.push({ timestamp: ts, open: 22_620, high: 22_690, low: 22_610, close: 22_660, volume: 2_100_000 })
    } else if (i >= 50 && i < 60) {
      // Moderate base shelves inside Value Area ([21,100 .. 21,400]) leaving bins 18..23 ([21,800 .. 22,400]) as thin LVN
      bars.push({ timestamp: ts, open: 21_140, high: 21_380, low: 21_120, close: 21_310, volume: 900_000 })
    } else {
      // Bar t = 60..64: close = 21,950 inside LVN bin 19, below HVN 22,650 (> 21,950 * 1.015 = 22,279.25)
      bars.push({ timestamp: ts, open: 21_450, high: 22_020, low: 21_420, close: 21_950, volume: 2_800_000 })
    }
  }
  return bars
}

function makeSyntheticDailySeries(count: number, scale = 1): KLineData[] {
  const baseMs = Date.UTC(2025, 6, 1, 8, 0, 0) // 15:00 ICT
  const out: KLineData[] = []
  for (let i = 0; i < count; i++) {
    const drift = i * 48
    const wave = ((i * 137) % 29 - 14) * 55
    const baseClose =
      i >= 45 && i < 72
        ? 24_200 + ((i % 5) - 2) * 130
        : i === 72
          ? 25_900
          : 21_500 + drift + wave
    const baseOpen = i === 72 ? baseClose - 780 : baseClose - ((i % 3) - 1) * 160
    const baseHigh = Math.max(baseOpen, baseClose) + 230
    const baseLow = Math.min(baseOpen, baseClose) - 210
    const vol =
      i === 72
        ? 3_800_000
        : i === 74 || i === 75
          ? 420_000
          : 1_250_000 + ((i * 97) % 17) * 140_000
    out.push({
      timestamp: baseMs + i * 86_400_000,
      open: baseOpen * scale,
      high: baseHigh * scale,
      low: baseLow * scale,
      close: baseClose * scale,
      volume: vol / scale,
    })
  }
  return out
}

function makeMockBackendSigRow(
  timestampMs: number,
  overrides: Partial<SumiV4SignatureBarPointDto> = {},
): SumiV4SignatureBarPointDto {
  return {
    timestamp: timestampMs,
    pricePlane: 'splits_vnd',
    bbProvenance: 'qmv_real',
    bbStatus: 'TienKhoe',
    tmc: 82.4,
    tma20: 68.1,
    tma50: 55.0,
    em03: 0.42,
    em05: 0.35,
    dspiV4: 1.65,
    mpicpV4: 58.0,
    rs20VsVnindexPct: 7.8,
    priorityScore: 86.0,
    supplyDryupBull: true,
    stealthAccumulation: false,
    retailFomoVeto: false,
    tier1FlowPass: true,
    tier1OverallPass: true,
    sma50: 23_500,
    cycleNode: 2,
    flipZonePrice: 24_100,
    flipZoneTouches: 2,
    box20SupportLow: 23_800,
    box55ResistanceHigh: 25_200,
    waveTwoThirdsStop: 24_733,
    vp60Valid: true,
    vp60Val: 23_400,
    vp60Poc: 24_050,
    vp60Vah: 24_600,
    vp60InLvnOrOpenAir: true,
    vp60NextHvnAbove: 26_800,
    vp60PriorTouches20d: 1,
    buySignal: 'trigger_m3_flip_retest',
    qmvWebappSignalEquiv: 3,
    exitSignal: 'none',
    vetoReason: null,
    recommendedEntry: 24_300,
    recommendedStopLoss: 23_550,
    recommendedTargetHvn: 26_800,
    causalRrToHvn: 3.33,
    ...overrides,
  }
}

describe('Sumi v4.2 — Dual Zero-Config Signature Indicators & QMV M1/M2/M3 Unification', () => {
  beforeEach(() => {
    clearQmvRealSeriesCache()
  })

  it('matches Rust Causal Rolling VP60 within |Δ| <= 1e-12 and satisfies 30-Cut Bit-Exact Prefix Invariance under future poisoning', () => {
    const exactBars = makeExactVp60Fixture()
    const vpExact = computeCausalRollingVp60Ts(exactBars)
    expect(vpExact[29].valid).toBe(false)
    expect(vpExact[60].valid).toBe(true)
    expect(Math.abs(vpExact[60].pocPrice - 21_250)).toBeLessThanOrEqual(1e-12)
    expect(vpExact[60].inLvnOrOpenAir).toBe(true)
    expect(vpExact[60].nextHvnAbove).not.toBeNull()
    expect(Math.abs((vpExact[60].nextHvnAbove ?? 0) - 22_650)).toBeLessThanOrEqual(1e-12)
    expect(vpExact[60].vahPrice).toBeGreaterThanOrEqual(vpExact[60].pocPrice)
    expect(vpExact[60].valPrice).toBeLessThanOrEqual(vpExact[60].pocPrice)

    // 30-Cut Bit-Exact Prefix Invariance on both `computeCausalRollingVp60Ts` & `computeSumiV4SignatureTs`
    const n = 110
    const fullBars = makeSyntheticDailySeries(n)
    const fullVp = computeCausalRollingVp60Ts(fullBars)
    const fullSig = computeSumiV4SignatureTs(fullBars, {
      ticker: 'HOSE:FPT',
      interval: '1D',
    })

    for (let cut = 0; cut < 30; cut++) {
      const k = 30 + Math.floor((cut * (n - 31)) / 29)

      // Also verify that mutating future bars > k (including sub-500 quote-scale poison) before slicing cannot leak
      const poisonedCopy = fullBars.map((b, idx) =>
        idx <= k
          ? { ...b }
          : {
              timestamp: b.timestamp,
              open: 0.05,
              high: 999_999,
              low: 0.01,
              close: 0.05,
              volume: 999_999_999,
            },
      )
      const cutSlice = poisonedCopy.slice(0, k + 1)
      const prefVp = computeCausalRollingVp60Ts(cutSlice)
      const prefSig = computeSumiV4SignatureTs(cutSlice, {
        ticker: 'HOSE:FPT',
        interval: '1D',
      })

      expect(Math.abs(prefVp[k].pocPrice - fullVp[k].pocPrice)).toBeLessThanOrEqual(1e-12)
      expect(Math.abs(prefVp[k].vahPrice - fullVp[k].vahPrice)).toBeLessThanOrEqual(1e-12)
      expect(Math.abs(prefVp[k].valPrice - fullVp[k].valPrice)).toBeLessThanOrEqual(1e-12)
      expect(prefVp[k].nextHvnAbove).toBe(fullVp[k].nextHvnAbove)
      expect(prefSig[k]).toEqual(fullSig[k])
    }
  })

  it('maintains 100% Y-axis price plane alignment across Unadjusted vs Splits (2.5x pre-split) even when backend cache holds Splits 1D rows', () => {
    const splitsBars = makeSyntheticDailySeries(90, 1.0)
    const unadjBars = makeSyntheticDailySeries(90, 2.5) // 2.5x pre-split VND plane

    // Populate backend 1D cache on Splits scale (`24,000 VND`) with `qmv_real` flow provenance
    setQmvRealSeriesCache('HOSE:FPT', {
      symbol: 'FPT',
      asOf: null,
      sourceProvenance: 'qmv_real',
      isProviderProprietary: true,
      stockBb: [],
      nativeBbV41: [],
      activeMoney: [],
      foreignFlow: [],
      sumiV4Signature: splitsBars.map((b) => makeMockBackendSigRow(b.timestamp)),
    })

    const sigSplits = computeSumiV4SignatureTs(splitsBars, { ticker: 'HOSE:FPT', interval: '1D' })
    const sigUnadj = computeSumiV4SignatureTs(unadjBars, { ticker: 'HOSE:FPT', interval: '1D' })

    const lastS = sigSplits[sigSplits.length - 1]
    const lastU = sigUnadj[sigUnadj.length - 1]

    // Both inherit `qmv_real` money-box flow from backend cache
    expect(lastS.bbProvenance).toBe('qmv_real')
    expect(lastU.bbProvenance).toBe('qmv_real')
    expect(lastU.tmc).toBe(82.4)

    // Every single Y-axis price coordinate scales by exact 2.5x (zero mixed-plane distortion!)
    expect(Math.abs((lastU.sma50 ?? 0) / (lastS.sma50 ?? 1) - 2.5)).toBeLessThanOrEqual(1e-12)
    expect(Math.abs((lastU.vp60Poc ?? 0) / (lastS.vp60Poc ?? 1) - 2.5)).toBeLessThanOrEqual(1e-12)
    expect(Math.abs((lastU.vp60Vah ?? 0) / (lastS.vp60Vah ?? 1) - 2.5)).toBeLessThanOrEqual(1e-12)
    expect(Math.abs((lastU.vp60Val ?? 0) / (lastS.vp60Val ?? 1) - 2.5)).toBeLessThanOrEqual(1e-12)
    expect(Math.abs(lastU.recommendedEntry / lastS.recommendedEntry - 2.5)).toBeLessThanOrEqual(1e-12)
    expect(
      Math.abs((lastU.recommendedStopLoss ?? 0) / (lastS.recommendedStopLoss ?? 1) - 2.5),
    ).toBeLessThanOrEqual(1e-12)
    if (lastS.flipZone !== undefined && lastU.flipZone !== undefined) {
      expect(Math.abs(lastU.flipZone / lastS.flipZone - 2.5)).toBeLessThanOrEqual(1e-12)
    }
  })

  it('enforces Intraday (< 1D) Anti-Peek Firewall before 15:00 ICT so 10:00 / 14:30 ICT bars never peek same-day EOD Blackbox', () => {
    // Prior day 2026-06-12 15:00 ICT (08:00 UTC) vs current day 2026-06-15
    const prevDayEodMs = Date.UTC(2026, 5, 12, 8, 0, 0)
    const sameDay1000IctMs = Date.UTC(2026, 5, 15, 3, 0, 0) // 10:00 ICT
    const sameDay1430IctMs = Date.UTC(2026, 5, 15, 7, 30, 0) // 14:30 ICT
    const sameDay1500IctMs = Date.UTC(2026, 5, 15, 8, 0, 0) // 15:00 ICT (ATC closed)

    expect(isIntradaySameDayEodUnclosedIct(sameDay1000IctMs, '1h')).toBe(true)
    expect(isIntradaySameDayEodUnclosedIct(sameDay1430IctMs, '30m')).toBe(true)
    expect(isIntradaySameDayEodUnclosedIct(sameDay1500IctMs, '1h')).toBe(false)
    expect(isIntradaySameDayEodUnclosedIct(sameDay1000IctMs, '1D')).toBe(false)

    setQmvRealSeriesCache('HOSE:SSI', {
      symbol: 'SSI',
      asOf: null,
      sourceProvenance: 'qmv_real',
      isProviderProprietary: true,
      stockBb: [],
      nativeBbV41: [],
      activeMoney: [],
      foreignFlow: [],
      sumiV4Signature: [
        makeMockBackendSigRow(prevDayEodMs, {
          tmc: 61.5,
          mpicpV4: 54,
          retailFomoVeto: false,
        }),
        makeMockBackendSigRow(sameDay1500IctMs, {
          tmc: 95.2,
          mpicpV4: 89,
          retailFomoVeto: true,
        }),
      ],
    })

    const intradayBars: KLineData[] = [
      { timestamp: prevDayEodMs, open: 34_000, high: 34_400, low: 33_900, close: 34_200, volume: 900_000 },
      { timestamp: sameDay1000IctMs, open: 34_200, high: 34_500, low: 34_100, close: 34_450, volume: 650_000 },
      { timestamp: sameDay1430IctMs, open: 34_450, high: 34_700, low: 34_350, close: 34_600, volume: 710_000 },
      { timestamp: sameDay1500IctMs, open: 34_600, high: 34_800, low: 34_500, close: 34_750, volume: 820_000 },
    ]

    const res1h = computeSumiV4SignatureTs(intradayBars, { ticker: 'HOSE:SSI', interval: '1h' })
    // 10:00 ICT & 14:30 ICT MUST strictly join 2026-06-12 (tmc = 61.5, no FOMO peek)
    expect(res1h[1].tmc).toBe(61.5)
    expect(res1h[1].retailFomoVeto).toBe(false)
    expect(res1h[2].tmc).toBe(61.5)
    expect(res1h[2].retailFomoVeto).toBe(false)
    // Only >= 15:00 ICT unlocks 2026-06-15 EOD join
    expect(res1h[3].tmc).toBe(95.2)
    expect(res1h[3].retailFomoVeto).toBe(true)
  })

  it('verifies Decisions 1A, 2A, 3A, 4A, Blind-Drill Zero-Spoiler HUD, and 4-Grid Multi-Symbol Isolation', () => {
    // Decision 2A: Zero-Config dual indicators registered + all 5 legacy overlays + Nukida 123BO preserved
    const sigPaMeta = findIndicatorMeta('SUMI_V4_PA_STRUCTURE')
    const sigFlowMeta = findIndicatorMeta('SUMI_V4_FLOW_PULSE')
    expect(sigPaMeta?.defaultParams).toEqual([])
    expect(sigPaMeta?.isMain).toBe(true)
    expect(sigFlowMeta?.defaultParams).toEqual([])
    expect(sigFlowMeta?.isMain).toBe(false)
    for (const legacyName of [...LEGACY_FRAGMENTED_V4_OVERLAY_NAMES, 'PA_NUKIDA_123BO']) {
      expect(INDICATOR_CATALOG.some((item) => item.name === legacyName)).toBe(true)
    }

    // Decision 1A: M1 is watch-only (never actionable Full-Slot entry, never triggers Action Ruler)
    expect(isActionableSumiV4BuySignal('watch_m1_support')).toBe(false)
    expect(isActionableSumiV4BuySignal('trigger_m2_breakout_lvn')).toBe(true)
    expect(isActionableSumiV4BuySignal('trigger_m3_flip_retest')).toBe(true)

    // Decision 3A: Context-Aware Action Ruler
    const quietPts = Array.from({ length: 20 }, (_, i) => ({
      buySignal: i === 19 ? 'watch_m1_support' : i === 8 ? 'trigger_m2_breakout_lvn' : 'none',
    }))
    // Quiet (> 5 bars since bar 8 M2, M1 on bar 19 is NOT actionable, not in portfolio) -> null
    expect(resolveContextAwareActionRulerTargetIndex(quietPts, undefined, false)).toBeNull()
    // Hovering historical M2 at index 8 -> historical_hover at index 8
    expect(resolveContextAwareActionRulerTargetIndex(quietPts, 8, false)).toEqual({
      targetIndex: 8,
      mode: 'historical_hover',
    })
    // Held in Portfolio / Trade Plan -> active_context at latest bar (19)
    expect(resolveContextAwareActionRulerTargetIndex(quietPts, undefined, true)).toEqual({
      targetIndex: 19,
      mode: 'active_context',
    })
    // Recent M3 within <= 5 bars (index 17 of 20) -> active_context at index 17
    const recentM3Pts = quietPts.map((p, idx) =>
      idx === 17 ? { buySignal: 'trigger_m3_flip_retest' } : p,
    )
    expect(resolveContextAwareActionRulerTargetIndex(recentM3Pts, undefined, false)).toEqual({
      targetIndex: 17,
      mode: 'active_context',
    })

    // Decision 4A: Tooltip explicitly bridges M2 -> QMV Signal 4 and M3 -> QMV Signal 3
    const bars = makeSyntheticDailySeries(65)
    const calcRes = sumiV4PaStructureIndicator.calc(bars, {
      extendData: { ticker: 'HOSE:FPT', interval: '1D' },
    } as unknown as Indicator<SumiV4PaChartPt>) as SumiV4PaChartPt[]
    calcRes[60] = { ...calcRes[60], buySignal: 'trigger_m2_breakout_lvn', qmvWebappSignalEquiv: 4 }
    calcRes[61] = { ...calcRes[61], buySignal: 'trigger_m3_flip_retest', qmvWebappSignalEquiv: 3 }

    const mockInd = {
      id: 'ind_v4_pa',
      name: 'SUMI_V4_PA_STRUCTURE',
      paneId: 'candle_pane',
      result: calcRes,
      extendData: { ticker: 'HOSE:FPT', interval: '1D' },
      styles: null,
    } as unknown as Indicator<SumiV4PaChartPt>
    const mockChart = { overrideIndicator: () => true } as unknown as Chart
    const dummyBounding = { width: 800, height: 420, left: 0, right: 800, top: 0, bottom: 420 }

    const tipM2 = sumiV4PaStructureIndicator.createTooltipDataSource!({
      chart: mockChart,
      indicator: mockInd,
      bounding: dummyBounding,
      crosshair: { dataIndex: 60 } as Crosshair,
      xAxis: {} as XAxis,
      yAxis: {} as YAxis,
    })
    expect(JSON.stringify(tipM2.legends)).toContain('M2 · Vượt Cản LVN (Tương ứng QMV Signal 4)')

    const tipM3 = sumiV4PaStructureIndicator.createTooltipDataSource!({
      chart: mockChart,
      indicator: mockInd,
      bounding: dummyBounding,
      crosshair: { dataIndex: 61 } as Crosshair,
      xAxis: {} as XAxis,
      yAxis: {} as YAxis,
    })
    expect(JSON.stringify(tipM3.legends)).toContain('M3 · Retest Tiết Cung (Tương ứng QMV Signal 3)')

    // Blind Drill Zero-Spoiler HUD + 4-Grid Compact HUD + Multi-Symbol Cache Isolation
    const mockGearbox6: MarketSlotGearboxSnapshotDto = {
      maxSlots: 6,
      slotNavPct: 12.5,
      maxEquityExposurePct: 75,
      vniAboveSma20: true,
      vniAboveSma50: true,
      vnindexRv20Pct: 11.4,
      pitBreadthAboveSma50Pct: 67.5,
      breadthIsEstimated: false,
    }
    setQmvRealSeriesCache('HOSE:FPT', {
      symbol: 'FPT',
      asOf: null,
      sourceProvenance: 'qmv_real',
      isProviderProprietary: true,
      stockBb: [],
      nativeBbV41: [],
      activeMoney: [],
      foreignFlow: [],
      marketSlotGearbox: mockGearbox6,
      sumiV4Signature: bars.map((b) => makeMockBackendSigRow(b.timestamp, { tmc: 84.0 })),
    })
    setQmvRealSeriesCache('HOSE:MWG', {
      symbol: 'MWG',
      asOf: null,
      sourceProvenance: 'sumi_native_bb_v41',
      isProviderProprietary: false,
      stockBb: [],
      nativeBbV41: [],
      activeMoney: [],
      foreignFlow: [],
      sumiV4Signature: bars.map((b) =>
        makeMockBackendSigRow(b.timestamp, {
          bbProvenance: 'sumi_native_bb_v41',
          tmc: 51.2,
          bbStatus: 'TienDuyTri',
        }),
      ),
    })

    const flowFpt = sumiV4FlowPulseIndicator.calc(bars, {
      extendData: { ticker: 'HOSE:FPT', interval: '1D' },
    } as unknown as Indicator<SumiV4FlowChartPt>) as SumiV4FlowChartPt[]
    const flowMwg = sumiV4FlowPulseIndicator.calc(bars, {
      extendData: { ticker: 'HOSE:MWG', interval: '1D' },
    } as unknown as Indicator<SumiV4FlowChartPt>) as SumiV4FlowChartPt[]
    const flowBlind = sumiV4FlowPulseIndicator.calc(bars, {
      extendData: { ticker: 'MÃ ẨN #14', interval: '1D', isBlindDrill: true },
    } as unknown as Indicator<SumiV4FlowChartPt>) as SumiV4FlowChartPt[]

    expect(flowFpt[64].tmc).toBe(84.0)
    expect(flowFpt[64].bbProvenance).toBe('qmv_real')
    expect(flowMwg[64].tmc).toBe(51.2)
    expect(flowMwg[64].bbProvenance).toBe('sumi_native_bb_v41')
    expect(flowBlind[64].bbProvenance).toBe('blind_normalized')
    expect(flowBlind[64].rs20VsVnindexPct).toBe(0)

    const fullHud = formatSumiV4FlowHudLabel(
      {
        bbProvenance: 'qmv_real',
        bbStatus: 'TienKhoe',
        priorityScore: 88,
        rs20VsVnindexPct: 7.4,
        retailFomoVeto: false,
        mpicpV4: 56,
      },
      mockGearbox6,
      { isBlind: false, isMultiPane: false, paneWidth: 960 },
    )
    expect(fullHud).toContain('🟢 BB Thật')
    expect(fullHud).toContain('6/6 Slot (75% NAV)')
    expect(fullHud).toContain('RS20: +7.4%')

    const compact4GridHud = formatSumiV4FlowHudLabel(
      {
        bbProvenance: 'qmv_real',
        bbStatus: 'TienKhoe',
        priorityScore: 88,
        rs20VsVnindexPct: 7.4,
        retailFomoVeto: false,
        mpicpV4: 56,
      },
      null,
      { isBlind: false, isMultiPane: true, paneWidth: 420 },
    )
    expect(compact4GridHud).toBe('🟢BB · Khỏe · 4/6S~ · P88')

    const blindHud = formatSumiV4FlowHudLabel(
      {
        bbProvenance: 'blind_normalized',
        bbStatus: 'TienKhoe',
        priorityScore: 76,
        rs20VsVnindexPct: 9.9,
        retailFomoVeto: false,
        mpicpV4: 52,
      },
      mockGearbox6,
      { isBlind: true, isMultiPane: false, paneWidth: 960 },
    )
    expect(blindHud).toContain('🔒 Luyện Mù 100.0')
    expect(blindHud).not.toContain('BB Thật')
    expect(blindHud).not.toContain('Hộp số TT')
    expect(blindHud).not.toContain('RS20')
  })

  it('prevents false Bo-Cung vetoes on steady blue-chips/VNINDEX, avoids 1D stale-cache flatlining, and coalesces rapid M2/M3 hover sweeps', async () => {
    // 1. Steady-volume blue-chip (`CV_30 ~ 0.12` in [0.08..0.18], non-pegged trending bars) must NOT be falsely flagged as Bo-Cung
    const baseMs = Date.UTC(2026, 2, 2, 8, 0, 0)
    const steadyBars: KLineData[] = Array.from({ length: 75 }, (_, i) => {
      const close = 80_000 + i * 420
      const open = close - 310
      const vol = 2_000_000 * (1 + ((i % 4) - 1.5) * 0.105) // CV ~ 0.117 in (0.08, 0.18), 0 pegged, 0 doji
      return {
        timestamp: baseMs + i * 86_400_000,
        open,
        high: close + 90,
        low: open - 40,
        close,
        volume: vol,
      }
    })
    const steadySig = computeSumiV4SignatureTs(steadyBars, { ticker: 'HOSE:FPT', interval: '1D' })
    expect(steadySig[74].vetoReason).not.toBe('bo_cung_manipulated')

    // Market index (`HOSE:VNINDEX`) is exempt even under ultra-flat synthetic volume (`CV = 0`)
    const flatVolBars = steadyBars.map((b) => ({ ...b, volume: 650_000_000 }))
    const vniSig = computeSumiV4SignatureTs(flatVolBars, { ticker: 'HOSE:VNINDEX', interval: '1D' })
    expect(vniSig[74].vetoReason).not.toBe('bo_cung_manipulated')

    // 2. When 1D backend cache ends 2 sessions early, newer live 1D bars fall back to `localBb` instead of flatlining `TMC`
    setQmvRealSeriesCache('HOSE:FPT', {
      symbol: 'FPT',
      asOf: null,
      sourceProvenance: 'qmv_real',
      isProviderProprietary: true,
      stockBb: [],
      nativeBbV41: [],
      activeMoney: [],
      foreignFlow: [],
      sumiV4Signature: steadyBars
        .slice(0, 73)
        .map((b) => makeMockBackendSigRow(b.timestamp, { tmc: 777.77 })),
    })
    const liveTailSig = computeSumiV4SignatureTs(steadyBars, { ticker: 'HOSE:FPT', interval: '1D' })
    expect(liveTailSig[72].tmc).toBe(777.77)
    expect(liveTailSig[73].tmc).not.toBe(777.77)
    expect(liveTailSig[74].tmc).not.toBe(777.77)
    expect(liveTailSig[73].tmc).not.toBe(liveTailSig[74].tmc)

    // 3. Rapid cursor sweep across adjacent M2 -> M3 -> non-signal + mouse-leave coalesces microtask repaints cleanly
    const sweepPts = steadySig.map((pt, idx) =>
      idx === 40
        ? ({ ...pt, buySignal: 'trigger_m2_breakout_lvn' } as SumiV4PaChartPt)
        : idx === 41
          ? ({ ...pt, buySignal: 'trigger_m3_flip_retest' } as SumiV4PaChartPt)
          : idx === 74
            ? ({ ...pt, buySignal: 'trigger_m2_breakout_lvn' } as SumiV4PaChartPt)
            : ({ ...pt, buySignal: 'none' } as SumiV4PaChartPt),
    )
    let updatePaneCalls = 0
    const mockChart = {
      updatePane: (level?: number, paneId?: string) => {
        expect(level).toBe(0)
        expect(paneId).toBe('candle_pane')
        updatePaneCalls++
      },
      overrideIndicator: () => true,
    } as unknown as Chart
    const mockInd = {
      id: 'ind_sweep_test',
      name: 'SUMI_V4_PA_STRUCTURE',
      paneId: 'candle_pane',
      result: sweepPts,
      extendData: { ticker: 'HOSE:FPT', interval: '1D' },
      styles: null,
    } as unknown as Indicator<SumiV4PaChartPt>
    const box = { width: 900, height: 420, left: 0, right: 900, top: 0, bottom: 420 }

    // Initial mount / mouse outside chart (`x` & `paneId` undefined while KLineChart sets `dataIndex = 74`) -> ZERO hover repaint!
    sumiV4PaStructureIndicator.createTooltipDataSource!({
      chart: mockChart,
      indicator: mockInd,
      bounding: box,
      crosshair: { dataIndex: 74 } as Crosshair,
      xAxis: {} as XAxis,
      yAxis: {} as YAxis,
    })
    await Promise.resolve()
    expect(updatePaneCalls).toBe(0)

    // Burst 4 cursor moves (`40 -> 41 -> 42 -> leave`) within the same synchronous frame -> coalesced to EXACTLY 1 `updatePane`!
    for (const cr of [
      { x: 220, paneId: 'candle_pane', dataIndex: 40 },
      { x: 232, paneId: 'candle_pane', dataIndex: 41 },
      { x: 244, paneId: 'candle_pane', dataIndex: 42 },
      { dataIndex: 74 },
    ]) {
      sumiV4PaStructureIndicator.createTooltipDataSource!({
        chart: mockChart,
        indicator: mockInd,
        bounding: box,
        crosshair: cr as Crosshair,
        xAxis: {} as XAxis,
        yAxis: {} as YAxis,
      })
    }
    await Promise.resolve()
    expect(updatePaneCalls).toBe(1)
  })

  it('reseeds sliding SMA20/SMA50 and computes direct 5-bar RVOL5 without floating-point subtraction drift', () => {
    expect(computeSumiV4SignatureTs([])).toEqual([])

    const baseMs = Date.UTC(2020, 0, 1, 8, 0, 0)
    const bars: KLineData[] = []
    for (let i = 0; i < 1700; i++) {
      const spike = i === 5
      const close = spike ? 1e14 : 24_500
      const vol = spike ? 1e16 : i >= 1690 && i <= 1694 ? (i === 1692 ? -500 : Number.NaN) : 1_000_000
      bars.push({
        timestamp: baseMs + i * 86_400_000,
        open: close - 50,
        high: close + 100,
        low: close - 100,
        close,
        volume: vol,
      })
    }

    const pts = computeSumiV4SignatureTs(bars, { ticker: 'HOSE:HPG', interval: '1D' })
    expect(pts).toHaveLength(1700)
    // Direct 5-bar sum eliminates giant-spike subtraction residue immediately at i = 10
    expect(pts[10].rvol5).toBe(1.0)
    // Reseed at stepsSinceReseed === 1600 (49 + 1600 = 1649) restores exact 0-ULP SMA50 after 1e14 spike
    expect(pts[1650].sma50).toBe(24_500)
    // Zero/negative/NaN 5-bar window safely defaults rvol5 to 1.0
    expect(pts[1694].rvol5).toBe(1.0)
  })
})
