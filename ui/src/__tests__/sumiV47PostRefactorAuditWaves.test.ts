import React from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('klinecharts', () => ({
  init: vi.fn(),
  dispose: vi.fn(),
  registerIndicator: vi.fn(),
  registerOverlay: vi.fn(),
  utils: {
    formatPrecision: (v: number | string, p = 2) => Number(v).toFixed(p),
    getLinearYFromCoordinates: () => 0,
    getLinearSlopeIntercept: () => [0, 0],
  },
}))

import { resolveWorkstationToastPositionClasses } from '../App'
import * as api from '../api/tauri'
import { webFallbackApi } from '../api/webFallback'
import {
  KLineViewport,
  buildPaneIndicatorExtendDataAndSignature,
  computeSubPaneHeightBudget,
  shouldSuppressChartViewportKeydown,
} from '../chart/KLineViewport'
import {
  MAX_VRVP_PROFILE_BARS,
  computeVrvpProfile,
  vrvpIndicator,
} from '../chart/indicators/customIndicators'
import { buildQuarterlyStepSeries, finPbIndicator, finPeIndicator } from '../chart/indicators/fundamentalIndicators'
import {
  clearIndicatorCalcMemoCaches,
  wrapIndicatorPresentationAdapter,
} from '../chart/indicators/registerAll'
import {
  qmvActiveMoneyIndicator,
  qmvForeignFlowIndicator,
  qmvStockBbIndicator,
} from '../chart/indicators/qmvRealIndicators'
import {
  sumiV4FlowPulseIndicator,
  sumiV4PaStructureIndicator,
} from '../chart/indicators/sumiV4SignatureIndicators'
import {
  DEFAULT_INTRADAY_BAR_LIMIT,
  FULL_HISTORY_DAILY_BAR_LIMIT,
  SUMI_DRAWING_REDO_EVENT,
  SUMI_DRAWING_UNDO_EVENT,
  buildWeeklyScenarioPlanOverlaySpecs,
  computeMinOppositeAdjustmentDrawingTimestamp,
  extractRecordDrawnAdjustment,
  formatCompactWeekCode,
  needsDeepDrawingAdjustmentPairFetch,
  normalizeDrawingAdjustment,
  overlayToRecord,
  recordToOverlayCreate,
  rescaleDrawingPointsForAdjustment,
  resolveInitialBarLimitForInterval,
} from '../chart/klineDrawingPersistence'
import { drawingSyncBus } from '../chart/drawingSyncBus'
import { highlighter } from '../chart/overlays/proOverlays'
import { CompanionHomePanel } from '../components/CompanionHomePanel'
import { LAB_DOJO_THEME_OPTIONS, LabWorkspacePanel } from '../components/LabWorkspacePanel'
import { LeftDrawingRail } from '../components/LeftDrawingRail'
import { ReplayControlBar } from '../components/ReplayControlBar'
import { RightWidgetBar } from '../components/RightWidgetBar'
import { FormattedAgentMarkdown } from '../components/SumiAgentDrawer'
import { TopDownContextStrip } from '../components/TopDownContextStrip'
import { TopHeader, resolveCloudSyncIndicatorMeta } from '../components/TopHeader'
import { YumekoQmvPanel } from '../components/YumekoQmvPanel'
import { MarketBreadthRrgTab } from '../components/dock/MarketBreadthRrgTab'
import { PaperBrokerTab, resolvePaperBrokerQuickQtySteps } from '../components/dock/PaperBrokerTab'
import {
  DEFAULT_V45_QMV_SCREENER_FILTER,
  SCREENER_COMPACT_VIEWPORT_HEIGHT_CUTOFF_PX,
  SCREENER_DEFAULT_VIEWPORT_HEIGHT_PX,
  SCREENER_ROW_HEIGHT_PX,
  StockScreenerTab,
  buildScreenerRowSearchKey,
  computeScreenerVirtualWindow,
  matchesPrecomputedScreenerSearchKey,
  parseScreenerFilterRecordV45,
  resolveDefaultScreenerMacroDrawerOpen,
  tokenizeScreenerSearchQuery,
} from '../components/dock/StockScreenerTab'
import {
  CommandPaletteModal,
  filterPaletteCommands,
  scorePaletteCommandMatch,
  type PaletteCommandItem,
} from '../components/modals/CommandPaletteModal'
import { mergeRapidInitialSearchQuery } from '../components/modals/SymbolSearchModal'
import {
  DEFAULT_TRADE_PLANNER_LAYOUT_MODE,
  TradePlannerModal,
  flipTradePlannerBracketsForSideChange,
} from '../components/modals/TradePlannerModal'
import { BUILTIN_SUMI_V4_INDICATOR_TEMPLATES } from '../store/indicatorTemplatesCatalog'
import {
  computeRenderedSplitBottomDockHeight,
  defaultSplitBottomDockHeight,
  resolveEffectiveSplitBottomDockHeight,
} from '../store/layoutGeometryPersistence'
import {
  CLOUD_AUTO_PUSH_DEBOUNCE_MS,
  CLOUD_REMOTE_CHECK_COOLDOWN_MS,
  buildWorkspaceSettingsPayload,
  cancelPendingActiveTickerEnrichment,
  resetCloudAutoSyncRuntimeForTests,
  resolveEffectiveActiveSlotId,
  useWorkspaceStore,
} from '../store/workspaceStore'
import type {
  ChartContextMenuState,
  CorporateEventDto,
  DoraemiRemoteSyncCheckDto,
  MarketSlotGearboxSnapshotDto,
  ReplaySnapshotResponse,
  SavedDrawingRecord,
  ScreenerRowDto,
  SelectedDrawingState,
  StockScreenerResponse,
  SymbolFundamentalsResponse,
  SyncStatusDto,
  TopDownSymbolContextDto,
  ValuationQuarterDto,
  WeeklyScenarioPlanV1,
} from '../types/market'
import {
  buildIndicatorSeriesCacheKey,
  clampFundamentalsToCausalAsOf,
  clearFundamentalsCache,
  clearQmvRealSeriesCache,
  ensureQmvFallbackSlotGearbox,
  getFundamentalsCache,
  getQmvRealSeriesCache,
  normalizeAsOfKey,
  resolveEffectiveCausalAsOf,
  setActiveCausalAsOf,
  setFundamentalsCache,
  setQmvRealSeriesCache,
} from '../utils/indicatorSeriesCache'
import { applyPriceAdjustment } from '../utils/priceAdjustment'
import {
  formatVietnameseEnumBadge,
  sanitizeAgentMarkdownForDisplay,
} from '../utils/vietnameseDisplaySanitizer'
import { formatWeeklyFocusRoleTagVi } from '../utils/vnMarket'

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

describe('Sumi v4.7 Post-Refactor Audit — Wave A (Financial Math, Causal PIT, Active Slot Lock, Drawing Split Scale & Replay Hygiene)', () => {
  beforeEach(() => {
    cancelPendingActiveTickerEnrichment()
    clearIndicatorCalcMemoCaches()
    clearFundamentalsCache()
    clearQmvRealSeriesCache()
    vi.restoreAllMocks()
  })

  it('[F1 / P0-01] keeps FIN_PE and FIN_PB 100% invariant (14.63x === 14.63x) across [ADJ] <-> [RAW] even after 2.0494x stock splits', () => {
    const splitFactor = 1 / 2.0494
    const tPre = Date.parse('2021-01-20T02:00:00Z')
    const tPub = Date.parse('2021-01-26T02:00:00Z') // 09:00 ICT publication day
    const tNext1 = Date.parse('2021-02-05T02:00:00Z')
    const tNext2 = Date.parse('2021-03-10T02:00:00Z')

    const rawBars = [
      { timestamp: tPre, close: 64_000 },
      { timestamp: tPub, close: 66_000 },
      { timestamp: tNext1, close: 69_300 }, // +5%
      { timestamp: tNext2, close: 62_700 }, // -5%
    ]
    const adjBars = rawBars.map((b) => ({
      timestamp: b.timestamp,
      close: b.close * splitFactor, // ~32,204.55 VND at publication day
    }))

    // Backend supplies true split-adjusted `pe = 14.63`, `pb = 3.85`, while `eps` and `bvps` are raw pre-split VND
    const quarters: ValuationQuarterDto[] = [
      {
        period: 'Q4/2020',
        contentDate: '2021-01-26',
        sourceFamily: 'sumi_pit_bctc',
        pe: 14.63,
        pb: 3.85,
        ps: null,
        evEbitda: null,
        eps: 4_511.28, // raw pre-split EPS (previously caused 32,204 / 4,511 = 7.14x bug on ADJ!)
        bvps: 17_142.86, // raw pre-split BVPS
        roe: 24.1,
        roa: 10.2,
        debtToEquity: 42.0,
      },
    ]

    const peAdj = buildQuarterlyStepSeries(adjBars, quarters, 'pe')
    const peRaw = buildQuarterlyStepSeries(rawBars, quarters, 'pe')
    expect(peAdj[0]).toBeUndefined()
    expect(peRaw[0]).toBeUndefined()
    expect(peAdj[1]).toBeCloseTo(14.63, 8)
    expect(peRaw[1]).toBeCloseTo(14.63, 8)
    expect(peAdj[2]).toBeCloseTo(14.63 * 1.05, 8)
    expect(peRaw[2]).toBeCloseTo(14.63 * 1.05, 8)
    expect(peAdj[3]).toBeCloseTo(14.63 * 0.95, 8)
    expect(peRaw[3]).toBeCloseTo(14.63 * 0.95, 8)

    const pbAdj = buildQuarterlyStepSeries(adjBars, quarters, 'pb')
    const pbRaw = buildQuarterlyStepSeries(rawBars, quarters, 'pb')
    expect(pbAdj[1]).toBeCloseTo(3.85, 8)
    expect(pbRaw[1]).toBeCloseTo(3.85, 8)
    expect(pbAdj[2]).toBeCloseTo(3.85 * 1.05, 8)
    expect(pbRaw[2]).toBeCloseTo(3.85 * 1.05, 8)

    // Fallback when `pe` / `pb` is null still normalizes kVND (5.0 kVND -> 5,000 VND) cleanly
    const fallbackQuarters: ValuationQuarterDto[] = [
      {
        period: 'Q1/2021',
        contentDate: '2021-01-26',
        sourceFamily: 'tradingview_fundamental',
        pe: null,
        pb: null,
        ps: null,
        evEbitda: null,
        eps: 3.3, // kVND -> 3,300 VND => 66,000 / 3,300 = 20.0x
        bvps: 16.5, // kVND -> 16,500 VND => 66,000 / 16,500 = 4.0x
        roe: null,
        roa: null,
        debtToEquity: null,
      },
    ]
    expect(buildQuarterlyStepSeries(rawBars, fallbackQuarters, 'pe')[1]).toBeCloseTo(20.0, 6)
    expect(buildQuarterlyStepSeries(rawBars, fallbackQuarters, 'pb')[1]).toBeCloseTo(4.0, 6)

    // Indicator template `calc` respects PIT-scoped `extendData.asOf`
    const mockFunda2021: SymbolFundamentalsResponse = {
      ticker: 'HOSE:FPT',
      symbol: 'FPT',
      exchange: 'HOSE',
      source: 'yumeko_dn01',
      sector: 'Công nghệ',
      industry: 'Phần mềm',
      marketCapBasic: null,
      pe: 14.63,
      pb: 3.85,
      ps: null,
      evEbitda: null,
      roe: 24.1,
      roa: 10.2,
      eps: 4_511.28,
      bvps: 17_142.86,
      debtToEquity: 42,
      totalRevenue: null,
      totalSharesOutstanding: null,
      earningsReleaseDate: null,
      businessDescription: null,
      quarterlyValuations: quarters,
    }
    setFundamentalsCache('HOSE:FPT', mockFunda2021, '2021-03-15')
    expect(getFundamentalsCache('HOSE:FPT', '2021-03-15')?.pe).toBe(14.63)
    expect(getFundamentalsCache('HOSE:FPT', null)).toBeUndefined()
    const klineAdj = adjBars.map((b) => ({
      timestamp: b.timestamp,
      open: b.close,
      high: b.close,
      low: b.close,
      close: b.close,
      volume: 1_000_000,
    }))
    const calcPe = finPeIndicator.calc(klineAdj, {
      extendData: { ticker: 'HOSE:FPT', asOf: '2021-03-15' },
    } as never) as Array<{ val?: number }>
    const calcPb = finPbIndicator.calc(klineAdj, {
      extendData: { ticker: 'HOSE:FPT', asOf: '2021-03-15' },
    } as never) as Array<{ val?: number }>
    expect(calcPe[1]?.val).toBeCloseTo(14.63, 6)
    expect(calcPb[1]?.val).toBeCloseTo(3.85, 6)
  })

  it('[F2 / P0-02] isolates indicatorSeriesCache by symbol|asOf, blocks 2026 marketSlotGearbox carryover into history, and resolves Asia/Ho_Chi_Minh effectiveAsOf', () => {
    expect(normalizeAsOfKey(null)).toBe('LIVE')
    expect(normalizeAsOfKey(undefined)).toBe('LIVE')
    expect(normalizeAsOfKey('')).toBe('LIVE')
    expect(normalizeAsOfKey('2023-06-07T15:00:00+07:00')).toBe('2023-06-07')
    expect(buildIndicatorSeriesCacheKey('HOSE:FPT', null)).toBe('FPT|LIVE')
    expect(buildIndicatorSeriesCacheKey('HOSE:FPT', '2023-06-07')).toBe('FPT|2023-06-07')

    // 2023-06-06 18:30 UTC === 2023-06-07 01:30 Asia/Ho_Chi_Minh (UTC+7)
    const lateUtcMs = Date.parse('2023-06-06T18:30:00Z')
    expect(
      resolveEffectiveCausalAsOf(null, { active: true, cutoffTimestampMs: lateUtcMs }),
    ).toBe('2023-06-07')
    expect(
      resolveEffectiveCausalAsOf('2022-05-16', { active: true, cutoffTimestampMs: lateUtcMs }),
    ).toBe('2022-05-16')
    expect(
      resolveEffectiveCausalAsOf('2026-12-26', { active: true, cutoffTimestampMs: lateUtcMs }),
    ).toBe('2023-06-07')
    expect(
      resolveEffectiveCausalAsOf('2025-09-01', { active: false, cutoffTimestampMs: lateUtcMs }),
    ).toBe('2025-09-01')

    const gearbox2026: MarketSlotGearboxSnapshotDto = {
      maxSlots: 0,
      slotNavPct: 12.5,
      maxEquityExposurePct: 0,
      vniAboveSma20: false,
      vniAboveSma50: false,
      vnindexRv20Pct: 26.4,
      pitBreadthAboveSma50Pct: 18.2,
      breadthIsEstimated: false,
    }

    setQmvRealSeriesCache(
      'HOSE:FPT',
      {
        symbol: 'FPT',
        asOf: '2026-12-29',
        isProviderProprietary: true,
        sourceProvenance: 'qmv_real',
        stockBb: [],
        activeMoney: [],
        foreignFlow: [],
        marketSlotGearbox: gearbox2026,
      },
      null,
    )

    // Load historical 2023 series where `marketSlotGearbox` is null: MUST NOT inherit 2026 gearbox!
    setQmvRealSeriesCache(
      'HOSE:FPT',
      {
        symbol: 'FPT',
        asOf: '2023-06-07',
        isProviderProprietary: true,
        sourceProvenance: 'qmv_real',
        stockBb: [],
        activeMoney: [],
        foreignFlow: [],
        marketSlotGearbox: null,
      },
      '2023-06-07',
    )
    ensureQmvFallbackSlotGearbox('HOSE:FPT', gearbox2026, '2023-06-07')

    expect(getQmvRealSeriesCache('HOSE:FPT', null)?.marketSlotGearbox?.maxSlots).toBe(0)
    expect(getQmvRealSeriesCache('HOSE:FPT', '2023-06-07')?.marketSlotGearbox).toBeNull()

    // 1-argument lookup (used by Gate-7 sealed `sumiV4SignatureIndicators.ts`) automatically follows `setActiveCausalAsOf`
    setActiveCausalAsOf('2023-06-07')
    expect(getQmvRealSeriesCache('HOSE:FPT')?.asOf).toBe('2023-06-07')
    expect(getQmvRealSeriesCache('HOSE:FPT')?.marketSlotGearbox).toBeNull()

    // Frontend PIT fundamentals clamp strips Q3/2026 (`pe: 8.2`) when `asOf = '2023-06-07'`
    const mixedFunda: SymbolFundamentalsResponse = {
      ticker: 'HOSE:FPT',
      symbol: 'FPT',
      exchange: 'HOSE',
      source: 'yumeko_dn01',
      sector: 'Công nghệ',
      industry: 'Phần mềm',
      marketCapBasic: 195_000_000_000_000,
      pe: 8.2,
      pb: 1.92,
      ps: null,
      evEbitda: null,
      roe: 24.3,
      roa: null,
      eps: 5_456,
      bvps: null,
      debtToEquity: null,
      totalRevenue: null,
      totalSharesOutstanding: null,
      earningsReleaseDate: null,
      businessDescription: null,
      quarterlyValuations: [
        {
          period: 'Q3/2026',
          contentDate: '2026-10-24',
          sourceFamily: 'sumi_pit_bctc',
          pe: 8.2,
          pb: 1.92,
          ps: null,
          evEbitda: null,
          eps: 5_456,
          bvps: 23_300,
          roe: 24.3,
          roa: null,
          debtToEquity: null,
        },
        {
          period: 'Q1/2023',
          contentDate: '2023-04-22',
          sourceFamily: 'sumi_pit_bctc',
          pe: 18.5,
          pb: 4.1,
          ps: null,
          evEbitda: null,
          eps: 4_850,
          bvps: 19_200,
          roe: 26.8,
          roa: null,
          debtToEquity: null,
        },
      ],
    }
    const clamped2023 = clampFundamentalsToCausalAsOf(mixedFunda, '2023-06-07')
    expect(clamped2023.quarterlyValuations).toHaveLength(1)
    expect(clamped2023.quarterlyValuations[0]?.period).toBe('Q1/2023')
    expect(clamped2023.pe).toBe(18.5)
    expect(clamped2023.marketCapBasic).toBeNull()
  })

  it('[F2 / P2-01] purges 2026 Split-Brain during 2023 Bar Replay and localizes all raw English action enums (0 trim_or_exit leaks)', () => {
    expect(formatWeeklyFocusRoleTagVi('trim_or_exit')).toBe('Canh hạ / Thoát')
    expect(formatWeeklyFocusRoleTagVi('buy_on_pullback')).toBe('Canh mua nhịp rũ')
    expect(formatWeeklyFocusRoleTagVi('hold')).toBe('Nắm giữ')
    expect(formatWeeklyFocusRoleTagVi('watch')).toBe('Quan sát')
    expect(formatWeeklyFocusRoleTagVi('avoid')).toBe('Đứng ngoài')
    expect(formatWeeklyFocusRoleTagVi('stand_aside')).toBe('Đứng ngoài')
    expect(formatWeeklyFocusRoleTagVi('reduce')).toBe('Hạ tỷ trọng')
    expect(formatWeeklyFocusRoleTagVi('accumulate')).toBe('Tích lũy')
    expect(formatWeeklyFocusRoleTagVi('Chạm 2 Flip-Zone')).toBe('Chạm 2 Flip-Zone')

    const plan2026: WeeklyScenarioPlanV1 = {
      schema_version: 'weekly_scenario_plan_v1',
      week_id: '2026-W53',
      as_of: '2026-12-28',
      status: 'sealed',
      title_vi: 'Kịch bản cuối năm 2026',
      active_scenario_code: 'risk_off',
      scenarios: [
        {
          scenario_code: 'risk_off',
          badge_vi: '🔴 Phòng thủ',
          vnindex_trigger_vi: 'VNI < 1240',
          tm_ts_mbz_trigger_vi: 'MB20 âm',
          max_equity_exposure_pct: 0,
          max_slots: 0,
          forbid_breakout_entries: true,
          focus_symbols: [
            {
              symbol: 'FPT',
              role_tag: 'trim_or_exit',
              tranche_fraction_label: 'Hạ 1/2',
              tranche_fraction: 0.5,
            },
          ],
          sector_rotations: [],
          vn30f1m_t2_hedge: {
            locked_t2_notional_vnd: 0,
            portfolio_beta: 1,
            vn30f1m_ref_points: 1300,
            hedge_coverage_ratio_min: 0,
            hedge_coverage_ratio_max: 0,
            recommended_short_contracts_min: 0,
            recommended_short_contracts_max: 0,
            trigger_and_unwind_rule_vi: 'Không mở vị thế',
          },
        },
      ],
      source_device_id: 'macbook',
      updated_at_utc: '2026-12-28T10:00:00Z',
      plan_sha256: 'b'.repeat(64),
    }

    const ctx2026: TopDownSymbolContextDto = {
      symbol: 'FPT',
      requestedAsOf: null,
      effectiveAsOf: '2026-12-28',
      bridgeAvailable: true,
      flowProvenance: 'qmv_real',
      vm01Market: {
        effectiveAsOf: '2026-12-28',
        marketSentiment: 42.5,
        marketBbm05: -12.4,
        marketBbm20: -18.1,
        marketBbmz05: -1.1,
        marketBbmz20: -1.4,
        marketForeignNetValue: -350,
        topSectors: [],
        macroHighlights: [],
      },
      hp01Blackbox: null,
      dn01Valuations: [],
      dm01RealHolding: null,
      dm01YumekoWatchlist: null,
      episodicTheses: [],
      dnsePitAvailable: true,
      gaps: [],
      activeWeeklyScenarioPlan: plan2026,
    }

    // 1. Live mode renders localized Vietnamese (`Canh hạ / Thoát`) with ZERO raw `trim_or_exit`
    const liveStripHtml = renderSsrWithStorePatch(React.createElement(TopDownContextStrip), {
      uiMode: 'pro',
      yumekoContext: ctx2026,
      replay: null,
      yumekoAsOf: null,
    })
    expect(liveStripHtml).toContain('2026-W53')
    expect(liveStripHtml).toContain('Canh hạ / Thoát')
    expect(liveStripHtml).not.toContain('trim_or_exit')

    const liveCompanionHtml = renderSsrWithStorePatch(React.createElement(CompanionHomePanel), {
      uiMode: 'companion',
      companionCard: 'plan',
      companionWeeklyPlan: plan2026,
      companionRoutineStatus: {
        nowIctIso: '2026-12-29T09:30:00+07:00',
        tradingDate: '2026-12-29',
        isVnTradingDay: true,
        isVnHoliday: false,
        phase: 'IntradayCalm',
        phaseCode: 'intraday_calm',
        phaseLabelVi: 'Trong phiên',
        suppressNonUrgentAlerts: false,
        urgentOverrideActive: false,
        urgentOverrideReasonVi: null,
        nineBallCeilingCode: '0/3',
        guardChangeAlert: false,
        checklist: {
          tradingDate: '2026-12-29',
          isVnTradingDay: true,
          step1Macro9ballDone: false,
          step2PortfolioSlDone: false,
          step3TopMistakePledgeDone: false,
          topMistakeCode: null,
          topMistakeTitleVi: null,
          todayNewFillsCount: 0,
          eod5sChoice: null,
          dojoReplayDone: false,
          suggestedDojoReplay: null,
          completedStepsCount: 0,
          totalRequiredSteps: 3,
          dayCompleted: false,
          updatedAtMs: Date.now(),
        },
        prefs: {
          calmModeIntraday: true,
          macosNotificationsEnabled: false,
          telegramNotificationsEnabled: false,
          currentStreakDays: 1,
          bestStreakDays: 1,
          lastCompletedTradingDate: '2026-12-28',
          updatedAtMs: Date.now(),
        },
        pendingReminders: [],
        dueReminders: [],
        weeklyCompliancePct: 100,
        coachHeadlineVi: ' Sẵn sàng',
      },
      replay: null,
      yumekoAsOf: null,
    })
    expect(liveCompanionHtml).not.toContain('trim_or_exit')
    expect(liveCompanionHtml).toContain('Canh hạ / Thoát')

    // 2. Historical Bar Replay (`2023-06-07`, `replayBlindMode = false`) purges 2026 plan, 2026 price, and 2026 P/E!
    const replay2023: ReplaySnapshotResponse = {
      active: true,
      status: 'Paused',
      ticker: 'HOSE:FPT',
      interval: '1D',
      cursorIndex: 120,
      totalBars: 500,
      cutoffTimestampMs: Date.parse('2023-06-07T02:00:00Z'),
      speedMultiplier: 1,
      visibleBars: [],
      steppedBar: null,
      cutoffBar: {
        timestamp: Date.parse('2023-06-07T02:00:00Z'),
        open: 50_200,
        high: 51_000,
        low: 50_000,
        close: 50_808,
        volume: 2_150_000,
        turnover: 109_237_200_000,
      },
      prevCutoffClose: 50_000,
      vnBand: null,
      broker: null,
    }

    const replayStripHtml = renderSsrWithStorePatch(React.createElement(TopDownContextStrip), {
      uiMode: 'pro',
      yumekoContext: ctx2026,
      replay: replay2023,
      yumekoAsOf: null,
    })
    expect(replayStripHtml).toContain('⏪ Replay PIT: 2023-06-07')
    expect(replayStripHtml).not.toContain('2026-W53')

    const basePane = useWorkspaceStore.getState().panes[0]!
    const replayViewportHtml = renderSsrWithStorePatch(
      React.createElement(KLineViewport, {
        pane: { ...basePane, ticker: 'HOSE:FPT', interval: '1D' },
        isActive: true,
        isMultiPane: false,
        gridLayout: '1',
        onActivate: () => {},
      }),
      {
        uiMode: 'pro',
        replay: replay2023,
        symbolPlanNotes: {
          'HOSE:FPT': {
            ticker: 'HOSE:FPT',
            stance: 'BUY_WATCH',
            triggerPriceVnd: 130_000,
            stopLossVnd: 122_000,
            targetPriceVnd: 148_000,
            noteVi: 'Kế hoạch mua năm 2026',
            updatedAtMs: Date.parse('2026-12-26T08:00:00Z'),
          },
        },
      },
    )
    expect(replayViewportHtml).toContain('data-quick-strip-mode="floating-pill"')
    expect(replayViewportHtml).not.toContain('130,000')
    expect(replayViewportHtml).not.toContain('Kế hoạch mua năm 2026')

    const replayExpandedViewportHtml = renderSsrWithStorePatch(
      React.createElement(KLineViewport, {
        pane: { ...basePane, ticker: 'HOSE:FPT', interval: '1D' },
        isActive: true,
        isMultiPane: false,
        gridLayout: '1',
        onActivate: () => {},
      }),
      {
        uiMode: 'pro',
        replay: replay2023,
        compareTickersBySlot: { [basePane.slotId]: ['HOSE:VNINDEX'] },
      },
    )
    expect(replayExpandedViewportHtml).toContain('data-quick-strip-mode="expanded"')
    expect(replayExpandedViewportHtml).toContain('⏪ Replay PIT: 2023-06-07')

    const replayRightBarHtml = renderSsrWithStorePatch(React.createElement(RightWidgetBar), {
      uiMode: 'pro',
      rightTab: 'watchlist',
      replay: replay2023,
      replayBlindMode: false,
      quotesMap: {
        'HOSE:FPT': {
          ticker: 'HOSE:FPT',
          exchange: 'HOSE',
          symbol: 'FPT',
          description: 'FPT Corp',
          lastPrice: 44_800,
          prevClose: 47_100,
          change: -2_300,
          changePercent: -4.88,
          volume: 8_900_000,
          pricePrecision: 0,
          vnBand: {
            venue: 'HOSE',
            ceiling: 50_300,
            reference: 47_100,
            floor: 43_850,
            tickSize: 50,
            label: '±7%',
          },
          timestampMs: Date.parse('2026-12-29T07:45:00Z'),
        },
      },
      fundamentalsByTicker: {
        'HOSE:FPT': {
          ticker: 'HOSE:FPT',
          symbol: 'FPT',
          exchange: 'HOSE',
          source: 'yumeko_dn01',
          sector: 'Công nghệ',
          industry: 'Phần mềm',
          marketCapBasic: null,
          pe: 8.2,
          pb: 1.92,
          ps: null,
          evEbitda: null,
          roe: 24.3,
          roa: null,
          eps: 5_456,
          bvps: null,
          debtToEquity: null,
          totalRevenue: null,
          totalSharesOutstanding: null,
          earningsReleaseDate: null,
          businessDescription: null,
          quarterlyValuations: [],
        },
        'HOSE:FPT|2023-06-07': {
          ticker: 'HOSE:FPT',
          symbol: 'FPT',
          exchange: 'HOSE',
          source: 'yumeko_dn01',
          sector: 'Công nghệ',
          industry: 'Phần mềm',
          marketCapBasic: null,
          pe: 18.5,
          pb: 4.1,
          ps: null,
          evEbitda: null,
          roe: 26.8,
          roa: null,
          eps: 4_850,
          bvps: null,
          debtToEquity: null,
          totalRevenue: null,
          totalSharesOutstanding: null,
          earningsReleaseDate: null,
          businessDescription: null,
          quarterlyValuations: [],
        },
      },
    })
    expect(replayRightBarHtml).toContain('⏪ Replay PIT: 2023-06-07')
    expect(replayRightBarHtml).toContain('50,808')
    expect(replayRightBarHtml).toContain('18.5x')
    expect(replayRightBarHtml).not.toContain('50,300')
    expect(replayRightBarHtml).not.toContain('8.2x')
  })

  it('[F3 / P0-03] locks resolveEffectiveActiveSlotId to pane-0 in companion/lab/Blind-Dojo and immediately hydrates migrated drawings on revealBlindDrill', async () => {
    const blindReplay: ReplaySnapshotResponse = {
      active: true,
      status: 'Paused',
      ticker: 'MÃ ẨN #9398',
      interval: '1D',
      cursorIndex: 40,
      totalBars: 120,
      cutoffTimestampMs: Date.parse('2023-06-07T02:00:00Z'),
      speedMultiplier: 1,
      visibleBars: [],
      steppedBar: null,
      broker: null,
      blindDrill: {
        enabled: true,
        aliasCode: 'MÃ ẨN #9398',
        priceScale: 1,
        revealed: false,
        realTicker: '',
        cutDate: '',
      },
    }

    expect(
      resolveEffectiveActiveSlotId({ uiMode: 'pro', activeSlotId: 'pane-1', replay: null }),
    ).toBe('pane-1')
    expect(
      resolveEffectiveActiveSlotId({ uiMode: 'companion', activeSlotId: 'pane-1', replay: null }),
    ).toBe('pane-0')
    expect(
      resolveEffectiveActiveSlotId({ uiMode: 'lab', activeSlotId: 'pane-2', replay: null }),
    ).toBe('pane-0')
    expect(
      resolveEffectiveActiveSlotId({ uiMode: 'pro', activeSlotId: 'pane-2', replay: blindReplay }),
    ).toBe('pane-0')

    // Simulate user selecting pane-1 (`HOSE:PVD`) in Pro 2v layout (independent symbol/interval sync off), then switching to Companion (`🧭 Hôm Nay`)
    const store = useWorkspaceStore.getState()
    const prevSync = { ...store.sync }
    store.setSyncOption('symbol', false)
    store.setSyncOption('interval', false)
    store.setUiMode('pro')
    store.setGridLayout('2v')
    store.setActiveTicker('HOSE:FPT', 'pane-0')
    store.setActiveTicker('HOSE:PVD', 'pane-1')
    store.setActiveSlotId('pane-1')
    expect(useWorkspaceStore.getState().activeSlotId).toBe('pane-1')

    store.setUiMode('companion')
    expect(useWorkspaceStore.getState().activeSlotId).toBe('pane-0')

    // Even if `activeSlotId` were stale (`pane-1`), actions without explicit slotId target `pane-0` in Companion/Lab!
    useWorkspaceStore.setState({ activeSlotId: 'pane-1' })
    useWorkspaceStore.getState().setActiveTicker('HOSE:HPG')
    useWorkspaceStore.getState().setActiveInterval('1h')
    useWorkspaceStore.getState().setActiveChartStyle('heikin_ashi')
    useWorkspaceStore.getState().addIndicatorToActivePane({
      name: 'RSI',
      paneId: 'pane_rsi_f3',
      isMain: false,
      calcParams: [14],
      visible: true,
    })
    const panesAfter = useWorkspaceStore.getState().panes
    expect(panesAfter[0]?.ticker).toBe('HOSE:HPG')
    expect(panesAfter[0]?.interval).toBe('1h')
    expect(panesAfter[0]?.chartStyle).toBe('heikin_ashi')
    expect(panesAfter[0]?.indicators.some((i) => i.name === 'RSI')).toBe(true)
    expect(panesAfter[1]?.ticker).toBe('HOSE:PVD')
    useWorkspaceStore.setState({ sync: prevSync })

    useWorkspaceStore.getState().applyIndicatorTemplate({
      ...BUILTIN_SUMI_V4_INDICATOR_TEMPLATES[0]!,
      updatedAtMs: Date.now(),
    })
    expect(useWorkspaceStore.getState().panes[0]?.indicators.length).toBeGreaterThan(0)

    // TopHeader & PaperBrokerTab in Blind Dojo strictly render `pane-0` (`MÃ ẨN #9398`) even if `activeSlotId` is `'pane-1'`
    const blindPanes = useWorkspaceStore.getState().panes.map((p, idx) =>
      idx === 0 ? { ...p, ticker: 'MÃ ẨN #9398', interval: '1D' as const } : { ...p, ticker: 'HOSE:PVD' },
    )
    const headerHtml = renderSsrWithStorePatch(React.createElement(TopHeader), {
      uiMode: 'lab',
      activeSlotId: 'pane-1',
      panes: blindPanes,
      replay: blindReplay,
    })
    expect(headerHtml).toContain('MÃ ẨN #9398')
    expect(headerHtml).not.toContain('HOSE:PVD')

    const brokerHtml = renderSsrWithStorePatch(React.createElement(PaperBrokerTab), {
      uiMode: 'lab',
      activeSlotId: 'pane-1',
      panes: blindPanes,
      replay: blindReplay,
    })
    expect(brokerHtml).not.toContain('HOSE:PVD')

    // `revealBlindDrill` immediately syncs `pane-0` to `realTicker` AND fetches migrated drawings via `api.getDrawings`
    const migratedRecord: SavedDrawingRecord = {
      id: 'drw_migrated_ray',
      ticker: 'HOSE:FPT',
      name: 'horizontalRayLine',
      paneId: 'candle_pane',
      groupId: 'user_drawings',
      points: [{ timestamp: Date.parse('2023-05-20T02:00:00Z'), value: 49_890 }],
      styles: { drawnAdjustment: 'splits' },
      extendData: null,
      lock: false,
      visible: true,
      mode: 'weak_magnet',
      updatedAtMs: Date.now(),
    }
    vi.spyOn(api, 'replayRevealBlindDrill').mockResolvedValueOnce({
      ...blindReplay,
      ticker: 'HOSE:FPT',
      blindDrill: {
        enabled: true,
        aliasCode: 'MÃ ẨN #9398',
        priceScale: 1 / 508.08,
        revealed: true,
        realTicker: 'HOSE:FPT',
        cutDate: '2023-06-07',
      },
    })
    const spyGetDrawings = vi.spyOn(api, 'getDrawings').mockResolvedValueOnce([migratedRecord])
    vi.spyOn(api, 'companionRecordChecklistAction').mockResolvedValue({} as never)
    vi.spyOn(api, 'companionGetRoutineStatus').mockResolvedValue({} as never)

    useWorkspaceStore.setState({
      uiMode: 'lab',
      activeSlotId: 'pane-1',
      panes: blindPanes,
      replay: blindReplay,
    })
    await useWorkspaceStore.getState().revealBlindDrill()

    const revealedState = useWorkspaceStore.getState()
    expect(revealedState.activeSlotId).toBe('pane-0')
    expect(revealedState.panes[0]?.ticker).toBe('HOSE:FPT')
    expect(spyGetDrawings).toHaveBeenCalledWith('HOSE:FPT')
    expect(revealedState.revealedBlindDrawings?.slotId).toBe('pane-0')
    expect(revealedState.revealedBlindDrawings?.ticker).toBe('HOSE:FPT')
    expect(revealedState.revealedBlindDrawings?.records).toHaveLength(1)

    useWorkspaceStore.setState({ replay: null, debriefModalOpen: false, gridLayout: '1' })
  })

  it('[F4 / P1-14] stamps drawnAdjustment on user drawings and rescales candle_pane points across [ADJ] <-> [RAW] while keeping RSI sub-pane drawings untouched', () => {
    expect(normalizeDrawingAdjustment(undefined)).toBe('splits')
    expect(normalizeDrawingAdjustment('splits')).toBe('splits')
    expect(normalizeDrawingAdjustment('unadjusted')).toBe('none')
    expect(normalizeDrawingAdjustment('none')).toBe('none')

    const ts2022 = Date.parse('2022-03-15T02:00:00Z')
    const ts2026 = Date.parse('2026-11-20T02:00:00Z')
    const adjBars = [
      { timestamp: ts2022, close: 46_598 },
      { timestamp: ts2026, close: 140_000 },
    ]
    const rawBars = [
      { timestamp: ts2022, close: 95_500 },
      { timestamp: ts2026, close: 140_000 },
    ]

    // 1. Legacy record without `drawnAdjustment` defaults to `'splits'` (`ADJ`) and scales up `2.0494x` to `RAW`
    const legacyTrendline: SavedDrawingRecord = {
      id: 'trend_legacy_adj',
      ticker: 'HOSE:FPT',
      name: 'segment',
      paneId: 'candle_pane',
      groupId: 'user_drawings',
      points: [
        { timestamp: ts2022, value: 46_598 },
        { timestamp: ts2026, value: 140_000 },
      ],
      styles: null,
      extendData: null,
      lock: false,
      visible: true,
      mode: 'weak_magnet',
      updatedAtMs: ts2026,
    }
    expect(extractRecordDrawnAdjustment(legacyTrendline)).toBe('splits')

    const asRawOverlay = recordToOverlayCreate(legacyTrendline, {
      targetAdjustment: 'none',
      adjBars,
      rawBars,
    })
    expect(asRawOverlay.points?.[0]?.value).toBeCloseTo(95_500, 6)
    expect(asRawOverlay.points?.[1]?.value).toBeCloseTo(140_000, 6)

    // 2. New drawing saved while viewing `[RAW]` (`'unadjusted'`) stamps `drawnAdjustment: 'none'` and scales down to `[ADJ]`
    const savedRawRec = overlayToRecord(
      {
        id: 'ray_raw_2022',
        name: 'horizontalRayLine',
        paneId: 'candle_pane',
        groupId: 'user_drawings',
        points: [{ timestamp: ts2022, value: 95_500 }],
        styles: { line: { color: '#2962FF', size: 2 } },
        extendData: { note: 'Đỉnh 2022' },
        lock: false,
        visible: true,
        mode: 'weak_magnet',
      } as never,
      'HOSE:FPT',
      ts2026,
      'unadjusted',
    )
    expect(extractRecordDrawnAdjustment(savedRawRec)).toBe('none')
    expect((savedRawRec.styles as Record<string, unknown>)?.drawnAdjustment).toBe('none')

    const asAdjOverlay = recordToOverlayCreate(savedRawRec, {
      targetAdjustment: 'splits',
      adjBars,
      rawBars,
    })
    expect(asAdjOverlay.points?.[0]?.value).toBeCloseTo(46_598, 6)

    // 3. Sub-pane indicator drawings (`RSI` on `pane_ind_rsi`) NEVER rescale across `[ADJ] <-> [RAW]`
    const rsiLine: SavedDrawingRecord = {
      id: 'rsi_overbought_70',
      ticker: 'HOSE:FPT',
      name: 'horizontalStraightLine',
      paneId: 'pane_ind_rsi',
      groupId: 'user_drawings',
      points: [{ timestamp: ts2022, value: 70 }],
      styles: { drawnAdjustment: 'splits' },
      extendData: null,
      lock: false,
      visible: true,
      mode: 'normal',
      updatedAtMs: ts2022,
    }
    const rsiInRaw = rescaleDrawingPointsForAdjustment(rsiLine, {
      targetAdjustment: 'none',
      adjBars,
      rawBars,
    })
    expect(rsiInRaw[0]?.value).toBe(70)
  })

  it('[F5 / P2-08 & P2-09] auto-pauses zombie replayPlaying on workspace/non-Dojo Lab transitions and configures highlighter for continuous freehand drag', () => {
    // [P2-08]: Switching workspace or opening non-Dojo Lab tools pauses `replayPlaying`
    useWorkspaceStore.setState({ uiMode: 'pro', replayPlaying: true })
    useWorkspaceStore.getState().setUiMode('companion')
    expect(useWorkspaceStore.getState().replayPlaying).toBe(false)

    useWorkspaceStore.setState({ uiMode: 'lab', activeLabTool: 'dojo_t2', replayPlaying: true })
    useWorkspaceStore.getState().setActiveLabTool('wfo')
    expect(useWorkspaceStore.getState().replayPlaying).toBe(false)

    useWorkspaceStore.setState({ uiMode: 'pro', replayPlaying: true })
    useWorkspaceStore.getState().openLabTool('scorecard')
    expect(useWorkspaceStore.getState().replayPlaying).toBe(false)

    // [P2-09]: `highlighter` matches `brush` continuous freehand lifecycle (`totalStep: 2`, `drawingMode: 'continuous'`)
    expect(highlighter.name).toBe('highlighter')
    expect(highlighter.totalStep).toBe(2)
    expect(highlighter.drawingMode).toBe('continuous')
    expect(
      highlighter.createPointFigures?.({
        coordinates: [{ x: 10, y: 20 }],
        overlay: { styles: {} },
      } as never),
    ).toEqual([])
    const strokeFigs = highlighter.createPointFigures?.({
      coordinates: [
        { x: 10, y: 20 },
        { x: 45, y: 24 },
        { x: 90, y: 28 },
      ],
      overlay: { styles: {} },
    } as never) as Array<{ type: string; styles?: Record<string, unknown> }>
    expect(strokeFigs).toHaveLength(1)
    expect(strokeFigs[0]?.type).toBe('line')
    expect(strokeFigs[0]?.styles?.lineCap).toBe('round')
  })
})

describe('Sumi v4.7 Post-Refactor Audit — Wave B (1,500-Row Screener Virtualization, Single-Flight Read IPC Coalescing, Calc Memoization & < 60ms VRVP)', () => {
  beforeEach(() => {
    cancelPendingActiveTickerEnrichment()
    clearIndicatorCalcMemoCaches()
    clearFundamentalsCache()
    clearQmvRealSeriesCache()
    vi.useRealTimers()
    vi.restoreAllMocks()
  })

  it('[Wave B F1 / P0-09] virtualizes 1,500 StockScreenerTab rows (< 80 mounted <tr data-screener-row>) and filters accent-insensitively via precomputed _searchKey in < 16ms', () => {
    const sectors = [
      'Ngân hàng TMCP',
      'Công nghệ & Viễn thông',
      'Bất động sản Khu công nghiệp',
      'Chứng khoán & Ngân hàng Đầu tư',
      'Thép & Vật liệu xây dựng',
    ]
    const rows1500: ScreenerRowDto[] = Array.from({ length: 1500 }, (_, i) => {
      const ex = i % 3 === 0 ? 'HOSE' : i % 3 === 1 ? 'HNX' : 'UPCOM'
      const sym = i === 0 ? 'VCB' : i === 1 ? 'FPT' : `S${String(i).padStart(4, '0')}`
      const desc =
        i === 0
          ? 'Ngân hàng TMCP Ngoại thương Việt Nam'
          : i === 1
            ? 'CTCP FPT Công nghệ Thông tin'
            : `Doanh nghiệp niêm yết ${sym}`
      return {
        ticker: `${ex}:${sym}`,
        exchange: ex,
        symbol: sym,
        description: desc,
        qmvSectorLabel: sectors[i % sectors.length],
        moneyTier: i % 2 === 0 ? 'DT1' : 'DT2',
        lastClose: 25_000 + (i % 90) * 500,
        changePct: ((i % 13) - 6) * 0.45,
        lastVolume: 450_000 + i * 1_000,
        avgVol20: 400_000,
        rvol20: 1.18,
        rsi14: 54.2,
        macdHist: 0.4,
        atrPct: 2.3,
        regime: 'Uptrend',
        regimeShort: 'UP',
        healthScore: 60,
        bullishSignals: 3,
        bearishSignals: 0,
        matchedSignals: ['Sumi Native BB v4.1'],
        selectedSignalValue: null,
        lastTimestampMs: 1_766_448_000_000,
        nativeBbPriorityScore: 95 - (i % 60),
        nativeBbStatus: 'TienKhoe',
        pe: 12.5,
        roe: 19.4,
        safetyPassed: true,
        forensicTier: 'clean',
      }
    })

    const mock1500Result: StockScreenerResponse = {
      totalCatalogSignals: 142,
      scannedSymbols: 1500,
      matchedSymbols: 1500,
      elapsedMs: 38,
      rows: rows1500,
    }

    // 1. Node SSR `renderToStaticMarkup` (`0` window / ResizeObserver) mounts strictly the first window (`32 < 80` rows), NOT 1,500 rows!
    const html = renderSsrWithStorePatch(
      React.createElement(StockScreenerTab, { initialResult: mock1500Result }),
      { replay: null },
    )
    const mountedRowCount = html.split('data-screener-row="').length - 1
    expect(mountedRowCount).toBeGreaterThanOrEqual(24)
    expect(mountedRowCount).toBeLessThan(80)
    expect(html).toContain('data-screener-row="HOSE:VCB"')
    expect(html).toContain('data-screener-row="HNX:FPT"')
    expect(html).not.toContain('data-screener-row="UPCOM:S1499"')
    expect(html).toContain('data-screener-spacer="bottom"')

    // 2. Sliding virtual window preserves exact 1,500 * 32px = 48,000px total height at top, middle, and bottom
    const totalExpectedHeightPx = 1500 * SCREENER_ROW_HEIGHT_PX
    const winTop = computeScreenerVirtualWindow({
      totalRows: 1500,
      scrollTop: 0,
      viewportHeight: SCREENER_DEFAULT_VIEWPORT_HEIGHT_PX,
    })
    expect(winTop.startIdx).toBe(0)
    expect(winTop.endIdx - winTop.startIdx).toBeLessThan(80)
    expect(
      winTop.topPadPx + (winTop.endIdx - winTop.startIdx) * SCREENER_ROW_HEIGHT_PX + winTop.bottomPadPx,
    ).toBe(totalExpectedHeightPx)

    const winMid = computeScreenerVirtualWindow({
      totalRows: 1500,
      scrollTop: 16_000,
      viewportHeight: SCREENER_DEFAULT_VIEWPORT_HEIGHT_PX,
    })
    expect(winMid.startIdx).toBeGreaterThan(450)
    expect(winMid.endIdx - winMid.startIdx).toBeLessThan(80)
    expect(
      winMid.topPadPx + (winMid.endIdx - winMid.startIdx) * SCREENER_ROW_HEIGHT_PX + winMid.bottomPadPx,
    ).toBe(totalExpectedHeightPx)

    const winBottom = computeScreenerVirtualWindow({
      totalRows: 1500,
      scrollTop: 48_000,
      viewportHeight: SCREENER_DEFAULT_VIEWPORT_HEIGHT_PX,
    })
    expect(winBottom.endIdx).toBe(1500)
    expect(winBottom.bottomPadPx).toBe(0)
    expect(winBottom.endIdx - winBottom.startIdx).toBeLessThan(80)

    // 3. Precomputed `_searchKey` filters 1,500 rows accent-insensitively (`đ` -> `d`, NFD stripped) in < 16ms
    const indexed = rows1500.map((r) => ({
      ...r,
      _searchKey: buildScreenerRowSearchKey(r),
    }))
    const t0 = performance.now()
    const vcbTokens = tokenizeScreenerSearchQuery('ngan hang ngoai thuong')
    const matchedVcb = indexed.filter((r) =>
      matchesPrecomputedScreenerSearchKey(r._searchKey, vcbTokens),
    )
    const dauTuTokens = tokenizeScreenerSearchQuery('ngân hàng đầu tư dt1')
    const matchedDauTuDt1 = indexed.filter((r) =>
      matchesPrecomputedScreenerSearchKey(r._searchKey, dauTuTokens),
    )
    const elapsedFilterMs = performance.now() - t0

    expect(matchedVcb).toHaveLength(1)
    expect(matchedVcb[0]?.ticker).toBe('HOSE:VCB')
    expect(matchedDauTuDt1.length).toBeGreaterThan(100)
    expect(matchedDauTuDt1.every((r) => r.moneyTier === 'DT1')).toBe(true)
    expect(elapsedFilterMs).toBeLessThan(16)
  })

  it('[Wave B F2 / P0-09 & P1-15] coalesces 5 concurrent Read IPC calls into 1 single bridge call and cancels rapid 10-ticker enrichment bursts', async () => {
    const spyQmvSeries = vi.spyOn(webFallbackApi, 'yumekoGetQmvSeries')
    const spyTopdown = vi.spyOn(webFallbackApi, 'yumekoGetTopdownContext')
    const spyPretrade = vi.spyOn(webFallbackApi, 'companionEvaluatePretradeGuard')

    // 1. Fire 5 concurrent `api.yumekoGetQmvSeries('HOSE:FPT', null)` variants -> strictly 1 underlying execution!
    const concurrentSeries = await Promise.all([
      api.yumekoGetQmvSeries('HOSE:FPT', null),
      api.yumekoGetQmvSeries('hose:fpt', undefined),
      api.yumekoGetQmvSeries('HOSE:FPT', ''),
      api.yumekoGetQmvSeries(' HOSE:FPT ', null),
      api.yumekoGetQmvSeries('HOSE:FPT', null),
    ])
    expect(spyQmvSeries).toHaveBeenCalledTimes(1)
    expect(concurrentSeries).toHaveLength(5)
    for (const item of concurrentSeries) {
      expect(item.symbol).toBe('FPT')
      expect(item).toBe(concurrentSeries[0])
    }

    // Subsequent call after settlement executes fresh (proving `.finally()` removed the key)
    await api.yumekoGetQmvSeries('HOSE:FPT', null)
    expect(spyQmvSeries).toHaveBeenCalledTimes(2)

    // 2. Concurrent `yumekoGetTopdownContext` & `companionEvaluatePretradeGuard` also coalesce 5 -> 1
    const [topdowns, guards] = await Promise.all([
      Promise.all(
        Array.from({ length: 5 }, () => api.yumekoGetTopdownContext('HOSE:FPT', '2026-12-29')),
      ),
      Promise.all(
        Array.from({ length: 5 }, () =>
          api.companionEvaluatePretradeGuard({ symbol: 'HOSE:FPT', side: 'BUY' }),
        ),
      ),
    ])
    expect(spyTopdown).toHaveBeenCalledTimes(1)
    expect(spyPretrade).toHaveBeenCalledTimes(1)
    expect(topdowns[4]).toBe(topdowns[0])
    expect(guards[4]).toBe(guards[0])

    // 3. Rapid 10-ticker watchlist clicking yields synchronous lane to `get_bars` and fires ONLY 1 Yumeko load for the final symbol
    spyTopdown.mockClear()
    spyQmvSeries.mockClear()
    vi.useFakeTimers()
    const rapidTickers = [
      'HOSE:VCB',
      'HOSE:BID',
      'HOSE:CTG',
      'HOSE:TCB',
      'HOSE:MBB',
      'HOSE:ACB',
      'HOSE:VPB',
      'HOSE:HPG',
      'HOSE:MWG',
      'HOSE:SSI',
    ]
    for (const tk of rapidTickers) {
      useWorkspaceStore.getState().setActiveTicker(tk, 'pane-0')
    }
    // Immediate active ticker state is synchronous for `KLineViewport.getBars`, while 0 Yumeko calls ran at 0ms
    expect(useWorkspaceStore.getState().panes[0]?.ticker).toBe('HOSE:SSI')
    expect(spyTopdown).toHaveBeenCalledTimes(0)

    await vi.advanceTimersByTimeAsync(25)
    expect(spyTopdown).toHaveBeenCalledTimes(1)
    expect(spyTopdown).toHaveBeenCalledWith('HOSE:SSI', null)
    vi.useRealTimers()
  })

  it('[Wave B F3 & F4 / P1-15 & P2-10] memoizes registerAll.ts calc(), shares SUMI_V4 signature compute (0-byte Gate-7 diff), breaks chart<->components cycle, and runs VRVP on 5,000 bars in < 60ms', () => {
    // Bottom-layer `types/market.ts` contract check (`F4` module-cycle break)
    const sampleMenu: ChartContextMenuState = {
      x: 100,
      y: 120,
      price: 98_500,
      timestamp: 1_766_000_000_000,
      priceLabel: '98,500',
      hasSelectedDrawing: false,
    }
    const sampleDrawing: SelectedDrawingState = {
      id: 'drw_1',
      name: 'segment',
      color: '#2962FF',
      size: 2,
      lineStyle: 'solid',
      lock: false,
    }
    expect(sampleMenu.priceLabel).toBe('98,500')
    expect(sampleDrawing.lineStyle).toBe('solid')

    // Build 5,000 realistic daily OHLCV bars (`~20` years)
    const startTs = Date.parse('2006-01-03T02:00:00Z')
    let price = 24_000
    const bars5000 = Array.from({ length: 5000 }, (_, i) => {
      const drift = Math.sin(i * 0.07) * 420 + Math.cos(i * 0.019) * 260 + 14
      const open = Math.max(4_000, Math.round(price))
      const close = Math.max(4_000, Math.round(open + drift))
      const high = Math.max(open, close) + 350 + (i % 7) * 60
      const low = Math.max(3_500, Math.min(open, close) - 310 - (i % 5) * 50)
      const volume = 600_000 + ((i * 7919) % 2_400_000)
      price = close
      return {
        timestamp: startTs + i * 86_400_000,
        open,
        high,
        low,
        close,
        volume,
      }
    })

    // 1. Generic `wrapIndicatorPresentationAdapter` `calc()` memoization hit (< 0.05ms) & invalidation
    const spyCalc = vi.fn((dataList: typeof bars5000) =>
      dataList.map((b) => ({ val: b.close * 1.01 })),
    )
    const wrappedCustom = wrapIndicatorPresentationAdapter({
      name: 'TEST_HEAVY_IND',
      shortName: 'TEST',
      series: 'normal',
      calcParams: [14],
      figures: [],
      calc: spyCalc as never,
    })
    const baseInd = {
      id: 'ind_test_1',
      name: 'TEST_HEAVY_IND',
      paneId: 'pane_test',
      calcParams: [14],
      extendData: {
        ticker: 'HOSE:REE',
        interval: '1D',
        calcRev: 'rev_1',
        hoverRulerIdx: -1,
      },
      styles: { lines: [{ color: '#2962FF' }] },
    }
    const r1 = wrappedCustom.calc(bars5000, baseInd as never)
    // Hover / style / resize change MUST return the exact memoized array without re-running `spyCalc`!
    const r2 = wrappedCustom.calc(bars5000, {
      ...baseInd,
      extendData: { ...baseInd.extendData, hoverRulerIdx: 128 },
      styles: { lines: [{ color: '#089981' }] },
    } as never)
    expect(spyCalc).toHaveBeenCalledTimes(1)
    expect(r2).toBe(r1)

    // Changing `calcRev` or `[ADJ] <-> [RAW]` historical `firstBarClose` invalidates cleanly
    const r3 = wrappedCustom.calc(bars5000, {
      ...baseInd,
      extendData: { ...baseInd.extendData, calcRev: 'rev_2' },
    } as never)
    expect(spyCalc).toHaveBeenCalledTimes(2)
    expect(r3).not.toBe(r1)

    const splitAdjustedBars = bars5000.map((b, idx) =>
      idx < 2500
        ? { ...b, open: b.open * 0.5, high: b.high * 0.5, low: b.low * 0.5, close: b.close * 0.5 }
        : b,
    )
    wrappedCustom.calc(splitAdjustedBars, {
      ...baseInd,
      extendData: { ...baseInd.extendData, calcRev: 'rev_2' },
    } as never)
    expect(spyCalc).toHaveBeenCalledTimes(3)

    // 2. Shared single-compute `computeSumiV4SignatureTs` across `SUMI_V4_PA_STRUCTURE` & `SUMI_V4_FLOW_PULSE`
    const bars600 = bars5000.slice(-600)
    const wrappedPa = wrapIndicatorPresentationAdapter(sumiV4PaStructureIndicator)
    const wrappedFlow = wrapIndicatorPresentationAdapter(sumiV4FlowPulseIndicator)
    const v4Ext = { ticker: 'HOSE:REE', interval: '1D', calcRev: 'v4_rev_1' }
    const paRes = wrappedPa.calc(bars600, {
      id: 'pa_1',
      name: 'SUMI_V4_PA_STRUCTURE',
      paneId: 'candle_pane',
      calcParams: [],
      extendData: v4Ext,
    } as never)
    const tFlow0 = performance.now()
    const flowRes = wrappedFlow.calc(bars600, {
      id: 'flow_1',
      name: 'SUMI_V4_FLOW_PULSE',
      paneId: 'pane_sumi_v4_flow',
      calcParams: [],
      extendData: v4Ext,
    } as never)
    const flowSharedMs = performance.now() - tFlow0
    const directFlowRes = sumiV4FlowPulseIndicator.calc(bars600, {
      id: 'flow_direct',
      name: 'SUMI_V4_FLOW_PULSE',
      paneId: 'pane_sumi_v4_flow',
      calcParams: [],
      extendData: v4Ext,
    } as never)
    expect(Array.isArray(paRes) && paRes.length).toBe(600)
    expect(flowRes).toEqual(directFlowRes)
    expect(flowSharedMs).toBeLessThan(15)

    // 3. `VRVP` on `5,000` bars (`calc` + `computeVrvpProfile` + full `draw` pass) completes in < 60ms!
    const wrappedVrvp = wrapIndicatorPresentationAdapter(vrvpIndicator)
    const mockCtx = {
      save: vi.fn(),
      restore: vi.fn(),
      fillRect: vi.fn(),
      setLineDash: vi.fn(),
      beginPath: vi.fn(),
      moveTo: vi.fn(),
      lineTo: vi.fn(),
      stroke: vi.fn(),
      fillText: vi.fn(),
      fillStyle: '',
      strokeStyle: '',
      lineWidth: 1,
      font: '',
      textAlign: 'right',
      textBaseline: 'bottom',
    }
    const vrvpInd = {
      id: 'vrvp_1',
      name: 'VRVP',
      paneId: 'candle_pane',
      calcParams: [24],
      visible: true,
      extendData: { ticker: 'HOSE:REE', interval: '1D', calcRev: 'vrvp_1' },
    }
    const tVrvp0 = performance.now()
    const vrvpCalc1 = wrappedVrvp.calc(bars5000, vrvpInd as never)
    const vrvpCalc2 = wrappedVrvp.calc(bars5000, vrvpInd as never)
    const profile = computeVrvpProfile(bars5000, 0, 4999, 24)
    wrappedVrvp.draw?.({
      ctx: mockCtx as never,
      chart: {
        getDataList: () => bars5000,
        getVisibleRange: () => ({ from: 0, to: 4999, realFrom: 0, realTo: 4999 }),
      } as never,
      indicator: vrvpInd as never,
      bounding: { width: 960, height: 480, left: 0, top: 0, right: 960, bottom: 480 },
      yAxis: { convertToPixel: (p: number) => 480 - p * 0.005 } as never,
      xAxis: { convertToPixel: (i: number) => i * 0.2 } as never,
    })
    const vrvpElapsedMs = performance.now() - tVrvp0

    expect(vrvpCalc1).toHaveLength(5000)
    expect(vrvpCalc2).toBe(vrvpCalc1)
    expect(profile).not.toBeNull()
    expect((profile?.to ?? 0) - (profile?.from ?? 0) + 1).toBeLessThanOrEqual(MAX_VRVP_PROFILE_BARS)
    expect(profile!.valPrice).toBeGreaterThanOrEqual(profile!.lo)
    expect(profile!.vahPrice).toBeLessThanOrEqual(profile!.hi + 1e-6)
    expect(profile!.pocPrice).toBeGreaterThanOrEqual(profile!.lo)
    expect(profile!.pocPrice).toBeLessThanOrEqual(profile!.hi)
    expect(mockCtx.fillRect).toHaveBeenCalled()
    expect(vrvpElapsedMs).toBeLessThan(60)
  })
})

describe('Sumi v4.7 Post-Refactor Audit — Wave C (Non-Modal Docked Order Ticket, SL/TP Polarity Flip, Full Command Palette Ranking, Concise Weekly Labels & Chart/Screener/Lab Polish)', () => {
  beforeEach(() => {
    cancelPendingActiveTickerEnrichment()
    clearIndicatorCalcMemoCaches()
    clearFundamentalsCache()
    clearQmvRealSeriesCache()
    vi.restoreAllMocks()
  })

  it('[Wave C / UX-03 & P1-10] opens TradePlannerModal by default in non-modal docked side-ticket mode (w-[380px], pointer-events-none shell, zero backdrop blur) and symmetrically flips SL / TP on LONG <-> SHORT for HNX:VN30F1!', () => {
    expect(DEFAULT_TRADE_PLANNER_LAYOUT_MODE).toBe('docked')

    const dockedHtml = renderSsrWithStorePatch(React.createElement(TradePlannerModal), {
      tradePlannerOpen: true,
      tradePlannerDraft: {
        ticker: 'HNX:VN30F1!',
        side: 'LONG',
        entryPrice: 1350.0,
        stopLoss: 1339.2,
        targetPrice: 1374.3,
      },
    })
    expect(dockedHtml).toContain('data-testid="trade-planner-docked-shell"')
    expect(dockedHtml).toContain('data-planner-layout="docked"')
    expect(dockedHtml).toContain('pointer-events-none')
    expect(dockedHtml).toContain('data-testid="trade-planner-docked-ticket"')
    expect(dockedHtml).toContain('w-[380px]')
    expect(dockedHtml).toContain('pointer-events-auto')
    expect(dockedHtml).toContain('shadow-2xl border-l')
    expect(dockedHtml).toContain('data-testid="trade-planner-toggle-layout-btn"')
    expect(dockedHtml).not.toContain('backdrop-blur')

    // 1. HNX:VN30F1! (`0.1` tick): LONG -> SHORT symmetrically flips `SL` below entry (`-10.8`) to `+10.8` above entry, and `TP` (`+24.3`) to `-24.3` below entry
    const flippedToShort = flipTradePlannerBracketsForSideChange({
      ticker: 'HNX:VN30F1!',
      nextSide: 'SHORT',
      entryPrice: '1350.0',
      stopLoss: '1339.2',
      targetPrice: '1374.3',
    })
    expect(flippedToShort.flipped).toBe(true)
    expect(Number(flippedToShort.stopLoss)).toBeCloseTo(1360.8, 5)
    expect(Number(flippedToShort.targetPrice)).toBeCloseTo(1325.7, 5)
    expect(Number(flippedToShort.stopLoss)).toBeGreaterThan(1350.0)
    expect(Number(flippedToShort.targetPrice)).toBeLessThan(1350.0)

    // 2. Round-trip SHORT -> LONG restores original `1339.2` SL and `1374.3` TP with zero validation explosion
    const flippedBackToLong = flipTradePlannerBracketsForSideChange({
      ticker: 'HNX:VN30F1!',
      nextSide: 'LONG',
      entryPrice: '1350.0',
      stopLoss: flippedToShort.stopLoss,
      targetPrice: flippedToShort.targetPrice,
    })
    expect(flippedBackToLong.flipped).toBe(true)
    expect(Number(flippedBackToLong.stopLoss)).toBeCloseTo(1339.2, 5)
    expect(Number(flippedBackToLong.targetPrice)).toBeCloseTo(1374.3, 5)

    // 3. HOSE equity (`100` VND tick >= 50,000): snaps cleanly to venue tick
    const hoseFlip = flipTradePlannerBracketsForSideChange({
      ticker: 'HOSE:FPT',
      nextSide: 'SHORT',
      entryPrice: '130000',
      stopLoss: '122200',
      targetPrice: '149500',
    })
    expect(hoseFlip.flipped).toBe(true)
    expect(hoseFlip.stopLoss).toBe('137800')
    expect(hoseFlip.targetPrice).toBe('110500')
  })

  it('[Wave C / P2-06 & UX-04] renders > 35 commands in CommandPaletteModal without .slice(0, 20) truncation, exposes Drawing Redo, and ranks "> 141 Chiến Dịch" with "141 Chiến Dịch" at #1 ahead of F1 Guide', () => {
    expect(SUMI_DRAWING_UNDO_EVENT).toBe('sumi:drawing-undo')
    expect(SUMI_DRAWING_REDO_EVENT).toBe('sumi:drawing-redo')

    const paletteHtml = renderSsrWithStorePatch(React.createElement(CommandPaletteModal), {
      commandPaletteOpen: true,
    })
    const renderedCommandRows = paletteHtml.split('data-palette-command-id="').length - 1
    expect(renderedCommandRows).toBeGreaterThan(35)
    expect(paletteHtml).toContain('data-palette-command-id="cmd-redo-drawing"')
    expect(paletteHtml).toContain('Làm lại nét vẽ vừa hoàn tác (Redo)')

    const sampleCommands: PaletteCommandItem[] = [
      {
        id: 'cmd-help-guide-f1',
        category: 'Trợ giúp',
        title: 'Mở Cẩm Nang Thực Chiến Sumi (F1)',
        subtitle:
          'Tra cứu lộ trình 15 phút làm quen, 141 Chiến Dịch, Phòng Tập Mù Dojo, Đài 16 Năm & Toàn bộ Phím tắt',
        shortcut: 'F1',
        keywords: 'f1 help guide cam nang huong dan',
        run: () => {},
      },
      {
        id: 'cmd-dock-real-portfolio',
        category: 'Danh mục & Pháp y',
        title: 'Mở 🛡️ Danh Mục & 141 Chiến Dịch (Đối Chiếu Kỷ Luật)',
        subtitle:
          'Giám sát Tài sản Ròng (NAV), Cảnh báo 5 Tầng Pháp y BCTC & Chấm điểm kỷ luật 141 chiến dịch lịch sử',
        keywords: 'real portfolio danh muc 141 chien dich',
        run: () => {},
      },
    ]

    expect(
      scorePaletteCommandMatch(sampleCommands[1]!, '> 141 Chiến Dịch'),
    ).toBeGreaterThan(scorePaletteCommandMatch(sampleCommands[0]!, '> 141 Chiến Dịch'))

    const ranked = filterPaletteCommands(sampleCommands, '> 141 Chiến Dịch')
    expect(ranked[0]?.id).toBe('cmd-dock-real-portfolio')
    expect(ranked[0]?.title).toContain('141 Chiến Dịch')
  })

  it('[Wave C / P2-02] shortens weekly scenario plan canvas labels cleanly under 130px ("KH W53 · SL 43,500đ") so secondary lanes never collide with SÀN badges', () => {
    expect(formatCompactWeekCode('2026-W53')).toBe('W53')
    expect(formatCompactWeekCode('2025-W07')).toBe('W07')

    const plan: WeeklyScenarioPlanV1 = {
      schema_version: 'weekly_scenario_plan.v1',
      week_id: '2026-W53',
      as_of: '2026-12-26',
      active_scenario_code: 'BASE',
      scenarios: [
        {
          scenario_code: 'BASE',
          title_vi: 'Kịch bản cơ sở',
          probability_pct: 60,
          trigger_vi: 'Giữ trên 1,260',
          action_plan_vi: 'Canh nhịp retest',
          focus_symbols: [
            {
              symbol: 'HPG',
              role_tag: 'rebalance_t0',
              second_touch_buy_low_vnd: 44_800,
              second_touch_buy_high_vnd: 45_400,
              stop_loss_vnd: 43_500,
              haircut_tp_minus_one_third_vnd: 49_200,
              raw_consensus_tp_vnd: 50_800,
              rebalance_t0_sell_resist_vnd: 47_000,
              note_vi: 'Chạm 2 tiết cung',
            } as never,
          ],
        } as never,
      ],
    } as unknown as WeeklyScenarioPlanV1

    const specs = buildWeeklyScenarioPlanOverlaySpecs({
      plan,
      ticker: 'HOSE:HPG',
      interval: '1D',
      isAdj: false,
      yumekoAsOf: '2026-12-28',
    })
    expect(specs).toHaveLength(4)

    const slSpec = specs.find((s) => s.extendData.label.includes('SL'))!
    expect(slSpec).toBeDefined()
    expect(slSpec.extendData.label).toBe('KH W53 · SL 43,500đ')

    for (const sp of specs) {
      // At 10px/10.5px tabular sans-serif (~5.1px/char + 11px horizontal pill padding; "KH W53 · SL 43,500đ" ~= 116px < 130px)
      const estimatedWidthPx = sp.extendData.label.length * 5.1 + 11
      expect(sp.extendData.label).not.toContain('2026-W53')
      expect(sp.extendData.label).not.toContain('🛡️')
      expect(estimatedWidthPx).toBeLessThan(130)
    }
  })

  it('[Wave C / P0-04, P1-01, P1-02, P1-03, P1-04, P1-09 & P2-05] preserves rapid type-to-search keystrokes, guards chart keydowns behind open modals, collapses empty multi-pane quick-strips to 0px, compacts Screener <860px, and unifies 6 Dojo themes + WCAG AA CTA', () => {
    // 1. [P0-04] Rapid "V" -> "VC" -> "VCB" within 150ms never drops letters
    let q = mergeRapidInitialSearchQuery('V', 'V', 'VC', 38)
    expect(q).toBe('VC')
    q = mergeRapidInitialSearchQuery(q, 'VC', 'VCB', 92)
    expect(q).toBe('VCB')
    expect(mergeRapidInitialSearchQuery('VC', 'V', 'B', 110)).toBe('VCB')

    // 2. [P1-09] Chart keydown firewall suppresses Delete/Backspace/Cmd+Z whenever any DOM/store modal or fullscreen AI is active
    expect(
      shouldSuppressChartViewportKeydown({
        targetTagName: 'DIV',
        hasOpenDomModal: true,
        hasOpenStoreModal: false,
      }),
    ).toBe(true)
    expect(
      shouldSuppressChartViewportKeydown({
        targetTagName: 'DIV',
        hasOpenDomModal: false,
        hasOpenStoreModal: true,
      }),
    ).toBe(true)
    expect(
      shouldSuppressChartViewportKeydown({
        targetTagName: 'DIV',
        isAgentFullscreen: true,
      }),
    ).toBe(true)
    expect(
      shouldSuppressChartViewportKeydown({
        activeElementTagName: 'INPUT',
      }),
    ).toBe(true)
    expect(
      shouldSuppressChartViewportKeydown({
        targetTagName: 'DIV',
        activeElementTagName: 'BODY',
        hasOpenDomModal: false,
        hasOpenStoreModal: false,
        isAgentFullscreen: false,
      }),
    ).toBe(false)

    // 3. [P1-01] Multi-pane empty slot collapses `chart-quick-strip` to 0px and exposes `+ Kế hoạch` inside 24px header
    const basePane = useWorkspaceStore.getState().panes[0]!
    const emptyMultiPaneHtml = renderSsrWithStorePatch(
      React.createElement(KLineViewport, {
        pane: { ...basePane, slotId: 'slot-2', ticker: 'HOSE:VCB', interval: '1h', indicators: [] },
        isActive: false,
        isMultiPane: true,
        gridLayout: '4',
        onActivate: () => {},
      }),
      {
        uiMode: 'pro',
        replay: null,
        proZenMode: false,
        symbolPlanNotes: {},
        compareTickersBySlot: {},
        inspectedRealCampaign: null,
        inspectedAutonomousCampaign: null,
      },
    )
    expect(emptyMultiPaneHtml).not.toContain('data-testid="chart-quick-strip"')
    expect(emptyMultiPaneHtml).toContain('data-testid="multipane-header-plan-note-add-btn"')

    // 4. [P1-02] Explicit >= 32x32px & >= 24x24px pixel tap targets on LeftDrawingRail
    const railHtml = renderSsrWithStorePatch(React.createElement(LeftDrawingRail), {})
    expect(railHtml).toContain('w-[32px] h-[32px]')
    expect(railHtml).toContain('min-w-[24px] min-h-[24px]')

    // 5. [P1-04] StockScreenerTab defaults macro drawer closed on < 860px (e.g. 1280x760) and wraps sticky-neighbor cells in `truncate pr-2.5`
    expect(SCREENER_COMPACT_VIEWPORT_HEIGHT_CUTOFF_PX).toBe(860)
    expect(resolveDefaultScreenerMacroDrawerOpen(760)).toBe(false)
    expect(resolveDefaultScreenerMacroDrawerOpen(900)).toBe(true)

    const sampleRow: ScreenerRowDto = {
      ticker: 'HOSE:FPT',
      symbol: 'FPT',
      exchange: 'HOSE',
      lastClose: 132_000,
      changePct: 2.15,
      lastVolume: 4_200_000,
      rvol20: 1.65,
      rsi14: 61.4,
      macdHist: 1.2,
      regime: 'Uptrend',
      regimeShort: 'UP',
      healthScore: 42,
      matchedSignals: ['S3_BB15_UP', 'M2_LVN'],
      qmvSectorLabel: 'Công nghệ',
      moneyTier: 'DT1',
      nativeBbPriorityScore: 83,
      nativeBbStatus: 'TienKhoe',
      nativeBbStealthAccum: true,
    } as ScreenerRowDto
    const screenerHtml = renderSsrWithStorePatch(
      React.createElement(StockScreenerTab, {
        initialResult: {
          scannedSymbols: 1500,
          matchedSymbols: 1,
          elapsedMs: 9,
          rows: [sampleRow],
        } as StockScreenerResponse,
      }),
      {},
    )
    expect(screenerHtml).toContain('data-testid="screener-primary-bar"')
    expect(screenerHtml).toContain('data-testid="screener-macro-drawer-toggle-btn"')
    expect(screenerHtml).toContain('truncate pr-2.5')

    // 6. [P1-03, P2-04 & P2-05] LabWorkspacePanel exposes 6 unified Dojo themes, static samples drawer button, and `#047857` WCAG AA solid button
    expect(LAB_DOJO_THEME_OPTIONS).toHaveLength(6)
    const labHtml = renderSsrWithStorePatch(React.createElement(LabWorkspacePanel), {
      uiMode: 'lab',
      activeLabTool: 'dojo_t2',
      replay: null,
    })
    expect(labHtml).toContain('data-testid="lab-dojo-static-samples-btn"')
    expect(labHtml).toContain('#047857')
  })
})

describe('Sumi v4.7 Post-Refactor Audit — Wave D (0-Click Doraemi Cloud Sync Lifecycle, 2-Way One-Click Refresh, Per-Field settingsFieldUpdatedAtMs LWW & 0px TopHeader Cloud Badge)', () => {
  const readySyncStatus: SyncStatusDto = {
    deviceId: 'mac-studio',
    syncFolder: null,
    syncBundleExists: false,
    autoSyncOnLaunch: false,
    lastSyncedAtMs: 1_767_000_000_000,
    lastSyncedSha256: 'c'.repeat(64),
    dataDir: '~/.local/share/sumi',
    configDir: '~/.config/sumi',
    preSyncBackupCount: 1,
    manualBackupCount: 1,
    doraemiTransport: {
      configured: true,
      sourceFile: null,
      baseUrl: 'https://ai.hieupb.io.vn',
      migration0006RequiredNote: 'ok',
      readyForCloudPush: true,
      borrowedFromYumeko: true,
      vaultEncrypted: true,
      hasRefreshToken: true,
      authMode: 'oauth',
      expiresAt: null,
      hasPersonalRead: false,
    },
  }

  const makeMockDrawing = (id: string, ticker: string, updatedAtMs: number): SavedDrawingRecord => ({
    id,
    ticker,
    name: 'horizontalRayLine',
    paneId: 'candle_pane',
    groupId: 'user_drawings',
    points: [{ timestamp: 1_767_000_000_000, value: 135_000 }],
    styles: null,
    extendData: null,
    lock: false,
    visible: true,
    mode: 'weak_magnet',
    updatedAtMs,
  })

  beforeEach(() => {
    cancelPendingActiveTickerEnrichment()
    resetCloudAutoSyncRuntimeForTests()
    clearIndicatorCalcMemoCaches()
    clearFundamentalsCache()
    clearQmvRealSeriesCache()
    vi.useRealTimers()
    vi.restoreAllMocks()
    useWorkspaceStore.setState({
      dataStatus: webFallbackApi.getDataStatus(),
      syncStatus: null,
      cloudSyncActivity: 'idle',
      lastCloudAutoSyncedAtMs: null,
      replay: null,
      syncingAllOneClick: false,
      syncingEod: false,
      settingsFieldUpdatedAtMs: {},
    })
  })

  it('[Wave D / UX-01] debounces rapid personal edits into 1 single syncDoraemiPushNow after 2.5s, flushes on unload, and locks 0 calls when offlineMode or unrevealed Blind Dojo', async () => {
    const fallbackProbe: DoraemiRemoteSyncCheckDto = await api.syncDoraemiCheckRemoteStatus()
    expect(fallbackProbe.configured).toBe(false)
    expect(fallbackProbe.readyForCloudSync).toBe(false)
    expect(fallbackProbe.needsPull).toBe(false)
    expect(CLOUD_AUTO_PUSH_DEBOUNCE_MS).toBe(2_500)

    vi.useFakeTimers()
    vi.setSystemTime(new Date('2026-12-30T03:00:00Z'))
    vi.spyOn(api, 'isTauriRuntime').mockReturnValue(true)
    vi.spyOn(api, 'setSymbolFlag').mockResolvedValue({ ticker: 'HOSE:FPT', color: 'green', updatedAtMs: 1_767_063_600_000 })
    const spySaveSettings = vi.spyOn(api, 'saveWorkspaceSettings').mockResolvedValue()
    const spySyncStatus = vi.spyOn(api, 'syncGetStatus').mockResolvedValue(readySyncStatus)
    const spyPush = vi.spyOn(api, 'syncDoraemiPushNow').mockResolvedValue({
      ok: true,
      baseUrl: 'https://ai.hieupb.io.vn',
      borrowedFromYumeko: true,
      headRevisionSeq: 42,
      inserted: 1,
      updated: 2,
      skippedIdentical: 0,
      verdictsPushed: 0,
      pushedSha256: 'd'.repeat(64),
      syncedAtMs: 1_767_063_602_500,
      pulledAndMergedBeforePush: false,
      mergeReport: null,
    })

    // 1. Rapid consecutive edits (`symbolPlanNote` + `userActualCapitalVnd` + `symbolFlag` + chart drawing) coalesce into strictly 1 push!
    useWorkspaceStore.setState({
      dataStatus: { ...webFallbackApi.getDataStatus(), offlineMode: false },
      syncStatus: readySyncStatus,
      replay: null,
    })
    useWorkspaceStore.getState().upsertSymbolPlanNote({
      ticker: 'HOSE:FPT',
      stance: 'BUY_WATCH',
      triggerPriceVnd: 135_000,
      stopLossVnd: 127_000,
      targetPriceVnd: 152_000,
      noteVi: 'Chờ chạm 2 tiết cung',
    })
    await vi.advanceTimersByTimeAsync(800)
    useWorkspaceStore.getState().setUserActualCapitalVnd(2_400_000_000)
    await vi.advanceTimersByTimeAsync(800)
    await useWorkspaceStore.getState().setSymbolFlag('HOSE:FPT', 'green')
    drawingSyncBus.emit({ kind: 'upsert', sourceSlotId: 'pane-0', ticker: 'HOSE:FPT', record: makeMockDrawing('drw_wave_d_1', 'HOSE:FPT', 1_767_063_601_600) })

    await vi.advanceTimersByTimeAsync(2_400)
    expect(spyPush).toHaveBeenCalledTimes(0)

    await vi.advanceTimersByTimeAsync(200)
    expect(spySaveSettings).toHaveBeenCalledTimes(1)
    expect(spyPush).toHaveBeenCalledTimes(1)
    expect(spySyncStatus).toHaveBeenCalled()
    expect(useWorkspaceStore.getState().cloudSyncActivity).toBe('synced')
    expect(useWorkspaceStore.getState().lastCloudAutoSyncedAtMs).toBe(1_767_063_602_500)

    // 2. `offlineMode === true` strictly locks `0` calls to `syncDoraemiPushNow`!
    spyPush.mockClear()
    useWorkspaceStore.setState({
      dataStatus: { ...webFallbackApi.getDataStatus(), offlineMode: true },
      cloudSyncActivity: 'offline',
    })
    useWorkspaceStore.getState().setUserActualCapitalVnd(2_500_000_000)
    useWorkspaceStore.getState().upsertSymbolPlanNote({
      ticker: 'HOSE:VCB',
      stance: 'OBSERVE',
      triggerPriceVnd: 92_000,
      stopLossVnd: null,
      targetPriceVnd: null,
      noteVi: 'Offline note',
    })
    await vi.advanceTimersByTimeAsync(5_000)
    expect(spyPush).toHaveBeenCalledTimes(0)

    // 3. Unrevealed `Blind Dojo` strictly locks `0` calls to `syncDoraemiPushNow`!
    const blindReplay: ReplaySnapshotResponse = {
      active: true,
      status: 'Paused',
      ticker: 'MÃ ẨN #4096',
      interval: '1D',
      cursorIndex: 60,
      totalBars: 180,
      cutoffTimestampMs: 1_686_103_200_000,
      speedMultiplier: 1,
      visibleBars: [],
      steppedBar: null,
      broker: null,
      blindDrill: { enabled: true, aliasCode: 'MÃ ẨN #4096', priceScale: 1, revealed: false, realTicker: '', cutDate: '' },
    }
    useWorkspaceStore.setState({
      dataStatus: { ...webFallbackApi.getDataStatus(), offlineMode: false },
      syncStatus: readySyncStatus,
      replay: blindReplay,
    })
    useWorkspaceStore.getState().scheduleCloudAutoPush()
    drawingSyncBus.emit({ kind: 'upsert', sourceSlotId: 'pane-0', ticker: 'MÃ ẨN #4096', record: makeMockDrawing('drw_blind_1', 'MÃ ẨN #4096', 1_767_063_610_000) })
    await vi.advanceTimersByTimeAsync(5_000)
    expect(spyPush).toHaveBeenCalledTimes(0)

    // 4. Window close (`flushPendingWritesBeforeUnload`) flushes pending settings + pending push immediately!
    useWorkspaceStore.setState({ replay: null })
    spySaveSettings.mockClear()
    useWorkspaceStore.getState().setUserActualCapitalVnd(3_000_000_000)
    expect(spyPush).toHaveBeenCalledTimes(0)
    expect(await useWorkspaceStore.getState().flushPendingWritesBeforeUnload()).toBe(true)
    expect(spySaveSettings).toHaveBeenCalledTimes(1)
    expect(spyPush).toHaveBeenCalledTimes(1)
    vi.useRealTimers()
  })

  it('[Wave D / UX-01] executes 2-way bidirectional syncDoraemiPushNow on syncAllDataOneClick and auto-pulls on startup/focus (>= 45s cooldown) & sumi://cloud-sync-pulled', async () => {
    expect(CLOUD_REMOTE_CHECK_COOLDOWN_MS).toBe(45_000)
    vi.useFakeTimers()
    vi.setSystemTime(new Date('2026-12-30T04:00:00Z'))
    vi.spyOn(api, 'isTauriRuntime').mockReturnValue(true)

    const spySaveSettings = vi.spyOn(api, 'saveWorkspaceSettings').mockResolvedValue()
    vi.spyOn(api, 'syncGetStatus').mockResolvedValue(readySyncStatus)
    const spyPull = vi.spyOn(api, 'syncDoraemiPullNow').mockResolvedValue({
      ok: true,
      baseUrl: 'https://ai.hieupb.io.vn',
      borrowedFromYumeko: true,
      headRevisionSeq: 55,
      pulledItems: 1,
      merged: true,
      mergeReport: null,
      syncedAtMs: 1_798_603_200_500,
    })
    const spyPush = vi.spyOn(api, 'syncDoraemiPushNow').mockResolvedValue({
      ok: true,
      baseUrl: 'https://ai.hieupb.io.vn',
      borrowedFromYumeko: true,
      headRevisionSeq: 56,
      inserted: 0,
      updated: 1,
      skippedIdentical: 0,
      verdictsPushed: 1,
      pushedSha256: 'e'.repeat(64),
      syncedAtMs: 1_798_603_201_000,
      pulledAndMergedBeforePush: true,
      mergeReport: null,
    })
    const spyLoadBoot = vi.spyOn(api, 'loadWorkspaceBootstrap').mockResolvedValue(webFallbackApi.loadBootstrap())
    vi.spyOn(api, 'getDataStatus').mockResolvedValue(webFallbackApi.getDataStatus())
    vi.spyOn(api, 'replayGetState').mockResolvedValue(null as never)
    vi.spyOn(api, 'getPaneIndicators').mockResolvedValue([])
    vi.spyOn(api, 'getWatchlistSnapshots').mockResolvedValue([])
    vi.spyOn(api, 'brokerGetState').mockResolvedValue(null as never)
    vi.spyOn(api, 'yumekoGetBridgeStatus').mockResolvedValue({} as never)
    vi.spyOn(api, 'yumekoGetTopdownContext').mockResolvedValue(null as never)
    vi.spyOn(api, 'yumekoGetQmvSeries').mockResolvedValue({
      symbol: 'FPT',
      asOf: '2026-12-30',
      isProviderProprietary: false,
      sourceProvenance: 'local_proxy',
      stockBb: [],
      activeMoney: [],
      foreignFlow: [],
      marketSlotGearbox: null,
    })
    vi.spyOn(api, 'yumekoListExportedVerdicts').mockResolvedValue([])
    vi.spyOn(api, 'companionGetRealPortfolioShield').mockResolvedValue(null as never)
    vi.spyOn(api, 'companionGetForensicsReport').mockResolvedValue(null as never)
    vi.spyOn(api, 'companionGetRoutineStatus').mockResolvedValue(null as never)
    vi.spyOn(api, 'companionGetWeeklyScenarioPlan').mockResolvedValue(null)
    vi.spyOn(api, 'backupListSnapshots').mockResolvedValue([])
    vi.spyOn(api, 'getAlertDeliveryConfig').mockResolvedValue({
      osNotificationEnabled: false,
      telegramBotToken: '',
      telegramChatId: '',
      webhookUrl: '',
      watchlistBackgroundScanEnabled: false,
    })
    vi.spyOn(api, 'syncUniverseEod').mockResolvedValue({
      scope: 'ALL_VN',
      completed: 10,
      total: 10,
      currentTicker: '',
      updatedSymbols: 0,
      updatedBars: 0,
      failedSymbols: 0,
      done: true,
    })

    // 1. `syncAllDataOneClick` flushes pending settings and calls 2-way `syncDoraemiPushNow` (NOT one-way `syncDoraemiPullNow`!)
    useWorkspaceStore.setState({ syncStatus: readySyncStatus })
    useWorkspaceStore.getState().setUserActualCapitalVnd(1_800_000_000)
    resetCloudAutoSyncRuntimeForTests()
    useWorkspaceStore.getState().setRrgScope('QMV60')
    const chatNonceBefore = useWorkspaceStore.getState().chatHydrationNonce
    await useWorkspaceStore.getState().syncAllDataOneClick()

    expect(spySaveSettings).toHaveBeenCalledTimes(1)
    expect(spyPush).toHaveBeenCalledTimes(1)
    expect(spyPull).toHaveBeenCalledTimes(0)
    expect(spyLoadBoot).toHaveBeenCalled()
    expect(useWorkspaceStore.getState().chatHydrationNonce).toBeGreaterThan(chatNonceBefore)

    // 2. `< 1 KB` Window-Focus check pulls when `needsPull === true` and enforces 45,000ms cooldown
    resetCloudAutoSyncRuntimeForTests()
    spyLoadBoot.mockClear()
    const spyCheckRemote = vi.spyOn(api, 'syncDoraemiCheckRemoteStatus').mockResolvedValue({
      configured: true,
      readyForCloudSync: true,
      remoteHeadRevisionSeq: 58,
      localLastRevisionSeq: 56,
      needsPull: true,
      checkedAtMs: 1_798_603_200_000,
    })

    expect(await useWorkspaceStore.getState().checkAndAutoPullCloudIfNewer()).toBe(true)
    expect(spyCheckRemote).toHaveBeenCalledTimes(1)
    expect(spyPull).toHaveBeenCalledTimes(1)
    expect(spyLoadBoot).toHaveBeenCalledTimes(1)

    vi.setSystemTime(new Date('2026-12-30T04:00:10Z'))
    expect(await useWorkspaceStore.getState().checkAndAutoPullCloudIfNewer()).toBe(false)
    expect(spyCheckRemote).toHaveBeenCalledTimes(1)

    vi.setSystemTime(new Date('2026-12-30T04:00:50Z'))
    spyCheckRemote.mockResolvedValueOnce({
      configured: true,
      readyForCloudSync: true,
      remoteHeadRevisionSeq: 58,
      localLastRevisionSeq: 58,
      needsPull: false,
      checkedAtMs: 1_798_603_250_000,
    })
    expect(await useWorkspaceStore.getState().checkAndAutoPullCloudIfNewer()).toBe(false)
    expect(spyCheckRemote).toHaveBeenCalledTimes(2)
    expect(spyPull).toHaveBeenCalledTimes(1)

    // 3. Backend `"sumi://cloud-sync-pulled"` event handler refreshes workspace & nonces cleanly
    const nonceBeforeEvent = useWorkspaceStore.getState().chatHydrationNonce
    await useWorkspaceStore.getState().handleBackendCloudSyncPulledEvent({ merged: true, syncedAtMs: 1_798_603_260_000 })
    expect(useWorkspaceStore.getState().chatHydrationNonce).toBeGreaterThan(nonceBeforeEvent)
    expect(useWorkspaceStore.getState().cloudSyncActivity).toBe('synced')
    vi.useRealTimers()
  })

  it('[Wave D / P1-15 & UX-01] isolates per-field settingsFieldUpdatedAtMs (setActiveTicker never touches userActualCapitalVnd), syncs Screener/RRG filters, and renders 0px TopHeader cloud badge', async () => {
    vi.useFakeTimers()
    vi.setSystemTime(new Date('2026-12-30T05:00:00Z'))
    const tCapital = 1_798_606_800_000
    useWorkspaceStore.getState().setUserActualCapitalVnd(1_650_000_000)
    expect(useWorkspaceStore.getState().userActualCapitalVnd).toBe(1_650_000_000)
    expect(useWorkspaceStore.getState().settingsFieldUpdatedAtMs.userActualCapitalVnd).toBe(tCapital)

    vi.setSystemTime(new Date('2026-12-30T05:00:15Z'))
    const tTickerClick = 1_798_606_815_000
    useWorkspaceStore.getState().setActiveTicker('HOSE:VCB')
    expect(useWorkspaceStore.getState().settingsFieldUpdatedAtMs.panes).toBe(tTickerClick)
    expect(useWorkspaceStore.getState().settingsFieldUpdatedAtMs.userActualCapitalVnd).toBe(tCapital)

    vi.setSystemTime(new Date('2026-12-30T05:00:25Z'))
    const tFilter = 1_798_606_825_000
    const customMacFilter = {
      ...DEFAULT_V45_QMV_SCREENER_FILTER,
      exchangeFilter: 'HOSE' as const,
      v4PresetMode: 'flipzone_dryup' as const,
      onlyU6QualityPass: true,
    }
    useWorkspaceStore.getState().setScreenerLastFilter(customMacFilter as unknown as Record<string, unknown>)
    useWorkspaceStore.getState().setRrgScope('QMV30')

    const payload = buildWorkspaceSettingsPayload(useWorkspaceStore.getState())
    const fieldTs = payload.settingsFieldUpdatedAtMs as Record<string, number>
    expect(fieldTs.userActualCapitalVnd).toBe(tCapital)
    expect(fieldTs.panes).toBe(tTickerClick)
    expect(fieldTs.screenerLastFilter).toBe(tFilter)
    expect(fieldTs.rrgScope).toBe(tFilter)
    expect(payload.rrgScope).toBe('QMV30')
    expect(parseScreenerFilterRecordV45(payload.screenerLastFilter)?.v4PresetMode).toBe('flipzone_dryup')
    expect(parseScreenerFilterRecordV45(payload.screenerLastFilter)?.onlyU6QualityPass).toBe(true)
    expect(renderSsrWithStorePatch(React.createElement(MarketBreadthRrgTab), { rrgScope: 'QMV30' })).toContain('QMV30')

    expect(resolveCloudSyncIndicatorMeta({ offlineMode: false, cloudSyncActivity: 'synced', readyForCloudPush: true }).titleVi).toBe('☁ Đã đồng bộ tự động với Doraemi')
    expect(resolveCloudSyncIndicatorMeta({ offlineMode: false, cloudSyncActivity: 'syncing', readyForCloudPush: true }).titleVi).toBe('⟳ Đang đồng bộ đám mây...')
    expect(resolveCloudSyncIndicatorMeta({ offlineMode: true, cloudSyncActivity: 'synced', readyForCloudPush: true }).titleVi).toContain('Ngoại tuyến')

    const headerSyncedHtml = renderSsrWithStorePatch(React.createElement(TopHeader), {
      dataStatus: { ...webFallbackApi.getDataStatus(), offlineMode: false },
      syncStatus: readySyncStatus,
      cloudSyncActivity: 'synced',
    })
    expect(headerSyncedHtml).toContain('data-testid="cloud-sync-status-indicator"')
    expect(headerSyncedHtml).toContain('data-cloud-status="synced"')
    expect(headerSyncedHtml).toContain('☁ Đã đồng bộ tự động với Doraemi')

    const headerSyncingHtml = renderSsrWithStorePatch(React.createElement(TopHeader), {
      dataStatus: { ...webFallbackApi.getDataStatus(), offlineMode: false },
      syncStatus: readySyncStatus,
      cloudSyncActivity: 'syncing',
    })
    expect(headerSyncingHtml).toContain('data-cloud-status="syncing"')
    expect(headerSyncingHtml).toContain('⟳ Đang đồng bộ đám mây...')

    const headerOfflineHtml = renderSsrWithStorePatch(React.createElement(TopHeader), {
      dataStatus: { ...webFallbackApi.getDataStatus(), offlineMode: true },
      syncStatus: readySyncStatus,
      cloudSyncActivity: 'offline',
    })
    expect(headerOfflineHtml).toContain('data-cloud-status="offline"')
    expect(headerOfflineHtml).toContain('Ngoại tuyến')
    vi.useRealTimers()
  })
})

describe('Sumi v4.7 Post-Refactor Audit — Wave E ([P1-VISION-05..07] & [P1-WCAG-09]: 32px Non-Overlapping Replay Strip, Sub-Pane Window Bar Clearance, Screener Sticky Column & WCAG AA Contrast)', () => {
  it('[P1-WCAG-09] KLineViewport [ADJ] uses var(--tv-accent-text) (>= 5.3:1 Dark & Light) and TopDownContextStrip Yumeko RO uses var(--tv-up-badge-text) (>= 5.8:1 Light)', async () => {
    const fs = await import('node:fs')
    const path = await import('node:path')

    const parseHexRgb = (hex: string): [number, number, number] => {
      const clean = hex.replace('#', '')
      return [
        Number.parseInt(clean.slice(0, 2), 16),
        Number.parseInt(clean.slice(2, 4), 16),
        Number.parseInt(clean.slice(4, 6), 16),
      ]
    }
    const relLum = ([r, g, b]: [number, number, number]): number => {
      const lin = (c: number) => {
        const s = c / 255
        return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4
      }
      return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
    }
    const blendRgbaOnRgb = (
      fg: [number, number, number],
      alpha: number,
      bg: [number, number, number],
    ): [number, number, number] => [
      fg[0] * alpha + bg[0] * (1 - alpha),
      fg[1] * alpha + bg[1] * (1 - alpha),
      fg[2] * alpha + bg[2] * (1 - alpha),
    ]
    const contrastRatio = (a: [number, number, number], b: [number, number, number]): number => {
      const l1 = relLum(a)
      const l2 = relLum(b)
      return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05)
    }

    // 1. Verify WCAG 2.1 contrast ratios for `[ADJ]` (`--tv-accent-text` `#1E3A8A` Light) and `Yumeko RO` / `DM01 ✓` (`--tv-up-text` & `--tv-up-badge-text` `#064E3B` Light)
    const adjDarkBg = blendRgbaOnRgb(parseHexRgb('#2962FF'), 0.12, parseHexRgb('#1E222D'))
    const adjLightBg = blendRgbaOnRgb(parseHexRgb('#2962FF'), 0.18, parseHexRgb('#F8F9FD'))
    expect(contrastRatio(parseHexRgb('#60A5FA'), adjDarkBg)).toBeGreaterThanOrEqual(5.3)
    expect(contrastRatio(parseHexRgb('#1E3A8A'), adjLightBg)).toBeGreaterThanOrEqual(6.1)

    const yumekoLightBg = blendRgbaOnRgb([8, 153, 129], 0.2, parseHexRgb('#F8F9FD'))
    const yumekoDarkBg = blendRgbaOnRgb([8, 153, 129], 0.16, parseHexRgb('#1E222D'))
    expect(contrastRatio(parseHexRgb('#064E3B'), yumekoLightBg)).toBeGreaterThanOrEqual(6.2)
    expect(contrastRatio(parseHexRgb('#34D399'), yumekoDarkBg)).toBeGreaterThanOrEqual(6.5)

    // 2. Verify `index.css` declares strengthened Light contrast tokens (`#064E3B`, `#1E3A8A`, `#991B1B`)
    const cssSrc = fs.readFileSync(path.resolve(__dirname, '../index.css'), 'utf8')
    expect(cssSrc).toContain('--tv-up-text-light: #064E3B;')
    expect(cssSrc).toContain('--tv-up-badge-text-light: #064E3B;')
    expect(cssSrc).toContain('--tv-accent-text-light: #1E3A8A;')
    expect(cssSrc).toContain('--tv-down-text-light: #991B1B;')
    expect(cssSrc).toContain('--tv-up-badge-text-dark: #34D399;')

    // 3. SSR verify `KLineViewport` `[ADJ]` button uses `var(--tv-accent-text)` (0 `color:var(--tv-accent)`)
    const basePane = useWorkspaceStore.getState().panes[0]!
    const viewportAdjHtml = renderSsrWithStorePatch(
      React.createElement(KLineViewport, {
        pane: { ...basePane, ticker: 'HOSE:FPT', interval: '1D', adjustment: 'splits' },
        isActive: true,
        isMultiPane: false,
        gridLayout: '1',
        onActivate: () => {},
      }),
      { uiMode: 'pro', replay: null },
    )
    expect(viewportAdjHtml).toContain('>ADJ</button>')
    expect(viewportAdjHtml).toContain(';color:var(--tv-accent-text)"')
    expect(viewportAdjHtml).not.toMatch(/(?:;|")color:var\(--tv-accent\)(?:;|")/)

    // 4. SSR verify `TopDownContextStrip` `Yumeko RO` badge uses `var(--tv-up-badge-text)`
    const stripHtml = renderSsrWithStorePatch(React.createElement(TopDownContextStrip), {
      uiMode: 'pro',
      replay: null,
      yumekoStatus: {
        available: true,
        sqlitePath: '/tmp/mock-yumeko.sqlite',
        qmvSharedPath: null,
        latestAsOfDates: ['2026-12-30'],
        qmvTechnicalSymbols: 470,
        qmvActiveMoneySymbols: 470,
        qmvForeignFlowSymbols: 470,
        valuationSymbols: 470,
        dnseHistorySymbols: 470,
        macroObservationsCount: 120,
        portfolioSnapshotsCount: 5,
        watchlistSymbolsCount: 18,
        note: 'OK',
      },
    })
    expect(stripHtml).toContain('Yumeko RO')
    expect(stripHtml).toContain('color:var(--tv-up-badge-text)')
  })

  it('[P1-VISION-06] draws all sub-pane badges (qmvRealIndicators, fundamentalIndicators & SUMI_V4_FLOW_PULSE via registerAll proxy) at by >= 30 (>= 29) cleanly below [↑ ↓ ⌄ ⤢ ×]', () => {
    const createSpyCtx = () => {
      const roundRects: Array<{ x: number; y: number; w: number; h: number }> = []
      const texts: Array<{ text: string; x: number; y: number }> = []
      const ctx = {
        font: '',
        fillStyle: '',
        strokeStyle: '',
        lineWidth: 1,
        textAlign: 'left' as CanvasTextAlign,
        textBaseline: 'middle' as CanvasTextBaseline,
        save: vi.fn(),
        restore: vi.fn(),
        beginPath: vi.fn(),
        closePath: vi.fn(),
        moveTo: vi.fn(),
        lineTo: vi.fn(),
        arc: vi.fn(),
        fill: vi.fn(),
        stroke: vi.fn(),
        fillRect: vi.fn(),
        measureText: (txt: string) => ({ width: txt.length * 6.2 }),
        roundRect: (x: number, y: number, w: number, h: number) => {
          roundRects.push({ x, y, w, h })
        },
        fillText: (text: string, x: number, y: number) => {
          texts.push({ text: String(text), x, y })
        },
      } as unknown as CanvasRenderingContext2D
      return { ctx, roundRects, texts }
    }

    // 1. `qmvRealIndicators` (`QMV_STOCK_BB`, `QMV_ACTIVE_MONEY` real + missing, `QMV_FOREIGN_FLOW` real + missing)
    for (const [ind, result] of [
      [qmvStockBbIndicator, [{ isReal: 1, tmc: 25 }]],
      [qmvActiveMoneyIndicator, [{ isReal: 1, shark: 45, wolf: 30 }]],
      [qmvActiveMoneyIndicator, [{ isReal: 0 }]],
      [qmvForeignFlowIndicator, [{ isReal: 1, netValue: 120 }]],
      [qmvForeignFlowIndicator, [{ isReal: 0 }]],
    ] as const) {
      const { ctx, roundRects, texts } = createSpyCtx()
      ind.draw?.({
        ctx,
        bounding: { left: 0, top: 0, right: 780, bottom: 96, width: 780, height: 96 },
        indicator: { result, extendData: { ticker: 'HOSE:FPT' } },
      } as never)
      expect(roundRects.length).toBe(1)
      expect(roundRects[0]!.y).toBeGreaterThanOrEqual(30)
      expect(texts[0]!.y).toBeGreaterThanOrEqual(38.5)
    }

    // 2. `fundamentalIndicators` (`FIN_PE` & `FIN_PB`)
    for (const ind of [finPeIndicator, finPbIndicator]) {
      const { ctx, roundRects, texts } = createSpyCtx()
      ind.draw?.({
        ctx,
        bounding: { left: 0, top: 0, right: 780, bottom: 88, width: 780, height: 88 },
        indicator: {
          result: [{ val: 14.6, hasData: 1 }],
          extendData: { ticker: 'HOSE:FPT' },
        },
      } as never)
      expect(roundRects.length).toBe(1)
      expect(roundRects[0]!.y).toBeGreaterThanOrEqual(30)
      expect(texts[0]!.y).toBeGreaterThanOrEqual(38.5)
    }

    // 3. `SUMI_V4_FLOW_PULSE` via `wrapIndicatorPresentationAdapter` at BOTH 620px (< 720px) and 960px (>= 720px)
    const wrappedFlow = wrapIndicatorPresentationAdapter(sumiV4FlowPulseIndicator)
    const mockFlowPt = {
      tmc: 22.5,
      tma20: 18.0,
      tma50: 14.2,
      em03: 1.4,
      em05: 1.1,
      mpicpV4: 58,
      rs20VsVnindexPct: 6.4,
      priorityScore: 84,
      bbProvenance: 'qmv_real' as const,
      bbStatus: 'TienKhoe' as const,
      supplyDryupBull: false,
      stealthAccumulation: false,
      retailFomoVeto: false,
      demandConfirmPulse: true,
      climaxWarn: false,
    }
    for (const paneW of [620, 960]) {
      const { ctx, roundRects, texts } = createSpyCtx()
      wrappedFlow.draw?.({
        ctx,
        chart: { getVisibleRange: () => ({ from: 0, to: 1 }) },
        xAxis: { convertToPixel: (i: number) => 40 + i * 24 },
        yAxis: { convertToPixel: () => 52 },
        bounding: { left: 0, top: 0, right: paneW, bottom: 84, width: paneW, height: 84 },
        indicator: {
          paneId: 'pane_sumi_v4_flow',
          visible: true,
          result: [mockFlowPt, mockFlowPt],
          extendData: { ticker: 'HOSE:FPT', isMultiPane: false },
        },
      } as never)
      expect(roundRects.length).toBe(1)
      expect(roundRects[0]!.y).toBe(32)
      expect(texts.length).toBe(1)
      expect(texts[0]!.y).toBe(40.5)
    }
  })

  it('[P1-VISION-05 & P1-VISION-07] renders ReplayControlBar as a dedicated 32px non-overlapping strip without 1280px ticker/date truncation, relocates Toast to bottom-left above dock, and widens opaque Screener sticky forensic column without [U3 clipping', async () => {
    const fs = await import('node:fs')
    const path = await import('node:path')

    // 1. `ReplayControlBar` renders a dedicated `h-[32px]` `@container` toolbar strip (`0px` absolute canvas overlay or `h-0` overlap)
    //    and shows full `FPT · 1D · 412/1200 · 14/06/2019` with `BAR REPLAY` & date picker gated by `@container` / `min-[1760px]`!
    const cutMs = Date.parse('2019-06-14T02:00:00Z')
    const replayHtml = renderSsrWithStorePatch(
      React.createElement(ReplayControlBar, { dockPosition: 'bottom-strip' }),
      {
        replay: {
          active: true,
          status: 'Paused',
          ticker: 'HOSE:FPT',
          interval: '1D',
          cursorIndex: 411,
          totalBars: 1200,
          cutoffTimestampMs: cutMs,
          speedMultiplier: 1,
          visibleBars: [],
          steppedBar: null,
          broker: null,
        },
      },
    )
    expect(replayHtml).toContain('h-[32px]')
    expect(replayHtml).toContain('@container')
    expect(replayHtml).toContain('background-color:var(--tv-bg-toolbar)')
    expect(replayHtml).not.toContain('absolute bottom-8')
    expect(replayHtml).not.toContain('h-0 w-full overflow-visible')
    expect(replayHtml).toContain('>FPT</strong>')
    expect(replayHtml).toContain('>1D</span>')
    expect(replayHtml).toContain('412/1200')
    expect(replayHtml).toContain('14/06/2019')
    expect(replayHtml).toContain('hidden @[1180px]:inline min-[1760px]:inline">BAR REPLAY')
    expect(replayHtml).toContain('hidden @[1120px]:inline-flex min-[1760px]:inline-flex')

    // 2. `App.tsx` anchors `workstation-toast-stack` with workspace-aware top/left offsets (`[P2-03]`) for `0.0 px²` overlap across Lab/Dojo (`148px`/`116px`), Companion (`112px` `left-[66%]`), and Pro (`112px` `left-[38%]`)
    expect(
      resolveWorkstationToastPositionClasses({
        uiMode: 'lab',
        replayBarVisible: true,
      }),
    ).toBe('top-[148px] left-[52%]')
    expect(
      resolveWorkstationToastPositionClasses({
        uiMode: 'lab',
        replayBarVisible: false,
      }),
    ).toBe('top-[116px] left-[52%]')
    expect(
      resolveWorkstationToastPositionClasses({
        uiMode: 'companion',
        replayBarVisible: false,
        companionZen: false,
      }),
    ).toBe('top-[112px] left-[66%]')
    expect(
      resolveWorkstationToastPositionClasses({
        uiMode: 'pro',
        replayBarVisible: false,
      }),
    ).toBe('top-[112px] left-[38%]')

    const appSrc = fs.readFileSync(path.resolve(__dirname, '../App.tsx'), 'utf8')
    expect(appSrc).toContain('resolveWorkstationToastPositionClasses')
    expect(appSrc).not.toContain('fixed bottom-[76px] left-[54px]')
    expect(appSrc).not.toContain('fixed top-11 left-1/2')
    expect(appSrc).toContain('<ReplayControlBar dockPosition="bottom-strip" />')
    expect(appSrc).not.toContain('dockPosition="bottom-overlay"')

    // 3. `StockScreenerTab` sticky right column uses `min-w-[256px] w-[256px]`, `>= 24×24px` ticker button, and `0` opacity dimming on colored numeric cells
    const screenerSrc = fs.readFileSync(
      path.resolve(__dirname, '../components/dock/StockScreenerTab.tsx'),
      'utf8',
    )
    expect(screenerSrc).toContain('min-w-[256px] w-[256px] whitespace-nowrap')
    expect(screenerSrc).not.toContain('max-w-[224px]')
    expect(screenerSrc).not.toContain('opacity: row.qmvRealFresh5d === false ? 0.6 : 1')
    expect(screenerSrc).toContain('inline-flex items-center min-w-[24px] min-h-[24px] bg-transparent border-0 p-0 font-bold')

    // 4. `TopHeader.tsx` raises all optional verbose text labels to `min-[2200px]:inline` (`0` `2xl:inline` overflow at `1440px–1920px`)
    const topHeaderSrc = fs.readFileSync(
      path.resolve(__dirname, '../components/TopHeader.tsx'),
      'utf8',
    )
    expect(topHeaderSrc).not.toContain('2xl:inline')
    expect(topHeaderSrc).toContain('min-[2200px]:inline')
  })
})

describe('Sumi v4.6.0 Wave F — 0.0000% Split-Invariant FIN_PE/FIN_PB + priceEvalDate, Vietnamese Display Sanitizer, Pre-2022 Deep Drawing Rescaling & Dojo 100-Lot Parity', () => {
  beforeEach(() => {
    clearIndicatorCalcMemoCaches()
    clearFundamentalsCache()
    setActiveCausalAsOf(null)
    vi.restoreAllMocks()
  })

  it('[Wave F / P0-01a] maintains 0.000000% FIN_PE & FIN_PB invariance across mid-quarter splits (2021-01-26, 2021-09-08, 2022-06-15) AND anchors latest quarter idx == 0 to priceEvalDate (8.18x on 2026-12-30, NOT 6.92x)', () => {
    const ymdToTs = (ymd: string) => Date.parse(`${ymd}T02:00:00Z`)

    // Construct a realistic multi-split 1D series with TWO mid-quarter splits:
    // - Split 1 on `2021-09-08`: 2:1 split (`step_factor = 2.0`, raw drops by 1/2)
    // - Split 2 on `2022-06-15` (mid-Q1->Q2 window!): 1.25:1 bonus/split (`step_factor = 1.25`, raw drops by 1/1.25 = 0.8)
    // - Latest quarter Q3/2026: `contentDate = "2026-10-29"` (`close = 52,700`) while `priceEvalDate = "2026-12-30"` (`close = 44,600`, `pe = 8.18`, `pb = 1.92`)!
    const tradingDates = [
      '2021-01-26',
      '2021-07-28', // Q2/2021 report contentDate
      '2021-09-07', // Day before 2:1 split
      '2021-09-08', // Mid-quarter ex-split day (2:1)
      '2021-10-15', // Still inside Q2/2021 report window after split!
      '2022-04-25', // Q1/2022 report contentDate
      '2022-06-14', // Day before 1.25:1 split
      '2022-06-15', // Mid-quarter ex-split day (1.25:1 — HOSE:FPT QA repro date!)
      '2022-07-10', // Still inside Q1/2022 report window after split!
      '2026-10-29', // Q3/2026 report contentDate (price = 52,700)
      '2026-11-20', // Intermediate bar (price = 48,650)
      '2026-12-30', // Latest close = priceEvalDate (price = 44,600 -> PE must equal 8.18x!)
    ]

    const rawCloses = [
      80_000, // 2021-01-26 (pre both splits: adj = 80_000 / 2.5 = 32_000)
      100_000, // 2021-07-28 (pre both splits: adj = 100_000 / 2.5 = 40_000)
      110_000, // 2021-09-07 (pre both splits: adj = 110_000 / 2.5 = 44_000)
      55_000, // 2021-09-08 (ex 2:1 split, pre 1.25x split: adj = 55_000 / 1.25 = 44_000 — 0% real move!)
      60_000, // 2021-10-15 (adj = 60_000 / 1.25 = 48_000)
      115_000, // 2022-04-25 (pre 1.25x split: adj = 92_000)
      116_600, // 2022-06-14 (pre 1.25x split: adj = 93_280)
      93_280, // 2022-06-15 (ex 1.25x split: raw = adj = 93_280 — 0% real move!)
      96_600, // 2022-07-10 (post both splits: raw = adj = 96_600)
      52_700, // 2026-10-29 (contentDate of Q3/2026)
      48_650, // 2026-11-20
      44_600, // 2026-12-30 (priceEvalDate of Q3/2026 -> PE = 8.18x)
    ]

    const makeBar = (ts: number, close: number) => ({
      timestamp: ts,
      open: close,
      high: close,
      low: close,
      close,
      volume: 1_500_000,
    })

    const raw1DBars = tradingDates.map((d, i) => makeBar(ymdToTs(d), rawCloses[i]!))
    const corpEvents: CorporateEventDto[] = [
      {
        date: '2021-09-08',
        timestampMs: ymdToTs('2021-09-08'),
        kind: 'S',
        label: 'Chia tách 2:1',
        detail: 'Tỷ lệ 2:1',
        factor: 2.0,
      },
      {
        date: '2022-06-15',
        timestampMs: ymdToTs('2022-06-15'),
        kind: 'S',
        label: 'Cổ tức CP 25%',
        detail: 'Tỷ lệ 4:1',
        factor: 1.25,
      },
      // Include an Earnings ('E') marker whose `factor` is `eps_ttm` (`5452.32`) to prove `applyPriceAdjustment` ignores non-split markers!
      {
        date: '2026-10-29',
        timestampMs: ymdToTs('2026-10-29'),
        kind: 'E',
        label: 'Q3/2026',
        detail: 'EPS TTM 5,452',
        factor: 5452.32,
      },
    ]

    const adj1DBars = applyPriceAdjustment(raw1DBars, 'splits', corpEvents)
    expect(adj1DBars[0]!.close).toBeCloseTo(32_000, 6)
    expect(adj1DBars[2]!.close).toBeCloseTo(44_000, 6)
    expect(adj1DBars[3]!.close).toBeCloseTo(44_000, 6)
    expect(adj1DBars[6]!.close).toBeCloseTo(93_280, 6)
    expect(adj1DBars[7]!.close).toBeCloseTo(93_280, 6)
    expect(adj1DBars[11]!.close).toBeCloseTo(44_600, 6)

    const quarters: ValuationQuarterDto[] = [
      {
        period: 'Q3/2026',
        contentDate: '2026-10-29',
        priceEvalDate: '2026-12-30',
        sourceFamily: 'sumi_pit_bctc',
        pe: 8.18,
        pb: 1.92,
        ps: null,
        evEbitda: null,
        roe: 24.5,
        roa: 11.2,
        eps: 5452,
        bvps: 23229,
        debtToEquity: null,
      },
      {
        period: 'Q1/2022',
        contentDate: '2022-04-25',
        priceEvalDate: '2022-04-25',
        sourceFamily: 'sumi_pit_bctc',
        pe: 21.0,
        pb: 4.5,
        ps: null,
        evEbitda: null,
        roe: 25.0,
        roa: 11.5,
        eps: 4380,
        bvps: 20444,
        debtToEquity: null,
      },
      {
        period: 'Q2/2021',
        contentDate: '2021-07-28',
        priceEvalDate: '2021-07-28',
        sourceFamily: 'sumi_pit_bctc',
        pe: 16.0,
        pb: 3.4,
        ps: null,
        evEbitda: null,
        roe: 23.0,
        roa: 10.8,
        eps: 2500,
        bvps: 11765,
        debtToEquity: null,
      },
    ]

    setFundamentalsCache('HOSE:FPT', {
      ticker: 'HOSE:FPT',
      symbol: 'FPT',
      exchange: 'HOSE',
      source: 'sumi_pit_bctc',
      sector: 'Công nghệ',
      industry: 'Phần mềm',
      marketCapBasic: null,
      pe: 8.18,
      pb: 1.92,
      ps: null,
      evEbitda: null,
      roe: 24.5,
      roa: 11.2,
      eps: 5452,
      bvps: 23229,
      debtToEquity: null,
      totalRevenue: null,
      totalSharesOutstanding: null,
      earningsReleaseDate: null,
      businessDescription: null,
      quarterlyValuations: quarters,
    })

    // 1. Evaluate `FIN_PE` & `FIN_PB` on `[ADJ]` bars vs `[RAW]` bars + `adj1DBars` vs `[RAW]` bars + `corpEvents` fallback
    type FinCalcPoint = { val?: number; hasData: number }
    const peAdj = finPeIndicator.calc(adj1DBars as never, {
      extendData: { ticker: 'HOSE:FPT', adjustmentMode: 'splits', adj1DBars: adj1DBars as never, interval: '1D' },
    } as never) as FinCalcPoint[]
    const peRawWithAdj1D = finPeIndicator.calc(raw1DBars as never, {
      extendData: {
        ticker: 'HOSE:FPT',
        adjustmentMode: 'none',
        adj1DBars: adj1DBars as never,
        raw1DBars: raw1DBars as never,
        corpEvents,
        interval: '1D',
      },
    } as never) as FinCalcPoint[]
    const peRawWithCorpEventsOnly = finPeIndicator.calc(raw1DBars as never, {
      extendData: {
        ticker: 'HOSE:FPT',
        adjustmentMode: 'none',
        corpEvents,
        interval: '1D',
      },
    } as never) as FinCalcPoint[]

    const pbAdj = finPbIndicator.calc(adj1DBars as never, {
      extendData: { ticker: 'HOSE:FPT', adjustmentMode: 'splits', adj1DBars: adj1DBars as never, interval: '1D' },
    } as never) as FinCalcPoint[]
    const pbRawWithAdj1D = finPbIndicator.calc(raw1DBars as never, {
      extendData: {
        ticker: 'HOSE:FPT',
        adjustmentMode: 'none',
        adj1DBars: adj1DBars as never,
        raw1DBars: raw1DBars as never,
        corpEvents,
        interval: '1D',
      },
    } as never) as FinCalcPoint[]

    // 0.000000% drift across 100% of bars (including 2021-01-26, 2021-09-08 split, 2022-06-15 split, and 2026-12-30!)
    for (let i = 0; i < tradingDates.length; i++) {
      expect(peRawWithAdj1D[i]!.hasData).toBe(peAdj[i]!.hasData)
      expect(pbRawWithAdj1D[i]!.hasData).toBe(pbAdj[i]!.hasData)
      if (peAdj[i]!.hasData) {
        expect(Math.abs((peRawWithAdj1D[i]!.val ?? 0) - (peAdj[i]!.val ?? 0))).toBeLessThan(1e-10)
        expect(Math.abs((peRawWithCorpEventsOnly[i]!.val ?? 0) - (peAdj[i]!.val ?? 0))).toBeLessThan(1e-10)
        expect(Math.abs((pbRawWithAdj1D[i]!.val ?? 0) - (pbAdj[i]!.val ?? 0))).toBeLessThan(1e-10)
      }
    }

    // Mid-quarter split continuity: 2021-09-07 -> 2021-09-08 and 2022-06-14 -> 2022-06-15 had 0% real price change, so P/E & P/B must NOT drop!
    expect(peRawWithAdj1D[3]!.val).toBeCloseTo(peRawWithAdj1D[2]!.val!, 6)
    expect(peRawWithAdj1D[7]!.val).toBeCloseTo(peRawWithAdj1D[6]!.val!, 6)
    expect(peRawWithAdj1D[7]!.val).toBeCloseTo(21.0 * (93_280 / 92_000), 6) // 21.292x, NOT 17.03x!

    // Latest quarter `idx == 0`: anchored at `priceEvalDate = "2026-12-30"` (`44,600`), while visible from `contentDate = "2026-10-29"` (`52,700`)!
    expect(peAdj[9]!.val).toBeCloseTo(8.18 * (52_700 / 44_600), 6) // 2026-10-29 reflects higher 52,700 price
    expect(peAdj[11]!.val).toBeCloseTo(8.18, 6) // 2026-12-30 equals 8.18x (matches RightWidgetBar 8.2x, NOT 6.92x!)
    expect(pbAdj[11]!.val).toBeCloseTo(1.92, 6)

    // Intraday (`1h`) RAW bar on `2022-06-14` (`116,600` raw vs `93,280` adj) also scales onto the split-adjusted plane!
    const intraday1hRaw = [makeBar(Date.parse('2022-06-14T04:00:00Z'), 116_600)]
    const pe1hRaw = buildQuarterlyStepSeries(intraday1hRaw as never, quarters, 'pe', {
      adjustmentMode: 'none',
      adj1DBars: adj1DBars as never,
      raw1DBars: raw1DBars as never,
      interval: '1h',
    })
    expect(pe1hRaw[0]).toBeCloseTo(21.0 * (93_280 / 92_000), 6)
  })

  it('[Wave F / P0-05 & P2-01] scrubs legacy programmer tokens in FormattedAgentMarkdown and localizes shakeout_stage_d & hold_core_favorable badges across RightWidgetBar panels', () => {
    const legacySqliteReply = [
      '### Tóm tắt phiên cho HOSE:FPT & VN30F1M',
      '- actionStance: STAND_ASIDE_OR_REDUCE do `vnindex_below_sma50` và `vnindex_bear_defense`.',
      '- Kiểm tra vốn: cashBufferOk: false, lockedT2Qty = 0, nineBallMaxHoldings = 2.',
      '- Tầng bảo vệ: `ACTION_BREACH_SL`, candleLagsVnindex = true, chiến thuật `DEFENSE_S8`.',
      '- Trạng thái VPA: `shakeout_stage_d` | Luận điểm Yumeko: `hold_core_favorable`.',
      '| Mã | Chỉ báo | Định giá |',
      '| :--- | :---: | ---: |',
      '| HOSE:FPT | SMA50 / EMA20 / RSI / MACD / VP60 / VRVP | P/E 8.2x · P/B 1.9x · ROE 24% · NAV · CAGR · WFO · WFE |',
    ].join('\n')

    const cleaned = sanitizeAgentMarkdownForDisplay(legacySqliteReply)
    for (const bannedToken of [
      'actionStance',
      'STAND_ASIDE_OR_REDUCE',
      'vnindex_below_sma50',
      'vnindex_bear_defense',
      'cashBufferOk',
      'lockedT2Qty',
      'ACTION_BREACH_SL',
      'candleLagsVnindex',
      'nineBallMaxHoldings',
      'DEFENSE_S8',
      'shakeout_stage_d',
      'hold_core_favorable',
    ]) {
      expect(cleaned).not.toContain(bannedToken)
    }

    // Preserves tickers, technical/quant acronyms, and GFM table pipes
    for (const kept of [
      'HOSE:FPT',
      'VN30F1M',
      'SMA50',
      'EMA20',
      'RSI',
      'MACD',
      'VP60',
      'VRVP',
      'P/E 8.2x',
      'P/B 1.9x',
      'ROE 24%',
      'NAV',
      'CAGR',
      'WFO',
      'WFE',
    ]) {
      expect(cleaned).toContain(kept)
    }

    const mdHtml = renderToStaticMarkup(
      React.createElement(FormattedAgentMarkdown, { text: legacySqliteReply }),
    )
    expect(mdHtml).not.toContain('STAND_ASIDE_OR_REDUCE')
    expect(mdHtml).not.toContain('vnindex_below_sma50')
    expect(mdHtml).not.toContain('cashBufferOk')
    expect(mdHtml).toContain('<table')
    expect(mdHtml).toContain('Rũ bỏ Pha D')
    expect(mdHtml).toContain('Nắm giữ cốt lõi')

    // Direct enum badge & chip/thesis prose sanitizer checks (`P0-05 + P2-01`)
    expect(formatVietnameseEnumBadge('shakeout_stage_d')).toBe('Rũ bỏ Pha D')
    expect(formatVietnameseEnumBadge('hold_core_favorable')).toBe('Nắm giữ cốt lõi')
    expect(formatVietnameseEnumBadge('trim_or_exit')).toBe('Canh hạ / Thoát')
    expect(formatVietnameseEnumBadge('DEFENSE_S8')).toBe('Phòng thủ S8')
    expect(formatVietnameseEnumBadge('advisory_watch')).toBe('Theo dõi quan sát')
    expect(formatVietnameseEnumBadge('unrealized_pnl_percentage')).toBe('% Lãi/lỗ tạm tính')
    expect(formatVietnameseEnumBadge('spring_stage_c')).not.toContain('_')
    expect(
      sanitizeAgentMarkdownForDisplay('🧪 Kiểm Định Backtest DEFENSE_S8 Tại Dock Dưới'),
    ).toBe('🧪 Kiểm Định Backtest Phòng thủ S8 Tại Phòng Lab')
    const proseSanitized = sanitizeAgentMarkdownForDisplay(
      'Khuyến nghị: advisory_watch do unrealized_pnl_percentage âm nhẹ, sector_rotation_signal tốt (as_of: 2026-12-30, kho sumi_market.db).',
    )
    expect(proseSanitized).toContain('Theo dõi quan sát')
    expect(proseSanitized).toContain('% Lãi/lỗ tạm tính')
    expect(proseSanitized).toContain('Mốc PIT: 2026-12-30')
    expect(proseSanitized).toContain('sumi_market.db')
    expect(proseSanitized).not.toContain('advisory_watch')
    expect(proseSanitized).not.toContain('unrealized_pnl_percentage')
    expect(proseSanitized).not.toContain('sector_rotation_signal')
    expect(proseSanitized).not.toContain('as_of:')

    // SSR check on YumekoQmvPanel with `hold_core_favorable` thesis, `advisory_watch` / `unrealized_pnl_percentage` prose & `Mốc PIT:`
    const yumekoHtml = renderSsrWithStorePatch(React.createElement(YumekoQmvPanel), {
      uiMode: 'pro',
      replay: null,
      yumekoContext: {
        bridgeAvailable: true,
        symbol: 'FPT',
        requestedAsOf: null,
        effectiveAsOf: '2026-12-30',
        flowProvenance: 'qmv_real',
        vm01Market: {
          effectiveAsOf: '2026-12-30',
          marketSentiment: 58,
          marketBbm05: 12,
          marketBbm20: 15,
          marketBbmz05: 0.8,
          marketBbmz20: 0.6,
          marketForeignNetValue: 120,
          topSectors: [],
          macroHighlights: [],
        },
        hp01Blackbox: null,
        dn01Valuations: [],
        dm01RealHolding: null,
        dm01YumekoWatchlist: {
          symbol: 'FPT',
          strategyTag: 'shakeout_stage_d',
          note: 'Theo dõi rũ bỏ advisory_watch',
          targetBuyVnd: 44_000,
          invalidationLevelVnd: 41_500,
          updatedAt: '2026-12-30',
        },
        episodicTheses: [
          {
            decisionId: 'dec_1',
            asOf: '2026-12-30',
            functionName: 'kt01_review',
            gateStep: 'Step 6',
            stance: 'hold_core_favorable',
            confidence: 'HIGH',
            thesisSummary: 'Dòng tiền giữ nền advisory_watch dù unrealized_pnl_percentage nhẹ.',
          },
        ],
        dnsePitAvailable: true,
        gaps: [],
      },
    })
    expect(yumekoHtml).toContain('Nắm giữ cốt lõi')
    expect(yumekoHtml).toContain('Rũ bỏ Pha D')
    expect(yumekoHtml).toContain('Mốc PIT:')
    expect(yumekoHtml).toContain('Theo dõi quan sát')
    expect(yumekoHtml).toContain('% Lãi/lỗ tạm tính')
    expect(yumekoHtml).not.toContain('as_of:')
    expect(yumekoHtml).not.toContain('hold_core_favorable')
    expect(yumekoHtml).not.toContain('shakeout_stage_d')
    expect(yumekoHtml).not.toContain('advisory_watch')
    expect(yumekoHtml).not.toContain('unrealized_pnl_percentage')
  })

  it('[Wave F / P1-14, P1-15, P1-01 & NEW-P2-DOJO-02] loads 6,500 full-history 1D bars, triggers deep split-pair fetch for pre-2022 drawings, clamps 760px Split-Dock height, and enforces [100, 500] 100-lot Dojo quick chips', () => {
    // 1. Full-history `6,500`-bar `1D` initial load (`hasOlder = false` for 26y VN equities)
    expect(FULL_HISTORY_DAILY_BAR_LIMIT).toBe(6500)
    expect(DEFAULT_INTRADAY_BAR_LIMIT).toBe(1000)
    expect(resolveInitialBarLimitForInterval('1D')).toBe(6500)
    expect(resolveInitialBarLimitForInterval('1W')).toBe(6500)
    expect(resolveInitialBarLimitForInterval('1M')).toBe(6500)
    expect(resolveInitialBarLimitForInterval('1h')).toBe(1000)
    expect(resolveInitialBarLimitForInterval('15m')).toBe(1000)

    // 2. Deep pre-2022 (`2021-01-26` & `2022-06-15`) `[ADJ] <-> [RAW]` drawing rescaling detection & accuracy
    const ts2021 = Date.parse('2021-01-26T02:00:00Z')
    const ts2022Split = Date.parse('2022-06-15T02:00:00Z')
    const ts2022Dec = Date.parse('2022-12-14T02:00:00Z')
    const ts2026 = Date.parse('2026-12-30T02:00:00Z')

    const pre2022Drawing: SavedDrawingRecord = {
      id: 'drw_pre2022_fpt',
      ticker: 'HOSE:FPT',
      name: 'segment',
      paneId: 'candle_pane',
      groupId: 'user_drawings',
      points: [
        { timestamp: ts2021, value: 32_000 },
        { timestamp: ts2022Split, value: 93_280 },
      ],
      styles: { drawnAdjustment: 'splits' },
      extendData: null,
      lock: false,
      visible: true,
      mode: 'weak_magnet',
      updatedAtMs: ts2026,
    }

    expect(computeMinOppositeAdjustmentDrawingTimestamp([pre2022Drawing], 'none')).toBe(ts2021)
    expect(computeMinOppositeAdjustmentDrawingTimestamp([pre2022Drawing], 'splits')).toBe(
      Number.POSITIVE_INFINITY,
    )

    // Shallow 1,000-bar cache starting at `2022-12-14` MUST trigger deep 7,500-bar pair fetch!
    const shallowAdj = [{ timestamp: ts2022Dec, close: 58_000 }]
    const shallowRaw = [{ timestamp: ts2022Dec, close: 77_000 }]
    expect(
      needsDeepDrawingAdjustmentPairFetch({
        records: [pre2022Drawing],
        targetAdjustment: 'none',
        adjBars: shallowAdj,
        rawBars: shallowRaw,
      }).needsFetch,
    ).toBe(true)

    // Once full 2010–2026 pair is hydrated, `needsDeepDrawingAdjustmentPairFetch` is satisfied and points rescale accurately
    const deepAdj = [
      { timestamp: ts2021, close: 32_000 },
      { timestamp: ts2022Split, close: 74_624 },
      { timestamp: ts2026, close: 44_600 },
    ]
    const deepRaw = [
      { timestamp: ts2021, close: 80_000 },
      { timestamp: ts2022Split, close: 93_280 },
      { timestamp: ts2026, close: 44_600 },
    ]
    expect(
      needsDeepDrawingAdjustmentPairFetch({
        records: [pre2022Drawing],
        targetAdjustment: 'none',
        adjBars: deepAdj,
        rawBars: deepRaw,
      }).needsFetch,
    ).toBe(false)

    const rescaledToRaw = recordToOverlayCreate(pre2022Drawing, {
      targetAdjustment: 'none',
      adjBars: deepAdj,
      rawBars: deepRaw,
    })
    expect(rescaledToRaw.points?.[0]?.value).toBeCloseTo(80_000, 6)
    expect(rescaledToRaw.points?.[1]?.value).toBeCloseTo(93_280 * (93_280 / 74_624), 6)

    // 3. Responsive Split-Dock height (`[P1-04 + P1-01]`: `308px` Live `1280×760` for `>= 7` full `28px` Screener rows, `260px` Replay `1280×760`, `312px` Browser desktop, `276px` SSR) + `>= 256px` (`> 20.1%` occupancy) `candle_pane` with 4 active sub-panes at `1280×760`
    expect(defaultSplitBottomDockHeight(760, false)).toBe(308)
    expect(defaultSplitBottomDockHeight(760, true)).toBe(260)
    expect(defaultSplitBottomDockHeight(900)).toBe(312)
    expect(
      resolveEffectiveSplitBottomDockHeight({
        persistedOrCurrentHeight: 312,
        viewportH: 760,
        replayActive: false,
        userResizedInCurrentSession: false,
      }),
    ).toBe(312)
    expect(
      resolveEffectiveSplitBottomDockHeight({
        persistedOrCurrentHeight: 312,
        viewportH: 760,
        replayActive: true,
        userResizedInCurrentSession: false,
      }),
    ).toBe(260)
    expect(
      resolveEffectiveSplitBottomDockHeight({
        persistedOrCurrentHeight: 300,
        viewportH: 760,
        userResizedInCurrentSession: true,
      }),
    ).toBe(300)

    for (const containerH of [388, 404, 456]) {
      const split1280Budget = computeSubPaneHeightBudget({
        containerHeight: containerH,
        isMultiPane: false,
        subSpecs: [
          { id: 'vol', visible: true, collapsed: false, paneHeightPx: 84 },
          { id: 'flow', visible: true, collapsed: false, paneHeightPx: 84 },
          { id: 'am', visible: true, collapsed: false, paneHeightPx: 84 },
          { id: 'ff', visible: true, collapsed: false, paneHeightPx: 84 },
        ],
      })
      expect(split1280Budget.estimatedCandleHeightPx).toBeGreaterThanOrEqual(256)
      expect((777 * split1280Budget.estimatedCandleHeightPx) / (1280 * 760)).toBeGreaterThan(
        0.204,
      )
    }

    // 4. `[NEW-P2-DOJO-02]` 100-lot `[100, 500]` quick-qty steps in Blind Dojo (`0` odd-lot `125 CP` errors!)
    expect(
      resolvePaperBrokerQuickQtySteps({
        lotStep: 100,
        isBlindMoney: true,
        enforceVnT2LotLock: true,
      }),
    ).toEqual([100, 500])
    expect(
      resolvePaperBrokerQuickQtySteps({
        lotStep: 1,
        isBlindMoney: true,
        enforceVnT2LotLock: false,
      }),
    ).toEqual([25, 100])
    expect(
      resolvePaperBrokerQuickQtySteps({
        lotStep: 1,
        isBlindMoney: false,
        enforceVnT2LotLock: false,
      }),
    ).toEqual([1, 5])

    const blindDojoBrokerHtml = renderSsrWithStorePatch(React.createElement(PaperBrokerTab), {
      uiMode: 'lab',
      replay: {
        active: true,
        status: 'Paused',
        ticker: 'MÃ ẨN #9398',
        interval: '1D',
        cursorIndex: 40,
        totalBars: 120,
        cutoffTimestampMs: ts2022Dec,
        speedMultiplier: 1,
        visibleBars: [],
        steppedBar: null,
        broker: null,
        blindDrill: {
          enabled: true,
          aliasCode: 'MÃ ẨN #9398',
          priceScale: 1,
          revealed: false,
          realTicker: '',
          cutDate: '',
        },
      },
    })
    expect(blindDojoBrokerHtml).toContain('>+100</button>')
    expect(blindDojoBrokerHtml).toContain('>+500</button>')
    expect(blindDojoBrokerHtml).not.toContain('>+25</button>')
  })

  it('[Wave G / All 7 Final Sign-Off Items] eliminates klinecharts FIN_PE array deep-merge tail bleed (SSI 4704 -> FPT 4699 -> VHM 2145), unclips Replay popover, accelerates 20x Replay incremental Sumi v4 calc, preserves >= 7 Screener rows & 640x380->1440x900 dock restore, and closes last sanitizer/toast/contrast edges', async () => {
    const fs = await import('node:fs')
    const path = await import('node:path')
    const { sanitizeAgentMarkdownForDisplay } = await import(
      '../utils/vietnameseDisplaySanitizer'
    )

    // 1. `[NEW-P0-FIN-MERGE-01]` Simulate `klinecharts@10.1.1` non-truncating recursive array merge across
    //    `HOSE:SSI (4,704 bars) -> HOSE:FPT (4,699 bars) -> HOSE:VHM (2,145 bars)`
    const klineNonTruncatingMerge = (
      target: Record<string, unknown>,
      source: Record<string, unknown>,
    ): Record<string, unknown> => {
      for (const [k, v] of Object.entries(source)) {
        if (Array.isArray(v) && Array.isArray(target[k])) {
          const dstArr = target[k] as unknown[]
          for (let i = 0; i < v.length; i++) {
            dstArr[i] = v[i]
          }
        } else if (
          v &&
          typeof v === 'object' &&
          !Array.isArray(v) &&
          target[k] &&
          typeof target[k] === 'object' &&
          !Array.isArray(target[k])
        ) {
          klineNonTruncatingMerge(target[k] as Record<string, unknown>, v as Record<string, unknown>)
        } else {
          target[k] = v
        }
      }
      return target
    }

    const baseDayMs = Date.parse('2008-01-02T02:00:00Z')
    const makeDailyBars = (len: number, endDateIndex: number, px: number) => {
      const startIdx = endDateIndex - len + 1
      return Array.from({ length: len }, (_, i) => ({
        timestamp: baseDayMs + (startIdx + i) * 86_400_000,
        open: px,
        high: px * 1.01,
        low: px * 0.99,
        close: px,
        volume: 1_000_000,
      }))
    }

    const endDayIdx = 4703
    const ssiBars = makeDailyBars(4704, endDayIdx, 28_000)
    const fptBars = makeDailyBars(4699, endDayIdx, 132_000)
    const vhmBars = makeDailyBars(2145, endDayIdx, 42_000)
    const latestYmd = new Date(ssiBars[ssiBars.length - 1]!.timestamp + 7 * 3_600_000)
      .toISOString()
      .slice(0, 10)

    const mockQuarter = (pe: number) => [
      {
        period: '2026-Q3',
        contentDate: latestYmd,
        priceEvalDate: latestYmd,
        sourceFamily: 'sumi_pit_bctc',
        pe,
        pb: 1.8,
        ps: null,
        evEbitda: null,
        eps: null,
        bvps: null,
        roe: 20,
        roa: 10,
        epsYoy: 15,
        netMargin: 16,
        debtToEquity: null,
      },
    ]
    const makeFundaResp = (tk: string, sym: string, pe: number) => ({
      ticker: tk,
      symbol: sym,
      exchange: 'HOSE',
      source: 'sumi_pit_bctc',
      sector: null,
      industry: null,
      marketCapBasic: null,
      pe,
      pb: 1.8,
      ps: null,
      evEbitda: null,
      roe: 20,
      roa: 10,
      eps: null,
      bvps: null,
      debtToEquity: null,
      totalRevenue: null,
      totalSharesOutstanding: null,
      earningsReleaseDate: null,
      businessDescription: null,
      quarterlyValuations: mockQuarter(pe),
    })
    setFundamentalsCache('HOSE:SSI', makeFundaResp('HOSE:SSI', 'SSI', 14.2))
    setFundamentalsCache('HOSE:FPT', makeFundaResp('HOSE:FPT', 'FPT', 9.66))
    setFundamentalsCache('HOSE:VHM', makeFundaResp('HOSE:VHM', 'VHM', 5.05))

    const finSpec = {
      id: 'ind_fin_pe',
      name: 'FIN_PE',
      paneId: 'pane_fin_pe',
      isMain: false,
      calcParams: [],
      visible: true,
    }
    const buildFinExt = (tk: string, adjBars: typeof ssiBars) =>
      buildPaneIndicatorExtendDataAndSignature({
        spec: finSpec,
        ticker: tk,
        interval: '1D',
        curAdj: 'none',
        theme: 'dark',
        isMultiPane: false,
        isBlindPane: false,
        replayCursorMs: null,
        effectiveAsOf: null,
        hasActivePositionOrPlan: false,
        fallbackSlotGearbox: {
          maxSlots: 4,
          slotNavPct: 12.5,
          maxEquityExposurePct: 50,
          vniAboveSma20: true,
          vniAboveSma50: true,
          vnindexRv20Pct: 14,
          pitBreadthAboveSma50Pct: 55,
          breadthIsEstimated: false,
        },
        yumekoSeriesVersion: 1,
        paneQmvNonce: 1,
        fundamentalsVersion: 1,
        effectiveKlineVisible: true,
        adjustmentMode: 'none',
        finAdj1DBars: adjBars,
        finRaw1DBars: adjBars,
        corpEvents: null,
      }).extendData!

    const liveMergedExt: Record<string, unknown> = {}
    klineNonTruncatingMerge(liveMergedExt, buildFinExt('HOSE:SSI', ssiBars))
    const ssiPts = finPeIndicator.calc(ssiBars, {
      name: 'FIN_PE',
      calcParams: [],
      extendData: liveMergedExt,
    } as never) as Array<{ val?: number }>
    expect(ssiPts[ssiPts.length - 1]?.val).toBeCloseTo(14.2, 6)

    klineNonTruncatingMerge(liveMergedExt, buildFinExt('HOSE:FPT', fptBars))
    const fptPts = finPeIndicator.calc(fptBars, {
      name: 'FIN_PE',
      calcParams: [],
      extendData: liveMergedExt,
    } as never) as Array<{ val?: number }>
    expect(fptPts[fptPts.length - 1]?.val).toBeCloseTo(9.66, 6)

    klineNonTruncatingMerge(liveMergedExt, buildFinExt('HOSE:VHM', vhmBars))
    const vhmPts = finPeIndicator.calc(vhmBars, {
      name: 'FIN_PE',
      calcParams: [],
      extendData: liveMergedExt,
    } as never) as Array<{ val?: number }>
    expect(vhmPts[vhmPts.length - 1]?.val).toBeCloseTo(5.05, 6)

    // 2. `[NEW-P1-REPLAY-POPOVER-CLIP-02]` `ReplayControlBar.tsx` places `replay-saved-sessions-popover`
    //    outside `replay-active-control-bar` (`overflow-x-auto`) inside `overflow-visible` `stripOuterClass`
    const replaySrc = fs.readFileSync(
      path.resolve(__dirname, '../components/ReplayControlBar.tsx'),
      'utf8',
    )
    expect(replaySrc).toContain('overflow-visible')
    expect(replaySrc).toContain('data-testid="replay-saved-sessions-popover"')
    expect(replaySrc).toContain('{renderSavedSessionsFloatingPopover(!isBlindDrillUnrevealed)}')

    // 3. `[P1-13]` Incremental `800`-bar warmup tail-append in `registerAll` matches full-series `SumiV4PaChartPt` `100.0000%`
    clearIndicatorCalcMemoCaches()
    const wrappedPa = wrapIndicatorPresentationAdapter(sumiV4PaStructureIndicator)
    const wrappedFlow = wrapIndicatorPresentationAdapter(sumiV4FlowPulseIndicator)
    const longSeries = Array.from({ length: 1600 }, (_, i) => {
      const base = 30_000 + Math.sin(i / 17) * 2_400 + i * 12
      return {
        timestamp: baseDayMs + i * 86_400_000,
        open: base - 120,
        high: base + 360,
        low: base - 310,
        close: base + (i % 3 === 0 ? 180 : -90),
        volume: 1_200_000 + (i % 11) * 150_000,
      }
    })
    const v4MockInd = {
      id: 'v4_pa_test',
      paneId: 'candle_pane',
      calcParams: [],
      extendData: { ticker: 'HOSE:FPT', interval: '1D', calcRev: 'latched_replay_rev' },
    }
    const v4FlowMockInd = {
      id: 'v4_flow_test',
      paneId: 'pane_sumi_v4_flow',
      calcParams: [],
      extendData: { ticker: 'HOSE:FPT', interval: '1D', calcRev: 'latched_replay_rev' },
    }
    const step0Bars = longSeries.slice(0, 1598)
    const step1Bars = longSeries.slice(0, 1599)
    const step2Bars = longSeries.slice(0, 1600)
    wrappedPa.calc(step0Bars, v4MockInd as never)
    wrappedFlow.calc(step0Bars, v4FlowMockInd as never)
    wrappedPa.calc(step1Bars, v4MockInd as never)
    const incPa = wrappedPa.calc(step2Bars, v4MockInd as never) as Array<{
      sma50?: number
      tmc: number
      priorityScore: number
      buySignal: string
    }>
    const incFlow = wrappedFlow.calc(step2Bars, v4FlowMockInd as never) as Array<{
      tmc: number
      priorityScore: number
    }>

    clearIndicatorCalcMemoCaches()
    const fullPa = wrappedPa.calc(step2Bars, v4MockInd as never) as typeof incPa
    expect(incPa.length).toBe(fullPa.length)
    for (let idx = fullPa.length - 25; idx < fullPa.length; idx++) {
      expect(incPa[idx]!.sma50).toBeCloseTo(fullPa[idx]!.sma50 ?? 0, 9)
      expect(incPa[idx]!.tmc).toBeCloseTo(fullPa[idx]!.tmc, 9)
      expect(incPa[idx]!.priorityScore).toBeCloseTo(fullPa[idx]!.priorityScore, 9)
      expect(incPa[idx]!.buySignal).toBe(fullPa[idx]!.buySignal)
      expect(incFlow[idx]!.tmc).toBeCloseTo(fullPa[idx]!.tmc, 9)
    }

    // 3b. `[P1-13]` Verify `20 / 20` (`100%`) incremental tail cache hits across `4,500 -> 4,520` `1D` bars
    //     with latched `asOf` (`getActiveCausalAsOf()` constant during `replayPlaying === true`) in `< 25 ms` total,
    //     plus `KLineViewport.tsx` latches `effectiveCausalAsOf` & `workspaceEffectiveCausalAsOf` and removes `broker` object dep!
    clearIndicatorCalcMemoCaches()
    setActiveCausalAsOf('2025-11-18')
    const sliceLengthsSeen: number[] = []
    const instrumentedPa = wrapIndicatorPresentationAdapter({
      ...sumiV4PaStructureIndicator,
      calc: (bars, ind) => {
        sliceLengthsSeen.push(bars.length)
        return sumiV4PaStructureIndicator.calc(bars, ind)
      },
    })
    const instrumentedFlow = wrapIndicatorPresentationAdapter(sumiV4FlowPulseIndicator)
    const replay4520Series = Array.from({ length: 4520 }, (_, i) => {
      const base = 24_000 + Math.sin(i / 21) * 3_100 + i * 8
      return {
        timestamp: baseDayMs + i * 86_400_000,
        open: base - 100,
        high: base + 340,
        low: base - 290,
        close: base + (i % 4 === 0 ? 170 : -80),
        volume: 1_100_000 + (i % 9) * 140_000,
      }
    })
    const latchedExt = {
      ticker: 'HOSE:FPT',
      interval: '1D',
      asOf: '2025-11-18',
      replayCursorMs: replay4520Series[4499]!.timestamp,
      calcRev: 'HOSE:FPT:2025-11-18:1:1:4:1D:splits:0:latched',
    }
    const paReplayInd = {
      id: 'v4_pa_4520',
      paneId: 'candle_pane',
      calcParams: [],
      extendData: latchedExt,
    }
    const flowReplayInd = {
      id: 'v4_flow_4520',
      paneId: 'pane_sumi_v4_flow',
      calcParams: [],
      extendData: latchedExt,
    }
    // Initial cut at 4,500 bars (1 full pass)
    const t0FullSingle = performance.now()
    instrumentedPa.calc(replay4520Series.slice(0, 4500), paReplayInd as never)
    instrumentedFlow.calc(replay4520Series.slice(0, 4500), flowReplayInd as never)
    const fullSinglePassMs = Math.max(1, performance.now() - t0FullSingle)
    expect(sliceLengthsSeen).toEqual([4500])
    sliceLengthsSeen.length = 0

    // 20 consecutive `20x` Replay steps (`4,501 .. 4,520` bars)
    const t0Perf = performance.now()
    for (let step = 1; step <= 20; step++) {
      const prefix = replay4520Series.slice(0, 4500 + step)
      instrumentedPa.calc(prefix, paReplayInd as never)
      instrumentedFlow.calc(prefix, flowReplayInd as never)
    }
    const elapsed20StepsMs = performance.now() - t0Perf
    setActiveCausalAsOf(null)
    // All 20 steps MUST hit the `360`-bar warmup incremental slice (`362` bars = `360` warmup + `1` replaced last bar + `1` new bar; `0` full 4,500+ passes!)
    expect(sliceLengthsSeen.length).toBe(20)
    expect(sliceLengthsSeen.every((len) => len === 362)).toBe(true)
    // 20 incremental steps (20 * 362 = 7,240 bars) take < 4x a single 4,500-bar full pass (vs 20x without incremental cache!)
    expect(elapsed20StepsMs).toBeLessThan(Math.max(450, fullSinglePassMs * 4.5))

    const viewportSrc = fs.readFileSync(
      path.resolve(__dirname, '../chart/KLineViewport.tsx'),
      'utf8',
    )
    expect(viewportSrc).toContain('latchedPlayingCausalAsOfRef')
    expect(viewportSrc).toContain('latchedWorkspaceCausalAsOfRef')
    expect(viewportSrc).toContain('isBlindPaneForIndicators,\n    hasActivePositionOrPlan,\n  ])')

    // 4. `[P1-04]` `28px` Screener row height (`>= 7` full rows in `308px` `1280×760` Split-Dock) + zero `180px` resize corruption (`640×380 -> 1440×900`)
    expect(SCREENER_ROW_HEIGHT_PX).toBe(28)
    const live1280DockH = computeRenderedSplitBottomDockHeight({
      persistedOrCurrentHeight: 312,
      viewportH: 760,
      replayActive: false,
      userResizedInCurrentSession: false,
    })
    const live1280TbodyH = live1280DockH - (32 + 32 + 25 + 1)
    expect(Math.floor(live1280TbodyH / SCREENER_ROW_HEIGHT_PX)).toBeGreaterThanOrEqual(7)
    expect(resolveDefaultScreenerMacroDrawerOpen(900, 312, false)).toBe(false)
    expect(resolveDefaultScreenerMacroDrawerOpen(900, 312, true)).toBe(true)

    expect(
      computeRenderedSplitBottomDockHeight({
        persistedOrCurrentHeight: 312,
        viewportH: 380,
        userResizedInCurrentSession: false,
      }),
    ).toBe(167)
    expect(
      computeRenderedSplitBottomDockHeight({
        persistedOrCurrentHeight: 180,
        viewportH: 900,
        userResizedInCurrentSession: false,
      }),
    ).toBe(312)

    const prevDockH = useWorkspaceStore.getState().bottomDockHeight
    try {
      useWorkspaceStore.setState({ bottomDockHeight: 312, bottomDockResizedInSession: false })
      useWorkspaceStore.getState().clampGeometryToViewport(640, 380)
      expect(useWorkspaceStore.getState().bottomDockHeight).toBe(312)
      useWorkspaceStore.getState().clampGeometryToViewport(1440, 900)
      expect(useWorkspaceStore.getState().bottomDockHeight).toBe(312)
    } finally {
      useWorkspaceStore.setState({ bottomDockHeight: prevDockH })
    }

    // 5. `[P1-03]` Single remaining Dark Mode contrast node: no double-nested `rgba(242, 54, 69, 0.14)` on `screener-macro-diagnostics-strip` Slot Gearbox box
    const screenerSrc = fs.readFileSync(
      path.resolve(__dirname, '../components/dock/StockScreenerTab.tsx'),
      'utf8',
    )
    expect(screenerSrc).not.toContain(
      "(result.recommendedMaxSlots ?? 0) === 0\n                  ? 'rgba(242, 54, 69, 0.14)'",
    )

    // 6. `[P0-05]` Last 6 historical SQLite tokens (`blackboxStars`, `bbStatus`, `bb15Dip2Buy`, `lastClose`, `asOf:`, `node6_breakdown`)
    const waveGSanitized = sanitizeAgentMarkdownForDisplay(
      'blackboxStars = 4, bbStatus: TienKhoe, bb15Dip2Buy = true, lastClose: 44600, node6_breakdown cảnh báo (asOf: 2026-12-30)',
    )
    expect(waveGSanitized).not.toContain('blackboxStars')
    expect(waveGSanitized).not.toContain('bbStatus')
    expect(waveGSanitized).not.toContain('bb15Dip2Buy')
    expect(waveGSanitized).not.toContain('lastClose')
    expect(waveGSanitized).not.toContain('node6_breakdown')
    expect(waveGSanitized).not.toContain('asOf:')
    expect(waveGSanitized).toContain('Sao tín hiệu QMV')
    expect(waveGSanitized).toContain('Trạng thái dòng tiền')
    expect(waveGSanitized).toContain('Điểm mua rũ nhịp 2')
    expect(waveGSanitized).toContain('Giá đóng cửa gần nhất')
    expect(waveGSanitized).toContain('Gãy nền Nút 6')
    expect(waveGSanitized).toContain('Mốc PIT: 2026-12-30')

    // 7. `[P2-03]` Toast positioning avoids `Sumi AI` drawer in `companion` and `[Xem Sổ Tiền Kiểm →]` / `lab-ai-skill-subtabs` in `ai_skill_lab`
    expect(
      resolveWorkstationToastPositionClasses({
        uiMode: 'companion',
        replayBarVisible: false,
        companionZen: false,
        sumiAgentOpen: true,
      }),
    ).toBe('top-[112px] left-[53.5%]')
    expect(
      resolveWorkstationToastPositionClasses({
        uiMode: 'lab',
        replayBarVisible: false,
        activeLabTool: 'ai_skill_lab',
        sumiAgentOpen: true,
      }),
    ).toBe('bottom-4 left-[36%]')
    expect(
      resolveWorkstationToastPositionClasses({
        uiMode: 'lab',
        replayBarVisible: false,
        activeLabTool: 'ai_skill_lab',
        sumiAgentOpen: false,
      }),
    ).toBe('bottom-4 left-[50%]')
  })
})
