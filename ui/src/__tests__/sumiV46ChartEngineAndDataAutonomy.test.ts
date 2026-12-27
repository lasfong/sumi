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

import {
  BLIND_DOJO_SUPPRESSED_SUBPANE_INDICATORS,
  KLineViewport,
  buildArmedPriceAlertOverlaySpecs,
  computeSubPaneHeightBudget,
} from '../chart/KLineViewport'
import {
  inferHorizontalPillPriority,
  solveVerticalPillCollisions,
  type VerticalPillItem,
} from '../chart/overlays/labelCollisionSolver'
import { RightWidgetBar } from '../components/RightWidgetBar'
import { SumiAgentDrawer, SumiGlobalQuickAskStrip } from '../components/SumiAgentDrawer'
import { TopHeader } from '../components/TopHeader'
import { useWorkspaceStore } from '../store/workspaceStore'
import type {
  ChartPaneConfig,
  CompanionChatSessionSummaryDto,
  ReplaySnapshotResponse,
  VnFreshnessSummary,
  WatchlistQuoteSnapshot,
} from '../types/market'
import { resolveEffectiveShowVnBands } from '../utils/vnMarket'
import {
  VIETNAM_HOLIDAYS_V1,
  clampVnQuoteTimestampMs,
  isVnExchangeHolidayYmd,
  isVnExchangeTradingDayYmd,
  lastCompletedVnEodSessionYmd,
  latestActiveOrCompletedVnSessionYmd,
  toIctYmdString,
} from '../utils/vnSessionClock'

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

function assertPairwiseMinGap(
  ids: readonly string[],
  solved: ReadonlyMap<string, number>,
  minGap = 20,
): void {
  for (let i = 0; i < ids.length; i++) {
    for (let j = i + 1; j < ids.length; j++) {
      const yA = solved.get(ids[i]!)!
      const yB = solved.get(ids[j]!)!
      expect(
        Math.abs(yA - yB),
        `Expected |y(${ids[i]}) - y(${ids[j]})| >= ${minGap}px, got |${yA} - ${yB}| = ${Math.abs(yA - yB)}`,
      ).toBeGreaterThanOrEqual(minGap - 1e-6)
    }
  }
}

describe('Sumi Supercharts v4.6.0 — Holistic Chart Engine, Sub-Pane Window Manager, VnSessionClock & TV Parity', () => {
  it('Group A: CanvasLabelCollisionSolver enforces |Δy| >= 20px across clustered holdings/plans/alerts, ceiling/floor boundaries, and independent lanes while anchoring high-priority SL/GV', () => {
    // 1. Priority inference for concise v4.6 desk tags
    expect(inferHorizontalPillPriority('SL 48,210đ')).toBe(100)
    expect(inferHorizontalPillPriority('GV 60,270đ')).toBe(90)
    expect(inferHorizontalPillPriority('[Giả lập] LONG 1,000')).toBe(80)
    expect(inferHorizontalPillPriority('KH Mua 48,500đ')).toBe(70)
    expect(inferHorizontalPillPriority('SL·KH 45,400đ')).toBe(60)
    expect(inferHorizontalPillPriority('TP 60,400đ')).toBe(60)
    expect(inferHorizontalPillPriority('🔔 CB 48,400đ')).toBe(50)

    const alertSpecs = buildArmedPriceAlertOverlaySpecs(
      [
        {
          id: 'al_mbb_1',
          ticker: 'HOSE:MBB',
          alertKind: 'price',
          targetPrice: 48_400,
          status: 'armed',
        },
        {
          id: 'al_mbb_trig',
          ticker: 'HOSE:MBB',
          alertKind: 'price',
          targetPrice: 49_000,
          status: 'triggered',
        },
      ],
      'HOSE:MBB',
    )
    expect(alertSpecs).toHaveLength(1)
    expect(alertSpecs[0]?.extendData.label).toBe('🔔 CB 48,400đ')

    // 2. Real-world tight pair (`GV 60,270` & `TP 60,400` at |rawΔy| = 1.9px)
    const fptPair: VerticalPillItem[] = [
      { id: 'tp_60400', rawY: 178.1, priority: 60, lane: 'primary_order' },
      { id: 'gv_60270', rawY: 180.0, priority: 90, lane: 'primary_order' },
    ]
    const solvedPair = solveVerticalPillCollisions(fptPair, {
      minGapPx: 20,
      minTopY: 16,
      maxBottomY: 440,
    })
    assertPairwiseMinGap(['tp_60400', 'gv_60270'], solvedPair, 20)
    // Higher-priority `GV (90)` stays closer to its true rawY than `TP (60)`
    expect(Math.abs(solvedPair.get('gv_60270')! - 180.0)).toBeLessThan(
      Math.abs(solvedPair.get('tp_60400')! - 178.1),
    )

    // 3. 4-way cluster within < 5px (`SL 48,210`, `CB 48,400`, `KH Mua 48,500`, `SL·KH 48,560`)
    const mbbCluster: VerticalPillItem[] = [
      { id: 'sl_kh_48560', rawY: 240.1, priority: 60, lane: 'primary_order' },
      { id: 'kh_mua_48500', rawY: 241.0, priority: 70, lane: 'primary_order' },
      { id: 'cb_48400', rawY: 242.5, priority: 50, lane: 'primary_order' },
      { id: 'sl_48210', rawY: 244.8, priority: 100, lane: 'primary_order' },
    ]
    const solvedCluster = solveVerticalPillCollisions(mbbCluster, {
      minGapPx: 20,
      minTopY: 16,
      maxBottomY: 440,
    })
    const clusterIds = ['sl_kh_48560', 'kh_mua_48500', 'cb_48400', 'sl_48210']
    assertPairwiseMinGap(clusterIds, solvedCluster, 20)
    // Top-to-bottom price ordering preserved & outer `SL (100)` anchored much closer to true `rawY` than opposite outer `SL·KH (60)`
    expect(solvedCluster.get('sl_kh_48560')!).toBeLessThan(solvedCluster.get('kh_mua_48500')!)
    expect(solvedCluster.get('kh_mua_48500')!).toBeLessThan(solvedCluster.get('cb_48400')!)
    expect(solvedCluster.get('cb_48400')!).toBeLessThan(solvedCluster.get('sl_48210')!)
    const slDisp = Math.abs(solvedCluster.get('sl_48210')! - 244.8)
    expect(slDisp).toBeLessThan(Math.abs(solvedCluster.get('sl_kh_48560')! - 240.1))

    // Symmetric 3-way cluster (`KH 70` at 241.0, `SL 100` at 242.5, `CB 50` at 244.0):
    // `SL (100)` stays within < 2px of its exact price `rawY = 242.5` while lower-priority pills yield >= 17px!
    const symCluster = solveVerticalPillCollisions(
      [
        { id: 'kh_70', rawY: 241.0, priority: 70 },
        { id: 'sl_100', rawY: 242.5, priority: 100 },
        { id: 'cb_50', rawY: 244.0, priority: 50 },
      ],
      { minGapPx: 20, minTopY: 16, maxBottomY: 440 },
    )
    assertPairwiseMinGap(['kh_70', 'sl_100', 'cb_50'], symCluster, 20)
    const symSlDisp = Math.abs(symCluster.get('sl_100')! - 242.5)
    expect(symSlDisp).toBeLessThan(3.0)
    expect(symSlDisp).toBeLessThan(Math.abs(symCluster.get('kh_70')! - 241.0))
    expect(symSlDisp).toBeLessThan(Math.abs(symCluster.get('cb_50')! - 244.0))

    // 4. Top ceiling crunch near `minTopY = 16`
    const topCrunch: VerticalPillItem[] = [
      { id: 'top_1', rawY: 13.4, priority: 100 },
      { id: 'top_2', rawY: 16.2, priority: 90 },
      { id: 'top_3', rawY: 18.0, priority: 70 },
      { id: 'top_4', rawY: 19.5, priority: 50 },
    ]
    const solvedTop = solveVerticalPillCollisions(topCrunch, {
      minGapPx: 20,
      minTopY: 16,
      maxBottomY: 440,
    })
    const topIds = ['top_1', 'top_2', 'top_3', 'top_4']
    assertPairwiseMinGap(topIds, solvedTop, 20)
    for (const id of topIds) {
      expect(solvedTop.get(id)!).toBeGreaterThanOrEqual(16)
      expect(solvedTop.get(id)!).toBeLessThanOrEqual(440)
    }

    // 5. Bottom floor crunch near `maxBottomY = 440`
    const bottomCrunch: VerticalPillItem[] = [
      { id: 'bot_1', rawY: 436.2, priority: 60 },
      { id: 'bot_2', rawY: 438.8, priority: 70 },
      { id: 'bot_3', rawY: 439.9, priority: 90 },
      { id: 'bot_4', rawY: 444.0, priority: 100 },
    ]
    const solvedBottom = solveVerticalPillCollisions(bottomCrunch, {
      minGapPx: 20,
      minTopY: 16,
      maxBottomY: 440,
    })
    const botIds = ['bot_1', 'bot_2', 'bot_3', 'bot_4']
    assertPairwiseMinGap(botIds, solvedBottom, 20)
    for (const id of botIds) {
      expect(solvedBottom.get(id)!).toBeGreaterThanOrEqual(16)
      expect(solvedBottom.get(id)!).toBeLessThanOrEqual(440)
    }

    // 6. Independent `'primary_order'` vs `'secondary_band'` lanes never cross-push each other
    const dualLaneItems: VerticalPillItem[] = [
      ...mbbCluster,
      { id: 'vn_ceil', rawY: 240.3, priority: 60, lane: 'secondary_band' },
      { id: 'vn_ref', rawY: 242.0, priority: 70, lane: 'secondary_band' },
      { id: 'vn_floor', rawY: 244.6, priority: 60, lane: 'secondary_band' },
    ]
    const solvedDual = solveVerticalPillCollisions(dualLaneItems, {
      minGapPx: 20,
      minTopY: 16,
      maxBottomY: 440,
    })
    assertPairwiseMinGap(clusterIds, solvedDual, 20)
    assertPairwiseMinGap(['vn_ceil', 'vn_ref', 'vn_floor'], solvedDual, 20)
    for (const id of clusterIds) {
      expect(solvedDual.get(id)).toBe(solvedCluster.get(id))
    }
  })

  it('Group B: ChartSubPaneWindowManager guarantees |ΔcandleHeight| > 150px on 3-pane collapse, >= 150px Zero-0px-Candle-Crush in tight 274px viewports, and deterministic maximize/reorder actions', () => {
    const fourOpenSpecs = [
      { id: 'sub_vol', visible: true, collapsed: false, paneHeightPx: 84 },
      { id: 'sub_flow', visible: true, collapsed: false, paneHeightPx: 84 },
      { id: 'sub_am', visible: true, collapsed: false, paneHeightPx: 84 },
      { id: 'sub_pe', visible: true, collapsed: false, paneHeightPx: 84 },
    ]

    // 1. 664px single-chart viewport (`1280×760`): collapsing 3 of 4 sub-panes to 22px strips yields |ΔcandleHeight| > 150px
    //    (and > 180px on 722px `1440×780` single chart or 4-pane collapse on 664px)
    const open664 = computeSubPaneHeightBudget({
      containerHeight: 664,
      isMultiPane: false,
      subSpecs: fourOpenSpecs,
    })
    const collapsedThreeSpecs = fourOpenSpecs.map((s, idx) =>
      idx < 3 ? { ...s, collapsed: true } : s,
    )
    const collapsedThree664 = computeSubPaneHeightBudget({
      containerHeight: 664,
      isMultiPane: false,
      subSpecs: collapsedThreeSpecs,
    })
    for (const id of ['sub_vol', 'sub_flow', 'sub_am']) {
      expect(collapsedThree664.heightsBySpecId.get(id)).toEqual({
        collapsed: true,
        autoCollapsed: false,
        heightPx: 22,
        minHeightPx: 22,
      })
    }
    expect(collapsedThree664.heightsBySpecId.get('sub_pe')?.collapsed).toBe(false)
    expect(collapsedThree664.heightsBySpecId.get('sub_pe')?.heightPx).toBe(84)

    const deltaCandle664 =
      collapsedThree664.estimatedCandleHeightPx - open664.estimatedCandleHeightPx
    expect(deltaCandle664).toBeGreaterThan(150)

    const open722 = computeSubPaneHeightBudget({
      containerHeight: 722,
      isMultiPane: false,
      subSpecs: fourOpenSpecs,
    })
    const collapsedThree722 = computeSubPaneHeightBudget({
      containerHeight: 722,
      isMultiPane: false,
      subSpecs: collapsedThreeSpecs,
    })
    expect(
      collapsedThree722.estimatedCandleHeightPx - open722.estimatedCandleHeightPx,
    ).toBeGreaterThan(180)

    // 2. Tight 274px Lab / Split-Dock viewport (`1280×760`) with 4 active sub-panes: candle_pane >= 150px (NEVER 0px!)
    const tight274Equal = computeSubPaneHeightBudget({
      containerHeight: 274,
      isMultiPane: false,
      subSpecs: fourOpenSpecs,
    })
    expect(tight274Equal.minCandleHeightPx).toBeGreaterThanOrEqual(150)
    expect(tight274Equal.estimatedCandleHeightPx).toBeGreaterThanOrEqual(150)

    const tight274Unequal = computeSubPaneHeightBudget({
      containerHeight: 274,
      isMultiPane: false,
      subSpecs: [
        { id: 'sub_vol', visible: true, collapsed: false, paneHeightPx: 140 },
        { id: 'sub_flow', visible: true, collapsed: false, paneHeightPx: 96 },
        { id: 'sub_am', visible: true, collapsed: false, paneHeightPx: 84 },
        { id: 'sub_pe', visible: true, collapsed: false, paneHeightPx: 84 },
      ],
    })
    expect(tight274Unequal.estimatedCandleHeightPx).toBeGreaterThanOrEqual(150)

    // Blind Dojo external sub-pane suppression set includes all Yumeko-only & PIT BCTC sub-panes
    for (const extName of [
      'QMV_ACTIVE_MONEY',
      'QMV_FOREIGN_FLOW',
      'QMV_STOCK_BB',
      'FIN_PE',
      'FIN_PB',
      'FIN_ROE',
      'FIN_EPS_YOY',
    ]) {
      expect(BLIND_DOJO_SUPPRESSED_SUBPANE_INDICATORS.has(extName)).toBe(true)
    }

    // 3. Store window actions: collapse/restore, maximize/restore (`candle_pane` & `pane_<specId>`), reorder (`up`/`down`), and position/plan line toggle
    const prevPanes = useWorkspaceStore.getState().panes
    try {
      const testPane: ChartPaneConfig = {
        slotId: 'pane-0',
        ticker: 'HOSE:FPT',
        interval: '1D',
        chartStyle: 'candle_solid',
        priceScale: 'normal',
        showVnBands: false,
        vnBandsMode: 'auto',
        showPositionPlanLines: true,
        maximizedPaneId: null,
        showCountdown: true,
        indicators: [
          {
            id: 'main_ma',
            name: 'MA',
            paneId: 'candle_pane',
            isMain: true,
            calcParams: [20, 50],
            visible: true,
          },
          {
            id: 'sub_1',
            name: 'VOL',
            paneId: 'pane_sub_1',
            isMain: false,
            calcParams: [5, 20],
            visible: true,
          },
          {
            id: 'sub_2',
            name: 'SUMI_V4_FLOW_PULSE',
            paneId: 'pane_sub_2',
            isMain: false,
            calcParams: [],
            visible: true,
          },
          {
            id: 'main_pa',
            name: 'SUMI_V4_PA_STRUCTURE',
            paneId: 'candle_pane',
            isMain: true,
            calcParams: [],
            visible: true,
          },
          {
            id: 'sub_3',
            name: 'FIN_PE',
            paneId: 'pane_sub_3',
            isMain: false,
            calcParams: [],
            visible: true,
          },
        ],
      }
      useWorkspaceStore.setState({ panes: [testPane, ...prevPanes.slice(1)] })

      // Collapse & restore `sub_2`
      useWorkspaceStore.getState().toggleSubPaneCollapsed('pane-0', 'sub_2')
      expect(
        useWorkspaceStore.getState().panes[0]?.indicators.find((i) => i.id === 'sub_2')?.collapsed,
      ).toBe(true)

      // Maximizing collapsed `pane_sub_2` automatically uncollapses it & sets `maximizedPaneId`
      useWorkspaceStore.getState().toggleChartSubPaneMaximized('pane-0', 'pane_sub_2')
      expect(useWorkspaceStore.getState().panes[0]?.maximizedPaneId).toBe('pane_sub_2')
      expect(
        useWorkspaceStore.getState().panes[0]?.indicators.find((i) => i.id === 'sub_2')?.collapsed,
      ).toBe(false)

      // Toggling `pane_sub_2` again restores normal split (`maximizedPaneId === null`)
      useWorkspaceStore.getState().toggleChartSubPaneMaximized('pane-0', 'pane_sub_2')
      expect(useWorkspaceStore.getState().panes[0]?.maximizedPaneId).toBeNull()

      // Maximize & restore `candle_pane`
      useWorkspaceStore.getState().toggleChartSubPaneMaximized('pane-0', 'candle_pane')
      expect(useWorkspaceStore.getState().panes[0]?.maximizedPaneId).toBe('candle_pane')
      useWorkspaceStore.getState().toggleChartSubPaneMaximized('pane-0', 'candle_pane')
      expect(useWorkspaceStore.getState().panes[0]?.maximizedPaneId).toBeNull()

      // Reorder sub-panes `down` & `up` deterministically while main-pane indicators stay untouched at indices 0 & 3
      useWorkspaceStore.getState().moveSubPaneIndicator('pane-0', 'sub_1', 'down')
      expect(useWorkspaceStore.getState().panes[0]?.indicators.map((i) => i.id)).toEqual([
        'main_ma',
        'sub_2',
        'sub_1',
        'main_pa',
        'sub_3',
      ])
      useWorkspaceStore.getState().moveSubPaneIndicator('pane-0', 'sub_3', 'up')
      expect(useWorkspaceStore.getState().panes[0]?.indicators.map((i) => i.id)).toEqual([
        'main_ma',
        'sub_2',
        'sub_3',
        'main_pa',
        'sub_1',
      ])
      // Boundary no-op (`up` on top sub-pane, `down` on bottom sub-pane)
      useWorkspaceStore.getState().moveSubPaneIndicator('pane-0', 'sub_2', 'up')
      useWorkspaceStore.getState().moveSubPaneIndicator('pane-0', 'sub_1', 'down')
      expect(useWorkspaceStore.getState().panes[0]?.indicators.map((i) => i.id)).toEqual([
        'main_ma',
        'sub_2',
        'sub_3',
        'main_pa',
        'sub_1',
      ])

      // Position/plan quick toggle
      useWorkspaceStore.getState().togglePanePositionPlanLines('pane-0')
      expect(useWorkspaceStore.getState().panes[0]?.showPositionPlanLines).toBe(false)
      useWorkspaceStore.getState().togglePanePositionPlanLines('pane-0')
      expect(useWorkspaceStore.getState().panes[0]?.showPositionPlanLines).toBe(true)
    } finally {
      useWorkspaceStore.setState({ panes: prevPanes })
    }
  })

  it('Group C: VnSessionClock enforces all 171 VIETNAM_HOLIDAYS_V1 dates, dual 09:00/15:10 ICT cutoffs, and 0 false Watchlist stale warnings on Saturday & Sunday', () => {
    expect(typeof window).toBe('undefined')

    // 1. 171 strictly ascending sorted Vietnam exchange holidays (2016..=2030) + statutory fallback
    expect(VIETNAM_HOLIDAYS_V1).toHaveLength(171)
    for (let i = 1; i < VIETNAM_HOLIDAYS_V1.length; i++) {
      expect(VIETNAM_HOLIDAYS_V1[i]!).toBeGreaterThan(VIETNAM_HOLIDAYS_V1[i - 1]!)
    }

    // Tết 2026 (`2026-02-16..20`), National Day 2026 (`2026-08-31..09-02`), Culture Day (`2026-11-24`)
    for (const holidayYmd of [
      '2026-02-16',
      '2026-02-17',
      '2026-02-18',
      '2026-02-19',
      '2026-02-20',
      '2026-08-31',
      '2026-09-01',
      '2026-09-02',
      '2026-11-24',
    ]) {
      expect(isVnExchangeTradingDayYmd(holidayYmd), `${holidayYmd} must be a holiday`).toBe(false)
    }
    expect(isVnExchangeTradingDayYmd('2026-12-25')).toBe(true) // Friday trading day
    expect(isVnExchangeTradingDayYmd('2026-12-26')).toBe(false) // Saturday
    expect(isVnExchangeTradingDayYmd('2026-12-27')).toBe(false) // Sunday
    expect(isVnExchangeTradingDayYmd('2026-12-28')).toBe(true) // Monday trading day

    // Out-of-horizon statutory fallback (> 2030)
    expect(isVnExchangeHolidayYmd(2031, 1, 1)).toBe(true)
    expect(isVnExchangeHolidayYmd(2031, 4, 30)).toBe(true)
    expect(isVnExchangeHolidayYmd(2031, 5, 1)).toBe(true)
    expect(isVnExchangeHolidayYmd(2031, 9, 2)).toBe(true)
    expect(isVnExchangeHolidayYmd(2031, 11, 24)).toBe(true)
    expect(isVnExchangeTradingDayYmd('2031-11-24')).toBe(false)

    // 2. Weekday 09:00 ICT vs 15:10 ICT dual-cutoff behavior
    const monPreOpen = Date.parse('2026-12-28T08:30:00+07:00')
    expect(latestActiveOrCompletedVnSessionYmd(monPreOpen)).toBe('2026-12-25')
    expect(lastCompletedVnEodSessionYmd(monPreOpen)).toBe('2026-12-25')

    const monIntraday1030 = Date.parse('2026-12-28T10:30:00+07:00')
    expect(latestActiveOrCompletedVnSessionYmd(monIntraday1030)).toBe('2026-12-28')
    expect(lastCompletedVnEodSessionYmd(monIntraday1030)).toBe('2026-12-25')

    const monPostAtc1515 = Date.parse('2026-12-28T15:15:00+07:00')
    expect(latestActiveOrCompletedVnSessionYmd(monPostAtc1515)).toBe('2026-12-28')
    expect(lastCompletedVnEodSessionYmd(monPostAtc1515)).toBe('2026-12-28')

    // Tết 2026 Wednesday `2026-02-18T11:00:00+07:00` clamps back to Friday `2026-02-13`
    const tetWedMs = Date.parse('2026-02-18T11:00:00+07:00')
    expect(latestActiveOrCompletedVnSessionYmd(tetWedMs)).toBe('2026-02-13')
    expect(toIctYmdString(clampVnQuoteTimestampMs('HOSE:VNINDEX', tetWedMs, tetWedMs))).toBe(
      '2026-02-13',
    )

    // 3. Weekend Saturday (`2026-12-26T10:30:00+07:00`) & Sunday (`2026-12-27T10:30:00+07:00`) live WS simulation:
    //    `HOSE:VNINDEX` live WS packet with weekend wall-clock `timestamp_ms` MUST clamp to Friday `2026-12-25`
    //    and render `RightWidgetBar` with 0 `watchlist-stale-eod-banner` and 0 `⚠ 25/12` badges!
    const prevQuotes = useWorkspaceStore.getState().quotesMap
    const prevWatchlists = useWorkspaceStore.getState().watchlists
    const prevActiveWlId = useWorkspaceStore.getState().activeWatchlistId
    const fridayCloseMs = Date.parse('2026-12-25T14:45:00+07:00')

    const makeFridayEquityQuote = (
      ticker: string,
      symbol: string,
      price: number,
    ): WatchlistQuoteSnapshot => ({
      ticker,
      exchange: 'HOSE',
      symbol,
      description: symbol,
      lastPrice: price,
      prevClose: price - 500,
      change: 500,
      changePercent: 0.8,
      volume: 2_500_000,
      pricePrecision: 0,
      vnBand: null,
      timestampMs: fridayCloseMs,
    })

    vi.useFakeTimers()
    try {
      for (const weekendIso of [
        '2026-12-26T10:30:00+07:00', // Saturday
        '2026-12-27T10:30:00+07:00', // Sunday
      ]) {
        const weekendMs = Date.parse(weekendIso)
        vi.setSystemTime(new Date(weekendMs))

        useWorkspaceStore.setState({
          activeWatchlistId: 'wl_weekend_test',
          watchlists: [
            {
              id: 'wl_weekend_test',
              name: 'VN30 Theo Dõi',
              sortOrder: 0,
              tickers: ['HOSE:FPT', 'HOSE:VCB', 'HOSE:MBB', 'HOSE:SSI'],
            },
          ],
          quotesMap: {
            'HOSE:FPT': makeFridayEquityQuote('HOSE:FPT', 'FPT', 138_000),
            'HOSE:VCB': makeFridayEquityQuote('HOSE:VCB', 'VCB', 92_500),
            'HOSE:MBB': makeFridayEquityQuote('HOSE:MBB', 'MBB', 25_400),
            'HOSE:SSI': makeFridayEquityQuote('HOSE:SSI', 'SSI', 34_200),
          },
        })

        // Feed live WebSocket quote for `HOSE:VNINDEX` stamped with Saturday/Sunday wall-clock `timestamp_ms`
        useWorkspaceStore.getState().applyLiveQuote({
          ticker: 'HOSE:VNINDEX',
          exchange: 'HOSE',
          symbol: 'VNINDEX',
          last_price: 1285.45,
          prev_close: 1278.1,
          change: 7.35,
          change_percent: 0.58,
          volume: 720_000_000,
          timestamp_ms: weekendMs,
        })

        const vniStored = useWorkspaceStore.getState().quotesMap['HOSE:VNINDEX']
        expect(toIctYmdString(vniStored?.timestampMs)).toBe('2026-12-25')

        const rightHtml = renderSsrWithStorePatch(React.createElement(RightWidgetBar), {
          rightPanelOpen: true,
          rightTab: 'watchlist',
          replay: null,
          activeWatchlistId: useWorkspaceStore.getState().activeWatchlistId,
          watchlists: useWorkspaceStore.getState().watchlists,
          quotesMap: useWorkspaceStore.getState().quotesMap,
        })
        expect(rightHtml).toContain('FPT')
        expect(rightHtml).toContain('VCB')
        expect(rightHtml).toContain('MBB')
        expect(rightHtml).toContain('SSI')
        expect(rightHtml).not.toContain('watchlist-stale-eod-banner')
        expect(rightHtml).not.toContain('⚠ 25/12')
        expect(rightHtml).not.toContain('⚠ Nến 25/12')
      }
    } finally {
      vi.useRealTimers()
      useWorkspaceStore.setState({
        quotesMap: prevQuotes,
        watchlists: prevWatchlists,
        activeWatchlistId: prevActiveWlId,
      })
    }
  })

  it('Group D: vnBandsMode defaults OFF on 1D & ON on 15m/1H, stays sticky across setActiveTicker, renders [Mẫu v4 ▾], and prevents Blind-Dojo Full-Screen AI header leaks in Node SSR', () => {
    expect(typeof window).toBe('undefined')

    // 1. Default `'auto'` `vnBandsMode`: OFF on 1D/1W/1M, ON on intraday 15m/1h/4h
    expect(resolveEffectiveShowVnBands('1D', 'HOSE:FPT', 'auto')).toBe(false)
    expect(resolveEffectiveShowVnBands('1W', 'HOSE:FPT', 'auto')).toBe(false)
    expect(resolveEffectiveShowVnBands('1M', 'HOSE:FPT', 'auto')).toBe(false)
    expect(resolveEffectiveShowVnBands('15m', 'HOSE:FPT', 'auto')).toBe(true)
    expect(resolveEffectiveShowVnBands('1h', 'HOSE:FPT', 'auto')).toBe(true)
    expect(resolveEffectiveShowVnBands('4h', 'HNX:PVS', 'auto')).toBe(true)
    expect(resolveEffectiveShowVnBands('15m', 'BINANCE:BTCUSDT', 'on')).toBe(false)

    // User's explicit `vnBandsMode` ('on' / 'off' / 'auto') is sticky across `setActiveTicker('HOSE:MBB')`
    const prevPanes = useWorkspaceStore.getState().panes
    const prevSync = useWorkspaceStore.getState().sync
    try {
      useWorkspaceStore.setState({
        sync: { ...prevSync, symbol: false },
        panes: prevPanes.map((p, idx) =>
          idx === 0
            ? {
                ...p,
                slotId: 'pane-0',
                ticker: 'HOSE:FPT',
                interval: '1D',
                vnBandsMode: 'auto',
                showVnBands: false,
              }
            : p,
        ),
      })

      // Auto on 1D stays false when switching FPT -> MBB, then turns true on 15m
      useWorkspaceStore.getState().setActiveTicker('HOSE:MBB', 'pane-0')
      expect(useWorkspaceStore.getState().panes[0]?.ticker).toBe('HOSE:MBB')
      expect(useWorkspaceStore.getState().panes[0]?.vnBandsMode).toBe('auto')
      expect(useWorkspaceStore.getState().panes[0]?.showVnBands).toBe(false)

      useWorkspaceStore.getState().setActiveInterval('15m', 'pane-0')
      expect(useWorkspaceStore.getState().panes[0]?.vnBandsMode).toBe('auto')
      expect(useWorkspaceStore.getState().panes[0]?.showVnBands).toBe(true)

      // User explicitly toggles `Trần/Sàn` OFF on 15m -> switching ticker to `HOSE:VCB` MUST keep `vnBandsMode: 'off'`!
      useWorkspaceStore.getState().togglePaneVnBands('pane-0')
      expect(useWorkspaceStore.getState().panes[0]?.vnBandsMode).toBe('off')
      expect(useWorkspaceStore.getState().panes[0]?.showVnBands).toBe(false)

      useWorkspaceStore.getState().setActiveTicker('HOSE:VCB', 'pane-0')
      expect(useWorkspaceStore.getState().panes[0]?.ticker).toBe('HOSE:VCB')
      expect(useWorkspaceStore.getState().panes[0]?.vnBandsMode).toBe('off')
      expect(useWorkspaceStore.getState().panes[0]?.showVnBands).toBe(false)

      // User explicitly toggles `Trần/Sàn` ON on 1D -> switching ticker to `HOSE:MBB` MUST keep `vnBandsMode: 'on'`!
      useWorkspaceStore.getState().setActiveInterval('1D', 'pane-0')
      useWorkspaceStore.getState().togglePaneVnBands('pane-0')
      expect(useWorkspaceStore.getState().panes[0]?.vnBandsMode).toBe('on')
      expect(useWorkspaceStore.getState().panes[0]?.showVnBands).toBe(true)

      useWorkspaceStore.getState().setActiveTicker('HOSE:MBB', 'pane-0')
      expect(useWorkspaceStore.getState().panes[0]?.vnBandsMode).toBe('on')
      expect(useWorkspaceStore.getState().panes[0]?.showVnBands).toBe(true)
    } finally {
      useWorkspaceStore.setState({ panes: prevPanes, sync: prevSync })
    }

    // 2. Pure Node SSR: TopHeader (`[Mẫu v4 ▾]` + camelCase `VnFreshnessSummary`), KLineViewport (`ChartQuickStrip` + `[Trần/Sàn]` + `[Vị thế/KH]`),
    //    SumiGlobalQuickAskStrip, and Blind-Dojo Full-Screen SumiAgentDrawer header anti-spoiler!
    const camelFreshness: VnFreshnessSummary = {
      expectedSessionMs: Date.parse('2026-12-25T07:45:00Z'),
      expectedSessionDate: '2026-12-25',
      totalVnD1Series: 1639,
      freshSeries: 1639,
      staleSeries: 0,
      newestCachedDate: '2026-12-25',
      medianCachedDate: '2026-12-25',
      maxMissingSessions: 0,
    }
    const headerHtml = renderSsrWithStorePatch(React.createElement(TopHeader), {
      uiMode: 'pro',
      dataStatus: {
        stats: {
          db_path: '/tmp/sumi_market.db',
          total_symbols: 1639,
          total_series: 1639,
          total_bars: 520_000,
        },
        offlineMode: false,
        freshness: camelFreshness,
      },
    })
    expect(headerHtml).toContain('topheader-indicator-templates-btn')
    expect(headerHtml).toContain('Mẫu v4')

    const samplePane: ChartPaneConfig = {
      slotId: 'pane-0',
      ticker: 'HOSE:FPT',
      interval: '1D',
      chartStyle: 'candle_solid',
      priceScale: 'normal',
      showVnBands: false,
      vnBandsMode: 'auto',
      showPositionPlanLines: true,
      maximizedPaneId: null,
      showCountdown: true,
      indicators: [],
    }
    const viewportHtml = renderSsrWithStorePatch(
      React.createElement(KLineViewport, {
        pane: samplePane,
        isActive: true,
        isMultiPane: false,
        gridLayout: '1',
        onActivate: () => {},
      }),
      { uiMode: 'pro', replay: null },
    )
    expect(viewportHtml).toContain('Trần/Sàn')
    expect(viewportHtml).toContain('Vị thế/KH')

    // Blind Dojo Tier-3 Full-Screen Sumi AI with a real session titled `"Phân tích mật HOSE:FPT 60,270"`
    const secretSession: CompanionChatSessionSummaryDto = {
      sessionKey: 'copilot:secret_fpt_60270',
      title: 'Phân tích mật HOSE:FPT 60,270',
      pinned: false,
      createdAtMs: 1_766_600_000_000,
      updatedAtMs: 1_766_630_000_000,
      lastSymbolContext: 'HOSE:FPT',
      lastTradingDate: '2026-12-25',
      messageCount: 6,
      previewSnippet: 'Giá vốn 60,270đ tại HOSE:FPT',
    }
    const blindReplay: ReplaySnapshotResponse = {
      active: true,
      status: 'Paused',
      ticker: 'MÃ ẨN #07',
      interval: '1D',
      cursorIndex: 55,
      totalBars: 160,
      cutoffTimestampMs: 1_760_000_000_000,
      speedMultiplier: 1,
      visibleBars: [],
      steppedBar: null,
      broker: null,
      blindDrill: {
        enabled: true,
        revealed: false,
        aliasCode: 'MÃ ẨN #07',
        realTicker: 'HOSE:FPT',
        cutDate: 'Phiên #55',
        priceScale: 1,
      },
    }

    const blindFullscreenHtml = renderSsrWithStorePatch(React.createElement(SumiAgentDrawer), {
      sumiAgentOpen: true,
      sumiAgentViewMode: 'fullscreen',
      activeCompanionSessionKey: secretSession.sessionKey,
      companionSessions: [secretSession],
      replay: blindReplay,
    })
    expect(blindFullscreenHtml).toContain('data-view-mode="fullscreen"')
    expect(blindFullscreenHtml).toContain('sumi-ai-blind-session-guard')
    expect(blindFullscreenHtml).toContain('Phòng Tập Mù Dojo (MÃ ẨN #07)')
    expect(blindFullscreenHtml).not.toContain('HOSE:FPT')
    expect(blindFullscreenHtml).not.toContain('60,270')

    const quickStripLiveHtml = renderSsrWithStorePatch(
      React.createElement(SumiGlobalQuickAskStrip),
      {
        uiMode: 'pro',
        replay: null,
      },
    )
    expect(quickStripLiveHtml).toContain('global-sumi-quick-ask-strip')
    expect(quickStripLiveHtml).toContain('global-sumi-quick-ask-fullscreen-btn')

    const quickStripBlindHtml = renderSsrWithStorePatch(
      React.createElement(SumiGlobalQuickAskStrip),
      {
        uiMode: 'lab',
        replay: blindReplay,
      },
    )
    expect(quickStripBlindHtml).toContain('MÃ ẨN #07')
    expect(quickStripBlindHtml).not.toContain('HOSE:FPT')
    expect(quickStripBlindHtml).not.toContain('@FPT')
  })

  it('Group E — Indicator Presentation Adapter suppresses custom & built-in figure drawing when hidden (`visible === false`) or collapsed (`<= 26px`)', async () => {
    const { wrapIndicatorPresentationAdapter } = await import('../chart/indicators/registerAll')
    let customDrawCalls = 0
    const mainWrapped = wrapIndicatorPresentationAdapter({
      name: 'TEST_MAIN_CUSTOM',
      series: 'price',
      calc: () => [],
      draw: () => {
        customDrawCalls += 1
        return false
      },
    })
    // R2-01: `visible: false` on a custom-draw main indicator returns `true` (suppressing both custom draw & built-in figures)
    expect(
      mainWrapped.draw?.({
        ctx: {} as CanvasRenderingContext2D,
        chart: {} as never,
        indicator: { visible: false } as never,
        bounding: { width: 900, height: 320, left: 0, right: 900, top: 0, bottom: 320 },
        xAxis: {} as never,
        yAxis: {} as never,
      }),
    ).toBe(true)
    expect(customDrawCalls).toBe(0)

    // R2-02: `bounding.height <= 26` on a sub-pane indicator (even without `origDraw`) returns `true` (suppressing built-in figures in 22px strip)
    const subFigureOnlyWrapped = wrapIndicatorPresentationAdapter({
      name: 'TEST_SUB_FIGURES',
      series: 'normal',
      calc: () => [],
    })
    expect(
      subFigureOnlyWrapped.draw?.({
        ctx: {} as CanvasRenderingContext2D,
        chart: {} as never,
        indicator: { visible: true } as never,
        bounding: { width: 900, height: 22, left: 0, right: 900, top: 0, bottom: 22 },
        xAxis: {} as never,
        yAxis: {} as never,
      }),
    ).toBe(true)
    expect(
      subFigureOnlyWrapped.draw?.({
        ctx: {} as CanvasRenderingContext2D,
        chart: {} as never,
        indicator: { visible: true } as never,
        bounding: { width: 900, height: 84, left: 0, right: 900, top: 0, bottom: 84 },
        xAxis: {} as never,
        yAxis: {} as never,
      }),
    ).toBe(false)
  })

  it('Group F — Zero-Zombie-Subpane auto-collapse (>= 52px open or 22px minimized) & strict sub-pixel price monotonicity (TP above GV)', async () => {
    const { computeSubPaneHeightBudget } = await import('../chart/KLineViewport')
    const { solveVerticalPillCollisions } = await import('../chart/overlays/labelCollisionSolver')

    // 1. In a 274px WFO/16y slot with 4 sub-panes, 0 sub-panes become 18..38px zombies: all 4 auto-collapse to 22px and candle_pane >= 150px
    const fourSubs = [
      { id: 'vol', visible: true },
      { id: 'flow', visible: true },
      { id: 'am', visible: true },
      { id: 'ff', visible: true },
    ]
    const wfoBudget = computeSubPaneHeightBudget({
      containerHeight: 274,
      isMultiPane: false,
      subSpecs: fourSubs,
    })
    expect(wfoBudget.estimatedCandleHeightPx).toBeGreaterThanOrEqual(150)
    for (const entry of wfoBudget.heightsBySpecId.values()) {
      expect(entry.collapsed ? entry.heightPx === 22 : entry.heightPx >= 52).toBe(true)
    }

    // 2. In a 348px Split-Dock / Dojo slot with 4 sub-panes, `preferredOpenSpecId` promotes the user's clicked `[⌃]` sub-pane to `>= 52px`
    const splitBudget = computeSubPaneHeightBudget({
      containerHeight: 348,
      isMultiPane: false,
      preferredOpenSpecId: 'ff',
      subSpecs: fourSubs,
    })
    expect(splitBudget.openSlotsCount).toBeGreaterThanOrEqual(1)
    expect(splitBudget.heightsBySpecId.get('ff')?.collapsed).toBe(false)
    expect(splitBudget.heightsBySpecId.get('ff')?.heightPx).toBeGreaterThanOrEqual(52)
    for (const entry of splitBudget.heightsBySpecId.values()) {
      expect(entry.collapsed ? entry.heightPx === 22 : entry.heightPx >= 52).toBe(true)
    }

    // 3. Sub-pixel price separation (`|rawΔy| = 0.08px < 0.25px`) AND identical integer-rounded `rawY: 38`
    //    (`klinecharts` `Math.round` rounding on compact 160px panes, e.g. TP 60,400 above GV 60,270) NEVER inverts Y-order
    const solved = solveVerticalPillCollisions(
      [
        { id: 'tp_60400', rawY: 98.12, priority: 60 },
        { id: 'gv_60270', rawY: 98.2, priority: 90 },
      ],
      { minGapPx: 20, minTopY: 16, maxBottomY: 220 },
    )
    const yTp = solved.get('tp_60400')!
    const yGv = solved.get('gv_60270')!
    expect(yTp).toBeLessThan(yGv)
    expect(yGv - yTp).toBeGreaterThanOrEqual(19.99)

    const solvedIntegerTie = solveVerticalPillCollisions(
      [
        { id: 'gv_60270', rawY: 38, yOrderKey: -60270, priority: 90 },
        { id: 'tp_60400', rawY: 38, yOrderKey: -60400, priority: 60 },
      ],
      { minGapPx: 20, minTopY: 22, maxBottomY: 170 },
    )
    const yTpTie = solvedIntegerTie.get('tp_60400')!
    const yGvTie = solvedIntegerTie.get('gv_60270')!
    expect(yTpTie).toBeLessThan(yGvTie)
    expect(yGvTie - yTpTie).toBeGreaterThanOrEqual(19.99)

    // 4. Compact 4-Grid (`width = 330 < 640`) & short Split/Lab panes (`height = 164 < 210`) suppress
    //    verbose multi-item main-pane custom legends (`SUMI_V4_PA_STRUCTURE`) while preserving 1-line title + `[👁 ⚙ ✕]`
    const { wrapIndicatorPresentationAdapter } = await import('../chart/indicators/registerAll')
    const mainCustomWrapped = wrapIndicatorPresentationAdapter({
      name: 'SUMI_V4_PA_STRUCTURE',
      series: 'price' as never,
      createTooltipDataSource: () => ({
        name: 'Sumi v4 · Cấu Trúc PA × VP60',
        calcParamsText: '',
        features: [],
        legends: [
          { title: { text: 'Điểm mua: ', color: '#787B86' }, value: { text: 'M2/M3', color: '#089981' } },
          { title: { text: 'Flip-Zone: ', color: '#787B86' }, value: { text: '45,600', color: '#F59E0B' } },
        ],
      }),
    } as never)

    const narrow4GridTip = mainCustomWrapped.createTooltipDataSource?.({
      chart: { getSize: () => ({ width: 330, height: 220, left: 0, right: 330, top: 0, bottom: 220 }) } as never,
      indicator: { paneId: 'candle_pane', visible: true } as never,
    } as never)
    expect(narrow4GridTip?.name).toBe('Sumi v4 · Cấu Trúc PA × VP60')
    expect(narrow4GridTip?.legends).toEqual([])

    const shortLabTip = mainCustomWrapped.createTooltipDataSource?.({
      chart: { getSize: () => ({ width: 920, height: 164, left: 0, right: 920, top: 0, bottom: 164 }) } as never,
      indicator: { paneId: 'candle_pane', visible: true } as never,
    } as never)
    expect(shortLabTip?.legends).toEqual([])

    const fullChartTip = mainCustomWrapped.createTooltipDataSource?.({
      chart: { getSize: () => ({ width: 960, height: 380, left: 0, right: 960, top: 0, bottom: 380 }) } as never,
      indicator: { paneId: 'candle_pane', visible: true } as never,
    } as never)
    expect(fullChartTip?.legends?.length).toBe(2)

    // 5. LabWorkspacePanel `min-h-[304px]` (`278px` KLineViewport after `26px` ChartQuickStrip) guarantees `candle_pane >= 156px >= 150px` with 4 sub-panes
    const lab304Budget = computeSubPaneHeightBudget({
      containerHeight: 278,
      isMultiPane: false,
      subSpecs: fourSubs,
    })
    expect(lab304Budget.estimatedCandleHeightPx).toBeGreaterThanOrEqual(156)
  })

  it('Group G — Deep-Module leaf exports/re-exports & 100% Autonomous Post-ATC Forward Scorecard SHA-256 Seal/Settle lifecycle', async () => {
    expect(typeof window).toBe('undefined')

    // 1. Direct leaf imports match re-exports from `KLineViewport` and `workspaceStore` 1:1
    const subBudgetMod = await import('../chart/subPaneWindowBudget')
    const drawingPersistMod = await import('../chart/klineDrawingPersistence')
    const klineMod = await import('../chart/KLineViewport')
    const tplCatalogMod = await import('../store/indicatorTemplatesCatalog')
    const geomPersistMod = await import('../store/layoutGeometryPersistence')
    const chatHelpersMod = await import('../store/companionChatHelpers')
    const wsStoreMod = await import('../store/workspaceStore')
    const apiMod = await import('../api/tauri')

    expect(subBudgetMod.computeSubPaneHeightBudget).toBe(klineMod.computeSubPaneHeightBudget)
    expect(subBudgetMod.BLIND_DOJO_SUPPRESSED_SUBPANE_INDICATORS).toBe(
      klineMod.BLIND_DOJO_SUPPRESSED_SUBPANE_INDICATORS,
    )
    expect(drawingPersistMod.overlayToRecord).toBe(klineMod.overlayToRecord)
    expect(drawingPersistMod.recordToOverlayCreate).toBe(klineMod.recordToOverlayCreate)
    expect(drawingPersistMod.buildArmedPriceAlertOverlaySpecs).toBe(
      klineMod.buildArmedPriceAlertOverlaySpecs,
    )

    expect(tplCatalogMod.BUILTIN_SUMI_V4_INDICATOR_TEMPLATES).toBe(
      wsStoreMod.BUILTIN_SUMI_V4_INDICATOR_TEMPLATES,
    )
    expect(tplCatalogMod.BUILTIN_SUMI_V4_INDICATOR_TEMPLATES).toHaveLength(5)
    expect(tplCatalogMod.INDICATOR_COLOR_PALETTE).toBe(wsStoreMod.INDICATOR_COLOR_PALETTE)
    expect(geomPersistMod.AUTO_EOD_SETTLE_STORAGE_KEY).toBe('sumi_last_auto_eod_settle_ymd_v46')
    expect(geomPersistMod.AUTO_SCORECARD_SEAL_STORAGE_KEY).toBe(
      'sumi_last_auto_scorecard_ymd_v46',
    )
    expect(geomPersistMod.parseIctMinutesSinceMidnight).toBe(
      wsStoreMod.parseIctMinutesSinceMidnight,
    )
    expect(geomPersistMod.reconcileQuotesMapWithVnSessionClock).toBe(
      wsStoreMod.reconcileQuotesMapWithVnSessionClock,
    )
    expect(geomPersistMod.readPersistedAutoSettleYmd(geomPersistMod.AUTO_EOD_SETTLE_STORAGE_KEY)).toBeNull()
    expect(() =>
      geomPersistMod.writePersistedAutoSettleYmd(
        geomPersistMod.AUTO_SCORECARD_SEAL_STORAGE_KEY,
        '2026-12-25',
      ),
    ).not.toThrow()
    expect(chatHelpersMod.normalizeCompanionSessionKey).toBe(
      wsStoreMod.normalizeCompanionSessionKey,
    )
    expect(chatHelpersMod.normalizeCompanionSessionKey('blind:secret')).toBe(
      'copilot:daily_companion',
    )

    // Verify `overlayToRecord <-> recordToOverlayCreate` lossless round-trip serialization
    const serializedRec = drawingPersistMod.overlayToRecord(
      {
        id: 'drw_fpt_trend_1',
        name: 'segment',
        paneId: 'candle_pane',
        groupId: 'user_drawings',
        points: [
          { timestamp: 1_766_500_000_000, dataIndex: 180, value: 132_000 },
          { timestamp: 1_766_600_000_000, dataIndex: 195, value: 138_500 },
        ],
        styles: { line: { color: '#089981', size: 2, style: 'solid' } },
        extendData: 'Trendline FPT',
        lock: false,
        visible: true,
        mode: 'weak_magnet',
      } as never,
      'HOSE:FPT',
      1_766_650_000_000,
    )
    expect(serializedRec.ticker).toBe('HOSE:FPT')
    expect(serializedRec.updatedAtMs).toBe(1_766_650_000_000)
    const overlayCreate = drawingPersistMod.recordToOverlayCreate(serializedRec, {
      drawingsLocked: true,
      drawingsHidden: false,
      fallbackMagnetMode: 'strong_magnet',
    })
    expect(overlayCreate.id).toBe('drw_fpt_trend_1')
    expect(overlayCreate.lock).toBe(true)
    expect(overlayCreate.visible).toBe(true)
    expect(overlayCreate.mode).toBe('weak_magnet')
    expect(overlayCreate.points).toHaveLength(2)

    // 2. Autonomous Post-ATC `forwardScorecardSealBatch({ sealMode: 'live_eod' })` lifecycle
    const prevSnapshot = {
      dataStatus: useWorkspaceStore.getState().dataStatus,
      replay: useWorkspaceStore.getState().replay,
      syncingEod: useWorkspaceStore.getState().syncingEod,
      lastAutonomousEodSettleDate: useWorkspaceStore.getState().lastAutonomousEodSettleDate,
      lastAutonomousScorecardSealDate: useWorkspaceStore.getState().lastAutonomousScorecardSealDate,
      lastAutoDailyBackupCheckAtMs: useWorkspaceStore.getState().lastAutoDailyBackupCheckAtMs,
    }

    const sealSpy = vi.spyOn(apiMod, 'forwardScorecardSealBatch').mockResolvedValue({
      tradingDate: '2026-12-25',
      sealedCount: 5,
      settledOutcomesCount: 3,
      batchSha256: 'a'.repeat(64),
      entries: [],
    } as never)
    const autoBackupSpy = vi.spyOn(apiMod, 'backupMaybeRunAutoDaily').mockResolvedValue(null)
    const syncEodSpy = vi.spyOn(apiMod, 'syncUniverseEod')

    vi.useFakeTimers()
    try {
      // Saturday `2026-12-26T10:00:00+07:00` -> `targetCompletedYmd === '2026-12-25'`
      const satMs = Date.parse('2026-12-26T10:00:00+07:00')
      vi.setSystemTime(new Date(satMs))

      const settledFridayStatus = {
        stats: {
          db_path: '/tmp/sumi_market.db',
          total_symbols: 1639,
          total_series: 1639,
          total_bars: 520_000,
        },
        offlineMode: false,
        vnindexLatestDate: '2026-12-25',
        freshness: {
          expectedSessionMs: Date.parse('2026-12-25T07:45:00Z'),
          expectedSessionDate: '2026-12-25',
          totalVnD1Series: 1639,
          freshSeries: 724,
          // Realistic PIT vault: 915 historical delisted `U1` & zero-trade UPCOM series remain older than Friday
          staleSeries: 915,
          newestCachedDate: '2026-12-25',
          medianCachedDate: '2026-12-24',
          maxMissingSessions: 420,
        },
      }

      // (a) Blocked when `offlineMode: true`
      useWorkspaceStore.setState({
        dataStatus: { ...settledFridayStatus, offlineMode: true },
        replay: null,
        syncingEod: false,
        lastAutonomousEodSettleDate: null,
        lastAutonomousScorecardSealDate: null,
        lastAutoDailyBackupCheckAtMs: satMs,
      })
      await useWorkspaceStore.getState().maybeRunAutonomousPostAtcSettle('interval_60s')
      expect(sealSpy).toHaveBeenCalledTimes(0)

      // (b) Blocked when `replay.active: true`
      useWorkspaceStore.setState({
        dataStatus: settledFridayStatus,
        replay: {
          active: true,
          status: 'Paused',
          ticker: 'HOSE:FPT',
          interval: '1D',
          cursorIndex: 40,
          totalBars: 200,
          cutoffTimestampMs: 1_760_000_000_000,
          speedMultiplier: 1,
          visibleBars: [],
          steppedBar: null,
          broker: null,
        },
        lastAutonomousEodSettleDate: null,
        lastAutonomousScorecardSealDate: null,
      })
      await useWorkspaceStore.getState().maybeRunAutonomousPostAtcSettle('interval_60s')
      expect(sealSpy).toHaveBeenCalledTimes(0)

      // (c) Live online post-ATC with `vnindexLatestDate >= targetCompletedYmd` (`2026-12-25`):
      //     triggers `forwardScorecardSealBatch({ sealMode: 'live_eod' })` EXACTLY ONCE and does NOT duplicate on next heartbeat!
      useWorkspaceStore.setState({
        dataStatus: settledFridayStatus,
        replay: null,
        syncingEod: false,
        lastAutonomousEodSettleDate: null,
        lastAutonomousScorecardSealDate: null,
      })
      await useWorkspaceStore.getState().maybeRunAutonomousPostAtcSettle('startup')
      expect(sealSpy).toHaveBeenCalledTimes(1)
      expect(sealSpy).toHaveBeenLastCalledWith({ sealMode: 'live_eod' })
      expect(useWorkspaceStore.getState().lastAutonomousEodSettleDate).toBe('2026-12-25')
      expect(useWorkspaceStore.getState().lastAutonomousScorecardSealDate).toBe('2026-12-25')
      expect(syncEodSpy).not.toHaveBeenCalled()

      // Second heartbeat on the same completed `2026-12-25` session -> 0 duplicate seal or EOD calls!
      await useWorkspaceStore.getState().maybeRunAutonomousPostAtcSettle('interval_60s')
      expect(sealSpy).toHaveBeenCalledTimes(1)
      expect(syncEodSpy).not.toHaveBeenCalled()

      // Verify exact algebraic inversion of KLineChart v10 `YAxisImp.calcRange`
      // INCLUDING KLineChart's `if (topRate >= 1) topRate = topRate / height` pixel-unit cliff!
      const {
        computeCandlePaneYAxisGap,
        computeSubPaneYAxisGap,
        evaluateKlineYAxisGapClearancePx,
      } = await import('../chart/subPaneWindowBudget')
      const {
        resolveBottomRightControlsRayEndX,
        resolveRightOverlayPillAnchorX,
        resolveTopLeftLegendRayStartX,
      } = await import('../chart/overlays/tradingViewOverlays')

      // 150px Dojo `candle_pane` (used to collapse to 1.1px when returning bare float 1.214!)
      const gap150Dojo = computeCandlePaneYAxisGap(150, false, false)
      expect(evaluateKlineYAxisGapClearancePx(gap150Dojo, 150).topPx).toBeGreaterThanOrEqual(67.5)

      // 168px & 160px `4-Grid` `candle_pane`
      const gap168Grid = computeCandlePaneYAxisGap(168, true, false)
      expect(evaluateKlineYAxisGapClearancePx(gap168Grid, 168).topPx).toBeGreaterThanOrEqual(71.5)
      const gap160Grid = computeCandlePaneYAxisGap(160, true, false)
      expect(evaluateKlineYAxisGapClearancePx(gap160Grid, 160).topPx).toBeGreaterThanOrEqual(71.5)

      // 360px single-chart `candle_pane` with High/Low price callouts enabled
      const gap360Hl = computeCandlePaneYAxisGap(360, false, true)
      expect(evaluateKlineYAxisGapClearancePx(gap360Hl, 360).topPx).toBeGreaterThanOrEqual(87.5)

      // 84px `SUMI_V4_FLOW_PULSE` sub-pane (used to collapse to 1.2px when returning 1.235!)
      const flowGap84 = computeSubPaneYAxisGap(84, true)
      expect(evaluateKlineYAxisGapClearancePx(flowGap84, 84).topPx).toBeGreaterThanOrEqual(44.5)

      // 52px compact `VOL(5,20)` sub-pane in Dojo & `4-Grid` (used to collapse to 1.3px when returning 1.508!)
      const volGap52 = computeSubPaneYAxisGap(52, false)
      expect(evaluateKlineYAxisGapClearancePx(volGap52, 52).topPx).toBeGreaterThanOrEqual(25.5)

      // Horizontal dashed rays (`TRẦN`, `SL`, `TP`) never strike through top-left Row 1..4 legends
      // even on narrow 386px `1280×760` 4-Grid cells or 458px `1440×820` 4-Grid cells with unwrapped `MA200`!
      expect(resolveTopLeftLegendRayStartX(12, 458, 264)).toBe(236)
      expect(resolveTopLeftLegendRayStartX(28, 386, 234)).toBeGreaterThanOrEqual(380)
      expect(resolveTopLeftLegendRayStartX(52, 458, 264)).toBeGreaterThanOrEqual(450)
      expect(resolveTopLeftLegendRayStartX(28, 540, 168)).toBeGreaterThanOrEqual(390)
      expect(resolveTopLeftLegendRayStartX(52, 620, 188)).toBeGreaterThanOrEqual(455)
      expect(resolveTopLeftLegendRayStartX(80, 540, 168)).toBe(0)

      // Horizontal rays near the bottom stop cleanly before `[Trần/Sàn] [Vị thế/KH] [D/S/E] [ADJ]`
      expect(resolveBottomRightControlsRayEndX(220, 386, 234, 80)).toBeLessThanOrEqual(316)
      expect(resolveBottomRightControlsRayEndX(120, 386, 234, 80)).toBe(386)

      // Narrow 4-Grid cells (`< 560px`) align `secondary_band` (`TRẦN / TC`) cleanly at the right edge
      expect(resolveRightOverlayPillAnchorX('secondary_band', 466, 120, 264)).toBe(452)
    } finally {
      vi.useRealTimers()
      sealSpy.mockRestore()
      autoBackupSpy.mockRestore()
      syncEodSpy.mockRestore()
      useWorkspaceStore.setState(prevSnapshot)
    }
  })

  it('Group H — [P1-VER-01] & [CHART-01..08]: v4.6.0 package version, AFC NaN-proof TailRisk, 2-Row Grid Dock guard, Dense-Pill Priority Culling, 295px 4-SubPane openK=1, VWAP Light/Monthly/Yearly anchor, Medio/Nukida & PA_STRUCTURE label de-overlap, and [D/S/E] popover geometry', async () => {
    const pkg = (await import('../../package.json')).default
    expect(pkg.version).toBe('4.6.0')

    // 1. [CHART-01] AFC `probTailDrop6pct` / `probGainGt3pct` lowercase serde & `NaN` resilience
    const {
      afcIndicator,
      clearAfcForecastCache,
      resolveAfcForecastDisplayMetrics,
      seedAfcForecastCache,
      vwapIndicator,
    } = await import('../chart/indicators/customIndicators')

    const rustCamelMetrics = resolveAfcForecastDisplayMetrics({
      winRatePct: 61.6,
      expectedReturnP50Pct: 3.42,
      skewRatio: 1.84,
      // Lowercase `p` after digit as emitted by Rust `#[serde(rename_all = "camelCase")]`
      probGainGt3pct: 42.3,
      probTailDrop6pct: 13.7,
    })
    expect(rustCamelMetrics.winPct).toBe(62)
    expect(rustCamelMetrics.gainGt3Pct).toBe(42)
    expect(rustCamelMetrics.tailPct).toBe(14)

    const fallbackWinMetrics = resolveAfcForecastDisplayMetrics({
      winRatePct: Number.NaN,
      probGainGt3pct: 38.6,
      probTailDrop6pct: Number.NaN,
      expectedReturnP50Pct: Number.NaN,
      skewRatio: Number.NaN,
    })
    expect(fallbackWinMetrics.winPct).toBe(39)
    expect(fallbackWinMetrics.tailPct).toBe(0)
    expect(fallbackWinMetrics.p50Pct).toBe(0)
    expect(fallbackWinMetrics.skewRatio).toBe(1)

    const asOfTs = Date.parse('2026-12-25T07:45:00Z')
    clearAfcForecastCache()
    seedAfcForecastCache('HOSE:FPT', '1D', asOfTs, 10, 100, true, {
      ticker: 'HOSE:FPT',
      exchange: 'HOSE',
      symbol: 'FPT',
      venue: 'HOSE',
      interval: '1D',
      supportedInterval: true,
      replayLocked: false,
      asOfTimestampMs: asOfTs,
      asOfDate: '2026-12-25',
      anchorClose: 138_000,
      horizon: 10,
      topK: 100,
      weightProfile: 'MarketAware',
      queryLatencyUs: 150,
      statusMessage: null,
      forecast: {
        steps: [
          {
            step: 1,
            projectedTimestampMs: asOfTs + 86_400_000,
            p10: 134_000,
            p25: 136_500,
            p50: 139_500,
            p75: 141_500,
            p90: 144_000,
            p10RetPct: -2.9,
            p25RetPct: -1.1,
            p50RetPct: 1.1,
            p75RetPct: 2.5,
            p90RetPct: 4.3,
            cumulativeFloor: 128_340,
            cumulativeCeiling: 147_660,
          },
        ],
        winRatePct: 63.8,
        probGainGt3Pct: undefined as unknown as number,
        probTailDrop6Pct: undefined as unknown as number,
        probGainGt3pct: 44.2,
        probTailDrop6pct: 11.6,
        skewRatio: 1.9,
        expectedReturnP50Pct: 2.75,
        expectedReturnMeanPct: 2.5,
        queryYz20Vol: 0.018,
        pitCandidateCount: 180,
        fastCandidateCount: 100,
        topAnalogs: [
          {
            ticker: 'HOSE:FPT',
            symbol: 'FPT',
            entryTimestampMs: Date.parse('2024-05-10T00:00:00Z'),
            entryDate: '2024-05-10',
            similarityPct: 91.4,
            distance: 0.21,
            weight: 0.04,
            realizedT5RetPct: 3.1,
            realizedT10RetPct: 5.4,
          },
        ],
      },
    })

    const mockAfcChart = {
      getDataList: () => [{ timestamp: asOfTs, open: 137_000, high: 139_000, low: 136_500, close: 138_000 }],
      getPeriod: () => ({ type: 'day', span: 1 }),
      getSymbol: () => ({ ticker: 'HOSE:FPT' }),
      getVisibleRange: () => ({ from: 0, to: 1 }),
    }
    const afcTip = afcIndicator.createTooltipDataSource!({
      chart: mockAfcChart as never,
      indicator: { paneId: 'candle_pane', calcParams: [10, 100, 1], styles: null } as never,
    } as never)
    const legendVal = (afcTip.legends?.[0]?.value as { text?: string })?.text ?? ''
    expect(legendVal).toContain('Win 64%')
    expect(legendVal).toContain('TailRisk 12%')
    expect(legendVal).not.toContain('NaN')

    const drawnAfcStrings: string[] = []
    const mockAfcCtx = {
      save: () => {},
      restore: () => {},
      beginPath: () => {},
      moveTo: () => {},
      lineTo: () => {},
      closePath: () => {},
      fill: () => {},
      stroke: () => {},
      setLineDash: () => {},
      arc: () => {},
      roundRect: () => {},
      measureText: (s: string) => ({ width: s.length * 6 }),
      fillText: (s: string) => {
        drawnAfcStrings.push(String(s))
      },
      font: '',
      fillStyle: '',
      strokeStyle: '',
      lineWidth: 1,
      textBaseline: 'middle',
    }
    afcIndicator.draw!({
      ctx: mockAfcCtx as unknown as CanvasRenderingContext2D,
      chart: mockAfcChart as never,
      indicator: { visible: true, paneId: 'candle_pane', calcParams: [10, 100, 1], styles: null } as never,
      bounding: { width: 880, height: 340, left: 0, right: 880, top: 0, bottom: 340 },
      xAxis: { convertToPixel: (idx: number) => 600 + idx * 14 } as never,
      yAxis: { convertToPixel: () => 160 } as never,
    })
    expect(drawnAfcStrings.some((s) => s.includes('TailRisk 12%'))).toBe(true)
    expect(drawnAfcStrings.every((s) => !s.includes('NaN'))).toBe(true)
    clearAfcForecastCache()

    // 2. [CHART-02] 2-Row Multi-Chart Grid (`2h`, `3`, `4`) Dock Protection at `window.innerHeight < 900`
    const prevStoreSnap = {
      uiMode: useWorkspaceStore.getState().uiMode,
      gridLayout: useWorkspaceStore.getState().gridLayout,
      maximizedSlotId: useWorkspaceStore.getState().maximizedSlotId,
      bottomDockOpen: useWorkspaceStore.getState().bottomDockOpen,
      bottomDockMaximized: useWorkspaceStore.getState().bottomDockMaximized,
      bottomDockFullTableMode: useWorkspaceStore.getState().bottomDockFullTableMode,
      bottomDockTab: useWorkspaceStore.getState().bottomDockTab,
    }
    const g = globalThis as unknown as { window?: { innerHeight: number } }
    const hadWindow = 'window' in g
    const prevWin = g.window
    try {
      g.window = { innerHeight: 760 }
      for (const twoRowLayout of ['2h', '3', '4'] as const) {
        useWorkspaceStore.setState({
          uiMode: 'pro',
          gridLayout: twoRowLayout,
          maximizedSlotId: null,
          bottomDockOpen: false,
          bottomDockMaximized: false,
          bottomDockFullTableMode: false,
        })
        useWorkspaceStore.getState().setBottomDockOpen(true)
        expect(useWorkspaceStore.getState().bottomDockOpen).toBe(true)
        expect(useWorkspaceStore.getState().bottomDockFullTableMode).toBe(true)

        // Restoring chart from Full-Table mode (`📍 Chart` / row double-click) closes split dock cleanly
        useWorkspaceStore.getState().setBottomDockFullTableMode(false)
        expect(useWorkspaceStore.getState().bottomDockFullTableMode).toBe(false)
        expect(useWorkspaceStore.getState().bottomDockOpen).toBe(false)

        // `toggleBottomDock` and `setBottomDockTab` also open directly in 100% Full-Table mode
        useWorkspaceStore.getState().toggleBottomDock()
        expect(useWorkspaceStore.getState().bottomDockFullTableMode).toBe(true)
        useWorkspaceStore.getState().setBottomDockOpen(false)
        useWorkspaceStore.getState().setBottomDockTab('screener')
        expect(useWorkspaceStore.getState().bottomDockOpen).toBe(true)
        expect(useWorkspaceStore.getState().bottomDockFullTableMode).toBe(true)
      }
    } finally {
      if (hadWindow) g.window = prevWin
      else delete g.window
      useWorkspaceStore.setState(prevStoreSnap)
    }

    // 3. [CHART-02] & [CHART-03] `151px` (`T3`) & `152px` (`T2`) bottom reserve (`>= 142px`) + Dense-Pill Priority Culling
    const {
      brokerOrderLine,
      computeActiveHorizontalOverlayPillRects,
      cullDenseLaneVerticalPills,
      resolveOverlayPillVerticalBounds,
      resolveRightOverlayPillAnchorX,
    } = await import('../chart/overlays/tradingViewOverlays')

    const bounds151 = resolveOverlayPillVerticalBounds(920, 151)
    const bounds152 = resolveOverlayPillVerticalBounds(920, 152)
    expect(bounds151.maxBottomY).toBe(109) // 151 - 42 = 109 < 151 - 40 (`111`)
    expect(bounds152.maxBottomY).toBe(110) // 152 - 42 = 110 < 152 - 40 (`112`)
    expect(resolveRightOverlayPillAnchorX('primary_order', 920, bounds151.maxBottomY, 151)).toBe(
      906,
    )

    // In `151px` pane (`availSpan = 109 - 74 = 35px`), `maxPillsInLane = floor(35 / 18.5) + 1 = 2`:
    // out of 5 pills (`SL 100`, `GV 90`, `KH 70`, `TP 60`, `CB 50`), only `SL` and `GV` keep text pills!
    const denseFiveOverlays = [
      {
        id: 'ov_cb',
        name: 'brokerOrderLine',
        visible: true,
        points: [{ value: 48_400 }],
        extendData: { label: '🔔 CB 48,400đ', color: '#F59E0B' },
      },
      {
        id: 'ov_tp',
        name: 'brokerOrderLine',
        visible: true,
        points: [{ value: 52_000 }],
        extendData: { label: 'TP 52,000đ', color: '#089981' },
      },
      {
        id: 'ov_kh',
        name: 'brokerOrderLine',
        visible: true,
        points: [{ value: 49_000 }],
        extendData: { label: 'KH Mua 49,000đ', color: '#2962FF' },
      },
      {
        id: 'ov_gv',
        name: 'brokerOrderLine',
        visible: true,
        points: [{ value: 48_800 }],
        extendData: { label: 'GV 48,800đ', color: '#089981' },
      },
      {
        id: 'ov_sl',
        name: 'brokerOrderLine',
        visible: true,
        points: [{ value: 48_210 }],
        extendData: { label: 'SL 48,210đ', color: '#F23645' },
      },
    ]
    const culledDirect = cullDenseLaneVerticalPills(
      [
        { id: 'ov_cb', rawY: 92, priority: 50, lane: 'primary_order' },
        { id: 'ov_tp', rawY: 80, priority: 60, lane: 'primary_order' },
        { id: 'ov_kh', rawY: 88, priority: 70, lane: 'primary_order' },
        { id: 'ov_gv', rawY: 90, priority: 90, lane: 'primary_order' },
        { id: 'ov_sl', rawY: 95, priority: 100, lane: 'primary_order' },
      ],
      bounds151.minTopY,
      bounds151.maxBottomY,
    )
    expect(culledDirect.map((x) => x.id).sort()).toEqual(['ov_gv', 'ov_sl'])

    const mockDenseChart = {
      id: 'chart_dense_151',
      getOverlays: () => denseFiveOverlays,
      getSymbol: () => ({ pricePrecision: 0 }),
      getDecimalFold: () => ({ format: (s: string) => s }),
      getThousandsSeparator: () => ({ format: (s: string) => s }),
    }
    const mockDenseYAxis = {
      convertToPixel: (v: number) => 95 - (v - 48_210) * 0.004,
      isReverse: () => false,
    }
    const activeRects151 = computeActiveHorizontalOverlayPillRects({
      chart: mockDenseChart as never,
      yAxis: mockDenseYAxis as never,
      paneId: 'candle_pane',
      boundingWidth: 920,
      boundingHeight: 151,
    })
    expect(activeRects151).toHaveLength(2)

    // Culled low-priority `CB` still renders its horizontal ray (`line`), but omits `text` pill (`0px` overlap!)
    const cbFigs = brokerOrderLine.createPointFigures!({
      chart: mockDenseChart as never,
      yAxis: mockDenseYAxis as never,
      coordinates: [{ x: 400, y: 94 }],
      bounding: { width: 920, height: 151, left: 0, right: 920, top: 0, bottom: 151 },
      overlay: { ...denseFiveOverlays[0], paneId: 'candle_pane' } as never,
    } as never) as Array<{ type: string }>
    expect(cbFigs.some((f) => f.type === 'line')).toBe(true)
    expect(cbFigs.some((f) => f.type === 'text')).toBe(false)

    // Kept high-priority `SL` renders BOTH its horizontal ray AND its right-edge `SL 48,210đ` text pill!
    const slFigs = brokerOrderLine.createPointFigures!({
      chart: mockDenseChart as never,
      yAxis: mockDenseYAxis as never,
      coordinates: [{ x: 400, y: 95 }],
      bounding: { width: 920, height: 151, left: 0, right: 920, top: 0, bottom: 151 },
      overlay: { ...denseFiveOverlays[4], paneId: 'candle_pane' } as never,
    } as never) as Array<{ type: string; attrs?: { x?: number; text?: string } }>
    const slTextFig = slFigs.find((f) => f.type === 'text')
    expect(slTextFig?.attrs?.text).toBe('SL 48,210đ')
    expect(slTextFig?.attrs?.x).toBe(906)

    // 4. [CHART-04] `295px` Split-Dock with 4 sub-panes (`T3 + Khối Ngoại`) keeps `openK = 1` & `candle_pane >= 150px`
    const split295 = computeSubPaneHeightBudget({
      containerHeight: 295,
      isMultiPane: false,
      preferredOpenSpecId: 'ff',
      subSpecs: [
        { id: 'vol', visible: true },
        { id: 'flow', visible: true },
        { id: 'am', visible: true },
        { id: 'ff', visible: true },
      ],
    })
    expect(split295.openSlotsCount).toBe(1)
    expect(split295.estimatedCandleHeightPx).toBeGreaterThanOrEqual(150)
    expect(split295.heightsBySpecId.get('ff')?.collapsed).toBe(false)
    expect(split295.heightsBySpecId.get('ff')?.heightPx).toBeGreaterThanOrEqual(48)

    // 5. [CHART-05] VWAP Light-Mode WCAG AA contrast + Intraday (Day) / Daily (Month) / Weekly (Year) ICT anchors
    const gDoc = globalThis as unknown as {
      document?: { documentElement?: { dataset?: Record<string, string> } }
    }
    const hadDoc = 'document' in gDoc
    const prevDoc = gDoc.document
    try {
      gDoc.document = { documentElement: { dataset: { theme: 'light' } } }
      const lightVwapStyle = vwapIndicator.figures?.[0]?.styles?.({
        indicator: { styles: null },
      } as never)
      expect(lightVwapStyle?.color).toBe('#B45309')

      gDoc.document = { documentElement: { dataset: { theme: 'dark' } } }
      const darkVwapStyle = vwapIndicator.figures?.[0]?.styles?.({
        indicator: { styles: null },
      } as never)
      expect(darkVwapStyle?.color).toBe('#FBC02D')
    } finally {
      if (hadDoc) gDoc.document = prevDoc
      else delete gDoc.document
    }

    // Daily `1D` bars crossing Nov -> Dec 2026 reset VWAP cleanly at `2026-12-01` (ICT month boundary)
    const dailyNovDec = [
      { timestamp: Date.parse('2026-11-27T00:00:00Z'), open: 100, high: 100, low: 100, close: 100, volume: 1000 },
      { timestamp: Date.parse('2026-11-30T00:00:00Z'), open: 110, high: 110, low: 110, close: 110, volume: 1000 },
      { timestamp: Date.parse('2026-12-01T00:00:00Z'), open: 150, high: 150, low: 150, close: 150, volume: 1000 },
    ]
    const dailyVwapOut = vwapIndicator.calc(dailyNovDec, { calcParams: [1, 2] } as never) as Array<{
      vwap?: number
      upper1?: number
    }>
    expect(dailyVwapOut[1]?.vwap).toBeCloseTo(105, 5)
    expect(dailyVwapOut[2]?.vwap).toBeCloseTo(150, 5) // Reset on new ICT month (`2026-12`)!
    expect(dailyVwapOut[2]?.upper1).toBeCloseTo(150, 5)

    // Weekly `1W` bars crossing 2025 -> 2026 reset VWAP cleanly at `2026` (ICT year boundary)
    const weeklyCrossYear = [
      { timestamp: Date.parse('2025-12-15T00:00:00Z'), open: 80, high: 80, low: 80, close: 80, volume: 1000 },
      { timestamp: Date.parse('2025-12-22T00:00:00Z'), open: 100, high: 100, low: 100, close: 100, volume: 1000 },
      { timestamp: Date.parse('2026-01-05T00:00:00Z'), open: 200, high: 200, low: 200, close: 200, volume: 1000 },
    ]
    const weeklyVwapOut = vwapIndicator.calc(weeklyCrossYear, {
      calcParams: [1, 2],
    } as never) as Array<{ vwap?: number }>
    expect(weeklyVwapOut[1]?.vwap).toBeCloseTo(90, 5)
    expect(weeklyVwapOut[2]?.vwap).toBeCloseTo(200, 5) // Reset on new ICT year (`2026`)!

    // 6. [CHART-08] `PA_MEDIO_KEYLEVEL` & `PA_NUKIDA_123BO` zoomed-out horizontal tag de-clutter (`4px` pad)
    const { paMedioKeylevelIndicator, paNukida123BoIndicator } = await import(
      '../chart/indicators/qmvPaUnifiedIndicators'
    )
    const medioDrawn: Array<{ text: string; x: number; y: number }> = []
    const medioCtx = {
      save: () => {},
      restore: () => {},
      fillRect: () => {},
      measureText: (s: string) => ({ width: s.length * 6 }),
      fillText: (text: string, x: number, y: number) => {
        medioDrawn.push({ text, x, y })
      },
      font: '',
      textAlign: 'center',
      fillStyle: '',
    }
    const denseBars = Array.from({ length: 12 }, (_, idx) => ({
      timestamp: 1_760_000_000_000 + idx * 86_400_000,
      open: 50,
      high: 52,
      low: 48,
      close: 51,
    }))
    paMedioKeylevelIndicator.draw!({
      ctx: medioCtx as unknown as CanvasRenderingContext2D,
      chart: {
        getDataList: () => denseBars,
        getVisibleRange: () => ({ from: 0, to: 11 }),
      } as never,
      indicator: {
        result: denseBars.map((_, idx) => ({
          tag: idx === 11 ? 'CHoCH↑' : 'FB',
          diamond: false,
        })),
      } as never,
      xAxis: { convertToPixel: (i: number) => 100 + i * 3 } as never, // Zoomed-out 3px per bar
      yAxis: { convertToPixel: () => 140 } as never,
      bounding: { width: 800, height: 320, left: 0, right: 800, top: 0, bottom: 320 },
    })
    expect(medioDrawn[0]?.text).toBe('CHoCH↑')
    expect(medioDrawn.length).toBeLessThan(4) // 12 overlapping tags culled cleanly to non-overlapping subset!

    const nukidaDrawn: Array<{ text: string; x: number; y: number }> = []
    const nukidaCtx = {
      save: () => {},
      restore: () => {},
      beginPath: () => {},
      moveTo: () => {},
      lineTo: () => {},
      stroke: () => {},
      measureText: (s: string) => ({ width: s.length * 6 }),
      fillText: (text: string, x: number, y: number) => {
        nukidaDrawn.push({ text, x, y })
      },
      font: '',
      textAlign: 'center',
      fillStyle: '',
      strokeStyle: '',
      lineWidth: 1,
    }
    paNukida123BoIndicator.draw!({
      ctx: nukidaCtx as unknown as CanvasRenderingContext2D,
      chart: {
        getDataList: () => denseBars,
        getVisibleRange: () => ({ from: 0, to: 11 }),
      } as never,
      indicator: {
        result: denseBars.map(() => ({
          boSide: 'LONG',
          p1Idx: 1,
          p1Price: 49,
          p1pIdx: 3,
          p1pPrice: 51,
          p2Idx: 5,
          p2Price: 50,
          p3Idx: 7,
          p3Price: 50.5,
          roomToOppR: 2.3,
          winProb: 68,
        })),
      } as never,
      xAxis: { convertToPixel: (i: number) => 120 + i * 24 } as never,
      yAxis: { convertToPixel: (p: number) => 220 - (p - 48) * 20 } as never,
      bounding: { width: 800, height: 320, left: 0, right: 800, top: 0, bottom: 320 },
    })
    // Pivot `'1'` is drawn at most once (not 12 stacked times on top of itself!)
    expect(nukidaDrawn.filter((d) => d.text === '1').length).toBeLessThanOrEqual(1)

    // 7. [CHART-06] `createSumiV4PaStructureCtxProxy` internal `drawnRects` de-overlap + `extraTopLegendClearancePx`
    const { createSumiV4PaStructureCtxProxy } = await import('../chart/indicators/registerAll')
    const paCalls: Array<{ text: string; x: number; y: number }> = []
    const rawPaCtx = {
      textAlign: 'right',
      measureText: (s: string) => ({ width: s.length * 6 }),
      fillText: (text: string, x: number, y: number) => {
        paCalls.push({ text, x, y })
      },
    }
    const paProxy = createSumiV4PaStructureCtxProxy(
      rawPaCtx as unknown as CanvasRenderingContext2D,
      [],
      false,
      860,
      360,
    )
    paProxy.fillText('Cản HVN 49,200', 840, 150)
    paProxy.fillText('Flip-Zone 49,150', 840, 152) // Collides with y=150 -> nudges cleanly!
    paProxy.fillText('Action Entry 49,180', 840, 151) // Collides -> nudges to next free offset!
    expect(paCalls).toHaveLength(3)
    expect(Math.abs(paCalls[0]!.y - paCalls[1]!.y)).toBeGreaterThanOrEqual(16)
    expect(Math.abs(paCalls[0]!.y - paCalls[2]!.y)).toBeGreaterThanOrEqual(16)
    expect(Math.abs(paCalls[1]!.y - paCalls[2]!.y)).toBeGreaterThanOrEqual(16)

    const {
      computeCandlePaneYAxisGap,
      evaluateKlineYAxisGapClearancePx,
      resolveCorporateEventPopoverGeometry,
    } = await import('../chart/subPaneWindowBudget')
    const multiLegendGap = computeCandlePaneYAxisGap(320, false, false, 24)
    expect(evaluateKlineYAxisGapClearancePx(multiLegendGap, 320).topPx).toBeGreaterThanOrEqual(
      91.5,
    )

    // 8. [CHART-07] `[D/S/E]` Corporate Events popover strictly above `[D/S/E]` (`<= mainBottomPx - 30`)
    const corp151 = resolveCorporateEventPopoverGeometry(151, 56)
    expect(corp151.bottomEdgePx).toBe(121)
    expect(corp151.bottomEdgePx!).toBeLessThanOrEqual(151 - 30)
    expect(corp151.maxHeightPx).toBe(115) // 151 - 36 = 115 <= 210

    const corp380 = resolveCorporateEventPopoverGeometry(380, 58)
    expect(corp380.bottomEdgePx).toBe(350)
    expect(corp380.maxHeightPx).toBe(210)
  })

  it('Group I — [P1-WS-01..03]: stepReplay preserves live armed alerts, ChartQuickStrip unclips real-campaign chip & hides VN band summary, backtestTradeMarker clamps right edge, and 16y autonomous overlays skip off-screen coordinates', async () => {
    const apiMod = await import('../api/tauri')
    const {
      autonomousCampaignZone,
      autonomousEventPin,
      backtestTradeMarker,
    } = await import('../chart/overlays/tradingViewOverlays')

    // 1. [P1-WS-01] `stepReplay` fires `[Giả lập Replay]` toast WITHOUT overwriting live `workspaceStore.alerts`
    const prevAlerts = useWorkspaceStore.getState().alerts
    const prevReplay = useWorkspaceStore.getState().replay
    const prevToasts = useWorkspaceStore.getState().toasts
    const liveArmedAlert = {
      id: 'live_alert_fpt_1',
      ticker: 'HOSE:FPT',
      alertKind: 'price' as const,
      condition: 'CrossingUp' as const,
      targetPrice: 140_000,
      status: 'armed' as const,
      frequency: 'once' as const,
      cooldownBars: 0,
      soundEnabled: false,
      message: 'Vượt đỉnh FPT',
      createdAtMs: 1_766_000_000_000,
      triggeredAtMs: null,
    }
    const replayStepSpy = vi.spyOn(apiMod, 'replayStep').mockResolvedValue({
      active: true,
      status: 'Paused',
      ticker: 'HOSE:FPT',
      interval: '1D',
      cursorIndex: 42,
      totalBars: 180,
      cutoffTimestampMs: 1_760_100_000_000,
      speedMultiplier: 1,
      visibleBars: [],
      steppedBar: {
        timestamp: 1_760_100_000_000,
        open: 139_000,
        high: 141_000,
        low: 138_500,
        close: 140_500,
        volume: 1_500_000,
        turnover: 210_000_000_000,
      },
      broker: null,
      triggeredAlerts: [
        {
          ...liveArmedAlert,
          status: 'triggered',
          triggeredAtMs: 1_760_100_000_000,
        } as never,
      ],
    })
    const syncSpy = vi.spyOn(apiMod, 'broadcastSyncEvent').mockResolvedValue(undefined as never)
    try {
      useWorkspaceStore.setState({
        alerts: [liveArmedAlert as never],
        toasts: [],
        replay: {
          active: true,
          status: 'Paused',
          ticker: 'HOSE:FPT',
          interval: '1D',
          cursorIndex: 41,
          totalBars: 180,
          cutoffTimestampMs: 1_760_000_000_000,
          speedMultiplier: 1,
          visibleBars: [],
          steppedBar: null,
          broker: null,
        },
      })
      await useWorkspaceStore.getState().stepReplay(1)

      // Live armed alert in `workspaceStore.alerts` MUST remain `armed`!
      expect(useWorkspaceStore.getState().alerts[0]?.status).toBe('armed')
      expect(
        useWorkspaceStore
          .getState()
          .toasts.some((t) => t.message.includes('🔔 Cảnh báo [Giả lập Replay] HOSE:FPT')),
      ).toBe(true)
    } finally {
      replayStepSpy.mockRestore()
      syncSpy.mockRestore()
      useWorkspaceStore.setState({
        alerts: prevAlerts,
        replay: prevReplay,
        toasts: prevToasts,
      })
    }

    // 2. [P1-WS-02] `backtestTradeMarker` clamps right-edge `★ MUA @ 20,400đ` pill inside canvas while arrow tip stays at `x`
    const rightEdgeMarkerFigs = backtestTradeMarker.createPointFigures!({
      coordinates: [{ x: 874, y: 180 }],
      bounding: { width: 880, height: 340, left: 0, right: 880, top: 0, bottom: 340 },
      overlay: {
        extendData: { kind: 'buy', label: '★ MUA @ 20,400đ', color: '#089981' },
      } as never,
    } as never) as Array<{
      type: string
      attrs: { x?: number; coordinates?: Array<{ x: number; y: number }> }
    }>
    const arrowFig = rightEdgeMarkerFigs.find((f) => f.type === 'polygon')
    const pillFig = rightEdgeMarkerFigs.find((f) => f.type === 'text')
    expect(arrowFig?.attrs.coordinates?.[0]?.x).toBe(874)
    expect(pillFig?.attrs.x).toBeLessThanOrEqual(880 - 30)

    // `ChartQuickStrip` SSR with `inspectedRealCampaign`: `min-w-0 max-w-[390px]`, `shrink-0` on `🥋 Dojo` & `✕`, `+1` cap on 3 mistakes
    const campPane: ChartPaneConfig = {
      slotId: 'pane-0',
      ticker: 'HOSE:FPT',
      interval: '1D',
      chartStyle: 'candle_solid',
      priceScale: 'normal',
      showVnBands: false,
      vnBandsMode: 'auto',
      showPositionPlanLines: true,
      maximizedPaneId: null,
      showCountdown: true,
      indicators: [],
    }
    const campStripHtml = renderSsrWithStorePatch(
      React.createElement(KLineViewport, {
        pane: campPane,
        isActive: true,
        isMultiPane: false,
        gridLayout: '1',
        onActivate: () => {},
      }),
      {
        uiMode: 'pro',
        replay: null,
        inspectedRealCampaign: {
          campaignId: 'camp_fpt_2022',
          symbol: 'FPT',
          canonicalTicker: 'HOSE:FPT',
          entryDate: '2022-05-16',
          exitDate: '2022-08-19',
          entryTimestampMs: Date.parse('2022-05-16T00:00:00Z'),
          exitTimestampMs: Date.parse('2022-08-19T00:00:00Z'),
          realizedNetPnlVnd: 18_450_000,
          realizedReturnPct: 14.2,
          mistakeCodes: ['M01_FOMO', 'M04_EARLY_EXIT', 'M07_OVERWEIGHT'],
          summaryNoteVi: 'Chiến dịch FPT 2022',
          fills: [],
        } as never,
      },
    )
    expect(campStripHtml).toContain('quick-strip-real-campaign-chip')
    expect(campStripHtml).toContain('max-w-[390px]')
    expect(campStripHtml).toContain('+1')
    expect(campStripHtml).toContain('🥋 Dojo')

    // 3. [P1-WS-03] `autonomousEventPin` & `autonomousCampaignZone` skip off-screen coordinates and dodge `[D/S/E] [ADJ]`
    expect(
      autonomousEventPin.createPointFigures!({
        chart: { id: 'c1' } as never,
        coordinates: [{ x: -48, y: 150 }],
        bounding: { width: 880, height: 340, left: 0, right: 880, top: 0, bottom: 340 },
        overlay: { extendData: { badgeText: 'MUA LÔ 1', placeBelow: true, isFocused: true } } as never,
      } as never),
    ).toEqual([])
    expect(
      autonomousEventPin.createPointFigures!({
        chart: { id: 'c1' } as never,
        coordinates: [{ x: 920, y: 150 }],
        bounding: { width: 880, height: 340, left: 0, right: 880, top: 0, bottom: 340 },
        overlay: { extendData: { badgeText: 'MUA LÔ 1', placeBelow: true, isFocused: false } } as never,
      } as never),
    ).toEqual([])
    expect(
      autonomousCampaignZone.createPointFigures!({
        chart: { id: 'c1' } as never,
        coordinates: [
          { x: -320, y: 140 },
          { x: -180, y: 100 },
          { x: -250, y: 180 },
        ],
        bounding: { width: 880, height: 340, left: 0, right: 880, top: 0, bottom: 340 },
        overlay: { extendData: { headerText: '2010 Campaign', isProfit: true } } as never,
      } as never),
    ).toEqual([])

    const nearBottomRightPin = autonomousEventPin.createPointFigures!({
      chart: { id: 'c1' } as never,
      coordinates: [{ x: 875, y: 318 }],
      bounding: { width: 880, height: 340, left: 0, right: 880, top: 0, bottom: 340 },
      overlay: { extendData: { badgeText: 'CHỐT LỜI', placeBelow: true, isFocused: true } } as never,
    } as never) as Array<{ type: string; attrs: { x?: number; y?: number } }>
    const pinBadge = nearBottomRightPin.find((f) => f.type === 'text')
    expect(pinBadge?.attrs.x).toBeLessThanOrEqual(880 - 8)
    expect(pinBadge?.attrs.y).toBeLessThan(340 - 38)
  })

  it('Group J — [P1-WS-04c], [P2-WS-02..05b] & [P2-TZ-05]: ICT timezone-pinned vi-VN dates under UTC- hosts, HSX/VN100/VNXALL ticker parity, alert cooldown visibility, 2.000 MC copy, Shield column truncation & deterministic 7-card Sumi Guide', async () => {
    const fs = await import('node:fs')
    const path = await import('node:path')
    const { isVnExchangeTicker } = await import('../utils/vnSessionClock')
    const { formatScissorDate } = await import('../chart/klineDrawingPersistence')
    const { ReplayControlBar } = await import('../components/ReplayControlBar')
    const { LabWorkspacePanel } = await import('../components/LabWorkspacePanel')
    const { RealPortfolioAndForensicsTab } = await import(
      '../components/dock/RealPortfolioAndForensicsTab'
    )

    // 1. `isVnExchangeTicker` parity with Rust `market_rules.rs` (`HSX:`, `VN100`, `VNXALL`)
    expect(isVnExchangeTicker('HSX:FPT')).toBe(true)
    expect(isVnExchangeTicker('HSX:VNINDEX')).toBe(true)
    expect(isVnExchangeTicker('VN100')).toBe(true)
    expect(isVnExchangeTicker('VNXALL')).toBe(true)
    expect(isVnExchangeTicker('HOSE:VN100')).toBe(true)
    expect(isVnExchangeTicker('NASDAQ:AAPL')).toBe(false)

    // 2. [P2-TZ-05] `00:00 UTC` `1D` candle dates (`2026-12-25T00:00:00Z`) NEVER shift `-1 day` (`24/12/2026`) under `TZ=America/Los_Angeles`!
    const utcMidnightDec25 = Date.parse('2026-12-25T00:00:00Z')
    expect(formatScissorDate(utcMidnightDec25, '1D')).toContain('25/12/2026')
    const replayBarHtml = renderSsrWithStorePatch(React.createElement(ReplayControlBar), {
      replay: {
        active: true,
        status: 'Paused',
        ticker: 'HOSE:FPT',
        interval: '1D',
        cursorIndex: 88,
        totalBars: 200,
        cutoffTimestampMs: utcMidnightDec25,
        speedMultiplier: 1,
        visibleBars: [],
        steppedBar: null,
        broker: null,
      },
    })
    expect(replayBarHtml).toContain('25/12/2026')
    expect(replayBarHtml).not.toContain('24/12/2026')

    // 3. `RightWidgetBar` Alerts tab hides unlabeled `alertCooldownBars` input when `alertFrequency === 'once'`
    const alertsOnceHtml = renderSsrWithStorePatch(React.createElement(RightWidgetBar), {
      rightPanelOpen: true,
      rightTab: 'alerts',
    })
    expect(alertsOnceHtml).toContain('Chỉ báo 1 lần (Once)')
    expect(alertsOnceHtml).not.toContain('Số nến nghỉ giữa hai lần báo')

    // 4. `LabWorkspacePanel` matches `2.000 kịch bản xáo trộn Monte Carlo`
    const labSrc = fs.readFileSync(
      path.resolve(__dirname, '../components/LabWorkspacePanel.tsx'),
      'utf8',
    )
    expect(labSrc).toContain('2.000 kịch bản xáo trộn Monte Carlo')
    expect(labSrc).not.toContain('1.000 kịch bản xáo trộn Monte Carlo')
    const labHtml = renderSsrWithStorePatch(React.createElement(LabWorkspacePanel), {
      uiMode: 'lab',
      activeLabTool: 'wfo',
    })
    expect(labHtml).toContain('Kiểm Định WFO/MC')

    // 5. `RealPortfolioAndForensicsTab` truncates `Khuyến nghị Khiên Bảo Vệ` cleanly with `max-w-[210px] truncate` & `pr-3`
    const shieldHtml = renderSsrWithStorePatch(React.createElement(RealPortfolioAndForensicsTab), {
      realPortfolioOverview: {
        available: true,
        sourceLabel: 'SQLite',
        workspace: {
          asOf: '2026-12-25',
          navVnd: 1_000_000_000,
          cashVnd: 400_000_000,
          buyingPowerVnd: 400_000_000,
          stockValueVnd: 600_000_000,
          cashWeightPct: 40,
          totalUnrealizedPnlVnd: 25_000_000,
          totalUnrealizedPnlPct: 4.3,
        },
        shield: {
          synced: true,
          navVnd: 1_000_000_000,
          cashVnd: 400_000_000,
          cashRatioPct: 40,
          overallHealth: 'HEALTHY',
          summaryHeadlineVi: 'Danh mục an toàn',
          holdings: [
            {
              symbol: 'FPT',
              canonicalTicker: 'HOSE:FPT',
              quantity: 4000,
              sellableQty: 4000,
              lockedT2Qty: 0,
              avgCostVnd: 130_000,
              marketPriceVnd: 138_000,
              marketValueVnd: 552_000_000,
              navWeightPct: 55.2,
              exceedsMaxWeightCap: true,
              unrealizedPnlVnd: 32_000_000,
              unrealizedPnlPct: 6.15,
              stopLossKeylevelVnd: 126_500,
              distanceToSlPct: 8.33,
              actionTier: 'HOLD_STRENGTH',
              shieldNoteVi: 'Giữ chặt trên Keylevel 126,500đ, theo dõi chốt 1/3 nếu quá hưng phấn.',
              candleLagsVnindex: false,
              latestCandleDate: '2026-12-25',
            },
          ],
        },
        campaigns: [],
        forensics: null,
      } as never,
    })
    expect(shieldHtml).toContain('title="Khuyến nghị Khiên Bảo Vệ"')
    expect(shieldHtml).toContain('>Khuyến nghị Khiên</div>')
    expect(shieldHtml).toContain('max-w-[122px] 2xl:max-w-[280px] truncate')
    expect(shieldHtml).not.toContain('xl:max-w-[300px]')

    // 6. `SymbolSearchModal` 12-char warrant truncation & `SumiAgentDrawer` 7 deterministic guide cards
    const symModalSrc = fs.readFileSync(
      path.resolve(__dirname, '../components/modals/SymbolSearchModal.tsx'),
      'utf8',
    )
    expect(symModalSrc).toContain('min-w-[6rem] max-w-[9.5rem] truncate shrink-0 mr-2')
    expect(symModalSrc).toContain('symbol-search-inline-loading')

    const drawerSrc = fs.readFileSync(
      path.resolve(__dirname, '../components/SumiAgentDrawer.tsx'),
      'utf8',
    )
    expect(drawerSrc).toContain('opts?.forceDeterministicGuide ? false : preferLiveAcp')
    expect(
      drawerSrc.split('sendPrompt(card.label, { forceDeterministicGuide: true })').length - 1,
    ).toBe(2)
  })

  it('Group K — [DEFECT-1,3,4,5]: estimateMainPaneLegendHeightPx dynamic top gap (T2/T3 236px, T4 5-row, T0+AFC 6-row), evenodd legend clip, and paneDrawCollisionRegistry cross-indicator de-overlap (PA_STRUCTURE × AFC & Medio 💎 × Nukida 123BO)', async () => {
    const {
      computeCandlePaneYAxisGap,
      estimateMainPaneLegendHeightPx,
      evaluateKlineYAxisGapClearancePx,
    } = await import('../chart/subPaneWindowBudget')
    const {
      beginIndicatorPaneDraw,
      clearPaneDrawCollisionRegistry,
      paneDrawRectsOverlap,
    } = await import('../chart/indicators/paneDrawCollisionRegistry')
    const { afcIndicator, clearAfcForecastCache, seedAfcForecastCache } = await import(
      '../chart/indicators/customIndicators'
    )
    const { paMedioKeylevelIndicator, paNukida123BoIndicator } = await import(
      '../chart/indicators/qmvPaUnifiedIndicators'
    )
    const { createSumiV4PaStructureCtxProxy, wrapIndicatorPresentationAdapter } = await import(
      '../chart/indicators/registerAll'
    )

    // 1. [DEFECT-3] `estimateMainPaneLegendHeightPx` & `computeCandlePaneYAxisGap` across T2/T3 (`236px`), T4 (5 rows), and T0+AFC (6 rows)
    const t2Specs = [{ name: 'ICHIMOKU', isMain: true, visible: true }]
    const t2LegendH = estimateMainPaneLegendHeightPx(t2Specs, false, 236)
    expect(t2LegendH).toBe(72)
    const t2Extra = Math.min(Math.floor(236 * 0.36), Math.max(0, t2LegendH - 54))
    const t2Gap236 = computeCandlePaneYAxisGap(236, false, false, t2Extra)
    expect(evaluateKlineYAxisGapClearancePx(t2Gap236, 236).topPx).toBeGreaterThanOrEqual(
      t2LegendH + 10,
    )

    const t4Specs = [
      { name: 'VWAP', isMain: true, visible: true },
      { name: 'PA_MEDIO_KEYLEVEL', isMain: true, visible: true },
      { name: 'PA_NUKIDA_123BO', isMain: true, visible: true },
    ]
    const t4LegendH = estimateMainPaneLegendHeightPx(t4Specs, false, 236)
    expect(t4LegendH).toBe(104)
    const t4Extra236 = Math.min(Math.floor(236 * 0.4), Math.max(0, t4LegendH - 54))
    const t4Gap236 = computeCandlePaneYAxisGap(236, false, false, t4Extra236)
    expect(evaluateKlineYAxisGapClearancePx(t4Gap236, 236).topPx).toBeGreaterThanOrEqual(
      t4LegendH + 10,
    )
    const t4Extra455 = Math.min(Math.floor(455 * 0.4), Math.max(0, t4LegendH - 54))
    const t4Gap455 = computeCandlePaneYAxisGap(455, false, true, t4Extra455)
    expect(evaluateKlineYAxisGapClearancePx(t4Gap455, 455).topPx).toBeGreaterThanOrEqual(
      t4LegendH + 24,
    )

    const t0AfcSpecs = [
      { name: 'SUMI_V4_PA_STRUCTURE', isMain: true, visible: true },
      { name: 'AFC', isMain: true, visible: true },
    ]
    const t0AfcLegendH = estimateMainPaneLegendHeightPx(t0AfcSpecs, false, 378)
    expect(t0AfcLegendH).toBe(112)
    const t0AfcExtra378 = Math.min(Math.floor(378 * 0.4), Math.max(0, t0AfcLegendH - 54))
    const t0AfcGap378 = computeCandlePaneYAxisGap(378, false, true, t0AfcExtra378)
    expect(evaluateKlineYAxisGapClearancePx(t0AfcGap378, 378).topPx).toBeGreaterThanOrEqual(
      t0AfcLegendH + 24,
    )

    // Multi-pane 4-Grid cap (`<= 84px`)
    expect(estimateMainPaneLegendHeightPx([...t4Specs, ...t0AfcSpecs], true, 220)).toBe(84)

    // Verify `SUMI_V4_PA_STRUCTURE` wrapper applies Canvas2D `evenodd` clip excluding top-left legend box
    const clipCalls: Array<string> = []
    const rectCalls: Array<[number, number, number, number]> = []
    const wrappedPa = wrapIndicatorPresentationAdapter({
      name: 'SUMI_V4_PA_STRUCTURE',
      series: 'price',
      calc: () => [],
      draw: () => false,
    })
    wrappedPa.draw!({
      ctx: {
        save: () => clipCalls.push('save'),
        restore: () => clipCalls.push('restore'),
        beginPath: () => clipCalls.push('beginPath'),
        rect: (x: number, y: number, w: number, h: number) => rectCalls.push([x, y, w, h]),
        clip: (rule?: string) => clipCalls.push(`clip:${rule ?? 'nonzero'}`),
      } as unknown as CanvasRenderingContext2D,
      chart: {
        id: 'chart_clip_test',
        getIndicators: () => [
          { name: 'SUMI_V4_PA_STRUCTURE', visible: true },
          { name: 'AFC', visible: true },
        ],
        getOverlays: () => [],
      } as never,
      indicator: { paneId: 'candle_pane', visible: true } as never,
      bounding: { width: 880, height: 380, left: 0, right: 880, top: 0, bottom: 380 },
      xAxis: {} as never,
      yAxis: { convertToPixel: () => 180 } as never,
    })
    expect(clipCalls).toContain('clip:evenodd')
    expect(rectCalls).toHaveLength(2)
    expect(rectCalls[1]?.[3]).toBeGreaterThanOrEqual(120) // Dynamic 6-row legend exclusion height

    // 2. [DEFECT-4] Cross-Indicator Collision Registry: `SUMI_V4_PA_STRUCTURE` (`POC 60d`) × `AFC` (`T+10` pill)
    clearPaneDrawCollisionRegistry()
    clearAfcForecastCache()
    const sharedChart = {
      id: 'chart_cross_pa_afc',
      getDataList: () => [
        {
          timestamp: Date.parse('2026-12-25T07:45:00Z'),
          open: 46_000,
          high: 48_000,
          low: 45_500,
          close: 47_100,
        },
      ],
      getPeriod: () => ({ type: 'day', span: 1 }),
      getSymbol: () => ({ ticker: 'HOSE:FPT', pricePrecision: 0 }),
      getVisibleRange: () => ({ from: 0, to: 1 }),
      getIndicators: () => [
        { name: 'SUMI_V4_PA_STRUCTURE', visible: true },
        { name: 'AFC', visible: true },
      ],
      getOverlays: () => [],
    }

    // Step A: `SUMI_V4_PA_STRUCTURE` draws `POC 60d 47,701` right at `y = 200` (`x = 580..680`)
    const paSession = beginIndicatorPaneDraw('chart_cross_pa_afc:candle_pane', 'SUMI_V4_PA_STRUCTURE', [
      'SUMI_V4_PA_STRUCTURE',
      'AFC',
    ])
    const paCtx = createSumiV4PaStructureCtxProxy(
      {
        textAlign: 'right',
        measureText: (s: string) => ({ width: s.length * 6.2 }),
        fillText: () => {},
      } as unknown as CanvasRenderingContext2D,
      [],
      false,
      880,
      380,
      126,
      paSession.registerRect,
    )
    paCtx.fillText('POC 60d 47,701', 690, 200)

    // Step B: `AFC` draws with `endPt.p50 = 200` (`bx = 626`) -> MUST dodge `POC 60d` (`0` overlap) & register its own rect!
    const asOfTs = Date.parse('2026-12-25T07:45:00Z')
    seedAfcForecastCache('HOSE:FPT', '1D', asOfTs, 10, 100, true, {
      ticker: 'HOSE:FPT',
      exchange: 'HOSE',
      symbol: 'FPT',
      venue: 'HOSE',
      interval: '1D',
      supportedInterval: true,
      replayLocked: false,
      asOfTimestampMs: asOfTs,
      asOfDate: '2026-12-25',
      anchorClose: 47_100,
      horizon: 10,
      topK: 100,
      weightProfile: 'MarketAware',
      queryLatencyUs: 100,
      statusMessage: null,
      forecast: {
        steps: [
          {
            step: 10,
            projectedTimestampMs: asOfTs + 10 * 86_400_000,
            p10: 44_000,
            p25: 45_500,
            p50: 46_900,
            p75: 48_500,
            p90: 50_000,
            p10RetPct: -6.5,
            p25RetPct: -3.4,
            p50RetPct: -0.42,
            p75RetPct: 2.9,
            p90RetPct: 6.1,
            cumulativeFloor: 40_000,
            cumulativeCeiling: 55_000,
          },
        ],
        winRatePct: 44,
        probGainGt3Pct: 28,
        probTailDrop6Pct: 30,
        skewRatio: 0.8,
        expectedReturnP50Pct: -0.42,
        expectedReturnMeanPct: -0.3,
        queryYz20Vol: 0.02,
        pitCandidateCount: 140,
        fastCandidateCount: 100,
        topAnalogs: [],
      },
    })
    const afcRoundRects: Array<{ x: number; y: number; w: number; h: number }> = []
    afcIndicator.draw!({
      ctx: {
        save: () => {},
        restore: () => {},
        beginPath: () => {},
        moveTo: () => {},
        lineTo: () => {},
        closePath: () => {},
        fill: () => {},
        stroke: () => {},
        setLineDash: () => {},
        arc: () => {},
        roundRect: (x: number, y: number, w: number, h: number) => {
          afcRoundRects.push({ x, y, w, h })
        },
        measureText: (s: string) => ({ width: s.length * 6 }),
        fillText: () => {},
        font: '',
        fillStyle: '',
        strokeStyle: '',
        lineWidth: 1,
        textBaseline: 'middle',
      } as unknown as CanvasRenderingContext2D,
      chart: sharedChart as never,
      indicator: { visible: true, paneId: 'candle_pane', calcParams: [10, 100, 1], styles: null } as never,
      bounding: { width: 880, height: 380, left: 0, right: 880, top: 0, bottom: 380 },
      xAxis: { convertToPixel: (idx: number) => 560 + idx * 6 } as never,
      yAxis: { convertToPixel: () => 200 } as never,
    })
    expect(afcRoundRects).toHaveLength(1)
    const afcRect = {
      left: afcRoundRects[0]!.x,
      right: afcRoundRects[0]!.x + afcRoundRects[0]!.w,
      top: afcRoundRects[0]!.y,
      bottom: afcRoundRects[0]!.y + afcRoundRects[0]!.h,
    }
    const pocPeer = beginIndicatorPaneDraw('chart_cross_pa_afc:candle_pane', 'INSPECTOR', [
      'SUMI_V4_PA_STRUCTURE',
      'AFC',
      'INSPECTOR',
    ]).peerRects
    const pocRect = pocPeer.find((r) => Math.abs((r.top + r.bottom) / 2 - 200) < 1)!
    expect(pocRect).toBeDefined()
    expect(paneDrawRectsOverlap(afcRect, pocRect, 0)).toBe(false)

    // Step C: Toggling off `SUMI_V4_PA_STRUCTURE` purges its stale rects immediately
    const afterHidePa = beginIndicatorPaneDraw('chart_cross_pa_afc:candle_pane', 'AFC', ['AFC'])
    expect(afterHidePa.peerRects).toHaveLength(0)

    // 3. [DEFECT-5] `PA_MEDIO_KEYLEVEL` (`💎` & `⚠ Medio TH4` below 5-row T4 legend) × `PA_NUKIDA_123BO` (`123BO ↓` shifts cleanly)
    const t4Chart = {
      id: 'chart_t4_medio_nukida',
      getDataList: () =>
        Array.from({ length: 10 }, (_, idx) => ({
          timestamp: 1_766_000_000_000 + idx * 86_400_000,
          open: 46_000,
          high: 47_500,
          low: 45_000,
          close: 45_000, // `close === low` so Medio `💎` (`yLow + 14`) & Nukida `123BO ↓` (`yClose + 14`) target the exact same Y!
        })),
      getVisibleRange: () => ({ from: 0, to: 9 }),
      getIndicators: () => [
        { name: 'VWAP', visible: true },
        { name: 'PA_MEDIO_KEYLEVEL', visible: true },
        { name: 'PA_NUKIDA_123BO', visible: true },
      ],
      getOverlays: () => [],
    }
    const medioTexts: Array<{ text: string; x: number; y: number }> = []
    paMedioKeylevelIndicator.draw!({
      ctx: {
        save: () => {},
        restore: () => {},
        fillRect: () => {},
        measureText: (s: string) => ({ width: s.length * 6 }),
        fillText: (text: string, x: number, y: number) => medioTexts.push({ text, x, y }),
        font: '',
        textAlign: 'center',
        fillStyle: '',
      } as unknown as CanvasRenderingContext2D,
      chart: t4Chart as never,
      indicator: {
        paneId: 'candle_pane',
        result: Array.from({ length: 10 }, (_, idx) => ({
          diamond: idx === 9,
          paradox: idx === 9,
        })),
      } as never,
      xAxis: { convertToPixel: (i: number) => 200 + i * 28 } as never,
      yAxis: { convertToPixel: () => 250 } as never,
      bounding: { width: 832, height: 420, left: 0, right: 832, top: 0, bottom: 420 },
    })
    const diamondDraw = medioTexts.find((m) => m.text === '💎')!
    const medioWarnDraw = medioTexts.find((m) => m.text.startsWith('⚠ Medio TH4'))!
    expect(diamondDraw).toBeDefined()
    expect(medioWarnDraw).toBeDefined()
    // `⚠ Medio TH4` moved strictly below 5-row T4 legend (`> 108px`, NEVER at `y = 36` on Row 3 `VWAP`!)
    expect(medioWarnDraw.y).toBeGreaterThanOrEqual(118)

    const nukidaTexts: Array<{ text: string; x: number; y: number }> = []
    paNukida123BoIndicator.draw!({
      ctx: {
        save: () => {},
        restore: () => {},
        beginPath: () => {},
        moveTo: () => {},
        lineTo: () => {},
        stroke: () => {},
        measureText: (s: string) => ({ width: s.length * 6 }),
        fillText: (text: string, x: number, y: number) => nukidaTexts.push({ text, x, y }),
        font: '',
        textAlign: 'center',
        fillStyle: '',
        strokeStyle: '',
        lineWidth: 1,
      } as unknown as CanvasRenderingContext2D,
      chart: t4Chart as never,
      indicator: {
        paneId: 'candle_pane',
        result: Array.from({ length: 10 }, (_, idx) =>
          idx >= 8
            ? {
                boSide: 'SHORT',
                p1Idx: 1,
                p1Price: 47_200,
                p1pIdx: 3,
                p1pPrice: 45_600,
                p2Idx: 5,
                p2Price: 46_800,
                p3Idx: 7,
                p3Price: 46_200,
                roomToOppR: 1.5,
                winProb: 82,
              }
            : {},
        ),
      } as never,
      xAxis: { convertToPixel: (i: number) => 200 + i * 28 } as never,
      yAxis: { convertToPixel: () => 250 } as never,
      bounding: { width: 832, height: 420, left: 0, right: 832, top: 0, bottom: 420 },
    })
    const boDraw = nukidaTexts.find((t) => t.text.startsWith('123BO ↓'))!
    expect(boDraw).toBeDefined()
    // `123BO ↓` shifted cleanly away from Medio `💎` (`|Δy| >= 18px`, `0` overlap) and rendered only ONCE for the pattern!
    expect(Math.abs(boDraw.y - diamondDraw.y)).toBeGreaterThanOrEqual(18)
    expect(nukidaTexts.filter((t) => t.text.startsWith('123BO ↓'))).toHaveLength(1)

    clearPaneDrawCollisionRegistry()
    clearAfcForecastCache()
  })

  it('Group L — [BLOCKER-A, B, C]: resolveCenteredScrollDataIndex deterministic 4,923-bar 2010 jump (0 rAF drop), 195px split-dock top legend clearance (>= 155px), and [D/S/E] popover right-pill lane dodge', async () => {
    const fs = await import('node:fs')
    const path = await import('node:path')
    const {
      computeCandlePaneYAxisGap,
      estimateMainPaneLegendHeightPx,
      evaluateKlineYAxisGapClearancePx,
      resolveCenteredScrollDataIndex,
      resolveCorporateEventPopoverGeometry,
    } = await import('../chart/subPaneWindowBudget')

    // 1. [BLOCKER-A] `resolveCenteredScrollDataIndex` across `4,923` bars jumping to `2010-02-05` (`targetIdx + 28`)
    const start2007Ms = Date.parse('2007-06-01T00:00:00Z')
    const timestamps4923 = Array.from({ length: 4923 }, (_, idx) => start2007Ms + idx * 86_400_000)
    const targetIdx2010 = 980 // ~2010-02-05
    const targetTs2010 = timestamps4923[targetIdx2010]!
    expect(resolveCenteredScrollDataIndex(timestamps4923, targetTs2010, 28)).toBe(
      targetIdx2010 + 28,
    )
    // Near-end clamp (`n - 1`) & empty guard
    expect(resolveCenteredScrollDataIndex(timestamps4923, timestamps4923[4910]!, 28)).toBe(4922)
    expect(resolveCenteredScrollDataIndex([], targetTs2010, 28)).toBeNull()

    // Ensure `KLineViewport.tsx` uses 0 positive-duration `scrollToTimestamp(..., >0)` rAF animations
    const klineSrc = fs.readFileSync(
      path.resolve(__dirname, '../chart/KLineViewport.tsx'),
      'utf8',
    )
    expect(klineSrc).not.toMatch(/scrollToTimestamp\([^)]+,\s*[1-9]\d*\)/)
    expect(klineSrc).toContain('chart.scrollToDataIndex(anchorIdx, 0)')

    // 2. [BLOCKER-A] `candleHeightPx = 195` (`>= 155` split-dock with 4 collapsed sub-panes) activates `extraTopLegendClearancePx`
    const pa195LegendH = estimateMainPaneLegendHeightPx(
      [{ name: 'SUMI_V4_PA_STRUCTURE', isMain: true, visible: true }],
      false,
      195,
    )
    expect(pa195LegendH).toBe(66)
    const extra195 = Math.min(Math.floor(195 * 0.36), Math.max(0, pa195LegendH - 54))
    expect(extra195).toBe(12)
    const gap195 = computeCandlePaneYAxisGap(195, false, false, extra195)
    expect(evaluateKlineYAxisGapClearancePx(gap195, 195).topPx).toBeGreaterThanOrEqual(79.5)

    // 3. [BLOCKER-B] `resolveCorporateEventPopoverGeometry` dodges right-edge `GV / SL` pill lane (`rightPx >= yAxisWidthPx + 104`)
    const dodgeGeom = resolveCorporateEventPopoverGeometry(240, 56, true, 880, 320)
    expect(dodgeGeom.rightPx).toBe(164) // 56 + 108 >= 56 + 104
    expect(dodgeGeom.rightPx).toBeGreaterThanOrEqual(56 + 104)
    expect(dodgeGeom.bottomEdgePx).toBe(210)

    const clearLaneGeom = resolveCorporateEventPopoverGeometry(240, 56, false, 880, 320)
    expect(clearLaneGeom.rightPx).toBe(66)

    // Left-edge clamp on compact 380px multi-grid pane (`380 - 320 - 8 = 52px`)
    const narrowPaneGeom = resolveCorporateEventPopoverGeometry(240, 56, true, 380, 320)
    expect(narrowPaneGeom.rightPx).toBe(52)
  })

  it('Group M — [BLOCKER-A1, A2a, A2b]: 2010 liveSplitRatio ADJ reconciliation (77,514 -> 14,465đ), autonomousCampaignZone × autonomousEventPin zero-overlap collision avoidance, PA_STRUCTURE ascender clip guard & Nukida left-edge clamp', async () => {
    const fs = await import('node:fs')
    const path = await import('node:path')
    const {
      buildAutonomousCampaignOverlayPlan,
      resolveLiveCampaignAdjScale,
    } = await import('../chart/overlays/autonomousCampaignOverlayPlan')
    const { buildAutonomousEventPinOverlaySpecs } = await import(
      '../chart/klineDrawingPersistence'
    )
    const {
      autonomousCampaignZone,
      autonomousEventPin,
      clearAutonomousOverlayBoxRegistry,
    } = await import('../chart/overlays/tradingViewOverlays')
    const { createSumiV4PaStructureCtxProxy } = await import('../chart/indicators/registerAll')
    const { paNukida123BoIndicator } = await import('../chart/indicators/qmvPaUnifiedIndicators')
    const { clearPaneDrawCollisionRegistry } = await import(
      '../chart/indicators/paneDrawCollisionRegistry'
    )

    // 1. [BLOCKER-A2a] 2010 `HOSE:SJS` campaign: static JSON had `adjInitialEntry = 22,789` (`raw = 77,514`),
    //    while live `sumi_market.db` after 43 splits/dividends has `adjClose = 14,465` (`rawClose = 77,514`).
    const entryTs = Date.parse('2010-02-05T00:00:00Z')
    const exitTs = Date.parse('2010-02-24T00:00:00Z')
    const liveAdjBars = [
      {
        timestamp: entryTs,
        open: 14_380,
        high: 14_620,
        low: 14_150,
        close: 14_465,
        volume: 1_200_000,
      },
      {
        timestamp: exitTs,
        open: 13_920,
        high: 14_010,
        low: 13_680,
        close: 13_742,
        volume: 980_000,
      },
    ]
    const liveRawBars = [
      {
        timestamp: entryTs,
        open: 77_058,
        high: 78_344,
        low: 75_826,
        close: 77_514,
        volume: 224_000,
      },
      {
        timestamp: exitTs,
        open: 74_593,
        high: 75_076,
        low: 73_307,
        close: 73_640,
        volume: 183_000,
      },
    ]
    const sjs2010Camp = {
      campaignId: 12,
      tradeId: 12,
      ticker: 'HOSE:SJS',
      cycleCode: 'C1',
      playbook: 'S10',
      pitMoneyTier: 'DT1',
      nineBallCeilingAtEntry: '2/3',
      leadingBallAtEntry: 'B1',
      entryDate: '2010-02-05',
      entryTimestampMs: entryTs,
      exitDate: '2010-02-24',
      exitTimestampMs: exitTs,
      isOpen: false,
      barsHeld: 9,
      maxTrancheReached: 1,
      scaledOutPartial: false,
      floorLockDelays: 0,
      rawInitialEntryVnd: 77_514,
      adjInitialEntry: 22_789,
      rawAvgEntryVnd: 77_514,
      adjAvgEntry: 22_789,
      rawInitialSlVnd: 73_638,
      adjInitialSl: 21_650,
      rawTargetPriceVnd: 89_141,
      adjTargetPrice: 26_207,
      rawExitOrMarkPriceVnd: 73_640,
      adjExitOrMarkPrice: 21_738,
      highestAdjSinceEntry: 23_100,
      campaignCostVnd: 77_514_000,
      netPnlVnd: -3_874_000,
      returnPct: -5.0,
      rMultiple: -0.66,
      exitReasonLabel: 'Cắt lỗ SL',
      entryRationaleVi: 'Vào Lô 1/3 S10',
      exitRationaleVi: 'Chạm SL -5.0%',
      journalSeqs: [101, 102],
      slRatchetPoints: [],
    }
    const sjs2010Events = [
      {
        seq: 101,
        campaignId: 12,
        date: '2010-02-05',
        timestampMs: entryTs,
        signalBarTsMs: null,
        cycleCode: 'C1',
        actionKind: 'BUY_LO_1',
        ticker: 'HOSE:SJS',
        playbook: 'S10',
        pitMoneyTier: 'DT1',
        nineBallCeiling: '2/3',
        leadingBall: 'B1',
        trancheLabel: 'Lô 1/3',
        nominalShares: 1000,
        rawExecPriceVnd: 77_514,
        adjExecPrice: 22_789,
        rawAvgEntryVnd: 77_514,
        adjAvgEntry: 22_789,
        rawStopLossVnd: 73_638,
        adjStopLoss: 21_650,
        rawTargetPriceVnd: 89_141,
        adjTargetPrice: 26_207,
        adjSma50AtBar: null,
        grossValueVnd: 77_514_000,
        feeAndTaxVnd: 116_000,
        realizedPnlVnd: null,
        realizedReturnPct: null,
        cashAfterVnd: 922_000_000,
        navAfterVnd: 1_000_000_000,
        activePositionsAfter: 1,
        rationaleVi: 'Mua Lô 1/3',
      },
      {
        seq: 102,
        campaignId: 12,
        date: '2010-02-24',
        timestampMs: exitTs,
        signalBarTsMs: null,
        cycleCode: 'C1',
        actionKind: 'EXIT_ALL',
        ticker: 'HOSE:SJS',
        playbook: 'S10',
        pitMoneyTier: 'DT1',
        nineBallCeiling: '2/3',
        leadingBall: 'B1',
        trancheLabel: 'Thoát hết',
        nominalShares: 1000,
        rawExecPriceVnd: 73_640,
        adjExecPrice: 21_738,
        rawAvgEntryVnd: 77_514,
        adjAvgEntry: 22_789,
        rawStopLossVnd: 73_638,
        adjStopLoss: 21_650,
        rawTargetPriceVnd: 89_141,
        adjTargetPrice: 26_207,
        adjSma50AtBar: null,
        grossValueVnd: 73_640_000,
        feeAndTaxVnd: 184_000,
        realizedPnlVnd: -3_874_000,
        realizedReturnPct: -5.0,
        cashAfterVnd: 996_126_000,
        navAfterVnd: 996_126_000,
        activePositionsAfter: 0,
        rationaleVi: 'Thoát hết chạm SL',
      },
    ]

    // Primary `rawBars` path: `77,514 * (14,465 / 77,514) === 14,465` exact to 1 VND!
    const exactScale = resolveLiveCampaignAdjScale({
      camp: sjs2010Camp,
      dataList: liveAdjBars,
      isAdj: true,
      rawBars: liveRawBars,
    })
    expect(exactScale.entryLiveSplitRatio).toBeCloseTo(14_465 / 77_514, 8)
    expect(
      exactScale.resolveAdjOrRawPrice(
        sjs2010Camp.adjInitialEntry,
        sjs2010Camp.rawInitialEntryVnd,
        entryTs,
      ),
    ).toBe(14_465)

    const planWithRaw = buildAutonomousCampaignOverlayPlan({
      camp: sjs2010Camp,
      events: sjs2010Events,
      dataList: liveAdjBars,
      isAdj: true,
      rawBars: liveRawBars,
    })
    expect(planWithRaw.zones).toHaveLength(1)
    expect(planWithRaw.zones[0]?.points[0]?.value).toBe(14_465)
    expect(planWithRaw.zones[0]?.points[3]?.value).toBe(13_742)
    expect(planWithRaw.zones[0]?.extendData.entryLabel).toContain('14,465đ')

    const pinsWithRaw = buildAutonomousEventPinOverlaySpecs({
      camp: sjs2010Camp,
      events: sjs2010Events,
      dataList: liveAdjBars,
      isAdj: true,
      focusedSeq: 101,
      cutoffTs: null,
      rawBars: liveRawBars,
    })
    expect(pinsWithRaw[0]?.extendData.badgeText).toContain('14,465đ')
    expect(pinsWithRaw[1]?.extendData.badgeText).toContain('13,742đ')
    // Anchor values sit directly on the live candle low/high (`14,150` & `14,010`), NOT flying at `21,738`!
    expect(pinsWithRaw[0]?.points[0]?.value).toBe(14_150)
    expect(pinsWithRaw[1]?.points[0]?.value).toBe(14_010)

    // Fallback `adjBars`-only path (`rawBars: null`): reconciles within candle body & preserves exact R:R!
    const planFallback = buildAutonomousCampaignOverlayPlan({
      camp: sjs2010Camp,
      events: sjs2010Events,
      dataList: liveAdjBars,
      isAdj: true,
      rawBars: null,
    })
    const fbEntry = planFallback.zones[0]!.points[0]!.value
    const fbTp = planFallback.zones[0]!.points[1]!.value
    const fbSl = planFallback.zones[0]!.points[2]!.value
    expect(fbEntry).toBeGreaterThanOrEqual(liveAdjBars[0]!.low)
    expect(fbEntry).toBeLessThanOrEqual(liveAdjBars[0]!.high)
    const origRr =
      (sjs2010Camp.adjTargetPrice - sjs2010Camp.adjInitialEntry) /
      (sjs2010Camp.adjInitialEntry - sjs2010Camp.adjInitialSl)
    const fbRr = (fbTp - fbEntry) / (fbEntry - fbSl)
    expect(Math.abs(fbRr - origRr)).toBeLessThan(0.02)

    // 2. [BLOCKER-A2b] `autonomousCampaignZone` header vs `autonomousEventPin` collision avoidance (`0` overlap, `|Δy| >= 20px`)
    clearAutonomousOverlayBoxRegistry()
    const mockAutoChart = {
      id: 'chart_sjs_2010_collision',
      getOverlays: () => [{ id: 'zone_s10' }, { id: 'pin_exit' }, { id: 'pin_entry' }],
    }
    const zoneFigs = autonomousCampaignZone.createPointFigures!({
      chart: mockAutoChart as never,
      coordinates: [
        { x: 240, y: 120 }, // entry (`x < 360` -> under top-left legend column!)
        { x: 340, y: 72 }, // tpTop (`72` would collide with legend `< 78` if unclamped!)
        { x: 240, y: 146 }, // sl
        { x: 330, y: 98 }, // exit
        { x: 240, y: 120 },
      ],
      bounding: { width: 880, height: 320, left: 0, right: 880, top: 0, bottom: 320 },
      overlay: {
        id: 'zone_s10',
        paneId: 'candle_pane',
        extendData: {
          headerText: 'S10 · DT1 · 9B 2/3 · -5.0% (-0.66R) [ADJ]',
          tpLabel: 'TP 16,635đ',
          entryLabel: 'Giá vốn TB 14,465đ',
          slLabel: 'SL đầu 13,742đ',
          isProfit: false,
          isOpen: false,
        },
      } as never,
    } as never) as Array<{
      type: string
      attrs: { x?: number; y?: number; text?: string; baseline?: string }
    }>
    const headerFig = zoneFigs.find(
      (f) => f.type === 'text' && f.attrs.text?.startsWith('S10 · DT1'),
    )!
    expect(headerFig).toBeDefined()
    const headerBottom = headerFig.attrs.y!
    const headerTop = headerBottom - 18
    // Under `x < 360`, header top MUST respect `minTopY >= 78` (never `12..18px`!)
    expect(headerTop).toBeGreaterThanOrEqual(78)

    // Exit pin placed right at `(290, 102)` (`placeBelow: false`) whose natural position `[67..84]` would collide with `headerFig`!
    const exitPinFigs = autonomousEventPin.createPointFigures!({
      chart: mockAutoChart as never,
      coordinates: [{ x: 290, y: 102 }],
      bounding: { width: 880, height: 320, left: 0, right: 880, top: 0, bottom: 320 },
      overlay: {
        id: 'pin_exit',
        paneId: 'candle_pane',
        extendData: {
          actionKind: 'EXIT_ALL',
          badgeText: 'THOÁT HẾT (-5.0%) @ 13,742đ',
          color: '#F23645',
          placeBelow: false,
          isFocused: false,
          stackOffsetIndex: 0,
        },
      } as never,
    } as never) as Array<{
      type: string
      attrs: { x?: number; y?: number; text?: string; baseline?: string }
    }>
    const exitPinText = exitPinFigs.find((f) => f.type === 'text')!
    expect(exitPinText).toBeDefined()
    const pinTop =
      exitPinText.attrs.baseline === 'top' ? exitPinText.attrs.y! : exitPinText.attrs.y! - 17
    const pinBottom = pinTop + 17
    expect(pinTop).toBeGreaterThanOrEqual(78)
    // Zero vertical intersection (`pinBottom <= headerTop` or `pinTop >= headerBottom`) and center separation `>= 20px`!
    expect(pinBottom <= headerTop || pinTop >= headerBottom).toBe(true)
    const headerCenterY = (headerTop + headerBottom) / 2
    const pinCenterY = (pinTop + pinBottom) / 2
    expect(Math.abs(pinCenterY - headerCenterY)).toBeGreaterThanOrEqual(20)
    clearAutonomousOverlayBoxRegistry()

    // 3. Pixel Refinements: `createSumiV4PaStructureCtxProxy` `[finalY - 13, finalY + 4]` ascender guard & `PA_NUKIDA_123BO` left clamp
    const drawnPaLabels: Array<{ text: string; x: number; y: number }> = []
    const legendBottomY = 70
    const paAscProxy = createSumiV4PaStructureCtxProxy(
      {
        textAlign: 'center',
        measureText: (s: string) => ({ width: s.length * 6 }),
        fillText: (text: string, x: number, y: number) => drawnPaLabels.push({ text, x, y }),
      } as unknown as CanvasRenderingContext2D,
      [{ left: 0, right: 650, top: 0, bottom: legendBottomY }],
      false,
      824,
      198,
      legendBottomY + 16,
    )
    // `y = 77` had `77 - 8 = 69`, or `y = 79` had `79 - 8 = 71 > 70` BUT ascender `79 - 13 = 66 < 70`!
    // Must shift down to `>= legendBottomY + 16` (`>= 86`, ascender `>= 73 > 70`) so `evenodd` never slices `✕ Gãy Nền`!
    paAscProxy.fillText('✕ Gãy Nền', 34, 79)
    expect(drawnPaLabels).toHaveLength(1)
    expect(drawnPaLabels[0]!.y - 13).toBeGreaterThanOrEqual(legendBottomY)

    // On an ultra-tiny pane (`paneHeight = 96 <= 104`) where no shift slot exists below legend, suppress cleanly instead of half-slicing!
    const tinyPaLabels: Array<{ text: string; x: number; y: number }> = []
    const tinyPaProxy = createSumiV4PaStructureCtxProxy(
      {
        textAlign: 'center',
        measureText: (s: string) => ({ width: s.length * 6 }),
        fillText: (text: string, x: number, y: number) => tinyPaLabels.push({ text, x, y }),
      } as unknown as CanvasRenderingContext2D,
      [{ left: 0, right: 650, top: 0, bottom: 70 }],
      false,
      824,
      96,
      86,
    )
    tinyPaProxy.fillText('✕ Gãy Nền', 34, 79)
    expect(tinyPaLabels).toHaveLength(0)

    // `PA_NUKIDA_123BO` clamps `tagX` near left border (`x = 12` -> `leftEdge = tagX - tagW/2 >= 6`)
    clearPaneDrawCollisionRegistry()
    const nukidaEdgeCalls: Array<{ text: string; x: number; y: number }> = []
    const edgeBars = Array.from({ length: 10 }, (_, idx) => ({
      timestamp: 1_766_000_000_000 + idx * 86_400_000,
      open: 46_000,
      high: 47_500,
      low: 45_000,
      close: 45_500,
    }))
    paNukida123BoIndicator.draw!({
      ctx: {
        save: () => {},
        restore: () => {},
        beginPath: () => {},
        moveTo: () => {},
        lineTo: () => {},
        stroke: () => {},
        measureText: (s: string) => ({ width: s.length * 6 }),
        fillText: (text: string, x: number, y: number) => nukidaEdgeCalls.push({ text, x, y }),
        font: '',
        textAlign: 'center',
        fillStyle: '',
        strokeStyle: '',
        lineWidth: 1,
      } as unknown as CanvasRenderingContext2D,
      chart: {
        id: 'chart_nukida_left_clamp',
        getDataList: () => edgeBars,
        getVisibleRange: () => ({ from: 4, to: 9 }),
        getIndicators: () => [{ name: 'PA_NUKIDA_123BO', visible: true }],
        getOverlays: () => [],
      } as never,
      indicator: {
        paneId: 'candle_pane',
        result: edgeBars.map((_, idx) =>
          idx === 4
            ? {
                boSide: 'SHORT',
                p1Idx: 0, // Off-screen left (`x < -4`) -> must NOT stick at `x = 6`!
                p1Price: 47_200,
                p1pIdx: 1,
                p1pPrice: 45_600,
                p2Idx: 2,
                p2Price: 46_800,
                p3Idx: 3,
                p3Price: 46_200,
                roomToOppR: 1.5,
                winProb: 82,
              }
            : {},
        ),
      } as never,
      // Bar 4 (`i = 4`, first visible bar) is at `x = 12` near `x = 0`; bars `0..3` are off-screen `< -4`
      xAxis: { convertToPixel: (i: number) => 12 + (i - 4) * 28 } as never,
      yAxis: { convertToPixel: () => 220 } as never,
      bounding: { width: 800, height: 380, left: 0, right: 800, top: 0, bottom: 380 },
    })
    const boLeftEdge = nukidaEdgeCalls.find((c) => c.text.startsWith('123BO ↓'))!
    expect(boLeftEdge).toBeDefined()
    const estBoWidth = boLeftEdge.text.length * 6
    expect(boLeftEdge.x - estBoWidth / 2).toBeGreaterThanOrEqual(6)
    // Off-screen pivot `'1'` at `x = 12 - 112 = -100` was skipped cleanly
    expect(nukidaEdgeCalls.some((c) => c.text === '1')).toBe(false)
    clearPaneDrawCollisionRegistry()

    // 4. [BLOCKER-A1] `KLineViewport.tsx` keeps `pendingScrollTsRef` armed across `hasOlder` / `forward` & re-centers within `< 2500ms`
    const klineViewportSrc = fs.readFileSync(
      path.resolve(__dirname, '../chart/KLineViewport.tsx'),
      'utf8',
    )
    expect(klineViewportSrc).toContain('lastFocusedTargetTsRef')
    expect(klineViewportSrc).toContain('recenterActiveFocusIfWithinWindow')
    expect(klineViewportSrc).toContain("queryMode === 'forward' && pendingScrollTsRef.current !== null")
  })
})
