/**
 * Authentic Yumeko QMV Blackbox Real-Data Indicators (`Wave 2` + `Sumi v4.0` Native BB v4.1 Fallback):
 *   - `QMV_STOCK_BB`     (`TMC`, `TMA20`, `TMA50`, `DSPI` — green `✓ QMV Blackbox Gốc` badge when Yumeko DB
 *                         has `qmv_real` rows, upgrading to `⚡ Sumi Native BB v4.1 (Physical T+2)` otherwise)
 *   - `QMV_ACTIVE_MONEY` (Real *Cáo (Shark)*, *Sói (Wolf)*, *Thỏ (Sheep)* active money flow)
 *   - `QMV_FOREIGN_FLOW` (Real foreign institutional net value histogram `BuyValue - SellValue`)
 */
import type { Indicator, IndicatorTemplate, KLineData, TooltipLegend } from 'klinecharts'
import type { MarketSlotGearboxSnapshotDto, QmvRealChartSeriesDto } from '../../types/market'
import { isVn30FuturesTicker } from '../../utils/vnMarket'
import {
  computeQmvBlackboxProxyV2,
  registerBackendNativeBbV41Lookup,
} from './qmvPaUnifiedIndicators'

const qmvSeriesBySymbol = new Map<string, QmvRealChartSeriesDto>()

function bareSym(ticker: string): string {
  const up = ticker.trim().toUpperCase()
  const idx = up.lastIndexOf(':')
  return idx >= 0 ? up.slice(idx + 1) : up
}

function barDateKeyUtc(timestampMs: number): string {
  const d = new Date(timestampMs + 7 * 3_600_000)
  const y = d.getUTCFullYear()
  const m = String(d.getUTCMonth() + 1).padStart(2, '0')
  const day = String(d.getUTCDate()).padStart(2, '0')
  return `${y}-${m}-${day}`
}

export function setQmvRealSeriesCache(ticker: string, series: QmvRealChartSeriesDto): void {
  const key = bareSym(ticker)
  const prev = qmvSeriesBySymbol.get(key)
  qmvSeriesBySymbol.set(
    key,
    series.marketSlotGearbox == null && prev?.marketSlotGearbox != null
      ? { ...series, marketSlotGearbox: prev.marketSlotGearbox }
      : series,
  )
}

export function ensureQmvFallbackSlotGearbox(
  ticker: string,
  gearbox: MarketSlotGearboxSnapshotDto | null | undefined,
): void {
  if (!ticker || !gearbox) return
  const key = bareSym(ticker)
  if (!key) return
  const existing = qmvSeriesBySymbol.get(key)
  if (!existing) {
    qmvSeriesBySymbol.set(key, {
      symbol: key,
      asOf: null,
      isProviderProprietary: false,
      sourceProvenance: 'local_proxy',
      stockBb: [],
      activeMoney: [],
      foreignFlow: [],
      marketSlotGearbox: gearbox,
    })
  } else if (existing.marketSlotGearbox == null) {
    qmvSeriesBySymbol.set(key, {
      ...existing,
      marketSlotGearbox: gearbox,
    })
  }
}

export function getQmvRealSeriesCache(ticker: string): QmvRealChartSeriesDto | undefined {
  return qmvSeriesBySymbol.get(bareSym(ticker))
}

export function clearQmvRealSeriesCache(): void {
  qmvSeriesBySymbol.clear()
}

registerBackendNativeBbV41Lookup((ticker) => getQmvRealSeriesCache(ticker)?.nativeBbV41)

type BadgeTone = 'real' | 'native_v41' | 'fomo_veto' | 'missing'

function isLightDocumentTheme(): boolean {
  return typeof document !== 'undefined' && document.documentElement?.dataset?.theme === 'light'
}

function shouldUpdateOnExtendRev<D>(prev: Indicator<D>, current: Indicator<D>): { calc: boolean; draw: boolean } {
  const prevExt = prev.extendData as { calcRev?: unknown; ticker?: unknown } | null | undefined
  const curExt = current.extendData as { calcRev?: unknown; ticker?: unknown } | null | undefined
  const calc =
    prevExt?.calcRev !== curExt?.calcRev ||
    prevExt?.ticker !== curExt?.ticker ||
    JSON.stringify(prev.calcParams) !== JSON.stringify(current.calcParams)
  const draw =
    calc ||
    prev.visible !== current.visible ||
    prev.extendData !== current.extendData ||
    JSON.stringify(prev.styles) !== JSON.stringify(current.styles)
  return { calc, draw }
}

function drawProvenanceBadge(
  ctx: CanvasRenderingContext2D,
  boundingWidth: number,
  boundingHeight: number,
  label: string,
  tone: BadgeTone,
): void {
  if (boundingHeight <= 26) return
  const isLight = isLightDocumentTheme()
  ctx.save()
  ctx.font = '600 11px Inter, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif'
  const tw = ctx.measureText(label).width
  const bw = tw + 12
  const placeBelowWindowBar = boundingHeight >= 42
  const rightInset = placeBelowWindowBar ? 8 : 114
  const bx = Math.max(6, boundingWidth - bw - rightInset)
  const by = placeBelowWindowBar ? 22 : 4
  const bg =
    tone === 'real'
      ? isLight
        ? 'rgba(4, 120, 87, 0.14)'
        : 'rgba(8, 153, 129, 0.18)'
      : tone === 'fomo_veto'
        ? isLight
          ? 'rgba(220, 38, 38, 0.14)'
          : 'rgba(242, 54, 69, 0.18)'
        : tone === 'native_v41'
          ? isLight
            ? 'rgba(29, 78, 216, 0.13)'
            : 'rgba(41, 98, 255, 0.16)'
          : isLight
            ? 'rgba(180, 83, 9, 0.14)'
            : 'rgba(251, 192, 45, 0.18)'
  const stroke =
    tone === 'real'
      ? isLight
        ? '#047857'
        : '#089981'
      : tone === 'fomo_veto'
        ? isLight
          ? '#DC2626'
          : '#F23645'
        : tone === 'native_v41'
          ? isLight
            ? '#1D4ED8'
            : '#2962FF'
          : isLight
            ? '#B45309'
            : '#FBC02D'
  const fg =
    tone === 'real'
      ? isLight
        ? '#047857'
        : '#089981'
      : tone === 'fomo_veto'
        ? isLight
          ? '#B91C1C'
          : '#F23645'
        : tone === 'native_v41'
          ? isLight
            ? '#1D4ED8'
            : '#5B8DEF'
          : isLight
            ? '#92400E'
            : '#FBC02D'
  ctx.fillStyle = bg
  ctx.strokeStyle = stroke
  ctx.lineWidth = 1
  ctx.beginPath()
  ctx.roundRect(bx, by, bw, 17, 3)
  ctx.fill()
  ctx.stroke()
  ctx.fillStyle = fg
  ctx.textBaseline = 'middle'
  ctx.fillText(label, bx + 6, by + 8.5)
  ctx.restore()
}

export interface QmvStockBbChartPt {
  tmc?: number
  tma20?: number
  tma50?: number
  dspi?: number
  em03?: number
  em05?: number
  dspiV4?: number
  mpicpV4?: number
  retailFomoVeto?: boolean
  tieBreakerPriorityScore?: number
  isReal?: number
}

export const qmvStockBbIndicator: IndicatorTemplate<QmvStockBbChartPt> = {
  name: 'QMV_STOCK_BB',
  shortName: 'QMV BB',
  series: 'normal',
  calcParams: [],
  precision: 2,
  shouldOhlc: false,
  shouldUpdate: shouldUpdateOnExtendRev,
  figures: [
    { key: 'tmc', title: 'TMC: ', type: 'line', styles: () => ({ color: '#089981', size: 1.8 }) },
    { key: 'tma20', title: 'TMA20: ', type: 'line', styles: () => ({ color: '#2962FF', size: 1.4 }) },
    { key: 'tma50', title: 'TMA50: ', type: 'line', styles: () => ({ color: '#FF9800', size: 1.3 }) },
    { key: 'dspi', title: 'DSPI: ', type: 'line', styles: () => ({ color: '#E040FB', size: 1.3, style: 'dashed' }) },
  ],
  calc: (dataList: KLineData[], indicator) => {
    const symHint = (indicator.extendData as { ticker?: string } | undefined)?.ticker ?? ''
    const cached = symHint ? getQmvRealSeriesCache(symHint) : undefined
    if (cached && cached.isProviderProprietary && cached.stockBb.length > 0) {
      const byDate = new Map(cached.stockBb.map((p) => [p.date, p]))
      return dataList.map((bar) => {
        const pt = byDate.get(barDateKeyUtc(bar.timestamp))
        if (!pt) return { isReal: 1 }
        return {
          tmc: pt.tmc ?? undefined,
          tma20: pt.tma20 ?? undefined,
          tma50: pt.tma50 ?? undefined,
          dspi: pt.dspi ?? undefined,
          mpicpV4: pt.mpicpAll ?? undefined,
          retailFomoVeto: typeof pt.mpicpAll === 'number' ? pt.mpicpAll >= 82 : false,
          isReal: 1,
        }
      })
    }
    // Transparent Sumi Native BB v4.1 (Physical T+2) fallback (`1D splits + 1D unadjusted + VNINDEX RS20`, never claims `qmv_real`!)
    const nativeV41 = computeQmvBlackboxProxyV2(dataList, 1.15, symHint || undefined)
    return nativeV41.map((pt) => ({
      tmc: pt.tmc,
      tma20: pt.tma20,
      tma50: pt.tma50,
      dspi: pt.dspiScaled,
      em03: pt.em03,
      em05: pt.em05,
      dspiV4: pt.dspiV4,
      mpicpV4: pt.mpicpV4,
      retailFomoVeto: pt.retailFomoVeto,
      tieBreakerPriorityScore: pt.tieBreakerPriorityScore,
      isReal: 0,
    }))
  },
  createTooltipDataSource: ({ indicator, crosshair }) => {
    const idx = crosshair.dataIndex
    const pt = idx !== undefined ? indicator.result[idx] : indicator.result[indicator.result.length - 1]
    const isReal = pt?.isReal === 1
    const fmt = (v?: number) => (typeof v === 'number' && Number.isFinite(v) ? v.toFixed(1) : '—')
    const fmt2 = (v?: number) => (typeof v === 'number' && Number.isFinite(v) ? v.toFixed(2) : '—')
    const fmtSigned = (v?: number) =>
      typeof v === 'number' && Number.isFinite(v) ? `${v >= 0 ? '+' : ''}${v.toFixed(2)}` : '—'
    const legends: TooltipLegend[] = isReal
      ? [
          { title: 'TMC: ', value: fmt(pt?.tmc) },
          { title: 'TMA20: ', value: fmt(pt?.tma20) },
          { title: 'TMA50: ', value: fmt(pt?.tma50) },
          { title: 'DSPI: ', value: fmt(pt?.dspi) },
        ]
      : [
          { title: 'TMC: ', value: fmt(pt?.tmc) },
          { title: 'TMA20: ', value: fmt(pt?.tma20) },
          { title: 'TMA50: ', value: fmt(pt?.tma50) },
          { title: 'EM03 / EM05: ', value: `${fmtSigned(pt?.em03)} / ${fmtSigned(pt?.em05)}` },
          { title: 'DSPI v4: ', value: fmt2(pt?.dspiV4) },
          {
            title: 'FOMO Guard: ',
            value: pt?.retailFomoVeto
              ? `⚠ FOMO Veto (MPICP ${fmt(pt.mpicpV4)} ≥ 82)`
              : `MPICP ${fmt(pt?.mpicpV4)} (OK)`,
          },
        ]
    return {
      name: isReal ? 'QMV Blackbox Gốc' : 'Sumi Native BB v4.1 (Physical T+2)',
      calcParamsText: '',
      legends,
      features: (indicator.styles as { tooltip?: { features?: never[] } } | null)?.tooltip?.features ?? [],
    }
  },
  draw: ({ ctx, bounding, indicator }) => {
    const last = indicator.result[indicator.result.length - 1]
    const isReal = last?.isReal === 1
    if (isReal) {
      drawProvenanceBadge(ctx, bounding.width, bounding.height, '✓ QMV Blackbox Gốc', 'real')
    } else if (last?.retailFomoVeto) {
      drawProvenanceBadge(
        ctx,
        bounding.width,
        bounding.height,
        '⚠ FOMO Veto (MPICP ≥ 82) · Sumi Native BB v4.1 (Physical T+2)',
        'fomo_veto',
      )
    } else {
      drawProvenanceBadge(
        ctx,
        bounding.width,
        bounding.height,
        '⚡ Sumi Native BB v4.1 (Physical T+2)',
        'native_v41',
      )
    }
    return false
  },
}

export interface QmvActiveMoneyChartPt {
  shark?: number
  wolf?: number
  sheep?: number
  isReal?: number
}

export const qmvActiveMoneyIndicator: IndicatorTemplate<QmvActiveMoneyChartPt> = {
  name: 'QMV_ACTIVE_MONEY',
  shortName: 'Cáo-Sói-Thỏ',
  series: 'normal',
  calcParams: [],
  precision: 1,
  shouldOhlc: false,
  shouldUpdate: shouldUpdateOnExtendRev,
  figures: [
    { key: 'shark', title: 'Cáo (Shark): ', type: 'line', styles: () => ({ color: '#089981', size: 1.8 }) },
    { key: 'wolf', title: 'Sói (Wolf): ', type: 'line', styles: () => ({ color: '#2962FF', size: 1.5 }) },
    { key: 'sheep', title: 'Thỏ (Sheep): ', type: 'line', styles: () => ({ color: '#F23645', size: 1.3 }) },
  ],
  calc: (dataList: KLineData[], indicator) => {
    const symHint = (indicator.extendData as { ticker?: string } | undefined)?.ticker ?? ''
    const cached = symHint ? getQmvRealSeriesCache(symHint) : undefined
    if (!cached || cached.activeMoney.length === 0) {
      return dataList.map(() => ({ isReal: 0 }))
    }
    const byDate = new Map(cached.activeMoney.map((p) => [p.date, p]))
    return dataList.map((bar) => {
      const pt = byDate.get(barDateKeyUtc(bar.timestamp))
      if (!pt) return { isReal: 1 }
      return {
        shark: pt.shark ?? undefined,
        wolf: pt.wolf ?? undefined,
        sheep: pt.sheep ?? undefined,
        isReal: 1,
      }
    })
  },
  draw: ({ ctx, bounding, indicator }) => {
    const symHint = (indicator.extendData as { ticker?: string } | undefined)?.ticker ?? ''
    const isFutures = isVn30FuturesTicker(symHint)
    const hasReal = indicator.result.some((r) => r.isReal === 1 && (r.shark !== undefined || r.wolf !== undefined))
    drawProvenanceBadge(
      ctx,
      bounding.width,
      bounding.height,
      hasReal
        ? '✓ QMV Cáo–Sói–Thỏ (Gốc)'
        : isFutures
          ? 'Chưa áp dụng cho Phái sinh VN30F'
          : 'Chưa có dữ liệu Active Money từ Yumeko',
      hasReal ? 'real' : 'missing',
    )
    return false
  },
}

export interface QmvForeignFlowChartPt {
  netValue?: number
  isReal?: number
}

export const qmvForeignFlowIndicator: IndicatorTemplate<QmvForeignFlowChartPt> = {
  name: 'QMV_FOREIGN_FLOW',
  shortName: 'Khối Ngoại',
  series: 'normal',
  calcParams: [],
  precision: 2,
  shouldOhlc: false,
  shouldUpdate: shouldUpdateOnExtendRev,
  figures: [
    {
      key: 'netValue',
      title: 'Khối ngoại ròng: ',
      type: 'bar',
      baseValue: 0,
      styles: ({ data }) => {
        const v = data.current?.netValue ?? 0
        return {
          style: 'fill',
          color: v >= 0 ? 'rgba(8, 153, 129, 0.85)' : 'rgba(242, 54, 69, 0.85)',
        }
      },
    },
  ],
  calc: (dataList: KLineData[], indicator) => {
    const symHint = (indicator.extendData as { ticker?: string } | undefined)?.ticker ?? ''
    const cached = symHint ? getQmvRealSeriesCache(symHint) : undefined
    if (!cached || cached.foreignFlow.length === 0) {
      return dataList.map(() => ({ isReal: 0 }))
    }
    const byDate = new Map(cached.foreignFlow.map((p) => [p.date, p]))
    return dataList.map((bar) => {
      const pt = byDate.get(barDateKeyUtc(bar.timestamp))
      if (!pt) return { isReal: 1 }
      return {
        netValue: pt.netValue ?? undefined,
        isReal: 1,
      }
    })
  },
  draw: ({ ctx, bounding, indicator }) => {
    const symHint = (indicator.extendData as { ticker?: string } | undefined)?.ticker ?? ''
    const isFutures = isVn30FuturesTicker(symHint)
    const hasReal = indicator.result.some((r) => r.isReal === 1 && r.netValue !== undefined)
    drawProvenanceBadge(
      ctx,
      bounding.width,
      bounding.height,
      hasReal
        ? '✓ QMV Khối ngoại (Gốc)'
        : isFutures
          ? 'Chưa áp dụng cho Phái sinh VN30F'
          : 'Chưa có dữ liệu Khối ngoại từ Yumeko',
      hasReal ? 'real' : 'missing',
    )
    return false
  },
}

export const YUMEKO_REAL_INDICATORS = [
  qmvStockBbIndicator,
  qmvActiveMoneyIndicator,
  qmvForeignFlowIndicator,
] as const
