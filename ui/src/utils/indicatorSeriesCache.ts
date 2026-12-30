import type {
  MarketSlotGearboxSnapshotDto,
  QmvRealChartSeriesDto,
  SymbolFundamentalsResponse,
  ValuationQuarterDto,
} from '../types/market'
import { formatYmd, toIctYmdString } from './vnSessionClock'

export interface ReplayCausalClockLike {
  active?: boolean
  cutoffTimestampMs?: number | null
  currentBarTimestampMs?: number | null
  cutoffBar?: { timestamp?: number | null } | null
  steppedBar?: { timestamp?: number | null } | null
  blindDrill?: { enabled?: boolean; revealed?: boolean } | null
}

const fundamentalsByKey = new Map<string, SymbolFundamentalsResponse>()
const qmvSeriesByKey = new Map<string, QmvRealChartSeriesDto>()
const inFlightQmvSeriesByKey = new Map<string, Promise<QmvRealChartSeriesDto>>()

let activeCausalAsOf: string | null = null

function bareSym(ticker: string): string {
  const up = ticker.trim().toUpperCase()
  const idx = up.lastIndexOf(':')
  return idx >= 0 ? up.slice(idx + 1) : up
}

/**
 * Normalizes an optional Point-in-Time `asOf` string into `'LIVE'` (for `null` / `undefined` / `''`)
 * or canonical `'YYYY-MM-DD'`.
 */
export function normalizeAsOfKey(asOf?: string | null): string {
  if (asOf == null) return 'LIVE'
  const trimmed = asOf.trim()
  if (!trimmed || trimmed.toUpperCase() === 'LIVE') return 'LIVE'
  const m = /^(\d{4}-\d{2}-\d{2})/.exec(trimmed)
  return m ? m[1]! : trimmed
}

export function buildIndicatorSeriesCacheKey(ticker: string, asOf?: string | null): string {
  return `${bareSym(ticker)}|${normalizeAsOfKey(asOf)}`
}

/**
 * Resolves the effective causal Point-in-Time `YYYY-MM-DD` date (`Asia/Ho_Chi_Minh`, `UTC+7`)
 * across both `yumekoAsOf` and active `Bar Replay` (`min(yumekoAsOf, replayIctYmd)` when both exist,
 * or `null` when running live with no PIT lock).
 */
export function resolveEffectiveCausalAsOf(
  yumekoAsOf: string | null | undefined,
  replay: ReplayCausalClockLike | null | undefined,
): string | null {
  const rawBase = typeof yumekoAsOf === 'string' ? yumekoAsOf.trim() : ''
  const baseMatch = /^(\d{4}-\d{2}-\d{2})/.exec(rawBase)
  const baseAsOf = baseMatch ? baseMatch[1]! : null

  if (!replay?.active) {
    return baseAsOf
  }

  const rawTs =
    replay.cutoffTimestampMs ??
    replay.currentBarTimestampMs ??
    replay.cutoffBar?.timestamp ??
    replay.steppedBar?.timestamp ??
    null
  const replayYmd = toIctYmdString(rawTs) || null
  if (!replayYmd) {
    return baseAsOf
  }
  if (!baseAsOf) {
    return replayYmd
  }
  return baseAsOf <= replayYmd ? baseAsOf : replayYmd
}

/**
 * Updates the active causal `asOf` context (`null` = `'LIVE'`, or `'YYYY-MM-DD'`) so 1-argument
 * callers (including Gate-7 sealed `sumiV4SignatureIndicators.ts`) automatically read from the
 * active PIT cache slot without ever touching `'LIVE'` 2026 entries during historical Bar Replay.
 */
export function setActiveCausalAsOf(asOf: string | null | undefined): void {
  const norm = normalizeAsOfKey(asOf)
  activeCausalAsOf = norm === 'LIVE' ? null : norm
}

export function getActiveCausalAsOf(): string | null {
  return activeCausalAsOf
}

function resolveLookupAsOfKey(asOf?: string | null): string {
  return asOf !== undefined ? normalizeAsOfKey(asOf) : normalizeAsOfKey(activeCausalAsOf)
}

function resolveQuarterEffectiveYmd(q: ValuationQuarterDto): string | null {
  if (q.contentDate && q.contentDate.trim().length >= 10) {
    const slice = q.contentDate.trim().slice(0, 10)
    if (/^\d{4}-\d{2}-\d{2}$/.test(slice)) return slice
  }
  const p = q.period.trim().toUpperCase()
  const m1 = /^(\d{4})[-/\s]?Q([1-4])$/.exec(p)
  const m2 = /^Q([1-4])[-/\s]?(\d{4})$/.exec(p)
  const year = m1 ? Number(m1[1]) : m2 ? Number(m2[2]) : /^(\d{4})$/.test(p) ? Number(p) : NaN
  const quarter = m1 ? Number(m1[2]) : m2 ? Number(m2[1]) : 4
  if (!Number.isFinite(year) || year < 1990 || year > 2100) return null
  const monthEnd = quarter * 3
  const endDt = new Date(Date.UTC(year, monthEnd, 0))
  return formatYmd(endDt.getUTCFullYear(), endDt.getUTCMonth() + 1, endDt.getUTCDate())
}

/**
 * Frontend Point-in-Time firewall: strips any quarterly valuation published after `asOf` (`YYYY-MM-DD`)
 * and re-anchors top-level scalar `pe/pb/roe/eps/bvps` to the latest causal quarter `<= asOf`.
 */
export function clampFundamentalsToCausalAsOf(
  data: SymbolFundamentalsResponse,
  asOf?: string | null,
): SymbolFundamentalsResponse {
  const asOfKey = normalizeAsOfKey(asOf)
  if (asOfKey === 'LIVE') return data

  const causalQuarters = data.quarterlyValuations.filter((q) => {
    const qYmd = resolveQuarterEffectiveYmd(q)
    return qYmd !== null && qYmd <= asOfKey
  })
  if (causalQuarters.length === data.quarterlyValuations.length) {
    return data
  }

  let latestQ: ValuationQuarterDto | null = null
  let latestYmd = ''
  for (const q of causalQuarters) {
    const qYmd = resolveQuarterEffectiveYmd(q) ?? ''
    if (!latestQ || qYmd >= latestYmd) {
      latestQ = q
      latestYmd = qYmd
    }
  }

  return {
    ...data,
    marketCapBasic: null,
    pe: latestQ?.pe ?? null,
    pb: latestQ?.pb ?? null,
    ps: latestQ?.ps ?? null,
    evEbitda: latestQ?.evEbitda ?? null,
    roe: latestQ?.roe ?? null,
    roa: latestQ?.roa ?? null,
    eps: latestQ?.eps ?? null,
    bvps: latestQ?.bvps ?? null,
    debtToEquity: latestQ?.debtToEquity ?? null,
    quarterlyValuations: causalQuarters,
  }
}

export function setFundamentalsCache(
  ticker: string,
  data: SymbolFundamentalsResponse,
  asOf?: string | null,
): void {
  const sym = bareSym(ticker)
  if (!sym) return
  const asOfKey = resolveLookupAsOfKey(asOf)
  const clamped = asOfKey === 'LIVE' ? data : clampFundamentalsToCausalAsOf(data, asOfKey)
  fundamentalsByKey.set(`${sym}|${asOfKey}`, clamped)
}

export function getFundamentalsCache(
  ticker: string,
  asOf?: string | null,
): SymbolFundamentalsResponse | undefined {
  const sym = bareSym(ticker)
  if (!sym) return undefined
  return fundamentalsByKey.get(`${sym}|${resolveLookupAsOfKey(asOf)}`)
}

export function clearFundamentalsCache(): void {
  fundamentalsByKey.clear()
}

export function setQmvRealSeriesCache(
  ticker: string,
  series: QmvRealChartSeriesDto,
  asOf?: string | null,
): void {
  const sym = bareSym(ticker)
  if (!sym) return
  const asOfKey = resolveLookupAsOfKey(asOf)
  const key = `${sym}|${asOfKey}`
  const prev = qmvSeriesByKey.get(key)
  // PIT Firewall (`[P0-02]` / `[P1-13]`): NEVER carry over a `'LIVE'` 2026 `marketSlotGearbox`
  // into historical queries (`asOfKey !== 'LIVE'`) when the historical response has `marketSlotGearbox == null`!
  const stored =
    asOfKey === 'LIVE' &&
    series.marketSlotGearbox == null &&
    prev?.marketSlotGearbox != null
      ? { ...series, marketSlotGearbox: prev.marketSlotGearbox }
      : series
  qmvSeriesByKey.set(key, stored)
}

export function ensureQmvFallbackSlotGearbox(
  ticker: string,
  gearbox: MarketSlotGearboxSnapshotDto | null | undefined,
  asOf?: string | null,
): void {
  if (!ticker || !gearbox) return
  const sym = bareSym(ticker)
  if (!sym) return
  const asOfKey = resolveLookupAsOfKey(asOf)
  // Never inject live 2026 fallback routine gearbox into a historical PIT cache slot!
  if (asOfKey !== 'LIVE') return
  const key = `${sym}|LIVE`
  const existing = qmvSeriesByKey.get(key)
  if (!existing) {
    qmvSeriesByKey.set(key, {
      symbol: sym,
      asOf: null,
      isProviderProprietary: false,
      sourceProvenance: 'local_proxy',
      stockBb: [],
      activeMoney: [],
      foreignFlow: [],
      marketSlotGearbox: gearbox,
    })
  } else if (existing.marketSlotGearbox == null) {
    qmvSeriesByKey.set(key, {
      ...existing,
      marketSlotGearbox: gearbox,
    })
  }
}

export function getQmvRealSeriesCache(
  ticker: string,
  asOf?: string | null,
): QmvRealChartSeriesDto | undefined {
  const sym = bareSym(ticker)
  if (!sym) return undefined
  return qmvSeriesByKey.get(`${sym}|${resolveLookupAsOfKey(asOf)}`)
}

export function fetchQmvRealSeriesSingleFlight(
  ticker: string,
  asOf: string | null | undefined,
  fetcher: (ticker: string, asOf: string | null) => Promise<QmvRealChartSeriesDto>,
): Promise<QmvRealChartSeriesDto> {
  const sym = bareSym(ticker)
  const normAsOf = normalizeAsOfKey(asOf)
  const key = `${sym}|${normAsOf}`
  const existing = inFlightQmvSeriesByKey.get(key)
  if (existing) return existing
  const effectiveArg = normAsOf === 'LIVE' ? null : normAsOf
  const promise = fetcher(ticker, effectiveArg)
    .then((series) => {
      setQmvRealSeriesCache(ticker, series, effectiveArg)
      return series
    })
    .finally(() => {
      if (inFlightQmvSeriesByKey.get(key) === promise) {
        inFlightQmvSeriesByKey.delete(key)
      }
    })
  inFlightQmvSeriesByKey.set(key, promise)
  return promise
}

export function clearQmvRealSeriesCache(): void {
  qmvSeriesByKey.clear()
  inFlightQmvSeriesByKey.clear()
  activeCausalAsOf = null
}
