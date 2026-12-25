import React, { useEffect, useRef, useState } from 'react'
import {
  BookOpen,
  Bot,
  Brain,
  CheckCircle2,
  Lightbulb,
  Maximize2,
  Minimize2,
  Minus,
  Pin,
  RotateCcw,
  Send,
  Settings,
  ShieldAlert,
  XCircle,
} from 'lucide-react'
import * as api from '../api/tauri'
import { drawingSyncBus } from '../chart/drawingSyncBus'
import { DEFAULT_SUMI_AGENT_WIDTH, useWorkspaceStore } from '../store/workspaceStore'
import { SUMI_WORKSTATION_VERSION, formatShortcut } from '../utils/platform'
import type {
  AgentActionChipDto,
  AgentChatTurnResponseDto,
  AgentSkillLabSnapshotDto,
  AutonomousDojoSparringReportDto,
  CompanionActionChipDto,
  CompanionRenderedChatItem,
  BottomDockTab,
  HumanVsAgentArenaReportDto,
  IntervalKey,
  SkillViewDto,
  StrategyPresetSlug,
  SumiAgentStatusDto,
} from '../types/market'

type AgentTabKey = 'copilot' | 'dojo' | 'arena' | 'skills'

let companionChatHydrationEpoch = 0

export function bumpCompanionChatHydrationEpoch(): number {
  companionChatHydrationEpoch += 1
  return companionChatHydrationEpoch
}

export function redactBlindLessonMarkdown(
  markdown: string,
  symbol?: string | null,
): string {
  let out = markdown.replace(/\b(?:HOSE|HNX|UPCOM):[A-Z0-9]{2,12}\b/g, 'MÃ ẨN')
  if (symbol && symbol.trim().length > 0 && !symbol.startsWith('MÃ ẨN')) {
    const escapedFull = symbol.trim().replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
    out = out.replace(new RegExp(escapedFull, 'gi'), 'MÃ ẨN')
    const bare = symbol.split(':').pop()?.trim()
    if (bare && bare.length >= 3) {
      const escapedBare = bare.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
      out = out.replace(new RegExp(`\\b${escapedBare}\\b`, 'g'), 'MÃ ẨN')
    }
  }
  out = out.replace(/\b\d{4}-\d{2}-\d{2}\b/g, '🔒 Ẩn ngày')
  out = out.replace(/\b\d{2}\/\d{2}\/\d{4}\b/g, '🔒 Ẩn ngày')
  return out
}

export function resolveActionChipTargetTicker(
  chip: Pick<AgentActionChipDto, 'ticker'>,
  msgSymbolContext: string | null | undefined,
  activeTicker: string,
  isBlindMasked: boolean,
): string {
  if (isBlindMasked) return activeTicker
  const ctxSym = msgSymbolContext?.trim()
  if (ctxSym && !ctxSym.startsWith('MÃ ẨN')) return ctxSym
  const chipSym = chip.ticker?.trim()
  if (chipSym && !chipSym.startsWith('MÃ ẨN')) return chipSym
  return activeTicker
}

/** XSS-safe, dependency-free Markdown renderer for Sumi Agent replies & SKILL.md previews (`BUG-V32-022`). */
function renderInlineMarkdown(line: string, keyPrefix: string): React.ReactNode[] {
  const nodes: React.ReactNode[] = []
  const tokenRe = /(\*\*([^*]+)\*\*|`([^`]+)`|\*([^*]+)\*)/g
  let lastIndex = 0
  let match: RegExpExecArray | null
  let idx = 0
  while ((match = tokenRe.exec(line)) !== null) {
    if (match.index > lastIndex) {
      nodes.push(line.slice(lastIndex, match.index))
    }
    if (match[2] !== undefined) {
      const bIdx = idx++
      nodes.push(
        <strong key={`${keyPrefix}_b_${bIdx}`} className="font-bold" style={{ color: 'var(--tv-text-primary)' }}>
          {renderInlineMarkdown(match[2], `${keyPrefix}_bn_${bIdx}`)}
        </strong>,
      )
    } else if (match[3] !== undefined) {
      nodes.push(
        <code
          key={`${keyPrefix}_c_${idx++}`}
          className="px-1 py-0.2 rounded text-[11px] font-mono"
          style={{ backgroundColor: 'var(--tv-hover)', color: 'var(--tv-cyan-text)' }}
        >
          {match[3]}
        </code>,
      )
    } else if (match[4] !== undefined) {
      const iIdx = idx++
      nodes.push(
        <em key={`${keyPrefix}_i_${iIdx}`} className="italic opacity-90">
          {renderInlineMarkdown(match[4], `${keyPrefix}_in_${iIdx}`)}
        </em>,
      )
    }
    lastIndex = tokenRe.lastIndex
  }
  if (lastIndex < line.length) {
    nodes.push(line.slice(lastIndex))
  }
  return nodes
}

export const FormattedAgentMarkdown: React.FC<{ text: string }> = ({ text }) => {
  const lines = text.split(/\r?\n/)
  const elements: React.ReactNode[] = []
  let bulletBuffer: string[] = []

  const flushBullets = (idx: number) => {
    if (bulletBuffer.length === 0) return
    elements.push(
      <ul key={`ul_${idx}`} className="list-disc pl-4 my-1 space-y-0.5">
        {bulletBuffer.map((b, bi) => (
          <li key={`li_${idx}_${bi}`} className="leading-snug">
            {renderInlineMarkdown(b, `li_${idx}_${bi}`)}
          </li>
        ))}
      </ul>,
    )
    bulletBuffer = []
  }

  lines.forEach((rawLine, i) => {
    const trimmed = rawLine.trim()
    if (!trimmed) {
      flushBullets(i)
      return
    }
    if (trimmed === '---') {
      flushBullets(i)
      elements.push(<hr key={`hr_${i}`} className="my-1.5 border-0 border-t" style={{ borderColor: 'var(--tv-border)' }} />)
      return
    }
    if (trimmed.startsWith('#### ')) {
      flushBullets(i)
      elements.push(
        <h5 key={`h4_${i}`} className="font-bold text-[11px] mt-1.5 mb-0.5" style={{ color: 'var(--tv-cyan-text)' }}>
          {renderInlineMarkdown(trimmed.slice(5), `h4_${i}`)}
        </h5>,
      )
      return
    }
    if (trimmed.startsWith('### ')) {
      flushBullets(i)
      elements.push(
        <h4 key={`h3_${i}`} className="font-extrabold text-[11.5px] mt-1 mb-0.5">
          {renderInlineMarkdown(trimmed.slice(4), `h3_${i}`)}
        </h4>,
      )
      return
    }
    if (trimmed.startsWith('## ') || trimmed.startsWith('# ')) {
      flushBullets(i)
      const content = trimmed.replace(/^#{1,2}\s+/, '')
      elements.push(
        <h3 key={`h2_${i}`} className="font-extrabold text-[12px] mt-1 mb-0.5">
          {renderInlineMarkdown(content, `h2_${i}`)}
        </h3>,
      )
      return
    }
    if (trimmed.startsWith('> ')) {
      flushBullets(i)
      elements.push(
        <blockquote
          key={`bq_${i}`}
          className="pl-2.5 py-1 my-1 rounded-r text-[11px] leading-snug"
          style={{
            borderLeft: '2.5px solid var(--tv-warn-text)',
            backgroundColor: 'rgba(251, 192, 45, 0.08)',
          }}
        >
          {renderInlineMarkdown(trimmed.slice(2), `bq_${i}`)}
        </blockquote>,
      )
      return
    }
    if (trimmed.startsWith('- ') || trimmed.startsWith('* ')) {
      bulletBuffer.push(trimmed.slice(2))
      return
    }
    flushBullets(i)
    elements.push(
      <p key={`p_${i}`} className="m-0 leading-snug">
        {renderInlineMarkdown(trimmed, `p_${i}`)}
      </p>,
    )
  })
  flushBullets(lines.length)

  return <div className="space-y-1 text-[11px] leading-relaxed">{elements}</div>
}

export const SumiAgentDrawer: React.FC<{
  embeddedInCompanion?: boolean
  labModeSection?: 'arena' | 'ai_skill_lab'
}> = ({ embeddedInCompanion = false, labModeSection }) => {
  const isEmbedded = embeddedInCompanion || Boolean(labModeSection)
  const drawerOpen = useWorkspaceStore((s) => s.sumiAgentOpen)
  const open = isEmbedded || drawerOpen
  const width = useWorkspaceStore((s) => s.sumiAgentWidth)
  const uiMode = useWorkspaceStore((s) => s.uiMode)
  const panes = useWorkspaceStore((s) => s.panes)
  const activeSlotId = useWorkspaceStore((s) => s.activeSlotId)
  const replay = useWorkspaceStore((s) => s.replay)
  const yumekoAsOf = useWorkspaceStore((s) => s.yumekoAsOf)
  const dataStatus = useWorkspaceStore((s) => s.dataStatus)
  const personalForensics = useWorkspaceStore((s) => s.personalForensics)
  const companionMessages = useWorkspaceStore((s) => s.companionChatMessages)
  const chatHydrationNonce = useWorkspaceStore((s) => s.chatHydrationNonce)

  const setSumiAgentOpen = useWorkspaceStore((s) => s.setSumiAgentOpen)
  const setSumiAgentWidth = useWorkspaceStore((s) => s.setSumiAgentWidth)
  const toggleSumiAgentWideReader = useWorkspaceStore((s) => s.toggleSumiAgentWideReader)
  const sumiAgentPreWideWidth = useWorkspaceStore((s) => s.sumiAgentPreWideWidth)
  const companionPreset = useWorkspaceStore((s) => s.companionPreset)
  const toggleCompanionFocusAi = useWorkspaceStore((s) => s.toggleCompanionFocusAi)
  const setUiMode = useWorkspaceStore((s) => s.setUiMode)
  const openLabTool = useWorkspaceStore((s) => s.openLabTool)
  const setActiveTicker = useWorkspaceStore((s) => s.setActiveTicker)
  const setCompanionCard = useWorkspaceStore((s) => s.setCompanionCard)
  const setCompanionMessages = useWorkspaceStore((s) => s.setCompanionChatMessages)
  const setHelpGuideModalOpen = useWorkspaceStore((s) => s.setHelpGuideModalOpen)
  const syncRealPortfolioNow = useWorkspaceStore((s) => s.syncRealPortfolioNow)
  const inspectRealCampaignOnChart = useWorkspaceStore((s) => s.inspectRealCampaignOnChart)
  const startRealCampaignDojoReplay = useWorkspaceStore((s) => s.startRealCampaignDojoReplay)
  const refreshCompanionData = useWorkspaceStore((s) => s.refreshCompanionData)
  const bumpDrawingsVersion = useWorkspaceStore((s) => s.bumpDrawingsVersion)
  const openTradePlanner = useWorkspaceStore((s) => s.openTradePlanner)
  const setBacktestOverlay = useWorkspaceStore((s) => s.setBacktestOverlay)
  const setAgentBacktestSync = useWorkspaceStore((s) => s.setAgentBacktestSync)
  const setBottomDockOpen = useWorkspaceStore((s) => s.setBottomDockOpen)
  const setBottomDockTab = useWorkspaceStore((s) => s.setBottomDockTab)
  const pendingAgentQuickPrompt = useWorkspaceStore((s) => s.pendingAgentQuickPrompt)
  const consumePendingAgentQuickPrompt = useWorkspaceStore((s) => s.consumePendingAgentQuickPrompt)
  const pushToast = useWorkspaceStore((s) => s.pushToast)

  const activePane =
    (uiMode !== 'pro' ? panes[0] : panes.find((p) => p.slotId === activeSlotId)) ?? panes[0]
  const isBlindMasked = Boolean(
    replay?.active && replay.blindDrill?.enabled && !replay.blindDrill.revealed,
  )
  const displayTicker = isBlindMasked
    ? (replay?.blindDrill?.aliasCode ?? 'MÃ ẨN')
    : activePane.ticker

  const [tab, setTab] = useState<AgentTabKey>(() =>
    labModeSection === 'arena' ? 'arena' : labModeSection === 'ai_skill_lab' ? 'skills' : 'copilot',
  )
  const effectiveTab: AgentTabKey =
    labModeSection === 'arena'
      ? 'arena'
      : labModeSection === 'ai_skill_lab'
        ? tab === 'dojo'
          ? 'dojo'
          : 'skills'
        : 'copilot'
  const [status, setStatus] = useState<SumiAgentStatusDto | null>(null)
  const [selectedModel, setSelectedModel] = useState<string>('gemini-4-neon')
  const [thoughtLevel, setThoughtLevel] = useState<string>('high')
  const [preferLiveAcp, setPreferLiveAcp] = useState<boolean>(true)
  const userToggledAcpRef = useRef<boolean>(false)

  const [promptInput, setPromptInput] = useState<string>('')
  const [chatBusy, setChatBusy] = useState<boolean>(false)
  const [activeTurnBlind, setActiveTurnBlind] = useState<boolean | null>(null)
  const [liveStreamText, setLiveStreamText] = useState<string>('')
  const [liveStreamThought, setLiveStreamThought] = useState<string>('')
  const [liveStreamTools, setLiveStreamTools] = useState<string[]>([])
  const chatBusyRef = useRef<boolean>(false)
  const activeTurnBlindRef = useRef<boolean | null>(null)
  const activeTurnSessionKeyRef = useRef<string | null>(null)
  const sendPromptRef = useRef<((customText?: string) => Promise<void>) | null>(null)
  const [blindMessages, setBlindMessages] = useState<CompanionRenderedChatItem[]>([])
  const messages = isBlindMasked ? blindMessages : companionMessages
  const messagesEndRef = useRef<HTMLDivElement | null>(null)
  const textareaRef = useRef<HTMLTextAreaElement | null>(null)
  const runtimePopoverWrapRef = useRef<HTMLDivElement | null>(null)
  const [runtimePopoverOpen, setRuntimePopoverOpen] = useState<boolean>(false)
  const runtimePopoverOpenRef = useRef<boolean>(false)
  runtimePopoverOpenRef.current = runtimePopoverOpen
  const [showQuickPrompts, setShowQuickPrompts] = useState<boolean>(false)
  const [draggingDrawerEdge, setDraggingDrawerEdge] = useState<boolean>(false)
  const drawerDragRef = useRef<{ startX: number; startWidth: number }>({
    startX: 0,
    startWidth: DEFAULT_SUMI_AGENT_WIDTH,
  })

  // Dojo Sparring state (M7)
  const [dojoTheme, setDojoTheme] = useState<string>('unified_tam_hop_123bo')
  const [dojoCount, setDojoCount] = useState<number>(5)
  const [dojoBusy, setDojoBusy] = useState<boolean>(false)
  const [dojoReport, setDojoReport] = useState<AutonomousDojoSparringReportDto | null>(null)

  // Arena Duel state (M7 + v3.4.0 Real History 2021–2026)
  const [arenaUseJournal, setArenaUseJournal] = useState<boolean>(false)
  const [arenaUseRealHistory, setArenaUseRealHistory] = useState<boolean>(true)
  const [userPlaybook, setUserPlaybook] = useState<string>('S4')
  const [agentPlaybook, setAgentPlaybook] = useState<string>('SUMI_V4')
  const [arenaBusy, setArenaBusy] = useState<boolean>(false)
  const [arenaReport, setArenaReport] = useState<HumanVsAgentArenaReportDto | null>(null)

  // WFO Skill Lab state (M6 & M7)
  const [skillSnap, setSkillSnap] = useState<AgentSkillLabSnapshotDto | null>(null)
  const [viewingSkill, setViewingSkill] = useState<SkillViewDto | null>(null)
  const [newSkillSlug, setNewSkillSlug] = useState<string>('learned-sumi-v4-tight-retest')
  const [newSkillPlaybook, setNewSkillPlaybook] = useState<string>('SUMI_V4')
  const [newSkillMd, setNewSkillMd] = useState<string>(
    '---\ndescription: Tinh chỉnh lọc M3 Retest Flip-Zone Tiết Cung cho Sumi v4\n---\n# Quy tắc Thực nghiệm Sumi v4\nƯu tiên giải ngân 1 Full Slot (12.5% NAV) tại M3 Retest Flip-Zone khi VPA Tiết cung và đặt Stop-Loss cứng dưới đáy Flip-Zone.',
  )
  const [skillBusy, setSkillBusy] = useState<boolean>(false)

  const isOfflineNow = Boolean(dataStatus?.offlineMode ?? status?.offlineMode)

  const blindAliasKey = isBlindMasked ? (replay?.blindDrill?.aliasCode ?? 'BLIND') : null

  useEffect(() => {
    if (blindAliasKey) {
      setBlindMessages([])
    }
  }, [blindAliasKey])

  useEffect(() => {
    if (!open || isBlindMasked) return
    let cancelled = false
    const reqEpoch = companionChatHydrationEpoch
    void api
      .agentListCompanionChat(120)
      .then((rows) => {
        if (cancelled || !rows || reqEpoch !== companionChatHydrationEpoch) return
        setCompanionMessages((prev) => {
          if (rows.length === 0) {
            return prev.filter((m) => m.id.startsWith('pending_'))
          }
          const prevById = new Map(prev.map((m) => [m.id, m]))
          const hydrated: CompanionRenderedChatItem[] = rows.map((r) => {
            const existing = prevById.get(r.messageId)
            return {
              id: r.messageId,
              role: r.role === 'user' ? 'user' : 'agent',
              text: r.contentMarkdown,
              symbolContext: r.symbolContext ?? existing?.symbolContext ?? null,
              meta:
                r.role === 'user'
                  ? undefined
                  : {
                      runtimeMode: r.engineSource,
                      modelUsed: existing?.meta?.modelUsed ?? 'sumi-companion-v3.4',
                      steeringFiles: r.referencedSkills,
                      actionChips:
                        r.agentActionChips && r.agentActionChips.length > 0
                          ? r.agentActionChips
                          : (existing?.meta?.actionChips ?? []),
                      companionChips:
                        r.actionChips && r.actionChips.length > 0
                          ? r.actionChips
                          : (existing?.meta?.companionChips ?? []),
                      acpErrorNote: existing?.meta?.acpErrorNote ?? null,
                    },
            }
          })
          const hydratedIds = new Set(hydrated.map((m) => m.id))
          const pendingExtras = prev.filter(
            (m) => !hydratedIds.has(m.id) && m.id.startsWith('pending_'),
          )
          return [...hydrated, ...pendingExtras]
        })
      })
      .catch(() => {})
    return () => {
      cancelled = true
    }
  }, [open, isBlindMasked, uiMode, chatHydrationNonce, setCompanionMessages])

  useEffect(() => {
    if (!open) return
    void api
      .agentGetStatus()
      .then((st) => {
        setStatus(st)
        if (st.catalog.currentModel) setSelectedModel(st.catalog.currentModel)
        if (st.catalog.currentThoughtLevel) setThoughtLevel(st.catalog.currentThoughtLevel)
        if (!userToggledAcpRef.current) {
          setPreferLiveAcp(st.agyProbe.status === 'available' && !st.offlineMode && !dataStatus?.offlineMode)
        }
      })
      .catch(() => {})
  }, [open, isBlindMasked, dataStatus?.offlineMode])

  useEffect(() => {
    chatBusyRef.current = chatBusy
  }, [chatBusy])

  useEffect(() => {
    if (activeTurnBlindRef.current !== null && activeTurnBlindRef.current !== isBlindMasked) {
      setLiveStreamText('')
      setLiveStreamThought('')
      setLiveStreamTools([])
    }
    if (!open) return
    let active = true
    let cleanup: (() => void) | null = null
    void api
      .listenSumiAgentStream((ev) => {
        if (!active || !chatBusyRef.current) return
        if (activeTurnBlindRef.current !== isBlindMasked) return
        if (isBlindMasked && !ev.sessionKey.startsWith('blind:')) return
        if (!isBlindMasked && ev.sessionKey.startsWith('blind:')) return
        if (ev.kind === 'message_chunk' && ev.text) {
          setLiveStreamText((prev) => prev + ev.text)
        } else if (ev.kind === 'thought' && ev.text) {
          setLiveStreamThought((prev) => (prev + ev.text).slice(-320))
        } else if (ev.kind === 'tool_call') {
          const tname = (ev.toolName ?? ev.text).trim()
          if (tname) {
            setLiveStreamTools((prev) => (prev.includes(tname) ? prev : [...prev, tname]))
          }
        }
      })
      .then((unlisten) => {
        if (active) {
          cleanup = unlisten
        } else {
          unlisten()
        }
      })
      .catch(() => {})
    return () => {
      active = false
      if (cleanup) cleanup()
    }
  }, [open, isBlindMasked])

  useEffect(() => {
    if (!open) return
    const onKeyDown = (ev: KeyboardEvent) => {
      if (ev.key !== 'Escape' || ev.defaultPrevented) return
      if (runtimePopoverOpenRef.current) return
      if (typeof document !== 'undefined' && document.querySelector('dialog[open]')) return
      const st = useWorkspaceStore.getState()
      if (
        st.symbolSearchOpen ||
        st.commandPaletteOpen ||
        st.helpGuideModalOpen ||
        st.indicatorsModalOpen ||
        st.editingIndicator ||
        st.tradePlannerOpen ||
        st.debriefModalOpen ||
        (!chatBusy && (Boolean(st.activeDrawingTool) || st.replaySelectingCut))
      ) {
        return
      }
      if (chatBusy) {
        ev.preventDefault()
        ev.stopPropagation()
        void api.agentCancelChatTurn(activeTurnSessionKeyRef.current)
        return
      }
      if (!isEmbedded && drawerOpen) {
        ev.preventDefault()
        ev.stopPropagation()
        setSumiAgentOpen(false)
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [open, chatBusy, isEmbedded, drawerOpen, setSumiAgentOpen])

  useEffect(() => {
    if (!open || (messages.length === 0 && !liveStreamText)) return
    window.requestAnimationFrame(() => {
      messagesEndRef.current?.scrollIntoView({ behavior: 'smooth', block: 'end' })
    })
  }, [open, messages.length, liveStreamText])

  useEffect(() => {
    if (!open || effectiveTab !== 'skills') return
    void api
      .agentListSkillsAndProposals()
      .then(setSkillSnap)
      .catch(() => {})
  }, [open, effectiveTab, isBlindMasked, chatHydrationNonce])

  const [compactSlideOver, setCompactSlideOver] = useState<boolean>(() => {
    if (isEmbedded || typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
      return false
    }
    return window.matchMedia('(max-width: 1799px)').matches
  })

  useEffect(() => {
    if (isEmbedded || typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
      setCompactSlideOver(false)
      return
    }
    const mql = window.matchMedia('(max-width: 1799px)')
    const onChange = (ev: MediaQueryListEvent) => setCompactSlideOver(ev.matches)
    setCompactSlideOver(mql.matches)
    mql.addEventListener('change', onChange)
    return () => mql.removeEventListener('change', onChange)
  }, [isEmbedded])

  useEffect(() => {
    if (!runtimePopoverOpen) return
    const onPointerDown = (e: PointerEvent) => {
      if (
        runtimePopoverWrapRef.current &&
        !runtimePopoverWrapRef.current.contains(e.target as Node)
      ) {
        setRuntimePopoverOpen(false)
      }
    }
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault()
        e.stopPropagation()
        e.stopImmediatePropagation()
        setRuntimePopoverOpen(false)
      }
    }
    document.addEventListener('pointerdown', onPointerDown)
    document.addEventListener('keydown', onKeyDown, true)
    return () => {
      document.removeEventListener('pointerdown', onPointerDown)
      document.removeEventListener('keydown', onKeyDown, true)
    }
  }, [runtimePopoverOpen])

  useEffect(() => {
    const el = textareaRef.current
    if (!el) return
    el.style.height = 'auto'
    const nextH = promptInput ? Math.min(96, Math.max(30, el.scrollHeight)) : 30
    el.style.height = `${nextH}px`
  }, [promptInput, open, tab])

  useEffect(() => {
    if (!open || isEmbedded) return
    if (pendingAgentQuickPrompt) {
      const queued = consumePendingAgentQuickPrompt()
      if (queued?.prompt) {
        window.requestAnimationFrame(() => {
          void sendPromptRef.current?.(queued.prompt)
        })
      }
      return
    }
    window.requestAnimationFrame(() => {
      textareaRef.current?.focus()
    })
  }, [open, isEmbedded, pendingAgentQuickPrompt, consumePendingAgentQuickPrompt])

  if (!open) return null

  const sendPrompt = async (customText?: string) => {
    const q = (customText ?? promptInput).trim()
    if (!q || chatBusy) return
    if (!customText) setPromptInput('')
    setShowQuickPrompts(false)

    const sendInBlind = isBlindMasked
    const appendMsg = sendInBlind ? setBlindMessages : setCompanionMessages
    const tempUserId = `pending_u_${Date.now()}_${Math.random().toString(36).slice(2, 6)}`
    const userMsg: CompanionRenderedChatItem = {
      id: tempUserId,
      role: 'user',
      text: q,
      symbolContext: sendInBlind ? null : activePane.ticker,
    }
    appendMsg((prev) => [...prev, userMsg])
    setLiveStreamText('')
    setLiveStreamThought('')
    setLiveStreamTools([])
    activeTurnBlindRef.current = sendInBlind
    activeTurnSessionKeyRef.current = sendInBlind ? null : 'copilot:daily_companion'
    setActiveTurnBlind(sendInBlind)
    chatBusyRef.current = true
    setChatBusy(true)

    try {
      const res: AgentChatTurnResponseDto = await api.agentChatTurn({
        prompt: q,
        ticker: activePane.ticker,
        interval: activePane.interval,
        asOfDate: sendInBlind ? null : yumekoAsOf,
        model: selectedModel,
        thoughtLevel,
        preferLiveAcp,
      })
      const resolvedSymbolCtx = sendInBlind
        ? null
        : (res.symbolContext?.trim() || activePane.ticker)
      const finalUserId = res.userMessageId ?? tempUserId
      const finalAssistantId = res.assistantMessageId ?? `a_${Date.now()}`
      const assistantItem: CompanionRenderedChatItem = {
        id: finalAssistantId,
        role: 'agent',
        text: res.replyMarkdown,
        symbolContext: resolvedSymbolCtx,
        meta: {
          runtimeMode: res.runtimeMode,
          modelUsed: res.modelUsed,
          steeringFiles: res.steeringFiles,
          actionChips: res.actionChips,
          companionChips: res.companionChips ?? [],
          acpErrorNote: res.acpErrorNote,
        },
      }
      appendMsg((prev) => {
        const updated = prev
          .filter((m) => m.id !== finalAssistantId && (m.id === tempUserId || m.id !== finalUserId))
          .map((m) =>
            m.id === tempUserId
              ? { ...m, id: finalUserId, symbolContext: resolvedSymbolCtx }
              : m,
          )
        return [...updated, assistantItem]
      })
      if (res.intentCode === 'routine_and_reminder') {
        void refreshCompanionData(false)
      }
    } catch (err) {
      pushToast('error', `Lỗi Sumi Agent: ${String(err)}`)
    } finally {
      chatBusyRef.current = false
      activeTurnBlindRef.current = null
      activeTurnSessionKeyRef.current = null
      setActiveTurnBlind(null)
      setChatBusy(false)
      setLiveStreamText('')
      setLiveStreamThought('')
      setLiveStreamTools([])
    }
  }
  sendPromptRef.current = sendPrompt

  const cancelActiveTurn = () => {
    if (!chatBusy) return
    void api.agentCancelChatTurn(activeTurnSessionKeyRef.current)
  }

  const handleCompanionChip = (chip: CompanionActionChipDto) => {
    switch (chip.actionKind) {
      case 'open_guide_f1':
        setHelpGuideModalOpen(true, chip.target ?? 'guide_01')
        break
      case 'focus_companion_card':
        if (chip.target === 'forensics') {
          setUiMode('pro')
          setBottomDockOpen(true)
          setBottomDockTab('real_portfolio')
          break
        }
        setUiMode('companion')
        if (chip.target === 'plan' || chip.target === 'checklist') {
          setCompanionCard('plan')
        } else if (chip.target === 'portfolio') {
          setCompanionCard('portfolio')
        } else if (chip.target === 'opportunities' || chip.target === 'discipline') {
          setCompanionCard('opportunities')
        }
        break
      case 'open_campaign_on_chart': {
        if (isBlindMasked) return
        const found = personalForensics?.campaigns.find((c) => c.campaignId === chip.target)
        if (found) {
          inspectRealCampaignOnChart(found)
        }
        break
      }
      case 'start_dojo_replay': {
        if (chip.target && chip.target.includes('|')) {
          const [tk, dt] = chip.target.split('|')
          openLabTool('dojo_t2')
          void startRealCampaignDojoReplay(tk, dt)
        }
        break
      }
      case 'switch_ui_mode':
        setUiMode(chip.target === 'pro' ? 'pro' : chip.target === 'lab' ? 'lab' : 'companion')
        break
      case 'open_trade_planner': {
        const targetTk = chip.target?.trim()
        if (!isBlindMasked && targetTk && targetTk !== activePane.ticker) {
          setActiveTicker(targetTk, uiMode === 'companion' ? 'pane-0' : activePane.slotId)
        }
        openTradePlanner(targetTk ? { ticker: targetTk } : undefined)
        break
      }
      case 'sync_real_portfolio':
        void syncRealPortfolioNow(false)
        break
      case 'open_dock_tab':
        if (chip.target) {
          setBottomDockTab(chip.target as BottomDockTab)
          if (
            chip.target === 'real_portfolio' ||
            chip.target === 'screener' ||
            chip.target === 'breadth' ||
            (chip.target === 'paper' && replay?.active)
          ) {
            setUiMode('pro')
            setBottomDockOpen(true)
          }
        } else {
          setUiMode('pro')
          setBottomDockOpen(true)
        }
        break
      default:
        break
    }
  }

  const handleActionChip = async (chip: AgentActionChipDto, msgSymbolContext?: string | null) => {
    const targetTicker = resolveActionChipTargetTicker(
      chip,
      msgSymbolContext,
      activePane.ticker,
      isBlindMasked,
    )
    const targetSlotId = uiMode === 'companion' ? 'pane-0' : activePane.slotId
    const targetInterval = (chip.interval || activePane.interval) as IntervalKey
    const nowTs = replay?.cutoffBar?.timestamp ?? Date.now()

    if (chip.kind === 'draw_setup_on_chart') {
      try {
        const isDefensiveVeto = chip.side === 'STAND_ASIDE' || chip.playbookId === 'DEFENSE_S8'
        const savedRecords = []
        if (chip.medioKeylevel != null) {
          const recKl = {
            id: `agent_kl_${Date.now()}`,
            ticker: targetTicker,
            name: 'horizontalRayLine',
            paneId: 'candle_pane',
            groupId: 'sumi_agent_setup',
            points: [{ timestamp: nowTs - 86_400_000 * 15, value: chip.medioKeylevel }],
            styles: { line: { color: '#FBC02D', size: 2, style: 'dashed' } },
            extendData: `Medio Keylevel (${chip.playbookId})`,
            lock: false,
            visible: true,
            mode: 'normal',
            updatedAtMs: Date.now(),
          }
          await api.upsertDrawing(recKl)
          savedRecords.push(recKl)
        }

        if (chip.nukidaTouchLine != null) {
          const recTouch = {
            id: `agent_123bo_${Date.now() + 1}`,
            ticker: targetTicker,
            name: 'segment',
            paneId: 'candle_pane',
            groupId: 'sumi_agent_setup',
            points: [
              { timestamp: nowTs - 86_400_000 * 8, value: chip.nukidaTouchLine },
              { timestamp: nowTs + 86_400_000 * 5, value: chip.nukidaTouchLine },
            ],
            styles: { line: { color: '#2962FF', size: 2 } },
            extendData: 'Đường chạm 123BO Nukida',
            lock: false,
            visible: true,
            mode: 'normal',
            updatedAtMs: Date.now(),
          }
          await api.upsertDrawing(recTouch)
          savedRecords.push(recTouch)
        }

        if (isDefensiveVeto) {
          const recDefStop = {
            id: `agent_def_sl_${Date.now() + 2}`,
            ticker: targetTicker,
            name: 'horizontalRayLine',
            paneId: 'candle_pane',
            groupId: 'sumi_agent_setup',
            points: [{ timestamp: nowTs - 86_400_000 * 15, value: chip.stopLoss }],
            styles: { line: { color: '#F23645', size: 2, style: 'dashed' } },
            extendData: 'Đáy Hỗ Trợ Phòng Thủ (Cắt dứt khoát nếu thủng)',
            lock: false,
            visible: true,
            mode: 'normal',
            updatedAtMs: Date.now(),
          }
          await api.upsertDrawing(recDefStop)
          savedRecords.push(recDefStop)
        } else {
          const rrOverlayName = chip.side === 'SHORT' ? 'shortPosition' : 'longPosition'
          const recRr = {
            id: `agent_rr_${Date.now() + 2}`,
            ticker: targetTicker,
            name: rrOverlayName,
            paneId: 'candle_pane',
            groupId: 'sumi_agent_setup',
            points: [
              { timestamp: nowTs, value: chip.entryPrice },
              { timestamp: nowTs + 86_400_000 * 8, value: chip.stopLoss },
              { timestamp: nowTs + 86_400_000 * 12, value: chip.targetTp1 },
            ],
            styles: null,
            extendData: `Sumi Agent ${chip.playbookId}`,
            lock: false,
            visible: true,
            mode: 'normal',
            updatedAtMs: Date.now(),
          }
          await api.upsertDrawing(recRr)
          savedRecords.push(recRr)
        }

        if (!isBlindMasked && targetTicker !== activePane.ticker) {
          setActiveTicker(targetTicker, targetSlotId)
        }
        for (const rec of savedRecords) {
          drawingSyncBus.emit(
            { kind: 'upsert', sourceSlotId: '__sumi_agent__', ticker: targetTicker, record: rec },
            true,
            true,
          )
        }
        bumpDrawingsVersion()
        pushToast(
          'success',
          isDefensiveVeto
            ? `Đã vẽ Mốc Phòng Thủ Keylevel & Đáy Hỗ Trợ Cắt Lỗ lên biểu đồ ${isBlindMasked ? displayTicker : targetTicker}!`
            : `Đã vẽ Keylevel Medio + Đường chạm 123BO + Khung R:R lên biểu đồ ${isBlindMasked ? displayTicker : targetTicker}!`,
        )
      } catch (err) {
        pushToast('error', `Không thể vẽ lên biểu đồ: ${String(err)}`)
      }
      return
    }

    if (chip.kind === 'open_trade_planner') {
      if (chip.side === 'STAND_ASIDE') {
        pushToast('warning', '⛔ Mã đang bị Cổng Chặn Cứng (Hard Veto) — Cấm mở vị thế Mua mới!')
        return
      }
      if (!isBlindMasked && targetTicker !== activePane.ticker) {
        setActiveTicker(targetTicker, targetSlotId)
      }
      openTradePlanner({
        ticker: targetTicker,
        side: chip.side === 'SHORT' ? 'SHORT' : 'LONG',
        entryPrice: chip.entryPrice,
        stopLoss: chip.stopLoss,
        targetPrice: chip.targetTp1,
      })
      return
    }

    if (chip.kind === 'run_playbook_backtest') {
      try {
        if (!isBlindMasked && targetTicker !== activePane.ticker) {
          setActiveTicker(targetTicker, targetSlotId)
        }
        const presetMap: Record<string, StrategyPresetSlug> = {
          SUMI_V4: 'sumi_v4_pa_vp_vpa',
          sumi_v4_pa_vp_vpa: 'sumi_v4_pa_vp_vpa',
          S1: 'qmv_s1',
          S2: 'qmv_s2',
          S3: 'qmv_s3',
          S4: 'qmv_s4',
          S5: 'qmv_s5',
          S6: 'qmv_s6',
          S7: 'qmv_s7',
          S8: 'qmv_s8',
          DEFENSE_S8: 'qmv_s8',
          S9: 'pa_s9_medio',
          S10: 'pa_s10_tam_hop',
          S11: 'pa_s11_two_way',
        }
        const preset: StrategyPresetSlug = presetMap[chip.playbookId] ?? 'sumi_v4_pa_vp_vpa'
        const bt = await api.runStrategyBacktest({
          ticker: targetTicker,
          interval: targetInterval,
          preset,
          direction: chip.side === 'SHORT' ? 'both' : 'long',
          initialCash: 500_000_000,
          commissionBps: 15,
          taxSellBps: 10,
          slippageBps: 3,
          lotStep: 100,
          positionSizePct: preset === 'sumi_v4_pa_vp_vpa' ? 12.5 : 25,
        })
        setBacktestOverlay({
          visible: true,
          ticker: bt.ticker,
          interval: targetInterval,
          presetLabel: bt.presetLabel,
          trades: bt.trades,
        })
        setAgentBacktestSync(preset, bt)
        setBottomDockTab('strategy')
        pushToast(
          'success',
          `Backtest ${chip.playbookId} (${bt.ticker}): Lãi ${bt.tearsheet.total_return_pct.toFixed(1)}% · Win ${bt.tearsheet.win_rate_pct.toFixed(1)}%`,
        )
      } catch (err) {
        pushToast('error', `Lỗi chạy Backtest: ${String(err)}`)
      }
    }
  }

  const runDojoSparring = async () => {
    setDojoBusy(true)
    try {
      const rep = await api.agentRunDojoSparring({
        ticker: isBlindMasked ? null : activePane.ticker,
        theme: dojoTheme,
        scenarios: dojoCount,
      })
      setDojoReport(rep)
      pushToast(
        'success',
        `Sumi Agent hoàn tất ${rep.scenariosCompleted} ván Dojo · Kỷ luật TB ${rep.avgDisciplineScore.toFixed(0)}/100`,
      )
    } catch (err) {
      pushToast('error', String(err))
    } finally {
      setDojoBusy(false)
    }
  }

  const runArena = async () => {
    setArenaBusy(true)
    try {
      const rep = await api.agentRunArenaDuel({
        ticker: activePane.ticker,
        interval: activePane.interval,
        useJournalTrades: arenaUseJournal,
        useRealHistory: arenaUseJournal ? arenaUseRealHistory : false,
        userPlaybook,
        agentPlaybook,
        asOfDate: isBlindMasked ? null : yumekoAsOf,
      })
      setArenaReport(rep)
    } catch (err) {
      pushToast('error', String(err))
    } finally {
      setArenaBusy(false)
    }
  }

  const overlayArenaMarkers = async () => {
    if (!arenaReport) return
    const all = [...arenaReport.humanMarkers.slice(0, 5), ...arenaReport.agentMarkers.slice(0, 5)]
    for (let i = 0; i < all.length; i++) {
      const m = all[i]
      const rec = {
        id: `arena_${m.actor}_${i}_${Date.now()}`,
        ticker: activePane.ticker,
        name: 'segment',
        paneId: 'candle_pane',
        groupId: 'sumi_arena_duel',
        points: [
          { timestamp: m.entryTimestamp * 1000, value: m.entryPrice },
          { timestamp: m.exitTimestamp * 1000, value: m.exitPrice },
        ],
        styles: {
          line: {
            color: m.actor === 'sumi_agent' ? '#2962FF' : m.quarantined ? '#F23645' : '#089981',
            size: 2,
          },
        },
        extendData: m.actor === 'sumi_agent' ? '🤖 Agent' : '🧑 Bạn',
        lock: false,
        visible: true,
        mode: 'normal',
        updatedAtMs: Date.now(),
      }
      await api.upsertDrawing(rec)
      drawingSyncBus.emit(
        { kind: 'upsert', sourceSlotId: '__sumi_agent__', ticker: activePane.ticker, record: rec },
        true,
        true,
      )
    }
    bumpDrawingsVersion()
    if (arenaReport.humanMarkers.length === 0) {
      pushToast(
        'info',
        `Đã vẽ các lệnh mô phỏng của Sumi Agent (Lam) lên biểu đồ ${activePane.ticker} — bạn chưa có lệnh thật/Paper trên mã này.`,
      )
    } else {
      pushToast('success', 'Đã vẽ đè các lệnh của Bạn (Xanh) và Sumi Agent (Lam) lên biểu đồ!')
    }
  }

  const refreshSkillLab = async () => {
    const snap = await api.agentListSkillsAndProposals()
    setSkillSnap(snap)
    const st = await api.agentGetStatus()
    setStatus(st)
  }

  const isLiveAcpActive =
    preferLiveAcp && status?.agyProbe.status === 'available' && !isOfflineNow
  const isWideActive = embeddedInCompanion
    ? companionPreset === 'focus_ai'
    : sumiAgentPreWideWidth !== null
  const maxDrawerW =
    typeof window !== 'undefined' && window.innerWidth > 0
      ? Math.max(300, Math.min(760, Math.round(window.innerWidth * 0.6)))
      : 760

  return (
    <aside
      aria-label={
        labModeSection === 'arena'
          ? 'Đối chiếu Lệnh thật vs Máy (So Găng)'
          : labModeSection === 'ai_skill_lab'
            ? 'Phòng Lab Huấn luyện AI (Tự Dojo & Skills WFO)'
            : 'Trợ lý Hội thoại Sumi AI'
      }
      className={`relative flex flex-col h-full shrink-0 overflow-hidden select-text ${
        !isEmbedded && (compactSlideOver || uiMode !== 'pro')
          ? 'absolute right-0 top-0 bottom-0 z-40 shadow-2xl'
          : ''
      }`}
      style={{
        width: isEmbedded ? '100%' : `${width}px`,
        maxWidth: !isEmbedded ? 'min(760px, 60vw)' : undefined,
        backgroundColor: 'var(--tv-bg-panel)',
        borderLeft: isEmbedded ? 'none' : '1px solid var(--tv-border)',
      }}
    >
      {/* Left Resize Edge for Pro Mode (`300px .. min(760px, 60vw)`) */}
      {!isEmbedded && (
        <div
          data-testid="sumi-agent-resize-handle"
          role="separator"
          tabIndex={0}
          aria-orientation="vertical"
          aria-label="Kéo thay đổi độ rộng Sumi Agent (Nhấp đúp để khôi phục 380px)"
          aria-valuemin={300}
          aria-valuemax={maxDrawerW}
          aria-valuenow={width}
          title="Kéo thay đổi độ rộng Sumi Agent · Nhấp đúp khôi phục 380px"
          data-dragging={draggingDrawerEdge}
          className="absolute left-0 top-0 bottom-0 w-1.5 z-30 cursor-col-resize hover:bg-[var(--tv-accent)] data-[dragging=true]:bg-[var(--tv-accent)] transition-colors"
          onDoubleClick={() => setSumiAgentWidth(DEFAULT_SUMI_AGENT_WIDTH)}
          onPointerDown={(e) => {
            e.preventDefault()
            try {
              e.currentTarget.setPointerCapture(e.pointerId)
            } catch {
              // ignore synthetic pointer events
            }
            drawerDragRef.current = { startX: e.clientX, startWidth: width }
            setDraggingDrawerEdge(true)
          }}
          onPointerMove={(e) => {
            if (!draggingDrawerEdge) return
            const deltaX = drawerDragRef.current.startX - e.clientX
            setSumiAgentWidth(drawerDragRef.current.startWidth + deltaX)
          }}
          onPointerUp={(e) => {
            if (!draggingDrawerEdge) return
            try {
              e.currentTarget.releasePointerCapture(e.pointerId)
            } catch {
              // ignore
            }
            setDraggingDrawerEdge(false)
          }}
          onLostPointerCapture={() => {
            if (draggingDrawerEdge) setDraggingDrawerEdge(false)
          }}
          onKeyDown={(e) => {
            if (e.key === 'ArrowLeft') {
              e.preventDefault()
              setSumiAgentWidth(width + 24)
            } else if (e.key === 'ArrowRight') {
              e.preventDefault()
              setSumiAgentWidth(width - 24)
            } else if (e.key === 'Home') {
              e.preventDefault()
              setSumiAgentWidth(300)
            } else if (e.key === 'End') {
              e.preventDefault()
              setSumiAgentWidth(maxDrawerW)
            }
          }}
        />
      )}

      {/* Compact Top Bar (`32px`) */}
      <div
        data-testid="sumi-agent-topbar"
        className="relative flex items-center justify-between gap-1 px-2.5 shrink-0"
        style={{ height: 32, borderBottom: '1px solid var(--tv-border)' }}
      >
        <div className="flex items-center gap-1 min-w-0">
          <Bot className="w-3.5 h-3.5 text-[#2962FF] shrink-0" />
          <span className="text-[11.5px] font-bold truncate">
            {labModeSection === 'arena'
              ? 'So Găng Bạn vs. Sumi AI'
              : labModeSection === 'ai_skill_lab'
                ? 'Phòng Lab Huấn Luyện Sumi AI'
                : `Sumi AI ${SUMI_WORKSTATION_VERSION}`}
          </span>
          <span
            className="px-1.5 py-0 rounded text-[11px] font-semibold truncate"
            style={{
              backgroundColor: isBlindMasked ? 'rgba(251, 192, 45, 0.18)' : 'rgba(41, 98, 255, 0.15)',
              color: isBlindMasked ? 'var(--tv-warn-text)' : 'var(--tv-accent-text)',
            }}
          >
            {isBlindMasked ? `🔒 ${displayTicker}` : `@${displayTicker}·${activePane.interval}`}
          </span>
        </div>

        <div className="flex items-center gap-1 shrink-0">
          {/* Anchored Model / Thought / ACP Settings Popover */}
          <div ref={runtimePopoverWrapRef} className="relative">
            <button
              type="button"
              data-testid="sumi-agent-runtime-popover-btn"
              aria-expanded={runtimePopoverOpen}
              aria-label="Cấu hình Mô hình AI & Động cơ ACP"
              title={
                isLiveAcpActive
                  ? isBlindMasked
                    ? 'Đang chạy Blind Antigravity ACP (0% lộ mã) — Bấm chọn Model / Suy nghĩ'
                    : `Đang chạy Live Antigravity ACP (${selectedModel}) — Bấm cấu hình`
                  : 'Đang chạy Động cơ Định lượng Rust (<5ms Offline) — Bấm cấu hình Model / agy ACP'
              }
              onClick={() => setRuntimePopoverOpen((v) => !v)}
              className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded text-[11px] font-semibold border cursor-pointer"
              style={{
                backgroundColor: isLiveAcpActive
                  ? 'rgba(8, 153, 129, 0.16)'
                  : 'rgba(251, 192, 45, 0.14)',
                borderColor: isLiveAcpActive
                  ? 'rgba(8, 153, 129, 0.45)'
                  : 'color-mix(in srgb, var(--tv-warn-text) 45%, transparent)',
                color: isLiveAcpActive ? 'var(--tv-up-text)' : 'var(--tv-warn-text)',
              }}
            >
              <span>{isLiveAcpActive ? (isBlindMasked ? '🔒 Blind' : '🟢 ACP') : '🟡 Rust'}</span>
              <Settings className="w-3 h-3 shrink-0" />
            </button>

            {runtimePopoverOpen && (
              <div
                data-testid="sumi-agent-runtime-popover"
                className="absolute right-0 top-[28px] w-72 rounded-md p-2.5 shadow-2xl z-50 space-y-2 text-[11px]"
                style={{
                  backgroundColor: 'var(--tv-bg-elevated)',
                  border: '1px solid var(--tv-border)',
                  color: 'var(--tv-text-primary)',
                }}
              >
                <div className="flex items-center justify-between font-bold text-[11px]">
                  <span>Động Cơ &amp; Mô Hình Sumi Agent</span>
                  <span
                    className="px-1.5 py-0.5 rounded text-[10.5px]"
                    style={{
                      backgroundColor: isLiveAcpActive
                        ? 'rgba(8, 153, 129, 0.16)'
                        : 'rgba(251, 192, 45, 0.16)',
                      color: isLiveAcpActive ? 'var(--tv-up-text)' : 'var(--tv-warn-text)',
                    }}
                  >
                    {isLiveAcpActive
                      ? isBlindMasked
                        ? '🟢 Blind ACP'
                        : '🟢 Live ACP'
                      : '🟡 Offline Rust <5ms'}
                  </span>
                </div>
                <div className="grid grid-cols-2 gap-1.5">
                  <label className="space-y-0.5">
                    <span className="text-[10.5px]" style={{ color: 'var(--tv-text-secondary)' }}>
                      Mô hình AI
                    </span>
                    <select
                      aria-label="Chọn mô hình AI"
                      value={selectedModel}
                      onChange={(e) => setSelectedModel(e.target.value)}
                      className="w-full px-1.5 py-1 rounded text-[11px]"
                      style={{
                        backgroundColor: 'var(--tv-bg-input)',
                        color: 'var(--tv-text-primary)',
                        border: '1px solid var(--tv-border)',
                      }}
                    >
                      {(status?.catalog.models ?? [{ value: 'gemini-4-neon', name: 'Gemini 4 Neon' }]).map((m) => (
                        <option key={m.value} value={m.value}>
                          {m.name}
                        </option>
                      ))}
                    </select>
                  </label>
                  <label className="space-y-0.5">
                    <span className="text-[10.5px]" style={{ color: 'var(--tv-text-secondary)' }}>
                      Mức suy nghĩ
                    </span>
                    <select
                      aria-label="Mức suy nghĩ"
                      value={thoughtLevel}
                      onChange={(e) => setThoughtLevel(e.target.value)}
                      className="w-full px-1.5 py-1 rounded text-[11px]"
                      style={{
                        backgroundColor: 'var(--tv-bg-input)',
                        color: 'var(--tv-text-primary)',
                        border: '1px solid var(--tv-border)',
                      }}
                    >
                      {(status?.catalog.thoughtLevels ?? [{ value: 'high', name: 'High' }]).map((t) => (
                        <option key={t.value} value={t.value}>
                          {t.name}
                        </option>
                      ))}
                    </select>
                  </label>
                </div>
                <label className="flex items-center justify-between gap-2 pt-1 border-t cursor-pointer select-none" style={{ borderColor: 'var(--tv-border)' }}>
                  <span>Ưu tiên kết nối Live `agy acp`</span>
                  <input
                    type="checkbox"
                    checked={isLiveAcpActive}
                    disabled={status?.agyProbe.status !== 'available' || isOfflineNow}
                    onChange={(e) => {
                      userToggledAcpRef.current = true
                      setPreferLiveAcp(e.target.checked)
                    }}
                  />
                </label>
              </div>
            )}
          </div>

          {effectiveTab === 'copilot' && messages.length > 0 && (
            <button
              type="button"
              data-testid="sumi-agent-prompts-toggle"
              aria-pressed={showQuickPrompts}
              aria-label="Gợi ý câu hỏi nhanh"
              title="Hiện / Ẩn gợi ý câu hỏi nhanh"
              onClick={() => setShowQuickPrompts((v) => !v)}
              className="inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded text-[11px] font-semibold border cursor-pointer bg-transparent"
              style={{
                borderColor: showQuickPrompts ? 'var(--tv-accent)' : 'var(--tv-border)',
                color: showQuickPrompts ? 'var(--tv-accent-text)' : 'var(--tv-text-secondary)',
              }}
            >
              <Lightbulb className="w-3 h-3" />
              <span className="hidden sm:inline">Gợi ý</span>
            </button>
          )}

          {!labModeSection && (
            <button
              type="button"
              data-testid="sumi-agent-wide-toggle"
              aria-pressed={isWideActive}
              aria-label={isWideActive ? 'Thu gọn khung đọc AI' : 'Đọc rộng khung AI'}
              title={`${isWideActive ? 'Khôi phục bề rộng khung AI' : 'Mở rộng khung đọc AI'} (${formatShortcut('C', { alt: true })})`}
              onClick={() =>
                embeddedInCompanion ? toggleCompanionFocusAi() : toggleSumiAgentWideReader()
              }
              className="tv-icon-btn w-6 h-6"
              data-active={isWideActive}
            >
              {isWideActive ? (
                <Minimize2 className="w-3 h-3" />
              ) : (
                <Maximize2 className="w-3 h-3" />
              )}
            </button>
          )}

          {!labModeSection && companionMessages.length > 0 && !isBlindMasked && (
            <button
              type="button"
              onClick={() => {
                bumpCompanionChatHydrationEpoch()
                void api.agentClearCompanionChat().then(() => setCompanionMessages([]))
              }}
              className="text-[11px] px-1.5 py-0.5 rounded border bg-transparent cursor-pointer"
              style={{ borderColor: 'var(--tv-border)', color: 'var(--tv-text-secondary)' }}
              title="Làm mới lịch sử trò chuyện"
            >
              Xóa
            </button>
          )}
          {!isEmbedded && (
            <button
              type="button"
              data-testid="sumi-agent-collapse-btn"
              aria-label="Thu gọn hộp chat Sumi AI"
              onClick={() => setSumiAgentOpen(false)}
              className="tv-icon-btn w-6 h-6"
              title={`Thu gọn hộp chat Sumi AI (Esc / ${formatShortcut('J', { mod: true })})`}
            >
              <Minus className="w-3.5 h-3.5" />
            </button>
          )}
        </div>
      </div>

      {/* Sub-Tabs ONLY inside Lab Workspace (`ai_skill_lab`) — 0% R&D Tab Clutter in `🧭 Hôm Nay` & `📈 Phân Tích`! */}
      {labModeSection === 'ai_skill_lab' && (
        <div
          role="tablist"
          aria-label="Phân khu Phòng Lab Huấn Luyện AI"
          data-testid="lab-ai-skill-subtabs"
          className="grid grid-cols-2 gap-1 px-2.5 items-center text-[11px] font-semibold shrink-0"
          style={{ height: 30, borderBottom: '1px solid var(--tv-border)' }}
        >
          {(
            [
              {
                key: 'skills' as const,
                label: '🧬 Cổng Phong Thần Skills WFO & SHA-256 Ledger',
                icon: BookOpen,
              },
              {
                key: 'dojo' as const,
                label: '🧠 Tự Luyện Tập Mù Nhân Quả (Tự Dojo)',
                icon: Brain,
              },
            ] as const
          ).map((item) => {
            const Icon = item.icon
            const active = effectiveTab === item.key
            return (
              <button
                key={item.key}
                type="button"
                role="tab"
                aria-selected={active}
                onClick={() => setTab(item.key)}
                className="flex items-center justify-center gap-1 h-[24px] px-2 rounded border cursor-pointer whitespace-nowrap"
                style={{
                  backgroundColor: active ? 'var(--tv-accent-soft)' : 'transparent',
                  borderColor: active ? 'var(--tv-accent)' : 'var(--tv-border)',
                  color: active ? 'var(--tv-accent-text)' : 'var(--tv-text-secondary)',
                }}
              >
                <Icon className="w-3 h-3 shrink-0" />
                <span className="truncate">{item.label}</span>
              </button>
            )
          })}
        </div>
      )}

      {/* PURE CONVERSATIONAL SUMI AI (`🧭 Hôm Nay` & `📈 Phân Tích ⌘J`) */}
      {effectiveTab === 'copilot' && (
        <div className="flex flex-col flex-1 min-h-0">
          {/* Smart Single-Row Quick Prompt Pills (`28px` when empty or toggled, `0px` while chatting!) */}
          {(messages.length === 0 || showQuickPrompts) && (
            <div
              data-testid="sumi-agent-quick-prompts"
              className="flex items-center gap-1 px-2 overflow-x-auto no-scrollbar whitespace-nowrap shrink-0"
              style={{ height: 28, borderBottom: '1px solid var(--tv-border)' }}
            >
              {(isBlindMasked
                ? [
                    'Khám 6 bước Tam Hợp & chọn Playbook tối ưu',
                    'Đo Keylevel Medio, 123BO Nukida & phương án 3 lô 1/3',
                    'Đóng vai Cáo phản biện bẫy Bull-trap hiện tại',
                  ]
                : [
                    'Kế hoạch hành động hôm nay của tôi là gì?',
                    'Thứ tự ưu tiên xử lý các mã trong Danh mục thật',
                    `Kiểm tra mã ${displayTicker} xem có phạm lỗi cũ nếu mua/giữ không?`,
                    `Giải thích trạng thái Dòng tiền & Cấu trúc VP60 của ${displayTicker}`,
                  ]
              ).map((q) => (
                <button
                  key={q}
                  type="button"
                  disabled={chatBusy}
                  onClick={() => void sendPrompt(q)}
                  className="px-2 py-0.5 rounded text-[11px] border cursor-pointer bg-transparent hover:opacity-90 shrink-0"
                  style={{ borderColor: 'var(--tv-border)', color: 'var(--tv-text-secondary)' }}
                >
                  {q}
                </button>
              ))}
            </div>
          )}

          {/* Message Stream */}
          <div className="flex-1 overflow-y-auto p-2.5 space-y-2.5 text-[11.5px]">
            {messages.length === 0 ? (
              <div
                className="p-3 rounded text-[11px] leading-relaxed"
                style={{ backgroundColor: 'var(--tv-bg-chart)', border: '1px solid var(--tv-border)' }}
              >
                <div className="font-semibold mb-1 text-[#2962FF]">
                  {isBlindMasked
                    ? `🔒 Phòng Tập Mù Dojo (${displayTicker} · 0% Lộ Đề)`
                    : `Người Bạn Đồng Hành & HLV Kỷ Luật (${status?.canonicalSkillCount ?? 14} Canonical Skills · Lưu chat bền vững)`}
                </div>
                <p style={{ color: 'var(--tv-text-secondary)' }}>
                  {isBlindMasked ? (
                    <>
                      Lịch sử trò chuyện cá nhân đang được <strong>tách biệt hoàn toàn</strong> để chống lộ mã thật. Hãy phân tích cấu trúc{' '}
                      <strong>Medio Keylevel</strong>, <strong>123BO Nukida</strong> và chọn <strong>Playbook</strong> thuần đồ thị!
                    </>
                  ) : (
                    <>
                      Hỏi bất kỳ điều gì bằng tiếng Việt tự nhiên: kiểm tra <strong>Danh mục thật</strong>, soi{' '}
                      <strong>Gương sai lầm 2021–2026</strong>, gác cổng trước khi mua mã mới, hoặc đặt lịch nhắc việc theo sàn VN!
                    </>
                  )}
                </p>
              </div>
            ) : (
              messages.map((m) => (
                <div
                  key={m.id}
                  className="p-2.5 rounded space-y-2"
                  style={{
                    backgroundColor: m.role === 'user' ? 'rgba(41, 98, 255, 0.12)' : 'var(--tv-bg-chart)',
                    border: '1px solid var(--tv-border)',
                  }}
                >
                  <div className="flex items-center justify-between text-[11px] opacity-85">
                    <span className="font-semibold">{m.role === 'user' ? '🧑 Chủ nhân' : '🤖 Sumi Agent'}</span>
                    {m.meta && (
                      <span
                        className="px-1.5 py-0.5 rounded font-semibold"
                        style={{
                          backgroundColor:
                            m.meta.runtimeMode === 'agy_acp' || m.meta.runtimeMode === 'agy_acp_blind'
                              ? 'rgba(8, 153, 129, 0.16)'
                              : 'rgba(251, 192, 45, 0.16)',
                          color:
                            m.meta.runtimeMode === 'agy_acp' || m.meta.runtimeMode === 'agy_acp_blind'
                              ? '#089981'
                              : 'var(--tv-warn-text)',
                        }}
                      >
                        {m.meta.runtimeMode === 'agy_acp_blind'
                          ? `🟢 Blind Antigravity ACP · ${m.meta.modelUsed}`
                          : m.meta.runtimeMode === 'agy_acp'
                            ? `🟢 Live Antigravity ACP · ${m.meta.modelUsed}`
                            : '🟡 Offline Rust Engine (<5ms)'}
                      </span>
                    )}
                  </div>
                  {m.meta?.acpErrorNote && (
                    <div
                      className="px-2 py-1.5 rounded text-[11px] leading-snug"
                      style={{
                        backgroundColor: 'rgba(251, 192, 45, 0.14)',
                        border: '1px solid rgba(180, 83, 9, 0.45)',
                        color: 'var(--tv-warn-text)',
                      }}
                    >
                      ⚠️ {m.meta.acpErrorNote}
                    </div>
                  )}
                  <FormattedAgentMarkdown text={m.text} />
                  {m.meta?.companionChips && m.meta.companionChips.length > 0 && (
                    <div className="flex flex-wrap gap-1.5 pt-1">
                      {m.meta.companionChips.map((cchip) => (
                        <button
                          key={cchip.chipId}
                          type="button"
                          onClick={() => handleCompanionChip(cchip)}
                          className="px-2.5 py-1 rounded text-[11px] font-semibold bg-[#089981]/15 text-[#089981] hover:bg-[#089981]/25 border border-[#089981]/40 cursor-pointer"
                        >
                          {cchip.label}
                        </button>
                      ))}
                    </div>
                  )}
                  {m.meta && m.meta.actionChips.length > 0 && (
                    <div className="flex flex-col gap-1 pt-1">
                      {m.meta.actionChips.map((chip) => (
                        <button
                          key={chip.chipId}
                          type="button"
                          onClick={() => void handleActionChip(chip, m.symbolContext)}
                          className="w-full text-left px-2.5 py-1.5 rounded text-[11px] font-semibold bg-[#2962FF]/15 text-[#2962FF] hover:bg-[#2962FF]/25 border border-[#2962FF]/40 cursor-pointer"
                        >
                          {chip.labelVi}
                        </button>
                      ))}
                    </div>
                  )}
                </div>
              ))
            )}
            {chatBusy && activeTurnBlind === isBlindMasked && (
              <div
                className="p-2.5 rounded-lg space-y-1.5 mr-3"
                style={{
                  backgroundColor: 'var(--tv-bg-chart)',
                  border: '1px solid var(--tv-border)',
                }}
              >
                <div className="flex items-center justify-between gap-2 text-[11px] opacity-75">
                  <span>🤖 Sumi Agent đang phân tích trực tiếp...</span>
                  <span className="opacity-70">Nhấn Esc để dừng</span>
                </div>
                {liveStreamTools.length > 0 && (
                  <div className="flex flex-wrap gap-1">
                    {liveStreamTools.map((t) => (
                      <span
                        key={t}
                        className="px-1.5 py-0.5 rounded text-[11px] font-mono"
                        style={{
                          backgroundColor: 'rgba(41, 98, 255, 0.14)',
                          color: '#6b9bff',
                        }}
                      >
                        ⚙ {t}
                      </span>
                    ))}
                  </div>
                )}
                {liveStreamThought && !liveStreamText && (
                  <div className="text-[11px] italic opacity-70 truncate">
                    💭 {liveStreamThought.trim()}
                  </div>
                )}
                {liveStreamText && <FormattedAgentMarkdown text={liveStreamText} />}
              </div>
            )}
            <div ref={messagesEndRef} />
          </div>

          {/* Multi-Line Auto-Growing Input Box (`1–4` lines, Vietnamese Telex/VNI IME-safe) */}
          <form
            onSubmit={(e) => {
              e.preventDefault()
              void sendPrompt()
            }}
            className="flex items-end gap-1.5 p-2 shrink-0"
            style={{ borderTop: '1px solid var(--tv-border)' }}
          >
            <textarea
              ref={textareaRef}
              rows={1}
              data-testid="sumi-agent-prompt-textarea"
              aria-label="Nhập câu hỏi cho Sumi Agent"
              value={promptInput}
              onChange={(e) => setPromptInput(e.target.value)}
              onKeyDown={(e) => {
                if (
                  e.key === 'Enter' &&
                  !e.shiftKey &&
                  !e.nativeEvent.isComposing &&
                  e.keyCode !== 229
                ) {
                  e.preventDefault()
                  void sendPrompt()
                }
              }}
              placeholder={`Hỏi về ${displayTicker} (Enter gửi · Shift+Enter xuống dòng)...`}
              className="flex-1 px-2.5 py-1.5 rounded text-[11.5px] leading-snug resize-none max-h-24 overflow-y-auto tv-scroll"
              style={{
                minHeight: 30,
                backgroundColor: 'var(--tv-bg-input)',
                color: 'var(--tv-text-primary)',
                border: '1px solid var(--tv-border)',
              }}
            />
            {chatBusy ? (
              <button
                type="button"
                aria-label="Dừng lượt trả lời hiện tại (Esc)"
                title="Dừng lượt trả lời (Esc)"
                onClick={cancelActiveTurn}
                className="px-2.5 py-1.5 rounded bg-[#F23645] text-white border-0 cursor-pointer text-[11px] font-semibold shrink-0"
              >
                Dừng
              </button>
            ) : (
              <button
                type="submit"
                disabled={!promptInput.trim()}
                title="Gửi câu hỏi (Enter)"
                className="px-2.5 py-1.5 rounded bg-[#2962FF] text-white border-0 cursor-pointer disabled:opacity-50 shrink-0"
              >
                <Send className="w-3.5 h-3.5" />
              </button>
            )}
          </form>
        </div>
      )}

      {/* TAB 2: AUTONOMOUS DOJO SPARRING (M7) */}
      {effectiveTab === 'dojo' && (
        <div className="flex-1 overflow-y-auto p-3 space-y-3 text-[11px]">
          <div
            className="p-2.5 rounded space-y-2"
            style={{ backgroundColor: 'var(--tv-bg-chart)', border: '1px solid var(--tv-border)' }}
          >
            <div className="font-bold text-[11.5px]">🧠 Tự Luyện Tập Mù (Dojo Tự Hành Nhân Quả)</div>
            <p style={{ color: 'var(--tv-text-secondary)' }}>
              Sumi Agent tự bốc các đề thi lịch sử khóa cứng <code>&lt;= cutoff</code>, đi lệnh nhân quả, chấm điểm kỷ
              luật <code>0–100đ</code> và tự ghi <code>Lesson Candidate</code> khi điểm &lt; 80 hoặc lỗ &gt; 1R.
            </p>
            <div className="grid grid-cols-3 gap-1.5">
              <select
                value={dojoTheme}
                onChange={(e) => setDojoTheme(e.target.value)}
                className="col-span-2 px-2 py-1 rounded text-[11px]"
                style={{
                  backgroundColor: 'var(--tv-bg-input)',
                  color: 'var(--tv-text-primary)',
                  border: '1px solid var(--tv-border)',
                }}
              >
                <option value="unified_tam_hop_123bo">Tam Hợp S10 (Medio × VPA × 123BO)</option>
                <option value="pa_medio_pullback_choch">Medio S9 (CHoCH Sóng Hồi)</option>
                <option value="qmv_vpa_spring_accumulation">QMV S1/S8 (Spring & Cạn Cung)</option>
                <option value="distribution_trap_defense">Phòng Thủ Đỉnh Cây Thông Noel</option>
              </select>
              <input
                type="number"
                min={1}
                max={12}
                value={dojoCount}
                onChange={(e) => setDojoCount(Number(e.target.value) || 3)}
                className="px-2 py-1 rounded text-[11px] tabular-nums"
                style={{
                  backgroundColor: 'var(--tv-bg-input)',
                  color: 'var(--tv-text-primary)',
                  border: '1px solid var(--tv-border)',
                }}
              />
            </div>
            <button
              type="button"
              disabled={dojoBusy}
              onClick={() => void runDojoSparring()}
              className="w-full py-1.5 rounded font-semibold bg-[#2962FF] text-white border-0 cursor-pointer disabled:opacity-50"
            >
              {dojoBusy ? 'Đang giải đề mù nhân quả...' : `Cho Sumi Tự Luyện ${dojoCount} Tình Huống`}
            </button>
          </div>

          {dojoReport && (
            <div className="space-y-2">
              <div
                className="grid grid-cols-3 gap-1.5 p-2 rounded text-center tabular-nums"
                style={{ backgroundColor: 'var(--tv-bg-chart)', border: '1px solid var(--tv-border)' }}
              >
                <div>
                  <div className="text-[11px] opacity-70">Kỷ luật TB</div>
                  <div className="font-bold text-[#089981]">{dojoReport.avgDisciplineScore.toFixed(0)}/100</div>
                </div>
                <div>
                  <div className="text-[11px] opacity-70">Tổng Net R</div>
                  <div className="font-bold">
                    {dojoReport.totalNetR >= 0 ? '+' : ''}
                    {dojoReport.totalNetR.toFixed(2)}R
                  </div>
                </div>
                <div>
                  <div className="text-[11px] opacity-70">Bản kiểm điểm</div>
                  <div className="font-bold" style={{ color: 'var(--tv-warn-text)' }}>{dojoReport.lessonsRecorded}</div>
                </div>
              </div>
              {dojoReport.episodes.map((ep) => (
                <div
                  key={ep.episodeIndex}
                  className="p-2 rounded flex items-center justify-between gap-2 tabular-nums"
                  style={{ backgroundColor: 'var(--tv-bg-chart)', border: '1px solid var(--tv-border)' }}
                >
                  <div>
                    <div className="font-semibold">
                      #{ep.episodeIndex} · {isBlindMasked ? ep.aliasCode : `${ep.realTicker} (${ep.cutDate})`}
                    </div>
                    <div className="text-[11px]" style={{ color: 'var(--tv-text-secondary)' }}>
                      {ep.summaryVi}
                    </div>
                  </div>
                  <span className="px-1.5 py-0.5 rounded font-bold text-[11px] bg-[#089981]/20 text-[#089981]">
                    {ep.disciplineScore100}đ ({ep.grade})
                  </span>
                </div>
              ))}
            </div>
          )}
        </div>
      )}

      {/* TAB 3: HUMAN VS. SUMI AGENT ARENA (M7) */}
      {effectiveTab === 'arena' && (
        <div className="flex-1 overflow-y-auto p-3 space-y-3 text-[11px]">
          <div
            className="p-2.5 rounded space-y-2"
            style={{ backgroundColor: 'var(--tv-bg-chart)', border: '1px solid var(--tv-border)' }}
          >
            <div className="font-bold text-[11.5px]">⚔️ Đấu Trường Bạn vs. Sumi Agent</div>
            <label className="flex items-center gap-1.5 cursor-pointer select-none text-[11px]">
              <input
                type="checkbox"
                checked={arenaUseJournal}
                onChange={(e) => setArenaUseJournal(e.target.checked)}
              />
              <span>Dùng Nhật ký Lệnh thật/Paper của tôi (tách riêng lỗi "Vào sai quy tắc")</span>
            </label>
            <div className="text-[11px] pl-4 leading-snug" style={{ color: 'var(--tv-text-secondary)' }}>
              {arenaUseJournal
                ? 'So găng trực tiếp các lệnh khớp thực tế của bạn (2021–2026 / Paper) với máy kỷ luật Sumi Agent trên cùng giai đoạn.'
                : 'Mô phỏng đối kháng tự động giữa 2 Playbook định lượng trên chuỗi lịch sử mã đang mở.'}
            </div>
            {arenaUseJournal && (
              <label className="flex items-center gap-1.5 pl-4 cursor-pointer select-none text-[11px]">
                <input
                  type="checkbox"
                  checked={arenaUseRealHistory}
                  onChange={(e) => setArenaUseRealHistory(e.target.checked)}
                />
                <span>Ưu tiên đối chiếu trực tiếp Lịch sử Lệnh thật 2021–2026</span>
              </label>
            )}
            {!arenaUseJournal && (
              <div className="grid grid-cols-2 gap-1.5">
                <div>
                  <div className="text-[11px] opacity-70 mb-0.5">Playbook của Bạn</div>
                  <select
                    value={userPlaybook}
                    onChange={(e) => setUserPlaybook(e.target.value)}
                    className="w-full px-2 py-1 rounded text-[11px]"
                    style={{
                      backgroundColor: 'var(--tv-bg-input)',
                      color: 'var(--tv-text-primary)',
                      border: '1px solid var(--tv-border)',
                    }}
                  >
                    {['SUMI_V4', 'S1', 'S2', 'S3', 'S4', 'S5', 'S6', 'S7', 'S8', 'S9', 'S10'].map((p) => (
                      <option key={p} value={p}>
                        Playbook {p}
                      </option>
                    ))}
                  </select>
                </div>
                <div>
                  <div className="text-[11px] opacity-70 mb-0.5">Playbook Sumi Agent</div>
                  <select
                    value={agentPlaybook}
                    onChange={(e) => setAgentPlaybook(e.target.value)}
                    className="w-full px-2 py-1 rounded text-[11px]"
                    style={{
                      backgroundColor: 'var(--tv-bg-input)',
                      color: 'var(--tv-text-primary)',
                      border: '1px solid var(--tv-border)',
                    }}
                  >
                    {['SUMI_V4', 'S10', 'S9', 'S8', 'S7', 'S3', 'S1'].map((p) => (
                      <option key={p} value={p}>
                        Playbook {p}
                      </option>
                    ))}
                  </select>
                </div>
              </div>
            )}
            <button
              type="button"
              disabled={arenaBusy || isBlindMasked}
              onClick={() => void runArena()}
              className="w-full py-1.5 rounded font-semibold bg-[#2962FF] text-white border-0 cursor-pointer disabled:opacity-50"
            >
              {isBlindMasked
                ? '🔒 Khóa So Găng Lịch Sử Khi Đang Thi Mù Dojo'
                : arenaBusy
                  ? 'Đang chấm điểm song song...'
                  : `So Găng Trực Diện Trên ${displayTicker}`}
            </button>
          </div>

          {!isBlindMasked && arenaReport && (
            <div
              className="p-2.5 rounded space-y-2 tabular-nums"
              style={{ backgroundColor: 'var(--tv-bg-chart)', border: '1px solid var(--tv-border)' }}
            >
              <div className="font-semibold text-[#089981]">{arenaReport.verdictVi}</div>
              {arenaReport.coachingInsight && (
                <div
                  className="text-[11px] p-1.5 rounded leading-relaxed"
                  style={{
                    backgroundColor: 'var(--tv-bg-panel)',
                    border: '1px solid var(--tv-border)',
                    color: 'var(--tv-text-secondary)',
                  }}
                >
                  {arenaReport.coachingInsight}
                </div>
              )}
              <div className="grid grid-cols-2 gap-2 text-[11px]">
                <div className="p-2 rounded" style={{ border: '1px solid var(--tv-border)' }}>
                  <div className="font-bold mb-1">🧑 {arenaReport.human.label}</div>
                  <div>Lợi nhuận: {arenaReport.human.totalReturnPct.toFixed(2)}%</div>
                  <div>MaxDD: {arenaReport.human.maxDrawdownPct.toFixed(1)}%</div>
                  <div>Win-rate: {arenaReport.human.winRatePct.toFixed(1)}% ({arenaReport.human.tradeCount} lệnh)</div>
                  {arenaReport.human.quarantinedRuleViolations > 0 && (
                    <div className="text-[#F23645] mt-1 font-semibold">
                      Cách ly {arenaReport.human.quarantinedRuleViolations} lệnh Sai quy tắc
                    </div>
                  )}
                </div>
                <div className="p-2 rounded" style={{ border: '1px solid var(--tv-border)' }}>
                  <div className="font-bold mb-1 text-[#2962FF]">🤖 {arenaReport.sumiAgent.label}</div>
                  <div>Lợi nhuận: {arenaReport.sumiAgent.totalReturnPct.toFixed(2)}%</div>
                  <div>MaxDD: {arenaReport.sumiAgent.maxDrawdownPct.toFixed(1)}%</div>
                  <div>
                    Win-rate: {arenaReport.sumiAgent.winRatePct.toFixed(1)}% ({arenaReport.sumiAgent.tradeCount} lệnh)
                  </div>
                </div>
              </div>
              <button
                type="button"
                onClick={() => void overlayArenaMarkers()}
                className="w-full py-1.5 rounded text-[11px] font-semibold bg-[#089981]/20 text-[#089981] border border-[#089981]/40 cursor-pointer"
              >
                ⚔️ Vẽ Đè Lệnh Của Bạn & Sumi Agent Lên Cùng Biểu Đồ
              </button>
            </div>
          )}
        </div>
      )}

      {/* TAB 4: DUAL-GATE WFO SKILL LAB & SHA-256 LEDGER (M6 & M7) */}
      {effectiveTab === 'skills' && (
        <div className="flex-1 overflow-y-auto p-3 space-y-3 text-[11px]">
          {/* Propose WFO-Gated Skill */}
          <div
            className="p-2.5 rounded space-y-1.5"
            style={{ backgroundColor: 'var(--tv-bg-chart)', border: '1px solid var(--tv-border)' }}
          >
            <div className="flex items-center gap-1 font-bold">
              <ShieldAlert className="w-3.5 h-3.5 shrink-0" style={{ color: 'var(--tv-warn-text)' }} />
              <span>Cổng Phong Thần Kép (WFO 5-Fold · N≥30 · WFE≥50% · Plateau≥65%)</span>
            </div>
            <div className="grid grid-cols-3 gap-1">
              <input
                type="text"
                aria-label="Định danh slug của kỹ năng mới"
                value={newSkillSlug}
                onChange={(e) => setNewSkillSlug(e.target.value)}
                placeholder="learned-slug"
                className="col-span-2 px-2 py-1 rounded text-[11px]"
                style={{
                  backgroundColor: 'var(--tv-bg-input)',
                  color: 'var(--tv-text-primary)',
                  border: '1px solid var(--tv-border)',
                }}
              />
              <select
                value={newSkillPlaybook}
                onChange={(e) => setNewSkillPlaybook(e.target.value)}
                className="px-1.5 py-1 rounded text-[11px]"
                style={{
                  backgroundColor: 'var(--tv-bg-input)',
                  color: 'var(--tv-text-primary)',
                  border: '1px solid var(--tv-border)',
                }}
              >
                {['SUMI_V4', 'S10', 'S9', 'S8', 'S4', 'S1'].map((p) => (
                  <option key={p} value={p}>
                    {p}
                  </option>
                ))}
              </select>
            </div>
            <textarea
              rows={3}
              value={newSkillMd}
              onChange={(e) => setNewSkillMd(e.target.value)}
              className="w-full p-1.5 rounded text-[11px] font-mono"
              style={{
                backgroundColor: 'var(--tv-bg-input)',
                color: 'var(--tv-text-primary)',
                border: '1px solid var(--tv-border)',
              }}
            />
            <button
              type="button"
              disabled={skillBusy || isBlindMasked}
              onClick={async () => {
                setSkillBusy(true)
                try {
                  await api.agentProposeWfoSkill({
                    skillName: newSkillSlug,
                    ticker: activePane.ticker,
                    playbook: newSkillPlaybook,
                    patchMarkdown: newSkillMd,
                  })
                  await refreshSkillLab()
                  pushToast('success', 'Đã vượt cổng WFO 5-Fold và đưa vào hàng đợi chờ bạn phê duyệt!')
                } catch (err) {
                  pushToast('error', String(err))
                } finally {
                  setSkillBusy(false)
                }
              }}
              className="w-full py-1.5 rounded font-semibold bg-[#2962FF] text-white border-0 cursor-pointer disabled:opacity-50"
            >
              {skillBusy ? 'Đang kiểm định WFO 5-Fold...' : 'Kiểm Định WFO 5-Fold & Đề Xuất Kỹ Năng'}
            </button>
          </div>

          {/* Pending Human Approval Queue */}
          {(skillSnap?.proposals ?? []).filter((p) => p.status === 'pending_human').map((prop) => (
            <div
              key={prop.proposalId}
              className="p-2.5 rounded space-y-1.5"
              style={{ backgroundColor: 'rgba(251, 192, 45, 0.1)', border: '1px solid rgba(180, 83, 9, 0.45)' }}
            >
              <div className="font-bold" style={{ color: 'var(--tv-warn-text)' }}>Chờ phê duyệt: {prop.skillName}</div>
              <div className="text-[11px] font-mono opacity-80">SHA-256: {prop.patchSha256.slice(0, 16)}…</div>
              <div className="flex gap-1.5">
                <button
                  type="button"
                  disabled={skillBusy}
                  onClick={async () => {
                    setSkillBusy(true)
                    try {
                      await api.agentReviewSkillProposal(prop.proposalId, true)
                      await refreshSkillLab()
                      pushToast('success', `Đã duyệt thăng cấp kỹ năng ${prop.skillName}!`)
                    } catch (err) {
                      pushToast('error', `Không thể duyệt đề xuất: ${String(err)}`)
                    } finally {
                      setSkillBusy(false)
                    }
                  }}
                  className="flex-1 flex items-center justify-center gap-1 py-1 rounded bg-[#089981] text-white border-0 cursor-pointer text-[11px] font-semibold disabled:opacity-50"
                >
                  <CheckCircle2 aria-hidden="true" className="w-3 h-3" /> Duyệt
                </button>
                <button
                  type="button"
                  disabled={skillBusy}
                  onClick={async () => {
                    setSkillBusy(true)
                    try {
                      await api.agentReviewSkillProposal(prop.proposalId, false)
                      await refreshSkillLab()
                      pushToast('info', `Đã bác bỏ đề xuất ${prop.skillName}`)
                    } catch (err) {
                      pushToast('error', `Không thể bác bỏ đề xuất: ${String(err)}`)
                    } finally {
                      setSkillBusy(false)
                    }
                  }}
                  className="flex-1 flex items-center justify-center gap-1 py-1 rounded bg-[#F23645] text-white border-0 cursor-pointer text-[11px] font-semibold disabled:opacity-50"
                >
                  <XCircle aria-hidden="true" className="w-3 h-3" /> Bác bỏ
                </button>
              </div>
            </div>
          ))}

          {/* Active Canonical & Learned Skills List */}
          <div className="space-y-1">
            <div className="font-bold text-[11px] uppercase opacity-75">
              Kho Kỹ Năng Hiện Hành ({skillSnap?.skills.length ?? 14})
            </div>
            {(skillSnap?.skills ?? []).map((sk) => {
              const tel = (skillSnap?.curatorTelemetry ?? []).find((t) => t.skillName === sk.name)
              const isPinned = Boolean(tel?.pinned)
              const curatorState = tel?.curatorState ?? 'active'
              return (
                <div
                  key={sk.name}
                  className="p-2 rounded flex items-center justify-between gap-2"
                  style={{ backgroundColor: 'var(--tv-bg-chart)', border: '1px solid var(--tv-border)' }}
                >
                  <button
                    type="button"
                    onClick={() =>
                      void api
                        .agentViewSkill(sk.name)
                        .then(setViewingSkill)
                        .catch((err) => pushToast('error', `Không thể mở kỹ năng: ${String(err)}`))
                    }
                    className="text-left bg-transparent border-0 p-0 cursor-pointer min-w-0 flex-1"
                    style={{ color: 'var(--tv-text-primary)' }}
                  >
                    <div className="font-semibold text-[11px] truncate flex items-center gap-1">
                      <span className="truncate">{sk.name}</span>
                      <span className="text-[11px] px-1 py-0.5 rounded bg-[#2962FF]/20 text-[#2962FF] shrink-0">
                        {sk.tier}
                      </span>
                      {sk.tier === 'learned' && isPinned && (
                        <span className="text-[11px] px-1 py-0.5 rounded bg-[#089981]/20 text-[#089981] shrink-0">
                          Đã ghim
                        </span>
                      )}
                      {sk.tier === 'learned' && !isPinned && curatorState === 'stale' && (
                        <span className="text-[11px] px-1 py-0.5 rounded bg-[#F59E0B]/20 text-[#F59E0B] shrink-0">
                          Ít dùng
                        </span>
                      )}
                    </div>
                    <div className="text-[11px] truncate" style={{ color: 'var(--tv-text-secondary)' }}>
                      {sk.description.replace(/`/g, '')}
                      {tel && tel.useCount > 0 ? ` · ${tel.useCount} lượt` : ''}
                    </div>
                  </button>
                  {sk.tier === 'learned' && (
                    <div className="flex items-center gap-1 shrink-0">
                      <button
                        type="button"
                        disabled={skillBusy}
                        aria-pressed={isPinned}
                        aria-label={`Ghim kỹ năng ${sk.name}`}
                        onClick={async () => {
                          setSkillBusy(true)
                          try {
                            await api.agentPinLearnedSkill(sk.name, !isPinned)
                            await refreshSkillLab()
                            pushToast(
                              'success',
                              !isPinned
                                ? `Đã ghim bảo vệ kỹ năng ${sk.name}`
                                : `Đã bỏ ghim kỹ năng ${sk.name}`,
                            )
                          } catch (err) {
                            pushToast('error', `Không thể ghim kỹ năng: ${String(err)}`)
                          } finally {
                            setSkillBusy(false)
                          }
                        }}
                        className={`px-1.5 py-1 rounded text-[11px] font-semibold border-0 cursor-pointer flex items-center gap-0.5 disabled:opacity-50 ${
                          isPinned
                            ? 'bg-[#089981]/25 text-[#089981]'
                            : 'bg-[#2962FF]/15 text-[#2962FF]'
                        }`}
                        title={isPinned ? 'Bỏ ghim kỹ năng' : 'Ghim bảo vệ kỹ năng khỏi lưu trữ tự động'}
                      >
                        <Pin aria-hidden="true" className="w-3 h-3" /> Ghim
                      </button>
                      {!isPinned && curatorState === 'stale' && (
                        <button
                          type="button"
                          disabled={skillBusy}
                          aria-label={`Khôi phục kỹ năng ${sk.name}`}
                          onClick={async () => {
                            setSkillBusy(true)
                            try {
                              await api.agentRestoreLearnedSkill(sk.name)
                              await refreshSkillLab()
                              pushToast('success', `Đã khôi phục kỹ năng ${sk.name} về trạng thái đang bật`)
                            } catch (err) {
                              pushToast('error', `Không thể khôi phục kỹ năng: ${String(err)}`)
                            } finally {
                              setSkillBusy(false)
                            }
                          }}
                          className="px-1.5 py-1 rounded text-[11px] font-semibold bg-[#089981]/20 text-[#089981] border-0 cursor-pointer flex items-center gap-0.5 disabled:opacity-50"
                          title="Khôi phục kỹ năng về trạng thái đang bật"
                        >
                          Khôi phục
                        </button>
                      )}
                      <button
                        type="button"
                        disabled={skillBusy}
                        onClick={async () => {
                          setSkillBusy(true)
                          try {
                            await api.agentRollbackLearnedSkill(sk.name)
                            await refreshSkillLab()
                            pushToast('info', `Đã hoàn tác SHA-256 kỹ năng ${sk.name}`)
                          } catch (err) {
                            pushToast('error', `Không thể hoàn tác kỹ năng: ${String(err)}`)
                          } finally {
                            setSkillBusy(false)
                          }
                        }}
                        className="px-1.5 py-1 rounded text-[11px] font-semibold bg-[#F23645]/20 text-[#F23645] border-0 cursor-pointer flex items-center gap-0.5 disabled:opacity-50"
                        title="Hoàn tác 1 chạm qua .skill_ledger.jsonl"
                      >
                        <RotateCcw aria-hidden="true" className="w-3 h-3" /> Undo
                      </button>
                    </div>
                  )}
                </div>
              )
            })}
          </div>

          {(skillSnap?.archivedSkills ?? []).length > 0 && (
            <div className="space-y-1 pt-1">
              <div className="font-bold text-[11px] uppercase opacity-75">
                Kỹ Năng Đã Lưu Trữ 0-LLM ({skillSnap?.archivedSkills?.length ?? 0})
              </div>
              {(skillSnap?.archivedSkills ?? []).map((sk) => (
                <div
                  key={`archived-${sk.name}`}
                  className="p-2 rounded flex items-center justify-between gap-2"
                  style={{ backgroundColor: 'var(--tv-bg-chart)', border: '1px dashed var(--tv-border)' }}
                >
                  <button
                    type="button"
                    onClick={() =>
                      void api
                        .agentViewSkill(sk.name)
                        .then(setViewingSkill)
                        .catch((err) => pushToast('error', `Không thể mở kỹ năng lưu trữ: ${String(err)}`))
                    }
                    className="text-left bg-transparent border-0 p-0 cursor-pointer min-w-0 flex-1 opacity-80"
                    style={{ color: 'var(--tv-text-primary)' }}
                  >
                    <div className="font-semibold text-[11px] truncate">
                      {sk.name}{' '}
                      <span className="text-[11px] px-1 py-0.5 rounded bg-[#64748B]/25 text-[#94A3B8]">
                        archived
                      </span>
                    </div>
                    <div className="text-[11px] truncate" style={{ color: 'var(--tv-text-secondary)' }}>
                      {sk.description.replace(/`/g, '')}
                    </div>
                  </button>
                  <div className="flex items-center gap-1 shrink-0">
                    <button
                      type="button"
                      disabled={skillBusy}
                      aria-label={`Khôi phục kỹ năng ${sk.name}`}
                      onClick={async () => {
                        setSkillBusy(true)
                        try {
                          await api.agentRestoreLearnedSkill(sk.name)
                          await refreshSkillLab()
                          pushToast('success', `Đã khôi phục 1 chạm kỹ năng ${sk.name}!`)
                        } catch (err) {
                          pushToast('error', `Không thể khôi phục kỹ năng: ${String(err)}`)
                        } finally {
                          setSkillBusy(false)
                        }
                      }}
                      className="px-1.5 py-1 rounded text-[11px] font-semibold bg-[#089981]/20 text-[#089981] border-0 cursor-pointer flex items-center gap-0.5 disabled:opacity-50"
                      title="Khôi phục 1 chạm về kho kỹ năng đang bật"
                    >
                      Khôi phục
                    </button>
                    <button
                      type="button"
                      disabled={skillBusy}
                      aria-pressed={false}
                      aria-label={`Ghim kỹ năng ${sk.name}`}
                      onClick={async () => {
                        setSkillBusy(true)
                        try {
                          await api.agentPinLearnedSkill(sk.name, true)
                          await refreshSkillLab()
                          pushToast('success', `Đã khôi phục và ghim kỹ năng ${sk.name}!`)
                        } catch (err) {
                          pushToast('error', `Không thể ghim kỹ năng: ${String(err)}`)
                        } finally {
                          setSkillBusy(false)
                        }
                      }}
                      className="px-1.5 py-1 rounded text-[11px] font-semibold bg-[#2962FF]/15 text-[#2962FF] border-0 cursor-pointer flex items-center gap-0.5 disabled:opacity-50"
                      title="Ghim và kích hoạt lại kỹ năng"
                    >
                      <Pin aria-hidden="true" className="w-3 h-3" /> Ghim
                    </button>
                  </div>
                </div>
              ))}
            </div>
          )}

          {viewingSkill && (
            <div
              className="p-2.5 rounded space-y-1.5"
              style={{ backgroundColor: 'var(--tv-bg-chart)', border: '1px solid var(--tv-accent)' }}
            >
              <div className="flex items-center justify-between">
                <span className="font-bold text-[#2962FF]">{viewingSkill.name}</span>
                <button
                  type="button"
                  onClick={() => setViewingSkill(null)}
                  className="text-[11px] bg-transparent border-0 cursor-pointer"
                  style={{ color: 'var(--tv-text-secondary)' }}
                >
                  Đóng
                </button>
              </div>
              <div className="max-h-52 overflow-y-auto tv-scroll pr-1">
                <FormattedAgentMarkdown
                  text={
                    isBlindMasked && viewingSkill.tier === 'learned'
                      ? redactBlindLessonMarkdown(viewingSkill.markdown)
                      : viewingSkill.markdown
                  }
                />
              </div>
            </div>
          )}

          {/* Unlocked Wave 3: Recent Bi-Temporal Lessons (`recentLessons`) */}
          <div className="space-y-1 pt-1">
            <div className="font-bold text-[11px] uppercase opacity-75">
              Bài Học Ký Ức Gần Đây ({skillSnap?.recentLessons.length ?? 0})
            </div>
            {(skillSnap?.recentLessons ?? []).length === 0 ? (
              <div className="text-[11px] opacity-70">
                Chưa có bài học tự rút ra từ Dojo/Thực chiến. Chạy Tự Dojo để tích lũy kinh nghiệm nhân quả!
              </div>
            ) : (
              (skillSnap?.recentLessons ?? []).slice(0, 6).map((les) => (
                <div
                  key={les.lessonId}
                  className="p-2 rounded space-y-0.5"
                  style={{ backgroundColor: 'var(--tv-bg-chart)', border: '1px solid var(--tv-border)' }}
                >
                  <div className="flex items-center justify-between text-[11px] opacity-80">
                    <span className="font-semibold text-[#2962FF]">
                      {isBlindMasked ? 'MÃ ẨN' : (les.symbol ?? 'ALL')} · {les.patternTag}
                    </span>
                    <span className="font-mono">
                      {isBlindMasked
                        ? '🔒 Ẩn ngày'
                        : les.lessonMarkdown.includes('đang nắm giữ tính đến')
                          ? `Đang giữ (tính đến ${les.resolvedDate})`
                          : les.resolvedDate}
                    </span>
                  </div>
                  <div className="text-[11px] leading-snug">
                    {isBlindMasked
                      ? redactBlindLessonMarkdown(les.lessonMarkdown, les.symbol)
                      : les.lessonMarkdown}
                  </div>
                </div>
              ))
            )}
          </div>

          {/* Unlocked Wave 3: Immutable SHA-256 Skill Ledger Events (`ledgerEvents`) */}
          <div className="space-y-1 pt-1">
            <div className="font-bold text-[11px] uppercase opacity-75">
              Sổ Cái Kiểm Toán Kỹ Năng SHA-256 ({skillSnap?.ledgerEvents.length ?? 0})
            </div>
            {(skillSnap?.ledgerEvents ?? []).length === 0 ? (
              <div className="text-[11px] opacity-70">
                Chưa có sự kiện phê duyệt / hoàn tác kỹ năng Learned nào trong `.skill_ledger.jsonl`.
              </div>
            ) : (
              (skillSnap?.ledgerEvents ?? []).slice(-6).reverse().map((ev) => (
                <div
                  key={ev.eventId}
                  className="p-2 rounded flex items-center justify-between gap-2 text-[11px]"
                  style={{ backgroundColor: 'var(--tv-bg-chart)', border: '1px solid var(--tv-border)' }}
                >
                  <div className="min-w-0">
                    <div className="font-semibold truncate">
                      {ev.action.toUpperCase()} · {ev.skillName}
                    </div>
                    <div className="font-mono text-[11px] opacity-75 truncate">
                      SHA: {(ev.newSha256 ?? ev.prevSha256 ?? '').slice(0, 16)}…
                    </div>
                  </div>
                  <span className="text-[11px] opacity-75 shrink-0">
                    {new Date(ev.timestampMs).toLocaleDateString('vi-VN')}
                  </span>
                </div>
              ))
            )}
          </div>
        </div>
      )}
    </aside>
  )
}
