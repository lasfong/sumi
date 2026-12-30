import React, { useEffect, useRef, useState } from 'react'
import {
  AlertTriangle,
  Calculator,
  Maximize2,
  PanelRight,
  Send,
  ShieldAlert,
  ShieldCheck,
  Wallet,
  X,
} from 'lucide-react'
import * as api from '../../api/tauri'
import {
  resolveEffectiveActiveSlotId,
  useWorkspaceStore,
  type TradePlannerDraft,
} from '../../store/workspaceStore'
import type {
  CompanionRoutineStatusDto,
  PreTradeDejaVuGuardVerdictDto,
  PreTradeGuardQueryDto,
  RealHoldingShieldItemDto,
  RealPortfolioShieldReportDto,
  TradePlanResponseDto,
} from '../../types/market'
import {
  formatMatchedPastLossOpenSummaryVi,
  formatWorkstationMoney,
  isBlindDrillMoneyContext,
  isVn30FuturesTicker,
  snapPriceToVenueTick,
} from '../../utils/vnMarket'
import { FormattedAgentMarkdown } from '../SumiAgentDrawer'

export function buildTradePlannerPretradeGuardQuery(params: {
  ticker: string
  side: 'LONG' | 'SHORT'
  entryPrice: string | number
  stopLoss: string | number
  targetPrice: string | number
  plannedQuantity: number | null | undefined
  equity: string | number
  maxPosPct: string | number
  paneAdjustment: string | null | undefined
  routineStatus: CompanionRoutineStatusDto | null | undefined
  yumekoAsOf: string | null | undefined
}): PreTradeGuardQueryDto {
  const ent = Number(params.entryPrice)
  const sl = Number(params.stopLoss)
  const tp = Number(params.targetPrice)
  const eq = Number(params.equity)
  const maxPos = Number(params.maxPosPct)
  const macroOverrides = api.resolvePretradeRoutineMacroOverrides(
    params.routineStatus ?? null,
    params.yumekoAsOf,
  )
  return {
    symbol: params.ticker,
    side: params.side === 'SHORT' ? 'SELL' : 'BUY',
    entryPrice: Number.isFinite(ent) && ent > 0 ? ent : null,
    stopLoss: Number.isFinite(sl) && sl > 0 ? sl : null,
    targetPrice: Number.isFinite(tp) && tp > 0 ? tp : null,
    quantity: params.plannedQuantity && params.plannedQuantity > 0 ? params.plannedQuantity : null,
    accountEquityVnd: Number.isFinite(eq) && eq > 0 ? eq : null,
    maxPositionPct: Number.isFinite(maxPos) && maxPos > 0 ? maxPos : null,
    pricePlane: params.paneAdjustment === 'unadjusted' ? 'raw' : 'splits',
    nineBallCeiling: macroOverrides.nineBallCeiling,
    guardChangeAlert: macroOverrides.guardChangeAlert,
    asOf: params.yumekoAsOf ?? null,
  }
}

function isSameBareSymbol(a: string, b: string): boolean {
  const lhs = (a.split(':').pop() ?? a).trim().toUpperCase()
  const rhs = (b.split(':').pop() ?? b).trim().toUpperCase()
  return Boolean(lhs) && lhs === rhs
}

function fmtMillionShort(vnd: number): string {
  const abs = Math.abs(vnd)
  if (abs >= 1_000_000_000) return `${(abs / 1_000_000_000).toFixed(2)} tỷ`
  if (abs >= 1_000_000) return `${(abs / 1_000_000).toFixed(1)}tr`
  return `${Math.round(abs).toLocaleString('en-US')}đ`
}

export interface TradePlannerHydrationDefaults {
  side: 'LONG' | 'SHORT'
  equity: string
  availableCash: string
  maxPosPct: string
  entryPrice: string
  stopLoss: string
  targetPrice: string
  isVn30Futures: boolean
}

export function resolveTradePlannerHydrationDefaults(params: {
  ticker: string
  draft: TradePlannerDraft | null | undefined
  realShield: Pick<RealPortfolioShieldReportDto, 'navVnd' | 'cashVnd' | 'maxSymbolAllocationPct'> | null
  userActualCapitalVnd: number | null | undefined
  brokerEquity: number | null | undefined
  brokerCash: number | null | undefined
  matchedMarkPrice: number | null | undefined
  quoteLastPrice: number | null | undefined
  isBlindUnrevealed: boolean
}): TradePlannerHydrationDefaults {
  const {
    ticker,
    draft,
    realShield,
    userActualCapitalVnd,
    brokerEquity,
    brokerCash,
    matchedMarkPrice,
    quoteLastPrice,
    isBlindUnrevealed,
  } = params
  const side: 'LONG' | 'SHORT' = draft?.side ?? 'LONG'
  const isDeriv = !isBlindUnrevealed && isVn30FuturesTicker(ticker)

  const customCap =
    draft?.accountEquity && draft.accountEquity > 0
      ? draft.accountEquity
      : realShield && realShield.navVnd > 0
        ? realShield.navVnd
        : userActualCapitalVnd
  const baseEq =
    customCap && customCap > 0
      ? customCap
      : brokerEquity && brokerEquity > 0
        ? brokerEquity
        : isBlindUnrevealed
          ? 100_000
          : 500_000_000

  // Never overwrite real cash (`realShield.cashVnd`, including `0 ₫` or `74.20M`) with `draft.accountEquity` or `baseEq`!
  const baseCash =
    realShield && realShield.navVnd > 0
      ? Math.max(0, Math.round(realShield.cashVnd))
      : userActualCapitalVnd && userActualCapitalVnd > 0
        ? Math.round(userActualCapitalVnd)
        : typeof brokerCash === 'number' && Number.isFinite(brokerCash) && brokerCash >= 0
          ? Math.round(brokerCash)
          : Math.round(baseEq)

  const defaultMark =
    draft?.entryPrice ??
    (matchedMarkPrice && matchedMarkPrice > 0 ? matchedMarkPrice : null) ??
    (quoteLastPrice && quoteLastPrice > 0 ? quoteLastPrice : null) ??
    (isBlindUnrevealed ? 100 : isDeriv ? 1350 : 100_000)

  const snapDeriv = (v: number) => Number((Math.round(v * 10) / 10).toFixed(1))
  const fmtDefaultLevel = (v: number) => {
    if (isDeriv) return snapDeriv(v)
    if (isBlindUnrevealed || defaultMark < 1_000) return Number(v.toFixed(2))
    return snapPriceToVenueTick(ticker, v)
  }

  const ent = isDeriv ? snapDeriv(defaultMark) : defaultMark
  const defaultSl = isDeriv
    ? snapDeriv(ent * (side === 'SHORT' ? 1.008 : 0.992))
    : fmtDefaultLevel(ent * (side === 'SHORT' ? 1.05 : 0.94))
  const defaultTp = isDeriv
    ? snapDeriv(ent * (side === 'SHORT' ? 0.982 : 1.018))
    : fmtDefaultLevel(ent * (side === 'SHORT' ? 0.90 : 1.15))

  const validDraftSl =
    typeof draft?.stopLoss === 'number' &&
    Number.isFinite(draft.stopLoss) &&
    draft.stopLoss > 0 &&
    (side === 'SHORT' ? draft.stopLoss > ent : draft.stopLoss < ent)
      ? draft.stopLoss
      : null
  const validDraftTp =
    typeof draft?.targetPrice === 'number' &&
    Number.isFinite(draft.targetPrice) &&
    draft.targetPrice > 0 &&
    (side === 'SHORT' ? draft.targetPrice < ent : draft.targetPrice > ent)
      ? draft.targetPrice
      : null

  return {
    side,
    equity: String(Math.round(baseEq)),
    availableCash: String(Math.max(0, Math.round(baseCash))),
    maxPosPct: '12.5',
    entryPrice: String(ent),
    stopLoss: String(validDraftSl ?? defaultSl),
    targetPrice: String(validDraftTp ?? defaultTp),
    isVn30Futures: isDeriv,
  }
}

export interface RealHoldingTrimTicketDto {
  tierKind: 'BREACH_SL' | 'OVERWEIGHT_TRIM' | 'PROFIT_LOCK' | 'HOLD'
  headlineVi: string
  recommendedSellShares: number
  sellableQty: number
  lockedT2Qty: number
  estimatedProceedsVnd: number
  targetWeightPctAfterTrim: number
  guidanceVi: string
}

export function computeRealHoldingTrimPlanVi(
  holding: RealHoldingShieldItemDto,
  navVnd: number,
  maxSymbolAllocationPct = 20,
): RealHoldingTrimTicketDto {
  const safeNav = Math.max(1, navVnd)
  const px = Math.max(0, holding.marketPriceVnd)
  const totalQty = Math.max(0, Math.floor(holding.quantity))
  const sellableQty = Math.max(
    0,
    Math.min(totalQty, Math.floor(holding.sellableQty ?? holding.quantity)),
  )
  const lockedT2Qty = Math.max(0, Math.floor(holding.lockedT2Qty ?? totalQty - sellableQty))
  const lotFloor = (q: number) => Math.max(0, Math.floor(q / 100) * 100)
  const lotCeilClamped = (q: number, cap: number) => {
    const capLot = lotFloor(cap)
    if (capLot <= 0) return cap
    return Math.min(capLot, Math.max(100, Math.ceil(Math.max(0, q) / 100) * 100))
  }

  const slBreached =
    holding.actionTier === 'ACTION_BREACH_SL' ||
    holding.shieldStance === 'VI_PHAM_CHAN_LAI' ||
    holding.shieldStance === 'VI_PHAM_SL_CAT_1_2' ||
    Boolean(
      holding.stopLossKeylevelVnd &&
        holding.stopLossKeylevelVnd > 0 &&
        px > 0 &&
        px <= holding.stopLossKeylevelVnd &&
        sellableQty > 0,
    )

  if (slBreached) {
    const sellQty = lotFloor(sellableQty) || sellableQty
    const remValue = Math.max(0, totalQty - sellQty) * px
    return {
      tierKind: 'BREACH_SL',
      headlineVi: '🔴 Tầng 1 · Gãy SL Keylevel — Phiếu Hạ Tỷ Trọng / Thoát Vị Thế',
      recommendedSellShares: sellQty,
      sellableQty,
      lockedT2Qty,
      estimatedProceedsVnd: sellQty * px,
      targetWeightPctAfterTrim: (remValue / safeNav) * 100,
      guidanceVi:
        sellQty > 0
          ? `Thị giá (${Math.round(px).toLocaleString('en-US')}đ) đã vi phạm SL Keylevel (${Math.round(holding.stopLossKeylevelVnd ?? 0).toLocaleString('en-US')}đ) — ưu tiên bán hạ ngay ${sellQty.toLocaleString('en-US')} CP khả dụng, tuyệt đối không mua nhồi.`
          : `Đang vướng ${lockedT2Qty.toLocaleString('en-US')} CP chờ về T+2.5 (0 CP khả dụng) — theo dõi mốc mở khóa T+2.5 hoặc phòng vệ VN30F1M.`,
    }
  }

  const capPct = Math.max(5, maxSymbolAllocationPct)
  const isOverweight =
    holding.actionTier === 'ACTION_OVERWEIGHT_TRIM' ||
    holding.exceedsMaxWeightCap ||
    holding.navWeightPct > capPct + 0.05
  if (isOverweight) {
    const excessVnd = Math.max(0, holding.marketValueVnd - safeNav * (capPct / 100))
    const rawTrim = px > 0 ? excessVnd / px : 0
    const sellQty = sellableQty > 0 ? lotCeilClamped(rawTrim, sellableQty) : 0
    const remValue = Math.max(0, totalQty - sellQty) * px
    return {
      tierKind: 'OVERWEIGHT_TRIM',
      headlineVi: `🟠 Tầng 2 · Vượt Trần ${Math.round(capPct)}% NAV — Phiếu Hạ Tỷ Trọng Về Chuẩn`,
      recommendedSellShares: sellQty,
      sellableQty,
      lockedT2Qty,
      estimatedProceedsVnd: sellQty * px,
      targetWeightPctAfterTrim: (remValue / safeNav) * 100,
      guidanceVi:
        sellQty > 0
          ? `Tỷ trọng hiện tại ${holding.navWeightPct.toFixed(1)}% NAV vượt trần ${Math.round(capPct)}% — tỉa bớt ${sellQty.toLocaleString('en-US')} CP để đưa tỷ trọng về ${((remValue / safeNav) * 100).toFixed(1)}% NAV.`
          : `Vị thế vượt trần ${Math.round(capPct)}% NAV nhưng toàn bộ ${lockedT2Qty.toLocaleString('en-US')} CP đang chờ T+2.5.`,
    }
  }

  const isProfitLock =
    holding.actionTier === 'ACTION_PROFIT_LOCK' || holding.shieldStance === 'CHOT_50_KHOA_LAI'
  if (isProfitLock) {
    const sellQty = lotFloor(sellableQty * 0.5)
    const remValue = Math.max(0, totalQty - sellQty) * px
    return {
      tierKind: 'PROFIT_LOCK',
      headlineVi: '🟢 Tầng 3 · Đạt Vùng Khóa Lãi — Phiếu Chốt 50% & Dời SL Hòa Vốn',
      recommendedSellShares: sellQty,
      sellableQty,
      lockedT2Qty,
      estimatedProceedsVnd: sellQty * px,
      targetWeightPctAfterTrim: (remValue / safeNav) * 100,
      guidanceVi:
        sellQty > 0
          ? `Đang lãi +${holding.unrealizedPnlPct.toFixed(1)}% — khuyến nghị chốt khóa lãi 50% (${sellQty.toLocaleString('en-US')} CP) và nâng điểm chặn lãi lô còn lại lên trên giá vốn.`
          : 'Đang đạt vùng khóa lãi — sẵn sàng chốt 50% ngay khi cổ phiếu về tài khoản T+2.5.',
    }
  }

  return {
    tierKind: 'HOLD',
    headlineVi: '🔵 Vị Thế Đang Nắm Giữ Trong Danh Mục',
    recommendedSellShares: 0,
    sellableQty,
    lockedT2Qty,
    estimatedProceedsVnd: 0,
    targetWeightPctAfterTrim: holding.navWeightPct,
    guidanceVi: holding.shieldNoteVi,
  }
}

export type TradePlannerLayoutMode = 'docked' | 'modal'

export const DEFAULT_TRADE_PLANNER_LAYOUT_MODE: TradePlannerLayoutMode = 'docked'

/**
 * Automatically mirrors `stopLoss` and `targetPrice` distances around `entryPrice` (`roundTick(entry ± dist)`)
 * whenever the user switches `LONG <-> SHORT` while `SL / TP` sit on the previous side's polarity (`[P1-10]`).
 */
export function flipTradePlannerBracketsForSideChange(params: {
  ticker: string
  nextSide: 'LONG' | 'SHORT'
  entryPrice: string | number
  stopLoss: string | number
  targetPrice: string | number
  isBlindUnrevealed?: boolean
}): { stopLoss: string; targetPrice: string; flipped: boolean } {
  const ent = Number(params.entryPrice)
  const sl = Number(params.stopLoss)
  const tp = Number(params.targetPrice)
  if (!Number.isFinite(ent) || ent <= 0) {
    return {
      stopLoss: String(params.stopLoss),
      targetPrice: String(params.targetPrice),
      flipped: false,
    }
  }

  const isDeriv = !params.isBlindUnrevealed && isVn30FuturesTicker(params.ticker)
  const isSmallDecimal = Boolean(params.isBlindUnrevealed) || ent < 1_000
  const upper = params.ticker.trim().toUpperCase()
  const minTick = isDeriv
    ? 0.1
    : isSmallDecimal
      ? 0.01
      : upper.startsWith('HOSE:')
        ? ent < 10_000
          ? 10
          : ent < 50_000
            ? 50
            : 100
        : upper.startsWith('HNX:') || upper.startsWith('UPCOM:')
          ? 100
          : 0.01
  const roundTick = (v: number): number => {
    if (isDeriv) return Number((Math.round(v * 10) / 10).toFixed(1))
    if (isSmallDecimal) return Number((Math.round(v * 100) / 100).toFixed(2))
    return snapPriceToVenueTick(params.ticker, v)
  }

  let nextSl = sl
  let nextTp = tp
  let flipped = false

  if (params.nextSide === 'SHORT') {
    if (Number.isFinite(sl) && sl > 0 && sl <= ent) {
      const distSl = Math.abs(ent - sl) || (isDeriv ? ent * 0.008 : ent * 0.05)
      nextSl = roundTick(Math.max(ent + minTick, ent + distSl))
      flipped = true
    }
    if (Number.isFinite(tp) && tp > 0 && tp >= ent) {
      const distTp = Math.abs(tp - ent) || (isDeriv ? ent * 0.018 : ent * 0.1)
      nextTp = roundTick(Math.min(ent - minTick, Math.max(minTick, ent - distTp)))
      flipped = true
    }
  } else {
    if (Number.isFinite(sl) && sl > 0 && sl >= ent) {
      const distSl = Math.abs(sl - ent) || (isDeriv ? ent * 0.008 : ent * 0.05)
      nextSl = roundTick(Math.min(ent - minTick, Math.max(minTick, ent - distSl)))
      flipped = true
    }
    if (Number.isFinite(tp) && tp > 0 && tp <= ent) {
      const distTp = Math.abs(ent - tp) || (isDeriv ? ent * 0.018 : ent * 0.1)
      nextTp = roundTick(Math.max(ent + minTick, ent + distTp))
      flipped = true
    }
  }

  return {
    stopLoss:
      flipped && Number.isFinite(nextSl) && nextSl > 0 ? String(nextSl) : String(params.stopLoss),
    targetPrice:
      flipped && Number.isFinite(nextTp) && nextTp > 0 ? String(nextTp) : String(params.targetPrice),
    flipped,
  }
}

export function resolveEffectiveComputePlanCash(
  equity: number,
  availableCash: number,
  allowSimulatedOverCash: boolean,
  minOneLotCash = 0,
): number {
  if (
    allowSimulatedOverCash ||
    availableCash <= 0 ||
    (minOneLotCash > 0 && availableCash < minOneLotCash)
  ) {
    return equity
  }
  return availableCash
}

export const TradePlannerModal: React.FC = () => {
  const open = useWorkspaceStore((s) => s.tradePlannerOpen)
  const draft = useWorkspaceStore((s) => s.tradePlannerDraft)
  const closeTradePlanner = useWorkspaceStore((s) => s.closeTradePlanner)
  const uiMode = useWorkspaceStore((s) => s.uiMode)
  const panes = useWorkspaceStore((s) => s.panes)
  const activeSlotId = useWorkspaceStore((s) => s.activeSlotId)
  const broker = useWorkspaceStore((s) => s.broker)
  const quotesMap = useWorkspaceStore((s) => s.quotesMap)
  const userActualCapitalVnd = useWorkspaceStore((s) => s.userActualCapitalVnd)
  const realPortfolioOverview = useWorkspaceStore((s) => s.realPortfolioOverview)
  const routineStatus = useWorkspaceStore((s) => s.companionRoutineStatus)
  const replay = useWorkspaceStore((s) => s.replay)
  const yumekoAsOf = useWorkspaceStore((s) => s.yumekoAsOf)
  const setBrokerSnapshot = useWorkspaceStore((s) => s.setBrokerSnapshot)
  const createNewAlert = useWorkspaceStore((s) => s.createNewAlert)
  const upsertSymbolPlanNote = useWorkspaceStore((s) => s.upsertSymbolPlanNote)
  const pushToast = useWorkspaceStore((s) => s.pushToast)

  const effectiveSlotId = resolveEffectiveActiveSlotId({ uiMode, activeSlotId, replay })
  const activePane = panes.find((p) => p.slotId === effectiveSlotId) ?? panes[0]
  const dialogRef = useRef<HTMLDialogElement | null>(null)
  const backdropPointerDownOutsideRef = useRef<boolean>(false)
  const hydratedDraftKeyRef = useRef<string | null>(null)
  const awaitingBrokerPriceTickerRef = useRef<string | null>(null)
  const isBlindUnrevealed = Boolean(
    replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed,
  )
  const realShield = !isBlindUnrevealed && realPortfolioOverview?.shield.synced ? realPortfolioOverview.shield : null

  const ticker = draft?.ticker || activePane.ticker
  const brokerMatchesTicker = Boolean(
    broker && broker.ticker.toUpperCase() === ticker.toUpperCase(),
  )
  const [side, setSide] = useState<'LONG' | 'SHORT'>('LONG')
  const [equity, setEquity] = useState('500000000')
  const [availableCash, setAvailableCash] = useState('500000000')
  const [allowSimulatedOverCash, setAllowSimulatedOverCash] = useState(false)
  const [riskPct, setRiskPct] = useState('1.0')
  const [maxPosPct, setMaxPosPct] = useState('12.5')
  const [entryPrice, setEntryPrice] = useState('')
  const [stopLoss, setStopLoss] = useState('')
  const [targetPrice, setTargetPrice] = useState('')
  const [plan, setPlan] = useState<TradePlanResponseDto | null>(null)
  const [computingPlan, setComputingPlan] = useState(false)
  const [appliedTrimShares, setAppliedTrimShares] = useState<number | null>(null)
  const [dejaVuVerdict, setDejaVuVerdict] = useState<PreTradeDejaVuGuardVerdictDto | null>(null)
  const [dejaVuExpanded, setDejaVuExpanded] = useState(false)
  const [errorMsg, setErrorMsg] = useState<string | null>(null)
  const [submitting, setSubmitting] = useState(false)
  const [layoutMode, setLayoutMode] = useState<TradePlannerLayoutMode>(
    DEFAULT_TRADE_PLANNER_LAYOUT_MODE,
  )
  const layoutModeRef = useRef<TradePlannerLayoutMode>(layoutMode)
  layoutModeRef.current = layoutMode

  const togglePlannerLayoutMode = () => {
    const nextMode: TradePlannerLayoutMode = layoutMode === 'docked' ? 'modal' : 'docked'
    layoutModeRef.current = nextMode
    if (nextMode === 'docked' && dialogRef.current?.open) {
      dialogRef.current.close()
    }
    setLayoutMode(nextMode)
  }

  const handleSideChange = (nextSide: 'LONG' | 'SHORT') => {
    setErrorMsg(null)
    setSide(nextSide)
    const flipped = flipTradePlannerBracketsForSideChange({
      ticker,
      nextSide,
      entryPrice,
      stopLoss,
      targetPrice,
      isBlindUnrevealed,
    })
    if (flipped.flipped) {
      setStopLoss(flipped.stopLoss)
      setTargetPrice(flipped.targetPrice)
    }
  }

  useEffect(() => {
    setDejaVuExpanded(false)
    setAppliedTrimShares(null)
  }, [open, ticker])

  const quoteLastPrice = quotesMap[ticker]?.lastPrice ?? null

  // Manage native `<dialog>` top-layer lifecycle strictly when `layoutMode === 'modal'` (`[UX-03]`)
  useEffect(() => {
    const dlg = dialogRef.current
    if (!dlg) return
    if (open && layoutMode === 'modal') {
      if (!dlg.open) dlg.showModal()
    } else if (dlg.open) {
      dlg.close()
    }
  }, [open, layoutMode])

  // Close non-modal Docked Side Ticket on `Esc` while keeping `<canvas>` pointer events 100% live (`[UX-03]`)
  useEffect(() => {
    if (!open || layoutMode !== 'docked' || typeof window === 'undefined') return
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !e.defaultPrevented) {
        e.preventDefault()
        closeTradePlanner()
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [open, layoutMode, closeTradePlanner])

  useEffect(() => {
    if (!open) {
      hydratedDraftKeyRef.current = null
      awaitingBrokerPriceTickerRef.current = null
      return
    }

    const draftKey = JSON.stringify([
      ticker.toUpperCase(),
      draft?.side ?? null,
      draft?.entryPrice ?? null,
      draft?.stopLoss ?? null,
      draft?.targetPrice ?? null,
      draft?.accountEquity ?? null,
    ])
    if (hydratedDraftKeyRef.current === draftKey) return
    hydratedDraftKeyRef.current = draftKey

    const matchedMark =
      brokerMatchesTicker && broker?.markPrice && broker.markPrice > 0
        ? broker.markPrice
        : null
    if (draft?.entryPrice == null && matchedMark === null && !quoteLastPrice) {
      awaitingBrokerPriceTickerRef.current = ticker.toUpperCase()
    } else {
      awaitingBrokerPriceTickerRef.current = null
    }

    const defaults = resolveTradePlannerHydrationDefaults({
      ticker,
      draft,
      realShield,
      userActualCapitalVnd,
      brokerEquity: broker?.metrics.equity,
      brokerCash: broker?.metrics.cash_balance,
      matchedMarkPrice: matchedMark,
      quoteLastPrice,
      isBlindUnrevealed,
    })

    setSide(defaults.side)
    setEquity(defaults.equity)
    setAvailableCash(defaults.availableCash)
    setAllowSimulatedOverCash(Boolean(replay?.active))
    setMaxPosPct(defaults.maxPosPct)
    setEntryPrice(defaults.entryPrice)
    setStopLoss(defaults.stopLoss)
    setTargetPrice(defaults.targetPrice)
  }, [
    open,
    ticker,
    draft,
    realShield,
    userActualCapitalVnd,
    brokerMatchesTicker,
    broker?.metrics.equity,
    broker?.metrics.cash_balance,
    broker?.markPrice,
    quoteLastPrice,
    isBlindUnrevealed,
    replay?.active,
  ])

  // When opened via cross-symbol chip without explicit `draft.entryPrice`, populate `markPrice` once `broker` switches to `ticker`
  useEffect(() => {
    if (
      !open ||
      awaitingBrokerPriceTickerRef.current !== ticker.toUpperCase() ||
      !brokerMatchesTicker ||
      !broker?.markPrice ||
      broker.markPrice <= 0
    ) {
      return
    }
    awaitingBrokerPriceTickerRef.current = null
    const defaults = resolveTradePlannerHydrationDefaults({
      ticker,
      draft,
      realShield,
      userActualCapitalVnd,
      brokerEquity: broker?.metrics.equity,
      brokerCash: broker?.metrics.cash_balance,
      matchedMarkPrice: broker.markPrice,
      quoteLastPrice,
      isBlindUnrevealed,
    })
    setEntryPrice(defaults.entryPrice)
    setStopLoss(defaults.stopLoss)
    setTargetPrice(defaults.targetPrice)
  }, [
    open,
    ticker,
    brokerMatchesTicker,
    broker?.markPrice,
    broker?.metrics.equity,
    broker?.metrics.cash_balance,
    draft,
    realShield,
    userActualCapitalVnd,
    quoteLastPrice,
    isBlindUnrevealed,
  ])

  useEffect(() => {
    const dlg = dialogRef.current
    if (!dlg) return
    const onClose = () => {
      if (layoutModeRef.current === 'modal') {
        closeTradePlanner()
      }
    }
    dlg.addEventListener('close', onClose)
    return () => dlg.removeEventListener('close', onClose)
  }, [closeTradePlanner])

  // Recompute plan via `sumi-core::journal::compute_trade_plan` whenever inputs change
  // (`cash >= 0` is allowed so `cash === 0` NEVER blanks out the 1-Slot Net R:R & Breakeven table!)
  useEffect(() => {
    if (!open) {
      setComputingPlan(false)
      return
    }
    const eq = Number(equity)
    const cash = Number(availableCash)
    const rPct = Number(riskPct)
    const mpPct = Number(maxPosPct)
    const ent = Number(entryPrice)
    const sl = Number(stopLoss)
    const tp = Number(targetPrice)
    if (
      ![eq, rPct, ent, sl, tp].every((v) => Number.isFinite(v) && v > 0) ||
      !Number.isFinite(cash) ||
      cash < 0
    ) {
      setComputingPlan(false)
      setPlan(null)
      return
    }
    const isDerivNow = !isBlindUnrevealed && isVn30FuturesTicker(ticker)
    const isVnCashEqNow =
      !isBlindUnrevealed &&
      !isDerivNow &&
      (ticker.startsWith('HOSE:') || ticker.startsWith('HNX:') || ticker.startsWith('UPCOM:'))
    const minOneLotCash = isDerivNow
      ? ent * 100_000 * 0.17 * 1.003
      : isVnCashEqNow
        ? ent * 100 * 1.003
        : ent
    const effectivePlanCash = resolveEffectiveComputePlanCash(
      eq,
      cash,
      allowSimulatedOverCash,
      minOneLotCash,
    )
    const effectiveEntryTimestampMs =
      replay?.active && replay.cutoffTimestampMs
        ? replay.blindDrill?.enabled && !replay.blindDrill.revealed
          ? null
          : replay.cutoffTimestampMs
        : yumekoAsOf
          ? Date.parse(`${yumekoAsOf}T07:00:00Z`)
          : null

    let cancelled = false
    setComputingPlan(true)
    const timer = window.setTimeout(() => {
      void api
        .computeTradePlan({
          ticker,
          side,
          accountEquity: eq,
          availableCash: effectivePlanCash,
          riskPct: rPct,
          maxPositionPct: Number.isFinite(mpPct) && mpPct > 0 ? mpPct : 12.5,
          entryPrice: ent,
          stopLoss: sl,
          targetPrice: tp,
          referencePrice: brokerMatchesTicker ? (broker?.vnBand?.reference ?? null) : null,
          entryTimestampMs:
            effectiveEntryTimestampMs !== null && Number.isFinite(effectiveEntryTimestampMs)
              ? effectiveEntryTimestampMs
              : null,
        })
        .then((res) => {
          if (!cancelled) {
            setPlan(res)
            setErrorMsg(null)
            setComputingPlan(false)
          }
        })
        .catch((err) => {
          if (!cancelled) {
            setPlan(null)
            setErrorMsg(String(err))
            setComputingPlan(false)
          }
        })
    }, 120)
    return () => {
      cancelled = true
      window.clearTimeout(timer)
    }
  }, [
    open,
    ticker,
    side,
    equity,
    availableCash,
    allowSimulatedOverCash,
    riskPct,
    maxPosPct,
    entryPrice,
    stopLoss,
    targetPrice,
    brokerMatchesTicker,
    broker?.vnBand?.reference,
    replay?.active,
    replay?.cutoffTimestampMs,
    replay?.blindDrill?.enabled,
    replay?.blindDrill?.revealed,
    yumekoAsOf,
  ])

  // Evaluate Pre-Trade Deja-Vu Guard (< 10ms) against 2021–2026 real trade history + real portfolio
  useEffect(() => {
    if (!open || isBlindUnrevealed) {
      setDejaVuVerdict(null)
      return
    }
    const effGuardAsOf = api.resolveReplayClampedCompanionAsOf(yumekoAsOf, replay)
    const eqNum = Number(equity)
    const entNum = Number(entryPrice)
    const planMatchesCurrentSizing = Boolean(
      plan &&
        Number.isFinite(eqNum) &&
        eqNum > 0 &&
        Number.isFinite(entNum) &&
        entNum > 0 &&
        Math.abs(plan.snappedEntry - entNum) / Math.max(entNum, 1) < 0.12 &&
        (plan.plannedRiskPctActual <= 0 ||
          Math.abs(plan.plannedRiskAmount / (plan.plannedRiskPctActual / 100) - eqNum) / eqNum <
            0.03),
    )
    const guardQuery = buildTradePlannerPretradeGuardQuery({
      ticker,
      side,
      entryPrice,
      stopLoss,
      targetPrice,
      plannedQuantity: planMatchesCurrentSizing ? (plan?.plannedQuantity ?? null) : null,
      equity,
      maxPosPct,
      paneAdjustment: activePane?.adjustment,
      routineStatus,
      yumekoAsOf: effGuardAsOf,
    })
    let cancelled = false
    const timer = window.setTimeout(() => {
      void api
        .companionEvaluatePretradeGuard(guardQuery)
        .then((res) => {
          if (!cancelled) setDejaVuVerdict(res)
        })
        .catch(() => {
          if (!cancelled) setDejaVuVerdict(null)
        })
    }, 90)
    return () => {
      cancelled = true
      window.clearTimeout(timer)
    }
  }, [
    open,
    isBlindUnrevealed,
    replay?.active,
    replay?.cutoffTimestampMs,
    ticker,
    side,
    entryPrice,
    stopLoss,
    targetPrice,
    equity,
    maxPosPct,
    activePane?.adjustment,
    plan?.plannedQuantity,
    routineStatus,
    yumekoAsOf,
  ])

  // 0ms stale-ticker firewall: never flash previous ticker's sizing or Deja-Vu verdict during 120ms debounce!
  const activePlan =
    plan && plan.ticker.trim().toUpperCase() === ticker.trim().toUpperCase() ? plan : null
  const rawDejaVu =
    dejaVuVerdict && isSameBareSymbol(dejaVuVerdict.symbol, ticker) ? dejaVuVerdict : null

  const activeRealHolding =
    realShield?.holdings.find((h) => isSameBareSymbol(h.symbol, ticker) && h.quantity > 0) ?? null
  const realHoldingTrimTicket =
    activeRealHolding && realShield
      ? computeRealHoldingTrimPlanVi(
          activeRealHolding,
          realShield.navVnd,
          realShield.maxSymbolAllocationPct,
        )
      : null
  const isTrimSellTicketActive = Boolean(
    !isBlindUnrevealed &&
      activeRealHolding &&
      appliedTrimShares !== null &&
      appliedTrimShares > 0,
  )
  const isAveragingDownLosingHolding = Boolean(
    !isBlindUnrevealed &&
      !isTrimSellTicketActive &&
      side === 'LONG' &&
      activeRealHolding &&
      (activeRealHolding.unrealizedPnlPct < -0.5 ||
        realHoldingTrimTicket?.tierKind === 'BREACH_SL'),
  )
  const activeDejaVu: PreTradeDejaVuGuardVerdictDto | null = (() => {
    if (isTrimSellTicketActive) {
      return null
    }
    if (!isAveragingDownLosingHolding || !activeRealHolding) {
      return rawDejaVu
    }
    const avgDownWarningVi = `Vị thế đang nắm \`${activeRealHolding.symbol}\` đang ở trạng thái ${activeRealHolding.unrealizedPnlPct.toFixed(1)}%${realHoldingTrimTicket?.tierKind === 'BREACH_SL' ? ' (đã vi phạm SL Keylevel)' : ''} — CẤM mua nhồi bình quân giá xuống (Cưa chân bàn)!`
    if (!rawDejaVu) {
      return {
        symbol: activeRealHolding.symbol,
        canonicalTicker: activeRealHolding.canonicalTicker,
        asOf: realShield?.asOf ?? '',
        passedClean: false,
        severity: 'HARD_VETO',
        currentSymbolWeightPct: activeRealHolding.navWeightPct,
        projectedSymbolWeightPct: activeRealHolding.navWeightPct + Number(maxPosPct || 12.5),
        maxSymbolAllocationPct: realShield?.maxSymbolAllocationPct ?? 20,
        openHoldingsCount: realShield?.holdings.length ?? 1,
        nineBallMaxHoldings: 6,
        triggeredWarnings: [
          {
            mistakeCode: 'M03_AVERAGING_DOWN_LOSER',
            shortCode: 'M03',
            titleVi: 'Bình quân giá xuống mã đang lỗ',
            historicalOccurrences: 1,
            historicalLosses: 1,
            historicalDamageVnd: Math.abs(Math.min(0, activeRealHolding.unrealizedPnlVnd)),
            recentExampleSymbol: activeRealHolding.symbol,
            recentExampleDate: realShield?.asOf ?? null,
            warningMessageVi: avgDownWarningVi,
          },
        ],
        matchedSymbolPastLosses: [],
        recommendedWaitPriceVnd: null,
        bannerMarkdownVi: `⛔ **[M03] HARD_VETO:** ${avgDownWarningVi}`,
      }
    }
    if (rawDejaVu.severity === 'HARD_VETO' && rawDejaVu.triggeredWarnings.some((w) => w.shortCode === 'M03')) {
      return rawDejaVu
    }
    const extraWarn = rawDejaVu.triggeredWarnings.some((w) => w.shortCode === 'M03')
      ? rawDejaVu.triggeredWarnings
      : [
          {
            mistakeCode: 'M03_AVERAGING_DOWN_LOSER',
            shortCode: 'M03',
            titleVi: 'Bình quân giá xuống mã đang lỗ',
            historicalOccurrences: 1,
            historicalLosses: 1,
            historicalDamageVnd: Math.abs(Math.min(0, activeRealHolding.unrealizedPnlVnd)),
            recentExampleSymbol: activeRealHolding.symbol,
            recentExampleDate: realShield?.asOf ?? null,
            warningMessageVi: avgDownWarningVi,
          },
          ...rawDejaVu.triggeredWarnings,
        ]
    return {
      ...rawDejaVu,
      passedClean: false,
      severity: 'HARD_VETO',
      triggeredWarnings: extraWarn,
      bannerMarkdownVi: `⛔ **[M03] HARD_VETO:** ${avgDownWarningVi}\n\n${rawDejaVu.bannerMarkdownVi}`,
    }
  })()

  const isVn30Futures =
    !isBlindUnrevealed &&
    (isVn30FuturesTicker(ticker) || (activePlan?.venue ?? '').toUpperCase() === 'VN30F')
  const isBlindMoney = isBlindDrillMoneyContext(isBlindUnrevealed, ticker, activePlan?.venue)
  const isVnd =
    !isBlindMoney &&
    (['HOSE', 'HNX', 'UPCOM', 'VN30F'].includes((activePlan?.venue ?? '').toUpperCase()) ||
      ticker.startsWith('HOSE:') ||
      ticker.startsWith('HNX:') ||
      ticker.startsWith('UPCOM:'))
  const fmtMoney = (v: number, forceVnd = false) =>
    formatWorkstationMoney(v, { isVnd: forceVnd || isVnd, isBlind: !forceVnd && isBlindMoney })

  const numericCash = Math.max(0, Number(availableCash) || 0)
  const numericEq = Math.max(0, Number(equity) || 0)
  const numericMaxPosPct = Math.max(0, Number(maxPosPct) || 12.5)
  const slotTargetNotional = numericEq * (numericMaxPosPct / 100)
  const awaitingMarginOrPlan = !activePlan && !errorMsg && (computingPlan || isVn30Futures)
  const requiredCashNow = isTrimSellTicketActive
    ? 0
    : activePlan
      ? activePlan.marginRequired
      : awaitingMarginOrPlan
        ? 0
        : slotTargetNotional
  const cashShortfallVnd = isTrimSellTicketActive
    ? 0
    : activePlan
      ? Math.max(0, activePlan.marginRequired - numericCash)
      : awaitingMarginOrPlan
        ? 0
        : Math.max(0, slotTargetNotional - numericCash)
  const cashCappedBelowTargetSlot =
    !isTrimSellTicketActive &&
    !awaitingMarginOrPlan &&
    !isVn30Futures &&
    !allowSimulatedOverCash &&
    numericCash > 0 &&
    numericCash + 1 < slotTargetNotional
  const cashCoveragePct =
    requiredCashNow > 0 ? Math.min(100, Math.max(0, (numericCash / requiredCashNow) * 100)) : 100
  const sendBlockedByCashShortfall =
    !isTrimSellTicketActive &&
    !awaitingMarginOrPlan &&
    Boolean(activePlan) &&
    !replay?.active &&
    !allowSimulatedOverCash &&
    cashShortfallVnd > 0
  const sendBlockedByAveragingDownVeto =
    !isTrimSellTicketActive &&
    !replay?.active &&
    !allowSimulatedOverCash &&
    isAveragingDownLosingHolding

  const handleApplyTrimSellTicket = (sellShares: number) => {
    if (!activeRealHolding || sellShares <= 0) return
    setAppliedTrimShares(sellShares)
    const refPx =
      activeRealHolding.marketPriceVnd > 0
        ? snapPriceToVenueTick(ticker, activeRealHolding.marketPriceVnd)
        : Number(entryPrice) || 0
    if (refPx > 0) {
      setEntryPrice(String(refPx))
    }
  }

  const handleConfirmTrimSellTicket = () => {
    if (!activeRealHolding || !appliedTrimShares || appliedTrimShares <= 0) return
    const rawPx = Number(entryPrice) || activeRealHolding.marketPriceVnd || 0
    const snappedPx = rawPx > 0 ? snapPriceToVenueTick(ticker, rawPx) : 0
    const slPx =
      activeRealHolding.stopLossKeylevelVnd && activeRealHolding.stopLossKeylevelVnd > 0
        ? activeRealHolding.stopLossKeylevelVnd
        : null
    upsertSymbolPlanNote({
      ticker,
      stance: 'TRIM_WATCH',
      triggerPriceVnd: snappedPx > 0 ? snappedPx : null,
      stopLossVnd: slPx,
      targetPriceVnd: null,
      noteVi: `Bán hạ ${appliedTrimShares.toLocaleString('en-US')} CP (${realHoldingTrimTicket?.tierKind === 'BREACH_SL' ? 'Gãy SL Keylevel' : realHoldingTrimTicket?.tierKind === 'OVERWEIGHT_TRIM' ? 'Hạ tỷ trọng vượt trần 20%' : 'Khóa lãi 50%'})`,
    })
    if (snappedPx > 0) {
      useWorkspaceStore.setState({
        paperBrokerDraft: {
          nonce: Date.now(),
          ticker,
          side: 'SELL',
          quantity: appliedTrimShares,
          price: snappedPx,
          stopLoss: null,
          takeProfit: null,
        },
      })
    }
    pushToast(
      'success',
      `✂️ Đã ghim phiếu bán hạ ${appliedTrimShares.toLocaleString('en-US')} CP ${activeRealHolding.symbol}${snappedPx > 0 ? ` @ ${snappedPx.toLocaleString('en-US')}đ` : ''} lên biểu đồ & nạp sẵn vào Sổ Tập!`,
    )
    closeTradePlanner()
  }

  const handleSendToPaperBroker = async () => {
    if (
      !activePlan ||
      activePlan.plannedQuantity <= 0 ||
      sendBlockedByCashShortfall ||
      sendBlockedByAveragingDownVeto
    ) {
      return
    }
    setSubmitting(true)
    try {
      const updated = await api.brokerSubmitOrder({
        ticker,
        interval: activePane.interval,
        side: activePlan.side === 'SHORT' ? 'SELL' : 'BUY',
        vnOrderType: 'LO',
        quantity: activePlan.plannedQuantity,
        price: activePlan.snappedEntry,
        stopLoss: activePlan.snappedStop,
        takeProfit: activePlan.snappedTarget,
      })
      setBrokerSnapshot(updated)
      if (activePlan.breakeven1rTriggerPrice && activePlan.venue === 'VN30F') {
        await createNewAlert(
          ticker,
          activePlan.side === 'SHORT' ? 'cross_below' : 'cross_above',
          activePlan.breakeven1rTriggerPrice,
          `S11 Phái sinh đạt +1.0R (${activePlan.breakeven1rTriggerPrice.toFixed(1)}) — Dời SL về Hòa vốn!`,
        )
      }
      pushToast(
        'success',
        `Đã gửi lệnh ${activePlan.side === 'SHORT' ? 'BÁN' : 'MUA'} LO ${activePlan.plannedQuantity.toLocaleString('en-US')} ${isVn30Futures ? 'HĐ' : ''} ${ticker} @ ${activePlan.snappedEntry.toLocaleString('en-US')} (SL ${activePlan.snappedStop.toLocaleString('en-US')} / TP ${activePlan.snappedTarget.toLocaleString('en-US')})`,
      )
      closeTradePlanner()
    } catch (err) {
      pushToast('error', String(err))
    } finally {
      setSubmitting(false)
    }
  }

  const handleSendThreeTranches = async () => {
    if (
      !activePlan ||
      !activePlan.trancheTickets ||
      activePlan.trancheTickets.length === 0 ||
      sendBlockedByCashShortfall ||
      sendBlockedByAveragingDownVeto
    ) {
      return
    }
    setSubmitting(true)
    try {
      let latestSnap = null
      for (const tk of activePlan.trancheTickets) {
        if (tk.quantity <= 0) continue
        latestSnap = await api.brokerSubmitOrder({
          ticker,
          interval: activePane.interval,
          side: activePlan.side === 'SHORT' ? 'SELL' : 'BUY',
          vnOrderType: tk.orderType as 'LO' | 'STOP',
          quantity: tk.quantity,
          price: tk.triggerPrice,
          stopLoss: tk.stopLoss,
          takeProfit: tk.takeProfit,
        })
      }
      if (latestSnap) setBrokerSnapshot(latestSnap)
      const isBlindNow = Boolean(
        replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed,
      )
      if (!isBlindNow) {
        await createNewAlert(
          ticker,
          'cross_below',
          activePlan.snappedStop,
          `Chuông kiểm định T+3 / Keylevel SL (${activePlan.snappedStop.toLocaleString('en-US')}) — đánh giá giữ kho hay Time-Stop!`,
        )
      }
      pushToast(
        'success',
        `Đã rải ${activePlan.trancheTickets.length} phiếu đi vốn 1/3 QMV (${activePlan.plannedQuantity.toLocaleString('en-US')} CP) + cài chuông T+3 / SL`,
      )
      closeTradePlanner()
    } catch (err) {
      pushToast('error', String(err))
    } finally {
      setSubmitting(false)
    }
  }

  const isDocked = layoutMode === 'docked'

  const plannerInnerContent = (
    <>
      <div
        className="flex items-center justify-between gap-2 px-3.5 py-2.5 shrink-0"
        style={{ borderBottom: '1px solid var(--tv-border)' }}
      >
        <div className="flex items-center gap-2 min-w-0">
          <Calculator className="w-4 h-4 shrink-0" style={{ color: 'var(--tv-accent-text)' }} />
          <div className="min-w-0">
            <div className="flex items-center gap-1.5 flex-wrap">
              <h2 id="trade-planner-title" className="m-0 text-[13.5px] font-semibold truncate">
                {isDocked ? `Phiếu Lập Lệnh — ${ticker}` : `Kế Hoạch Đi Vốn & Quản Trị Rủi Ro — ${ticker}`}
              </h2>
              {isVn30Futures && (
                <span
                  className="px-1.5 py-0.5 rounded text-[11px] font-bold"
                  style={{
                    backgroundColor: 'color-mix(in srgb, var(--tv-accent) 15%, transparent)',
                    color: 'var(--tv-accent-text)',
                  }}
                >
                  Phái sinh VN30F · T+0
                </span>
              )}
            </div>
            <div className="text-[11px] truncate" style={{ color: 'var(--tv-text-secondary)' }}>
              {isVn30Futures
                ? 'HĐTL VN30 · 100,000 ₫/điểm · Bước 0.1đ · Ký quỹ T+0'
                : isBlindMoney
                  ? 'Luyện Mù Dojo · Đơn vị trung tính (Điểm / đv) · Net R:R QMV'
                  : isDocked
                    ? '1 Slot = 12.5% NAV · Lô 100 CP · Vừa kéo/zoom biểu đồ vừa chỉnh lệnh'
                    : 'Chuẩn 1 Full Slot = 12.5% NAV · Lô chẵn 100 CP · Trừ phí/thuế/trượt giá T+2.5 và đối chiếu Tiền mặt khả dụng'}
            </div>
          </div>
        </div>
        <div className="flex items-center gap-1 shrink-0">
          <button
            type="button"
            data-testid="trade-planner-toggle-layout-btn"
            onClick={togglePlannerLayoutMode}
            className="tv-btn h-[26px] px-2 text-[11px] font-semibold"
            title={
              isDocked
                ? 'Mở rộng phiếu lệnh ra giữa màn hình (Modal)'
                : 'Neo phiếu lệnh sang cạnh phải để vừa kéo/zoom biểu đồ vừa tinh chỉnh Entry / SL / TP'
            }
          >
            {isDocked ? (
              <>
                <Maximize2 className="w-3.5 h-3.5 shrink-0" />
                <span>Rộng giữa màn</span>
              </>
            ) : (
              <>
                <PanelRight className="w-3.5 h-3.5 shrink-0" />
                <span>Neo cạnh</span>
              </>
            )}
          </button>
          <button
            type="button"
            className="tv-icon-btn w-[28px] h-[28px] min-w-[28px] min-h-[28px]"
            onClick={closeTradePlanner}
            aria-label="Đóng Trade Planner"
          >
            <X className="w-4 h-4" />
          </button>
        </div>
      </div>

      {/* Tier-2 Pre-Trade Deja-Vu Guard: pinned ABOVE scroll fold, default <= 36px height */}
      {activeDejaVu && (
        <div
          data-testid="pretrade-deja-vu-banner"
          className="shrink-0 text-[11px]"
          style={{
            backgroundColor:
              activeDejaVu.severity === 'HARD_VETO' || activeDejaVu.severity === 'HIGH_RISK_DEJA_VU'
                ? 'color-mix(in srgb, var(--tv-down) 12%, var(--tv-bg-panel))'
                : activeDejaVu.severity === 'CAUTION'
                  ? 'color-mix(in srgb, var(--tv-warn-text) 12%, var(--tv-bg-panel))'
                  : 'color-mix(in srgb, var(--tv-up) 10%, var(--tv-bg-panel))',
            borderBottom:
              activeDejaVu.severity === 'HARD_VETO' || activeDejaVu.severity === 'HIGH_RISK_DEJA_VU'
                ? '1px solid color-mix(in srgb, var(--tv-down) 45%, var(--tv-border))'
                : activeDejaVu.severity === 'CAUTION'
                  ? '1px solid color-mix(in srgb, var(--tv-warn-text) 45%, var(--tv-border))'
                  : '1px solid color-mix(in srgb, var(--tv-up) 40%, var(--tv-border))',
          }}
        >
          <div className="h-[34px] px-3.5 flex items-center justify-between gap-2 tabular-nums">
            <div className="min-w-0 flex items-center gap-1.5 truncate">
              {activeDejaVu.passedClean ? (
                <ShieldCheck className="w-3.5 h-3.5 shrink-0" style={{ color: 'var(--tv-up-text)' }} />
              ) : (
                <ShieldAlert
                  className="w-3.5 h-3.5 shrink-0"
                  style={{
                    color:
                      activeDejaVu.severity === 'HARD_VETO' || activeDejaVu.severity === 'HIGH_RISK_DEJA_VU'
                        ? 'var(--tv-down-text)'
                        : 'var(--tv-warn-text)',
                  }}
                />
              )}
              <span className="font-semibold shrink-0">
                Còi Gác Cổng Vết Xe Đổ ({activeDejaVu.severity})
              </span>
              <span className="truncate" style={{ color: 'var(--tv-text-secondary)' }}>
                · Tỷ trọng <strong>{activeDejaVu.currentSymbolWeightPct.toFixed(1)}%</strong> →{' '}
                <strong>{activeDejaVu.projectedSymbolWeightPct.toFixed(1)}%</strong>/
                {activeDejaVu.maxSymbolAllocationPct.toFixed(0)}% · Giữ{' '}
                <strong>
                  {activeDejaVu.openHoldingsCount}/{activeDejaVu.nineBallMaxHoldings}
                </strong>{' '}
                mã
              </span>
            </div>
            <div className="shrink-0 flex items-center gap-1.5">
              {typeof activeDejaVu.recommendedWaitPriceVnd === 'number' &&
                activeDejaVu.recommendedWaitPriceVnd > 0 && (
                  <button
                    type="button"
                    className="tv-btn h-6 px-2 text-[10.5px] font-semibold"
                    style={{ color: 'var(--tv-up-text)' }}
                    onClick={() =>
                      setEntryPrice(String(Math.round(activeDejaVu.recommendedWaitPriceVnd!)))
                    }
                    title={`Áp giá chờ Chạm 2 (${fmtMoney(activeDejaVu.recommendedWaitPriceVnd, true)})`}
                  >
                    Chạm 2: {fmtMoney(activeDejaVu.recommendedWaitPriceVnd, true)}
                  </button>
                )}
              <button
                type="button"
                data-testid="trade-planner-dejavu-toggle"
                aria-expanded={dejaVuExpanded}
                onClick={() => setDejaVuExpanded((prev) => !prev)}
                className="tv-btn h-6 px-2 text-[10.5px] font-semibold"
              >
                {dejaVuExpanded
                  ? '▴ Thu gọn'
                  : `▾ Chi tiết${activeDejaVu.triggeredWarnings.length > 0 ? ` (${activeDejaVu.triggeredWarnings.length})` : ''}`}
              </button>
            </div>
          </div>

          {dejaVuExpanded && (
            <div
              className="max-h-36 overflow-y-auto tv-scroll px-3.5 py-2 space-y-1.5"
              style={{ borderTop: '1px dashed var(--tv-border)' }}
            >
              <div style={{ color: 'var(--tv-text-primary)' }}>
                <FormattedAgentMarkdown text={activeDejaVu.bannerMarkdownVi} />
              </div>
              {(activeDejaVu.matchedSymbolPastLosses ?? []).length > 0 && (
                <div className="space-y-1 pt-1" style={{ borderTop: '1px dashed var(--tv-border)' }}>
                  {(activeDejaVu.matchedSymbolPastLosses ?? []).slice(0, 2).map((loss) => {
                    const openSummary = formatMatchedPastLossOpenSummaryVi(loss, fmtMillionShort)
                    return (
                      <div key={loss.campaignId} className="text-[11px] leading-snug">
                        {openSummary ? (
                          <span>{openSummary}</span>
                        ) : (
                          <span>
                            <strong>
                              {loss.entryDate} → {loss.exitDate ?? 'Đang giữ'}:
                            </strong>{' '}
                            <span className="font-semibold" style={{ color: 'var(--tv-down-text)' }}>
                              {loss.realizedNetPnlVnd >= 0 ? '+' : '-'}
                              {fmtMillionShort(loss.realizedNetPnlVnd)} ({loss.realizedReturnPct.toFixed(1)}%)
                            </span>
                          </span>
                        )}
                      </div>
                    )
                  })}
                </div>
              )}
              {activeDejaVu.triggeredWarnings.some((w) =>
                w.warningMessageVi.includes('[Kế hoạch Tuần'),
              ) && (
                <div
                  data-testid="weekly-plan-fomo-warnings"
                  className="pt-1.5 mt-1 space-y-1"
                  style={{ borderTop: '1px dashed color-mix(in srgb, var(--tv-down) 35%, var(--tv-border))' }}
                >
                  {activeDejaVu.triggeredWarnings
                    .filter((w) => w.warningMessageVi.includes('[Kế hoạch Tuần'))
                    .map((w, idx) => (
                      <div
                        key={`${w.shortCode}-${idx}`}
                        className="flex items-start justify-between gap-2 text-[11px]"
                      >
                        <span className="inline-flex items-start gap-1.5">
                          <AlertTriangle className="w-3.5 h-3.5 shrink-0 mt-0.5" style={{ color: 'var(--tv-down-text)' }} />
                          <FormattedAgentMarkdown text={`**[${w.shortCode}] ${w.titleVi}:** ${w.warningMessageVi}`} />
                        </span>
                      </div>
                    ))}
                  {typeof activeDejaVu.recommendedWaitPriceVnd === 'number' &&
                    activeDejaVu.recommendedWaitPriceVnd > 0 && (
                      <div className="pt-1">
                        <button
                          type="button"
                          className="tv-btn h-6 px-2 text-[11px]"
                          style={{ color: 'var(--tv-up-text)' }}
                          onClick={() =>
                            setEntryPrice(String(Math.round(activeDejaVu.recommendedWaitPriceVnd!)))
                          }
                        >
                          Áp giá chờ Chạm 2 ({fmtMoney(activeDejaVu.recommendedWaitPriceVnd, true)})
                        </button>
                      </div>
                    )}
                </div>
              )}
            </div>
          )}
        </div>
      )}

      <div className="flex-1 min-h-0 p-3.5 space-y-2.5 overflow-y-auto tv-scroll">
        {realShield && (
          <div
            className="flex flex-wrap items-center justify-between gap-2 px-2.5 py-1.5 rounded text-[11px] tabular-nums"
            style={{
              backgroundColor: 'color-mix(in srgb, #2962FF 10%, var(--tv-bg-elevated))',
              border: '1px solid color-mix(in srgb, #2962FF 35%, var(--tv-border))',
            }}
          >
            <span className="inline-flex items-center gap-1.5">
              <Wallet className="w-3.5 h-3.5" style={{ color: 'var(--tv-accent-text)' }} />
              <span>
                Đã nạp Danh mục: <strong>NAV {fmtMoney(realShield.navVnd, true)}</strong> · Tiền mặt{' '}
                <strong>{fmtMoney(realShield.cashVnd, true)}</strong> ({realShield.cashRatioPct.toFixed(1)}%) · Trần{' '}
                <strong>{Math.round(realShield.maxSymbolAllocationPct)}%</strong>/mã
              </span>
            </span>
            <button
              type="button"
              className="tv-btn h-6 px-2 text-[11px]"
              style={{ color: 'var(--tv-accent-text)' }}
              onClick={() => {
                setAppliedTrimShares(null)
                setEquity(String(Math.round(realShield.navVnd)))
                setAvailableCash(String(Math.round(Math.max(realShield.cashVnd, 0))))
                setAllowSimulatedOverCash(false)
                setMaxPosPct('12.5')
              }}
            >
              Áp vốn danh mục (1 Slot 12.5%)
            </button>
          </div>
        )}

        {/* Existing Real Holding Position-Reduction / Trim Calculator (`Tầng 1 Gãy SL` / `Tầng 2 Quá trần 20%` / `Tầng 3 Khóa lãi`) */}
        {activeRealHolding && realHoldingTrimTicket && (
          <div
            data-testid="real-holding-trim-ticket"
            className="p-2.5 rounded space-y-1.5 text-[11px] tabular-nums"
            style={{
              backgroundColor:
                realHoldingTrimTicket.tierKind === 'BREACH_SL'
                  ? 'color-mix(in srgb, var(--tv-down) 12%, var(--tv-bg-elevated))'
                  : realHoldingTrimTicket.tierKind === 'OVERWEIGHT_TRIM'
                    ? 'color-mix(in srgb, var(--tv-warn-text) 12%, var(--tv-bg-elevated))'
                    : realHoldingTrimTicket.tierKind === 'PROFIT_LOCK'
                      ? 'color-mix(in srgb, var(--tv-up) 10%, var(--tv-bg-elevated))'
                      : 'var(--tv-bg-elevated)',
              border: `1px solid ${
                realHoldingTrimTicket.tierKind === 'BREACH_SL'
                  ? 'color-mix(in srgb, var(--tv-down) 45%, var(--tv-border))'
                  : realHoldingTrimTicket.tierKind === 'OVERWEIGHT_TRIM'
                    ? 'color-mix(in srgb, var(--tv-warn-text) 45%, var(--tv-border))'
                    : realHoldingTrimTicket.tierKind === 'PROFIT_LOCK'
                      ? 'color-mix(in srgb, var(--tv-up) 40%, var(--tv-border))'
                      : 'var(--tv-border)'
              }`,
            }}
          >
            <div className="flex flex-wrap items-center justify-between gap-2">
              <strong className="text-[11.5px]">{realHoldingTrimTicket.headlineVi}</strong>
              <span>
                Đang giữ: <strong>{activeRealHolding.quantity.toLocaleString('en-US')} CP</strong> (
                {activeRealHolding.navWeightPct.toFixed(1)}% NAV · Khả dụng{' '}
                <strong>{realHoldingTrimTicket.sellableQty.toLocaleString('en-US')}</strong>
                {realHoldingTrimTicket.lockedT2Qty > 0
                  ? ` / Chờ T+2.5: ${realHoldingTrimTicket.lockedT2Qty.toLocaleString('en-US')}`
                  : ''}
                )
              </span>
            </div>
            <div style={{ color: 'var(--tv-text-secondary)' }}>
              {realHoldingTrimTicket.guidanceVi}
            </div>
            {realHoldingTrimTicket.recommendedSellShares > 0 && (
              <div className="flex flex-wrap items-center justify-between gap-2 pt-0.5 font-semibold">
                <span>
                  Khối lượng cần bán hạ hôm nay:{' '}
                  <strong
                    data-testid="real-holding-recommended-sell-shares"
                    style={{
                      color:
                        realHoldingTrimTicket.tierKind === 'PROFIT_LOCK'
                          ? 'var(--tv-up-text)'
                          : 'var(--tv-down-text)',
                    }}
                  >
                    {realHoldingTrimTicket.recommendedSellShares.toLocaleString('en-US')} CP
                  </strong>{' '}
                  (Thu về ~{fmtMoney(realHoldingTrimTicket.estimatedProceedsVnd, true)} · Tỷ trọng sau hạ:{' '}
                  {realHoldingTrimTicket.targetWeightPctAfterTrim.toFixed(1)}% NAV)
                </span>
                <div className="flex items-center gap-1.5 shrink-0">
                  {isTrimSellTicketActive ? (
                    <button
                      type="button"
                      data-testid="trade-planner-cancel-trim-btn"
                      onClick={() => setAppliedTrimShares(null)}
                      className="px-2 py-0.5 rounded text-[11px] font-semibold border bg-transparent cursor-pointer"
                      style={{
                        borderColor: 'var(--tv-border)',
                        color: 'var(--tv-text-secondary)',
                      }}
                    >
                      Quay về tính lệnh Mua
                    </button>
                  ) : null}
                  <button
                    type="button"
                    data-testid="trade-planner-apply-trim-btn"
                    onClick={() =>
                      handleApplyTrimSellTicket(realHoldingTrimTicket.recommendedSellShares)
                    }
                    className="px-2.5 py-0.5 rounded text-[11px] font-bold text-white border-0 cursor-pointer shrink-0"
                    style={{
                      backgroundColor:
                        realHoldingTrimTicket.tierKind === 'PROFIT_LOCK'
                          ? '#047857'
                          : '#C81E1E',
                    }}
                    title={`Chuyển phiếu sang chế độ Bán hạ ${realHoldingTrimTicket.recommendedSellShares.toLocaleString('en-US')} CP khả dụng`}
                  >
                    {isTrimSellTicketActive
                      ? `✓ Đang áp bán hạ ${appliedTrimShares?.toLocaleString('en-US')} CP`
                      : `Áp khối lượng bán hạ ${realHoldingTrimTicket.recommendedSellShares.toLocaleString('en-US')} CP`}
                  </button>
                </div>
              </div>
            )}
          </div>
        )}

        {/* Direction & Capital Inputs */}
        <div className={`grid grid-cols-2 ${isDocked ? '' : 'sm:grid-cols-5'} gap-2 text-[11.5px]`}>
          <label className="space-y-1">
            <span style={{ color: 'var(--tv-text-secondary)' }}>Chiều vị thế</span>
            <select
              data-testid="trade-planner-side-select"
              value={side}
              onChange={(e) => {
                setAppliedTrimShares(null)
                handleSideChange(e.target.value as 'LONG' | 'SHORT')
              }}
              className="w-full px-2 py-1 rounded"
              style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
            >
              <option value="LONG">LONG (Mua)</option>
              <option value="SHORT">SHORT (Bán khống / PS)</option>
            </select>
          </label>
          <label className="space-y-1">
            <span style={{ color: 'var(--tv-text-secondary)' }}>
              Vốn NAV ({isBlindMoney ? 'đv' : isVnd ? 'VND' : 'USD'})
            </span>
            <input
              type="number"
              value={equity}
              onChange={(e) => setEquity(e.target.value)}
              className="w-full px-2 py-1 rounded tabular-nums no-spinner"
              style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
            />
          </label>
          <label className="space-y-1">
            <span style={{ color: 'var(--tv-text-secondary)' }}>Tiền mặt khả dụng</span>
            <input
              type="number"
              min={0}
              aria-label="Tiền mặt khả dụng"
              value={availableCash}
              onChange={(e) => setAvailableCash(e.target.value)}
              className="w-full px-2 py-1 rounded tabular-nums no-spinner"
              style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
            />
          </label>
          <label className="space-y-1">
            <span style={{ color: 'var(--tv-text-secondary)' }}>Rủi ro tối đa (%)</span>
            <input
              type="number"
              step="0.25"
              value={riskPct}
              onChange={(e) => setRiskPct(e.target.value)}
              className="w-full px-2 py-1 rounded tabular-nums no-spinner"
              style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
            />
          </label>
          <label className="space-y-1">
            <div className="flex items-center justify-between gap-1">
              <span style={{ color: 'var(--tv-text-secondary)' }}>Trần Slot (%)</span>
              <span className="inline-flex items-center gap-0.5">
                <button
                  type="button"
                  onClick={() => setMaxPosPct('12.5')}
                  className="min-h-[24px] px-1.5 rounded text-[10px] font-semibold border-0 cursor-pointer"
                  style={{
                    backgroundColor: Number(maxPosPct) === 12.5 ? 'var(--tv-accent-soft)' : 'var(--tv-hover)',
                    color: Number(maxPosPct) === 12.5 ? 'var(--tv-accent-text)' : 'var(--tv-text-secondary)',
                  }}
                  title="Chuẩn 1 Full Slot = 12.5% NAV (8 Slot tối đa)"
                >
                  12.5%
                </button>
                <button
                  type="button"
                  onClick={() =>
                    setMaxPosPct(String(Math.round(realShield?.maxSymbolAllocationPct ?? 20)))
                  }
                  className="min-h-[24px] px-1.5 rounded text-[10px] font-semibold border-0 cursor-pointer"
                  style={{
                    backgroundColor:
                      Number(maxPosPct) === Math.round(realShield?.maxSymbolAllocationPct ?? 20)
                        ? 'var(--tv-accent-soft)'
                        : 'var(--tv-hover)',
                    color:
                      Number(maxPosPct) === Math.round(realShield?.maxSymbolAllocationPct ?? 20)
                        ? 'var(--tv-accent-text)'
                        : 'var(--tv-text-secondary)',
                  }}
                  title="Trần tối đa trên 1 mã (20% NAV)"
                >
                  {Math.round(realShield?.maxSymbolAllocationPct ?? 20)}%
                </button>
              </span>
            </div>
            <input
              type="number"
              step="2.5"
              value={maxPosPct}
              onChange={(e) => setMaxPosPct(e.target.value)}
              className="w-full px-2 py-1 rounded tabular-nums no-spinner"
              style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-border)' }}
            />
          </label>
        </div>

        {/* Live Cash-Sufficiency Bar (never blanks R:R when cash === 0, never silently inflates real cash to NAV!) */}
        <div
          data-testid="trade-planner-cash-bar"
          className="px-2.5 py-2 rounded space-y-1.5 text-[11px] tabular-nums"
          style={{
            backgroundColor:
              cashShortfallVnd > 0 || cashCappedBelowTargetSlot
                ? 'color-mix(in srgb, var(--tv-warn-text) 11%, var(--tv-bg-elevated))'
                : 'var(--tv-bg-elevated)',
            border: `1px solid ${
              cashShortfallVnd > 0 || cashCappedBelowTargetSlot
                ? 'color-mix(in srgb, var(--tv-warn-text) 45%, var(--tv-border))'
                : 'var(--tv-border)'
            }`,
          }}
        >
          <div className="flex flex-wrap items-center justify-between gap-2">
            <span>
              Tiền mặt khả dụng: <strong>{fmtMoney(numericCash)}</strong> / Cần giải ngân:{' '}
              <strong>
                {isTrimSellTicketActive
                  ? `0 ₫ (Bán thu về ~${fmtMoney((Number(entryPrice) || activeRealHolding?.marketPriceVnd || 0) * (appliedTrimShares ?? 0), true)})`
                  : awaitingMarginOrPlan
                    ? 'Đang tính ký quỹ...'
                    : fmtMoney(requiredCashNow)}
              </strong>
              {cashShortfallVnd > 0 && (
                <span style={{ color: 'var(--tv-warn-text)' }}>
                  {' '}
                  · Thiếu hụt <strong>{fmtMoney(cashShortfallVnd)}</strong> — cần hạ tỷ trọng mã cũ trước khi giải ngân mới
                </span>
              )}
              {cashShortfallVnd <= 0 && cashCappedBelowTargetSlot && (
                <span style={{ color: 'var(--tv-warn-text)' }}>
                  {' '}
                  · Đang giới hạn khối lượng theo tiền mặt khả dụng (1 Slot {maxPosPct}% = {fmtMoney(slotTargetNotional)})
                </span>
              )}
            </span>
            <label className="inline-flex items-center gap-1.5 cursor-pointer select-none font-medium">
              <input
                type="checkbox"
                checked={allowSimulatedOverCash}
                onChange={(e) => setAllowSimulatedOverCash(e.target.checked)}
              />
              <span>Mô phỏng Paper / Cơ cấu đảo mã</span>
            </label>
          </div>
          <div
            className="w-full h-1.5 rounded overflow-hidden"
            style={{ backgroundColor: 'var(--tv-bg-panel)' }}
          >
            <div
              className="h-full w-full rounded origin-left transition-[transform,background-color] duration-150 motion-reduce:transition-none"
              style={{
                transform: `scaleX(${Math.min(1, Math.max(0.03, cashCoveragePct / 100))})`,
                backgroundColor:
                  cashShortfallVnd > 0
                    ? '#F23645'
                    : cashCappedBelowTargetSlot
                      ? '#B45309'
                      : '#089981',
              }}
            />
          </div>
        </div>

        {/* Entry / Stop Loss / Take Profit */}
        <div className="grid grid-cols-3 gap-2 text-[11.5px]">
          <label className="space-y-1">
            <span className="font-semibold" style={{ color: 'var(--tv-accent-text)' }}>
              Giá vào (Entry){isBlindMoney || isVn30Futures ? ' · Điểm' : ''}
            </span>
            <input
              type="number"
              step="any"
              value={entryPrice}
              onChange={(e) => setEntryPrice(e.target.value)}
              className="w-full px-2 py-1.5 rounded font-semibold tabular-nums no-spinner"
              style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-accent)' }}
            />
          </label>
          <label className="space-y-1">
            <span className="font-semibold" style={{ color: 'var(--tv-down-text)' }}>Điểm cắt lỗ (SL)</span>
            <input
              type="number"
              step="any"
              value={stopLoss}
              onChange={(e) => setStopLoss(e.target.value)}
              className="w-full px-2 py-1.5 rounded font-semibold tabular-nums no-spinner"
              style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-down)' }}
            />
          </label>
          <label className="space-y-1">
            <span className="font-semibold" style={{ color: 'var(--tv-up-text)' }}>Mục tiêu chốt lời (TP)</span>
            <input
              type="number"
              step="any"
              value={targetPrice}
              onChange={(e) => setTargetPrice(e.target.value)}
              className="w-full px-2 py-1.5 rounded font-semibold tabular-nums no-spinner"
              style={{ backgroundColor: 'var(--tv-bg-input)', color: 'var(--tv-text-primary)', border: '1px solid var(--tv-up)' }}
            />
          </label>
        </div>

        {errorMsg && (
          <div
            className="p-2.5 rounded text-[11.5px]"
            style={{
              color: 'var(--tv-down-text)',
              backgroundColor: 'color-mix(in srgb, var(--tv-down) 12%, transparent)',
              border: '1px solid color-mix(in srgb, var(--tv-down) 42%, var(--tv-border))',
            }}
          >
            {errorMsg}
          </div>
        )}

        {activePlan && (
          <>
            {/* Key Sizing Metrics */}
            <div
              className={`grid grid-cols-2 ${isDocked ? '' : 'sm:grid-cols-4'} gap-2 p-3 rounded tabular-nums`}
              style={{ backgroundColor: 'var(--tv-bg-elevated)', border: '1px solid var(--tv-border)' }}
            >
              <div>
                <div className="text-[11px]" style={{ color: 'var(--tv-text-secondary)' }}>
                  {isVn30Futures
                    ? 'Khối lượng chuẩn (Hợp đồng)'
                    : `Khối lượng chuẩn (${isBlindMoney ? 'Dojo' : activePlan.venue})`}
                </div>
                <div className="text-[16px] font-bold" style={{ color: 'var(--tv-accent-text)' }}>
                  {activePlan.plannedQuantity.toLocaleString('en-US')}{' '}
                  <span className="text-[11px] font-semibold">
                    {isVn30Futures ? 'HĐ' : isBlindMoney ? 'đv' : 'CP'}
                  </span>
                </div>
                {isVn30Futures && (
                  <div className="text-[11px]" style={{ color: 'var(--tv-text-secondary)' }}>
                    100,000 ₫/điểm · T+0
                  </div>
                )}
              </div>
              <div>
                <div className="text-[11px]" style={{ color: 'var(--tv-text-secondary)' }}>Net R:R (sau phí/thuế)</div>
                <div
                  className="text-[16px] font-bold"
                  style={{
                    color:
                      activePlan.netRMultiple >= 2
                        ? 'var(--tv-up-text)'
                        : activePlan.netRMultiple >= 1.2
                          ? 'var(--tv-warn-text)'
                          : 'var(--tv-down-text)',
                  }}
                >
                  {activePlan.netRMultiple.toFixed(2)}R
                </div>
                <div className="text-[11px]" style={{ color: 'var(--tv-text-secondary)' }}>
                  Gross {activePlan.grossRMultiple.toFixed(2)}R · Min Win {activePlan.requiredWinRatePct.toFixed(0)}%
                </div>
              </div>
              <div>
                <div className="text-[11px]" style={{ color: 'var(--tv-text-secondary)' }}>Rủi ro thực tế</div>
                <div className="text-[13.5px] font-bold" style={{ color: 'var(--tv-down-text)' }}>
                  -{fmtMoney(activePlan.plannedRiskAmount)}
                </div>
                <div className="text-[11px]" style={{ color: 'var(--tv-text-secondary)' }}>
                  {activePlan.plannedRiskPctActual.toFixed(2)}% NAV
                </div>
              </div>
              <div>
                <div className="text-[11px]" style={{ color: 'var(--tv-text-secondary)' }}>Lợi nhuận ròng dự kiến</div>
                <div className="text-[13.5px] font-bold" style={{ color: 'var(--tv-up-text)' }}>
                  +{fmtMoney(activePlan.estimatedNetProfit)}
                </div>
                <div className="text-[11px]" style={{ color: 'var(--tv-text-secondary)' }}>
                  Phí/Thuế: {fmtMoney(activePlan.estimatedRoundTripFriction)}
                </div>
              </div>
            </div>

            {/* Tick-snapped prices & Notional detail */}
            <div className={`grid grid-cols-2 ${isDocked ? '' : 'sm:grid-cols-4'} gap-2 text-[11px] tabular-nums px-1`} style={{ color: 'var(--tv-text-secondary)' }}>
              <div>Entry làm tròn: <strong style={{ color: 'var(--tv-text-primary)' }}>{activePlan.snappedEntry.toLocaleString('en-US', { maximumFractionDigits: isVn30Futures || isBlindMoney ? 2 : 0 })}</strong></div>
              <div>SL làm tròn: <strong style={{ color: 'var(--tv-down-text)' }}>{activePlan.snappedStop.toLocaleString('en-US', { maximumFractionDigits: isVn30Futures || isBlindMoney ? 2 : 0 })}</strong></div>
              <div>Hòa vốn (BE): <strong style={{ color: 'var(--tv-text-primary)' }}>{activePlan.breakevenPrice.toLocaleString('en-US', { maximumFractionDigits: isVn30Futures || isBlindMoney ? 2 : 0 })}</strong></div>
              <div>{isVn30Futures ? 'Ký quỹ yêu cầu:' : 'Giá trị giải ngân:'} <strong style={{ color: 'var(--tv-text-primary)' }}>{fmtMoney(isVn30Futures ? activePlan.marginRequired : activePlan.positionNotional)}</strong></div>
            </div>

            {/* Milestone M5: Mandatory RR > 1.0 Gate + Optional Collapsed 3-Tranche Disclosure */}
            <div
              className="p-2.5 rounded space-y-1.5 text-[11px] tabular-nums"
              style={{ backgroundColor: 'var(--tv-bg-panel)', border: '1px solid var(--tv-border)' }}
            >
              <div className="flex flex-wrap items-center justify-between gap-2">
                <span className="font-semibold">
                  Cổng Tiền Kiểm QMV × Nukida:{' '}
                  <strong style={{ color: activePlan.netRMultiple > 1 ? 'var(--tv-up-text)' : 'var(--tv-down-text)' }}>
                    {activePlan.netRMultiple > 1 ? 'ĐẠT CỔNG RR > 1.0 ✓' : 'KHÔNG ĐẠT RR > 1.0 (BẮT BUỘC ĐIỀU CHỈNH ENTRY/SL)'}
                  </strong>
                </span>
                {activePlan.breakeven1rTriggerPrice != null && (
                  <span style={{ color: 'var(--tv-text-secondary)' }}>
                    Mốc +1R dời BE: <strong>{activePlan.breakeven1rTriggerPrice.toLocaleString('en-US', { maximumFractionDigits: 2 })}</strong>
                    {activePlan.runaway15rCancelPrice != null && (
                      <> · Hủy Limit ≥1.5R: <strong>{activePlan.runaway15rCancelPrice.toLocaleString('en-US', { maximumFractionDigits: 2 })}</strong></>
                    )}
                  </span>
                )}
              </div>
              {!isVn30Futures && activePlan.trancheTickets && activePlan.trancheTickets.length >= 2 && (
                <details className="pt-1" style={{ borderTop: '1px solid var(--tv-border)' }}>
                  <summary
                    className="cursor-pointer select-none font-medium text-[11px]"
                    style={{ color: 'var(--tv-text-secondary)' }}
                  >
                    Tùy chọn nâng cao: Xem &amp; rải Chia 3 Lô 1/3 thăm dò (+1.5% / +3.0%)
                  </summary>
                  <div className="space-y-1.5 pt-1.5">
                    {activePlan.trancheTickets.map((tk) => (
                      <div key={tk.trancheIndex} className="flex flex-wrap items-center justify-between gap-2">
                        <span>
                          <strong style={{ color: 'var(--tv-accent-text)' }}>{tk.labelVi}</strong>:{' '}
                          <strong>{tk.quantity.toLocaleString('en-US')}</strong> ({tk.orderType} @{' '}
                          {tk.triggerPrice.toLocaleString('en-US')})
                        </span>
                        <span className="text-[11px]" style={{ color: 'var(--tv-text-secondary)' }}>
                          {tk.roleNoteVi}
                        </span>
                      </div>
                    ))}
                    <div className="pt-1 flex justify-end">
                      <button
                        type="button"
                        disabled={
                          activePlan.plannedQuantity <= 0 ||
                          activePlan.netRMultiple <= 1 ||
                          submitting ||
                          sendBlockedByCashShortfall ||
                          sendBlockedByAveragingDownVeto
                        }
                        onClick={() => void handleSendThreeTranches()}
                        className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded text-[11px] font-semibold bg-[#047857] hover:opacity-90 text-white border-0 cursor-pointer disabled:opacity-50"
                      >
                        <Send className="w-3 h-3" />
                        <span>Rải 3 Lô 1/3 + Chuông T+3</span>
                      </button>
                    </div>
                  </div>
                </details>
              )}
            </div>

            {activePlan.warnings.length > 0 && (
              <div
                className="p-2.5 rounded space-y-1 text-[11px]"
                style={{
                  backgroundColor: 'color-mix(in srgb, var(--tv-warn-text) 12%, var(--tv-bg-panel))',
                  border: '1px solid color-mix(in srgb, var(--tv-warn-text) 45%, transparent)',
                  color: 'var(--tv-warn-text)',
                }}
              >
                {activePlan.warnings.map((w, i) => (
                  <div key={i} className="flex items-start gap-1.5">
                    <AlertTriangle className="w-3.5 h-3.5 shrink-0 mt-0.5" />
                    <span>{w}</span>
                  </div>
                ))}
              </div>
            )}
          </>
        )}
      </div>

      <div
        className="flex items-center justify-end gap-2 px-4 py-2.5 shrink-0"
        style={{ borderTop: '1px solid var(--tv-border)' }}
      >
        <button type="button" className="tv-btn px-3 py-1.5 text-[12px]" onClick={closeTradePlanner}>
          Đóng
        </button>
        {isTrimSellTicketActive ? (
          <button
            type="button"
            data-testid="trade-planner-confirm-trim-btn"
            onClick={handleConfirmTrimSellTicket}
            className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded text-[12px] font-semibold text-white border-0 cursor-pointer bg-[#C81E1E] hover:opacity-95"
          >
            <Send className="w-3.5 h-3.5 shrink-0" />
            <span>
              Ghim &amp; Nạp Phiếu Bán Hạ {appliedTrimShares?.toLocaleString('en-US')} CP
            </span>
          </button>
        ) : (
          <button
            type="button"
            disabled={
              !activePlan ||
              activePlan.plannedQuantity <= 0 ||
              activePlan.netRMultiple <= 1 ||
              submitting ||
              sendBlockedByCashShortfall ||
              sendBlockedByAveragingDownVeto
            }
            onClick={() => void handleSendToPaperBroker()}
            title={
              sendBlockedByAveragingDownVeto
                ? 'HARD_VETO [M03]: Vị thế đang nắm đang lỗ / gãy SL — hệ thống khóa mua nhồi bình quân giá xuống!'
                : sendBlockedByCashShortfall
                  ? 'Thiếu tiền mặt khả dụng — bật "Mô phỏng Paper / Cơ cấu đảo mã" nếu muốn mô phỏng lệnh trên Sổ Paper'
                  : undefined
            }
            className={`inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded text-[12px] font-semibold text-white border-0 cursor-pointer disabled:cursor-not-allowed ${
              sendBlockedByAveragingDownVeto
                ? 'bg-[#B91C1C] disabled:opacity-85'
                : sendBlockedByCashShortfall
                  ? 'bg-[#B45309] disabled:opacity-85'
                  : 'bg-[#2962FF] hover:bg-[#1E53E5] disabled:opacity-50'
            }`}
          >
            {sendBlockedByAveragingDownVeto || sendBlockedByCashShortfall ? (
              <AlertTriangle className="w-3.5 h-3.5 shrink-0" />
            ) : (
              <Send className="w-3.5 h-3.5 shrink-0" />
            )}
            <span>
              {submitting
                ? 'Đang gửi...'
                : awaitingMarginOrPlan
                  ? 'Đang tính khối lượng & ký quỹ...'
                  : sendBlockedByAveragingDownVeto
                    ? 'Khóa Mua Nhồi [M03] (Mã Đang Lỗ / Gãy SL)'
                    : sendBlockedByCashShortfall
                      ? 'Thiếu Tiền Mặt Khả Dụng'
                      : isVn30Futures
                        ? 'Gửi Lệnh Hợp Đồng T+0 + SL/TP'
                        : 'Gửi Lệnh LO Chuẩn 1 Slot + SL/TP'}
            </span>
          </button>
        )}
      </div>
    </>
  )

  if (isDocked) {
    return (
      <div
        data-testid="trade-planner-docked-shell"
        data-planner-layout="docked"
        data-modal-open={open ? 'true' : undefined}
        className={
          open
            ? 'fixed inset-x-0 top-[38px] bottom-0 z-40 flex justify-end pointer-events-none'
            : 'hidden pointer-events-none'
        }
      >
        <aside
          role="dialog"
          aria-modal="false"
          aria-labelledby="trade-planner-title"
          data-testid="trade-planner-docked-ticket"
          className="pointer-events-auto w-[380px] max-w-[95vw] h-full flex flex-col overflow-hidden shadow-2xl border-l"
          style={{
            backgroundColor: 'var(--tv-bg-panel)',
            borderColor: 'var(--tv-border)',
            color: 'var(--tv-text-primary)',
          }}
        >
          {plannerInnerContent}
        </aside>
      </div>
    )
  }

  return (
    <dialog
      ref={dialogRef}
      data-testid="trade-planner-modal-dialog"
      data-planner-layout="modal"
      data-modal-open={open ? 'true' : undefined}
      className="tv-dialog"
      style={{ maxWidth: 'min(94vw, 640px)', maxHeight: 'min(90vh, 710px)' }}
      aria-labelledby="trade-planner-title"
      onCancel={(e) => {
        e.preventDefault()
        closeTradePlanner()
      }}
      onKeyDown={(e) => {
        if (e.key === 'Escape' && !e.defaultPrevented) {
          e.preventDefault()
          e.stopPropagation()
          closeTradePlanner()
        }
      }}
      onPointerDown={(e) => {
        const dlg = dialogRef.current
        if (!dlg || e.target !== dlg || (e.clientX === 0 && e.clientY === 0)) {
          backdropPointerDownOutsideRef.current = false
          return
        }
        const rect = dlg.getBoundingClientRect()
        backdropPointerDownOutsideRef.current =
          e.clientX < rect.left ||
          e.clientX > rect.right ||
          e.clientY < rect.top ||
          e.clientY > rect.bottom
      }}
      onPointerUp={(e) => {
        const dlg = dialogRef.current
        if (
          backdropPointerDownOutsideRef.current &&
          dlg &&
          e.target === dlg &&
          !(e.clientX === 0 && e.clientY === 0)
        ) {
          const rect = dlg.getBoundingClientRect()
          if (
            e.clientX < rect.left ||
            e.clientX > rect.right ||
            e.clientY < rect.top ||
            e.clientY > rect.bottom
          ) {
            closeTradePlanner()
          }
        }
        backdropPointerDownOutsideRef.current = false
      }}
      {...({ closedby: 'any' } as Record<string, string>)}
    >
      {plannerInnerContent}
    </dialog>
  )
}
