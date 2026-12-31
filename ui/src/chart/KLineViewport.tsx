import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'
import {
  ArrowDown,
  ArrowUp,
  ChevronDown,
  ChevronUp,
  Maximize2,
  Minimize2,
  Pencil,
  Pin,
  X,
} from 'lucide-react'
import { dispose, init } from 'klinecharts'
import type {
  Chart,
  Indicator,
  IndicatorTooltipData,
  KLineData,
  OverlayEvent,
} from 'klinecharts'
import * as api from '../api/tauri'
import type {
  ChartContextMenuState,
  ChartPaneConfig,
  CorporateEventMarker,
  GridLayoutKind,
  IntervalKey,
  SavedDrawingRecord,
  SelectedDrawingState,
  SymbolPlanNoteStance,
  VnBandLevels,
  WeeklyScenarioPlanV1,
} from '../types/market'
import {
  resolveSymbolPlanNote,
  useWorkspaceStore,
} from '../store/workspaceStore'
import { crosshairBus, timeRangeBus } from './crosshairBus'
import { emitLiveBarPulse } from './liveBarPulseBus'
import { drawingSyncBus } from './drawingSyncBus'
import { toHeikinAshi } from './heikinAshi'
import { formatBarCountdown, intervalToKLinePeriod } from './periods'
import { buildIndicatorTooltipFeatures, buildSuperchartsStyles } from './themes'
import {
  clearAfcForecastCache,
  hasVnindexBenchmarkBars,
  setVnindexBenchmarkBars,
} from './indicators/customIndicators'
import { COMPARE_COLORS, setCompareSeriesCache } from './indicators/fundamentalIndicators'
import { ensureQmvFallbackSlotGearbox } from './indicators/qmvRealIndicators'
import {
  fetchQmvRealSeriesSingleFlight,
  getFundamentalsCache,
  getQmvRealSeriesCache,
  resolveEffectiveCausalAsOf,
  setActiveCausalAsOf,
} from '../utils/indicatorSeriesCache'
import { resolveEffectiveActiveSlotId } from '../store/workspaceStore'
import {
  isCustomRegisteredIndicatorName,
  registerAllCustomIndicators,
} from './indicators/registerAll'
import { buildAutonomousCampaignOverlayPlan } from './overlays/autonomousCampaignOverlayPlan'
import { registerAllCustomOverlays } from './overlays/registerAll'
import {
  clearChartAdjKeepOutRightPx,
  getChartAdjKeepOutRightPx,
  setChartAdjKeepOutRightPx,
} from './overlays/tradingViewOverlays'
import { FloatingDrawingToolbar } from '../components/FloatingDrawingToolbar'
import { ChartContextMenu } from '../components/ChartContextMenu'
import { formatShortcut } from '../utils/platform'
import {
  computeVnSessionBreaks,
  formatMistakeChipVi,
  formatPlanPriceLabel,
  isBlindDrillMoneyContext,
  isDrawingVisibleOnInterval,
  isSyntheticFormulaTicker,
  isVietnamTicker,
  resolveEffectiveShowVnBands,
  shouldShowDailyVnPriceBands,
  snapPriceToVenueTick,
  timestampMsToIctYmd,
} from '../utils/vnMarket'
import {
  BLIND_DOJO_SUPPRESSED_SUBPANE_INDICATORS,
  buildPaneIndicatorExtendDataAndSignature,
  computeCandlePaneYAxisGap,
  computeSubPaneHeightBudget,
  computeSubPaneYAxisGap,
  deriveFailClosedFallbackSlotGearbox,
  estimateMainPaneLegendHeightPx,
  filterMountablePaneIndicators,
  resolveCenteredScrollDataIndex,
  resolveCorporateEventPopoverGeometry,
  resolveValidMaximizedPaneId,
  type SubPaneBudgetEntry,
  type SubPaneHeightBudgetInput,
  type SubPaneHeightBudgetResult,
} from './subPaneWindowBudget'
import {
  DEFAULT_INTRADAY_BAR_LIMIT,
  FULL_HISTORY_DAILY_BAR_LIMIT,
  MULTI_PANE_INTERVALS,
  SUMI_DRAWING_REDO_EVENT,
  SUMI_DRAWING_UNDO_EVENT,
  buildArmedPriceAlertOverlaySpecs,
  buildAutonomousEventPinOverlaySpecs,
  buildBacktestSignalMarkerOverlaySpecs,
  buildDrawingStylesPatch,
  buildInspectedRealCampaignPinOverlaySpecs,
  buildRealHoldingOverlaySpecs,
  buildSymbolPlanNoteOverlaySpecs,
  buildWeeklyScenarioPlanOverlaySpecs,
  computeMinOppositeAdjustmentDrawingTimestamp,
  extractRecordDrawnAdjustment,
  extractSelectedState,
  formatCompactWeekCode,
  formatScissorDate,
  guessPrecision,
  hexToRgba,
  needsDeepDrawingAdjustmentPairFetch,
  normalizeDrawingAdjustment,
  overlayToRecord,
  planNoteStanceShortVi,
  recordToOverlayCreate,
  rescaleDrawingPointsForAdjustment,
  resolveDataSourceBadgeLabel,
  resolveEffectiveTimezone,
  resolveInitialBarLimitForInterval,
  resolveSplitRatioAtTimestamp,
  snapNearestBarByTimestamp,
  type AutonomousEventPinOverlaySpec,
  type BacktestTradeMarkerOverlaySpec,
  type RealHoldingOverlaySpec,
  type UndoEntry,
  type WeeklyScenarioOverlaySpec,
} from './klineDrawingPersistence'

export {
  BLIND_DOJO_SUPPRESSED_SUBPANE_INDICATORS,
  DEFAULT_INTRADAY_BAR_LIMIT,
  FULL_HISTORY_DAILY_BAR_LIMIT,
  MULTI_PANE_INTERVALS,
  SUMI_DRAWING_REDO_EVENT,
  SUMI_DRAWING_UNDO_EVENT,
  buildArmedPriceAlertOverlaySpecs,
  buildAutonomousEventPinOverlaySpecs,
  buildBacktestSignalMarkerOverlaySpecs,
  buildDrawingStylesPatch,
  buildInspectedRealCampaignPinOverlaySpecs,
  buildPaneIndicatorExtendDataAndSignature,
  buildRealHoldingOverlaySpecs,
  buildSymbolPlanNoteOverlaySpecs,
  buildWeeklyScenarioPlanOverlaySpecs,
  computeMinOppositeAdjustmentDrawingTimestamp,
  computeSubPaneHeightBudget,
  deriveFailClosedFallbackSlotGearbox,
  extractRecordDrawnAdjustment,
  extractSelectedState,
  filterMountablePaneIndicators,
  formatCompactWeekCode,
  formatScissorDate,
  guessPrecision,
  hexToRgba,
  needsDeepDrawingAdjustmentPairFetch,
  normalizeDrawingAdjustment,
  overlayToRecord,
  planNoteStanceShortVi,
  recordToOverlayCreate,
  rescaleDrawingPointsForAdjustment,
  resolveDataSourceBadgeLabel,
  resolveEffectiveShowVnBands,
  resolveEffectiveTimezone,
  resolveInitialBarLimitForInterval,
  resolveSplitRatioAtTimestamp,
  resolveValidMaximizedPaneId,
  shouldShowDailyVnPriceBands,
  snapNearestBarByTimestamp,
}

export interface ChartKeydownSuppressionContext {
  targetTagName?: string | null
  targetIsContentEditable?: boolean
  activeElementTagName?: string | null
  activeElementIsContentEditable?: boolean
  hasOpenDomModal?: boolean
  hasOpenStoreModal?: boolean
  isAgentFullscreen?: boolean
}

export function shouldSuppressChartViewportKeydown(
  ctx: ChartKeydownSuppressionContext,
): boolean {
  const isEditableTag = (tag?: string | null) => {
    const upper = (tag ?? '').toUpperCase()
    return upper === 'INPUT' || upper === 'TEXTAREA' || upper === 'SELECT'
  }
  if (
    ctx.targetIsContentEditable ||
    ctx.activeElementIsContentEditable ||
    isEditableTag(ctx.targetTagName) ||
    isEditableTag(ctx.activeElementTagName)
  ) {
    return true
  }
  if (ctx.hasOpenDomModal || ctx.hasOpenStoreModal || ctx.isAgentFullscreen) {
    return true
  }
  return false
}
export type {
  AutonomousEventPinOverlaySpec,
  BacktestTradeMarkerOverlaySpec,
  RealHoldingOverlaySpec,
  SubPaneBudgetEntry,
  SubPaneHeightBudgetInput,
  SubPaneHeightBudgetResult,
  UndoEntry,
  WeeklyScenarioOverlaySpec,
}

interface KLineViewportProps {
  pane: ChartPaneConfig
  isActive: boolean
  isMultiPane: boolean
  gridLayout: GridLayoutKind
  onActivate: () => void
}

function resolveExtraTopLegendClearancePx(
  indicators: ReadonlyArray<ChartPaneConfig['indicators'][number]>,
  isMultiPane: boolean,
  candleHeightPx: number,
): number {
  if (isMultiPane || candleHeightPx < 155) return 0
  const legendHeightPx = estimateMainPaneLegendHeightPx(indicators, isMultiPane, candleHeightPx)
  const capRatio = legendHeightPx >= 100 ? 0.4 : 0.36
  return Math.min(Math.floor(candleHeightPx * capRatio), Math.max(0, legendHeightPx - 54))
}

function scrollChartToTimestampCentered(
  chart: Chart | null | undefined,
  targetTsMs: number,
  rightContextBars = 28,
): void {
  if (!chart || !Number.isFinite(targetTsMs)) return
  const list = typeof chart.getDataList === 'function' ? chart.getDataList() : []
  if (Array.isArray(list) && list.length > 0 && typeof chart.scrollToDataIndex === 'function') {
    const effTs =
      targetTsMs < list[0]!.timestamp - 7 * 86_400_000 ? list[0]!.timestamp : targetTsMs
    const anchorIdx = resolveCenteredScrollDataIndex(
      list.map((b) => b.timestamp),
      effTs,
      rightContextBars,
    )
    if (anchorIdx !== null) {
      chart.scrollToDataIndex(anchorIdx, 0)
      return
    }
  }
  chart.scrollToTimestamp(targetTsMs, 0)
}

export const KLineViewport: React.FC<KLineViewportProps> = ({
  pane,
  isActive,
  isMultiPane,
  gridLayout,
  onActivate,
}) => {
  const rootRef = useRef<HTMLDivElement | null>(null)
  const containerRef = useRef<HTMLDivElement | null>(null)
  const drawingToolbarBoundsRef = useRef<HTMLDivElement | null>(null)
  const chartRef = useRef<Chart | null>(null)
  const paneRef = useRef<ChartPaneConfig>(pane)
  paneRef.current = pane

  const isActiveRef = useRef(isActive)
  isActiveRef.current = isActive

  // Scissor Curtain DOM refs (zero React re-renders during 120Hz mouse sweeping!)
  const curtainLineRef = useRef<HTMLDivElement | null>(null)
  const curtainMaskRef = useRef<HTMLDivElement | null>(null)
  const curtainBadgeRef = useRef<HTMLDivElement | null>(null)
  const curtainHoverTsRef = useRef<number | null>(null)

  const subscribeCallbackRef = useRef<((data: KLineData) => void) | null>(null)
  // Track previous CLOSED HA bar separately from the currently forming HA bar so intra-bar ticks
  // never drift `HA_Open` (`BUG-015`).
  const prevClosedHaBarRef = useRef<{ timestamp: number; open: number; close: number } | undefined>(undefined)
  const currentHaBarRef = useRef<{ timestamp: number; open: number; close: number } | undefined>(undefined)
  const appliedPaneRef = useRef<{ ticker: string; interval: string; adjustment: string }>({
    ticker: pane.ticker,
    interval: pane.interval,
    adjustment: pane.adjustment ?? 'splits',
  })
  const symbolTimezoneRef = useRef<string | null>(null)
  const precisionSyncedTickerRef = useRef<string | null>(null)
  const createdIndicatorIdsRef = useRef<Map<string, { klineId: string; paneId: string; signature: string }>>(
    new Map(),
  )
  const inProgressDrawingIdRef = useRef<string | null>(null)
  const dragBeforeRef = useRef<Map<string, SavedDrawingRecord>>(new Map())
  const undoStackRef = useRef<UndoEntry[]>([])
  const redoStackRef = useRef<UndoEntry[]>([])
  const historyLimitRef = useRef<number>(resolveInitialBarLimitForInterval(pane.interval))
  const pendingScrollTsRef = useRef<number | null>(null)
  const hasOlderRef = useRef<boolean>(false)
  const lastFocusedTargetTsRef = useRef<{
    ticker: string
    interval: string
    targetTsMs: number
    setAtMs: number
  } | null>(null)
  const recordFocusedScrollTarget = useCallback(
    (ticker: string, interval: string, targetTsMs: number) => {
      if (!Number.isFinite(targetTsMs)) return
      lastFocusedTargetTsRef.current = {
        ticker: ticker.trim().toUpperCase(),
        interval,
        targetTsMs,
        setAtMs: Date.now(),
      }
    },
    [],
  )
  const [inspectorRawBarsState, setInspectorRawBarsState] = useState<{
    key: string
    bars: KLineData[]
  }>({ key: '', bars: [] })

  const [vnBand, setVnBand] = useState<VnBandLevels | null>(null)
  const [corpEventsState, setCorpEventsState] = useState<{
    ticker: string
    events: CorporateEventMarker[]
  }>({ ticker: '', events: [] })
  const corpEvents = corpEventsState.ticker === pane.ticker ? corpEventsState.events : []
  const [activeCorpEvent, setActiveCorpEvent] = useState<CorporateEventMarker | null>(null)
  const [dataSourceBadge, setDataSourceBadge] = useState<string>('')
  const [quickRuler, setQuickRuler] = useState<{
    p1: { x: number; y: number; price: number; ts: number; idx: number }
    p2: { x: number; y: number; price: number; ts: number; idx: number } | null
  } | null>(null)
  const maximizedSlotId = useWorkspaceStore((s) => s.maximizedSlotId)
  const toggleMaximizeSlot = useWorkspaceStore((s) => s.toggleMaximizeSlot)
  const [loading, setLoading] = useState<boolean>(false)
  const [loadedBarState, setLoadedBarState] = useState<{ key: string; count: number } | null>(null)
  const [candlePaneAnchor, setCandlePaneAnchor] = useState<{
    mainBottomPx: number
    candleHeightPx: number
    yAxisWidthPx: number
  }>({ mainBottomPx: 0, candleHeightPx: 0, yAxisWidthPx: 56 })
  const [subPaneBars, setSubPaneBars] = useState<
    Array<{
      specId: string
      paneId: string
      name: string
      topPx: number
      heightPx: number
      rightPx: number
      collapsed: boolean
      autoCollapsed: boolean
      isMaximized: boolean
      canMoveUp: boolean
      canMoveDown: boolean
    }>
  >([])
  const [containerHeightPx, setContainerHeightPx] = useState<number>(480)
  const adjBarRef = useRef<HTMLDivElement | null>(null)
  const paneDragSaveTimerRef = useRef<number | null>(null)
  const [dataReadyNonce, setDataReadyNonce] = useState<number>(0)
  const [selectedDrawing, setSelectedDrawing] = useState<SelectedDrawingState | null>(null)
  const [contextMenu, setContextMenu] = useState<ChartContextMenuState | null>(null)

  const theme = useWorkspaceStore((s) => s.theme)
  const proZenMode = useWorkspaceStore((s) => s.proZenMode)
  const toggleZenChartMode = useWorkspaceStore((s) => s.toggleZenChartMode)
  const uiMode = useWorkspaceStore((s) => s.uiMode)
  const activeSlotId = useWorkspaceStore((s) => s.activeSlotId)
  const replayPlaying = useWorkspaceStore((s) => s.replayPlaying)
  const revealedBlindDrawings = useWorkspaceStore((s) => s.revealedBlindDrawings)
  const alerts = useWorkspaceStore((s) => s.alerts)
  const companionRoutineStatus = useWorkspaceStore((s) => s.companionRoutineStatus)
  const yumekoContext = useWorkspaceStore((s) => s.yumekoContext)
  const openTradePlanner = useWorkspaceStore((s) => s.openTradePlanner)
  const togglePaneVnBands = useWorkspaceStore((s) => s.togglePaneVnBands)
  const togglePanePositionPlanLines = useWorkspaceStore((s) => s.togglePanePositionPlanLines)
  const toggleSubPaneCollapsed = useWorkspaceStore((s) => s.toggleSubPaneCollapsed)
  const toggleChartSubPaneMaximized = useWorkspaceStore((s) => s.toggleChartSubPaneMaximized)
  const moveSubPaneIndicator = useWorkspaceStore((s) => s.moveSubPaneIndicator)
  const offlineMode = useWorkspaceStore((s) => Boolean(s.dataStatus?.offlineMode))
  const toggleOfflineMode = useWorkspaceStore((s) => s.toggleOfflineMode)
  const timezoneMode = useWorkspaceStore((s) => s.timezoneMode)
  const activeDrawingTool = useWorkspaceStore((s) => s.activeDrawingTool)
  const magnetMode = useWorkspaceStore((s) => s.magnetMode)
  const drawingsLocked = useWorkspaceStore((s) => s.drawingsLocked)
  const drawingsHidden = useWorkspaceStore((s) => s.drawingsHidden)
  const clearDrawingsNonce = useWorkspaceStore((s) => s.clearDrawingsNonce)
  const showVnSessionBreaks = useWorkspaceStore((s) => s.showVnSessionBreaks)
  const exportPngNonce = useWorkspaceStore((s) => s.exportPngNonce)
  const scrollToTimestampCmd = useWorkspaceStore((s) => s.scrollToTimestampCmd)
  const backtestOverlay = useWorkspaceStore((s) => s.backtestOverlay)
  const inspectedAutonomousCampaign = useWorkspaceStore((s) => s.inspectedAutonomousCampaign)
  const stepAutonomousCampaignEvent = useWorkspaceStore((s) => s.stepAutonomousCampaignEvent)
  const clearAutonomousCampaignOverlay = useWorkspaceStore((s) => s.clearAutonomousCampaignOverlay)
  const startCampaignDojoBlindDrill = useWorkspaceStore((s) => s.startCampaignDojoBlindDrill)
  const realPortfolioOverview = useWorkspaceStore((s) => s.realPortfolioOverview)
  const symbolPlanNotes = useWorkspaceStore((s) => s.symbolPlanNotes)
  const upsertSymbolPlanNote = useWorkspaceStore((s) => s.upsertSymbolPlanNote)
  const deleteSymbolPlanNote = useWorkspaceStore((s) => s.deleteSymbolPlanNote)
  const inspectedRealCampaign = useWorkspaceStore((s) => s.inspectedRealCampaign)
  const inspectRealCampaignOnChart = useWorkspaceStore((s) => s.inspectRealCampaignOnChart)
  const startRealCampaignDojoReplay = useWorkspaceStore((s) => s.startRealCampaignDojoReplay)
  const openLabTool = useWorkspaceStore((s) => s.openLabTool)
  const replay = useWorkspaceStore((s) => s.replay)

  const [planNotePopoverOpen, setPlanNotePopoverOpen] = useState<boolean>(false)
  const [planDraftStance, setPlanDraftStance] = useState<SymbolPlanNoteStance>('BUY_WATCH')
  const [planDraftTrigger, setPlanDraftTrigger] = useState<string>('')
  const [planDraftSl, setPlanDraftSl] = useState<string>('')
  const [planDraftTp, setPlanDraftTp] = useState<string>('')
  const [planDraftText, setPlanDraftText] = useState<string>('')
  const [focusedSubPaneSpecId, setFocusedSubPaneSpecId] = useState<string | null>(null)
  const openSubPaneSlotsRef = useRef<number>(0)
  const planPopoverWrapRef = useRef<HTMLDivElement | null>(null)

  useEffect(() => {
    setPlanNotePopoverOpen(false)
  }, [pane.ticker])

  useEffect(() => {
    if (!planNotePopoverOpen) return
    const onPointerDown = (ev: PointerEvent) => {
      if (planPopoverWrapRef.current && !planPopoverWrapRef.current.contains(ev.target as Node)) {
        setPlanNotePopoverOpen(false)
      }
    }
    const onKeyDown = (ev: KeyboardEvent) => {
      if (ev.key === 'Escape') {
        ev.preventDefault()
        ev.stopPropagation()
        setPlanNotePopoverOpen(false)
      }
    }
    document.addEventListener('pointerdown', onPointerDown)
    document.addEventListener('keydown', onKeyDown, true)
    return () => {
      document.removeEventListener('pointerdown', onPointerDown)
      document.removeEventListener('keydown', onKeyDown, true)
    }
  }, [planNotePopoverOpen])
  const replaySelectingCut = useWorkspaceStore((s) => s.replaySelectingCut)
  const replayBlindMode = useWorkspaceStore((s) => s.replayBlindMode)
  const replayResetNonce = useWorkspaceStore((s) => s.replayResetNonce)
  const replayStepEvent = useWorkspaceStore((s) => s.replayStepEvent)
  const broker = useWorkspaceStore((s) => s.broker)
  const tradePlannerOpen = useWorkspaceStore((s) => s.tradePlannerOpen)
  const tradePlannerDraft = useWorkspaceStore((s) => s.tradePlannerDraft)
  const yumekoAsOf = useWorkspaceStore((s) => s.yumekoAsOf)
  const yumekoContextPlan = useWorkspaceStore((s) => s.yumekoContext?.activeWeeklyScenarioPlan ?? null)
  const [fallbackWeeklyPlan, setFallbackWeeklyPlan] = useState<WeeklyScenarioPlanV1 | null>(null)
  const yumekoSeriesVersion = useWorkspaceStore((s) => s.yumekoSeriesVersion)
  const fundamentalsVersion = useWorkspaceStore((s) => s.fundamentalsVersion)
  const [paneQmvNonce, setPaneQmvNonce] = useState(0)
  const [unadjSyncedNonce, setUnadjSyncedNonce] = useState(0)
  const compareTickers = useWorkspaceStore((s) => s.compareTickersBySlot[pane.slotId])
  const compareVersion = useWorkspaceStore((s) => s.compareVersion)
  const removeCompareTicker = useWorkspaceStore((s) => s.removeCompareTicker)
  const loadFundamentalsForTicker = useWorkspaceStore((s) => s.loadFundamentalsForTicker)

  const setActiveInterval = useWorkspaceStore((s) => s.setActiveInterval)
  const togglePaneAdjustment = useWorkspaceStore((s) => s.togglePaneAdjustment)
  const setActiveDrawingTool = useWorkspaceStore((s) => s.setActiveDrawingTool)
  const setReplaySelectingCut = useWorkspaceStore((s) => s.setReplaySelectingCut)
  const startReplay = useWorkspaceStore((s) => s.startReplay)
  const jumpReplay = useWorkspaceStore((s) => s.jumpReplay)
  const updateIndicatorInActivePane = useWorkspaceStore((s) => s.updateIndicatorInActivePane)
  const removeIndicatorFromActivePane = useWorkspaceStore((s) => s.removeIndicatorFromActivePane)
  const openIndicatorSettings = useWorkspaceStore((s) => s.openIndicatorSettings)
  const createNewAlert = useWorkspaceStore((s) => s.createNewAlert)
  const checkLiveBarAlerts = useWorkspaceStore((s) => s.checkLiveBarAlerts)
  const submitQuickLimitOrder = useWorkspaceStore((s) => s.submitQuickLimitOrder)
  const submitQuickBracket = useWorkspaceStore((s) => s.submitQuickBracket)
  const setBrokerSnapshot = useWorkspaceStore((s) => s.setBrokerSnapshot)
  const bumpDrawingsVersion = useWorkspaceStore((s) => s.bumpDrawingsVersion)
  const chatHydrationNonce = useWorkspaceStore((s) => s.chatHydrationNonce)
  const eodSyncCompletedNonce = useWorkspaceStore((s) => s.eodSyncCompletedNonce)
  const pushToast = useWorkspaceStore((s) => s.pushToast)
  const lastLiveAlertTsRef = useRef<number>(0)
  const lastLiveBarTsRef = useRef<number>(0)

  const isThisPaneReplaying = Boolean(
    replay?.active && replay.ticker.toUpperCase() === pane.ticker.toUpperCase(),
  )
  const effectiveActiveSlotId = resolveEffectiveActiveSlotId({ uiMode, activeSlotId, replay })
  const rawWorkspaceEffectiveCausalAsOf = useMemo(
    () => resolveEffectiveCausalAsOf(yumekoAsOf, replay),
    [yumekoAsOf, replay?.active, replay?.cutoffTimestampMs, replay?.cutoffBar?.timestamp],
  )
  const latchedWorkspaceCausalAsOfRef = useRef<string | null | undefined>(undefined)
  const latchedWorkspaceReplayTickerRef = useRef<string>('')
  const curReplayTickerUpper = replay?.ticker?.toUpperCase() ?? ''
  if (
    !replay?.active ||
    !replayPlaying ||
    latchedWorkspaceCausalAsOfRef.current === undefined ||
    latchedWorkspaceReplayTickerRef.current !== curReplayTickerUpper
  ) {
    latchedWorkspaceCausalAsOfRef.current = rawWorkspaceEffectiveCausalAsOf
    latchedWorkspaceReplayTickerRef.current = curReplayTickerUpper
  }
  const workspaceEffectiveCausalAsOf =
    replay?.active && replayPlaying
      ? (latchedWorkspaceCausalAsOfRef.current ?? null)
      : rawWorkspaceEffectiveCausalAsOf

  const rawEffectiveCausalAsOf = useMemo(
    () => resolveEffectiveCausalAsOf(yumekoAsOf, isThisPaneReplaying ? replay : null),
    [
      yumekoAsOf,
      isThisPaneReplaying,
      replay?.active,
      replay?.cutoffTimestampMs,
      replay?.cutoffBar?.timestamp,
    ],
  )
  const latchedPlayingCausalAsOfRef = useRef<string | null | undefined>(undefined)
  const latchedPlayingPaneTickerRef = useRef<string>('')
  const curPaneTickerUpper = pane.ticker.toUpperCase()
  if (
    !isThisPaneReplaying ||
    !replayPlaying ||
    latchedPlayingCausalAsOfRef.current === undefined ||
    latchedPlayingPaneTickerRef.current !== curPaneTickerUpper
  ) {
    latchedPlayingCausalAsOfRef.current = rawEffectiveCausalAsOf
    latchedPlayingPaneTickerRef.current = curPaneTickerUpper
  }
  const effectiveCausalAsOf =
    isThisPaneReplaying && replayPlaying
      ? (latchedPlayingCausalAsOfRef.current ?? null)
      : rawEffectiveCausalAsOf

  const effectiveCausalAsOfRef = useRef<string | null>(effectiveCausalAsOf)
  effectiveCausalAsOfRef.current = effectiveCausalAsOf
  // Synchronously keep `getActiveCausalAsOf()` latched during `20x` `replayPlaying === true` (`[P1-13]`)
  // so `subscribeCallbackRef(bar)` indicator `calc` calls hit `incrementalSumiV4TailCache` `100%` of ticks!
  setActiveCausalAsOf(workspaceEffectiveCausalAsOf)
  useEffect(() => {
    setActiveCausalAsOf(workspaceEffectiveCausalAsOf)
  }, [workspaceEffectiveCausalAsOf])

  const drawingSplitPairCacheRef = useRef<{
    key: string
    adjBars: KLineData[] | null
    rawBars: KLineData[] | null
  }>({ key: '', adjBars: null, rawBars: null })
  const [finSplitPairRev, setFinSplitPairRev] = useState<number>(0)
  const replaySelectingCutRef = useRef(replaySelectingCut)
  replaySelectingCutRef.current = replaySelectingCut
  const replayActiveRef = useRef(isThisPaneReplaying)
  replayActiveRef.current = isThisPaneReplaying
  const selectedDrawingRef = useRef(selectedDrawing)
  selectedDrawingRef.current = selectedDrawing
  const consumedScrollNonceRef = useRef<number>(0)
  const appliedSubPaneGapHeightsRef = useRef<Map<string, string>>(new Map())

  const syncCandlePaneAnchor = useCallback(() => {
    const chart = chartRef.current
    if (!chart || typeof chart.getSize !== 'function') return
    const rootSz = chart.getSize('candle_pane', 'root')
    const mainSz = chart.getSize('candle_pane', 'main')
    const yAxisSz = chart.getSize('candle_pane', 'yAxis')
    const candleHeightPx = Math.round(mainSz?.height ?? yAxisSz?.height ?? rootSz?.height ?? 0)
    const rootHeightPx = Math.round(rootSz?.height ?? candleHeightPx)
    const mainBottomPx = Math.round((rootSz?.top ?? 0) + rootHeightPx)
    const yAxisWidthPx = Math.round(
      yAxisSz?.width && yAxisSz.width > 0
        ? yAxisSz.width
        : mainSz?.right && mainSz.right > 0
          ? mainSz.right
          : 56,
    )
    setCandlePaneAnchor((prev) =>
      prev.mainBottomPx === mainBottomPx &&
      prev.candleHeightPx === candleHeightPx &&
      prev.yAxisWidthPx === yAxisWidthPx
        ? prev
        : { mainBottomPx, candleHeightPx, yAxisWidthPx },
    )

    if (adjBarRef.current && chart.id) {
      const measuredW = adjBarRef.current.offsetWidth
      if (measuredW > 20) {
        setChartAdjKeepOutRightPx(chart.id, measuredW + 24)
      }
    }

    const curPane = paneRef.current
    const activeMap = createdIndicatorIdsRef.current
    const mountedSubs = curPane.indicators.filter(
      (ind) => !ind.isMain && activeMap.has(ind.id),
    )
    const nextBars: Array<{
      specId: string
      paneId: string
      name: string
      topPx: number
      heightPx: number
      rightPx: number
      collapsed: boolean
      autoCollapsed: boolean
      isMaximized: boolean
      canMoveUp: boolean
      canMoveDown: boolean
    }> = []
    mountedSubs.forEach((spec, idx) => {
      const tracked = activeMap.get(spec.id)
      if (!tracked) return
      const subRoot = chart.getSize(tracked.paneId, 'root')
      const subMain = chart.getSize(tracked.paneId, 'main')
      const subYAxis = chart.getSize(tracked.paneId, 'yAxis')
      if (!subRoot || subRoot.height < 18) return
      const roundedH = Math.round(subRoot.height)
      const measuredMainH = Math.round(subMain?.height ?? subYAxis?.height ?? roundedH)
      const explicitCol = Boolean(spec.collapsed) || spec.visible === false
      const isEffCol = explicitCol || roundedH <= 26
      const isMaximized = curPane.maximizedPaneId === tracked.paneId
      if (!isEffCol && !isMaximized && measuredMainH >= 34) {
        const isFlow = spec.name === 'SUMI_V4_FLOW_PULSE'
        const gapKey = `${measuredMainH}:${isFlow ? 1 : 0}`
        if (appliedSubPaneGapHeightsRef.current.get(tracked.paneId) !== gapKey) {
          appliedSubPaneGapHeightsRef.current.set(tracked.paneId, gapKey)
          chart.overrideYAxis({
            paneId: tracked.paneId,
            gap: computeSubPaneYAxisGap(measuredMainH, isFlow),
          })
        }
      }
      nextBars.push({
        specId: spec.id,
        paneId: tracked.paneId,
        name: spec.name,
        topPx: Math.round(subRoot.top ?? 0),
        heightPx: roundedH,
        rightPx: Math.round(
          (subYAxis?.width && subYAxis.width > 0 ? subYAxis.width : yAxisWidthPx) + 4,
        ),
        collapsed: isEffCol,
        autoCollapsed: !explicitCol && roundedH <= 26,
        isMaximized,
        canMoveUp: idx > 0,
        canMoveDown: idx < mountedSubs.length - 1,
      })
    })
    setSubPaneBars((prev) => {
      if (
        prev.length === nextBars.length &&
        prev.every(
          (p, i) =>
            p.specId === nextBars[i]?.specId &&
            p.topPx === nextBars[i]?.topPx &&
            p.heightPx === nextBars[i]?.heightPx &&
            p.rightPx === nextBars[i]?.rightPx &&
            p.collapsed === nextBars[i]?.collapsed &&
            p.autoCollapsed === nextBars[i]?.autoCollapsed &&
            p.isMaximized === nextBars[i]?.isMaximized &&
            p.canMoveUp === nextBars[i]?.canMoveUp &&
            p.canMoveDown === nextBars[i]?.canMoveDown,
        )
      ) {
        return prev
      }
      return nextBars
    })
  }, [])

  const recenterActiveFocusIfWithinWindow = useCallback(() => {
    const c = chartRef.current
    const focus = lastFocusedTargetTsRef.current
    if (!c || !focus || pendingScrollTsRef.current !== null) return
    const cur = paneRef.current
    if (
      focus.ticker === cur.ticker.trim().toUpperCase() &&
      focus.interval === cur.interval &&
      Date.now() - focus.setAtMs < 2500
    ) {
      scrollChartToTimestampCentered(c, focus.targetTsMs, 28)
    }
  }, [])

  const scheduleSafeResize = useCallback(() => {
    if (typeof window === 'undefined') return
    window.requestAnimationFrame(() => {
      chartRef.current?.resize()
      syncCandlePaneAnchor()
      recenterActiveFocusIfWithinWindow()
      window.requestAnimationFrame(() => {
        chartRef.current?.resize()
        syncCandlePaneAnchor()
        recenterActiveFocusIfWithinWindow()
      })
    })
  }, [recenterActiveFocusIfWithinWindow, syncCandlePaneAnchor])

  useEffect(() => {
    const syncAdjKeepOut = () => {
      const chart = chartRef.current
      const el = adjBarRef.current
      if (!chart?.id || !el) return
      const measuredW = el.offsetWidth
      if (measuredW > 20) {
        const nextKeepOut = measuredW + 24
        if (getChartAdjKeepOutRightPx(chart.id) !== nextKeepOut) {
          setChartAdjKeepOutRightPx(chart.id, nextKeepOut)
          chart.resize()
          recenterActiveFocusIfWithinWindow()
        }
      }
    }
    syncAdjKeepOut()
    if (typeof ResizeObserver === 'undefined' || !adjBarRef.current) return
    const ro = new ResizeObserver(() => {
      syncAdjKeepOut()
    })
    ro.observe(adjBarRef.current)
    return () => ro.disconnect()
  }, [corpEvents.length, isMultiPane, pane.interval, dataReadyNonce, recenterActiveFocusIfWithinWindow])

  const suppressOverlayRemovedPersistRef = useRef<number>(0)
  const removeUserOverlaysProgrammatically = useCallback(
    (chart: Chart | null, filter: { id?: string; groupId: 'user_drawings' }) => {
      if (!chart) return
      suppressOverlayRemovedPersistRef.current += 1
      try {
        chart.removeOverlay(filter)
      } finally {
        suppressOverlayRemovedPersistRef.current = Math.max(
          0,
          suppressOverlayRemovedPersistRef.current - 1,
        )
      }
    },
    [],
  )

  const resolveDrawingAdjustmentPair = useCallback(() => {
    const targetNorm = normalizeDrawingAdjustment(paneRef.current.adjustment)
    const chartBars = chartRef.current?.getDataList() ?? []
    const pairKey = `${paneRef.current.ticker.toUpperCase()}|${effectiveCausalAsOfRef.current ?? 'LIVE'}`
    const cached =
      drawingSplitPairCacheRef.current.key === pairKey ? drawingSplitPairCacheRef.current : null
    if (paneRef.current.interval === '1D' && chartBars.length > 0 && paneRef.current.chartStyle !== 'heikin_ashi') {
      const preferDeeper = (a: KLineData[] | null, b: KLineData[]): KLineData[] => {
        if (!a || a.length === 0) return b
        const aOldest = a[0]?.timestamp ?? Number.POSITIVE_INFINITY
        const bOldest = b[0]?.timestamp ?? Number.POSITIVE_INFINITY
        return aOldest < bOldest ? a : b
      }
      return {
        targetNorm,
        pairKey,
        adjBars: targetNorm === 'splits' ? preferDeeper(cached?.adjBars ?? null, chartBars) : (cached?.adjBars ?? null),
        rawBars: targetNorm === 'none' ? preferDeeper(cached?.rawBars ?? null, chartBars) : (cached?.rawBars ?? null),
      }
    }
    return {
      targetNorm,
      pairKey,
      adjBars: cached?.adjBars ?? null,
      rawBars: cached?.rawBars ?? null,
    }
  }, [])

  const persistOverlayToDb = useCallback((event: OverlayEvent<unknown>) => {
    const ov = event.overlay
    if (ov.groupId !== 'user_drawings') return
    const record = overlayToRecord(
      ov,
      paneRef.current.ticker,
      Date.now(),
      paneRef.current.adjustment,
    )
    void api.upsertDrawing(record)
    useWorkspaceStore.getState().scheduleCloudAutoPush()
    drawingSyncBus.emit({
      kind: 'upsert',
      sourceSlotId: paneRef.current.slotId,
      ticker: paneRef.current.ticker,
      record,
    })
  }, [])

  const attachDrawingCallbacks = useCallback(
    (isNew = false) => ({
      onSelected: (ev: OverlayEvent<unknown>) => {
        if (ev.overlay.groupId !== 'user_drawings') return
        setSelectedDrawing(extractSelectedState(ev.overlay))
      },
      onDeselected: (ev: OverlayEvent<unknown>) => {
        if (selectedDrawingRef.current?.id === ev.overlay.id) {
          setSelectedDrawing(null)
        }
      },
      onPressedMoveStart: (ev: OverlayEvent<unknown>) => {
        if (ev.overlay.groupId !== 'user_drawings') return
        dragBeforeRef.current.set(
          ev.overlay.id,
          overlayToRecord(ev.overlay, paneRef.current.ticker, Date.now(), paneRef.current.adjustment),
        )
      },
      onPressedPointMoveStart: (ev: OverlayEvent<unknown>) => {
        if (ev.overlay.groupId !== 'user_drawings') return
        dragBeforeRef.current.set(
          ev.overlay.id,
          overlayToRecord(ev.overlay, paneRef.current.ticker, Date.now(), paneRef.current.adjustment),
        )
      },
      onPressedMoveEnd: (ev: OverlayEvent<unknown>) => {
        if (ev.overlay.groupId === 'user_drawings') {
          const before = dragBeforeRef.current.get(ev.overlay.id)
          dragBeforeRef.current.delete(ev.overlay.id)
          const after = overlayToRecord(
            ev.overlay,
            paneRef.current.ticker,
            Date.now(),
            paneRef.current.adjustment,
          )
          if (before) {
            undoStackRef.current = [...undoStackRef.current.slice(-29), { kind: 'modified', before, after }]
            redoStackRef.current = []
          }
        }
        persistOverlayToDb(ev)
        if (selectedDrawingRef.current?.id === ev.overlay.id) {
          setSelectedDrawing(extractSelectedState(ev.overlay))
        }
      },
      onPressedPointMoveEnd: (ev: OverlayEvent<unknown>) => {
        if (ev.overlay.groupId === 'user_drawings') {
          const before = dragBeforeRef.current.get(ev.overlay.id)
          dragBeforeRef.current.delete(ev.overlay.id)
          const after = overlayToRecord(
            ev.overlay,
            paneRef.current.ticker,
            Date.now(),
            paneRef.current.adjustment,
          )
          if (before) {
            undoStackRef.current = [...undoStackRef.current.slice(-29), { kind: 'modified', before, after }]
            redoStackRef.current = []
          }
        }
        persistOverlayToDb(ev)
        if (selectedDrawingRef.current?.id === ev.overlay.id) {
          setSelectedDrawing(extractSelectedState(ev.overlay))
        }
      },
      onRemoved: (ev: OverlayEvent<unknown>) => {
        if (ev.overlay.groupId === 'user_drawings') {
          if (suppressOverlayRemovedPersistRef.current > 0) {
            if (selectedDrawingRef.current?.id === ev.overlay.id) {
              setSelectedDrawing(null)
            }
            return
          }
          void api.deleteDrawing(paneRef.current.ticker, ev.overlay.id)
          useWorkspaceStore.getState().scheduleCloudAutoPush()
          drawingSyncBus.emit({
            kind: 'delete',
            sourceSlotId: paneRef.current.slotId,
            ticker: paneRef.current.ticker,
            id: ev.overlay.id,
          })
          bumpDrawingsVersion()
          if (selectedDrawingRef.current?.id === ev.overlay.id) {
            setSelectedDrawing(null)
          }
        }
      },
      ...(isNew
        ? {
            onDrawEnd: (ev: OverlayEvent<unknown>) => {
              inProgressDrawingIdRef.current = null
              const rec = overlayToRecord(
                ev.overlay,
                paneRef.current.ticker,
                Date.now(),
                paneRef.current.adjustment,
              )
              undoStackRef.current = [...undoStackRef.current.slice(-29), { kind: 'created', record: rec }]
              redoStackRef.current = []
              void api.upsertDrawing(rec)
              useWorkspaceStore.getState().scheduleCloudAutoPush()
              drawingSyncBus.emit({
                kind: 'upsert',
                sourceSlotId: paneRef.current.slotId,
                ticker: paneRef.current.ticker,
                record: rec,
              })
              bumpDrawingsVersion()
              setActiveDrawingTool(null)
              setSelectedDrawing(extractSelectedState(ev.overlay))
            },
          }
        : {}),
    }),
    [bumpDrawingsVersion, persistOverlayToDb, setActiveDrawingTool],
  )

  const recreateOverlayFromRecord = useCallback(
    (rec: SavedDrawingRecord) => {
      const chart = chartRef.current
      if (!chart) return
      const ws = useWorkspaceStore.getState()
      const { adjBars, rawBars } = resolveDrawingAdjustmentPair()
      chart.createOverlay({
        ...recordToOverlayCreate(rec, {
          drawingsLocked: ws.drawingsLocked,
          drawingsHidden: ws.drawingsHidden,
          fallbackMagnetMode: ws.magnetMode,
          targetAdjustment: paneRef.current.adjustment ?? 'splits',
          adjBars,
          rawBars,
        }),
        ...attachDrawingCallbacks(false),
      })
    },
    [attachDrawingCallbacks, resolveDrawingAdjustmentPair],
  )

  const handleResetView = useCallback(() => {
    const chart = chartRef.current
    if (!chart) return
    pendingScrollTsRef.current = null
    lastFocusedTargetTsRef.current = null
    const curMainH =
      chart.getSize('candle_pane', 'main')?.height ??
      chart.getSize('candle_pane', 'root')?.height ??
      0
    const showHl = !isMultiPane && curMainH >= 340
    const extraTopLegendPx = resolveExtraTopLegendClearancePx(
      paneRef.current.indicators,
      isMultiPane,
      curMainH,
    )
    chart.overrideYAxis({
      paneId: 'candle_pane',
      name: paneRef.current.priceScale,
      gap: computeCandlePaneYAxisGap(curMainH, isMultiPane, showHl, extraTopLegendPx),
    })
    chart.setBarSpace(8)
    chart.scrollToRealTime(0)
    chart.resize()
  }, [isMultiPane])

  const handleAutoFitYAxis = useCallback(() => {
    const chart = chartRef.current
    if (!chart) return
    const curMainH =
      chart.getSize('candle_pane', 'main')?.height ??
      chart.getSize('candle_pane', 'root')?.height ??
      0
    const showHl = !isMultiPane && curMainH >= 340
    const extraTopLegendPx = resolveExtraTopLegendClearancePx(
      paneRef.current.indicators,
      isMultiPane,
      curMainH,
    )
    chart.overrideYAxis({
      paneId: 'candle_pane',
      name: paneRef.current.priceScale,
      gap: computeCandlePaneYAxisGap(curMainH, isMultiPane, showHl, extraTopLegendPx),
    })
    chart.resize()
  }, [isMultiPane])

  const deleteSelectedDrawingById = useCallback(
    (id: string) => {
      const chart = chartRef.current
      if (!chart) return
      const [existing] = chart.getOverlays({ id, groupId: 'user_drawings' })
      if (existing) {
        const snap = overlayToRecord(
          existing,
          paneRef.current.ticker,
          Date.now(),
          paneRef.current.adjustment,
        )
        undoStackRef.current = [...undoStackRef.current.slice(-29), { kind: 'deleted', record: snap }]
        redoStackRef.current = []
      }
      removeUserOverlaysProgrammatically(chart, { id, groupId: 'user_drawings' })
      void api.deleteDrawing(paneRef.current.ticker, id)
      drawingSyncBus.emit({
        kind: 'delete',
        sourceSlotId: paneRef.current.slotId,
        ticker: paneRef.current.ticker,
        id,
      })
      bumpDrawingsVersion()
      setSelectedDrawing(null)
    },
    [bumpDrawingsVersion, removeUserOverlaysProgrammatically],
  )

  const handleUndoDrawing = useCallback(() => {
    const chart = chartRef.current
    const stack = undoStackRef.current
    if (!chart || stack.length === 0) return
    const entry = stack.pop()
    if (!entry) return
    redoStackRef.current = [...redoStackRef.current.slice(-29), entry]

    if (entry.kind === 'created') {
      removeUserOverlaysProgrammatically(chart, { id: entry.record.id, groupId: 'user_drawings' })
      void api.deleteDrawing(paneRef.current.ticker, entry.record.id)
      drawingSyncBus.emit({
        kind: 'delete',
        sourceSlotId: paneRef.current.slotId,
        ticker: paneRef.current.ticker,
        id: entry.record.id,
      })
      bumpDrawingsVersion()
      setSelectedDrawing(null)
      pushToast('info', 'Đã hoàn tác hình vừa vẽ (Ctrl/Cmd+Z)')
    } else if (entry.kind === 'deleted') {
      recreateOverlayFromRecord(entry.record)
      void api.upsertDrawing(entry.record)
      drawingSyncBus.emit({
        kind: 'upsert',
        sourceSlotId: paneRef.current.slotId,
        ticker: paneRef.current.ticker,
        record: entry.record,
      })
      bumpDrawingsVersion()
      pushToast('info', 'Đã khôi phục hình vừa xóa (Ctrl/Cmd+Z)')
    } else if (entry.kind === 'modified') {
      chart.overrideOverlay({
        id: entry.before.id,
        styles: entry.before.styles ?? undefined,
        lock: entry.before.lock,
        points: entry.before.points,
      })
      void api.upsertDrawing(entry.before)
      drawingSyncBus.emit({
        kind: 'upsert',
        sourceSlotId: paneRef.current.slotId,
        ticker: paneRef.current.ticker,
        record: entry.before,
      })
      bumpDrawingsVersion()
      const [restored] = chart.getOverlays({ id: entry.before.id, groupId: 'user_drawings' })
      if (restored) setSelectedDrawing(extractSelectedState(restored))
      pushToast('info', 'Đã hoàn tác chỉnh sửa hình vẽ (Ctrl/Cmd+Z)')
    }
  }, [bumpDrawingsVersion, pushToast, recreateOverlayFromRecord, removeUserOverlaysProgrammatically])

  const handleRedoDrawing = useCallback(() => {
    const chart = chartRef.current
    const stack = redoStackRef.current
    if (!chart || stack.length === 0) return
    const entry = stack.pop()
    if (!entry) return
    undoStackRef.current = [...undoStackRef.current.slice(-29), entry]

    if (entry.kind === 'created') {
      recreateOverlayFromRecord(entry.record)
      void api.upsertDrawing(entry.record)
      drawingSyncBus.emit({
        kind: 'upsert',
        sourceSlotId: paneRef.current.slotId,
        ticker: paneRef.current.ticker,
        record: entry.record,
      })
      bumpDrawingsVersion()
      pushToast('info', 'Đã làm lại hình vẽ (Cmd+Shift+Z)')
    } else if (entry.kind === 'deleted') {
      removeUserOverlaysProgrammatically(chart, { id: entry.record.id, groupId: 'user_drawings' })
      void api.deleteDrawing(paneRef.current.ticker, entry.record.id)
      drawingSyncBus.emit({
        kind: 'delete',
        sourceSlotId: paneRef.current.slotId,
        ticker: paneRef.current.ticker,
        id: entry.record.id,
      })
      bumpDrawingsVersion()
      setSelectedDrawing(null)
      pushToast('info', 'Đã làm lại thao tác xóa (Cmd+Shift+Z)')
    } else if (entry.kind === 'modified') {
      chart.overrideOverlay({
        id: entry.after.id,
        styles: entry.after.styles ?? undefined,
        lock: entry.after.lock,
        points: entry.after.points,
      })
      void api.upsertDrawing(entry.after)
      drawingSyncBus.emit({
        kind: 'upsert',
        sourceSlotId: paneRef.current.slotId,
        ticker: paneRef.current.ticker,
        record: entry.after,
      })
      bumpDrawingsVersion()
      const [restored] = chart.getOverlays({ id: entry.after.id, groupId: 'user_drawings' })
      if (restored) setSelectedDrawing(extractSelectedState(restored))
      pushToast('info', 'Đã làm lại chỉnh sửa hình vẽ (Cmd+Shift+Z)')
    }
  }, [bumpDrawingsVersion, pushToast, recreateOverlayFromRecord, removeUserOverlaysProgrammatically])

  // 1. Mount KLineChart v10 with strict order: register -> init -> setSymbol -> setPeriod -> setDataLoader
  useEffect(() => {
    const el = containerRef.current
    if (!el) return

    registerAllCustomOverlays()
    registerAllCustomIndicators()

    const initialPane = paneRef.current
    const initialStore = useWorkspaceStore.getState()
    const initialTheme = initialStore.theme
    const initialTzMode = initialStore.timezoneMode
    const prec = guessPrecision(
      initialPane.ticker,
      initialStore.quotesMap[initialPane.ticker.toUpperCase()]?.pricePrecision,
    )

    const initH = el.clientHeight || 480
    const initEstCandleH = isMultiPane
      ? Math.max(160, initH - 26)
      : Math.max(170, Math.floor(initH * 0.56))
    const initialShowHighLowMarks = !isMultiPane && initH >= 400
    const initExtraTopLegendPx = resolveExtraTopLegendClearancePx(
      initialPane.indicators,
      isMultiPane,
      initEstCandleH,
    )
    const chart = init(el, {
      timezone: resolveEffectiveTimezone(initialTzMode, initialPane.ticker),
      styles: buildSuperchartsStyles(
        initialTheme,
        initialPane.chartStyle,
        initialPane.showCountdown,
        initialPane.interval === '1h' ? '1H' : initialPane.interval === '4h' ? '4H' : initialPane.interval,
        initialShowHighLowMarks,
      ),
      layout: {
        barSpaceLimit: { min: 2, max: 46 },
        pane: { height: 112, minHeight: 54 },
        yAxis: {
          position: 'right',
          inside: false,
          scrollZoomEnabled: true,
          gap: computeCandlePaneYAxisGap(
            initEstCandleH,
            isMultiPane,
            initialShowHighLowMarks,
            initExtraTopLegendPx,
          ),
        },
      },
      thousandsSeparator: { sign: ',' },
      formatter: {
        formatDate: ({ dateTimeFormat, timestamp, type }) => {
          const rep = useWorkspaceStore.getState().replay
          if (rep?.active && rep.blindDrill?.enabled && !rep.blindDrill.revealed) {
            const list = chartRef.current?.getDataList() ?? []
            let lo = 0
            let hi = list.length - 1
            let idx = -1
            while (lo <= hi) {
              const mid = (lo + hi) >> 1
              const midTs = list[mid]!.timestamp
              if (midTs === timestamp) {
                idx = mid
                break
              }
              if (midTs < timestamp) lo = mid + 1
              else hi = mid - 1
            }
            if (idx < 0) {
              idx = list.findIndex((b) => b.timestamp === timestamp)
            }
            if (idx < 0) return 'ẨN'
            return `Phiên #${idx + 1}`
          }
          const isDailyOrCoarser = ['1D', '1W', '1M'].includes(paneRef.current.interval)
          const parts = dateTimeFormat.formatToParts(new Date(timestamp))
          const get = (k: string) => parts.find((p) => p.type === k)?.value ?? ''
          const y = get('year')
          const m = get('month')
          const d = get('day')
          const hh = get('hour')
          const mm = get('minute')
          // Never show spurious `"07:00"` on 1D/1W/1M crosshair or drawing anchor labels (`BUG-038`)!
          if (isDailyOrCoarser) {
            return type === 'xAxis' ? `${m}-${d}` : `${y}-${m}-${d}`
          }
          return `${y}-${m}-${d} ${hh}:${mm}`
        },
        formatExtendText: ({ data }) => {
          if (!paneRef.current.showCountdown) return ''
          if (replayActiveRef.current) return 'REPLAY'
          return formatBarCountdown(data.timestamp, paneRef.current.interval)
        },
      },
    })

    if (!chart) return
    let disposed = false
    chartRef.current = chart
    // Provide generous right-hand whitespace (~24 bars) for AFC Probability Cone & QMV Ichimoku Future Kumo
    chart.setOffsetRightDistance(215)
    crosshairBus.register(initialPane.slotId, chart)
    timeRangeBus.register(initialPane.slotId, chart)
    // Namespace stream ID by OS window label (`main` vs `chart_*`) so detached windows never cancel main streams (Audit Fix #2).
    let winLabel = 'main'
    if (api.isTauriRuntime()) {
      try {
        winLabel = getCurrentWindow().label || 'main'
      } catch {
        winLabel = 'main'
      }
    }
    const streamId = `stream_${winLabel}_${initialPane.slotId}`

    if (!hasVnindexBenchmarkBars()) {
      void api
        .getBars({ ticker: 'HOSE:VNINDEX', interval: '1D', mode: 'init', limit: FULL_HISTORY_DAILY_BAR_LIMIT })
        .then((benchPage) => {
          if (benchPage.bars.length > 0) {
            setVnindexBenchmarkBars(benchPage.bars)
          }
        })
        .catch(() => {})
    }

    chart.setSymbol({
      ticker: initialPane.ticker,
      pricePrecision: prec.pricePrecision,
      volumePrecision: prec.volumePrecision,
    })
    chart.setPeriod(intervalToKLinePeriod(initialPane.interval))

    chart.setDataLoader({
      getBars: async ({ type, timestamp, callback }) => {
        const cur = paneRef.current
        if (type === 'init') setLoading(true)
        try {
          const queryMode: 'init' | 'forward' | 'backward' =
            type === 'forward' || type === 'backward' ? type : 'init'
          if (queryMode === 'init') {
            const stInit = useWorkspaceStore.getState()
            const threeYearsAgoMs = Date.now() - 3 * 365 * 86_400_000
            const curUpper = cur.ticker.toUpperCase()
            const curSymBare = (curUpper.split(':').pop() ?? curUpper).trim()
            const initScrollCmd =
              stInit.scrollToTimestampCmd &&
              stInit.scrollToTimestampCmd.slotId === cur.slotId &&
              (!stInit.scrollToTimestampCmd.ticker ||
                stInit.scrollToTimestampCmd.ticker.toUpperCase() === curUpper)
                ? stInit.scrollToTimestampCmd
                : null
            const initAutoCamp =
              cur.interval === '1D' &&
              stInit.inspectedAutonomousCampaign &&
              stInit.inspectedAutonomousCampaign.campaign.ticker.toUpperCase() === curUpper
                ? stInit.inspectedAutonomousCampaign
                : null
            const initRealCamp =
              cur.interval === '1D' &&
              stInit.inspectedRealCampaign &&
              stInit.inspectedRealCampaign.symbol.toUpperCase() === curSymBare
                ? stInit.inspectedRealCampaign
                : null
            const autoTargetTs = initAutoCamp
              ? (initAutoCamp.events.find((e) => e.seq === initAutoCamp.focusedSeq)?.timestampMs ??
                  initAutoCamp.campaign.entryTimestampMs)
              : null
            const deepCandidateTs =
              pendingScrollTsRef.current ??
              initScrollCmd?.timestampMs ??
              autoTargetTs ??
              initRealCamp?.entryTimestampMs ??
              null
            if (initScrollCmd && initScrollCmd.nonce !== consumedScrollNonceRef.current) {
              consumedScrollNonceRef.current = initScrollCmd.nonce
              pendingScrollTsRef.current = initScrollCmd.timestampMs
              recordFocusedScrollTarget(cur.ticker, cur.interval, initScrollCmd.timestampMs)
            } else if (pendingScrollTsRef.current === null && deepCandidateTs !== null) {
              pendingScrollTsRef.current = deepCandidateTs
              recordFocusedScrollTarget(cur.ticker, cur.interval, deepCandidateTs)
            } else if (pendingScrollTsRef.current !== null) {
              recordFocusedScrollTarget(cur.ticker, cur.interval, pendingScrollTsRef.current)
            }
            if (
              initAutoCamp ||
              (deepCandidateTs !== null && deepCandidateTs < threeYearsAgoMs)
            ) {
              historyLimitRef.current = Math.max(
                historyLimitRef.current,
                7500,
                initScrollCmd?.requiredHistoryBars ?? 7500,
              )
            } else if (initScrollCmd?.requiredHistoryBars) {
              historyLimitRef.current = Math.max(
                historyLimitRef.current,
                initScrollCmd.requiredHistoryBars,
              )
            }
          }
          const page = await api.getBars({
            ticker: cur.ticker,
            interval: cur.interval,
            mode: queryMode,
            timestamp: timestamp ?? null,
            limit:
              queryMode === 'init'
                ? historyLimitRef.current
                : pendingScrollTsRef.current !== null
                  ? 2500
                  : 400,
            adjustment: cur.adjustment ?? 'splits',
            asOfDate: useWorkspaceStore.getState().yumekoAsOf,
          })
          if (disposed || !chartRef.current) return
          if (queryMode === 'init' || queryMode === 'forward') {
            hasOlderRef.current = Boolean(page.hasOlder)
          }
          // Update VN price band & badge ONLY on `init` loads so scrolling back in history
          // (`forward`) NEVER overwrites today's Ceiling/Reference/Floor band (`BUG-005`)!
          if (queryMode === 'init') {
            setVnBand(page.vnBand)
            setDataSourceBadge(resolveDataSourceBadgeLabel(page.source, page.replayActive))
          }

          let bars: KLineData[] = page.bars
          if (cur.chartStyle === 'heikin_ashi') {
            bars = toHeikinAshi(page.bars)
            if (queryMode === 'init') {
              const last = bars[bars.length - 1]
              const prev = bars[bars.length - 2]
              currentHaBarRef.current = last
                ? { timestamp: last.timestamp, open: last.open, close: last.close }
                : undefined
              prevClosedHaBarRef.current = prev
                ? { timestamp: prev.timestamp, open: prev.open, close: prev.close }
                : undefined
            }
          } else if (queryMode === 'init') {
            currentHaBarRef.current = undefined
            prevClosedHaBarRef.current = undefined
          }

          if (queryMode === 'init') {
            if (cur.interval === '1D' && page.bars.length > 0) {
              const loadedNormAdj = normalizeDrawingAdjustment(cur.adjustment)
              const pairKey = `${cur.ticker.toUpperCase()}|${effectiveCausalAsOfRef.current ?? 'LIVE'}`
              const prevCache =
                drawingSplitPairCacheRef.current.key === pairKey
                  ? drawingSplitPairCacheRef.current
                  : { key: pairKey, adjBars: null, rawBars: null }
              const rawOhlcv = page.bars as unknown as KLineData[]
              drawingSplitPairCacheRef.current = {
                key: pairKey,
                adjBars:
                  loadedNormAdj === 'splits'
                    ? prevCache.adjBars &&
                      (prevCache.adjBars[0]?.timestamp ?? Infinity) < (rawOhlcv[0]?.timestamp ?? Infinity)
                      ? prevCache.adjBars
                      : rawOhlcv
                    : prevCache.adjBars,
                rawBars:
                  loadedNormAdj === 'none'
                    ? prevCache.rawBars &&
                      (prevCache.rawBars[0]?.timestamp ?? Infinity) < (rawOhlcv[0]?.timestamp ?? Infinity)
                      ? prevCache.rawBars
                      : rawOhlcv
                    : prevCache.rawBars,
              }
              setFinSplitPairRev((v) => v + 1)
            }
            const lastRaw = page.bars[page.bars.length - 1]
            lastLiveBarTsRef.current = lastRaw ? lastRaw.timestamp : 0
            if (!page.replayActive && cur.interval === '1D' && lastRaw) {
              const stNow = useWorkspaceStore.getState()
              const prevSnapTs = stNow.quotesMap[cur.ticker]?.timestampMs ?? 0
              const curUpper = cur.ticker.toUpperCase()
              const hasLaggingHoldingBadge = Boolean(
                stNow.realPortfolioOverview?.shield.holdings.some(
                  (h) =>
                    h.candleLagsVnindex &&
                    (h.canonicalTicker.toUpperCase() === curUpper ||
                      curUpper.endsWith(`:${h.symbol.toUpperCase()}`)),
                ),
              )
              if (lastRaw.timestamp > prevSnapTs || hasLaggingHoldingBadge) {
                void stNow.notifySymbolBarsRefreshed([cur.ticker])
              }
            }
          }
          callback(bars, { forward: page.hasOlder, backward: page.hasNewer })

          if (type === 'init') {
            setLoadedBarState({
              key: `${cur.ticker}|${cur.interval}|${cur.adjustment ?? 'splits'}`,
              count: page.bars.length,
            })
            setDataReadyNonce((n) => n + 1)
            // Guarantee post-layout paint & non-blank Y-axis in multi-chart grids (fixes BUG-006!)
            scheduleSafeResize()

            // Synchronize authoritative precision & exchange timezone once per ticker without loops (Audit Fix #3)
            let willResyncPrecision = false
            if (page.symbolInfo && chartRef.current) {
              if (page.symbolInfo.timezone && page.symbolInfo.timezone.includes('/')) {
                symbolTimezoneRef.current = page.symbolInfo.timezone
                const tzMode = useWorkspaceStore.getState().timezoneMode
                if (tzMode === 'auto') {
                  chartRef.current.setTimezone(
                    resolveEffectiveTimezone('auto', cur.ticker, page.symbolInfo.timezone),
                  )
                }
              }
              const realPricePrec = page.symbolInfo.price_precision
              const realVolPrec = page.symbolInfo.volume_precision
              const curSym = chartRef.current.getSymbol()
              if (
                curSym &&
                curSym.ticker === cur.ticker &&
                precisionSyncedTickerRef.current !== cur.ticker &&
                (curSym.pricePrecision !== realPricePrec || curSym.volumePrecision !== realVolPrec)
              ) {
                willResyncPrecision = true
                precisionSyncedTickerRef.current = cur.ticker
                queueMicrotask(() => {
                  if (chartRef.current && paneRef.current.ticker === cur.ticker) {
                    chartRef.current.setSymbol({
                      ticker: cur.ticker,
                      pricePrecision: realPricePrec,
                      volumePrecision: realVolPrec,
                    })
                  }
                })
              } else {
                precisionSyncedTickerRef.current = cur.ticker
              }
            }

            // Scroll to requested historical timestamp ONLY after precision sync stabilizes
            // (keeps `pendingScrollTsRef.current` intact across `willResyncPrecision` pass 1 -> pass 2
            // AND across multi-chunk `hasOlder` / `forward` loads and async `corpEvents` arrival!).
            if (!willResyncPrecision) {
              const focusNow = lastFocusedTargetTsRef.current
              const recentFocusTs =
                focusNow &&
                focusNow.ticker === cur.ticker.trim().toUpperCase() &&
                focusNow.interval === cur.interval &&
                Date.now() - focusNow.setAtMs < 2500
                  ? focusNow.targetTsMs
                  : null
              const targetTs = pendingScrollTsRef.current ?? recentFocusTs
              if (targetTs !== null) {
                if (bars.length > 0 && targetTs < bars[0]!.timestamp && hasOlderRef.current) {
                  pendingScrollTsRef.current = targetTs
                  recordFocusedScrollTarget(cur.ticker, cur.interval, targetTs)
                  if (historyLimitRef.current < 7500) {
                    historyLimitRef.current = 7500
                    queueMicrotask(() => {
                      chartRef.current?.resetData()
                    })
                  } else if (typeof window !== 'undefined') {
                    window.requestAnimationFrame(() => {
                      chartRef.current?.scrollToDataIndex(0, 0)
                    })
                  }
                } else {
                  pendingScrollTsRef.current = null
                  recordFocusedScrollTarget(cur.ticker, cur.interval, targetTs)
                  scrollChartToTimestampCentered(chartRef.current, targetTs, 28)
                  if (typeof window !== 'undefined') {
                    window.requestAnimationFrame(() => {
                      scrollChartToTimestampCentered(chartRef.current, targetTs, 28)
                    })
                  }
                }
              }
            }
          } else if (queryMode === 'forward' && pendingScrollTsRef.current !== null) {
            const targetTs = pendingScrollTsRef.current
            const fullList = chartRef.current?.getDataList() ?? bars
            const oldestLoadedTs =
              fullList.length > 0 ? fullList[0]!.timestamp : Number.POSITIVE_INFINITY
            if (targetTs >= oldestLoadedTs || !hasOlderRef.current) {
              pendingScrollTsRef.current = null
              recordFocusedScrollTarget(cur.ticker, cur.interval, targetTs)
              scrollChartToTimestampCentered(chartRef.current, targetTs, 28)
              if (typeof window !== 'undefined') {
                window.requestAnimationFrame(() => {
                  scrollChartToTimestampCentered(chartRef.current, targetTs, 28)
                })
              }
            } else {
              recordFocusedScrollTarget(cur.ticker, cur.interval, targetTs)
              if (typeof window !== 'undefined') {
                window.requestAnimationFrame(() => {
                  chartRef.current?.scrollToDataIndex(0, 0)
                })
              }
            }
          }
        } catch {
          if (type === 'init') {
            setLoadedBarState({
              key: `${cur.ticker}|${cur.interval}|${cur.adjustment ?? 'splits'}`,
              count: 0,
            })
          }
          callback([], { forward: false, backward: false })
        } finally {
          if (type === 'init') setLoading(false)
        }
      },
      subscribeBar: ({ callback }) => {
        if (disposed) return
        subscribeCallbackRef.current = callback
        const cur = paneRef.current
        if (replayActiveRef.current) return
        void api.subscribeBars(
          streamId,
          cur.ticker,
          cur.interval,
          (payload) => {
            if (payload.ticker !== paneRef.current.ticker || payload.interval !== paneRef.current.interval) {
              return
            }
            if (replayActiveRef.current) return
            let bar: KLineData = payload.bar
            if (paneRef.current.chartStyle === 'heikin_ashi') {
              // Keep `HA_Open` locked to `prevClosedHaBarRef` on intra-bar ticks (`BUG-015`)!
              const curHa = currentHaBarRef.current
              if (curHa && bar.timestamp > curHa.timestamp) {
                prevClosedHaBarRef.current = curHa
              }
              const [ha] = toHeikinAshi([bar], prevClosedHaBarRef.current)
              if (ha) {
                bar = ha
                currentHaBarRef.current = { timestamp: ha.timestamp, open: ha.open, close: ha.close }
              }
            }
            callback(bar)
            setLoadedBarState((prev) =>
              prev && prev.count === 0 ? { ...prev, count: 1 } : prev,
            )
            const isNewBar = payload.bar.timestamp > lastLiveBarTsRef.current
            if (payload.bar.timestamp > lastLiveBarTsRef.current) {
              lastLiveBarTsRef.current = payload.bar.timestamp
            }
            emitLiveBarPulse({
              slotId: paneRef.current.slotId,
              ticker: payload.ticker,
              interval: paneRef.current.interval,
              timestamp: payload.bar.timestamp,
              close: payload.bar.close,
              isNewBar,
            })
            if (bar.timestamp > lastLiveAlertTsRef.current) {
              lastLiveAlertTsRef.current = bar.timestamp
              void checkLiveBarAlerts(payload.ticker, paneRef.current.interval)
            }
          },
          cur.adjustment ?? 'splits',
        )
      },
      unsubscribeBar: () => {
        subscribeCallbackRef.current = null
        void api.unsubscribeBars(streamId)
      },
    })

    // Zero-React-re-render Crosshair sync via CrosshairBus (`BUG-004` fixed for klinecharts@10.1.1!):
    // `klinecharts@10.1.1` emits raw `{ x, y, paneId }` without `kLineData`, so resolve timestamp via `convertFromPixel`.
    chart.subscribeAction('onCrosshairChange', (data) => {
      if (crosshairBus.isSuppressed(paneRef.current.slotId)) return
      const payload = data as { x?: number; y?: number; kLineData?: KLineData } | null
      if (!payload) {
        crosshairBus.publish(paneRef.current.slotId, null)
        return
      }
      let ts: number | null = payload.kLineData?.timestamp ?? null
      if (ts === null && typeof payload.x === 'number' && Number.isFinite(payload.x)) {
        const conv = chart.convertFromPixel([{ x: payload.x }], { paneId: 'candle_pane' })
        const pt = Array.isArray(conv) ? conv[0] : conv
        if (typeof pt?.timestamp === 'number' && Number.isFinite(pt.timestamp)) {
          ts = pt.timestamp
        } else if (typeof pt?.dataIndex === 'number' && Number.isFinite(pt.dataIndex)) {
          const list = chart.getDataList()
          const idx = Math.max(0, Math.min(list.length - 1, Math.round(pt.dataIndex)))
          ts = list[idx]?.timestamp ?? null
        }
      }
      crosshairBus.publish(paneRef.current.slotId, ts)
    })

    // Zero-React-re-render Time-Range & Zoom (`barSpace`) sync (`Sync Date Range`, Audit Fix #2)
    chart.subscribeAction('onVisibleRangeChange', () => {
      if (timeRangeBus.isSuppressed(paneRef.current.slotId)) return
      const range = chart.getVisibleRange()
      const list = chart.getDataList()
      if (!list.length) return
      const midIdx = Math.max(0, Math.min(list.length - 1, Math.floor((range.from + range.to) / 2)))
      const midTs = list[midIdx]?.timestamp
      if (typeof midTs === 'number' && Number.isFinite(midTs)) {
        const barSpace = chart.getBarSpace()?.bar ?? null
        timeRangeBus.publish(paneRef.current.slotId, midTs, barSpace)
      }
    })

    // On-chart TradingView Study Legend Action Buttons (👁 Hide / ⚙ Settings / ✕ Delete) (fixes BUG-010!)
    chart.subscribeAction('onIndicatorTooltipFeatureClick', (data) => {
      const payload = data as {
        paneId?: string
        indicator?: { id?: string; name?: string }
        feature?: { id?: string }
      } | null
      const featureId = payload?.feature?.id
      const klineIndId = payload?.indicator?.id
      if (!featureId || !klineIndId) return

      const currentPane = paneRef.current
      const spec =
        currentPane.indicators.find((i) => i.id === klineIndId) ??
        currentPane.indicators.find((i) => i.name === payload?.indicator?.name)
      if (!spec) return

      if (featureId === 'toggle_visible') {
        updateIndicatorInActivePane(spec.id, { visible: !spec.visible }, currentPane.slotId)
      } else if (featureId === 'settings') {
        // KLineChart v10 dispatches feature clicks on `mouseDownEvent`; defer opening the
        // native `<dialog closedby="any">` until after `pointerup`/`click` finishes so the
        // same mouse-up outside the centered dialog never triggers light-dismiss.
        let opened = false
        const openDeferred = () => {
          if (opened) return
          opened = true
          window.setTimeout(() => {
            openIndicatorSettings(currentPane.slotId, spec.id)
          }, 0)
        }
        window.addEventListener('pointerup', openDeferred, { once: true })
        window.setTimeout(openDeferred, 180)
      } else if (featureId === 'remove') {
        removeIndicatorFromActivePane(spec.id, currentPane.slotId)
      }
    })

    // Causal Bar Replay fallback click handler (fixed KLineChart v10 `data.current.timestamp`, BUG-014!)
    chart.subscribeAction('onCandleBarClick', (data) => {
      if (!isActiveRef.current || !replaySelectingCutRef.current) return
      const payload = data as {
        data?: { current?: KLineData; timestamp?: number }
      } | null
      const ts = payload?.data?.current?.timestamp ?? payload?.data?.timestamp
      if (typeof ts === 'number') {
        if (replayActiveRef.current) {
          void jumpReplay(ts)
        } else {
          void startReplay(ts)
        }
      }
    })

    // Persist user-dragged sub-pane splitter heights (`onPaneDrag`) without clobbering collapsed/maximized modes
    chart.subscribeAction('onPaneDrag', () => {
      syncCandlePaneAnchor()
      if (paneDragSaveTimerRef.current !== null && typeof window !== 'undefined') {
        window.clearTimeout(paneDragSaveTimerRef.current)
      }
      if (typeof window !== 'undefined') {
        paneDragSaveTimerRef.current = window.setTimeout(() => {
          paneDragSaveTimerRef.current = null
          const c = chartRef.current
          if (!c || typeof c.getSize !== 'function') return
          const curP = paneRef.current
          if (curP.maximizedPaneId) return
          for (const spec of curP.indicators) {
            if (spec.isMain || spec.collapsed || spec.visible === false) continue
            const tracked = createdIndicatorIdsRef.current.get(spec.id)
            if (!tracked) continue
            const liveSz = c.getSize(tracked.paneId, 'root')
            if (liveSz && liveSz.height >= 34) {
              useWorkspaceStore
                .getState()
                .setSubPaneCustomHeight(curP.slotId, spec.id, Math.round(liveSz.height))
            }
          }
        }, 140)
      }
    })

    // Post-mount safe measurement so 2nd/3rd/4th panes never stay blank at 0x0
    scheduleSafeResize()

    const ro = new ResizeObserver((entries) => {
      const entry = entries[0]
      if (!entry) return
      const { width, height } = entry.contentRect
      if (width > 10 && height > 10) {
        setContainerHeightPx(Math.round(height))
        chartRef.current?.resize()
        syncCandlePaneAnchor()
      }
    })
    ro.observe(el)

    const candleMainDom =
      typeof chart.getDom === 'function' ? chart.getDom('candle_pane', 'main') : null
    const candlePaneRo = candleMainDom
      ? new ResizeObserver(() => {
          syncCandlePaneAnchor()
        })
      : null
    if (candlePaneRo && candleMainDom) {
      candlePaneRo.observe(candleMainDom)
    }

    let userDragStartX: number | null = null
    const onUserPointerDown = (ev: PointerEvent) => {
      if (ev.button === 0) {
        userDragStartX = ev.clientX
      }
    }
    const onUserPointerMove = (ev: PointerEvent) => {
      if (userDragStartX !== null && (ev.buttons & 1) === 1) {
        if (Math.abs(ev.clientX - userDragStartX) > 6) {
          lastFocusedTargetTsRef.current = null
          pendingScrollTsRef.current = null
          userDragStartX = null
        }
      }
    }
    const onUserPointerUp = () => {
      userDragStartX = null
    }
    const onUserWheel = (ev: WheelEvent) => {
      if (Math.abs(ev.deltaX) > 1 || Math.abs(ev.deltaY) > 1) {
        lastFocusedTargetTsRef.current = null
        pendingScrollTsRef.current = null
      }
    }
    el.addEventListener('pointerdown', onUserPointerDown, { passive: true })
    el.addEventListener('pointermove', onUserPointerMove, { passive: true })
    el.addEventListener('pointerup', onUserPointerUp, { passive: true })
    el.addEventListener('wheel', onUserWheel, { passive: true })

    return () => {
      disposed = true
      el.removeEventListener('pointerdown', onUserPointerDown)
      el.removeEventListener('pointermove', onUserPointerMove)
      el.removeEventListener('pointerup', onUserPointerUp)
      el.removeEventListener('wheel', onUserWheel)
      if (paneDragSaveTimerRef.current !== null && typeof window !== 'undefined') {
        window.clearTimeout(paneDragSaveTimerRef.current)
        paneDragSaveTimerRef.current = null
      }
      if (chart.id) {
        clearChartAdjKeepOutRightPx(chart.id)
      }
      ro.disconnect()
      candlePaneRo?.disconnect()
      crosshairBus.unregister(initialPane.slotId)
      timeRangeBus.unregister(initialPane.slotId)
      void api.unsubscribeBars(streamId)
      subscribeCallbackRef.current = null
      createdIndicatorIdsRef.current.clear()
      dispose(el)
      chartRef.current = null
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  // 2. React to symbol, interval, or adjustment (`ADJ`/`RAW`) changes
  const curAdj = pane.adjustment ?? 'splits'
  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return
    const prev = appliedPaneRef.current
    const tickerChanged = prev.ticker !== pane.ticker
    const intervalChanged = prev.interval !== pane.interval
    const adjChanged = prev.adjustment !== curAdj
    if (!tickerChanged && !intervalChanged && !adjChanged) return

    appliedPaneRef.current = { ticker: pane.ticker, interval: pane.interval, adjustment: curAdj }
    const ws = useWorkspaceStore.getState()
    const scrollCmd = ws.scrollToTimestampCmd
    const autoInsp = ws.inspectedAutonomousCampaign
    const matchingScrollCmd =
      scrollCmd &&
      scrollCmd.nonce !== consumedScrollNonceRef.current &&
      scrollCmd.slotId === pane.slotId &&
      (!scrollCmd.ticker || scrollCmd.ticker.toUpperCase() === pane.ticker.toUpperCase())
        ? scrollCmd
        : null
    const matchingAutoInsp =
      autoInsp && autoInsp.campaign.ticker.toUpperCase() === pane.ticker.toUpperCase() && pane.interval === '1D'
        ? autoInsp
        : null
    const paneBareUpper = (pane.ticker.split(':').pop() ?? pane.ticker).trim().toUpperCase()
    const matchingRealInsp =
      ws.inspectedRealCampaign &&
      ws.inspectedRealCampaign.symbol.toUpperCase() === paneBareUpper &&
      pane.interval === '1D'
        ? ws.inspectedRealCampaign
        : null
    const threeYearsAgoMs = Date.now() - 3 * 365 * 86_400_000

    const baseIntervalLimit = resolveInitialBarLimitForInterval(pane.interval)
    if (matchingScrollCmd) {
      consumedScrollNonceRef.current = matchingScrollCmd.nonce
      const minDeep = matchingScrollCmd.timestampMs < threeYearsAgoMs ? 7500 : baseIntervalLimit
      historyLimitRef.current = Math.max(minDeep, matchingScrollCmd.requiredHistoryBars ?? 7500)
      pendingScrollTsRef.current = matchingScrollCmd.timestampMs
      recordFocusedScrollTarget(pane.ticker, pane.interval, matchingScrollCmd.timestampMs)
    } else if (matchingAutoInsp) {
      historyLimitRef.current = 7500
      const focusedEv = matchingAutoInsp.events.find((e) => e.seq === matchingAutoInsp.focusedSeq)
      const autoTs = focusedEv?.timestampMs ?? matchingAutoInsp.campaign.entryTimestampMs
      pendingScrollTsRef.current = autoTs
      recordFocusedScrollTarget(pane.ticker, pane.interval, autoTs)
    } else if (matchingRealInsp) {
      historyLimitRef.current = Math.max(
        baseIntervalLimit,
        matchingRealInsp.entryTimestampMs < threeYearsAgoMs ? 7500 : 1800,
      )
      pendingScrollTsRef.current = matchingRealInsp.entryTimestampMs
      recordFocusedScrollTarget(pane.ticker, pane.interval, matchingRealInsp.entryTimestampMs)
    } else if (!adjChanged || tickerChanged || intervalChanged) {
      historyLimitRef.current = baseIntervalLimit
      pendingScrollTsRef.current = null
      lastFocusedTargetTsRef.current = null
    }

    if (tickerChanged) {
      precisionSyncedTickerRef.current = null
      symbolTimezoneRef.current = null
      setActiveCorpEvent(null)
      setSelectedDrawing(null)
      undoStackRef.current = []
      redoStackRef.current = []
      const stNow = useWorkspaceStore.getState()
      const prec = guessPrecision(
        pane.ticker,
        stNow.quotesMap[pane.ticker.toUpperCase()]?.pricePrecision,
      )
      chart.setTimezone(resolveEffectiveTimezone(stNow.timezoneMode, pane.ticker))
      chart.setSymbol({
        ticker: pane.ticker,
        pricePrecision: prec.pricePrecision,
        volumePrecision: prec.volumePrecision,
      })
    }
    if (intervalChanged) {
      chart.setPeriod(intervalToKLinePeriod(pane.interval))
    }
    if (adjChanged && !tickerChanged && !intervalChanged) {
      chart.resetData()
    }
  }, [pane.ticker, pane.interval, curAdj])

  // 2b. React to manual Timezone switcher (`Auto` -> `Asia/Ho_Chi_Minh` -> `Etc/UTC`, Audit Fix #3)
  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return
    chart.setTimezone(resolveEffectiveTimezone(timezoneMode, pane.ticker, symbolTimezoneRef.current))
  }, [timezoneMode, pane.ticker])

  // 2c. Live 1-second Bar Countdown repaint timer (`BUG-024`)
  // Uses `UpdateLevel.Drawer = 3` on `candle_pane` so the Y-axis last-price countdown badge redraws every second.
  useEffect(() => {
    if (!pane.showCountdown || isThisPaneReplaying) return
    const timer = window.setInterval(() => {
      const chart = chartRef.current as
        | (Chart & { updatePane?: (level?: number, paneId?: string) => void })
        | null
      if (!chart) return
      if (typeof chart.updatePane === 'function') {
        chart.updatePane(3, 'candle_pane')
      }
    }, 1000)
    return () => window.clearInterval(timer)
  }, [pane.showCountdown, isThisPaneReplaying])

  const dataStatusTotalBars = useWorkspaceStore((s) => s.dataStatus?.stats.total_bars ?? 0)
  const prevTotalBarsRef = useRef<number>(dataStatusTotalBars)
  useEffect(() => {
    if (prevTotalBarsRef.current !== dataStatusTotalBars) {
      prevTotalBarsRef.current = dataStatusTotalBars
      clearAfcForecastCache()
      const chart = chartRef.current as
        | (Chart & { updatePane?: (level?: number, paneId?: string) => void })
        | null
      chart?.updatePane?.(3, 'candle_pane')
    }
  }, [dataStatusTotalBars])

  // 2d. Reload bars whenever Yumeko Point-in-Time `as_of` lock changes (Decision #3)
  const prevYumekoAsOfRef = useRef<string | null>(yumekoAsOf)
  useEffect(() => {
    if (prevYumekoAsOfRef.current === yumekoAsOf) return
    prevYumekoAsOfRef.current = yumekoAsOf
    chartRef.current?.resetData()
  }, [yumekoAsOf])

  // 2e. Reload active chart & VNINDEX benchmark bars after 1-click `"Đồng Bộ Chốt Phiên 15:05"`
  const prevEodNonceRef = useRef<number>(eodSyncCompletedNonce)
  useEffect(() => {
    if (prevEodNonceRef.current === eodSyncCompletedNonce) return
    prevEodNonceRef.current = eodSyncCompletedNonce
    if (replayActiveRef.current) return
    clearAfcForecastCache()
    void api
      .getBars({ ticker: 'HOSE:VNINDEX', interval: '1D', mode: 'init', limit: FULL_HISTORY_DAILY_BAR_LIMIT })
      .then((benchPage) => {
        if (benchPage.bars.length > 0) {
          setVnindexBenchmarkBars(benchPage.bars)
        }
      })
      .catch(() => {})
    chartRef.current?.resetData()
  }, [eodSyncCompletedNonce])

  // 3. React to theme, chart style, Heikin-Ashi, interval label, and countdown toggle
  const showHighLowPriceMarks =
    !isMultiPane &&
    (candlePaneAnchor.candleHeightPx > 0
      ? candlePaneAnchor.candleHeightPx >= 340
      : containerHeightPx >= 400)
  const prevStyleRef = useRef(pane.chartStyle)
  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return
    const ivLabel = pane.interval === '1h' ? '1H' : pane.interval === '4h' ? '4H' : pane.interval
    chart.setStyles(
      buildSuperchartsStyles(
        theme,
        pane.chartStyle,
        pane.showCountdown,
        ivLabel,
        showHighLowPriceMarks,
      ),
    )
    const toggledHeikin =
      (prevStyleRef.current === 'heikin_ashi') !== (pane.chartStyle === 'heikin_ashi')
    prevStyleRef.current = pane.chartStyle
    if (toggledHeikin) {
      chart.resetData()
    }
  }, [theme, pane.chartStyle, pane.showCountdown, pane.interval, showHighLowPriceMarks])

  const effCandleHeightForLegend =
    candlePaneAnchor.candleHeightPx > 0 ? candlePaneAnchor.candleHeightPx : 320
  const dynamicExtraTopLegendClearancePx = resolveExtraTopLegendClearancePx(
    pane.indicators,
    isMultiPane,
    effCandleHeightForLegend,
  )

  // 4. React to Y-axis scale mode (Normal / % / Logarithm) & measured `candleHeightPx` gap clearance
  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return
    const subPaneIsMaximized = Boolean(
      pane.maximizedPaneId && pane.maximizedPaneId !== 'candle_pane',
    )
    chart.overrideYAxis({
      paneId: 'candle_pane',
      name: pane.priceScale,
      // When a sub-pane is maximized, `candle_pane` has `height = 0` inside `klinecharts._layout()`;
      // keep `gap < 1` so `YAxisImp.calcRange` never divides pixel gap by `height = 0` (`Infinity`)!
      gap: subPaneIsMaximized
        ? { top: 0.12, bottom: 0.08 }
        : computeCandlePaneYAxisGap(
            candlePaneAnchor.candleHeightPx,
            isMultiPane,
            showHighLowPriceMarks,
            dynamicExtraTopLegendClearancePx,
          ),
    })
  }, [
    pane.priceScale,
    pane.maximizedPaneId,
    candlePaneAnchor.candleHeightPx,
    isMultiPane,
    showHighLowPriceMarks,
    dynamicExtraTopLegendClearancePx,
  ])

  const fallbackSlotGearbox = useMemo(
    () =>
      deriveFailClosedFallbackSlotGearbox(
        companionRoutineStatus,
        yumekoContext,
        effectiveCausalAsOf,
      ),
    [companionRoutineStatus, yumekoContext, effectiveCausalAsOf],
  )

  // Latch `replayCursorMs` during active auto-play (`[P1-13]`, matching `latchedPlayingCausalAsOfRef`) so `20x`
  // Replay ticks never trigger `overrideIndicator` / full `4,519`-bar recalculation on every 50ms step,
  // while syncing immediately on cut, pause, or manual step!
  const rawReplayCursorMs = isThisPaneReplaying ? (replay?.cutoffTimestampMs ?? null) : null
  const latchedReplayCursorMsRef = useRef<number | null>(rawReplayCursorMs)
  if (!isThisPaneReplaying || !replayPlaying || latchedReplayCursorMsRef.current === null) {
    latchedReplayCursorMsRef.current = rawReplayCursorMs
  }
  const effectiveReplayCursorMs =
    isThisPaneReplaying && replayPlaying ? latchedReplayCursorMsRef.current : rawReplayCursorMs

  const isBlindPaneForIndicators = Boolean(
    (isThisPaneReplaying && replay?.blindDrill?.enabled && !replay.blindDrill.revealed) ||
      pane.ticker.startsWith('MÃ ẨN'),
  )
  const paneBareSymForIndicators = (
    pane.ticker.includes(':') ? pane.ticker.split(':').pop()! : pane.ticker
  )
    .trim()
    .toUpperCase()
  const isHistoricalPitBeforeWorkspace = Boolean(
    yumekoAsOf &&
      realPortfolioOverview?.workspace?.asOf &&
      yumekoAsOf < realPortfolioOverview.workspace.asOf,
  )
  const hasBrokerPosOrPendingOrder = Boolean(
    replay?.active &&
      broker &&
      broker.ticker.toUpperCase() === pane.ticker.toUpperCase() &&
      (Boolean(broker.openPosition) ||
        broker.orders.some((o) => o.order.status === 'Pending')),
  )
  const hasRealHolding = Boolean(
    !isBlindPaneForIndicators &&
      !isHistoricalPitBeforeWorkspace &&
      realPortfolioOverview?.shield.holdings.some(
        (h) => h.symbol.toUpperCase() === paneBareSymForIndicators && h.quantity > 0,
      ),
  )
  const hasOpenTradePlan = Boolean(
    tradePlannerOpen &&
      tradePlannerDraft?.ticker &&
      tradePlannerDraft.ticker.toUpperCase() === pane.ticker.toUpperCase(),
  )
  const hasActivePositionOrPlan =
    hasBrokerPosOrPendingOrder || hasRealHolding || hasOpenTradePlan

  // 5. Reconcile active indicators & sub-pane window lifecycle on this chart pane
  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return

    const isBlindPane = isBlindPaneForIndicators

    if (!isBlindPane && pane.ticker && isVietnamTicker(pane.ticker)) {
      ensureQmvFallbackSlotGearbox(pane.ticker, fallbackSlotGearbox, effectiveCausalAsOf)
    }

    const liveContainerH =
      containerRef.current?.clientHeight && containerRef.current.clientHeight > 40
        ? containerRef.current.clientHeight
        : containerHeightPx

    const mountableIndicators = filterMountablePaneIndicators({
      indicators: pane.indicators,
      isBlindPane,
      isMultiPane,
      containerHeight: liveContainerH,
      maximizedPaneId: pane.maximizedPaneId,
      focusedSubPaneSpecId,
    })
    const desiredMap = new Map(mountableIndicators.map((ind) => [ind.id, ind]))
    const activeMap = createdIndicatorIdsRef.current

    for (const [specId, tracked] of Array.from(activeMap.entries())) {
      if (!desiredMap.has(specId)) {
        chart.removeIndicator({ id: tracked.klineId, paneId: tracked.paneId })
        activeMap.delete(specId)
      }
    }
    // Sweep any orphan KLineChart sub-pane indicators not present in `activeMap` (`BUG-V32-018`)
    const trackedKlineIds = new Set(Array.from(activeMap.values()).map((v) => v.klineId))
    for (const liveInd of chart.getIndicators()) {
      if (
        liveInd.paneId !== 'candle_pane' &&
        !trackedKlineIds.has(liveInd.id) &&
        !desiredMap.has(liveInd.id)
      ) {
        chart.removeIndicator({ id: liveInd.id, paneId: liveInd.paneId })
      }
    }

    const replayCursorMs = effectiveReplayCursorMs

    // Compute proportional height & auto-collapse budget BEFORE creating/overriding indicators so
    // `22px` collapsed sub-panes (`collapsed: true`) suppress built-in curves/bars & legends cleanly!
    const desiredSubSpecs = mountableIndicators.filter((ind) => !ind.isMain)
    const budget = computeSubPaneHeightBudget({
      containerHeight: liveContainerH,
      isMultiPane,
      preferredOpenSpecId: focusedSubPaneSpecId,
      subSpecs: desiredSubSpecs,
    })
    openSubPaneSlotsRef.current = budget.openSlotsCount
    const validMaxPaneId = resolveValidMaximizedPaneId(pane.maximizedPaneId, desiredSubSpecs)
    const normalizedAdjMode = normalizeDrawingAdjustment(pane.adjustment)
    const activePairKey = `${pane.ticker.toUpperCase()}|${effectiveCausalAsOf ?? 'LIVE'}`
    const cachedSplitPairForFin =
      drawingSplitPairCacheRef.current.key === activePairKey
        ? drawingSplitPairCacheRef.current
        : null
    const expectedLoadedPrefix = `${pane.ticker.toUpperCase()}|${pane.interval.toUpperCase()}|`
    const loadedParts = loadedBarState?.key ? loadedBarState.key.split('|') : null
    const liveBarsBelongToCurrentPane = Boolean(
      loadedBarState?.key &&
        loadedBarState.key.toUpperCase().startsWith(expectedLoadedPrefix) &&
        normalizeDrawingAdjustment(loadedParts?.[2]) === normalizedAdjMode,
    )
    const liveChartBars = liveBarsBelongToCurrentPane ? chart.getDataList() : []
    const finAdj1DBars =
      cachedSplitPairForFin?.adjBars ??
      (pane.interval === '1D' &&
      normalizedAdjMode === 'splits' &&
      pane.chartStyle !== 'heikin_ashi' &&
      liveChartBars.length > 0
        ? liveChartBars
        : null)
    const finRaw1DBars =
      cachedSplitPairForFin?.rawBars ??
      (pane.interval === '1D' &&
      normalizedAdjMode === 'none' &&
      pane.chartStyle !== 'heikin_ashi' &&
      liveChartBars.length > 0
        ? liveChartBars
        : null)

    for (const spec of mountableIndicators) {
      const mergedStyles = {
        ...(spec.styles ?? {}),
        tooltip: {
          features: buildIndicatorTooltipFeatures(theme, spec.visible),
        },
      }
      const builtinTooltipOverride = !isCustomRegisteredIndicatorName(spec.name)
        ? {
            createTooltipDataSource: ({
              chart: c,
              indicator,
            }: {
              chart: Chart
              indicator: Indicator<unknown>
            }) => {
              const features =
                (indicator.styles as { tooltip?: { features?: unknown[] } } | null)?.tooltip
                  ?.features ?? []
              const sz =
                !spec.isMain && typeof c?.getSize === 'function'
                  ? c.getSize(indicator.paneId, 'main')
                  : null
              if (
                !spec.isMain &&
                (indicator.visible === false ||
                  (sz != null && (sz.height <= 28 || sz.width < 560)))
              ) {
                return { legends: [], features } as unknown as IndicatorTooltipData
              }
              return { features } as unknown as IndicatorTooltipData
            },
          }
        : {}
      const budgetEntry = !spec.isMain ? budget.heightsBySpecId.get(spec.id) : undefined
      const isSubCollapsedForRender =
        !spec.isMain &&
        validMaxPaneId !== `pane_${spec.id}` &&
        (Boolean(budgetEntry?.collapsed) || Boolean(spec.collapsed) || spec.visible === false)
      const effectiveKlineVisible = spec.visible !== false && !isSubCollapsedForRender
      const { extendData, signature } = buildPaneIndicatorExtendDataAndSignature({
        spec,
        ticker: pane.ticker,
        interval: pane.interval,
        curAdj,
        theme,
        isMultiPane,
        isBlindPane,
        replayCursorMs,
        effectiveAsOf: effectiveCausalAsOf,
        hasActivePositionOrPlan,
        fallbackSlotGearbox,
        yumekoSeriesVersion,
        paneQmvNonce,
        fundamentalsVersion,
        effectiveKlineVisible,
        adjustmentMode: normalizedAdjMode,
        finAdj1DBars,
        finRaw1DBars,
        corpEvents,
      })
      const existing = activeMap.get(spec.id)
      if (!existing) {
        const targetPaneId = spec.isMain ? 'candle_pane' : `pane_${spec.id}`
        const klineId = chart.createIndicator(
          {
            id: spec.id,
            name: spec.name,
            paneId: targetPaneId,
            calcParams: spec.calcParams,
            visible: effectiveKlineVisible,
            extendData,
            styles: mergedStyles as Record<string, unknown>,
            ...builtinTooltipOverride,
          },
          spec.isMain,
        )
        if (klineId) {
          activeMap.set(spec.id, { klineId, paneId: targetPaneId, signature })
        }
      } else if (existing.signature !== signature) {
        chart.overrideIndicator({
          id: existing.klineId,
          name: spec.name,
          paneId: existing.paneId,
          calcParams: spec.calcParams,
          visible: effectiveKlineVisible,
          extendData,
          styles: mergedStyles as Record<string, unknown>,
          ...builtinTooltipOverride,
        })
        activeMap.set(spec.id, { ...existing, signature })
      }
    }

    // Reconcile native `klinecharts@10.1.1` pane window states, deterministic ordering, and proportional height budget
    const mountedSubSpecs = mountableIndicators.filter(
      (ind) => !ind.isMain && activeMap.has(ind.id),
    )

    const subPaneMaximizedActive = Boolean(validMaxPaneId && validMaxPaneId !== 'candle_pane')
    const effEstCandleH =
      validMaxPaneId === 'candle_pane' ? liveContainerH - 26 : budget.estimatedCandleHeightPx
    chart.setPaneOptions({
      id: 'candle_pane',
      order: 0,
      minHeight: subPaneMaximizedActive
        ? 0
        : Math.min(budget.minCandleHeightPx, Math.max(80, Math.floor(liveContainerH * 0.52))),
      state: validMaxPaneId === 'candle_pane' ? 'maximize' : 'normal',
    })
    chart.overrideYAxis({
      paneId: 'candle_pane',
      name: pane.priceScale,
      // Never pass pixel-unit `gap >= 1` to `candle_pane` while hidden (`height = 0`) under a maximized sub-pane!
      gap: subPaneMaximizedActive
        ? { top: 0.12, bottom: 0.08 }
        : computeCandlePaneYAxisGap(
            effEstCandleH,
            isMultiPane,
            !isMultiPane && effEstCandleH >= 340,
            resolveExtraTopLegendClearancePx(pane.indicators, isMultiPane, effEstCandleH),
          ),
    })

    mountedSubSpecs.forEach((spec, subIdx) => {
      const tracked = activeMap.get(spec.id)
      if (!tracked) return
      const targetPaneId = tracked.paneId
      const entry = budget.heightsBySpecId.get(spec.id)
      const isMax = validMaxPaneId === targetPaneId
      const isHiddenBehindAnotherMaximizedPane = Boolean(validMaxPaneId && !isMax)
      const isCollapsed =
        !isMax &&
        !isHiddenBehindAnotherMaximizedPane &&
        (Boolean(entry?.collapsed) || Boolean(spec.collapsed) || spec.visible === false)
      const order = (subIdx + 1) * 10

      if (isMax) {
        const maxPaneH = Math.max(220, liveContainerH - 26)
        chart.setPaneOptions({
          id: targetPaneId,
          order,
          minHeight: 34,
          state: 'maximize',
          dragEnabled: false,
        })
        chart.overrideYAxis({
          paneId: targetPaneId,
          gap: computeSubPaneYAxisGap(maxPaneH, spec.name === 'SUMI_V4_FLOW_PULSE'),
          createTicks: ({ defaultTicks }) => defaultTicks,
        })
        const yDom =
          typeof chart.getDom === 'function' ? chart.getDom(targetPaneId, 'yAxis') : null
        if (yDom) yDom.style.visibility = 'visible'
        appliedSubPaneGapHeightsRef.current.delete(targetPaneId)
      } else if (isHiddenBehindAnotherMaximizedPane) {
        // Another pane (`candle_pane` or sibling sub-pane) is maximized (`height = 0` on this pane):
        // MUST use dimensionless `gap < 1` so `klinecharts` `YAxisImp.calcRange` never divides `gap / 0`!
        chart.setPaneOptions({
          id: targetPaneId,
          order,
          minHeight: 0,
          state: 'normal',
          dragEnabled: false,
        })
        chart.overrideYAxis({
          paneId: targetPaneId,
          gap: { top: 0.1, bottom: 0.1 },
          createTicks: () => [],
        })
        const yDom =
          typeof chart.getDom === 'function' ? chart.getDom(targetPaneId, 'yAxis') : null
        if (yDom) yDom.style.visibility = 'hidden'
        appliedSubPaneGapHeightsRef.current.delete(targetPaneId)
      } else if (isCollapsed) {
        chart.setPaneOptions({
          id: targetPaneId,
          order,
          minHeight: 22,
          height: 22,
          state: 'minimize',
          dragEnabled: false,
        })
        chart.overrideYAxis({
          paneId: targetPaneId,
          gap: { top: 0.1, bottom: 0.1 },
          createTicks: () => [],
        })
        const yDom =
          typeof chart.getDom === 'function' ? chart.getDom(targetPaneId, 'yAxis') : null
        if (yDom) yDom.style.visibility = 'hidden'
        appliedSubPaneGapHeightsRef.current.delete(targetPaneId)
      } else {
        const normalH = entry?.heightPx ?? (isMultiPane ? 52 : 84)
        chart.setPaneOptions({
          id: targetPaneId,
          order,
          minHeight: entry?.minHeightPx ?? Math.min(34, normalH),
          height: normalH,
          state: 'normal',
          dragEnabled: true,
        })
        chart.overrideYAxis({
          paneId: targetPaneId,
          gap: computeSubPaneYAxisGap(normalH, spec.name === 'SUMI_V4_FLOW_PULSE'),
          createTicks: ({ defaultTicks }) => defaultTicks,
        })
        const yDom =
          typeof chart.getDom === 'function' ? chart.getDom(targetPaneId, 'yAxis') : null
        if (yDom) yDom.style.visibility = 'visible'
        const isFlow = spec.name === 'SUMI_V4_FLOW_PULSE'
        appliedSubPaneGapHeightsRef.current.set(targetPaneId, `${normalH}:${isFlow ? 1 : 0}`)
      }
    })

    queueMicrotask(() => {
      syncCandlePaneAnchor()
      const c = chartRef.current
      if (!c || typeof c.getSize !== 'function') return
      if (paneRef.current.maximizedPaneId && paneRef.current.maximizedPaneId !== 'candle_pane') {
        return
      }
      const liveCandleMainH = Math.round(
        c.getSize('candle_pane', 'main')?.height ??
          c.getSize('candle_pane', 'root')?.height ??
          0,
      )
      if (liveCandleMainH > 40) {
        c.overrideYAxis({
          paneId: 'candle_pane',
          name: paneRef.current.priceScale,
          gap: computeCandlePaneYAxisGap(
            liveCandleMainH,
            isMultiPane,
            !isMultiPane && liveCandleMainH >= 340,
            resolveExtraTopLegendClearancePx(
              paneRef.current.indicators,
              isMultiPane,
              liveCandleMainH,
            ),
          ),
        })
      }
    })
  }, [
    syncCandlePaneAnchor,
    pane.indicators,
    pane.maximizedPaneId,
    focusedSubPaneSpecId,
    pane.ticker,
    pane.interval,
    pane.chartStyle,
    curAdj,
    corpEvents,
    finSplitPairRev,
    dataReadyNonce,
    isMultiPane,
    gridLayout,
    containerHeightPx,
    theme,
    yumekoAsOf,
    effectiveCausalAsOf,
    yumekoSeriesVersion,
    paneQmvNonce,
    fundamentalsVersion,
    fallbackSlotGearbox,
    isThisPaneReplaying,
    replay?.active,
    effectiveReplayCursorMs,
    loadedBarState?.key,
    isBlindPaneForIndicators,
    hasActivePositionOrPlan,
  ])

  // 5a1a. Listen for background `1D Unadjusted` tail-desync self-heal (`Upg-2`, 4-Grid ticker-isolated)
  useEffect(() => {
    if (!api.isTauriRuntime() || !pane.ticker) return
    let disposed = false
    let unlisten: (() => void) | null = null
    const expectedTicker = pane.ticker.trim().toUpperCase()
    void listen<{ ticker?: string; healedSplitsBars?: number }>(
      'sumi://unadjusted-synced',
      (ev) => {
        if (disposed) return
        const evTicker = ev.payload?.ticker?.trim().toUpperCase()
        if (!evTicker || evTicker !== expectedTicker) return
        setUnadjSyncedNonce((v) => v + 1)
        if ((ev.payload?.healedSplitsBars ?? 0) > 0 && !replayActiveRef.current) {
          const focus = lastFocusedTargetTsRef.current
          if (
            focus &&
            focus.ticker === expectedTicker &&
            focus.interval === paneRef.current.interval &&
            Date.now() - focus.setAtMs < 2500
          ) {
            pendingScrollTsRef.current = focus.targetTsMs
            recordFocusedScrollTarget(expectedTicker, paneRef.current.interval, focus.targetTsMs)
          }
          chartRef.current?.resetData()
        }
      },
    ).then((fn) => {
      if (disposed) {
        fn()
      } else {
        unlisten = fn
      }
    }).catch(() => {})
    return () => {
      disposed = true
      if (unlisten) unlisten()
    }
  }, [pane.ticker])

  // 5a1b. Hydrate QMV / Sumi v4 Signature 1D cache per pane ticker (supports 4-Grid multi-symbol isolation & Replay cut).
  // `replay?.cursorIndex` is intentionally EXCLUDED (`[P1-PERF-05]` / `[P1-13]`): during `10x–20x` playback we hold the
  // causal Replay anchor date instead of firing a 707ms SQLite IPC on every stepped bar, refreshing cleanly on pause/cut/step.
  const latchedQmvAsOfRef = useRef<string | null>(effectiveCausalAsOf)
  if (!isThisPaneReplaying || !replayPlaying) {
    latchedQmvAsOfRef.current = effectiveCausalAsOf
  }
  const qmvTargetAsOf = isThisPaneReplaying && replayPlaying ? latchedQmvAsOfRef.current : effectiveCausalAsOf
  const lastQmvSyncRevisionRef = useRef<string>('')
  useEffect(() => {
    const needsQmvSeries = pane.indicators.some(
      (i) =>
        i.name === 'SUMI_V4_PA_STRUCTURE' ||
        i.name === 'SUMI_V4_FLOW_PULSE' ||
        i.name === 'QMV_STOCK_BB' ||
        i.name === 'QMV_BLACKBOX_PROXY' ||
        i.name === 'QMV_ACTIVE_MONEY' ||
        i.name === 'QMV_FOREIGN_FLOW',
    )
    const blindLocked = Boolean(
      (isThisPaneReplaying && replay?.blindDrill?.enabled && !replay.blindDrill.revealed) ||
        pane.ticker.startsWith('MÃ ẨN'),
    )
    if (!needsQmvSeries || !pane.ticker || blindLocked || !isVietnamTicker(pane.ticker)) {
      return
    }
    const syncRev = `${eodSyncCompletedNonce}:${unadjSyncedNonce}`
    const syncUnchanged = lastQmvSyncRevisionRef.current === syncRev
    lastQmvSyncRevisionRef.current = syncRev
    if (syncUnchanged && getQmvRealSeriesCache(pane.ticker, qmvTargetAsOf)) {
      return
    }
    let cancelled = false
    // Yield 16ms so `get_bars` paints first and rapid `1 -> 4 -> 1` layout / symbol switches cancel queued IPCs (`Wave B F2`)
    const timer = setTimeout(() => {
      if (cancelled) return
      void fetchQmvRealSeriesSingleFlight(pane.ticker, qmvTargetAsOf, (tk, eff) =>
        api.yumekoGetQmvSeries(tk, eff),
      )
        .then(() => {
          if (cancelled) return
          setPaneQmvNonce((v) => v + 1)
        })
        .catch(() => {
          // Offline / pure local OHLCV fallback already handled seamlessly by Sumi Native BB v4.1
        })
    }, 16)
    return () => {
      cancelled = true
      clearTimeout(timer)
    }
  }, [
    pane.indicators,
    pane.ticker,
    qmvTargetAsOf,
    isThisPaneReplaying,
    replayResetNonce,
    replay?.blindDrill?.enabled,
    replay?.blindDrill?.revealed,
    eodSyncCompletedNonce,
    unadjSyncedNonce,
  ])

  // 5a2. Ensure fundamentals cache is hydrated whenever any `FIN_*` indicator is active on this pane (Wave 4, PIT-locked)
  const latchedFinAsOfRef = useRef<string | null>(effectiveCausalAsOf)
  if (!isThisPaneReplaying || !replayPlaying) {
    latchedFinAsOfRef.current = effectiveCausalAsOf
  } else if (
    effectiveCausalAsOf &&
    latchedFinAsOfRef.current &&
    effectiveCausalAsOf.slice(0, 7) !== latchedFinAsOfRef.current.slice(0, 7)
  ) {
    latchedFinAsOfRef.current = effectiveCausalAsOf
  }
  const finTargetAsOf = isThisPaneReplaying && replayPlaying ? latchedFinAsOfRef.current : effectiveCausalAsOf
  useEffect(() => {
    const hasFin = pane.indicators.some(
      (i) => i.name === 'FIN_PE' || i.name === 'FIN_PB' || i.name === 'FIN_ROE' || i.name === 'FIN_EPS_YOY',
    )
    const blindLocked = Boolean(
      (isThisPaneReplaying && replay?.blindDrill?.enabled && !replay.blindDrill.revealed) ||
        pane.ticker.startsWith('MÃ ẨN'),
    )
    if (hasFin && pane.ticker && !blindLocked) {
      if (!getFundamentalsCache(pane.ticker, finTargetAsOf)) {
        const timer = setTimeout(() => {
          void loadFundamentalsForTicker(pane.ticker, finTargetAsOf)
        }, 16)
        return () => {
          clearTimeout(timer)
        }
      }
    }
  }, [
    pane.indicators,
    pane.ticker,
    finTargetAsOf,
    isThisPaneReplaying,
    replay?.blindDrill?.enabled,
    replay?.blindDrill?.revealed,
    loadFundamentalsForTicker,
  ])

  // 5a2b. Ensure full-history `1D` `'splits'` (`adj1DBars`) is hydrated whenever `FIN_PE` or `FIN_PB` is mounted
  // in `[RAW]` (`adjustmentMode === 'none'`), Heikin-Ashi, or intraday/weekly mode (`[P0-01a]`) so mid-quarter splits
  // and latest-quarter `priceEvalDate` evaluate with `0.000000%` drift across `[ADJ] <-> [RAW]`!
  useEffect(() => {
    const hasFinPeOrPb = pane.indicators.some(
      (i) => i.name === 'FIN_PE' || i.name === 'FIN_PB',
    )
    const blindLocked = Boolean(
      (isThisPaneReplaying && replay?.blindDrill?.enabled && !replay.blindDrill.revealed) ||
        pane.ticker.startsWith('MÃ ẨN'),
    )
    if (!hasFinPeOrPb || !pane.ticker || blindLocked || isSyntheticFormulaTicker(pane.ticker)) {
      return
    }
    const normAdj = normalizeDrawingAdjustment(pane.adjustment)
    const needsSeparateAdj1D =
      normAdj === 'none' || pane.interval !== '1D' || pane.chartStyle === 'heikin_ashi'
    if (!needsSeparateAdj1D) {
      return
    }
    const pairKey = `${pane.ticker.toUpperCase()}|${effectiveCausalAsOf ?? 'LIVE'}`
    const chartBars = chartRef.current?.getDataList() ?? []
    const cachedPair =
      drawingSplitPairCacheRef.current.key === pairKey ? drawingSplitPairCacheRef.current : null
    const cachedAdj = cachedPair?.adjBars ?? null
    const chartOldestTs =
      chartBars.length > 0 ? chartBars[0]!.timestamp : Number.POSITIVE_INFINITY
    const hasFullAdjCoverage = Boolean(
      cachedAdj &&
        cachedAdj.length > 0 &&
        (pane.interval !== '1D' ||
          (cachedAdj.length >= chartBars.length &&
            (cachedAdj[0]?.timestamp ?? Number.POSITIVE_INFINITY) <= chartOldestTs)),
    )
    if (hasFullAdjCoverage) {
      return
    }

    let cancelled = false
    const pAdj = api
      .getBars({
        ticker: pane.ticker,
        interval: '1D',
        mode: 'init',
        limit: Math.max(historyLimitRef.current, 7500),
        adjustment: 'splits',
        asOfDate: effectiveCausalAsOf,
      })
      .then((res) => res.bars as unknown as KLineData[])
      .catch(() => null)
    const pRaw =
      pane.interval !== '1D' && normAdj === 'none' && !cachedPair?.rawBars
        ? api
            .getBars({
              ticker: pane.ticker,
              interval: '1D',
              mode: 'init',
              limit: Math.max(historyLimitRef.current, 7500),
              adjustment: 'none',
              asOfDate: effectiveCausalAsOf,
            })
            .then((res) => res.bars as unknown as KLineData[])
            .catch(() => null)
        : Promise.resolve(cachedPair?.rawBars ?? null)

    void Promise.all([pAdj, pRaw]).then(([loadedAdj, loadedRaw]) => {
      if (cancelled || !loadedAdj || loadedAdj.length === 0) return
      const curPair =
        drawingSplitPairCacheRef.current.key === pairKey
          ? drawingSplitPairCacheRef.current
          : { key: pairKey, adjBars: null, rawBars: null }
      drawingSplitPairCacheRef.current = {
        key: pairKey,
        adjBars: loadedAdj,
        rawBars: loadedRaw && loadedRaw.length > 0 ? loadedRaw : curPair.rawBars,
      }
      setFinSplitPairRev((v) => v + 1)
    })

    return () => {
      cancelled = true
    }
  }, [
    pane.indicators,
    pane.ticker,
    pane.interval,
    pane.adjustment,
    pane.chartStyle,
    effectiveCausalAsOf,
    dataReadyNonce,
    isThisPaneReplaying,
    replay?.blindDrill?.enabled,
    replay?.blindDrill?.revealed,
    unadjSyncedNonce,
  ])

  // 5a3. Multi-Symbol Causal Rebased Comparison Overlay (`COMPARE_OVERLAY`, Wave 4)
  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return
    const cmpList = compareTickers ?? []
    const cmpIndId = `compare_overlay_${pane.slotId}`
    if (cmpList.length === 0) {
      setCompareSeriesCache(pane.slotId, null)
      chart.removeIndicator({ id: cmpIndId, paneId: 'candle_pane' })
      return
    }
    let cancelled = false
    void api
      .getCompareSeries({
        baseTicker: pane.ticker,
        compareTickers: cmpList,
        interval: pane.interval,
        limit: historyLimitRef.current,
        asOfDate: yumekoAsOf,
      })
      .then((resp) => {
        if (cancelled || !chartRef.current) return
        setCompareSeriesCache(pane.slotId, resp)
        const cmpRev = `${pane.ticker}:${pane.interval}:${compareVersion}:${dataReadyNonce}:${Date.now()}`
        const existing = chartRef.current.getIndicators({ id: cmpIndId, paneId: 'candle_pane' })
        if (existing.length === 0) {
          chartRef.current.createIndicator(
            {
              id: cmpIndId,
              name: 'COMPARE_OVERLAY',
              paneId: 'candle_pane',
              extendData: { slotId: pane.slotId, ticker: pane.ticker, calcRev: cmpRev },
            },
            true,
          )
        } else {
          chartRef.current.overrideIndicator({
            id: cmpIndId,
            name: 'COMPARE_OVERLAY',
            paneId: 'candle_pane',
            extendData: { slotId: pane.slotId, ticker: pane.ticker, calcRev: cmpRev },
          })
        }
      })
      .catch(() => {})
    return () => {
      cancelled = true
    }
  }, [compareTickers, compareVersion, pane.ticker, pane.interval, pane.slotId, yumekoAsOf, dataReadyNonce, replayResetNonce])

  // 5b. Re-sync DOM anchors on gridLayout / dataReadyNonce WITHOUT resetting user-dragged splitter heights!
  useEffect(() => {
    scheduleSafeResize()
  }, [isMultiPane, gridLayout, dataReadyNonce, scheduleSafeResize])

  // 6. Load & restore persistent SQLite drawings (filtering future-anchored drawings in Blind Replay — `BUG-042`,
  // immediate Blind-Dojo reveal hydration — `P1-11`, and `[ADJ] <-> [RAW]` split-ratio rescaling — `P1-14`).
  // Depends on `replayResetNonce` (start/cut/rewind/stop) instead of per-step `cutoffTimestampMs` so
  // stepping forward at 20x NEVER flickers or tears down drawings on every bar.
  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return
    let cancelled = false
    const repState = useWorkspaceStore.getState().replay
    const cutoffTs =
      isThisPaneReplaying && replayBlindMode ? (repState?.cutoffTimestampMs ?? null) : null
    removeUserOverlaysProgrammatically(chart, { groupId: 'user_drawings' })

    const mountRecords = (records: SavedDrawingRecord[]) => {
      if (cancelled || !chartRef.current) return
      removeUserOverlaysProgrammatically(chartRef.current, { groupId: 'user_drawings' })
      const visibleCandleRecords: SavedDrawingRecord[] = []
      for (const rec of records) {
        if (!isDrawingVisibleOnInterval(rec.extendData, pane.interval)) {
          continue
        }
        if (cutoffTs !== null) {
          const hasFuturePoint = rec.points.some(
            (pt) => typeof pt.timestamp === 'number' && pt.timestamp > cutoffTs,
          )
          if (hasFuturePoint) continue
        }
        recreateOverlayFromRecord(rec)
        if ((rec.paneId || 'candle_pane') === 'candle_pane') {
          visibleCandleRecords.push(rec)
        }
      }

      // If any `candle_pane` drawing was created in the opposite adjustment plane (`ADJ` vs `RAW`),
      // ensure both `1D` `splits` & `none` bars are cached and re-project `points` seamlessly!
      const isBlindNow = Boolean(
        (isThisPaneReplaying && repState?.blindDrill?.enabled && !repState.blindDrill.revealed) ||
          pane.ticker.startsWith('MÃ ẨN'),
      )
      const { targetNorm, pairKey, adjBars, rawBars } = resolveDrawingAdjustmentPair()
      const deepPairCheck = needsDeepDrawingAdjustmentPairFetch({
        records: visibleCandleRecords,
        targetAdjustment: targetNorm,
        adjBars,
        rawBars,
      })
      const needsSplitPair =
        !isBlindNow && isVietnamTicker(pane.ticker) && deepPairCheck.needsFetch
      if (needsSplitPair) {
        const limit1D = Math.max(historyLimitRef.current, 7500)
        const asOf1D = effectiveCausalAsOfRef.current
        const pAdj = !deepPairCheck.needsAdjFetch && adjBars
          ? Promise.resolve(adjBars)
          : api
              .getBars({
                ticker: pane.ticker,
                interval: '1D',
                mode: 'init',
                limit: limit1D,
                adjustment: 'splits',
                asOfDate: asOf1D,
              })
              .then((r) => r.bars as unknown as KLineData[])
              .catch(() => null)
        const pRaw = !deepPairCheck.needsRawFetch && rawBars
          ? Promise.resolve(rawBars)
          : api
              .getBars({
                ticker: pane.ticker,
                interval: '1D',
                mode: 'init',
                limit: limit1D,
                adjustment: 'none',
                asOfDate: asOf1D,
              })
              .then((r) => r.bars as unknown as KLineData[])
              .catch(() => null)
        void Promise.all([pAdj, pRaw]).then(([loadedAdj, loadedRaw]) => {
          if (cancelled || !chartRef.current || !loadedAdj || !loadedRaw) return
          if (loadedAdj.length === 0 || loadedRaw.length === 0) return
          drawingSplitPairCacheRef.current = {
            key: pairKey,
            adjBars: loadedAdj,
            rawBars: loadedRaw,
          }
          setFinSplitPairRev((v) => v + 1)
          for (const rec of visibleCandleRecords) {
            if (extractRecordDrawnAdjustment(rec) === targetNorm) continue
            chartRef.current.overrideOverlay({
              id: rec.id,
              groupId: 'user_drawings',
              points: rescaleDrawingPointsForAdjustment(rec, {
                targetAdjustment: curAdj,
                adjBars: loadedAdj,
                rawBars: loadedRaw,
              }),
            })
          }
        })
      }
    }

    if (
      revealedBlindDrawings &&
      revealedBlindDrawings.slotId === pane.slotId &&
      revealedBlindDrawings.ticker.toUpperCase() === pane.ticker.toUpperCase() &&
      revealedBlindDrawings.records.length > 0
    ) {
      mountRecords(revealedBlindDrawings.records)
    }

    void api.getDrawings(pane.ticker).then((records) => {
      mountRecords(records)
    })
    return () => {
      cancelled = true
    }
  }, [
    pane.slotId,
    pane.ticker,
    pane.interval,
    curAdj,
    dataReadyNonce,
    isThisPaneReplaying,
    replayBlindMode,
    replayResetNonce,
    revealedBlindDrawings?.nonce,
    chatHydrationNonce,
    recreateOverlayFromRecord,
    removeUserOverlaysProgrammatically,
    resolveDrawingAdjustmentPair,
  ])

  // 6b. Real-time Multi-Pane & Multi-Window Drawing Sync (`BUG-027` + `BUG-043` + Object Tree v2.2 + `ADJ <-> RAW`)
  useEffect(() => {
    return drawingSyncBus.subscribe(pane.slotId, (ev) => {
      const chart = chartRef.current
      if (!chart || ev.ticker.toUpperCase() !== paneRef.current.ticker.toUpperCase()) return
      if (ev.kind === 'upsert') {
        const visibleOnTf = isDrawingVisibleOnInterval(ev.record.extendData, paneRef.current.interval)
        const [existing] = chart.getOverlays({ id: ev.record.id, groupId: 'user_drawings' })
        if (!visibleOnTf) {
          if (existing) {
            removeUserOverlaysProgrammatically(chart, { id: ev.record.id, groupId: 'user_drawings' })
          }
          return
        }
        if (existing) {
          const { adjBars, rawBars } = resolveDrawingAdjustmentPair()
          chart.overrideOverlay({
            id: ev.record.id,
            points: rescaleDrawingPointsForAdjustment(ev.record, {
              targetAdjustment: paneRef.current.adjustment ?? 'splits',
              adjBars,
              rawBars,
            }),
            styles: ev.record.styles ?? undefined,
            extendData: ev.record.extendData ?? undefined,
            lock: ev.record.lock || useWorkspaceStore.getState().drawingsLocked,
            visible: useWorkspaceStore.getState().drawingsHidden ? false : ev.record.visible,
          })
        } else {
          recreateOverlayFromRecord(ev.record)
        }
      } else if (ev.kind === 'delete') {
        removeUserOverlaysProgrammatically(chart, { id: ev.id, groupId: 'user_drawings' })
        if (selectedDrawingRef.current?.id === ev.id) {
          setSelectedDrawing(null)
        }
      } else if (ev.kind === 'clear') {
        removeUserOverlaysProgrammatically(chart, { groupId: 'user_drawings' })
        setSelectedDrawing(null)
      }
    })
  }, [pane.slotId, recreateOverlayFromRecord, removeUserOverlaysProgrammatically, resolveDrawingAdjustmentPair])

  // 7. Trigger interactive drawing tool when selected in Left Drawing Rail (active pane only)
  useEffect(() => {
    const chart = chartRef.current
    if (!chart || !isActive || !activeDrawingTool) return
    const createdId = chart.createOverlay({
      name: activeDrawingTool,
      groupId: 'user_drawings',
      paneId: 'candle_pane',
      mode: magnetMode,
      lock: drawingsLocked,
      visible: !drawingsHidden,
      ...attachDrawingCallbacks(true),
    })
    if (typeof createdId === 'string') {
      inProgressDrawingIdRef.current = createdId
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeDrawingTool, isActive])

  // 8. Sync lock / hide / magnet state independently (never clobber individual drawing lock when toggling magnet!)
  const prevDrawFlagsRef = useRef({ drawingsLocked, drawingsHidden, magnetMode })
  useEffect(() => {
    const chart = chartRef.current
    const prev = prevDrawFlagsRef.current
    if (!chart) return
    if (prev.drawingsLocked !== drawingsLocked) {
      chart.overrideOverlay({ groupId: 'user_drawings', lock: drawingsLocked })
    }
    if (prev.drawingsHidden !== drawingsHidden) {
      chart.overrideOverlay({ groupId: 'user_drawings', visible: !drawingsHidden })
    }
    if (prev.magnetMode !== magnetMode) {
      chart.overrideOverlay({ groupId: 'user_drawings', mode: magnetMode })
    }
    prevDrawFlagsRef.current = { drawingsLocked, drawingsHidden, magnetMode }
  }, [drawingsLocked, drawingsHidden, magnetMode])

  // 9. Clear all user drawings on active pane (and mirror to sibling panes via drawingSyncBus)
  useEffect(() => {
    if (clearDrawingsNonce === 0 || !isActive || !chartRef.current) return
    removeUserOverlaysProgrammatically(chartRef.current, { groupId: 'user_drawings' })
    setSelectedDrawing(null)
    undoStackRef.current = []
    redoStackRef.current = []
    void api.clearDrawings(pane.ticker)
    drawingSyncBus.emit({ kind: 'clear', sourceSlotId: pane.slotId, ticker: pane.ticker })
    bumpDrawingsVersion()
    pushToast('info', `Đã xóa toàn bộ hình vẽ trên ${pane.ticker}`)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [clearDrawingsNonce])

  const effectiveShowVnBands = resolveEffectiveShowVnBands(
    pane.interval,
    pane.ticker,
    pane.vnBandsMode,
    pane.showVnBands,
  )
  const effectiveShowPositionPlanLines = pane.showPositionPlanLines ?? true

  // 10. Render Vietnam Ceiling / Reference / Floor band lines (`OFF` on `1D/1W/1M` in `'auto'` mode; `ON` on intraday `1m..4h`)
  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return
    chart.removeOverlay({ groupId: 'vn_bands' })
    if (!effectiveShowVnBands || !vnBand) return

    const isLight = theme === 'light'
    const lines: Array<{ id: string; tag: 'TRẦN' | 'THAM CHIẾU' | 'SÀN'; value: number; color: string }> = [
      { id: `vn_ceil_${pane.slotId}`, tag: 'TRẦN', value: vnBand.ceiling, color: isLight ? '#7E22CE' : '#CE93D8' },
      { id: `vn_ref_${pane.slotId}`, tag: 'THAM CHIẾU', value: vnBand.reference, color: isLight ? '#B45309' : '#FBC02D' },
      { id: `vn_floor_${pane.slotId}`, tag: 'SÀN', value: vnBand.floor, color: isLight ? '#0E7490' : '#26C6DA' },
    ]
    for (const line of lines) {
      chart.createOverlay({
        id: line.id,
        name: 'vnPriceBandLine',
        groupId: 'vn_bands',
        paneId: 'candle_pane',
        lock: true,
        points: [{ value: line.value }],
        extendData: { tag: line.tag, color: line.color },
      })
    }
  }, [effectiveShowVnBands, pane.interval, pane.slotId, vnBand, theme])

  // 10b. Render Vietnam Intraday Session Breaks (`09:00` Morning / `13:00` Afternoon / `14:30` ATC, includes `30m` Audit Fix #3)
  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return
    chart.removeOverlay({ groupId: 'vn_session_breaks' })
    if (!showVnSessionBreaks || !isVietnamTicker(pane.ticker)) return
    if (!['1m', '5m', '15m', '30m', '1h'].includes(pane.interval)) return

    const bars = chart.getDataList()
    const markers = computeVnSessionBreaks(bars, pane.interval)
    for (let i = 0; i < markers.length; i++) {
      const m = markers[i]
      chart.createOverlay({
        id: `vn_sess_${pane.slotId}_${i}`,
        name: 'vnSessionBreakLine',
        groupId: 'vn_session_breaks',
        paneId: 'candle_pane',
        lock: true,
        points: [{ timestamp: m.timestamp }],
        extendData: { label: m.label, kind: m.kind },
      })
    }
  }, [showVnSessionBreaks, pane.ticker, pane.interval, pane.slotId, dataReadyNonce])

  // 10c. Fetch & Render Corporate Event Markers (`D` Cash Dividend / `S` Stock Split, v3.0 Wave 1)
  useEffect(() => {
    let cancelled = false
    const reqTicker = pane.ticker
    if (!['1D', '1W', '1M'].includes(pane.interval)) {
      setCorpEventsState({ ticker: reqTicker, events: [] })
      return
    }
    void api
      .getCorporateEvents(reqTicker)
      .then((events) => {
        if (!cancelled) setCorpEventsState({ ticker: reqTicker, events })
      })
      .catch(() => {
        if (!cancelled) setCorpEventsState({ ticker: reqTicker, events: [] })
      })
    return () => {
      cancelled = true
    }
  }, [pane.ticker, pane.interval, dataStatusTotalBars])

  const appliedCorpEventsSigRef = useRef<string>('')
  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return
    if (!['1D', '1W', '1M'].includes(pane.interval) || corpEvents.length === 0) {
      if (appliedCorpEventsSigRef.current !== '') {
        chart.removeOverlay({ groupId: 'corp_events' })
        appliedCorpEventsSigRef.current = ''
      }
      return
    }

    const cutoffTs = isThisPaneReplaying ? (replay?.cutoffTimestampMs ?? null) : null
    const getEvTs = (e: CorporateEventMarker) => e.timestampMs ?? e.timestamp_ms ?? 0
    const visible = (cutoffTs !== null ? corpEvents.filter((e) => getEvTs(e) <= cutoffTs) : corpEvents).slice(-40)
    const nextSig = `${pane.slotId}|${pane.interval}|${dataReadyNonce}|${visible
      .map((e) => `${getEvTs(e)}:${e.kind}:${e.label}`)
      .join(',')}`
    if (nextSig === appliedCorpEventsSigRef.current) return
    appliedCorpEventsSigRef.current = nextSig
    chart.removeOverlay({ groupId: 'corp_events' })
    for (let i = 0; i < visible.length; i++) {
      const ev = visible[i]
      chart.createOverlay({
        id: `corp_ev_${pane.slotId}_${i}`,
        name: 'corporateEventMarker',
        groupId: 'corp_events',
        paneId: 'candle_pane',
        lock: true,
        points: [{ timestamp: getEvTs(ev) }],
        extendData: {
          kind: ev.kind,
          label: ev.label,
          detail: ev.detail,
          date: ev.date,
        },
      })
    }
    recenterActiveFocusIfWithinWindow()
  }, [
    corpEvents,
    pane.interval,
    pane.slotId,
    dataReadyNonce,
    isThisPaneReplaying,
    replay?.cutoffTimestampMs,
    recenterActiveFocusIfWithinWindow,
  ])

  // 11. Render Replay / Dojo `[Giả lập]` Paper Broker open position & interactive Drag-to-Modify SL / TP / Pending LO lines
  // Strictly hidden on live charts whenever `!replay?.active`!
  const hadBrokerOrdersOverlayRef = useRef<boolean>(false)
  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return
    const hasActiveBrokerLines = Boolean(
      replay?.active &&
        isThisPaneReplaying &&
        broker &&
        broker.ticker === pane.ticker &&
        (broker.openPosition || broker.orders.some((o) => o.order.status === 'Pending')),
    )
    if (!hasActiveBrokerLines) {
      if (hadBrokerOrdersOverlayRef.current) {
        chart.removeOverlay({ groupId: 'broker_orders' })
        hadBrokerOrdersOverlayRef.current = false
      }
      return
    }
    hadBrokerOrdersOverlayRef.current = true
    chart.removeOverlay({ groupId: 'broker_orders' })
    if (!replay?.active || !isThisPaneReplaying || !broker || broker.ticker !== pane.ticker) return

    const brokerIv = (broker.interval as IntervalKey) || pane.interval
    const isBlindBroker = isBlindDrillMoneyContext(
      Boolean(isThisPaneReplaying && replay?.blindDrill?.enabled && !replay.blindDrill.revealed),
      pane.ticker,
      broker.venue,
    )
    const isVnd =
      !isBlindBroker && ['Hose', 'Hnx', 'Upcom', 'Vn30Futures'].includes(broker.venue)

    if (broker.openPosition) {
      const pos = broker.openPosition
      const mult = pos.contract_multiplier || broker.contractMultiplier || 1
      const unreal = (broker.markPrice - pos.avg_entry_price) * pos.quantity * mult * (pos.side === 'Long' ? 1 : -1)
      const sign = unreal >= 0 ? '+' : ''
      const unrealLabel = isBlindBroker
        ? `${sign}${unreal.toFixed(2)} đv`
        : isVnd
          ? `${sign}${Math.round(unreal).toLocaleString('en-US')} đ`
          : `${sign}$${unreal.toFixed(2)}`
      chart.createOverlay({
        id: `pos_entry_${pane.slotId}`,
        name: 'brokerOrderLine',
        groupId: 'broker_orders',
        paneId: 'candle_pane',
        lock: true,
        points: [{ value: pos.avg_entry_price }],
        extendData: {
          label: `[Giả lập] ${pos.side === 'Long' ? 'LONG' : 'SHORT'} ${pos.quantity.toLocaleString('en-US')} @ ${pos.avg_entry_price.toLocaleString('en-US')} (${unrealLabel})`,
          color: unreal >= 0 ? '#089981' : '#F23645',
          dashed: false,
          priority: 80,
          isBlind: isBlindBroker,
        },
      })
      if (pos.stop_loss) {
        const origSl = pos.stop_loss
        const curTp = pos.take_profit ?? null
        chart.createOverlay({
          id: `pos_sl_${pane.slotId}`,
          name: 'brokerOrderLine',
          groupId: 'broker_orders',
          paneId: 'candle_pane',
          lock: false,
          points: [{ value: origSl }],
          extendData: {
            label: `⋮⋮ [Giả lập] SL ${origSl.toLocaleString('en-US')}`,
            color: '#F23645',
            dashed: true,
            draggable: true,
            priority: 80,
            prefix: '[Giả lập] SL',
            entryPrice: pos.avg_entry_price,
            side: pos.side,
            qty: pos.quantity,
            mult,
            isVnd,
            isBlind: isBlindBroker,
          },
          onPressedMoveEnd: (ev) => {
            const rawVal = ev.overlay.points[0]?.value
            if (typeof rawVal !== 'number' || !Number.isFinite(rawVal)) return false
            const snapped = snapPriceToVenueTick(broker.ticker, rawVal)
            if (Math.abs(snapped - origSl) < 1e-9) return false
            void api
              .brokerUpdateBrackets(broker.ticker, brokerIv, snapped, curTp)
              .then((updated) => {
                setBrokerSnapshot(updated)
                pushToast('success', `Đã kéo Cắt lỗ (SL) → ${snapped.toLocaleString('en-US')}`)
              })
              .catch((err) => {
                chartRef.current?.overrideOverlay({ id: `pos_sl_${pane.slotId}`, points: [{ value: origSl }] })
                pushToast('error', String(err))
              })
            return false
          },
        })
      }
      if (pos.take_profit) {
        const origTp = pos.take_profit
        const curSl = pos.stop_loss ?? null
        chart.createOverlay({
          id: `pos_tp_${pane.slotId}`,
          name: 'brokerOrderLine',
          groupId: 'broker_orders',
          paneId: 'candle_pane',
          lock: false,
          points: [{ value: origTp }],
          extendData: {
            label: `⋮⋮ [Giả lập] TP ${origTp.toLocaleString('en-US')}`,
            color: '#089981',
            dashed: true,
            draggable: true,
            priority: 80,
            prefix: '[Giả lập] TP',
            entryPrice: pos.avg_entry_price,
            side: pos.side,
            qty: pos.quantity,
            mult,
            isVnd,
            isBlind: isBlindBroker,
          },
          onPressedMoveEnd: (ev) => {
            const rawVal = ev.overlay.points[0]?.value
            if (typeof rawVal !== 'number' || !Number.isFinite(rawVal)) return false
            const snapped = snapPriceToVenueTick(broker.ticker, rawVal)
            if (Math.abs(snapped - origTp) < 1e-9) return false
            void api
              .brokerUpdateBrackets(broker.ticker, brokerIv, curSl, snapped)
              .then((updated) => {
                setBrokerSnapshot(updated)
                pushToast('success', `Đã kéo Chốt lời (TP) → ${snapped.toLocaleString('en-US')}`)
              })
              .catch((err) => {
                chartRef.current?.overrideOverlay({ id: `pos_tp_${pane.slotId}`, points: [{ value: origTp }] })
                pushToast('error', String(err))
              })
            return false
          },
        })
      }
    }

    for (const item of broker.orders) {
      if (item.order.status !== 'Pending') continue
      const price =
        typeof item.order.kind === 'object' && 'Limit' in item.order.kind
          ? item.order.kind.Limit.limit_price
          : typeof item.order.kind === 'object' && 'Stop' in item.order.kind
            ? item.order.kind.Stop.stop_price
            : null
      if (price === null) continue
      const origPrice = price
      const orderId = item.order.id
      const prefix = `[Giả lập] ${item.vnOrderType} ${item.order.side === 'Buy' ? 'MUA' : 'BÁN'} ${item.order.quantity.toLocaleString('en-US')}`
      chart.createOverlay({
        id: `ord_${orderId}_${pane.slotId}`,
        name: 'brokerOrderLine',
        groupId: 'broker_orders',
        paneId: 'candle_pane',
        lock: false,
        points: [{ value: origPrice }],
        extendData: {
          label: `⋮⋮ ${prefix} @ ${origPrice.toLocaleString('en-US')}`,
          color: item.order.side === 'Buy' ? '#2962FF' : '#FF9800',
          dashed: true,
          draggable: true,
          priority: 80,
          prefix,
        },
        onPressedMoveEnd: (ev) => {
          const rawVal = ev.overlay.points[0]?.value
          if (typeof rawVal !== 'number' || !Number.isFinite(rawVal)) return false
          const snapped = snapPriceToVenueTick(broker.ticker, rawVal)
          if (Math.abs(snapped - origPrice) < 1e-9) return false
          void api
            .brokerModifyOrder(broker.ticker, brokerIv, orderId, snapped)
            .then((updated) => {
              setBrokerSnapshot(updated)
              pushToast('success', `Đã dời lệnh #${orderId} → ${snapped.toLocaleString('en-US')}`)
            })
            .catch((err) => {
              chartRef.current?.overrideOverlay({
                id: `ord_${orderId}_${pane.slotId}`,
                points: [{ value: origPrice }],
              })
              pushToast('error', String(err))
            })
          return false
        },
      })
    }
  }, [
    broker,
    replay?.active,
    replay?.blindDrill?.enabled,
    replay?.blindDrill?.revealed,
    isThisPaneReplaying,
    pane.ticker,
    pane.interval,
    pane.slotId,
    setBrokerSnapshot,
    pushToast,
  ])

  // 11b. Plot Strategy Backtest Buy (▲) & Sell (▼) Markers directly on candlesticks (fixes BUG-018!)
  const hadBacktestSignalsOverlayRef = useRef<boolean>(false)
  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return
    if (
      !backtestOverlay ||
      !backtestOverlay.visible ||
      backtestOverlay.ticker !== pane.ticker ||
      backtestOverlay.interval !== pane.interval
    ) {
      if (hadBacktestSignalsOverlayRef.current) {
        chart.removeOverlay({ groupId: 'backtest_signals' })
        hadBacktestSignalsOverlayRef.current = false
      }
      return
    }
    hadBacktestSignalsOverlayRef.current = true
    chart.removeOverlay({ groupId: 'backtest_signals' })

    const cutoffTs = isThisPaneReplaying ? (replay?.cutoffTimestampMs ?? null) : null
    for (const markerSpec of buildBacktestSignalMarkerOverlaySpecs({
      backtestOverlay,
      slotId: pane.slotId,
      dataList: chart.getDataList(),
      cutoffTs,
    })) {
      chart.createOverlay(markerSpec)
    }
  }, [backtestOverlay, pane.ticker, pane.interval, pane.slotId, dataReadyNonce, isThisPaneReplaying, replay?.cutoffTimestampMs])

  // 12. Multi-Pane / Multi-Timeframe Causal Bar Replay Sync (`BUG-040` P0 FIXED!):
  // NEVER gate on `!isActive` and NEVER include `isActive` in dependency arrays — every pane
  // sharing `replay.ticker` (e.g. `1h` AND `4h` simultaneously) resets and steps in lockstep!
  const lastHandledReplayResetRef = useRef<number>(0)
  useEffect(() => {
    if (replayResetNonce === 0 || replayResetNonce === lastHandledReplayResetRef.current || !chartRef.current) {
      return
    }
    lastHandledReplayResetRef.current = replayResetNonce
    const rep = useWorkspaceStore.getState().replay
    // Reset if Replay exited (restore full history) OR if this pane displays the replayed ticker!
    if (!rep?.active || rep.ticker.toUpperCase() === paneRef.current.ticker.toUpperCase()) {
      chartRef.current.resetData()
    }
  }, [replayResetNonce])

  const lastHandledStepNonceRef = useRef<number>(0)
  useEffect(() => {
    if (!replayStepEvent || replayStepEvent.nonce === lastHandledStepNonceRef.current || !chartRef.current) {
      return
    }
    lastHandledStepNonceRef.current = replayStepEvent.nonce
    if (replayStepEvent.ticker.toUpperCase() !== paneRef.current.ticker.toUpperCase()) {
      return
    }
    const rawBar = replayStepEvent.barsByInterval[paneRef.current.interval]
    if (!rawBar) {
      // Fallback: pane interval wasn't pre-tracked yet; pull fresh causal slice from backend
      chartRef.current.resetData()
      return
    }
    if (!subscribeCallbackRef.current) {
      chartRef.current.resetData()
      return
    }
    let bar: KLineData = rawBar
    if (paneRef.current.chartStyle === 'heikin_ashi') {
      const curHa = currentHaBarRef.current
      if (curHa && bar.timestamp > curHa.timestamp) {
        prevClosedHaBarRef.current = curHa
      }
      const [ha] = toHeikinAshi([bar], prevClosedHaBarRef.current)
      if (ha) {
        bar = ha
        currentHaBarRef.current = { timestamp: ha.timestamp, open: ha.open, close: ha.close }
      }
    }
    subscribeCallbackRef.current(bar)
  }, [replayStepEvent])

  // 13. Scroll to specific trade timestamp (auto-widens up to 7,500 bars for 16-year 2010–2026 history!)
  useEffect(() => {
    if (
      !scrollToTimestampCmd ||
      scrollToTimestampCmd.nonce === consumedScrollNonceRef.current ||
      scrollToTimestampCmd.slotId !== pane.slotId ||
      !chartRef.current
    ) {
      return
    }
    if (
      scrollToTimestampCmd.ticker &&
      scrollToTimestampCmd.ticker.toUpperCase() !== pane.ticker.toUpperCase()
    ) {
      return
    }
    consumedScrollNonceRef.current = scrollToTimestampCmd.nonce
    const targetTs = scrollToTimestampCmd.timestampMs
    recordFocusedScrollTarget(pane.ticker, pane.interval, targetTs)
    const threeYearsAgoMs = Date.now() - 3 * 365 * 86_400_000
    const minDeepBars = targetTs < threeYearsAgoMs ? 7500 : 2500
    const neededBars = Math.max(
      minDeepBars,
      scrollToTimestampCmd.requiredHistoryBars ?? minDeepBars,
    )
    const dataList = chartRef.current.getDataList()
    if (dataList.length === 0) {
      historyLimitRef.current = Math.max(historyLimitRef.current, neededBars)
      pendingScrollTsRef.current = targetTs
      return
    }
    if (
      (targetTs < threeYearsAgoMs && historyLimitRef.current < 5000) ||
      (targetTs < dataList[0]!.timestamp && (historyLimitRef.current < neededBars || hasOlderRef.current))
    ) {
      historyLimitRef.current = Math.max(historyLimitRef.current, neededBars)
      pendingScrollTsRef.current = targetTs
      if (targetTs < dataList[0]!.timestamp && historyLimitRef.current >= neededBars && hasOlderRef.current) {
        chartRef.current.scrollToDataIndex(0, 0)
      } else {
        chartRef.current.resetData()
      }
      return
    }
    scrollChartToTimestampCentered(chartRef.current, targetTs, 28)
  }, [recordFocusedScrollTarget, scrollToTimestampCmd, pane.interval, pane.slotId, pane.ticker])

  // 13a. Load local unadjusted (`adjustment: 'none'`) 1D bars on demand when inspecting historical
  // campaigns in `[ADJ]` mode so `liveSplitRatio = adjBar.close / rawBar.close` matches 100% to 1 VND!
  const paneBareSymUpper = (pane.ticker.split(':').pop() ?? pane.ticker).trim().toUpperCase()
  const needsInspectorRawBars =
    pane.interval === '1D' &&
    curAdj === 'splits' &&
    Boolean(
      (inspectedAutonomousCampaign &&
        inspectedAutonomousCampaign.campaign.ticker.toUpperCase() === pane.ticker.toUpperCase()) ||
        (inspectedRealCampaign && inspectedRealCampaign.symbol.toUpperCase() === paneBareSymUpper),
    )
  const inspectorRawKey = `${pane.ticker.toUpperCase()}|${yumekoAsOf ?? ''}`
  useEffect(() => {
    if (!needsInspectorRawBars) return
    let cancelled = false
    void api
      .getBars({
        ticker: pane.ticker,
        interval: '1D',
        mode: 'init',
        limit: Math.max(historyLimitRef.current, 7500),
        adjustment: 'none',
        asOfDate: yumekoAsOf,
      })
      .then((res) => {
        if (!cancelled && res.bars.length > 0) {
          setInspectorRawBarsState({ key: inspectorRawKey, bars: res.bars })
        }
      })
      .catch(() => {})
    return () => {
      cancelled = true
    }
  }, [needsInspectorRawBars, inspectorRawKey, pane.ticker, yumekoAsOf, unadjSyncedNonce])
  const activeInspectorRawBars =
    inspectorRawBarsState.key === inspectorRawKey ? inspectorRawBarsState.bars : null

  // 13b. 16-Year Autonomous Trade Inspector Visual Overlays (`autonomous_inspector` group, dual ADJ / RAW!)
  const hadAutonomousInspectorOverlayRef = useRef<boolean>(false)
  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return

    if (
      !inspectedAutonomousCampaign ||
      inspectedAutonomousCampaign.campaign.ticker.toUpperCase() !== pane.ticker.toUpperCase() ||
      pane.interval !== '1D'
    ) {
      if (hadAutonomousInspectorOverlayRef.current) {
        chart.removeOverlay({ groupId: 'autonomous_inspector' })
        hadAutonomousInspectorOverlayRef.current = false
      }
      return
    }
    hadAutonomousInspectorOverlayRef.current = true
    chart.removeOverlay({ groupId: 'autonomous_inspector' })

    const dataList = chart.getDataList()
    if (dataList.length === 0) return

    const camp = inspectedAutonomousCampaign.campaign
    const events = inspectedAutonomousCampaign.events
    const focusedEv = events.find((e) => e.seq === inspectedAutonomousCampaign.focusedSeq)
    const targetAutoTs = focusedEv?.timestampMs ?? camp.entryTimestampMs
    if (
      (camp.entryTimestampMs < Date.now() - 3 * 365 * 86_400_000 ||
        camp.entryTimestampMs < dataList[0]!.timestamp) &&
      historyLimitRef.current < 7500
    ) {
      historyLimitRef.current = 7500
      pendingScrollTsRef.current = targetAutoTs
      recordFocusedScrollTarget(pane.ticker, pane.interval, targetAutoTs)
      chart.resetData()
      return
    }

    const isAdj = curAdj === 'splits'

    const overlayPlan = buildAutonomousCampaignOverlayPlan({
      camp,
      events,
      dataList,
      isAdj,
      corpEvents,
      rawBars: activeInspectorRawBars,
    })

    for (const z of overlayPlan.zones) {
      chart.createOverlay({
        name: 'autonomousCampaignZone',
        groupId: 'autonomous_inspector',
        paneId: 'candle_pane',
        lock: true,
        points: z.points,
        extendData: z.extendData,
      })
    }

    for (const rl of overlayPlan.ratchetLines) {
      chart.createOverlay({
        name: 'autonomousSlRatchetLine',
        groupId: 'autonomous_inspector',
        paneId: 'candle_pane',
        lock: true,
        points: rl.points,
        extendData: rl.extendData,
      })
    }

    for (const pinSpec of buildAutonomousEventPinOverlaySpecs({
      camp,
      events,
      dataList,
      isAdj,
      focusedSeq: inspectedAutonomousCampaign.focusedSeq,
      cutoffTs: isThisPaneReplaying ? (replay?.cutoffTimestampMs ?? null) : null,
      rawBars: activeInspectorRawBars,
    })) {
      chart.createOverlay(pinSpec)
    }
    recenterActiveFocusIfWithinWindow()
  }, [
    inspectedAutonomousCampaign,
    pane.ticker,
    pane.interval,
    curAdj,
    corpEvents,
    activeInspectorRawBars,
    dataReadyNonce,
    isThisPaneReplaying,
    replay?.cutoffTimestampMs,
    recordFocusedScrollTarget,
    recenterActiveFocusIfWithinWindow,
  ])

  // 13c. Personal Companion Overlays (`personal_companion_overlay`):
  // - Auto-draws concise `GV` & `SL` + `KH` / `SL·KH` / `TP` horizontal lines (when `effectiveShowPositionPlanLines` is ON)!
  // - Auto-draws `MUA / BÁN` + `M01..M10` pins when inspecting any `2021–2026` historical campaign!
  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return
    chart.removeOverlay({ groupId: 'personal_companion_overlay' })

    const isBlindUnrevealed = Boolean(
      (replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed) ||
        pane.ticker.startsWith('MÃ ẨN'),
    )
    if (isBlindUnrevealed) return

    const dataList = chart.getDataList()
    if (dataList.length === 0) return

    const isAdj = curAdj === 'splits'
    const paneSym = (pane.ticker.split(':').pop() ?? pane.ticker).trim().toUpperCase()

    // 1. Open Holding Lines (`GV` + `SL`) & Plan Note Lines (`KH` + `SL·KH` + `TP`) via coordinated `brokerOrderLine`
    const isHistoricalPitBeforeWorkspace = Boolean(
      yumekoAsOf &&
        realPortfolioOverview?.workspace?.asOf &&
        yumekoAsOf < realPortfolioOverview.workspace.asOf,
    )
    const openHolding = realPortfolioOverview?.shield.holdings.find(
      (h) => h.symbol.toUpperCase() === paneSym && h.quantity > 0,
    )
    const activePlanNote = resolveSymbolPlanNote(symbolPlanNotes, pane.ticker)
    const kLatestForPlan = isAdj
      ? openHolding?.splitFactorK && openHolding.splitFactorK > 0
        ? openHolding.splitFactorK
        : openHolding?.currentCloseSplits && openHolding.marketPriceVnd > 0
          ? openHolding.currentCloseSplits / openHolding.marketPriceVnd
          : 1
      : 1
    if (
      effectiveShowPositionPlanLines &&
      !inspectedRealCampaign &&
      !isThisPaneReplaying &&
      !isHistoricalPitBeforeWorkspace
    ) {
      if (openHolding) {
        for (const spec of buildRealHoldingOverlaySpecs(openHolding, isAdj)) {
          chart.createOverlay(spec)
        }
      }
      if (activePlanNote) {
        for (const spec of buildSymbolPlanNoteOverlaySpecs(
          activePlanNote,
          kLatestForPlan,
          openHolding?.stopLossKeylevelVnd ?? null,
        )) {
          chart.createOverlay(spec)
        }
      }
    }

    // 2. Historical `2021–2026` Campaign Pins (`MUA / BÁN` + `M01..M10`)
    if (
      inspectedRealCampaign &&
      inspectedRealCampaign.symbol.toUpperCase() === paneSym &&
      pane.interval === '1D'
    ) {
      if (
        (inspectedRealCampaign.entryTimestampMs < Date.now() - 3 * 365 * 86_400_000 ||
          inspectedRealCampaign.entryTimestampMs < dataList[0]!.timestamp) &&
        historyLimitRef.current < 7500
      ) {
        historyLimitRef.current = 7500
        pendingScrollTsRef.current = inspectedRealCampaign.entryTimestampMs
        recordFocusedScrollTarget(pane.ticker, pane.interval, inspectedRealCampaign.entryTimestampMs)
        chart.resetData()
        return
      }
      for (const pinSpec of buildInspectedRealCampaignPinOverlaySpecs({
        campaign: inspectedRealCampaign,
        dataList,
        isAdj,
        cutoffTs: isThisPaneReplaying ? (replay?.cutoffTimestampMs ?? null) : null,
        yumekoAsOf,
        rawBars: activeInspectorRawBars,
      })) {
        chart.createOverlay(pinSpec)
      }
    }
  }, [
    effectiveShowPositionPlanLines,
    realPortfolioOverview,
    symbolPlanNotes,
    inspectedRealCampaign,
    activeInspectorRawBars,
    recordFocusedScrollTarget,
    pane.ticker,
    pane.interval,
    curAdj,
    dataReadyNonce,
    isThisPaneReplaying,
    replay?.active,
    effectiveReplayCursorMs,
    loadedBarState?.key,
    replay?.blindDrill?.enabled,
    replay?.blindDrill?.revealed,
    yumekoAsOf,
  ])

  useEffect(() => {
    if (yumekoContextPlan) {
      setFallbackWeeklyPlan(yumekoContextPlan)
      return
    }
    let cancelled = false
    api
      .companionGetWeeklyScenarioPlan(yumekoAsOf)
      .then((p) => {
        if (!cancelled) setFallbackWeeklyPlan(p)
      })
      .catch(() => {})
    return () => {
      cancelled = true
    }
  }, [yumekoContextPlan, yumekoAsOf])

  const effectiveWeeklyPlan = yumekoContextPlan ?? fallbackWeeklyPlan
  const weeklyPlanOverlaySig = effectiveWeeklyPlan
    ? `${effectiveWeeklyPlan.week_id}|${effectiveWeeklyPlan.as_of}|${effectiveWeeklyPlan.active_scenario_code}|${effectiveWeeklyPlan.plan_sha256}`
    : ''

  // 13d. 3-Scenario Weekend Trading Plan Overlays (`weekly_scenario_plan_overlay` on `1D` & `30m`):
  // Keyed strictly by `weeklyPlanOverlaySig` + `dataReadyNonce` (completely decoupled from `liveBarPulseBus.ts`
  // so live ticks never tear down or flicker the 2nd-Touch Buy / SL / -1/3 TP bands!).
  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return
    chart.removeOverlay({ groupId: 'weekly_scenario_plan_overlay' })

    const isBlindUnrevealed = Boolean(
      (replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed) ||
        pane.ticker.startsWith('MÃ ẨN'),
    )
    if (!effectiveShowPositionPlanLines || isBlindUnrevealed || isThisPaneReplaying) return
    if (pane.interval !== '1D' && pane.interval !== '30m') return
    const dataList = chart.getDataList()
    if (dataList.length === 0) return

    const isAdj = curAdj === 'splits'
    const paneSym = (pane.ticker.split(':').pop() ?? pane.ticker).trim().toUpperCase()
    const openHolding = realPortfolioOverview?.shield.holdings.find(
      (h) => h.symbol.toUpperCase() === paneSym && h.quantity > 0,
    )
    const kLatest = isAdj
      ? openHolding?.splitFactorK && openHolding.splitFactorK > 0
        ? openHolding.splitFactorK
        : openHolding?.currentCloseSplits && openHolding.marketPriceVnd > 0
          ? openHolding.currentCloseSplits / openHolding.marketPriceVnd
          : 1
      : 1

    const specs = buildWeeklyScenarioPlanOverlaySpecs({
      plan: effectiveWeeklyPlan,
      ticker: pane.ticker,
      interval: pane.interval,
      isAdj,
      splitFactorK: kLatest,
      yumekoAsOf,
    })
    for (const spec of specs) {
      chart.createOverlay(spec)
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [
    effectiveShowPositionPlanLines,
    weeklyPlanOverlaySig,
    pane.ticker,
    pane.interval,
    curAdj,
    dataReadyNonce,
    isThisPaneReplaying,
    replay?.active,
    replay?.blindDrill?.enabled,
    replay?.blindDrill?.revealed,
    yumekoAsOf,
  ])

  // 13e. Armed Price Alerts Horizontal Lines (`price_alerts_overlay`, hidden in unrevealed Blind Dojo)
  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return
    chart.removeOverlay({ groupId: 'price_alerts_overlay' })

    const isBlindUnrevealed = Boolean(
      (replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed) ||
        pane.ticker.startsWith('MÃ ẨN'),
    )
    if (isBlindUnrevealed) return
    const dataList = chart.getDataList()
    if (dataList.length === 0) return

    const specs = buildArmedPriceAlertOverlaySpecs(alerts, pane.ticker, theme === 'light')
    for (const spec of specs) {
      chart.createOverlay(spec)
    }
  }, [
    alerts,
    pane.ticker,
    theme,
    dataReadyNonce,
    replay?.active,
    replay?.blindDrill?.enabled,
    replay?.blindDrill?.revealed,
  ])

  // 14. Export PNG snapshot
  useEffect(() => {
    if (exportPngNonce === 0 || !isActive || !chartRef.current) return
    const bg = theme === 'dark' ? '#131722' : '#FFFFFF'
    const url = chartRef.current.getConvertPictureUrl(true, 'png', bg)
    const link = document.createElement('a')
    link.href = url
    link.download = `${pane.ticker.replace(':', '_')}_${pane.interval}.png`
    link.click()
    pushToast('success', `Đã xuất ảnh biểu đồ ${pane.ticker} (${pane.interval})`)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [exportPngNonce])

  // 15. Active-pane TradingView Keyboard Shortcuts (Delete/Backspace, Esc, Ctrl/Cmd+Z, Alt+R) + Modal Leak Firewall (`[P1-09]`)
  useEffect(() => {
    if (!isActive) return
    const onKeyDown = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null
      const activeEl =
        typeof document !== 'undefined' ? (document.activeElement as HTMLElement | null) : null
      const hasOpenDomModal =
        typeof document !== 'undefined' &&
        document.querySelector(
          'dialog[open], [role="dialog"][aria-modal="true"], [data-modal-open="true"]',
        ) !== null
      const st = useWorkspaceStore.getState()
      const hasOpenStoreModal = Boolean(
        st.symbolSearchOpen ||
          st.commandPaletteOpen ||
          st.helpGuideModalOpen ||
          st.indicatorsModalOpen ||
          st.editingIndicator ||
          st.tradePlannerOpen ||
          st.debriefModalOpen,
      )
      const isAgentFullscreen = Boolean(
        st.sumiAgentOpen && st.sumiAgentViewMode === 'fullscreen',
      )
      const targetEditable = Boolean(
        target?.isContentEditable ||
          target?.closest?.('[contenteditable="true"], [contenteditable=""]'),
      )
      const activeEditable = Boolean(
        activeEl?.isContentEditable ||
          activeEl?.closest?.('[contenteditable="true"], [contenteditable=""]'),
      )
      if (
        shouldSuppressChartViewportKeydown({
          targetTagName: target?.tagName ?? null,
          targetIsContentEditable: targetEditable,
          activeElementTagName: activeEl?.tagName ?? null,
          activeElementIsContentEditable: activeEditable,
          hasOpenDomModal,
          hasOpenStoreModal,
          isAgentFullscreen,
        })
      ) {
        return
      }

      if ((e.key === 'Delete' || e.key === 'Backspace') && selectedDrawingRef.current) {
        e.preventDefault()
        deleteSelectedDrawingById(selectedDrawingRef.current.id)
        return
      }

      if (e.key === 'Escape') {
        setContextMenu(null)
        setQuickRuler(null)
        if (replaySelectingCutRef.current) {
          setReplaySelectingCut(false)
        }
        if (inProgressDrawingIdRef.current && chartRef.current) {
          removeUserOverlaysProgrammatically(chartRef.current, {
            id: inProgressDrawingIdRef.current,
            groupId: 'user_drawings',
          })
          inProgressDrawingIdRef.current = null
        }
        if (st.activeDrawingTool) {
          setActiveDrawingTool(null)
        }
        if (selectedDrawingRef.current) {
          setSelectedDrawing(null)
        }
        return
      }

      if ((e.metaKey || e.ctrlKey) && !e.shiftKey && (e.code === 'KeyZ' || e.key.toLowerCase() === 'z')) {
        if (undoStackRef.current.length > 0) {
          e.preventDefault()
          handleUndoDrawing()
        } else if (useWorkspaceStore.getState().undoIndicatorChange()) {
          e.preventDefault()
        }
        return
      }

      if (
        (e.metaKey || e.ctrlKey) &&
        ((e.shiftKey && (e.code === 'KeyZ' || e.key.toLowerCase() === 'z')) ||
          (!e.shiftKey && (e.code === 'KeyY' || e.key.toLowerCase() === 'y')))
      ) {
        if (redoStackRef.current.length > 0) {
          e.preventDefault()
          handleRedoDrawing()
        } else if (useWorkspaceStore.getState().redoIndicatorChange()) {
          e.preventDefault()
        }
        return
      }

      // Use `e.code === 'KeyR'` so macOS `Option+R` (which produces `®`) works reliably (`BUG-021`)!
      if (e.altKey && !e.ctrlKey && !e.metaKey && (e.code === 'KeyR' || e.key.toLowerCase() === 'r')) {
        e.preventDefault()
        handleResetView()
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [
    isActive,
    deleteSelectedDrawingById,
    handleResetView,
    handleUndoDrawing,
    handleRedoDrawing,
    setActiveDrawingTool,
    setReplaySelectingCut,
  ])

  // 15b. CustomEvent `window` Drawing Undo/Redo Bridge for `TopHeader` `[↶] [↷]` & `⌘K` (`[UX-04]`)
  useEffect(() => {
    if (typeof window === 'undefined') return
    const isTargetActivePane = () => {
      if (isActiveRef.current) return true
      const st = useWorkspaceStore.getState()
      return (
        paneRef.current.slotId ===
        resolveEffectiveActiveSlotId({
          uiMode: st.uiMode,
          activeSlotId: st.activeSlotId,
          replay: st.replay,
        })
      )
    }
    const onUndoEvent = (ev: Event) => {
      if (!isTargetActivePane()) return
      if (undoStackRef.current.length > 0) {
        ev.preventDefault()
        handleUndoDrawing()
      } else if (!ev.cancelable) {
        useWorkspaceStore.getState().undoIndicatorChange()
      }
    }
    const onRedoEvent = (ev: Event) => {
      if (!isTargetActivePane()) return
      if (redoStackRef.current.length > 0) {
        ev.preventDefault()
        handleRedoDrawing()
      } else if (!ev.cancelable) {
        useWorkspaceStore.getState().redoIndicatorChange()
      }
    }
    window.addEventListener(SUMI_DRAWING_UNDO_EVENT, onUndoEvent)
    window.addEventListener('sumi:chart-undo', onUndoEvent)
    window.addEventListener(SUMI_DRAWING_REDO_EVENT, onRedoEvent)
    window.addEventListener('sumi:chart-redo', onRedoEvent)
    return () => {
      window.removeEventListener(SUMI_DRAWING_UNDO_EVENT, onUndoEvent)
      window.removeEventListener('sumi:chart-undo', onUndoEvent)
      window.removeEventListener(SUMI_DRAWING_REDO_EVENT, onRedoEvent)
      window.removeEventListener('sumi:chart-redo', onRedoEvent)
    }
  }, [handleUndoDrawing, handleRedoDrawing])

  // ─── Floating Drawing Toolbar Handlers ────────────────────────────────────

  const updateSelectedStyle = (patch: Partial<SelectedDrawingState>) => {
    const cur = selectedDrawingRef.current
    const chart = chartRef.current
    if (!cur || !chart) return
    const [existing] = chart.getOverlays({ id: cur.id, groupId: 'user_drawings' })
    const beforeRec = existing
      ? overlayToRecord(existing, paneRef.current.ticker, Date.now(), paneRef.current.adjustment)
      : null
    const next: SelectedDrawingState = { ...cur, ...patch }
    const styles = buildDrawingStylesPatch(next.color, next.size, next.lineStyle)
    chart.overrideOverlay({
      id: cur.id,
      groupId: 'user_drawings',
      styles,
      lock: next.lock,
    })
    setSelectedDrawing(next)
    const [updated] = chart.getOverlays({ id: cur.id, groupId: 'user_drawings' })
    if (updated) {
      const afterRec = overlayToRecord(
        updated,
        paneRef.current.ticker,
        Date.now(),
        paneRef.current.adjustment,
      )
      if (beforeRec) {
        undoStackRef.current = [...undoStackRef.current.slice(-29), { kind: 'modified', before: beforeRec, after: afterRec }]
        redoStackRef.current = []
      }
      void api.upsertDrawing(afterRec)
      drawingSyncBus.emit({
        kind: 'upsert',
        sourceSlotId: paneRef.current.slotId,
        ticker: paneRef.current.ticker,
        record: afterRec,
      })
    }
  }

  const handleUpdateSelectedText = (nextText: string) => {
    const cur = selectedDrawingRef.current
    const chart = chartRef.current
    if (!cur || !chart) return
    const [existing] = chart.getOverlays({ id: cur.id, groupId: 'user_drawings' })
    const beforeRec = existing
      ? overlayToRecord(existing, paneRef.current.ticker, Date.now(), paneRef.current.adjustment)
      : null
    chart.overrideOverlay({
      id: cur.id,
      groupId: 'user_drawings',
      extendData: nextText,
    })
    setSelectedDrawing({ ...cur, text: nextText })
    const [updated] = chart.getOverlays({ id: cur.id, groupId: 'user_drawings' })
    if (updated) {
      const afterRec = overlayToRecord(
        updated,
        paneRef.current.ticker,
        Date.now(),
        paneRef.current.adjustment,
      )
      if (beforeRec) {
        undoStackRef.current = [...undoStackRef.current.slice(-29), { kind: 'modified', before: beforeRec, after: afterRec }]
        redoStackRef.current = []
      }
      void api.upsertDrawing(afterRec)
      drawingSyncBus.emit({
        kind: 'upsert',
        sourceSlotId: paneRef.current.slotId,
        ticker: paneRef.current.ticker,
        record: afterRec,
      })
    }
  }

  const handleShiftQuickRulerClick = (e: React.MouseEvent<HTMLDivElement>) => {
    if (replaySelectingCut) return
    if (!e.shiftKey) {
      if (quickRuler) setQuickRuler(null)
      return
    }
    const chart = chartRef.current
    const el = containerRef.current
    if (!chart || !el) return
    const rect = el.getBoundingClientRect()
    const x = e.clientX - rect.left
    const y = e.clientY - rect.top
    const converted = chart.convertFromPixel([{ x, y }], { paneId: 'candle_pane' })
    const pt = Array.isArray(converted) ? converted[0] : converted
    const price = typeof pt?.value === 'number' && Number.isFinite(pt.value) ? pt.value : null
    const dataList = chart.getDataList()
    const idx =
      typeof pt?.dataIndex === 'number' && Number.isFinite(pt.dataIndex)
        ? Math.max(0, Math.min(dataList.length - 1, Math.round(pt.dataIndex)))
        : dataList.length - 1
    const ts = typeof pt?.timestamp === 'number' ? pt.timestamp : (dataList[idx]?.timestamp ?? Date.now())
    if (price === null) return

    const sample = { x, y, price, ts, idx }
    setQuickRuler((prev) => (!prev || prev.p2 ? { p1: sample, p2: null } : { p1: prev.p1, p2: sample }))
  }

  const handleCloneSelectedDrawing = () => {
    const cur = selectedDrawingRef.current
    const chart = chartRef.current
    if (!cur || !chart) return
    const [existing] = chart.getOverlays({ id: cur.id, groupId: 'user_drawings' })
    if (!existing) return
    const clonedPoints = existing.points.map((pt) => ({
      ...pt,
      value: typeof pt.value === 'number' ? pt.value * 1.012 : pt.value,
    }))
    const newId = `clone_${Date.now()}_${Math.floor(Math.random() * 1000)}`
    const created = chart.createOverlay({
      id: newId,
      name: existing.name,
      groupId: 'user_drawings',
      paneId: existing.paneId || 'candle_pane',
      points: clonedPoints,
      styles: (existing.styles as Record<string, unknown> | undefined) ?? undefined,
      extendData: existing.extendData ?? undefined,
      lock: false,
      visible: true,
      mode: existing.mode,
      ...attachDrawingCallbacks(false),
    })
    if (typeof created === 'string') {
      const [ov] = chart.getOverlays({ id: created, groupId: 'user_drawings' })
      if (ov) {
        const rec = overlayToRecord(
          ov,
          paneRef.current.ticker,
          Date.now(),
          paneRef.current.adjustment,
        )
        undoStackRef.current = [...undoStackRef.current.slice(-29), { kind: 'created', record: rec }]
        redoStackRef.current = []
        void api.upsertDrawing(rec)
        drawingSyncBus.emit({
          kind: 'upsert',
          sourceSlotId: paneRef.current.slotId,
          ticker: paneRef.current.ticker,
          record: rec,
        })
        setSelectedDrawing(extractSelectedState(ov))
      }
    }
  }

  // ─── Interactive Scissor Curtain Handlers (Bar Replay) ────────────────────

  const resolveTimestampAtX = (x: number): number | null => {
    const chart = chartRef.current
    if (!chart) return null
    const dataList = chart.getDataList()
    if (dataList.length === 0) return null

    const converted = chart.convertFromPixel([{ x }], { paneId: 'candle_pane' })
    const pt = Array.isArray(converted) ? converted[0] : converted
    if (typeof pt?.timestamp === 'number' && Number.isFinite(pt.timestamp)) {
      return pt.timestamp
    }
    if (typeof pt?.dataIndex === 'number' && Number.isFinite(pt.dataIndex)) {
      const clampedIdx = Math.max(1, Math.min(dataList.length - 1, Math.round(pt.dataIndex)))
      return dataList[clampedIdx]?.timestamp ?? null
    }
    return dataList[Math.max(1, Math.floor(dataList.length / 2))]?.timestamp ?? null
  }

  // Initialize Scissor Curtain cleanly at 55% width whenever cut-picking starts
  useEffect(() => {
    if (!isActive || !replaySelectingCut) return
    const el = containerRef.current
    if (!el) return
    const rect = el.getBoundingClientRect()
    const x = Math.max(24, Math.round(rect.width * 0.55))
    if (curtainLineRef.current) {
      curtainLineRef.current.style.transform = `translate3d(${x}px, 0, 0)`
      curtainLineRef.current.style.opacity = '1'
    }
    if (curtainMaskRef.current) {
      curtainMaskRef.current.style.left = `${x}px`
      curtainMaskRef.current.style.opacity = '1'
    }
    const ts = resolveTimestampAtX(x)
    curtainHoverTsRef.current = ts
    if (curtainBadgeRef.current) {
      curtainBadgeRef.current.textContent =
        ts !== null ? `✂ ${formatScissorDate(ts, paneRef.current.interval)}` : '✂ Di chuyển chuột để chọn điểm cắt'
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isActive, replaySelectingCut])

  const handleCurtainPointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const el = containerRef.current
    if (!el) return
    const rect = el.getBoundingClientRect()
    const x = Math.max(8, Math.min(e.clientX - rect.left, Math.max(8, rect.width - 68)))

    if (curtainLineRef.current) {
      curtainLineRef.current.style.transform = `translate3d(${x}px, 0, 0)`
      curtainLineRef.current.style.opacity = '1'
    }
    if (curtainMaskRef.current) {
      curtainMaskRef.current.style.left = `${x}px`
      curtainMaskRef.current.style.opacity = '1'
    }

    const ts = resolveTimestampAtX(x)
    curtainHoverTsRef.current = ts
    if (curtainBadgeRef.current) {
      curtainBadgeRef.current.textContent =
        ts !== null ? `✂ ${formatScissorDate(ts, paneRef.current.interval)}` : '✂ Chọn nến cắt'
    }
  }

  const handleCurtainClick = (e: React.MouseEvent<HTMLDivElement>) => {
    e.stopPropagation()
    const el = containerRef.current
    if (!el) return
    const rect = el.getBoundingClientRect()
    const x = Math.max(8, Math.min(e.clientX - rect.left, Math.max(8, rect.width - 68)))
    const ts = resolveTimestampAtX(x) ?? curtainHoverTsRef.current
    if (ts === null) return

    if (replayActiveRef.current) {
      void jumpReplay(ts)
    } else {
      void startReplay(ts)
    }
  }

  // ─── Right-Click Context Menu & Double-Click Y-Axis Auto-fit ──────────────

  const handleContextMenu = (e: React.MouseEvent<HTMLDivElement>) => {
    e.preventDefault()
    onActivate()
    const chart = chartRef.current
    const el = containerRef.current
    if (!chart || !el) return

    const rect = el.getBoundingClientRect()
    const localX = e.clientX - rect.left
    const localY = e.clientY - rect.top
    const hasBars = chart.getDataList().length > 0
    const candleMainSize = chart.getSize('candle_pane', 'main')
    const candleTopPx = candleMainSize?.top ?? 0
    const candleBottomPx =
      candleMainSize && candleMainSize.height > 0
        ? candleMainSize.top + candleMainSize.height
        : candlePaneAnchor.candleHeightPx > 0
          ? candlePaneAnchor.candleHeightPx
          : rect.height
    const isInsideCandlePane = localY >= candleTopPx && localY <= candleBottomPx
    const converted = chart.convertFromPixel([{ x: localX, y: localY }], { paneId: 'candle_pane' })
    const pt = Array.isArray(converted) ? converted[0] : converted
    const rawValue = typeof pt?.value === 'number' && Number.isFinite(pt.value) ? pt.value : null
    const price =
      hasBars &&
      isInsideCandlePane &&
      rawValue !== null &&
      (isSyntheticFormulaTicker(pane.ticker) || rawValue > 0)
        ? rawValue
        : null
    const timestamp = hasBars ? resolveTimestampAtX(localX) : null
    const prec = chart.getSymbol()?.pricePrecision ?? 0
    const priceLabel =
      price !== null
        ? price.toLocaleString('en-US', {
            minimumFractionDigits: prec,
            maximumFractionDigits: prec,
          })
        : '—'

    setContextMenu({
      x: e.clientX,
      y: e.clientY,
      price,
      timestamp,
      priceLabel,
      hasSelectedDrawing: Boolean(selectedDrawingRef.current),
    })
  }

  const handleCanvasDoubleClick = (e: React.MouseEvent<HTMLDivElement>) => {
    const el = containerRef.current
    if (!el) return
    const rect = el.getBoundingClientRect()
    const localX = e.clientX - rect.left
    // Right Y-axis strip (approx. right 78px): TradingView Auto-fit Y-axis!
    if (localX >= rect.width - 78) {
      handleAutoFitYAxis()
    }
  }

  const shortSymbol = pane.ticker.includes(':') ? pane.ticker.split(':')[1] : pane.ticker
  const exchangeCode = pane.ticker.includes(':') ? pane.ticker.split(':')[0] : ''

  const isBlindUnrevealedNow = Boolean(
    (replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed) ||
      pane.ticker.startsWith('MÃ ẨN'),
  )
  const rawShort = (pane.ticker.split(':').pop() ?? pane.ticker).trim().toUpperCase()
  const canShowPlanNote =
    !isBlindUnrevealedNow &&
    !isSyntheticFormulaTicker(pane.ticker) &&
    rawShort !== 'VNINDEX' &&
    rawShort !== 'VN30'
  const rawSavedNote = canShowPlanNote
    ? resolveSymbolPlanNote(symbolPlanNotes, pane.ticker)
    : null
  const replayQuickAsOf = replay?.active ? workspaceEffectiveCausalAsOf : null
  const savedNoteYmd = rawSavedNote ? timestampMsToIctYmd(rawSavedNote.updatedAtMs) : null
  const suppressFuturePlanNoteInReplay = Boolean(
    replay?.active &&
      replayQuickAsOf &&
      rawSavedNote &&
      savedNoteYmd &&
      savedNoteYmd > replayQuickAsOf,
  )
  const savedNote = suppressFuturePlanNoteInReplay ? null : rawSavedNote
  const fmtNoteVnd = (v: number | null) =>
    v && v > 0 ? formatPlanPriceLabel(v, pane.ticker) : null
  const openEditor = (ev: React.MouseEvent) => {
    ev.stopPropagation()
    if (!planNotePopoverOpen) {
      setPlanDraftStance(savedNote?.stance ?? 'BUY_WATCH')
      setPlanDraftTrigger(
        savedNote?.triggerPriceVnd ? String(savedNote.triggerPriceVnd) : '',
      )
      setPlanDraftSl(savedNote?.stopLossVnd ? String(savedNote.stopLossVnd) : '')
      setPlanDraftTp(savedNote?.targetPriceVnd ? String(savedNote.targetPriceVnd) : '')
      setPlanDraftText(savedNote?.noteVi ?? '')
    }
    setPlanNotePopoverOpen((v) => !v)
  }
  const parseOptVnd = (s: string): number | null => {
    const c = s.replace(/[,_\sđĐ]/g, '').trim()
    if (!c) return null
    const n = Number(c)
    return Number.isFinite(n) && n > 0 ? Math.round(n * 100) / 100 : null
  }

  const activeRealCamp =
    !isBlindUnrevealedNow &&
    inspectedRealCampaign &&
    inspectedRealCampaign.symbol.toUpperCase() === rawShort
      ? inspectedRealCampaign
      : null

  const activeAutoCamp =
    !isBlindUnrevealedNow &&
    inspectedAutonomousCampaign &&
    inspectedAutonomousCampaign.campaign.ticker.toUpperCase() === pane.ticker.toUpperCase() &&
    pane.interval === '1D'
      ? inspectedAutonomousCampaign
      : null

  const isCandleMaximized = pane.maximizedPaneId === 'candle_pane'
  const showZenRestoreHere =
    proZenMode && (!isMultiPane || pane.slotId === effectiveActiveSlotId)

  const hasActiveQuickStripChips = Boolean(
    showZenRestoreHere ||
      savedNote ||
      planNotePopoverOpen ||
      (compareTickers && compareTickers.length > 0) ||
      activeRealCamp ||
      activeAutoCamp,
  )

  useEffect(() => {
    scheduleSafeResize()
  }, [hasActiveQuickStripChips, isMultiPane, scheduleSafeResize])

  return (
    <div
      ref={rootRef}
      data-slot-id={pane.slotId}
      onMouseDown={onActivate}
      onContextMenu={handleContextMenu}
      className="relative flex flex-col w-full h-full min-w-0 min-h-0 overflow-hidden"
      style={{
        backgroundColor: 'var(--tv-bg-chart)',
        outline: isMultiPane && isActive ? '1.5px solid var(--tv-accent)' : '1px solid var(--tv-border)',
        outlineOffset: '-1.5px',
      }}
    >
      {/* Multi-Chart Pane Header Strip: clear Symbol + independent Timeframe switcher + compact `+ Kế hoạch` when QuickStrip auto-collapses to 0px (`[P1-01]`) */}
      {isMultiPane && (
        <div
          className="flex items-center justify-between gap-1.5 px-2 shrink-0 select-none"
          style={{
            height: 26,
            backgroundColor: isActive
              ? 'color-mix(in srgb, var(--tv-accent) 12%, var(--tv-bg-panel))'
              : 'var(--tv-bg-panel)',
            borderBottom: '1px solid var(--tv-border)',
          }}
        >
          <div className="flex items-center gap-1.5 min-w-0 text-[11px]">
            <span className="font-semibold truncate">{shortSymbol}</span>
            {exchangeCode && (
              <span className="text-[10px]" style={{ color: 'var(--tv-text-secondary)' }}>
                {exchangeCode}
              </span>
            )}
            <span
              className="px-1 py-0 rounded text-[10px] font-semibold"
              style={{ backgroundColor: 'var(--tv-accent-soft)', color: 'var(--tv-accent-text)' }}
            >
              {pane.interval === '1h' ? '1H' : pane.interval === '4h' ? '4H' : pane.interval}
            </span>
            {!hasActiveQuickStripChips && canShowPlanNote && !suppressFuturePlanNoteInReplay && (
              <button
                type="button"
                data-testid="multipane-header-plan-note-add-btn"
                onClick={openEditor}
                className="inline-flex items-center gap-0.5 min-w-[24px] min-h-[24px] h-[24px] px-1.5 rounded text-[10px] font-semibold border cursor-pointer shrink-0"
                style={{
                  backgroundColor: 'var(--tv-bg-elevated)',
                  borderColor: 'var(--tv-border)',
                  color: 'var(--tv-text-secondary)',
                }}
                title={`Ghim ghi chú kế hoạch chiến thuật & đường mốc giá cho @${rawShort}`}
                aria-label={`Thêm kế hoạch cho ${rawShort}`}
              >
                <Pin className="w-2.5 h-2.5 text-[var(--tv-accent-text)]" />
                <span>+ Kế hoạch</span>
              </button>
            )}
          </div>

          <div className="flex items-center gap-0.5 shrink-0">
            {MULTI_PANE_INTERVALS.map((iv) => (
              <button
                key={iv}
                type="button"
                onClick={(e) => {
                  e.stopPropagation()
                  onActivate()
                  setActiveInterval(iv, pane.slotId)
                }}
                className="inline-flex items-center justify-center min-w-[24px] min-h-[24px] h-[24px] px-1 py-0 rounded text-[10px] border-0 cursor-pointer bg-transparent"
                style={{
                  color: pane.interval === iv ? 'var(--tv-accent-text)' : 'var(--tv-text-secondary)',
                  backgroundColor: pane.interval === iv ? 'var(--tv-accent-soft)' : 'transparent',
                  fontWeight: pane.interval === iv ? 600 : 400,
                }}
              >
                {iv === '1h' ? '1H' : iv === '4h' ? '4H' : iv}
              </button>
            ))}
            {!hasActiveQuickStripChips && pane.indicators.some((ind) => !ind.isMain) && (
              <button
                type="button"
                data-testid="pane-window-maximize-candle_pane"
                aria-pressed={isCandleMaximized}
                aria-label={
                  isCandleMaximized
                    ? 'Khôi phục các khung chỉ báo phụ'
                    : 'Phóng to khung nến chính 100%'
                }
                title={
                  isCandleMaximized
                    ? 'Khôi phục các khung chỉ báo phụ (⤡)'
                    : 'Phóng to khung nến chính 100% (⤢)'
                }
                onClick={(e) => {
                  e.stopPropagation()
                  toggleChartSubPaneMaximized(pane.slotId, 'candle_pane')
                }}
                className="ml-0.5 inline-flex items-center justify-center min-w-[24px] w-[24px] min-h-[24px] h-[24px] rounded border cursor-pointer p-0"
                style={{
                  backgroundColor: isCandleMaximized ? 'var(--tv-accent-soft)' : 'transparent',
                  borderColor: isCandleMaximized ? 'var(--tv-accent)' : 'transparent',
                  color: isCandleMaximized ? 'var(--tv-accent-text)' : 'var(--tv-text-secondary)',
                }}
              >
                {isCandleMaximized ? (
                  <Minimize2 aria-hidden="true" className="w-3 h-3" />
                ) : (
                  <Maximize2 aria-hidden="true" className="w-3 h-3" />
                )}
              </button>
            )}
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation()
                toggleMaximizeSlot(pane.slotId)
              }}
              className="ml-0.5 inline-flex items-center justify-center min-w-[24px] w-[24px] min-h-[24px] h-[24px] rounded border-0 cursor-pointer bg-transparent text-[var(--tv-text-secondary)] hover:text-[var(--tv-accent-text)]"
              title={maximizedSlotId === pane.slotId ? 'Thu gọn về lưới (Alt+Enter)' : 'Phóng to ô này (Alt+Enter)'}
              aria-label={maximizedSlotId === pane.slotId ? 'Thu gọn ô biểu đồ' : 'Phóng to ô biểu đồ'}
            >
              {maximizedSlotId === pane.slotId ? (
                <Minimize2 className="w-3 h-3" />
              ) : (
                <Maximize2 className="w-3 h-3" />
              )}
            </button>
          </div>
        </div>
      )}

      {/* `ChartQuickStrip` (`[P1-01]`):
          - Multi-pane without active chips: collapses completely to `0px` (returns up to 98px height on 4-pane grid!).
          - Single-pane without active chips: zero-height (`0px` row cost) compact top-right HUD pill (`0%` overlap with top-left OHLC legend!).
          - Any pane with active chips (`@MÃ` plan note, compareTickers, pinned campaign, Dojo/Replay badge, Zen pill, or open popover): dedicated `25px` normal-flow strip above `<canvas>`. */}
      {(!isMultiPane || hasActiveQuickStripChips) &&
        (hasActiveQuickStripChips ? (
          <div
            data-testid="chart-quick-strip"
            data-quick-strip-mode="expanded"
            className="relative z-25 flex items-center justify-between gap-1.5 px-2 shrink-0 select-none text-[11px]"
            style={{
              height: 26,
              backgroundColor: 'var(--tv-bg-panel)',
              borderBottom: '1px solid var(--tv-border)',
            }}
          >
            {/* Left Cluster: Zen Restore + Sticky Plan Note + Compare Chips + Historical/16y Campaign Summary */}
            <div className="flex items-center gap-1.5 min-w-0 flex-1">
              {showZenRestoreHere && (
                <button
                  type="button"
                  data-testid="pro-zen-restore-pill"
                  onClick={(e) => {
                    e.stopPropagation()
                    toggleZenChartMode()
                  }}
                  className="inline-flex items-center gap-1 min-w-[24px] min-h-[24px] h-[24px] px-2 rounded text-[11px] font-semibold cursor-pointer shrink-0"
                  style={{
                    backgroundColor: 'var(--tv-bg-elevated)',
                    border: '1px solid var(--tv-accent)',
                    color: 'var(--tv-text-primary)',
                  }}
                  title={`Thoát chế độ Zen Chart và khôi phục các thanh công cụ (${formatShortcut('Z', { alt: true })})`}
                  aria-label="Thoát chế độ Zen Chart"
                >
                  <span>📈 Thoát Zen Chart ({formatShortcut('Z', { alt: true })})</span>
                </button>
              )}

              {replay?.active && !isBlindUnrevealedNow && replayQuickAsOf && (
                <span
                  data-testid="chart-replay-pit-badge"
                  className="inline-flex items-center gap-1 h-[24px] px-1.5 rounded text-[11px] font-semibold shrink-0 tabular-nums"
                  style={{
                    backgroundColor: 'var(--tv-accent-soft)',
                    color: 'var(--tv-accent-text)',
                    border: '1px solid var(--tv-accent)',
                  }}
                  title={`Tường lửa nhân quả Bar Replay đang khóa tại mốc ${replayQuickAsOf} — tự động ẩn ghi chú/kế hoạch tương lai`}
                >
                  <span>⏪ Replay PIT: {replayQuickAsOf}</span>
                </span>
              )}

              {canShowPlanNote && !suppressFuturePlanNoteInReplay && (
                <div
                  ref={planPopoverWrapRef}
                  data-testid="chart-sticky-plan-note"
                  className="relative inline-flex items-center min-w-0 max-w-full"
                >
                  {savedNote ? (
                    <div
                      className={`inline-flex items-center gap-1 h-[24px] pl-1.5 pr-0.5 rounded text-[11px] min-w-0 ${
                        isMultiPane
                          ? 'max-w-[180px]'
                          : activeRealCamp || activeAutoCamp
                            ? 'max-w-[210px] xl:max-w-[360px]'
                            : 'max-w-[440px]'
                      }`}
                      style={{
                        backgroundColor: 'var(--tv-bg-elevated)',
                        border:
                          savedNote.stance === 'TRIM_WATCH'
                            ? '1px solid rgba(245, 158, 11, 0.55)'
                            : '1px solid rgba(8, 153, 129, 0.55)',
                        color: 'var(--tv-text-primary)',
                      }}
                      title={`Kế hoạch @${rawShort} [${planNoteStanceShortVi(savedNote.stance)}]${savedNote.noteVi ? `: ${savedNote.noteVi}` : ''}`}
                    >
                      <span className="truncate tabular-nums">
                        📌 <strong>{isMultiPane ? `@${rawShort}` : `Kế hoạch @${rawShort}`}</strong>{' '}
                        [{planNoteStanceShortVi(savedNote.stance)}
                        {!isMultiPane && fmtNoteVnd(savedNote.triggerPriceVnd)
                          ? ` · Mốc ${fmtNoteVnd(savedNote.triggerPriceVnd)}`
                          : ''}
                        {!isMultiPane && fmtNoteVnd(savedNote.stopLossVnd)
                          ? ` · SL ${fmtNoteVnd(savedNote.stopLossVnd)}`
                          : ''}
                        {!isMultiPane && fmtNoteVnd(savedNote.targetPriceVnd)
                          ? ` · TP ${fmtNoteVnd(savedNote.targetPriceVnd)}`
                          : ''}
                        ]{savedNote.noteVi ? `: ${savedNote.noteVi}` : ''}
                      </span>
                      <button
                        type="button"
                        data-testid="chart-sticky-plan-note-edit-btn"
                        onClick={openEditor}
                        className="inline-flex items-center justify-center gap-0.5 min-w-[24px] min-h-[24px] h-[24px] px-1 py-0 rounded text-[11px] font-semibold border-0 bg-transparent cursor-pointer shrink-0"
                        style={{ color: 'var(--tv-accent-text)' }}
                        title={`Sửa ghi chú kế hoạch @${rawShort}`}
                        aria-label={`Sửa ghi chú kế hoạch ${rawShort}`}
                      >
                        <Pencil className="w-3 h-3" />
                        {!isMultiPane && <span>Sửa</span>}
                      </button>
                    </div>
                  ) : (
                    <button
                      type="button"
                      data-testid="chart-sticky-plan-note-add-btn"
                      onClick={openEditor}
                      className="inline-flex items-center gap-1 min-w-[24px] min-h-[24px] h-[24px] px-1.5 rounded text-[11px] font-semibold border cursor-pointer shrink-0 hover:opacity-100"
                      style={{
                        backgroundColor: 'var(--tv-bg-elevated)',
                        borderColor: 'var(--tv-border)',
                        color: 'var(--tv-text-secondary)',
                      }}
                      title={`Ghim ghi chú kế hoạch chiến thuật & đường mốc giá cho @${rawShort}`}
                      aria-label={`Thêm ghi chú kế hoạch cho ${rawShort}`}
                    >
                      <Pin className="w-3 h-3 text-[var(--tv-accent-text)]" />
                      <span>{isMultiPane ? `+ KH @${rawShort}` : `+ Ghi kế hoạch @${rawShort}`}</span>
                    </button>
                  )}

                  {planNotePopoverOpen && (
                    <form
                      data-testid="chart-plan-note-popover"
                      onSubmit={(e) => {
                        e.preventDefault()
                        const triggerPriceVnd = parseOptVnd(planDraftTrigger)
                        const stopLossVnd = parseOptVnd(planDraftSl)
                        const targetPriceVnd = parseOptVnd(planDraftTp)
                        const noteVi = planDraftText.trim()
                        if (
                          !noteVi &&
                          triggerPriceVnd === null &&
                          stopLossVnd === null &&
                          targetPriceVnd === null
                        ) {
                          deleteSymbolPlanNote(pane.ticker)
                          setPlanNotePopoverOpen(false)
                          pushToast('info', `Đã gỡ kế hoạch @${rawShort}`)
                          return
                        }
                        upsertSymbolPlanNote({
                          ticker: pane.ticker,
                          stance: planDraftStance,
                          triggerPriceVnd,
                          stopLossVnd,
                          targetPriceVnd,
                          noteVi,
                        })
                        setPlanNotePopoverOpen(false)
                        pushToast('success', `📌 Đã lưu kế hoạch @${rawShort} lên biểu đồ!`)
                      }}
                      className="absolute top-full left-0 mt-1 z-40 w-[320px] rounded-md p-2.5 shadow-2xl space-y-2 text-[11px]"
                      style={{
                        backgroundColor: 'var(--tv-bg-elevated)',
                        border: '1px solid var(--tv-border)',
                        color: 'var(--tv-text-primary)',
                      }}
                    >
                      <div className="flex items-center justify-between gap-2">
                        <span className="font-bold">📌 Kế hoạch @{rawShort}</span>
                        <select
                          aria-label={`Trạng thái kế hoạch đồ thị ${rawShort}`}
                          value={planDraftStance}
                          onChange={(e) =>
                            setPlanDraftStance(e.target.value as SymbolPlanNoteStance)
                          }
                          className="min-h-[24px] px-1.5 py-0.5 rounded text-[11px] font-semibold"
                          style={{
                            backgroundColor: 'var(--tv-bg-input)',
                            color: 'var(--tv-text-primary)',
                            border: '1px solid var(--tv-border)',
                          }}
                        >
                          <option value="BUY_WATCH">🎯 Canh mua</option>
                          <option value="HOLD">🛡️ Nắm giữ</option>
                          <option value="TRIM_WATCH">✂️ Canh hạ / Chốt</option>
                          <option value="OBSERVE">👀 Quan sát</option>
                        </select>
                      </div>
                      <div className="grid grid-cols-3 gap-1 tabular-nums">
                        <input
                          type="text"
                          inputMode="numeric"
                          aria-label="Mốc giá kích hoạt trên đồ thị (VND)"
                          value={planDraftTrigger}
                          onChange={(e) => setPlanDraftTrigger(e.target.value)}
                          placeholder="Kích hoạt (đ)"
                          className="px-1.5 py-1 rounded text-[11px]"
                          style={{
                            backgroundColor: 'var(--tv-bg-input)',
                            color: 'var(--tv-text-primary)',
                            border: '1px solid var(--tv-border)',
                          }}
                        />
                        <input
                          type="text"
                          inputMode="numeric"
                          aria-label="Cắt lỗ kế hoạch trên đồ thị (VND)"
                          value={planDraftSl}
                          onChange={(e) => setPlanDraftSl(e.target.value)}
                          placeholder="SL (đ)"
                          className="px-1.5 py-1 rounded text-[11px]"
                          style={{
                            backgroundColor: 'var(--tv-bg-input)',
                            color: 'var(--tv-text-primary)',
                            border: '1px solid var(--tv-border)',
                          }}
                        />
                        <input
                          type="text"
                          inputMode="numeric"
                          aria-label="Mục tiêu TP trên đồ thị (VND)"
                          value={planDraftTp}
                          onChange={(e) => setPlanDraftTp(e.target.value)}
                          placeholder="TP (đ)"
                          className="px-1.5 py-1 rounded text-[11px]"
                          style={{
                            backgroundColor: 'var(--tv-bg-input)',
                            color: 'var(--tv-text-primary)',
                            border: '1px solid var(--tv-border)',
                          }}
                        />
                      </div>
                      <input
                        type="text"
                        aria-label="Ghi chú 1 dòng trên đồ thị"
                        value={planDraftText}
                        onChange={(e) => setPlanDraftText(e.target.value)}
                        placeholder="Ghi chú chiến thuật 1 dòng..."
                        className="w-full px-2 py-1 rounded text-[11px]"
                        style={{
                          backgroundColor: 'var(--tv-bg-input)',
                          color: 'var(--tv-text-primary)',
                          border: '1px solid var(--tv-border)',
                        }}
                      />
                      <div className="flex items-center justify-between gap-1.5">
                        {savedNote ? (
                          <button
                            type="button"
                            onClick={() => {
                              deleteSymbolPlanNote(pane.ticker)
                              setPlanNotePopoverOpen(false)
                              pushToast('info', `Đã gỡ kế hoạch @${rawShort}`)
                            }}
                            className="inline-flex items-center justify-center min-w-[24px] min-h-[26px] px-2.5 py-1 rounded text-[11px] font-semibold border bg-transparent cursor-pointer"
                            style={{
                              borderColor: 'var(--tv-border)',
                              color: 'var(--tv-down-text)',
                            }}
                          >
                            Xóa
                          </button>
                        ) : (
                          <span />
                        )}
                        <div className="flex items-center gap-1">
                          <button
                            type="button"
                            onClick={() => setPlanNotePopoverOpen(false)}
                            className="inline-flex items-center justify-center min-w-[24px] min-h-[26px] px-2.5 py-1 rounded text-[11px] border bg-transparent cursor-pointer"
                            style={{
                              borderColor: 'var(--tv-border)',
                              color: 'var(--tv-text-secondary)',
                            }}
                          >
                            Đóng
                          </button>
                          <button
                            type="submit"
                            className="inline-flex items-center justify-center min-w-[24px] min-h-[26px] px-2.5 py-1 rounded text-[11px] font-bold bg-[#047857] hover:bg-[#065F46] text-white border-0 cursor-pointer"
                          >
                            Lưu
                          </button>
                        </div>
                      </div>
                    </form>
                  )}
                </div>
              )}

              {/* Overflow-scrollable Secondary Chips (Compare + Campaign Jump Summaries) */}
              <div className="flex items-center gap-1.5 min-w-0 overflow-x-auto no-scrollbar whitespace-nowrap">
                {(compareTickers ?? []).map((tk, idx) => (
                  <span
                    key={tk}
                    className="inline-flex items-center gap-0.5 min-h-[24px] h-[24px] pl-1.5 pr-0 rounded text-[11px] font-semibold shrink-0"
                    style={{
                      backgroundColor: 'var(--tv-bg-elevated)',
                      border: `1px solid ${COMPARE_COLORS[idx % COMPARE_COLORS.length]}`,
                      color: COMPARE_COLORS[idx % COMPARE_COLORS.length],
                    }}
                  >
                    <span>vs {tk.includes(':') ? tk.split(':')[1] : tk}</span>
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation()
                        removeCompareTicker(tk, pane.slotId)
                      }}
                      className="min-w-[24px] min-h-[24px] w-[24px] h-[24px] inline-flex items-center justify-center rounded border-0 bg-transparent p-0 cursor-pointer text-current leading-none hover:bg-[var(--tv-hover)]"
                      aria-label={`Gỡ so sánh ${tk}`}
                      title={`Gỡ mã so sánh ${tk}`}
                    >
                      ×
                    </button>
                  </span>
                ))}

                {activeRealCamp && (
                  <div
                    data-testid="quick-strip-real-campaign-chip"
                    className="inline-flex items-center gap-1.5 h-[24px] pl-2 pr-0.5 rounded text-[11px] min-w-0 max-w-[390px] xl:max-w-[560px]"
                    style={{
                      backgroundColor: 'var(--tv-bg-elevated)',
                      border: '1px solid var(--tv-border)',
                      color: 'var(--tv-text-primary)',
                    }}
                    title={activeRealCamp.summaryNoteVi}
                  >
                    <span className="font-bold max-w-[170px] truncate min-w-0">
                      🪞 Chiến Dịch {activeRealCamp.symbol} ({activeRealCamp.entryDate} →{' '}
                      {activeRealCamp.exitDate ?? 'Đang mở'})
                    </span>
                    <strong
                      className="tabular-nums shrink-0"
                      style={{
                        color:
                          activeRealCamp.realizedNetPnlVnd >= 0
                            ? 'var(--tv-up-text)'
                            : 'var(--tv-down-text)',
                      }}
                    >
                      {activeRealCamp.realizedNetPnlVnd >= 0 ? '+' : ''}
                      {(activeRealCamp.realizedNetPnlVnd / 1_000_000).toFixed(2)}tr (
                      {activeRealCamp.realizedReturnPct.toFixed(1)}%)
                    </strong>
                    {!isMultiPane && activeRealCamp.mistakeCodes.length > 0 && (
                      <span className="inline-flex items-center gap-1 max-w-[170px] truncate shrink-0">
                        {activeRealCamp.mistakeCodes.slice(0, 2).map((mc) => (
                          <span
                            key={mc}
                            title={formatMistakeChipVi(mc)}
                            className="px-1 rounded text-[11px] font-bold bg-[#F23645]/20 shrink-0"
                            style={{ color: 'var(--tv-down-text)' }}
                          >
                            {mc.slice(0, 3)}
                          </span>
                        ))}
                        {activeRealCamp.mistakeCodes.length > 2 && (
                          <span
                            className="px-1 rounded text-[10px] font-bold bg-[#F23645]/15 shrink-0"
                            style={{ color: 'var(--tv-down-text)' }}
                          >
                            +{activeRealCamp.mistakeCodes.length - 2}
                          </span>
                        )}
                      </span>
                    )}
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation()
                        openLabTool('dojo_t2')
                        void startRealCampaignDojoReplay(
                          activeRealCamp.canonicalTicker,
                          activeRealCamp.entryDate,
                        )
                      }}
                      className="inline-flex items-center justify-center min-w-[24px] min-h-[24px] h-[24px] px-1.5 py-0 rounded text-[11px] font-semibold bg-[#2962FF] text-white border-0 cursor-pointer shrink-0"
                      title="Đánh lại chiến dịch này trong Phòng Tập Mù Dojo"
                    >
                      🥋 Dojo
                    </button>
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation()
                        inspectRealCampaignOnChart(null)
                      }}
                      className="inline-flex items-center justify-center min-w-[24px] min-h-[24px] w-[24px] h-[24px] p-0 rounded text-[11px] border-0 bg-transparent cursor-pointer shrink-0"
                      style={{ color: 'var(--tv-text-secondary)' }}
                      aria-label="Đóng ghim chiến dịch trên biểu đồ"
                      title="Đóng ghim chiến dịch"
                    >
                      ✕
                    </button>
                  </div>
                )}

                {activeAutoCamp && (() => {
                  const camp = activeAutoCamp.campaign
                  const evs = activeAutoCamp.events
                  const focusedIdx = Math.max(
                    0,
                    evs.findIndex((e) => e.seq === activeAutoCamp.focusedSeq),
                  )
                  const focusedEv = evs[focusedIdx] ?? evs[0]
                  if (!focusedEv) return null
                  return (
                    <div
                      data-testid="quick-strip-autonomous-campaign-chip"
                      className="inline-flex items-center gap-1.5 h-[24px] pl-2 pr-0.5 rounded text-[11px] shrink-0 tabular-nums"
                      style={{
                        backgroundColor: 'var(--tv-bg-elevated)',
                        border: '1px solid var(--tv-border)',
                        color: 'var(--tv-text-primary)',
                      }}
                      title={focusedEv.rationaleVi}
                    >
                      <span className="font-bold text-[var(--tv-accent-text)]">
                        🏛️ 16 Năm #{focusedEv.seq}
                      </span>
                      <span className="font-semibold">
                        {camp.ticker} · {focusedEv.date} · {focusedEv.trancheLabel}
                      </span>
                      <span
                        className="font-bold"
                        style={{
                          color:
                            camp.netPnlVnd >= 0 ? 'var(--tv-up-text)' : 'var(--tv-down-text)',
                        }}
                      >
                        {camp.returnPct >= 0 ? '+' : ''}
                        {camp.returnPct.toFixed(1)}%
                      </span>
                      <button
                        type="button"
                        onClick={() => {
                          const buyEv = evs.find((e) => e.actionKind === 'BUY_LO_1') ?? evs[0]
                          const sigTs =
                            buyEv?.signalBarTsMs && buyEv.signalBarTsMs < camp.entryTimestampMs
                              ? buyEv.signalBarTsMs
                              : null
                          openLabTool('dojo_t2')
                          void startCampaignDojoBlindDrill(camp, sigTs)
                        }}
                        className="inline-flex items-center justify-center min-w-[24px] min-h-[24px] h-[24px] px-1.5 py-0 rounded text-[11px] font-semibold border cursor-pointer"
                        style={{
                          backgroundColor: 'rgba(139, 92, 246, 0.16)',
                          borderColor: 'rgba(167, 139, 250, 0.45)',
                          color: 'var(--tv-purple-text)',
                        }}
                        title="Luyện Tập Mù Chiến Dịch Này (Dojo Replay)"
                      >
                        🥋 Dojo
                      </button>
                      <button
                        type="button"
                        disabled={focusedIdx <= 0}
                        onClick={() => stepAutonomousCampaignEvent(-1, pane.slotId)}
                        className="inline-flex items-center justify-center min-w-[24px] min-h-[24px] w-[24px] h-[24px] p-0 rounded text-[11px] border bg-transparent cursor-pointer disabled:opacity-40"
                        style={{ borderColor: 'var(--tv-border)', color: 'var(--tv-text-primary)' }}
                        title="Bút toán trước"
                        aria-label="Bút toán trước"
                      >
                        ◀
                      </button>
                      <span style={{ color: 'var(--tv-text-secondary)' }}>
                        {focusedIdx + 1}/{evs.length}
                      </span>
                      <button
                        type="button"
                        disabled={focusedIdx >= evs.length - 1}
                        onClick={() => stepAutonomousCampaignEvent(1, pane.slotId)}
                        className="inline-flex items-center justify-center min-w-[24px] min-h-[24px] w-[24px] h-[24px] p-0 rounded text-[11px] border bg-transparent cursor-pointer disabled:opacity-40"
                        style={{ borderColor: 'var(--tv-border)', color: 'var(--tv-text-primary)' }}
                        title="Bút toán tiếp theo"
                        aria-label="Bút toán tiếp theo"
                      >
                        ▶
                      </button>
                      <button
                        type="button"
                        onClick={clearAutonomousCampaignOverlay}
                        className="inline-flex items-center justify-center min-w-[24px] min-h-[24px] w-[24px] h-[24px] p-0 rounded text-[11px] border-0 bg-transparent cursor-pointer"
                        style={{ color: 'var(--tv-text-secondary)' }}
                        title="Ẩn lớp phủ soi chiến dịch"
                        aria-label="Ẩn lớp phủ soi chiến dịch"
                      >
                        ✕
                      </button>
                    </div>
                  )
                })()}
              </div>
            </div>

            {/* Right Cluster: Reference VN Band Summary + Data Source Badge + Main Candle Pane `[⤢ / ⤡]` Maximize */}
            <div className="flex items-center gap-1.5 shrink-0">
              {!isMultiPane &&
                !isBlindUnrevealedNow &&
                !Boolean(inspectedRealCampaign || activeAutoCamp) &&
                vnBand &&
                isVietnamTicker(pane.ticker) &&
                ['1m', '5m', '15m', '30m', '1h', '4h', '1D'].includes(pane.interval) && (() => {
                  const prec = guessPrecision(pane.ticker).pricePrecision
                  const fmtBand = (val: number) =>
                    val.toLocaleString('en-US', {
                      minimumFractionDigits: prec,
                      maximumFractionDigits: prec,
                    })
                  return (
                    <span
                      className="hidden xl:inline-flex items-center gap-1.5 px-1.5 py-0 rounded tabular-nums text-[11px]"
                      style={{
                        backgroundColor: 'var(--tv-bg-elevated)',
                        border: '1px solid var(--tv-border)',
                      }}
                    >
                      <span style={{ color: 'var(--tv-vn-ceil)' }}>Trần {fmtBand(vnBand.ceiling)}</span>
                      <span style={{ color: 'var(--tv-vn-ref)' }}>TC {fmtBand(vnBand.reference)}</span>
                      <span style={{ color: 'var(--tv-vn-floor)' }}>Sàn {fmtBand(vnBand.floor)}</span>
                    </span>
                  )
                })()}
              {dataSourceBadge && (
                <span
                  className="px-1.5 py-0 rounded text-[11px] font-medium"
                  style={{
                    backgroundColor:
                      dataSourceBadge === 'REPLAY'
                        ? 'var(--tv-accent)'
                        : 'var(--tv-bg-elevated)',
                    color: dataSourceBadge === 'REPLAY' ? '#FFFFFF' : 'var(--tv-text-secondary)',
                    border: '1px solid var(--tv-border)',
                  }}
                >
                  {dataSourceBadge}
                </span>
              )}
              <button
                type="button"
                data-testid="pane-window-maximize-candle_pane"
                aria-pressed={isCandleMaximized}
                aria-label={
                  isCandleMaximized
                    ? 'Khôi phục các khung chỉ báo phụ'
                    : 'Phóng to khung nến chính 100%'
                }
                title={
                  isCandleMaximized
                    ? 'Khôi phục các khung chỉ báo phụ (⤡)'
                    : 'Phóng to khung nến chính 100% (⤢)'
                }
                onClick={(e) => {
                  e.stopPropagation()
                  toggleChartSubPaneMaximized(pane.slotId, 'candle_pane')
                }}
                className="inline-flex items-center justify-center w-[24px] h-[24px] min-w-[24px] min-h-[24px] rounded border cursor-pointer p-0"
                style={{
                  backgroundColor: isCandleMaximized ? 'var(--tv-accent-soft)' : 'var(--tv-bg-elevated)',
                  borderColor: isCandleMaximized ? 'var(--tv-accent)' : 'var(--tv-border)',
                  color: isCandleMaximized ? 'var(--tv-accent-text)' : 'var(--tv-text-secondary)',
                }}
              >
                {isCandleMaximized ? (
                  <Minimize2 aria-hidden="true" className="w-3.5 h-3.5" />
                ) : (
                  <Maximize2 aria-hidden="true" className="w-3.5 h-3.5" />
                )}
              </button>
            </div>
          </div>
        ) : (
          <div
            data-testid="chart-quick-strip"
            data-quick-strip-mode="floating-pill"
            className="relative z-25 h-0 shrink-0 overflow-visible pointer-events-none select-none"
          >
            <div
              className="pointer-events-auto absolute top-[4px] inline-flex items-center gap-1 px-1 py-0.5 rounded text-[11px]"
              style={{
                right: `${candlePaneAnchor.yAxisWidthPx + 6}px`,
                backgroundColor: 'color-mix(in srgb, var(--tv-bg-panel) 88%, transparent)',
                border: '1px solid color-mix(in srgb, var(--tv-border) 82%, transparent)',
              }}
            >
              {canShowPlanNote && !suppressFuturePlanNoteInReplay && (
                <div
                  ref={planPopoverWrapRef}
                  data-testid="chart-sticky-plan-note"
                  className="relative inline-flex items-center"
                >
                  <button
                    type="button"
                    data-testid="chart-sticky-plan-note-add-btn"
                    onClick={openEditor}
                    className="inline-flex items-center gap-1 min-w-[24px] min-h-[24px] h-[24px] px-1.5 rounded text-[11px] font-semibold border-0 bg-transparent hover:bg-[var(--tv-hover)] cursor-pointer shrink-0"
                    style={{ color: 'var(--tv-text-secondary)' }}
                    title={`Ghim ghi chú kế hoạch chiến thuật & đường mốc giá cho @${rawShort}`}
                    aria-label={`Thêm ghi chú kế hoạch cho ${rawShort}`}
                  >
                    <Pin className="w-3 h-3 text-[var(--tv-accent-text)]" />
                    <span>+ Kế hoạch @{rawShort}</span>
                  </button>
                </div>
              )}
              {dataSourceBadge && (
                <span
                  className="px-1.5 py-0 rounded text-[10.5px] font-medium"
                  style={{
                    backgroundColor:
                      dataSourceBadge === 'REPLAY'
                        ? 'var(--tv-accent)'
                        : 'var(--tv-bg-elevated)',
                    color: dataSourceBadge === 'REPLAY' ? '#FFFFFF' : 'var(--tv-text-secondary)',
                    border: '1px solid var(--tv-border)',
                  }}
                >
                  {dataSourceBadge}
                </span>
              )}
              <button
                type="button"
                data-testid="pane-window-maximize-candle_pane"
                aria-pressed={isCandleMaximized}
                aria-label={
                  isCandleMaximized
                    ? 'Khôi phục các khung chỉ báo phụ'
                    : 'Phóng to khung nến chính 100%'
                }
                title={
                  isCandleMaximized
                    ? 'Khôi phục các khung chỉ báo phụ (⤡)'
                    : 'Phóng to khung nến chính 100% (⤢)'
                }
                onClick={(e) => {
                  e.stopPropagation()
                  toggleChartSubPaneMaximized(pane.slotId, 'candle_pane')
                }}
                className="inline-flex items-center justify-center w-[24px] h-[24px] min-w-[24px] min-h-[24px] rounded border cursor-pointer p-0"
                style={{
                  backgroundColor: isCandleMaximized ? 'var(--tv-accent-soft)' : 'var(--tv-bg-elevated)',
                  borderColor: isCandleMaximized ? 'var(--tv-accent)' : 'var(--tv-border)',
                  color: isCandleMaximized ? 'var(--tv-accent-text)' : 'var(--tv-text-secondary)',
                }}
              >
                {isCandleMaximized ? (
                  <Minimize2 aria-hidden="true" className="w-3.5 h-3.5" />
                ) : (
                  <Maximize2 aria-hidden="true" className="w-3.5 h-3.5" />
                )}
              </button>
            </div>
          </div>
        ))}

      {/* Main Chart Body Container */}
      {/* unslop-anything-ignore clickable-div */}
      <div
        className="relative flex-1 min-w-0 min-h-0 overflow-hidden"
        onClick={handleShiftQuickRulerClick}
        onDoubleClick={handleCanvasDoubleClick}
        onMouseLeave={() => crosshairBus.publish(pane.slotId, null)}
      >
        {/* Keyboard-accessible Indicator Legend Controls (visually hidden until focused, fixes `BUG-035`) */}
        {pane.indicators.length > 0 && (
          <div
            role="region"
            aria-label={`Chỉ báo trên ${pane.ticker}`}
            className="sr-only focus-within:not-sr-only focus-within:absolute focus-within:top-1 focus-within:left-2 focus-within:z-30 focus-within:flex focus-within:flex-wrap focus-within:gap-1 focus-within:p-1 focus-within:rounded"
            style={{ backgroundColor: 'var(--tv-bg-panel)', border: '1px solid var(--tv-border)' }}
          >
            {pane.indicators.map((ind) => (
              <span key={ind.id} className="inline-flex items-center gap-0.5 text-[11px]">
                <span className="font-semibold px-1">{ind.name}</span>
                <button
                  type="button"
                  className="tv-btn min-w-[24px] min-h-[24px] h-[24px] px-1.5 text-[11px]"
                  aria-label={`${ind.visible ? 'Ẩn' : 'Hiện'} chỉ báo ${ind.name}`}
                  onClick={() => updateIndicatorInActivePane(ind.id, { visible: !ind.visible }, pane.slotId)}
                >
                  {ind.visible ? 'Ẩn' : 'Hiện'}
                </button>
                <button
                  type="button"
                  className="tv-btn min-w-[24px] min-h-[24px] h-[24px] px-1.5 text-[11px]"
                  aria-label={`Cài đặt chỉ báo ${ind.name}`}
                  onClick={() => openIndicatorSettings(pane.slotId, ind.id)}
                >
                  Cài đặt
                </button>
                <button
                  type="button"
                  className="tv-btn min-w-[24px] min-h-[24px] h-[24px] px-1.5 text-[11px]"
                  aria-label={`Xóa chỉ báo ${ind.name}`}
                  onClick={() => removeIndicatorFromActivePane(ind.id, pane.slotId)}
                >
                  Xóa
                </button>
              </span>
            ))}
          </div>
        )}

        {/* TradingView Sub-Pane Window Controls Overlay (`[↑] [↓] [⌄/⌃] [⤢/⤡] [✕]`, explicit `24×24px` tap targets `[P1-02]`) */}
        {subPaneBars.map((sub) => (
          /* unslop-anything-ignore clickable-div */
          <div
            key={sub.specId}
            role="toolbar"
            aria-label={`Điều khiển cửa sổ khung phụ ${sub.name}`}
            data-testid={`subpane-window-bar-${sub.specId}`}
            onMouseDown={(e) => e.stopPropagation()}
            onClick={(e) => e.stopPropagation()}
            onDoubleClick={(e) => e.stopPropagation()}
            className="absolute z-15 inline-flex items-center gap-0.5 px-0.5 py-0 rounded select-none"
            style={{
              top: `${sub.collapsed ? Math.max(0, sub.topPx) : Math.max(1, sub.topPx + 1)}px`,
              right: `${sub.rightPx}px`,
              backgroundColor: 'color-mix(in srgb, var(--tv-bg-panel) 86%, transparent)',
              border: '1px solid color-mix(in srgb, var(--tv-border) 80%, transparent)',
            }}
          >
            <button
              type="button"
              data-testid={`subpane-move-up-${sub.specId}`}
              disabled={!sub.canMoveUp}
              aria-label={`Chuyển khung ${sub.name} lên trên`}
              title={`Chuyển khung ${sub.name} lên trên`}
              onClick={() => moveSubPaneIndicator(pane.slotId, sub.specId, 'up')}
              className="inline-flex items-center justify-center min-w-[24px] w-[24px] h-[24px] min-h-[24px] rounded border-0 bg-transparent hover:bg-[var(--tv-hover)] cursor-pointer p-0 disabled:opacity-30 disabled:cursor-not-allowed"
              style={{ color: 'var(--tv-text-secondary)' }}
            >
              <ArrowUp aria-hidden="true" className="w-3 h-3" />
            </button>
            <button
              type="button"
              data-testid={`subpane-move-down-${sub.specId}`}
              disabled={!sub.canMoveDown}
              aria-label={`Chuyển khung ${sub.name} xuống dưới`}
              title={`Chuyển khung ${sub.name} xuống dưới`}
              onClick={() => moveSubPaneIndicator(pane.slotId, sub.specId, 'down')}
              className="inline-flex items-center justify-center min-w-[24px] w-[24px] h-[24px] min-h-[24px] rounded border-0 bg-transparent hover:bg-[var(--tv-hover)] cursor-pointer p-0 disabled:opacity-30 disabled:cursor-not-allowed"
              style={{ color: 'var(--tv-text-secondary)' }}
            >
              <ArrowDown aria-hidden="true" className="w-3 h-3" />
            </button>
            <button
              type="button"
              data-testid={`subpane-collapse-${sub.specId}`}
              aria-pressed={sub.collapsed}
              aria-label={
                sub.collapsed
                  ? `Mở rộng lại khung chỉ báo ${sub.name}`
                  : `Thu gọn khung chỉ báo ${sub.name} về thanh 22px`
              }
              title={
                sub.collapsed
                  ? `Mở rộng lại khung ${sub.name} (⌃)`
                  : `Thu gọn khung ${sub.name} về 22px trả chỗ cho nến (⌄)`
              }
              onClick={() => {
                if (sub.autoCollapsed) {
                  setFocusedSubPaneSpecId(sub.specId)
                  if (pane.indicators.find((i) => i.id === sub.specId)?.collapsed) {
                    toggleSubPaneCollapsed(pane.slotId, sub.specId)
                  }
                  if (openSubPaneSlotsRef.current < 1) {
                    pushToast(
                      'info',
                      `Khung đồ thị đang ưu tiên giữ vùng nến ≥ 150px — dùng nút ⤢ nếu muốn phóng to toàn phần ${sub.name}.`,
                    )
                  }
                  return
                }
                toggleSubPaneCollapsed(pane.slotId, sub.specId)
              }}
              className="inline-flex items-center justify-center min-w-[24px] w-[24px] h-[24px] min-h-[24px] rounded border-0 bg-transparent hover:bg-[var(--tv-hover)] cursor-pointer p-0"
              style={{
                color: sub.collapsed ? 'var(--tv-accent-text)' : 'var(--tv-text-secondary)',
              }}
            >
              {sub.collapsed ? (
                <ChevronUp aria-hidden="true" className="w-3.5 h-3.5" />
              ) : (
                <ChevronDown aria-hidden="true" className="w-3.5 h-3.5" />
              )}
            </button>
            <button
              type="button"
              data-testid={`subpane-maximize-${sub.specId}`}
              aria-pressed={sub.isMaximized}
              aria-label={
                sub.isMaximized
                  ? `Khôi phục kích thước khung ${sub.name}`
                  : `Phóng to khung ${sub.name} 100%`
              }
              title={
                sub.isMaximized
                  ? `Khôi phục kích thước khung ${sub.name} (⤡)`
                  : `Phóng to khung ${sub.name} 100% (⤢)`
              }
              onClick={() => toggleChartSubPaneMaximized(pane.slotId, sub.paneId)}
              className="inline-flex items-center justify-center min-w-[24px] w-[24px] h-[24px] min-h-[24px] rounded border-0 bg-transparent hover:bg-[var(--tv-hover)] cursor-pointer p-0"
              style={{
                color: sub.isMaximized ? 'var(--tv-accent-text)' : 'var(--tv-text-secondary)',
              }}
            >
              {sub.isMaximized ? (
                <Minimize2 aria-hidden="true" className="w-3 h-3" />
              ) : (
                <Maximize2 aria-hidden="true" className="w-3 h-3" />
              )}
            </button>
            <button
              type="button"
              data-testid={`subpane-close-${sub.specId}`}
              aria-label={`Đóng khung chỉ báo ${sub.name}`}
              title={`Đóng khung chỉ báo ${sub.name} (✕)`}
              onClick={() => removeIndicatorFromActivePane(sub.specId, pane.slotId)}
              className="inline-flex items-center justify-center min-w-[24px] w-[24px] h-[24px] min-h-[24px] rounded border-0 bg-transparent hover:bg-[var(--tv-hover)] hover:text-[var(--tv-down-text)] cursor-pointer p-0"
              style={{ color: 'var(--tv-text-secondary)' }}
            >
              <X aria-hidden="true" className="w-3 h-3" />
            </button>
          </div>
        ))}

        {/* Ephemeral Shift+Click Quick Measure Ruler Overlay (Wave 5 — zero DB pollution!) */}
        {quickRuler && (() => {
          const { p1, p2 } = quickRuler
          if (!p2) {
            return (
              <div
                className="pointer-events-none absolute z-20 px-2 py-0.5 rounded text-[10px] font-semibold bg-[#2962FF] text-white shadow"
                style={{ left: Math.max(8, p1.x + 8), top: Math.max(8, p1.y - 22) }}
              >
                Shift+Click điểm thứ 2 để đo (Esc để hủy)
              </div>
            )
          }
          const left = Math.min(p1.x, p2.x)
          const top = Math.min(p1.y, p2.y)
          const width = Math.max(2, Math.abs(p2.x - p1.x))
          const height = Math.max(2, Math.abs(p2.y - p1.y))
          const diff = p2.price - p1.price
          const pct = p1.price !== 0 ? (diff / p1.price) * 100 : 0
          const bars = Math.abs(p2.idx - p1.idx)
          const days = Math.round(Math.abs(p2.ts - p1.ts) / 86_400_000)
          const up = diff >= 0
          const accent = up ? '#089981' : '#F23645'
          const badgeBg = up ? '#047857' : '#B91C1C'
          const prec = guessPrecision(pane.ticker).pricePrecision
          return (
            <div className="pointer-events-none absolute inset-0 z-20">
              <div
                className="absolute"
                style={{
                  left,
                  top,
                  width,
                  height,
                  backgroundColor: up ? 'rgba(8, 153, 129, 0.16)' : 'rgba(242, 54, 69, 0.16)',
                  border: `1px dashed ${accent}`,
                }}
              />
              <div
                className="absolute px-2 py-1 rounded shadow-xl text-[10.5px] font-semibold tabular-nums whitespace-nowrap"
                style={{
                  left: Math.max(8, left + width / 2 - 70),
                  top: Math.min(
                    Math.max(36, containerHeightPx - 62),
                    Math.max(8, top + height + 6),
                  ),
                  backgroundColor: badgeBg,
                  color: '#FFFFFF',
                }}
              >
                {up ? '+' : ''}
                {diff.toLocaleString('en-US', { minimumFractionDigits: prec, maximumFractionDigits: prec })} (
                {up ? '+' : ''}
                {pct.toFixed(2)}%) · {bars} nến · {days} ngày
              </div>
            </div>
          )
        })()}

        {/* Keep-out bounding box (`bottom >= 34px` above `25px` X-axis) for FloatingDrawingToolbar (`[P2-02]`) */}
        <div
          ref={drawingToolbarBoundsRef}
          aria-hidden="true"
          className="pointer-events-none absolute inset-x-0 top-0 bottom-[34px]"
        />

        {/* Floating Drawing Toolbar (appears when a user drawing is selected, hidden when a sub-pane is maximized!) */}
        {isActive &&
          selectedDrawing &&
          !replaySelectingCut &&
          (!pane.maximizedPaneId || pane.maximizedPaneId === 'candle_pane') && (
          <FloatingDrawingToolbar
            selected={selectedDrawing}
            boundsRef={drawingToolbarBoundsRef}
            onChangeColor={(color) => updateSelectedStyle({ color })}
            onChangeSize={(size) => updateSelectedStyle({ size })}
            onChangeLineStyle={(lineStyle) => updateSelectedStyle({ lineStyle })}
            onToggleLock={() => updateSelectedStyle({ lock: !selectedDrawing.lock })}
            onChangeText={handleUpdateSelectedText}
            onCreateAlert={() => {
              const chart = chartRef.current
              if (!chart) return
              const [ov] = chart.getOverlays({ id: selectedDrawing.id, groupId: 'user_drawings' })
              if (!ov || !ov.points.length) return
              const p0Val = ov.points[0]?.value ?? 0
              void createNewAlert(
                pane.ticker,
                'cross_any',
                Number(p0Val.toFixed(2)),
                `Cắt đường vẽ ${selectedDrawing.name} (${pane.ticker})`,
                {
                  alertKind: 'drawing',
                  interval: pane.interval,
                  paramsJson: {
                    drawingId: ov.id,
                    drawingName: ov.name,
                    points: ov.points.map((pt) => ({ timestamp: pt.timestamp, value: pt.value })),
                  },
                  soundEnabled: true,
                },
              )
            }}
            onOpenTradePlanner={() => {
              const chart = chartRef.current
              if (!chart) return
              const [ov] = chart.getOverlays({ id: selectedDrawing.id, groupId: 'user_drawings' })
              if (!ov || !ov.points.length) return
              const entry = ov.points[0]?.value
              const p1 = ov.points[1]?.value
              const p2 = ov.points[2]?.value
              const isShort = ov.name === 'shortPosition'
              let tp = p1
              let sl = p2
              if (typeof entry === 'number' && typeof p1 === 'number' && typeof p2 === 'number') {
                if (isShort) {
                  tp = Math.min(p1, p2)
                  sl = Math.max(p1, p2)
                } else {
                  tp = Math.max(p1, p2)
                  sl = Math.min(p1, p2)
                }
              }
              useWorkspaceStore.getState().openTradePlanner({
                ticker: pane.ticker,
                side: isShort ? 'SHORT' : 'LONG',
                entryPrice: entry,
                stopLoss: sl,
                targetPrice: tp,
              })
            }}
            onClone={handleCloneSelectedDrawing}
            onDelete={() => deleteSelectedDrawingById(selectedDrawing.id)}
          />
        )}

        {/* Interactive Scissor Curtain Overlay for Bar Replay (fixes BUG-014!) */}
        {isActive && replaySelectingCut && (
          /* unslop-anything-ignore clickable-div */
          <div
            data-testid="replay-scissor-curtain"
            onPointerMove={handleCurtainPointerMove}
            onClick={handleCurtainClick}
            className="absolute inset-0 z-20 cursor-col-resize select-none"
          >
            {/* Dimmed future region to the right of the scissor line */}
            <div
              ref={curtainMaskRef}
              className="pointer-events-none absolute top-0 bottom-0 right-0 transition-opacity duration-75"
              style={{
                left: '55%',
                opacity: 0.9,
                backgroundColor:
                  theme === 'dark' ? 'rgba(19, 23, 34, 0.58)' : 'rgba(240, 243, 250, 0.66)',
              }}
            />
            {/* Full-height vertical blue scissor guide line + date/time footer badge */}
            <div
              ref={curtainLineRef}
              className="pointer-events-none absolute top-0 bottom-0 left-0 w-0"
              style={{
                transform: 'translate3d(260px, 0, 0)',
                borderLeft: '2px solid #2962FF',
              }}
            >
              <div className="absolute top-2 -translate-x-1/2 whitespace-nowrap px-2 py-0.5 rounded text-[10.5px] font-semibold bg-[#2962FF] text-white shadow-lg">
                ✂ Nhấp để cắt nến tại đây
              </div>
              <div
                ref={curtainBadgeRef}
                className="absolute bottom-[36px] -translate-x-1/2 whitespace-nowrap px-2 py-0.5 rounded text-[10.5px] font-semibold tabular-nums bg-[#2962FF] text-white shadow-lg"
              >
                ✂ Di chuyển chuột để chọn điểm cắt
              </div>
            </div>
          </div>
        )}

        {loading && (
          <div
            className="pointer-events-none absolute bottom-[36px] left-3 z-10 px-2 py-1 rounded text-[11px]"
            style={{
              backgroundColor: 'var(--tv-bg-panel)',
              color: 'var(--tv-text-secondary)',
              border: '1px solid var(--tv-border)',
            }}
          >
            Đang nạp dữ liệu {pane.ticker}...
          </div>
        )}

        {!loading &&
          loadedBarState?.key === `${pane.ticker}|${pane.interval}|${curAdj}` &&
          loadedBarState.count === 0 && (
            <div
              data-testid="kline-empty-bars-overlay"
              className="absolute inset-0 z-10 flex items-center justify-center p-4 pointer-events-none"
            >
              <div
                className="pointer-events-auto max-w-md rounded-md p-3.5 shadow-xl space-y-2 text-center text-[11.5px]"
                style={{
                  backgroundColor: 'color-mix(in srgb, var(--tv-bg-elevated) 95%, transparent)',
                  border: '1px solid var(--tv-border)',
                  color: 'var(--tv-text-primary)',
                }}
              >
                <div className="font-semibold text-[12.5px]">
                  Chưa có dữ liệu nến khung {pane.interval} cho {pane.ticker}
                </div>
                <div className="text-[11px] leading-relaxed" style={{ color: 'var(--tv-text-secondary)' }}>
                  {offlineMode
                    ? `Chưa có dữ liệu nến khung ${pane.interval} trong bộ nhớ đệm cục bộ cho ${pane.ticker} khi đang bật Chế độ Ngoại tuyến.`
                    : ['1m', '5m', '15m', '30m', '1h', '4h'].includes(pane.interval)
                      ? `Khung intraday ${pane.interval} chưa có nến lưu cục bộ hoặc mã đang tạm dừng giao dịch trong phiên này.`
                      : `Không tìm thấy chuỗi nến ${pane.interval} cho mã hoặc biểu thức ${pane.ticker}.`}
                </div>
                <div className="flex flex-wrap items-center justify-center gap-2 pt-1">
                  {pane.interval !== '1D' && (
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation()
                        setActiveInterval('1D', pane.slotId)
                      }}
                      className="inline-flex items-center justify-center min-w-[24px] min-h-[26px] px-2.5 py-1 rounded text-[11px] font-semibold bg-[#2962FF] hover:bg-[#1E53E5] text-white border-0 cursor-pointer"
                    >
                      Chuyển về Khung Ngày (1D)
                    </button>
                  )}
                  {offlineMode ? (
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation()
                        void toggleOfflineMode().then(() => {
                          chartRef.current?.resetData()
                        })
                      }}
                      className="inline-flex items-center justify-center min-w-[24px] min-h-[26px] px-2.5 py-1 rounded text-[11px] font-semibold bg-[#047857] hover:bg-[#065F46] text-white border-0 cursor-pointer"
                    >
                      Tắt Chế độ Ngoại tuyến &amp; Tải nến
                    </button>
                  ) : (
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation()
                        chartRef.current?.resetData()
                      }}
                      className="tv-btn min-w-[24px] min-h-[26px] h-[26px] px-2.5 text-[11px]"
                    >
                      Thử tải lại nến
                    </button>
                  )}
                </div>
              </div>
            </div>
          )}

        {/* Bottom-Right TradingView Quick Toggles (`[Trần/Sàn] · [Vị thế/KH]`) + ADJ/RAW & Corporate Events Bar */}
        {(!pane.maximizedPaneId || pane.maximizedPaneId === 'candle_pane') && (
          <div
            ref={adjBarRef}
            data-testid="candle-pane-adj-bar"
            className={`absolute z-10 flex items-center gap-1.5 text-[11px] ${
              candlePaneAnchor.mainBottomPx > 40 ? '' : 'bottom-[34px] right-16'
            }`}
            style={
              candlePaneAnchor.mainBottomPx > 40
                ? {
                    top: `${Math.max(36, candlePaneAnchor.mainBottomPx - 28)}px`,
                    right: `${candlePaneAnchor.yAxisWidthPx + 10}px`,
                  }
                : undefined
            }
          >
            {!isMultiPane &&
              !(
                (replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed) ||
                pane.ticker.startsWith('MÃ ẨN')
              ) &&
              isVietnamTicker(pane.ticker) &&
              !isSyntheticFormulaTicker(pane.ticker) &&
              ['1m', '5m', '15m', '30m', '1h', '4h', '1D'].includes(pane.interval) && (
                <button
                  type="button"
                  data-testid="quick-toggle-vn-bands"
                  aria-pressed={effectiveShowVnBands}
                  aria-label={
                    effectiveShowVnBands
                      ? 'Ẩn đường biên độ Trần / TC / Sàn'
                      : 'Hiện đường biên độ Trần / TC / Sàn'
                  }
                  onClick={(e) => {
                    e.stopPropagation()
                    togglePaneVnBands(pane.slotId)
                  }}
                  className="inline-flex items-center justify-center min-w-[24px] min-h-[24px] h-[24px] px-1.5 py-0 rounded font-semibold border cursor-pointer whitespace-nowrap"
                  style={{
                    backgroundColor: effectiveShowVnBands
                      ? 'color-mix(in srgb, var(--tv-vn-ceil) 18%, var(--tv-bg-panel))'
                      : 'var(--tv-bg-panel)',
                    borderColor: effectiveShowVnBands ? 'var(--tv-vn-ceil)' : 'var(--tv-border)',
                    color: effectiveShowVnBands ? 'var(--tv-vn-ceil)' : 'var(--tv-text-secondary)',
                  }}
                  title={
                    effectiveShowVnBands
                      ? 'Đang hiện đường Trần / TC / Sàn — bấm để ẩn cho thoáng nến'
                      : 'Bấm để bật đường biên độ Trần / TC / Sàn trên đồ thị'
                  }
                >
                  Trần/Sàn
                </button>
              )}

            {!isMultiPane &&
              !(
                (replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed) ||
                pane.ticker.startsWith('MÃ ẨN')
              ) &&
              !isSyntheticFormulaTicker(pane.ticker) && (
                <button
                  type="button"
                  data-testid="quick-toggle-position-plan-lines"
                  aria-pressed={effectiveShowPositionPlanLines}
                  aria-label={
                    effectiveShowPositionPlanLines
                      ? 'Ẩn đường Vị thế và Kế hoạch trên đồ thị'
                      : 'Hiện đường Vị thế và Kế hoạch trên đồ thị'
                  }
                  onClick={(e) => {
                    e.stopPropagation()
                    togglePanePositionPlanLines(pane.slotId)
                  }}
                  className="inline-flex items-center justify-center min-w-[24px] min-h-[24px] h-[24px] px-1.5 py-0 rounded font-semibold border cursor-pointer whitespace-nowrap"
                  style={{
                    backgroundColor: effectiveShowPositionPlanLines
                      ? 'color-mix(in srgb, #089981 18%, var(--tv-bg-panel))'
                      : 'var(--tv-bg-panel)',
                    borderColor: effectiveShowPositionPlanLines ? '#089981' : 'var(--tv-border)',
                    color: effectiveShowPositionPlanLines
                      ? 'var(--tv-up-text)'
                      : 'var(--tv-text-secondary)',
                  }}
                  title={
                    effectiveShowPositionPlanLines
                      ? 'Đang hiện đường Giá vốn (GV), Stop-Loss (SL) & Mốc Kế hoạch (KH) — bấm để ẩn tạm'
                      : 'Bấm để hiện lại đường Giá vốn (GV), Stop-Loss (SL) & Mốc Kế hoạch (KH)'
                  }
                >
                  Vị thế/KH
                </button>
              )}

            {corpEvents.length > 0 && ['1D', '1W', '1M'].includes(pane.interval) && (
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation()
                  const latest = corpEvents[corpEvents.length - 1]
                  setActiveCorpEvent((prev) => (prev ? null : latest))
                }}
                className="inline-flex items-center justify-center min-w-[24px] min-h-[24px] h-[24px] px-1.5 py-0 rounded font-semibold border cursor-pointer tabular-nums"
                style={{
                  backgroundColor: 'var(--tv-bg-panel)',
                  borderColor: 'var(--tv-border)',
                  color: 'var(--tv-up-text)',
                }}
                title="Xem sự kiện quyền / cổ tức (D), chia tách (S) và kỳ BCTC (E)"
              >
                D/S/E ({corpEvents.length})
              </button>
            )}
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation()
                togglePaneAdjustment(pane.slotId)
              }}
              className="inline-flex items-center justify-center min-w-[24px] min-h-[24px] h-[24px] px-1.5 py-0 rounded font-semibold border cursor-pointer tracking-wide"
              style={{
                backgroundColor:
                  curAdj === 'splits'
                    ? 'color-mix(in srgb, var(--tv-accent) 12%, var(--tv-bg-panel))'
                    : 'var(--tv-bg-panel)',
                borderColor: curAdj === 'splits' ? 'var(--tv-accent)' : 'var(--tv-border)',
                color: curAdj === 'splits' ? 'var(--tv-accent-text)' : 'var(--tv-warn-text)',
              }}
              title={
                curAdj === 'splits'
                  ? 'Đang xem giá ĐÃ ĐIỀU CHỈNH cổ tức & chia tách (ADJ) — Nhấn để xem giá gốc (RAW)'
                  : 'Đang xem giá GỐC chưa điều chỉnh (RAW) — Nhấn để chuyển về giá điều chỉnh (ADJ)'
              }
            >
              {curAdj === 'splits' ? 'ADJ' : 'RAW'}
            </button>
          </div>
        )}

        {activeCorpEvent &&
          (() => {
            const hasRightOverlayPills = Boolean(
              effectiveShowPositionPlanLines ||
                effectiveShowVnBands ||
                alerts.some(
                  (a) =>
                    a.status === 'armed' &&
                    a.ticker.toUpperCase() === pane.ticker.toUpperCase(),
                ),
            )
            const curPaneWidthPx = containerRef.current?.clientWidth ?? 0
            const corpGeom = resolveCorporateEventPopoverGeometry(
              candlePaneAnchor.mainBottomPx,
              candlePaneAnchor.yAxisWidthPx,
              hasRightOverlayPills,
              curPaneWidthPx,
              320,
            )
            return (
              <div
                data-testid="chart-corp-events-popover"
                className={`absolute z-20 max-w-xs p-2.5 rounded-md shadow-2xl text-[11px] flex flex-col overflow-hidden gap-1 ${
                  corpGeom.anchoredAboveBar ? '' : 'bottom-14 right-16'
                }`}
                style={{
                  ...(corpGeom.anchoredAboveBar && corpGeom.bottomEdgePx !== null
                    ? {
                        top: `${corpGeom.bottomEdgePx}px`,
                        right: `${corpGeom.rightPx}px`,
                        transform: 'translateY(-100%)',
                      }
                    : {}),
                  maxHeight: `${corpGeom.maxHeightPx}px`,
                  backgroundColor: 'var(--tv-bg-elevated)',
                  border: '1px solid var(--tv-border)',
                  color: 'var(--tv-text-primary)',
                }}
              >
                <div className="flex items-center justify-between gap-2 shrink-0">
                  <span className="font-semibold">
                    Sự kiện quyền gần nhất ({corpEvents.length})
                  </span>
                  <button
                    type="button"
                    aria-label="Đóng bảng sự kiện quyền"
                    className="inline-flex items-center justify-center min-w-[24px] min-h-[24px] w-[24px] h-[24px] rounded border-0 bg-transparent hover:bg-[var(--tv-hover)] cursor-pointer text-[var(--tv-text-secondary)] p-0"
                    onClick={() => setActiveCorpEvent(null)}
                  >
                    ×
                  </button>
                </div>
                <div className="flex-1 min-h-0 overflow-y-auto tv-scroll space-y-1">
                  {[...corpEvents]
                    .reverse()
                    .slice(0, 8)
                    .map((ev, idx) => {
                      const ts = ev.timestampMs ?? ev.timestamp_ms ?? 0
                      const k = (ev.kind ?? 'D').toUpperCase()
                      const isS = k === 'S' || k === 'SPLIT'
                      const isE = k === 'E' || k === 'EARNINGS'
                      const tag = isS ? 'S' : isE ? 'E' : 'D'
                      const color = isS
                        ? 'var(--tv-purple-text)'
                        : isE
                          ? 'var(--tv-accent-text)'
                          : 'var(--tv-up-text)'
                      return (
                        <button
                          key={`${ts}_${idx}`}
                          type="button"
                          onClick={() => {
                            chartRef.current?.scrollToTimestamp(ts, 0)
                            scrollChartToTimestampCentered(chartRef.current, ts, 24)
                          }}
                          className="w-full text-left px-1.5 py-1 rounded hover:bg-[var(--tv-hover)] border-0 bg-transparent cursor-pointer text-[var(--tv-text-primary)]"
                        >
                          <div className="flex items-center justify-between gap-2">
                            <span className="font-semibold" style={{ color }}>
                              [{tag}] {ev.label}
                            </span>
                            <span
                              className="text-[10px] tabular-nums"
                              style={{ color: 'var(--tv-text-secondary)' }}
                            >
                              {ev.date}
                            </span>
                          </div>
                          <div className="text-[10px]" style={{ color: 'var(--tv-text-secondary)' }}>
                            {ev.detail}
                          </div>
                        </button>
                      )
                    })}
                </div>
              </div>
            )
          })()}

        {/* KLineChart v10 Canvas Container */}
        <div ref={containerRef} className="w-full h-full min-w-0 min-h-0" />
      </div>

      {/* Custom Right-Click Context Menu (`z-[70]`, routes live clicks to `TradePlannerModal` & Replay clicks to `[Giả lập]` Paper Broker!) */}
      {contextMenu && (
        <ChartContextMenu
          menu={contextMenu}
          ticker={pane.ticker}
          isReplayActive={Boolean(replay?.active && isThisPaneReplaying)}
          hasOpenPosition={Boolean(
            replay?.active && isThisPaneReplaying && broker?.openPosition && broker.ticker === pane.ticker,
          )}
          canToggleVnBands={
            !(
              (replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed) ||
              pane.ticker.startsWith('MÃ ẨN')
            ) &&
            isVietnamTicker(pane.ticker) &&
            !isSyntheticFormulaTicker(pane.ticker) &&
            ['1m', '5m', '15m', '30m', '1h', '4h', '1D'].includes(pane.interval)
          }
          showVnBands={effectiveShowVnBands}
          onToggleVnBands={() => togglePaneVnBands(pane.slotId)}
          canTogglePositionPlanLines={
            !(
              (replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed) ||
              pane.ticker.startsWith('MÃ ẨN')
            ) && !isSyntheticFormulaTicker(pane.ticker)
          }
          showPositionPlanLines={effectiveShowPositionPlanLines}
          onTogglePositionPlanLines={() => togglePanePositionPlanLines(pane.slotId)}
          onClose={() => setContextMenu(null)}
          onResetView={handleResetView}
          onReplayCutHere={() => {
            if (contextMenu.timestamp === null) return
            if (replay?.active) {
              void jumpReplay(contextMenu.timestamp)
            } else {
              void startReplay(contextMenu.timestamp)
            }
          }}
          onCreateAlertAtPrice={() => {
            if (contextMenu.price === null) return
            void createNewAlert(
              pane.ticker,
              'cross_any',
              Number(contextMenu.price.toFixed(2)),
              `Cảnh báo giá ${pane.ticker} chạm ${contextMenu.priceLabel}`,
            )
          }}
          onBuyLimitAtPrice={() => {
            if (contextMenu.price === null) return
            const snapped = snapPriceToVenueTick(pane.ticker, contextMenu.price)
            if (replay?.active && isThisPaneReplaying) {
              void submitQuickLimitOrder(pane.ticker, pane.interval, 'BUY', snapped)
            } else {
              openTradePlanner({
                ticker: pane.ticker,
                side: 'LONG',
                entryPrice: snapped,
              })
            }
          }}
          onSellLimitAtPrice={() => {
            if (contextMenu.price === null) return
            const snapped = snapPriceToVenueTick(pane.ticker, contextMenu.price)
            if (replay?.active && isThisPaneReplaying) {
              void submitQuickLimitOrder(pane.ticker, pane.interval, 'SELL', snapped)
            } else {
              openTradePlanner({
                ticker: pane.ticker,
                side: 'SHORT',
                entryPrice: snapped,
              })
            }
          }}
          onSetStopLossAtPrice={() => {
            if (contextMenu.price === null) return
            void submitQuickBracket('sl', contextMenu.price)
          }}
          onSetTakeProfitAtPrice={() => {
            if (contextMenu.price === null) return
            void submitQuickBracket('tp', contextMenu.price)
          }}
          onDeleteSelectedDrawing={() => {
            if (selectedDrawingRef.current) {
              deleteSelectedDrawingById(selectedDrawingRef.current.id)
            }
          }}
          onClearAllDrawings={() => {
            removeUserOverlaysProgrammatically(chartRef.current, { groupId: 'user_drawings' })
            setSelectedDrawing(null)
            undoStackRef.current = []
            redoStackRef.current = []
            void api.clearDrawings(pane.ticker)
            drawingSyncBus.emit({ kind: 'clear', sourceSlotId: pane.slotId, ticker: pane.ticker })
            bumpDrawingsVersion()
            pushToast('info', `Đã xóa toàn bộ hình vẽ trên ${pane.ticker}`)
          }}
        />
      )}
    </div>
  )
}
