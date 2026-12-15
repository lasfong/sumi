/**
 * `Sumi v4.2` Dual Zero-Config Signature Indicators for KLineChart v10.1.1:
 *   1. `SUMI_V4_PA_STRUCTURE` (`candle_pane`, `isMain = true`, `calcParams: []`)
 *      - Segmented 3-Color `SMA50` (`#089981` Node 0..3 & >=0.995*SMA50, `#787B86` Node 4..5, `#F23645` <0.995*SMA50 | Node 6..8)
 *      - `Causal Rolling VP60` (`[t-60..t-1]`, 32 bins, 70% CME VA, `|Δ| <= 1e-12` Rust parity): shaded `VA70` shelf, `POC`, & `Next HVN Above` / `Open Air`
 *      - `Medio 2-Bar Confirmed Flip-Zone` (`#0EA5E9` solid <=2 touches -> `#F97316` dashed `⚠ Chạm ≥3`) + subtle dotted `Vùng Nền Tham Chiếu M1` (`1A`: no Full-Slot auto-buy badge)
 *      - Actionable `M2 · Vượt Cản LVN` (`↔ QMV Signal 4`) & `M3 · Retest Tiết Cung` (`↔ QMV Signal 3`) pills (`4A`) + Top Exit Warnings (`🎄 Climax`, `⚠ PK+Tiền Ra`, `✕ Gãy Nền`)
 *      - Context-Aware `Action Ruler` (`3A`): right-side `Entry / SL / 2/3 Sóng / Target HVN · R:R` drawn ONLY when `M2/M3` fired within `<= 5` bars OR ticker is in Portfolio/Plan/Orders, plus historical hover ruler when inspecting a historical `M2/M3` candle
 *   2. `SUMI_V4_FLOW_PULSE` (`pane_sumi_v4_flow`, `isMain = false`, `calcParams: []`)
 *      - `TMC` vs `TMA20` 4-regime Money-Box Cloud + `TMA50` line (`qmv_real` when Yumeko DB present, `Sumi Native BB v4.1` Physical T+2 otherwise)
 *      - Integrated bottom `EM03 × VPA` pulse strip (`#38BDF8` `2A-2` dry-up dot, `#10B981` demand confirmation pulse, `#EF4444` `MPICP >= 82` FOMO / Climax guard)
 *      - Adaptive Top-Right `HUD Pill` (`0 / 2 / 4 / 6 Slot × 12.5% NAV`, `Priority 0..100`, `RS20`, auto-compacting in `4-Grid` and masking `Hộp số TT / RS20 / qmv_real` during unrevealed `Blind Drill`)
 */
import type { IndicatorTemplate, KLineData, TooltipLegend } from 'klinecharts'
import type {
  MarketSlotGearboxSnapshotDto,
  SumiV4BuySignalKindDto,
  SumiV4ExitSignalKindDto,
  SumiV4SignatureBarPointDto,
  SumiV4VetoReasonDto,
} from '../../types/market'
import {
  barDateKeyIctTs,
  computeAtrExactTs,
  computePaMedioStructureTs,
  computeQmvMergedVpaTs,
  computeSumiNativeBbV41Ts,
  type QmvBbStatusTs,
} from './qmvPaUnifiedIndicators'
import { getQmvRealSeriesCache } from './qmvRealIndicators'

export const SUMI_V4_DRY_RVOL_MAX_TS = 0.75
export const SUMI_V4_BO_RVOL_MIN_TS = 1.25
export const SUMI_V4_MIN_CAUSAL_RR_TO_HVN_TS = 1.2

/**
 * The 5 legacy fragmented overlays superseded when toggling on `Lớp Phủ Sumi v4` (`Decision 2A`),
 * while keeping all 5 available inside `IndicatorsModal` for specialized research.
 */
export const LEGACY_FRAGMENTED_V4_OVERLAY_NAMES = [
  'PA_MEDIO_KEYLEVEL',
  'QMV_ZONE_3TOUCH',
  'VRVP',
  'QMV_MERGED_VPA',
  'QMV_STOCK_BB',
] as const

export interface SumiV4ExtendData {
  ticker?: string
  interval?: string
  isMultiPane?: boolean
  isBlindDrill?: boolean
  replayCursorMs?: number | null
  hasActivePositionOrPlan?: boolean
  /** Revision key gating `calc` re-execution when async `qmv_real` cache, interval, or Replay cut updates. */
  calcRev?: string
  /** Hover index marker for draw-only (`calc: false, draw: true`) historical `M2 / M3` Action Ruler repaint. */
  hoverRulerIdx?: number
}

function shouldUpdateSumiV4Indicator<D>(
  prev: {
    calcParams: unknown[]
    visible: boolean
    extendData: unknown
    styles: unknown
  },
  current: {
    calcParams: unknown[]
    visible: boolean
    extendData: unknown
    styles: unknown
  },
): { calc: boolean; draw: boolean } {
  const prevExt = (prev.extendData as SumiV4ExtendData | undefined) ?? {}
  const curExt = (current.extendData as SumiV4ExtendData | undefined) ?? {}
  const calc =
    prevExt.calcRev !== curExt.calcRev ||
    prevExt.ticker !== curExt.ticker ||
    prevExt.interval !== curExt.interval ||
    prevExt.isBlindDrill !== curExt.isBlindDrill ||
    prevExt.replayCursorMs !== curExt.replayCursorMs ||
    JSON.stringify(prev.calcParams) !== JSON.stringify(current.calcParams)
  const draw =
    calc ||
    prev.visible !== current.visible ||
    prev.extendData !== current.extendData ||
    prev.styles !== current.styles
  void (undefined as unknown as D)
  return { calc, draw }
}

export interface VolumeProfileBinTs {
  priceLow: number
  priceHigh: number
  priceMid: number
  buyVolume: number
  sellVolume: number
  totalVolume: number
  deltaVolume: number
  inValueArea: boolean
  isPoc: boolean
  isHvn: boolean
  isLvn: boolean
}

export interface VolumeProfileResultTs {
  rangeLow: number
  rangeHigh: number
  binHeight: number
  totalVolume: number
  totalBuyVolume: number
  totalSellVolume: number
  netDelta: number
  maxBinVolume: number
  pocIndex: number
  pocPrice: number
  vahPrice: number
  valPrice: number
  usesTpoFallback: boolean
  bins: VolumeProfileBinTs[]
}

export interface CausalRollingVp60PointTs {
  valid: boolean
  pocPrice: number
  vahPrice: number
  valPrice: number
  inLvnOrOpenAir: boolean
  nextHvnAbove: number | null
  priorVahPocTouches20d: number
}

export function defaultCausalRollingVp60PointTs(): CausalRollingVp60PointTs {
  return {
    valid: false,
    pocPrice: 0,
    vahPrice: 0,
    valPrice: 0,
    inLvnOrOpenAir: true,
    nextHvnAbove: null,
    priorVahPocTouches20d: 0,
  }
}

export function intrabarBuyFractionTs(candle: KLineData): number {
  const range = candle.high - candle.low
  if (Number.isFinite(range) && range > 1.0e-12) {
    const rawPressure = ((candle.close - candle.low) + (candle.close - candle.high)) / range
    const pressure = Math.max(-1.0, Math.min(1.0, rawPressure))
    return 0.5 * (1.0 + pressure)
  }
  if (candle.close > candle.open) return 1.0
  if (candle.close < candle.open) return 0.0
  return 0.5
}

/**
 * Exact `f64` 1:1 TypeScript port of Rust `sumi_core::indicators::volume_profile::compute_volume_profile`.
 */
export function computeVolumeProfileExactTs(
  candles: KLineData[],
  rowCountInput = 32,
  valueAreaPctInput = 0.7,
): VolumeProfileResultTs | null {
  const rowCount = Math.max(8, Math.min(200, Math.floor(rowCountInput)))
  const valueAreaPct = Number.isFinite(valueAreaPctInput)
    ? Math.max(0.1, Math.min(0.95, valueAreaPctInput))
    : 0.7

  let rawLow = Infinity
  let rawHigh = -Infinity
  let validCount = 0
  let hasPositiveVol = false

  for (let i = 0; i < candles.length; i++) {
    const c = candles[i]
    if (
      !Number.isFinite(c.open) ||
      !Number.isFinite(c.high) ||
      !Number.isFinite(c.low) ||
      !Number.isFinite(c.close) ||
      c.high < c.low
    ) {
      continue
    }
    validCount += 1
    if (c.low < rawLow) rawLow = c.low
    if (c.high > rawHigh) rawHigh = c.high
    const vol = c.volume ?? 0
    if (Number.isFinite(vol) && vol > 0) {
      hasPositiveVol = true
    }
  }

  if (validCount === 0 || !Number.isFinite(rawLow) || !Number.isFinite(rawHigh)) {
    return null
  }

  let rangeLow = rawLow
  let rangeHigh = rawHigh
  if (rawHigh - rawLow <= 1.0e-12) {
    const pad =
      rawLow > 0
        ? Math.min(rawLow * 0.5, Math.max(1.0e-12, rawLow * 1.0e-4))
        : Math.max(1.0e-4, Math.abs(rawLow) * 1.0e-4)
    rangeLow = rawLow - pad
    rangeHigh = rawHigh + pad
  }

  const totalSpan = rangeHigh - rangeLow
  const binHeight = totalSpan / rowCount
  if (!Number.isFinite(binHeight) || binHeight <= 0) {
    return null
  }

  const buyBins = new Float64Array(rowCount)
  const sellBins = new Float64Array(rowCount)
  let vwapCenter = 0.0
  let totalVol = 0.0
  let totalBuy = 0.0
  let totalSell = 0.0
  const usesTpoFallback = !hasPositiveVol

  for (let i = 0; i < candles.length; i++) {
    const c = candles[i]
    if (
      !Number.isFinite(c.open) ||
      !Number.isFinite(c.high) ||
      !Number.isFinite(c.low) ||
      !Number.isFinite(c.close) ||
      c.high < c.low
    ) {
      continue
    }
    const rawV = c.volume ?? 0
    const vol = usesTpoFallback ? 1.0 : Number.isFinite(rawV) && rawV > 0 ? rawV : 0.0
    if (vol <= 0) continue

    const buyFrac = intrabarBuyFractionTs(c)
    const buyV = vol * buyFrac
    const sellV = vol - buyV
    totalVol += vol
    totalBuy += buyV
    totalSell += sellV

    const tp = c.high / 3.0 + c.low / 3.0 + c.close / 3.0
    if (totalVol > 0 && Number.isFinite(totalVol) && Number.isFinite(tp)) {
      const stepW = vol / totalVol
      const deltaTp = tp - vwapCenter
      if (Number.isFinite(deltaTp)) {
        vwapCenter += stepW * deltaTp
      }
    }

    const candleSpan = c.high - c.low
    if (candleSpan <= 1.0e-12) {
      const idx = Math.min(rowCount - 1, Math.max(0, Math.floor((c.close - rangeLow) / binHeight)))
      buyBins[idx] += buyV
      sellBins[idx] += sellV
      continue
    }

    const b0 = Math.min(rowCount - 1, Math.max(0, Math.floor((c.low - rangeLow) / binHeight)))
    const rawB1 = Math.max(0, Math.ceil((c.high - rangeLow) / binHeight))
    const b1 = Math.min(rowCount - 1, Math.max(b0, Math.max(0, rawB1 - 1)))

    let overlapSum = 0.0
    for (let binIdx = b0; binIdx <= b1; binIdx++) {
      const binLo = rangeLow + binIdx * binHeight
      const binHi = binIdx + 1 === rowCount ? rangeHigh : rangeLow + (binIdx + 1) * binHeight
      overlapSum += Math.max(0.0, Math.min(binHi, c.high) - Math.max(binLo, c.low))
    }

    if (overlapSum <= 1.0e-15) {
      const midPrice = 0.5 * c.low + 0.5 * c.high
      const midIdx = Math.min(rowCount - 1, Math.max(0, Math.floor((midPrice - rangeLow) / binHeight)))
      buyBins[midIdx] += buyV
      sellBins[midIdx] += sellV
    } else {
      for (let binIdx = b0; binIdx <= b1; binIdx++) {
        const binLo = rangeLow + binIdx * binHeight
        const binHi = binIdx + 1 === rowCount ? rangeHigh : rangeLow + (binIdx + 1) * binHeight
        const w = Math.max(0.0, Math.min(binHi, c.high) - Math.max(binLo, c.low)) / overlapSum
        buyBins[binIdx] += buyV * w
        sellBins[binIdx] += sellV * w
      }
    }
  }

  if (totalVol <= 0 || !Number.isFinite(totalVol)) {
    return null
  }

  const bins: VolumeProfileBinTs[] = new Array(rowCount)
  let pocIndex = 0
  let maxBinVolume = -1.0
  let bestDist = Infinity
  const meanBinVol = totalVol / rowCount

  for (let i = 0; i < rowCount; i++) {
    const priceLow = rangeLow + i * binHeight
    const priceHigh = i + 1 === rowCount ? rangeHigh : rangeLow + (i + 1) * binHeight
    const priceMid = 0.5 * priceLow + 0.5 * priceHigh
    const buyV = buyBins[i]
    const sellV = sellBins[i]
    const totV = buyV + sellV
    const dist = Math.abs(priceMid - vwapCenter)
    const volTieEps = Math.max(1.0e-15, Math.max(0.0, maxBinVolume) * 1.0e-12)

    if (
      totV > maxBinVolume + volTieEps ||
      (Math.abs(totV - maxBinVolume) <= volTieEps && dist < bestDist)
    ) {
      maxBinVolume = totV
      bestDist = dist
      pocIndex = i
    }

    bins[i] = {
      priceLow,
      priceHigh,
      priceMid,
      buyVolume: buyV,
      sellVolume: sellV,
      totalVolume: totV,
      deltaVolume: buyV - sellV,
      inValueArea: false,
      isPoc: false,
      isHvn: totV >= 1.5 * meanBinVol,
      isLvn: totV > 0 && totV <= 0.5 * meanBinVol,
    }
  }

  const targetVaVol = totalVol * valueAreaPct
  const vaLimit = targetVaVol * (1.0 - 1.0e-12)
  let lo = pocIndex
  let hi = pocIndex
  let accVol = bins[pocIndex].totalVolume

  while (accVol < vaLimit && (lo > 0 || hi + 1 < rowCount)) {
    const upCnt = Math.min(2, rowCount - 1 - hi)
    const dnCnt = Math.min(2, lo)
    let upVol = 0.0
    for (let d = 1; d <= upCnt; d++) upVol += bins[hi + d].totalVolume
    let dnVol = 0.0
    for (let d = 1; d <= dnCnt; d++) dnVol += bins[lo - d].totalVolume

    const tieEps = Math.max(1.0e-15, totalVol * 1.0e-12)
    let goUp: boolean
    if (upCnt === 0) {
      goUp = false
    } else if (dnCnt === 0) {
      goUp = true
    } else if (Math.abs(upVol - dnVol) <= tieEps) {
      goUp = upCnt >= dnCnt
    } else {
      goUp = upVol > dnVol
    }

    if (goUp) {
      hi += upCnt
      accVol += upVol
    } else {
      lo -= dnCnt
      accVol += dnVol
    }
  }

  bins[pocIndex].isPoc = true
  for (let k = lo; k <= hi; k++) {
    bins[k].inValueArea = true
  }

  return {
    rangeLow,
    rangeHigh,
    binHeight,
    totalVolume: totalVol,
    totalBuyVolume: totalBuy,
    totalSellVolume: totalSell,
    netDelta: totalBuy - totalSell,
    maxBinVolume: Math.max(0.0, maxBinVolume),
    pocIndex,
    pocPrice: bins[pocIndex].priceMid,
    vahPrice: bins[hi].priceHigh,
    valPrice: bins[lo].priceLow,
    usesTpoFallback,
    bins,
  }
}

/**
 * Exact `f64` 1:1 TypeScript port of Rust `sumi_core::indicators::volume_profile::compute_causal_rolling_vp60_at`
 * (`|Δ| <= 1e-12`, strictly evaluating `[t-60 .. t-1]` with zero lookahead into bar `t`).
 */
export function computeCausalRollingVp60AtTs(
  candles: KLineData[],
  t: number,
): CausalRollingVp60PointTs {
  if (t < 30 || t >= candles.length) {
    return defaultCausalRollingVp60PointTs()
  }
  const w0 = Math.max(0, t - 60)
  const vp = computeVolumeProfileExactTs(candles.slice(w0, t), 32, 0.7)
  if (!vp) {
    return defaultCausalRollingVp60PointTs()
  }
  const c = candles[t]
  const avgBinVol = Math.max(1.0e-9, vp.totalVolume / 32.0)
  let inLvn = c.close > vp.vahPrice
  let nextHvn: number | null = null

  for (let i = 0; i < vp.bins.length; i++) {
    const b = vp.bins[i]
    if (
      c.close >= b.priceLow &&
      c.close <= b.priceHigh &&
      (b.isLvn || b.totalVolume <= 0.65 * avgBinVol)
    ) {
      inLvn = true
    }
    if (b.priceMid > c.close * 1.015 && (b.isHvn || b.totalVolume >= 1.4 * avgBinVol)) {
      nextHvn = nextHvn === null ? b.priceMid : Math.min(nextHvn, b.priceMid)
    }
  }

  const look0 = Math.max(0, t - 20)
  const zoneHi = Math.max(vp.vahPrice, vp.pocPrice)
  const zoneLo = Math.min(vp.pocPrice, vp.vahPrice) * 0.99
  let touches = 0
  let inTouch = false
  for (let k = look0; k < t; k++) {
    const b = candles[k]
    const touched = b.low <= zoneHi && b.high >= zoneLo
    if (touched && !inTouch) {
      touches = Math.min(255, touches + 1)
      inTouch = true
    } else if (!touched && b.low > zoneHi) {
      inTouch = false
    }
  }

  return {
    valid: true,
    pocPrice: vp.pocPrice,
    vahPrice: vp.vahPrice,
    valPrice: vp.valPrice,
    inLvnOrOpenAir: inLvn,
    nextHvnAbove: nextHvn,
    priorVahPocTouches20d: touches,
  }
}

/**
 * Exact `f64` 1:1 TypeScript port of Rust `sumi_core::indicators::volume_profile::compute_causal_rolling_vp60_series`
 * (`30-Cut Bit-Exact` prefix-invariant).
 */
export function computeCausalRollingVp60Ts(candles: KLineData[]): CausalRollingVp60PointTs[] {
  const n = candles.length
  const out: CausalRollingVp60PointTs[] = new Array(n)
  for (let t = 0; t < n; t++) {
    out[t] = t < 30 ? defaultCausalRollingVp60PointTs() : computeCausalRollingVp60AtTs(candles, t)
  }
  return out
}

const INDEX_SYMBOLS_EXEMPT_FROM_BO_CUNG = new Set([
  'VNINDEX',
  'VN30',
  'VNXALL',
  'VN100',
  'VNX50',
  'VNMID',
  'VNSML',
  'VNFINLEAD',
  'VNDIAMOND',
  'HNXINDEX',
  'HNX30',
  'UPCOMINDEX',
  'UPINDEX',
  'SPX',
  'NDX',
  'DJI',
  'DXY',
])

function isIndexOrDerivativesSymbolTs(rawTicker: string): boolean {
  const upper = rawTicker.trim().toUpperCase()
  if (!upper) return false
  if (upper.startsWith('BINANCE:') || upper.startsWith('OKX:') || upper.startsWith('BYBIT:')) {
    return true
  }
  const sym = upper.includes(':') ? upper.split(':').pop()! : upper
  return (
    INDEX_SYMBOLS_EXEMPT_FROM_BO_CUNG.has(sym) ||
    sym.startsWith('VN30F') ||
    sym.startsWith('VN100F')
  )
}

function venueLimitPctForTickerTs(rawTicker: string): number {
  const upper = rawTicker.trim().toUpperCase()
  const ex = upper.includes(':') ? upper.split(':')[0] : 'HOSE'
  const sym = upper.includes(':') ? upper.split(':').pop()! : upper
  if (ex === 'UPCOM') return 0.15
  if (ex === 'HNX' && !sym.startsWith('VN30F')) return 0.1
  return 0.07
}

export function isDailyIntervalKey(interval?: string): boolean {
  if (!interval) return true
  const iv = interval.trim().toLowerCase()
  return iv === '1d' || iv === 'd1'
}

export function isIntradayIntervalKey(interval?: string): boolean {
  if (!interval) return false
  const iv = interval.trim().toLowerCase()
  return iv !== '1d' && iv !== '1w' && iv !== '1m' && iv !== 'd1' && iv !== 'w1' && iv !== 'mn1'
}

/**
 * Intraday `< 1D` Anti-Peek Guard (`Spec §4.2` & `Checker §5`):
 * On Vietnam exchanges (`UTC+7`), a trading day's `1D` EOD candle is not finalized until ATC closes at `15:00 ICT`
 * (`08:00 UTC`). For any `< 1D` bar (`1H`, `30m`, `15m`, etc.) stamped before `15:00 ICT` of its civil ICT day,
 * joining that same civil day's `1D` EOD `sumiV4Signature` / `stockBb` row is strictly blocked (`true`).
 */
export function isIntradaySameDayEodUnclosedIct(
  barTimestamp: number,
  interval?: string,
): boolean {
  if (!isIntradayIntervalKey(interval)) return false
  const ms = Math.abs(barTimestamp) > 100_000_000_000 ? barTimestamp : barTimestamp * 1000
  const ictMs = ms + 7 * 3_600_000
  const msIntoIctDay = ((ictMs % 86_400_000) + 86_400_000) % 86_400_000
  // 15:00 ICT = 15 * 3,600,000 ms = 54,000,000 ms
  return msIntoIctDay < 15 * 3_600_000
}

function computeSmaClosesExactTs(dataList: KLineData[], period: number): Array<number | null> {
  const n = dataList.length
  const out: Array<number | null> = new Array(n).fill(null)
  if (period <= 0 || period > n) return out
  if (period === 1) {
    for (let i = 0; i < n; i++) {
      const v = dataList[i].close
      if (Number.isFinite(v)) out[i] = v
    }
    return out
  }

  const reseedInterval = Math.max(period * 32, 64)
  let finiteRun = 0
  let sum = 0
  let peakAbsVal = 0
  let stepsSinceReseed = 0

  for (let i = 0; i < n; i++) {
    const val = dataList[i].close
    if (!Number.isFinite(val)) {
      finiteRun = 0
      sum = 0
      peakAbsVal = 0
      stepsSinceReseed = 0
      continue
    }

    peakAbsVal = Math.max(peakAbsVal, Math.abs(val))

    if (finiteRun < period) {
      sum += val
      finiteRun += 1
      if (finiteRun === period) {
        if (Number.isFinite(sum) && Math.abs(sum) >= 1e-6 * peakAbsVal) {
          out[i] = sum / period
        } else {
          let scaledMean = 0
          for (let k = i + 1 - period; k <= i; k++) scaledMean += dataList[k].close / period
          if (Number.isFinite(scaledMean)) out[i] = scaledMean
        }
        stepsSinceReseed = 0
      }
    } else {
      const trailing = dataList[i - period].close
      sum += val - trailing
      stepsSinceReseed += 1
      if (
        stepsSinceReseed >= reseedInterval ||
        !Number.isFinite(sum) ||
        Math.abs(sum) < 1e-6 * peakAbsVal
      ) {
        let reseedSum = 0
        let reseedPeak = 0
        for (let k = i + 1 - period; k <= i; k++) {
          const x = dataList[k].close
          reseedSum += x
          reseedPeak = Math.max(reseedPeak, Math.abs(x))
        }
        sum = reseedSum
        peakAbsVal = reseedPeak
        stepsSinceReseed = 0
      }
      let mean: number
      if (Number.isFinite(sum)) {
        mean = sum / period
      } else {
        mean = 0
        for (let k = i + 1 - period; k <= i; k++) mean += dataList[k].close / period
      }
      if (Number.isFinite(mean)) out[i] = mean
    }
  }

  return out
}

function computeCausalCycleNodesTs(dataList: KLineData[], atr14: Array<number | null>): Uint8Array {
  const n = dataList.length
  const nodes = new Uint8Array(n)
  if (n === 0) return nodes

  const sma20Arr = computeSmaClosesExactTs(dataList, 20)
  const sma50Arr = computeSmaClosesExactTs(dataList, 50)

  let postBreak = false
  for (let t = 0; t < n; t++) {
    const c = dataList[t].close
    const atr = Math.max(1e-9, atr14[t] ?? Math.max(dataList[t].high - dataList[t].low, Math.abs(c) * 0.015))
    const ma20 = sma20Arr[t] ?? c
    const ma50 = sma50Arr[t] ?? c
    const prevMa20 = (t >= 3 ? sma20Arr[t - 3] : null) ?? ma20
    const rising20 = ma20 > prevMa20 * 1.003
    const prevMa50 = (t >= 5 ? sma50Arr[t - 5] : null) ?? ma50
    const rising = ma50 > prevMa50 * 1.002
    const falling50 = ma50 < prevMa50 * 0.998
    const fallingSharply50 = ma50 < prevMa50 * 0.99

    let hi30 = -Infinity
    let lo30 = Infinity
    for (let k = Math.max(0, t - 30); k < Math.max(1, t); k++) {
      if (dataList[k].high > hi30) hi30 = dataList[k].high
      if (dataList[k].low < lo30) lo30 = dataList[k].low
    }
    let hi20 = -Infinity
    for (let k = Math.max(0, t - 20); k < Math.max(1, t); k++) {
      if (dataList[k].high > hi20) hi20 = dataList[k].high
    }
    let hi12 = -Infinity
    let lo12 = Infinity
    for (let k = Math.max(0, t - 11); k <= t; k++) {
      if (dataList[k].high > hi12) hi12 = dataList[k].high
      if (dataList[k].low < lo12) lo12 = dataList[k].low
    }
    const range12 = Math.max(1e-9, hi12 - lo12)
    const tightFlag12 =
      t >= 25 && Number.isFinite(lo12) && lo12 > 0 && range12 <= 3.0 * atr && range12 / lo12 <= 0.095

    let hi90 = -Infinity
    let lo150 = Infinity
    for (let k = Math.max(0, t - 150); k <= t; k++) {
      if (dataList[k].low < lo150) lo150 = dataList[k].low
    }
    for (let k = Math.max(0, t - 90); k <= t; k++) {
      if (dataList[k].high > hi90) hi90 = dataList[k].high
    }
    const hadPriorRunup = Number.isFinite(lo150) && lo150 > 0 && hi90 >= lo150 * 1.38
    const range30 = Math.max(1e-9, hi30 - lo30)
    const box = t >= 20 && range30 <= 4.8 * atr
    const looseBox = range30 >= 3.4 * atr
    const ext = ma50 > 0 ? (c - ma50) / ma50 : 0
    const stageDReclaim =
      t >= 30 &&
      c > ma50 * 1.015 &&
      dataList[t - 1].close > ma50 &&
      ma20 >= ma50 * 0.995 &&
      rising20 &&
      !fallingSharply50 &&
      lo12 > lo30 * 1.04 &&
      c > hi20
    if (t >= 30 && c < lo30 && c < ma50 && ext <= -0.03) postBreak = true
    else if ((c > ma50 * 1.04 && rising && c >= hi30) || stageDReclaim) postBreak = false

    const curBar = dataList[t]
    const blowoff =
      ext >= 0.25 &&
      curBar.high - curBar.low >= 2.2 * atr &&
      c <= curBar.open + 0.45 * (curBar.high - curBar.low)
    const isHtfReaccum =
      !postBreak && tightFlag12 && c >= ma20 * 0.985 && ma20 >= ma50 && rising && ext >= 0 && ext < 0.32

    let node = 0
    if (t < 25) node = 0
    else if (ext >= 0.34 || blowoff) node = 4
    else if (!postBreak && (c > hi30 || c > hi20) && (rising || rising20) && ext <= 0.14) node = 1
    else if (isHtfReaccum) node = 2
    else if (box) {
      if (postBreak && (c <= ma50 * 1.02 || falling50)) node = 7
      else if (
        c >= ma50 * 0.99 &&
        !falling50 &&
        ((ext < 0.16 && (!hadPriorRunup || !looseBox)) ||
          (c >= ma20 * 0.985 && ma20 >= ma50 && rising && ext < 0.32 && !looseBox))
      ) {
        node = 2
      } else if (hadPriorRunup && looseBox && (ext >= 0.08 || (!rising && c >= ma50 * 0.97))) {
        node = 5
      } else {
        node = 0
      }
    } else if (c > ma20 && ma20 >= ma50 && rising) node = 3
    else if (c < lo30 && c < ma50 && !rising) node = 6
    else if (c < ma20 && ma20 < ma50 && ext <= -0.1) node = 8
    else if (postBreak) node = 7

    nodes[t] = node
  }
  return nodes
}

export interface SumiV4PaChartPt {
  timestamp: number
  sma50?: number
  sma50Regime: 'bull' | 'neutral' | 'bear'
  cycleNode: number
  flipZone?: number
  flipZoneTouches: number
  box20SupportLow?: number
  box20Touches: number
  box55ResistanceHigh?: number
  waveTwoThirdsStop?: number
  vp60Valid: boolean
  vp60Val?: number
  vp60Poc?: number
  vp60Vah?: number
  vp60InLvnOrOpenAir: boolean
  vp60NextHvnAbove: number | null
  vp60PriorTouches20d: number
  buySignal: SumiV4BuySignalKindDto
  qmvWebappSignalEquiv: number | null
  exitSignal: SumiV4ExitSignalKindDto
  vetoReason: SumiV4VetoReasonDto | null
  tier1FlowPass: boolean
  tier1OverallPass: boolean
  bbProvenance: 'qmv_real' | 'sumi_native_bb_v41' | 'blind_normalized'
  bbStatus: QmvBbStatusTs
  tmc: number
  tma20: number
  tma50: number
  em03: number
  em05: number
  mpicpV4: number
  rs20VsVnindexPct: number
  priorityScore: number
  supplyDryupBull: boolean
  stealthAccumulation: boolean
  retailFomoVeto: boolean
  rvol5: number
  recommendedEntry: number
  recommendedStopLoss: number | null
  recommendedTargetHvn: number | null
  causalRrToHvn: number | null
}

export interface ActionRulerResolution {
  targetIndex: number
  mode: 'historical_hover' | 'active_context'
}

export function isActionableSumiV4BuySignal(sig?: string | null): boolean {
  return sig === 'trigger_m2_breakout_lvn' || sig === 'trigger_m3_flip_retest'
}

/**
 * Decision `3A`: Context-Aware Action Ruler Resolver.
 *   1. Hovering over a historical `M2 / M3` bar renders that historical bar's ruler immediately.
 *   2. Otherwise, renders the latest ruler ONLY when an `M2 / M3` trigger fired within the last `<= 5` bars
 *      OR the ticker is currently held in Portfolio / Active Trade Plan / Working Orders.
 *   3. Otherwise returns `null` (100% clean right-side whitespace).
 */
export function resolveContextAwareActionRulerTargetIndex(
  points: ReadonlyArray<{ buySignal?: string | null }>,
  crosshairDataIndex?: number,
  hasActivePositionOrPlan = false,
): ActionRulerResolution | null {
  const n = points.length
  if (n === 0) return null

  if (
    typeof crosshairDataIndex === 'number' &&
    crosshairDataIndex >= 0 &&
    crosshairDataIndex < n &&
    isActionableSumiV4BuySignal(points[crosshairDataIndex]?.buySignal)
  ) {
    return { targetIndex: crosshairDataIndex, mode: 'historical_hover' }
  }

  const lookStart = Math.max(0, n - 5)
  for (let i = n - 1; i >= lookStart; i--) {
    if (isActionableSumiV4BuySignal(points[i]?.buySignal)) {
      return { targetIndex: i, mode: 'active_context' }
    }
  }

  if (hasActivePositionOrPlan) {
    return { targetIndex: n - 1, mode: 'active_context' }
  }

  return null
}

function bbStatusLabelVi(st: string, compact = false): string {
  switch (st) {
    case 'TienKhoe':
      return compact ? 'Khỏe' : 'Tiền Khỏe'
    case 'TienDuyTri':
      return compact ? 'Duy trì' : 'Tiền Duy Trì'
    case 'TienBaoHoa':
      return compact ? 'Bão hòa' : 'Tiền Bão Hòa'
    case 'TienYeu':
    default:
      return compact ? 'Yếu' : 'Tiền Yếu'
  }
}

export function formatSumiV4FlowHudLabel(
  pt: Pick<
    SumiV4PaChartPt,
    'bbProvenance' | 'bbStatus' | 'priorityScore' | 'rs20VsVnindexPct' | 'retailFomoVeto' | 'mpicpV4'
  >,
  gearbox: MarketSlotGearboxSnapshotDto | null | undefined,
  opts: { isBlind?: boolean; isMultiPane?: boolean; paneWidth?: number } = {},
): string {
  const prio = Math.round(Number.isFinite(pt.priorityScore) ? pt.priorityScore : 50)
  if (opts.isBlind || pt.bbProvenance === 'blind_normalized') {
    const fomoTxt = pt.retailFomoVeto ? ` · ⚠ FOMO ${Math.round(pt.mpicpV4)}` : ''
    return `🔒 Luyện Mù 100.0 · ${bbStatusLabelVi(pt.bbStatus)} · Ưu tiên: ${prio}/100${fomoTxt}`
  }

  const isCompact = Boolean(opts.isMultiPane) || (typeof opts.paneWidth === 'number' && opts.paneWidth < 520)
  const slots = gearbox?.maxSlots ?? 4
  const navPct = Math.round(gearbox?.maxEquityExposurePct ?? slots * 12.5)
  const est = gearbox?.breadthIsEstimated ?? true

  if (isCompact) {
    const srcShort = pt.bbProvenance === 'qmv_real' ? '🟢BB' : '⚡BBv4.1'
    const fomoShort = pt.retailFomoVeto ? ' · ⚠FOMO' : ''
    return `${srcShort} · ${bbStatusLabelVi(pt.bbStatus, true)} · ${slots}/6S${est ? '~' : ''} · P${prio}${fomoShort}`
  }

  const srcLong = pt.bbProvenance === 'qmv_real' ? '🟢 BB Thật' : '⚡ BB v4.1'
  const rs = Number.isFinite(pt.rs20VsVnindexPct) ? pt.rs20VsVnindexPct : 0
  const rsTxt = `${rs >= 0 ? '+' : ''}${rs.toFixed(1)}%`
  const estTxt = est ? ' ~ước tính' : ''
  const fomoLong = pt.retailFomoVeto ? ` · ⚠ FOMO ${Math.round(pt.mpicpV4)}≥82` : ''
  return `${srcLong} · ${bbStatusLabelVi(pt.bbStatus)} · Hộp số TT: ${slots}/6 Slot (${navPct}% NAV${estTxt}) · Ưu tiên: ${prio}/100 · RS20: ${rsTxt}${fomoLong}`
}

/**
 * Computes the complete causal `SumiV4PaChartPt[]` series directly on `dataList`
 * (guaranteeing `100%` Y-axis price plane alignment across `Splits`, `Unadjusted`, `Blind 100.0`,
 * `> 1,000` scrolled historical bars, `Bar Replay`, `4-Grid`, and `< 1D` intraday anti-peek).
 */
export function computeSumiV4SignatureTs(
  dataList: KLineData[],
  ext: SumiV4ExtendData = {},
): SumiV4PaChartPt[] {
  const n = dataList.length
  if (n === 0) return []

  const rawTicker = (ext.ticker ?? '').trim()
  const isBlind =
    Boolean(ext.isBlindDrill) ||
    rawTicker.startsWith('MÃ ẨN') ||
    rawTicker.toUpperCase().startsWith('BLIND:')

  const atr14 = computeAtrExactTs(dataList, 14)
  const medio = computePaMedioStructureTs(dataList)
  const vpa = computeQmvMergedVpaTs(dataList, isBlind ? 0 : venueLimitPctForTickerTs(rawTicker))
  const vp60 = computeCausalRollingVp60Ts(dataList)
  const cycleNodes = computeCausalCycleNodesTs(dataList, atr14)
  const localBb = computeSumiNativeBbV41Ts(dataList)

  // Optional 1D backend cache join (`qmv_real` / `1D unadjusted + VNINDEX RS20` `sumiV4Signature`)
  const cached = !isBlind && rawTicker ? getQmvRealSeriesCache(rawTicker) : undefined
  const backendSigSorted: Array<{ dateKey: string; tsMs: number; row: SumiV4SignatureBarPointDto }> = []
  const backendSigByDate = new Map<string, { tsMs: number; row: SumiV4SignatureBarPointDto }>()

  if (
    cached &&
    cached.sourceProvenance !== 'blind_normalized' &&
    Array.isArray(cached.sumiV4Signature) &&
    cached.sumiV4Signature.length > 0
  ) {
    for (const s of cached.sumiV4Signature) {
      const tsMs = Math.abs(s.timestamp) > 100_000_000_000 ? s.timestamp : s.timestamp * 1000
      if (typeof ext.replayCursorMs === 'number' && tsMs > ext.replayCursorMs) {
        continue
      }
      const dk = barDateKeyIctTs(tsMs)
      const wrapped = { dateKey: dk, tsMs, row: s }
      backendSigByDate.set(dk, { tsMs, row: s })
      backendSigSorted.push(wrapped)
    }
    backendSigSorted.sort((a, b) => (a.dateKey < b.dateKey ? -1 : a.dateKey > b.dateKey ? 1 : 0))
  }

  const lookupPriorCompletedBackendSig = (
    strictlyBeforeDateKey: string,
    barTsMs: number,
  ): SumiV4SignatureBarPointDto | null => {
    if (backendSigSorted.length === 0) return null
    let lo = 0
    let hi = backendSigSorted.length
    while (lo < hi) {
      const mid = (lo + hi) >> 1
      if (backendSigSorted[mid].dateKey < strictlyBeforeDateKey) lo = mid + 1
      else hi = mid
    }
    if (lo <= 0) return null
    const hit = backendSigSorted[lo - 1]
    // Guard against stale multi-week/multi-year flatlines (allow <= 10 calendar days for weekends & Tet holiday)
    if (Math.abs(barTsMs - hit.tsMs) > 10 * 86_400_000) {
      return null
    }
    return hit.row
  }

  // Precompute panic-wick clipped highs/lows (`1.65 * ATR14`), SMA50, RVOL5 & O(1) Bo-Cung prefix sums on `dataList`
  const clippedHi = new Float64Array(n)
  const clippedLo = new Float64Array(n)
  const sma50Arr = computeSmaClosesExactTs(dataList, 50)
  const rvol5Arr = new Float64Array(n)
  const pVol = new Float64Array(n + 1)
  const pVol2 = new Float64Array(n + 1)
  const pSym = new Int32Array(n + 1)
  const pPeg = new Int32Array(n + 1)

  for (let i = 0; i < n; i++) {
    const b = dataList[i]
    const rawV = b.volume
    const v = typeof rawV === 'number' && Number.isFinite(rawV) ? Math.max(0, rawV) : 0
    if (i >= 4) {
      let sum5 = 0
      for (let k = i - 4; k <= i; k++) {
        const kv = dataList[k].volume
        sum5 += typeof kv === 'number' && Number.isFinite(kv) ? Math.max(0, kv) : 0
      }
      rvol5Arr[i] = sum5 > 1e-9 ? v / (sum5 / 5) : 1.0
    } else {
      rvol5Arr[i] = 1.0
    }

    // Exact match with Rust `qmv_zones.rs:93` & `sumi_v4_signature.rs:502`
    const clipAtr = Math.max(1e-9, atr14[i] ?? Math.max(1e-6, b.high - b.low))
    const bodyHi = Math.max(b.open, b.close)
    const bodyLo = Math.min(b.open, b.close)
    const maxWick = 1.65 * clipAtr
    clippedHi[i] = Math.min(b.high, bodyHi + maxWick)
    clippedLo[i] = Math.max(b.low, bodyLo - maxWick)

    // Exact match with Rust `fox_dna.rs:216-232`
    const rng = Math.max(1e-9, b.high - b.low)
    const bodyAbs = Math.abs(b.close - b.open)
    const symWick =
      bodyAbs / rng < 0.25 && Math.abs((b.high - bodyHi) - (bodyLo - b.low)) / rng < 0.2 ? 1 : 0
    let pegged = 0
    if (i >= 1) {
      const prevC = Math.max(1e-9, dataList[i - 1].close)
      const chgPct = (Math.abs(b.close - prevC) / prevC) * 100
      if (chgPct <= 0.28) pegged = 1
    }
    pVol[i + 1] = pVol[i] + v
    pVol2[i + 1] = pVol2[i] + v * v
    pSym[i + 1] = pSym[i] + symWick
    pPeg[i + 1] = pPeg[i] + pegged
  }

  // Exact 1:1 TypeScript port of Rust `fox_dna.rs:312-332` (`CausalStockDnaBarPoint.is_bo_cung`)
  const idxOrDeriv = isIndexOrDerivativesSymbolTs(rawTicker)
  const isBoCungAt = (t: number): boolean => {
    if (isBlind || idxOrDeriv || t < 29) return false
    const w0 = t - 29
    const sumV = pVol[t + 1] - pVol[w0]
    const mean = sumV / 30
    if (mean <= 1.0) return false
    const sumV2 = pVol2[t + 1] - pVol2[w0]
    const variance = Math.max(0, sumV2 / 30 - mean * mean)
    const cv = Math.sqrt(variance) / mean
    const symCnt = pSym[t + 1] - pSym[w0]
    const pegCnt = pPeg[t + 1] - pPeg[w0 + 1]
    return (
      cv < 0.08 ||
      (cv < 0.18 && (pegCnt >= 10 || symCnt >= 6)) ||
      (cv < 0.24 && symCnt >= 10)
    )
  }

  const isIntraday = isIntradayIntervalKey(ext.interval)
  const isDaily = isDailyIntervalKey(ext.interval)
  const out: SumiV4PaChartPt[] = new Array(n)

  for (let t = 0; t < n; t++) {
    const c = dataList[t]
    const prevClose = t > 0 ? dataList[t - 1].close : c.open
    const atr = Math.max(1e-9, atr14[t] ?? Math.max(c.high - c.low, Math.abs(c.close) * 0.015))
    const sma50 = sma50Arr[t] ?? undefined
    const m50Ok = sma50 !== undefined && c.close >= sma50 * 0.995
    const cycleNode = cycleNodes[t]
    const cycleOk = cycleNode <= 3

    const sma50Regime: 'bull' | 'neutral' | 'bear' =
      sma50 === undefined || !m50Ok || cycleNode >= 6
        ? 'bear'
        : cycleNode === 4 || cycleNode === 5
          ? 'neutral'
          : 'bull'

    // Resolve Tier-1 flow (`backend 1D row` when eligible & closed, else `localBb[t]`)
    const lbb = localBb.bars[t]
    const barTsMs = Math.abs(c.timestamp) > 100_000_000_000 ? c.timestamp : c.timestamp * 1000
    const dateKey = barDateKeyIctTs(c.timestamp)
    let joinedBackend: SumiV4SignatureBarPointDto | null = null
    let exactSameDayBackend = false
    if (!isBlind && backendSigSorted.length > 0) {
      if (isIntraday && isIntradaySameDayEodUnclosedIct(c.timestamp, ext.interval)) {
        // Strictly block same-day `< 15:00 ICT` 1D EOD row! Join latest prior completed day `< dateKey`.
        joinedBackend = lookupPriorCompletedBackendSig(dateKey, barTsMs)
      } else if (isDaily) {
        // On `1D`, strictly join exact same-day backend row; outside the 1,000-bar cache or on new live bars, fall back to `lbb` (zero stale flatline!).
        joinedBackend = backendSigByDate.get(dateKey)?.row ?? null
        exactSameDayBackend = joinedBackend !== null
      } else {
        const exact = backendSigByDate.get(dateKey)?.row ?? null
        exactSameDayBackend = exact !== null
        joinedBackend = exact ?? lookupPriorCompletedBackendSig(`${dateKey}~`, barTsMs)
      }
    }

    const bbProvenance: 'qmv_real' | 'sumi_native_bb_v41' | 'blind_normalized' = isBlind
      ? 'blind_normalized'
      : joinedBackend?.bbProvenance === 'qmv_real'
        ? 'qmv_real'
        : 'sumi_native_bb_v41'

    const bbStatus = ((joinedBackend?.bbStatus as QmvBbStatusTs | undefined) ?? lbb.bbStatus)
    const tmc = joinedBackend ? joinedBackend.tmc : lbb.tmc
    const tma20 = joinedBackend ? joinedBackend.tma20 : lbb.tma20
    const tma50 = joinedBackend ? joinedBackend.tma50 : lbb.tma50
    const em03 = joinedBackend ? joinedBackend.em03 : lbb.em03
    const em05 = joinedBackend ? joinedBackend.em05 : lbb.em05
    const mpicpV4 = joinedBackend ? joinedBackend.mpicpV4 : lbb.mpicpV4
    const rs20VsVnindexPct = isBlind
      ? 0
      : joinedBackend
        ? joinedBackend.rs20VsVnindexPct
        : lbb.rs20VsVnindexPct
    const priorityScore = joinedBackend ? joinedBackend.priorityScore : lbb.tieBreakerPriorityScore
    const supplyDryupBull = joinedBackend ? joinedBackend.supplyDryupBull : lbb.supplyDryupBull
    const stealthAccumulation = joinedBackend
      ? joinedBackend.stealthAccumulation
      : lbb.stealthAccumulation
    const retailFomoVeto = joinedBackend ? joinedBackend.retailFomoVeto : lbb.retailFomoVeto
    const tier1FlowPass = joinedBackend ? joinedBackend.tier1FlowPass : lbb.passesTier1FlowGate

    const boCung = exactSameDayBackend
      ? joinedBackend?.vetoReason === 'bo_cung_manipulated'
      : joinedBackend?.vetoReason === 'bo_cung_manipulated' || isBoCungAt(t)
    const vniAboveSma50 = joinedBackend?.vetoReason !== 'vnindex_below_sma50'
    const tier1OverallPass = !boCung && vniAboveSma50 && m50Ok && cycleOk && tier1FlowPass

    // Step-2 Price-Volume Structure strictly on `dataList` Y-axis coordinates
    const mp = medio[t]
    const flipZone = mp?.flipZoneLevel ?? undefined
    const flipZoneTouches = flipZone !== undefined ? mp.keylevelTouches : 0

    // 20d clipped box floor & touch count (`M1` reference) + 55d clipped resistance & 2/3 wave stop
    let box20SupportLow: number | undefined
    let box20Touches = 0
    if (t >= 20) {
      let lo20 = Infinity
      for (let k = t - 20; k < t; k++) {
        if (clippedLo[k] < lo20) lo20 = clippedLo[k]
      }
      if (Number.isFinite(lo20)) {
        box20SupportLow = lo20
        const tol = Math.max(0.45 * atr, Math.abs(c.close) * 0.004)
        let lastTouch = -10
        for (let k = t - 20; k <= t; k++) {
          if (dataList[k].low <= lo20 + tol && k >= lastTouch + 3) {
            box20Touches += 1
            lastTouch = k
          }
        }
      }
    }

    let box55ResistanceHigh: number | undefined
    let box55SupportLow: number | undefined
    let waveTwoThirdsStop: number | undefined
    let rawBreakoutBody23 = false
    if (t >= 10) {
      const ws = Math.max(0, t - 55)
      let sup55 = Infinity
      let res55 = -Infinity
      for (let k = ws; k < t; k++) {
        if (clippedLo[k] < sup55) sup55 = clippedLo[k]
        if (clippedHi[k] > res55) res55 = clippedHi[k]
      }
      if (Number.isFinite(res55) && Number.isFinite(sup55)) {
        box55ResistanceHigh = res55
        box55SupportLow = sup55
        if (Math.max(res55, c.high) > sup55 + 2.0 * atr) {
          waveTwoThirdsStop = sup55 + (2 / 3) * (Math.max(res55, c.high) - sup55)
        }
        // Exact match with Rust `qmv_zones.rs:198-199`
        const body = c.close - c.open
        rawBreakoutBody23 = body > 0 && c.close > res55 && c.close - res55 >= (2 / 3) * body
      }
    }

    const vp = vp60[t]
    const rvol5 = rvol5Arr[t]
    const rvol5Prev = t > 0 ? rvol5Arr[t - 1] : 1.0
    const curVpa = vpa[t]
    const prevVpa = t > 0 ? vpa[t - 1] : curVpa

    const stopAnchor = (flipZone ?? box55SupportLow ?? c.low) - 0.5 * atr
    const risk = Math.max(0.8 * atr, c.close - stopAnchor)
    const recommendedStopLoss = c.close > 0 ? Math.max(0, c.close - risk) : null
    const recommendedTargetHvn = vp.nextHvnAbove
    const causalRrToHvn =
      vp.nextHvnAbove !== null ? Math.max(0, vp.nextHvnAbove - c.close) / Math.max(1e-9, risk) : null

    // M3: Retest Medio 2-Bar Confirmed Flip-Zone (`1..=2` touches, dead `qmv_sup_touch` removed per `1A`)
    const medioFlipTouch =
      flipZone !== undefined &&
      flipZoneTouches >= 1 &&
      flipZoneTouches <= 2 &&
      c.low <= flipZone + 0.4 * atr &&
      c.close >= flipZone * 0.995
    const vpShelfSupport =
      !vp.valid ||
      (vp.priorVahPocTouches20d <= 2 &&
        c.close >= vp.valPrice * 0.985 &&
        c.low <= Math.max(vp.vahPrice, vp.pocPrice) + 0.7 * atr)
    const drySupply =
      prevVpa.vpaState === 'tiet_cung2_a2' ||
      curVpa.vpaState === 'tiet_cung2_a2' ||
      supplyDryupBull ||
      rvol5Prev <= SUMI_V4_DRY_RVOL_MAX_TS
    const rng = Math.max(1e-9, c.high - c.low)
    const closeLoc = Math.max(0, Math.min(1, (c.close - c.low) / rng))
    const demandReturn =
      curVpa.vpaState === 'healthy_absorption' ||
      curVpa.spring ||
      curVpa.killRed ||
      (closeLoc >= 0.65 && rvol5 >= 1.05)

    const m3StructureReady =
      t >= 55 &&
      m50Ok &&
      cycleOk &&
      medioFlipTouch &&
      vpShelfSupport &&
      drySupply &&
      demandReturn &&
      c.close > c.open &&
      c.close > prevClose

    // M2: Breakout >= 2/3 body (`RVOL_SMA5 >= 1.25`) into VP60 LVN / Open Air
    const m2StructureReady =
      t >= 55 &&
      m50Ok &&
      cycleOk &&
      rawBreakoutBody23 &&
      rvol5 >= SUMI_V4_BO_RVOL_MIN_TS &&
      vp.inLvnOrOpenAir &&
      c.close > c.open

    let vetoExhaustion3Day = false
    if (t >= 3) {
      const threeUp =
        c.close > prevClose &&
        prevClose > dataList[t - 2].close &&
        dataList[t - 2].close > dataList[t - 3].close
      const runSpan = c.high - Math.min(dataList[t - 3].close, dataList[t - 2].low)
      const nearHvn = vp.nextHvnAbove !== null && vp.nextHvnAbove <= c.close + 0.85 * atr
      if (threeUp && runSpan >= 2.0 * atr && nearHvn && !rawBreakoutBody23) {
        vetoExhaustion3Day = true
      }
    }
    const vetoCausalRr =
      t >= 55 && causalRrToHvn !== null && causalRrToHvn < SUMI_V4_MIN_CAUSAL_RR_TO_HVN_TS
    const veto3DayOrRr = vetoExhaustion3Day || vetoCausalRr
    const thirdTouchWeakened =
      flipZoneTouches >= 3 && flipZone !== undefined && c.low <= flipZone + 0.4 * atr

    const watchM1Ready =
      !boCung &&
      t >= 20 &&
      cycleNode < 6 &&
      box20Touches >= 2 &&
      box20Touches <= 3 &&
      box20SupportLow !== undefined &&
      c.low <= box20SupportLow + 0.45 * atr &&
      c.close >= box20SupportLow * 0.99 &&
      c.close >= c.open

    let buySignal: SumiV4BuySignalKindDto = 'none'
    if (tier1OverallPass && !veto3DayOrRr && m2StructureReady) {
      buySignal = 'trigger_m2_breakout_lvn'
    } else if (tier1OverallPass && !veto3DayOrRr && m3StructureReady) {
      buySignal = 'trigger_m3_flip_retest'
    } else if (watchM1Ready) {
      buySignal = 'watch_m1_support'
    }

    const qmvWebappSignalEquiv =
      buySignal === 'trigger_m2_breakout_lvn'
        ? 4
        : buySignal === 'trigger_m3_flip_retest'
          ? 3
          : buySignal === 'watch_m1_support'
            ? 2
            : null

    let vetoReason: SumiV4VetoReasonDto | null = null
    if (!isActionableSumiV4BuySignal(buySignal)) {
      if (boCung) vetoReason = 'bo_cung_manipulated'
      else if (!vniAboveSma50) vetoReason = 'vnindex_below_sma50'
      else if (sma50 !== undefined && (!m50Ok || !cycleOk)) vetoReason = 'below_sma50_or_bear_cycle'
      else if (retailFomoVeto) vetoReason = 'retail_fomo_mpicp82'
      else if (!tier1FlowPass) vetoReason = 'weak_flow_or_outflow'
      else if (vetoExhaustion3Day) vetoReason = 'three_day_exhaustion_near_hvn'
      else if (vetoCausalRr) vetoReason = 'causal_rr_below12'
      else if (thirdTouchWeakened) vetoReason = 'third_touch_weakened'
    }

    // Exit warnings (1:1 with Rust `sumi_v4_signature.rs:753-794`)
    let exitSignal: SumiV4ExitSignalKindDto = 'none'
    if (t >= 55) {
      const extendedStalling =
        sma50 !== undefined &&
        c.close >= sma50 * 1.2 &&
        (curVpa.vpaState === 'stalling_high_vol' || curVpa.killGreen) &&
        c.close < c.open
      const m50Prev = (t > 0 ? sma50Arr[t - 1] : null) ?? sma50
      const m50Broken =
        sma50 !== undefined &&
        m50Prev !== undefined &&
        ((c.close < sma50 && prevClose < m50Prev) || (c.close < sma50 * 0.975 && c.close < c.open))
      if (curVpa.vpaState === 'christmas_tree_climax') {
        exitSignal = 'christmas_tree_climax'
      } else if (extendedStalling) {
        exitSignal = 'extended_stalling_high_vol'
      } else if (exactSameDayBackend && joinedBackend?.exitSignal === 'consensus_bear_div_outflow') {
        exitSignal = 'consensus_bear_div_outflow'
      } else if (exactSameDayBackend && joinedBackend?.exitSignal === 'vnindex_bear_defense') {
        exitSignal = 'vnindex_bear_defense'
      } else if (cycleNode === 6 || cycleNode === 7 || m50Broken) {
        exitSignal = 'broken_sma50_or_node67'
      }
    }

    out[t] = {
      timestamp: c.timestamp,
      sma50,
      sma50Regime,
      cycleNode,
      flipZone,
      flipZoneTouches,
      box20SupportLow,
      box20Touches,
      box55ResistanceHigh,
      waveTwoThirdsStop,
      vp60Valid: vp.valid,
      vp60Val: vp.valid ? vp.valPrice : undefined,
      vp60Poc: vp.valid ? vp.pocPrice : undefined,
      vp60Vah: vp.valid ? vp.vahPrice : undefined,
      vp60InLvnOrOpenAir: vp.inLvnOrOpenAir,
      vp60NextHvnAbove: vp.nextHvnAbove,
      vp60PriorTouches20d: vp.priorVahPocTouches20d,
      buySignal,
      qmvWebappSignalEquiv,
      exitSignal,
      vetoReason,
      tier1FlowPass,
      tier1OverallPass,
      bbProvenance,
      bbStatus,
      tmc,
      tma20,
      tma50,
      em03,
      em05,
      mpicpV4,
      rs20VsVnindexPct,
      priorityScore,
      supplyDryupBull,
      stealthAccumulation,
      retailFomoVeto,
      rvol5,
      recommendedEntry: c.close,
      recommendedStopLoss,
      recommendedTargetHvn,
      causalRrToHvn,
    }
  }

  return out
}

// Per-indicator crosshair hover tracker & microtask coalescer (zero React re-renders or layout thrash during 120Hz cursor sweeps)
const hoveredCrosshairIndexByIndicatorId = new Map<string, number | undefined>()
const pendingHoverRepaintByIndicatorId = new Set<string>()

function isLightTheme(): boolean {
  return typeof document !== 'undefined' && document.documentElement.dataset.theme === 'light'
}

function fmtChartPrice(v: number | null | undefined, isBlind: boolean): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return '—'
  if (isBlind || Math.abs(v) < 2_000) {
    return v.toFixed(2)
  }
  return Math.round(v).toLocaleString('en-US')
}

function buySignalTooltipVi(sig: SumiV4BuySignalKindDto): string {
  switch (sig) {
    case 'trigger_m2_breakout_lvn':
      return '★ M2 · Vượt Cản LVN (Tương ứng QMV Signal 4)'
    case 'trigger_m3_flip_retest':
      return '★ M3 · Retest Tiết Cung (Tương ứng QMV Signal 3)'
    case 'watch_m1_support':
      return '◇ Vùng Nền M1 · Quan sát (Tương ứng QMV Signal 1–2)'
    default:
      return 'Chờ hội tụ M2 / M3'
  }
}

function exitBadgeVi(sig: SumiV4ExitSignalKindDto): string {
  switch (sig) {
    case 'christmas_tree_climax':
      return '🎄 Climax'
    case 'extended_stalling_high_vol':
      return '⚠ Đạp Ga Kẹt'
    case 'consensus_bear_div_outflow':
      return '⚠ PK+Tiền Ra'
    case 'vnindex_bear_defense':
      return '⚠ VNI Gãy'
    case 'broken_sma50_or_node67':
      return '✕ Gãy Nền'
    default:
      return ''
  }
}

function vetoLabelVi(v: SumiV4VetoReasonDto | null): string {
  switch (v) {
    case 'bo_cung_manipulated':
      return 'Khóa Bo cung'
    case 'vnindex_below_sma50':
      return 'VNINDEX < SMA50'
    case 'below_sma50_or_bear_cycle':
      return 'Dưới SMA50 / Nút 4..8'
    case 'retail_fomo_mpicp82':
      return 'Khóa FOMO MPICP ≥ 82'
    case 'weak_flow_or_outflow':
      return 'Chưa đạt Tầng 1 Tiền vào'
    case 'three_day_exhaustion_near_hvn':
      return 'Kéo nóng 3P sát HVN'
    case 'causal_rr_below12':
      return 'R:R < 1.2 trước HVN'
    case 'third_touch_weakened':
      return 'Chạm ≥3 suy yếu'
    default:
      return 'Sạch cổng'
  }
}

function drawRoundedPill(
  ctx: CanvasRenderingContext2D,
  centerX: number,
  centerY: number,
  label: string,
  bgColor: string,
  borderColor: string,
  textColor: string,
): void {
  ctx.save()
  ctx.font = '700 9.5px Inter, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif'
  const tw = ctx.measureText(label).width
  const pw = tw + 11
  const ph = 16
  const x = centerX - pw / 2
  const y = centerY - ph / 2
  ctx.fillStyle = bgColor
  ctx.strokeStyle = borderColor
  ctx.lineWidth = 1
  ctx.beginPath()
  ctx.roundRect(x, y, pw, ph, 4)
  ctx.fill()
  ctx.stroke()
  ctx.fillStyle = textColor
  ctx.textAlign = 'center'
  ctx.textBaseline = 'middle'
  ctx.fillText(label, centerX, centerY + 0.5)
  ctx.restore()
}

// ─── 1. `SUMI_V4_PA_STRUCTURE` (`candle_pane` Zero-Config Overlay) ─────────────

export const sumiV4PaStructureIndicator: IndicatorTemplate<SumiV4PaChartPt> = {
  name: 'SUMI_V4_PA_STRUCTURE',
  shortName: 'Sumi v4 PA × VP60',
  series: 'price',
  calcParams: [],
  figures: [],
  shouldUpdate: shouldUpdateSumiV4Indicator,
  calc: (dataList, indicator) => {
    const ext = (indicator.extendData as SumiV4ExtendData | undefined) ?? {}
    return computeSumiV4SignatureTs(dataList, ext)
  },
  createTooltipDataSource: ({ chart, indicator, crosshair }) => {
    const indKey = `${indicator.paneId}:${indicator.id ?? indicator.name}`
    const prevHoverIdx = hoveredCrosshairIndexByIndicatorId.get(indKey)
    // KLineChart v10 sets `crosshair.dataIndex = dataList.length - 1` when the cursor leaves the chart (`x` & `paneId` undefined).
    const isCursorActive =
      typeof crosshair.x === 'number' || typeof crosshair.paneId === 'string'
    const nextHoverIdx = isCursorActive ? crosshair.dataIndex : undefined
    hoveredCrosshairIndexByIndicatorId.set(indKey, nextHoverIdx)

    const res = indicator.result
    const ext = (indicator.extendData as SumiV4ExtendData | undefined) ?? {}
    if (prevHoverIdx !== nextHoverIdx) {
      const prevWasActionable =
        typeof prevHoverIdx === 'number' &&
        isActionableSumiV4BuySignal(res[prevHoverIdx]?.buySignal)
      const nextIsActionable =
        typeof nextHoverIdx === 'number' &&
        isActionableSumiV4BuySignal(res[nextHoverIdx]?.buySignal)
      if ((prevWasActionable || nextIsActionable) && !pendingHoverRepaintByIndicatorId.has(indKey)) {
        pendingHoverRepaintByIndicatorId.add(indKey)
        queueMicrotask(() => {
          pendingHoverRepaintByIndicatorId.delete(indKey)
          try {
            const chartWithUpdatePane = chart as unknown as {
              updatePane?: (level?: number, paneId?: string) => void
              overrideIndicator: typeof chart.overrideIndicator
            }
            if (typeof chartWithUpdatePane.updatePane === 'function') {
              // UpdateLevel.Main (0): repaints only `candle_pane` main canvas without re-entering tooltip overlay or rebuilding Y-axes!
              chartWithUpdatePane.updatePane(0, indicator.paneId)
            } else {
              const latestIdx = hoveredCrosshairIndexByIndicatorId.get(indKey)
              const latestActionable =
                typeof latestIdx === 'number' &&
                isActionableSumiV4BuySignal(res[latestIdx]?.buySignal)
              const nextMarker =
                latestActionable && typeof latestIdx === 'number' ? latestIdx : -1
              if (ext.hoverRulerIdx !== nextMarker) {
                chart.overrideIndicator({
                  id: indicator.id,
                  name: indicator.name,
                  paneId: indicator.paneId,
                  extendData: { ...ext, hoverRulerIdx: nextMarker },
                })
              }
            }
          } catch {
            // Safe ignore if chart instance was disposed before microtask flushed
          }
        })
      }
    }

    const idx = crosshair.dataIndex !== undefined ? crosshair.dataIndex : res.length - 1
    const pt = res[idx]
    const isBlind = Boolean(ext.isBlindDrill) || pt?.bbProvenance === 'blind_normalized'

    const legends: TooltipLegend[] = pt
      ? [
          { title: 'Điểm mua: ', value: buySignalTooltipVi(pt.buySignal) },
          {
            title: 'Flip-Zone: ',
            value:
              pt.flipZone !== undefined
                ? `${fmtChartPrice(pt.flipZone, isBlind)} (Chạm ${pt.flipZoneTouches}${pt.flipZoneTouches >= 3 ? ' ⚠' : ''})`
                : '—',
          },
          {
            title: 'VP60 POC/VAH: ',
            value: pt.vp60Valid
              ? `${fmtChartPrice(pt.vp60Poc, isBlind)} / ${fmtChartPrice(pt.vp60Vah, isBlind)}`
              : '—',
          },
          {
            title: 'Cản HVN & R:R: ',
            value:
              pt.vp60NextHvnAbove !== null
                ? `${fmtChartPrice(pt.vp60NextHvnAbove, isBlind)} (${pt.causalRrToHvn !== null ? `${pt.causalRrToHvn.toFixed(2)}R` : '—'})`
                : 'Thoáng cản (Open Air)',
          },
          ...(pt.vetoReason
            ? [{ title: 'Cổng lọc: ', value: vetoLabelVi(pt.vetoReason) }]
            : []),
        ]
      : []

    return {
      name: 'Sumi v4 · Cấu Trúc PA × VP60',
      calcParamsText: '',
      legends,
      features:
        (indicator.styles as { tooltip?: { features?: never[] } } | null)?.tooltip?.features ?? [],
    }
  },
  draw: ({ ctx, chart, indicator, xAxis, yAxis, bounding }) => {
    const res = indicator.result
    if (res.length === 0) return false
    const dataList = chart.getDataList()
    const range = chart.getVisibleRange()
    const from = Math.max(0, range.from)
    const to = Math.min(res.length - 1, range.to)
    if (from > to) return false

    const ext = (indicator.extendData as SumiV4ExtendData | undefined) ?? {}
    const isBlind = Boolean(ext.isBlindDrill) || res[res.length - 1]?.bbProvenance === 'blind_normalized'
    const light = isLightTheme()

    ctx.save()

    // Layer 2: Causal Rolling VP60 Shelf (`[VAL .. VAH]`, `POC`, `Next HVN Above` / `Open Air`) over latest 60 bars
    const lastIdx = res.length - 1
    const lastPt = res[lastIdx]
    if (lastPt?.vp60Valid && lastPt.vp60Val !== undefined && lastPt.vp60Vah !== undefined && lastPt.vp60Poc !== undefined) {
      const shelfStartIdx = Math.max(0, lastIdx - 60)
      const x0 = Math.max(0, xAxis.convertToPixel(shelfStartIdx))
      const x1 = Math.min(bounding.width - 4, Math.max(x0 + 24, xAxis.convertToPixel(lastIdx) + 46))
      const yVah = yAxis.convertToPixel(lastPt.vp60Vah)
      const yVal = yAxis.convertToPixel(lastPt.vp60Val)
      const yPoc = yAxis.convertToPixel(lastPt.vp60Poc)

      ctx.fillStyle = light ? 'rgba(41, 98, 255, 0.09)' : 'rgba(41, 98, 255, 0.07)'
      ctx.fillRect(x0, Math.min(yVah, yVal), Math.max(12, x1 - x0), Math.max(2, Math.abs(yVal - yVah)))

      ctx.strokeStyle = 'rgba(41, 98, 255, 0.35)'
      ctx.lineWidth = 1
      ctx.setLineDash([3, 3])
      ctx.beginPath()
      ctx.moveTo(x0, yVah)
      ctx.lineTo(x1, yVah)
      ctx.moveTo(x0, yVal)
      ctx.lineTo(x1, yVal)
      ctx.stroke()
      ctx.setLineDash([])

      // POC solid cobalt ray
      ctx.strokeStyle = '#2962FF'
      ctx.lineWidth = 1.6
      ctx.beginPath()
      ctx.moveTo(x0, yPoc)
      ctx.lineTo(x1, yPoc)
      ctx.stroke()

      ctx.font = '600 9.5px Inter, sans-serif'
      ctx.textAlign = 'right'
      ctx.fillStyle = '#2962FF'
      ctx.fillText(`POC 60d ${fmtChartPrice(lastPt.vp60Poc, isBlind)}`, x1 - 2, yPoc - 4)

      if (lastPt.vp60NextHvnAbove !== null) {
        const yHvn = yAxis.convertToPixel(lastPt.vp60NextHvnAbove)
        ctx.strokeStyle = '#F59E0B'
        ctx.lineWidth = 1.35
        ctx.setLineDash([5, 4])
        ctx.beginPath()
        ctx.moveTo(x0, yHvn)
        ctx.lineTo(x1, yHvn)
        ctx.stroke()
        ctx.setLineDash([])
        ctx.fillStyle = light ? '#B45309' : '#F59E0B'
        const rrTxt = lastPt.causalRrToHvn !== null ? ` · R:R ${lastPt.causalRrToHvn.toFixed(2)}` : ''
        ctx.fillText(`Cản HVN ${fmtChartPrice(lastPt.vp60NextHvnAbove, isBlind)}${rrTxt}`, x1 - 2, yHvn - 4)
      }
    }

    // Layer 1: 3-Color Segmented `SMA50` Regime Line
    ctx.lineWidth = 1.85
    for (let i = Math.max(1, from); i <= to; i++) {
      const p0 = res[i - 1]
      const p1 = res[i]
      if (p0?.sma50 === undefined || p1?.sma50 === undefined) continue
      ctx.strokeStyle =
        p1.sma50Regime === 'bull'
          ? '#089981'
          : p1.sma50Regime === 'neutral'
            ? '#787B86'
            : '#F23645'
      ctx.beginPath()
      ctx.moveTo(xAxis.convertToPixel(i - 1), yAxis.convertToPixel(p0.sma50))
      ctx.lineTo(xAxis.convertToPixel(i), yAxis.convertToPixel(p1.sma50))
      ctx.stroke()
    }

    // Layer 3a: Medio 2-Bar Confirmed Flip-Zone segments (`#0EA5E9` solid <=2 touches -> `#F97316` dashed >=3 touches)
    for (let i = Math.max(1, from); i <= to; i++) {
      const p0 = res[i - 1]
      const p1 = res[i]
      if (p0?.flipZone === undefined || p1?.flipZone === undefined) continue
      if (Math.abs(p1.flipZone - p0.flipZone) > Math.abs(p1.flipZone) * 0.0005) continue
      const weakened = p1.flipZoneTouches >= 3
      ctx.strokeStyle = weakened ? '#F97316' : '#0EA5E9'
      ctx.lineWidth = 1.65
      if (weakened) ctx.setLineDash([5, 4])
      else ctx.setLineDash([])
      const yFz = yAxis.convertToPixel(p1.flipZone)
      ctx.beginPath()
      ctx.moveTo(xAxis.convertToPixel(i - 1), yFz)
      ctx.lineTo(xAxis.convertToPixel(i), yFz)
      ctx.stroke()
    }
    ctx.setLineDash([])

    if (lastPt?.flipZone !== undefined) {
      const yFz = yAxis.convertToPixel(lastPt.flipZone)
      const xEnd = Math.min(bounding.width - 6, xAxis.convertToPixel(lastIdx) + 44)
      const weakened = lastPt.flipZoneTouches >= 3
      ctx.font = '600 9.5px Inter, sans-serif'
      ctx.textAlign = 'right'
      ctx.fillStyle = weakened ? '#F97316' : '#0EA5E9'
      const fzLbl = weakened
        ? `Flip-Zone ${fmtChartPrice(lastPt.flipZone, isBlind)} · ⚠ Chạm ≥3`
        : `Flip-Zone ${fmtChartPrice(lastPt.flipZone, isBlind)} · Chạm ${lastPt.flipZoneTouches}/2`
      ctx.fillText(fzLbl, xEnd, yFz + 11)
    }

    // Layer 3b (`Decision 1A`): Subtle dotted `Vùng Nền Tham Chiếu M1` (20d Box Floor — NEVER renders auto-buy pill!)
    if (lastPt?.box20SupportLow !== undefined && lastPt.box20Touches >= 2) {
      const yM1 = yAxis.convertToPixel(lastPt.box20SupportLow)
      const xStart = Math.max(0, xAxis.convertToPixel(Math.max(0, lastIdx - 20)))
      const xEnd = Math.min(bounding.width - 6, xAxis.convertToPixel(lastIdx) + 32)
      ctx.strokeStyle = 'rgba(148, 163, 184, 0.45)'
      ctx.lineWidth = 1.15
      ctx.setLineDash([2, 3])
      ctx.beginPath()
      ctx.moveTo(xStart, yM1)
      ctx.lineTo(xEnd, yM1)
      ctx.stroke()
      ctx.setLineDash([])
      ctx.font = '500 9px Inter, sans-serif'
      ctx.textAlign = 'left'
      ctx.fillStyle = light ? 'rgba(71, 85, 105, 0.78)' : 'rgba(148, 163, 184, 0.75)'
      ctx.fillText(`Nền M1 (Quan sát · Chạm #${lastPt.box20Touches})`, xStart + 4, yM1 + 10)
    }

    // Layer 4 (`Decision 4A`): Actionable `M2` / `M3` Candle Pills + Top Exit Warnings
    let lastBuyPillX = -200
    let lastExitTagX = -200
    for (let i = from; i <= to; i++) {
      const pt = res[i]
      const bar = dataList[i]
      if (!pt || !bar) continue
      const x = xAxis.convertToPixel(i)

      if (pt.buySignal === 'trigger_m2_breakout_lvn') {
        const yLow = yAxis.convertToPixel(bar.low)
        const yOff = Math.abs(x - lastBuyPillX) < 74 ? 34 : 18
        drawRoundedPill(
          ctx,
          x,
          Math.min(bounding.height - 10, yLow + yOff),
          'M2 · Vượt Cản LVN',
          'rgba(5, 150, 105, 0.92)',
          '#10B981',
          '#ECFDF5',
        )
        lastBuyPillX = x
      } else if (pt.buySignal === 'trigger_m3_flip_retest') {
        const yLow = yAxis.convertToPixel(bar.low)
        const yOff = Math.abs(x - lastBuyPillX) < 74 ? 34 : 18
        drawRoundedPill(
          ctx,
          x,
          Math.min(bounding.height - 10, yLow + yOff),
          'M3 · Retest Tiết Cung',
          'rgba(2, 132, 199, 0.92)',
          '#38BDF8',
          '#F0F9FF',
        )
        lastBuyPillX = x
      }

      const exLbl = exitBadgeVi(pt.exitSignal)
      if (
        exLbl &&
        (pt.exitSignal !== 'broken_sma50_or_node67' ||
          i === from ||
          res[i - 1]?.exitSignal !== 'broken_sma50_or_node67')
      ) {
        if (Math.abs(x - lastExitTagX) >= 48 || pt.exitSignal === 'christmas_tree_climax') {
          const yHi = yAxis.convertToPixel(bar.high)
          ctx.font = '700 9.5px Inter, sans-serif'
          ctx.textAlign = 'center'
          ctx.fillStyle = '#EF4444'
          ctx.fillText(exLbl, x, Math.max(24, yHi - 9))
          lastExitTagX = x
        }
      }
    }

    // Layer 5 (`Decision 3A`): Context-Aware Action Ruler (`SL`, `2/3 Sóng`, `Target HVN · R:R`)
    const indKey = `${indicator.paneId}:${indicator.id ?? indicator.name}`
    const hoveredIdx = hoveredCrosshairIndexByIndicatorId.get(indKey)
    const rulerTarget = resolveContextAwareActionRulerTargetIndex(
      res,
      hoveredIdx,
      Boolean(ext.hasActivePositionOrPlan),
    )

    if (rulerTarget) {
      const rIdx = rulerTarget.targetIndex
      const rPt = res[rIdx]
      if (rPt && rPt.recommendedStopLoss !== null) {
        const anchorX =
          rulerTarget.mode === 'historical_hover'
            ? xAxis.convertToPixel(rIdx) + 10
            : xAxis.convertToPixel(lastIdx) + 12
        const rulerW = Math.min(118, Math.max(54, bounding.width - anchorX - 6))
        if (rulerW >= 48 && anchorX < bounding.width - 24) {
          const entryPx = rPt.recommendedEntry
          const slPx = rPt.recommendedStopLoss
          const risk = Math.max(1e-6, Math.abs(entryPx - slPx))
          const tpPx =
            rPt.recommendedTargetHvn !== null && rPt.recommendedTargetHvn > entryPx
              ? rPt.recommendedTargetHvn
              : entryPx + 2.0 * risk
          const rrVal = (tpPx - entryPx) / risk

          const yEntry = yAxis.convertToPixel(entryPx)
          const ySl = yAxis.convertToPixel(slPx)
          const yTp = yAxis.convertToPixel(tpPx)

          // Reward zone (emerald translucent) & Risk zone (crimson translucent)
          ctx.fillStyle = 'rgba(16, 185, 129, 0.11)'
          ctx.fillRect(anchorX, Math.min(yTp, yEntry), rulerW, Math.max(2, Math.abs(yEntry - yTp)))
          ctx.fillStyle = 'rgba(239, 68, 68, 0.11)'
          ctx.fillRect(anchorX, Math.min(yEntry, ySl), rulerW, Math.max(2, Math.abs(ySl - yEntry)))

          const drawRulerLine = (y: number, color: string, label: string, dashed = false) => {
            ctx.strokeStyle = color
            ctx.lineWidth = 1.25
            ctx.setLineDash(dashed ? [4, 3] : [])
            ctx.beginPath()
            ctx.moveTo(anchorX, y)
            ctx.lineTo(anchorX + rulerW, y)
            ctx.stroke()
            ctx.setLineDash([])
            ctx.font = '700 9px Inter, sans-serif'
            ctx.textAlign = 'left'
            ctx.fillStyle = color
            ctx.fillText(label, anchorX + 3, y - 3)
          }

          const tpLbl =
            rPt.recommendedTargetHvn !== null
              ? `HVN ${fmtChartPrice(tpPx, isBlind)} (${rrVal.toFixed(2)}R)`
              : `Open Air ${fmtChartPrice(tpPx, isBlind)} (2.0R)`
          drawRulerLine(yTp, '#10B981', tpLbl)
          drawRulerLine(yEntry, '#38BDF8', `Entry ${fmtChartPrice(entryPx, isBlind)}`)
          drawRulerLine(ySl, '#EF4444', `SL ${fmtChartPrice(slPx, isBlind)}`)

          if (rPt.waveTwoThirdsStop !== undefined && rPt.waveTwoThirdsStop > slPx && rPt.waveTwoThirdsStop < tpPx) {
            drawRulerLine(
              yAxis.convertToPixel(rPt.waveTwoThirdsStop),
              '#F59E0B',
              `2/3 Sóng ${fmtChartPrice(rPt.waveTwoThirdsStop, isBlind)}`,
              true,
            )
          }
        }
      }
    }

    ctx.restore()
    return false
  },
}

// ─── 2. `SUMI_V4_FLOW_PULSE` (Zero-Config Sub-Pane Money-Box Cloud + HUD Pill) ─

export interface SumiV4FlowChartPt {
  tmc?: number
  tma20?: number
  tma50?: number
  em03: number
  em05: number
  mpicpV4: number
  rs20VsVnindexPct: number
  priorityScore: number
  bbProvenance: 'qmv_real' | 'sumi_native_bb_v41' | 'blind_normalized'
  bbStatus: QmvBbStatusTs
  supplyDryupBull: boolean
  stealthAccumulation: boolean
  retailFomoVeto: boolean
  demandConfirmPulse: boolean
  climaxWarn: boolean
}

export const sumiV4FlowPulseIndicator: IndicatorTemplate<SumiV4FlowChartPt> = {
  name: 'SUMI_V4_FLOW_PULSE',
  shortName: 'Sumi v4 Flow',
  series: 'normal',
  precision: 2,
  shouldOhlc: false,
  calcParams: [],
  shouldUpdate: shouldUpdateSumiV4Indicator,
  figures: [
    { key: 'tmc', title: 'TMC: ', type: 'line', styles: () => ({ color: '#10B981', size: 1.85 }) },
    { key: 'tma20', title: 'TMA20: ', type: 'line', styles: () => ({ color: '#3B82F6', size: 1.45 }) },
    {
      key: 'tma50',
      title: 'TMA50: ',
      type: 'line',
      styles: () => ({ color: '#F59E0B', size: 1.25, style: 'dashed' }),
    },
  ],
  calc: (dataList, indicator) => {
    const ext = (indicator.extendData as SumiV4ExtendData | undefined) ?? {}
    const sig = computeSumiV4SignatureTs(dataList, ext)
    return sig.map((pt) => ({
      tmc: pt.tmc,
      tma20: pt.tma20,
      tma50: pt.tma50,
      em03: pt.em03,
      em05: pt.em05,
      mpicpV4: pt.mpicpV4,
      rs20VsVnindexPct: pt.rs20VsVnindexPct,
      priorityScore: pt.priorityScore,
      bbProvenance: pt.bbProvenance,
      bbStatus: pt.bbStatus,
      supplyDryupBull: pt.supplyDryupBull,
      stealthAccumulation: pt.stealthAccumulation,
      retailFomoVeto: pt.retailFomoVeto,
      demandConfirmPulse:
        isActionableSumiV4BuySignal(pt.buySignal) || (pt.em03 > 0 && pt.rvol5 >= 1.25),
      climaxWarn: pt.exitSignal === 'christmas_tree_climax' || pt.retailFomoVeto,
    }))
  },
  createTooltipDataSource: ({ indicator, crosshair }) => {
    const res = indicator.result
    const idx = crosshair.dataIndex !== undefined ? crosshair.dataIndex : res.length - 1
    const pt = res[idx]
    const ext = (indicator.extendData as SumiV4ExtendData | undefined) ?? {}
    const isBlind = Boolean(ext.isBlindDrill) || pt?.bbProvenance === 'blind_normalized'
    const fmt = (v?: number) => (typeof v === 'number' && Number.isFinite(v) ? v.toFixed(2) : '—')
    const fmtSigned = (v?: number) =>
      typeof v === 'number' && Number.isFinite(v) ? `${v >= 0 ? '+' : ''}${v.toFixed(2)}` : '—'

    const legends: TooltipLegend[] = pt
      ? [
          { title: 'Trạng thái: ', value: bbStatusLabelVi(pt.bbStatus) },
          { title: 'TMC / TMA20: ', value: `${fmt(pt.tmc)} / ${fmt(pt.tma20)}` },
          { title: 'EM03 / MPICP: ', value: `${fmtSigned(pt.em03)} / ${pt.mpicpV4.toFixed(0)}` },
          { title: 'Ưu tiên Slot: ', value: `${Math.round(pt.priorityScore)}/100` },
          ...(!isBlind
            ? [
                {
                  title: 'RS20 vs VNI: ',
                  value: `${pt.rs20VsVnindexPct >= 0 ? '+' : ''}${pt.rs20VsVnindexPct.toFixed(1)}%`,
                },
              ]
            : []),
        ]
      : []

    return {
      name:
        pt?.bbProvenance === 'qmv_real'
          ? 'Sumi v4 Flow · 🟢 QMV Blackbox Thật'
          : isBlind
            ? 'Sumi v4 Flow · 🔒 Luyện Mù 100.0'
            : 'Sumi v4 Flow · ⚡ Native BB v4.1 (T+2)',
      calcParamsText: '',
      legends,
      features:
        (indicator.styles as { tooltip?: { features?: never[] } } | null)?.tooltip?.features ?? [],
    }
  },
  draw: ({ ctx, chart, indicator, xAxis, yAxis, bounding }) => {
    const res = indicator.result
    if (res.length === 0) return false
    const range = chart.getVisibleRange()
    const from = Math.max(0, range.from)
    const to = Math.min(res.length - 1, range.to)
    if (from > to) return false

    const ext = (indicator.extendData as SumiV4ExtendData | undefined) ?? {}
    const lastPt = res[res.length - 1]
    const isBlind = Boolean(ext.isBlindDrill) || lastPt?.bbProvenance === 'blind_normalized'
    const cached = !isBlind && ext.ticker ? getQmvRealSeriesCache(ext.ticker) : undefined

    ctx.save()

    // 1. 4-Regime Money-Box Cloud between `TMC` and `TMA20`
    for (let i = Math.max(1, from); i <= to; i++) {
      const p0 = res[i - 1]
      const p1 = res[i]
      if (
        p0?.tmc === undefined ||
        p0?.tma20 === undefined ||
        p1?.tmc === undefined ||
        p1?.tma20 === undefined
      ) {
        continue
      }
      const x0 = xAxis.convertToPixel(i - 1)
      const x1 = xAxis.convertToPixel(i)
      ctx.fillStyle =
        p1.bbStatus === 'TienKhoe'
          ? 'rgba(16, 185, 129, 0.22)'
          : p1.bbStatus === 'TienDuyTri'
            ? 'rgba(59, 130, 246, 0.18)'
            : p1.bbStatus === 'TienBaoHoa'
              ? 'rgba(245, 158, 11, 0.18)'
              : 'rgba(239, 68, 68, 0.20)'
      ctx.beginPath()
      ctx.moveTo(x0, yAxis.convertToPixel(p0.tmc))
      ctx.lineTo(x1, yAxis.convertToPixel(p1.tmc))
      ctx.lineTo(x1, yAxis.convertToPixel(p1.tma20))
      ctx.lineTo(x0, yAxis.convertToPixel(p0.tma20))
      ctx.closePath()
      ctx.fill()
    }

    // 2. Integrated bottom `EM03 × VPA` pulse strip (bottom 14px band)
    const stripBaseY = bounding.height - 3
    const barHalfW = Math.max(1.5, Math.min(4.5, (bounding.width / Math.max(20, to - from + 1)) * 0.32))
    for (let i = from; i <= to; i++) {
      const pt = res[i]
      if (!pt) continue
      const x = xAxis.convertToPixel(i)
      if (pt.demandConfirmPulse) {
        ctx.fillStyle = 'rgba(16, 185, 129, 0.85)'
        ctx.fillRect(x - barHalfW, stripBaseY - 10, barHalfW * 2, 9)
      } else if (pt.supplyDryupBull) {
        ctx.fillStyle = '#38BDF8'
        ctx.beginPath()
        ctx.arc(x, stripBaseY - 4, 2.3, 0, Math.PI * 2)
        ctx.fill()
      }
      if (pt.climaxWarn) {
        ctx.fillStyle = '#EF4444'
        ctx.fillRect(x - barHalfW, 0, barHalfW * 2, 2.5)
      }
    }

    // 3. Adaptive Top-Right `HUD Pill`
    if (lastPt) {
      const hudLabel = formatSumiV4FlowHudLabel(lastPt, cached?.marketSlotGearbox, {
        isBlind,
        isMultiPane: ext.isMultiPane,
        paneWidth: bounding.width,
      })
      ctx.font = '600 10px Inter, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif'
      const tw = ctx.measureText(hudLabel).width
      const bw = Math.min(bounding.width - 10, tw + 14)
      const bx = Math.max(5, bounding.width - bw - 6)
      const by = 4

      const isFomo = lastPt.retailFomoVeto
      const isReal = !isBlind && lastPt.bbProvenance === 'qmv_real'
      ctx.fillStyle = isFomo
        ? 'rgba(239, 68, 68, 0.20)'
        : isReal
          ? 'rgba(16, 185, 129, 0.18)'
          : 'rgba(41, 98, 255, 0.16)'
      ctx.strokeStyle = isFomo ? '#EF4444' : isReal ? '#10B981' : '#3B82F6'
      ctx.lineWidth = 1
      ctx.beginPath()
      ctx.roundRect(bx, by, bw, 17, 4)
      ctx.fill()
      ctx.stroke()

      ctx.fillStyle = isFomo ? '#FCA5A5' : isReal ? '#34D399' : '#93C5FD'
      if (isLightTheme()) {
        ctx.fillStyle = isFomo ? '#B91C1C' : isReal ? '#047857' : '#1D4ED8'
      }
      ctx.textAlign = 'left'
      ctx.textBaseline = 'middle'
      ctx.fillText(hudLabel, bx + 7, by + 8.5, bw - 12)
    }

    ctx.restore()
    return false
  },
}

export const SUMI_V4_SIGNATURE_INDICATORS = [
  sumiV4PaStructureIndicator,
  sumiV4FlowPulseIndicator,
] as const
