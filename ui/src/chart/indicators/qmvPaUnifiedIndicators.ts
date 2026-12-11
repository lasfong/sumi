/**
 * Milestone M2 — 07 Stock-Level Causal Indicators (`5 QMV + 2 Price Action`) for KLineChart v10.1.1:
 *  1. `QMV_MERGED_VPA`        (Volume + SMA5 + Ghost 2–3 Bar Merged Signals + Spring/UT/Kill/Noel)
 *  2. `QMV_ZONE_3TOUCH`       (Panic-Wick Clipped S/R Zones + Touch #1/#2/#3 + 2/3 Stop + Causal R:R)
 *  3. `QMV_SMART_MONEY_CYCLE` (Causal 0..8 Smart Money Cycle Nodes — Hộp 2 vs Hộp 7)
 *  4. `QMV_REGIME_RIBBON_DIV` (Trending/Sideways Mode + RSI14 + CCI14 + Causal 4-Way & 3-Bottom Div)
 *  5. `QMV_BLACKBOX_PROXY`    (Asymmetric TMC/TMA20/TMA50 + Damped Z50_Safe + 0–5★ Rating)
 *  6. `PA_MEDIO_KEYLEVEL`     (Medio Important Keylevel + 2-Bar False Break + Filled GAP + Diamond Fibo + CHoCH)
 *  7. `PA_NUKIDA_123BO`       (Nukida 1-1'-2-3-TouchLine-BO Long/Short + 1.5R Limit Guard + VPA SMA5)
 */
import type { IndicatorTemplate, KLineData, TooltipLegend } from 'klinecharts'

export interface AsymmetricProxyPt {
  tmc?: number
  tma20?: number
  tma50?: number
  dspiScaled?: number
  z50Safe?: number
  stars?: number
  isReal?: number
  recalDspiV3?: number
  recalBb20V3?: number
  recalHybridPullbackV3?: boolean
}

export interface RecalibratedBbV3TsPoint {
  continuousTurnover: number
  clvStar: number
  liquidityWeight: number
  asymmetricFlow: number
  weightedTurnover: number
  recalDspiV3: number
  recalBb20V3: number
  recalHybridPullbackV3: boolean
}

/**
 * Exact 1:1 TypeScript port of Rust `sumi_core::indicators::proxy_bb::compute_recalibrated_bb_v3`
 * (`02_DORAEMON_AND_SUBSTITUTE_DATA_AUDIT.md` §6.2).
 */
export function computeRecalibratedBbV3Ts(dataList: KLineData[]): RecalibratedBbV3TsPoint[] {
  const n = dataList.length
  if (n === 0) return []
  const EPS = 1e-12
  const GAMMA_SELL = 1.15
  const alpha10 = 2 / 11
  const alpha20 = 2 / 21
  const alpha50 = 2 / 51

  const vArr = new Float64Array(n)
  const fArr = new Float64Array(n)
  const vwArr = new Float64Array(n)
  let emaF = 0
  let emaVw = 0
  let ema20 = 0
  let ema50 = 0
  let fSum20 = 0
  let vwSum20 = 0
  let volSum20 = 0
  const out: RecalibratedBbV3TsPoint[] = new Array(n)

  for (let t = 0; t < n; t++) {
    const c = dataList[t]
    const vol = Number.isFinite(c.volume) && (c.volume ?? 0) >= 0 ? c.volume! : 0
    const close = Number.isFinite(c.close) && c.close > 0 ? c.close : 0
    const open = Number.isFinite(c.open) && c.open > 0 ? c.open : close
    const high = Number.isFinite(c.high) ? Math.max(c.high, open, close) : close
    const low = Number.isFinite(c.low) ? Math.min(c.low, open, close) : close

    const cVol = close * vol
    const rawTo = Number.isFinite(c.turnover) && (c.turnover ?? 0) > 0 ? c.turnover! : undefined
    const vt =
      rawTo !== undefined && Math.abs(rawTo - cVol) > 1e-3 * cVol
        ? rawTo
        : Math.max(0, (high + low + 2 * close) * 0.25) * vol
    vArr[t] = vt

    const prevC =
      t > 0 && Number.isFinite(dataList[t - 1].close) && dataList[t - 1].close > 0
        ? dataList[t - 1].close
        : open
    const trHi = Math.max(high, prevC)
    const trLo = Math.min(low, prevC)
    const tr = Math.max(0, trHi - trLo)
    const clvStar =
      tr <= EPS
        ? 0
        : Math.max(
            -1,
            Math.min(
              1,
              0.65 * ((2 * close - trHi - trLo) / (tr + EPS)) + 0.35 * ((close - open) / (tr + EPS)),
            ),
          )

    const start20 = Math.max(0, t - 19)
    const winLen = t + 1 - start20
    const medSlice = Array.from(vArr.subarray(start20, t + 1)).sort((a, b) => a - b)
    const med20V =
      winLen % 2 === 1
        ? medSlice[(winLen - 1) >> 1]
        : 0.5 * (medSlice[(winLen >> 1) - 1] + medSlice[winLen >> 1])

    const omega =
      vt <= EPS && med20V <= EPS
        ? 0.35
        : Math.max(0.35, Math.min(1.8, Math.sqrt(Math.max(0, vt / (med20V + EPS)))))
    const asym = clvStar >= 0 ? 1.0 : GAMMA_SELL
    const ft = vt * omega * clvStar * asym
    const vwt = vt * omega
    fArr[t] = ft
    vwArr[t] = vwt

    if (t === 0) {
      emaF = ft
      emaVw = vwt
      ema20 = close
      ema50 = close
    } else {
      emaF = alpha10 * ft + (1 - alpha10) * emaF
      emaVw = alpha10 * vwt + (1 - alpha10) * emaVw
      ema20 = alpha20 * close + (1 - alpha20) * ema20
      ema50 = alpha50 * close + (1 - alpha50) * ema50
    }

    fSum20 += ft
    vwSum20 += vwt
    volSum20 += vol
    if (t >= 20) {
      fSum20 -= fArr[t - 20]
      vwSum20 = Math.max(0, vwSum20 - vwArr[t - 20])
      const oldVol =
        Number.isFinite(dataList[t - 20].volume) && (dataList[t - 20].volume ?? 0) > 0
          ? dataList[t - 20].volume!
          : 0
      volSum20 = Math.max(0, volSum20 - oldVol)
    }

    const dspiV3 = emaVw <= EPS ? 0 : Math.max(-1, Math.min(1, emaF / (emaVw + EPS)))
    const bb20V3 =
      vwSum20 <= EPS ? 50 : Math.max(0, Math.min(100, 50 * (1 + fSum20 / (vwSum20 + EPS))))

    const volMa20 = volSum20 / winLen
    const rvol20 = volMa20 > EPS ? vol / volMa20 : 0
    const hlSpan = Math.max(0, high - low)
    const clv01 = hlSpan > EPS ? Math.max(0, Math.min(1, (close - low) / (hlSpan + EPS))) : 0.5
    const ret1d = prevC > EPS ? (close - prevC) / prevC : 0
    const quietPullback = rvol20 <= 0.85 && close >= 0.995 * open
    const controlledPocketPivot = rvol20 >= 1.15 && clv01 >= 0.65 && ret1d <= 0.035
    const hybridPullbackV3 =
      t >= 20 &&
      ema20 > ema50 &&
      dspiV3 >= 0.12 &&
      bb20V3 >= 53.0 &&
      close >= 0.99 * ema50 &&
      close <= 1.045 * ema20 &&
      (quietPullback || controlledPocketPivot)

    out[t] = {
      continuousTurnover: vt,
      clvStar,
      liquidityWeight: omega,
      asymmetricFlow: ft,
      weightedTurnover: vwt,
      recalDspiV3: dspiV3,
      recalBb20V3: bb20V3,
      recalHybridPullbackV3: hybridPullbackV3,
    }
  }

  return out
}

/**
 * Shared causal asymmetric `QMV_BLACKBOX_PROXY` calculator upgraded to `Recalibrated BB v3`
 * (`recalDspiV3`, `recalBb20V3`, `recalHybridPullbackV3` + dead-amplitude damping).
 * Used by both `QMV_BLACKBOX_PROXY` and the transparent fallback of `QMV_STOCK_BB`.
 */
export function computeQmvBlackboxProxyV2(dataList: KLineData[], _alpha = 1.15): AsymmetricProxyPt[] {
  const n = dataList.length
  if (n === 0) return []
  const recal = computeRecalibratedBbV3Ts(dataList)
  const tmc = new Float64Array(n)
  const tma20 = new Float64Array(n)
  const tma50 = new Float64Array(n)

  for (let t = 0; t < n; t++) {
    const r3 = recal[t]
    const normStep = r3.weightedTurnover > 1e-12 ? (r3.asymmetricFlow / r3.weightedTurnover) * r3.liquidityWeight * 10 : 0
    tmc[t] = t > 0 ? tmc[t - 1] + normStep : 0

    let s20 = 0
    const st20 = Math.max(0, t - 19)
    for (let k = st20; k <= t; k++) s20 += tmc[k]
    tma20[t] = s20 / (t - st20 + 1)

    let s50 = 0
    const st50 = Math.max(0, t - 49)
    for (let k = st50; k <= t; k++) s50 += tmc[k]
    tma50[t] = s50 / (t - st50 + 1)
  }

  const out: AsymmetricProxyPt[] = new Array(n)
  for (let t = 0; t < n; t++) {
    const r3 = recal[t]
    const wStart = Math.max(0, t - 49)
    let pLo = Infinity
    let pHi = -Infinity
    for (let k = wStart; k <= t; k++) {
      if (dataList[k].low < pLo) pLo = dataList[k].low
      if (dataList[k].high > pHi) pHi = dataList[k].high
    }
    const pMid = Math.max(1e-9, 0.5 * (pHi + pLo))
    const actWeight = Math.min(1, (pHi - pLo) / pMid / 0.035)
    const zSafe = 50 + actWeight * (r3.recalBb20V3 - 50)
    const dspi = actWeight * r3.recalDspiV3

    let stars = 0
    if (tmc[t] >= tma20[t]) stars++
    if (tmc[t] > tma20[t] && tma20[t] > tma50[t]) stars++
    if (dspi >= 0.08) stars++
    if (zSafe >= 52 && zSafe <= 82) stars += 2

    out[t] = {
      tmc: tmc[t],
      tma20: tma20[t],
      tma50: tma50[t],
      dspiScaled: tma50[t] + dspi * 12,
      z50Safe: zSafe,
      stars: Math.min(5, stars),
      isReal: 0,
      recalDspiV3: r3.recalDspiV3,
      recalBb20V3: r3.recalBb20V3,
      recalHybridPullbackV3: r3.recalHybridPullbackV3,
    }
  }
  return out
}

function calcAtr14(dataList: KLineData[]): Float64Array {
  const n = dataList.length
  const atr = new Float64Array(n)
  if (n === 0) return atr
  let sum = 0
  for (let i = 0; i < n; i++) {
    const b = dataList[i]
    const prevC = i > 0 ? dataList[i - 1].close : b.open
    const tr = Math.max(b.high - b.low, Math.abs(b.high - prevC), Math.abs(b.low - prevC))
    if (i < 14) {
      sum += tr
      atr[i] = sum / (i + 1)
    } else {
      atr[i] = (atr[i - 1] * 13 + tr) / 14
    }
  }
  return atr
}

/**
 * Exact Wilder ATR(period) mirroring Rust `sumi_core::indicators::compute_atr` 1:1
 * (bar 0 seeds `prevClose`; returns `null` for `i < period`; Wilder recursion from `i >= period`).
 */
export function computeAtrExactTs(dataList: KLineData[], period = 14): Array<number | null> {
  const n = dataList.length
  const out: Array<number | null> = new Array(n).fill(null)
  if (period <= 0 || period >= n) return out

  const wBeta = (period - 1) / period
  const wAlpha = 1 - wBeta
  let prevClose: number | null = Number.isFinite(dataList[0].close) ? dataList[0].close : null
  let trCount = 0
  let trSum = 0
  let prevAtr: number | null = null

  for (let i = 1; i < n; i++) {
    const c = dataList[i]
    const currOk = Number.isFinite(c.close)
    const trOk =
      prevClose !== null &&
      Number.isFinite(c.high) &&
      Number.isFinite(c.low) &&
      c.high >= c.low
    const tr = trOk
      ? Math.max(c.high - c.low, Math.abs(c.high - prevClose!), Math.abs(c.low - prevClose!))
      : null
    prevClose = currOk ? c.close : null

    if (tr === null || !Number.isFinite(tr)) {
      trCount = 0
      trSum = 0
      prevAtr = null
      continue
    }
    if (period === 1) {
      out[i] = tr
      prevAtr = tr
      continue
    }
    if (prevAtr !== null) {
      const next: number = prevAtr + wAlpha * (tr - prevAtr)
      if (Number.isFinite(next)) {
        out[i] = next
        prevAtr = next
      } else {
        trCount = 0
        trSum = 0
        prevAtr = null
      }
    } else {
      trSum += tr
      trCount += 1
      if (trCount === period) {
        const seed = trSum / period
        if (Number.isFinite(seed)) {
          out[i] = seed
          prevAtr = seed
        } else {
          trCount = 0
          trSum = 0
        }
      }
    }
  }
  return out
}

export type QmvVnCandleClassTs =
  | 'solid_bull_ceiling'
  | 'solid_bear_floor'
  | 'marubozu_bull'
  | 'marubozu_bear'
  | 'one_third_top_bull'
  | 'one_third_bottom_bear'
  | 'standard_bull'
  | 'standard_bear'
  | 'mid_neutral_ignore'
  | 'flat_illiquid'

export interface QmvVnCandleEvalTs {
  class: QmvVnCandleClassTs
  qmvScore: number
  atoPaintTrap: boolean
  bodyTopPos: number
  bodyBottomPos: number
}

/** Exact 1:1 port of Rust `sumi_core::indicators::classify_qmv_vn_candle`. */
export function classifyQmvVnCandleTs(
  bar: KLineData,
  prevClose: number | null,
  venueLimitPct: number,
  volSma5: number | null,
): QmvVnCandleEvalTs {
  const valid =
    Number.isFinite(bar.open) &&
    Number.isFinite(bar.high) &&
    Number.isFinite(bar.low) &&
    Number.isFinite(bar.close) &&
    bar.high >= bar.low
  if (!valid) {
    return { class: 'flat_illiquid', qmvScore: 0, atoPaintTrap: false, bodyTopPos: 0.5, bodyBottomPos: 0.5 }
  }

  const band = Number.isFinite(venueLimitPct) ? Math.max(0.01, Math.min(0.2, venueLimitPct)) : 0.07
  const limitTol = 0.003
  const vol = Math.max(0, Number.isFinite(bar.volume) ? (bar.volume ?? 0) : 0)

  let atoPaintTrap = false
  if (prevClose !== null && Number.isFinite(prevClose) && prevClose > 0) {
    const openDev = Math.abs(bar.open - prevClose) / prevClose
    const closeDev = Math.abs(bar.close - prevClose) / prevClose
    const lowVol =
      volSma5 !== null && Number.isFinite(volSma5) && volSma5 > 0 ? vol <= 0.65 * volSma5 : true
    if (openDev >= 0.65 * band && closeDev <= 0.25 * band && lowVol) {
      atoPaintTrap = true
    }
  }

  const range = Math.max(0, bar.high - bar.low)
  const scaleEps = 1e-12 * Math.max(1e-30, Math.abs(bar.high) + Math.abs(bar.low))
  const isFlatRange = range <= scaleEps

  if (isFlatRange) {
    if (prevClose !== null && Number.isFinite(prevClose) && prevClose > 0 && band >= 0.04) {
      if (bar.close >= prevClose * (1 + band - limitTol)) {
        return { class: 'solid_bull_ceiling', qmvScore: 100, atoPaintTrap: false, bodyTopPos: 1, bodyBottomPos: 1 }
      }
      if (bar.close <= prevClose * (1 - band + limitTol)) {
        return { class: 'solid_bear_floor', qmvScore: -100, atoPaintTrap: false, bodyTopPos: 0, bodyBottomPos: 0 }
      }
    }
    return { class: 'flat_illiquid', qmvScore: 0, atoPaintTrap, bodyTopPos: 0.5, bodyBottomPos: 0.5 }
  }

  const body = Math.abs(bar.close - bar.open)
  const bodyHi = Math.max(bar.open, bar.close)
  const bodyLo = Math.min(bar.open, bar.close)
  const upperWickRatio = Math.max(0, Math.min(1, (bar.high - bodyHi) / range))
  const lowerWickRatio = Math.max(0, Math.min(1, (bodyLo - bar.low) / range))
  const bodyRatio = Math.max(0, Math.min(1, body / range))
  const closeLocation = Math.max(0, Math.min(1, (bar.close - bar.low) / range))
  const bodyTopPos = Math.max(0, Math.min(1, (bodyHi - bar.low) / range))
  const bodyBottomPos = Math.max(0, Math.min(1, (bodyLo - bar.low) / range))
  const isBull = bar.close > bar.open
  const isBear = bar.close < bar.open
  const third = 1 / 3
  const twoThirds = 2 / 3
  const eps = 1e-9

  if (prevClose !== null && Number.isFinite(prevClose) && prevClose > 0 && band >= 0.04) {
    if (bar.close >= prevClose * (1 + band - limitTol) && closeLocation >= 0.92) {
      return { class: 'solid_bull_ceiling', qmvScore: 100, atoPaintTrap, bodyTopPos, bodyBottomPos }
    }
    if (bar.close <= prevClose * (1 - band + limitTol) && closeLocation <= 0.08) {
      return { class: 'solid_bear_floor', qmvScore: -100, atoPaintTrap, bodyTopPos, bodyBottomPos }
    }
  }

  if (bodyRatio >= 0.75) {
    if (isBull) {
      return {
        class: 'marubozu_bull',
        qmvScore: Math.max(0, Math.min(100, 75 + 25 * bodyRatio)),
        atoPaintTrap,
        bodyTopPos,
        bodyBottomPos,
      }
    }
    if (isBear) {
      return {
        class: 'marubozu_bear',
        qmvScore: -Math.max(0, Math.min(100, 75 + 25 * bodyRatio)),
        atoPaintTrap,
        bodyTopPos,
        bodyBottomPos,
      }
    }
  }

  if (bodyBottomPos + eps >= twoThirds) {
    const score = atoPaintTrap ? 15 : Math.max(50, Math.min(95, 65 + 35 * lowerWickRatio))
    return { class: 'one_third_top_bull', qmvScore: score, atoPaintTrap, bodyTopPos, bodyBottomPos }
  }
  if (bodyTopPos <= third + eps) {
    const score = atoPaintTrap ? -15 : -Math.max(50, Math.min(95, 65 + 35 * upperWickRatio))
    return { class: 'one_third_bottom_bear', qmvScore: score, atoPaintTrap, bodyTopPos, bodyBottomPos }
  }

  if (bodyRatio > 0.5) {
    if (isBull) {
      const s = Math.max(35, Math.min(85, 50 + 40 * (closeLocation - 0.5)))
      return { class: 'standard_bull', qmvScore: atoPaintTrap ? s * 0.4 : s, atoPaintTrap, bodyTopPos, bodyBottomPos }
    }
    if (isBear) {
      const s = -Math.max(35, Math.min(85, 50 + 40 * (0.5 - closeLocation)))
      return { class: 'standard_bear', qmvScore: atoPaintTrap ? s * 0.4 : s, atoPaintTrap, bodyTopPos, bodyBottomPos }
    }
  }

  return { class: 'mid_neutral_ignore', qmvScore: 0, atoPaintTrap, bodyTopPos, bodyBottomPos }
}

export type QmvVpaRegimeStateTs =
  | 'christmas_tree_climax'
  | 'tiet_cung2_a2'
  | 'stalling_high_vol'
  | 'shakeout_stage_d'
  | 'dist_on_way_down'
  | 'can_cung_exhaust'
  | 'healthy_absorption'
  | 'neutral'

export interface GhostMergedCandleTs {
  spanBars: number
  open: number
  high: number
  low: number
  close: number
  avgVolume: number
  mergedClass: QmvVnCandleClassTs
}

export interface QmvVpaBarPointTs {
  barIndex: number
  volSma5: number | null
  rvolSma5: number | null
  atSpecialZone: boolean
  ghostMerged: GhostMergedCandleTs | null
  vpaState: QmvVpaRegimeStateTs
  spring: boolean
  upthrust: boolean
  upthrustNegated3Bar: boolean
  killRed: boolean
  killGreen: boolean
}

/** Exact 1:1 TypeScript parity port of Rust `sumi_core::indicators::compute_qmv_merged_vpa`. */
export function computeQmvMergedVpaTs(dataList: KLineData[], venueLimitPct = 0.07): QmvVpaBarPointTs[] {
  const n = dataList.length
  if (n === 0) return []
  const atr14 = computeAtrExactTs(dataList, 14)
  const out: QmvVpaBarPointTs[] = new Array(n)

  let volSum5 = 0
  let lastUpthrustBar: { idx: number; high: number } | null = null
  let lastSigRed: { idx: number; open: number } | null = null
  let lastSigGreen: { idx: number; open: number } | null = null

  for (let t = 0; t < n; t++) {
    const c = dataList[t]
    const v = Number.isFinite(c.volume) && (c.volume ?? 0) >= 0 ? (c.volume ?? 0) : 0
    volSum5 += v
    if (t >= 5) {
      const oldV = dataList[t - 5].volume
      if (Number.isFinite(oldV) && (oldV ?? 0) >= 0) {
        volSum5 = Math.max(0, volSum5 - (oldV ?? 0))
      }
    }
    const volSma5 = t >= 4 ? Math.max(1e-9, volSum5 / 5) : null
    const rvolSma5 = volSma5 !== null ? v / volSma5 : null
    const atr = atr14[t] ?? Math.max(c.high - c.low, Math.abs(c.close) * 0.015)

    let priorHi20 = -Infinity
    let priorLo20 = Infinity
    if (t >= 3) {
      const s = Math.max(0, t - 20)
      for (let k = s; k < t; k++) {
        if (dataList[k].high > priorHi20) priorHi20 = dataList[k].high
        if (dataList[k].low < priorLo20) priorLo20 = dataList[k].low
      }
    }

    const nearRes = Number.isFinite(priorHi20) && Math.abs(c.high - priorHi20) <= 1.25 * atr
    const nearSup = Number.isFinite(priorLo20) && Math.abs(c.low - priorLo20) <= 1.25 * atr
    const atSpecialZone = nearRes || nearSup

    let ghostMerged: GhostMergedCandleTs | null = null
    if (atSpecialZone && t >= 1) {
      for (const span of [2, 3]) {
        if (t + 1 < span) continue
        const start = t + 1 - span
        const mOpen = dataList[start].open
        const mClose = dataList[t].close
        let mHigh = -Infinity
        let mLow = Infinity
        let mVolSum = 0
        for (let k = start; k <= t; k++) {
          if (dataList[k].high > mHigh) mHigh = dataList[k].high
          if (dataList[k].low < mLow) mLow = dataList[k].low
          mVolSum += Math.max(0, dataList[k].volume ?? 0)
        }
        const mVol = mVolSum / span
        const synth: KLineData = {
          timestamp: c.timestamp,
          open: mOpen,
          high: mHigh,
          low: mLow,
          close: mClose,
          volume: mVol,
        }
        const refP = t >= span ? dataList[t - span].close : null
        const ev = classifyQmvVnCandleTs(synth, refP, venueLimitPct, volSma5)
        if (
          ev.class === 'one_third_top_bull' ||
          ev.class === 'one_third_bottom_bear' ||
          ev.class === 'marubozu_bull' ||
          ev.class === 'marubozu_bear'
        ) {
          ghostMerged = {
            spanBars: span,
            open: mOpen,
            high: mHigh,
            low: mLow,
            close: mClose,
            avgVolume: mVol,
            mergedClass: ev.class,
          }
          break
        }
      }
    }

    const singleEval = classifyQmvVnCandleTs(c, t >= 1 ? dataList[t - 1].close : null, venueLimitPct, volSma5)
    const effClass = ghostMerged ? ghostMerged.mergedClass : singleEval.class

    const spring =
      Number.isFinite(priorLo20) &&
      (c.low <= priorLo20 * 1.005 || (ghostMerged !== null && ghostMerged.low <= priorLo20 * 1.005)) &&
      c.close >= priorLo20 &&
      (effClass === 'one_third_top_bull' || effClass === 'marubozu_bull' || effClass === 'solid_bull_ceiling')

    const upthrust =
      Number.isFinite(priorHi20) &&
      (c.high >= priorHi20 * 0.995 || (ghostMerged !== null && ghostMerged.high >= priorHi20 * 0.995)) &&
      c.close <= priorHi20 * 1.005 &&
      (effClass === 'one_third_bottom_bear' || effClass === 'marubozu_bear' || effClass === 'solid_bear_floor')

    let upthrustNegated3Bar = false
    if (lastUpthrustBar !== null) {
      if (t > lastUpthrustBar.idx && t - lastUpthrustBar.idx <= 3 && c.close > lastUpthrustBar.high) {
        upthrustNegated3Bar = true
        lastUpthrustBar = null
      } else if (t - lastUpthrustBar.idx > 3) {
        lastUpthrustBar = null
      }
    }
    if (upthrust) {
      lastUpthrustBar = { idx: t, high: c.high }
    }

    const rv = rvolSma5 ?? 1.0
    const killRed =
      lastSigRed !== null && t > lastSigRed.idx && t - lastSigRed.idx <= 5 && c.close > lastSigRed.open && rv >= 1.0
    if (killRed) lastSigRed = null
    const killGreen =
      lastSigGreen !== null &&
      t > lastSigGreen.idx &&
      t - lastSigGreen.idx <= 5 &&
      c.close < lastSigGreen.open &&
      rv >= 1.0
    if (killGreen) lastSigGreen = null

    if (c.close < c.open && c.open - c.close >= 0.6 * atr && rv >= 1.15) {
      lastSigRed = { idx: t, open: c.open }
    }
    if (c.close > c.open && c.close - c.open >= 0.6 * atr && rv >= 1.15) {
      lastSigGreen = { idx: t, open: c.open }
    }

    const runup20 = t >= 20 && dataList[t - 20].close > 0 ? (c.close - dataList[t - 20].close) / dataList[t - 20].close : 0
    const priorTietCung =
      t >= 2 &&
      volSma5 !== null &&
      ((dataList[t - 1].volume ?? 0) <= 0.78 * volSma5 || (dataList[t - 2].volume ?? 0) <= 0.78 * volSma5)
    const drawdownFromHi20 = Number.isFinite(priorHi20) && priorHi20 > 0 ? (priorHi20 - c.low) / priorHi20 : 0
    const body = Math.abs(c.close - c.open)
    const range = Math.max(1e-9, c.high - c.low)

    const prevClose = t > 0 ? dataList[t - 1].close : c.close
    const ret1d = t >= 1 && prevClose > 0 ? (c.close - prevClose) / prevClose : 0
    const tsSec = c.timestamp > 100_000_000_000 ? Math.floor(c.timestamp / 1000) : c.timestamp
    const effLimitPct =
      venueLimitPct > 0 && tsSec >= 1_206_576_000 && tsSec < 1_358_208_000
        ? venueLimitPct <= 0.075
          ? 0.05
          : venueLimitPct <= 0.11
            ? 0.07
            : 0.1
        : venueLimitPct
    const floorThresh = effLimitPct > 0 ? -Math.max(0.043, effLimitPct - 0.005) : -0.064
    const pinnedAtFloorLow =
      c.close <= c.low + Math.abs(c.close) * 0.0015 &&
      (Math.abs(c.high - c.low) <= Math.abs(c.close) * 0.0025 || rv <= 0.3)
    const isWhiteBidFloorLock = t >= 1 && prevClose > 0 && ret1d <= floorThresh && pinnedAtFloorLow

    let vpaState: QmvVpaRegimeStateTs = 'neutral'
    if (isWhiteBidFloorLock) {
      vpaState = 'dist_on_way_down'
    } else if (runup20 >= 0.35 && priorTietCung && rv >= 1.75 && (c.close <= c.open || c.high - c.close >= 0.45 * range)) {
      vpaState = 'christmas_tree_climax'
    } else if (rv >= 1.5 && (body <= 0.32 * atr || c.high - c.close >= 0.55 * range)) {
      vpaState = 'stalling_high_vol'
    } else if (t >= 10 && c.close < dataList[t - 10].close && c.close < c.open && body >= 0.7 * atr && rv >= 1.25) {
      vpaState = 'dist_on_way_down'
    } else if (
      drawdownFromHi20 >= 0.045 &&
      drawdownFromHi20 <= 0.115 &&
      runup20 > -0.02 &&
      ret1d > -0.045 &&
      (rv <= 0.75 || spring)
    ) {
      vpaState = 'shakeout_stage_d'
    } else if (rv <= 0.72 && range <= 0.85 * atr && runup20 >= -0.04 && ret1d >= -0.028) {
      vpaState = 'tiet_cung2_a2'
    } else if (
      rv <= 0.58 &&
      ret1d >= -0.04 &&
      t >= 1 &&
      volSma5 !== null &&
      (dataList[t - 1].volume ?? 0) <= 0.65 * volSma5
    ) {
      vpaState = 'can_cung_exhaust'
    } else if (rv >= 1.25 && c.close > c.open && c.close - c.low >= 0.66 * range) {
      vpaState = 'healthy_absorption'
    }

    out[t] = {
      barIndex: t,
      volSma5,
      rvolSma5,
      atSpecialZone,
      ghostMerged,
      vpaState,
      spring,
      upthrust,
      upthrustNegated3Bar,
      killRed,
      killGreen,
    }
  }
  return out
}

function isLightChartTheme(): boolean {
  return typeof document !== 'undefined' && document.documentElement.dataset.theme === 'light'
}

function canvasWarnColor(): string {
  return isLightChartTheme() ? '#92400E' : '#FBC02D'
}

function canvasAmberColor(): string {
  return isLightChartTheme() ? '#B45309' : '#FF9800'
}

function canvasCyanColor(): string {
  return isLightChartTheme() ? '#0E7490' : '#00BCD4'
}

// ─── 1. QMV_MERGED_VPA (Volume + SMA5 + Rust-Parity VPA Labels) ───────────────
interface QmvVpaPt {
  vol?: number
  sma5?: number
  badge?: string
  isBull?: boolean
  candleUp?: boolean
}

export const qmvMergedVpaIndicator: IndicatorTemplate<QmvVpaPt, number> = {
  name: 'QMV_MERGED_VPA',
  shortName: 'QMV VPA',
  series: 'volume',
  precision: 0,
  calcParams: [5],
  figures: [
    {
      key: 'vol',
      title: 'KL: ',
      type: 'bar',
      baseValue: 0,
      styles: ({ data }) => {
        const up = data.current?.candleUp ?? true
        return { color: up ? 'rgba(8, 153, 129, 0.72)' : 'rgba(242, 54, 69, 0.72)' }
      },
    },
    { key: 'sma5', title: 'SMA5: ', type: 'line', styles: () => ({ color: canvasWarnColor(), size: 1.5 }) },
  ],
  calc: (dataList) => {
    const vpa = computeQmvMergedVpaTs(dataList, 0.07)
    return dataList.map((b, t) => {
      const pt = vpa[t]
      let badge: string | undefined
      let isBull: boolean | undefined
      if (pt.vpaState === 'christmas_tree_climax') {
        badge = '🎄NOEL'
        isBull = false
      } else if (pt.upthrustNegated3Bar) {
        badge = 'UT✗'
        isBull = true
      } else if (pt.spring) {
        badge = pt.ghostMerged ? `SPR·G${pt.ghostMerged.spanBars}` : 'SPR'
        isBull = true
      } else if (pt.upthrust) {
        badge = pt.ghostMerged ? `UT·G${pt.ghostMerged.spanBars}` : 'UT'
        isBull = false
      } else if (pt.killRed) {
        badge = 'KILL🔴'
        isBull = true
      } else if (pt.killGreen) {
        badge = 'KILL🟢'
        isBull = false
      } else if (pt.vpaState === 'tiet_cung2_a2') {
        badge = '2A-2'
        isBull = true
      }
      return {
        vol: Math.max(0, b.volume ?? 0),
        sma5: pt.volSma5 ?? undefined,
        badge,
        isBull,
        candleUp: b.close >= b.open,
      }
    })
  },
  draw: ({ ctx, chart, indicator, xAxis, yAxis, bounding }) => {
    const res = indicator.result
    const range = chart.getVisibleRange()
    const from = Math.max(0, range.from)
    const to = Math.min(res.length - 1, range.to)
    ctx.save()
    ctx.font = '700 9.5px Inter, sans-serif'
    ctx.textAlign = 'center'
    for (let i = from; i <= to; i++) {
      const pt = res[i]
      if (!pt?.badge) continue
      const x = xAxis.convertToPixel(i)
      const yBar = yAxis.convertToPixel(pt.vol ?? 0)
      const ySafe = Math.max(28, Math.min(bounding.height - 6, yBar - 5))
      ctx.fillStyle = pt.isBull ? '#089981' : '#F23645'
      ctx.fillText(pt.badge, x, ySafe)
    }
    ctx.restore()
    return false
  },
}

// ─── 1B. QMV_GHOST_MERGED_CANDLE (2–3 Bar Ghost Merged Candle on Price Pane) ─
interface GhostOverlayPt {
  spanBars?: number
  open?: number
  high?: number
  low?: number
  close?: number
  isBull?: boolean
  label?: string
}

export const qmvGhostMergedCandleIndicator: IndicatorTemplate<GhostOverlayPt> = {
  name: 'QMV_GHOST_MERGED_CANDLE',
  shortName: 'Nến Ghép Động 2–3P',
  series: 'price',
  calcParams: [],
  figures: [],
  calc: (dataList) => {
    const vpa = computeQmvMergedVpaTs(dataList, 0.07)
    return vpa.map((pt) => {
      const g = pt.ghostMerged
      if (!g) return {}
      const isBull =
        g.mergedClass === 'one_third_top_bull' ||
        g.mergedClass === 'marubozu_bull' ||
        g.mergedClass === 'solid_bull_ceiling'
      const suffix = pt.spring ? '+SPR' : pt.upthrust ? '+UT' : ''
      return {
        spanBars: g.spanBars,
        open: g.open,
        high: g.high,
        low: g.low,
        close: g.close,
        isBull,
        label: `G${g.spanBars}${isBull ? '↑' : '↓'}${suffix}`,
      }
    })
  },
  draw: ({ ctx, chart, indicator, xAxis, yAxis }) => {
    const res = indicator.result
    if (res.length === 0) return false
    const range = chart.getVisibleRange()
    const from = Math.max(0, range.from)
    const to = Math.min(res.length - 1, range.to)

    ctx.save()
    ctx.font = '700 9.5px Inter, sans-serif'
    ctx.textAlign = 'center'

    let lastDrawnEnd = -10
    for (let i = from; i <= to; i++) {
      const pt = res[i]
      if (!pt?.spanBars || pt.open === undefined || pt.high === undefined || pt.low === undefined || pt.close === undefined) {
        continue
      }
      // Avoid cluttering overlapping ghost clusters back-to-back unless spring/upthrust fires
      const isKey = Boolean(pt.label?.includes('SPR') || pt.label?.includes('UT'))
      if (!isKey && i <= lastDrawnEnd + 1) continue
      lastDrawnEnd = i

      const startIdx = Math.max(0, i + 1 - pt.spanBars)
      const xStart = xAxis.convertToPixel(startIdx)
      const xEnd = xAxis.convertToPixel(i)
      const barStep = i > startIdx ? Math.max(6, (xEnd - xStart) / (i - startIdx)) : 10
      const padX = Math.max(4, barStep * 0.42)

      const yHi = yAxis.convertToPixel(pt.high)
      const yLo = yAxis.convertToPixel(pt.low)
      const yOpen = yAxis.convertToPixel(pt.open)
      const yClose = yAxis.convertToPixel(pt.close)
      const isBull = Boolean(pt.isBull)
      const strokeColor = isBull ? 'rgba(8, 153, 129, 0.85)' : 'rgba(242, 54, 69, 0.85)'
      const fillBg = isBull ? 'rgba(8, 153, 129, 0.09)' : 'rgba(242, 54, 69, 0.09)'
      const bodyFill = isBull ? 'rgba(8, 153, 129, 0.34)' : 'rgba(242, 54, 69, 0.34)'

      // 1. Dashed cluster frame wrapping the 2–3 constituent candles at the Special Zone
      const boxLeft = xStart - padX
      const boxW = Math.max(12, xEnd - xStart + padX * 2)
      const boxTop = Math.min(yHi, yLo) - 2
      const boxH = Math.max(6, Math.abs(yLo - yHi) + 4)
      ctx.fillStyle = fillBg
      ctx.fillRect(boxLeft, boxTop, boxW, boxH)
      ctx.setLineDash([3, 3])
      ctx.strokeStyle = strokeColor
      ctx.lineWidth = 1.15
      ctx.strokeRect(boxLeft, boxTop, boxW, boxH)
      ctx.setLineDash([])

      // 2. Translucent Ghost Merged Candle (wick + merged body) on the right edge of the cluster
      const gx = xEnd + Math.min(8, padX * 0.75)
      const gw = Math.max(5, Math.min(11, barStep * 0.55))
      ctx.beginPath()
      ctx.strokeStyle = strokeColor
      ctx.lineWidth = 1.4
      ctx.moveTo(gx, yHi)
      ctx.lineTo(gx, yLo)
      ctx.stroke()

      const bodyTop = Math.min(yOpen, yClose)
      const bodyH = Math.max(2.5, Math.abs(yClose - yOpen))
      ctx.fillStyle = bodyFill
      ctx.fillRect(gx - gw / 2, bodyTop, gw, bodyH)
      ctx.strokeStyle = strokeColor
      ctx.lineWidth = 1.1
      ctx.strokeRect(gx - gw / 2, bodyTop, gw, bodyH)

      // 3. Compact tag (`G2↑`, `G3↑+SPR`, `G2↓+UT`)
      if (pt.label) {
        ctx.fillStyle = isBull ? '#089981' : '#F23645'
        ctx.fillText(pt.label, boxLeft + boxW / 2, isBull ? boxTop + boxH + 11 : boxTop - 4)
      }
    }
    ctx.restore()
    return false
  },
}

// ─── 2. QMV_ZONE_3TOUCH ──────────────────────────────────────────────────────
interface QmvZonePt {
  res?: number
  sup?: number
  stop23?: number
  resTouches?: number
  supTouches?: number
  rr?: number
}

export const qmvZone3TouchIndicator: IndicatorTemplate<QmvZonePt, number> = {
  name: 'QMV_ZONE_3TOUCH',
  shortName: 'QMV Vùng 3 Chạm',
  series: 'price',
  calcParams: [55],
  figures: [
    { key: 'res', title: 'Kháng cự: ', type: 'line', styles: () => ({ color: 'rgba(242, 54, 69, 0.82)', size: 1.3, style: 'dashed' }) },
    { key: 'sup', title: 'Hỗ trợ: ', type: 'line', styles: () => ({ color: 'rgba(8, 153, 129, 0.82)', size: 1.3, style: 'dashed' }) },
    { key: 'stop23', title: 'Chặn 2/3: ', type: 'line', styles: () => ({ color: canvasWarnColor(), size: 1.15, style: 'dashed' }) },
  ],
  calc: (dataList, indicator) => {
    const win = Math.max(15, Math.round(indicator.calcParams[0] ?? 55))
    const n = dataList.length
    const atr = calcAtr14(dataList)
    const cHi = new Float64Array(n)
    const cLo = new Float64Array(n)
    for (let i = 0; i < n; i++) {
      const b = dataList[i]
      const bHi = Math.max(b.open, b.close)
      const bLo = Math.min(b.open, b.close)
      const mw = 1.65 * Math.max(1e-9, atr[i])
      cHi[i] = Math.min(b.high, bHi + mw)
      cLo[i] = Math.max(b.low, bLo - mw)
    }

    const out: QmvZonePt[] = new Array(n)
    for (let t = 0; t < n; t++) {
      if (t < 10) {
        out[t] = {}
        continue
      }
      const ws = Math.max(0, t - win)
      let sup = Infinity
      let res = -Infinity
      for (let k = ws; k < t; k++) {
        if (cLo[k] < sup) sup = cLo[k]
        if (cHi[k] > res) res = cHi[k]
      }
      const band = Math.max(0.45 * atr[t], dataList[t].close * 0.004)
      let sT = 0
      let rT = 0
      let lastS = -10
      let lastR = -10
      for (let k = ws; k <= t; k++) {
        if (dataList[k].low <= sup + band && k >= lastS + 3) {
          sT++
          lastS = k
        }
        if (dataList[k].high >= res - band && k >= lastR + 3) {
          rT++
          lastR = k
        }
      }
      const stop23 = res > sup + 2 * atr[t] ? sup + (2 / 3) * (Math.max(res, dataList[t].high) - sup) : undefined
      let sup20 = Infinity
      for (let k = Math.max(0, t - 20); k < t; k++) {
        if (cLo[k] < sup20) sup20 = cLo[k]
      }
      const effSup = Number.isFinite(sup20) && sup20 > sup && dataList[t].close > sup20 + 0.5 * atr[t] ? sup20 : sup
      const projHeight = Math.max(2 * atr[t], res - effSup)
      const resLower = res - band
      const effTarget = dataList[t].close >= resLower ? res + projHeight : res
      const effStop = dataList[t].close >= resLower ? Math.min(effSup, dataList[t].low - 0.5 * atr[t]) : effSup
      const risk = Math.max(1e-6, dataList[t].close - effStop)
      const reward = Math.max(0, effTarget - dataList[t].close)
      out[t] = { res, sup, stop23, resTouches: rT, supTouches: sT, rr: reward / risk }
    }
    return out
  },
  draw: ({ ctx, indicator, bounding, yAxis }) => {
    const last = indicator.result[indicator.result.length - 1]
    if (!last?.res || !last?.sup) return false
    ctx.save()
    ctx.font = '600 10px Inter, sans-serif'
    const yRes = yAxis.convertToPixel(last.res)
    const ySup = yAxis.convertToPixel(last.sup)
    ctx.fillStyle = '#F23645'
    ctx.fillText(`Cản · Chạm #${last.resTouches ?? 0}`, Math.max(8, bounding.width - 115), yRes - 5)
    ctx.fillStyle = '#089981'
    ctx.fillText(`Hỗ trợ · Chạm #${last.supTouches ?? 0} · R:R ${(last.rr ?? 0).toFixed(2)}`, Math.max(8, bounding.width - 185), ySup + 12)
    ctx.restore()
    return false
  },
}

// ─── 3. QMV_SMART_MONEY_CYCLE ────────────────────────────────────────────────
interface QmvCyclePt {
  node?: number
}

export const qmvSmartMoneyCycleIndicator: IndicatorTemplate<QmvCyclePt> = {
  name: 'QMV_SMART_MONEY_CYCLE',
  shortName: 'Chu Kỳ Nút 0..8',
  series: 'normal',
  minValue: 0,
  maxValue: 8,
  precision: 0,
  calcParams: [],
  figures: [{ key: 'node', title: 'Nút Chu Kỳ: ', type: 'line', styles: () => ({ color: '#AB47BC', size: 1.7 }) }],
  calc: (dataList) => {
    const n = dataList.length
    const atr = calcAtr14(dataList)
    const sma20Arr: Array<number | null> = new Array(n).fill(null)
    const sma50Arr: Array<number | null> = new Array(n).fill(null)
    let roll20 = 0
    let roll50 = 0
    for (let i = 0; i < n; i++) {
      roll20 += dataList[i].close
      if (i >= 20) roll20 -= dataList[i - 20].close
      if (i >= 19) sma20Arr[i] = roll20 / 20
      roll50 += dataList[i].close
      if (i >= 50) roll50 -= dataList[i - 50].close
      if (i >= 49) sma50Arr[i] = roll50 / 50
    }
    const out: QmvCyclePt[] = new Array(n)
    let postBreak = false
    for (let t = 0; t < n; t++) {
      const c = dataList[t].close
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
        t >= 25 &&
        Number.isFinite(lo12) &&
        lo12 > 0 &&
        range12 <= 3.0 * atr[t] &&
        range12 / lo12 <= 0.095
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
      const box = t >= 20 && range30 <= 4.8 * atr[t]
      const looseBox = range30 >= 3.4 * atr[t]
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
        curBar.high - curBar.low >= 2.2 * atr[t] &&
        c <= curBar.open + 0.45 * (curBar.high - curBar.low)
      const isHtfReaccum =
        !postBreak &&
        tightFlag12 &&
        c >= ma20 * 0.985 &&
        ma20 >= ma50 &&
        rising &&
        ext >= 0 &&
        ext < 0.32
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
        )
          node = 2
        else if (hadPriorRunup && looseBox && (ext >= 0.08 || (!rising && c >= ma50 * 0.97))) node = 5
        else node = 0
      } else if (c > ma20 && ma20 >= ma50 && rising) node = 3
      else if (c < lo30 && c < ma50 && !rising) node = 6
      else if (c < ma20 && ma20 < ma50 && ext <= -0.1) node = 8
      else if (postBreak) node = 7
      out[t] = { node }
    }
    return out
  },
}

// ─── 4. QMV_REGIME_RIBBON_DIV ────────────────────────────────────────────────
interface QmvRegimeDivPt {
  rsi?: number
  cciScaled?: number
  modeCode?: number
  divTag?: string
}

export const qmvRegimeRibbonDivIndicator: IndicatorTemplate<QmvRegimeDivPt, number> = {
  name: 'QMV_REGIME_RIBBON_DIV',
  shortName: 'QMV Chế Độ & Phân Kỳ',
  series: 'normal',
  minValue: 0,
  maxValue: 100,
  precision: 1,
  calcParams: [14],
  figures: [
    { key: 'rsi', title: 'RSI(14): ', type: 'line', styles: () => ({ color: '#2962FF', size: 1.55 }) },
    { key: 'cciScaled', title: 'CCI Quy Chiếu: ', type: 'line', styles: () => ({ color: canvasAmberColor(), size: 1.15, style: 'dashed' }) },
  ],
  calc: (dataList, indicator) => {
    const p = Math.max(2, Math.round(indicator.calcParams[0] ?? 14))
    const n = dataList.length
    const out: QmvRegimeDivPt[] = Array.from({ length: n }, () => ({}))
    if (n <= p) return out

    let avgG = 0
    let avgL = 0
    for (let i = 1; i <= p; i++) {
      const d = dataList[i].close - dataList[i - 1].close
      if (d > 0) avgG += d
      else avgL -= d
    }
    avgG /= p
    avgL /= p

    const rsiArr = new Float64Array(n)
    rsiArr[p] = avgL === 0 ? 100 : 100 - 100 / (1 + avgG / avgL)
    for (let i = p + 1; i < n; i++) {
      const d = dataList[i].close - dataList[i - 1].close
      avgG = (avgG * (p - 1) + Math.max(0, d)) / p
      avgL = (avgL * (p - 1) + Math.max(0, -d)) / p
      rsiArr[i] = avgL === 0 ? 100 : 100 - 100 / (1 + avgG / avgL)
    }

    const lowPivs: Array<{ idx: number; low: number; high: number; rsi: number }> = []
    for (let t = p; t < n; t++) {
      let tpSum = 0
      const tpArr: number[] = []
      for (let k = t - p + 1; k <= t; k++) {
        const tp = (dataList[k].high + dataList[k].low + dataList[k].close) / 3
        tpArr.push(tp)
        tpSum += tp
      }
      const tpMean = tpSum / p
      let md = 0
      for (const v of tpArr) md += Math.abs(v - tpMean)
      md /= p
      const cci = md > 1e-9 ? (tpArr[tpArr.length - 1] - tpMean) / (0.015 * md) : 0
      const cciScaled = Math.max(0, Math.min(100, 50 + cci / 4))

      if (t >= p + 4) {
        const pv = t - 2
        if (
          dataList[pv].low <= dataList[pv - 1].low &&
          dataList[pv].low <= dataList[pv - 2].low &&
          dataList[pv].low < dataList[pv + 1].low &&
          dataList[pv].low <= dataList[pv + 2].low
        ) {
          lowPivs.push({ idx: pv, low: dataList[pv].low, high: dataList[pv].high, rsi: rsiArr[pv] })
          if (lowPivs.length > 4) lowPivs.shift()
        }
      }

      let divTag: string | undefined
      if (lowPivs.length >= 2) {
        const a = lowPivs[lowPivs.length - 2]
        const b = lowPivs[lowPivs.length - 1]
        if (t >= b.idx + 2 && t <= b.idx + 6 && dataList[t].close > b.high && b.low < a.low && b.rsi > a.rsi + 1.5) {
          divTag = lowPivs.length >= 3 ? 'PK-3Đáy' : 'PK-Đáy'
        }
      }
      out[t] = { rsi: rsiArr[t], cciScaled, divTag }
    }
    return out
  },
  draw: ({ ctx, chart, indicator, xAxis, yAxis }) => {
    const res = indicator.result
    const range = chart.getVisibleRange()
    ctx.save()
    ctx.font = '700 9.5px Inter, sans-serif'
    ctx.textAlign = 'center'
    for (let i = Math.max(0, range.from); i <= Math.min(res.length - 1, range.to); i++) {
      const pt = res[i]
      if (!pt?.divTag || pt.rsi === undefined) continue
      ctx.fillStyle = '#089981'
      ctx.fillText(pt.divTag, xAxis.convertToPixel(i), yAxis.convertToPixel(pt.rsi) + 12)
    }
    ctx.restore()
    return false
  },
}

// ─── 5. QMV_BLACKBOX_PROXY v3 (Recalibrated BB v3) ───────────────────────────
export const qmvBlackboxProxyV2Indicator: IndicatorTemplate<AsymmetricProxyPt> = {
  name: 'QMV_BLACKBOX_PROXY',
  shortName: 'QMV BB Proxy v3 (Recal OHLCV)',
  series: 'normal',
  precision: 1,
  calcParams: [],
  figures: [
    { key: 'tmc', title: 'TMC: ', type: 'line', styles: () => ({ color: '#089981', size: 1.8 }) },
    { key: 'tma20', title: 'TMA20: ', type: 'line', styles: () => ({ color: '#2962FF', size: 1.35 }) },
    { key: 'tma50', title: 'TMA50: ', type: 'line', styles: () => ({ color: canvasAmberColor(), size: 1.25 }) },
  ],
  calc: (dataList) => computeQmvBlackboxProxyV2(dataList, 1.15),
  createTooltipDataSource: ({ indicator, crosshair }) => {
    const idx = crosshair.dataIndex ?? indicator.result.length - 1
    const pt = indicator.result[idx]
    const fmt = (v?: number) => (typeof v === 'number' && Number.isFinite(v) ? v.toFixed(1) : '—')
    const fmtDspi = (v?: number) => (typeof v === 'number' && Number.isFinite(v) ? v.toFixed(2) : '—')
    const legends: TooltipLegend[] = [
      { title: 'TMC: ', value: fmt(pt?.tmc) },
      { title: 'TMA20: ', value: fmt(pt?.tma20) },
      { title: 'TMA50: ', value: fmt(pt?.tma50) },
      { title: 'Recal BB20 v3: ', value: fmt(pt?.recalBb20V3 ?? pt?.z50Safe) },
      { title: 'DSPI v3: ', value: fmtDspi(pt?.recalDspiV3) },
      { title: 'Pullback v3: ', value: pt?.recalHybridPullbackV3 ? '✓' : '—' },
      { title: 'Xếp hạng: ', value: `${pt?.stars ?? 0}★` },
    ]
    return {
      name: 'QMV Blackbox Proxy v3 (Recal OHLCV 1D)',
      calcParamsText: '',
      legends,
      features: (indicator.styles as { tooltip?: { features?: never[] } } | null)?.tooltip?.features ?? [],
    }
  },
}

// ─── 6. PA_MEDIO_KEYLEVEL (`48 bài Medio` — Exact 1:1 Rust Parity) ──────────
export type MedioTrendStateTs = 'uptrend' | 'downtrend' | 'undefined'

export interface MedioStructureBarPointTs {
  barIndex: number
  timestamp: number
  trend: MedioTrendStateTs
  impKeylevel: number | null
  swingHigh: number | null
  swingLow: number | null
  flipZoneLevel: number | null
  fibo50Level: number | null
  fibo618Level: number | null
  pullbackKind: 'none' | 'simple_wave_pullback' | 'structural_pullback_trend'
  pullbackImpKeylevel: number | null
  pullbackEndedTrigger: boolean
  insidePauseMerged: boolean
  falseBreakTrap: boolean
  filledGapNoise: boolean
  diamondConfluence: boolean
  borrowedTightSl: number | null
  inNoMansLand: boolean
  impulseLegCount: number
  lateTrendParadoxWarning: boolean
  keylevelTouches: number
}

/**
 * Exact 1:1 TypeScript parity port of Rust `sumi_core::indicators::pa_medio::compute_pa_medio_structure` (`BUG-V32-009`).
 */
export function computePaMedioStructureTs(dataList: KLineData[]): MedioStructureBarPointTs[] {
  const n = dataList.length
  if (n === 0) return []

  const atr14 = computeAtrExactTs(dataList, 14)
  const out: MedioStructureBarPointTs[] = new Array(n)

  let trend: MedioTrendStateTs = 'undefined'
  let impKeylevel: number | null = null
  let activePeak = dataList[0].high
  let activeTrough = dataList[0].low
  let candTroughSincePeak = dataList[0].low
  let candPeakSinceTrough = dataList[0].high

  let flipZoneLevel: number | null = null
  let impulseLegCount = 0
  let keylevelTouches = 0
  let lastKeylevelTouchBar: number | null = null

  let pendingUpBreak: { brkIdx: number; oldPeak: number; candTrough: number; firstHi: number } | null = null
  let pendingDnBreak: { brkIdx: number; oldTrough: number; candPeak: number; firstLo: number } | null = null
  let pendingTrendFlipDn: { brkIdx: number; kl: number } | null = null
  let pendingTrendFlipUp: { brkIdx: number; kl: number } | null = null

  let pullbackBars = 0
  let pullbackImpKeylevel: number | null = null
  let motherHigh = dataList[0].high
  let motherLow = dataList[0].low

  for (let t = 0; t < n; t++) {
    const c = dataList[t]
    const atr = Math.max(1e-9, atr14[t] ?? Math.max(c.high - c.low, Math.abs(c.close) * 0.012))

    let insidePauseMerged = false
    let falseBreakTrap = false
    let filledGapNoise = false
    let pullbackEndedTrigger = false

    if (t > 0) {
      const prev = dataList[t - 1]
      if (c.high <= motherHigh && c.low >= motherLow) {
        insidePauseMerged = true
      } else {
        motherHigh = c.high
        motherLow = c.low
      }

      const gapDown = c.open < Math.min(prev.low, prev.close - 0.35 * atr)
      const gapUp = c.open > Math.max(prev.high, prev.close + 0.35 * atr)
      if ((gapDown && c.close >= prev.close - 0.05 * atr) || (gapUp && c.close <= prev.close + 0.05 * atr)) {
        filledGapNoise = true
      }
    }

    const effHigh = filledGapNoise && t > 0 ? Math.max(c.close, dataList[t - 1].high) : c.high
    const effLow = filledGapNoise && t > 0 ? Math.min(c.close, dataList[t - 1].low) : c.low

    if (pendingUpBreak !== null && t === pendingUpBreak.brkIdx + 1) {
      if (c.close > pendingUpBreak.oldPeak) {
        flipZoneLevel = pendingUpBreak.oldPeak
        impKeylevel = pendingUpBreak.candTrough
        keylevelTouches = 0
        lastKeylevelTouchBar = null
        activePeak = Math.max(pendingUpBreak.firstHi, effHigh)
        candTroughSincePeak = effLow
        if (trend !== 'uptrend') {
          trend = 'uptrend'
          impulseLegCount = 1
        } else {
          impulseLegCount = Math.min(255, impulseLegCount + 1)
        }
        pullbackBars = 0
        pullbackImpKeylevel = null
      } else {
        falseBreakTrap = true
      }
      pendingUpBreak = null
    }

    if (pendingDnBreak !== null && t === pendingDnBreak.brkIdx + 1) {
      if (c.close < pendingDnBreak.oldTrough) {
        flipZoneLevel = pendingDnBreak.oldTrough
        impKeylevel = pendingDnBreak.candPeak
        keylevelTouches = 0
        lastKeylevelTouchBar = null
        activeTrough = Math.min(pendingDnBreak.firstLo, effLow)
        candPeakSinceTrough = effHigh
        if (trend !== 'downtrend') {
          trend = 'downtrend'
          impulseLegCount = 1
        } else {
          impulseLegCount = Math.min(255, impulseLegCount + 1)
        }
        pullbackBars = 0
        pullbackImpKeylevel = null
      } else {
        falseBreakTrap = true
      }
      pendingDnBreak = null
    }

    if (pendingTrendFlipDn !== null && t === pendingTrendFlipDn.brkIdx + 1) {
      if (c.close < pendingTrendFlipDn.kl) {
        trend = 'downtrend'
        impKeylevel = activePeak
        keylevelTouches = 0
        lastKeylevelTouchBar = null
        activeTrough = effLow
        candPeakSinceTrough = effHigh
        impulseLegCount = 1
        pullbackBars = 0
        pullbackImpKeylevel = null
      } else {
        falseBreakTrap = true
      }
      pendingTrendFlipDn = null
    }

    if (pendingTrendFlipUp !== null && t === pendingTrendFlipUp.brkIdx + 1) {
      if (c.close > pendingTrendFlipUp.kl) {
        trend = 'uptrend'
        impKeylevel = activeTrough
        keylevelTouches = 0
        lastKeylevelTouchBar = null
        activePeak = effHigh
        candTroughSincePeak = effLow
        impulseLegCount = 1
        pullbackBars = 0
        pullbackImpKeylevel = null
      } else {
        falseBreakTrap = true
      }
      pendingTrendFlipUp = null
    }

    if (!filledGapNoise) {
      if (trend === 'undefined') {
        if (t < 4) {
          activePeak = Math.max(activePeak, effHigh)
          activeTrough = Math.min(activeTrough, effLow)
          candTroughSincePeak = activeTrough
          candPeakSinceTrough = activePeak
        } else {
          if (c.close > activePeak && pendingUpBreak === null) {
            pendingUpBreak = {
              brkIdx: t,
              oldPeak: activePeak,
              candTrough: candTroughSincePeak,
              firstHi: effHigh,
            }
          } else if (c.close < activeTrough && pendingDnBreak === null) {
            pendingDnBreak = {
              brkIdx: t,
              oldTrough: activeTrough,
              candPeak: candPeakSinceTrough,
              firstLo: effLow,
            }
          } else {
            if (effHigh > activePeak && c.close <= activePeak) falseBreakTrap = true
            if (effLow < activeTrough && c.close >= activeTrough) falseBreakTrap = true
          }
          candTroughSincePeak = Math.min(candTroughSincePeak, effLow)
          candPeakSinceTrough = Math.max(candPeakSinceTrough, effHigh)
        }
      } else if (trend === 'uptrend') {
        const kl: number = impKeylevel ?? activeTrough
        if (c.close < kl) {
          if (pendingTrendFlipDn === null) {
            pendingTrendFlipDn = { brkIdx: t, kl }
          }
        } else if (effLow < kl && c.close >= kl) {
          falseBreakTrap = true
        } else if (c.close > activePeak) {
          if (pendingUpBreak === null) {
            pendingUpBreak = {
              brkIdx: t,
              oldPeak: activePeak,
              candTrough: candTroughSincePeak,
              firstHi: effHigh,
            }
          }
        } else {
          if (effHigh > activePeak && c.close <= activePeak) {
            falseBreakTrap = true
          }
          if (c.close < activePeak - 0.5 * atr) {
            pullbackBars += 1
            candTroughSincePeak = Math.min(candTroughSincePeak, effLow)
            if (pullbackBars >= 3 && t >= 2 && dataList[t - 1].high > c.high) {
              const lh = dataList[t - 1].high
              if (lh < activePeak) {
                pullbackImpKeylevel = pullbackImpKeylevel !== null ? Math.min(pullbackImpKeylevel, lh) : lh
              }
            }
          }
          if (pullbackImpKeylevel !== null && c.close > pullbackImpKeylevel) {
            pullbackEndedTrigger = true
            pullbackImpKeylevel = null
            pullbackBars = 0
          }
        }
      } else {
        const rawKl: number = impKeylevel ?? activePeak
        let kl: number = rawKl
        if (t >= 30 && rawKl > activeTrough + 4.5 * atr) {
          let hi25 = -Infinity
          for (let k = t - 25; k < t; k++) {
            if (dataList[k].high > hi25) hi25 = dataList[k].high
          }
          if (hi25 > activeTrough + 1.6 * atr && hi25 < rawKl) {
            kl = hi25
          }
        }
        if (c.close > kl) {
          if (pendingTrendFlipUp === null) {
            pendingTrendFlipUp = { brkIdx: t, kl }
          }
        } else if (effHigh > kl && c.close <= kl) {
          falseBreakTrap = true
        } else if (c.close < activeTrough) {
          if (pendingDnBreak === null) {
            pendingDnBreak = {
              brkIdx: t,
              oldTrough: activeTrough,
              candPeak: candPeakSinceTrough,
              firstLo: effLow,
            }
          }
        } else {
          if (effLow < activeTrough && c.close >= activeTrough) {
            falseBreakTrap = true
          }
          if (c.close > activeTrough + 0.5 * atr) {
            pullbackBars += 1
            candPeakSinceTrough = Math.max(candPeakSinceTrough, effHigh)
            if (pullbackBars >= 3 && t >= 2 && dataList[t - 1].low < c.low) {
              const hl = dataList[t - 1].low
              if (hl > activeTrough) {
                pullbackImpKeylevel = pullbackImpKeylevel !== null ? Math.max(pullbackImpKeylevel, hl) : hl
              }
            }
          }
          if (pullbackImpKeylevel !== null && c.close < pullbackImpKeylevel) {
            pullbackEndedTrigger = true
            pullbackImpKeylevel = null
            pullbackBars = 0
          }
        }
      }
    }

    let fibo50Level: number | null = null
    let fibo618Level: number | null = null
    let diamondConfluence = false
    let borrowedTightSl: number | null = null
    let inNoMansLand = false

    if (trend === 'uptrend' && impKeylevel !== null && activePeak > impKeylevel + 1e-6) {
      const leg = activePeak - impKeylevel
      const f50 = activePeak - 0.5 * leg
      const f618 = activePeak - 0.618 * leg
      const inFiboPocket = c.low <= f50 + 0.35 * atr && c.close >= f618 - 0.35 * atr
      const flipMatchesFibo =
        flipZoneLevel !== null && flipZoneLevel >= f618 - 0.45 * atr && flipZoneLevel <= f50 + 0.45 * atr
      const nearFlip =
        flipZoneLevel !== null &&
        (Math.abs(c.low - flipZoneLevel) <= 0.45 * atr || Math.abs(c.close - flipZoneLevel) <= 0.45 * atr)
      diamondConfluence = inFiboPocket && flipMatchesFibo
      const pos = (c.close - impKeylevel) / leg
      inNoMansLand =
        !pullbackEndedTrigger &&
        !diamondConfluence &&
        !inFiboPocket &&
        !nearFlip &&
        pos >= 0.8 &&
        pos <= 0.98 &&
        c.close < activePeak
      borrowedTightSl = Math.min(candTroughSincePeak, c.low) - 0.25 * atr
      fibo50Level = f50
      fibo618Level = f618
    } else if (trend === 'downtrend' && impKeylevel !== null && impKeylevel > activeTrough + 1e-6) {
      const leg = impKeylevel - activeTrough
      const f50 = activeTrough + 0.5 * leg
      const f618 = activeTrough + 0.618 * leg
      const inFiboPocket = c.high >= f50 - 0.35 * atr && c.close <= f618 + 0.35 * atr
      const flipMatchesFibo =
        flipZoneLevel !== null && flipZoneLevel >= f50 - 0.45 * atr && flipZoneLevel <= f618 + 0.45 * atr
      const nearFlip =
        flipZoneLevel !== null &&
        (Math.abs(c.high - flipZoneLevel) <= 0.45 * atr || Math.abs(c.close - flipZoneLevel) <= 0.45 * atr)
      diamondConfluence = inFiboPocket && flipMatchesFibo
      const pos = (impKeylevel - c.close) / leg
      inNoMansLand =
        !pullbackEndedTrigger &&
        !diamondConfluence &&
        !inFiboPocket &&
        !nearFlip &&
        pos >= 0.8 &&
        pos <= 0.98 &&
        c.close > activeTrough
      borrowedTightSl = Math.max(candPeakSinceTrough, c.high) + 0.25 * atr
      fibo50Level = f50
      fibo618Level = f618
    }

    const pullbackKind =
      pullbackImpKeylevel !== null
        ? 'structural_pullback_trend'
        : pullbackBars > 0
          ? 'simple_wave_pullback'
          : 'none'

    let touchedActiveZone = false
    if (trend === 'uptrend') {
      const hitKl = impKeylevel !== null && c.low <= impKeylevel + 0.45 * atr && c.close >= impKeylevel
      const hitFz =
        flipZoneLevel !== null &&
        c.low <= flipZoneLevel + 0.45 * atr &&
        c.close >= flipZoneLevel - 0.15 * atr &&
        pullbackBars > 0
      touchedActiveZone = hitKl || hitFz
    } else if (trend === 'downtrend') {
      const hitKl = impKeylevel !== null && c.high >= impKeylevel - 0.45 * atr && c.close <= impKeylevel
      const hitFz =
        flipZoneLevel !== null &&
        c.high >= flipZoneLevel - 0.45 * atr &&
        c.close <= flipZoneLevel + 0.15 * atr &&
        pullbackBars > 0
      touchedActiveZone = hitKl || hitFz
    }
    if (touchedActiveZone && (lastKeylevelTouchBar === null || t >= lastKeylevelTouchBar + 3)) {
      keylevelTouches = Math.min(255, keylevelTouches + 1)
      lastKeylevelTouchBar = t
    }

    out[t] = {
      barIndex: t,
      timestamp: c.timestamp,
      trend,
      impKeylevel,
      swingHigh: activePeak,
      swingLow: activeTrough,
      flipZoneLevel,
      fibo50Level,
      fibo618Level,
      pullbackKind,
      pullbackImpKeylevel,
      pullbackEndedTrigger,
      insidePauseMerged,
      falseBreakTrap,
      filledGapNoise,
      diamondConfluence,
      borrowedTightSl,
      inNoMansLand,
      impulseLegCount,
      lateTrendParadoxWarning: impulseLegCount >= 3,
      keylevelTouches,
    }
  }

  return out
}

interface MedioOverlayPt {
  impKl?: number
  pbKl?: number
  fibo50?: number
  fibo618?: number
  trend?: number // 1=up, -1=down, 0=undef
  tag?: string
  diamond?: boolean
  noMans?: boolean
  paradox?: boolean
}

export const paMedioKeylevelIndicator: IndicatorTemplate<MedioOverlayPt> = {
  name: 'PA_MEDIO_KEYLEVEL',
  shortName: 'Medio Keylevel',
  series: 'price',
  calcParams: [],
  figures: [
    {
      key: 'impKl',
      title: 'Keylevel QT: ',
      type: 'line',
      styles: ({ data }) => ({
        color: (data.current?.trend ?? 1) >= 0 ? '#089981' : '#F23645',
        size: 2.0,
      }),
    },
    {
      key: 'pbKl',
      title: 'KL Sóng Hồi: ',
      type: 'line',
      styles: () => ({ color: canvasWarnColor(), size: 1.3, style: 'dashed' }),
    },
  ],
  calc: (dataList) => {
    const medio = computePaMedioStructureTs(dataList)
    return medio.map((pt) => {
      const trendNum = pt.trend === 'uptrend' ? 1 : pt.trend === 'downtrend' ? -1 : 0
      let tag: string | undefined
      if (pt.pullbackEndedTrigger) {
        tag = pt.trend === 'downtrend' ? 'CHoCH↓' : 'CHoCH↑'
      } else if (pt.falseBreakTrap) {
        tag = 'FB'
      } else if (pt.filledGapNoise) {
        tag = 'GAP'
      }
      return {
        impKl: pt.impKeylevel ?? undefined,
        pbKl: pt.pullbackImpKeylevel ?? undefined,
        fibo50: pt.fibo50Level ?? undefined,
        fibo618: pt.fibo618Level ?? undefined,
        trend: trendNum,
        tag,
        diamond: pt.diamondConfluence,
        noMans: pt.inNoMansLand,
        paradox: pt.lateTrendParadoxWarning,
      }
    })
  },
  draw: ({ ctx, chart, indicator, xAxis, yAxis, bounding }) => {
    const res = indicator.result
    if (res.length === 0) return false
    const dataList = chart.getDataList()
    const range = chart.getVisibleRange()
    const from = Math.max(0, range.from)
    const to = Math.min(res.length - 1, range.to)
    const warnCol = canvasWarnColor()
    const amberCol = canvasAmberColor()

    ctx.save()
    const last = res[res.length - 1]
    if (last?.fibo50 !== undefined && last?.fibo618 !== undefined) {
      const y50 = yAxis.convertToPixel(last.fibo50)
      const y618 = yAxis.convertToPixel(last.fibo618)
      ctx.fillStyle = last.diamond ? 'rgba(251, 192, 45, 0.16)' : 'rgba(41, 98, 255, 0.08)'
      ctx.fillRect(0, Math.min(y50, y618), bounding.width, Math.max(2, Math.abs(y618 - y50)))
    }

    ctx.font = '700 9.5px Inter, sans-serif'
    ctx.textAlign = 'center'
    for (let i = from; i <= to; i++) {
      const pt = res[i]
      const bar = dataList[i]
      if (!pt || !bar) continue
      const x = xAxis.convertToPixel(i)
      if (pt.diamond) {
        ctx.fillStyle = warnCol
        ctx.fillText('💎', x, yAxis.convertToPixel(bar.low) + 14)
      }
      if (pt.tag) {
        ctx.fillStyle = pt.tag.startsWith('CHoCH') ? '#089981' : amberCol
        ctx.fillText(pt.tag, x, yAxis.convertToPixel(bar.high) - 8)
      }
    }

    if (last?.noMans || last?.paradox) {
      const msg = last.paradox
        ? '⚠ Medio TH4: Đã chạy ≥3 nhịp đẩy (Coi chừng sóng cuối)'
        : '⚠ Medio: Vùng Lưng Chừng (No-Man’s Land)'
      ctx.font = '600 10px Inter, sans-serif'
      ctx.textAlign = 'right'
      ctx.fillStyle = warnCol
      // Placed at y = 36px strictly below the top-right `Trần/TC/Sàn + Offline` DOM pill (`BUG-V32-013`)
      ctx.fillText(msg, bounding.width - 10, 36)
    }
    ctx.restore()
    return false
  },
}

// ─── 7. PA_NUKIDA_123BO (`26 bài Nukida` — Exact 1:1 Rust Parity + Finger Pattern) ──
export interface Nukida123BoPatternTs {
  direction: 'long' | 'short'
  p1Idx: number
  p1Price: number
  p1PrimeIdx: number
  p1PrimePrice: number
  p2Idx: number
  p2Price: number
  p3Idx: number
  p3Price: number
  touchLine: number
  stopLoss: number
  oneR: number
  retraceRatioP3: number
  peakDiffRatio12: number
}

export interface NukidaBarPointTs {
  barIndex: number
  active123bo: Nukida123BoPatternTs | null
  nested123bo: boolean
  wickSweepPenalty: boolean
  isFingerPattern: boolean
  counterTrendFingerAllowed: boolean
  internalFactorBits: number
  externalFactorBits: number
  vpaSma5Confirmed: boolean
  roomToOppR: number
  winProbEst: number
  limitOrderState: 'none' | 'working_pending' | 'filled_on_retest' | 'cancelled_runaway' | 'cancelled_stale'
  pendingRetestTouchLine: number | null
  pendingRetestStopLoss: number | null
}

function validateNukida123BoGeometryTs(
  dataList: KLineData[],
  direction: 'long' | 'short',
  p1Idx: number,
  p1Price: number,
  p1PrimeIdx: number,
  p1PrimePrice: number,
  p2Idx: number,
  p2Price: number,
  p3Idx: number,
  p3Price: number,
  breakoutIdx: number,
): Nukida123BoPatternTs | null {
  if (!(p1Idx < p1PrimeIdx && p1PrimeIdx < p2Idx && p2Idx < p3Idx && p3Idx < breakoutIdx) || breakoutIdx >= dataList.length) {
    return null
  }
  const bodyTop = (b: KLineData) => Math.max(b.open, b.close)
  const bodyBot = (b: KLineData) => Math.min(b.open, b.close)

  if (direction === 'long') {
    const leg = p1Price - p1PrimePrice
    if (leg <= 1e-9) return null
    const peakDiffRatio12 = Math.abs(p1Price - p2Price) / leg
    if (peakDiffRatio12 > 0.2 + 1e-9) return null
    for (let k = p1PrimeIdx; k < breakoutIdx; k++) {
      if (dataList[k].close > p1Price + 1e-9) return null
    }
    const retraceRatioP3 = (p1Price - p3Price) / leg
    if (retraceRatioP3 < 0.5 - 1e-9 || retraceRatioP3 > 1.0 + 1e-9) return null
    const touchLine = Math.max(bodyTop(dataList[p1Idx]), bodyTop(dataList[p2Idx]), Math.min(p1Price, p2Price))
    if (dataList[breakoutIdx].close <= touchLine) return null
    const stopLoss = p3Price
    const oneR = Math.max(1e-9, touchLine - stopLoss)
    return {
      direction,
      p1Idx,
      p1Price,
      p1PrimeIdx,
      p1PrimePrice,
      p2Idx,
      p2Price,
      p3Idx,
      p3Price,
      touchLine,
      stopLoss,
      oneR,
      retraceRatioP3,
      peakDiffRatio12,
    }
  } else {
    const leg = p1PrimePrice - p1Price
    if (leg <= 1e-9) return null
    const peakDiffRatio12 = Math.abs(p1Price - p2Price) / leg
    if (peakDiffRatio12 > 0.2 + 1e-9) return null
    for (let k = p1PrimeIdx; k < breakoutIdx; k++) {
      if (dataList[k].close < p1Price - 1e-9) return null
    }
    const retraceRatioP3 = (p3Price - p1Price) / leg
    if (retraceRatioP3 < 0.5 - 1e-9 || retraceRatioP3 > 1.0 + 1e-9) return null
    const touchLine = Math.min(bodyBot(dataList[p1Idx]), bodyBot(dataList[p2Idx]), Math.max(p1Price, p2Price))
    if (dataList[breakoutIdx].close >= touchLine) return null
    const stopLoss = p3Price
    const oneR = Math.max(1e-9, stopLoss - touchLine)
    return {
      direction,
      p1Idx,
      p1Price,
      p1PrimeIdx,
      p1PrimePrice,
      p2Idx,
      p2Price,
      p3Idx,
      p3Price,
      touchLine,
      stopLoss,
      oneR,
      retraceRatioP3,
      peakDiffRatio12,
    }
  }
}

function detectNukidaFingerPatternTs(dataList: KLineData[], pat: Nukida123BoPatternTs, atr: number): boolean {
  if (pat.p1Idx < 3 || atr <= 1e-9 || pat.oneR > 2.6 * atr) return false
  const lookbackStart = Math.max(0, pat.p1Idx - 14)
  if (pat.direction === 'long') {
    let spireIdx = lookbackStart
    let spireLow = Infinity
    for (let idx = lookbackStart; idx < pat.p1Idx; idx++) {
      if (dataList[idx].low < spireLow) {
        spireLow = dataList[idx].low
        spireIdx = idx
      }
    }
    if (!Number.isFinite(spireLow) || spireIdx >= pat.p1Idx) return false
    const guidingHeight = pat.p1Price - spireLow
    const barsFromSpire = pat.p1Idx - spireIdx
    if (guidingHeight < 2.0 * atr || barsFromSpire === 0 || barsFromSpire > 8) return false
    const preStart = Math.max(0, spireIdx - 10)
    let preHi = -Infinity
    for (let idx = preStart; idx <= spireIdx; idx++) {
      if (dataList[idx].high > preHi) preHi = dataList[idx].high
    }
    const approachDrop = preHi - spireLow
    const slopePerBar = guidingHeight / barsFromSpire
    return (
      approachDrop >= 1.6 * atr &&
      slopePerBar >= 0.45 * atr &&
      pat.p1PrimePrice > spireLow + 0.1 * guidingHeight &&
      pat.p3Price > spireLow + 0.15 * guidingHeight
    )
  } else {
    let spireIdx = lookbackStart
    let spireHigh = -Infinity
    for (let idx = lookbackStart; idx < pat.p1Idx; idx++) {
      if (dataList[idx].high > spireHigh) {
        spireHigh = dataList[idx].high
        spireIdx = idx
      }
    }
    if (!Number.isFinite(spireHigh) || spireIdx >= pat.p1Idx) return false
    const guidingHeight = spireHigh - pat.p1Price
    const barsFromSpire = pat.p1Idx - spireIdx
    if (guidingHeight < 2.0 * atr || barsFromSpire === 0 || barsFromSpire > 8) return false
    const preStart = Math.max(0, spireIdx - 10)
    let preLo = Infinity
    for (let idx = preStart; idx <= spireIdx; idx++) {
      if (dataList[idx].low < preLo) preLo = dataList[idx].low
    }
    const approachSurge = spireHigh - preLo
    const slopePerBar = guidingHeight / barsFromSpire
    return (
      approachSurge >= 1.6 * atr &&
      slopePerBar >= 0.45 * atr &&
      pat.p1PrimePrice < spireHigh - 0.1 * guidingHeight &&
      pat.p3Price < spireHigh - 0.15 * guidingHeight
    )
  }
}

function popcount16(v: number): number {
  let x = v & 0xffff
  let cnt = 0
  while (x > 0) {
    cnt += x & 1
    x >>= 1
  }
  return cnt
}

/** Exact 1:1 TypeScript parity port of Rust `sumi_core::indicators::compute_pa_nukida_123bo`. */
export function computePaNukida123BoTs(dataList: KLineData[]): NukidaBarPointTs[] {
  const n = dataList.length
  if (n === 0) return []
  const atr14 = computeAtrExactTs(dataList, 14)

  const sma50: Array<number | null> = new Array(n).fill(null)
  let cSum50 = 0
  for (let i = 0; i < n; i++) {
    cSum50 += dataList[i].close
    if (i >= 50) cSum50 -= dataList[i - 50].close
    if (i >= 49) sma50[i] = cSum50 / 50
  }

  let volSum5 = 0
  const pivs: Array<{ idx: number; isHi: boolean; price: number; bodyEdge: number }> = []
  let recentBoBar: number | null = null
  let pendingLimit: {
    direction: 'long' | 'short'
    touchLine: number
    stopLoss: number
    oneR: number
    createdBar: number
  } | null = null
  const out: NukidaBarPointTs[] = new Array(n)

  for (let t = 0; t < n; t++) {
    const c = dataList[t]
    const v = Number.isFinite(c.volume) && (c.volume ?? 0) >= 0 ? (c.volume ?? 0) : 0
    volSum5 += v
    if (t >= 5) {
      const oldV = dataList[t - 5].volume
      if (Number.isFinite(oldV) && (oldV ?? 0) >= 0) volSum5 = Math.max(0, volSum5 - (oldV ?? 0))
    }
    const volSma5 = t >= 4 ? Math.max(1e-9, volSum5 / 5) : null
    const vpaSma5Confirmed = volSma5 !== null && v >= 1.2 * volSma5
    const atr = Math.max(1e-9, atr14[t] ?? Math.max(c.high - c.low, Math.abs(c.close) * 0.012))

    if (t >= 2) {
      const p = t - 1
      const cp = dataList[p]
      if (cp.high >= dataList[p - 1].high && cp.high > c.high) {
        pivs.push({ idx: p, isHi: true, price: cp.high, bodyEdge: Math.max(cp.open, cp.close) })
        if (pivs.length > 16) pivs.shift()
      }
      if (cp.low <= dataList[p - 1].low && cp.low < c.low) {
        pivs.push({ idx: p, isHi: false, price: cp.low, bodyEdge: Math.min(cp.open, cp.close) })
        if (pivs.length > 16) pivs.shift()
      }
    }

    const zStart = Math.max(0, t - 40)
    let bullSup = Infinity
    let bearRes = -Infinity
    for (let k = zStart; k < Math.max(1, t); k++) {
      if (dataList[k].low < bullSup) bullSup = dataList[k].low
      if (dataList[k].high > bearRes) bearRes = dataList[k].high
    }
    const ma50 = sma50[t] ?? c.close
    const actionableBuyZone = Number.isFinite(bullSup) && (c.low <= bullSup + 1.5 * atr || c.close >= ma50)
    const actionableSellZone = Number.isFinite(bearRes) && (c.high >= bearRes - 1.5 * atr || c.close <= ma50)

    let wickSweepPenalty = false
    let prevUpperBearSweep = false
    let prevLowerBullSweep = false
    if (t >= 2) {
      const prev = dataList[t - 1]
      const prevTop = Math.max(prev.open, prev.close)
      const prevBot = Math.min(prev.open, prev.close)
      prevUpperBearSweep =
        prev.high - prev.low >= 2.4 * atr &&
        prev.high - prevTop >= 1.35 * atr &&
        prev.close <= prev.open
      prevLowerBullSweep =
        prev.high - prev.low >= 2.4 * atr &&
        prevBot - prev.low >= 1.35 * atr &&
        prev.close >= prev.open
    }

    let limitOrderState: NukidaBarPointTs['limitOrderState'] = 'none'
    if (pendingLimit !== null) {
      const barsWaited = t - pendingLimit.createdBar
      if (barsWaited > 8) {
        limitOrderState = 'cancelled_stale'
        pendingLimit = null
      } else if (pendingLimit.direction === 'long') {
        const touched = c.low <= pendingLimit.touchLine + 1e-9
        if (!touched && c.high >= pendingLimit.touchLine + 1.5 * pendingLimit.oneR - 1e-9) {
          limitOrderState = 'cancelled_runaway'
          pendingLimit = null
        } else if (touched) {
          limitOrderState = 'filled_on_retest'
          pendingLimit = null
        } else if (barsWaited === 8) {
          limitOrderState = 'cancelled_stale'
          pendingLimit = null
        } else {
          limitOrderState = 'working_pending'
        }
      } else {
        const touched = c.high >= pendingLimit.touchLine - 1e-9
        if (!touched && c.low <= pendingLimit.touchLine - 1.5 * pendingLimit.oneR + 1e-9) {
          limitOrderState = 'cancelled_runaway'
          pendingLimit = null
        } else if (touched) {
          limitOrderState = 'filled_on_retest'
          pendingLimit = null
        } else if (barsWaited === 8) {
          limitOrderState = 'cancelled_stale'
          pendingLimit = null
        } else {
          limitOrderState = 'working_pending'
        }
      }
    }

    let found: Nukida123BoPatternTs | null = null
    if (pivs.length >= 4) {
      for (let i3 = pivs.length - 1; i3 >= 3; i3--) {
        const p3 = pivs[i3]
        const p2 = pivs[i3 - 1]
        const p1p = pivs[i3 - 2]
        const p1 = pivs[i3 - 3]
        if (p1.isHi && !p1p.isHi && p2.isHi && !p3.isHi) {
          const pat = validateNukida123BoGeometryTs(
            dataList,
            'long',
            p1.idx,
            p1.price,
            p1p.idx,
            p1p.price,
            p2.idx,
            p2.price,
            p3.idx,
            p3.price,
            t,
          )
          if (pat && t > 0 && dataList[t - 1].close <= pat.touchLine) {
            found = pat
            break
          }
        } else if (!p1.isHi && p1p.isHi && !p2.isHi && p3.isHi) {
          const pat = validateNukida123BoGeometryTs(
            dataList,
            'short',
            p1.idx,
            p1.price,
            p1p.idx,
            p1p.price,
            p2.idx,
            p2.price,
            p3.idx,
            p3.price,
            t,
          )
          if (pat && t > 0 && dataList[t - 1].close >= pat.touchLine) {
            found = pat
            break
          }
        }
      }
    }

    let internalFactorBits = 0
    let externalFactorBits = 0
    let roomToOppR = 0
    let winProbEst = 0
    let nested123bo = false
    let isFingerPattern = false
    let counterTrendFingerAllowed = false

    if (found) {
      nested123bo = recentBoBar !== null && t <= recentBoBar + 15
      recentBoBar = t

      const legDepth = Math.max(1e-9, Math.abs(found.p1Price - found.p1PrimePrice))
      let touchWickSweep = false
      for (let k = found.p1Idx; k < t; k++) {
        const bar = dataList[k]
        if (found.direction === 'long') {
          if (bar.high > found.touchLine + 0.25 * legDepth && bar.close <= found.touchLine) {
            touchWickSweep = true
            break
          }
        } else {
          if (bar.low < found.touchLine - 0.25 * legDepth && bar.close >= found.touchLine) {
            touchWickSweep = true
            break
          }
        }
      }
      const dirPrevSweep = found.direction === 'long' ? prevUpperBearSweep : prevLowerBullSweep
      if (touchWickSweep || dirPrevSweep) wickSweepPenalty = true

      isFingerPattern = detectNukidaFingerPatternTs(dataList, found, atr)

      if (found.peakDiffRatio12 <= 0.1) internalFactorBits |= 1 << 0
      if (found.retraceRatioP3 >= 0.5 && found.retraceRatioP3 <= 0.78) internalFactorBits |= 1 << 1
      if (t - found.p1Idx <= 28) internalFactorBits |= 1 << 2
      const body = Math.abs(c.close - c.open)
      const rng = Math.max(1e-9, c.high - c.low)
      if (body / rng >= 0.55) internalFactorBits |= 1 << 3
      if (!wickSweepPenalty) internalFactorBits |= 1 << 4
      if (nested123bo) internalFactorBits |= 1 << 5
      if (found.oneR <= 2.2 * atr) internalFactorBits |= 1 << 6

      const oppDist =
        found.direction === 'long'
          ? bearRes > c.close
            ? bearRes - c.close
            : 3.5 * found.oneR
          : c.close > bullSup
            ? c.close - bullSup
            : 3.5 * found.oneR
      roomToOppR = Math.max(0, Math.min(12, oppDist / found.oneR))

      const alignedMa50 = found.direction === 'long' ? c.close >= ma50 : c.close <= ma50
      if (alignedMa50 || isFingerPattern) externalFactorBits |= 1 << 0
      if (
        (found.direction === 'long' && actionableBuyZone) ||
        (found.direction === 'short' && actionableSellZone)
      ) {
        externalFactorBits |= 1 << 1
      }
      if (roomToOppR >= 2.0) externalFactorBits |= 1 << 2
      if (vpaSma5Confirmed) externalFactorBits |= 1 << 3
      if (Math.abs(c.close - ma50) / Math.max(1e-9, ma50) <= 0.16) externalFactorBits |= 1 << 4
      if (body <= 2.2 * atr) externalFactorBits |= 1 << 5

      const totalFactors = popcount16(internalFactorBits) + popcount16(externalFactorBits)
      const fingerBonus = isFingerPattern ? 8.0 : 0.0
      const sweepPen = wickSweepPenalty ? 8.0 : 0.0
      winProbEst = Math.max(20, Math.min(92, 32 + totalFactors * 4.2 + fingerBonus - sweepPen))
      counterTrendFingerAllowed = isFingerPattern && roomToOppR >= 2.5 && !wickSweepPenalty

      pendingLimit = {
        direction: found.direction,
        touchLine: found.touchLine,
        stopLoss: found.stopLoss,
        oneR: found.oneR,
        createdBar: t,
      }
      limitOrderState = 'working_pending'
    }

    const pendingRetestTouchLine =
      limitOrderState === 'working_pending' && pendingLimit !== null ? pendingLimit.touchLine : null
    const pendingRetestStopLoss =
      limitOrderState === 'working_pending' && pendingLimit !== null ? pendingLimit.stopLoss : null

    out[t] = {
      barIndex: t,
      active123bo: found,
      nested123bo,
      wickSweepPenalty,
      isFingerPattern,
      counterTrendFingerAllowed,
      internalFactorBits,
      externalFactorBits,
      vpaSma5Confirmed,
      roomToOppR,
      winProbEst,
      limitOrderState,
      pendingRetestTouchLine,
      pendingRetestStopLoss,
    }
  }

  return out
}

interface NukidaOverlayPt {
  touchLine?: number
  slLine?: number
  cancel15R?: number
  boSide?: 'LONG' | 'SHORT'
  p1Idx?: number
  p1Price?: number
  p1pIdx?: number
  p1pPrice?: number
  p2Idx?: number
  p2Price?: number
  p3Idx?: number
  p3Price?: number
  winProb?: number
  roomToOppR?: number
  isFingerPattern?: boolean
  counterTrendFingerAllowed?: boolean
  wickSweepPenalty?: boolean
}

export const paNukida123BoIndicator: IndicatorTemplate<NukidaOverlayPt> = {
  name: 'PA_NUKIDA_123BO',
  shortName: 'Nukida 123BO',
  series: 'price',
  calcParams: [],
  figures: [
    { key: 'touchLine', title: 'Đường Chạm 123BO: ', type: 'line', styles: () => ({ color: canvasCyanColor(), size: 1.6 }) },
    { key: 'slLine', title: 'SL Điểm 3: ', type: 'line', styles: () => ({ color: '#F23645', size: 1.2, style: 'dashed' }) },
  ],
  calc: (dataList) => {
    const engine = computePaNukida123BoTs(dataList)
    return engine.map((pt) => {
      const activeTouch = pt.pendingRetestTouchLine ?? undefined
      const activeSl = pt.pendingRetestStopLoss ?? undefined
      if (pt.active123bo) {
        const bo = pt.active123bo
        const isLong = bo.direction === 'long'
        const activeCancel = isLong ? bo.touchLine + 1.5 * bo.oneR : bo.touchLine - 1.5 * bo.oneR
        return {
          touchLine: activeTouch,
          slLine: activeSl,
          cancel15R: activeCancel,
          boSide: isLong ? 'LONG' : 'SHORT',
          p1Idx: bo.p1Idx,
          p1Price: bo.p1Price,
          p1pIdx: bo.p1PrimeIdx,
          p1pPrice: bo.p1PrimePrice,
          p2Idx: bo.p2Idx,
          p2Price: bo.p2Price,
          p3Idx: bo.p3Idx,
          p3Price: bo.p3Price,
          winProb: pt.winProbEst,
          roomToOppR: pt.roomToOppR,
          isFingerPattern: pt.isFingerPattern,
          counterTrendFingerAllowed: pt.counterTrendFingerAllowed,
          wickSweepPenalty: pt.wickSweepPenalty,
        }
      }
      return { touchLine: activeTouch, slLine: activeSl }
    })
  },
  draw: ({ ctx, chart, indicator, xAxis, yAxis }) => {
    const res = indicator.result
    const dataList = chart.getDataList()
    const range = chart.getVisibleRange()
    const warnCol = canvasWarnColor()
    const cyanCol = canvasCyanColor()
    const amberCol = canvasAmberColor()
    ctx.save()
    ctx.font = '700 10px Inter, sans-serif'
    ctx.textAlign = 'center'

    for (let i = Math.max(0, range.from); i <= Math.min(res.length - 1, range.to); i++) {
      const pt = res[i]
      if (!pt?.boSide || pt.p1Idx === undefined || pt.p1pIdx === undefined || pt.p2Idx === undefined || pt.p3Idx === undefined) {
        continue
      }
      const isLong = pt.boSide === 'LONG'
      const color = pt.isFingerPattern ? warnCol : isLong ? cyanCol : '#F23645'
      const roomTxt = typeof pt.roomToOppR === 'number' ? ` · ${pt.roomToOppR.toFixed(1)}R` : ''
      const probTxt = typeof pt.winProb === 'number' ? ` (${Math.round(pt.winProb)}%)` : ''
      const boLabel = pt.isFingerPattern
        ? `🖐 Ngón Tay ${isLong ? '↑' : '↓'}${roomTxt}${probTxt}`
        : `123BO ${isLong ? '↑' : '↓'}${roomTxt}${probTxt}`
      const pts = [
        { idx: pt.p1Idx, p: pt.p1Price!, lbl: '1' },
        { idx: pt.p1pIdx, p: pt.p1pPrice!, lbl: "1'" },
        { idx: pt.p2Idx, p: pt.p2Price!, lbl: '2' },
        { idx: pt.p3Idx, p: pt.p3Price!, lbl: '3' },
        { idx: i, p: dataList[i].close, lbl: boLabel },
      ]

      ctx.beginPath()
      ctx.strokeStyle = color
      ctx.lineWidth = pt.isFingerPattern ? 2.0 : 1.4
      pts.forEach((node, idx) => {
        const x = xAxis.convertToPixel(node.idx)
        const y = yAxis.convertToPixel(node.p)
        if (idx === 0) ctx.moveTo(x, y)
        else ctx.lineTo(x, y)
      })
      ctx.stroke()

      pts.forEach((node) => {
        const x = xAxis.convertToPixel(node.idx)
        const y = yAxis.convertToPixel(node.p)
        ctx.fillStyle = color
        ctx.fillText(node.lbl, x, isLong ? y - 8 : y + 14)
      })

      if (pt.wickSweepPenalty) {
        const x = xAxis.convertToPixel(i)
        const y = yAxis.convertToPixel(dataList[i].close)
        ctx.fillStyle = amberCol
        ctx.fillText('⚠ Quét Râu', x, isLong ? y - 20 : y + 26)
      }
    }
    ctx.restore()
    return false
  },
}

export const M2_UNIFIED_QMV_PA_INDICATORS = [
  qmvMergedVpaIndicator,
  qmvGhostMergedCandleIndicator,
  qmvZone3TouchIndicator,
  qmvSmartMoneyCycleIndicator,
  qmvRegimeRibbonDivIndicator,
  qmvBlackboxProxyV2Indicator,
  paMedioKeylevelIndicator,
  paNukida123BoIndicator,
] as const
