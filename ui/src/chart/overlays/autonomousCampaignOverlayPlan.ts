import type { KLineData } from 'klinecharts'
import type {
  AutonomousCampaignDto,
  AutonomousJournalRowDto,
  CorporateEventMarker,
} from '../../types/market'

export interface CampaignZoneOverlaySpec {
  points: Array<{ timestamp: number; value: number }>
  extendData: {
    headerText: string
    tpLabel: string
    entryLabel: string
    slLabel: string
    isProfit: boolean
    isOpen: boolean
  }
}

export interface SlRatchetLineOverlaySpec {
  points: Array<{ timestamp: number; value: number }>
  extendData: {
    stepLabels: string[]
  }
}

export interface AutonomousCampaignOverlayPlan {
  hasMidCampaignCorporateAction: boolean
  zones: CampaignZoneOverlaySpec[]
  ratchetLines: SlRatchetLineOverlaySpec[]
}

const fmtPx = (v: number): string =>
  v >= 1000
    ? `${Math.round(v).toLocaleString('en-US')}đ`
    : v.toLocaleString('en-US', { maximumFractionDigits: 2 })

export function snapBarIndexInDataList(dataList: KLineData[], tsMs: number): number {
  let lo = 0
  let hi = dataList.length - 1
  while (lo < hi) {
    const mid = (lo + hi) >> 1
    if (dataList[mid].timestamp < tsMs) {
      lo = mid + 1
    } else {
      hi = mid
    }
  }
  const candBIdx = lo > 0 ? lo - 1 : lo
  return Math.abs(dataList[candBIdx].timestamp - tsMs) <= Math.abs(dataList[lo].timestamp - tsMs)
    ? candBIdx
    : lo
}

function findFirstBarAtOrAfter(
  dataList: KLineData[],
  startIdx: number,
  endIdx: number,
  tsMs: number,
): number | null {
  for (let i = startIdx; i <= endIdx; i++) {
    if (dataList[i].timestamp >= tsMs) {
      return i
    }
  }
  return null
}

/**
 * Computes `ADJ` and `RAW` (`Unadjusted`) campaign box & SL ratchet overlay coordinates.
 * Fixes mid-campaign stock splits / cash dividends (`66/432` historical campaigns) in `RAW` mode
 * by stepping pre-GDKHQ (`entryScale`) and post-GDKHQ (`exitScale`) segments at the ex-date bar
 * instead of mixing pre-split `rawAvgEntryVnd / rawInitialSlVnd` with post-split `rawExitOrMarkPriceVnd`.
 */
export function buildAutonomousCampaignOverlayPlan(params: {
  camp: AutonomousCampaignDto
  events?: AutonomousJournalRowDto[]
  dataList: KLineData[]
  isAdj: boolean
  corpEvents?: CorporateEventMarker[]
}): AutonomousCampaignOverlayPlan {
  const { camp, events = [], dataList, isAdj, corpEvents = [] } = params
  if (dataList.length === 0) {
    return { hasMidCampaignCorporateAction: false, zones: [], ratchetLines: [] }
  }

  const entryIdx = snapBarIndexInDataList(dataList, camp.entryTimestampMs)
  const rawEndTs = camp.exitTimestampMs ?? dataList[dataList.length - 1].timestamp
  const endIdx = Math.max(
    entryIdx,
    snapBarIndexInDataList(dataList, Math.max(dataList[entryIdx].timestamp, rawEndTs)),
  )
  const entryBar = dataList[entryIdx]
  const endBar = dataList[endIdx]

  const entryScale =
    camp.adjInitialEntry > 0 ? camp.rawInitialEntryVnd / camp.adjInitialEntry : 1
  const exitScale =
    camp.adjExitOrMarkPrice > 0
      ? camp.rawExitOrMarkPriceVnd / camp.adjExitOrMarkPrice
      : entryScale

  const hasMidSplit =
    !isAdj &&
    entryScale > 0 &&
    exitScale > 0 &&
    Math.abs(exitScale / entryScale - 1) > 0.015

  const isProfit = camp.netPnlVnd >= 0
  const rText =
    camp.rMultiple !== null
      ? ` (${camp.rMultiple >= 0 ? '+' : ''}${camp.rMultiple.toFixed(2)}R)`
      : ''
  const retText = `${camp.returnPct >= 0 ? '+' : ''}${camp.returnPct.toFixed(1)}%`

  if (!hasMidSplit) {
    const initEntry = isAdj ? camp.adjInitialEntry : camp.rawInitialEntryVnd
    const avgEntry = isAdj ? camp.adjAvgEntry : camp.rawAvgEntryVnd
    const initSl = isAdj ? camp.adjInitialSl : camp.rawInitialSlVnd
    const baseTp = isAdj ? camp.adjTargetPrice : camp.rawTargetPriceVnd
    const wavePeak = isAdj
      ? camp.highestAdjSinceEntry
      : Math.max(camp.rawTargetPriceVnd, camp.highestAdjSinceEntry * entryScale)
    const zoneTopPx = Math.max(baseTp, wavePeak, avgEntry * 1.02)
    const exitOrMark = isAdj ? camp.adjExitOrMarkPrice : camp.rawExitOrMarkPriceVnd
    const modeTag = isAdj ? 'ADJ' : 'RAW'
    const exceededTp = wavePeak > baseTp * 1.005

    const zone: CampaignZoneOverlaySpec = {
      points: [
        { timestamp: entryBar.timestamp, value: avgEntry },
        { timestamp: endBar.timestamp, value: zoneTopPx },
        { timestamp: entryBar.timestamp, value: initSl },
        { timestamp: endBar.timestamp, value: exitOrMark },
        { timestamp: entryBar.timestamp, value: initEntry },
      ],
      extendData: {
        headerText: `${camp.playbook} · ${camp.pitMoneyTier} · 9B ${camp.nineBallCeilingAtEntry} · ${retText}${rText} [${modeTag}]`,
        tpLabel: exceededTp
          ? `Đỉnh sóng ${fmtPx(zoneTopPx)} · TP ${fmtPx(baseTp)}`
          : `TP ${fmtPx(baseTp)}`,
        entryLabel: `Giá vốn TB ${fmtPx(avgEntry)}`,
        slLabel: `SL đầu ${fmtPx(initSl)}`,
        isProfit,
        isOpen: camp.isOpen,
      },
    }

    const ratchetLines: SlRatchetLineOverlaySpec[] = []
    if (camp.slRatchetPoints.length > 0) {
      const slPts: Array<{ timestamp: number; value: number }> = []
      const stepLabels: string[] = []
      for (const sp of camp.slRatchetPoints) {
        const b = dataList[snapBarIndexInDataList(dataList, sp.timestampMs)]
        const val = isAdj ? sp.adjStopLoss : sp.rawStopLossVnd
        if (val <= 0) continue
        slPts.push({ timestamp: b.timestamp, value: val })
        stepLabels.push(sp.label)
      }
      if (slPts.length > 0) {
        const lastPt = slPts[slPts.length - 1]
        if (endBar.timestamp > lastPt.timestamp) {
          slPts.push({ timestamp: endBar.timestamp, value: lastPt.value })
          stepLabels.push('')
        }
        if (slPts.length >= 2) {
          ratchetLines.push({ points: slPts, extendData: { stepLabels } })
        }
      }
    }

    return { hasMidCampaignCorporateAction: false, zones: [zone], ratchetLines }
  }

  // Locate all corporate-action ex-bars (`M >= 1` splits / dividends) inside `(entryIdx, endIdx]`:
  interface ExBarStep {
    barIdx: number
    factor: number | null // `adj_close / raw_close` step factor (`scale_after = scale_before / factor`)
  }
  const exStepsByBar = new Map<number, number | null>()

  // 1) Prefer explicit corporate event markers (`split` / `dividend`) within `(entryBar.ts, endBar.ts]`
  const getEvTs = (e: CorporateEventMarker) => e.timestampMs ?? e.timestamp_ms ?? 0
  const sortedCorpEvs = [...corpEvents]
    .filter((e) => {
      const ts = getEvTs(e)
      return ts > entryBar.timestamp && ts <= endBar.timestamp
    })
    .sort((a, b) => getEvTs(a) - getEvTs(b))

  for (const ev of sortedCorpEvs) {
    const bIdx = findFirstBarAtOrAfter(dataList, entryIdx + 1, endIdx, getEvTs(ev))
    if (bIdx !== null && bIdx > entryIdx && bIdx <= endIdx) {
      const evFactor =
        typeof ev.factor === 'number' && Number.isFinite(ev.factor) && ev.factor > 0.05
          ? ev.factor
          : null
      const prevF = exStepsByBar.get(bIdx)
      if (prevF === undefined) {
        exStepsByBar.set(bIdx, evFactor)
      } else if (prevF !== null && evFactor !== null) {
        exStepsByBar.set(bIdx, prevF * evFactor)
      }
    }
  }

  // 2) Fallback when `corpEvents` has not resolved or is empty: scan RAW candles for overnight ex-date price step
  //    matching `exitScale / entryScale` (supporting both large stock splits AND `1.5%..8.5%` cash dividends)
  if (exStepsByBar.size === 0 && endIdx > entryIdx) {
    const expectedRatio = exitScale / entryScale
    let bestIdx: number | null = null
    let bestDiff = Number.POSITIVE_INFINITY
    for (let k = entryIdx + 1; k <= endIdx; k++) {
      const prevClose = dataList[k - 1].close
      const curOpen = dataList[k].open > 0 ? dataList[k].open : dataList[k].close
      if (prevClose <= 0 || curOpen <= 0) continue
      const stepRatio = curOpen / prevClose
      if (expectedRatio < 0.985 && stepRatio < 0.915) {
        const diff = Math.abs(stepRatio - expectedRatio)
        if (diff < bestDiff) {
          bestDiff = diff
          bestIdx = k
        }
      } else if (expectedRatio > 1.015 && stepRatio > 1.085) {
        const diff = Math.abs(stepRatio - expectedRatio)
        if (diff < bestDiff) {
          bestDiff = diff
          bestIdx = k
        }
      }
    }
    // Cash-dividend fallback (`1.5%..8.5%` ex-dividend adjustment where `curOpen / prevClose` tracks `expectedRatio`)
    if (bestIdx === null && expectedRatio < 0.985) {
      for (let k = entryIdx + 1; k <= endIdx; k++) {
        const prevClose = dataList[k - 1].close
        const curOpen = dataList[k].open > 0 ? dataList[k].open : dataList[k].close
        if (prevClose <= 0 || curOpen <= 0) continue
        const stepRatio = curOpen / prevClose
        const diff = Math.abs(stepRatio - expectedRatio)
        if (stepRatio < 0.992 && diff <= 0.035 && diff < bestDiff) {
          bestDiff = diff
          bestIdx = k
        }
      }
    }
    if (bestIdx !== null) {
      exStepsByBar.set(bestIdx, null)
    }
  }

  // 3) Fallback: check campaign journal events where `raw / adj` diverges from `entryScale`
  if (exStepsByBar.size === 0 && endIdx > entryIdx) {
    for (const ev of events) {
      if (ev.adjExecPrice > 0 && ev.rawExecPriceVnd > 0) {
        const sc = ev.rawExecPriceVnd / ev.adjExecPrice
        if (Math.abs(sc / entryScale - 1) > 0.015) {
          const idx = snapBarIndexInDataList(dataList, ev.timestampMs)
          if (idx > entryIdx && idx <= endIdx) {
            exStepsByBar.set(idx, entryScale / sc)
            break
          }
        }
      }
    }
  }

  const buildScaledZone = (
    segStartBar: KLineData,
    segEndBar: KLineData,
    scale: number,
    markVal: number,
    segPeakRaw: number,
    tagSuffix: string,
  ): CampaignZoneOverlaySpec => {
    const initEntry = camp.adjInitialEntry * scale
    const avgEntry = camp.adjAvgEntry * scale
    const initSl = camp.adjInitialSl * scale
    const baseTp = camp.adjTargetPrice * scale
    const wavePeak = Math.max(baseTp, segPeakRaw)
    const zoneTopPx = Math.max(baseTp, wavePeak, avgEntry * 1.02)
    const exceededTp = wavePeak > baseTp * 1.005
    return {
      points: [
        { timestamp: segStartBar.timestamp, value: avgEntry },
        { timestamp: segEndBar.timestamp, value: zoneTopPx },
        { timestamp: segStartBar.timestamp, value: initSl },
        { timestamp: segEndBar.timestamp, value: markVal },
        { timestamp: segStartBar.timestamp, value: initEntry },
      ],
      extendData: {
        headerText: `${camp.playbook} · ${camp.pitMoneyTier} · 9B ${camp.nineBallCeilingAtEntry} · ${retText}${rText} [${tagSuffix}]`,
        tpLabel: exceededTp
          ? `Đỉnh sóng ${fmtPx(zoneTopPx)} · TP ${fmtPx(baseTp)}`
          : `TP ${fmtPx(baseTp)}`,
        entryLabel: `Giá vốn TB ${fmtPx(avgEntry)}`,
        slLabel: `SL đầu ${fmtPx(initSl)}`,
        isProfit,
        isOpen: camp.isOpen,
      },
    }
  }

  const orderedSteps: ExBarStep[] = [...exStepsByBar.entries()]
    .sort((a, b) => a[0] - b[0])
    .map(([barIdx, factor]) => ({ barIdx, factor }))

  if (orderedSteps.length > 0) {
    const m = orderedSteps.length
    // Compute `M + 1` per-segment scales `[scale_0, scale_1, ..., scale_M]` anchored at `entryScale` -> `exitScale`
    const rawScales: number[] = [entryScale]
    let allFactorsKnown = true
    for (let j = 0; j < m; j++) {
      const step = orderedSteps[j]
      const prevSc = rawScales[j]
      if (step.factor !== null && step.factor > 0.05) {
        rawScales.push(prevSc / step.factor)
      } else {
        allFactorsKnown = false
        const prevClose = dataList[step.barIdx - 1].close
        const curOpen =
          dataList[step.barIdx].open > 0 ? dataList[step.barIdx].open : dataList[step.barIdx].close
        const stepRatio = prevClose > 0 && curOpen > 0 ? curOpen / prevClose : 1
        rawScales.push(prevSc * stepRatio)
      }
    }
    const segScales: number[] = new Array(m + 1)
    segScales[0] = entryScale
    segScales[m] = exitScale
    const terminalEst = rawScales[m]
    const driftFactor =
      terminalEst > 0 && Number.isFinite(terminalEst) ? exitScale / terminalEst : 1
    for (let j = 1; j < m; j++) {
      if (allFactorsKnown || (rawScales[j] > 0 && Number.isFinite(rawScales[j]))) {
        segScales[j] = rawScales[j] * Math.pow(driftFactor, j / m)
      } else {
        segScales[j] = entryScale * Math.pow(exitScale / entryScale, j / m)
      }
    }

    const zones: CampaignZoneOverlaySpec[] = []
    const ratchetLines: SlRatchetLineOverlaySpec[] = []
    let runningAdjSl = camp.adjInitialSl

    const snappedRatchets = camp.slRatchetPoints
      .filter((sp) => sp.adjStopLoss > 0)
      .map((sp) => ({
        sp,
        bIdx: snapBarIndexInDataList(dataList, sp.timestampMs),
      }))

    for (let j = 0; j <= m; j++) {
      const segStartIdx = j === 0 ? entryIdx : orderedSteps[j - 1].barIdx
      const segEndIdx = j < m ? orderedSteps[j].barIdx - 1 : endIdx
      const segStartBar = dataList[segStartIdx]
      const segEndBar = dataList[segEndIdx]
      const sc = segScales[j]

      let segMaxHigh = j === m ? camp.highestAdjSinceEntry * exitScale : 0
      for (let i = segStartIdx; i <= segEndIdx; i++) {
        segMaxHigh = Math.max(segMaxHigh, dataList[i].high)
      }
      const segMarkVal = j === m ? camp.rawExitOrMarkPriceVnd : segEndBar.close
      const tagSuffix =
        m === 1
          ? j === 0
            ? 'RAW · Trước GDKHQ'
            : 'RAW · Sau GDKHQ'
          : j === 0
            ? 'RAW · Trước GDKHQ #1'
            : `RAW · Sau GDKHQ #${j}`

      if (segEndBar.timestamp > segStartBar.timestamp || (zones.length === 0 && j === m)) {
        zones.push(
          buildScaledZone(segStartBar, segEndBar, sc, segMarkVal, segMaxHigh, tagSuffix),
        )
      }

      if (snappedRatchets.length > 0) {
        const segPts: Array<{ timestamp: number; value: number }> = []
        const segLabels: string[] = []
        const inSeg = snappedRatchets.filter(({ bIdx }) =>
          j === 0 ? bIdx <= segEndIdx : j === m ? bIdx >= segStartIdx : bIdx >= segStartIdx && bIdx <= segEndIdx,
        )
        for (const { sp, bIdx } of inSeg) {
          const b = dataList[bIdx]
          if (j > 0 && segPts.length === 0 && b.timestamp > segStartBar.timestamp) {
            segPts.push({
              timestamp: segStartBar.timestamp,
              value: runningAdjSl * sc,
            })
            segLabels.push(m === 1 ? 'Quy đổi SL sau GDKHQ' : `Quy đổi SL sau GDKHQ #${j}`)
          }
          runningAdjSl = sp.adjStopLoss
          segPts.push({ timestamp: b.timestamp, value: sp.adjStopLoss * sc })
          segLabels.push(sp.label)
        }
        if (j > 0 && segPts.length === 0) {
          segPts.push(
            { timestamp: segStartBar.timestamp, value: runningAdjSl * sc },
            { timestamp: segEndBar.timestamp, value: runningAdjSl * sc },
          )
          segLabels.push(m === 1 ? 'Quy đổi SL sau GDKHQ' : `Quy đổi SL sau GDKHQ #${j}`, '')
        } else if (segPts.length > 0 && segEndBar.timestamp > segPts[segPts.length - 1].timestamp) {
          segPts.push({
            timestamp: segEndBar.timestamp,
            value: segPts[segPts.length - 1].value,
          })
          segLabels.push('')
        }
        if (segPts.length >= 2 && segEndBar.timestamp > segStartBar.timestamp) {
          ratchetLines.push({ points: segPts, extendData: { stepLabels: segLabels } })
        }
      }
    }

    return {
      hasMidCampaignCorporateAction: true,
      zones,
      ratchetLines,
    }
  }

  // Single-segment fallback when ex-date cannot be isolated to an interior bar:
  // normalize all coordinates consistently to `exitScale` so RAW box never inverts!
  const normZone = buildScaledZone(
    entryBar,
    endBar,
    exitScale,
    camp.rawExitOrMarkPriceVnd,
    camp.highestAdjSinceEntry * exitScale,
    'RAW · Quy đổi GDKHQ',
  )
  const ratchetLines: SlRatchetLineOverlaySpec[] = []
  if (camp.slRatchetPoints.length > 0) {
    const pts: Array<{ timestamp: number; value: number }> = []
    const labels: string[] = []
    for (const sp of camp.slRatchetPoints) {
      if (sp.adjStopLoss <= 0) continue
      const b = dataList[snapBarIndexInDataList(dataList, sp.timestampMs)]
      pts.push({ timestamp: b.timestamp, value: sp.adjStopLoss * exitScale })
      labels.push(sp.label)
    }
    if (pts.length > 0 && endBar.timestamp > pts[pts.length - 1].timestamp) {
      pts.push({ timestamp: endBar.timestamp, value: pts[pts.length - 1].value })
      labels.push('')
    }
    if (pts.length >= 2) {
      ratchetLines.push({ points: pts, extendData: { stepLabels: labels } })
    }
  }

  return {
    hasMidCampaignCorporateAction: true,
    zones: [normZone],
    ratchetLines,
  }
}
