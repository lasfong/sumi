/**
 * Wave 4 Financial Fundamental Indicators (`FIN_PE`, `FIN_PB`, `FIN_ROE`, `FIN_EPS_YOY`)
 * & Multi-Symbol Causal Rebased Comparison Overlay (`COMPARE_OVERLAY`).
 *
 * Strictly zero runtime `klinecharts` import (`import type` only) so pure calculation helpers
 * remain unit-testable in Node/Vitest without DOM `window`.
 */
import type { Indicator, IndicatorTemplate, KLineData, TooltipLegend } from 'klinecharts'
import type {
  CompareSeriesResponse,
  CorporateEventDto,
  ValuationQuarterDto,
} from '../../types/market'
import {
  clearFundamentalsCache,
  getFundamentalsCache,
  setFundamentalsCache,
} from '../../utils/indicatorSeriesCache'
import { applyPriceAdjustment } from '../../utils/priceAdjustment'
import { isVn30FuturesTicker, timestampMsToIctYmd } from '../../utils/vnMarket'

export { clearFundamentalsCache, getFundamentalsCache, setFundamentalsCache }

export const COMPARE_COLORS = [
  '#FF9800',
  '#E040FB',
  '#00BCD4',
  '#FBC02D',
  '#26A69A',
  '#EF5350',
] as const

const compareBySlot = new Map<string, CompareSeriesResponse>()

export function setCompareSeriesCache(slotId: string, resp: CompareSeriesResponse | null): void {
  if (!resp || resp.series.length === 0) {
    compareBySlot.delete(slotId)
  } else {
    compareBySlot.set(slotId, resp)
  }
}

export function getCompareSeriesCache(slotId: string): CompareSeriesResponse | undefined {
  return compareBySlot.get(slotId)
}

export interface FundamentalSplitPlaneContext {
  ticker: string
  adj1DBars?: ReadonlyArray<KLineData> | null
  raw1DBars?: ReadonlyArray<KLineData> | null
  corpEvents?: ReadonlyArray<CorporateEventDto> | null
}

export interface FundamentalExtendPayload {
  ticker?: string
  expectedTicker?: string
  asOf?: string | null
  calcRev?: string
  interval?: string
  adjustmentMode?: 'splits' | 'none'
  getSplitPlaneContext?: (() => FundamentalSplitPlaneContext) | null
  adj1DBarsLen?: number
  raw1DBarsLen?: number
  corpEventsLen?: number
  adj1DBars?: ReadonlyArray<KLineData> | null
  raw1DBars?: ReadonlyArray<KLineData> | null
  corpEvents?: ReadonlyArray<CorporateEventDto> | null
}

function sliceToBoundedLen<T>(
  arr: ReadonlyArray<T> | null | undefined,
  expectedLen: number | undefined,
): ReadonlyArray<T> | null {
  if (!arr || arr.length === 0) return null
  if (typeof expectedLen === 'number' && Number.isFinite(expectedLen)) {
    const safeLen = Math.max(0, Math.floor(expectedLen))
    if (safeLen === 0) return null
    return arr.length === safeLen ? arr : arr.slice(0, safeLen)
  }
  return arr
}

/**
 * Resolves `adj1DBars` / `raw1DBars` / `corpEvents` immune to `klinecharts@10.1.1` non-truncating
 * array deep-merge contamination (`[NEW-P0-FIN-MERGE-01]`): prefers atomic `getSplitPlaneContext()`
 * verified against `ext.ticker`, and bounds any direct array fallback via `adj1DBarsLen`.
 */
export function resolveSafeFundamentalSplitPlane(
  ext: FundamentalExtendPayload | undefined,
): {
  adj1DBars: ReadonlyArray<KLineData> | null
  raw1DBars: ReadonlyArray<KLineData> | null
  corpEvents: ReadonlyArray<CorporateEventDto> | null
} {
  if (!ext) {
    return { adj1DBars: null, raw1DBars: null, corpEvents: null }
  }
  const reqTicker = (ext.ticker ?? '').trim().toUpperCase()
  if (typeof ext.getSplitPlaneContext === 'function') {
    const ctx = ext.getSplitPlaneContext()
    const ctxTicker = (ctx?.ticker ?? '').trim().toUpperCase()
    if (reqTicker && ctxTicker && reqTicker !== ctxTicker) {
      return { adj1DBars: null, raw1DBars: null, corpEvents: null }
    }
    return {
      adj1DBars: sliceToBoundedLen(ctx?.adj1DBars, ext.adj1DBarsLen),
      raw1DBars: sliceToBoundedLen(ctx?.raw1DBars, ext.raw1DBarsLen),
      corpEvents: sliceToBoundedLen(ctx?.corpEvents, ext.corpEventsLen),
    }
  }
  const expTicker = (ext.expectedTicker ?? '').trim().toUpperCase()
  if (reqTicker && expTicker && reqTicker !== expTicker) {
    return { adj1DBars: null, raw1DBars: null, corpEvents: null }
  }
  return {
    adj1DBars: sliceToBoundedLen(ext.adj1DBars, ext.adj1DBarsLen),
    raw1DBars: sliceToBoundedLen(ext.raw1DBars, ext.raw1DBarsLen),
    corpEvents: sliceToBoundedLen(ext.corpEvents, ext.corpEventsLen),
  }
}

export interface BuildQuarterlyStepSeriesOptions {
  interval?: string
  adjustmentMode?: 'splits' | 'none' | string | null
  adj1DBars?: ReadonlyArray<{ timestamp: number; close?: number }> | null
  raw1DBars?: ReadonlyArray<{ timestamp: number; close?: number }> | null
  corpEvents?: ReadonlyArray<CorporateEventDto> | null
}

export function parseYmdToUtcMs(ymd: string | null | undefined): number | null {
  if (!ymd || ymd.trim().length < 10) return null
  const parsed = Date.parse(`${ymd.trim().slice(0, 10)}T00:00:00Z`)
  return Number.isFinite(parsed) ? parsed : null
}

/**
 * Pure helper: parses a valuation quarter's effective causal timestamp (UTC ms) from `contentDate`
 * (`YYYY-MM-DD`) or fallback `period` (`2025-Q4`, `Q4/2025`, `2025Q4`, `2025`).
 */
export function resolveValuationQuarterTimestampMs(q: ValuationQuarterDto): number | null {
  const fromContentDate = parseYmdToUtcMs(q.contentDate)
  if (fromContentDate !== null) return fromContentDate
  const p = q.period.trim().toUpperCase()
  const m1 = /^(\d{4})[-/\s]?Q([1-4])$/.exec(p)
  const m2 = /^Q([1-4])[-/\s]?(\d{4})$/.exec(p)
  const year = m1 ? Number(m1[1]) : m2 ? Number(m2[2]) : /^(\d{4})$/.test(p) ? Number(p) : NaN
  const quarter = m1 ? Number(m1[2]) : m2 ? Number(m2[1]) : 4
  if (!Number.isFinite(year) || year < 1990 || year > 2100) return null
  const monthEnd = quarter * 3 // 3, 6, 9, 12
  return Date.UTC(year, monthEnd, 0)
}

function findNearestDailyBarWithinWindow(
  sortedBars: ReadonlyArray<{ timestamp: number; close?: number }>,
  tsMs: number,
  maxWindowMs = 36 * 3_600_000,
): number | null {
  if (sortedBars.length === 0) return null
  let lo = 0
  let hi = sortedBars.length - 1
  while (lo < hi) {
    const mid = (lo + hi) >> 1
    if (sortedBars[mid]!.timestamp < tsMs) {
      lo = mid + 1
    } else {
      hi = mid
    }
  }
  const candA = sortedBars[lo]
  const candB = lo > 0 ? sortedBars[lo - 1] : candA
  const pick =
    candA && candB
      ? Math.abs(candB.timestamp - tsMs) <= Math.abs(candA.timestamp - tsMs)
        ? candB
        : candA
      : (candA ?? candB)
  if (
    pick &&
    typeof pick.close === 'number' &&
    Number.isFinite(pick.close) &&
    pick.close > 0 &&
    Math.abs(pick.timestamp - tsMs) <= maxWindowMs
  ) {
    return pick.close
  }
  return null
}

function detectBarCadenceKind(
  bars: ReadonlyArray<{ timestamp: number }>,
  intervalHint?: string,
): 'intraday' | 'daily' | 'coarse' {
  const iv = (intervalHint ?? '').trim()
  if (iv === '1D') return 'daily'
  if (iv === '1W' || iv === '1M') return 'coarse'
  if (iv === '1m' || iv === '5m' || iv === '15m' || iv === '30m' || iv === '1h' || iv === '4h') {
    return 'intraday'
  }
  if (bars.length >= 2) {
    let minGap = Number.POSITIVE_INFINITY
    const sampleEnd = Math.min(bars.length, 16)
    for (let i = 1; i < sampleEnd; i++) {
      const gap = bars[i]!.timestamp - bars[i - 1]!.timestamp
      if (gap > 0 && gap < minGap) {
        minGap = gap
      }
    }
    if (minGap < 18 * 3_600_000) return 'intraday'
    if (minGap >= 5 * 86_400_000) return 'coarse'
  }
  return 'daily'
}

/**
 * Strictly causal Point-in-Time quarterly fundamental series builder (`zero future lookahead`, `W6-06` + `P0-01a`):
 * - NEVER backfills bars prior to the first available quarter with future/current ratios!
 * - Keeps `cur.ts` (`contentDate`) as the causal step visibility start date (`>= cur.ts`) while anchoring
 *   `refClose = findAnchorCloseNear(evalTs)` at `evalTs = parseYmdToUtcMs(q.priceEvalDate ?? q.contentDate) ?? cur.ts`
 *   so the latest quarter (`idx == 0`, whose backend `q.pe` / `q.pb` is evaluated at `priceEvalDate`) matches
 *   `RightWidgetBar` `0.00%` without `-15%` drift!
 * - Evaluates both `findAnchorCloseNear(evalTs)` AND every bar `i`'s reference close on the split-adjusted (`'splits'`)
 *   price plane (`adj1DBars`, or `applyPriceAdjustment(bars, 'splits', corpEvents)` fallback when `adjustmentMode === 'none'`)
 *   so mid-quarter stock splits / bonus issues / cash dividends produce `0.000000%` drift between `[ADJ]` and `[RAW]`.
 */
export function buildQuarterlyStepSeries(
  bars: Array<{ timestamp: number; close?: number }>,
  valuations: ValuationQuarterDto[],
  metric: 'pe' | 'pb' | 'roe' | 'epsYoy',
  options?: BuildQuarterlyStepSeriesOptions,
): Array<number | undefined> {
  if (bars.length === 0 || valuations.length === 0) {
    return bars.map(() => undefined)
  }

  const stamped = valuations
    .map((q) => {
      const ts = resolveValuationQuarterTimestampMs(q)
      if (ts === null) return null
      const evalTs = parseYmdToUtcMs(q.priceEvalDate ?? q.contentDate) ?? ts
      return { q, ts, evalTs }
    })
    .filter((item): item is { q: ValuationQuarterDto; ts: number; evalTs: number } => item !== null)
    .sort((a, b) => a.ts - b.ts)

  if (stamped.length === 0) return bars.map(() => undefined)

  const isPriceRatioMetric = metric === 'pe' || metric === 'pb'
  const rawMode = (options?.adjustmentMode ?? '').trim().toLowerCase()
  const isUnadjustedPlane = rawMode === 'none' || rawMode === 'unadjusted' || rawMode === 'raw'
  const adj1D =
    isPriceRatioMetric && options?.adj1DBars && options.adj1DBars.length > 0
      ? options.adj1DBars
      : null
  const raw1D =
    isPriceRatioMetric && options?.raw1DBars && options.raw1DBars.length > 0
      ? options.raw1DBars
      : null

  // Resolve split-adjusted reference bars for `findAnchorCloseNear(evalTs)` AND per-bar split-adjusted closes
  let anchorSeries: ReadonlyArray<{ timestamp: number; close?: number }> = bars
  let resolveBarEvalClose = (idx: number): number | undefined => bars[idx]?.close

  if (adj1D) {
    anchorSeries = adj1D
    const cadence = detectBarCadenceKind(bars, options?.interval)
    const adjByYmd = new Map<string, number>()
    for (let i = 0; i < adj1D.length; i++) {
      const b = adj1D[i]!
      if (typeof b.close === 'number' && Number.isFinite(b.close) && b.close > 0) {
        const ymd = timestampMsToIctYmd(b.timestamp)
        if (ymd) adjByYmd.set(ymd, b.close)
      }
    }
    const rawByYmd = new Map<string, number>()
    if (raw1D) {
      for (let i = 0; i < raw1D.length; i++) {
        const b = raw1D[i]!
        if (typeof b.close === 'number' && Number.isFinite(b.close) && b.close > 0) {
          const ymd = timestampMsToIctYmd(b.timestamp)
          if (ymd) rawByYmd.set(ymd, b.close)
        }
      }
    }

    if (cadence === 'daily') {
      resolveBarEvalClose = (idx: number) => {
        const b = bars[idx]
        if (!b) return undefined
        const ymd = timestampMsToIctYmd(b.timestamp)
        if (ymd) {
          const hit = adjByYmd.get(ymd)
          if (hit !== undefined) return hit
        }
        const near = findNearestDailyBarWithinWindow(adj1D, b.timestamp, 36 * 3_600_000)
        if (near !== null) return near
        if (!isUnadjustedPlane) return b.close
        return undefined
      }
    } else if (cadence === 'intraday') {
      if (!isUnadjustedPlane) {
        resolveBarEvalClose = (idx: number) => bars[idx]?.close
      } else {
        resolveBarEvalClose = (idx: number) => {
          const b = bars[idx]
          if (!b || typeof b.close !== 'number' || !Number.isFinite(b.close) || b.close <= 0) {
            return undefined
          }
          const ymd = timestampMsToIctYmd(b.timestamp)
          if (ymd) {
            const adjDay = adjByYmd.get(ymd)
            const rawDay = rawByYmd.get(ymd)
            if (adjDay !== undefined && rawDay !== undefined && rawDay > 0) {
              return b.close * (adjDay / rawDay)
            }
            if (adjDay !== undefined) {
              return adjDay
            }
          }
          const nearAdj = findNearestDailyBarWithinWindow(adj1D, b.timestamp, 72 * 3_600_000)
          const nearRaw = raw1D
            ? findNearestDailyBarWithinWindow(raw1D, b.timestamp, 72 * 3_600_000)
            : null
          if (nearAdj !== null && nearRaw !== null && nearRaw > 0) {
            return b.close * (nearAdj / nearRaw)
          }
          return nearAdj ?? b.close
        }
      }
    } else {
      // Coarse (`1W` / `1M`)
      if (!isUnadjustedPlane) {
        resolveBarEvalClose = (idx: number) => bars[idx]?.close
      } else if (raw1D) {
        resolveBarEvalClose = (idx: number) => {
          const b = bars[idx]
          if (!b || typeof b.close !== 'number' || !Number.isFinite(b.close) || b.close <= 0) {
            return undefined
          }
          const nearAdj = findNearestDailyBarWithinWindow(adj1D, b.timestamp, 8 * 86_400_000)
          const nearRaw = findNearestDailyBarWithinWindow(raw1D, b.timestamp, 8 * 86_400_000)
          if (nearAdj !== null && nearRaw !== null && nearRaw > 0) {
            return b.close * (nearAdj / nearRaw)
          }
          return b.close
        }
      } else if (options?.corpEvents && options.corpEvents.length > 0) {
        const projected = applyPriceAdjustment(bars, 'splits', options.corpEvents)
        resolveBarEvalClose = (idx: number) => projected[idx]?.close
      }
    }
  } else if (
    isPriceRatioMetric &&
    isUnadjustedPlane &&
    options?.corpEvents &&
    options.corpEvents.length > 0
  ) {
    const projected = applyPriceAdjustment(bars, 'splits', options.corpEvents)
    anchorSeries = projected
    resolveBarEvalClose = (idx: number) => projected[idx]?.close
  }

  // Locate each quarter's contemporaneous split-adjusted close at `evalTs` (`priceEvalDate ?? contentDate`).
  // Note: VN `1D` bars open at `09:00 ICT` (`02:00Z`) while `evalTs` is `00:00Z`, so picking the temporally
  // nearest valid bar (`|firstAfter - ts| <= |ts - lastBefore|`) anchors directly to that trading day!
  const findAnchorCloseNear = (ts: number): number | null => {
    let lastBefore: { ts: number; close: number } | null = null
    let firstAfter: { ts: number; close: number } | null = null
    for (let i = 0; i < anchorSeries.length; i++) {
      const c = anchorSeries[i]?.close
      if (typeof c !== 'number' || !Number.isFinite(c) || c <= 0) continue
      const bTs = anchorSeries[i]!.timestamp
      if (bTs <= ts) {
        lastBefore = { ts: bTs, close: c }
      } else {
        firstAfter = { ts: bTs, close: c }
        break
      }
    }
    if (lastBefore && firstAfter) {
      return firstAfter.ts - ts <= ts - lastBefore.ts ? firstAfter.close : lastBefore.close
    }
    return lastBefore?.close ?? firstAfter?.close ?? null
  }

  interface QuarterEntry {
    ts: number
    staticVal?: number
    effectiveEps?: number
    effectiveBvps?: number
  }

  const entries: QuarterEntry[] = []
  for (let i = 0; i < stamped.length; i++) {
    const cur = stamped[i]!
    if (metric === 'pe') {
      const refClose = findAnchorCloseNear(cur.evalTs)
      let effEps: number | undefined
      if (
        refClose !== null &&
        typeof cur.q.pe === 'number' &&
        Number.isFinite(cur.q.pe) &&
        cur.q.pe > 0
      ) {
        effEps = refClose / cur.q.pe
      } else if (typeof cur.q.eps === 'number' && Number.isFinite(cur.q.eps) && cur.q.eps > 0) {
        effEps = cur.q.eps
        // Unit guard fallback when `cur.q.pe` is unavailable: normalize `kVND` vs `VND` (`1,000x`).
        if (refClose !== null) {
          const rawRatio = refClose / effEps
          if (refClose >= 1000 && effEps < 100 && rawRatio > 1000) {
            effEps *= 1000
          } else if (refClose < 500 && effEps >= 500 && rawRatio < 0.01) {
            effEps /= 1000
          }
        }
      }
      const staticPe = typeof cur.q.pe === 'number' && Number.isFinite(cur.q.pe) ? cur.q.pe : undefined
      if (effEps !== undefined || staticPe !== undefined) {
        entries.push({ ts: cur.ts, effectiveEps: effEps, staticVal: staticPe })
      }
    } else if (metric === 'pb') {
      const refClose = findAnchorCloseNear(cur.evalTs)
      let effBvps: number | undefined
      if (
        refClose !== null &&
        typeof cur.q.pb === 'number' &&
        Number.isFinite(cur.q.pb) &&
        cur.q.pb > 0
      ) {
        effBvps = refClose / cur.q.pb
      } else if (typeof cur.q.bvps === 'number' && Number.isFinite(cur.q.bvps) && cur.q.bvps > 0) {
        effBvps = cur.q.bvps
        if (refClose !== null) {
          const rawRatio = refClose / effBvps
          if (refClose >= 1000 && effBvps < 500 && rawRatio > 500) {
            effBvps *= 1000
          } else if (refClose < 500 && effBvps >= 1000 && rawRatio < 0.01) {
            effBvps /= 1000
          }
        }
      }
      const staticPb = typeof cur.q.pb === 'number' && Number.isFinite(cur.q.pb) ? cur.q.pb : undefined
      if (effBvps !== undefined || staticPb !== undefined) {
        entries.push({ ts: cur.ts, effectiveBvps: effBvps, staticVal: staticPb })
      }
    } else if (metric === 'roe') {
      if (typeof cur.q.roe === 'number' && Number.isFinite(cur.q.roe)) {
        entries.push({ ts: cur.ts, staticVal: cur.q.roe })
      }
    } else if (metric === 'epsYoy') {
      const curEps = cur.q.eps
      if (typeof curEps === 'number' && Number.isFinite(curEps)) {
        const targetPrevTs = cur.ts - 365 * 86_400_000
        let bestPrev: { eps: number; diff: number } | null = null
        for (let k = 0; k < i; k++) {
          const prevEps = stamped[k]!.q.eps
          if (typeof prevEps !== 'number' || !Number.isFinite(prevEps) || Math.abs(prevEps) < 1e-6) continue
          const diff = Math.abs(stamped[k]!.ts - targetPrevTs)
          if (diff <= 75 * 86_400_000 && (!bestPrev || diff < bestPrev.diff)) {
            bestPrev = { eps: prevEps, diff }
          }
        }
        if (bestPrev) {
          const val = ((curEps - bestPrev.eps) / Math.abs(bestPrev.eps)) * 100
          if (Number.isFinite(val)) {
            entries.push({ ts: cur.ts, staticVal: val })
          }
        }
      }
    }
  }

  if (entries.length === 0) return bars.map(() => undefined)

  const out: Array<number | undefined> = new Array(bars.length)
  let ptr = -1
  for (let i = 0; i < bars.length; i++) {
    const bTs = bars[i]!.timestamp
    while (ptr + 1 < entries.length && entries[ptr + 1]!.ts <= bTs) {
      ptr += 1
    }
    if (ptr < 0) {
      out[i] = undefined
      continue
    }
    const active = entries[ptr]!
    const barClose = resolveBarEvalClose(i)
    if (metric === 'pe' && active.effectiveEps && typeof barClose === 'number' && Number.isFinite(barClose) && barClose > 0) {
      out[i] = barClose / active.effectiveEps
    } else if (metric === 'pb' && active.effectiveBvps && typeof barClose === 'number' && Number.isFinite(barClose) && barClose > 0) {
      out[i] = barClose / active.effectiveBvps
    } else {
      out[i] = active.staticVal
    }
  }
  return out
}

function isLightDocumentTheme(): boolean {
  return typeof document !== 'undefined' && document.documentElement?.dataset?.theme === 'light'
}

function shouldUpdateOnExtendRev<D>(prev: Indicator<D>, current: Indicator<D>): { calc: boolean; draw: boolean } {
  const prevExt = prev.extendData as { calcRev?: unknown; ticker?: unknown; nonce?: unknown; asOf?: unknown } | null | undefined
  const curExt = current.extendData as { calcRev?: unknown; ticker?: unknown; nonce?: unknown; asOf?: unknown } | null | undefined
  const calc =
    prevExt?.calcRev !== curExt?.calcRev ||
    prevExt?.ticker !== curExt?.ticker ||
    prevExt?.asOf !== curExt?.asOf ||
    prevExt?.nonce !== curExt?.nonce ||
    JSON.stringify(prev.calcParams) !== JSON.stringify(current.calcParams)
  const draw =
    calc ||
    prev.visible !== current.visible ||
    prev.extendData !== current.extendData ||
    JSON.stringify(prev.styles) !== JSON.stringify(current.styles)
  return { calc, draw }
}

function drawFundaBadge(
  ctx: CanvasRenderingContext2D,
  boundingWidth: number,
  boundingHeight: number,
  label: string,
  hasData: boolean,
): void {
  if (boundingHeight <= 26) return
  const isLight = isLightDocumentTheme()
  ctx.save()
  ctx.font = '600 11px Inter, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif'
  const tw = ctx.measureText(label).width
  const bw = tw + 12
  const placeBelowWindowBar = boundingHeight >= 48
  const rightInset = placeBelowWindowBar ? 8 : 140
  const bx = Math.max(6, boundingWidth - bw - rightInset)
  const by = placeBelowWindowBar ? 32 : 4
  ctx.fillStyle = hasData
    ? isLight
      ? 'rgba(29, 78, 216, 0.13)'
      : 'rgba(41, 98, 255, 0.16)'
    : isLight
      ? 'rgba(75, 85, 99, 0.12)'
      : 'rgba(148, 152, 164, 0.16)'
  ctx.strokeStyle = hasData
    ? isLight
      ? '#1D4ED8'
      : '#2962FF'
    : isLight
      ? '#4B5563'
      : '#9498A4'
  ctx.lineWidth = 1
  ctx.beginPath()
  ctx.roundRect(bx, by, bw, 17, 3)
  ctx.fill()
  ctx.stroke()
  ctx.fillStyle = hasData
    ? isLight
      ? '#1D4ED8'
      : '#82AAFF'
    : isLight
      ? '#374151'
      : '#9498A4'
  ctx.textBaseline = 'middle'
  ctx.fillText(label, bx + 6, by + 8.5)
  ctx.restore()
}

interface FinPoint {
  val?: number
  hasData?: number
}

function createFundamentalIndicator(opts: {
  name: string
  shortName: string
  title: string
  metric: 'pe' | 'pb' | 'roe' | 'epsYoy'
  color: string
  suffix: string
  precision: number
}): IndicatorTemplate<FinPoint> {
  return {
    name: opts.name,
    shortName: opts.shortName,
    series: 'normal',
    calcParams: [],
    precision: opts.precision,
    shouldOhlc: false,
    shouldUpdate: shouldUpdateOnExtendRev,
    figures: [
      {
        key: 'val',
        title: `${opts.title}: `,
        type: 'line',
        styles: () => ({ color: opts.color, size: 1.8 }),
      },
    ],
    calc: (dataList: KLineData[], indicator) => {
      const ext = indicator.extendData as FundamentalExtendPayload | undefined
      const symHint = ext?.ticker ?? ''
      const cached = symHint ? getFundamentalsCache(symHint, ext?.asOf) : undefined
      if (!cached || cached.quarterlyValuations.length === 0) {
        // Strict Point-in-Time discipline (`W6-06`): NEVER draw a lookahead horizontal line
        // across past years using today's scalar P/E or P/B when quarterly history is unavailable!
        return dataList.map(() => ({ hasData: 0 }))
      }

      const safePlane = resolveSafeFundamentalSplitPlane(ext)
      const series = buildQuarterlyStepSeries(dataList, cached.quarterlyValuations, opts.metric, {
        interval: ext?.interval,
        adjustmentMode: ext?.adjustmentMode,
        adj1DBars: safePlane.adj1DBars,
        raw1DBars: safePlane.raw1DBars,
        corpEvents: safePlane.corpEvents,
      })
      const anyVal = series.some((v) => v !== undefined)
      if (!anyVal) return dataList.map(() => ({ hasData: 0 }))
      return series.map((val) => ({ val, hasData: val !== undefined ? 1 : 0 }))
    },
    createTooltipDataSource: ({ indicator, crosshair }) => {
      const idx = crosshair.dataIndex
      const pt = idx !== undefined ? indicator.result[idx] : indicator.result[indicator.result.length - 1]
      const formatted =
        typeof pt?.val === 'number' && Number.isFinite(pt.val)
          ? `${pt.val.toFixed(opts.precision)}${opts.suffix}`
          : '—'
      const legends: TooltipLegend[] = [{ title: `${opts.title}: `, value: formatted }]
      return {
        name: `${opts.shortName} (PIT)`,
        calcParamsText: '',
        legends,
        features: (indicator.styles as { tooltip?: { features?: never[] } } | null)?.tooltip?.features ?? [],
      }
    },
    draw: ({ ctx, bounding, indicator }) => {
      const ext = indicator.extendData as { ticker?: string; asOf?: string | null } | undefined
      const symHint = ext?.ticker ?? ''
      const isFutures = isVn30FuturesTicker(symHint)
      const cached = symHint ? getFundamentalsCache(symHint, ext?.asOf) : undefined
      const hasData = indicator.result.some((r) => r.hasData === 1 && r.val !== undefined)
      const srcLabel =
        cached?.source === 'yumeko_dn01'
          ? 'Yumeko DN01'
          : cached?.source === 'tradingview_fundamental'
            ? 'TradingView Quý'
            : 'BCTC Quý'
      drawFundaBadge(
        ctx,
        bounding.width,
        bounding.height,
        hasData
          ? `✓ ${opts.shortName} · ${srcLabel} (PIT)`
          : isFutures
            ? 'Chưa áp dụng cho Phái sinh VN30F'
            : `Chưa có BCTC Quý (${opts.shortName})`,
        hasData,
      )
      return false
    },
  }
}

export const finPeIndicator = createFundamentalIndicator({
  name: 'FIN_PE',
  shortName: 'P/E',
  title: 'P/E',
  metric: 'pe',
  color: '#2962FF',
  suffix: 'x',
  precision: 2,
})

export const finPbIndicator = createFundamentalIndicator({
  name: 'FIN_PB',
  shortName: 'P/B',
  title: 'P/B',
  metric: 'pb',
  color: '#089981',
  suffix: 'x',
  precision: 2,
})

export const finRoeIndicator = createFundamentalIndicator({
  name: 'FIN_ROE',
  shortName: 'ROE',
  title: 'ROE',
  metric: 'roe',
  color: '#FF9800',
  suffix: '%',
  precision: 1,
})

export const finEpsYoyIndicator = createFundamentalIndicator({
  name: 'FIN_EPS_YOY',
  shortName: 'EPS YoY',
  title: 'EPS YoY',
  metric: 'epsYoy',
  color: '#E040FB',
  suffix: '%',
  precision: 1,
})

/**
 * Multi-symbol causal `%`-rebased Comparison Overlay drawn cleanly on `candle_pane`:
 * aligns each compared symbol's percentage trajectory to the left-most visible base candlestick close,
 * preserving TradingView's crisp visual comparison while keeping the main symbol's price axis legible.
 */
export const compareOverlayIndicator: IndicatorTemplate<Record<string, never>> = {
  name: 'COMPARE_OVERLAY',
  shortName: 'So sánh',
  series: 'price',
  calcParams: [],
  shouldOhlc: false,
  shouldUpdate: shouldUpdateOnExtendRev,
  figures: [],
  calc: (dataList: KLineData[]) => dataList.map(() => ({})),
  draw: ({ ctx, chart, bounding, xAxis, yAxis, indicator }) => {
    const slotId = (indicator.extendData as { slotId?: string } | undefined)?.slotId
    if (!slotId) return false
    const resp = getCompareSeriesCache(slotId)
    if (!resp || resp.series.length === 0) return false

    const dataList = chart.getDataList()
    if (dataList.length === 0) return false
    const visibleRange = chart.getVisibleRange()
    const fromIdx = Math.max(0, visibleRange.from)
    const toIdx = Math.min(dataList.length - 1, visibleRange.to)
    if (fromIdx > toIdx) return false

    const anchorBar = dataList[fromIdx]
    const anchorBaseClose = anchorBar?.close
    if (!anchorBaseClose || !Number.isFinite(anchorBaseClose) || anchorBaseClose <= 0) return false

    ctx.save()
    ctx.beginPath()
    ctx.rect(bounding.left, bounding.top, bounding.width, bounding.height)
    ctx.clip()

    resp.series.forEach((item, sIdx) => {
      if (item.points.length === 0) return
      const color = COMPARE_COLORS[sIdx % COMPARE_COLORS.length]
      const pctByTs = new Map<number, number>()
      for (const pt of item.points) {
        pctByTs.set(pt.timestamp, pt.pct)
      }

      // Find visible anchor pct so curve starts cleanly at the left edge's base candlestick level!
      let anchorPct: number | null = null
      for (let i = fromIdx; i <= toIdx; i++) {
        const p = pctByTs.get(dataList[i].timestamp)
        if (typeof p === 'number' && Number.isFinite(p)) {
          anchorPct = p
          break
        }
      }
      if (anchorPct === null) return

      ctx.strokeStyle = color
      ctx.lineWidth = 1.7
      ctx.beginPath()
      let started = false
      let lastX = 0
      let lastY = 0
      let lastRelPct = 0

      for (let i = fromIdx; i <= toIdx; i++) {
        const pct = pctByTs.get(dataList[i].timestamp)
        if (typeof pct !== 'number' || !Number.isFinite(pct)) continue
        const relFactor = (100 + pct) / Math.max(1e-6, 100 + anchorPct)
        const mappedPrice = anchorBaseClose * relFactor
        const x = xAxis.convertToPixel(i)
        const y = yAxis.convertToPixel(mappedPrice)
        if (!Number.isFinite(x) || !Number.isFinite(y)) continue
        if (!started) {
          ctx.moveTo(x, y)
          started = true
        } else {
          ctx.lineTo(x, y)
        }
        lastX = x
        lastY = y
        lastRelPct = (relFactor - 1) * 100
      }
      if (started) {
        ctx.stroke()
        // Right-end symbol + % tag pill
        const sign = lastRelPct >= 0 ? '+' : ''
        const tag = `${item.symbol} ${sign}${lastRelPct.toFixed(1)}%`
        ctx.font = '600 10px Inter, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif'
        const tw = ctx.measureText(tag).width
        const bx = Math.min(bounding.left + bounding.width - tw - 14, lastX + 6)
        const by = Math.max(bounding.top + 4, Math.min(bounding.top + bounding.height - 20, lastY - 8))
        ctx.fillStyle = color
        ctx.beginPath()
        ctx.roundRect(bx, by, tw + 10, 16, 3)
        ctx.fill()
        ctx.fillStyle = '#0B0E14'
        ctx.textBaseline = 'middle'
        ctx.fillText(tag, bx + 5, by + 8)
      }
    })

    ctx.restore()
    return false
  },
}

export const WAVE4_FUNDAMENTAL_INDICATORS: IndicatorTemplate[] = [
  finPeIndicator as IndicatorTemplate,
  finPbIndicator as IndicatorTemplate,
  finRoeIndicator as IndicatorTemplate,
  finEpsYoyIndicator as IndicatorTemplate,
  compareOverlayIndicator as IndicatorTemplate,
]
