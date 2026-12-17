import React from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { describe, expect, it } from 'vitest'
import { webFallbackApi } from '../api/webFallback'
import { computeSumiNativeBbV41Ts } from '../chart/indicators/qmvPaUnifiedIndicators'
import { emitLiveBarPulse, subscribeLiveBarPulse, type LiveBarPulsePayload } from '../chart/liveBarPulseBus'
import { QmvPaCopilotPanel } from '../components/QmvPaCopilotPanel'
import { SumiAgentDrawer } from '../components/SumiAgentDrawer'
import { AutonomousInspectorTab } from '../components/dock/AutonomousInspectorTab'
import {
  StockScreenerTab,
  clearPhase4WeakRs20OverrideForRuleB5,
  computeHasAnyActiveScreenerFilter,
  isTacticalPhase4,
  isYumekoPracticalBasketFilter,
  reconcilePhase4WeakRs20Override,
  resolveEffectivePhase4WeakRs20Lock,
  resolveYumekoPracticalPluginVisible,
  type ScreenerActiveFilterCheckInput,
} from '../components/dock/StockScreenerTab'
import { StrategyTesterTab } from '../components/dock/StrategyTesterTab'
import type { MarketTacticalPhaseSnapshotDto } from '../types/market'
import parityFixture from './fixtures/realOhlcvParityFixture.json'

describe('Sumi v4.0.0 Phase 4 — Sumi Native BB v4.1, 2-Step Screener, Slot Gearbox & Primary Pillar UI', () => {
  it('computeSumiNativeBbV41Ts maintains 30-cut causal prefix invariance, supply dry-up, RS20 bonus & MPICP >= 82 FOMO veto', () => {
    const full = computeSumiNativeBbV41Ts(parityFixture.fpt120).bars
    expect(full).toHaveLength(120)

    for (const cut of [55, 80, 108]) {
      const prefix = computeSumiNativeBbV41Ts(parityFixture.fpt120.slice(0, cut + 1)).bars
      expect(prefix).toHaveLength(cut + 1)
      for (let t = 0; t <= cut; t++) {
        expect(prefix[t].tmc).toBeCloseTo(full[t].tmc, 9)
        expect(prefix[t].em03).toBeCloseTo(full[t].em03, 9)
        expect(prefix[t].mpicpV4).toBeCloseTo(full[t].mpicpV4, 9)
        expect(prefix[t].tieBreakerPriorityScore).toBeCloseTo(full[t].tieBreakerPriorityScore, 9)
        expect(prefix[t].bbStatus).toBe(full[t].bbStatus)
      }
    }

    // Construct steady institutional accumulation + parabolic retail FOMO blow-off tail
    const day0 = Date.UTC(2024, 0, 2)
    const bars = Array.from({ length: 75 }, (_, i) => {
      const base = i < 65 ? 30_000 + i * 160 : 40_400 + (i - 64) * 2_400
      const isDryUpBar = i === 58
      const isFomoTail = i >= 65
      return {
        timestamp: day0 + i * 86_400_000,
        open: isDryUpBar ? base - 80 : base - 150,
        high: isFomoTail ? base + 550 : base + 220,
        low: isDryUpBar ? base - 90 : base - 180,
        close: isFomoTail ? base + 520 : isDryUpBar ? base + 140 : base + 90,
        volume: isFomoTail ? 6_500_000 : isDryUpBar ? 380_000 : 1_400_000,
      }
    })
    const vniFlat = Array.from({ length: 75 }, (_, i) => ({
      timestamp: day0 + i * 86_400_000,
      open: 1200,
      high: 1204,
      low: 1197,
      close: 1200,
      volume: 600_000_000,
    }))

    const evalV4 = computeSumiNativeBbV41Ts(bars, bars, vniFlat).bars
    expect(evalV4).toHaveLength(75)
    expect(evalV4[58].hasUnadjustedBar).toBe(true)
    expect(evalV4[58].rs20VsVnindexPct).toBeGreaterThan(0)
    expect(evalV4[58].tieBreakerPriorityScore).toBeGreaterThan(50)

    const tail = evalV4[74]
    expect(tail.mpicpV4).toBeGreaterThanOrEqual(82)
    expect(tail.retailFomoVeto).toBe(true)
    expect(tail.passesTier1FlowGate).toBe(false)
  })

  it('StrategyTesterTab defaults to sumi_v4_pa_vp_vpa, groups primary/reference/archived playbooks, and labels S3 Holdout honestly', () => {
    const html = renderToStaticMarkup(React.createElement(StrategyTesterTab))
    expect(html).toContain('Trụ cột Chủ lực Sumi v4 (Đã kiểm chứng 7/7 Cổng 2010–2026)')
    expect(html).toContain('sumi_v4_pa_vp_vpa')
    expect(html).toContain('Tham chiếu Chuyên biệt &amp; Tự thiết kế')
    expect(html).toContain('Trễ sóng Holdout 25–26')
    expect(html).toContain('Lưu trữ / Đối chứng Lịch sử (Không khuyến nghị giao dịch chính)')

    const bt = webFallbackApi.runBacktest({
      ticker: 'HOSE:FPT',
      interval: '1D',
      preset: 'sumi_v4_pa_vp_vpa',
      direction: 'long',
      initialCash: 500_000_000,
      commissionBps: 15,
      taxSellBps: 10,
      slippageBps: 5,
      lotStep: 100,
      positionSizePct: 95,
    })
    expect(bt.presetLabel).toContain('Sumi v4 Chủ Lực')
  })

  it('StockScreenerTab & webFallbackApi expose 2-Step QMV roles, 0/2/4/6 Slot Gearbox, and BB v4.1 Priority Score column', () => {
    const catalog = webFallbackApi.getSignalCatalog()
    expect(catalog.every((s) => Boolean(s.qmvRole))).toBe(true)
    expect(catalog.some((s) => s.qmvRole === 'deprecated_anti_pattern')).toBe(true)

    const res = webFallbackApi.runScreener({
      exchangeFilter: 'ALL_VN',
      hideBoCung: true,
      onlyTier1FlowPass: true,
    })
    expect(res.recommendedMaxSlots).toBe(4)
    expect(res.slotNavPct).toBe(12.5)
    expect(res.rows.length).toBeGreaterThan(0)
    expect(res.rows.every((r) => r.tier1FlowGatePass)).toBe(true)

    const screenerHtml = renderToStaticMarkup(React.createElement(StockScreenerTab))
    expect(screenerHtml).toContain('Phễu 2 Bước Sumi v4')
    expect(screenerHtml).toContain('Điểm Ưu Tiên Vốn (BB v4.1 0–100)')
    expect(screenerHtml).toContain('Hiện 13 TH Nhiễu')
    // Plugin 3 Rổ QMV auto-hides 100% when Yumeko is absent (`yumekoBaskets == null`, `yumekoDbDetected == false`)
    expect(screenerHtml).not.toContain('💼 Danh mục hiện tại')
    expect(screenerHtml).not.toContain('⭐ Cơ hội Screener QMV')
    expect(screenerHtml).not.toContain('💡 Cơ hội Ideals QMV')
    expect(screenerHtml).not.toContain('QMV TMC')

    expect(resolveYumekoPracticalPluginVisible(null, false, false)).toBe(false)
    expect(resolveYumekoPracticalPluginVisible({ yumekoBaskets: null }, true, false)).toBe(false)
    const sampleBaskets = {
      asOf: '2026-12-15',
      portfolioSymbols: ['FPT'],
      screenerSymbols: ['ACB', 'TCB'],
      idealsSymbols: ['HPG'],
    }
    expect(resolveYumekoPracticalPluginVisible({ yumekoBaskets: sampleBaskets }, false, false)).toBe(true)
    expect(resolveYumekoPracticalPluginVisible({ yumekoBaskets: sampleBaskets }, true, true)).toBe(false)
    expect(isYumekoPracticalBasketFilter('QMV_PORTFOLIO')).toBe(true)
    expect(isYumekoPracticalBasketFilter('QMV_SCREENER')).toBe(true)
    expect(isYumekoPracticalBasketFilter('QMV_IDEALS')).toBe(true)
    expect(isYumekoPracticalBasketFilter('ALL_VN')).toBe(false)
  })

  it('QmvPaCopilotPanel renders 2-Question Sumi v4 flow and Sumi v4 overlay quick-toggle button', () => {
    const copilot = webFallbackApi.computeQmvPaCopilot('HOSE:FPT', '1D')
    expect(copilot.blackboxProvenance).toBe('sumi_native_bb_v41')
    expect(copilot.diagnosis?.sumiV4TwoStep?.tier1OverallPass).toBe(true)
    expect(copilot.diagnosis?.sumiV4TwoStep?.legARetestReady).toBe(true)

    const copilotHtml = renderToStaticMarkup(React.createElement(QmvPaCopilotPanel))
    expect(copilotHtml).toContain('Sumi v4 Co-Pilot · Phễu 2 Bước')
    expect(copilotHtml).toContain('Lớp Phủ Sumi v4 (Flip-Zone + VP60 + VPA + BB v4.1)')
  })

  it('QMV Rule B5 clears Phase 4 RS20 < 0 lock, keeps clear button active while Phase 4 lock is on, and auto-resets override when leaving Phase 4', () => {
    const mkPhase = (
      phaseNumber: number,
      phaseCode: string,
      lockWeakRs20Default: boolean,
    ): MarketTacticalPhaseSnapshotDto => ({
      phase: phaseCode,
      phaseCode,
      phaseNumber,
      phaseLabelVi: `Pha ${phaseNumber}`,
      gearboxMaxSlots: phaseNumber === 4 ? 2 : 4,
      recommendedMaxSlots: phaseNumber === 4 ? 2 : 4,
      slotNavPct: 12.5,
      vniAboveSma50: phaseNumber !== 5,
      pitBreadthAboveSma50Pct: phaseNumber === 4 ? 38 : 62,
      dt1InflowPct: 55,
      indexBreadthDivergence: phaseNumber === 4,
      guardChangeRedAlert: false,
      postDistributionBullTrap: false,
      lockWeakRs20Default,
      derivativesS11Stance: 'SELECTIVE_T0',
      priorityPlaybooks: ['sumi_v4_pa_vp_vpa'],
      tacticalGuidanceVi: 'Test',
      tacticalGuardrailsVi: [],
    })

    const phase4 = mkPhase(4, 'phase4_narrow_pillar_sideway', true)
    const phase4Upper = mkPhase(4, 'PHASE_4_NARROW_PILLAR_SIDEWAY', true)
    const phase2 = mkPhase(2, 'phase2_selective_expansion', false)
    const phase5 = mkPhase(5, 'phase5_distribution_downtrend', false)

    expect(isTacticalPhase4(phase4)).toBe(true)
    expect(isTacticalPhase4(phase4Upper)).toBe(true)
    expect(isTacticalPhase4(phase2)).toBe(false)
    expect(isTacticalPhase4(phase5)).toBe(false)
    expect(isTacticalPhase4(null)).toBe(false)

    const clearedManualFilters: ScreenerActiveFilterCheckInput = {
      defaultLiq50k: false,
      hideBoCung: false,
      onlySafeAntiDelisting: false,
      onlyU6QualityPass: false,
      onlyU3LeaderPass: false,
      effLockPhase4WeakRs20: resolveEffectivePhase4WeakRs20Lock(null, phase4),
      v4PresetMode: 'none',
      moneyTierFilter: '',
      selectedSignalsCount: 0,
      sectorGroupFilter: '',
      sectorFilter: '',
      priceTierFilter: '',
      regimeFilter: '',
      minRsi: '',
      maxRsi: '',
      minRvol: '',
      minChangePct: '',
      macdFilter: 'all',
      minHealthScore: '',
      weeklyRegimeFilter: '',
      enableMtf1h: false,
      maxPe: '',
      maxPb: '',
      minRoe: '',
      onlyMoneyInToday: false,
      minQmvTmc: '',
    }

    // 1. Default Phase 4 (`override = null`) locks weak RS20 < 0 and MUST keep `hasAnyActiveFilter === true`
    expect(clearedManualFilters.effLockPhase4WeakRs20).toBe(true)
    expect(computeHasAnyActiveScreenerFilter(clearedManualFilters)).toBe(true)

    // 2. Clicking QMV Rule B5 sets `phase4WeakRs20Override = false` in Phase 4 (or while `tacticalPhase` is still loading `null`),
    //    turning `effLockPhase4WeakRs20` and `hasAnyActiveFilter` to `false`, while keeping `null` in non-Phase-4 regimes (avoiding double scans)!
    expect(clearPhase4WeakRs20OverrideForRuleB5(phase4)).toBe(false)
    expect(clearPhase4WeakRs20OverrideForRuleB5(null)).toBe(false)
    expect(clearPhase4WeakRs20OverrideForRuleB5(phase2)).toBeNull()
    expect(clearPhase4WeakRs20OverrideForRuleB5(phase5)).toBeNull()
    let override: boolean | null = clearPhase4WeakRs20OverrideForRuleB5(phase4)
    expect(reconcilePhase4WeakRs20Override(override, null)).toBe(false)
    override = reconcilePhase4WeakRs20Override(override, phase4)
    expect(override).toBe(false)
    const afterRuleB5 = resolveEffectivePhase4WeakRs20Lock(override, phase4)
    expect(afterRuleB5).toBe(false)
    expect(
      computeHasAnyActiveScreenerFilter({
        ...clearedManualFilters,
        effLockPhase4WeakRs20: afterRuleB5,
      }),
    ).toBe(false)

    // 3. Leaving Phase 4 (`phase4 -> phase2` or `phase5`) automatically resets `override` (both `false` and `true`) back to `null`!
    expect(reconcilePhase4WeakRs20Override(false, phase2)).toBeNull()
    expect(reconcilePhase4WeakRs20Override(true, phase2)).toBeNull()
    expect(reconcilePhase4WeakRs20Override(true, phase5)).toBeNull()
    expect(resolveEffectivePhase4WeakRs20Lock(true, phase2)).toBe(false)

    // 4. After auto-reset to `null`, re-entering Phase 4 later re-arms `lockWeakRs20Default = true` cleanly
    const resetOverride = reconcilePhase4WeakRs20Override(false, phase2)
    expect(resolveEffectivePhase4WeakRs20Lock(resetOverride, phase4)).toBe(true)

    const inspectorHtml = renderToStaticMarkup(React.createElement(AutonomousInspectorTab))
    expect(inspectorHtml.length).toBeGreaterThan(100)
  })

  it('liveBarPulseBus delivers typed intra-bar and new-bar pulses and unsubscribes cleanly, while HUD panels enforce >=11px readability floor', () => {
    const received: LiveBarPulsePayload[] = []
    const unsub = subscribeLiveBarPulse((p) => received.push(p))
    emitLiveBarPulse({
      slotId: 'pane-1',
      ticker: 'HOSE:FPT',
      interval: '1D',
      timestamp: 1_765_929_600_000,
      close: 142_500,
      isNewBar: false,
    })
    emitLiveBarPulse({
      slotId: 'pane-1',
      ticker: 'HOSE:FPT',
      interval: '1D',
      timestamp: 1_766_016_000_000,
      close: 144_200,
      isNewBar: true,
    })
    unsub()
    emitLiveBarPulse({
      slotId: 'pane-1',
      ticker: 'HOSE:FPT',
      interval: '1D',
      timestamp: 1_766_102_400_000,
      close: 145_000,
      isNewBar: true,
    })

    expect(received).toHaveLength(2)
    expect(received[0].isNewBar).toBe(false)
    expect(received[1].isNewBar).toBe(true)
    expect(received[1].close).toBe(144_200)

    const copilotHtml = renderToStaticMarkup(React.createElement(QmvPaCopilotPanel))
    const drawerHtml = renderToStaticMarkup(React.createElement(SumiAgentDrawer, { embeddedInCompanion: true }))
    expect(copilotHtml).not.toMatch(/text-\[(?:8|8\.5|9|9\.5|10|10\.5)px\]/)
    expect(drawerHtml).not.toMatch(/text-\[(?:8|8\.5|9|9\.5|10|10\.5)px\]/)
  })
})
