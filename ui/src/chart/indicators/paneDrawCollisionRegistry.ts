/**
 * Pure One-Way Cross-Indicator Canvas Label Collision Registry (`[DEFECT-4]` & `[DEFECT-5]`).
 *
 * Zero imports (`0` upward dependencies, `0` cycles, `100%` Node/Vitest SSR-safe).
 * Coordinates per-frame drawn text/pill bounding boxes across independent main-pane custom drawers
 * (`SUMI_V4_PA_STRUCTURE`, `AFC`, `PA_MEDIO_KEYLEVEL`, `PA_NUKIDA_123BO`) on the same `(chart, paneId)`
 * while automatically purging unmounted/hidden indicators so stale ghost rectangles never persist.
 */

export interface PaneDrawKeepOutRect {
  left: number
  right: number
  top: number
  bottom: number
}

const MAX_TRACKED_PANE_SCOPES = 64
const registryByPaneScope = new Map<string, Map<string, PaneDrawKeepOutRect[]>>()
const mockChartIds = new WeakMap<object, string>()
let nextMockChartSeq = 1

export function paneDrawRectsOverlap(
  a: PaneDrawKeepOutRect,
  b: PaneDrawKeepOutRect,
  padPx = 0,
): boolean {
  return (
    a.left - padPx < b.right &&
    a.right + padPx > b.left &&
    a.top - padPx < b.bottom &&
    a.bottom + padPx > b.top
  )
}

export function resolvePaneScopeKey(chart: unknown, paneId?: string | null): string {
  const safePane = paneId && paneId.trim().length > 0 ? paneId.trim() : 'candle_pane'
  if (chart && typeof chart === 'object') {
    const rawId = (chart as { id?: unknown }).id
    if (typeof rawId === 'string' && rawId.trim().length > 0) {
      return `${rawId.trim()}:${safePane}`
    }
    let assigned = mockChartIds.get(chart)
    if (!assigned) {
      assigned = `mock_chart_${nextMockChartSeq++}`
      mockChartIds.set(chart, assigned)
    }
    return `${assigned}:${safePane}`
  }
  return `default_chart:${safePane}`
}

export function extractVisiblePaneIndicators(
  chart: unknown,
  paneId: string | undefined,
  selfName: string,
): Array<{ name: string; isMain: boolean; visible: boolean }> {
  const targetPane = paneId || 'candle_pane'
  const isMainPane = targetPane === 'candle_pane'
  if (chart && typeof (chart as { getIndicators?: unknown }).getIndicators === 'function') {
    try {
      const list = (
        chart as {
          getIndicators: (filter?: { paneId?: string }) => Array<{
            name?: string
            visible?: boolean
            paneId?: string
          }>
        }
      ).getIndicators({ paneId: targetPane })
      if (Array.isArray(list) && list.length > 0) {
        const out = list
          .filter((ind) => Boolean(ind?.name) && ind.visible !== false)
          .map((ind) => ({
            name: String(ind.name),
            isMain: isMainPane,
            visible: ind.visible !== false,
          }))
        if (!out.some((i) => i.name === selfName)) {
          out.push({ name: selfName, isMain: isMainPane, visible: true })
        }
        return out
      }
    } catch {
      // Fallback for partial test stubs
    }
  }
  return [{ name: selfName, isMain: isMainPane, visible: true }]
}

export function beginIndicatorPaneDraw(
  paneScopeKey: string,
  indicatorName: string,
  activeIndicatorNames?: ReadonlyArray<string>,
): {
  peerRects: PaneDrawKeepOutRect[]
  registerRect: (rect: PaneDrawKeepOutRect) => void
} {
  let paneMap = registryByPaneScope.get(paneScopeKey)
  if (!paneMap) {
    if (registryByPaneScope.size >= MAX_TRACKED_PANE_SCOPES) {
      const oldestKey = registryByPaneScope.keys().next().value
      if (oldestKey !== undefined) {
        registryByPaneScope.delete(oldestKey)
      }
    }
    paneMap = new Map<string, PaneDrawKeepOutRect[]>()
    registryByPaneScope.set(paneScopeKey, paneMap)
  }

  if (Array.isArray(activeIndicatorNames) && activeIndicatorNames.length > 0) {
    const activeSet = new Set(activeIndicatorNames)
    for (const existingName of Array.from(paneMap.keys())) {
      if (existingName !== indicatorName && !activeSet.has(existingName)) {
        paneMap.delete(existingName)
      }
    }
  }

  const ownRects: PaneDrawKeepOutRect[] = []
  paneMap.set(indicatorName, ownRects)

  const peerRects: PaneDrawKeepOutRect[] = []
  for (const [otherName, rects] of paneMap.entries()) {
    if (otherName === indicatorName) continue
    for (const r of rects) {
      peerRects.push(r)
    }
  }

  const registerRect = (rect: PaneDrawKeepOutRect): void => {
    if (
      Number.isFinite(rect.left) &&
      Number.isFinite(rect.right) &&
      Number.isFinite(rect.top) &&
      Number.isFinite(rect.bottom) &&
      rect.right > rect.left &&
      rect.bottom > rect.top
    ) {
      ownRects.push({
        left: rect.left,
        right: rect.right,
        top: rect.top,
        bottom: rect.bottom,
      })
    }
  }

  return { peerRects, registerRect }
}

export function clearPaneDrawCollisionRegistry(paneScopeKey?: string): void {
  if (typeof paneScopeKey === 'string') {
    registryByPaneScope.delete(paneScopeKey)
    return
  }
  registryByPaneScope.clear()
}
