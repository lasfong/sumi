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
})
