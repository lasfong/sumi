import { create } from 'zustand'
import type {
  ActiveAutonomousCampaignOverlay,
  AutonomousArmedOrderDto,
  AutonomousCampaignDto,
  AutonomousJournalRowDto,
  BacktestChartOverlayState,
  BottomDockTab,
  BrokerStateSnapshot,
  ChartPaneConfig,
  ChartStyleKind,
  CompanionFocusCard,
  CompanionFocusCardInput,
  CompanionChatSessionSummaryDto,
  CompanionPortfolioOverviewDto,
  CompanionRenderedChatItem,
  CompanionRoutineStatusDto,
  DataStatusResponse,
  DeepLinkPayload,
  ExportedVerdictListItem,
  ExportedVerdictReceipt,
  GridLayoutKind,
  IndicatorTemplateRecord,
  IntervalKey,
  LabToolKey,
  MagnetMode,
  OhlcvBar,
  PersonalForensicsFullReportDto,
  PriceAlertRecord,
  PriceScaleKind,
  PriorityMiniSyncReportDto,
  QmvRealChartSeriesDto,
  RealTradeCampaignDto,
  ReplaySnapshotResponse,
  SavedIndicatorSpec,
  SavedLayoutRecord,
  SavedReplaySessionRecord,
  SavedScreenRecord,
  StrategyBacktestResponse,
  StrategyPresetSlug,
  SumiAgentViewMode,
  SumiBackupSnapshotSummaryDto,
  SymbolFundamentalsResponse,
  SymbolPlanNoteStance,
  SymbolPlanNoteV1,
  SyncProgressPayload,
  SyncStatusDto,
  ThemeMode,
  TopDownSymbolContextDto,
  UiMode,
  WatchlistGroup,
  WatchlistQuoteSnapshot,
  WeeklyScenarioPlanV1,
  YumekoBridgeStatus,
} from '../types/market'
import * as api from '../api/tauri'
import { setFundamentalsCache } from '../chart/indicators/fundamentalIndicators'
import { setQmvRealSeriesCache } from '../chart/indicators/qmvRealIndicators'
import { notifyAlertTriggered, setOsNotificationEnabled } from '../utils/alertSound'
import {
  isSyntheticFormulaTicker,
  resolveCanonicalPlanNoteTicker,
  resolveEffectiveShowVnBands,
  snapPriceToVenueTick,
  timestampMsToIctYmd,
} from '../utils/vnMarket'
import {
  clampVnQuoteTimestampMs,
  isVnExchangeTicker,
  isVnExchangeTradingDayYmd,
  lastCompletedVnEodSessionYmd,
  latestActiveOrCompletedVnSessionYmd,
  toIctYmdString,
} from '../utils/vnSessionClock'

const SETTINGS_SCHEMA_VERSION = 2

export const INDICATOR_COLOR_PALETTE = [
  '#2962FF',
  '#FF9800',
  '#E040FB',
  '#00BCD4',
  '#FBC02D',
  '#26A69A',
  '#EF5350',
  '#AB47BC',
] as const

export type TimezoneMode = 'auto' | 'Asia/Ho_Chi_Minh' | 'Etc/UTC'

export type CompanionLayoutPreset = 'balanced' | 'focus_ai' | 'zen_chart'

export const LAYOUT_GEOMETRY_STORAGE_KEY = 'sumi_layout_geom_v433'
export const UI_MODE_CACHE_STORAGE_KEY = 'sumi_ui_mode_cache'
export const DEFAULT_COMPANION_TOP_CARD_HEIGHT = 256
export const DEFAULT_SUMI_AGENT_WIDTH = 380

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

export function normalizeCompanionFocusCard(raw: unknown): CompanionFocusCard {
  if (raw === 'portfolio') return 'portfolio'
  if (raw === 'opportunities' || raw === 'discipline' || raw === 'forensics') {
    return 'opportunities'
  }
  return 'plan'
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

const VALID_PLAN_NOTE_STANCES: ReadonlySet<SymbolPlanNoteStance> = new Set([
  'BUY_WATCH',
  'HOLD',
  'TRIM_WATCH',
  'OBSERVE',
])

export function normalizePlanNoteTickerKey(ticker: string): string {
  return ticker.trim().replace(/^@+/, '').toUpperCase()
}

export function resolveSymbolPlanNote(
  notes: Record<string, SymbolPlanNoteV1> | null | undefined,
  ticker: string | null | undefined,
): SymbolPlanNoteV1 | null {
  if (!notes || !ticker) return null
  const clean = normalizePlanNoteTickerKey(ticker)
  if (!clean || clean.startsWith('MÃ ẨN') || clean.startsWith('###')) return null
  if (notes[clean]) return notes[clean]
  const bare = clean.includes(':') ? (clean.split(':').pop() ?? clean) : clean
  if (notes[bare]) return notes[bare]
  for (const [k, v] of Object.entries(notes)) {
    const kBare = k.includes(':') ? (k.split(':').pop() ?? k) : k
    if (kBare === bare) return v
  }
  return null
}

function sanitizeNullablePositiveVnd(raw: unknown): number | null {
  if (typeof raw !== 'number' || !Number.isFinite(raw) || raw <= 0) return null
  return Math.round(raw * 100) / 100
}

export function sanitizeSymbolPlanNoteTombstonesMap(raw: unknown): Record<string, number> {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return {}
  const entries: Array<[string, number]> = []
  for (const [rawKey, val] of Object.entries(raw as Record<string, unknown>)) {
    if (typeof val !== 'number' || !Number.isFinite(val) || val <= 0) continue
    const clean = normalizePlanNoteTickerKey(rawKey)
    if (!clean || clean.startsWith('MÃ ẨN') || clean.startsWith('###')) continue
    const bare = clean.includes(':') ? (clean.split(':').pop() ?? clean) : clean
    if (!bare) continue
    entries.push([bare, Math.round(val)])
  }
  entries.sort((a, b) => b[1] - a[1])
  const out: Record<string, number> = {}
  for (const [bare, ts] of entries) {
    if (out[bare] === undefined) {
      out[bare] = ts
      if (Object.keys(out).length >= 128) break
    }
  }
  return out
}

export function sanitizeSymbolPlanNotesMap(raw: unknown): Record<string, SymbolPlanNoteV1> {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return {}
  const out: Record<string, SymbolPlanNoteV1> = {}
  for (const [rawKey, val] of Object.entries(raw as Record<string, unknown>)) {
    if (!val || typeof val !== 'object') continue
    const rec = val as Record<string, unknown>
    const key = normalizePlanNoteTickerKey(
      typeof rec.ticker === 'string' && rec.ticker.trim() ? rec.ticker : rawKey,
    )
    if (!key || key.startsWith('MÃ ẨN') || key.startsWith('###')) continue
    const stance: SymbolPlanNoteStance = VALID_PLAN_NOTE_STANCES.has(
      rec.stance as SymbolPlanNoteStance,
    )
      ? (rec.stance as SymbolPlanNoteStance)
      : 'OBSERVE'
    const triggerPriceVnd = sanitizeNullablePositiveVnd(rec.triggerPriceVnd)
    const stopLossVnd = sanitizeNullablePositiveVnd(rec.stopLossVnd)
    const targetPriceVnd = sanitizeNullablePositiveVnd(rec.targetPriceVnd)
    const noteVi = typeof rec.noteVi === 'string' ? rec.noteVi.trim().slice(0, 280) : ''
    const updatedAtMs =
      typeof rec.updatedAtMs === 'number' && Number.isFinite(rec.updatedAtMs) && rec.updatedAtMs > 0
        ? Math.round(rec.updatedAtMs)
        : 0
    if (!noteVi && triggerPriceVnd === null && stopLossVnd === null && targetPriceVnd === null) {
      continue
    }
    out[key] = {
      ticker: key,
      stance,
      triggerPriceVnd,
      stopLossVnd,
      targetPriceVnd,
      noteVi,
      updatedAtMs,
    }
  }
  return out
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

function currentViewportSize(): { w: number; h: number } {
  if (typeof window !== 'undefined' && window.innerWidth > 0 && window.innerHeight > 0) {
    return { w: window.innerWidth, h: window.innerHeight }
  }
  return { w: 1440, h: 780 }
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

function persistDeviceLayoutGeometry(geom: DeviceLayoutGeometryV433): void {
  const storage = getBrowserLocalStorage()
  if (!storage) return
  try {
    storage.setItem(LAYOUT_GEOMETRY_STORAGE_KEY, JSON.stringify(geom))
  } catch {
    // ignore storage quota errors
  }
}

function readCachedUiMode(): UiMode {
  const storage = getBrowserLocalStorage()
  if (!storage) return 'companion'
  try {
    const raw = storage.getItem(UI_MODE_CACHE_STORAGE_KEY)
    return raw === 'pro' || raw === 'lab' ? raw : 'companion'
  } catch {
    return 'companion'
  }
}

function writeCachedUiMode(mode: UiMode): void {
  const storage = getBrowserLocalStorage()
  if (!storage) return
  try {
    storage.setItem(UI_MODE_CACHE_STORAGE_KEY, mode)
  } catch {
    // ignore
  }
}

export interface SyncOptions {
  symbol: boolean
  interval: boolean
  crosshair: boolean
  dateRange: boolean
  drawings: boolean
}

export interface ToastNotice {
  id: string
  kind: 'info' | 'success' | 'warning' | 'error'
  message: string
}

export interface TradePlannerDraft {
  ticker?: string
  side?: 'LONG' | 'SHORT'
  entryPrice?: number
  stopLoss?: number
  targetPrice?: number
  accountEquity?: number
}

export interface PaperBrokerDraft {
  nonce: number
  ticker: string
  side: 'BUY' | 'SELL'
  quantity: number
  price: number
  stopLoss: number | null
  takeProfit: number | null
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

const VN_BOARD_LOT_SHARES = 100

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

export const DEFAULT_SYNC: SyncOptions = {
  symbol: true,
  interval: false,
  crosshair: true,
  dateRange: false,
  drawings: true,
}

const LEGACY_SEEDED_V22_TEMPLATE_IDS: ReadonlySet<string> = new Set([
  'tpl_qmv_safe_bottom',
  'tpl_qmv_core_vpa',
  'tpl_qmv_ichimoku_v7',
  'tpl_pa_medio_nukida',
])

function reconcileQuotesMapWithVnSessionClock(
  quotesMap: Record<string, WatchlistQuoteSnapshot>,
  clearBeforeTsMs?: number,
): Record<string, WatchlistQuoteSnapshot> {
  const nowMs = Date.now()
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

const DEFAULT_PANES: ChartPaneConfig[] = [
  {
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
      { id: 'ind_vol_0', name: 'VOL', paneId: 'pane_vol_0', isMain: false, calcParams: [5, 20], visible: true },
      {
        id: 'ind_ma_qmv_0',
        name: 'MA',
        paneId: 'candle_pane',
        isMain: true,
        calcParams: [20, 50, 200],
        visible: true,
      },
    ],
  },
  {
    slotId: 'pane-1',
    ticker: 'HOSE:FPT',
    interval: '4h',
    chartStyle: 'candle_solid',
    priceScale: 'normal',
    showVnBands: true,
    vnBandsMode: 'auto',
    showPositionPlanLines: true,
    maximizedPaneId: null,
    showCountdown: true,
    indicators: [
      { id: 'ind_vol_1', name: 'VOL', paneId: 'pane_vol_1', isMain: false, calcParams: [5, 20], visible: true },
      {
        id: 'ind_ma_qmv_1',
        name: 'MA',
        paneId: 'candle_pane',
        isMain: true,
        calcParams: [20, 50],
        visible: true,
      },
    ],
  },
  {
    slotId: 'pane-2',
    ticker: 'HOSE:FPT',
    interval: '1h',
    chartStyle: 'candle_solid',
    priceScale: 'normal',
    showVnBands: true,
    vnBandsMode: 'auto',
    showPositionPlanLines: true,
    maximizedPaneId: null,
    showCountdown: true,
    indicators: [
      { id: 'ind_vol_2', name: 'VOL', paneId: 'pane_vol_2', isMain: false, calcParams: [5, 20], visible: true },
      {
        id: 'ind_ma_qmv_2',
        name: 'MA',
        paneId: 'candle_pane',
        isMain: true,
        calcParams: [20, 50],
        visible: true,
      },
    ],
  },
  {
    slotId: 'pane-3',
    ticker: 'HOSE:FPT',
    interval: '15m',
    chartStyle: 'candle_solid',
    priceScale: 'normal',
    showVnBands: true,
    vnBandsMode: 'auto',
    showPositionPlanLines: true,
    maximizedPaneId: null,
    showCountdown: true,
    indicators: [
      { id: 'ind_vol_3', name: 'VOL', paneId: 'pane_vol_3', isMain: false, calcParams: [5, 20], visible: true },
      {
        id: 'ind_ma_qmv_3',
        name: 'MA',
        paneId: 'candle_pane',
        isMain: true,
        calcParams: [20, 50],
        visible: true,
      },
    ],
  },
]

export interface WorkspaceState {
  initialized: boolean
  theme: ThemeMode
  timezoneMode: TimezoneMode
  gridLayout: GridLayoutKind
  sync: SyncOptions
  activeSlotId: string
  panes: ChartPaneConfig[]

  // Drawing rail state
  activeDrawingTool: string | null
  magnetMode: MagnetMode
  drawingsLocked: boolean
  drawingsHidden: boolean
  showVnSessionBreaks: boolean
  drawingsVersion: number
  clearDrawingsNonce: number
  exportPngNonce: number

  // Jump-to-timestamp command & Strategy Backtest / 16-Year Autonomous Inspector chart overlays
  scrollToTimestampCmd: {
    slotId: string
    timestampMs: number
    ticker?: string
    requiredHistoryBars?: number
    nonce: number
  } | null
  backtestOverlay: BacktestChartOverlayState | null
  inspectedAutonomousCampaign: ActiveAutonomousCampaignOverlay | null
  agentBacktestSync: { preset: StrategyPresetSlug; result: StrategyBacktestResponse; nonce: number } | null

  // Panels layout
  rightPanelOpen: boolean
  rightPanelWidth: number
  rightTab: 'watchlist' | 'alerts' | 'objects' | 'copilot' | 'yumeko'
  restoreRightPanelAfterAgent: boolean
  bottomDockOpen: boolean
  bottomDockMaximized: boolean
  bottomDockFullTableMode: boolean
  bottomDockHeight: number
  bottomDockTab: BottomDockTab
  userPickedDockTab: boolean

  // Yumeko v3.0 Read-Only Top-Down Bridge & KT01 Evidence (Wave 2)
  yumekoStatus: YumekoBridgeStatus | null
  yumekoAsOf: string | null
  yumekoContext: TopDownSymbolContextDto | null
  yumekoQmvSeries: QmvRealChartSeriesDto | null
  yumekoSeriesVersion: number
  yumekoLoading: boolean
  exportingKt01: boolean
  exportedVerdicts: ExportedVerdictListItem[]
  lastExportedReceipt: ExportedVerdictReceipt | null

  // Wave 4: Compare (+), Fundamentals (DN01/TV) & Saved Screener Presets
  compareTickersBySlot: Record<string, string[]>
  compareVersion: number
  fundamentalsByTicker: Record<string, SymbolFundamentalsResponse>
  fundamentalsVersion: number
  savedScreens: SavedScreenRecord[]

  // Wave 5: Workspace UX Pro (Maximize Pane, Command Palette, Symbol Flags, Indicator Undo/Redo)
  maximizedSlotId: string | null
  commandPaletteOpen: boolean
  symbolFlags: Record<string, string>
  indicatorUndoStack: Array<{ slotId: string; indicators: SavedIndicatorSpec[] }>
  indicatorRedoStack: Array<{ slotId: string; indicators: SavedIndicatorSpec[] }>

  // Modals & Sumi Agent Drawer (M6–M7)
  symbolSearchOpen: boolean
  symbolSearchInitialQuery: string
  indicatorsModalOpen: boolean
  editingIndicator: { slotId: string; indicatorId: string } | null
  tradePlannerOpen: boolean
  tradePlannerDraft: TradePlannerDraft | null
  paperBrokerDraft: PaperBrokerDraft | null
  debriefModalOpen: boolean
  sumiAgentOpen: boolean
  sumiAgentWidth: number
  sumiAgentViewMode: SumiAgentViewMode
  sumiAgentOnboardingOpen: boolean
  activeCompanionSessionKey: string
  companionSessions: CompanionChatSessionSummaryDto[]

  // Watchlists, live quotes, alerts, layouts, data status
  watchlists: WatchlistGroup[]
  activeWatchlistId: string
  quotesMap: Record<string, WatchlistQuoteSnapshot>
  quoteFlashMap: Record<string, { dir: 'up' | 'down'; nonce: number }>
  alerts: PriceAlertRecord[]
  layouts: SavedLayoutRecord[]
  indicatorTemplates: IndicatorTemplateRecord[]
  replaySessions: SavedReplaySessionRecord[]
  dataStatus: DataStatusResponse | null
  syncStatus: SyncStatusDto | null
  importingCafeF: boolean
  syncingCatalog: boolean
  syncingEod: boolean
  miniSyncingPriority: boolean
  syncingAllOneClick: boolean
  localBackupSnapshots: SumiBackupSnapshotSummaryDto[]
  chatHydrationNonce: number
  eodSyncProgress: SyncProgressPayload | null
  eodSyncCompletedNonce: number
  eodSyncIncludePitBctc: boolean
  inspectorUseYumekoQmvReal: boolean
  userActualCapitalVnd: number | null
  lastInspectorSimNavVnd: number

  // Causal Bar Replay state
  replay: ReplaySnapshotResponse | null
  preBlindDrillState: { slotId: string; ticker: string; interval: IntervalKey; showVnBands: boolean } | null
  replaySelectingCut: boolean
  replayPlaying: boolean
  replayBlindMode: boolean
  replayResetNonce: number
  replaySteppedBar: { bar: ReplaySnapshotResponse['steppedBar']; nonce: number } | null
  replayStepEvent: { ticker: string; barsByInterval: Record<string, OhlcvBar>; nonce: number } | null

  // Paper Broker state (synced with active chart & replay)
  broker: BrokerStateSnapshot | null

  // Toast notifications
  toasts: ToastNotice[]

  // Sumi v3.4.0..v4.4.0 Personal Trading Coach, 3-Workspace IA & Lab state
  uiMode: UiMode
  activeLabTool: LabToolKey
  companionWeeklyPlan: WeeklyScenarioPlanV1 | null
  companionCard: CompanionFocusCard
  companionCardExpanded: boolean
  companionLeftWidth: number | null
  companionTopCardHeight: number
  companionPreset: CompanionLayoutPreset
  companionPrePresetSnapshot: {
    leftWidth: number | null
    topCardHeight: number
    cardExpanded: boolean
  } | null
  leftRailCollapsed: boolean
  proZenMode: boolean
  proZenRestoreSnapshot: {
    leftRailCollapsed: boolean
    bottomDockOpen: boolean
    rightPanelOpen: boolean
    sumiAgentOpen: boolean
  } | null
  sumiAgentPreWideWidth: number | null
  helpGuideModalOpen: boolean
  activeGuideId: string
  realPortfolioOverview: CompanionPortfolioOverviewDto | null
  personalForensics: PersonalForensicsFullReportDto | null
  companionRoutineStatus: CompanionRoutineStatusDto | null
  companionHydrating: boolean
  inspectedRealCampaign: RealTradeCampaignDto | null
  syncingRealPortfolio: boolean
  lastPostAtcPersonalSyncDate: string | null
  lastAutonomousEodSettleDate: string | null
  lastAutoDailyBackupCheckAtMs: number
  companionChatMessages: CompanionRenderedChatItem[]
  symbolPlanNotes: Record<string, SymbolPlanNoteV1>
  symbolPlanNoteTombstones: Record<string, number>
  pendingAgentQuickPrompt: { prompt: string; nonce: number } | null

  // Actions
  bootstrap: (options?: { skipStartupTimers?: boolean }) => Promise<void>
  setTheme: (theme: ThemeMode) => void
  toggleTheme: () => void
  setTimezoneMode: (tz: TimezoneMode) => void
  setGridLayout: (layout: GridLayoutKind) => void
  setSyncOption: (key: keyof SyncOptions, value: boolean) => void
  setActiveSlotId: (slotId: string) => void

  setActiveTicker: (ticker: string, slotId?: string) => void
  setActiveInterval: (interval: IntervalKey, slotId?: string) => void
  setActiveChartStyle: (style: ChartStyleKind) => void
  setActivePriceScale: (scale: PriceScaleKind) => void
  togglePaneAdjustment: (slotId?: string) => void
  toggleActiveVnBands: () => void
  togglePaneVnBands: (paneId: string) => void
  togglePanePositionPlanLines: (paneId: string) => void
  toggleSubPaneCollapsed: (paneId: string, specId: string) => void
  toggleChartSubPaneMaximized: (paneId: string, targetKLinePaneId: string) => void
  moveSubPaneIndicator: (paneId: string, specId: string, dir: 'up' | 'down') => void
  setSubPaneCustomHeight: (paneId: string, specId: string, heightPx: number) => void
  toggleActiveCountdown: () => void

  addIndicatorToActivePane: (spec: Omit<SavedIndicatorSpec, 'id'>, slotId?: string) => void
  updateIndicatorInActivePane: (id: string, patch: Partial<SavedIndicatorSpec>, slotId?: string) => void
  removeIndicatorFromActivePane: (id: string, slotId?: string) => void
  undoIndicatorChange: () => boolean
  redoIndicatorChange: () => boolean
  openIndicatorSettings: (slotId: string, indicatorId: string) => void
  closeIndicatorSettings: () => void
  toggleMaximizeSlot: (slotId?: string) => void
  setCommandPaletteOpen: (open: boolean) => void

  setActiveDrawingTool: (tool: string | null) => void
  setMagnetMode: (mode: MagnetMode) => void
  toggleDrawingsLocked: () => void
  toggleDrawingsHidden: () => void
  toggleVnSessionBreaks: () => void
  bumpDrawingsVersion: () => void
  triggerClearDrawings: () => void
  triggerExportPng: () => void

  scrollActiveChartToTimestamp: (timestampMs: number, requiredHistoryBars?: number) => void
  setBacktestOverlay: (overlay: BacktestChartOverlayState | null) => void
  inspectAutonomousJournalEntry: (
    entry: AutonomousJournalRowDto,
    campaign: AutonomousCampaignDto,
    events: AutonomousJournalRowDto[],
    profileId?: string,
  ) => void
  stepAutonomousCampaignEvent: (delta: -1 | 1, preferredSlotId?: string) => void
  clearAutonomousCampaignOverlay: () => void
  setAgentBacktestSync: (preset: StrategyPresetSlug, result: StrategyBacktestResponse) => void
  toggleBacktestOverlayVisible: () => void
  submitQuickLimitOrder: (
    ticker: string,
    interval: IntervalKey,
    side: 'BUY' | 'SELL',
    price: number,
  ) => Promise<void>
  handoffArmedOrderToPaperBroker: (
    ord: AutonomousArmedOrderDto,
    simNavOverrideVnd?: number,
  ) => Promise<void>
  setEodSyncIncludePitBctc: (enabled: boolean) => void
  setInspectorUseYumekoQmvReal: (enabled: boolean) => void
  setUserActualCapitalVnd: (vnd: number | null) => void
  setLastInspectorSimNavVnd: (navVnd: number) => void
  submitQuickBracket: (kind: 'sl' | 'tp', rawPrice: number) => Promise<void>

  setRightPanelOpen: (open: boolean) => void
  setRightPanelWidth: (width: number) => void
  setRightTab: (tab: 'watchlist' | 'alerts' | 'objects' | 'copilot' | 'yumeko') => void
  setBottomDockOpen: (open: boolean) => void
  setBottomDockMaximized: (max: boolean) => void
  toggleBottomDockMaximized: () => void
  setBottomDockFullTableMode: (full: boolean) => void
  toggleBottomDockFullTableMode: () => void
  setBottomDockHeight: (height: number) => void
  setBottomDockTab: (tab: BottomDockTab) => void
  setSumiAgentOpen: (open: boolean) => void
  toggleSumiAgentDrawer: () => void
  setSumiAgentWidth: (width: number) => void
  setSumiAgentViewMode: (mode: SumiAgentViewMode) => void
  toggleSumiAgentFullscreen: () => void
  setSumiAgentOnboardingOpen: (open: boolean) => void
  openSumiAgentOnboarding: () => void
  setActiveCompanionSessionKey: (sessionKey: string) => void
  setCompanionSessions: (sessions: CompanionChatSessionSummaryDto[]) => void
  submitQuickAskToSumiAgent: (prompt?: string, openFullscreen?: boolean) => void
  consumePendingAgentQuickPrompt: () => { prompt: string; nonce: number } | null
  upsertSymbolPlanNote: (
    input: Omit<SymbolPlanNoteV1, 'updatedAtMs'> & { updatedAtMs?: number },
  ) => void
  deleteSymbolPlanNote: (ticker: string) => void

  // Yumeko Top-Down Bridge & Deep-Link actions (Wave 2)
  refreshYumekoStatus: () => Promise<void>
  setYumekoAsOf: (asOf: string | null) => void
  loadYumekoForActiveTicker: () => Promise<void>
  exportActiveKt01Verdict: (copyToYumekoDropzone?: boolean) => Promise<ExportedVerdictReceipt | null>
  refreshExportedVerdicts: () => Promise<void>
  applyDeepLink: (payload: DeepLinkPayload) => void

  openSymbolSearch: (initialQuery?: string) => void
  closeSymbolSearch: () => void
  setIndicatorsModalOpen: (open: boolean) => void
  openTradePlanner: (draft?: TradePlannerDraft) => void
  closeTradePlanner: () => void
  setDebriefModalOpen: (open: boolean) => void

  setActiveWatchlistId: (id: string) => void
  refreshWatchlistQuotes: (pullOnline?: boolean) => Promise<void>
  notifySymbolBarsRefreshed: (tickers: string[]) => Promise<void>
  runPriorityMiniSync: (
    onlyIfStale?: boolean,
    silent?: boolean,
  ) => Promise<PriorityMiniSyncReportDto | null>
  syncAllDataOneClick: () => Promise<void>
  refreshBackupSnapshots: () => Promise<void>
  createFullLocalBackupNow: () => Promise<SumiBackupSnapshotSummaryDto | null>
  restoreLocalBackupNow: (snapshotId: string) => Promise<boolean>
  bumpChatHydrationNonce: () => void
  applyLiveQuote: (quote: {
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
  }) => void
  addSymbolToWatchlist: (ticker: string) => Promise<void>
  removeSymbolFromWatchlist: (ticker: string) => Promise<void>
  createNewWatchlist: (name: string) => Promise<void>
  createWatchlistWithSymbols: (name: string, tickers: string[]) => Promise<void>
  renameWatchlist: (id: string, name: string) => Promise<void>
  deleteWatchlistById: (id: string) => Promise<void>
  reorderWatchlistSymbols: (watchlistId: string, tickers: string[]) => Promise<void>
  setSymbolFlag: (ticker: string, color: string | null) => Promise<void>

  // Wave 4 actions: Compare (+), Fundamentals & Saved Screener Presets
  addCompareTicker: (ticker: string, slotId?: string) => void
  removeCompareTicker: (ticker: string, slotId?: string) => void
  clearCompareTickers: (slotId?: string) => void
  loadFundamentalsForTicker: (ticker: string) => Promise<SymbolFundamentalsResponse | null>
  refreshSavedScreens: () => Promise<void>
  saveScreenerPreset: (name: string, filterJson: Record<string, unknown>, id?: string) => Promise<void>
  deleteScreenerPreset: (id: string) => Promise<void>

  createNewAlert: (
    ticker: string,
    condition: string,
    targetPrice: number,
    message: string,
    opts?: {
      alertKind?: 'price' | 'drawing' | 'indicator'
      interval?: IntervalKey | null
      paramsJson?: Record<string, unknown> | null
      soundEnabled?: boolean
      frequency?: 'once' | 'once_per_bar_close'
      cooldownBars?: number
    },
  ) => Promise<void>
  updateExistingAlert: (params: {
    id: string
    condition?: string
    targetPrice?: number
    message?: string
    frequency?: 'once' | 'once_per_bar_close'
    cooldownBars?: number
    rearm?: boolean
  }) => Promise<void>
  toggleAlert: (id: string, status: string) => Promise<void>
  removeAlert: (id: string) => Promise<void>
  checkLiveBarAlerts: (ticker: string, interval: IntervalKey) => Promise<void>
  scanAllWatchlistAlerts: (silent?: boolean) => Promise<PriceAlertRecord[]>

  saveCurrentIndicatorTemplate: (name: string, description?: string) => Promise<void>
  applyIndicatorTemplate: (tpl: IndicatorTemplateRecord) => void
  deleteIndicatorTemplate: (id: string) => Promise<void>

  saveCurrentLayout: (name: string) => Promise<void>
  applySavedLayout: (layout: SavedLayoutRecord) => void
  deleteSavedLayout: (id: string) => Promise<void>

  toggleOfflineMode: () => Promise<void>
  importCafeFDirectory: (dir: string, includeRaw?: boolean) => Promise<void>
  refreshSyncStatus: () => Promise<void>
  syncVnUniverseCatalog: () => Promise<void>
  syncUniverseEod: (
    scope?: string,
    maxSymbols?: number,
    syncPitBctc?: boolean | null,
  ) => Promise<void>

  // Replay actions
  setReplaySelectingCut: (selecting: boolean) => void
  setReplayBlindMode: (blind: boolean) => void
  startReplay: (cutTimestampMs?: number | null) => Promise<void>
  startRandomBlindDrill: (theme?: string) => Promise<void>
  startCampaignDojoBlindDrill: (
    campaign: AutonomousCampaignDto,
    signalTimestampMs?: number | null,
  ) => Promise<void>
  revealBlindDrill: () => Promise<void>
  stepReplay: (delta: number) => Promise<void>
  jumpReplay: (targetTimestampMs: number) => Promise<void>
  setReplaySpeed: (mult: number) => Promise<void>
  setReplayPlaying: (playing: boolean) => void
  stopReplay: () => Promise<void>
  saveCurrentReplaySession: (name: string) => Promise<void>
  resumeSavedReplaySession: (id: string) => Promise<void>
  deleteSavedReplaySession: (id: string) => Promise<void>
  applyRemoteReplaySync: (payload: {
    action: 'start' | 'step' | 'jump' | 'stop'
    snapshot?: ReplaySnapshotResponse | null
  }) => void

  // Broker actions
  refreshBroker: () => Promise<void>
  setBrokerSnapshot: (snap: BrokerStateSnapshot) => void

  // Toast helpers
  pushToast: (kind: ToastNotice['kind'], message: string) => void
  dismissToast: (id: string) => void

  // Sumi v3.4.0..v4.4.0 Personal Coach, 3-Workspace IA & Lab actions
  setUiMode: (mode: UiMode) => void
  setActiveLabTool: (tool: LabToolKey) => void
  openLabTool: (tool: LabToolKey) => void
  setCompanionCard: (card: CompanionFocusCardInput) => void
  setCompanionCardExpanded: (expanded: boolean) => void
  setCompanionLeftWidth: (width: number | null) => void
  resetCompanionLeftWidth: () => void
  setCompanionTopCardHeight: (height: number) => void
  resetCompanionTopCardHeight: () => void
  setCompanionPreset: (preset: CompanionLayoutPreset) => void
  toggleCompanionFocusAi: () => void
  toggleZenChartMode: () => void
  setLeftRailCollapsed: (collapsed: boolean) => void
  toggleSumiAgentWideReader: () => void
  clampGeometryToViewport: (viewportW: number, viewportH: number) => void
  setHelpGuideModalOpen: (open: boolean, guideId?: string) => void
  setCompanionChatMessages: (
    updater:
      | CompanionRenderedChatItem[]
      | ((prev: CompanionRenderedChatItem[]) => CompanionRenderedChatItem[]),
  ) => void
  refreshCompanionData: (dispatchDueNotifications?: boolean) => Promise<boolean>
  dismissDueCompanionReminder: (reminderId: string) => Promise<void>
  syncRealPortfolioNow: (forceFull?: boolean) => Promise<void>
  maybeRunPostAtcPersonalFillSync: () => Promise<boolean>
  maybeRunAutonomousPostAtcSettle: (reason: 'startup' | 'interval_60s') => Promise<boolean>
  completeDojoPracticeSession: () => Promise<void>
  inspectRealCampaignOnChart: (campaign: RealTradeCampaignDto | null) => void
  startRealCampaignDojoReplay: (canonicalTicker: string, entryDate: string) => Promise<void>
}

function applyThemeToDocument(theme: ThemeMode): void {
  if (typeof document === 'undefined') return
  document.documentElement.dataset.theme = theme
  const meta = document.querySelector('meta[name="color-scheme"]')
  if (meta) {
    meta.setAttribute('content', theme)
  }
  try {
    localStorage.setItem('sumi-theme', theme)
  } catch {
    // ignore
  }
}

let persistTimer: number | null = null
const lastFlashTsByTicker = new Map<string, number>()
const announcedDueReminderKeys = new Set<string>()
const dismissedDueReminderIds = new Set<string>()

export function parseIctMinutesSinceMidnight(nowIctIso: string | null | undefined): number | null {
  if (!nowIctIso) return null
  const m = /(\d{2}):(\d{2})/.exec(nowIctIso)
  if (!m) return null
  const hh = Number(m[1])
  const mm = Number(m[2])
  if (!Number.isFinite(hh) || !Number.isFinite(mm)) return null
  return hh * 60 + mm
}

function buildWorkspaceSettingsPayload(state: WorkspaceState): Record<string, unknown> {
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
  }
}

function cancelPendingPersistSettings(): void {
  if (persistTimer !== null) {
    if (typeof window !== 'undefined' && typeof window.clearTimeout === 'function') {
      window.clearTimeout(persistTimer)
    } else {
      clearTimeout(persistTimer)
    }
    persistTimer = null
  }
}

async function flushPendingPersistSettings(state: WorkspaceState): Promise<void> {
  if (persistTimer === null) return
  cancelPendingPersistSettings()
  if (typeof window !== 'undefined' && window.location?.search?.includes('detached=1')) return
  await api.saveWorkspaceSettings(buildWorkspaceSettingsPayload(state)).catch(() => {})
}

function schedulePersistSettings(state: WorkspaceState): void {
  if (typeof window === 'undefined' || typeof window.setTimeout !== 'function') return
  // Detached auxiliary monitor windows don't overwrite the main workstation layout
  if (window.location?.search?.includes('detached=1')) return
  cancelPendingPersistSettings()
  persistTimer = window.setTimeout(() => {
    persistTimer = null
    void api.saveWorkspaceSettings(buildWorkspaceSettingsPayload(state))
  }, 350)
}

let inFlightBrokerKey: string | null = null
let inFlightBrokerPromise: Promise<void> | null = null
let yumekoRequestSeq = 0
let brokerRequestSeq = 0
let pendingBarsRefreshedTimer: ReturnType<typeof setTimeout> | null = null
let startupMiniSyncTimer: number | null = null
let startupScreenerPrewarmTimer: number | null = null
let autonomousPostAtcSettleInFlight = false
const pendingBarsRefreshedTickers = new Set<string>()
const pendingBarsRefreshedResolvers: Array<() => void> = []
const isCompactViewport = () => typeof window !== 'undefined' && window.innerWidth < 1800

const initialDeviceGeom = readDeviceLayoutGeometry()

export const useWorkspaceStore = create<WorkspaceState>((set, get) => ({
  initialized: false,
  theme: 'dark',
  timezoneMode: 'auto',
  gridLayout: '1',
  sync: DEFAULT_SYNC,
  activeSlotId: 'pane-0',
  panes: DEFAULT_PANES,

  activeDrawingTool: null,
  magnetMode: 'weak_magnet',
  drawingsLocked: false,
  drawingsHidden: false,
  showVnSessionBreaks: true,
  drawingsVersion: 0,
  clearDrawingsNonce: 0,
  exportPngNonce: 0,

  scrollToTimestampCmd: null,
  backtestOverlay: null,
  inspectedAutonomousCampaign: null,
  agentBacktestSync: null,

  rightPanelOpen: true,
  rightPanelWidth: 288,
  rightTab: 'watchlist',
  restoreRightPanelAfterAgent: false,
  bottomDockOpen: true,
  bottomDockMaximized: false,
  bottomDockFullTableMode: false,
  bottomDockHeight: 276,
  bottomDockTab: 'real_portfolio',
  userPickedDockTab: false,

  yumekoStatus: null,
  yumekoAsOf: null,
  yumekoContext: null,
  yumekoQmvSeries: null,
  yumekoSeriesVersion: 0,
  yumekoLoading: false,
  exportingKt01: false,
  exportedVerdicts: [],
  lastExportedReceipt: null,

  compareTickersBySlot: {},
  compareVersion: 0,
  fundamentalsByTicker: {},
  fundamentalsVersion: 0,
  savedScreens: [],

  maximizedSlotId: null,
  commandPaletteOpen: false,
  symbolFlags: {},
  indicatorUndoStack: [],
  indicatorRedoStack: [],

  symbolSearchOpen: false,
  symbolSearchInitialQuery: '',
  indicatorsModalOpen: false,
  editingIndicator: null,
  tradePlannerOpen: false,
  tradePlannerDraft: null,
  paperBrokerDraft: null,
  debriefModalOpen: false,
  sumiAgentOpen: false,
  sumiAgentWidth: initialDeviceGeom.sumiAgentWidth,
  sumiAgentViewMode: 'drawer',
  sumiAgentOnboardingOpen: false,
  activeCompanionSessionKey: 'copilot:daily_companion',
  companionSessions: [],

  watchlists: [],
  activeWatchlistId: 'wl_qmv30',
  quotesMap: {},
  quoteFlashMap: {},
  alerts: [],
  layouts: [],
  indicatorTemplates: [],
  replaySessions: [],
  dataStatus: null,
  syncStatus: null,
  importingCafeF: false,
  syncingCatalog: false,
  syncingEod: false,
  miniSyncingPriority: false,
  syncingAllOneClick: false,
  localBackupSnapshots: [],
  chatHydrationNonce: 0,
  eodSyncProgress: null,
  eodSyncCompletedNonce: 0,
  eodSyncIncludePitBctc: false,
  inspectorUseYumekoQmvReal: true,
  userActualCapitalVnd: null,
  lastInspectorSimNavVnd: 8_245_778_217,

  replay: null,
  preBlindDrillState: null,
  replaySelectingCut: false,
  replayPlaying: false,
  replayBlindMode: true,
  replayResetNonce: 0,
  replaySteppedBar: null,
  replayStepEvent: null,

  broker: null,
  toasts: [],

  uiMode: readCachedUiMode(),
  activeLabTool: 'dojo_t2',
  companionWeeklyPlan: null,
  companionCard: 'plan',
  companionCardExpanded: true,
  companionLeftWidth: initialDeviceGeom.companionLeftWidth,
  companionTopCardHeight: initialDeviceGeom.companionTopCardHeight,
  companionPreset: 'balanced',
  companionPrePresetSnapshot: null,
  leftRailCollapsed: initialDeviceGeom.leftRailCollapsed,
  proZenMode: false,
  proZenRestoreSnapshot: null,
  sumiAgentPreWideWidth: null,
  helpGuideModalOpen: false,
  activeGuideId: 'guide_01',
  realPortfolioOverview: null,
  personalForensics: null,
  companionRoutineStatus: null,
  companionHydrating: false,
  inspectedRealCampaign: null,
  syncingRealPortfolio: false,
  lastPostAtcPersonalSyncDate: null,
  lastAutonomousEodSettleDate: null,
  lastAutoDailyBackupCheckAtMs: 0,
  companionChatMessages: [],
  symbolPlanNotes: {},
  symbolPlanNoteTombstones: {},
  pendingAgentQuickPrompt: null,

  bootstrap: async (options) => {
    try {
      const [boot, status, activeReplay, syncStatus] = await Promise.all([
        api.loadWorkspaceBootstrap(),
        api.getDataStatus(),
        api.replayGetState().catch(() => null),
        api.syncGetStatus().catch(() => null),
      ])
      const saved = boot.settings ?? {}
      const theme: ThemeMode = saved.theme === 'light' ? 'light' : 'dark'
      applyThemeToDocument(theme)
      const timezoneMode: TimezoneMode =
        saved.timezoneMode === 'Asia/Ho_Chi_Minh' || saved.timezoneMode === 'Etc/UTC'
          ? saved.timezoneMode
          : 'auto'

      const savedVersion = typeof saved.settingsVersion === 'number' ? saved.settingsVersion : 1
      let panes: ChartPaneConfig[] =
        Array.isArray(saved.panes) && saved.panes.length === 4
          ? (saved.panes as ChartPaneConfig[])
          : DEFAULT_PANES

      // Hydrate per-pane indicators from dedicated `pane_indicators` table if saved (`BUG-038`)
      const hydratedInds = await Promise.all(
        panes.map((p) => api.getPaneIndicators(p.slotId).catch(() => [])),
      )
      panes = panes.map((p, idx) =>
        hydratedInds[idx] && hydratedInds[idx].length > 0 ? { ...p, indicators: hydratedInds[idx] } : p,
      )
      // Never hydrate an ephemeral Blind Dojo alias (`MÃ ẨN #...`) when no active Replay runtime owns it
      if (!activeReplay?.active) {
        const cleanFallback = panes.find((p) => !p.ticker.startsWith('MÃ ẨN'))?.ticker ?? 'HOSE:FPT'
        panes = panes.map((p) =>
          p.ticker.startsWith('MÃ ẨN')
            ? {
                ...p,
                ticker: cleanFallback,
                showVnBands: resolveEffectiveShowVnBands(
                  p.interval,
                  cleanFallback,
                  p.vnBandsMode,
                  p.showVnBands,
                ),
              }
            : p,
        )
      }

      // Normalize hydrated panes to timeframe-aware `vnBandsMode` (`OFF` on `1D/1W/1M`, `ON` on intraday `1m..4h` by default)
      panes = panes.map((p) => {
        const mode = p.vnBandsMode ?? (p.showVnBands === false ? 'off' : 'auto')
        return {
          ...p,
          vnBandsMode: mode,
          showPositionPlanLines: p.showPositionPlanLines ?? true,
          maximizedPaneId: p.maximizedPaneId ?? null,
          showVnBands: resolveEffectiveShowVnBands(p.interval, p.ticker, mode, p.showVnBands),
        }
      })

      // Migrate v2.0.0 workspace settings to v2.1.0 Multi-Timeframe TradingView defaults:
      // sync.symbol = true, sync.interval = false, and multi-timeframe intervals (1D / 4h / 1h / 15m).
      let sync: SyncOptions =
        savedVersion >= SETTINGS_SCHEMA_VERSION && saved.sync
          ? { ...DEFAULT_SYNC, ...(saved.sync as Partial<SyncOptions>) }
          : DEFAULT_SYNC

      if (savedVersion < SETTINGS_SCHEMA_VERSION) {
        const primaryTicker = panes[0]?.ticker ?? 'HOSE:FPT'
        const mtfIntervals: IntervalKey[] = ['1D', '4h', '1h', '15m']
        panes = panes.map((p, idx) => {
          const nextIv = mtfIntervals[idx] ?? p.interval
          return {
            ...p,
            ticker: primaryTicker,
            interval: nextIv,
            vnBandsMode: 'auto',
            showVnBands: resolveEffectiveShowVnBands(nextIv, primaryTicker, 'auto', true),
          }
        })
        sync = DEFAULT_SYNC
      }

      // Support detached auxiliary OS window (`?detached=1&ticker=...&interval=...`, `BUG-043`)
      let gridLayout: GridLayoutKind = (saved.gridLayout as GridLayoutKind) ?? '1'
      let rightPanelOpen = typeof saved.rightPanelOpen === 'boolean' ? saved.rightPanelOpen : true
      let bottomDockOpen = typeof saved.bottomDockOpen === 'boolean' ? saved.bottomDockOpen : true
      if (typeof window !== 'undefined' && window.location.search.includes('detached=1')) {
        const params = new URLSearchParams(window.location.search)
        const dTicker = params.get('ticker')
        const dInterval = params.get('interval') as IntervalKey | null
        gridLayout = '1'
        rightPanelOpen = false
        bottomDockOpen = false
        if (dTicker || dInterval) {
          const t = dTicker || panes[0].ticker
          panes = panes.map((p, idx) => {
            if (idx !== 0) return p
            const nextIv = dInterval || p.interval
            return {
              ...p,
              ticker: t,
              interval: nextIv,
              showVnBands: resolveEffectiveShowVnBands(nextIv, t, p.vnBandsMode, p.showVnBands),
            }
          })
        }
      }

      const watchlists = boot.watchlists
      const activeWatchlistId =
        typeof saved.activeWatchlistId === 'string' && watchlists.some((w) => w.id === saved.activeWatchlistId)
          ? saved.activeWatchlistId
          : (watchlists[0]?.id ?? 'wl_vn30')

      set({
        initialized: true,
        theme,
        timezoneMode,
        gridLayout,
        sync,
        activeSlotId: typeof saved.activeSlotId === 'string' ? saved.activeSlotId : 'pane-0',
        panes,
        rightPanelOpen,
        rightPanelWidth: typeof saved.rightPanelWidth === 'number' ? saved.rightPanelWidth : 288,
        bottomDockOpen,
        bottomDockHeight: typeof saved.bottomDockHeight === 'number' ? saved.bottomDockHeight : 276,
        bottomDockTab: (() => {
          const rawTab = saved.bottomDockTab as BottomDockTab | undefined
          if (rawTab === 'real_portfolio' || rawTab === 'screener' || rawTab === 'breadth') {
            return rawTab
          }
          if (rawTab === 'paper' && activeReplay?.active) {
            return 'paper'
          }
          return 'real_portfolio'
        })(),
        watchlists,
        activeWatchlistId,
        alerts: boot.alerts,
        layouts: boot.layouts,
        indicatorTemplates: (boot.indicatorTemplates ?? []).filter(
          (tpl) => !LEGACY_SEEDED_V22_TEMPLATE_IDS.has(tpl.id),
        ),
        replaySessions: boot.replaySessions ?? [],
        symbolFlags: Object.fromEntries(
          (boot.symbolFlags ?? []).map((f) => [f.ticker.trim().toUpperCase(), f.color]),
        ),
        showVnSessionBreaks:
          typeof saved.showVnSessionBreaks === 'boolean' ? saved.showVnSessionBreaks : true,
        userActualCapitalVnd:
          typeof saved.userActualCapitalVnd === 'number' &&
          Number.isFinite(saved.userActualCapitalVnd) &&
          saved.userActualCapitalVnd > 0
            ? Math.round(saved.userActualCapitalVnd)
            : null,
        eodSyncIncludePitBctc:
          typeof saved.eodSyncIncludePitBctc === 'boolean' ? saved.eodSyncIncludePitBctc : false,
        inspectorUseYumekoQmvReal:
          typeof saved.inspectorUseYumekoQmvReal === 'boolean'
            ? saved.inspectorUseYumekoQmvReal
            : true,
        uiMode: (() => {
          const nextMode: UiMode =
            saved.uiMode === 'pro' || saved.uiMode === 'lab' ? saved.uiMode : 'companion'
          writeCachedUiMode(nextMode)
          return nextMode
        })(),
        activeLabTool: (() => {
          const rawLab = saved.activeLabTool as LabToolKey | undefined
          return rawLab === 'dojo_t2' ||
            rawLab === 'arena' ||
            rawLab === 'wfo' ||
            rawLab === 'autonomous_16y' ||
            rawLab === 'scorecard' ||
            rawLab === 'ai_skill_lab'
            ? rawLab
            : 'dojo_t2'
        })(),
        companionCard: normalizeCompanionFocusCard(saved.companionCard),
        symbolPlanNotes: sanitizeSymbolPlanNotesMap(saved.symbolPlanNotes),
        symbolPlanNoteTombstones: sanitizeSymbolPlanNoteTombstonesMap(
          saved.symbolPlanNoteTombstones,
        ),
        dataStatus: status,
        syncStatus,
        replay: activeReplay?.active ? activeReplay : null,
      })

      if (savedVersion < SETTINGS_SCHEMA_VERSION) {
        schedulePersistSettings(get())
      }

      await Promise.all([
        get().refreshWatchlistQuotes(false),
        get().refreshBroker(),
        get().refreshYumekoStatus(),
        get().loadYumekoForActiveTicker(),
        get().refreshExportedVerdicts(),
        get().refreshCompanionData(false),
        get().refreshBackupSnapshots(),
        api
          .getAlertDeliveryConfig()
          .then((cfg) => setOsNotificationEnabled(Boolean(cfg.osNotificationEnabled)))
          .catch(() => {}),
      ])

      if (typeof window !== 'undefined' && !options?.skipStartupTimers) {
        if (startupMiniSyncTimer !== null) {
          window.clearTimeout(startupMiniSyncTimer)
        }
        if (startupScreenerPrewarmTimer !== null) {
          window.clearTimeout(startupScreenerPrewarmTimer)
        }
        startupMiniSyncTimer = window.setTimeout(() => {
          startupMiniSyncTimer = null
          const cur = get()
          const blindActive = Boolean(
            cur.replay?.active && cur.replay.blindDrill?.enabled && !cur.replay.blindDrill.revealed,
          )
          if (!cur.dataStatus?.offlineMode && !cur.replay?.active && !blindActive) {
            void cur.runPriorityMiniSync(true, true)
          }
        }, 800)
        startupScreenerPrewarmTimer = window.setTimeout(() => {
          startupScreenerPrewarmTimer = null
          const cur = get()
          const blindActive = Boolean(
            cur.replay?.active && cur.replay.blindDrill?.enabled && !cur.replay.blindDrill.revealed,
          )
          if (!cur.replay?.active && !blindActive) {
            void api
              .runStockScreener({
                exchangeFilter: 'ALL_VN',
                autoRefreshStale: false,
                respectReplayCursor: true,
                maxSymbols: 1500,
              })
              .catch(() => {})
          }
        }, 1800)
      }
    } catch (err) {
      set({ initialized: true })
      get().pushToast('error', `Khởi tạo workspace lỗi: ${String(err)}`)
    }
  },

  setTheme: (theme) => {
    applyThemeToDocument(theme)
    set({ theme })
    schedulePersistSettings(get())
  },

  toggleTheme: () => {
    const next: ThemeMode = get().theme === 'dark' ? 'light' : 'dark'
    get().setTheme(next)
  },

  setTimezoneMode: (timezoneMode) => {
    set({ timezoneMode })
    schedulePersistSettings(get())
  },

  setGridLayout: (gridLayout) => {
    const visibleCount =
      gridLayout === '1' ? 1 : gridLayout === '2v' || gridLayout === '2h' ? 2 : gridLayout === '3' ? 3 : 4
    const curActive = get().activeSlotId
    const visibleIds = get().panes.slice(0, visibleCount).map((p) => p.slotId)
    const nextActive = visibleIds.includes(curActive) ? curActive : (visibleIds[0] ?? 'pane-0')
    const isTwoRowGrid = gridLayout === '2h' || gridLayout === '3' || gridLayout === '4'
    const compactScreen = typeof window !== 'undefined' ? window.innerHeight < 920 : false
    set((s) => ({
      gridLayout,
      activeSlotId: nextActive,
      bottomDockMaximized: false,
      bottomDockFullTableMode: false,
      bottomDockOpen: isTwoRowGrid && compactScreen ? false : s.bottomDockOpen,
    }))
    schedulePersistSettings(get())
  },

  setSyncOption: (key, value) => {
    set((s) => ({ sync: { ...s.sync, [key]: value } }))
    schedulePersistSettings(get())
  },

  setActiveSlotId: (activeSlotId) => {
    const prev = get().activeSlotId
    if (prev === activeSlotId) return
    set({ activeSlotId })
    schedulePersistSettings(get())
    const nextPane = get().panes.find((p) => p.slotId === activeSlotId)
    const activeRep = get().replay
    // During Multi-Timeframe Replay on the same ticker, clicking Pane 2 (e.g. `4h` while replaying `1h`)
    // MUST NOT clobber or desync the isolated Replay Broker (`BUG-040`)!
    if (activeRep?.active && nextPane && nextPane.ticker.toUpperCase() === activeRep.ticker.toUpperCase()) {
      return
    }
    void get().refreshBroker()
    void get().loadYumekoForActiveTicker()
  },

  setActiveTicker: (ticker, slotId) => {
    const targetSlot = slotId ?? get().activeSlotId
    const syncSymbol = get().sync.symbol
    const activeRep = get().replay
    if (activeRep?.active && activeRep.ticker.toUpperCase() !== ticker.toUpperCase()) {
      void get().stopReplay()
    }
    set((s) => ({
      replaySelectingCut: false,
      inspectedRealCampaign: null,
      panes: s.panes.map((p) =>
        syncSymbol || p.slotId === targetSlot
          ? {
              ...p,
              ticker,
              showVnBands: resolveEffectiveShowVnBands(
                p.interval,
                ticker,
                p.vnBandsMode,
                p.showVnBands,
              ),
            }
          : p,
      ),
    }))
    schedulePersistSettings(get())
    if (syncSymbol) {
      void api.broadcastSyncEvent('sumi:sync_symbol', { ticker })
    }
    void get().refreshBroker()
    void get().loadYumekoForActiveTicker()
  },

  setActiveInterval: (interval, slotId) => {
    const targetSlot = slotId ?? get().activeSlotId
    const syncIv = get().sync.interval
    const activeRep = get().replay
    const targetPane = get().panes.find((p) => p.slotId === targetSlot)
    // Multi-Timeframe Bar Replay (`BUG-040`): changing timeframe on a pane sharing `replay.ticker`
    // MUST keep Bar Replay active and causally aggregate via `get_bars` instead of stopping Replay!
    const keepReplayAlive = Boolean(
      activeRep?.active &&
        targetPane &&
        targetPane.ticker.toUpperCase() === activeRep.ticker.toUpperCase(),
    )
    set((s) => ({
      replaySelectingCut: false,
      panes: s.panes.map((p) =>
        syncIv || p.slotId === targetSlot
          ? {
              ...p,
              interval,
              showVnBands: resolveEffectiveShowVnBands(
                interval,
                p.ticker,
                p.vnBandsMode,
                p.showVnBands,
              ),
            }
          : p,
      ),
    }))
    schedulePersistSettings(get())
    if (!keepReplayAlive) {
      void get().refreshBroker()
    }
  },

  setActiveChartStyle: (chartStyle) => {
    const slot = get().activeSlotId
    set((s) => ({
      panes: s.panes.map((p) => (p.slotId === slot ? { ...p, chartStyle } : p)),
    }))
    schedulePersistSettings(get())
  },

  setActivePriceScale: (priceScale) => {
    const slot = get().activeSlotId
    set((s) => ({
      panes: s.panes.map((p) => (p.slotId === slot ? { ...p, priceScale } : p)),
    }))
    schedulePersistSettings(get())
  },

  togglePaneAdjustment: (slotId) => {
    const slot = slotId ?? get().activeSlotId
    set((s) => ({
      panes: s.panes.map((p) =>
        p.slotId === slot
          ? { ...p, adjustment: (p.adjustment ?? 'splits') === 'splits' ? 'unadjusted' : 'splits' }
          : p,
      ),
    }))
    schedulePersistSettings(get())
  },

  toggleActiveVnBands: () => {
    const slot = get().uiMode !== 'pro' ? (get().panes[0]?.slotId ?? 'pane-0') : get().activeSlotId
    get().togglePaneVnBands(slot)
  },

  togglePaneVnBands: (paneId) => {
    set((s) => ({
      panes: s.panes.map((p) => {
        if (p.slotId !== paneId) return p
        const curOn = resolveEffectiveShowVnBands(
          p.interval,
          p.ticker,
          p.vnBandsMode,
          p.showVnBands,
        )
        const nextOn = !curOn
        return {
          ...p,
          vnBandsMode: nextOn ? 'on' : 'off',
          showVnBands: nextOn,
        }
      }),
    }))
    schedulePersistSettings(get())
  },

  togglePanePositionPlanLines: (paneId) => {
    set((s) => ({
      panes: s.panes.map((p) =>
        p.slotId === paneId
          ? { ...p, showPositionPlanLines: !(p.showPositionPlanLines ?? true) }
          : p,
      ),
    }))
    schedulePersistSettings(get())
  },

  toggleSubPaneCollapsed: (paneId, specId) => {
    set((s) => ({
      panes: s.panes.map((p) => {
        if (p.slotId !== paneId) return p
        let nextMaximized = p.maximizedPaneId ?? null
        const nextIndicators = p.indicators.map((ind) => {
          if (ind.id !== specId || ind.isMain) return ind
          const currentlyCollapsed = Boolean(ind.collapsed) || ind.visible === false
          if (currentlyCollapsed) {
            if (nextMaximized === 'candle_pane') {
              nextMaximized = null
            }
            return { ...ind, collapsed: false, visible: true }
          }
          if (nextMaximized === `pane_${ind.id}`) {
            nextMaximized = null
          }
          return { ...ind, collapsed: true }
        })
        return {
          ...p,
          maximizedPaneId: nextMaximized,
          indicators: nextIndicators,
        }
      }),
    }))
    const pane = get().panes.find((p) => p.slotId === paneId)
    if (pane) {
      void api.savePaneIndicators(paneId, pane.indicators)
    }
    schedulePersistSettings(get())
  },

  toggleChartSubPaneMaximized: (paneId, targetKLinePaneId) => {
    set((s) => ({
      panes: s.panes.map((p) => {
        if (p.slotId !== paneId) return p
        const nextMax = p.maximizedPaneId === targetKLinePaneId ? null : targetKLinePaneId
        const nextIndicators =
          nextMax && nextMax !== 'candle_pane'
            ? p.indicators.map((ind) =>
                `pane_${ind.id}` === nextMax
                  ? { ...ind, collapsed: false, visible: true }
                  : ind,
              )
            : p.indicators
        return {
          ...p,
          maximizedPaneId: nextMax,
          indicators: nextIndicators,
        }
      }),
    }))
    const pane = get().panes.find((p) => p.slotId === paneId)
    if (pane) {
      void api.savePaneIndicators(paneId, pane.indicators)
    }
    schedulePersistSettings(get())
  },

  moveSubPaneIndicator: (paneId, specId, dir) => {
    set((s) => ({
      panes: s.panes.map((p) => {
        if (p.slotId !== paneId) return p
        const subIndices: number[] = []
        p.indicators.forEach((ind, idx) => {
          if (!ind.isMain && ind.paneId !== 'candle_pane') {
            subIndices.push(idx)
          }
        })
        const subPos = subIndices.findIndex((i) => p.indicators[i]?.id === specId)
        if (subPos < 0) return p
        const swapPos = dir === 'up' ? subPos - 1 : subPos + 1
        if (swapPos < 0 || swapPos >= subIndices.length) return p
        const idxA = subIndices[subPos]!
        const idxB = subIndices[swapPos]!
        const nextIndicators = [...p.indicators]
        const tmp = nextIndicators[idxA]!
        nextIndicators[idxA] = nextIndicators[idxB]!
        nextIndicators[idxB] = tmp
        return {
          ...p,
          indicators: nextIndicators,
        }
      }),
    }))
    const pane = get().panes.find((p) => p.slotId === paneId)
    if (pane) {
      void api.savePaneIndicators(paneId, pane.indicators)
    }
    schedulePersistSettings(get())
  },

  setSubPaneCustomHeight: (paneId, specId, heightPx) => {
    const clamped = Math.max(36, Math.min(480, Math.round(heightPx)))
    if (!Number.isFinite(clamped)) return
    let changed = false
    set((s) => ({
      panes: s.panes.map((p) => {
        if (p.slotId !== paneId) return p
        const nextIndicators = p.indicators.map((ind) => {
          if (ind.id !== specId || ind.isMain) return ind
          if (ind.paneHeightPx === clamped) return ind
          changed = true
          return { ...ind, paneHeightPx: clamped }
        })
        return changed ? { ...p, indicators: nextIndicators } : p
      }),
    }))
    if (changed) {
      const pane = get().panes.find((p) => p.slotId === paneId)
      if (pane) {
        void api.savePaneIndicators(paneId, pane.indicators)
      }
      schedulePersistSettings(get())
    }
  },

  toggleActiveCountdown: () => {
    const slot = get().activeSlotId
    set((s) => ({
      panes: s.panes.map((p) => (p.slotId === slot ? { ...p, showCountdown: !p.showCountdown } : p)),
    }))
    schedulePersistSettings(get())
  },

  addIndicatorToActivePane: (spec, slotId) => {
    const slot = slotId ?? get().activeSlotId
    const targetPane = get().panes.find((p) => p.slotId === slot)
    const sameCount = targetPane ? targetPane.indicators.filter((i) => i.name === spec.name).length : 0
    const nextColor = INDICATOR_COLOR_PALETTE[sameCount % INDICATOR_COLOR_PALETTE.length]

    // Auto-assign distinct line colors & sensible next period when adding another MA/EMA/SMA instance!
    let calcParams = [...spec.calcParams]
    if ((spec.name === 'EMA' || spec.name === 'MA') && sameCount > 0) {
      const presetPeriods = [20, 50, 200, 10, 100]
      calcParams = [presetPeriods[sameCount % presetPeriods.length]]
    }

    const styles =
      spec.styles ??
      (spec.isMain
        ? {
            lines: (calcParams.length > 0 ? calcParams : [1]).map((_, idx) => ({
              color: INDICATOR_COLOR_PALETTE[(sameCount + idx) % INDICATOR_COLOR_PALETTE.length],
              size: 1.6,
            })),
          }
        : {
            lines: [
              { color: nextColor, size: 1.5 },
              { color: INDICATOR_COLOR_PALETTE[(sameCount + 1) % INDICATOR_COLOR_PALETTE.length], size: 1.5 },
              { color: INDICATOR_COLOR_PALETTE[(sameCount + 2) % INDICATOR_COLOR_PALETTE.length], size: 1.5 },
            ],
          })

    const newItem: SavedIndicatorSpec = {
      ...spec,
      calcParams,
      styles,
      id: `ind_${spec.name}_${Date.now()}_${Math.floor(Math.random() * 1000)}`,
    }
    const prevIndicators = targetPane ? targetPane.indicators.map((i) => ({ ...i })) : []
    set((s) => ({
      indicatorUndoStack: [...s.indicatorUndoStack.slice(-24), { slotId: slot, indicators: prevIndicators }],
      indicatorRedoStack: [],
      panes: s.panes.map((p) =>
        p.slotId === slot ? { ...p, indicators: [...p.indicators, newItem] } : p,
      ),
    }))
    const pane = get().panes.find((p) => p.slotId === slot)
    if (pane) {
      void api.savePaneIndicators(slot, pane.indicators)
    }
    schedulePersistSettings(get())
  },

  updateIndicatorInActivePane: (id, patch, slotId) => {
    const slot = slotId ?? get().activeSlotId
    const targetPane = get().panes.find((p) => p.slotId === slot)
    const prevIndicators = targetPane ? targetPane.indicators.map((i) => ({ ...i })) : []
    set((s) => ({
      indicatorUndoStack: [...s.indicatorUndoStack.slice(-24), { slotId: slot, indicators: prevIndicators }],
      indicatorRedoStack: [],
      panes: s.panes.map((p) =>
        p.slotId === slot
          ? {
              ...p,
              indicators: p.indicators.map((ind) => {
                if (ind.id !== id) return ind
                const clearCollapsed =
                  patch.visible === true && patch.collapsed === undefined ? { collapsed: false } : {}
                return { ...ind, ...clearCollapsed, ...patch }
              }),
            }
          : p,
      ),
    }))
    const pane = get().panes.find((p) => p.slotId === slot)
    if (pane) {
      void api.savePaneIndicators(slot, pane.indicators)
    }
    schedulePersistSettings(get())
  },

  removeIndicatorFromActivePane: (id, slotId) => {
    const slot = slotId ?? get().activeSlotId
    const targetPane = get().panes.find((p) => p.slotId === slot)
    const prevIndicators = targetPane ? targetPane.indicators.map((i) => ({ ...i })) : []
    set((s) => ({
      indicatorUndoStack: [...s.indicatorUndoStack.slice(-24), { slotId: slot, indicators: prevIndicators }],
      indicatorRedoStack: [],
      panes: s.panes.map((p) =>
        p.slotId === slot
          ? {
              ...p,
              maximizedPaneId:
                p.maximizedPaneId === `pane_${id}` ? null : (p.maximizedPaneId ?? null),
              indicators: p.indicators.filter((ind) => ind.id !== id),
            }
          : p,
      ),
      editingIndicator:
        s.editingIndicator?.slotId === slot && s.editingIndicator?.indicatorId === id
          ? null
          : s.editingIndicator,
    }))
    const pane = get().panes.find((p) => p.slotId === slot)
    if (pane) {
      void api.savePaneIndicators(slot, pane.indicators)
    }
    schedulePersistSettings(get())
  },

  undoIndicatorChange: () => {
    const stack = get().indicatorUndoStack
    if (stack.length === 0) return false
    const entry = stack[stack.length - 1]
    const curPane = get().panes.find((p) => p.slotId === entry.slotId)
    const curSnapshot = curPane ? curPane.indicators.map((i) => ({ ...i })) : []
    set((s) => ({
      indicatorUndoStack: s.indicatorUndoStack.slice(0, -1),
      indicatorRedoStack: [...s.indicatorRedoStack.slice(-24), { slotId: entry.slotId, indicators: curSnapshot }],
      panes: s.panes.map((p) =>
        p.slotId === entry.slotId ? { ...p, indicators: entry.indicators } : p,
      ),
    }))
    void api.savePaneIndicators(entry.slotId, entry.indicators)
    schedulePersistSettings(get())
    get().pushToast('info', 'Đã hoàn tác thay đổi chỉ báo (Undo)')
    return true
  },

  redoIndicatorChange: () => {
    const stack = get().indicatorRedoStack
    if (stack.length === 0) return false
    const entry = stack[stack.length - 1]
    const curPane = get().panes.find((p) => p.slotId === entry.slotId)
    const curSnapshot = curPane ? curPane.indicators.map((i) => ({ ...i })) : []
    set((s) => ({
      indicatorRedoStack: s.indicatorRedoStack.slice(0, -1),
      indicatorUndoStack: [...s.indicatorUndoStack.slice(-24), { slotId: entry.slotId, indicators: curSnapshot }],
      panes: s.panes.map((p) =>
        p.slotId === entry.slotId ? { ...p, indicators: entry.indicators } : p,
      ),
    }))
    void api.savePaneIndicators(entry.slotId, entry.indicators)
    schedulePersistSettings(get())
    get().pushToast('info', 'Đã làm lại thay đổi chỉ báo (Redo)')
    return true
  },

  openIndicatorSettings: (slotId, indicatorId) =>
    set({ editingIndicator: { slotId, indicatorId } }),
  closeIndicatorSettings: () => set({ editingIndicator: null }),

  toggleMaximizeSlot: (slotId) => {
    const state = get()
    if (state.gridLayout === '1') {
      if (state.maximizedSlotId !== null || state.bottomDockFullTableMode || state.bottomDockMaximized) {
        set({ maximizedSlotId: null, bottomDockMaximized: false, bottomDockFullTableMode: false })
      }
      return
    }
    const target = slotId ?? state.activeSlotId
    set((s) => ({
      maximizedSlotId: s.maximizedSlotId === target ? null : target,
      activeSlotId: target,
      bottomDockMaximized: false,
      bottomDockFullTableMode: false,
    }))
  },

  setCommandPaletteOpen: (commandPaletteOpen) => set({ commandPaletteOpen }),

  setActiveDrawingTool: (activeDrawingTool) => set({ activeDrawingTool }),
  setMagnetMode: (magnetMode) => set({ magnetMode }),
  toggleDrawingsLocked: () => set((s) => ({ drawingsLocked: !s.drawingsLocked })),
  toggleDrawingsHidden: () => set((s) => ({ drawingsHidden: !s.drawingsHidden })),
  toggleVnSessionBreaks: () => {
    set((s) => ({ showVnSessionBreaks: !s.showVnSessionBreaks }))
    schedulePersistSettings(get())
  },
  bumpDrawingsVersion: () => set((s) => ({ drawingsVersion: s.drawingsVersion + 1 })),
  triggerClearDrawings: () => set((s) => ({ clearDrawingsNonce: s.clearDrawingsNonce + 1 })),
  triggerExportPng: () => set((s) => ({ exportPngNonce: s.exportPngNonce + 1 })),

  scrollActiveChartToTimestamp: (timestampMs, requiredHistoryBars) => {
    const slotId = get().activeSlotId
    set((s) => ({
      scrollToTimestampCmd: {
        slotId,
        timestampMs,
        requiredHistoryBars,
        nonce: (s.scrollToTimestampCmd?.nonce ?? 0) + 1,
      },
    }))
  },

  setBacktestOverlay: (backtestOverlay) => set({ backtestOverlay }),

  inspectAutonomousJournalEntry: (entry, campaign, events, profileId = 'winning_unified') => {
    const state = get()
    if (state.replay?.active) {
      void state.stopReplay()
      state.pushToast('info', 'Đã tự động tắt Bar Replay để soi trọn vẹn chiến dịch lịch sử 16 năm')
    }
    const maxEventDate = campaign.exitDate ?? entry.date
    const unlockYumeko = Boolean(state.yumekoAsOf && state.yumekoAsOf < maxEventDate)
    if (unlockYumeko) {
      state.pushToast(
        'info',
        `Đã gỡ khóa mốc Yumeko As-Of (${state.yumekoAsOf}) để tải đủ nến chiến dịch ${entry.ticker}`,
      )
    }

    const visibleCount =
      state.gridLayout === '1'
        ? 1
        : state.gridLayout === '2v' || state.gridLayout === '2h'
          ? 2
          : state.gridLayout === '3'
            ? 3
            : 4
    const visiblePanes = state.panes.slice(0, visibleCount)
    const activePane = visiblePanes.find((p) => p.slotId === state.activeSlotId) ?? visiblePanes[0] ?? state.panes[0]
    const targetPane =
      activePane.interval === '1D'
        ? activePane
        : visiblePanes.find((p) => p.interval === '1D') ?? activePane
    const targetSlotId = targetPane.slotId
    const upperTicker = entry.ticker.toUpperCase()
    const syncSymbol = state.sync.symbol
    const sortedEvents = [...events].sort((a, b) => a.seq - b.seq)

    set((s) => ({
      activeSlotId: targetSlotId,
      replaySelectingCut: false,
      yumekoAsOf: unlockYumeko ? null : s.yumekoAsOf,
      panes: s.panes.map((p) => {
        if (p.slotId === targetSlotId) {
          return {
            ...p,
            ticker: upperTicker,
            interval: '1D' as IntervalKey,
            showVnBands: resolveEffectiveShowVnBands(
              '1D',
              upperTicker,
              p.vnBandsMode,
              p.showVnBands,
            ),
          }
        }
        if (syncSymbol) {
          return {
            ...p,
            ticker: upperTicker,
            showVnBands: resolveEffectiveShowVnBands(
              p.interval,
              upperTicker,
              p.vnBandsMode,
              p.showVnBands,
            ),
          }
        }
        return p
      }),
      inspectedAutonomousCampaign: {
        profileId,
        focusedSeq: entry.seq,
        campaign,
        events: sortedEvents,
      },
      scrollToTimestampCmd: {
        slotId: targetSlotId,
        timestampMs: entry.timestampMs,
        ticker: upperTicker,
        requiredHistoryBars: 7500,
        nonce: (s.scrollToTimestampCmd?.nonce ?? 0) + 1,
      },
    }))
    schedulePersistSettings(get())
    if (syncSymbol) {
      void api.broadcastSyncEvent('sumi:sync_symbol', { ticker: upperTicker })
    }
    void get().refreshBroker()
    void get().loadYumekoForActiveTicker()
  },

  stepAutonomousCampaignEvent: (delta, preferredSlotId) => {
    const state = get()
    const cur = state.inspectedAutonomousCampaign
    if (!cur || cur.events.length === 0) return
    const curIdx = cur.events.findIndex((e) => e.seq === cur.focusedSeq)
    const nextIdx = Math.max(0, Math.min(cur.events.length - 1, (curIdx >= 0 ? curIdx : 0) + delta))
    const nextEv = cur.events[nextIdx]
    if (!nextEv) return
    const campTickerUpper = cur.campaign.ticker.toUpperCase()
    const resolvedSlotId =
      preferredSlotId ??
      (state.panes.find(
        (p) =>
          p.slotId === state.activeSlotId &&
          p.ticker.toUpperCase() === campTickerUpper &&
          p.interval === '1D',
      )?.slotId ??
        state.panes.find(
          (p) => p.ticker.toUpperCase() === campTickerUpper && p.interval === '1D',
        )?.slotId ??
        state.activeSlotId)
    set((s) => ({
      activeSlotId: resolvedSlotId,
      inspectedAutonomousCampaign: s.inspectedAutonomousCampaign
        ? { ...s.inspectedAutonomousCampaign, focusedSeq: nextEv.seq }
        : null,
      scrollToTimestampCmd: {
        slotId: resolvedSlotId,
        timestampMs: nextEv.timestampMs,
        ticker: nextEv.ticker,
        requiredHistoryBars: 7500,
        nonce: (s.scrollToTimestampCmd?.nonce ?? 0) + 1,
      },
    }))
  },

  clearAutonomousCampaignOverlay: () =>
    set((s) => ({
      inspectedAutonomousCampaign: null,
      scrollToTimestampCmd:
        s.scrollToTimestampCmd?.requiredHistoryBars && s.scrollToTimestampCmd.requiredHistoryBars >= 7000
          ? null
          : s.scrollToTimestampCmd,
    })),
  setAgentBacktestSync: (preset, result) =>
    set((s) => ({
      agentBacktestSync: {
        preset,
        result,
        nonce: (s.agentBacktestSync?.nonce ?? 0) + 1,
      },
    })),
  toggleBacktestOverlayVisible: () =>
    set((s) =>
      s.backtestOverlay
        ? { backtestOverlay: { ...s.backtestOverlay, visible: !s.backtestOverlay.visible } }
        : s,
    ),

  submitQuickLimitOrder: async (ticker, interval, side, price) => {
    const upper = ticker.toUpperCase()
    const isVn30f = upper.includes('VN30F') || upper.includes('VN301!')
    const isHose = upper.startsWith('HOSE:')
    const isHnxOrUpcom = (upper.startsWith('HNX:') || upper.startsWith('UPCOM:')) && !isVn30f
    const isCrypto = upper.startsWith('BINANCE:') || upper.startsWith('OKX:') || upper.startsWith('BYBIT:')

    // Exact per-venue statutory tick & default order quantity (`BUG-008`)!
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
    try {
      const snap = await api.brokerSubmitOrder({
        ticker,
        interval,
        side,
        vnOrderType: 'LO',
        quantity: qty,
        price: snapped,
      })
      set({ broker: snap, bottomDockOpen: true, bottomDockTab: 'paper' })
      get().pushToast(
        'success',
        `Đã đặt lệnh LO ${side === 'BUY' ? 'MUA' : 'BÁN'} ${qty.toLocaleString('en-US')} ${ticker} @ ${snapped.toLocaleString('en-US')}`,
      )
    } catch (err) {
      get().pushToast('error', String(err))
    }
  },

  setEodSyncIncludePitBctc: (enabled) => {
    set({ eodSyncIncludePitBctc: Boolean(enabled) })
    schedulePersistSettings(get())
  },
  setInspectorUseYumekoQmvReal: (enabled) => {
    set({ inspectorUseYumekoQmvReal: Boolean(enabled) })
    schedulePersistSettings(get())
  },
  setUserActualCapitalVnd: (vnd) => {
    set({
      userActualCapitalVnd:
        vnd !== null && Number.isFinite(vnd) && vnd > 0 ? Math.round(vnd) : null,
    })
    schedulePersistSettings(get())
  },
  setLastInspectorSimNavVnd: (navVnd) => {
    if (Number.isFinite(navVnd) && navVnd > 0) {
      set({ lastInspectorSimNavVnd: navVnd })
    }
  },

  handoffArmedOrderToPaperBroker: async (ord, simNavOverrideVnd) => {
    get().setActiveTicker(ord.ticker)
    get().setActiveInterval('1D')
    const snappedPrice = snapPriceToVenueTick(ord.ticker, ord.rawOrderPriceVnd)
    const snappedSl = ord.rawStopLossVnd > 0 ? snapPriceToVenueTick(ord.ticker, ord.rawStopLossVnd) : null
    const snappedTp =
      ord.rawTargetPriceVnd > 0 ? snapPriceToVenueTick(ord.ticker, ord.rawTargetPriceVnd) : null
    const refSimNav =
      simNavOverrideVnd && Number.isFinite(simNavOverrideVnd) && simNavOverrideVnd > 0
        ? simNavOverrideVnd
        : get().lastInspectorSimNavVnd
    const scaled = scaleArmedOrderForUserCapital(ord, refSimNav, get().userActualCapitalVnd)
    const lotQty =
      scaled.lotShares >= VN_BOARD_LOT_SHARES ? scaled.lotShares : VN_BOARD_LOT_SHARES
    const draftSide: 'BUY' | 'SELL' = ord.side === 'SELL' ? 'SELL' : 'BUY'
    const draft: PaperBrokerDraft = {
      nonce: Date.now(),
      ticker: ord.ticker,
      side: draftSide,
      quantity: lotQty,
      price: snappedPrice,
      stopLoss: snappedSl,
      takeProfit: snappedTp,
    }
    set({ paperBrokerDraft: draft, bottomDockOpen: true, bottomDockTab: 'paper' })

    if (scaled.isCustomCapital && scaled.belowMinBoardLot && (ord.side === 'BUY' || ord.side === 'SELL')) {
      get().pushToast(
        'warning',
        `Vốn thực tế hiện tại không đủ 1 lô chẵn ${VN_BOARD_LOT_SHARES} CP ${ord.ticker} @ ${snappedPrice.toLocaleString('en-US')}đ — đã nạp lệnh nháp tối thiểu ${VN_BOARD_LOT_SHARES} CP để bạn cân nhắc.`,
      )
      return
    }

    if ((ord.side === 'BUY' || ord.side === 'SELL') && scaled.lotShares >= VN_BOARD_LOT_SHARES) {
      try {
        const userCap = get().userActualCapitalVnd
        const curBroker = await api.brokerGetState(ord.ticker, '1D')
        const isBlankBroker =
          !curBroker.openPosition &&
          curBroker.orders.length === 0 &&
          curBroker.closedTrades.length === 0
        if (isBlankBroker) {
          const requiredOrderCash = lotQty * snappedPrice * 1.002
          const targetCash =
            userCap !== null && userCap > 0
              ? userCap
              : ord.side === 'BUY' && requiredOrderCash > curBroker.metrics.cash_balance
                ? Math.round(Math.max(refSimNav, requiredOrderCash * 1.05))
                : null
          if (
            targetCash !== null &&
            Math.abs(curBroker.config.initial_cash - targetCash) > 1
          ) {
            const resetSnap = await api.brokerResetAccount(ord.ticker, '1D', targetCash)
            set({ broker: resetSnap })
          }
        }
        const snap = await api.brokerSubmitOrder({
          ticker: ord.ticker,
          interval: '1D',
          side: ord.side,
          vnOrderType: 'LO',
          quantity: lotQty,
          price: snappedPrice,
          stopLoss: ord.side === 'BUY' ? snappedSl : null,
          takeProfit: ord.side === 'BUY' ? snappedTp : null,
        })
        set({ broker: snap, bottomDockOpen: true, bottomDockTab: 'paper' })
        const capTag = scaled.isCustomCapital
          ? ` (Quy đổi vốn thực tế ${(get().userActualCapitalVnd! / 1_000_000_000).toFixed(2)} tỷ)`
          : ''
        get().pushToast(
          'success',
          `Đã đẩy Tờ Lệnh T+1 sang Paper Broker${capTag}: LO ${ord.side === 'BUY' ? 'MUA' : 'BÁN'} ${lotQty.toLocaleString('en-US')} CP ${ord.ticker} @ ${snappedPrice.toLocaleString('en-US')}đ${snappedSl ? ` (SL ${snappedSl.toLocaleString('en-US')}đ)` : ''}`,
        )
      } catch (err) {
        get().pushToast('error', String(err))
      }
    } else {
      get().pushToast(
        'info',
        `Đã nạp mức chặn SL ${snappedSl ? `${snappedSl.toLocaleString('en-US')}đ` : '—'} / TP ${snappedTp ? `${snappedTp.toLocaleString('en-US')}đ` : '—'} của ${ord.ticker} vào Sổ Lệnh Nháp T+2`,
      )
    }
  },

  submitQuickBracket: async (kind, rawPrice) => {
    const state = get()
    const broker = state.broker
    const activePane = state.panes.find((p) => p.slotId === state.activeSlotId) ?? state.panes[0]
    if (!broker?.openPosition) {
      state.pushToast('warning', 'Chưa có vị thế mở để đặt Cắt lỗ (SL) / Chốt lời (TP)')
      return
    }
    const snapped = snapPriceToVenueTick(broker.ticker, rawPrice)
    const nextSl = kind === 'sl' ? snapped : (broker.openPosition.stop_loss ?? null)
    const nextTp = kind === 'tp' ? snapped : (broker.openPosition.take_profit ?? null)
    try {
      const updated = await api.brokerUpdateBrackets(
        broker.ticker,
        (broker.interval as IntervalKey) || activePane.interval,
        nextSl,
        nextTp,
      )
      set({ broker: updated })
      state.pushToast(
        'success',
        `Đã cập nhật ${kind === 'sl' ? 'Cắt lỗ (SL)' : 'Chốt lời (TP)'} @ ${snapped.toLocaleString('en-US')}`,
      )
    } catch (err) {
      state.pushToast('error', String(err))
    }
  },

  setRightPanelOpen: (rightPanelOpen) => {
    set((s) => ({
      rightPanelOpen,
      proZenMode: rightPanelOpen ? false : s.proZenMode,
      proZenRestoreSnapshot: rightPanelOpen ? null : s.proZenRestoreSnapshot,
      sumiAgentOpen: rightPanelOpen && isCompactViewport() ? false : s.sumiAgentOpen,
      restoreRightPanelAfterAgent: false,
    }))
    schedulePersistSettings(get())
  },
  setRightPanelWidth: (width) => {
    set({ rightPanelWidth: Math.max(220, Math.min(460, Math.round(width))) })
    schedulePersistSettings(get())
  },
  setRightTab: (rightTab) =>
    set((s) => ({
      rightTab,
      rightPanelOpen: true,
      proZenMode: false,
      proZenRestoreSnapshot: null,
      sumiAgentOpen: isCompactViewport() ? false : s.sumiAgentOpen,
      sumiAgentViewMode: 'drawer',
      restoreRightPanelAfterAgent: false,
    })),

  refreshYumekoStatus: async () => {
    try {
      const yumekoStatus = await api.yumekoGetBridgeStatus()
      set({ yumekoStatus })
    } catch {
      // ignore on Clean-Slate machines
    }
  },

  setYumekoAsOf: (asOf) => {
    const clean = asOf && asOf.trim().length === 10 ? asOf.trim() : null
    set({ yumekoAsOf: clean })
    void get().loadYumekoForActiveTicker()
    void get().refreshCompanionData(false)
    if (clean) {
      get().pushToast('info', `Đã khóa mốc Point-in-Time as_of = ${clean}`)
    } else {
      get().pushToast('info', 'Đã mở khóa mốc thời gian — hiển thị dữ liệu mới nhất')
    }
  },

  loadYumekoForActiveTicker: async () => {
    const state = get()
    const activePane = state.panes.find((p) => p.slotId === state.activeSlotId) ?? state.panes[0]
    if (!activePane) return
    const ticker = activePane.ticker
    if (isSyntheticFormulaTicker(ticker)) {
      ++yumekoRequestSeq
      set({ yumekoContext: null, yumekoQmvSeries: null, yumekoLoading: false })
      return
    }
    if (ticker.startsWith('MÃ ẨN') && !state.replay?.active) return
    if (state.replay?.active && state.replay.blindDrill?.enabled && !state.replay.blindDrill.revealed) return
    const asOf = state.yumekoAsOf
    const reqSeq = ++yumekoRequestSeq
    set({ yumekoLoading: true })
    try {
      const [ctx, series] = await Promise.all([
        api.yumekoGetTopdownContext(ticker, asOf),
        api.yumekoGetQmvSeries(ticker, asOf),
      ])
      if (reqSeq !== yumekoRequestSeq) return
      setQmvRealSeriesCache(ticker, series)
      set((s) => ({
        yumekoContext: ctx,
        yumekoQmvSeries: series,
        yumekoSeriesVersion: s.yumekoSeriesVersion + 1,
        yumekoLoading: false,
      }))
    } catch {
      if (reqSeq === yumekoRequestSeq) {
        set({ yumekoLoading: false })
      }
    }
  },

  exportActiveKt01Verdict: async (copyToYumekoDropzone = true) => {
    if (get().exportingKt01) return null
    const state = get()
    const activePane = state.panes.find((p) => p.slotId === state.activeSlotId) ?? state.panes[0]
    if (!activePane) return null
    set({ exportingKt01: true })
    try {
      const receipt = await api.yumekoExportKt01Verdict(
        activePane.ticker,
        state.yumekoAsOf,
        copyToYumekoDropzone,
      )
      set({
        exportingKt01: false,
        lastExportedReceipt: receipt,
        rightPanelOpen: true,
        rightTab: 'yumeko',
      })
      void get().refreshExportedVerdicts()
      if (api.isTauriRuntime() && !get().dataStatus?.offlineMode) {
        void api
          .syncDoraemiPushNow()
          .then((res) => {
            if (res.pulledAndMergedBeforePush) {
              return get().bootstrap()
            }
          })
          .catch(() => {})
      }
      get().pushToast(
        'success',
        `Đã xuất KT01 (${receipt.verdict.verdict} · ${receipt.verdict.confidenceScore.toFixed(0)}/100) cho ${receipt.verdict.symbol} [SHA-256 ${receipt.verdict.verdictSha256.slice(0, 8)}]`,
      )
      return receipt
    } catch (err) {
      set({ exportingKt01: false })
      get().pushToast('error', `Không thể xuất KT01: ${String(err)}`)
      return null
    }
  },

  refreshExportedVerdicts: async () => {
    try {
      const exportedVerdicts = await api.yumekoListExportedVerdicts(20)
      set({ exportedVerdicts })
    } catch {
      // ignore
    }
  },

  applyDeepLink: (payload) => {
    if (!payload?.ticker) return
    if (get().sumiAgentViewMode === 'fullscreen') {
      set({ sumiAgentViewMode: 'drawer' })
    }
    const curSlot = get().activeSlotId
    const prevPane = get().panes.find((p) => p.slotId === curSlot)
    const tickerUnchanged = prevPane?.ticker.toUpperCase() === payload.ticker.trim().toUpperCase()
    // Set `yumekoAsOf` BEFORE `setActiveTicker` / `setActiveInterval` to eliminate PIT race condition (`W6-04`)
    if (payload.asOf !== undefined) {
      set({ yumekoAsOf: payload.asOf ?? null })
    }
    get().setActiveTicker(payload.ticker, curSlot)
    if (payload.interval) {
      get().setActiveInterval(payload.interval, curSlot)
    }
    if (tickerUnchanged && payload.asOf !== undefined) {
      void get().loadYumekoForActiveTicker()
    }
    if (payload.tab === 'yumeko' || payload.tab === 'kt01') {
      set({ uiMode: 'pro', rightPanelOpen: true, rightTab: 'yumeko', proZenMode: false, proZenRestoreSnapshot: null })
      writeCachedUiMode('pro')
    } else if (payload.tab === 'screener') {
      set({ uiMode: 'pro', bottomDockOpen: true, bottomDockTab: 'screener', userPickedDockTab: true, proZenMode: false, proZenRestoreSnapshot: null })
      writeCachedUiMode('pro')
    } else if (payload.tab === 'breadth') {
      set({ uiMode: 'pro', bottomDockOpen: true, bottomDockTab: 'breadth', userPickedDockTab: true, proZenMode: false, proZenRestoreSnapshot: null })
      writeCachedUiMode('pro')
    } else if (payload.tab === 'real_portfolio' || payload.tab === 'portfolio') {
      set({ uiMode: 'pro', bottomDockOpen: true, bottomDockTab: 'real_portfolio', userPickedDockTab: true, proZenMode: false, proZenRestoreSnapshot: null })
      writeCachedUiMode('pro')
    } else if (payload.tab === 'plan' || payload.tab === 'companion' || payload.tab === 'checklist') {
      set({ uiMode: 'companion', companionCard: 'plan', companionCardExpanded: true, activeSlotId: 'pane-0' })
      writeCachedUiMode('companion')
    } else if (payload.tab === 'opportunities' || payload.tab === 'watchlist') {
      set({ uiMode: 'companion', companionCard: 'opportunities', companionCardExpanded: true, activeSlotId: 'pane-0' })
      writeCachedUiMode('companion')
    } else if (payload.tab === 'backtest' || payload.tab === 'strategy' || payload.tab === 'wfo') {
      get().openLabTool('wfo')
    } else if (payload.tab === 'autonomous' || payload.tab === 'autonomous_16y') {
      get().openLabTool('autonomous_16y')
    } else if (payload.tab === 'scorecard') {
      get().openLabTool('scorecard')
    } else if (payload.tab === 'arena') {
      get().openLabTool('arena')
    } else if (payload.tab === 'skills' || payload.tab === 'ai_skill_lab') {
      get().openLabTool('ai_skill_lab')
    } else if (payload.tab === 'paper' || payload.tab === 'dojo' || payload.tab === 'dojo_t2') {
      if (get().replay?.active && payload.tab === 'paper') {
        if (get().uiMode === 'lab') {
          set({ uiMode: 'pro' })
          writeCachedUiMode('pro')
        }
        set({ bottomDockOpen: true, bottomDockTab: 'paper', userPickedDockTab: true, proZenMode: false, proZenRestoreSnapshot: null })
      } else {
        get().openLabTool('dojo_t2')
      }
    } else {
      const rescueFromLab = get().uiMode === 'lab'
      if (rescueFromLab) {
        writeCachedUiMode('pro')
      }
      set((s) => ({
        uiMode: rescueFromLab ? 'pro' : s.uiMode,
        rightPanelOpen: true,
        rightTab: 'yumeko',
        proZenMode: false,
        proZenRestoreSnapshot: null,
      }))
    }
    schedulePersistSettings(get())
    get().pushToast(
      'info',
      `Yumeko Deep-Link -> ${payload.ticker}${payload.interval ? ` (${payload.interval})` : ''}${payload.asOf ? ` · as_of=${payload.asOf}` : ''}`,
    )
  },
  setBottomDockOpen: (bottomDockOpen) => {
    set((s) => ({
      bottomDockOpen,
      bottomDockMaximized: bottomDockOpen ? s.bottomDockMaximized : false,
      bottomDockFullTableMode: bottomDockOpen ? s.bottomDockFullTableMode : false,
      proZenMode: bottomDockOpen ? false : s.proZenMode,
      proZenRestoreSnapshot: bottomDockOpen ? null : s.proZenRestoreSnapshot,
    }))
    schedulePersistSettings(get())
  },
  setBottomDockMaximized: (bottomDockMaximized) => {
    set({
      bottomDockMaximized,
      bottomDockFullTableMode: bottomDockMaximized,
      bottomDockOpen: true,
      proZenMode: false,
      proZenRestoreSnapshot: null,
    })
  },
  toggleBottomDockMaximized: () => {
    const s = get()
    const next = !(s.bottomDockOpen && (s.bottomDockMaximized || s.bottomDockFullTableMode))
    set({
      bottomDockMaximized: next,
      bottomDockFullTableMode: next,
      bottomDockOpen: true,
      proZenMode: false,
      proZenRestoreSnapshot: null,
    })
  },
  setBottomDockFullTableMode: (bottomDockFullTableMode) => {
    set({
      bottomDockFullTableMode,
      bottomDockMaximized: bottomDockFullTableMode,
      bottomDockOpen: true,
      proZenMode: false,
      proZenRestoreSnapshot: null,
    })
  },
  toggleBottomDockFullTableMode: () => {
    const s = get()
    const next = !(s.bottomDockOpen && (s.bottomDockMaximized || s.bottomDockFullTableMode))
    set({
      bottomDockFullTableMode: next,
      bottomDockMaximized: next,
      bottomDockOpen: true,
      proZenMode: false,
      proZenRestoreSnapshot: null,
    })
  },
  setBottomDockHeight: (height) => {
    const maxAllowed =
      typeof window !== 'undefined' && window.innerHeight > 0
        ? Math.max(180, Math.min(540, window.innerHeight - 300))
        : 540
    set({ bottomDockHeight: Math.max(150, Math.min(maxAllowed, Math.round(height))) })
    schedulePersistSettings(get())
  },
  setBottomDockTab: (bottomDockTab) => {
    const s = get()
    const labMapping: Partial<Record<BottomDockTab, LabToolKey>> = {
      strategy: 'wfo',
      autonomous: 'autonomous_16y',
      scorecard: 'scorecard',
      ...(s.replay?.active ? {} : { paper: 'dojo_t2' as LabToolKey }),
    }
    const mappedLab = labMapping[bottomDockTab]
    if (mappedLab) {
      writeCachedUiMode('lab')
      set({
        bottomDockTab,
        uiMode: 'lab',
        activeLabTool: mappedLab,
        proZenMode: false,
        proZenRestoreSnapshot: null,
      })
      schedulePersistSettings(get())
      return
    }
    set({
      bottomDockTab,
      bottomDockOpen: true,
      userPickedDockTab: true,
      proZenMode: false,
      proZenRestoreSnapshot: null,
      sumiAgentViewMode: 'drawer',
    })
    schedulePersistSettings(get())
  },

  openSymbolSearch: (initialQuery = '') =>
    set({ symbolSearchOpen: true, symbolSearchInitialQuery: initialQuery }),
  closeSymbolSearch: () => set({ symbolSearchOpen: false, symbolSearchInitialQuery: '' }),
  setIndicatorsModalOpen: (indicatorsModalOpen) => set({ indicatorsModalOpen }),
  openTradePlanner: (draft) => set({ tradePlannerOpen: true, tradePlannerDraft: draft ?? null }),
  closeTradePlanner: () => set({ tradePlannerOpen: false, tradePlannerDraft: null }),
  setDebriefModalOpen: (debriefModalOpen) => set({ debriefModalOpen }),

  setActiveWatchlistId: (activeWatchlistId) => {
    set({ activeWatchlistId })
    schedulePersistSettings(get())
    void get().refreshWatchlistQuotes()
  },

  refreshWatchlistQuotes: async (pullOnline = false) => {
    const state = get()
    const isBlind = Boolean(
      state.replay?.active && state.replay.blindDrill?.enabled && !state.replay.blindDrill.revealed,
    )
    if (pullOnline && !state.dataStatus?.offlineMode && !state.replay?.active && !isBlind) {
      const rep = await get().runPriorityMiniSync(false, false)
      if (rep && !rep.skippedFresh) {
        return
      }
    }
    const freshState = get()
    const freshBlind = Boolean(
      freshState.replay?.active &&
        freshState.replay.blindDrill?.enabled &&
        !freshState.replay.blindDrill.revealed,
    )
    const holdingTickers = !freshBlind
      ? (freshState.realPortfolioOverview?.shield.holdings ?? [])
          .map((h) => h.canonicalTicker)
          .filter(Boolean)
      : []
    const planNoteTickers = !freshBlind
      ? Object.values(freshState.symbolPlanNotes)
          .map((n) =>
            resolveCanonicalPlanNoteTicker(n.ticker, {
              holdings: freshState.realPortfolioOverview?.shield.holdings,
              watchlists: freshState.watchlists,
              quotesMap: freshState.quotesMap,
            }),
          )
          .filter((t) => t.includes(':'))
      : []
    const baseTickers = Array.from(
      new Set([
        ...freshState.watchlists.flatMap((w) => w.tickers),
        ...freshState.panes.map((p) => p.ticker),
        ...holdingTickers,
        ...planNoteTickers,
        ...(!freshBlind ? ['HOSE:VNINDEX'] : []),
      ]),
    ).filter(
      (t) =>
        Boolean(t) &&
        !t.trim().startsWith('###') &&
        !t.trim().startsWith('MÃ ẨN') &&
        !isSyntheticFormulaTicker(t),
    )
    if (baseTickers.length === 0) return
    const allTickers =
      freshBlind || baseTickers.some((t) => t.toUpperCase() === 'HOSE:VNINDEX')
        ? baseTickers
        : [...baseTickers, 'HOSE:VNINDEX']
    try {
      const snaps = await api.getWatchlistSnapshots(allTickers)
      set((s) => {
        const nextMap: Record<string, WatchlistQuoteSnapshot> = { ...s.quotesMap }
        for (const snap of snaps) {
          nextMap[snap.ticker] = mergeWatchlistSnapshotPreservingLiveQuote(
            nextMap[snap.ticker],
            snap,
          )
        }
        return { quotesMap: nextMap }
      })
    } catch {
      // ignore transient error
    }
  },

  notifySymbolBarsRefreshed: async (tickers) => {
    const state = get()
    const isBlind = Boolean(
      state.replay?.active && state.replay.blindDrill?.enabled && !state.replay.blindDrill.revealed,
    )
    if (state.replay?.active || isBlind) return
    const incoming = tickers
      .map((t) => t.trim().toUpperCase())
      .filter(
        (t) =>
          Boolean(t) &&
          !t.startsWith('###') &&
          !t.startsWith('MÃ ẨN') &&
          !isSyntheticFormulaTicker(t),
      )
    if (incoming.length === 0) return

    for (const tk of incoming) {
      pendingBarsRefreshedTickers.add(tk)
    }

    return new Promise<void>((resolve) => {
      pendingBarsRefreshedResolvers.push(resolve)
      if (pendingBarsRefreshedTimer !== null) {
        clearTimeout(pendingBarsRefreshedTimer)
      }
      pendingBarsRefreshedTimer = setTimeout(async () => {
        pendingBarsRefreshedTimer = null
        const cleaned = Array.from(pendingBarsRefreshedTickers)
        pendingBarsRefreshedTickers.clear()
        const resolvers = pendingBarsRefreshedResolvers.splice(
          0,
          pendingBarsRefreshedResolvers.length,
        )
        try {
          const stNow = get()
          const blindNow = Boolean(
            stNow.replay?.active &&
              stNow.replay.blindDrill?.enabled &&
              !stNow.replay.blindDrill.revealed,
          )
          if (cleaned.length === 0 || stNow.replay?.active || blindNow) {
            return
          }

          try {
            const snaps = await api.getWatchlistSnapshots(cleaned)
            set((s) => {
              const nextMap = { ...s.quotesMap }
              for (const snap of snaps) {
                nextMap[snap.ticker] = mergeWatchlistSnapshotPreservingLiveQuote(
                  nextMap[snap.ticker],
                  snap,
                )
              }
              return { quotesMap: nextMap }
            })
          } catch {
            // non-fatal
          }

          const cur = get()
          const holdings = cur.realPortfolioOverview?.shield.holdings ?? []
          const touchesPortfolioOrClock =
            !cur.realPortfolioOverview?.shield.synced ||
            cleaned.some((tk) => {
              const plain = tk.includes(':') ? tk.split(':')[1] : tk
              if (plain === 'VNINDEX') return true
              return holdings.some(
                (h) =>
                  h.symbol.toUpperCase() === plain || h.canonicalTicker.toUpperCase() === tk,
              )
            })
          const asOf = api.resolveReplayClampedCompanionAsOf(cur.yumekoAsOf, cur.replay)
          const [pf, status] = await Promise.all([
            touchesPortfolioOrClock
              ? api.companionGetRealPortfolioShield(asOf).catch(() => null)
              : Promise.resolve(null),
            api.getDataStatus().catch(() => null),
          ])
          set((s) => ({
            realPortfolioOverview: pf ?? s.realPortfolioOverview,
            dataStatus: status ?? s.dataStatus,
          }))
        } finally {
          for (const done of resolvers) {
            done()
          }
        }
      }, 220)
    })
  },

  runPriorityMiniSync: async (onlyIfStale = false, silent = false) => {
    const state = get()
    const isBlind = Boolean(
      state.replay?.active && state.replay.blindDrill?.enabled && !state.replay.blindDrill.revealed,
    )
    if (
      state.miniSyncingPriority ||
      state.syncingEod ||
      state.dataStatus?.offlineMode ||
      state.replay?.active ||
      isBlind
    ) {
      return null
    }
    const activeWl =
      state.watchlists.find((w) => w.id === state.activeWatchlistId) ?? state.watchlists[0]
    const holdingTickers = (state.realPortfolioOverview?.shield.holdings ?? []).map(
      (h) => h.canonicalTicker || h.symbol,
    )
    const priorityList = Array.from(
      new Set([
        'HOSE:VNINDEX',
        'HNX:VN30F1!',
        ...holdingTickers,
        ...state.panes.map((p) => p.ticker),
        ...(activeWl?.tickers ?? []),
      ]),
    )
      .filter(
        (t) =>
          Boolean(t) &&
          !t.trim().startsWith('###') &&
          !t.trim().startsWith('MÃ ẨN') &&
          !isSyntheticFormulaTicker(t),
      )
      .slice(0, 45)

    const syncStartedAtMs = Date.now()
    set({ miniSyncingPriority: true })
    try {
      const rep = await api.refreshPrioritySymbolsEod(priorityList, onlyIfStale)
      set({ miniSyncingPriority: false })
      const didChange =
        !rep.skippedFresh &&
        (rep.updatedBars > 0 ||
          rep.updatedSplitsSymbols > 0 ||
          rep.updatedUnadjustedSymbols > 0 ||
          rep.healedPostDividendBars > 0 ||
          rep.updatedTickers.length > 0)
      if (didChange) {
        set((s) => {
          const updatedSet = new Set(rep.updatedTickers.map((t) => t.toUpperCase()))
          const baseReconciled = reconcileQuotesMapWithVnSessionClock(s.quotesMap)
          const nextQuotesMap: Record<string, WatchlistQuoteSnapshot> = {}
          for (const [k, v] of Object.entries(baseReconciled)) {
            const touched =
              updatedSet.size === 0 || updatedSet.has(k.toUpperCase())
            nextQuotesMap[k] =
              touched && v.isLiveQuote && (v.timestampMs ?? 0) < syncStartedAtMs
                ? { ...v, isLiveQuote: false }
                : v
          }
          return {
            eodSyncCompletedNonce: s.eodSyncCompletedNonce + 1,
            quotesMap: nextQuotesMap,
          }
        })
        const [status] = await Promise.all([
          api.getDataStatus().catch(() => null),
          get().refreshWatchlistQuotes(false),
          get().refreshCompanionData(false),
          get().loadYumekoForActiveTicker(),
        ])
        if (status) {
          set({ dataStatus: status })
        }
        if (!silent) {
          get().pushToast(
            'success',
            `Đã cập nhật ${Math.max(1, rep.updatedTickers.length || rep.updatedSplitsSymbols)} mã ưu tiên (Splits + Raw · VNINDEX ${rep.vnindexLatestDate ?? 'mới nhất'})`,
          )
        }
      } else {
        set((s) => ({
          quotesMap: reconcileQuotesMapWithVnSessionClock(s.quotesMap),
        }))
        if (!onlyIfStale) {
          const [status] = await Promise.all([
            api.getDataStatus().catch(() => null),
            get().refreshWatchlistQuotes(false),
          ])
          if (status) {
            set({ dataStatus: status })
          }
          if (!silent) {
            get().pushToast(
              'info',
              `Bảng giá & Danh mục đã đồng bộ phiên mới nhất (${rep.vnindexLatestDate ?? 'hiện tại'})`,
            )
          }
        }
      }
      return rep
    } catch (err) {
      set({ miniSyncingPriority: false })
      if (!silent) {
        get().pushToast('error', `Làm mới nhanh nhóm mã ưu tiên lỗi: ${String(err)}`)
      }
      return null
    }
  },

  syncAllDataOneClick: async () => {
    const state = get()
    if (
      state.syncingAllOneClick ||
      state.syncingEod ||
      state.dataStatus?.offlineMode ||
      state.replay?.active
    ) {
      return
    }
    set({ syncingAllOneClick: true })
    try {
      const latestSync = await api.syncGetStatus().catch(() => state.syncStatus)
      if (latestSync) {
        set({ syncStatus: latestSync })
      }
      if (latestSync?.doraemiTransport?.readyForCloudPush) {
        const pulled = await api.syncDoraemiPullNow().catch(() => null)
        if (pulled?.merged) {
          cancelPendingPersistSettings()
          get().bumpChatHydrationNonce()
          await get().bootstrap({ skipStartupTimers: true })
        }
        if (latestSync.doraemiTransport.hasPersonalRead) {
          await api
            .companionSyncRealPortfolio({ forceFull: false, backfillCandles: false })
            .catch(() => null)
        }
      }
      await get().syncUniverseEod('ALL_VN', 1500)
      const [status] = await Promise.all([
        api.getDataStatus().catch(() => null),
        get().refreshSyncStatus(),
        get().refreshBackupSnapshots(),
      ])
      if (status) {
        set({ dataStatus: status })
      }
    } finally {
      set({ syncingAllOneClick: false })
    }
  },

  refreshBackupSnapshots: async () => {
    try {
      const localBackupSnapshots = await api.backupListSnapshots()
      set({ localBackupSnapshots })
    } catch {
      // ignore on web preview
    }
  },

  createFullLocalBackupNow: async () => {
    try {
      await flushPendingPersistSettings(get())
      const snap = await api.backupCreateFullSnapshot('manual')
      await Promise.all([get().refreshBackupSnapshots(), get().refreshSyncStatus()])
      get().pushToast(
        'success',
        `💾 Đã sao lưu toàn bộ trên máy (${(snap.totalBytes / 1_048_576).toFixed(2)} MB · ${snap.stats.drawingsCount} hình vẽ · ${snap.stats.watchlistsCount} WL · ${snap.stats.agentLessonsCount} bài học AI · SHA-256 ✓)`,
      )
      return snap
    } catch (err) {
      get().pushToast('error', `Không thể tạo bản sao lưu cục bộ: ${String(err)}`)
      return null
    }
  },

  restoreLocalBackupNow: async (snapshotId) => {
    try {
      cancelPendingPersistSettings()
      await api.agentCancelChatTurn(null).catch(() => false)
      if (get().replay?.active) {
        await get().stopReplay()
      }
      cancelPendingPersistSettings()
      const rep = await api.backupRestoreSnapshot(snapshotId)
      cancelPendingPersistSettings()
      set((s) => ({
        companionChatMessages: [],
        chatHydrationNonce: s.chatHydrationNonce + 1,
        drawingsVersion: s.drawingsVersion + 1,
      }))
      await get().bootstrap({ skipStartupTimers: true })
      await Promise.all([get().refreshBackupSnapshots(), get().refreshSyncStatus()])
      get().pushToast(
        'success',
        `⏪ Đã khôi phục nguyên vẹn bản sao lưu ${rep.restoredSnapshotId} (${rep.stats.drawingsCount} hình vẽ · ${rep.stats.watchlistsCount} WL · ${rep.stats.agentLessonsCount} bài học AI)!`,
      )
      return true
    } catch (err) {
      get().pushToast('error', `Khôi phục bản sao lưu thất bại: ${String(err)}`)
      return false
    }
  },

  bumpChatHydrationNonce: () =>
    set((s) => ({
      chatHydrationNonce: s.chatHydrationNonce + 1,
      drawingsVersion: s.drawingsVersion + 1,
    })),

  applyLiveQuote: (quote) => {
    const prevSnap = get().quotesMap[quote.ticker]
    const rawIncomingMs =
      quote.timestamp_ms != null && Number.isFinite(quote.timestamp_ms) && quote.timestamp_ms > 0
        ? quote.timestamp_ms < 1e11
          ? quote.timestamp_ms * 1000
          : quote.timestamp_ms
        : 0
    const incomingRefMs = rawIncomingMs > 0 ? rawIncomingMs : Date.now()
    const clampedIncomingTsMs = clampVnQuoteTimestampMs(
      quote.ticker,
      rawIncomingMs,
      incomingRefMs,
    )
    const clampedPrevTsMs =
      prevSnap?.timestampMs != null && prevSnap.timestampMs > 0
        ? clampVnQuoteTimestampMs(
            quote.ticker,
            prevSnap.timestampMs,
            prevSnap.timestampMs < 1e11 ? prevSnap.timestampMs * 1000 : prevSnap.timestampMs,
          )
        : null
    const prevYmd = timestampMsToIctYmd(clampedPrevTsMs)
    const incomingYmd = timestampMsToIctYmd(clampedIncomingTsMs)
    if (prevSnap && prevYmd && incomingYmd && incomingYmd < prevYmd) {
      return
    }
    const hasIncomingPrice =
      typeof quote.last_price === 'number' &&
      Number.isFinite(quote.last_price) &&
      quote.last_price > 0
    const prevPrice = prevSnap?.lastPrice
    const nextPrice = hasIncomingPrice ? quote.last_price! : (prevPrice ?? null)
    const flashDir: 'up' | 'down' | null =
      hasIncomingPrice &&
      prevPrice !== null &&
      prevPrice !== undefined &&
      nextPrice !== null &&
      nextPrice !== prevPrice
        ? nextPrice > prevPrice
          ? 'up'
          : 'down'
        : null

    set((s) => {
      const cur = s.quotesMap[quote.ticker]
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
        return s
      }
      const sameSessionAsCur = !curYmd || !incomingYmd || curYmd === incomingYmd
      const nextIsLiveQuote = Boolean(hasIncomingPrice || (sameSessionAsCur && cur?.isLiveQuote))
      const nextTimestampMs = nextIsLiveQuote
        ? clampedIncomingTsMs
        : (curClampedTsMs ?? clampedIncomingTsMs)
      const prevClose =
        quote.prev_close ??
        (sameSessionAsCur ? cur?.prevClose : cur?.lastPrice) ??
        null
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
      const nextVolume =
        quote.volume ?? (sameSessionAsCur ? (cur?.volume ?? null) : null)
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
      const updated: WatchlistQuoteSnapshot = {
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
      const nextFlash = { ...s.quoteFlashMap }
      const nowMs = Date.now()
      const lastFlash = lastFlashTsByTicker.get(quote.ticker) ?? 0
      // Throttle flash triggers to >= 400ms per symbol (<= 2.5Hz, WCAG 2.3.1 safe, `BUG-030`).
      if (flashDir && nowMs - lastFlash >= 400) {
        lastFlashTsByTicker.set(quote.ticker, nowMs)
        nextFlash[quote.ticker] = {
          dir: flashDir,
          nonce: (nextFlash[quote.ticker]?.nonce ?? 0) + 1,
        }
      }
      return {
        quotesMap: { ...s.quotesMap, [quote.ticker]: updated },
        quoteFlashMap: nextFlash,
      }
    })

    // Evaluate armed price alerts when live price ticks across target
    if (prevPrice !== null && prevPrice !== undefined && nextPrice !== null && nextPrice !== prevPrice) {
      void api.checkPriceAlerts(quote.ticker, prevPrice, nextPrice).then((fired) => {
        if (fired.length > 0) {
          set((s) => ({
            alerts: s.alerts.map((a) => fired.find((f) => f.id === a.id) ?? a),
          }))
          for (const f of fired) {
            notifyAlertTriggered(f)
            get().pushToast('warning', `🔔 Cảnh báo ${f.ticker}: ${f.message || `Chạm mốc ${f.targetPrice}`}`)
          }
        }
      })
    }
  },

  addSymbolToWatchlist: async (ticker) => {
    const wlId = get().activeWatchlistId
    await api.addWatchlistSymbol(wlId, ticker)
    set((s) => ({
      watchlists: s.watchlists.map((w) =>
        w.id === wlId && !w.tickers.includes(ticker) ? { ...w, tickers: [...w.tickers, ticker] } : w,
      ),
    }))
    await get().refreshWatchlistQuotes()
  },

  removeSymbolFromWatchlist: async (ticker) => {
    const wlId = get().activeWatchlistId
    await api.removeWatchlistSymbol(wlId, ticker)
    set((s) => ({
      watchlists: s.watchlists.map((w) =>
        w.id === wlId ? { ...w, tickers: w.tickers.filter((t) => t !== ticker) } : w,
      ),
    }))
  },

  createNewWatchlist: async (name) => {
    const trimmed = name.trim()
    if (!trimmed) return
    const id = `wl_${Date.now()}`
    const group = await api.createWatchlist(id, trimmed)
    set((s) => ({
      watchlists: [...s.watchlists, group],
      activeWatchlistId: group.id,
    }))
  },

  renameWatchlist: async (id, name) => {
    const trimmed = name.trim()
    if (!trimmed) return
    await api.renameWatchlist(id, trimmed)
    set((s) => ({
      watchlists: s.watchlists.map((w) => (w.id === id ? { ...w, name: trimmed } : w)),
    }))
    get().pushToast('success', `Đã đổi tên danh mục → "${trimmed}"`)
  },

  deleteWatchlistById: async (id) => {
    const lists = get().watchlists
    if (lists.length <= 1) {
      get().pushToast('warning', 'Cần giữ lại tối thiểu 1 danh mục theo dõi')
      return
    }
    await api.deleteWatchlist(id)
    const remaining = lists.filter((w) => w.id !== id)
    set((s) => ({
      watchlists: remaining,
      activeWatchlistId: s.activeWatchlistId === id ? (remaining[0]?.id ?? '') : s.activeWatchlistId,
    }))
    get().pushToast('info', 'Đã xóa danh mục theo dõi')
  },

  reorderWatchlistSymbols: async (watchlistId, tickers) => {
    set((s) => ({
      watchlists: s.watchlists.map((w) => (w.id === watchlistId ? { ...w, tickers } : w)),
    }))
    await api.reorderWatchlistSymbols(watchlistId, tickers)
  },

  setSymbolFlag: async (ticker, color) => {
    const up = ticker.trim().toUpperCase()
    if (!up) return
    if (!color) {
      await api.clearSymbolFlag(up)
      set((s) => {
        const next = { ...s.symbolFlags }
        delete next[up]
        return { symbolFlags: next }
      })
    } else {
      const rec = await api.setSymbolFlag(up, color)
      set((s) => ({ symbolFlags: { ...s.symbolFlags, [rec.ticker]: rec.color } }))
    }
  },

  createNewAlert: async (ticker, condition, targetPrice, message, opts) => {
    const rec = await api.createAlert(ticker, condition, targetPrice, message, opts)
    set((s) => ({ alerts: [rec, ...s.alerts] }))
    const kindLabel =
      opts?.alertKind === 'drawing'
        ? 'đường vẽ'
        : opts?.alertKind === 'indicator'
          ? 'chỉ báo / tín hiệu'
          : `@ ${targetPrice.toLocaleString('en-US')}`
    get().pushToast('success', `Đã tạo cảnh báo ${ticker} (${kindLabel})`)
  },

  updateExistingAlert: async (params) => {
    const updated = await api.updateAlert(params)
    set((s) => ({ alerts: s.alerts.map((a) => (a.id === updated.id ? updated : a)) }))
    get().pushToast('success', `Đã cập nhật cảnh báo ${updated.ticker}`)
  },

  toggleAlert: async (id, status) => {
    await api.toggleAlertStatus(id, status)
    set((s) => ({ alerts: s.alerts.map((a) => (a.id === id ? { ...a, status } : a)) }))
  },

  removeAlert: async (id) => {
    await api.deleteAlert(id)
    set((s) => ({ alerts: s.alerts.filter((a) => a.id !== id) }))
  },

  scanAllWatchlistAlerts: async (silent = false) => {
    try {
      const fired = await api.scanWatchlistAlerts()
      if (fired.length > 0) {
        set((s) => ({
          alerts: s.alerts.map((a) => fired.find((f) => f.id === a.id) ?? a),
        }))
        for (const f of fired) {
          notifyAlertTriggered(f)
          get().pushToast('warning', `🔔 Watchlist Alert ${f.ticker}: ${f.message || `Khớp mốc ${f.targetPrice}`}`)
        }
      } else if (!silent) {
        get().pushToast('info', 'Quét xong toàn bộ cảnh báo đang chờ — chưa có mã nào kích hoạt')
      }
      return fired
    } catch (err) {
      if (!silent) get().pushToast('error', `Lỗi quét cảnh báo: ${String(err)}`)
      return []
    }
  },

  checkLiveBarAlerts: async (ticker, interval) => {
    const hasArmed = get().alerts.some(
      (a) =>
        a.status === 'armed' &&
        a.ticker.toUpperCase() === ticker.toUpperCase() &&
        (a.alertKind === 'drawing' || a.alertKind === 'indicator'),
    )
    if (!hasArmed) return
    try {
      const fired = await api.checkBarAlerts(ticker, interval)
      if (fired.length > 0) {
        set((s) => ({
          alerts: s.alerts.map((a) => fired.find((f) => f.id === a.id) ?? a),
        }))
        for (const f of fired) {
          notifyAlertTriggered(f)
          get().pushToast('warning', `🔔 Cảnh báo ${f.ticker}: ${f.message || f.condition}`)
        }
      }
    } catch {
      // ignore transient eval failures
    }
  },

  saveCurrentIndicatorTemplate: async (name, description) => {
    const activePane = get().panes.find((p) => p.slotId === get().activeSlotId) ?? get().panes[0]
    try {
      const saved = await api.saveIndicatorTemplate(name, activePane.indicators, description)
      set((s) => ({
        indicatorTemplates: [saved, ...s.indicatorTemplates.filter((t) => t.id !== saved.id)],
      }))
      get().pushToast('success', `Đã lưu mẫu chỉ báo "${saved.name}"`)
    } catch (err) {
      get().pushToast('error', String(err))
    }
  },


  applyIndicatorTemplate: (tpl) => {
    const slot = get().uiMode !== 'pro' ? (get().panes[0]?.slotId ?? 'pane-0') : get().activeSlotId
    const curPane = get().panes.find((p) => p.slotId === slot)
    const prevIndicators = curPane ? curPane.indicators.map((i) => ({ ...i })) : []
    const nowTag = Date.now()
    const freshIndicators = tpl.indicators.map((ind, idx) => ({
      ...ind,
      collapsed: false,
      visible: true,
      id: `${ind.name.toLowerCase()}_${nowTag}_${idx}`,
      paneId: ind.isMain ? 'candle_pane' : `pane_${ind.name.toLowerCase()}_${nowTag}_${idx}`,
    }))
    set((s) => ({
      indicatorUndoStack: [...s.indicatorUndoStack.slice(-24), { slotId: slot, indicators: prevIndicators }],
      indicatorRedoStack: [],
      panes: s.panes.map((p) =>
        p.slotId === slot
          ? { ...p, maximizedPaneId: null, indicators: freshIndicators }
          : p,
      ),
    }))
    void api.savePaneIndicators(slot, freshIndicators)
    schedulePersistSettings(get())
    get().pushToast('info', `Đã áp dụng mẫu chỉ báo "${tpl.name}" (${freshIndicators.length} chỉ báo)`)
  },

  deleteIndicatorTemplate: async (id) => {
    await api.deleteIndicatorTemplate(id)
    set((s) => ({ indicatorTemplates: s.indicatorTemplates.filter((t) => t.id !== id) }))
  },

  saveCurrentLayout: async (name) => {
    const trimmed = name.trim()
    if (!trimmed) return
    const s = get()
    const id = `layout_${Date.now()}`
    const rec = await api.saveLayout(id, trimmed, {
      gridLayout: s.gridLayout,
      sync: s.sync,
      panes: s.panes,
    })
    set((st) => ({ layouts: [rec, ...st.layouts.filter((l) => l.id !== rec.id)] }))
    get().pushToast('success', `Đã lưu bố cục "${trimmed}" vào SQLite`)
  },

  applySavedLayout: (layout) => {
    const json = layout.layoutJson
    const gridLayout = (json.gridLayout as GridLayoutKind) ?? '1'
    const sync = (json.sync as SyncOptions) ?? get().sync
    const panes = Array.isArray(json.panes) ? (json.panes as ChartPaneConfig[]) : get().panes
    set({ gridLayout, sync, panes })
    schedulePersistSettings(get())
    get().pushToast('info', `Đã nạp bố cục "${layout.name}"`)
  },

  deleteSavedLayout: async (id) => {
    await api.deleteLayout(id)
    set((s) => ({ layouts: s.layouts.filter((l) => l.id !== id) }))
  },

  toggleOfflineMode: async () => {
    const next = !(get().dataStatus?.offlineMode ?? false)
    const status = await api.setOfflineMode(next)
    set({ dataStatus: status })
    get().pushToast('info', next ? 'Đã chuyển sang chế độ Offline (SQLite cục bộ)' : 'Đã bật kết nối Online Realtime')
  },

  importCafeFDirectory: async (dir, includeRaw = true) => {
    const trimmed = dir.trim()
    if (!trimmed || get().importingCafeF) return
    set({ importingCafeF: true })
    try {
      const summary = await api.importCafeFDir(trimmed, includeRaw)
      const status = await api.getDataStatus()
      set({ dataStatus: status, importingCafeF: false })
      await Promise.all([
        get().refreshWatchlistQuotes(false),
        get().refreshBroker(),
        get().refreshYumekoStatus(),
        get().loadYumekoForActiveTicker(),
        get().refreshExportedVerdicts(),
        get().refreshCompanionData(false),
        get().refreshBackupSnapshots(),
        api
          .getAlertDeliveryConfig()
          .then((cfg) => setOsNotificationEnabled(Boolean(cfg.osNotificationEnabled)))
          .catch(() => {}),
      ])

      if (typeof window !== 'undefined') {
        window.setTimeout(() => {
          const cur = get()
          const blindActive = Boolean(
            cur.replay?.active && cur.replay.blindDrill?.enabled && !cur.replay.blindDrill.revealed,
          )
          if (!cur.replay?.active && !blindActive) {
            void api
              .runStockScreener({
                exchangeFilter: 'ALL_VN',
                autoRefreshStale: false,
                respectReplayCursor: true,
                maxSymbols: 1500,
              })
              .catch(() => {})
          }
        }, 1800)
      }
      get().pushToast(
        'success',
        `Đã nạp ${summary.distinct_symbols.toLocaleString('en-US')} mã (${summary.total_bars_written.toLocaleString('en-US')} nến${includeRaw ? ', kèm RAW' : ''}) vào SQLite trong ${summary.elapsed_ms}ms`,
      )
    } catch (err) {
      set({ importingCafeF: false })
      get().pushToast('error', `Không thể nạp thư mục CafeF: ${String(err)}`)
    }
  },

  refreshSyncStatus: async () => {
    try {
      const syncStatus = await api.syncGetStatus()
      set({ syncStatus })
    } catch {
      // ignore
    }
  },

  syncVnUniverseCatalog: async () => {
    if (get().syncingCatalog) return
    set({ syncingCatalog: true })
    try {
      const res = await api.syncVnUniverseCatalog()
      const status = await api.getDataStatus()
      set({ dataStatus: status, syncingCatalog: false })
      get().pushToast(
        'success',
        `Đã đồng bộ danh mục ${res.discoveredSymbols.toLocaleString('en-US')} mã VN (cập nhật ${res.upsertedSymbols.toLocaleString('en-US')} mã trong ${res.elapsedMs}ms)`,
      )
    } catch (err) {
      set({ syncingCatalog: false })
      get().pushToast('error', `Lỗi đồng bộ danh mục VN: ${String(err)}`)
    }
  },

  syncUniverseEod: async (scope = 'ALL_VN', maxSymbols = 1500, syncPitBctc) => {
    if (get().syncingEod) return
    const explicitOrChecked =
      syncPitBctc !== undefined ? syncPitBctc : get().eodSyncIncludePitBctc ? true : null
    const effectiveSyncPitBctc: boolean | null = explicitOrChecked === true ? true : null
    set({
      syncingEod: true,
      eodSyncProgress: {
        scope,
        completed: 0,
        total: 0,
        currentTicker: '',
        updatedSymbols: 0,
        updatedBars: 0,
        failedSymbols: 0,
        done: false,
      },
    })
    try {
      const syncStartedAtMs = Date.now()
      const wl = get().watchlists.find((w) => w.id === get().activeWatchlistId)
      const summary = await api.syncUniverseEod(
        {
          scope,
          tickers: scope === 'WATCHLIST' ? (wl?.tickers ?? []) : undefined,
          maxSymbols,
          syncPitBctc: effectiveSyncPitBctc,
        },
        (progress) => set({ eodSyncProgress: progress }),
      )
      const status = await api.getDataStatus()
      set((s) => {
        const resetLiveFlagsMap = reconcileQuotesMapWithVnSessionClock(
          s.quotesMap,
          summary.updatedBars > 0 ? syncStartedAtMs : undefined,
        )
        return {
          dataStatus: status,
          syncingEod: false,
          eodSyncProgress: summary,
          eodSyncCompletedNonce: s.eodSyncCompletedNonce + 1,
          quotesMap: resetLiveFlagsMap,
        }
      })
      await Promise.all([
        get().refreshWatchlistQuotes(false),
        get().refreshBroker(),
        get().refreshYumekoStatus(),
        get().loadYumekoForActiveTicker(),
        get().refreshExportedVerdicts(),
        get().refreshCompanionData(false),
        get().refreshBackupSnapshots(),
        api
          .getAlertDeliveryConfig()
          .then((cfg) => setOsNotificationEnabled(Boolean(cfg.osNotificationEnabled)))
          .catch(() => {}),
      ])

      if (typeof window !== 'undefined') {
        window.setTimeout(() => {
          const cur = get()
          const blindActive = Boolean(
            cur.replay?.active && cur.replay.blindDrill?.enabled && !cur.replay.blindDrill.revealed,
          )
          if (!cur.replay?.active && !blindActive) {
            void api
              .runStockScreener({
                exchangeFilter: 'ALL_VN',
                autoRefreshStale: false,
                respectReplayCursor: true,
                maxSymbols: 1500,
              })
              .catch(() => {})
          }
        }, 1800)
      }
      const stale = status.freshness?.staleSeries ?? 0
      const vniDate =
        summary.vnindexLatestDate ?? status.freshness?.expectedSessionDate ?? 'phiên mới nhất'
      const rawNote = summary.syncedUnadjustedSymbols
        ? `, +${summary.syncedUnadjustedSymbols} mã Raw VND`
        : ''
      get().pushToast(
        'success',
        stale === 0
          ? `Đồng Bộ Chốt Phiên 15:05 xong (+${summary.updatedBars.toLocaleString('en-US')} nến / ${summary.updatedSymbols} mã Splits${rawNote}) — VNINDEX ${vniDate}, Tờ Lệnh Sáng T+1 đã làm mới!`
          : `Đồng Bộ Chốt Phiên 15:05 xong (+${summary.updatedBars.toLocaleString('en-US')} nến / ${summary.updatedSymbols} mã Splits${rawNote}) — VNINDEX ${vniDate}`,
      )
    } catch (err) {
      set({ syncingEod: false })
      get().pushToast('error', `Lỗi đồng bộ EOD: ${String(err)}`)
    }
  },

  // ─── Causal Multi-Timeframe Bar Replay ─────────────────────────────────────

  setReplaySelectingCut: (replaySelectingCut) => set({ replaySelectingCut }),
  setReplayBlindMode: (replayBlindMode) => set({ replayBlindMode }),

  startReplay: async (cutTimestampMs) => {
    const state = get()
    const activePane = state.panes.find((p) => p.slotId === state.activeSlotId) ?? state.panes[0]
    const visibleCount =
      state.gridLayout === '1' ? 1 : state.gridLayout === '2v' || state.gridLayout === '2h' ? 2 : state.gridLayout === '3' ? 3 : 4
    // Collect ALL open visible panes sharing `activePane.ticker` so backend picks the finest TF (e.g. `1h` for `1h`+`4h` MTF Replay, `BUG-040`)!
    const siblingIntervals = Array.from(
      new Set(
        state.panes
          .slice(0, visibleCount)
          .filter((p) => p.ticker.toUpperCase() === activePane.ticker.toUpperCase())
          .map((p) => p.interval),
      ),
    )
    if (!siblingIntervals.includes(activePane.interval)) {
      siblingIntervals.push(activePane.interval)
    }

    try {
      const snap = await api.replayStart(activePane.ticker, activePane.interval, cutTimestampMs, siblingIntervals)
      set((s) => ({
        replay: snap,
        replaySelectingCut: false,
        replayPlaying: false,
        replaySteppedBar: null,
        replayStepEvent: null,
        replayResetNonce: s.replayResetNonce + 1,
        broker: snap.broker ?? s.broker,
      }))
      void api.broadcastSyncEvent('sumi:sync_replay', { action: 'start', snapshot: snap })
      const tfList = (snap.trackedIntervals ?? [snap.interval]).join(' + ')
      get().pushToast(
        'info',
        `Bar Replay nhân quả kích hoạt (${tfList} · nến ${snap.cursorIndex + 1}/${snap.totalBars})`,
      )
    } catch (err) {
      get().pushToast('error', String(err))
    }
  },

  startRandomBlindDrill: async (theme) => {
    try {
      const slot = get().uiMode !== 'pro' ? 'pane-0' : get().activeSlotId
      const curPane = get().panes.find((p) => p.slotId === slot) ?? get().panes[0]
      const savedOrigin =
        curPane && !curPane.ticker.startsWith('MÃ ẨN')
          ? {
              slotId: curPane.slotId,
              ticker: curPane.ticker,
              interval: curPane.interval,
              showVnBands: curPane.showVnBands,
            }
          : get().preBlindDrillState
      const snap = await api.replayStartRandomBlindDrill('1D', null, theme ?? null)
      set((s) => ({
        preBlindDrillState: savedOrigin ?? s.preBlindDrillState,
        sumiAgentViewMode: 'drawer',
        panes: s.panes.map((p) =>
          p.slotId === slot
            ? { ...p, ticker: snap.ticker, interval: '1D', showVnBands: false }
            : p,
        ),
        replay: snap,
        replayBlindMode: true,
        replaySelectingCut: false,
        replayPlaying: false,
        replaySteppedBar: null,
        replayStepEvent: null,
        replayResetNonce: s.replayResetNonce + 1,
        broker: snap.broker ?? s.broker,
      }))
      get().pushToast(
        'success',
        `🎲 Bắt đầu Luyện Mù Ngẫu Nhiên (${snap.ticker} · Giá chuẩn hóa về 100.00 · Trục X chỉ hiện Phiên #N)`,
      )
    } catch (err) {
      get().pushToast('error', `Không thể khởi động Blind Drill: ${String(err)}`)
    }
  },

  startCampaignDojoBlindDrill: async (campaign, signalTimestampMs) => {
    try {
      const slot = get().uiMode !== 'pro' ? 'pane-0' : get().activeSlotId
      const curPane = get().panes.find((p) => p.slotId === slot) ?? get().panes[0]
      const savedOrigin =
        curPane && !curPane.ticker.startsWith('MÃ ẨN')
          ? {
              slotId: curPane.slotId,
              ticker: curPane.ticker,
              interval: curPane.interval,
              showVnBands: curPane.showVnBands,
            }
          : get().preBlindDrillState
      const hasDirectSignalBar = Boolean(
        signalTimestampMs && signalTimestampMs > 0 && signalTimestampMs < campaign.entryTimestampMs,
      )
      const anchorMs = hasDirectSignalBar ? (signalTimestampMs as number) : campaign.entryTimestampMs
      const snap = await api.replayStartCampaignBlindDrill(
        campaign.ticker,
        anchorMs,
        !hasDirectSignalBar,
        '1D',
      )
      set((s) => ({
        inspectedAutonomousCampaign: null,
        bottomDockMaximized: false,
        bottomDockFullTableMode: false,
        sumiAgentViewMode: 'drawer',
        preBlindDrillState: savedOrigin ?? s.preBlindDrillState,
        panes: s.panes.map((p) =>
          p.slotId === slot
            ? { ...p, ticker: snap.ticker, interval: '1D', showVnBands: false }
            : p,
        ),
        replay: snap,
        replayBlindMode: true,
        replaySelectingCut: false,
        replayPlaying: false,
        replaySteppedBar: null,
        replayStepEvent: null,
        replayResetNonce: s.replayResetNonce + 1,
        broker: snap.broker ?? s.broker,
      }))
      get().pushToast(
        'success',
        `🥋 Luyện Tập Mù Chiến Dịch #${campaign.campaignId} (${snap.ticker} · Chuẩn hóa 100.00 ngay trước nến BUY_LO_1)`,
      )
    } catch (err) {
      get().pushToast('error', `Không thể mở Dojo Replay chiến dịch: ${String(err)}`)
    }
  },

  revealBlindDrill: async () => {
    try {
      const snap = await api.replayRevealBlindDrill()
      const bd = snap.blindDrill
      const slot = get().activeSlotId
      set((s) => ({
        preBlindDrillState: null,
        replay: snap,
        replayPlaying: false,
        replayBlindMode: false,
        debriefModalOpen: true,
        broker: snap.broker ?? s.broker,
        panes: bd?.realTicker
          ? s.panes.map((p) =>
              p.slotId === slot
                ? {
                    ...p,
                    ticker: bd.realTicker,
                    showVnBands: resolveEffectiveShowVnBands(
                      p.interval,
                      bd.realTicker,
                      p.vnBandsMode,
                      p.showVnBands,
                    ),
                  }
                : p,
            )
          : s.panes,
        replayResetNonce: s.replayResetNonce + 1,
      }))
      if (bd?.realTicker) {
        get().pushToast(
          'info',
          `👁 Đã lật mở đề — Mã gốc: ${bd.realTicker} (Mốc cắt lịch sử: ${bd.cutDate})`,
        )
      }
      await get().completeDojoPracticeSession()
    } catch (err) {
      get().pushToast('error', String(err))
    }
  },


  stepReplay: async (delta) => {
    try {
      const snap = await api.replayStep(delta)
      const barsMap: Record<string, OhlcvBar> = { ...(snap.steppedBarsByInterval ?? {}) }
      if (snap.steppedBar && !barsMap[snap.interval]) {
        barsMap[snap.interval] = snap.steppedBar
      }
      const hasSteppedMap = Object.keys(barsMap).length > 0
      const firedAlerts = snap.triggeredAlerts ?? []

      const prevStatus = get().replay?.status
      set((s) => ({
        replay: snap,
        replayPlaying: snap.status === 'Completed' ? false : s.replayPlaying,
        debriefModalOpen:
          snap.status === 'Completed' && prevStatus !== 'Completed' ? true : s.debriefModalOpen,
        broker: snap.broker ?? s.broker,
        alerts:
          firedAlerts.length > 0
            ? s.alerts.map((a) => firedAlerts.find((f) => f.id === a.id) ?? a)
            : s.alerts,
        replayResetNonce: hasSteppedMap ? s.replayResetNonce : s.replayResetNonce + 1,
        replaySteppedBar: snap.steppedBar
          ? { bar: snap.steppedBar, nonce: (s.replaySteppedBar?.nonce ?? 0) + 1 }
          : null,
        replayStepEvent: hasSteppedMap
          ? {
              ticker: snap.ticker,
              barsByInterval: barsMap,
              nonce: (s.replayStepEvent?.nonce ?? 0) + 1,
            }
          : null,
      }))

      for (const f of firedAlerts) {
        notifyAlertTriggered(f)
        get().pushToast('warning', `🔔 Cảnh báo Replay ${f.ticker}: ${f.message || `Chạm mốc ${f.targetPrice}`}`)
      }
      void api.broadcastSyncEvent('sumi:sync_replay', { action: 'step', snapshot: snap })
      if (snap.status === 'Completed' && prevStatus !== 'Completed') {
        await get().completeDojoPracticeSession()
      }
    } catch (err) {
      set({ replayPlaying: false })
      get().pushToast('error', String(err))
    }
  },

  jumpReplay: async (targetTimestampMs) => {
    try {
      const snap = await api.replayJump(targetTimestampMs)
      set((s) => ({
        replay: snap,
        replaySelectingCut: false,
        replayPlaying: false,
        replaySteppedBar: null,
        replayStepEvent: null,
        replayResetNonce: s.replayResetNonce + 1,
        broker: snap.broker ?? s.broker,
      }))
      void api.broadcastSyncEvent('sumi:sync_replay', { action: 'jump', snapshot: snap })
    } catch (err) {
      get().pushToast('error', String(err))
    }
  },


  setReplaySpeed: async (mult) => {
    const clamped = await api.replaySetSpeed(mult)
    set((s) => (s.replay ? { replay: { ...s.replay, speedMultiplier: clamped } } : s))
  },

  setReplayPlaying: (replayPlaying) => set({ replayPlaying }),

  stopReplay: async () => {
    await api.replayStop()
    set((s) => {
      const restore = s.preBlindDrillState
      const fallbackTicker =
        restore?.ticker ??
        s.panes.find((p) => !p.ticker.startsWith('MÃ ẨN'))?.ticker ??
        'HOSE:FPT'
      const fallbackIsVn =
        fallbackTicker.startsWith('HOSE:') ||
        fallbackTicker.startsWith('HNX:') ||
        fallbackTicker.startsWith('UPCOM:')
      return {
        replay: null,
        preBlindDrillState: null,
        panes: s.panes.map((p) => {
          if (restore && p.slotId === restore.slotId && p.ticker.startsWith('MÃ ẨN')) {
            return {
              ...p,
              ticker: restore.ticker,
              interval: restore.interval,
              showVnBands: restore.showVnBands,
            }
          }
          if (p.ticker.startsWith('MÃ ẨN')) {
            return { ...p, ticker: fallbackTicker, showVnBands: fallbackIsVn }
          }
          return p
        }),
        replaySelectingCut: false,
        replayPlaying: false,
        replaySteppedBar: null,
        replayStepEvent: null,
        replayResetNonce: s.replayResetNonce + 1,
        bottomDockTab: s.bottomDockTab === 'paper' ? 'real_portfolio' : s.bottomDockTab,
      }
    })
    void api.broadcastSyncEvent('sumi:sync_replay', { action: 'stop', snapshot: null })
    await Promise.all([
      get().refreshBroker(),
      get().refreshCompanionData(false),
      api
        .getDataStatus()
        .then((st) => {
          if (st) set({ dataStatus: st })
        })
        .catch(() => {}),
    ])
    void get().loadYumekoForActiveTicker()
    get().pushToast('info', 'Đã thoát Bar Replay — khôi phục dữ liệu đầy đủ & sổ lệnh Live nguyên vẹn')
  },

  saveCurrentReplaySession: async (name) => {
    const trimmed = name.trim()
    if (!trimmed) return
    try {
      const saved = await api.saveReplaySession(trimmed, get().replayBlindMode)
      set((s) => ({
        replaySessions: [saved, ...s.replaySessions.filter((r) => r.id !== saved.id)],
      }))
      get().pushToast('success', `Đã lưu phiên Bar Replay "${saved.name}" (kèm sổ lệnh luyện tập)`)
    } catch (err) {
      get().pushToast('error', String(err))
    }
  },


  resumeSavedReplaySession: async (id) => {
    try {
      const savedMeta = get().replaySessions.find((r) => r.id === id)
      const snap = await api.resumeReplaySession(id)
      const tracked = (snap.trackedIntervals ?? [snap.interval]) as IntervalKey[]
      const isVn =
        snap.ticker.startsWith('HOSE:') || snap.ticker.startsWith('HNX:') || snap.ticker.startsWith('UPCOM:')
      set((s) => {
        // Auto-configure 2v layout if the saved session tracked 2+ timeframes (e.g. `1h + 4h`)!
        let nextLayout = s.gridLayout
        let nextPanes = s.panes
        if (tracked.length >= 2) {
          nextLayout = s.gridLayout === '1' ? '2v' : s.gridLayout
          nextPanes = s.panes.map((p, idx) =>
            idx < tracked.length
              ? { ...p, ticker: snap.ticker, interval: tracked[idx], showVnBands: isVn }
              : p,
          )
        } else {
          nextPanes = s.panes.map((p) =>
            p.slotId === s.activeSlotId
              ? { ...p, ticker: snap.ticker, interval: snap.interval as IntervalKey, showVnBands: isVn }
              : p,
          )
        }
        return {
          gridLayout: nextLayout,
          panes: nextPanes,
          replay: snap,
          replayBlindMode: savedMeta?.blindMode ?? true,
          replaySelectingCut: false,
          replayPlaying: false,
          replaySteppedBar: null,
          replayStepEvent: null,
          replayResetNonce: s.replayResetNonce + 1,
          broker: snap.broker ?? s.broker,
        }
      })
      void api.broadcastSyncEvent('sumi:sync_replay', { action: 'start', snapshot: snap })
      get().pushToast(
        'success',
        `Đã khôi phục phiên "${savedMeta?.name ?? snap.ticker}" (${tracked.join(' + ')} · nến ${snap.cursorIndex + 1}/${snap.totalBars})`,
      )
    } catch (err) {
      get().pushToast('error', String(err))
    }
  },


  deleteSavedReplaySession: async (id) => {
    await api.deleteReplaySession(id)
    set((s) => ({ replaySessions: s.replaySessions.filter((r) => r.id !== id) }))
  },

  applyRemoteReplaySync: (payload) => {
    if (payload.action === 'stop' || !payload.snapshot) {
      set((s) => {
        const restore = s.preBlindDrillState
        const fallbackTicker =
          restore?.ticker ??
          s.panes.find((p) => !p.ticker.startsWith('MÃ ẨN'))?.ticker ??
          'HOSE:FPT'
        return {
          replay: null,
          preBlindDrillState: null,
          panes: s.panes.map((p) =>
            p.ticker.startsWith('MÃ ẨN')
              ? { ...p, ticker: fallbackTicker, showVnBands: fallbackTicker.startsWith('HOSE:') || fallbackTicker.startsWith('HNX:') || fallbackTicker.startsWith('UPCOM:') }
              : p,
          ),
          replaySelectingCut: false,
          replayPlaying: false,
          replaySteppedBar: null,
          replayStepEvent: null,
          replayResetNonce: s.replayResetNonce + 1,
          bottomDockTab: s.bottomDockTab === 'paper' ? 'real_portfolio' : s.bottomDockTab,
        }
      })
      return
    }
    const snap = payload.snapshot
    const barsMap: Record<string, OhlcvBar> = { ...(snap.steppedBarsByInterval ?? {}) }
    if (snap.steppedBar && !barsMap[snap.interval]) {
      barsMap[snap.interval] = snap.steppedBar
    }
    const isStep = payload.action === 'step' && Object.keys(barsMap).length > 0
    set((s) => ({
      replay: snap,
      replaySelectingCut: false,
      replayResetNonce: isStep ? s.replayResetNonce : s.replayResetNonce + 1,
      replayStepEvent: isStep
        ? { ticker: snap.ticker, barsByInterval: barsMap, nonce: (s.replayStepEvent?.nonce ?? 0) + 1 }
        : null,
      broker: snap.broker ?? s.broker,
    }))
  },

  // ─── Paper Broker ──────────────────────────────────────────────────────────

  refreshBroker: async () => {
    const state = get()
    const activePane = state.panes.find((p) => p.slotId === state.activeSlotId) ?? state.panes[0]
    if (activePane.ticker.startsWith('MÃ ẨN') && !state.replay?.active) return
    if (isSyntheticFormulaTicker(activePane.ticker)) {
      ++brokerRequestSeq
      return
    }
    const key = `${activePane.ticker.toUpperCase()}|${activePane.interval}`
    if (inFlightBrokerKey === key && inFlightBrokerPromise) {
      return inFlightBrokerPromise
    }
    inFlightBrokerKey = key
    const reqSeq = ++brokerRequestSeq
    const p = (async () => {
      try {
        const snap = await api.brokerGetState(activePane.ticker, activePane.interval)
        if (reqSeq === brokerRequestSeq) {
          set({ broker: snap })
        }
      } catch {
        // ignore if chart has no cached bars yet
      } finally {
        if (inFlightBrokerKey === key) {
          inFlightBrokerKey = null
          inFlightBrokerPromise = null
        }
      }
    })()
    inFlightBrokerPromise = p
    return p
  },

  setBrokerSnapshot: (broker) => set({ broker }),

  // ─── Wave 4: Compare (+), Fundamentals (DN01/TV) & Saved Screener Presets ──

  addCompareTicker: (rawTicker, slotId) => {
    const clean = rawTicker.trim().toUpperCase()
    if (!clean) return
    const targetSlot = slotId ?? get().activeSlotId
    const pane = get().panes.find((p) => p.slotId === targetSlot)
    const normalized =
      clean.includes(':') || /[/*+()-]/.test(clean) ? clean : `HOSE:${clean}`
    if (pane && normalized === pane.ticker.toUpperCase()) return
    set((s) => {
      const existing = s.compareTickersBySlot[targetSlot] ?? []
      if (existing.includes(normalized) || existing.length >= 6) return s
      return {
        compareTickersBySlot: {
          ...s.compareTickersBySlot,
          [targetSlot]: [...existing, normalized],
        },
        compareVersion: s.compareVersion + 1,
      }
    })
  },

  removeCompareTicker: (ticker, slotId) => {
    const targetSlot = slotId ?? get().activeSlotId
    const up = ticker.trim().toUpperCase()
    set((s) => {
      const existing = s.compareTickersBySlot[targetSlot] ?? []
      const next = existing.filter((t) => t.toUpperCase() !== up)
      return {
        compareTickersBySlot: { ...s.compareTickersBySlot, [targetSlot]: next },
        compareVersion: s.compareVersion + 1,
      }
    })
  },

  clearCompareTickers: (slotId) => {
    const targetSlot = slotId ?? get().activeSlotId
    set((s) => ({
      compareTickersBySlot: { ...s.compareTickersBySlot, [targetSlot]: [] },
      compareVersion: s.compareVersion + 1,
    }))
  },

  loadFundamentalsForTicker: async (ticker) => {
    const key = ticker.trim().toUpperCase()
    if (!key) return null
    try {
      const data = await api.getSymbolFundamentals(key, get().yumekoAsOf)
      setFundamentalsCache(key, data)
      set((s) => ({
        fundamentalsByTicker: { ...s.fundamentalsByTicker, [key]: data },
        fundamentalsVersion: s.fundamentalsVersion + 1,
      }))
      return data
    } catch {
      return null
    }
  },

  refreshSavedScreens: async () => {
    try {
      const screens = await api.listSavedScreens()
      set({ savedScreens: screens })
    } catch {
      // ignore
    }
  },

  saveScreenerPreset: async (name, filterJson, id) => {
    const trimmed = name.trim()
    if (!trimmed) return
    try {
      const rec = await api.saveScreen(trimmed, filterJson, id ?? null)
      set((s) => ({
        savedScreens: [rec, ...s.savedScreens.filter((x) => x.id !== rec.id)],
      }))
      get().pushToast('success', `Đã lưu bộ lọc "${rec.name}"`)
    } catch (err) {
      get().pushToast('error', `Lỗi lưu bộ lọc: ${String(err)}`)
    }
  },

  deleteScreenerPreset: async (id) => {
    try {
      await api.deleteScreen(id)
      set((s) => ({ savedScreens: s.savedScreens.filter((x) => x.id !== id) }))
      get().pushToast('info', 'Đã xóa bộ lọc đã lưu')
    } catch (err) {
      get().pushToast('error', String(err))
    }
  },

  createWatchlistWithSymbols: async (name, tickers) => {
    const trimmed = name.trim()
    if (!trimmed || tickers.length === 0) return
    const id = `wl_${Date.now()}`
    const unique = Array.from(new Set(tickers.map((t) => t.trim().toUpperCase()).filter(Boolean)))
    try {
      const created = await api.createWatchlist(id, trimmed)
      for (const tk of unique) {
        await api.addWatchlistSymbol(created.id, tk)
      }
      const populated: WatchlistGroup = { ...created, tickers: unique }
      set((s) => ({
        watchlists: [...s.watchlists, populated],
        activeWatchlistId: populated.id,
      }))
      void get().refreshWatchlistQuotes()
      get().pushToast('success', `Đã tạo danh mục "${trimmed}" (${unique.length} mã)`)
    } catch (err) {
      get().pushToast('error', `Lỗi tạo danh mục: ${String(err)}`)
    }
  },

  pushToast: (kind, message) => {
    const id = `toast_${Date.now()}_${Math.random().toString(36).slice(2, 6)}`
    set((s) => ({ toasts: [...s.toasts.slice(-3), { id, kind, message }] }))
    if (typeof window !== 'undefined' && typeof window.setTimeout === 'function') {
      window.setTimeout(() => get().dismissToast(id), 4200)
    }
  },

  dismissToast: (id) => set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) })),

  setSumiAgentOpen: (open) =>
    set((s) => {
      if (open) {
        return { sumiAgentOpen: true }
      }
      return {
        sumiAgentOpen: false,
        sumiAgentViewMode: 'drawer',
        rightPanelOpen: s.restoreRightPanelAfterAgent ? true : s.rightPanelOpen,
        restoreRightPanelAfterAgent: false,
      }
    }),
  toggleSumiAgentDrawer: () =>
    set((s) => {
      const nextOpen = !s.sumiAgentOpen
      if (nextOpen) {
        return { sumiAgentOpen: true }
      }
      return {
        sumiAgentOpen: false,
        sumiAgentViewMode: 'drawer',
        rightPanelOpen: s.restoreRightPanelAfterAgent ? true : s.rightPanelOpen,
        restoreRightPanelAfterAgent: false,
      }
    }),
  setSumiAgentViewMode: (sumiAgentViewMode) =>
    set({
      sumiAgentViewMode,
      sumiAgentOpen: true,
    }),
  toggleSumiAgentFullscreen: () =>
    set((s) => {
      if (!s.sumiAgentOpen) {
        return { sumiAgentOpen: true, sumiAgentViewMode: 'fullscreen' }
      }
      return {
        sumiAgentViewMode: s.sumiAgentViewMode === 'fullscreen' ? 'drawer' : 'fullscreen',
      }
    }),
  setSumiAgentOnboardingOpen: (sumiAgentOnboardingOpen) => set({ sumiAgentOnboardingOpen }),
  openSumiAgentOnboarding: () =>
    set({
      sumiAgentOpen: true,
      sumiAgentOnboardingOpen: true,
    }),
  setActiveCompanionSessionKey: (sessionKey) => {
    const clean = sessionKey.trim()
    const nextKey =
      clean.startsWith('copilot:') && !clean.toLowerCase().startsWith('blind:')
        ? clean
        : 'copilot:daily_companion'
    set({ activeCompanionSessionKey: nextKey })
  },
  setCompanionSessions: (companionSessions) => set({ companionSessions }),
  setSumiAgentWidth: (width) => {
    const { w } = currentViewportSize()
    const clamped = clampSumiAgentDrawerWidth(width, w)
    set({ sumiAgentWidth: clamped, sumiAgentPreWideWidth: null })
    const s = get()
    persistDeviceLayoutGeometry({
      companionLeftWidth: s.companionPrePresetSnapshot
        ? s.companionPrePresetSnapshot.leftWidth
        : s.companionLeftWidth,
      companionTopCardHeight: s.companionTopCardHeight,
      sumiAgentWidth: clamped,
      leftRailCollapsed: s.leftRailCollapsed,
    })
  },

  toggleSumiAgentWideReader: () => {
    const { w } = currentViewportSize()
    const s = get()
    const wideTarget = clampSumiAgentDrawerWidth(Math.round(w * 0.52), w)
    if (s.sumiAgentPreWideWidth !== null || s.sumiAgentWidth >= wideTarget - 16) {
      const restored = clampSumiAgentDrawerWidth(
        s.sumiAgentPreWideWidth ?? DEFAULT_SUMI_AGENT_WIDTH,
        w,
      )
      set({ sumiAgentWidth: restored, sumiAgentPreWideWidth: null, sumiAgentOpen: true })
    } else {
      set({
        sumiAgentPreWideWidth: s.sumiAgentWidth,
        sumiAgentWidth: wideTarget,
        sumiAgentOpen: true,
      })
    }
  },

  setLeftRailCollapsed: (leftRailCollapsed) => {
    set((s) => ({
      leftRailCollapsed,
      proZenMode: !leftRailCollapsed ? false : s.proZenMode,
      proZenRestoreSnapshot: !leftRailCollapsed ? null : s.proZenRestoreSnapshot,
    }))
    const s = get()
    persistDeviceLayoutGeometry({
      companionLeftWidth: s.companionPrePresetSnapshot
        ? s.companionPrePresetSnapshot.leftWidth
        : s.companionLeftWidth,
      companionTopCardHeight: s.companionTopCardHeight,
      sumiAgentWidth: s.sumiAgentPreWideWidth ?? s.sumiAgentWidth,
      leftRailCollapsed,
    })
  },

  // ─── Sumi v3.4.0 Personal Trading Coach & Daily Companion Actions ───────────
  setUiMode: (mode) => {
    writeCachedUiMode(mode)
    set((s) => ({
      uiMode: mode,
      activeSlotId: mode === 'companion' || mode === 'lab' ? 'pane-0' : s.activeSlotId,
      sumiAgentViewMode: s.sumiAgentViewMode === 'fullscreen' ? 'drawer' : s.sumiAgentViewMode,
    }))
    schedulePersistSettings(get())
  },

  setActiveLabTool: (activeLabTool) => {
    set((s) => ({
      activeLabTool,
      sumiAgentViewMode: s.sumiAgentViewMode === 'fullscreen' ? 'drawer' : s.sumiAgentViewMode,
    }))
    schedulePersistSettings(get())
  },

  openLabTool: (activeLabTool) => {
    writeCachedUiMode('lab')
    set({
      uiMode: 'lab',
      activeLabTool,
      activeSlotId: 'pane-0',
      proZenMode: false,
      proZenRestoreSnapshot: null,
      sumiAgentViewMode: 'drawer',
    })
    schedulePersistSettings(get())
  },

  submitQuickAskToSumiAgent: (prompt, openFullscreen) => {
    const clean = (prompt ?? '').trim()
    set((s) => ({
      sumiAgentOpen: true,
      sumiAgentViewMode: openFullscreen ? 'fullscreen' : s.sumiAgentViewMode,
      pendingAgentQuickPrompt: clean
        ? { prompt: clean, nonce: (s.pendingAgentQuickPrompt?.nonce ?? 0) + 1 }
        : s.pendingAgentQuickPrompt,
    }))
  },

  consumePendingAgentQuickPrompt: () => {
    const cur = get().pendingAgentQuickPrompt
    if (!cur) return null
    set({ pendingAgentQuickPrompt: null })
    return cur
  },

  upsertSymbolPlanNote: (input) => {
    const cleanTicker = normalizePlanNoteTickerKey(input.ticker)
    if (
      !cleanTicker ||
      cleanTicker.startsWith('MÃ ẨN') ||
      cleanTicker.startsWith('###') ||
      isSyntheticFormulaTicker(cleanTicker)
    ) {
      return
    }
    const stance: SymbolPlanNoteStance = VALID_PLAN_NOTE_STANCES.has(input.stance)
      ? input.stance
      : 'OBSERVE'
    const triggerPriceVnd = sanitizeNullablePositiveVnd(input.triggerPriceVnd)
    const stopLossVnd = sanitizeNullablePositiveVnd(input.stopLossVnd)
    const targetPriceVnd = sanitizeNullablePositiveVnd(input.targetPriceVnd)
    const noteVi = (input.noteVi ?? '').trim().slice(0, 280)
    const bare = cleanTicker.includes(':')
      ? (cleanTicker.split(':').pop() ?? cleanTicker)
      : cleanTicker

    set((s) => {
      const next: Record<string, SymbolPlanNoteV1> = {}
      for (const [k, v] of Object.entries(s.symbolPlanNotes)) {
        const kBare = k.includes(':') ? (k.split(':').pop() ?? k) : k
        if (kBare !== bare) {
          next[k] = v
        }
      }
      const nextTombs = { ...s.symbolPlanNoteTombstones }
      const tsNow =
        typeof input.updatedAtMs === 'number' && input.updatedAtMs > 0
          ? Math.round(input.updatedAtMs)
          : Date.now()
      if (noteVi || triggerPriceVnd !== null || stopLossVnd !== null || targetPriceVnd !== null) {
        delete nextTombs[bare]
        next[cleanTicker] = {
          ticker: cleanTicker,
          stance,
          triggerPriceVnd,
          stopLossVnd,
          targetPriceVnd,
          noteVi,
          updatedAtMs: tsNow,
        }
      } else {
        nextTombs[bare] = tsNow
      }
      return {
        symbolPlanNotes: next,
        symbolPlanNoteTombstones: sanitizeSymbolPlanNoteTombstonesMap(nextTombs),
      }
    })
    schedulePersistSettings(get())
  },

  deleteSymbolPlanNote: (ticker) => {
    const clean = normalizePlanNoteTickerKey(ticker)
    if (!clean) return
    const bare = clean.includes(':') ? (clean.split(':').pop() ?? clean) : clean
    const delTs = Date.now()
    set((s) => {
      const next: Record<string, SymbolPlanNoteV1> = {}
      let newestNoteTs = 0
      for (const [k, v] of Object.entries(s.symbolPlanNotes)) {
        const kBare = k.includes(':') ? (k.split(':').pop() ?? k) : k
        if (kBare !== bare) {
          next[k] = v
        } else if (v.updatedAtMs > newestNoteTs) {
          newestNoteTs = v.updatedAtMs
        }
      }
      const nextTombs = {
        ...s.symbolPlanNoteTombstones,
        [bare]: Math.max(delTs, newestNoteTs + 1),
      }
      return {
        symbolPlanNotes: next,
        symbolPlanNoteTombstones: sanitizeSymbolPlanNoteTombstonesMap(nextTombs),
      }
    })
    schedulePersistSettings(get())
  },

  setCompanionCard: (card) =>
    set((s) => ({
      companionCard: normalizeCompanionFocusCard(card),
      companionCardExpanded: true,
      sumiAgentViewMode: s.sumiAgentViewMode === 'fullscreen' ? 'drawer' : s.sumiAgentViewMode,
    })),

  setCompanionCardExpanded: (companionCardExpanded) =>
    set({
      companionCardExpanded,
    }),

  setCompanionLeftWidth: (width) => {
    const { w } = currentViewportSize()
    const clamped = width === null ? null : clampCompanionLeftWidth(width, w)
    set({
      companionLeftWidth: clamped,
      companionPreset: 'balanced',
      companionPrePresetSnapshot: null,
    })
    const s = get()
    persistDeviceLayoutGeometry({
      companionLeftWidth: clamped,
      companionTopCardHeight: s.companionTopCardHeight,
      sumiAgentWidth: s.sumiAgentPreWideWidth ?? s.sumiAgentWidth,
      leftRailCollapsed: s.leftRailCollapsed,
    })
  },

  resetCompanionLeftWidth: () => {
    set({
      companionLeftWidth: null,
      companionPreset: 'balanced',
      companionPrePresetSnapshot: null,
    })
    const s = get()
    persistDeviceLayoutGeometry({
      companionLeftWidth: null,
      companionTopCardHeight: s.companionTopCardHeight,
      sumiAgentWidth: s.sumiAgentPreWideWidth ?? s.sumiAgentWidth,
      leftRailCollapsed: s.leftRailCollapsed,
    })
  },

  setCompanionTopCardHeight: (height) => {
    const { h } = currentViewportSize()
    const clamped = clampCompanionTopCardHeight(height, Math.max(240, h - 38))
    set({ companionTopCardHeight: clamped })
    const s = get()
    persistDeviceLayoutGeometry({
      companionLeftWidth: s.companionPrePresetSnapshot
        ? s.companionPrePresetSnapshot.leftWidth
        : s.companionLeftWidth,
      companionTopCardHeight: clamped,
      sumiAgentWidth: s.sumiAgentPreWideWidth ?? s.sumiAgentWidth,
      leftRailCollapsed: s.leftRailCollapsed,
    })
  },

  resetCompanionTopCardHeight: () => {
    set({ companionTopCardHeight: DEFAULT_COMPANION_TOP_CARD_HEIGHT, companionCardExpanded: true })
    const s = get()
    persistDeviceLayoutGeometry({
      companionLeftWidth: s.companionPrePresetSnapshot
        ? s.companionPrePresetSnapshot.leftWidth
        : s.companionLeftWidth,
      companionTopCardHeight: DEFAULT_COMPANION_TOP_CARD_HEIGHT,
      sumiAgentWidth: s.sumiAgentPreWideWidth ?? s.sumiAgentWidth,
      leftRailCollapsed: s.leftRailCollapsed,
    })
  },

  setCompanionPreset: (preset) => {
    const { w } = currentViewportSize()
    const s = get()
    if (preset === 'balanced') {
      const snap = s.companionPrePresetSnapshot
      const restoredLeft =
        snap !== null
          ? snap.leftWidth === null
            ? null
            : clampCompanionLeftWidth(snap.leftWidth, w)
          : s.companionPreset === 'focus_ai'
            ? null
            : s.companionLeftWidth
      set({
        companionPreset: 'balanced',
        companionCardExpanded: snap ? snap.cardExpanded : true,
        companionLeftWidth: restoredLeft,
        companionTopCardHeight: snap ? snap.topCardHeight : s.companionTopCardHeight,
        companionPrePresetSnapshot: null,
      })
      return
    }
    if (preset === 'focus_ai') {
      const wideTarget = clampSumiAgentDrawerWidth(Math.round(w * 0.52), w)
      set({
        sumiAgentOpen: true,
        sumiAgentViewMode: 'fullscreen',
        sumiAgentPreWideWidth: s.sumiAgentPreWideWidth ?? s.sumiAgentWidth,
        sumiAgentWidth: wideTarget,
      })
      return
    }
    // zen_chart
    const snap =
      s.companionPreset === 'balanced'
        ? {
            leftWidth: s.companionLeftWidth,
            topCardHeight: s.companionTopCardHeight,
            cardExpanded: s.companionCardExpanded,
          }
        : s.companionPrePresetSnapshot
    set({
      companionPreset: 'zen_chart',
      companionPrePresetSnapshot: snap,
      sumiAgentOpen: false,
      sumiAgentViewMode: 'drawer',
    })
  },

  toggleCompanionFocusAi: () => {
    const { w } = currentViewportSize()
    const s = get()
    const wideTarget = clampSumiAgentDrawerWidth(Math.round(w * 0.52), w)
    if (!s.sumiAgentOpen) {
      set({
        sumiAgentOpen: true,
        sumiAgentViewMode: 'fullscreen',
        sumiAgentPreWideWidth: s.sumiAgentWidth,
        sumiAgentWidth: wideTarget,
      })
      return
    }
    if (s.sumiAgentViewMode !== 'fullscreen') {
      set({ sumiAgentViewMode: 'fullscreen' })
      return
    }
    if (s.sumiAgentPreWideWidth !== null && s.uiMode !== 'pro') {
      const restored = clampSumiAgentDrawerWidth(
        s.sumiAgentPreWideWidth ?? DEFAULT_SUMI_AGENT_WIDTH,
        w,
      )
      set({
        sumiAgentOpen: false,
        sumiAgentViewMode: 'drawer',
        sumiAgentWidth: restored,
        sumiAgentPreWideWidth: null,
      })
      return
    }
    const restored =
      s.sumiAgentPreWideWidth !== null
        ? clampSumiAgentDrawerWidth(s.sumiAgentPreWideWidth, w)
        : s.sumiAgentWidth
    set({
      sumiAgentViewMode: 'drawer',
      sumiAgentWidth: restored,
      sumiAgentPreWideWidth: null,
    })
  },

  toggleZenChartMode: () => {
    const s = get()
    if (s.uiMode === 'companion') {
      s.setCompanionPreset(s.companionPreset === 'zen_chart' ? 'balanced' : 'zen_chart')
      return
    }
    if (s.proZenMode) {
      const snap = s.proZenRestoreSnapshot
      set({
        proZenMode: false,
        proZenRestoreSnapshot: null,
        leftRailCollapsed: snap ? snap.leftRailCollapsed : false,
        bottomDockOpen: snap ? snap.bottomDockOpen : true,
        rightPanelOpen: snap ? snap.rightPanelOpen : true,
        sumiAgentOpen: snap ? snap.sumiAgentOpen : false,
      })
    } else {
      set({
        proZenMode: true,
        proZenRestoreSnapshot: {
          leftRailCollapsed: s.leftRailCollapsed,
          bottomDockOpen: s.bottomDockOpen,
          rightPanelOpen: s.rightPanelOpen,
          sumiAgentOpen: s.sumiAgentOpen,
        },
        leftRailCollapsed: true,
        bottomDockOpen: false,
        rightPanelOpen: false,
        sumiAgentOpen: false,
        sumiAgentViewMode: 'drawer',
      })
    }
  },

  clampGeometryToViewport: (viewportW, viewportH) => {
    set((s) => ({
      companionLeftWidth:
        s.companionLeftWidth === null
          ? null
          : clampCompanionLeftWidth(s.companionLeftWidth, viewportW),
      companionTopCardHeight: clampCompanionTopCardHeight(
        s.companionTopCardHeight,
        Math.max(240, viewportH - 38),
      ),
      sumiAgentWidth: clampSumiAgentDrawerWidth(s.sumiAgentWidth, viewportW),
    }))
  },

  setHelpGuideModalOpen: (open, guideId) =>
    set((s) => ({
      helpGuideModalOpen: open,
      activeGuideId: guideId ?? s.activeGuideId,
    })),

  setCompanionChatMessages: (updater) =>
    set((s) => ({
      companionChatMessages:
        typeof updater === 'function' ? updater(s.companionChatMessages) : updater,
    })),

  refreshCompanionData: async (dispatchDueNotifications = false) => {
    try {
      const stateNow = get()
      if (!stateNow.realPortfolioOverview) {
        set({ companionHydrating: true })
      }
      const asOf = api.resolveReplayClampedCompanionAsOf(stateNow.yumekoAsOf, stateNow.replay)
      let pfOk = false
      let routineOk = false
      const pfPromise = api
        .companionGetRealPortfolioShield(asOf)
        .then((pf) => {
          pfOk = true
          set((s) => ({
            realPortfolioOverview: pf,
            companionHydrating: false,
            bottomDockTab:
              !s.userPickedDockTab && s.bottomDockTab === 'paper' && pf.shield.synced
                ? 'real_portfolio'
                : s.bottomDockTab,
            userActualCapitalVnd:
              s.userActualCapitalVnd !== null
                ? s.userActualCapitalVnd
                : pf.shield.synced && pf.shield.navVnd > 0
                  ? Math.round(pf.shield.navVnd)
                  : null,
          }))
          return pf
        })
        .catch(() => {
          set({ companionHydrating: false })
          return null
        })
      const forensicsPromise = api
        .companionGetForensicsReport({ asOf })
        .then((forensics) => {
          set({ personalForensics: forensics })
          return forensics
        })
        .catch(() => null)
      const routinePromise = api
        .companionGetRoutineStatus({
          dispatchDueNotifications,
        })
        .then((v) => {
          routineOk = true
          return v
        })
        .catch(() => null)
      const weeklyPlanPromise = api
        .companionGetWeeklyScenarioPlan(asOf)
        .catch(() => null)

      const [pf, forensics, routine, weeklyPlan] = await Promise.all([
        pfPromise,
        forensicsPromise,
        routinePromise,
        weeklyPlanPromise,
      ])
      set((s) => {
        let mergedRoutine = routine ?? s.companionRoutineStatus
        if (routine) {
          for (const rem of routine.dueReminders ?? []) {
            dismissedDueReminderIds.delete(rem.reminderId)
          }
          const prevUnacknowledged = (s.companionRoutineStatus?.dueReminders ?? []).filter(
            (prev) =>
              !dismissedDueReminderIds.has(prev.reminderId) &&
              !(routine.dueReminders ?? []).some((cur) => cur.reminderId === prev.reminderId),
          )
          if (prevUnacknowledged.length > 0) {
            mergedRoutine = {
              ...routine,
              dueReminders: [...(routine.dueReminders ?? []), ...prevUnacknowledged],
            }
          }
        }
        return {
          realPortfolioOverview: pf ?? s.realPortfolioOverview,
          personalForensics: forensics ?? s.personalForensics,
          companionRoutineStatus: mergedRoutine,
          companionWeeklyPlan: weeklyPlan ?? null,
          companionHydrating: false,
          bottomDockTab:
            !s.userPickedDockTab && s.bottomDockTab === 'paper' && pf?.shield.synced
              ? 'real_portfolio'
              : s.bottomDockTab,
          userActualCapitalVnd:
            s.userActualCapitalVnd !== null
              ? s.userActualCapitalVnd
              : pf?.shield.synced && pf.shield.navVnd > 0
                ? Math.round(pf.shield.navVnd)
                : null,
        }
      })
      const cur = get()
      const blindUnrevealed = Boolean(
        cur.replay?.active && cur.replay.blindDrill?.enabled && !cur.replay.blindDrill.revealed,
      )
      const hasBlockingModal = Boolean(
        cur.symbolSearchOpen ||
          cur.commandPaletteOpen ||
          cur.helpGuideModalOpen ||
          cur.indicatorsModalOpen ||
          cur.editingIndicator ||
          cur.tradePlannerOpen ||
          cur.debriefModalOpen,
      )
      const activeDueList = cur.companionRoutineStatus?.dueReminders ?? []
      if (!blindUnrevealed && activeDueList.length > 0) {
        for (const rem of activeDueList) {
          const dedupeKey = `${rem.reminderId}:${rem.scheduledEpochMs}`
          if (!announcedDueReminderKeys.has(dedupeKey) && !hasBlockingModal) {
            announcedDueReminderKeys.add(dedupeKey)
            const timeShort = rem.scheduledAtIct.slice(11, 16) || rem.scheduledAtIct
            cur.pushToast('warning', `⏰ Lịch nhắc đến hạn (${timeShort}): ${rem.title}`)
          }
        }
      }
      return pfOk && routineOk
    } catch {
      // ignore transient companion load errors
      return false
    }
  },

  dismissDueCompanionReminder: async (reminderId) => {
    const cleanId = reminderId.trim()
    if (!cleanId) return
    dismissedDueReminderIds.add(cleanId)
    set((s) => ({
      companionRoutineStatus: s.companionRoutineStatus
        ? {
            ...s.companionRoutineStatus,
            dueReminders: s.companionRoutineStatus.dueReminders.filter(
              (r) => r.reminderId !== cleanId,
            ),
          }
        : null,
    }))
    try {
      await api.companionDismissReminder(cleanId)
      await get().refreshCompanionData(false)
    } catch {
      // ignore transient IPC error
    }
  },

  maybeRunPostAtcPersonalFillSync: async () => {
    const st = get()
    if (st.dataStatus?.offlineMode || st.syncingRealPortfolio) return false
    if (st.replay?.active) return false
    const hasPersonalRead = Boolean(
      st.realPortfolioOverview?.doraemiConnected && st.realPortfolioOverview?.hasPersonalReadScope,
    )
    if (!hasPersonalRead) return false
    const routine = st.companionRoutineStatus
    const parsedRoutineMs = routine?.nowIctIso ? Date.parse(routine.nowIctIso) : Number.NaN
    const refNowMs = Number.isFinite(parsedRoutineMs) ? parsedRoutineMs : Date.now()
    const targetCompletedYmd =
      routine?.phaseCode === 'post_close_1510' &&
      routine.tradingDate &&
      isVnExchangeTradingDayYmd(routine.tradingDate)
        ? routine.tradingDate
        : lastCompletedVnEodSessionYmd(refNowMs)
    if (st.lastPostAtcPersonalSyncDate && st.lastPostAtcPersonalSyncDate >= targetCompletedYmd) {
      return false
    }

    set({ syncingRealPortfolio: true })
    try {
      await api.companionSyncRealPortfolio({
        forceFull: false,
        backfillCandles: false,
      })
      const refreshedOk = await get().refreshCompanionData(false)
      if (!refreshedOk) {
        return false
      }
      set({ lastPostAtcPersonalSyncDate: targetCompletedYmd })
      const afterChk = get().companionRoutineStatus?.checklist
      if (afterChk && afterChk.todayNewFillsCount > 0 && !afterChk.eod5sChoice) {
        set({ companionCard: 'plan' })
        get().pushToast(
          'info',
          `⚡ Phát hiện ${afterChk.todayNewFillsCount} lệnh khớp mới hôm nay — mời bạn chọn thẻ Phản tư 5 giây (A/B/C)!`,
        )
      }
      return true
    } catch {
      return false
    } finally {
      set({ syncingRealPortfolio: false })
    }
  },

  maybeRunAutonomousPostAtcSettle: async (reason) => {
    const st = get()
    const isBlindDrillUnrevealed = Boolean(
      st.replay?.active && st.replay.blindDrill?.enabled && !st.replay.blindDrill.revealed,
    )
    if (
      autonomousPostAtcSettleInFlight ||
      st.dataStatus?.offlineMode ||
      st.replay?.active ||
      isBlindDrillUnrevealed ||
      st.syncingEod
    ) {
      return false
    }

    autonomousPostAtcSettleInFlight = true
    try {
      const nowMs = Date.now()
      // 1. Trigger `< 150ms` rolling 7-day `auto_daily` Dual-DB local backup check on startup & hourly
      if (
        reason === 'startup' ||
        nowMs - get().lastAutoDailyBackupCheckAtMs >= 3_600_000
      ) {
        set({ lastAutoDailyBackupCheckAtMs: nowMs })
        void api
          .backupMaybeRunAutoDaily()
          .then((snap) => {
            if (snap) {
              void get().refreshBackupSnapshots()
            }
          })
          .catch(() => {})
      }

      // 2. Reconcile any lingering weekend/pre-open live quote flags
      set((s) => ({
        quotesMap: reconcileQuotesMapWithVnSessionClock(s.quotesMap),
      }))

      // 3. Settle full VN EOD universe once per completed EOD session (`>= 15:10 ICT`) when stale
      let ds = get().dataStatus
      if (!ds) {
        ds = await api.getDataStatus().catch(() => null)
        if (ds) set({ dataStatus: ds })
      }
      if (!ds || ds.offlineMode) return false

      const targetCompletedYmd = lastCompletedVnEodSessionYmd(Date.now())
      const staleCount = ds.freshness?.staleSeries ?? 0
      const vniLatest = ds.vnindexLatestDate ?? ds.freshness?.newestCachedDate ?? ''
      const needsEodSettle =
        get().lastAutonomousEodSettleDate !== targetCompletedYmd &&
        (staleCount > 0 || vniLatest < targetCompletedYmd)

      let didSettle = false
      if (needsEodSettle && !get().syncingEod && !get().replay?.active) {
        set({ lastAutonomousEodSettleDate: targetCompletedYmd })
        await get().syncUniverseEod('ALL_VN', 1500)
        const afterDs = get().dataStatus
        const afterVni = afterDs?.vnindexLatestDate ?? afterDs?.freshness?.newestCachedDate ?? ''
        if ((afterDs?.freshness?.staleSeries ?? 0) > 0 && afterVni < targetCompletedYmd) {
          // Allow retry on a subsequent tick if network was transiently unreachable
          set({ lastAutonomousEodSettleDate: null })
        } else {
          didSettle = true
        }
      }

      // 4. Also catch up post-ATC portfolio fills (including Friday fills when opened on Saturday!)
      void get().maybeRunPostAtcPersonalFillSync()
      return didSettle
    } finally {
      autonomousPostAtcSettleInFlight = false
    }
  },

  completeDojoPracticeSession: async () => {
    try {
      await api.companionRecordChecklistAction({ actionStep: 'dojo_done' })
      await get().refreshCompanionData(false)
    } catch {
      // ignore transient IPC error
    }
  },

  syncRealPortfolioNow: async (forceFull = false) => {
    if (get().syncingRealPortfolio) return
    set({ syncingRealPortfolio: true })
    try {
      const summary = await api.companionSyncRealPortfolio({
        forceFull,
        backfillCandles: true,
      })
      await get().refreshCompanionData(false)
      get().pushToast(
        'success',
        `Đã đồng bộ Read-Only danh mục (${summary.openHoldingsCount} mã · ${summary.totalTransactionsStored} giao dịch 2021–2026)!`,
      )
    } catch (err) {
      get().pushToast('error', `Đồng bộ Danh mục lỗi: ${String(err)}`)
    } finally {
      set({ syncingRealPortfolio: false })
    }
  },

  inspectRealCampaignOnChart: (campaign) => {
    if (!campaign) {
      set({ inspectedRealCampaign: null })
      return
    }
    const slot = get().activeSlotId
    const tk = campaign.canonicalTicker || `HOSE:${campaign.symbol}`
    set((s) => ({
      yumekoAsOf: null,
      bottomDockMaximized: false,
      bottomDockFullTableMode: false,
      sumiAgentViewMode: s.sumiAgentViewMode === 'fullscreen' ? 'drawer' : s.sumiAgentViewMode,
      inspectedAutonomousCampaign: null,
      inspectedRealCampaign: campaign,
      panes: s.panes.map((p) =>
        p.slotId === slot || (s.uiMode === 'companion' && p.slotId === 'pane-0')
          ? {
              ...p,
              ticker: tk,
              interval: '1D',
              showVnBands: resolveEffectiveShowVnBands('1D', tk, p.vnBandsMode, p.showVnBands),
            }
          : p,
      ),
      scrollToTimestampCmd: {
        slotId: s.uiMode === 'companion' ? 'pane-0' : slot,
        timestampMs: campaign.entryTimestampMs,
        ticker: tk,
        requiredHistoryBars: 1800,
        nonce: (s.scrollToTimestampCmd?.nonce ?? 0) + 1,
      },
    }))
    void get().refreshBroker()
    void get().loadYumekoForActiveTicker()
  },

  startRealCampaignDojoReplay: async (canonicalTicker, entryDate) => {
    try {
      const slot = get().uiMode !== 'pro' ? 'pane-0' : get().activeSlotId
      const curPane = get().panes.find((p) => p.slotId === slot) ?? get().panes[0]
      const savedOrigin =
        curPane && !curPane.ticker.startsWith('MÃ ẨN')
          ? {
              slotId: curPane.slotId,
              ticker: curPane.ticker,
              interval: curPane.interval,
              showVnBands: curPane.showVnBands,
            }
          : get().preBlindDrillState
      const parsedMs = Date.parse(`${entryDate}T00:00:00Z`)
      const anchorMs = Number.isFinite(parsedMs) ? parsedMs : Date.now() - 180 * 86_400_000
      const snap = await api.replayStartCampaignBlindDrill(canonicalTicker, anchorMs, true, '1D')
      set((s) => ({
        activeSlotId: slot,
        inspectedAutonomousCampaign: null,
        inspectedRealCampaign: null,
        bottomDockMaximized: false,
        bottomDockFullTableMode: false,
        sumiAgentViewMode: 'drawer',
        preBlindDrillState: savedOrigin ?? s.preBlindDrillState,
        panes: s.panes.map((p) =>
          p.slotId === slot
            ? { ...p, ticker: snap.ticker, interval: '1D', showVnBands: false }
            : p,
        ),
        replay: snap,
        replayBlindMode: true,
        replaySelectingCut: false,
        replayPlaying: false,
        replaySteppedBar: null,
        replayStepEvent: null,
        replayResetNonce: s.replayResetNonce + 1,
        broker: snap.broker ?? s.broker,
      }))
      get().pushToast(
        'success',
        `🥋 Đã mở Phòng Tập Mù Dojo (${snap.ticker} · Chuẩn hóa 100.00 — 0% lộ mã gốc)! Hoàn tất & Lật Mở Đề để ghi nhận tiến độ Dojo.`,
      )
    } catch (err) {
      get().pushToast('error', `Không thể mở Dojo Replay: ${String(err)}`)
    }
  },
}))
