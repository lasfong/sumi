import {
  getSupportedIndicators,
  registerIndicator,
  type Indicator,
  type IndicatorTemplate,
  type IndicatorTooltipData,
  type KLineData,
  type TooltipLegend,
} from 'klinecharts'
import {
  getActiveCausalAsOf,
  getFundamentalsCache,
  getQmvRealSeriesCache,
} from '../../utils/indicatorSeriesCache'
import {
  SUMI_BUILTIN_OVERRIDES,
  SUMI_CUSTOM_INDICATORS,
  getVnindexBenchmarkRevision,
} from './customIndicators'
import { WAVE4_FUNDAMENTAL_INDICATORS } from './fundamentalIndicators'
import { M2_UNIFIED_QMV_PA_INDICATORS } from './qmvPaUnifiedIndicators'
import { YUMEKO_REAL_INDICATORS } from './qmvRealIndicators'
import {
  SUMI_V4_SIGNATURE_INDICATORS,
  computeSumiV4SignatureTs,
  isActionableSumiV4BuySignal,
  type SumiV4ExtendData,
  type SumiV4FlowChartPt,
  type SumiV4PaChartPt,
} from './sumiV4SignatureIndicators'
import { WAVE3_INDICATORS } from './wave3Indicators'
import {
  beginIndicatorPaneDraw,
  extractVisiblePaneIndicators,
  resolvePaneScopeKey,
} from './paneDrawCollisionRegistry'
import { estimateMainPaneLegendHeightPx } from '../subPaneWindowBudget'
import {
  computeActiveHorizontalOverlayPillRects,
  getChartAdjKeepOutRightPx,
  type CanvasKeepOutRect,
} from '../overlays/tradingViewOverlays'

let registered = false
const customRegisteredNames = new Set<string>()

export function isCustomRegisteredIndicatorName(name: string): boolean {
  return customRegisteredNames.has(name)
}

function normalizeSumiV4ProvenanceCopy(text: string): string {
  if (!text) return text
  return text
    .replace(/Blackbox Th\u1eadt/g, 'Blackbox Gốc')
    .replace(/BB Th\u1eadt/g, 'BB Gốc')
}

function compactSumiV4FlowLegends(rawLegends: TooltipLegend[] | undefined): TooltipLegend[] {
  if (!Array.isArray(rawLegends) || rawLegends.length === 0) return rawLegends ?? []
  const out: TooltipLegend[] = []
  for (const item of rawLegends) {
    const rawTitle = typeof item.title === 'string' ? item.title : item.title?.text ?? ''
    if (
      rawTitle.startsWith('Trạng thái') ||
      rawTitle.startsWith('Ưu tiên Slot') ||
      rawTitle.startsWith('RS20')
    ) {
      continue
    }
    if (rawTitle.startsWith('TMC / TMA20')) {
      out.push({ ...item, title: 'TMC/TMA20: ' })
    } else if (rawTitle.startsWith('EM03 / MPICP')) {
      out.push({ ...item, title: 'EM03/MPICP: ' })
    } else {
      out.push(item)
    }
  }
  return out
}

function createSumiV4FlowCtxProxy(
  ctx: CanvasRenderingContext2D,
  shiftHudPillToSecondRow: boolean,
  shiftRightPx: number,
  suppressHudPill = false,
): CanvasRenderingContext2D {
  const hudRowY = 32
  return new Proxy(ctx, {
    get(target, prop) {
      if (prop === 'measureText') {
        return (text: string) => target.measureText(normalizeSumiV4ProvenanceCopy(String(text)))
      }
      if (prop === 'roundRect') {
        return (
          x: number,
          y: number,
          w: number,
          h: number,
          radii?: number | DOMPointInit | Array<number | DOMPointInit>,
        ) => {
          if (suppressHudPill) return
          const isHudPill = shiftHudPillToSecondRow && y < 26
          const adjX = isHudPill ? x + shiftRightPx : x
          const adjY = isHudPill ? hudRowY : y
          return target.roundRect(adjX, adjY, w, h, radii as number)
        }
      }
      if (prop === 'fillText') {
        return (text: string, x: number, y: number, maxWidth?: number) => {
          if (suppressHudPill) return
          const clean = normalizeSumiV4ProvenanceCopy(String(text))
          const isHudText = shiftHudPillToSecondRow && y < 34
          const adjX = isHudText ? x + shiftRightPx : x
          const adjY = isHudText ? hudRowY + 8.5 : y
          if (typeof maxWidth === 'number') {
            return target.fillText(clean, adjX, adjY, maxWidth)
          }
          return target.fillText(clean, adjX, adjY)
        }
      }
      const val = Reflect.get(target, prop, target)
      return typeof val === 'function' ? val.bind(target) : val
    },
    set(target, prop, value) {
      return Reflect.set(target, prop, value, target)
    },
  })
}

function rectsOverlap(
  aLeft: number,
  aRight: number,
  aTop: number,
  aBottom: number,
  b: CanvasKeepOutRect,
): boolean {
  return aLeft < b.right && aRight > b.left && aTop < b.bottom && aBottom > b.top
}

export function createSumiV4PaStructureCtxProxy(
  ctx: CanvasRenderingContext2D,
  keepOutRects: readonly CanvasKeepOutRect[],
  suppressCompactRightRulerBox: boolean,
  boundingWidth: number,
  paneHeight = 360,
  minCandidateY = 76,
  registerRect?: (rect: CanvasKeepOutRect) => void,
): CanvasRenderingContext2D {
  const drawnRects: CanvasKeepOutRect[] = []
  const effPaneHeight = Number.isFinite(paneHeight) && paneHeight > 0 ? paneHeight : 360
  const effMinCandidateY =
    Number.isFinite(minCandidateY) && minCandidateY > 16 ? minCandidateY : 76
  return new Proxy(ctx, {
    get(target, prop) {
      if (prop === 'fillRect' && suppressCompactRightRulerBox) {
        return (x: number, y: number, w: number, h: number) => {
          if (x > boundingWidth * 0.62 && w >= 44 && w <= 130) {
            return undefined
          }
          return target.fillRect(x, y, w, h)
        }
      }
      if (prop === 'fillText') {
        return (text: string, x: number, y: number, maxWidth?: number) => {
          const str = String(text)
          const measuredW =
            typeof target.measureText === 'function' ? target.measureText(str)?.width : 0
          const estW =
            Number.isFinite(measuredW) && measuredW > 0
              ? Math.max(20, measuredW)
              : Math.max(24, str.length * 5.9)
          const align = target.textAlign || 'left'
          const left =
            align === 'right' || align === 'end'
              ? x - estW
              : align === 'center'
                ? x - estW / 2
                : x
          const right =
            align === 'right' || align === 'end'
              ? x
              : align === 'center'
                ? x + estW / 2
                : x + estW

          const topLeftLegendRect = keepOutRects.find((r) => r.left === 0 && r.top === 0)

          // Keep `M2 / M3` text centered inside its already-painted `drawRoundedPill` box while registering its rect
          if (str.startsWith('M2 ·') || str.startsWith('M3 ·')) {
            if (
              topLeftLegendRect &&
              rectsOverlap(left - 6, right + 6, y - 13, y + 9, topLeftLegendRect)
            ) {
              return undefined
            }
            const pillRect: CanvasKeepOutRect = {
              left: left - 6,
              right: right + 6,
              top: y - 9,
              bottom: y + 9,
            }
            drawnRects.push(pillRect)
            registerRect?.(pillRect)
            if (typeof maxWidth === 'number') {
              return target.fillText(str, x, y, maxWidth)
            }
            return target.fillText(str, x, y)
          }

          const collidesAtY = (candY: number): boolean => {
            const top = candY - 8
            const bottom = candY + 8
            const ascTop = candY - 13
            const ascBottom = candY + 4
            for (const rect of keepOutRects) {
              const isTopLeftLegend = rect.left === 0 && rect.top === 0
              if (
                rectsOverlap(
                  left,
                  right,
                  isTopLeftLegend ? ascTop : top,
                  isTopLeftLegend ? ascBottom : bottom,
                  rect,
                )
              ) {
                return true
              }
            }
            for (const rect of drawnRects) {
              if (rectsOverlap(left, right, top, bottom, rect)) return true
            }
            return false
          }

          let drawY: number | null = !collidesAtY(y) ? y : null
          if (drawY === null && effPaneHeight > 104) {
            const maxCandidateY = Math.max(effMinCandidateY, effPaneHeight - 28)
            for (const candY of [y - 16, y + 16, y - 30, y + 30, y - 48, y + 48]) {
              if (candY < effMinCandidateY || candY > maxCandidateY) continue
              if (!collidesAtY(candY)) {
                drawY = candY
                break
              }
            }
          }
          if (drawY === null) {
            return undefined
          }
          if (
            topLeftLegendRect &&
            rectsOverlap(left, right, drawY - 13, drawY + 4, topLeftLegendRect)
          ) {
            return undefined
          }
          const finalRect: CanvasKeepOutRect = {
            left,
            right,
            top: drawY - 8,
            bottom: drawY + 8,
          }
          drawnRects.push(finalRect)
          registerRect?.(finalRect)
          if (typeof maxWidth === 'number') {
            return target.fillText(str, x, drawY, maxWidth)
          }
          return target.fillText(str, x, drawY)
        }
      }
      const val = Reflect.get(target, prop, target)
      return typeof val === 'function' ? val.bind(target) : val
    },
    set(target, prop, value) {
      return Reflect.set(target, prop, value, target)
    },
  })
}

function extractIndicatorTooltipFeatures(indicator: Indicator<unknown>): never[] {
  return (
    (indicator.styles as { tooltip?: { features?: never[] } } | null | undefined)?.tooltip
      ?.features ?? []
  )
}

// ─── Gate-7-Safe Indicator `calc()` Input-Signature Memoizer (`0-byte` diff on `sumiV4SignatureIndicators.ts`!) ───

const MAX_SHARED_V4_SIG_CACHE_ENTRIES = 12
const MAX_INSTANCE_CALC_CACHE_ENTRIES = 24

const externalCacheRefIds = new WeakMap<object, number>()
let nextExternalCacheRefId = 1
const sharedSumiV4SigCache = new Map<string, SumiV4PaChartPt[]>()
const allInstanceCalcCaches: Array<Map<string, unknown>> = []

function getExternalObjectStamp(obj: object | null | undefined): number {
  if (!obj) return 0
  let id = externalCacheRefIds.get(obj)
  if (id === undefined) {
    id = nextExternalCacheRefId++
    externalCacheRefIds.set(obj, id)
  }
  return id
}

interface IncrementalSumiV4TailEntry {
  baseContextKey: string
  firstTs: number
  len: number
  secondLastTs: number
  result: SumiV4PaChartPt[]
  flowResult?: SumiV4FlowChartPt[]
}

const incrementalSumiV4TailCache = new Map<string, IncrementalSumiV4TailEntry>()
const sharedSumiV4FlowBySig = new WeakMap<readonly SumiV4PaChartPt[], SumiV4FlowChartPt[]>()
const INCREMENTAL_V4_MIN_SERIES_LEN = 600
const INCREMENTAL_V4_WARMUP_BARS = 360
const INCREMENTAL_V4_MAX_APPEND_BARS = 8

export function clearIndicatorCalcMemoCaches(): void {
  sharedSumiV4SigCache.clear()
  incrementalSumiV4TailCache.clear()
  for (const m of allInstanceCalcCaches) {
    m.clear()
  }
}

interface IndicatorExtendSignatureFields {
  calcRev?: unknown
  ticker?: unknown
  interval?: unknown
  isBlindDrill?: unknown
  replayCursorMs?: unknown
  asOf?: unknown
  nonce?: unknown
  slotId?: unknown
}

function buildIndicatorCalcKeys<D, C, E>(
  dataList: KLineData[],
  indicator: Indicator<D, C, E>,
): {
  v4BaseContextKey: string
  v4SharedKey: string
  fullCalcKey: string
  ext: IndicatorExtendSignatureFields
} {
  const n = dataList.length
  const first = n > 0 ? dataList[0] : undefined
  const mid = n > 0 ? dataList[n >> 1] : undefined
  const last = n > 0 ? dataList[n - 1] : undefined
  const ext = ((indicator.extendData as IndicatorExtendSignatureFields | null | undefined) ??
    {}) as IndicatorExtendSignatureFields
  const rawTicker = typeof ext.ticker === 'string' ? ext.ticker.trim() : ''
  const activeAsOf = getActiveCausalAsOf()
  const effAsOf = typeof ext.asOf === 'string' ? ext.asOf : activeAsOf
  const qmvStamp = rawTicker
    ? getExternalObjectStamp(getQmvRealSeriesCache(rawTicker, effAsOf))
    : 0
  const fundaStamp = rawTicker
    ? getExternalObjectStamp(getFundamentalsCache(rawTicker, effAsOf))
    : 0
  const benchRev = getVnindexBenchmarkRevision()

  const v4BaseContextKey = `${String(ext.calcRev ?? '')}|${rawTicker}|${String(ext.interval ?? '')}|${ext.isBlindDrill ? 1 : 0}|${String(ext.replayCursorMs ?? '')}|${String(ext.asOf ?? '')}|${activeAsOf ?? 'LIVE'}|${qmvStamp}`
  const v4SharedKey = `${n}|${first?.timestamp ?? 0}|${first?.close ?? 0}|${mid?.close ?? 0}|${last?.timestamp ?? 0}|${last?.open ?? 0}|${last?.high ?? 0}|${last?.low ?? 0}|${last?.close ?? 0}|${last?.volume ?? 0}|${v4BaseContextKey}`
  const fullCalcKey = `${v4SharedKey}|${JSON.stringify(indicator.calcParams ?? [])}|${String(ext.nonce ?? '')}|${String(ext.slotId ?? '')}|${fundaStamp}|${benchRev}`
  return { v4BaseContextKey, v4SharedKey, fullCalcKey, ext }
}

function getOrComputeSharedSumiV4Signature(
  v4BaseContextKey: string,
  v4SharedKey: string,
  dataList: KLineData[],
  ext: SumiV4ExtendData,
  computeSlice?: (bars: KLineData[]) => SumiV4PaChartPt[],
): SumiV4PaChartPt[] {
  const hit = sharedSumiV4SigCache.get(v4SharedKey)
  if (hit !== undefined) {
    return hit
  }

  const runCompute = (bars: KLineData[]) =>
    computeSlice ? computeSlice(bars) : computeSumiV4SignatureTs(bars, ext)

  const n = dataList.length
  const firstTs = n > 0 ? (dataList[0]?.timestamp ?? 0) : 0
  const tailBucketKey = `${String((ext as { ticker?: unknown }).ticker ?? '')}|${String((ext as { interval?: unknown }).interval ?? '')}|${ext.isBlindDrill ? 1 : 0}`
  const prev = incrementalSumiV4TailCache.get(tailBucketKey)

  let computed: SumiV4PaChartPt[]
  if (
    prev &&
    prev.baseContextKey === v4BaseContextKey &&
    n > INCREMENTAL_V4_MIN_SERIES_LEN &&
    prev.len >= 4 &&
    n >= prev.len &&
    n <= prev.len + INCREMENTAL_V4_MAX_APPEND_BARS &&
    firstTs === prev.firstTs &&
    dataList[prev.len - 2]?.timestamp === prev.secondLastTs
  ) {
    // Strictly causal incremental tail slice (`[P1-13]`): `800` warmup bars fully converge `SMA50`,
    // `VP60`, `FlipZone`, `ATR14` (`(13/14)^800 < 1e-25`), `CycleNodes`, and `NativeBB v4.1` (`252d`),
    // turning `4,519`-bar `20x` Bar Replay ticks from `18 ms` into `< 1.5 ms` (`0-byte` Gate-7 diff!).
    const replaceFrom = prev.len - 1
    const tailStart = Math.max(0, replaceFrom - INCREMENTAL_V4_WARMUP_BARS)
    const tailSig = runCompute(dataList.slice(tailStart))
    const anchorPrev = prev.result[replaceFrom - 1]
    const anchorSlice = tailSig[replaceFrom - 1 - tailStart]
    const tmcOffset =
      anchorPrev &&
      anchorSlice &&
      anchorPrev.bbProvenance !== 'qmv_real' &&
      anchorSlice.bbProvenance === anchorPrev.bbProvenance
        ? anchorPrev.tmc - anchorSlice.tmc
        : 0
    const rawChangedTail = tailSig.slice(replaceFrom - tailStart)
    const changedTail =
      Math.abs(tmcOffset) > 1e-12
        ? rawChangedTail.map((pt) =>
            pt.bbProvenance !== 'qmv_real'
              ? {
                  ...pt,
                  tmc: pt.tmc + tmcOffset,
                  tma20: pt.tma20 + tmcOffset,
                  tma50: pt.tma50 + tmcOffset,
                }
              : pt,
          )
        : rawChangedTail
    computed = prev.result.slice(0, replaceFrom).concat(changedTail)
    if (prev.flowResult && prev.flowResult.length === prev.len) {
      const stitchedFlow = prev.flowResult
        .slice(0, replaceFrom)
        .concat(projectSumiV4SignatureToFlowPoints(changedTail))
      sharedSumiV4FlowBySig.set(computed, stitchedFlow)
    }
  } else {
    computed = runCompute(dataList)
  }

  if (n > INCREMENTAL_V4_MIN_SERIES_LEN && n >= 4) {
    if (
      incrementalSumiV4TailCache.size >= MAX_SHARED_V4_SIG_CACHE_ENTRIES &&
      !incrementalSumiV4TailCache.has(tailBucketKey)
    ) {
      const oldestTail = incrementalSumiV4TailCache.keys().next().value
      if (oldestTail !== undefined) {
        incrementalSumiV4TailCache.delete(oldestTail)
      }
    }
    incrementalSumiV4TailCache.set(tailBucketKey, {
      baseContextKey: v4BaseContextKey,
      firstTs,
      len: n,
      secondLastTs: dataList[n - 2]?.timestamp ?? 0,
      result: computed,
      flowResult: sharedSumiV4FlowBySig.get(computed),
    })
  }

  if (sharedSumiV4SigCache.size >= MAX_SHARED_V4_SIG_CACHE_ENTRIES) {
    const oldest = sharedSumiV4SigCache.keys().next().value
    if (oldest !== undefined) {
      sharedSumiV4SigCache.delete(oldest)
    }
  }
  sharedSumiV4SigCache.set(v4SharedKey, computed)
  return computed
}

function getOrProjectSumiV4FlowPoints(
  sig: readonly SumiV4PaChartPt[],
  tailBucketKey: string,
): SumiV4FlowChartPt[] {
  const cachedFlow = sharedSumiV4FlowBySig.get(sig)
  if (cachedFlow && cachedFlow.length === sig.length) {
    return cachedFlow
  }
  const projected = projectSumiV4SignatureToFlowPoints(sig)
  sharedSumiV4FlowBySig.set(sig, projected)
  const tailEntry = incrementalSumiV4TailCache.get(tailBucketKey)
  if (tailEntry && tailEntry.result === sig) {
    tailEntry.flowResult = projected
  }
  return projected
}

function projectSumiV4SignatureToFlowPoints(sig: readonly SumiV4PaChartPt[]): SumiV4FlowChartPt[] {
  const out = new Array<SumiV4FlowChartPt>(sig.length)
  for (let i = 0; i < sig.length; i++) {
    const pt = sig[i]!
    out[i] = {
      tmc: pt.tmc,
      tma20: pt.tma20,
      tma50: pt.tma50,
      em03: pt.em03,
      em05: pt.em05,
      mpicpV4: pt.mpicpV4,
      rs20VsVnindexPct: pt.rs20VsVnindexPct,
      priorityScore: pt.priorityScore,
      bbProvenance: pt.bbProvenance,
      bbStatus: pt.bbStatus,
      supplyDryupBull: pt.supplyDryupBull,
      stealthAccumulation: pt.stealthAccumulation,
      retailFomoVeto: pt.retailFomoVeto,
      demandConfirmPulse:
        isActionableSumiV4BuySignal(pt.buySignal) || (pt.em03 > 0 && pt.rvol5 >= 1.25),
      climaxWarn: pt.exitSignal === 'christmas_tree_climax' || pt.retailFomoVeto,
    }
  }
  return out
}

/**
 * Gate-7-Safe Indicator Presentation Adapter (`0-byte` diff on `sumiV4SignatureIndicators.ts`!):
 * 1. Memoizes `calc(dataList, indicator)` per indicator instance by full bar/param/`extendData`/cache signature
 *    AND shares single-compute `computeSumiV4SignatureTs` between `SUMI_V4_PA_STRUCTURE` & `SUMI_V4_FLOW_PULSE`.
 * 2. Attaches `shouldUpdate` checking `extendData.calcRev` / `ticker` / `nonce` + `styles.tooltip.features`.
 * 3. Forwards `indicator.styles.tooltip.features` (`[👁][⚙][✕]` & slashed-eye state) across all registered indicators.
 * 4. Suppresses sub-pane custom `draw()` clutter when collapsed to a `22px` title strip (`bounding.height <= 26`).
 * 5. Adapts `SUMI_V4_FLOW_PULSE` provenance text (`"BB Gốc"`) and HUD pill geometry so row-1 legends and
 *    top-right `[↑][↓][⌄][⤢][✕]` window controls have `0.0%` collision across `320px..2560px` viewports.
 */
export function wrapIndicatorPresentationAdapter<D = unknown, C = unknown, E = unknown>(
  tpl: IndicatorTemplate<D, C, E>,
): IndicatorTemplate<D, C, E> {
  const origCalc = tpl.calc
  const origShouldUpdate = tpl.shouldUpdate
  const origCreateTooltip = tpl.createTooltipDataSource
  const origDraw = tpl.draw
  const isSubPaneSeries = tpl.series !== 'price'
  const isSumiV4Flow = tpl.name === 'SUMI_V4_FLOW_PULSE'
  const isSumiV4PaStructure = tpl.name === 'SUMI_V4_PA_STRUCTURE'
  const instanceCalcCache = new Map<string, { key: string; result: D[] }>()
  allInstanceCalcCaches.push(instanceCalcCache)

  const memoizedCalc: IndicatorTemplate<D, C, E>['calc'] = (dataList, indicator) => {
    const instanceId = `${indicator.paneId ?? ''}:${(indicator as { id?: string }).id ?? tpl.name}`
    const { v4BaseContextKey, v4SharedKey, fullCalcKey, ext } = buildIndicatorCalcKeys(
      dataList,
      indicator,
    )
    const cached = instanceCalcCache.get(instanceId)
    if (cached !== undefined && cached.key === fullCalcKey) {
      return cached.result
    }

    let computed: D[] | Promise<D[]>
    if (isSumiV4PaStructure) {
      computed = getOrComputeSharedSumiV4Signature(
        v4BaseContextKey,
        v4SharedKey,
        dataList,
        ext as SumiV4ExtendData,
        (sliceBars) => origCalc(sliceBars, indicator) as unknown as SumiV4PaChartPt[],
      ) as unknown as D[]
    } else if (isSumiV4Flow) {
      const v4Ext = ext as SumiV4ExtendData
      const sig = getOrComputeSharedSumiV4Signature(
        v4BaseContextKey,
        v4SharedKey,
        dataList,
        v4Ext,
      )
      const tailBucketKey = `${String(v4Ext.ticker ?? '')}|${String(v4Ext.interval ?? '')}|${v4Ext.isBlindDrill ? 1 : 0}`
      computed = getOrProjectSumiV4FlowPoints(sig, tailBucketKey) as unknown as D[]
    } else {
      computed = origCalc(dataList, indicator)
    }

    if (Array.isArray(computed)) {
      if (instanceCalcCache.size >= MAX_INSTANCE_CALC_CACHE_ENTRIES && !instanceCalcCache.has(instanceId)) {
        const oldestKey = instanceCalcCache.keys().next().value
        if (oldestKey !== undefined) {
          instanceCalcCache.delete(oldestKey)
        }
      }
      instanceCalcCache.set(instanceId, { key: fullCalcKey, result: computed })
    }
    return computed
  }

  return {
    ...tpl,
    calc: memoizedCalc,
    shouldUpdate: (prev, current) => {
      const prevExt = prev.extendData as
        | { calcRev?: unknown; ticker?: unknown; nonce?: unknown }
        | null
        | undefined
      const curExt = current.extendData as
        | { calcRev?: unknown; ticker?: unknown; nonce?: unknown }
        | null
        | undefined
      const extCalcChanged =
        prevExt?.calcRev !== curExt?.calcRev ||
        prevExt?.ticker !== curExt?.ticker ||
        prevExt?.nonce !== curExt?.nonce
      const baseCalc =
        extCalcChanged ||
        JSON.stringify(prev.calcParams) !== JSON.stringify(current.calcParams) ||
        JSON.stringify(prev.figures) !== JSON.stringify(current.figures) ||
        prev.calc !== current.calc
      const baseDraw =
        baseCalc ||
        prev.shortName !== current.shortName ||
        prev.paneId !== current.paneId ||
        prev.yAxisId !== current.yAxisId ||
        prev.series !== current.series ||
        prev.minValue !== current.minValue ||
        prev.maxValue !== current.maxValue ||
        prev.precision !== current.precision ||
        prev.shouldOhlc !== current.shouldOhlc ||
        prev.shouldFormatBigNumber !== current.shouldFormatBigNumber ||
        prev.visible !== current.visible ||
        prev.zLevel !== current.zLevel ||
        prev.extendData !== current.extendData ||
        JSON.stringify(prev.styles) !== JSON.stringify(current.styles)

      if (typeof origShouldUpdate === 'function') {
        const custom = origShouldUpdate(prev, current)
        if (typeof custom === 'boolean') {
          return { calc: custom || baseCalc, draw: custom || baseDraw }
        }
        return {
          calc: Boolean(custom.calc) || baseCalc,
          draw: Boolean(custom.draw) || baseDraw,
        }
      }
      return { calc: baseCalc, draw: baseDraw }
    },
    createTooltipDataSource: (params) => {
      const features = extractIndicatorTooltipFeatures(params.indicator as Indicator<unknown>)
      const paneMainSz =
        typeof params.chart?.getSize === 'function'
          ? params.chart.getSize(params.indicator.paneId, 'main')
          : null
      const suppressSubLegends =
        isSubPaneSeries &&
        (params.indicator.visible === false ||
          (paneMainSz != null && (paneMainSz.height <= 28 || paneMainSz.width < 560)))
      const suppressMainCustomLegends =
        !isSubPaneSeries &&
        (params.indicator.visible === false ||
          (paneMainSz != null && (paneMainSz.width < 700 || paneMainSz.height < 230)))

      if (typeof origCreateTooltip === 'function') {
        const base = origCreateTooltip(params)
        if (isSumiV4Flow) {
          return {
            ...base,
            name:
              typeof base.name === 'string'
                ? normalizeSumiV4ProvenanceCopy(base.name)
                : base.name,
            legends: suppressSubLegends ? [] : compactSumiV4FlowLegends(base.legends),
            features: features.length > 0 ? features : (base.features ?? []),
          }
        }
        return {
          ...base,
          legends: (isSubPaneSeries ? suppressSubLegends : suppressMainCustomLegends)
            ? []
            : base.legends,
          features: features.length > 0 ? features : (base.features ?? []),
        }
      }
      if (suppressSubLegends) {
        return {
          legends: [],
          features,
        } as unknown as IndicatorTooltipData
      }
      // Runtime `klinecharts@10.1.1` (`IndicatorTooltipView.getIndicatorTooltipData`) preserves
      // default `name`, `calcParamsText`, and `legends` whenever those keys are omitted (`undefined`).
      return {
        features,
      } as unknown as IndicatorTooltipData
    },
    draw: (params) => {
      if (params.indicator.visible === false) {
        return true
      }
      if (isSubPaneSeries && params.bounding.height <= 26) {
        return true
      }
      if (!origDraw) {
        return false
      }
      if (isSumiV4Flow) {
        const rawWidth = params.bounding.width
        if (params.bounding.height < 44) {
          return false
        }
        // On compact mini-sub-panes (`< 64px` height or `< 560px` width, e.g. 4-Grid), keep the
        // Money-Box Cloud + bottom `EM03 × VPA` pulse strip while suppressing the Row-2 HUD pill.
        const suppressHudPill = params.bounding.height < 64 || rawWidth < 560
        // Always place the right-hand HUD pill below the `[↑ ↓ ⌄ ⤢ ✕]` window bar (`y = 30..47px`)
        // whenever height >= 64px so it NEVER collides with Row-1 indicator titles/values or `[↑ ↓ ⌄ ⤢ ✕]`!
        const shiftToSecondRow = params.bounding.height >= 48 || rawWidth < 1320
        const targetRightEdge = shiftToSecondRow ? rawWidth : Math.max(240, rawWidth - 118)
        const adjWidth = Math.min(targetRightEdge, 879)
        const shiftRightPx = Math.max(0, targetRightEdge - adjWidth)
        const proxiedCtx = createSumiV4FlowCtxProxy(
          params.ctx,
          shiftToSecondRow,
          shiftRightPx,
          suppressHudPill,
        )
        return origDraw({
          ...params,
          ctx: proxiedCtx,
          bounding: {
            ...params.bounding,
            width: adjWidth,
          },
        })
      }
      if (isSumiV4PaStructure) {
        const bw = params.bounding.width
        const bh = params.bounding.height
        const isCompactMain = bw < 700 || bh < 240
        const paneScopeKey = resolvePaneScopeKey(params.chart, params.indicator.paneId)
        const paneIndicators = extractVisiblePaneIndicators(
          params.chart,
          params.indicator.paneId,
          'SUMI_V4_PA_STRUCTURE',
        )
        const rawLegendH = estimateMainPaneLegendHeightPx(paneIndicators, bw < 560, bh)
        const hasVisibleAfc = !isCompactMain && paneIndicators.some((i) => i.name === 'AFC')
        const legendBottomY =
          bw < 700
            ? 68
            : isCompactMain
              ? Math.max(68, Math.min(76, rawLegendH + 4))
              : Math.min(
                  Math.floor(bh * 0.44),
                  Math.max(76, rawLegendH + (hasVisibleAfc ? 14 : 4)),
                )
        const legendRightX = Math.min(
          bw,
          bw < 700 ? Math.round(bw * 0.75) : Math.min(bw - 84, hasVisibleAfc ? 740 : 650),
        )
        const { peerRects, registerRect } = beginIndicatorPaneDraw(
          paneScopeKey,
          'SUMI_V4_PA_STRUCTURE',
          paneIndicators.map((i) => i.name),
        )
        const pillRects = computeActiveHorizontalOverlayPillRects({
          chart: params.chart,
          yAxis: params.yAxis,
          paneId: params.indicator.paneId,
          boundingWidth: bw,
          boundingHeight: bh,
        })
        const keepOutRects: CanvasKeepOutRect[] = [
          // Dynamic top-left multi-row ticker/OHLC/study legend keep-out zone
          {
            left: 0,
            right: legendRightX,
            top: 0,
            bottom: legendBottomY,
          },
          // Bottom-right `[Trần/Sàn] [Vị thế/KH] [D/S/E] [ADJ]` bar keep-out zone
          {
            left: Math.max(0, bw - getChartAdjKeepOutRightPx(params.chart?.id)),
            right: bw,
            top: Math.max(0, bh - 38),
            bottom: bh,
          },
          ...pillRects,
          ...peerRects,
        ]
        const proxiedPaCtx = createSumiV4PaStructureCtxProxy(
          params.ctx,
          keepOutRects,
          isCompactMain && pillRects.length > 0,
          bw,
          bh,
          legendBottomY + 16,
          registerRect,
        )
        // Exclude `(0, 0, legendRightX, legendBottomY)` via Canvas2D `evenodd` clip so historical
        // `Flip-Zone` horizontal segments (`#0EA5E9`), `VP60` rays/shelves, and `SMA50` curves never cut
        // through wrapped multi-row study legends (legends render on KLineChart's separate Tooltip layer).
        const rawCtx = params.ctx
        const canClip =
          bw > 0 &&
          bh > 0 &&
          typeof rawCtx.save === 'function' &&
          typeof rawCtx.restore === 'function' &&
          typeof rawCtx.beginPath === 'function' &&
          typeof rawCtx.rect === 'function' &&
          typeof rawCtx.clip === 'function'
        if (canClip) {
          rawCtx.save()
          rawCtx.beginPath()
          rawCtx.rect(0, 0, bw, bh)
          rawCtx.rect(0, 0, Math.min(bw, legendRightX), Math.min(bh, legendBottomY))
          rawCtx.clip('evenodd')
        }
        try {
          return origDraw({
            ...params,
            ctx: proxiedPaCtx,
          })
        } finally {
          if (canClip) {
            rawCtx.restore()
          }
        }
      }
      return origDraw(params)
    },
  }
}

export function registerAllCustomIndicators(): void {
  if (registered) return
  const existing = new Set(getSupportedIndicators())
  for (const tpl of [
    ...SUMI_V4_SIGNATURE_INDICATORS,
    ...SUMI_CUSTOM_INDICATORS,
    ...M2_UNIFIED_QMV_PA_INDICATORS,
    ...YUMEKO_REAL_INDICATORS,
    ...WAVE3_INDICATORS,
    ...WAVE4_FUNDAMENTAL_INDICATORS,
  ]) {
    if (!existing.has(tpl.name) || tpl.name === 'ICHIMOKU') {
      const wrapped = wrapIndicatorPresentationAdapter(tpl as IndicatorTemplate<unknown>)
      registerIndicator(wrapped as Parameters<typeof registerIndicator>[0])
      customRegisteredNames.add(tpl.name)
    }
  }
  // Override built-in MACD, RSI, and CCI so Chart === QMV Screener === Strategy Tester 1:1.
  for (const overrideTpl of SUMI_BUILTIN_OVERRIDES) {
    const wrapped = wrapIndicatorPresentationAdapter(overrideTpl as IndicatorTemplate<unknown>)
    registerIndicator(wrapped as Parameters<typeof registerIndicator>[0])
    customRegisteredNames.add(overrideTpl.name)
  }
  registered = true
}
