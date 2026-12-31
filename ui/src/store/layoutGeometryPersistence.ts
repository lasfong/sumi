import type {
  AutonomousArmedOrderDto,
  BottomDockTab,
  ChartPaneConfig,
  CompanionFocusCard,
  GridLayoutKind,
  IntervalKey,
  LabToolKey,
  SymbolPlanNoteV1,
  ThemeMode,
  UiMode,
  WatchlistQuoteSnapshot,
} from '../types/market'
import { snapPriceToVenueTick, timestampMsToIctYmd } from '../utils/vnMarket'
import {
  clampVnQuoteTimestampMs,
  isVnExchangeTicker,
  lastCompletedVnEodSessionYmd,
  latestActiveOrCompletedVnSessionYmd,
  toIctYmdString,
} from '../utils/vnSessionClock'
import { SETTINGS_SCHEMA_VERSION, type SyncOptions } from './indicatorTemplatesCatalog'

export type TimezoneMode = 'auto' | 'Asia/Ho_Chi_Minh' | 'Etc/UTC'

export type CompanionLayoutPreset = 'balanced' | 'focus_ai' | 'zen_chart'

export const LAYOUT_GEOMETRY_STORAGE_KEY = 'sumi_layout_geom_v433'
export const UI_MODE_CACHE_STORAGE_KEY = 'sumi_ui_mode_cache'
export const AUTO_EOD_SETTLE_STORAGE_KEY = 'sumi_last_auto_eod_settle_ymd_v46'
export const AUTO_SCORECARD_SEAL_STORAGE_KEY = 'sumi_last_auto_scorecard_ymd_v46'
export const SCREENER_LAST_FILTER_STORAGE_KEY = 'sumi_screener_last_filter_v45'
export const RRG_SCOPE_STORAGE_KEY = 'sumi_rrg_scope_v45'
export const DEFAULT_COMPANION_TOP_CARD_HEIGHT = 256
export const DEFAULT_SUMI_AGENT_WIDTH = 380
export const COMPACT_SPLIT_DOCK_VIEWPORT_HEIGHT = 800
export const DEFAULT_COMPACT_SPLIT_DOCK_HEIGHT = 308
export const DEFAULT_REPLAY_COMPACT_SPLIT_DOCK_HEIGHT = 260
export const MAX_PERSISTED_COMPACT_SPLIT_DOCK_HEIGHT = 316
export const DEFAULT_STANDARD_SPLIT_DOCK_HEIGHT = 276
export const DEFAULT_BROWSER_SPLIT_DOCK_HEIGHT = 312

export function defaultSplitBottomDockHeight(viewportH: number, replayActive = false): number {
  const safeVh = Number.isFinite(viewportH) && viewportH > 0 ? viewportH : 900
  if (safeVh < 600) {
    return Math.max(150, Math.floor(safeVh * 0.44))
  }
  if (safeVh <= COMPACT_SPLIT_DOCK_VIEWPORT_HEIGHT) {
    return replayActive
      ? DEFAULT_REPLAY_COMPACT_SPLIT_DOCK_HEIGHT
      : DEFAULT_COMPACT_SPLIT_DOCK_HEIGHT
  }
  return DEFAULT_BROWSER_SPLIT_DOCK_HEIGHT
}

/**
 * Pure render-time Split-Dock height resolver (`[P1-04]` + `[P1-01]`):
 * - NEVER writes transient zoom/resize clamping (`640×380 -> 1440×900`) back into persisted store/SQLite!
 * - Preserves `276px` in Node SSR (`isSsr === true`), `308px` (`>= 7` full `28px` Screener rows + `candle_pane >= 256px`)
 *   on Live `1280×760`, `260px` (`candle_pane >= 256px` > 20%) during `1280×760` Bar Replay, and `>= 312px` (`8+` rows)
 *   on `1440×900+` viewports (healing any legacy `< 276px` persisted value unless actively dragged in-session).
 */
export function computeRenderedSplitBottomDockHeight(opts: {
  persistedOrCurrentHeight: number | null | undefined
  viewportH: number
  replayActive?: boolean
  userResizedInCurrentSession?: boolean
  isSsr?: boolean
}): number {
  const fallback = opts.isSsr
    ? DEFAULT_STANDARD_SPLIT_DOCK_HEIGHT
    : DEFAULT_BROWSER_SPLIT_DOCK_HEIGHT
  const raw =
    typeof opts.persistedOrCurrentHeight === 'number' &&
    Number.isFinite(opts.persistedOrCurrentHeight) &&
    opts.persistedOrCurrentHeight > 0
      ? Math.round(opts.persistedOrCurrentHeight)
      : fallback

  if (opts.isSsr) {
    return raw
  }

  const safeVh = Number.isFinite(opts.viewportH) && opts.viewportH > 0 ? opts.viewportH : 900
  if (safeVh < 600) {
    return Math.min(raw, Math.max(150, Math.floor(safeVh * 0.44)))
  }

  const healedBase = opts.userResizedInCurrentSession
    ? raw
    : Math.max(DEFAULT_BROWSER_SPLIT_DOCK_HEIGHT, raw)

  if (safeVh <= COMPACT_SPLIT_DOCK_VIEWPORT_HEIGHT) {
    if (opts.replayActive) {
      return opts.userResizedInCurrentSession
        ? Math.max(180, Math.min(raw, 320))
        : Math.min(healedBase, DEFAULT_REPLAY_COMPACT_SPLIT_DOCK_HEIGHT)
    }
    return opts.userResizedInCurrentSession
      ? Math.max(180, Math.min(raw, 340))
      : Math.min(Math.max(healedBase, 304), MAX_PERSISTED_COMPACT_SPLIT_DOCK_HEIGHT)
  }

  const desktopMax = Math.max(
    240,
    Math.floor(safeVh * (opts.userResizedInCurrentSession ? 0.55 : 0.44)),
  )
  return Math.max(180, Math.min(healedBase, desktopMax))
}

export function resolveEffectiveSplitBottomDockHeight(opts: {
  persistedOrCurrentHeight: number | null | undefined
  viewportH: number
  replayActive?: boolean
  userResizedInCurrentSession?: boolean
  isSsr?: boolean
}): number {
  return computeRenderedSplitBottomDockHeight(opts)
}

export interface DeviceLayoutGeometryV433 {
  companionLeftWidth: number | null
  companionTopCardHeight: number
  sumiAgentWidth: number
  leftRailCollapsed: boolean
}

export function defaultCompanionLeftWidth(viewportW: number): number {
  if (viewportW >= 1800) return 560
  if (viewportW >= 1360) return 520
  return 480
}

export function clampCompanionLeftWidth(width: number, viewportW: number): number {
  const safeVw = Number.isFinite(viewportW) && viewportW > 480 ? viewportW : 1280
  const maxW = Math.max(320, Math.min(780, Math.round(safeVw * 0.66)))
  return Math.max(320, Math.min(maxW, Math.round(width)))
}

export function clampCompanionTopCardHeight(height: number, leftColH: number): number {
  const safeH = Number.isFinite(leftColH) && leftColH > 220 ? leftColH : 722
  const maxH = Math.max(105, Math.min(400, Math.round(safeH * 0.5)))
  return Math.max(105, Math.min(maxH, Math.round(height)))
}

export function clampSumiAgentDrawerWidth(width: number, viewportW: number): number {
  const safeVw = Number.isFinite(viewportW) && viewportW > 480 ? viewportW : 1440
  const maxW = Math.max(300, Math.min(760, Math.round(safeVw * 0.6)))
  return Math.max(300, Math.min(maxW, Math.round(width)))
}

export function currentViewportSize(): { w: number; h: number } {
  if (typeof window !== 'undefined' && window.innerWidth > 0 && window.innerHeight > 0) {
    return { w: window.innerWidth, h: window.innerHeight }
  }
  return { w: 1440, h: 780 }
}

export function isCompactViewport(): boolean {
  return typeof window !== 'undefined' && window.innerWidth < 1800
}

function getBrowserLocalStorage(): Storage | null {
  if (typeof window === 'undefined') return null
  try {
    return window.localStorage ?? null
  } catch {
    return null
  }
}

export function readDeviceLayoutGeometry(): DeviceLayoutGeometryV433 {
  const { w, h } = currentViewportSize()
  const fallback: DeviceLayoutGeometryV433 = {
    companionLeftWidth: null,
    companionTopCardHeight: DEFAULT_COMPANION_TOP_CARD_HEIGHT,
    sumiAgentWidth: DEFAULT_SUMI_AGENT_WIDTH,
    leftRailCollapsed: false,
  }
  const storage = getBrowserLocalStorage()
  if (!storage) return fallback
  try {
    const raw = storage.getItem(LAYOUT_GEOMETRY_STORAGE_KEY)
    if (!raw) return fallback
    const parsed = JSON.parse(raw) as Partial<DeviceLayoutGeometryV433>
    return {
      companionLeftWidth:
        typeof parsed.companionLeftWidth === 'number' && Number.isFinite(parsed.companionLeftWidth)
          ? clampCompanionLeftWidth(parsed.companionLeftWidth, w)
          : null,
      companionTopCardHeight:
        typeof parsed.companionTopCardHeight === 'number' &&
        Number.isFinite(parsed.companionTopCardHeight)
          ? clampCompanionTopCardHeight(parsed.companionTopCardHeight, Math.max(240, h - 38))
          : DEFAULT_COMPANION_TOP_CARD_HEIGHT,
      sumiAgentWidth:
        typeof parsed.sumiAgentWidth === 'number' && Number.isFinite(parsed.sumiAgentWidth)
          ? clampSumiAgentDrawerWidth(parsed.sumiAgentWidth, w)
          : DEFAULT_SUMI_AGENT_WIDTH,
      leftRailCollapsed: Boolean(parsed.leftRailCollapsed),
    }
  } catch {
    return fallback
  }
}

export function persistDeviceLayoutGeometry(geom: DeviceLayoutGeometryV433): void {
  const storage = getBrowserLocalStorage()
  if (!storage) return
  try {
    storage.setItem(LAYOUT_GEOMETRY_STORAGE_KEY, JSON.stringify(geom))
  } catch {
    // ignore storage quota errors
  }
}

export function readCachedUiMode(): UiMode {
  const storage = getBrowserLocalStorage()
  if (!storage) return 'companion'
  try {
    const raw = storage.getItem(UI_MODE_CACHE_STORAGE_KEY)
    return raw === 'pro' || raw === 'lab' ? raw : 'companion'
  } catch {
    return 'companion'
  }
}

export function writeCachedUiMode(mode: UiMode): void {
  const storage = getBrowserLocalStorage()
  if (!storage) return
  try {
    storage.setItem(UI_MODE_CACHE_STORAGE_KEY, mode)
  } catch {
    // ignore
  }
}

export function readPersistedAutoSettleYmd(storageKey: string): string | null {
  const storage = getBrowserLocalStorage()
  if (!storage) return null
  try {
    const raw = storage.getItem(storageKey)?.trim() ?? ''
    return /^\d{4}-\d{2}-\d{2}$/.test(raw) ? raw : null
  } catch {
    return null
  }
}

export function writePersistedAutoSettleYmd(storageKey: string, ymd: string | null): void {
  const storage = getBrowserLocalStorage()
  if (!storage) return
  try {
    if (!ymd) {
      storage.removeItem(storageKey)
    } else if (/^\d{4}-\d{2}-\d{2}$/.test(ymd.trim())) {
      storage.setItem(storageKey, ymd.trim())
    }
  } catch {
    // ignore storage errors
  }
}

export function sanitizeSettingsFieldUpdatedAtMs(raw: unknown): Record<string, number> {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return {}
  const out: Record<string, number> = {}
  for (const [k, v] of Object.entries(raw as Record<string, unknown>)) {
    const key = k.trim()
    if (key && typeof v === 'number' && Number.isFinite(v) && v > 0) {
      out[key] = Math.round(v)
    }
  }
  return out
}

export function stampSettingsFieldTimestamps(
  current: Record<string, number>,
  fields: readonly string[],
  nowMs = Date.now(),
): Record<string, number> {
  if (fields.length === 0) return current
  const safeTs = Number.isFinite(nowMs) && nowMs > 0 ? Math.round(nowMs) : Date.now()
  const next = { ...current }
  for (const field of fields) {
    const key = field.trim()
    if (key) {
      next[key] = safeTs
    }
  }
  return next
}

export function sanitizeScreenerLastFilterRecord(
  raw: unknown,
): Record<string, unknown> | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null
  return { ...(raw as Record<string, unknown>) }
}

export function readCachedScreenerLastFilter(): Record<string, unknown> | null {
  const storage = getBrowserLocalStorage()
  if (!storage) return null
  try {
    const raw = storage.getItem(SCREENER_LAST_FILTER_STORAGE_KEY)
    if (!raw) return null
    return sanitizeScreenerLastFilterRecord(JSON.parse(raw))
  } catch {
    return null
  }
}

export function writeCachedScreenerLastFilter(
  filter: Record<string, unknown> | null,
): void {
  const storage = getBrowserLocalStorage()
  if (!storage) return
  try {
    if (!filter) {
      storage.removeItem(SCREENER_LAST_FILTER_STORAGE_KEY)
    } else {
      storage.setItem(SCREENER_LAST_FILTER_STORAGE_KEY, JSON.stringify(filter))
    }
  } catch {
    // ignore storage errors
  }
}

const VALID_PERSISTED_RRG_SCOPES: ReadonlySet<string> = new Set([
  'PIT_DT1_DT2',
  'ALL_VN',
  'QMV60',
  'QMV30',
  'DT1',
  'HOSE',
  'HNX',
  'UPCOM',
])

export function sanitizeRrgScopeCode(raw: unknown): string | null {
  if (typeof raw !== 'string') return null
  const clean = raw.trim().toUpperCase()
  return VALID_PERSISTED_RRG_SCOPES.has(clean) ? clean : null
}

export function readCachedRrgScope(fallback = 'PIT_DT1_DT2'): string {
  const storage = getBrowserLocalStorage()
  if (!storage) return fallback
  try {
    return sanitizeRrgScopeCode(storage.getItem(RRG_SCOPE_STORAGE_KEY)) ?? fallback
  } catch {
    return fallback
  }
}

export function writeCachedRrgScope(scope: string): void {
  const storage = getBrowserLocalStorage()
  if (!storage) return
  const clean = sanitizeRrgScopeCode(scope)
  if (!clean) return
  try {
    storage.setItem(RRG_SCOPE_STORAGE_KEY, clean)
  } catch {
    // ignore storage errors
  }
}

export function applyThemeToDocument(theme: ThemeMode): void {
  if (typeof document === 'undefined') return
  document.documentElement.dataset.theme = theme
  const meta = document.querySelector('meta[name="color-scheme"]')
  if (meta) {
    meta.setAttribute('content', theme)
  }
  const storage = getBrowserLocalStorage()
  if (storage) {
    try {
      storage.setItem('sumi-theme', theme)
    } catch {
      // ignore
    }
  }
}

export function parseIctMinutesSinceMidnight(nowIctIso: string | null | undefined): number | null {
  if (!nowIctIso) return null
  const m = /(\d{2}):(\d{2})/.exec(nowIctIso)
  if (!m) return null
  const hh = Number(m[1])
  const mm = Number(m[2])
  if (!Number.isFinite(hh) || !Number.isFinite(mm)) return null
  return hh * 60 + mm
}

/**
 * Merges a SQLite `get_watchlist_snapshots` bar snapshot (`snap`, whose `timestampMs` is the `1D`
 * bar's session-open timestamp) into an existing `quotesMap` entry (`cur`), ensuring a fresher
 * live WebSocket tick from `applyLiveQuote` (`cur.isLiveQuote === true`) is never clobbered by the
 * session-open bar while still hydrating static symbol metadata (`vnBand`, `avgVol20`, `pricePrecision`).
 */
export function mergeWatchlistSnapshotPreservingLiveQuote(
  cur: WatchlistQuoteSnapshot | undefined,
  snap: WatchlistQuoteSnapshot,
): WatchlistQuoteSnapshot {
  if (
    !cur?.isLiveQuote ||
    typeof cur.timestampMs !== 'number' ||
    !Number.isFinite(cur.timestampMs) ||
    cur.timestampMs <= 0
  ) {
    return snap
  }
  if (
    typeof snap.timestampMs === 'number' &&
    Number.isFinite(snap.timestampMs) &&
    snap.timestampMs > cur.timestampMs
  ) {
    return snap
  }
  const curYmd = timestampMsToIctYmd(cur.timestampMs)
  const snapYmd = timestampMsToIctYmd(snap.timestampMs)
  if (snapYmd && curYmd && snapYmd > curYmd) {
    return snap
  }

  const avgVol20 =
    typeof snap.avgVol20 === 'number' && Number.isFinite(snap.avgVol20) && snap.avgVol20 > 0
      ? snap.avgVol20
      : typeof cur.avgVol20 === 'number' && Number.isFinite(cur.avgVol20) && cur.avgVol20 > 0
        ? cur.avgVol20
        : null
  const curVol =
    typeof cur.volume === 'number' && Number.isFinite(cur.volume) && cur.volume >= 0
      ? cur.volume
      : null
  const snapVol =
    typeof snap.volume === 'number' && Number.isFinite(snap.volume) && snap.volume >= 0
      ? snap.volume
      : null
  const volume =
    curYmd && snapYmd && curYmd === snapYmd && curVol !== null && snapVol !== null
      ? Math.max(curVol, snapVol)
      : (curVol ?? snapVol ?? null)
  const rvol20 =
    avgVol20 !== null &&
    avgVol20 > 0 &&
    typeof volume === 'number' &&
    Number.isFinite(volume) &&
    volume >= 0
      ? volume / avgVol20
      : (cur.rvol20 ?? snap.rvol20 ?? null)
  const prevClose = cur.prevClose ?? snap.prevClose ?? null
  const lastPrice = cur.lastPrice ?? snap.lastPrice ?? null
  const change =
    cur.change ??
    (lastPrice !== null && prevClose !== null && prevClose > 0
      ? lastPrice - prevClose
      : snap.change)
  const changePercent =
    cur.changePercent ??
    (change !== null && prevClose !== null && prevClose > 0
      ? (change / prevClose) * 100
      : snap.changePercent)

  return {
    ...snap,
    ...cur,
    exchange: snap.exchange || cur.exchange,
    symbol: snap.symbol || cur.symbol,
    description: snap.description || cur.description,
    pricePrecision: snap.pricePrecision,
    vnBand: snap.vnBand ?? cur.vnBand ?? null,
    prevClose,
    lastPrice,
    change,
    changePercent,
    volume,
    avgVol20,
    rvol20,
    timestampMs: cur.timestampMs,
    isLiveQuote: true,
  }
}

export function reconcileQuotesMapWithVnSessionClock(
  quotesMap: Record<string, WatchlistQuoteSnapshot>,
  clearBeforeTsMs?: number,
  nowMs = Date.now(),
): Record<string, WatchlistQuoteSnapshot> {
  const activeYmd = latestActiveOrCompletedVnSessionYmd(nowMs)
  const completedEodYmd = lastCompletedVnEodSessionYmd(nowMs)
  const sessionSettled = activeYmd === completedEodYmd
  const nextMap: Record<string, WatchlistQuoteSnapshot> = {}
  for (const [k, v] of Object.entries(quotesMap)) {
    const tk = v.ticker || k
    const clampedTs =
      typeof v.timestampMs === 'number' && Number.isFinite(v.timestampMs) && v.timestampMs > 0
        ? clampVnQuoteTimestampMs(tk, v.timestampMs, nowMs)
        : v.timestampMs
    const quoteYmd = toIctYmdString(clampedTs)
    const shouldClearLive =
      Boolean(v.isLiveQuote) &&
      ((typeof clearBeforeTsMs === 'number' && (clampedTs ?? 0) < clearBeforeTsMs) ||
        (isVnExchangeTicker(tk) && sessionSettled && (!quoteYmd || quoteYmd <= completedEodYmd)))
    if (clampedTs !== v.timestampMs || shouldClearLive) {
      nextMap[k] = {
        ...v,
        timestampMs: clampedTs ?? null,
        isLiveQuote: shouldClearLive ? false : v.isLiveQuote,
      }
    } else {
      nextMap[k] = v
    }
  }
  return nextMap
}

export interface IncomingLiveQuotePayload {
  ticker: string
  exchange: string
  symbol: string
  last_price: number | null
  prev_close: number | null
  change: number | null
  change_percent: number | null
  volume: number | null
  open?: number | null
  high?: number | null
  low?: number | null
  bid?: number | null
  ask?: number | null
  timestamp_ms: number
}

export function mergeIncomingLiveQuoteSnapshot(
  cur: WatchlistQuoteSnapshot | undefined,
  quote: IncomingLiveQuotePayload,
  clampedIncomingTsMs: number,
  incomingYmd: string | null,
  hasIncomingPrice: boolean,
): WatchlistQuoteSnapshot | null {
  const curClampedTsMs =
    cur?.timestampMs != null && cur.timestampMs > 0
      ? clampVnQuoteTimestampMs(
          quote.ticker,
          cur.timestampMs,
          cur.timestampMs < 1e11 ? cur.timestampMs * 1000 : cur.timestampMs,
        )
      : null
  const curYmd = timestampMsToIctYmd(curClampedTsMs)
  if (cur && curYmd && incomingYmd && incomingYmd < curYmd) {
    return null
  }
  const sameSessionAsCur = !curYmd || !incomingYmd || curYmd === incomingYmd
  const nextIsLiveQuote = Boolean(hasIncomingPrice || (sameSessionAsCur && cur?.isLiveQuote))
  const nextTimestampMs = nextIsLiveQuote
    ? clampedIncomingTsMs
    : (curClampedTsMs ?? clampedIncomingTsMs)
  const prevClose =
    quote.prev_close ?? (sameSessionAsCur ? cur?.prevClose : cur?.lastPrice) ?? null
  const curPriceForDelta = hasIncomingPrice ? quote.last_price! : (cur?.lastPrice ?? null)
  const change =
    quote.change !== null && quote.change !== undefined
      ? quote.change
      : curPriceForDelta !== null && prevClose !== null && prevClose > 0
        ? curPriceForDelta - prevClose
        : sameSessionAsCur
          ? (cur?.change ?? null)
          : null
  const changePercent =
    quote.change_percent !== null && quote.change_percent !== undefined
      ? quote.change_percent
      : change !== null && prevClose !== null && prevClose > 0
        ? (change / prevClose) * 100
        : sameSessionAsCur
          ? (cur?.changePercent ?? null)
          : null
  const avgVol20 =
    typeof cur?.avgVol20 === 'number' && Number.isFinite(cur.avgVol20) && cur.avgVol20 > 0
      ? cur.avgVol20
      : typeof cur?.volume === 'number' &&
          cur.volume > 0 &&
          typeof cur?.rvol20 === 'number' &&
          Number.isFinite(cur.rvol20) &&
          cur.rvol20 > 0
        ? cur.volume / cur.rvol20
        : null
  const nextVolume = quote.volume ?? (sameSessionAsCur ? (cur?.volume ?? null) : null)
  const nextRvol20 =
    avgVol20 !== null &&
    avgVol20 > 0 &&
    typeof nextVolume === 'number' &&
    Number.isFinite(nextVolume) &&
    nextVolume >= 0
      ? nextVolume / avgVol20
      : sameSessionAsCur && typeof cur?.rvol20 === 'number' && Number.isFinite(cur.rvol20)
        ? cur.rvol20
        : null
  return {
    ticker: quote.ticker,
    exchange: cur?.exchange ?? quote.exchange,
    symbol: cur?.symbol ?? quote.symbol,
    description: cur?.description ?? quote.symbol,
    lastPrice: curPriceForDelta,
    prevClose,
    change,
    changePercent,
    volume: nextVolume,
    rvol20: nextRvol20,
    avgVol20,
    isLiveQuote: nextIsLiveQuote,
    open: quote.open ?? (sameSessionAsCur ? (cur?.open ?? null) : null),
    high: quote.high ?? (sameSessionAsCur ? (cur?.high ?? null) : null),
    low: quote.low ?? (sameSessionAsCur ? (cur?.low ?? null) : null),
    bid: quote.bid ?? (sameSessionAsCur ? (cur?.bid ?? null) : null),
    ask: quote.ask ?? (sameSessionAsCur ? (cur?.ask ?? null) : null),
    pricePrecision: cur?.pricePrecision ?? 2,
    vnBand: sameSessionAsCur ? (cur?.vnBand ?? null) : null,
    timestampMs: nextTimestampMs,
  }
}

export interface ScaledArmedOrderLot {
  lotShares: number
  settledSharesT1: number
  estimatedGrossVnd: number
  estimatedFeeTaxVnd: number
  scaleRatio: number
  belowMinBoardLot: boolean
  isCustomCapital: boolean
}

export const VN_BOARD_LOT_SHARES = 100

/**
 * Scales an armed `T+1` order from the simulator's reference NAV (`simNavVnd`, e.g. `8.25B VND`)
 * to the user's real VND capital (`userActualCapitalVnd`), enforcing Vietnam's statutory `100 CP`
 * board-lot floor and buy-side affordability cap (`0.15%` brokerage commission).
 * When `userActualCapitalVnd` is `null` (or `<= 0`), preserves the original simulator lot quantity.
 */
export function scaleArmedOrderForUserCapital(
  ord: AutonomousArmedOrderDto,
  simNavVnd: number,
  userActualCapitalVnd: number | null,
): ScaledArmedOrderLot {
  if (
    userActualCapitalVnd === null ||
    !Number.isFinite(userActualCapitalVnd) ||
    userActualCapitalVnd <= 0 ||
    !Number.isFinite(simNavVnd) ||
    simNavVnd <= 0
  ) {
    const baseLots =
      ord.nominalShares >= VN_BOARD_LOT_SHARES
        ? Math.max(
            VN_BOARD_LOT_SHARES,
            Math.floor((Math.round(ord.nominalShares) + 1e-6) / VN_BOARD_LOT_SHARES) *
              VN_BOARD_LOT_SHARES,
          )
        : Math.max(0, Math.round(ord.nominalShares))
    return {
      lotShares: baseLots,
      settledSharesT1: Math.max(0, Math.round(ord.settledSharesT1)),
      estimatedGrossVnd: ord.estimatedGrossVnd,
      estimatedFeeTaxVnd: ord.estimatedFeeTaxVnd,
      scaleRatio: 1,
      belowMinBoardLot: baseLots < VN_BOARD_LOT_SHARES,
      isCustomCapital: false,
    }
  }

  const scaleRatio = userActualCapitalVnd / simNavVnd
  const rawPx = Math.max(1, ord.rawOrderPriceVnd)
  const execPx = Math.max(rawPx, snapPriceToVenueTick(ord.ticker, rawPx))
  let lotShares =
    Math.floor((ord.nominalShares * scaleRatio + 1e-6) / VN_BOARD_LOT_SHARES) *
    VN_BOARD_LOT_SHARES
  if (ord.side === 'BUY') {
    const maxAffordableLots =
      Math.floor(userActualCapitalVnd / (execPx * 1.0015) / VN_BOARD_LOT_SHARES) *
      VN_BOARD_LOT_SHARES
    lotShares = Math.min(lotShares, Math.max(0, maxAffordableLots))
  }
  const belowMinBoardLot = lotShares < VN_BOARD_LOT_SHARES
  if (belowMinBoardLot) {
    lotShares = 0
  }
  const settledSharesT1 =
    Math.floor((ord.settledSharesT1 * scaleRatio + 1e-6) / VN_BOARD_LOT_SHARES) *
    VN_BOARD_LOT_SHARES
  const estimatedGrossVnd = lotShares * execPx
  const feeRate = ord.side === 'SELL' ? 0.0025 : ord.side === 'BUY' ? 0.0015 : 0
  const estimatedFeeTaxVnd = estimatedGrossVnd * feeRate

  return {
    lotShares,
    settledSharesT1: Math.max(0, settledSharesT1),
    estimatedGrossVnd,
    estimatedFeeTaxVnd,
    scaleRatio,
    belowMinBoardLot,
    isCustomCapital: true,
  }
}

export function snapQuickLimitOrderToVenue(
  ticker: string,
  price: number,
): { snapped: number; qty: number } {
  const upper = ticker.toUpperCase()
  const isVn30f = upper.includes('VN30F') || upper.includes('VN301!')
  const isHose = upper.startsWith('HOSE:')
  const isHnxOrUpcom = (upper.startsWith('HNX:') || upper.startsWith('UPCOM:')) && !isVn30f
  const isCrypto =
    upper.startsWith('BINANCE:') || upper.startsWith('OKX:') || upper.startsWith('BYBIT:')

  let tick = 0.01
  let qty = 1
  let decimals = 2
  if (isVn30f) {
    tick = 0.1
    qty = 1
    decimals = 1
  } else if (isHnxOrUpcom) {
    tick = 100
    qty = 100
    decimals = 0
  } else if (isHose) {
    tick = price >= 50000 ? 100 : price >= 10000 ? 50 : 10
    qty = 100
    decimals = 0
  } else if (isCrypto) {
    tick = price >= 100 ? 0.01 : 0.0001
    qty = price >= 1000 ? 0.01 : 1
    decimals = price >= 100 ? 2 : 4
  }

  const snapped = Number((Math.round(price / tick) * tick).toFixed(decimals))
  return { snapped, qty }
}

export interface WorkspaceSettingsPersistInput {
  theme: ThemeMode
  timezoneMode: TimezoneMode
  gridLayout: GridLayoutKind
  sync: SyncOptions
  activeSlotId: string
  panes: ChartPaneConfig[]
  preBlindDrillState: {
    slotId: string
    ticker: string
    interval: IntervalKey
    showVnBands: boolean
  } | null
  rightPanelOpen: boolean
  rightPanelWidth: number
  bottomDockOpen: boolean
  bottomDockHeight: number
  bottomDockTab: BottomDockTab
  activeWatchlistId: string
  showVnSessionBreaks: boolean
  userActualCapitalVnd: number | null
  eodSyncIncludePitBctc: boolean
  inspectorUseYumekoQmvReal: boolean
  uiMode: UiMode
  activeLabTool: LabToolKey
  companionCard: CompanionFocusCard
  symbolPlanNotes: Record<string, SymbolPlanNoteV1>
  symbolPlanNoteTombstones: Record<string, number>
  screenerLastFilter: Record<string, unknown> | null
  rrgScope: string
  settingsFieldUpdatedAtMs: Record<string, number>
}

export function buildWorkspaceSettingsPayload(
  state: WorkspaceSettingsPersistInput,
): Record<string, unknown> {
  const safeFallbackTicker =
    state.preBlindDrillState?.ticker && !state.preBlindDrillState.ticker.startsWith('MÃ ẨN')
      ? state.preBlindDrillState.ticker
      : (state.panes.find((p) => !p.ticker.startsWith('MÃ ẨN'))?.ticker ?? 'HOSE:FPT')
  const safeFallbackIsVn =
    safeFallbackTicker.startsWith('HOSE:') ||
    safeFallbackTicker.startsWith('HNX:') ||
    safeFallbackTicker.startsWith('UPCOM:')
  const persistedPanes = state.panes.map((p) =>
    p.ticker.startsWith('MÃ ẨN')
      ? {
          ...p,
          ticker: safeFallbackTicker,
          interval: state.preBlindDrillState?.interval ?? p.interval,
          showVnBands: state.preBlindDrillState?.showVnBands ?? safeFallbackIsVn,
        }
      : p,
  )
  return {
    settingsVersion: SETTINGS_SCHEMA_VERSION,
    theme: state.theme,
    timezoneMode: state.timezoneMode,
    gridLayout: state.gridLayout,
    sync: state.sync,
    activeSlotId: state.activeSlotId,
    panes: persistedPanes,
    rightPanelOpen: state.rightPanelOpen,
    rightPanelWidth: state.rightPanelWidth,
    bottomDockOpen: state.bottomDockOpen,
    bottomDockHeight: state.bottomDockHeight,
    bottomDockTab: state.bottomDockTab,
    activeWatchlistId: state.activeWatchlistId,
    showVnSessionBreaks: state.showVnSessionBreaks,
    userActualCapitalVnd: state.userActualCapitalVnd,
    eodSyncIncludePitBctc: state.eodSyncIncludePitBctc,
    inspectorUseYumekoQmvReal: state.inspectorUseYumekoQmvReal,
    uiMode: state.uiMode,
    activeLabTool: state.activeLabTool,
    companionCard: state.companionCard,
    symbolPlanNotes: state.symbolPlanNotes,
    symbolPlanNoteTombstones: state.symbolPlanNoteTombstones,
    screenerLastFilter: state.screenerLastFilter,
    rrgScope: state.rrgScope,
    settingsFieldUpdatedAtMs: state.settingsFieldUpdatedAtMs,
  }
}
