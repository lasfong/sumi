/**
 * 4 TradingView-Signature Custom Overlays + Vietnam Price Band Line for KLineChart v10.1.1:
 *  1. longPosition   — Green Target / Red Stop Risk:Reward projection box with % Target, % Stop & R:R
 *  2. shortPosition  — Short Risk:Reward projection box with % Target, % Stop & R:R
 *  3. priceDateRange — Price & Date Range measurement box (ΔPrice, %, Bars, Time span, Sum Volume)
 *  4. brokerOrderLine — Horizontal working order / open position line with right-aligned badge
 *  5. vnPriceBandLine — Vietnam Ceiling (#CE93D8) / Reference (#FBC02D) / Floor (#26C6DA) band marker
 */
import type { Chart, OverlayFigure, OverlayTemplate, YAxis } from 'klinecharts'
import { formatDurationVietnamese } from '../periods'
import {
  inferHorizontalPillPriority,
  solveVerticalPillCollisions,
  type OverlayPillLane,
  type VerticalPillItem,
} from './labelCollisionSolver'
import { formatChartPrice } from './utils'

function createPositionOverlay(side: 'long' | 'short'): OverlayTemplate {
  const isLong = side === 'long'
  return {
    name: isLong ? 'longPosition' : 'shortPosition',
    totalStep: 4, // 3 control points: [0]=Entry, [1]=Target (TP), [2]=Stop (SL)
    needDefaultPointFigure: true,
    needDefaultXAxisFigure: true,
    needDefaultYAxisFigure: true,
    createPointFigures: ({ chart, coordinates, bounding, overlay }) => {
      if (coordinates.length < 2) return []
      const pts = overlay.points
      const entryPt = pts[0]
      const tpPt = pts[1]
      const slPt = pts[2]

      const c0 = coordinates[0]
      const c1 = coordinates[1]
      const c2 = coordinates[2]

      const x1 = Math.min(c0.x, c1.x, c2?.x ?? c1.x)
      const rawX2 = Math.max(c0.x, c1.x, c2?.x ?? c1.x)
      const x2 = Math.max(rawX2, x1 + 96)
      const width = x2 - x1

      const entryVal = typeof entryPt?.value === 'number' ? entryPt.value : 0
      const tpVal = typeof tpPt?.value === 'number' ? tpPt.value : entryVal
      const slVal =
        typeof slPt?.value === 'number'
          ? slPt.value
          : isLong
            ? entryVal - Math.abs(tpVal - entryVal) * 0.5
            : entryVal + Math.abs(entryVal - tpVal) * 0.5

      const entryY = c0.y
      const tpY = c1.y
      const slY = c2 ? c2.y : entryY + (entryY - tpY) * 0.5

      const targetDiff = isLong ? tpVal - entryVal : entryVal - tpVal
      const stopDiff = isLong ? entryVal - slVal : slVal - entryVal
      const targetPct = entryVal > 0 ? (targetDiff / entryVal) * 100 : 0
      const stopPct = entryVal > 0 ? (stopDiff / entryVal) * 100 : 0
      const rr = stopDiff > 1e-9 ? targetDiff / stopDiff : 0

      const tpTop = Math.min(entryY, tpY)
      const tpHeight = Math.max(2, Math.abs(tpY - entryY))
      const slTop = Math.min(entryY, slY)
      const slHeight = Math.max(2, Math.abs(slY - entryY))
      const paneH = bounding?.height ?? 0
      const safeBottomBadgeMaxY = paneH > 64 ? paneH - 12 : Number.POSITIVE_INFINITY
      const rawTpBadgeY = isLong ? tpTop - 4 : tpTop + tpHeight + 4
      const tpBadgeBaseline: 'top' | 'bottom' = isLong ? 'bottom' : 'top'
      const tpBadgeY =
        tpBadgeBaseline === 'top'
          ? Math.min(rawTpBadgeY, Math.max(6, safeBottomBadgeMaxY - 18))
          : Math.max(20, Math.min(rawTpBadgeY, safeBottomBadgeMaxY))
      const rawSlBadgeY = isLong ? slTop + slHeight + 4 : slTop - 4
      const slBadgeBaseline: 'top' | 'bottom' = isLong ? 'top' : 'bottom'
      const slBadgeY =
        slBadgeBaseline === 'top'
          ? Math.min(rawSlBadgeY, Math.max(6, safeBottomBadgeMaxY - 18))
          : Math.max(20, Math.min(rawSlBadgeY, safeBottomBadgeMaxY))

      const figures: OverlayFigure[] = [
        // Profit (Target) Zone — Emerald Green
        {
          type: 'rect',
          attrs: { x: x1, y: tpTop, width, height: tpHeight },
          styles: {
            style: 'stroke_fill',
            color: 'rgba(8, 153, 129, 0.22)',
            borderColor: '#089981',
            borderSize: 1,
          },
        },
        // Risk (Stop Loss) Zone — Crimson Red
        {
          type: 'rect',
          attrs: { x: x1, y: slTop, width, height: slHeight },
          styles: {
            style: 'stroke_fill',
            color: 'rgba(242, 54, 69, 0.22)',
            borderColor: '#F23645',
            borderSize: 1,
          },
        },
        // Entry Midline
        {
          type: 'line',
          attrs: {
            coordinates: [
              { x: x1, y: entryY },
              { x: x2, y: entryY },
            ],
          },
          styles: { style: 'solid', color: '#787B86', size: 1.5 },
        },
        // Target Badge
        {
          type: 'text',
          ignoreEvent: true,
          attrs: {
            x: x1 + 6,
            y: tpBadgeY,
            text: `TP ${formatChartPrice(chart, tpVal)} (${targetPct >= 0 ? '+' : ''}${targetPct.toFixed(2)}%)`,
            baseline: tpBadgeBaseline,
          },
          styles: {
            style: 'fill',
            color: '#FFFFFF',
            backgroundColor: '#089981',
            borderRadius: 3,
            paddingLeft: 6,
            paddingRight: 6,
            paddingTop: 2,
            paddingBottom: 2,
            size: 11,
          },
        },
        // Center R:R Summary Pill
        {
          type: 'text',
          ignoreEvent: true,
          attrs: {
            x: x1 + width / 2,
            y: entryY,
            text: `${isLong ? 'LONG' : 'SHORT'}  R:R ${rr > 0 && Number.isFinite(rr) ? rr.toFixed(2) : '—'}`,
            align: 'center',
            baseline: 'middle',
          },
          styles: {
            style: 'fill',
            color: '#FFFFFF',
            backgroundColor: '#1E222D',
            borderColor: '#2A2E39',
            borderSize: 1,
            borderRadius: 3,
            paddingLeft: 8,
            paddingRight: 8,
            paddingTop: 3,
            paddingBottom: 3,
            size: 11,
            weight: '600',
          },
        },
        // Stop Loss Badge
        {
          type: 'text',
          ignoreEvent: true,
          attrs: {
            x: x1 + 6,
            y: slBadgeY,
            text: `SL ${formatChartPrice(chart, slVal)} (-${Math.abs(stopPct).toFixed(2)}%)`,
            baseline: slBadgeBaseline,
          },
          styles: {
            style: 'fill',
            color: '#FFFFFF',
            backgroundColor: '#F23645',
            borderRadius: 3,
            paddingLeft: 6,
            paddingRight: 6,
            paddingTop: 2,
            paddingBottom: 2,
            size: 11,
          },
        },
      ]
      return figures
    },
  }
}

export const longPosition: OverlayTemplate = createPositionOverlay('long')
export const shortPosition: OverlayTemplate = createPositionOverlay('short')

export const priceDateRange: OverlayTemplate = {
  name: 'priceDateRange',
  totalStep: 3,
  needDefaultPointFigure: true,
  needDefaultXAxisFigure: true,
  needDefaultYAxisFigure: true,
  createPointFigures: ({ chart, coordinates, bounding, overlay }) => {
    if (coordinates.length < 2) return []
    const c0 = coordinates[0]
    const c1 = coordinates[1]
    const p0 = overlay.points[0]
    const p1 = overlay.points[1]

    const x = Math.min(c0.x, c1.x)
    const y = Math.min(c0.y, c1.y)
    const width = Math.max(1, Math.abs(c1.x - c0.x))
    const height = Math.max(1, Math.abs(c1.y - c0.y))

    const v0 = typeof p0?.value === 'number' ? p0.value : 0
    const v1 = typeof p1?.value === 'number' ? p1.value : 0
    const diff = v1 - v0
    const pct = v0 > 0 ? (diff / v0) * 100 : 0
    const isUp = diff >= 0

    const idx0 = typeof p0?.dataIndex === 'number' ? p0.dataIndex : 0
    const idx1 = typeof p1?.dataIndex === 'number' ? p1.dataIndex : 0
    const barCount = Math.abs(Math.round(idx1 - idx0))

    const t0 = typeof p0?.timestamp === 'number' ? p0.timestamp : 0
    const t1 = typeof p1?.timestamp === 'number' ? p1.timestamp : 0
    const durationText = t0 > 0 && t1 > 0 ? formatDurationVietnamese(t1 - t0) : `${barCount} nến`

    // Sum volume across measured bar span
    const dataList = chart.getDataList()
    const lo = Math.max(0, Math.min(Math.round(idx0), Math.round(idx1)))
    const hi = Math.min(dataList.length - 1, Math.max(Math.round(idx0), Math.round(idx1)))
    let sumVol = 0
    for (let i = lo; i <= hi; i++) {
      sumVol += dataList[i]?.volume ?? 0
    }
    const volText =
      sumVol >= 1_000_000
        ? `${(sumVol / 1_000_000).toFixed(2)}M`
        : sumVol >= 1_000
          ? `${(sumVol / 1_000).toFixed(1)}K`
          : `${Math.round(sumVol)}`

    const accent = isUp ? '#2962FF' : '#F23645'
    const fill = isUp ? 'rgba(41, 98, 255, 0.16)' : 'rgba(242, 54, 69, 0.16)'
    const midX = x + width / 2
    const midY = y + height / 2
    const sign = diff >= 0 ? '+' : ''
    const label = `${sign}${formatChartPrice(chart, diff)} (${sign}${pct.toFixed(2)}%)  |  ${barCount} nến · ${durationText} · Vol ${volText}`

    return [
      {
        type: 'rect',
        attrs: { x, y, width, height },
        styles: {
          style: 'stroke_fill',
          color: fill,
          borderColor: accent,
          borderSize: 1,
        },
      },
      {
        type: 'line',
        ignoreEvent: true,
        attrs: {
          coordinates: [
            { x, y: midY },
            { x: x + width, y: midY },
          ],
        },
        styles: { style: 'dashed', color: accent, size: 1, dashedValue: [3, 3] },
      },
      {
        type: 'line',
        ignoreEvent: true,
        attrs: {
          coordinates: [
            { x: midX, y },
            { x: midX, y: y + height },
          ],
        },
        styles: { style: 'dashed', color: accent, size: 1, dashedValue: [3, 3] },
      },
      {
        type: 'text',
        ignoreEvent: true,
        attrs: {
          x: midX,
          y:
            bounding && bounding.height > 64
              ? isUp
                ? Math.max(24, Math.min(y - 6, bounding.height - 12))
                : Math.min(y + height + 6, Math.max(6, bounding.height - 34))
              : isUp
                ? y - 6
                : y + height + 6,
          text: label,
          align: 'center',
          baseline: isUp ? 'bottom' : 'top',
        },
        styles: {
          style: 'fill',
          color: '#FFFFFF',
          backgroundColor: accent,
          borderRadius: 4,
          paddingLeft: 8,
          paddingRight: 8,
          paddingTop: 4,
          paddingBottom: 4,
          size: 11,
          weight: '600',
        },
      },
    ]
  },
}

export interface BrokerOrderExtendData {
  label: string
  color: string
  dashed?: boolean
  draggable?: boolean
  priority?: number
  prefix?: string
  entryPrice?: number
  side?: 'Long' | 'Short'
  qty?: number
  mult?: number
  isVnd?: boolean
  isBlind?: boolean
}

function parseHexRgb(hex: string): [number, number, number] | null {
  const clean = hex.trim().replace(/^#/, '')
  if (clean.length === 3) {
    const r = Number.parseInt(clean[0]! + clean[0]!, 16)
    const g = Number.parseInt(clean[1]! + clean[1]!, 16)
    const b = Number.parseInt(clean[2]! + clean[2]!, 16)
    return [r, g, b].every(Number.isFinite) ? [r, g, b] : null
  }
  if (clean.length >= 6) {
    const r = Number.parseInt(clean.slice(0, 2), 16)
    const g = Number.parseInt(clean.slice(2, 4), 16)
    const b = Number.parseInt(clean.slice(4, 6), 16)
    return [r, g, b].every(Number.isFinite) ? [r, g, b] : null
  }
  return null
}

function srgbRelativeLuminance(rgb: [number, number, number]): number {
  const toLinear = (c: number) => {
    const s = Math.max(0, Math.min(255, c)) / 255
    return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4
  }
  return 0.2126 * toLinear(rgb[0]) + 0.7152 * toLinear(rgb[1]) + 0.0722 * toLinear(rgb[2])
}

/**
 * Selects `#131722` on bright backgrounds (`#FBC02D`, `#26C6DA`, `#CE93D8`, `#FF9800`)
 * and `#FFFFFF` on dark backgrounds (`#B45309`, `#0E7490`, `#7E22CE`, `#2962FF`, `#047857`, `#C81E1E`)
 * so every chart pill satisfies WCAG AA `>= 4.5:1`.
 */
export function contrastingPillTextColor(bgHex: string): '#131722' | '#FFFFFF' {
  const rgb = parseHexRgb(bgHex)
  if (!rgb) return '#FFFFFF'
  const lumBg = srgbRelativeLuminance(rgb)
  const lumDark = srgbRelativeLuminance([0x13, 0x17, 0x22])
  const contrastWhite = 1.05 / (lumBg + 0.05)
  const contrastDark = (lumBg + 0.05) / (lumDark + 0.05)
  return contrastWhite >= contrastDark ? '#FFFFFF' : '#131722'
}

export const ADJ_CONTROLS_KEEP_OUT_BOTTOM_PX = 40
export const ADJ_CONTROLS_KEEP_OUT_RIGHT_PX = 256
export const VN_BAND_SECONDARY_LANE_RIGHT_PX = 248

const dynamicAdjKeepOutByChartId = new Map<string, number>()

export function setChartAdjKeepOutRightPx(chartId: string, rightPx: number): void {
  if (!chartId) return
  if (!Number.isFinite(rightPx) || rightPx <= 0) {
    dynamicAdjKeepOutByChartId.delete(chartId)
    return
  }
  dynamicAdjKeepOutByChartId.set(chartId, Math.max(120, Math.round(rightPx)))
}

export function clearChartAdjKeepOutRightPx(chartId: string): void {
  if (!chartId) return
  dynamicAdjKeepOutByChartId.delete(chartId)
  clearAutonomousOverlayBoxRegistry(chartId)
}

export function getChartAdjKeepOutRightPx(chartId?: string | null): number {
  if (!chartId) return ADJ_CONTROLS_KEEP_OUT_RIGHT_PX
  return dynamicAdjKeepOutByChartId.get(chartId) ?? ADJ_CONTROLS_KEEP_OUT_RIGHT_PX
}

/**
 * Separates right-edge chart pills into two non-colliding horizontal lanes and dodges
 * the bottom-right `[Trần/Sàn] [Vị thế/KH] [D/S/E] [ADJ]` control bar (`y >= boundingHeight - 40`):
 * - `'primary_order'` (`brokerOrderLine` & `weeklyScenarioBand` — GV, SL, KH, SL·KH, TP, CB, working SL/TP/LO):
 *   anchors at `boundingWidth - 14`, shifting left by `keepOutRightPx` when inside bottom-right keep-out zone.
 * - `'secondary_band'` (`vnPriceBandLine` — TRẦN / TC / SÀN):
 *   anchors in the secondary lane at `boundingWidth - 248` (`>= 234px` left of `primary_order`) and co-shifts
 *   left by the same keep-out offset inside `y >= boundingHeight - 40`, with pill-width-safe left clamping.
 */
export function resolveRightOverlayPillAnchorX(
  lane: 'primary_order' | 'secondary_band',
  boundingWidth: number,
  y: number,
  boundingHeight: number,
  keepOutRightPx: number = ADJ_CONTROLS_KEEP_OUT_RIGHT_PX,
): number {
  const safeMaxX = Math.max(8, boundingWidth - 8)
  const effKeepOutRight =
    Number.isFinite(keepOutRightPx) && keepOutRightPx > 14
      ? keepOutRightPx
      : ADJ_CONTROLS_KEEP_OUT_RIGHT_PX
  const inBottomRightAdjKeepOut =
    boundingHeight > 80 && y >= boundingHeight - ADJ_CONTROLS_KEEP_OUT_BOTTOM_PX
  if (lane === 'secondary_band') {
    if (boundingWidth < 560) {
      // On narrow 4-Grid panes (`< 560px`), unify `TRẦN / TC / SÀN` into the right-edge column
      // so pills never land inside the top-left OHLC/MA legend block or bottom `13:00 Chiều` labels.
      const rightInset = inBottomRightAdjKeepOut ? effKeepOutRight : 14
      const minRightAlignedX = Math.min(safeMaxX, 76)
      return Math.min(safeMaxX, Math.max(minRightAlignedX, boundingWidth - rightInset))
    }
    const keepOutDelta = inBottomRightAdjKeepOut ? effKeepOutRight - 14 : 0
    const secondaryBaseRightPx =
      boundingWidth < 720 ? 164 : VN_BAND_SECONDARY_LANE_RIGHT_PX
    const minRightAlignedX = Math.min(safeMaxX, 76)
    return Math.min(
      safeMaxX,
      Math.max(minRightAlignedX, boundingWidth - (secondaryBaseRightPx + keepOutDelta)),
    )
  }
  const rightInset = inBottomRightAdjKeepOut ? effKeepOutRight : 14
  const minRightAlignedX = Math.min(safeMaxX, 120)
  return Math.min(safeMaxX, Math.max(minRightAlignedX, boundingWidth - rightInset))
}

export function resolveOverlayPillVerticalBounds(
  boundingWidth: number,
  boundingHeight: number,
): { minTopY: number; maxBottomY: number; unifyNarrowLane: boolean } {
  const isCompactHeaderPane = boundingWidth < 720 || boundingHeight < 270
  const minTopY =
    isCompactHeaderPane && boundingHeight >= 130 ? 74 : isCompactHeaderPane ? 48 : 22
  // Reserve `ADJ_CONTROLS_KEEP_OUT_BOTTOM_PX + 2` (`42px`) at the bottom of panes >= 142px tall
  // (including `151px` T3 & `152px` T2 Split-Dock panes at `1280×760`) so right-edge pills stack
  // cleanly above `[Trần/Sàn] [Vị thế/KH] [D/S/E] [ADJ]` instead of jumping 256px left onto candles!
  const bottomReservePx =
    boundingHeight >= 142 ? ADJ_CONTROLS_KEEP_OUT_BOTTOM_PX + 2 : 14
  const maxBottomY = Math.max(minTopY, boundingHeight - bottomReservePx)
  return {
    minTopY,
    maxBottomY,
    unifyNarrowLane: boundingWidth < 560,
  }
}

/**
 * Ultra-compact dense-pill priority culling (`[CHART-02]`):
 * When `availSpan = Math.max(0, maxBottomY - minTopY)` in a lane can fit at most
 * `maxPillsInLane = Math.max(1, Math.floor(availSpan / 18.5) + 1)` non-overlapping `18px` pills,
 * ranks `laneItems` by `(b.priority - a.priority)` (`SL > TRẦN/SÀN > GV > TC > Order > KH > TP/SL·KH > CB`)
 * and keeps only the top `maxPillsInLane` highest-priority pills so pills never overlap!
 */
export function cullDenseLaneVerticalPills(
  items: readonly VerticalPillItem[],
  minTopY: number,
  maxBottomY: number,
): VerticalPillItem[] {
  if (items.length <= 1) return [...items]
  const availSpan = Math.max(0, maxBottomY - minTopY)
  const maxPillsInLane = Math.max(1, Math.floor(availSpan / 18.5) + 1)
  const primary: VerticalPillItem[] = []
  const secondary: VerticalPillItem[] = []
  for (const it of items) {
    if (it.lane === 'secondary_band') secondary.push(it)
    else primary.push(it)
  }
  const keepTop = (laneItems: VerticalPillItem[]): VerticalPillItem[] => {
    if (laneItems.length <= maxPillsInLane) return laneItems
    return [...laneItems]
      .sort((a, b) => b.priority - a.priority || a.id.localeCompare(b.id))
      .slice(0, maxPillsInLane)
  }
  return [...keepTop(primary), ...keepTop(secondary)]
}

export function resolveCoordinatedHorizontalPillY(params: {
  chart: Chart
  yAxis: YAxis | null
  paneId: string
  overlayId: string
  rawY: number
  boundingWidth: number
  boundingHeight: number
}): number | null {
  const { chart, yAxis, paneId, overlayId, rawY, boundingWidth, boundingHeight } = params
  const { minTopY, maxBottomY, unifyNarrowLane } = resolveOverlayPillVerticalBounds(
    boundingWidth,
    boundingHeight,
  )
  const fallbackClamped =
    boundingHeight > 60 ? Math.max(minTopY, Math.min(maxBottomY, rawY)) : rawY
  if (!yAxis || typeof yAxis.convertToPixel !== 'function' || typeof chart.getOverlays !== 'function') {
    return fallbackClamped
  }

  const siblings = chart.getOverlays({ paneId })
  if (!Array.isArray(siblings) || siblings.length <= 1) {
    return fallbackClamped
  }

  const isReverse = Boolean((yAxis as { isReverse?: () => boolean } | null)?.isReverse?.())
  const items: VerticalPillItem[] = []
  for (const ov of siblings) {
    if (!ov || ov.visible === false) continue
    if (
      ov.name !== 'brokerOrderLine' &&
      ov.name !== 'vnPriceBandLine' &&
      ov.name !== 'weeklyScenarioBand'
    ) {
      continue
    }
    if (ov.name === 'weeklyScenarioBand') {
      const v0 = ov.points?.[0]?.value
      const v1 = ov.points?.[1]?.value
      if (typeof v0 !== 'number' || typeof v1 !== 'number') continue
      const py0 = yAxis.convertToPixel(v0)
      const py1 = yAxis.convertToPixel(v1)
      if (!Number.isFinite(py0) || !Number.isFinite(py1)) continue
      const topY = Math.min(py0, py1)
      const bottomY = Math.max(py0, py1)
      if (boundingHeight > 0 && (bottomY < 0 || topY > boundingHeight)) continue
      const midVal = (v0 + v1) / 2
      const ext = ov.extendData as { label?: string; priority?: number } | null | undefined
      items.push({
        id: ov.id,
        rawY: (topY + bottomY) / 2,
        yOrderKey: isReverse ? midVal : -midVal,
        priority: inferHorizontalPillPriority(ext?.label, ext?.priority ?? 70),
        lane: 'primary_order',
      })
    } else {
      const v0 = ov.points?.[0]?.value
      if (typeof v0 !== 'number') continue
      const py = yAxis.convertToPixel(v0)
      if (!Number.isFinite(py)) continue
      if (py < -2 || (boundingHeight > 0 && py > boundingHeight + 2)) continue
      const lane: OverlayPillLane =
        !unifyNarrowLane && ov.name === 'vnPriceBandLine' ? 'secondary_band' : 'primary_order'
      const ext = ov.extendData as { label?: string; tag?: string; priority?: number } | null | undefined
      const priority =
        ov.name === 'vnPriceBandLine'
          ? ext?.tag === 'THAM CHIẾU'
            ? 85
            : 95
          : inferHorizontalPillPriority(ext?.label, ext?.priority)
      items.push({
        id: ov.id,
        rawY: py,
        yOrderKey: isReverse ? v0 : -v0,
        priority,
        lane,
      })
    }
  }

  if (items.length <= 1) return fallbackClamped
  const keptItems = cullDenseLaneVerticalPills(items, minTopY, maxBottomY)
  if (!keptItems.some((it) => it.id === overlayId)) {
    return null
  }
  const solved = solveVerticalPillCollisions(keptItems, {
    minGapPx: 20,
    minTopY,
    maxBottomY,
  })
  return solved.get(overlayId) ?? null
}

export interface CanvasKeepOutRect {
  left: number
  right: number
  top: number
  bottom: number
}

export function computeActiveHorizontalOverlayPillRects(params: {
  chart: Chart | null | undefined
  yAxis: YAxis | null | undefined
  paneId: string
  boundingWidth: number
  boundingHeight: number
}): CanvasKeepOutRect[] {
  const { chart, yAxis, paneId, boundingWidth, boundingHeight } = params
  if (
    !chart ||
    !yAxis ||
    typeof yAxis.convertToPixel !== 'function' ||
    typeof chart.getOverlays !== 'function' ||
    boundingWidth <= 0 ||
    boundingHeight <= 0
  ) {
    return []
  }
  const siblings = chart.getOverlays({ paneId })
  if (!Array.isArray(siblings) || siblings.length === 0) return []

  const { minTopY, maxBottomY, unifyNarrowLane } = resolveOverlayPillVerticalBounds(
    boundingWidth,
    boundingHeight,
  )
  const isReverse = Boolean((yAxis as { isReverse?: () => boolean } | null)?.isReverse?.())
  const items: VerticalPillItem[] = []
  const metaById = new Map<string, { anchorLane: OverlayPillLane; estW: number }>()

  for (const ov of siblings) {
    if (!ov || ov.visible === false) continue
    if (
      ov.name !== 'brokerOrderLine' &&
      ov.name !== 'vnPriceBandLine' &&
      ov.name !== 'weeklyScenarioBand'
    ) {
      continue
    }
    if (ov.name === 'weeklyScenarioBand') {
      const v0 = ov.points?.[0]?.value
      const v1 = ov.points?.[1]?.value
      if (typeof v0 !== 'number' || typeof v1 !== 'number') continue
      const py0 = yAxis.convertToPixel(v0)
      const py1 = yAxis.convertToPixel(v1)
      if (!Number.isFinite(py0) || !Number.isFinite(py1)) continue
      const topY = Math.min(py0, py1)
      const bottomY = Math.max(py0, py1)
      if (bottomY < 0 || topY > boundingHeight) continue
      const midVal = (v0 + v1) / 2
      const ext = ov.extendData as { label?: string; priority?: number } | null | undefined
      const lbl = ext?.label ?? 'KH'
      items.push({
        id: ov.id,
        rawY: (topY + bottomY) / 2,
        yOrderKey: isReverse ? midVal : -midVal,
        priority: inferHorizontalPillPriority(lbl, ext?.priority ?? 70),
        lane: 'primary_order',
      })
      metaById.set(ov.id, {
        anchorLane: 'primary_order',
        estW: Math.max(58, Math.round(lbl.length * 6.5 + 16)),
      })
    } else {
      const v0 = ov.points?.[0]?.value
      if (typeof v0 !== 'number') continue
      const py = yAxis.convertToPixel(v0)
      if (!Number.isFinite(py)) continue
      if (py < -2 || py > boundingHeight + 2) continue
      const anchorLane: OverlayPillLane =
        ov.name === 'vnPriceBandLine' ? 'secondary_band' : 'primary_order'
      const solverLane: OverlayPillLane = unifyNarrowLane ? 'primary_order' : anchorLane
      const ext = ov.extendData as { label?: string; tag?: string; priority?: number } | null | undefined
      const rawTag = ext?.tag === 'THAM CHIẾU' ? 'TC' : ext?.tag
      const valTxt = typeof v0 === 'number' ? formatChartPrice(chart, v0) : ''
      const lbl =
        ov.name === 'vnPriceBandLine'
          ? `${rawTag ?? 'TC'} ${valTxt}`.trim()
          : (ext?.label ?? 'SL 48,000đ')
      const priority =
        anchorLane === 'secondary_band'
          ? ext?.tag === 'THAM CHIẾU'
            ? 85
            : 95
          : inferHorizontalPillPriority(lbl, ext?.priority)
      items.push({
        id: ov.id,
        rawY: py,
        yOrderKey: isReverse ? v0 : -v0,
        priority,
        lane: solverLane,
      })
      metaById.set(ov.id, {
        anchorLane,
        estW: Math.max(56, Math.round(lbl.length * 6.5 + 14)),
      })
    }
  }

  if (items.length === 0) return []
  const keptItems = cullDenseLaneVerticalPills(items, minTopY, maxBottomY)
  if (keptItems.length === 0) return []
  const solved =
    keptItems.length === 1
      ? new Map<string, number>([
          [keptItems[0]!.id, Math.max(minTopY, Math.min(maxBottomY, keptItems[0]!.rawY))],
        ])
      : solveVerticalPillCollisions(keptItems, { minGapPx: 20, minTopY, maxBottomY })

  const keepOutRight = getChartAdjKeepOutRightPx(chart.id)
  const out: CanvasKeepOutRect[] = []
  for (const [id, solvedY] of solved.entries()) {
    const meta = metaById.get(id)
    if (!meta) continue
    const rightX = resolveRightOverlayPillAnchorX(
      meta.anchorLane,
      boundingWidth,
      solvedY,
      boundingHeight,
      keepOutRight,
    )
    out.push({
      left: Math.max(0, rightX - meta.estW - 6),
      right: Math.min(boundingWidth, rightX + 6),
      top: Math.max(0, solvedY - 13),
      bottom: Math.min(boundingHeight, solvedY + 13),
    })
  }
  return out
}

function buildDisplacedPillLeaderTick(
  pillRightX: number,
  _labelText: string,
  rawY: number,
  solvedY: number,
  color: string,
  boundingWidth = 0,
  boundingHeight = 0,
): OverlayFigure | null {
  if (Math.abs(solvedY - rawY) < 3) return null
  // Route the L-shaped leader bracket through the right-edge margin (`pillRightX + 5`, right beside
  // the Y-axis border) instead of the pill's left edge so vertical leader bars NEVER cross top-left
  // OHLC / MA(20,50,200) legend text or float across active candlesticks!
  const rightTickX =
    boundingWidth > 0 ? Math.min(boundingWidth - 3, pillRightX + 5) : pillRightX + 5
  if (rightTickX <= pillRightX + 1) {
    return null
  }
  const legendKeepOutX =
    boundingWidth > 0 && boundingHeight > 0
      ? resolveTopLeftLegendRayStartX(Math.min(rawY, solvedY), boundingWidth, boundingHeight)
      : 0
  if (rightTickX < legendKeepOutX) {
    return null
  }
  return {
    type: 'line',
    ignoreEvent: true,
    attrs: {
      coordinates: [
        { x: rightTickX, y: rawY },
        { x: rightTickX, y: solvedY },
        { x: pillRightX + 1, y: solvedY },
      ],
    },
    styles: {
      style: 'solid',
      color,
      size: 1.15,
    },
  }
}

/**
 * Computes the horizontal starting X coordinate (`lineStartX`) for full-width price rays/bands
 * (`brokerOrderLine`, `vnPriceBandLine`, `weeklyScenarioBand`) so rays that fall inside the
 * top-left header/OHLC/indicator legend box (`0 <= y < maxHeaderY`) start cleanly to the right
 * of each row's fixed `11px` text (`Row 1 ~230px`, `Row 2 OHLC ~392px`, `Row 3 MA(20,50,200) ~456px`,
 * and wrapped `Row 4 MA200 ~140px` on `< 440px` mini-cells).
 */
export function resolveTopLeftLegendRayStartX(
  y: number,
  boundingWidth: number,
  boundingHeight: number,
): number {
  if (!Number.isFinite(y) || boundingWidth <= 80) return 0
  const isCompactHeaderPane = boundingWidth < 720 || boundingHeight < 270
  const maxHeaderY = isCompactHeaderPane ? (boundingWidth < 440 ? 90 : 76) : 70
  if (y < 0 || y >= maxHeaderY) {
    return 0
  }
  const rawKeepOutX = isCompactHeaderPane
    ? y < 22
      ? 236
      : y < 42
        ? 392
        : y < 76
          ? 456
          : 140
    : y < 40
      ? Math.min(Math.round(boundingWidth * 0.58), 520)
      : Math.min(Math.round(boundingWidth * 0.62), 660)
  return Math.max(0, Math.min(Math.max(0, boundingWidth - 6), rawKeepOutX))
}

export function resolveBottomRightControlsRayEndX(
  y: number,
  boundingWidth: number,
  boundingHeight: number,
  keepOutRightPx: number = ADJ_CONTROLS_KEEP_OUT_RIGHT_PX,
): number {
  if (!Number.isFinite(y) || boundingWidth <= 80) return Math.max(0, boundingWidth)
  const effKeepOut =
    Number.isFinite(keepOutRightPx) && keepOutRightPx > 14
      ? keepOutRightPx
      : ADJ_CONTROLS_KEEP_OUT_RIGHT_PX
  // Stop horizontal dashed rays cleanly to the left of `[Trần/Sàn] [Vị thế/KH] [D/S/E] [ADJ]`
  if (boundingHeight >= 90 && y >= boundingHeight - 34) {
    return Math.max(0, boundingWidth - effKeepOut + 10)
  }
  return boundingWidth
}

function buildClippedHorizontalRayFigures(params: {
  y: number
  startX: number
  endX: number
  pillRects: ReadonlyArray<CanvasKeepOutRect>
  styles: Record<string, unknown>
  ignoreEvent?: boolean
}): OverlayFigure[] {
  const { y, startX, endX, pillRects, styles, ignoreEvent } = params
  if (endX - startX < 4) return []
  let segments: Array<[number, number]> = [[startX, endX]]
  for (const r of pillRects) {
    if (y < r.top - 1 || y > r.bottom + 1) continue
    const cutL = r.left - 2
    const cutR = r.right + 2
    const next: Array<[number, number]> = []
    for (const [s, e] of segments) {
      if (cutR <= s || cutL >= e) {
        next.push([s, e])
      } else {
        if (cutL - s >= 5) next.push([s, cutL])
        if (e - cutR >= 5) next.push([cutR, e])
      }
    }
    segments = next
  }
  return segments
    .filter(([s, e]) => e - s >= 7)
    .map(([s, e]) => ({
      type: 'line',
      ...(ignoreEvent ? { ignoreEvent: true } : {}),
      attrs: {
        coordinates: [
          { x: s, y },
          { x: e, y },
        ],
      },
      styles,
    }))
}

export const brokerOrderLine: OverlayTemplate<BrokerOrderExtendData> = {
  name: 'brokerOrderLine',
  totalStep: 2,
  needDefaultPointFigure: false,
  needDefaultXAxisFigure: false,
  needDefaultYAxisFigure: true,
  createPointFigures: ({ chart, coordinates, bounding, overlay, yAxis }) => {
    if (coordinates.length === 0) return []
    const y = coordinates[0].y
    if (y < -2 || (bounding.height > 0 && y > bounding.height + 2)) {
      return []
    }
    const pillY = resolveCoordinatedHorizontalPillY({
      chart,
      yAxis,
      paneId: overlay.paneId || 'candle_pane',
      overlayId: overlay.id,
      rawY: y,
      boundingWidth: bounding.width,
      boundingHeight: bounding.height,
    })
    const ext = overlay.extendData
    const color = ext?.color ?? '#2962FF'
    const priceVal = overlay.points[0]?.value

    let label =
      ext?.label ??
      (typeof priceVal === 'number' ? `LỆNH ${formatChartPrice(chart, priceVal)}` : 'LỆNH CHỜ')

    // Dynamically update label with real-time price & projected PnL while dragging SL / TP / LO (v2.2)!
    if (ext?.draggable && typeof priceVal === 'number' && Number.isFinite(priceVal)) {
      const priceText = formatChartPrice(chart, priceVal)
      if (
        typeof ext.entryPrice === 'number' &&
        typeof ext.qty === 'number' &&
        ext.side
      ) {
        const mult = ext.mult ?? 1
        const dir = ext.side === 'Long' ? 1 : -1
        const projPnl = (priceVal - ext.entryPrice) * ext.qty * mult * dir
        const sign = projPnl >= 0 ? '+' : ''
        const pnlStr = ext.isBlind
          ? `${sign}${projPnl.toFixed(2)} đv`
          : ext.isVnd
            ? `${sign}${Math.round(projPnl).toLocaleString('en-US')} đ`
            : `${sign}$${projPnl.toFixed(2)}`
        label = `⋮⋮ ${ext.prefix ?? 'MỨC'} ${priceText} (${pnlStr})`
      } else if (ext.prefix) {
        label = `⋮⋮ ${ext.prefix} @ ${priceText}`
      }
    }

    const keepOutPx = getChartAdjKeepOutRightPx(chart?.id)
    const lineStartX = resolveTopLeftLegendRayStartX(y, bounding.width, bounding.height)
    const lineEndX = Math.max(
      lineStartX,
      resolveBottomRightControlsRayEndX(y, bounding.width, bounding.height, keepOutPx),
    )
    const pillRects = computeActiveHorizontalOverlayPillRects({
      chart,
      yAxis,
      paneId: overlay.paneId || 'candle_pane',
      boundingWidth: bounding.width,
      boundingHeight: bounding.height,
    })

    const figures: OverlayFigure[] = buildClippedHorizontalRayFigures({
      y,
      startX: lineStartX,
      endX: lineEndX,
      pillRects,
      styles: {
        style: ext?.dashed ? 'dashed' : 'solid',
        color,
        size: ext?.draggable ? 1.8 : 1.5,
        dashedValue: [5, 3],
      },
    })
    if (pillY !== null && Number.isFinite(pillY)) {
      const pillRightX = resolveRightOverlayPillAnchorX(
        'primary_order',
        bounding.width,
        pillY,
        bounding.height,
        keepOutPx,
      )
      const leaderTick = buildDisplacedPillLeaderTick(
        pillRightX,
        label,
        y,
        pillY,
        color,
        bounding.width,
        bounding.height,
      )
      if (leaderTick) {
        figures.push(leaderTick)
      }
      figures.push({
        type: 'text',
        attrs: {
          x: pillRightX,
          y: pillY,
          text: label,
          align: 'right',
          baseline: 'middle',
        },
        styles: {
          style: 'fill',
          color: contrastingPillTextColor(color),
          backgroundColor: color,
          borderRadius: 3,
          paddingLeft: 6,
          paddingRight: 6,
          paddingTop: 2.5,
          paddingBottom: 2.5,
          size: 11,
          weight: '600',
        },
      })
    }
    return figures
  },
}

export interface VnBandExtendData {
  tag: 'TRẦN' | 'THAM CHIẾU' | 'SÀN'
  color: string
}

export const vnPriceBandLine: OverlayTemplate<VnBandExtendData> = {
  name: 'vnPriceBandLine',
  totalStep: 2,
  lock: true,
  needDefaultPointFigure: false,
  needDefaultXAxisFigure: false,
  needDefaultYAxisFigure: false,
  createPointFigures: ({ chart, coordinates, bounding, overlay, yAxis }) => {
    if (coordinates.length === 0) return []
    const y = coordinates[0].y
    if (y < -2 || (bounding.height > 0 && y > bounding.height + 2)) {
      return []
    }
    const pillY = resolveCoordinatedHorizontalPillY({
      chart,
      yAxis,
      paneId: overlay.paneId || 'candle_pane',
      overlayId: overlay.id,
      rawY: y,
      boundingWidth: bounding.width,
      boundingHeight: bounding.height,
    })
    const ext = overlay.extendData
    const color = ext?.color ?? '#FBC02D'
    const tag = ext?.tag ?? 'THAM CHIẾU'
    const shortTag = tag === 'THAM CHIẾU' ? 'TC' : tag
    const val = overlay.points[0]?.value
    const text = typeof val === 'number' ? `${shortTag} ${formatChartPrice(chart, val)}` : shortTag
    const keepOutPx = getChartAdjKeepOutRightPx(chart?.id)
    const lineStartX = resolveTopLeftLegendRayStartX(y, bounding.width, bounding.height)
    const lineEndX = Math.max(
      lineStartX,
      resolveBottomRightControlsRayEndX(y, bounding.width, bounding.height, keepOutPx),
    )
    const pillRects = computeActiveHorizontalOverlayPillRects({
      chart,
      yAxis,
      paneId: overlay.paneId || 'candle_pane',
      boundingWidth: bounding.width,
      boundingHeight: bounding.height,
    })

    const figures: OverlayFigure[] = buildClippedHorizontalRayFigures({
      y,
      startX: lineStartX,
      endX: lineEndX,
      pillRects,
      ignoreEvent: true,
      styles: {
        style: 'dashed',
        color,
        size: 1,
        dashedValue: [4, 4],
      },
    })
    if (pillY !== null && Number.isFinite(pillY)) {
      const pillRightX = resolveRightOverlayPillAnchorX(
        'secondary_band',
        bounding.width,
        pillY,
        bounding.height,
        keepOutPx,
      )
      const leaderTick = buildDisplacedPillLeaderTick(
        pillRightX,
        text,
        y,
        pillY,
        color,
        bounding.width,
        bounding.height,
      )
      if (leaderTick) {
        figures.push(leaderTick)
      }
      figures.push({
        type: 'text',
        ignoreEvent: true,
        attrs: {
          x: pillRightX,
          y: pillY,
          text,
          align: 'right',
          baseline: 'middle',
        },
        styles: {
          style: 'fill',
          color: contrastingPillTextColor(color),
          backgroundColor: color,
          borderRadius: 2,
          paddingLeft: 5,
          paddingRight: 5,
          paddingTop: 1.5,
          paddingBottom: 1.5,
          size: 10.5,
          weight: '600',
        },
      })
    }
    return figures
  },
}

export interface BacktestTradeMarkerExtendData {
  kind: 'buy' | 'sell'
  label: string
  color: string
}

export const backtestTradeMarker: OverlayTemplate<BacktestTradeMarkerExtendData> = {
  name: 'backtestTradeMarker',
  totalStep: 2,
  lock: true,
  needDefaultPointFigure: false,
  needDefaultXAxisFigure: false,
  needDefaultYAxisFigure: false,
  createPointFigures: ({ coordinates, bounding, overlay }) => {
    if (coordinates.length === 0) return []
    const { x, y } = coordinates[0]
    const ext = overlay.extendData
    const isBuy = ext?.kind !== 'sell'
    const color = ext?.color ?? (isBuy ? '#089981' : '#F23645')
    const label = ext?.label ?? (isBuy ? 'MUA' : 'BÁN')

    const arrowTipY = isBuy ? y + 5 : y - 5
    const arrowBaseY = isBuy ? y + 14 : y - 14
    const textY = isBuy ? y + 17 : y - 17
    const estHalfW = Math.max(24, Math.round(label.length * 3.1 + 8))
    const textX =
      bounding.width > 0
        ? Math.max(estHalfW + 4, Math.min(x, Math.max(estHalfW + 4, bounding.width - estHalfW - 6)))
        : x

    return [
      {
        type: 'polygon',
        ignoreEvent: true,
        attrs: {
          coordinates: [
            { x, y: arrowTipY },
            { x: x - 5.5, y: arrowBaseY },
            { x: x + 5.5, y: arrowBaseY },
          ],
        },
        styles: {
          style: 'fill',
          color,
        },
      },
      {
        type: 'text',
        ignoreEvent: true,
        attrs: {
          x: textX,
          y: textY,
          text: label,
          align: 'center',
          baseline: isBuy ? 'top' : 'bottom',
        },
        styles: {
          style: 'fill',
          color: '#FFFFFF',
          backgroundColor: color,
          borderRadius: 2,
          paddingLeft: 4,
          paddingRight: 4,
          paddingTop: 1.5,
          paddingBottom: 1.5,
          size: 9.5,
          weight: '600',
        },
      },
    ]
  },
}

export interface VnSessionBreakExtendData {
  label: string
  kind: 'morning' | 'afternoon' | 'atc'
}

const SESSION_BREAK_LABEL_MIN_GAP_PX = 86

function shouldRenderVnSessionBreakLabel(
  chart: Chart,
  overlayId: string,
  groupId: string,
  paneId: string,
  curX: number,
  boundingWidth: number,
): boolean {
  if (curX < 4 || (boundingWidth > 0 && curX > boundingWidth - 44)) return false
  if (typeof chart?.getOverlays !== 'function' || typeof chart?.convertToPixel !== 'function') {
    return true
  }
  const siblings = chart.getOverlays({ groupId, paneId })
  if (!Array.isArray(siblings) || siblings.length <= 1) return true

  const candidates: Array<{ id: string; x: number; isMorning: boolean; ts: number }> = []
  for (const ov of siblings) {
    if (!ov || ov.visible === false || ov.name !== 'vnSessionBreakLine') continue
    const ts = ov.points?.[0]?.timestamp
    if (typeof ts !== 'number') continue
    const conv = chart.convertToPixel([{ timestamp: ts }], { paneId })
    const pt = Array.isArray(conv) ? conv[0] : conv
    const sx = pt?.x
    if (typeof sx !== 'number' || !Number.isFinite(sx)) continue
    if (sx < 4 || (boundingWidth > 0 && sx > boundingWidth - 44)) continue
    const kind = (ov.extendData as VnSessionBreakExtendData | undefined)?.kind ?? 'morning'
    candidates.push({ id: ov.id, x: sx, isMorning: kind === 'morning', ts })
  }

  candidates.sort((a, b) => a.ts - b.ts || a.x - b.x)
  const acceptedXs: number[] = []
  const acceptedIds = new Set<string>()

  // Pass 1: accept `'morning'` day boundaries spaced >= 58px apart
  for (const c of candidates) {
    if (!c.isMorning) continue
    if (acceptedXs.every((ax) => Math.abs(c.x - ax) >= SESSION_BREAK_LABEL_MIN_GAP_PX)) {
      acceptedXs.push(c.x)
      acceptedIds.add(c.id)
    }
  }
  // Pass 2: accept `'afternoon'` / `'atc'` labels only when >= 58px from every accepted label
  for (const c of candidates) {
    if (c.isMorning) continue
    if (acceptedXs.every((ax) => Math.abs(c.x - ax) >= SESSION_BREAK_LABEL_MIN_GAP_PX)) {
      acceptedXs.push(c.x)
      acceptedIds.add(c.id)
    }
  }
  return acceptedIds.has(overlayId)
}

export const vnSessionBreakLine: OverlayTemplate<VnSessionBreakExtendData> = {
  name: 'vnSessionBreakLine',
  totalStep: 2,
  lock: true,
  needDefaultPointFigure: false,
  needDefaultXAxisFigure: false,
  needDefaultYAxisFigure: false,
  createPointFigures: ({ chart, coordinates, bounding, overlay, yAxis }) => {
    if (coordinates.length === 0) return []
    const { x } = coordinates[0]
    const ext = overlay.extendData
    const kind = ext?.kind ?? 'morning'
    const lineColor =
      kind === 'morning'
        ? 'rgba(41, 98, 255, 0.28)'
        : kind === 'afternoon'
          ? 'rgba(251, 192, 45, 0.28)'
          : 'rgba(171, 71, 188, 0.30)'
    const textColor =
      kind === 'morning' ? '#6B9BFF' : kind === 'afternoon' ? '#FBC02D' : '#CE93D8'

    const figures: OverlayFigure[] = [
      {
        type: 'line',
        ignoreEvent: true,
        attrs: {
          coordinates: [
            { x, y: 0 },
            { x, y: bounding.height },
          ],
        },
        styles: {
          style: 'dashed',
          color: lineColor,
          size: 1,
          dashedValue: kind === 'morning' ? [4, 4] : [2, 4],
        },
      },
    ]

    if (
      ext?.label &&
      shouldRenderVnSessionBreakLabel(
        chart,
        overlay.id,
        overlay.groupId || 'vn_session_breaks',
        overlay.paneId || 'candle_pane',
        x,
        bounding.width,
      )
    ) {
      const labelBottomY = Math.max(20, bounding.height - 8)
      const labelTopY = labelBottomY - 16
      const labelLeftX = x + 2
      const labelRightX = labelLeftX + Math.max(52, Math.round(ext.label.length * 6.2 + 8))
      const pillRects = computeActiveHorizontalOverlayPillRects({
        chart,
        yAxis,
        paneId: overlay.paneId || 'candle_pane',
        boundingWidth: bounding.width,
        boundingHeight: bounding.height,
      })
      const collidesWithPill = pillRects.some(
        (r) =>
          labelRightX >= r.left - 3 &&
          labelLeftX <= r.right + 3 &&
          labelBottomY >= r.top - 2 &&
          labelTopY <= r.bottom + 2,
      )
      if (!collidesWithPill) {
        figures.push({
          type: 'text',
          ignoreEvent: true,
          attrs: {
            x: x + 3,
            y: labelBottomY,
            text: ext.label,
            align: 'left',
            baseline: 'bottom',
          },
          styles: {
            style: 'fill',
            color: textColor,
            backgroundColor: 'rgba(19, 23, 34, 0.65)',
            borderRadius: 2,
            paddingLeft: 3,
            paddingRight: 3,
            paddingTop: 1,
            paddingBottom: 1,
            size: 10,
            weight: '500',
          },
        })
      }
    }

    return figures
  },
}

export interface CorporateEventExtendData {
  kind: 'dividend' | 'split' | 'earnings' | string
  label: string
  detail: string
  date: string
}

export const corporateEventMarker: OverlayTemplate<CorporateEventExtendData> = {
  name: 'corporateEventMarker',
  totalStep: 2,
  lock: true,
  needDefaultPointFigure: false,
  needDefaultXAxisFigure: false,
  needDefaultYAxisFigure: false,
  createPointFigures: ({ coordinates, bounding, overlay }) => {
    if (coordinates.length === 0) return []
    const { x } = coordinates[0]
    const ext = overlay.extendData
    const kind = (ext?.kind ?? 'D').toUpperCase()
    const isSplit = kind === 'S' || kind === 'SPLIT'
    const isEarnings = kind === 'E' || kind === 'EARNINGS'
    const glyph = isSplit ? 'S' : isEarnings ? 'E' : 'D'
    const color = isSplit ? '#AB47BC' : isEarnings ? '#2962FF' : '#089981'
    const y = Math.max(16, bounding.height - 16)

    return [
      {
        type: 'circle',
        ignoreEvent: true,
        attrs: { x, y, r: 9 },
        styles: {
          style: 'stroke_fill',
          color: 'rgba(19, 23, 34, 0.92)',
          borderColor: color,
          borderSize: 1.5,
        },
      },
      {
        type: 'text',
        ignoreEvent: true,
        attrs: {
          x,
          y: y + 0.5,
          text: glyph,
          align: 'center',
          baseline: 'middle',
        },
        styles: {
          style: 'fill',
          color,
          size: 10,
          weight: '700',
        },
      },
    ]
  },
}

export interface AutonomousCampaignZoneExtendData {
  headerText: string
  entryLabel: string
  tpLabel: string
  slLabel: string
  isProfit: boolean
  isOpen: boolean
}

const autonomousOverlayBoxRegistry = new Map<string, Map<string, CanvasKeepOutRect[]>>()

export function clearAutonomousOverlayBoxRegistry(chartId?: string): void {
  if (!chartId) {
    autonomousOverlayBoxRegistry.clear()
    return
  }
  const prefix = `${chartId}:`
  for (const key of autonomousOverlayBoxRegistry.keys()) {
    if (key.startsWith(prefix)) {
      autonomousOverlayBoxRegistry.delete(key)
    }
  }
}

function resolveAutonomousOverlayScopeMap(
  chart: Chart | null | undefined,
  paneId: string | undefined,
): Map<string, CanvasKeepOutRect[]> {
  const effPaneId = paneId || 'candle_pane'
  const scopeKey = `${chart?.id ?? 'default'}:${effPaneId}`
  let map = autonomousOverlayBoxRegistry.get(scopeKey)
  if (!map) {
    map = new Map()
    autonomousOverlayBoxRegistry.set(scopeKey, map)
  }
  if (chart && typeof chart.getOverlays === 'function') {
    const live = chart.getOverlays({ paneId: effPaneId })
    if (Array.isArray(live) && live.length > 0) {
      const liveIds = new Set<string>()
      for (const item of live) {
        if (item && typeof item.id === 'string' && item.id.length > 0) {
          liveIds.add(item.id)
        }
      }
      if (liveIds.size > 0) {
        for (const existingKey of map.keys()) {
          if (!existingKey.startsWith('anon:') && !liveIds.has(existingKey)) {
            map.delete(existingKey)
          }
        }
      }
    }
  }
  return map
}

function resolveAutonomousLabelMinTopY(leftEdgeX: number, boundingHeight: number): number {
  return boundingHeight > 140 && leftEdgeX < 360 ? 78 : 26
}

function autonomousBoxesOverlap(
  left: number,
  right: number,
  top: number,
  bottom: number,
  other: CanvasKeepOutRect,
  padPx = 2,
): boolean {
  return (
    left - padPx < other.right &&
    right + padPx > other.left &&
    top - padPx < other.bottom &&
    bottom + padPx > other.top
  )
}

export const autonomousCampaignZone: OverlayTemplate<AutonomousCampaignZoneExtendData> = {
  name: 'autonomousCampaignZone',
  totalStep: 6,
  lock: true,
  needDefaultPointFigure: false,
  needDefaultXAxisFigure: false,
  needDefaultYAxisFigure: false,
  createPointFigures: ({ chart, coordinates, bounding, overlay }) => {
    if (coordinates.length < 3) return []
    const cEntry = coordinates[0]
    const cTpEnd = coordinates[1]
    const cSl = coordinates[2]
    const cExit = coordinates[3]
    const cInitEntry = coordinates[4] ?? cEntry
    const ext = overlay.extendData

    const rawMinX = Math.min(cEntry.x, cTpEnd.x, cExit?.x ?? cEntry.x)
    const rawMaxX = Math.max(cEntry.x, cTpEnd.x, cExit?.x ?? cTpEnd.x)
    const x1 = Math.min(cEntry.x, cTpEnd.x)
    const x2 = Math.max(Math.max(cEntry.x, cTpEnd.x), x1 + 68)
    const width = x2 - x1

    const ovKey =
      typeof overlay.id === 'string' && overlay.id.length > 0
        ? overlay.id
        : `anon:zone:${ext?.headerText ?? ''}:${Math.round(x1)}`
    const scopeMap = resolveAutonomousOverlayScopeMap(chart, overlay.paneId)

    const entryY = cEntry.y
    const tpY = cTpEnd.y
    const slY = cSl.y

    const tpTop = Math.min(entryY, tpY)
    const tpHeight = Math.max(2, Math.abs(tpY - entryY))
    const slTop = Math.min(entryY, slY)
    const slHeight = Math.max(2, Math.abs(slY - entryY))
    const zoneTopY = Math.min(tpTop, slTop)
    const zoneBotY = Math.max(tpTop + tpHeight, slTop + slHeight)

    if (
      (bounding.width > 0 && (rawMaxX < -12 || rawMinX > bounding.width + 12)) ||
      (bounding.height > 0 && (zoneBotY < 0 || zoneTopY > bounding.height))
    ) {
      scopeMap.delete(ovKey)
      return []
    }

    const peerZoneRects: CanvasKeepOutRect[] = []
    for (const [k, rects] of scopeMap.entries()) {
      if (k !== ovKey) {
        peerZoneRects.push(...rects)
      }
    }
    const zoneRects: CanvasKeepOutRect[] = []

    const isProfit = ext?.isProfit ?? true
    const adjKeepOutRight = getChartAdjKeepOutRightPx(chart?.id)
    const resolveZoneBadgePos = (
      rawX: number,
      rawY: number,
      align: 'left' | 'right',
      baseline: 'top' | 'bottom',
      text: string,
      pillH = 17,
      clampIntoVerticalSafeBand = false,
    ): { x: number; y: number } | null => {
      if (
        !Number.isFinite(rawX) ||
        !Number.isFinite(rawY) ||
        rawX < -12 ||
        (bounding.width > 0 && rawX > bounding.width + 12)
      ) {
        return null
      }
      if (
        !clampIntoVerticalSafeBand &&
        (rawY < 8 || (bounding.height > 0 && rawY > bounding.height - 8))
      ) {
        return null
      }
      const estW = Math.max(36, Math.round(text.length * 5.9 + 12))
      const clampedX =
        bounding.width > 0
          ? align === 'right'
            ? Math.max(estW + 6, Math.min(rawX, bounding.width - 8))
            : Math.max(6, Math.min(rawX, Math.max(6, bounding.width - estW - 8)))
          : rawX
      const leftEdge = align === 'right' ? clampedX - estW : clampedX
      const rightEdge = leftEdge + estW
      const minTopY = resolveAutonomousLabelMinTopY(leftEdge, bounding.height)
      const maxBottomY =
        bounding.height > 0 ? Math.max(minTopY + pillH, bounding.height - 8) : 9999
      const rawTop = baseline === 'bottom' ? rawY - pillH : rawY
      if (
        !clampIntoVerticalSafeBand &&
        (rawTop < 6 || (bounding.height > 0 && rawTop + pillH > bounding.height - 6))
      ) {
        return null
      }
      const baseTop = Math.max(minTopY, Math.min(rawTop, maxBottomY - pillH))
      const candTops = clampIntoVerticalSafeBand
        ? [baseTop, baseTop + 22, baseTop - 22, baseTop + 44]
        : [baseTop]
      let chosenTop: number | null = null
      for (const candTop of candTops) {
        if (candTop < minTopY || (bounding.height > 0 && candTop + pillH > maxBottomY)) {
          continue
        }
        if (
          bounding.height > 80 &&
          bounding.width > 0 &&
          candTop + pillH >= bounding.height - 38 &&
          rightEdge >= bounding.width - adjKeepOutRight
        ) {
          continue
        }
        const collides =
          zoneRects.some((r) =>
            autonomousBoxesOverlap(leftEdge, rightEdge, candTop, candTop + pillH, r, 2),
          ) ||
          peerZoneRects.some((r) =>
            autonomousBoxesOverlap(leftEdge, rightEdge, candTop, candTop + pillH, r, 2),
          )
        if (!collides) {
          chosenTop = candTop
          break
        }
      }
      if (chosenTop === null) {
        if (!clampIntoVerticalSafeBand) return null
        if (
          bounding.height > 80 &&
          bounding.width > 0 &&
          baseTop + pillH >= bounding.height - 38 &&
          rightEdge >= bounding.width - adjKeepOutRight
        ) {
          return null
        }
        chosenTop = baseTop
      }
      zoneRects.push({
        left: leftEdge,
        right: rightEdge,
        top: chosenTop,
        bottom: chosenTop + pillH,
      })
      return {
        x: clampedX,
        y: baseline === 'bottom' ? chosenTop + pillH : chosenTop,
      }
    }

    const figures: OverlayFigure[] = [
      {
        type: 'rect',
        ignoreEvent: true,
        attrs: { x: x1, y: tpTop, width, height: tpHeight },
        styles: {
          style: 'stroke_fill',
          color: 'rgba(8, 153, 129, 0.13)',
          borderColor: 'rgba(8, 153, 129, 0.65)',
          borderSize: 1,
        },
      },
      {
        type: 'rect',
        ignoreEvent: true,
        attrs: { x: x1, y: slTop, width, height: slHeight },
        styles: {
          style: 'stroke_fill',
          color: 'rgba(242, 54, 69, 0.14)',
          borderColor: 'rgba(242, 54, 69, 0.65)',
          borderSize: 1,
        },
      },
      {
        type: 'line',
        ignoreEvent: true,
        attrs: {
          coordinates: [
            { x: x1, y: entryY },
            { x: x2, y: entryY },
          ],
        },
        styles: {
          style: 'solid',
          color: '#00BFA5',
          size: 1.5,
        },
      },
    ]

    if (cExit) {
      figures.push({
        type: 'line',
        ignoreEvent: true,
        attrs: {
          coordinates: [
            { x: cInitEntry.x, y: cInitEntry.y },
            { x: cExit.x, y: cExit.y },
          ],
        },
        styles: {
          style: 'dashed',
          color: isProfit ? '#10B981' : '#F23645',
          size: 1.5,
          dashedValue: [5, 4],
        },
      })
    }

    if (ext?.headerText) {
      const pos = resolveZoneBadgePos(
        x1 + 4,
        tpTop - 5,
        'left',
        'bottom',
        ext.headerText,
        18,
        true,
      )
      if (pos) {
        figures.push({
          type: 'text',
          ignoreEvent: true,
          attrs: {
            x: pos.x,
            y: pos.y,
            text: ext.headerText,
            align: 'left',
            baseline: 'bottom',
          },
          styles: {
            style: 'fill',
            color: '#F8FAFC',
            backgroundColor: isProfit ? 'rgba(8, 153, 129, 0.92)' : 'rgba(242, 54, 69, 0.92)',
            borderRadius: 3,
            paddingLeft: 6,
            paddingRight: 6,
            paddingTop: 2.5,
            paddingBottom: 2.5,
            size: 10,
            weight: '700',
          },
        })
      }
    }

    if (ext?.tpLabel) {
      const pos = resolveZoneBadgePos(x2 - 4, tpTop + 3, 'right', 'top', ext.tpLabel, 16, false)
      if (pos) {
        figures.push({
          type: 'text',
          ignoreEvent: true,
          attrs: {
            x: pos.x,
            y: pos.y,
            text: ext.tpLabel,
            align: 'right',
            baseline: 'top',
          },
          styles: {
            style: 'fill',
            color: '#A7F3D0',
            backgroundColor: 'rgba(15, 23, 42, 0.80)',
            borderRadius: 2,
            paddingLeft: 4,
            paddingRight: 4,
            paddingTop: 1,
            paddingBottom: 1,
            size: 9.5,
            weight: '600',
          },
        })
      }
    }

    if (ext?.entryLabel) {
      const pos = resolveZoneBadgePos(
        x2 - 4,
        entryY - 2,
        'right',
        'bottom',
        ext.entryLabel,
        16,
        false,
      )
      if (pos) {
        figures.push({
          type: 'text',
          ignoreEvent: true,
          attrs: {
            x: pos.x,
            y: pos.y,
            text: ext.entryLabel,
            align: 'right',
            baseline: 'bottom',
          },
          styles: {
            style: 'fill',
            color: '#5EEAD4',
            backgroundColor: 'rgba(15, 23, 42, 0.84)',
            borderRadius: 2,
            paddingLeft: 4,
            paddingRight: 4,
            paddingTop: 1,
            paddingBottom: 1,
            size: 9.5,
            weight: '600',
          },
        })
      }
    }

    if (ext?.slLabel) {
      const pos = resolveZoneBadgePos(
        x2 - 4,
        slTop + slHeight - 3,
        'right',
        'bottom',
        ext.slLabel,
        16,
        false,
      )
      if (pos) {
        figures.push({
          type: 'text',
          ignoreEvent: true,
          attrs: {
            x: pos.x,
            y: pos.y,
            text: ext.slLabel,
            align: 'right',
            baseline: 'bottom',
          },
          styles: {
            style: 'fill',
            color: '#FCA5A5',
            backgroundColor: 'rgba(15, 23, 42, 0.80)',
            borderRadius: 2,
            paddingLeft: 4,
            paddingRight: 4,
            paddingTop: 1,
            paddingBottom: 1,
            size: 9.5,
            weight: '600',
          },
        })
      }
    }

    scopeMap.set(ovKey, zoneRects)
    return figures
  },
}

export interface AutonomousSlRatchetExtendData {
  stepLabels: string[]
}

export const autonomousSlRatchetLine: OverlayTemplate<AutonomousSlRatchetExtendData> = {
  name: 'autonomousSlRatchetLine',
  totalStep: 12,
  lock: true,
  needDefaultPointFigure: false,
  needDefaultXAxisFigure: false,
  needDefaultYAxisFigure: false,
  createPointFigures: ({ chart, coordinates, bounding, overlay }) => {
    if (coordinates.length < 2) return []
    let minX = Infinity
    let maxX = -Infinity
    for (const c of coordinates) {
      if (c.x < minX) minX = c.x
      if (c.x > maxX) maxX = c.x
    }
    if (bounding.width > 0 && (maxX < -12 || minX > bounding.width + 12)) {
      return []
    }
    const stepCoords: Array<{ x: number; y: number }> = []
    for (let i = 0; i < coordinates.length; i++) {
      const cur = coordinates[i]
      if (i > 0) {
        const prev = coordinates[i - 1]
        stepCoords.push({ x: cur.x, y: prev.y })
      }
      stepCoords.push({ x: cur.x, y: cur.y })
    }

    const figures: OverlayFigure[] = [
      {
        type: 'line',
        ignoreEvent: true,
        attrs: { coordinates: stepCoords },
        styles: {
          style: 'dashed',
          color: '#F59E0B',
          size: 1.75,
          dashedValue: [4, 3],
        },
      },
    ]

    const adjKeepOutRight = getChartAdjKeepOutRightPx(chart?.id)
    const labels = overlay.extendData?.stepLabels ?? []
    for (let i = 1; i < coordinates.length - 1; i++) {
      const lbl = labels[i]
      if (!lbl) continue
      const pt = coordinates[i]
      if (
        !Number.isFinite(pt.x) ||
        !Number.isFinite(pt.y) ||
        pt.x < -12 ||
        (bounding.width > 0 && pt.x > bounding.width - 8) ||
        pt.y < 8 ||
        (bounding.height > 0 && pt.y > bounding.height - 8)
      ) {
        continue
      }
      const estW = Math.max(36, Math.round(lbl.length * 5.4 + 8))
      const clampedX =
        bounding.width > 0
          ? Math.max(4, Math.min(pt.x + 4, Math.max(4, bounding.width - estW - 8)))
          : pt.x + 4
      if (
        bounding.height > 80 &&
        bounding.width > 0 &&
        pt.y >= bounding.height - 38 &&
        clampedX + estW >= bounding.width - adjKeepOutRight
      ) {
        continue
      }
      figures.push(
        {
          type: 'circle',
          ignoreEvent: true,
          attrs: { x: pt.x, y: pt.y, r: 3.5 },
          styles: {
            style: 'stroke_fill',
            color: '#F59E0B',
            borderColor: '#131722',
            borderSize: 1,
          },
        },
        {
          type: 'text',
          ignoreEvent: true,
          attrs: {
            x: clampedX,
            y: pt.y + 3,
            text: lbl,
            align: 'left',
            baseline: 'top',
          },
          styles: {
            style: 'fill',
            color: '#FDE68A',
            backgroundColor: 'rgba(24, 24, 27, 0.86)',
            borderRadius: 2,
            paddingLeft: 4,
            paddingRight: 4,
            paddingTop: 1,
            paddingBottom: 1,
            size: 9,
            weight: '600',
          },
        },
      )
    }

    return figures
  },
}

export interface AutonomousEventPinExtendData {
  actionKind: string
  badgeText: string
  color: string
  placeBelow: boolean
  isFocused: boolean
  stackOffsetIndex?: number
}

export const autonomousEventPin: OverlayTemplate<AutonomousEventPinExtendData> = {
  name: 'autonomousEventPin',
  totalStep: 2,
  lock: true,
  needDefaultPointFigure: false,
  needDefaultXAxisFigure: false,
  needDefaultYAxisFigure: false,
  createPointFigures: ({ chart, coordinates, bounding, overlay }) => {
    if (coordinates.length === 0) return []
    const { x, y } = coordinates[0]
    const ext = overlay.extendData
    const ovKey =
      typeof overlay.id === 'string' && overlay.id.length > 0
        ? overlay.id
        : `anon:pin:${ext?.badgeText ?? ''}:${Math.round(x)}:${Math.round(y)}`
    const scopeMap = resolveAutonomousOverlayScopeMap(chart, overlay.paneId)
    if (
      !Number.isFinite(x) ||
      !Number.isFinite(y) ||
      x < -12 ||
      (bounding.width > 0 && x > bounding.width + 12) ||
      y < 8 ||
      (bounding.height > 0 && y > bounding.height - 8)
    ) {
      scopeMap.delete(ovKey)
      return []
    }
    scopeMap.delete(ovKey)
    const peerRects: CanvasKeepOutRect[] = []
    for (const [k, rects] of scopeMap.entries()) {
      if (k !== ovKey) {
        peerRects.push(...rects)
      }
    }

    const requestedBelow = ext?.placeBelow ?? true
    const isFocused = Boolean(ext?.isFocused)
    const color = ext?.color ?? '#089981'
    const badgeText = ext?.badgeText ?? ''
    const fullBadgeText = isFocused ? `★ ${badgeText}` : badgeText
    const pillH = isFocused ? 19 : 17
    const estHalfW = Math.max(20, Math.round(fullBadgeText.length * 3.15 + 8))
    const adjKeepOutRight = getChartAdjKeepOutRightPx(chart?.id)
    const stackShift = (ext?.stackOffsetIndex ?? 0) * 20
    const badgeX =
      bounding.width > 0
        ? Math.max(
            estHalfW + 6,
            Math.min(x, Math.max(estHalfW + 6, bounding.width - estHalfW - 8)),
          )
        : x
    const badgeLeft = badgeX - estHalfW
    const badgeRight = badgeX + estHalfW
    const minTopY = resolveAutonomousLabelMinTopY(badgeLeft, bounding.height)
    const maxBottomY =
      bounding.height > 0 ? Math.max(minTopY + pillH, bounding.height - 8) : 9999

    const hitsBottomRightAdj = (candTop: number): boolean =>
      bounding.height > 80 &&
      bounding.width > 0 &&
      candTop + pillH >= bounding.height - 38 &&
      badgeRight >= bounding.width - adjKeepOutRight

    const wouldCollideBottomRightAdj =
      requestedBelow && hitsBottomRightAdj(y + 18 + stackShift)
    const prefBelow = wouldCollideBottomRightAdj ? false : requestedBelow

    const unshiftedNaturalTop = prefBelow
      ? y + 18 + stackShift
      : y - 18 - stackShift - pillH
    const baseTop = Math.max(minTopY, Math.min(unshiftedNaturalTop, maxBottomY - pillH))
    const flipNaturalTop = !prefBelow ? y + 22 : y - 22 - pillH
    const flipTop = Math.max(minTopY, Math.min(flipNaturalTop, maxBottomY - pillH))

    const dir = prefBelow ? 1 : -1
    const flipDir = !prefBelow ? 1 : -1
    const candidates: Array<{ sideBelow: boolean; top: number }> = [
      { sideBelow: prefBelow, top: baseTop },
      { sideBelow: prefBelow, top: baseTop + dir * 24 },
      { sideBelow: !prefBelow, top: flipTop },
      { sideBelow: prefBelow, top: baseTop + dir * 48 },
      { sideBelow: !prefBelow, top: flipTop + flipDir * 24 },
      { sideBelow: prefBelow, top: baseTop - dir * 24 },
      { sideBelow: prefBelow, top: baseTop + dir * 72 },
      { sideBelow: !prefBelow, top: flipTop + flipDir * 48 },
    ]

    const isValidCandidate = (candTop: number): boolean => {
      if (candTop < minTopY) return false
      if (bounding.height > 0 && candTop + pillH > maxBottomY) return false
      if (hitsBottomRightAdj(candTop)) return false
      return !peerRects.some((r) =>
        autonomousBoxesOverlap(badgeLeft, badgeRight, candTop, candTop + pillH, r, 2),
      )
    }

    let chosenSideBelow = prefBelow
    let chosenTop: number | null = null
    for (const cand of candidates) {
      if (isValidCandidate(cand.top)) {
        chosenSideBelow = cand.sideBelow
        chosenTop = cand.top
        break
      }
    }
    if (chosenTop === null && bounding.height > 0) {
      for (let scanTop = minTopY; scanTop <= maxBottomY - pillH; scanTop += 6) {
        if (isValidCandidate(scanTop)) {
          chosenSideBelow = scanTop >= y
          chosenTop = scanTop
          break
        }
      }
    }
    if (chosenTop === null) {
      chosenSideBelow = prefBelow
      chosenTop = hitsBottomRightAdj(baseTop)
        ? Math.max(minTopY, bounding.height - 39 - pillH)
        : baseTop
    }

    scopeMap.set(ovKey, [
      {
        left: badgeLeft,
        right: badgeRight,
        top: chosenTop,
        bottom: chosenTop + pillH,
      },
    ])

    const placeBelow = chosenSideBelow
    const textY = placeBelow ? chosenTop : chosenTop + pillH
    const tipY = placeBelow ? y + 6 : y - 6
    const baseY = placeBelow ? tipY + 9 : tipY - 9
    const needsConnector =
      Math.abs(chosenTop - unshiftedNaturalTop) >= 10 ||
      placeBelow !== prefBelow ||
      Math.abs(badgeX - x) >= 12

    const figures: OverlayFigure[] = []

    if (isFocused) {
      figures.push(
        {
          type: 'line',
          ignoreEvent: true,
          attrs: {
            coordinates: [
              { x, y: 0 },
              { x, y: bounding.height },
            ],
          },
          styles: {
            style: 'dashed',
            color: 'rgba(251, 191, 36, 0.42)',
            size: 1.25,
            dashedValue: [3, 3],
          },
        },
        {
          type: 'circle',
          ignoreEvent: true,
          attrs: { x, y, r: 9 },
          styles: {
            style: 'stroke_fill',
            color: 'rgba(251, 191, 36, 0.22)',
            borderColor: '#FBBF24',
            borderSize: 2,
          },
        },
      )
    }

    if (needsConnector) {
      figures.push({
        type: 'line',
        ignoreEvent: true,
        attrs: {
          coordinates: [
            { x, y },
            { x: badgeX, y: textY },
          ],
        },
        styles: {
          style: 'dashed',
          color: isFocused ? '#FBBF24' : color,
          size: 1,
          dashedValue: [3, 2],
        },
      })
    }

    figures.push(
      {
        type: 'circle',
        ignoreEvent: true,
        attrs: { x, y, r: isFocused ? 4.2 : 3.2 },
        styles: {
          style: 'stroke_fill',
          color,
          borderColor: '#FFFFFF',
          borderSize: 1,
        },
      },
      {
        type: 'polygon',
        ignoreEvent: true,
        attrs: {
          coordinates: [
            { x, y: tipY },
            { x: x - 5.5, y: baseY },
            { x: x + 5.5, y: baseY },
          ],
        },
        styles: {
          style: 'fill',
          color: isFocused ? '#FBBF24' : color,
        },
      },
      {
        type: 'text',
        ignoreEvent: true,
        attrs: {
          x: badgeX,
          y: textY,
          text: fullBadgeText,
          align: 'center',
          baseline: placeBelow ? 'top' : 'bottom',
        },
        styles: {
          style: 'stroke_fill',
          color: '#FFFFFF',
          backgroundColor: color,
          borderColor: isFocused ? '#FBBF24' : color,
          borderSize: isFocused ? 1.5 : 0,
          borderRadius: 3,
          paddingLeft: 5,
          paddingRight: 5,
          paddingTop: 2,
          paddingBottom: 2,
          size: isFocused ? 10.5 : 9.5,
          weight: '700',
        },
      },
    )

    return figures
  },
}

export interface WeeklyScenarioBandExtendData {
  label: string
  borderColor: string
  fillColor: string
  badgeBgColor: string
  priority?: number
}

export const weeklyScenarioBand: OverlayTemplate<WeeklyScenarioBandExtendData> = {
  name: 'weeklyScenarioBand',
  totalStep: 3,
  lock: true,
  needDefaultPointFigure: false,
  needDefaultXAxisFigure: false,
  needDefaultYAxisFigure: false,
  createPointFigures: ({ chart, coordinates, bounding, overlay, yAxis }) => {
    if (coordinates.length < 2) return []
    const y0 = coordinates[0].y
    const y1 = coordinates[1].y
    if (!Number.isFinite(y0) || !Number.isFinite(y1)) return []
    const topY = Math.min(y0, y1)
    const bottomY = Math.max(y0, y1)
    // Skip canvas draw figures completely when the planned band lies outside the visible 200-bar price scale
    if (bounding.height > 0 && (bottomY < 0 || topY > bounding.height)) {
      return []
    }
    const bandHeight = Math.max(2, bottomY - topY)
    const rawCenterY = topY + bandHeight / 2
    const labelY = resolveCoordinatedHorizontalPillY({
      chart,
      yAxis,
      paneId: overlay.paneId || 'candle_pane',
      overlayId: overlay.id,
      rawY: rawCenterY,
      boundingWidth: bounding.width,
      boundingHeight: bounding.height,
    })
    const ext = overlay.extendData
    const borderColor = ext?.borderColor ?? '#089981'
    const fillColor = ext?.fillColor ?? 'rgba(8, 153, 129, 0.13)'
    const badgeBgColor = ext?.badgeBgColor ?? borderColor
    const label = ext?.label ?? 'Kế hoạch Tuần'
    const keepOutPx = getChartAdjKeepOutRightPx(chart?.id)
    const bandStartX = resolveTopLeftLegendRayStartX(topY, bounding.width, bounding.height)

    const figures: OverlayFigure[] = [
      {
        type: 'rect',
        ignoreEvent: true,
        attrs: {
          x: bandStartX,
          y: topY,
          width: Math.max(0, bounding.width - bandStartX),
          height: bandHeight,
        },
        styles: {
          style: 'stroke_fill',
          color: fillColor,
          borderColor,
          borderSize: 1,
        },
      },
    ]
    if (labelY !== null && Number.isFinite(labelY)) {
      const pillRightX = resolveRightOverlayPillAnchorX(
        'primary_order',
        bounding.width,
        labelY,
        bounding.height,
        keepOutPx,
      )
      const leaderTick = buildDisplacedPillLeaderTick(
        pillRightX,
        label,
        rawCenterY,
        labelY,
        badgeBgColor,
        bounding.width,
        bounding.height,
      )
      if (leaderTick) {
        figures.push(leaderTick)
      }
      figures.push({
        type: 'text',
        ignoreEvent: true,
        attrs: {
          x: pillRightX,
          y: labelY,
          text: label,
          align: 'right',
          baseline: 'middle',
        },
        styles: {
          style: 'fill',
          color: contrastingPillTextColor(badgeBgColor),
          backgroundColor: badgeBgColor,
          borderRadius: 3,
          paddingLeft: 6,
          paddingRight: 6,
          paddingTop: 2.5,
          paddingBottom: 2.5,
          size: 11,
          weight: '600',
        },
      })
    }
    return figures
  },
}

export const TRADINGVIEW_CUSTOM_OVERLAYS: OverlayTemplate[] = [
  longPosition,
  shortPosition,
  priceDateRange,
  brokerOrderLine as OverlayTemplate,
  vnPriceBandLine as OverlayTemplate,
  backtestTradeMarker as OverlayTemplate,
  vnSessionBreakLine as OverlayTemplate,
  corporateEventMarker as OverlayTemplate,
  autonomousCampaignZone as OverlayTemplate,
  autonomousSlRatchetLine as OverlayTemplate,
  autonomousEventPin as OverlayTemplate,
  weeklyScenarioBand as OverlayTemplate,
]
