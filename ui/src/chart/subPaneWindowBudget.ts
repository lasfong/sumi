import type { KLineData } from 'klinecharts'
import type {
  CompanionRoutineStatusDto,
  CorporateEventMarker,
  IntervalKey,
  MarketSlotGearboxSnapshotDto,
  SavedIndicatorSpec,
  ThemeMode,
  TopDownSymbolContextDto,
} from '../types/market'

export const BLIND_DOJO_SUPPRESSED_SUBPANE_INDICATORS: ReadonlySet<string> = new Set([
  'QMV_ACTIVE_MONEY',
  'QMV_FOREIGN_FLOW',
  'QMV_STOCK_BB',
  'FIN_PE',
  'FIN_PB',
  'FIN_ROE',
  'FIN_EPS_YOY',
])

export interface SubPaneBudgetEntry {
  collapsed: boolean
  autoCollapsed?: boolean
  heightPx: number
  minHeightPx: number
}

export interface SubPaneHeightBudgetInput {
  containerHeight: number
  isMultiPane: boolean
  preferredOpenSpecId?: string | null
  subSpecs: ReadonlyArray<{
    id: string
    visible: boolean
    collapsed?: boolean
    paneHeightPx?: number
  }>
}

export interface SubPaneHeightBudgetResult {
  minCandleHeightPx: number
  estimatedCandleHeightPx: number
  openSlotsCount: number
  heightsBySpecId: Map<string, SubPaneBudgetEntry>
}

/**
 * Pure Proportional Sub-Pane Height Budget Solver (`Zero-0px-Candle-Crush` & `Zero-Zombie-Subpane` Law):
 * 1. Guarantees `candle_pane` retains `>= 150px` (`>= 180px` in `isMultiPane` cells when space permits).
 * 2. Guarantees every open (`collapsed: false`) sub-pane is `>= 52px` tall (`50px` in `isMultiPane`) —
 *    never rendering `18..38px` half-sliced sub-panes with clipped titles or Y-axis badges!
 * 3. Auto-collapses excess lower-priority sub-panes cleanly to `22px` minimized title strips (`autoCollapsed: true`),
 *    prioritizing `preferredOpenSpecId` (user-focused `[⌃]` sub-pane) followed by top-to-bottom order.
 */
export function computeSubPaneHeightBudget(
  params: SubPaneHeightBudgetInput,
): SubPaneHeightBudgetResult {
  const { containerHeight, isMultiPane, preferredOpenSpecId = null, subSpecs } = params
  const heightsBySpecId = new Map<string, SubPaneBudgetEntry>()
  const explicitCollapsedSpecs = subSpecs.filter((s) => Boolean(s.collapsed) || s.visible === false)
  const candidateOpenSpecs = subSpecs.filter((s) => !s.collapsed && s.visible !== false)
  const separatorOverhead = subSpecs.length
  const minOpenPanePx = isMultiPane
    ? 50
    : containerHeight > 0 &&
        (containerHeight < 320 || (containerHeight >= 350 && containerHeight < 500)) &&
        subSpecs.length >= 4
      ? 48
      : 52

  for (const s of explicitCollapsedSpecs) {
    heightsBySpecId.set(s.id, {
      collapsed: true,
      autoCollapsed: false,
      heightPx: 22,
      minHeightPx: 22,
    })
  }

  const rawNetAvailAfterExplicit =
    Math.floor(containerHeight) - 26 - separatorOverhead - explicitCollapsedSpecs.length * 22
  const baseAvailForRatio = Math.max(180, rawNetAvailAfterExplicit)
  const protectedSingleChartFloor =
    !isMultiPane && containerHeight >= 350
      ? Math.min(258, Math.floor(containerHeight * 0.665))
      : 150
  const targetMinCandle = isMultiPane
    ? Math.max(180, Math.floor(baseAvailForRatio * 0.58))
    : Math.max(protectedSingleChartFloor, Math.floor(baseAvailForRatio * 0.52))
  // Ensure `minCandleHeightPx` never forces negative budget when all sub-panes collapse to `22px`
  const maxPossibleCandleWhenAll22 = Math.max(
    150,
    rawNetAvailAfterExplicit - candidateOpenSpecs.length * 22,
  )
  const minCandleHeightPx = isMultiPane
    ? Math.min(targetMinCandle, maxPossibleCandleWhenAll22)
    : Math.min(targetMinCandle, maxPossibleCandleWhenAll22)

  const totalSubBudget = Math.max(0, baseAvailForRatio - minCandleHeightPx)

  // Determine maximum count `openK` (`0..candidateOpenSpecs.length`) that fits at `>= minOpenPanePx` each
  // while the remaining `(candidateOpenSpecs.length - openK)` auto-collapse to `22px` strips!
  let openK = candidateOpenSpecs.length
  while (openK > 0) {
    const autoCollapsedCount = candidateOpenSpecs.length - openK
    const minRequired = openK * minOpenPanePx + autoCollapsedCount * 22
    if (minRequired <= totalSubBudget) {
      break
    }
    openK -= 1
  }

  // Select which `openK` candidate specs remain open (`preferredOpenSpecId` promoted first, then top-down)
  const chosenOpenIds = new Set<string>()
  if (openK > 0) {
    if (preferredOpenSpecId && candidateOpenSpecs.some((s) => s.id === preferredOpenSpecId)) {
      chosenOpenIds.add(preferredOpenSpecId)
    }
    for (const s of candidateOpenSpecs) {
      if (chosenOpenIds.size >= openK) break
      chosenOpenIds.add(s.id)
    }
  }

  const activeOpenSpecs: typeof candidateOpenSpecs = []
  let autoCollapsedTotalPx = 0
  for (const s of candidateOpenSpecs) {
    if (chosenOpenIds.has(s.id)) {
      activeOpenSpecs.push(s)
    } else {
      heightsBySpecId.set(s.id, {
        collapsed: true,
        autoCollapsed: true,
        heightPx: 22,
        minHeightPx: 22,
      })
      autoCollapsedTotalPx += 22
    }
  }

  let totalNormalPx = 0
  if (activeOpenSpecs.length > 0) {
    const openSubBudget = Math.max(
      activeOpenSpecs.length * minOpenPanePx,
      totalSubBudget - autoCollapsedTotalPx,
    )
    const defaultH = isMultiPane ? 56 : 84
    const rawHeights = activeOpenSpecs.map((s) =>
      typeof s.paneHeightPx === 'number' &&
      Number.isFinite(s.paneHeightPx) &&
      s.paneHeightPx >= minOpenPanePx
        ? Math.round(s.paneHeightPx)
        : defaultH,
    )
    const sumRaw = rawHeights.reduce((acc, h) => acc + h, 0)
    const scale = sumRaw > openSubBudget ? openSubBudget / Math.max(1, sumRaw) : 1
    const resolved = rawHeights.map((rawH) =>
      sumRaw > openSubBudget
        ? Math.max(minOpenPanePx, Math.floor(rawH * scale))
        : Math.max(minOpenPanePx, rawH),
    )
    let curSum = resolved.reduce((acc, h) => acc + h, 0)
    while (curSum > openSubBudget) {
      let maxIdx = -1
      let maxVal = minOpenPanePx
      for (let i = 0; i < resolved.length; i++) {
        if (resolved[i]! > maxVal) {
          maxVal = resolved[i]!
          maxIdx = i
        }
      }
      if (maxIdx < 0) break
      resolved[maxIdx]! -= 1
      curSum -= 1
    }
    totalNormalPx = curSum
    activeOpenSpecs.forEach((s, idx) => {
      const resolvedH = resolved[idx]!
      heightsBySpecId.set(s.id, {
        collapsed: false,
        autoCollapsed: false,
        heightPx: resolvedH,
        minHeightPx: Math.min(minOpenPanePx, resolvedH),
      })
    })
  }

  const estimatedCandleHeightPx = Math.max(
    0,
    rawNetAvailAfterExplicit - autoCollapsedTotalPx - totalNormalPx,
  )

  return {
    minCandleHeightPx,
    estimatedCandleHeightPx,
    openSlotsCount: activeOpenSpecs.length,
    heightsBySpecId,
  }
}

export function deriveFailClosedFallbackSlotGearbox(
  routineStatus: CompanionRoutineStatusDto | null | undefined,
  topDownContext: TopDownSymbolContextDto | null | undefined,
  effectiveAsOf?: string | null,
): MarketSlotGearboxSnapshotDto {
  const clampedRoutine =
    effectiveAsOf && routineStatus?.tradingDate && routineStatus.tradingDate > effectiveAsOf
      ? null
      : routineStatus
  const rawWeeklyPlan = topDownContext?.activeWeeklyScenarioPlan ?? null
  const weeklyPlan =
    effectiveAsOf && rawWeeklyPlan?.as_of && rawWeeklyPlan.as_of > effectiveAsOf
      ? null
      : rawWeeklyPlan
  const activeBranch = weeklyPlan?.scenarios?.find(
    (b) => b.scenario_code === weeklyPlan.active_scenario_code,
  )
  const branchSlots = activeBranch?.max_slots
  let maxSlots = 0
  if (clampedRoutine?.urgentOverrideActive || clampedRoutine?.guardChangeAlert) {
    maxSlots = 0
  } else {
    const code = (clampedRoutine?.nineBallCeilingCode ?? '').trim()
    let routineSlots: number | null = null
    if (code === '3/3') routineSlots = 6
    else if (code === '2/3') routineSlots = 4
    else if (code === '1/3') routineSlots = 2
    else if (code === '0/3') routineSlots = 0

    const validBranchSlots =
      typeof branchSlots === 'number' && Number.isFinite(branchSlots)
        ? Math.max(0, Math.min(6, Math.round(branchSlots)))
        : null

    if (routineSlots !== null && validBranchSlots !== null) {
      maxSlots = Math.min(routineSlots, validBranchSlots)
    } else if (routineSlots !== null) {
      maxSlots = routineSlots
    } else if (validBranchSlots !== null) {
      maxSlots = validBranchSlots
    } else {
      maxSlots = 0
    }
  }
  return {
    maxSlots,
    slotNavPct: 12.5,
    maxEquityExposurePct: maxSlots * 12.5,
    vniAboveSma20: maxSlots >= 4,
    vniAboveSma50: maxSlots >= 2,
    vnindexRv20Pct: null,
    pitBreadthAboveSma50Pct: null,
    breadthIsEstimated: true,
  }
}

/**
 * Suppresses external Yumeko/BCTC sub-panes during unrevealed Blind Dojo, and in compact multi-chart
 * mini-cells (`4-Grid` `< 320px` height) caps mounted sub-panes to top 2 so `candle_pane >= 185px`
 * while preserving `pane.indicators` untouched in `workspaceStore`.
 */
export function filterMountablePaneIndicators(params: {
  indicators: ReadonlyArray<SavedIndicatorSpec>
  isBlindPane: boolean
  isMultiPane: boolean
  containerHeight: number
  maximizedPaneId?: string | null
  focusedSubPaneSpecId?: string | null
}): SavedIndicatorSpec[] {
  const {
    indicators,
    isBlindPane,
    isMultiPane,
    containerHeight,
    maximizedPaneId,
    focusedSubPaneSpecId,
  } = params
  const blindFiltered = indicators.filter(
    (ind) => !(isBlindPane && !ind.isMain && BLIND_DOJO_SUPPRESSED_SUBPANE_INDICATORS.has(ind.name)),
  )
  const maxCompactGridSubPanes =
    isMultiPane && containerHeight > 0 && containerHeight < 320 ? 2 : Number.MAX_SAFE_INTEGER
  let keptSubCount = 0
  return blindFiltered.filter((ind) => {
    if (ind.isMain) return true
    if (maximizedPaneId === `pane_${ind.id}` || focusedSubPaneSpecId === ind.id) {
      keptSubCount += 1
      return true
    }
    if (keptSubCount >= maxCompactGridSubPanes) return false
    keptSubCount += 1
    return true
  })
}

export function resolveValidMaximizedPaneId(
  maximizedPaneId: string | null | undefined,
  subSpecs: ReadonlyArray<Pick<SavedIndicatorSpec, 'id'>>,
): string | null {
  if (maximizedPaneId === 'candle_pane') return 'candle_pane'
  if (maximizedPaneId && subSpecs.some((s) => `pane_${s.id}` === maximizedPaneId)) {
    return maximizedPaneId
  }
  return null
}

export function isSumiV4SignatureIndicatorName(name: string): boolean {
  return name === 'SUMI_V4_PA_STRUCTURE' || name === 'SUMI_V4_FLOW_PULSE'
}

export function isYumekoRealIndicatorName(name: string): boolean {
  return (
    name === 'QMV_STOCK_BB' ||
    name === 'QMV_BLACKBOX_PROXY' ||
    name === 'QMV_ACTIVE_MONEY' ||
    name === 'QMV_FOREIGN_FLOW'
  )
}

export function isFundamentalIndicatorName(name: string): boolean {
  return (
    name === 'FIN_PE' ||
    name === 'FIN_PB' ||
    name === 'FIN_ROE' ||
    name === 'FIN_EPS_YOY'
  )
}

export function buildPaneIndicatorExtendDataAndSignature(params: {
  spec: SavedIndicatorSpec
  ticker: string
  interval: IntervalKey
  curAdj: string
  theme: ThemeMode
  isMultiPane: boolean
  isBlindPane: boolean
  replayCursorMs: number | null
  effectiveAsOf?: string | null
  hasActivePositionOrPlan: boolean
  fallbackSlotGearbox: MarketSlotGearboxSnapshotDto
  yumekoSeriesVersion: number
  paneQmvNonce: number
  fundamentalsVersion: number
  effectiveKlineVisible: boolean
  adjustmentMode?: 'splits' | 'none'
  finAdj1DBars?: ReadonlyArray<KLineData> | null
  finRaw1DBars?: ReadonlyArray<KLineData> | null
  corpEvents?: ReadonlyArray<CorporateEventMarker> | null
}): {
  extendData: Record<string, unknown> | undefined
  signature: string
} {
  const {
    spec,
    ticker,
    interval,
    curAdj,
    theme,
    isMultiPane,
    isBlindPane,
    replayCursorMs,
    effectiveAsOf,
    hasActivePositionOrPlan,
    fallbackSlotGearbox,
    yumekoSeriesVersion,
    paneQmvNonce,
    fundamentalsVersion,
    effectiveKlineVisible,
    adjustmentMode = curAdj === 'none' || curAdj === 'unadjusted' || curAdj === 'raw' ? 'none' : 'splits',
    finAdj1DBars = null,
    finRaw1DBars = null,
    corpEvents = null,
  } = params

  const isSumiV4SigInd = isSumiV4SignatureIndicatorName(spec.name)
  const isYumekoRealInd = isYumekoRealIndicatorName(spec.name)
  const isFinInd = isFundamentalIndicatorName(spec.name)

  const asOfTag = effectiveAsOf ?? 'LIVE'
  const qmvRevKey = `${ticker}:${asOfTag}:${yumekoSeriesVersion}:${paneQmvNonce}:${fallbackSlotGearbox.maxSlots}`
  const adj1DStamp = finAdj1DBars && finAdj1DBars.length > 0
    ? `${finAdj1DBars.length}:${finAdj1DBars[0]?.timestamp ?? 0}:${finAdj1DBars[finAdj1DBars.length - 1]?.timestamp ?? 0}`
    : '0'
  const raw1DStamp = finRaw1DBars && finRaw1DBars.length > 0 ? `${finRaw1DBars.length}` : '0'
  const corpEvStamp = corpEvents && corpEvents.length > 0 ? `${corpEvents.length}` : '0'
  const fundaRevKey = `${ticker}:${asOfTag}:${interval}:${adjustmentMode}:${fundamentalsVersion}:${adj1DStamp}:${raw1DStamp}:${corpEvStamp}`
  const sumiV4CalcRev = `${qmvRevKey}:${interval}:${curAdj}:${isBlindPane ? 1 : 0}:${replayCursorMs ?? 'live'}`

  const extendData: Record<string, unknown> | undefined = isSumiV4SigInd
    ? {
        ticker,
        interval,
        isMultiPane,
        isBlindDrill: isBlindPane,
        replayCursorMs,
        asOf: effectiveAsOf ?? null,
        hasActivePositionOrPlan,
        marketSlotGearbox: fallbackSlotGearbox,
        calcRev: sumiV4CalcRev,
      }
    : isYumekoRealInd
      ? { ticker, asOf: effectiveAsOf ?? null, calcRev: qmvRevKey }
      : isFinInd
        ? {
            ticker,
            expectedTicker: ticker,
            asOf: effectiveAsOf ?? null,
            interval,
            adjustmentMode,
            adj1DBarsLen: finAdj1DBars?.length ?? 0,
            raw1DBarsLen: finRaw1DBars?.length ?? 0,
            corpEventsLen: corpEvents?.length ?? 0,
            // Opaque getter closure (`[NEW-P0-FIN-MERGE-01]`): `klinecharts@10.1.1` `overrideIndicator`
            // deep-merges plain arrays element-by-element without shrinking `.length`; wrapping arrays inside
            // a function swaps the reference atomically in O(1) with `0` stale tail bars across symbol switches!
            getSplitPlaneContext: () => ({
              ticker,
              adj1DBars: finAdj1DBars,
              raw1DBars: finRaw1DBars,
              corpEvents,
            }),
            calcRev: fundaRevKey,
          }
        : undefined

  const signature = JSON.stringify({
    name: spec.name,
    calcParams: spec.calcParams,
    visible: spec.visible,
    effectiveVisible: effectiveKlineVisible,
    isMain: spec.isMain,
    styles: spec.styles ?? null,
    theme,
    qmvVer: isYumekoRealInd || isSumiV4SigInd ? qmvRevKey : 0,
    v4Ctx: isSumiV4SigInd
      ? `${sumiV4CalcRev}:${isMultiPane ? 1 : 0}:${hasActivePositionOrPlan ? 1 : 0}`
      : 0,
    fundaVer: isFinInd ? fundaRevKey : 0,
  })

  return { extendData, signature }
}

/**
 * Evaluates `klinecharts@10.1.1` `YAxisImp.calcRange`'s exact `{ top, bottom }` gap branching:
 * - Values `< 1` are treated as dimensionless range multipliers (`rate = v`).
 * - Values `>= 1` are treated as PIXELS and divided by `paneHeight` (`rate = v / paneHeight`).
 *
 * Resulting screen-pixel top/bottom clearances on a pane of height `H`:
 *   `topPx = (topRate / (1 + topRate + bottomRate)) * H`
 *   `bottomPx = (bottomRate / (1 + topRate + bottomRate)) * H`
 */
export function evaluateKlineYAxisGapClearancePx(
  gap: { top: number; bottom: number },
  paneHeightPx: number,
): { topPx: number; bottomPx: number } {
  const h = Math.max(1, paneHeightPx)
  const topRate = gap.top >= 1 ? gap.top / h : gap.top
  const bottomRate = gap.bottom >= 1 ? gap.bottom / h : gap.bottom
  const denom = 1 + topRate + bottomRate
  return {
    topPx: (topRate / denom) * h,
    bottomPx: (bottomRate / denom) * h,
  }
}

function invertKlineYAxisGapRates(
  minTopClearancePx: number,
  minBottomClearancePx: number,
  effH: number,
): { top: number; bottom: number } {
  const safeH = Math.max(40, effH)
  let ft = Math.max(0.08, minTopClearancePx / safeH)
  let fb = Math.max(0.05, minBottomClearancePx / safeH)
  const maxCombinedFraction = 0.7
  if (ft + fb > maxCombinedFraction) {
    const scale = maxCombinedFraction / (ft + fb)
    ft *= scale
    fb *= scale
  }
  // In `klinecharts@10.1.1` (`YAxisImp.calcRange`), `if (topRate >= 1) topRate = topRate / height`.
  // Never emit a bare rate in `[1.0, 2.0)`: whenever `desiredRate >= 0.98`, emit inverted pixel units
  // `Math.max(2, Math.ceil(safeH * desiredRate))` so `top / height` recovers `desiredRate` smoothly!
  const denom = Math.max(0.28, 1 - ft - fb)
  const desiredTopRate = ft / denom
  const desiredBottomRate = fb / denom
  return {
    top:
      desiredTopRate < 0.98
        ? Math.round(desiredTopRate * 1000) / 1000
        : Math.max(2, Math.ceil(safeH * desiredTopRate)),
    bottom:
      desiredBottomRate < 0.98
        ? Math.round(desiredBottomRate * 1000) / 1000
        : Math.max(2, Math.ceil(safeH * desiredBottomRate)),
  }
}

/**
 * Pure pixel-height estimator for `candle_pane`'s top-left Header + OHLCV + Main Study Legends (`[DEFECT-3]`):
 * - `isMultiPane` (2/3/4-Grid): compact `36px` base + `16px` per visible main study (capped at `84px`).
 * - Single-chart (`!isMultiPane`): `44px` base (`HOSE:MÃ · 1D` + `O H L C Vol`) + per visible main study:
 *     - `SUMI_V4_PA_STRUCTURE`: `44px` when `candleHeightPx >= 230` (multi-row HUD), else `22px`
 *     - `AFC`: `24px`
 *     - `ICHIMOKU`: `28px`
 *     - Every other main study (`MA`, `EMA`, `BOLL`, `VWAP`, `PA_MEDIO_KEYLEVEL`, `PA_NUKIDA_123BO`, etc.): `20px`
 */
export function estimateMainPaneLegendHeightPx(
  indicators: ReadonlyArray<{ name: string; isMain?: boolean; visible?: boolean }>,
  isMultiPane: boolean,
  candleHeightPx: number,
): number {
  const visibleMain = indicators.filter(
    (ind) => ind.isMain !== false && ind.visible !== false,
  )
  if (isMultiPane) {
    return Math.min(84, 36 + visibleMain.length * 16)
  }
  let totalPx = 44
  for (const ind of visibleMain) {
    if (ind.name === 'SUMI_V4_PA_STRUCTURE') {
      totalPx += candleHeightPx >= 230 ? 44 : 22
    } else if (ind.name === 'AFC') {
      totalPx += 24
    } else if (ind.name === 'ICHIMOKU') {
      totalPx += 28
    } else {
      totalPx += 20
    }
  }
  return totalPx
}

/**
 * Computes pixel-safe dynamic `candle_pane` Y-axis `{ top, bottom }` gap values (algebraically inverted
 * for `klinecharts@10.1.1` `YAxisImp.calcRange`) so the highest candle wicks, `MA50` curves, and
 * `priceMark.high` callouts never overwrite the top-left multi-row header/OHLC/indicator legend
 * across `T2/T3` split-dock (`>= 215px`), `T4` (5 rows), and `T0 + AFC` (6 rows).
 */
export function computeCandlePaneYAxisGap(
  candleHeightPx: number,
  isMultiPane: boolean,
  showHighLowPriceMarks = false,
  extraTopLegendClearancePx = 0,
): { top: number; bottom: number } {
  const effH =
    Number.isFinite(candleHeightPx) && candleHeightPx > 0
      ? Math.max(140, candleHeightPx)
      : isMultiPane
        ? 200
        : 320
  const baseTopPx = (isMultiPane ? 72 : 68) + (showHighLowPriceMarks ? 20 : 0)
  const rawExtraTop =
    Number.isFinite(extraTopLegendClearancePx) &&
    extraTopLegendClearancePx > 0 &&
    effH >= (isMultiPane ? 215 : 155)
      ? extraTopLegendClearancePx
      : 0
  // Allow multi-row legends (>= 5 rows, `rawExtraTop >= 46`) up to 56% on compact 215..260px split-dock panes
  // so `topPx` always stays `>= legendHeightPx + 10px` without clipping into Row 5 / Row 6!
  const maxTopFraction = rawExtraTop >= 46 ? 0.56 : 0.48
  const maxAllowedTopPx =
    rawExtraTop > 0 ? Math.max(baseTopPx, Math.round(effH * maxTopFraction)) : baseTopPx
  const minTopClearancePx = Math.min(maxAllowedTopPx, baseTopPx + rawExtraTop)
  const minBottomClearancePx = isMultiPane ? 20 : effH < 190 ? 22 : 26
  return invertKlineYAxisGapRates(minTopClearancePx, minBottomClearancePx, effH)
}

/**
 * Computes pixel-safe dynamic sub-pane Y-axis `{ top, bottom }` gap values so oscillator curves
 * (`VOL`, `SUMI_V4_FLOW_PULSE`, `Cáo-Sói-Thỏ`) stay strictly below the `24px` sub-pane title row
 * and `SUMI_V4_FLOW_PULSE`'s Row-2 HUD pill (`45px` when pane height `>= 68px`).
 */
export function computeSubPaneYAxisGap(
  subPaneHeightPx: number,
  isFlowPulse: boolean,
): { top: number; bottom: number } {
  const effH =
    Number.isFinite(subPaneHeightPx) && subPaneHeightPx > 0 ? Math.max(46, subPaneHeightPx) : 84
  const hasSecondRowFlowHud = isFlowPulse && effH >= 68
  const minTopClearancePx = hasSecondRowFlowHud ? 49 : 28
  const minBottomClearancePx = hasSecondRowFlowHud ? 12 : 5
  return invertKlineYAxisGapRates(minTopClearancePx, minBottomClearancePx, effH)
}

/**
 * Resolves the deterministic right-edge `anchorIdx` for `chart.scrollToDataIndex(anchorIdx, 0)` (`[BLOCKER-A]`):
 * bypasses `klinecharts@10.1.1` `Animation.prototype._loop` dropped final-frame drift on 4,000-bar `2010` jumps
 * and places `targetIdx` cleanly inside the viewport with `rightContextBars` (`28`) of follow-through context.
 */
export function resolveCenteredScrollDataIndex(
  timestampsMs: ReadonlyArray<number>,
  targetTsMs: number,
  rightContextBars = 28,
): number | null {
  const n = timestampsMs.length
  if (n === 0 || !Number.isFinite(targetTsMs)) return null
  let lo = 0
  let hi = n - 1
  while (lo < hi) {
    const mid = (lo + hi) >> 1
    if (timestampsMs[mid]! < targetTsMs) {
      lo = mid + 1
    } else {
      hi = mid
    }
  }
  let targetIdx = lo
  if (targetIdx > 0) {
    const curDiff = Math.abs(timestampsMs[targetIdx]! - targetTsMs)
    const prevDiff = Math.abs(timestampsMs[targetIdx - 1]! - targetTsMs)
    if (prevDiff < curDiff) {
      targetIdx -= 1
    }
  }
  const safePad =
    Number.isFinite(rightContextBars) && rightContextBars > 0 ? Math.round(rightContextBars) : 0
  return Math.min(n - 1, Math.max(0, targetIdx + safePad))
}

/**
 * Computes `[CHART-07]` / `[BLOCKER-B]` `[D/S/E]` Corporate Events popover geometry so its bottom edge is ALWAYS
 * `<= mainBottomPx - 30` (strictly above `[D/S/E]` at `mainBottomPx - 26` and never spilling onto Sub-Pane 1)
 * while shifting `rightPx` to `yAxisWidthPx + 108` when `avoidRightOverlayPillLane` is active so right-edge
 * `GV / SL / KH / CB` price pills remain 100% visible!
 */
export function resolveCorporateEventPopoverGeometry(
  mainBottomPx: number,
  yAxisWidthPx: number,
  avoidRightOverlayPillLane = true,
  paneWidthPx = 0,
  maxPopoverWidthPx = 320,
): {
  anchoredAboveBar: boolean
  bottomEdgePx: number | null
  rightPx: number
  maxHeightPx: number
} {
  const anchoredAboveBar = Number.isFinite(mainBottomPx) && mainBottomPx > 80
  const availAboveBar = anchoredAboveBar ? Math.max(92, mainBottomPx - 36) : 200
  const maxHeightPx = anchoredAboveBar
    ? Math.min(210, availAboveBar, Math.max(56, mainBottomPx - 34))
    : Math.min(210, availAboveBar)
  const bottomEdgePx = anchoredAboveBar ? mainBottomPx - 30 : null
  const baseYAxisW = Number.isFinite(yAxisWidthPx) && yAxisWidthPx > 0 ? yAxisWidthPx : 56
  const rawRightPx = baseYAxisW + (avoidRightOverlayPillLane ? 108 : 10)
  const rightPx =
    Number.isFinite(paneWidthPx) && paneWidthPx > 0
      ? Math.min(rawRightPx, Math.max(8, paneWidthPx - maxPopoverWidthPx - 8))
      : rawRightPx
  return {
    anchoredAboveBar,
    bottomEdgePx,
    rightPx,
    maxHeightPx,
  }
}
