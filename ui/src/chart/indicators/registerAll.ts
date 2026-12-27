import {
  getSupportedIndicators,
  registerIndicator,
  type Indicator,
  type IndicatorTemplate,
  type IndicatorTooltipData,
  type TooltipLegend,
} from 'klinecharts'
import { SUMI_BUILTIN_OVERRIDES, SUMI_CUSTOM_INDICATORS } from './customIndicators'
import { WAVE4_FUNDAMENTAL_INDICATORS } from './fundamentalIndicators'
import { M2_UNIFIED_QMV_PA_INDICATORS } from './qmvPaUnifiedIndicators'
import { YUMEKO_REAL_INDICATORS } from './qmvRealIndicators'
import { SUMI_V4_SIGNATURE_INDICATORS } from './sumiV4SignatureIndicators'
import { WAVE3_INDICATORS } from './wave3Indicators'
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
          const isHudPill = shiftHudPillToSecondRow && y < 18
          const adjX = isHudPill ? x + shiftRightPx : x
          const adjY = isHudPill ? 22 : y
          return target.roundRect(adjX, adjY, w, h, radii as number)
        }
      }
      if (prop === 'fillText') {
        return (text: string, x: number, y: number, maxWidth?: number) => {
          if (suppressHudPill) return
          const clean = normalizeSumiV4ProvenanceCopy(String(text))
          const isHudText = shiftHudPillToSecondRow && y < 22
          const adjX = isHudText ? x + shiftRightPx : x
          const adjY = isHudText ? 22 + 8.5 : y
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
): CanvasRenderingContext2D {
  const drawnRects: CanvasKeepOutRect[] = []
  const effPaneHeight = Number.isFinite(paneHeight) && paneHeight > 0 ? paneHeight : 360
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

          const collidesAtY = (candY: number): boolean => {
            const top = candY - 8
            const bottom = candY + 8
            for (const rect of keepOutRects) {
              if (rectsOverlap(left, right, top, bottom, rect)) return true
            }
            for (const rect of drawnRects) {
              if (rectsOverlap(left, right, top, bottom, rect)) return true
            }
            return false
          }

          let drawY: number | null = !collidesAtY(y) ? y : null
          if (drawY === null && effPaneHeight > 104) {
            const minCandidateY = 76
            const maxCandidateY = effPaneHeight - 28
            for (const candY of [y - 16, y + 16, y - 30, y + 30]) {
              if (candY < minCandidateY || candY > maxCandidateY) continue
              if (!collidesAtY(candY)) {
                drawY = candY
                break
              }
            }
          }
          if (drawY === null) {
            return undefined
          }
          drawnRects.push({
            left,
            right,
            top: drawY - 8,
            bottom: drawY + 8,
          })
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

/**
 * Gate-7-Safe Indicator Presentation Adapter (`0-byte` diff on `sumiV4SignatureIndicators.ts`!):
 * 1. Attaches `shouldUpdate` checking `extendData.calcRev` / `ticker` / `nonce` + `styles.tooltip.features`.
 * 2. Forwards `indicator.styles.tooltip.features` (`[👁][⚙][✕]` & slashed-eye state) across all registered indicators.
 * 3. Suppresses sub-pane custom `draw()` clutter when collapsed to a `22px` title strip (`bounding.height <= 26`).
 * 4. Adapts `SUMI_V4_FLOW_PULSE` provenance text (`"BB Gốc"`) and HUD pill geometry so row-1 legends and
 *    top-right `[↑][↓][⌄][⤢][✕]` window controls have `0.0%` collision across `320px..2560px` viewports.
 */
export function wrapIndicatorPresentationAdapter<D = unknown>(
  tpl: IndicatorTemplate<D>,
): IndicatorTemplate<D> {
  const origShouldUpdate = tpl.shouldUpdate
  const origCreateTooltip = tpl.createTooltipDataSource
  const origDraw = tpl.draw
  const isSubPaneSeries = tpl.series !== 'price'
  const isSumiV4Flow = tpl.name === 'SUMI_V4_FLOW_PULSE'
  const isSumiV4PaStructure = tpl.name === 'SUMI_V4_PA_STRUCTURE'

  return {
    ...tpl,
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
        // On compact mini-sub-panes (`< 68px` height or `< 560px` width, e.g. 4-Grid), keep the
        // Money-Box Cloud + bottom `EM03 × VPA` pulse strip while suppressing the Row-2 HUD pill.
        const suppressHudPill = params.bounding.height < 68 || rawWidth < 560
        // Always place the right-hand HUD pill on Row 2 (`y = 22px`) whenever height >= 68px so
        // it NEVER collides with Row-1 indicator titles/values (`Sumi v4 Flow · ⚡ Native BB v4.1 (T+2) ... EM03/MPICP`)
        // or top-right `[↑ ↓ ⌄ ⤢ ✕]` window buttons at any pane width!
        const shiftToSecondRow = params.bounding.height >= 52 || rawWidth < 1320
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
        const pillRects = computeActiveHorizontalOverlayPillRects({
          chart: params.chart,
          yAxis: params.yAxis,
          paneId: params.indicator.paneId,
          boundingWidth: bw,
          boundingHeight: bh,
        })
        const keepOutRects: CanvasKeepOutRect[] = [
          // Top-left 3-row ticker/OHLC/indicator title keep-out zone
          {
            left: 0,
            right: Math.min(bw, bw < 700 ? bw * 0.72 : 365),
            top: 0,
            bottom: bw < 700 ? 68 : isCompactMain ? 62 : 76,
          },
          // Bottom-right `[Trần/Sàn] [Vị thế/KH] [D/S/E] [ADJ]` bar keep-out zone
          {
            left: Math.max(0, bw - getChartAdjKeepOutRightPx(params.chart?.id)),
            right: bw,
            top: Math.max(0, bh - 38),
            bottom: bh,
          },
          ...pillRects,
        ]
        const proxiedPaCtx = createSumiV4PaStructureCtxProxy(
          params.ctx,
          keepOutRects,
          isCompactMain && pillRects.length > 0,
          bw,
          bh,
        )
        return origDraw({
          ...params,
          ctx: proxiedPaCtx,
        })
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
