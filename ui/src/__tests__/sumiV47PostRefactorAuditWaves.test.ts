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

import * as api from '../api/tauri'
import { KLineViewport } from '../chart/KLineViewport'
import { buildQuarterlyStepSeries, finPbIndicator, finPeIndicator } from '../chart/indicators/fundamentalIndicators'
import {
  extractRecordDrawnAdjustment,
  normalizeDrawingAdjustment,
  overlayToRecord,
  recordToOverlayCreate,
  rescaleDrawingPointsForAdjustment,
} from '../chart/klineDrawingPersistence'
import { highlighter } from '../chart/overlays/proOverlays'
import { CompanionHomePanel } from '../components/CompanionHomePanel'
import { RightWidgetBar } from '../components/RightWidgetBar'
import { TopDownContextStrip } from '../components/TopDownContextStrip'
import { TopHeader } from '../components/TopHeader'
import { PaperBrokerTab } from '../components/dock/PaperBrokerTab'
import { BUILTIN_SUMI_V4_INDICATOR_TEMPLATES } from '../store/indicatorTemplatesCatalog'
import { resolveEffectiveActiveSlotId, useWorkspaceStore } from '../store/workspaceStore'
import type {
  MarketSlotGearboxSnapshotDto,
  ReplaySnapshotResponse,
  SavedDrawingRecord,
  SymbolFundamentalsResponse,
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
    expect(replayViewportHtml).toContain('⏪ Replay PIT: 2023-06-07')
    expect(replayViewportHtml).not.toContain('130,000')
    expect(replayViewportHtml).not.toContain('Kế hoạch mua năm 2026')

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
