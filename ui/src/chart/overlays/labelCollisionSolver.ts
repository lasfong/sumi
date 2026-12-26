/**
 * Pure, deterministic Vertical Price-Pill Collision Solver (`CanvasLabelCollisionSolver`).
 *
 * Zero DOM / browser global dependencies (`100%` Node/Vitest SSR-safe).
 * Separates right-edge horizontal price-line pills (`SL`, `GV`, `[Giả lập]` Working Orders,
 * `KH` Triggers, `SL·KH` / `TP` Targets, `🔔 CB` Alerts, and `TRẦN / TC / SÀN` VN bands)
 * per horizontal lane so that:
 *   1. Higher-priority badges (`SL = 100` > `GV = 90` > `Order = 80` > `KH = 70` > `SL·KH / TP = 60` > `CB = 50`)
 *      stay anchored closest to their true price pixel `rawY`.
 *   2. Every pair `(a, b)` in the same lane satisfies `|solvedY(a) - solvedY(b)| >= minGapPx` (`20px` default)
 *      whenever `(N - 1) * minGapPx <= maxBottomY - minTopY`.
 */

export type OverlayPillLane = 'primary_order' | 'secondary_band'

export interface VerticalPillItem {
  id: string
  rawY: number
  priority: number
  /**
   * Optional sub-pixel / price-space monotonic tie-breaker (`-price` on normal Y-axis,
   * `+price` on reversed Y-axis). Needed because `klinecharts` `yAxis.convertToPixel(v)`
   * returns `Math.round(...)` integers, which can round nearby prices (e.g. `TP 60,400`
   * and `GV 60,270` on a `160px` compact pane) to the exact same integer `rawY`.
   */
  yOrderKey?: number
  lane?: OverlayPillLane
}

export interface VerticalPillSolverOptions {
  minGapPx?: number
  minTopY?: number
  maxBottomY: number
}

interface PavaBlock {
  startIdx: number
  endIdx: number
  weightedSumZ: number
  totalWeight: number
  u: number
}

function solveSingleLane(
  laneItems: readonly VerticalPillItem[],
  minGapPx: number,
  minTopY: number,
  maxBottomY: number,
  out: Map<string, number>,
): void {
  const n = laneItems.length
  if (n === 0) return

  const safeTop = Number.isFinite(minTopY) ? minTopY : 16
  const safeBottom = Math.max(safeTop, Number.isFinite(maxBottomY) ? maxBottomY : safeTop)

  if (n === 1) {
    const only = laneItems[0]!
    const clamped = Math.max(safeTop, Math.min(safeBottom, only.rawY))
    out.set(only.id, clamped)
    return
  }

  // Sort strictly by true `rawY` ascending, then by sub-pixel price order `yOrderKey` when
  // `klinecharts` integer rounding produces `dy === 0`, so higher prices on Y-axis NEVER invert
  // below lower prices; only break truly identical price ties by higher semantic priority then `id`.
  const sorted = [...laneItems].sort((a, b) => {
    const dy = a.rawY - b.rawY
    if (Math.abs(dy) > 1e-6) return dy
    if (
      typeof a.yOrderKey === 'number' &&
      typeof b.yOrderKey === 'number' &&
      Number.isFinite(a.yOrderKey) &&
      Number.isFinite(b.yOrderKey) &&
      Math.abs(a.yOrderKey - b.yOrderKey) > 1e-9
    ) {
      return a.yOrderKey - b.yOrderKey
    }
    if (b.priority !== a.priority) return b.priority - a.priority
    return a.id.localeCompare(b.id)
  })

  // Effective gap shrinks gracefully only when `(n - 1) * minGapPx` exceeds total viewport span;
  // whenever `(n - 1) * minGapPx <= safeBottom - safeTop`, `effGap === minGapPx` (`20px`) exactly!
  const availSpan = Math.max(0, safeBottom - safeTop)
  const effGap =
    (n - 1) * minGapPx <= availSpan
      ? minGapPx
      : n > 1
        ? Math.max(1, availSpan / (n - 1))
        : minGapPx

  // Priority-weighted Pool-Adjacent-Violators (PAVA) isotonic regression on `z[i] = rawY[i] - i * effGap`
  // minimizes `sum(w_i * (y_i - rawY_i)^2)` subject to `y[i] - y[i - 1] >= effGap`, keeping high-priority
  // `SL (100)` & `GV (90)` closest to their exact price coordinate while nudging lower-priority pills around them.
  const blocks: PavaBlock[] = []
  for (let i = 0; i < n; i++) {
    const item = sorted[i]!
    const clampedRaw = Math.max(safeTop, Math.min(safeBottom, item.rawY))
    const p = Number.isFinite(item.priority) ? Math.max(1, item.priority) : 50
    const w = p * p
    const z = clampedRaw - i * effGap
    blocks.push({
      startIdx: i,
      endIdx: i,
      weightedSumZ: w * z,
      totalWeight: w,
      u: z,
    })
    while (blocks.length >= 2) {
      const top = blocks[blocks.length - 1]!
      const prev = blocks[blocks.length - 2]!
      if (prev.u <= top.u) break
      const mergedWeight = prev.totalWeight + top.totalWeight
      const mergedSum = prev.weightedSumZ + top.weightedSumZ
      prev.endIdx = top.endIdx
      prev.totalWeight = mergedWeight
      prev.weightedSumZ = mergedSum
      prev.u = mergedSum / mergedWeight
      blocks.pop()
    }
  }

  const y = new Array<number>(n)
  for (const blk of blocks) {
    for (let i = blk.startIdx; i <= blk.endIdx; i++) {
      y[i] = blk.u + i * effGap
    }
  }

  // Two-pass monotonic interval boundary relaxation within `[safeTop, safeBottom]`:
  // Pass 1 (Forward push from `safeTop` downward)
  y[0] = Math.max(safeTop, y[0]!)
  for (let i = 1; i < n; i++) {
    y[i] = Math.max(y[i]!, y[i - 1]! + effGap)
  }

  // Pass 2 (Backward clamp from `safeBottom` upward)
  y[n - 1] = Math.min(safeBottom, y[n - 1]!)
  for (let i = n - 2; i >= 0; i--) {
    y[i] = Math.min(y[i]!, y[i + 1]! - effGap)
  }

  // Final top clamp when viewport space permits
  if (y[0]! < safeTop) {
    y[0] = safeTop
    for (let i = 1; i < n; i++) {
      y[i] = Math.max(y[i]!, y[i - 1]! + effGap)
    }
  }

  for (let i = 0; i < n; i++) {
    out.set(sorted[i]!.id, Math.round(y[i]! * 100) / 100)
  }
}

export function solveVerticalPillCollisions(
  items: readonly VerticalPillItem[],
  opts: VerticalPillSolverOptions,
): Map<string, number> {
  const minGapPx =
    typeof opts.minGapPx === 'number' && Number.isFinite(opts.minGapPx) && opts.minGapPx > 0
      ? opts.minGapPx
      : 20
  const minTopY =
    typeof opts.minTopY === 'number' && Number.isFinite(opts.minTopY) ? opts.minTopY : 16
  const maxBottomY = opts.maxBottomY

  const out = new Map<string, number>()
  if (!items || items.length === 0) return out

  const primaryLane: VerticalPillItem[] = []
  const secondaryLane: VerticalPillItem[] = []
  for (const item of items) {
    if (!Number.isFinite(item.rawY)) continue
    if (item.lane === 'secondary_band') {
      secondaryLane.push(item)
    } else {
      primaryLane.push(item)
    }
  }

  solveSingleLane(primaryLane, minGapPx, minTopY, maxBottomY, out)
  solveSingleLane(secondaryLane, minGapPx, minTopY, maxBottomY, out)
  return out
}

/**
 * Infers deterministic vertical pill priority when `extendData.priority` is not explicitly set:
 * `SL = 100` > `GV = 90` > `Paper/Working Order = 80` > `KH Trigger = 70` > `SL·KH / TP = 60` > `Alert CB = 50`.
 */
export function inferHorizontalPillPriority(
  label: string | null | undefined,
  explicitPriority?: number,
): number {
  if (typeof explicitPriority === 'number' && Number.isFinite(explicitPriority)) {
    return explicitPriority
  }
  const clean = (label ?? '').trim().toUpperCase()
  if (!clean) return 60
  if (clean.includes('🔔') || clean.startsWith('CB ')) return 50
  if (clean.startsWith('SL·KH') || clean.startsWith('TP ')) return 60
  if (clean.startsWith('SL ') || clean.includes('STOP-LOSS')) return 100
  if (clean.startsWith('GV ') || clean.includes('GIÁ VỐN')) return 90
  if (clean.includes('[GIẢ LẬP]') || clean.startsWith('⋮⋮') || clean.startsWith('LONG ') || clean.startsWith('SHORT ')) {
    return 80
  }
  if (clean.startsWith('KH ') || clean.includes('KH ')) return 70
  return 65
}
