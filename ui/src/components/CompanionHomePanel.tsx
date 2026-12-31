import React, { useEffect, useMemo, useRef, useState } from 'react'
import {
  Bell,
  Bot,
  Briefcase,
  ClipboardList,
  Compass,
  LogIn,
  Maximize2,
  Pin,
  Plus,
  Radar,
  RefreshCw,
  Send,
  ShieldCheck,
  Star,
  Swords,
  Target,
  Trash2,
  X,
} from 'lucide-react'
import * as api from '../api/tauri'
import { KLineViewport } from '../chart/KLineViewport'
import {
  clampCompanionLeftWidth,
  defaultCompanionLeftWidth,
  normalizeCompanionFocusCard,
  resolveSymbolPlanNote,
  useWorkspaceStore,
} from '../store/workspaceStore'
import type {
  CompanionFocusCard,
  MatchedSymbolPastLossDto,
  PreTradeDejaVuGuardVerdictDto,
  ScreenerRowDto,
  SymbolPlanNoteStance,
  SymbolPlanNoteV1,
  WeeklyScenarioPlanV1,
} from '../types/market'
import { formatShortcut } from '../utils/platform'
import {
  type EffectiveHoldingLiveMetrics,
  formatMatchedPastLossOpenSummaryVi,
  formatMistakeChipVi,
  formatMistakeCodeShort,
  formatPlanPriceLabel,
  formatWeeklyFocusRoleTagVi,
  formatYmdShortDdMm,
  inferPlanNoteStanceFromRoleTag,
  isSyntheticFormulaTicker,
  resolveCanonicalPlanNoteTicker,
  resolveEffectiveHoldingLiveMetrics,
  resolveHoldingActionTierMeta,
  timestampMsToIctYmd,
} from '../utils/vnMarket'
import { resolveEffectiveCausalAsOf } from '../utils/indicatorSeriesCache'
import { ReplayControlBar } from './ReplayControlBar'
import { FormattedAgentMarkdown } from './SumiAgentDrawer'

function fmtMillionVnd(vnd: number | null | undefined): string {
  if (vnd === null || vnd === undefined || !Number.isFinite(vnd)) return '—'
  const m = vnd / 1_000_000
  if (Math.abs(m) >= 1_000) {
    return `${(m / 1_000).toFixed(2)} tỷ`
  }
  return `${m.toFixed(1)} tr`
}

function fmtSignedMillionVnd(vnd: number | null | undefined): string {
  if (vnd === null || vnd === undefined || !Number.isFinite(vnd)) return '—'
  const sign = vnd > 0 ? '+' : ''
  return `${sign}${fmtMillionVnd(vnd)}`
}

function fmtPriceVnd(vnd: number | null | undefined): string {
  if (vnd === null || vnd === undefined || !Number.isFinite(vnd) || vnd <= 0) return '—'
  return `${Math.round(vnd).toLocaleString('en-US')}đ`
}

export interface PlanNoteStanceUiMeta {
  labelVi: string
  shortVi: string
  color: string
  bgColor: string
  borderColor: string
}

export function formatPlanNoteStanceMetaVi(stance: SymbolPlanNoteStance): PlanNoteStanceUiMeta {
  switch (stance) {
    case 'BUY_WATCH':
      return {
        labelVi: '🎯 Canh mua',
        shortVi: 'Canh mua',
        color: 'var(--tv-up-text)',
        bgColor: 'rgba(8, 153, 129, 0.16)',
        borderColor: 'rgba(8, 153, 129, 0.45)',
      }
    case 'TRIM_WATCH':
      return {
        labelVi: '✂️ Canh hạ / Chốt',
        shortVi: 'Canh hạ',
        color: 'var(--tv-warn-text)',
        bgColor: 'rgba(245, 158, 11, 0.16)',
        borderColor: 'rgba(245, 158, 11, 0.45)',
      }
    case 'HOLD':
      return {
        labelVi: '🛡️ Nắm giữ',
        shortVi: 'Nắm giữ',
        color: 'var(--tv-accent-text)',
        bgColor: 'rgba(41, 98, 255, 0.15)',
        borderColor: 'rgba(41, 98, 255, 0.45)',
      }
    case 'OBSERVE':
    default:
      return {
        labelVi: '👀 Quan sát',
        shortVi: 'Quan sát',
        color: 'var(--tv-text-secondary)',
        bgColor: 'var(--tv-bg-elevated)',
        borderColor: 'var(--tv-border)',
      }
  }
}

export interface MarketGearboxSummaryVi {
  trafficBadge: string
  slotLabel: string
  shortSlot: string
  commandVi: string
  color: string
}

export function resolveMarketGearboxSummary(
  nineBallCeilingCode: string | null | undefined,
  guardChangeAlert: boolean | null | undefined,
): MarketGearboxSummaryVi {
  if (guardChangeAlert) {
    return {
      trafficBadge: '🔴 Cảnh Báo Đổi Pha',
      slotLabel: '0 / 6 Slot (0% NAV)',
      shortSlot: '0/6 Slot',
      commandVi: '⛔ Cấm mở mua mới — ưu tiên bảo vệ tiền mặt & hạ các mã gãy hỗ trợ.',
      color: 'var(--tv-down-text)',
    }
  }
  const code = (nineBallCeilingCode ?? '').trim()
  if (!code) {
    return {
      trafficBadge: '⏳ Đang nạp Hộp số Vĩ mô',
      slotLabel: 'Chờ xác nhận (0 Slot tạm khóa)',
      shortSlot: 'Đang nạp...',
      commandVi:
        '⏳ Đang đối chiếu trần vốn 9 Quả Bóng & VNINDEX — chưa mở mua mới khi chưa xác nhận.',
      color: 'var(--tv-text-secondary)',
    }
  }
  if (code === '0/3') {
    return {
      trafficBadge: '🔴 Pha 5 · Phòng Thủ',
      slotLabel: '0 / 6 Slot (0% NAV)',
      shortSlot: '0/6 Slot',
      commandVi: '⛔ Đứng ngoài giữ tiền mặt, chỉ xử lý kỷ luật danh mục đang nắm giữ.',
      color: 'var(--tv-down-text)',
    }
  }
  if (code === '1/3') {
    return {
      trafficBadge: '🟠 Pha 4 · Trụ Hẹp',
      slotLabel: '2 / 6 Slot (25% NAV)',
      shortSlot: '2/6 Slot',
      commandVi: '⚠️ Chỉ giữ tối đa 2 Slot mã khỏe RS20 > 0, tuyệt đối không mua đuổi Breakout.',
      color: 'var(--tv-warn-text)',
    }
  }
  if (code === '3/3') {
    return {
      trafficBadge: '🟢 Pha 2–3 · Thuận Gió',
      slotLabel: '6 / 6 Slot (75% NAV)',
      shortSlot: '6/6 Slot',
      commandVi: '✅ Cho phép đi vốn đủ hộp số tại điểm Chạm 2 tiết cung có R:R >= 1.5.',
      color: 'var(--tv-up-text)',
    }
  }
  return {
    trafficBadge: '🟢 Pha 2 · Chọn Lọc',
    slotLabel: '4 / 6 Slot (50% NAV)',
    shortSlot: '4/6 Slot',
    commandVi: '✅ Canh mua 1 Slot chuẩn (12.5% NAV) tại Chạm 2 Flip-Zone, trần 20% NAV/mã.',
    color: 'var(--tv-up-text)',
  }
}

export function isWeeklyPlanCurrentForReferenceDate(
  plan: WeeklyScenarioPlanV1 | null | undefined,
  referenceYmd: string | null | undefined,
): boolean {
  if (!plan || !plan.week_id) return false
  if (!referenceYmd || referenceYmd === 'blind_locked' || !plan.as_of) return true
  const planMs = Date.parse(`${plan.as_of.slice(0, 10)}T00:00:00Z`)
  const refMs = Date.parse(`${referenceYmd.slice(0, 10)}T00:00:00Z`)
  if (!Number.isFinite(planMs) || !Number.isFinite(refMs)) return true
  return refMs - planMs <= 9 * 86_400_000
}

type OpportunitiesSubTab = 'attention' | 'watchlist' | 'qmv'

interface AttentionSignalBadge {
  labelVi: string
  color: string
  priority: number
}

interface AttentionSignalItem {
  key: string
  ticker: string
  symbol: string
  badges: AttentionSignalBadge[]
  detailVi: string
  stopLossVnd?: number
}

function localizePretradeSeverityVi(severity: string): string {
  switch (severity) {
    case 'HARD_VETO':
      return 'Chặn mua'
    case 'HIGH_RISK_DEJA_VU':
      return 'Rủi ro cao'
    case 'WARN':
    case 'CAUTION':
      return 'Lưu ý'
    case 'CLEAN':
    case 'PASS':
      return 'An toàn'
    default:
      return severity
  }
}

function parseOptionalVndInput(raw: string): number | null {
  const cleaned = raw.replace(/[,_\sđĐ]/g, '').trim()
  if (!cleaned) return null
  const n = Number(cleaned)
  if (!Number.isFinite(n) || n <= 0) return null
  return Math.round(n * 100) / 100
}

export { type EffectiveHoldingLiveMetrics, resolveEffectiveHoldingLiveMetrics }

export const CompanionHomePanel: React.FC = () => {
  const panes = useWorkspaceStore((s) => s.panes)
  const replay = useWorkspaceStore((s) => s.replay)
  const replayPlaying = useWorkspaceStore((s) => s.replayPlaying)
  const replaySelectingCut = useWorkspaceStore((s) => s.replaySelectingCut)
  const rawCompanionCard = useWorkspaceStore((s) => s.companionCard)
  const companionCard: CompanionFocusCard = normalizeCompanionFocusCard(rawCompanionCard)
  const companionLeftWidth = useWorkspaceStore((s) => s.companionLeftWidth)
  const companionPreset = useWorkspaceStore((s) => s.companionPreset)
  const realPortfolioOverview = useWorkspaceStore((s) => s.realPortfolioOverview)
  const personalForensics = useWorkspaceStore((s) => s.personalForensics)
  const companionRoutineStatus = useWorkspaceStore((s) => s.companionRoutineStatus)
  const companionWeeklyPlan = useWorkspaceStore((s) => s.companionWeeklyPlan)
  const dataStatus = useWorkspaceStore((s) => s.dataStatus)
  const companionHydrating = useWorkspaceStore((s) => s.companionHydrating)
  const syncStatus = useWorkspaceStore((s) => s.syncStatus)
  const syncingRealPortfolio = useWorkspaceStore((s) => s.syncingRealPortfolio)
  const syncingEod = useWorkspaceStore((s) => s.syncingEod)
  const yumekoAsOf = useWorkspaceStore((s) => s.yumekoAsOf)
  const theme = useWorkspaceStore((s) => s.theme)
  const watchlists = useWorkspaceStore((s) => s.watchlists)
  const activeWatchlistId = useWorkspaceStore((s) => s.activeWatchlistId)
  const quotesMap = useWorkspaceStore((s) => s.quotesMap)
  const alerts = useWorkspaceStore((s) => s.alerts)
  const symbolPlanNotes = useWorkspaceStore((s) => s.symbolPlanNotes)
  const sumiAgentOpen = useWorkspaceStore((s) => s.sumiAgentOpen)
  const eodSyncCompletedNonce = useWorkspaceStore((s) => s.eodSyncCompletedNonce)

  const setCompanionCard = useWorkspaceStore((s) => s.setCompanionCard)
  const setCompanionLeftWidth = useWorkspaceStore((s) => s.setCompanionLeftWidth)
  const resetCompanionLeftWidth = useWorkspaceStore((s) => s.resetCompanionLeftWidth)
  const toggleZenChartMode = useWorkspaceStore((s) => s.toggleZenChartMode)
  const setActiveTicker = useWorkspaceStore((s) => s.setActiveTicker)
  const setActiveWatchlistId = useWorkspaceStore((s) => s.setActiveWatchlistId)
  const addSymbolToWatchlist = useWorkspaceStore((s) => s.addSymbolToWatchlist)
  const removeSymbolFromWatchlist = useWorkspaceStore((s) => s.removeSymbolFromWatchlist)
  const refreshWatchlistQuotes = useWorkspaceStore((s) => s.refreshWatchlistQuotes)
  const openTradePlanner = useWorkspaceStore((s) => s.openTradePlanner)
  const openLabTool = useWorkspaceStore((s) => s.openLabTool)
  const setUiMode = useWorkspaceStore((s) => s.setUiMode)
  const setBottomDockOpen = useWorkspaceStore((s) => s.setBottomDockOpen)
  const setBottomDockTab = useWorkspaceStore((s) => s.setBottomDockTab)
  const refreshCompanionData = useWorkspaceStore((s) => s.refreshCompanionData)
  const dismissDueCompanionReminder = useWorkspaceStore((s) => s.dismissDueCompanionReminder)
  const syncRealPortfolioNow = useWorkspaceStore((s) => s.syncRealPortfolioNow)
  const syncUniverseEod = useWorkspaceStore((s) => s.syncUniverseEod)
  const inspectRealCampaignOnChart = useWorkspaceStore((s) => s.inspectRealCampaignOnChart)
  const startRealCampaignDojoReplay = useWorkspaceStore((s) => s.startRealCampaignDojoReplay)
  const upsertSymbolPlanNote = useWorkspaceStore((s) => s.upsertSymbolPlanNote)
  const deleteSymbolPlanNote = useWorkspaceStore((s) => s.deleteSymbolPlanNote)
  const submitQuickAskToSumiAgent = useWorkspaceStore((s) => s.submitQuickAskToSumiAgent)
  const toggleSumiAgentDrawer = useWorkspaceStore((s) => s.toggleSumiAgentDrawer)
  const toggleSumiAgentFullscreen = useWorkspaceStore((s) => s.toggleSumiAgentFullscreen)
  const pushToast = useWorkspaceStore((s) => s.pushToast)

  const [reminderInput, setReminderInput] = useState<string>('')
  const [quickAskInput, setQuickAskInput] = useState<string>('')
  const [oauthBusy, setOauthBusy] = useState<boolean>(false)
  const [pullingWeeklyPlan, setPullingWeeklyPlan] = useState<boolean>(false)
  const [oppSubTab, setOppSubTab] = useState<OpportunitiesSubTab>('attention')
  const [watchlistAddInput, setWatchlistAddInput] = useState<string>('')
  const [qmvCandidates, setQmvCandidates] = useState<ScreenerRowDto[]>([])
  const [qmvLoading, setQmvLoading] = useState<boolean>(false)
  const [pretradeGuard, setPretradeGuard] = useState<PreTradeDejaVuGuardVerdictDto | null>(null)
  const [dejaVuExpanded, setDejaVuExpanded] = useState<boolean>(false)
  const [draggingSplit, setDraggingSplit] = useState<'v' | null>(null)
  const splitDragRef = useRef<{ startX: number; startSize: number }>({
    startX: 0,
    startSize: 0,
  })
  const [viewport, setViewport] = useState<{ w: number; h: number }>(() => ({
    w: typeof window !== 'undefined' && window.innerWidth > 0 ? window.innerWidth : 1440,
    h: typeof window !== 'undefined' && window.innerHeight > 0 ? window.innerHeight : 780,
  }))

  useEffect(() => {
    if (typeof window === 'undefined') return
    const onResize = () => {
      setViewport({ w: window.innerWidth, h: window.innerHeight })
    }
    window.addEventListener('resize', onResize)
    return () => window.removeEventListener('resize', onResize)
  }, [])

  const maxLeftW = Math.max(320, Math.min(780, Math.round(viewport.w * 0.66)))
  const resolvedLeftW = clampCompanionLeftWidth(
    companionLeftWidth ?? defaultCompanionLeftWidth(viewport.w),
    viewport.w,
  )
  const isZenChart = companionPreset === 'zen_chart'

  const mainPane = panes[0]
  const isBlindMasked = Boolean(
    replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed,
  )

  const shield = realPortfolioOverview?.shield ?? null
  const fp = personalForensics?.fingerprint ?? null
  const routine = companionRoutineStatus

  const streakDays = routine?.prefs.currentStreakDays ?? 0
  const chk = routine?.checklist ?? null
  const holdingsCount = shield?.holdings.length ?? 0
  const topMistakeShort = fp?.topMistakes[0]?.shortCode ?? 'M02'
  const gearbox = resolveMarketGearboxSummary(
    routine?.nineBallCeilingCode,
    routine?.guardChangeAlert,
  )
  const refTradingDate =
    yumekoAsOf ??
    (routine?.tradingDate && routine.tradingDate !== 'blind_locked'
      ? routine.tradingDate
      : (dataStatus?.vnindexLatestDate ?? null))
  const isWeeklyPlanCurrent = isWeeklyPlanCurrentForReferenceDate(
    companionWeeklyPlan,
    refTradingDate,
  )
  const effectiveReplayAsOf = resolveEffectiveCausalAsOf(yumekoAsOf, replay)
  const activeWeeklyPlan =
    !isBlindMasked &&
    isWeeklyPlanCurrent &&
    companionWeeklyPlan &&
    (!effectiveReplayAsOf || companionWeeklyPlan.as_of <= effectiveReplayAsOf)
      ? companionWeeklyPlan
      : null

  const mainPaneTicker = mainPane?.ticker ?? 'HOSE:FPT'
  const mainPaneShortSym = isBlindMasked
    ? (replay?.blindDrill?.aliasCode ?? 'MÃ ẨN')
    : mainPaneTicker.includes(':')
      ? mainPaneTicker.split(':')[1]
      : mainPaneTicker
  const isIndexOrSyntheticActive =
    isBlindMasked ||
    isSyntheticFormulaTicker(mainPaneTicker) ||
    mainPaneShortSym.toUpperCase() === 'VNINDEX' ||
    mainPaneShortSym.toUpperCase() === 'VN30'

  const activeSavedPlanNote: SymbolPlanNoteV1 | null = !isIndexOrSyntheticActive
    ? resolveSymbolPlanNote(symbolPlanNotes, mainPaneTicker)
    : null

  // Per-symbol tactical plan note draft state (auto-synced when active ticker or saved note changes)
  const [noteStance, setNoteStance] = useState<SymbolPlanNoteStance>('BUY_WATCH')
  const [noteTriggerPx, setNoteTriggerPx] = useState<string>('')
  const [noteSlPx, setNoteSlPx] = useState<string>('')
  const [noteTpPx, setNoteTpPx] = useState<string>('')
  const [noteTextVi, setNoteTextVi] = useState<string>('')

  useEffect(() => {
    if (isBlindMasked) return
    if (activeSavedPlanNote) {
      setNoteStance(activeSavedPlanNote.stance)
      setNoteTriggerPx(
        activeSavedPlanNote.triggerPriceVnd ? String(activeSavedPlanNote.triggerPriceVnd) : '',
      )
      setNoteSlPx(activeSavedPlanNote.stopLossVnd ? String(activeSavedPlanNote.stopLossVnd) : '')
      setNoteTpPx(
        activeSavedPlanNote.targetPriceVnd ? String(activeSavedPlanNote.targetPriceVnd) : '',
      )
      setNoteTextVi(activeSavedPlanNote.noteVi)
      return
    }
    // Pre-populate cleanly from WeeklyScenarioPlanV1 or Open Holding Shield (without writing to DB until Save)
    const symUp = mainPaneShortSym.trim().toUpperCase()
    const weeklyBranch =
      activeWeeklyPlan?.scenarios.find(
        (b) => b.scenario_code === activeWeeklyPlan.active_scenario_code,
      ) ?? activeWeeklyPlan?.scenarios[0]
    const focusSym = weeklyBranch?.focus_symbols.find(
      (fs) => fs.symbol.replace(/^.*:/, '').trim().toUpperCase() === symUp,
    )
    const heldItem = shield?.holdings.find((h) => h.symbol.toUpperCase() === symUp)
    if (focusSym) {
      const localizedRoleVi = formatWeeklyFocusRoleTagVi(focusSym.role_tag)
      setNoteStance(inferPlanNoteStanceFromRoleTag(focusSym.role_tag))
      setNoteTriggerPx(
        focusSym.second_touch_buy_high_vnd
          ? String(Math.round(focusSym.second_touch_buy_high_vnd))
          : focusSym.second_touch_buy_low_vnd
            ? String(Math.round(focusSym.second_touch_buy_low_vnd))
            : '',
      )
      setNoteSlPx(focusSym.stop_loss_vnd ? String(Math.round(focusSym.stop_loss_vnd)) : '')
      setNoteTpPx('')
      setNoteTextVi(
        `${localizedRoleVi} · ${focusSym.tranche_fraction_label}${
          focusSym.second_touch_buy_low_vnd
            ? ` (${fmtPriceVnd(focusSym.second_touch_buy_low_vnd)}–${fmtPriceVnd(focusSym.second_touch_buy_high_vnd ?? focusSym.second_touch_buy_low_vnd)})`
            : ''
        }`,
      )
    } else if (heldItem) {
      setNoteStance(
        heldItem.actionTier === 'ACTION_BREACH_SL' ||
          heldItem.actionTier === 'ACTION_OVERWEIGHT_TRIM'
          ? 'TRIM_WATCH'
          : 'HOLD',
      )
      setNoteTriggerPx('')
      setNoteSlPx(
        heldItem.stopLossKeylevelVnd ? String(Math.round(heldItem.stopLossKeylevelVnd)) : '',
      )
      setNoteTpPx('')
      setNoteTextVi('')
    } else {
      setNoteStance('BUY_WATCH')
      setNoteTriggerPx('')
      setNoteSlPx('')
      setNoteTpPx('')
      setNoteTextVi('')
    }
  }, [
    mainPaneTicker,
    mainPaneShortSym,
    isBlindMasked,
    activeSavedPlanNote,
    activeWeeklyPlan,
    shield?.holdings,
  ])

  useEffect(() => {
    setDejaVuExpanded(false)
  }, [mainPane?.ticker])

  useEffect(() => {
    const tk = mainPane?.ticker?.trim()
    if (
      !tk ||
      isBlindMasked ||
      isSyntheticFormulaTicker(tk) ||
      tk.startsWith('MÃ ẨN') ||
      tk.toUpperCase().includes('VNINDEX') ||
      tk.toUpperCase().includes('VN30F')
    ) {
      setPretradeGuard(null)
      return
    }
    if (replay?.active && replayPlaying) return
    const effAsOf = api.resolveReplayClampedCompanionAsOf(yumekoAsOf, replay)
    const macroOverrides = api.resolvePretradeRoutineMacroOverrides(
      companionRoutineStatus,
      effAsOf,
    )
    let cancelled = false
    // Yield main thread & IPC lane so `KLineViewport` `get_bars` renders new candles first,
    // and rapid watchlist browsing cancels stale pre-trade guard checks (`[P0-09]` / `Wave B F2`).
    const timer = setTimeout(() => {
      if (cancelled) return
      void api
        .companionEvaluatePretradeGuard({
          symbol: tk,
          side: 'BUY',
          nineBallCeiling: macroOverrides.nineBallCeiling,
          guardChangeAlert: macroOverrides.guardChangeAlert,
          asOf: effAsOf,
        })
        .then((res) => {
          if (!cancelled) setPretradeGuard(res)
        })
        .catch(() => {
          if (!cancelled) setPretradeGuard(null)
        })
    }, 24)
    return () => {
      cancelled = true
      clearTimeout(timer)
    }
  }, [
    mainPane?.ticker,
    isBlindMasked,
    yumekoAsOf,
    replay?.active,
    replayPlaying,
    replay?.cutoffTimestampMs,
    companionRoutineStatus,
  ])

  // Warm `< 5ms` QMV High-Conviction Inflow Opportunities when visiting `🔭 Theo Dõi & Cơ Hội`
  useEffect(() => {
    if (isBlindMasked || companionCard !== 'opportunities') return
    if (replay?.active && replayPlaying) return
    let cancelled = false
    setQmvLoading(true)
    void api
      .runStockScreener({
        exchangeFilter: 'PIT_DT1_DT2',
        minAvgVol20: 50_000,
        hideBoCung: true,
        onlySafeAntiDelisting: true,
        onlyTier1FlowPass: true,
        respectReplayCursor: true,
        autoRefreshStale: false,
        maxSymbols: 500,
      })
      .then((res) => {
        if (cancelled) return
        const top = [...(res.rows ?? [])]
          .sort((a, b) => (b.nativeBbPriorityScore ?? 0) - (a.nativeBbPriorityScore ?? 0))
          .slice(0, 25)
        setQmvCandidates(top)
      })
      .catch(() => {
        if (!cancelled) setQmvCandidates([])
      })
      .finally(() => {
        if (!cancelled) setQmvLoading(false)
      })
    return () => {
      cancelled = true
    }
  }, [
    companionCard,
    isBlindMasked,
    eodSyncCompletedNonce,
    replay?.active,
    replayPlaying,
    replay?.cutoffTimestampMs,
  ])

  const handleInspectCompanionPastLoss = async (loss: MatchedSymbolPastLossDto) => {
    const found = personalForensics?.campaigns.find((c) => c.campaignId === loss.campaignId)
    if (found) {
      inspectRealCampaignOnChart(found)
      return
    }
    try {
      const effAsOf = api.resolveReplayClampedCompanionAsOf(yumekoAsOf, replay)
      const rep = await api.companionGetForensicsReport({ asOf: effAsOf })
      const fetched = rep.campaigns.find((c) => c.campaignId === loss.campaignId)
      if (fetched) {
        inspectRealCampaignOnChart(fetched)
      }
    } catch {
      // non-fatal
    }
  }

  const shouldAutoExpandRoutineFooter = Boolean(
    !isBlindMasked &&
      (((chk?.todayNewFillsCount ?? 0) > 0 && !chk?.eod5sChoice) ||
        (routine?.dueReminders?.length ?? 0) > 0),
  )
  const [routineFooterOpen, setRoutineFooterOpen] = useState<boolean>(
    shouldAutoExpandRoutineFooter,
  )
  useEffect(() => {
    if (shouldAutoExpandRoutineFooter) {
      setRoutineFooterOpen(true)
    }
  }, [shouldAutoExpandRoutineFooter])

  const [resolvedFocusTickers, setResolvedFocusTickers] = useState<Record<string, string>>({})
  useEffect(() => {
    if (!activeWeeklyPlan) return
    const branch =
      activeWeeklyPlan.scenarios.find(
        (b) => b.scenario_code === activeWeeklyPlan.active_scenario_code,
      ) ?? activeWeeklyPlan.scenarios[0]
    if (!branch || branch.focus_symbols.length === 0) return
    const bareSyms = branch.focus_symbols
      .slice(0, 5)
      .map((fs) => fs.symbol.trim().toUpperCase())
      .filter((sym) => sym.length > 0 && !sym.includes(':'))
    if (bareSyms.length === 0) return
    let cancelled = false
    void Promise.all(
      bareSyms.map((sym) =>
        api
          .searchSymbols(sym, 'vn', 8)
          .then((hits) => hits.find((h) => h.symbol.toUpperCase() === sym)?.ticker ?? null)
          .catch(() => null),
      ),
    ).then((tickers) => {
      if (cancelled) return
      const next: Record<string, string> = {}
      bareSyms.forEach((sym, idx) => {
        if (tickers[idx]) {
          next[sym] = tickers[idx]!.toUpperCase()
        }
      })
      if (Object.keys(next).length > 0) {
        setResolvedFocusTickers((prev) => ({ ...prev, ...next }))
      }
    })
    return () => {
      cancelled = true
    }
  }, [activeWeeklyPlan])

  const holdingTierCounts = useMemo(() => {
    const counts = { 1: 0, 2: 0, 3: 0, 4: 0 }
    for (const h of shield?.holdings ?? []) {
      const meta = resolveHoldingActionTierMeta(h, theme)
      counts[meta.tierNumber] += 1
    }
    return counts
  }, [shield?.holdings, theme])

  // Map per-symbol past mistake codes (`M01..M10`) for contextual inline badges on `💼 Danh Mục`
  const mistakeCodesBySymbol = useMemo(() => {
    const map = new Map<string, string[]>()
    for (const c of personalForensics?.campaigns ?? []) {
      if (c.seededFromOpening || c.mistakeCodes.length === 0) continue
      const sym = c.symbol.trim().toUpperCase()
      const existing = map.get(sym) ?? []
      for (const mc of c.mistakeCodes) {
        if (!existing.some((e) => formatMistakeCodeShort(e) === formatMistakeCodeShort(mc))) {
          existing.push(mc)
        }
      }
      map.set(sym, existing)
    }
    return map
  }, [personalForensics?.campaigns])

  // Aggregate portfolio intraday `Δ Hôm nay` + total unrealized PnL (newer-session & same-day live WS ticks)
  const portfolioAggregates = useMemo(() => {
    const holdings = shield?.holdings ?? []
    const replayActive = Boolean(replay?.active)
    let totalUnrealizedVnd = 0
    let totalCostVnd = 0
    let liveMergedDayPnlVnd = 0
    let navLiveDeltaVnd = 0
    let anyLiveQuoteOverride = false
    let hasAnyDayMetric = false
    for (const h of holdings) {
      const eff = resolveEffectiveHoldingLiveMetrics(
        h,
        quotesMap[h.canonicalTicker],
        replayActive,
        yumekoAsOf,
      )
      if (eff.useLiveQuote) {
        anyLiveQuoteOverride = true
        navLiveDeltaVnd += eff.navDeltaFromBaseVnd
      }
      totalUnrealizedVnd += eff.effUnrealizedPnlVnd
      totalCostVnd += Math.max(0, h.avgCostVnd * h.quantity)
      if (typeof eff.dayPnlVnd === 'number' && Number.isFinite(eff.dayPnlVnd)) {
        liveMergedDayPnlVnd += eff.dayPnlVnd
        hasAnyDayMetric = true
      }
    }
    const totalUnrealizedPct = totalCostVnd > 0 ? (totalUnrealizedVnd / totalCostVnd) * 100 : 0
    const hasRustDayTotal =
      !anyLiveQuoteOverride &&
      typeof shield?.dayPnlTotalVnd === 'number' &&
      Number.isFinite(shield.dayPnlTotalVnd) &&
      (shield.dayPnlTotalVnd !== 0 || holdings.some((h) => h.dayPnlVnd != null))
    const dayPnlVnd = hasRustDayTotal ? shield!.dayPnlTotalVnd! : liveMergedDayPnlVnd
    const baseNavVnd = shield?.navVnd ?? 0
    const effNavVnd = baseNavVnd > 0 ? Math.max(0, baseNavVnd + navLiveDeltaVnd) : 0
    const prevNav = effNavVnd - dayPnlVnd > 1 ? effNavVnd - dayPnlVnd : Math.max(1, effNavVnd)
    const dayPnlPct =
      hasRustDayTotal && typeof shield?.dayPnlPctNav === 'number'
        ? shield.dayPnlPctNav
        : effNavVnd > 0 && hasAnyDayMetric
          ? (dayPnlVnd / prevNav) * 100
          : 0
    return {
      effNavVnd,
      totalUnrealizedVnd,
      totalUnrealizedPct,
      dayPnlVnd,
      dayPnlPct,
      hasDayDelta: hasRustDayTotal || hasAnyDayMetric,
    }
  }, [shield, quotesMap, replay?.active, yumekoAsOf])

  // Real-time `🔔 Cần Chú Ý` signals (consolidated 1 card per symbol so e.g. VCB alert + VCB SL breach never duplicate!)
  const attentionItems = useMemo<AttentionSignalItem[]>(() => {
    if (isBlindMasked) return []
    const bySymbol = new Map<
      string,
      {
        ticker: string
        symbol: string
        badges: AttentionSignalBadge[]
        details: string[]
        stopLossVnd?: number
        minPriority: number
      }
    >()
    const seenSignalKeys = new Set<string>()
    const replayActive = Boolean(replay?.active)

    const pushSymbolSignal = (params: {
      signalKey: string
      ticker: string
      symbol: string
      badgeVi: string
      color: string
      priority: number
      detailVi: string
      stopLossVnd?: number
    }) => {
      if (seenSignalKeys.has(params.signalKey)) return
      seenSignalKeys.add(params.signalKey)
      const symKey = params.symbol.trim().toUpperCase()
      const existing = bySymbol.get(symKey)
      if (!existing) {
        bySymbol.set(symKey, {
          ticker: params.ticker,
          symbol: symKey,
          badges: [{ labelVi: params.badgeVi, color: params.color, priority: params.priority }],
          details: [params.detailVi],
          stopLossVnd: params.stopLossVnd,
          minPriority: params.priority,
        })
        return
      }
      if (params.ticker.includes(':') && !existing.ticker.includes(':')) {
        existing.ticker = params.ticker
      }
      if (!existing.badges.some((b) => b.labelVi === params.badgeVi)) {
        existing.badges.push({
          labelVi: params.badgeVi,
          color: params.color,
          priority: params.priority,
        })
        existing.badges.sort((a, b) => a.priority - b.priority)
      }
      if (!existing.details.includes(params.detailVi)) {
        existing.details.push(params.detailVi)
      }
      if (params.stopLossVnd && (!existing.stopLossVnd || params.priority <= 2)) {
        existing.stopLossVnd = params.stopLossVnd
      }
      if (params.priority < existing.minPriority) {
        existing.minPriority = params.priority
      }
    }

    // 1. Holdings breaching or `< 2.0%` from Stop-Loss Keylevel (highest urgency priority 1..2)
    for (const h of shield?.holdings ?? []) {
      const eff = resolveEffectiveHoldingLiveMetrics(
        h,
        quotesMap[h.canonicalTicker],
        replayActive,
        yumekoAsOf,
      )
      const hasSellable = (h.sellableQty ?? h.quantity) > 0
      const mechSl6Vnd = h.avgCostVnd > 0 ? Math.round(h.avgCostVnd * 0.94) : 0
      const breachedMechSl6 =
        hasSellable &&
        mechSl6Vnd > 0 &&
        eff.effMarketPriceVnd > 0 &&
        eff.effMarketPriceVnd <= mechSl6Vnd
      const hasLiveSlDist = eff.useLiveQuote && typeof eff.effDistToSlPct === 'number'
      const breachedKeylevel = hasLiveSlDist
        ? eff.effDistToSlPct! < 0
        : h.actionTier === 'ACTION_BREACH_SL' ||
          (typeof eff.effDistToSlPct === 'number' && eff.effDistToSlPct < 0)
      const isBreach = breachedKeylevel || breachedMechSl6
      const isNearSl =
        !isBreach && typeof eff.effDistToSlPct === 'number' && eff.effDistToSlPct < 2.0
      if (!isBreach && !isNearSl) continue
      const useMechSlRef =
        breachedMechSl6 &&
        !(typeof eff.effDistToSlPct === 'number' && eff.effDistToSlPct < 0)
      const effectiveSlRefVnd = useMechSlRef
        ? mechSl6Vnd
        : h.stopLossKeylevelVnd && h.stopLossKeylevelVnd > 0
          ? h.stopLossKeylevelVnd
          : mechSl6Vnd > 0
            ? mechSl6Vnd
            : undefined
      const effectiveSlDistPct =
        useMechSlRef && mechSl6Vnd > 0
          ? ((eff.effMarketPriceVnd - mechSl6Vnd) / mechSl6Vnd) * 100
          : eff.effDistToSlPct
      pushSymbolSignal({
        signalKey: `hold_sl_${h.symbol}`,
        ticker: h.canonicalTicker,
        symbol: h.symbol,
        badgeVi: isBreach ? '🔴 Gãy SL Keylevel' : '🟠 Sát SL (< 2%)',
        color: isBreach ? 'var(--tv-down-text)' : 'var(--tv-warn-text)',
        priority: isBreach ? 1 : 2,
        detailVi: `Thị giá ${fmtPriceVnd(eff.effMarketPriceVnd)} vs SL ${fmtPriceVnd(effectiveSlRefVnd)}${
          typeof effectiveSlDistPct === 'number'
            ? ` (${effectiveSlDistPct >= 0 ? '+' : ''}${effectiveSlDistPct.toFixed(1)}%)`
            : ''
        }`,
        stopLossVnd: effectiveSlRefVnd,
      })
    }

    // 2. Triggered or near-target Price Alerts (priority 3..4)
    for (const al of alerts) {
      const tk = al.ticker.trim().toUpperCase()
      const sym = tk.includes(':') ? tk.split(':')[1]! : tk
      const qAlert = !replayActive ? quotesMap[tk] : undefined
      const qAlertYmd = qAlert ? timestampMsToIctYmd(qAlert.timestampMs) : null
      const livePx =
        qAlert && (!yumekoAsOf || (qAlertYmd !== null && qAlertYmd <= yumekoAsOf))
          ? (qAlert.lastPrice ?? null)
          : null
      if (al.status === 'triggered') {
        pushSymbolSignal({
          signalKey: `alert_trig_${al.id}`,
          ticker: tk,
          symbol: sym,
          badgeVi: '🔔 Đã khớp cảnh báo',
          color: 'var(--tv-warn-text)',
          priority: 3,
          detailVi: `${al.message || `Chạm mốc ${fmtPriceVnd(al.targetPrice)}`}`,
        })
      } else if (
        al.status === 'armed' &&
        al.targetPrice > 0 &&
        livePx &&
        livePx > 0 &&
        Math.abs(livePx - al.targetPrice) / al.targetPrice <= 0.015
      ) {
        pushSymbolSignal({
          signalKey: `alert_near_${al.id}`,
          ticker: tk,
          symbol: sym,
          badgeVi: '⚡ Sát mốc cảnh báo',
          color: 'var(--tv-accent-text)',
          priority: 4,
          detailVi: `Giá ${fmtPriceVnd(livePx)} cách mốc cảnh báo ${fmtPriceVnd(al.targetPrice)} ${(((livePx - al.targetPrice) / al.targetPrice) * 100).toFixed(1)}%`,
        })
      }
    }

    // 3. Planned symbols (`SymbolPlanNoteV1`) within `±1.5%` of `triggerPriceVnd` (or `targetPriceVnd`)
    for (const note of Object.values(symbolPlanNotes)) {
      const canonTk = resolveCanonicalPlanNoteTicker(note.ticker, {
        holdings: shield?.holdings,
        watchlists,
        quotesMap,
      })
      if (!canonTk) continue
      const sym = canonTk.includes(':') ? canonTk.split(':')[1]! : canonTk
      const heldItem = shield?.holdings.find((h) => h.symbol.toUpperCase() === sym)
      const heldPx = heldItem
        ? resolveEffectiveHoldingLiveMetrics(
            heldItem,
            quotesMap[heldItem.canonicalTicker],
            replayActive,
            yumekoAsOf,
          ).effMarketPriceVnd
        : undefined
      const qNote = !replayActive ? (quotesMap[canonTk] ?? quotesMap[note.ticker]) : undefined
      const qNoteYmd = qNote ? timestampMsToIctYmd(qNote.timestampMs) : null
      const qNoteAllowed = Boolean(
        qNote && (!yumekoAsOf || (qNoteYmd !== null && qNoteYmd <= yumekoAsOf)),
      )
      const curPx = (qNoteAllowed ? qNote?.lastPrice : null) ?? heldPx ?? null
      if (!curPx || curPx <= 0) continue

      const checkAnchor = (anchorPx: number | null, labelVi: string) => {
        if (!anchorPx || anchorPx <= 0) return
        const distRatio = Math.abs(curPx - anchorPx) / anchorPx
        if (distRatio <= 0.015) {
          const diffPct = ((curPx - anchorPx) / anchorPx) * 100
          pushSymbolSignal({
            signalKey: `plan_${sym}_${labelVi}`,
            ticker: canonTk,
            symbol: sym,
            badgeVi: `🎯 Sát ${labelVi}`,
            color: 'var(--tv-up-text)',
            priority: 5,
            detailVi: `Giá ${formatPlanPriceLabel(curPx, canonTk)} cách ${labelVi} ${formatPlanPriceLabel(anchorPx, canonTk)} (${diffPct >= 0 ? '+' : ''}${diffPct.toFixed(1)}%)${
              note.noteVi ? ` · ${note.noteVi}` : ''
            }`,
            stopLossVnd: note.stopLossVnd ?? undefined,
          })
        }
      }
      checkAnchor(note.triggerPriceVnd, 'mốc kích hoạt')
      checkAnchor(note.targetPriceVnd, 'mục tiêu TP')
    }

    return Array.from(bySymbol.values())
      .sort((a, b) => a.minPriority - b.minPriority)
      .map((entry) => ({
        key: `attn_${entry.symbol}`,
        ticker: entry.ticker,
        symbol: entry.symbol,
        badges: entry.badges,
        detailVi: entry.details.join(' · '),
        stopLossVnd: entry.stopLossVnd,
      }))
  }, [
    isBlindMasked,
    alerts,
    quotesMap,
    shield?.holdings,
    watchlists,
    symbolPlanNotes,
    replay?.active,
    yumekoAsOf,
  ])

  const activeWatchlist = useMemo(
    () => watchlists.find((w) => w.id === activeWatchlistId) ?? watchlists[0] ?? null,
    [watchlists, activeWatchlistId],
  )

  const rawVniSnap = !isBlindMasked && !replay?.active ? quotesMap['HOSE:VNINDEX'] : undefined
  const rawVniYmd = rawVniSnap ? timestampMsToIctYmd(rawVniSnap.timestampMs) : null
  const vniSnap =
    rawVniSnap && (!yumekoAsOf || (rawVniYmd !== null && rawVniYmd <= yumekoAsOf))
      ? rawVniSnap
      : undefined
  const savedPlanNotesList = useMemo(
    () =>
      Object.values(symbolPlanNotes).sort((a, b) => (b.updatedAtMs ?? 0) - (a.updatedAtMs ?? 0)),
    [symbolPlanNotes],
  )

  const handleSaveActivePlanNote = (e: React.FormEvent) => {
    e.preventDefault()
    if (isIndexOrSyntheticActive) return
    const triggerPriceVnd = parseOptionalVndInput(noteTriggerPx)
    const stopLossVnd = parseOptionalVndInput(noteSlPx)
    const targetPriceVnd = parseOptionalVndInput(noteTpPx)
    const cleanNote = noteTextVi.trim()
    if (!cleanNote && triggerPriceVnd === null && stopLossVnd === null && targetPriceVnd === null) {
      deleteSymbolPlanNote(mainPaneTicker)
      pushToast('info', `Đã gỡ ghi chú kế hoạch trên ${mainPaneShortSym}`)
      return
    }
    upsertSymbolPlanNote({
      ticker: mainPaneTicker,
      stance: noteStance,
      triggerPriceVnd,
      stopLossVnd,
      targetPriceVnd,
      noteVi: cleanNote,
    })
    pushToast('success', `📌 Đã ghim kế hoạch @${mainPaneShortSym} lên biểu đồ!`)
  }

  const handleQuickAskSubmit = (e: React.FormEvent) => {
    e.preventDefault()
    const q = quickAskInput.trim()
    if (!q) {
      toggleSumiAgentDrawer()
      return
    }
    setQuickAskInput('')
    submitQuickAskToSumiAgent(q)
  }

  const handleWatchlistQuickAdd = async (e: React.FormEvent) => {
    e.preventDefault()
    const raw = watchlistAddInput.trim().toUpperCase()
    if (!raw) return
    setWatchlistAddInput('')
    let normalized = resolveCanonicalPlanNoteTicker(raw, {
      holdings: shield?.holdings,
      watchlists,
      quotesMap,
    })
    if (!raw.includes(':') && !normalized.includes('VN30F')) {
      const exact = await api
        .searchSymbols(raw, 'vn', 8)
        .then((hits) => hits.find((h) => h.symbol.toUpperCase() === raw))
        .catch(() => undefined)
      if (exact?.ticker) normalized = exact.ticker.toUpperCase()
    }
    await addSymbolToWatchlist(normalized)
  }

  const handlePullWeeklyPlanNow = async () => {
    if (dataStatus?.offlineMode) {
      pushToast(
        'info',
        'Đang ở chế độ Ngoại tuyến — hãy tắt Ngoại tuyến trên thanh trên cùng để làm mới dữ liệu',
      )
      return
    }
    setPullingWeeklyPlan(true)
    try {
      let didBootstrap = false
      if (syncStatus?.doraemiTransport?.readyForCloudPush) {
        const pulled = await api.syncDoraemiPullNow().catch(() => null)
        if (pulled?.merged) {
          useWorkspaceStore.getState().bumpChatHydrationNonce()
          await useWorkspaceStore.getState().bootstrap({ skipStartupTimers: true })
          didBootstrap = true
        }
      }
      if (!didBootstrap) {
        await refreshCompanionData(false)
      }
      const latestPlan = useWorkspaceStore.getState().companionWeeklyPlan
      if (latestPlan && isWeeklyPlanCurrentForReferenceDate(latestPlan, refTradingDate)) {
        pushToast('success', `📋 Đã nạp Kịch bản Chiến lược Tuần ${latestPlan.week_id}!`)
      } else {
        pushToast(
          'info',
          'Chưa có Kịch bản Tuần mới từ Yumeko/Doraemi — tiếp tục dùng Tờ Việc Cần Làm Hôm Nay.',
        )
      }
    } finally {
      setPullingWeeklyPlan(false)
    }
  }

  const handleToggleChecklistStep = async (step: string, choice?: string) => {
    try {
      await api.companionRecordChecklistAction({
        actionStep: step,
        eod5sChoice: choice ?? null,
        topMistakeCode: topMistakeShort,
      })
      await refreshCompanionData(false)
    } catch (err) {
      pushToast('error', String(err))
    }
  }

  const handleAddReminder = async (e: React.FormEvent) => {
    e.preventDefault()
    const q = reminderInput.trim()
    if (!q) return
    try {
      const rem = await api.companionScheduleNaturalReminder({ prompt: q })
      setReminderInput('')
      await refreshCompanionData(false)
      pushToast('success', `⏰ Đã đặt lịch nhắc lúc ${rem.scheduledAtIct}`)
    } catch (err) {
      pushToast('error', String(err))
    }
  }

  const handleUpgradePersonalScopeOauth = async () => {
    setOauthBusy(true)
    try {
      const latestSync = syncStatus ?? (await api.syncGetStatus().catch(() => null))
      const preferredBaseUrl = latestSync?.doraemiTransport?.baseUrl?.trim() || null
      await api.syncDoraemiLoginOauth(preferredBaseUrl)
      await syncRealPortfolioNow(true)
    } catch (err) {
      pushToast('error', `Nâng cấp quyền personal:read lỗi: ${String(err)}`)
    } finally {
      setOauthBusy(false)
    }
  }

  return (
    <div
      data-testid="companion-home-panel"
      className="flex flex-1 min-h-0 overflow-hidden"
      style={{ backgroundColor: 'var(--tv-bg-chart)' }}
    >
      {/* LEFT COLUMN (100% Full-Height Daily Trading Cockpit + 40px Quick Ask Bar) */}
      <div
        data-testid="companion-left-column"
        className={isZenChart ? 'hidden' : 'flex flex-col h-full min-h-0 overflow-hidden shrink-0'}
        style={{
          width: resolvedLeftW,
          backgroundColor: 'var(--tv-bg-panel)',
        }}
      >
        {/* 1. Pinned Market Pulse Strip (`~34px`: HOSE:VNINDEX ±pts / ±% + RVol/Date + Market Gearbox) */}
        <div
          data-testid="companion-market-pulse-strip"
          className="flex flex-wrap items-center justify-between gap-x-2 gap-y-0.5 px-2.5 py-1 shrink-0 text-[11px] tabular-nums"
          style={{
            minHeight: 34,
            backgroundColor: 'var(--tv-bg-elevated)',
            borderBottom: '1px solid var(--tv-border)',
          }}
        >
          {isBlindMasked ? (
            <span className="font-semibold truncate" style={{ color: 'var(--tv-warn-text)' }}>
              🔒 Thi Mù Dojo ({replay?.blindDrill?.aliasCode ?? 'MÃ ẨN'}) · Ẩn VNINDEX &amp; Hộp số
            </span>
          ) : (
            <>
              <button
                type="button"
                onClick={() => {
                  inspectRealCampaignOnChart(null)
                  setActiveTicker('HOSE:VNINDEX', 'pane-0')
                }}
                className="inline-flex flex-wrap items-center min-w-[24px] min-h-[24px] gap-x-1 gap-y-0.5 bg-transparent border-0 p-0 cursor-pointer text-left"
                style={{ color: 'var(--tv-text-primary)' }}
                title={
                  vniSnap && typeof vniSnap.volume === 'number' && vniSnap.volume > 0
                    ? `Mở biểu đồ chỉ số HOSE:VNINDEX · KL ${(vniSnap.volume / 1_000_000).toFixed(0)}M${
                        typeof vniSnap.rvol20 === 'number' && Number.isFinite(vniSnap.rvol20)
                          ? ` · RVol ${vniSnap.rvol20.toFixed(2)}x`
                          : ''
                      }`
                    : 'Mở biểu đồ chỉ số HOSE:VNINDEX'
                }
              >
                <span className="font-bold">VNINDEX</span>
                {vniSnap && typeof vniSnap.lastPrice === 'number' && vniSnap.lastPrice > 0 ? (
                  <>
                    <span className="font-extrabold">
                      {vniSnap.lastPrice.toLocaleString('en-US', {
                        minimumFractionDigits: 2,
                        maximumFractionDigits: 2,
                      })}
                    </span>
                    <span
                      className="font-bold whitespace-nowrap"
                      style={{
                        color:
                          (vniSnap.changePercent ?? 0) > 0.01
                            ? 'var(--tv-up-text)'
                            : (vniSnap.changePercent ?? 0) < -0.01
                              ? 'var(--tv-down-text)'
                              : 'var(--tv-warn-text)',
                      }}
                    >
                      {(vniSnap.change ?? 0) >= 0 ? '+' : ''}
                      {(vniSnap.change ?? 0).toFixed(2)} ({(vniSnap.changePercent ?? 0) >= 0 ? '+' : ''}
                      {(vniSnap.changePercent ?? 0).toFixed(2)}%)
                    </span>
                    {typeof vniSnap.rvol20 === 'number' && Number.isFinite(vniSnap.rvol20) ? (
                      <span
                        data-testid="market-pulse-vni-rvol"
                        className="whitespace-nowrap font-semibold"
                        style={{
                          color:
                            vniSnap.rvol20 >= 1.2
                              ? 'var(--tv-up-text)'
                              : 'var(--tv-text-secondary)',
                        }}
                      >
                        · RVol {vniSnap.rvol20.toFixed(1)}x
                      </span>
                    ) : (
                      typeof vniSnap.volume === 'number' &&
                      vniSnap.volume > 0 && (
                        <span className="opacity-75 hidden sm:inline whitespace-nowrap">
                          · KL {(vniSnap.volume / 1_000_000).toFixed(0)}M
                        </span>
                      )
                    )}
                  </>
                ) : (
                  <span style={{ color: 'var(--tv-text-secondary)' }}>
                    {(refTradingDate ?? dataStatus?.vnindexLatestDate)
                      ? `Phiên ${formatYmdShortDdMm(refTradingDate ?? dataStatus?.vnindexLatestDate)}`
                      : 'Đang nạp...'}
                  </span>
                )}
              </button>
              <span
                className="px-1.5 py-0.5 rounded text-[11px] font-bold shrink-0 whitespace-nowrap"
                style={{
                  backgroundColor: 'rgba(41, 98, 255, 0.14)',
                  color: gearbox.color,
                }}
                title={gearbox.commandVi}
              >
                {gearbox.trafficBadge} · {gearbox.shortSlot}
              </span>
            </>
          )}
        </div>

        {/* 2. 3 Actionable Tabs Strip (`📋 Kế Hoạch` · `💼 Danh Mục` · `🔭 Theo Dõi & Cơ Hội`) */}
        <div
          role="tablist"
          aria-label="Bàn điều hành Hôm Nay"
          className="grid grid-cols-3 gap-1.5 p-2 shrink-0"
          style={{ borderBottom: '1px solid var(--tv-border)' }}
        >
          {(
            [
              {
                key: 'plan' as CompanionFocusCard,
                icon: ClipboardList,
                title: 'Kế Hoạch',
                badge: isBlindMasked
                  ? '🔒 Đang thi mù'
                  : activeSavedPlanNote
                    ? `📌 @${mainPaneShortSym} · ${gearbox.shortSlot}`
                    : activeWeeklyPlan
                      ? `${activeWeeklyPlan.week_id} · ${gearbox.shortSlot}`
                      : `${gearbox.shortSlot} · ${chk?.completedStepsCount ?? 0}/3 bước`,
                accent: 'var(--tv-accent-text)',
              },
              {
                key: 'portfolio' as CompanionFocusCard,
                icon: Briefcase,
                title: 'Danh Mục',
                badge: isBlindMasked
                  ? '🔒 Tạm ẩn khi thi mù'
                  : shield?.synced
                    ? portfolioAggregates.hasDayDelta
                      ? `${holdingsCount} mã · ${portfolioAggregates.dayPnlPct >= 0 ? '+' : ''}${portfolioAggregates.dayPnlPct.toFixed(2)}% phiên`
                      : `${holdingsCount} mã · ${fmtMillionVnd(shield.navVnd)}`
                    : 'Chưa đồng bộ',
                accent:
                  !isBlindMasked && shield?.synced && portfolioAggregates.dayPnlVnd < 0
                    ? 'var(--tv-down-text)'
                    : 'var(--tv-up-text)',
              },
              {
                key: 'opportunities' as CompanionFocusCard,
                icon: Compass,
                title: 'Theo Dõi & Cơ Hội',
                badge: isBlindMasked
                  ? '🔒 Tạm ẩn khi thi mù'
                  : attentionItems.length > 0
                    ? `🔔 ${attentionItems.length} cần chú ý · WL`
                    : `${activeWatchlist?.name ?? 'Watchlist'} · QMV`,
                accent:
                  !isBlindMasked && attentionItems.length > 0
                    ? 'var(--tv-warn-text)'
                    : 'var(--tv-cyan-text)',
              },
            ] as const
          ).map((c, idx, arr) => {
            const Icon = c.icon
            const selected = companionCard === c.key
            return (
              <button
                key={c.key}
                type="button"
                role="tab"
                id={`companion-tab-${c.key}`}
                tabIndex={selected ? 0 : -1}
                aria-selected={selected}
                aria-controls="companion-card-panel"
                onClick={() => setCompanionCard(c.key)}
                onKeyDown={(e) => {
                  let nextIdx: number | null = null
                  if (e.key === 'ArrowRight') nextIdx = (idx + 1) % arr.length
                  else if (e.key === 'ArrowLeft') nextIdx = (idx - 1 + arr.length) % arr.length
                  if (nextIdx !== null) {
                    e.preventDefault()
                    const nextKey = arr[nextIdx].key
                    setCompanionCard(nextKey)
                    document.getElementById(`companion-tab-${nextKey}`)?.focus()
                  }
                }}
                className="p-2 rounded text-left cursor-pointer transition-colors"
                style={{
                  backgroundColor: selected ? 'var(--tv-bg-elevated)' : 'var(--tv-bg-chart)',
                  border: selected ? `1.5px solid ${c.accent}` : '1px solid var(--tv-border)',
                  color: 'var(--tv-text-primary)',
                }}
              >
                <div className="flex items-center gap-1 text-[11.5px] font-bold truncate">
                  <Icon className="w-3.5 h-3.5 shrink-0" style={{ color: c.accent }} />
                  <span className="truncate">{c.title}</span>
                </div>
                <div
                  className="text-[11px] font-semibold mt-0.5 truncate tabular-nums"
                  style={{ color: c.accent }}
                >
                  {c.badge}
                </div>
              </button>
            )
          })}
        </div>

        {/* Pre-mounted ARIA live region + In-App Due Reminders Banner */}
        <div role="status" aria-live="polite" className="shrink-0">
          {!isBlindMasked && (routine?.dueReminders?.length ?? 0) > 0 && (
            <div
              data-testid="companion-due-reminders-banner"
              className="mx-2 mt-2 p-2 rounded space-y-1 text-[11px]"
              style={{
                backgroundColor: 'rgba(255, 152, 0, 0.14)',
                border: '1px solid rgba(255, 152, 0, 0.5)',
                color: 'var(--tv-text-primary)',
              }}
            >
              {routine!.dueReminders.slice(0, 3).map((rem) => (
                <div key={rem.reminderId} className="flex items-center justify-between gap-2">
                  <span className="truncate">
                    🔔{' '}
                    <strong style={{ color: 'var(--tv-amber-text)' }}>
                      Đến giờ nhắc ({rem.scheduledAtIct.slice(0, 16).replace('T', ' ')}):
                    </strong>{' '}
                    {rem.title}
                  </span>
                  <button
                    type="button"
                    onClick={() => void dismissDueCompanionReminder(rem.reminderId)}
                    className="inline-flex items-center min-w-[24px] min-h-[24px] px-1.5 py-0.5 rounded text-[11px] font-semibold bg-[#FF9800] text-black border-0 cursor-pointer shrink-0"
                  >
                    Đã xem
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>

        {/* 3. Full-Height Active Tab Cockpit Body (`flex-1 min-h-0`, zero nested height caps!) */}
        <div
          id="companion-card-panel"
          role="tabpanel"
          aria-labelledby={`companion-tab-${companionCard}`}
          className="flex-1 min-h-0 px-3 py-2.5 space-y-2.5 overflow-y-auto tv-scroll text-[11px]"
          style={{ backgroundColor: 'var(--tv-bg-chart)' }}
        >
          {/* TAB 1: DAILY & WEEKLY PLANNING HUB + PER-SYMBOL PLAN NOTE EDITOR (`📋 Kế Hoạch`) */}
          {companionCard === 'plan' &&
            (isBlindMasked ? (
              <div
                data-testid="blind-plan-spoiler-guard"
                className="p-2.5 rounded space-y-2 text-[11px] leading-relaxed"
                style={{
                  backgroundColor: 'rgba(251, 192, 45, 0.12)',
                  border: '1px solid rgba(180, 83, 9, 0.45)',
                  color: 'var(--tv-warn-text)',
                }}
              >
                <div>
                  🔒{' '}
                  <strong>
                    Chế độ Thi Mù Dojo ({replay?.blindDrill?.aliasCode ?? 'MÃ ẨN'}) đang bật:
                  </strong>{' '}
                  Kịch bản Tuần, ghi chú mã trọng điểm &amp; lịch nhắc cá nhân tạm ẩn để chống lộ
                  đề cho đến khi bạn bấm <strong>Lật mở đề</strong>!
                </div>
                <button
                  type="button"
                  data-testid="planning-card-open-trade-planner-btn"
                  onClick={() => openTradePlanner({ ticker: mainPane?.ticker })}
                  className="w-full py-1.5 px-2.5 rounded text-[11px] font-bold bg-[#2962FF] text-white border-0 cursor-pointer flex items-center justify-center gap-1.5"
                >
                  <Target className="w-3.5 h-3.5 shrink-0" />
                  <span>Lập Lệnh Tập Mù ({mainPaneShortSym})</span>
                </button>
              </div>
            ) : (
              <div data-testid="companion-planning-card" className="space-y-2.5">
                {/* BLOCK 1: Market Tactical Phase Traffic Light & 0/2/4/6 Slot Gearbox */}
                <div
                  data-testid="planning-gearbox-block"
                  className="p-2.5 rounded space-y-1"
                  style={{
                    backgroundColor: 'var(--tv-bg-panel)',
                    border: '1px solid var(--tv-border)',
                  }}
                >
                  <div className="flex items-center justify-between gap-2 flex-wrap">
                    <span className="font-bold text-[11.5px]" style={{ color: gearbox.color }}>
                      {gearbox.trafficBadge}
                    </span>
                    <span
                      className="px-1.5 py-0.5 rounded text-[11px] font-bold tabular-nums"
                      style={{
                        backgroundColor: 'rgba(41, 98, 255, 0.14)',
                        color: 'var(--tv-accent-text)',
                      }}
                    >
                      Hộp số: {gearbox.slotLabel}
                    </span>
                  </div>
                  <div
                    className="text-[11px] leading-snug"
                    style={{ color: 'var(--tv-text-secondary)' }}
                  >
                    {gearbox.commandVi}
                  </div>
                </div>

                {/* BLOCK 2: Sealed WeeklyScenarioPlanV1 OR Honest Fallback "Tờ Việc Cần Làm Hôm Nay" */}
                {activeWeeklyPlan ? (
                  (() => {
                    const activeBranch =
                      activeWeeklyPlan.scenarios.find(
                        (b) => b.scenario_code === activeWeeklyPlan.active_scenario_code,
                      ) ?? activeWeeklyPlan.scenarios[0]
                    return (
                      <div
                        data-testid="weekly-scenario-plan-active"
                        className="p-2.5 rounded space-y-1.5"
                        style={{
                          backgroundColor: 'var(--tv-bg-panel)',
                          border: '1px solid rgba(8, 153, 129, 0.45)',
                        }}
                      >
                        <div className="flex items-center justify-between gap-1.5 flex-wrap">
                          <span className="font-bold text-[11.5px]">
                            📅 Kịch Bản Tuần {activeWeeklyPlan.week_id}
                          </span>
                          <div className="flex items-center gap-1">
                            {activeBranch && (
                              <span
                                className="px-1.5 py-0.5 rounded text-[11px] font-semibold"
                                style={{
                                  backgroundColor: 'var(--tv-accent-soft)',
                                  color: 'var(--tv-accent-text)',
                                }}
                              >
                                {activeBranch.badge_vi}
                              </span>
                            )}
                            <span
                              className="px-1.5 py-0.5 rounded text-[11px] font-semibold"
                              style={{
                                backgroundColor: 'rgba(8, 153, 129, 0.16)',
                                color: 'var(--tv-up-text)',
                              }}
                            >
                              {activeWeeklyPlan.status === 'sealed'
                                ? 'Niêm phong SHA ✓'
                                : 'Bản nháp'}
                            </span>
                          </div>
                        </div>

                        {activeBranch && (
                          <>
                            <div
                              className="text-[11px] leading-snug"
                              style={{ color: 'var(--tv-text-secondary)' }}
                            >
                              <strong>Kích hoạt:</strong> {activeBranch.vnindex_trigger_vi} ·{' '}
                              {activeBranch.tm_ts_mbz_trigger_vi}
                              {activeBranch.forbid_breakout_entries ? ' · ⛔ Cấm mua Breakout' : ''}
                            </div>

                            {activeBranch.focus_symbols.length > 0 && (
                              <div className="space-y-1">
                                <div className="text-[11px] font-semibold">
                                  🎯 Mã Trọng Điểm Canh Chạm 2:
                                </div>
                                <div className="flex flex-wrap gap-1">
                                  {activeBranch.focus_symbols.slice(0, 5).map((fs) => {
                                    const rawSym = fs.symbol.trim().toUpperCase()
                                    const resolveCanonicalFocusTicker = (): string => {
                                      if (rawSym.includes(':')) return rawSym
                                      if (resolvedFocusTickers[rawSym]) {
                                        return resolvedFocusTickers[rawSym]
                                      }
                                      const fromHolding = shield?.holdings.find(
                                        (h) => h.symbol.toUpperCase() === rawSym,
                                      )?.canonicalTicker
                                      if (fromHolding) return fromHolding
                                      for (const wl of useWorkspaceStore.getState().watchlists) {
                                        const hit = wl.tickers.find(
                                          (t) =>
                                            !t.startsWith('###') &&
                                            t.split(':').pop()?.toUpperCase() === rawSym,
                                        )
                                        if (hit && hit.includes(':')) return hit.toUpperCase()
                                      }
                                      if (
                                        ['IDC', 'MBS', 'PVS', 'SHS', 'CEO', 'TNG', 'VCS'].includes(
                                          rawSym,
                                        )
                                      ) {
                                        return `HNX:${rawSym}`
                                      }
                                      if (
                                        [
                                          'DDV',
                                          'STH',
                                          'VGI',
                                          'ACV',
                                          'VEA',
                                          'QNS',
                                          'OIL',
                                          'FOX',
                                        ].includes(rawSym)
                                      ) {
                                        return `UPCOM:${rawSym}`
                                      }
                                      return `HOSE:${rawSym}`
                                    }
                                    const tk = resolveCanonicalFocusTicker()
                                    return (
                                      <button
                                        key={fs.symbol}
                                        type="button"
                                        onClick={() => {
                                          inspectRealCampaignOnChart(null)
                                          setActiveTicker(tk, 'pane-0')
                                          if (!rawSym.includes(':')) {
                                            void api
                                              .searchSymbols(rawSym, 'vn', 8)
                                              .then((hits) => {
                                                const exact = hits.find(
                                                  (h) => h.symbol.toUpperCase() === rawSym,
                                                )
                                                if (exact && exact.ticker.toUpperCase() !== tk) {
                                                  setActiveTicker(exact.ticker, 'pane-0')
                                                }
                                              })
                                              .catch(() => {})
                                          }
                                        }}
                                        className="inline-flex items-center min-w-[24px] min-h-[24px] px-2 py-1 rounded text-[11px] font-semibold border cursor-pointer text-left tabular-nums"
                                        style={{
                                          backgroundColor: 'var(--tv-bg-elevated)',
                                          borderColor: 'var(--tv-border)',
                                          color: 'var(--tv-text-primary)',
                                        }}
                                        title={`Mở biểu đồ ${fs.symbol} (${formatWeeklyFocusRoleTagVi(fs.role_tag)} · ${fs.tranche_fraction_label})`}
                                      >
                                        <strong>{fs.symbol}</strong>
                                        {fs.second_touch_buy_low_vnd
                                          ? ` · Mua ${fmtPriceVnd(fs.second_touch_buy_low_vnd)}–${fmtPriceVnd(fs.second_touch_buy_high_vnd ?? fs.second_touch_buy_low_vnd)}`
                                          : ` · ${formatWeeklyFocusRoleTagVi(fs.role_tag)}`}
                                        {fs.stop_loss_vnd
                                          ? ` · SL ${fmtPriceVnd(fs.stop_loss_vnd)}`
                                          : ''}
                                      </button>
                                    )
                                  })}
                                </div>
                              </div>
                            )}

                            {activeBranch.sector_rotations.length > 0 && (
                              <div
                                className="text-[11px] leading-snug"
                                style={{ color: 'var(--tv-text-secondary)' }}
                              >
                                🔄 <strong>Xoay ngành DT1:</strong> Hạ{' '}
                                {activeBranch.sector_rotations[0].trim_from_sector} → Đón{' '}
                                <strong>
                                  {activeBranch.sector_rotations[0].rotate_to_dt1_symbol}
                                </strong>{' '}
                                ({activeBranch.sector_rotations[0].rotate_to_sector})
                              </div>
                            )}

                            {activeBranch.vn30f1m_t2_hedge &&
                              activeBranch.vn30f1m_t2_hedge.recommended_short_contracts_max > 0 && (
                                <div
                                  className="text-[11px] leading-snug"
                                  style={{ color: 'var(--tv-warn-text)' }}
                                >
                                  🛡️ <strong>Hedge VN30F1M T+2:</strong>{' '}
                                  {activeBranch.vn30f1m_t2_hedge.recommended_short_contracts_min}–
                                  {activeBranch.vn30f1m_t2_hedge.recommended_short_contracts_max} HĐ
                                  Short ({activeBranch.vn30f1m_t2_hedge.trigger_and_unwind_rule_vi})
                                </div>
                              )}
                          </>
                        )}
                      </div>
                    )
                  })()
                ) : (
                  <div
                    data-testid="daily-action-sheet-fallback"
                    className="p-2.5 rounded space-y-1.5"
                    style={{
                      backgroundColor: 'var(--tv-bg-panel)',
                      border: '1px solid var(--tv-border)',
                    }}
                  >
                    <div className="flex items-center justify-between gap-2">
                      <span className="font-bold text-[11.5px]">📋 Tờ Việc Cần Làm Hôm Nay</span>
                      <button
                        type="button"
                        disabled={pullingWeeklyPlan}
                        onClick={() => void handlePullWeeklyPlanNow()}
                        className="min-h-[24px] min-w-[24px] px-2 py-0.5 rounded text-[11px] font-semibold border cursor-pointer inline-flex items-center gap-1 disabled:opacity-50"
                        style={{
                          backgroundColor: 'var(--tv-bg-elevated)',
                          borderColor: 'var(--tv-border)',
                          color: 'var(--tv-text-primary)',
                        }}
                        title="Kéo Kịch bản Chiến lược Tuần từ Yumeko / Doraemi nếu bạn vừa chốt bên Yumeko"
                      >
                        <RefreshCw
                          className={`w-3 h-3 ${pullingWeeklyPlan ? 'animate-spin' : ''}`}
                        />
                        <span>Kéo Kế hoạch</span>
                      </button>
                    </div>
                    <div
                      className="text-[11px] leading-snug"
                      style={{ color: 'var(--tv-text-secondary)' }}
                    >
                      {companionWeeklyPlan && !isWeeklyPlanCurrent
                        ? `Kịch bản gần nhất từ Yumeko là ${companionWeeklyPlan.week_id} (${companionWeeklyPlan.as_of}) — tuần này chưa có bản niêm phong mới, Sumi tổng hợp trực tiếp việc cần làm hôm nay:`
                        : 'Tuần này chưa có Kịch bản Tuần niêm phong từ Yumeko — Sumi tổng hợp trực tiếp từ Hộp số Thị trường & Danh mục:'}
                    </div>
                    <ul className="list-disc pl-4 space-y-0.5 text-[11px] m-0">
                      <li>
                        <strong>Trần đi vốn:</strong> Tối đa <strong>{gearbox.slotLabel}</strong> (1
                        Slot = 12.5% NAV · Trần 20% NAV/mã).
                      </li>
                      <li>
                        <strong>Ưu tiên Danh mục:</strong>{' '}
                        {shield?.synced ? (
                          <span className="tabular-nums">
                            🔴 Gãy SL: <strong>{holdingTierCounts[1]}</strong> · 🟠 Quá trần 20%:{' '}
                            <strong>{holdingTierCounts[2]}</strong> · 🟢 Khóa lãi:{' '}
                            <strong>{holdingTierCounts[3]}</strong>
                          </span>
                        ) : (
                          <span>Mở thẻ Danh Mục để đồng bộ vị thế Read-Only.</span>
                        )}
                      </li>
                      <li>
                        <strong>Cam kết tránh tật số 1:</strong>{' '}
                        <strong style={{ color: 'var(--tv-down-text)' }}>
                          {chk?.topMistakeCode ?? topMistakeShort}
                        </strong>
                        {fp?.topMistakes[0]?.titleVi ? ` (${fp.topMistakes[0].titleVi})` : ''}
                      </li>
                    </ul>
                  </div>
                )}

                {/* BLOCK 3 (NEW v4.5.0): Per-Symbol Tactical Plan Note Editor -> Sticky Chart Note & Horizontal Lines */}
                {!isIndexOrSyntheticActive && (
                  <form
                    data-testid="companion-symbol-plan-note-editor"
                    onSubmit={handleSaveActivePlanNote}
                    className="p-2.5 rounded space-y-2"
                    style={{
                      backgroundColor: 'var(--tv-bg-panel)',
                      border: activeSavedPlanNote
                        ? '1px solid rgba(41, 98, 255, 0.5)'
                        : '1px solid var(--tv-border)',
                    }}
                  >
                    <div className="flex items-center justify-between gap-2 flex-wrap">
                      <span className="font-bold text-[11.5px] inline-flex items-center gap-1">
                        <Pin className="w-3.5 h-3.5 text-[var(--tv-accent-text)]" />
                        <span>Ghi Chú Kế Hoạch Trên Đồ Thị (@{mainPaneShortSym})</span>
                      </span>
                      <select
                        aria-label={`Trạng thái kế hoạch mã ${mainPaneShortSym}`}
                        value={noteStance}
                        onChange={(e) => setNoteStance(e.target.value as SymbolPlanNoteStance)}
                        className="px-2 py-0.5 rounded text-[11px] font-semibold"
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

                    <div className="grid grid-cols-3 gap-1.5 tabular-nums">
                      <label className="block space-y-0.5">
                        <span
                          className="block text-[11px] font-semibold leading-tight"
                          style={{ color: 'var(--tv-accent-text)' }}
                        >
                          Kích hoạt
                        </span>
                        <input
                          type="text"
                          inputMode="numeric"
                          aria-label="Mốc giá kích hoạt kế hoạch (VND)"
                          data-testid="plan-note-trigger-input"
                          value={noteTriggerPx}
                          onChange={(e) => setNoteTriggerPx(e.target.value)}
                          placeholder="Mốc kích hoạt (đ)"
                          className="w-full px-2 py-1 rounded text-[11px]"
                          style={{
                            backgroundColor: 'var(--tv-bg-input)',
                            color: 'var(--tv-text-primary)',
                            border: '1px solid var(--tv-border)',
                          }}
                        />
                      </label>
                      <label className="block space-y-0.5">
                        <span
                          className="block text-[11px] font-semibold leading-tight"
                          style={{ color: 'var(--tv-down-text)' }}
                        >
                          Cắt lỗ SL
                        </span>
                        <input
                          type="text"
                          inputMode="numeric"
                          aria-label="Mốc cắt lỗ kế hoạch (VND)"
                          data-testid="plan-note-sl-input"
                          value={noteSlPx}
                          onChange={(e) => setNoteSlPx(e.target.value)}
                          placeholder="Cắt lỗ SL (đ)"
                          className="w-full px-2 py-1 rounded text-[11px]"
                          style={{
                            backgroundColor: 'var(--tv-bg-input)',
                            color: 'var(--tv-text-primary)',
                            border: '1px solid var(--tv-border)',
                          }}
                        />
                      </label>
                      <label className="block space-y-0.5">
                        <span
                          className="block text-[11px] font-semibold leading-tight"
                          style={{ color: 'var(--tv-up-text)' }}
                        >
                          Chốt lời TP
                        </span>
                        <input
                          type="text"
                          inputMode="numeric"
                          aria-label="Mốc mục tiêu chốt lời (VND)"
                          data-testid="plan-note-tp-input"
                          value={noteTpPx}
                          onChange={(e) => setNoteTpPx(e.target.value)}
                          placeholder="Mục tiêu TP (đ)"
                          className="w-full px-2 py-1 rounded text-[11px]"
                          style={{
                            backgroundColor: 'var(--tv-bg-input)',
                            color: 'var(--tv-text-primary)',
                            border: '1px solid var(--tv-border)',
                          }}
                        />
                      </label>
                    </div>

                    <div className="flex items-center gap-1.5">
                      <input
                        type="text"
                        aria-label={`Nội dung ghi chú chiến thuật mã ${mainPaneShortSym}`}
                        data-testid="plan-note-text-input"
                        value={noteTextVi}
                        onChange={(e) => setNoteTextVi(e.target.value)}
                        placeholder={`Ghi kế hoạch 1 dòng cho ${mainPaneShortSym} (VD: Chờ Chạm 2 tiết cung RVol < 0.8x)...`}
                        className="flex-1 px-2 py-1 rounded text-[11px]"
                        style={{
                          backgroundColor: 'var(--tv-bg-input)',
                          color: 'var(--tv-text-primary)',
                          border: '1px solid var(--tv-border)',
                        }}
                      />
                      <button
                        type="submit"
                        data-testid="plan-note-save-btn"
                        className="min-h-[28px] px-2.5 py-1 rounded text-[11px] font-bold bg-[#047857] hover:bg-[#065F46] text-white border-0 cursor-pointer shrink-0"
                      >
                        Ghim Chart
                      </button>
                      {activeSavedPlanNote && (
                        <button
                          type="button"
                          data-testid="plan-note-delete-btn"
                          onClick={() => {
                            deleteSymbolPlanNote(mainPaneTicker)
                            pushToast('info', `Đã gỡ ghi chú kế hoạch @${mainPaneShortSym}`)
                          }}
                          className="min-h-[28px] min-w-[24px] inline-flex items-center px-2 py-1 rounded text-[11px] border bg-transparent cursor-pointer shrink-0"
                          style={{
                            borderColor: 'var(--tv-border)',
                            color: 'var(--tv-down-text)',
                          }}
                          title="Gỡ ghi chú kế hoạch trên biểu đồ"
                        >
                          Xóa
                        </button>
                      )}
                    </div>

                    {savedPlanNotesList.length > 0 && (
                      <div className="flex flex-wrap items-center gap-1 pt-1 border-t" style={{ borderColor: 'var(--tv-border)' }}>
                        <span className="text-[11px] font-semibold" style={{ color: 'var(--tv-text-secondary)' }}>
                          Đã ghim ({savedPlanNotesList.length}):
                        </span>
                        {savedPlanNotesList.slice(0, 8).map((n) => {
                          const sym = n.ticker.includes(':') ? n.ticker.split(':')[1] : n.ticker
                          const stMeta = formatPlanNoteStanceMetaVi(n.stance)
                          return (
                            <button
                              key={n.ticker}
                              type="button"
                              onClick={() => {
                                inspectRealCampaignOnChart(null)
                                setActiveTicker(
                                  resolveCanonicalPlanNoteTicker(n.ticker, {
                                    holdings: shield?.holdings,
                                    watchlists,
                                    quotesMap,
                                  }),
                                  'pane-0',
                                )
                              }}
                              className="inline-flex items-center min-w-[24px] min-h-[24px] px-1.5 py-0.5 rounded text-[11px] font-semibold border cursor-pointer tabular-nums"
                              style={{
                                backgroundColor: stMeta.bgColor,
                                borderColor: stMeta.borderColor,
                                color: stMeta.color,
                              }}
                              title={`${stMeta.labelVi}${n.triggerPriceVnd ? ` @ ${formatPlanPriceLabel(n.triggerPriceVnd, n.ticker)}` : ''}${n.noteVi ? ` — ${n.noteVi}` : ''}`}
                            >
                              {sym}
                              {n.triggerPriceVnd
                                ? ` · ${formatPlanPriceLabel(n.triggerPriceVnd, n.ticker)}`
                                : ''}
                            </button>
                          )
                        })}
                      </div>
                    )}
                  </form>
                )}

                {/* BLOCK 4: Direct TradePlanner CTA + Collapsible Routine / Reflection / Reminders Footer */}
                <button
                  type="button"
                  data-testid="planning-card-open-trade-planner-btn"
                  onClick={() => openTradePlanner({ ticker: mainPane?.ticker })}
                  className="w-full py-1.5 px-3 rounded text-[11.5px] font-bold bg-[#2962FF] hover:bg-[#1E53E5] text-white border-0 cursor-pointer flex items-center justify-center gap-1.5"
                >
                  <Target className="w-3.5 h-3.5 shrink-0" />
                  <span>Lập Kế Hoạch Lệnh &amp; Kiểm Tra Gác Cổng (@{mainPaneShortSym})</span>
                </button>

                <details
                  data-testid="planning-routine-footer-details"
                  open={routineFooterOpen}
                  onToggle={(e) => setRoutineFooterOpen(e.currentTarget.open)}
                  className="rounded p-2 text-[11px]"
                  style={{
                    backgroundColor: 'var(--tv-bg-panel)',
                    border: '1px solid var(--tv-border)',
                  }}
                >
                  <summary className="font-semibold cursor-pointer select-none flex items-center justify-between gap-2">
                    <span>
                      ✓ Kỷ luật hôm nay: {chk?.completedStepsCount ?? 0}/
                      {chk?.totalRequiredSteps ?? 3} bước · 🔥 Chuỗi {streakDays} ngày
                    </span>
                    <span style={{ color: 'var(--tv-text-secondary)' }}>
                      Checklist &amp; Hẹn giờ ({routine?.pendingReminders?.length ?? 0})
                    </span>
                  </summary>

                  <div
                    className="mt-2 space-y-2 pt-1.5 border-t"
                    style={{ borderColor: 'var(--tv-border)' }}
                  >
                    <div className="space-y-1">
                      <label className="flex items-center gap-2 cursor-pointer">
                        <input
                          type="checkbox"
                          checked={Boolean(chk?.step1Macro9ballDone)}
                          onChange={() => void handleToggleChecklistStep('step1')}
                        />
                        <span>
                          1. Đã xem hộp số thị trường ({gearbox.shortSlot} · 9 Bóng{' '}
                          {routine?.nineBallCeilingCode ?? '2/3'})
                        </span>
                      </label>
                      <label className="flex items-center gap-2 cursor-pointer">
                        <input
                          type="checkbox"
                          checked={Boolean(chk?.step2PortfolioSlDone)}
                          onChange={() => void handleToggleChecklistStep('step2')}
                        />
                        <span>2. Đã rà mốc Stop-Loss Keylevel các mã trong Danh mục</span>
                      </label>
                      <label className="flex items-center gap-2 cursor-pointer">
                        <input
                          type="checkbox"
                          checked={Boolean(chk?.step3TopMistakePledgeDone)}
                          onChange={() => void handleToggleChecklistStep('step3')}
                        />
                        <span>
                          3. Cam kết hôm nay tránh tật số 1:{' '}
                          <strong className="text-[var(--tv-down-text)]">
                            {chk?.topMistakeCode ?? topMistakeShort}
                          </strong>
                        </span>
                      </label>
                    </div>

                    {(chk?.todayNewFillsCount ?? 0) > 0 && (
                      <div
                        className="p-2 rounded space-y-1.5"
                        style={{
                          backgroundColor: 'rgba(41, 98, 255, 0.1)',
                          border: '1px solid rgba(41, 98, 255, 0.35)',
                        }}
                      >
                        <div className="font-semibold text-[11px]">
                          ⚡ Phản tư 5 giây ({chk?.todayNewFillsCount} lệnh khớp hôm nay):
                        </div>
                        <div className="grid grid-cols-3 gap-1">
                          {[
                            { code: 'A_PLANNED', label: 'A. Đúng kế hoạch' },
                            { code: 'B_FOMO', label: 'B. Hơi vội FOMO' },
                            { code: 'C_IMPULSE', label: 'C. Cảm tính' },
                          ].map((opt) => (
                            <button
                              key={opt.code}
                              type="button"
                              onClick={() => void handleToggleChecklistStep('checkin_5s', opt.code)}
                              className="min-h-[26px] min-w-[24px] py-1 px-1.5 rounded text-[11px] font-semibold border cursor-pointer"
                              style={{
                                backgroundColor:
                                  chk?.eod5sChoice === opt.code ? '#2962FF' : 'var(--tv-bg-panel)',
                                color:
                                  chk?.eod5sChoice === opt.code
                                    ? '#FFFFFF'
                                    : 'var(--tv-text-primary)',
                                borderColor: 'var(--tv-border)',
                              }}
                            >
                              {opt.label}
                            </button>
                          ))}
                        </div>
                      </div>
                    )}

                    {chk?.suggestedDojoReplay && (
                      <div
                        className="p-2 rounded flex items-center justify-between gap-2"
                        style={{
                          backgroundColor: 'var(--tv-bg-elevated)',
                          border: '1px solid var(--tv-border)',
                        }}
                      >
                        <div className="min-w-0">
                          <div className="font-semibold text-[11px] truncate">
                            🥋 Bài tập 5 phút sửa tật {chk.suggestedDojoReplay.mistakeShortCode}
                          </div>
                          <div className="text-[11px] opacity-80 truncate">
                            {chk.suggestedDojoReplay.promptVi}
                          </div>
                        </div>
                        <button
                          type="button"
                          onClick={() => {
                            openLabTool('dojo_t2')
                            void startRealCampaignDojoReplay(
                              chk.suggestedDojoReplay!.canonicalTicker,
                              chk.suggestedDojoReplay!.entryDate,
                            )
                          }}
                          className="min-h-[26px] min-w-[24px] px-2 py-1 rounded text-[11px] font-semibold bg-[#2962FF] text-white border-0 cursor-pointer shrink-0 inline-flex items-center gap-1"
                        >
                          <Swords className="w-3 h-3" />
                          <span>Tập ngay</span>
                        </button>
                      </div>
                    )}

                    <form
                      onSubmit={(e) => void handleAddReminder(e)}
                      className="flex items-center gap-1"
                    >
                      <input
                        type="text"
                        aria-label="Đặt lịch nhắc tự nhiên"
                        value={reminderInput}
                        onChange={(e) => setReminderInput(e.target.value)}
                        placeholder="Đặt lịch tự nhiên: Sáng mai 08:45 nhắc kiểm tra FPT..."
                        className="flex-1 px-2 py-1 rounded text-[11px]"
                        style={{
                          backgroundColor: 'var(--tv-bg-input)',
                          color: 'var(--tv-text-primary)',
                          border: '1px solid var(--tv-border)',
                        }}
                      />
                      <button
                        type="submit"
                        className="min-h-[26px] min-w-[24px] px-2 py-1 rounded text-[11px] font-semibold bg-[#047857] text-white border-0 cursor-pointer inline-flex items-center gap-1"
                      >
                        <Bell className="w-3 h-3" />
                        <span>Hẹn</span>
                      </button>
                    </form>

                    {(routine?.pendingReminders ?? []).slice(0, 3).map((rem) => (
                      <div
                        key={rem.reminderId}
                        className="flex items-center justify-between gap-2 text-[11px] px-2 py-1 rounded"
                        style={{ backgroundColor: 'var(--tv-bg-elevated)' }}
                      >
                        <span className="truncate">
                          ⏰ <strong>{rem.scheduledAtIct.slice(0, 16).replace('T', ' ')}</strong> ·{' '}
                          {rem.title}
                        </span>
                        <button
                          type="button"
                          onClick={() =>
                            void api
                              .companionDismissReminder(rem.reminderId)
                              .then(() => refreshCompanionData(false))
                          }
                          className="min-w-[24px] min-h-[24px] inline-flex items-center justify-center rounded bg-transparent border-0 cursor-pointer opacity-70 hover:opacity-100 text-[var(--tv-down-text)]"
                          title="Xóa lời nhắc"
                        >
                          <Trash2 className="w-3 h-3" />
                        </button>
                      </div>
                    ))}

                    <div className="flex items-center justify-between text-[11px] pt-0.5 opacity-85">
                      <label className="flex items-center gap-1 cursor-pointer">
                        <input
                          type="checkbox"
                          checked={Boolean(routine?.prefs.macosNotificationsEnabled ?? true)}
                          onChange={(e) =>
                            void api
                              .companionUpdateRoutinePrefs({
                                macosNotificationsEnabled: e.target.checked,
                              })
                              .then(() => refreshCompanionData(false))
                          }
                        />
                        <span>Thông báo hệ thống</span>
                      </label>
                      <label className="flex items-center gap-1 cursor-pointer">
                        <input
                          type="checkbox"
                          checked={Boolean(routine?.prefs.telegramNotificationsEnabled)}
                          onChange={(e) =>
                            void api
                              .companionUpdateRoutinePrefs({
                                telegramNotificationsEnabled: e.target.checked,
                              })
                              .then(() => refreshCompanionData(false))
                          }
                        />
                        <span>Gửi kèm Telegram cá nhân</span>
                      </label>
                    </div>
                  </div>
                </details>
              </div>
            ))}

          {/* TAB 2: REAL PORTFOLIO SHIELD WITH INTRADAY `% PHIÊN` & `TỔNG %/VND` (`💼 Danh Mục`) */}
          {companionCard === 'portfolio' &&
            (isBlindMasked ? (
              <div
                data-testid="blind-portfolio-spoiler-guard"
                className="p-2.5 rounded text-[11px] leading-relaxed"
                style={{
                  backgroundColor: 'rgba(251, 192, 45, 0.12)',
                  border: '1px solid rgba(180, 83, 9, 0.45)',
                  color: 'var(--tv-warn-text)',
                }}
              >
                🔒{' '}
                <strong>
                  Chế độ Thi Mù Dojo ({replay?.blindDrill?.aliasCode ?? 'MÃ ẨN'}) đang bật:
                </strong>{' '}
                Danh mục tạm ẩn để chống lộ mã &amp; mốc giá cho đến khi bạn bấm{' '}
                <strong>Lật Mở Đề</strong>!
              </div>
            ) : (
              <div className="space-y-2">
                <div
                  className="p-2.5 rounded space-y-1.5"
                  style={{
                    backgroundColor: 'var(--tv-bg-panel)',
                    border: '1px solid var(--tv-border)',
                  }}
                >
                  <div className="flex items-center justify-between gap-2 flex-wrap">
                    <div className="font-bold text-[11.5px] flex items-center gap-1">
                      <ShieldCheck
                        className="w-3.5 h-3.5"
                        style={{ color: 'var(--tv-up-text)' }}
                      />
                      <span>Khiên Danh Mục (Chỉ đọc · 4 Tầng QMV)</span>
                    </div>
                    <div className="flex items-center gap-1">
                      {!replay?.active &&
                        shield?.holdings.some((h) => Boolean(h.candleLagsVnindex)) && (
                          <button
                            type="button"
                            disabled={syncingEod}
                            onClick={() => void syncUniverseEod()}
                            className="min-h-[24px] min-w-[24px] px-2 py-1 rounded text-[11px] font-semibold border cursor-pointer inline-flex items-center gap-1 disabled:opacity-50"
                            style={{
                              backgroundColor:
                                'color-mix(in srgb, var(--tv-warn-text) 16%, transparent)',
                              borderColor: 'var(--tv-warn-text)',
                              color: 'var(--tv-warn-text)',
                            }}
                            title="Một số mã trong danh mục đang trễ nến EOD so với VNINDEX — bấm để đồng bộ ngay"
                          >
                            <RefreshCw className={`w-3 h-3 ${syncingEod ? 'animate-spin' : ''}`} />
                            <span>Sync EOD</span>
                          </button>
                        )}
                      {realPortfolioOverview?.personalScopeUpgradeRequired && (
                        <button
                          type="button"
                          disabled={oauthBusy}
                          onClick={() => void handleUpgradePersonalScopeOauth()}
                          className="min-h-[24px] min-w-[24px] px-2 py-1 rounded text-[11px] font-semibold bg-[#FF9800] text-black border-0 cursor-pointer inline-flex items-center gap-1"
                        >
                          <LogIn className="w-3 h-3" />
                          <span>Cấp quyền personal:read</span>
                        </button>
                      )}
                      <button
                        type="button"
                        disabled={syncingRealPortfolio}
                        onClick={() => void syncRealPortfolioNow(false)}
                        className="min-h-[24px] min-w-[24px] px-2 py-1 rounded text-[11px] font-semibold bg-[#047857] text-white border-0 cursor-pointer inline-flex items-center gap-1 disabled:opacity-50"
                      >
                        <RefreshCw
                          className={`w-3 h-3 ${syncingRealPortfolio ? 'animate-spin' : ''}`}
                        />
                        <span>{syncingRealPortfolio ? 'Đang tải...' : 'Đồng bộ'}</span>
                      </button>
                    </div>
                  </div>

                  {shield?.synced && (
                    <div className="grid grid-cols-2 gap-1.5 pt-1 text-[11px] tabular-nums">
                      <div>
                        <span style={{ color: 'var(--tv-text-secondary)' }}>NAV / Tiền mặt: </span>
                        <strong>{fmtMillionVnd(portfolioAggregates.effNavVnd || shield.navVnd)}</strong> ·{' '}
                        <span>
                          {fmtMillionVnd(shield.cashVnd)} ({shield.cashRatioPct.toFixed(0)}%)
                        </span>
                      </div>
                      <div
                        data-testid="companion-portfolio-day-delta"
                        className="text-right"
                      >
                        <span style={{ color: 'var(--tv-text-secondary)' }}>Δ Hôm nay: </span>
                        <strong
                          style={{
                            color:
                              portfolioAggregates.dayPnlVnd >= 0
                                ? 'var(--tv-up-text)'
                                : 'var(--tv-down-text)',
                          }}
                        >
                          {fmtSignedMillionVnd(portfolioAggregates.dayPnlVnd)} (
                          {portfolioAggregates.dayPnlPct >= 0 ? '+' : ''}
                          {portfolioAggregates.dayPnlPct.toFixed(2)}%)
                        </strong>
                      </div>
                      <div className="col-span-2 flex items-center justify-between pt-0.5 border-t" style={{ borderColor: 'var(--tv-border)' }}>
                        <span style={{ color: 'var(--tv-text-secondary)' }}>
                          Tổng Lãi/Lỗ đang nắm giữ ({shield.holdings.length} mã):
                        </span>
                        <strong
                          style={{
                            color:
                              portfolioAggregates.totalUnrealizedVnd >= 0
                                ? 'var(--tv-up-text)'
                                : 'var(--tv-down-text)',
                          }}
                        >
                          {fmtSignedMillionVnd(portfolioAggregates.totalUnrealizedVnd)} (
                          {portfolioAggregates.totalUnrealizedPct >= 0 ? '+' : ''}
                          {portfolioAggregates.totalUnrealizedPct.toFixed(1)}%)
                        </strong>
                      </div>
                    </div>
                  )}
                </div>

                {!shield?.synced ? (
                  <div
                    className="p-2.5 rounded text-[11px]"
                    style={{ backgroundColor: 'var(--tv-bg-panel)' }}
                  >
                    {companionHydrating
                      ? 'Đang nạp Danh mục từ kho cục bộ...'
                      : (shield?.summaryVi ??
                        'Bấm Đồng bộ để tải Danh mục & toàn bộ lịch sử khớp lệnh 2021–2026 từ Doraemi/Yumeko.')}
                  </div>
                ) : shield.holdings.length === 0 ? (
                  <div
                    className="p-2.5 rounded text-[11px]"
                    style={{ backgroundColor: 'var(--tv-bg-panel)' }}
                  >
                    Đang cầm 100% tiền mặt ({fmtMillionVnd(shield.cashVnd)}) · Đã đồng bộ{' '}
                    {shield.totalTransactions20212026} lệnh 2021–2026.
                  </div>
                ) : (
                  <>
                    {/* Pinned 1-line 4-Tier Action Summary */}
                    <div
                      data-testid="companion-holding-tier-summary"
                      className="flex flex-wrap items-center justify-between gap-1.5 px-2.5 py-1 rounded text-[11px] tabular-nums"
                      style={{
                        backgroundColor: 'var(--tv-bg-elevated)',
                        border: '1px solid var(--tv-border)',
                        color: 'var(--tv-text-secondary)',
                      }}
                    >
                      <span>
                        <strong>{shield.holdings.length} mã:</strong>
                      </span>
                      <span
                        style={{
                          color: holdingTierCounts[1] > 0 ? 'var(--tv-down-text)' : undefined,
                        }}
                      >
                        🔴 T1 Gãy SL: <strong>{holdingTierCounts[1]}</strong>
                      </span>
                      <span
                        style={{
                          color: holdingTierCounts[2] > 0 ? 'var(--tv-warn-text)' : undefined,
                        }}
                      >
                        🟠 T2 Quá trần: <strong>{holdingTierCounts[2]}</strong>
                      </span>
                      <span
                        style={{
                          color: holdingTierCounts[3] > 0 ? 'var(--tv-up-text)' : undefined,
                        }}
                      >
                        🟢 T3 Khóa lãi: <strong>{holdingTierCounts[3]}</strong>
                      </span>
                      <span>
                        🔵 T4 Giữ/T+2.5: <strong>{holdingTierCounts[4]}</strong>
                      </span>
                    </div>

                    {/* Dual-Column Holding Rows: Trong Phiên (% hôm nay · RVol) | Tổng Vị Thế (% · VND · Cách SL) */}
                    <div data-testid="companion-holdings-scroll-region" className="space-y-1.5">
                      {shield.holdings.map((h) => {
                        const tierMeta = resolveHoldingActionTierMeta(h, theme)
                        const hasLockedT2 = (h.lockedT2Qty ?? 0) > 0
                        const eff = resolveEffectiveHoldingLiveMetrics(
                          h,
                          quotesMap[h.canonicalTicker],
                          Boolean(replay?.active),
                          yumekoAsOf,
                        )
                        const {
                          effMarketPriceVnd,
                          dayChangePct: dayPct,
                          rvol20,
                          effUnrealizedPnlVnd,
                          effUnrealizedPnlPct,
                          effDistToSlPct,
                        } = eff
                        const symMistakes = (
                          mistakeCodesBySymbol.get(h.symbol.toUpperCase()) ?? []
                        ).filter((mc) =>
                          effUnrealizedPnlPct <= -1.0
                            ? formatMistakeCodeShort(mc) !== 'M03'
                            : true,
                        )
                        const savedNote = resolveSymbolPlanNote(symbolPlanNotes, h.canonicalTicker)

                        return (
                          <div
                            key={h.symbol}
                            data-testid={`companion-holding-row-${h.symbol}`}
                            title={`${tierMeta.fullLabelVi} — ${h.shieldNoteVi}`}
                            className="w-full p-2 rounded space-y-1"
                            style={{
                              backgroundColor: 'var(--tv-bg-panel)',
                              border: `1px solid ${tierMeta.borderColor}`,
                              color: 'var(--tv-text-primary)',
                            }}
                          >
                            <div className="flex items-center justify-between gap-1.5">
                              <button
                                type="button"
                                onClick={() => {
                                  inspectRealCampaignOnChart(null)
                                  setActiveTicker(h.canonicalTicker, 'pane-0')
                                }}
                                className="min-w-[24px] min-h-[24px] text-left bg-transparent border-0 p-0 cursor-pointer flex-1 flex items-center gap-1.5 flex-wrap"
                                style={{ color: 'var(--tv-text-primary)' }}
                              >
                                <span className="font-bold text-[12px]">{h.symbol}</span>
                                <span
                                  className="text-[11px] px-1.5 py-0 rounded font-semibold"
                                  style={{
                                    backgroundColor: tierMeta.badgeBg,
                                    color: tierMeta.badgeFg,
                                  }}
                                >
                                  {tierMeta.shortBadgeVi}
                                </span>
                                <span className="text-[11px] opacity-80 tabular-nums">
                                  {h.quantity.toLocaleString('en-US')} CP ·{' '}
                                  {h.navWeightPct.toFixed(1)}% NAV
                                </span>
                                {effUnrealizedPnlPct <= -1.0 && (
                                  <span
                                    className="text-[11px] px-1 rounded font-bold"
                                    style={{
                                      backgroundColor: 'rgba(242, 54, 69, 0.16)',
                                      color: 'var(--tv-down-text)',
                                    }}
                                    title="Đang lỗ giá vốn — Tuyệt đối cấm mua bình quân giá xuống [M03]"
                                  >
                                    Khóa M03
                                  </span>
                                )}
                                {symMistakes.slice(0, 2).map((mc) => (
                                  <span
                                    key={mc}
                                    className="text-[11px] px-1 rounded font-semibold"
                                    style={{
                                      backgroundColor:
                                        'color-mix(in srgb, var(--tv-warn-text) 16%, transparent)',
                                      color: 'var(--tv-warn-text)',
                                    }}
                                    title={`Nhắc kỷ luật tiền sử trên ${h.symbol}: ${formatMistakeChipVi(mc)}`}
                                  >
                                    Tránh {formatMistakeCodeShort(mc)}
                                  </span>
                                ))}
                                {savedNote && (
                                  <span
                                    className="text-[11px] px-1 rounded font-semibold"
                                    style={{
                                      backgroundColor: 'rgba(41, 98, 255, 0.14)',
                                      color: 'var(--tv-accent-text)',
                                    }}
                                    title={`Ghi chú kế hoạch: ${savedNote.noteVi || fmtPriceVnd(savedNote.triggerPriceVnd)}`}
                                  >
                                    📌 Kế hoạch
                                  </span>
                                )}
                                {h.candleLagsVnindex && !replay?.active && (
                                  <span
                                    className="text-[11px] px-1 rounded font-semibold"
                                    style={{
                                      backgroundColor:
                                        'color-mix(in srgb, var(--tv-warn-text) 18%, transparent)',
                                      color: 'var(--tv-warn-text)',
                                    }}
                                    title={`Dữ liệu nến đang dừng ở ${formatYmdShortDdMm(h.latestCandleDate)}, trễ so với HOSE:VNINDEX`}
                                  >
                                    ⚠ Nến {formatYmdShortDdMm(h.latestCandleDate)}
                                  </span>
                                )}
                              </button>

                              <button
                                type="button"
                                data-testid={`holding-plan-order-${h.symbol}`}
                                onClick={() => {
                                  inspectRealCampaignOnChart(null)
                                  setActiveTicker(h.canonicalTicker, 'pane-0')
                                  openTradePlanner({
                                    ticker: h.canonicalTicker,
                                    stopLoss:
                                      h.stopLossKeylevelVnd &&
                                      h.stopLossKeylevelVnd > 0 &&
                                      (effMarketPriceVnd <= 0 ||
                                        h.stopLossKeylevelVnd < effMarketPriceVnd)
                                        ? h.stopLossKeylevelVnd
                                        : undefined,
                                  })
                                }}
                                className="min-h-[24px] min-w-[24px] px-2 py-0.5 rounded text-[11px] font-semibold border cursor-pointer inline-flex items-center gap-1 shrink-0"
                                style={{
                                  backgroundColor: 'rgba(41, 98, 255, 0.14)',
                                  borderColor: 'rgba(41, 98, 255, 0.45)',
                                  color: 'var(--tv-accent-text)',
                                }}
                                title={`Lập kế hoạch lệnh & kiểm tra Gác cổng Deja-Vu cho ${h.symbol}`}
                              >
                                <Target className="w-3 h-3 shrink-0" />
                                <span>Lập lệnh</span>
                              </button>
                            </div>

                            {/* Dual Metric Columns: Trong Phiên | Tổng Vị Thế */}
                            <div
                              className="grid grid-cols-2 gap-2 pt-1 border-t text-[11px] tabular-nums"
                              style={{ borderColor: 'color-mix(in srgb, var(--tv-border) 70%, transparent)' }}
                            >
                              <div data-testid={`holding-intraday-col-${h.symbol}`}>
                                <div style={{ color: 'var(--tv-text-secondary)' }}>
                                  Trong phiên:{' '}
                                  <strong style={{ color: 'var(--tv-text-primary)' }}>
                                    {fmtPriceVnd(effMarketPriceVnd)}
                                  </strong>
                                </div>
                                <div className="flex items-center gap-1.5">
                                  <strong
                                    style={{
                                      color:
                                        dayPct === null
                                          ? 'var(--tv-text-secondary)'
                                          : dayPct > 0.01
                                            ? 'var(--tv-up-text)'
                                            : dayPct < -0.01
                                              ? 'var(--tv-down-text)'
                                              : 'var(--tv-warn-text)',
                                    }}
                                  >
                                    {dayPct === null
                                      ? '—% phiên'
                                      : `${dayPct >= 0 ? '+' : ''}${dayPct.toFixed(2)}% phiên`}
                                  </strong>
                                  <span style={{ color: 'var(--tv-text-secondary)' }}>
                                    · RVol {rvol20 !== null ? `${rvol20.toFixed(1)}x` : '—'}
                                  </span>
                                </div>
                              </div>

                              <div
                                data-testid={`holding-total-col-${h.symbol}`}
                                className="text-right"
                              >
                                <div>
                                  <span style={{ color: 'var(--tv-text-secondary)' }}>Tổng: </span>
                                  <strong
                                    style={{
                                      color:
                                        effUnrealizedPnlPct >= 0
                                          ? 'var(--tv-up-text)'
                                          : 'var(--tv-down-text)',
                                    }}
                                  >
                                    {effUnrealizedPnlPct >= 0 ? '+' : ''}
                                    {effUnrealizedPnlPct.toFixed(1)}% (
                                    {fmtSignedMillionVnd(effUnrealizedPnlVnd)})
                                  </strong>
                                </div>
                                <div style={{ color: 'var(--tv-text-secondary)' }}>
                                  Vốn {fmtPriceVnd(h.avgCostVnd)} · Cách SL{' '}
                                  <strong
                                    style={{
                                      color:
                                        effDistToSlPct != null && effDistToSlPct < 2.0
                                          ? 'var(--tv-down-text)'
                                          : 'var(--tv-text-primary)',
                                    }}
                                  >
                                    {effDistToSlPct != null
                                      ? `${effDistToSlPct >= 0 ? '+' : ''}${effDistToSlPct.toFixed(1)}%`
                                      : fmtPriceVnd(h.stopLossKeylevelVnd)}
                                  </strong>
                                </div>
                              </div>
                            </div>

                            {hasLockedT2 && (
                              <div className="text-[11px] tabular-nums" style={{ color: 'var(--tv-text-secondary)' }}>
                                Khả dụng: <strong>{(h.sellableQty ?? 0).toLocaleString('en-US')}</strong>{' '}
                                CP · Chờ T+2.5:{' '}
                                <strong>{(h.lockedT2Qty ?? 0).toLocaleString('en-US')}</strong> CP
                              </div>
                            )}
                          </div>
                        )
                      })}
                    </div>
                  </>
                )}
              </div>
            ))}

          {/* TAB 3: WATCHLIST, ATTENTION SIGNALS & INSTANT QMV OPPORTUNITIES (`🔭 Theo Dõi & Cơ Hội`) */}
          {companionCard === 'opportunities' &&
            (isBlindMasked ? (
              <div
                data-testid="blind-opportunities-spoiler-guard"
                className="p-2.5 rounded text-[11px] leading-relaxed"
                style={{
                  backgroundColor: 'rgba(251, 192, 45, 0.12)',
                  border: '1px solid rgba(180, 83, 9, 0.45)',
                  color: 'var(--tv-warn-text)',
                }}
              >
                🔒{' '}
                <strong>
                  Chế độ Thi Mù Dojo ({replay?.blindDrill?.aliasCode ?? 'MÃ ẨN'}) đang bật:
                </strong>{' '}
                Cảnh báo giá, Watchlist cá nhân &amp; danh sách Cơ hội QMV tạm ẩn 100% để chống lộ
                mã gốc cho đến khi bạn bấm <strong>Lật Mở Đề</strong>!
              </div>
            ) : (
              <div className="space-y-2">
                {/* 3 Instant Sub-Pills: 🔔 Cần Chú Ý · ⭐ Watchlist · 🎯 Cơ Hội QMV */}
                <div className="grid grid-cols-3 gap-1">
                  {(
                    [
                      {
                        key: 'attention' as OpportunitiesSubTab,
                        testId: 'opportunities-subtab-attention',
                        icon: Bell,
                        label: `🔔 Cần Chú Ý (${attentionItems.length})`,
                      },
                      {
                        key: 'watchlist' as OpportunitiesSubTab,
                        testId: 'opportunities-subtab-watchlist',
                        icon: Star,
                        label: '⭐ Watchlist',
                      },
                      {
                        key: 'qmv' as OpportunitiesSubTab,
                        testId: 'opportunities-subtab-qmv',
                        icon: Target,
                        label: `🎯 Cơ Hội QMV${qmvCandidates.length > 0 ? ` (${qmvCandidates.length})` : ''}`,
                      },
                    ] as const
                  ).map((st) => {
                    const active = oppSubTab === st.key
                    return (
                      <button
                        key={st.key}
                        type="button"
                        data-testid={st.testId}
                        aria-pressed={active}
                        onClick={() => setOppSubTab(st.key)}
                        className="py-1.5 px-2 rounded text-[11px] font-bold border cursor-pointer truncate"
                        style={{
                          backgroundColor: active ? 'var(--tv-accent-soft)' : 'var(--tv-bg-panel)',
                          borderColor: active ? 'var(--tv-accent)' : 'var(--tv-border)',
                          color: active ? 'var(--tv-accent-text)' : 'var(--tv-text-primary)',
                        }}
                      >
                        {st.label}
                      </button>
                    )
                  })}
                </div>

                {/* SUB-PILL 1: 🔔 CẦN CHÚ Ý */}
                {oppSubTab === 'attention' && (
                  <div className="space-y-1.5">
                    {attentionItems.length === 0 ? (
                      <div
                        className="p-3 rounded text-[11px] leading-relaxed"
                        style={{
                          backgroundColor: 'var(--tv-bg-panel)',
                          border: '1px solid var(--tv-border)',
                          color: 'var(--tv-text-secondary)',
                        }}
                      >
                        ✅ Hiện không có cảnh báo khẩn nào (không có mã sát Stop-Loss &lt; 2%, không
                        có cảnh báo giá nổ, và chưa có mã ghim kế hoạch tiến vào vùng ±1.5% mốc kích
                        hoạt).
                      </div>
                    ) : (
                      attentionItems.map((item) => (
                        <div
                          key={item.key}
                          className="p-2 rounded flex items-center justify-between gap-2"
                          style={{
                            backgroundColor: 'var(--tv-bg-panel)',
                            border: '1px solid var(--tv-border)',
                          }}
                        >
                          <button
                            type="button"
                            onClick={() => {
                              inspectRealCampaignOnChart(null)
                              setActiveTicker(item.ticker, 'pane-0')
                            }}
                            className="text-left bg-transparent border-0 p-0 cursor-pointer flex-1 min-w-0 space-y-0.5"
                            style={{ color: 'var(--tv-text-primary)' }}
                          >
                            <div className="flex items-center gap-1.5 flex-wrap">
                              <span className="font-bold text-[12px]">{item.symbol}</span>
                              {item.badges.map((b) => (
                                <span
                                  key={b.labelVi}
                                  className="text-[11px] font-bold"
                                  style={{ color: b.color }}
                                >
                                  {b.labelVi}
                                </span>
                              ))}
                            </div>
                            <div
                              className="text-[11px] leading-snug"
                              style={{ color: 'var(--tv-text-secondary)' }}
                            >
                              {item.detailVi}
                            </div>
                          </button>
                          <button
                            type="button"
                            onClick={() => {
                              inspectRealCampaignOnChart(null)
                              setActiveTicker(item.ticker, 'pane-0')
                              openTradePlanner({
                                ticker: item.ticker,
                                stopLoss: item.stopLossVnd,
                              })
                            }}
                            className="min-h-[26px] min-w-[24px] inline-flex items-center px-2 py-1 rounded text-[11px] font-semibold border cursor-pointer shrink-0"
                            style={{
                              backgroundColor: 'rgba(41, 98, 255, 0.14)',
                              borderColor: 'rgba(41, 98, 255, 0.45)',
                              color: 'var(--tv-accent-text)',
                            }}
                          >
                            Lập lệnh
                          </button>
                        </div>
                      ))
                    )}
                  </div>
                )}

                {/* SUB-PILL 2: ⭐ WATCHLIST */}
                {oppSubTab === 'watchlist' && (
                  <div className="space-y-2">
                    <div className="flex items-center gap-1.5">
                      <select
                        aria-label="Chọn danh sách theo dõi Watchlist"
                        value={activeWatchlist?.id ?? ''}
                        onChange={(e) => setActiveWatchlistId(e.target.value)}
                        className="flex-1 px-2 py-1 rounded text-[11px] font-semibold"
                        style={{
                          backgroundColor: 'var(--tv-bg-input)',
                          color: 'var(--tv-text-primary)',
                          border: '1px solid var(--tv-border)',
                        }}
                      >
                        {watchlists.map((w) => (
                          <option key={w.id} value={w.id}>
                            ⭐ {w.name} ({w.tickers.filter((t) => !t.startsWith('###')).length})
                          </option>
                        ))}
                      </select>
                      <button
                        type="button"
                        data-testid="companion-watchlist-refresh-btn"
                        onClick={() => void refreshWatchlistQuotes(true)}
                        className="min-w-[28px] min-h-[28px] px-2 py-1 rounded text-[11px] font-semibold border cursor-pointer inline-flex items-center justify-center gap-1 shrink-0"
                        style={{
                          backgroundColor: 'var(--tv-bg-panel)',
                          borderColor: 'var(--tv-border)',
                          color: 'var(--tv-text-primary)',
                        }}
                        title={
                          dataStatus?.offlineMode
                            ? 'Đang ở chế độ Ngoại tuyến — hãy tắt Ngoại tuyến trên thanh trên cùng để làm mới dữ liệu'
                            : 'Làm mới báo giá Watchlist & Danh mục'
                        }
                        aria-label="Làm mới báo giá Watchlist và Danh mục"
                      >
                        <RefreshCw className="w-3 h-3" />
                      </button>
                    </div>

                    <form onSubmit={(e) => void handleWatchlistQuickAdd(e)} className="flex gap-1">
                      <input
                        type="text"
                        aria-label="Thêm mã cổ phiếu vào Watchlist"
                        value={watchlistAddInput}
                        onChange={(e) => setWatchlistAddInput(e.target.value)}
                        placeholder="Thêm mã vào Watchlist (VD: FPT, HNX:PVS)..."
                        className="flex-1 px-2 py-1 rounded text-[11px]"
                        style={{
                          backgroundColor: 'var(--tv-bg-input)',
                          color: 'var(--tv-text-primary)',
                          border: '1px solid var(--tv-border)',
                        }}
                      />
                      <button
                        type="submit"
                        className="min-h-[26px] min-w-[24px] px-2.5 py-1 rounded text-[11px] font-semibold bg-[#2962FF] text-white border-0 cursor-pointer inline-flex items-center gap-1 shrink-0"
                      >
                        <Plus className="w-3 h-3" />
                        <span>Thêm</span>
                      </button>
                    </form>

                    <div className="space-y-1">
                      {(activeWatchlist?.tickers ?? []).map((tk) => {
                        if (tk.trim().startsWith('###')) {
                          return (
                            <div
                              key={tk}
                              className="px-2 py-1 text-[11px] font-bold uppercase tracking-wide"
                              style={{ color: 'var(--tv-text-secondary)' }}
                            >
                              {tk.replace(/^###\s*/, '')}
                            </div>
                          )
                        }
                        const sym = tk.includes(':') ? tk.split(':')[1] : tk
                        const ex = tk.includes(':') ? tk.split(':')[0] : 'HOSE'
                        const snap = quotesMap[tk]
                        const note = resolveSymbolPlanNote(symbolPlanNotes, tk)
                        const selected = mainPaneTicker.toUpperCase() === tk.toUpperCase()
                        return (
                          <div
                            key={tk}
                            className="px-2.5 py-1.5 rounded flex items-center justify-between gap-2 tabular-nums"
                            style={{
                              backgroundColor: selected
                                ? 'var(--tv-bg-elevated)'
                                : 'var(--tv-bg-panel)',
                              border: selected
                                ? '1px solid var(--tv-accent)'
                                : '1px solid var(--tv-border)',
                            }}
                          >
                            <button
                              type="button"
                              onClick={() => {
                                inspectRealCampaignOnChart(null)
                                setActiveTicker(tk, 'pane-0')
                              }}
                              className="min-w-[24px] min-h-[24px] text-left bg-transparent border-0 p-0 cursor-pointer flex-1 flex items-center justify-between gap-2"
                              style={{ color: 'var(--tv-text-primary)' }}
                            >
                              <span className="inline-flex items-center gap-1.5 min-w-0 truncate">
                                <strong className="text-[11.5px]">{sym}</strong>
                                <span
                                  className="text-[11px] opacity-70"
                                  style={{ color: 'var(--tv-text-secondary)' }}
                                >
                                  {ex}
                                </span>
                                {note && (
                                  <span
                                    className="text-[11px] px-1 rounded font-semibold"
                                    style={{
                                      backgroundColor: 'rgba(41, 98, 255, 0.15)',
                                      color: 'var(--tv-accent-text)',
                                    }}
                                  >
                                    📌 {formatPlanNoteStanceMetaVi(note.stance).shortVi}
                                  </span>
                                )}
                              </span>
                              <span className="inline-flex items-center gap-2 shrink-0">
                                <span className="font-semibold">
                                  {snap?.lastPrice ? formatPlanPriceLabel(snap.lastPrice, tk) : '—'}
                                </span>
                                <strong
                                  style={{
                                    color:
                                      !snap || snap.changePercent === null
                                        ? 'var(--tv-text-secondary)'
                                        : snap.changePercent > 0.01
                                          ? 'var(--tv-up-text)'
                                          : snap.changePercent < -0.01
                                            ? 'var(--tv-down-text)'
                                            : 'var(--tv-warn-text)',
                                  }}
                                >
                                  {snap && snap.changePercent !== null
                                    ? `${snap.changePercent >= 0 ? '+' : ''}${snap.changePercent.toFixed(2)}%`
                                    : '—'}
                                </strong>
                              </span>
                            </button>
                            <button
                              type="button"
                              aria-label={`Gỡ ${sym} khỏi Watchlist`}
                              onClick={() => void removeSymbolFromWatchlist(tk)}
                              className="min-w-[24px] min-h-[24px] inline-flex items-center justify-center rounded bg-transparent border-0 p-0.5 cursor-pointer opacity-60 hover:opacity-100 text-[var(--tv-down-text)]"
                              title={`Gỡ ${sym} khỏi Watchlist`}
                            >
                              <X className="w-3.5 h-3.5" />
                            </button>
                          </div>
                        )
                      })}
                    </div>
                  </div>
                )}

                {/* SUB-PILL 3: 🎯 CƠ HỘI QMV (Warm `< 5ms` PIT_DT1_DT2 Inflow Candidates) */}
                {oppSubTab === 'qmv' && (
                  <div className="space-y-2">
                    <div className="flex items-center justify-between gap-2">
                      <span
                        className="text-[11px] font-semibold"
                        style={{ color: 'var(--tv-text-secondary)' }}
                      >
                        ★ Ứng viên PIT DT1+DT2 · KL20 ≥ 50k · Tầng 1 Tiền Vào
                      </span>
                      <button
                        type="button"
                        onClick={() => {
                          setUiMode('pro')
                          setBottomDockOpen(true)
                          setBottomDockTab('screener')
                        }}
                        className="min-h-[24px] min-w-[24px] px-2 py-0.5 rounded text-[11px] font-semibold border cursor-pointer inline-flex items-center gap-1 shrink-0"
                        style={{
                          backgroundColor: 'var(--tv-bg-panel)',
                          borderColor: 'var(--tv-border)',
                          color: 'var(--tv-accent-text)',
                        }}
                      >
                        <Radar className="w-3 h-3" />
                        <span>Mở Bộ Lọc Đầy Đủ</span>
                      </button>
                    </div>

                    {qmvLoading && qmvCandidates.length === 0 ? (
                      <div
                        className="p-2.5 rounded text-[11px]"
                        style={{ backgroundColor: 'var(--tv-bg-panel)' }}
                      >
                        Đang rà ứng viên tiền vào QMV từ bộ đệm cục bộ...
                      </div>
                    ) : qmvCandidates.length === 0 ? (
                      <div
                        className="p-2.5 rounded text-[11px]"
                        style={{
                          backgroundColor: 'var(--tv-bg-panel)',
                          color: 'var(--tv-text-secondary)',
                        }}
                      >
                        Chưa có mã đạt đồng thời cổng PIT DT1+DT2 &amp; Tầng 1 Native BB ở phiên
                        hiện tại — bấm Mở Bộ Lọc Đầy Đủ để mở rộng phạm vi toàn sàn.
                      </div>
                    ) : (
                      <div className="space-y-1">
                        {qmvCandidates.map((row) => (
                          <div
                            key={row.ticker}
                            className="p-2 rounded flex items-center justify-between gap-2 tabular-nums"
                            style={{
                              backgroundColor: 'var(--tv-bg-panel)',
                              border: '1px solid var(--tv-border)',
                            }}
                          >
                            <button
                              type="button"
                              onClick={() => {
                                inspectRealCampaignOnChart(null)
                                setActiveTicker(row.ticker, 'pane-0')
                              }}
                              className="text-left bg-transparent border-0 p-0 cursor-pointer flex-1 min-w-0 space-y-0.5"
                              style={{ color: 'var(--tv-text-primary)' }}
                            >
                              <div className="flex items-center gap-1.5 flex-wrap">
                                <strong className="text-[12px]">{row.symbol}</strong>
                                {row.moneyTier && (
                                  <span
                                    className="px-1 rounded text-[11px] font-semibold"
                                    style={{
                                      backgroundColor: 'rgba(8, 153, 129, 0.16)',
                                      color: 'var(--tv-up-text)',
                                    }}
                                  >
                                    {row.moneyTier}
                                  </span>
                                )}
                                {row.qmvSectorLabel && (
                                  <span
                                    className="text-[11px] truncate"
                                    style={{ color: 'var(--tv-text-secondary)' }}
                                  >
                                    {row.qmvSectorLabel}
                                  </span>
                                )}
                              </div>
                              <div
                                className="text-[11px]"
                                style={{ color: 'var(--tv-text-secondary)' }}
                              >
                                Giá <strong>{fmtPriceVnd(row.lastClose)}</strong> ·{' '}
                                <strong
                                  style={{
                                    color:
                                      row.changePct >= 0
                                        ? 'var(--tv-up-text)'
                                        : 'var(--tv-down-text)',
                                  }}
                                >
                                  {row.changePct >= 0 ? '+' : ''}
                                  {row.changePct.toFixed(2)}%
                                </strong>{' '}
                                · RVol{' '}
                                <strong>
                                  {row.rvol20 != null ? `${row.rvol20.toFixed(1)}x` : '—'}
                                </strong>
                                {row.nativeBbPriorityScore != null
                                  ? ` · BB ${Math.round(row.nativeBbPriorityScore)}đ`
                                  : ''}
                              </div>
                            </button>
                            <button
                              type="button"
                              onClick={() => {
                                inspectRealCampaignOnChart(null)
                                setActiveTicker(row.ticker, 'pane-0')
                                setCompanionCard('plan')
                              }}
                              className="min-h-[26px] min-w-[24px] inline-flex items-center px-2 py-1 rounded text-[11px] font-semibold border cursor-pointer shrink-0"
                              style={{
                                backgroundColor: 'rgba(41, 98, 255, 0.14)',
                                borderColor: 'rgba(41, 98, 255, 0.45)',
                                color: 'var(--tv-accent-text)',
                              }}
                              title={`Ghim kế hoạch theo dõi cho ${row.symbol}`}
                            >
                              📌 Ghim
                            </button>
                          </div>
                        ))}
                      </div>
                    )}
                  </div>
                )}
              </div>
            ))}
        </div>

        {/* 4. < 10ms Pre-Trade Deja-Vu 1-Line 28px Pill */}
        {!isBlindMasked &&
          pretradeGuard &&
          ((pretradeGuard.matchedSymbolPastLosses?.length ?? 0) > 0 ||
            !pretradeGuard.passedClean) &&
          (() => {
            const loss0 = pretradeGuard.matchedSymbolPastLosses?.[0]
            const warn0 = pretradeGuard.triggeredWarnings[0]
            const quickLossTag = loss0
              ? loss0.status === 'open' && typeof loss0.openUnrealizedReturnPct === 'number'
                ? `Đang ${loss0.openUnrealizedReturnPct >= 0 ? '+' : ''}${loss0.openUnrealizedReturnPct.toFixed(1)}%`
                : `${loss0.realizedReturnPct >= 0 ? '+' : ''}${loss0.realizedReturnPct.toFixed(1)}%`
              : warn0
                ? `[${warn0.shortCode}]`
                : ''
            return (
              <div
                data-testid="companion-pretrade-dejavu-banner"
                className="mx-2 mb-1 rounded text-[11px] shrink-0 overflow-hidden"
                style={{
                  backgroundColor:
                    pretradeGuard.severity === 'HARD_VETO'
                      ? 'rgba(242, 54, 69, 0.14)'
                      : 'rgba(251, 192, 45, 0.12)',
                  border: `1px solid ${
                    pretradeGuard.severity === 'HARD_VETO'
                      ? 'rgba(242, 54, 69, 0.5)'
                      : 'rgba(180, 83, 9, 0.45)'
                  }`,
                }}
              >
                <div className="h-[28px] px-2 flex items-center justify-between gap-1.5 whitespace-nowrap">
                  <span className="min-w-0 flex-1 font-bold truncate">
                    ⚠️ Deja-Vu {pretradeGuard.symbol} · {localizePretradeSeverityVi(pretradeGuard.severity)}
                    {quickLossTag ? ` · ${quickLossTag}` : ''}
                  </span>
                  <div className="flex items-center gap-1 shrink-0">
                    {loss0 && (
                      <button
                        type="button"
                        onClick={() => void handleInspectCompanionPastLoss(loss0)}
                        title="Xem vết xe đổ 2021–2026 trên biểu đồ"
                        className="inline-flex items-center min-w-[24px] min-h-[24px] px-1.5 py-0.5 rounded text-[11px] font-semibold bg-[#2962FF]/15 border-0 cursor-pointer shrink-0 whitespace-nowrap"
                        style={{ color: 'var(--tv-accent-text)' }}
                      >
                        🪞 Vết xe đổ
                      </button>
                    )}
                    <button
                      type="button"
                      data-testid="companion-dejavu-toggle"
                      aria-expanded={dejaVuExpanded}
                      onClick={() => setDejaVuExpanded((v) => !v)}
                      className="inline-flex items-center min-w-[24px] min-h-[24px] px-1.5 py-0.5 rounded text-[11px] font-semibold border bg-transparent cursor-pointer shrink-0"
                      style={{
                        borderColor: 'var(--tv-border)',
                        color: 'var(--tv-text-primary)',
                      }}
                    >
                      {dejaVuExpanded ? '▴ Thu gọn' : '▾ Chi tiết'}
                    </button>
                  </div>
                </div>
                {dejaVuExpanded && (
                  <div
                    className="px-2 pb-2 pt-1 space-y-1 max-h-36 overflow-y-auto tv-scroll"
                    style={{ borderTop: '1px dashed var(--tv-border)' }}
                  >
                    {(pretradeGuard.matchedSymbolPastLosses ?? []).slice(0, 2).map((loss) => {
                      const openSummary = formatMatchedPastLossOpenSummaryVi(loss, fmtMillionVnd)
                      return (
                        <div key={loss.campaignId} className="text-[11px] leading-snug">
                          {openSummary ? (
                            <span>{openSummary}</span>
                          ) : (
                            <>
                              <strong>
                                {loss.entryDate} → {loss.exitDate ?? 'Đang giữ'}:
                              </strong>{' '}
                              <span className="font-semibold" style={{ color: 'var(--tv-down-text)' }}>
                                {fmtMillionVnd(loss.realizedNetPnlVnd)} (
                                {loss.realizedReturnPct.toFixed(1)}%)
                              </span>
                            </>
                          )}
                          {loss.isRoundTripGiveback && (
                            <span>
                              {' '}
                              · 🎢 Bỏ lỡ đỉnh +{fmtMillionVnd(loss.peakUnrealizedPnlVnd)} (+
                              {loss.mfePct.toFixed(1)}%)
                            </span>
                          )}
                        </div>
                      )
                    })}
                    {pretradeGuard.triggeredWarnings.slice(0, 2).map((w) => (
                      <div
                        key={w.shortCode}
                        className="text-[11px] leading-snug"
                        style={{ color: 'var(--tv-text-secondary)' }}
                      >
                        <FormattedAgentMarkdown
                          text={`**[${w.shortCode}]** ${w.warningMessageVi}`}
                        />
                      </div>
                    ))}
                  </div>
                )}
              </div>
            )
          })()}

        {/* 5. Anchored 40px Quick Ask Bar -> Auto-hidden when `sumiAgentOpen === true` so 2 AI chat boxes never appear at once */}
        {!sumiAgentOpen && (
          <form
            data-testid="companion-quick-ask-bar"
            onSubmit={handleQuickAskSubmit}
            className="flex items-center gap-1.5 px-2.5 shrink-0"
            style={{
              height: 40,
              backgroundColor: 'var(--tv-bg-elevated)',
              borderTop: '1px solid var(--tv-border)',
            }}
          >
            <Bot className="w-4 h-4 shrink-0" style={{ color: 'var(--tv-accent-text)' }} />
            <input
              type="text"
              data-testid="companion-quick-ask-input"
              aria-label="Hỏi nhanh Sumi AI"
              value={quickAskInput}
              onChange={(e) => setQuickAskInput(e.target.value)}
              onKeyDown={(e) => {
                if (
                  e.key === 'Enter' &&
                  (e.nativeEvent.isComposing || (e as unknown as { keyCode?: number }).keyCode === 229)
                ) {
                  e.preventDefault()
                }
              }}
              placeholder={
                isBlindMasked
                  ? `💬 Hỏi nhanh Sumi AI về ${mainPaneShortSym} (0% lộ đề)...`
                  : `💬 Hỏi nhanh Sumi AI về @${mainPaneShortSym} hoặc Danh mục...`
              }
              className="flex-1 min-w-0 h-[28px] px-2.5 rounded text-[11.5px]"
              style={{
                backgroundColor: 'var(--tv-bg-input)',
                color: 'var(--tv-text-primary)',
                border: '1px solid var(--tv-border)',
              }}
            />
            {quickAskInput.trim().length > 0 ? (
              <button
                type="submit"
                data-testid="companion-quick-ask-submit"
                className="h-[28px] px-2.5 rounded text-[11px] font-bold bg-[#2962FF] text-white border-0 cursor-pointer inline-flex items-center gap-1 shrink-0"
                title="Gửi câu hỏi và mở Hộp Chat Sumi AI"
              >
                <Send className="w-3 h-3" />
                <span>Gửi</span>
              </button>
            ) : (
              <div className="flex items-center gap-1 shrink-0">
                <button
                  type="button"
                  data-testid="companion-quick-ask-open-chat"
                  onClick={toggleSumiAgentDrawer}
                  className="h-[28px] px-2 rounded text-[11px] font-semibold border cursor-pointer shrink-0 whitespace-nowrap"
                  style={{
                    backgroundColor: sumiAgentOpen ? '#2962FF' : 'rgba(41, 98, 255, 0.14)',
                    borderColor: 'rgba(41, 98, 255, 0.45)',
                    color: sumiAgentOpen ? '#FFFFFF' : 'var(--tv-accent-text)',
                  }}
                  title={`Mở / Thu gọn Hộp Chat Sumi AI (${formatShortcut('J', { mod: true })} · Esc thu gọn)`}
                >
                  {sumiAgentOpen ? 'Thu gọn' : `Chat ${formatShortcut('J', { mod: true })}`}
                </button>
                <button
                  type="button"
                  data-testid="companion-quick-ask-fullscreen-btn"
                  aria-label="Mở Sumi AI Toàn màn hình"
                  onClick={toggleSumiAgentFullscreen}
                  className="tv-icon-btn w-[28px] h-[28px] shrink-0"
                  title={`Mở không gian Chat Sumi AI Toàn màn hình 100% (${formatShortcut('J', { mod: true, shift: true })} / ${formatShortcut('C', { alt: true })})`}
                >
                  <Maximize2 className="w-3.5 h-3.5" />
                </button>
              </div>
            )}
          </form>
        )}
      </div>

      {/* Vertical Splitter between Left Companion Column & Right KLineChart */}
      {!isZenChart && (
        <div
          data-testid="companion-split-v"
          role="separator"
          tabIndex={0}
          aria-orientation="vertical"
          aria-label="Kéo thay đổi độ rộng khung Đồng Hành (Nhấp đúp để khôi phục mặc định)"
          aria-valuemin={320}
          aria-valuemax={maxLeftW}
          aria-valuenow={resolvedLeftW}
          title="Kéo thay đổi độ rộng khung Đồng Hành · Nhấp đúp để khôi phục mặc định"
          className="split-handle-v"
          data-dragging={draggingSplit === 'v'}
          onDoubleClick={resetCompanionLeftWidth}
          onPointerDown={(e) => {
            e.preventDefault()
            try {
              e.currentTarget.setPointerCapture(e.pointerId)
            } catch {
              // ignore synthetic pointer events
            }
            splitDragRef.current = {
              startX: e.clientX,
              startSize: resolvedLeftW,
            }
            setDraggingSplit('v')
          }}
          onPointerMove={(e) => {
            if (draggingSplit !== 'v') return
            const deltaX = e.clientX - splitDragRef.current.startX
            setCompanionLeftWidth(splitDragRef.current.startSize + deltaX)
          }}
          onPointerUp={(e) => {
            if (draggingSplit !== 'v') return
            try {
              e.currentTarget.releasePointerCapture(e.pointerId)
            } catch {
              // ignore
            }
            setDraggingSplit(null)
          }}
          onLostPointerCapture={() => {
            if (draggingSplit === 'v') setDraggingSplit(null)
          }}
          onKeyDown={(e) => {
            if (e.key === 'ArrowLeft') {
              e.preventDefault()
              setCompanionLeftWidth(resolvedLeftW - 24)
            } else if (e.key === 'ArrowRight') {
              e.preventDefault()
              setCompanionLeftWidth(resolvedLeftW + 24)
            } else if (e.key === 'Home') {
              e.preventDefault()
              setCompanionLeftWidth(320)
            } else if (e.key === 'End') {
              e.preventDefault()
              setCompanionLeftWidth(maxLeftW)
            }
          }}
        />
      )}

      {/* RIGHT COLUMN: Clean Single KLineChart Auto-Drawing Sticky Plan Note, Real Avg Cost, Stop-Loss Keylevel & MUA/BÁN Pins */}
      <div className="flex flex-col flex-1 min-w-0 min-h-0 overflow-hidden">
        <div className="flex-1 min-h-0 relative overflow-hidden">
          {isZenChart && (
            <button
              type="button"
              data-testid="companion-zen-restore-pill"
              onClick={toggleZenChartMode}
              className="absolute top-7 left-2 z-30 min-h-[26px] inline-flex items-center gap-1 px-2.5 py-0.5 rounded text-[11px] font-semibold shadow-lg cursor-pointer whitespace-nowrap opacity-60 hover:opacity-100 focus-visible:opacity-100 transition-opacity"
              style={{
                backgroundColor: 'var(--tv-bg-elevated)',
                border: '1px solid #047857',
                color: 'var(--tv-text-primary)',
              }}
              title={`Thoát Zen Chart và mở lại cột Hôm Nay (Esc / ${formatShortcut('Z', { alt: true })} / Shift+F)`}
            >
              <span>📈 Thoát Zen Chart · Esc</span>
            </button>
          )}
          <KLineViewport
            pane={mainPane}
            isActive={true}
            isMultiPane={false}
            gridLayout="1"
            onActivate={() => {}}
          />
        </div>
        {(replay?.active || replaySelectingCut) && (
          <ReplayControlBar dockPosition="bottom-strip" />
        )}
      </div>
    </div>
  )
}
