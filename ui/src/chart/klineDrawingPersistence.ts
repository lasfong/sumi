import type { KLineData, Overlay, OverlayCreate } from 'klinecharts'
import type {
  AutonomousCampaignDto,
  AutonomousJournalRowDto,
  BacktestChartOverlayState,
  IntervalKey,
  MagnetMode,
  PriceAlertRecord,
  RealHoldingShieldItemDto,
  RealTradeCampaignDto,
  SavedDrawingRecord,
  SymbolPlanNoteStance,
  SymbolPlanNoteV1,
  WeeklyScenarioPlanV1,
} from '../types/market'
import { formatPlanPriceLabel, isVietnamTicker, isVn30FuturesTicker } from '../utils/vnMarket'
import { resolveLiveCampaignAdjScale } from './overlays/autonomousCampaignOverlayPlan'

export type DrawingLineStyleKind = 'solid' | 'dashed' | 'dotted'

export interface SelectedDrawingState {
  id: string
  name: string
  color: string
  size: number
  lineStyle: DrawingLineStyleKind
  lock: boolean
  text?: string
}

export type ChartTimezoneMode = 'auto' | 'Asia/Ho_Chi_Minh' | 'Etc/UTC'

export type UndoEntry =
  | { kind: 'created'; record: SavedDrawingRecord }
  | { kind: 'deleted'; record: SavedDrawingRecord }
  | { kind: 'modified'; before: SavedDrawingRecord; after: SavedDrawingRecord }

export const SUMI_DRAWING_UNDO_EVENT = 'sumi:drawing-undo'
export const SUMI_DRAWING_REDO_EVENT = 'sumi:drawing-redo'

export const MULTI_PANE_INTERVALS: IntervalKey[] = ['15m', '1h', '4h', '1D', '1W']

export const FULL_HISTORY_DAILY_BAR_LIMIT = 6500
export const DEFAULT_INTRADAY_BAR_LIMIT = 1000

export function resolveInitialBarLimitForInterval(interval: IntervalKey | string): number {
  return interval === '1D' || interval === '1W' || interval === '1M'
    ? FULL_HISTORY_DAILY_BAR_LIMIT
    : DEFAULT_INTRADAY_BAR_LIMIT
}

export function resolveEffectiveTimezone(
  mode: ChartTimezoneMode,
  ticker: string,
  symbolTimezone?: string | null,
): string {
  if (mode === 'Asia/Ho_Chi_Minh' || mode === 'Etc/UTC') return mode
  const isVn = ticker.startsWith('HOSE:') || ticker.startsWith('HNX:') || ticker.startsWith('UPCOM:')
  if (symbolTimezone && symbolTimezone.includes('/')) {
    return symbolTimezone
  }
  return isVn ? 'Asia/Ho_Chi_Minh' : 'Etc/UTC'
}

export function guessPrecision(
  ticker: string,
  cachedPricePrecision?: number | null,
): { pricePrecision: number; volumePrecision: number } {
  const upper = ticker.toUpperCase()
  const isCrypto =
    upper.startsWith('BINANCE:') || upper.startsWith('OKX:') || upper.startsWith('BYBIT:')
  if (typeof cachedPricePrecision === 'number' && Number.isFinite(cachedPricePrecision)) {
    return { pricePrecision: cachedPricePrecision, volumePrecision: isCrypto ? 4 : 0 }
  }
  if (
    upper.startsWith('HOSE:VNINDEX') ||
    upper.startsWith('HOSE:VN30') ||
    upper.startsWith('HNX:HNX')
  ) {
    return { pricePrecision: 2, volumePrecision: 0 }
  }
  if (upper.includes('VN30F')) {
    return { pricePrecision: 1, volumePrecision: 0 }
  }
  if (
    upper.startsWith('HOSE:') ||
    upper.startsWith('HNX:') ||
    upper.startsWith('UPCOM:') ||
    upper.endsWith('USDVND')
  ) {
    return { pricePrecision: 0, volumePrecision: 0 }
  }
  if (/(EURUSD|GBPUSD|AUDUSD|NZDUSD|USDCAD|USDCHF)/.test(upper)) {
    return { pricePrecision: 5, volumePrecision: 0 }
  }
  if (/(XRP|ADA|DOGE|TRX|SEI|ARB)/.test(upper)) {
    return { pricePrecision: 4, volumePrecision: 4 }
  }
  if (isCrypto) {
    return { pricePrecision: 2, volumePrecision: 4 }
  }
  return { pricePrecision: 2, volumePrecision: 0 }
}

export type CanonicalDrawingAdjustment = 'splits' | 'none'

/**
 * Normalizes any chart adjustment representation (`'splits'`, `'unadjusted'`, `'none'`, `'raw'`, `null`, `undefined`)
 * into canonical `'splits' | 'none'`. Legacy records without `drawnAdjustment` default to `'splits'`
 * because Sumi opens charts in split-adjusted (`ADJ`) mode by default.
 */
export function normalizeDrawingAdjustment(
  adj: string | null | undefined,
): CanonicalDrawingAdjustment {
  if (!adj) return 'splits'
  const low = adj.trim().toLowerCase()
  if (low === 'none' || low === 'unadjusted' || low === 'raw') return 'none'
  return 'splits'
}

export function extractRecordDrawnAdjustment(
  rec: Pick<SavedDrawingRecord, 'styles' | 'extendData'> & { drawnAdjustment?: unknown },
): CanonicalDrawingAdjustment {
  if (typeof rec.drawnAdjustment === 'string') {
    return normalizeDrawingAdjustment(rec.drawnAdjustment)
  }
  if (rec.styles && typeof rec.styles === 'object') {
    const fromStyles = (rec.styles as Record<string, unknown>).drawnAdjustment
    if (typeof fromStyles === 'string') {
      return normalizeDrawingAdjustment(fromStyles)
    }
  }
  if (rec.extendData && typeof rec.extendData === 'object' && !Array.isArray(rec.extendData)) {
    const fromExt = (rec.extendData as Record<string, unknown>).drawnAdjustment
    if (typeof fromExt === 'string') {
      return normalizeDrawingAdjustment(fromExt)
    }
  }
  return 'splits'
}

export function computeMinOppositeAdjustmentDrawingTimestamp(
  records: ReadonlyArray<
    Pick<SavedDrawingRecord, 'paneId' | 'points' | 'styles' | 'extendData'> & {
      drawnAdjustment?: unknown
    }
  >,
  targetAdjustment: string | null | undefined,
): number {
  const targetNorm = normalizeDrawingAdjustment(targetAdjustment)
  let minTs = Number.POSITIVE_INFINITY
  for (const rec of records) {
    if ((rec.paneId || 'candle_pane') !== 'candle_pane') continue
    if (extractRecordDrawnAdjustment(rec) === targetNorm) continue
    for (const pt of rec.points) {
      if (typeof pt.timestamp === 'number' && Number.isFinite(pt.timestamp) && pt.timestamp > 0) {
        if (pt.timestamp < minTs) {
          minTs = pt.timestamp
        }
      }
    }
  }
  return minTs
}

export function needsDeepDrawingAdjustmentPairFetch(params: {
  records: ReadonlyArray<
    Pick<SavedDrawingRecord, 'paneId' | 'points' | 'styles' | 'extendData'> & {
      drawnAdjustment?: unknown
    }
  >
  targetAdjustment: string | null | undefined
  adjBars: ReadonlyArray<Pick<KLineData, 'timestamp'>> | null | undefined
  rawBars: ReadonlyArray<Pick<KLineData, 'timestamp'>> | null | undefined
}): {
  needsFetch: boolean
  needsAdjFetch: boolean
  needsRawFetch: boolean
  minDrawingTs: number
} {
  const targetNorm = normalizeDrawingAdjustment(params.targetAdjustment)
  const minDrawingTs = computeMinOppositeAdjustmentDrawingTimestamp(
    params.records,
    targetNorm,
  )
  const hasOppositeRecord = params.records.some(
    (r) =>
      (r.paneId || 'candle_pane') === 'candle_pane' &&
      extractRecordDrawnAdjustment(r) !== targetNorm,
  )
  if (!hasOppositeRecord) {
    return { needsFetch: false, needsAdjFetch: false, needsRawFetch: false, minDrawingTs }
  }
  const adjIncomplete =
    !params.adjBars ||
    params.adjBars.length === 0 ||
    (Number.isFinite(minDrawingTs) &&
      (params.adjBars[0]?.timestamp ?? Number.POSITIVE_INFINITY) > minDrawingTs)
  const rawIncomplete =
    !params.rawBars ||
    params.rawBars.length === 0 ||
    (Number.isFinite(minDrawingTs) &&
      (params.rawBars[0]?.timestamp ?? Number.POSITIVE_INFINITY) > minDrawingTs)
  return {
    needsFetch: adjIncomplete || rawIncomplete,
    needsAdjFetch: adjIncomplete,
    needsRawFetch: rawIncomplete,
    minDrawingTs,
  }
}

function snapBarIndexByTimestamp<T extends { timestamp: number }>(
  bars: ReadonlyArray<T>,
  tsMs: number,
): number {
  let lo = 0
  let hi = bars.length - 1
  while (lo < hi) {
    const mid = (lo + hi) >> 1
    if (bars[mid]!.timestamp < tsMs) {
      lo = mid + 1
    } else {
      hi = mid
    }
  }
  const candPrev = lo > 0 ? lo - 1 : lo
  return Math.abs(bars[candPrev]!.timestamp - tsMs) <= Math.abs(bars[lo]!.timestamp - tsMs)
    ? candPrev
    : lo
}

export function resolveSplitRatioAtTimestamp(
  tsMs: number,
  adjBars: ReadonlyArray<Pick<KLineData, 'timestamp' | 'close'>> | null | undefined,
  rawBars: ReadonlyArray<Pick<KLineData, 'timestamp' | 'close'>> | null | undefined,
): number | null {
  if (!adjBars || !rawBars || adjBars.length === 0 || rawBars.length === 0) return null
  if (!Number.isFinite(tsMs) || tsMs <= 0) return null
  const aBar = adjBars[snapBarIndexByTimestamp(adjBars, tsMs)]
  if (!aBar || typeof aBar.close !== 'number' || !Number.isFinite(aBar.close) || aBar.close <= 0) {
    return null
  }
  const rBar = rawBars[snapBarIndexByTimestamp(rawBars, aBar.timestamp)]
  if (!rBar || typeof rBar.close !== 'number' || !Number.isFinite(rBar.close) || rBar.close <= 0) {
    return null
  }
  if (Math.abs(rBar.timestamp - aBar.timestamp) > 7 * 86_400_000) {
    return null
  }
  const ratio = aBar.close / rBar.close
  return Number.isFinite(ratio) && ratio > 0 ? ratio : null
}

/**
 * Rescales `candle_pane` user drawing control points across `[ADJ] ('splits') <-> [RAW] ('none')`
 * using the exact contemporaneous `adjBar.close / rawBar.close` split ratio at each anchor `point.timestamp`.
 * Sub-pane indicator drawings (`paneId !== 'candle_pane'`, e.g. `RSI` / `MACD`) are strictly preserved untouched.
 */
export function rescaleDrawingPointsForAdjustment(
  rec: Pick<SavedDrawingRecord, 'paneId' | 'points' | 'styles' | 'extendData' | 'updatedAtMs'> & {
    drawnAdjustment?: unknown
  },
  options?: {
    targetAdjustment?: string | null
    adjBars?: ReadonlyArray<Pick<KLineData, 'timestamp' | 'close'>> | null
    rawBars?: ReadonlyArray<Pick<KLineData, 'timestamp' | 'close'>> | null
    splitRatioAtTimestamp?: ((tsMs: number) => number | null) | null
  },
): Array<{ timestamp?: number; dataIndex?: number; value?: number }> {
  const basePoints = rec.points.map((p) => ({
    timestamp: p.timestamp,
    dataIndex: p.dataIndex,
    value: p.value,
  }))
  if (!options?.targetAdjustment) return basePoints
  const paneId = rec.paneId || 'candle_pane'
  if (paneId !== 'candle_pane') return basePoints

  const drawnAdj = extractRecordDrawnAdjustment(rec)
  const targetAdj = normalizeDrawingAdjustment(options.targetAdjustment)
  if (drawnAdj === targetAdj) return basePoints

  const fallbackAnchorTs =
    rec.points.find((pt) => typeof pt.timestamp === 'number' && Number.isFinite(pt.timestamp) && pt.timestamp > 0)
      ?.timestamp ??
    (typeof rec.updatedAtMs === 'number' && Number.isFinite(rec.updatedAtMs) && rec.updatedAtMs > 0
      ? rec.updatedAtMs
      : null)

  return basePoints.map((pt) => {
    if (typeof pt.value !== 'number' || !Number.isFinite(pt.value)) {
      return pt
    }
    const anchorTs =
      typeof pt.timestamp === 'number' && Number.isFinite(pt.timestamp) && pt.timestamp > 0
        ? pt.timestamp
        : fallbackAnchorTs
    if (anchorTs === null) return pt

    const splitRatio =
      options.splitRatioAtTimestamp?.(anchorTs) ??
      resolveSplitRatioAtTimestamp(anchorTs, options.adjBars, options.rawBars)
    if (splitRatio === null || !Number.isFinite(splitRatio) || splitRatio <= 0) {
      return pt
    }
    // `splitRatio = adjClose / rawClose`:
    //   - `splits -> none` (`ADJ -> RAW`): `rawVal = adjVal / splitRatio`
    //   - `none -> splits` (`RAW -> ADJ`): `adjVal = rawVal * splitRatio`
    const scaledVal =
      drawnAdj === 'splits' && targetAdj === 'none'
        ? pt.value / splitRatio
        : pt.value * splitRatio
    return Number.isFinite(scaledVal) ? { ...pt, value: scaledVal } : pt
  })
}

export function overlayToRecord(
  ov: Overlay,
  ticker: string,
  nowMs = Date.now(),
  currentAdjustment?: string | null,
): SavedDrawingRecord {
  const drawnAdj = normalizeDrawingAdjustment(currentAdjustment)
  const rawStyles = (ov.styles as Record<string, unknown> | null) ?? null
  const stylesWithMeta: Record<string, unknown> = {
    ...(rawStyles ?? {}),
    drawnAdjustment: drawnAdj,
  }
  const rawExt = ov.extendData ?? null
  const extendWithMeta =
    rawExt && typeof rawExt === 'object' && !Array.isArray(rawExt)
      ? { ...(rawExt as Record<string, unknown>), drawnAdjustment: drawnAdj }
      : rawExt
  return {
    id: ov.id,
    ticker,
    name: ov.name,
    paneId: ov.paneId || 'candle_pane',
    groupId: 'user_drawings',
    points: ov.points.map((p) => ({
      timestamp: p.timestamp,
      dataIndex: p.dataIndex,
      value: p.value,
    })),
    styles: stylesWithMeta,
    extendData: extendWithMeta,
    lock: ov.lock,
    visible: ov.visible,
    mode: ov.mode,
    updatedAtMs: nowMs,
  }
}

export function recordToOverlayCreate(
  rec: SavedDrawingRecord,
  options?: {
    drawingsLocked?: boolean
    drawingsHidden?: boolean
    fallbackMagnetMode?: MagnetMode
    targetAdjustment?: string | null
    adjBars?: ReadonlyArray<Pick<KLineData, 'timestamp' | 'close'>> | null
    rawBars?: ReadonlyArray<Pick<KLineData, 'timestamp' | 'close'>> | null
    splitRatioAtTimestamp?: ((tsMs: number) => number | null) | null
  },
): OverlayCreate {
  const drawingsLocked = Boolean(options?.drawingsLocked)
  const drawingsHidden = Boolean(options?.drawingsHidden)
  const fallbackMagnetMode: MagnetMode = options?.fallbackMagnetMode ?? 'weak_magnet'
  const resolvedMode =
    rec.mode === 'normal' || rec.mode === 'weak_magnet' || rec.mode === 'strong_magnet'
      ? rec.mode
      : fallbackMagnetMode
  const points = rescaleDrawingPointsForAdjustment(rec, {
    targetAdjustment: options?.targetAdjustment,
    adjBars: options?.adjBars,
    rawBars: options?.rawBars,
    splitRatioAtTimestamp: options?.splitRatioAtTimestamp,
  })
  return {
    id: rec.id,
    name: rec.name,
    groupId: rec.groupId || 'user_drawings',
    paneId: rec.paneId || 'candle_pane',
    points,
    styles: (rec.styles ?? undefined) as OverlayCreate['styles'],
    extendData: rec.extendData ?? undefined,
    lock: Boolean(rec.lock) || drawingsLocked,
    visible: drawingsHidden ? false : rec.visible !== false,
    mode: resolvedMode,
  }
}

export function extractSelectedState(ov: Overlay): SelectedDrawingState {
  const styles = (ov.styles ?? {}) as {
    line?: { color?: string; size?: number; style?: string; dashedValue?: number[] }
    rect?: {
      borderColor?: string
      borderSize?: number
      borderStyle?: string
      borderDashedValue?: number[]
    }
    polygon?: { borderColor?: string; borderSize?: number }
    circle?: { borderColor?: string; borderSize?: number }
  }
  const color =
    styles.line?.color ??
    styles.rect?.borderColor ??
    styles.polygon?.borderColor ??
    styles.circle?.borderColor ??
    '#2962FF'
  const size = styles.line?.size ?? styles.rect?.borderSize ?? 2
  const rawStyle = styles.line?.style ?? styles.rect?.borderStyle ?? 'solid'
  const dash = styles.line?.dashedValue ?? styles.rect?.borderDashedValue ?? []
  let lineStyle: DrawingLineStyleKind = 'solid'
  if (rawStyle === 'dashed') {
    lineStyle = dash[0] !== undefined && dash[0] <= 2 ? 'dotted' : 'dashed'
  }
  const rawText =
    typeof ov.extendData === 'string'
      ? ov.extendData
      : ov.extendData &&
          typeof ov.extendData === 'object' &&
          typeof (ov.extendData as Record<string, unknown>).text === 'string'
        ? String((ov.extendData as Record<string, unknown>).text)
        : undefined
  return {
    id: ov.id,
    name: ov.name,
    color,
    size,
    lineStyle,
    lock: ov.lock,
    text: rawText,
  }
}

export function hexToRgba(hex: string, alpha: number): string {
  const clean = hex.replace('#', '')
  if (clean.length !== 6) return `rgba(41, 98, 255, ${alpha})`
  const r = parseInt(clean.slice(0, 2), 16)
  const g = parseInt(clean.slice(2, 4), 16)
  const b = parseInt(clean.slice(4, 6), 16)
  if (Number.isNaN(r) || Number.isNaN(g) || Number.isNaN(b)) return `rgba(41, 98, 255, ${alpha})`
  return `rgba(${r}, ${g}, ${b}, ${alpha})`
}

export function buildDrawingStylesPatch(
  color: string,
  size: number,
  lineStyle: DrawingLineStyleKind,
): Record<string, unknown> {
  const klineStyle = lineStyle === 'solid' ? 'solid' : 'dashed'
  const dashedValue = lineStyle === 'dotted' ? [2, 3] : [6, 4]
  const fillColor = hexToRgba(color, 0.16)
  return {
    line: { style: klineStyle, color, size, dashedValue },
    rect: {
      style: 'stroke_fill',
      color: fillColor,
      borderColor: color,
      borderSize: size,
      borderStyle: klineStyle,
      borderDashedValue: dashedValue,
    },
    polygon: {
      style: 'stroke_fill',
      color: fillColor,
      borderColor: color,
      borderSize: size,
      borderStyle: klineStyle,
      borderDashedValue: dashedValue,
    },
    circle: {
      style: 'stroke_fill',
      color: fillColor,
      borderColor: color,
      borderSize: size,
      borderStyle: klineStyle,
      borderDashedValue: dashedValue,
    },
    arc: { style: klineStyle, color, size, dashedValue },
    text: { backgroundColor: color, borderColor: color, color: '#FFFFFF' },
    point: { color, activeColor: color },
  }
}

export function formatScissorDate(ts: number, interval: IntervalKey): string {
  const d = new Date(ts)
  if (['1D', '1W', '1M'].includes(interval)) {
    return d.toLocaleDateString('vi-VN', {
      year: 'numeric',
      month: '2-digit',
      day: '2-digit',
      timeZone: 'Asia/Ho_Chi_Minh',
    })
  }
  return d.toLocaleString('vi-VN', {
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
    timeZone: 'Asia/Ho_Chi_Minh',
  })
}

export function resolveDataSourceBadgeLabel(
  source: string | null | undefined,
  replayActive: boolean,
): string {
  if (replayActive) return 'REPLAY'
  if (source === 'yumeko_dnse_pit') return 'PIT · DNSE'
  if (source === 'cache_hit_dnse_fresh') return 'SQLite+DNSE'
  if (source === 'cache_hit') return 'SQLite'
  if (source === 'offline_cache') return 'Ngoại tuyến'
  return 'Live'
}

export function snapNearestBarByTimestamp(
  dataList: ReadonlyArray<KLineData>,
  tsMs: number,
): KLineData {
  let lo = 0
  let hi = dataList.length - 1
  while (lo < hi) {
    const mid = (lo + hi) >> 1
    if (dataList[mid]!.timestamp < tsMs) {
      lo = mid + 1
    } else {
      hi = mid
    }
  }
  const candA = dataList[lo]!
  const candB = lo > 0 ? dataList[lo - 1]! : candA
  return Math.abs(candB.timestamp - tsMs) <= Math.abs(candA.timestamp - tsMs) ? candB : candA
}

export interface RealHoldingOverlaySpec {
  name: 'brokerOrderLine'
  groupId: 'personal_companion_overlay' | 'price_alerts_overlay'
  paneId: 'candle_pane'
  lock: true
  points: Array<{ value: number }>
  extendData: {
    label: string
    color: string
    dashed: boolean
    priority?: number
  }
}

export function buildRealHoldingOverlaySpecs(
  openHolding: Pick<
    RealHoldingShieldItemDto,
    'avgCostVnd' | 'marketPriceVnd' | 'currentCloseSplits' | 'stopLossKeylevelVnd' | 'splitFactorK'
  >,
  isAdj: boolean,
): RealHoldingOverlaySpec[] {
  const fmtPx = (v: number) =>
    v >= 1000
      ? `${Math.round(v).toLocaleString('en-US')}đ`
      : v.toLocaleString('en-US', { maximumFractionDigits: 2 })

  const kLatest = isAdj
    ? openHolding.splitFactorK && openHolding.splitFactorK > 0
      ? openHolding.splitFactorK
      : openHolding.currentCloseSplits && openHolding.marketPriceVnd > 0
        ? openHolding.currentCloseSplits / openHolding.marketPriceVnd
        : 1
    : 1

  const out: RealHoldingOverlaySpec[] = []
  const avgCostPlot = openHolding.avgCostVnd * kLatest
  if (Number.isFinite(avgCostPlot) && avgCostPlot > 0) {
    out.push({
      name: 'brokerOrderLine',
      groupId: 'personal_companion_overlay',
      paneId: 'candle_pane',
      lock: true,
      points: [{ value: avgCostPlot }],
      extendData: {
        label: `GV ${fmtPx(openHolding.avgCostVnd)}`,
        color: '#2962FF',
        dashed: false,
        priority: 90,
      },
    })
  }
  if (openHolding.stopLossKeylevelVnd && openHolding.stopLossKeylevelVnd > 0) {
    const slPlot = openHolding.stopLossKeylevelVnd * kLatest
    if (Number.isFinite(slPlot) && slPlot > 0) {
      out.push({
        name: 'brokerOrderLine',
        groupId: 'personal_companion_overlay',
        paneId: 'candle_pane',
        lock: true,
        points: [{ value: slPlot }],
        extendData: {
          label: `SL ${fmtPx(openHolding.stopLossKeylevelVnd)}`,
          color: '#F23645',
          dashed: true,
          priority: 100,
        },
      })
    }
  }
  return out
}

export function planNoteStanceShortVi(stance: SymbolPlanNoteStance): string {
  switch (stance) {
    case 'BUY_WATCH':
      return 'Canh mua'
    case 'TRIM_WATCH':
      return 'Canh hạ'
    case 'HOLD':
      return 'Nắm giữ'
    case 'OBSERVE':
    default:
      return 'Quan sát'
  }
}

export function buildSymbolPlanNoteOverlaySpecs(
  planNote: SymbolPlanNoteV1 | null | undefined,
  kLatest = 1,
  existingHoldingSlVnd?: number | null,
): RealHoldingOverlaySpec[] {
  if (!planNote) return []
  const effK = Number.isFinite(kLatest) && kLatest > 0 ? kLatest : 1
  const fmtPx = (v: number) => formatPlanPriceLabel(v, planNote.ticker)
  const isDerivOrForeign =
    isVn30FuturesTicker(planNote.ticker) ||
    (planNote.ticker.includes(':') && !isVietnamTicker(planNote.ticker))
  const slDupEpsilon =
    existingHoldingSlVnd && existingHoldingSlVnd > 0
      ? isDerivOrForeign
        ? 0.05
        : Math.min(50, Math.max(10, existingHoldingSlVnd * 0.001))
      : 50
  const triggerPrefix =
    planNote.stance === 'BUY_WATCH'
      ? 'KH Mua'
      : planNote.stance === 'TRIM_WATCH'
        ? 'KH Hạ'
        : 'KH'
  const out: RealHoldingOverlaySpec[] = []

  if (planNote.triggerPriceVnd && planNote.triggerPriceVnd > 0) {
    const plotVal = planNote.triggerPriceVnd * effK
    if (Number.isFinite(plotVal) && plotVal > 0) {
      out.push({
        name: 'brokerOrderLine',
        groupId: 'personal_companion_overlay',
        paneId: 'candle_pane',
        lock: true,
        points: [{ value: plotVal }],
        extendData: {
          label: `${triggerPrefix} ${fmtPx(planNote.triggerPriceVnd)}`,
          color: planNote.stance === 'TRIM_WATCH' ? '#F59E0B' : '#089981',
          dashed: true,
          priority: 70,
        },
      })
    }
  }

  if (planNote.targetPriceVnd && planNote.targetPriceVnd > 0) {
    const plotVal = planNote.targetPriceVnd * effK
    if (Number.isFinite(plotVal) && plotVal > 0) {
      out.push({
        name: 'brokerOrderLine',
        groupId: 'personal_companion_overlay',
        paneId: 'candle_pane',
        lock: true,
        points: [{ value: plotVal }],
        extendData: {
          label: `TP ${fmtPx(planNote.targetPriceVnd)}`,
          color: '#10B981',
          dashed: true,
          priority: 60,
        },
      })
    }
  }

  if (
    planNote.stopLossVnd &&
    planNote.stopLossVnd > 0 &&
    (!existingHoldingSlVnd || Math.abs(planNote.stopLossVnd - existingHoldingSlVnd) >= slDupEpsilon)
  ) {
    const plotVal = planNote.stopLossVnd * effK
    if (Number.isFinite(plotVal) && plotVal > 0) {
      out.push({
        name: 'brokerOrderLine',
        groupId: 'personal_companion_overlay',
        paneId: 'candle_pane',
        lock: true,
        points: [{ value: plotVal }],
        extendData: {
          label: `SL·KH ${fmtPx(planNote.stopLossVnd)}`,
          color: '#EF4444',
          dashed: true,
          priority: 60,
        },
      })
    }
  }

  return out
}

export function buildArmedPriceAlertOverlaySpecs(
  alerts: ReadonlyArray<
    Pick<PriceAlertRecord, 'id' | 'ticker' | 'alertKind' | 'targetPrice' | 'status'>
  >,
  ticker: string,
  isLightTheme = false,
): RealHoldingOverlaySpec[] {
  const targetUpper = ticker.trim().toUpperCase()
  if (!targetUpper || targetUpper.startsWith('MÃ ẨN')) return []
  const targetBare = (targetUpper.split(':').pop() ?? targetUpper).trim()
  const out: RealHoldingOverlaySpec[] = []
  for (const al of alerts) {
    if (al.status !== 'armed') continue
    if (al.alertKind && al.alertKind !== 'price') continue
    if (!Number.isFinite(al.targetPrice) || al.targetPrice <= 0) continue
    const alUpper = al.ticker.trim().toUpperCase()
    const alBare = (alUpper.split(':').pop() ?? alUpper).trim()
    const matches = alUpper === targetUpper || (!alUpper.includes(':') && alBare === targetBare)
    if (!matches) continue
    out.push({
      name: 'brokerOrderLine',
      groupId: 'price_alerts_overlay',
      paneId: 'candle_pane',
      lock: true,
      points: [{ value: al.targetPrice }],
      extendData: {
        label: `🔔 CB ${formatPlanPriceLabel(al.targetPrice, ticker)}`,
        color: isLightTheme ? '#B45309' : '#F59E0B',
        dashed: true,
        priority: 50,
      },
    })
  }
  return out
}

export type WeeklyScenarioOverlaySpec =
  | {
      name: 'weeklyScenarioBand'
      groupId: 'weekly_scenario_plan_overlay'
      paneId: 'candle_pane'
      lock: true
      points: Array<{ value: number }>
      extendData: {
        label: string
        borderColor: string
        fillColor: string
        badgeBgColor: string
      }
    }
  | {
      name: 'brokerOrderLine'
      groupId: 'weekly_scenario_plan_overlay'
      paneId: 'candle_pane'
      lock: true
      points: Array<{ value: number }>
      extendData: {
        label: string
        color: string
        dashed: boolean
      }
    }

export function formatCompactWeekCode(weekId: string | null | undefined): string {
  const raw = (weekId ?? '').trim()
  if (!raw) return 'Tuần'
  const m = /(W\d{1,2})\b/i.exec(raw)
  return m ? m[1]!.toUpperCase() : raw
}

/**
 * Pure builder for `WeeklyScenarioPlanV1` price zones on `1D` & `30m` charts (`200`-bar EOD store & intraday):
 * - Uses value-only horizontal coordinates (`x: 0..bounding.width`) so overlays work identically on `200`-bar EOD
 *   and `30m` series without depending on bar timestamps or flickering on `liveBarPulseBus.ts` pulses.
 * - Strictly enforces `plan.as_of <= yumekoAsOf` Point-in-Time gate.
 */
export function buildWeeklyScenarioPlanOverlaySpecs(params: {
  plan: WeeklyScenarioPlanV1 | null | undefined
  ticker: string
  interval: IntervalKey | string
  isAdj: boolean
  splitFactorK?: number | null
  yumekoAsOf?: string | null
}): WeeklyScenarioOverlaySpec[] {
  const { plan, ticker, interval, isAdj, splitFactorK, yumekoAsOf } = params
  if (!plan) return []
  if (interval !== '1D' && interval !== '30m') return []
  if (yumekoAsOf && plan.as_of > yumekoAsOf) return []

  const activeBranch =
    plan.scenarios.find((s) => s.scenario_code === plan.active_scenario_code) ?? plan.scenarios[0]
  if (!activeBranch) return []

  const symBare = (ticker.split(':').pop() ?? ticker).trim().toUpperCase()
  if (!symBare) return []
  const focus = activeBranch.focus_symbols.find((f) => f.symbol.toUpperCase() === symBare)
  if (!focus) return []

  const k =
    isAdj && splitFactorK && Number.isFinite(splitFactorK) && splitFactorK > 0 ? splitFactorK : 1
  const fmtPx = (v: number) => `${Math.round(v).toLocaleString('en-US')}đ`
  const fmtCompactK = (v: number) => {
    if (Math.abs(v) < 1_000) return `${Math.round(v)}`
    const kv = v / 1_000
    return Number.isInteger(Math.round(kv * 10) / 10)
      ? `${Math.round(kv)}`
      : `${(Math.round(kv * 10) / 10).toFixed(1)}`
  }
  const fmtBandRange = (lo: number, hi: number) =>
    Math.min(lo, hi) >= 1_000
      ? `${fmtCompactK(lo)}–${fmtCompactK(hi)}k`
      : `${fmtPx(lo)}–${fmtPx(hi)}`
  const wk = formatCompactWeekCode(plan.week_id)
  const out: WeeklyScenarioOverlaySpec[] = []

  if (
    focus.second_touch_buy_low_vnd &&
    focus.second_touch_buy_high_vnd &&
    focus.second_touch_buy_low_vnd > 0 &&
    focus.second_touch_buy_high_vnd >= focus.second_touch_buy_low_vnd
  ) {
    const loPlot = focus.second_touch_buy_low_vnd * k
    const hiPlot = focus.second_touch_buy_high_vnd * k
    if (Math.abs(hiPlot - loPlot) > 1e-3) {
      out.push({
        name: 'weeklyScenarioBand',
        groupId: 'weekly_scenario_plan_overlay',
        paneId: 'candle_pane',
        lock: true,
        points: [{ value: loPlot }, { value: hiPlot }],
        extendData: {
          label: `KH ${wk} · Mua ${fmtBandRange(focus.second_touch_buy_low_vnd, focus.second_touch_buy_high_vnd)}`,
          borderColor: '#089981',
          fillColor: 'rgba(8, 153, 129, 0.13)',
          badgeBgColor: '#089981',
        },
      })
    } else {
      out.push({
        name: 'brokerOrderLine',
        groupId: 'weekly_scenario_plan_overlay',
        paneId: 'candle_pane',
        lock: true,
        points: [{ value: loPlot }],
        extendData: {
          label: `KH ${wk} · Mua ${fmtPx(focus.second_touch_buy_low_vnd)}`,
          color: '#089981',
          dashed: false,
        },
      })
    }
  }

  if (focus.stop_loss_vnd && focus.stop_loss_vnd > 0) {
    out.push({
      name: 'brokerOrderLine',
      groupId: 'weekly_scenario_plan_overlay',
      paneId: 'candle_pane',
      lock: true,
      points: [{ value: focus.stop_loss_vnd * k }],
      extendData: {
        label: `KH ${wk} · SL ${fmtPx(focus.stop_loss_vnd)}`,
        color: '#F23645',
        dashed: true,
      },
    })
  }

  if (focus.haircut_tp_minus_one_third_vnd && focus.haircut_tp_minus_one_third_vnd > 0) {
    const tpHaircut = focus.haircut_tp_minus_one_third_vnd
    if (focus.raw_consensus_tp_vnd && focus.raw_consensus_tp_vnd > tpHaircut * 1.005) {
      out.push({
        name: 'weeklyScenarioBand',
        groupId: 'weekly_scenario_plan_overlay',
        paneId: 'candle_pane',
        lock: true,
        points: [{ value: tpHaircut * k }, { value: focus.raw_consensus_tp_vnd * k }],
        extendData: {
          label: `KH ${wk} · TP ${fmtBandRange(tpHaircut, focus.raw_consensus_tp_vnd)}`,
          borderColor: '#2962FF',
          fillColor: 'rgba(41, 98, 255, 0.11)',
          badgeBgColor: '#2962FF',
        },
      })
    } else {
      out.push({
        name: 'brokerOrderLine',
        groupId: 'weekly_scenario_plan_overlay',
        paneId: 'candle_pane',
        lock: true,
        points: [{ value: tpHaircut * k }],
        extendData: {
          label: `KH ${wk} · TP ${fmtPx(tpHaircut)}`,
          color: '#2962FF',
          dashed: false,
        },
      })
    }
  }

  if (
    focus.role_tag === 'rebalance_t0' &&
    focus.rebalance_t0_sell_resist_vnd &&
    focus.rebalance_t0_sell_resist_vnd > 0
  ) {
    out.push({
      name: 'brokerOrderLine',
      groupId: 'weekly_scenario_plan_overlay',
      paneId: 'candle_pane',
      lock: true,
      points: [{ value: focus.rebalance_t0_sell_resist_vnd * k }],
      extendData: {
        label: `KH ${wk} · T+0 ${fmtPx(focus.rebalance_t0_sell_resist_vnd)}`,
        color: '#FF9800',
        dashed: true,
      },
    })
  }

  return out
}

export interface BacktestTradeMarkerOverlaySpec {
  id: string
  name: 'backtestTradeMarker'
  groupId: 'backtest_signals'
  paneId: 'candle_pane'
  lock: true
  points: Array<{ timestamp: number; value: number }>
  extendData: {
    kind: 'buy' | 'sell'
    label: string
    color: string
  }
}

export function buildBacktestSignalMarkerOverlaySpecs(params: {
  backtestOverlay: BacktestChartOverlayState
  slotId: string
  dataList: ReadonlyArray<KLineData>
  cutoffTs: number | null
}): BacktestTradeMarkerOverlaySpec[] {
  const { backtestOverlay, slotId, dataList, cutoffTs } = params
  const barByTs = new Map<number, KLineData>()
  for (const bar of dataList) {
    barByTs.set(bar.timestamp, bar)
  }

  const rawTrades = backtestOverlay.trades.slice(-80)
  const trades =
    cutoffTs !== null ? rawTrades.filter((tr) => tr.entryTimestampMs <= cutoffTs) : rawTrades
  const out: BacktestTradeMarkerOverlaySpec[] = []

  for (const tr of trades) {
    const isShort = tr.side === 'SHORT'
    const entryBar = barByTs.get(tr.entryTimestampMs)
    const exitBar = barByTs.get(tr.exitTimestampMs)
    const entryValue = isShort
      ? (entryBar?.high ?? tr.entryPrice)
      : (entryBar?.low ?? tr.entryPrice)
    const exitValue = isShort
      ? (exitBar?.low ?? tr.exitPrice)
      : (exitBar?.high ?? tr.exitPrice)

    out.push({
      id: `bt_in_${tr.tradeId}_${slotId}`,
      name: 'backtestTradeMarker',
      groupId: 'backtest_signals',
      paneId: 'candle_pane',
      lock: true,
      points: [{ timestamp: tr.entryTimestampMs, value: entryValue }],
      extendData: {
        kind: isShort ? 'sell' : 'buy',
        label: isShort ? `SHORT #${tr.tradeId}` : `MUA #${tr.tradeId}`,
        color: isShort ? '#F23645' : '#089981',
      },
    })

    if (cutoffTs === null || tr.exitTimestampMs <= cutoffTs) {
      const sign = tr.returnPct >= 0 ? '+' : ''
      out.push({
        id: `bt_out_${tr.tradeId}_${slotId}`,
        name: 'backtestTradeMarker',
        groupId: 'backtest_signals',
        paneId: 'candle_pane',
        lock: true,
        points: [{ timestamp: tr.exitTimestampMs, value: exitValue }],
        extendData: {
          kind: isShort ? 'buy' : 'sell',
          label: `${tr.exitReason} ${sign}${tr.returnPct.toFixed(1)}%`,
          color: tr.netPnl >= 0 ? '#2962FF' : '#F23645',
        },
      })
    }
  }
  return out
}

export interface AutonomousEventPinOverlaySpec {
  name: 'autonomousEventPin'
  groupId: 'autonomous_inspector' | 'personal_companion_overlay'
  paneId: 'candle_pane'
  lock: true
  points: Array<{ timestamp: number; value: number }>
  extendData: {
    actionKind: string
    badgeText: string
    color: string
    placeBelow: boolean
    isFocused: boolean
    stackOffsetIndex: number
  }
}

export function buildAutonomousEventPinOverlaySpecs(params: {
  camp: AutonomousCampaignDto
  events: ReadonlyArray<AutonomousJournalRowDto>
  dataList: ReadonlyArray<KLineData>
  isAdj: boolean
  focusedSeq: number
  cutoffTs: number | null
  rawBars?: ReadonlyArray<KLineData> | null
}): AutonomousEventPinOverlaySpec[] {
  const { camp, events, dataList, isAdj, focusedSeq, cutoffTs, rawBars = null } = params
  if (dataList.length === 0) return []
  const fmtPx = (v: number) =>
    v >= 1000
      ? `${Math.round(v).toLocaleString('en-US')}đ`
      : v.toLocaleString('en-US', { maximumFractionDigits: 2 })
  const liveAdjScale = resolveLiveCampaignAdjScale({
    camp,
    dataList,
    isAdj,
    rawBars,
  })

  const barStackCount = new Map<string, number>()
  const out: AutonomousEventPinOverlaySpec[] = []
  for (const ev of events) {
    if (cutoffTs !== null && ev.timestampMs > cutoffTs) continue
    const b = snapNearestBarByTimestamp(dataList, ev.timestampMs)
    const isBuySide =
      ev.actionKind === 'BUY_LO_1' || ev.actionKind === 'ADD_LO_2' || ev.actionKind === 'ADD_LO_3'
    const stackKey = `${b.timestamp}_${isBuySide ? 'B' : 'S'}`
    const stackIdx = barStackCount.get(stackKey) ?? 0
    barStackCount.set(stackKey, stackIdx + 1)

    let color = '#089981'
    let shortAction = ev.trancheLabel || ev.actionKind
    if (ev.actionKind === 'BUY_LO_1') {
      color = '#089981'
      shortAction = 'MUA Lô 1/3'
    } else if (ev.actionKind === 'ADD_LO_2') {
      color = '#00BFA5'
      shortAction = 'BỒI Lô 2/3'
    } else if (ev.actionKind === 'ADD_LO_3') {
      color = '#00BFA5'
      shortAction = 'BỒI Lô 3/3'
    } else if (ev.actionKind === 'PARTIAL_TP_50') {
      color = '#2962FF'
      shortAction = ev.trancheLabel || 'CHỐT SÓNG'
    } else if (ev.actionKind === 'FLOOR_LOCK_BLOCKED') {
      color = '#AB47BC'
      shortAction = 'TẮC SÀN MẤT THANH KHOẢN'
    } else if (ev.actionKind === 'RESCUE_CUT_SETTLED') {
      color = '#FF9800'
      shortAction = 'HẠ TỶ TRỌNG CỨU HỘ'
    } else if (ev.actionKind === 'EXIT_ALL') {
      color = (ev.realizedPnlVnd ?? camp.netPnlVnd) >= 0 ? '#10B981' : '#F23645'
      const retSuffix =
        ev.realizedReturnPct !== null
          ? ` (${ev.realizedReturnPct >= 0 ? '+' : ''}${ev.realizedReturnPct.toFixed(1)}%)`
          : ''
      shortAction = `THOÁT HẾT${retSuffix}`
    }

    const execPx = isAdj
      ? liveAdjScale.resolveAdjOrRawPrice(ev.adjExecPrice, ev.rawExecPriceVnd, ev.timestampMs)
      : ev.rawExecPriceVnd
    const anchorVal = isBuySide
      ? Math.min(b.low, execPx > 0 ? execPx : b.low)
      : Math.max(b.high, execPx > 0 ? execPx : b.high)

    out.push({
      name: 'autonomousEventPin',
      groupId: 'autonomous_inspector',
      paneId: 'candle_pane',
      lock: true,
      points: [{ timestamp: b.timestamp, value: anchorVal }],
      extendData: {
        actionKind: ev.actionKind,
        badgeText: `${shortAction} @ ${fmtPx(execPx)}`,
        color,
        placeBelow: isBuySide,
        isFocused: ev.seq === focusedSeq,
        stackOffsetIndex: stackIdx,
      },
    })
  }
  return out
}

export function buildInspectedRealCampaignPinOverlaySpecs(params: {
  campaign: RealTradeCampaignDto
  dataList: ReadonlyArray<KLineData>
  isAdj: boolean
  cutoffTs: number | null
  yumekoAsOf?: string | null
  rawBars?: ReadonlyArray<KLineData> | null
}): AutonomousEventPinOverlaySpec[] {
  const { campaign, dataList, isAdj, cutoffTs, yumekoAsOf, rawBars = null } = params
  if (dataList.length === 0) return []
  const fmtPx = (v: number) =>
    v >= 1000
      ? `${Math.round(v).toLocaleString('en-US')}đ`
      : v.toLocaleString('en-US', { maximumFractionDigits: 2 })

  const stackMap = new Map<string, number>()
  const out: AutonomousEventPinOverlaySpec[] = []
  for (const leg of campaign.legs) {
    if (cutoffTs !== null && leg.timestampMs > cutoffTs) continue
    if (yumekoAsOf && leg.tradeDate > yumekoAsOf) continue
    const b = snapNearestBarByTimestamp(dataList, leg.timestampMs)
    const isBuy = leg.orderSide === 'BUY' || leg.orderSide === 'TRANSFER_IN'
    const sKey = `${b.timestamp}_${isBuy ? 'B' : 'S'}`
    const sIdx = stackMap.get(sKey) ?? 0
    stackMap.set(sKey, sIdx + 1)

    let plotPx = isAdj ? leg.priceSplits : leg.priceVnd
    if (isAdj && leg.priceVnd > 0 && b.close > 0) {
      const rBar =
        rawBars && rawBars.length > 0 ? snapNearestBarByTimestamp(rawBars, b.timestamp) : null
      if (rBar && rBar.close > 0 && Math.abs(rBar.timestamp - b.timestamp) <= 36 * 3_600_000) {
        plotPx = Math.round(leg.priceVnd * (b.close / rBar.close))
      } else {
        const bMid = b.open > 0 && b.close > 0 ? (b.open + b.close) / 2 : b.close
        if (
          plotPx > 0 &&
          bMid > 0 &&
          (plotPx < b.low * 0.9 || plotPx > b.high * 1.1) &&
          Math.abs(plotPx / bMid - 1) > 0.12
        ) {
          plotPx = Math.round(bMid)
        }
      }
    }
    const anchorVal = isBuy
      ? Math.min(b.low, plotPx > 0 ? plotPx : b.low)
      : Math.max(b.high, plotPx > 0 ? plotPx : b.high)
    const mistakeSuffix =
      leg.mistakeCodes.length > 0
        ? ` · ⚠️ ${leg.mistakeCodes.map((m) => m.slice(0, 3)).join('+')}`
        : ''
    const badgeText = `${isBuy ? 'MUA' : 'BÁN'} @ ${fmtPx(leg.priceVnd)}${mistakeSuffix}`
    const color = isBuy
      ? leg.mistakeCodes.length > 0
        ? '#FF9800'
        : '#089981'
      : campaign.realizedNetPnlVnd >= 0
        ? '#2962FF'
        : '#F23645'

    out.push({
      name: 'autonomousEventPin',
      groupId: 'personal_companion_overlay',
      paneId: 'candle_pane',
      lock: true,
      points: [{ timestamp: b.timestamp, value: anchorVal }],
      extendData: {
        actionKind: isBuy ? 'BUY_LO_1' : 'EXIT_ALL',
        badgeText,
        color,
        placeBelow: isBuy,
        isFocused: true,
        stackOffsetIndex: sIdx,
      },
    })
  }
  return out
}
