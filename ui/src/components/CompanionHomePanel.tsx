import React, { useEffect, useRef, useState } from 'react'
import {
  AlertTriangle,
  Bell,
  Briefcase,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  Flame,
  History,
  LogIn,
  Play,
  RefreshCw,
  ShieldCheck,
  Swords,
  Trash2,
} from 'lucide-react'
import * as api from '../api/tauri'
import { KLineViewport } from '../chart/KLineViewport'
import {
  clampCompanionLeftWidth,
  clampCompanionTopCardHeight,
  defaultCompanionLeftWidth,
  useWorkspaceStore,
} from '../store/workspaceStore'
import type {
  CompanionFocusCard,
  MatchedSymbolPastLossDto,
  PreTradeDejaVuGuardVerdictDto,
} from '../types/market'
import { formatShortcut } from '../utils/platform'
import {
  formatMatchedPastLossOpenSummaryVi,
  formatMistakeChipVi,
  formatMistakeCodeShort,
  formatYmdShortDdMm,
  isSyntheticFormulaTicker,
  resolveHoldingActionTierMeta,
} from '../utils/vnMarket'
import { ReplayControlBar } from './ReplayControlBar'
import { FormattedAgentMarkdown, SumiAgentDrawer } from './SumiAgentDrawer'

function fmtMillionVnd(vnd: number | null | undefined): string {
  if (vnd === null || vnd === undefined || !Number.isFinite(vnd)) return '—'
  const m = vnd / 1_000_000
  if (Math.abs(m) >= 1_000) {
    return `${(m / 1_000).toFixed(2)} tỷ`
  }
  return `${m.toFixed(1)} tr`
}

function fmtPriceVnd(vnd: number | null | undefined): string {
  if (vnd === null || vnd === undefined || !Number.isFinite(vnd)) return '—'
  return `${Math.round(vnd).toLocaleString('en-US')}đ`
}

export const CompanionHomePanel: React.FC = () => {
  const panes = useWorkspaceStore((s) => s.panes)
  const replay = useWorkspaceStore((s) => s.replay)
  const replaySelectingCut = useWorkspaceStore((s) => s.replaySelectingCut)
  const companionCard = useWorkspaceStore((s) => s.companionCard)
  const cardExpanded = useWorkspaceStore((s) => s.companionCardExpanded)
  const companionLeftWidth = useWorkspaceStore((s) => s.companionLeftWidth)
  const companionTopCardHeight = useWorkspaceStore((s) => s.companionTopCardHeight)
  const companionPreset = useWorkspaceStore((s) => s.companionPreset)
  const realPortfolioOverview = useWorkspaceStore((s) => s.realPortfolioOverview)
  const personalForensics = useWorkspaceStore((s) => s.personalForensics)
  const companionRoutineStatus = useWorkspaceStore((s) => s.companionRoutineStatus)
  const companionHydrating = useWorkspaceStore((s) => s.companionHydrating)
  const syncStatus = useWorkspaceStore((s) => s.syncStatus)
  const syncingRealPortfolio = useWorkspaceStore((s) => s.syncingRealPortfolio)
  const syncingEod = useWorkspaceStore((s) => s.syncingEod)
  const inspectedRealCampaign = useWorkspaceStore((s) => s.inspectedRealCampaign)
  const yumekoAsOf = useWorkspaceStore((s) => s.yumekoAsOf)
  const theme = useWorkspaceStore((s) => s.theme)

  const setCompanionCard = useWorkspaceStore((s) => s.setCompanionCard)
  const setCardExpanded = useWorkspaceStore((s) => s.setCompanionCardExpanded)
  const setCompanionLeftWidth = useWorkspaceStore((s) => s.setCompanionLeftWidth)
  const resetCompanionLeftWidth = useWorkspaceStore((s) => s.resetCompanionLeftWidth)
  const setCompanionTopCardHeight = useWorkspaceStore((s) => s.setCompanionTopCardHeight)
  const resetCompanionTopCardHeight = useWorkspaceStore((s) => s.resetCompanionTopCardHeight)
  const toggleZenChartMode = useWorkspaceStore((s) => s.toggleZenChartMode)
  const setActiveTicker = useWorkspaceStore((s) => s.setActiveTicker)
  const refreshCompanionData = useWorkspaceStore((s) => s.refreshCompanionData)
  const dismissDueCompanionReminder = useWorkspaceStore((s) => s.dismissDueCompanionReminder)
  const syncRealPortfolioNow = useWorkspaceStore((s) => s.syncRealPortfolioNow)
  const syncUniverseEod = useWorkspaceStore((s) => s.syncUniverseEod)
  const inspectRealCampaignOnChart = useWorkspaceStore((s) => s.inspectRealCampaignOnChart)
  const startRealCampaignDojoReplay = useWorkspaceStore((s) => s.startRealCampaignDojoReplay)
  const pushToast = useWorkspaceStore((s) => s.pushToast)

  const [reminderInput, setReminderInput] = useState<string>('')
  const [oauthBusy, setOauthBusy] = useState<boolean>(false)
  const [mistakeFilter, setMistakeFilter] = useState<string>('ALL')
  const [pretradeGuard, setPretradeGuard] = useState<PreTradeDejaVuGuardVerdictDto | null>(null)
  const [dejaVuExpanded, setDejaVuExpanded] = useState<boolean>(false)
  const [draggingSplit, setDraggingSplit] = useState<'v' | 'h' | null>(null)
  const splitDragRef = useRef<{ startX: number; startY: number; startSize: number }>({
    startX: 0,
    startY: 0,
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
  const leftColH = Math.max(240, viewport.h - 38)
  const maxTopCardH = Math.max(105, Math.min(400, Math.round(leftColH * 0.5)))
  const resolvedTopCardH = clampCompanionTopCardHeight(companionTopCardHeight, leftColH)
  const isZenChart = companionPreset === 'zen_chart'

  const mainPane = panes[0]
  const isBlindMasked = Boolean(
    replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed,
  )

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
    const effAsOf = api.resolveReplayClampedCompanionAsOf(yumekoAsOf, replay)
    const macroOverrides = api.resolvePretradeRoutineMacroOverrides(
      companionRoutineStatus,
      effAsOf,
    )
    let cancelled = false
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
    return () => {
      cancelled = true
    }
  }, [
    mainPane?.ticker,
    isBlindMasked,
    yumekoAsOf,
    replay?.active,
    replay?.cutoffTimestampMs,
    companionRoutineStatus,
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
  const shield = realPortfolioOverview?.shield ?? null
  const fp = personalForensics?.fingerprint ?? null
  const routine = companionRoutineStatus

  const streakDays = routine?.prefs.currentStreakDays ?? 0
  const chk = routine?.checklist ?? null
  const holdingsCount = shield?.holdings.length ?? 0
  const topMistakeShort = fp?.topMistakes[0]?.shortCode ?? 'M02'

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

  const filteredCampaigns = (personalForensics?.campaigns ?? []).filter((c) => {
    if (c.seededFromOpening) return false
    if (mistakeFilter === 'ALL') return true
    if (mistakeFilter === 'MISTAKE_ONLY') return c.mistakeCodes.length > 0
    return c.mistakeCodes.some((mc) => mc.startsWith(mistakeFilter))
  })

  return (
    <div
      data-testid="companion-home-panel"
      className="flex flex-1 min-h-0 overflow-hidden"
      style={{ backgroundColor: 'var(--tv-bg-chart)' }}
    >
      {/* LEFT COLUMN (Resizable 320px..min(780px,66vw)): 3 Compact Habit/Portfolio/Forensics Cards + Always-Open Persistent Sumi Agent */}
      <div
        data-testid="companion-left-column"
        className={isZenChart ? 'hidden' : 'flex flex-col h-full min-h-0 overflow-hidden shrink-0'}
        style={{
          width: resolvedLeftW,
          backgroundColor: 'var(--tv-bg-panel)',
        }}
      >
        {/* 3 Compact Interactive Cards Strip */}
        <div
          role="tablist"
          aria-label="Thẻ đồng hành hàng ngày"
          className="grid grid-cols-3 gap-1.5 p-2 shrink-0"
          style={{ borderBottom: '1px solid var(--tv-border)' }}
        >
          {(
            [
              {
                key: 'checklist' as CompanionFocusCard,
                icon: Flame,
                title: `Checklist (${chk?.completedStepsCount ?? 0}/${chk?.totalRequiredSteps ?? 3})`,
                badge: `🔥 ${streakDays} ngày`,
                accent: 'var(--tv-amber-text)',
              },
              {
                key: 'portfolio' as CompanionFocusCard,
                icon: Briefcase,
                title: `Danh Mục Thật`,
                badge: isBlindMasked
                  ? '🔒 Tạm ẩn khi thi mù'
                  : shield?.synced
                    ? `${holdingsCount} mã · ${fmtMillionVnd(shield.navVnd)}`
                    : 'Chưa đồng bộ',
                accent: 'var(--tv-up)',
              },
              {
                key: 'forensics' as CompanionFocusCard,
                icon: History,
                title: `Gương Sai Lầm`,
                badge: isBlindMasked
                  ? '🔒 Tạm ẩn khi thi mù'
                  : fp && fp.totalEquityCampaigns > 0
                    ? `-${fmtMillionVnd(fp.totalDisciplineLeakVnd)}`
                    : '2021–2026',
                accent: 'var(--tv-down)',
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
                onClick={() => {
                  if (companionCard === c.key) {
                    setCardExpanded(!cardExpanded)
                  } else {
                    setCompanionCard(c.key)
                    setCardExpanded(true)
                  }
                }}
                onKeyDown={(e) => {
                  let nextIdx: number | null = null
                  if (e.key === 'ArrowRight') nextIdx = (idx + 1) % arr.length
                  else if (e.key === 'ArrowLeft') nextIdx = (idx - 1 + arr.length) % arr.length
                  if (nextIdx !== null) {
                    e.preventDefault()
                    const nextKey = arr[nextIdx].key
                    setCompanionCard(nextKey)
                    setCardExpanded(true)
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
                <div className="flex items-center justify-between gap-1 text-[10.5px] font-bold truncate">
                  <span className="inline-flex items-center gap-1 truncate">
                    <Icon className="w-3.5 h-3.5 shrink-0" style={{ color: c.accent }} />
                    <span className="truncate">{c.title}</span>
                  </span>
                  {selected &&
                    (cardExpanded ? (
                      <ChevronUp className="w-3 h-3 opacity-60 shrink-0" />
                    ) : (
                      <ChevronDown className="w-3 h-3 opacity-60 shrink-0" />
                    ))}
                </div>
                <div className="text-[10px] font-semibold mt-0.5 truncate" style={{ color: c.accent }}>
                  {c.badge}
                </div>
              </button>
            )
          })}
        </div>

        {/* Pre-mounted ARIA live region + In-App Due Reminders Banner ([B10.3]) */}
        <div role="status" aria-live="polite" className="shrink-0">
          {!isBlindMasked && (routine?.dueReminders?.length ?? 0) > 0 && (
            <div
              data-testid="companion-due-reminders-banner"
              className="mx-2 mt-2 p-2 rounded space-y-1 text-[10.5px]"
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
                    className="px-1.5 py-0.5 rounded text-[9.5px] font-semibold bg-[#FF9800] text-black border-0 cursor-pointer shrink-0"
                  >
                    Đã xem
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>

        {/* Active Card Expandable Drawer (Single Clean Scroll Region, Resizable via `companion-split-h`) */}
        {cardExpanded && (
          <>
          <div
            id="companion-card-panel"
            role="tabpanel"
            aria-labelledby={`companion-tab-${companionCard}`}
            className="px-3 py-2 space-y-2 overflow-y-auto tv-scroll shrink-0 text-[11px]"
            style={{
              height: resolvedTopCardH,
              backgroundColor: 'var(--tv-bg-chart)',
            }}
          >
            {/* CARD 1: CHECKLIST & STREAK */}
            {companionCard === 'checklist' && (
              <div className="space-y-2">
                <div className="flex items-center justify-between gap-2">
                  <span className="font-bold text-[11px]" style={{ color: 'var(--tv-amber-text)' }}>
                    {routine?.phaseLabelVi ?? 'Nhịp Kỷ Luật Sàn Chứng Khoán Việt Nam'}
                  </span>
                  <span
                    className="text-[10px] px-1.5 py-0.5 rounded bg-[#2962FF]/15 font-semibold"
                    style={{ color: 'var(--tv-accent-text)' }}
                  >
                    9 Bóng: {routine?.nineBallCeilingCode ?? '2/3'}
                  </span>
                </div>

                {/* 3 Morning Steps */}
                <div className="space-y-1">
                  <label className="flex items-center gap-2 cursor-pointer">
                    <input
                      type="checkbox"
                      checked={Boolean(chk?.step1Macro9ballDone)}
                      onChange={() => void handleToggleChecklistStep('step1')}
                    />
                    <span>1. Đã xem trần vốn 9 Quả Bóng ({routine?.nineBallCeilingCode ?? '2/3'})</span>
                  </label>
                  <label className="flex items-center gap-2 cursor-pointer">
                    <input
                      type="checkbox"
                      checked={Boolean(chk?.step2PortfolioSlDone)}
                      onChange={() => void handleToggleChecklistStep('step2')}
                    />
                    <span>2. Đã rà mốc Stop-Loss Keylevel các mã trong Danh mục thật</span>
                  </label>
                  <label className="flex items-center gap-2 cursor-pointer">
                    <input
                      type="checkbox"
                      checked={Boolean(chk?.step3TopMistakePledgeDone)}
                      onChange={() => void handleToggleChecklistStep('step3')}
                    />
                    <span>
                      3. Cam kết hôm nay tránh tật số 1:{' '}
                      <strong className="text-[#F23645]">
                        {chk?.topMistakeCode ?? topMistakeShort}
                      </strong>
                    </span>
                  </label>
                </div>

                {/* 15:10 1-Tap 5-Second Reflection when new fills exist */}
                {(chk?.todayNewFillsCount ?? 0) > 0 && (
                  <div
                    className="p-2 rounded space-y-1.5"
                    style={{
                      backgroundColor: 'rgba(41, 98, 255, 0.1)',
                      border: '1px solid rgba(41, 98, 255, 0.35)',
                    }}
                  >
                    <div className="font-semibold text-[10.5px]">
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
                          className="py-1 px-1.5 rounded text-[10px] font-semibold border cursor-pointer"
                          style={{
                            backgroundColor:
                              chk?.eod5sChoice === opt.code ? '#2962FF' : 'var(--tv-bg-panel)',
                            color: chk?.eod5sChoice === opt.code ? '#FFFFFF' : 'var(--tv-text-primary)',
                            borderColor: 'var(--tv-border)',
                          }}
                        >
                          {opt.label}
                        </button>
                      ))}
                    </div>
                  </div>
                )}

                {/* Targeted 5-Min Dojo Replay Suggestion (masked while Blind Dojo is unrevealed) */}
                {isBlindMasked ? (
                  <div
                    className="p-2 rounded text-[10px]"
                    style={{
                      backgroundColor: 'rgba(251, 192, 45, 0.12)',
                      border: '1px solid rgba(180, 83, 9, 0.4)',
                      color: 'var(--tv-warn-text)',
                    }}
                  >
                    🔒 Đang thi mù Dojo (<strong>{replay?.blindDrill?.aliasCode ?? 'MÃ ẨN'}</strong>) — Gợi ý bài tập &amp; lịch nhắc chứa tên mã tạm ẩn cho đến khi Lật mở đề.
                  </div>
                ) : (
                  <>
                    {chk?.suggestedDojoReplay && (
                      <div
                        className="p-2 rounded flex items-center justify-between gap-2"
                        style={{
                          backgroundColor: 'var(--tv-bg-panel)',
                          border: '1px solid var(--tv-border)',
                        }}
                      >
                        <div className="min-w-0">
                          <div className="font-semibold text-[10.5px] truncate">
                            🥋 Bài tập 5 phút sửa tật {chk.suggestedDojoReplay.mistakeShortCode}
                          </div>
                          <div className="text-[9.5px] opacity-80 truncate">
                            {chk.suggestedDojoReplay.promptVi}
                          </div>
                        </div>
                        <button
                          type="button"
                          onClick={() =>
                            void startRealCampaignDojoReplay(
                              chk.suggestedDojoReplay!.canonicalTicker,
                              chk.suggestedDojoReplay!.entryDate,
                            )
                          }
                          className="px-2 py-1 rounded text-[10px] font-semibold bg-[#2962FF] text-white border-0 cursor-pointer shrink-0 flex items-center gap-1"
                        >
                          <Swords className="w-3 h-3" />
                          <span>Tập ngay</span>
                        </button>
                      </div>
                    )}

                    {/* Natural-Language Reminder Bar */}
                    <form onSubmit={(e) => void handleAddReminder(e)} className="flex items-center gap-1">
                      <input
                        type="text"
                        aria-label="Đặt lịch nhắc tự nhiên"
                        value={reminderInput}
                        onChange={(e) => setReminderInput(e.target.value)}
                        placeholder="Đặt lịch tự nhiên: Sáng mai 08:45 nhắc kiểm tra FPT..."
                        className="flex-1 px-2 py-1 rounded text-[10.5px]"
                        style={{
                          backgroundColor: 'var(--tv-bg-input)',
                          color: 'var(--tv-text-primary)',
                          border: '1px solid var(--tv-border)',
                        }}
                      />
                      <button
                        type="submit"
                        className="px-2 py-1 rounded text-[10px] font-semibold bg-[#047857] text-white border-0 cursor-pointer flex items-center gap-1"
                      >
                        <Bell className="w-3 h-3" />
                        <span>Hẹn</span>
                      </button>
                    </form>

                    {(routine?.pendingReminders ?? []).slice(0, 3).map((rem) => (
                      <div
                        key={rem.reminderId}
                        className="flex items-center justify-between gap-2 text-[10px] px-2 py-1 rounded"
                        style={{ backgroundColor: 'var(--tv-bg-panel)' }}
                      >
                        <span className="truncate">
                          ⏰ <strong>{rem.scheduledAtIct.slice(0, 16).replace('T', ' ')}</strong> · {rem.title}
                        </span>
                        <button
                          type="button"
                          onClick={() =>
                            void api
                              .companionDismissReminder(rem.reminderId)
                              .then(() => refreshCompanionData(false))
                          }
                          className="bg-transparent border-0 cursor-pointer opacity-70 hover:opacity-100 text-[#F23645]"
                          title="Xóa lời nhắc"
                        >
                          <Trash2 className="w-3 h-3" />
                        </button>
                      </div>
                    ))}
                  </>
                )}

                <div className="flex items-center justify-between text-[9.5px] pt-0.5 opacity-85">
                  <label className="flex items-center gap-1 cursor-pointer">
                    <input
                      type="checkbox"
                      checked={Boolean(routine?.prefs.macosNotificationsEnabled ?? true)}
                      onChange={(e) =>
                        void api
                          .companionUpdateRoutinePrefs({ macosNotificationsEnabled: e.target.checked })
                          .then(() => refreshCompanionData(false))
                      }
                    />
                    <span>Thông báo macOS</span>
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
            )}

            {/* CARD 2: REAL PORTFOLIO SHIELD */}
            {companionCard === 'portfolio' && (
              isBlindMasked ? (
                <div
                  data-testid="blind-portfolio-spoiler-guard"
                  className="p-2.5 rounded text-[10.5px] leading-relaxed"
                  style={{
                    backgroundColor: 'rgba(251, 192, 45, 0.12)',
                    border: '1px solid rgba(180, 83, 9, 0.45)',
                    color: 'var(--tv-warn-text)',
                  }}
                >
                  🔒 <strong>Chế độ Thi Mù Dojo ({replay?.blindDrill?.aliasCode ?? 'MÃ ẨN'}) đang bật:</strong> Danh mục thật tạm ẩn để chống lộ mã &amp; mốc giá cho đến khi bạn bấm <strong>Lật mở đề</strong>!
                </div>
              ) : (
                <div className="space-y-2">
                  <div className="flex items-center justify-between gap-2">
                    <div>
                      <div className="font-bold text-[11.5px] flex items-center gap-1">
                        <ShieldCheck className="w-3.5 h-3.5" style={{ color: 'var(--tv-up-text)' }} />
                        <span>Khiên Danh Mục Thật (Read-Only 100% · 4 Tầng QMV)</span>
                      </div>
                      {shield?.synced && (
                        <div className="text-[11px]" style={{ color: 'var(--tv-text-secondary)' }}>
                          NAV: <strong>{fmtMillionVnd(shield.navVnd)}</strong> · Tiền mặt:{' '}
                          <strong>
                            {fmtMillionVnd(shield.cashVnd)} ({shield.cashRatioPct.toFixed(1)}%)
                          </strong>
                        </div>
                      )}
                    </div>
                    <div className="flex items-center gap-1">
                      {!replay?.active &&
                        shield?.holdings.some((h) => Boolean(h.candleLagsVnindex)) && (
                          <button
                            type="button"
                            disabled={syncingEod}
                            onClick={() => void syncUniverseEod()}
                            className="px-2 py-1 rounded text-[11px] font-semibold border cursor-pointer flex items-center gap-1 disabled:opacity-50"
                            style={{
                              backgroundColor: 'color-mix(in srgb, var(--tv-warn-text) 16%, transparent)',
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
                          className="px-2 py-1 rounded text-[11px] font-semibold bg-[#FF9800] text-black border-0 cursor-pointer flex items-center gap-1"
                        >
                          <LogIn className="w-3 h-3" />
                          <span>Cấp quyền personal:read</span>
                        </button>
                      )}
                      <button
                        type="button"
                        disabled={syncingRealPortfolio}
                        onClick={() => void syncRealPortfolioNow(false)}
                        className="px-2 py-1 rounded text-[11px] font-semibold bg-[#047857] text-white border-0 cursor-pointer flex items-center gap-1 disabled:opacity-50"
                      >
                        <RefreshCw className={`w-3 h-3 ${syncingRealPortfolio ? 'animate-spin' : ''}`} />
                        <span>{syncingRealPortfolio ? 'Đang tải...' : 'Đồng bộ'}</span>
                      </button>
                    </div>
                  </div>

                  {!shield?.synced ? (
                    <div className="p-2 rounded text-[11px]" style={{ backgroundColor: 'var(--tv-bg-panel)' }}>
                      {companionHydrating
                        ? 'Đang nạp Danh mục thật từ kho cục bộ...'
                        : (shield?.summaryVi ??
                          'Bấm Đồng bộ để tải Danh mục thật & toàn bộ lịch sử khớp lệnh 2021–2026 từ Doraemi/Yumeko.')}
                    </div>
                  ) : shield.holdings.length === 0 ? (
                    <div className="p-2 rounded text-[11px]" style={{ backgroundColor: 'var(--tv-bg-panel)' }}>
                      Đang cầm 100% tiền mặt ({fmtMillionVnd(shield.cashVnd)}) · Đã đồng bộ{' '}
                      {shield.totalTransactions20212026} lệnh 2021–2026.
                    </div>
                  ) : (
                    <>
                      {/* Pinned 1-line 4-Tier Action Summary */}
                      {(() => {
                        const counts = { 1: 0, 2: 0, 3: 0, 4: 0 }
                        for (const h of shield.holdings) {
                          const meta = resolveHoldingActionTierMeta(h, theme)
                          counts[meta.tierNumber] += 1
                        }
                        return (
                          <div
                            data-testid="companion-holding-tier-summary"
                            className="flex flex-wrap items-center justify-between gap-1.5 px-2 py-1 rounded text-[11px] tabular-nums"
                            style={{
                              backgroundColor: 'var(--tv-bg-elevated)',
                              border: '1px solid var(--tv-border)',
                              color: 'var(--tv-text-secondary)',
                            }}
                          >
                            <span>
                              <strong>{shield.holdings.length} mã:</strong>
                            </span>
                            <span style={{ color: counts[1] > 0 ? 'var(--tv-down-text)' : undefined }}>
                              🔴 T1 Gãy SL: <strong>{counts[1]}</strong>
                            </span>
                            <span style={{ color: counts[2] > 0 ? 'var(--tv-warn-text)' : undefined }}>
                              🟠 T2 Quá trần: <strong>{counts[2]}</strong>
                            </span>
                            <span style={{ color: counts[3] > 0 ? 'var(--tv-up-text)' : undefined }}>
                              🟢 T3 Khóa lãi: <strong>{counts[3]}</strong>
                            </span>
                            <span>
                              🔵 T4 Giữ/T+2.5: <strong>{counts[4]}</strong>
                            </span>
                          </div>
                        )
                      })()}

                      <div
                        data-testid="companion-holdings-scroll-region"
                        className="space-y-1.5"
                      >
                        {shield.holdings.map((h) => {
                          const tierMeta = resolveHoldingActionTierMeta(h, theme)
                          const hasLockedT2 = (h.lockedT2Qty ?? 0) > 0
                          return (
                            <button
                              key={h.symbol}
                              type="button"
                              title={`${tierMeta.fullLabelVi} — ${h.shieldNoteVi}`}
                              onClick={() => {
                                inspectRealCampaignOnChart(null)
                                setActiveTicker(h.canonicalTicker, 'pane-0')
                              }}
                              className="w-full text-left p-2 rounded cursor-pointer flex items-center justify-between gap-2"
                              style={{
                                backgroundColor: 'var(--tv-bg-panel)',
                                border: `1px solid ${tierMeta.borderColor}`,
                                color: 'var(--tv-text-primary)',
                              }}
                            >
                              <div className="min-w-0 space-y-0.5">
                                <div className="font-bold text-[11.5px] flex items-center gap-1.5 flex-wrap">
                                  <span>{h.symbol}</span>
                                  <span
                                    className="text-[11px] px-1.5 py-0 rounded font-semibold"
                                    style={{
                                      backgroundColor: tierMeta.badgeBg,
                                      color: tierMeta.badgeFg,
                                    }}
                                  >
                                    {tierMeta.shortBadgeVi}
                                  </span>
                                  <span className="text-[11px] font-normal opacity-80 tabular-nums">
                                    {h.quantity.toLocaleString('en-US')} CP · {h.navWeightPct.toFixed(1)}% NAV
                                  </span>
                                  {h.candleLagsVnindex && !replay?.active && (
                                    <span
                                      className="text-[11px] px-1 rounded font-semibold"
                                      style={{
                                        backgroundColor: 'color-mix(in srgb, var(--tv-warn-text) 18%, transparent)',
                                        color: 'var(--tv-warn-text)',
                                      }}
                                      title={`Dữ liệu nến đang dừng ở ${formatYmdShortDdMm(h.latestCandleDate)}, trễ so với HOSE:VNINDEX`}
                                    >
                                      ⚠ Nến {formatYmdShortDdMm(h.latestCandleDate)}
                                    </span>
                                  )}
                                </div>
                                <div className="text-[11px] truncate tabular-nums" style={{ color: 'var(--tv-text-secondary)' }}>
                                  Giá vốn: {fmtPriceVnd(h.avgCostVnd)} · SL Keylevel:{' '}
                                  <strong>{fmtPriceVnd(h.stopLossKeylevelVnd)}</strong>
                                  {hasLockedT2 && (
                                    <span>
                                      {' '}
                                      · Khả dụng {(h.sellableQty ?? 0).toLocaleString('en-US')} / Chờ T+2.5{' '}
                                      {(h.lockedT2Qty ?? 0).toLocaleString('en-US')}
                                    </span>
                                  )}
                                </div>
                              </div>
                              <div className="text-right shrink-0 tabular-nums">
                                <div
                                  className="font-bold text-[11.5px]"
                                  style={{ color: h.unrealizedPnlPct >= 0 ? 'var(--tv-up)' : 'var(--tv-down)' }}
                                >
                                  {h.unrealizedPnlPct >= 0 ? '+' : ''}
                                  {h.unrealizedPnlPct.toFixed(1)}%
                                </div>
                                <div className="text-[11px] opacity-85">{fmtMillionVnd(h.unrealizedPnlVnd)}</div>
                              </div>
                            </button>
                          )
                        })}
                      </div>
                    </>
                  )}
                </div>
              )
            )}

            {/* CARD 3: 2021–2026 MISTAKE MIRROR */}
            {companionCard === 'forensics' && (
              isBlindMasked ? (
                <div
                  data-testid="blind-forensics-spoiler-guard"
                  className="p-2.5 rounded text-[10.5px] leading-relaxed"
                  style={{
                    backgroundColor: 'rgba(251, 192, 45, 0.12)',
                    border: '1px solid rgba(180, 83, 9, 0.45)',
                    color: 'var(--tv-warn-text)',
                  }}
                >
                  🔒 <strong>Chế độ Thi Mù Dojo ({replay?.blindDrill?.aliasCode ?? 'MÃ ẨN'}) đang bật:</strong> Gương sai lầm &amp; danh sách chiến dịch 2021–2026 tạm ẩn để bạn không biết mình đang đánh lại mã nào hay ngày nào!
                </div>
              ) : (
                <div className="space-y-2">
                  <div className="flex items-center justify-between gap-2">
                    <div>
                      <div className="font-bold text-[11px] flex items-center gap-1">
                        <AlertTriangle className="w-3.5 h-3.5" style={{ color: 'var(--tv-down-text)' }} />
                        <span>Gương Sai Lầm 2021–2026 (Dual-Plane)</span>
                      </div>
                      {fp && (
                        <div className="text-[10px]" style={{ color: 'var(--tv-text-secondary)' }}>
                          Tuân thủ: <strong>{fp.overallComplianceRatePct.toFixed(1)}%</strong> · Học phí rò rỉ:{' '}
                          <strong style={{ color: 'var(--tv-down-text)' }}>-{fmtMillionVnd(fp.totalDisciplineLeakVnd)}</strong>
                        </div>
                      )}
                    </div>
                    <select
                      aria-label="Lọc nhóm sai lầm"
                      value={mistakeFilter}
                      onChange={(e) => setMistakeFilter(e.target.value)}
                      className="px-1.5 py-0.5 rounded text-[10px]"
                      style={{
                        backgroundColor: 'var(--tv-bg-input)',
                        color: 'var(--tv-text-primary)',
                        border: '1px solid var(--tv-border)',
                      }}
                    >
                      <option value="ALL">Tất cả chiến dịch</option>
                      <option value="MISTAKE_ONLY">Chỉ lệnh phạm quy</option>
                      {(fp?.topMistakes ?? []).map((b) => (
                        <option key={b.shortCode} value={b.shortCode}>
                          {b.shortCode} ({b.campaignCount})
                        </option>
                      ))}
                    </select>
                  </div>

                  {/* Top 3 Mistakes Pills */}
                  {(fp?.topMistakes ?? []).slice(0, 3).map((b) => (
                    <div
                      key={b.shortCode}
                      className="px-2 py-1 rounded text-[10px] flex items-center justify-between gap-2"
                      style={{
                        backgroundColor: 'color-mix(in srgb, var(--tv-down) 9%, transparent)',
                        border: '1px solid color-mix(in srgb, var(--tv-down) 32%, var(--tv-border))',
                      }}
                    >
                      <span className="truncate">
                        <strong>{b.shortCode}:</strong> {b.titleVi} ({b.losingCount}/{b.campaignCount} lệnh thua)
                      </span>
                      <span className="font-bold shrink-0" style={{ color: 'var(--tv-down-text)' }}>
                        -{fmtMillionVnd(b.financialDamageVnd)}
                      </span>
                    </div>
                  ))}

                  {/* Compact 36px/Row Campaign List — Click to Draw MUA THẬT / BÁN THẬT on Chart or Dojo Replay */}
                  <div className="space-y-1">
                    {filteredCampaigns.slice(0, 20).map((c) => {
                      const active = inspectedRealCampaign?.campaignId === c.campaignId
                      const hasOpen3Layer =
                        c.status === 'open' &&
                        (c.totalSellQtyNominal > 0 || (c.openUnrealizedPnlVnd ?? 0) !== 0)
                      return (
                        <div
                          key={c.campaignId}
                          className="min-h-[34px] px-2 py-1 rounded flex items-center justify-between gap-1.5 tabular-nums"
                          style={{
                            backgroundColor: active
                              ? 'color-mix(in srgb, var(--tv-accent) 15%, var(--tv-bg-panel))'
                              : 'var(--tv-bg-panel)',
                            border: active ? '1px solid var(--tv-accent)' : '1px solid var(--tv-border)',
                          }}
                        >
                          <button
                            type="button"
                            onClick={() => inspectRealCampaignOnChart(c)}
                            title={
                              hasOpen3Layer
                                ? `${c.symbol} (${c.entryDate} → Đang giữ) · Đã chốt: ${fmtMillionVnd(c.realizedPartialPnlVnd ?? c.realizedNetPnlVnd)} · Đang cầm: ${fmtMillionVnd(c.openUnrealizedPnlVnd ?? 0)}`
                                : `${c.symbol} (${c.entryDate} → ${c.exitDate ?? 'Đang giữ'})`
                            }
                            className="text-left bg-transparent border-0 p-0 cursor-pointer flex-1 min-w-0 flex items-center justify-between gap-1.5"
                            style={{ color: 'var(--tv-text-primary)' }}
                          >
                            <div className="min-w-0 flex items-center gap-1 truncate">
                              <span className="font-bold text-[11px] shrink-0">{c.symbol}</span>
                              <span className="text-[10.5px] shrink-0" style={{ color: 'var(--tv-text-secondary)' }}>
                                {c.entryDate}→{c.exitDate ? formatYmdShortDdMm(c.exitDate) : 'Mở'}
                              </span>
                              {c.mistakeCodes.slice(0, 3).map((mc) => (
                                <span
                                  key={mc}
                                  title={formatMistakeChipVi(mc)}
                                  className="px-1 py-0 rounded text-[10px] font-semibold shrink-0"
                                  style={{
                                    backgroundColor: 'color-mix(in srgb, var(--tv-down) 16%, transparent)',
                                    color: 'var(--tv-down-text)',
                                  }}
                                >
                                  {formatMistakeCodeShort(mc)}
                                </span>
                              ))}
                              {c.mistakeCodes.length > 3 && (
                                <span
                                  title={c.mistakeCodes.map(formatMistakeChipVi).join(' · ')}
                                  className="px-1 py-0 rounded text-[10px] font-semibold shrink-0"
                                  style={{
                                    backgroundColor: 'color-mix(in srgb, var(--tv-down) 12%, transparent)',
                                    color: 'var(--tv-down-text)',
                                  }}
                                >
                                  +{c.mistakeCodes.length - 3}
                                </span>
                              )}
                              {c.isRoundTripGiveback && (
                                <span
                                  title="🎢 Tàu lượn trả lại đỉnh lãi"
                                  className="px-1 rounded text-[10px] shrink-0"
                                  style={{
                                    backgroundColor: 'color-mix(in srgb, var(--tv-warn-text) 16%, transparent)',
                                    color: 'var(--tv-warn-text)',
                                  }}
                                >
                                  🎢
                                </span>
                              )}
                              {c.isLuckyQuarantineWin && (
                                <span
                                  title="🍀 Ăn may Node 6–7 (Quarantine)"
                                  className="px-1 rounded text-[10px] shrink-0"
                                  style={{
                                    backgroundColor: 'color-mix(in srgb, var(--tv-warn-text) 16%, transparent)',
                                    color: 'var(--tv-warn-text)',
                                  }}
                                >
                                  🍀
                                </span>
                              )}
                              {c.mistakeCodes.length === 0 && !c.isRoundTripGiveback && !c.isLuckyQuarantineWin && (
                                <CheckCircle2 className="w-3 h-3 shrink-0" style={{ color: 'var(--tv-up-text)' }} />
                              )}
                            </div>
                            <span
                              className="text-[11px] font-bold shrink-0 whitespace-nowrap"
                              style={{ color: c.realizedNetPnlVnd >= 0 ? 'var(--tv-up-text)' : 'var(--tv-down-text)' }}
                            >
                              {c.realizedNetPnlVnd >= 0 ? '+' : ''}
                              {fmtMillionVnd(c.realizedNetPnlVnd)} ({c.realizedReturnPct.toFixed(1)}%)
                            </span>
                          </button>
                          <button
                            type="button"
                            onClick={() =>
                              void startRealCampaignDojoReplay(c.canonicalTicker, c.entryDate)
                            }
                            className="h-6 px-1.5 rounded text-[10px] font-semibold bg-[#2962FF] text-white border-0 cursor-pointer shrink-0 flex items-center gap-0.5"
                            title="Đánh lại mù tình huống này trong Phòng Tập Dojo"
                          >
                            <Play className="w-2.5 h-2.5" />
                            <span>🥋 Dojo</span>
                          </button>
                        </div>
                      )
                    })}
                  </div>
                </div>
              )
            )}
          </div>
          <div
            data-testid="companion-split-h"
            role="separator"
            tabIndex={0}
            aria-orientation="horizontal"
            aria-label="Kéo thay đổi chiều cao thẻ trên (Nhấp đúp để khôi phục 185px)"
            aria-valuemin={105}
            aria-valuemax={maxTopCardH}
            aria-valuenow={resolvedTopCardH}
            title="Kéo thay đổi chiều cao thẻ trên · Nhấp đúp để khôi phục 185px"
            className="split-handle-h"
            data-dragging={draggingSplit === 'h'}
            onDoubleClick={resetCompanionTopCardHeight}
            onPointerDown={(e) => {
              e.preventDefault()
              try {
                e.currentTarget.setPointerCapture(e.pointerId)
              } catch {
                // ignore synthetic pointer events
              }
              splitDragRef.current = {
                startX: e.clientX,
                startY: e.clientY,
                startSize: resolvedTopCardH,
              }
              setDraggingSplit('h')
            }}
            onPointerMove={(e) => {
              if (draggingSplit !== 'h') return
              const deltaY = e.clientY - splitDragRef.current.startY
              setCompanionTopCardHeight(splitDragRef.current.startSize + deltaY)
            }}
            onPointerUp={(e) => {
              if (draggingSplit !== 'h') return
              try {
                e.currentTarget.releasePointerCapture(e.pointerId)
              } catch {
                // ignore
              }
              setDraggingSplit(null)
            }}
            onLostPointerCapture={() => {
              if (draggingSplit === 'h') setDraggingSplit(null)
            }}
            onKeyDown={(e) => {
              if (e.key === 'ArrowUp') {
                e.preventDefault()
                setCompanionTopCardHeight(resolvedTopCardH - 20)
              } else if (e.key === 'ArrowDown') {
                e.preventDefault()
                setCompanionTopCardHeight(resolvedTopCardH + 20)
              } else if (e.key === 'Home') {
                e.preventDefault()
                setCompanionTopCardHeight(105)
              } else if (e.key === 'End') {
                e.preventDefault()
                setCompanionTopCardHeight(maxTopCardH)
              }
            }}
          />
          </>
        )}

        {/* < 10ms Pre-Trade Deja-Vu 1-Line 28px Pill (expands on demand, never crowds out chat!) */}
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
                className="mx-2 mt-1 rounded text-[11px] shrink-0 overflow-hidden"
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
                    ⚠️ Deja-Vu {pretradeGuard.symbol} · {pretradeGuard.severity}
                    {quickLossTag ? ` · ${quickLossTag}` : ''}
                  </span>
                  <div className="flex items-center gap-1 shrink-0">
                    {loss0 && (
                      <button
                        type="button"
                        onClick={() => void handleInspectCompanionPastLoss(loss0)}
                        title="Xem vết xe đổ 2021–2026 trên biểu đồ"
                        className="px-1.5 py-0.5 rounded text-[11px] font-semibold bg-[#2962FF]/15 border-0 cursor-pointer shrink-0"
                        style={{ color: 'var(--tv-accent-text)' }}
                      >
                        🪞 Vết xe
                      </button>
                    )}
                    <button
                      type="button"
                      data-testid="companion-dejavu-toggle"
                      aria-expanded={dejaVuExpanded}
                      onClick={() => setDejaVuExpanded((v) => !v)}
                      className="px-1.5 py-0.5 rounded text-[11px] font-semibold border bg-transparent cursor-pointer shrink-0"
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
                              <span className="font-semibold" style={{ color: 'var(--tv-down)' }}>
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

        {/* Persistent Sumi Agent Chat (Fills Remaining Height of Left Column) */}
        <div className="flex-1 min-h-0 overflow-hidden flex flex-col">
          <SumiAgentDrawer embeddedInCompanion={true} />
        </div>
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
              startY: e.clientY,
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

      {/* RIGHT COLUMN: Clean Single KLineChart Auto-Drawing Real Avg Cost, Stop-Loss Keylevel & 2021–2026 MUA/BÁN Pins */}
      <div className="flex flex-col flex-1 min-w-0 min-h-0 overflow-hidden">
        {(replay?.active || replaySelectingCut) && <ReplayControlBar />}
        <div className="flex-1 min-h-0 relative overflow-hidden">
          {isZenChart && (
            <button
              type="button"
              data-testid="companion-zen-restore-pill"
              onClick={toggleZenChartMode}
              className="absolute top-2 left-2.5 z-30 inline-flex items-center gap-1 px-2.5 py-1 rounded text-[11px] font-semibold shadow-lg cursor-pointer"
              style={{
                backgroundColor: 'var(--tv-bg-elevated)',
                border: '1px solid #089981',
                color: 'var(--tv-text-primary)',
              }}
              title={`Mở lại khung Đồng Hành Hàng Ngày (${formatShortcut('Z', { alt: true })})`}
            >
              <span>🧭 Mở khung Đồng Hành ({formatShortcut('Z', { alt: true })})</span>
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
      </div>
    </div>
  )
}
