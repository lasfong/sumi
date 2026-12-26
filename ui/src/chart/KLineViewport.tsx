import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'
import {
  ArrowDown,
  ArrowUp,
  ChevronDown,
  ChevronUp,
  Maximize2,
  Minimize2,
  Pencil,
  Pin,
  X,
} from 'lucide-react'
import { dispose, init } from 'klinecharts'
import type {
  Chart,
  Indicator,
  IndicatorTooltipData,
  KLineData,
  Overlay,
  OverlayEvent,
} from 'klinecharts'
import * as api from '../api/tauri'
import type {
  ChartPaneConfig,
  CompanionRoutineStatusDto,
  CorporateEventMarker,
  GridLayoutKind,
  IntervalKey,
  MarketSlotGearboxSnapshotDto,
  PriceAlertRecord,
  RealHoldingShieldItemDto,
  SavedDrawingRecord,
  SymbolPlanNoteStance,
  SymbolPlanNoteV1,
  TopDownSymbolContextDto,
  VnBandLevels,
  WeeklyScenarioPlanV1,
} from '../types/market'
import {
  resolveSymbolPlanNote,
  useWorkspaceStore,
  type TimezoneMode,
} from '../store/workspaceStore'
import { crosshairBus, timeRangeBus } from './crosshairBus'
import { emitLiveBarPulse } from './liveBarPulseBus'
import { drawingSyncBus } from './drawingSyncBus'
import { toHeikinAshi } from './heikinAshi'
import { formatBarCountdown, intervalToKLinePeriod } from './periods'
import { buildIndicatorTooltipFeatures, buildSuperchartsStyles } from './themes'
import {
  clearAfcForecastCache,
  hasVnindexBenchmarkBars,
  setVnindexBenchmarkBars,
} from './indicators/customIndicators'
import { COMPARE_COLORS, setCompareSeriesCache } from './indicators/fundamentalIndicators'
import { ensureQmvFallbackSlotGearbox, setQmvRealSeriesCache } from './indicators/qmvRealIndicators'
import {
  isCustomRegisteredIndicatorName,
  registerAllCustomIndicators,
} from './indicators/registerAll'
import { buildAutonomousCampaignOverlayPlan } from './overlays/autonomousCampaignOverlayPlan'
import { registerAllCustomOverlays } from './overlays/registerAll'
import {
  clearChartAdjKeepOutRightPx,
  getChartAdjKeepOutRightPx,
  setChartAdjKeepOutRightPx,
} from './overlays/tradingViewOverlays'
import {
  FloatingDrawingToolbar,
  type DrawingLineStyleKind,
  type SelectedDrawingState,
} from '../components/FloatingDrawingToolbar'
import { ChartContextMenu, type ChartContextMenuState } from '../components/ChartContextMenu'
import { formatShortcut } from '../utils/platform'
import {
  computeVnSessionBreaks,
  formatMistakeChipVi,
  formatPlanPriceLabel,
  isBlindDrillMoneyContext,
  isDrawingVisibleOnInterval,
  isSyntheticFormulaTicker,
  isVietnamTicker,
  isVn30FuturesTicker,
  resolveEffectiveShowVnBands,
  shouldShowDailyVnPriceBands,
  snapPriceToVenueTick,
} from '../utils/vnMarket'

export { resolveEffectiveShowVnBands, shouldShowDailyVnPriceBands }

export const BLIND_DOJO_SUPPRESSED_SUBPANE_INDICATORS: ReadonlySet<string> = new Set([
  'QMV_ACTIVE_MONEY',
  'QMV_FOREIGN_FLOW',
  'QMV_STOCK_BB',
  'FIN_PE',
  'FIN_PB',
  'FIN_ROE',
  'FIN_EPS_YOY',
])

export interface SubPaneBudgetEntry {
  collapsed: boolean
  autoCollapsed?: boolean
  heightPx: number
  minHeightPx: number
}

/**
 * Pure Proportional Sub-Pane Height Budget Solver (`Zero-0px-Candle-Crush` & `Zero-Zombie-Subpane` Law):
 * 1. Guarantees `candle_pane` retains `>= 150px` (`>= 180px` in `isMultiPane` cells when space permits).
 * 2. Guarantees every open (`collapsed: false`) sub-pane is `>= 52px` tall (`50px` in `isMultiPane`) —
 *    never rendering `18..38px` half-sliced sub-panes with clipped titles or Y-axis badges!
 * 3. Auto-collapses excess lower-priority sub-panes cleanly to `22px` minimized title strips (`autoCollapsed: true`),
 *    prioritizing `preferredOpenSpecId` (user-focused `[⌃]` sub-pane) followed by top-to-bottom order.
 */
export function computeSubPaneHeightBudget(params: {
  containerHeight: number
  isMultiPane: boolean
  preferredOpenSpecId?: string | null
  subSpecs: ReadonlyArray<{
    id: string
    visible: boolean
    collapsed?: boolean
    paneHeightPx?: number
  }>
}): {
  minCandleHeightPx: number
  estimatedCandleHeightPx: number
  openSlotsCount: number
  heightsBySpecId: Map<string, SubPaneBudgetEntry>
} {
  const { containerHeight, isMultiPane, preferredOpenSpecId = null, subSpecs } = params
  const heightsBySpecId = new Map<string, SubPaneBudgetEntry>()
  const explicitCollapsedSpecs = subSpecs.filter((s) => Boolean(s.collapsed) || s.visible === false)
  const candidateOpenSpecs = subSpecs.filter((s) => !s.collapsed && s.visible !== false)
  const separatorOverhead = subSpecs.length
  const minOpenPanePx = isMultiPane ? 50 : 52

  for (const s of explicitCollapsedSpecs) {
    heightsBySpecId.set(s.id, {
      collapsed: true,
      autoCollapsed: false,
      heightPx: 22,
      minHeightPx: 22,
    })
  }

  const rawNetAvailAfterExplicit =
    Math.floor(containerHeight) - 26 - separatorOverhead - explicitCollapsedSpecs.length * 22
  const baseAvailForRatio = Math.max(180, rawNetAvailAfterExplicit)
  const targetMinCandle = isMultiPane
    ? Math.max(180, Math.floor(baseAvailForRatio * 0.58))
    : Math.max(150, Math.floor(baseAvailForRatio * 0.52))
  // Ensure `minCandleHeightPx` never forces negative budget when all sub-panes collapse to `22px`
  const maxPossibleCandleWhenAll22 = Math.max(
    150,
    rawNetAvailAfterExplicit - candidateOpenSpecs.length * 22,
  )
  const minCandleHeightPx = isMultiPane
    ? Math.min(targetMinCandle, maxPossibleCandleWhenAll22)
    : targetMinCandle

  const totalSubBudget = Math.max(0, baseAvailForRatio - minCandleHeightPx)

  // Determine maximum count `openK` (`0..candidateOpenSpecs.length`) that fits at `>= minOpenPanePx` each
  // while the remaining `(candidateOpenSpecs.length - openK)` auto-collapse to `22px` strips!
  let openK = candidateOpenSpecs.length
  while (openK > 0) {
    const autoCollapsedCount = candidateOpenSpecs.length - openK
    const minRequired = openK * minOpenPanePx + autoCollapsedCount * 22
    if (minRequired <= totalSubBudget) {
      break
    }
    openK -= 1
  }

  // Select which `openK` candidate specs remain open (`preferredOpenSpecId` promoted first, then top-down)
  const chosenOpenIds = new Set<string>()
  if (openK > 0) {
    if (
      preferredOpenSpecId &&
      candidateOpenSpecs.some((s) => s.id === preferredOpenSpecId)
    ) {
      chosenOpenIds.add(preferredOpenSpecId)
    }
    for (const s of candidateOpenSpecs) {
      if (chosenOpenIds.size >= openK) break
      chosenOpenIds.add(s.id)
    }
  }

  const activeOpenSpecs: typeof candidateOpenSpecs = []
  let autoCollapsedTotalPx = 0
  for (const s of candidateOpenSpecs) {
    if (chosenOpenIds.has(s.id)) {
      activeOpenSpecs.push(s)
    } else {
      heightsBySpecId.set(s.id, {
        collapsed: true,
        autoCollapsed: true,
        heightPx: 22,
        minHeightPx: 22,
      })
      autoCollapsedTotalPx += 22
    }
  }

  let totalNormalPx = 0
  if (activeOpenSpecs.length > 0) {
    const openSubBudget = Math.max(
      activeOpenSpecs.length * minOpenPanePx,
      totalSubBudget - autoCollapsedTotalPx,
    )
    const defaultH = isMultiPane ? 56 : 84
    const rawHeights = activeOpenSpecs.map((s) =>
      typeof s.paneHeightPx === 'number' &&
      Number.isFinite(s.paneHeightPx) &&
      s.paneHeightPx >= minOpenPanePx
        ? Math.round(s.paneHeightPx)
        : defaultH,
    )
    const sumRaw = rawHeights.reduce((acc, h) => acc + h, 0)
    const scale = sumRaw > openSubBudget ? openSubBudget / Math.max(1, sumRaw) : 1
    const resolved = rawHeights.map((rawH) =>
      sumRaw > openSubBudget
        ? Math.max(minOpenPanePx, Math.floor(rawH * scale))
        : Math.max(minOpenPanePx, rawH),
    )
    let curSum = resolved.reduce((acc, h) => acc + h, 0)
    while (curSum > openSubBudget) {
      let maxIdx = -1
      let maxVal = minOpenPanePx
      for (let i = 0; i < resolved.length; i++) {
        if (resolved[i]! > maxVal) {
          maxVal = resolved[i]!
          maxIdx = i
        }
      }
      if (maxIdx < 0) break
      resolved[maxIdx]! -= 1
      curSum -= 1
    }
    totalNormalPx = curSum
    activeOpenSpecs.forEach((s, idx) => {
      const resolvedH = resolved[idx]!
      heightsBySpecId.set(s.id, {
        collapsed: false,
        autoCollapsed: false,
        heightPx: resolvedH,
        minHeightPx: Math.min(minOpenPanePx, resolvedH),
      })
    })
  }

  const estimatedCandleHeightPx = Math.max(
    0,
    rawNetAvailAfterExplicit - autoCollapsedTotalPx - totalNormalPx,
  )

  return {
    minCandleHeightPx,
    estimatedCandleHeightPx,
    openSlotsCount: activeOpenSpecs.length,
    heightsBySpecId,
  }
}

export function deriveFailClosedFallbackSlotGearbox(
  routineStatus: CompanionRoutineStatusDto | null | undefined,
  topDownContext: TopDownSymbolContextDto | null | undefined,
): MarketSlotGearboxSnapshotDto {
  const weeklyPlan = topDownContext?.activeWeeklyScenarioPlan ?? null
  const activeBranch = weeklyPlan?.scenarios?.find(
    (b) => b.scenario_code === weeklyPlan.active_scenario_code,
  )
  const branchSlots = activeBranch?.max_slots
  let maxSlots = 0
  if (routineStatus?.urgentOverrideActive || routineStatus?.guardChangeAlert) {
    maxSlots = 0
  } else {
    const code = (routineStatus?.nineBallCeilingCode ?? '').trim()
    let routineSlots: number | null = null
    if (code === '3/3') routineSlots = 6
    else if (code === '2/3') routineSlots = 4
    else if (code === '1/3') routineSlots = 2
    else if (code === '0/3') routineSlots = 0

    const validBranchSlots =
      typeof branchSlots === 'number' && Number.isFinite(branchSlots)
        ? Math.max(0, Math.min(6, Math.round(branchSlots)))
        : null

    if (routineSlots !== null && validBranchSlots !== null) {
      maxSlots = Math.min(routineSlots, validBranchSlots)
    } else if (routineSlots !== null) {
      maxSlots = routineSlots
    } else if (validBranchSlots !== null) {
      maxSlots = validBranchSlots
    } else {
      maxSlots = 0
    }
  }
  return {
    maxSlots,
    slotNavPct: 12.5,
    maxEquityExposurePct: maxSlots * 12.5,
    vniAboveSma20: maxSlots >= 4,
    vniAboveSma50: maxSlots >= 2,
    vnindexRv20Pct: null,
    pitBreadthAboveSma50Pct: null,
    breadthIsEstimated: true,
  }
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

function planNoteStanceShortVi(stance: SymbolPlanNoteStance): string {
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
  alerts: ReadonlyArray<Pick<PriceAlertRecord, 'id' | 'ticker' | 'alertKind' | 'targetPrice' | 'status'>>,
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

  const k = isAdj && splitFactorK && Number.isFinite(splitFactorK) && splitFactorK > 0 ? splitFactorK : 1
  const fmtPx = (v: number) => `${Math.round(v).toLocaleString('en-US')}đ`
  const out: WeeklyScenarioOverlaySpec[] = []

  // 1. 2nd-Touch Buy Zone (`second_touch_buy_low_vnd .. second_touch_buy_high_vnd`, 1/3 tranche)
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
          label: `🎯 KH ${plan.week_id} · Mua Chạm 2 (${focus.tranche_fraction_label}): ${fmtPx(focus.second_touch_buy_low_vnd)}–${fmtPx(focus.second_touch_buy_high_vnd)}`,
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
          label: `🎯 KH ${plan.week_id} · Mua Chạm 2 (${focus.tranche_fraction_label}): ${fmtPx(focus.second_touch_buy_low_vnd)}`,
          color: '#089981',
          dashed: false,
        },
      })
    }
  }

  // 2. Weekly Plan Stop-Loss (`stop_loss_vnd`)
  if (focus.stop_loss_vnd && focus.stop_loss_vnd > 0) {
    out.push({
      name: 'brokerOrderLine',
      groupId: 'weekly_scenario_plan_overlay',
      paneId: 'candle_pane',
      lock: true,
      points: [{ value: focus.stop_loss_vnd * k }],
      extendData: {
        label: `🛡️ KH ${plan.week_id} · SL Kịch bản (${fmtPx(focus.stop_loss_vnd)})`,
        color: '#F23645',
        dashed: true,
      },
    })
  }

  // 3. -1/3 Haircut Profit Target (`haircut_tp_minus_one_third_vnd` vs `raw_consensus_tp_vnd`)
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
          label: `🏁 KH ${plan.week_id} · Chốt lời (-1/3): ${fmtPx(tpHaircut)} (gốc ${fmtPx(focus.raw_consensus_tp_vnd)})`,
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
          label: `🏁 KH ${plan.week_id} · Chốt lời (-1/3): ${fmtPx(tpHaircut)}`,
          color: '#2962FF',
          dashed: false,
        },
      })
    }
  }

  // 4. Rebalancing T+0 Resistance (`rebalance_t0_sell_resist_vnd` when active in Sideway Box)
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
        label: `🔄 KH ${plan.week_id} · Bán trả T+0 (${fmtPx(focus.rebalance_t0_sell_resist_vnd)})`,
        color: '#FF9800',
        dashed: true,
      },
    })
  }

  return out
}

interface KLineViewportProps {
  pane: ChartPaneConfig
  isActive: boolean
  isMultiPane: boolean
  gridLayout: GridLayoutKind
  onActivate: () => void
}

type UndoEntry =
  | { kind: 'created'; record: SavedDrawingRecord }
  | { kind: 'deleted'; record: SavedDrawingRecord }
  | { kind: 'modified'; before: SavedDrawingRecord; after: SavedDrawingRecord }

function resolveEffectiveTimezone(
  mode: TimezoneMode,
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

const MULTI_PANE_INTERVALS: IntervalKey[] = ['15m', '1h', '4h', '1D', '1W']

function guessPrecision(ticker: string): { pricePrecision: number; volumePrecision: number } {
  const upper = ticker.toUpperCase()
  const cachedQuote = useWorkspaceStore.getState().quotesMap[upper]
  if (cachedQuote && Number.isFinite(cachedQuote.pricePrecision)) {
    const isCrypto = upper.startsWith('BINANCE:') || upper.startsWith('OKX:') || upper.startsWith('BYBIT:')
    return { pricePrecision: cachedQuote.pricePrecision, volumePrecision: isCrypto ? 4 : 0 }
  }
  if (upper.startsWith('HOSE:VNINDEX') || upper.startsWith('HOSE:VN30') || upper.startsWith('HNX:HNX')) {
    return { pricePrecision: 2, volumePrecision: 0 }
  }
  if (upper.includes('VN30F')) {
    return { pricePrecision: 1, volumePrecision: 0 }
  }
  if (upper.startsWith('HOSE:') || upper.startsWith('HNX:') || upper.startsWith('UPCOM:') || upper.endsWith('USDVND')) {
    return { pricePrecision: 0, volumePrecision: 0 }
  }
  if (/(EURUSD|GBPUSD|AUDUSD|NZDUSD|USDCAD|USDCHF)/.test(upper)) {
    return { pricePrecision: 5, volumePrecision: 0 }
  }
  if (/(XRP|ADA|DOGE|TRX|SEI|ARB)/.test(upper)) {
    return { pricePrecision: 4, volumePrecision: 4 }
  }
  if (upper.startsWith('BINANCE:') || upper.startsWith('OKX:') || upper.startsWith('BYBIT:')) {
    return { pricePrecision: 2, volumePrecision: 4 }
  }
  return { pricePrecision: 2, volumePrecision: 0 }
}

function overlayToRecord(ov: Overlay, ticker: string): SavedDrawingRecord {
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
    styles: (ov.styles as Record<string, unknown> | null) ?? null,
    extendData: ov.extendData ?? null,
    lock: ov.lock,
    visible: ov.visible,
    mode: ov.mode,
    updatedAtMs: Date.now(),
  }
}

function extractSelectedState(ov: Overlay): SelectedDrawingState {
  const styles = (ov.styles ?? {}) as {
    line?: { color?: string; size?: number; style?: string; dashedValue?: number[] }
    rect?: { borderColor?: string; borderSize?: number; borderStyle?: string; borderDashedValue?: number[] }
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
      : ov.extendData && typeof ov.extendData === 'object' && typeof (ov.extendData as Record<string, unknown>).text === 'string'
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

function buildDrawingStylesPatch(
  color: string,
  size: number,
  lineStyle: DrawingLineStyleKind,
): Record<string, unknown> {
  const klineStyle = lineStyle === 'solid' ? 'solid' : 'dashed'
  const dashedValue = lineStyle === 'dotted' ? [2, 3] : [6, 4]
  // Soft translucent fill matching the chosen stroke color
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

function hexToRgba(hex: string, alpha: number): string {
  const clean = hex.replace('#', '')
  if (clean.length !== 6) return `rgba(41, 98, 255, ${alpha})`
  const r = parseInt(clean.slice(0, 2), 16)
  const g = parseInt(clean.slice(2, 4), 16)
  const b = parseInt(clean.slice(4, 6), 16)
  if (Number.isNaN(r) || Number.isNaN(g) || Number.isNaN(b)) return `rgba(41, 98, 255, ${alpha})`
  return `rgba(${r}, ${g}, ${b}, ${alpha})`
}

function formatScissorDate(ts: number, interval: IntervalKey): string {
  const d = new Date(ts)
  if (['1D', '1W', '1M'].includes(interval)) {
    return d.toLocaleDateString('vi-VN', { year: 'numeric', month: '2-digit', day: '2-digit' })
  }
  return d.toLocaleString('vi-VN', {
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
  })
}

export const KLineViewport: React.FC<KLineViewportProps> = ({
  pane,
  isActive,
  isMultiPane,
  gridLayout,
  onActivate,
}) => {
  const rootRef = useRef<HTMLDivElement | null>(null)
  const containerRef = useRef<HTMLDivElement | null>(null)
  const chartRef = useRef<Chart | null>(null)
  const paneRef = useRef<ChartPaneConfig>(pane)
  paneRef.current = pane

  const isActiveRef = useRef(isActive)
  isActiveRef.current = isActive

  // Scissor Curtain DOM refs (zero React re-renders during 120Hz mouse sweeping!)
  const curtainLineRef = useRef<HTMLDivElement | null>(null)
  const curtainMaskRef = useRef<HTMLDivElement | null>(null)
  const curtainBadgeRef = useRef<HTMLDivElement | null>(null)
  const curtainHoverTsRef = useRef<number | null>(null)

  const subscribeCallbackRef = useRef<((data: KLineData) => void) | null>(null)
  // Track previous CLOSED HA bar separately from the currently forming HA bar so intra-bar ticks
  // never drift `HA_Open` (`BUG-015`).
  const prevClosedHaBarRef = useRef<{ timestamp: number; open: number; close: number } | undefined>(undefined)
  const currentHaBarRef = useRef<{ timestamp: number; open: number; close: number } | undefined>(undefined)
  const appliedPaneRef = useRef<{ ticker: string; interval: string; adjustment: string }>({
    ticker: pane.ticker,
    interval: pane.interval,
    adjustment: pane.adjustment ?? 'splits',
  })
  const symbolTimezoneRef = useRef<string | null>(null)
  const precisionSyncedTickerRef = useRef<string | null>(null)
  const createdIndicatorIdsRef = useRef<Map<string, { klineId: string; paneId: string; signature: string }>>(
    new Map(),
  )
  const inProgressDrawingIdRef = useRef<string | null>(null)
  const dragBeforeRef = useRef<Map<string, SavedDrawingRecord>>(new Map())
  const undoStackRef = useRef<UndoEntry[]>([])
  const redoStackRef = useRef<UndoEntry[]>([])
  const historyLimitRef = useRef<number>(1000)
  const pendingScrollTsRef = useRef<number | null>(null)

  const [vnBand, setVnBand] = useState<VnBandLevels | null>(null)
  const [corpEventsState, setCorpEventsState] = useState<{
    ticker: string
    events: CorporateEventMarker[]
  }>({ ticker: '', events: [] })
  const corpEvents = corpEventsState.ticker === pane.ticker ? corpEventsState.events : []
  const [activeCorpEvent, setActiveCorpEvent] = useState<CorporateEventMarker | null>(null)
  const [dataSourceBadge, setDataSourceBadge] = useState<string>('')
  const [quickRuler, setQuickRuler] = useState<{
    p1: { x: number; y: number; price: number; ts: number; idx: number }
    p2: { x: number; y: number; price: number; ts: number; idx: number } | null
  } | null>(null)
  const maximizedSlotId = useWorkspaceStore((s) => s.maximizedSlotId)
  const toggleMaximizeSlot = useWorkspaceStore((s) => s.toggleMaximizeSlot)
  const [loading, setLoading] = useState<boolean>(false)
  const [loadedBarState, setLoadedBarState] = useState<{ key: string; count: number } | null>(null)
  const [candlePaneAnchor, setCandlePaneAnchor] = useState<{
    mainBottomPx: number
    candleHeightPx: number
    yAxisWidthPx: number
  }>({ mainBottomPx: 0, candleHeightPx: 0, yAxisWidthPx: 56 })
  const [subPaneBars, setSubPaneBars] = useState<
    Array<{
      specId: string
      paneId: string
      name: string
      topPx: number
      heightPx: number
      rightPx: number
      collapsed: boolean
      autoCollapsed: boolean
      isMaximized: boolean
      canMoveUp: boolean
      canMoveDown: boolean
    }>
  >([])
  const [containerHeightPx, setContainerHeightPx] = useState<number>(480)
  const adjBarRef = useRef<HTMLDivElement | null>(null)
  const paneDragSaveTimerRef = useRef<number | null>(null)
  const [dataReadyNonce, setDataReadyNonce] = useState<number>(0)
  const [selectedDrawing, setSelectedDrawing] = useState<SelectedDrawingState | null>(null)
  const [contextMenu, setContextMenu] = useState<ChartContextMenuState | null>(null)

  const theme = useWorkspaceStore((s) => s.theme)
  const proZenMode = useWorkspaceStore((s) => s.proZenMode)
  const toggleZenChartMode = useWorkspaceStore((s) => s.toggleZenChartMode)
  const activeSlotId = useWorkspaceStore((s) => s.activeSlotId)
  const alerts = useWorkspaceStore((s) => s.alerts)
  const companionRoutineStatus = useWorkspaceStore((s) => s.companionRoutineStatus)
  const yumekoContext = useWorkspaceStore((s) => s.yumekoContext)
  const openTradePlanner = useWorkspaceStore((s) => s.openTradePlanner)
  const togglePaneVnBands = useWorkspaceStore((s) => s.togglePaneVnBands)
  const togglePanePositionPlanLines = useWorkspaceStore((s) => s.togglePanePositionPlanLines)
  const toggleSubPaneCollapsed = useWorkspaceStore((s) => s.toggleSubPaneCollapsed)
  const toggleChartSubPaneMaximized = useWorkspaceStore((s) => s.toggleChartSubPaneMaximized)
  const moveSubPaneIndicator = useWorkspaceStore((s) => s.moveSubPaneIndicator)
  const offlineMode = useWorkspaceStore((s) => Boolean(s.dataStatus?.offlineMode))
  const toggleOfflineMode = useWorkspaceStore((s) => s.toggleOfflineMode)
  const timezoneMode = useWorkspaceStore((s) => s.timezoneMode)
  const activeDrawingTool = useWorkspaceStore((s) => s.activeDrawingTool)
  const magnetMode = useWorkspaceStore((s) => s.magnetMode)
  const drawingsLocked = useWorkspaceStore((s) => s.drawingsLocked)
  const drawingsHidden = useWorkspaceStore((s) => s.drawingsHidden)
  const clearDrawingsNonce = useWorkspaceStore((s) => s.clearDrawingsNonce)
  const showVnSessionBreaks = useWorkspaceStore((s) => s.showVnSessionBreaks)
  const exportPngNonce = useWorkspaceStore((s) => s.exportPngNonce)
  const scrollToTimestampCmd = useWorkspaceStore((s) => s.scrollToTimestampCmd)
  const backtestOverlay = useWorkspaceStore((s) => s.backtestOverlay)
  const inspectedAutonomousCampaign = useWorkspaceStore((s) => s.inspectedAutonomousCampaign)
  const stepAutonomousCampaignEvent = useWorkspaceStore((s) => s.stepAutonomousCampaignEvent)
  const clearAutonomousCampaignOverlay = useWorkspaceStore((s) => s.clearAutonomousCampaignOverlay)
  const startCampaignDojoBlindDrill = useWorkspaceStore((s) => s.startCampaignDojoBlindDrill)
  const realPortfolioOverview = useWorkspaceStore((s) => s.realPortfolioOverview)
  const symbolPlanNotes = useWorkspaceStore((s) => s.symbolPlanNotes)
  const upsertSymbolPlanNote = useWorkspaceStore((s) => s.upsertSymbolPlanNote)
  const deleteSymbolPlanNote = useWorkspaceStore((s) => s.deleteSymbolPlanNote)
  const inspectedRealCampaign = useWorkspaceStore((s) => s.inspectedRealCampaign)
  const inspectRealCampaignOnChart = useWorkspaceStore((s) => s.inspectRealCampaignOnChart)
  const startRealCampaignDojoReplay = useWorkspaceStore((s) => s.startRealCampaignDojoReplay)
  const openLabTool = useWorkspaceStore((s) => s.openLabTool)
  const replay = useWorkspaceStore((s) => s.replay)

  const [planNotePopoverOpen, setPlanNotePopoverOpen] = useState<boolean>(false)
  const [planDraftStance, setPlanDraftStance] = useState<SymbolPlanNoteStance>('BUY_WATCH')
  const [planDraftTrigger, setPlanDraftTrigger] = useState<string>('')
  const [planDraftSl, setPlanDraftSl] = useState<string>('')
  const [planDraftTp, setPlanDraftTp] = useState<string>('')
  const [planDraftText, setPlanDraftText] = useState<string>('')
  const [focusedSubPaneSpecId, setFocusedSubPaneSpecId] = useState<string | null>(null)
  const openSubPaneSlotsRef = useRef<number>(0)
  const planPopoverWrapRef = useRef<HTMLDivElement | null>(null)

  useEffect(() => {
    setPlanNotePopoverOpen(false)
  }, [pane.ticker])

  useEffect(() => {
    if (!planNotePopoverOpen) return
    const onPointerDown = (ev: PointerEvent) => {
      if (planPopoverWrapRef.current && !planPopoverWrapRef.current.contains(ev.target as Node)) {
        setPlanNotePopoverOpen(false)
      }
    }
    const onKeyDown = (ev: KeyboardEvent) => {
      if (ev.key === 'Escape') {
        ev.preventDefault()
        ev.stopPropagation()
        setPlanNotePopoverOpen(false)
      }
    }
    document.addEventListener('pointerdown', onPointerDown)
    document.addEventListener('keydown', onKeyDown, true)
    return () => {
      document.removeEventListener('pointerdown', onPointerDown)
      document.removeEventListener('keydown', onKeyDown, true)
    }
  }, [planNotePopoverOpen])
  const replaySelectingCut = useWorkspaceStore((s) => s.replaySelectingCut)
  const replayBlindMode = useWorkspaceStore((s) => s.replayBlindMode)
  const replayResetNonce = useWorkspaceStore((s) => s.replayResetNonce)
  const replayStepEvent = useWorkspaceStore((s) => s.replayStepEvent)
  const broker = useWorkspaceStore((s) => s.broker)
  const tradePlannerOpen = useWorkspaceStore((s) => s.tradePlannerOpen)
  const tradePlannerDraft = useWorkspaceStore((s) => s.tradePlannerDraft)
  const yumekoAsOf = useWorkspaceStore((s) => s.yumekoAsOf)
  const yumekoContextPlan = useWorkspaceStore((s) => s.yumekoContext?.activeWeeklyScenarioPlan ?? null)
  const [fallbackWeeklyPlan, setFallbackWeeklyPlan] = useState<WeeklyScenarioPlanV1 | null>(null)
  const yumekoSeriesVersion = useWorkspaceStore((s) => s.yumekoSeriesVersion)
  const fundamentalsVersion = useWorkspaceStore((s) => s.fundamentalsVersion)
  const [paneQmvNonce, setPaneQmvNonce] = useState(0)
  const [unadjSyncedNonce, setUnadjSyncedNonce] = useState(0)
  const compareTickers = useWorkspaceStore((s) => s.compareTickersBySlot[pane.slotId])
  const compareVersion = useWorkspaceStore((s) => s.compareVersion)
  const removeCompareTicker = useWorkspaceStore((s) => s.removeCompareTicker)
  const loadFundamentalsForTicker = useWorkspaceStore((s) => s.loadFundamentalsForTicker)

  const setActiveInterval = useWorkspaceStore((s) => s.setActiveInterval)
  const togglePaneAdjustment = useWorkspaceStore((s) => s.togglePaneAdjustment)
  const setActiveDrawingTool = useWorkspaceStore((s) => s.setActiveDrawingTool)
  const setReplaySelectingCut = useWorkspaceStore((s) => s.setReplaySelectingCut)
  const startReplay = useWorkspaceStore((s) => s.startReplay)
  const jumpReplay = useWorkspaceStore((s) => s.jumpReplay)
  const updateIndicatorInActivePane = useWorkspaceStore((s) => s.updateIndicatorInActivePane)
  const removeIndicatorFromActivePane = useWorkspaceStore((s) => s.removeIndicatorFromActivePane)
  const openIndicatorSettings = useWorkspaceStore((s) => s.openIndicatorSettings)
  const createNewAlert = useWorkspaceStore((s) => s.createNewAlert)
  const checkLiveBarAlerts = useWorkspaceStore((s) => s.checkLiveBarAlerts)
  const submitQuickLimitOrder = useWorkspaceStore((s) => s.submitQuickLimitOrder)
  const submitQuickBracket = useWorkspaceStore((s) => s.submitQuickBracket)
  const setBrokerSnapshot = useWorkspaceStore((s) => s.setBrokerSnapshot)
  const bumpDrawingsVersion = useWorkspaceStore((s) => s.bumpDrawingsVersion)
  const chatHydrationNonce = useWorkspaceStore((s) => s.chatHydrationNonce)
  const eodSyncCompletedNonce = useWorkspaceStore((s) => s.eodSyncCompletedNonce)
  const pushToast = useWorkspaceStore((s) => s.pushToast)
  const lastLiveAlertTsRef = useRef<number>(0)
  const lastLiveBarTsRef = useRef<number>(0)

  const isThisPaneReplaying = Boolean(
    replay?.active && replay.ticker.toUpperCase() === pane.ticker.toUpperCase(),
  )
  const replaySelectingCutRef = useRef(replaySelectingCut)
  replaySelectingCutRef.current = replaySelectingCut
  const replayActiveRef = useRef(isThisPaneReplaying)
  replayActiveRef.current = isThisPaneReplaying
  const selectedDrawingRef = useRef(selectedDrawing)
  selectedDrawingRef.current = selectedDrawing
  const consumedScrollNonceRef = useRef<number>(0)

  const syncCandlePaneAnchor = useCallback(() => {
    const chart = chartRef.current
    if (!chart || typeof chart.getSize !== 'function') return
    const rootSz = chart.getSize('candle_pane', 'root')
    const mainSz = chart.getSize('candle_pane', 'main')
    const yAxisSz = chart.getSize('candle_pane', 'yAxis')
    const candleHeightPx = Math.round(rootSz?.height ?? mainSz?.height ?? 0)
    const mainBottomPx = Math.round((rootSz?.top ?? 0) + candleHeightPx)
    const yAxisWidthPx = Math.round(
      yAxisSz?.width && yAxisSz.width > 0
        ? yAxisSz.width
        : mainSz?.right && mainSz.right > 0
          ? mainSz.right
          : 56,
    )
    setCandlePaneAnchor((prev) =>
      prev.mainBottomPx === mainBottomPx &&
      prev.candleHeightPx === candleHeightPx &&
      prev.yAxisWidthPx === yAxisWidthPx
        ? prev
        : { mainBottomPx, candleHeightPx, yAxisWidthPx },
    )

    if (adjBarRef.current && chart.id) {
      const measuredW = adjBarRef.current.offsetWidth
      if (measuredW > 20) {
        setChartAdjKeepOutRightPx(chart.id, measuredW + 24)
      }
    }

    const curPane = paneRef.current
    const activeMap = createdIndicatorIdsRef.current
    const mountedSubs = curPane.indicators.filter(
      (ind) => !ind.isMain && activeMap.has(ind.id),
    )
    const nextBars: Array<{
      specId: string
      paneId: string
      name: string
      topPx: number
      heightPx: number
      rightPx: number
      collapsed: boolean
      autoCollapsed: boolean
      isMaximized: boolean
      canMoveUp: boolean
      canMoveDown: boolean
    }> = []
    mountedSubs.forEach((spec, idx) => {
      const tracked = activeMap.get(spec.id)
      if (!tracked) return
      const subRoot = chart.getSize(tracked.paneId, 'root')
      const subYAxis = chart.getSize(tracked.paneId, 'yAxis')
      if (!subRoot || subRoot.height < 18) return
      const roundedH = Math.round(subRoot.height)
      const explicitCol = Boolean(spec.collapsed) || spec.visible === false
      const isEffCol = explicitCol || roundedH <= 26
      nextBars.push({
        specId: spec.id,
        paneId: tracked.paneId,
        name: spec.name,
        topPx: Math.round(subRoot.top ?? 0),
        heightPx: roundedH,
        rightPx: Math.round(
          (subYAxis?.width && subYAxis.width > 0 ? subYAxis.width : yAxisWidthPx) + 4,
        ),
        collapsed: isEffCol,
        autoCollapsed: !explicitCol && roundedH <= 26,
        isMaximized: curPane.maximizedPaneId === tracked.paneId,
        canMoveUp: idx > 0,
        canMoveDown: idx < mountedSubs.length - 1,
      })
    })
    setSubPaneBars((prev) => {
      if (
        prev.length === nextBars.length &&
        prev.every(
          (p, i) =>
            p.specId === nextBars[i]?.specId &&
            p.topPx === nextBars[i]?.topPx &&
            p.heightPx === nextBars[i]?.heightPx &&
            p.rightPx === nextBars[i]?.rightPx &&
            p.collapsed === nextBars[i]?.collapsed &&
            p.autoCollapsed === nextBars[i]?.autoCollapsed &&
            p.isMaximized === nextBars[i]?.isMaximized &&
            p.canMoveUp === nextBars[i]?.canMoveUp &&
            p.canMoveDown === nextBars[i]?.canMoveDown,
        )
      ) {
        return prev
      }
      return nextBars
    })
  }, [])

  const scheduleSafeResize = useCallback(() => {
    if (typeof window === 'undefined') return
    window.requestAnimationFrame(() => {
      chartRef.current?.resize()
      syncCandlePaneAnchor()
      window.requestAnimationFrame(() => {
        chartRef.current?.resize()
        syncCandlePaneAnchor()
      })
    })
  }, [syncCandlePaneAnchor])

  useEffect(() => {
    const syncAdjKeepOut = () => {
      const chart = chartRef.current
      const el = adjBarRef.current
      if (!chart?.id || !el) return
      const measuredW = el.offsetWidth
      if (measuredW > 20) {
        const nextKeepOut = measuredW + 24
        if (getChartAdjKeepOutRightPx(chart.id) !== nextKeepOut) {
          setChartAdjKeepOutRightPx(chart.id, nextKeepOut)
          chart.resize()
        }
      }
    }
    syncAdjKeepOut()
    if (typeof ResizeObserver === 'undefined' || !adjBarRef.current) return
    const ro = new ResizeObserver(() => {
      syncAdjKeepOut()
    })
    ro.observe(adjBarRef.current)
    return () => ro.disconnect()
  }, [corpEvents.length, isMultiPane, pane.interval, dataReadyNonce])

  const suppressOverlayRemovedPersistRef = useRef<number>(0)
  const removeUserOverlaysProgrammatically = useCallback(
    (chart: Chart | null, filter: { id?: string; groupId: 'user_drawings' }) => {
      if (!chart) return
      suppressOverlayRemovedPersistRef.current += 1
      try {
        chart.removeOverlay(filter)
      } finally {
        suppressOverlayRemovedPersistRef.current = Math.max(
          0,
          suppressOverlayRemovedPersistRef.current - 1,
        )
      }
    },
    [],
  )

  const persistOverlayToDb = useCallback((event: OverlayEvent<unknown>) => {
    const ov = event.overlay
    if (ov.groupId !== 'user_drawings') return
    const record = overlayToRecord(ov, paneRef.current.ticker)
    void api.upsertDrawing(record)
    drawingSyncBus.emit({
      kind: 'upsert',
      sourceSlotId: paneRef.current.slotId,
      ticker: paneRef.current.ticker,
      record,
    })
  }, [])

  const attachDrawingCallbacks = useCallback(
    (isNew = false) => ({
      onSelected: (ev: OverlayEvent<unknown>) => {
        if (ev.overlay.groupId !== 'user_drawings') return
        setSelectedDrawing(extractSelectedState(ev.overlay))
      },
      onDeselected: (ev: OverlayEvent<unknown>) => {
        if (selectedDrawingRef.current?.id === ev.overlay.id) {
          setSelectedDrawing(null)
        }
      },
      onPressedMoveStart: (ev: OverlayEvent<unknown>) => {
        if (ev.overlay.groupId !== 'user_drawings') return
        dragBeforeRef.current.set(ev.overlay.id, overlayToRecord(ev.overlay, paneRef.current.ticker))
      },
      onPressedPointMoveStart: (ev: OverlayEvent<unknown>) => {
        if (ev.overlay.groupId !== 'user_drawings') return
        dragBeforeRef.current.set(ev.overlay.id, overlayToRecord(ev.overlay, paneRef.current.ticker))
      },
      onPressedMoveEnd: (ev: OverlayEvent<unknown>) => {
        if (ev.overlay.groupId === 'user_drawings') {
          const before = dragBeforeRef.current.get(ev.overlay.id)
          dragBeforeRef.current.delete(ev.overlay.id)
          const after = overlayToRecord(ev.overlay, paneRef.current.ticker)
          if (before) {
            undoStackRef.current = [...undoStackRef.current.slice(-29), { kind: 'modified', before, after }]
            redoStackRef.current = []
          }
        }
        persistOverlayToDb(ev)
        if (selectedDrawingRef.current?.id === ev.overlay.id) {
          setSelectedDrawing(extractSelectedState(ev.overlay))
        }
      },
      onPressedPointMoveEnd: (ev: OverlayEvent<unknown>) => {
        if (ev.overlay.groupId === 'user_drawings') {
          const before = dragBeforeRef.current.get(ev.overlay.id)
          dragBeforeRef.current.delete(ev.overlay.id)
          const after = overlayToRecord(ev.overlay, paneRef.current.ticker)
          if (before) {
            undoStackRef.current = [...undoStackRef.current.slice(-29), { kind: 'modified', before, after }]
            redoStackRef.current = []
          }
        }
        persistOverlayToDb(ev)
        if (selectedDrawingRef.current?.id === ev.overlay.id) {
          setSelectedDrawing(extractSelectedState(ev.overlay))
        }
      },
      onRemoved: (ev: OverlayEvent<unknown>) => {
        if (ev.overlay.groupId === 'user_drawings') {
          if (suppressOverlayRemovedPersistRef.current > 0) {
            if (selectedDrawingRef.current?.id === ev.overlay.id) {
              setSelectedDrawing(null)
            }
            return
          }
          void api.deleteDrawing(paneRef.current.ticker, ev.overlay.id)
          drawingSyncBus.emit({
            kind: 'delete',
            sourceSlotId: paneRef.current.slotId,
            ticker: paneRef.current.ticker,
            id: ev.overlay.id,
          })
          bumpDrawingsVersion()
          if (selectedDrawingRef.current?.id === ev.overlay.id) {
            setSelectedDrawing(null)
          }
        }
      },
      ...(isNew
        ? {
            onDrawEnd: (ev: OverlayEvent<unknown>) => {
              inProgressDrawingIdRef.current = null
              const rec = overlayToRecord(ev.overlay, paneRef.current.ticker)
              undoStackRef.current = [...undoStackRef.current.slice(-29), { kind: 'created', record: rec }]
              redoStackRef.current = []
              void api.upsertDrawing(rec)
              drawingSyncBus.emit({
                kind: 'upsert',
                sourceSlotId: paneRef.current.slotId,
                ticker: paneRef.current.ticker,
                record: rec,
              })
              bumpDrawingsVersion()
              setActiveDrawingTool(null)
              setSelectedDrawing(extractSelectedState(ev.overlay))
            },
          }
        : {}),
    }),
    [bumpDrawingsVersion, persistOverlayToDb, setActiveDrawingTool],
  )

  const recreateOverlayFromRecord = useCallback(
    (rec: SavedDrawingRecord) => {
      const chart = chartRef.current
      if (!chart) return
      chart.createOverlay({
        id: rec.id,
        name: rec.name,
        groupId: 'user_drawings',
        paneId: rec.paneId || 'candle_pane',
        points: rec.points,
        styles: rec.styles ?? undefined,
        extendData: rec.extendData ?? undefined,
        lock: rec.lock || useWorkspaceStore.getState().drawingsLocked,
        visible: useWorkspaceStore.getState().drawingsHidden ? false : rec.visible,
        mode: (rec.mode as 'normal' | 'weak_magnet' | 'strong_magnet') || useWorkspaceStore.getState().magnetMode,
        ...attachDrawingCallbacks(false),
      })
    },
    [attachDrawingCallbacks],
  )

  const handleResetView = useCallback(() => {
    const chart = chartRef.current
    if (!chart) return
    chart.overrideYAxis({
      paneId: 'candle_pane',
      name: paneRef.current.priceScale,
      gap: { top: 0.28, bottom: 0.14 },
    })
    chart.setBarSpace(8)
    chart.scrollToRealTime(200)
    chart.resize()
  }, [])

  const handleAutoFitYAxis = useCallback(() => {
    const chart = chartRef.current
    if (!chart) return
    chart.overrideYAxis({
      paneId: 'candle_pane',
      name: paneRef.current.priceScale,
      gap: { top: 0.28, bottom: 0.14 },
    })
    chart.resize()
  }, [])

  const deleteSelectedDrawingById = useCallback(
    (id: string) => {
      const chart = chartRef.current
      if (!chart) return
      const [existing] = chart.getOverlays({ id, groupId: 'user_drawings' })
      if (existing) {
        const snap = overlayToRecord(existing, paneRef.current.ticker)
        undoStackRef.current = [...undoStackRef.current.slice(-29), { kind: 'deleted', record: snap }]
        redoStackRef.current = []
      }
      removeUserOverlaysProgrammatically(chart, { id, groupId: 'user_drawings' })
      void api.deleteDrawing(paneRef.current.ticker, id)
      drawingSyncBus.emit({
        kind: 'delete',
        sourceSlotId: paneRef.current.slotId,
        ticker: paneRef.current.ticker,
        id,
      })
      bumpDrawingsVersion()
      setSelectedDrawing(null)
    },
    [bumpDrawingsVersion, removeUserOverlaysProgrammatically],
  )

  const handleUndoDrawing = useCallback(() => {
    const chart = chartRef.current
    const stack = undoStackRef.current
    if (!chart || stack.length === 0) return
    const entry = stack.pop()
    if (!entry) return
    redoStackRef.current = [...redoStackRef.current.slice(-29), entry]

    if (entry.kind === 'created') {
      removeUserOverlaysProgrammatically(chart, { id: entry.record.id, groupId: 'user_drawings' })
      void api.deleteDrawing(paneRef.current.ticker, entry.record.id)
      drawingSyncBus.emit({
        kind: 'delete',
        sourceSlotId: paneRef.current.slotId,
        ticker: paneRef.current.ticker,
        id: entry.record.id,
      })
      bumpDrawingsVersion()
      setSelectedDrawing(null)
      pushToast('info', 'Đã hoàn tác hình vừa vẽ (Ctrl/Cmd+Z)')
    } else if (entry.kind === 'deleted') {
      recreateOverlayFromRecord(entry.record)
      void api.upsertDrawing(entry.record)
      drawingSyncBus.emit({
        kind: 'upsert',
        sourceSlotId: paneRef.current.slotId,
        ticker: paneRef.current.ticker,
        record: entry.record,
      })
      bumpDrawingsVersion()
      pushToast('info', 'Đã khôi phục hình vừa xóa (Ctrl/Cmd+Z)')
    } else if (entry.kind === 'modified') {
      chart.overrideOverlay({
        id: entry.before.id,
        styles: entry.before.styles ?? undefined,
        lock: entry.before.lock,
        points: entry.before.points,
      })
      void api.upsertDrawing(entry.before)
      drawingSyncBus.emit({
        kind: 'upsert',
        sourceSlotId: paneRef.current.slotId,
        ticker: paneRef.current.ticker,
        record: entry.before,
      })
      bumpDrawingsVersion()
      const [restored] = chart.getOverlays({ id: entry.before.id, groupId: 'user_drawings' })
      if (restored) setSelectedDrawing(extractSelectedState(restored))
      pushToast('info', 'Đã hoàn tác chỉnh sửa hình vẽ (Ctrl/Cmd+Z)')
    }
  }, [bumpDrawingsVersion, pushToast, recreateOverlayFromRecord, removeUserOverlaysProgrammatically])

  const handleRedoDrawing = useCallback(() => {
    const chart = chartRef.current
    const stack = redoStackRef.current
    if (!chart || stack.length === 0) return
    const entry = stack.pop()
    if (!entry) return
    undoStackRef.current = [...undoStackRef.current.slice(-29), entry]

    if (entry.kind === 'created') {
      recreateOverlayFromRecord(entry.record)
      void api.upsertDrawing(entry.record)
      drawingSyncBus.emit({
        kind: 'upsert',
        sourceSlotId: paneRef.current.slotId,
        ticker: paneRef.current.ticker,
        record: entry.record,
      })
      bumpDrawingsVersion()
      pushToast('info', 'Đã làm lại hình vẽ (Cmd+Shift+Z)')
    } else if (entry.kind === 'deleted') {
      removeUserOverlaysProgrammatically(chart, { id: entry.record.id, groupId: 'user_drawings' })
      void api.deleteDrawing(paneRef.current.ticker, entry.record.id)
      drawingSyncBus.emit({
        kind: 'delete',
        sourceSlotId: paneRef.current.slotId,
        ticker: paneRef.current.ticker,
        id: entry.record.id,
      })
      bumpDrawingsVersion()
      setSelectedDrawing(null)
      pushToast('info', 'Đã làm lại thao tác xóa (Cmd+Shift+Z)')
    } else if (entry.kind === 'modified') {
      chart.overrideOverlay({
        id: entry.after.id,
        styles: entry.after.styles ?? undefined,
        lock: entry.after.lock,
        points: entry.after.points,
      })
      void api.upsertDrawing(entry.after)
      drawingSyncBus.emit({
        kind: 'upsert',
        sourceSlotId: paneRef.current.slotId,
        ticker: paneRef.current.ticker,
        record: entry.after,
      })
      bumpDrawingsVersion()
      const [restored] = chart.getOverlays({ id: entry.after.id, groupId: 'user_drawings' })
      if (restored) setSelectedDrawing(extractSelectedState(restored))
      pushToast('info', 'Đã làm lại chỉnh sửa hình vẽ (Cmd+Shift+Z)')
    }
  }, [bumpDrawingsVersion, pushToast, recreateOverlayFromRecord, removeUserOverlaysProgrammatically])

  // 1. Mount KLineChart v10 with strict order: register -> init -> setSymbol -> setPeriod -> setDataLoader
  useEffect(() => {
    const el = containerRef.current
    if (!el) return

    registerAllCustomOverlays()
    registerAllCustomIndicators()

    const initialPane = paneRef.current
    const initialTheme = useWorkspaceStore.getState().theme
    const initialTzMode = useWorkspaceStore.getState().timezoneMode
    const prec = guessPrecision(initialPane.ticker)

    const chart = init(el, {
      timezone: resolveEffectiveTimezone(initialTzMode, initialPane.ticker),
      styles: buildSuperchartsStyles(
        initialTheme,
        initialPane.chartStyle,
        initialPane.showCountdown,
        initialPane.interval === '1h' ? '1H' : initialPane.interval === '4h' ? '4H' : initialPane.interval,
      ),
      layout: {
        barSpaceLimit: { min: 2, max: 46 },
        pane: { height: 112, minHeight: 54 },
        yAxis: { position: 'right', inside: false, scrollZoomEnabled: true, gap: { top: 0.28, bottom: 0.14 } },
      },
      thousandsSeparator: { sign: ',' },
      formatter: {
        formatDate: ({ dateTimeFormat, timestamp, type }) => {
          const rep = useWorkspaceStore.getState().replay
          if (rep?.active && rep.blindDrill?.enabled && !rep.blindDrill.revealed) {
            const list = chartRef.current?.getDataList() ?? []
            let lo = 0
            let hi = list.length - 1
            let idx = -1
            while (lo <= hi) {
              const mid = (lo + hi) >> 1
              const midTs = list[mid]!.timestamp
              if (midTs === timestamp) {
                idx = mid
                break
              }
              if (midTs < timestamp) lo = mid + 1
              else hi = mid - 1
            }
            if (idx < 0) {
              idx = list.findIndex((b) => b.timestamp === timestamp)
            }
            if (idx < 0) return 'ẨN'
            return `Phiên #${idx + 1}`
          }
          const isDailyOrCoarser = ['1D', '1W', '1M'].includes(paneRef.current.interval)
          const parts = dateTimeFormat.formatToParts(new Date(timestamp))
          const get = (k: string) => parts.find((p) => p.type === k)?.value ?? ''
          const y = get('year')
          const m = get('month')
          const d = get('day')
          const hh = get('hour')
          const mm = get('minute')
          // Never show spurious `"07:00"` on 1D/1W/1M crosshair or drawing anchor labels (`BUG-038`)!
          if (isDailyOrCoarser) {
            return type === 'xAxis' ? `${m}-${d}` : `${y}-${m}-${d}`
          }
          return `${y}-${m}-${d} ${hh}:${mm}`
        },
        formatExtendText: ({ data }) => {
          if (!paneRef.current.showCountdown) return ''
          if (replayActiveRef.current) return 'REPLAY'
          return formatBarCountdown(data.timestamp, paneRef.current.interval)
        },
      },
    })

    if (!chart) return
    let disposed = false
    chartRef.current = chart
    // Provide generous right-hand whitespace (~24 bars) for AFC Probability Cone & QMV Ichimoku Future Kumo
    chart.setOffsetRightDistance(215)
    crosshairBus.register(initialPane.slotId, chart)
    timeRangeBus.register(initialPane.slotId, chart)
    // Namespace stream ID by OS window label (`main` vs `chart_*`) so detached windows never cancel main streams (Audit Fix #2).
    let winLabel = 'main'
    if (api.isTauriRuntime()) {
      try {
        winLabel = getCurrentWindow().label || 'main'
      } catch {
        winLabel = 'main'
      }
    }
    const streamId = `stream_${winLabel}_${initialPane.slotId}`

    if (!hasVnindexBenchmarkBars()) {
      void api
        .getBars({ ticker: 'HOSE:VNINDEX', interval: '1D', mode: 'init', limit: 2500 })
        .then((benchPage) => {
          if (benchPage.bars.length > 0) {
            setVnindexBenchmarkBars(benchPage.bars)
          }
        })
        .catch(() => {})
    }

    chart.setSymbol({
      ticker: initialPane.ticker,
      pricePrecision: prec.pricePrecision,
      volumePrecision: prec.volumePrecision,
    })
    chart.setPeriod(intervalToKLinePeriod(initialPane.interval))

    chart.setDataLoader({
      getBars: async ({ type, timestamp, callback }) => {
        const cur = paneRef.current
        if (type === 'init') setLoading(true)
        try {
          const queryMode: 'init' | 'forward' | 'backward' =
            type === 'forward' || type === 'backward' ? type : 'init'
          const page = await api.getBars({
            ticker: cur.ticker,
            interval: cur.interval,
            mode: queryMode,
            timestamp: timestamp ?? null,
            limit: queryMode === 'init' ? historyLimitRef.current : 400,
            adjustment: cur.adjustment ?? 'splits',
            asOfDate: useWorkspaceStore.getState().yumekoAsOf,
          })
          if (disposed || !chartRef.current) return
          // Update VN price band & badge ONLY on `init` loads so scrolling back in history
          // (`forward`) NEVER overwrites today's Ceiling/Reference/Floor band (`BUG-005`)!
          if (queryMode === 'init') {
            setVnBand(page.vnBand)
            setDataSourceBadge(
              page.replayActive
                ? 'REPLAY'
                : page.source === 'yumeko_dnse_pit'
                  ? `PIT · DNSE`
                  : page.source === 'cache_hit_dnse_fresh'
                    ? 'SQLite+DNSE'
                    : page.source === 'cache_hit'
                      ? 'SQLite'
                      : page.source === 'offline_cache'
                        ? 'Ngoại tuyến'
                        : 'Live',
            )
          }

          let bars: KLineData[] = page.bars
          if (cur.chartStyle === 'heikin_ashi') {
            bars = toHeikinAshi(page.bars)
            if (queryMode === 'init') {
              const last = bars[bars.length - 1]
              const prev = bars[bars.length - 2]
              currentHaBarRef.current = last
                ? { timestamp: last.timestamp, open: last.open, close: last.close }
                : undefined
              prevClosedHaBarRef.current = prev
                ? { timestamp: prev.timestamp, open: prev.open, close: prev.close }
                : undefined
            }
          } else if (queryMode === 'init') {
            currentHaBarRef.current = undefined
            prevClosedHaBarRef.current = undefined
          }

          if (queryMode === 'init') {
            const lastRaw = page.bars[page.bars.length - 1]
            lastLiveBarTsRef.current = lastRaw ? lastRaw.timestamp : 0
            if (!page.replayActive && cur.interval === '1D' && lastRaw) {
              const stNow = useWorkspaceStore.getState()
              const prevSnapTs = stNow.quotesMap[cur.ticker]?.timestampMs ?? 0
              const curUpper = cur.ticker.toUpperCase()
              const hasLaggingHoldingBadge = Boolean(
                stNow.realPortfolioOverview?.shield.holdings.some(
                  (h) =>
                    h.candleLagsVnindex &&
                    (h.canonicalTicker.toUpperCase() === curUpper ||
                      curUpper.endsWith(`:${h.symbol.toUpperCase()}`)),
                ),
              )
              if (lastRaw.timestamp > prevSnapTs || hasLaggingHoldingBadge) {
                void stNow.notifySymbolBarsRefreshed([cur.ticker])
              }
            }
          }
          callback(bars, { forward: page.hasOlder, backward: page.hasNewer })

          if (type === 'init') {
            setLoadedBarState({
              key: `${cur.ticker}|${cur.interval}|${cur.adjustment ?? 'splits'}`,
              count: page.bars.length,
            })
            setDataReadyNonce((n) => n + 1)
            // Guarantee post-layout paint & non-blank Y-axis in multi-chart grids (fixes BUG-006!)
            scheduleSafeResize()

            // Synchronize authoritative precision & exchange timezone once per ticker without loops (Audit Fix #3)
            let willResyncPrecision = false
            if (page.symbolInfo && chartRef.current) {
              if (page.symbolInfo.timezone && page.symbolInfo.timezone.includes('/')) {
                symbolTimezoneRef.current = page.symbolInfo.timezone
                const tzMode = useWorkspaceStore.getState().timezoneMode
                if (tzMode === 'auto') {
                  chartRef.current.setTimezone(
                    resolveEffectiveTimezone('auto', cur.ticker, page.symbolInfo.timezone),
                  )
                }
              }
              const realPricePrec = page.symbolInfo.price_precision
              const realVolPrec = page.symbolInfo.volume_precision
              const curSym = chartRef.current.getSymbol()
              if (
                curSym &&
                curSym.ticker === cur.ticker &&
                precisionSyncedTickerRef.current !== cur.ticker &&
                (curSym.pricePrecision !== realPricePrec || curSym.volumePrecision !== realVolPrec)
              ) {
                willResyncPrecision = true
                precisionSyncedTickerRef.current = cur.ticker
                queueMicrotask(() => {
                  if (chartRef.current && paneRef.current.ticker === cur.ticker) {
                    chartRef.current.setSymbol({
                      ticker: cur.ticker,
                      pricePrecision: realPricePrec,
                      volumePrecision: realVolPrec,
                    })
                  }
                })
              } else {
                precisionSyncedTickerRef.current = cur.ticker
              }
            }

            // Scroll to requested historical timestamp ONLY after precision sync stabilizes (prevents second `init` from wiping 2010–2016 deep scroll!).
            if (!willResyncPrecision && pendingScrollTsRef.current !== null) {
              const targetTs = pendingScrollTsRef.current
              pendingScrollTsRef.current = null
              window.requestAnimationFrame(() => {
                chartRef.current?.scrollToTimestamp(targetTs, 240)
              })
            }
          }
        } catch {
          if (type === 'init') {
            setLoadedBarState({
              key: `${cur.ticker}|${cur.interval}|${cur.adjustment ?? 'splits'}`,
              count: 0,
            })
          }
          callback([], { forward: false, backward: false })
        } finally {
          if (type === 'init') setLoading(false)
        }
      },
      subscribeBar: ({ callback }) => {
        if (disposed) return
        subscribeCallbackRef.current = callback
        const cur = paneRef.current
        if (replayActiveRef.current) return
        void api.subscribeBars(
          streamId,
          cur.ticker,
          cur.interval,
          (payload) => {
            if (payload.ticker !== paneRef.current.ticker || payload.interval !== paneRef.current.interval) {
              return
            }
            if (replayActiveRef.current) return
            let bar: KLineData = payload.bar
            if (paneRef.current.chartStyle === 'heikin_ashi') {
              // Keep `HA_Open` locked to `prevClosedHaBarRef` on intra-bar ticks (`BUG-015`)!
              const curHa = currentHaBarRef.current
              if (curHa && bar.timestamp > curHa.timestamp) {
                prevClosedHaBarRef.current = curHa
              }
              const [ha] = toHeikinAshi([bar], prevClosedHaBarRef.current)
              if (ha) {
                bar = ha
                currentHaBarRef.current = { timestamp: ha.timestamp, open: ha.open, close: ha.close }
              }
            }
            callback(bar)
            setLoadedBarState((prev) =>
              prev && prev.count === 0 ? { ...prev, count: 1 } : prev,
            )
            const isNewBar = payload.bar.timestamp > lastLiveBarTsRef.current
            if (payload.bar.timestamp > lastLiveBarTsRef.current) {
              lastLiveBarTsRef.current = payload.bar.timestamp
            }
            emitLiveBarPulse({
              slotId: paneRef.current.slotId,
              ticker: payload.ticker,
              interval: paneRef.current.interval,
              timestamp: payload.bar.timestamp,
              close: payload.bar.close,
              isNewBar,
            })
            if (bar.timestamp > lastLiveAlertTsRef.current) {
              lastLiveAlertTsRef.current = bar.timestamp
              void checkLiveBarAlerts(payload.ticker, paneRef.current.interval)
            }
          },
          cur.adjustment ?? 'splits',
        )
      },
      unsubscribeBar: () => {
        subscribeCallbackRef.current = null
        void api.unsubscribeBars(streamId)
      },
    })

    // Zero-React-re-render Crosshair sync via CrosshairBus (`BUG-004` fixed for klinecharts@10.1.1!):
    // `klinecharts@10.1.1` emits raw `{ x, y, paneId }` without `kLineData`, so resolve timestamp via `convertFromPixel`.
    chart.subscribeAction('onCrosshairChange', (data) => {
      if (crosshairBus.isSuppressed(paneRef.current.slotId)) return
      const payload = data as { x?: number; y?: number; kLineData?: KLineData } | null
      if (!payload) {
        crosshairBus.publish(paneRef.current.slotId, null)
        return
      }
      let ts: number | null = payload.kLineData?.timestamp ?? null
      if (ts === null && typeof payload.x === 'number' && Number.isFinite(payload.x)) {
        const conv = chart.convertFromPixel([{ x: payload.x }], { paneId: 'candle_pane' })
        const pt = Array.isArray(conv) ? conv[0] : conv
        if (typeof pt?.timestamp === 'number' && Number.isFinite(pt.timestamp)) {
          ts = pt.timestamp
        } else if (typeof pt?.dataIndex === 'number' && Number.isFinite(pt.dataIndex)) {
          const list = chart.getDataList()
          const idx = Math.max(0, Math.min(list.length - 1, Math.round(pt.dataIndex)))
          ts = list[idx]?.timestamp ?? null
        }
      }
      crosshairBus.publish(paneRef.current.slotId, ts)
    })

    // Zero-React-re-render Time-Range & Zoom (`barSpace`) sync (`Sync Date Range`, Audit Fix #2)
    chart.subscribeAction('onVisibleRangeChange', () => {
      if (timeRangeBus.isSuppressed(paneRef.current.slotId)) return
      const range = chart.getVisibleRange()
      const list = chart.getDataList()
      if (!list.length) return
      const midIdx = Math.max(0, Math.min(list.length - 1, Math.floor((range.from + range.to) / 2)))
      const midTs = list[midIdx]?.timestamp
      if (typeof midTs === 'number' && Number.isFinite(midTs)) {
        const barSpace = chart.getBarSpace()?.bar ?? null
        timeRangeBus.publish(paneRef.current.slotId, midTs, barSpace)
      }
    })

    // On-chart TradingView Study Legend Action Buttons (👁 Hide / ⚙ Settings / ✕ Delete) (fixes BUG-010!)
    chart.subscribeAction('onIndicatorTooltipFeatureClick', (data) => {
      const payload = data as {
        paneId?: string
        indicator?: { id?: string; name?: string }
        feature?: { id?: string }
      } | null
      const featureId = payload?.feature?.id
      const klineIndId = payload?.indicator?.id
      if (!featureId || !klineIndId) return

      const currentPane = paneRef.current
      const spec =
        currentPane.indicators.find((i) => i.id === klineIndId) ??
        currentPane.indicators.find((i) => i.name === payload?.indicator?.name)
      if (!spec) return

      if (featureId === 'toggle_visible') {
        updateIndicatorInActivePane(spec.id, { visible: !spec.visible }, currentPane.slotId)
      } else if (featureId === 'settings') {
        // KLineChart v10 dispatches feature clicks on `mouseDownEvent`; defer opening the
        // native `<dialog closedby="any">` until after `pointerup`/`click` finishes so the
        // same mouse-up outside the centered dialog never triggers light-dismiss.
        let opened = false
        const openDeferred = () => {
          if (opened) return
          opened = true
          window.setTimeout(() => {
            openIndicatorSettings(currentPane.slotId, spec.id)
          }, 0)
        }
        window.addEventListener('pointerup', openDeferred, { once: true })
        window.setTimeout(openDeferred, 180)
      } else if (featureId === 'remove') {
        removeIndicatorFromActivePane(spec.id, currentPane.slotId)
      }
    })

    // Causal Bar Replay fallback click handler (fixed KLineChart v10 `data.current.timestamp`, BUG-014!)
    chart.subscribeAction('onCandleBarClick', (data) => {
      if (!isActiveRef.current || !replaySelectingCutRef.current) return
      const payload = data as {
        data?: { current?: KLineData; timestamp?: number }
      } | null
      const ts = payload?.data?.current?.timestamp ?? payload?.data?.timestamp
      if (typeof ts === 'number') {
        if (replayActiveRef.current) {
          void jumpReplay(ts)
        } else {
          void startReplay(ts)
        }
      }
    })

    // Persist user-dragged sub-pane splitter heights (`onPaneDrag`) without clobbering collapsed/maximized modes
    chart.subscribeAction('onPaneDrag', () => {
      syncCandlePaneAnchor()
      if (paneDragSaveTimerRef.current !== null && typeof window !== 'undefined') {
        window.clearTimeout(paneDragSaveTimerRef.current)
      }
      if (typeof window !== 'undefined') {
        paneDragSaveTimerRef.current = window.setTimeout(() => {
          paneDragSaveTimerRef.current = null
          const c = chartRef.current
          if (!c || typeof c.getSize !== 'function') return
          const curP = paneRef.current
          if (curP.maximizedPaneId) return
          for (const spec of curP.indicators) {
            if (spec.isMain || spec.collapsed || spec.visible === false) continue
            const tracked = createdIndicatorIdsRef.current.get(spec.id)
            if (!tracked) continue
            const liveSz = c.getSize(tracked.paneId, 'root')
            if (liveSz && liveSz.height >= 34) {
              useWorkspaceStore
                .getState()
                .setSubPaneCustomHeight(curP.slotId, spec.id, Math.round(liveSz.height))
            }
          }
        }, 140)
      }
    })

    // Post-mount safe measurement so 2nd/3rd/4th panes never stay blank at 0x0
    scheduleSafeResize()

    const ro = new ResizeObserver((entries) => {
      const entry = entries[0]
      if (!entry) return
      const { width, height } = entry.contentRect
      if (width > 10 && height > 10) {
        setContainerHeightPx(Math.round(height))
        chartRef.current?.resize()
        syncCandlePaneAnchor()
      }
    })
    ro.observe(el)

    const candleMainDom =
      typeof chart.getDom === 'function' ? chart.getDom('candle_pane', 'main') : null
    const candlePaneRo = candleMainDom
      ? new ResizeObserver(() => {
          syncCandlePaneAnchor()
        })
      : null
    if (candlePaneRo && candleMainDom) {
      candlePaneRo.observe(candleMainDom)
    }

    return () => {
      disposed = true
      if (paneDragSaveTimerRef.current !== null && typeof window !== 'undefined') {
        window.clearTimeout(paneDragSaveTimerRef.current)
        paneDragSaveTimerRef.current = null
      }
      if (chart.id) {
        clearChartAdjKeepOutRightPx(chart.id)
      }
      ro.disconnect()
      candlePaneRo?.disconnect()
      crosshairBus.unregister(initialPane.slotId)
      timeRangeBus.unregister(initialPane.slotId)
      void api.unsubscribeBars(streamId)
      subscribeCallbackRef.current = null
      createdIndicatorIdsRef.current.clear()
      dispose(el)
      chartRef.current = null
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  // 2. React to symbol, interval, or adjustment (`ADJ`/`RAW`) changes
  const curAdj = pane.adjustment ?? 'splits'
  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return
    const prev = appliedPaneRef.current
    const tickerChanged = prev.ticker !== pane.ticker
    const intervalChanged = prev.interval !== pane.interval
    const adjChanged = prev.adjustment !== curAdj
    if (!tickerChanged && !intervalChanged && !adjChanged) return

    appliedPaneRef.current = { ticker: pane.ticker, interval: pane.interval, adjustment: curAdj }
    const ws = useWorkspaceStore.getState()
    const scrollCmd = ws.scrollToTimestampCmd
    const autoInsp = ws.inspectedAutonomousCampaign
    const matchingScrollCmd =
      scrollCmd &&
      scrollCmd.nonce !== consumedScrollNonceRef.current &&
      scrollCmd.slotId === pane.slotId &&
      (!scrollCmd.ticker || scrollCmd.ticker.toUpperCase() === pane.ticker.toUpperCase())
        ? scrollCmd
        : null
    const matchingAutoInsp =
      autoInsp && autoInsp.campaign.ticker.toUpperCase() === pane.ticker.toUpperCase() && pane.interval === '1D'
        ? autoInsp
        : null

    if (matchingScrollCmd) {
      consumedScrollNonceRef.current = matchingScrollCmd.nonce
      historyLimitRef.current = Math.max(1000, matchingScrollCmd.requiredHistoryBars ?? 7500)
      pendingScrollTsRef.current = matchingScrollCmd.timestampMs
    } else if (matchingAutoInsp) {
      historyLimitRef.current = 7500
      if (adjChanged && !tickerChanged && !intervalChanged) {
        const focusedEv = matchingAutoInsp.events.find((e) => e.seq === matchingAutoInsp.focusedSeq)
        pendingScrollTsRef.current = focusedEv?.timestampMs ?? matchingAutoInsp.campaign.entryTimestampMs
      }
    } else {
      historyLimitRef.current = 1000
    }

    if (tickerChanged) {
      precisionSyncedTickerRef.current = null
      symbolTimezoneRef.current = null
      setActiveCorpEvent(null)
      setSelectedDrawing(null)
      undoStackRef.current = []
      redoStackRef.current = []
      const prec = guessPrecision(pane.ticker)
      chart.setTimezone(resolveEffectiveTimezone(useWorkspaceStore.getState().timezoneMode, pane.ticker))
      chart.setSymbol({
        ticker: pane.ticker,
        pricePrecision: prec.pricePrecision,
        volumePrecision: prec.volumePrecision,
      })
    }
    if (intervalChanged) {
      chart.setPeriod(intervalToKLinePeriod(pane.interval))
    }
    if (adjChanged && !tickerChanged && !intervalChanged) {
      chart.resetData()
    }
  }, [pane.ticker, pane.interval, curAdj])

  // 2b. React to manual Timezone switcher (`Auto` -> `Asia/Ho_Chi_Minh` -> `Etc/UTC`, Audit Fix #3)
  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return
    chart.setTimezone(resolveEffectiveTimezone(timezoneMode, pane.ticker, symbolTimezoneRef.current))
  }, [timezoneMode, pane.ticker])

  // 2c. Live 1-second Bar Countdown repaint timer (`BUG-024`)
  // Uses `UpdateLevel.Drawer = 3` on `candle_pane` so the Y-axis last-price countdown badge redraws every second.
  useEffect(() => {
    if (!pane.showCountdown || isThisPaneReplaying) return
    const timer = window.setInterval(() => {
      const chart = chartRef.current as
        | (Chart & { updatePane?: (level?: number, paneId?: string) => void })
        | null
      if (!chart) return
      if (typeof chart.updatePane === 'function') {
        chart.updatePane(3, 'candle_pane')
      }
    }, 1000)
    return () => window.clearInterval(timer)
  }, [pane.showCountdown, isThisPaneReplaying])

  const dataStatusTotalBars = useWorkspaceStore((s) => s.dataStatus?.stats.total_bars ?? 0)
  const prevTotalBarsRef = useRef<number>(dataStatusTotalBars)
  useEffect(() => {
    if (prevTotalBarsRef.current !== dataStatusTotalBars) {
      prevTotalBarsRef.current = dataStatusTotalBars
      clearAfcForecastCache()
      const chart = chartRef.current as
        | (Chart & { updatePane?: (level?: number, paneId?: string) => void })
        | null
      chart?.updatePane?.(3, 'candle_pane')
    }
  }, [dataStatusTotalBars])

  // 2d. Reload bars whenever Yumeko Point-in-Time `as_of` lock changes (Decision #3)
  const prevYumekoAsOfRef = useRef<string | null>(yumekoAsOf)
  useEffect(() => {
    if (prevYumekoAsOfRef.current === yumekoAsOf) return
    prevYumekoAsOfRef.current = yumekoAsOf
    chartRef.current?.resetData()
  }, [yumekoAsOf])

  // 2e. Reload active chart & VNINDEX benchmark bars after 1-click `"Đồng Bộ Chốt Phiên 15:05"`
  const prevEodNonceRef = useRef<number>(eodSyncCompletedNonce)
  useEffect(() => {
    if (prevEodNonceRef.current === eodSyncCompletedNonce) return
    prevEodNonceRef.current = eodSyncCompletedNonce
    if (replayActiveRef.current) return
    clearAfcForecastCache()
    void api
      .getBars({ ticker: 'HOSE:VNINDEX', interval: '1D', mode: 'init', limit: 2500 })
      .then((benchPage) => {
        if (benchPage.bars.length > 0) {
          setVnindexBenchmarkBars(benchPage.bars)
        }
      })
      .catch(() => {})
    chartRef.current?.resetData()
  }, [eodSyncCompletedNonce])

  // 3. React to theme, chart style, Heikin-Ashi, interval label, and countdown toggle
  const prevStyleRef = useRef(pane.chartStyle)
  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return
    const ivLabel = pane.interval === '1h' ? '1H' : pane.interval === '4h' ? '4H' : pane.interval
    chart.setStyles(buildSuperchartsStyles(theme, pane.chartStyle, pane.showCountdown, ivLabel))
    const toggledHeikin =
      (prevStyleRef.current === 'heikin_ashi') !== (pane.chartStyle === 'heikin_ashi')
    prevStyleRef.current = pane.chartStyle
    if (toggledHeikin) {
      chart.resetData()
    }
  }, [theme, pane.chartStyle, pane.showCountdown, pane.interval])

  // 4. React to Y-axis scale mode (Normal / % / Logarithm)
  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return
    chart.overrideYAxis({
      paneId: 'candle_pane',
      name: pane.priceScale,
    })
  }, [pane.priceScale])

  const fallbackSlotGearbox = useMemo(
    () => deriveFailClosedFallbackSlotGearbox(companionRoutineStatus, yumekoContext),
    [companionRoutineStatus, yumekoContext],
  )

  // 5. Reconcile active indicators & sub-pane window lifecycle on this chart pane
  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return

    const isBlindPane = Boolean(
      (isThisPaneReplaying && replay?.blindDrill?.enabled && !replay.blindDrill.revealed) ||
        pane.ticker.startsWith('MÃ ẨN'),
    )

    if (!isBlindPane && pane.ticker && isVietnamTicker(pane.ticker)) {
      ensureQmvFallbackSlotGearbox(pane.ticker, fallbackSlotGearbox)
    }

    const liveContainerH =
      containerRef.current?.clientHeight && containerRef.current.clientHeight > 40
        ? containerRef.current.clientHeight
        : containerHeightPx

    // Suppress external Yumeko/BCTC sub-panes during unrevealed Blind Dojo, and in compact multi-chart
    // mini-cells (`4-Grid` `< 320px` height) cap mounted sub-panes to top 2 so `candle_pane >= 185px`
    // while preserving `pane.indicators` 100% untouched in `workspaceStore`!
    const blindFilteredIndicators = pane.indicators.filter(
      (ind) => !(isBlindPane && !ind.isMain && BLIND_DOJO_SUPPRESSED_SUBPANE_INDICATORS.has(ind.name)),
    )
    const maxCompactGridSubPanes =
      isMultiPane && liveContainerH > 0 && liveContainerH < 320 ? 2 : Number.MAX_SAFE_INTEGER
    let keptSubCount = 0
    const mountableIndicators = blindFilteredIndicators.filter((ind) => {
      if (ind.isMain) return true
      if (
        pane.maximizedPaneId === `pane_${ind.id}` ||
        focusedSubPaneSpecId === ind.id
      ) {
        keptSubCount += 1
        return true
      }
      if (keptSubCount >= maxCompactGridSubPanes) return false
      keptSubCount += 1
      return true
    })
    const desiredMap = new Map(mountableIndicators.map((ind) => [ind.id, ind]))
    const activeMap = createdIndicatorIdsRef.current

    for (const [specId, tracked] of Array.from(activeMap.entries())) {
      if (!desiredMap.has(specId)) {
        chart.removeIndicator({ id: tracked.klineId, paneId: tracked.paneId })
        activeMap.delete(specId)
      }
    }
    // Sweep any orphan KLineChart sub-pane indicators not present in `activeMap` (`BUG-V32-018`)
    const trackedKlineIds = new Set(Array.from(activeMap.values()).map((v) => v.klineId))
    for (const liveInd of chart.getIndicators()) {
      if (
        liveInd.paneId !== 'candle_pane' &&
        !trackedKlineIds.has(liveInd.id) &&
        !desiredMap.has(liveInd.id)
      ) {
        chart.removeIndicator({ id: liveInd.id, paneId: liveInd.paneId })
      }
    }

    const paneBareSym = (pane.ticker.includes(':') ? pane.ticker.split(':').pop()! : pane.ticker)
      .trim()
      .toUpperCase()
    const isHistoricalPitBeforeWorkspace = Boolean(
      yumekoAsOf &&
        realPortfolioOverview?.workspace?.asOf &&
        yumekoAsOf < realPortfolioOverview.workspace.asOf,
    )
    const hasBrokerPosOrPendingOrder = Boolean(
      replay?.active &&
        broker &&
        broker.ticker.toUpperCase() === pane.ticker.toUpperCase() &&
        (Boolean(broker.openPosition) ||
          broker.orders.some((o) => o.order.status === 'Pending')),
    )
    const hasRealHolding = Boolean(
      !isBlindPane &&
        !isHistoricalPitBeforeWorkspace &&
        realPortfolioOverview?.shield.holdings.some(
          (h) => h.symbol.toUpperCase() === paneBareSym && h.quantity > 0,
        ),
    )
    const hasOpenTradePlan = Boolean(
      tradePlannerOpen &&
        tradePlannerDraft?.ticker &&
        tradePlannerDraft.ticker.toUpperCase() === pane.ticker.toUpperCase(),
    )
    const hasActivePositionOrPlan =
      hasBrokerPosOrPendingOrder || hasRealHolding || hasOpenTradePlan
    const replayCursorMs = isThisPaneReplaying ? (replay?.cutoffTimestampMs ?? null) : null
    const fallbackGearboxRev = `${fallbackSlotGearbox.maxSlots}`

    // Compute proportional height & auto-collapse budget BEFORE creating/overriding indicators so
    // `22px` collapsed sub-panes (`collapsed: true`) suppress built-in curves/bars & legends cleanly!
    const desiredSubSpecs = mountableIndicators.filter((ind) => !ind.isMain)
    const budget = computeSubPaneHeightBudget({
      containerHeight: liveContainerH,
      isMultiPane,
      preferredOpenSpecId: focusedSubPaneSpecId,
      subSpecs: desiredSubSpecs,
    })
    openSubPaneSlotsRef.current = budget.openSlotsCount
    const validMaxPaneId =
      pane.maximizedPaneId === 'candle_pane'
        ? 'candle_pane'
        : desiredSubSpecs.some((s) => `pane_${s.id}` === pane.maximizedPaneId)
          ? pane.maximizedPaneId!
          : null

    for (const spec of mountableIndicators) {
      const isSumiV4SigInd =
        spec.name === 'SUMI_V4_PA_STRUCTURE' || spec.name === 'SUMI_V4_FLOW_PULSE'
      const isYumekoRealInd =
        spec.name === 'QMV_STOCK_BB' ||
        spec.name === 'QMV_BLACKBOX_PROXY' ||
        spec.name === 'QMV_ACTIVE_MONEY' ||
        spec.name === 'QMV_FOREIGN_FLOW'
      const isFinInd =
        spec.name === 'FIN_PE' ||
        spec.name === 'FIN_PB' ||
        spec.name === 'FIN_ROE' ||
        spec.name === 'FIN_EPS_YOY'
      const mergedStyles = {
        ...(spec.styles ?? {}),
        tooltip: {
          features: buildIndicatorTooltipFeatures(theme, spec.visible),
        },
      }
      const qmvRevKey = `${pane.ticker}:${yumekoSeriesVersion}:${paneQmvNonce}:${fallbackGearboxRev}`
      const fundaRevKey = `${pane.ticker}:${fundamentalsVersion}`
      const sumiV4CalcRev = `${qmvRevKey}:${pane.interval}:${curAdj}:${isBlindPane ? 1 : 0}:${replayCursorMs ?? 'live'}`
      const extendData = isSumiV4SigInd
        ? {
            ticker: pane.ticker,
            interval: pane.interval,
            isMultiPane,
            isBlindDrill: isBlindPane,
            replayCursorMs,
            hasActivePositionOrPlan,
            marketSlotGearbox: fallbackSlotGearbox,
            calcRev: sumiV4CalcRev,
          }
        : isYumekoRealInd
          ? { ticker: pane.ticker, calcRev: qmvRevKey }
          : isFinInd
            ? { ticker: pane.ticker, calcRev: fundaRevKey }
            : undefined
      const builtinTooltipOverride = !isCustomRegisteredIndicatorName(spec.name)
        ? {
            createTooltipDataSource: ({
              chart: c,
              indicator,
            }: {
              chart: Chart
              indicator: Indicator<unknown>
            }) => {
              const features =
                (indicator.styles as { tooltip?: { features?: unknown[] } } | null)?.tooltip
                  ?.features ?? []
              const sz =
                !spec.isMain && typeof c?.getSize === 'function'
                  ? c.getSize(indicator.paneId, 'main')
                  : null
              if (
                !spec.isMain &&
                (indicator.visible === false ||
                  (sz != null && (sz.height <= 28 || sz.width < 560)))
              ) {
                return { legends: [], features } as unknown as IndicatorTooltipData
              }
              return { features } as unknown as IndicatorTooltipData
            },
          }
        : {}
      const budgetEntry = !spec.isMain ? budget.heightsBySpecId.get(spec.id) : undefined
      const isSubCollapsedForRender =
        !spec.isMain &&
        validMaxPaneId !== `pane_${spec.id}` &&
        (Boolean(budgetEntry?.collapsed) || Boolean(spec.collapsed) || spec.visible === false)
      const effectiveKlineVisible = spec.visible !== false && !isSubCollapsedForRender
      const signature = JSON.stringify({
        name: spec.name,
        calcParams: spec.calcParams,
        visible: spec.visible,
        effectiveVisible: effectiveKlineVisible,
        isMain: spec.isMain,
        styles: spec.styles ?? null,
        theme,
        qmvVer: isYumekoRealInd || isSumiV4SigInd ? qmvRevKey : 0,
        v4Ctx: isSumiV4SigInd
          ? `${sumiV4CalcRev}:${isMultiPane ? 1 : 0}:${hasActivePositionOrPlan ? 1 : 0}`
          : 0,
        fundaVer: isFinInd ? fundaRevKey : 0,
      })
      const existing = activeMap.get(spec.id)
      if (!existing) {
        const targetPaneId = spec.isMain ? 'candle_pane' : `pane_${spec.id}`
        const klineId = chart.createIndicator(
          {
            id: spec.id,
            name: spec.name,
            paneId: targetPaneId,
            calcParams: spec.calcParams,
            visible: effectiveKlineVisible,
            extendData,
            styles: mergedStyles as Record<string, unknown>,
            ...builtinTooltipOverride,
          },
          spec.isMain,
        )
        if (klineId) {
          activeMap.set(spec.id, { klineId, paneId: targetPaneId, signature })
        }
      } else if (existing.signature !== signature) {
        chart.overrideIndicator({
          id: existing.klineId,
          name: spec.name,
          paneId: existing.paneId,
          calcParams: spec.calcParams,
          visible: effectiveKlineVisible,
          extendData,
          styles: mergedStyles as Record<string, unknown>,
          ...builtinTooltipOverride,
        })
        activeMap.set(spec.id, { ...existing, signature })
      }
    }

    // Reconcile native `klinecharts@10.1.1` pane window states, deterministic ordering, and proportional height budget
    const mountedSubSpecs = mountableIndicators.filter(
      (ind) => !ind.isMain && activeMap.has(ind.id),
    )

    chart.setPaneOptions({
      id: 'candle_pane',
      order: 0,
      minHeight: Math.min(budget.minCandleHeightPx, Math.max(80, Math.floor(liveContainerH * 0.42))),
      state: validMaxPaneId === 'candle_pane' ? 'maximize' : 'normal',
    })

    mountedSubSpecs.forEach((spec, subIdx) => {
      const tracked = activeMap.get(spec.id)
      if (!tracked) return
      const targetPaneId = tracked.paneId
      const entry = budget.heightsBySpecId.get(spec.id)
      const isMax = validMaxPaneId === targetPaneId
      const isCollapsed =
        !isMax &&
        (Boolean(entry?.collapsed) || Boolean(spec.collapsed) || spec.visible === false)
      const order = (subIdx + 1) * 10

      if (isMax) {
        chart.setPaneOptions({
          id: targetPaneId,
          order,
          minHeight: 34,
          state: 'maximize',
          dragEnabled: false,
        })
        chart.overrideYAxis({
          paneId: targetPaneId,
          gap: { top: 0.22, bottom: 0.08 },
          createTicks: ({ defaultTicks }) => defaultTicks,
        })
        const yDom =
          typeof chart.getDom === 'function' ? chart.getDom(targetPaneId, 'yAxis') : null
        if (yDom) yDom.style.visibility = 'visible'
      } else if (isCollapsed) {
        chart.setPaneOptions({
          id: targetPaneId,
          order,
          minHeight: 22,
          height: 22,
          state: 'minimize',
          dragEnabled: false,
        })
        chart.overrideYAxis({
          paneId: targetPaneId,
          createTicks: () => [],
        })
        const yDom =
          typeof chart.getDom === 'function' ? chart.getDom(targetPaneId, 'yAxis') : null
        if (yDom) yDom.style.visibility = 'hidden'
      } else {
        const normalH = entry?.heightPx ?? (isMultiPane ? 52 : 84)
        chart.setPaneOptions({
          id: targetPaneId,
          order,
          minHeight: entry?.minHeightPx ?? Math.min(34, normalH),
          height: normalH,
          state: 'normal',
          dragEnabled: true,
        })
        chart.overrideYAxis({
          paneId: targetPaneId,
          gap: { top: normalH < 110 ? 0.34 : 0.26, bottom: 0.08 },
          createTicks: ({ defaultTicks }) => defaultTicks,
        })
        const yDom =
          typeof chart.getDom === 'function' ? chart.getDom(targetPaneId, 'yAxis') : null
        if (yDom) yDom.style.visibility = 'visible'
      }
    })

    queueMicrotask(() => {
      syncCandlePaneAnchor()
    })
  }, [
    syncCandlePaneAnchor,
    pane.indicators,
    pane.maximizedPaneId,
    focusedSubPaneSpecId,
    pane.ticker,
    pane.interval,
    curAdj,
    isMultiPane,
    gridLayout,
    containerHeightPx,
    theme,
    yumekoAsOf,
    yumekoSeriesVersion,
    paneQmvNonce,
    fundamentalsVersion,
    fallbackSlotGearbox,
    isThisPaneReplaying,
    replay?.active,
    replay?.cutoffTimestampMs,
    replay?.blindDrill?.enabled,
    replay?.blindDrill?.revealed,
    broker,
    realPortfolioOverview,
    tradePlannerOpen,
    tradePlannerDraft,
  ])

  // 5a1a. Listen for background `1D Unadjusted` tail-desync self-heal (`Upg-2`, 4-Grid ticker-isolated)
  useEffect(() => {
    if (!api.isTauriRuntime() || !pane.ticker) return
    let disposed = false
    let unlisten: (() => void) | null = null
    const expectedTicker = pane.ticker.trim().toUpperCase()
    void listen<{ ticker?: string; healedSplitsBars?: number }>(
      'sumi://unadjusted-synced',
      (ev) => {
        if (disposed) return
        const evTicker = ev.payload?.ticker?.trim().toUpperCase()
        if (!evTicker || evTicker !== expectedTicker) return
        setUnadjSyncedNonce((v) => v + 1)
        if ((ev.payload?.healedSplitsBars ?? 0) > 0 && !replayActiveRef.current) {
          chartRef.current?.resetData()
        }
      },
    ).then((fn) => {
      if (disposed) {
        fn()
      } else {
        unlisten = fn
      }
    }).catch(() => {})
    return () => {
      disposed = true
      if (unlisten) unlisten()
    }
  }, [pane.ticker])

  // 5a1b. Hydrate QMV / Sumi v4 Signature 1D cache per pane ticker (supports 4-Grid multi-symbol isolation & Replay cut)
  useEffect(() => {
    const needsQmvSeries = pane.indicators.some(
      (i) =>
        i.name === 'SUMI_V4_PA_STRUCTURE' ||
        i.name === 'SUMI_V4_FLOW_PULSE' ||
        i.name === 'QMV_STOCK_BB' ||
        i.name === 'QMV_BLACKBOX_PROXY' ||
        i.name === 'QMV_ACTIVE_MONEY' ||
        i.name === 'QMV_FOREIGN_FLOW',
    )
    const blindLocked = Boolean(
      (isThisPaneReplaying && replay?.blindDrill?.enabled && !replay.blindDrill.revealed) ||
        pane.ticker.startsWith('MÃ ẨN'),
    )
    if (!needsQmvSeries || !pane.ticker || blindLocked || !isVietnamTicker(pane.ticker)) {
      return
    }
    let cancelled = false
    void api
      .yumekoGetQmvSeries(pane.ticker, yumekoAsOf)
      .then((series) => {
        if (cancelled) return
        setQmvRealSeriesCache(pane.ticker, series)
        setPaneQmvNonce((v) => v + 1)
      })
      .catch(() => {
        // Offline / pure local OHLCV fallback already handled seamlessly by Sumi Native BB v4.1
      })
    return () => {
      cancelled = true
    }
  }, [
    pane.indicators,
    pane.ticker,
    yumekoAsOf,
    isThisPaneReplaying,
    replay?.cursorIndex,
    replay?.blindDrill?.enabled,
    replay?.blindDrill?.revealed,
    eodSyncCompletedNonce,
    unadjSyncedNonce,
  ])

  // 5a2. Ensure fundamentals cache is hydrated whenever any `FIN_*` indicator is active on this pane (Wave 4)
  useEffect(() => {
    const hasFin = pane.indicators.some(
      (i) => i.name === 'FIN_PE' || i.name === 'FIN_PB' || i.name === 'FIN_ROE' || i.name === 'FIN_EPS_YOY',
    )
    if (hasFin && pane.ticker) {
      void loadFundamentalsForTicker(pane.ticker)
    }
  }, [pane.indicators, pane.ticker, loadFundamentalsForTicker])

  // 5a3. Multi-Symbol Causal Rebased Comparison Overlay (`COMPARE_OVERLAY`, Wave 4)
  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return
    const cmpList = compareTickers ?? []
    const cmpIndId = `compare_overlay_${pane.slotId}`
    if (cmpList.length === 0) {
      setCompareSeriesCache(pane.slotId, null)
      chart.removeIndicator({ id: cmpIndId, paneId: 'candle_pane' })
      return
    }
    let cancelled = false
    void api
      .getCompareSeries({
        baseTicker: pane.ticker,
        compareTickers: cmpList,
        interval: pane.interval,
        limit: historyLimitRef.current,
        asOfDate: yumekoAsOf,
      })
      .then((resp) => {
        if (cancelled || !chartRef.current) return
        setCompareSeriesCache(pane.slotId, resp)
        const cmpRev = `${pane.ticker}:${pane.interval}:${compareVersion}:${dataReadyNonce}:${Date.now()}`
        const existing = chartRef.current.getIndicators({ id: cmpIndId, paneId: 'candle_pane' })
        if (existing.length === 0) {
          chartRef.current.createIndicator(
            {
              id: cmpIndId,
              name: 'COMPARE_OVERLAY',
              paneId: 'candle_pane',
              extendData: { slotId: pane.slotId, ticker: pane.ticker, calcRev: cmpRev },
            },
            true,
          )
        } else {
          chartRef.current.overrideIndicator({
            id: cmpIndId,
            name: 'COMPARE_OVERLAY',
            paneId: 'candle_pane',
            extendData: { slotId: pane.slotId, ticker: pane.ticker, calcRev: cmpRev },
          })
        }
      })
      .catch(() => {})
    return () => {
      cancelled = true
    }
  }, [compareTickers, compareVersion, pane.ticker, pane.interval, pane.slotId, yumekoAsOf, dataReadyNonce, replayResetNonce])

  // 5b. Re-sync DOM anchors on gridLayout / dataReadyNonce WITHOUT resetting user-dragged splitter heights!
  useEffect(() => {
    scheduleSafeResize()
  }, [isMultiPane, gridLayout, dataReadyNonce, scheduleSafeResize])

  // 6. Load & restore persistent SQLite drawings (filtering future-anchored drawings in Blind Replay — `BUG-042`).
  // Depends on `replayResetNonce` (start/cut/rewind/stop) instead of per-step `cutoffTimestampMs` so
  // stepping forward at 20x NEVER flickers or tears down drawings on every bar.
  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return
    let cancelled = false
    const repState = useWorkspaceStore.getState().replay
    const cutoffTs =
      isThisPaneReplaying && replayBlindMode ? (repState?.cutoffTimestampMs ?? null) : null
    removeUserOverlaysProgrammatically(chart, { groupId: 'user_drawings' })

    void api.getDrawings(pane.ticker).then((records) => {
      if (cancelled || !chartRef.current) return
      for (const rec of records) {
        if (!isDrawingVisibleOnInterval(rec.extendData, pane.interval)) {
          continue
        }
        if (cutoffTs !== null) {
          const hasFuturePoint = rec.points.some(
            (pt) => typeof pt.timestamp === 'number' && pt.timestamp > cutoffTs,
          )
          if (hasFuturePoint) continue
        }
        recreateOverlayFromRecord(rec)
      }
    })
    return () => {
      cancelled = true
    }
  }, [
    pane.ticker,
    pane.interval,
    isThisPaneReplaying,
    replayBlindMode,
    replayResetNonce,
    chatHydrationNonce,
    recreateOverlayFromRecord,
    removeUserOverlaysProgrammatically,
  ])

  // 6b. Real-time Multi-Pane & Multi-Window Drawing Sync (`BUG-027` + `BUG-043` + Object Tree v2.2)
  useEffect(() => {
    return drawingSyncBus.subscribe(pane.slotId, (ev) => {
      const chart = chartRef.current
      if (!chart || ev.ticker.toUpperCase() !== paneRef.current.ticker.toUpperCase()) return
      if (ev.kind === 'upsert') {
        const visibleOnTf = isDrawingVisibleOnInterval(ev.record.extendData, paneRef.current.interval)
        const [existing] = chart.getOverlays({ id: ev.record.id, groupId: 'user_drawings' })
        if (!visibleOnTf) {
          if (existing) {
            removeUserOverlaysProgrammatically(chart, { id: ev.record.id, groupId: 'user_drawings' })
          }
          return
        }
        if (existing) {
          chart.overrideOverlay({
            id: ev.record.id,
            points: ev.record.points,
            styles: ev.record.styles ?? undefined,
            extendData: ev.record.extendData ?? undefined,
            lock: ev.record.lock || useWorkspaceStore.getState().drawingsLocked,
            visible: useWorkspaceStore.getState().drawingsHidden ? false : ev.record.visible,
          })
        } else {
          recreateOverlayFromRecord(ev.record)
        }
      } else if (ev.kind === 'delete') {
        removeUserOverlaysProgrammatically(chart, { id: ev.id, groupId: 'user_drawings' })
        if (selectedDrawingRef.current?.id === ev.id) {
          setSelectedDrawing(null)
        }
      } else if (ev.kind === 'clear') {
        removeUserOverlaysProgrammatically(chart, { groupId: 'user_drawings' })
        setSelectedDrawing(null)
      }
    })
  }, [pane.slotId, recreateOverlayFromRecord, removeUserOverlaysProgrammatically])

  // 7. Trigger interactive drawing tool when selected in Left Drawing Rail (active pane only)
  useEffect(() => {
    const chart = chartRef.current
    if (!chart || !isActive || !activeDrawingTool) return
    const createdId = chart.createOverlay({
      name: activeDrawingTool,
      groupId: 'user_drawings',
      paneId: 'candle_pane',
      mode: magnetMode,
      lock: drawingsLocked,
      visible: !drawingsHidden,
      ...attachDrawingCallbacks(true),
    })
    if (typeof createdId === 'string') {
      inProgressDrawingIdRef.current = createdId
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeDrawingTool, isActive])

  // 8. Sync lock / hide / magnet state independently (never clobber individual drawing lock when toggling magnet!)
  const prevDrawFlagsRef = useRef({ drawingsLocked, drawingsHidden, magnetMode })
  useEffect(() => {
    const chart = chartRef.current
    const prev = prevDrawFlagsRef.current
    if (!chart) return
    if (prev.drawingsLocked !== drawingsLocked) {
      chart.overrideOverlay({ groupId: 'user_drawings', lock: drawingsLocked })
    }
    if (prev.drawingsHidden !== drawingsHidden) {
      chart.overrideOverlay({ groupId: 'user_drawings', visible: !drawingsHidden })
    }
    if (prev.magnetMode !== magnetMode) {
      chart.overrideOverlay({ groupId: 'user_drawings', mode: magnetMode })
    }
    prevDrawFlagsRef.current = { drawingsLocked, drawingsHidden, magnetMode }
  }, [drawingsLocked, drawingsHidden, magnetMode])

  // 9. Clear all user drawings on active pane (and mirror to sibling panes via drawingSyncBus)
  useEffect(() => {
    if (clearDrawingsNonce === 0 || !isActive || !chartRef.current) return
    removeUserOverlaysProgrammatically(chartRef.current, { groupId: 'user_drawings' })
    setSelectedDrawing(null)
    undoStackRef.current = []
    redoStackRef.current = []
    void api.clearDrawings(pane.ticker)
    drawingSyncBus.emit({ kind: 'clear', sourceSlotId: pane.slotId, ticker: pane.ticker })
    bumpDrawingsVersion()
    pushToast('info', `Đã xóa toàn bộ hình vẽ trên ${pane.ticker}`)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [clearDrawingsNonce])

  const effectiveShowVnBands = resolveEffectiveShowVnBands(
    pane.interval,
    pane.ticker,
    pane.vnBandsMode,
    pane.showVnBands,
  )
  const effectiveShowPositionPlanLines = pane.showPositionPlanLines ?? true

  // 10. Render Vietnam Ceiling / Reference / Floor band lines (`OFF` on `1D/1W/1M` in `'auto'` mode; `ON` on intraday `1m..4h`)
  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return
    chart.removeOverlay({ groupId: 'vn_bands' })
    if (!effectiveShowVnBands || !vnBand) return

    const isLight = theme === 'light'
    const lines: Array<{ id: string; tag: 'TRẦN' | 'THAM CHIẾU' | 'SÀN'; value: number; color: string }> = [
      { id: `vn_ceil_${pane.slotId}`, tag: 'TRẦN', value: vnBand.ceiling, color: isLight ? '#7E22CE' : '#CE93D8' },
      { id: `vn_ref_${pane.slotId}`, tag: 'THAM CHIẾU', value: vnBand.reference, color: isLight ? '#B45309' : '#FBC02D' },
      { id: `vn_floor_${pane.slotId}`, tag: 'SÀN', value: vnBand.floor, color: isLight ? '#0E7490' : '#26C6DA' },
    ]
    for (const line of lines) {
      chart.createOverlay({
        id: line.id,
        name: 'vnPriceBandLine',
        groupId: 'vn_bands',
        paneId: 'candle_pane',
        lock: true,
        points: [{ value: line.value }],
        extendData: { tag: line.tag, color: line.color },
      })
    }
  }, [effectiveShowVnBands, pane.interval, pane.slotId, vnBand, theme])

  // 10b. Render Vietnam Intraday Session Breaks (`09:00` Morning / `13:00` Afternoon / `14:30` ATC, includes `30m` Audit Fix #3)
  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return
    chart.removeOverlay({ groupId: 'vn_session_breaks' })
    if (!showVnSessionBreaks || !isVietnamTicker(pane.ticker)) return
    if (!['1m', '5m', '15m', '30m', '1h'].includes(pane.interval)) return

    const bars = chart.getDataList()
    const markers = computeVnSessionBreaks(bars, pane.interval)
    for (let i = 0; i < markers.length; i++) {
      const m = markers[i]
      chart.createOverlay({
        id: `vn_sess_${pane.slotId}_${i}`,
        name: 'vnSessionBreakLine',
        groupId: 'vn_session_breaks',
        paneId: 'candle_pane',
        lock: true,
        points: [{ timestamp: m.timestamp }],
        extendData: { label: m.label, kind: m.kind },
      })
    }
  }, [showVnSessionBreaks, pane.ticker, pane.interval, pane.slotId, dataReadyNonce])

  // 10c. Fetch & Render Corporate Event Markers (`D` Cash Dividend / `S` Stock Split, v3.0 Wave 1)
  useEffect(() => {
    let cancelled = false
    const reqTicker = pane.ticker
    if (!['1D', '1W', '1M'].includes(pane.interval)) {
      setCorpEventsState({ ticker: reqTicker, events: [] })
      return
    }
    void api
      .getCorporateEvents(reqTicker)
      .then((events) => {
        if (!cancelled) setCorpEventsState({ ticker: reqTicker, events })
      })
      .catch(() => {
        if (!cancelled) setCorpEventsState({ ticker: reqTicker, events: [] })
      })
    return () => {
      cancelled = true
    }
  }, [pane.ticker, pane.interval, dataStatusTotalBars])

  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return
    chart.removeOverlay({ groupId: 'corp_events' })
    if (!['1D', '1W', '1M'].includes(pane.interval) || corpEvents.length === 0) return

    const cutoffTs = isThisPaneReplaying ? (replay?.cutoffTimestampMs ?? null) : null
    const getEvTs = (e: CorporateEventMarker) => e.timestampMs ?? e.timestamp_ms ?? 0
    const visible = (cutoffTs !== null ? corpEvents.filter((e) => getEvTs(e) <= cutoffTs) : corpEvents).slice(-40)
    for (let i = 0; i < visible.length; i++) {
      const ev = visible[i]
      chart.createOverlay({
        id: `corp_ev_${pane.slotId}_${i}`,
        name: 'corporateEventMarker',
        groupId: 'corp_events',
        paneId: 'candle_pane',
        lock: true,
        points: [{ timestamp: getEvTs(ev) }],
        extendData: {
          kind: ev.kind,
          label: ev.label,
          detail: ev.detail,
          date: ev.date,
        },
      })
    }
  }, [corpEvents, pane.interval, pane.slotId, dataReadyNonce, isThisPaneReplaying, replay?.cutoffTimestampMs])

  // 11. Render Replay / Dojo `[Giả lập]` Paper Broker open position & interactive Drag-to-Modify SL / TP / Pending LO lines
  // Strictly hidden on live charts whenever `!replay?.active`!
  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return
    chart.removeOverlay({ groupId: 'broker_orders' })
    if (!replay?.active || !isThisPaneReplaying || !broker || broker.ticker !== pane.ticker) return

    const brokerIv = (broker.interval as IntervalKey) || pane.interval
    const isBlindBroker = isBlindDrillMoneyContext(
      Boolean(isThisPaneReplaying && replay?.blindDrill?.enabled && !replay.blindDrill.revealed),
      pane.ticker,
      broker.venue,
    )
    const isVnd =
      !isBlindBroker && ['Hose', 'Hnx', 'Upcom', 'Vn30Futures'].includes(broker.venue)

    if (broker.openPosition) {
      const pos = broker.openPosition
      const mult = pos.contract_multiplier || broker.contractMultiplier || 1
      const unreal = (broker.markPrice - pos.avg_entry_price) * pos.quantity * mult * (pos.side === 'Long' ? 1 : -1)
      const sign = unreal >= 0 ? '+' : ''
      const unrealLabel = isBlindBroker
        ? `${sign}${unreal.toFixed(2)} đv`
        : isVnd
          ? `${sign}${Math.round(unreal).toLocaleString('en-US')} đ`
          : `${sign}$${unreal.toFixed(2)}`
      chart.createOverlay({
        id: `pos_entry_${pane.slotId}`,
        name: 'brokerOrderLine',
        groupId: 'broker_orders',
        paneId: 'candle_pane',
        lock: true,
        points: [{ value: pos.avg_entry_price }],
        extendData: {
          label: `[Giả lập] ${pos.side === 'Long' ? 'LONG' : 'SHORT'} ${pos.quantity.toLocaleString('en-US')} @ ${pos.avg_entry_price.toLocaleString('en-US')} (${unrealLabel})`,
          color: unreal >= 0 ? '#089981' : '#F23645',
          dashed: false,
          priority: 80,
          isBlind: isBlindBroker,
        },
      })
      if (pos.stop_loss) {
        const origSl = pos.stop_loss
        const curTp = pos.take_profit ?? null
        chart.createOverlay({
          id: `pos_sl_${pane.slotId}`,
          name: 'brokerOrderLine',
          groupId: 'broker_orders',
          paneId: 'candle_pane',
          lock: false,
          points: [{ value: origSl }],
          extendData: {
            label: `⋮⋮ [Giả lập] SL ${origSl.toLocaleString('en-US')}`,
            color: '#F23645',
            dashed: true,
            draggable: true,
            priority: 80,
            prefix: '[Giả lập] SL',
            entryPrice: pos.avg_entry_price,
            side: pos.side,
            qty: pos.quantity,
            mult,
            isVnd,
            isBlind: isBlindBroker,
          },
          onPressedMoveEnd: (ev) => {
            const rawVal = ev.overlay.points[0]?.value
            if (typeof rawVal !== 'number' || !Number.isFinite(rawVal)) return false
            const snapped = snapPriceToVenueTick(broker.ticker, rawVal)
            if (Math.abs(snapped - origSl) < 1e-9) return false
            void api
              .brokerUpdateBrackets(broker.ticker, brokerIv, snapped, curTp)
              .then((updated) => {
                setBrokerSnapshot(updated)
                pushToast('success', `Đã kéo Cắt lỗ (SL) → ${snapped.toLocaleString('en-US')}`)
              })
              .catch((err) => {
                chartRef.current?.overrideOverlay({ id: `pos_sl_${pane.slotId}`, points: [{ value: origSl }] })
                pushToast('error', String(err))
              })
            return false
          },
        })
      }
      if (pos.take_profit) {
        const origTp = pos.take_profit
        const curSl = pos.stop_loss ?? null
        chart.createOverlay({
          id: `pos_tp_${pane.slotId}`,
          name: 'brokerOrderLine',
          groupId: 'broker_orders',
          paneId: 'candle_pane',
          lock: false,
          points: [{ value: origTp }],
          extendData: {
            label: `⋮⋮ [Giả lập] TP ${origTp.toLocaleString('en-US')}`,
            color: '#089981',
            dashed: true,
            draggable: true,
            priority: 80,
            prefix: '[Giả lập] TP',
            entryPrice: pos.avg_entry_price,
            side: pos.side,
            qty: pos.quantity,
            mult,
            isVnd,
            isBlind: isBlindBroker,
          },
          onPressedMoveEnd: (ev) => {
            const rawVal = ev.overlay.points[0]?.value
            if (typeof rawVal !== 'number' || !Number.isFinite(rawVal)) return false
            const snapped = snapPriceToVenueTick(broker.ticker, rawVal)
            if (Math.abs(snapped - origTp) < 1e-9) return false
            void api
              .brokerUpdateBrackets(broker.ticker, brokerIv, curSl, snapped)
              .then((updated) => {
                setBrokerSnapshot(updated)
                pushToast('success', `Đã kéo Chốt lời (TP) → ${snapped.toLocaleString('en-US')}`)
              })
              .catch((err) => {
                chartRef.current?.overrideOverlay({ id: `pos_tp_${pane.slotId}`, points: [{ value: origTp }] })
                pushToast('error', String(err))
              })
            return false
          },
        })
      }
    }

    for (const item of broker.orders) {
      if (item.order.status !== 'Pending') continue
      const price =
        typeof item.order.kind === 'object' && 'Limit' in item.order.kind
          ? item.order.kind.Limit.limit_price
          : typeof item.order.kind === 'object' && 'Stop' in item.order.kind
            ? item.order.kind.Stop.stop_price
            : null
      if (price === null) continue
      const origPrice = price
      const orderId = item.order.id
      const prefix = `[Giả lập] ${item.vnOrderType} ${item.order.side === 'Buy' ? 'MUA' : 'BÁN'} ${item.order.quantity.toLocaleString('en-US')}`
      chart.createOverlay({
        id: `ord_${orderId}_${pane.slotId}`,
        name: 'brokerOrderLine',
        groupId: 'broker_orders',
        paneId: 'candle_pane',
        lock: false,
        points: [{ value: origPrice }],
        extendData: {
          label: `⋮⋮ ${prefix} @ ${origPrice.toLocaleString('en-US')}`,
          color: item.order.side === 'Buy' ? '#2962FF' : '#FF9800',
          dashed: true,
          draggable: true,
          priority: 80,
          prefix,
        },
        onPressedMoveEnd: (ev) => {
          const rawVal = ev.overlay.points[0]?.value
          if (typeof rawVal !== 'number' || !Number.isFinite(rawVal)) return false
          const snapped = snapPriceToVenueTick(broker.ticker, rawVal)
          if (Math.abs(snapped - origPrice) < 1e-9) return false
          void api
            .brokerModifyOrder(broker.ticker, brokerIv, orderId, snapped)
            .then((updated) => {
              setBrokerSnapshot(updated)
              pushToast('success', `Đã dời lệnh #${orderId} → ${snapped.toLocaleString('en-US')}`)
            })
            .catch((err) => {
              chartRef.current?.overrideOverlay({
                id: `ord_${orderId}_${pane.slotId}`,
                points: [{ value: origPrice }],
              })
              pushToast('error', String(err))
            })
          return false
        },
      })
    }
  }, [
    broker,
    replay?.active,
    replay?.blindDrill?.enabled,
    replay?.blindDrill?.revealed,
    isThisPaneReplaying,
    pane.ticker,
    pane.interval,
    pane.slotId,
    setBrokerSnapshot,
    pushToast,
  ])

  // 11b. Plot Strategy Backtest Buy (▲) & Sell (▼) Markers directly on candlesticks (fixes BUG-018!)
  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return
    chart.removeOverlay({ groupId: 'backtest_signals' })
    if (
      !backtestOverlay ||
      !backtestOverlay.visible ||
      backtestOverlay.ticker !== pane.ticker ||
      backtestOverlay.interval !== pane.interval
    ) {
      return
    }

    const dataList = chart.getDataList()
    const barByTs = new Map<number, KLineData>()
    for (const bar of dataList) {
      barByTs.set(bar.timestamp, bar)
    }

    // Limit visual density smoothly to at most 80 trades (160 markers) so canvas stays 120 FPS
    // AND causally hide future backtest markers during Bar Replay (`BUG-042`)!
    const cutoffTs = isThisPaneReplaying ? (replay?.cutoffTimestampMs ?? null) : null
    const rawTrades = backtestOverlay.trades.slice(-80)
    const trades =
      cutoffTs !== null ? rawTrades.filter((tr) => tr.entryTimestampMs <= cutoffTs) : rawTrades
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

      chart.createOverlay({
        id: `bt_in_${tr.tradeId}_${pane.slotId}`,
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
        chart.createOverlay({
          id: `bt_out_${tr.tradeId}_${pane.slotId}`,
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
  }, [backtestOverlay, pane.ticker, pane.interval, pane.slotId, dataReadyNonce, isThisPaneReplaying, replay?.cutoffTimestampMs])

  // 12. Multi-Pane / Multi-Timeframe Causal Bar Replay Sync (`BUG-040` P0 FIXED!):
  // NEVER gate on `!isActive` and NEVER include `isActive` in dependency arrays — every pane
  // sharing `replay.ticker` (e.g. `1h` AND `4h` simultaneously) resets and steps in lockstep!
  const lastHandledReplayResetRef = useRef<number>(0)
  useEffect(() => {
    if (replayResetNonce === 0 || replayResetNonce === lastHandledReplayResetRef.current || !chartRef.current) {
      return
    }
    lastHandledReplayResetRef.current = replayResetNonce
    const rep = useWorkspaceStore.getState().replay
    // Reset if Replay exited (restore full history) OR if this pane displays the replayed ticker!
    if (!rep?.active || rep.ticker.toUpperCase() === paneRef.current.ticker.toUpperCase()) {
      chartRef.current.resetData()
    }
  }, [replayResetNonce])

  const lastHandledStepNonceRef = useRef<number>(0)
  useEffect(() => {
    if (!replayStepEvent || replayStepEvent.nonce === lastHandledStepNonceRef.current || !chartRef.current) {
      return
    }
    lastHandledStepNonceRef.current = replayStepEvent.nonce
    if (replayStepEvent.ticker.toUpperCase() !== paneRef.current.ticker.toUpperCase()) {
      return
    }
    const rawBar = replayStepEvent.barsByInterval[paneRef.current.interval]
    if (!rawBar) {
      // Fallback: pane interval wasn't pre-tracked yet; pull fresh causal slice from backend
      chartRef.current.resetData()
      return
    }
    if (!subscribeCallbackRef.current) {
      chartRef.current.resetData()
      return
    }
    let bar: KLineData = rawBar
    if (paneRef.current.chartStyle === 'heikin_ashi') {
      const curHa = currentHaBarRef.current
      if (curHa && bar.timestamp > curHa.timestamp) {
        prevClosedHaBarRef.current = curHa
      }
      const [ha] = toHeikinAshi([bar], prevClosedHaBarRef.current)
      if (ha) {
        bar = ha
        currentHaBarRef.current = { timestamp: ha.timestamp, open: ha.open, close: ha.close }
      }
    }
    subscribeCallbackRef.current(bar)
  }, [replayStepEvent])

  // 13. Scroll to specific trade timestamp (auto-widens up to 7,500 bars for 16-year 2010–2026 history!)
  useEffect(() => {
    if (
      !scrollToTimestampCmd ||
      scrollToTimestampCmd.nonce === consumedScrollNonceRef.current ||
      scrollToTimestampCmd.slotId !== pane.slotId ||
      !chartRef.current
    ) {
      return
    }
    if (
      scrollToTimestampCmd.ticker &&
      scrollToTimestampCmd.ticker.toUpperCase() !== pane.ticker.toUpperCase()
    ) {
      return
    }
    consumedScrollNonceRef.current = scrollToTimestampCmd.nonce
    const targetTs = scrollToTimestampCmd.timestampMs
    const neededBars = Math.max(2500, scrollToTimestampCmd.requiredHistoryBars ?? 2500)
    const dataList = chartRef.current.getDataList()
    if (dataList.length === 0) {
      historyLimitRef.current = Math.max(historyLimitRef.current, neededBars)
      pendingScrollTsRef.current = targetTs
      return
    }
    if (targetTs < dataList[0].timestamp && historyLimitRef.current < neededBars) {
      historyLimitRef.current = neededBars
      pendingScrollTsRef.current = targetTs
      chartRef.current.resetData()
      return
    }
    chartRef.current.scrollToTimestamp(targetTs, 260)
  }, [scrollToTimestampCmd, pane.slotId, pane.ticker])

  // 13b. 16-Year Autonomous Trade Inspector Visual Overlays (`autonomous_inspector` group, dual ADJ / RAW!)
  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return
    chart.removeOverlay({ groupId: 'autonomous_inspector' })

    if (
      !inspectedAutonomousCampaign ||
      inspectedAutonomousCampaign.campaign.ticker.toUpperCase() !== pane.ticker.toUpperCase() ||
      pane.interval !== '1D'
    ) {
      return
    }

    const dataList = chart.getDataList()
    if (dataList.length === 0) return

    const snapBar = (tsMs: number): KLineData => {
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
      const candA = dataList[lo]
      const candB = lo > 0 ? dataList[lo - 1] : candA
      return Math.abs(candB.timestamp - tsMs) <= Math.abs(candA.timestamp - tsMs) ? candB : candA
    }

    const isAdj = curAdj === 'splits'
    const camp = inspectedAutonomousCampaign.campaign
    const events = inspectedAutonomousCampaign.events
    const fmtPx = (v: number) =>
      v >= 1000
        ? `${Math.round(v).toLocaleString('en-US')}đ`
        : v.toLocaleString('en-US', { maximumFractionDigits: 2 })

    const overlayPlan = buildAutonomousCampaignOverlayPlan({
      camp,
      events,
      dataList,
      isAdj,
      corpEvents,
    })

    for (const z of overlayPlan.zones) {
      chart.createOverlay({
        name: 'autonomousCampaignZone',
        groupId: 'autonomous_inspector',
        paneId: 'candle_pane',
        lock: true,
        points: z.points,
        extendData: z.extendData,
      })
    }

    for (const rl of overlayPlan.ratchetLines) {
      chart.createOverlay({
        name: 'autonomousSlRatchetLine',
        groupId: 'autonomous_inspector',
        paneId: 'candle_pane',
        lock: true,
        points: rl.points,
        extendData: rl.extendData,
      })
    }

    const barStackCount = new Map<string, number>()
    for (const ev of events) {
      if (isThisPaneReplaying && replay?.cutoffTimestampMs && ev.timestampMs > replay.cutoffTimestampMs) {
        continue
      }
      const b = snapBar(ev.timestampMs)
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

      const execPx = isAdj ? ev.adjExecPrice : ev.rawExecPriceVnd
      const anchorVal = isBuySide ? Math.min(b.low, execPx > 0 ? execPx : b.low) : Math.max(b.high, execPx > 0 ? execPx : b.high)

      chart.createOverlay({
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
          isFocused: ev.seq === inspectedAutonomousCampaign.focusedSeq,
          stackOffsetIndex: stackIdx,
        },
      })
    }
  }, [
    inspectedAutonomousCampaign,
    pane.ticker,
    pane.interval,
    curAdj,
    corpEvents,
    dataReadyNonce,
    isThisPaneReplaying,
    replay?.cutoffTimestampMs,
  ])

  // 13c. Personal Companion Overlays (`personal_companion_overlay`):
  // - Auto-draws concise `GV` & `SL` + `KH` / `SL·KH` / `TP` horizontal lines (when `effectiveShowPositionPlanLines` is ON)!
  // - Auto-draws `MUA / BÁN` + `M01..M10` pins when inspecting any `2021–2026` historical campaign!
  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return
    chart.removeOverlay({ groupId: 'personal_companion_overlay' })

    const isBlindUnrevealed = Boolean(
      (replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed) ||
        pane.ticker.startsWith('MÃ ẨN'),
    )
    if (isBlindUnrevealed) return

    const dataList = chart.getDataList()
    if (dataList.length === 0) return

    const isAdj = curAdj === 'splits'
    const paneSym = (pane.ticker.split(':').pop() ?? pane.ticker).trim().toUpperCase()
    const fmtPx = (v: number) =>
      v >= 1000
        ? `${Math.round(v).toLocaleString('en-US')}đ`
        : v.toLocaleString('en-US', { maximumFractionDigits: 2 })

    // 1. Open Holding Lines (`GV` + `SL`) & Plan Note Lines (`KH` + `SL·KH` + `TP`) via coordinated `brokerOrderLine`
    const isHistoricalPitBeforeWorkspace = Boolean(
      yumekoAsOf &&
        realPortfolioOverview?.workspace?.asOf &&
        yumekoAsOf < realPortfolioOverview.workspace.asOf,
    )
    const openHolding = realPortfolioOverview?.shield.holdings.find(
      (h) => h.symbol.toUpperCase() === paneSym && h.quantity > 0,
    )
    const activePlanNote = resolveSymbolPlanNote(symbolPlanNotes, pane.ticker)
    const kLatestForPlan = isAdj
      ? openHolding?.splitFactorK && openHolding.splitFactorK > 0
        ? openHolding.splitFactorK
        : openHolding?.currentCloseSplits && openHolding.marketPriceVnd > 0
          ? openHolding.currentCloseSplits / openHolding.marketPriceVnd
          : 1
      : 1
    if (
      effectiveShowPositionPlanLines &&
      !inspectedRealCampaign &&
      !isThisPaneReplaying &&
      !isHistoricalPitBeforeWorkspace
    ) {
      if (openHolding) {
        for (const spec of buildRealHoldingOverlaySpecs(openHolding, isAdj)) {
          chart.createOverlay(spec)
        }
      }
      if (activePlanNote) {
        for (const spec of buildSymbolPlanNoteOverlaySpecs(
          activePlanNote,
          kLatestForPlan,
          openHolding?.stopLossKeylevelVnd ?? null,
        )) {
          chart.createOverlay(spec)
        }
      }
    }

    // 2. Historical `2021–2026` Campaign Pins (`MUA / BÁN` + `M01..M10`)
    if (
      inspectedRealCampaign &&
      inspectedRealCampaign.symbol.toUpperCase() === paneSym &&
      pane.interval === '1D'
    ) {
      const snapBar = (tsMs: number): KLineData => {
        let lo = 0
        let hi = dataList.length - 1
        while (lo < hi) {
          const mid = (lo + hi) >> 1
          if (dataList[mid].timestamp < tsMs) lo = mid + 1
          else hi = mid
        }
        const candA = dataList[lo]
        const candB = lo > 0 ? dataList[lo - 1] : candA
        return Math.abs(candB.timestamp - tsMs) <= Math.abs(candA.timestamp - tsMs) ? candB : candA
      }

      const stackMap = new Map<string, number>()
      for (const leg of inspectedRealCampaign.legs) {
        if (
          isThisPaneReplaying &&
          replay?.cutoffTimestampMs &&
          leg.timestampMs > replay.cutoffTimestampMs
        ) {
          continue
        }
        if (yumekoAsOf && leg.tradeDate > yumekoAsOf) {
          continue
        }
        const b = snapBar(leg.timestampMs)
        const isBuy = leg.orderSide === 'BUY' || leg.orderSide === 'TRANSFER_IN'
        const sKey = `${b.timestamp}_${isBuy ? 'B' : 'S'}`
        const sIdx = stackMap.get(sKey) ?? 0
        stackMap.set(sKey, sIdx + 1)

        const plotPx = isAdj ? leg.priceSplits : leg.priceVnd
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
          : inspectedRealCampaign.realizedNetPnlVnd >= 0
            ? '#2962FF'
            : '#F23645'

        chart.createOverlay({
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
    }
  }, [
    effectiveShowPositionPlanLines,
    realPortfolioOverview,
    symbolPlanNotes,
    inspectedRealCampaign,
    pane.ticker,
    pane.interval,
    curAdj,
    dataReadyNonce,
    isThisPaneReplaying,
    replay?.active,
    replay?.cutoffTimestampMs,
    replay?.blindDrill?.enabled,
    replay?.blindDrill?.revealed,
    yumekoAsOf,
  ])

  useEffect(() => {
    if (yumekoContextPlan) {
      setFallbackWeeklyPlan(yumekoContextPlan)
      return
    }
    let cancelled = false
    api
      .companionGetWeeklyScenarioPlan(yumekoAsOf)
      .then((p) => {
        if (!cancelled) setFallbackWeeklyPlan(p)
      })
      .catch(() => {})
    return () => {
      cancelled = true
    }
  }, [yumekoContextPlan, yumekoAsOf])

  const effectiveWeeklyPlan = yumekoContextPlan ?? fallbackWeeklyPlan
  const weeklyPlanOverlaySig = effectiveWeeklyPlan
    ? `${effectiveWeeklyPlan.week_id}|${effectiveWeeklyPlan.as_of}|${effectiveWeeklyPlan.active_scenario_code}|${effectiveWeeklyPlan.plan_sha256}`
    : ''

  // 13d. 3-Scenario Weekend Trading Plan Overlays (`weekly_scenario_plan_overlay` on `1D` & `30m`):
  // Keyed strictly by `weeklyPlanOverlaySig` + `dataReadyNonce` (completely decoupled from `liveBarPulseBus.ts`
  // so live ticks never tear down or flicker the 2nd-Touch Buy / SL / -1/3 TP bands!).
  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return
    chart.removeOverlay({ groupId: 'weekly_scenario_plan_overlay' })

    const isBlindUnrevealed = Boolean(
      (replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed) ||
        pane.ticker.startsWith('MÃ ẨN'),
    )
    if (!effectiveShowPositionPlanLines || isBlindUnrevealed || isThisPaneReplaying) return
    if (pane.interval !== '1D' && pane.interval !== '30m') return
    const dataList = chart.getDataList()
    if (dataList.length === 0) return

    const isAdj = curAdj === 'splits'
    const paneSym = (pane.ticker.split(':').pop() ?? pane.ticker).trim().toUpperCase()
    const openHolding = realPortfolioOverview?.shield.holdings.find(
      (h) => h.symbol.toUpperCase() === paneSym && h.quantity > 0,
    )
    const kLatest = isAdj
      ? openHolding?.splitFactorK && openHolding.splitFactorK > 0
        ? openHolding.splitFactorK
        : openHolding?.currentCloseSplits && openHolding.marketPriceVnd > 0
          ? openHolding.currentCloseSplits / openHolding.marketPriceVnd
          : 1
      : 1

    const specs = buildWeeklyScenarioPlanOverlaySpecs({
      plan: effectiveWeeklyPlan,
      ticker: pane.ticker,
      interval: pane.interval,
      isAdj,
      splitFactorK: kLatest,
      yumekoAsOf,
    })
    for (const spec of specs) {
      chart.createOverlay(spec)
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [
    effectiveShowPositionPlanLines,
    weeklyPlanOverlaySig,
    pane.ticker,
    pane.interval,
    curAdj,
    dataReadyNonce,
    isThisPaneReplaying,
    replay?.active,
    replay?.blindDrill?.enabled,
    replay?.blindDrill?.revealed,
    yumekoAsOf,
  ])

  // 13e. Armed Price Alerts Horizontal Lines (`price_alerts_overlay`, hidden in unrevealed Blind Dojo)
  useEffect(() => {
    const chart = chartRef.current
    if (!chart) return
    chart.removeOverlay({ groupId: 'price_alerts_overlay' })

    const isBlindUnrevealed = Boolean(
      (replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed) ||
        pane.ticker.startsWith('MÃ ẨN'),
    )
    if (isBlindUnrevealed) return
    const dataList = chart.getDataList()
    if (dataList.length === 0) return

    const specs = buildArmedPriceAlertOverlaySpecs(alerts, pane.ticker, theme === 'light')
    for (const spec of specs) {
      chart.createOverlay(spec)
    }
  }, [
    alerts,
    pane.ticker,
    theme,
    dataReadyNonce,
    replay?.active,
    replay?.blindDrill?.enabled,
    replay?.blindDrill?.revealed,
  ])

  // 14. Export PNG snapshot
  useEffect(() => {
    if (exportPngNonce === 0 || !isActive || !chartRef.current) return
    const bg = theme === 'dark' ? '#131722' : '#FFFFFF'
    const url = chartRef.current.getConvertPictureUrl(true, 'png', bg)
    const link = document.createElement('a')
    link.href = url
    link.download = `${pane.ticker.replace(':', '_')}_${pane.interval}.png`
    link.click()
    pushToast('success', `Đã xuất ảnh biểu đồ ${pane.ticker} (${pane.interval})`)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [exportPngNonce])

  // 15. Active-pane TradingView Keyboard Shortcuts (Delete/Backspace, Esc, Ctrl/Cmd+Z, Alt+R) (fixes BUG-009!)
  useEffect(() => {
    if (!isActive) return
    const onKeyDown = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null
      const inInput =
        target &&
        (target.tagName === 'INPUT' ||
          target.tagName === 'TEXTAREA' ||
          target.tagName === 'SELECT' ||
          target.isContentEditable)
      const st = useWorkspaceStore.getState()
      if (inInput || st.symbolSearchOpen || st.indicatorsModalOpen || st.editingIndicator) return

      if ((e.key === 'Delete' || e.key === 'Backspace') && selectedDrawingRef.current) {
        e.preventDefault()
        deleteSelectedDrawingById(selectedDrawingRef.current.id)
        return
      }

      if (e.key === 'Escape') {
        setContextMenu(null)
        setQuickRuler(null)
        if (replaySelectingCutRef.current) {
          setReplaySelectingCut(false)
        }
        if (inProgressDrawingIdRef.current && chartRef.current) {
          removeUserOverlaysProgrammatically(chartRef.current, {
            id: inProgressDrawingIdRef.current,
            groupId: 'user_drawings',
          })
          inProgressDrawingIdRef.current = null
        }
        if (st.activeDrawingTool) {
          setActiveDrawingTool(null)
        }
        if (selectedDrawingRef.current) {
          setSelectedDrawing(null)
        }
        return
      }

      if ((e.metaKey || e.ctrlKey) && !e.shiftKey && (e.code === 'KeyZ' || e.key.toLowerCase() === 'z')) {
        if (undoStackRef.current.length > 0) {
          e.preventDefault()
          handleUndoDrawing()
        } else if (useWorkspaceStore.getState().undoIndicatorChange()) {
          e.preventDefault()
        }
        return
      }

      if (
        (e.metaKey || e.ctrlKey) &&
        ((e.shiftKey && (e.code === 'KeyZ' || e.key.toLowerCase() === 'z')) ||
          (!e.shiftKey && (e.code === 'KeyY' || e.key.toLowerCase() === 'y')))
      ) {
        if (redoStackRef.current.length > 0) {
          e.preventDefault()
          handleRedoDrawing()
        } else if (useWorkspaceStore.getState().redoIndicatorChange()) {
          e.preventDefault()
        }
        return
      }

      // Use `e.code === 'KeyR'` so macOS `Option+R` (which produces `®`) works reliably (`BUG-021`)!
      if (e.altKey && !e.ctrlKey && !e.metaKey && (e.code === 'KeyR' || e.key.toLowerCase() === 'r')) {
        e.preventDefault()
        handleResetView()
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [
    isActive,
    deleteSelectedDrawingById,
    handleResetView,
    handleUndoDrawing,
    handleRedoDrawing,
    setActiveDrawingTool,
    setReplaySelectingCut,
  ])

  // ─── Floating Drawing Toolbar Handlers ────────────────────────────────────

  const updateSelectedStyle = (patch: Partial<SelectedDrawingState>) => {
    const cur = selectedDrawingRef.current
    const chart = chartRef.current
    if (!cur || !chart) return
    const [existing] = chart.getOverlays({ id: cur.id, groupId: 'user_drawings' })
    const beforeRec = existing ? overlayToRecord(existing, paneRef.current.ticker) : null
    const next: SelectedDrawingState = { ...cur, ...patch }
    const styles = buildDrawingStylesPatch(next.color, next.size, next.lineStyle)
    chart.overrideOverlay({
      id: cur.id,
      groupId: 'user_drawings',
      styles,
      lock: next.lock,
    })
    setSelectedDrawing(next)
    const [updated] = chart.getOverlays({ id: cur.id, groupId: 'user_drawings' })
    if (updated) {
      const afterRec = overlayToRecord(updated, paneRef.current.ticker)
      if (beforeRec) {
        undoStackRef.current = [...undoStackRef.current.slice(-29), { kind: 'modified', before: beforeRec, after: afterRec }]
        redoStackRef.current = []
      }
      void api.upsertDrawing(afterRec)
      drawingSyncBus.emit({
        kind: 'upsert',
        sourceSlotId: paneRef.current.slotId,
        ticker: paneRef.current.ticker,
        record: afterRec,
      })
    }
  }

  const handleUpdateSelectedText = (nextText: string) => {
    const cur = selectedDrawingRef.current
    const chart = chartRef.current
    if (!cur || !chart) return
    const [existing] = chart.getOverlays({ id: cur.id, groupId: 'user_drawings' })
    const beforeRec = existing ? overlayToRecord(existing, paneRef.current.ticker) : null
    chart.overrideOverlay({
      id: cur.id,
      groupId: 'user_drawings',
      extendData: nextText,
    })
    setSelectedDrawing({ ...cur, text: nextText })
    const [updated] = chart.getOverlays({ id: cur.id, groupId: 'user_drawings' })
    if (updated) {
      const afterRec = overlayToRecord(updated, paneRef.current.ticker)
      if (beforeRec) {
        undoStackRef.current = [...undoStackRef.current.slice(-29), { kind: 'modified', before: beforeRec, after: afterRec }]
        redoStackRef.current = []
      }
      void api.upsertDrawing(afterRec)
      drawingSyncBus.emit({
        kind: 'upsert',
        sourceSlotId: paneRef.current.slotId,
        ticker: paneRef.current.ticker,
        record: afterRec,
      })
    }
  }

  const handleShiftQuickRulerClick = (e: React.MouseEvent<HTMLDivElement>) => {
    if (replaySelectingCut) return
    if (!e.shiftKey) {
      if (quickRuler) setQuickRuler(null)
      return
    }
    const chart = chartRef.current
    const el = containerRef.current
    if (!chart || !el) return
    const rect = el.getBoundingClientRect()
    const x = e.clientX - rect.left
    const y = e.clientY - rect.top
    const converted = chart.convertFromPixel([{ x, y }], { paneId: 'candle_pane' })
    const pt = Array.isArray(converted) ? converted[0] : converted
    const price = typeof pt?.value === 'number' && Number.isFinite(pt.value) ? pt.value : null
    const dataList = chart.getDataList()
    const idx =
      typeof pt?.dataIndex === 'number' && Number.isFinite(pt.dataIndex)
        ? Math.max(0, Math.min(dataList.length - 1, Math.round(pt.dataIndex)))
        : dataList.length - 1
    const ts = typeof pt?.timestamp === 'number' ? pt.timestamp : (dataList[idx]?.timestamp ?? Date.now())
    if (price === null) return

    const sample = { x, y, price, ts, idx }
    setQuickRuler((prev) => (!prev || prev.p2 ? { p1: sample, p2: null } : { p1: prev.p1, p2: sample }))
  }

  const handleCloneSelectedDrawing = () => {
    const cur = selectedDrawingRef.current
    const chart = chartRef.current
    if (!cur || !chart) return
    const [existing] = chart.getOverlays({ id: cur.id, groupId: 'user_drawings' })
    if (!existing) return
    const clonedPoints = existing.points.map((pt) => ({
      ...pt,
      value: typeof pt.value === 'number' ? pt.value * 1.012 : pt.value,
    }))
    const newId = `clone_${Date.now()}_${Math.floor(Math.random() * 1000)}`
    const created = chart.createOverlay({
      id: newId,
      name: existing.name,
      groupId: 'user_drawings',
      paneId: existing.paneId || 'candle_pane',
      points: clonedPoints,
      styles: (existing.styles as Record<string, unknown> | undefined) ?? undefined,
      extendData: existing.extendData ?? undefined,
      lock: false,
      visible: true,
      mode: existing.mode,
      ...attachDrawingCallbacks(false),
    })
    if (typeof created === 'string') {
      const [ov] = chart.getOverlays({ id: created, groupId: 'user_drawings' })
      if (ov) {
        const rec = overlayToRecord(ov, paneRef.current.ticker)
        undoStackRef.current = [...undoStackRef.current.slice(-29), { kind: 'created', record: rec }]
        redoStackRef.current = []
        void api.upsertDrawing(rec)
        drawingSyncBus.emit({
          kind: 'upsert',
          sourceSlotId: paneRef.current.slotId,
          ticker: paneRef.current.ticker,
          record: rec,
        })
        setSelectedDrawing(extractSelectedState(ov))
      }
    }
  }

  // ─── Interactive Scissor Curtain Handlers (Bar Replay) ────────────────────

  const resolveTimestampAtX = (x: number): number | null => {
    const chart = chartRef.current
    if (!chart) return null
    const dataList = chart.getDataList()
    if (dataList.length === 0) return null

    const converted = chart.convertFromPixel([{ x }], { paneId: 'candle_pane' })
    const pt = Array.isArray(converted) ? converted[0] : converted
    if (typeof pt?.timestamp === 'number' && Number.isFinite(pt.timestamp)) {
      return pt.timestamp
    }
    if (typeof pt?.dataIndex === 'number' && Number.isFinite(pt.dataIndex)) {
      const clampedIdx = Math.max(1, Math.min(dataList.length - 1, Math.round(pt.dataIndex)))
      return dataList[clampedIdx]?.timestamp ?? null
    }
    return dataList[Math.max(1, Math.floor(dataList.length / 2))]?.timestamp ?? null
  }

  // Initialize Scissor Curtain cleanly at 55% width whenever cut-picking starts
  useEffect(() => {
    if (!isActive || !replaySelectingCut) return
    const el = containerRef.current
    if (!el) return
    const rect = el.getBoundingClientRect()
    const x = Math.max(24, Math.round(rect.width * 0.55))
    if (curtainLineRef.current) {
      curtainLineRef.current.style.transform = `translate3d(${x}px, 0, 0)`
      curtainLineRef.current.style.opacity = '1'
    }
    if (curtainMaskRef.current) {
      curtainMaskRef.current.style.left = `${x}px`
      curtainMaskRef.current.style.opacity = '1'
    }
    const ts = resolveTimestampAtX(x)
    curtainHoverTsRef.current = ts
    if (curtainBadgeRef.current) {
      curtainBadgeRef.current.textContent =
        ts !== null ? `✂ ${formatScissorDate(ts, paneRef.current.interval)}` : '✂ Di chuyển chuột để chọn điểm cắt'
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isActive, replaySelectingCut])

  const handleCurtainPointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const el = containerRef.current
    if (!el) return
    const rect = el.getBoundingClientRect()
    const x = Math.max(8, Math.min(e.clientX - rect.left, Math.max(8, rect.width - 68)))

    if (curtainLineRef.current) {
      curtainLineRef.current.style.transform = `translate3d(${x}px, 0, 0)`
      curtainLineRef.current.style.opacity = '1'
    }
    if (curtainMaskRef.current) {
      curtainMaskRef.current.style.left = `${x}px`
      curtainMaskRef.current.style.opacity = '1'
    }

    const ts = resolveTimestampAtX(x)
    curtainHoverTsRef.current = ts
    if (curtainBadgeRef.current) {
      curtainBadgeRef.current.textContent =
        ts !== null ? `✂ ${formatScissorDate(ts, paneRef.current.interval)}` : '✂ Chọn nến cắt'
    }
  }

  const handleCurtainClick = (e: React.MouseEvent<HTMLDivElement>) => {
    e.stopPropagation()
    const el = containerRef.current
    if (!el) return
    const rect = el.getBoundingClientRect()
    const x = Math.max(8, Math.min(e.clientX - rect.left, Math.max(8, rect.width - 68)))
    const ts = resolveTimestampAtX(x) ?? curtainHoverTsRef.current
    if (ts === null) return

    if (replayActiveRef.current) {
      void jumpReplay(ts)
    } else {
      void startReplay(ts)
    }
  }

  // ─── Right-Click Context Menu & Double-Click Y-Axis Auto-fit ──────────────

  const handleContextMenu = (e: React.MouseEvent<HTMLDivElement>) => {
    e.preventDefault()
    onActivate()
    const chart = chartRef.current
    const el = containerRef.current
    if (!chart || !el) return

    const rect = el.getBoundingClientRect()
    const localX = e.clientX - rect.left
    const localY = e.clientY - rect.top
    const hasBars = chart.getDataList().length > 0
    const candleMainSize = chart.getSize('candle_pane', 'main')
    const candleTopPx = candleMainSize?.top ?? 0
    const candleBottomPx =
      candleMainSize && candleMainSize.height > 0
        ? candleMainSize.top + candleMainSize.height
        : candlePaneAnchor.candleHeightPx > 0
          ? candlePaneAnchor.candleHeightPx
          : rect.height
    const isInsideCandlePane = localY >= candleTopPx && localY <= candleBottomPx
    const converted = chart.convertFromPixel([{ x: localX, y: localY }], { paneId: 'candle_pane' })
    const pt = Array.isArray(converted) ? converted[0] : converted
    const rawValue = typeof pt?.value === 'number' && Number.isFinite(pt.value) ? pt.value : null
    const price =
      hasBars &&
      isInsideCandlePane &&
      rawValue !== null &&
      (isSyntheticFormulaTicker(pane.ticker) || rawValue > 0)
        ? rawValue
        : null
    const timestamp = hasBars ? resolveTimestampAtX(localX) : null
    const prec = chart.getSymbol()?.pricePrecision ?? 0
    const priceLabel =
      price !== null
        ? price.toLocaleString('en-US', {
            minimumFractionDigits: prec,
            maximumFractionDigits: prec,
          })
        : '—'

    setContextMenu({
      x: e.clientX,
      y: e.clientY,
      price,
      timestamp,
      priceLabel,
      hasSelectedDrawing: Boolean(selectedDrawingRef.current),
    })
  }

  const handleCanvasDoubleClick = (e: React.MouseEvent<HTMLDivElement>) => {
    const el = containerRef.current
    if (!el) return
    const rect = el.getBoundingClientRect()
    const localX = e.clientX - rect.left
    // Right Y-axis strip (approx. right 78px): TradingView Auto-fit Y-axis!
    if (localX >= rect.width - 78) {
      handleAutoFitYAxis()
    }
  }

  const shortSymbol = pane.ticker.includes(':') ? pane.ticker.split(':')[1] : pane.ticker
  const exchangeCode = pane.ticker.includes(':') ? pane.ticker.split(':')[0] : ''

  return (
    <div
      ref={rootRef}
      data-slot-id={pane.slotId}
      onMouseDown={onActivate}
      onContextMenu={handleContextMenu}
      className="relative flex flex-col w-full h-full min-w-0 min-h-0 overflow-hidden"
      style={{
        backgroundColor: 'var(--tv-bg-chart)',
        outline: isMultiPane && isActive ? '1.5px solid var(--tv-accent)' : '1px solid var(--tv-border)',
        outlineOffset: '-1.5px',
      }}
    >
      {/* Multi-Chart Pane Header Strip: clear Symbol + independent Timeframe switcher per pane */}
      {isMultiPane && (
        <div
          className="flex items-center justify-between gap-1.5 px-2 shrink-0 select-none"
          style={{
            height: 24,
            backgroundColor: isActive
              ? 'color-mix(in srgb, var(--tv-accent) 12%, var(--tv-bg-panel))'
              : 'var(--tv-bg-panel)',
            borderBottom: '1px solid var(--tv-border)',
          }}
        >
          <div className="flex items-center gap-1.5 min-w-0 text-[11px]">
            <span className="font-semibold truncate">{shortSymbol}</span>
            {exchangeCode && (
              <span className="text-[10px]" style={{ color: 'var(--tv-text-secondary)' }}>
                {exchangeCode}
              </span>
            )}
            <span
              className="px-1 py-0 rounded text-[10px] font-semibold"
              style={{ backgroundColor: 'var(--tv-accent-soft)', color: 'var(--tv-accent)' }}
            >
              {pane.interval === '1h' ? '1H' : pane.interval === '4h' ? '4H' : pane.interval}
            </span>
          </div>

          <div className="flex items-center gap-0.5 shrink-0">
            {MULTI_PANE_INTERVALS.map((iv) => (
              <button
                key={iv}
                type="button"
                onClick={(e) => {
                  e.stopPropagation()
                  onActivate()
                  setActiveInterval(iv, pane.slotId)
                }}
                className="px-1 py-0 rounded text-[10px] border-0 cursor-pointer bg-transparent"
                style={{
                  color: pane.interval === iv ? 'var(--tv-accent)' : 'var(--tv-text-secondary)',
                  backgroundColor: pane.interval === iv ? 'var(--tv-accent-soft)' : 'transparent',
                  fontWeight: pane.interval === iv ? 600 : 400,
                }}
              >
                {iv === '1h' ? '1H' : iv === '4h' ? '4H' : iv}
              </button>
            ))}
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation()
                toggleMaximizeSlot(pane.slotId)
              }}
              className="ml-1 p-0.5 rounded border-0 cursor-pointer bg-transparent text-[var(--tv-text-secondary)] hover:text-[var(--tv-accent)]"
              title={maximizedSlotId === pane.slotId ? 'Thu gọn về lưới (Alt+Enter)' : 'Phóng to ô này (Alt+Enter)'}
              aria-label={maximizedSlotId === pane.slotId ? 'Thu gọn ô biểu đồ' : 'Phóng to ô biểu đồ'}
            >
              {maximizedSlotId === pane.slotId ? (
                <Minimize2 className="w-3 h-3" />
              ) : (
                <Maximize2 className="w-3 h-3" />
              )}
            </button>
          </div>
        </div>
      )}

      {/* Dedicated Normal-Flow `ChartQuickStrip` Above `<canvas>` (`0.0%` DOM-over-Canvas Overlap!) */}
      {(() => {
        const isBlindUnrevealedNow = Boolean(
          (replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed) ||
            pane.ticker.startsWith('MÃ ẨN'),
        )
        const rawShort = (pane.ticker.split(':').pop() ?? pane.ticker).trim().toUpperCase()
        const canShowPlanNote =
          !isBlindUnrevealedNow &&
          !isSyntheticFormulaTicker(pane.ticker) &&
          rawShort !== 'VNINDEX' &&
          rawShort !== 'VN30'
        const savedNote = canShowPlanNote
          ? resolveSymbolPlanNote(symbolPlanNotes, pane.ticker)
          : null
        const fmtNoteVnd = (v: number | null) =>
          v && v > 0 ? formatPlanPriceLabel(v, pane.ticker) : null
        const openEditor = (ev: React.MouseEvent) => {
          ev.stopPropagation()
          if (!planNotePopoverOpen) {
            setPlanDraftStance(savedNote?.stance ?? 'BUY_WATCH')
            setPlanDraftTrigger(
              savedNote?.triggerPriceVnd ? String(savedNote.triggerPriceVnd) : '',
            )
            setPlanDraftSl(savedNote?.stopLossVnd ? String(savedNote.stopLossVnd) : '')
            setPlanDraftTp(savedNote?.targetPriceVnd ? String(savedNote.targetPriceVnd) : '')
            setPlanDraftText(savedNote?.noteVi ?? '')
          }
          setPlanNotePopoverOpen((v) => !v)
        }
        const parseOptVnd = (s: string): number | null => {
          const c = s.replace(/[,_\sđĐ]/g, '').trim()
          if (!c) return null
          const n = Number(c)
          return Number.isFinite(n) && n > 0 ? Math.round(n * 100) / 100 : null
        }

        const activeRealCamp =
          !isBlindUnrevealedNow &&
          inspectedRealCampaign &&
          inspectedRealCampaign.symbol.toUpperCase() === rawShort
            ? inspectedRealCampaign
            : null

        const activeAutoCamp =
          !isBlindUnrevealedNow &&
          inspectedAutonomousCampaign &&
          inspectedAutonomousCampaign.campaign.ticker.toUpperCase() === pane.ticker.toUpperCase() &&
          pane.interval === '1D'
            ? inspectedAutonomousCampaign
            : null

        const isCandleMaximized = pane.maximizedPaneId === 'candle_pane'
        const showZenRestoreHere =
          proZenMode && (!isMultiPane || pane.slotId === activeSlotId)

        return (
          <div
            data-testid="chart-quick-strip"
            className="relative z-25 flex items-center justify-between gap-1.5 px-2 shrink-0 select-none text-[11px]"
            style={{
              height: 25,
              backgroundColor: 'var(--tv-bg-panel)',
              borderBottom: '1px solid var(--tv-border)',
            }}
          >
            {/* Left Cluster: Zen Restore + Sticky Plan Note + Compare Chips + Historical/16y Campaign Summary */}
            <div className="flex items-center gap-1.5 min-w-0 flex-1">
              {showZenRestoreHere && (
                <button
                  type="button"
                  data-testid="pro-zen-restore-pill"
                  onClick={(e) => {
                    e.stopPropagation()
                    toggleZenChartMode()
                  }}
                  className="inline-flex items-center gap-1 h-[20px] px-2 rounded text-[11px] font-semibold cursor-pointer shrink-0"
                  style={{
                    backgroundColor: 'var(--tv-bg-elevated)',
                    border: '1px solid var(--tv-accent)',
                    color: 'var(--tv-text-primary)',
                  }}
                  title={`Thoát chế độ Zen Chart và khôi phục các thanh công cụ (${formatShortcut('Z', { alt: true })})`}
                  aria-label="Thoát chế độ Zen Chart"
                >
                  <span>📈 Thoát Zen Chart ({formatShortcut('Z', { alt: true })})</span>
                </button>
              )}

              {canShowPlanNote && (
                <div
                  ref={planPopoverWrapRef}
                  data-testid="chart-sticky-plan-note"
                  className="relative inline-flex items-center min-w-0 max-w-full"
                >
                  {savedNote ? (
                    <div
                      className={`inline-flex items-center gap-1 h-[20px] px-1.5 rounded text-[11px] min-w-0 ${
                        isMultiPane ? 'max-w-[180px]' : 'max-w-[440px]'
                      }`}
                      style={{
                        backgroundColor: 'var(--tv-bg-elevated)',
                        border:
                          savedNote.stance === 'TRIM_WATCH'
                            ? '1px solid rgba(245, 158, 11, 0.55)'
                            : '1px solid rgba(8, 153, 129, 0.55)',
                        color: 'var(--tv-text-primary)',
                      }}
                      title={`Kế hoạch @${rawShort} [${planNoteStanceShortVi(savedNote.stance)}]${savedNote.noteVi ? `: ${savedNote.noteVi}` : ''}`}
                    >
                      <span className="truncate tabular-nums">
                        📌 <strong>{isMultiPane ? `@${rawShort}` : `Kế hoạch @${rawShort}`}</strong>{' '}
                        [{planNoteStanceShortVi(savedNote.stance)}
                        {!isMultiPane && fmtNoteVnd(savedNote.triggerPriceVnd)
                          ? ` · Mốc ${fmtNoteVnd(savedNote.triggerPriceVnd)}`
                          : ''}
                        {!isMultiPane && fmtNoteVnd(savedNote.stopLossVnd)
                          ? ` · SL ${fmtNoteVnd(savedNote.stopLossVnd)}`
                          : ''}
                        {!isMultiPane && fmtNoteVnd(savedNote.targetPriceVnd)
                          ? ` · TP ${fmtNoteVnd(savedNote.targetPriceVnd)}`
                          : ''}
                        ]{savedNote.noteVi ? `: ${savedNote.noteVi}` : ''}
                      </span>
                      <button
                        type="button"
                        data-testid="chart-sticky-plan-note-edit-btn"
                        onClick={openEditor}
                        className="inline-flex items-center gap-0.5 px-1 py-0 rounded text-[11px] font-semibold border-0 bg-transparent cursor-pointer shrink-0"
                        style={{ color: 'var(--tv-accent-text)' }}
                        title={`Sửa ghi chú kế hoạch @${rawShort}`}
                        aria-label={`Sửa ghi chú kế hoạch ${rawShort}`}
                      >
                        <Pencil className="w-3 h-3" />
                        {!isMultiPane && <span>Sửa</span>}
                      </button>
                    </div>
                  ) : (
                    <button
                      type="button"
                      data-testid="chart-sticky-plan-note-add-btn"
                      onClick={openEditor}
                      className="inline-flex items-center gap-1 h-[20px] px-1.5 rounded text-[11px] font-semibold border cursor-pointer shrink-0 hover:opacity-100"
                      style={{
                        backgroundColor: 'var(--tv-bg-elevated)',
                        borderColor: 'var(--tv-border)',
                        color: 'var(--tv-text-secondary)',
                      }}
                      title={`Ghim ghi chú kế hoạch chiến thuật & đường mốc giá cho @${rawShort}`}
                      aria-label={`Thêm ghi chú kế hoạch cho ${rawShort}`}
                    >
                      <Pin className="w-3 h-3 text-[#2962FF]" />
                      <span>{isMultiPane ? `+ KH @${rawShort}` : `+ Ghi kế hoạch @${rawShort}`}</span>
                    </button>
                  )}

                  {planNotePopoverOpen && (
                    <form
                      data-testid="chart-plan-note-popover"
                      onSubmit={(e) => {
                        e.preventDefault()
                        const triggerPriceVnd = parseOptVnd(planDraftTrigger)
                        const stopLossVnd = parseOptVnd(planDraftSl)
                        const targetPriceVnd = parseOptVnd(planDraftTp)
                        const noteVi = planDraftText.trim()
                        if (
                          !noteVi &&
                          triggerPriceVnd === null &&
                          stopLossVnd === null &&
                          targetPriceVnd === null
                        ) {
                          deleteSymbolPlanNote(pane.ticker)
                          setPlanNotePopoverOpen(false)
                          pushToast('info', `Đã gỡ kế hoạch @${rawShort}`)
                          return
                        }
                        upsertSymbolPlanNote({
                          ticker: pane.ticker,
                          stance: planDraftStance,
                          triggerPriceVnd,
                          stopLossVnd,
                          targetPriceVnd,
                          noteVi,
                        })
                        setPlanNotePopoverOpen(false)
                        pushToast('success', `📌 Đã lưu kế hoạch @${rawShort} lên biểu đồ!`)
                      }}
                      className="absolute top-full left-0 mt-1 z-40 w-80 rounded-md p-2.5 shadow-2xl space-y-2 text-[11px]"
                      style={{
                        backgroundColor: 'var(--tv-bg-elevated)',
                        border: '1px solid var(--tv-border)',
                        color: 'var(--tv-text-primary)',
                      }}
                    >
                      <div className="flex items-center justify-between gap-2">
                        <span className="font-bold">📌 Kế hoạch @{rawShort}</span>
                        <select
                          aria-label={`Trạng thái kế hoạch đồ thị ${rawShort}`}
                          value={planDraftStance}
                          onChange={(e) =>
                            setPlanDraftStance(e.target.value as SymbolPlanNoteStance)
                          }
                          className="px-1.5 py-0.5 rounded text-[11px] font-semibold"
                          style={{
                            backgroundColor: 'var(--tv-bg-input)',
                            color: 'var(--tv-text-primary)',
                            border: '1px solid var(--tv-border)',
                          }}
                        >
                          <option value="BUY_WATCH">🎯 Canh mua</option>
                          <option value="HOLD">🛡️ Nắm giữ</option>
                          <option value="TRIM_WATCH">✂️ Canh hạ / Chốt</option>
                          <option value="OBSERVE">👀 Quan sát</option>
                        </select>
                      </div>
                      <div className="grid grid-cols-3 gap-1 tabular-nums">
                        <input
                          type="text"
                          inputMode="numeric"
                          aria-label="Mốc giá kích hoạt trên đồ thị (VND)"
                          value={planDraftTrigger}
                          onChange={(e) => setPlanDraftTrigger(e.target.value)}
                          placeholder="Kích hoạt (đ)"
                          className="px-1.5 py-1 rounded text-[11px]"
                          style={{
                            backgroundColor: 'var(--tv-bg-input)',
                            color: 'var(--tv-text-primary)',
                            border: '1px solid var(--tv-border)',
                          }}
                        />
                        <input
                          type="text"
                          inputMode="numeric"
                          aria-label="Cắt lỗ kế hoạch trên đồ thị (VND)"
                          value={planDraftSl}
                          onChange={(e) => setPlanDraftSl(e.target.value)}
                          placeholder="SL (đ)"
                          className="px-1.5 py-1 rounded text-[11px]"
                          style={{
                            backgroundColor: 'var(--tv-bg-input)',
                            color: 'var(--tv-text-primary)',
                            border: '1px solid var(--tv-border)',
                          }}
                        />
                        <input
                          type="text"
                          inputMode="numeric"
                          aria-label="Mục tiêu TP trên đồ thị (VND)"
                          value={planDraftTp}
                          onChange={(e) => setPlanDraftTp(e.target.value)}
                          placeholder="TP (đ)"
                          className="px-1.5 py-1 rounded text-[11px]"
                          style={{
                            backgroundColor: 'var(--tv-bg-input)',
                            color: 'var(--tv-text-primary)',
                            border: '1px solid var(--tv-border)',
                          }}
                        />
                      </div>
                      <input
                        type="text"
                        aria-label="Ghi chú 1 dòng trên đồ thị"
                        value={planDraftText}
                        onChange={(e) => setPlanDraftText(e.target.value)}
                        placeholder="Ghi chú chiến thuật 1 dòng..."
                        className="w-full px-2 py-1 rounded text-[11px]"
                        style={{
                          backgroundColor: 'var(--tv-bg-input)',
                          color: 'var(--tv-text-primary)',
                          border: '1px solid var(--tv-border)',
                        }}
                      />
                      <div className="flex items-center justify-between gap-1.5">
                        {savedNote ? (
                          <button
                            type="button"
                            onClick={() => {
                              deleteSymbolPlanNote(pane.ticker)
                              setPlanNotePopoverOpen(false)
                              pushToast('info', `Đã gỡ kế hoạch @${rawShort}`)
                            }}
                            className="px-2 py-1 rounded text-[11px] font-semibold border bg-transparent cursor-pointer"
                            style={{
                              borderColor: 'var(--tv-border)',
                              color: 'var(--tv-down-text)',
                            }}
                          >
                            Xóa
                          </button>
                        ) : (
                          <span />
                        )}
                        <div className="flex items-center gap-1">
                          <button
                            type="button"
                            onClick={() => setPlanNotePopoverOpen(false)}
                            className="px-2 py-1 rounded text-[11px] border bg-transparent cursor-pointer"
                            style={{
                              borderColor: 'var(--tv-border)',
                              color: 'var(--tv-text-secondary)',
                            }}
                          >
                            Đóng
                          </button>
                          <button
                            type="submit"
                            className="px-2.5 py-1 rounded text-[11px] font-bold bg-[#089981] text-white border-0 cursor-pointer"
                          >
                            Lưu
                          </button>
                        </div>
                      </div>
                    </form>
                  )}
                </div>
              )}

              {/* Overflow-scrollable Secondary Chips (Compare + Campaign Jump Summaries) */}
              <div className="flex items-center gap-1.5 min-w-0 overflow-x-auto no-scrollbar whitespace-nowrap">
                {(compareTickers ?? []).map((tk, idx) => (
                  <span
                    key={tk}
                    className="inline-flex items-center gap-1 h-[20px] px-1.5 rounded text-[11px] font-semibold shrink-0"
                    style={{
                      backgroundColor: 'var(--tv-bg-elevated)',
                      border: `1px solid ${COMPARE_COLORS[idx % COMPARE_COLORS.length]}`,
                      color: COMPARE_COLORS[idx % COMPARE_COLORS.length],
                    }}
                  >
                    <span>vs {tk.includes(':') ? tk.split(':')[1] : tk}</span>
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation()
                        removeCompareTicker(tk, pane.slotId)
                      }}
                      className="border-0 bg-transparent p-0 cursor-pointer text-current leading-none"
                      aria-label={`Gỡ so sánh ${tk}`}
                      title={`Gỡ mã so sánh ${tk}`}
                    >
                      ×
                    </button>
                  </span>
                ))}

                {activeRealCamp && (
                  <div
                    data-testid="quick-strip-real-campaign-chip"
                    className="inline-flex items-center gap-1.5 h-[20px] px-2 rounded text-[11px] shrink-0"
                    style={{
                      backgroundColor: 'var(--tv-bg-elevated)',
                      border: '1px solid var(--tv-border)',
                      color: 'var(--tv-text-primary)',
                    }}
                    title={activeRealCamp.summaryNoteVi}
                  >
                    <span className="font-bold">
                      🪞 Chiến Dịch {activeRealCamp.symbol} ({activeRealCamp.entryDate} →{' '}
                      {activeRealCamp.exitDate ?? 'Đang mở'})
                    </span>
                    <strong
                      className="tabular-nums"
                      style={{
                        color:
                          activeRealCamp.realizedNetPnlVnd >= 0
                            ? 'var(--tv-up-text)'
                            : 'var(--tv-down-text)',
                      }}
                    >
                      {activeRealCamp.realizedNetPnlVnd >= 0 ? '+' : ''}
                      {(activeRealCamp.realizedNetPnlVnd / 1_000_000).toFixed(2)}tr (
                      {activeRealCamp.realizedReturnPct.toFixed(1)}%)
                    </strong>
                    {!isMultiPane &&
                      activeRealCamp.mistakeCodes.slice(0, 2).map((mc) => (
                        <span
                          key={mc}
                          title={formatMistakeChipVi(mc)}
                          className="px-1 rounded text-[11px] font-bold bg-[#F23645]/20"
                          style={{ color: 'var(--tv-down-text)' }}
                        >
                          {mc.slice(0, 3)}
                        </span>
                      ))}
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation()
                        openLabTool('dojo_t2')
                        void startRealCampaignDojoReplay(
                          activeRealCamp.canonicalTicker,
                          activeRealCamp.entryDate,
                        )
                      }}
                      className="px-1.5 py-0 rounded text-[11px] font-semibold bg-[#2962FF] text-white border-0 cursor-pointer"
                      title="Đánh lại chiến dịch này trong Phòng Tập Mù Dojo"
                    >
                      🥋 Dojo
                    </button>
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation()
                        inspectRealCampaignOnChart(null)
                      }}
                      className="px-1 py-0 rounded text-[11px] border-0 bg-transparent cursor-pointer"
                      style={{ color: 'var(--tv-text-secondary)' }}
                      aria-label="Đóng ghim chiến dịch trên biểu đồ"
                      title="Đóng ghim chiến dịch"
                    >
                      ✕
                    </button>
                  </div>
                )}

                {activeAutoCamp && (() => {
                  const camp = activeAutoCamp.campaign
                  const evs = activeAutoCamp.events
                  const focusedIdx = Math.max(
                    0,
                    evs.findIndex((e) => e.seq === activeAutoCamp.focusedSeq),
                  )
                  const focusedEv = evs[focusedIdx] ?? evs[0]
                  if (!focusedEv) return null
                  return (
                    <div
                      data-testid="quick-strip-autonomous-campaign-chip"
                      className="inline-flex items-center gap-1.5 h-[20px] px-2 rounded text-[11px] shrink-0 tabular-nums"
                      style={{
                        backgroundColor: 'var(--tv-bg-elevated)',
                        border: '1px solid var(--tv-border)',
                        color: 'var(--tv-text-primary)',
                      }}
                      title={focusedEv.rationaleVi}
                    >
                      <span className="font-bold text-[#2962FF]">
                        🏛️ 16 Năm #{focusedEv.seq}
                      </span>
                      <span className="font-semibold">
                        {camp.ticker} · {focusedEv.date} · {focusedEv.trancheLabel}
                      </span>
                      <span
                        className="font-bold"
                        style={{
                          color:
                            camp.netPnlVnd >= 0 ? 'var(--tv-up-text)' : 'var(--tv-down-text)',
                        }}
                      >
                        {camp.returnPct >= 0 ? '+' : ''}
                        {camp.returnPct.toFixed(1)}%
                      </span>
                      <button
                        type="button"
                        onClick={() => {
                          const buyEv = evs.find((e) => e.actionKind === 'BUY_LO_1') ?? evs[0]
                          const sigTs =
                            buyEv?.signalBarTsMs && buyEv.signalBarTsMs < camp.entryTimestampMs
                              ? buyEv.signalBarTsMs
                              : null
                          openLabTool('dojo_t2')
                          void startCampaignDojoBlindDrill(camp, sigTs)
                        }}
                        className="px-1.5 py-0 rounded text-[11px] font-semibold border cursor-pointer"
                        style={{
                          backgroundColor: 'rgba(139, 92, 246, 0.16)',
                          borderColor: 'rgba(167, 139, 250, 0.45)',
                          color: 'var(--tv-purple-text)',
                        }}
                        title="Luyện Tập Mù Chiến Dịch Này (Dojo Replay)"
                      >
                        🥋 Dojo
                      </button>
                      <button
                        type="button"
                        disabled={focusedIdx <= 0}
                        onClick={() => stepAutonomousCampaignEvent(-1, pane.slotId)}
                        className="px-1 py-0 rounded text-[11px] border bg-transparent cursor-pointer disabled:opacity-40"
                        style={{ borderColor: 'var(--tv-border)', color: 'var(--tv-text-primary)' }}
                        title="Bút toán trước"
                        aria-label="Bút toán trước"
                      >
                        ◀
                      </button>
                      <span style={{ color: 'var(--tv-text-secondary)' }}>
                        {focusedIdx + 1}/{evs.length}
                      </span>
                      <button
                        type="button"
                        disabled={focusedIdx >= evs.length - 1}
                        onClick={() => stepAutonomousCampaignEvent(1, pane.slotId)}
                        className="px-1 py-0 rounded text-[11px] border bg-transparent cursor-pointer disabled:opacity-40"
                        style={{ borderColor: 'var(--tv-border)', color: 'var(--tv-text-primary)' }}
                        title="Bút toán tiếp theo"
                        aria-label="Bút toán tiếp theo"
                      >
                        ▶
                      </button>
                      <button
                        type="button"
                        onClick={clearAutonomousCampaignOverlay}
                        className="px-1 py-0 rounded text-[11px] border-0 bg-transparent cursor-pointer"
                        style={{ color: 'var(--tv-text-secondary)' }}
                        title="Ẩn lớp phủ soi chiến dịch"
                        aria-label="Ẩn lớp phủ soi chiến dịch"
                      >
                        ✕
                      </button>
                    </div>
                  )
                })()}
              </div>
            </div>

            {/* Right Cluster: Reference VN Band Summary + Data Source Badge + Main Candle Pane `[⤢ / ⤡]` Maximize */}
            <div className="flex items-center gap-1.5 shrink-0">
              {!isMultiPane &&
                !isBlindUnrevealedNow &&
                vnBand &&
                isVietnamTicker(pane.ticker) &&
                ['1m', '5m', '15m', '30m', '1h', '4h', '1D'].includes(pane.interval) && (() => {
                  const prec = guessPrecision(pane.ticker).pricePrecision
                  const fmtBand = (val: number) =>
                    val.toLocaleString('en-US', {
                      minimumFractionDigits: prec,
                      maximumFractionDigits: prec,
                    })
                  return (
                    <span
                      className="hidden xl:inline-flex items-center gap-1.5 px-1.5 py-0 rounded tabular-nums text-[11px]"
                      style={{
                        backgroundColor: 'var(--tv-bg-elevated)',
                        border: '1px solid var(--tv-border)',
                      }}
                    >
                      <span style={{ color: 'var(--tv-vn-ceil)' }}>Trần {fmtBand(vnBand.ceiling)}</span>
                      <span style={{ color: 'var(--tv-vn-ref)' }}>TC {fmtBand(vnBand.reference)}</span>
                      <span style={{ color: 'var(--tv-vn-floor)' }}>Sàn {fmtBand(vnBand.floor)}</span>
                    </span>
                  )
                })()}
              {dataSourceBadge && (
                <span
                  className="px-1.5 py-0 rounded text-[11px] font-medium"
                  style={{
                    backgroundColor:
                      dataSourceBadge === 'REPLAY'
                        ? 'var(--tv-accent)'
                        : 'var(--tv-bg-elevated)',
                    color: dataSourceBadge === 'REPLAY' ? '#FFFFFF' : 'var(--tv-text-secondary)',
                    border: '1px solid var(--tv-border)',
                  }}
                >
                  {dataSourceBadge}
                </span>
              )}
              <button
                type="button"
                data-testid="pane-window-maximize-candle_pane"
                aria-pressed={isCandleMaximized}
                aria-label={
                  isCandleMaximized
                    ? 'Khôi phục các khung chỉ báo phụ'
                    : 'Phóng to khung nến chính 100%'
                }
                title={
                  isCandleMaximized
                    ? 'Khôi phục các khung chỉ báo phụ (⤡)'
                    : 'Phóng to khung nến chính 100% (⤢)'
                }
                onClick={(e) => {
                  e.stopPropagation()
                  toggleChartSubPaneMaximized(pane.slotId, 'candle_pane')
                }}
                className="inline-flex items-center justify-center w-5 h-5 rounded border cursor-pointer p-0"
                style={{
                  backgroundColor: isCandleMaximized ? 'var(--tv-accent-soft)' : 'var(--tv-bg-elevated)',
                  borderColor: isCandleMaximized ? 'var(--tv-accent)' : 'var(--tv-border)',
                  color: isCandleMaximized ? 'var(--tv-accent)' : 'var(--tv-text-secondary)',
                }}
              >
                {isCandleMaximized ? (
                  <Minimize2 aria-hidden="true" className="w-3 h-3" />
                ) : (
                  <Maximize2 aria-hidden="true" className="w-3 h-3" />
                )}
              </button>
            </div>
          </div>
        )
      })()}

      {/* Main Chart Body Container */}
      {/* unslop-anything-ignore clickable-div */}
      <div
        className="relative flex-1 min-w-0 min-h-0 overflow-hidden"
        onClick={handleShiftQuickRulerClick}
        onDoubleClick={handleCanvasDoubleClick}
        onMouseLeave={() => crosshairBus.publish(pane.slotId, null)}
      >
        {/* Keyboard-accessible Indicator Legend Controls (visually hidden until focused, fixes `BUG-035`) */}
        {pane.indicators.length > 0 && (
          <div
            role="region"
            aria-label={`Chỉ báo trên ${pane.ticker}`}
            className="sr-only focus-within:not-sr-only focus-within:absolute focus-within:top-1 focus-within:left-2 focus-within:z-30 focus-within:flex focus-within:flex-wrap focus-within:gap-1 focus-within:p-1 focus-within:rounded"
            style={{ backgroundColor: 'var(--tv-bg-panel)', border: '1px solid var(--tv-border)' }}
          >
            {pane.indicators.map((ind) => (
              <span key={ind.id} className="inline-flex items-center gap-0.5 text-[11px]">
                <span className="font-semibold px-1">{ind.name}</span>
                <button
                  type="button"
                  className="tv-btn h-5 px-1 text-[11px]"
                  aria-label={`${ind.visible ? 'Ẩn' : 'Hiện'} chỉ báo ${ind.name}`}
                  onClick={() => updateIndicatorInActivePane(ind.id, { visible: !ind.visible }, pane.slotId)}
                >
                  {ind.visible ? 'Ẩn' : 'Hiện'}
                </button>
                <button
                  type="button"
                  className="tv-btn h-5 px-1 text-[11px]"
                  aria-label={`Cài đặt chỉ báo ${ind.name}`}
                  onClick={() => openIndicatorSettings(pane.slotId, ind.id)}
                >
                  Cài đặt
                </button>
                <button
                  type="button"
                  className="tv-btn h-5 px-1 text-[11px]"
                  aria-label={`Xóa chỉ báo ${ind.name}`}
                  onClick={() => removeIndicatorFromActivePane(ind.id, pane.slotId)}
                >
                  Xóa
                </button>
              </span>
            ))}
          </div>
        )}

        {/* TradingView Sub-Pane Window Controls Overlay (`[↑] [↓] [⌄/⌃] [⤢/⤡] [✕]`) */}
        {subPaneBars.map((sub) => (
          /* unslop-anything-ignore clickable-div */
          <div
            key={sub.specId}
            role="toolbar"
            aria-label={`Điều khiển cửa sổ khung phụ ${sub.name}`}
            data-testid={`subpane-window-bar-${sub.specId}`}
            onMouseDown={(e) => e.stopPropagation()}
            onClick={(e) => e.stopPropagation()}
            onDoubleClick={(e) => e.stopPropagation()}
            className="absolute z-15 inline-flex items-center gap-0.5 px-0.5 py-0.5 rounded select-none"
            style={{
              top: `${Math.max(1, sub.topPx + 2)}px`,
              right: `${sub.rightPx}px`,
              backgroundColor: 'color-mix(in srgb, var(--tv-bg-panel) 86%, transparent)',
              border: '1px solid color-mix(in srgb, var(--tv-border) 80%, transparent)',
            }}
          >
            <button
              type="button"
              data-testid={`subpane-move-up-${sub.specId}`}
              disabled={!sub.canMoveUp}
              aria-label={`Chuyển khung ${sub.name} lên trên`}
              title={`Chuyển khung ${sub.name} lên trên`}
              onClick={() => moveSubPaneIndicator(pane.slotId, sub.specId, 'up')}
              className="inline-flex items-center justify-center w-[18px] h-[16px] rounded border-0 bg-transparent hover:bg-[var(--tv-hover)] cursor-pointer p-0 disabled:opacity-30 disabled:cursor-not-allowed"
              style={{ color: 'var(--tv-text-secondary)' }}
            >
              <ArrowUp aria-hidden="true" className="w-3 h-3" />
            </button>
            <button
              type="button"
              data-testid={`subpane-move-down-${sub.specId}`}
              disabled={!sub.canMoveDown}
              aria-label={`Chuyển khung ${sub.name} xuống dưới`}
              title={`Chuyển khung ${sub.name} xuống dưới`}
              onClick={() => moveSubPaneIndicator(pane.slotId, sub.specId, 'down')}
              className="inline-flex items-center justify-center w-[18px] h-[16px] rounded border-0 bg-transparent hover:bg-[var(--tv-hover)] cursor-pointer p-0 disabled:opacity-30 disabled:cursor-not-allowed"
              style={{ color: 'var(--tv-text-secondary)' }}
            >
              <ArrowDown aria-hidden="true" className="w-3 h-3" />
            </button>
            <button
              type="button"
              data-testid={`subpane-collapse-${sub.specId}`}
              aria-pressed={sub.collapsed}
              aria-label={
                sub.collapsed
                  ? `Mở rộng lại khung chỉ báo ${sub.name}`
                  : `Thu gọn khung chỉ báo ${sub.name} về thanh 22px`
              }
              title={
                sub.collapsed
                  ? `Mở rộng lại khung ${sub.name} (⌃)`
                  : `Thu gọn khung ${sub.name} về 22px trả chỗ cho nến (⌄)`
              }
              onClick={() => {
                if (sub.autoCollapsed) {
                  if (openSubPaneSlotsRef.current >= 1) {
                    setFocusedSubPaneSpecId(sub.specId)
                  } else {
                    toggleChartSubPaneMaximized(pane.slotId, sub.paneId)
                  }
                  return
                }
                toggleSubPaneCollapsed(pane.slotId, sub.specId)
              }}
              className="inline-flex items-center justify-center w-[18px] h-[16px] rounded border-0 bg-transparent hover:bg-[var(--tv-hover)] cursor-pointer p-0"
              style={{
                color: sub.collapsed ? 'var(--tv-accent)' : 'var(--tv-text-secondary)',
              }}
            >
              {sub.collapsed ? (
                <ChevronUp aria-hidden="true" className="w-3.5 h-3.5" />
              ) : (
                <ChevronDown aria-hidden="true" className="w-3.5 h-3.5" />
              )}
            </button>
            <button
              type="button"
              data-testid={`subpane-maximize-${sub.specId}`}
              aria-pressed={sub.isMaximized}
              aria-label={
                sub.isMaximized
                  ? `Khôi phục kích thước khung ${sub.name}`
                  : `Phóng to khung ${sub.name} 100%`
              }
              title={
                sub.isMaximized
                  ? `Khôi phục kích thước khung ${sub.name} (⤡)`
                  : `Phóng to khung ${sub.name} 100% (⤢)`
              }
              onClick={() => toggleChartSubPaneMaximized(pane.slotId, sub.paneId)}
              className="inline-flex items-center justify-center w-[18px] h-[16px] rounded border-0 bg-transparent hover:bg-[var(--tv-hover)] cursor-pointer p-0"
              style={{
                color: sub.isMaximized ? 'var(--tv-accent)' : 'var(--tv-text-secondary)',
              }}
            >
              {sub.isMaximized ? (
                <Minimize2 aria-hidden="true" className="w-2.5 h-2.5" />
              ) : (
                <Maximize2 aria-hidden="true" className="w-2.5 h-2.5" />
              )}
            </button>
            <button
              type="button"
              data-testid={`subpane-close-${sub.specId}`}
              aria-label={`Đóng khung chỉ báo ${sub.name}`}
              title={`Đóng khung chỉ báo ${sub.name} (✕)`}
              onClick={() => removeIndicatorFromActivePane(sub.specId, pane.slotId)}
              className="inline-flex items-center justify-center w-[18px] h-[16px] rounded border-0 bg-transparent hover:bg-[var(--tv-hover)] hover:text-[#F23645] cursor-pointer p-0"
              style={{ color: 'var(--tv-text-secondary)' }}
            >
              <X aria-hidden="true" className="w-3 h-3" />
            </button>
          </div>
        ))}

        {/* Ephemeral Shift+Click Quick Measure Ruler Overlay (Wave 5 — zero DB pollution!) */}
        {quickRuler && (() => {
          const { p1, p2 } = quickRuler
          if (!p2) {
            return (
              <div
                className="pointer-events-none absolute z-20 px-2 py-0.5 rounded text-[10px] font-semibold bg-[#2962FF] text-white shadow"
                style={{ left: Math.max(8, p1.x + 8), top: Math.max(8, p1.y - 22) }}
              >
                Shift+Click điểm thứ 2 để đo (Esc để hủy)
              </div>
            )
          }
          const left = Math.min(p1.x, p2.x)
          const top = Math.min(p1.y, p2.y)
          const width = Math.max(2, Math.abs(p2.x - p1.x))
          const height = Math.max(2, Math.abs(p2.y - p1.y))
          const diff = p2.price - p1.price
          const pct = p1.price !== 0 ? (diff / p1.price) * 100 : 0
          const bars = Math.abs(p2.idx - p1.idx)
          const days = Math.round(Math.abs(p2.ts - p1.ts) / 86_400_000)
          const up = diff >= 0
          const accent = up ? '#089981' : '#F23645'
          const prec = guessPrecision(pane.ticker).pricePrecision
          return (
            <div className="pointer-events-none absolute inset-0 z-20">
              <div
                className="absolute"
                style={{
                  left,
                  top,
                  width,
                  height,
                  backgroundColor: up ? 'rgba(8, 153, 129, 0.16)' : 'rgba(242, 54, 69, 0.16)',
                  border: `1px dashed ${accent}`,
                }}
              />
              <div
                className="absolute px-2 py-1 rounded shadow-xl text-[10.5px] font-semibold tabular-nums whitespace-nowrap"
                style={{
                  left: Math.max(8, left + width / 2 - 70),
                  top: Math.max(8, top + height + 6),
                  backgroundColor: accent,
                  color: '#FFFFFF',
                }}
              >
                {up ? '+' : ''}
                {diff.toLocaleString('en-US', { minimumFractionDigits: prec, maximumFractionDigits: prec })} (
                {up ? '+' : ''}
                {pct.toFixed(2)}%) · {bars} nến · {days} ngày
              </div>
            </div>
          )
        })()}

        {/* Floating Drawing Toolbar (appears when a user drawing is selected, hidden when a sub-pane is maximized!) */}
        {isActive &&
          selectedDrawing &&
          !replaySelectingCut &&
          (!pane.maximizedPaneId || pane.maximizedPaneId === 'candle_pane') && (
          <FloatingDrawingToolbar
            selected={selectedDrawing}
            boundsRef={containerRef}
            onChangeColor={(color) => updateSelectedStyle({ color })}
            onChangeSize={(size) => updateSelectedStyle({ size })}
            onChangeLineStyle={(lineStyle) => updateSelectedStyle({ lineStyle })}
            onToggleLock={() => updateSelectedStyle({ lock: !selectedDrawing.lock })}
            onChangeText={handleUpdateSelectedText}
            onCreateAlert={() => {
              const chart = chartRef.current
              if (!chart) return
              const [ov] = chart.getOverlays({ id: selectedDrawing.id, groupId: 'user_drawings' })
              if (!ov || !ov.points.length) return
              const p0Val = ov.points[0]?.value ?? 0
              void createNewAlert(
                pane.ticker,
                'cross_any',
                Number(p0Val.toFixed(2)),
                `Cắt đường vẽ ${selectedDrawing.name} (${pane.ticker})`,
                {
                  alertKind: 'drawing',
                  interval: pane.interval,
                  paramsJson: {
                    drawingId: ov.id,
                    drawingName: ov.name,
                    points: ov.points.map((pt) => ({ timestamp: pt.timestamp, value: pt.value })),
                  },
                  soundEnabled: true,
                },
              )
            }}
            onOpenTradePlanner={() => {
              const chart = chartRef.current
              if (!chart) return
              const [ov] = chart.getOverlays({ id: selectedDrawing.id, groupId: 'user_drawings' })
              if (!ov || !ov.points.length) return
              const entry = ov.points[0]?.value
              const p1 = ov.points[1]?.value
              const p2 = ov.points[2]?.value
              const isShort = ov.name === 'shortPosition'
              let tp = p1
              let sl = p2
              if (typeof entry === 'number' && typeof p1 === 'number' && typeof p2 === 'number') {
                if (isShort) {
                  tp = Math.min(p1, p2)
                  sl = Math.max(p1, p2)
                } else {
                  tp = Math.max(p1, p2)
                  sl = Math.min(p1, p2)
                }
              }
              useWorkspaceStore.getState().openTradePlanner({
                ticker: pane.ticker,
                side: isShort ? 'SHORT' : 'LONG',
                entryPrice: entry,
                stopLoss: sl,
                targetPrice: tp,
              })
            }}
            onClone={handleCloneSelectedDrawing}
            onDelete={() => deleteSelectedDrawingById(selectedDrawing.id)}
          />
        )}

        {/* Interactive Scissor Curtain Overlay for Bar Replay (fixes BUG-014!) */}
        {isActive && replaySelectingCut && (
          /* unslop-anything-ignore clickable-div */
          <div
            data-testid="replay-scissor-curtain"
            onPointerMove={handleCurtainPointerMove}
            onClick={handleCurtainClick}
            className="absolute inset-0 z-20 cursor-col-resize select-none"
          >
            {/* Dimmed future region to the right of the scissor line */}
            <div
              ref={curtainMaskRef}
              className="pointer-events-none absolute top-0 bottom-0 right-0 transition-opacity duration-75"
              style={{
                left: '55%',
                opacity: 0.9,
                backgroundColor:
                  theme === 'dark' ? 'rgba(19, 23, 34, 0.58)' : 'rgba(240, 243, 250, 0.66)',
              }}
            />
            {/* Full-height vertical blue scissor guide line + date/time footer badge */}
            <div
              ref={curtainLineRef}
              className="pointer-events-none absolute top-0 bottom-0 left-0 w-0"
              style={{
                transform: 'translate3d(260px, 0, 0)',
                borderLeft: '2px solid #2962FF',
              }}
            >
              <div className="absolute top-2 -translate-x-1/2 whitespace-nowrap px-2 py-0.5 rounded text-[10.5px] font-semibold bg-[#2962FF] text-white shadow-lg">
                ✂ Nhấp để cắt nến tại đây
              </div>
              <div
                ref={curtainBadgeRef}
                className="absolute bottom-6 -translate-x-1/2 whitespace-nowrap px-2 py-0.5 rounded text-[10.5px] font-semibold tabular-nums bg-[#2962FF] text-white shadow-lg"
              >
                ✂ Di chuyển chuột để chọn điểm cắt
              </div>
            </div>
          </div>
        )}

        {loading && (
          <div
            className="pointer-events-none absolute bottom-8 left-3 z-10 px-2 py-1 rounded text-[11px]"
            style={{
              backgroundColor: 'var(--tv-bg-panel)',
              color: 'var(--tv-text-secondary)',
              border: '1px solid var(--tv-border)',
            }}
          >
            Đang nạp dữ liệu {pane.ticker}...
          </div>
        )}

        {!loading &&
          loadedBarState?.key === `${pane.ticker}|${pane.interval}|${curAdj}` &&
          loadedBarState.count === 0 && (
            <div
              data-testid="kline-empty-bars-overlay"
              className="absolute inset-0 z-10 flex items-center justify-center p-4 pointer-events-none"
            >
              <div
                className="pointer-events-auto max-w-md rounded-md p-3.5 shadow-xl space-y-2 text-center text-[11.5px]"
                style={{
                  backgroundColor: 'color-mix(in srgb, var(--tv-bg-elevated) 95%, transparent)',
                  border: '1px solid var(--tv-border)',
                  color: 'var(--tv-text-primary)',
                }}
              >
                <div className="font-semibold text-[12.5px]">
                  Chưa có dữ liệu nến khung {pane.interval} cho {pane.ticker}
                </div>
                <div className="text-[11px] leading-relaxed" style={{ color: 'var(--tv-text-secondary)' }}>
                  {offlineMode
                    ? `Chưa có dữ liệu nến khung ${pane.interval} trong bộ nhớ đệm cục bộ cho ${pane.ticker} khi đang bật Chế độ Ngoại tuyến.`
                    : ['1m', '5m', '15m', '30m', '1h', '4h'].includes(pane.interval)
                      ? `Khung intraday ${pane.interval} chưa có nến lưu cục bộ hoặc mã đang tạm dừng giao dịch trong phiên này.`
                      : `Không tìm thấy chuỗi nến ${pane.interval} cho mã hoặc biểu thức ${pane.ticker}.`}
                </div>
                <div className="flex flex-wrap items-center justify-center gap-2 pt-1">
                  {pane.interval !== '1D' && (
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation()
                        setActiveInterval('1D', pane.slotId)
                      }}
                      className="px-2.5 py-1 rounded text-[11px] font-semibold bg-[#2962FF] hover:bg-[#1E53E5] text-white border-0 cursor-pointer"
                    >
                      Chuyển về Khung Ngày (1D)
                    </button>
                  )}
                  {offlineMode ? (
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation()
                        void toggleOfflineMode().then(() => {
                          chartRef.current?.resetData()
                        })
                      }}
                      className="px-2.5 py-1 rounded text-[11px] font-semibold bg-[#089981] hover:opacity-90 text-white border-0 cursor-pointer"
                    >
                      Tắt Chế độ Ngoại tuyến &amp; Tải nến
                    </button>
                  ) : (
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation()
                        chartRef.current?.resetData()
                      }}
                      className="tv-btn h-6 px-2.5 text-[11px]"
                    >
                      Thử tải lại nến
                    </button>
                  )}
                </div>
              </div>
            </div>
          )}

        {/* Bottom-Right TradingView Quick Toggles (`[Trần/Sàn] · [Vị thế/KH]`) + ADJ/RAW & Corporate Events Bar */}
        {(!pane.maximizedPaneId || pane.maximizedPaneId === 'candle_pane') && (
          <div
            ref={adjBarRef}
            data-testid="candle-pane-adj-bar"
            className={`absolute z-10 flex items-center gap-1.5 text-[11px] ${
              candlePaneAnchor.mainBottomPx > 40 ? '' : 'bottom-7 right-16'
            }`}
            style={
              candlePaneAnchor.mainBottomPx > 40
                ? {
                    top: `${Math.max(36, candlePaneAnchor.mainBottomPx - 26)}px`,
                    right: `${candlePaneAnchor.yAxisWidthPx + 10}px`,
                  }
                : undefined
            }
          >
            {!isMultiPane &&
              !(
                (replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed) ||
                pane.ticker.startsWith('MÃ ẨN')
              ) &&
              isVietnamTicker(pane.ticker) &&
              !isSyntheticFormulaTicker(pane.ticker) &&
              ['1m', '5m', '15m', '30m', '1h', '4h', '1D'].includes(pane.interval) && (
                <button
                  type="button"
                  data-testid="quick-toggle-vn-bands"
                  aria-pressed={effectiveShowVnBands}
                  aria-label={
                    effectiveShowVnBands
                      ? 'Ẩn đường biên độ Trần / TC / Sàn'
                      : 'Hiện đường biên độ Trần / TC / Sàn'
                  }
                  onClick={(e) => {
                    e.stopPropagation()
                    togglePaneVnBands(pane.slotId)
                  }}
                  className="px-1.5 py-0.5 rounded font-semibold border cursor-pointer whitespace-nowrap"
                  style={{
                    backgroundColor: effectiveShowVnBands
                      ? 'rgba(126, 34, 206, 0.16)'
                      : 'color-mix(in srgb, var(--tv-bg-panel) 90%, transparent)',
                    borderColor: effectiveShowVnBands ? 'var(--tv-vn-ceil)' : 'var(--tv-border)',
                    color: effectiveShowVnBands ? 'var(--tv-vn-ceil)' : 'var(--tv-text-secondary)',
                  }}
                  title={
                    effectiveShowVnBands
                      ? 'Đang hiện đường Trần / TC / Sàn — bấm để ẩn cho thoáng nến'
                      : 'Bấm để bật đường biên độ Trần / TC / Sàn trên đồ thị'
                  }
                >
                  Trần/Sàn
                </button>
              )}

            {!isMultiPane &&
              !(
                (replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed) ||
                pane.ticker.startsWith('MÃ ẨN')
              ) &&
              !isSyntheticFormulaTicker(pane.ticker) && (
                <button
                  type="button"
                  data-testid="quick-toggle-position-plan-lines"
                  aria-pressed={effectiveShowPositionPlanLines}
                  aria-label={
                    effectiveShowPositionPlanLines
                      ? 'Ẩn đường Vị thế và Kế hoạch trên đồ thị'
                      : 'Hiện đường Vị thế và Kế hoạch trên đồ thị'
                  }
                  onClick={(e) => {
                    e.stopPropagation()
                    togglePanePositionPlanLines(pane.slotId)
                  }}
                  className="px-1.5 py-0.5 rounded font-semibold border cursor-pointer whitespace-nowrap"
                  style={{
                    backgroundColor: effectiveShowPositionPlanLines
                      ? 'rgba(8, 153, 129, 0.14)'
                      : 'color-mix(in srgb, var(--tv-bg-panel) 90%, transparent)',
                    borderColor: effectiveShowPositionPlanLines ? '#089981' : 'var(--tv-border)',
                    color: effectiveShowPositionPlanLines
                      ? 'var(--tv-up-text)'
                      : 'var(--tv-text-secondary)',
                  }}
                  title={
                    effectiveShowPositionPlanLines
                      ? 'Đang hiện đường Giá vốn (GV), Stop-Loss (SL) & Mốc Kế hoạch (KH) — bấm để ẩn tạm'
                      : 'Bấm để hiện lại đường Giá vốn (GV), Stop-Loss (SL) & Mốc Kế hoạch (KH)'
                  }
                >
                  Vị thế/KH
                </button>
              )}

            {corpEvents.length > 0 && ['1D', '1W', '1M'].includes(pane.interval) && (
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation()
                  const latest = corpEvents[corpEvents.length - 1]
                  setActiveCorpEvent((prev) => (prev ? null : latest))
                }}
                className="px-1.5 py-0.5 rounded font-semibold border cursor-pointer tabular-nums"
                style={{
                  backgroundColor: 'color-mix(in srgb, var(--tv-bg-panel) 90%, transparent)',
                  borderColor: 'var(--tv-border)',
                  color: 'var(--tv-up-text)',
                }}
                title="Xem sự kiện quyền / cổ tức (D), chia tách (S) và kỳ BCTC (E)"
              >
                D/S/E ({corpEvents.length})
              </button>
            )}
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation()
                togglePaneAdjustment(pane.slotId)
              }}
              className="px-1.5 py-0.5 rounded font-semibold border cursor-pointer tracking-wide"
              style={{
                backgroundColor:
                  curAdj === 'splits'
                    ? 'var(--tv-accent-soft)'
                    : 'color-mix(in srgb, var(--tv-bg-panel) 90%, transparent)',
                borderColor: curAdj === 'splits' ? 'var(--tv-accent)' : 'var(--tv-border)',
                color: curAdj === 'splits' ? 'var(--tv-accent)' : 'var(--tv-warn-text)',
              }}
              title={
                curAdj === 'splits'
                  ? 'Đang xem giá ĐÃ ĐIỀU CHỈNH cổ tức & chia tách (ADJ) — Nhấn để xem giá gốc (RAW)'
                  : 'Đang xem giá GỐC chưa điều chỉnh (RAW) — Nhấn để chuyển về giá điều chỉnh (ADJ)'
              }
            >
              {curAdj === 'splits' ? 'ADJ' : 'RAW'}
            </button>
          </div>
        )}

        {activeCorpEvent && (
          <div
            className={`absolute z-20 max-w-xs p-2.5 rounded-md shadow-2xl text-[11px] space-y-1 ${
              candlePaneAnchor.mainBottomPx > 40 ? '' : 'bottom-14 right-16'
            }`}
            style={{
              ...(candlePaneAnchor.mainBottomPx > 40
                ? {
                    top: `${Math.max(8, candlePaneAnchor.mainBottomPx - 196)}px`,
                    right: `${candlePaneAnchor.yAxisWidthPx + 10}px`,
                  }
                : {}),
              backgroundColor: 'var(--tv-bg-elevated)',
              border: '1px solid var(--tv-border)',
              color: 'var(--tv-text-primary)',
            }}
          >
            <div className="flex items-center justify-between gap-2">
              <span className="font-semibold">
                Sự kiện quyền gần nhất ({corpEvents.length})
              </span>
              <button
                type="button"
                className="border-0 bg-transparent cursor-pointer text-[var(--tv-text-secondary)]"
                onClick={() => setActiveCorpEvent(null)}
              >
                ×
              </button>
            </div>
            <div className="max-h-36 overflow-y-auto tv-scroll space-y-1">
              {[...corpEvents]
                .reverse()
                .slice(0, 8)
                .map((ev, idx) => {
                  const ts = ev.timestampMs ?? ev.timestamp_ms ?? 0
                  const k = (ev.kind ?? 'D').toUpperCase()
                  const isS = k === 'S' || k === 'SPLIT'
                  const isE = k === 'E' || k === 'EARNINGS'
                  const tag = isS ? 'S' : isE ? 'E' : 'D'
                  const color = isS ? '#AB47BC' : isE ? '#2962FF' : '#089981'
                  return (
                    <button
                      key={`${ts}_${idx}`}
                      type="button"
                      onClick={() => chartRef.current?.scrollToTimestamp(ts, 220)}
                      className="w-full text-left px-1.5 py-1 rounded hover:bg-[var(--tv-hover)] border-0 bg-transparent cursor-pointer text-[var(--tv-text-primary)]"
                    >
                      <div className="flex items-center justify-between gap-2">
                        <span className="font-semibold" style={{ color }}>
                          [{tag}] {ev.label}
                        </span>
                        <span className="text-[10px] tabular-nums" style={{ color: 'var(--tv-text-secondary)' }}>
                          {ev.date}
                        </span>
                      </div>
                      <div className="text-[10px]" style={{ color: 'var(--tv-text-secondary)' }}>
                        {ev.detail}
                      </div>
                    </button>
                  )
                })}
            </div>
          </div>
        )}

        {/* KLineChart v10 Canvas Container */}
        <div ref={containerRef} className="w-full h-full min-w-0 min-h-0" />
      </div>

      {/* Custom Right-Click Context Menu (`z-[70]`, routes live clicks to `TradePlannerModal` & Replay clicks to `[Giả lập]` Paper Broker!) */}
      {contextMenu && (
        <ChartContextMenu
          menu={contextMenu}
          ticker={pane.ticker}
          isReplayActive={Boolean(replay?.active && isThisPaneReplaying)}
          hasOpenPosition={Boolean(
            replay?.active && isThisPaneReplaying && broker?.openPosition && broker.ticker === pane.ticker,
          )}
          canToggleVnBands={
            !(
              (replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed) ||
              pane.ticker.startsWith('MÃ ẨN')
            ) &&
            isVietnamTicker(pane.ticker) &&
            !isSyntheticFormulaTicker(pane.ticker) &&
            ['1m', '5m', '15m', '30m', '1h', '4h', '1D'].includes(pane.interval)
          }
          showVnBands={effectiveShowVnBands}
          onToggleVnBands={() => togglePaneVnBands(pane.slotId)}
          canTogglePositionPlanLines={
            !(
              (replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed) ||
              pane.ticker.startsWith('MÃ ẨN')
            ) && !isSyntheticFormulaTicker(pane.ticker)
          }
          showPositionPlanLines={effectiveShowPositionPlanLines}
          onTogglePositionPlanLines={() => togglePanePositionPlanLines(pane.slotId)}
          onClose={() => setContextMenu(null)}
          onResetView={handleResetView}
          onReplayCutHere={() => {
            if (contextMenu.timestamp === null) return
            if (replay?.active) {
              void jumpReplay(contextMenu.timestamp)
            } else {
              void startReplay(contextMenu.timestamp)
            }
          }}
          onCreateAlertAtPrice={() => {
            if (contextMenu.price === null) return
            void createNewAlert(
              pane.ticker,
              'cross_any',
              Number(contextMenu.price.toFixed(2)),
              `Cảnh báo giá ${pane.ticker} chạm ${contextMenu.priceLabel}`,
            )
          }}
          onBuyLimitAtPrice={() => {
            if (contextMenu.price === null) return
            const snapped = snapPriceToVenueTick(pane.ticker, contextMenu.price)
            if (replay?.active && isThisPaneReplaying) {
              void submitQuickLimitOrder(pane.ticker, pane.interval, 'BUY', snapped)
            } else {
              openTradePlanner({
                ticker: pane.ticker,
                side: 'LONG',
                entryPrice: snapped,
              })
            }
          }}
          onSellLimitAtPrice={() => {
            if (contextMenu.price === null) return
            const snapped = snapPriceToVenueTick(pane.ticker, contextMenu.price)
            if (replay?.active && isThisPaneReplaying) {
              void submitQuickLimitOrder(pane.ticker, pane.interval, 'SELL', snapped)
            } else {
              openTradePlanner({
                ticker: pane.ticker,
                side: 'SHORT',
                entryPrice: snapped,
              })
            }
          }}
          onSetStopLossAtPrice={() => {
            if (contextMenu.price === null) return
            void submitQuickBracket('sl', contextMenu.price)
          }}
          onSetTakeProfitAtPrice={() => {
            if (contextMenu.price === null) return
            void submitQuickBracket('tp', contextMenu.price)
          }}
          onDeleteSelectedDrawing={() => {
            if (selectedDrawingRef.current) {
              deleteSelectedDrawingById(selectedDrawingRef.current.id)
            }
          }}
          onClearAllDrawings={() => {
            removeUserOverlaysProgrammatically(chartRef.current, { groupId: 'user_drawings' })
            setSelectedDrawing(null)
            undoStackRef.current = []
            redoStackRef.current = []
            void api.clearDrawings(pane.ticker)
            drawingSyncBus.emit({ kind: 'clear', sourceSlotId: pane.slotId, ticker: pane.ticker })
            bumpDrawingsVersion()
            pushToast('info', `Đã xóa toàn bộ hình vẽ trên ${pane.ticker}`)
          }}
        />
      )}
    </div>
  )
}
