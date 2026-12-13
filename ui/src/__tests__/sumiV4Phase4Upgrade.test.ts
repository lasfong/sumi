import React from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { describe, expect, it } from 'vitest'
import { webFallbackApi } from '../api/webFallback'
import { computeSumiNativeBbV41Ts } from '../chart/indicators/qmvPaUnifiedIndicators'
import { QmvPaCopilotPanel } from '../components/QmvPaCopilotPanel'
import { StockScreenerTab } from '../components/dock/StockScreenerTab'
import { StrategyTesterTab } from '../components/dock/StrategyTesterTab'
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
})
