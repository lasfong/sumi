import type { CorporateEventMarker } from '../types/market'

export interface AdjustablePriceBar {
  timestamp: number
  open?: number
  high?: number
  low?: number
  close?: number
}

function resolveCorporateEventTimestampMs(ev: CorporateEventMarker): number {
  if (typeof ev.timestampMs === 'number' && Number.isFinite(ev.timestampMs) && ev.timestampMs > 0) {
    return ev.timestampMs
  }
  if (typeof ev.timestamp_ms === 'number' && Number.isFinite(ev.timestamp_ms) && ev.timestamp_ms > 0) {
    return ev.timestamp_ms
  }
  if (typeof ev.date === 'string' && ev.date.trim().length >= 10) {
    const parsed = Date.parse(`${ev.date.trim().slice(0, 10)}T00:00:00Z`)
    if (Number.isFinite(parsed) && parsed > 0) return parsed
  }
  return 0
}

function isPriceActionCorporateEvent(ev: CorporateEventMarker): boolean {
  const k = (ev.kind ?? '').trim().toUpperCase()
  // Strictly exclude `'E' | 'EARNINGS'` where `ev.factor` carries `eps_ttm` rather than a price split factor!
  return k === 'S' || k === 'SPLIT' || k === 'D' || k === 'DIVIDEND'
}

function findFirstBarIndexAtOrAfter(
  bars: ReadonlyArray<AdjustablePriceBar>,
  tsMs: number,
): number {
  let lo = 0
  let hi = bars.length
  while (lo < hi) {
    const mid = (lo + hi) >> 1
    if (bars[mid]!.timestamp < tsMs) {
      lo = mid + 1
    } else {
      hi = mid
    }
  }
  return lo
}

/**
 * Projects an unadjusted (`RAW`) OHLCV bar series onto the backward split/dividend-adjusted (`'splits'`)
 * price plane using `CorporateEventMarker` steps (`S` stock split/bonus & `D` cash dividend).
 *
 * Handles both `sumi-data` `storage.rs` `step_factor = ratio_after / ratio_before` (e.g. `2.0` for a `2:1` split,
 * so pre-split bars multiply by `1 / 2.0 = 0.5`) AND direct multiplier conventions (`0.5` for a `2:1` split)
 * by cross-checking the observed overnight raw price step at the ex-date bar when available.
 */
export function applyPriceAdjustment<T extends AdjustablePriceBar>(
  bars: ReadonlyArray<T>,
  mode: 'splits' | 'none' | string | null | undefined,
  corpEvents?: ReadonlyArray<CorporateEventMarker> | null,
): T[] {
  const cleanMode = (mode ?? 'splits').trim().toLowerCase()
  if (
    bars.length === 0 ||
    cleanMode === 'none' ||
    cleanMode === 'unadjusted' ||
    cleanMode === 'raw' ||
    !corpEvents ||
    corpEvents.length === 0
  ) {
    return bars.slice()
  }

  const validEvents = corpEvents
    .filter(isPriceActionCorporateEvent)
    .map((ev) => ({
      ev,
      ts: resolveCorporateEventTimestampMs(ev),
      rawFactor:
        typeof ev.factor === 'number' && Number.isFinite(ev.factor) && ev.factor > 0.02 && ev.factor <= 25
          ? ev.factor
          : typeof ev.ratio === 'number' && Number.isFinite(ev.ratio) && ev.ratio > 0.02 && ev.ratio <= 25
            ? ev.ratio
            : null,
    }))
    .filter((item): item is { ev: CorporateEventMarker; ts: number; rawFactor: number } => {
      return item.ts > 0 && item.rawFactor !== null && Math.abs(item.rawFactor - 1) > 1e-4
    })
    .sort((a, b) => a.ts - b.ts)

  if (validEvents.length === 0) {
    return bars.slice()
  }

  // Deduplicate events landing on the same ex-bar index and resolve pre-ex-bar backward multiplier `< 1` for normal splits
  const preExMultiplierByBarIdx = new Map<number, number>()
  for (const item of validEvents) {
    // VN `1D` bars open at `02:00Z` (`09:00 ICT`) while `YYYY-MM-DD` parses to `00:00Z`;
    // subtract 4 hours when `item.ts` is already `02:00Z`? No: `00:00Z <= 02:00Z` and `02:00Z <= 02:00Z`,
    // so `findFirstBarIndexAtOrAfter(bars, item.ts - 3 * 3600_000)` cleanly snaps same-session timestamps!
    let exIdx = findFirstBarIndexAtOrAfter(bars, item.ts)
    if (
      exIdx > 0 &&
      Math.abs(bars[exIdx - 1]!.timestamp - item.ts) <= 14 * 3_600_000 &&
      (exIdx >= bars.length ||
        Math.abs(bars[exIdx - 1]!.timestamp - item.ts) < Math.abs(bars[exIdx]!.timestamp - item.ts))
    ) {
      exIdx -= 1
    }
    if (exIdx <= 0 || exIdx > bars.length) continue

    const f = item.rawFactor
    const invF = 1 / f
    // Default (`sumi-data` `storage.rs` convention): `step_factor = ratio_after / ratio_before`,
    // so backward pre-split price multiplier is `1 / f`!
    let preMult = invF
    if (exIdx < bars.length) {
      const prevClose = bars[exIdx - 1]?.close
      const exBar = bars[exIdx]
      const exRefPx =
        typeof exBar?.open === 'number' && Number.isFinite(exBar.open) && exBar.open > 0
          ? exBar.open
          : exBar?.close
      if (
        typeof prevClose === 'number' &&
        Number.isFinite(prevClose) &&
        prevClose > 0 &&
        typeof exRefPx === 'number' &&
        Number.isFinite(exRefPx) &&
        exRefPx > 0
      ) {
        const observedStep = exRefPx / prevClose
        const errInv = Math.abs( Math.log(invF / observedStep) )
        const errDirect = Math.abs( Math.log(f / observedStep) )
        // Only adopt direct `f` if `f` clearly matches the observed overnight raw drop/jump better than `1 / f`
        if (errDirect + 0.04 < errInv && errDirect < 0.25) {
          preMult = f
        }
      }
    }
    const existing = preExMultiplierByBarIdx.get(exIdx) ?? 1
    preExMultiplierByBarIdx.set(exIdx, existing * preMult)
  }

  if (preExMultiplierByBarIdx.size === 0) {
    return bars.slice()
  }

  // Backward cumulative multiplier from newest bar (`1.0`) back to oldest bar (`0`)
  const mults = new Float64Array(bars.length)
  let runningMult = 1
  for (let i = bars.length - 1; i >= 0; i--) {
    const stepAtNext = preExMultiplierByBarIdx.get(i + 1)
    if (stepAtNext !== undefined) {
      runningMult *= stepAtNext
    }
    mults[i] = runningMult
  }

  return bars.map((bar, idx) => {
    const m = mults[idx]!
    if (Math.abs(m - 1) <= 1e-9) return bar
    const next: T = { ...bar }
    if (typeof bar.open === 'number' && Number.isFinite(bar.open)) next.open = bar.open * m
    if (typeof bar.high === 'number' && Number.isFinite(bar.high)) next.high = bar.high * m
    if (typeof bar.low === 'number' && Number.isFinite(bar.low)) next.low = bar.low * m
    if (typeof bar.close === 'number' && Number.isFinite(bar.close)) next.close = bar.close * m
    return next
  })
}
