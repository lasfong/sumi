import React from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { describe, expect, it, vi } from 'vitest'

vi.mock('klinecharts', () => ({
  init: vi.fn(),
  dispose: vi.fn(),
  registerIndicator: vi.fn(),
  registerOverlay: vi.fn(),
  utils: {
    formatPrecision: (v: number | string, p = 2) => Number(v).toFixed(p),
    getLinearYFromCoordinates: () => 0,
  },
}))

import { formatSumiV4FlowHudLabel } from '../chart/indicators/sumiV4SignatureIndicators'
import {
  brokerOrderLine,
  contrastingPillTextColor,
} from '../chart/overlays/tradingViewOverlays'
import { QmvPaCopilotPanel } from '../components/QmvPaCopilotPanel'
import { TopDownContextStrip } from '../components/TopDownContextStrip'
import { YumekoQmvPanel } from '../components/YumekoQmvPanel'
import {
  computeRrgLabelPlacements,
  heatTileStyle,
  resolveRrgQuadrantColors,
} from '../components/dock/MarketBreadthRrgTab'
import { PaperBrokerTab } from '../components/dock/PaperBrokerTab'
import { StockScreenerTab } from '../components/dock/StockScreenerTab'
import { CommandPaletteModal } from '../components/modals/CommandPaletteModal'
import {
  TradePlannerModal,
  resolveEffectiveComputePlanCash,
  resolveTradePlannerHydrationDefaults,
} from '../components/modals/TradePlannerModal'
import { useWorkspaceStore } from '../store/workspaceStore'
import {
  formatFundamentalProvenanceBadge,
  formatMatchedPastLossOpenSummaryVi,
  formatMistakeChipVi,
  formatWorkstationMoney,
  formatWorkstationSignedMoney,
  isBlindDrillMoneyContext,
  isSyntheticFormulaTicker,
  resolveHoldingActionTierMeta,
  timestampMsToIctYmd,
} from '../utils/vnMarket'

function hexRelativeLuminance(hex: string): number {
  const clean = hex.trim().replace(/^#/, '')
  const r = Number.parseInt(clean.slice(0, 2), 16) / 255
  const g = Number.parseInt(clean.slice(2, 4), 16) / 255
  const b = Number.parseInt(clean.slice(4, 6), 16) / 255
  const lin = (c: number) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4)
  return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

function wcagContrastRatio(hexA: string, hexB: string): number {
  const l1 = hexRelativeLuminance(hexA)
  const l2 = hexRelativeLuminance(hexB)
  const hi = Math.max(l1, l2)
  const lo = Math.min(l1, l2)
  return (hi + 0.05) / (lo + 0.05)
}

describe('Sumi v4.3.2 — QMV Workstation Ergonomics, Honest 1-Slot Trade Planner, KLine Canvas & WCAG AA Light Mode', () => {
  it('locks realShield.cashVnd honestly (including 0 VND), defaults to 12.5% 1-Slot, never blanks R:R at cash=0, and supports VN30F1! T+0', () => {
    // 1. Even when quick-launch draft passes `accountEquity = navVnd = 787.39M`, real cash `74.20M` MUST NOT be overwritten
    const equityDefaults = resolveTradePlannerHydrationDefaults({
      ticker: 'HOSE:FPT',
      draft: {
        ticker: 'HOSE:FPT',
        side: 'LONG',
        entryPrice: 132_000,
        accountEquity: 787_390_000,
      },
      realShield: {
        navVnd: 787_390_000,
        cashVnd: 74_200_000,
        maxSymbolAllocationPct: 20,
      },
      userActualCapitalVnd: null,
      brokerEquity: 500_000_000,
      brokerCash: 500_000_000,
      matchedMarkPrice: 132_000,
      quoteLastPrice: 132_000,
      isBlindUnrevealed: false,
    })
    expect(equityDefaults.equity).toBe('787390000')
    expect(equityDefaults.availableCash).toBe('74200000')
    expect(equityDefaults.maxPosPct).toBe('12.5')
    expect(equityDefaults.isVn30Futures).toBe(false)

    // 2. When real account is 100% invested (`cashVnd === 0`), availableCash stays `'0'` (never inflated to NAV)
    //    while `resolveEffectiveComputePlanCash` passes `equity` to the Rust R:R calculator so R:R is never blanked!
    const zeroCashDefaults = resolveTradePlannerHydrationDefaults({
      ticker: 'HOSE:VCB',
      draft: { ticker: 'HOSE:VCB', accountEquity: 787_390_000 },
      realShield: {
        navVnd: 787_390_000,
        cashVnd: 0,
        maxSymbolAllocationPct: 20,
      },
      userActualCapitalVnd: null,
      brokerEquity: null,
      brokerCash: null,
      matchedMarkPrice: 91_500,
      quoteLastPrice: null,
      isBlindUnrevealed: false,
    })
    expect(zeroCashDefaults.availableCash).toBe('0')
    expect(resolveEffectiveComputePlanCash(787_390_000, 0, false)).toBe(787_390_000)
    // Odd-lot dust cash `< 1 board lot` (`1.5M < 13.24M`) MUST also compute 1-Slot target sizing instead of collapsing to `0 CP / Cần giải ngân: 0 ₫`
    expect(resolveEffectiveComputePlanCash(787_390_000, 1_500_000, false, 13_239_600)).toBe(
      787_390_000,
    )
    expect(resolveEffectiveComputePlanCash(787_390_000, 74_200_000, false, 13_239_600)).toBe(
      74_200_000,
    )
    expect(resolveEffectiveComputePlanCash(787_390_000, 74_200_000, false)).toBe(74_200_000)
    expect(resolveEffectiveComputePlanCash(787_390_000, 74_200_000, true)).toBe(787_390_000)

    // 3. Native VN30F1! T+0 derivative defaults: 0.1-point tick, realistic index mark & intra-band SL/TP
    const derivDefaults = resolveTradePlannerHydrationDefaults({
      ticker: 'HNX:VN30F1!',
      draft: { ticker: 'HNX:VN30F1!', side: 'SHORT' },
      realShield: null,
      userActualCapitalVnd: null,
      brokerEquity: 500_000_000,
      brokerCash: 500_000_000,
      matchedMarkPrice: 1345.64,
      quoteLastPrice: null,
      isBlindUnrevealed: false,
    })
    expect(derivDefaults.isVn30Futures).toBe(true)
    expect(derivDefaults.entryPrice).toBe('1345.6')
    expect(Number(derivDefaults.stopLoss)).toBeGreaterThan(1345.6)
    expect(Number(derivDefaults.stopLoss)).toBeLessThan(1345.6 * 1.07)
    expect(Number(derivDefaults.targetPrice)).toBeLessThan(1345.6)
    expect(Number(derivDefaults.targetPrice)).toBeGreaterThan(1345.6 * 0.93)

    // Render TradePlannerModal cleanly in SSR
    const plannerHtml = renderToStaticMarkup(React.createElement(TradePlannerModal))
    expect(plannerHtml).toContain('Tiền mặt khả dụng')
    expect(plannerHtml).toContain('Gửi Lệnh LO Chuẩn 1 Slot + SL/TP')
  })

  it('classifies 4 QMV Holding Shield Action Tiers, Vietnamese M01..M10 chips, Open-Campaign 3-layer PnL, and Blind-Drill neutral units', () => {
    const t1 = resolveHoldingActionTierMeta(
      {
        actionTier: 'ACTION_BREACH_SL',
        shieldStance: 'VI_PHAM_SL_CAT_1_2',
        exceedsMaxWeightCap: false,
        sellableQty: 2_000,
        quantity: 2_000,
      },
      'light',
    )
    expect(t1.tierNumber).toBe(1)
    expect(t1.shortBadgeVi).toContain('Tầng 1')

    const t4Locked = resolveHoldingActionTierMeta(
      {
        shieldStance: 'VI_PHAM_SL_CAT_1_2',
        exceedsMaxWeightCap: false,
        sellableQty: 0,
        quantity: 3_000,
      },
      'dark',
    )
    expect(t4Locked.tierCode).toBe('ACTION_HOLD_OR_T2_LOCKED')
    expect(t4Locked.shortBadgeVi).toContain('Chờ T+2.5')

    expect(formatMistakeChipVi('M08_PENNY_BOCUNG_CORP_RISK')).toBe(
      'M08 · Hàng <10k / Bo cung / Rủi ro BCTC',
    )
    expect(formatMistakeChipVi('M04_BAGHOLDING_NO_SL')).toBe(
      'M04 · Gồng lỗ không SL / Quá T+5',
    )
    expect(formatMistakeChipVi('M10_OVERTRADING_CHURN')).toBe(
      'M10 · Quá 10 lệnh/tháng · Trả thù <48h',
    )

    const openFpt = formatMatchedPastLossOpenSummaryVi(
      {
        status: 'open',
        entryDate: '2022-07-19',
        realizedNetPnlVnd: 167_100_000,
        realizedReturnPct: 24.5,
        realizedPartialPnlVnd: 193_500_000,
        cashDividendsVnd: 4_800_000,
        openUnrealizedPnlVnd: -26_400_000,
        openUnrealizedReturnPct: -5.2,
      },
      (v) => `${(Math.abs(v) / 1_000_000).toFixed(1)}tr`,
    )
    expect(openFpt).toContain('Chiến dịch đang mở từ 2022-07-19')
    expect(openFpt).toContain('+193.5tr')
    expect(openFpt).toContain('+4.8tr cổ tức tiền mặt')
    expect(openFpt).toContain('-26.4tr (-5.2%)')

    expect(isBlindDrillMoneyContext(false, 'MÃ ẨN #14', 'HOSE')).toBe(true)
    expect(formatWorkstationMoney(100_000, { isVnd: false, isBlind: true })).toBe('100,000.00 đv')
    expect(formatWorkstationSignedMoney(-42.5, { isVnd: false, isBlind: true })).toBe('-42.50 đv')
    expect(formatWorkstationMoney(100_000, { isVnd: false, isBlind: true })).not.toContain('$')

    // Blind-Drill `brokerOrderLine` chart overlay MUST format SL/TP projected PnL in `đv`, NEVER `$` USD
    const blindBracketFigures = brokerOrderLine.createPointFigures!({
      chart: {
        getSymbol: () => ({ pricePrecision: 2 }),
        getDecimalFold: () => ({ format: (s: string) => s }),
        getThousandsSeparator: () => ({ format: (s: string) => s }),
      },
      coordinates: [{ x: 120, y: 180 }],
      bounding: { width: 640, height: 320, left: 0, right: 0, top: 0, bottom: 0 },
      xAxis: null,
      yAxis: null,
      overlay: {
        points: [{ value: 94 }],
        extendData: {
          prefix: 'SL',
          color: '#F23645',
          draggable: true,
          entryPrice: 100,
          side: 'Long',
          qty: 100,
          mult: 1,
          isVnd: false,
          isBlind: true,
        },
      },
    } as never)
    const figureJson = JSON.stringify(blindBracketFigures)
    expect(figureJson).toContain('-600.00 đv')
    expect(figureJson).not.toContain('$')

    const bctcBadge = formatFundamentalProvenanceBadge('sumi_pit_bctc', 'light')
    expect(bctcBadge.label).toBe('Sumi PIT BCTC (59 cột)')
    expect(timestampMsToIctYmd(Date.UTC(2026, 11, 23, 8, 0, 0))).toBe('2026-12-23')
  })

  it('guards synthetic spread/ratio formulas at 0ms and adapts SUMI_V4_FLOW_PULSE HUD across 3 width tiers', async () => {
    expect(isSyntheticFormulaTicker('HOSE:SSI / HOSE:VNINDEX')).toBe(true)
    expect(isSyntheticFormulaTicker('(HOSE:SSI + HOSE:VCI) / 2')).toBe(true)
    expect(isSyntheticFormulaTicker('HOSE:FPT - HOSE:CMG')).toBe(true)
    expect(isSyntheticFormulaTicker('HOSE:FPT')).toBe(false)
    expect(isSyntheticFormulaTicker('HNX:VN30F1!')).toBe(false)
    expect(isSyntheticFormulaTicker('MÃ ẨN #07')).toBe(false)

    const prevPanes = useWorkspaceStore.getState().panes
    const prevCtx = useWorkspaceStore.getState().yumekoContext
    const formulaPanes = prevPanes.map((p, idx) =>
      idx === 0 ? { ...p, ticker: 'HOSE:SSI / HOSE:VNINDEX' } : p,
    )
    const staleFptCtx = {
      symbol: 'FPT',
      requestedAsOf: null,
      effectiveAsOf: '2026-12-23',
      bridgeAvailable: true,
      flowProvenance: 'qmv_real' as const,
      vm01Market: {
        effectiveAsOf: '2026-12-23',
        marketSentiment: 62,
        marketBbm05: 12,
        marketBbm20: 15,
        marketBbmz05: 55,
        marketBbmz20: 58,
        marketForeignNetValue: null,
        topSectors: [],
        macroHighlights: [],
      },
      hp01Blackbox: null,
      dn01Valuations: [],
      dm01RealHolding: {
        asOf: '2026-12-23',
        effectiveAsOf: '2026-12-23',
        sha256Verified: true,
        quantity: 1200,
        avgCostVnd: 118_000,
        currentPriceVnd: 132_000,
        currentValueVnd: 158_400_000,
        unrealizedPnlVnd: 16_800_000,
        unrealizedPnlPct: 11.86,
        weightPct: 20.12,
        daysHeld: 45,
        sector: 'Công nghệ',
        portfolioNavVnd: 787_390_000,
        portfolioCashVnd: 74_200_000,
      },
      dm01YumekoWatchlist: null,
      episodicTheses: [],
      dnsePitAvailable: false,
      gaps: [],
    }
    useWorkspaceStore.setState({
      panes: formulaPanes,
      activeSlotId: prevPanes[0]?.slotId ?? 'pane-0',
      yumekoContext: staleFptCtx,
    })

    const initRef = useWorkspaceStore.getInitialState() as unknown as Record<string, unknown>
    const prevInitPanes = initRef.panes
    const prevInitCtx = initRef.yumekoContext
    let stripFormulaHtml = ''
    let copilotFormulaHtml = ''
    let yumekoPanelFormulaHtml = ''
    let paperBrokerFormulaHtml = ''
    let stripDm01VerifiedHtml = ''
    try {
      initRef.panes = formulaPanes
      initRef.yumekoContext = staleFptCtx
      stripFormulaHtml = renderToStaticMarkup(React.createElement(TopDownContextStrip))
      copilotFormulaHtml = renderToStaticMarkup(React.createElement(QmvPaCopilotPanel))
      yumekoPanelFormulaHtml = renderToStaticMarkup(React.createElement(YumekoQmvPanel))
      paperBrokerFormulaHtml = renderToStaticMarkup(React.createElement(PaperBrokerTab))

      initRef.panes = prevPanes
      initRef.yumekoContext = staleFptCtx
      stripDm01VerifiedHtml = renderToStaticMarkup(React.createElement(TopDownContextStrip))
    } finally {
      initRef.panes = prevInitPanes
      initRef.yumekoContext = prevInitCtx
    }
    expect(stripFormulaHtml).toContain('Biểu đồ Công thức Tỷ số / Spread')
    expect(stripFormulaHtml).not.toContain('⚠ OHLCV Proxy')
    expect(stripFormulaHtml).not.toContain('DM01 · SHA-256 ✓')
    expect(copilotFormulaHtml).toContain('copilot-formula-banner')
    expect(yumekoPanelFormulaHtml).not.toContain('DM01 · SHA-256 ✓')
    expect(paperBrokerFormulaHtml).toContain('Công thức tỷ số (Không đặt lệnh)')
    expect(stripDm01VerifiedHtml).toContain('DM01 · SHA-256 ✓')

    await useWorkspaceStore.getState().loadYumekoForActiveTicker()
    expect(useWorkspaceStore.getState().yumekoContext).toBeNull()

    // Restore store panes & context
    useWorkspaceStore.setState({ panes: prevPanes, yumekoContext: prevCtx })

    // 3-Tier HUD label widths (`< 520` Compact, `520..879` Medium, `>= 880` Full)
    const samplePt = {
      bbProvenance: 'qmv_real' as const,
      bbStatus: 'TienKhoe' as const,
      priorityScore: 88,
      rs20VsVnindexPct: 7.4,
      retailFomoVeto: false,
      mpicpV4: 56,
    }
    const compact = formatSumiV4FlowHudLabel(samplePt, null, { paneWidth: 420 })
    const medium = formatSumiV4FlowHudLabel(samplePt, null, { paneWidth: 680 })
    const full = formatSumiV4FlowHudLabel(samplePt, null, { paneWidth: 960 })
    expect(compact).toBe('🟢BB · Khỏe · 4/6S~ · P88')
    expect(medium).toBe('🟢 BB Thật · Tiền Khỏe · 4/6 Slot (50%) · P88 · RS +7.4%')
    expect(full).toContain('Hộp số TT: 4/6 Slot')
  })

  it('guarantees WCAG AA >= 4.5:1 contrast in Light Mode across overlays, RRG quadrants, 7-tier Heatmap, and culls RRG label collisions', () => {
    const overlayPalette = [
      '#FBC02D',
      '#26C6DA',
      '#CE93D8',
      '#FF9800',
      '#B45309',
      '#0E7490',
      '#7E22CE',
      '#2962FF',
      '#047857',
      '#C81E1E',
      '#089981',
      '#F23645',
    ]
    for (const bg of overlayPalette) {
      const fg = contrastingPillTextColor(bg)
      expect(wcagContrastRatio(bg, fg)).toBeGreaterThanOrEqual(4.5)
    }

    const lightQuads = resolveRrgQuadrantColors('light')
    for (const col of Object.values(lightQuads)) {
      expect(wcagContrastRatio(col, '#FFFFFF')).toBeGreaterThanOrEqual(4.5)
    }

    const changeSamples = [6.9, 3.5, 1.0, 0.0, -1.2, -3.8, -6.8]
    for (const chg of changeSamples) {
      const tile = heatTileStyle('light', 'change', chg, 50)
      expect(wcagContrastRatio(tile.backgroundColor, tile.color)).toBeGreaterThanOrEqual(5.0)
    }
    const flowSamples = [75, 60, 50, 40, 25]
    for (const fl of flowSamples) {
      const tile = heatTileStyle('light', 'flow', 0, fl)
      expect(wcagContrastRatio(tile.backgroundColor, tile.color)).toBeGreaterThanOrEqual(5.0)
    }

    // Dense 8-point cluster at exact same (px, py) -> max 4 directional boxes fit, rest culled cleanly, hovered always shown
    const cluster = Array.from({ length: 8 }, (_, idx) => ({
      id: `HOSE:SYM${idx}`,
      px: 240,
      py: 110,
    }))
    const placements = computeRrgLabelPlacements(cluster, 'HOSE:SYM7', {
      minX: 26,
      maxX: 494,
      minY: 38,
      maxY: 182,
    })
    expect(placements.get('HOSE:SYM7')?.show).toBe(true)
    const shownCount = Array.from(placements.values()).filter((p) => p.show).length
    expect(shownCount).toBeLessThan(cluster.length)
    expect(shownCount).toBeGreaterThanOrEqual(1)

    const screenerHtml = renderToStaticMarkup(
      React.createElement(StockScreenerTab, {
        initialResult: {
          totalCatalogSignals: 142,
          scannedSymbols: 475,
          matchedSymbols: 1,
          elapsedMs: 12,
          rows: [
            {
              ticker: 'HOSE:FPT',
              exchange: 'HOSE',
              symbol: 'FPT',
              description: 'FPT Corp',
              lastClose: 132_500,
              changePct: 2.1,
              lastVolume: 2_500_000,
              avgVol20: 1_900_000,
              rvol20: 1.32,
              rsi14: 61.5,
              macdHist: 1.2,
              atrPct: 2.4,
              regime: 'Uptrend',
              regimeShort: 'UP',
              weeklyRegime: 'Uptrend',
              weeklyRegimeShort: 'UP',
              hourlyTiming: 'BULL_1H',
              mtfAligned: true,
              healthScore: 68,
              bullishSignals: 4,
              bearishSignals: 0,
              matchedSignals: ['M2 Breakout LVN'],
              selectedSignalValue: null,
              lastTimestampMs: 1_766_448_000_000,
              pe: 21.4,
              roe: 27.8,
              safetyPassed: true,
              forensicTier: 'clean',
              v4BuySignalKind: 'm2_breakout_lvn',
              nativeBbPriorityScore: 89,
            },
          ],
        },
      }),
    )
    expect(screenerHtml).toContain('P/E · ROE · An toàn &amp; Pháp y')
    expect(screenerHtml).toContain('screener-sticky-symbol-col')
    expect(screenerHtml).toContain('screener-sticky-forensic-col')
    // Strictly 1 `sticky left-0` in `<thead>` (`Mã`) + 1 `sticky left-0` per `<tbody>` row (`Mã`),
    // NEVER duplicated onto the `1W / 1D / 1H` column!
    const stickyLeftOccurrences = screenerHtml.split('sticky left-0').length - 1
    expect(stickyLeftOccurrences).toBe(2)
    const stickyRightOccurrences = screenerHtml.split('sticky right-0').length - 1
    expect(stickyRightOccurrences).toBe(2)

    const paletteHtml = renderToStaticMarkup(React.createElement(CommandPaletteModal))
    expect(paletteHtml).toContain('tv-dialog')
    expect(paletteHtml).toContain('Sumi v4.4.0 Command Palette')
    expect(paletteHtml).toContain('Không Gian v4.4')
  })
})
