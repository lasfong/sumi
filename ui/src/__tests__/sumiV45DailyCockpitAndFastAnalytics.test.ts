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

import * as api from '../api/tauri'
import { webFallbackApi } from '../api/webFallback'
import { KLineViewport, buildSymbolPlanNoteOverlaySpecs } from '../chart/KLineViewport'
import { BottomTradingDock } from '../components/BottomTradingDock'
import {
  CompanionHomePanel,
  resolveEffectiveHoldingLiveMetrics,
} from '../components/CompanionHomePanel'
import { SumiAgentDrawer } from '../components/SumiAgentDrawer'
import {
  MarketBreadthRrgTab,
  RRG_SCOPE_STORAGE_KEY,
  persistRrgScopeV45,
  readInitialRrgScopeV45,
} from '../components/dock/MarketBreadthRrgTab'
import {
  RealPortfolioAndForensicsTab,
  handleCampaignRowDoubleClick,
} from '../components/dock/RealPortfolioAndForensicsTab'
import {
  DEFAULT_V45_QMV_SCREENER_FILTER,
  SCREENER_LAST_FILTER_STORAGE_KEY,
  StockScreenerTab,
  persistScreenerFilterV45,
  readInitialScreenerFilterV45,
} from '../components/dock/StockScreenerTab'
import {
  mergeWatchlistSnapshotPreservingLiveQuote,
  normalizeCompanionFocusCard,
  resolveSymbolPlanNote,
  sanitizeSymbolPlanNotesMap,
  useWorkspaceStore,
} from '../store/workspaceStore'
import type {
  ChartPaneConfig,
  CompanionPortfolioOverviewDto,
  CompanionRoutineStatusDto,
  PersonalForensicsFullReportDto,
  RealTradeCampaignDto,
  ReplaySnapshotResponse,
  SymbolPlanNoteV1,
} from '../types/market'
import { SUMI_WORKSTATION_VERSION } from '../utils/platform'

function renderSsrWithStorePatch(
  element: React.ReactElement,
  patch: Partial<ReturnType<typeof useWorkspaceStore.getState>>,
): string {
  const initRef = useWorkspaceStore.getInitialState() as unknown as Record<string, unknown>
  const prevState = useWorkspaceStore.getState()
  const backupInit: Record<string, unknown> = {}
  const restoreLive: Record<string, unknown> = {}
  for (const k of Object.keys(patch)) {
    backupInit[k] = initRef[k]
    restoreLive[k] = (prevState as unknown as Record<string, unknown>)[k]
    initRef[k] = (patch as Record<string, unknown>)[k]
  }
  useWorkspaceStore.setState(patch)
  try {
    return renderToStaticMarkup(element)
  } finally {
    for (const k of Object.keys(patch)) {
      initRef[k] = backupInit[k]
    }
    useWorkspaceStore.setState(restoreLive as Partial<ReturnType<typeof useWorkspaceStore.getState>>)
  }
}

function createMemoryStorage(): Storage {
  const map = new Map<string, string>()
  return {
    get length() {
      return map.size
    },
    clear: () => map.clear(),
    getItem: (k: string) => (map.has(k) ? (map.get(k) ?? null) : null),
    key: (idx: number) => Array.from(map.keys())[idx] ?? null,
    removeItem: (k: string) => {
      map.delete(k)
    },
    setItem: (k: string, v: string) => {
      map.set(k, String(v))
    },
  }
}

const SAMPLE_ROUTINE_V45: CompanionRoutineStatusDto = {
  nowIctIso: '2026-12-25T10:30:00+07:00',
  tradingDate: '2026-12-25',
  isVnTradingDay: true,
  isVnHoliday: false,
  phase: 'INTRADAY',
  phaseCode: 'INTRADAY',
  phaseLabelVi: 'Trong phiên',
  suppressNonUrgentAlerts: false,
  urgentOverrideActive: false,
  urgentOverrideReasonVi: null,
  nineBallCeilingCode: '2/3',
  guardChangeAlert: false,
  checklist: {
    tradingDate: '2026-12-25',
    isVnTradingDay: true,
    step1Macro9ballDone: true,
    step2PortfolioSlDone: true,
    step3TopMistakePledgeDone: false,
    topMistakeCode: 'M03',
    topMistakeTitleVi: 'Đi tàu lượn từ lãi >= +12% thành lỗ',
    todayNewFillsCount: 0,
    eod5sChoice: null,
    dojoReplayDone: false,
    suggestedDojoReplay: null,
    completedStepsCount: 2,
    totalRequiredSteps: 3,
    dayCompleted: false,
    updatedAtMs: 1_766_633_400_000,
  },
  prefs: {
    calmModeIntraday: true,
    macosNotificationsEnabled: false,
    telegramNotificationsEnabled: false,
    currentStreakDays: 4,
    bestStreakDays: 9,
    lastCompletedTradingDate: '2026-12-24',
    updatedAtMs: 1_766_633_400_000,
  },
  pendingReminders: [],
  dueReminders: [],
  weeklyCompliancePct: 86,
  coachHeadlineVi: 'Giữ kỷ luật 4/6 Slot.',
}

const SAMPLE_OVERVIEW_V45: CompanionPortfolioOverviewDto = {
  shield: {
    synced: true,
    workspaceRevision: 'rev-v45',
    asOf: '2026-12-25',
    navVnd: 500_000_000,
    cashVnd: 150_000_000,
    cashRatioPct: 30,
    minCashBufferPct: 20,
    maxSymbolAllocationPct: 20,
    cashBufferOk: true,
    borrowedFromYumekoVault: true,
    syncedAtMs: 1_766_736_000_000,
    totalTransactions20212026: 412,
    urgentAlertCount: 0,
    summaryVi: 'Danh mục 2 mã · Δ hôm nay +4.85 tr.',
    dayPnlTotalVnd: 4_850_000,
    dayPnlPctNav: 0.97,
    holdings: [
      {
        symbol: 'FPT',
        canonicalTicker: 'HOSE:FPT',
        instrumentKind: 'equity',
        quantity: 1_500,
        sellableQty: 1_500,
        lockedT2Qty: 0,
        avgCostVnd: 120_000,
        marketPriceVnd: 138_000,
        prevCloseVnd: 135_000,
        dayChangePct: 2.22,
        dayPnlVnd: 4_500_000,
        dayRvol20: 1.48,
        marketValueVnd: 207_000_000,
        navWeightPct: 14.5,
        exceedsMaxWeightCap: false,
        unrealizedPnlVnd: 27_000_000,
        unrealizedPnlPct: 15.0,
        currentCloseSplits: 138_000,
        splitFactorK: 1,
        stopLossKeylevelVnd: 120_720,
        sma20Vnd: 133_500,
        sma50Vnd: 129_000,
        distToStopLossPct: 12.52,
        shieldStance: 'DOI_SL_HOA_VON',
        shieldNoteVi: 'Đã qua +12%: Nâng SL hòa vốn +0.6% (Khóa M03).',
        actionTier: 'ACTION_PROFIT_LOCK',
        latestCandleDate: '2026-12-25',
        candleLagsVnindex: false,
      },
      {
        symbol: 'SSI',
        canonicalTicker: 'HOSE:SSI',
        instrumentKind: 'equity',
        quantity: 4_000,
        sellableQty: 4_000,
        lockedT2Qty: 0,
        avgCostVnd: 36_000,
        marketPriceVnd: 34_200,
        prevCloseVnd: 34_112.5,
        dayChangePct: 0.26,
        dayPnlVnd: 350_000,
        dayRvol20: 0.84,
        marketValueVnd: 136_800_000,
        navWeightPct: 11.2,
        exceedsMaxWeightCap: false,
        unrealizedPnlVnd: -7_200_000,
        unrealizedPnlPct: -5.0,
        currentCloseSplits: 34_200,
        splitFactorK: 1,
        stopLossKeylevelVnd: 33_840,
        sma20Vnd: 35_100,
        sma50Vnd: 35_800,
        distToStopLossPct: 1.05,
        shieldStance: 'CANH_BAO_SAT_SL',
        shieldNoteVi: 'Sát ngưỡng SL -6% (< 2%).',
        actionTier: 'ACTION_HOLD_OR_T2_LOCKED',
        latestCandleDate: '2026-12-25',
        candleLagsVnindex: false,
      },
    ],
  },
  workspace: null,
  doraemiConnected: true,
  hasPersonalReadScope: true,
  personalScopeUpgradeRequired: false,
  borrowedFromYumekoVault: true,
}

const SAMPLE_CAMPAIGN_SSI_LOSS: RealTradeCampaignDto = {
  campaignId: 'SSI-2025-01',
  symbol: 'SSI',
  canonicalTicker: 'HOSE:SSI',
  instrumentKind: 'equity',
  status: 'closed',
  seededFromOpening: false,
  entryDate: '2025-08-01',
  exitDate: '2025-08-19',
  entryTimestampMs: 1_754_006_400_000,
  exitTimestampMs: 1_755_561_600_000,
  holdingBars: 14,
  totalBuyQtyNominal: 5_000,
  totalSellQtyNominal: 5_000,
  remainingQtySplitsEquiv: 0,
  avgEntryPriceVnd: 37_000,
  avgEntryPriceSplits: 37_000,
  avgExitPriceVnd: 33_500,
  avgExitPriceSplits: 33_500,
  totalBuyCostVnd: 185_000_000,
  totalSellProceedsVnd: 167_500_000,
  cashDividendsVnd: 0,
  totalFeeTaxVnd: 460_000,
  realizedNetPnlVnd: -17_960_000,
  realizedReturnPct: -9.71,
  maePct: -10.4,
  mfePct: 3.1,
  mfeR: 0.5,
  realizedR: -1.62,
  postExit20dMfePct: 1.2,
  postExit40dMfePct: 2.4,
  postExitResolvedDate: '2025-10-15',
  entryMedioKeylevelSplits: 36_800,
  entryNukidaTouchSplits: null,
  entrySma20Splits: 37_400,
  entrySma50Splits: 38_000,
  mistakeCodes: ['M04_HOLD_PAST_STOP_LOSS'],
  isQuarantinedRuleViolation: true,
  summaryNoteVi: 'SSI từng gồng lỗ -9.7% vi phạm M04.',
  legs: [],
}

const SAMPLE_FORENSICS_V45: PersonalForensicsFullReportDto = {
  asOf: '2026-12-25',
  fingerprint: {
    asOf: '2026-12-25',
    totalEquityCampaigns: 141,
    closedCampaignsCount: 139,
    openCampaignsCount: 2,
    cwCampaignsExcluded: 0,
    cwRealizedPnlVnd: 0,
    totalRealizedNetPnlVnd: -33_360_000,
    totalDisciplineLeakVnd: -236_000_000,
    totalMissedUpsideM05Vnd: -48_000_000,
    totalFeeAndTaxVnd: 18_500_000,
    overallComplianceRatePct: 54.2,
    topMistakes: [
      {
        mistakeCode: 'M04_HOLD_PAST_STOP_LOSS',
        shortCode: 'M04',
        titleVi: 'Gồng lỗ quá -6% sau T+2.5',
        campaignCount: 19,
        losingCount: 19,
        lossRatePct: 100,
        financialDamageVnd: -142_000_000,
        mostRecentSymbol: 'SSI',
        mostRecentDate: '2025-08-19',
        coachingRemedyVi: 'Cắt dứt khoát tại -6%.',
      },
    ],
    annualBreakdown: [],
    improvementTrendVi: 'Cải thiện rõ rệt kỷ luật cắt lỗ.',
  },
  campaigns: [SAMPLE_CAMPAIGN_SSI_LOSS],
  sixGapAttribution: null,
}

describe('Sumi Supercharts v4.5.0 — Daily Trader Cockpit, Chart Plan Notes, Unified ⌘J Chat Box & <50ms Analytics', () => {
  it('migrates legacy companion tabs cleanly and exposes workstation version v4.5.1', () => {
    expect(SUMI_WORKSTATION_VERSION).toBe('v4.5.1')
    expect(normalizeCompanionFocusCard('plan')).toBe('plan')
    expect(normalizeCompanionFocusCard('checklist')).toBe('plan')
    expect(normalizeCompanionFocusCard('portfolio')).toBe('portfolio')
    expect(normalizeCompanionFocusCard('opportunities')).toBe('opportunities')
    expect(normalizeCompanionFocusCard('discipline')).toBe('opportunities')
    expect(normalizeCompanionFocusCard('forensics')).toBe('opportunities')
    expect(normalizeCompanionFocusCard('unknown')).toBe('plan')
  })

  it('renders Market Pulse Strip, 3 actionable Hôm Nay tabs, 40px Quick Ask Bar, and unified Slide-Over Sumi AI', () => {
    const html = renderSsrWithStorePatch(React.createElement(CompanionHomePanel), {
      uiMode: 'companion',
      companionCard: 'plan',
      quotesMap: {
        'HOSE:VNINDEX': {
          ticker: 'HOSE:VNINDEX',
          exchange: 'HOSE',
          symbol: 'VNINDEX',
          description: 'VN-Index',
          lastPrice: 1284.5,
          prevClose: 1275.25,
          change: 9.25,
          changePercent: 0.73,
          volume: 745_000_000,
          rvol20: 1.28,
          avgVol20: 582_031_250,
          pricePrecision: 2,
          vnBand: null,
          timestampMs: Date.UTC(2026, 11, 25, 3, 30, 0),
        },
      },
      companionRoutineStatus: SAMPLE_ROUTINE_V45,
      realPortfolioOverview: SAMPLE_OVERVIEW_V45,
    })

    const leftColHtml = html.split('data-testid="companion-split-v"')[0] ?? html
    expect(leftColHtml).toContain('companion-market-pulse-strip')
    expect(leftColHtml).toContain('VNINDEX')
    expect(leftColHtml).toContain('1,284.50')
    expect(leftColHtml).toContain('+0.73%')
    expect(leftColHtml).toContain('market-pulse-vni-rvol')
    expect(leftColHtml).toContain('RVol 1.3x')
    expect(leftColHtml).toContain('4/6 Slot')
    expect(leftColHtml).toContain('companion-tab-plan')
    expect(leftColHtml).toContain('>Kế Hoạch<')
    expect(leftColHtml).toContain('companion-tab-portfolio')
    expect(leftColHtml).toContain('>Danh Mục<')
    expect(leftColHtml).toContain('companion-tab-opportunities')
    expect(leftColHtml).toContain('Theo Dõi &amp; Cơ Hội')
    expect(leftColHtml).not.toContain('Kỷ Luật &amp; Sai Lầm')
    expect(leftColHtml).toContain('companion-symbol-plan-note-editor')
    expect(leftColHtml).toContain('companion-quick-ask-bar')
    expect(leftColHtml).toContain('companion-quick-ask-input')
    // Embedded SumiAgentDrawer is no longer inside CompanionHomePanel
    expect(leftColHtml).not.toContain('sumi-agent-topbar')
    // Floor typography check (>= 11px) on the entire Companion left cockpit
    expect(leftColHtml).not.toMatch(/text-\[(?:[89]|10(?:\.5)?)px\]/)

    // Submitting a prompt via Quick Ask opens the unified Slide-Over SumiAgentDrawer
    const prevOpen = useWorkspaceStore.getState().sumiAgentOpen
    const prevPending = useWorkspaceStore.getState().pendingAgentQuickPrompt
    try {
      useWorkspaceStore.setState({ sumiAgentOpen: false, pendingAgentQuickPrompt: null })
      useWorkspaceStore.getState().submitQuickAskToSumiAgent('Kiểm tra kế hoạch @FPT hôm nay')
      expect(useWorkspaceStore.getState().sumiAgentOpen).toBe(true)
      expect(useWorkspaceStore.getState().pendingAgentQuickPrompt?.prompt).toBe(
        'Kiểm tra kế hoạch @FPT hôm nay',
      )

      const drawerHtml = renderSsrWithStorePatch(React.createElement(SumiAgentDrawer), {
        uiMode: 'companion',
        sumiAgentOpen: true,
      })
      expect(drawerHtml).toContain('sumi-agent-topbar')
      expect(drawerHtml).toContain('sumi-agent-collapse-btn')
      expect(drawerHtml).not.toMatch(/text-\[(?:[89]|10(?:\.5)?)px\]/)
    } finally {
      useWorkspaceStore.setState({
        sumiAgentOpen: prevOpen,
        pendingAgentQuickPrompt: prevPending,
      })
    }
  })

  it('displays intraday `% Phiên / RVol` alongside `Tổng vị thế / Cách SL` and inline mistake chips in `💼 Danh Mục`', () => {
    const portfolioHtml = renderSsrWithStorePatch(React.createElement(CompanionHomePanel), {
      uiMode: 'companion',
      companionCard: 'portfolio',
      realPortfolioOverview: SAMPLE_OVERVIEW_V45,
      personalForensics: SAMPLE_FORENSICS_V45,
    })

    expect(portfolioHtml).toContain('companion-portfolio-day-delta')
    expect(portfolioHtml).toContain('+4.8 tr (+0.97%)')
    expect(portfolioHtml).toContain('holding-intraday-col-FPT')
    expect(portfolioHtml).toContain('+2.22% phiên')
    expect(portfolioHtml).toContain('RVol 1.5x')
    expect(portfolioHtml).toContain('holding-total-col-FPT')
    expect(portfolioHtml).toContain('+15.0% (+27.0 tr)')
    expect(portfolioHtml).toContain('Cách SL')
    expect(portfolioHtml).toContain('holding-intraday-col-SSI')
    expect(portfolioHtml).toContain('Khóa M03')
    expect(portfolioHtml).toContain('Tránh M04')
  })

  it('aggregates `🔔 Cần Chú Ý` items in `🔭 Theo Dõi & Cơ Hội` and enforces 100% Blind Dojo anti-spoiler masking', () => {
    const mwgPlan: SymbolPlanNoteV1 = {
      ticker: 'HOSE:MWG',
      stance: 'BUY_WATCH',
      triggerPriceVnd: 60_000,
      stopLossVnd: 56_400,
      targetPriceVnd: 69_000,
      noteVi: 'Canh Chạm 2 tiết cung quanh 60,000đ',
      updatedAtMs: 1_766_736_000_000,
    }
    const oppHtml = renderSsrWithStorePatch(React.createElement(CompanionHomePanel), {
      uiMode: 'companion',
      companionCard: 'opportunities',
      realPortfolioOverview: SAMPLE_OVERVIEW_V45,
      symbolPlanNotes: { 'HOSE:MWG': mwgPlan },
      quotesMap: {
        'HOSE:MWG': {
          ticker: 'HOSE:MWG',
          exchange: 'HOSE',
          symbol: 'MWG',
          description: 'Thế Giới Di Động',
          lastPrice: 60_300, // +0.5% within ±1.5% trigger proximity
          prevClose: 60_000,
          change: 300,
          changePercent: 0.5,
          volume: 4_200_000,
          pricePrecision: 0,
          vnBand: null,
          timestampMs: 1_766_736_000_000,
        },
      },
      alerts: [
        {
          id: 'al-1',
          ticker: 'HOSE:VCB',
          condition: 'cross_above',
          targetPrice: 92_000,
          message: 'Vượt nền 92k',
          status: 'triggered',
          triggeredAtMs: 1_766_735_000_000,
          createdAtMs: 1_766_700_000_000,
        },
      ],
    })

    expect(oppHtml).toContain('opportunities-subtab-attention')
    expect(oppHtml).toContain('opportunities-subtab-watchlist')
    expect(oppHtml).toContain('opportunities-subtab-qmv')
    // 3 attention items: triggered alert (VCB) + holding <2% SL (SSI at 1.05%) + planned trigger <=1.5% (MWG at 0.5%)
    expect(oppHtml).toContain('🔔 Cần Chú Ý (3)')
    expect(oppHtml).toContain('VCB')
    expect(oppHtml).toContain('SSI')
    expect(oppHtml).toContain('MWG')

    // Blind Dojo unrevealed: 0% leak of real tickers in Pulse Strip, Plan, Portfolio, or Opportunities
    const blindState: ReplaySnapshotResponse = {
      active: true,
      status: 'Paused',
      ticker: 'HOSE:FPT',
      interval: '1D',
      cursorIndex: 100,
      totalBars: 200,
      cutoffTimestampMs: 1_750_000_000_000,
      speedMultiplier: 1,
      visibleBars: [],
      steppedBar: null,
      broker: null,
      blindDrill: {
        enabled: true,
        revealed: false,
        aliasCode: 'DOJO-88',
        realTicker: 'HOSE:FPT',
        cutDate: '2025-06-15',
        priceScale: 1,
      },
    }

    const blindOppHtml = renderSsrWithStorePatch(React.createElement(CompanionHomePanel), {
      uiMode: 'companion',
      companionCard: 'opportunities',
      realPortfolioOverview: SAMPLE_OVERVIEW_V45,
      symbolPlanNotes: { 'HOSE:MWG': mwgPlan },
      replay: blindState,
    })
    expect(blindOppHtml).toContain('blind-opportunities-spoiler-guard')
    expect(blindOppHtml).toContain('DOJO-88')
    expect(blindOppHtml).not.toContain('MWG')
    expect(blindOppHtml).not.toContain('1,284.5')
  })

  it('persists SymbolPlanNoteV1 cleanly, renders Sticky Chart Plan Note + 🎯 Mốc Kế Hoạch lines, and hides 100% in Blind Dojo', () => {
    const sanitized = sanitizeSymbolPlanNotesMap({
      fpt: {
        ticker: 'fpt',
        stance: 'BUY_WATCH',
        triggerPriceVnd: 132_000,
        stopLossVnd: 124_000,
        targetPriceVnd: 152_000,
        noteVi: '  Chạm 2 Flip-Zone RVol < 0.7x  ',
        updatedAtMs: 123456,
      },
      bad: {
        ticker: '',
        stance: 'INVALID',
      },
    })
    expect(Object.keys(sanitized)).toEqual(['FPT'])
    expect(resolveSymbolPlanNote(sanitized, 'FPT')?.noteVi).toBe('Chạm 2 Flip-Zone RVol < 0.7x')
    expect(resolveSymbolPlanNote(sanitized, 'HOSE:FPT')?.triggerPriceVnd).toBe(132_000)
    expect(resolveSymbolPlanNote(sanitized, 'HNX:FPT')?.triggerPriceVnd).toBe(132_000)

    const prevNotes = useWorkspaceStore.getState().symbolPlanNotes
    try {
      useWorkspaceStore.setState({ symbolPlanNotes: {} })
      useWorkspaceStore.getState().upsertSymbolPlanNote({
        ticker: 'HOSE:FPT',
        stance: 'BUY_WATCH',
        triggerPriceVnd: 132_000,
        stopLossVnd: 120_720, // matches active holding SL within < 50 VND
        targetPriceVnd: 155_000,
        noteVi: 'Mua Chạm 2 khi tiết cung',
      })
      const saved = resolveSymbolPlanNote(useWorkspaceStore.getState().symbolPlanNotes, 'HOSE:FPT')
      expect(saved).not.toBeNull()
      expect(saved?.stance).toBe('BUY_WATCH')

      // Overlay specs scale by split factor kLatest and suppress duplicate SL line when < 50 VND from holding SL
      const overlays = buildSymbolPlanNoteOverlaySpecs(saved, 0.5, 120_720)
      expect(overlays).toHaveLength(2)
      expect(overlays[0]?.points[0]?.value).toBeCloseTo(66_000, 3)
      expect(overlays[0]?.extendData.label).toContain('KH Mua 132,000đ')
      expect(overlays[1]?.points[0]?.value).toBeCloseTo(77_500, 3)
      expect(overlays[1]?.extendData.label).toContain('TP 155,000đ')

      const pane: ChartPaneConfig = {
        slotId: 'pane-0',
        ticker: 'HOSE:FPT',
        interval: '1D',
        chartStyle: 'candle_solid',
        priceScale: 'normal',
        adjustment: 'splits',
        showVnBands: true,
        showCountdown: true,
        indicators: [],
      }

      const chartHtml = renderSsrWithStorePatch(
        React.createElement(KLineViewport, {
          pane,
          isActive: true,
          isMultiPane: false,
          gridLayout: '1',
          onActivate: () => {},
        }),
        {
          symbolPlanNotes: useWorkspaceStore.getState().symbolPlanNotes,
        },
      )
      expect(chartHtml).toContain('chart-sticky-plan-note')
      expect(chartHtml).toContain('Mua Chạm 2 khi tiết cung')
      expect(chartHtml).toContain('chart-sticky-plan-note-edit-btn')

      // Blind Dojo unrevealed -> sticky chart plan note MUST be 100% absent
      const blindChartHtml = renderSsrWithStorePatch(
        React.createElement(KLineViewport, {
          pane,
          isActive: true,
          isMultiPane: false,
          gridLayout: '1',
          onActivate: () => {},
        }),
        {
          symbolPlanNotes: useWorkspaceStore.getState().symbolPlanNotes,
          replay: {
            active: true,
            status: 'Paused',
            ticker: 'HOSE:FPT',
            interval: '1D',
            cursorIndex: 100,
            totalBars: 200,
            cutoffTimestampMs: 1_750_000_000_000,
            speedMultiplier: 1,
            visibleBars: [],
            steppedBar: null,
            broker: null,
            blindDrill: {
              enabled: true,
              revealed: false,
              aliasCode: 'DOJO-99',
              realTicker: 'HOSE:FPT',
              cutDate: '2025-06-15',
              priceScale: 1,
            },
          },
        },
      )
      expect(blindChartHtml).not.toContain('chart-sticky-plan-note')
      expect(blindChartHtml).not.toContain('Mua Chạm 2 khi tiết cung')

      useWorkspaceStore.getState().deleteSymbolPlanNote('FPT')
      expect(resolveSymbolPlanNote(useWorkspaceStore.getState().symbolPlanNotes, 'HOSE:FPT')).toBeNull()
    } finally {
      useWorkspaceStore.setState({ symbolPlanNotes: prevNotes })
    }
  })

  it('supports consolidated 1-click `[⤢]` Dock Maximize (`100%` height, zero patchwork buttons), smart Screener QMV default + localStorage memory, and `PIT_DT1_DT2` RRG default', () => {
    const dockNormalHtml = renderSsrWithStorePatch(React.createElement(BottomTradingDock), {
      uiMode: 'pro',
      bottomDockOpen: true,
      bottomDockMaximized: false,
      bottomDockFullTableMode: false,
    })
    expect(dockNormalHtml).toContain('dock-maximize-toggle-btn')
    expect(dockNormalHtml).not.toContain('dock-toggle-hide-chart-btn')
    expect(dockNormalHtml).toContain('Phóng to toàn khung bảng phân tích')

    const dockFullHtml = renderSsrWithStorePatch(React.createElement(BottomTradingDock), {
      uiMode: 'pro',
      bottomDockOpen: true,
      bottomDockMaximized: true,
      bottomDockFullTableMode: true,
    })
    expect(dockFullHtml).toContain('Thu về khung chia đôi cùng đồ thị')

    const prevFull = useWorkspaceStore.getState().bottomDockFullTableMode
    try {
      useWorkspaceStore.getState().setBottomDockFullTableMode(false)
      useWorkspaceStore.getState().toggleBottomDockFullTableMode()
      expect(useWorkspaceStore.getState().bottomDockFullTableMode).toBe(true)
      // Clicking `📍 Chart` on a real campaign automatically restores the chart
      useWorkspaceStore.getState().inspectRealCampaignOnChart(SAMPLE_CAMPAIGN_SSI_LOSS)
      expect(useWorkspaceStore.getState().bottomDockFullTableMode).toBe(false)
    } finally {
      useWorkspaceStore.setState({ bottomDockFullTableMode: prevFull })
    }

    // Screener smart default + localStorage round-trip + malformed JSON fallback
    const memStorage = createMemoryStorage()
    const defaultFilter = readInitialScreenerFilterV45(memStorage)
    expect(defaultFilter.exchangeFilter).toBe('PIT_DT1_DT2')
    expect(defaultFilter.defaultLiq50k).toBe(true)
    expect(defaultFilter.hideBoCung).toBe(true)
    expect(defaultFilter.onlySafeAntiDelisting).toBe(true)
    expect(defaultFilter.v4PresetMode).toBe('tier1_only')

    persistScreenerFilterV45(
      {
        ...DEFAULT_V45_QMV_SCREENER_FILTER,
        exchangeFilter: 'ALL_VN',
        defaultLiq50k: false,
        v4PresetMode: 'none',
        minRsi: '55',
      },
      memStorage,
    )
    const restoredFilter = readInitialScreenerFilterV45(memStorage)
    expect(restoredFilter.exchangeFilter).toBe('ALL_VN')
    expect(restoredFilter.defaultLiq50k).toBe(false)
    expect(restoredFilter.v4PresetMode).toBe('none')
    expect(restoredFilter.minRsi).toBe('55')

    memStorage.setItem(SCREENER_LAST_FILTER_STORAGE_KEY, '{corrupted-json')
    expect(readInitialScreenerFilterV45(memStorage)).toEqual(DEFAULT_V45_QMV_SCREENER_FILTER)

    const screenerHtml = renderSsrWithStorePatch(React.createElement(StockScreenerTab), {
      uiMode: 'pro',
    })
    expect(screenerHtml).toContain('screener-preset-qmv-default-btn')
    expect(screenerHtml).toContain('screener-preset-all-vn-1500-btn')
    expect(screenerHtml).toContain('Toàn sàn 1,500 mã')

    // RRG default scope (`PIT_DT1_DT2`) + localStorage round-trip
    expect(readInitialRrgScopeV45(memStorage)).toBe('PIT_DT1_DT2')
    persistRrgScopeV45('HOSE', memStorage)
    expect(readInitialRrgScopeV45(memStorage)).toBe('HOSE')
    memStorage.setItem(RRG_SCOPE_STORAGE_KEY, 'NON_EXISTENT_SCOPE')
    expect(readInitialRrgScopeV45(memStorage)).toBe('PIT_DT1_DT2')

    const rrgHtml = renderSsrWithStorePatch(React.createElement(MarketBreadthRrgTab), {
      uiMode: 'pro',
    })
    expect(rrgHtml).toContain('★ PIT DT1+DT2')
  })

  it('preserves VN30F1! 0.1-tick decimal plan prices without `đ` corruption, tracks sync delete tombstones, updates newer-session live intraday quotes, and exits Full-Table on setGridLayout', () => {
    const prevNotes = useWorkspaceStore.getState().symbolPlanNotes
    const prevTombs = useWorkspaceStore.getState().symbolPlanNoteTombstones
    const prevFull = useWorkspaceStore.getState().bottomDockFullTableMode
    const prevGrid = useWorkspaceStore.getState().gridLayout
    try {
      useWorkspaceStore.setState({
        symbolPlanNotes: {},
        symbolPlanNoteTombstones: {},
        bottomDockFullTableMode: true,
        gridLayout: '1',
      })

      // 1. Selecting a chart grid layout on TopHeader exits `bottomDockFullTableMode` automatically
      useWorkspaceStore.getState().setGridLayout('4')
      expect(useWorkspaceStore.getState().bottomDockFullTableMode).toBe(false)

      // 2. HNX:VN30F1! decimal plan note preserves 0.1-point ticks without `đ` suffix or <50pt SL suppression
      useWorkspaceStore.getState().upsertSymbolPlanNote({
        ticker: 'HNX:VN30F1!',
        stance: 'TRIM_WATCH',
        triggerPriceVnd: 1345.5,
        stopLossVnd: 1339.8,
        targetPriceVnd: 1362.5,
        noteVi: 'Short S11 khi thủng 1345.5',
        updatedAtMs: 5_000,
      })
      const vn30fSaved = resolveSymbolPlanNote(
        useWorkspaceStore.getState().symbolPlanNotes,
        'HNX:VN30F1!',
      )
      expect(vn30fSaved?.triggerPriceVnd).toBe(1345.5)
      expect(vn30fSaved?.stopLossVnd).toBe(1339.8)
      expect(vn30fSaved?.targetPriceVnd).toBe(1362.5)

      // Even if holding SL is only 5.2 pts away (1345.0 vs 1339.8 < 50), derivative SL line MUST render!
      const vn30fOverlays = buildSymbolPlanNoteOverlaySpecs(vn30fSaved, 1, 1345.0)
      expect(vn30fOverlays).toHaveLength(3)
      expect(vn30fOverlays[0]?.points[0]?.value).toBeCloseTo(1345.5, 3)
      expect(vn30fOverlays[0]?.extendData.label).toContain('KH Hạ 1,345.5')
      expect(vn30fOverlays[0]?.extendData.label).not.toContain('đ')
      expect(vn30fOverlays[1]?.extendData.label).toContain('TP 1,362.5')
      expect(vn30fOverlays[2]?.points[0]?.value).toBeCloseTo(1339.8, 3)
      expect(vn30fOverlays[2]?.extendData.label).toContain('SL·KH 1,339.8')

      const vn30fPane: ChartPaneConfig = {
        slotId: 'pane-0',
        ticker: 'HNX:VN30F1!',
        interval: '15m',
        chartStyle: 'candle_solid',
        priceScale: 'normal',
        adjustment: 'splits',
        showVnBands: false,
        showCountdown: true,
        indicators: [],
      }
      const vn30fChartHtml = renderSsrWithStorePatch(
        React.createElement(KLineViewport, {
          pane: vn30fPane,
          isActive: true,
          isMultiPane: false,
          gridLayout: '1',
          onActivate: () => {},
        }),
        {
          symbolPlanNotes: useWorkspaceStore.getState().symbolPlanNotes,
        },
      )
      expect(vn30fChartHtml).toContain('Mốc 1,345.5')
      expect(vn30fChartHtml).toContain('SL 1,339.8')
      expect(vn30fChartHtml).toContain('TP 1,362.5')
      expect(vn30fChartHtml).not.toContain('1,346đ')

      // 3. Delete stamps cross-device `symbolPlanNoteTombstones` (> 5_000), re-upsert clears it
      useWorkspaceStore.getState().deleteSymbolPlanNote('HNX:VN30F1!')
      expect(
        useWorkspaceStore.getState().symbolPlanNoteTombstones['VN30F1!'],
      ).toBeGreaterThanOrEqual(5_001)
      useWorkspaceStore.getState().upsertSymbolPlanNote({
        ticker: 'HNX:VN30F1!',
        stance: 'BUY_WATCH',
        triggerPriceVnd: 1350.2,
        stopLossVnd: null,
        targetPriceVnd: null,
        noteVi: 'Đảo chiều Long',
      })
      expect(useWorkspaceStore.getState().symbolPlanNoteTombstones['VN30F1!']).toBeUndefined()

      // 4. Newer-session live quote (`2026-12-28` > `latestCandleDate = 2026-12-25`) updates `💼 Danh Mục` intraday price & `% phiên`
      const liveTsNextDay = Date.UTC(2026, 11, 28, 3, 15, 0) // 2026-12-28 10:15 ICT (Monday)
      const livePortfolioHtml = renderSsrWithStorePatch(React.createElement(CompanionHomePanel), {
        uiMode: 'companion',
        companionCard: 'portfolio',
        realPortfolioOverview: SAMPLE_OVERVIEW_V45,
        quotesMap: {
          'HOSE:FPT': {
            ticker: 'HOSE:FPT',
            exchange: 'HOSE',
            symbol: 'FPT',
            description: 'FPT Corp',
            lastPrice: 143_520,
            prevClose: 138_000,
            change: 5_520,
            changePercent: 4.0,
            volume: 3_100_000,
            pricePrecision: 0,
            vnBand: null,
            timestampMs: liveTsNextDay,
          },
        },
      })
      expect(livePortfolioHtml).toContain('143,520đ')
      expect(livePortfolioHtml).toContain('+4.00% phiên')
    } finally {
      useWorkspaceStore.setState({
        symbolPlanNotes: prevNotes,
        symbolPlanNoteTombstones: prevTombs,
        bottomDockFullTableMode: prevFull,
        gridLayout: prevGrid,
      })
    }
  })

  it('streams same-day intraday WebSocket ticks (`liveQYmd === latestCandleDate`) onto `💼 Danh Mục` & `🔔 Cần Chú Ý` with GDKHQ `prevCloseVnd` safety and protects live ticks from stale `getWatchlistSnapshots` overwrites', async () => {
    const prevQuotes = useWorkspaceStore.getState().quotesMap
    const prevOverview = useWorkspaceStore.getState().realPortfolioOverview
    const prevReplay = useWorkspaceStore.getState().replay
    const prevAsOf = useWorkspaceStore.getState().yumekoAsOf
    const sessionOpenTs = Date.UTC(2026, 11, 25, 2, 0, 0) // 2026-12-25 09:00 ICT (Friday D1 bar open)
    const intradayTickTs = Date.UTC(2026, 11, 25, 3, 30, 0) // 2026-12-25 10:30 ICT (Friday live WS tick)
    try {
      // Seed session-open bar snapshots (same weekday session `2026-12-25` as `latestCandleDate`)
      useWorkspaceStore.setState({
        replay: null,
        yumekoAsOf: null,
        realPortfolioOverview: SAMPLE_OVERVIEW_V45,
        quotesMap: {
          'HOSE:VNINDEX': {
            ticker: 'HOSE:VNINDEX',
            exchange: 'HOSE',
            symbol: 'VNINDEX',
            description: 'VN-Index',
            lastPrice: 1280.0,
            prevClose: 1275.0,
            change: 5.0,
            changePercent: 0.39,
            volume: 0,
            rvol20: 0,
            avgVol20: 600_000_000,
            pricePrecision: 2,
            vnBand: null,
            timestampMs: sessionOpenTs,
          },
          'HOSE:FPT': {
            ticker: 'HOSE:FPT',
            exchange: 'HOSE',
            symbol: 'FPT',
            description: 'FPT',
            lastPrice: 138_000,
            prevClose: 135_000,
            change: 3_000,
            changePercent: 2.22,
            volume: 1_400_000,
            rvol20: 0.7,
            avgVol20: 2_000_000,
            pricePrecision: 0,
            vnBand: null,
            timestampMs: sessionOpenTs,
          },
        },
      })

      // 1. Same-day live WS tick on FPT (`141,750đ`) even with unadjusted pre-dividend WS `prev_close = 145,000`
      // MUST anchor intraday delta to causal GDKHQ-safe `h.prevCloseVnd = 135,000` (+5.00%, NOT -2.24%!)
      useWorkspaceStore.getState().applyLiveQuote({
        ticker: 'HOSE:FPT',
        exchange: 'HOSE',
        symbol: 'FPT',
        last_price: 141_750,
        prev_close: 145_000,
        change: -3_250,
        change_percent: -2.24,
        volume: 3_600_000,
        timestamp_ms: intradayTickTs,
      })
      // Live VNINDEX volume tick after 0-volume pre-open recomputes `rvol20 = 900M / 600M = 1.50`
      useWorkspaceStore.getState().applyLiveQuote({
        ticker: 'HOSE:VNINDEX',
        exchange: 'HOSE',
        symbol: 'VNINDEX',
        last_price: 1289.25,
        prev_close: 1275.0,
        change: 14.25,
        change_percent: 1.12,
        volume: 900_000_000,
        timestamp_ms: intradayTickTs,
      })

      expect(useWorkspaceStore.getState().quotesMap['HOSE:FPT']?.isLiveQuote).toBe(true)
      expect(useWorkspaceStore.getState().quotesMap['HOSE:FPT']?.rvol20).toBeCloseTo(1.8, 4)
      expect(useWorkspaceStore.getState().quotesMap['HOSE:VNINDEX']?.rvol20).toBeCloseTo(1.5, 4)

      // 2. Subsequent `getWatchlistSnapshots` returning the 09:00 ICT session-open D1 bar MUST NOT clobber the 10:30 ICT live tick,
      // while hydrating `vnBand` & `description` metadata!
      const spySnaps = vi.spyOn(api, 'getWatchlistSnapshots').mockResolvedValueOnce([
        {
          ticker: 'HOSE:FPT',
          exchange: 'HOSE',
          symbol: 'FPT',
          description: 'Công ty Cổ phần FPT',
          lastPrice: 138_000,
          prevClose: 135_000,
          change: 3_000,
          changePercent: 2.22,
          volume: 1_400_000,
          rvol20: 0.7,
          avgVol20: 2_000_000,
          pricePrecision: 0,
          vnBand: {
            venue: 'HOSE',
            label: '±7%',
            reference: 135_000,
            ceiling: 144_400,
            floor: 125_600,
            tickSize: 100,
          },
          timestampMs: sessionOpenTs,
        },
      ])
      await useWorkspaceStore.getState().refreshWatchlistQuotes(false)
      spySnaps.mockRestore()

      const fptAfterRefresh = useWorkspaceStore.getState().quotesMap['HOSE:FPT']!
      expect(fptAfterRefresh.lastPrice).toBe(141_750)
      expect(fptAfterRefresh.isLiveQuote).toBe(true)
      expect(fptAfterRefresh.rvol20).toBeCloseTo(1.8, 4)
      expect(fptAfterRefresh.vnBand?.ceiling).toBe(144_400)
      expect(fptAfterRefresh.description).toBe('Công ty Cổ phần FPT')

      // Newer-day bar snapshot (`2026-12-28 09:00 ICT` Monday) cleanly supersedes Friday's live quote
      const nextDaySnap = mergeWatchlistSnapshotPreservingLiveQuote(fptAfterRefresh, {
        ...fptAfterRefresh,
        isLiveQuote: undefined,
        lastPrice: 142_900,
        volume: 800_000,
        rvol20: 0.4,
        timestampMs: Date.UTC(2026, 11, 28, 2, 0, 0),
      })
      expect(nextDaySnap.lastPrice).toBe(142_900)
      expect(nextDaySnap.isLiveQuote).toBeUndefined()

      // 3. Render `💼 Danh Mục` & `Market Pulse Strip` with same-day live quotes
      const portfolioHtml = renderSsrWithStorePatch(React.createElement(CompanionHomePanel), {
        uiMode: 'companion',
        companionCard: 'portfolio',
        realPortfolioOverview: SAMPLE_OVERVIEW_V45,
        quotesMap: useWorkspaceStore.getState().quotesMap,
      })
      expect(portfolioHtml).toContain('market-pulse-vni-rvol')
      expect(portfolioHtml).toContain('RVol 1.5x')
      expect(portfolioHtml).toContain('141,750đ')
      expect(portfolioHtml).toContain('+5.00% phiên')
      expect(portfolioHtml).toContain('RVol 1.8x')
      // FPT (+10.125 tr) + SSI (+0.35 tr) = +10.475 tr -> +10.5 tr (+2.12% on 495.15 tr prevNav)
      expect(portfolioHtml).toContain('+10.5 tr (+2.12%)')

      // Historical PIT lock (`yumekoAsOf = '2026-12-24'`) blocks future `2026-12-25` live quote
      const pitLockedMetrics = resolveEffectiveHoldingLiveMetrics(
        SAMPLE_OVERVIEW_V45.shield.holdings[0]!,
        fptAfterRefresh,
        false,
        '2026-12-24',
      )
      expect(pitLockedMetrics.useLiveQuote).toBe(false)
      expect(pitLockedMetrics.effMarketPriceVnd).toBe(138_000)

      // 4. Same-day intraday SL proximity (`< 2%`) & SL breach (`< 0%`) dynamically trigger in `🔔 Cần Chú Ý`
      useWorkspaceStore.getState().applyLiveQuote({
        ticker: 'HOSE:FPT',
        exchange: 'HOSE',
        symbol: 'FPT',
        last_price: 122_500, // +1.47% above FPT SL 120,720 -> `< 2%` proximity alert!
        prev_close: 135_000,
        change: -12_500,
        change_percent: -9.26,
        volume: 4_100_000,
        timestamp_ms: intradayTickTs + 60_000,
      })
      useWorkspaceStore.getState().applyLiveQuote({
        ticker: 'HOSE:SSI',
        exchange: 'HOSE',
        symbol: 'SSI',
        last_price: 33_500, // -1.00% below SSI SL 33,840 -> escalates to `🔴 Gãy SL Keylevel`!
        prev_close: 34_112.5,
        change: -612.5,
        change_percent: -1.8,
        volume: 8_500_000,
        timestamp_ms: intradayTickTs + 60_000,
      })

      const oppBreachHtml = renderSsrWithStorePatch(React.createElement(CompanionHomePanel), {
        uiMode: 'companion',
        companionCard: 'opportunities',
        realPortfolioOverview: SAMPLE_OVERVIEW_V45,
        quotesMap: useWorkspaceStore.getState().quotesMap,
        alerts: [],
        symbolPlanNotes: {},
      })
      expect(oppBreachHtml).toContain('🔔 Cần Chú Ý (2)')
      expect(oppBreachHtml).toContain('Thị giá 122,500đ vs SL 120,720đ (+1.5%)')
      expect(oppBreachHtml).toContain('🔴 Gãy SL Keylevel')
      expect(oppBreachHtml).toContain('Thị giá 33,500đ vs SL 33,840đ (-1.0%)')

      // Intraday recovery above +2% clears the SL alert
      useWorkspaceStore.getState().applyLiveQuote({
        ticker: 'HOSE:SSI',
        exchange: 'HOSE',
        symbol: 'SSI',
        last_price: 35_000, // +3.43% above SL 33,840
        prev_close: 34_112.5,
        change: 887.5,
        change_percent: 2.6,
        volume: 9_200_000,
        timestamp_ms: intradayTickTs + 120_000,
      })
      const oppRecoveredHtml = renderSsrWithStorePatch(React.createElement(CompanionHomePanel), {
        uiMode: 'companion',
        companionCard: 'opportunities',
        realPortfolioOverview: SAMPLE_OVERVIEW_V45,
        quotesMap: useWorkspaceStore.getState().quotesMap,
        alerts: [],
        symbolPlanNotes: {},
      })
      expect(oppRecoveredHtml).toContain('🔔 Cần Chú Ý (1)')
      expect(oppRecoveredHtml).not.toContain('33,500đ')
    } finally {
      useWorkspaceStore.setState({
        quotesMap: prevQuotes,
        realPortfolioOverview: prevOverview,
        replay: prevReplay,
        yumekoAsOf: prevAsOf,
      })
    }

    // Web fallback snapshots also populate finite causal `rvol20` & `avgVol20` for VNINDEX
    const [vniFallback] = webFallbackApi.getWatchlistSnapshots(['HOSE:VNINDEX'])
    expect(vniFallback?.rvol20).toBeTypeOf('number')
    expect(vniFallback?.rvol20).toBeGreaterThan(0)
    expect(vniFallback?.avgVol20).toBeTypeOf('number')
    expect(vniFallback?.avgVol20).toBeGreaterThan(0)
  })

  it('restores chart on `141 Chiến dịch` row double-click while ignoring double-clicks inside interactive `<button>` controls', () => {
    const campaignsHtml = renderSsrWithStorePatch(
      React.createElement(RealPortfolioAndForensicsTab, { initialSubTab: 'campaigns' }),
      {
        uiMode: 'pro',
        bottomDockOpen: true,
        bottomDockFullTableMode: true,
        realPortfolioOverview: SAMPLE_OVERVIEW_V45,
        personalForensics: SAMPLE_FORENSICS_V45,
      },
    )
    expect(campaignsHtml).toContain('real-campaigns-table')
    expect(campaignsHtml).toContain('real-campaign-row-SSI-2025-01')

    const prevFull = useWorkspaceStore.getState().bottomDockFullTableMode
    const prevInspected = useWorkspaceStore.getState().inspectedRealCampaign
    const prevPanes = useWorkspaceStore.getState().panes
    try {
      useWorkspaceStore.setState({
        uiMode: 'pro',
        bottomDockFullTableMode: true,
        inspectedRealCampaign: null,
      })

      // 1. Double-click originating inside a `<button>` (or `<svg>` child inside `<button>`) is ignored
      const buttonTarget = {
        closest: (sel: string) => (sel.includes('button') ? {} : null),
      } as unknown as EventTarget
      const svgInsideButtonTarget = {
        parentElement: buttonTarget,
      } as unknown as EventTarget

      expect(
        handleCampaignRowDoubleClick(
          buttonTarget,
          SAMPLE_CAMPAIGN_SSI_LOSS,
          useWorkspaceStore.getState().inspectRealCampaignOnChart,
        ),
      ).toBe(false)
      expect(
        handleCampaignRowDoubleClick(
          svgInsideButtonTarget,
          SAMPLE_CAMPAIGN_SSI_LOSS,
          useWorkspaceStore.getState().inspectRealCampaignOnChart,
        ),
      ).toBe(false)
      expect(useWorkspaceStore.getState().bottomDockFullTableMode).toBe(true)
      expect(useWorkspaceStore.getState().inspectedRealCampaign).toBeNull()

      // 2. Double-click on a `<td>` cell restores the chart (`bottomDockFullTableMode = false`) & pins campaign
      const tdCellTarget = {
        closest: () => null,
      } as unknown as EventTarget
      expect(
        handleCampaignRowDoubleClick(
          tdCellTarget,
          SAMPLE_CAMPAIGN_SSI_LOSS,
          useWorkspaceStore.getState().inspectRealCampaignOnChart,
        ),
      ).toBe(true)
      expect(useWorkspaceStore.getState().bottomDockFullTableMode).toBe(false)
      expect(useWorkspaceStore.getState().inspectedRealCampaign?.campaignId).toBe('SSI-2025-01')
      const activeSlot = useWorkspaceStore.getState().activeSlotId
      const activePane = useWorkspaceStore
        .getState()
        .panes.find((p) => p.slotId === activeSlot)
      expect(activePane?.ticker).toBe('HOSE:SSI')
    } finally {
      useWorkspaceStore.setState({
        bottomDockFullTableMode: prevFull,
        inspectedRealCampaign: prevInspected,
        panes: prevPanes,
      })
    }
  })

  it('handles 1:2 ex-stock-split live ticks without double-adjustment, preserves price-only WS ticks across higher-volume bar refreshes, blocks pre-open stale/orderbook noise, guards Market Pulse PIT, and tracks -6% hard-SL & bare-ticker HNX plan notes', async () => {
    const prevQuotes = useWorkspaceStore.getState().quotesMap
    const prevOverview = useWorkspaceStore.getState().realPortfolioOverview
    const prevNotes = useWorkspaceStore.getState().symbolPlanNotes
    const prevReplay = useWorkspaceStore.getState().replay
    const prevAsOf = useWorkspaceStore.getState().yumekoAsOf

    const fridayCloseTs = Date.UTC(2026, 11, 25, 7, 45, 0) // 2026-12-25 14:45 ICT
    const mondayOpenTs = Date.UTC(2026, 11, 28, 2, 0, 0) // 2026-12-28 09:00 ICT
    const mondayPreopenTs = Date.UTC(2026, 11, 28, 2, 5, 0) // 2026-12-28 09:05 ICT
    const mondayIntradayTs = Date.UTC(2026, 11, 28, 3, 30, 5) // 2026-12-28 10:30:05 ICT

    try {
      // 1. Ex-stock-split (`1:2` bonus share split, pre-split 60,000 -> post-split GDKHQ ref 30,000):
      // `personal_store.rs` head-scale guard already emits `prevCloseVnd = 30_000` (`splitFactorK = 1`),
      // while live WS ticks stream post-split `32_100` (even if WS `prev_close` still reports pre-split `60_000`!).
      // `resolveEffectiveHoldingLiveMetrics` MUST compute +7.00% (+4.2M VND on 2,000 shares), never double-adjusting!
      const splitHolding = {
        ...SAMPLE_OVERVIEW_V45.shield.holdings[0]!,
        symbol: 'MBB',
        canonicalTicker: 'HOSE:MBB',
        quantity: 2_000,
        sellableQty: 2_000,
        avgCostVnd: 25_000,
        marketPriceVnd: 31_200,
        prevCloseVnd: 30_000,
        dayChangePct: 4.0,
        dayPnlVnd: 2_400_000,
        dayRvol20: 1.2,
        currentCloseSplits: 31_200,
        splitFactorK: 1,
        stopLossKeylevelVnd: 28_500,
        latestCandleDate: '2026-12-28',
      }
      const splitMetrics = resolveEffectiveHoldingLiveMetrics(
        splitHolding,
        {
          ticker: 'HOSE:MBB',
          exchange: 'HOSE',
          symbol: 'MBB',
          description: 'MBBank',
          lastPrice: 32_100,
          prevClose: 60_000, // unadjusted pre-split WS prev_close must be ignored in favor of GDKHQ prevCloseVnd!
          change: -27_900,
          changePercent: -46.5,
          volume: 12_000_000,
          rvol20: 1.6,
          avgVol20: 7_500_000,
          isLiveQuote: true,
          pricePrecision: 0,
          vnBand: null,
          timestampMs: mondayIntradayTs,
        },
        false,
        null,
      )
      expect(splitMetrics.useLiveQuote).toBe(true)
      expect(splitMetrics.effMarketPriceVnd).toBe(32_100)
      expect(splitMetrics.dayChangePct).toBeCloseTo(7.0, 4)
      expect(splitMetrics.dayPnlVnd).toBeCloseTo(4_200_000, 1)
      expect(splitMetrics.effUnrealizedPnlVnd).toBeCloseTo(14_200_000, 1)

      // 2. Monday pre-open (`09:00–09:14 ICT`):
      // - Stale Friday `lp_time` WS echo (`2026-12-25 < 2026-12-28`) MUST NOT clobber Monday's 0-volume pre-open snapshot!
      // - Pre-open ATO `bid`/`ask`-only WS packet (`last_price: null`) updates orderbook without stamping `isLiveQuote: true`!
      useWorkspaceStore.setState({
        replay: null,
        yumekoAsOf: null,
        symbolPlanNotes: {},
        quotesMap: {
          'HOSE:FPT': {
            ticker: 'HOSE:FPT',
            exchange: 'HOSE',
            symbol: 'FPT',
            description: 'FPT Corp',
            lastPrice: 138_000,
            prevClose: 138_000,
            change: 0,
            changePercent: 0,
            volume: 0,
            rvol20: 0,
            avgVol20: 2_000_000,
            pricePrecision: 0,
            vnBand: null,
            timestampMs: mondayOpenTs,
          },
          'HOSE:VNINDEX': {
            ticker: 'HOSE:VNINDEX',
            exchange: 'HOSE',
            symbol: 'VNINDEX',
            description: 'VN-Index',
            lastPrice: 1295.4,
            prevClose: 1280.0,
            change: 15.4,
            changePercent: 1.2,
            volume: 900_000_000,
            rvol20: 1.5,
            avgVol20: 600_000_000,
            isLiveQuote: true,
            pricePrecision: 2,
            vnBand: null,
            timestampMs: mondayIntradayTs,
          },
        },
      })

      useWorkspaceStore.getState().applyLiveQuote({
        ticker: 'HOSE:FPT',
        exchange: 'HOSE',
        symbol: 'FPT',
        last_price: 138_000,
        prev_close: 135_000,
        change: 3_000,
        change_percent: 2.22,
        volume: 2_400_000,
        timestamp_ms: fridayCloseTs,
      })
      expect(useWorkspaceStore.getState().quotesMap['HOSE:FPT']?.changePercent).toBe(0)
      expect(useWorkspaceStore.getState().quotesMap['HOSE:FPT']?.volume).toBe(0)
      expect(useWorkspaceStore.getState().quotesMap['HOSE:FPT']?.isLiveQuote).toBeFalsy()

      useWorkspaceStore.getState().applyLiveQuote({
        ticker: 'HOSE:FPT',
        exchange: 'HOSE',
        symbol: 'FPT',
        last_price: null,
        prev_close: null,
        change: null,
        change_percent: null,
        volume: null,
        bid: 138_500,
        ask: 139_000,
        timestamp_ms: mondayPreopenTs,
      })
      expect(useWorkspaceStore.getState().quotesMap['HOSE:FPT']?.bid).toBe(138_500)
      expect(useWorkspaceStore.getState().quotesMap['HOSE:FPT']?.isLiveQuote).toBeFalsy()
      expect(useWorkspaceStore.getState().quotesMap['HOSE:FPT']?.timestampMs).toBe(mondayOpenTs)

      // 3. Interleaved price-only intraday WS packet (`last_price: 142_200, volume: null`) + `getWatchlistSnapshots`
      // returning a D1 bar with higher cumulative `snap.volume = 3_500_000`:
      // MUST preserve `lastPrice = 142_200` & `isLiveQuote = true` while monotonically advancing `volume` & `rvol20`!
      useWorkspaceStore.getState().applyLiveQuote({
        ticker: 'HOSE:FPT',
        exchange: 'HOSE',
        symbol: 'FPT',
        last_price: 140_500,
        prev_close: null,
        change: null,
        change_percent: null,
        volume: 1_400_000,
        timestamp_ms: mondayIntradayTs - 10_000,
      })
      useWorkspaceStore.getState().applyLiveQuote({
        ticker: 'HOSE:FPT',
        exchange: 'HOSE',
        symbol: 'FPT',
        last_price: 142_200,
        prev_close: null,
        change: null,
        change_percent: null,
        volume: null, // price-only delta packet!
        timestamp_ms: mondayIntradayTs,
      })
      const curPriceOnly = useWorkspaceStore.getState().quotesMap['HOSE:FPT']!
      expect(curPriceOnly.lastPrice).toBe(142_200)
      expect(curPriceOnly.volume).toBe(1_400_000)

      const mergedSameDay = mergeWatchlistSnapshotPreservingLiveQuote(curPriceOnly, {
        ticker: 'HOSE:FPT',
        exchange: 'HOSE',
        symbol: 'FPT',
        description: 'FPT Corp',
        lastPrice: 141_600,
        prevClose: 138_000,
        change: 3_600,
        changePercent: 2.61,
        volume: 3_500_000,
        rvol20: 1.75,
        avgVol20: 2_000_000,
        pricePrecision: 0,
        vnBand: null,
        timestampMs: mondayOpenTs,
      })
      expect(mergedSameDay.lastPrice).toBe(142_200)
      expect(mergedSameDay.isLiveQuote).toBe(true)
      expect(mergedSameDay.volume).toBe(3_500_000)
      expect(mergedSameDay.rvol20).toBeCloseTo(1.75, 4)

      // 4. Market Pulse Strip suppresses future 2026-12-28 `HOSE:VNINDEX` live quote under historical PIT `yumekoAsOf`
      const pitPulseHtml = renderSsrWithStorePatch(React.createElement(CompanionHomePanel), {
        uiMode: 'companion',
        companionCard: 'plan',
        yumekoAsOf: '2025-06-15',
        quotesMap: useWorkspaceStore.getState().quotesMap,
      })
      expect(pitPulseHtml).not.toContain('1,295.40')
      expect(pitPulseHtml).not.toContain('market-pulse-vni-rvol')
      expect(pitPulseHtml).toContain('Phiên 15/06')

      // 5. Mechanical `-6.0%` hard-SL breach remains flagged on live WS ticks even when `stopLossKeylevelVnd` (`SMA50*0.97`) sits lower,
      // bare-ticker HNX `SymbolPlanNoteV1` (`'PVS'`) resolves `HNX:PVS` in `refreshWatchlistQuotes` & `🔔 Cần Chú Ý`,
      // and `RealPortfolioAndForensicsTab` `holdings` stays coherent with live WS prices!
      const mechSlOverview: CompanionPortfolioOverviewDto = {
        ...SAMPLE_OVERVIEW_V45,
        shield: {
          ...SAMPLE_OVERVIEW_V45.shield,
          holdings: [
            {
              ...SAMPLE_OVERVIEW_V45.shield.holdings[0]!,
              symbol: 'VHM',
              canonicalTicker: 'HOSE:VHM',
              quantity: 1_000,
              sellableQty: 1_000,
              avgCostVnd: 100_000,
              marketPriceVnd: 93_500,
              prevCloseVnd: 96_000,
              stopLossKeylevelVnd: 89_240, // SMA50 * 0.97 below -6% mechanical SL (94,000)
              distToStopLossPct: 4.77,
              actionTier: 'ACTION_BREACH_SL',
              latestCandleDate: '2026-12-28',
            },
          ],
        },
      }
      useWorkspaceStore.setState({
        realPortfolioOverview: mechSlOverview,
        symbolPlanNotes: {
          PVS: {
            ticker: 'PVS',
            stance: 'BUY_WATCH',
            triggerPriceVnd: 42_000,
            stopLossVnd: 39_500,
            targetPriceVnd: 47_000,
            noteVi: 'Chờ vượt 42k nổ vol',
            updatedAtMs: 9_000,
          },
        },
      })
      useWorkspaceStore.getState().applyLiveQuote({
        ticker: 'HOSE:VHM',
        exchange: 'HOSE',
        symbol: 'VHM',
        last_price: 93_200, // -6.8% vs avgCost 100k (<= 94k mech SL), +4.44% vs 89,240
        prev_close: null,
        change: null,
        change_percent: null,
        volume: 5_000_000,
        timestamp_ms: mondayIntradayTs,
      })
      useWorkspaceStore.getState().applyLiveQuote({
        ticker: 'HNX:PVS',
        exchange: 'HNX',
        symbol: 'PVS',
        last_price: 41_800, // within 0.48% (<= 1.5%) of 42,000 trigger!
        prev_close: null,
        change: null,
        change_percent: null,
        volume: 4_200_000,
        timestamp_ms: mondayIntradayTs,
      })

      let requestedTickers: string[] = []
      const spyRefresh = vi
        .spyOn(api, 'getWatchlistSnapshots')
        .mockImplementationOnce(async (tks) => {
          requestedTickers = tks
          return []
        })
      await useWorkspaceStore.getState().refreshWatchlistQuotes(false)
      spyRefresh.mockRestore()
      expect(requestedTickers).toContain('HNX:PVS')

      const oppHtml = renderSsrWithStorePatch(React.createElement(CompanionHomePanel), {
        uiMode: 'companion',
        companionCard: 'opportunities',
        realPortfolioOverview: mechSlOverview,
        quotesMap: useWorkspaceStore.getState().quotesMap,
        symbolPlanNotes: useWorkspaceStore.getState().symbolPlanNotes,
        alerts: [],
      })
      expect(oppHtml).toContain('🔔 Cần Chú Ý (2)')
      expect(oppHtml).toContain('VHM')
      expect(oppHtml).toContain('🔴 Gãy SL Keylevel')
      expect(oppHtml).toContain('Thị giá 93,200đ vs SL 94,000đ (-0.9%)')
      expect(oppHtml).toContain('PVS')
      expect(oppHtml).toContain('🎯 Sát mốc kích hoạt')

      const dockHoldingsHtml = renderSsrWithStorePatch(
        React.createElement(RealPortfolioAndForensicsTab, { initialSubTab: 'holdings' }),
        {
          uiMode: 'pro',
          realPortfolioOverview: mechSlOverview,
          quotesMap: useWorkspaceStore.getState().quotesMap,
        },
      )
      expect(dockHoldingsHtml).toContain('93,200 ₫')
      expect(dockHoldingsHtml).toContain('-6.80%')
    } finally {
      useWorkspaceStore.setState({
        quotesMap: prevQuotes,
        realPortfolioOverview: prevOverview,
        symbolPlanNotes: prevNotes,
        replay: prevReplay,
        yumekoAsOf: prevAsOf,
      })
    }
  })
})
